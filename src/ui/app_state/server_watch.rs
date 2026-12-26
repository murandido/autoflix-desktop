//! Tells an administrator what goes wrong on the server without anything else showing it: backups
//! that stop, and files that can't get to Google Drive.

use std::time::{Duration, Instant};

use gpui::Context;

use super::CrustyFinState;
use crate::backend::imports::ImportClient;
use crate::i18n::{tr, trf};

const LOOK_EVERY: Duration = Duration::from_secs(10 * 60);

#[derive(Default)]
pub(super) struct ServerWatch {
    /// Who the rest is about.
    client: Option<ImportClient>,
    next_look: Option<Instant>,
    /// Days since the last backup, when that is too long.
    late: Option<u64>,
    /// Titles that have been trying to get to the Drive for too long.
    stuck: Vec<String>,
}

impl CrustyFinState {
    /// What is wrong on the signed-in server, each with what it means.
    pub fn server_warnings(&self) -> Vec<(String, &'static str)> {
        let watch = &self.server_watch;
        let same = self.admin_session(None).is_some_and(|s| watch.client.as_ref().is_some_and(|c| c.is_for(&s.server_url, &s.token)));
        if !same {
            return Vec::new();
        }
        let stuck = (!watch.stuck.is_empty()).then(|| {
            let advice = tr("It still plays, but the only copy is on the server. Leave it there and look at the connection with Google Drive.");
            (trf("Can't reach Google Drive for over 2 hours: {}", &[&watch.stuck.join(", ")]), advice)
        });
        let late = watch.late.map(|days| {
            let advice = tr("It should make one every day. If the server is lost, users, progress and favorites since then go with it.");
            (trf("The server's last backup was {} days ago", &[&days]), advice)
        });
        stuck.into_iter().chain(late).collect()
    }

    /// Called every couple of seconds.
    pub(super) fn tick_server_watch(&mut self, cx: &mut Context<Self>) {
        let Some(session) = self.admin_session(None) else { return };
        if !self.server_watch.client.as_ref().is_some_and(|c| c.is_for(&session.server_url, &session.token)) {
            let client = Some(ImportClient::new(&session.server_url, &session.token));
            self.server_watch = ServerWatch { client, ..Default::default() };
        }
        if self.server_watch.next_look.is_some_and(|t| Instant::now() < t) {
            return;
        }
        self.server_watch.next_look = Some(Instant::now() + LOOK_EVERY);
        let Some(client) = self.server_watch.client.clone() else { return };
        cx.spawn(async move |this, cx| {
            let asked = client.clone();
            let (backup, stuck) = crate::tokio_rt::run_tokio(async move { tokio::join!(asked.last_backup(), asked.stuck_uploads()) }).await;
            let _ = this.update(cx, |state, cx| {
                // Another profile may have come in meanwhile.
                if !state.admin_session(None).is_some_and(|s| client.is_for(&s.server_url, &s.token)) {
                    return;
                }
                let said = state.server_warnings();
                // Without an answer, what was known still stands.
                if let Ok(last) = backup {
                    state.server_watch.late = last.filter(|l| l.late).map(|l| l.days);
                }
                if let Ok(stuck) = stuck {
                    state.server_watch.stuck = stuck;
                }
                for (text, advice) in state.server_warnings() {
                    // Another day or another title is not news of its own.
                    if !said.iter().any(|(_, a)| *a == advice) {
                        state.show_toast(text, true, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}
