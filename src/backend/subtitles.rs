//! Subtitle files on this computer, and the ones the server keeps beside its videos.

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Result, bail, ensure};
use reqwest::{Method, RequestBuilder, StatusCode};
use serde::Deserialize;

use crate::backend::audio_ranker::normalize_language_code;
use crate::backend::imports::{AudioTag, ImportClient, accepted, guess_from_name};
use crate::i18n::{Language, language, tr};

const EXTENSIONS: [&str; 4] = ["srt", "ass", "ssa", "vtt"];
/// The most the server takes; far more than any real one.
const MAX_SIZE: u64 = 8 << 20;

/// The languages offered, as the server writes them, with their three-letter codes.
pub const LANGUAGES: [(&str, &str); 8] = [
    ("pt-BR", "por"),
    ("en", "eng"),
    ("es", "spa"),
    ("fr", "fre"),
    ("it", "ita"),
    ("de", "ger"),
    ("ja", "jpn"),
    ("ko", "kor"),
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubtitleFile {
    pub path: PathBuf,
    pub language: String,
    /// Only the lines in another language than the film's.
    pub forced: bool,
    /// For the deaf, with sounds described.
    pub sdh: bool,
    pub episode: Option<(u16, u16)>,
}

impl SubtitleFile {
    /// Reads what the name says; without a language in it, this app's own is assumed.
    pub fn new(path: PathBuf) -> Self {
        let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        // From the end, where the tags are: "It.2017.pt-BR" isn't Italian.
        let mut found = None;
        let (mut forced, mut sdh) = (false, false);
        for word in name.rsplit(['.', '_', ' ', '[', ']', '(', ')']).filter(|w| !w.is_empty()).take(4) {
            let word = word.to_ascii_lowercase();
            match word.as_str() {
                "forced" | "foreign" => forced = true,
                "sdh" | "cc" | "hi" => sdh = true,
                "ptbr" | "pt-br" | "pob" | "br" => found = found.or(Some("pt-BR")),
                w => {
                    let code = normalize_language_code(w);
                    found = found.or(LANGUAGES.iter().find(|(_, c)| *c == code).map(|(l, _)| *l));
                }
            }
        }
        let own = match language() {
            Language::BrazilianPortuguese => "pt-BR",
            Language::French => "fr",
            _ => "en",
        };
        let episode = guess_from_name(&format!("{name}.mkv")).and_then(|g| g.episode).and_then(|n| Some((n.season?, n.episode)));
        Self { language: found.unwrap_or(own).to_string(), forced, sdh, episode, path }
    }

    pub fn name(&self) -> String {
        self.path.file_name().unwrap_or_default().to_string_lossy().into_owned()
    }

    fn format(&self) -> String {
        self.path.extension().unwrap_or_default().to_string_lossy().to_ascii_lowercase()
    }

    pub fn same_kind(&self, other: &Self) -> bool {
        (&self.language, self.forced, self.sdh) == (&other.language, other.forced, other.sdh)
    }

    /// Whether the name ties it to `video`.
    pub fn is_for(&self, video: &Path) -> bool {
        let stem = video.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let own = self.path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        own.strip_prefix(stem.as_str()).is_some_and(|rest| rest.is_empty() || rest.starts_with(['.', '_', ' ', '-']))
    }

    async fn read(&self) -> Result<Vec<u8>> {
        ensure!(tokio::fs::metadata(&self.path).await?.len() <= MAX_SIZE, tr("This file is too large for a subtitle"));
        Ok(tokio::fs::read(&self.path).await?)
    }

    fn sent_with(&self, req: RequestBuilder, bytes: Vec<u8>) -> RequestBuilder {
        req.query(&[("language", self.language.as_str()), ("format", &self.format())])
            .query(&[("forced", self.forced), ("sdh", self.sdh)])
            .timeout(Duration::from_secs(60))
            .body(bytes)
    }
}

fn is_subtitle(path: &Path) -> bool {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or_default().to_ascii_lowercase();
    EXTENSIONS.contains(&ext.as_str())
}

/// The subtitles in `paths`, looking inside folders, in order.
pub fn subtitles_in(paths: &[PathBuf]) -> Vec<SubtitleFile> {
    let mut found = Vec::new();
    for p in paths {
        if p.is_dir() {
            found.extend(std::fs::read_dir(p).into_iter().flatten().flatten().map(|f| f.path()));
        } else {
            found.push(p.clone());
        }
    }
    found.retain(|p| is_subtitle(p) && p.is_file());
    found.sort();
    found.dedup();
    found.into_iter().map(SubtitleFile::new).collect()
}

/// The subtitles kept next to `video` under its name.
pub fn beside(video: &Path) -> Vec<SubtitleFile> {
    let Some(dir) = video.parent() else { return Vec::new() };
    let mut all = subtitles_in(&[dir.to_path_buf()]);
    all.retain(|s| s.is_for(video));
    all
}

/// One title on the server, with the files that can take a subtitle.
#[derive(Debug, Clone, Deserialize)]
pub struct Shelf {
    pub label: String,
    pub season: Option<u16>,
    pub episode: Option<u16>,
    pub files: Vec<Edition>,
    /// The title and year that put another file beside these, which may not be the ones shown.
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub year: Option<u16>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Edition {
    pub path: String,
    /// What tells this file from the others of the title, as "Dublado".
    pub edition: Option<String>,
    #[serde(default)]
    pub audio: Option<AudioTag>,
    pub subtitles: Vec<Kept>,
}

/// A subtitle file already on the server.
#[derive(Debug, Clone, Deserialize)]
pub struct Kept {
    pub name: String,
    pub language: Option<String>,
    pub forced: bool,
    pub sdh: bool,
}

/// A subtitle one of the sites the server asks could give.
#[derive(Debug, Clone, Deserialize)]
pub struct Offer {
    pub id: String,
    pub source: String,
    pub release: String,
    pub downloads: Option<u64>,
    /// Made for this very file.
    pub exact: bool,
    pub sdh: bool,
}

impl Kept {
    pub fn is_like(&self, s: &SubtitleFile) -> bool {
        self.language.as_ref().is_some_and(|l| l.eq_ignore_ascii_case(&s.language)) && (self.forced, self.sdh) == (s.forced, s.sdh)
    }
}

impl Shelf {
    /// The file `edition` names, or the only one there is.
    pub fn file(&self, edition: &Option<String>) -> Option<&Edition> {
        match self.files.as_slice() {
            [only] => Some(only),
            all => all.iter().find(|f| f.edition == *edition),
        }
    }
}

impl ImportClient {
    /// Puts, changes or takes off the tag of files of `item`. What the item became on the server,
    /// when it is already known: a renamed file is a new item to Jellyfin.
    pub async fn set_audio(&self, item: &str, files: &[String], audio: Option<AudioTag>) -> Result<Option<String>> {
        #[derive(Deserialize)]
        struct Now {
            item: Option<String>,
        }
        let body = serde_json::json!({ "item": item, "files": files, "audio": audio });
        // The server itself waits a while for Jellyfin before it answers.
        let resp = self.request(Method::PUT, "library/audio").timeout(Duration::from_secs(150)).json(&body).send().await?;
        Ok(accepted(resp).await?.json::<Now>().await?.item)
    }

    pub async fn subtitles(&self, item: &str) -> Result<Vec<Shelf>> {
        let req = self.request(Method::GET, "library/subtitles").query(&[("item", item)]);
        let resp = req.timeout(Duration::from_secs(40)).send().await?;
        if resp.status() == StatusCode::NOT_FOUND {
            bail!(tr("This server can't take subtitles yet"));
        }
        Ok(accepted(resp).await?.json().await?)
    }

    pub async fn add_subtitle(&self, item: &str, file: &str, subtitle: &SubtitleFile) -> Result<()> {
        let bytes = subtitle.read().await?;
        let req = self.request(Method::PUT, "library/subtitles").query(&[("item", item), ("file", file)]);
        accepted(subtitle.sent_with(req, bytes).send().await?).await?;
        Ok(())
    }

    pub async fn remove_subtitle(&self, item: &str, file: &str, name: &str) -> Result<()> {
        let req = self.request(Method::DELETE, "library/subtitles").query(&[("item", item), ("file", file), ("name", name)]);
        accepted(req.send().await?).await?;
        Ok(())
    }

    /// What the subtitle sites have for `file`, the likeliest first.
    pub async fn find_subtitles(&self, item: &str, file: &str) -> Result<Vec<Offer>> {
        let req = self
            .request(Method::GET, "library/subtitles/found")
            .query(&[("item", item), ("file", file)]);
        let resp = req.timeout(Duration::from_secs(60)).send().await?;
        // The title was just listed, so it is the address that an older server doesn't know.
        if resp.status() == StatusCode::NOT_FOUND {
            bail!(tr("This server can't look for subtitles yet"));
        }
        Ok(accepted(resp).await?.json().await?)
    }

    pub async fn take_subtitle(&self, item: &str, file: &str, id: &str) -> Result<()> {
        let req = self
            .request(Method::POST, "library/subtitles/found")
            .query(&[("item", item), ("file", file)]);
        let resp = req
            .timeout(Duration::from_secs(150))
            .json(&serde_json::json!({ "id": id }))
            .send()
            .await?;
        accepted(resp).await?;
        Ok(())
    }

    /// Sends one along with an import still under way.
    pub async fn attach_subtitle(&self, job: &str, subtitle: &SubtitleFile) -> Result<()> {
        let bytes = subtitle.read().await?;
        let req = self.request(Method::PUT, &format!("imports/{}/subtitles", urlencoding::encode(job)));
        let resp = subtitle.sent_with(req, bytes).send().await?;
        // An older server knows no such address, and says nothing about it.
        if resp.status() == StatusCode::NOT_FOUND {
            bail!(tr("This server can't take subtitles yet"));
        }
        accepted(resp).await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_tell_language_kind_and_episode() {
        let read = |n: &str| {
            let s = SubtitleFile::new(PathBuf::from(format!("/x/{n}")));
            (s.language, s.forced, s.sdh, s.episode)
        };
        assert_eq!(read("Film.2007.pt-BR.srt"), ("pt-BR".into(), false, false, None));
        assert_eq!(read("Film.2007.eng.forced.srt"), ("en".into(), true, false, None));
        assert_eq!(read("Dark S01E02 [spanish] SDH.ass"), ("es".into(), false, true, Some((1, 2))));
        assert_eq!(read("It.2017.por.srt").0, "pt-BR");
        assert_eq!(read("Dark.S01E03.srt").3, Some((1, 3)));
    }

    #[test]
    fn a_subtitle_belongs_to_the_video_it_is_named_after() {
        let s = SubtitleFile::new("/x/Film.2007.pt.srt".into());
        assert!(s.is_for(Path::new("/y/Film.2007.mkv")));
        assert!(!s.is_for(Path::new("/y/Film.200.mkv")));
        assert!(!s.is_for(Path::new("/y/Other.mkv")));
    }

    #[test]
    fn the_only_file_takes_it_whatever_the_edition() {
        let shelf: Shelf = serde_json::from_str(
            r#"{"label":"A","season":null,"episode":null,"files":[{"path":"a","edition":null,
                "subtitles":[{"name":"pt-br.srt","language":"pt-br","forced":false,"sdh":false}]}]}"#,
        )
        .unwrap();
        let file = shelf.file(&Some("Dublado".into())).unwrap();
        assert!(file.subtitles[0].is_like(&SubtitleFile::new("/x/a.pob.srt".into())));
    }
}
