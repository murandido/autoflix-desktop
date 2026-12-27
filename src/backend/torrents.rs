//! Torrents, which the server finds and downloads: the app only says which one, and which of its videos.

use std::time::Duration;

use anyhow::{Result, bail};
use reqwest::{Method, StatusCode};
use serde::Deserialize;

use crate::backend::imports::{AudioTag, ImportClient, ImportMedia, VersionKind, accepted};
use crate::backend::local_audio::suggest;
use crate::backend::titles::{TitleDetails, TitleIds};
use crate::i18n::tr;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
pub struct Support {
    /// The server can download torrents.
    pub enabled: bool,
    /// It can look for them, too.
    pub search: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct Release {
    pub id: String,
    pub title: String,
    pub size: u64,
    pub site: String,
    pub seeds: u32,
}

impl Release {
    /// Dubbed, subtitled or dual audio, when its name says.
    pub fn audio(&self) -> Option<AudioTag> {
        // How the server's reader of Brazilian sites marks what it found.
        let lower = self.title.to_ascii_lowercase();
        if lower.contains("[brazilian]") {
            return Some(if lower.contains("[eng]") || lower.contains("[jap]") { AudioTag::Dual } else { AudioTag::Dubbed });
        }
        suggest(&format!("{}.mkv", self.title), None, false, "").map(|(tag, _)| tag)
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Findings {
    pub found: Vec<Release>,
    /// The sites that didn't answer.
    pub silent: Vec<String>,
    /// How many sites there are to look in.
    pub sites: usize,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct RemoteVideo {
    pub file: usize,
    /// Its path inside the torrent.
    pub name: String,
    pub size: u64,
}

impl RemoteVideo {
    pub fn file_name(&self) -> &str {
        self.name.rsplit('/').next().unwrap_or_default()
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct Opened {
    pub name: String,
    /// What is inside is known.
    pub ready: bool,
    pub videos: Vec<RemoteVideo>,
}

/// What a torrent can be opened from.
#[derive(Debug, Clone, PartialEq)]
pub enum From {
    Release(String),
    /// A magnet, or where a `.torrent` is.
    Link(String),
    File(std::path::PathBuf),
}

/// Whether a link is of a torrent, and not of the video itself.
pub fn is_torrent_link(text: &str) -> bool {
    let text = text.trim();
    if text.get(..8).is_some_and(|m| m.eq_ignore_ascii_case("magnet:?")) {
        return true;
    }
    url::Url::parse(text).is_ok_and(|u| matches!(u.scheme(), "http" | "https") && u.path().to_ascii_lowercase().ends_with(".torrent"))
}

pub fn is_torrent_file(path: &std::path::Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("torrent")) && path.is_file()
}

impl ImportClient {
    pub async fn torrent_support(&self) -> Result<Support> {
        let resp = self.request(Method::GET, "torrents").send().await?;
        if resp.status() == StatusCode::NOT_FOUND {
            return Ok(Support::default());
        }
        Ok(accepted(resp).await?.json().await?)
    }

    pub async fn find_releases(&self, queries: &[String], series: bool) -> Result<Findings> {
        let body = serde_json::json!({ "queries": queries, "series": series });
        // The server waits for the slowest site before it answers.
        let req = self.request(Method::POST, "releases").timeout(Duration::from_secs(60)).json(&body);
        Ok(accepted(req.send().await?).await?.json().await?)
    }

    /// Opens a torrent on the server, which downloads nothing yet; the id it goes by.
    pub async fn open_torrent(&self, from: &From) -> Result<String> {
        #[derive(Deserialize)]
        struct Id {
            id: String,
        }
        let req = match from {
            From::Release(id) => self.request(Method::POST, "torrents").json(&serde_json::json!({ "release": id })),
            From::Link(url) => self.request(Method::POST, "torrents").json(&serde_json::json!({ "url": url })),
            From::File(path) => self.request(Method::POST, "torrents/file").body(tokio::fs::read(path).await?),
        };
        let resp = req.timeout(Duration::from_secs(60)).send().await?;
        if resp.status() == StatusCode::METHOD_NOT_ALLOWED {
            bail!(tr("This server doesn't download torrents"));
        }
        Ok(accepted(resp).await?.json::<Id>().await?.id)
    }

    pub async fn opened_torrent(&self, id: &str) -> Result<Opened> {
        let resp = self.request(Method::GET, &format!("torrents/{}", urlencoding::encode(id))).send().await?;
        Ok(accepted(resp).await?.json().await?)
    }

    /// Lets go of a torrent that was only looked at.
    pub async fn close_torrent(&self, id: &str) -> Result<()> {
        accepted(self.request(Method::DELETE, &format!("torrents/{}", urlencoding::encode(id))).send().await?).await?;
        Ok(())
    }

    /// Imports one of the videos of an open torrent; the import it becomes.
    pub async fn add_from_torrent(&self, id: &str, file: usize, media: &ImportMedia, ids: Option<&TitleIds>, versions: &[VersionKind], prefer_pc: bool) -> Result<String> {
        #[derive(Deserialize)]
        struct Started {
            id: String,
        }
        let body = serde_json::json!({ "torrent": { "id": id, "file": file }, "media": media, "ids": ids, "versions": versions, "prefer_pc": prefer_pc });
        Ok(accepted(self.request(Method::POST, "imports").json(&body).send().await?).await?.json::<Started>().await?.id)
    }
}

/// How the sites spell a title: no punctuation, and nothing in an alphabet they don't use.
fn spelled(title: &str) -> Option<String> {
    let plain: String = title.chars().filter(|c| !matches!(c, '\'' | '’')).map(|c| if c.is_alphanumeric() { c } else { ' ' }).collect();
    let words = plain.split_whitespace().collect::<Vec<_>>().join(" ");
    let foreign = words.chars().any(|c| c.is_alphabetic() && c as u32 > 0x24F);
    (!foreign && !words.is_empty()).then_some(words)
}

/// What to look for. `at` is the season and maybe the episode, as the library numbers them; `aired`
/// is the name an anime season was released by, and the episode counting from there.
pub fn queries(titles: &[&str], year: Option<u16>, series: bool, at: Option<(u16, Option<u16>)>, aired: Option<(&str, Option<u16>)>) -> Vec<String> {
    let mut all: Vec<String> = Vec::new();
    let mut add = |q: String| {
        if !all.iter().any(|o| o.eq_ignore_ascii_case(&q)) {
            all.push(q);
        }
    };
    if let Some((name, episode)) = aired.and_then(|(n, e)| Some((spelled(n)?, e))) {
        if let Some(e) = episode {
            add(format!("{name} {e:02}"));
        }
        add(name);
    }
    for title in titles.iter().filter_map(|t| spelled(t)) {
        match (series, at, year) {
            (true, Some((s, e)), _) => {
                if let Some(e) = e {
                    add(format!("{title} S{s:02}E{e:02}"));
                }
                add(format!("{title} S{s:02}"));
            }
            (false, _, Some(y)) => add(format!("{title} {y}")),
            _ => add(title),
        }
    }
    all.truncate(6);
    all
}

/// The names a title goes by, the one in the form first.
pub fn names<'a>(typed: &'a str, details: Option<&'a TitleDetails>) -> Vec<&'a str> {
    let mut all = vec![typed];
    if let Some(d) = details {
        all.extend([d.title.title.as_str(), d.title.original_title.as_str()]);
        all.extend(d.english_title.as_deref());
    }
    all
}

/// Whether a release may have the episode wanted. One that doesn't say stays.
pub fn may_have(release: &str, (season, episode): (u16, Option<u16>)) -> bool {
    let said = release.split(|c: char| !c.is_ascii_alphanumeric()).find_map(|w| {
        let rest = w.strip_prefix(['s', 'S'])?;
        let (s, e) = match rest.split_once(['e', 'E']) {
            Some((s, e)) => (s, Some(e)),
            None => (rest, None),
        };
        Some((s.parse::<u16>().ok()?, e.and_then(|e| e.parse::<u16>().ok()), e.is_some()))
    });
    // "S01-S03" has more than the first season.
    let lower = release.to_ascii_lowercase();
    let several = lower.split("-s").skip(1).any(|rest| rest.starts_with(|c: char| c.is_ascii_digit()));
    match said {
        None => true,
        Some((s, _, _)) if s != season => several && s < season,
        // "S01E01-E03" doesn't read as one number, and may have it.
        Some((_, Some(e), _)) => episode.is_none_or(|w| w == e) || lower.contains(&format!("e{e:02}-")),
        Some(_) => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn brazilian_sites_say_the_audio_in_brackets() {
        let audio = |t: &str| Release { title: t.into(), ..Release::default() }.audio();
        assert_eq!(audio("Interestelar.2014.BluRay.1080p.x264 [Brazilian] [Eng]"), Some(AudioTag::Dual));
        assert_eq!(audio("Tropa.De.Elite.2007.1080p [Brazilian]"), Some(AudioTag::Dubbed));
        assert_eq!(audio("Interstellar.2014.1080p [Eng]"), None);
    }

    #[test]
    fn links_of_torrents_are_told_from_videos() {
        for yes in ["magnet:?xt=urn:btih:abc", " MAGNET:?xt=x", "https://site.com/a.torrent", "http://site.com/x/A.TORRENT?k=1"] {
            assert!(is_torrent_link(yes), "{yes}");
        }
        for no in ["https://site.com/a.mkv", "https://site.com/a.mkv?x=.torrent", "", "magnet", "/home/a.torrent"] {
            assert!(!is_torrent_link(no), "{no}");
        }
    }

    #[test]
    fn searches_use_the_names_sites_know() {
        assert_eq!(queries(&["Parasita", "Parasita", "기생충", "Parasite"], Some(2019), false, None, None), ["Parasita 2019", "Parasite 2019"]);
        assert_eq!(queries(&["Marvel's Loki: A Série"], Some(2021), true, Some((1, Some(2))), None), ["Marvels Loki A Série S01E02", "Marvels Loki A Série S01"]);
        assert_eq!(queries(&["Dark"], Some(2017), true, None, None), ["Dark"]);
        let anime = queries(&["Frieren", "葬送のフリーレン"], None, true, Some((1, Some(33))), Some(("Sousou no Frieren 2nd Season", Some(5))));
        assert_eq!(anime, ["Sousou no Frieren 2nd Season 05", "Sousou no Frieren 2nd Season", "Frieren S01E33", "Frieren S01"]);
        assert!(queries(&["葬送のフリーレン"], None, true, None, None).is_empty());
    }

    #[test]
    fn another_episode_is_left_out() {
        let want = (1, Some(2));
        for yes in ["Dark S01E02 1080p", "Dark.S01.COMPLETE", "Dark 1a Temporada Dublado", "Dark S01E01-E03", "Dark S01-S03"] {
            assert!(may_have(yes, want), "{yes}");
        }
        for no in ["Dark S01E03 1080p", "Dark.S02.720p", "Dark s02e02"] {
            assert!(!may_have(no, want), "{no}");
        }
        assert!(may_have("Dark S01E03", (1, None)) && may_have("Dark S01-S03", (3, None)) && !may_have("Dark S01", (2, None)));
    }

    #[test]
    fn answers_read_the_service_format() {
        let f: Findings = serde_json::from_str(r#"{"found":[{"id":"a","title":"Dark S01 Dublado","size":5,"site":"X","seeds":3,"peers":1,"date":null}],"silent":["Y"],"sites":2}"#).unwrap();
        assert_eq!((f.found[0].audio(), f.silent.len(), f.sites), (Some(AudioTag::Dubbed), 1, 2));
        let o: Opened = serde_json::from_str(r#"{"name":"Dark","ready":true,"peers":4,"videos":[{"file":2,"name":"Dark/S1/a.mkv","size":9}]}"#).unwrap();
        assert_eq!((o.videos[0].file, o.videos[0].file_name()), (2, "a.mkv"));
    }
}
