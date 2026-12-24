//! Client for the server's import service (autoflix-api): the server downloads a video from a
//! link straight into the library.

use std::time::Duration;

use anyhow::{Context, Result, bail};
use reqwest::{Method, RequestBuilder, Response, StatusCode};
use serde::{Deserialize, Serialize};

use crate::backend::jellyfin::JellyfinService;
use crate::backend::normalizer::normalize_server_url;
use crate::i18n::tr;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum ImportMedia {
    Movie { title: String, year: Option<u16> },
    Episode { title: String, year: Option<u16>, season: u16, episode: u16 },
}

impl ImportMedia {
    pub fn label(&self) -> String {
        match self {
            Self::Movie { title, year: Some(y) } => format!("{title} ({y})"),
            Self::Movie { title, year: None } => title.clone(),
            Self::Episode { title, season, episode, .. } => format!("{title} S{season:02}E{episode:02}"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImportStatus {
    Queued,
    WaitingSpace,
    Downloading,
    Processing,
    Done,
    Failed,
    Cancelled,
    /// A state from a newer server.
    #[serde(other)]
    Unknown,
}

impl ImportStatus {
    pub fn is_finished(self) -> bool {
        matches!(self, Self::Done | Self::Failed | Self::Cancelled)
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct ImportJob {
    pub id: String,
    pub media: ImportMedia,
    pub status: ImportStatus,
    pub downloaded: u64,
    pub total: Option<u64>,
    pub error: Option<String>,
}

impl ImportJob {
    /// How much has arrived, from 0 to 1, when the size is known.
    pub fn progress(&self) -> Option<f32> {
        let total = self.total.filter(|t| *t > 0)?;
        Some((self.downloaded as f64 / total as f64).clamp(0.0, 1.0) as f32)
    }
}

#[derive(Clone)]
pub struct ImportClient {
    http: reqwest::Client,
    base: String,
    token: String,
}

impl ImportClient {
    pub fn new(server_url: &str, token: &str) -> Self {
        Self {
            http: crate::http::build_api_client(Some(Duration::from_secs(20))),
            base: normalize_server_url(server_url),
            token: token.to_string(),
        }
    }

    pub fn is_for(&self, server_url: &str, token: &str) -> bool {
        self.base == normalize_server_url(server_url) && self.token == token
    }

    fn request(&self, method: Method, path: &str) -> RequestBuilder {
        self.http
            .request(method, format!("{}/autoflix/imports{path}", self.base))
            .headers(JellyfinService::auth_headers(&self.base, Some(&self.token)))
    }

    pub async fn list(&self) -> Result<Vec<ImportJob>> {
        let resp = self.request(Method::GET, "").send().await?;
        // Jellyfin itself answers 404 here: the app is connected past the proxy.
        if resp.status() == StatusCode::NOT_FOUND {
            bail!(tr("This server address has no import service"));
        }
        accepted(resp)
            .await?
            .json()
            .await
            .context(tr("The import service sent an unexpected answer"))
    }

    pub async fn add(&self, url: &str, media: &ImportMedia) -> Result<()> {
        let body = serde_json::json!({ "url": url, "media": media });
        accepted(self.request(Method::POST, "").json(&body).send().await?).await?;
        Ok(())
    }

    /// Cancels an import under way, or takes a finished one off the list.
    pub async fn remove(&self, id: &str) -> Result<()> {
        let path = format!("/{}", urlencoding::encode(id));
        accepted(self.request(Method::DELETE, &path).send().await?).await?;
        Ok(())
    }
}

/// `resp` when it succeeded, else the reason the service gave.
async fn accepted(resp: Response) -> Result<Response> {
    #[derive(Deserialize)]
    struct Refusal {
        error: String,
    }
    let status = resp.status();
    if status.is_success() {
        return Ok(resp);
    }
    match resp.json::<Refusal>().await {
        Ok(r) => bail!(r.error),
        Err(_) => bail!("HTTP {}", status.as_u16()),
    }
}

const VIDEO_EXTENSIONS: [&str; 8] = ["mkv", "mp4", "m4v", "webm", "avi", "mov", "ts", "m2ts"];

/// What a file name says about the video in it.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct NameGuess {
    pub title: String,
    pub year: Option<u16>,
    pub episode: Option<(u16, u16)>,
}

/// Reads "Some.Movie.2008.1080p.mkv" or "Show.S01E02.mkv" at the end of `link`.
pub fn guess_from_link(link: &str) -> Option<NameGuess> {
    let url = url::Url::parse(link.trim()).ok()?;
    let last = url.path_segments()?.next_back()?;
    let name = urlencoding::decode(last).ok()?;
    let (stem, ext) = name.rsplit_once('.')?;
    // A link still being typed or erased says nothing yet.
    if !VIDEO_EXTENSIONS.contains(&ext.to_ascii_lowercase().as_str()) {
        return None;
    }
    let mut guess = NameGuess::default();
    let mut words: Vec<&str> = Vec::new();
    for word in stem.split(|c: char| c.is_whitespace() || "._()[]".contains(c)) {
        if word.is_empty() {
            continue;
        }
        if let Some(ep) = season_episode(word) {
            guess.episode = Some(ep);
            break;
        }
        // The title can start with a number that looks like a year ("2012", "1917").
        if !words.is_empty() {
            if let Some(y) = word.parse::<u16>().ok().filter(|y| (1900..2100).contains(y)) {
                guess.year = Some(y);
                continue;
            }
            if guess.year.is_some() || is_release_tag(word) {
                break;
            }
        }
        words.push(word);
    }
    guess.title = words.join(" ").trim_matches(['-', ' ']).to_string();
    (!guess.title.is_empty()).then_some(guess)
}

fn season_episode(word: &str) -> Option<(u16, u16)> {
    let lower = word.to_ascii_lowercase();
    let (s, e) = lower.strip_prefix('s')?.split_once('e')?;
    Some((s.parse().ok()?, e.parse().ok()?))
}

fn is_release_tag(word: &str) -> bool {
    let w = word.to_ascii_lowercase();
    matches!(
        w.as_str(),
        "480p" | "720p" | "720" | "1080p" | "1080" | "2160p" | "2160" | "4k" | "bluray" | "webrip" | "web-dl" | "hdtv" | "x264" | "x265" | "h264" | "h265" | "hevc"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn guess(name: &str) -> NameGuess {
        guess_from_link(&format!("https://example.com/files/{name}?token=1")).unwrap()
    }

    #[test]
    fn file_names_fill_in_the_form() {
        let g = guess("Some.Movie.2008.1080p.BluRay.mkv");
        assert_eq!((g.title.as_str(), g.year, g.episode), ("Some Movie", Some(2008), None));
        let g = guess("Dark%20Show%20(2017)%20S01E02%20Name.mp4");
        assert_eq!((g.title.as_str(), g.year, g.episode), ("Dark Show", Some(2017), Some((1, 2))));
        let g = guess("2012.2009.mkv");
        assert_eq!((g.title.as_str(), g.year), ("2012", Some(2009)));
        assert_eq!(guess("Clip_720p.mp4").title, "Clip");
        assert_eq!(guess("Clip_1080_10s.mp4").title, "Clip");
        assert_eq!(guess_from_link("https://example.com/download"), None);
        assert_eq!(guess_from_link("https://example.com/Dark.S01E02"), None);
        assert_eq!(guess_from_link("not a link"), None);
    }

    #[test]
    fn jobs_read_the_service_format() {
        let jobs: Vec<ImportJob> = serde_json::from_str(
            r#"[{"id":"a","url":"http://x/a.mkv","media":{"type":"episode","title":"Dark","year":null,"season":1,"episode":2},
                "status":"waiting_space","downloaded":50,"total":200,"error":null,"path":null,"created_at":1},
               {"id":"b","media":{"type":"movie","title":"M","year":2008},"status":"new_state","downloaded":5,"total":null,"error":"x"}]"#,
        )
        .unwrap();
        assert_eq!(jobs[0].media.label(), "Dark S01E02");
        assert_eq!((jobs[0].status, jobs[0].progress()), (ImportStatus::WaitingSpace, Some(0.25)));
        assert_eq!((jobs[1].status, jobs[1].progress()), (ImportStatus::Unknown, None));
        assert_eq!(jobs[1].media.label(), "M (2008)");
    }

    /// Runs against a live server: `AUTOFLIX_URL`, `AUTOFLIX_TOKEN` and `AUTOFLIX_LINK`.
    #[test]
    #[ignore]
    fn imports_from_a_live_server() {
        let var = |k: &str| std::env::var(k).unwrap();
        let client = ImportClient::new(&var("AUTOFLIX_URL"), &var("AUTOFLIX_TOKEN"));
        tokio::runtime::Runtime::new().unwrap().block_on(async {
            let refused = client.add("magnet:?xt=urn:btih:a", &ImportMedia::Movie { title: "x".into(), year: None }).await;
            assert!(refused.unwrap_err().to_string().contains("torrent"));
            let title = format!("Import test {}", std::process::id());
            client.add(&var("AUTOFLIX_LINK"), &ImportMedia::Movie { title: title.clone(), year: None }).await.unwrap();
            for _ in 0..60 {
                let jobs = client.list().await.unwrap();
                let job = jobs.iter().find(|j| j.media.label() == title).unwrap();
                if job.status.is_finished() {
                    assert_eq!(job.status, ImportStatus::Done, "{:?}", job.error);
                    client.remove(&job.id).await.unwrap();
                    assert!(client.list().await.unwrap().iter().all(|j| j.id != job.id));
                    return;
                }
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
            panic!("the import didn't finish");
        });
    }
}
