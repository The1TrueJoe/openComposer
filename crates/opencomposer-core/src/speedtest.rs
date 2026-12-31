//! Speed tests (Network › Speed test, the `speed_test` tool): how well this computer reaches the
//! site's controller, and how fast the internet is from here, with a short history per site.
//!
//! To the controller: latency is timed TCP connects to Director's port over the site's route
//! (closed at once, nothing sent). Throughput runs two read-only commands over openComposer's own
//! SSH login from the takeover, `head -c N /dev/zero` down and `wc -c` up, so nothing is
//! installed or written on the controller. Without that login only latency is measured.
//!
//! The internet: HTTP downloads and uploads against the public endpoint chosen in Settings, which
//! needs no account.
//!
//! What it is not: a benchmark of the controller. SSH encryption on an older controller's CPU can
//! be the limit, so its throughput is a floor for the network.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use c4_takeover::ssh::{self, ShellEvent};
use chrono::{DateTime, Utc};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::time::Instant;

use crate::config::SpeedTestConfig;
use crate::state::{App, AppError, AppResult};

/// Runs kept per site, newest first.
const HISTORY: usize = 30;
/// Connects timed for latency.
const PINGS: u32 = 10;
/// What goes each way over SSH, unless the time runs out first.
const SSH_DOWN: u64 = 16 * 1024 * 1024;
const SSH_UP: u64 = 8 * 1024 * 1024;
/// How long each direction may take.
const LEG: Duration = Duration::from_secs(10);
/// HTTP transfers in parallel: one stream rarely fills a fast line.
const STREAMS: usize = 4;
/// The first part of a transfer is TCP getting up to speed; it isn't counted.
const WARMUP: f64 = 1.0;
const DOWN_CHUNK: u64 = 25_000_000;
const UP_CHUNK: usize = 2_000_000;

#[derive(Clone, Copy, Debug, Default, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Target {
    Controller,
    Internet,
    #[default]
    Both,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct SpeedTestArgs {
    /// Director id, name or host whose controller to test and whose history to keep the result
    /// in. Omit for the active one; the internet test runs without one.
    #[serde(default)]
    pub director: Option<String>,
    /// `controller` (this computer to the controller), `internet` (from this computer, against
    /// the endpoint chosen in Settings) or `both` (default).
    #[serde(default)]
    pub target: Target,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct HistoryArgs {
    #[serde(default)]
    pub director: Option<String>,
}

/// Round trips, in milliseconds.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Latency {
    pub sent: u32,
    pub answered: u32,
    pub min_ms: f64,
    pub median_ms: f64,
    pub max_ms: f64,
    /// The mean change from one round trip to the next.
    pub jitter_ms: f64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Throughput {
    pub bytes: u64,
    pub seconds: f64,
    /// Megabits a second.
    pub mbps: f64,
}

/// One test, as the history keeps it.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Run {
    pub at: DateTime<Utc>,
    /// `controller` or `internet`.
    pub kind: String,
    /// What was measured against: the controller's name and address, or the endpoint's host.
    pub against: String,
    /// How: "TCP connects to 5021, SSH (openComposer's key)", "HTTPS".
    pub over: String,
    pub latency: Option<Latency>,
    pub download: Option<Throughput>,
    pub upload: Option<Throughput>,
    /// What wasn't measured and why, in plain words.
    #[serde(default)]
    pub notes: Vec<String>,
}

/// Where the internet test goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Endpoint {
    pub name: String,
    /// A file to fetch; `{bytes}` is replaced by the size asked for.
    pub download: String,
    pub upload: Option<String>,
    /// A tiny request for latency; the download's headers when absent.
    pub ping: Option<String>,
}

/// The presets Settings offers: public, no account, and answering from many places.
pub const PRESETS: &[(&str, &str)] = &[
    ("cloudflare", "Cloudflare (speed.cloudflare.com): download and upload"),
    ("ovh", "OVH (proof.ovh.net): download only"),
    ("custom", "Your own URLs"),
];

pub fn endpoint(c: &SpeedTestConfig) -> Result<Endpoint, String> {
    match c.endpoint.as_str() {
        "ovh" => Ok(Endpoint {
            name: "proof.ovh.net".into(),
            download: "https://proof.ovh.net/files/100Mb.dat".into(),
            upload: None,
            ping: None,
        }),
        "custom" => {
            let url = |s: &str, what: &str| -> Result<Option<String>, String> {
                let s = s.trim();
                if s.is_empty() {
                    return Ok(None);
                }
                if !(s.starts_with("https://") || s.starts_with("http://")) {
                    return Err(format!("the speed test's {what} URL should start with https:// (Settings › Speed test)"));
                }
                Ok(Some(s.to_string()))
            };
            let download = url(&c.download_url, "download")?
                .ok_or("no download URL is set for the speed test: add one in Settings › Speed test")?;
            Ok(Endpoint { name: host_of(&download), download, upload: url(&c.upload_url, "upload")?, ping: None })
        }
        // `cloudflare`, and anything a newer build wrote that this one doesn't know.
        _ => Ok(Endpoint {
            name: "speed.cloudflare.com".into(),
            download: "https://speed.cloudflare.com/__down?bytes={bytes}".into(),
            upload: Some("https://speed.cloudflare.com/__up".into()),
            ping: Some("https://speed.cloudflare.com/__down?bytes=0".into()),
        }),
    }
}

/// `https://a.example:8443/x` → `a.example`.
fn host_of(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let host = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    let host = host.rsplit_once('@').map_or(host, |(_, h)| h);
    c4_soap::soap::split_addr(host, 0).0
}

/// Latency from round trips in ms; `None` when nothing answered.
pub fn latency(ms: &[f64], sent: u32) -> Option<Latency> {
    if ms.is_empty() {
        return None;
    }
    let mut sorted = ms.to_vec();
    sorted.sort_by(f64::total_cmp);
    let n = sorted.len();
    let median = if n % 2 == 1 { sorted[n / 2] } else { (sorted[n / 2 - 1] + sorted[n / 2]) / 2.0 };
    let jitter = if ms.len() > 1 {
        ms.windows(2).map(|w| (w[1] - w[0]).abs()).sum::<f64>() / (ms.len() - 1) as f64
    } else {
        0.0
    };
    Some(Latency {
        sent,
        answered: n as u32,
        min_ms: round(sorted[0], 2),
        median_ms: round(median, 2),
        max_ms: round(sorted[n - 1], 2),
        jitter_ms: round(jitter, 2),
    })
}

pub fn throughput(bytes: u64, seconds: f64) -> Throughput {
    let mbps = if seconds > 0.0 { bytes as f64 * 8.0 / seconds / 1e6 } else { 0.0 };
    Throughput { bytes, seconds: round(seconds, 2), mbps: round(mbps, 1) }
}

/// The rate after the warm-up, from `(seconds, bytes so far)` samples. A transfer too short to
/// leave a warm-up behind is counted whole.
pub fn steady(samples: &[(f64, u64)], warmup: f64) -> Option<Throughput> {
    let last = *samples.last()?;
    if last.1 == 0 {
        return None;
    }
    let from = samples.iter().find(|s| s.0 >= warmup).copied().unwrap_or((0.0, 0));
    if last.0 - from.0 < 0.5 {
        return Some(throughput(last.1, last.0));
    }
    Some(throughput(last.1 - from.1, last.0 - from.0))
}

fn round(v: f64, places: i32) -> f64 {
    let f = 10f64.powi(places);
    (v * f).round() / f
}

/// The commands the controller runs: read-only by the shell tool's own rules.
fn down_cmd(bytes: u64) -> String {
    format!("head -c {bytes} /dev/zero")
}
const UP_CMD: &str = "wc -c";

/// Run the test(s) and keep them in the site's history. Read-only.
pub async fn speed_test(app: &Arc<App>, a: SpeedTestArgs) -> AppResult<Value> {
    let saved = app.resolve_director(a.director.as_deref());
    let mut runs = vec![];
    if a.target != Target::Internet {
        let saved = saved.as_ref().map_err(|e| AppError::Other(e.to_string()))?;
        runs.push(controller(app, saved).await?);
    }
    if a.target != Target::Controller {
        let ep = endpoint(&app.config().speed_test).map_err(AppError::Other)?;
        runs.push(internet(app, &ep).await);
    }
    let key = saved.as_ref().map(|s| s.id.clone()).unwrap_or_default();
    let history = remember(app, &key, &runs);
    Ok(json!({ "runs": runs, "history": history }))
}

/// What earlier tests on this site found, newest first.
pub fn history(app: &Arc<App>, a: HistoryArgs) -> AppResult<Value> {
    let key = app.resolve_director(a.director.as_deref()).map(|s| s.id).unwrap_or_default();
    let ep = endpoint(&app.config().speed_test);
    Ok(json!({
        "history": load(&file(app, &key)),
        "endpoint": ep.as_ref().map(|e| e.name.clone()).ok(),
        "endpoint_error": ep.err(),
    }))
}

#[derive(Debug, Deserialize)]
pub struct SettingsArgs {
    pub endpoint: String,
    #[serde(default)]
    pub download_url: Option<String>,
    #[serde(default)]
    pub upload_url: Option<String>,
}

/// Choose the internet test's endpoint (Settings › Speed test).
pub fn settings(app: &Arc<App>, a: SettingsArgs) -> AppResult<Value> {
    if !PRESETS.iter().any(|(id, _)| *id == a.endpoint) {
        return Err(AppError::Other(format!("“{}” isn't a speed test endpoint", a.endpoint)));
    }
    let mut next = app.config().speed_test;
    next.endpoint = a.endpoint;
    if let Some(u) = a.download_url {
        next.download_url = u.trim().to_string();
    }
    if let Some(u) = a.upload_url {
        next.upload_url = u.trim().to_string();
    }
    endpoint(&next).map_err(AppError::Other)?;
    app.update_config(|c| c.speed_test = next.clone())?;
    Ok(json!({ "speed_test": next }))
}

fn file(app: &App, key: &str) -> PathBuf {
    let safe: String = key.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect();
    let name = if safe.is_empty() { "no-site".to_string() } else { safe };
    app.paths.data.join("speedtests").join(format!("{name}.json"))
}

fn load(path: &PathBuf) -> Vec<Run> {
    std::fs::read(path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn remember(app: &App, key: &str, runs: &[Run]) -> Vec<Run> {
    let path = file(app, key);
    let mut all: Vec<Run> = runs.iter().rev().cloned().collect();
    all.extend(load(&path));
    all.truncate(HISTORY);
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(bytes) = serde_json::to_vec_pretty(&all) {
        let _ = std::fs::write(&path, bytes);
    }
    all
}

async fn controller(app: &Arc<App>, saved: &c4_site::Site) -> AppResult<Run> {
    let (host, port) = c4_soap::soap::split_addr(&saved.host, 5021);
    let route = crate::state::route_of(saved)?;
    let mut ms = vec![];
    for i in 0..PINGS {
        if i > 0 {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let t = Instant::now();
        if let Ok(Ok(stream)) = tokio::time::timeout(Duration::from_secs(2), route.connect(&host, port)).await {
            ms.push(t.elapsed().as_secs_f64() * 1000.0);
            drop(stream);
        }
    }
    let mut notes = vec![];
    let lat = latency(&ms, PINGS);
    if lat.is_none() {
        notes.push(format!("Director's port {port} on {host} didn't answer from here, so nothing more was tried."));
    }
    let mut over = format!("TCP connects to port {port}");
    let (mut download, mut upload) = (None, None);
    if lat.is_some() {
        let ssh_host = crate::files::ssh_host(saved);
        match crate::takeover::key_login_recent(app, &ssh_host).await {
            Ok(login) => {
                over.push_str(", SSH with openComposer's key");
                match ssh_down(&login, SSH_DOWN).await {
                    Ok(t) => download = Some(t),
                    Err(e) => notes.push(format!("Download over SSH failed: {e}")),
                }
                match ssh_up(&login, SSH_UP).await {
                    Ok(t) => upload = Some(t),
                    Err(e) => notes.push(format!("Upload over SSH failed: {e}")),
                }
            }
            Err(_) => notes.push(
                "Throughput needs openComposer's SSH login on this controller (Connect › Set up access), so only latency was measured."
                    .into(),
            ),
        }
    }
    Ok(Run {
        at: Utc::now(),
        kind: "controller".into(),
        against: format!("{} ({host})", saved.name),
        over,
        latency: lat,
        download,
        upload,
        notes,
    })
}

/// Read `bytes` of zeros from the controller, timed from the first byte to the last.
async fn ssh_down(login: &ssh::Ssh, bytes: u64) -> Result<Throughput, String> {
    let (mut reader, writer) = login.open_stream(&down_cmd(bytes)).await.map_err(|e| e.to_string())?;
    let deadline = Instant::now() + LEG;
    let (mut got, mut first) = (0u64, None::<(Instant, u64)>);
    loop {
        match tokio::time::timeout_at(deadline, reader.next()).await {
            Ok(Some(ShellEvent::Output(b))) => {
                if first.is_none() {
                    first = Some((Instant::now(), b.len() as u64));
                }
                got += b.len() as u64;
            }
            Ok(Some(ShellEvent::Exit(_))) => {}
            Ok(None) | Err(_) => break,
        }
    }
    let end = Instant::now();
    writer.close().await;
    let Some((start, head)) = first else { return Err("the controller sent nothing".into()) };
    if got < 1024 * 1024 && got < bytes {
        return Err("the controller's `head` didn't send the data (it may not take -c)".into());
    }
    Ok(throughput(got - head, (end - start).as_secs_f64()))
}

/// Send `bytes` to `wc -c` on the controller, timed until it has counted them.
async fn ssh_up(login: &ssh::Ssh, bytes: u64) -> Result<Throughput, String> {
    let (mut reader, writer) = login.open_stream(UP_CMD).await.map_err(|e| e.to_string())?;
    let chunk = vec![0u8; 32 * 1024];
    let start = Instant::now();
    let deadline = start + LEG;
    let mut sent = 0u64;
    while sent < bytes && Instant::now() < deadline {
        let n = (bytes - sent).min(chunk.len() as u64) as usize;
        if let Err(e) = writer.send(&chunk[..n]).await {
            writer.close().await;
            return Err(e.to_string());
        }
        sent += n as u64;
    }
    let eof = writer.eof().await;
    let mut said = Vec::new();
    let mut end = None;
    if eof.is_ok() {
        let wait = Instant::now() + Duration::from_secs(10);
        loop {
            match tokio::time::timeout_at(wait, reader.next()).await {
                Ok(Some(ShellEvent::Output(b))) => {
                    end.get_or_insert_with(Instant::now);
                    said.extend(b);
                }
                Ok(Some(ShellEvent::Exit(_))) => {}
                Ok(None) | Err(_) => break,
            }
        }
    }
    writer.close().await;
    eof.map_err(|e| e.to_string())?;
    let counted: u64 = String::from_utf8_lossy(&said)
        .trim()
        .parse()
        .map_err(|_| "the controller didn't say how much it received".to_string())?;
    let end = end.unwrap_or_else(Instant::now);
    Ok(throughput(counted.min(sent), (end - start).as_secs_f64()))
}

async fn internet(app: &Arc<App>, ep: &Endpoint) -> Run {
    let http = app.http.clone();
    let mut notes = vec![];
    // Latency: the first request also pays for DNS and TLS, so it isn't counted.
    let mut ms = vec![];
    for i in 0..9 {
        let t = Instant::now();
        let req = match &ep.ping {
            Some(u) => http.get(u),
            None => http.head(ep.download.replace("{bytes}", "0")),
        };
        if let Ok(Ok(r)) = tokio::time::timeout(Duration::from_secs(5), req.timeout(Duration::from_secs(5)).send()).await {
            if r.status().is_success() && i > 0 {
                ms.push(t.elapsed().as_secs_f64() * 1000.0);
            }
            let _ = r.bytes().await;
        }
    }
    let lat = latency(&ms, 8);
    if lat.is_none() {
        notes.push(format!("{} didn't answer from here.", ep.name));
        return Run {
            at: Utc::now(),
            kind: "internet".into(),
            against: ep.name.clone(),
            over: "HTTPS".into(),
            latency: None,
            download: None,
            upload: None,
            notes,
        };
    }
    let download = http_down(&http, &ep.download).await;
    if download.is_none() {
        notes.push(format!("The download from {} didn't start.", ep.name));
    }
    let upload = match &ep.upload {
        Some(u) => {
            let t = http_up(&http, u).await;
            if t.is_none() {
                notes.push(format!("The upload to {} didn't go through.", ep.name));
            }
            t
        }
        None => {
            notes.push(format!("{} takes downloads only, so upload wasn't measured.", ep.name));
            None
        }
    };
    Run {
        at: Utc::now(),
        kind: "internet".into(),
        against: ep.name.clone(),
        over: if ep.download.starts_with("https://") { "HTTPS".into() } else { "HTTP".into() },
        latency: lat,
        download,
        upload,
        notes,
    }
}

/// Bytes moved so far, sampled every quarter second until the leg ends.
async fn sample(count: Arc<AtomicU64>, start: Instant) -> Vec<(f64, u64)> {
    let mut out = vec![];
    let mut tick = tokio::time::interval(Duration::from_millis(250));
    while Instant::now() < start + LEG {
        tick.tick().await;
        out.push(((Instant::now() - start).as_secs_f64(), count.load(Ordering::Relaxed)));
    }
    out
}

async fn http_down(http: &reqwest::Client, url: &str) -> Option<Throughput> {
    let url = url.replace("{bytes}", &DOWN_CHUNK.to_string());
    let count = Arc::new(AtomicU64::new(0));
    let start = Instant::now();
    let deadline = start + LEG;
    let mut workers = vec![];
    for _ in 0..STREAMS {
        let (http, url, count) = (http.clone(), url.clone(), count.clone());
        workers.push(tokio::spawn(async move {
            while Instant::now() < deadline {
                let Ok(Ok(mut r)) = tokio::time::timeout_at(deadline, http.get(&url).timeout(LEG + Duration::from_secs(5)).send()).await else { return };
                if !r.status().is_success() {
                    return;
                }
                while let Ok(Ok(Some(b))) = tokio::time::timeout_at(deadline, r.chunk()).await {
                    count.fetch_add(b.len() as u64, Ordering::Relaxed);
                }
            }
        }));
    }
    let samples = sample(count, start).await;
    for w in workers {
        w.abort();
    }
    steady(&samples, WARMUP)
}

async fn http_up(http: &reqwest::Client, url: &str) -> Option<Throughput> {
    let body = vec![0u8; UP_CHUNK];
    let count = Arc::new(AtomicU64::new(0));
    let start = Instant::now();
    let deadline = start + LEG;
    let mut workers = vec![];
    for _ in 0..STREAMS {
        let (http, url, count, body) = (http.clone(), url.to_string(), count.clone(), body.clone());
        workers.push(tokio::spawn(async move {
            while Instant::now() < deadline {
                let send = http.post(&url).header("content-type", "application/octet-stream").body(body.clone()).timeout(LEG).send();
                match tokio::time::timeout_at(deadline, send).await {
                    Ok(Ok(r)) if r.status().is_success() => {
                        count.fetch_add(body.len() as u64, Ordering::Relaxed);
                    }
                    _ => return,
                }
            }
        }));
    }
    let samples = sample(count, start).await;
    for w in workers {
        w.abort();
    }
    // Uploads are counted a chunk at a time, so the whole leg is the fairer window.
    steady(&samples, 0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn latency_numbers() {
        let l = latency(&[3.0, 1.0, 2.0, 10.0], 5).unwrap();
        assert_eq!((l.sent, l.answered), (5, 4));
        assert_eq!((l.min_ms, l.median_ms, l.max_ms), (1.0, 2.5, 10.0));
        // |1-3| + |2-1| + |10-2| = 11, over 3 steps.
        assert_eq!(l.jitter_ms, 3.67);
        assert!(latency(&[], 10).is_none());
        assert_eq!(latency(&[4.0], 1).unwrap().jitter_ms, 0.0);
    }

    #[test]
    fn throughput_in_megabits() {
        assert_eq!(throughput(12_500_000, 1.0).mbps, 100.0);
        assert_eq!(throughput(1, 0.0).mbps, 0.0);
    }

    #[test]
    fn steady_rate_leaves_out_the_warmup() {
        // 1 MB in the first second, then 10 MB/s.
        let s = [(0.5, 500_000), (1.0, 1_000_000), (2.0, 11_000_000), (3.0, 21_000_000)];
        let t = steady(&s, 1.0).unwrap();
        assert_eq!((t.bytes, t.seconds, t.mbps), (20_000_000, 2.0, 80.0));
        // Too short to drop anything: counted whole.
        assert_eq!(steady(&[(0.25, 0), (0.5, 1_000_000)], 1.0).unwrap().mbps, 16.0);
        assert!(steady(&[(1.0, 0)], 1.0).is_none());
        assert!(steady(&[], 1.0).is_none());
    }

    #[test]
    fn controller_commands_are_read_only() {
        assert!(c4_files::command::read_only(&down_cmd(SSH_DOWN)));
        assert!(c4_files::command::read_only(UP_CMD));
    }

    #[test]
    fn endpoints() {
        let cf = endpoint(&SpeedTestConfig::default()).unwrap();
        assert_eq!(cf.name, "speed.cloudflare.com");
        assert!(cf.upload.is_some());
        let ovh = endpoint(&SpeedTestConfig { endpoint: "ovh".into(), ..Default::default() }).unwrap();
        assert!(ovh.upload.is_none());
        let none = SpeedTestConfig { endpoint: "custom".into(), ..Default::default() };
        assert!(endpoint(&none).unwrap_err().contains("Settings"));
        let bad = SpeedTestConfig { endpoint: "custom".into(), download_url: "ftp://x/y".into(), ..Default::default() };
        assert!(endpoint(&bad).is_err());
        let own = SpeedTestConfig {
            endpoint: "custom".into(),
            download_url: " https://user@files.example.net:8443/big.bin ".into(),
            upload_url: String::new(),
        };
        let e = endpoint(&own).unwrap();
        assert_eq!((e.name.as_str(), e.upload), ("files.example.net", None));
        for (id, _) in PRESETS {
            if *id != "custom" {
                assert!(endpoint(&SpeedTestConfig { endpoint: (*id).into(), ..Default::default() }).is_ok());
            }
        }
    }
}
