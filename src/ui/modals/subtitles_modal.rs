//! Subtitle files of a film, episode, season or series that is already in the library.

use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use gpui::{Context, Entity, ExternalPaths, IntoElement, PathPromptOptions, Window, div, prelude::*, relative};

use super::px;
use crate::backend::imports::ImportClient;
use crate::backend::jellyfin::user_facing_error;
use crate::backend::subtitles::{Edition, Offer, Shelf, SubtitleFile, subtitles_in};
use crate::i18n::{tr, trf};
use crate::ui::app_state::CrustyFinState;
use crate::ui::icons::IconName;
use crate::ui::theme::{DisplayMetrics, colors, ft, radii};
use crate::ui::widgets::button::{On, button, chip};
use crate::ui::widgets::subtitle_picks::{describe, subtitle_picks};

pub struct SubtitlesModal {
    app_state: Entity<CrustyFinState>,
    client: Option<ImportClient>,
    item_id: String,
    title: String,
    shelves: Option<Vec<Shelf>>,
    /// Which of a title's files they are for, when there are several.
    edition: Option<String>,
    picked: Vec<SubtitleFile>,
    /// What the sites have for the file at this path, once asked.
    offers: Option<(String, Vec<Offer>)>,
    searching: bool,
    busy: bool,
    error: Option<String>,
}

impl SubtitlesModal {
    pub fn new(
        app_state: Entity<CrustyFinState>,
        item_id: String,
        title: String,
        origin: Option<String>,
        cx: &mut Context<Self>,
    ) -> Self {
        let session = app_state.read(cx).admin_session(origin.as_deref());
        let client = session.map(|s| ImportClient::new(&s.server_url, &s.token));
        let mut this = Self {
            app_state,
            client,
            item_id,
            title,
            shelves: None,
            edition: None,
            picked: Vec::new(),
            offers: None,
            searching: false,
            busy: false,
            error: None,
        };
        this.load(cx);
        this
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone() else {
            self.error = Some(tr("Only the server's administrators can do this").to_string());
            return;
        };
        let item = self.item_id.clone();
        cx.spawn(async move |this, cx| {
            let res = crate::tokio_rt::run_tokio(async move { client.subtitles(&item).await }).await;
            let _ = this.update(cx, |this, cx| {
                match res {
                    Ok(s) if s.is_empty() => {
                        this.error = Some(tr("The server didn't find the original file in its library").to_string());
                    }
                    Ok(s) => {
                        let names = editions(&s);
                        if !names.contains(&this.edition) {
                            this.edition = names.into_iter().next().flatten();
                        }
                        this.shelves = Some(s);
                    }
                    Err(e) => this.error = Some(user_facing_error(&e)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        self.app_state.update(cx, |s, cx| {
            s.active_modal = None;
            cx.notify();
        });
    }

    fn take(&mut self, paths: &[PathBuf], cx: &mut Context<Self>) {
        let found = subtitles_in(paths);
        self.error = found.is_empty().then(|| tr("There is no subtitle in what you chose").to_string());
        for s in found {
            if !self.picked.iter().any(|p| p.path == s.path) {
                self.picked.push(s);
            }
        }
        cx.notify();
    }

    fn choose(&mut self, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: true, prompt: None });
        cx.spawn(async move |this, cx| {
            let Ok(chosen) = chosen.await else { return };
            let _ = this.update(cx, |this, cx| match chosen {
                Ok(Some(paths)) => this.take(&paths, cx),
                Ok(None) => {}
                Err(e) => {
                    log::warn!("the file picker didn't open: {e:#}");
                    this.error = Some(tr("The file picker didn't open. Drag the file here instead.").to_string());
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// The video `s` goes with: the only title, or the episode its name says.
    fn target(&self, s: &SubtitleFile) -> Option<(&Shelf, &Edition)> {
        let shelves = self.shelves.as_deref()?;
        let shelf = match shelves {
            [only] => only,
            all => all.iter().find(|x| x.season.zip(x.episode).is_some_and(|e| Some(e) == s.episode))?,
        };
        Some((shelf, shelf.file(&self.edition)?))
    }

    /// Whether another chosen before it would be written over by `s`.
    fn is_repeated(&self, s: &SubtitleFile) -> bool {
        let to = |s: &SubtitleFile| self.target(s).map(|(_, f)| f.path.clone());
        let before = self.picked.iter().take_while(|p| p.path != s.path);
        before.filter(|p| p.same_kind(s)).any(|p| to(p).is_some() && to(p) == to(s))
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone().filter(|_| !self.busy) else { return };
        let goes = |s: &SubtitleFile| Some((s.clone(), self.target(s)?.1.path.clone()));
        let work: Vec<_> = self.picked.iter().filter(|s| !self.is_repeated(s)).filter_map(goes).collect();
        if work.is_empty() {
            return;
        }
        self.busy = true;
        self.error = None;
        cx.notify();
        let item = self.item_id.clone();
        cx.spawn(async move |this, cx| {
            let (mut sent, mut failure) = (Vec::new(), None);
            for (s, file) in work {
                let (client, item, path) = (client.clone(), item.clone(), s.path.clone());
                match crate::tokio_rt::run_tokio(async move { client.add_subtitle(&item, &file, &s).await }).await {
                    Ok(()) => sent.push(path),
                    Err(e) => failure = Some(user_facing_error(&e)),
                }
            }
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                this.picked.retain(|p| !sent.contains(&p.path));
                if !sent.is_empty() {
                    this.changed(cx);
                }
                // What is left says why it stayed.
                if failure.is_none() && this.picked.is_empty() {
                    let text = tr("Subtitle added. It shows up in the player in a few seconds.");
                    this.app_state.update(cx, |s, cx| s.show_toast(text, false, cx));
                    this.close(cx);
                } else {
                    this.error = failure;
                    this.load(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn remove(&mut self, file: String, name: String, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone().filter(|_| !self.busy) else { return };
        self.busy = true;
        self.error = None;
        cx.notify();
        let item = self.item_id.clone();
        cx.spawn(async move |this, cx| {
            let res = crate::tokio_rt::run_tokio(async move { client.remove_subtitle(&item, &file, &name).await }).await;
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                match res {
                    Ok(()) => this.changed(cx),
                    Err(e) => this.error = Some(user_facing_error(&e)),
                }
                this.load(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// The one video a search is for; a whole season has to be searched episode by episode.
    fn searched(&self) -> Option<&Edition> {
        let [shelf] = self.shelves.as_deref()? else {
            return None;
        };
        shelf.file(&self.edition)
    }

    fn search(&mut self, cx: &mut Context<Self>) {
        let Some(client) = self
            .client
            .clone()
            .filter(|_| !self.busy && !self.searching)
        else {
            return;
        };
        let Some(file) = self.searched().map(|f| f.path.clone()) else {
            return;
        };
        self.searching = true;
        self.offers = None;
        self.error = None;
        cx.notify();
        let item = self.item_id.clone();
        cx.spawn(async move |this, cx| {
            let asked = file.clone();
            let res =
                crate::tokio_rt::run_tokio(
                    async move { client.find_subtitles(&item, &asked).await },
                )
                .await;
            let _ = this.update(cx, |this, cx| {
                this.searching = false;
                match res {
                    Ok(found) => this.offers = Some((file, found)),
                    Err(e) => this.error = Some(user_facing_error(&e)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn accept(&mut self, file: String, id: String, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone().filter(|_| !self.busy) else {
            return;
        };
        self.busy = true;
        self.error = None;
        cx.notify();
        let item = self.item_id.clone();
        cx.spawn(async move |this, cx| {
            let res =
                crate::tokio_rt::run_tokio(
                    async move { client.take_subtitle(&item, &file, &id).await },
                )
                .await;
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                match res {
                    Ok(()) => {
                        this.changed(cx);
                        let text =
                            tr("Subtitle added. It shows up in the player in a few seconds.");
                        this.app_state
                            .update(cx, |s, cx| s.show_toast(text, false, cx));
                        this.close(cx);
                    }
                    Err(e) => this.error = Some(user_facing_error(&e)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// What the sites have, each with a button to use it.
    fn render_offers(
        &self,
        metrics: &DisplayMetrics,
        cx: &mut Context<Self>,
    ) -> Option<gpui::AnyElement> {
        let quiet = |text: &'static str| {
            div()
                .mb(px(12.))
                .text_size(px(ft(15.)))
                .text_color(colors::text_secondary())
                .child(text)
                .into_any_element()
        };
        if self.searching {
            return Some(quiet(tr("Looking for subtitles in Portuguese…")));
        }
        let (file, offers) = self.offers.as_ref()?;
        // Another file of the title was chosen since.
        if self.searched().is_none_or(|f| f.path != *file) {
            return None;
        }
        if offers.is_empty() {
            return Some(quiet(tr("No subtitle in Portuguese found for this video.")));
        }
        let rows = offers.iter().map(|o| {
            let mut about = vec![o.source.clone()];
            about.extend(o.exact.then(|| tr("made for this file").to_string()));
            about.extend(o.sdh.then(|| tr("for the deaf").to_string()));
            about.extend(o.downloads.map(|n| trf("{} downloads", &[&n])));
            let (this, file, id) = (cx.entity(), file.clone(), o.id.clone());
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(12.))
                .py(px(6.))
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .child(
                            div()
                                .text_size(px(ft(15.)))
                                .truncate()
                                .child(o.release.clone()),
                        )
                        .child(
                            div()
                                .text_size(px(ft(13.)))
                                .text_color(colors::text_secondary())
                                .child(about.join(", ")),
                        ),
                )
                .child(chip(
                    format!("subtitle-use-{}", o.id),
                    false,
                    None,
                    tr("Use"),
                    metrics,
                    move |cx| this.update(cx, |m, cx| m.accept(file.clone(), id.clone(), cx)),
                ))
        });
        let list = div()
            .id("subtitle-offers")
            .max_h(px(280.))
            .overflow_y_scroll()
            .pr(px(8.))
            .mb(px(12.))
            .children(rows);
        Some(list.into_any_element())
    }

    /// Reads the title again once Jellyfin has looked at its folder.
    fn changed(&self, cx: &mut Context<Self>) {
        let state = self.app_state.downgrade();
        cx.spawn(async move |_, cx| {
            cx.background_executor().timer(Duration::from_secs(8)).await;
            let _ = state.update(cx, |s, cx| s.reload_active_item_after_edit(cx));
        })
        .detach();
    }

    /// The files already there, of a single title.
    fn render_kept(&self, metrics: &DisplayMetrics, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let [shelf] = self.shelves.as_deref()? else { return None };
        let file = shelf.file(&self.edition)?;
        let rows = file.subtitles.iter().map(|k| {
            let (this, path, name) = (cx.entity(), file.path.clone(), k.name.clone());
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(12.))
                .py(px(4.))
                .text_size(px(ft(15.)))
                .child(describe(k.language.as_deref(), k.forced, k.sdh))
                .child(chip(format!("subtitle-remove-{name}"), false, Some(IconName::X), tr("Remove"), metrics, move |cx| {
                    this.update(cx, |m, cx| m.remove(path.clone(), name.clone(), cx))
                }))
        });
        let rows: Vec<_> = rows.collect();
        let none = rows.is_empty();
        Some(
            div()
                .mb(px(18.))
                .child(div().text_size(px(ft(15.))).font_weight(gpui::FontWeight::SEMIBOLD).child(tr("Files already there")))
                .children(rows)
                .when(none, |d| {
                    d.child(
                        div()
                            .text_size(px(ft(15.)))
                            .text_color(colors::text_secondary())
                            .child(tr("None. The ones inside the video aren't listed here.")),
                    )
                }),
        )
    }
}

/// The names that tell files apart anywhere among `shelves`; nothing when no title has several.
pub(super) fn editions(shelves: &[Shelf]) -> Vec<Option<String>> {
    let mut all = Vec::new();
    for f in shelves.iter().filter(|s| s.files.len() > 1).flat_map(|s| &s.files) {
        if !all.contains(&f.edition) {
            all.push(f.edition.clone());
        }
    }
    all
}

impl Render for SubtitlesModal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let vp = window.viewport_size();
        let (metrics, _) =
            DisplayMetrics::for_page(vp.width.into(), vp.height.into(), &self.app_state.read(cx).home_prefs);
        let names = self.shelves.as_deref().map(editions).unwrap_or_default();
        let choices: Vec<_> = names
            .into_iter()
            .enumerate()
            .map(|(i, name)| {
                let this = cx.entity();
                let label = name.clone().unwrap_or_else(|| tr("Original").to_string());
                chip(format!("subtitle-edition-{i}"), name == self.edition, None, label, &metrics, move |cx| {
                    this.update(cx, |m, cx| {
                        m.edition = name.clone();
                        cx.notify();
                    })
                })
            })
            .collect();
        let several = self.shelves.as_ref().is_some_and(|s| s.len() > 1);
        let kept = self.render_kept(&metrics, cx);
        let offers = self.render_offers(&metrics, cx);
        let can_search = self.searched().is_some() && !self.searching && !self.busy;
        let search = cx.entity();
        let on_pick = {
            let this = cx.entity();
            Rc::new(move |pick: crate::ui::widgets::subtitle_picks::Pick, cx: &mut gpui::App| {
                this.update(cx, |m, cx| {
                    pick.apply(&mut m.picked);
                    cx.notify();
                })
            })
        };
        let note = |s: &SubtitleFile| match self.target(s) {
            None => Some((tr("no episode here matches").to_string(), true)),
            Some(_) if self.is_repeated(s) => Some((tr("same language as another one above").to_string(), true)),
            Some((shelf, file)) => {
                let replaces = file.subtitles.iter().any(|k| k.is_like(s));
                match (several, replaces) {
                    (true, true) => Some((trf("{}, replaces the current one", &[&shelf.label]), false)),
                    (true, false) => Some((shelf.label.clone(), false)),
                    (false, true) => Some((tr("replaces the current one").to_string(), false)),
                    (false, false) => None,
                }
            }
        };
        let ready = !self.busy && self.picked.iter().any(|s| self.target(s).is_some());
        let picks = (!self.picked.is_empty()).then(|| subtitle_picks(&self.picked, note, &metrics, on_pick));
        let (choose, add, close) = (cx.entity(), cx.entity(), cx.entity());
        let drop_anywhere = cx.listener(|this, paths: &ExternalPaths, _, cx| this.take(paths.paths(), cx));
        super::modal_backdrop("subtitles-backdrop").on_drop(drop_anywhere).items_center().p(px(24.)).child(
            div()
                .id("subtitles-panel")
                .w(px(740.))
                .max_w_full()
                .p(px(28.))
                .rounded(radii::modal())
                .bg(colors::modal_media_info())
                .border_1()
                .border_color(colors::border_subtle())
                .shadow_2xl()
                .text_color(colors::text_primary())
                .drag_over::<ExternalPaths>(|s, _, _, _| s.border_color(colors::accent()))
                .child(
                    div()
                        .text_size(px(ft(22.)))
                        .line_height(relative(1.2))
                        .font_weight(gpui::FontWeight::BOLD)
                        .child(tr("Subtitle files")),
                )
                .child(
                    div()
                        .mt(px(6.))
                        .mb(px(20.))
                        .text_size(px(ft(15.)))
                        .line_height(relative(1.45))
                        .text_color(colors::text_secondary())
                        .child(if several {
                            trf("{}. Each file goes to the episode in its name, as S01E02.", &[&self.title])
                        } else {
                            self.title.clone()
                        }),
                )
                .when(!choices.is_empty(), |d| {
                    d.child(div().mb(px(18.)).flex().flex_wrap().gap(px(8.)).children(choices))
                })
                .children(kept)
                .children(offers)
                .children(picks)
                .when_some(self.error.clone(), |d, e| {
                    d.child(
                        div()
                            .mt(px(12.))
                            .text_size(px(ft(15.)))
                            .line_height(relative(1.45))
                            .text_color(colors::red_light())
                            .child(e),
                    )
                })
                .child(
                    div()
                        .mt(px(22.))
                        .flex()
                        .flex_wrap()
                        .gap(px(12.))
                        .when(ready, |d| {
                            d.child(button("subtitles-add", None, tr("Add"), On::Page, true, &metrics, move |_, _, cx| {
                                add.update(cx, |m, cx| m.submit(cx))
                            }))
                        })
                        .when(can_search, |d| {
                            d.child(button(
                                "subtitles-search",
                                Some(IconName::Search),
                                tr("Search online"),
                                On::Page,
                                false,
                                &metrics,
                                move |_, _, cx| search.update(cx, |m, cx| m.search(cx)),
                            ))
                        })
                        .when(self.shelves.is_some(), |d| {
                            d.child(button(
                                "subtitles-choose",
                                Some(IconName::Subtitles),
                                tr("Choose files"),
                                On::Page,
                                false,
                                &metrics,
                                move |_, _, cx| choose.update(cx, |m, cx| m.choose(cx)),
                            ))
                        })
                        .child(button("subtitles-close", None, tr("Close"), On::Page, false, &metrics, move |_, _, cx| {
                            close.update(cx, |m, cx| m.close(cx))
                        })),
                ),
        )
    }
}
