//! Finds the title being imported on TMDB, so its name, year and place in the library come out right.

use std::time::Duration;

use gpui::{Context, CursorStyle, IntoElement, SharedString, div, prelude::*, px, relative};

use super::ImportPage;
use super::numbering::Count;
use crate::backend::jellyfin::user_facing_error;
use crate::backend::titles::{FoundTitle, Search, TitleDetails, TitleIds, TitleKind};
use crate::i18n::{tr, trf};
use crate::ui::app_state::{ActiveModal, FollowOf};
use crate::ui::icons::IconName;
use crate::ui::key_nav::KeyNav;
use crate::ui::theme::{DisplayMetrics, colors, lerp_hsla, radii};
use crate::ui::transitions;
use crate::ui::widgets::button::{On, button};
use crate::ui::widgets::cover_image::cover_img;

/// As many as fit in a row of the form.
const SHOWN: usize = 5;

type Query = (String, Option<u16>);

#[derive(Default)]
pub(super) struct Finder {
    /// The server can't search, and why, if it said.
    off: Option<Option<String>>,
    /// What the results are for, or will be.
    query: Option<Query>,
    found: Vec<FoundTitle>,
    failed: Option<String>,
    pub(super) chosen: Option<Chosen>,
    pub(super) count: Count,
}

pub(super) struct Chosen {
    pub(super) title: FoundTitle,
    pub(super) details: Option<TitleDetails>,
    /// The details are on their way.
    pub(super) pending: bool,
}

impl ImportPage {
    fn typed_title(&self, cx: &Context<Self>) -> Query {
        (self.title.read(cx).text().trim().to_string(), self.year.read(cx).text().trim().parse().ok())
    }

    /// Searches for what the title and year say, once they settle.
    pub(super) fn look_up_title(&mut self, cx: &mut Context<Self>) {
        let query = self.typed_title(cx);
        if self.beside.is_some() || self.finder.off.is_some() || self.finder.query.as_ref() == Some(&query) {
            return;
        }
        self.finder = Finder { query: Some(query.clone()), ..Finder::default() };
        cx.notify();
        if query.0.chars().count() < 2 {
            return;
        }
        let Some(client) = self.client(cx) else { return };
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(450)).await;
            let current = |this: &Self| this.finder.query.as_ref() == Some(&query);
            if !this.update(cx, |this, _| current(this)).unwrap_or(false) {
                return;
            }
            let (text, year) = query.clone();
            let res = crate::tokio_rt::run_tokio(async move { client.search_titles(&text, year).await }).await;
            let _ = this.update(cx, |this, cx| {
                if !current(this) {
                    return;
                }
                match res {
                    Ok(Search::Found(found)) => this.finder.found = found,
                    Ok(Search::Off(why)) => this.finder.off = Some(why),
                    Err(e) => this.finder.failed = Some(user_facing_error(&e)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Who the title is, for the server to keep with the file.
    pub(super) fn chosen_ids(&self) -> Option<TitleIds> {
        let chosen = self.finder.chosen.as_ref()?;
        Some(chosen.details.as_ref().map_or(&chosen.title, |d| &d.title).ids.clone())
    }

    pub(super) fn has_chosen_title(&self) -> bool {
        self.finder.chosen.is_some()
    }

    pub(super) fn forget_title(&mut self) {
        self.finder = Finder { off: self.finder.off.take(), ..Finder::default() };
    }

    fn choose_title(&mut self, title: FoundTitle, cx: &mut Context<Self>) {
        self.form_error = None;
        self.looking = false;
        self.is_episode = title.kind == TitleKind::Series;
        // Kept as if typed, so the next link doesn't rename it.
        self.guessed_title.clear();
        let year = title.year.map(|y| y.to_string()).unwrap_or_default();
        self.title.update(cx, |i, cx| i.set_text(title.title.clone(), cx));
        self.year.update(cx, |i, cx| i.set_text(year, cx));
        self.finder.query = Some(self.typed_title(cx));
        self.finder.chosen = Some(Chosen { title: title.clone(), details: None, pending: true });
        self.finder.count = Count::default();
        cx.notify();
        if let Some(item) = title.item.clone() {
            self.go_beside(item, self.is_episode, cx);
        }
        self.look_at_seasons(title, cx);
    }

    /// Asks for what the search didn't say of the chosen title.
    pub(super) fn look_at_seasons(&mut self, title: FoundTitle, cx: &mut Context<Self>) {
        let Some(client) = self.client(cx) else { return };
        cx.spawn(async move |this, cx| {
            let asked = title.clone();
            let res = crate::tokio_rt::run_tokio(async move { client.title_details(&asked).await }).await;
            let _ = this.update(cx, |this, cx| {
                let Some(chosen) = this.finder.chosen.as_mut().filter(|c| c.title == title) else { return };
                chosen.pending = false;
                match res {
                    Ok(d) => {
                        chosen.details = Some(d);
                        this.settle_numbering(cx);
                    }
                    // The search already said enough to import it.
                    Err(e) => log::warn!("no details of the chosen title: {e:#}"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn render_titles(&self, metrics: &DisplayMetrics, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        if let Some(chosen) = &self.finder.chosen {
            return Some(self.render_chosen(chosen, metrics, cx).into_any_element());
        }
        let line = |text: String| {
            let text = div().mb(px(metrics.d(24.))).text_size(px(metrics.d(23.))).line_height(relative(1.35)).child(text);
            Some(text.text_color(colors::text_secondary()).into_any_element())
        };
        if let Some(why) = &self.finder.off {
            return why.clone().and_then(line);
        }
        if let Some(e) = &self.finder.failed {
            return line(e.clone());
        }
        // Several files at once are always episodes.
        let fits = |t: &&FoundTitle| self.picked.is_empty() || t.kind == TitleKind::Series;
        let found: Vec<&FoundTitle> = self.finder.found.iter().filter(fits).take(SHOWN).collect();
        if found.is_empty() {
            return None;
        }
        let cards: Vec<_> = found.into_iter().enumerate().map(|(i, t)| self.render_found(i, t, metrics, cx)).collect();
        Some(
            div()
                .mb(px(metrics.d(28.)))
                .child(div().mb(px(metrics.d(14.))).text_size(px(metrics.d(25.))).text_color(colors::text_secondary()).child(tr("Is it one of these?")))
                .child(div().flex().gap(px(metrics.d(18.))).children(cards))
                .child(credit(metrics))
                .into_any_element(),
        )
    }

    fn render_found(&self, i: usize, found: &FoundTitle, metrics: &DisplayMetrics, cx: &mut Context<Self>) -> gpui::AnyElement {
        let id = SharedString::from(format!("import-title-{i}"));
        let t = transitions::is_hover_animated(&id);
        let (hover, title) = (id.clone(), found.clone());
        let kind = if found.kind == TitleKind::Series { tr("Series") } else { tr("Movie") };
        div()
            .id(id)
            .w(px(metrics.d(158.)))
            .flex_shrink_0()
            .cursor(CursorStyle::PointingHand)
            .on_point(move |on, window, cx| {
                transitions::set_target(&hover, if *on { 1.0 } else { 0.0 }, 140, window, cx);
            })
            .on_press(cx.listener(move |this, _, _, cx| this.choose_title(title.clone(), cx)))
            .child(
                div()
                    .rounded(radii::media_card())
                    .border(px(metrics.d(4.).max(2.0)))
                    .border_color(lerp_hsla(colors::ink_alpha(0.0), colors::accent(), t))
                    .child(poster(format!("import-title-img-{:?}", found.ids.tmdb), found, 150., metrics)),
            )
            .child(
                div()
                    .mt(px(metrics.d(10.)))
                    .text_size(px(metrics.d(22.)))
                    .line_height(relative(1.25))
                    .line_clamp(2)
                    .text_ellipsis()
                    .text_color(lerp_hsla(colors::text_primary(), colors::accent(), t))
                    .child(found.title.clone()),
            )
            .child(
                div()
                    .mt(px(metrics.d(4.)))
                    .text_size(px(metrics.d(20.)))
                    .text_color(colors::text_secondary())
                    .child(match found.year {
                        Some(y) => format!("{kind}, {y}"),
                        None => kind.to_string(),
                    }),
            )
            .when(found.item.is_some(), |d| {
                d.child(div().mt(px(metrics.d(4.))).text_size(px(metrics.d(20.))).text_color(colors::accent()).child(tr("In the library")))
            })
            .into_any_element()
    }

    fn render_chosen(&self, chosen: &Chosen, metrics: &DisplayMetrics, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        let found = &chosen.title;
        let name = match found.year {
            Some(y) => format!("{} ({y})", found.title),
            None => found.title.clone(),
        };
        let typed = self.typed_number(cx);
        let asked = typed.and_then(|n| self.placed(n)).map(|(s, _)| s).or(typed.and_then(|n| n.season)).or((!self.counts_up()).then_some(0));
        let series = chosen.details.as_ref().filter(|_| found.kind == TitleKind::Series);
        let series_id = found.ids.tmdb.filter(|_| found.kind == TitleKind::Series && self.can_follow());
        let mut lines: Vec<String> = Vec::new();
        if !found.original_title.is_empty() && found.original_title != found.title {
            lines.push(trf("Original title: {}", &[&found.original_title]));
        }
        lines.extend(series.and_then(TitleDetails::tally));
        lines.extend(series.and_then(|d| d.season(asked)).map(|s| s.label()));
        if found.kind == TitleKind::Movie && found.item.is_some() {
            lines.push(tr("In the library").to_string());
        }
        div()
            .mb(px(metrics.d(28.)))
            .flex()
            .items_start()
            .gap(px(metrics.d(22.)))
            .child(poster(format!("import-chosen-img-{:?}", found.ids.tmdb), found, 130., metrics))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().text_size(px(metrics.d(29.))).line_height(relative(1.3)).font_weight(gpui::FontWeight::SEMIBOLD).child(name))
                    .children(lines.into_iter().map(|l| {
                        div().mt(px(metrics.d(4.))).text_size(px(metrics.d(23.))).line_height(relative(1.35)).text_color(colors::text_secondary()).child(l)
                    }))
                    .child(credit(metrics))
                    .when_some(series_id, |d, id| {
                        let (app, name) = (self.app_state.clone(), found.title.clone());
                        let label = if self.follows(id) { tr("Following") } else { tr("Follow series") };
                        d.child(div().mt(px(metrics.d(18.))).flex().child(button("import-follow", Some(IconName::Tv), label, On::Page, false, metrics, move |_, _, cx| {
                            let modal = ActiveModal::Follow { of: FollowOf::Tmdb(id), title: name.clone() };
                            app.update(cx, |s, cx| {
                                s.active_modal = Some(modal);
                                cx.notify();
                            })
                        })))
                    }),
            )
            // Beside a title already there, its own row has the way out.
            .when(self.beside.is_none(), |d| {
                d.child(div().flex_shrink_0().child(button("import-title-other", None, tr("Choose another"), On::Page, false, metrics, move |_, _, cx| {
                    this.update(cx, |this, cx| {
                        this.finder.chosen = None;
                        this.finder.count = Count::default();
                        this.finder.query = None;
                        this.look_up_title(cx);
                    })
                })))
            })
    }
}

fn poster(id: String, found: &FoundTitle, width: f32, metrics: &DisplayMetrics) -> impl IntoElement {
    div()
        .flex_shrink_0()
        .w(px(metrics.d(width)))
        .h(px(metrics.d(width * 1.5)))
        .rounded(radii::media_card())
        .overflow_hidden()
        .bg(colors::card_placeholder())
        .when_some(found.poster.clone(), |d, url| d.child(cover_img(id, url).rounded(radii::media_card())))
}

/// TMDB asks for this wherever its data shows.
fn credit(metrics: &DisplayMetrics) -> impl IntoElement {
    div()
        .mt(px(metrics.d(12.)))
        .text_size(px(metrics.d(19.)))
        .line_height(relative(1.35))
        .text_color(colors::text_secondary())
        .child(tr("This app uses the TMDB API but is not endorsed or certified by TMDB."))
}
