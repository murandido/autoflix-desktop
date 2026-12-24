//! Adds a film or an episode to the server from a link, and follows the server's downloads.

use std::time::Duration;

use gpui::{
    Context, CursorStyle, Entity, Focusable, IntoElement, SharedString, Subscription, Window, div,
    prelude::*, px, relative,
};

use crate::backend::imports::{
    Estimate, ImportClient, ImportJob, ImportMedia, ImportStatus, ImportVersion, VersionKind,
    VersionStatus, guess_from_link,
};
use crate::backend::jellyfin::user_facing_error;
use crate::i18n::{tr, trf};
use crate::backend::pc_convert::Phase;
use crate::ui::app_state::CrustyFinState;
use crate::ui::app_state::pc_convert::Hold;
use crate::ui::components::label::printed_title;
use crate::ui::icons::{IconName, icon};
use crate::ui::key_nav::KeyNav;
use crate::ui::theme::{DisplayMetrics, colors, format_bytes, hover_pill_layer, lerp_hsla, radii};
use crate::ui::transitions;
use crate::ui::widgets::button::{On, button};
use crate::ui::widgets::ellipsis_text::ellipsis;
use crate::ui::widgets::text_input::{TextInput, TextInputEvent};

pub struct ImportPage {
    app_state: Entity<CrustyFinState>,
    client: Option<ImportClient>,
    is_episode: bool,
    link: Entity<TextInput>,
    title: Entity<TextInput>,
    year: Entity<TextInput>,
    season: Entity<TextInput>,
    episode: Entity<TextInput>,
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
                this.fill_from_link(text, cx);
                this.measure(cx);
            }
        }));

        let mut this = Self {
            app_state,
            client: None,
            is_episode: false,
            link,
            title,
            year,
            season,
            episode,
            guessed_title: String::new(),
            versions: Vec::new(),
            on_pc: true,
            estimate: None,
            measuring: None,
            jobs: Vec::new(),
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

    fn fill_from_link(&mut self, link: &str, cx: &mut Context<Self>) {
        self.form_error = None;
        cx.notify();
        let current = self.title.read(cx).text().to_string();
        if !current.is_empty() && current != self.guessed_title {
            return;
        }
        let Some(guess) = guess_from_link(link) else {
            return;
        };
        self.is_episode = guess.episode.is_some();
        self.guessed_title = guess.title.clone();
        let number = |n: Option<u16>| n.map(|n| n.to_string()).unwrap_or_default();
        self.title.update(cx, |i, cx| i.set_text(guess.title, cx));
        self.year.update(cx, |i, cx| i.set_text(number(guess.year), cx));
        self.season.update(cx, |i, cx| i.set_text(number(guess.episode.map(|e| e.0)), cx));
        self.episode.update(cx, |i, cx| i.set_text(number(guess.episode.map(|e| e.1)), cx));
    }

    /// Asks the server how much room the smaller versions would take, once one is wanted and the
    /// link has settled.
    fn measure(&mut self, cx: &mut Context<Self>) {
        let link = self.link.read(cx).text().trim().to_string();
        let known = self.estimate.as_ref().is_some_and(|(l, _)| *l == link);
        if self.versions.is_empty() || known || !link.contains("://") {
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

    fn collect(&self, cx: &Context<Self>) -> Result<(String, ImportMedia), &'static str> {
        let text = |i: &Entity<TextInput>| i.read(cx).text().trim().to_string();
        let number = |i: &Entity<TextInput>| text(i).parse::<u16>().ok();
        let (link, title) = (text(&self.link), text(&self.title));
        if link.is_empty() {
            return Err(tr("Paste the link to the video file"));
        }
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
        if !self.is_episode {
            return Ok((link, ImportMedia::Movie { title, year }));
        }
        match (number(&self.season), number(&self.episode)) {
            (Some(season), Some(episode)) => Ok((link, ImportMedia::Episode { title, year, season, episode })),
            _ => Err(tr("Enter the season and episode numbers")),
        }
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        if self.sending {
            return;
        }
        cx.notify();
        let (link, media) = match self.collect(cx) {
            Ok(form) => form,
            Err(e) => {
                self.form_error = Some(e.to_string());
                return;
            }
        };
        let Some(client) = self.client(cx) else {
            self.form_error = Some(tr("Only the server's administrators can import").to_string());
            return;
        };
        self.form_error = None;
        self.sending = true;
        let versions = self.versions.clone();
        let on_pc = self.on_pc && !versions.is_empty() && self.app_state.update(cx, |s, cx| s.conversion_card(cx)).is_some();
        cx.spawn(async move |this, cx| {
            let res = crate::tokio_rt::run_tokio(async move { client.add(&link, &media, &versions, on_pc).await }).await;
            let _ = this.update(cx, |this, cx| {
                this.sending = false;
                match res {
                    Ok(()) => {
                        this.app_state.update(cx, |s, _| s.look_for_conversions());
                        this.after_adding(cx)
                    }
                    Err(e) => this.form_error = Some(user_facing_error(&e)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Clears the form; for a series, keeps it ready for the next episode.
    fn after_adding(&mut self, cx: &mut Context<Self>) {
        self.link.update(cx, |i, cx| i.clear(cx));
        if self.is_episode {
            // Kept as if typed, so the next link doesn't rename the series.
            self.guessed_title.clear();
            let next = self.episode.read(cx).text().trim().parse::<u16>().map_or(1, |e| e.saturating_add(1));
            self.episode.update(cx, |i, cx| i.set_text(next.to_string(), cx));
        } else {
            self.title.update(cx, |i, cx| i.clear(cx));
            self.year.update(cx, |i, cx| i.clear(cx));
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
        self.fetching = true;
        cx.spawn(async move |this, cx| {
            let res = crate::tokio_rt::run_tokio(async move { client.list().await }).await;
            let _ = this.update(cx, |this, cx| {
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
        self.running = jobs.iter().any(|j| !j.is_settled());
        self.jobs = jobs;
    }

    fn remove(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(client) = self.client(cx) else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let res = crate::tokio_rt::run_tokio(async move { client.remove(&id).await }).await;
            let _ = this.update(cx, |this, cx| {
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
                    this.is_episode = episode;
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
        let small = metrics.d(180.);
        let gap = px(metrics.d(22.));
        let this = cx.entity();

        div()
            .flex_1()
            .min_w_0()
            .child(kinds)
            .child(field(tr("Link to the video file"), &self.link, metrics, window, cx))
            .child(
                div()
                    .flex()
                    .gap(gap)
                    .child(div().flex_1().min_w_0().child(field(tr("Title"), &self.title, metrics, window, cx)))
                    .child(div().w(px(small)).child(field(tr("Year"), &self.year, metrics, window, cx))),
            )
            .when(self.is_episode, |form| {
                form.child(
                    div()
                        .flex()
                        .gap(gap)
                        .child(div().w(px(small)).child(field(tr("Season"), &self.season, metrics, window, cx)))
                        .child(div().w(px(small)).child(field(tr("Episode"), &self.episode, metrics, window, cx))),
                )
            })
            .child(self.render_versions(metrics, cx))
            .when_some(self.form_error.clone(), |form, e| form.child(notice(e, metrics)))
            .child(
                div().mt(px(metrics.d(14.))).flex().when(self.sending, |d| d.opacity(0.6)).child(button(
                    "import-submit",
                    None,
                    if self.is_episode { tr("Import episode") } else { tr("Import movie") },
                    On::Page,
                    false,
                    metrics,
                    move |_, _, cx| this.update(cx, |this, cx| this.submit(cx)),
                )),
            )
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
        Some(match estimate.duration {
            Some(length) => {
                let minutes = (length * made as f64 / card.speed / 60.0).ceil().max(1.0);
                trf("{}: about {} min with the app open", &[&card.name, &minutes])
            }
            None => trf("{}, much faster than the server", &[&card.name]),
        })
    }

    /// The smaller versions to make, each a switch that says how much room it takes.
    fn render_versions(&self, metrics: &DisplayMetrics, cx: &mut Context<Self>) -> impl IntoElement {
        let link = self.link.read(cx).text().trim().to_string();
        let estimate = self.estimate.as_ref().filter(|(l, _)| *l == link).map(|(_, e)| e);
        let measuring = self.measuring.is_some();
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
                None if v.on_pc => trf("converting on another computer, {}%", &[&percent]),
                None => trf("converting, {}%", &[&percent]),
            },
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
        let failed = v.status == VersionStatus::Failed;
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
        let label = match job.status {
            ImportStatus::Queued => tr("Waiting in line"),
            ImportStatus::WaitingSpace => tr("Waiting for disk space"),
            ImportStatus::Downloading => tr("Downloading"),
            ImportStatus::Processing => tr("Saving to the library"),
            ImportStatus::Done => tr("In the library"),
            ImportStatus::Failed => tr("Failed"),
            ImportStatus::Cancelled => tr("Canceled"),
            ImportStatus::Unknown => tr("Unknown"),
        };
        let downloading = job.status == ImportStatus::Downloading;
        let size = |n: u64| format_bytes(Some(n.min(i64::MAX as u64) as i64));
        let detail = match (downloading, job.progress()) {
            (true, Some(p)) => trf(
                "{}: {}% of {}",
                &[&label, &(p * 100.0).floor(), &size(job.total.unwrap_or_default())],
            ),
            (true, None) => format!("{label}: {}", size(job.downloaded)),
            _ if job.status == ImportStatus::Done => format!("{label}, {}", size(job.downloaded)),
            _ => match &job.error {
                Some(e) => format!("{label}: {e}"),
                None => label.to_string(),
            },
        };
        let filled = match job.status {
            ImportStatus::Downloading => job.progress().unwrap_or(0.0),
            ImportStatus::Processing => 1.0,
            _ => 0.0,
        };
        let failed = job.status == ImportStatus::Failed;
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
            self.jobs.iter().partition(|j| j.is_settled());
        let mut list = div()
            .w(px(metrics.d(640.)))
            .flex_shrink_0()
            .when_some(self.list_error.clone(), |list, e| list.child(notice(e, metrics)));
        if quiet {
            let text = if self.loading {
                tr("Loading…")
            } else {
                tr("Paste a link to begin. Downloads show up here.")
            };
            list = list.child(heading(tr("Under way"))).child(
                div().text_size(px(metrics.d(27.))).text_color(colors::text_secondary()).child(text),
            );
        }
        for (name, jobs) in [(tr("Under way"), running), (tr("Finished"), finished)] {
            if jobs.is_empty() {
                continue;
            }
            let mut group = div().mb(px(metrics.d(36.))).child(heading(name));
            for job in jobs {
                group = group.child(self.render_job(job, metrics, cx));
            }
            list = list.child(group);
        }
        list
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
            .pt(px(crate::ui::widgets::window_frame::title_bar_height() + metrics.d(44.)))
            .pb(px(metrics.d(60.)))
            .px(px(metrics.d(56.)))
            .child(printed_title(tr("Import"), metrics.d(78.)).mb(px(metrics.d(40.))))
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

/// A choice that stays on or off, with what it means under its name.
fn switch(
    id: &'static str,
    on: bool,
    title: &'static str,
    detail: String,
    metrics: &DisplayMetrics,
    on_press: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    let t = transitions::is_hover_animated(id);
    let filled = lerp_hsla(colors::ink_alpha(if on { 0.16 } else { 0.07 }), colors::accent(), t);
    let ink = |quiet: gpui::Hsla| lerp_hsla(quiet, colors::on_accent(), t);
    div()
        .id(id)
        .relative()
        .flex_1()
        .min_w_0()
        .cursor(CursorStyle::PointingHand)
        .px(px(metrics.d(22.)))
        .py(px(metrics.d(18.)))
        .rounded(radii::pill())
        .bg(filled)
        .flex()
        .items_center()
        .gap(px(metrics.d(18.)))
        .on_point(move |on, window, cx| {
            transitions::set_target(id, if *on { 1.0 } else { 0.0 }, 140, window, cx);
        })
        .on_press(on_press)
        .child(
            div()
                .flex_shrink_0()
                .size(px(metrics.d(38.)))
                .rounded(px(metrics.d(4.)))
                .bg(if on { ink(colors::accent()) } else { ink(colors::ink_alpha(0.16)) })
                .flex()
                .items_center()
                .justify_center()
                .when(on, |d| {
                    d.child(icon(
                        IconName::Check,
                        metrics.d(28.),
                        lerp_hsla(colors::on_accent(), colors::accent(), t),
                    ))
                }),
        )
        .child(
            div()
                .min_w_0()
                .line_height(relative(1.3))
                .child(
                    div()
                        .text_size(px(metrics.d(28.)))
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(ink(colors::text_primary()))
                        .child(title),
                )
                .child(
                    div()
                        .text_size(px(metrics.d(22.)))
                        .text_color(ink(colors::text_secondary()))
                        .child(detail),
                ),
        )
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

fn notice(text: String, metrics: &DisplayMetrics) -> impl IntoElement {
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
