use gpui::{
    AnimationExt, AppContext, Context, CursorStyle, Entity, Focusable, IntoElement, KeyDownEvent,
    ObjectFit, SharedString, SharedUri, Subscription, Window, div, img, prelude::*, px,
};
use crate::ui::key_nav::KeyNav;
use crate::i18n::tr;
use crate::ui::widgets::ellipsis_text::ellipsis;
use std::collections::HashSet;

use crate::backend::models::MediaItem;
use crate::ui::app_state::CrustyFinState;
use crate::ui::icons::{IconName, icon};
use crate::ui::theme::{DisplayMetrics, colors, radii};
use crate::ui::widgets::text_input::{TextInput, TextInputEvent};

pub struct QuickSearchModal {
    app_state: Entity<CrustyFinState>,
    input: Entity<TextInput>,
    selected_idx: usize,
    list: gpui::ScrollHandle,
    _sub: Subscription,
}

impl QuickSearchModal {
    pub fn new(app_state: Entity<CrustyFinState>, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| {
            TextInput::new(cx)
                .with_placeholder(tr("Search movies, TV series, episodes, YouTube, music..."))
                .text_size(px(crate::ui::theme::ft(24.)))
        });
        let sub = cx.subscribe(&input, |this, _, ev: &TextInputEvent, cx| match ev {
            TextInputEvent::Change(_) => {
                this.selected_idx = 0;
                cx.notify();
            }
            TextInputEvent::Submit(_) => {
                this.activate_selected(cx);
            }
        });
        Self {
            app_state,
            input,
            selected_idx: 0,
            list: Default::default(),
            _sub: sub,
        }
    }

    pub fn focus_input(&self, window: &mut Window, cx: &gpui::App) {
        self.input.read(cx).focus_handle(cx).focus(window);
    }

    fn compute_results(&self, cx: &gpui::App) -> Vec<MediaItem> {
        let q = self.input.read(cx).text().trim().to_lowercase();
        let st = self.app_state.read(cx);
        let mut seen = HashSet::new();
        let mut results = Vec::new();
        for item in st
            .movies_catalog
            .iter()
            .chain(st.shows_catalog.iter())
            .chain(st.youtube_catalog.iter())
            .chain(st.library_items.values().flatten())
            .chain(st.music_albums.iter())
            .chain(st.music_songs.iter())
        {
            // A title shows once: the same item in several lists, or another server's copy of
            // a title already listed.
            let copies: Vec<(String, String)> = crate::backend::federation::item_origins(item)
                .into_iter()
                .map(|o| (o.server_id, o.item_id))
                .collect();
            if copies.iter().any(|c| seen.contains(c)) {
                continue;
            }
            seen.extend(copies);
            if q.is_empty()
                || item.title.to_lowercase().contains(&q)
                || item.original_title.as_deref().is_some_and(|t| t.to_lowercase().contains(&q))
                || item.genres.iter().any(|g| g.to_lowercase().contains(&q))
                || item
                    .album_artist
                    .as_deref()
                    .map(|a| a.to_lowercase().contains(&q))
                    .unwrap_or(false)
            {
                results.push(item.clone());
                if results.len() >= 18 {
                    break;
                }
            }
        }
        results
    }

    fn activate_selected(&mut self, cx: &mut Context<Self>) {
        let results = self.compute_results(cx);
        if let Some(item) = results.get(self.selected_idx).cloned() {
            self.app_state.update(cx, |s, cx| {
                s.active_modal = None;
                s.open_details(item, cx);
            });
        }
    }
}

impl Render for QuickSearchModal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let vp = window.viewport_size();
        let prefs = self.app_state.read(cx).home_prefs.clone();
        let metrics = DisplayMetrics::compute_for(vp.width.into(), vp.height.into(), &prefs);
        let d = |n: f32| px(metrics.d(n));
        let results = self.compute_results(cx);
        let count = results.len();
        self.selected_idx = self.selected_idx.min(count.saturating_sub(1));
        let chosen = self.selected_idx;

        super::modal_backdrop("search-overlay")
            .pt(d(90.))
            .pb(d(60.))
            .px(d(40.))
            .items_start()
            .on_key_down(cx.listener(move |this, ev: &KeyDownEvent, _, cx| {
                // The text stays where the typing goes; the arrows go through what it finds.
                let step = match ev.keystroke.key.as_str() {
                    "down" => 1,
                    "up" => count.saturating_sub(1),
                    _ => return,
                };
                cx.stop_propagation();
                if count > 0 {
                    this.selected_idx = (this.selected_idx + step) % count;
                    this.list.scroll_to_item(this.selected_idx);
                    cx.notify();
                }
            }))
            .child(
                div()
                    .id("search-panel")
                    .w(d(1240.))
                    .max_w_full()
                    .max_h_full()
                    .rounded(radii::modal())
                    .bg(colors::surface())
                    .overflow_hidden()
                    .on_press(cx.listener(|this, _, window, cx| {
                        this.input.read(cx).focus(window);
                        cx.stop_propagation();
                    }))
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .flex_shrink_0()
                            .h(d(116.))
                            .px(d(40.))
                            .border_b(d(4.))
                            .border_color(colors::accent())
                            .flex()
                            .items_center()
                            .gap(d(24.))
                            .child(icon(IconName::Search, metrics.d(36.), colors::text_secondary()))
                            .child(div().flex_1().min_w_0().child(self.input.clone())),
                    )
                    .child(
                        div()
                            .id("search-results-list")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .track_scroll(&self.list)
                            .p(d(16.))
                            .flex()
                            .flex_col()
                            .when(count == 0, |col| {
                                col.child(
                                    div()
                                        .p(d(24.))
                                        .text_size(d(29.))
                                        .text_color(colors::text_secondary())
                                        .child(tr("No library matches found")),
                                )
                            })
                            .children(results.into_iter().enumerate().map(|(i, item)| {
                                let on = i == chosen;
                                let kind = item.media_type.as_deref().unwrap_or("Movie");
                                let is = |k: &str| kind.eq_ignore_ascii_case(k);
                                let kind = if is("Series") {
                                    tr("Series")
                                } else if is("Video") {
                                    "YouTube"
                                } else if is("Audio") || is("MusicAlbum") {
                                    tr("Music")
                                } else {
                                    tr("Movie")
                                };
                                let facts = [
                                    Some(kind.to_string()),
                                    (item.year > 0).then(|| item.year.to_string()),
                                    (!item.genres.is_empty()).then(|| item.genres.join(", ")),
                                    crate::ui::widgets::media_card::server_badge(&item),
                                ]
                                .into_iter()
                                .flatten()
                                .collect::<Vec<_>>()
                                .join(", ");
                                let title = item.title.clone();
                                let poster = item.poster_url.clone();
                                div()
                                    .id(SharedString::from(format!("qs-row-{}-{}", i, item.id)))
                                    .cursor(CursorStyle::PointingHand)
                                    .flex_shrink_0()
                                    .p(d(14.))
                                    .rounded(radii::control())
                                    .when(on, |r| r.bg(colors::accent()))
                                    .flex()
                                    .items_center()
                                    .gap(d(28.))
                                    .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                                        if *over && !crate::ui::key_nav::active() {
                                            this.selected_idx = i;
                                            cx.notify();
                                        }
                                    }))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.app_state.update(cx, |s, cx| {
                                            s.active_modal = None;
                                            s.open_details(item.clone(), cx);
                                        });
                                    }))
                                    .child(
                                        div()
                                            .w(d(76.))
                                            .h(d(114.))
                                            .rounded(radii::media_card())
                                            .bg(colors::card_placeholder())
                                            .overflow_hidden()
                                            .flex_shrink_0()
                                            .child(
                                                img(SharedUri::from(poster))
                                                    .size_full()
                                                    .rounded(radii::media_card())
                                                    .object_fit(ObjectFit::Cover),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .child(
                                                div()
                                                    .text_size(d(32.))
                                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                                    .text_color(if on {
                                                        colors::on_accent()
                                                    } else {
                                                        colors::text_primary()
                                                    })
                                                    .truncate()
                                                    .child(ellipsis(title)),
                                            )
                                            .child(
                                                div()
                                                    .mt(d(4.))
                                                    .text_size(d(25.))
                                                    .text_color(if on {
                                                        colors::on_accent()
                                                    } else {
                                                        colors::text_secondary()
                                                    })
                                                    .truncate()
                                                    .child(ellipsis(facts)),
                                            ),
                                    )
                            })),
                    )
                    .with_animation(
                        "qs-fade-in",
                        gpui::Animation::new(std::time::Duration::from_millis(140))
                            .with_easing(gpui::ease_out_quint()),
                        |el, delta| el.opacity(0.2 + delta * 0.8),
                    ),
            )
    }
}
