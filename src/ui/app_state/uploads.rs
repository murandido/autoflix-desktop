//! Sends the chosen files to the server one after the other while the app is open, and picks up
//! where it stopped the next time.

use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::Context;

use super::{ActiveModal, CrustyFinState};
use crate::backend::imports::ImportClient;
use crate::backend::uploads::{self, Originals, Sending, Sent, Upload};
use crate::backend::wake_lock::{WakeLockGuard, WakeMode};
use crate::i18n::trf;

const SAVED_KEY: &str = "uploads";
/// The last files that made it, kept to make smaller copies from.
const SENT_KEY: &str = "uploads_sent";
const SENT_KEPT: usize = 60;
/// Between tries of a file that can't go right now.
const AGAIN: Duration = Duration::from_secs(30);

struct Waiting {
    upload: Upload,
    /// Why it didn't go last time, and when to try again.
    held: Option<(&'static str, Instant)>,
}

struct Running {
    client: ImportClient,
    sending: Arc<Sending>,
    shown: u64,
    _awake: WakeLockGuard,
}

#[derive(Default)]
pub(super) struct Uploads {
    /// Read from disk the first time they are needed.
    list: Option<Vec<Waiting>>,
    originals: Option<Originals>,
    running: Option<Running>,
}

/// What this computer knows of a file it sends.
pub enum SendState {
    Sending(u64),
    Held(&'static str),
    InLine,
    /// All of it went; the server's list may not have caught up.
    Sent,
}

impl CrustyFinState {
    /// What the signed-in server is called in the list. Its address changes between home and away.
    pub fn upload_server(&self) -> Option<String> {
        let s = self.admin_session(None)?;
        Some(s.server_id.filter(|id| !id.is_empty()).unwrap_or(s.server_url))
    }

    fn uploads(&mut self) -> &mut Vec<Waiting> {
        let cache = &self.cache;
        self.uploads.list.get_or_insert_with(|| {
            let saved = cache.get_setting(SAVED_KEY).ok().flatten().unwrap_or_default();
            let list: Vec<Upload> = serde_json::from_str(&saved).unwrap_or_default();
            list.into_iter().map(|upload| Waiting { upload, held: None }).collect()
        })
    }

    pub(super) fn sent_originals(&mut self) -> Originals {
        let cache = &self.cache;
        let load = || {
            let saved = cache.get_setting(SENT_KEY).ok().flatten().unwrap_or_default();
            Originals::new(serde_json::from_str::<Vec<Upload>>(&saved).unwrap_or_default().into())
        };
        self.uploads.originals.get_or_insert_with(load).clone()
    }

    fn keep_original(&mut self, job: &str) {
        let Some(upload) = self.uploads().iter().find(|w| w.upload.job == job).map(|w| w.upload.clone()) else { return };
        let originals = self.sent_originals();
        let mut all = originals.lock().unwrap_or_else(|e| e.into_inner());
        all.push(upload);
        let extra = all.len().saturating_sub(SENT_KEPT);
        all.drain(..extra);
        let _ = self.cache.set_setting(SENT_KEY, &serde_json::to_string(&*all).unwrap_or_default());
    }

    fn save_uploads(&mut self) {
        let list: Vec<Upload> = self.uploads().iter().map(|w| w.upload.clone()).collect();
        let saved = serde_json::to_string(&list).unwrap_or_default();
        if let Err(e) = self.cache.set_setting(SAVED_KEY, &saved) {
            log::warn!("the files to send weren't saved: {e:#}");
        }
    }

    pub fn add_upload(&mut self, upload: Upload, cx: &mut Context<Self>) {
        self.uploads().push(Waiting { upload, held: None });
        self.save_uploads();
        self.tick_uploads(cx);
    }

    /// `None` when `job` doesn't come from this computer.
    pub fn sending_here(&self, job: &str) -> Option<SendState> {
        let Some(w) = self.uploads.list.iter().flatten().find(|w| w.upload.job == job) else {
            let sent = self.uploads.originals.as_ref()?.lock().unwrap_or_else(|e| e.into_inner());
            return sent.iter().any(|u| u.job == job).then_some(SendState::Sent);
        };
        Some(match (&self.uploads.running, &w.held) {
            (Some(r), _) if r.sending.job == job => SendState::Sending(r.shown),
            (_, Some((why, _))) => SendState::Held(why),
            _ => SendState::InLine,
        })
    }

    /// Called every couple of seconds.
    pub(super) fn tick_uploads(&mut self, cx: &mut Context<Self>) {
        let session = self.admin_session(None);
        let signed_in = self.upload_server();
        if let Some(r) = &mut self.uploads.running {
            let job = r.sending.job.clone();
            let sent = r.sending.sent();
            if r.shown != sent {
                r.shown = sent;
                cx.notify();
            }
            // Another profile has no business with this one's files; at another address, it starts over there.
            let same = session.is_some_and(|s| r.client.is_for(&s.server_url, &s.token));
            let wanted = self.uploads().iter().any(|w| w.upload.job == job);
            if !same || !wanted {
                if let Some(r) = &self.uploads.running {
                    r.sending.stop();
                }
            }
            return;
        }
        let (Some(session), Some(server), false) = (session, signed_in, self.is_closing()) else { return };
        let client = ImportClient::new(&session.server_url, &session.token);
        let now = Instant::now();
        let ready = |w: &&Waiting| w.upload.server == server && w.held.is_none_or(|(_, at)| now >= at);
        let Some(upload) = self.uploads().iter().find(ready).map(|w| w.upload.clone()) else { return };

        let sending = Arc::new(Sending::new(upload.job.clone()));
        let mut awake = WakeLockGuard::new();
        awake.set(WakeMode::System);
        self.uploads.running = Some(Running { client: client.clone(), sending: sending.clone(), shown: 0, _awake: awake });
        cx.notify();
        cx.spawn(async move |this, cx| {
            let (job, path) = (upload.job.clone(), upload.path.clone());
            let ended = crate::tokio_rt::try_run_tokio(async move {
                let ended = uploads::send(&client, &upload, &sending).await;
                if matches!(ended, Ok(Sent::Changed) | Err(_)) {
                    let _ = client.remove(&upload.job).await;
                }
                ended
            })
            .await
            .and_then(|r| r);
            let _ = this.update(cx, |state, cx| {
                state.uploads.running = None;
                let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
                match ended {
                    Ok(Sent::Stopped) => {}
                    Ok(Sent::Later(why)) => {
                        if let Some(w) = state.uploads().iter_mut().find(|w| w.upload.job == job) {
                            w.held = Some((why, Instant::now() + AGAIN));
                        }
                    }
                    Ok(Sent::All) => {
                        state.keep_original(&job);
                        state.forget_upload(&job);
                        state.look_for_conversions();
                    }
                    Ok(Sent::Gone) => state.forget_upload(&job),
                    Ok(Sent::Changed) => {
                        state.forget_upload(&job);
                        state.show_toast(trf("{} changed while it was being sent. Import it again.", &[&name]), true, cx);
                    }
                    Err(e) => {
                        state.forget_upload(&job);
                        state.show_toast(trf("{} wasn't sent: {}", &[&name, &format!("{e:#}")]), true, cx);
                    }
                }
                state.tick_uploads(cx);
                if state.active_modal == Some(ActiveModal::CloseWhileConverting) && !state.is_closing() && !state.is_busy() {
                    state.active_modal = None;
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn forget_upload(&mut self, job: &str) {
        self.uploads().retain(|w| w.upload.job != job);
        self.save_uploads();
    }

    pub fn is_uploading(&self) -> bool {
        self.uploads.running.is_some()
    }

    pub(super) fn stop_uploading(&mut self) {
        if let Some(r) = &self.uploads.running {
            r.sending.stop();
        }
    }
}
