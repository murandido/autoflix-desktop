//! Sends video files from this computer to the server's import service, piece by piece. What has
//! arrived stays there, so a send goes on after a lost connection or a closed app.

use std::io::SeekFrom;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, UNIX_EPOCH};

use anyhow::Result;
use reqwest::{Method, StatusCode};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncReadExt, AsyncSeekExt};
use tokio::sync::watch;

use crate::backend::imports::{ImportClient, accepted};
use crate::i18n::tr;

/// Matches what the server takes at once.
const PIECE: usize = 8 << 20;
/// How many times in a row a piece may fail before the next file gets its turn.
const PATIENCE: u32 = 5;

/// A file on its way to the server. Kept across launches.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Upload {
    /// Which server, whatever address it is reached at.
    pub server: String,
    pub job: String,
    pub path: PathBuf,
    pub size: u64,
    /// When the file was last changed, in seconds. Another file in its place must not be mixed in.
    modified: u64,
}

impl Upload {
    pub fn new(server: String, job: String, path: PathBuf) -> Result<Self> {
        let (size, modified) = stamp(&std::fs::metadata(&path)?);
        Ok(Self { server, job, path, size, modified })
    }
}

/// Files already on the server that are still here too, so a smaller copy can be made of them
/// without downloading anything.
pub type Originals = Arc<Mutex<Vec<Upload>>>;

/// The file that became import `job`, while it is here unchanged.
pub fn original_here(originals: &Originals, job: &str) -> Option<PathBuf> {
    let all = originals.lock().unwrap_or_else(|e| e.into_inner());
    let up = all.iter().find(|u| u.job == job)?;
    let now = stamp(&std::fs::metadata(&up.path).ok()?);
    (now == (up.size, up.modified)).then(|| up.path.clone())
}

fn stamp(m: &std::fs::Metadata) -> (u64, u64) {
    let modified = m.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok());
    (m.len(), modified.map_or(0, |d| d.as_secs()))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sent {
    All,
    /// The server no longer expects it.
    Gone,
    /// The file changed on this computer, so what was sent is worthless.
    Changed,
    /// Told to stop.
    Stopped,
    /// Worth another go later, for the reason given.
    Later(&'static str),
}

/// What a send under way shows and hears.
pub struct Sending {
    pub job: String,
    sent: Mutex<u64>,
    stop: watch::Sender<bool>,
}

impl Sending {
    pub fn new(job: String) -> Self {
        Self { job, sent: Mutex::new(0), stop: watch::channel(false).0 }
    }

    pub fn stop(&self) {
        self.stop.send_replace(true);
    }

    pub fn sent(&self) -> u64 {
        *self.sent.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn show(&self, at: u64) {
        *self.sent.lock().unwrap_or_else(|e| e.into_inner()) = at;
    }
}

#[derive(Deserialize)]
struct Received {
    received: u64,
}

pub async fn send(client: &ImportClient, up: &Upload, sending: &Sending) -> Result<Sent> {
    let mut stop = sending.stop.subscribe();
    tokio::select! {
        r = pieces(client, up, sending) => r,
        _ = async { drop(stop.wait_for(|s| *s).await) } => Ok(Sent::Stopped),
    }
}

async fn pieces(client: &ImportClient, up: &Upload, sending: &Sending) -> Result<Sent> {
    let Ok(mut file) = tokio::fs::File::open(&up.path).await else {
        return Ok(Sent::Later(tr("the file isn't there")));
    };
    let path = format!("uploads/{}", urlencoding::encode(&up.job));
    let mut failures = 0;
    // Where the server is, asked for at the start and after any trouble.
    let mut at: Option<u64> = None;
    loop {
        if stamp(&file.metadata().await?) != (up.size, up.modified) {
            return Ok(Sent::Changed);
        }
        let asked = match at {
            None => client.request(Method::GET, &path),
            Some(at) => {
                let mut piece = vec![0; PIECE.min((up.size - at) as usize)];
                file.seek(SeekFrom::Start(at)).await?;
                if file.read_exact(&mut piece).await.is_err() {
                    return Ok(Sent::Later(tr("the file isn't there")));
                }
                client.request(Method::PUT, &path).query(&[("offset", at)]).timeout(Duration::from_secs(300)).body(piece)
            }
        };
        match asked.send().await {
            Ok(r) if r.status() == StatusCode::NOT_FOUND => return Ok(Sent::Gone),
            Ok(r) if r.status() == StatusCode::INSUFFICIENT_STORAGE => {
                return Ok(Sent::Later(tr("waiting for disk space on the server")));
            }
            // A conflict also says where the server is; without that, it already has it all.
            Ok(r) if r.status().is_success() || r.status() == StatusCode::CONFLICT => {
                let conflict = r.status() == StatusCode::CONFLICT;
                match r.json::<Received>().await {
                    Ok(r) => {
                        let now = r.received.min(up.size);
                        sending.show(now);
                        if now == up.size {
                            return Ok(Sent::All);
                        }
                        failures = if conflict { failures + 1 } else { 0 };
                        at = Some(now);
                    }
                    Err(_) if conflict => return Ok(Sent::All),
                    Err(_) => (failures, at) = (failures + 1, None),
                }
            }
            Ok(r) if matches!(r.status(), StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN) => {
                return Ok(Sent::Later(tr("the server didn't accept this account")));
            }
            Ok(r) if r.status().is_server_error() => (failures, at) = (failures + 1, None),
            // Refused for what it is: trying again wouldn't change that.
            Ok(r) => {
                accepted(r).await?;
            }
            Err(e) => {
                log::info!("sending a piece failed: {}", e.without_url());
                (failures, at) = (failures + 1, None);
            }
        }
        if failures > PATIENCE {
            return Ok(Sent::Later(tr("no answer from the server")));
        }
        if failures > 0 {
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
    }
}

/// The videos in `paths`, looking inside folders, in order.
pub fn videos_in(paths: &[PathBuf]) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for p in paths {
        if p.is_dir() {
            found.extend(std::fs::read_dir(p).into_iter().flatten().flatten().map(|f| f.path()));
        } else {
            found.push(p.clone());
        }
    }
    found.retain(|p| is_video(p) && p.is_file());
    found.sort();
    found.dedup();
    found
}

/// The file `text` names, when it is a path or a file:// address of a video on this computer.
pub fn local_video(text: &str) -> Option<PathBuf> {
    let text = text.trim().trim_matches(['"', '\'']);
    let path = match url::Url::parse(text) {
        Ok(u) if u.scheme() == "file" => u.to_file_path().ok()?,
        _ => PathBuf::from(text),
    };
    (path.is_absolute() && is_video(&path) && path.is_file()).then_some(path)
}

pub fn is_video(path: &Path) -> bool {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or_default().to_ascii_lowercase();
    crate::backend::imports::VIDEO_EXTENSIONS.contains(&ext.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_videos_on_this_computer_are_taken() {
        let dir = std::env::temp_dir().join(format!("autoflix-up-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let film = dir.join("Um filme.MKV");
        std::fs::write(&film, "x").unwrap();
        std::fs::write(dir.join("nota.txt"), "x").unwrap();
        assert_eq!(local_video(film.to_str().unwrap()), Some(film.clone()));
        assert_eq!(local_video(url::Url::from_file_path(&film).unwrap().as_str()), Some(film.clone()));
        assert_eq!(local_video(&format!("'{}'", film.display())), Some(film.clone()));
        assert_eq!(local_video(dir.join("nota.txt").to_str().unwrap()), None);
        assert_eq!(local_video(dir.join("falta.mkv").to_str().unwrap()), None);
        assert_eq!(local_video("https://example.com/a.mkv"), None);
        assert_eq!(local_video("a.mkv"), None);
        assert_eq!(videos_in(&[dir.clone(), film.clone()]), [film.clone()]);

        let up = Upload::new("s".into(), "j".into(), film.clone()).unwrap();
        let originals = Originals::new(Mutex::new(vec![up]));
        assert_eq!(original_here(&originals, "j"), Some(film.clone()));
        assert_eq!(original_here(&originals, "outro"), None);
        std::fs::write(&film, "outro filme").unwrap();
        assert_eq!(original_here(&originals, "j"), None);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
