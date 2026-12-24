//! A film's cover, with nothing on it but how far it was watched.

use std::rc::Rc;

use gpui::{App, CursorStyle, Entity, IntoElement, SharedString, div, prelude::*, px, relative, rgba};

use crate::backend::models::MediaItem;
use crate::ui::app_state::{ContextMenuState, CrustyFinState};
use crate::ui::key_nav::KeyNav;
use crate::ui::theme::{DisplayMetrics, colors, radii, with_alpha};
use crate::ui::transitions;
use crate::ui::widgets::cover_image::cover_img;

/// A title's upright cover: the show's for an episode, whose own picture is a wide still.
pub fn cover_url(item: &MediaItem) -> String {
    let episode = item.media_type.as_deref().is_some_and(|t| t.eq_ignore_ascii_case("Episode"));
    match (&item.series_id, item.poster_url.split_once("/Items/")) {
        (Some(series), Some((server, _))) if episode && !series.is_empty() => {
            format!("{server}/Items/{series}/Images/Primary?quality=90&maxWidth=400")
        }
        _ => item.poster_url.clone(),
    }
}

/// How much of a title was watched, 0 to 1; `None` when it was not begun.
pub fn watched_part(item: &MediaItem) -> Option<f32> {
    let position = item.playback_position_seconds.unwrap_or(0);
    let total = item
        .total_duration_seconds
        .filter(|&s| s > 0)
        .unwrap_or_else(|| item.duration_minutes.max(0).saturating_mul(60));
    (position > 0 && total > 0).then(|| (position as f32 / total as f32).clamp(0.01, 0.99))
}

/// Chosen, a cover grows and gets an amber edge while the ones around it stay a little dark.
/// `on_focus` hears when it is chosen.
pub fn cover_card(
    item: &MediaItem,
    id_prefix: &str,
    (w, h): (f32, f32),
    metrics: &DisplayMetrics,
    entity: Entity<CrustyFinState>,
    on_focus: Option<Rc<dyn Fn(&MediaItem, &mut App)>>,
) -> impl IntoElement + use<> {
    let key = format!("{id_prefix}-card-{}", item.ui_key());
    let t = transitions::is_hover_animated(&key);
    let (grow_x, grow_y) = (w * 0.03 * t, h * 0.03 * t);
    let item = Rc::new(item.clone());
    let title = super::super::components::label::case_title(&item).to_string();
    let cover = cover_url(&item);
    let ring = metrics.d(5.);
    let hover_key = key.clone();
    let (st_open, st_menu, st_hover) = (entity.clone(), entity.clone(), entity);
    let (open, menu, hover) = (item.clone(), item.clone(), item.clone());

    div().relative().flex_shrink_0().w(px(w)).h(px(h)).child(
        div()
            .id(SharedString::from(key.clone()))
            .cursor(CursorStyle::PointingHand)
            .absolute()
            .left(px(-grow_x))
            .right(px(-grow_x))
            .top(px(-grow_y))
            .bottom(px(-grow_y))
            .rounded(radii::media_card())
            .bg(colors::card_placeholder())
            .on_point(move |on, window, cx| {
                crate::ui::artwork::card_hover(&st_hover, &hover, *on, cx);
                if *on && let Some(f) = &on_focus {
                    f(&hover, cx);
                }
                transitions::set_target(&hover_key, if *on { 1.0 } else { 0.0 }, 220, window, cx);
            })
            .on_press(move |_, _, cx| {
                st_open.update(cx, |s, cx| s.open_details((*open).clone(), cx));
            })
            .on_menu(move |position, _, cx| {
                st_menu.update(cx, |s, cx| {
                    s.context_menu = Some(ContextMenuState { item: (*menu).clone(), position });
                    cx.notify();
                });
            })
            .child(
                div()
                    .size_full()
                    .relative()
                    .rounded(radii::media_card())
                    .overflow_hidden()
                    // A title without a cover has its name printed there.
                    .child(
                        div()
                            .absolute()
                            .inset_0()
                            .p(px(metrics.d(24.)))
                            .flex()
                            .items_end()
                            .font_family(crate::ui::theme::FONT_TITLE)
                            .font_weight(gpui::FontWeight::EXTRA_BOLD)
                            .text_size(px(metrics.d(36.)))
                            .line_height(relative(1.05))
                            .text_color(colors::text_secondary())
                            .child(title),
                    )
                    .when(!cover.is_empty(), |d| {
                        d.child(
                            div().absolute().inset_0().child(
                                cover_img(
                                    SharedString::from(format!("{key}-img")),
                                    cover,
                                )
                                .rounded(radii::media_card()),
                            ),
                        )
                    })
                    .child(
                        div()
                            .absolute()
                            .inset_0()
                            .rounded(radii::media_card())
                            .bg(with_alpha(colors::black(), 0.20 * (1.0 - t))),
                    )
                    .when_some(watched_part(&item), |d, part| {
                        d.child(
                            div()
                                .absolute()
                                .left_0()
                                .right_0()
                                .bottom_0()
                                .h(px(metrics.d(10.)))
                                .bg(rgba(0x111111CC))
                                .child(div().h_full().w(relative(part)).bg(colors::accent())),
                        )
                    }),
            )
            .when(t > 0.01, |d| {
                d.child(
                    div()
                        .absolute()
                        .inset(px(-ring))
                        .rounded(px(f32::from(radii::media_card()) + ring))
                        .border(px(ring))
                        .border_color(with_alpha(colors::accent(), t)),
                )
            }),
    )
}
