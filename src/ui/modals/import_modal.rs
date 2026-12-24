//! Adds a film or an episode to the server from a link, and follows the server's downloads.

use std::collections::HashSet;
use std::time::Duration;

use gpui::{
    Context, CursorStyle, Entity, IntoElement, SharedString, Subscription, Window, div, prelude::*, px,
    relative,
};

use crate::backend::imports::{ImportClient, ImportJob, ImportMedia, ImportStatus, guess_from_link};
use crate::backend::jellyfin::user_facing_error;
use crate::i18n::{tr, trf};
use crate::ui::app_state::CrustyFinState;
use crate::ui::icons::{IconName, icon};
use crate::ui::theme::{colors, format_bytes, ft, radii};
use crate::ui::widgets::ellipsis_text::ellipsis;
use crate::ui::widgets::text_input::{TextInput, TextInputEvent};

pub struct ImportModal {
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
    jobs: Vec<ImportJob>,
    /// Imports seen under way, to announce when they finish.
    running: HashSet<String>,
    loading: bool,
    fetching: bool,
    sending: bool,
    list_error: Option<String>,
    form_error: Option<String>,
    _subs: Vec<Subscription>,
}

impl ImportModal {
    pub fn new(app_state: Entity<CrustyFinState>, cx: &mut Context<Self>) -> Self {
        let link = cx.new(|cx| TextInput::new(cx).with_placeholder("https://"));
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
            jobs: Vec::new(),
            running: HashSet::new(),
            loading: true,
            fetching: false,
            sending: false,
            list_error: None,
            form_error: None,
            _subs: subs,
        };
        this.refresh(cx);

        // Follow downloads closely, and look in now and then otherwise, while the dialog is open.
        cx.spawn(async move |weak, cx| {
            let mut ticks = 0u32;
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                ticks += 1;
                let open = weak.update(cx, |this, cx| {
                    if !this.running.is_empty() || ticks.is_multiple_of(5) {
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

    pub fn focus_initial(&self, window: &mut Window, cx: &gpui::App) {
        self.link.read(cx).focus(window);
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
        cx.spawn(async move |this, cx| {
            let res = crate::tokio_rt::run_tokio(async move { client.add(&link, &media).await }).await;
            let _ = this.update(cx, |this, cx| {
                this.sending = false;
                match res {
                    Ok(()) => this.after_adding(cx),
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
        for job in &jobs {
            if job.status == ImportStatus::Done && self.running.contains(&job.id) {
                let text = trf("{} was added to the library", &[&job.media.label()]);
                self.app_state.update(cx, |st, cx| st.show_toast(text, false, cx));
            }
        }
        self.running = jobs.iter().filter(|j| !j.status.is_finished()).map(|j| j.id.clone()).collect();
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

    fn render_form(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let kind = |id: &'static str, label: &'static str, ic: IconName, episode: bool, cx: &mut Context<Self>| {
            let active = self.is_episode == episode;
            let color = if active { colors::on_accent() } else { colors::text_muted() };
            div()
                .id(id)
                .cursor(CursorStyle::PointingHand)
                .px(px(12.))
                .py(px(5.))
                .rounded(radii::pill())
                .when(active, |d| d.bg(colors::accent()))
                .flex()
                .items_center()
                .gap(px(6.))
                .text_size(px(ft(12.)))
                .font_weight(gpui::FontWeight::BOLD)
                .text_color(color)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.is_episode = episode;
                    this.form_error = None;
                    cx.notify();
                }))
                .child(icon(ic, 13., color))
                .child(label)
        };
        let kinds = div()
            .flex()
            .gap(px(6.))
            .child(kind("import-movie", tr("Movie"), IconName::Film, false, cx))
            .child(kind("import-episode", tr("Episode"), IconName::Tv, true, cx));

        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(kinds)
            .child(field(tr("Link to the video file"), &self.link))
            .child(
                div()
                    .flex()
                    .gap(px(10.))
                    .child(div().flex_1().min_w(px(0.)).child(field(tr("Title"), &self.title)))
                    .child(div().w(px(84.)).child(field(tr("Year"), &self.year)))
                    .when(self.is_episode, |row| {
                        row.child(div().w(px(84.)).child(field(tr("Season"), &self.season)))
                            .child(div().w(px(84.)).child(field(tr("Episode"), &self.episode)))
                    }),
            )
            .when_some(self.form_error.clone(), |form, e| form.child(notice(e)))
            .child(
                div().flex().justify_end().child(
                    div()
                        .id("import-submit")
                        .cursor(CursorStyle::PointingHand)
                        .h(px(36.))
                        .px(px(18.))
                        .rounded(radii::pill())
                        .bg(colors::accent())
                        .hover(|s| s.bg(colors::accent_hover()))
                        .when(self.sending, |d| d.opacity(0.6))
                        .flex()
                        .items_center()
                        .gap(px(7.))
                        .text_size(px(ft(12.5)))
                        .font_weight(gpui::FontWeight::EXTRA_BOLD)
                        .text_color(colors::on_accent())
                        .on_click(cx.listener(|this, _, _, cx| this.submit(cx)))
                        .child(icon(IconName::CloudDownload, 14., colors::on_accent()))
                        .child(tr("Import")),
                ),
            )
    }

    fn render_job(&self, job: &ImportJob, cx: &mut Context<Self>) -> impl IntoElement {
        let (label, color) = match job.status {
            ImportStatus::Queued => (tr("Waiting in line"), colors::text_muted()),
            ImportStatus::WaitingSpace => (tr("Waiting for disk space"), colors::amber_light()),
            ImportStatus::Downloading => (tr("Downloading"), colors::accent()),
            ImportStatus::Processing => (tr("Saving to the library"), colors::accent()),
            ImportStatus::Done => (tr("In the library"), colors::emerald_light()),
            ImportStatus::Failed => (tr("Failed"), colors::red_light()),
            ImportStatus::Cancelled => (tr("Canceled"), colors::text_muted()),
            ImportStatus::Unknown => (tr("Unknown"), colors::text_muted()),
        };
        let downloading = job.status == ImportStatus::Downloading;
        let size = |n: u64| format_bytes(Some(n.min(i64::MAX as u64) as i64));
        let detail = match (downloading, job.progress()) {
            (true, Some(p)) => Some(format!(
                "{}% · {} / {}",
                (p * 100.0).floor(),
                size(job.downloaded),
                size(job.total.unwrap_or_default())
            )),
            (true, None) => Some(size(job.downloaded)),
            _ if job.status == ImportStatus::Done => Some(size(job.downloaded)),
            _ => None,
        };
        let id = job.id.clone();

        div()
            .p(px(12.))
            .rounded(radii::control())
            .bg(colors::pill_surface())
            .border_1()
            .border_color(colors::border_faint())
            .flex()
            .flex_col()
            .gap(px(7.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .truncate()
                            .text_size(px(ft(13.)))
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(colors::text_primary())
                            .child(ellipsis(job.media.label())),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_size(px(ft(11.5)))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(color)
                            .child(label),
                    )
                    // The server refuses to stop a file it is already putting in place.
                    .when(job.status != ImportStatus::Processing, |row| {
                        row.child(
                            div()
                                .id(SharedString::from(format!("import-remove-{id}")))
                                .flex_shrink_0()
                                .cursor(CursorStyle::PointingHand)
                                .size(px(24.))
                                .rounded(radii::pill())
                                .hover(|s| s.bg(colors::pill_hover()))
                                .flex()
                                .items_center()
                                .justify_center()
                                .on_click(cx.listener(move |this, _, _, cx| this.remove(id.clone(), cx)))
                                .child(icon(IconName::X, 13., colors::text_secondary())),
                        )
                    }),
            )
            .when(downloading, |card| {
                card.child(
                    div().h(px(4.)).w_full().rounded(radii::pill()).bg(colors::ink_alpha(0.1)).child(
                        div()
                            .h_full()
                            .w(relative(job.progress().unwrap_or(0.0)))
                            .rounded(radii::pill())
                            .bg(colors::accent()),
                    ),
                )
            })
            .when_some(detail, |card, d| {
                card.child(div().text_size(px(ft(11.))).text_color(colors::text_muted()).child(d))
            })
            .when_some(job.error.clone(), |card, e| {
                card.child(div().text_size(px(ft(11.5))).text_color(colors::text_subtle()).child(e))
            })
    }

    fn render_jobs(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let empty = if self.loading { tr("Loading…") } else { tr("Nothing imported yet") };
        let quiet = self.jobs.is_empty() && self.list_error.is_none();
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .when_some(self.list_error.clone(), |list, e| list.child(notice(e)))
            .when(quiet, |list| {
                list.child(div().text_size(px(ft(12.))).text_color(colors::text_muted()).child(empty))
            })
            .children(self.jobs.iter().map(|job| self.render_job(job, cx).into_any_element()).collect::<Vec<_>>())
    }
}

impl Render for ImportModal {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        super::modal_backdrop("import-backdrop").items_center().p(px(24.)).child(
            div()
                .id("import-panel")
                .w(px(620.))
                .max_w_full()
                .max_h_full()
                .rounded(radii::modal())
                .bg(colors::surface())
                .border_1()
                .border_color(colors::border_subtle())
                .shadow_2xl()
                .overflow_hidden()
                .flex()
                .flex_col()
                .child(
                    div()
                        .px(px(24.))
                        .py(px(16.))
                        .border_b_1()
                        .border_color(colors::border_faint())
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .child(icon(IconName::CloudDownload, 18., colors::accent()))
                        .child(
                            div()
                                .flex_1()
                                .text_size(px(ft(17.)))
                                .font_weight(gpui::FontWeight::BLACK)
                                .text_color(colors::text_primary())
                                .child(tr("Import to the server")),
                        )
                        .child(
                            div()
                                .id("import-close")
                                .cursor(CursorStyle::PointingHand)
                                .size(px(34.))
                                .rounded(radii::pill())
                                .bg(colors::pill_surface())
                                .border_1()
                                .border_color(colors::border_subtle())
                                .hover(|s| s.bg(colors::pill_hover()))
                                .flex()
                                .items_center()
                                .justify_center()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.app_state.update(cx, |s, cx| {
                                        s.active_modal = None;
                                        cx.notify();
                                    });
                                }))
                                .child(icon(IconName::X, 15., colors::text_secondary())),
                        ),
                )
                .child(
                    div()
                        .id("import-body")
                        .flex_1()
                        .min_h(px(0.))
                        .overflow_y_scroll()
                        .p(px(24.))
                        .flex()
                        .flex_col()
                        .gap(px(20.))
                        .child(self.render_form(cx))
                        .child(div().h(px(1.)).flex_shrink_0().bg(colors::border_faint()))
                        .child(self.render_jobs(cx)),
                ),
        )
    }
}

fn field(label: &'static str, input: &Entity<TextInput>) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap(px(5.))
        .child(
            div()
                .text_size(px(ft(11.5)))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(colors::text_secondary())
                .child(label),
        )
        .child(
            div()
                .h(px(36.))
                .px(px(11.))
                .rounded(radii::control())
                .bg(colors::modal_wizard())
                .border_1()
                .border_color(colors::border_subtle())
                .flex()
                .items_center()
                .child(div().flex_1().min_w(px(0.)).h_full().flex().items_center().child(input.clone())),
        )
}

fn notice(text: String) -> impl IntoElement {
    div()
        .px(px(12.))
        .py(px(8.))
        .rounded(radii::control())
        .bg(colors::red_tint())
        .border_1()
        .border_color(colors::red_border())
        .text_size(px(ft(12.)))
        .text_color(colors::red_light())
        .child(text)
}
