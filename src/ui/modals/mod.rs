use std::sync::atomic::{AtomicU32, Ordering};

use gpui::{Div, ElementId, Hsla, Pixels, Stateful, Svg, div, prelude::*};

use crate::ui::icons::IconName;
use crate::ui::theme::DisplayMetrics;

pub mod audio_tag_modal;
pub mod close_modal;
pub mod copies_modal;
pub mod follow_modal;
pub mod subtitles_modal;
pub mod dashboard_modal;
pub mod edit_images_modal;
pub mod edit_metadata_modal;
pub mod media_info_modal;
pub mod profile_switcher_modal;
pub mod search_modal;
pub mod settings_modal;
pub mod wizard_modal;

/// How much larger than drawn the small dialogs are shown, to be read from a sofa.
static DIALOG_SCALE: AtomicU32 = AtomicU32::new(0);

/// Follows the window's size. Call at the start of each main-window frame.
pub fn set_dialog_scale(metrics: &DisplayMetrics) {
    DIALOG_SCALE.store((1.35 * metrics.d).clamp(1.0, 2.4).to_bits(), Ordering::Relaxed);
}

fn sized(v: f32) -> f32 {
    v * f32::from_bits(DIALOG_SCALE.load(Ordering::Relaxed)).max(1.0)
}

/// GPUI's `px`, and `icon` and `spinner`, at the dialogs' size.
fn px(v: f32) -> Pixels {
    gpui::px(sized(v))
}

fn icon(name: IconName, size: f32, color: Hsla) -> Svg {
    crate::ui::icons::icon(name, sized(size), color)
}

fn spinner(id: impl Into<ElementId>, size: f32, color: Hsla) -> impl IntoElement {
    crate::ui::icons::spinner(id, sized(size), color)
}

/// Block the view underneath without handling clicks. A text selection or slider
/// drag can start inside the panel and finish anywhere on this backdrop.
fn modal_backdrop(id: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .occlude()
        .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
        .absolute()
        .inset_0()
        .bg(crate::ui::theme::colors::overlay_backdrop())
        .flex()
        .justify_center()
        .child(crate::ui::key_nav::layer())
}
