//! The series whose new episodes come without being asked for.

use gpui::{Context, CursorStyle, SharedString, div, prelude::*, px, relative};

use super::ImportPage;
use crate::backend::follows::Followed;
use crate::i18n::tr;
use crate::ui::app_state::{ActiveModal, FollowOf};
use crate::ui::key_nav::KeyNav;
use crate::ui::theme::{DisplayMetrics, colors, lerp_hsla, radii};
use crate::ui::transitions;
use crate::ui::widgets::cover_image::cover_img;
use crate::ui::widgets::ellipsis_text::ellipsis;

impl ImportPage {
    pub(super) fn can_follow(&self) -> bool {
        self.followed.is_some() && self.can_search()
    }

    pub(super) fn follows(&self, series: u32) -> bool {
        self.followed.iter().flatten().any(|f| f.series == series)
    }

    pub(super) fn render_followed(&self, metrics: &DisplayMetrics, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let all = self.followed.as_deref().filter(|f| !f.is_empty())?;
        let rows: Vec<_> = all.iter().map(|f| self.render_followed_one(f, metrics, cx)).collect();
        Some(
            div()
                .mb(px(metrics.d(36.)))
                .child(
                    div()
                        .mb(px(metrics.d(20.)))
                        .text_size(px(metrics.d(36.)))
                        .line_height(relative(1.12))
                        .font_weight(gpui::FontWeight::BOLD)
                        .child(tr("Followed series")),
                )
                .children(rows),
        )
    }

    fn render_followed_one(&self, f: &Followed, metrics: &DisplayMetrics, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let id = SharedString::from(format!("import-followed-{}", f.series));
        let t = transitions::is_hover_animated(&id);
        let (hover, series, title) = (id.clone(), f.series, f.title.clone());
        div()
            .id(id)
            .mb(px(metrics.d(16.)))
            .p(px(metrics.d(16.)))
            .rounded(radii::pill())
            .bg(lerp_hsla(colors::ink_alpha(0.09), colors::accent(), t))
            .cursor(CursorStyle::PointingHand)
            .flex()
            .items_center()
            .gap(px(metrics.d(20.)))
            .on_point(move |on, window, cx| {
                transitions::set_target(&hover, if *on { 1.0 } else { 0.0 }, 140, window, cx);
            })
            .on_press(cx.listener(move |this, _, _, cx| {
                let modal = ActiveModal::Follow { of: FollowOf::Tmdb(series), title: title.clone() };
                this.app_state.update(cx, |s, cx| {
                    s.active_modal = Some(modal);
                    cx.notify();
                });
            }))
            .child(
                div()
                    .flex_shrink_0()
                    .w(px(metrics.d(64.)))
                    .h(px(metrics.d(96.)))
                    .rounded(radii::media_card())
                    .overflow_hidden()
                    .bg(colors::card_placeholder())
                    .when_some(f.poster.clone(), |d, url| d.child(cover_img(format!("import-followed-img-{series}"), url).rounded(radii::media_card()))),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .text_size(px(metrics.d(30.)))
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(lerp_hsla(colors::text_primary(), colors::on_accent(), t))
                            .child(ellipsis(f.title.clone())),
                    )
                    .child(
                        div()
                            .text_size(px(metrics.d(24.)))
                            .line_height(relative(1.35))
                            .text_color(lerp_hsla(colors::text_secondary(), colors::on_accent(), t))
                            .child(f.summary()),
                    ),
            )
    }
}
