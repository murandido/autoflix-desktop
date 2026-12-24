//! What is stuck on at an angle: strips of coloured masking tape with a genre written on them in
//! marker, and the label over a paused film.
//!
//! GPUI draws no rotated text and no torn edges, so each is rendered to an image once and kept.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::{Arc, LazyLock};

use gpui::{Img, RenderImage, img, prelude::*, px};
use image::{Frame, ImageBuffer};
use resvg::{tiny_skia, usvg};

use crate::ui::theme::DisplayMetrics;

/// Height of the strip itself, before it is tilted, in design pixels.
const HEIGHT: f32 = 58.0;
const FONT: f32 = 33.0;
const INK: &str = "#151310";

const BLUE: u32 = 0x6FB1DC;
const PINK: u32 = 0xE79BBD;
const GREEN: u32 = 0x74BF8E;
const VIOLET: u32 = 0xAE9BE0;
const RED: u32 = 0xE2735F;
const CREAM: u32 = 0xD9D6C8;
const WHITE: u32 = 0xF4F4F2;

/// The tape for a genre. Jellyfin names genres in the server's language, so the ones that have a
/// colour of their own are known in Portuguese and English; any other always gets the same one.
fn colour(genre: &str) -> u32 {
    let g = genre.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| g.contains(w));
    if g == crate::i18n::tr("All").to_lowercase() {
        WHITE
    } else if has(&["anima", "infantil", "kids", "famíl", "famil"]) {
        BLUE
    } else if has(&["coméd", "comed", "roman"]) {
        PINK
    } else if has(&["fic", "sci", "document"]) {
        GREEN
    } else if has(&["fantas", "mistér", "myster", "music", "músic"]) {
        VIOLET
    } else if has(&["terror", "horror", "crime", "thriller", "suspense"]) {
        RED
    } else if has(&["ação", "acao", "action", "avent", "advent", "guerra", "war", "western", "faroeste"]) {
        CREAM
    } else {
        let sum = g.bytes().fold(7u32, |h, b| h.wrapping_mul(31).wrapping_add(b.into()));
        [BLUE, PINK, GREEN, VIOLET, RED, CREAM][(sum % 6) as usize]
    }
}

/// The same tears and tilt for a genre every time, so a strip never changes under the eye.
struct Tear(u32);

impl Tear {
    fn new(genre: &str) -> Self {
        Self(genre.bytes().fold(7, |h, b| h.wrapping_mul(31).wrapping_add(b.into())))
    }

    /// 0 to 1.
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        ((self.0 >> 8) % 1000) as f32 / 1000.0
    }
}

static FONTS: LazyLock<Arc<usvg::fontdb::Database>> = LazyLock::new(|| {
    let mut db = usvg::fontdb::Database::new();
    if let Some(font) = crate::assets::EmbeddedAssets::get("fonts/PermanentMarker-400.ttf") {
        db.load_font_data(font.data.into_owned());
    }
    // For the label, and for names in scripts the marker has no letters for.
    for path in ["fonts/Archivo-400.ttf", "fonts/Archivo-700.ttf", "fonts/ArchivoTitulo-800.ttf"] {
        if let Some(font) = crate::assets::EmbeddedAssets::get(path) {
            db.load_font_data(font.data.into_owned());
        }
    }
    Arc::new(db)
});

fn parse(svg: &str) -> Option<usvg::Tree> {
    let options = usvg::Options { fontdb: FONTS.clone(), ..Default::default() };
    usvg::Tree::from_str(svg, &options).ok()
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

struct Strip {
    image: Arc<RenderImage>,
    /// Size with the tilt, in design pixels.
    w: f32,
    h: f32,
}

/// How wide `text` is in an SVG with these font attributes.
fn text_width(text: &str, font: &str) -> f32 {
    let svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="4000" height="200"><text x="0" y="100" {font}>{}</text></svg>"#,
        escape(text)
    );
    parse(&svg).map_or(0.0, |t| t.root().abs_bounding_box().right())
}

/// Renders the SVG elements in `body`, `w` by `h`, turned by `angle` degrees.
fn raster(body: &str, w: f32, h: f32, angle: f32, zoom: f32) -> Option<Strip> {
    let (sin, cos) = (angle.abs().to_radians().sin(), angle.abs().to_radians().cos());
    let (full_w, full_h) = (w * cos + h * sin + 2.0, h * cos + w * sin + 2.0);
    let svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{full_w}" height="{full_h}"><g transform="translate({} {}) rotate({angle}) translate({} {})">{body}</g></svg>"#,
        full_w / 2.0,
        full_h / 2.0,
        -w / 2.0,
        -h / 2.0,
    );
    let tree = parse(&svg)?;
    let (pw, ph) = ((full_w * zoom).ceil() as u32, (full_h * zoom).ceil() as u32);
    let mut map = tiny_skia::Pixmap::new(pw, ph)?;
    resvg::render(&tree, tiny_skia::Transform::from_scale(zoom, zoom), &mut map.as_mut());
    // GPUI wants blue first and colour not multiplied by its alpha.
    let mut bytes = Vec::with_capacity(map.data().len());
    for p in map.pixels() {
        let c = p.demultiply();
        bytes.extend_from_slice(&[c.blue(), c.green(), c.red(), c.alpha()]);
    }
    let frame = Frame::new(ImageBuffer::from_raw(pw, ph, bytes)?);
    Some(Strip { image: Arc::new(RenderImage::new(vec![frame])), w: full_w, h: full_h })
}

fn draw(genre: &str, zoom: f32) -> Option<Strip> {
    let font = format!(r#"font-family="Permanent Marker, Archivo" font-size="{FONT}""#);
    let w = 24.0 + text_width(genre, &font) + 26.0;
    let mut tear = Tear::new(genre);
    let (mut left, mut right) = (Vec::new(), Vec::new());
    for i in 0..10 {
        let y = HEIGHT * i as f32 / 9.0;
        left.push((tear.next() * 9.0, y));
        right.push((w - tear.next() * 9.0, y));
    }
    let mut points = String::new();
    for (x, y) in left.iter().chain(right.iter().rev()) {
        let _ = write!(points, "{x:.1},{y:.1} ");
    }
    let lean = if genre.chars().next().is_some_and(|c| u32::from(c) % 2 == 1) { 1.0 } else { -1.0 };
    let angle = lean * (1.0 + tear.next() * 1.5);
    let body = format!(
        r##"<polygon points="{points}" fill="#{:06X}"/><text x="24" y="40" {font} fill="{INK}">{}</text>"##,
        colour(genre),
        escape(genre),
    );
    raster(&body, w, HEIGHT, angle, zoom)
}

const LABEL_W: f32 = 900.0;
const LABEL_PAD: f32 = 40.0;

/// Breaks `text` into at most three lines no wider than `max`.
fn wrap(text: &str, font: &str, max: f32) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for word in text.split_whitespace() {
        if let Some(line) = lines.last_mut() {
            let longer = format!("{line} {word}");
            if text_width(&longer, font) <= max {
                *line = longer;
                continue;
            }
            if lines.len() == 3 {
                lines[2].push('…');
                break;
            }
        }
        lines.push(word.to_string());
    }
    lines
}

fn draw_label(title: &str, fields: &[(&str, String)], zoom: f32) -> Option<Strip> {
    let inner = LABEL_W - LABEL_PAD * 2.0;
    let size = crate::ui::components::label::title_size(title, 66.0);
    let heavy = format!(
        r#"font-family="Archivo Titulo, Archivo" font-weight="800" font-size="{size}" letter-spacing="{}""#,
        size * -0.025
    );
    let lines = wrap(title, &heavy, inner);
    let mut body = String::new();
    let mut y = 28.0;
    for line in &lines {
        let base = y + size * 0.82;
        let _ = write!(body, r#"<text x="{LABEL_PAD}" y="{base}" {heavy}>{}</text>"#, escape(line));
        y += size * 1.04;
    }
    y += 18.0;
    let _ = write!(body, r#"<rect x="{LABEL_PAD}" y="{y}" width="{inner}" height="4"/>"#);
    let step = inner / fields.len().max(1) as f32;
    for (i, (name, value)) in fields.iter().enumerate() {
        let x = LABEL_PAD + step * i as f32;
        let _ = write!(
            body,
            r#"<text x="{x}" y="{}" font-family="Archivo" font-size="22">{}</text><text x="{x}" y="{}" font-family="Permanent Marker, Archivo" font-size="36">{}</text>"#,
            y + 38.0,
            escape(name),
            y + 80.0,
            escape(value)
        );
    }
    let h = y + 104.0;
    let body = format!(
        r##"<rect width="{LABEL_W}" height="{h}" rx="3" fill="#FFB000"/><g fill="#111111">{body}</g>"##
    );
    raster(&body, LABEL_W, h, -1.1, zoom)
}

/// The label over a paused film, `scale` times its usual size, with that size in window pixels.
pub fn paused_label(
    title: &str,
    fields: &[(&str, String)],
    metrics: &DisplayMetrics,
    scale: f32,
) -> Option<(Img, f32, f32)> {
    thread_local! {
        static LAST: RefCell<Option<(String, Option<Strip>)>> = const { RefCell::new(None) };
    }
    let zoom = metrics.d * DPI.get();
    let key = format!("{zoom}/{title}/{fields:?}");
    LAST.with_borrow_mut(|last| {
        if last.as_ref().is_none_or(|(k, _)| *k != key) {
            *last = Some((key, draw_label(title, fields, zoom)));
        }
        let strip = last.as_ref()?.1.as_ref()?;
        let (w, h) = (strip.w * metrics.d, strip.h * metrics.d);
        Some((img(strip.image.clone()).w(px(w * scale)).h(px(h * scale)), w, h))
    })
}

type Key = (String, u32);

thread_local! {
    static STRIPS: RefCell<HashMap<Key, Option<Strip>>> = RefCell::new(HashMap::new());
    static DPI: Cell<f32> = const { Cell::new(1.0) };
}

/// Call each frame with the window's pixel density, so strips are drawn as sharp as it can show.
pub fn set_dpi(dpi: f32) {
    DPI.set(dpi);
}

/// The strip for `genre`, `scale` times its usual size. It is `None` only for a name with nothing
/// to write.
pub fn tape(genre: &str, metrics: &DisplayMetrics, scale: f32) -> Option<Img> {
    tape_within(genre, metrics, scale, f32::MAX)
}

/// The same, made smaller if at its usual size it is wider than `max_w`, in design pixels.
pub fn tape_within(genre: &str, metrics: &DisplayMetrics, scale: f32, max_w: f32) -> Option<Img> {
    let genre = genre.trim();
    if genre.is_empty() {
        return None;
    }
    // One drawing serves every size of the focus animation.
    let zoom = metrics.d * DPI.get() * 1.16;
    let key = (genre.to_string(), (zoom * 100.0).round() as u32);
    STRIPS.with_borrow_mut(|strips| {
        if strips.len() > 400 {
            strips.clear();
        }
        let strip = strips.entry(key).or_insert_with(|| draw(genre, zoom)).as_ref()?;
        let size = metrics.d * scale * (max_w / strip.w).min(1.0);
        Some(img(strip.image.clone()).flex_shrink_0().w(px(strip.w * size)).h(px(strip.h * size)))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_genres_keep_their_colour_in_both_languages() {
        for (a, b) in [
            ("Animação", "Animation"),
            ("Comédia", "Comedy"),
            ("Ficção científica", "Science Fiction"),
            ("Fantasia", "Fantasy"),
            ("Terror", "Horror"),
            ("Ação", "Action"),
        ] {
            assert_eq!(colour(a), colour(b), "{a}");
        }
        assert_eq!(colour("Qualquer"), colour("Qualquer"));
    }

    #[test]
    fn a_strip_is_drawn_with_its_text_and_torn_ends() {
        let strip = draw("Comédia", 1.0).expect("drawn");
        assert!(strip.w > 120.0 && strip.h > HEIGHT, "{} {}", strip.w, strip.h);
        let px = strip.image.as_bytes(0).expect("pixels");
        let (mut ink, mut paper, mut clear) = (0, 0, 0);
        for p in px.chunks_exact(4) {
            match (p[3], p[2]) {
                (0, _) => clear += 1,
                (255, r) if r < 40 => ink += 1,
                (255, r) if r > 200 => paper += 1,
                _ => {}
            }
        }
        assert!(ink > 300 && paper > 3000 && clear > 100, "{ink} {paper} {clear}");
        // The same name is torn the same way.
        let again = draw("Comédia", 1.0).unwrap();
        assert_eq!(again.image.as_bytes(0), strip.image.as_bytes(0));
    }

    #[test]
    fn the_paused_label_wraps_long_titles_and_grows() {
        let fields = [("Faltam", "12 min".to_string()), ("Termina às", "22h05".to_string())];
        let short = draw_label("Sintel", &fields, 0.5).expect("drawn");
        let long = draw_label("Uma Longa Jornada até o Fim do Mundo e de Volta", &fields, 0.5).expect("drawn");
        assert!(long.h > short.h + 20.0, "{} {}", short.h, long.h);
        assert!(short.w > LABEL_W && short.w < LABEL_W + 20.0);
    }
}
