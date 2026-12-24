//! Chosen subtitle files, one line each, and what they are.

use std::rc::Rc;

use gpui::{App, IntoElement, div, prelude::*, px, relative};

use crate::backend::languages::language_name;
use crate::backend::subtitles::{LANGUAGES, SubtitleFile};
use crate::i18n::tr;
use crate::ui::theme::{DisplayMetrics, colors};
use crate::ui::widgets::button::chip;
use crate::ui::widgets::ellipsis_text::ellipsis;

/// What was changed for every file at once.
#[derive(Clone, Copy)]
pub enum Pick {
    Language(&'static str),
    Forced(bool),
    Sdh(bool),
    Clear,
}

impl Pick {
    pub fn apply(self, all: &mut Vec<SubtitleFile>) {
        match self {
            Self::Language(l) => all.iter_mut().for_each(|s| s.language = l.to_string()),
            Self::Forced(on) => all.iter_mut().for_each(|s| s.forced = on),
            Self::Sdh(on) => all.iter_mut().for_each(|s| s.sdh = on),
            Self::Clear => all.clear(),
        }
    }
}

/// "Portuguese, forced".
pub fn describe(language: Option<&str>, forced: bool, sdh: bool) -> String {
    let mut text = language.map_or_else(|| tr("Unknown").to_string(), language_name);
    if forced {
        text = format!("{text}, {}", tr("foreign lines only"));
    }
    if sdh {
        text = format!("{text}, {}", tr("for the deaf"));
    }
    text
}

/// `note` says where each one goes, or what is wrong with it.
pub fn subtitle_picks(
    all: &[SubtitleFile],
    note: impl Fn(&SubtitleFile) -> Option<(String, bool)>,
    metrics: &DisplayMetrics,
    on_pick: Rc<dyn Fn(Pick, &mut App)>,
) -> impl IntoElement {
    let choose = |id: String, lit: bool, label: String, pick: Pick| {
        let on_pick = on_pick.clone();
        chip(id, lit, None, label, metrics, move |cx| on_pick(pick, cx))
    };
    let every = |f: fn(&SubtitleFile) -> bool| !all.is_empty() && all.iter().all(f);
    let (forced, sdh) = (every(|s| s.forced), every(|s| s.sdh));
    let rows = all.iter().map(|s| {
        let note = note(s);
        div()
            .py(px(metrics.d(5.)))
            .text_size(px(metrics.d(24.)))
            .line_height(relative(1.35))
            .child(div().truncate().child(ellipsis(s.name())))
            .child(
                div()
                    .flex()
                    .gap(px(metrics.d(14.)))
                    .text_color(colors::text_secondary())
                    .child(describe(Some(&s.language), s.forced, s.sdh))
                    .when_some(note, |d, (text, bad)| {
                        d.child(div().when(bad, |d| d.text_color(colors::red_light())).child(text))
                    }),
            )
    });
    div()
        .child(
            div()
                .id("subtitle-picks")
                .max_h(px(metrics.d(300.)))
                .overflow_y_scroll()
                .children(rows),
        )
        .child(
            div()
                .mt(px(metrics.d(12.)))
                .flex()
                .flex_wrap()
                .gap(px(metrics.d(8.)))
                .children(LANGUAGES.map(|(code, _)| {
                    let lit = !all.is_empty() && all.iter().all(|s| s.language == code);
                    choose(format!("subtitle-{code}"), lit, language_name(code), Pick::Language(code))
                }))
                .child(choose("subtitle-forced".into(), forced, tr("Foreign lines only").to_string(), Pick::Forced(!forced)))
                .child(choose("subtitle-sdh".into(), sdh, tr("For the deaf").to_string(), Pick::Sdh(!sdh)))
                .child(choose("subtitle-clear".into(), false, tr("Clear").to_string(), Pick::Clear)),
        )
}
