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

#[derive(Debug, Clone, Deserialize)]
pub struct Season {
    pub number: u16,
    pub episodes: u16,
    /// The episodes already in the library.
    pub have: Vec<u16>,
}

impl Season {
    /// "1 to 3, 7" for what isn't in the library; `None` when nothing is missing.
    fn missing(&self) -> Option<String> {
        let mut runs: Vec<(u16, u16)> = Vec::new();
        for e in (1..=self.episodes).filter(|e| !self.have.contains(e)) {
            match runs.last_mut() {
                Some((_, last)) if *last + 1 == e => *last = e,
                _ => runs.push((e, e)),
            }
        }
        let texts: Vec<String> = runs.iter().map(|(a, b)| if a == b { a.to_string() } else { trf("{} to {}", &[a, b]) }).collect();
        (!texts.is_empty()).then(|| texts.join(", "))
    }

    pub fn label(&self) -> String {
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
}

impl TitleDetails {
    /// How much of a series is there. The specials don't count.
    pub fn tally(&self) -> Option<String> {
        let regular = || self.seasons.iter().filter(|s| s.number > 0);
        let all: usize = regular().map(|s| usize::from(s.episodes)).sum();
        let have: usize = regular().map(|s| s.have.len()).sum();
        (all > 0).then(|| trf("{} of {} episodes in the library", &[&have, &all]))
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
        assert_eq!(dark.season(Some(0)).unwrap().label(), "Season 0: 3 episodes, none in the library");
        assert!(dark.season(Some(9)).is_none());
    }
}
