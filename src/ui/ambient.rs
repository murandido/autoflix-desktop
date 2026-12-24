//! The room the page sits in: the chosen film's cover, far out of focus and dark, behind
//! everything. It changes slowly when another film is chosen.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

use gpui::{
    App, Corners, IntoElement, RenderImage, SharedUri, Window, canvas, div, linear_color_stop,
    linear_gradient, prelude::*, rgba,
};
use image::{Frame, RgbaImage, imageops};

use super::widgets::cover_image::load_cached_uri;
use super::widgets::motion;

const FADE_MS: u64 = 900;
const OUT_W: u32 = 480;
const OUT_H: u32 = 270;

#[derive(Default)]
struct Ambient {
    current: Option<(String, Arc<RenderImage>)>,
    previous: Option<Arc<RenderImage>>,
    changed_at: Option<Instant>,
    made: HashMap<String, Arc<RenderImage>>,
}

thread_local! {
    static AMBIENT: RefCell<Ambient> = RefCell::new(Ambient::default());
}

/// Blurs and darkens a cover, keeping the 16:9 part a third of the way down.
fn defocus(src: &RenderImage) -> Option<Arc<RenderImage>> {
    let size = src.size(0);
    let (w, h) = (u32::from(size.width), u32::from(size.height));
    let whole = RgbaImage::from_raw(w, h, src.as_bytes(0)?.to_vec())?;
    let part_h = (w * 9 / 16).clamp(1, h);
    let part = imageops::crop_imm(&whole, 0, (h - part_h) * 35 / 100, w, part_h).to_image();
    let small = imageops::resize(&part, 64, 36, imageops::FilterType::Triangle);
    let soft = imageops::blur(&small, 4.5);
    let mut out = imageops::resize(&soft, OUT_W, OUT_H, imageops::FilterType::CatmullRom);
    let mut noise = 0x2545_F491u32;
    for p in out.pixels_mut() {
        // Pixels are blue, green, red.
        let [b, g, r] = [p[0], p[1], p[2]].map(f32::from);
        let grey = 0.114 * b + 0.587 * g + 0.299 * r;
        // Half a level of noise keeps such dark, smooth colours from showing bands.
        noise ^= noise << 13;
        noise ^= noise >> 17;
        noise ^= noise << 5;
        let grain = (noise % 1000) as f32 / 1000.0;
        let level = |c: f32| (((grey + (c - grey) * 1.35) * 0.36) + grain).clamp(0.0, 255.0) as u8;
        *p = image::Rgba([level(b), level(g), level(r), 255]);
    }
    Some(Arc::new(RenderImage::new(vec![Frame::new(out)])))
}

/// The backdrop for the film whose cover is at `uri`. While the cover loads, and when `uri` is
/// empty, the last one stays.
pub fn render_ambient(uri: &str, window: &mut Window, cx: &mut App) -> impl IntoElement + use<> {
    let known = AMBIENT.with_borrow(|a| a.current.as_ref().is_some_and(|(u, _)| u == uri));
    if !known && !uri.is_empty() {
        let made = AMBIENT.with_borrow(|a| a.made.get(uri).cloned()).or_else(|| {
            let cover = load_cached_uri(&SharedUri::from(uri.to_string()), window, cx)?.ok()?;
            defocus(&cover)
        });
        if let Some(made) = made {
            AMBIENT.with_borrow_mut(|a| {
                if a.made.len() > 60 {
                    a.made.clear();
                }
                a.made.insert(uri.to_string(), made.clone());
                a.previous = a.current.take().map(|(_, image)| image);
                a.current = Some((uri.to_string(), made));
                a.changed_at = Some(Instant::now());
            });
        }
    }
    let (current, previous, changed_at) = AMBIENT.with_borrow(|a| {
        (a.current.as_ref().map(|(_, i)| i.clone()), a.previous.clone(), a.changed_at)
    });
    let t = motion::progress(changed_at, 0, FADE_MS);
    let layer = |image: Arc<RenderImage>, opacity: f32| {
        div().absolute().inset_0().opacity(opacity).child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    let _ = window.paint_image(bounds, Corners::default(), image, 0, false);
                },
            )
            .size_full(),
        )
    };
    div()
        .absolute()
        .inset_0()
        .overflow_hidden()
        .when_some(previous.filter(|_| t < 1.0), |d, image| d.child(layer(image, 1.0)))
        .when_some(current, |d, image| d.child(layer(image, t)))
        .child(div().absolute().inset_0().bg(linear_gradient(
            90.0,
            linear_color_stop(rgba(0x0F0F10D9), 0.0),
            linear_color_stop(rgba(0x0F0F1055), 0.45),
        )))
        .child(motion::driver(t < 1.0))
}
