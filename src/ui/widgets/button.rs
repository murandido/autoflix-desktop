use gpui::{ClickEvent, CursorStyle, IntoElement, SharedString, Window, div, prelude::*, px};

use crate::ui::icons::{IconName, icon};
use crate::ui::key_nav::KeyNav;
use crate::ui::theme::{DisplayMetrics, colors, hover_pill_layer, lerp_hsla, radii};
use crate::ui::transitions;

/// What a button lies on, which decides how it stands out when it is chosen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum On {
    /// The dark page: it fills with amber.
    Page,
    /// An amber label: it fills with ink.
    Label,
}

/// A large button. The one a page starts on is `first`.
pub fn button(
    id: impl Into<SharedString>,
    ic: Option<IconName>,
    label: impl Into<SharedString>,
    on: On,
    first: bool,
    metrics: &DisplayMetrics,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    let id: SharedString = id.into();
    let t = transitions::is_hover_animated(&id);
    let clear = |c| crate::ui::theme::with_alpha(c, 0.0);
    let (bg, fg) = match on {
        On::Page => (
            lerp_hsla(colors::ink_alpha(0.11), colors::accent(), t),
            lerp_hsla(colors::text_primary(), colors::on_accent(), t),
        ),
        On::Label => (
            lerp_hsla(clear(colors::on_accent()), colors::on_accent(), t),
            lerp_hsla(colors::on_accent(), colors::white(), t),
        ),
    };
    let key = id.clone();
    div()
        .id(id)
        .relative()
        .flex_shrink_0()
        .cursor(CursorStyle::PointingHand)
        .h(px(metrics.d(76.)))
        .px(px(metrics.d(32.)))
        .flex()
        .items_center()
        .gap(px(metrics.d(16.)))
        .text_size(px(metrics.d(29.)))
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .text_color(fg)
        .on_point(move |on, window, cx| {
            transitions::set_target(&key, if *on { 1.0 } else { 0.0 }, 140, window, cx);
        })
        .map(|d| if first { d.on_press_first(on_click) } else { d.on_press(on_click) })
        .child(hover_pill_layer(t, metrics.d(2.), radii::pill(), bg))
        .when(on == On::Label, |d| {
            d.child(
                div()
                    .absolute()
                    .inset_0()
                    .rounded(radii::pill())
                    .border(px(metrics.d(4.).max(2.0)))
                    .border_color(colors::on_accent()),
            )
        })
        .when_some(ic, |d, ic| d.child(icon(ic, metrics.d(28.), fg)))
        .child(div().relative().whitespace_nowrap().child(label.into()))
}

/// A smaller one for filters and choices; `lit` when it is the current one. What goes in it is up
/// to the caller.
pub fn control(
    id: SharedString,
    lit: bool,
    metrics: &DisplayMetrics,
    on_click: impl Fn(&mut gpui::App) + 'static,
) -> gpui::Stateful<gpui::Div> {
    let t = transitions::is_hover_animated(&id);
    let key = id.clone();
    div()
        .id(id)
        .relative()
        .flex_shrink_0()
        .cursor(CursorStyle::PointingHand)
        .h(px(metrics.d(60.)))
        .px(px(metrics.d(22.)))
        .flex()
        .items_center()
        .gap(px(metrics.d(12.)))
        .text_size(px(metrics.d(25.)))
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .text_color(lerp_hsla(
            if lit { colors::accent() } else { colors::text_secondary() },
            colors::on_accent(),
            t,
        ))
        .on_point(move |on, window, cx| {
            transitions::set_target(&key, if *on { 1.0 } else { 0.0 }, 140, window, cx);
        })
        .on_press(move |_, _, cx| on_click(cx))
        .child(hover_pill_layer(
            t,
            0.0,
            radii::pill(),
            lerp_hsla(colors::ink_alpha(0.07), colors::accent(), t),
        ))
}

/// A [`control`] with a label and maybe an icon.
pub fn chip(
    id: impl Into<SharedString>,
    lit: bool,
    ic: Option<IconName>,
    label: impl Into<SharedString>,
    metrics: &DisplayMetrics,
    on_click: impl Fn(&mut gpui::App) + 'static,
) -> gpui::Stateful<gpui::Div> {
    let id: SharedString = id.into();
    let t = transitions::is_hover_animated(&id);
    let fg = lerp_hsla(
        if lit { colors::accent() } else { colors::text_secondary() },
        colors::on_accent(),
        t,
    );
    control(id, lit, metrics, on_click)
        .when_some(ic, |d, ic| d.child(icon(ic, metrics.d(24.), fg)))
        .child(div().relative().whitespace_nowrap().child(label.into()))
}
