use gpui::{CursorStyle, Entity, IntoElement, MouseButton, SharedString, div, prelude::*, px};

use crate::i18n::tr;
use crate::ui::app_state::{
    ActiveModal, CrustyFinState, IMPORT_VIEW, SettingsTab, ViewCategory, classify_library,
};
use crate::ui::icons::{IconName, icon};
use crate::ui::key_nav::KeyNav;
use crate::ui::theme::{DisplayMetrics, colors, lerp_f32, with_alpha};
use crate::ui::transitions;
use crate::ui::widgets::ellipsis_text::ellipsis;

/// The bar's closed and open widths, in design pixels.
pub const CLOSED: f32 = 104.0;
const OPEN: f32 = 330.0;
const OPEN_KEY: &str = "side-bar-open";

/// The bar down the left edge: icons at rest, names too while the pointer or the keyboard is on
/// it. It opens over the page, so nothing beside it moves.
pub fn render_side_bar(
    state: &CrustyFinState,
    entity: Entity<CrustyFinState>,
    metrics: &DisplayMetrics,
) -> impl IntoElement {
    let open = transitions::is_hover_animated(OPEN_KEY);
    let in_drill = state.active_view_category() == ViewCategory::Music
        && state.music_drill_title.is_some();
    let show_back = state.selected_media_for_details.is_some() || in_drill;
    let current = |id: &str| !show_back && state.active_view_id == id;
    let item = |id: String, ic, label: SharedString, active| Item { id, ic, label, active, open };

    let mut views = Vec::new();
    for view in state.visible_nav_views() {
        let ic = match classify_library(&view) {
            ViewCategory::Movies => IconName::Film,
            ViewCategory::TvShows => IconName::Tv,
            ViewCategory::YouTube => IconName::Video,
            ViewCategory::Music => IconName::Music,
            ViewCategory::LiveTv => IconName::Radio,
            _ => IconName::Layers,
        };
        let active = current(&view.id);
        let (st, id) = (entity.clone(), view.id.clone());
        views.push(render_item(
            item(format!("nav-lib-{}", view.id), ic, view.name.clone().into(), active),
            metrics,
            move |cx| st.update(cx, |s, cx| s.select_nav_view(id.clone(), cx)),
        ));
    }

    let open_modal = |modal: ActiveModal| {
        let st = entity.clone();
        move |cx: &mut gpui::App| {
            st.update(cx, |s, cx| {
                s.active_modal = Some(modal.clone());
                cx.notify();
            })
        }
    };
    let st_back = entity.clone();
    let st_home = entity.clone();
    let st_import = entity.clone();
    let st_profile = entity.clone();
    let st_pip = entity.clone();
    let profile = state
        .active_session
        .as_ref()
        .map(|s| s.username.clone())
        .unwrap_or_else(|| tr("Profiles").to_string());

    div()
        .id("side-bar")
        .occlude()
        .h_full()
        .w(px(lerp_f32(CLOSED, OPEN, open) * metrics.d))
        .overflow_hidden()
        .bg(with_alpha(colors::canvas(), 0.95 * open))
        .on_point_rail(|hovered, window, cx| {
            transitions::set_target(OPEN_KEY, if *hovered { 1.0 } else { 0.0 }, 240, window, cx);
        })
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
        .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
        .pt(px(crate::ui::widgets::window_frame::title_bar_height() + metrics.d(32.)))
        .pb(px(metrics.d(32.)))
        .flex()
        .flex_col()
        .gap(px(metrics.d(6.)))
        .when(show_back, |bar| {
            bar.child(render_item(
                item("nav-back-btn".into(), IconName::ArrowLeft, tr("Back").into(), false),
                metrics,
                move |cx| {
                    st_back.update(cx, |s, cx| {
                        s.navigate_back(cx);
                    })
                },
            ))
        })
        .child(render_item(
            item("nav-search-btn".into(), IconName::Search, tr("Search").into(), false),
            metrics,
            open_modal(ActiveModal::QuickSearch),
        ))
        .child(render_item(
            item("nav-home".into(), IconName::Home, tr("Home").into(), current("home")),
            metrics,
            move |cx| st_home.update(cx, |s, cx| s.select_nav_view("home", cx)),
        ))
        // Libraries scroll when a server has more than fit.
        .child(
            div()
                .id("side-bar-libraries")
                .flex_shrink()
                .min_h_0()
                .scroll_list()
                .flex()
                .flex_col()
                .gap(px(metrics.d(6.)))
                .children(views),
        )
        .when(state.is_admin_for(None) == Some(true), |bar| {
            bar.child(render_item(
                item("nav-import-btn".into(), IconName::CloudDownload, tr("Import").into(), current(IMPORT_VIEW)),
                metrics,
                move |cx| st_import.update(cx, |s, cx| s.select_nav_view(IMPORT_VIEW, cx)),
            ))
        })
        .child(div().flex_1())
        .when_some(state.active_pip_session.clone(), |bar, session| {
            bar.child(render_item(
                item(
                    "nav-pip-restore-btn".into(),
                    IconName::Pip,
                    tr("Resume Full Player").into(),
                    false,
                ),
                metrics,
                move |cx| {
                    st_pip.update(cx, |s, cx| s.activate_inbuilt_session(session.clone(), cx))
                },
            ))
        })
        .when(state.shows_offline(), |bar| {
            let st = entity.clone();
            bar.child(render_item(
                item("nav-offline".into(), IconName::Server, tr("Offline").into(), true),
                metrics,
                move |cx| st.update(cx, |s, cx| s.open_profile_switcher(None, cx)),
            ))
        })
        .child(render_item(
            item("nav-profile-btn".into(), IconName::User, profile.into(), false),
            metrics,
            move |cx| st_profile.update(cx, |s, cx| s.open_profile_switcher(None, cx)),
        ))
        .child(render_item(
            item("nav-settings-btn".into(), IconName::Settings, tr("Settings").into(), false),
            metrics,
            open_modal(ActiveModal::Settings(SettingsTab::HomeLayout)),
        ))
}

struct Item {
    id: String,
    ic: IconName,
    label: SharedString,
    active: bool,
    open: f32,
}

fn render_item(
    item: Item,
    metrics: &DisplayMetrics,
    on_click: impl Fn(&mut gpui::App) + 'static,
) -> impl IntoElement {
    let Item { id, ic, label, active, open } = item;
    let focused = transitions::is_hover_animated(&id) > 0.5;
    let color = match (focused, active) {
        (true, _) => colors::on_accent(),
        (false, true) => colors::accent(),
        (false, false) => colors::text_secondary(),
    };
    let key = id.clone();
    div()
        .id(SharedString::from(id))
        .relative()
        .flex_shrink_0()
        .cursor(CursorStyle::PointingHand)
        .h(px(metrics.d(76.)))
        .w_full()
        .overflow_hidden()
        .pl(px(metrics.d(34.)))
        .flex()
        .items_center()
        .gap(px(metrics.d(30.)))
        .text_size(px(metrics.d(26.)))
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .text_color(color)
        .when(focused, |d| d.bg(colors::accent()))
        .on_point_rail(move |hovered, window, cx| {
            transitions::set_target(&key, if *hovered { 1.0 } else { 0.0 }, 150, window, cx);
        })
        .on_press_rail(active, move |_, _, cx| {
            cx.stop_propagation();
            on_click(cx);
        })
        .child(icon(ic, metrics.d(36.), color))
        .when(open > 0.02, |d| {
            d.child(
                div()
                    .relative()
                    .left(px(metrics.d(-14.) * (1.0 - open)))
                    .w(px(metrics.d(OPEN - 34. - 36. - 30. - 20.)))
                    .flex_shrink_0()
                    .opacity(open)
                    .child(ellipsis(label)),
            )
        })
}
