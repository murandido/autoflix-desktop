//! Makes the server's smaller versions on this computer's graphics card: borrows a conversion
//! from the import service, runs ffmpeg on the original as it streams in, and sends the copy back.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};
use reqwest::{Method, StatusCode};
use serde::Deserialize;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncSeekExt, BufReader};
use tokio::process::Command;
use tokio::sync::watch;

use crate::backend::uploads::{Originals, original_here};
use crate::backend::imports::{ImportClient, VersionKind, accepted};

/// Well under the two minutes after which the server gives a silent computer's work back.
const BEAT: Duration = Duration::from_secs(8);
const STALLED: Duration = Duration::from_secs(300);
/// Only plain video files: a playlist in disguise could make ffmpeg open other things.
const FORMATS: &str = "matroska,webm,mov,mp4,m4a,3gp,3g2,mj2,avi,mpegts";

/// A graphics card that proved it can do the job.
#[derive(Debug, Clone, PartialEq)]
pub struct Card {
    pub name: String,
    /// Seconds of film converted per second.
    pub speed: f64,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct Source {
    duration: f64,
    fps: f64,
    interlaced: bool,
    #[serde(default)]
    text_subtitles: Vec<u32>,
}

/// A conversion the server lent to this computer.
#[derive(Debug, Clone, Deserialize)]
struct Task {
    loan: String,
    job: String,
    kind: VersionKind,
    source: Source,
    width: u32,
    height: u32,
    max_bitrate: u64,
    max_size: u64,
    chunk: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Converting,
    Sending,
}

/// What is being done right now.
#[derive(Debug, Clone, PartialEq)]
pub struct Now {
    pub job: String,
    pub kind: VersionKind,
    pub phase: Phase,
    /// From 0 to 1, of this phase.
    pub progress: f32,
}

/// The window's hold on a conversion running in the background.
pub struct Work {
    stop: watch::Sender<bool>,
    pause: watch::Sender<bool>,
    now: Mutex<Option<Now>>,
    originals: Originals,
    taken: Taken,
}

/// What this computer took on, kept past the end: the server's list is always a little behind.
pub type Taken = Arc<Mutex<Vec<(String, VersionKind)>>>;

impl Work {
    pub fn new(originals: Originals, taken: Taken) -> Arc<Self> {
        Arc::new(Self { originals, taken, stop: watch::Sender::new(false), pause: watch::Sender::new(false), now: Mutex::new(None) })
    }
    pub fn stop(&self) {
        self.stop.send_replace(true);
    }
    pub fn set_paused(&self, paused: bool) {
        self.pause.send_if_modified(|p| std::mem::replace(p, paused) != paused);
    }
    pub fn now(&self) -> Option<Now> {
        self.now.lock().unwrap().clone()
    }
    fn took(&self, task: &Task, on: bool) {
        let mut all = self.taken.lock().unwrap();
        all.retain(|(job, kind)| *job != task.job || *kind != task.kind);
        if on {
            all.push((task.job.clone(), task.kind));
        }
    }
    fn show(&self, task: &Task, phase: Phase, progress: f32) {
        *self.now.lock().unwrap() = Some(Now { job: task.job.clone(), kind: task.kind, phase, progress });
    }
}

/// How a step ended when nothing was wrong with this computer.
#[derive(Debug, PartialEq, Eq)]
enum End {
    Done,
    /// Canceled, or the server gave it back to the line.
    Lost,
    /// The connection went away for too long.
    Offline,
}

/// A file that is deleted along with its owner.
struct Scratch(PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Runs a short real conversion, since a card being there doesn't mean its driver can encode.
/// Only NVIDIA on Linux for now.
pub async fn find_card(dir: &Path) -> Option<Card> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    let name = nvidia_name()?;
    match tokio::time::timeout(Duration::from_secs(60), try_out(dir)).await {
        Ok(Ok(speed)) => {
            log::info!("{name} converts at {speed:.0}x");
            Some(Card { name, speed })
        }
        Ok(Err(e)) => {
            log::info!("{name} can't convert here: {e:#}");
            None
        }
        Err(_) => None,
    }
}

fn nvidia_name() -> Option<String> {
    let cards = std::fs::read_dir("/proc/driver/nvidia/gpus").ok()?;
    cards.flatten().find_map(|c| {
        let info = std::fs::read_to_string(c.path().join("information")).ok()?;
        let model = info.lines().find_map(|l| l.strip_prefix("Model:"))?.trim();
        Some(model.trim_start_matches("NVIDIA ").to_string()).filter(|m| !m.is_empty())
    })
}

async fn try_out(dir: &Path) -> Result<f64> {
    const SECONDS: f64 = 20.0;
    tokio::fs::create_dir_all(dir).await?;
    let id = run_id()?;
    let (sample, out) = (Scratch(dir.join(format!("{id}-test.mkv"))), Scratch(dir.join(format!("{id}-test.mp4"))));
    let source = format!("testsrc2=size=1920x1080:rate=24:duration={SECONDS}");
    let made = ffmpeg()
        .args(["-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i", &source, "-vf", "format=yuv420p"])
        .args(["-c:v", "h264_nvenc", "-b:v", "8M"])
        .arg(&sample.0)
        .output()
        .await?;
    ensure!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr).trim());
    let (width, height) = (1280, 720);
    let args = arguments(sample.0.as_os_str().into(), "file", &out.0, &Source::default(), width, height, 3_000_000);
    let started = Instant::now();
    let made = ffmpeg().args(args).output().await?;
    ensure!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr).trim());
    Ok(SECONDS / started.elapsed().as_secs_f64())
}

fn run_id() -> Result<String> {
    let mut bytes = [0u8; 12];
    getrandom::fill(&mut bytes).map_err(|e| anyhow::anyhow!("{e}"))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// ffmpeg out of the way of everything else, and gone when the app is, however the app ends.
fn ffmpeg() -> Command {
    let mut cmd = Command::new("ffmpeg");
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
    #[cfg(target_os = "linux")]
    // SAFETY: both are plain system calls, allowed between fork and exec.
    unsafe {
        cmd.pre_exec(|| {
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
            libc::setpriority(libc::PRIO_PROCESS, 0, 10);
            Ok(())
        });
    }
    cmd
}

fn freeze(child: &tokio::process::Child, frozen: bool) {
    #[cfg(target_os = "linux")]
    if let Some(id) = child.id() {
        // SAFETY: the child hasn't been waited for, so the id is still its own.
        unsafe { libc::kill(id as libc::pid_t, if frozen { libc::SIGSTOP } else { libc::SIGCONT }) };
    }
    #[cfg(not(target_os = "linux"))]
    let _ = (child, frozen);
}

#[cfg(target_os = "linux")]
fn free_space(dir: &Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    let path = std::ffi::CString::new(dir.as_os_str().as_bytes()).ok()?;
    let mut s = std::mem::MaybeUninit::<libc::statvfs>::uninit();
    // SAFETY: `path` ends in NUL, and `s` is only read once the call has filled it in.
    let s = unsafe { (libc::statvfs(path.as_ptr(), s.as_mut_ptr()) == 0).then(|| s.assume_init())? };
    #[allow(clippy::unnecessary_cast)]
    Some(s.f_bavail as u64 * s.f_frsize as u64)
}
#[cfg(not(target_os = "linux"))]
fn free_space(_: &Path) -> Option<u64> {
    None
}

/// The server's own recipe, with the card in place of the processor for the encoding.
fn arguments(
    input: OsString,
    protocols: &str,
    output: &Path,
    source: &Source,
    width: u32,
    height: u32,
    max: u64,
) -> Vec<OsString> {
    let text = |s: &str| s.split(' ').map(Into::into).collect::<Vec<OsString>>();
    let mut a = text(&format!("-nostdin -hide_banner -v error -y -protocol_whitelist {protocols} -format_whitelist {FORMATS}"));
    if protocols != "file" {
        a.extend(text("-reconnect 1 -reconnect_on_network_error 1 -reconnect_streamed 1 -reconnect_delay_max 60 -rw_timeout 60000000"));
    }
    a.extend(["-i".into(), input]);
    // `V` leaves out cover art that some files carry as if it were video.
    a.extend(text("-map 0:V:0 -map 0:a?"));
    for i in &source.text_subtitles {
        a.extend(["-map".into(), format!("0:{i}").into()]);
    }
    let deinterlace = if source.interlaced { "bwdif=mode=send_frame:deint=interlaced," } else { "" };
    a.extend([
        "-vf".into(),
        format!(
            "{deinterlace}scale=w='min({width},iw)':h='min({height},ih)':force_original_aspect_ratio=decrease:force_divisible_by=2,format=yuv420p,setsar=1"
        )
        .into(),
    ]);
    a.extend(text(&format!(
        "-c:v h264_nvenc -preset p5 -tune hq -rc vbr -cq 26 -b:v 0 -maxrate {max} -bufsize {buf} -spatial-aq 1 -bf 3 -profile:v high \
         -forced-idr 1 -force_key_frames expr:gte(t,n_forced*4) -c:a aac -ac 2 -b:a 160k -c:s mov_text -map_metadata 0 -map_chapters 0 \
         -movflags +faststart -progress pipe:1 -stats_period 1 -f mp4",
        buf = max * 2,
    )));
    a.push(output.into());
    a
}

/// Takes conversions until there are none left, or until told to stop. Returns how fast the last
/// one went from start to finish, sending included.
pub async fn work(client: ImportClient, dir: PathBuf, work: Arc<Work>) -> Result<Option<f64>> {
    tokio::fs::create_dir_all(&dir).await?;
    clear_leftovers(&dir);
    let pc = run_id()?;
    let mut speed = None;
    // A copy already made whose loan was lost, as when the server restarts.
    let mut kept: Option<(String, VersionKind, Scratch)> = None;
    while !*work.stop.borrow() {
        let Some(task) = claim(&client, &pc).await? else { break };
        work.took(&task, true);
        let ready = kept.take().filter(|(job, kind, _)| *job == task.job && *kind == task.kind).map(|k| k.2);
        let was_ready = ready.is_some();
        let out = ready.unwrap_or_else(|| Scratch(dir.join(format!("{pc}.mp4"))));
        let started = Instant::now();
        let mut paused = Duration::ZERO;
        let mut stop = work.stop.subscribe();
        let done = tokio::select! {
            // Dropping the other branch ends ffmpeg.
            _ = async { drop(stop.wait_for(|s| *s).await) } => {
                give_back(&client, &task, false).await;
                break;
            }
            r = one(&client, &task, &out.0, was_ready, &work, &mut paused) => r,
        };
        if !matches!(done, Ok((End::Done, _))) {
            work.took(&task, false);
        }
        match done {
            Ok((End::Done, _)) if !was_ready => {
                speed = Some(task.source.duration / (started.elapsed() - paused).as_secs_f64().max(1.0));
            }
            Ok((End::Done, _)) => {}
            Ok((End::Lost, true)) => kept = Some((task.job, task.kind, out)),
            Ok((End::Lost, false)) => {}
            Ok((End::Offline, _)) => {
                give_back(&client, &task, false).await;
                break;
            }
            Err(e) => {
                log::warn!("this computer couldn't convert {}: {e:#}", task.job);
                give_back(&client, &task, true).await;
            }
        }
        *work.now.lock().unwrap() = None;
    }
    *work.now.lock().unwrap() = None;
    Ok(speed)
}

/// Copies left behind by an app that crashed; another window of the app may be using a recent one.
fn clear_leftovers(dir: &Path) {
    for f in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let old = f.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok());
        if old.is_some_and(|t| t > Duration::from_secs(24 * 3600)) {
            let _ = std::fs::remove_file(f.path());
        }
    }
}

/// How it ended, and whether the copy on this computer is whole.
async fn one(
    client: &ImportClient,
    task: &Task,
    out: &Path,
    ready: bool,
    work: &Work,
    paused: &mut Duration,
) -> Result<(End, bool)> {
    if !ready {
        let room = out.parent().and_then(free_space);
        // As much again as the margin a desktop needs to keep working.
        ensure!(room.is_none_or(|r| r > task.max_size + (2 << 30)), "not enough disk space for the copy");
        let end = convert(client, task, out, work, paused).await?;
        if end != End::Done {
            return Ok((end, false));
        }
    }
    Ok((send(client, task, out, work).await?, true))
}

async fn convert(client: &ImportClient, task: &Task, out: &Path, work: &Work, paused: &mut Duration) -> Result<End> {
    work.show(task, Phase::Converting, 0.0);
    let (input, protocols) = match original_here(&work.originals, &task.job) {
        Some(file) => (file.into(), "file"),
        None => (client.url(&format!("loans/{}/original", task.loan)).into(), "http,https,tcp,tls,crypto"),
    };
    let args = arguments(
        input,
        protocols,
        out,
        &task.source,
        task.width,
        task.height,
        task.max_bitrate,
    );
    let mut child = ffmpeg().args(args).spawn().context("ffmpeg didn't start")?;
    let mut lines = BufReader::new(child.stdout.take().context("no output")?).lines();
    let mut errors = BufReader::new(child.stderr.take().context("no output")?).lines();
    let last_error = tokio::spawn(async move {
        let mut last = String::new();
        while let Ok(Some(l)) = errors.next_line().await {
            last = l;
        }
        last
    });
    let frames = task.source.fps * task.source.duration;
    let mut pause = work.pause.subscribe();
    let mut beat = tokio::time::interval(BEAT);
    let (mut done, mut online, mut moved, mut frozen) = (0.0f64, true, Instant::now(), None::<Instant>);
    loop {
        if *pause.borrow_and_update() != frozen.is_some() {
            freeze(&child, frozen.is_none());
            frozen = match frozen {
                Some(since) => {
                    *paused += since.elapsed();
                    moved = Instant::now();
                    None
                }
                None => Some(Instant::now()),
            };
        }
        tokio::select! {
            line = lines.next_line() => {
                let Some(line) = line? else { break };
                if let Some(n) = line.strip_prefix("frame=").and_then(|v| v.trim().parse::<f64>().ok()) && frames > 0.0 {
                    let now = (n / frames).clamp(0.0, 1.0);
                    if now > done {
                        moved = Instant::now();
                    }
                    done = now;
                    work.show(task, Phase::Converting, done as f32);
                }
            }
            _ = pause.changed() => {}
            _ = beat.tick() => {
                match beat_once(client, task, done).await {
                    Ok(true) => online = true,
                    Ok(false) => return Ok(End::Lost),
                    Err(_) => online = false,
                }
                if frozen.is_none() && moved.elapsed() > STALLED {
                    if online { bail!("the conversion got stuck") }
                    return Ok(End::Offline);
                }
            }
        }
    }
    let status = child.wait().await?;
    let error = last_error.await.unwrap_or_default();
    // A connection that dies for good can look to ffmpeg like the end of the film.
    if status.success() && (done >= 0.95 || frames <= 0.0) {
        return Ok(End::Done);
    }
    match beat_once(client, task, done).await {
        Ok(false) => Ok(End::Lost),
        Ok(true) if online => bail!("ffmpeg stopped at {:.0}% ({status}): {error}", done * 100.0),
        _ => Ok(End::Offline),
    }
}

/// Whether the work is still this computer's.
async fn beat_once(client: &ImportClient, task: &Task, progress: f64) -> Result<bool> {
    let body = serde_json::json!({ "progress": progress });
    let resp = client.request(Method::POST, &format!("loans/{}/progress", task.loan)).json(&body).send().await?;
    match resp.status() {
        StatusCode::NOT_FOUND => Ok(false),
        s if s.is_success() => Ok(true),
        s => bail!("HTTP {s}"),
    }
}

async fn claim(client: &ImportClient, pc: &str) -> Result<Option<Task>> {
    let resp = client.request(Method::POST, "loans").json(&serde_json::json!({ "pc": pc })).send().await?;
    if resp.status() == StatusCode::NO_CONTENT {
        return Ok(None);
    }
    Ok(Some(accepted(resp).await?.json().await?))
}

async fn give_back(client: &ImportClient, task: &Task, failed: bool) {
    let req = client
        .request(Method::DELETE, &format!("loans/{}", task.loan))
        .query(&[("failed", failed)])
        .timeout(Duration::from_secs(3));
    if let Err(e) = req.send().await {
        // It goes back to the line by itself in two minutes.
        log::info!("the server didn't hear that the conversion stopped: {}", e.without_url());
    }
}

#[derive(Deserialize)]
struct Received {
    received: u64,
}

/// Sends the copy piece by piece, going on from where the server says after any trouble.
async fn send(client: &ImportClient, task: &Task, file: &Path, work: &Work) -> Result<End> {
    let mut f = tokio::fs::File::open(file).await?;
    let size = f.metadata().await?.len();
    ensure!(size > 0 && task.chunk > 0, "nothing to send");
    let path = format!("loans/{}", task.loan);
    let (mut at, mut mismatches) = (0u64, 0);
    loop {
        work.show(task, Phase::Sending, (at as f64 / size as f64) as f32);
        let (req, last) = if at < size {
            let mut piece = vec![0; task.chunk.min((size - at) as usize)];
            f.seek(std::io::SeekFrom::Start(at)).await?;
            f.read_exact(&mut piece).await?;
            let req = client.request(Method::PUT, &format!("{path}/file")).query(&[("offset", at)]).body(piece);
            (req.timeout(Duration::from_secs(300)), false)
        } else {
            let req = client.request(Method::POST, &format!("{path}/finish")).json(&serde_json::json!({ "size": size }));
            // The server may be copying the file to a slow disk.
            (req.timeout(Duration::from_secs(900)), true)
        };
        // On a slow connection a piece takes longer than the server waits for a sign.
        let mut asked = Box::pin(req.send());
        let mut beat = tokio::time::interval_at(tokio::time::Instant::now() + BEAT, BEAT);
        let resp = loop {
            tokio::select! {
                r = &mut asked => break r,
                _ = beat.tick(), if !last => { let _ = beat_once(client, task, 1.0).await; }
            }
        };
        match resp {
            Ok(r) if r.status() == StatusCode::NOT_FOUND => return Ok(End::Lost),
            Ok(r) if r.status().is_success() && last => return Ok(End::Done),
            Ok(r) if r.status().is_success() => {
                at = r.json::<Received>().await.map_or(at, |r| r.received).min(size);
                continue;
            }
            Ok(r) if r.status().is_server_error() => {}
            Ok(r) if r.status() == StatusCode::CONFLICT => {
                mismatches += 1;
                ensure!(mismatches < 20, "the server and this computer don't agree on what was sent");
            }
            // Refused for what it is: trying again wouldn't change that.
            Ok(r) => {
                accepted(r).await?;
            }
            Err(e) => log::info!("sending a piece failed: {}", e.without_url()),
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
        if let Ok(r) = client.request(Method::GET, &path).send().await {
            if r.status() == StatusCode::NOT_FOUND {
                return Ok(End::Lost);
            }
            if let Ok(r) = r.json::<Received>().await {
                at = r.received.min(size);
            }
        }
    }
}

/// Whether the computer is running on its battery.
pub fn on_battery() -> bool {
    let read = |p: PathBuf| std::fs::read_to_string(p).unwrap_or_default().trim().to_string();
    let supplies: Vec<PathBuf> = std::fs::read_dir("/sys/class/power_supply").into_iter().flatten().flatten().map(|e| e.path()).collect();
    let plugs: Vec<_> = supplies.iter().filter(|p| matches!(read(p.join("type")).as_str(), "Mains" | "USB")).collect();
    !plugs.is_empty() && plugs.iter().all(|p| read(p.join("online")) == "0")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_recipe_keeps_subtitles_and_reconnects_only_over_the_network() {
        let src = Source { text_subtitles: vec![3, 4], interlaced: true, ..Default::default() };
        let line = |input: &str, protocols: &str| {
            arguments(input.into(), protocols, Path::new("/x/a b.mp4"), &src, 1280, 720, 3_000_000)
                .iter()
                .map(|a| a.to_string_lossy().into_owned())
                .collect::<Vec<_>>()
        };
        let a = line("http://s/original", "http,tcp");
        let has = |pair: [&str; 2]| a.windows(2).any(|w| w == pair);
        assert!(has(["-map", "0:3"]) && has(["-map", "0:4"]) && has(["-maxrate", "3000000"]) && has(["-bufsize", "6000000"]));
        assert!(has(["-reconnect", "1"]) && a.iter().all(|s| !s.is_empty()));
        assert!(a.iter().any(|s| s.starts_with("bwdif=")));
        assert_eq!(a.last().unwrap(), "/x/a b.mp4");
        assert!(!line("/x/in.mkv", "file").contains(&"-reconnect".to_string()));
    }

    #[test]
    fn a_task_reads_the_service_format() {
        let t: Task = serde_json::from_str(
            r#"{"loan":"l","job":"j","kind":"720p","title":"A","width":1280,"height":720,"max_bitrate":3000000,"max_size":9,"chunk":8388608,"expires_after":120,
                "source":{"duration":8.0,"width":1920,"height":1080,"fps":24.0,"bitrate":null,"audio_tracks":1,"text_subtitles":[2],"image_subtitles":0,
                          "hdr":false,"dolby_vision_only":false,"interlaced":false,"codec":"h264","pixel_format":"yuv420p","video_duration":null}}"#,
        )
        .unwrap();
        assert_eq!((t.kind, t.source.fps, t.source.text_subtitles), (VersionKind::P720, 24.0, vec![2]));
    }

    #[test]
    fn pausing_wakes_the_worker_only_when_it_changes() {
        let w = Work::new(Default::default(), Taken::default());
        let mut seen = w.pause.subscribe();
        w.set_paused(false);
        assert!(!seen.has_changed().unwrap());
        w.set_paused(true);
        assert!(*seen.borrow_and_update());
    }

    /// Needs an NVIDIA card and ffmpeg.
    #[test]
    #[ignore]
    fn this_card_converts() {
        let dir = std::env::temp_dir().join(run_id().unwrap());
        let card = crate::tokio_rt::runtime().block_on(find_card(&dir)).unwrap();
        println!("{card:?}");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0, "the samples are deleted");
        std::fs::remove_dir(&dir).unwrap();
    }

    /// Does whatever a live server has waiting: `AUTOFLIX_URL` and `AUTOFLIX_TOKEN`.
    #[test]
    #[ignore]
    fn works_for_a_live_server() {
        let var = |k: &str| std::env::var(k).unwrap();
        let client = ImportClient::new(&var("AUTOFLIX_URL"), &var("AUTOFLIX_TOKEN"));
        let dir = std::env::temp_dir().join(run_id().unwrap());
        let speed = crate::tokio_rt::runtime().block_on(work(client, dir.clone(), Work::new(Default::default(), Taken::default()))).unwrap();
        println!("speed {speed:?}");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0, "no copy is left behind");
        std::fs::remove_dir(&dir).unwrap();
    }
}
