//! The top of a film's or show's page: its cover, its name on a strip of amber, and what can be
//! done with it.

use std::time::Instant;

use gpui::{
    AnyElement, CursorStyle, Entity, IntoElement, MouseButton, SharedString, div, prelude::*, px,
    relative,
};

use crate::backend::credits::Credits;
use crate::backend::models::{CastMember, MediaItem, SourceKey};
use crate::i18n::{tr, trf};
use crate::ui::app_state::{ContextMenuState, CrustyFinState};
use crate::ui::components::label::{minutes_left, minutes_text, printed_title, title_size};
use crate::ui::icons::IconName;
use crate::ui::key_nav::{self, KeyNav};
use crate::ui::theme::{DisplayMetrics, clock_in, colors, lerp_hsla, radii};
use crate::ui::transitions;
use crate::ui::widgets::breadcrumbs::{TrailSurface, breadcrumbs};
use crate::ui::widgets::button::{On, button};
use crate::ui::widgets::cover_card::cover_url;
use crate::ui::widgets::cover_image::cover_img;
use crate::ui::widgets::{motion, tape};

/// The version, audio and subtitles chosen on the page.
pub struct Playing {
    pub source: Option<SourceKey>,
    pub audio: Option<i32>,
    pub subtitle: Option<i32>,
    /// Watched, on the server the chosen version is on.
    pub watched: bool,
}

pub fn render_details_head(
    item: &MediaItem,
    credits: &Credits,
    playing: Playing,
    opened: Option<Instant>,
    entity: &Entity<CrustyFinState>,
    metrics: &DisplayMetrics,
) -> impl IntoElement {
    let is = |kind: &str| item.media_type.as_deref().is_some_and(|t| t.eq_ignore_ascii_case(kind));
    let (is_series, is_episode) = (is("Series"), is("Episode"));
    let left = minutes_left(item);
    let pad = metrics.d(56.);
    let step = |i: u64| motion::ease_out(motion::progress(opened, 120 + i * 80, 400));
    let running = motion::progress(opened, 280, 400) < 1.0;

    let play = |resume: bool| {
        let (st, item) = (entity.clone(), item.clone());
        let (source, audio, subtitle) = (playing.source.clone(), playing.audio, playing.subtitle);
        move |_: &gpui::ClickEvent, _: &mut gpui::Window, cx: &mut gpui::App| {
            st.update(cx, |s, cx| {
                s.play_item(item.clone(), source.clone(), audio, Some(subtitle), resume, cx)
            });
        }
    };
    let (st_watched, watched_item) = (entity.clone(), item.clone());
    let (st_favorite, favorite_item) = (entity.clone(), item.clone());
    let (st_more, more_item) = (entity.clone(), item.clone());
    let (st_menu, menu_item) = (entity.clone(), item.clone());
    let favorite = item.is_favorite.unwrap_or(false);

    let buttons = div()
        .flex()
        .flex_wrap()
        .gap(px(metrics.d(12.)))
        .child(button(
            "details-play-btn",
            Some(IconName::PlayFilled),
            if left.is_some() { tr("Continue") } else { tr("Watch") },
            On::Page,
            true,
            metrics,
            play(true),
        ))
        .when(left.is_some(), |d| {
            d.child(button("details-rewind-btn", None, tr("Rewind"), On::Page, false, metrics, play(false)))
        })
        .child(button(
            "det-watched-btn",
            playing.watched.then_some(IconName::Check),
            tr("Watched"),
            On::Page,
            false,
            metrics,
            move |_, _, cx| {
                st_watched.update(cx, |s, cx| s.toggle_watched(watched_item.clone(), cx));
            },
        ))
        .child(button(
            "det-fav-btn",
            Some(if favorite { IconName::HeartFilled } else { IconName::Heart }),
            tr("Favorite"),
            On::Page,
            false,
            metrics,
            move |_, _, cx| {
                st_favorite.update(cx, |s, cx| s.toggle_favorite(favorite_item.clone(), cx));
            },
        ))
        .child(button("det-more-btn", None, tr("More"), On::Page, false, metrics, move |ev, window, cx| {
            let position = key_nav::position().unwrap_or_else(|| ev.position());
            st_more.update(cx, |s, cx| {
                s.context_menu = Some(ContextMenuState { item: more_item.clone(), position });
                cx.notify();
            });
            key_nav::enter_page(window);
        }));

    let rule = px(metrics.d(2.).max(1.0));
    let row = |name: &'static str, value: AnyElement| {
        div()
            .border_t(rule)
            .border_color(colors::ink_alpha(0.17))
            .py(px(metrics.d(13.)))
            .flex()
            .items_center()
            .child(
                div()
                    .w(px(metrics.d(230.)))
                    .flex_shrink_0()
                    .text_color(colors::text_secondary())
                    .child(name),
            )
            .child(div().flex_1().min_w_0().child(value))
    };
    let mut table = div().mt(px(metrics.d(34.))).text_size(px(metrics.d(27.))).line_height(relative(1.4));
    if !item.genres.is_empty() {
        table = table.child(row(
            tr("Genre"),
            div()
                .flex()
                .flex_wrap()
                .gap(px(metrics.d(10.)))
                .children(item.genres.iter().take(5).enumerate().filter_map(|(i, g)| {
                    let t = motion::progress(opened, 250 + i as u64 * 90, 340);
                    let el = tape::tape(g, metrics, 1.0 + 0.5 * (1.0 - motion::ease_stick(t)))?;
                    Some(div().opacity(t).child(el))
                }))
                .into_any_element(),
        ));
    }
    for (name, key, people) in [
        (tr("Direction"), "dir", &credits.directors),
        (tr("Script"), "wri", &credits.writers),
        (tr("Cinematography"), "cin", &credits.cinematographers),
    ] {
        if !people.is_empty() {
            table = table.child(row(name, names(key, people, item, entity, metrics)));
        }
    }
    let mut when = Vec::new();
    if item.year > 0 {
        when.push(item.year.to_string());
    }
    if item.duration_minutes > 0 {
        let length = minutes_text(item.duration_minutes);
        when.push(match left {
            Some(left) => trf("{} ({} left)", &[&length, &minutes_text(left)]),
            None => length,
        });
    }
    if !when.is_empty() {
        let name = if item.duration_minutes > 0 { tr("Year and length") } else { tr("Year") };
        table = table.child(row(name, when.join(", ").into_any_element()));
    }
    let to_watch = left.unwrap_or(item.duration_minutes);
    if !is_series && to_watch > 1 {
        table = table.child(row(tr("Ends at"), clock_in(to_watch * 60).into_any_element()));
    }
    if let Some(score) = item.community_rating {
        let score = crate::ui::theme::decimal(score.into(), 1);
        table = table.child(row(tr("Rating"), score.into_any_element()));
    }
    if let Some(rating) = item.official_rating.as_ref().filter(|r| !r.trim().is_empty()) {
        table = table.child(row(tr("Age rating"), rating.clone().into_any_element()));
    }
    let own = crate::backend::languages::own_language();
    let audio = crate::backend::languages::summarize(item, own).map(|l| l.labels()).unwrap_or_default();
    if !audio.is_empty() {
        table = table.child(row(tr("Audio"), audio.join(", ").into_any_element()));
    }
    if !item.resolution.is_empty() {
        table = table.child(row(tr("Picture"), item.resolution.clone().into_any_element()));
    }

    let strip_t = step(0);
    let rest_t = step(1);
    div()
        .w_full()
        .pt(px(crate::ui::widgets::window_frame::title_bar_height() + metrics.d(52.)))
        .px(px(pad))
        .pb(px(metrics.d(60.)))
        .flex()
        .items_start()
        .gap(px(metrics.d(64.)))
        .on_mouse_down(MouseButton::Right, move |ev, _, cx| {
            cx.stop_propagation();
            st_menu.update(cx, |s, cx| {
                s.context_menu =
                    Some(ContextMenuState { item: menu_item.clone(), position: ev.position });
                cx.notify();
            });
        })
        .child(
            div()
                .w(px(metrics.d(560.)))
                .h(px(metrics.d(840.)))
                .flex_shrink_0()
                .rounded(radii::details_card())
                .overflow_hidden()
                .bg(colors::card_placeholder())
                .child(
                    cover_img(
                        SharedString::from(format!("details-cover-{}", item.ui_key())),
                        cover_url(item),
                    )
                    .with_fallback_uri(item.poster_url.clone())
                    .rounded(radii::details_card()),
                ),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .when(is_episode, |col| {
                    col.child(div().mb(px(metrics.d(18.))).child(breadcrumbs(
                        "details-trail",
                        crate::ui::widgets::breadcrumbs::episode_trail(item, entity),
                        metrics.d(25.),
                        TrailSurface::Page,
                    )))
                })
                // The strip unrolls from the left.
                .child(
                    div()
                        .w(relative(strip_t.max(0.001)))
                        .mb(px(metrics.d(30.)))
                        .rounded(radii::details_card())
                        .overflow_hidden()
                        .bg(colors::accent())
                        .text_color(colors::on_accent())
                        .pt(px(metrics.d(24.)))
                        .pb(px(metrics.d(28.)))
                        .pl(px(metrics.d(34.)))
                        .child(
                            // As wide as the open strip from the start, so the name never rewraps.
                            printed_title(&item.title, metrics.d(title_size(&item.title, 78.)))
                                .w(px(metrics.vw - pad * 2.0 - metrics.d(560. + 64. + 34. * 2.))),
                        ),
                )
                .child(
                    div()
                        .relative()
                        .top(px((1.0 - rest_t) * metrics.d(16.)))
                        .opacity(rest_t)
                        .when(!item.overview.trim().is_empty(), |d| {
                            d.child(
                                div()
                                    .max_w(px(metrics.d(1060.)))
                                    .mb(px(metrics.d(32.)))
                                    .text_size(px(metrics.d(31.)))
                                    .line_height(relative(1.45))
                                    .child(item.overview.trim().to_string()),
                            )
                        })
                        .child(buttons)
                        .child(table),
                )
                .child(motion::driver(running)),
        )
}

/// People's names, each opening that person's page.
fn names(
    key: &'static str,
    people: &[CastMember],
    item: &MediaItem,
    entity: &Entity<CrustyFinState>,
    metrics: &DisplayMetrics,
) -> AnyElement {
    let from = std::rc::Rc::new(item.clone());
    let last = people.len().min(6) - 1;
    div()
        .flex()
        .flex_wrap()
        .gap_x(px(metrics.d(8.)))
        .children(people.iter().take(last + 1).enumerate().map(|(i, person)| {
            let (st, from, person) = (entity.clone(), from.clone(), person.clone());
            let id = format!("credit-{key}-{i}");
            let t = transitions::is_hover_animated(&id);
            let hover_key = id.clone();
            let name = person.name.clone();
            div()
                .flex()
                .child(
                    div()
                        .id(SharedString::from(id))
                        .relative()
                        .cursor(CursorStyle::PointingHand)
                        .rounded(radii::pill())
                        .px(px(metrics.d(8.)))
                        .mx(px(-metrics.d(8.)))
                        .bg(crate::ui::theme::with_alpha(colors::accent(), t))
                        .text_color(lerp_hsla(colors::text_primary(), colors::on_accent(), t))
                        .on_point(move |on, window, cx| {
                            transitions::set_target(&hover_key, if *on { 1.0 } else { 0.0 }, 140, window, cx);
                        })
                        .on_press(move |_, _, cx| {
                            st.update(cx, |s, cx| s.open_person(&person, &from, cx));
                        })
                        .child(name),
                )
                .when(i < last, |d| d.child(","))
        }))
        .into_any_element()
}
