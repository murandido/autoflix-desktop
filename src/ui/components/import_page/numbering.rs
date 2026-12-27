//! Anime files often count in another way than TMDB. Works out what the numbers mean, and lets the user say it.

use gpui::{Context, IntoElement, Window, div, prelude::*, px, relative};

use super::{ImportPage, field};
use crate::backend::jellyfin::user_facing_error;
use crate::backend::titles::{FileNumber, Numbering, TitleDetails, TitleKind};
use crate::i18n::{tr, trf};
use crate::ui::icons::IconName;
use crate::ui::theme::{DisplayMetrics, colors};
use crate::ui::widgets::button::{On, button, chip};

/// How the files being imported count.
#[derive(Default)]
pub(super) struct Count {
    pub(super) how: Numbering,
    /// The released season they are from, by its AniList id.
    pub(super) part: Option<u32>,
    /// The user said so, rather than the file's name.
    by_hand: bool,
    /// The place of `part` is being corrected.
    fixing: bool,
    /// All of them are specials.
    special: bool,
    /// How far from the first special the ones being imported start.
    offset: Option<i32>,
    every_special: bool,
}

/// How many specials to list before asking.
const LISTED: usize = 8;

impl ImportPage {
    pub(super) fn series_details(&self) -> Option<&TitleDetails> {
        let chosen = self.finder.chosen.as_ref().filter(|c| c.title.kind == TitleKind::Series)?;
        chosen.details.as_ref().filter(|_| self.is_episode)
    }

    /// A series was chosen and how it is divided isn't known yet.
    pub(super) fn seasons_pending(&self) -> bool {
        self.finder.chosen.as_ref().is_some_and(|c| c.pending && c.title.kind == TitleKind::Series)
    }

    /// The season is only asked for when the files are numbered as the library is.
    pub(super) fn asks_season(&self) -> bool {
        self.finder.count.how == Numbering::Tmdb && !self.finder.count.special
    }

    /// The form can move on to the next episode by itself.
    pub(super) fn counts_up(&self) -> bool {
        !self.finder.count.special
    }

    pub(super) fn typed_number(&self, cx: &Context<Self>) -> Option<FileNumber> {
        let number = |i: &gpui::Entity<super::TextInput>| i.read(cx).text().trim().parse::<u16>().ok();
        // The specials in the form are always by TMDB's number.
        let special = self.finder.count.special;
        let season = if special { Some(0) } else { number(&self.season).filter(|_| self.asks_season()) };
        Some(FileNumber { season, episode: number(&self.episode)?, special })
    }

    /// Where the library keeps a file with these numbers.
    pub(super) fn placed(&self, file: FileNumber) -> Option<(u16, u16)> {
        let count = &self.finder.count;
        if count.special || file.special {
            return file.as_special(count.offset);
        }
        match self.series_details() {
            Some(d) => d.place(count.how, file, count.part),
            None => file.season.map(|s| (s, file.episode)),
        }
    }

    /// Why `placed` had no answer.
    pub(super) fn unplaced(&self) -> &'static str {
        if self.finder.count.special || self.picked.iter().any(|p| p.number.special && self.placed(p.number).is_none()) {
            return tr("Choose which special it is");
        }
        match self.finder.count.how {
            Numbering::Aired => tr("Choose which season the files are from"),
            Numbering::Tmdb if !self.picked.is_empty() => tr("These names don't say the season. Look for the series by its title and choose it."),
            Numbering::Tmdb => tr("Enter the season and episode numbers"),
            Numbering::Running => tr("Enter the episode number"),
        }
    }

    /// "S01E33", or only what the name says while the season isn't known.
    pub(super) fn number_label(&self, file: FileNumber) -> String {
        match self.placed(file).or(file.season.map(|s| (s, file.episode))) {
            Some((s, e)) => format!("S{s:02}E{e:02}"),
            None => format!("{:02}", file.episode),
        }
    }

    fn special_name(&self, (season, number): (u16, u16)) -> Option<&str> {
        let d = self.series_details().filter(|_| season == 0)?;
        d.specials.iter().find(|s| s.number == number).map(|s| s.name.as_str())
    }

    /// What tells one of the files apart: for a special, which it will be, too.
    pub(super) fn picked_label(&self, file: FileNumber, name: String) -> String {
        match self.placed(file).and_then(|at| self.special_name(at)) {
            Some(special) => format!("{special} · {name}"),
            None => name,
        }
    }

    /// Goes by the file's name, or by what was settled before for this series.
    pub(super) fn settle_numbering(&mut self, cx: &mut Context<Self>) {
        let entry = self.finder.chosen.as_ref().and_then(|c| c.title.ids.anilist);
        // That one file was a special says nothing of the next.
        let settled = self.finder.count.by_hand && !self.finder.count.special;
        if !settled && let Some(d) = self.series_details() {
            let extra = d.extras.iter().find(|e| Some(e.anilist) == entry);
            let is = |f: &FileNumber| f.special || f.season == Some(0) || extra.is_some() && f.season.is_none();
            let special = match self.named {
                _ if !self.picked.is_empty() => self.picked.iter().all(|p| is(&p.number)),
                Some(file) => is(&file),
                None => self.named_special || extra.is_some(),
            };
            let apart = |n: &FileNumber| n.season.is_none() && (special || n.special);
            let last = self.picked.iter().map(|p| p.number).chain(self.named).filter(apart).map(|n| n.episode).max();
            let offset = extra.filter(|e| last.is_none_or(|n| n <= e.episodes)).map(|e| i32::from(e.first) - 1);
            // The regular ones say how a mixed lot counts.
            let how = d.likely(self.named.filter(|_| !special), entry.filter(|_| extra.is_none()));
            self.finder.count = Count { how, part: entry, special, offset, ..Count::default() };
        }
        self.show_numbers(cx);
    }

    /// Puts the numbers of the file's name in the form, as the current numbering reads them.
    fn show_numbers(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        if self.finder.count.special {
            let only = FileNumber { season: None, episode: 1, special: true };
            let number = self.named.unwrap_or(only).as_special(self.finder.count.offset).map(|(_, n)| n.to_string());
            return self.episode.update(cx, |i, cx| i.set_text(number.unwrap_or_default(), cx));
        }
        let Some(file) = self.named else { return };
        let mut episode = file.episode;
        if self.finder.count.how == Numbering::Aired {
            let from_name = file.season.and_then(|_| self.series_details()?.part_of(file, None).map(|(p, n)| (p.anilist, n)));
            if let Some((part, n)) = from_name {
                (self.finder.count.part, episode) = (Some(part), n);
            }
        }
        if let Some(season) = file.season.filter(|_| self.asks_season()) {
            self.season.update(cx, |i, cx| i.set_text(season.to_string(), cx));
        }
        self.episode.update(cx, |i, cx| i.set_text(episode.to_string(), cx));
    }

    fn count_as(&mut self, how: Numbering, cx: &mut Context<Self>) {
        let part = self.finder.count.part;
        let offset = self.finder.count.offset;
        self.finder.count = Count { how, part, offset, by_hand: true, ..Count::default() };
        self.form_error = None;
        self.show_numbers(cx);
    }

    fn count_as_specials(&mut self, cx: &mut Context<Self>) {
        let count = &mut self.finder.count;
        (count.special, count.by_hand, count.fixing) = (true, true, false);
        self.form_error = None;
        self.show_numbers(cx);
    }

    /// The special in the form, or the first of the ones chosen.
    fn choose_special(&mut self, number: u16, cx: &mut Context<Self>) {
        self.form_error = None;
        self.finder.count.every_special = false;
        cx.notify();
        if self.picked.is_empty() {
            let count = &mut self.finder.count;
            (count.special, count.by_hand, count.fixing) = (true, true, false);
            return self.episode.update(cx, |i, cx| i.set_text(number.to_string(), cx));
        }
        let all = self.finder.count.special;
        let first = self.picked.iter().map(|p| p.number).filter(|n| n.season != Some(0) && (all || n.special)).map(|n| n.episode).min();
        self.finder.count.offset = first.map(|first| i32::from(number) - i32::from(first));
    }

    /// The special that is lit in the list.
    fn special_shown(&self, cx: &Context<Self>) -> Option<u16> {
        let place = if self.picked.is_empty() {
            self.typed_number(cx).and_then(|n| self.placed(n))
        } else {
            self.picked.iter().filter(|p| p.number.season != Some(0)).filter_map(|p| self.placed(p.number)).filter(|(s, _)| *s == 0).min()
        };
        place.filter(|(s, _)| *s == 0).map(|(_, e)| e)
    }

    /// The specials by name, since nobody knows their numbers.
    fn render_specials(&self, d: &TitleDetails, metrics: &DisplayMetrics, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        let count = &self.finder.count;
        let wanted = if self.picked.is_empty() {
            count.special || self.typed_number(cx).is_some_and(|n| n.season == Some(0))
        } else {
            self.picked.iter().any(|p| p.number.season != Some(0) && (count.special || p.number.special))
        };
        if !wanted || d.specials.is_empty() {
            return None;
        }
        let this = cx.entity();
        let lit = self.special_shown(cx);
        let have = d.seasons.iter().find(|s| s.number == 0).map(|s| s.have.as_slice()).unwrap_or_default();
        // Once there is an answer, only its neighbours stay, in case it is one of them.
        let answer = d.specials.iter().position(|s| lit == Some(s.number));
        let near = |i: usize| answer.map_or(i < LISTED, |a| i.abs_diff(a) <= 1);
        let all = count.every_special || (0..d.specials.len()).all(near);
        let shown = d.specials.iter().enumerate().filter(|(i, _)| all || near(*i));
        let chips = shown.map(|(_, s)| {
            let (this, number) = (this.clone(), s.number);
            let there = have.contains(&number).then_some(IconName::Check);
            chip(format!("import-special-{number}"), lit == Some(number), there, s.label(), metrics, move |cx| {
                this.update(cx, |this, cx| this.choose_special(number, cx))
            })
        });
        let more = (!all).then(|| {
            let this = this.clone();
            chip("import-special-all", false, None, trf("Show all {}", &[&d.specials.len()]), metrics, move |cx| {
                this.update(cx, |this, cx| {
                    this.finder.count.every_special = true;
                    cx.notify();
                })
            })
        });
        let ask = if self.picked.len() > 1 { tr("Which one is the first special of these files?") } else { tr("Which special is it?") };
        Some(
            div()
                .mt(px(metrics.d(14.)))
                .child(div().mb(px(metrics.d(10.))).text_size(px(metrics.d(22.))).text_color(colors::text_secondary()).child(ask))
                .child(div().flex().flex_wrap().gap(px(metrics.d(8.))).children(chips).children(more)),
        )
    }

    fn choose_part(&mut self, part: u32, cx: &mut Context<Self>) {
        // From here on the number counts from this part, whatever season the name says.
        let count = &mut self.finder.count;
        (count.part, count.by_hand, count.fixing, count.special) = (Some(part), true, false, false);
        self.form_error = None;
        cx.notify();
    }

    /// What the user said holds for the next files of the series too.
    pub(super) fn keep_numbering(&mut self, cx: &mut Context<Self>) {
        let how = self.finder.count.how;
        let Some(series) = self.series_details().filter(|d| d.numbering != Some(how) && (d.anime || d.numbering.is_some() || how != Numbering::Tmdb)).and_then(|d| d.title.ids.tmdb) else { return };
        if !self.finder.count.by_hand || self.finder.count.special {
            return;
        }
        let Some(client) = self.client(cx) else { return };
        cx.spawn(async move |_, _| {
            if let Err(e) = crate::tokio_rt::run_tokio(async move { client.choose_numbering(series, how).await }).await {
                log::warn!("the numbering of the series wasn't kept: {e:#}");
            }
        })
        .detach();
    }

    fn start_fixing(&mut self, cx: &mut Context<Self>) {
        let part = self.finder.count.part;
        let Some((season, first)) = self.series_details().and_then(|d| d.parts.iter().find(|p| Some(p.anilist) == part)).map(|p| (p.season, p.first)) else {
            return;
        };
        // Correcting it settles how the files count, too.
        (self.finder.count.fixing, self.finder.count.by_hand) = (true, true);
        self.start_season.update(cx, |i, cx| i.set_text(season.to_string(), cx));
        self.start_episode.update(cx, |i, cx| i.set_text(first.to_string(), cx));
        cx.notify();
    }

    fn save_start(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        let number = |i: &gpui::Entity<super::TextInput>| i.read(cx).text().trim().parse::<u16>().ok();
        let (Some(season), Some(first)) = (number(&self.start_season), number(&self.start_episode).filter(|n| *n > 0)) else {
            return self.form_error = Some(tr("Enter the season and episode numbers").to_string());
        };
        let Some(title) = self.finder.chosen.as_ref().map(|c| c.title.clone()) else { return };
        let (Some(series), Some(part)) = (title.ids.tmdb, self.finder.count.part) else { return };
        let Some(client) = self.client(cx) else { return };
        cx.spawn(async move |this, cx| {
            let res = crate::tokio_rt::run_tokio(async move { client.fix_start(series, part, season, first).await }).await;
            let _ = this.update(cx, |this, cx| {
                match res {
                    Ok(()) => {
                        (this.finder.count.fixing, this.form_error) = (false, None);
                        this.look_at_seasons(title, cx);
                    }
                    Err(e) => this.form_error = Some(user_facing_error(&e)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// How the files are numbered; only for the series where that is in question.
    pub(super) fn render_numbering(&self, metrics: &DisplayMetrics, window: &Window, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let d = self.series_details()?;
        let count = &self.finder.count;
        // Everywhere else the only question is whether it is a special.
        let in_question = d.anime || d.numbering.is_some() || count.how != Numbering::Tmdb;
        if !in_question && d.specials.is_empty() {
            return None;
        }
        let this = cx.entity();
        let small = |text: String| div().text_size(px(metrics.d(22.))).line_height(relative(1.35)).text_color(colors::text_secondary()).child(text);
        let ways = [
            (Numbering::Tmdb, tr("As on TMDB"), true),
            (Numbering::Running, tr("A single count"), true),
            (Numbering::Aired, tr("By released season"), !d.parts.is_empty()),
        ];
        let ways = ways.into_iter().filter(|(_, _, there)| *there && in_question).map(|(how, label, _)| {
            let this = this.clone();
            chip(format!("import-count-{how:?}"), count.how == how && !count.special, None, label, metrics, move |cx| this.update(cx, |this, cx| this.count_as(how, cx)))
        });
        let special = (!d.specials.is_empty()).then(|| {
            let (this, on) = (this.clone(), count.special);
            chip("import-count-special", on, None, tr("Special or OVA"), metrics, move |cx| {
                this.update(cx, |this, cx| if on { this.count_as(this.finder.count.how, cx) } else { this.count_as_specials(cx) })
            })
        });
        let ways = ways.map(IntoElement::into_any_element).chain(special.map(IntoElement::into_any_element));
        // Files whose names say the season are each told apart on their own.
        let by_name = !self.picked.is_empty() && self.picked.iter().all(|p| p.number.season.is_some());
        let aired = count.how == Numbering::Aired && !count.special;
        let parts: Vec<_> = d.parts.iter().zip(d.part_labels()).filter(|_| aired && !by_name).map(|(p, label)| {
            let (this, id) = (this.clone(), p.anilist);
            chip(format!("import-part-{id}"), count.part == Some(id), None, label, metrics, move |cx| this.update(cx, |this, cx| this.choose_part(id, cx)))
        }).collect();
        let known = d.parts.iter().any(|p| count.part == Some(p.anilist));
        let row = |chips: Vec<gpui::AnyElement>| div().flex().flex_wrap().gap(px(metrics.d(8.))).children(chips);
        Some(
            div()
                .mb(px(metrics.d(24.)))
                .when(in_question, |form| form.child(div().mb(px(metrics.d(12.))).text_size(px(metrics.d(25.))).text_color(colors::text_secondary()).child(tr("How the files are numbered"))))
                .child(row(ways.collect()))
                .children(self.render_specials(d, metrics, cx))
                .when(!parts.is_empty(), |form| {
                    form.child(row(parts.into_iter().map(IntoElement::into_any_element).collect()).mt(px(metrics.d(14.))))
                        .child(small(tr("Seasons from AniList, placed by the Fribb/anime-lists project.").to_string()).mt(px(metrics.d(8.))))
                })
                // For a single file, this goes next to where it will land.
                .when(aired && !by_name && known && !count.fixing && !self.picked.is_empty(), |form| {
                    form.child(div().mt(px(metrics.d(12.))).flex().child(fix_chip(this.clone(), metrics)))
                })
                .when(aired && !by_name && known && count.fixing, |form| {
                    let this = this.clone();
                    let side = px(metrics.d(180.));
                    form.child(small(tr("Where this season starts on TMDB:").to_string()).mt(px(metrics.d(16.))).mb(px(metrics.d(12.)))).child(
                        div()
                            .flex()
                            .items_end()
                            .gap(px(metrics.d(22.)))
                            .child(div().w(side).child(field(tr("Season"), &self.start_season, metrics, window, cx)))
                            .child(div().w(side).child(field(tr("Episode"), &self.start_episode, metrics, window, cx)))
                            .child(div().mb(px(metrics.d(24.))).child(button("import-save-start", None, tr("Save"), On::Page, false, metrics, move |_, _, cx| {
                                this.update(cx, |this, cx| this.save_start(cx))
                            }))),
                    )
                })
                .into_any_element(),
        )
    }

    /// Where the episode in the form will go, when the library counts in another way.
    pub(super) fn render_place(&self, metrics: &DisplayMetrics, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        if self.asks_season() {
            return None;
        }
        let (s, e) = self.placed(self.typed_number(cx)?)?;
        let count = &self.finder.count;
        // The name shows whether it is the right one.
        let name = self.special_name((s, e)).filter(|_| count.special);
        let place = format!("S{s:02}E{e:02}");
        let text = trf("Goes in as {}", &[&name.map_or(place.clone(), |n| format!("{place}, {n}"))]);
        let fix = (count.how == Numbering::Aired && !count.special && !count.fixing).then(|| fix_chip(cx.entity(), metrics));
        Some(
            div()
                .mb(px(metrics.d(28.)))
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .gap(px(metrics.d(20.)))
                .child(div().min_w_0().text_size(px(metrics.d(25.))).line_height(relative(1.3)).line_clamp(2).font_weight(gpui::FontWeight::SEMIBOLD).child(text))
                .children(fix),
        )
    }
}

fn fix_chip(this: gpui::Entity<ImportPage>, metrics: &DisplayMetrics) -> impl IntoElement + use<> {
    chip("import-fix-start", false, None, tr("Correct where it starts"), metrics, move |cx| this.update(cx, |this, cx| this.start_fixing(cx)))
}
