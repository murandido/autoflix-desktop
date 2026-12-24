//! The pages with a library's films or shows: genres as strips of tape down the left, covers on
//! the right.

use std::rc::Rc;

use gpui::{
    AnyElement, App, CursorStyle, Entity, IntoElement, MouseButton, ScrollHandle, SharedString,
    div, prelude::*, px,
};

use crate::backend::models::MediaItem;
use crate::i18n::tr;
use crate::ui::app_state::{
    Catalog, CatalogFilterMode, CatalogSortBy, CrustyFinState, collect_sorted_genres,
    filter_and_sort_catalog,
};
use crate::ui::components::label::printed_title;
use crate::ui::components::shelf::{ShelfName, render_shelf};
use crate::ui::icons::{IconName, icon};
use crate::ui::key_nav::{self, KeyNav};
use crate::ui::theme::{DisplayMetrics, colors, lerp_hsla, radii};
use crate::ui::transitions;
use crate::ui::widgets::button::control;
use crate::ui::widgets::cover_card::cover_card;
use crate::ui::widgets::{motion, tape, virtual_grid};

const SIDE_W: f32 = 270.0;
const SIDE_GAP: f32 = 36.0;
const CARD_W: f32 = 328.0;
const CARD_GAP: f32 = 28.0;

pub fn render_catalog(
    which: Catalog,
    state: &CrustyFinState,
    entity: Entity<CrustyFinState>,
    next_up_scroll: &ScrollHandle,
    metrics: &DisplayMetrics,
) -> impl IntoElement {
    let source = state.catalog_items(which);
    let loading = state.catalog_loading(which);
    let view = state.catalog_view(which);
    let title = state.active_view_title(match which {
        Catalog::Movies => tr("Movies"),
        Catalog::Shows => tr("Shows"),
        Catalog::Custom => tr("Collection"),
    });
    let filtered =
        filter_and_sort_catalog(source, view.filter, view.sort, view.genre.as_deref(), "");
    let genres = collect_sorted_genres(source);

    let pad = metrics.d(56.);
    // Covers are 328 wide at the design's size; whatever is left over goes to their width.
    let gap = metrics.d(CARD_GAP);
    let side = if genres.is_empty() { 0.0 } else { metrics.d(SIDE_W + SIDE_GAP) };
    let room = (metrics.vw - pad * 2.0 - side).max(metrics.d(CARD_W));
    let cols = (((room + gap) / (metrics.d(CARD_W - 8.) + gap)).floor() as u16).clamp(2, 12);
    let w = ((room - gap * f32::from(cols - 1)) / f32::from(cols)).floor();
    let h = (w * 1.5).round();

    let changed = state.catalog_changed_at;
    let t = motion::ease_out(motion::progress(changed, 0, 260));
    let st_focus = entity.clone();
    let on_focus: Rc<dyn Fn(&MediaItem, &mut App)> = Rc::new(move |item, cx| {
        st_focus.update(cx, |s, cx| s.focus_shelf_item("catalog", item.clone(), cx));
    });
    let id = which.id();

    let grid = if !filtered.is_empty() {
        virtual_grid::virtual_grid(id, filtered.len(), cols, gap, Some(h), |i| {
            cover_card(filtered[i], id, (w, h), metrics, entity.clone(), Some(on_focus.clone()))
                .into_any_element()
        })
        .into_any_element()
    } else if loading {
        div()
            .flex()
            .flex_wrap()
            .gap(px(gap))
            .children((0..cols * 2).map(|_| {
                div()
                    .w(px(w))
                    .h(px(h))
                    .rounded(radii::media_card())
                    .bg(colors::ink_alpha(0.05 + 0.04 * motion::sway(std::time::Duration::from_millis(900))))
            }))
            .child(motion::driver(!motion::reduced()))
            .into_any_element()
    } else {
        div()
            .pt(px(metrics.d(20.)))
            .text_size(px(metrics.d(31.)))
            .text_color(colors::text_secondary())
            .child(if source.is_empty() {
                tr("Nothing here yet.")
            } else {
                tr("Nothing here with these filters.")
            })
            .into_any_element()
    };

    div()
        .w_full()
        .pt(px(crate::ui::widgets::window_frame::title_bar_height() + metrics.d(44.)))
        .pb(px(metrics.d(60.)))
        .px(px(pad))
        .flex()
        .flex_col()
        .when(
            which == Catalog::Shows
                && state.home_prefs.shows_next_up
                && !state.next_up_shows.is_empty(),
            |col| {
                col.child(
                    div().mt(px(metrics.d(-38.))).mr(px(-pad)).mb(px(metrics.d(28.))).child(render_shelf(
                        ShelfName::Printed(tr("Next Up")),
                        "shows-next",
                        &state.next_up_shows,
                        state,
                        entity.clone(),
                        next_up_scroll,
                        metrics,
                    )),
                )
            },
        )
        .child(
            div()
                .mb(px(metrics.d(34.)))
                .flex()
                .items_center()
                .gap(px(metrics.d(12.)))
                .child(printed_title(&title, metrics.d(78.)).flex_1().min_w_0())
                .child(filter_toggle(
                    which,
                    CatalogFilterMode::Unwatched,
                    tr("Unwatched"),
                    view.filter,
                    entity.clone(),
                    metrics,
                ))
                .child(filter_toggle(
                    which,
                    CatalogFilterMode::Favorites,
                    tr("Favorites"),
                    view.filter,
                    entity.clone(),
                    metrics,
                ))
                .child(sort_menu(which, view.sort, state, entity.clone(), metrics)),
        )
        .child(
            div()
                .w_full()
                .flex()
                .flex_row_reverse()
                .items_start()
                .gap(px(metrics.d(SIDE_GAP)))
                .child(div().flex_1().min_w_0().opacity(0.25 + 0.75 * t).child(grid))
                // After the grid, so a strip that grows lies over the covers.
                .when(!genres.is_empty(), |d| {
                    let all = std::iter::once(None).chain(genres.into_iter().map(Some));
                    d.child(
                        div()
                            .w(px(metrics.d(SIDE_W)))
                            .flex_shrink_0()
                            .flex()
                            .flex_col()
                            .gap(px(metrics.d(8.)))
                            .children(all.map(|genre| {
                                let on = match (&genre, &view.genre) {
                                    (None, None) => true,
                                    (Some(a), Some(b)) => a.eq_ignore_ascii_case(b),
                                    _ => false,
                                };
                                genre_strip(which, genre, on, entity.clone(), metrics)
                            })),
                    )
                }),
        )
        .child(motion::driver(t < 1.0))
}

/// One genre. With the keyboard, resting on it is enough to show it.
fn genre_strip(
    which: Catalog,
    genre: Option<String>,
    on: bool,
    entity: Entity<CrustyFinState>,
    metrics: &DisplayMetrics,
) -> AnyElement {
    let name = genre.clone().unwrap_or_else(|| tr("All").to_string());
    let key = format!("{}-genre-{}", which.id(), genre.as_deref().unwrap_or(""));
    let t = transitions::is_hover_animated(&key);
    let rest = if on { 16.0 } else { 0.0 };
    let (st_rest, rest_genre) = (entity.clone(), genre.clone());
    let hover_key = key.clone();
    div()
        .id(SharedString::from(key))
        .cursor(CursorStyle::PointingHand)
        .h(px(metrics.d(68.)))
        .w_full()
        .flex()
        .items_center()
        .on_point(move |hovered, window, cx| {
            transitions::set_target(&hover_key, if *hovered { 1.0 } else { 0.0 }, 260, window, cx);
            if *hovered && key_nav::active() {
                st_rest.update(cx, |s, cx| s.rest_on_genre(which, rest_genre.clone(), cx));
            }
        })
        .on_press_in(which.id(), on, move |_, _, cx| {
            entity.update(cx, |s, cx| s.set_catalog_genre(which, genre.clone(), cx));
        })
        .child(
            div()
                .relative()
                .left(px(metrics.d(rest + (30.0 - rest) * motion::ease_stick(t))))
                .opacity(if on { 1.0 } else { 0.62 + 0.38 * t })
                .children(tape::tape_within(
                    &name,
                    metrics,
                    1.0 + 0.16 * motion::ease_stick(t),
                    SIDE_W - 24.0,
                )),
        )
        .into_any_element()
}

fn filter_toggle(
    which: Catalog,
    mode: CatalogFilterMode,
    label: &'static str,
    current: CatalogFilterMode,
    entity: Entity<CrustyFinState>,
    metrics: &DisplayMetrics,
) -> impl IntoElement {
    let on = current == mode;
    let id = SharedString::from(format!("{}-filter-{mode:?}", which.id()));
    let t = transitions::is_hover_animated(&id);
    control(id, on, metrics, move |cx| {
        let next = if on { CatalogFilterMode::All } else { mode };
        entity.update(cx, |s, cx| s.set_catalog_filter(which, next, cx));
    })
    .when(on, |d| {
        d.child(icon(
            IconName::Check,
            metrics.d(24.),
            lerp_hsla(colors::accent(), colors::on_accent(), t),
        ))
    })
    .child(div().relative().child(label))
}

fn sort_menu(
    which: Catalog,
    current: CatalogSortBy,
    state: &CrustyFinState,
    entity: Entity<CrustyFinState>,
    metrics: &DisplayMetrics,
) -> impl IntoElement {
    let open = state.open_sort_dropdown == Some(which);
    let id = SharedString::from(format!("{}-sort", which.id()));
    let t = transitions::is_hover_animated(&id);
    let st = entity.clone();
    div()
        .relative()
        .flex_shrink_0()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(
            control(id, false, metrics, move |cx| {
                st.update(cx, |s, cx| {
                    s.open_sort_dropdown = if open { None } else { Some(which) };
                    cx.notify();
                });
            })
            .child(icon(
                IconName::ArrowUpDown,
                metrics.d(24.),
                lerp_hsla(colors::text_secondary(), colors::on_accent(), t),
            ))
            .child(div().relative().child(current.label())),
        )
        .when(open, |wrap| {
            wrap.child(gpui::deferred(
                div()
                    .id("sort-menu-panel")
                    .occlude()
                    .absolute()
                    .top(px(metrics.d(68.)))
                    .right_0()
                    .w(px(metrics.d(420.)))
                    .p(px(metrics.d(8.)))
                    .rounded(radii::control())
                    .bg(colors::popover_bg())
                    .shadow_lg()
                    .flex()
                    .flex_col()
                    .children(CatalogSortBy::all().into_iter().enumerate().map(|(i, by)| {
                        let id = SharedString::from(format!("{}-sort-{i}", which.id()));
                        let st = entity.clone();
                        control(id, by == current, metrics, move |cx| {
                            st.update(cx, |s, cx| s.set_catalog_sort(which, by, cx));
                        })
                        .child(div().relative().child(by.label()))
                    })),
            ))
        })
}
