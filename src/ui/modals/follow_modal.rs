//! Has the server bring the new episodes of a series on its own, and shows how that is going.

use std::time::Duration;

use gpui::{Context, Entity, IntoElement, Window, div, prelude::*, relative};

use super::px;
use crate::backend::follows::{Choice, Followed, Start, State, Voice};
use crate::backend::imports::{ImportClient, VersionKind};
use crate::backend::jellyfin::user_facing_error;
use crate::i18n::tr;
use crate::ui::app_state::{CrustyFinState, FollowOf};
use crate::ui::icons::IconName;
use crate::ui::theme::{DisplayMetrics, colors, ft, radii};
use crate::ui::widgets::button::{On, button, chip};
use crate::ui::widgets::ellipsis_text::ellipsis;

pub struct FollowModal {
    app_state: Entity<CrustyFinState>,
    client: Option<ImportClient>,
    title: String,
    /// Its number on TMDB, once known.
    series: Option<u32>,
    /// What the server says of it; nothing when it isn't followed.
    followed: Option<Followed>,
    choice: Choice,
    /// The user changed something in `choice`.
    touched: bool,
    loading: bool,
    busy: bool,
    error: Option<String>,
}

impl FollowModal {
    pub fn new(app_state: Entity<CrustyFinState>, of: FollowOf, title: String, cx: &mut Context<Self>) -> Self {
        // Imports go to the main server.
        let session = app_state.read(cx).admin_session(None);
        let client = session.map(|s| ImportClient::new(&s.server_url, &s.token));
        let error = client.is_none().then(|| tr("Only the server's administrators can do this").to_string());
        let mut this = Self {
            app_state,
            client,
            title,
            series: None,
            followed: None,
            choice: Choice::default(),
            touched: false,
            loading: error.is_none(),
            busy: false,
            error,
        };
        match of {
            FollowOf::Tmdb(id) => {
                this.series = Some(id);
                this.load(cx);
            }
            FollowOf::Item(item) => this.identify(item, cx),
        }
        cx.spawn(async move |weak, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(3)).await;
                if weak.update(cx, |this, cx| if this.followed.is_some() { this.load(cx) }).is_err() {
                    break;
                }
            }
        })
        .detach();
        this
    }

    fn identify(&mut self, item: String, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone() else { return };
        cx.spawn(async move |this, cx| {
            let res = crate::tokio_rt::run_tokio(async move { client.series_of(&item).await }).await;
            let _ = this.update(cx, |this, cx| {
                match res {
                    Ok(id) => {
                        this.series = Some(id);
                        this.load(cx);
                    }
                    Err(e) => (this.loading, this.error) = (false, Some(user_facing_error(&e))),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        let (Some(client), Some(series)) = (self.client.clone(), self.series) else { return };
        cx.spawn(async move |this, cx| {
            let res = crate::tokio_rt::run_tokio(async move { client.followed().await }).await;
            let _ = this.update(cx, |this, cx| {
                this.loading = false;
                match res {
                    Ok(Some(all)) => {
                        this.followed = all.into_iter().find(|f| f.series == series);
                        if let Some(f) = this.followed.as_ref().filter(|_| !this.touched && !this.busy) {
                            this.choice = f.choice.clone();
                        }
                    }
                    Ok(None) => this.error = Some(tr("This server can't follow series yet").to_string()),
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

    fn change(&mut self, f: impl FnOnce(&mut Choice), cx: &mut Context<Self>) {
        f(&mut self.choice);
        self.touched = self.followed.as_ref().is_none_or(|f| f.choice != self.choice);
        cx.notify();
    }

    fn act(&mut self, what: Act, cx: &mut Context<Self>) {
        let (Some(client), Some(series), false) = (self.client.clone(), self.series, self.busy) else { return };
        self.busy = true;
        self.error = None;
        cx.notify();
        let choice = self.choice.clone();
        cx.spawn(async move |this, cx| {
            let res = crate::tokio_rt::run_tokio(async move {
                match what {
                    Act::Follow => client.follow(series, &choice).await,
                    Act::Stop => client.unfollow(series).await,
                    Act::Search => client.search_followed(series).await,
                }
            })
            .await;
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                match res {
                    Ok(()) => {
                        this.touched = false;
                        let text = match what {
                            Act::Follow => tr("Following. New episodes come on their own."),
                            Act::Stop => tr("No longer following. What is on its way still arrives."),
                            Act::Search => tr("Looking again"),
                        };
                        this.app_state.update(cx, |s, cx| s.show_toast(text, false, cx));
                        if what == Act::Stop {
                            return this.close(cx);
                        }
                        this.load(cx);
                    }
                    Err(e) => this.error = Some(user_facing_error(&e)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// A question and its answers, one of them lit.
    fn row<T: Copy + PartialEq + 'static>(
        &self,
        label: &'static str,
        options: &[(&'static str, T, &'static str)],
        lit: impl Fn(&Choice, T) -> bool,
        set: fn(&mut Choice, T),
        metrics: &DisplayMetrics,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let chips = options.iter().map(|&(id, value, text)| {
            let this = cx.entity();
            chip(id, lit(&self.choice, value), None, text, metrics, move |cx| this.update(cx, |m, cx| m.change(|c| set(c, value), cx)))
        });
        let chips: Vec<_> = chips.collect();
        div()
            .mb(px(14.))
            .child(div().mb(px(4.)).text_size(px(ft(14.))).text_color(colors::text_secondary()).child(label))
            .child(div().flex().flex_wrap().gap(px(8.)).children(chips))
    }

    fn render_episodes(&self) -> Option<gpui::AnyElement> {
        let f = self.followed.as_ref()?;
        let rows = f.episodes.iter().map(|e| {
            let color = match e.state {
                State::OnTheWay => colors::accent(),
                _ => colors::text_secondary(),
            };
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(12.))
                .py(px(4.))
                .text_size(px(ft(15.)))
                .child(div().min_w_0().flex_1().truncate().child(ellipsis(e.label())))
                .child(div().flex_shrink_0().text_color(color).child(e.state_label(f.choice.voice)))
        });
        Some(
            div()
                .mt(px(8.))
                .mb(px(4.))
                .child(div().mb(px(6.)).text_size(px(ft(15.))).font_weight(gpui::FontWeight::SEMIBOLD).child(f.summary()))
                .child(div().id("follow-episodes").max_h(px(170.)).overflow_y_scroll().pr(px(8.)).children(rows))
                .into_any_element(),
        )
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Act {
    Follow,
    Stop,
    Search,
}

impl Render for FollowModal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let vp = window.viewport_size();
        let (metrics, _) = DisplayMetrics::for_page(vp.width.into(), vp.height.into(), &self.app_state.read(cx).home_prefs);
        let known = self.series.is_some() && !self.loading;
        let following = self.followed.is_some();
        let choices = known.then(|| {
            div()
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_x(px(48.))
                        .child(self.row(
                                tr("Audio"),
                                &[("follow-dubbed", Voice::Portuguese, tr("Dubbed")), ("follow-original", Voice::Original, tr("Subtitled"))],
                                |c, v| c.voice == v,
                                |c, v| c.voice = v,
                                &metrics,
                                cx,
                            ))
                            .child(self.row(
                                tr("Quality"),
                                &[("follow-1080", 1080, "1080p"), ("follow-720", 720, "720p")],
                                |c, v| c.quality == v,
                                |c, v| c.quality = v,
                                &metrics,
                                cx,
                            )),
                )
                .child(self.row(
                    tr("Starting from"),
                    &[
                        ("follow-next", Start::Next, tr("The next episodes")),
                        ("follow-season", Start::Season, tr("The current season")),
                        ("follow-all", Start::All, tr("Everything missing")),
                    ],
                    |c, v| c.start == v,
                    |c, v| c.start = v,
                    &metrics,
                    cx,
                ))
                .child(self.row(
                    tr("Also keep a smaller version"),
                    &[("follow-copy-720", VersionKind::P720, VersionKind::P720.label()), ("follow-copy-1080", VersionKind::P1080, VersionKind::P1080.label())],
                    |c, v| c.versions.contains(&v),
                    |c, v| match c.versions.iter().position(|k| *k == v) {
                        Some(at) => {
                            c.versions.remove(at);
                        }
                        None => c.versions.push(v),
                    },
                    &metrics,
                    cx,
                ))
        });
        let act = |id: &'static str, ic: Option<IconName>, label: &'static str, first: bool, what: Act, cx: &mut Context<Self>| {
            let this = cx.entity();
            button(id, ic, label, On::Page, first, &metrics, move |_, _, cx| this.update(cx, |m, cx| m.act(what, cx)))
        };
        let buttons = div()
            .mt(px(20.))
            .flex()
            .flex_wrap()
            .gap(px(12.))
            .when(self.busy, |d| d.opacity(0.6))
            .when(known && !following, |d| d.child(act("follow-start", Some(IconName::Tv), tr("Follow"), true, Act::Follow, cx)))
            .when(known && following && self.touched, |d| d.child(act("follow-save", None, tr("Save"), true, Act::Follow, cx)))
            .when(known && following && !self.touched, |d| d.child(act("follow-search", Some(IconName::Search), tr("Look now"), false, Act::Search, cx)))
            .when(known && following, |d| d.child(act("follow-stop", None, tr("Stop following"), false, Act::Stop, cx)));
        let close = cx.entity();
        let buttons = buttons.child(button("follow-close", None, tr("Close"), On::Page, false, &metrics, move |_, _, cx| close.update(cx, |m, cx| m.close(cx))));
        super::modal_backdrop("follow-backdrop").items_center().p(px(24.)).child(
            div()
                .id("follow-panel")
                .w(px(740.))
                .max_w_full()
                .max_h_full()
                .overflow_y_scroll()
                .p(px(28.))
                .rounded(radii::modal())
                .bg(colors::modal_media_info())
                .border_1()
                .border_color(colors::border_subtle())
                .shadow_2xl()
                .text_color(colors::text_primary())
                .child(div().text_size(px(ft(22.))).line_height(relative(1.2)).font_weight(gpui::FontWeight::BOLD).child(tr("Follow series")))
                .child(
                    div()
                        .mt(px(6.))
                        .mb(px(18.))
                        .text_size(px(ft(15.)))
                        .line_height(relative(1.45))
                        .text_color(colors::text_secondary())
                        .child(self.title.clone())
                        .when(!following, |d| d.child(tr("The server looks for each episode and adds it to the library, with this computer off too."))),
                )
                .when(self.loading, |d| d.child(div().text_size(px(ft(15.))).text_color(colors::text_secondary()).child(tr("Loading…"))))
                .children(choices)
                .children(self.render_episodes())
                .when_some(self.error.clone(), |d, e| {
                    d.child(div().mt(px(12.)).text_size(px(ft(15.))).line_height(relative(1.45)).text_color(colors::red_light()).child(e))
                })
                .child(buttons),
        )
    }
}
