use gpui::{
    Animation, AnimationExt, CursorStyle, Entity, IntoElement, SharedString,
    div, prelude::*, px,
};
use crate::ui::key_nav::KeyNav;
use crate::i18n::tr;
use crate::ui::widgets::ellipsis_text::ellipsis;
use std::time::Duration;

use crate::backend::audio_ranker;
use crate::ui::app_state::CrustyFinState;
use crate::ui::theme::{AmbientPagePalette, DisplayMetrics, colors, hover_pill_layer, lerp_hsla, radii};
use crate::ui::transitions;
use crate::ui::widgets::cover_image::circle_avatar_img;
use crate::ui::widgets::text_input::TextInput;

pub const EPISODE_CHUNK_SIZE: usize = 12;
/// Partition `total` episodes into 1-based inclusive display ranges (e.g. `1..=12`, `13..=24`).
pub fn episode_chunk_ranges(total: usize, chunk_size: usize) -> Vec<(usize, usize)> {
    if total == 0 || chunk_size == 0 {
        return Vec::new();
    }
    let mut ranges = Vec::with_capacity(total.div_ceil(chunk_size));
    let mut start = 0usize;
    while start < total {
        let end = (start + chunk_size).min(total);
        ranges.push((start + 1, end));
        start = end;
    }
    ranges
}

/// Case-insensitive match against episode title, overview, or shorthand number (`12`, `e12`, `s01e12`).
pub fn episode_matches_query(ep: &crate::backend::models::MediaItem, query: &str) -> bool {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return true;
    }
    if ep.title.to_lowercase().contains(&q) || ep.overview.to_lowercase().contains(&q) {
        return true;
    }
    if let Some(ep_num) = ep.episode_number {
        let ep_plain = ep_num.to_string();
        let ep_short = format!("e{ep_num}");
        let ep_padded = format!("e{ep_num:02}");
        if ep_plain == q || ep_short.contains(&q) || ep_padded.contains(&q) {
            return true;
        }
        if let Some(s_num) = ep.season_number {
            let full_code = format!("s{s_num:02}e{ep_num:02}");
            let full_short = format!("s{s_num}e{ep_num}");
            if full_code.contains(&q) || full_short.contains(&q) {
                return true;
            }
        }
    }
    false
}

pub fn render_details_page(
    state: &CrustyFinState,
    entity: Entity<CrustyFinState>,
    metrics: &DisplayMetrics,
    ambient: &AmbientPagePalette,
    episode_search_input: &Entity<TextInput>,
    cast_scroll: &gpui::ScrollHandle,
) -> impl IntoElement {
    let Some(item) = state.selected_media_for_details.as_ref() else {
        return div().into_any_element();
    };
    if item.is_person() {
        return crate::ui::components::person_page::render_person_page(
            state, entity, metrics, ambient,
        );
    }
    let credits = crate::backend::credits::credits(item.people.as_deref().unwrap_or(&[]));

    // Admin actions and Media Info go to the server of the version picked.
    let (admin_origin, admin_id) = state.admin_target(item);

    let sources = item.media_sources.as_deref().unwrap_or(&[]);
    let show_server_badges = state.show_server_badges();
    let version_labels =
        crate::backend::models::federated_source_labels(sources, show_server_badges, &item.title);
    let active_source = state
        .selected_source
        .as_ref()
        .and_then(|sid| sources.iter().find(|s| s.matches(sid)))
        .or_else(|| sources.first());

    let tracks = active_source
        .map(|s| s.media_streams.as_slice())
        .or(item.media_streams.as_deref())
        .unwrap_or(&[]);

    let ranked_audio = audio_ranker::score_and_rank_audio_tracks(
        item,
        tracks,
        &state.media_prefs.preferred_audio_language,
    );
    let sub_tracks: Vec<_> = tracks
        .iter()
        .filter(|t| t.stream_type.eq_ignore_ascii_case("Subtitle"))
        .collect();

    let active_audio_idx = state
        .selected_audio_stream_index
        .or_else(|| ranked_audio.first().map(|r| r.track.index));
    let active_sub_idx: Option<i32> = match state.selected_subtitle_stream_index {
        Some(explicit) => explicit,
        None => {
            let aud_lang = active_audio_idx.and_then(|idx| {
                tracks
                    .iter()
                    .find(|t| t.index == idx)
                    .and_then(|t| t.language.as_deref())
            });
            audio_ranker::select_preferred_subtitle_track(
                tracks,
                &state.media_prefs.default_subtitle_mode,
                &state.media_prefs.preferred_subtitle_language,
                audio_ranker::spoken(
                    aud_lang,
                    active_source.and_then(|s| s.audio_tag()),
                    &state.media_prefs.preferred_subtitle_language,
                ),
            )
        }
    };

    let selected = item.state_for(admin_origin.as_deref(), &admin_id);

    let head_metrics = metrics;
    let metrics = &metrics.larger(1.3);
    let pad_x = metrics.d(56.);
    let ui_scale = metrics.scale;
    let sec_title_px = metrics.section_title_px;

    div()
        .w_full()
        .flex_shrink_0()
        .flex()
        .flex_col()
        .child(super::details_head::render_details_head(
            item,
            &credits,
            super::details_head::Playing {
                source: active_source.map(|s| s.key()),
                audio: active_audio_idx,
                subtitle: active_sub_idx,
                watched: selected.played.unwrap_or(false),
            },
            state.details_opened_at,
            &entity,
            head_metrics,
        ))
        .child(
            div()
                .w_full()
                .flex()
                .flex_col()
                .pb(px(64.))
                // VERSION / AUDIO / SUBTITLE TRACK PANEL
                .when(
            sources.len() > 1 || ranked_audio.len() > 1 || !sub_tracks.is_empty(),
            |col| {
                col.child(
                    div()
                        .px(px(pad_x))
                        .mt(px(8.))
                        .child(
                            div()
                                .grid()
                                .grid_cols(3)
                                .gap(px(head_metrics.d(36.)))
                                // Column 1: Video Versions
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(10.))
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(px(8.))
                                                .text_size(px(head_metrics.d(30.)))
                                                .font_weight(gpui::FontWeight::BOLD)
                                                .child(tr("Version")),
                                        )
                                        .children(sources.iter().zip(version_labels).enumerate().map(|(idx, (src, label))| {
                                            let active = active_source
                                                .map(|a| std::ptr::eq(a, src))
                                                .unwrap_or(false);
                                            let sid = src.key();
                                            let st_src = entity.clone();
                                            track_select_row(
                                                SharedString::from(format!("vsrc-{idx}-{}", src.id)),
                                                label,
                                                None,
                                                active,
                                                move |cx| {
                                                    st_src.update(cx, |s, cx| {
                                                        s.selected_source = Some(sid.clone());
                                                        s.selected_audio_stream_index = None;
                                                        s.selected_subtitle_stream_index = None;
                                                        cx.notify();
                                                    });
                                                },
                                            )
                                        }))
                                        .when(sources.is_empty(), |c| {
                                            c.child(
                                                div()
                                                    .text_size(px(crate::ui::theme::ft(12.)))
                                                    .text_color(colors::text_subtle())
                                                    .child(tr("Default Direct Stream")),
                                            )
                                        }),
                                )
                                // Column 2: Preferred Audio Track
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(10.))
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(px(8.))
                                                .text_size(px(head_metrics.d(30.)))
                                                .font_weight(gpui::FontWeight::BOLD)
                                                .child(tr("Audio")),
                                        )
                                        .child(
                                            div()
                                                .id("det-aud-scroll")
                                                .max_h(px(head_metrics.d(420.)))
                                                .scroll_list()
                                                .flex()
                                                .flex_col()
                                                .gap(px(6.))
                                                .children(ranked_audio.iter().map(|rt| {
                                                    let idx = rt.track.index;
                                                    let active = active_audio_idx == Some(idx);
                                                    let st_aud = entity.clone();
                                                    let badge = if rt.is_original {
                                                        Some((tr("Native"), true))
                                                    } else if rt.is_dub {
                                                        Some((tr("Dub"), false))
                                                    } else {
                                                        None
                                                    };
                                                    let label = rt
                                                        .track
                                                        .display_title
                                                        .clone()
                                                        .filter(|s| !s.trim().is_empty())
                                                        .unwrap_or_else(|| rt.track.codec.to_uppercase());
                                                    track_select_row(
                                                        SharedString::from(format!("aud-{}", idx)),
                                                        label,
                                                        badge,
                                                        active,
                                                        move |cx| {
                                                            st_aud.update(cx, |s, cx| {
                                                                s.selected_audio_stream_index = Some(idx);
                                                                cx.notify();
                                                            });
                                                        },
                                                    )
                                                })),
                                        )
                                        .when(ranked_audio.is_empty(), |c| {
                                            c.child(
                                                div()
                                                    .text_size(px(crate::ui::theme::ft(12.)))
                                                    .text_color(colors::text_subtle())
                                                    .child(tr("No audio track list")),
                                            )
                                        }),
                                )
                                // Column 3: Preferred Subtitles
                                .child(
                                div()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(px(10.))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(8.))
                                            .text_size(px(head_metrics.d(30.)))
                                            .font_weight(gpui::FontWeight::BOLD)
                                            .child(tr("Subtitles")),
                                    )
                                    .child(
                                        div()
                                            .id("det-sub-scroll")
                                            .max_h(px(head_metrics.d(420.)))
                                            .scroll_list()
                                            .flex()
                                            .flex_col()
                                            .gap(px(6.))
                                            .child({
                                                let active = active_sub_idx.is_none();
                                                let st_sub_off = entity.clone();
                                                track_select_row(
                                                    "sub-off".into(),
                                                    tr("Off / No Subtitles").to_string(),
                                                    None,
                                                    active,
                                                    move |cx| {
                                                        st_sub_off.update(cx, |s, cx| {
                                                            s.selected_subtitle_stream_index =
                                                                Some(None);
                                                            cx.notify();
                                                        });
                                                    },
                                                )
                                            })
                                            .children(sub_tracks.iter().map(|st_tr| {
                                                let idx = st_tr.index;
                                                let active = active_sub_idx == Some(idx);
                                                let st_sub = entity.clone();
                                                let badge = if st_tr.is_forced.unwrap_or(false) {
                                                    Some((tr("Forced"), false))
                                                } else {
                                                    None
                                                };
                                                let label = st_tr
                                                    .display_title
                                                    .clone()
                                                    .filter(|s| !s.trim().is_empty())
                                                    .unwrap_or_else(|| {
                                                        st_tr
                                                            .language
                                                            .clone()
                                                            .filter(|s| !s.trim().is_empty())
                                                            .unwrap_or_else(|| tr("Subtitles").into())
                                                    });
                                            track_select_row(
                                                SharedString::from(format!("sub-{}", idx)),
                                                label,
                                                badge,
                                                active,
                                                move |cx| {
                                                    st_sub.update(cx, |s, cx| {
                                                        s.selected_subtitle_stream_index =
                                                            Some(Some(idx));
                                                        cx.notify();
                                                    });
                                                },
                                            )
                                        })),
                                    ),
                                ),
                        ),
                )
            },
        )
        .when(
            !state.details_seasons.is_empty()
                || !state.details_episodes.is_empty()
                || state.details_episodes_loading,
            |col| {
                col.child(super::episodes::render_episodes(
                    state,
                    item,
                    &entity,
                    episode_search_input,
                    head_metrics,
                ))
            },
        )
        // CAST HORIZONTAL SCROLLER (the crew is named under the overview)
        .when(!credits.cast.is_empty(), |col| {
            let people = &credits.cast;
            let cast_from = std::rc::Rc::new(item.clone());
            let cast_track = cast_scroll.clone();
            col.child(
                div()
                    .px(px(pad_x))
                    .mt(px(32.))
                    .flex()
                    .flex_col()
                    .gap(px(14.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(sec_title_px))
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(colors::text_primary())
                                    .child(tr("Cast")),
                            )
                            .child(
                                crate::ui::widgets::scroll_controls::horizontal_scroll_arrows(
                                    "det-cast-scroll".into(),
                                    "det-cast-prev".into(),
                                    "det-cast-next".into(),
                                    cast_scroll.clone(),
                                    (head_metrics.d(230.) + 14.0) * 3.0,
                                    metrics.s(30.0),
                                    metrics.s(14.0),
                                    ui_scale,
                                ),
                            ),
                    )
                    .child(
                        {
                            let sc = div()
                                .id("det-cast-scroll")
                                .w_full()
                                .map(|row| transitions::horizontal_strip(row, &cast_track, "det-cast-scroll"))
                                .pb(px(6.))
                                .flex()
                                .flex_row()
                                .gap(px(14.));
                            sc.children(people.iter().take(40).enumerate().map(|(i, person)| {
                                let st_person = entity.clone();
                                let open_from = cast_from.clone();
                                let open_who = person.clone();
                                let primary = person.image_url.clone().unwrap_or_default();
                                let fallback = person.fallback_image_url.clone().unwrap_or_default();
                                let initials = person
                                    .name
                                    .split_whitespace()
                                    .filter_map(|w| w.chars().next())
                                    .take(2)
                                    .collect::<String>()
                                    .to_uppercase();
                                let role = person
                                    .role
                                    .clone()
                                    .filter(|r| !r.trim().is_empty())
                                    .or_else(|| {
                                        person
                                            .member_type
                                            .as_deref()
                                            .filter(|t| t.eq_ignore_ascii_case("GuestStar"))
                                            .map(|_| tr("Guest star").to_string())
                                    })
                                    .unwrap_or_default();

                                div()
                                    .id(SharedString::from(format!("cast-card-{i}")))
                                    .w(px(head_metrics.d(230.)))
                                    .flex_shrink_0()
                                    .cursor(CursorStyle::PointingHand)
                                        .on_point({
                                            let key = format!("cast-card-{i}");
                                            move |on, window, cx| {
                                                transitions::set_target(&key, if *on { 1.0 } else { 0.0 }, 180, window, cx);
                                            }
                                        })
                                    .on_press(move |_, _, cx| {
                                        st_person.update(cx, |s, cx| {
                                            s.open_person(&open_who, &open_from, cx)
                                        });
                                    })
                                    .flex()
                                    .flex_col()
                                    .items_center()
                                    .gap(px(10.))
                                    .child(
                                        div()
                                            .size(px(head_metrics.d(190.)))
                                            .rounded(px(999.))
                                            .bg(ambient.card_placeholder)
                                            .border(px(head_metrics.d(5.)))
                                                .border_color(crate::ui::theme::with_alpha(
                                                    colors::accent(),
                                                    transitions::is_hover_animated(&format!("cast-card-{i}")),
                                                ))
                                            .overflow_hidden()
                                            .child(
                                                circle_avatar_img(
                                                    SharedString::from(format!("cast-av-{}-{}", person.id, person.name)),
                                                    primary,
                                                )
                                                .with_fallback_uri(fallback)
                                                .with_fallback(move || {
                                                    div()
                                                        .size_full()
                                                        .flex()
                                                        .items_center()
                                                        .justify_center()
                                                        .text_size(px(crate::ui::theme::ft(22.)))
                                                        .font_weight(gpui::FontWeight::BOLD)
                                                        .text_color(colors::text_muted())
                                                        .child(initials.clone())
                                                        .into_any_element()
                                                }),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .w(px(head_metrics.d(220.)))
                                            .flex()
                                            .flex_col()
                                            .items_center()
                                            .gap(px(2.))
                                            .child(
                                                div()
                                                    .max_w(px(head_metrics.d(220.)))
                                                    .text_size(px(crate::ui::theme::ft(15.)))
                                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                                    .text_color(colors::text_primary())
                                                    .truncate()
                                                    .child(ellipsis(person.name.clone())),
                                            )
                                            .when(!role.is_empty(), |d| {
                                                d.child(
                                                    div()
                                                        .max_w(px(head_metrics.d(220.)))
                                                        .text_size(px(crate::ui::theme::ft(13.)))
                                                        .text_color(colors::text_muted())
                                                        .truncate()
                                                        .child(ellipsis(role)),
                                                )
                                            }),
                                    )
                            }))
                        },
                    ),
            )
        })
        )
        .with_animation(
            SharedString::from(format!("details-fade-{}", item.id)),
            Animation::new(Duration::from_millis(200)).with_easing(gpui::ease_out_quint()),
            |this, delta| this.opacity(0.2 + delta * 0.8),
        )
        .into_any_element()
}

fn track_select_row(
    id: SharedString,
    label: String,
    badge: Option<(&'static str, bool)>,
    active: bool,
    on_click: impl Fn(&mut gpui::App) + 'static,
) -> impl IntoElement {
    let key = format!("det-track-{}", id);
    let hover_t = transitions::is_hover_animated(&key);
    let key_hover = key.clone();
    let eff_bg = lerp_hsla(
        if active {
            colors::ink_alpha(0.095)
        } else {
            colors::ink_alpha(0.03)
        },
        colors::accent(),
        hover_t,
    );

    div()
        .id(id)
        .cursor(CursorStyle::PointingHand)
        .relative()
        .px(px(12.))
        .py(px(9.))
        .flex()
        .items_center()
        .justify_between()
        .gap(px(8.))
        .on_point(move |hovered, window, cx| {
            transitions::set_target(
                &key_hover,
                if *hovered { 1.0 } else { 0.0 },
                165,
                window,
                cx,
            );
        })
        .on_press(move |_, _, cx| on_click(cx))
        .child(hover_pill_layer(hover_t, 1.5, radii::control(), eff_bg))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_size(px(crate::ui::theme::ft(16.)))
                .font_weight(if active {
                    gpui::FontWeight::SEMIBOLD
                } else {
                    gpui::FontWeight::MEDIUM
                })
                .text_color(lerp_hsla(
                    if active { colors::text_primary() } else { colors::text_secondary() },
                    colors::on_accent(),
                    hover_t,
                ))
                .truncate()
                .child(ellipsis(label)),
        )
        .when_some(badge, |r, (btxt, is_emerald)| {
            r.child(
                div()
                    .px(px(7.))
                    .py(px(2.))
                    .rounded(radii::pill())
                    .bg(if is_emerald {
                        colors::emerald_tint()
                    } else {
                        colors::amber_tint()
                    })
                    .border_1()
                    .border_color(if is_emerald {
                        colors::emerald_border()
                    } else {
                        colors::amber_border()
                    })
                    .text_size(px(crate::ui::theme::ft(10.)))
                    .font_weight(gpui::FontWeight::BOLD)
                    .text_color(if is_emerald {
                        colors::emerald_light()
                    } else {
                        colors::amber_light()
                    })
                    .child(btxt),
            )
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::models::MediaItem;

    fn make_episode(id: &str, title: &str, overview: &str, s_num: i32, e_num: i32) -> MediaItem {
        MediaItem {
            origin_user_id: None,
            id: id.to_string(),
            title: title.to_string(),
            series_title: Some("Example Show".to_string()),
            series_id: Some("series-1".to_string()),
            season_id: Some("season-1".to_string()),
            season_number: Some(s_num),
            episode_number: Some(e_num),
            album_artist: None,
            year: 2024,
            rating: String::new(),
            resolution: String::new(),
            audio_codec: String::new(),
            duration_minutes: 42,
            playback_position_seconds: None,
            total_duration_seconds: Some(2520),
            overview: overview.to_string(),
            tagline: None,
            original_title: None,
            genres: Vec::new(),
            backdrop_url: String::new(),
            poster_url: String::new(),
            thumb_url: None,
            logo_url: None,
            parent_thumb_item_id: None,
            parent_thumb_image_tag: None,
            is_played: Some(false),
            is_favorite: Some(false),
            direct_play_supported: true,
            media_type: Some("Episode".to_string()),
            stream_url: None,
            media_sources: None,
            media_streams: None,
            people: None,
            community_rating: None,
            official_rating: None,
            production_locations: None,
            date_created: None,
            premiere_date: None,
            album: None,
            album_id: None,
            artists: None,
            child_count: None,
            origin_server_id: None,
            origin_server_name: None,
            provider_ids: None,
            merged_origins: Vec::new(),
            last_played_date: None,
        }
    }

    #[test]
    fn episode_chunk_ranges_splits_into_12_episode_pages() {
        assert_eq!(episode_chunk_ranges(0, 12), Vec::<(usize, usize)>::new());
        assert_eq!(episode_chunk_ranges(6, 12), vec![(1, 6)]);
        assert_eq!(episode_chunk_ranges(12, 12), vec![(1, 12)]);
        assert_eq!(
            episode_chunk_ranges(25, 12),
            vec![(1, 12), (13, 24), (25, 25)]
        );
        assert_eq!(
            episode_chunk_ranges(36, 12),
            vec![(1, 12), (13, 24), (25, 36)]
        );
    }

    #[test]
    fn episode_matches_query_checks_title_overview_and_numbers() {
        let ep = make_episode(
            "ep-5",
            "The Train Job",
            "Serenity crew takes a suspicious heist in Paradiso.",
            2,
            5,
        );
        assert!(episode_matches_query(&ep, ""));
        assert!(episode_matches_query(&ep, "   "));
        assert!(episode_matches_query(&ep, "train"));
        assert!(episode_matches_query(&ep, "PARADISO"));
        assert!(episode_matches_query(&ep, "5"));
        assert!(episode_matches_query(&ep, "e05"));
        assert!(episode_matches_query(&ep, "s02e05"));
        assert!(!episode_matches_query(&ep, "season finale"));
    }
}
