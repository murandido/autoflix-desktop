use gpui::{CursorStyle, IntoElement, Window, div, prelude::*, px, relative};

use crate::backend::pc_convert::Card;
use crate::i18n::trf;
use crate::ui::icons::{IconName, icon};
use crate::ui::key_nav::KeyNav;
use crate::ui::theme::{DisplayMetrics, colors, lerp_hsla, radii};
use crate::ui::transitions;

/// What to say of `card` converting `seconds` of film.
pub fn card_detail(card: &Card, seconds: Option<f64>) -> String {
    let Some(seconds) = seconds else {
        return trf("{}, much faster than the server", &[&card.name]);
    };
    let minutes = (seconds / card.speed / 60.0).ceil().max(1.0) as u64;
    if minutes < 90 {
        trf("{}: about {} min with the app open", &[&card.name, &minutes])
    } else {
        trf("{}: about {} h with the app open", &[&card.name, &((minutes + 30) / 60)])
    }
}

/// A choice that stays on or off, with what it means under its name.
pub fn switch(
    id: &'static str,
    on: bool,
    title: &'static str,
    detail: String,
    metrics: &DisplayMetrics,
    on_press: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    let t = transitions::is_hover_animated(id);
    let filled = lerp_hsla(colors::ink_alpha(if on { 0.16 } else { 0.07 }), colors::accent(), t);
    let ink = |quiet: gpui::Hsla| lerp_hsla(quiet, colors::on_accent(), t);
    div()
        .id(id)
        .relative()
        .flex_1()
        .min_w_0()
        .cursor(CursorStyle::PointingHand)
        .px(px(metrics.d(22.)))
        .py(px(metrics.d(18.)))
        .rounded(radii::pill())
        .bg(filled)
        .flex()
        .items_center()
        .gap(px(metrics.d(18.)))
        .on_point(move |on, window, cx| {
            transitions::set_target(id, if *on { 1.0 } else { 0.0 }, 140, window, cx);
        })
        .on_press(on_press)
        .child(
            div()
                .flex_shrink_0()
                .size(px(metrics.d(38.)))
                .rounded(px(metrics.d(4.)))
                .bg(if on { ink(colors::accent()) } else { ink(colors::ink_alpha(0.16)) })
                .flex()
                .items_center()
                .justify_center()
                .when(on, |d| {
                    d.child(icon(
                        IconName::Check,
                        metrics.d(28.),
                        lerp_hsla(colors::on_accent(), colors::accent(), t),
                    ))
                }),
        )
        .child(
            div()
                .min_w_0()
                .line_height(relative(1.3))
                .child(
                    div()
                        .text_size(px(metrics.d(28.)))
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(ink(colors::text_primary()))
                        .child(title),
                )
                .child(
                    div()
                        .text_size(px(metrics.d(22.)))
                        .text_color(ink(colors::text_secondary()))
                        .child(detail),
                ),
        )
}
