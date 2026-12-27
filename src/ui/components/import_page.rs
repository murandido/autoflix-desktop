//! Adds films and episodes to the server from a link or from this computer, and follows the server's downloads.

mod follows;
mod numbering;
mod titles;
mod torrents;

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    Context, CursorStyle, Entity, ExternalPaths, Focusable, IntoElement, PathPromptOptions, SharedString, Subscription, Window, div,
    prelude::*, px, relative,
};

use crate::backend::follows::Followed;
use crate::backend::imports::{
    AudioTag, Estimate, ImportClient, ImportJob, ImportMedia, ImportStatus, ImportVersion, NameGuess, VersionKind,
    VersionStatus, guess_from_link, guess_from_name,
};
use crate::backend::jellyfin::user_facing_error;
use crate::i18n::{tr, trf};
use crate::backend::languages::{canonical_code, own_language};
use crate::backend::local_audio::{Reason, listen, suggest};
use crate::backend::pc_convert::Phase;
use crate::backend::titles::FileNumber;
use crate::backend::torrents::{From, Support, is_torrent_file};
use crate::backend::subtitles::{Shelf, SubtitleFile, beside, subtitles_in};
use crate::backend::uploads::{Upload, local_video, videos_in};
use crate::ui::app_state::CrustyFinState;
use crate::ui::app_state::pc_convert::Hold;
use crate::ui::app_state::uploads::SendState;
use crate::ui::components::label::printed_title;
use crate::ui::icons::{IconName, icon};
use crate::ui::key_nav::KeyNav;
use crate::ui::theme::{DisplayMetrics, colors, format_bytes, hover_pill_layer, lerp_hsla, radii};
use crate::ui::transitions;
use crate::ui::widgets::button::{On, button, chip};
use crate::ui::widgets::ellipsis_text::ellipsis;
use crate::ui::widgets::subtitle_picks::{Pick, subtitle_picks};
use crate::ui::widgets::switch::{card_detail, switch};
use crate::ui::widgets::text_input::{TextInput, TextInputEvent};

use titles::Finder;
use torrents::Torrents;

/// One of several episodes chosen at once.
#[derive(Clone)]
struct Picked {
    path: PathBuf,
    /// As its name says, which may not be how the library counts.
    number: FileNumber,
    /// Which file of the open torrent it is; nothing for one on this computer.
    remote: Option<usize>,
}

/// A title already in the library that is getting another file.
struct Beside {
    title: String,
    year: Option<u16>,
    shelves: Vec<Shelf>,
    /// The file is any episode of the series, even when only one is there.
    any_episode: bool,
}

impl Beside {
    fn label(&self) -> String {
        match self.year {
            Some(y) => format!("{} ({y})", self.title),
            None => self.title.clone(),
        }
    }

    /// The film or the single episode it is; `None` for a season or a series.
    fn only(&self) -> Option<&Shelf> {
        match self.shelves.as_slice() {
            [one] if !self.any_episode => Some(one),
            _ => None,
        }
    }

    /// Whether what is already there of the same film or episode has this tag too.
    fn has(&self, media: &ImportMedia) -> bool {
        let (ImportMedia::Movie { audio, .. } | ImportMedia::Episode { audio, .. }) = media;
        let at = match media {
            ImportMedia::Movie { .. } => None,
            ImportMedia::Episode { season, episode, .. } => Some((*season, *episode)),
        };
        self.shelves.iter().filter(|s| s.season.zip(s.episode) == at).flat_map(|s| &s.files).any(|f| f.audio == *audio)
    }
}

/// Where the video in the form comes from.
enum Source {
    Link(String),
    File(PathBuf),
    /// A video of the open torrent.
    Torrent(String, usize),
}

fn file_name(path: &Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

pub struct ImportPage {
    app_state: Entity<CrustyFinState>,
    client: Option<ImportClient>,
    is_episode: bool,
    link: Entity<TextInput>,
    title: Entity<TextInput>,
    year: Entity<TextInput>,
    season: Entity<TextInput>,
    episode: Entity<TextInput>,
    /// The title the file goes beside, when it isn't a new one.
    beside: Option<Beside>,
    looking: bool,
    finder: Finder,
    torrents: Torrents,
    /// The numbers in the name of the file or link in the form.
    named: Option<FileNumber>,
    /// Its name calls it a special, numbered or not.
    named_special: bool,
    /// Where a released season really starts, to correct the list.
    start_season: Entity<TextInput>,
    start_episode: Entity<TextInput>,
    /// Several episodes chosen at once, in place of the link and the numbers.
    picked: Vec<Picked>,
    /// Subtitle files to go along.
    subtitles: Vec<SubtitleFile>,
    /// What sets the file apart from others of its title.
    audio: Option<AudioTag>,
    /// Why `audio` was picked without asking; nothing once the user chose.
    audio_reason: Option<Reason>,
    audio_chosen: bool,
    /// The link or file `audio` was thought out for.
    audio_for: String,
    /// The title last filled in from the link; one the user typed is never replaced.
    guessed_title: String,
    /// The smaller versions to keep along with the original.
    versions: Vec<VersionKind>,
    /// Make them on this computer, when its card can.
    on_pc: bool,
    /// What the link in the form measured, and that link.
    estimate: Option<(String, Estimate)>,
    measuring: Option<String>,
    jobs: Vec<ImportJob>,
    /// The series the server follows; nothing from one that can't.
    followed: Option<Vec<Followed>>,
    /// Whether anything is under way, to look in more often.
    running: bool,
    loading: bool,
    fetching: bool,
    sending: bool,
    list_error: Option<String>,
    form_error: Option<String>,
    _subs: Vec<Subscription>,
}

impl ImportPage {
    pub fn focus_link(&self, window: &mut Window, cx: &gpui::App) {
        self.link.read(cx).focus(window);
    }

    pub fn new(app_state: Entity<CrustyFinState>, cx: &mut Context<Self>) -> Self {
        let link = cx.new(|cx| TextInput::new(cx).with_placeholder("https://").first());
        let title = cx.new(|cx| TextInput::new(cx).with_placeholder(tr("Title")));
        let year = cx.new(|cx| TextInput::new(cx).with_placeholder(tr("YYYY")));
        let season = cx.new(|cx| TextInput::new(cx).with_placeholder("1"));
        let episode = cx.new(|cx| TextInput::new(cx).with_placeholder("1"));
        let start_season = cx.new(|cx| TextInput::new(cx).with_placeholder("1"));
        let start_episode = cx.new(|cx| TextInput::new(cx).with_placeholder("1"));

        let mut subs: Vec<Subscription> = [&link, &title, &year, &season, &episode]
            .into_iter()
            .map(|input| {
                cx.subscribe(input, |this, _, ev: &TextInputEvent, cx| {
                    if matches!(ev, TextInputEvent::Submit(_)) {
                        this.submit(cx);
                    }
                })
            })
            .collect();
        subs.push(cx.subscribe(&link, |this, _, ev: &TextInputEvent, cx| {
            if let TextInputEvent::Change(text) = ev {
                if this.open_link_soon(text, cx) {
                    return;
                }
                this.fill_from_link(text, cx);
                this.suggest_audio(text, cx);
                this.measure(cx);
            }
        }));

        for input in [&title, &year] {
            subs.push(cx.subscribe(input, |this, _, ev: &TextInputEvent, cx| {
                if matches!(ev, TextInputEvent::Change(_)) {
                    this.forget_hunt();
                    this.look_up_title(cx);
                }
            }));
        }

        for input in [&season, &episode] {
            subs.push(cx.subscribe(input, |_, _, ev: &TextInputEvent, cx| {
                if matches!(ev, TextInputEvent::Change(_)) {
                    cx.notify();
                }
            }));
        }

        let mut this = Self {
            app_state,
            client: None,
            is_episode: false,
            link,
            title,
            year,
            season,
            episode,
            beside: None,
            looking: false,
            finder: Finder::default(),
            torrents: Torrents::default(),
            named: None,
            named_special: false,
            start_season,
            start_episode,
            picked: Vec::new(),
            subtitles: Vec::new(),
            audio: None,
            audio_reason: None,
            audio_chosen: false,
            audio_for: String::new(),
            guessed_title: String::new(),
            versions: Vec::new(),
            on_pc: true,
            estimate: None,
            measuring: None,
            jobs: Vec::new(),
            followed: None,
            running: false,
            loading: true,
            fetching: false,
            sending: false,
            list_error: None,
            form_error: None,
            _subs: subs,
        };
        this.refresh(cx);

        // Follow downloads closely, and look in now and then otherwise, while the page is open.
        cx.spawn(async move |weak, cx| {
            let mut ticks = 0u32;
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                ticks += 1;
                let open = weak.update(cx, |this, cx| {
                    if this.running || ticks.is_multiple_of(5) {
                        this.refresh(cx);
                    }
                });
                if open.is_err() {
                    break;
                }
            }
        })
        .detach();
        this
    }

    fn client(&mut self, cx: &Context<Self>) -> Option<ImportClient> {
        let session = self.app_state.read(cx).admin_session(None)?;
        if !self.client.as_ref().is_some_and(|c| c.is_for(&session.server_url, &session.token)) {
            self.client = Some(ImportClient::new(&session.server_url, &session.token));
        }
        self.client.clone()
    }

    /// Opens the form for another file of a title already there. The name comes from its folder:
    /// the one in the catalogue may be translated, and would make it a title of its own.
    pub fn add_version_of(&mut self, item: String, cx: &mut Context<Self>) {
        self.forget_title();
        self.go_beside(item, false, cx);
    }

    fn go_beside(&mut self, item: String, any_episode: bool, cx: &mut Context<Self>) {
        let Some(client) = self.client(cx) else {
            self.form_error = Some(tr("Only the server's administrators can import").to_string());
            return;
        };
        self.looking = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = crate::tokio_rt::run_tokio(async move { client.subtitles(&item).await }).await;
            let _ = this.update(cx, |this, cx| {
                // Another title was chosen while this one was being looked at.
                if !this.looking {
                    return;
                }
                this.looking = false;
                cx.notify();
                let shelves = match res {
                    Ok(s) => s,
                    Err(e) => return this.form_error = Some(user_facing_error(&e)),
                };
                let name = shelves.iter().find_map(|s| Some((s.title.clone()?, s.year)));
                let Some((title, year)) = name else {
                    let why = tr("The files of this title have names in another pattern, and Jellyfin would show a new one as another title.");
                    return this.form_error = Some(why.to_string());
                };
                this.is_episode = shelves.iter().any(|s| s.episode.is_some());
                let number = |n: Option<u16>| n.map(|n| n.to_string()).unwrap_or_default();
                let only = shelves.first().filter(|_| shelves.len() == 1);
                let (season, episode) = (number(only.and_then(|s| s.season)), number(only.and_then(|s| s.episode)));
                this.title.update(cx, |i, cx| i.set_text(title.clone(), cx));
                this.year.update(cx, |i, cx| i.set_text(number(year), cx));
                // The numbers already in the form say which episode is coming.
                if !any_episode {
                    this.season.update(cx, |i, cx| i.set_text(season, cx));
                    this.episode.update(cx, |i, cx| i.set_text(episode, cx));
                }
                this.beside = Some(Beside { title, year, shelves, any_episode });
            });
        })
        .detach();
    }

    /// Back to importing a new title.
    fn leave_title(&mut self, cx: &mut Context<Self>) {
        self.beside = None;
        self.close_torrent(cx);
        self.forget_hunt();
        self.form_error = None;
        self.guessed_title.clear();
        self.forget_title();
        for i in [&self.title, &self.year, &self.season, &self.episode] {
            i.update(cx, |i, cx| i.clear(cx));
        }
        let link = self.link.read(cx).text().to_string();
        self.fill_from_link(&link, cx);
    }

    fn fill_from_link(&mut self, link: &str, cx: &mut Context<Self>) {
        self.form_error = None;
        cx.notify();
        if self.beside.is_some() || self.has_chosen_title() {
            // The title is settled; of a series, the name still says which episode.
            let name = match local_video(link) {
                Some(file) => guess_from_name(&file_name(&file)),
                None => guess_from_link(link),
            };
            let name = name.filter(|_| self.is_episode && self.beside.as_ref().is_none_or(|b| b.only().is_none()));
            if let Some(name) = name.filter(|g| g.special || g.episode.is_some()) {
                (self.named, self.named_special) = (name.episode, name.special);
                self.settle_numbering(cx);
            }
            return;
        }
        let guess = match local_video(link) {
            Some(file) => guess_from_name(&file_name(&file)),
            None => guess_from_link(link),
        };
        self.fill_from_guess(guess, cx);
    }

    /// Fills in what a name says, unless the user wrote something else.
    fn fill_from_guess(&mut self, guess: Option<NameGuess>, cx: &mut Context<Self>) {
        let current = self.title.read(cx).text().to_string();
        if !current.is_empty() && current != self.guessed_title {
            return;
        }
        let Some(guess) = guess else {
            return;
        };
        self.is_episode = guess.episode.is_some() || guess.special;
        (self.named, self.named_special) = (guess.episode, guess.special);
        self.guessed_title = guess.title.clone();
        let number = |n: Option<u16>| n.map(|n| n.to_string()).unwrap_or_default();
        self.title.update(cx, |i, cx| i.set_text(guess.title, cx));
        self.year.update(cx, |i, cx| i.set_text(number(guess.year), cx));
        self.season.update(cx, |i, cx| i.set_text(number(guess.episode.and_then(|e| e.season)), cx));
        self.episode.update(cx, |i, cx| i.set_text(number(guess.episode.map(|e| e.episode)), cx));
        self.look_up_title(cx);
    }

    fn choose_files(&mut self, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: true, prompt: None });
        cx.spawn(async move |this, cx| {
            let Ok(chosen) = chosen.await else { return };
            let _ = this.update(cx, |this, cx| match chosen {
                Ok(Some(paths)) => this.take_files(&paths, cx),
                Ok(None) => {}
                Err(e) => {
                    log::warn!("the file picker didn't open: {e:#}");
                    this.form_error = Some(tr("The file picker didn't open. Drag the file here instead.").to_string());
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn take_files(&mut self, paths: &[PathBuf], cx: &mut Context<Self>) {
        cx.notify();
        if let [one] = paths
            && is_torrent_file(one)
        {
            if self.torrents.here == Some(Support::default()) {
                self.form_error = Some(tr("This server doesn't download torrents").to_string());
                return;
            }
            return self.open_torrent(From::File(one.clone()), one.file_stem().unwrap_or_default().to_string_lossy().into_owned(), cx);
        }
        let files = videos_in(paths);
        if !files.is_empty() {
            self.close_torrent(cx);
            self.forget_hunt();
        }
        let found = files.iter().flat_map(|f| beside(f)).chain(subtitles_in(paths));
        let found: Vec<SubtitleFile> = found.collect();
        if !files.is_empty() {
            self.subtitles.clear();
        }
        for s in found {
            if !self.subtitles.iter().any(|o| o.path == s.path) {
                self.subtitles.push(s);
            }
        }
        match files.as_slice() {
            [] if !self.subtitles.is_empty() => self.form_error = None,
            [] => self.form_error = Some(tr("There is no video in what you chose").to_string()),
            [file] => {
                self.picked.clear();
                // Another file says more about itself than what was typed for the last one.
                self.guessed_title = self.title.read(cx).text().to_string();
                let text = file.to_string_lossy().into_owned();
                self.link.update(cx, |i, cx| i.set_text(text.clone(), cx));
                self.fill_from_link(&text, cx);
                self.suggest_audio(&text, cx);
                self.measure(cx);
            }
            _ if self.beside.as_ref().is_some_and(|b| b.only().is_some()) => {
                self.form_error = Some(tr("Choose one video at a time here").to_string());
            }
            files => self.take_episodes(files, cx),
        }
    }

    fn take_episodes(&mut self, files: &[PathBuf], cx: &mut Context<Self>) {
        let mut left_out = Vec::new();
        let mut first = None;
        self.picked.clear();
        for path in files {
            let guess = guess_from_name(&file_name(path));
            match guess.as_ref().and_then(|g| g.episode) {
                Some(number) if !self.picked.iter().any(|p| p.number == number) => {
                    self.picked.push(Picked { path: path.clone(), number, remote: None });
                    first = first.or(guess);
                }
                _ => left_out.push(file_name(path)),
            }
        }
        self.picked.sort_by_key(|p| (p.number.special, p.number.season, p.number.episode));
        self.form_error = (!left_out.is_empty()).then(|| {
            trf("Left out, send one at a time: {}", &[&left_out.join(", ")])
        });
        let Some(guess) = first else { return };
        self.is_episode = true;
        self.named = Some(self.picked[0].number);
        self.named_special = self.picked[0].number.special;
        self.link.update(cx, |i, cx| i.clear(cx));
        // A season comes from one place, so one episode speaks for all.
        let one = self.picked[0].path.to_string_lossy().into_owned();
        self.suggest_audio(&one, cx);
        if self.beside.is_some() || self.has_chosen_title() {
            return self.settle_numbering(cx);
        }
        self.guessed_title = guess.title.clone();
        self.title.update(cx, |i, cx| i.set_text(guess.title, cx));
        let year = guess.year.map(|y| y.to_string()).unwrap_or_default();
        self.year.update(cx, |i, cx| i.set_text(year, cx));
        self.look_up_title(cx);
    }

    /// Works out from the name, and from the sound of a file on this computer, which tag fits.
    fn suggest_audio(&mut self, link: &str, cx: &mut Context<Self>) {
        let link = link.trim();
        if link.is_empty() || self.audio_for == link {
            return;
        }
        self.audio_for = link.to_string();
        // What was chosen for one episode holds for the next.
        if self.audio_chosen && self.is_episode {
            return;
        }
        self.audio_chosen = false;
        let file = local_video(link);
        let name = match &file {
            Some(f) => file_name(f),
            None => link.split(['?', '#']).next().unwrap_or_default().rsplit('/').next().unwrap_or_default().replace("%20", " "),
        };
        self.set_suggestion(suggest(&name, None, false, own_language()));
        let Some(file) = file else { return };
        let link = link.to_string();
        cx.spawn(async move |this, cx| {
            let heard = crate::tokio_rt::run_tokio(async move { listen(&file).await }).await;
            let _ = this.update(cx, |this, cx| {
                if this.audio_for != link || this.audio_chosen {
                    return;
                }
                let subtitled = this.subtitles.iter().any(|s| canonical_code(&s.language) == own_language());
                this.set_suggestion(suggest(&name, heard.as_ref(), subtitled, own_language()));
                cx.notify();
            });
        })
        .detach();
    }

    fn set_suggestion(&mut self, found: Option<(AudioTag, Reason)>) {
        self.audio = found.map(|(tag, _)| tag);
        self.audio_reason = found.map(|(_, why)| why);
    }

    /// Asks the server how much room the smaller versions would take, once one is wanted and the
    /// link has settled.
    fn measure(&mut self, cx: &mut Context<Self>) {
        let link = self.link.read(cx).text().trim().to_string();
        let known = self.estimate.as_ref().is_some_and(|(l, _)| *l == link);
        if self.versions.is_empty() || known || !link.contains("://") || local_video(&link).is_some() {
            self.measuring = None;
            return;
        }
        if self.measuring.as_ref() == Some(&link) {
            return;
        }
        let Some(client) = self.client(cx) else {
            return;
        };
        self.measuring = Some(link.clone());
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(600)).await;
            let current = this.update(cx, |this, _| this.measuring.as_ref() == Some(&link));
            if !current.unwrap_or(false) {
                return;
            }
            let asked = link.clone();
            let res = crate::tokio_rt::run_tokio(async move { client.estimate(&asked).await }).await;
            let _ = this.update(cx, |this, cx| {
                if this.measuring.as_ref() != Some(&link) {
                    return;
                }
                this.measuring = None;
                // A link that can't be measured can still be imported; it just shows no size.
                let found = match res {
                    Ok(Some(e)) => e,
                    Ok(None) => Estimate::default(),
                    Err(_) => Estimate { available: true, pc: true, ..Default::default() },
                };
                this.estimate = Some((link, found));
                cx.notify();
            });
        })
        .detach();
    }

    fn collect(&self, cx: &Context<Self>) -> Result<Vec<(Source, ImportMedia)>, &'static str> {
        let text = |i: &Entity<TextInput>| i.read(cx).text().trim().to_string();
        let (link, title) = (text(&self.link), text(&self.title));
        if let Some(why) = self.torrent_refusal() {
            return Err(why);
        }
        let torrent = self.torrents.open.as_ref().and_then(|o| Some((o.id.clone()?, o.only().map(|v| v.file))));
        let source = match local_video(&link) {
            _ if let Some((id, file)) = &torrent => Source::Torrent(id.clone(), file.unwrap_or_default()),
            Some(file) => Source::File(file),
            None if link.is_empty() && self.picked.is_empty() => return Err(tr("Paste a link or choose a file")),
            None if link.starts_with(['/', '~']) || link.starts_with("file:") => {
                return Err(tr("There is no video at this path"));
            }
            None => Source::Link(link),
        };
        if title.is_empty() {
            return Err(tr("Enter the title"));
        }
        let year = match text(&self.year).as_str() {
            "" => None,
            y => match y.parse::<u16>() {
                Ok(y) if (1880..2200).contains(&y) => Some(y),
                _ => return Err(tr("The year must have four digits")),
            },
        };
        let audio = self.audio;
        if self.is_episode && self.seasons_pending() {
            return Err(tr("Still looking up the seasons of this series. Try again in a moment."));
        }
        if !self.picked.is_empty() {
            let each = |p: &Picked| {
                let (season, episode) = self.placed(p.number)?;
                let media = ImportMedia::Episode { title: title.clone(), year, season, episode, audio };
                let source = match (&torrent, p.remote) {
                    (Some((id, _)), Some(file)) => Source::Torrent(id.clone(), file),
                    _ => Source::File(p.path.clone()),
                };
                Some((source, media))
            };
            let all: Option<Vec<_>> = self.picked.iter().map(each).collect();
            return all.ok_or_else(|| self.unplaced());
        }
        if !self.is_episode {
            return Ok(vec![(source, ImportMedia::Movie { title, year, audio })]);
        }
        match self.typed_number(cx).and_then(|n| self.placed(n)) {
            Some((season, episode)) => Ok(vec![(source, ImportMedia::Episode { title, year, season, episode, audio })]),
            None => Err(self.unplaced()),
        }
    }

    /// Which of the videos about to go `s` is for.
    fn video_of(&self, s: &SubtitleFile, wanted: &[(Source, ImportMedia)]) -> Option<usize> {
        if wanted.len() == 1 {
            return Some(0);
        }
        wanted.iter().enumerate().position(|(i, (source, media))| {
            let named = matches!(source, Source::File(f) if s.is_for(f));
            let numbered = matches!(media, ImportMedia::Episode { season, episode, .. } if s.episode == Some((*season, *episode)));
            // Its own name counts as the video's does.
            let alike = self.picked.get(i).is_some_and(|p| p.number.season.is_some() && s.episode == p.number.season.map(|n| (n, p.number.episode)));
            named || if self.picked.is_empty() { numbered } else { alike }
        })
    }

    /// The subtitles of each video, in the same order.
    fn share_subtitles(&self, wanted: &[(Source, ImportMedia)]) -> Result<Vec<Vec<SubtitleFile>>, String> {
        let mut shared = vec![Vec::<SubtitleFile>::new(); wanted.len()];
        for s in &self.subtitles {
            let Some(i) = self.video_of(s, wanted) else {
                return Err(trf("No episode matches the subtitle {}", &[&s.name()]));
            };
            if shared[i].iter().any(|o| o.same_kind(s)) {
                return Err(trf("{} has the same language as another subtitle of this video", &[&s.name()]));
            }
            shared[i].push(s.clone());
        }
        Ok(shared)
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        if self.sending {
            return;
        }
        cx.notify();
        // Before it opened by itself, or to try again one that failed.
        let link = self.link.read(cx).text().to_string();
        if self.torrents.open.is_none() && self.open_link(&link, cx) {
            return;
        }
        let taken = |form: &[(Source, ImportMedia)]| self.beside.as_ref().is_some_and(|b| form.iter().any(|(_, m)| b.has(m)));
        let wanted = match self.collect(cx) {
            Ok(form) if taken(&form) => {
                self.form_error = Some(match self.audio {
                    Some(tag) => trf("There is already a file marked {}. Mark this one differently.", &[&tag.label()]),
                    None => tr("Mark the audio of this file, to tell it from the one already there").to_string(),
                });
                return;
            }
            Ok(form) => form,
            Err(e) => {
                self.form_error = Some(e.to_string());
                return;
            }
        };
        let shared = match self.share_subtitles(&wanted) {
            Ok(s) => s,
            Err(e) => {
                self.form_error = Some(e);
                return;
            }
        };
        let Some(client) = self.client(cx) else {
            self.form_error = Some(tr("Only the server's administrators can import").to_string());
            return;
        };
        self.form_error = None;
        self.sending = true;
        let several = !self.picked.is_empty();
        let versions = self.versions.clone();
        let ids = self.chosen_ids();
        self.keep_numbering(cx);
        let server = self.app_state.read(cx).upload_server().unwrap_or_default();
        let wants_pc = self.on_pc && !versions.is_empty();
        let app = self.app_state.clone();
        cx.spawn(async move |this, cx| {
            let mut on_pc = false;
            while wants_pc {
                // Trying the card out takes a moment, and the answer decides who converts.
                let (card, looking) = app
                    .update(cx, |s, cx| (s.conversion_card(cx).is_some(), s.looking_for_card()))
                    .unwrap_or_default();
                on_pc = card;
                if !looking {
                    break;
                }
                cx.background_executor().timer(Duration::from_millis(100)).await;
            }
            let mut added = Vec::new();
            let mut taken = Vec::new();
            let mut res = Ok(());
            let mut without_subtitle = None;
            for ((source, media), subtitles) in wanted.into_iter().zip(shared) {
                let (client, versions, server, ids) = (client.clone(), versions.clone(), server.clone(), ids.clone());
                let remote = match &source {
                    Source::Torrent(_, file) => Some(*file),
                    _ => None,
                };
                let one = crate::tokio_rt::run_tokio(async move {
                    // The video goes even if one of its subtitles can't.
                    let attach = async |job: &str| {
                        for s in &subtitles {
                            client.attach_subtitle(job, s).await?;
                        }
                        anyhow::Ok(())
                    };
                    let path = match source {
                        Source::Link(link) => {
                            let job = client.add(&link, &media, ids.as_ref(), &versions, on_pc).await?;
                            return Ok((None, attach(&job).await.err()));
                        }
                        Source::Torrent(id, file) => {
                            let job = client.add_from_torrent(&id, file, &media, ids.as_ref(), &versions, on_pc).await?;
                            return Ok((None, attach(&job).await.err()));
                        }
                        Source::File(path) => path,
                    };
                    // Read before it is announced: a file that can't be read leaves nothing behind.
                    let mut upload = Upload::new(server, String::new(), path)?;
                    let name = file_name(&upload.path);
                    upload.job = client.start_upload(&name, upload.size, &media, ids.as_ref(), &versions, on_pc).await?;
                    let failed = attach(&upload.job).await.err();
                    Ok((Some(upload), failed))
                })
                .await;
                match one {
                    Ok((upload, failed)) => {
                        added.extend(upload);
                        taken.extend(remote);
                        without_subtitle = failed.or(without_subtitle);
                    }
                    // The others go on; the last reason is shown, and what failed stays in the form.
                    Err(e) => res = Err(e),
                }
            }
            let _ = this.update(cx, |this, cx| {
                this.sending = false;
                this.picked.retain(|p| !added.iter().any(|u: &Upload| u.path == p.path));
                if !taken.is_empty() {
                    this.torrent_taken(&taken, cx);
                }
                this.app_state.update(cx, |s, cx| added.into_iter().for_each(|u| s.add_upload(u, cx)));
                if let Some(e) = without_subtitle {
                    let text = trf("The video went without its subtitle: {}", &[&user_facing_error(&e)]);
                    this.app_state.update(cx, |s, cx| s.show_toast(text, true, cx));
                }
                match res {
                    Ok(()) => {
                        this.app_state.update(cx, |s, _| s.look_for_conversions());
                        this.after_adding(several, cx)
                    }
                    Err(e) => {
                        this.form_error = Some(user_facing_error(&e));
                        this.refresh(cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Clears the form; for a series, keeps it ready for the next episode.
    fn after_adding(&mut self, several: bool, cx: &mut Context<Self>) {
        self.subtitles.clear();
        self.audio_for.clear();
        if !self.is_episode || several {
            self.audio_chosen = false;
        }
        if !self.audio_chosen {
            self.set_suggestion(None);
        }
        self.forget_hunt();
        self.link.update(cx, |i, cx| i.clear(cx));
        let another_goes_there = self.is_episode && !several && self.beside.as_ref().is_none_or(|b| b.only().is_none());
        if !another_goes_there {
            self.beside = None;
        }
        if another_goes_there {
            // Kept as if typed, so the next link doesn't rename the series.
            self.guessed_title.clear();
            (self.named, self.named_special) = (None, false);
            // Whatever comes after a special may be something else.
            let next = self.counts_up().then(|| self.episode.read(cx).text().trim().parse::<u16>().map_or(1, |e| e.saturating_add(1)));
            self.episode.update(cx, |i, cx| i.set_text(next.map(|n| n.to_string()).unwrap_or_default(), cx));
        } else {
            self.title.update(cx, |i, cx| i.clear(cx));
            self.year.update(cx, |i, cx| i.clear(cx));
            self.forget_title();
        }
        self.refresh(cx);
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        if self.fetching {
            return;
        }
        let Some(client) = self.client(cx) else {
            self.loading = false;
            self.list_error = Some(tr("Only the server's administrators can import").to_string());
            cx.notify();
            return;
        };
        self.ask_about_torrents(cx);
        self.fetching = true;
        cx.spawn(async move |this, cx| {
            let (res, followed) = crate::tokio_rt::run_tokio(async move { tokio::join!(client.list(), client.followed()) }).await;
            let _ = this.update(cx, |this, cx| {
                // The list goes on without them, as it was.
                match followed {
                    Ok(f) => this.followed = f,
                    Err(e) => log::warn!("no list of followed series: {e:#}"),
                }
                this.fetching = false;
                this.loading = false;
                match res {
                    Ok(jobs) => {
                        this.list_error = None;
                        this.show_jobs(jobs, cx);
                    }
                    Err(e) => this.list_error = Some(user_facing_error(&e)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn show_jobs(&mut self, jobs: Vec<ImportJob>, cx: &mut Context<Self>) {
        // The app says when each one arrives, and goes on doing so once this page is left.
        if let Some(client) = self.client(cx) {
            self.app_state.update(cx, |st, cx| st.follow_imports(client, &jobs, cx));
        }
        self.running = jobs.iter().any(|j| !j.is_settled() || j.is_going_to_drive());
        self.jobs = jobs;
    }

    fn remove(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(client) = self.client(cx) else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let gone = id.clone();
            let res = crate::tokio_rt::run_tokio(async move { client.remove(&id).await }).await;
            let _ = this.update(cx, |this, cx| {
                if res.is_ok() {
                    this.app_state.update(cx, |st, _| st.forget_upload(&gone));
                }
                if let Err(e) = res {
                    let text = user_facing_error(&e);
                    this.app_state.update(cx, |st, cx| st.show_toast(text, true, cx));
                }
                this.refresh(cx);
            });
        })
        .detach();
    }

    fn render_form(&self, metrics: &DisplayMetrics, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let kind = |id: &'static str, label: &'static str, episode: bool, cx: &mut Context<Self>| {
            let active = self.is_episode == episode;
            let t = transitions::is_hover_animated(id);
            div()
                .id(id)
                .relative()
                .cursor(CursorStyle::PointingHand)
                .h(px(metrics.d(60.)))
                .px(px(metrics.d(22.)))
                .flex()
                .items_center()
                .text_size(px(metrics.d(27.)))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(lerp_hsla(
                    if active { colors::accent() } else { colors::text_secondary() },
                    colors::on_accent(),
                    t,
                ))
                .on_point(move |on, window, cx| {
                    transitions::set_target(id, if *on { 1.0 } else { 0.0 }, 140, window, cx);
                })
                .on_press(cx.listener(move |this, _, _, cx| {
                    if this.is_episode != episode {
                        this.is_episode = episode;
                        this.torrent_changed_kind(cx);
                    }
                    this.form_error = None;
                    cx.notify();
                }))
                .child(hover_pill_layer(
                    t,
                    0.0,
                    radii::pill(),
                    lerp_hsla(colors::ink_alpha(if active { 0.11 } else { 0.0 }), colors::accent(), t),
                ))
                .child(div().relative().child(label))
        };
        let kinds = div()
            .flex()
            .gap(px(metrics.d(8.)))
            .mb(px(metrics.d(28.)))
            .child(kind("import-movie", tr("Movie"), false, cx))
            .child(kind("import-episode", tr("Episode"), true, cx));
        let torrent = self.torrents.open.is_some();
        let small = metrics.d(180.);
        let gap = px(metrics.d(22.));
        let this = cx.entity();

        div()
            .flex_1()
            .min_w_0()
            .when(self.looking, |form| form.child(self.render_looking(metrics)))
            .when_some(self.beside.as_ref(), |form, b| form.child(self.render_beside(b, metrics, cx)))
            .children(self.render_torrent(metrics, cx))
            .when(self.beside.is_none() && (torrent || self.picked.is_empty()), |form| form.child(kinds))
            .when(!torrent && self.picked.is_empty(), |form| {
                form.child(
                    div()
                        .flex()
                        .items_end()
                        .gap(gap)
                        .child(div().flex_1().min_w_0().child(field(if self.torrents.here.is_some_and(|s| s.enabled) { tr("Link, magnet or file") } else { tr("Link or file") }, &self.link, metrics, window, cx)))
                        .child(div().mb(px(metrics.d(24.))).child(button(
                            "import-choose",
                            Some(IconName::FileVideo),
                            tr("Choose files"),
                            On::Page,
                            false,
                            metrics,
                            {
                                let this = this.clone();
                                move |_, _, cx| this.update(cx, |this, cx| this.choose_files(cx))
                            },
                        ))),
                )
            })
            .when(!torrent && !self.picked.is_empty(), |form| form.child(self.render_picked(metrics, cx)))
            .when(self.beside.is_none(), |form| {
                form.child(
                    div()
                        .flex()
                        .gap(gap)
                        .child(div().flex_1().min_w_0().child(field(tr("Title"), &self.title, metrics, window, cx)))
                        .child(div().w(px(small)).child(field(tr("Year"), &self.year, metrics, window, cx))),
                )
            })
            .children(self.render_titles(metrics, cx))
            .children(self.render_numbering(metrics, window, cx))
            .when(self.is_episode && self.picked.is_empty() && self.beside.as_ref().is_none_or(|b| b.only().is_none()), |form| {
                form.child(
                    div()
                        .flex()
                        .items_end()
                        .gap(gap)
                        .when(self.asks_season(), |d| d.child(div().w(px(small)).child(field(tr("Season"), &self.season, metrics, window, cx))))
                        .child(div().w(px(small)).child(field(tr("Episode"), &self.episode, metrics, window, cx)))
                        .children(self.render_place(metrics, cx)),
                )
            })
            .children(self.render_hunt(metrics, cx))
            .when(!self.subtitles.is_empty(), |form| form.child(self.render_subtitles(metrics, cx)))
            .child(self.render_audio(metrics, cx))
            .child(self.render_versions(metrics, cx))
            .when_some(self.form_error.clone(), |form, e| form.child(notice(e, metrics)))
            .child(
                div().mt(px(metrics.d(14.))).flex().when(self.sending, |d| d.opacity(0.6)).child(button(
                    "import-submit",
                    None,
                    if self.picked.len() > 1 {
                        trf("Import {} episodes", &[&self.picked.len()])
                    } else if self.is_episode { tr("Import episode").to_string() } else { tr("Import movie").to_string() },
                    On::Page,
                    false,
                    metrics,
                    move |_, _, cx| this.update(cx, |this, cx| this.submit(cx)),
                )),
            )
    }

    fn render_looking(&self, metrics: &DisplayMetrics) -> impl IntoElement {
        div().mb(px(metrics.d(24.))).text_size(px(metrics.d(25.))).text_color(colors::text_secondary()).child(tr("Looking at what is already there…"))
    }

    /// Which title the file goes beside, and what it already has.
    fn render_beside(&self, b: &Beside, metrics: &DisplayMetrics, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        let name = match b.only().and_then(|s| s.season.zip(s.episode)) {
            Some((s, e)) => format!("{} S{s:02}E{e:02}", b.label()),
            None => b.label(),
        };
        let mut there: Vec<&str> = Vec::new();
        for f in b.shelves.iter().flat_map(|s| &s.files) {
            let tag = f.audio.map_or(tr("a file with no tag"), AudioTag::label);
            if !there.contains(&tag) {
                there.push(tag);
            }
        }
        div()
            .mb(px(metrics.d(30.)))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(metrics.d(22.)))
            .child(
                div()
                    .min_w_0()
                    .child(
                        div()
                            .text_size(px(metrics.d(29.)))
                            .line_height(relative(1.3))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(if b.any_episode { trf("Goes with the episodes of {}", &[&name]) } else { trf("Another version of {}", &[&name]) }),
                    )
                    .child(
                        div()
                            .mt(px(metrics.d(4.)))
                            .text_size(px(metrics.d(24.)))
                            .line_height(relative(1.35))
                            .text_color(colors::text_secondary())
                            .child(trf("Already there: {}", &[&there.join(", ")])),
                    ),
            )
            .child(div().flex_shrink_0().child(button("import-new-title", None, tr("Cancel"), On::Page, false, metrics, move |_, _, cx| {
                this.update(cx, |this, cx| this.leave_title(cx))
            })))
    }

    fn render_subtitles(&self, metrics: &DisplayMetrics, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        let on_pick = Rc::new(move |pick: Pick, cx: &mut gpui::App| {
            this.update(cx, |this, cx| {
                pick.apply(&mut this.subtitles);
                this.form_error = None;
                cx.notify();
            })
        });
        div()
            .mb(px(metrics.d(24.)))
            .child(div().mb(px(metrics.d(6.))).text_size(px(metrics.d(26.))).child(tr("Subtitles that go along")))
            .child(subtitle_picks(&self.subtitles, |_| None, metrics, on_pick))
    }

    /// Dubbed, subtitled or dual audio; one or none.
    fn render_audio(&self, metrics: &DisplayMetrics, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        let chips = AudioTag::ALL.map(|tag| {
            let (this, on) = (this.clone(), self.audio == Some(tag));
            chip(format!("import-audio-{tag:?}"), on, None, tag.label(), metrics, move |cx| {
                this.update(cx, |this, cx| {
                    this.audio = (!on).then_some(tag);
                    this.audio_reason = None;
                    this.audio_chosen = true;
                    this.form_error = None;
                    cx.notify();
                })
            })
        });
        let why = match (self.audio, self.audio_reason) {
            (Some(_), Some(Reason::Name)) => tr("Suggested by the file's name"),
            (Some(_), Some(Reason::Audio)) => tr("Suggested by the file's audio"),
            (Some(_), Some(Reason::OnlyOwn)) => tr("The file only has audio in your language. Unmark it if that is the original."),
            _ => tr("Optional. Lets you keep more than one file of the same title."),
        };
        div()
            .mb(px(metrics.d(24.)))
            .child(div().mb(px(metrics.d(12.))).text_size(px(metrics.d(25.))).text_color(colors::text_secondary()).child(tr("Audio")))
            .child(div().flex().flex_wrap().gap(px(metrics.d(8.))).children(chips))
            .child(
                div()
                    .mt(px(metrics.d(8.)))
                    .text_size(px(metrics.d(22.)))
                    .line_height(relative(1.35))
                    .text_color(colors::text_secondary())
                    .child(why),
            )
    }

    /// The episodes chosen, as their names were understood.
    fn render_picked(&self, metrics: &DisplayMetrics, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        div()
            .mb(px(metrics.d(28.)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .mb(px(metrics.d(14.)))
                    .text_size(px(metrics.d(27.)))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(trf("{} files from this computer", &[&self.picked.len()]))
                    .child(button("import-unpick", None, tr("Clear"), On::Page, false, metrics, move |_, _, cx| {
                        this.update(cx, |this, cx| {
                            this.picked.clear();
                            this.subtitles.clear();
                            this.form_error = None;
                            cx.notify();
                        })
                    })),
            )
            .children(self.picked.iter().map(|p| {
                div()
                    .flex()
                    .gap(px(metrics.d(18.)))
                    .text_size(px(metrics.d(24.)))
                    .line_height(relative(1.5))
                    .child(
                        div()
                            .flex_shrink_0()
                            .font_weight(gpui::FontWeight::BOLD)
                            .child(self.number_label(p.number)),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_color(colors::text_secondary())
                            .child(ellipsis(self.picked_label(p.number, file_name(&p.path)))),
                    )
            }))
    }

    /// The card that would convert and how long it would take; `None` when this isn't an option.
    fn on_pc_detail(&self, estimate: Option<Estimate>, cx: &mut Context<Self>) -> Option<String> {
        if self.versions.is_empty() || estimate.as_ref().is_some_and(|e| !e.pc) {
            return None;
        }
        let card = self.app_state.update(cx, |s, cx| s.conversion_card(cx))?;
        let estimate = estimate.unwrap_or_default();
        let made = self.versions.iter().filter(|k| !estimate.versions.iter().any(|v| v.kind == **k && v.skipped.is_some())).count();
        if made == 0 {
            return None;
        }
        Some(card_detail(&card, estimate.duration.map(|length| length * made as f64)))
    }

    /// The smaller versions to make, each a switch that says how much room it takes.
    fn render_versions(&self, metrics: &DisplayMetrics, cx: &mut Context<Self>) -> impl IntoElement {
        let link = self.link.read(cx).text().trim().to_string();
        let estimate = self.estimate.as_ref().filter(|(l, _)| *l == link).map(|(_, e)| e);
        let measuring = self.measuring.is_some();
        let local = !self.picked.is_empty() || local_video(&link).is_some();
        let on_pc = self.on_pc_detail(estimate.cloned(), cx);
        let choices = VersionKind::ALL.map(|kind| {
            let on = self.versions.contains(&kind);
            let id = match kind {
                VersionKind::P720 => "import-720p",
                VersionKind::P1080 => "import-1080p",
            };
            let found = estimate.and_then(|e| e.versions.iter().find(|v| v.kind == kind));
            let detail = match (on, estimate, found) {
                (false, ..) => match kind {
                    VersionKind::P720 => tr("For a slow connection or the phone").to_string(),
                    VersionKind::P1080 => tr("Full picture at a fraction of the size").to_string(),
                },
                (_, Some(e), _) if !e.available => tr("This server doesn't make smaller versions").to_string(),
                (_, _, Some(v)) => match (&v.skipped, v.size) {
                    (Some(why), _) => trf("Won't be made: {}", &[why]),
                    (_, Some(size)) => trf("Up to {} more", &[&format_bytes(Some(size as i64))]),
                    _ => tr("The size shows up after the download").to_string(),
                },
                _ if self.torrents.open.is_some() => tr("The size shows up after the download").to_string(),
                _ if local => tr("The size shows up once the file is sent").to_string(),
                _ if measuring => tr("Measuring the video…").to_string(),
                (_, Some(_), None) => tr("The size shows up after the download").to_string(),
                _ => tr("The size shows up with the link").to_string(),
            };
            switch(id, on, kind.label(), detail, metrics, cx.listener(move |this, _, _, cx| {
                if on {
                    this.versions.retain(|k| *k != kind);
                } else {
                    this.versions.push(kind);
                }
                this.measure(cx);
                cx.notify();
            }))
        });
        div()
            .mt(px(metrics.d(8.)))
            .mb(px(metrics.d(20.)))
            .child(
                div()
                    .mb(px(metrics.d(12.)))
                    .text_size(px(metrics.d(25.)))
                    .text_color(colors::text_secondary())
                    .child(tr("Also keep a smaller version")),
            )
            .child(div().flex().gap(px(metrics.d(16.))).children(choices))
            .when_some(on_pc, |d, detail| {
                d.child(div().mt(px(metrics.d(16.))).flex().child(switch(
                    "import-on-pc",
                    self.on_pc,
                    tr("Convert on this computer"),
                    detail,
                    metrics,
                    cx.listener(|this, _, _, cx| {
                        this.on_pc = !this.on_pc;
                        cx.notify();
                    }),
                )))
            })
    }

    /// One line per smaller version of an import, under its bar.
    fn render_version_line(
        &self,
        job: &ImportJob,
        v: &ImportVersion,
        metrics: &DisplayMetrics,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let app = self.app_state.read(cx);
        let here = app.converting_here(&job.id, v.kind).filter(|_| v.status == VersionStatus::Converting);
        // What this computer knows of its own work is newer than what the server heard.
        let progress = here.as_ref().map_or(v.progress, |(now, _)| now.progress);
        let percent = (progress * 100.0).floor();
        let held = |hold: Option<Hold>| match hold {
            Some(Hold::Watching) => Some(tr("paused while you watch")),
            Some(Hold::Battery) => Some(tr("paused until the computer is plugged in")),
            None => None,
        };
        let size = |n: u64| format_bytes(Some(n.min(i64::MAX as u64) as i64));
        let state = match v.status {
            VersionStatus::Pending if job.waits_for_pc(v) => match held(app.conversion_hold()) {
                Some(why) => why.to_string(),
                None => tr("waiting for a computer").to_string(),
            },
            VersionStatus::Pending => match v.estimate {
                Some(n) => trf("waiting, up to {}", &[&size(n)]),
                None => tr("waiting").to_string(),
            },
            VersionStatus::WaitingSpace => tr("waiting for disk space").to_string(),
            VersionStatus::Converting => match &here {
                Some((_, Some(hold))) => held(Some(*hold)).unwrap_or_default().to_string(),
                Some((now, None)) if now.phase == Phase::Sending => trf("sending to the server, {}%", &[&percent]),
                Some(_) => trf("converting on this computer, {}%", &[&percent]),
                // Done here, and the server's list hasn't caught up.
                None if v.on_pc && app.converted_here(&job.id, v.kind) => tr("almost ready").to_string(),
                None if v.on_pc => trf("converting on another computer, {}%", &[&percent]),
                None => trf("converting, {}%", &[&percent]),
            },
            VersionStatus::Done if let Some(up) = &v.drive => trf("ready, {}", &[&up.label()]),
            VersionStatus::Done => v.size.map_or_else(|| tr("ready").to_string(), |n| trf("ready, {}", &[&size(n)])),
            VersionStatus::Skipped => tr("not made").to_string(),
            VersionStatus::Failed => tr("failed").to_string(),
            VersionStatus::Cancelled => tr("canceled").to_string(),
            VersionStatus::Unknown => tr("Unknown").to_string(),
        };
        let text = match &v.note {
            Some(note) => format!("{state}: {note}"),
            None => state,
        };
        let failed = v.status == VersionStatus::Failed || v.drive.is_some_and(|d| d.stuck);
        let filled = if v.status == VersionStatus::Converting { progress.clamp(0.0, 1.0) } else { 0.0 };
        div()
            .mt(px(metrics.d(8.)))
            .px(px(metrics.d(26.)))
            .text_size(px(metrics.d(23.)))
            .line_height(relative(1.3))
            .child(
                div()
                    .flex()
                    .gap(px(metrics.d(12.)))
                    .child(div().flex_shrink_0().font_weight(gpui::FontWeight::BOLD).child(v.kind.label()))
                    .child(
                        div()
                            .min_w_0()
                            .text_color(if failed { colors::red_light() } else { colors::text_secondary() })
                            .child(text),
                    ),
            )
            .when(v.status == VersionStatus::Converting, |d| {
                d.child(
                    div()
                        .mt(px(metrics.d(6.)))
                        .h(px(metrics.d(6.)))
                        .bg(colors::ink_alpha(0.12))
                        .child(div().h_full().w(relative(filled)).bg(colors::accent())),
                )
            })
    }

    /// A download is a bar that fills with amber, its text turning to ink where it has.
    fn render_job(&self, job: &ImportJob, metrics: &DisplayMetrics, cx: &mut Context<Self>) -> impl IntoElement {
        let here = self.app_state.read(cx).sending_here(&job.id);
        // What this computer has sent is newer than the list.
        let mut job = job.clone();
        if let Some(SendState::Sending(n)) = here {
            job.downloaded = n.max(job.downloaded);
        }
        if let (Some(SendState::Sent), Some(total)) = (&here, job.total) {
            job.downloaded = total;
        }
        let job = &job;
        let uploading = job.status == ImportStatus::Uploading;
        let arrived = uploading && job.total == Some(job.downloaded);
        let label = match job.status {
            ImportStatus::Queued => tr("Waiting in line"),
            ImportStatus::WaitingSpace => tr("Waiting for disk space"),
            ImportStatus::Downloading => tr("Downloading"),
            ImportStatus::Uploading if arrived => tr("Saving to the library"),
            ImportStatus::Uploading => match &here {
                Some(SendState::Sending(_) | SendState::Sent) => tr("Sending"),
                Some(SendState::Held(_)) => tr("On hold"),
                Some(SendState::InLine) => tr("In line to be sent"),
                // Just announced from this form, and about to start.
                None if self.sending => tr("Sending"),
                None => tr("Sending from another computer"),
            },
            ImportStatus::Processing => tr("Saving to the library"),
            ImportStatus::Done => tr("In the library"),
            ImportStatus::Failed => tr("Failed"),
            ImportStatus::Cancelled => tr("Canceled"),
            ImportStatus::Unknown => tr("Unknown"),
        };
        let moving = matches!(here, None | Some(SendState::Sending(_) | SendState::Sent));
        let downloading = job.status == ImportStatus::Downloading || (uploading && !arrived && moving);
        let size = |n: u64| format_bytes(Some(n.min(i64::MAX as u64) as i64));
        let torrent = job.torrent.filter(|_| job.status == ImportStatus::Downloading);
        let detail = match (downloading && !(torrent.is_some() && job.error.is_some()), job.progress()) {
            (true, Some(p)) if let Some(t) = torrent => {
                let so_far = trf("{}% of {}", &[&(p * 100.0).floor(), &size(job.total.unwrap_or_default())]);
                match (t.speed, t.seeds) {
                    (0, _) => trf("Looking for sources: {}", &[&so_far]),
                    (speed, 1) => trf("{}, {} a second, 1 source", &[&so_far, &size(speed)]),
                    (speed, seeds) => trf("{}, {} a second, {} sources", &[&so_far, &size(speed), &seeds]),
                }
            }
            (true, Some(p)) => trf(
                "{}: {}% of {}",
                &[&label, &(p * 100.0).floor(), &size(job.total.unwrap_or_default())],
            ),
            (true, None) => format!("{label}: {}", size(job.downloaded)),
            _ if let (Some(e), true) = (&job.error, job.torrent.is_some() && job.status == ImportStatus::Downloading) => format!("{label}: {e}"),
            _ if let Some(up) = &job.drive => format!("{label}, {}", up.label()),
            _ if job.status == ImportStatus::Done => {
                let subtitle = job
                    .lookup
                    .and_then(|l| l.label())
                    .map(|l| format!(", {l}"))
                    .unwrap_or_default();
                format!("{label}, {}{subtitle}", size(job.downloaded))
            }
            _ if let Some(SendState::Held(why)) = &here => format!("{label}: {why}"),
            _ => match &job.error {
                Some(e) => format!("{label}: {e}"),
                None => label.to_string(),
            },
        };
        let filled = match job.status {
            ImportStatus::Downloading | ImportStatus::Uploading => job.progress().unwrap_or(0.0),
            ImportStatus::Processing => 1.0,
            _ => 0.0,
        };
        let failed = job.status == ImportStatus::Failed || job.drive.is_some_and(|d| d.stuck);
        let removable = job.status != ImportStatus::Processing;
        let (w, h) = (metrics.d(640.), metrics.d(118.));
        let text_w = w - if removable { metrics.d(84.) } else { 0.0 };
        let title = job.media.label();
        let content = |ink: bool| {
            div()
                .absolute()
                .top_0()
                .left_0()
                .h_full()
                .w(px(text_w))
                .px(px(metrics.d(26.)))
                .flex()
                .flex_col()
                .justify_center()
                .text_size(px(metrics.d(25.)))
                .line_height(relative(1.35))
                .text_color(match (ink, failed) {
                    (true, _) => colors::on_accent(),
                    (_, true) => colors::red_light(),
                    _ => colors::text_secondary(),
                })
                .child(
                    div()
                        .truncate()
                        .text_size(px(metrics.d(30.)))
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(if ink { colors::on_accent() } else { colors::text_primary() })
                        .child(ellipsis(title.clone())),
                )
                .child(div().truncate().child(ellipsis(detail.clone())))
        };
        let id = job.id.clone();
        let key = format!("import-remove-{id}");
        let hover_key = key.clone();
        let t = transitions::is_hover_animated(&key);

        let bar = div()
            .relative()
            .w(px(w))
            .h(px(h))
            .rounded(radii::pill())
            .overflow_hidden()
            .bg(colors::ink_alpha(0.09))
            .child(content(false))
            .when(filled > 0.0, |d| {
                d.child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .h_full()
                        .w(px((w * filled).round()))
                        .overflow_hidden()
                        .bg(colors::accent())
                        .child(content(true)),
                )
            })
            // The server refuses to stop a file it is already putting in place.
            .when(removable, |d| {
                d.child(
                    div()
                        .id(SharedString::from(key))
                        .absolute()
                        .top(px(metrics.d(27.)))
                        .right(px(metrics.d(16.)))
                        .size(px(metrics.d(64.)))
                        .rounded(radii::pill())
                        .bg(lerp_hsla(gpui::rgba(0x0F0F10B3).into(), colors::accent(), t))
                        .cursor(CursorStyle::PointingHand)
                        .flex()
                        .items_center()
                        .justify_center()
                        .on_point(move |on, window, cx| {
                            transitions::set_target(&hover_key, if *on { 1.0 } else { 0.0 }, 140, window, cx);
                        })
                        .on_press(cx.listener(move |this, _, _, cx| this.remove(id.clone(), cx)))
                        .child(icon(
                            IconName::X,
                            metrics.d(30.),
                            lerp_hsla(colors::text_primary(), colors::on_accent(), t),
                        )),
                )
            });
        div()
            .w(px(w))
            .mb(px(metrics.d(if job.versions.is_empty() { 16. } else { 28. })))
            .child(bar)
            .children(job.versions.iter().map(|v| self.render_version_line(job, v, metrics, cx)))
    }

    fn render_jobs(&self, metrics: &DisplayMetrics, cx: &mut Context<Self>) -> impl IntoElement {
        let heading = |text: &'static str| {
            div()
                .mb(px(metrics.d(20.)))
                .text_size(px(metrics.d(36.)))
                .line_height(relative(1.12))
                .font_weight(gpui::FontWeight::BOLD)
                .child(text)
        };
        let quiet = self.jobs.is_empty() && self.list_error.is_none();
        let (finished, running): (Vec<_>, Vec<_>) =
            self.jobs.iter().partition(|j| j.is_settled() && !j.is_going_to_drive());
        let mut list = div()
            .w(px(metrics.d(640.)))
            .flex_shrink_0()
            .when_some(self.list_error.clone(), |list, e| list.child(notice(e, metrics)));
        if quiet {
            let text = if self.loading {
                tr("Loading…")
            } else {
                tr("Paste a link or drag files here to begin. What is on its way shows up here.")
            };
            list = list.child(heading(tr("Under way"))).child(
                div().mb(px(metrics.d(36.))).text_size(px(metrics.d(27.))).text_color(colors::text_secondary()).child(text),
            );
        }
        let mut groups = Vec::new();
        let under_way = usize::from(!running.is_empty());
        for (name, jobs) in [(tr("Under way"), running), (tr("Finished"), finished)] {
            if jobs.is_empty() {
                continue;
            }
            let mut group = div().mb(px(metrics.d(36.))).child(heading(name));
            for job in jobs {
                group = group.child(self.render_job(job, metrics, cx));
            }
            groups.push(group);
        }
        // Before what is finished, which grows without end.
        if let Some(followed) = self.render_followed(metrics, cx) {
            groups.insert(under_way, followed);
        }
        list.children(groups)
    }
}

impl Render for ImportPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let vp = window.viewport_size();
        let (metrics, _) = DisplayMetrics::for_page(
            vp.width.into(),
            vp.height.into(),
            &self.app_state.read(cx).home_prefs,
        );
        for input in [&self.link, &self.title, &self.year, &self.season, &self.episode] {
            input.update(cx, |i, cx| i.set_text_size(px(metrics.d(29.)), cx));
        }
        div()
            .w_full()
            .min_h(vp.height)
            .drag_over::<ExternalPaths>(|s, _, _, _| s.bg(colors::ink_alpha(0.06)))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| this.take_files(paths.paths(), cx)))
            .pt(px(crate::ui::widgets::window_frame::title_bar_height() + metrics.d(44.)))
            .pb(px(metrics.d(60.)))
            .px(px(metrics.d(56.)))
            .child(printed_title(tr("Import"), metrics.d(78.)).mb(px(metrics.d(40.))))
            .children(self.app_state.read(cx).server_warnings().into_iter().map(|(text, advice)| notice(format!("{text}. {advice}"), &metrics)))
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(metrics.d(70.)))
                    .child(self.render_form(&metrics, window, cx))
                    .child(self.render_jobs(&metrics, cx)),
            )
    }
}

fn field(
    label: &'static str,
    input: &Entity<TextInput>,
    metrics: &DisplayMetrics,
    window: &Window,
    cx: &Context<ImportPage>,
) -> impl IntoElement {
    let key = format!("import-field-{}", input.entity_id());
    let hover_key = key.clone();
    let t = if input.read(cx).focus_handle(cx).is_focused(window) {
        1.0
    } else {
        transitions::is_hover_animated(&key)
    };
    div()
        .mb(px(metrics.d(24.)))
        .text_size(px(metrics.d(26.)))
        .line_height(relative(1.4))
        .child(label)
        .child(
            div()
                .id(SharedString::from(key))
                .relative()
                .mt(px(metrics.d(8.)))
                .h(px(metrics.d(80.)))
                .w_full()
                .px(px(metrics.d(24.)))
                .rounded(radii::pill())
                .bg(lerp_hsla(gpui::rgba(0x00000066).into(), gpui::rgba(0x000000AA).into(), t))
                .border_b(px(metrics.d(4.).max(2.0)))
                .border_color(lerp_hsla(gpui::rgb(0x8A8A8C).into(), colors::accent(), t))
                .flex()
                .items_center()
                .on_point(move |on, window, cx| {
                    transitions::set_target(&hover_key, if *on { 1.0 } else { 0.0 }, 150, window, cx);
                })
                .child(input.clone()),
        )
}

fn notice(text: String, metrics: &DisplayMetrics) -> gpui::Div {
    div()
        .mb(px(metrics.d(20.)))
        .pl(px(metrics.d(20.)))
        .border_l(px(metrics.d(6.)))
        .border_color(colors::red_light())
        .text_size(px(metrics.d(27.)))
        .line_height(relative(1.4))
        .text_color(colors::red_light())
        .child(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_file_of_a_title_needs_a_tag_of_its_own() {
        let shelf = |episode: Option<u16>, audio: &str| {
            serde_json::json!({"label": "x", "season": episode.map(|_| 1), "episode": episode, "title": "The Matrix", "year": 1999,
                "files": [{"path": "p", "edition": null, "audio": audio, "subtitles": []}]})
        };
        let beside = |shelves: Vec<serde_json::Value>| Beside {
            title: "The Matrix".into(),
            year: Some(1999),
            shelves: serde_json::from_value(shelves.into()).unwrap(),
            any_episode: false,
        };
        let film = |audio| ImportMedia::Movie { title: "The Matrix".into(), year: Some(1999), audio };
        let one = beside(vec![shelf(None, "dubbed")]);
        assert!(one.has(&film(Some(AudioTag::Dubbed))));
        assert!(!one.has(&film(Some(AudioTag::Subtitled))) && !one.has(&film(None)));

        let series = beside(vec![shelf(Some(1), "dubbed"), shelf(Some(2), "subtitled")]);
        let ep = |episode, audio| ImportMedia::Episode { title: "x".into(), year: None, season: 1, episode, audio: Some(audio) };
        assert!(series.only().is_none());
        assert!(series.has(&ep(2, AudioTag::Subtitled)) && !series.has(&ep(1, AudioTag::Subtitled)) && !series.has(&ep(3, AudioTag::Dubbed)));
    }
}
