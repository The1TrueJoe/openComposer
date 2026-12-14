//! Cameras, as Composer's Camera Properties and Camera Test tabs show them.
//!
//! A camera device has a camera proxy (`camera.c4i`). The proxy holds the camera's settings and
//! answers `GET_PROPERTIES` with all of them (address, ports, authentication, aspect ratio). It
//! passes `GET_*_QUERY_STRING` on to the camera's driver, which answers with the path and query
//! of a stream. Composer puts `http(s)://<address>:<port>/` in front of that path to make the URL.
//! The capabilities declared in the driver's file say which streams the camera has (`modes`).
//!
//! The password stays in the backend: the settings carry only whether there is one. Stream URLs
//! often embed the login, so the assistant gets them masked.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use c4::Project;
use c4::agents::mask_url_credentials;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::actions::ItemArgs;
use crate::state::{App, AppError, AppResult, Session};

const CAMERA_PROXY: &str = "camera.c4i";
/// A snapshot bigger than this is not a snapshot.
const MAX_SNAPSHOT: usize = 8 * 1024 * 1024;

/// The camera proxy for an item, and the device it belongs to: the item when it is the proxy,
/// else the device's camera proxy.
pub fn camera_proxy(p: &Project, id: u32) -> Option<(u32, u32)> {
    let is_camera = |id: &u32| p.item(*id).and_then(|i| i.driver.as_deref()).is_some_and(|d| d.eq_ignore_ascii_case(CAMERA_PROXY));
    let item = p.item(id)?;
    if is_camera(&id) {
        return Some((id, item.parent.unwrap_or(id)));
    }
    item.children.iter().copied().find(is_camera).map(|proxy| (proxy, id))
}

async fn proxy_of(s: &Session, id: u32) -> AppResult<(u32, u32)> {
    let snap = s.snapshot(false).await?;
    camera_proxy(&snap.project, id).ok_or_else(|| AppError::Other(format!("item {id} isn't a camera")))
}

/// The proxy's `GET_PROPERTIES` answer, as text values by name.
struct Props(BTreeMap<String, String>);

impl Props {
    fn from(reply: &Value) -> Self {
        let map = reply.as_object().map(|m| {
            m.iter().map(|(k, v)| (k.to_ascii_lowercase(), v.as_str().unwrap_or_default().trim().to_string())).collect()
        });
        Props(map.unwrap_or_default())
    }
    fn get(&self, k: &str) -> &str {
        self.0.get(k).map(String::as_str).unwrap_or("")
    }
    fn flag(&self, k: &str) -> bool {
        self.get(k).eq_ignore_ascii_case("true")
    }
    fn port(&self, k: &str) -> Option<u16> {
        self.get(k).parse().ok()
    }
}

async fn props(s: &Session, proxy: u32) -> AppResult<Props> {
    Ok(Props::from(&s.director.device_read(proxy, "GET_PROPERTIES", &[]).await?))
}

/// `SNAPSHOT, MJPEG` → `["SNAPSHOT", "MJPEG"]`.
fn modes(caps: &BTreeMap<String, String>) -> Vec<String> {
    caps.get("modes").map(|m| m.split(',').map(|x| x.trim().to_ascii_uppercase()).filter(|x| !x.is_empty()).collect()).unwrap_or_default()
}

/// Whether the camera has an H.264 stream. Composer greys out Get Video URL and the RTSP port
/// for a camera whose `modes` are `SNAPSHOT, MJPEG`.
fn has_video(modes: &[String]) -> bool {
    modes.iter().any(|m| m.contains("H264") || m.contains("H.264") || m.contains("RTSP"))
}

fn view(proxy: u32, device: u32, p: &Props, caps: &BTreeMap<String, String>) -> Value {
    let cap = |k: &str| caps.get(k).map(String::as_str).unwrap_or("");
    let cap_flag = |k: &str| cap(k).eq_ignore_ascii_case("true");
    let modes = modes(caps);
    let list = |k: &str| p.get(k).split(',').map(str::trim).filter(|x| !x.is_empty()).map(String::from).collect::<Vec<_>>();
    json!({
        "proxy": proxy,
        "device": device,
        "settings": {
            "address": p.get("address"),
            "http_port": p.port("http_port"),
            "https_port": p.port("https_port"),
            "rtsp_port": p.port("rtsp_port"),
            "use_https": p.flag("use_https"),
            "publicly_accessible": p.flag("publicly_accessible"),
            "snapshot_refresh_rate": p.get("snapshot_refresh_rate").parse::<u32>().ok(),
            "authentication_required": p.flag("authentication_required"),
            "authentication_type": p.get("authentication_type"),
            "username": p.get("username"),
            "has_password": !p.get("password").is_empty(),
            "aspect_ratio": p.get("aspect_ratio"),
            "aspect_ratios": list("aspect_ratios_list"),
            "dynamic_snapshot_urls": p.flag("requires_dynamic_snapshot_urls"),
            "dynamic_stream_urls": p.flag("requires_dynamic_stream_urls"),
        },
        "capabilities": {
            "video": has_video(&modes),
            "modes": modes,
            "address_readonly": cap_flag("address_readonly"),
            "http_port_readonly": cap_flag("http_port_readonly"),
            // Absent means shown.
            "show_test_url": !cap("show_test_url").eq_ignore_ascii_case("false"),
            "pan": cap_flag("has_pan") || p.flag("has_pan"),
            "tilt": cap_flag("has_tilt") || p.flag("has_tilt"),
            "zoom": cap_flag("has_zoom") || p.flag("has_zoom"),
            "home": cap_flag("has_home") || p.flag("has_home"),
            "presets": cap("number_presets").parse::<u32>().unwrap_or(0),
            "defaults": {
                "http_port": cap("default_http_port").parse::<u16>().ok(),
                "rtsp_port": cap("default_rtsp_port").parse::<u16>().ok(),
                "authentication_required": cap_flag("default_authentication_required"),
                "authentication_type": cap("default_authentication_type"),
                "username": cap("default_username"),
            },
        },
    })
}

/// A camera's settings (Composer's Camera Properties) and what its driver says it can do.
pub async fn camera(app: &Arc<App>, a: ItemArgs) -> AppResult<Value> {
    let s = app.session(a.director.as_deref()).await?;
    let (proxy, device) = proxy_of(&s, a.id).await?;
    let p = props(&s, proxy).await?;
    let cat = s.catalog(false).await?;
    let caps = cat.devices.get(&device).or_else(|| cat.devices.get(&proxy)).map(|d| d.capabilities.clone()).unwrap_or_default();
    Ok(view(proxy, device, &p, &caps))
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct CameraStreamArgs {
    #[serde(default)]
    pub director: Option<String>,
    /// The camera device, or its camera proxy.
    pub id: u32,
    /// `snapshot`, `mjpeg` or `video` (H.264).
    pub stream: String,
    /// Image width in pixels. Composer's defaults: 640 for a snapshot, 320 for the streams.
    #[serde(default)]
    pub width: Option<u32>,
    /// Image height in pixels. Composer's defaults: 480 for a snapshot, 240 for the streams.
    #[serde(default)]
    pub height: Option<u32>,
    /// Frames per second for `mjpeg` (default 5) and `video` (default 15).
    #[serde(default)]
    pub fps: Option<u32>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stream {
    Snapshot,
    Mjpeg,
    Video,
}

impl Stream {
    fn parse(s: &str) -> AppResult<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "snapshot" | "jpeg" | "image" => Ok(Self::Snapshot),
            "mjpeg" | "mjpg" => Ok(Self::Mjpeg),
            "video" | "h264" | "h.264" | "rtsp" => Ok(Self::Video),
            other => Err(AppError::Other(format!("no stream `{other}`: snapshot, mjpeg or video"))),
        }
    }
    fn name(self) -> &'static str {
        match self {
            Self::Snapshot => "snapshot",
            Self::Mjpeg => "mjpeg",
            Self::Video => "video",
        }
    }
    /// The proxy command, and Composer's default size and frame rate.
    fn command(self) -> (&'static str, u32, u32, Option<u32>) {
        match self {
            Self::Snapshot => ("GET_SNAPSHOT_QUERY_STRING", 640, 480, None),
            Self::Mjpeg => ("GET_MJPEG_QUERY_STRING", 320, 240, Some(5)),
            // Not seen from Composer: no camera here has H.264. Named like the other two.
            Self::Video => ("GET_RTSP_H264_QUERY_STRING", 320, 240, Some(15)),
        }
    }
}

/// The driver's answer (a path and query) made into a URL the way Composer shows it.
fn stream_url(p: &Props, stream: Stream, query: &str) -> String {
    // A driver may answer with a whole URL.
    if query.contains("://") {
        return query.to_string();
    }
    let (scheme, port) = if stream == Stream::Video && !p.flag("use_http_for_h264") {
        ("rtsp", p.port("rtsp_port").unwrap_or(554))
    } else if p.flag("use_https") {
        ("https", p.port("https_port").unwrap_or(443))
    } else {
        ("http", p.port("http_port").unwrap_or(80))
    };
    format!("{scheme}://{}:{port}/{}", p.get("address"), query.trim_start_matches('/'))
}

struct Found {
    stream: Stream,
    width: u32,
    height: u32,
    fps: Option<u32>,
    url: String,
    props: Props,
}

async fn find_stream(app: &Arc<App>, a: CameraStreamArgs) -> AppResult<Found> {
    let stream = Stream::parse(&a.stream)?;
    let s = app.session(a.director.as_deref()).await?;
    let (proxy, _) = proxy_of(&s, a.id).await?;
    let props = props(&s, proxy).await?;
    if props.get("address").is_empty() {
        return Err(AppError::Other("This camera has no address yet: set it in its camera properties.".into()));
    }
    let (command, w, h, fps) = stream.command();
    let (width, height) = (a.width.unwrap_or(w).clamp(16, 7680), a.height.unwrap_or(h).clamp(16, 4320));
    let fps = fps.map(|f| a.fps.unwrap_or(f).clamp(1, 60));
    // Composer sends these as STRING; the delay is the time between frames, in ms.
    let (ws, hs, delay) = (width.to_string(), height.to_string(), fps.map(|f| (1000 / f).to_string()));
    let mut params = vec![("SIZE_X", "STRING", ws.as_str()), ("SIZE_Y", "STRING", hs.as_str())];
    if let Some(d) = &delay {
        params.insert(0, ("DELAY", "STRING", d.as_str()));
    }
    let reply = s.director.device_read(proxy, command, &params).await?;
    let query = match &reply {
        Value::String(q) => q.trim().to_string(),
        Value::Object(m) => m.values().find_map(|v| v.as_str()).unwrap_or_default().trim().to_string(),
        _ => String::new(),
    };
    if query.is_empty() {
        return Err(AppError::Other(format!("The camera's driver gave no {} URL.", stream.name())));
    }
    let url = stream_url(&props, stream, &query);
    Ok(Found { stream, width, height, fps, url, props })
}

/// A stream's URL as Composer's Camera Test makes it. `url` is the real one (for copying and
/// opening); `shown` has the login masked.
pub async fn camera_url(app: &Arc<App>, a: CameraStreamArgs) -> AppResult<Value> {
    let f = find_stream(app, a).await?;
    Ok(json!({
        "stream": f.stream.name(), "width": f.width, "height": f.height, "fps": f.fps,
        "url": f.url, "shown": mask_url_credentials(&f.url),
    }))
}

/// The same, without the real URL: for the assistant.
pub fn for_assistant(mut v: Value) -> Value {
    if let Some(m) = v.as_object_mut() {
        m.remove("url");
    }
    v
}

/// Composer's Test for a snapshot: fetch the image the snapshot URL serves, as a data URL. The
/// camera is asked from this computer, so this also says whether the camera can be reached.
pub async fn camera_snapshot(app: &Arc<App>, mut a: CameraStreamArgs) -> AppResult<Value> {
    a.stream = "snapshot".into();
    let f = find_stream(app, a).await?;
    let shown = mask_url_credentials(&f.url);
    // Cameras on a home network mostly have self-signed certificates.
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(8))
        .tls_danger_accept_invalid_certs(true)
        .build()
        .map_err(|e| AppError::Other(e.to_string()))?;
    let mut req = client.get(&f.url);
    let p = &f.props;
    if p.flag("authentication_required") && p.get("authentication_type").eq_ignore_ascii_case("basic") && !p.get("username").is_empty() {
        req = req.basic_auth(p.get("username"), Some(p.get("password")));
    }
    let r = req.send().await.map_err(|e| {
        let why = if e.is_timeout() { "it didn't answer in 8 s".to_string() } else { mask_url_credentials(&e.to_string()) };
        AppError::Other(format!("Couldn't reach the camera at {shown}: {why}"))
    })?;
    let status = r.status();
    if !status.is_success() {
        let hint = if status.as_u16() == 401 { " (it refused the login)" } else { "" };
        return Err(AppError::Other(format!("The camera answered {status}{hint}.")));
    }
    let kind = r.headers().get(reqwest::header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or("image/jpeg").to_string();
    let kind = kind.split(';').next().unwrap_or("image/jpeg").trim().to_string();
    if !kind.starts_with("image/") {
        return Err(AppError::Other(format!("The camera didn't send an image (it sent {kind}).")));
    }
    let bytes = r.bytes().await.map_err(|e| AppError::Other(format!("The image didn't arrive: {e}")))?;
    if bytes.len() > MAX_SNAPSHOT {
        return Err(AppError::Other("The camera sent an image over 8 MB.".into()));
    }
    use base64::Engine as _;
    let image = format!("data:{kind};base64,{}", base64::engine::general_purpose::STANDARD.encode(&bytes));
    Ok(json!({ "image": image, "width": f.width, "height": f.height, "bytes": bytes.len(), "shown": shown }))
}

/// Blank every value under a key naming a password, and passwords inside URLs, in a reply
/// going to the assistant.
pub fn hide_passwords(v: &mut Value) {
    match v {
        Value::Object(m) => {
            for (k, x) in m.iter_mut() {
                if k.to_ascii_lowercase().contains("password") && !x.is_null() {
                    *x = json!("(hidden)");
                } else {
                    hide_passwords(x);
                }
            }
        }
        Value::Array(a) => a.iter_mut().for_each(hide_passwords),
        Value::String(s) if s.to_ascii_lowercase().contains("password=") => *s = mask_url_credentials(s),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn props(pairs: &[(&str, &str)]) -> Props {
        Props(pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect())
    }

    #[test]
    fn urls_are_built_like_composers_camera_test() {
        let p = props(&[("address", "192.168.1.107"), ("http_port", "80"), ("https_port", "443"), ("rtsp_port", "554")]);
        let q = "wps-cgi/jpg/image.cgi?camera=7&username=viewer&password=secret";
        assert_eq!(stream_url(&p, Stream::Snapshot, q), format!("http://192.168.1.107:80/{q}"));
        assert_eq!(stream_url(&p, Stream::Video, "/h264"), "rtsp://192.168.1.107:554/h264");
        let https = props(&[("address", "cam.local"), ("https_port", "8443"), ("use_https", "True")]);
        assert_eq!(stream_url(&https, Stream::Mjpeg, "video.mjpg"), "https://cam.local:8443/video.mjpg");
        // A whole URL from the driver is used as it is.
        assert_eq!(stream_url(&p, Stream::Mjpeg, "http://other/x"), "http://other/x");
    }

    #[test]
    fn video_follows_the_drivers_modes() {
        let caps = |m: &str| BTreeMap::from([("modes".to_string(), m.to_string())]);
        assert!(!has_video(&modes(&caps("SNAPSHOT, MJPEG"))));
        assert!(has_video(&modes(&caps("SNAPSHOT,MJPEG,H264"))));
        assert!(!has_video(&modes(&BTreeMap::new())));
    }

    #[test]
    fn the_password_never_leaves() {
        let reply = json!({ "address": "10.0.0.5", "username": "viewer", "password": "secret", "aspect_ratios_list": "16x9,4x3" });
        let v = view(379, 378, &Props::from(&reply), &BTreeMap::new());
        let text = v.to_string();
        assert!(!text.contains("secret"));
        assert_eq!(v["settings"]["has_password"], json!(true));
        assert_eq!(v["settings"]["aspect_ratios"], json!(["16x9", "4x3"]));
        assert_eq!(for_assistant(json!({ "url": "http://x/?password=secret", "shown": "masked" })), json!({ "shown": "masked" }));
        let mut reply = json!({ "password": "secret", "list": [{ "q": "cgi?camera=2&password=secret" }] });
        hide_passwords(&mut reply);
        assert!(!reply.to_string().contains("secret"));
    }
}
