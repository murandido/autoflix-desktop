use gpui::{
    Animation, AnimationExt, App, AppContext, Bounds, Context, CursorStyle, Element, ElementId,
    Entity, GlobalElementId, InspectorElementId, IntoElement, LayoutId, MouseButton, Pixels,
    SharedString, Style, Subscription, Window, div, prelude::*, px,
};
use crate::ui::key_nav::KeyNav;
use crate::i18n::{tr, trf};
use crate::ui::widgets::ellipsis_text::ellipsis;
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use crate::backend::{
    app_updater,
    models::{
        FontScaleMode, HERO_HEIGHT_PCT_DEFAULT,
        HERO_HEIGHT_PCT_MAX, HERO_HEIGHT_PCT_MIN, HOME_CARD_PCT_DEFAULT, HOME_CARD_PCT_MAX,
        HOME_CARD_PCT_MIN, HomeSectionKind, 
        PlaybackEngineMode, UiScaleMode,
    },
    mpv_runner::{
        self, DetectedSystemPlayer, InbuiltLibMpvStatus, MpvInstallSource, MpvLocalStatus,
        MpvReleaseInfo,
    },
};
use crate::ui::app_state::{CrustyFinState, SettingsTab, ViewCategory, classify_library};
use crate::ui::icons::{IconName, icon};
use crate::ui::theme::{self, DisplayMetrics, colors, hover_pill_layer, lerp_hsla, radii};
use crate::ui::transitions;
use crate::ui::widgets::text_input::{TextInput, TextInputEvent};

const AUDIO_LANGS: &[(&str, &str)] = &[
    ("original", "Original (Native)"),
    ("por", "Portuguese"),
    ("eng", "English"),
    ("jpn", "Japanese"),
    ("fre", "French"),
    ("spa", "Spanish"),
    ("ger", "German"),
    ("kor", "Korean"),
    ("chi", "Chinese"),
    ("hin", "Hindi"),
    ("mal", "Malayalam"),
    ("tam", "Tamil"),
    ("rus", "Russian"),
];

const SUB_LANGS: &[(&str, &str)] = &[
    ("por", "Portuguese"),
    ("eng", "English"),
    ("jpn", "Japanese"),
    ("fre", "French"),
    ("spa", "Spanish"),
    ("ger", "German"),
    ("kor", "Korean"),
    ("chi", "Chinese"),
    ("ara", "Arabic"),
    ("rus", "Russian"),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ThemeSlider {
    HomeHeroHeight,
    DetailsHeroHeight,
    HomeCardSize,
}

impl ThemeSlider {
    /// The lowest, highest and usual value of a size slider.
    fn size_range(self) -> (u8, u8, u8) {
        match self {
            Self::HomeCardSize => (HOME_CARD_PCT_MIN, HOME_CARD_PCT_MAX, HOME_CARD_PCT_DEFAULT),
            _ => (HERO_HEIGHT_PCT_MIN, HERO_HEIGHT_PCT_MAX, HERO_HEIGHT_PCT_DEFAULT),
        }
    }
}

pub struct SettingsModal {
    app_state: Entity<CrustyFinState>,
    tab: SettingsTab,
    saved_flash: bool,
    mpv_status: MpvLocalStatus,
    mpv_latest: Option<MpvReleaseInfo>,
    mpv_checking: bool,
    mpv_installing: bool,
    mpv_msg: Option<(String, bool)>,
    libmpv_status: InbuiltLibMpvStatus,
    libmpv_latest: Option<MpvReleaseInfo>,
    libmpv_checking: bool,
    libmpv_installing: bool,
    libmpv_msg: Option<(String, bool)>,
    system_players: Vec<DetectedSystemPlayer>,
    custom_player_input: Entity<TextInput>,
    dragging_slider: Option<ThemeSlider>,
    home_hero_slider_bounds: Rc<Cell<Bounds<Pixels>>>,
    details_hero_slider_bounds: Rc<Cell<Bounds<Pixels>>>,
    home_card_slider_bounds: Rc<Cell<Bounds<Pixels>>>,
    _subs: Vec<Subscription>,
}

impl SettingsModal {

    pub fn new(app_state: Entity<CrustyFinState>, tab: SettingsTab, cx: &mut Context<Self>) -> Self {
        let custom_saved = app_state
            .read(cx)
            .mpv_settings
            .custom_player_path
            .clone();
        let custom_player_input = cx.new(|cx| {
            let mut inp = TextInput::new(cx)
                .with_placeholder(tr("Path to custom player binary (e.g. C:\\Program Files\\VideoLAN\\VLC\\vlc.exe)"))
                .monospace(true);
            if !custom_saved.is_empty() {
                inp = inp.with_initial_value(custom_saved);
            }
            inp
        });
        let sub_custom_player = cx.subscribe(&custom_player_input, |this, _, ev: &TextInputEvent, cx| {
            if matches!(ev, TextInputEvent::Submit(_)) {
                this.save_custom_player_path(cx);
            }
        });

        let mpv_status = mpv_runner::detect_mpv_status();
        let libmpv_status = mpv_runner::detect_libmpv_status();
        let system_players = mpv_runner::detect_system_players();
        let mut this = Self {
            app_state,
            tab,
            saved_flash: false,
            mpv_status,
            mpv_latest: None,
            mpv_checking: false,
            mpv_installing: false,
            mpv_msg: None,
            libmpv_status,
            libmpv_latest: None,
            libmpv_checking: false,
            libmpv_installing: false,
            libmpv_msg: None,
            system_players,
            custom_player_input,
            dragging_slider: None,
            home_hero_slider_bounds: Rc::new(Cell::new(Bounds::default())),
            details_hero_slider_bounds: Rc::new(Cell::new(Bounds::default())),
            home_card_slider_bounds: Rc::new(Cell::new(Bounds::default())),
            _subs: vec![sub_custom_player],
        };
        if tab == SettingsTab::Engine {
            this.refresh_engine_and_app_checks(cx);
        }
        this
    }

    fn flash_saved(&mut self, cx: &mut Context<Self>) {
        self.saved_flash = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(2)).await;
            let _ = this.update(cx, |this, cx| {
                this.saved_flash = false;
                cx.notify();
            });
        })
        .detach();
    }

    fn refresh_engine_and_app_checks(&mut self, cx: &mut Context<Self>) {
        self.mpv_status = mpv_runner::detect_mpv_status();
        self.libmpv_status = mpv_runner::detect_libmpv_status();
        self.system_players = mpv_runner::detect_system_players();
        if self.mpv_latest.is_none() && !self.mpv_checking {
            self.check_mpv_update(cx);
        }
        if self.libmpv_latest.is_none() && !self.libmpv_checking {
            self.check_libmpv_update(cx);
        }
        cx.notify();
    }

    fn rescan_system_players(&mut self, cx: &mut Context<Self>) {
        self.system_players = mpv_runner::detect_system_players();
        cx.notify();
    }

    fn save_custom_player_path(&mut self, cx: &mut Context<Self>) {
        let raw = self.custom_player_input.read(cx).text().trim().to_string();
        let cleaned = raw.trim_matches('"').trim_matches('\'').to_string();
        if cleaned.is_empty() {
            self.app_state.update(cx, |s, cx| {
                s.show_toast(tr("Enter an executable path before saving custom player"), true, cx);
            });
            return;
        }
        if !std::path::Path::new(&cleaned).is_file() {
            self.app_state.update(cx, |s, cx| {
                s.show_toast(
                    trf("Custom player executable not found: {}", &[&cleaned]),
                    true,
                    cx,
                );
            });
            return;
        }
        self.app_state.update(cx, |s, cx| {
            s.mpv_settings.custom_player_path = cleaned;
            s.mpv_settings.external_player_id = "custom".to_string();
            if let Err(err) = s.cache.set_mpv_settings(&s.mpv_settings) {
                s.show_toast(trf("Failed saving custom player setting: {}", &[&format!("{err:#}")]), true, cx);
                return;
            }
            cx.notify();
        });
        self.flash_saved(cx);
    }

    /// Where libmpv comes from the system's packages (Linux), say so instead of checking for or
    /// downloading a release, which doesn't exist there. Returns whether it did.
    fn show_libmpv_package_hint(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(hint) = mpv_runner::libmpv_package_hint() else {
            return false;
        };
        self.libmpv_status = mpv_runner::detect_libmpv_status();
        self.libmpv_msg = Some(if self.libmpv_status.available {
            (
                tr("Uses your system's libmpv. Your package manager keeps it up to date.").into(),
                false,
            )
        } else {
            (hint.into(), true)
        });
        cx.notify();
        true
    }

    fn check_libmpv_update(&mut self, cx: &mut Context<Self>) {
        if self.libmpv_checking || self.show_libmpv_package_hint(cx) {
            return;
        }
        self.libmpv_status = mpv_runner::detect_libmpv_status();
        self.libmpv_checking = true;
        self.libmpv_msg = None;
        cx.notify();

        cx.spawn(async move |this, cx| {
            let res = crate::tokio_rt::run_tokio(async move {
                mpv_runner::check_latest_libmpv_release().await
            })
            .await;

            let _ = this.update(cx, |this, cx| {
                this.libmpv_checking = false;
                this.libmpv_status = mpv_runner::detect_libmpv_status();
                match res {
                    Ok(rel) => {
                        let msg = if !this.libmpv_status.available {
                            trf("Ready to install inbuilt libmpv {}", &[&rel.tag_name])
                        } else if this
                            .libmpv_status
                            .version
                            .as_deref()
                            .map(|v| crate::backend::app_updater::is_newer_semver(&rel.tag_name, v))
                            .unwrap_or(false)
                        {
                            trf("Inbuilt engine update available: {}", &[&rel.tag_name])
                        } else {
                            trf("Inbuilt libmpv ready ({})", &[&rel.tag_name])
                        };
                        this.libmpv_latest = Some(rel);
                        this.libmpv_msg = Some((msg, false));
                    }
                    Err(e) => {
                        this.libmpv_msg = Some((crate::backend::jellyfin::user_facing_error(&e), true));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn install_or_update_libmpv(&mut self, cx: &mut Context<Self>) {
        if self.libmpv_installing || self.show_libmpv_package_hint(cx) {
            return;
        }
        self.libmpv_installing = true;
        self.libmpv_msg = Some((tr("Downloading & installing inbuilt libmpv engine...").into(), false));
        let cached = self.libmpv_latest.clone();
        cx.notify();

        cx.spawn(async move |this, cx| {
            let res = crate::tokio_rt::run_tokio(async move {
                let rel = match cached {
                    Some(r) => r,
                    None => mpv_runner::check_latest_libmpv_release().await?,
                };
                let status = mpv_runner::install_or_update_libmpv(&rel).await?;
                anyhow::Ok((rel, status))
            })
            .await;

            let _ = this.update(cx, |this, cx| {
                this.libmpv_installing = false;
                match res {
                    Ok((rel, status)) => {
                        this.libmpv_status = status;
                        this.libmpv_latest = Some(rel.clone());
                        this.libmpv_msg = Some((
                            trf("Inbuilt libmpv {} installed cleanly", &[&rel.tag_name]),
                            false,
                        ));
                        this.flash_saved(cx);
                    }
                    Err(e) => {
                        this.libmpv_status = mpv_runner::detect_libmpv_status();
                        this.libmpv_msg = Some((crate::backend::jellyfin::user_facing_error(&e), true));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn check_mpv_update(&mut self, cx: &mut Context<Self>) {
        if self.mpv_checking {
            return;
        }
        self.mpv_status = mpv_runner::detect_mpv_status();
        self.mpv_checking = true;
        self.mpv_msg = None;
        cx.notify();

        cx.spawn(async move |this, cx| {
            let res = crate::tokio_rt::run_tokio(async move {
                mpv_runner::check_latest_mpv_release().await
            })
            .await;

            let _ = this.update(cx, |this, cx| {
                this.mpv_checking = false;
                this.mpv_status = mpv_runner::detect_mpv_status();
                match res {
                    Ok(rel) => {
                        let has_upd = mpv_runner::mpv_update_available(&this.mpv_status, &rel);
                        let msg = if this.mpv_status.path.is_none() {
                            trf("Ready to install MPV {}", &[&rel.tag_name])
                        } else if has_upd {
                            trf("Update available: MPV {}", &[&rel.tag_name])
                        } else {
                            trf("MPV is up to date ({})", &[&rel.tag_name])
                        };
                        this.mpv_latest = Some(rel);
                        this.mpv_msg = Some((msg, false));
                    }
                    Err(e) => {
                        this.mpv_msg = Some((crate::backend::jellyfin::user_facing_error(&e), true));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn install_or_update_mpv(&mut self, cx: &mut Context<Self>) {
        if self.mpv_installing {
            return;
        }
        self.mpv_installing = true;
        self.mpv_msg = Some((tr("Downloading & installing official MPV...").into(), false));
        let cached_release = self.mpv_latest.clone();
        cx.notify();

        cx.spawn(async move |this, cx| {
            let res = crate::tokio_rt::run_tokio(async move {
                let rel = match cached_release {
                    Some(r) => r,
                    None => mpv_runner::check_latest_mpv_release().await?,
                };
                let status = mpv_runner::install_or_update_mpv(&rel).await?;
                anyhow::Ok((rel, status))
            })
            .await;

            let _ = this.update(cx, |this, cx| {
                this.mpv_installing = false;
                match res {
                    Ok((rel, status)) => {
                        this.mpv_status = status;
                        this.mpv_latest = Some(rel.clone());
                        this.mpv_msg = Some((
                            trf("Installed MPV {} cleanly", &[&rel.tag_name]),
                            false,
                        ));
                        this.flash_saved(cx);
                    }
                    Err(e) => {
                        this.mpv_status = mpv_runner::detect_mpv_status();
                        this.mpv_msg = Some((crate::backend::jellyfin::user_facing_error(&e), true));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn update_slider_from_x(&mut self, slider: ThemeSlider, mouse_x: Pixels, cx: &mut Context<Self>) {
        let (bounds, min_pct, max_pct) = match slider {
            ThemeSlider::HomeHeroHeight => (
                self.home_hero_slider_bounds.get(),
                HERO_HEIGHT_PCT_MIN as f32,
                HERO_HEIGHT_PCT_MAX as f32,
            ),
            ThemeSlider::DetailsHeroHeight => (
                self.details_hero_slider_bounds.get(),
                HERO_HEIGHT_PCT_MIN as f32,
                HERO_HEIGHT_PCT_MAX as f32,
            ),
            ThemeSlider::HomeCardSize => (
                self.home_card_slider_bounds.get(),
                HOME_CARD_PCT_MIN as f32,
                HOME_CARD_PCT_MAX as f32,
            ),
        };
        let w: f32 = bounds.size.width.into();
        if w <= 4.0 {
            return;
        }
        let left: f32 = bounds.origin.x.into();
        let mx: f32 = mouse_x.into();
        let frac = ((mx - left) / w).clamp(0.0, 1.0);
        let next_val = (min_pct + frac * (max_pct - min_pct)).round() as u8;
        let current = match slider {
            ThemeSlider::HomeHeroHeight => {
                self.app_state.read(cx).home_prefs.normalized().home_hero_height_pct
            }
            ThemeSlider::DetailsHeroHeight => {
                self.app_state.read(cx).home_prefs.normalized().details_hero_height_pct
            }
            ThemeSlider::HomeCardSize => {
                self.app_state.read(cx).home_prefs.normalized().home_card_size_pct
            }
        };
        if next_val != current {
            self.app_state.update(cx, |s, cx| match slider {
                ThemeSlider::HomeHeroHeight => s.set_home_hero_height_pct(next_val, cx),
                ThemeSlider::DetailsHeroHeight => s.set_details_hero_height_pct(next_val, cx),
                ThemeSlider::HomeCardSize => s.set_home_card_size_pct(next_val, cx),
            });
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_hero_height_slider_row(
        &self,
        id_prefix: &'static str,
        title: &'static str,
        subtitle: &'static str,
        pct: u8,
        slider_kind: ThemeSlider,
        bounds_slot: Rc<Cell<Bounds<Pixels>>>,
        metrics: &DisplayMetrics,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let (lo, hi, usual) = slider_kind.size_range();
        let frac = (pct.clamp(lo, hi) - lo) as f32 / (hi - lo) as f32;
        let reset_id = SharedString::from(format!("{id_prefix}-reset"));
        let slider_id = SharedString::from(format!("{id_prefix}-slider"));
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(metrics.s(14.)))
            .child(
                div()
                    .flex_1()
                    .min_w(px(metrics.s(220.)))
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(metrics.s(8.)))
                            .child(
                                div()
                                    .text_size(px(metrics.t(13.)))
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(colors::text_primary())
                                    .child(title),
                            )
                            .when(pct != usual, |r| {
                                r.child(
                                    div()
                                        .id(reset_id)
                                        .cursor(CursorStyle::PointingHand)
                                        .size(px(metrics.s(20.)))
                                        .rounded(radii::pill())
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .hover(|s| s.bg(colors::pill_hover()))
                                        .on_press(cx.listener(move |this, _, _, cx| {
                                            this.app_state.update(cx, |s, cx| match slider_kind {
                                                ThemeSlider::HomeHeroHeight => {
                                                    s.set_home_hero_height_pct(HERO_HEIGHT_PCT_DEFAULT, cx)
                                                }
                                                ThemeSlider::DetailsHeroHeight => {
                                                    s.set_details_hero_height_pct(HERO_HEIGHT_PCT_DEFAULT, cx)
                                                }
                                                ThemeSlider::HomeCardSize => {
                                                    s.set_home_card_size_pct(HOME_CARD_PCT_DEFAULT, cx)
                                                }
                                            });
                                            this.flash_saved(cx);
                                        }))
                                        .child(icon(IconName::RotateCcw, metrics.s(11.), colors::text_muted())),
                                )
                            }),
                    )
                    .child(
                        div()
                            .text_size(px(metrics.t(11.)))
                            .text_color(colors::text_subtle())
                            .child(subtitle),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(metrics.s(10.)))
                    .child(
                        div()
                            .w(px(metrics.s(46.)))
                            .py(px(metrics.s(4.)))
                            .rounded(px(metrics.s(6.)))
                            .bg(colors::surface())
                            .border_1()
                            .border_color(colors::border_subtle())
                            .flex()
                            .items_center()
                            .justify_center()
                            .font_family(theme::FONT_MONO)
                            .text_size(px(metrics.t(11.)))
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(colors::text_primary())
                            .child(format!("{}%", pct)),
                    )
                    .child(
                        div()
                            .id(slider_id)
                            .cursor(CursorStyle::PointingHand)
                            .relative()
                            .w(px(metrics.s(156.)))
                            .h(px(metrics.s(26.)))
                            .flex()
                            .items_center()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                                    cx.stop_propagation();
                                    this.dragging_slider = Some(slider_kind);
                                    this.update_slider_from_x(slider_kind, ev.position.x, cx);
                                }),
                            )
                            .child(SliderBoundsTracker { slot: bounds_slot })
                            .child(
                                div()
                                    .w_full()
                                    .h(px(metrics.s(5.)))
                                    .rounded(radii::pill())
                                    .bg(colors::pill_surface())
                                    .border_1()
                                    .border_color(colors::border_faint())
                                    .overflow_hidden()
                                    .child(
                                        div()
                                            .h_full()
                                            .w(gpui::relative(frac))
                                            .bg(colors::accent()),
                                    ),
                            )
                            .child(
                                div()
                                    .absolute()
                                    .inset_0()
                                    .flex()
                                    .items_center()
                                    .child(div().w(gpui::relative(frac)).h(px(1.)))
                                    .child(
                                        div()
                                            .ml(px(-metrics.s(14.) * frac))
                                            .size(px(metrics.s(14.)))
                                            .rounded(radii::pill())
                                            .bg(colors::surface())
                                            .border_2()
                                            .border_color(colors::accent())
                                            .shadow_sm(),
                                    ),
                            ),
                    ),
            )
    }

    fn render_top_bar_collections_section(
        &self,
        ui_scale: f32,
        metrics: &DisplayMetrics,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let state = self.app_state.read(cx);
        let nav_views = state.ordered_nav_views();
        let total = nav_views.len();
        let has_customization = !state.home_prefs.hidden_nav_views.is_empty()
            || !state.home_prefs.nav_view_order.is_empty();
        let rst_t = transitions::is_hover_animated("st-nav-reset");

        div()
            .flex()
            .flex_col()
            .gap(px(metrics.s(10.)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(metrics.s(12.)))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(metrics.s(2.)))
                            .child(
                                div()
                                    .text_size(px(metrics.t(12.)))
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(colors::text_muted())
                                    .child(tr("Top bar collections")),
                            )
                            .child(
                                div()
                                    .text_size(px(metrics.t(11.)))
                                    .text_color(colors::text_subtle())
                                    .child(tr("Choose which server collections appear as tabs in the top bar (Home stays pinned)")),
                            ),
                    )
                    .when(has_customization, |r| {
                        r.child(
                            div()
                                .id("st-nav-reset")
                                .relative()
                                .cursor(CursorStyle::PointingHand)
                                .px(px(metrics.s(11.)))
                                .py(px(metrics.s(5.)))
                                .flex()
                                .items_center()
                                .gap(px(metrics.s(5.)))
                                .text_size(px(metrics.t(11.)))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(lerp_hsla(
                                    colors::text_secondary(),
                                    colors::text_primary(),
                                    rst_t,
                                ))
                                .on_point(|hovered, window, cx| {
                                    transitions::set_target(
                                        "st-nav-reset",
                                        if *hovered { 1.0 } else { 0.0 },
                                        170,
                                        window,
                                        cx,
                                    );
                                })
                                .on_press(cx.listener(|this, _, _, cx| {
                                    this.app_state.update(cx, |s, cx| {
                                        s.reset_nav_views(cx);
                                    });
                                    this.flash_saved(cx);
                                }))
                                .child(hover_pill_layer(rst_t, 1.5 * ui_scale, radii::pill(), lerp_hsla(
                                        colors::pill_surface(),
                                        colors::pill_hover(),
                                        rst_t,
                                    )))
                                .child(icon(
                                    IconName::RotateCw,
                                    metrics.s(11.),
                                    lerp_hsla(
                                        colors::text_muted(),
                                        colors::text_primary(),
                                        rst_t,
                                    ),
                                ))
                                .child(tr("Show All")),
                        )
                    }),
            )
            .map(|col| {
                if nav_views.is_empty() {
                    return col.child(
                        div()
                            .p(px(metrics.s(14.)))
                            .rounded(radii::control())
                            .bg(colors::modal_wizard())
                            .border_1()
                            .border_color(colors::border_faint())
                            .text_size(px(metrics.t(12.)))
                            .text_color(colors::text_muted())
                            .child(tr("No server collections loaded yet. Connect to a Jellyfin server to manage tabs.")),
                    );
                }

                col.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(metrics.s(8.)))
                        .children(nav_views.into_iter().enumerate().map(|(idx, (view, enabled))| {
                            let vid = view.id.clone();
                            let vid_up = view.id.clone();
                            let vid_dn = view.id.clone();
                            let vid_tog = view.id.clone();
                            let can_up = idx > 0;
                            let can_down = idx + 1 < total;
                            let ic = match classify_library(&view) {
                                ViewCategory::Movies => IconName::Film,
                                ViewCategory::TvShows => IconName::Tv,
                                ViewCategory::YouTube => IconName::Video,
                                ViewCategory::Music => IconName::Music,
                                ViewCategory::Playlists => IconName::Layers,
                                ViewCategory::LiveTv => IconName::Radio,
                                _ => IconName::FolderTree,
                            };
                            let kind_label = view
                                .collection_type
                                .as_deref()
                                .filter(|s| !s.trim().is_empty())
                                .unwrap_or("custom")
                                .to_string();

                            let up_key = format!("st-nav-up-{}", idx);
                            let up_key_h = up_key.clone();
                            let up_t = if can_up {
                                transitions::is_hover_animated(&up_key)
                            } else {
                                0.0
                            };
                            let dn_key = format!("st-nav-dn-{}", idx);
                            let dn_key_h = dn_key.clone();
                            let dn_t = if can_down {
                                transitions::is_hover_animated(&dn_key)
                            } else {
                                0.0
                            };
                            let tog_key = format!("st-nav-tog-{}", idx);
                            let tog_key_h = tog_key.clone();
                            let tog_t = transitions::is_hover_animated(&tog_key);

                            div()
                                .id(SharedString::from(format!("st-nav-row-{}", vid)))
                                .px(px(metrics.s(14.)))
                                .py(px(metrics.s(10.)))
                                .rounded(radii::control())
                                .bg(if enabled {
                                    colors::ink_alpha(0.05)
                                } else {
                                    colors::modal_wizard()
                                })
                                .border_1()
                                .border_color(if enabled {
                                    colors::border_medium()
                                } else {
                                    colors::border_faint()
                                })
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(metrics.s(12.)))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .items_center()
                                        .gap(px(metrics.s(10.)))
                                        .child(icon(
                                            ic,
                                            metrics.s(15.),
                                            if enabled {
                                                colors::text_primary()
                                            } else {
                                                colors::text_muted()
                                            },
                                        ))
                                        .child(
                                            div()
                                                .text_size(px(metrics.t(13.)))
                                                .font_weight(gpui::FontWeight::BOLD)
                                                .text_color(if enabled {
                                                    colors::text_primary()
                                                } else {
                                                    colors::text_muted()
                                                })
                                                .truncate()
                                                .child(ellipsis(view.name)),
                                        )
                                        .child(
                                            div()
                                                .flex_shrink_0()
                                                .px(px(metrics.s(7.)))
                                                .py(px(metrics.s(1.5)))
                                                .rounded(radii::pill())
                                                .bg(colors::pill_surface())
                                                .font_family(theme::FONT_MONO)
                                                .text_size(px(metrics.t(10.)))
                                                .text_color(colors::text_subtle())
                                                .child(kind_label),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex_shrink_0()
                                        .flex()
                                        .items_center()
                                        .gap(px(metrics.s(6.)))
                                        .child(
                                            div()
                                                .id(SharedString::from(up_key))
                                                .relative()
                                                .size(px(metrics.s(28.)))
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .font_family(theme::FONT_MONO)
                                                .text_size(px(metrics.t(12.)))
                                                .text_color(if can_up {
                                                    colors::text_primary()
                                                } else {
                                                    colors::text_subtle()
                                                })
                                                .when(can_up, |d| {
                                                    d.cursor(CursorStyle::PointingHand)
                                                        .on_point(move |hovered, window, cx| {
                                                            transitions::set_target(
                                                                &up_key_h,
                                                                if *hovered { 1.0 } else { 0.0 },
                                                                165,
                                                                window,
                                                                cx,
                                                            );
                                                        })
                                                        .on_press(cx.listener(move |this, _, _, cx| {
                                                            let id = vid_up.clone();
                                                            this.app_state.update(cx, |s, cx| {
                                                                s.move_nav_view(&id, -1, cx);
                                                            });
                                                            this.flash_saved(cx);
                                                        }))
                                                })
                                                .child(hover_pill_layer(up_t, 1.2 * ui_scale, px(metrics.s(8.)), lerp_hsla(
                                                        colors::pill_surface(),
                                                        colors::pill_hover(),
                                                        up_t,
                                                    )))
                                                .child("↑"),
                                        )
                                        .child(
                                            div()
                                                .id(SharedString::from(dn_key))
                                                .relative()
                                                .size(px(metrics.s(28.)))
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .font_family(theme::FONT_MONO)
                                                .text_size(px(metrics.t(12.)))
                                                .text_color(if can_down {
                                                    colors::text_primary()
                                                } else {
                                                    colors::text_subtle()
                                                })
                                                .when(can_down, |d| {
                                                    d.cursor(CursorStyle::PointingHand)
                                                        .on_point(move |hovered, window, cx| {
                                                            transitions::set_target(
                                                                &dn_key_h,
                                                                if *hovered { 1.0 } else { 0.0 },
                                                                165,
                                                                window,
                                                                cx,
                                                            );
                                                        })
                                                        .on_press(cx.listener(move |this, _, _, cx| {
                                                            let id = vid_dn.clone();
                                                            this.app_state.update(cx, |s, cx| {
                                                                s.move_nav_view(&id, 1, cx);
                                                            });
                                                            this.flash_saved(cx);
                                                        }))
                                                })
                                                .child(hover_pill_layer(dn_t, 1.2 * ui_scale, px(metrics.s(8.)), lerp_hsla(
                                                        colors::pill_surface(),
                                                        colors::pill_hover(),
                                                        dn_t,
                                                    )))
                                                .child("↓"),
                                        )
                                        .child(
                                            div()
                                                .id(SharedString::from(tog_key))
                                                .relative()
                                                .cursor(CursorStyle::PointingHand)
                                                .px(px(metrics.s(12.)))
                                                .py(px(metrics.s(5.)))
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .text_size(px(metrics.t(11.)))
                                                .font_weight(gpui::FontWeight::BOLD)
                                                .text_color(if enabled {
                                                    colors::emerald_light()
                                                } else {
                                                    lerp_hsla(
                                                        colors::text_muted(),
                                                        colors::text_primary(),
                                                        tog_t,
                                                    )
                                                })
                                                .on_point(move |hovered, window, cx| {
                                                    transitions::set_target(
                                                        &tog_key_h,
                                                        if *hovered { 1.0 } else { 0.0 },
                                                        165,
                                                        window,
                                                        cx,
                                                    );
                                                })
                                                .on_press(cx.listener(move |this, _, _, cx| {
                                                    let id = vid_tog.clone();
                                                    this.app_state.update(cx, |s, cx| {
                                                        s.set_nav_view_visible(&id, !enabled, cx);
                                                    });
                                                    this.flash_saved(cx);
                                                }))
                                                .child(hover_pill_layer(tog_t, 1.5 * ui_scale, radii::pill(), if enabled {
                                                        lerp_hsla(
                                                            colors::emerald_tint(),
                                                            colors::with_alpha(colors::emerald(), 0.21),
                                                            tog_t,
                                                        )
                                                    } else {
                                                        lerp_hsla(
                                                            colors::pill_surface(),
                                                            colors::pill_hover(),
                                                            tog_t,
                                                        )
                                                    }))
                                                .child(if enabled { tr("Visible") } else { tr("Hidden") }),
                                        ),
                                )
                        })),
                )
            })
    }
}

impl SettingsModal {
    /// The Shows tab's Next Up, which the Home layout above doesn't cover.
    /// A titled card with an on/off pill, under a small section heading.
    #[allow(clippy::too_many_arguments)]
    /// The interface language: each language by its own name, so it can be found in any.
    fn render_language_row(
        &self,
        metrics: &DisplayMetrics,
        ui_scale: f32,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let current = crate::i18n::language();
        div()
            .flex()
            .flex_col()
            .gap(px(metrics.s(10.)))
            .child(
                div()
                    .text_size(px(metrics.t(12.)))
                    .font_weight(gpui::FontWeight::BOLD)
                    .text_color(colors::text_muted())
                    .child(tr("Interface language")),
            )
            .child(
                div()
                    .px(px(metrics.s(14.)))
                    .py(px(metrics.s(11.)))
                    .rounded(radii::control())
                    .bg(colors::ink_alpha(0.05))
                    .border_1()
                    .border_color(colors::border_medium())
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(metrics.s(12.)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(metrics.s(2.)))
                            .child(
                                div()
                                    .text_size(px(metrics.t(13.)))
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(colors::text_primary())
                                    .child(tr("Language")),
                            )
                            .child(
                                div()
                                    .text_size(px(metrics.t(11.)))
                                    .text_color(colors::text_subtle())
                                    .child(tr("Menus, buttons and messages. Titles and synopses come from your server.")),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(metrics.s(6.)))
                            .children(crate::i18n::Language::ALL.into_iter().map(|lang| {
                                option_pill(
                                    SharedString::from(format!("st-ui-lang-{}", lang.code())),
                                    lang.native_name(),
                                    lang == current,
                                    ui_scale,
                                    cx.listener(move |this, _, _, cx| {
                                        this.app_state
                                            .update(cx, |s, cx| s.set_ui_language(lang, cx));
                                        this.flash_saved(cx);
                                    }),
                                )
                            })),
                    ),
            )
    }

    fn render_switch_row(
        &self,
        heading: &'static str,
        tog_key: &'static str,
        title: &'static str,
        subtitle: &'static str,
        visible: bool,
        (on_label, off_label): (&'static str, &'static str),
        toggle: fn(&mut CrustyFinState, bool, &mut Context<CrustyFinState>),
        metrics: &DisplayMetrics,
        ui_scale: f32,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let tog_t = transitions::is_hover_animated(tog_key);
        div()
            .flex()
            .flex_col()
            .gap(px(metrics.s(10.)))
            .child(
                div()
                    .text_size(px(metrics.t(12.)))
                    .font_weight(gpui::FontWeight::BOLD)
                    .text_color(colors::text_muted())
                    .child(heading),
            )
            .child(
                div()
                    .px(px(metrics.s(14.)))
                    .py(px(metrics.s(11.)))
                    .rounded(radii::control())
                    .bg(if visible {
                        colors::ink_alpha(0.05)
                    } else {
                        colors::modal_wizard()
                    })
                    .border_1()
                    .border_color(if visible {
                        colors::border_medium()
                    } else {
                        colors::border_faint()
                    })
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(metrics.s(12.)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(metrics.s(2.)))
                            .child(
                                div()
                                    .text_size(px(metrics.t(13.)))
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(if visible {
                                        colors::text_primary()
                                    } else {
                                        colors::text_muted()
                                    })
                                    .child(title),
                            )
                            .child(
                                div()
                                    .text_size(px(metrics.t(11.)))
                                    .text_color(colors::text_subtle())
                                    .child(subtitle),
                            ),
                    )
                    .child(
                        div()
                            .id(tog_key)
                            .relative()
                            .cursor(CursorStyle::PointingHand)
                            .px(px(metrics.s(12.)))
                            .py(px(metrics.s(5.)))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(metrics.t(11.)))
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(if visible {
                                colors::emerald_light()
                            } else {
                                lerp_hsla(colors::text_muted(), colors::text_primary(), tog_t)
                            })
                            .on_point(move |hovered, window, cx| {
                                transitions::set_target(
                                    tog_key,
                                    if *hovered { 1.0 } else { 0.0 },
                                    165,
                                    window,
                                    cx,
                                );
                            })
                            .on_press(cx.listener(move |this, _, _, cx| {
                                this.app_state.update(cx, |s, cx| toggle(s, !visible, cx));
                                this.flash_saved(cx);
                            }))
                            .child(hover_pill_layer(tog_t, 1.5 * ui_scale, radii::pill(), if visible {
                                    lerp_hsla(
                                        colors::emerald_tint(),
                                        colors::with_alpha(colors::emerald(), 0.21),
                                        tog_t,
                                    )
                                } else {
                                    lerp_hsla(colors::pill_surface(), colors::pill_hover(), tog_t)
                                }))
                            .child(if visible { on_label } else { off_label }),
                    ),
            )
    }
}

impl Render for SettingsModal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let st = self.app_state.read(cx);
        let active_session = st.active_session.clone();
        let prefs = st.media_prefs.clone();
        let home_prefs = st.home_prefs.normalized();
        let fed_sync_watched = st.federation_settings.sync_watched;
        let fed_sync_favorites = st.federation_settings.sync_favorites;
        let fed_by_type = st.federation_settings.combine_libraries_by_type;
        let fed_best_only = st.federation_settings.best_copy_only;
        let vp = window.viewport_size();
        let metrics = DisplayMetrics::compute_for(vp.width.into(), vp.height.into(), &home_prefs).larger(1.35);
        let ui_scale = metrics.scale;
        let mpv = st.mpv_settings.clone();
        let profile_label = active_session
            .as_ref()
            .map(|s| s.username.clone())
            .unwrap_or_else(|| tr("Current User").to_string());

        super::modal_backdrop("settings-backdrop")
            .items_center()
            .p(px(metrics.s(24.)))
            .on_mouse_move(cx.listener(|this, ev: &gpui::MouseMoveEvent, _, cx| {
                if let Some(slider) = this.dragging_slider {
                    this.update_slider_from_x(slider, ev.position.x, cx);
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if this.dragging_slider.take().is_some() {
                        this.flash_saved(cx);
                        cx.notify();
                    }
                }),
            )
            .child(
                div()
                    .id("settings-panel")
                    .w(px(metrics.s(740.).min((metrics.vw - metrics.s(48.)).max(420.))))
                    .max_w_full()
                    // Fixed (not content-sized) height: a centred, content-sized panel moved the
                    // tab bar every time a tab was switched. The body below scrolls instead.
                    .h(px(metrics.s(800.).min((metrics.vh - metrics.s(48.)).max(400.))))
                    .rounded(radii::modal())
                    .bg(colors::surface())
                    .font_family(theme::interface_font())
                    .border_1()
                    .border_color(colors::border_subtle())
                    .shadow_2xl()
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    // Header
                    .child(
                        div()
                            .px(px(metrics.s(24.)))
                            .py(px(metrics.s(18.)))
                            .border_b_1()
                            .border_color(colors::border_faint())
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(metrics.s(12.)))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.))
                                    .flex()
                                    .items_center()
                                    .gap(px(metrics.s(10.)))
                                    .child(icon(IconName::Settings, metrics.s(17.), colors::text_secondary()))
                                    .child(
                                        div()
                                            .text_size(px(metrics.t(16.)))
                                            .font_weight(gpui::FontWeight::BOLD)
                                            .text_color(colors::text_primary())
                                            .child(tr("Settings & preferences")),
                                    )
                                    .when(self.saved_flash, |r| {
                                        r.child(
                                            div()
                                                .px(px(metrics.s(9.)))
                                                .py(px(metrics.s(2.)))
                                                .rounded(radii::pill())
                                                .bg(colors::emerald_tint())
                                                .border_1()
                                                .border_color(colors::emerald_border())
                                                .text_size(px(metrics.t(11.)))
                                                .font_weight(gpui::FontWeight::BOLD)
                                                .text_color(colors::emerald_light())
                                                .child(tr("Saved")),
                                        )
                                    }),
                            )
                            .child(
                                div()
                                    .id("settings-accounts")
                                    .flex_shrink_0()
                                    .cursor(CursorStyle::PointingHand)
                                    .h(px(metrics.s(32.)))
                                    .px(px(metrics.s(13.)))
                                    .rounded(radii::pill())
                                    .bg(colors::pill_surface())
                                    .border_1()
                                    .border_color(colors::border_subtle())
                                    .hover(|s| s.bg(colors::pill_hover()).border_color(colors::border_medium()))
                                    .flex()
                                    .items_center()
                                    .gap(px(metrics.s(7.)))
                                    .text_size(px(metrics.t(12.)))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(colors::text_primary())
                                    .on_press(cx.listener(|this, _, _, cx| {
                                        this.app_state
                                            .update(cx, |s, cx| s.open_profile_switcher(None, cx));
                                    }))
                                    .child(icon(IconName::Users, metrics.s(13.), colors::text_secondary()))
                                    .child(tr("Profiles & Servers")),
                            )
                            .child({
                                let close_t = transitions::is_hover_animated("settings-close");
                                div()
                                    .id("settings-close")
                                    .relative()
                                    .flex_shrink_0()
                                    .cursor(CursorStyle::PointingHand)
                                    .size(px(metrics.s(32.)))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .on_point(|hovered, window, cx| {
                                        transitions::set_target(
                                            "settings-close",
                                            if *hovered { 1.0 } else { 0.0 },
                                            165,
                                            window,
                                            cx,
                                        );
                                    })
                                    .on_press(cx.listener(|this, _, _, cx| {
                                        this.app_state.update(cx, |s, cx| {
                                            s.dismiss_settings_modal(cx);
                                        });
                                    }))
                                    .child(hover_pill_layer(close_t, 1.5 * ui_scale, radii::pill(), lerp_hsla(
                                            colors::pill_surface(),
                                            colors::pill_hover(),
                                            close_t,
                                        )))
                                    .child(icon(
                                        IconName::X,
                                        metrics.s(15.),
                                        lerp_hsla(
                                            colors::text_secondary(),
                                            colors::text_primary(),
                                            close_t,
                                        ),
                                    ))
                            }),
                    )
                    // Tabs bar
                    .child(
                        div()
                            .px(px(metrics.s(24.)))
                            .py(px(metrics.s(12.)))
                            .border_b_1()
                            .border_color(colors::border_faint())
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(metrics.s(8.)))
                            .child(settings_tab_btn("st-t-home", tr("Home & Interface"), IconName::Home, self.tab == SettingsTab::HomeLayout, ui_scale, cx.listener(|this, _, _, cx| {
                                this.tab = SettingsTab::HomeLayout;
                                cx.notify();
                            })))
                            .child(settings_tab_btn("st-t-pref", tr("Audio & Subtitles"), IconName::Languages, self.tab == SettingsTab::Preferences, ui_scale, cx.listener(|this, _, _, cx| {
                                this.tab = SettingsTab::Preferences;
                                cx.notify();
                            })))
                            .child(settings_tab_btn("st-t-eng", tr("MPV Engine & Hardware"), IconName::Cpu, self.tab == SettingsTab::Engine, ui_scale, cx.listener(|this, _, _, cx| {
                                this.tab = SettingsTab::Engine;
                                this.refresh_engine_and_app_checks(cx);
                            }))),
                    )
                    // Scrollable Body
                    .child(
                        div()
                            .id("settings-scroll-body")
                            .flex_1()
                            .scroll_list()
                            .p(px(metrics.s(24.)))
                            .flex()
                            .flex_col()
                            .gap(px(metrics.s(20.)))
                            .map(|body| match self.tab {
                                SettingsTab::Preferences => body
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap(px(10.))
                                            .child(
                                                div()
                                                    .text_size(px(crate::ui::theme::ft(12.)))
                                                    .font_weight(gpui::FontWeight::BOLD)
                                                    .text_color(colors::text_muted())
                                                    .child(tr("Preferred audio language")),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_wrap()
                                                    .gap(px(8.))
                                                    .children(AUDIO_LANGS.iter().map(|&(code, label)| {
                                                        let label = tr(label);
                                                        let active = prefs.preferred_audio_language == *code;
                                                        let c_str = (*code).to_string();
                                                        option_pill(
                                                            SharedString::from(format!("st-aud-{}", code)),
                                                            label,
                                                            active,
                                                            ui_scale,
                                                            cx.listener(move |this, _, _, cx| {
                                                                 this.app_state.update(cx, |s, cx| {
                                                                    s.media_prefs.preferred_audio_language = c_str.clone();
                                                                    s.save_media_prefs();
                                                                    cx.notify();
                                                                });
                                                                this.flash_saved(cx);
                                                            }),
                                                        )
                                                    })),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap(px(10.))
                                            .child(
                                                div()
                                                    .text_size(px(crate::ui::theme::ft(12.)))
                                                    .font_weight(gpui::FontWeight::BOLD)
                                                    .text_color(colors::text_muted())
                                                    .child(tr("Default subtitle behavior")),
                                            )
                                            .child(
                                                div()
                                                    .grid()
                                                    .grid_cols(2)
                                                    .gap(px(10.))
                                                    .child(sub_mode_card("auto", tr("Automatic"), tr("Only when the audio is in another language"), &prefs.default_subtitle_mode, cx))
                                                    .child(sub_mode_card("off", tr("Off"), tr("No subtitles by default"), &prefs.default_subtitle_mode, cx))
                                                    .child(sub_mode_card("forced", tr("Forced Only"), tr("Signs & foreign dialogue"), &prefs.default_subtitle_mode, cx))
                                                    .child(sub_mode_card("always", tr("Always On"), tr("Full subtitles automatically"), &prefs.default_subtitle_mode, cx)),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap(px(10.))
                                            .child(
                                                div()
                                                    .text_size(px(crate::ui::theme::ft(12.)))
                                                    .font_weight(gpui::FontWeight::BOLD)
                                                    .text_color(colors::text_muted())
                                                    .child(tr("Preferred subtitle language")),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_wrap()
                                                    .gap(px(8.))
                                                    .children(SUB_LANGS.iter().map(|&(code, label)| {
                                                        let label = tr(label);
                                                        let active = prefs.preferred_subtitle_language == *code;
                                                        let c_str = (*code).to_string();
                                                        option_pill(
                                                            SharedString::from(format!("st-sub-{}", code)),
                                                            label,
                                                            active,
                                                            ui_scale,
                                                            cx.listener(move |this, _, _, cx| {
                                                                this.app_state.update(cx, |s, cx| {
                                                                    s.media_prefs.preferred_subtitle_language = c_str.clone();
                                                                    s.save_media_prefs();
                                                                    cx.notify();
                                                                });
                                                                this.flash_saved(cx);
                                                            }),
                                                        )
                                                    })),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap(px(10.))
                                            .child(
                                                div()
                                                    .text_size(px(crate::ui::theme::ft(12.)))
                                                    .font_weight(gpui::FontWeight::BOLD)
                                                    .text_color(colors::text_muted())
                                                    .child(tr("Intros")),
                                            )
                                            .child(
                                                div()
                                                    .grid()
                                                    .grid_cols(2)
                                                    .gap(px(10.))
                                                    .child(intro_mode_card(false, tr("Ask to Skip"), tr("Show a Skip Intro button"), prefs.auto_skip_intros, cx))
                                                    .child(intro_mode_card(true, tr("Skip Automatically"), tr("Jump straight past intros"), prefs.auto_skip_intros, cx)),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(crate::ui::theme::ft(11.)))
                                                    .text_color(colors::text_muted())
                                                    .child(tr("Uses the intro timestamps your server provides, for example from the Intro Skipper plugin. Applies to the built-in player. When you skip an intro yourself, Autoflix asks whether to skip that show's intros automatically.")),
                                            )
                                            .when(!prefs.series_intro_choices.is_empty(), |col| {
                                                let mut shows: Vec<_> = prefs
                                                    .series_intro_choices
                                                    .iter()
                                                    .map(|(id, c)| (id.clone(), c.clone()))
                                                    .collect();
                                                shows.sort_by_key(|(_, c)| c.series_name.to_lowercase());
                                                col.child(
                                                    div()
                                                        .mt(px(6.))
                                                        .text_size(px(crate::ui::theme::ft(12.)))
                                                        .font_weight(gpui::FontWeight::BOLD)
                                                        .text_color(colors::text_muted())
                                                        .child(tr("Shows with their own setting")),
                                                )
                                                .child(
                                                    div()
                                                        .flex()
                                                        .flex_col()
                                                        .gap(px(6.))
                                                        .children(shows.into_iter().map(|(series_id, choice)| {
                                                            series_intro_row(series_id, choice, ui_scale, cx).into_any_element()
                                                        })),
                                                )
                                            }),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap(px(10.))
                                            .child(
                                                div()
                                                    .text_size(px(crate::ui::theme::ft(12.)))
                                                    .font_weight(gpui::FontWeight::BOLD)
                                                    .text_color(colors::text_muted())
                                                    .child(tr("Next episode")),
                                            )
                                            .child(
                                                div()
                                                    .grid()
                                                    .grid_cols(2)
                                                    .gap(px(10.))
                                                    .child(next_episode_card(true, tr("Play Automatically"), tr("Count down during the credits, then play it"), prefs.auto_play_next, cx))
                                                    .child(next_episode_card(false, tr("Stop After Episode"), tr("Offer the next episode without playing it"), prefs.auto_play_next, cx)),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(crate::ui::theme::ft(11.)))
                                                    .text_color(colors::text_muted())
                                                    .child(tr("Applies to the built-in player. Up next appears when the credits start (if your server has their timestamps) or near the end. Press N or the next button to skip ahead any time.")),
                                            ),
                                    )
                                    .when(cfg!(target_os = "windows"), |col| {
                                        col.child(
                                            div()
                                                .flex()
                                                .flex_col()
                                                .gap(px(10.))
                                                .child(
                                                    div()
                                                        .text_size(px(crate::ui::theme::ft(12.)))
                                                        .font_weight(gpui::FontWeight::BOLD)
                                                        .text_color(colors::text_muted())
                                                        .child(tr("Title bar while watching")),
                                                )
                                                .child(
                                                    div()
                                                        .grid()
                                                        .grid_cols(2)
                                                        .gap(px(10.))
                                                        .child(title_bar_card(false, tr("Always Show"), tr("Keep the title bar and its buttons"), prefs.hide_title_bar_during_playback, cx))
                                                        .child(title_bar_card(true, tr("Hide With Controls"), tr("Hide it whenever the player's controls hide"), prefs.hide_title_bar_during_playback, cx)),
                                                )
                                                .child(
                                                    div()
                                                        .text_size(px(crate::ui::theme::ft(11.)))
                                                        .text_color(colors::text_muted())
                                                        .child(tr("For watching or streaming in a window. Applies to the built-in player when the window isn't maximized; moving the mouse brings the title bar back.")),
                                                ),
                                        )
                                    })
                                    .when(crate::ui::components::pip_window::can_stay_on_top(), |col| {
                                        col.child(
                                            div()
                                                .flex()
                                                .flex_col()
                                                .gap(px(10.))
                                                .child(
                                                    div()
                                                        .text_size(px(crate::ui::theme::ft(12.)))
                                                        .font_weight(gpui::FontWeight::BOLD)
                                                        .text_color(colors::text_muted())
                                                        .child(tr("Picture-in-picture")),
                                                )
                                                .child(
                                                    div()
                                                        .grid()
                                                        .grid_cols(2)
                                                        .gap(px(10.))
                                                        .child(pip_on_top_card(true, tr("Keep on Top"), tr("Stay above other windows"), prefs.pip_on_top, cx))
                                                        .child(pip_on_top_card(false, tr("Normal Window"), tr("Let other windows cover it"), prefs.pip_on_top, cx)),
                                                )
                                                .child(
                                                    div()
                                                        .text_size(px(crate::ui::theme::ft(11.)))
                                                        .text_color(colors::text_muted())
                                                        .child(tr("The pin button at the top of the picture-in-picture window switches this too.")),
                                                ),
                                        )
                                    })
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap(px(10.))
                                            .child(
                                                div()
                                                    .text_size(px(crate::ui::theme::ft(12.)))
                                                    .font_weight(gpui::FontWeight::BOLD)
                                                    .text_color(colors::text_muted())
                                                    .child(tr("Unified library: watched state")),
                                            )
                                            .child(
                                                div()
                                                    .grid()
                                                    .grid_cols(2)
                                                    .gap(px(10.))
                                                    .child(sync_card(SyncChoice::Watched, true, tr("Sync Across Servers"), tr("Marking a title watched marks it on every server that has it"), fed_sync_watched, cx))
                                                    .child(sync_card(SyncChoice::Watched, false, tr("Each Server Separately"), tr("Only the server you watched on is updated"), fed_sync_watched, cx)),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(crate::ui::theme::ft(11.)))
                                                    .text_color(colors::text_muted())
                                                    .child(tr("Resume positions always stay with the copy you played. Separate copies on the same server share watched and favorite changes.")),
                                            )
                                            .child(div()
                                                .text_size(px(crate::ui::theme::ft(12.)))
                                                .font_weight(gpui::FontWeight::BOLD)
                                                .text_color(colors::text_muted())
                                                .child(tr("Unified library · favorites")))
                                            .child(div().grid().grid_cols(2).gap(px(10.))
                                                .child(sync_card(SyncChoice::Favorites, true, tr("Sync Across Servers"), tr("Change favorites on every linked server that has this title"), fed_sync_favorites, cx))
                                                .child(sync_card(SyncChoice::Favorites, false, tr("Each Server Separately"), tr("Change favorites on the selected version’s server"), fed_sync_favorites, cx)))
                                            .child(div()
                                                .text_size(px(crate::ui::theme::ft(12.)))
                                                .font_weight(gpui::FontWeight::BOLD)
                                                .text_color(colors::text_muted())
                                                .child(tr("Unified library · library tabs")))
                                            .child(div().grid().grid_cols(2).gap(px(10.))
                                                .child(combine_card(CombineChoice::LibrariesByType, false, tr("Same Name Together"), tr("Libraries of one kind and name share a tab"), fed_by_type, cx))
                                                .child(combine_card(CombineChoice::LibrariesByType, true, tr("Same Kind Together"), tr("Every movie library in one Movies tab, every show library in one Shows tab"), fed_by_type, cx)))
                                            .child(div()
                                                .text_size(px(crate::ui::theme::ft(12.)))
                                                .font_weight(gpui::FontWeight::BOLD)
                                                .text_color(colors::text_muted())
                                                .child(tr("Unified library · copies of a title")))
                                            .child(div().grid().grid_cols(2).gap(px(10.))
                                                .child(combine_card(CombineChoice::BestCopyOnly, false, tr("Every Version"), tr("Pick 4K, 1080p or another server's copy when you play"), fed_best_only, cx))
                                                .child(combine_card(CombineChoice::BestCopyOnly, true, tr("Best Quality Only"), tr("Only the sharpest copy is offered, then the highest bitrate"), fed_best_only, cx)))
                                            .child(
                                                div()
                                                    .text_size(px(crate::ui::theme::ft(11.)))
                                                    .text_color(colors::text_muted())
                                                    .child(tr("A title on several servers or in several libraries is always one card. Copies of the same quality all stay, so another server can play it when one is offline.")),
                                            ),
                                        ),
                                SettingsTab::HomeLayout => {
                                    let sec_count = home_prefs.sections.len();
                                    let cur_scale = home_prefs.ui_scale;
                                    let scale_pct = (ui_scale * 100.0).round() as i32;
                                    body
                                        .child(self.render_language_row(&metrics, ui_scale, cx))
                                        // 1. Per-User Homepage Sections & Drag-and-Drop Reordering
                                        .child(
                                            div()
                                                .flex()
                                                .flex_col()
                                                .gap(px(metrics.s(10.)))
                                                .child(
                                                    div()
                                                        .flex()
                                                        .items_center()
                                                        .justify_between()
                                                        .child(
                                                            div()
                                                                .flex()
                                                                .flex_col()
                                                                .gap(px(metrics.s(2.)))
                                                                .child(
                                                                    div()
                                                                        .text_size(px(metrics.t(12.)))
                                                                        .font_weight(gpui::FontWeight::BOLD)
                                                                        .text_color(colors::text_muted())
                                                                        .child(trf(
                                                                            "Homepage layout — {}",
                                                                            &[&profile_label.to_uppercase()],
                                                                        )),
                                                                )
                                                                .child(
                                                                    div()
                                                                        .text_size(px(metrics.t(11.)))
                                                                        .text_color(colors::text_subtle())
                                                                        .child(tr("Drag cards to reorder or toggle visibility")),
                                                                ),
                                                        )
                                                        .child({
                                                            let rst_t =
                                                                transitions::is_hover_animated("st-home-reset");
                                                            div()
                                                                .id("st-home-reset")
                                                                .relative()
                                                                .cursor(CursorStyle::PointingHand)
                                                                .px(px(metrics.s(11.)))
                                                                .py(px(metrics.s(5.)))
                                                                .flex()
                                                                .items_center()
                                                                .gap(px(metrics.s(5.)))
                                                                .text_size(px(metrics.t(11.)))
                                                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                                                .text_color(lerp_hsla(
                                                                    colors::text_secondary(),
                                                                    colors::text_primary(),
                                                                    rst_t,
                                                                ))
                                                                .on_point(|hovered, window, cx| {
                                                                    transitions::set_target(
                                                                        "st-home-reset",
                                                                        if *hovered { 1.0 } else { 0.0 },
                                                                        170,
                                                                        window,
                                                                        cx,
                                                                    );
                                                                })
                                                                .on_press(cx.listener(|this, _, _, cx| {
                                                                    this.app_state.update(cx, |s, cx| {
                                                                        s.reset_home_prefs(cx);
                                                                    });
                                                                    this.flash_saved(cx);
                                                                }))
                                                                .child(hover_pill_layer(rst_t, 1.5 * ui_scale, radii::pill(), lerp_hsla(
                                                                        colors::pill_surface(),
                                                                        colors::pill_hover(),
                                                                        rst_t,
                                                                    )))
                                                                .child(icon(
                                                                    IconName::RotateCw,
                                                                    metrics.s(11.),
                                                                    lerp_hsla(
                                                                        colors::text_muted(),
                                                                        colors::text_primary(),
                                                                        rst_t,
                                                                    ),
                                                                ))
                                                                .child(tr("Reset Default"))
                                                        }),
                                                )
                                                .child(
                                                    div()
                                                        .flex()
                                                        .flex_col()
                                                        .gap(px(metrics.s(8.)))
                                                        .children(home_prefs.sections.iter().enumerate().map(|(idx, sec)| {
                                                            let kind = sec.kind;
                                                            let enabled = sec.enabled;
                                                            let can_up = idx > 0;
                                                            let can_down = idx + 1 < sec_count;
                                                            let id_key = match kind {
                                                                HomeSectionKind::HeroSpotlight => "hero",
                                                                HomeSectionKind::ContinueWatching => "cw",
                                                                HomeSectionKind::RecentlyAddedMovies => "rec-mov",
                                                                HomeSectionKind::RecentlyAddedShows => "rec-shw",
                                                                HomeSectionKind::RecentlyAddedAll => "rec-all",
                                                                HomeSectionKind::NextUpEpisodes => "nextup",
                                                                HomeSectionKind::GenreShelves => "genres",
                                                            };
                                                            let grip_dot = || {
                                                                div()
                                                                    .size(px(metrics.s(3.)))
                                                                    .rounded(radii::pill())
                                                                    .bg(colors::text_subtle())
                                                            };

                                                            div()
                                                                .id(SharedString::from(format!("st-hsec-{}", id_key)))
                                                                .cursor(CursorStyle::OpenHand)
                                                                .px(px(metrics.s(14.)))
                                                                .py(px(metrics.s(11.)))
                                                                .rounded(radii::control())
                                                                .bg(if enabled {
                                                                    colors::ink_alpha(0.05)
                                                                } else {
                                                                    colors::modal_wizard()
                                                                })
                                                                .border_1()
                                                                .border_color(if enabled {
                                                                    colors::border_medium()
                                                                } else {
                                                                    colors::border_faint()
                                                                })
                                                                .hover(|s| s.border_color(colors::border_strong()))
                                                                .on_drag(
                                                                    DraggedHomeSection { index: idx, kind },
                                                                    move |dragged, _pos, _window, cx| {
                                                                        cx.new(|_| DragHomeSectionGhost {
                                                                            index: dragged.index,
                                                                            kind: dragged.kind,
                                                                            scale: ui_scale,
                                                                        })
                                                                    },
                                                                )
                                                                .drag_over::<DraggedHomeSection>(|style, _, _, _| {
                                                                    style
                                                                        .bg(colors::emerald_tint())
                                                                        .border_color(colors::emerald_light())
                                                                })
                                                                .on_drop::<DraggedHomeSection>(cx.listener(
                                                                    move |this, dragged: &DraggedHomeSection, _, cx| {
                                                                        this.app_state.update(cx, |s, cx| {
                                                                            s.move_home_section_to(dragged.index, idx, cx);
                                                                        });
                                                                        this.flash_saved(cx);
                                                                    },
                                                                ))
                                                                .flex()
                                                                .items_center()
                                                                .justify_between()
                                                                .gap(px(metrics.s(12.)))
                                                                .child(
                                                                    div()
                                                                        .flex_1()
                                                                        .min_w_0()
                                                                        .flex()
                                                                        .items_center()
                                                                        .gap(px(metrics.s(11.)))
                                                                        // 2x3 drag handle grip dots
                                                                        .child(
                                                                            div()
                                                                                .flex_shrink_0()
                                                                                .flex()
                                                                                .flex_col()
                                                                                .gap(px(metrics.s(2.5)))
                                                                                .child(
                                                                                    div()
                                                                                        .flex()
                                                                                        .gap(px(metrics.s(2.5)))
                                                                                        .child(grip_dot())
                                                                                        .child(grip_dot()),
                                                                                )
                                                                                .child(
                                                                                    div()
                                                                                        .flex()
                                                                                        .gap(px(metrics.s(2.5)))
                                                                                        .child(grip_dot())
                                                                                        .child(grip_dot()),
                                                                                )
                                                                                .child(
                                                                                    div()
                                                                                        .flex()
                                                                                        .gap(px(metrics.s(2.5)))
                                                                                        .child(grip_dot())
                                                                                        .child(grip_dot()),
                                                                                ),
                                                                        )
                                                                        .child(
                                                                            div()
                                                                                .flex_shrink_0()
                                                                                .size(px(metrics.s(26.)))
                                                                                .rounded(radii::pill())
                                                                                .bg(colors::pill_surface())
                                                                                .flex()
                                                                                .items_center()
                                                                                .justify_center()
                                                                                .font_family(theme::FONT_MONO)
                                                                                .text_size(px(metrics.t(11.)))
                                                                                .font_weight(gpui::FontWeight::BOLD)
                                                                                .text_color(colors::text_muted())
                                                                                .child(format!("{}", idx + 1)),
                                                                        )
                                                                        .child(
                                                                            div()
                                                                                .flex_1()
                                                                                .min_w_0()
                                                                                .flex()
                                                                                .flex_col()
                                                                                .gap(px(metrics.s(2.)))
                                                                                .child(
                                                                                    div()
                                                                                        .text_size(px(metrics.t(13.)))
                                                                                        .font_weight(gpui::FontWeight::BOLD)
                                                                                        .text_color(if enabled {
                                                                                            colors::text_primary()
                                                                                        } else {
                                                                                            colors::text_muted()
                                                                                        })
                                                                                        .child(kind.label()),
                                                                                )
                                                                                .child(
                                                                                    div()
                                                                                        .text_size(px(metrics.t(11.)))
                                                                                        .text_color(colors::text_subtle())
                                                                                        .child(kind.description()),
                                                                                ),
                                                                        ),
                                                                )
                                                                .child(
                                                                    div()
                                                                        .flex_shrink_0()
                                                                        .flex()
                                                                        .items_center()
                                                                        .gap(px(metrics.s(6.)))
                                                                        .child({
                                                                            let up_key = format!("st-hsec-up-{}", id_key);
                                                                            let up_key_h = up_key.clone();
                                                                            let up_t = if can_up {
                                                                                transitions::is_hover_animated(&up_key)
                                                                            } else {
                                                                                0.0
                                                                            };
                                                                            div()
                                                                                .id(SharedString::from(up_key))
                                                                                .relative()
                                                                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                                                                .size(px(metrics.s(28.)))
                                                                                .flex()
                                                                                .items_center()
                                                                                .justify_center()
                                                                                .font_family(theme::FONT_MONO)
                                                                                .text_size(px(metrics.t(12.)))
                                                                                .text_color(if can_up {
                                                                                    colors::text_primary()
                                                                                } else {
                                                                                    colors::text_subtle()
                                                                                })
                                                                                .when(can_up, |d| {
                                                                                    d.cursor(CursorStyle::PointingHand)
                                                                                        .on_point(move |hovered, window, cx| {
                                                                                            transitions::set_target(
                                                                                                &up_key_h,
                                                                                                if *hovered { 1.0 } else { 0.0 },
                                                                                                165,
                                                                                                window,
                                                                                                cx,
                                                                                            );
                                                                                        })
                                                                                        .on_press(cx.listener(move |this, _, _, cx| {
                                                                                            this.app_state.update(cx, |s, cx| {
                                                                                                s.move_home_section(idx, -1, cx);
                                                                                            });
                                                                                            this.flash_saved(cx);
                                                                                        }))
                                                                                })
                                                                                .child(hover_pill_layer(up_t, 1.2 * ui_scale, px(metrics.s(8.)), lerp_hsla(
                                                                                        colors::pill_surface(),
                                                                                        colors::pill_hover(),
                                                                                        up_t,
                                                                                    )))
                                                                                .child("↑")
                                                                        })
                                                                        .child({
                                                                            let dn_key = format!("st-hsec-dn-{}", id_key);
                                                                            let dn_key_h = dn_key.clone();
                                                                            let dn_t = if can_down {
                                                                                transitions::is_hover_animated(&dn_key)
                                                                            } else {
                                                                                0.0
                                                                            };
                                                                            div()
                                                                                .id(SharedString::from(dn_key))
                                                                                .relative()
                                                                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                                                                .size(px(metrics.s(28.)))
                                                                                .flex()
                                                                                .items_center()
                                                                                .justify_center()
                                                                                .font_family(theme::FONT_MONO)
                                                                                .text_size(px(metrics.t(12.)))
                                                                                .text_color(if can_down {
                                                                                    colors::text_primary()
                                                                                } else {
                                                                                    colors::text_subtle()
                                                                                })
                                                                                .when(can_down, |d| {
                                                                                    d.cursor(CursorStyle::PointingHand)
                                                                                        .on_point(move |hovered, window, cx| {
                                                                                            transitions::set_target(
                                                                                                &dn_key_h,
                                                                                                if *hovered { 1.0 } else { 0.0 },
                                                                                                165,
                                                                                                window,
                                                                                                cx,
                                                                                            );
                                                                                        })
                                                                                        .on_press(cx.listener(move |this, _, _, cx| {
                                                                                            this.app_state.update(cx, |s, cx| {
                                                                                                s.move_home_section(idx, 1, cx);
                                                                                            });
                                                                                            this.flash_saved(cx);
                                                                                        }))
                                                                                })
                                                                                .child(hover_pill_layer(dn_t, 1.2 * ui_scale, px(metrics.s(8.)), lerp_hsla(
                                                                                        colors::pill_surface(),
                                                                                        colors::pill_hover(),
                                                                                        dn_t,
                                                                                    )))
                                                                                .child("↓")
                                                                        })
                                                                        .child({
                                                                            let tog_key = format!("st-hsec-tog-{}", id_key);
                                                                            let tog_key_h = tog_key.clone();
                                                                            let tog_t = transitions::is_hover_animated(&tog_key);
                                                                            div()
                                                                                .id(SharedString::from(tog_key))
                                                                                .relative()
                                                                                .cursor(CursorStyle::PointingHand)
                                                                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                                                                .px(px(metrics.s(12.)))
                                                                                .py(px(metrics.s(5.)))
                                                                                .flex()
                                                                                .items_center()
                                                                                .justify_center()
                                                                                .text_size(px(metrics.t(11.)))
                                                                                .font_weight(gpui::FontWeight::BOLD)
                                                                                .text_color(if enabled {
                                                                                    colors::emerald_light()
                                                                                } else {
                                                                                    lerp_hsla(colors::text_muted(), colors::text_primary(), tog_t)
                                                                                })
                                                                                .on_point(move |hovered, window, cx| {
                                                                                    transitions::set_target(
                                                                                        &tog_key_h,
                                                                                        if *hovered { 1.0 } else { 0.0 },
                                                                                        165,
                                                                                        window,
                                                                                        cx,
                                                                                    );
                                                                                })
                                                                                .on_press(cx.listener(move |this, _, _, cx| {
                                                                                    this.app_state.update(cx, |s, cx| {
                                                                                        s.set_home_section_enabled(kind, !enabled, cx);
                                                                                    });
                                                                                    this.flash_saved(cx);
                                                                                }))
                                                                                .child(hover_pill_layer(tog_t, 1.5 * ui_scale, radii::pill(), if enabled {
                                                                                        lerp_hsla(
                                                                                            colors::emerald_tint(),
                                                                                            colors::with_alpha(colors::emerald(), 0.21),
                                                                                            tog_t,
                                                                                        )
                                                                                    } else {
                                                                                        lerp_hsla(
                                                                                            colors::pill_surface(),
                                                                                            colors::pill_hover(),
                                                                                            tog_t,
                                                                                        )
                                                                                    }))
                                                                                .child(if enabled { tr("Visible") } else { tr("Hidden") })
                                                                        }),
                                                                )
                                                        })),
                                                ),
                                        )
                                        .child(self.render_switch_row(
                                            tr("Home cards"),
                                            "st-home-hover-info-tog",
                                            tr("Info on hover"),
                                            tr("Rest the pointer on a Home card to see its synopsis and languages"),
                                            home_prefs.home_hover_info,
                                            (tr("On"), tr("Off")),
                                            CrustyFinState::set_home_hover_info,
                                            &metrics,
                                            ui_scale,
                                            cx,
                                        ))
                                        .child(self.render_switch_row(
                                            tr("Shows tab"),
                                            "st-shows-nextup-tog",
                                            tr("Next Up"),
                                            tr("Episodes to watch next, above the shows"),
                                            home_prefs.shows_next_up,
                                            (tr("Visible"), tr("Hidden")),
                                            CrustyFinState::set_shows_next_up_visible,
                                            &metrics,
                                            ui_scale,
                                            cx,
                                        ))
                                        // 2. Display Resolution Scaling
                                        .child(
                                            div()
                                                .flex()
                                                .flex_col()
                                                .gap(px(metrics.s(10.)))
                                                .child(
                                                    div()
                                                        .flex()
                                                        .items_center()
                                                        .justify_between()
                                                        .child(
                                                            div()
                                                                .text_size(px(metrics.t(12.)))
                                                                .font_weight(gpui::FontWeight::BOLD)
                                                                .text_color(colors::text_muted())
                                                                .child(tr("Display resolution scaling")),
                                                        )
                                                        .child(
                                                            div()
                                                                .font_family(theme::FONT_MONO)
                                                                .text_size(px(metrics.t(11.)))
                                                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                                                .text_color(colors::emerald_light())
                                                                .child(trf("Active: {}%", &[&scale_pct])),
                                                        ),
                                                )
                                                .child(
                                                    div()
                                                        .flex()
                                                        .flex_wrap()
                                                        .gap(px(metrics.s(8.)))
                                                        .children(UiScaleMode::all().iter().copied().map(|mode| {
                                                            let active = cur_scale == mode;
                                                            let id_s = match mode {
                                                                UiScaleMode::Auto => "st-scale-auto",
                                                                UiScaleMode::Compact => "st-scale-compact",
                                                                UiScaleMode::Standard => "st-scale-std",
                                                                UiScaleMode::Large => "st-scale-large",
                                                                UiScaleMode::ExtraLarge => "st-scale-xl",
                                                            };
                                                            option_pill(
                                                                id_s.into(),
                                                                mode.label(),
                                                                active,
                                                                ui_scale,
                                                                cx.listener(move |this, _, _, cx| {
                                                                    this.app_state.update(cx, |s, cx| {
                                                                        s.set_ui_scale(mode, cx);
                                                                    });
                                                                    this.flash_saved(cx);
                                                                }),
                                                            )
                                                        })),
                                                ),
                                        )
                                        // 2b. Independent Font Size Scaling
                                        .child({
                                            let cur_font = home_prefs.font_scale;
                                            let font_pct = (cur_font.factor() * 100.0).round() as i32;
                                            div()
                                                .flex()
                                                .flex_col()
                                                .gap(px(metrics.s(10.)))
                                                .child(
                                                    div()
                                                        .flex()
                                                        .items_center()
                                                        .justify_between()
                                                        .child(
                                                            div()
                                                                .text_size(px(metrics.t(12.)))
                                                                .font_weight(gpui::FontWeight::BOLD)
                                                                .text_color(colors::text_muted())
                                                                .child(tr("Font size scaling")),
                                                        )
                                                        .child(
                                                            div()
                                                                .font_family(theme::FONT_MONO)
                                                                .text_size(px(metrics.t(11.)))
                                                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                                                .text_color(colors::emerald_light())
                                                                .child(trf("Text: {}%", &[&font_pct])),
                                                        ),
                                                )
                                                .child(
                                                    div()
                                                        .text_size(px(metrics.t(11.)))
                                                        .text_color(colors::text_subtle())
                                                        .child(tr("Scale reading & label sizes independently without enlarging cards, nav bars, or grid columns.")),
                                                )
                                                .child(
                                                    div()
                                                        .flex()
                                                        .flex_wrap()
                                                        .gap(px(metrics.s(8.)))
                                                        .children(FontScaleMode::all().iter().copied().map(|mode| {
                                                            let active = cur_font == mode;
                                                            let id_s = match mode {
                                                                FontScaleMode::Default => "st-fscale-default",
                                                                FontScaleMode::Medium => "st-fscale-medium",
                                                                FontScaleMode::Large => "st-fscale-large",
                                                                FontScaleMode::ExtraLarge => "st-fscale-xl",
                                                            };
                                                            option_pill(
                                                                id_s.into(),
                                                                mode.label(),
                                                                active,
                                                                ui_scale,
                                                                cx.listener(move |this, _, _, cx| {
                                                                    this.app_state.update(cx, |s, cx| {
                                                                        s.set_font_scale(mode, cx);
                                                                    });
                                                                    this.flash_saved(cx);
                                                                }),
                                                            )
                                                        })),
                                                )
                                        })
                                        // Hero & Details Backdrop Height Sliders
                                        .child(
                                            div()
                                                .flex()
                                                .flex_col()
                                                .gap(px(metrics.s(10.)))
                                                .child(
                                                    div()
                                                        .text_size(px(metrics.t(12.)))
                                                        .font_weight(gpui::FontWeight::BOLD)
                                                        .text_color(colors::text_muted())
                                                        .child(tr("Hero height & card size")),
                                                )
                                                .child(
                                                    div()
                                                        .p(px(metrics.s(14.)))
                                                        .rounded(radii::control())
                                                        .bg(colors::modal_wizard())
                                                        .border_1()
                                                        .border_color(colors::border_subtle())
                                                        .flex()
                                                        .flex_col()
                                                        .gap(px(metrics.s(12.)))
                                                        .child(self.render_hero_height_slider_row(
                                                            "st-home-hero",
                                                            tr("Home hero height"),
                                                            tr("Adjust the height of the Spotlight hero banner on Home."),
                                                            home_prefs.home_hero_height_pct,
                                                            ThemeSlider::HomeHeroHeight,
                                                            self.home_hero_slider_bounds.clone(),
                                                            &metrics,
                                                            cx,
                                                        ))
                                                        .child(div().h(px(1.)).bg(colors::border_faint()))
                                                        .child(self.render_hero_height_slider_row(
                                                            "st-details-hero",
                                                            tr("Details backdrop height"),
                                                            tr("Independently scale the header backdrop on Movie, Series, and Episode pages."),
                                                            home_prefs.details_hero_height_pct,
                                                            ThemeSlider::DetailsHeroHeight,
                                                            self.details_hero_slider_bounds.clone(),
                                                            &metrics,
                                                            cx,
                                                        ))
                                                        .child(div().h(px(1.)).bg(colors::border_faint()))
                                                        .child(self.render_hero_height_slider_row(
                                                            "st-home-cards",
                                                            tr("Home card size"),
                                                            tr("Make the cards in Home's rows smaller to fit more on screen, or larger."),
                                                            home_prefs.home_card_size_pct,
                                                            ThemeSlider::HomeCardSize,
                                                            self.home_card_slider_bounds.clone(),
                                                            &metrics,
                                                            cx,
                                                        )),
                                                ),
                                        )
                                        // 3. Top Bar Collections
                                        .child(self.render_top_bar_collections_section(ui_scale, &metrics, cx))
                                }
                                SettingsTab::Engine => {
                                    let mpv_status = self.mpv_status.clone();
                                    let mpv_latest = self.mpv_latest.clone();
                                    let mpv_has_update = mpv_latest
                                        .as_ref()
                                        .map(|r| mpv_runner::mpv_update_available(&mpv_status, r))
                                        .unwrap_or(false);
                                    let mpv_is_installed = mpv_status.path.is_some();
                                    let mpv_checking = self.mpv_checking;
                                    let mpv_installing = self.mpv_installing;
                                    let mpv_msg = self.mpv_msg.clone();
                                    let mpv_managed_dir = mpv_status.managed_dir.clone();

                                    let libmpv_status = self.libmpv_status.clone();
                                    let libmpv_latest = self.libmpv_latest.clone();
                                    let libmpv_has_update = libmpv_latest
                                        .as_ref()
                                        .and_then(|r| {
                                            libmpv_status.version.as_deref().map(|v| {
                                                crate::backend::app_updater::is_newer_semver(&r.tag_name, v)
                                            })
                                        })
                                        .unwrap_or(false);
                                    let libmpv_ready = libmpv_status.available;
                                    let libmpv_checking = self.libmpv_checking;
                                    let libmpv_installing = self.libmpv_installing;
                                    let libmpv_msg = self.libmpv_msg.clone();
                                    let system_players = self.system_players.clone();
                                    let is_inbuilt_mode = mpv.playback_mode == PlaybackEngineMode::Inbuilt;

                                    body
                                    // Playback Mode Selector (Inbuilt Inside App vs Installed System Player)
                                    .child(
                                        div()
                                            .p(px(metrics.s(16.)))
                                            .rounded(radii::control())
                                            .bg(colors::modal_wizard())
                                            .border_1()
                                            .border_color(colors::border_subtle())
                                            .flex()
                                            .flex_col()
                                            .gap(px(metrics.s(12.)))
                                            .child(
                                                div()
                                                    .text_size(px(metrics.t(12.)))
                                                    .font_weight(gpui::FontWeight::BOLD)
                                                    .text_color(colors::text_muted())
                                                    .child(tr("Playback player mode")),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_wrap()
                                                    .gap(px(metrics.s(8.)))
                                                    .child(option_pill(
                                                        "st-mode-inbuilt".into(),
                                                        tr("Inbuilt Player (Inside Window)"),
                                                        is_inbuilt_mode,
                                                        ui_scale,
                                                        cx.listener(|this, _, _, cx| {
                                                            this.app_state.update(cx, |s, cx| {
                                                                s.mpv_settings.playback_mode = PlaybackEngineMode::Inbuilt;
                                                                let _ = s.cache.set_mpv_settings(&s.mpv_settings);
                                                                cx.notify();
                                                            });
                                                            this.flash_saved(cx);
                                                        }),
                                                    ))
                                                    .child(option_pill(
                                                        "st-mode-external".into(),
                                                        tr("System / External Player"),
                                                        !is_inbuilt_mode,
                                                        ui_scale,
                                                        cx.listener(|this, _, _, cx| {
                                                            this.system_players = mpv_runner::detect_system_players();
                                                            this.app_state.update(cx, |s, cx| {
                                                                s.mpv_settings.playback_mode = PlaybackEngineMode::External;
                                                                let _ = s.cache.set_mpv_settings(&s.mpv_settings);
                                                                cx.notify();
                                                            });
                                                            this.flash_saved(cx);
                                                        }),
                                                    )),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(metrics.t(11.)))
                                                    .text_color(colors::text_muted())
                                                    .child(if is_inbuilt_mode {
                                                        tr("Streams video directly inside the Autoflix window using libmpv with integrated seek, audio, and subtitle controls.")
                                                    } else {
                                                        tr("Launches an external player installed on your machine (MPV, VLC, MPC-HC, PotPlayer, IINA, or a custom binary).")
                                                    }),
                                            )
                                            .when(!is_inbuilt_mode, |card| {
                                                let ext_id = mpv.external_player_id.clone();
                                                let custom_selected = ext_id.eq_ignore_ascii_case("custom");
                                                card.child(
                                                    div()
                                                        .pt(px(metrics.s(4.)))
                                                        .flex()
                                                        .flex_col()
                                                        .gap(px(metrics.s(8.)))
                                                        .child(
                                                            div()
                                                                .flex()
                                                                .items_center()
                                                                .justify_between()
                                                                .child(
                                                                    div()
                                                                        .text_size(px(metrics.t(11.)))
                                                                        .font_weight(gpui::FontWeight::BOLD)
                                                                        .text_color(colors::text_muted())
                                                                        .child(trf(
                                                                            "Installed system players ({} found)",
                                                                            &[&system_players.len()],
                                                                        )),
                                                                )
                                                                .child(
                                                                    div()
                                                                        .id("st-sys-rescan")
                                                                        .cursor(CursorStyle::PointingHand)
                                                                        .px(px(metrics.s(9.)))
                                                                        .py(px(metrics.s(3.)))
                                                                        .rounded(radii::pill())
                                                                        .bg(colors::pill_surface())
                                                                        .border_1()
                                                                        .border_color(colors::border_subtle())
                                                                        .text_size(px(metrics.t(10.5)))
                                                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                                                        .text_color(colors::text_secondary())
                                                                        .on_press(cx.listener(|this, _, _, cx| {
                                                                            this.rescan_system_players(cx);
                                                                        }))
                                                                        .child(tr("Rescan")),
                                                                ),
                                                        )
                                                        .child(
                                                            div()
                                                                .flex()
                                                                .flex_wrap()
                                                                .gap(px(metrics.s(8.)))
                                                                .child(option_pill(
                                                                    "st-ext-auto".into(),
                                                                    tr("Auto (Prefer MPV)"),
                                                                    ext_id.eq_ignore_ascii_case("auto") || ext_id.is_empty(),
                                                                    ui_scale,
                                                                    cx.listener(|this, _, _, cx| {
                                                                        this.app_state.update(cx, |s, cx| {
                                                                            s.mpv_settings.external_player_id = "auto".into();
                                                                            let _ = s.cache.set_mpv_settings(&s.mpv_settings);
                                                                            cx.notify();
                                                                        });
                                                                        this.flash_saved(cx);
                                                                    }),
                                                                ))
                                                                .children(system_players.into_iter().map(|p| {
                                                                    let active = ext_id.eq_ignore_ascii_case(&p.id);
                                                                    let pid = p.id.clone();
                                                                    let label = p.name;
                                                                    option_pill(
                                                                        SharedString::from(format!("st-ext-{}", pid)),
                                                                        label,
                                                                        active,
                                                                        ui_scale,
                                                                        cx.listener(move |this, _, _, cx| {
                                                                            let id_c = pid.clone();
                                                                            this.app_state.update(cx, |s, cx| {
                                                                                s.mpv_settings.external_player_id = id_c;
                                                                                let _ = s.cache.set_mpv_settings(&s.mpv_settings);
                                                                                cx.notify();
                                                                            });
                                                                            this.flash_saved(cx);
                                                                        }),
                                                                    )
                                                                }))
                                                                .child(option_pill(
                                                                    "st-ext-custom".into(),
                                                                    tr("Custom Executable"),
                                                                    custom_selected,
                                                                    ui_scale,
                                                                    cx.listener(|this, _, _, cx| {
                                                                        this.app_state.update(cx, |s, cx| {
                                                                            s.mpv_settings.external_player_id = "custom".into();
                                                                            let _ = s.cache.set_mpv_settings(&s.mpv_settings);
                                                                            cx.notify();
                                                                        });
                                                                        this.flash_saved(cx);
                                                                    }),
                                                                )),
                                                        )
                                                        .when(custom_selected, |col| {
                                                            col.child(
                                                                div()
                                                                    .pt(px(metrics.s(4.)))
                                                                    .flex()
                                                                    .items_center()
                                                                    .gap(px(metrics.s(8.)))
                                                                    .child(
                                                                        div()
                                                                            .flex_1()
                                                                            .h(px(metrics.s(34.)))
                                                                            .px(px(metrics.s(10.)))
                                                                            .rounded(radii::control())
                                                                            .bg(colors::surface())
                    .font_family(theme::interface_font())
                                                                            .border_1()
                                                                            .border_color(colors::border_medium())
                                                                            .flex()
                                                                            .items_center()
                                                                            .child(
                                                                                div()
                                                                                    .flex_1()
                                                                                    .h_full()
                                                                                    .flex()
                                                                                    .items_center()
                                                                                    .child(self.custom_player_input.clone()),
                                                                            ),
                                                                    )
                                                                    .child(
                                                                        div()
                                                                            .id("st-ext-custom-save")
                                                                            .cursor(CursorStyle::PointingHand)
                                                                            .px(px(metrics.s(12.)))
                                                                            .py(px(metrics.s(7.)))
                                                                            .rounded(radii::pill())
                                                                            .bg(colors::accent())
                                                                            .hover(|s| s.bg(colors::accent_hover()))
                                                                            .text_size(px(metrics.t(11.)))
                                                                            .font_weight(gpui::FontWeight::BOLD)
                                                                            .text_color(colors::on_accent())
                                                                            .on_press(cx.listener(|this, _, _, cx| {
                                                                                this.save_custom_player_path(cx);
                                                                            }))
                                                                            .child(tr("Save Path")),
                                                                    ),
                                                            )
                                                        }),
                                                )
                                            }),
                                    )
                                    // Inbuilt libmpv Engine Installer & Updater (only when Inbuilt mode is active)
                                    .when(is_inbuilt_mode, |body| {
                                        body.child(
                                        div()
                                            .p(px(metrics.s(16.)))
                                            .rounded(radii::control())
                                            .bg(colors::modal_wizard())
                                            .border_1()
                                            .border_color(if libmpv_ready {
                                                colors::border_subtle()
                                            } else {
                                                colors::amber_border()
                                            })
                                            .flex()
                                            .flex_col()
                                            .gap(px(metrics.s(10.)))
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_wrap()
                                                    .items_center()
                                                    .justify_between()
                                                    .gap(px(metrics.s(10.)))
                                                    .child(
                                                        div()
                                                            .flex()
                                                            .items_center()
                                                            .gap(px(metrics.s(8.)))
                                                            .child(
                                                                div()
                                                                    .text_size(px(metrics.t(12.)))
                                                                    .font_weight(gpui::FontWeight::BOLD)
                                                                    .text_color(colors::text_muted())
                                                                    .child(tr("Inbuilt engine (libmpv)")),
                                                            )
                                                            .child(
                                                                div()
                                                                    .px(px(metrics.s(8.)))
                                                                    .py(px(metrics.s(2.)))
                                                                    .rounded(radii::pill())
                                                                    .bg(if libmpv_ready {
                                                                        colors::emerald_tint()
                                                                    } else {
                                                                        colors::amber_tint()
                                                                    })
                                                                    .border_1()
                                                                    .border_color(if libmpv_ready {
                                                                        colors::emerald_border()
                                                                    } else {
                                                                        colors::amber_border()
                                                                    })
                                                                    .text_size(px(metrics.t(10.)))
                                                                    .font_weight(gpui::FontWeight::BOLD)
                                                                    .text_color(if libmpv_ready {
                                                                        colors::emerald_light()
                                                                    } else {
                                                                        colors::amber_light()
                                                                    })
                                                                    .child(if libmpv_ready {
                                                                        libmpv_status.source.label()
                                                                    } else {
                                                                        tr("Not Installed")
                                                                    }),
                                                            )
                                                            .when_some(libmpv_status.version.clone(), |r, ver| {
                                                                r.child(
                                                                    div()
                                                                        .font_family(theme::FONT_MONO)
                                                                        .text_size(px(metrics.t(11.)))
                                                                        .text_color(colors::text_primary())
                                                                        .child(ver),
                                                                )
                                                            }),
                                                    )
                                                    .child(
                                                        div()
                                                            .flex()
                                                            .items_center()
                                                            .gap(px(metrics.s(8.)))
                                                            .child({
                                                                let primary_cta = !libmpv_ready || libmpv_has_update;
                                                                let lib_t = transitions::is_hover_animated("st-libmpv-install");
                                                                let btn_label = if libmpv_installing {
                                                                    tr("Installing...")
                                                                } else if !libmpv_ready {
                                                                    tr("Install Inbuilt Engine")
                                                                } else if libmpv_has_update {
                                                                    tr("Update Inbuilt")
                                                                } else {
                                                                    tr("Reinstall")
                                                                };
                                                                div()
                                                                    .id("st-libmpv-install")
                                                                    .relative()
                                                                    .cursor(CursorStyle::PointingHand)
                                                                    .px(px(metrics.s(12.)))
                                                                    .py(px(metrics.s(5.)))
                                                                    .flex()
                                                                    .items_center()
                                                                    .gap(px(metrics.s(6.)))
                                                                    .text_size(px(metrics.t(11.)))
                                                                    .font_weight(gpui::FontWeight::BOLD)
                                                                    .text_color(if primary_cta {
                                                                        colors::on_accent()
                                                                    } else {
                                                                        lerp_hsla(
                                                                            colors::text_secondary(),
                                                                            colors::text_primary(),
                                                                            lib_t,
                                                                        )
                                                                    })
                                                                    .on_point(|hovered, window, cx| {
                                                                        transitions::set_target(
                                                                            "st-libmpv-install",
                                                                            if *hovered { 1.0 } else { 0.0 },
                                                                            170,
                                                                            window,
                                                                            cx,
                                                                        );
                                                                    })
                                                                    .on_press(cx.listener(|this, _, _, cx| {
                                                                        this.install_or_update_libmpv(cx);
                                                                    }))
                                                                    .child(hover_pill_layer(lib_t, 1.5 * ui_scale, radii::pill(), if primary_cta {
                                                                            colors::accent()
                                                                        } else {
                                                                            lerp_hsla(colors::pill_surface(), colors::pill_hover(), lib_t)
                                                                        }))
                                                                    .child(icon(
                                                                        IconName::CloudDownload,
                                                                        metrics.s(12.),
                                                                        if primary_cta {
                                                                            colors::on_accent()
                                                                        } else {
                                                                            colors::text_muted()
                                                                        },
                                                                    ))
                                                                    .child(btn_label)
                                                            })
                                                            .child({
                                                                let chk_t = transitions::is_hover_animated("st-libmpv-check");
                                                                div()
                                                                    .id("st-libmpv-check")
                                                                    .relative()
                                                                    .cursor(CursorStyle::PointingHand)
                                                                    .px(px(metrics.s(10.)))
                                                                    .py(px(metrics.s(5.)))
                                                                    .flex()
                                                                    .items_center()
                                                                    .gap(px(metrics.s(5.)))
                                                                    .text_size(px(metrics.t(11.)))
                                                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                                                    .text_color(lerp_hsla(colors::text_secondary(), colors::text_primary(), chk_t))
                                                                    .on_point(|hovered, window, cx| {
                                                                        transitions::set_target(
                                                                            "st-libmpv-check",
                                                                            if *hovered { 1.0 } else { 0.0 },
                                                                            170,
                                                                            window,
                                                                            cx,
                                                                        );
                                                                    })
                                                                    .on_press(cx.listener(|this, _, _, cx| {
                                                                        this.check_libmpv_update(cx);
                                                                    }))
                                                                    .child(hover_pill_layer(chk_t, 1.5 * ui_scale, radii::pill(), lerp_hsla(colors::pill_surface(), colors::pill_hover(), chk_t)))
                                                                    .child(icon(IconName::RefreshCw, metrics.s(11.), colors::text_muted()))
                                                                    .child(if libmpv_checking { tr("Checking...") } else { tr("Check") })
                                                            }),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .font_family(theme::FONT_MONO)
                                                    .text_size(px(metrics.t(11.)))
                                                    .text_color(colors::text_muted())
                                                    .truncate()
                                                    .child(ellipsis(ellipsize_middle(
                                                        &match &libmpv_status.path {
                                                            Some(p) => trf("Library: {}", &[p]),
                                                            None if mpv_runner::libmpv_package_hint().is_some() => {
                                                                tr("Not installed").to_string()
                                                            }
                                                            None => trf(
                                                                "Not installed — installs to {}",
                                                                &[&libmpv_status.managed_dir.display()],
                                                            ),
                                                        },
                                                        engine_card_path_chars(&metrics),
                                                    ))),
                                            )
                                            .when_some(libmpv_msg.or_else(|| {
                                                libmpv_latest.as_ref().map(|rel| {
                                                    let sz = rel
                                                        .size_bytes
                                                        .map(|b| format!(" ({:.1} MB)", b as f64 / 1_048_576.0))
                                                        .unwrap_or_default();
                                                    (
                                                        trf("Official build: {} — {}{}", &[&rel.tag_name, &rel.asset_name, &sz]),
                                                        false,
                                                    )
                                                })
                                            }), |c, (msg, is_err)| {
                                                c.child(
                                                    div()
                                                        .text_size(px(metrics.t(11.)))
                                                        .text_color(if is_err { colors::red_light() } else { colors::emerald_light() })
                                                        .child(msg),
                                                )
                                            }),
                                        )
                                    })
                                    // Managed MPV Engine Installer & Updater (only when External mode is active)
                                    .when(!is_inbuilt_mode, |body| {
                                        body.child(
                                        div()
                                            .p(px(metrics.s(16.)))
                                            .rounded(radii::control())
                                            .bg(colors::modal_wizard())
                                            .border_1()
                                            .border_color(if mpv_is_installed {
                                                colors::border_subtle()
                                            } else {
                                                colors::amber_border()
                                            })
                                            .flex()
                                            .flex_col()
                                            .gap(px(metrics.s(10.)))
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_wrap()
                                                    .items_center()
                                                    .justify_between()
                                                    .gap(px(metrics.s(10.)))
                                                    .child(
                                                        div()
                                                            .flex()
                                                            .items_center()
                                                            .gap(px(metrics.s(8.)))
                                                            .child(
                                                                div()
                                                                    .text_size(px(metrics.t(12.)))
                                                                    .font_weight(gpui::FontWeight::BOLD)
                                                                    .text_color(colors::text_muted())
                                                                    .child(tr("MPV CLI player (external)")),
                                                            )
                                                            .child(
                                                                div()
                                                                    .px(px(metrics.s(8.)))
                                                                    .py(px(metrics.s(2.)))
                                                                    .rounded(radii::pill())
                                                                    .bg(match mpv_status.source {
                                                                        MpvInstallSource::Managed
                                                                        | MpvInstallSource::Bundled => {
                                                                            colors::emerald_tint()
                                                                        }
                                                                        MpvInstallSource::System => {
                                                                            colors::pill_surface()
                                                                        }
                                                                        MpvInstallSource::NotFound => {
                                                                            colors::amber_tint()
                                                                        }
                                                                    })
                                                                    .border_1()
                                                                    .border_color(match mpv_status.source {
                                                                        MpvInstallSource::Managed
                                                                        | MpvInstallSource::Bundled => {
                                                                            colors::emerald_border()
                                                                        }
                                                                        MpvInstallSource::System => {
                                                                            colors::border_subtle()
                                                                        }
                                                                        MpvInstallSource::NotFound => {
                                                                            colors::amber_border()
                                                                        }
                                                                    })
                                                                    .text_size(px(metrics.t(10.)))
                                                                    .font_weight(gpui::FontWeight::BOLD)
                                                                    .text_color(match mpv_status.source {
                                                                        MpvInstallSource::Managed
                                                                        | MpvInstallSource::Bundled => {
                                                                            colors::emerald_light()
                                                                        }
                                                                        MpvInstallSource::System => {
                                                                            colors::text_secondary()
                                                                        }
                                                                        MpvInstallSource::NotFound => {
                                                                            colors::amber_light()
                                                                        }
                                                                    })
                                                                    .child(mpv_status.source.label()),
                                                            )
                                                            .when_some(mpv_status.version.clone(), |r, ver| {
                                                                r.child(
                                                                    div()
                                                                        .font_family(theme::FONT_MONO)
                                                                        .text_size(px(metrics.t(11.)))
                                                                        .text_color(colors::text_primary())
                                                                        .child(ver),
                                                                )
                                                            }),
                                                    )
                                                    .child(
                                                        div()
                                                            .flex()
                                                            .items_center()
                                                            .gap(px(metrics.s(8.)))
                                                            .child({
                                                                let primary_cta = !mpv_is_installed || mpv_has_update;
                                                                let inst_t = transitions::is_hover_animated("st-mpv-install");
                                                                let btn_label = if mpv_installing {
                                                                    tr("Installing...")
                                                                } else if !mpv_is_installed {
                                                                    tr("Install MPV")
                                                                } else if mpv_has_update {
                                                                    tr("Update MPV")
                                                                } else {
                                                                    tr("Reinstall Managed")
                                                                };
                                                                div()
                                                                    .id("st-mpv-install")
                                                                    .relative()
                                                                    .cursor(CursorStyle::PointingHand)
                                                                    .px(px(metrics.s(12.)))
                                                                    .py(px(metrics.s(5.)))
                                                                    .flex()
                                                                    .items_center()
                                                                    .gap(px(metrics.s(6.)))
                                                                    .text_size(px(metrics.t(11.)))
                                                                    .font_weight(gpui::FontWeight::BOLD)
                                                                    .text_color(if primary_cta {
                                                                        colors::on_accent()
                                                                    } else {
                                                                        lerp_hsla(
                                                                            colors::text_secondary(),
                                                                            colors::text_primary(),
                                                                            inst_t,
                                                                        )
                                                                    })
                                                                    .on_point(|hovered, window, cx| {
                                                                        transitions::set_target(
                                                                            "st-mpv-install",
                                                                            if *hovered { 1.0 } else { 0.0 },
                                                                            170,
                                                                            window,
                                                                            cx,
                                                                        );
                                                                    })
                                                                    .on_press(cx.listener(|this, _, _, cx| {
                                                                        this.install_or_update_mpv(cx);
                                                                    }))
                                                                    .child(hover_pill_layer(inst_t, 1.5 * ui_scale, radii::pill(), if primary_cta {
                                                                            lerp_hsla(
                                                                                colors::accent(),
                                                                                colors::accent_hover(),
                                                                                inst_t,
                                                                            )
                                                                        } else {
                                                                            lerp_hsla(
                                                                                colors::pill_surface(),
                                                                                colors::pill_hover(),
                                                                                inst_t,
                                                                            )
                                                                        }))
                                                                    .child(icon(
                                                                        IconName::CloudDownload,
                                                                        metrics.s(12.),
                                                                        if primary_cta {
                                                                            colors::on_accent()
                                                                        } else {
                                                                            lerp_hsla(
                                                                                colors::text_muted(),
                                                                                colors::text_primary(),
                                                                                inst_t,
                                                                            )
                                                                        },
                                                                    ))
                                                                    .child(btn_label)
                                                            })
                                                            .child({
                                                                let chk_t = transitions::is_hover_animated("st-mpv-check");
                                                                div()
                                                                    .id("st-mpv-check")
                                                                    .relative()
                                                                    .cursor(CursorStyle::PointingHand)
                                                                    .px(px(metrics.s(10.)))
                                                                    .py(px(metrics.s(5.)))
                                                                    .flex()
                                                                    .items_center()
                                                                    .gap(px(metrics.s(5.)))
                                                                    .text_size(px(metrics.t(11.)))
                                                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                                                    .text_color(lerp_hsla(
                                                                        colors::text_secondary(),
                                                                        colors::text_primary(),
                                                                        chk_t,
                                                                    ))
                                                                    .on_point(|hovered, window, cx| {
                                                                        transitions::set_target(
                                                                            "st-mpv-check",
                                                                            if *hovered { 1.0 } else { 0.0 },
                                                                            170,
                                                                            window,
                                                                            cx,
                                                                        );
                                                                    })
                                                                    .on_press(cx.listener(|this, _, _, cx| {
                                                                        this.check_mpv_update(cx);
                                                                    }))
                                                                    .child(hover_pill_layer(chk_t, 1.5 * ui_scale, radii::pill(), lerp_hsla(
                                                                            colors::pill_surface(),
                                                                            colors::pill_hover(),
                                                                            chk_t,
                                                                        )))
                                                                    .child(icon(
                                                                        IconName::RefreshCw,
                                                                        metrics.s(11.),
                                                                        lerp_hsla(
                                                                            colors::text_muted(),
                                                                            colors::text_primary(),
                                                                            chk_t,
                                                                        ),
                                                                    ))
                                                                    .child(if mpv_checking { tr("Checking...") } else { tr("Check") })
                                                            })
                                                            .child({
                                                                let fld_t = transitions::is_hover_animated("st-mpv-folder");
                                                                let dir_open = mpv_managed_dir.clone();
                                                                div()
                                                                    .id("st-mpv-folder")
                                                                    .relative()
                                                                    .cursor(CursorStyle::PointingHand)
                                                                    .size(px(metrics.s(26.)))
                                                                    .flex()
                                                                    .items_center()
                                                                    .justify_center()
                                                                    .on_point(|hovered, window, cx| {
                                                                        transitions::set_target(
                                                                            "st-mpv-folder",
                                                                            if *hovered { 1.0 } else { 0.0 },
                                                                            165,
                                                                            window,
                                                                            cx,
                                                                        );
                                                                    })
                                                                    .on_press(move |_, _, _| {
                                                                        let _ = app_updater::open_directory(&dir_open);
                                                                    })
                                                                    .child(hover_pill_layer(fld_t, 1.3 * ui_scale, radii::pill(), lerp_hsla(
                                                                            colors::pill_surface(),
                                                                            colors::pill_hover(),
                                                                            fld_t,
                                                                        )))
                                                                    .child(icon(
                                                                        IconName::FolderTree,
                                                                        metrics.s(12.),
                                                                        lerp_hsla(
                                                                            colors::text_muted(),
                                                                            colors::text_primary(),
                                                                            fld_t,
                                                                        ),
                                                                    ))
                                                            }),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .font_family(theme::FONT_MONO)
                                                    .text_size(px(metrics.t(11.)))
                                                    .text_color(colors::text_muted())
                                                    .truncate()
                                                    .child(ellipsis(ellipsize_middle(
                                                        &match &mpv_status.path {
                                                            Some(p) => trf("Binary: {}", &[p]),
                                                            None => trf(
                                                                "Not installed — will install to {}",
                                                                &[&mpv_status.managed_dir.display()],
                                                            ),
                                                        },
                                                        engine_card_path_chars(&metrics),
                                                    ))),
                                            )
                                            .when_some(mpv_msg.or_else(|| {
                                                mpv_latest.as_ref().map(|rel| {
                                                    let sz = rel
                                                        .size_bytes
                                                        .map(|b| format!(" ({:.1} MB)", b as f64 / 1_048_576.0))
                                                        .unwrap_or_default();
                                                    (
                                                        trf(
                                                            "Latest official build: {} — {}{}",
                                                            &[&rel.tag_name, &rel.asset_name, &sz],
                                                        ),
                                                        false,
                                                    )
                                                })
                                            }), |c, (msg, is_err)| {
                                                c.child(
                                                    div()
                                                        .text_size(px(metrics.t(11.)))
                                                        .text_color(if is_err {
                                                            colors::red_light()
                                                        } else if mpv_has_update {
                                                            colors::amber_light()
                                                        } else {
                                                            colors::emerald_light()
                                                        })
                                                        .child(msg),
                                                )
                                            }),
                                        )
                                    })
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap(px(10.))
                                            .child(
                                                div()
                                                    .text_size(px(crate::ui::theme::ft(12.)))
                                                    .font_weight(gpui::FontWeight::BOLD)
                                                    .text_color(colors::text_muted())
                                                    .child(tr("Hardware video decoding")),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_wrap()
                                                    .gap(px(8.))
                                                    .children({
                                                        let caps = crate::backend::models::HwdecCapabilities::detect();
                                                        let active_hwdec = caps.resolve_hwdec(&mpv.hwdec);
                                                        caps.available_options()
                                                            .into_iter()
                                                            .map(|opt| {
                                                                let active = active_hwdec == opt.id;
                                                                let v = opt.id.to_string();
                                                                option_pill(
                                                                    SharedString::from(format!("st-hw-{}", opt.id)),
                                                                    opt.label,
                                                                    active,
                                                                    ui_scale,
                                                                    cx.listener(move |this, _, _, cx| {
                                                                        this.app_state.update(cx, |s, cx| {
                                                                            s.mpv_settings.hwdec = v.clone();
                                                                            let _ = s.cache.set_mpv_settings(&s.mpv_settings);
                                                                            cx.notify();
                                                                        });
                                                                        this.flash_saved(cx);
                                                                    }),
                                                                )
                                                            })
                                                            .collect::<Vec<_>>()
                                                    }),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap(px(10.))
                                            .child(
                                                div()
                                                    .text_size(px(crate::ui::theme::ft(12.)))
                                                    .font_weight(gpui::FontWeight::BOLD)
                                                    .text_color(colors::text_muted())
                                                    .child(tr("Demuxer RAM cache buffer")),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .gap(px(8.))
                                                    .children(
                                                        [("512", tr("512 MB")), ("1024", tr("1024 MB")), ("2048", tr("2048 MB (Max)"))]
                                                            .into_iter()
                                                            .map(|(val, label)| {
                                                                let active = mpv.cache_size == val;
                                                                let v = val.to_string();
                                                                option_pill(
                                                                    SharedString::from(format!("st-cache-{}", val)),
                                                                    label,
                                                                    active,
                                                                    ui_scale,
                                                                    cx.listener(move |this, _, _, cx| {
                                                                        this.app_state.update(cx, |s, cx| {
                                                                            s.mpv_settings.cache_size = v.clone();
                                                                            let _ = s.cache.set_mpv_settings(&s.mpv_settings);
                                                                            cx.notify();
                                                                        });
                                                                        this.flash_saved(cx);
                                                                    }),
                                                                )
                                                            }),
                                                    ),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id("st-passthrough-toggle")
                                            .cursor(CursorStyle::PointingHand)
                                            .p(px(16.))
                                            .rounded(radii::control())
                                            .bg(colors::modal_wizard())
                                            .border_1()
                                            .border_color(if mpv.audio_passthrough {
                                                colors::emerald_border()
                                            } else {
                                                colors::border_subtle()
                                            })
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .on_press(cx.listener(|this, _, _, cx| {
                                                this.app_state.update(cx, |s, cx| {
                                                    s.mpv_settings.audio_passthrough = !s.mpv_settings.audio_passthrough;
                                                    let _ = s.cache.set_mpv_settings(&s.mpv_settings);
                                                    cx.notify();
                                                });
                                                this.flash_saved(cx);
                                            }))
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_col()
                                                    .gap(px(3.))
                                                    .child(
                                                        div()
                                                            .text_size(px(crate::ui::theme::ft(13.)))
                                                            .font_weight(gpui::FontWeight::BOLD)
                                                            .text_color(colors::text_primary())
                                                            .child(tr("HDMI / Optical Bitstream Passthrough")),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_size(px(crate::ui::theme::ft(12.)))
                                                            .text_color(colors::text_muted())
                                                            .child(tr("Pass TrueHD, Atmos, DTS-HD MA, EAC3 & AC3 directly to AVR")),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .px(px(12.))
                                                    .py(px(5.))
                                                    .rounded(radii::pill())
                                                    .bg(if mpv.audio_passthrough {
                                                        colors::emerald_tint()
                                                    } else {
                                                        colors::pill_surface()
                                                    })
                                                    .text_size(px(crate::ui::theme::ft(11.)))
                                                    .font_weight(gpui::FontWeight::BOLD)
                                                    .text_color(if mpv.audio_passthrough {
                                                        colors::emerald_light()
                                                    } else {
                                                        colors::text_muted()
                                                    })
                                                    .child(if mpv.audio_passthrough { tr("Enabled") } else { tr("Disabled") }),
                                            ),
                                    )
                                }
                            }),
                    )
                    .with_animation(
                        "settings-panel-fade",
                        Animation::new(Duration::from_millis(160)).with_easing(gpui::ease_out_quint()),
                        |el, delta| el.opacity(0.15 + delta * 0.85),
                    ),
            )
    }
}

struct SliderBoundsTracker {
    slot: Rc<Cell<Bounds<Pixels>>>,
}

impl IntoElement for SliderBoundsTracker {
    type Element = Self;
    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for SliderBoundsTracker {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let style = Style {
            position: gpui::Position::Absolute,
            inset: gpui::Edges {
                top: px(0.).into(),
                bottom: px(0.).into(),
                left: px(0.).into(),
                right: px(0.).into(),
            },
            ..Default::default()
        };
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Self::PrepaintState {
        self.slot.set(bounds);
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        _prepaint: &mut Self::PrepaintState,
        _window: &mut Window,
        _cx: &mut App,
    ) {
    }
}

#[derive(Clone, Debug)]
struct DraggedHomeSection {
    index: usize,
    kind: HomeSectionKind,
}

struct DragHomeSectionGhost {
    index: usize,
    kind: HomeSectionKind,
    scale: f32,
}

impl gpui::Render for DragHomeSectionGhost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px(px(14. * self.scale))
            .py(px(10. * self.scale))
            .rounded(radii::control())
            .bg(colors::surface())
            .border_2()
            .border_color(colors::emerald_light())
            .shadow_2xl()
            .flex()
            .items_center()
            .gap(px(10. * self.scale))
            .child(
                div()
                    .font_family(theme::FONT_MONO)
                    .text_size(px(theme::ft(11. * self.scale)))
                    .font_weight(gpui::FontWeight::BOLD)
                    .text_color(colors::emerald_light())
                    .child(format!("#{}", self.index + 1)),
            )
            .child(
                div()
                    .text_size(px(theme::ft(13. * self.scale)))
                    .font_weight(gpui::FontWeight::BOLD)
                    .text_color(colors::text_primary())
                    .child(self.kind.label()),
            )
    }
}

/// How many 11px JetBrains Mono characters fit on one line inside an engine card. GPUI's
/// `truncate()` can't be relied on there (a nowrap label measured without a width first is never
/// ellipsized), so long paths are shortened up front instead.
fn engine_card_path_chars(metrics: &DisplayMetrics) -> usize {
    let panel_w = metrics.s(740.).min((metrics.vw - metrics.s(48.)).max(420.));
    // Body padding (2 x 24) + card padding (2 x 16) + scrollbar and rounding slack.
    let avail = panel_w - metrics.s(48. + 32. + 24.);
    let advance = metrics.t(11.) * 0.6;
    (avail / advance).floor().max(16.0) as usize
}

/// Shorten `text` to at most `max_chars` characters by replacing its middle with an ellipsis,
/// keeping more of the end (for a path, the file name).
fn ellipsize_middle(text: &str, max_chars: usize) -> String {
    let n = text.chars().count();
    if n <= max_chars || max_chars < 5 {
        return text.to_string();
    }
    let keep = max_chars - 1;
    let tail = keep * 3 / 5;
    let head = keep - tail;
    let head_s: String = text.chars().take(head).collect();
    let tail_s: String = text.chars().skip(n - tail).collect();
    format!("{head_s}…{tail_s}")
}

fn settings_tab_btn(
    id: &'static str,
    label: &'static str,
    ic: IconName,
    active: bool,
    ui_scale: f32,
    on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    let tab_t = transitions::is_hover_animated(id);
    div()
        .id(id)
        .relative()
        .cursor(CursorStyle::PointingHand)
        .px(px((14. * ui_scale).round()))
        .py(px((7. * ui_scale).round()))
        .flex()
        .items_center()
        .gap(px((7. * ui_scale).round()))
        .text_size(px(theme::ft(12. * ui_scale)))
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .text_color(if active {
            colors::on_accent()
        } else {
            lerp_hsla(colors::text_secondary(), colors::text_primary(), tab_t)
        })
        .on_point(move |hovered, window, cx| {
            transitions::set_target(id, if *hovered { 1.0 } else { 0.0 }, 170, window, cx);
        })
        .on_press(on_click)
        .child(hover_pill_layer(tab_t, 1.5 * ui_scale, radii::pill(), if active {
                colors::accent()
            } else {
                lerp_hsla(colors::pill_surface(), colors::pill_hover(), tab_t)
            }))
        .child(icon(
            ic,
            13. * ui_scale,
            if active {
                colors::on_accent()
            } else {
                lerp_hsla(colors::text_muted(), colors::text_primary(), tab_t)
            },
        ))
        .child(label)
}

fn option_pill(
    id: SharedString,
    label: impl AsRef<str>,
    active: bool,
    ui_scale: f32,
    on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    let key_h = id.clone();
    let opt_t = transitions::is_hover_animated(id.as_ref());
    div()
        .id(id)
        .relative()
        .cursor(CursorStyle::PointingHand)
        .px(px((13. * ui_scale).round()))
        .py(px((7. * ui_scale).round()))
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(theme::ft(12. * ui_scale)))
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .text_color(if active {
            colors::on_accent()
        } else {
            lerp_hsla(colors::text_secondary(), colors::text_primary(), opt_t)
        })
        .on_point(move |hovered, window, cx| {
            transitions::set_target(
                key_h.as_ref(),
                if *hovered { 1.0 } else { 0.0 },
                165,
                window,
                cx,
            );
        })
        .on_press(on_click)
        .child(hover_pill_layer(opt_t, 1.5 * ui_scale, radii::pill(), if active {
                colors::accent()
            } else {
                lerp_hsla(colors::modal_wizard(), colors::pill_hover(), opt_t)
            }))
        .child(label.as_ref().to_string())
}

fn sub_mode_card(
    mode: &'static str,
    title: &'static str,
    desc: &'static str,
    cur_mode: &str,
    cx: &mut Context<SettingsModal>,
) -> impl IntoElement {
    let m = mode.to_string();
    choice_card(
        format!("st-smode-{}", mode),
        title,
        desc,
        cur_mode == mode,
        cx.listener(move |this, _, _, cx| {
            this.app_state.update(cx, |s, cx| {
                s.media_prefs.default_subtitle_mode = m.clone();
                s.save_media_prefs();
                cx.notify();
            });
            this.flash_saved(cx);
        }),
    )
}

fn intro_mode_card(
    auto_skip: bool,
    title: &'static str,
    desc: &'static str,
    cur_auto_skip: bool,
    cx: &mut Context<SettingsModal>,
) -> impl IntoElement {
    choice_card(
        format!("st-intro-{}", if auto_skip { "auto" } else { "ask" }),
        title,
        desc,
        cur_auto_skip == auto_skip,
        cx.listener(move |this, _, _, cx| {
            this.app_state.update(cx, |s, cx| {
                s.media_prefs.auto_skip_intros = auto_skip;
                s.save_media_prefs();
                cx.notify();
            });
            this.flash_saved(cx);
        }),
    )
}

fn next_episode_card(
    auto_play: bool,
    title: &'static str,
    desc: &'static str,
    cur_auto_play: bool,
    cx: &mut Context<SettingsModal>,
) -> impl IntoElement {
    choice_card(
        format!("st-next-ep-{}", if auto_play { "auto" } else { "stop" }),
        title,
        desc,
        cur_auto_play == auto_play,
        cx.listener(move |this, _, _, cx| {
            this.app_state.update(cx, |s, cx| {
                s.media_prefs.auto_play_next = auto_play;
                s.save_media_prefs();
                cx.notify();
            });
            this.flash_saved(cx);
        }),
    )
}

fn title_bar_card(
    hide: bool,
    title: &'static str,
    desc: &'static str,
    cur_hide: bool,
    cx: &mut Context<SettingsModal>,
) -> impl IntoElement {
    choice_card(
        format!("st-title-bar-{}", if hide { "hide" } else { "show" }),
        title,
        desc,
        cur_hide == hide,
        cx.listener(move |this, _, _, cx| {
            this.app_state.update(cx, |s, cx| {
                s.media_prefs.hide_title_bar_during_playback = hide;
                s.save_media_prefs();
                cx.notify();
            });
            this.flash_saved(cx);
        }),
    )
}

fn pip_on_top_card(
    on_top: bool,
    title: &'static str,
    desc: &'static str,
    cur_on_top: bool,
    cx: &mut Context<SettingsModal>,
) -> impl IntoElement {
    choice_card(
        format!("st-pip-{}", if on_top { "top" } else { "normal" }),
        title,
        desc,
        cur_on_top == on_top,
        cx.listener(move |this, _, _, cx| {
            this.app_state.update(cx, |s, cx| {
                s.media_prefs.pip_on_top = on_top;
                s.save_media_prefs();
                cx.notify();
            });
            this.flash_saved(cx);
        }),
    )
}

#[derive(Clone, Copy, Debug)]
enum SyncChoice {
    Watched,
    Favorites,
}

fn sync_card(
    choice: SyncChoice,
    sync: bool,
    title: &'static str,
    desc: &'static str,
    cur_sync: bool,
    cx: &mut Context<SettingsModal>,
) -> impl IntoElement {
    choice_card(
        format!("st-fed-sync-{choice:?}-{}", if sync { "on" } else { "off" }),
        title,
        desc,
        cur_sync == sync,
        cx.listener(move |this, _, _, cx| {
            let saved = this.app_state.update(cx, |s, cx| match choice {
                SyncChoice::Watched => {
                    s.set_federation_sync(sync, s.federation_settings.sync_favorites, cx)
                }
                SyncChoice::Favorites => {
                    s.set_federation_sync(s.federation_settings.sync_watched, sync, cx)
                }
            });
            if saved {
                this.flash_saved(cx);
            }
        }),
    )
}

#[derive(Clone, Copy, Debug)]
enum CombineChoice {
    LibrariesByType,
    BestCopyOnly,
}

fn combine_card(
    choice: CombineChoice,
    value: bool,
    title: &'static str,
    desc: &'static str,
    current: bool,
    cx: &mut Context<SettingsModal>,
) -> impl IntoElement {
    choice_card(
        format!("st-fed-combine-{choice:?}-{}", if value { "on" } else { "off" }),
        title,
        desc,
        current == value,
        cx.listener(move |this, _, _, cx| {
            let saved = this.app_state.update(cx, |s, cx| {
                let fed = &s.federation_settings;
                let (by_type, best_only) = match choice {
                    CombineChoice::LibrariesByType => (value, fed.best_copy_only),
                    CombineChoice::BestCopyOnly => (fed.combine_libraries_by_type, value),
                };
                s.set_federation_combining(by_type, best_only, cx)
            });
            if saved {
                this.flash_saved(cx);
            }
        }),
    )
}

/// One show's remembered intro choice: switch it between skipping and asking, or remove it so the
/// show follows the setting above again.
fn series_intro_row(
    series_id: String,
    choice: crate::backend::models::SeriesIntroChoice,
    ui_scale: f32,
    cx: &mut Context<SettingsModal>,
) -> impl IntoElement {
    let set_choice = |series_id: String, auto_skip: Option<bool>| {
        move |this: &mut SettingsModal, _: &gpui::ClickEvent, _: &mut Window, cx: &mut Context<SettingsModal>| {
            this.app_state.update(cx, |s, cx| {
                match auto_skip {
                    Some(v) => {
                        if let Some(c) = s.media_prefs.series_intro_choices.get_mut(&series_id) {
                            c.auto_skip = v;
                        }
                    }
                    None => {
                        s.media_prefs.series_intro_choices.remove(&series_id);
                    }
                }
                s.save_media_prefs();
                cx.notify();
            });
            this.flash_saved(cx);
        }
    };
    div()
        .px(px(12.))
        .py(px(8.))
        .flex()
        .items_center()
        .gap(px(8.))
        .rounded(radii::control())
        .bg(colors::modal_wizard())
        .border_1()
        .border_color(colors::border_subtle())
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(crate::ui::theme::ft(13.)))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(colors::text_primary())
                .child(ellipsis(choice.series_name.clone())),
        )
        .child(option_pill(
            SharedString::from(format!("st-intro-show-auto-{}", series_id)),
            tr("Skip automatically"),
            choice.auto_skip,
            ui_scale,
            cx.listener(set_choice(series_id.clone(), Some(true))),
        ))
        .child(option_pill(
            SharedString::from(format!("st-intro-show-ask-{}", series_id)),
            tr("Ask"),
            !choice.auto_skip,
            ui_scale,
            cx.listener(set_choice(series_id.clone(), Some(false))),
        ))
        .child(
            div()
                .id(SharedString::from(format!("st-intro-show-rm-{}", series_id)))
                .cursor(CursorStyle::PointingHand)
                .size(px(26.))
                .rounded(px(6.))
                .flex()
                .items_center()
                .justify_center()
                .hover(|s| s.bg(colors::red_tint()))
                .on_press(cx.listener(set_choice(series_id, None)))
                .child(icon(IconName::Trash2, 13., colors::red_light())),
        )
}

/// A selectable card with a title and a one-line description, for a setting with a few named
/// choices.
fn choice_card(
    card_id: String,
    title: &'static str,
    desc: &'static str,
    active: bool,
    on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    let card_id_h = card_id.clone();
    let card_t = transitions::is_hover_animated(&card_id);
    div()
        .id(SharedString::from(card_id))
        .relative()
        .cursor(CursorStyle::PointingHand)
        .p(px(12.))
        .flex()
        .flex_col()
        .gap(px(4.))
        .on_point(move |hovered, window, cx| {
            transitions::set_target(
                &card_id_h,
                if *hovered { 1.0 } else { 0.0 },
                175,
                window,
                cx,
            );
        })
        .on_press(on_click)
        .child(hover_pill_layer(card_t, 2.0, radii::control(), if active {
                colors::accent_tint()
            } else {
                lerp_hsla(colors::modal_wizard(), colors::pill_surface(), card_t)
            }))
        .child(
            div()
                .text_size(px(crate::ui::theme::ft(13.)))
                .font_weight(gpui::FontWeight::BOLD)
                .text_color(colors::text_primary())
                .child(title),
        )
        .child(
            div()
                .text_size(px(crate::ui::theme::ft(11.)))
                .text_color(colors::text_muted())
                .child(desc),
        )
}

#[cfg(test)]
mod tests {
    use super::ellipsize_middle;

    #[test]
    fn ellipsize_middle_keeps_head_and_file_name() {
        assert_eq!(ellipsize_middle("short", 20), "short");
        let p = "Library: C:/Users/Someone Long/AppData/Local/Autoflix/bin/libmpv-2.dll";
        let out = ellipsize_middle(p, 40);
        assert_eq!(out.chars().count(), 40);
        assert!(out.starts_with("Library: C:"));
        assert!(out.ends_with("bin/libmpv-2.dll"));
        assert!(out.contains('…'));
        // Multi-byte input never splits a character.
        assert_eq!(ellipsize_middle("ééééééééééé", 6).chars().count(), 6);
    }
}
