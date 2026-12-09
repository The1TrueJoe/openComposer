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

use std::time::Duration;

use crate::USER_AGENT;
use crate::soap::{Identity, SoapError, tls_config};

#[derive(Debug, thiserror::Error)]
pub enum BrokerError {
    #[error(transparent)]
    Tls(#[from] SoapError),
    #[error("controller web API unreachable at {addr}: {source}")]
    Http { addr: String, source: reqwest::Error },
    #[error("controller refused {what}: HTTP {status} {body}")]
    Status { what: String, status: u16, body: String },
    #[error("controller did not issue a token: {0}")]
    NoToken(String),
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

impl Broker {
    /// `addr` is `host` (port 443) or `host:port`.
    pub async fn connect(addr: &str, identity: &Identity, pin: Option<&str>) -> Result<Self> {
        let (config, seen) = tls_config(identity, pin)?;
        let http = reqwest::Client::builder()
            .use_preconfigured_tls(config)
            .user_agent(USER_AGENT)
            .timeout(Duration::from_secs(120))
            .build()
            .map_err(|source| BrokerError::Http { addr: addr.into(), source })?;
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
        let enc: String = name
            .bytes()
            .map(|b| match b {
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' => (b as char).to_string(),
                _ => format!("%{b:02X}"),
            })
            .collect();
        format!("{}/api/v1/drivers/files/{enc}{suffix}", self.base)
    }

    /// Metadata for an installed driver file, or `None` if the controller doesn't have it.
    pub async fn driver_info(&self, name: &str) -> Result<Option<serde_json::Value>> {
        let r = self.http.get(self.url(name, "/info")).bearer_auth(&self.token).send().await.map_err(|e| self.http_err(e))?;
        match r.status().as_u16() {
            404 => Ok(None),
            s if (200..300).contains(&s) => Ok(r.json().await.ok()),
            s => Err(BrokerError::Status { what: format!("info for {name}"), status: s, body: trim(&r.text().await.unwrap_or_default()) }),
        }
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
            if let Ok(serde_json::Value::Array(a)) = r.json().await {
                out.extend(a);
            }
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

    /// An item's live variables (`GET /api/v1/items/:id/variables`) — the state bus. For a room
    /// this carries now-playing and the selected source (ids in `crate::broker::room_var`).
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
        const TIMEOUT_SECS: u64 = 600; // what Composer gives the controller
        let uuid = self.director_uuid().await?;
        let r = self
            .http
            .get(format!("{}/api/v1/sysman/snapshot", self.base))
            .query(&[("timeout", TIMEOUT_SECS.to_string()), ("uuid", uuid.clone())])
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
        let bytes = r.bytes().await.map_err(|e| self.http_err(e))?.to_vec();
        Ok((snapshot_file_name(disposition.as_deref(), &uuid), bytes))
    }

    fn http_err(&self, source: reqwest::Error) -> BrokerError {
        BrokerError::Http { addr: self.base.clone(), source }
    }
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
    use super::snapshot_file_name;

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
