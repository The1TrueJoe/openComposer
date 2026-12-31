//! The Cameras page: every camera in the project with a live picture, and a check that says
//! whether a camera that shows nothing has a bad driver, a bad address, a bad login or is
//! itself at fault. Read-only: nothing here changes a camera, its proxy or its driver.
//!
//! Pictures come from this computer, through openComposer, never straight from the window: the
//! window gets a path under `/cam/<token>/` on openComposer's local server (the MCP port; the
//! browser UI's own server on opencomposer-server) and openComposer asks the camera with its
//! login. So a login never reaches the page, and self-signed camera certificates are no problem.
//!
//! - `snapshot`: one JPEG per request; the page polls it.
//! - `mjpeg`: the camera's `multipart/x-mixed-replace` answer, passed through as it comes.
//! - `video`: RTSP, read here with `retina` (H.264 and H.265, over TCP), its frames put into
//!   fragmented MP4 ([`crate::fmp4`]) and sent over a WebSocket for the page's Media Source.
//!   Nothing is decoded or re-encoded here, so whether a codec plays is the webview's call: the
//!   first message names the codec and the page asks `MediaSource.isTypeSupported`.
//!
//! Logins, in order: one typed in this run (kept in memory only), one the person chose to save
//! (the OS keyring, one entry per camera; `camera-logins.json` in the data folder lists which
//! cameras have one, without the secrets), else the driver's camera settings. None is logged:
//! [`Login`] hides its password from `Debug` and URLs in errors are masked.

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use axum::Router;
use axum::body::Body;
use axum::extract::ws::rejection::WebSocketUpgradeRejection;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::Path;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use c4_ops::agents::mask_url_credentials;
use futures_util::{SinkExt, StreamExt};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::cameras::{self, CameraStreamArgs, Found, Login, Stream};
use crate::state::{App, AppError, AppResult};

// ---- logins -------------------------------------------------------------------------------

const KEYRING_SERVICE: &str = "openComposer";

fn login_key(director: &str, device: u32) -> String {
    format!("{director}/{device}")
}

/// Logins typed in this run, and saved ones already read from the keyring (read once, so the
/// OS doesn't ask for keychain access on every picture).
fn typed() -> &'static Mutex<HashMap<String, Login>> {
    static M: OnceLock<Mutex<HashMap<String, Login>>> = OnceLock::new();
    M.get_or_init(Default::default)
}

fn saved_cache() -> &'static Mutex<HashMap<String, Option<Login>>> {
    static M: OnceLock<Mutex<HashMap<String, Option<Login>>>> = OnceLock::new();
    M.get_or_init(Default::default)
}

fn index_path(app: &App) -> std::path::PathBuf {
    app.paths.data.join("camera-logins.json")
}

/// The cameras with a saved login, as `director/device`. No secrets in it.
fn saved_index(app: &App) -> BTreeSet<String> {
    std::fs::read(index_path(app)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn write_index(app: &App, keys: &BTreeSet<String>) -> AppResult<()> {
    let body = serde_json::to_vec_pretty(keys).map_err(|e| AppError::Other(e.to_string()))?;
    std::fs::write(index_path(app), body).map_err(|e| AppError::Other(format!("Couldn't write the list of saved camera logins: {e}")))
}

#[derive(Serialize, Deserialize)]
struct StoredLogin {
    username: String,
    password: String,
}

fn entry(key: &str) -> Result<keyring::Entry, String> {
    keyring::Entry::new(KEYRING_SERVICE, &format!("camera-login:{key}")).map_err(keyring_sentence)
}

fn keyring_sentence(e: keyring::Error) -> String {
    format!("The system keyring didn't answer ({e}). The login works for this run but isn't saved.")
}

/// A saved login, read from the keyring off the async threads (macOS may ask the person first).
async fn read_saved(key: String, digest: bool) -> Option<Login> {
    if let Some(hit) = saved_cache().lock().unwrap().get(&key) {
        return hit.clone();
    }
    let k = key.clone();
    let found = tokio::task::spawn_blocking(move || {
        let raw = entry(&k).ok()?.get_password().ok()?;
        let s: StoredLogin = serde_json::from_str(&raw).ok()?;
        Some(Login { username: s.username, password: s.password, digest })
    })
    .await
    .ok()
    .flatten();
    saved_cache().lock().unwrap().insert(key, found.clone());
    found
}

/// Where a camera's login comes from, for the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LoginSource {
    Typed,
    Saved,
    Driver,
    None,
}

/// The login to use for a camera, and where it came from.
pub(crate) async fn login_for(app: &App, f: &Found) -> Option<(Login, LoginSource)> {
    let key = login_key(&f.director, f.device);
    let digest = f.props.get("authentication_type").eq_ignore_ascii_case("digest");
    if let Some(l) = typed().lock().unwrap().get(&key).cloned() {
        return Some((Login { digest, ..l }, LoginSource::Typed));
    }
    if saved_index(app).contains(&key) {
        if let Some(l) = read_saved(key, digest).await {
            return Some((l, LoginSource::Saved));
        }
    }
    cameras::driver_login(&f.props).map(|l| (l, LoginSource::Driver))
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct CameraLoginArgs {
    #[serde(default)]
    pub director: Option<String>,
    /// The camera device, or its camera proxy.
    pub id: u32,
    pub username: String,
    pub password: String,
    /// Keep it in the OS keyring for later runs. Otherwise it lasts until openComposer quits.
    #[serde(default)]
    pub save: bool,
}

/// Use this login for a camera from now on (this run, or saved when asked). Nothing is sent to
/// the camera's driver or Director: the camera's own settings stay as they are.
pub async fn camera_login(app: &Arc<App>, a: CameraLoginArgs) -> AppResult<Value> {
    if a.username.trim().is_empty() {
        return Err(AppError::Other("Enter the camera's username.".into()));
    }
    if [&a.username, &a.password].iter().any(|v| v.contains(['\r', '\n']) || v.len() > 256) {
        return Err(AppError::Other("A username or password is one line of at most 256 characters.".into()));
    }
    let s = app.session(a.director.as_deref()).await?;
    let snap = s.snapshot(false).await?;
    let (_, device) = cameras::camera_proxy(&snap.project, a.id).ok_or_else(|| AppError::Other(format!("item {} isn't a camera", a.id)))?;
    let key = login_key(&s.id, device);
    let login = Login { username: a.username.trim().to_string(), password: a.password, digest: false };
    typed().lock().unwrap().insert(key.clone(), login.clone());
    let mut saved = false;
    let mut warning = None;
    if a.save {
        let (k, l) = (key.clone(), login.clone());
        let r = tokio::task::spawn_blocking(move || -> Result<(), String> {
            let body = serde_json::to_string(&StoredLogin { username: l.username, password: l.password }).map_err(|e| e.to_string())?;
            entry(&k)?.set_password(&body).map_err(keyring_sentence)
        })
        .await
        .map_err(|e| AppError::Other(e.to_string()))?;
        match r {
            Ok(()) => {
                let mut idx = saved_index(app);
                idx.insert(key.clone());
                write_index(app, &idx)?;
                saved_cache().lock().unwrap().insert(key, Some(login));
                saved = true;
            }
            Err(e) => warning = Some(e),
        }
    }
    Ok(json!({ "status": "ok", "saved": saved, "warning": warning }))
}

/// Forget a camera's typed and saved login; the driver's comes back into use.
pub async fn camera_forget_login(app: &Arc<App>, a: crate::actions::ItemArgs) -> AppResult<Value> {
    let s = app.session(a.director.as_deref()).await?;
    let snap = s.snapshot(false).await?;
    let (_, device) = cameras::camera_proxy(&snap.project, a.id).ok_or_else(|| AppError::Other(format!("item {} isn't a camera", a.id)))?;
    let key = login_key(&s.id, device);
    typed().lock().unwrap().remove(&key);
    saved_cache().lock().unwrap().remove(&key);
    let mut idx = saved_index(app);
    if idx.remove(&key) {
        write_index(app, &idx)?;
        let k = key.clone();
        // A keyring that can't be reached keeps nothing we would use: the index no longer names it.
        let _ = tokio::task::spawn_blocking(move || entry(&k).and_then(|e| e.delete_credential().map_err(keyring_sentence))).await;
    }
    Ok(json!({ "status": "ok" }))
}

// ---- the list -----------------------------------------------------------------------------

/// Every camera in the project: name, room, driver, the settings its camera proxy holds and
/// what its driver offers, and where its login would come from. Cameras whose proxy doesn't
/// answer are listed with the error.
pub async fn cameras(app: &Arc<App>, a: crate::actions::DirectorArg) -> AppResult<Value> {
    let s = app.session(a.director.as_deref()).await?;
    let snap = s.snapshot(false).await?;
    let p = &snap.project;
    let mut found: Vec<(u32, u32)> = p
        .devices_running(c4_ops::camera::CAMERA_PROXY)
        .map(|i| (i.id, i.parent.filter(|d| p.item(*d).is_some()).unwrap_or(i.id)))
        .collect();
    found.sort_by_key(|(_, d)| (p.room_of(*d).map(|r| r.name.to_lowercase()), p.name_of(*d).to_lowercase()));
    let saved = saved_index(app);
    let typed: BTreeSet<String> = typed().lock().unwrap().keys().cloned().collect();
    let s2 = s.clone();
    // A few at a time: each is one read on the camera's proxy.
    let reads: Vec<(u32, u32, AppResult<cameras::Props>)> = futures_util::stream::iter(found)
        .map(|(proxy, device)| {
            let s = s2.clone();
            async move { (proxy, device, cameras::props(&s, proxy).await) }
        })
        .buffered(6)
        .collect()
        .await;
    let mut out = Vec::new();
    for (proxy, device, props) in reads {
        let key = login_key(&s.id, device);
        let caps = cameras::caps_of(&s, proxy, device).await.unwrap_or_default();
        let mut v = match &props {
            Ok(pr) => cameras::view(proxy, device, pr, &caps),
            Err(e) => json!({ "proxy": proxy, "device": device, "error": e.to_string() }),
        };
        let login = if typed.contains(&key) {
            LoginSource::Typed
        } else if saved.contains(&key) {
            LoginSource::Saved
        } else if props.as_ref().ok().and_then(cameras::driver_login).is_some() {
            LoginSource::Driver
        } else {
            LoginSource::None
        };
        if let Some(m) = v.as_object_mut() {
            m.insert("name".into(), json!(p.name_of(device)));
            m.insert("room".into(), json!(p.room_of(device).map(|r| r.name.clone())));
            m.insert("driver".into(), json!(p.item(device).and_then(|i| i.driver.clone())));
            m.insert("login".into(), json!(login));
            m.insert("saved_login".into(), json!(saved.contains(&key)));
        }
        out.push(v);
    }
    Ok(json!({ "cameras": out }))
}

// ---- live sources -------------------------------------------------------------------------

struct Live {
    url: String,
    login: Option<Login>,
    stream: Stream,
    used: Instant,
}

/// Open live views by token. A token is 192 random bits and names one camera stream; it is
/// the only way to the picture, so it is never logged either.
fn live() -> &'static Mutex<HashMap<String, Live>> {
    static M: OnceLock<Mutex<HashMap<String, Live>>> = OnceLock::new();
    M.get_or_init(Default::default)
}

const MAX_LIVE: usize = 48;
const IDLE: Duration = Duration::from_secs(30 * 60);

fn take_live(token: &str, want: Stream) -> Option<(String, Option<Login>)> {
    let mut m = live().lock().unwrap();
    let l = m.get_mut(token).filter(|l| l.stream == want)?;
    l.used = Instant::now();
    Some((l.url.clone(), l.login.clone()))
}

/// Start a live view of a camera's stream: openComposer asks the driver for the stream's URL
/// and keeps it, with the login, behind a token. The answer has the path to load (relative to
/// openComposer's local server), the masked URL to show and where the login came from.
pub async fn camera_live(app: &Arc<App>, a: CameraStreamArgs) -> AppResult<Value> {
    let f = cameras::find_stream(app, a).await?;
    let login = login_for(app, &f).await;
    let token = crate::config::new_token();
    let kind = f.stream.name();
    {
        let mut m = live().lock().unwrap();
        m.retain(|_, l| l.used.elapsed() < IDLE);
        while m.len() >= MAX_LIVE {
            let Some(oldest) = m.iter().min_by_key(|(_, l)| l.used).map(|(k, _)| k.clone()) else { break };
            m.remove(&oldest);
        }
        m.insert(token.clone(), Live { url: f.url.clone(), login: login.as_ref().map(|(l, _)| l.clone()), stream: f.stream, used: Instant::now() });
    }
    Ok(json!({
        "token": token,
        "path": format!("cam/{token}/{kind}"),
        "port": crate::mcp_status::status().port,
        "stream": kind,
        "width": f.width, "height": f.height, "fps": f.fps,
        "shown": mask_url_credentials(&f.url),
        "login": login.map(|(_, s)| s).unwrap_or(LoginSource::None),
    }))
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct LiveStopArgs {
    pub token: String,
}

/// End a live view: its token stops working (an open stream ends with its connection).
pub fn camera_live_stop(a: LiveStopArgs) -> Value {
    live().lock().unwrap().remove(&a.token);
    json!({ "status": "ok" })
}

/// `/cam/<token>/snapshot|mjpeg|video`. The token is the gate (an `<img>` can't send a bearer
/// token).
pub fn router() -> Router {
    Router::new().route("/cam/{token}/video", get(video)).route("/cam/{token}/{kind}", get(serve))
}

/// The same under `/sites/<site>/`, for the browser UI's site pages, whose URLs are relative.
/// Only for that server: the MCP port names its sites `/sites/{id}`, and one path segment can't
/// have two parameter names.
pub fn site_router() -> Router {
    Router::new().route("/sites/{site}/cam/{token}/video", get(video_site)).route("/sites/{site}/cam/{token}/{kind}", get(serve_site))
}

async fn serve_site(Path((_site, token, kind)): Path<(String, String, String)>) -> Response {
    serve_kind(token, kind).await
}

async fn serve(Path((token, kind)): Path<(String, String)>) -> Response {
    serve_kind(token, kind).await
}

async fn video_site(Path((_site, token)): Path<(String, String)>, ws: Result<WebSocketUpgrade, WebSocketUpgradeRejection>) -> Response {
    video_kind(token, ws)
}

async fn video(Path(token): Path<String>, ws: Result<WebSocketUpgrade, WebSocketUpgradeRejection>) -> Response {
    video_kind(token, ws)
}

fn video_kind(token: String, ws: Result<WebSocketUpgrade, WebSocketUpgradeRejection>) -> Response {
    let Some((url, login)) = take_live(&token, Stream::Video) else {
        return plain(StatusCode::NOT_FOUND, "This live view has ended. Open the camera again.".into());
    };
    match ws {
        Ok(ws) => ws.on_upgrade(move |socket| video_socket(socket, url, login)),
        Err(_) => plain(StatusCode::BAD_REQUEST, "The video stream is a WebSocket.".into()),
    }
}

fn plain(status: StatusCode, text: String) -> Response {
    let mut r = (status, text).into_response();
    cors(&mut r);
    r
}

/// The app's page is on another origin than this server (`tauri://`, `http://tauri.localhost`);
/// the token, not the origin, decides who may look.
fn cors(r: &mut Response) {
    r.headers_mut().insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, HeaderValue::from_static("*"));
    r.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
}

async fn serve_kind(token: String, kind: String) -> Response {
    let stream = match Stream::parse(&kind) {
        Ok(s @ (Stream::Snapshot | Stream::Mjpeg)) => s,
        _ => return plain(StatusCode::NOT_FOUND, "no such stream".into()),
    };
    let Some((url, login)) = take_live(&token, stream) else {
        return plain(StatusCode::NOT_FOUND, "This live view has ended. Open the camera again.".into());
    };
    match stream {
        Stream::Snapshot => match cameras::fetch_image(&url, login.as_ref()).await {
            Ok(img) => {
                let mut r = ([(header::CONTENT_TYPE, img.kind)], img.bytes).into_response();
                cors(&mut r);
                r
            }
            Err(e) => plain(StatusCode::BAD_GATEWAY, e),
        },
        _ => mjpeg(&url, login.as_ref()).await,
    }
}

/// The camera's MJPEG answer, passed through as it arrives.
async fn mjpeg(url: &str, login: Option<&Login>) -> Response {
    let client = match cameras::camera_client(true) {
        Ok(c) => c,
        Err(e) => return plain(StatusCode::INTERNAL_SERVER_ERROR, e),
    };
    let r = match cameras::camera_get(&client, url, login).await {
        Ok(r) => r,
        Err(e) => return plain(StatusCode::BAD_GATEWAY, e),
    };
    let kind = r.headers().get(header::CONTENT_TYPE).cloned().unwrap_or_else(|| HeaderValue::from_static("multipart/x-mixed-replace"));
    let ok = kind.to_str().is_ok_and(|k| {
        let k = k.to_ascii_lowercase();
        k.starts_with("multipart/") || k.starts_with("image/")
    });
    if !ok {
        return plain(StatusCode::BAD_GATEWAY, format!("The camera's MJPEG URL sent {} rather than video, so the driver's MJPEG path may not match this camera.", kind.to_str().unwrap_or("something else")));
    }
    let mut resp = Response::new(Body::from_stream(r.bytes_stream()));
    resp.headers_mut().insert(header::CONTENT_TYPE, kind);
    cors(&mut resp);
    resp
}

// ---- RTSP to fragmented MP4 ---------------------------------------------------------------

/// What the page is sent, in order: one `Text` naming the codec, the init segment, then one
/// fragment per frame; a `Text` with `error` ends it.
#[derive(Debug)]
pub enum Out {
    Text(String),
    Bin(Vec<u8>),
}

async fn video_socket(socket: WebSocket, url: String, login: Option<Login>) {
    let (mut tx, mut rx) = socket.split();
    let (out_tx, mut out_rx) = tokio::sync::mpsc::channel::<Out>(16);
    let pump = tokio::spawn(rtsp_to_fmp4(url, login, out_tx));
    loop {
        tokio::select! {
            m = out_rx.recv() => {
                let Some(m) = m else { break };
                let msg = match m { Out::Text(t) => Message::Text(t.into()), Out::Bin(b) => Message::Binary(b.into()) };
                if tx.send(msg).await.is_err() {
                    break;
                }
            }
            m = rx.next() => {
                if !matches!(m, Some(Ok(Message::Ping(_) | Message::Pong(_) | Message::Text(_) | Message::Binary(_)))) {
                    break;
                }
            }
        }
    }
    // The page went away or the camera ended: either way the RTSP session goes too.
    pump.abort();
    let _ = tx.close().await;
}

/// An RTSP URL as retina takes it: the login in the URL (`rtsp://user:pass@…`, which many
/// drivers answer with) moves into the credentials, unless a login was already chosen.
pub(crate) fn rtsp_target(url: &str, login: Option<&Login>) -> Result<(reqwest::Url, Option<retina::client::Credentials>), String> {
    let mut u = reqwest::Url::parse(url).map_err(|_| format!("The driver's video URL isn't a URL: {}", mask_url_credentials(url)))?;
    if !u.scheme().eq_ignore_ascii_case("rtsp") {
        return Err(format!("The driver's video URL is {}, not RTSP; only RTSP video plays here.", u.scheme()));
    }
    let decode = |s: &str| percent_decode(s);
    let in_url = (!u.username().is_empty()).then(|| retina::client::Credentials { username: decode(u.username()), password: decode(u.password().unwrap_or("")) });
    let _ = u.set_username("");
    let _ = u.set_password(None);
    let creds = login.map(|l| retina::client::Credentials { username: l.username.clone(), password: l.password.clone() }).or(in_url);
    Ok((u, creds))
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    let hex = |c: u8| (c as char).to_digit(16).map(|d| d as u8);
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2])) {
                out.push(h << 4 | l);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// What retina's error means for the person fixing it. Its text can carry the URL: masked.
fn rtsp_sentence(e: &retina::Error, shown: &str) -> String {
    let t = mask_url_credentials(&e.to_string());
    let l = t.to_ascii_lowercase();
    if l.contains("401") || l.contains("unauthorized") || l.contains("no credentials") {
        format!("The camera refused the login for its RTSP stream at {shown}. Enter the camera's username and password.")
    } else if l.contains("404") || l.contains("not found") {
        format!("The camera has no RTSP stream at the path the driver gives ({shown}), so the driver may not match this camera model or firmware.")
    } else if l.contains("refused") || l.contains("unreachable") || l.contains("no route") {
        format!("Nothing answered at {shown}: check the camera's address and RTSP port.")
    } else {
        format!("The camera's RTSP stream at {shown} failed: {t}")
    }
}

/// Which of the session's streams to play: the first H.264 or H.265 video. `(index, media,
/// encoding)` per stream.
pub(crate) fn pick_video(streams: &[(usize, String, String)]) -> Result<usize, String> {
    let video: Vec<&(usize, String, String)> = streams.iter().filter(|(_, m, _)| m.eq_ignore_ascii_case("video")).collect();
    if let Some((i, _, _)) = video.iter().find(|(_, _, e)| matches!(e.to_ascii_lowercase().as_str(), "h264" | "h265")) {
        return Ok(*i);
    }
    match video.first() {
        None => Err("The camera's RTSP stream has no video in it.".into()),
        Some((_, _, e)) if e.eq_ignore_ascii_case("jpeg") => Err("The camera sends MJPEG over RTSP, which doesn't play here. Use its MJPEG stream over HTTP instead.".into()),
        Some((_, _, e)) => Err(format!("The camera's RTSP video is {}, which doesn't play here. H.264 and H.265 do.", e.to_ascii_uppercase())),
    }
}

/// The codec's name for people: `avc1.640028` → H.264, `hvc1…`/`hev1…` → H.265.
pub fn codec_name(rfc6381: &str) -> &'static str {
    let l = rfc6381.to_ascii_lowercase();
    if l.starts_with("avc") {
        "H.264"
    } else if l.starts_with("hvc") || l.starts_with("hev") {
        "H.265"
    } else {
        "unknown"
    }
}

const STEP: Duration = Duration::from_secs(10);
/// No frame for this long and the stream is called stalled.
const FRAME_GAP: Duration = Duration::from_secs(15);

async fn step<T>(what: &str, f: impl std::future::Future<Output = Result<T, retina::Error>>, shown: &str) -> Result<T, String> {
    match tokio::time::timeout(STEP, f).await {
        Err(_) => Err(format!("The camera didn't answer RTSP {what} in {} s ({shown}).", STEP.as_secs())),
        Ok(r) => r.map_err(|e| rtsp_sentence(&e, shown)),
    }
}

/// Connect to the camera's RTSP stream, as far as DESCRIBE: the session and the index of the
/// video to play.
async fn describe(url: &str, login: Option<&Login>) -> Result<(retina::client::Session<retina::client::Described>, usize), String> {
    let shown = mask_url_credentials(url);
    let (u, creds) = rtsp_target(url, login)?;
    let opts = retina::client::SessionOptions::default().creds(creds).user_agent(crate::USER_AGENT.to_string());
    let session = step("DESCRIBE", retina::client::Session::describe(u, opts), &shown).await?;
    let list: Vec<(usize, String, String)> = session.streams().iter().enumerate().map(|(i, s)| (i, s.media().to_string(), s.encoding_name().to_string())).collect();
    let i = pick_video(&list)?;
    Ok((session, i))
}

/// Read the camera's RTSP video and send it on as fragmented MP4. Returns when the page is gone
/// (the channel closes); an error is sent to the page first.
pub async fn rtsp_to_fmp4(url: String, login: Option<Login>, out: tokio::sync::mpsc::Sender<Out>) {
    if let Err(e) = pump(&url, login.as_ref(), &out).await {
        let _ = out.send(Out::Text(json!({ "type": "error", "error": e }).to_string())).await;
    }
}

struct Pending {
    data: Vec<u8>,
    ts: i64,
    key: bool,
}

/// Frames to fragments. A frame's duration is the gap to the next one's timestamp, so each
/// frame goes out when the next arrives. Decode time is counted here, so it only goes forward
/// even when a camera's clock jumps.
struct Timeline {
    clock: u32,
    seq: u32,
    decode_time: u64,
    last_duration: u32,
    /// Frames whose timestamp didn't move forward, in the current run of 100.
    backwards: u32,
    pending: Option<Pending>,
}

const B_FRAMES: &str = "The camera's frames don't arrive in time order (B-frames, or a broken clock), which the live view can't play. Turn B-frames off in the camera's video settings, or use its MJPEG stream.";

impl Timeline {
    fn new(clock: u32) -> Self {
        // Until two frames give a real one: 1/15 s.
        Timeline { clock, seq: 0, decode_time: 0, last_duration: (clock / 15).max(1), backwards: 0, pending: None }
    }

    /// The waiting frame as a fragment, now that the next one is at `ts`.
    fn flush(&mut self, ts: i64) -> Result<Option<Vec<u8>>, String> {
        let Some(p) = self.pending.take() else { return Ok(None) };
        let d = ts - p.ts;
        let duration = if d > 0 && d < i64::from(self.clock) * 10 {
            self.last_duration = d as u32;
            d as u32
        } else {
            self.backwards += 1;
            if self.backwards > 5 {
                return Err(B_FRAMES.into());
            }
            self.last_duration
        };
        self.seq += 1;
        if self.seq % 100 == 0 {
            self.backwards = 0;
        }
        let f = crate::fmp4::fragment(self.seq, self.decode_time, duration, p.key, &p.data);
        self.decode_time += u64::from(duration);
        Ok(Some(f))
    }

    /// Take a frame; out comes the one before it, if any.
    fn push(&mut self, data: Vec<u8>, ts: i64, key: bool) -> Result<Option<Vec<u8>>, String> {
        let out = self.flush(ts)?;
        self.pending = Some(Pending { data, ts, key });
        Ok(out)
    }
}

async fn pump(url: &str, login: Option<&Login>, out: &tokio::sync::mpsc::Sender<Out>) -> Result<(), String> {
    use retina::codec::{CodecItem, FrameFormat, ParametersRef};
    let shown = mask_url_credentials(url);
    let (mut session, idx) = describe(url, login).await?;
    let clock = session.streams()[idx].clock_rate_hz().max(1);
    step("SETUP", session.setup(idx, retina::client::SetupOptions::default().frame_format(FrameFormat::MP4)), &shown).await?;
    let playing = step("PLAY", session.play(retina::client::PlayOptions::default()), &shown).await?;
    let mut demuxed = playing.demuxed().map_err(|e| rtsp_sentence(&e, &shown))?;
    let gone = || "the page closed".to_string();

    let mut codec: Option<String> = None;
    let mut line = Timeline::new(clock);
    loop {
        let item = tokio::time::timeout(FRAME_GAP, demuxed.next())
            .await
            .map_err(|_| format!("The camera stopped sending video (nothing for {} s).", FRAME_GAP.as_secs()))?;
        let frame = match item {
            None => return Err("The camera ended the stream.".into()),
            Some(Err(e)) => return Err(rtsp_sentence(&e, &shown)),
            Some(Ok(CodecItem::VideoFrame(f))) if f.stream_id() == idx => f,
            Some(Ok(_)) => continue,
        };
        let ts = frame.timestamp().elapsed();
        let key = frame.is_random_access_point();
        // Playback starts at a key frame.
        if codec.is_none() && !key {
            continue;
        }
        if codec.is_none() || frame.has_new_parameters() {
            let params = match demuxed.streams()[idx].parameters() {
                Some(ParametersRef::Video(v)) => Some((v.mp4_sample_entry().build(), v.pixel_dimensions(), v.rfc6381_codec().to_string())),
                _ => None,
            };
            let Some((entry, (w, h), name)) = params else {
                continue;
            };
            let entry = entry.map_err(|e| format!("The camera's video can't be put in MP4: {e}"))?;
            // The last frame under the old parameters goes out before the new init segment.
            if let Some(f) = line.flush(ts)? {
                out.send(Out::Bin(f)).await.map_err(|_| gone())?;
            }
            let init = crate::fmp4::init_segment(&entry, w, h, clock);
            let msg = json!({ "type": "init", "codec": name, "name": codec_name(&name), "mime": format!("video/mp4; codecs=\"{name}\""), "width": w, "height": h });
            out.send(Out::Text(msg.to_string())).await.map_err(|_| gone())?;
            out.send(Out::Bin(init)).await.map_err(|_| gone())?;
            codec = Some(name);
        }
        if let Some(f) = line.push(frame.into_data(), ts, key)? {
            out.send(Out::Bin(f)).await.map_err(|_| gone())?;
        }
    }
}

// ---- the check ----------------------------------------------------------------------------

/// Whose fault a failed step is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Blame {
    /// The driver gives no URL, or one the camera has nothing at.
    Driver,
    /// Nothing answers at the camera's address and port.
    Address,
    /// The camera wants a login, or refused the one given.
    Login,
    /// The camera answered, but not with a picture.
    Camera,
}

/// Who is at fault for an error sentence from [`cameras::camera_get`] / [`cameras::fetch_image`]
/// / [`rtsp_sentence`].
pub(crate) fn blame_of(sentence: &str) -> Blame {
    let l = sentence.to_ascii_lowercase();
    if l.contains("login") || l.contains("username or password") {
        Blame::Login
    } else if l.contains("couldn't reach") || l.contains("nothing answered") || l.contains("didn't answer") {
        Blame::Address
    } else if l.contains("driver") {
        Blame::Driver
    } else {
        Blame::Camera
    }
}

#[derive(Serialize)]
struct Step {
    id: &'static str,
    label: &'static str,
    /// ok, fail, warn or skip.
    state: &'static str,
    detail: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    blame: Option<Blame>,
    #[serde(skip_serializing_if = "Option::is_none")]
    codec: Option<String>,
}

fn ok(id: &'static str, label: &'static str, detail: String) -> Step {
    Step { id, label, state: "ok", detail, blame: None, codec: None }
}

fn fail(id: &'static str, label: &'static str, detail: String, blame: Blame) -> Step {
    Step { id, label, state: "fail", detail, blame: Some(blame), codec: None }
}

/// The host and port a URL points at.
fn host_port(url: &str) -> Option<(String, u16)> {
    let u = reqwest::Url::parse(url).ok()?;
    let port = u.port().or_else(|| match u.scheme() {
        "rtsp" => Some(554),
        _ => u.port_or_known_default(),
    })?;
    Some((u.host_str()?.trim_matches(['[', ']']).to_string(), port))
}

async fn reachable(host: &str, port: u16) -> bool {
    matches!(tokio::time::timeout(Duration::from_secs(4), tokio::net::TcpStream::connect((host, port))).await, Ok(Ok(_)))
}

/// Check a camera step by step from this computer, so a camera that shows nothing can be told
/// apart: does the driver give URLs, does anything answer at the address, does the camera take
/// the login, and does it send a picture and video. Read-only: GET requests and an RTSP
/// DESCRIBE, nothing set.
pub async fn camera_check(app: &Arc<App>, a: crate::actions::ItemArgs) -> AppResult<Value> {
    let ask = |stream: &str, w: u32, h: u32| CameraStreamArgs { director: a.director.clone(), id: a.id, stream: stream.into(), width: Some(w), height: Some(h), fps: None };
    let mut steps = Vec::new();
    let info = cameras::camera(app, crate::actions::ItemArgs { director: a.director.clone(), id: a.id }).await?;
    let modes: Vec<String> = info["capabilities"]["modes"].as_array().map(|m| m.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
    let has_mjpeg = modes.is_empty() || modes.iter().any(|m| m == "MJPEG");
    let has_video = info["capabilities"]["video"].as_bool().unwrap_or(false);

    // 1. The driver: an address, and URLs for the streams it offers.
    let snap = cameras::find_stream(app, ask("snapshot", 640, 480)).await;
    let snap = match snap {
        Ok(f) => {
            steps.push(ok("driver", "Driver", format!("The driver gives a snapshot URL: {}", mask_url_credentials(&f.url))));
            f
        }
        Err(e) => {
            let blame = if e.to_string().contains("no address") { Blame::Address } else { Blame::Driver };
            steps.push(fail("driver", "Driver", e.to_string(), blame));
            return Ok(verdict(steps));
        }
    };
    let login = login_for(app, &snap).await;
    let login_ref = login.as_ref().map(|(l, _)| l);

    // 2. The address: something listens where the snapshot URL points.
    if let Some((host, port)) = host_port(&snap.url) {
        if reachable(&host, port).await {
            steps.push(ok("address", "Address", format!("{host} answers on port {port}.")));
        } else {
            steps.push(fail("address", "Address", format!("Nothing answered at {host} port {port}. The address or port is wrong, or the camera is off or on a network this computer can't reach."), Blame::Address));
            return Ok(verdict(steps));
        }
    }

    // 3. The snapshot.
    match cameras::fetch_image(&snap.url, login_ref).await {
        Ok(img) => steps.push(ok("snapshot", "Snapshot", format!("{} KB {}.", img.bytes.len().div_ceil(1024), img.kind.trim_start_matches("image/").to_ascii_uppercase()))),
        Err(e) => {
            let b = blame_of(&e);
            steps.push(fail("snapshot", "Snapshot", e, b));
        }
    }

    // 4. MJPEG, when offered.
    if has_mjpeg {
        match cameras::find_stream(app, ask("mjpeg", 320, 240)).await {
            Err(e) => steps.push(fail("mjpeg", "MJPEG", e.to_string(), Blame::Driver)),
            Ok(f) => {
                let r = match cameras::camera_client(true) {
                    Ok(c) => cameras::camera_get(&c, &f.url, login_ref).await,
                    Err(e) => Err(e),
                };
                match r {
                    Ok(r) => {
                        let kind = r.headers().get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or("").to_ascii_lowercase();
                        if kind.starts_with("multipart/") {
                            steps.push(ok("mjpeg", "MJPEG", "The camera sends motion JPEG.".into()));
                        } else {
                            steps.push(Step { state: "warn", ..fail("mjpeg", "MJPEG", format!("The MJPEG URL answers with {}, not a stream of pictures, so the driver's path may not match this camera.", if kind.is_empty() { "no type" } else { &kind }), Blame::Driver) });
                        }
                    }
                    Err(e) => {
                        let b = blame_of(&e);
                        steps.push(fail("mjpeg", "MJPEG", e, b));
                    }
                }
            }
        }
    } else {
        steps.push(Step { state: "skip", ..ok("mjpeg", "MJPEG", "The driver doesn't offer MJPEG.".into()) });
    }

    // 5. RTSP video, when offered.
    if has_video {
        match cameras::find_stream(app, ask("video", 640, 360)).await {
            Err(e) => steps.push(fail("video", "Video", e.to_string(), Blame::Driver)),
            Ok(f) => match describe(&f.url, login_ref).await {
                Ok((s, i)) => {
                    let st = &s.streams()[i];
                    let codec = match st.parameters() {
                        Some(retina::codec::ParametersRef::Video(v)) => Some(v.rfc6381_codec().to_string()),
                        _ => None,
                    };
                    let name = if st.encoding_name().eq_ignore_ascii_case("h265") { "H.265" } else { "H.264" };
                    let detail = match &codec {
                        Some(c) => format!("The camera sends {name} ({c}) over RTSP."),
                        None => format!("The camera sends {name} over RTSP; its details come with the first frame."),
                    };
                    steps.push(Step { codec: codec.or_else(|| Some(name.into())), ..ok("video", "Video", detail) });
                }
                Err(e) => {
                    let b = blame_of(&e);
                    steps.push(fail("video", "Video", e, b));
                }
            },
        }
    } else {
        steps.push(Step { state: "skip", ..ok("video", "Video", "The driver doesn't offer H.264 video.".into()) });
    }
    let from = match login.as_ref().map(|(_, s)| *s).unwrap_or(LoginSource::None) {
        LoginSource::Typed => "the login typed in this run",
        LoginSource::Saved => "the saved login",
        LoginSource::Driver => "the login in the camera's settings",
        LoginSource::None => "no login",
    };
    let mut v = verdict(steps);
    v["login"] = json!(from);
    Ok(v)
}

fn verdict(steps: Vec<Step>) -> Value {
    let first = steps.iter().find(|s| s.state == "fail");
    let summary = match first.and_then(|s| s.blame) {
        None => "The camera works from this computer.",
        Some(Blame::Driver) => "The driver is the problem: it gives no URL, or one this camera has nothing at.",
        Some(Blame::Address) => "The address is the problem: nothing answers where the camera's settings point.",
        Some(Blame::Login) => "The login is the problem: the camera wants one, or refused the one used.",
        Some(Blame::Camera) => "The camera answers but doesn't send a usable picture.",
    };
    json!({ "ok": first.is_none(), "blame": first.and_then(|s| s.blame), "summary": summary, "steps": steps })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rtsp_logins_move_out_of_the_url() {
        let (u, c) = rtsp_target("rtsp://admin:p%40ss@10.0.0.9:554/Streaming/101", None).unwrap();
        assert_eq!(u.as_str(), "rtsp://10.0.0.9:554/Streaming/101");
        let c = c.unwrap();
        assert_eq!((c.username.as_str(), c.password.as_str()), ("admin", "p@ss"));
        // A chosen login wins over the one in the URL.
        let l = Login { username: "viewer".into(), password: "x".into(), digest: false };
        let (_, c) = rtsp_target("rtsp://admin:p@10.0.0.9/live", Some(&l)).unwrap();
        assert_eq!(c.unwrap().username, "viewer");
        assert!(rtsp_target("http://10.0.0.9/video.mjpg", None).unwrap_err().contains("not RTSP"));
        let (_, none) = rtsp_target("rtsp://10.0.0.9/live", None).unwrap();
        assert!(none.is_none());
    }

    #[test]
    fn the_first_h26x_video_is_played() {
        let s = |m: &str, e: &str| (0usize, m.to_string(), e.to_string());
        let list: Vec<(usize, String, String)> = vec![(0, "audio".into(), "PCMU".into()), (1, "video".into(), "H265".into()), (2, "video".into(), "h264".into())];
        assert_eq!(pick_video(&list), Ok(1));
        assert!(pick_video(&[s("video", "JPEG")]).unwrap_err().contains("MJPEG over RTSP"));
        assert!(pick_video(&[s("video", "MP4V-ES")]).unwrap_err().contains("MP4V-ES"));
        assert!(pick_video(&[s("audio", "PCMU")]).unwrap_err().contains("no video"));
    }

    #[test]
    fn codecs_are_named_for_people() {
        assert_eq!(codec_name("avc1.640028"), "H.264");
        assert_eq!(codec_name("hvc1.1.6.L93.B0"), "H.265");
        assert_eq!(codec_name("mp4v.20.9"), "unknown");
    }

    #[test]
    fn failures_say_whose_fault_they_are() {
        assert_eq!(blame_of(&cameras::status_sentence(401, false)), Blame::Login);
        assert_eq!(blame_of(&cameras::status_sentence(401, true)), Blame::Login);
        assert_eq!(blame_of(&cameras::status_sentence(404, true)), Blame::Driver);
        assert_eq!(blame_of(&cameras::status_sentence(500, true)), Blame::Camera);
        assert_eq!(blame_of("Couldn't reach the camera at http://x/: it didn't answer in 8 s"), Blame::Address);
        let v = verdict(vec![ok("driver", "Driver", "fine".into()), fail("snapshot", "Snapshot", "x".into(), Blame::Login)]);
        assert_eq!(v["blame"], json!("login"));
        assert_eq!(v["ok"], json!(false));
        assert_eq!(verdict(vec![ok("driver", "Driver", "fine".into())])["ok"], json!(true));
    }

    #[test]
    fn hosts_and_ports_come_from_the_url() {
        assert_eq!(host_port("http://10.0.0.5/snap.jpg"), Some(("10.0.0.5".into(), 80)));
        assert_eq!(host_port("https://cam.local:8443/x"), Some(("cam.local".into(), 8443)));
        assert_eq!(host_port("rtsp://10.0.0.5/live"), Some(("10.0.0.5".into(), 554)));
    }

    #[test]
    fn a_login_never_prints_its_password() {
        let l = Login { username: "viewer".into(), password: "hunter2".into(), digest: true };
        assert!(!format!("{l:?}").contains("hunter2"));
    }

    #[test]
    fn frames_go_out_one_behind_with_forward_decode_times() {
        let mut t = Timeline::new(90_000);
        assert!(t.push(vec![1], 0, true).unwrap().is_none());
        let f = t.push(vec![2], 6000, false).unwrap().unwrap();
        // The first frame's duration is the gap to the second.
        assert!(f.windows(4).any(|w| w == 6000u32.to_be_bytes()));
        assert_eq!(t.decode_time, 6000);
        t.push(vec![3], 12_000, false).unwrap();
        // A jump back once (a camera clock glitch) keeps the last duration and goes on.
        t.push(vec![4], 3000, false).unwrap();
        assert_eq!(t.decode_time, 18_000);
    }

    #[test]
    fn b_frame_order_is_refused() {
        // Decode order with presentation timestamps: I P B B P B B…
        let mut order = vec![0i64];
        for k in 1..=10 {
            order.extend([3 * k, 3 * k - 2, 3 * k - 1].map(|n| n * 3000));
        }
        let mut t = Timeline::new(90_000);
        let mut r = Ok(None);
        for (i, ts) in order.into_iter().enumerate() {
            r = t.push(vec![0], ts, i == 0);
            if r.is_err() {
                break;
            }
        }
        assert_eq!(r.unwrap_err(), B_FRAMES);
    }

    #[test]
    fn percent_escapes_decode() {
        assert_eq!(percent_decode("p%40ss%21"), "p@ss!");
        assert_eq!(percent_decode("100%"), "100%");
        assert_eq!(percent_decode("a%2"), "a%2");
    }
}

/// The live view against a fake camera on this machine: an HTTP camera here, and the RTSP test
/// server CI runs (`camera-live.yml`) for the ignored tests.
#[cfg(test)]
mod fake_camera {
    use super::*;
    use axum::http::HeaderMap;

    const JPEG: &[u8] = &[0xff, 0xd8, 0xff, 0xe0, 0, 0x10, b'J', b'F', b'I', b'F', 0, 0xff, 0xd9];
    const NONCE: &str = "4e6f6e6365";

    fn md5(s: String) -> String {
        format!("{:x}", md5::compute(s))
    }

    /// A Digest check written apart from the client's: viewer / secret, realm "cam".
    fn digest_ok(h: &HeaderMap, method: &str) -> bool {
        let Some(a) = h.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()) else { return false };
        let Some(rest) = a.strip_prefix("Digest ") else { return false };
        let field = |k: &str| {
            rest.split(", ").find_map(|kv| kv.strip_prefix(&format!("{k}="))).map(|v| v.trim_matches('"').to_string()).unwrap_or_default()
        };
        let ha1 = md5(format!("{}:cam:secret", field("username")));
        let ha2 = md5(format!("{method}:{}", field("uri")));
        let want = md5(format!("{ha1}:{NONCE}:{}:{}:auth:{ha2}", field("nc"), field("cnonce")));
        field("username") == "viewer" && field("response") == want
    }

    fn challenge() -> Response {
        let mut r = StatusCode::UNAUTHORIZED.into_response();
        r.headers_mut().insert(header::WWW_AUTHENTICATE, HeaderValue::from_str(&format!(r#"Digest realm="cam", nonce="{NONCE}", qop="auth""#)).unwrap());
        r
    }

    async fn snap(h: HeaderMap) -> Response {
        if !digest_ok(&h, "GET") {
            return challenge();
        }
        ([(header::CONTENT_TYPE, "image/jpeg")], JPEG).into_response()
    }

    async fn mjpg(h: HeaderMap) -> Response {
        // Basic, the way many cameras take it.
        if h.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()) != Some("Basic dmlld2VyOnNlY3JldA==") {
            return StatusCode::UNAUTHORIZED.into_response();
        }
        let part = [&b"--frame\r\nContent-Type: image/jpeg\r\n\r\n"[..], JPEG, &b"\r\n"[..]].concat();
        let frames = futures_util::stream::iter((0..3).map(move |_| Ok::<_, std::io::Error>(part.clone())));
        let mut r = Response::new(Body::from_stream(frames));
        r.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static("multipart/x-mixed-replace; boundary=frame"));
        r
    }

    async fn page() -> Response {
        ([(header::CONTENT_TYPE, "text/html")], "<html>login</html>").into_response()
    }

    async fn serve(r: Router) -> String {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(l, r).await.unwrap() });
        format!("http://{addr}")
    }

    async fn camera() -> String {
        serve(Router::new().route("/snap.jpg", get(snap)).route("/video.mjpg", get(mjpg)).route("/index.html", get(page))).await
    }

    fn viewer(digest: bool) -> Login {
        Login { username: "viewer".into(), password: "secret".into(), digest }
    }

    #[tokio::test]
    async fn snapshots_answer_digest_and_say_what_went_wrong() {
        let cam = camera().await;
        let img = cameras::fetch_image(&format!("{cam}/snap.jpg?size=640"), Some(&viewer(false))).await.unwrap();
        assert_eq!((img.kind.as_str(), img.bytes.as_slice()), ("image/jpeg", JPEG));
        let wrong = Login { password: "nope".into(), ..viewer(true) };
        let e = cameras::fetch_image(&format!("{cam}/snap.jpg"), Some(&wrong)).await.unwrap_err();
        assert_eq!(blame_of(&e), Blame::Login, "{e}");
        let e = cameras::fetch_image(&format!("{cam}/snap.jpg"), None).await.unwrap_err();
        assert!(e.contains("wants a login"), "{e}");
        let e = cameras::fetch_image(&format!("{cam}/nothing.jpg"), None).await.unwrap_err();
        assert_eq!(blame_of(&e), Blame::Driver, "{e}");
        let e = cameras::fetch_image(&format!("{cam}/index.html"), None).await.unwrap_err();
        assert_eq!(blame_of(&e), Blame::Driver, "{e}");
        // A closed port: the address is wrong.
        let closed = { let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap(); l.local_addr().unwrap() };
        let e = cameras::fetch_image(&format!("http://{closed}/snap.jpg"), None).await.unwrap_err();
        assert_eq!(blame_of(&e), Blame::Address, "{e}");
    }

    fn open(url: String, stream: Stream, login: Option<Login>) -> String {
        let token = crate::config::new_token();
        live().lock().unwrap().insert(token.clone(), Live { url, login, stream, used: Instant::now() });
        token
    }

    #[tokio::test]
    async fn the_live_routes_pass_the_picture_through_without_the_login() {
        let cam = camera().await;
        let oc = serve(router().merge(site_router())).await;
        let http = reqwest::Client::new();

        let t = open(format!("{cam}/video.mjpg"), Stream::Mjpeg, Some(viewer(false)));
        let r = http.get(format!("{oc}/cam/{t}/mjpeg")).send().await.unwrap();
        assert_eq!(r.status(), 200);
        assert!(r.headers()[header::CONTENT_TYPE].to_str().unwrap().starts_with("multipart/x-mixed-replace"));
        assert_eq!(r.headers()[header::ACCESS_CONTROL_ALLOW_ORIGIN], "*");
        let body = r.bytes().await.unwrap();
        assert_eq!(body.windows(JPEG.len()).filter(|w| *w == JPEG).count(), 3);

        let t = open(format!("{cam}/snap.jpg"), Stream::Snapshot, Some(viewer(true)));
        let r = http.get(format!("{oc}/sites/home/cam/{t}/snapshot")).send().await.unwrap();
        assert_eq!(r.status(), 200);
        assert_eq!(r.bytes().await.unwrap().as_ref(), JPEG);
        // A token names one stream only.
        assert_eq!(http.get(format!("{oc}/cam/{t}/mjpeg")).send().await.unwrap().status(), 404);
        // Without the login the camera's refusal comes back as a sentence.
        let t = open(format!("{cam}/snap.jpg"), Stream::Snapshot, None);
        let r = http.get(format!("{oc}/cam/{t}/snapshot")).send().await.unwrap();
        assert_eq!(r.status(), 502);
        assert!(r.text().await.unwrap().contains("wants a login"));
        camera_live_stop(LiveStopArgs { token: t.clone() });
        assert_eq!(http.get(format!("{oc}/cam/{t}/snapshot")).send().await.unwrap().status(), 404);
        assert_eq!(http.get(format!("{oc}/cam/unknown/snapshot")).send().await.unwrap().status(), 404);
    }

    /// Collect what the page would be sent: the init message, the bytes, the fragment count.
    async fn record(url: &str, frames: usize) -> Result<(Value, Vec<u8>, usize), String> {
        let (tx, mut rx) = tokio::sync::mpsc::channel(64);
        let task = tokio::spawn(rtsp_to_fmp4(url.to_string(), None, tx));
        let deadline = tokio::time::Instant::now() + Duration::from_secs(40);
        let (mut info, mut bytes, mut n) = (None, Vec::new(), 0);
        let r = loop {
            if n >= frames {
                break Ok(());
            }
            let m = match tokio::time::timeout_at(deadline, rx.recv()).await {
                Err(_) => break Err(format!("only {n} frames in 40 s")),
                Ok(None) => break Err("the stream ended".to_string()),
                Ok(Some(m)) => m,
            };
            match m {
                Out::Text(t) => {
                    let v: Value = serde_json::from_str(&t).unwrap();
                    if v["type"] == "error" {
                        break Err(v["error"].as_str().unwrap_or_default().to_string());
                    }
                    info.get_or_insert(v);
                }
                Out::Bin(b) => {
                    if &b[4..8] == b"moof" {
                        n += 1;
                    }
                    bytes.extend(b);
                }
            }
        };
        task.abort();
        r?;
        Ok((info.ok_or("no init message")?, bytes, n))
    }

    fn rtsp_base() -> String {
        std::env::var("OC_TEST_RTSP").expect("OC_TEST_RTSP: the RTSP test server, e.g. rtsp://127.0.0.1:8554")
    }

    #[tokio::test]
    #[ignore = "needs the RTSP test server in OC_TEST_RTSP (camera-live.yml)"]
    async fn h264_and_h265_become_fragmented_mp4() {
        let base = rtsp_base();
        for (path, prefix) in [("h264", "avc1."), ("h265", "hvc1.")] {
            let (info, bytes, n) = record(&format!("{base}/{path}"), 60).await.unwrap_or_else(|e| panic!("{path}: {e}"));
            println!("{path}: {info} {n} fragments, {} bytes", bytes.len());
            assert!(info["codec"].as_str().unwrap().starts_with(prefix), "{info}");
            assert_eq!((info["width"].as_u64(), info["height"].as_u64()), (Some(640), Some(360)));
            assert_eq!(&bytes[4..8], b"ftyp");
            if let Ok(dir) = std::env::var("OC_TEST_OUT") {
                std::fs::write(format!("{dir}/{path}.mp4"), &bytes).unwrap();
                std::fs::write(format!("{dir}/{path}.json"), info.to_string()).unwrap();
            }
        }
    }

    #[tokio::test]
    #[ignore = "needs the RTSP test server in OC_TEST_RTSP (camera-live.yml)"]
    async fn b_frames_are_refused_in_words() {
        let e = record(&format!("{}/h264b", rtsp_base()), 300).await.unwrap_err();
        assert!(e.contains("B-frames"), "{e}");
    }

    #[tokio::test]
    #[ignore = "needs the RTSP test server in OC_TEST_RTSP (camera-live.yml)"]
    async fn rtsp_logins_and_paths_are_told_apart() {
        let base = rtsp_base();
        let e = record(&format!("{base}/secure"), 5).await.unwrap_err();
        assert_eq!(blame_of(&e), Blame::Login, "{e}");
        let with_login = base.replacen("rtsp://", "rtsp://viewer:secret@", 1);
        let (info, _, _) = record(&format!("{with_login}/secure"), 5).await.unwrap();
        assert!(info["codec"].as_str().unwrap().starts_with("avc1."));
        let e = record(&format!("{base}/no-such-path"), 5).await.unwrap_err();
        assert_eq!(blame_of(&e), Blame::Driver, "{e}");
        let e = record("rtsp://127.0.0.1:9/live", 5).await.unwrap_err();
        assert_eq!(blame_of(&e), Blame::Address, "{e}");
    }
}
