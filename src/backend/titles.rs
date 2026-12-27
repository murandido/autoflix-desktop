//! Films and series as the server finds them on TMDB, and what the library already has of them.

use anyhow::Result;
use reqwest::{Method, StatusCode};
use serde::{Deserialize, Serialize};

use crate::backend::imports::{ImportClient, accepted};
use crate::i18n::{language, tr, trf};

/// How each service numbers a title.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TitleIds {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tmdb: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tvdb: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anilist: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TitleKind {
    Movie,
    Series,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct FoundTitle {
    pub kind: TitleKind,
    pub title: String,
    #[serde(default)]
    pub original_title: String,
    pub year: Option<u16>,
    #[serde(default)]
    pub overview: String,
    pub poster: Option<String>,
    pub ids: TitleIds,
    /// Its item in the library, when it is there.
    pub item: Option<String>,
}

/// The numbers in a file's name. Anime often leaves the season out: "Frieren - 29".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileNumber {
    pub season: Option<u16>,
    pub episode: u16,
    /// The name calls it an OVA or a special, which count apart from the episodes.
    pub special: bool,
}

impl FileNumber {
    /// Its place among the specials, where `offset` is how far from the first of them the files start.
    pub fn as_special(self, offset: Option<i32>) -> Option<(u16, u16)> {
        let number = match self.season {
            Some(0) => i32::from(self.episode),
            _ => i32::from(self.episode) + offset?,
        };
        u16::try_from(number).ok().filter(|n| *n > 0).map(|n| (0, n))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Special {
    pub number: u16,
    pub name: String,
    pub date: Option<String>,
}

impl Special {
    /// "3 · Lost Girls (2017)"
    pub fn label(&self) -> String {
        let name: String = self.name.chars().take(44).collect();
        let name = if name.len() < self.name.len() { format!("{}…", name.trim_end()) } else { name };
        match self.date.as_deref().and_then(|d| d.get(..4)) {
            Some(year) => format!("{} · {name} ({year})", self.number),
            None => format!("{} · {name}", self.number),
        }
    }
}

/// Specials that AniList has as a title of their own, and the first of them on TMDB.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Extra {
    pub anilist: u32,
    pub first: u16,
    /// How many of its episodes are known to follow each other there, the first included.
    pub episodes: u16,
}

/// What the numbers in the files of a series mean.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Numbering {
    /// TMDB's season and episode, which is how the library keeps them.
    #[default]
    Tmdb,
    /// A single count, from the first episode to the last.
    Running,
    /// By the seasons as they were released, which TMDB sometimes joins.
    Aired,
}

/// A season as it was released, and where it starts on TMDB.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Part {
    pub anilist: u32,
    pub name: Option<String>,
    pub episodes: Option<u16>,
    pub season: u16,
    pub first: u16,
    /// The season its files are named after, and how many of its episodes come before this part.
    pub aired: Option<u16>,
    #[serde(default)]
    pub aired_before: u16,
}

fn one() -> u16 {
    1
}

#[derive(Debug, Clone, Deserialize)]
pub struct Season {
    pub number: u16,
    /// Some series go on counting from the season before.
    #[serde(default = "one")]
    pub first: u16,
    pub episodes: u16,
    /// The episodes already in the library.
    pub have: Vec<u16>,
}

impl Season {
    /// "1 to 3, 7" for what isn't in the library; `None` when nothing is missing.
    fn missing(&self) -> Option<String> {
        let mut runs: Vec<(u16, u16)> = Vec::new();
        for e in (self.first..self.first.saturating_add(self.episodes)).filter(|e| !self.have.contains(e)) {
            match runs.last_mut() {
                Some((_, last)) if *last + 1 == e => *last = e,
                _ => runs.push((e, e)),
            }
        }
        let texts: Vec<String> = runs.iter().map(|(a, b)| if a == b { a.to_string() } else { trf("{} to {}", &[a, b]) }).collect();
        (!texts.is_empty()).then(|| texts.join(", "))
    }

    pub fn label(&self) -> String {
        if self.number == 0 {
            return trf("Specials: {} of {} in the library", &[&self.have.len(), &self.episodes]);
        }
        match self.missing() {
            None => trf("Season {}: complete", &[&self.number]),
            Some(_) if self.have.is_empty() => trf("Season {}: {} episodes, none in the library", &[&self.number, &self.episodes]),
            Some(m) => trf("Season {}: missing {}", &[&self.number, &m]),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct TitleDetails {
    #[serde(flatten)]
    pub title: FoundTitle,
    pub seasons: Vec<Season>,
    #[serde(default)]
    pub anime: bool,
    #[serde(default)]
    pub parts: Vec<Part>,
    #[serde(default)]
    pub specials: Vec<Special>,
    #[serde(default)]
    pub extras: Vec<Extra>,
    /// What was settled for the files of this series before.
    #[serde(default)]
    pub numbering: Option<Numbering>,
    /// What the torrent sites are likely to call it, when no other name here is that.
    #[serde(default)]
    pub english_title: Option<String>,
}

impl TitleDetails {
    /// How much of a series is there. The specials don't count.
    pub fn tally(&self) -> Option<String> {
        let regular = || self.seasons.iter().filter(|s| s.number > 0);
        let all: usize = regular().map(|s| usize::from(s.episodes)).sum();
        let have: usize = regular().map(|s| s.have.len()).sum();
        (all > 0).then(|| trf("{} of {} episodes in the library", &[&have, &all]))
    }

    /// The season and episode the library should keep a file under.
    pub fn place(&self, how: Numbering, file: FileNumber, part: Option<u32>) -> Option<(u16, u16)> {
        if file.season == Some(0) {
            return file.as_special(None);
        }
        if file.episode == 0 && how != Numbering::Tmdb {
            return None;
        }
        match how {
            Numbering::Tmdb => file.season.map(|s| (s, file.episode)),
            Numbering::Running => {
                let mut before = 0;
                let mut regular = self.seasons.iter().filter(|s| s.number > 0).peekable();
                while let Some(s) = regular.next() {
                    // One that just aired may not be counted yet.
                    if file.episode - before <= s.episodes || regular.peek().is_none() {
                        return Some((s.number, s.first.checked_add(file.episode - before - 1)?));
                    }
                    before += s.episodes;
                }
                None
            }
            Numbering::Aired => {
                let (part, episode) = self.part_of(file, part)?;
                Some((part.season, part.first.checked_add(episode - 1)?))
            }
        }
    }

    /// The released season a file is from, and its number counting from there.
    pub fn part_of(&self, file: FileNumber, part: Option<u32>) -> Option<(&Part, u16)> {
        match file.season {
            Some(season) => {
                let there = self.parts.iter().filter(|p| p.aired == Some(season) && p.aired_before < file.episode);
                there.max_by_key(|p| p.aired_before).map(|p| (p, file.episode - p.aired_before))
            }
            None => self.parts.iter().find(|p| Some(p.anilist) == part).map(|p| (p, file.episode)),
        }
    }

    /// The likeliest meaning of a file's numbers, when nobody said. `entry` is the released season searched for.
    pub fn likely(&self, file: Option<FileNumber>, entry: Option<u32>) -> Numbering {
        if let Some(settled) = self.numbering {
            return settled;
        }
        let entry_known = self.parts.iter().any(|p| Some(p.anilist) == entry);
        let Some(file) = file else {
            return if entry_known { Numbering::Aired } else { Numbering::Tmdb };
        };
        let Some(season) = file.season else {
            return if entry_known { Numbering::Aired } else { Numbering::Running };
        };
        let on_tmdb = self.seasons.iter().any(|s| s.number == season && (s.first..s.first.saturating_add(s.episodes)).contains(&file.episode));
        if on_tmdb {
            Numbering::Tmdb
        } else if self.part_of(file, None).is_some_and(|(p, n)| p.episodes.is_none_or(|all| n <= all)) {
            Numbering::Aired
        } else if season == 1 && self.seasons.iter().filter(|s| s.number > 0).count() > 1 {
            // "S01E1071" of a series that TMDB splits.
            Numbering::Running
        } else {
            Numbering::Tmdb
        }
    }

    /// What to call each part: its name without what all of them share.
    pub fn part_labels(&self) -> Vec<String> {
        let names: Vec<Vec<&str>> = self.parts.iter().map(|p| p.name.as_deref().unwrap_or_default().split_whitespace().collect()).collect();
        let shared = match names.as_slice() {
            [first, rest @ ..] if !rest.is_empty() => {
                (0..first.len()).take_while(|&i| rest.iter().all(|n| n.get(i) == Some(&first[i]))).count()
            }
            _ => 0,
        };
        let label = |(part, words): (&Part, &Vec<&str>)| {
            let own = words[shared..].join(" ");
            let number = match words[shared..] {
                [] => Some(part.aired.unwrap_or(part.season)),
                ["Season", n] => n.parse().ok(),
                _ => None,
            };
            let own = number.map_or(own, |n| trf("Season {}", &[&n]));
            let short: String = own.chars().take(40).collect();
            let own = if short.len() < own.len() { format!("{}…", short.trim_end()) } else { own };
            match part.episodes {
                Some(n) => format!("{own} ({n})"),
                None => own,
            }
        };
        self.parts.iter().zip(&names).map(label).collect()
    }

    /// The season asked for, or else the first with something missing.
    pub fn season(&self, asked: Option<u16>) -> Option<&Season> {
        match asked {
            Some(n) => self.seasons.iter().find(|s| s.number == n),
            None => self.seasons.iter().find(|s| s.number > 0 && s.missing().is_some()),
        }
    }
}

/// What came of a search.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Search {
    Found(Vec<FoundTitle>),
    /// The server can't search, and why, if it says.
    Off(Option<String>),
}

impl ImportClient {
    pub async fn search_titles(&self, text: &str, year: Option<u16>) -> Result<Search> {
        let mut query = vec![("q", text.to_string()), ("language", language().code().to_string())];
        query.extend(year.map(|y| ("year", y.to_string())));
        let resp = self.request(Method::GET, "search").query(&query).send().await?;
        match resp.status() {
            // An older server.
            StatusCode::NOT_FOUND => Ok(Search::Off(None)),
            StatusCode::SERVICE_UNAVAILABLE => Ok(Search::Off(Some(tr("The title search needs a TMDB key on the server").to_string()))),
            _ => Ok(Search::Found(accepted(resp).await?.json().await?)),
        }
    }

    pub async fn title_details(&self, title: &FoundTitle) -> Result<TitleDetails> {
        let kind = match title.kind {
            TitleKind::Movie => "movie",
            TitleKind::Series => "series",
        };
        let path = format!("titles/{kind}/{}", title.ids.tmdb.unwrap_or_default());
        let resp = self.request(Method::GET, &path).query(&[("language", language().code())]).send().await?;
        Ok(accepted(resp).await?.json().await?)
    }

    /// Keeps what the numbers in the files of a series mean, for the next ones.
    pub async fn choose_numbering(&self, series: u32, how: Numbering) -> Result<()> {
        self.put_numbering(series, serde_json::json!({ "numbering": how })).await
    }

    /// Corrects where a released season starts on TMDB.
    pub async fn fix_start(&self, series: u32, anilist: u32, season: u16, first: u16) -> Result<()> {
        self.put_numbering(series, serde_json::json!({ "start": { "anilist": anilist, "season": season, "first": first } })).await
    }

    async fn put_numbering(&self, series: u32, body: serde_json::Value) -> Result<()> {
        let resp = self.request(Method::PUT, &format!("titles/series/{series}/numbering")).json(&body).send().await?;
        accepted(resp).await.map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_what_is_missing_of_a_series() {
        let of = |json: serde_json::Value| serde_json::from_value::<TitleDetails>(json).unwrap();
        let dark = of(serde_json::json!({"kind": "series", "title": "Dark", "original_title": "Dark", "year": 2017, "overview": "",
            "poster": null, "ids": {"tmdb": 70523, "tvdb": 334824}, "item": "5e", "seasons": [
                {"number": 0, "name": "Especiais", "episodes": 3, "have": []},
                {"number": 1, "name": "Temporada 1", "episodes": 2, "have": [1, 2]},
                {"number": 2, "name": "Temporada 2", "episodes": 8, "have": [2, 5]}]}));
        assert_eq!(dark.title.ids.tvdb, Some(334824));
        assert_eq!(dark.tally().as_deref(), Some("4 of 10 episodes in the library"));
        assert_eq!(dark.season(None).unwrap().label(), "Season 2: missing 1, 3 to 4, 6 to 8");
        assert_eq!(dark.season(Some(1)).unwrap().label(), "Season 1: complete");
        assert_eq!(dark.season(Some(0)).unwrap().label(), "Specials: 0 of 3 in the library");
        assert!(dark.season(Some(9)).is_none());
    }
    fn series(seasons: &[(u16, u16, u16)], parts: serde_json::Value) -> TitleDetails {
        let seasons: Vec<_> = seasons.iter().map(|(n, first, all)| serde_json::json!({"number": n, "first": first, "episodes": all, "have": []})).collect();
        serde_json::from_value(serde_json::json!({"kind": "series", "title": "X", "year": 2023, "poster": null, "ids": {"tmdb": 1}, "item": null,
            "seasons": seasons, "anime": true, "parts": parts}))
        .unwrap()
    }

    fn n(season: impl Into<Option<u16>>, episode: u16) -> FileNumber {
        FileNumber { season: season.into(), episode, special: false }
    }

    #[test]
    fn files_numbered_otherwise_find_their_place() {
        use Numbering::*;
        let frieren = series(
            &[(0, 1, 26), (1, 1, 38)],
            serde_json::json!([
                {"anilist": 1, "name": "Frieren: Beyond Journey's End", "episodes": 28, "season": 1, "first": 1, "aired": 1},
                {"anilist": 2, "name": "Frieren: Beyond Journey's End Season 2", "episodes": 10, "season": 1, "first": 29, "aired": 2}]),
        );
        assert_eq!(frieren.part_labels(), ["Season 1 (28)", "Season 2 (10)"]);
        // S02E05, "2nd Season - 05" and "- 33" are the same episode.
        assert_eq!(frieren.likely(Some(n(2, 5)), None), Aired);
        assert_eq!(frieren.place(Aired, n(2, 5), None), Some((1, 33)));
        assert_eq!(frieren.likely(Some(n(None, 5)), Some(2)), Aired);
        assert_eq!(frieren.place(Aired, n(None, 5), Some(2)), Some((1, 33)));
        assert_eq!(frieren.likely(Some(n(None, 33)), None), Running);
        assert_eq!(frieren.place(Running, n(None, 33), None), Some((1, 33)));
        assert_eq!(frieren.likely(Some(n(1, 33)), None), Tmdb);
        assert_eq!(frieren.place(Aired, n(None, 5), None), None, "of which season?");
        assert_eq!(frieren.place(Running, n(None, 0), None), None);
        assert_eq!(frieren.place(Running, n(0, 4), None), Some((0, 4)), "S00 is the specials however the rest counts");
        assert_eq!(n(None, 2).as_special(Some(6)), Some((0, 8)));
        assert_eq!(n(0, 2).as_special(Some(6)), Some((0, 2)));
        assert_eq!((n(None, 2).as_special(None), n(None, 1).as_special(Some(-1))), (None, None));

        // One Piece goes on counting, and the newest episode may not be there yet.
        let piece = series(&[(0, 1, 39), (1, 1, 61), (2, 62, 16), (3, 78, 14)], serde_json::json!([]));
        assert_eq!(piece.place(Running, n(None, 61), None), Some((1, 61)));
        assert_eq!(piece.place(Running, n(None, 62), None), Some((2, 62)));
        assert_eq!(piece.place(Running, n(None, 93), None), Some((3, 93)));
        assert_eq!(piece.likely(Some(n(1, 80)), None), Running);
        assert_eq!(piece.season(Some(2)).unwrap().missing().as_deref(), Some("62 to 77"));

        // Attack on Titan: two parts in one season, whose files count either way.
        let titan = series(
            &[(1, 1, 25), (2, 1, 12), (3, 1, 22)],
            serde_json::json!([
                {"anilist": 3, "name": "Attack on Titan Season 3", "episodes": 12, "season": 3, "first": 1, "aired": 3},
                {"anilist": 4, "name": "Attack on Titan Season 3 Part 2", "episodes": 10, "season": 3, "first": 13, "aired": 3, "aired_before": 12}]),
        );
        assert_eq!(titan.place(Aired, n(3, 13), None), Some((3, 13)));
        assert_eq!(titan.place(Aired, n(None, 1), Some(4)), Some((3, 13)));
        assert_eq!(titan.place(Running, n(None, 38), None), Some((3, 1)));
    }
}
