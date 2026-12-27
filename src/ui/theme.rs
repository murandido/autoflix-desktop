#![allow(dead_code)]

use crate::i18n::{tr, trf};
use chrono::{DateTime, Local};
use gpui::{Div, Hsla, Pixels, RenderImage, Styled, div, px, rgb};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, LazyLock, Mutex};

#[derive(Debug, Clone, Copy)]
pub struct ResolvedTheme {
    pub canvas: Hsla,
    pub surface: Hsla,
    pub surface_recessed: Hsla,
    pub surface_alt: Hsla,
    pub search_input_bg: Hsla,
    pub footer_hint_bg: Hsla,
    pub details_card_bg: Hsla,
    pub cast_card_bg: Hsla,
    pub nav_pill_bg: Hsla,
    pub nav_header_bg: Hsla,
    pub nav_scrolled: Hsla,
    pub popover_bg: Hsla,
    pub overlay_backdrop: Hsla,
    pub overlay_heavy: Hsla,
    pub card_placeholder: Hsla,
    pub badge_surface: Hsla,

    pub text_primary: Hsla,
    pub text_secondary: Hsla,
    pub text_muted: Hsla,
    pub text_subtle: Hsla,
    pub text_faint: Hsla,

    pub border_subtle: Hsla,
    pub border_faint: Hsla,
    pub border_medium: Hsla,
    pub border_strong: Hsla,

    pub pill_surface: Hsla,
    pub pill_hover: Hsla,
    pub input_selection: Hsla,

    pub accent: Hsla,
    pub accent_hover: Hsla,
    pub on_accent: Hsla,
    pub accent_tint: Hsla,
    pub accent_border: Hsla,

    pub emerald: Hsla,
    pub emerald_light: Hsla,
    pub emerald_tint: Hsla,
    pub emerald_border: Hsla,
    pub red: Hsla,
    pub red_light: Hsla,
    pub red_tint: Hsla,
    pub red_border: Hsla,
    pub amber: Hsla,
    pub amber_light: Hsla,
    pub amber_tint: Hsla,
    pub amber_border: Hsla,
    pub blue_light: Hsla,
    pub blue_tint: Hsla,
    pub blue_border: Hsla,
    pub rose: Hsla,
    pub rose_tint: Hsla,
    pub rose_border: Hsla,
}

fn rgb_with_alpha(hex: u32, alpha: f32) -> Hsla {
    let mut c: Hsla = rgb(hex).into();
    c.a = alpha.clamp(0.0, 1.0);
    c
}

impl ResolvedTheme {
    /// The one look Autoflix has. docs/identidade.md says what each colour is for.
    pub fn autoflix() -> Self {
        Self {
            canvas: rgb(0x0F0F10).into(),
            surface: rgb(0x1B1B1D).into(),
            surface_recessed: rgb(0x141415).into(),
            surface_alt: rgb(0x171719).into(),
            search_input_bg: rgb(0x141415).into(),
            footer_hint_bg: rgb(0x141415).into(),
            details_card_bg: rgb(0x1B1B1D).into(),
            cast_card_bg: rgb(0x1B1B1D).into(),
            nav_pill_bg: rgb(0x242427).into(),
            nav_header_bg: rgb_with_alpha(0x0F0F10, 0.40),
            nav_scrolled: rgb_with_alpha(0x0F0F10, 0.95),
            popover_bg: rgb(0x1E1E21).into(),
            overlay_backdrop: rgb_with_alpha(0x000000, 0.84),
            overlay_heavy: rgb_with_alpha(0x000000, 0.90),
            card_placeholder: rgb(0x1E1E21).into(),
            badge_surface: rgb(0x242427).into(),
            text_primary: rgb(0xF4F4F2).into(),
            text_secondary: rgb(0xC2C2BF).into(),
            text_muted: rgb(0xA9A9A6).into(),
            text_subtle: rgb(0x90908D).into(),
            text_faint: rgb(0x7F7F7C).into(),
            border_subtle: rgb_with_alpha(0xFFFFFF, 0.12),
            border_faint: rgb_with_alpha(0xFFFFFF, 0.08),
            border_medium: rgb_with_alpha(0xFFFFFF, 0.18),
            border_strong: rgb_with_alpha(0xFFFFFF, 0.32),
            pill_surface: rgb_with_alpha(0xFFFFFF, 0.09),
            // What the pointer or the keyboard is on in a dialog: amber, dark enough for white text.
            pill_hover: rgb(0x7A5500).into(),
            input_selection: rgb_with_alpha(0xFFB000, 0.35),
            accent: rgb(0xFFB000).into(),
            accent_hover: rgb(0xFFC23D).into(),
            on_accent: rgb(0x111111).into(),
            accent_tint: rgb_with_alpha(0xFFB000, 0.16),
            accent_border: rgb_with_alpha(0xFFB000, 0.50),
            emerald: rgb(0xFFB000).into(),
            emerald_light: rgb(0xFFB000).into(),
            emerald_tint: rgb_with_alpha(0xFFB000, 0.14),
            emerald_border: rgb_with_alpha(0xFFB000, 0.35),
            red: rgb(0xE2735F).into(),
            red_light: rgb(0xF09483).into(),
            red_tint: rgb_with_alpha(0xE2735F, 0.14),
            red_border: rgb_with_alpha(0xE2735F, 0.40),
            amber: rgb(0xFFB000).into(),
            amber_light: rgb(0xFFC23D).into(),
            amber_tint: rgb_with_alpha(0xFFB000, 0.14),
            amber_border: rgb_with_alpha(0xFFB000, 0.40),
            blue_light: rgb(0x8FC4E6).into(),
            blue_tint: rgb_with_alpha(0x6FB1DC, 0.14),
            blue_border: rgb_with_alpha(0x6FB1DC, 0.35),
            rose: rgb(0xE79BBD).into(),
            rose_tint: rgb_with_alpha(0xE79BBD, 0.14),
            rose_border: rgb_with_alpha(0xE79BBD, 0.40),
        }
    }
}

static ACTIVE_THEME: LazyLock<ResolvedTheme> = LazyLock::new(ResolvedTheme::autoflix);

pub fn active_theme() -> &'static ResolvedTheme {
    &ACTIVE_THEME
}

pub fn interface_font() -> &'static str {
    FONT_SANS
}

static ACTIVE_FONT_SCALE_BITS: AtomicU32 = AtomicU32::new(1.0_f32.to_bits());

pub fn set_active_font_scale(factor: f32) {
    let clamped = if factor.is_finite() {
        factor.clamp(0.80, 1.75)
    } else {
        1.0
    };
    ACTIVE_FONT_SCALE_BITS.store(clamped.to_bits(), Ordering::Relaxed);
}

pub fn active_font_scale() -> f32 {
    f32::from_bits(ACTIVE_FONT_SCALE_BITS.load(Ordering::Relaxed))
}

/// The dialogs were drawn for a desk; this is what makes them readable from a sofa.
const FROM_AFAR: f32 = 1.3;

/// Scales a base font pixel size using the independent font-scale preference.
pub fn ft(base_px: f32) -> f32 {
    (base_px * FROM_AFAR * active_font_scale()).round()
}

/// Scales a base line height using the independent font-scale preference.
pub fn flh(base_lh: f32) -> f32 {
    (base_lh * FROM_AFAR * active_font_scale()).round()
}

pub mod colors {
    use super::*;
    pub use super::with_alpha;

    pub fn canvas() -> Hsla {
        active_theme().canvas
    }

    pub fn surface() -> Hsla {
        active_theme().surface
    }

    pub fn modal_wizard() -> Hsla {
        active_theme().surface_recessed
    }

    pub fn modal_dashboard() -> Hsla {
        active_theme().surface
    }

    pub fn modal_dashboard_header() -> Hsla {
        active_theme().surface_recessed
    }

    pub fn modal_edit_images() -> Hsla {
        active_theme().surface
    }

    pub fn modal_media_info() -> Hsla {
        active_theme().surface
    }

    pub fn search_input_bg() -> Hsla {
        active_theme().search_input_bg
    }

    pub fn footer_hint_bg() -> Hsla {
        active_theme().footer_hint_bg
    }

    pub fn details_card_bg() -> Hsla {
        active_theme().details_card_bg
    }

    pub fn cast_card_bg() -> Hsla {
        active_theme().cast_card_bg
    }

    pub fn nav_pill_bg() -> Hsla {
        active_theme().nav_pill_bg
    }

    pub fn nav_header_bg() -> Hsla {
        active_theme().nav_header_bg
    }

    pub fn overlay_backdrop() -> Hsla {
        active_theme().overlay_backdrop
    }

    pub fn overlay_heavy() -> Hsla {
        active_theme().overlay_heavy
    }

    pub fn card_placeholder() -> Hsla {
        active_theme().card_placeholder
    }

    pub fn badge_surface() -> Hsla {
        active_theme().badge_surface
    }

    pub fn white() -> Hsla {
        rgb(0xFFFFFF).into()
    }

    pub fn black() -> Hsla {
        rgb(0x000000).into()
    }

    pub fn accent() -> Hsla {
        active_theme().accent
    }

    pub fn accent_hover() -> Hsla {
        active_theme().accent_hover
    }

    pub fn on_accent() -> Hsla {
        active_theme().on_accent
    }

    pub fn accent_tint() -> Hsla {
        active_theme().accent_tint
    }

    pub fn accent_border() -> Hsla {
        active_theme().accent_border
    }

    pub fn emerald() -> Hsla {
        active_theme().emerald
    }

    pub fn emerald_light() -> Hsla {
        active_theme().emerald_light
    }

    pub fn cyan() -> Hsla {
        rgb(0x06B6D4).into()
    }

    pub fn cyan_light() -> Hsla {
        rgb(0x22D3EE).into()
    }

    pub fn amber() -> Hsla {
        active_theme().amber
    }

    pub fn amber_light() -> Hsla {
        active_theme().amber_light
    }

    pub fn rose() -> Hsla {
        active_theme().rose
    }

    pub fn red() -> Hsla {
        active_theme().red
    }

    pub fn red_light() -> Hsla {
        active_theme().red_light
    }

    pub fn indigo_pill() -> Hsla {
        rgb(0x5C5BF5).into()
    }

    pub fn cream_badge() -> Hsla {
        rgb(0xEDE4D3).into()
    }

    pub fn blue_light() -> Hsla {
        active_theme().blue_light
    }

    pub fn purple_light() -> Hsla {
        rgb(0xC084FC).into()
    }

    pub fn text_primary() -> Hsla {
        active_theme().text_primary
    }

    pub fn text_secondary() -> Hsla {
        active_theme().text_secondary
    }

    pub fn text_muted() -> Hsla {
        active_theme().text_muted
    }

    pub fn text_subtle() -> Hsla {
        active_theme().text_subtle
    }

    pub fn text_faint() -> Hsla {
        active_theme().text_faint
    }

    pub fn border_subtle() -> Hsla {
        active_theme().border_subtle
    }

    pub fn border_faint() -> Hsla {
        active_theme().border_faint
    }

    pub fn border_medium() -> Hsla {
        active_theme().border_medium
    }

    pub fn border_strong() -> Hsla {
        active_theme().border_strong
    }

    pub fn pill_surface() -> Hsla {
        active_theme().pill_surface
    }

    pub fn pill_hover() -> Hsla {
        active_theme().pill_hover
    }

    pub fn popover_bg() -> Hsla {
        active_theme().popover_bg
    }

    pub fn nav_scrolled() -> Hsla {
        active_theme().nav_scrolled
    }

    pub fn input_selection() -> Hsla {
        active_theme().input_selection
    }

    pub fn ink_alpha(alpha: f32) -> Hsla {
        let t = active_theme();
        with_alpha(t.text_primary, alpha)
    }

    pub fn canvas_alpha(alpha: f32) -> Hsla {
        with_alpha(active_theme().canvas, alpha)
    }

    pub fn media_scrim(alpha: f32) -> Hsla {
        with_alpha(active_theme().canvas, alpha)
    }

    pub fn emerald_tint() -> Hsla {
        active_theme().emerald_tint
    }

    pub fn emerald_border() -> Hsla {
        active_theme().emerald_border
    }

    pub fn red_tint() -> Hsla {
        active_theme().red_tint
    }

    pub fn red_border() -> Hsla {
        active_theme().red_border
    }

    pub fn amber_tint() -> Hsla {
        active_theme().amber_tint
    }

    pub fn amber_border() -> Hsla {
        active_theme().amber_border
    }

    pub fn blue_tint() -> Hsla {
        active_theme().blue_tint
    }

    pub fn blue_border() -> Hsla {
        active_theme().blue_border
    }

    pub fn rose_tint() -> Hsla {
        active_theme().rose_tint
    }

    pub fn rose_border() -> Hsla {
        active_theme().rose_border
    }
}

pub mod radii {
    use super::*;
    pub fn wizard() -> Pixels {
        px(4.)
    }
    pub fn details_card() -> Pixels {
        px(4.)
    }
    pub fn media_card() -> Pixels {
        px(3.)
    }
    pub fn modal() -> Pixels {
        px(4.)
    }
    pub fn control() -> Pixels {
        px(3.)
    }
    pub fn small() -> Pixels {
        px(3.)
    }
    pub fn pill() -> Pixels {
        px(3.)
    }
}

pub const FONT_SANS: &str = "Archivo";
/// Figures and technical text: the same family, so nothing in the interface looks like code.
pub const FONT_MONO: &str = FONT_SANS;
/// Printed titles, wider than the text.
pub const FONT_TITLE: &str = "Archivo Titulo";
/// What someone would have written by hand: genre tapes and the label's values.
pub const FONT_MARKER: &str = "Permanent Marker";

pub fn lerp_f32(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t.clamp(0.0, 1.0)
}

pub fn lerp_hsla(a: Hsla, b: Hsla, t: f32) -> Hsla {
    let t = t.clamp(0.0, 1.0);
    let mut c_a = a;
    let c_b = b;
    c_a.h = lerp_f32(c_a.h, c_b.h, t);
    c_a.s = lerp_f32(c_a.s, c_b.s, t);
    c_a.l = lerp_f32(c_a.l, c_b.l, t);
    c_a.a = lerp_f32(c_a.a, c_b.a, t);
    c_a
}

pub fn with_alpha(mut c: Hsla, a: f32) -> Hsla {
    c.a = a.clamp(0.0, 1.0);
    c
}

/// Blends cleanly from a near-neutral dark color into `target` using `target`'s hue
/// so fade-in transitions never swing through unrelated hues.
pub fn blend_from_neutral(target: Hsla, neutral: Hsla, t: f32) -> Hsla {
    let t = t.clamp(0.0, 1.0);
    if t <= 0.001 {
        return neutral;
    }
    Hsla {
        h: target.h,
        s: lerp_f32(0.0, target.s, t),
        l: lerp_f32(neutral.l, target.l, t),
        a: lerp_f32(neutral.a, target.a, t),
    }
}

#[derive(Debug, Clone, Copy)]
pub struct AmbientPagePalette {
    pub hero_base: Hsla,
    pub page_mid: Hsla,
    pub page_deep: Hsla,
    pub card_bg: Hsla,
    pub card_placeholder: Hsla,
    pub nav_scrolled: Hsla,
    pub is_tinted: bool,
}

impl AmbientPagePalette {
    pub fn neutral() -> Self {
        let th = active_theme();
        Self {
            hero_base: th.canvas,
            page_mid: th.canvas,
            page_deep: th.canvas,
            card_bg: th.details_card_bg,
            card_placeholder: th.card_placeholder,
            nav_scrolled: th.nav_scrolled,
            is_tinted: false,
        }
    }

    /// The extracted palette as pages use it, with its translucent parts.
    pub fn adapt_to_active_theme(&self) -> Self {
        if !self.is_tinted {
            return Self::neutral();
        }
        Self {
            card_bg: with_alpha(self.card_bg, 0.74),
            nav_scrolled: with_alpha(self.nav_scrolled, 0.93),
            ..*self
        }
    }

    pub fn blend_from_neutral(&self, t: f32) -> Self {
        let base = Self::neutral();
        if !self.is_tinted || t <= 0.001 {
            return base;
        }
        let adapted = self.adapt_to_active_theme();
        if t >= 0.999 {
            return adapted;
        }
        Self {
            hero_base: blend_from_neutral(adapted.hero_base, base.hero_base, t),
            page_mid: blend_from_neutral(adapted.page_mid, base.page_mid, t),
            page_deep: blend_from_neutral(adapted.page_deep, base.page_deep, t),
            card_bg: blend_from_neutral(adapted.card_bg, base.card_bg, t),
            card_placeholder: blend_from_neutral(adapted.card_placeholder, base.card_placeholder, t),
            nav_scrolled: blend_from_neutral(adapted.nav_scrolled, base.nav_scrolled, t),
            is_tinted: true,
        }
    }

    /// Elevated floating popover / menu background following this page's ambient palette.
    pub fn popover_bg(&self) -> Hsla {
        let th = active_theme();
        if !self.is_tinted {
            return th.popover_bg;
        }
        let adapted = self.adapt_to_active_theme();
        let mut c = lerp_hsla(adapted.hero_base, adapted.card_bg, 0.70);
        c.l = (c.l + 0.024).clamp(0.11, 0.21);
        c.a = 0.96;
        c
    }

    /// Ambient-matched border for floating menus and dropdown panels.
    pub fn popover_border(&self) -> Hsla {
        let th = active_theme();
        if !self.is_tinted {
            return th.border_strong;
        }
        let adapted = self.adapt_to_active_theme();
        let mut b = lerp_hsla(adapted.card_placeholder, colors::white(), 0.20);
        b.a = 0.42;
        b
    }
}

static AMBIENT_PALETTE_CACHE: LazyLock<Mutex<HashMap<String, AmbientPagePalette>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub fn get_cached_ambient_palette(uri: &str) -> Option<AmbientPagePalette> {
    AMBIENT_PALETTE_CACHE
        .lock()
        .ok()
        .and_then(|g| g.get(uri).copied())
}

pub fn extract_and_cache_ambient_palette(
    uri: &str,
    image: &Arc<RenderImage>,
) -> AmbientPagePalette {
    if let Some(hit) = get_cached_ambient_palette(uri) {
        return hit;
    }
    let sz = image.size(0);
    let pal = image
        .as_bytes(0)
        .map(|bgra| extract_ambient_palette_from_bgra(bgra, sz.width.0 as u32, sz.height.0 as u32))
        .unwrap_or_else(AmbientPagePalette::neutral);
    if let Ok(mut cache) = AMBIENT_PALETTE_CACHE.lock() {
        if cache.len() >= 192 {
            cache.clear();
        }
        cache.insert(uri.to_string(), pal);
    }
    pal
}

#[inline]
fn rgb_to_hsl(r: f32, g: f32, b: f32) -> (f32, f32, f32) {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) * 0.5;
    let d = max - min;
    if d <= 1e-5 {
        return (0.0, 0.0, l);
    }
    let s = if l > 0.5 {
        d / (2.0 - max - min)
    } else {
        d / (max + min)
    };
    let mut h = if (max - r).abs() < 1e-6 {
        (g - b) / d + if g < b { 6.0 } else { 0.0 }
    } else if (max - g).abs() < 1e-6 {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    h /= 6.0;
    (h.clamp(0.0, 1.0), s.clamp(0.0, 1.0), l.clamp(0.0, 1.0))
}

#[derive(Clone, Copy, Default)]
struct HueBucket {
    weight: f32,
    r_sum: f32,
    g_sum: f32,
    b_sum: f32,
}

/// Extracts a rich, dark cinematic ambient palette from a decoded GPUI BGRA image buffer.
pub fn extract_ambient_palette_from_bgra(
    bgra: &[u8],
    width: u32,
    height: u32,
) -> AmbientPagePalette {
    let w = width as usize;
    let h = height as usize;
    if w == 0 || h == 0 || bgra.len() < w * h * 4 {
        return AmbientPagePalette::neutral();
    }

    const BUCKETS: usize = 24;
    let mut bins = [HueBucket::default(); BUCKETS];
    let mut chromatic_total = 0.0f32;
    let mut total_weight = 0.0f32;

    let step_x = (w / 48).max(1);
    let step_y = (h / 27).max(1);

    for y in (0..h).step_by(step_y) {
        let y_frac = y as f32 / h as f32;
        let row_w = if y_frac > 0.35 { 1.25 } else { 0.95 };
        let row_off = y * w * 4;
        for x in (0..w).step_by(step_x) {
            let idx = row_off + x * 4;
            let a = bgra[idx + 3];
            if a < 128 {
                continue;
            }
            let b = bgra[idx] as f32 / 255.0;
            let g = bgra[idx + 1] as f32 / 255.0;
            let r = bgra[idx + 2] as f32 / 255.0;

            let (hue, sat, lum) = rgb_to_hsl(r, g, b);
            // Ignore pure clipped highlights and near-black shadow floor
            if lum < 0.035 || lum > 0.94 {
                continue;
            }

            let lum_pref = 1.0 - ((lum - 0.36).abs() * 1.15).clamp(0.0, 0.72);
            let sample_w = row_w * lum_pref;
            total_weight += sample_w;

            if sat >= 0.08 {
                let chroma_boost = 0.35 + sat.powf(1.1) * 3.2;
                let cw = sample_w * chroma_boost;
                let bi = ((hue * BUCKETS as f32).floor() as usize).min(BUCKETS - 1);
                bins[bi].weight += cw;
                bins[bi].r_sum += r * cw;
                bins[bi].g_sum += g * cw;
                bins[bi].b_sum += b * cw;
                chromatic_total += cw;
            }
        }
    }

    if total_weight <= 0.001 || chromatic_total < total_weight * 0.14 {
        return AmbientPagePalette::neutral();
    }

    // Score each bucket with neighbor smoothing to avoid 360-deg wrap boundary jitter
    let mut best_i = 0usize;
    let mut best_score = -1.0f32;
    for i in 0..BUCKETS {
        let prev = (i + BUCKETS - 1) % BUCKETS;
        let next = (i + 1) % BUCKETS;
        let smoothed = bins[i].weight + 0.35 * (bins[prev].weight + bins[next].weight);
        if smoothed > best_score {
            best_score = smoothed;
            best_i = i;
        }
    }

    let prev = (best_i + BUCKETS - 1) % BUCKETS;
    let next = (best_i + 1) % BUCKETS;
    let mut w_sum = bins[best_i].weight;
    let mut r_sum = bins[best_i].r_sum;
    let mut g_sum = bins[best_i].g_sum;
    let mut b_sum = bins[best_i].b_sum;
    for nb in [prev, next] {
        let nw = bins[nb].weight * 0.35;
        if bins[nb].weight > 0.0 {
            w_sum += nw;
            r_sum += bins[nb].r_sum * 0.35;
            g_sum += bins[nb].g_sum * 0.35;
            b_sum += bins[nb].b_sum * 0.35;
        }
    }

    if w_sum <= 1e-5 {
        return AmbientPagePalette::neutral();
    }

    let (h_dom, s_dom, _) = rgb_to_hsl(
        (r_sum / w_sum).clamp(0.0, 1.0),
        (g_sum / w_sum).clamp(0.0, 1.0),
        (b_sum / w_sum).clamp(0.0, 1.0),
    );
    if s_dom < 0.06 {
        return AmbientPagePalette::neutral();
    }

    // Rich dark moody theater tones matching reference screenshots (never neon, high contrast for white text)
    let s_ambient = (s_dom * 0.78).clamp(0.20, 0.58);
    // Cool hues (blue/violet ~ 0.55..0.80) stay perceptually darker at same L than warm yellow/green
    let cool_boost = if (0.55..=0.80).contains(&h_dom) {
        0.022
    } else if (0.14..=0.42).contains(&h_dom) {
        -0.004
    } else {
        0.008
    };
    let hero_l = (0.095 + cool_boost + (s_ambient - 0.25).max(0.0) * 0.032).clamp(0.085, 0.132);
    let mid_l = (hero_l * 0.76).clamp(0.060, 0.098);
    let deep_l = (hero_l * 0.52).clamp(0.042, 0.068);

    AmbientPagePalette {
        hero_base: Hsla {
            h: h_dom,
            s: s_ambient,
            l: hero_l,
            a: 1.0,
        },
        page_mid: Hsla {
            h: h_dom,
            s: (s_ambient * 0.88).clamp(0.14, 0.52),
            l: mid_l,
            a: 1.0,
        },
        page_deep: Hsla {
            h: h_dom,
            s: (s_ambient * 0.74).clamp(0.10, 0.44),
            l: deep_l,
            a: 1.0,
        },
        card_bg: Hsla {
            h: h_dom,
            s: (s_ambient * 0.62).clamp(0.10, 0.38),
            l: (hero_l + 0.046).clamp(0.11, 0.18),
            a: 0.74,
        },
        card_placeholder: Hsla {
            h: h_dom,
            s: (s_ambient * 0.56).clamp(0.08, 0.34),
            l: (hero_l + 0.056).clamp(0.12, 0.19),
            a: 1.0,
        },
        nav_scrolled: Hsla {
            h: h_dom,
            s: (s_ambient * 0.90).clamp(0.15, 0.52),
            l: (hero_l * 0.90).clamp(0.068, 0.115),
            a: 0.93,
        },
        is_tinted: true,
    }
}

/// A button's background: solid, square-cornered and a little larger under the pointer. It sits
/// inside a fixed-size `relative()` button, so growing never shifts the elements around it.
pub fn hover_pill_layer(hover_t: f32, grow_px: f32, radius: Pixels, bg: Hsla) -> Div {
    let grow = lerp_f32(0.0, grow_px, hover_t);
    div()
        .absolute()
        .inset(px(-grow))
        .rounded(radius)
        .bg(bg)
}

#[derive(Debug, Clone, Copy)]
pub struct DisplayMetrics {
    /// Window pixels per pixel of the design, which is drawn at 1920 by 1080 (see docs/identidade.md).
    pub d: f32,
    pub vw: f32,
    pub vh: f32,
    pub scale: f32,
    pub text_scale: f32,
    pub page_pad_x: f32,
    pub section_gap: f32,
    pub nav_height: f32,
    pub nav_pill_h: f32,
    pub hero_height: f32,
    pub details_hero_height: f32,
    pub cw_card_w: f32,
    pub cw_card_h: f32,
    pub rec_card_w: f32,
    pub rec_card_h: f32,
    /// Home's card size setting as a factor (1.0 = usual size).
    pub home_card_factor: f32,
    pub poster_cols: u16,
    pub poster_card_h: f32,
    pub wide_cols: u16,
    pub wide_card_h: f32,
    pub btn_h: f32,
    pub btn_px: f32,
    pub circle_btn: f32,
    pub section_title_px: f32,
    pub card_title_px: f32,
    pub card_sub_px: f32,
}

impl DisplayMetrics {
    /// `px` of the 1920 by 1080 design, on this window.
    pub fn d(&self, px: f32) -> f32 {
        (px * self.d).round()
    }

    /// Metrics for the page beside the side bar, and the bar's width.
    pub fn for_page(
        vw: f32,
        vh: f32,
        home_prefs: &crate::backend::models::UserHomePreferences,
    ) -> (Self, f32) {
        let whole = Self::compute_for(vw, vh, home_prefs);
        let rail = whole.d(crate::ui::components::side_bar::CLOSED);
        (Self { d: whole.d, ..Self::compute_for(vw - rail, vh, home_prefs) }, rail)
    }

    /// The same, with controls and text `by` times as large.
    pub fn larger(&self, by: f32) -> Self {
        Self {
            scale: self.scale * by,
            text_scale: self.text_scale * by,
            section_title_px: self.section_title_px * by,
            card_title_px: self.card_title_px * by,
            card_sub_px: self.card_sub_px * by,
            ..self.clone()
        }
    }

    pub fn s(&self, base_px: f32) -> f32 {
        (base_px * self.scale).round()
    }

    pub fn t(&self, base_px: f32) -> f32 {
        (base_px * self.text_scale).round()
    }

    pub fn lh(&self, base_lh: f32) -> f32 {
        (base_lh * self.text_scale).round()
    }

    pub fn compute_for(
        vw: f32,
        vh: f32,
        home_prefs: &crate::backend::models::UserHomePreferences,
    ) -> Self {
        let norm = home_prefs.normalized();
        let scale = norm.ui_scale.factor(vw).clamp(0.80, 1.45);
        // The design fits the window whichever side is tighter; the size setting is on top.
        let chosen = norm.ui_scale.factor(vw)
            / crate::backend::models::UiScaleMode::Auto.factor(vw);
        let d = ((vw / 1920.0).min(vh / 1080.0) * chosen).clamp(0.5, 2.6);
        let font_scale = norm.font_scale.factor().clamp(0.80, 1.50);
        let text_scale = (scale * font_scale).clamp(0.80, 1.75);
        let home_hero_factor = (norm.home_hero_height_pct as f32) / 100.0;
        let details_hero_factor = (norm.details_hero_height_pct as f32) / 100.0;

        let page_pad_x = (32.0 * scale).clamp(20.0, 56.0);
        let section_gap = (28.0 * scale).round();
        // An app-drawn title bar sits on the top nav's background, so the nav grows by its height.
        let nav_height =
            (20.0 * scale).round() + crate::ui::widgets::window_frame::title_bar_height();
        let nav_pill_h = (34.0 * scale).round();

        // Hero banner fills most of the viewport while keeping the first slider peeking clearly
        let hero_peek = (205.0 * scale).clamp(155.0, 290.0);
        let base_hero_height = (vh - hero_peek).max(460.0);
        let hero_height = (base_hero_height * home_hero_factor).max(290.0).round();

        let details_peek = (172.0 * scale).clamp(135.0, 240.0);
        let base_details_hero = (vh - details_peek).max(480.0);
        let details_hero_height = (base_details_hero * details_hero_factor).max(300.0).round();

        // Continue Watching and poster grids scale proportionally so changing resolution scale
        // visibly adjusts card count, size, typography, and spacing.
        let usable_w = (vw - page_pad_x * 2.0).max(720.0);
        let cw_gap = (18.0 * scale).round();
        let cw_visible = (usable_w / (385.0 * scale)).clamp(2.2, 5.4);
        // Home's rows can be made smaller (more cards on screen) or larger than usual.
        let home_card_factor = norm.home_card_size_pct as f32 / 100.0;
        let cw_card_w = (((usable_w - cw_gap * (cw_visible - 1.0)) / cw_visible)
            .clamp(250.0, 620.0)
            * home_card_factor)
            .max(140.0)
            .round();
        let cw_card_h = (cw_card_w * 9.0 / 16.0).round();

        let target_poster_w = (225.0 * scale).clamp(160.0, 360.0);
        let poster_cols = (usable_w / target_poster_w)
            .floor()
            .clamp(3.0, 8.0) as u16;
        let poster_gap = (18.0 * scale).round();
        let grid_col_w = ((usable_w - poster_gap * (poster_cols as f32 - 1.0))
            / poster_cols as f32)
            .max(120.0);
        let poster_card_h = (grid_col_w * 1.5).round();

        let rec_visible = (poster_cols as f32 - 0.35).max(2.6);
        let rec_card_w = (((usable_w - poster_gap * (rec_visible.floor())) / rec_visible)
            .clamp(165.0, 390.0)
            * home_card_factor)
            .max(90.0)
            .round();
        let rec_card_h = (rec_card_w * 1.5).round();

        let wide_cols = (usable_w / (345.0 * scale).clamp(240.0, 520.0))
            .floor()
            .clamp(2.0, 6.0) as u16;
        let wide_col_w =
            ((usable_w - poster_gap * (wide_cols as f32 - 1.0)) / wide_cols as f32).max(180.0);
        let wide_card_h = (wide_col_w * (9.0 / 16.0)).round();

        Self {
            d,
            vw,
            vh,
            scale,
            text_scale,
            page_pad_x: page_pad_x.round(),
            section_gap,
            nav_height,
            nav_pill_h,
            hero_height,
            details_hero_height,
            cw_card_w,
            cw_card_h,
            rec_card_w,
            rec_card_h,
            home_card_factor,
            poster_cols,
            poster_card_h,
            wide_cols,
            wide_card_h,
            btn_h: (40.0 * scale).round(),
            btn_px: (24.0 * scale).round(),
            circle_btn: (40.0 * scale).round(),
            section_title_px: (20.0 * text_scale).round(),
            card_title_px: (14.0 * text_scale).round(),
            card_sub_px: (11.5 * text_scale).round(),
        }
    }
}

pub fn format_runtime_hm(duration_minutes: i64) -> String {
    if duration_minutes <= 0 {
        return String::new();
    }
    let hours = duration_minutes / 60;
    let mins = duration_minutes % 60;
    if hours > 0 {
        trf("{}h {}m", &[&hours, &mins])
    } else {
        trf("{}m", &[&mins])
    }
}

pub fn format_duration_colon(total_seconds: i64) -> String {
    if total_seconds <= 0 {
        return "0:00".to_string();
    }
    let hours = total_seconds / 3600;
    let mins = (total_seconds % 3600) / 60;
    let secs = total_seconds % 60;
    if hours > 0 {
        format!("{}:{:02}:{:02}", hours, mins, secs)
    } else {
        format!("{}:{:02}", mins, secs)
    }
}

pub fn format_end_time(remaining_seconds: i64) -> String {
    if remaining_seconds <= 0 {
        return String::new();
    }
    let end = Local::now() + chrono::Duration::seconds(remaining_seconds);
    end.format(tr("Ends at %-I:%M %P")).to_string()
}

/// The time of day `seconds` from now: "22h05", or "10:05 pm" in English.
pub fn clock_in(seconds: i64) -> String {
    let at = Local::now() + chrono::Duration::seconds(seconds);
    at.format(tr("%-I:%M %P")).to_string()
}

pub fn format_ticks_hms(ticks: i64) -> String {
    let total_secs = (ticks / 10_000_000).max(0);
    format_duration_colon(total_secs)
}

/// A number written the way the interface's language writes decimals.
pub fn decimal(value: f64, places: usize) -> String {
    format!("{value:.places$}").replace('.', tr("."))
}

pub fn format_bytes(bytes: Option<i64>) -> String {
    let Some(b) = bytes else {
        return tr("Unknown").to_string();
    };
    if b <= 0 {
        return "0 B".to_string();
    }
    let gb = b as f64 / (1024.0 * 1024.0 * 1024.0);
    if gb >= 1.0 {
        return trf("{} GB", &[&decimal(gb, 2)]);
    }
    let mb = b as f64 / (1024.0 * 1024.0);
    if mb >= 1.0 {
        return trf("{} MB", &[&decimal(mb, 1)]);
    }
    let kb = b as f64 / 1024.0;
    trf("{} KB", &[&format!("{kb:.0}")])
}

pub fn format_kbps(bitrate: Option<i64>) -> String {
    let Some(bps) = bitrate else {
        return "—".to_string();
    };
    if bps <= 0 {
        return "—".to_string();
    }
    let mbps = bps as f64 / 1_000_000.0;
    if mbps >= 1.0 {
        trf("{} Mbps", &[&format!("{mbps:.1}")])
    } else {
        trf("{} kbps", &[&(bps / 1000)])
    }
}

pub fn format_relative_iso(iso: &str) -> String {
    let Ok(dt) = DateTime::parse_from_rfc3339(iso) else {
        return iso.to_string();
    };
    let local: DateTime<Local> = dt.with_timezone(&Local);
    let diff = Local::now().signed_duration_since(local);
    if diff.num_seconds() < 60 {
        tr("Just now").to_string()
    } else if diff.num_minutes() < 60 {
        trf("{}m ago", &[&diff.num_minutes()])
    } else if diff.num_hours() < 24 {
        trf("{}h ago", &[&diff.num_hours()])
    } else if diff.num_days() < 30 {
        trf("{}d ago", &[&diff.num_days()])
    } else {
        local.format(tr("%b %d, %Y")).to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn metrics_at_scale(vw: f32, vh: f32, ui_scale: UiScaleMode) -> DisplayMetrics {
        let prefs = crate::backend::models::UserHomePreferences {
            ui_scale,
            ..Default::default()
        };
        DisplayMetrics::compute_for(vw, vh, &prefs)
    }
    use crate::backend::models::UiScaleMode;

    #[test]
    fn display_metrics_scales_hero_cards_and_targets_across_presets() {
        let m_compact = metrics_at_scale(1920.0, 1080.0, UiScaleMode::Compact);
        let m_std = metrics_at_scale(1920.0, 1080.0, UiScaleMode::Standard);
        let m_large = metrics_at_scale(1920.0, 1080.0, UiScaleMode::Large);
        let m_xl = metrics_at_scale(1920.0, 1080.0, UiScaleMode::ExtraLarge);
        let desktop_900 = metrics_at_scale(1440.0, 900.0, UiScaleMode::Auto);

        assert!(desktop_900.hero_height > 660.0 && desktop_900.hero_height < 740.0);
        assert!(m_std.rec_card_w >= 210.0);
        assert!(m_std.cw_card_w >= 340.0);

        // Each UI scale step produces a clear monotonic progression across UI metrics
        assert!(m_compact.btn_h < m_std.btn_h);
        assert!(m_std.btn_h < m_large.btn_h);
        assert!(m_large.btn_h < m_xl.btn_h);
        assert!(m_compact.nav_pill_h < m_std.nav_pill_h && m_std.nav_pill_h < m_xl.nav_pill_h);
        assert!(m_compact.card_title_px < m_std.card_title_px && m_std.card_title_px < m_xl.card_title_px);
        assert!(m_compact.cw_card_w < m_std.cw_card_w && m_std.cw_card_w < m_xl.cw_card_w);
        assert!(m_compact.poster_cols > m_xl.poster_cols);
    }

    #[test]
    fn hero_and_details_height_sliders_scale_independently() {
        let mut prefs = crate::backend::models::UserHomePreferences::default();
        let full = DisplayMetrics::compute_for(1920.0, 1080.0, &prefs);

        prefs.home_hero_height_pct = 55;
        let compact_home = DisplayMetrics::compute_for(1920.0, 1080.0, &prefs);
        assert!(compact_home.hero_height < full.hero_height - 300.0);
        assert_eq!(compact_home.details_hero_height, full.details_hero_height);

        prefs.home_hero_height_pct = 100;
        prefs.details_hero_height_pct = 50;
        let compact_details = DisplayMetrics::compute_for(1920.0, 1080.0, &prefs);
        assert_eq!(compact_details.hero_height, full.hero_height);
        assert!(compact_details.details_hero_height < full.details_hero_height - 350.0);
        assert!(compact_details.details_hero_height < 480.0);
    }

    #[test]
    fn home_card_size_changes_only_homes_row_cards() {
        let mut prefs = crate::backend::models::UserHomePreferences::default();
        let usual = DisplayMetrics::compute_for(1440.0, 900.0, &prefs);

        prefs.home_card_size_pct = 60;
        let small = DisplayMetrics::compute_for(1440.0, 900.0, &prefs);
        // About 60% as wide, so well over half as many again fit across the screen.
        assert!(small.rec_card_w <= (usual.rec_card_w * 0.62).round());
        assert!(small.cw_card_w <= (usual.cw_card_w * 0.62).round());
        assert_eq!(small.rec_card_h, (small.rec_card_w * 1.5).round());
        assert_eq!(small.cw_card_h, (small.cw_card_w * 9.0 / 16.0).round());
        // Library grids, the hero and type keep their size.
        assert_eq!(small.poster_cols, usual.poster_cols);
        assert_eq!(small.poster_card_h, usual.poster_card_h);
        assert_eq!(small.hero_height, usual.hero_height);
        assert_eq!(small.card_title_px, usual.card_title_px);

        prefs.home_card_size_pct = 130;
        let big = DisplayMetrics::compute_for(1440.0, 900.0, &prefs);
        assert!(big.rec_card_w > usual.rec_card_w && big.cw_card_w > usual.cw_card_w);

        prefs.home_card_size_pct = 50;
        let tiny = DisplayMetrics::compute_for(800.0, 600.0, &prefs);
        assert!(tiny.rec_card_w >= 90.0 && tiny.cw_card_w >= 140.0);
    }

    #[test]
    fn font_scale_scales_typography_without_changing_layout_dimensions() {
        let base_prefs = crate::backend::models::UserHomePreferences::default();
        let base = DisplayMetrics::compute_for(1920.0, 1080.0, &base_prefs);

        let mut big_font_prefs = base_prefs.clone();
        big_font_prefs.font_scale = crate::backend::models::FontScaleMode::Large;
        let big = DisplayMetrics::compute_for(1920.0, 1080.0, &big_font_prefs);

        assert_eq!(big.cw_card_w, base.cw_card_w);
        assert_eq!(big.poster_cols, base.poster_cols);
        assert_eq!(big.nav_height, base.nav_height);
        assert_eq!(big.hero_height, base.hero_height);
        assert!(big.section_title_px > base.section_title_px);
        assert!(big.card_title_px > base.card_title_px);
        assert!(big.t(14.0) > base.t(14.0));
        assert_eq!(big.s(14.0), base.s(14.0));
    }

    #[test]
    fn ambient_palette_extracts_warm_amber_olive_and_neutral() {
        // Warm amber BGRA frame (Griselda style: R=215, G=120, B=24 -> [B, G, R, A])
        let mut amber = vec![0u8; 48 * 27 * 4];
        for px in amber.as_chunks_mut::<4>().0 {
            px.copy_from_slice(&[24, 120, 215, 255]);
        }
        let p_amber = extract_ambient_palette_from_bgra(&amber, 48, 27);
        assert!(p_amber.is_tinted);
        assert!(p_amber.hero_base.h < 0.14); // Orange/amber hue
        assert!(p_amber.page_deep.l < p_amber.hero_base.l);
        assert!(p_amber.hero_base.l <= 0.14);

        // Dark forest olive BGRA frame (MobLand style: R=44, G=56, B=34)
        let mut olive = vec![0u8; 48 * 27 * 4];
        for px in olive.as_chunks_mut::<4>().0 {
            px.copy_from_slice(&[34, 56, 44, 255]);
        }
        let p_olive = extract_ambient_palette_from_bgra(&olive, 48, 27);
        assert!(p_olive.is_tinted);
        assert!(p_olive.hero_base.h > 0.18 && p_olive.hero_base.h < 0.42);
        assert!(p_olive.hero_base.s >= 0.18 && p_olive.hero_base.s <= 0.58);

        // Grayscale / monochrome frame -> neutral fallback
        let mut gray = vec![0u8; 48 * 27 * 4];
        for px in gray.as_chunks_mut::<4>().0 {
            px.copy_from_slice(&[90, 90, 90, 255]);
        }
        let p_gray = extract_ambient_palette_from_bgra(&gray, 48, 27);
        assert!(!p_gray.is_tinted);

        // Blending from neutral stays on target hue without green/purple swing
        let mid = blend_from_neutral(p_amber.hero_base, colors::canvas(), 0.5);
        assert!((mid.h - p_amber.hero_base.h).abs() < 1e-4);

        // Popover background follows page hue and stays slightly lifted & opaque
        let pop_olive = p_olive.popover_bg();
        assert!((pop_olive.h - p_olive.hero_base.h).abs() < 1e-4);
        assert!(pop_olive.l > p_olive.hero_base.l);
        assert!(pop_olive.a >= 0.94);
    }

    fn contrast(a: Hsla, b: Hsla) -> f32 {
        let lum = |c: Hsla| {
            let c = c.to_rgb();
            let lin = |v: f32| {
                if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
            };
            0.2126 * lin(c.r) + 0.7152 * lin(c.g) + 0.0722 * lin(c.b)
        };
        let (x, y) = (lum(a), lum(b));
        (x.max(y) + 0.05) / (x.min(y) + 0.05)
    }

    #[test]
    fn every_text_colour_is_readable() {
        let t = active_theme();
        for bg in [t.canvas, t.surface, t.popover_bg] {
            for text in
                [t.text_primary, t.text_secondary, t.text_muted, t.text_subtle, t.text_faint, t.accent]
            {
                // 4.5:1 is the WCAG AA minimum for text; the faintest is for decoration only.
                let min = if text == t.text_faint { 4.0 } else { 4.5 };
                assert!(contrast(text, bg) >= min, "{:.2}", contrast(text, bg));
            }
        }
        assert!(contrast(t.on_accent, t.accent) >= 7.0);
    }
}
