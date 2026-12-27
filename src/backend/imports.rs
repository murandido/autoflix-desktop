//! Client for the server's import service (autoflix-api): the server downloads a video from a
//! link straight into the library.

use std::time::Duration;

use anyhow::{Context, Result, bail};
use reqwest::{Method, RequestBuilder, Response, StatusCode};
use serde::{Deserialize, Serialize};

use crate::backend::jellyfin::JellyfinService;
use crate::backend::normalizer::normalize_server_url;
use crate::backend::titles::{FileNumber, TitleIds};
use crate::i18n::{tr, trf};

/// What sets a file apart from others of the same title.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AudioTag {
    Dubbed,
    Subtitled,
    Dual,
}

impl AudioTag {
    pub const ALL: [Self; 3] = [Self::Dubbed, Self::Subtitled, Self::Dual];

    pub fn label(self) -> &'static str {
        match self {
            Self::Dubbed => tr("Dubbed"),
            Self::Subtitled => tr("Subtitled"),
            Self::Dual => tr("Dual audio"),
        }
    }

    /// Reads the end of a file or version name as the server writes it: "Dublado 720p" is the
    /// tag and "720p".
    pub fn read(name: &str) -> Option<(Self, &str)> {
        [("Dublado", Self::Dubbed), ("Legendado", Self::Subtitled), ("Dual áudio", Self::Dual)].into_iter().find_map(|(word, tag)| {
            let rest = name.strip_prefix(word)?;
            (rest.is_empty() || rest.starts_with(' ')).then(|| (tag, rest.trim_start()))
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum ImportMedia {
    Movie {
        title: String,
        year: Option<u16>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        audio: Option<AudioTag>,
    },
    Episode {
        title: String,
        year: Option<u16>,
        season: u16,
        episode: u16,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        audio: Option<AudioTag>,
    },
}

impl ImportMedia {
    pub fn label(&self) -> String {
        let (Self::Movie { audio, .. } | Self::Episode { audio, .. }) = self;
        let name = match self {
            Self::Movie { title, year: Some(y), .. } => format!("{title} ({y})"),
            Self::Movie { title, year: None, .. } => title.clone(),
            Self::Episode { title, season, episode, .. } => format!("{title} S{season:02}E{episode:02}"),
        };
        match audio {
            Some(a) => format!("{name} - {}", a.label()),
            None => name,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImportStatus {
    Queued,
    WaitingSpace,
    Downloading,
    /// Coming from a computer with the app open.
    Uploading,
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

/// A file in the library that has yet to get to the server's Google Drive.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub struct DriveUpload {
    /// From 0 to 1; nothing while it waits its turn.
    pub progress: Option<f32>,
    /// It has been trying for too long.
    pub stuck: bool,
}

impl DriveUpload {
    pub fn label(&self) -> String {
        match (self.stuck, self.progress) {
            (true, _) => tr("can't reach the Drive").to_string(),
            (_, Some(p)) => trf("sending to the Drive, {}%", &[&(p * 100.0).floor()]),
            _ => tr("in line for the Drive").to_string(),
        }
    }
}

/// How the torrent an import comes from is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct Swarm {
    pub seeds: u32,
    /// Bytes a second.
    pub speed: u64,
}

/// A smaller version the server can make once the original has arrived.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum VersionKind {
    #[serde(rename = "720p")]
    P720,
    #[serde(rename = "1080p")]
    P1080,
}

impl VersionKind {
    pub const ALL: [Self; 2] = [Self::P720, Self::P1080];

    pub fn label(self) -> &'static str {
        match self {
            Self::P720 => "720p",
            Self::P1080 => tr("1080p light"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VersionStatus {
    Pending,
    WaitingSpace,
    Converting,
    Done,
    Skipped,
    Failed,
    Cancelled,
    #[serde(other)]
    Unknown,
}

impl VersionStatus {
    pub fn is_finished(self) -> bool {
        matches!(self, Self::Done | Self::Skipped | Self::Failed | Self::Cancelled)
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct ImportVersion {
    pub kind: VersionKind,
    pub status: VersionStatus,
    pub progress: f32,
    pub estimate: Option<u64>,
    pub size: Option<u64>,
    pub note: Option<String>,
    /// A computer with the app open is making it.
    #[serde(default)]
    pub on_pc: bool,
    /// No computer may take it, only the server.
    #[serde(default)]
    pub server_only: bool,
    #[serde(default)]
    pub drive: Option<DriveUpload>,
}

/// What a link's smaller versions would take, before importing it.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct Estimate {
    /// Whether this server makes smaller versions at all.
    pub available: bool,
    /// How many files it covers, for something already in the library.
    #[serde(default)]
    pub titles: usize,
    /// Whether a computer with the app open may make them instead.
    #[serde(default)]
    pub pc: bool,
    /// The film's length in seconds, when it could be read.
    #[serde(default)]
    pub duration: Option<f64>,
    pub versions: Vec<VersionEstimate>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct VersionEstimate {
    pub kind: VersionKind,
    /// At most this many bytes.
    pub size: Option<u64>,
    /// Why the server wouldn't make this one.
    pub skipped: Option<String>,
    /// How many files it would be made of, and how long they are together, in seconds.
    #[serde(default)]
    pub count: usize,
    #[serde(default)]
    pub duration: f64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ImportJob {
    /// How the server's own search for a subtitle went, when it made one.
    #[serde(default)]
    pub lookup: Option<Lookup>,
    pub id: String,
    pub media: ImportMedia,
    pub status: ImportStatus,
    pub downloaded: u64,
    pub total: Option<u64>,
    pub error: Option<String>,
    #[serde(default)]
    pub versions: Vec<ImportVersion>,
    /// The smaller versions wait for a computer with the app open.
    #[serde(default)]
    pub prefer_pc: bool,
    /// Where it came from; nothing for what was in the library all along.
    #[serde(default)]
    url: Option<serde::de::IgnoredAny>,
    /// Set for a file sent from a computer.
    #[serde(default)]
    upload: Option<String>,
    /// Set for a video that comes from a torrent.
    #[serde(default)]
    pub torrent: Option<Swarm>,
    #[serde(default)]
    pub drive: Option<DriveUpload>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Lookup {
    Waiting,
    Limited,
    Added,
    Missing,
    /// The video already has them, or a newer server says something else.
    #[serde(other)]
    Unneeded,
}

impl Lookup {
    pub fn label(self) -> Option<&'static str> {
        Some(match self {
            Self::Waiting => tr("looking for a subtitle"),
            Self::Limited => tr("subtitle later"),
            Self::Added => tr("subtitle added"),
            Self::Missing => tr("no subtitle"),
            Self::Unneeded => return None,
        })
    }
}

impl ImportJob {
    /// The original is in and so is every version asked for.
    pub fn is_settled(&self) -> bool {
        self.status.is_finished() && self.versions.iter().all(|v| v.status.is_finished())
    }

    /// Whether the only copy of any of it is still the server's own.
    pub fn is_going_to_drive(&self) -> bool {
        self.drive.is_some() || self.versions.iter().any(|v| v.drive.is_some())
    }

    /// Whether only smaller versions were asked for, of a title that was already there.
    pub fn was_in_library(&self) -> bool {
        self.url.is_none() && self.upload.is_none() && self.torrent.is_none()
    }

    /// Whether `v` waits for a computer to make it.
    pub fn waits_for_pc(&self, v: &ImportVersion) -> bool {
        self.prefer_pc
            && !v.server_only
            && self.status == ImportStatus::Done
            && matches!(v.status, VersionStatus::Pending | VersionStatus::WaitingSpace)
    }

    /// How much has arrived, from 0 to 1, when the size is known.
    pub fn progress(&self) -> Option<f32> {
        let total = self.total.filter(|t| *t > 0)?;
        Some((self.downloaded as f64 / total as f64).clamp(0.0, 1.0) as f32)
    }
}

/// When the server last kept a copy of its own data.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub struct LastBackup {
    pub days: u64,
    /// Too long ago for one made every day.
    pub late: bool,
}

#[derive(Deserialize)]
struct Started {
    id: String,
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

    pub(super) fn url(&self, path: &str) -> String {
        format!("{}/autoflix/{path}", self.base)
    }

    pub(super) fn request(&self, method: Method, path: &str) -> RequestBuilder {
        self.http
            .request(method, self.url(path))
            .headers(JellyfinService::auth_headers(&self.base, Some(&self.token)))
    }

    pub async fn list(&self) -> Result<Vec<ImportJob>> {
        let resp = self.request(Method::GET, "imports").send().await?;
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

    /// `None` from a server that makes no backups, or is too old to say.
    pub async fn last_backup(&self) -> Result<Option<LastBackup>> {
        let resp = self.request(Method::GET, "backup").send().await?;
        if resp.status() == StatusCode::NOT_FOUND {
            return Ok(None);
        }
        Ok(accepted(resp).await?.json().await?)
    }

    /// Titles that have been trying to get to the server's Drive for too long.
    pub async fn stuck_uploads(&self) -> Result<Vec<String>> {
        #[derive(Deserialize)]
        struct Drive {
            stuck: Vec<String>,
        }
        let resp = self.request(Method::GET, "drive").send().await?;
        if resp.status() == StatusCode::NOT_FOUND {
            return Ok(Vec::new());
        }
        Ok(accepted(resp).await?.json::<Drive>().await?.stuck)
    }

    /// Starts a download; the import it becomes.
    pub async fn add(&self, url: &str, media: &ImportMedia, ids: Option<&TitleIds>, versions: &[VersionKind], prefer_pc: bool) -> Result<String> {
        let body = serde_json::json!({ "url": url, "media": media, "ids": ids, "versions": versions, "prefer_pc": prefer_pc });
        Ok(accepted(self.request(Method::POST, "imports").json(&body).send().await?).await?.json::<Started>().await?.id)
    }

    /// Announces a file this computer will send; the import it becomes.
    pub async fn start_upload(&self, name: &str, size: u64, media: &ImportMedia, ids: Option<&TitleIds>, versions: &[VersionKind], prefer_pc: bool) -> Result<String> {
        let body = serde_json::json!({ "name": name, "size": size, "media": media, "ids": ids, "versions": versions, "prefer_pc": prefer_pc });
        let resp = self.request(Method::POST, "uploads").json(&body).send().await?;
        if resp.status() == StatusCode::NOT_FOUND {
            bail!(tr("This server can't take files from the computer yet"));
        }
        Ok(accepted(resp).await?.json::<Started>().await?.id)
    }

    /// Measures the video behind `url`; `None` from a server too old to know how.
    pub async fn estimate(&self, url: &str) -> Result<Option<Estimate>> {
        let body = serde_json::json!({ "url": url });
        let resp = self.request(Method::POST, "estimate").timeout(Duration::from_secs(40)).json(&body).send().await?;
        if resp.status() == StatusCode::NOT_FOUND {
            return Ok(None);
        }
        Ok(Some(accepted(resp).await?.json().await?))
    }

    /// What smaller versions of a film, episode, season or series already there would take.
    pub async fn estimate_copies(&self, item: &str) -> Result<Estimate> {
        let body = serde_json::json!({ "item": item });
        let req = self.request(Method::POST, "library/estimate").timeout(Duration::from_secs(40)).json(&body);
        Ok(known(req.send().await?).await?.json().await?)
    }

    /// Puts the smaller versions still missing in the line; how many titles that was.
    pub async fn add_copies(&self, item: &str, versions: &[VersionKind], prefer_pc: bool) -> Result<usize> {
        #[derive(Deserialize)]
        struct Added {
            added: usize,
        }
        let body = serde_json::json!({ "item": item, "versions": versions, "prefer_pc": prefer_pc });
        let req = self.request(Method::POST, "library/copies").timeout(Duration::from_secs(40)).json(&body);
        Ok(known(req.send().await?).await?.json::<Added>().await?.added)
    }

    /// Cancels an import under way, or takes a finished one off the list.
    pub async fn remove(&self, id: &str) -> Result<()> {
        let path = format!("imports/{}", urlencoding::encode(id));
        accepted(self.request(Method::DELETE, &path).send().await?).await?;
        Ok(())
    }
}

/// [`accepted`], for something an older server doesn't know.
async fn known(resp: Response) -> Result<Response> {
    if resp.status() == StatusCode::NOT_FOUND {
        bail!(tr("This server can't make copies of what is already in the library"));
    }
    accepted(resp).await
}

/// `resp` when it succeeded, else the reason the service gave.
pub(super) async fn accepted(resp: Response) -> Result<Response> {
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

pub(super) const VIDEO_EXTENSIONS: [&str; 8] = ["mkv", "mp4", "m4v", "webm", "avi", "mov", "ts", "m2ts"];

/// What a file name says about the video in it.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct NameGuess {
    pub title: String,
    pub year: Option<u16>,
    pub episode: Option<FileNumber>,
    /// An OVA or a special, whether or not it is numbered.
    pub special: bool,
}

/// Reads "Some.Movie.2008.1080p.mkv" or "Show.S01E02.mkv" at the end of `link`.
pub fn guess_from_link(link: &str) -> Option<NameGuess> {
    let url = url::Url::parse(link.trim()).ok()?;
    let last = url.path_segments()?.next_back()?;
    guess_from_name(&urlencoding::decode(last).ok()?)
}

/// The same, of a file's own name.
pub fn guess_from_name(name: &str) -> Option<NameGuess> {
    let (stem, ext) = name.rsplit_once('.')?;
    // A link still being typed or erased says nothing yet.
    if !VIDEO_EXTENSIONS.contains(&ext.to_ascii_lowercase().as_str()) {
        return None;
    }
    // "[Group] Title - 29 [1080p]", as anime comes.
    let untagged = stem.strip_prefix('[').and_then(|s| s.split_once(']')).map(|(_, rest)| rest).filter(|r| !r.trim().is_empty());
    let (stem, grouped) = (untagged.unwrap_or(stem), untagged.is_some());
    let mut guess = NameGuess::default();
    let mut words: Vec<&str> = Vec::new();
    let mut mark = None;
    for word in stem.split(|c: char| c.is_whitespace() || "._()[]".contains(c)) {
        if word.is_empty() {
            continue;
        }
        if let Some((season, episode)) = season_episode(word) {
            guess.episode = Some(FileNumber { season: Some(season), episode, special: false });
            break;
        }
        if !words.is_empty() && let Some((name, number)) = special_mark(word, grouped) {
            words.push(name);
            mark = Some(words.len());
            if let Some(episode) = number {
                guess.episode = Some(FileNumber { season: None, episode, special: true });
                break;
            }
            continue;
        }
        if mark == Some(words.len()) && let Some(episode) = bare_episode(word, true) {
            guess.episode = Some(FileNumber { season: None, episode, special: true });
            break;
        }
        if words.len() > 1 && words.last() == Some(&"-") && let Some(episode) = bare_episode(word, grouped) {
            words.pop();
            guess.episode = Some(FileNumber { season: take_season(&mut words), episode, special: false });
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
    // "Assassination Special Class" isn't one; "Title Special - 02" is.
    guess.special = mark.is_some_and(|m| words[m..].iter().all(|w| *w == "-"));
    if let Some(n) = guess.episode.as_mut().filter(|n| n.season.is_none()) {
        n.special = guess.special;
    }
    guess.title = words.join(" ").trim_matches(['-', ' ']).to_string();
    (!guess.title.is_empty()).then_some(guess)
}

/// "29" or "05v2" after a dash. A lone digit is as likely the number of a film.
fn bare_episode(word: &str, grouped: bool) -> Option<u16> {
    let number = word.split_once(['v', 'V']).map_or(word, |(n, _)| n);
    let n = number.parse::<u16>().ok().filter(|n| *n < 1900)?;
    (grouped || number.len() > 1).then_some(n)
}

/// "OVA", "OVA2" or, in the names groups give, "SP1" and "Special": the word, and its number.
fn special_mark(word: &str, grouped: bool) -> Option<(&str, Option<u16>)> {
    let name = word.trim_end_matches(|c: char| c.is_ascii_digit());
    let always = ["ova", "ovas", "oad", "oads"];
    let sometimes = ["sp", "special", "specials", "especial", "especiais"];
    let lower = name.to_ascii_lowercase();
    let is = always.contains(&lower.as_str()) || grouped && sometimes.contains(&lower.as_str());
    is.then(|| (name, word[name.len()..].parse().ok()))
}

/// The season at the end of a title: "S2", "Season 2" or "2nd Season".
fn take_season(words: &mut Vec<&str>) -> Option<u16> {
    let lower = |w: &&str| w.to_ascii_lowercase();
    let last = words.last().map(lower)?;
    let before = words.len().checked_sub(2).and_then(|i| words.get(i)).map(lower).unwrap_or_default();
    let (season, taken) = if let Some(n) = last.strip_prefix('s').and_then(|n| n.parse().ok()) {
        (n, 1)
    } else if before == "season" {
        (last.parse().ok()?, 2)
    } else if last == "season" {
        (["st", "nd", "rd", "th"].iter().find_map(|end| before.strip_suffix(end))?.parse().ok()?, 2)
    } else {
        return None;
    };
    if words.len() <= taken {
        return None;
    }
    words.truncate(words.len() - taken);
    Some(season)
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
            | "dublado" | "dublada" | "legendado" | "legendada"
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
        assert_eq!((g.title.as_str(), g.year, g.episode), ("Dark Show", Some(2017), Some(FileNumber { season: Some(1), episode: 2, special: false })));
        let g = guess("2012.2009.mkv");
        assert_eq!((g.title.as_str(), g.year), ("2012", Some(2009)));
        assert_eq!(guess("Clip_720p.mp4").title, "Clip");
        for (name, title, season, episode) in [
            ("[SubsPlease] Sousou no Frieren - 29 (1080p) [F02B9CEE].mkv", "Sousou no Frieren", None, 29),
            ("[Erai-raws] Sousou no Frieren 2nd Season - 05v2 [1080p].mkv", "Sousou no Frieren", Some(2), 5),
            ("[Grupo] Jujutsu Kaisen S2 - 7 [720p].mkv", "Jujutsu Kaisen", Some(2), 7),
            ("[Grupo] Mob Psycho 100 - 03.mkv", "Mob Psycho 100", None, 3),
            ("One Piece - 1071.mkv", "One Piece", None, 1071),
            ("[Grupo] Dark Show S01E02.mkv", "Dark Show", Some(1), 2),
        ] {
            let g = guess_from_name(name).unwrap();
            assert_eq!((g.title.as_str(), g.episode), (title, Some(FileNumber { season, episode, special: false })), "{name}");
        }
        for (name, title, episode) in [
            ("[Grupo] Shingeki no Kyojin OVA - 02 [1080p].mkv", "Shingeki no Kyojin OVA", Some(2)),
            ("Shingeki no Kyojin OVA 3 [720p].mkv", "Shingeki no Kyojin OVA", Some(3)),
            ("Shingeki.no.Kyojin.OVA2.1080p.mkv", "Shingeki no Kyojin OVA", Some(2)),
            ("[Grupo] Overlord SP1.mkv", "Overlord SP", Some(1)),
            ("[Grupo] Overlord Special (2016) [1080p].mkv", "Overlord Special", None),
        ] {
            let g = guess_from_name(name).unwrap();
            let number = episode.map(|episode| FileNumber { season: None, episode, special: true });
            assert_eq!((g.title.as_str(), g.episode, g.special), (title, number, true), "{name}");
        }
        for name in ["[Grupo] Assassination Special Class - 03.mkv", "[Grupo] Special A - 05.mkv", "Dark Show S01E02 OVA.mkv"] {
            let g = guess_from_name(name).unwrap();
            assert!(!g.special && !g.episode.unwrap().special, "{name}");
        }
        assert!(!guess_from_name("Some Special Movie 2008.mkv").unwrap().special);
        assert_eq!(guess_from_name("Blade Runner - 2049.mkv").unwrap().episode, None);
        assert_eq!(guess_from_name("Rocky - 2.mkv").unwrap().episode, None);
        assert_eq!(guess_from_name("[Grupo] Akira (1988).mkv").unwrap().title, "Akira");
        assert_eq!(guess("Filme.Dublado.mkv").title, "Filme");
        assert_eq!(guess("Clip_1080_10s.mp4").title, "Clip");
        assert_eq!(guess_from_link("https://example.com/download"), None);
        assert_eq!(guess_from_link("https://example.com/Dark.S01E02"), None);
        assert_eq!(guess_from_link("not a link"), None);
    }

    #[test]
    fn versions_read_the_service_format() {
        let job: ImportJob = serde_json::from_str(
            r#"{"id":"a","media":{"type":"movie","title":"M","year":2008},"status":"done","downloaded":5,"total":5,"error":null,
                "versions":[{"kind":"720p","status":"converting","progress":0.5,"estimate":900,"size":null,"note":null,"crashes":0},
                            {"kind":"1080p","status":"skipped","progress":0.0,"estimate":null,"size":null,"note":"leve"}]}"#,
        )
        .unwrap();
        assert!(job.status.is_finished() && !job.is_settled());
        assert_eq!((job.versions[0].kind, job.versions[1].status), (VersionKind::P720, VersionStatus::Skipped));
        assert_eq!(serde_json::to_string(&VersionKind::ALL).unwrap(), r#"["720p","1080p"]"#);
        let e: Estimate = serde_json::from_str(
            r#"{"available":true,"original":3,"versions":[{"kind":"720p","size":9},{"kind":"1080p","skipped":"leve"}]}"#,
        )
        .unwrap();
        assert_eq!((e.versions[0].size, e.versions[1].skipped.as_deref()), (Some(9), Some("leve")));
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

    #[test]
    fn a_file_still_going_to_the_drive_is_not_over() {
        let job = |drive: &str, copy: &str| -> ImportJob {
            serde_json::from_str(&format!(
                r#"{{"id":"a","media":{{"type":"movie","title":"M","year":2008}},"status":"done","downloaded":5,"total":5,"error":null{drive},
                    "versions":[{{"kind":"720p","status":"done","progress":1.0,"estimate":null,"size":1,"note":null{copy}}}]}}"#,
            ))
            .unwrap()
        };
        assert!(!job("", "").is_going_to_drive());
        let copy = job("", r#","drive":{"progress":null,"stuck":false}"#);
        assert!(copy.is_going_to_drive() && copy.is_settled());
        let original = job(r#","drive":{"progress":0.456,"stuck":false}"#, "").drive.unwrap();
        assert!(original.label().contains("45%"));
        assert!(!DriveUpload { stuck: true, ..original }.label().contains('%'));
    }

    /// Runs against a live server: `AUTOFLIX_URL`, `AUTOFLIX_TOKEN` and `AUTOFLIX_LINK`.
    #[test]
    #[ignore]
    fn imports_from_a_live_server() {
        let var = |k: &str| std::env::var(k).unwrap();
        let client = ImportClient::new(&var("AUTOFLIX_URL"), &var("AUTOFLIX_TOKEN"));
        tokio::runtime::Runtime::new().unwrap().block_on(async {
            let refused = client.add("magnet:?xt=urn:btih:a", &ImportMedia::Movie { title: "x".into(), year: None, audio: None }, None, &[], false).await;
            assert!(refused.unwrap_err().to_string().contains("torrent"));
            let title = format!("Import test {}", std::process::id());
            client.add(&var("AUTOFLIX_LINK"), &ImportMedia::Movie { title: title.clone(), year: None, audio: None }, None, &[], false).await.unwrap();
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
