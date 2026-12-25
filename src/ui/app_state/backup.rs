//! Tells an administrator when the server stops making backups, which nothing else would show.

use std::time::{Duration, Instant};

use gpui::Context;

use super::CrustyFinState;
use crate::backend::imports::ImportClient;
use crate::i18n::{tr, trf};

const LOOK_EVERY: Duration = Duration::from_secs(6 * 60 * 60);
/// After one that got no answer.
const LOOK_AGAIN: Duration = Duration::from_secs(5 * 60);

#[derive(Default)]
pub(super) struct BackupWatch {
    /// Who the rest is about.
    client: Option<ImportClient>,
    next_look: Option<Instant>,
    /// Days since the last one, when that is too long.
    late: Option<u64>,
}

impl CrustyFinState {
    /// What to say of the signed-in server's backups, if they stopped.
    pub fn backup_warning(&self) -> Option<String> {
        let session = self.admin_session(None)?;
        self.backup.client.as_ref().filter(|c| c.is_for(&session.server_url, &session.token))?;
        self.backup.late.map(|days| trf("The server's last backup was {} days ago", &[&days]))
    }

    /// Called every couple of seconds.
    pub(super) fn tick_backup(&mut self, cx: &mut Context<Self>) {
        let Some(session) = self.admin_session(None) else { return };
        if !self.backup.client.as_ref().is_some_and(|c| c.is_for(&session.server_url, &session.token)) {
            let client = Some(ImportClient::new(&session.server_url, &session.token));
            self.backup = BackupWatch { client, ..Default::default() };
        }
        if self.backup.next_look.is_some_and(|t| Instant::now() < t) {
            return;
        }
        self.backup.next_look = Some(Instant::now() + LOOK_AGAIN);
        let Some(client) = self.backup.client.clone() else { return };
        cx.spawn(async move |this, cx| {
            let asked = client.clone();
            let Ok(last) = crate::tokio_rt::run_tokio(async move { asked.last_backup().await }).await else { return };
            let _ = this.update(cx, |state, cx| {
                // Another profile may have come in meanwhile.
                if !state.admin_session(None).is_some_and(|s| client.is_for(&s.server_url, &s.token)) {
                    return;
                }
                let said = state.backup.late.is_some();
                state.backup.next_look = Some(Instant::now() + LOOK_EVERY);
                state.backup.late = last.filter(|l| l.late).map(|l| l.days);
                if let Some(text) = state.backup_warning().filter(|_| !said) {
                    state.show_toast(text, true, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// What the import page says under the warning.
    pub fn backup_advice() -> &'static str {
        tr("It should make one every day. If the server is lost, users, progress and favorites since then go with it.")
    }
}
