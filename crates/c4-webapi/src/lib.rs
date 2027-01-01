//! The controller's REST "broker" (Node.js; HTTPS 443 on a controller, 127.0.0.1:8443
//! for the Windows Virtual Director). Used for what c4soap doesn't carry: driver files and
//! log snapshots (see [`Broker::snapshot`]).
//!
//! Auth: `POST /api/v1/localjwt` over mutual TLS with a client certificate the
//! controller trusts returns `{"token": <JWT>}` (RS256, signed by the controller,
//! `Permissions: /director,/sysman`, valid 24 h). Protected routes take it as a bearer
//! token. Issuing a token changes nothing on the controller.
//!
//! Driver files: `GET /api/v1/drivers/files/<name>/info` (404 when absent),
//! `GET /api/v1/drivers/files/<name>` (download), `PUT` same path with the file as the
//! raw body (install; the broker tells Director's driver-update agent to rescan), `DELETE`
//! same path (removes the file from the controller's driver folder; a name it doesn't have
//! answers ENOENT).
//!
//! Authentication is the caller's Director identity and certificate pin
//! ([`c4_soap::soap::Identity`]); the caller also names itself with a User-Agent.

use std::time::Duration;

use c4_soap::soap::{Identity, SoapError, tls_config};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};

#[derive(Debug, thiserror::Error)]
pub enum BrokerError {
    #[error(transparent)]
    Tls(#[from] SoapError),
    #[error(transparent)]
    Route(#[from] c4_net::RouteError),
    #[error("controller web API unreachable at {addr}: {source}")]
    Http { addr: String, source: reqwest::Error },
    #[error("the controller returned invalid metadata for {what}")]
    Metadata { what: String },
    #[error("controller refused {what}: HTTP {status} {body}")]
    Status { what: String, status: u16, body: String },
    #[error("controller did not issue a token: {0}")]
    NoToken(String),
    #[error("The controller's log snapshot is too large to read here. Free space in its logs and try again.")]
    ArchiveTooLarge,
    #[error("the controller's {what} has no {field}")]
    Missing { what: &'static str, field: &'static str },
}

pub type Result<T, E = BrokerError> = std::result::Result<T, E>;

pub struct Broker {
    base: String,
    http: reqwest::Client,
    token: String,
    /// SHA-256 of the HTTPS certificate presented (separate from the port 5021 one).
    pub fingerprint: String,
}

// File presence determines whether an upload is safe. Never interpret a bad
// response or a partial inventory as permission to install over another file.
fn driver_info_reply(name: &str, status: u16, body: &[u8]) -> Result<Option<serde_json::Value>> {
    let what = format!("info for {name}");
    match status {
        404 => Ok(None),
        200..=299 => serde_json::from_slice::<serde_json::Value>(body).ok()
            .filter(|v| v["filename"].as_str().is_some_and(|f| f.eq_ignore_ascii_case(name)))
            .map(Some).ok_or(BrokerError::Metadata { what }),
        _ => Err(BrokerError::Status { what, status, body: trim(&String::from_utf8_lossy(body)) }),
    }
}

fn driver_list_reply(body: &[u8]) -> Result<Vec<serde_json::Value>> {
    serde_json::from_slice::<Vec<serde_json::Value>>(body).ok()
        .filter(|files| files.iter().all(|f| f["filename"].as_str().is_some_and(|s| !s.trim().is_empty())))
        .ok_or_else(|| BrokerError::Metadata { what: "the driver list".into() })
}

impl Broker {
    /// `addr` is `host` (port 443) or `host:port`; `user_agent` is how the caller names itself.
    pub async fn connect(addr: &str, identity: &Identity, pin: Option<&str>, user_agent: &str) -> Result<Self> {
        Self::connect_via(&c4_net::Route::Direct, addr, identity, pin, user_agent).await
    }

    /// [`Self::connect`] by `route`: directly, or through the site's proxy.
    pub async fn connect_via(route: &c4_net::Route, addr: &str, identity: &Identity, pin: Option<&str>, user_agent: &str) -> Result<Self> {
        let (config, seen) = tls_config(identity, pin)?;
        let http_err = |source| BrokerError::Http { addr: addr.into(), source };
        let builder = reqwest::Client::builder().use_preconfigured_tls(config).user_agent(user_agent).timeout(Duration::from_secs(120));
        let http = route.http(builder).map_err(http_err)?.build().map_err(http_err)?;
        let base = format!("https://{addr}");
        let r = http
            .post(format!("{base}/api/v1/localjwt"))
            .header("content-type", "application/json")
            .body("{}")
            .send()
            .await
            .map_err(|source| BrokerError::Http { addr: addr.into(), source })?;
        let status = r.status();
        let body = r.text().await.unwrap_or_default();
        if !status.is_success() {
            return Err(BrokerError::Status { what: "a token".into(), status: status.as_u16(), body: trim(&body) });
        }
        let token = serde_json::from_str::<serde_json::Value>(&body)
            .ok()
            .and_then(|v| v["token"].as_str().map(String::from))
            .ok_or_else(|| BrokerError::NoToken(trim(&body)))?;
        let fingerprint = seen.lock().unwrap().clone().unwrap_or_default();
        Ok(Self { base, http, token, fingerprint })
    }

    /// The bearer token (driver web tabs are opened with it, as Composer does).
    pub fn token(&self) -> &str {
        &self.token
    }

    fn url(&self, name: &str, suffix: &str) -> String {
        format!("{}/api/v1/drivers/files/{}{suffix}", self.base, encode(name))
    }

    /// Metadata for an installed driver file, or `None` if the controller doesn't have it.
    pub async fn driver_info(&self, name: &str) -> Result<Option<serde_json::Value>> {
        let r = self.http.get(self.url(name, "/info")).bearer_auth(&self.token).send().await.map_err(|e| self.http_err(e))?;
        driver_info_reply(name, r.status().as_u16(), &r.bytes().await.map_err(|e| self.http_err(e))?)
    }

    /// Every driver file installed on the controller (not proxies), with manufacturer,
    /// model, version and SDDP search types — the same list Composer reads.
    pub async fn list_drivers(&self) -> Result<Vec<serde_json::Value>> {
        let mut out = Vec::new();
        for agents in [false, true] {
            let q = format!(r#"{{"isProxy":false,"isAgent":{agents}}}"#);
            let r = self
                .http
                .get(format!("{}/api/v1/drivers/files", self.base))
                .query(&[("query", q.as_str())])
                .bearer_auth(&self.token)
                .send()
                .await
                .map_err(|e| self.http_err(e))?;
            if !r.status().is_success() {
                return Err(BrokerError::Status { what: "the driver list".into(), status: r.status().as_u16(), body: trim(&r.text().await.unwrap_or_default()) });
            }
            out.extend(driver_list_reply(&r.bytes().await.map_err(|e| self.http_err(e))?)?);
        }
        Ok(out)
    }

    /// An item's own icon as a data URL, when its driver package carries one (the broker
    /// inlines .c4z icons as base64; .c4i drivers point at Composer's stock images instead).
    pub async fn item_icon(&self, item: u32) -> Option<String> {
        let v: serde_json::Value = self
            .http
            .get(format!("{}/api/v1/items/{item}/icons", self.base))
            .bearer_auth(&self.token)
            .send()
            .await
            .ok()?
            .json()
            .await
            .ok()?;
        let first = v.as_array()?.first()?;
        (first["smallSource"] == "c4z")
            .then(|| first["smallImage"].as_str().map(|b| format!("data:image/png;base64,{b}")))
            .flatten()
    }

    /// Download a driver file (for complete backups).
    pub async fn download_driver(&self, name: &str) -> Result<Option<Vec<u8>>> {
        let r = self.http.get(self.url(name, "")).bearer_auth(&self.token).send().await.map_err(|e| self.http_err(e))?;
        match r.status().as_u16() {
            404 => Ok(None),
            s if (200..300).contains(&s) => Ok(Some(r.bytes().await.map_err(|e| self.http_err(e))?.to_vec())),
            s => Err(BrokerError::Status { what: format!("download of {name}"), status: s, body: trim(&r.text().await.unwrap_or_default()) }),
        }
    }

    /// Install (or replace) a driver file. Changes the controller: approval required.
    pub async fn install_driver(&self, name: &str, bytes: Vec<u8>) -> Result<()> {
        let r = self
            .http
            .put(self.url(name, ""))
            .bearer_auth(&self.token)
            .header("content-type", "application/octet-stream")
            .body(bytes)
            .send()
            .await
            .map_err(|e| self.http_err(e))?;
        if r.status().is_success() {
            Ok(())
        } else {
            Err(BrokerError::Status { what: format!("install of {name}"), status: r.status().as_u16(), body: trim(&r.text().await.unwrap_or_default()) })
        }
    }

    /// Delete a driver file from the controller. Changes the controller: approval required.
    /// Devices that run the file would lose it, so callers refuse files in use first.
    pub async fn delete_driver(&self, name: &str) -> Result<()> {
        let r = self.http.delete(self.url(name, "")).bearer_auth(&self.token).send().await.map_err(|e| self.http_err(e))?;
        if r.status().is_success() {
            Ok(())
        } else {
            Err(BrokerError::Status { what: format!("deletion of {name}"), status: r.status().as_u16(), body: trim(&r.text().await.unwrap_or_default()) })
        }
    }

    /// `GET /api/v1/<path>` as JSON with the bearer token — the read side of the media API.
    pub async fn get_json(&self, path: &str, what: &str) -> Result<serde_json::Value> {
        let r = self
            .http
            .get(format!("{}{path}", self.base))
            .bearer_auth(&self.token)
            .send()
            .await
            .map_err(|e| self.http_err(e))?;
        if !r.status().is_success() {
            return Err(BrokerError::Status { what: what.into(), status: r.status().as_u16(), body: trim(&r.text().await.unwrap_or_default()) });
        }
        r.json().await.map_err(|e| self.http_err(e))
    }

    /// A room's Watch/Listen source lists (`GET /api/v1/rooms/:id/media`) — the authoritative
    /// list of what a room can play, names and all, as Control4's own navigator shows it. This
    /// is where TuneIn and the other audio sources appear under `listen_devices`.
    pub async fn room_media(&self, room: u32) -> Result<serde_json::Value> {
        self.get_json(&format!("/api/v1/rooms/{room}/media"), "room media").await
    }

    /// Pinned favorites (`GET /api/v1/agents/ui_configuration/favorites/`) — including a user's
    /// saved TuneIn stations; each `path` is a menu or a `/rooms/:r/items/:i` pin.
    pub async fn favorites(&self) -> Result<serde_json::Value> {
        self.get_json("/api/v1/agents/ui_configuration/favorites/", "favorites").await
    }

    /// The navigators' configuration (`GET /api/v1/agents/ui_configuration`): per-room menus
    /// ("experiences") and the wallpaper settings the UI Configuration agent keeps.
    pub async fn ui_configuration(&self) -> Result<serde_json::Value> {
        self.get_json("/api/v1/agents/ui_configuration", "navigator configuration").await
    }

    /// Have every navigator load its configuration again (`POST /api/v1/refresh_navigators`, no
    /// body), Composer's File > Refresh Navigators. Changes nothing stored. Approval required.
    /// Route as used by the public C4-Tools project (github.com/bphillips09/C4-Tools).
    pub async fn refresh_navigators(&self) -> Result<()> {
        let r = self
            .http
            .post(format!("{}/api/v1/refresh_navigators", self.base))
            .bearer_auth(&self.token)
            .header("accept", "application/json")
            .send()
            .await
            .map_err(|e| self.http_err(e))?;
        if r.status().is_success() {
            Ok(())
        } else {
            Err(BrokerError::Status { what: "refreshing the navigators".into(), status: r.status().as_u16(), body: trim(&r.text().await.unwrap_or_default()) })
        }
    }

    /// Zero a Zigbee server's node health counters (reboots, outbound and inbound route
    /// failures), as Composer's Zigbee Health page does: `DELETE /api/v1/zigbee/:server/node_health`
    /// with the counters named in the body. Approval required. Untested on a controller.
    pub async fn reset_zigbee_counters(&self, server: u32) -> Result<()> {
        let body = serde_json::json!({ "counters": ZIGBEE_COUNTERS });
        let r = self
            .http
            .delete(format!("{}/api/v1/zigbee/{server}/node_health", self.base))
            .bearer_auth(&self.token)
            .json(&body)
            .send()
            .await
            .map_err(|e| self.http_err(e))?;
        if r.status().is_success() {
            Ok(())
        } else {
            Err(BrokerError::Status { what: "resetting the Zigbee counters".into(), status: r.status().as_u16(), body: trim(&r.text().await.unwrap_or_default()) })
        }
    }

    /// A file the controller serves (a wallpaper image): its content type and bytes.
    pub async fn get_file(&self, path: &str, what: &str) -> Result<(Option<String>, Vec<u8>)> {
        let r = self.http.get(format!("{}{path}", self.base)).bearer_auth(&self.token).send().await.map_err(|e| self.http_err(e))?;
        if !r.status().is_success() {
            return Err(BrokerError::Status { what: what.into(), status: r.status().as_u16(), body: String::new() });
        }
        let kind = r.headers().get(reqwest::header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).map(String::from);
        Ok((kind, r.bytes().await.map_err(|e| self.http_err(e))?.to_vec()))
    }

    /// Wallpapers on the controller, by file name: `default` (Control4's) or `custom` (added
    /// by a dealer), as Composer's UI Configuration agent lists them
    /// (`GET /api/v1/storage/media/wallpaper/onscreen/<folder>`).
    pub async fn wallpapers(&self, folder: &str) -> Result<Vec<String>> {
        let v = self.get_json(&format!("{WALLPAPERS}/{folder}"), "wallpapers").await?;
        Ok(v.as_array().into_iter().flatten().filter(|f| f["type"] == "file").filter_map(|f| f["name"].as_str().map(String::from)).collect())
    }

    /// Add (or replace) a custom wallpaper, as Composer's "Add Dealer Image" does
    /// (`PUT …/onscreen/custom/<name>?filetype=file`). Changes the controller: approval required.
    pub async fn put_wallpaper(&self, name: &str, bytes: Vec<u8>) -> Result<()> {
        let url = format!("{}{WALLPAPERS}/custom/{}?filetype=file", self.base, encode(name));
        let r = self.http.put(url).bearer_auth(&self.token).header("content-type", "application/octet-stream").body(bytes).send().await.map_err(|e| self.http_err(e))?;
        if r.status().is_success() {
            Ok(())
        } else {
            Err(BrokerError::Status { what: format!("upload of wallpaper {name}"), status: r.status().as_u16(), body: trim(&r.text().await.unwrap_or_default()) })
        }
    }

    /// Delete a custom wallpaper (`DELETE …/onscreen/custom/<name>`). Approval required.
    pub async fn delete_wallpaper(&self, name: &str) -> Result<()> {
        let url = format!("{}{WALLPAPERS}/custom/{}", self.base, encode(name));
        let r = self.http.delete(url).bearer_auth(&self.token).send().await.map_err(|e| self.http_err(e))?;
        if r.status().is_success() {
            Ok(())
        } else {
            Err(BrokerError::Status { what: format!("deletion of wallpaper {name}"), status: r.status().as_u16(), body: trim(&r.text().await.unwrap_or_default()) })
        }
    }

    /// An item's live variables (`GET /api/v1/items/:id/variables`) — the state bus. For a room
    /// this carries now-playing and the selected source (ids in [`room_var`]).
    pub async fn item_variables(&self, item: u32) -> Result<serde_json::Value> {
        self.get_json(&format!("/api/v1/items/{item}/variables"), "variables").await
    }

    /// The controller's id for its system manager: `directorUUID` from
    /// `GET /api/v1/director_info`, e.g. `c4:control4_ea5-home-000FFF000000`.
    pub async fn director_uuid(&self) -> Result<String> {
        let v = self.get_json("/api/v1/director_info", "director info").await?;
        v["directorUUID"].as_str().map(String::from).ok_or(BrokerError::Missing { what: "director info", field: "directorUUID" })
    }

    /// A controller snapshot: a zip of its log folders, including `director.log` and
    /// `driver_debug.log`, which live in RAM and are lost on a reboot.
    /// `GET /api/v1/sysman/snapshot?timeout=<s>&uuid=<directorUUID>` has the controller build
    /// it (15–20 s seen) and answers with the zip, `Content-Disposition` naming it. Composer's
    /// Tools › Device Logs › Download sends the same request, with `timeout=600` (seen in a
    /// controller's broker.log). Returns the file name and the bytes.
    pub async fn snapshot(&self) -> Result<(String, Vec<u8>)> {
        let uuid = self.director_uuid().await?;
        self.device_snapshot(None, &uuid).await
    }

    /// Another device's snapshot, which the controller fetches from that device's system
    /// manager and passes on: the same route with the device's `ip` and `uuid`
    /// (`c4:<model>-<mac>`, from its network identity), as Composer's Device Logs sends for a
    /// touch screen. `ip` is left out for the controller itself. Untested for a device other
    /// than the controller (no touch screen to try it on).
    pub async fn device_snapshot(&self, ip: Option<&str>, uuid: &str) -> Result<(String, Vec<u8>)> {
        self.fetch_snapshot(ip, uuid, usize::MAX).await
    }

    /// The controller's own snapshot, refused once it passes `limit` bytes.
    pub async fn bounded_snapshot(&self, limit: usize) -> Result<(String, Vec<u8>)> {
        let uuid = self.director_uuid().await?;
        self.fetch_snapshot(None, &uuid, limit).await
    }

    async fn fetch_snapshot(&self, ip: Option<&str>, uuid: &str, limit: usize) -> Result<(String, Vec<u8>)> {
        const TIMEOUT_SECS: u64 = 600; // what Composer gives the controller
        let mut query = vec![("timeout", TIMEOUT_SECS.to_string())];
        if let Some(ip) = ip.filter(|ip| !ip.trim().is_empty()) {
            query.push(("ip", ip.trim().to_string()));
        }
        query.push(("uuid", uuid.to_string()));
        let r = self
            .http
            .get(format!("{}/api/v1/sysman/snapshot", self.base))
            .query(&query)
            .bearer_auth(&self.token)
            // The controller's whole window, plus the transfer.
            .timeout(Duration::from_secs(TIMEOUT_SECS + 60))
            .send()
            .await
            .map_err(|e| self.http_err(e))?;
        if !r.status().is_success() {
            return Err(BrokerError::Status { what: "a snapshot".into(), status: r.status().as_u16(), body: trim(&r.text().await.unwrap_or_default()) });
        }
        let disposition = r.headers().get(reqwest::header::CONTENT_DISPOSITION).and_then(|v| v.to_str().ok()).map(String::from);
        let mut r = r;
        let mut bytes = Vec::new();
        while let Some(chunk) = r.chunk().await.map_err(|e| self.http_err(e))? {
            if chunk.len() > limit - bytes.len() { return Err(BrokerError::ArchiveTooLarge); }
            bytes.extend_from_slice(&chunk);
        }
        Ok((snapshot_file_name(disposition.as_deref(), uuid), bytes))
    }

    fn http_err(&self, source: reqwest::Error) -> BrokerError {
        BrokerError::Http { addr: self.base.clone(), source }
    }
}

/// What navigators ask the Identity agent for, per room and user (`GET_LOCATION_PREFERENCES`
/// with `IDS`, `LOCATION_ID` and `USERNAME`, as the controller's broker.log shows them asking).
pub const WALLPAPER_PREFS: &str = "wallpaper,user_wallpaper,use_user_wallpaper";

/// Where a room's wallpaper is served, from the Identity agent's `GET_LOCATION_PREFERENCES` reply: the
/// customer's own image when `use_user_wallpaper` is set, else the one the room was given.
/// The reply names files under `/media/wallpaper/`, which the controller serves at
/// `/wallpaper/`. None when the room has none (a hidden room answers with nothing).
pub fn wallpaper_path(prefs: &serde_json::Value) -> Option<String> {
    let text = |k: &str| prefs.get(k).and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty());
    let user = text("use_user_wallpaper").is_some_and(|v| v.eq_ignore_ascii_case("true") || v == "1");
    let file = if user { text("user_wallpaper").or_else(|| text("wallpaper")) } else { text("wallpaper") }?;
    let path = file.strip_prefix("/media").unwrap_or(file);
    // Only the controller's wallpaper folder, never a path that climbs out.
    (path.starts_with("/wallpaper/") && !path.contains("..")).then(|| path.to_string())
}

/// One menu a room's navigators show, from `ui_configuration()`'s `experiences`: its kind
/// (`watch`, `listen`, `lights`…), the room list it comes from, and what it lists, in order.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct LiveMenu {
    pub kind: String,
    pub list: Option<&'static str>,
    pub sources: Vec<LiveSource>,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct LiveSource {
    /// Item id; the controller's built-in sources (weather, digital media) sit near `u32::MAX`.
    pub id: u64,
    pub name: Option<String>,
    pub kind: Option<String>,
}

/// The room list (`RoomDeviceData`) each navigator menu draws from.
pub fn live_menu_list(kind: &str) -> Option<&'static str> {
    Some(match kind {
        "watch" => "OrderedWatchList",
        "listen" => "OrderedListenList",
        "lights" => "OrderedLightList",
        "comfort" => "OrderedComfortList",
        "security" => "OrderedSecurityList",
        "cameras" => "OrderedCameraList",
        "contactrelay" => "OrderedContactRelayList",
        "blinds" | "shades" => "OrderedBlindList",
        "pools" | "pool" => "OrderedPoolList",
        _ => return None,
    })
}

/// A room's menus as its navigators get them (an EA-1 on OS 3.3: one `experiences` entry per
/// room and menu, `sources.source` a list or one object). Menus listing nothing are left out.
pub fn room_menus(ui: &serde_json::Value, room: u32) -> Vec<LiveMenu> {
    use serde_json::Value;
    let many = |v: &Value| match v {
        Value::Array(a) => a.clone(),
        Value::Null => vec![],
        o => vec![o.clone()],
    };
    let num = |v: &Value| v.as_u64().or_else(|| v.as_str()?.parse().ok());
    let text = |v: &Value| v.as_str().map(str::trim).filter(|s| !s.is_empty()).map(String::from);
    ui["experiences"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|e| num(&e["room_id"]) == Some(room as u64))
        .filter_map(|e| {
            let kind = e["type"].as_str()?.to_string();
            let sources: Vec<LiveSource> = many(&e["sources"]["source"])
                .iter()
                .filter_map(|x| Some(LiveSource { id: num(&x["id"])?, name: text(&x["name"]), kind: text(&x["type"]) }))
                .collect();
            (!sources.is_empty()).then(|| LiveMenu { list: live_menu_list(&kind), kind, sources })
        })
        .collect()
}

/// Well-known room variable ids from `GET /api/v1/items/:roomId/variables`.
pub mod room_var {
    pub const CURRENT_SELECTED_DEVICE: u32 = 1000;
    pub const CURRENT_AUDIO_DEVICE: u32 = 1001;
    pub const CURRENT_MEDIA: u32 = 1005;
    pub const POWER_STATE: u32 = 1010;
    pub const CURRENT_VOLUME: u32 = 1011;
    pub const IS_MUTED: u32 = 1018;
}

/// The controller's wallpaper store; files in it are served at `/wallpaper/onscreen/<folder>/`.
const WALLPAPERS: &str = "/api/v1/storage/media/wallpaper/onscreen";

/// Everything but letters, digits, `-`, `_` and `.` is escaped.
const SEGMENT: &AsciiSet = &NON_ALPHANUMERIC.remove(b'-').remove(b'_').remove(b'.');

/// A file name as one URL path segment.
fn encode(name: &str) -> String {
    utf8_percent_encode(name, SEGMENT).to_string()
}

/// The node health counters Composer resets.
pub const ZIGBEE_COUNTERS: [&str; 3] = ["reboot.cumulative_count", "outbound_route_failures.cumulative_count", "inbound_route_failures.cumulative_count"];

fn trim(s: &str) -> String {
    s.chars().take(300).collect()
}

/// The snapshot's file name from its `Content-Disposition` (`attachment; filename=x.zip`),
/// kept to characters safe in a file name on any OS; one from the uuid when there is none.
fn snapshot_file_name(disposition: Option<&str>, uuid: &str) -> String {
    let safe = |s: &str| s.chars().map(|c| if c.is_ascii_alphanumeric() || "-_.".contains(c) { c } else { '_' }).collect::<String>();
    let given = disposition
        .and_then(|d| d.split(';').find_map(|p| p.trim().strip_prefix("filename=")))
        .map(|f| safe(f.trim_matches('"')))
        .filter(|f| !f.is_empty() && !f.starts_with('.'));
    given.unwrap_or_else(|| format!("snapshot-{}.zip", safe(uuid)))
}

#[cfg(test)]
mod tests {
    use super::{BrokerError, driver_info_reply, driver_list_reply, encode, room_menus, snapshot_file_name, wallpaper_path};

    #[test]
    fn only_a_missing_file_is_an_absent_driver() {
        let info = |status, body: &str| driver_info_reply("timer.c4z", status, body.as_bytes());
        assert_eq!(info(404, "missing").unwrap(), None);
        assert!(matches!(info(503, "busy"), Err(BrokerError::Status { status: 503, .. })));
        assert!(info(200, r#"{"filename":"Timer.c4z"}"#).unwrap().is_some());
        for bad in ["", "{", "null", "[]", "{}", r#"{"filename":"other.c4z"}"#] {
            assert!(matches!(info(200, bad), Err(BrokerError::Metadata { .. })), "{bad}");
        }
        assert!(driver_list_reply(b"[]").unwrap().is_empty());
        assert_eq!(driver_list_reply(br#"[{"filename":"a.c4z"}]"#).unwrap().len(), 1);
        for bad in ["{}", "[", "[null]", r#"[{"filename":"a.c4z"},{}]"#] {
            assert!(matches!(driver_list_reply(bad.as_bytes()), Err(BrokerError::Metadata { .. })), "{bad}");
        }
    }

    #[test]
    fn a_rooms_wallpaper_is_served_from_the_wallpaper_folder() {
        let prefs = |v| serde_json::from_value::<serde_json::Value>(v).unwrap();
        let stock = prefs(serde_json::json!({ "use_user_wallpaper": "False", "wallpaper": "/media/wallpaper/onscreen/default/3.0-l-ginkgo.jpg", "user_wallpaper": "/media/wallpaper/user/14.jpg" }));
        assert_eq!(wallpaper_path(&stock).as_deref(), Some("/wallpaper/onscreen/default/3.0-l-ginkgo.jpg"));
        let own = prefs(serde_json::json!({ "use_user_wallpaper": "True", "wallpaper": "/media/wallpaper/onscreen/default/a.jpg", "user_wallpaper": "/media/wallpaper/user/14.jpg" }));
        assert_eq!(wallpaper_path(&own).as_deref(), Some("/wallpaper/user/14.jpg"), "the customer's own image wins when chosen");
        assert_eq!(wallpaper_path(&serde_json::json!("")), None, "a hidden room answers with nothing");
        assert_eq!(wallpaper_path(&prefs(serde_json::json!({ "wallpaper": "/media/wallpaper/../../etc/passwd" }))), None);
        assert_eq!(wallpaper_path(&prefs(serde_json::json!({ "wallpaper": "/etc/passwd" }))), None);
    }

    #[test]
    fn a_rooms_menus_are_its_experiences_in_order() {
        let ui = serde_json::json!({ "experiences": [
            { "room_id": 14, "type": "watch", "sources": { "source": [{ "id": 354, "type": "HDMI" }, { "id": 475, "type": "HDMI" }] } },
            { "room_id": 14, "type": "comfort", "sources": { "source": { "id": 4294966306u64, "type": "SPECIAL_COMFORT_WEATHER" } } },
            { "room_id": 14, "type": "history" },
            { "room_id": 71, "type": "listen", "sources": { "source": [{ "id": 90, "name": "Stations" }] } },
        ]});
        let m = room_menus(&ui, 14);
        assert_eq!(m.iter().map(|x| (x.kind.as_str(), x.list)).collect::<Vec<_>>(), [("watch", Some("OrderedWatchList")), ("comfort", Some("OrderedComfortList"))]);
        assert_eq!(m[0].sources.iter().map(|s| s.id).collect::<Vec<_>>(), [354, 475]);
        assert_eq!(m[1].sources[0].id, 4294966306, "one source alone, not in a list");
        assert_eq!(room_menus(&ui, 71)[0].sources[0].name.as_deref(), Some("Stations"));
        assert!(room_menus(&serde_json::json!({}), 14).is_empty());
    }

    #[test]
    fn file_names_are_one_path_segment() {
        assert_eq!(encode("light_v2.c4z"), "light_v2.c4z");
        assert_eq!(encode("a b/c?.c4i"), "a%20b%2Fc%3F.c4i");
        assert_eq!(encode("caf\u{e9}~"), "caf%C3%A9%7E");
    }

    #[test]
    fn snapshot_names_come_from_the_controller_and_stay_plain() {
        let uuid = "c4:control4_ea5-home-000FFF000000";
        let name = |d| snapshot_file_name(d, uuid);
        assert_eq!(name(Some("attachment; filename=snapshot-x-2026-12-05-13-20-28.zip")), "snapshot-x-2026-12-05-13-20-28.zip");
        assert_eq!(name(Some("attachment; filename=\"a b.zip\"; size=10")), "a_b.zip");
        assert_eq!(name(Some("attachment; filename=../../x.zip")), "snapshot-c4_control4_ea5-home-000FFF000000.zip", "no path survives");
        assert_eq!(name(Some("attachment; filename=C:\\x.zip")), "C__x.zip");
        assert_eq!(name(Some("attachment; filename=..")), "snapshot-c4_control4_ea5-home-000FFF000000.zip");
        assert_eq!(name(None), "snapshot-c4_control4_ea5-home-000FFF000000.zip");
    }
}
