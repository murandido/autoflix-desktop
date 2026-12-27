//! Finds a torrent for the title in the form, and picks which of its videos to import.

use std::collections::HashSet;
use std::path::PathBuf;
use std::time::Duration;

use gpui::{Context, CursorStyle, IntoElement, SharedString, div, prelude::*, px, relative};

use super::{ImportPage, Picked};
use crate::backend::imports::{AudioTag, guess_from_name};
use crate::backend::jellyfin::user_facing_error;
use crate::backend::local_audio::{Reason, suggest};
use crate::backend::titles::{Numbering, TitleKind};
use crate::backend::torrents::{Findings, From, Opened, Release, RemoteVideo, Support, is_torrent_link, may_have, names, queries};
use crate::i18n::{tr, trf};
use crate::ui::icons::{IconName, icon};
use crate::ui::key_nav::KeyNav;
use crate::ui::theme::{DisplayMetrics, colors, format_bytes, hover_pill_layer, lerp_hsla, radii};
use crate::ui::transitions;
use crate::ui::widgets::button::{On, button, chip};

/// How many releases to list before asking.
const LISTED: usize = 8;

#[derive(Default)]
pub(super) struct Torrents {
    /// What the server can do; nothing until it says.
    pub(super) here: Option<Support>,
    asked: bool,
    hunt: Option<Hunt>,
    /// Counts what was opened or given up, so a late answer is known for what it is.
    turn: u32,
    pub(super) open: Option<Open>,
}

struct Hunt {
    /// The episode it was for.
    at: Option<(u16, Option<u16>)>,
    state: Hunting,
    all: bool,
    /// The release that didn't open, and why.
    failed: Option<(String, String)>,
}

enum Hunting {
    Looking,
    Found(Findings),
    Failed(String),
}

/// The torrent in the form, in place of the link.
pub(super) struct Open {
    /// The server's name for it; nothing while it is being fetched.
    pub(super) id: Option<String>,
    name: String,
    /// What it was opened from, when that was the link field.
    link: Option<String>,
    /// The audio its site told of.
    told: Option<AudioTag>,
    /// The episode searched for, to pick only it from a whole season.
    wanted: Option<u16>,
    videos: Option<Vec<RemoteVideo>>,
    pub(super) on: HashSet<usize>,
}

impl Open {
    /// The one video that goes, when it is only one.
    pub(super) fn only(&self) -> Option<&RemoteVideo> {
        let mut chosen = self.videos.iter().flatten().filter(|v| self.on.contains(&v.file));
        chosen.next().filter(|_| self.on.len() == 1)
    }

    pub(super) fn is_ready(&self) -> bool {
        self.videos.is_some()
    }
}

fn size(n: u64) -> String {
    format_bytes(Some(n.min(i64::MAX as u64) as i64))
}

/// "sample.mkv" and the like come along with some films.
fn is_sample(v: &RemoteVideo) -> bool {
    v.file_name().to_ascii_lowercase().split(|c: char| !c.is_ascii_alphanumeric()).any(|w| w == "sample")
}

/// Which videos to begin with: the film is the largest one, and of a series, what was asked for or
/// else every episode.
fn first_choice(videos: &[RemoteVideo], episodes: bool, wanted: Option<u16>) -> HashSet<usize> {
    let real = || videos.iter().filter(|v| !is_sample(v));
    let number = |v: &RemoteVideo| guess_from_name(v.file_name()).and_then(|g| g.episode);
    if episodes {
        let asked: HashSet<usize> = real().filter(|v| wanted.is_some() && number(v).map(|n| n.episode) == wanted).map(|v| v.file).collect();
        if asked.len() == 1 {
            return asked;
        }
        let numbered: HashSet<usize> = real().filter(|v| number(v).is_some()).map(|v| v.file).collect();
        if !numbered.is_empty() {
            return numbered;
        }
    }
    real().max_by_key(|v| v.size).or(videos.first()).map(|v| v.file).into_iter().collect()
}

impl ImportPage {
    /// Asks the server, once, what it can do with torrents.
    pub(super) fn ask_about_torrents(&mut self, cx: &mut Context<Self>) {
        if self.torrents.asked {
            return;
        }
        let Some(client) = self.client(cx) else { return };
        self.torrents.asked = true;
        cx.spawn(async move |this, cx| {
            let res = crate::tokio_rt::run_tokio(async move { client.torrent_support().await }).await;
            let _ = this.update(cx, |this, cx| {
                match res {
                    Ok(s) => this.torrents.here = Some(s),
                    // The next look at the list asks again.
                    Err(_) => this.torrents.asked = false,
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn can_search(&self) -> bool {
        self.torrents.here.is_some_and(|s| s.search)
    }

    fn look_for_torrents(&mut self, cx: &mut Context<Self>) {
        let Some(client) = self.client(cx) else { return };
        let typed = self.title.read(cx).text().trim().to_string();
        if typed.is_empty() {
            self.form_error = Some(tr("Enter the title").to_string());
            return cx.notify();
        }
        self.form_error = None;
        let chosen = self.finder.chosen.as_ref();
        let details = chosen.and_then(|c| c.details.as_ref()).filter(|d| (d.title.kind == TitleKind::Series) == self.is_episode);
        let year = self.year.read(cx).text().trim().parse().ok();
        let number = self.typed_number(cx);
        let season = self.season.read(cx).text().trim().parse::<u16>().ok().filter(|_| self.asks_season());
        let at = match number.and_then(|n| self.placed(n)) {
            _ if !self.is_episode => None,
            Some((s, e)) => Some((s, Some(e))),
            None => season.map(|s| (s, None)),
        };
        // An anime goes by the season it was released as, which TMDB may have joined to another.
        let aired = details.filter(|d| d.anime && self.is_episode).and_then(|d| {
            let part = match self.finder.count.part {
                Some(id) if self.finder.count.how == Numbering::Aired => d.parts.iter().find(|p| p.anilist == id),
                _ => {
                    let (s, e) = at?;
                    d.parts.iter().filter(|p| p.season == s && p.first <= e.unwrap_or(1)).max_by_key(|p| p.first)
                }
            }?;
            let episode = at.and_then(|(_, e)| e).and_then(|e| e.checked_sub(part.first)).map(|n| n + 1);
            Some((part.name.as_deref()?, episode))
        });
        let queries = queries(&names(&typed, details), year, self.is_episode, at, aired);
        // Its files may count in another way, so only the name can tell.
        let at = at.filter(|_| !details.is_some_and(|d| d.anime));
        self.torrents.turn += 1;
        let turn = self.torrents.turn;
        self.torrents.hunt = Some(Hunt { at, state: Hunting::Looking, all: false, failed: None });
        cx.notify();
        let series = self.is_episode;
        cx.spawn(async move |this, cx| {
            let res = crate::tokio_rt::run_tokio(async move { client.find_releases(&queries, series).await }).await;
            let _ = this.update(cx, |this, cx| {
                let Some(hunt) = this.torrents.hunt.as_mut().filter(|_| this.torrents.turn == turn) else { return };
                hunt.state = match res {
                    Ok(mut f) => {
                        if let Some(at) = hunt.at {
                            f.found.retain(|r| may_have(&r.title, at));
                        }
                        Hunting::Found(f)
                    }
                    Err(e) => Hunting::Failed(user_facing_error(&e)),
                };
                cx.notify();
            });
        })
        .detach();
    }

    /// Puts the results away; what is already open stays.
    pub(super) fn forget_hunt(&mut self) {
        if self.torrents.hunt.take().is_some() && self.torrents.open.is_none() {
            self.torrents.turn += 1;
        }
    }

    /// Opens the link in the form, when it is of a torrent, once it stops changing: the field gives
    /// way to the torrent, and what was still being typed would go to the app's shortcuts.
    pub(super) fn open_link_soon(&mut self, text: &str, cx: &mut Context<Self>) -> bool {
        if !is_torrent_link(text) {
            return false;
        }
        let text = text.to_string();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(500)).await;
            let _ = this.update(cx, |this, cx| {
                if this.torrents.open.is_none() && this.link.read(cx).text() == text {
                    this.open_link(&text, cx);
                }
            });
        })
        .detach();
        true
    }

    /// Opens the link in the form when it is of a torrent. Whether it was one.
    pub(super) fn open_link(&mut self, text: &str, cx: &mut Context<Self>) -> bool {
        let text = text.trim();
        if !is_torrent_link(text) {
            return false;
        }
        self.form_error = None;
        if self.torrents.here == Some(Support::default()) {
            self.form_error = Some(tr("This server doesn't download torrents").to_string());
        } else {
            self.open_torrent(From::Link(text.to_string()), String::new(), cx);
        }
        cx.notify();
        true
    }

    pub(super) fn open_torrent(&mut self, from: From, name: String, cx: &mut Context<Self>) {
        let Some(client) = self.client(cx) else {
            self.form_error = Some(tr("Only the server's administrators can import").to_string());
            return;
        };
        self.close_torrent(cx);
        self.form_error = None;
        self.picked.clear();
        let release = match &from {
            From::Release(id) => Some(id.clone()),
            _ => None,
        };
        let told = match self.torrents.hunt.as_ref().map(|h| &h.state) {
            Some(Hunting::Found(f)) => f.found.iter().find(|r| Some(&r.id) == release.as_ref()).and_then(Release::audio),
            _ => None,
        };
        if let Some(h) = self.torrents.hunt.as_mut() {
            h.failed = None;
        }
        self.torrents.turn += 1;
        let turn = self.torrents.turn;
        let link = match &from {
            From::Link(l) => Some(l.clone()),
            _ => None,
        };
        // By the number in the files, which is what the form asks for.
        let wanted = self.typed_number(cx).filter(|_| self.is_episode).map(|n| n.episode);
        self.torrents.open = Some(Open { id: None, name, link, told, wanted, videos: None, on: HashSet::new() });
        cx.notify();
        cx.spawn(async move |this, cx| {
            let current = |this: &Self| this.torrents.turn == turn && this.torrents.open.is_some();
            let (asked, source) = (client.clone(), from.clone());
            let id = crate::tokio_rt::run_tokio(async move { asked.open_torrent(&source).await }).await;
            let id = match id {
                Ok(id) => id,
                Err(e) => {
                    let _ = this.update(cx, |this, cx| if current(this) { this.torrent_failed(release, &e, cx) });
                    return;
                }
            };
            loop {
                let (asked, at) = (client.clone(), id.clone());
                let res = crate::tokio_rt::run_tokio(async move { asked.opened_torrent(&at).await }).await;
                let wait = this.update(cx, |this, cx| {
                    if !current(this) {
                        return false;
                    }
                    match res {
                        Ok(o) => this.show_torrent(&id, o, cx),
                        Err(e) => {
                            this.torrent_failed(release.clone(), &e, cx);
                            false
                        }
                    }
                });
                match wait {
                    Ok(true) => cx.background_executor().timer(Duration::from_secs(1)).await,
                    Ok(false) => break,
                    Err(_) => break,
                }
            }
            // Given up while the server was still opening it.
            let gone = this.update(cx, |this, _| this.torrents.open.as_ref().is_none_or(|o| o.id.as_ref() != Some(&id))).unwrap_or(true);
            if gone {
                let _ = crate::tokio_rt::run_tokio(async move { client.close_torrent(&id).await }).await;
            }
        })
        .detach();
    }

    fn torrent_failed(&mut self, release: Option<String>, e: &anyhow::Error, cx: &mut Context<Self>) {
        self.torrents.open = None;
        let why = user_facing_error(e);
        match (release, self.torrents.hunt.as_mut()) {
            // The end of the form may be out of sight from the list.
            (Some(id), Some(hunt)) => hunt.failed = Some((id, why)),
            _ => self.form_error = Some(why),
        }
        cx.notify();
    }

    /// Whether what is inside is still unknown.
    fn show_torrent(&mut self, id: &str, o: Opened, cx: &mut Context<Self>) -> bool {
        let Some(open) = self.torrents.open.as_mut() else { return false };
        open.id = Some(id.to_string());
        if open.name.is_empty() || o.ready {
            open.name = o.name.clone();
        }
        cx.notify();
        if !o.ready {
            return true;
        }
        if o.videos.is_empty() {
            self.close_torrent(cx);
            self.form_error = Some(tr("There is no video in this download").to_string());
            return false;
        }
        // The title of the form stays when it was searched for; a torrent brought by hand names itself.
        if self.beside.is_none() && !self.has_chosen_title() {
            let largest = o.videos.iter().max_by_key(|v| v.size).map(|v| v.file_name()).unwrap_or_default();
            let guess = o.videos.iter().filter(|v| !is_sample(v)).filter_map(|v| guess_from_name(v.file_name())).find(|g| g.episode.is_some());
            let guess = guess.or_else(|| guess_from_name(&format!("{}.mkv", o.name))).or_else(|| guess_from_name(largest));
            self.fill_from_guess(guess, cx);
        }
        let episodes = self.is_episode;
        let Some(open) = self.torrents.open.as_mut() else { return false };
        open.on = first_choice(&o.videos, episodes, open.wanted);
        // What has many files says more in its own name than in theirs.
        let name = format!("{} {}", o.name, o.videos.first().map(|v| v.file_name()).unwrap_or_default());
        open.videos = Some(o.videos);
        let told = open.told.map(|tag| (tag, Reason::Name));
        if !(self.audio_chosen && episodes) {
            self.audio_chosen = false;
            self.set_suggestion(suggest(&name, None, false, "").or(told));
        }
        self.pick_from_torrent(cx);
        self.skip_what_is_here(cx);
        false
    }

    /// Of a whole season, leaves off what the library already has.
    fn skip_what_is_here(&mut self, cx: &mut Context<Self>) {
        let Some(details) = self.series_details().filter(|_| self.picked.len() > 1) else { return };
        let here = |p: &&Picked| self.placed(p.number).is_some_and(|(s, e)| details.seasons.iter().any(|x| x.number == s && x.have.contains(&e)));
        let here: HashSet<usize> = self.picked.iter().filter(here).filter_map(|p| p.remote).collect();
        if here.is_empty() || here.len() == self.picked.len() {
            return;
        }
        if let Some(open) = self.torrents.open.as_mut() {
            open.on.retain(|f| !here.contains(f));
        }
        self.pick_from_torrent(cx);
    }

    /// Gets the form ready for the videos that are on: the numbers of one, or the list of many.
    fn pick_from_torrent(&mut self, cx: &mut Context<Self>) {
        self.form_error = None;
        self.picked.clear();
        cx.notify();
        let Some(open) = &self.torrents.open else { return };
        if !self.is_episode {
            return;
        }
        if let Some(one) = open.only() {
            let guess = guess_from_name(one.file_name());
            self.named_special = guess.as_ref().is_some_and(|g| g.special);
            self.named = guess.and_then(|g| g.episode);
            return self.settle_numbering(cx);
        }
        let videos = open.videos.iter().flatten().filter(|v| open.on.contains(&v.file));
        self.picked = videos
            .filter_map(|v| {
                let number = guess_from_name(v.file_name())?.episode?;
                Some(Picked { path: PathBuf::from(&v.name), number, remote: Some(v.file) })
            })
            .collect();
        self.picked.sort_by_key(|p| (p.number.special, p.number.season, p.number.episode));
        if let Some(first) = self.picked.first() {
            (self.named, self.named_special) = (Some(first.number), first.number.special);
            self.settle_numbering(cx);
        }
    }

    fn toggle_video(&mut self, file: usize, cx: &mut Context<Self>) {
        let film = !self.is_episode;
        let Some(open) = self.torrents.open.as_mut() else { return };
        if film {
            open.on = HashSet::from([file]);
        } else if !open.on.remove(&file) {
            open.on.insert(file);
        }
        self.pick_from_torrent(cx);
    }

    /// The form was switched between film and episode.
    pub(super) fn torrent_changed_kind(&mut self, cx: &mut Context<Self>) {
        self.forget_hunt();
        let episodes = self.is_episode;
        if let Some(open) = self.torrents.open.as_mut()
            && let Some(videos) = &open.videos
        {
            open.on = first_choice(videos, episodes, open.wanted);
            self.pick_from_torrent(cx);
        }
    }

    /// What to say of the videos chosen, when they can't go.
    pub(super) fn torrent_refusal(&self) -> Option<&'static str> {
        let open = self.torrents.open.as_ref()?;
        if !open.is_ready() || open.id.is_none() {
            return Some(tr("Still listing the videos. Try again in a moment."));
        }
        if open.on.is_empty() {
            return Some(tr("Choose at least one video"));
        }
        if self.is_episode && open.on.len() > 1 && self.picked.len() < open.on.len() {
            return Some(tr("One of the videos has no episode number in its name. Import it alone."));
        }
        None
    }

    /// The videos that went leave the form; the ones that failed stay in it.
    pub(super) fn torrent_taken(&mut self, files: &[usize], cx: &mut Context<Self>) {
        let Some(open) = self.torrents.open.as_mut() else { return };
        open.on.retain(|f| !files.contains(f));
        if open.on.is_empty() {
            // The server lets go of it by itself, once everything has arrived.
            self.torrents = Torrents { here: self.torrents.here, asked: true, turn: self.torrents.turn + 1, ..Torrents::default() };
            self.picked.clear();
        } else {
            self.pick_from_torrent(cx);
        }
        cx.notify();
    }

    pub(super) fn close_torrent(&mut self, cx: &mut Context<Self>) {
        let Some(open) = self.torrents.open.take() else { return };
        self.torrents.turn += 1;
        self.picked.clear();
        self.form_error = None;
        cx.notify();
        if let Some(link) = open.link
            && self.link.read(cx).text().trim() == link
        {
            self.link.update(cx, |i, cx| i.clear(cx));
        }
        if let (Some(id), Some(client)) = (open.id, self.client(cx)) {
            cx.spawn(async move |_, _| {
                if let Err(e) = crate::tokio_rt::run_tokio(async move { client.close_torrent(&id).await }).await {
                    log::warn!("a torrent stays open on the server: {e:#}");
                }
            })
            .detach();
        }
    }

    /// The button that looks for torrents, and what it found.
    pub(super) fn render_hunt(&self, metrics: &DisplayMetrics, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        if !self.can_search() || self.torrents.open.is_some() || !self.picked.is_empty() || !self.link.read(cx).text().trim().is_empty() {
            return None;
        }
        let this = cx.entity();
        let looking = matches!(self.torrents.hunt, Some(Hunt { state: Hunting::Looking, .. }));
        let search = button("import-hunt", Some(IconName::Search), tr("Find download options"), On::Page, false, metrics, move |_, _, cx| {
            this.update(cx, |this, cx| {
                if !matches!(this.torrents.hunt, Some(Hunt { state: Hunting::Looking, .. })) {
                    this.look_for_torrents(cx);
                }
            })
        });
        let note = |text: String| div().mt(px(metrics.d(12.))).text_size(px(metrics.d(24.))).line_height(relative(1.35)).text_color(colors::text_secondary()).child(text);
        let mut section = div().mb(px(metrics.d(30.))).child(div().flex().when(looking, |d| d.opacity(0.6)).child(search));
        match self.torrents.hunt.as_ref().map(|h| (h, &h.state)) {
            None => {}
            Some((_, Hunting::Looking)) => section = section.child(note(tr("Asking the sites. The slowest can take half a minute…").to_string())),
            Some((_, Hunting::Failed(why))) => section = section.child(super::notice(why.clone(), metrics).mt(px(metrics.d(16.)))),
            Some((_, Hunting::Found(f))) if f.sites == 0 => {
                section = section.child(note(tr("There are no sites to search yet. Add them in the server's Prowlarr.").to_string()));
            }
            Some((hunt, Hunting::Found(f))) => {
                if f.found.is_empty() {
                    section = section.child(note(tr("Nothing found with this title.").to_string()));
                }
                let shown = if hunt.all { f.found.len() } else { LISTED };
                let rows: Vec<_> = f.found.iter().take(shown).enumerate().map(|(i, r)| self.render_release(i, r, metrics, cx).into_any_element()).collect();
                section = section.child(div().mt(px(metrics.d(18.))).flex().flex_col().gap(px(metrics.d(8.))).children(rows));
                if f.found.len() > shown {
                    let this = cx.entity();
                    section = section.child(div().mt(px(metrics.d(12.))).flex().child(chip("import-hunt-all", false, None, trf("Show all {}", &[&f.found.len()]), metrics, move |cx| {
                        this.update(cx, |this, cx| {
                            if let Some(h) = this.torrents.hunt.as_mut() {
                                h.all = true;
                            }
                            cx.notify();
                        })
                    })));
                }
                if !f.silent.is_empty() {
                    section = section.child(note(trf("Didn't answer: {}", &[&f.silent.join(", ")])));
                }
            }
        }
        Some(section.into_any_element())
    }

    fn render_release(&self, i: usize, r: &Release, metrics: &DisplayMetrics, cx: &mut Context<Self>) -> impl IntoElement {
        let seeds = match r.seeds {
            0 => tr("nobody has it now").to_string(),
            1 => tr("1 source").to_string(),
            n => trf("{} sources", &[&n]),
        };
        // Some sites don't say the size.
        let mut about = if r.size > 0 { vec![size(r.size), seeds] } else { vec![seeds] };
        about.extend(r.audio().map(|a| AudioTag::label(a).to_string()));
        about.push(r.site.clone());
        let failed = self.torrents.hunt.as_ref().and_then(|h| h.failed.as_ref()).filter(|(id, _)| *id == r.id);
        let about = failed.map_or_else(|| about.join("  ·  "), |(_, why)| why.clone());
        let release = r.clone();
        row(
            format!("import-release-{i}"),
            None,
            // Dots in place of spaces would never break into lines.
            if r.title.contains(' ') { r.title.clone() } else { r.title.replace(['.', '_'], " ") },
            about,
            r.seeds == 0 || failed.is_some(),
            metrics,
            cx.listener(move |this, _, _, cx| this.open_torrent(From::Release(release.id.clone()), release.title.clone(), cx)),
        )
    }

    /// The torrent in the form, and its videos.
    pub(super) fn render_torrent(&self, metrics: &DisplayMetrics, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let open = self.torrents.open.as_ref()?;
        let this = cx.entity();
        let waiting = match (&open.videos, &open.id) {
            (Some(_), _) => None,
            (_, None) => Some(tr("Opening…")),
            _ => Some(tr("Looking for a source, to list the videos…")),
        };
        let head = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(metrics.d(22.)))
            .child(
                div()
                    .min_w_0()
                    .child(div().text_size(px(metrics.d(27.))).line_height(relative(1.3)).font_weight(gpui::FontWeight::SEMIBOLD).line_clamp(2).child(if open.name.is_empty() {
                        tr("Download").to_string()
                    } else if open.name.contains(' ') {
                        open.name.clone()
                    } else {
                        open.name.replace(['.', '_'], " ")
                    }))
                    .child(div().mt(px(metrics.d(4.))).text_size(px(metrics.d(24.))).line_height(relative(1.35)).text_color(colors::text_secondary()).child(match waiting {
                        Some(w) => w.to_string(),
                        None => self.chosen_size(open),
                    })),
            )
            .child(button("import-torrent-close", None, if waiting.is_some() { tr("Cancel") } else { tr("Choose another") }, On::Page, false, metrics, move |_, _, cx| this.update(cx, |this, cx| this.close_torrent(cx))));
        let videos: Vec<_> = open.videos.iter().flatten().collect();
        // One alone needs no choosing.
        let rows: Vec<_> = videos.iter().filter(|_| videos.len() > 1).map(|v| {
            let (file, on) = (v.file, open.on.contains(&v.file));
            let number = guess_from_name(v.file_name()).and_then(|g| g.episode).filter(|_| self.is_episode);
            let title = match number.filter(|_| on && self.picked.len() > 1) {
                Some(n) => format!("{}  {}", self.number_label(n), self.picked_label(n, v.file_name().to_string())),
                None => v.file_name().to_string(),
            };
            row(format!("import-video-{file}"), Some(on), title, size(v.size), !on, metrics, cx.listener(move |this, _, _, cx| this.toggle_video(file, cx))).into_any_element()
        }).collect();
        Some(div().mb(px(metrics.d(30.))).child(head).when(!rows.is_empty(), |d| d.child(div().mt(px(metrics.d(18.))).flex().flex_col().gap(px(metrics.d(8.))).children(rows))))
    }

    fn chosen_size(&self, open: &Open) -> String {
        let all = open.videos.iter().flatten();
        let total: u64 = all.clone().filter(|v| open.on.contains(&v.file)).map(|v| v.size).sum();
        match (all.count(), open.on.len()) {
            (1, _) => size(total),
            (all, 1) => trf("1 of {} videos chosen, {}", &[&all, &size(total)]),
            (all, on) => trf("{} of {} videos chosen, {}", &[&on, &all, &size(total)]),
        }
    }
}

/// A line to press, with a mark when it is one of a choice.
fn row(
    id: String,
    mark: Option<bool>,
    title: String,
    about: String,
    faint: bool,
    metrics: &DisplayMetrics,
    on_click: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    let id = SharedString::from(id);
    let t = transitions::is_hover_animated(&id);
    let key = id.clone();
    let lit = mark == Some(true);
    let (strong, soft) = (if faint { colors::text_secondary() } else { colors::text_primary() }, colors::text_secondary());
    div()
        .id(id)
        .relative()
        .w_full()
        .cursor(CursorStyle::PointingHand)
        .px(px(metrics.d(24.)))
        .py(px(metrics.d(14.)))
        .flex()
        .items_center()
        .gap(px(metrics.d(18.)))
        .on_point(move |on, window, cx| {
            transitions::set_target(&key, if *on { 1.0 } else { 0.0 }, 140, window, cx);
        })
        .on_press(on_click)
        .child(hover_pill_layer(t, 0.0, radii::pill(), lerp_hsla(colors::ink_alpha(if lit { 0.11 } else { 0.06 }), colors::accent(), t)))
        .when_some(mark, |d, on| {
            let shown = lerp_hsla(if on { colors::accent() } else { colors::ink_alpha(0.0) }, if on { colors::on_accent() } else { colors::ink_alpha(0.0) }, t);
            d.child(div().relative().flex_shrink_0().size(px(metrics.d(28.))).child(icon(IconName::Check, metrics.d(28.), shown)))
        })
        .child(
            div()
                .relative()
                .flex_1()
                .min_w_0()
                .child(div().text_size(px(metrics.d(25.))).line_height(relative(1.3)).line_clamp(2).font_weight(gpui::FontWeight::SEMIBOLD).text_color(lerp_hsla(strong, colors::on_accent(), t)).child(title))
                .child(div().mt(px(metrics.d(2.))).text_size(px(metrics.d(22.))).line_height(relative(1.35)).text_color(lerp_hsla(soft, colors::on_accent(), t)).child(about)),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_torrent_opens_on_what_was_asked() {
        let v = |file, name: &str, size| RemoteVideo { file, name: name.into(), size };
        let season = [v(0, "D/Dark.S01E01.mkv", 9), v(1, "D/Dark.S01E02.mkv", 9), v(3, "D/Extras/Making of.mkv", 50), v(4, "D/sample/dark-sample.mkv", 1)];
        assert_eq!(first_choice(&season, true, Some(2)), HashSet::from([1]));
        assert_eq!(first_choice(&season, true, None), HashSet::from([0, 1]));
        assert_eq!(first_choice(&season, true, Some(7)), HashSet::from([0, 1]), "the number asked for isn't there");
        let film = [v(2, "F/Film.2010.mkv", 80), v(5, "F/Extra.mkv", 9), v(6, "F/Sample.mkv", 90)];
        assert_eq!(first_choice(&film, false, None), HashSet::from([2]));
        assert_eq!(first_choice(&[v(1, "sample.mkv", 3)], false, None), HashSet::from([1]));
    }
}
