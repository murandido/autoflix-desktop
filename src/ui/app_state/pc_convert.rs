//! Makes the server's smaller versions on this computer while the app is open: looks for work,
//! steps aside while something plays or on battery, and says so before the app closes.

use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::Context;

use super::{ActiveModal, CrustyFinState};
use crate::backend::cache::default_cache_dir;
use crate::backend::imports::{ImportClient, ImportJob, VersionKind};
use crate::backend::pc_convert::{self, Card, Now, Taken, Work};
use crate::backend::wake_lock::{WakeLockGuard, WakeMode};

/// How fast the last conversion here really went, network and all.
const SPEED_KEY: &str = "pc_convert_speed";
const LOOK_EVERY: Duration = Duration::from_secs(60);
/// While imports are under way and the next one may be ready any moment.
const LOOK_OFTEN: Duration = Duration::from_secs(5);

/// Why a conversion here is waiting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hold {
    Watching,
    Battery,
}

#[derive(Default)]
enum Looked {
    #[default]
    NotYet,
    Looking,
    Found(Option<Card>),
}

struct Running {
    client: ImportClient,
    work: Arc<Work>,
    awake: WakeLockGuard,
    shown: Option<Now>,
}

#[derive(Default)]
pub(super) struct PcConvert {
    card: Looked,
    running: Option<Running>,
    taken: Taken,
    looking: bool,
    next_look: Option<Instant>,
    hold: Option<Hold>,
    /// The user chose to close anyway.
    closing: bool,
}

impl CrustyFinState {
    /// This computer's card, with the speed to expect of it. Looks for one the first time.
    pub fn conversion_card(&mut self, cx: &mut Context<Self>) -> Option<Card> {
        match &self.pc_convert.card {
            Looked::Found(card) => card.clone().map(|c| Card { speed: self.usual_speed().unwrap_or(c.speed), ..c }),
            Looked::Looking => None,
            Looked::NotYet => {
                self.pc_convert.card = Looked::Looking;
                cx.spawn(async move |this, cx| {
                    let dir = default_cache_dir().join("conversions");
                    let card = crate::tokio_rt::run_tokio(async move { pc_convert::find_card(&dir).await }).await;
                    let _ = this.update(cx, |state, cx| {
                        state.pc_convert.card = Looked::Found(card);
                        cx.notify();
                    });
                })
                .detach();
                None
            }
        }
    }

    /// Whether the card is still being tried out.
    pub fn looking_for_card(&self) -> bool {
        matches!(self.pc_convert.card, Looked::Looking)
    }

    fn usual_speed(&self) -> Option<f64> {
        let speed = self.cache.get_setting(SPEED_KEY).ok()??.parse::<f64>().ok()?;
        (speed.is_finite() && speed > 0.0).then_some(speed)
    }

    /// What this computer is doing for version `kind` of import `job`, and what holds it up.
    pub fn converting_here(&self, job: &str, kind: VersionKind) -> Option<(Now, Option<Hold>)> {
        let now = self.pc_convert.running.as_ref()?.work.now()?;
        (now.job == job && now.kind == kind).then_some((now, self.pc_convert.hold))
    }

    /// Whether version `kind` of import `job` was this computer's to make.
    pub fn converted_here(&self, job: &str, kind: VersionKind) -> bool {
        self.pc_convert.taken.lock().unwrap().iter().any(|(j, k)| j == job && *k == kind)
    }

    /// What would keep a conversion from starting here.
    pub fn conversion_hold(&self) -> Option<Hold> {
        self.pc_convert.hold
    }

    /// Follows what was just put in the line on the signed-in server, and starts on it.
    pub fn follow_new_copies(&mut self, cx: &mut Context<Self>) {
        self.look_for_conversions();
        let Some(client) = self.conversion_client() else { return };
        cx.spawn(async move |this, cx| {
            let asked = client.clone();
            if let Ok(jobs) = crate::tokio_rt::run_tokio(async move { asked.list().await }).await {
                let _ = this.update(cx, |state, cx| state.follow_imports(client, &jobs, cx));
            }
        })
        .detach();
    }

    /// Looks for work soon, as after adding an import.
    pub fn look_for_conversions(&mut self) {
        self.pc_convert.next_look = None;
    }

    fn conversion_client(&self) -> Option<ImportClient> {
        let session = self.admin_session(None)?;
        Some(ImportClient::new(&session.server_url, &session.token))
    }

    /// Called every couple of seconds.
    pub(super) fn tick_pc_convert(&mut self, cx: &mut Context<Self>) {
        let watching = self.active_inbuilt_player.is_some()
            || self.active_pip_session.is_some()
            || !self.active_external_sessions.is_empty();
        let hold = if watching {
            Some(Hold::Watching)
        } else if pc_convert::on_battery() {
            Some(Hold::Battery)
        } else {
            None
        };
        if self.pc_convert.hold != hold {
            self.pc_convert.hold = hold;
            cx.notify();
        }

        let session = self.admin_session(None);
        if let Some(running) = &mut self.pc_convert.running {
            // Another profile has no business with this one's conversions.
            if !session.is_some_and(|s| running.client.is_for(&s.server_url, &s.token)) {
                running.work.stop();
                return;
            }
            running.work.set_paused(hold.is_some());
            running.awake.set(if hold.is_some() { WakeMode::Off } else { WakeMode::System });
            let now = running.work.now();
            if running.shown != now {
                running.shown = now;
                cx.notify();
            }
            return;
        }

        let pc = &self.pc_convert;
        let due = pc.next_look.is_none_or(|t| Instant::now() >= t);
        let hopeless = matches!(pc.card, Looked::Looking | Looked::Found(None));
        if !due || pc.looking || pc.closing || hopeless || hold.is_some() || !cfg!(target_os = "linux") {
            return;
        }
        let Some(client) = self.conversion_client() else { return };
        let wait = if self.following_imports.is_some() { LOOK_OFTEN } else { LOOK_EVERY };
        self.pc_convert.next_look = Some(Instant::now() + wait);
        self.pc_convert.looking = true;
        cx.spawn(async move |this, cx| {
            let asked = client.clone();
            let jobs = crate::tokio_rt::run_tokio(async move { asked.list().await }).await;
            let _ = this.update(cx, |state, cx| {
                state.pc_convert.looking = false;
                let waiting = |j: &ImportJob| j.versions.iter().any(|v| j.waits_for_pc(v));
                // The card is only tried out once there is something for it to do.
                if jobs.is_ok_and(|jobs| jobs.iter().any(waiting)) {
                    match state.conversion_card(cx) {
                        Some(_) => state.start_converting(client, cx),
                        None => state.look_for_conversions(),
                    }
                }
            });
        })
        .detach();
    }

    fn start_converting(&mut self, client: ImportClient, cx: &mut Context<Self>) {
        if self.pc_convert.running.is_some() || self.pc_convert.closing {
            return;
        }
        let work = Work::new(self.sent_originals(), self.pc_convert.taken.clone());
        work.set_paused(self.pc_convert.hold.is_some());
        let mut awake = WakeLockGuard::new();
        awake.set(WakeMode::System);
        self.pc_convert.running = Some(Running { client: client.clone(), work: work.clone(), awake, shown: None });
        cx.spawn(async move |this, cx| {
            let dir = default_cache_dir().join("conversions");
            let ended = crate::tokio_rt::try_run_tokio(pc_convert::work(client, dir, work)).await.and_then(|r| r);
            let _ = this.update(cx, |state, cx| {
                state.pc_convert.running = None;
                state.pc_convert.next_look = Some(Instant::now() + LOOK_OFTEN);
                match ended {
                    Ok(Some(speed)) => {
                        let _ = state.cache.set_setting(SPEED_KEY, &format!("{speed:.2}"));
                    }
                    Ok(None) => {}
                    Err(e) => log::info!("conversions stopped: {e:#}"),
                }
                if state.active_modal == Some(ActiveModal::CloseWhileConverting) && !state.pc_convert.closing && !state.is_uploading() {
                    state.active_modal = None;
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Asks before closing on a conversion or on files being sent. True when it is fine to go.
    pub fn may_close(&mut self, cx: &mut Context<Self>) -> bool {
        let busy = self.pc_convert.running.as_ref().is_some_and(|r| r.work.now().is_some());
        if !(busy || self.is_uploading()) || self.pc_convert.closing {
            return true;
        }
        self.active_modal = Some(ActiveModal::CloseWhileConverting);
        cx.notify();
        false
    }

    /// Stops converting and sending for good. It is over once [`Self::is_busy`] is false.
    pub fn stop_converting_to_close(&mut self) {
        self.pc_convert.closing = true;
        if let Some(r) = &self.pc_convert.running {
            r.work.stop();
        }
        self.stop_uploading();
    }

    pub(super) fn is_closing(&self) -> bool {
        self.pc_convert.closing
    }

    pub fn is_busy(&self) -> bool {
        self.is_converting() || self.is_uploading()
    }

    pub fn is_converting(&self) -> bool {
        self.pc_convert.running.is_some()
    }
}
