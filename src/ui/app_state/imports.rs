//! Follows the server's imports after the import page is left, and brings what arrives into the
//! library on screen.

use std::collections::HashSet;
use std::time::Duration;

use gpui::Context;

use super::CrustyFinState;
use crate::backend::imports::{ImportClient, ImportJob, ImportStatus, VersionStatus};
use crate::i18n::trf;

/// Jellyfin scans the folder and looks the title up after the file is in place, so the library is
/// read again twice, for a quick scan and for a slow one.
const RELOADS: [u64; 2] = [8, 40];

/// What is already in: each original by its import, and each smaller copy.
fn arrived(jobs: &[ImportJob]) -> HashSet<(String, Option<usize>)> {
    let mut all = HashSet::new();
    for job in jobs {
        if job.status == ImportStatus::Done {
            all.insert((job.id.clone(), None));
        }
        for (i, v) in job.versions.iter().enumerate() {
            if v.status == VersionStatus::Done {
                all.insert((job.id.clone(), Some(i)));
            }
        }
    }
    all
}

impl CrustyFinState {
    /// Watches until every import settles. `known` is the list as last seen. One watch at a time.
    pub fn follow_imports(&mut self, client: ImportClient, known: &[ImportJob], cx: &mut Context<Self>) {
        let generation = self.content_generation;
        if self.following_imports == Some(generation) || known.iter().all(ImportJob::is_settled) {
            return;
        }
        self.following_imports = Some(generation);
        let mut seen = arrived(known);
        cx.spawn(async move |this, cx| {
            // Seconds left until each reload still owed.
            let mut owed: Vec<u64> = Vec::new();
            let mut busy = true;
            const STEP: u64 = 4;
            while busy || !owed.is_empty() {
                cx.background_executor().timer(Duration::from_secs(STEP)).await;
                let mut fresh = Vec::new();
                if busy {
                    let client = client.clone();
                    // A failed look is tried again; the server may be restarting.
                    if let Ok(jobs) = crate::tokio_rt::run_tokio(async move { client.list().await }).await {
                        busy = !jobs.iter().all(ImportJob::is_settled);
                        let now = arrived(&jobs);
                        fresh = jobs
                            .iter()
                            .filter(|j| !j.was_in_library())
                            .filter(|j| now.contains(&(j.id.clone(), None)) && !seen.contains(&(j.id.clone(), None)))
                            .map(|j| j.media.label())
                            .collect();
                        if now.difference(&seen).next().is_some() {
                            owed = RELOADS.to_vec();
                        }
                        seen = now;
                    }
                }
                let due = owed.iter().any(|s| *s <= STEP);
                owed = owed.into_iter().filter(|s| *s > STEP).map(|s| s - STEP).collect();
                let same_profile = this.update(cx, |state, cx| {
                    if state.content_generation != generation {
                        return false;
                    }
                    for label in fresh {
                        state.show_toast(trf("{} was added to the library", &[&label]), false, cx);
                    }
                    if due {
                        state.load_content(cx);
                    }
                    true
                });
                if !same_profile.unwrap_or(false) {
                    return;
                }
            }
            let _ = this.update(cx, |state, _| {
                if state.following_imports == Some(generation) {
                    state.following_imports = None;
                }
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_original_and_each_copy_arrive_on_their_own() {
        let jobs = |status: &str, copy: &str| -> Vec<ImportJob> {
            serde_json::from_value(serde_json::json!([{
                "id": "a", "media": {"type": "movie", "title": "M", "year": null}, "status": status,
                "downloaded": 1, "total": 1, "error": null,
                "versions": [{"kind": "720p", "status": copy, "progress": 0.0, "estimate": null, "size": null, "note": null}]
            }]))
            .unwrap()
        };
        assert!(arrived(&jobs("downloading", "pending")).is_empty());
        assert_eq!(arrived(&jobs("done", "converting")).len(), 1);
        assert_eq!(arrived(&jobs("done", "done")).len(), 2);
    }
}
