use std::cell::Cell;
use crate::ui::key_nav::KeyNav;
use crate::i18n::{tr, trf};
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    Animation, AnimationExt, AppContext, Bounds, Context, CursorStyle, Entity, FocusHandle,
    Focusable, IntoElement, KeyDownEvent, MouseButton, Pixels, Resource, RetainAllImageCache,
    ScrollHandle, SharedUri, Subscription, Window, div, image_cache, point, prelude::*, px,
};

use crate::backend::models::{HomeSectionKind, MediaItem};
use crate::ui::app_state::{Catalog, ActiveModal, CrustyFinState, SettingsTab, ToastAction, ViewCategory};
use crate::ui::components::{
    catalog_live_tv::render_live_tv_catalog,
    catalog::render_catalog,
    catalog_music::render_music_catalog,
    catalog_youtube::render_youtube_catalog,
    context_menu::{render_context_menu, render_text_input_context_menu},
    details_page::render_details_page,
    inbuilt_player_view::bounds_fraction_x,
    music_player_bar::{
        music_bar_height, render_music_expanded_art_overlay, render_music_player_bar,
        render_music_queue_overlay,
    },
    import_page::ImportPage,
    label::render_home_label,
    shelf::{self, ShelfName, render_shelf},
    side_bar::render_side_bar,
};
use crate::ui::icons::{IconName, icon};
use crate::ui::key_nav;
use crate::ui::modals::{
    close_modal::CloseModal,
    copies_modal::CopiesModal,
    audio_tag_modal::AudioTagModal,
    follow_modal::FollowModal,
    subtitles_modal::SubtitlesModal,
    dashboard_modal::ServerDashboardModal,
    edit_images_modal::EditImagesModal,
    edit_metadata_modal::EditMetadataModal,
    media_info_modal::MediaInfoModal,
    profile_switcher_modal::ProfileSwitcherModal,
    search_modal::QuickSearchModal,
    settings_modal::SettingsModal,
    wizard_modal::StartupWizardModal,
};
use crate::ui::theme::{
    self, AmbientPagePalette, DisplayMetrics, colors, hover_pill_layer, lerp_hsla, radii,
};
use crate::ui::transitions;
use crate::ui::widgets::media_card::render_poster_card_scaled;
use crate::ui::widgets::window_frame;
use crate::ui::widgets::text_input::{self, TextInput, TextInputEvent};

/// Base text sizes (before font scaling) of the session-long search inputs.
const SEARCH_INPUT_TEXT_PX: f32 = 17.0;
const EPISODE_SEARCH_TEXT_PX: f32 = 11.5;

#[derive(Clone)]
enum MountedModal {
    StartupWizard(Entity<StartupWizardModal>),
    ProfileSwitcher(Entity<ProfileSwitcherModal>),
    Settings(Entity<SettingsModal>),
    QuickSearch(Entity<QuickSearchModal>),
    ServerDashboard(Entity<ServerDashboardModal>),
    EditImages(Entity<EditImagesModal>),
    EditMetadata(Entity<EditMetadataModal>),
    MediaInfo(Entity<MediaInfoModal>),
    Close(Entity<CloseModal>),
    Copies(Entity<CopiesModal>),
    Subtitles(Entity<SubtitlesModal>),
    AudioTag(Entity<AudioTagModal>),
    Follow(Entity<FollowModal>),
}

/// Which page is showing: a view, and what is open in it.
type NavKey = (String, Option<String>);

pub struct CrustyFinApp {
    state: Entity<CrustyFinState>,
    focus_handle: FocusHandle,
    main_image_cache: Entity<RetainAllImageCache>,
    pub(super) artwork: super::artwork::ArtworkPrefetch,
    main_scroll: ScrollHandle,
    /// Whether the desktop's title bar is currently taken away for playback.
    native_title_bar_hidden: bool,
    cw_scroll: ScrollHandle,
    rec_all_scroll: ScrollHandle,
    rec_mov_scroll: ScrollHandle,
    rec_shw_scroll: ScrollHandle,
    rec_nextup_scroll: ScrollHandle,
    genre_scrolls: [ScrollHandle; shelf::GENRE_IDS.len()],
    cast_scroll: ScrollHandle,
    /// The Import page, while it is open.
    import_page: Option<Entity<ImportPage>>,
    youtube_search_input: Entity<TextInput>,
    music_search_input: Entity<TextInput>,
    details_episode_search_input: Entity<TextInput>,

    mounted_modal_key: Option<ActiveModal>,
    mounted_modal: Option<MountedModal>,
    pending_modal_focus: bool,
    needs_root_focus: bool,
    last_nav_key: NavKey,
    /// Set while a menu, dialog or video is over the page: where the keyboard was when it opened,
    /// and whether a video hid the page.
    covered: Option<(Option<gpui::Point<Pixels>>, bool)>,
    last_nav_depth: usize,
    /// Where each page was left: its scroll, and what the keyboard was on.
    left_at: std::collections::HashMap<NavKey, (gpui::Point<Pixels>, Option<gpui::Point<Pixels>>)>,
    last_content_generation: u64,
    last_season_scroll_epoch: u64,
    last_details_season_key: (Option<String>, Option<String>),
    smooth_scroll_token: u64,
    music_seek_bounds: Rc<Cell<Bounds<Pixels>>>,
    music_vol_bounds: Rc<Cell<Bounds<Pixels>>>,
    music_dragging_seek: bool,
    music_dragging_vol: bool,
    music_seek_hovered: bool,
    music_vol_hovered: bool,
    music_poll_running: bool,
    _subs: Vec<Subscription>,
}

impl CrustyFinApp {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let state = cx.new(|cx| {
            CrustyFinState::new(cx)
        });

        let st_ctx = state.clone();
        text_input::register_menu_broker(cx, move |req, app| {
            st_ctx.update(app, |s, cx| {
                s.context_menu = None;
                s.text_input_menu = Some(req);
                cx.notify();
            });
        });

        let youtube_search_input = cx.new(|cx| {
            TextInput::new(cx)
                .with_placeholder(tr("Search archive..."))
                .text_size(px(crate::ui::theme::ft(SEARCH_INPUT_TEXT_PX)))
        });
        let music_search_input = cx.new(|cx| {
            TextInput::new(cx)
                .with_placeholder(tr("Search music..."))
                .text_size(px(crate::ui::theme::ft(SEARCH_INPUT_TEXT_PX)))
        });
        let details_episode_search_input = cx.new(|cx| {
            TextInput::new(cx)
                .with_placeholder(tr("Find episode..."))
                .text_size(px(crate::ui::theme::ft(EPISODE_SEARCH_TEXT_PX)))
        });

        let sub_state = cx.observe(&state, |this, state_entity, cx| {
            let (
                cur_gen,
                s_epoch,
                eps_loading,
                in_details,
                ui_scale,
                d_item,
                d_season,
                ep_search_empty,
                music_active,
            ) = {
                let r = state_entity.read(cx);
                (
                    r.content_generation,
                    r.season_scroll_epoch,
                    r.details_episodes_loading,
                    r.selected_media_for_details.is_some(),
                    r.home_prefs.ui_scale.factor(1440.0),
                    r.selected_media_for_details.as_ref().map(|m| m.id.clone()),
                    r.selected_season_id.clone(),
                    r.details_episode_search.is_empty(),
                    r.music_player.is_some(),
                )
            };
            if music_active && !this.music_poll_running {
                this.start_music_poll_loop(cx);
            }
            // These inputs live for the whole session, so follow font-scale changes here.
            let search_px = px(crate::ui::theme::ft(SEARCH_INPUT_TEXT_PX));
            let episode_px = px(crate::ui::theme::ft(EPISODE_SEARCH_TEXT_PX));
            this.youtube_search_input.update(cx, |i, cx| i.set_text_size(search_px, cx));
            this.music_search_input.update(cx, |i, cx| i.set_text_size(search_px, cx));
            this.details_episode_search_input
                .update(cx, |i, cx| i.set_text_size(episode_px, cx));
            if cur_gen != this.last_content_generation {
                this.last_content_generation = cur_gen;
                this.artwork = Default::default();
                this.youtube_search_input.update(cx, |i, cx| i.clear(cx));
                this.music_search_input.update(cx, |i, cx| i.clear(cx));
                this.details_episode_search_input.update(cx, |i, cx| i.clear(cx));
                this.smooth_scroll_token = this.smooth_scroll_token.wrapping_add(1);
                this.main_scroll.set_offset(point(px(0.), px(0.)));
            }
            let d_key = (d_item, d_season);
            if d_key != this.last_details_season_key {
                this.last_details_season_key = d_key;
                this.details_episode_search_input.update(cx, |i, cx| i.clear(cx));
            } else if ep_search_empty && !this.details_episode_search_input.read(cx).is_empty() {
                this.details_episode_search_input.update(cx, |i, cx| i.clear(cx));
            }
            if s_epoch != this.last_season_scroll_epoch && !eps_loading && in_details {
                this.last_season_scroll_epoch = s_epoch;
                this.start_season_smooth_scroll(ui_scale, cx);
            }
            this.sync_modal(cx);
            let importing = this.state.read(cx).active_view_category() == ViewCategory::Import;
            if importing != this.import_page.is_some() {
                let st = this.state.clone();
                this.import_page = importing.then(|| cx.new(|cx| ImportPage::new(st, cx)));
            }
            if let Some(page) = this.import_page.clone()
                && let Some(item) = this.state.update(cx, |s, _| s.version_of.take())
            {
                page.update(cx, |p, cx| p.add_version_of(item, cx));
            }
            cx.notify();
        });

        let st_y = state.clone();
        let sub_y = cx.subscribe(&youtube_search_input, move |_, _, ev: &TextInputEvent, cx| {
            if let TextInputEvent::Change(q) = ev {
                let q = q.clone();
                st_y.update(cx, |s, cx| {
                    s.youtube_search = q;
                    cx.notify();
                });
            }
        });

        let st_mu = state.clone();
        let sub_mu = cx.subscribe(&music_search_input, move |_, _, ev: &TextInputEvent, cx| {
            if let TextInputEvent::Change(q) = ev {
                let q = q.clone();
                st_mu.update(cx, |s, cx| {
                    s.music_search = q;
                    cx.notify();
                });
            }
        });

        let st_ep = state.clone();
        let sub_ep = cx.subscribe(&details_episode_search_input, move |_, _, ev: &TextInputEvent, cx| {
            if let TextInputEvent::Change(q) = ev {
                let q = q.clone();
                st_ep.update(cx, |s, cx| {
                    s.details_episode_search = q;
                    cx.notify();
                });
            }
        });

        let main_image_cache = RetainAllImageCache::new(cx);
        let sub_hover = cx.subscribe(&state, |this, _, event: &super::artwork::CardHover, cx| {
            this.artwork.on_hover(event, cx);
        });

        let mut app = Self {
            state,
            focus_handle: cx.focus_handle(),
            main_image_cache,
            artwork: Default::default(),
            main_scroll: ScrollHandle::new(),
            cw_scroll: ScrollHandle::new(),
            rec_all_scroll: ScrollHandle::new(),
            rec_mov_scroll: ScrollHandle::new(),
            rec_shw_scroll: ScrollHandle::new(),
            rec_nextup_scroll: ScrollHandle::new(),
            genre_scrolls: Default::default(),
            cast_scroll: ScrollHandle::new(),
            import_page: None,
            youtube_search_input,
            music_search_input,
            details_episode_search_input,
            mounted_modal_key: None,
            mounted_modal: None,
            pending_modal_focus: false,
            needs_root_focus: true,
            last_nav_key: ("home".into(), None),
            last_nav_depth: 0,
            left_at: Default::default(),
            covered: None,
            last_content_generation: 0,
            last_season_scroll_epoch: 0,
            last_details_season_key: (None, None),
            smooth_scroll_token: 0,
            native_title_bar_hidden: false,
            music_seek_bounds: Rc::new(Cell::new(Bounds::default())),
            music_vol_bounds: Rc::new(Cell::new(Bounds::default())),
            music_dragging_seek: false,
            music_dragging_vol: false,
            music_seek_hovered: false,
            music_vol_hovered: false,
            music_poll_running: false,
            _subs: vec![sub_state, sub_y, sub_mu, sub_ep, sub_hover],
        };
        app.sync_modal(cx);
        app
    }

    fn start_music_poll_loop(&mut self, cx: &mut Context<Self>) {
        if self.music_poll_running {
            return;
        }
        self.music_poll_running = true;
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(160))
                    .await;
                let mut keep_going = false;
                let updated = this.update(cx, |this, cx| {
                    keep_going = this.state.update(cx, |s, cx| s.poll_music_player_tick(cx));
                    if keep_going {
                        cx.notify();
                    } else {
                        this.music_poll_running = false;
                    }
                });
                if updated.is_err() || !keep_going {
                    let _ = this.update(cx, |this, _| {
                        this.music_poll_running = false;
                    });
                    break;
                }
            }
        })
        .detach();
    }

    fn apply_music_seek_x(&mut self, mouse_x: Pixels, cx: &mut Context<Self>) {
        let Some(frac) = bounds_fraction_x(self.music_seek_bounds.get(), mouse_x) else {
            return;
        };
        self.state.update(cx, |s, cx| {
            if let Some(mp) = s.music_player.as_ref() {
                let snap = mp.player.snapshot();
                let dur = if snap.duration_secs > 0.1 {
                    snap.duration_secs
                } else {
                    mp.current_item
                        .total_duration_seconds
                        .filter(|&d| d > 0)
                        .unwrap_or_else(|| mp.current_item.duration_minutes.max(0).saturating_mul(60))
                        as f64
                };
                if dur > 0.1 {
                    s.music_seek_absolute(frac as f64 * dur, cx);
                }
            }
        });
        cx.notify();
    }

    fn apply_music_vol_x(&mut self, mouse_x: Pixels, cx: &mut Context<Self>) {
        let Some(frac) = bounds_fraction_x(self.music_vol_bounds.get(), mouse_x) else {
            return;
        };
        self.state.update(cx, |s, cx| {
            s.music_set_volume((frac as f64) * 100.0, cx);
        });
        cx.notify();
    }

    pub fn state_entity(&self) -> Entity<CrustyFinState> {
        self.state.clone()
    }

    fn start_season_smooth_scroll(&mut self, ui_scale: f32, cx: &mut Context<Self>) {
        self.smooth_scroll_token = self.smooth_scroll_token.wrapping_add(1);
        let tok = self.smooth_scroll_token;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(24)).await;
            let mut init_pos: Option<(f32, f32)> = None;
            let start_time = std::time::Instant::now();
            let duration = Duration::from_millis(320);

            loop {
                let mut keep_going = true;
                let _ = this.update(cx, |this, cx| {
                    if this.smooth_scroll_token != tok {
                        keep_going = false;
                        return;
                    }
                    let max_y = f32::from(this.main_scroll.max_offset().height).max(0.0);
                    let (start_y, target_y) = match init_pos {
                        Some(pair) => (pair.0, pair.1.min(max_y)),
                        None => {
                            let cur = (-f32::from(this.main_scroll.offset().y)).max(0.0);
                            let tgt = (cur + 230.0 * ui_scale).min(max_y);
                            init_pos = Some((cur, tgt));
                            (cur, tgt)
                        }
                    };
                    if (target_y - start_y).abs() < 2.0 {
                        keep_going = false;
                        return;
                    }
                    let elapsed = start_time.elapsed().as_secs_f32() / duration.as_secs_f32();
                    let t = elapsed.clamp(0.0, 1.0);
                    let eased = 1.0 - (1.0 - t).powi(3);
                    let next_y = start_y + (target_y - start_y) * eased;
                    this.main_scroll.set_offset(point(px(0.), px(-next_y)));
                    cx.notify();
                    if t >= 1.0 {
                        keep_going = false;
                    }
                });
                if !keep_going {
                    break;
                }
                cx.background_executor().timer(Duration::from_millis(12)).await;
            }
        })
        .detach();
    }

    fn sync_modal(&mut self, cx: &mut Context<Self>) {
        let desired = self.state.read(cx).active_modal.clone();
        if desired == self.mounted_modal_key {
            return;
        }
        let closing_modal = self.mounted_modal_key.is_some() && desired.is_none();
        self.mounted_modal_key = desired.clone();
        if closing_modal {
            self.needs_root_focus = true;
        }
        self.mounted_modal = desired.map(|modal| {
            let st = self.state.clone();
            self.pending_modal_focus = true;
            match modal {
                ActiveModal::StartupWizard => {
                    MountedModal::StartupWizard(cx.new(|cx| StartupWizardModal::new(st, cx)))
                }
                ActiveModal::ProfileSwitcher { sign_in_to } => MountedModal::ProfileSwitcher(
                    cx.new(|cx| ProfileSwitcherModal::new(st, sign_in_to, cx)),
                ),
                ActiveModal::Settings(tab) => {
                    MountedModal::Settings(cx.new(|cx| SettingsModal::new(st, tab, cx)))
                }
                ActiveModal::QuickSearch => {
                    MountedModal::QuickSearch(cx.new(|cx| QuickSearchModal::new(st, cx)))
                }
                ActiveModal::ServerDashboard => {
                    MountedModal::ServerDashboard(cx.new(|cx| ServerDashboardModal::new(st, cx)))
                }
                ActiveModal::EditImages {
                    item_id,
                    item_name,
                    origin,
                    ..
                } => MountedModal::EditImages(
                    cx.new(|cx| EditImagesModal::new(st, item_id, item_name, origin, cx)),
                ),
                ActiveModal::EditMetadata {
                    item_id,
                    item_name,
                    item_type,
                    initial_identify,
                    origin,
                } => MountedModal::EditMetadata(cx.new(|cx| {
                    EditMetadataModal::new(st, item_id, item_name, item_type, initial_identify, origin, cx)
                })),
                ActiveModal::MediaInfo(item_id, origin) => {
                    MountedModal::MediaInfo(cx.new(|cx| MediaInfoModal::new(st, item_id, origin, cx)))
                }
                ActiveModal::Copies { item_id, title, origin } => {
                    MountedModal::Copies(cx.new(|cx| CopiesModal::new(st, item_id, title, origin, cx)))
                }
                ActiveModal::Subtitles { item_id, title, origin } => {
                    MountedModal::Subtitles(cx.new(|cx| SubtitlesModal::new(st, item_id, title, origin, cx)))
                }
                ActiveModal::AudioTag { item_id, title, origin } => {
                    MountedModal::AudioTag(cx.new(|cx| AudioTagModal::new(st, item_id, title, origin, cx)))
                }
                ActiveModal::Follow { of, title } => MountedModal::Follow(cx.new(|cx| FollowModal::new(st, of, title, cx))),
                ActiveModal::CloseWhileConverting => MountedModal::Close(cx.new(|_| CloseModal::new(st))),
            }
        });
    }

    fn on_quick_search(
        &mut self,
        _: &crate::QuickSearch,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.state.update(cx, |s, cx| {
            if s.active_session.is_some() && s.active_modal.is_none() {
                s.active_modal = Some(ActiveModal::QuickSearch);
                cx.notify();
            }
        });
    }

    fn on_toggle_fullscreen(
        &mut self,
        _: &crate::ToggleFullscreen,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.toggle_fullscreen();
        cx.notify();
    }

    fn on_open_settings(
        &mut self,
        _: &crate::OpenSettings,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.state.update(cx, |s, cx| {
            if s.active_session.is_some() && s.active_modal.is_none() {
                s.active_modal = Some(ActiveModal::Settings(SettingsTab::HomeLayout));
                cx.notify();
            }
        });
    }

    fn on_refresh_view(
        &mut self,
        _: &crate::RefreshView,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.state.update(cx, |s, cx| {
            if s.active_session.is_some() && s.active_modal.is_none() {
                s.refresh_current_view(cx);
            }
        });
    }

    fn on_go_back(
        &mut self,
        _: &crate::GoBack,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.state.update(cx, |s, cx| {
            if s.active_modal.is_none() {
                s.navigate_back(cx);
            }
        });
    }

    fn on_go_forward(
        &mut self,
        _: &crate::GoForward,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.state.update(cx, |s, cx| {
            if s.active_modal.is_none() {
                s.navigate_forward(cx);
            }
        });
    }

    /// Escape and mouse Back can dismiss a text menu above a dialog, but not the dialog itself;
    /// Escape goes on to `escape_modal` for that.
    fn dismiss_active_overlay(s: &mut CrustyFinState, cx: &mut Context<CrustyFinState>) -> bool {
        if s.text_input_menu.is_some() {
            s.text_input_menu = None;
            cx.notify();
            return true;
        }
        if s.active_modal.is_some() {
            return false;
        }
        if s.context_menu.is_some() {
            s.context_menu = None;
            cx.notify();
            return true;
        }
        if s.open_sort_dropdown.take().is_some() {
            cx.notify();
            return true;
        }
        if let Some(mp) = s.music_player.as_mut()
            && (mp.art_expanded || mp.queue_open)
        {
            mp.art_expanded = false;
            mp.queue_open = false;
            cx.notify();
            return true;
        }
        false
    }

    fn on_escape(
        &mut self,
        _: &crate::EscapePressed,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.state.read(cx).active_modal.is_none()
            && let Some(player) = self.state.read(cx).active_inbuilt_player.clone()
        {
            player.update(cx, |v, cx| v.handle_escape(window, cx));
            return;
        }
        if text_input::is_focused(window) && self.mounted_modal.is_none() {
            self.focus_handle.focus(window);
            return;
        }
        let mut closed_something = false;
        let mut over_modal = false;
        self.state.update(cx, |s, cx| {
            if Self::dismiss_active_overlay(s, cx) {
                closed_something = true;
                return;
            }
            if s.active_modal.is_some() {
                over_modal = true;
                return;
            }
            // Escape closes a details page or music drill-down; it never hops between top-level
            // tabs. Mouse Back, Alt+Left and Backspace walk the full history.
            let in_subpage = s.selected_media_for_details.is_some() || s.music_drill_title.is_some();
            if in_subpage && s.navigate_back(cx) {
                closed_something = true;
            }
        });
        if over_modal {
            self.escape_modal(window, cx);
            return;
        }
        if closed_something && self.state.read(cx).active_modal.is_none() {
            self.needs_root_focus = true;
        }
    }

    /// Escape over a dialog: it first backs out of whatever is open inside it (a confirmation, a
    /// prompt, a sub-page), then closes the way its X does. The first-run wizard has no X, and
    /// the profile picker has none until someone is signed in, so Escape leaves those open.
    fn escape_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let showing = self.state.read(cx).active_modal.clone();
        let Some(showing) = showing else {
            return;
        };
        if self.mounted_modal_key.as_ref() == Some(&showing) {
            let backed_out = match self.mounted_modal.clone() {
                Some(MountedModal::ProfileSwitcher(m)) => m.update(cx, |m, cx| m.back_out(cx)),
                Some(MountedModal::ServerDashboard(m)) => m.update(cx, |m, cx| m.back_out(cx)),
                Some(MountedModal::EditImages(m)) => m.update(cx, |m, cx| m.back_out(cx)),
                Some(MountedModal::EditMetadata(m)) => m.update(cx, |m, cx| m.back_out(cx)),
                Some(MountedModal::StartupWizard(_))
                | Some(MountedModal::Settings(_))
                | Some(MountedModal::QuickSearch(_))
                | Some(MountedModal::MediaInfo(_))
                | Some(MountedModal::Close(_))
                | Some(MountedModal::Copies(_))
                | Some(MountedModal::Subtitles(_))
                | Some(MountedModal::AudioTag(_))
                | Some(MountedModal::Follow(_))
                | None => false,
            };
            if backed_out {
                return;
            }
        }
        // Typed edits that Esc would throw away: the first Esc only leaves the field (the dialog's
        // fields are what take focus in it).
        if matches!(showing, ActiveModal::EditMetadata { .. })
            && window
                .focused(cx)
                .is_some_and(|focused| focused != self.focus_handle)
        {
            self.focus_handle.focus(window);
            return;
        }
        self.state.update(cx, |s, cx| match showing {
            ActiveModal::StartupWizard => {}
            ActiveModal::ProfileSwitcher { .. } => {
                if s.active_session.is_some() {
                    s.active_modal = None;
                    cx.notify();
                }
            }
            ActiveModal::Settings(_) => s.dismiss_settings_modal(cx),
            ActiveModal::QuickSearch
            | ActiveModal::ServerDashboard
            | ActiveModal::EditImages { .. }
            | ActiveModal::EditMetadata { .. }
            | ActiveModal::CloseWhileConverting
            | ActiveModal::Copies { .. }
            | ActiveModal::Subtitles { .. }
            | ActiveModal::AudioTag { .. }
            | ActiveModal::Follow { .. }
            | ActiveModal::MediaInfo(..) => {
                s.active_modal = None;
                cx.notify();
            }
        });
    }

    /// The keys that move around the page or dialog: arrows, Enter, and Menu for what a right
    /// click opens.
    fn move_by_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let mods = ev.keystroke.modifiers;
        if mods.control || mods.alt || mods.platform || mods.function || mods.shift {
            return false;
        }
        let key = ev.keystroke.key.as_str();
        let typing = text_input::is_focused(window);
        if let Some(dir) = key_nav::Direction::from_key(key) {
            use key_nav::Direction::{Down, Up};
            // In a text field, left and right move its caret; up and down leave it, and so do the
            // others while there is nothing in it.
            if typing {
                if !matches!(dir, Up | Down) && !text_input::is_focused_empty(window) {
                    return false;
                }
                self.focus_handle.focus(window);
            }
            return key_nav::step(dir, window);
        }
        match key {
            "enter" if !typing => key_nav::activate(window, cx),
            "menu" | "contextmenu" if !typing => key_nav::open_menu(window, cx),
            "space" if !typing && self.mounted_modal.is_some() => key_nav::activate(window, cx),
            _ => false,
        }
    }

    fn handle_root_key_down(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(player) = self.state.read(cx).active_inbuilt_player.clone() {
            // The player's keys, when its focus went elsewhere (a menu that held it closed, or the
            // window came back from picture-in-picture).
            if self.mounted_modal.is_none() && !text_input::is_focused(window) {
                player.update(cx, |player, cx| player.handle_key(ev, window, cx));
            }
            return;
        }
        if self.move_by_key(ev, window, cx) {
            cx.stop_propagation();
            return;
        }
        if self.mounted_modal.is_some() || text_input::is_focused(window) {
            return;
        }
        if self.state.read(cx).active_session.is_none() {
            return;
        }
        let mods = ev.keystroke.modifiers;
        if mods.control || mods.alt || mods.platform || mods.function {
            return;
        }

        let key = ev.keystroke.key.as_str();
        let show_details = self.state.read(cx).selected_media_for_details.is_some();
        let active_cat = self.state.read(cx).active_view_category();

        match key {
            "/" => {
                self.state.update(cx, |s, cx| {
                    s.active_modal = Some(ActiveModal::QuickSearch);
                    cx.notify();
                });
                cx.stop_propagation();
            }
            "1" | "2" | "3" | "4" | "5" | "6" => {
                let idx = key.parse::<usize>().unwrap_or(1) - 1;
                self.state.update(cx, |s, cx| {
                    if idx == 0 {
                        s.select_nav_view("home", cx);
                    } else if let Some(view) = s.library_views.get(idx - 1) {
                        let vid = view.id.clone();
                        s.select_nav_view(vid, cx);
                    }
                });
                cx.stop_propagation();
            }
            "backspace" => {
                let handled = self.state.update(cx, |s, cx| {
                    if s.active_modal.is_none() {
                        s.navigate_back(cx)
                    } else {
                        false
                    }
                });
                if handled {
                    cx.stop_propagation();
                }
            }
            "r" => {
                self.state.update(cx, |s, cx| s.refresh_current_view(cx));
                cx.stop_propagation();
            }
            "p" => {
                if let Some(it) = self.state.read(cx).current_details_or_hero_item() {
                    self.state.update(cx, |s, cx| {
                        s.play_item(it, None, None, None, true, cx);
                    });
                    cx.stop_propagation();
                }
            }
            "space" => {
                let st_read = self.state.read(cx);
                let in_hero_or_details = show_details
                    || (active_cat == ViewCategory::Home
                        && st_read.current_details_or_hero_item().is_some());
                if in_hero_or_details {
                    if let Some(it) = st_read.current_details_or_hero_item() {
                        self.state.update(cx, |s, cx| {
                            s.play_item(it, None, None, None, true, cx);
                        });
                        cx.stop_propagation();
                    }
                } else if st_read.music_player.is_some() {
                    self.state.update(cx, |s, cx| s.music_toggle_pause(cx));
                    cx.stop_propagation();
                }
            }
            "f" => {
                if let Some(it) = self.state.read(cx).current_details_or_hero_item() {
                    self.state.update(cx, |s, cx| s.toggle_favorite(it, cx));
                    cx.stop_propagation();
                }
            }
            "w" => {
                if let Some(it) = self.state.read(cx).current_details_or_hero_item() {
                    self.state.update(cx, |s, cx| s.toggle_watched(it, cx));
                    cx.stop_propagation();
                }
            }
            "i" => {
                if let Some(it) = self.state.read(cx).current_details_or_hero_item()
                    && crate::ui::components::context_menu::supports_media_info(
                        it.media_type.as_deref(),
                    ) {
                        self.state.update(cx, |s, cx| {
                            let (origin, id) = s.admin_target(&it);
                            s.active_modal = Some(ActiveModal::MediaInfo(id, origin));
                            cx.notify();
                        });
                        cx.stop_propagation();
                    }
            }
            _ => {}
        }
    }
}

/// A shelf on Home, built only while near the screen.
fn home_shelf(
    name: ShelfName,
    id: &'static str,
    items: &[MediaItem],
    state: &CrustyFinState,
    entity: &Entity<CrustyFinState>,
    scroll: &ScrollHandle,
    metrics: &DisplayMetrics,
) -> gpui::AnyElement {
    let key = format!("{id}-{}-{}-{}", items.len(), metrics.d, metrics.home_card_factor);
    crate::ui::widgets::virtual_grid::lazy_section(key.into(), || {
        render_shelf(name, id, items, state, entity.clone(), scroll, metrics).into_any_element()
    })
}

impl Focusable for CrustyFinApp {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for CrustyFinApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _perf = crate::perf::span(crate::perf::Span::App);
        transitions::begin_frame();
        crate::ui::widgets::tape::set_dpi(window.scale_factor());
        key_nav::begin_frame(&self.main_scroll);
        window_frame::sync_main_window(window);
        // Images that failed while the server was unreachable are cached as failures by GPUI; once
        // the server answers again, evict them from every image cache so they reload.
        let retry = crate::http::take_retryable_image_failures();
        if !retry.is_empty() {
            let resources: Vec<Resource> = retry
                .into_iter()
                .map(|u| Resource::Uri(SharedUri::from(u)))
                .collect();
            self.main_image_cache.update(cx, |c, cx| {
                for res in &resources {
                    c.remove(res, window, cx);
                }
            });
            crate::ui::widgets::cover_image::evict_cover_uris(&resources, window, cx);
            for res in &resources {
                cx.remove_asset::<gpui::ImgResourceLoader>(res);
            }
            log::info!("Retrying {} image(s) that failed while the server was unreachable", resources.len());
        }
        if self.pending_modal_focus {
            self.pending_modal_focus = false;
            key_nav::enter_page(window);
            // A dialog that takes focus outranks an older request to focus the page behind it;
            // left set, that request would pull focus back out of the dialog on the next frame
            // (the first-run wizard's address field lost its caret this way).
            self.needs_root_focus = false;
            match &self.mounted_modal {
                Some(MountedModal::StartupWizard(w)) => w.read(cx).focus_initial(window, cx),
                Some(MountedModal::ProfileSwitcher(p)) => p.read(cx).focus_initial(window, cx),
                Some(MountedModal::QuickSearch(q)) => q.read(cx).focus_input(window, cx),
                _ => {}
            }
        } else if self.needs_root_focus
            || (self.mounted_modal.is_none() && window.focused(cx).is_none())
        {
            self.needs_root_focus = false;
            self.focus_handle.focus(window);
        }
        // A focused field can stop being drawn, as when a dialog goes to another page, and GPUI
        // then sends keys nowhere: Escape and the shortcuts stop working. Once this frame is
        // drawn, if focus hasn't moved since and nothing drawn holds it, the root takes it.
        let root = self.focus_handle.clone();
        let focus_at_render = window.focused(cx);
        window.on_next_frame(move |window, cx| {
            if window.focused(cx) == focus_at_render && !root.contains_focused(window, cx) {
                window.focus(&root);
            }
        });

        self.artwork.warm(&self.state, &self.main_image_cache, window, cx);

        let nav_key = {
            let st = self.state.read(cx);
            (
                st.active_view_id.clone(),
                st.selected_media_for_details
                    .as_ref()
                    .map(|m| m.id.clone())
                    .or_else(|| {
                        (st.active_view_category() == ViewCategory::Music)
                            .then(|| {
                                st.music_drill_title
                                    .as_ref()
                                    .map(|t| format!("music-drill:{t}"))
                            })
                            .flatten()
                    }),
            )
        };
        let (playing, menu) = {
            let st = self.state.read(cx);
            (st.active_inbuilt_player.is_some(), st.context_menu.is_some())
        };
        if playing || menu || self.mounted_modal.is_some() {
            let covered = self.covered.get_or_insert((key_nav::position(), false));
            covered.1 |= playing;
        } else if let Some((at, by_player)) = self.covered.take()
            && nav_key == self.last_nav_key
            && key_nav::active()
        {
            if by_player {
                key_nav::uncovered();
            }
            match at {
                Some(at) => key_nav::restore(at, window),
                None => key_nav::enter_page(window),
            }
        }
        if nav_key != self.last_nav_key {
            let depth = self.state.read(cx).nav_back_stack.len();
            let back = depth < self.last_nav_depth;
            self.last_nav_depth = depth;
            let left = std::mem::replace(&mut self.last_nav_key, nav_key);
            self.left_at.insert(left, (self.main_scroll.offset(), key_nav::position()));
            let returned = self.left_at.remove(&self.last_nav_key).filter(|_| back);
            crate::ui::widgets::virtual_grid::reset();
            self.smooth_scroll_token = self.smooth_scroll_token.wrapping_add(1);
            self.main_scroll.set_offset(returned.map_or(point(px(0.), px(0.)), |r| r.0));
            self.cast_scroll.set_offset(point(px(0.), px(0.)));
            transitions::cancel_horizontal_scroll("det-cast-scroll");
            if self.mounted_modal.is_none() {
                self.needs_root_focus = true;
                self.focus_handle.focus(window);
                match returned.and_then(|r| r.1).filter(|_| key_nav::active()) {
                    Some(at) => key_nav::restore(at, window),
                    None => key_nav::enter_page(window),
                }
                // Ready for a link, however the page was opened.
                if let Some(page) = &self.import_page {
                    self.needs_root_focus = false;
                    page.read(cx).focus_link(window, cx);
                }
            }
        }

        let details_ambient_source = {
            let st = self.state.read(cx);
            let in_music_drill =
                st.active_view_category() == ViewCategory::Music && st.music_drill_title.is_some();
            if let Some(item) = st.selected_media_for_details.as_ref() {
                let primary = if !item.backdrop_url.is_empty() {
                    item.backdrop_url.clone()
                } else {
                    item.poster_url.clone()
                };
                Some((item.id.clone(), primary, item.poster_url.clone()))
            } else if in_music_drill {
                let item_opt = st
                    .music_drill_item
                    .as_ref()
                    .or_else(|| st.music_drill_items.first());
                item_opt.and_then(|item| {
                    let primary = if !item.poster_url.is_empty() {
                        item.poster_url.clone()
                    } else {
                        item.backdrop_url.clone()
                    };
                    if primary.is_empty() && item.backdrop_url.is_empty() {
                        None
                    } else {
                        Some((
                            format!("music-{}", item.id),
                            primary,
                            item.backdrop_url.clone(),
                        ))
                    }
                })
            } else {
                None
            }
        };

        let details_ambient = details_ambient_source.map(|(item_id, bg_uri, fb_uri)| {
            let raw_pal = resolve_backdrop_ambient(
                &self.main_image_cache,
                &bg_uri,
                &fb_uri,
                window,
                cx,
            );
            let target_t = if raw_pal.is_tinted { 1.0 } else { 0.0 };
            let anim_key = format!("det-ambient-{}", item_id);
            transitions::set_target(&anim_key, target_t, 280, window, cx);
            let t = transitions::get_or_init(&anim_key, target_t);
            raw_pal.blend_from_neutral(t)
        });

        let ambient_cover = {
            let state = self.state.read(cx);
            match &state.selected_media_for_details {
                Some(item) => crate::ui::widgets::cover_card::cover_url(item),
                None if !state.ambient_cover.is_empty() => state.ambient_cover.clone(),
                None => state
                    .home_label_item()
                    .map(|i| crate::ui::widgets::cover_card::cover_url(&i))
                    .unwrap_or_default(),
            }
        };
        let ambient = crate::ui::ambient::render_ambient(&ambient_cover, window, cx);
        let state = self.state.read(cx);
        let win_handle = window.window_handle();
        let need_win_handle = state.main_window_handle != Some(win_handle);
        if need_win_handle {
            self.state.update(cx, |s, _| {
                s.main_window_handle = Some(win_handle);
            });
        }
        let state = self.state.read(cx);
        let vp = window.viewport_size();
        let (metrics, rail_w) = DisplayMetrics::for_page(
            vp.width.into(),
            vp.height.into(),
            &state.home_prefs,
        );
        crate::ui::widgets::virtual_grid::begin_frame(
            f32::from(self.main_scroll.offset().y),
            f32::from(vp.height),
            f32::from(vp.width) - rail_w,
        );
        let show_details = state.selected_media_for_details.is_some();
        let active_cat = state.active_view_category();
        let home_prefs = state.home_prefs.normalized();
        let auth_failed = state.session_auth_failed;
        let toast = state.toast.clone();
        let ctx_menu = state.context_menu.clone();
        let txt_menu = state.text_input_menu.clone();
        let inbuilt_player = state.active_inbuilt_player.clone();
        let player_covers = inbuilt_player.is_some();
        let active_music_snap = if inbuilt_player.is_none() {
            state.music_player.as_ref().map(|mp| mp.player.snapshot())
        } else {
            None
        };
        let has_music_bar = active_music_snap.is_some();
        let music_art_expanded = state
            .music_player
            .as_ref()
            .is_some_and(|mp| mp.art_expanded);
        let music_queue_open = state
            .music_player
            .as_ref()
            .is_some_and(|mp| mp.queue_open);
        crate::ui::modals::set_dialog_scale(&metrics);
        let bar_h = music_bar_height(&metrics);
        let entity = self.state.clone();

        let root_bg = details_ambient
            .as_ref()
            .filter(|p| p.is_tinted)
            .map(|p| p.page_deep)
            .unwrap_or_else(colors::canvas);

        // Desktops that leave the title bar to the app (GNOME on Wayland) get ours. Over the
        // player it comes and goes with the player's controls.
        let player_hud = inbuilt_player.as_ref().map(|p| p.read(cx).hud_visible());
        let bar_surface = match player_hud {
            None => Some(window_frame::BarSurface::Page),
            Some(hud) => hud.then_some(window_frame::BarSurface::Video),
        };
        // Optionally the desktop's own title bar goes too while the controls are hidden (#3).
        let hide_native_bar = state.media_prefs.hide_title_bar_during_playback
            && player_hud == Some(false)
            && !window.is_fullscreen()
            && !window.is_maximized();
        if self.native_title_bar_hidden != hide_native_bar {
            self.native_title_bar_hidden = hide_native_bar;
            crate::set_native_title_bar_hidden(window, hide_native_bar);
        }
        let frame_bar = bar_surface
            .filter(|_| window_frame::title_bar_height() > 0.0)
            .map(|surface| {
                let st = self.state.clone();
                window_frame::title_bar(
                    window,
                    surface,
                    Rc::new(move |window, cx| close_main_window(&st, window, cx)),
                )
            });
        let frame_edges = window_frame::resize_edges(window);

        image_cache(self.main_image_cache.clone())
            .size_full()
            .relative()
            .child(
                div()
                    .id("crustyfin-root")
                    .relative()
                    .size_full()
                    .flex()
                    .flex_col()
                    .bg(root_bg)
                    .font_family(theme::interface_font())
                    .text_color(colors::text_primary())
                    .child(key_nav::mouse_watch())
                    .track_focus(&self.focus_handle)
                    .on_action(cx.listener(Self::on_quick_search))
                    .on_action(cx.listener(Self::on_escape))
                    .on_action(cx.listener(Self::on_toggle_fullscreen))
                    .on_action(cx.listener(Self::on_open_settings))
                    .on_action(cx.listener(Self::on_refresh_view))
                    .on_action(cx.listener(Self::on_go_back))
                    .on_action(cx.listener(Self::on_go_forward))
                    .on_key_down(cx.listener(Self::handle_root_key_down))
                    .on_mouse_down(
                        MouseButton::Navigate(gpui::NavigationDirection::Back),
                        cx.listener(|this, _, window, cx| {
                            if this.state.read(cx).active_modal.is_none()
                                && let Some(player) = this.state.read(cx).active_inbuilt_player.clone()
                            {
                                player.update(cx, |v, cx| v.handle_escape(window, cx));
                                cx.stop_propagation();
                                return;
                            }
                            this.state.update(cx, |s, cx| {
                                if !Self::dismiss_active_overlay(s, cx) && s.active_modal.is_none() {
                                    s.navigate_back(cx);
                                }
                            });
                            cx.stop_propagation();
                        }),
                    )
                    .on_mouse_down(
                        MouseButton::Navigate(gpui::NavigationDirection::Forward),
                        cx.listener(|this, _, _, cx| {
                            if this.state.read(cx).active_inbuilt_player.is_some() {
                                return;
                            }
                            this.state.update(cx, |s, cx| {
                                if s.active_modal.is_none()
                                    && s.context_menu.is_none()
                                    && s.text_input_menu.is_none()
                                {
                                    s.navigate_forward(cx);
                                }
                            });
                            cx.stop_propagation();
                        }),
                    )
                    .on_mouse_move(cx.listener(|this, ev: &gpui::MouseMoveEvent, _, cx| {
                        if this.music_dragging_seek {
                            this.apply_music_seek_x(ev.position.x, cx);
                        } else if this.music_dragging_vol {
                            this.apply_music_vol_x(ev.position.x, cx);
                        }
                    }))
                    .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, cx| {
                        if this.music_dragging_seek || this.music_dragging_vol {
                            this.music_dragging_seek = false;
                            this.music_dragging_vol = false;
                            cx.notify();
                        }
                    }))
                    .on_mouse_up_out(MouseButton::Left, cx.listener(|this, _, _, cx| {
                        if this.music_dragging_seek || this.music_dragging_vol {
                            this.music_dragging_seek = false;
                            this.music_dragging_vol = false;
                            cx.notify();
                        }
                    }))
                    .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                        this.state.update(cx, |s, cx| {
                            let mut changed = false;
                            if s.open_sort_dropdown.take().is_some() {
                                changed = true;
                            }
                            if let Some(mp) = s.music_player.as_mut()
                                && mp.queue_open {
                                    mp.queue_open = false;
                                    changed = true;
                                }
                            if changed {
                                cx.notify();
                            }
                        });
                    }))
                    // The built-in player covers the whole window, so the browse UI under it is
                    // not built while it plays: otherwise every video frame would lay it out.
                    .when(!player_covers, |root| root.child(ambient).child(
                        div()
                            .relative()
                            .flex_1()
                            .min_h_0()
                            .w_full()
                            .pl(px(rail_w))
                    // Main Vertical Scroll Container
                    .child(
                        div()
                            .id("main-viewport-scroll")
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&self.main_scroll)
                            .on_scroll_wheel(cx.listener(|this, _: &gpui::ScrollWheelEvent, _, cx| {
                                this.smooth_scroll_token = this.smooth_scroll_token.wrapping_add(1);
                                let st_read = this.state.read(cx);
                                if this.mounted_modal.is_some()
                                    || st_read.context_menu.is_some()
                                    || st_read.text_input_menu.is_some()
                                    || st_read.active_inbuilt_player.is_some()
                                {
                                    cx.stop_propagation();
                                    return;
                                }
                            }))
                            .child(
                                div()
                                    .w_full()
                                    .flex()
                                    .flex_col()
                                    .map(|scroll_body| {
                        if show_details {
                            let pal = details_ambient.unwrap_or_else(AmbientPagePalette::neutral);
                            return scroll_body.child(render_details_page(
                                state,
                                entity.clone(),
                                &metrics,
                                &pal,
                                &self.details_episode_search_input,
                                &self.cast_scroll,
                            ));
                        }
                        if auth_failed {
                            let st_reauth = entity.clone();
                            return scroll_body.child(
                                div()
                                    .pt(px(120.))
                                    .pb(px(80.))
                                    .px(px(32.))
                                    .flex()
                                    .flex_col()
                                    .items_center()
                                    .justify_center()
                                    .gap(px(16.))
                                    .child(icon(IconName::ShieldCheck, 40., colors::amber_light()))
                                    .child(
                                        div()
                                            .text_size(px(crate::ui::theme::ft(22.)))
                                            .font_weight(gpui::FontWeight::BLACK)
                                            .text_color(colors::text_primary())
                                            .child(tr("Session Expired or Revoked")),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(crate::ui::theme::ft(13.)))
                                            .text_color(colors::text_muted())
                                            .child(tr("Re-authenticate your Jellyfin profile to resume browsing.")),
                                    )
                                    .child({
                                        let reauth_t = transitions::is_hover_animated("reauth-btn");
                                        div()
                                            .id("reauth-btn")
                                            .relative()
                                            .cursor(CursorStyle::PointingHand)
                                            .px(px(22.))
                                            .py(px(10.))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .text_size(px(crate::ui::theme::ft(13.)))
                                            .font_weight(gpui::FontWeight::EXTRA_BOLD)
                                            .text_color(colors::on_accent())
                                            .on_point(|hovered, window, cx| {
                                                transitions::set_target(
                                                    "reauth-btn",
                                                    if *hovered { 1.0 } else { 0.0 },
                                                    175,
                                                    window,
                                                    cx,
                                                );
                                            })
                                            .on_press(move |_, _, cx| {
                                                st_reauth.update(cx, |s, cx| {
                                                    s.open_profile_switcher(None, cx);
                                                });
                                            })
                                            .child(hover_pill_layer(reauth_t, 2.0, radii::pill(), lerp_hsla(
                                                    colors::accent(),
                                                    colors::accent_hover(),
                                                    reauth_t,
                                                )))
                                            .child(tr("Sign In Again"))
                                    }),
                            );
                        }

                        if state.active_session.is_none() && state.is_initializing {
                            return scroll_body.child(
                                crate::ui::components::loading_skeleton::render_home_loading_screen(&metrics),
                            );
                        }

                        match active_cat {
                            ViewCategory::Home => {
                                if (state.is_initializing || state.is_loading_content)
                                    && state.continue_watching.is_empty()
                                    && state.recently_added.is_empty()
                                    && state.recently_added_movies.is_empty()
                                    && state.recently_added_shows.is_empty()
                                {
                                    return scroll_body.child(
                                        crate::ui::components::loading_skeleton::render_home_loading_screen(&metrics),
                                    );
                                }
                                let mut col = scroll_body
                                    .pt(px(window_frame::title_bar_height() + metrics.d(44.)))
                                    .pb(px(metrics.d(60.)))
                                    .pl(px(metrics.d(56.)))
                                    .flex()
                                    .flex_col();
                                let genres = shelf::genre_shelves(state);
                                let label = render_home_label(state, entity.clone(), &metrics);
                                let mut label = Some(div().pr(px(metrics.d(56.))).child(label));
                                for sec in home_prefs.sections.iter().filter(|s| s.enabled) {
                                    let (id, name, items, scroll): (_, _, &[_], _) = match sec.kind {
                                        HomeSectionKind::HeroSpotlight => {
                                            col = col.children(label.take());
                                            continue;
                                        }
                                        HomeSectionKind::GenreShelves => {
                                            for ((i, (genre, items)), scroll) in
                                                genres.iter().enumerate().zip(&self.genre_scrolls)
                                            {
                                                col = col.child(home_shelf(
                                                    ShelfName::Genre(genre),
                                                    shelf::GENRE_IDS[i],
                                                    items,
                                                    state,
                                                    &entity,
                                                    scroll,
                                                    &metrics,
                                                ));
                                            }
                                            continue;
                                        }
                                        HomeSectionKind::ContinueWatching => {
                                            (shelf::CONTINUE, tr("Continue Watching"), &state.continue_watching, &self.cw_scroll)
                                        }
                                        HomeSectionKind::RecentlyAddedMovies => {
                                            ("home-movies", tr("Movies just in"), &state.recently_added_movies, &self.rec_mov_scroll)
                                        }
                                        HomeSectionKind::RecentlyAddedShows => {
                                            ("home-shows", tr("Shows just in"), &state.recently_added_shows, &self.rec_shw_scroll)
                                        }
                                        HomeSectionKind::RecentlyAddedAll => {
                                            ("home-new", tr("Just in"), &state.recently_added, &self.rec_all_scroll)
                                        }
                                        HomeSectionKind::NextUpEpisodes => {
                                            ("home-next", tr("Next Up Episodes"), &state.next_up_shows, &self.rec_nextup_scroll)
                                        }
                                    };
                                    if !items.is_empty() {
                                        col = col.child(home_shelf(
                                            ShelfName::Printed(name),
                                            id,
                                            items,
                                            state,
                                            &entity,
                                            scroll,
                                            &metrics,
                                        ));
                                    }
                                }
                                col
                            }
                            ViewCategory::Movies | ViewCategory::TvShows | ViewCategory::Other => {
                                let which = match active_cat {
                                    ViewCategory::Movies => Catalog::Movies,
                                    ViewCategory::TvShows => Catalog::Shows,
                                    _ => Catalog::Custom,
                                };
                                scroll_body.child(render_catalog(
                                    which,
                                    state,
                                    entity.clone(),
                                    &self.rec_nextup_scroll,
                                    &metrics,
                                ))
                            }
                            ViewCategory::Import => scroll_body.children(self.import_page.clone()),
                            ViewCategory::YouTube => scroll_body.child(render_youtube_catalog(
                                state,
                                entity.clone(),
                                &self.youtube_search_input,
                                &metrics,
                            )),
                            ViewCategory::Music => {
                                let pal = details_ambient
                                    .unwrap_or_else(AmbientPagePalette::neutral);
                                scroll_body.child(render_music_catalog(
                                    state,
                                    entity.clone(),
                                    &self.music_search_input,
                                    &metrics,
                                    &pal,
                                ))
                            }
                            ViewCategory::Playlists => {
                                scroll_body.child(render_playlists_view(
                                    state,
                                    entity.clone(),
                                    &metrics,
                                ))
                            }
                            ViewCategory::LiveTv => scroll_body.child(render_live_tv_catalog(
                                state,
                                entity.clone(),
                                &metrics,
                            )),
                        }
                    }),
                    ),
            ))
            // The side bar, over the page's left edge (hidden behind the initial setup wizard)
            .when(state.active_session.is_some() && !player_covers, |root| {
                root.child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .bottom(px(if has_music_bar { bar_h } else { 0.0 }))
                        .child(render_side_bar(state, entity.clone(), &metrics)),
                )
            })
            // Floating Context Menu
            .when_some(ctx_menu, |root, menu| {
                root.child(render_context_menu(
                    &menu,
                    state,
                    entity.clone(),
                    details_ambient.as_ref(),
                    window,
                ))
            })
                    )
            // Docked Bottom Music Player Bar
            .when_some(active_music_snap, |root, snap_bar| {
                let st_seek = cx.entity();
                let st_seek_h = cx.entity();
                let st_vol = cx.entity();
                let st_vol_h = cx.entity();
                root.child(render_music_player_bar(
                    state,
                    &snap_bar,
                    entity.clone(),
                    &metrics,
                    self.music_seek_bounds.clone(),
                    self.music_vol_bounds.clone(),
                    self.music_dragging_seek,
                    self.music_dragging_vol,
                    self.music_seek_hovered,
                    self.music_vol_hovered,
                    move |x, _, cx| {
                        st_seek.update(cx, |this, cx| {
                            this.music_dragging_seek = true;
                            this.apply_music_seek_x(x, cx);
                        });
                    },
                    move |hovered, _, cx| {
                        st_seek_h.update(cx, |this, cx| {
                            this.music_seek_hovered = hovered;
                            cx.notify();
                        });
                    },
                    move |x, _, cx| {
                        st_vol.update(cx, |this, cx| {
                            this.music_dragging_vol = true;
                            this.apply_music_vol_x(x, cx);
                        });
                    },
                    move |hovered, _, cx| {
                        st_vol_h.update(cx, |this, cx| {
                            this.music_vol_hovered = hovered;
                            cx.notify();
                        });
                    },
                ))
            })
            // Expanded Album Art Overlay (accessible across all pages)
            .when(has_music_bar && music_art_expanded, |root| {
                root.child(render_music_expanded_art_overlay(
                    state,
                    entity.clone(),
                    &metrics,
                ))
            })
            // Music Up-Next Queue Popover
            .when(has_music_bar && music_queue_open, |root| {
                root.child(render_music_queue_overlay(
                    state,
                    entity.clone(),
                    &metrics,
                ))
            })
            // Inbuilt MPV Player Viewport (covers main browsing UI inside the same app window)
            .when_some(inbuilt_player, |root, player_view| {
                root.child(player_view)
            })
            // Active Modal Stack
            .when_some(self.mounted_modal.as_ref(), |root, mounted| {
                root.child(match mounted {
                    MountedModal::StartupWizard(m) => m.clone().into_any_element(),
                    MountedModal::ProfileSwitcher(m) => m.clone().into_any_element(),
                    MountedModal::Settings(m) => m.clone().into_any_element(),
                    MountedModal::QuickSearch(m) => m.clone().into_any_element(),
                    MountedModal::ServerDashboard(m) => m.clone().into_any_element(),
                    MountedModal::EditImages(m) => m.clone().into_any_element(),
                    MountedModal::EditMetadata(m) => m.clone().into_any_element(),
                    MountedModal::MediaInfo(m) => m.clone().into_any_element(),
                    MountedModal::Close(m) => m.clone().into_any_element(),
                    MountedModal::Copies(m) => m.clone().into_any_element(),
                    MountedModal::Subtitles(m) => m.clone().into_any_element(),
                    MountedModal::AudioTag(m) => m.clone().into_any_element(),
                    MountedModal::Follow(m) => m.clone().into_any_element(),
                })
                // The search shows what is chosen itself.
                .when(!matches!(mounted, MountedModal::QuickSearch(_)), |root| {
                    root.child(key_nav::chosen_ring())
                })
            })
            // TextInput Right-Click Menu (floats above modals and main canvas)
            .when_some(txt_menu, |root, req| {
                root.child(render_text_input_context_menu(&req, entity.clone(), cx, window))
            })
            // Bottom-right Toast Banner
            .when_some(toast, |root, t| {
                let action_t = transitions::is_hover_animated("toast-action");
                let st_action = entity.clone();
                root.child(
                    div()
                        .id("app-toast")
                        .occlude()
                        .absolute()
                        .max_w(px(metrics.d(900.)))
                        .bottom(px(if has_music_bar { bar_h + 18.0 } else { 24.0 }))
                        .right(px(24.))
                        .px(px(metrics.d(26.)))
                        .py(px(metrics.d(18.)))
                        .rounded(radii::control())
                        .bg(colors::surface())
                        .border_1()
                        .border_color(if t.is_error {
                            colors::red_border()
                        } else {
                            colors::border_medium()
                        })
                        .shadow_xl()
                        .flex()
                        .items_center()
                        .gap(px(metrics.d(14.)))
                        .text_size(px(metrics.d(24.)))
                        .text_color(if t.is_error {
                            colors::red_light()
                        } else {
                            colors::text_primary()
                        })
                        .child(icon(
                            if t.is_error {
                                IconName::AlertCircle
                            } else {
                                IconName::CheckCircle2
                            },
                            metrics.d(26.),
                            if t.is_error {
                                colors::red_light()
                            } else {
                                colors::emerald_light()
                            },
                        ))
                        .child(div().min_w_0().child(t.message))
                        .when_some(t.action, |el, action| {
                            el.child(
                                div()
                                    .id("toast-action")
                                    .cursor(CursorStyle::PointingHand)
                                    .ml(px(4.))
                                    .px(px(10.))
                                    .py(px(3.))
                                    .rounded(radii::pill())
                                    .border_1()
                                    .border_color(lerp_hsla(
                                        colors::border_medium(),
                                        colors::accent(),
                                        action_t,
                                    ))
                                    .bg(lerp_hsla(
                                        gpui::rgba(0x00000000).into(),
                                        colors::pill_hover(),
                                        action_t,
                                    ))
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(colors::text_primary())
                                    .on_point(|hovered, window, cx| {
                                        transitions::set_target(
                                            "toast-action",
                                            if *hovered { 1.0 } else { 0.0 },
                                            150,
                                            window,
                                            cx,
                                        );
                                    })
                                    .on_press(move |_, _, cx| {
                                        cx.stop_propagation();
                                        st_action.update(cx, |s, cx| match action {
                                            ToastAction::UndoRemoval(id) => s.undo_row_removal(id, cx),
                                        });
                                    })
                                    .child(action.label()),
                            )
                        })
                        .with_animation(
                            "toast-slide-in",
                            Animation::new(Duration::from_millis(160)).with_easing(gpui::ease_out_quint()),
                            |el, delta| el.opacity(delta),
                        ),
                )
            }),
            )
            .children(frame_bar)
            .children(frame_edges)
    }
}

/// Saves the position of whatever is playing and stops it, before the main window goes away.
pub fn finish_playback_before_close(state: &Entity<CrustyFinState>, cx: &mut gpui::App) {
    let player_view = state.read(cx).active_inbuilt_player.clone();
    let stopped_inbuilt = player_view.and_then(|pv| pv.update(cx, |v, cx| v.close_from_state(cx)));
    state.update(cx, |s, _| s.flush_active_playback_on_app_close(stopped_inbuilt));
}

/// What the app-drawn close button does: the same as the desktop's close button.
pub fn close_main_window(state: &Entity<CrustyFinState>, window: &mut Window, cx: &mut gpui::App) {
    if !state.update(cx, |s, cx| s.may_close(cx)) {
        return;
    }
    finish_playback_before_close(state, cx);
    window.remove_window();
}

fn resolve_backdrop_ambient(
    cache: &Entity<RetainAllImageCache>,
    primary_uri: &str,
    fallback_uri: &str,
    window: &mut Window,
    cx: &mut gpui::App,
) -> AmbientPagePalette {
    for uri in [primary_uri, fallback_uri] {
        if uri.is_empty() {
            continue;
        }
        if let Some(hit) = theme::get_cached_ambient_palette(uri) {
            return hit;
        }
        let res = Resource::Uri(SharedUri::from(uri.to_string()));
        let loaded = cache.update(cx, |c, cx| c.load(&res, window, cx));
        match loaded {
            Some(Ok(img)) => {
                return theme::extract_and_cache_ambient_palette(uri, &img);
            }
            Some(Err(_)) => continue,
            None => return AmbientPagePalette::neutral(),
        }
    }
    AmbientPagePalette::neutral()
}

fn render_playlists_view(
    state: &CrustyFinState,
    entity: Entity<CrustyFinState>,
    metrics: &DisplayMetrics,
) -> impl IntoElement {
    let cols = metrics.poster_cols;
    let gap = metrics.s(18.0);
    let usable_w = (metrics.vw - metrics.page_pad_x * 2.0).max(720.0);
    let col_h = ((usable_w - (cols as f32 - 1.0) * gap) / cols as f32)
        .max(120.0)
        .round();
    let pad_x = metrics.page_pad_x;
    let top_pad = metrics.nav_height + metrics.s(16.0);
    let title_px = metrics.section_title_px + metrics.t(4.0);
    let card_title_px = metrics.card_title_px;
    let card_sub_px = metrics.card_sub_px;
    let st_ref = entity.clone();

    div()
        .w_full()
        .pt(px(top_pad))
        .pb(px(metrics.s(48.)))
        .px(px(pad_x))
        .flex()
        .flex_col()
        .gap(px(metrics.s(20.)))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .flex()
                        .items_baseline()
                        .gap(px(metrics.s(10.)))
                        .child(
                            div()
                                .text_size(px(title_px))
                                .font_weight(gpui::FontWeight::BLACK)
                                .text_color(colors::text_primary())
                                .child(state.active_view_title(tr("Playlists"))),
                        )
                        .child(
                            div()
                                .text_size(px(metrics.t(13.)))
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .text_color(colors::text_muted())
                                .child(trf("{} items", &[&state.playlists_catalog.len()])),
                        ),
                )
                .child({
                    let ref_t = transitions::is_hover_animated("playlists-refresh-btn");
                    div()
                        .id("playlists-refresh-btn")
                        .relative()
                        .cursor(CursorStyle::PointingHand)
                        .size(px(metrics.s(36.)))
                        .flex()
                        .items_center()
                        .justify_center()
                        .on_point(|hovered, window, cx| {
                            transitions::set_target(
                                "playlists-refresh-btn",
                                if *hovered { 1.0 } else { 0.0 },
                                175,
                                window,
                                cx,
                            );
                        })
                        .on_press(move |_, _, cx| {
                            st_ref.update(cx, |s, cx| s.load_playlists_catalog(cx));
                        })
                        .child(hover_pill_layer(ref_t, 1.5 * metrics.scale, radii::pill(), lerp_hsla(colors::surface(), colors::pill_hover(), ref_t)))
                        .child(icon(
                            IconName::RefreshCw,
                            metrics.s(14.),
                            lerp_hsla(colors::text_secondary(), colors::text_primary(), ref_t),
                        ))
                }),
        )
        .map(|col| {
            if state.playlists_loading {
                col.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(16.0 * metrics.scale))
                        .child(
                            div().flex().items_center().child(
                                crate::ui::components::loading_skeleton::status_loading_pill(
                                    "pl-sync-pill",
                                    tr("Loading Playlists...").to_string(),
                                    metrics.scale,
                                ),
                            ),
                        )
                        .child(
                            crate::ui::components::loading_skeleton::render_poster_grid_skeleton(
                                "pl-skel", metrics, 2,
                            ),
                        ),
                )
            } else if state.playlists_catalog.is_empty() {
                col.child(
                    div()
                        .py(px(72.))
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap(px(8.))
                        .child(icon(IconName::Layers, 32., colors::text_subtle()))
                        .child(
                            div()
                                .text_size(px(crate::ui::theme::ft(15.)))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(colors::text_secondary())
                                .child(tr("No playlists found on server")),
                        ),
                )
            } else {
                col.child(
                    div()
                        .grid()
                        .grid_cols(cols)
                        .gap(px(gap))
                        .children(state.playlists_catalog.iter().map(|pl| {
                            render_poster_card_scaled(
                                pl,
                                "pl-view",
                                None,
                                col_h,
                                card_title_px,
                                card_sub_px,
                                metrics.scale,
                                entity.clone(),
                            )
                        })),
                )
            }
        })
}
