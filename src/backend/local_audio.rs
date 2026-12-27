//! Which audio a video on this computer has, to suggest whether it is the dubbed or the subtitled
//! file of its title.

use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use serde::Deserialize;

use crate::backend::imports::{AudioTag, guess_from_name};
use crate::backend::languages::{canonical_code, is_unknown};

/// The languages inside a file, as codes, once each.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Heard {
    pub audio: Vec<String>,
    pub subtitles: Vec<String>,
}

/// Why a tag was suggested, which decides what is said about it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    Name,
    Audio,
    /// The viewer's language is the only one: a dub, or a title made in it.
    OnlyOwn,
}

#[derive(Deserialize)]
struct Probed {
    streams: Vec<Stream>,
}

#[derive(Deserialize)]
struct Stream {
    codec_type: Option<String>,
    #[serde(default)]
    tags: Tags,
}

#[derive(Default, Deserialize)]
struct Tags {
    #[serde(default)]
    language: String,
    #[serde(default)]
    title: String,
}

/// `None` when the file can't be read or this computer has no ffprobe.
pub async fn listen(video: &Path) -> Option<Heard> {
    let run = tokio::process::Command::new("ffprobe")
        .args(["-v", "error", "-protocol_whitelist", "file", "-show_entries", "stream=codec_type:stream_tags=language,title", "-of", "json"])
        .arg(video)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .output();
    let out = tokio::time::timeout(Duration::from_secs(15), run).await.ok()?.ok()?;
    read(&out.stdout)
}

fn read(json: &[u8]) -> Option<Heard> {
    let mut heard = Heard::default();
    for s in serde_json::from_slice::<Probed>(json).ok()?.streams {
        let into = match s.codec_type.as_deref() {
            Some("audio") if !s.tags.title.to_lowercase().contains("comment") => &mut heard.audio,
            Some("subtitle") => &mut heard.subtitles,
            _ => continue,
        };
        let code = canonical_code(&s.tags.language);
        if !is_unknown(&code) && !into.contains(&code) {
            into.push(code);
        }
    }
    Some(heard)
}

/// Said next to "dual" or "dub", these tell that it is for someone else.
const OTHERS: [&str; 24] = [
    "hindi", "hin", "tamil", "telugu", "urdu", "bengali", "turko", "turkish", "tur", "latino", "castellano", "spanish", "spa", "italian",
    "ita", "french", "vff", "german", "russian", "rus", "ukr", "polish", "korean", "chinese",
];
const PORTUGUESE: [&str; 6] = ["portugues", "português", "portuguese", "por", "ptbr", "pt"];

/// What the file's name says of itself, past the title: a film can be called "Dual".
pub fn named(name: &str) -> Option<AudioTag> {
    let title = guess_from_name(name).map_or(0, |g| words(&g.title).count());
    let says = |any: &[&str]| words(name).skip(title).any(|w| any.contains(&w.as_str()));
    let foreign = says(&OTHERS) && !says(&PORTUGUESE);
    words(name).skip(title).find_map(|w| match w.as_str() {
        "dublado" | "dublada" => Some(AudioTag::Dubbed),
        "legendado" | "legendada" | "leg" | "subbed" => Some(AudioTag::Subtitled),
        "dub" | "dubbed" if !foreign => Some(AudioTag::Dubbed),
        "dual" if !foreign => Some(AudioTag::Dual),
        _ => None,
    })
}

fn words(text: &str) -> impl Iterator<Item = String> + '_ {
    text.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_lowercase)
}

/// `own` is the viewer's language, and `subtitled` whether a subtitle in it goes along.
pub fn suggest(name: &str, heard: Option<&Heard>, subtitled: bool, own: &str) -> Option<(AudioTag, Reason)> {
    if let Some(tag) = named(name) {
        return Some((tag, Reason::Name));
    }
    let heard = heard?;
    let has = |all: &[String]| all.iter().any(|l| l == own);
    match (heard.audio.as_slice(), has(&heard.audio)) {
        ([], _) => None,
        ([_], true) => Some((AudioTag::Dubbed, Reason::OnlyOwn)),
        (_, true) => Some((AudioTag::Dual, Reason::Audio)),
        _ => (subtitled || has(&heard.subtitles)).then_some((AudioTag::Subtitled, Reason::Audio)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_say_which_file_it_is() {
        assert_eq!(named("Tropa.2007.1080p.Dublado.mkv"), Some(AudioTag::Dubbed));
        assert_eq!(named("Dark S01E02 LEG.mkv"), Some(AudioTag::Subtitled));
        assert_eq!(named("Filme.2010.1080p.WEB-DL.DUAL.5.1.mkv"), Some(AudioTag::Dual));
        assert_eq!(named("Dual.2022.1080p.mkv"), None);
        assert_eq!(named("Legends.of.the.Fall.1994.mkv"), None);
        assert_eq!(named("Interstellar (2014) IMAX 720p [Hindi ORG + English] Dual Audio.mkv"), None);
        assert_eq!(named("Dune Part Two 2024 720p BluRay x264 DuaL-TURKO.mkv"), None);
        assert_eq!(named("Tropa de Elite 2007 DVDrip Dual Spa-Por.mkv"), Some(AudioTag::Dual));
        assert_eq!(named("Interestelar (2014) 1080p Dual Audio pt-BR.mkv"), Some(AudioTag::Dual));
    }

    #[test]
    fn the_audio_decides_when_the_name_does_not() {
        let heard = |audio: &[&str], subs: &[&str]| Heard {
            audio: audio.iter().map(|s| s.to_string()).collect(),
            subtitles: subs.iter().map(|s| s.to_string()).collect(),
        };
        let ask = |h: Heard, along| suggest("Filme.2010.mkv", Some(&h), along, "por");
        assert_eq!(ask(heard(&["eng", "por"], &[]), false), Some((AudioTag::Dual, Reason::Audio)));
        assert_eq!(ask(heard(&["por"], &["por"]), false), Some((AudioTag::Dubbed, Reason::OnlyOwn)));
        assert_eq!(ask(heard(&["eng"], &["por"]), false), Some((AudioTag::Subtitled, Reason::Audio)));
        assert_eq!(ask(heard(&["eng"], &[]), true), Some((AudioTag::Subtitled, Reason::Audio)));
        assert_eq!(ask(heard(&["eng"], &["eng"]), false), None);
        assert_eq!(ask(heard(&[], &["por"]), false), None);
        assert_eq!(suggest("Filme.Dublado.mkv", Some(&heard(&["eng"], &[])), false, "por"), Some((AudioTag::Dubbed, Reason::Name)));
        assert_eq!(suggest("Filme.2010.mkv", None, true, "por"), None);
    }

    #[test]
    fn streams_are_read_once_each_without_commentary() {
        let json = br#"{"programs":[],"streams":[{"codec_type":"video"},
            {"codec_type":"audio","tags":{"language":"eng"}},{"codec_type":"audio","tags":{"language":"pt","title":"Dublagem"}},
            {"codec_type":"audio","tags":{"language":"fre","title":"Commentary"}},{"codec_type":"audio","tags":{"language":"und"}},
            {"codec_type":"subtitle","tags":{"language":"por"}},{"codec_type":"subtitle","tags":{"language":"por"}}]}"#;
        assert_eq!(read(json), Some(Heard { audio: vec!["eng".into(), "por".into()], subtitles: vec!["por".into()] }));
        assert_eq!(read(b""), None);
    }
}
