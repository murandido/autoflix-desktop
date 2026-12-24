//! The label at the top of Home: a scene from a film on the left and, on amber, what a video
//! store would have written on its case.

use std::time::Instant;

use gpui::{AnyElement, Entity, IntoElement, SharedString, Window, div, prelude::*, px, relative};

use crate::backend::models::MediaItem;
use crate::i18n::{tr, trf};
use crate::ui::app_state::CrustyFinState;
use crate::ui::icons::IconName;
use crate::ui::theme::{DisplayMetrics, FONT_MARKER, FONT_TITLE, colors, radii};
use crate::ui::widgets::button::{On, button};
use crate::ui::widgets::cover_image::cover_img;
use crate::ui::widgets::{motion, tape};

pub const HEIGHT: f32 = 470.0;

/// The size a printed title gets, in design pixels, so that long ones still fit.
pub fn title_size(title: &str, usual: f32) -> f32 {
    match title.chars().count() {
        0..=28 => usual,
        29..=48 => usual * 0.78,
        _ => usual * 0.62,
    }
}

pub fn printed_title(title: &str, size: f32) -> gpui::Div {
    div()
        .font_family(FONT_TITLE)
        .font_weight(gpui::FontWeight::EXTRA_BOLD)
        .text_size(px(size))
        .line_height(relative(1.04))
        .line_clamp(3)
        .child(title.to_string())
}

/// Whole minutes as someone would write them: "2h05", "12 min".
pub fn minutes_text(minutes: i64) -> String {
    match minutes {
        ..=0 => "—".into(),
        1..=59 => trf("{} min", &[&minutes]),
        _ => format!("{}h{:02}", minutes / 60, minutes % 60),
    }
}

/// Minutes left of a title that was begun.
pub fn minutes_left(item: &MediaItem) -> Option<i64> {
    let position = item.playback_position_seconds.filter(|&p| p > 15)?;
    let total = item
        .total_duration_seconds
        .filter(|&s| s > 0)
        .unwrap_or_else(|| item.duration_minutes.max(0) * 60);
    (total > position).then(|| ((total - position + 30) / 60).max(1))
}

/// The label's fields: a small printed name and what is written beside it.
pub fn fields(item: &MediaItem) -> Vec<(&'static str, String)> {
    let is = |kind: &str| item.media_type.as_deref().is_some_and(|t| t.eq_ignore_ascii_case(kind));
    let mut out = Vec::new();
    if is("Episode") {
        out.push((tr("Season"), item.season_number.unwrap_or(1).to_string()));
        out.push((tr("Episode"), item.episode_number.unwrap_or(1).to_string()));
    } else if item.year > 0 {
        out.push((tr("Year"), item.year.to_string()));
    }
    if is("Series") {
        return out;
    }
    match minutes_left(item) {
        Some(left) => {
            if !is("Episode") {
                out.push((tr("Length"), minutes_text(item.duration_minutes)));
            }
            out.push((tr("Left"), minutes_text(left)));
        }
        None if item.duration_minutes > 0 => {
            out.push((tr("Length"), minutes_text(item.duration_minutes)));
        }
        None => {}
    }
    out
}

/// The ruled strip with the label's fields.
pub fn field_strip(
    fields: Vec<(&'static str, String)>,
    ruled_below: bool,
    metrics: &DisplayMetrics,
) -> impl IntoElement {
    let rule = px(metrics.d(4.).max(2.0));
    div()
        .flex_shrink_0()
        .border_t(rule)
        .when(ruled_below, |d| d.border_b(rule))
        .border_color(colors::on_accent())
        .pt(px(metrics.d(12.)))
        .pb(px(metrics.d(14.)))
        .flex()
        .gap(px(metrics.d(28.)))
        .children(fields.into_iter().map(|(name, value)| {
            div()
                .flex_1()
                .child(
                    div()
                        .text_size(px(metrics.d(22.)))
                        .line_height(relative(1.4))
                        .child(name),
                )
                .child(
                    div()
                        .font_family(FONT_MARKER)
                        .text_size(px(metrics.d(36.)))
                        .line_height(relative(1.15))
                        .whitespace_nowrap()
                        .child(value),
                )
        }))
}

/// The name on the case: the show's for an episode.
pub fn case_title(item: &MediaItem) -> &str {
    match (&item.series_title, item.media_type.as_deref()) {
        (Some(series), Some(kind)) if kind.eq_ignore_ascii_case("Episode") => series,
        _ => &item.title,
    }
}

/// "Continue" and "Rewind" for something begun, "Watch" otherwise.
pub fn play_buttons(
    item: &MediaItem,
    id_prefix: &str,
    on: On,
    entity: &Entity<CrustyFinState>,
    metrics: &DisplayMetrics,
) -> Vec<AnyElement> {
    let begun = minutes_left(item).is_some();
    let play = |resume: bool| {
        let (st, item) = (entity.clone(), item.clone());
        move |_: &gpui::ClickEvent, _: &mut Window, cx: &mut gpui::App| {
            st.update(cx, |s, cx| s.play_item(item.clone(), None, None, None, resume, cx));
        }
    };
    let mut out = vec![
        button(
            format!("{id_prefix}-play"),
            Some(IconName::PlayFilled),
            if begun { tr("Continue") } else { tr("Watch") },
            on,
            true,
            metrics,
            play(true),
        )
        .into_any_element(),
    ];
    if begun {
        out.push(
            button(format!("{id_prefix}-rewind"), None, tr("Rewind"), on, false, metrics, play(false))
                .into_any_element(),
        );
    }
    out
}

/// `step` elements in, each a little after the one before, when the label changes film.
fn arriving(el: impl IntoElement, changed: Option<Instant>, step: u64, d: f32) -> gpui::Div {
    let t = motion::ease_out(motion::progress(changed, step * 50, 320));
    div().relative().top(px((1.0 - t) * 16.0 * d)).opacity(t).child(el)
}

pub fn render_home_label(
    state: &CrustyFinState,
    entity: Entity<CrustyFinState>,
    metrics: &DisplayMetrics,
) -> AnyElement {
    let Some(item) = state.home_label_item() else {
        return div().into_any_element();
    };
    let changed = state.home_label_changed_at;
    let running = motion::progress(changed, 100, 500) < 1.0;
    let scene_t = motion::ease_out(motion::progress(changed, 0, 500));
    let scene = if item.backdrop_url.is_empty() { &item.poster_url } else { &item.backdrop_url };
    let title = case_title(&item);
    let tape = item.genres.first().and_then(|g| tape::tape(g, metrics, 1.0));
    let h = metrics.d(HEIGHT);
    let open = entity.clone();
    let open_item = item.clone();

    div()
        .w_full()
        .h(px(h))
        .flex_shrink_0()
        .flex()
        .child(
            div()
                .id("home-label-scene")
                .relative()
                .w(px(metrics.d(840.)))
                .h_full()
                .flex_shrink()
                .min_w_0()
                .rounded_l(radii::details_card())
                .overflow_hidden()
                .bg(colors::card_placeholder())
                .cursor(gpui::CursorStyle::PointingHand)
                // The mouse can open the film here; the keyboard has the buttons.
                .on_click(move |_, _, cx| {
                    open.update(cx, |s, cx| s.open_details(open_item.clone(), cx));
                })
                .child(
                    div().absolute().inset_0().opacity(scene_t).child(
                        cover_img(
                            SharedString::from(format!("home-scene-{}", item.ui_key())),
                            scene.clone(),
                        )
                        .with_fallback_uri(item.poster_url.clone()),
                    ),
                )
                .when_some(tape, |d, tape| {
                    d.child(
                        div()
                            .absolute()
                            .left(px(metrics.d(28.)))
                            .bottom(px(metrics.d(28.)))
                            .opacity(scene_t)
                            .child(tape),
                    )
                }),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(metrics.d(700.)))
                .h_full()
                .bg(colors::accent())
                .text_color(colors::on_accent())
                .rounded_r(radii::details_card())
                .pt(px(metrics.d(32.)))
                .pb(px(metrics.d(36.)))
                .px(px(metrics.d(38.)))
                .flex()
                .flex_col()
                .child(
                    arriving(
                        printed_title(title, metrics.d(title_size(title, 78.))),
                        changed,
                        0,
                        metrics.d,
                    )
                    .flex_1()
                    .min_h_0(),
                )
                .child(
                    arriving(field_strip(fields(&item), true, metrics), changed, 1, metrics.d)
                        .mb(px(metrics.d(28.))),
                )
                .child(
                    arriving(
                        div()
                            .flex()
                            .gap(px(metrics.d(12.)))
                            .children(play_buttons(&item, "home-label", On::Label, &entity, metrics)),
                        changed,
                        2,
                        metrics.d,
                    ),
                )
                .child(motion::driver(running)),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lengths_read_as_written_by_hand() {
        assert_eq!(minutes_text(125), "2h05");
        assert_eq!(minutes_text(0), "—");
        assert!(minutes_text(12).starts_with("12"));
    }

    #[test]
    fn long_titles_get_smaller_letters() {
        assert_eq!(title_size("Sintel", 78.), 78.);
        let long = "Agente 327: Operação Barbearia, a Missão";
        assert!(title_size(long, 78.) < 78.);
        assert!(title_size(&long.repeat(2), 78.) < title_size(long, 78.));
    }
}
