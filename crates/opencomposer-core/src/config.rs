//! Settings persisted as JSON in the app's data directory.

use std::path::{Path, PathBuf};

use std::collections::BTreeMap;

use serde::{Deserialize, Deserializer, Serialize, de::DeserializeOwned};

pub const DEFAULT_MCP_PORT: u16 = 7710;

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
    pub directors: Vec<c4_site::Site>,
    pub active_director: Option<String>,
    pub mcp: McpConfig,
    pub agent: AgentConfig,
    /// Absent in configs written before self-update existed.
    #[serde(default)]
    pub updates: UpdatesConfig,
    /// The app version last seen at launch, to show a one-time "What's new" after an update.
    #[serde(default)]
    pub last_seen_version: Option<String>,
    /// How the window looks. A part this build can't read falls back to its default rather than
    /// failing the whole config.
    #[serde(default, deserialize_with = "lenient")]
    pub appearance: Appearance,
    /// Scheduled driver updates (off unless turned on).
    #[serde(default)]
    pub driver_updates: DriverUpdatesConfig,
    /// The header on printed and exported reports.
    #[serde(default)]
    pub reports: ReportsConfig,
    /// Driver projects being developed on this computer (Drivers › My driver projects).
    #[serde(default, deserialize_with = "lenient")]
    pub driver_projects: Vec<DriverProject>,
    /// Show Snap One service status beside cloud-backed actions and in Settings.
    #[serde(default = "default_true")]
    pub service_status: bool,
    /// Where Network › Speed test measures the internet.
    #[serde(default, deserialize_with = "lenient")]
    pub speed_test: SpeedTestConfig,
    /// The first-run setup was finished or skipped (Settings › Run setup again clears it).
    #[serde(default)]
    pub setup_done: bool,
    /// The site that was active when the demo opened, to go back to when it closes. Not saved:
    /// the demo isn't either.
    #[serde(skip)]
    pub demo_return: Option<String>,
}

/// The public endpoint the internet speed test uses: a preset (`cloudflare`, `ovh`) or
/// `custom` with the person's own URLs. See `speedtest.rs`.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct SpeedTestConfig {
    pub endpoint: String,
    /// For `custom`: a file to download, `{bytes}` standing for the size when the server takes one.
    #[serde(default)]
    pub download_url: String,
    /// For `custom`: where to POST data, if anywhere.
    #[serde(default)]
    pub upload_url: String,
}

impl Default for SpeedTestConfig {
    fn default() -> Self {
        Self { endpoint: "cloudflare".into(), download_url: String::new(), upload_url: String::new() }
    }
}

/// A driver folder on this computer that openComposer builds, installs and tests.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct DriverProject {
    /// Absolute path of the project folder.
    pub path: String,
    #[serde(default)]
    pub name: String,
    /// The user's own build command, run in the folder. Unset: the project's `make package`, or
    /// openComposer's packager for a folder with no build.
    #[serde(default)]
    pub build_command: Option<String>,
    /// The driver file name on the controller. Unset: the built package's name.
    #[serde(default)]
    pub filename: Option<String>,
    /// Set when the project is a clone of an Open C4 Drivers driver.
    #[serde(default)]
    pub registry: Option<RegistryLink>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct RegistryLink {
    /// The registry's driver id.
    pub id: String,
    /// The original repository, `owner/repo`.
    pub upstream: String,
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
    /// Look for a new build at launch and every few hours and download it in the background;
    /// installing waits for a click or a quit.
    pub auto_check: bool,
    /// A version the person chose to skip: not offered at launch again, never downloaded.
    #[serde(default)]
    pub skipped: Option<String>,
    /// Install an update downloaded in the background when the app quits normally, so the next
    /// launch is on it. Absent in configs written before background downloads.
    #[serde(default = "default_true")]
    pub install_on_quit: bool,
}

fn default_true() -> bool {
    true
}

impl Default for UpdatesConfig {
    fn default() -> Self {
        Self { auto_check: true, skipped: None, install_on_quit: true }
    }
}

/// Settings › Appearance. The window reads it before its first paint (see
/// `commands::appearance_init_script`), so it never flashes the wrong mode. Each field is read
/// leniently: a value from a newer build falls back to that field's default.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Appearance {
    #[serde(default, deserialize_with = "lenient")]
    pub mode: ThemeMode,
    /// `#rrggbb`, or none for the built-in blue. The UI derives the hover, selection and text
    /// shades from it, adjusted to keep text readable in each mode.
    #[serde(default, deserialize_with = "lenient")]
    pub accent: Option<String>,
    #[serde(default, deserialize_with = "lenient")]
    pub density: Density,
    #[serde(default, deserialize_with = "lenient")]
    pub text_size: TextSize,
    /// Connection colours by kind (`hdmi`, `ir`, ...) as `#rrggbb`; a kind not listed keeps its
    /// default colour in each mode.
    #[serde(default, deserialize_with = "lenient")]
    pub connection_colors: BTreeMap<String, String>,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ThemeMode {
    /// Follow the operating system, live.
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Density {
    #[default]
    Comfortable,
    Compact,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TextSize {
    Small,
    #[default]
    Default,
    Large,
}

impl Appearance {
    /// Keep only real colours and plausible kind names, lower-cased.
    pub fn normalized(self) -> Self {
        let connection_colors = self
            .connection_colors
            .into_iter()
            .filter(|(k, _)| !k.is_empty() && k.len() <= 24 && k.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit()))
            .filter_map(|(k, v)| hex_color(&v).map(|v| (k, v)))
            .collect();
        Self { accent: self.accent.as_deref().and_then(hex_color), connection_colors, ..self }
    }

    /// The webview zoom for the text size. Zoom rather than a root font size, because the UI
    /// sizes its text in px.
    pub fn zoom(&self) -> f64 {
        match self.text_size {
            TextSize::Small => 0.9,
            TextSize::Default => 1.0,
            TextSize::Large => 1.15,
        }
    }
}

/// `#rgb` or `#rrggbb` (any case) as lower-case `#rrggbb`.
pub fn hex_color(s: &str) -> Option<String> {
    let h = s.trim().strip_prefix('#')?;
    if !h.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    match h.len() {
        6 => Some(format!("#{}", h.to_ascii_lowercase())),
        3 => Some(h.chars().flat_map(|c| [c, c]).fold(String::from("#"), |mut s, c| {
            s.push(c.to_ascii_lowercase());
            s
        })),
        _ => None,
    }
}

/// Deserialize a field, or fall back to its default when the value doesn't fit (an option a
/// newer build added), so an older build still starts with the rest of the config.
fn lenient<'de, D: Deserializer<'de>, T: DeserializeOwned + Default>(d: D) -> Result<T, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    Ok(T::deserialize(v).unwrap_or_default())
}

impl Default for Config {
    fn default() -> Self {
        Self {
            directors: vec![],
            active_director: None,
            mcp: McpConfig { port: DEFAULT_MCP_PORT, lan: true, token: new_token(), grants: vec![] },
            agent: AgentConfig { provider: Provider::Claude, claude_path: None, codex_path: None, model: None },
            appearance: Appearance::default(),
            updates: UpdatesConfig::default(),
            last_seen_version: None,
            reports: ReportsConfig::default(),
            driver_updates: DriverUpdatesConfig::default(),
            driver_projects: vec![],
            service_status: true,
            speed_test: SpeedTestConfig::default(),
            setup_done: false,
            demo_return: None,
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
        // The demo house lives for one run: it is never written.
        let mut kept = self.clone();
        kept.directors.retain(|d| !crate::demo::is_demo(d));
        if kept.active_director.as_deref().is_some_and(crate::demo::is_demo_id) {
            kept.active_director = self.demo_return.clone();
        }
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(&kept)?)?;
        restrict(&tmp);
        std::fs::rename(tmp, path)?;
        Ok(())
    }

    pub fn director(&self, id: &str) -> Option<&c4_site::Site> {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn install_on_quit_defaults_on_in_old_configs() {
        let mut v = serde_json::to_value(Config::default()).unwrap();
        v["updates"] = serde_json::json!({ "auto_check": false, "skipped": "0.3.12" });
        let c: Config = serde_json::from_value(v).unwrap();
        assert!(c.updates.install_on_quit);
        assert!(!c.updates.auto_check);
        assert_eq!(c.updates.skipped.as_deref(), Some("0.3.12"));
    }

    #[test]
    fn appearance_defaults_when_absent() {
        let mut v = serde_json::to_value(Config::default()).unwrap();
        v.as_object_mut().unwrap().remove("appearance");
        let c: Config = serde_json::from_value(v).unwrap();
        assert_eq!(c.appearance, Appearance::default());
    }

    #[test]
    fn appearance_from_a_newer_build_keeps_what_it_can() {
        let mut v = serde_json::to_value(Config::default()).unwrap();
        v["appearance"] = serde_json::json!({ "mode": "dark", "density": "cosy", "text_size": 3, "accent": "#0D9488", "future": true });
        let c: Config = serde_json::from_value(v).unwrap();
        assert_eq!(c.appearance.mode, ThemeMode::Dark);
        assert_eq!(c.appearance.density, Density::Comfortable);
        assert_eq!(c.appearance.text_size, TextSize::Default);
        assert_eq!(c.appearance.accent.as_deref(), Some("#0D9488"));
        // Something that isn't an object at all still leaves the config readable.
        let mut v = serde_json::to_value(Config::default()).unwrap();
        v["appearance"] = serde_json::json!("purple");
        assert_eq!(serde_json::from_value::<Config>(v).unwrap().appearance, Appearance::default());
    }

    #[test]
    fn appearance_normalized() {
        let a = Appearance {
            accent: Some("#0D9".into()),
            connection_colors: [("hdmi", "#AABBCC"), ("ir", "red"), ("Bad Key", "#000000"), ("zwave", "#12345")]
                .into_iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            ..Default::default()
        }
        .normalized();
        assert_eq!(a.accent.as_deref(), Some("#00dd99"));
        assert_eq!(a.connection_colors.len(), 1);
        assert_eq!(a.connection_colors["hdmi"], "#aabbcc");
        assert_eq!(Appearance { accent: Some("blue".into()), ..Default::default() }.normalized().accent, None);
        assert_eq!(hex_color(" #FfF "), Some("#ffffff".into()));
    }
}
