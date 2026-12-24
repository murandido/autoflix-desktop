//! Time-based movement: how far something that began at some moment has come.

use std::sync::LazyLock;
use std::time::{Duration, Instant};

use gpui::{App, IntoElement, Window, canvas, prelude::*};

/// Whether the desktop asks for less movement. KDE keeps this as an animation speed of zero.
pub fn reduced() -> bool {
    static REDUCED: LazyLock<bool> = LazyLock::new(|| {
        if std::env::var_os("AUTOFLIX_REDUCED_MOTION").is_some() {
            return true;
        }
        let config = std::env::var_os("XDG_CONFIG_HOME")
            .map(std::path::PathBuf::from)
            .or_else(|| Some(std::path::PathBuf::from(std::env::var_os("HOME")?).join(".config")));
        config
            .and_then(|c| std::fs::read_to_string(c.join("kdeglobals")).ok())
            .is_some_and(|text| kde_animations_off(&text))
    });
    *REDUCED
}

fn kde_animations_off(kdeglobals: &str) -> bool {
    kdeglobals
        .lines()
        .filter_map(|l| l.trim().strip_prefix("AnimationDurationFactor="))
        .any(|v| v.trim().parse::<f32>().is_ok_and(|v| v <= 0.0))
}

/// Fast at first, then settling.
pub fn ease_out(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(4)
}

/// Goes a little past the end and comes back, like something pressed into place.
pub fn ease_stick(t: f32) -> f32 {
    let u = t.clamp(0.0, 1.0) - 1.0;
    1.0 + 2.2 * u * u * u + 1.2 * u * u
}

/// How far (0 to 1, not eased) a movement of `ms` that starts `delay` after `from` has come. It
/// is over when it never began.
pub fn progress(from: Option<Instant>, delay: u64, ms: u64) -> f32 {
    let Some(from) = from.filter(|_| !reduced()) else {
        return 1.0;
    };
    let t = from.elapsed().as_secs_f32() * 1000.0 - delay as f32;
    (t / ms.max(1) as f32).clamp(0.0, 1.0)
}

/// Asks for the next frame while `running` and on screen.
pub fn driver(running: bool) -> impl IntoElement {
    canvas(
        move |bounds, window: &mut Window, _: &mut App| {
            if running && !window.content_mask().bounds.intersect(&bounds).is_empty() {
                window.request_animation_frame();
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0()
}

/// Where a slow back-and-forth movement is, 0 to 1, one way in `period`.
pub fn sway(period: Duration) -> f32 {
    static START: LazyLock<Instant> = LazyLock::new(Instant::now);
    if reduced() {
        return 0.0;
    }
    let t = START.elapsed().as_secs_f32() / period.as_secs_f32();
    0.5 - 0.5 * (t * std::f32::consts::PI).cos()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn movements_start_at_nothing_and_end_in_place() {
        for ease in [ease_out, ease_stick] {
            assert!(ease(0.0).abs() < 1e-5);
            assert!((ease(1.0) - 1.0).abs() < 1e-5);
        }
        assert!((0..100).any(|i| ease_stick(i as f32 / 100.0) > 1.02));
        assert_eq!(progress(None, 0, 300), 1.0);
        assert_eq!(progress(Some(Instant::now()), 500, 300), if reduced() { 1.0 } else { 0.0 });
    }

    #[test]
    fn kde_says_no_animations_with_a_zero_factor() {
        assert!(kde_animations_off("[KDE]\nAnimationDurationFactor=0\n"));
        assert!(!kde_animations_off("[KDE]\nAnimationDurationFactor=0.5\n"));
        assert!(!kde_animations_off("[KDE]\n"));
    }
}
