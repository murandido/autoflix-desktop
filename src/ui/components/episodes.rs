//! The seasons and episodes of a show, on its page.

use gpui::{CursorStyle, Entity, IntoElement, SharedString, div, prelude::*, px, relative, rgba};

use super::details_page::{EPISODE_CHUNK_SIZE, episode_chunk_ranges, episode_matches_query};
use super::label::minutes_text;
use crate::backend::metadata::season_to_media_item;
use crate::backend::models::MediaItem;
use crate::i18n::{tr, trf};
use crate::ui::app_state::{ContextMenuState, CrustyFinState};
use crate::ui::icons::{IconName, icon};
use crate::ui::key_nav::KeyNav;
use crate::ui::theme::{DisplayMetrics, colors, radii, with_alpha};
use crate::ui::transitions;
use crate::ui::widgets::button::chip;
use crate::ui::widgets::cover_card::watched_part;
use crate::ui::widgets::cover_image::cover_img;
use crate::ui::widgets::ellipsis_text::ellipsis;
use crate::ui::widgets::text_input::TextInput;

pub fn render_episodes(
    state: &CrustyFinState,
    show: &MediaItem,
    entity: &Entity<CrustyFinState>,
    search: &Entity<TextInput>,
    metrics: &DisplayMetrics,
) -> impl IntoElement + use<> {
    let all = &state.details_episodes;
    let unwatched_only = state.details_episodes_unwatched_only;
    let shown: Vec<&MediaItem> = all
        .iter()
        .filter(|ep| {
            (!unwatched_only || !ep.is_played.unwrap_or(false))
                && episode_matches_query(ep, &state.details_episode_search)
        })
        .collect();
    let searching = !state.details_episode_search.trim().is_empty();
    let chunks = if !searching && shown.len() > EPISODE_CHUNK_SIZE {
        episode_chunk_ranges(shown.len(), EPISODE_CHUNK_SIZE)
    } else {
        Vec::new()
    };
    let chunk = state.details_episode_chunk.filter(|&i| i < chunks.len());
    let visible = match chunk {
        Some(i) => {
            let start = i * EPISODE_CHUNK_SIZE;
            shown[start..(start + EPISODE_CHUNK_SIZE).min(shown.len())].to_vec()
        }
        None => shown,
    };

    let pad = metrics.d(56.);
    let gap = metrics.d(32.);
    let cols = if metrics.vw < 1100.0 { 2 } else { 3 };
    let scene_w = (metrics.vw - pad * 2.0 - gap * (cols - 1) as f32) / cols as f32;
    let nothing = visible.is_empty() && !all.is_empty();

    div()
        .px(px(pad))
        .mt(px(metrics.d(20.)))
        .flex()
        .flex_col()
        .gap(px(metrics.d(28.)))
        .child(
            div()
                .flex()
                .items_start()
                .justify_between()
                .gap(px(metrics.d(40.)))
                .child(
                    div().flex().flex_wrap().gap(px(metrics.d(12.))).children(seasons(
                        state, show, entity, metrics,
                    )),
                )
                .when(!all.is_empty(), |row| {
                    let st = entity.clone();
                    row.child(
                        div()
                            .flex()
                            .flex_shrink_0()
                            .gap(px(metrics.d(12.)))
                            // A short season is seen whole; a long one can be searched.
                            .when(all.len() > EPISODE_CHUNK_SIZE, |d| {
                                d.child(
                                    div()
                                        .id("det-ep-search-box")
                                        .w(px(metrics.d(380.)))
                                        .h(px(metrics.d(60.)))
                                        .px(px(metrics.d(22.)))
                                        .rounded(radii::pill())
                                        .bg(colors::ink_alpha(0.07))
                                        .flex()
                                        .items_center()
                                        .gap(px(metrics.d(12.)))
                                        .text_size(px(metrics.d(25.)))
                                        .child(icon(
                                            IconName::Search,
                                            metrics.d(24.),
                                            colors::text_secondary(),
                                        ))
                                        .child(div().flex_1().min_w_0().child(search.clone())),
                                )
                            })
                            .child(chip(
                                "det-ep-unwatched-toggle",
                                unwatched_only,
                                unwatched_only.then_some(IconName::Check),
                                tr("Unwatched"),
                                metrics,
                                move |cx| {
                                    st.update(cx, |s, cx| {
                                        s.details_episodes_unwatched_only =
                                            !s.details_episodes_unwatched_only;
                                        s.details_episode_chunk = Some(0);
                                        cx.notify();
                                    })
                                },
                            )),
                    )
                }),
        )
        .when(!chunks.is_empty(), |d| {
            let whole = std::iter::once((None, tr("All").to_string()));
            let parts =
                chunks.iter().enumerate().map(|(i, (from, to))| (Some(i), format!("{from}–{to}")));
            d.child(div().flex().flex_wrap().gap(px(metrics.d(12.))).children(whole.chain(parts).map(
                |(i, label)| {
                    let st = entity.clone();
                    chip(
                        format!("det-ep-chunk-{i:?}"),
                        chunk == i,
                        None,
                        label,
                        metrics,
                        move |cx| {
                            st.update(cx, |s, cx| {
                                s.details_episode_chunk = i;
                                cx.notify();
                            })
                        },
                    )
                },
            )))
        })
        .when(state.details_episodes_loading && all.is_empty(), |d| {
            d.child(super::loading_skeleton::render_wide_grid_skeleton("det-ep-skel", metrics, 1))
        })
        .when(nothing, |d| {
            let (st, search) = (entity.clone(), search.clone());
            d.child(
                div()
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap(px(metrics.d(24.)))
                    .text_size(px(metrics.d(29.)))
                    .text_color(colors::text_secondary())
                    .child(tr("Nothing here with these filters."))
                    .child(chip("det-ep-reset-filter", false, None, tr("Reset filter"), metrics, move |cx| {
                        search.update(cx, |input, cx| input.perform_clear(cx));
                        st.update(cx, |s, cx| {
                            s.details_episode_search.clear();
                            s.details_episodes_unwatched_only = false;
                            s.details_episode_chunk =
                                CrustyFinState::default_episode_chunk(&s.details_episodes);
                            cx.notify();
                        });
                    })),
            )
        })
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap_x(px(gap))
                .gap_y(px(metrics.d(44.)))
                .children(visible.into_iter().map(|ep| episode(ep, scene_w.floor(), entity, metrics))),
        )
}

fn seasons(
    state: &CrustyFinState,
    show: &MediaItem,
    entity: &Entity<CrustyFinState>,
    metrics: &DisplayMetrics,
) -> Vec<gpui::AnyElement> {
    let selected = state
        .selected_season_id
        .clone()
        .or_else(|| state.details_seasons.first().map(|s| s.key()));
    state
        .details_seasons
        .iter()
        .map(|season| {
            let key = season.key();
            let (st, st_menu) = (entity.clone(), entity.clone());
            let show_id = show.id.clone();
            let as_item = season_to_media_item(season, show);
            let on = selected.as_deref() == Some(key.as_str());
            chip(
                format!("det-season-{key}"),
                on,
                season.is_played.unwrap_or(false).then_some(IconName::Check),
                season.name.clone(),
                metrics,
                move |cx| {
                    st.update(cx, |s, cx| s.select_season(show_id.clone(), key.clone(), cx));
                },
            )
            .on_menu(move |position, _, cx| {
                st_menu.update(cx, |s, cx| {
                    s.context_menu = Some(ContextMenuState { item: as_item.clone(), position });
                    cx.notify();
                });
            })
            .into_any_element()
        })
        .collect()
}

/// A scene from the episode, with its number, title and what happens in it underneath.
fn episode(
    ep: &MediaItem,
    w: f32,
    entity: &Entity<CrustyFinState>,
    metrics: &DisplayMetrics,
) -> impl IntoElement + use<> {
    let key = format!("ep-card-{}", ep.ui_key());
    let t = transitions::is_hover_animated(&key);
    let h = (w * 9.0 / 16.0).round();
    let (grow_x, grow_y) = (w * 0.015 * t, h * 0.015 * t);
    let ring = metrics.d(5.);
    let scene = ep
        .thumb_url
        .clone()
        .filter(|u| !u.is_empty())
        .unwrap_or_else(|| ep.backdrop_url.clone());
    let title = match ep.episode_number {
        Some(n) => format!("{n}. {}", ep.title),
        None => ep.title.clone(),
    };
    let minutes = ep.total_duration_seconds.map_or(ep.duration_minutes, |s| (s + 59) / 60);
    let versions = ep.media_sources.as_ref().map_or(0, Vec::len);
    let facts = [
        (minutes > 0).then(|| minutes_text(minutes)),
        ep.is_played.unwrap_or(false).then(|| tr("Watched").to_string()),
        (versions > 1).then(|| trf("{} Versions", &[&versions])),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(", ");
    let hover_key = key.clone();
    let (st_play, st_menu) = (entity.clone(), entity.clone());
    let (play, menu) = (ep.clone(), ep.clone());

    // The text belongs to what is chosen, so it comes into view with the scene.
    div()
        .id(SharedString::from(key.clone()))
        .cursor(CursorStyle::PointingHand)
        .w(px(w))
        .flex()
        .flex_col()
        .on_point(move |on, window, cx| {
            transitions::set_target(&hover_key, if *on { 1.0 } else { 0.0 }, 220, window, cx);
        })
        .on_press(move |_, _, cx| {
            st_play.update(cx, |s, cx| s.play_item(play.clone(), None, None, None, true, cx));
        })
        .on_menu(move |position, _, cx| {
            st_menu.update(cx, |s, cx| {
                s.context_menu = Some(ContextMenuState { item: menu.clone(), position });
                cx.notify();
            });
        })
        .child(
            div().relative().w_full().h(px(h)).child(
                div()
                    .absolute()
                    .left(px(-grow_x))
                    .right(px(-grow_x))
                    .top(px(-grow_y))
                    .bottom(px(-grow_y))
                    .rounded(radii::media_card())
                    .bg(colors::card_placeholder())
                    .child(
                        div()
                            .relative()
                            .size_full()
                            .rounded(radii::media_card())
                            .overflow_hidden()
                            .child(
                                cover_img(SharedString::from(format!("{key}-img")), scene)
                                    .rounded(radii::media_card()),
                            )
                            .child(
                                div()
                                    .absolute()
                                    .inset_0()
                                    .rounded(radii::media_card())
                                    .bg(with_alpha(colors::black(), 0.20 * (1.0 - t))),
                            )
                            .when_some(watched_part(ep), |d, part| {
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
            ),
        )
        .child(
            div()
                .mt(px(metrics.d(18.)))
                .text_size(px(metrics.d(29.)))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(colors::text_primary())
                .truncate()
                .child(ellipsis(title)),
        )
        .child(
            div()
                .mt(px(metrics.d(4.)))
                .text_size(px(metrics.d(25.)))
                .text_color(colors::text_secondary())
                .child(facts),
        )
        .when(!ep.overview.is_empty(), |d| {
            d.child(
                div()
                    .mt(px(metrics.d(8.)))
                    .text_size(px(metrics.d(25.)))
                    .line_height(relative(1.4))
                    .text_color(colors::text_secondary())
                    .line_clamp(2)
                    .child(ep.overview.clone()),
            )
        })
}
