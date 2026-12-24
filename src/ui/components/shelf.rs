//! A row of covers on Home, with its name on the left and, under it, what the chosen cover is.

use std::rc::Rc;

use gpui::{App, Entity, IntoElement, ScrollHandle, SharedString, div, prelude::*, px, relative};

use crate::backend::models::MediaItem;
use crate::ui::app_state::CrustyFinState;
use crate::ui::components::label::{case_title, fields};
use crate::ui::theme::{DisplayMetrics, colors};
use crate::ui::transitions;
use crate::ui::widgets::cover_card::cover_card;
use crate::ui::widgets::scroll_controls::horizontal_scroll_arrows;
use crate::ui::widgets::{tape, virtual_grid};

pub enum ShelfName<'a> {
    Printed(&'a str),
    Genre(&'a str),
}

/// The shelf whose covers change Home's label.
pub const CONTINUE: &str = "home-continue";

/// Genre shelves on Home at most, and what one needs to be worth a shelf.
pub const GENRE_IDS: [&str; 6] = [
    "home-genre-0",
    "home-genre-1",
    "home-genre-2",
    "home-genre-3",
    "home-genre-4",
    "home-genre-5",
];
const GENRE_MIN: usize = 3;
const GENRE_MAX: usize = 24;

/// The genres with most titles, each with its newest ones.
pub fn genre_shelves(state: &CrustyFinState) -> Rc<Vec<(String, Vec<MediaItem>)>> {
    type Made = (u64, Rc<Vec<(String, Vec<MediaItem>)>>);
    thread_local! {
        static MADE: std::cell::RefCell<Option<Made>> = const { std::cell::RefCell::new(None) };
    }
    MADE.with_borrow_mut(|made| {
        if let Some((_, shelves)) = made.as_ref().filter(|(rev, _)| *rev == state.catalog_revision) {
            return shelves.clone();
        }
        let shelves = Rc::new(sort_into_genres(&state.movies_catalog, &state.shows_catalog));
        *made = Some((state.catalog_revision, shelves.clone()));
        shelves
    })
}

fn sort_into_genres(movies: &[MediaItem], shows: &[MediaItem]) -> Vec<(String, Vec<MediaItem>)> {
    let mut genres: Vec<(String, Vec<&MediaItem>)> = Vec::new();
    for item in movies.iter().chain(shows) {
        for genre in &item.genres {
            match genres.iter_mut().find(|(g, _)| g.eq_ignore_ascii_case(genre)) {
                Some((_, items)) => items.push(item),
                None => genres.push((genre.clone(), vec![item])),
            }
        }
    }
    genres.retain(|(_, items)| items.len() >= GENRE_MIN);
    genres.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then_with(|| a.0.cmp(&b.0)));
    genres.truncate(GENRE_IDS.len());
    genres
        .into_iter()
        .map(|(genre, mut items)| {
            items.sort_by(|a, b| b.date_created.cmp(&a.date_created));
            (genre, items.into_iter().take(GENRE_MAX).cloned().collect())
        })
        .collect()
}

pub const NAME_W: f32 = 236.0;
pub const GAP: f32 = 36.0;
/// Room around the strip for a cover to grow into.
const ROOM_X: f32 = 18.0;
const ROOM_Y: f32 = 22.0;

pub fn render_shelf(
    name: ShelfName,
    id: &'static str,
    items: &[MediaItem],
    state: &CrustyFinState,
    entity: Entity<CrustyFinState>,
    scroll: &ScrollHandle,
    metrics: &DisplayMetrics,
) -> impl IntoElement {
    let size = metrics.home_card_factor;
    let (w, h) = (metrics.d(288. * size), metrics.d(432. * size));
    let gap = metrics.d(22.);
    let (room_x, room_y) = (metrics.d(ROOM_X), metrics.d(ROOM_Y));
    let chosen = state
        .shelf_focus
        .as_ref()
        .filter(|(shelf, _)| *shelf == id)
        .map(|(_, item)| item)
        .filter(|chosen| items.iter().any(|i| i.same_card(chosen)));
    let st = entity.clone();
    let on_focus: Rc<dyn Fn(&MediaItem, &mut App)> = Rc::new(move |item, cx| {
        st.update(cx, |s, cx| s.focus_shelf_item(id, item.clone(), cx));
    });
    let key = SharedString::from(format!("{id}-scroll"));

    div()
        .w_full()
        .flex_shrink_0()
        .pt(px(metrics.d(38.) - room_y))
        .flex()
        .child(
            div()
                .w(px(metrics.d(NAME_W)))
                .h(px(h))
                .mt(px(room_y))
                .mr(px(metrics.d(GAP) - room_x))
                .flex_shrink_0()
                .flex()
                .flex_col()
                .child(match name {
                    ShelfName::Printed(text) => div()
                        .text_size(px(metrics.d(36.)))
                        .line_height(relative(1.12))
                        .font_weight(gpui::FontWeight::BOLD)
                        .child(text.to_string()),
                    ShelfName::Genre(genre) => div().children(tape::tape(genre, metrics, 1.0)),
                })
                .child(div().flex_1())
                .when_some(chosen, |d, item| {
                    let facts = fields(item)
                        .into_iter()
                        .map(|(name, value)| match item.media_type.as_deref() {
                            Some("Episode") => format!("{name} {value}"),
                            _ => value,
                        })
                        .take(2)
                        .collect::<Vec<_>>()
                        .join(", ");
                    d.child(
                        div()
                            .text_size(px(metrics.d(25.)))
                            .line_height(relative(1.3))
                            .child(
                                div()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .line_clamp(3)
                                    .child(case_title(item).to_string()),
                            )
                            .child(div().text_color(colors::text_secondary()).child(facts)),
                    )
                })
                // Only the mouse needs them.
                .when(
                    chosen.is_none()
                        && !crate::ui::key_nav::active()
                        && scroll.max_offset().width > px(2.),
                    |d| {
                        d.child(horizontal_scroll_arrows(
                            key.clone(),
                            SharedString::from(format!("{id}-prev")),
                            SharedString::from(format!("{id}-next")),
                            scroll.clone(),
                            (w + gap) * 3.0,
                            metrics.d(52.),
                            metrics.d(24.),
                            metrics.d,
                        ))
                    },
                ),
        )
        .child(
            div()
                .id(SharedString::from(format!("{id}-strip")))
                .flex_1()
                .min_w_0()
                .map(|row| transitions::horizontal_strip(row, scroll, key))
                .px(px(room_x))
                .py(px(room_y))
                .flex()
                .gap(px(gap))
                .children(virtual_grid::strip_items(
                    scroll,
                    items.len(),
                    room_x,
                    w,
                    gap,
                    |i| {
                        cover_card(
                            &items[i],
                            id,
                            (w, h),
                            metrics,
                            entity.clone(),
                            Some(on_focus.clone()),
                        )
                        .into_any_element()
                    },
                )),
        )
}
