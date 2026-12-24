use std::time::Duration;

use gpui::{
    Animation, AnimationExt, AnyElement, Hsla, IntoElement, Pixels, SharedString, div, prelude::*, px,
};

use crate::ui::theme::{DisplayMetrics, colors, radii};

fn shimmer_block(
    id: SharedString,
    w: Pixels,
    h: Pixels,
    radius: Pixels,
    base: Hsla,
    duration_ms: u64,
) -> AnyElement {
    div()
        .w(w)
        .h(h)
        .flex_shrink_0()
        .rounded(radius)
        .bg(base)
        .border_1()
        .border_color(colors::border_faint())
        .with_animation(
            id,
            Animation::new(Duration::from_millis(duration_ms))
                .repeat()
                .with_easing(gpui::pulsating_between(0.42, 0.96)),
            |el, delta| el.opacity(delta),
        )
        .into_any_element()
}

fn shimmer_flex_box(
    id: SharedString,
    h: Pixels,
    radius: Pixels,
    base: Hsla,
    duration_ms: u64,
) -> impl IntoElement {
    div()
        .w_full()
        .h(h)
        .rounded(radius)
        .bg(base)
        .border_1()
        .border_color(colors::border_faint())
        .with_animation(
            id,
            Animation::new(Duration::from_millis(duration_ms))
                .repeat()
                .with_easing(gpui::pulsating_between(0.40, 0.94)),
            |el, delta| el.opacity(delta),
        )
}

/// Compact frosted pill with a smoothly breathing indicator dot + status copy.
pub fn status_loading_pill(id: &str, label: String, s: f32) -> impl IntoElement {
    div()
        .h(px(30.0 * s))
        .px(px(13.0 * s))
        .rounded(radii::pill())
        .bg(colors::nav_pill_bg())
        .border_1()
        .border_color(colors::border_subtle())
        .flex()
        .items_center()
        .gap(px(8.0 * s))
        .child(
            div()
                .size(px(8.0 * s))
                .rounded(radii::pill())
                .bg(colors::text_secondary())
                .with_animation(
                    SharedString::from(format!("{}-dot", id)),
                    Animation::new(Duration::from_millis(1100))
                        .repeat()
                        .with_easing(gpui::pulsating_between(0.35, 1.0)),
                    |el, delta| el.opacity(delta),
                ),
        )
        .child(
            div()
                .text_size(px(crate::ui::theme::ft(12.0 * s)))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(colors::text_secondary())
                .child(label),
        )
}

/// Home while the library is on its way: the label and the first shelf, still without anything on
/// them.
pub fn render_home_loading_screen(metrics: &DisplayMetrics) -> AnyElement {
    let (cover_w, cover_h) = (metrics.d(288.), metrics.d(432.));
    let blank = |id: String, w: f32, h: f32, after: u64| {
        shimmer_block(id.into(), px(w), px(h), radii::media_card(), colors::surface(), 1400 + after)
    };
    div()
        .w_full()
        .pt(px(crate::ui::widgets::window_frame::title_bar_height() + metrics.d(44.)))
        .pl(px(metrics.d(56.)))
        .overflow_hidden()
        .flex()
        .flex_col()
        .gap(px(metrics.d(38.)))
        .child(blank(
            "home-sk-label".into(),
            metrics.vw - metrics.d(112.),
            metrics.d(super::label::HEIGHT),
            0,
        ))
        .child(
            div()
                .flex()
                .gap(px(metrics.d(22.)))
                .pl(px(metrics.d(super::shelf::NAME_W + super::shelf::GAP)))
                .children((0..7).map(|i| {
                    blank(format!("home-sk-cover-{i}"), cover_w, cover_h, 90 * (i + 1))
                })),
        )
        .into_any_element()
}

/// Responsive 2:3 poster grid skeleton for Movies / Shows / Music / Playlists while syncing.
pub fn render_poster_grid_skeleton(
    id_prefix: &'static str,
    metrics: &DisplayMetrics,
    rows: usize,
) -> AnyElement {
    let s = metrics.scale;
    let cols = metrics.poster_cols.max(2);
    let cols_usize = cols as usize;
    let count = cols_usize * rows.max(1);

    div()
        .w_full()
        .grid()
        .grid_cols(cols)
        .gap(px(18.0 * s))
        .children((0..count).map(|idx| {
            let dur = 1400 + ((idx % cols_usize) as u64) * 110 + ((idx / cols_usize) as u64) * 90;
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(9.0 * s))
                .child(shimmer_flex_box(
                    SharedString::from(format!("{}-card-{}", id_prefix, idx)),
                    px(metrics.poster_card_h),
                    radii::media_card(),
                    colors::surface(),
                    dur,
                ))
                .child(shimmer_flex_box(
                    SharedString::from(format!("{}-t1-{}", id_prefix, idx)),
                    px(12.0 * s),
                    radii::pill(),
                    colors::ink_alpha(0.08),
                    dur + 70,
                ))
        }))
        .into_any_element()
}

/// Responsive 16:9 widescreen grid skeleton for Details Episodes and YouTube grids while loading.
pub fn render_wide_grid_skeleton(
    id_prefix: &'static str,
    metrics: &DisplayMetrics,
    rows: usize,
) -> AnyElement {
    let s = metrics.scale;
    let cols = metrics.wide_cols.max(2);
    let cols_usize = cols as usize;
    let count = cols_usize * rows.max(1);

    div()
        .w_full()
        .grid()
        .grid_cols(cols)
        .gap(px(16.0 * s))
        .children((0..count).map(|idx| {
            let dur = 1380 + ((idx % cols_usize) as u64) * 120 + ((idx / cols_usize) as u64) * 90;
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(9.0 * s))
                .child(shimmer_flex_box(
                    SharedString::from(format!("{}-card-{}", id_prefix, idx)),
                    px(metrics.wide_card_h.round()),
                    radii::media_card(),
                    colors::pill_surface(),
                    dur,
                ))
                .child(shimmer_flex_box(
                    SharedString::from(format!("{}-t1-{}", id_prefix, idx)),
                    px(12.0 * s),
                    radii::pill(),
                    colors::ink_alpha(0.08),
                    dur + 60,
                ))
                .child(shimmer_block(
                    SharedString::from(format!("{}-t2-{}", id_prefix, idx)),
                    px(140.0 * s),
                    px(10.0 * s),
                    radii::pill(),
                    colors::ink_alpha(0.055),
                    dur + 120,
                ))
        }))
        .into_any_element()
}
