//! Turning root SSH on through the owner's Control4 account, for a controller that has
//! password SSH switched off — OS 4.2+ ships that way, and a dealer can switch it off on an
//! older box too.
//!
//! The password path (derived or factory, in [`super::authderive`]) can't open a box whose
//! SSH is off. Instead the controller's REST API authenticates the **owner's own Control4
//! account** (`POST /api/v1/jwt`), and a driver on the project runs Lua in the Director
//! process — which is root. So the bootstrap is:
//!
//!   1. the owner signs in with their Control4 account → a short-lived REST token;
//!   2. list the project's items, preferring those whose `control` is `lua_gen` and
//!      falling back to every item when the project has no Lua driver;
//!   3. post a `LUA_COMMANDS` call to every candidate to turn password SSH on - editing
//!      `sshd_config` on OS 4.2+ (openssh), a no-op on OS 3.x (dropbear already allows it).
//!      The command goes to every candidate because OS 4.3 sandboxes built-in agents: one
//!      item accepting the call does not mean its Lua ran;
//!   4. nudge the daemon (reload openssh, or make sure dropbear is running) so it takes
//!      effect.
//!
//! After that, [`super::ssh`] logs in with a password (and a revert can turn password auth
//! back off). This module stops at step 4 — it is the deliberate, owner-authorised way back
//! into a box the owner owns, not something run automatically; the caller reaches it only
//! when a plain login has already failed.
//!
//! What this module is **not**: it never stores or forwards the account password. The
//! password is passed in for the single sign-in request to the controller's own endpoint
//! and then dropped; callers must not log it.

use std::sync::{Arc, Mutex};

use serde::Deserialize;

use control4_soap::soap::web_tls_config_seen;

/// Control4's fixed Composer application key for the account sign-in. Not a secret of the
/// owner's — it identifies the client to the controller's auth endpoint.
pub const APPLICATION_KEY: &str = "78f6791373d61bea49fdb9fb8897f1f3af193f11";

/// The `control` value of a DriverWorks Lua driver. Its Lua runtime is the preferred way
/// to run the bootstrap because the built-in agents' Lua can be sandboxed (OS 4.3).
pub const LUA_DRIVER_CONTROL: &str = "lua_gen";

#[derive(Debug, thiserror::Error)]
pub enum BootstrapError {
    #[error("controller unreachable at {addr}: {source}")]
    Http { addr: String, source: reqwest::Error },
    #[error("account sign-in was refused (HTTP {status}); check the Control4 account email and password")]
    SignInRejected { status: u16 },
    #[error("the controller's sign-in reply had no token: {0}")]
    NoToken(String),
    #[error("no project items found to run the Lua bootstrap through")]
    NoWritableDriver,
    #[error("no driver accepted the Lua SSH bootstrap command ({tried} tried): {last}")]
    NoDriverAccepted { tried: usize, last: String },
    #[error("controller refused {what}: HTTP {status} {body}")]
    Status { what: String, status: u16, body: String },
    #[error("could not build the TLS client: {0}")]
    Client(String),
}

type Result<T, E = BootstrapError> = std::result::Result<T, E>;

/// The Lua that enables password SSH, whatever the controller runs. On OS 4.2+ (openssh) it
/// flips a `PasswordAuthentication no` line in `sshd_config` to `yes`; on OS 3.x / early 4.x
/// there is no `sshd_config` — the daemon is dropbear, which already allows passwords — so
/// the edit is guarded by the file's presence and simply does nothing. Pure `io`, matching
/// what the Director's Lua sandbox allows (no `os.execute`); process control is a separate
/// best-effort step, [`Bootstrap::kick_ssh`].
pub fn enable_ssh_lua() -> &'static str {
    r#"local path = '/etc/ssh/sshd_config'
local f = io.open(path, 'r')
if f then
  local lines = {}
  for line in f:lines() do
    if line:match('^%s*PasswordAuthentication%s+no') then
      lines[#lines+1] = 'PasswordAuthentication yes'
    else
      lines[#lines+1] = line
    end
  end
  f:close()
  local w = assert(io.open(path, 'w'))
  for _, l in ipairs(lines) do w:write(l, '\n') end
  w:close()
end
"#
}

/// Minimal percent-encoding for a fixed shell command placed in a query string: keep the
/// unreserved set and `/`, encode everything else (notably spaces). Enough for the handful
/// of commands [`Bootstrap::kick_ssh`] sends.
fn encode_query(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// The JSON body for the account sign-in. Built here (not inline) so a test can pin its
/// exact shape without a network call — and so the password lives in a `String` the
/// request owns and drops, never in a log line.
pub fn sign_in_body(email: &str, password: &str) -> String {
    serde_json::json!({
        "applicationkey": APPLICATION_KEY,
        "env": "Prod",
        "email": email,
        "pwd": password,
        "dev": false,
    })
    .to_string()
}

/// The JSON body for a `LUA_COMMANDS` call (synchronous).
pub fn lua_command_body(lua: &str) -> String {
    serde_json::json!({
        "command": "LUA_COMMANDS",
        "async": false,
        "tParams": { "COMMANDS": lua },
    })
    .to_string()
}

#[derive(Deserialize)]
struct TokenReply {
    token: Option<String>,
}

/// The token from a `/api/v1/jwt` reply, or an error naming what was missing.
pub fn parse_token(body: &str) -> Result<String> {
    let reply: TokenReply =
        serde_json::from_str(body).map_err(|_| BootstrapError::NoToken(trim(body)))?;
    reply.token.filter(|t| !t.is_empty()).ok_or_else(|| BootstrapError::NoToken(trim(body)))
}

#[derive(Deserialize)]
struct Item {
    id: Option<serde_json::Value>,
    control: Option<String>,
}

/// Normalise an item id from the REST reply (a number or a string) to text; empty and null
/// ids cannot address a command.
fn item_id(id: serde_json::Value) -> Option<String> {
    let id = match id {
        serde_json::Value::String(s) => s,
        other => other.to_string(),
    };
    (!id.is_empty() && id != "null").then_some(id)
}

/// The project item ids to try running the Lua bootstrap through, in project order: every
/// item whose `control` is `lua_gen`, or every item when the project has no Lua driver.
pub fn find_writable_drivers(items_json: &str) -> Result<Vec<String>> {
    let items: Vec<Item> = serde_json::from_str(items_json).unwrap_or_default();
    let mut lua = Vec::new();
    let mut all = Vec::new();
    for item in items {
        let Some(id) = item.id.and_then(item_id) else { continue };
        if item.control.as_deref() == Some(LUA_DRIVER_CONTROL) {
            lua.push(id.clone());
        }
        all.push(id);
    }
    let candidates = if lua.is_empty() { all } else { lua };
    if candidates.is_empty() {
        return Err(BootstrapError::NoWritableDriver);
    }
    Ok(candidates)
}

/// A controller reached with the owner's account token, ready to run the bootstrap.
pub struct Bootstrap {
    base: String,
    http: reqwest::Client,
    token: String,
    /// SHA-256 of the HTTPS certificate the controller presented, for the caller to pin.
    pub fingerprint: String,
}

impl Bootstrap {
    /// Sign in with the owner's Control4 account and hold the resulting token. `host` is an
    /// IP or name (port 443 assumed) or `host:port`. `pin`, when given, requires the
    /// controller's HTTPS cert to match (trust-on-first-use otherwise).
    ///
    /// `password` is used only for this one request and then dropped; it is never stored.
    /// `route` is how the controller is reached: directly, or through the site's proxy.
    pub async fn sign_in(host: &str, route: &c4_net::Route, email: &str, password: &str, pin: Option<&str>) -> Result<Self> {
        let (config, seen) = web_tls_config_seen(pin);
        let builder = reqwest::Client::builder().use_preconfigured_tls(config).timeout(std::time::Duration::from_secs(30));
        let http = route
            .http(builder)
            .and_then(|b| b.build())
            .map_err(|e| BootstrapError::Client(e.to_string()))?;
        let base = if host.contains(':') { format!("https://{host}") } else { format!("https://{host}:443") };

        let r = http
            .post(format!("{base}/api/v1/jwt"))
            .header("content-type", "application/json")
            .header("accept", "application/json")
            .body(sign_in_body(email, password))
            .send()
            .await
            .map_err(|source| BootstrapError::Http { addr: base.clone(), source })?;
        let status = r.status();
        let body = r.text().await.unwrap_or_default();
        if !status.is_success() {
            return Err(BootstrapError::SignInRejected { status: status.as_u16() });
        }
        let token = parse_token(&body)?;
        let fingerprint = fingerprint(&seen);
        Ok(Self { base, http, token, fingerprint })
    }

    async fn get(&self, path: &str, what: &str) -> Result<String> {
        let r = self
            .http
            .get(format!("{}{path}", self.base))
            .header("accept", "application/json")
            .header("authorization", format!("Bearer {}", self.token))
            .send()
            .await
            .map_err(|source| BootstrapError::Http { addr: self.base.clone(), source })?;
        self.body(r, what).await
    }

    async fn body(&self, r: reqwest::Response, what: &str) -> Result<String> {
        let status = r.status();
        let body = r.text().await.unwrap_or_default();
        if !status.is_success() {
            return Err(BootstrapError::Status { what: what.into(), status: status.as_u16(), body: trim(&body) });
        }
        Ok(body)
    }

    /// The ids of the project items to try running Lua through, preferred first.
    pub async fn writable_driver_ids(&self) -> Result<Vec<String>> {
        let items = self.get("/api/v1/items", "the item list").await?;
        find_writable_drivers(&items)
    }

    /// Run Lua in the Director via driver `id`. The Lua runs as root — the caller is
    /// responsible for proposing this through the approval flow.
    pub async fn run_lua(&self, id: &str, lua: &str) -> Result<()> {
        let r = self
            .http
            .post(format!("{}/api/v1/items/{id}/commands", self.base))
            .header("content-type", "application/json")
            .header("accept", "application/json")
            .header("authorization", format!("Bearer {}", self.token))
            .body(lua_command_body(lua))
            .send()
            .await
            .map_err(|source| BootstrapError::Http { addr: self.base.clone(), source })?;
        self.body(r, "the Lua command").await.map(|_| ())
    }

    /// Best-effort SSH process control through the sysman endpoint, run after the config
    /// edit. Reloads openssh so a changed `sshd_config` takes effect, and makes sure dropbear
    /// is up on boxes that use it. Only one of these applies on any given controller; the
    /// rest fail harmlessly, so errors are swallowed — the caller decides success by whether
    /// SSH then answers a login.
    async fn kick_ssh(&self) {
        for cmd in [
            "pkill -HUP sshd",
            "/control4/bin/sysman resume dropbear",
            "/etc/init.d/dropbear start",
        ] {
            let path = format!("/api/v1/sysman/ssh?command={}", encode_query(cmd));
            let _ = self.get(&path, "ssh control").await;
        }
    }

    /// The whole enable: post the password-SSH edit to every candidate item (an agent can
    /// accept the call while its sandbox drops the file write), then nudge the daemon.
    /// Self-detecting, so it works across eras; the caller signs in first, then logs in over
    /// SSH with a password afterward.
    pub async fn enable_password_ssh(&self) -> Result<()> {
        let ids = self.writable_driver_ids().await?;
        let lua = enable_ssh_lua();
        let mut accepted = 0usize;
        let mut last_error = None;
        for id in &ids {
            match self.run_lua(id, lua).await {
                Ok(()) => accepted += 1,
                Err(e) => last_error = Some(e),
            }
        }
        if accepted == 0 {
            let last = last_error.map(|e| e.to_string()).unwrap_or_default();
            return Err(BootstrapError::NoDriverAccepted { tried: ids.len(), last });
        }
        self.kick_ssh().await;
        Ok(())
    }
}

/// The fingerprint the pin-verifier recorded during the handshake (empty if none seen).
fn fingerprint(seen: &Arc<Mutex<Option<String>>>) -> String {
    seen.lock().unwrap().clone().unwrap_or_default()
}

fn trim(s: &str) -> String {
    s.trim().chars().take(300).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sign_in_body_has_the_fixed_shape() {
        let body = sign_in_body("me@example.com", "secret");
        let v: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(v["applicationkey"], APPLICATION_KEY);
        assert_eq!(v["env"], "Prod");
        assert_eq!(v["email"], "me@example.com");
        assert_eq!(v["pwd"], "secret");
        assert_eq!(v["dev"], false);
    }

    #[test]
    fn lua_body_is_synchronous_lua_commands() {
        let v: serde_json::Value = serde_json::from_str(&lua_command_body("print(1)")).unwrap();
        assert_eq!(v["command"], "LUA_COMMANDS");
        assert_eq!(v["async"], false);
        assert_eq!(v["tParams"]["COMMANDS"], "print(1)");
    }

    #[test]
    fn token_parsing() {
        assert_eq!(parse_token(r#"{"token":"abc.def.ghi"}"#).unwrap(), "abc.def.ghi");
        assert!(parse_token(r#"{"token":""}"#).is_err());
        assert!(parse_token(r#"{"error":"nope"}"#).is_err());
        assert!(parse_token("not json").is_err());
    }

    #[test]
    fn prefers_lua_drivers_over_other_items() {
        let json = r#"[
            {"id": 42, "name": "Living Room", "control": "light_v2"},
            {"id": 1327, "name": "Data Analytics Agent", "control": "lua_gen"},
            {"id": 9, "name": "Stations", "control": "lua_gen"}
        ]"#;
        assert_eq!(find_writable_drivers(json).unwrap(), vec!["1327", "9"]);
    }

    #[test]
    fn falls_back_to_every_item_when_no_lua_driver() {
        let json = r#"[
            {"id": 42, "name": "Living Room", "control": "light_v2"},
            {"id": 7, "name": "Thermostat"}
        ]"#;
        assert_eq!(find_writable_drivers(json).unwrap(), vec!["42", "7"]);
    }

    #[test]
    fn writable_driver_id_may_be_a_string() {
        let json = r#"[{"id": "uuid-1", "name": "Stations", "control": "lua_gen"}]"#;
        assert_eq!(find_writable_drivers(json).unwrap(), vec!["uuid-1"]);
    }

    #[test]
    fn no_items_is_an_error() {
        assert!(matches!(find_writable_drivers("[]"), Err(BootstrapError::NoWritableDriver)));
        let json = r#"[{"name": "No id", "control": "lua_gen"}]"#;
        assert!(matches!(find_writable_drivers(json), Err(BootstrapError::NoWritableDriver)));
    }

    #[tokio::test]
    async fn posts_to_every_candidate_even_after_success() {
        use std::sync::{Arc, Mutex};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let posted = Arc::new(Mutex::new(Vec::new()));
        let log = posted.clone();
        tokio::spawn(async move {
            while let Ok((mut sock, _)) = listener.accept().await {
                let log = log.clone();
                tokio::spawn(async move {
                    let mut buf = Vec::new();
                    let mut chunk = [0u8; 1024];
                    let end = loop {
                        let n = match sock.read(&mut chunk).await {
                            Ok(0) | Err(_) => return,
                            Ok(n) => n,
                        };
                        buf.extend_from_slice(&chunk[..n]);
                        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                            break pos + 4;
                        }
                    };
                    let head = String::from_utf8_lossy(&buf[..end]).to_string();
                    let path = head.lines().next().and_then(|l| l.split_whitespace().nth(1)).unwrap_or_default().to_string();
                    let body_len = head.lines().find_map(|l| {
                        let (k, v) = l.split_once(':')?;
                        if k.eq_ignore_ascii_case("content-length") { v.trim().parse::<usize>().ok() } else { None }
                    }).unwrap_or(0);
                    while buf.len() < end + body_len {
                        let n = match sock.read(&mut chunk).await {
                            Ok(0) | Err(_) => break,
                            Ok(n) => n,
                        };
                        buf.extend_from_slice(&chunk[..n]);
                    }
                    if path.starts_with("/api/v1/items/") && path.ends_with("/commands") {
                        log.lock().unwrap().push(path.clone());
                    }
                    let (status, body) = if path == "/api/v1/items" {
                        ("200 OK", r#"[{"id": 2, "control": "lua_gen"}, {"id": 3, "control": "lua_gen"}, {"id": 4, "control": "lua_gen"}]"#)
                    } else if path == "/api/v1/items/2/commands" {
                        ("500 Internal Server Error", "{}")
                    } else {
                        ("200 OK", "{}")
                    };
                    let reply = format!(
                        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = sock.write_all(reply.as_bytes()).await;
                    let _ = sock.shutdown().await;
                });
            }
        });

        let boot = Bootstrap {
            base: format!("http://{addr}"),
            http: reqwest::Client::builder().no_proxy().build().unwrap(),
            token: "test".into(),
            fingerprint: String::new(),
        };
        boot.enable_password_ssh().await.unwrap();

        assert_eq!(
            *posted.lock().unwrap(),
            [
                "/api/v1/items/2/commands",
                "/api/v1/items/3/commands",
                "/api/v1/items/4/commands"
            ]
        );
    }

    #[test]
    fn enable_lua_targets_password_auth_and_is_guarded() {
        let lua = enable_ssh_lua();
        assert!(lua.contains("sshd_config"));
        assert!(lua.contains("PasswordAuthentication yes"));
        // Guarded so it is a harmless no-op on dropbear boxes that have no sshd_config.
        assert!(lua.contains("io.open(path, 'r')"));
    }

    #[test]
    fn query_encoding_escapes_spaces_and_keeps_paths() {
        assert_eq!(encode_query("pkill -HUP sshd"), "pkill%20-HUP%20sshd");
        assert_eq!(
            encode_query("/control4/bin/sysman resume dropbear"),
            "/control4/bin/sysman%20resume%20dropbear"
        );
    }
}
