//! Settings persisted as JSON in the app's data directory.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub const DEFAULT_MCP_PORT: u16 = 7710;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AccessMode {
    /// Every tool that changes the project is refused.
    ReadOnly,
    /// Writes pause for an approval card showing the predicted diff.
    Approve,
    /// Writes apply at once, no approval card — for a controller you own and trust.
    Auto,
    /// Every write applies at once, including the undo, driver-swap and scene-import batches
    /// `Auto` still shows a card for. For unattended automation (the container server), where
    /// nobody is there to click and the ticket is the owner's OK. Still logged.
    Bypass,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SavedDirector {
    pub id: String,
    pub name: String,
    pub host: String,
    /// SHA-256 of the controller's TLS certificate, pinned on first connect.
    pub fingerprint: Option<String>,
    pub mode: AccessMode,
    /// Use the controller's web API (driver files). Asking it for a token changes
    /// nothing, but it can be switched off per Director.
    #[serde(default = "yes")]
    pub web_api: bool,
    /// Web API address when it isn't `host:443` (a Virtual Director serves it on
    /// 127.0.0.1:8443 of its own PC).
    #[serde(default)]
    pub web_api_addr: Option<String>,
    #[serde(default)]
    pub web_api_fingerprint: Option<String>,
}

fn yes() -> bool {
    true
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct McpConfig {
    pub port: u16,
    /// Listen on all interfaces (token still required) instead of loopback only.
    pub lan: bool,
    pub token: String,
    /// Clients that signed in with OAuth (see `oauth.rs`), each revocable.
    #[serde(default)]
    pub grants: Vec<Grant>,
}

/// An MCP client signed in through the browser and approved in the app. Only hashes of
/// its tokens are kept.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Grant {
    pub id: String,
    pub client_name: String,
    pub access_hash: String,
    pub refresh_hash: String,
    pub created: chrono::DateTime<chrono::Utc>,
    #[serde(default)]
    pub last_used: Option<chrono::DateTime<chrono::Utc>>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Provider {
    Claude,
    Codex,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AgentConfig {
    pub provider: Provider,
    /// Explicit CLI paths; when unset the usual install locations are searched.
    pub claude_path: Option<String>,
    pub codex_path: Option<String>,
    pub model: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Config {
    pub directors: Vec<SavedDirector>,
    pub active_director: Option<String>,
    pub mcp: McpConfig,
    pub agent: AgentConfig,
    /// Absent in configs written before self-update existed.
    #[serde(default)]
    pub updates: UpdatesConfig,
    /// The app version last seen at launch, to show a one-time "What's new" after an update.
    #[serde(default)]
    pub last_seen_version: Option<String>,
    /// Scheduled driver updates (off unless turned on).
    #[serde(default)]
    pub driver_updates: DriverUpdatesConfig,
    /// The header on printed and exported reports.
    #[serde(default)]
    pub reports: ReportsConfig,
}

/// Who prepared a report: shown in its header.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ReportsConfig {
    #[serde(default)]
    pub dealer: String,
    /// Phone, email or website, under the name.
    #[serde(default)]
    pub contact: String,
    /// A `data:` URL of the logo image, so reports need no file to render.
    #[serde(default)]
    pub logo: Option<String>,
}

/// Check every Director's drivers for updates on a schedule and propose them in one approval
/// (applied at once on an Auto or Bypass Director). See `driver_updates.rs`.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct DriverUpdatesConfig {
    #[serde(default)]
    pub auto: bool,
    #[serde(default = "default_driver_update_hours")]
    pub every_hours: u32,
    /// When the last scheduled check ran, so a restart doesn't run it again early.
    #[serde(default)]
    pub last_run: Option<chrono::DateTime<chrono::Utc>>,
}

fn default_driver_update_hours() -> u32 {
    24
}

impl Default for DriverUpdatesConfig {
    fn default() -> Self {
        Self { auto: false, every_hours: default_driver_update_hours(), last_run: None }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct UpdatesConfig {
    /// Look for a new build at launch and every few hours; installing always waits for a click.
    pub auto_check: bool,
    /// A version the person chose to skip: not offered at launch again.
    #[serde(default)]
    pub skipped: Option<String>,
}

impl Default for UpdatesConfig {
    fn default() -> Self {
        Self { auto_check: true, skipped: None }
    }
}

impl Default for Config {
    fn default() -> Self {
        Self {
            directors: vec![],
            active_director: None,
            mcp: McpConfig { port: DEFAULT_MCP_PORT, lan: true, token: new_token(), grants: vec![] },
            agent: AgentConfig { provider: Provider::Claude, claude_path: None, codex_path: None, model: None },
            updates: UpdatesConfig::default(),
            last_seen_version: None,
            reports: ReportsConfig::default(),
            driver_updates: DriverUpdatesConfig::default(),
        }
    }
}

pub fn new_token() -> String {
    let mut b = [0u8; 24];
    rand::fill(&mut b);
    hex::encode(b)
}

#[derive(Clone, Debug)]
pub struct Paths {
    pub data: PathBuf,
}

impl Paths {
    /// `OPENCOMPOSER_DATA` overrides the location (tests, side-by-side instances).
    pub fn resolve() -> anyhow::Result<Self> {
        let data = match std::env::var_os("OPENCOMPOSER_DATA") {
            Some(d) => PathBuf::from(d),
            None => directories::ProjectDirs::from("com", "openComposer", "openComposer")
                .ok_or_else(|| anyhow::anyhow!("no home directory to keep settings in"))?
                .data_dir()
                .to_path_buf(),
        };
        for d in [&data, &data.join("backups"), &data.join("agent"), &data.join("logs")] {
            std::fs::create_dir_all(d)?;
        }
        Ok(Self { data })
    }
    pub fn config(&self) -> PathBuf {
        self.data.join("config.json")
    }
    /// Where the rolling diagnostic log is written, so it can be grabbed from the UI.
    pub fn logs(&self) -> PathBuf {
        self.data.join("logs")
    }
    pub fn identity(&self) -> PathBuf {
        self.data.join("identity.bin")
    }
    pub fn backups(&self) -> PathBuf {
        self.data.join("backups")
    }
    /// The agent's working directory: kept apart from anything of the user's.
    pub fn agent(&self) -> PathBuf {
        self.data.join("agent")
    }
}

impl Config {
    pub fn load(path: &Path) -> Self {
        let Ok(bytes) = std::fs::read(path) else { return Self::default() }; // no file yet: fresh start
        match serde_json::from_slice(&bytes) {
            Ok(cfg) => cfg,
            Err(e) => {
                // A config that EXISTS but won't parse must not be silently discarded: falling
                // back to Default rotates the MCP token and drops saved Directors. Keep a copy so
                // the token/fingerprints are recoverable (this already bit us once, on an unknown
                // `mode` variant from a newer build read by an older one).
                let bad = path.with_extension("json.bad");
                let _ = std::fs::write(&bad, &bytes);
                eprintln!("config at {} did not parse ({e}); kept a copy at {} and started fresh", path.display(), bad.display());
                Self::default()
            }
        }
    }

    pub fn save(&self, path: &Path) -> anyhow::Result<()> {
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(self)?)?;
        restrict(&tmp);
        std::fs::rename(tmp, path)?;
        Ok(())
    }

    pub fn director(&self, id: &str) -> Option<&SavedDirector> {
        self.directors.iter().find(|d| d.id == id)
    }
}

/// Owner-only permissions for files that hold the MCP token or key material.
pub fn restrict(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    }
    #[cfg(not(unix))]
    let _ = path;
}
