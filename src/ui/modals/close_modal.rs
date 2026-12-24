//! Asks before the app closes on a conversion or on files being sent.

use std::time::Duration;

use gpui::{Context, Entity, IntoElement, Window, div, prelude::*, relative};

use super::px;
use crate::i18n::tr;
use crate::ui::app_state::CrustyFinState;
use crate::ui::theme::{DisplayMetrics, colors, ft, radii};
use crate::ui::widgets::button::{On, button};

pub struct CloseModal {
    app_state: Entity<CrustyFinState>,
    closing: bool,
}

impl CloseModal {
    pub fn new(app_state: Entity<CrustyFinState>) -> Self {
        Self { app_state, closing: false }
    }

    fn stay(&mut self, cx: &mut Context<Self>) {
        if self.closing {
            return;
        }
        self.app_state.update(cx, |s, cx| {
            s.active_modal = None;
            cx.notify();
        });
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.closing, true) {
            return;
        }
        cx.notify();
        self.app_state.update(cx, |s, _| s.stop_converting_to_close());
        let state = self.app_state.clone();
        window
            .spawn(cx, async move |cx| {
                // Long enough to hand the work back, so the server doesn't wait for this computer.
                for _ in 0..40 {
                    if !state.read_with(cx, |s, _| s.is_busy()).unwrap_or(false) {
                        break;
                    }
                    cx.background_executor().timer(Duration::from_millis(100)).await;
                }
                let _ = cx.update(|window, cx| crate::ui::app_view::close_main_window(&state, window, cx));
            })
            .detach();
    }
}

impl Render for CloseModal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let vp = window.viewport_size();
        let (metrics, _) =
            DisplayMetrics::for_page(vp.width.into(), vp.height.into(), &self.app_state.read(cx).home_prefs);
        let converting = self.app_state.read(cx).is_converting();
        let (stay, close) = (cx.entity(), cx.entity());
        super::modal_backdrop("close-backdrop").items_center().p(px(24.)).child(
            div()
                .id("close-panel")
                .w(px(580.))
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
                        .child(if converting { tr("A conversion is under way") } else { tr("Files are being sent to the server") }),
                )
                .child(
                    div()
                        .mt(px(10.))
                        .mb(px(24.))
                        .text_size(px(ft(15.)))
                        .line_height(relative(1.45))
                        .text_color(colors::text_secondary())
                        .child(if converting {
                            tr("Closing Autoflix stops it, and it starts over the next time you open the app. If that takes more than half an hour, the server makes the copy itself.")
                        } else {
                            tr("Closing Autoflix pauses them. They go on from the same point the next time you open the app, within a day.")
                        }),
                )
                .child(
                    div()
                        .flex()
                        .gap(px(12.))
                        .when(self.closing, |d| d.opacity(0.6))
                        .child(button("close-stay", None, if converting { tr("Keep converting") } else { tr("Keep sending") }, On::Page, true, &metrics, move |_, _, cx| {
                            stay.update(cx, |m, cx| m.stay(cx))
                        }))
                        .child(button(
                            "close-anyway",
                            None,
                            if self.closing { tr("Closing…") } else { tr("Stop and close") },
                            On::Page,
                            false,
                            &metrics,
                            move |_, window, cx| close.update(cx, |m, cx| m.close(window, cx)),
                        )),
                ),
        )
    }
}
