//! Smaller copies of a film, episode, season or series that is already in the library.

use gpui::{Context, Entity, IntoElement, Window, div, prelude::*, relative};

use super::px;
use crate::backend::imports::{Estimate, ImportClient, VersionKind};
use crate::backend::jellyfin::user_facing_error;
use crate::i18n::{tr, trf};
use crate::ui::app_state::CrustyFinState;
use crate::ui::theme::{DisplayMetrics, colors, format_bytes, ft, radii};
use crate::ui::widgets::button::{On, button};
use crate::ui::widgets::switch::{card_detail, switch};

pub struct CopiesModal {
    app_state: Entity<CrustyFinState>,
    client: Option<ImportClient>,
    item_id: String,
    title: String,
    /// Whether this computer takes work from the server the title is on.
    here: bool,
    estimate: Option<Estimate>,
    versions: Vec<VersionKind>,
    on_pc: bool,
    sending: bool,
    error: Option<String>,
}

impl CopiesModal {
    pub fn new(
        app_state: Entity<CrustyFinState>,
        item_id: String,
        title: String,
        origin: Option<String>,
        cx: &mut Context<Self>,
    ) -> Self {
        let (session, main) = {
            let st = app_state.read(cx);
            (st.admin_session(origin.as_deref()), st.admin_session(None))
        };
        let client = session.as_ref().map(|s| ImportClient::new(&s.server_url, &s.token));
        let here = client.as_ref().zip(main).is_some_and(|(c, m)| c.is_for(&m.server_url, &m.token));
        let mut this = Self {
            app_state,
            client,
            item_id,
            title,
            here,
            estimate: None,
            versions: Vec::new(),
            on_pc: true,
            sending: false,
            error: None,
        };
        this.measure(cx);
        this
    }

    fn measure(&mut self, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone() else {
            self.error = Some(tr("Only the server's administrators can do this").to_string());
            return;
        };
        let item = self.item_id.clone();
        cx.spawn(async move |this, cx| {
            let res = crate::tokio_rt::run_tokio(async move { client.estimate_copies(&item).await }).await;
            let _ = this.update(cx, |this, cx| {
                match res {
                    Ok(e) if !e.available => {
                        this.error = Some(tr("This server doesn't make smaller versions").to_string());
                    }
                    Ok(e) if e.titles == 0 => {
                        this.error = Some(tr("The server didn't find the original file in its library").to_string());
                    }
                    Ok(e) => {
                        // The one most people come here for.
                        this.versions = e.versions.iter().filter(|v| v.skipped.is_none()).map(|v| v.kind).take(1).collect();
                        this.estimate = Some(e);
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

    /// This computer's card and how long it would take, when it can do any of it.
    fn on_pc_detail(&self, cx: &mut Context<Self>) -> Option<String> {
        let estimate = self.estimate.as_ref().filter(|e| e.pc && self.here)?;
        let seconds: f64 = estimate.versions.iter().filter(|v| self.versions.contains(&v.kind)).map(|v| v.duration).sum();
        if seconds <= 0.0 {
            return None;
        }
        let card = self.app_state.update(cx, |s, cx| s.conversion_card(cx))?;
        Some(card_detail(&card, Some(seconds)))
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone().filter(|_| !self.sending && !self.versions.is_empty()) else {
            return;
        };
        self.sending = true;
        self.error = None;
        cx.notify();
        let on_pc = self.on_pc && self.on_pc_detail(cx).is_some();
        let (item, versions, here) = (self.item_id.clone(), self.versions.clone(), self.here);
        cx.spawn(async move |this, cx| {
            let res = crate::tokio_rt::run_tokio(async move { client.add_copies(&item, &versions, on_pc).await }).await;
            let _ = this.update(cx, |this, cx| {
                this.sending = false;
                match res {
                    Ok(added) => {
                        let text = if added == 0 {
                            tr("These copies are already in the line")
                        } else {
                            tr("In the line. Follow it under Import.")
                        };
                        this.app_state.update(cx, |s, cx| {
                            s.show_toast(text, false, cx);
                            if here {
                                s.follow_new_copies(cx);
                            }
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

impl Render for CopiesModal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let vp = window.viewport_size();
        let (metrics, _) =
            DisplayMetrics::for_page(vp.width.into(), vp.height.into(), &self.app_state.read(cx).home_prefs);
        let estimate = self.estimate.clone().unwrap_or_default();
        let many = estimate.titles > 1;
        let on_pc = self.on_pc_detail(cx);
        let gap = gpui::px(metrics.d(16.));
        let choices = estimate.versions.iter().map(|v| {
            let kind = v.kind;
            let on = self.versions.contains(&kind);
            let id = match kind {
                VersionKind::P720 => "copies-720p",
                VersionKind::P1080 => "copies-1080p",
            };
            let size = format_bytes(Some(v.size.unwrap_or_default().min(i64::MAX as u64) as i64));
            let detail = match &v.skipped {
                Some(why) => trf("Won't be made: {}", &[why]),
                None if many => trf("{} of {} episodes, up to {} more", &[&v.count, &estimate.titles, &size]),
                None => trf("Up to {} more", &[&size]),
            };
            let possible = v.skipped.is_none();
            div().flex().when(!possible, |d| d.opacity(0.5)).child(switch(
                id,
                on,
                kind.label(),
                detail,
                &metrics,
                cx.listener(move |this, _, _, cx| {
                    if on {
                        this.versions.retain(|k| *k != kind);
                    } else if possible {
                        this.versions.push(kind);
                    }
                    cx.notify();
                }),
            ))
        });
        let choices: Vec<_> = choices.collect();
        let ready = !self.versions.is_empty() && !self.sending;
        let (make, cancel) = (cx.entity(), cx.entity());
        super::modal_backdrop("copies-backdrop").items_center().p(px(24.)).child(
            div()
                .id("copies-panel")
                .w(px(600.))
                .max_w_full()
                .p(px(28.))
                .rounded(radii::modal())
                .bg(colors::modal_media_info())
                .border_1()
                .border_color(colors::border_subtle())
                .shadow_2xl()
                .child(
                    div()
                        .text_size(px(ft(22.)))
                        .line_height(relative(1.2))
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(colors::text_primary())
                        .child(tr("Make smaller copies")),
                )
                .child(
                    div()
                        .mt(px(6.))
                        .mb(px(20.))
                        .text_size(px(ft(15.)))
                        .line_height(relative(1.45))
                        .text_color(colors::text_secondary())
                        .child(trf("{}. The original stays as it is.", &[&self.title])),
                )
                .when(self.estimate.is_none() && self.error.is_none(), |d| {
                    d.child(
                        div()
                            .text_size(px(ft(15.)))
                            .text_color(colors::text_secondary())
                            .child(tr("Measuring the video…")),
                    )
                })
                .when_some(self.error.clone(), |d, e| {
                    d.child(
                        div()
                            .mb(px(12.))
                            .text_size(px(ft(15.)))
                            .line_height(relative(1.45))
                            .text_color(colors::red_light())
                            .child(e),
                    )
                })
                .child(
                    div().flex().flex_col().gap(gap).children(choices).when_some(on_pc, |d, detail| {
                        d.child(div().flex().child(switch(
                            "copies-on-pc",
                            self.on_pc,
                            tr("Convert on this computer"),
                            detail,
                            &metrics,
                            cx.listener(|this, _, _, cx| {
                                this.on_pc = !this.on_pc;
                                cx.notify();
                            }),
                        )))
                    }),
                )
                .child(
                    div()
                        .mt(px(22.))
                        .flex()
                        .gap(px(12.))
                        .when(self.estimate.is_some(), |d| {
                            d.child(div().when(!ready, |d| d.opacity(0.5)).child(button(
                                "copies-make",
                                None,
                                tr("Make copies"),
                                On::Page,
                                true,
                                &metrics,
                                move |_, _, cx| make.update(cx, |m, cx| m.submit(cx)),
                            )))
                        })
                        .child(button("copies-cancel", None, tr("Cancel"), On::Page, false, &metrics, move |_, _, cx| {
                            cancel.update(cx, |m, cx| m.close(cx))
                        })),
                ),
        )
    }
}
