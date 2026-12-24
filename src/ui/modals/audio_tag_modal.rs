//! The dubbed, subtitled or dual audio tag of a title that is already in the library.

use gpui::{Context, Entity, IntoElement, Window, div, prelude::*, relative};

use super::px;
use super::subtitles_modal::editions;
use crate::backend::imports::{AudioTag, ImportClient};
use crate::backend::jellyfin::user_facing_error;
use crate::backend::subtitles::{Edition, Shelf};
use crate::i18n::{tr, trf};
use crate::ui::app_state::CrustyFinState;
use crate::ui::theme::{DisplayMetrics, colors, ft, radii};
use crate::ui::widgets::button::{On, button, chip};

/// Which files the new tag is for.
#[derive(Clone, PartialEq)]
enum Pick {
    /// Of one title, the file with this name.
    Edition(Option<String>),
    /// Of several episodes, the files with this tag.
    Tagged(Option<AudioTag>),
}

impl Pick {
    fn label(&self) -> String {
        match self {
            Self::Edition(name) => name.clone().unwrap_or_else(|| tr("Original").to_string()),
            Self::Tagged(tag) => tag.map_or(tr("No tag"), AudioTag::label).to_string(),
        }
    }

    fn all(shelves: &[Shelf]) -> Vec<Self> {
        if shelves.len() == 1 {
            return editions(shelves).into_iter().map(Self::Edition).collect();
        }
        let mut tags = Vec::new();
        for f in shelves.iter().flat_map(|s| &s.files) {
            if !tags.contains(&Self::Tagged(f.audio)) {
                tags.push(Self::Tagged(f.audio));
            }
        }
        tags
    }

    fn files<'a>(&self, shelves: &'a [Shelf]) -> Vec<&'a Edition> {
        // An episode that doesn't have it is left alone, even with a single file.
        shelves
            .iter()
            .filter_map(|s| match self {
                Self::Edition(name) => s.file(name),
                Self::Tagged(tag) => s.files.iter().find(|f| f.audio == *tag),
            })
            .collect()
    }
}

pub struct AudioTagModal {
    app_state: Entity<CrustyFinState>,
    client: Option<ImportClient>,
    item_id: String,
    title: String,
    origin: Option<String>,
    shelves: Option<Vec<Shelf>>,
    pick: Pick,
    /// The tag to leave on it, once the user picked one.
    choice: Option<Option<AudioTag>>,
    saving: bool,
    error: Option<String>,
}

impl AudioTagModal {
    pub fn new(app_state: Entity<CrustyFinState>, item_id: String, title: String, origin: Option<String>, cx: &mut Context<Self>) -> Self {
        let session = app_state.read(cx).admin_session(origin.as_deref());
        let client = session.map(|s| ImportClient::new(&s.server_url, &s.token));
        let mut this = Self {
            app_state,
            client,
            item_id,
            title,
            origin,
            shelves: None,
            pick: Pick::Edition(None),
            choice: None,
            saving: false,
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
                        this.pick = Pick::all(&s).into_iter().next().unwrap_or(Pick::Edition(None));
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
            // Another dialog may have opened while this one was saving.
            if matches!(s.active_modal, Some(crate::ui::app_state::ActiveModal::AudioTag { .. })) {
                s.active_modal = None;
            }
            cx.notify();
        });
    }

    /// The files the tag goes on: one, or one of each episode.
    fn files(&self) -> Vec<&Edition> {
        self.shelves.as_deref().map(|s| self.pick.files(s)).unwrap_or_default()
    }

    /// The tag they have now; `None` when they don't agree.
    fn current(&self) -> Option<Option<AudioTag>> {
        let files = self.files();
        let first = files.first()?.audio;
        files.iter().all(|f| f.audio == first).then_some(first)
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        let Some((client, tag)) = self.client.clone().zip(self.choice).filter(|_| !self.saving) else { return };
        let files: Vec<String> = self.files().iter().map(|f| f.path.clone()).collect();
        self.saving = true;
        self.error = None;
        cx.notify();
        let (item, origin) = (self.item_id.clone(), self.origin.clone());
        cx.spawn(async move |this, cx| {
            let asked = item.clone();
            let res = crate::tokio_rt::run_tokio(async move { client.set_audio(&asked, &files, tag).await }).await;
            let _ = this.update(cx, |this, cx| {
                this.saving = false;
                match res {
                    Ok(now) => {
                        let text = match now {
                            Some(_) => tr("Tag saved"),
                            None => tr("Tag saved. The title comes back when Jellyfin finishes looking at its folder."),
                        };
                        this.app_state.update(cx, |s, cx| {
                            s.show_toast(text, false, cx);
                            s.item_was_renamed(origin.as_deref(), &item, now, cx);
                        });
                        this.close(cx);
                    }
                    Err(e) => this.error = Some(user_facing_error(&e)),
                }
                cx.notify();
            });
        })
        .detach();
    }
}

impl Render for AudioTagModal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let vp = window.viewport_size();
        let (metrics, _) = DisplayMetrics::for_page(vp.width.into(), vp.height.into(), &self.app_state.read(cx).home_prefs);
        let picks = self.shelves.as_deref().map(Pick::all).filter(|p| p.len() > 1).unwrap_or_default();
        let which: Vec<_> = picks
            .into_iter()
            .enumerate()
            .map(|(i, pick)| {
                let this = cx.entity();
                chip(format!("tag-edition-{i}"), pick == self.pick, None, pick.label(), &metrics, move |cx| {
                    this.update(cx, |m, cx| {
                        m.pick = pick.clone();
                        m.choice = None;
                        cx.notify();
                    })
                })
            })
            .collect();
        let (count, current) = (self.files().len(), self.current());
        let lit = self.choice.or(current);
        let tags = AudioTag::ALL.into_iter().map(Some).chain([None]).map(|tag| {
            let this = cx.entity();
            let label = tag.map_or(tr("No tag"), AudioTag::label);
            chip(format!("tag-{tag:?}"), lit == Some(tag), None, label, &metrics, move |cx| {
                this.update(cx, |m, cx| {
                    m.choice = Some(tag);
                    m.error = None;
                    cx.notify();
                })
            })
        });
        let tags: Vec<_> = tags.collect();
        let label = |text: &'static str| div().mb(px(10.)).text_size(px(ft(15.))).font_weight(gpui::FontWeight::SEMIBOLD).child(text);
        let several = self.shelves.as_ref().is_some_and(|s| s.len() > 1);
        let ready = !self.saving && self.choice.is_some() && self.choice != current;
        let (save, close) = (cx.entity(), cx.entity());
        super::modal_backdrop("audio-tag-backdrop").items_center().p(px(24.)).child(
            div()
                .id("audio-tag-panel")
                .w(px(600.))
                .max_w_full()
                .p(px(28.))
                .rounded(radii::modal())
                .bg(colors::modal_media_info())
                .border_1()
                .border_color(colors::border_subtle())
                .shadow_2xl()
                .text_color(colors::text_primary())
                .child(div().text_size(px(ft(22.))).line_height(relative(1.2)).font_weight(gpui::FontWeight::BOLD).child(tr("Audio tag")))
                .child(
                    div()
                        .mt(px(6.))
                        .mb(px(20.))
                        .text_size(px(ft(15.)))
                        .line_height(relative(1.45))
                        .text_color(colors::text_secondary())
                        .child(if several { trf("{}, {} episodes", &[&self.title, &count]) } else { self.title.clone() }),
                )
                .when(!which.is_empty(), |d| {
                    d.child(label(tr("File"))).child(div().mb(px(18.)).flex().flex_wrap().gap(px(8.)).children(which))
                })
                .when(self.shelves.is_some(), |d| {
                    d.child(label(tr("Audio"))).child(div().flex().flex_wrap().gap(px(8.)).children(tags)).child(
                        div()
                            .mt(px(14.))
                            .text_size(px(ft(14.)))
                            .line_height(relative(1.45))
                            .text_color(colors::text_secondary())
                            .child(if self.saving {
                                tr("Renaming the files and waiting for Jellyfin. This takes a few seconds.")
                            } else {
                                tr("Its smaller copies and subtitles go along, and where you stopped is kept.")
                            }),
                    )
                })
                .when_some(self.error.clone(), |d, e| {
                    d.child(div().mt(px(12.)).text_size(px(ft(15.))).line_height(relative(1.45)).text_color(colors::red_light()).child(e))
                })
                .child(
                    div()
                        .mt(px(22.))
                        .flex()
                        .gap(px(12.))
                        .when(self.shelves.is_some(), |d| {
                            d.child(div().when(!ready, |d| d.opacity(0.5)).child(button("audio-tag-save", None, tr("Save"), On::Page, true, &metrics, move |_, _, cx| {
                                save.update(cx, |m, cx| {
                                    if ready {
                                        m.submit(cx)
                                    }
                                })
                            })))
                        })
                        .child(button("audio-tag-close", None, tr("Close"), On::Page, false, &metrics, move |_, _, cx| {
                            close.update(cx, |m, cx| m.close(cx))
                        })),
                ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_series_only_changes_the_episodes_that_have_the_tag() {
        let shelf = |n: u16, tags: &[&str]| {
            let files: Vec<_> = tags.iter().map(|t| serde_json::json!({"path": format!("{n}-{t}"), "edition": null, "audio": t, "subtitles": []})).collect();
            serde_json::json!({"label": "x", "season": 1, "episode": n, "files": files})
        };
        let shelves: Vec<Shelf> = serde_json::from_value(vec![shelf(1, &["dubbed", "subtitled"]), shelf(2, &["subtitled"])].into()).unwrap();
        assert_eq!(Pick::all(&shelves).len(), 2);
        let paths = |tag| Pick::Tagged(Some(tag)).files(&shelves).iter().map(|f| f.path.clone()).collect::<Vec<_>>();
        assert_eq!(paths(AudioTag::Dubbed), ["1-dubbed"]);
        assert_eq!(paths(AudioTag::Subtitled), ["1-subtitled", "2-subtitled"]);
    }
}
