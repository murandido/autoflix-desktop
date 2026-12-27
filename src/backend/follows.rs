//! Series the server follows: it looks for each new episode and imports it on its own.

use anyhow::Result;
use reqwest::{Method, StatusCode};
use serde::{Deserialize, Serialize};

use crate::backend::imports::{ImportClient, VersionKind, accepted};
use crate::i18n::{Language, language, tr, trf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Voice {
    /// Dubbed, or with both.
    Portuguese,
    Original,
}

/// Where to begin.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Start {
    Next,
    Season,
    All,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choice {
    pub voice: Voice,
    pub quality: u16,
    pub start: Start,
    #[serde(default)]
    pub versions: Vec<VersionKind>,
    #[serde(default)]
    pub prefer_pc: bool,
}

impl Default for Choice {
    fn default() -> Self {
        Self { voice: Voice::Portuguese, quality: 1080, start: Start::Next, versions: Vec::new(), prefer_pc: true }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Upcoming,
    Searching,
    OnTheWay,
    Skipped,
    #[serde(other)]
    Unknown,
}

/// Why an episode that is out hasn't come yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Why {
    Missing,
    OtherAudio,
    Unusable,
    Silent,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Awaited {
    pub season: u16,
    pub episode: u16,
    #[serde(default)]
    pub name: String,
    pub date: Option<String>,
    pub state: State,
    pub why: Option<Why>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Followed {
    /// Its number on TMDB.
    pub series: u32,
    pub title: String,
    pub poster: Option<String>,
    #[serde(flatten)]
    pub choice: Choice,
    /// No more episodes will be made.
    #[serde(default)]
    pub ended: bool,
    /// When the server last compared it with the library; nothing until the first time.
    pub checked: Option<u64>,
    #[serde(default)]
    pub episodes: Vec<Awaited>,
}

/// "2027-01-12" the way it is written here, without the year when it is soon.
fn day(date: &str) -> String {
    let soon = chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d").is_ok_and(|d| (0..300).contains(&(d - chrono::Local::now().date_naive()).num_days()));
    match (language(), date.split('-').collect::<Vec<_>>().as_slice()) {
        (Language::BrazilianPortuguese | Language::French, [_, m, d]) if soon => format!("{d}/{m}"),
        (Language::BrazilianPortuguese | Language::French, [y, m, d]) => format!("{d}/{m}/{y}"),
        _ => date.to_string(),
    }
}

impl Awaited {
    pub fn label(&self) -> String {
        let at = format!("S{:02}E{:02}", self.season, self.episode);
        if self.name.is_empty() { at } else { format!("{at}  {}", self.name) }
    }

    pub fn state_label(&self, voice: Voice) -> String {
        match (self.state, self.why) {
            (State::Upcoming, _) => match &self.date {
                Some(d) => trf("airs on {}", &[&day(d)]),
                None => tr("no date yet").to_string(),
            },
            (State::OnTheWay, _) => tr("on its way").to_string(),
            (State::Skipped, _) => tr("you canceled it").to_string(),
            (State::Searching, Some(Why::Missing)) => tr("nobody has it yet").to_string(),
            (State::Searching, Some(Why::OtherAudio)) if voice == Voice::Portuguese => tr("not dubbed yet").to_string(),
            (State::Searching, Some(Why::OtherAudio)) => tr("only dubbed so far").to_string(),
            (State::Searching, Some(Why::Unusable)) => tr("what there is doesn't work").to_string(),
            (State::Searching, Some(Why::Silent)) => tr("the sites didn't answer").to_string(),
            (State::Searching, _) => tr("being looked for").to_string(),
            (State::Unknown, _) => tr("Unknown").to_string(),
        }
    }
}

impl Followed {
    /// One line about how it stands.
    pub fn summary(&self) -> String {
        if self.checked.is_none() {
            return tr("Checking what is missing…").to_string();
        }
        let count = |s: State| self.episodes.iter().filter(|e| e.state == s).count();
        let mut parts = Vec::new();
        match count(State::OnTheWay) {
            0 => {}
            1 => parts.push(tr("1 episode on its way").to_string()),
            n => parts.push(trf("{} episodes on their way", &[&n])),
        }
        match count(State::Searching) {
            0 => {}
            1 => parts.push(tr("looking for 1 episode").to_string()),
            n => parts.push(trf("looking for {} episodes", &[&n])),
        }
        let next = self.episodes.iter().filter(|e| e.state == State::Upcoming && e.date.is_some()).min_by_key(|e| e.date.clone());
        if let Some((e, d)) = next.and_then(|e| Some((e, e.date.as_deref()?))) {
            parts.push(trf("S{}E{} airs on {}", &[&format!("{:02}", e.season), &format!("{:02}", e.episode), &day(d)]));
        }
        if parts.is_empty() {
            parts.push(if self.ended { tr("The series is over, and nothing is missing") } else { tr("Up to date, waiting for new episodes") }.to_string());
        }
        parts.join(", ")
    }
}

impl ImportClient {
    /// `None` from a server that can't follow series.
    pub async fn followed(&self) -> Result<Option<Vec<Followed>>> {
        let resp = self.request(Method::GET, "follows").send().await?;
        if resp.status() == StatusCode::NOT_FOUND {
            return Ok(None);
        }
        Ok(Some(accepted(resp).await?.json().await?))
    }

    pub async fn follow(&self, series: u32, choice: &Choice) -> Result<()> {
        accepted(self.request(Method::PUT, &format!("follows/{series}")).json(choice).send().await?).await.map(|_| ())
    }

    pub async fn unfollow(&self, series: u32) -> Result<()> {
        accepted(self.request(Method::DELETE, &format!("follows/{series}")).send().await?).await.map(|_| ())
    }

    /// Looks right away, also for what was canceled.
    pub async fn search_followed(&self, series: u32) -> Result<()> {
        accepted(self.request(Method::POST, &format!("follows/{series}/search")).send().await?).await.map(|_| ())
    }

    /// The TMDB number of the series a library item is of.
    pub async fn series_of(&self, item: &str) -> Result<u32> {
        #[derive(Deserialize)]
        struct Found {
            series: u32,
        }
        let resp = self.request(Method::GET, "library/series").query(&[("item", item)]).send().await?;
        Ok(accepted(resp).await?.json::<Found>().await?.series)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::set_test_language;

    fn dark(episodes: serde_json::Value) -> Followed {
        serde_json::from_value(serde_json::json!({"series": 70523, "title": "Dark", "poster": null, "voice": "portuguese", "quality": 1080, "start": "all",
            "versions": ["720p"], "prefer_pc": true, "ended": false, "checked": 5, "have": 2, "episodes": episodes}))
        .unwrap()
    }

    #[test]
    fn a_followed_series_says_how_it_stands() {
        set_test_language(Language::BrazilianPortuguese);
        let ep = |n: u16, state: &str, date: &str, why: serde_json::Value| serde_json::json!({"season": 1, "episode": n, "name": "", "date": date, "state": state, "why": why, "job": null, "next": 7});
        let f = dark(serde_json::json!([ep(3, "on_the_way", "2020-01-01", "missing".into()), ep(4, "searching", "2020-01-01", "other_audio".into()), ep(6, "upcoming", "2099-01-19", serde_json::Value::Null), ep(5, "upcoming", "2099-01-12", serde_json::Value::Null)]));
        assert_eq!(f.summary(), "1 episódio a caminho, procurando 1 episódio, S01E05 vai ao ar em 12/01/2099");
        let said: Vec<_> = f.episodes.iter().map(|e| e.state_label(f.choice.voice)).collect();
        assert_eq!(said, ["a caminho", "ainda não saiu dublado", "vai ao ar em 19/01/2099", "vai ao ar em 12/01/2099"]);
        assert_eq!((f.choice.versions.as_slice(), f.choice.start), (&[VersionKind::P720][..], Start::All));
        assert_eq!(dark(serde_json::json!([])).summary(), "Em dia, esperando episódios novos");
        let soon = chrono::Local::now().date_naive() + chrono::Days::new(20);
        assert_eq!(day(&soon.format("%Y-%m-%d").to_string()), soon.format("%d/%m").to_string());
        // A newer server may say more.
        assert_eq!(dark(serde_json::json!([ep(3, "novidade", "2020-01-01", "outra".into())])).episodes[0].state, State::Unknown);
    }
}
