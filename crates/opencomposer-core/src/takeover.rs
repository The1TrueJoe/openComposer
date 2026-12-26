//! Taking over a controller the owner owns: install openComposer's CA so its client
//! certificate is trusted, driving the `c4_takeover` engine and this app's storage.
//!
//! The engine (SSH, the REST bootstrap, the CA, the cert-chain swap) lives in `c4-takeover`; this
//! module owns the *app* side: where the CA is kept (sealed, under the data dir, like the
//! client identity), adopting an existing "Gary tool" CA so issued certs chain to what a
//! controller already trusts, and the orchestration that an explicit, confirmed user
//! action calls.
//!
//! What this module is **not**: it is not exposed to the in-app agent or MCP, and nothing
//! here runs on its own. [`run`] writes to a controller and reboots it, so it happens only
//! when the owner triggers it for a controller they have OK'd — never against the
//! read-only EA-1 unless the owner says so, and never automatically. The owner's Control4
//! account password (OS 4.2+ only) is used for the one sign-in request and never stored.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use c4_dialect::{Dialect, TakeoverEra, Version};
use c4_takeover::{bootstrap::Bootstrap, ca::Ca, ssh, swap};
use serde::{Deserialize, Serialize};

use crate::state::{App, AppError, AppResult};

/// The common name openComposer issues its own client certificate under. Must start with
/// `Composer_` for a controller to accept it as a Composer client.
const COMPOSER_CN: &str = "Composer_openComposer";

/// The CA sealed at rest: its certificate (public, appended to controllers) and private
/// key (signs client certs — as sensitive as the client identity, so sealed the same way).
#[derive(Clone, Serialize, Deserialize)]
pub struct StoredCa {
    pub cert_pem: String,
    pub key_pem: String,
    /// Where it came from, for the UI ("generated" or a Gary folder path).
    pub label: String,
}

fn ca_path(app: &App) -> PathBuf {
    app.paths.data.join("ca.bin")
}

fn local_backups(app: &App) -> PathBuf {
    app.paths.data.join("ca-backups")
}

/// The stored CA, if openComposer has one yet.
pub fn stored_ca(app: &App) -> anyhow::Result<Option<StoredCa>> {
    match crate::certs::unseal(&ca_path(app))? {
        Some(bytes) => Ok(Some(serde_json::from_slice(&bytes)?)),
        None => Ok(None),
    }
}

fn save_ca(app: &App, ca: &StoredCa) -> anyhow::Result<()> {
    crate::certs::seal(&ca_path(app), &serde_json::to_vec(ca)?)
}

/// Load the stored CA, or generate a fresh one and store it. The fresh CA's cert is what a
/// first-time takeover appends to a controller's trust chains.
pub fn load_or_generate_ca(app: &App) -> AppResult<Ca> {
    if let Some(s) = stored_ca(app).map_err(AppError::from)? {
        return Ca::adopt(&s.cert_pem, &s.key_pem).map_err(|e| AppError::Other(e.to_string()));
    }
    let ca = Ca::generate("openComposer CA").map_err(|e| AppError::Other(e.to_string()))?;
    save_ca(
        app,
        &StoredCa {
            cert_pem: ca.cert_pem().to_string(),
            key_pem: ca.key_pem().to_string(),
            label: "generated".into(),
        },
    )
    .map_err(AppError::from)?;
    Ok(ca)
}

/// The MQTT signing keypair, sealed like the CA. Generated once and reused so the
/// certificate in the controller's `api.pem` keeps matching the key we sign tokens with.
#[derive(Clone, Serialize, Deserialize)]
struct StoredSigning {
    cert_pem: String,
    key_pem: String,
}

fn signing_path(app: &App) -> PathBuf {
    app.paths.data.join("mqtt.bin")
}

/// The MQTT signing keypair a takeover set up, if one did. Never generates one.
pub fn stored_signing(app: &App) -> AppResult<Option<c4_takeover::mqtt::Signing>> {
    match crate::certs::unseal(&signing_path(app)).map_err(AppError::from)? {
        Some(bytes) => {
            let s: StoredSigning = serde_json::from_slice(&bytes).map_err(|e| AppError::Other(e.to_string()))?;
            Ok(Some(c4_takeover::mqtt::Signing { cert_pem: s.cert_pem, key_pem: s.key_pem }))
        }
        None => Ok(None),
    }
}

fn load_or_generate_signing(app: &App) -> AppResult<c4_takeover::mqtt::Signing> {
    if let Some(s) = stored_signing(app)? {
        return Ok(s);
    }
    let s = c4_takeover::mqtt::generate().map_err(|e| AppError::Other(e.to_string()))?;
    crate::certs::seal(
        &signing_path(app),
        &serde_json::to_vec(&StoredSigning { cert_pem: s.cert_pem.clone(), key_pem: s.key_pem.clone() })
            .map_err(|e| AppError::Other(e.to_string()))?,
    )
    .map_err(AppError::from)?;
    Ok(s)
}

/// openComposer's durable SSH key, sealed like the CA and the MQTT key. Generated once and
/// installed into a controller's `authorized_keys` during takeover, so later SSH logins
/// (a revert, diagnostics, a re-run) need neither the Control4 account nor the MAC-derived
/// password — the key goes first in the login ladder.
#[derive(Clone, Serialize, Deserialize)]
struct StoredSshKey {
    private_pem: String,
    public_line: String,
}

fn ssh_key_path(app: &App) -> PathBuf {
    app.paths.data.join("sshkey.bin")
}

/// The stored SSH key, if openComposer has one yet: `(private-key PEM, public line)`.
fn stored_ssh_key(app: &App) -> AppResult<Option<(String, String)>> {
    match crate::certs::unseal(&ssh_key_path(app)).map_err(AppError::from)? {
        Some(bytes) => {
            let k: StoredSshKey =
                serde_json::from_slice(&bytes).map_err(|e| AppError::Other(e.to_string()))?;
            Ok(Some((k.private_pem, k.public_line)))
        }
        None => Ok(None),
    }
}

/// A root SSH login to a controller with openComposer's own key only, which takeover installed
/// ("Set up access"): never a password. For controller-side setup that isn't a takeover, such
/// as enrolling in openComposer's relay ([`crate::relay`]).
pub(crate) async fn key_login(app: &App, host: &str) -> AppResult<ssh::Ssh> {
    let Some((pem, _)) = stored_ssh_key(app)? else {
        return Err(AppError::Other(
            "openComposer has no SSH key yet: set up access to this controller first (Connect → Set up access)".into(),
        ));
    };
    let host = host.to_string();
    let shown = host.clone();
    tokio::task::spawn_blocking(move || {
        let s = ssh::Ssh::new(host, "root", ssh::Auth::KeyPem(pem));
        s.ok().then_some(s)
    })
    .await
    .ok()
    .flatten()
    .ok_or_else(|| {
        AppError::Other(format!(
            "couldn't log in to {shown} over SSH with openComposer's key: set up access to this controller first, \
             and check that SSH (port 22) is reachable from here"
        ))
    })
}

/// Hosts whose key login worked lately, so the file browser's many small reads don't each
/// pay for a test login first.
fn key_checked() -> &'static std::sync::Mutex<std::collections::HashMap<String, std::time::Instant>> {
    static M: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<String, std::time::Instant>>> = std::sync::OnceLock::new();
    M.get_or_init(Default::default)
}

/// [`key_login`], skipping the test login when the key worked on this host in the last five
/// minutes. A failure later still says what went wrong; the next call tests again.
pub(crate) async fn key_login_recent(app: &App, host: &str) -> AppResult<ssh::Ssh> {
    let fresh = key_checked().lock().unwrap().get(host).is_some_and(|t| t.elapsed() < std::time::Duration::from_secs(300));
    if fresh {
        if let Some((pem, _)) = stored_ssh_key(app)? {
            return Ok(ssh::Ssh::new(host, "root", ssh::Auth::KeyPem(pem)));
        }
    }
    let s = key_login(app, host).await?;
    key_checked().lock().unwrap().insert(host.to_string(), std::time::Instant::now());
    Ok(s)
}

/// Forget that the key worked on `host` (an SSH error since).
pub(crate) fn key_login_failed(host: &str) {
    key_checked().lock().unwrap().remove(host);
}

/// Root SSH for reads such as a full backup: the key a takeover from this computer installed,
/// else (OS 4.1 and older, where password SSH is on) the stock logins the takeover tries, from
/// the controller's MAC. Never the Control4 account. Says why when nothing logs in.
pub async fn read_login(app: &App, host: &str, era: TakeoverEra) -> Result<ssh::Ssh, String> {
    let key = stored_ssh_key(app).ok().flatten().map(|(pem, _)| pem);
    let had_key = key.is_some();
    let mac = if era == TakeoverEra::Modern {
        None
    } else {
        let h = host.to_string();
        tokio::task::spawn_blocking(move || c4_takeover::authderive::mac_for_host(&h)).await.ok().flatten()
    };
    let (host, era2) = (host.to_string(), era);
    let found = tokio::task::spawn_blocking(move || {
        let mut cands: Vec<(String, ssh::Auth)> = Vec::new();
        if let Some(pem) = key {
            cands.push(("root".into(), ssh::Auth::KeyPem(pem)));
        }
        if era2 != TakeoverEra::Modern {
            cands.extend(ssh::candidates(era2, None, mac.as_deref()));
        }
        ssh::first_working(&host, &cands)
    })
    .await
    .map_err(|e| e.to_string())?;
    found.ok_or_else(|| match (had_key, era) {
        (false, TakeoverEra::Modern) => "this controller (OS 4.2+) only takes SSH with openComposer's key, and there is none on this computer yet (Settings → Take over a controller installs one)".to_string(),
        (true, TakeoverEra::Modern) => "openComposer's SSH key didn't log in; take over the controller again to reinstall it".to_string(),
        _ => "no SSH login worked (openComposer's key, if any, and the controller's stock root logins); take over the controller to install openComposer's key".to_string(),
    })
}

/// Load openComposer's SSH key, or generate and seal a fresh one. Returns `(private-key PEM,
/// public line)`.
fn load_or_generate_ssh_key(app: &App) -> AppResult<(String, String)> {
    if let Some(k) = stored_ssh_key(app)? {
        return Ok(k);
    }
    let (private_pem, public_line) =
        ssh::generate_keypair("openComposer").map_err(|e| AppError::Other(e.to_string()))?;
    crate::certs::seal(
        &ssh_key_path(app),
        &serde_json::to_vec(&StoredSshKey {
            private_pem: private_pem.clone(),
            public_line: public_line.clone(),
        })
        .map_err(|e| AppError::Other(e.to_string()))?,
    )
    .map_err(AppError::from)?;
    Ok((private_pem, public_line))
}

/// What adopting a CA folder produced.
#[derive(Clone, Debug, Serialize)]
pub struct AdoptReport {
    /// The adopted CA's common name.
    pub ca_cn: String,
    /// The common name of the client certificate issued under it and now active.
    pub issued_cn: String,
}

/// Adopt an existing CA from a folder and become ready to connect with it: find the CA
/// certificate that has its private key in the folder (by content, under any file names —
/// an openssl/"Gary tool" folder names them `ca_cert.pem`/`ca.pem`, `public.pem`/
/// `private.key`, and so on), store it, then issue an openComposer client certificate under
/// it and set that as the active identity. Controllers that already trust this CA accept the
/// new certificate at once — nothing is written to any controller here. For a controller
/// that does not trust it yet, run the full takeover ([`run`]), which appends the CA first.
pub fn adopt_gary_ca(app: &App, folder: &Path) -> AppResult<AdoptReport> {
    // Store the folder's CA when it's present (cert + its private key), so a later refresh
    // can mint fresh client certs under it. Some folders carry only the client cert, not the
    // CA key — that's fine, `ca_cn` is then empty and we rely on the ready identity below.
    let adopted = Ca::from_dir(folder).ok();
    let ca_cn = adopted
        .as_ref()
        .map(|ca| {
            let _ = save_ca(
                app,
                &StoredCa {
                    cert_pem: ca.cert_pem().to_string(),
                    key_pem: ca.key_pem().to_string(),
                    label: format!("adopted from {}", folder.display()),
                },
            );
            ca.common_name().to_string()
        })
        .unwrap_or_default();

    // Prefer a ready client identity in the folder (a `composer.pem` + `composer.key`): no
    // minting, no password, and it works even when the CA's private key isn't in the folder.
    // Otherwise mint one under the adopted CA.
    let (cert_pem, key_pem, issued_cn) = match c4_takeover::ca::find_client_identity_in_dir(folder) {
        Some((cert_pem, key_pem)) => {
            let cn = c4_takeover::ca::common_name_of(&cert_pem).unwrap_or_default();
            (cert_pem, key_pem, cn)
        }
        None => {
            let ca = adopted.ok_or_else(|| {
                AppError::Other(format!(
                    "{} has no usable client certificate and no CA with its private key",
                    folder.display()
                ))
            })?;
            let issued = ca.issue_composer(COMPOSER_CN).map_err(|e| AppError::Other(e.to_string()))?;
            (issued.cert_pem, issued.key_pem, COMPOSER_CN.to_string())
        }
    };

    let id = crate::certs::StoredIdentity {
        cert_pem,
        key_pem,
        label: if ca_cn.is_empty() { format!("from {}", folder.display()) } else { format!("issued by {ca_cn}") },
    };
    app.set_identity(id).map_err(AppError::from)?;
    Ok(AdoptReport { ca_cn, issued_cn })
}

/// What a takeover run needs. The caller (a confirmed UI action) fills this.
#[derive(Clone, Debug, Deserialize)]
pub struct Params {
    /// The controller's IP or hostname.
    pub host: String,
    /// Its OS version string (from discovery), which selects the era.
    pub os_version: String,
    /// The owner's Control4 account, required on OS 4.2+ for the root bootstrap.
    pub account_email: Option<String>,
    pub account_password: Option<String>,
    /// A dealer-set root password, if the owner knows one (older firmware).
    pub dealer_password: Option<String>,
    /// The controller's MAC, for the derived-password path (older firmware).
    pub mac: Option<String>,
    /// Reboot the controller if a chain changed (required for the swap to take effect).
    pub reboot: bool,
    /// Also set up the OS-4.2 MQTT bus (patch `api.pem`, restart the plugin). Off unless
    /// asked — it touches the broker; the cert swap alone is enough for c4soap.
    #[serde(default)]
    pub mqtt: bool,
}

/// What a takeover run did.
#[derive(Clone, Debug, Serialize)]
pub struct Report {
    pub era: String,
    pub patched: Vec<String>,
    pub already_patched: Vec<String>,
    pub missing: Vec<String>,
    pub rebooted: bool,
    pub issued_cn: String,
    pub ca_label: String,
    /// Whether the MQTT `api.pem` was patched (OS 4.2+ with `mqtt` requested).
    pub mqtt_patched: bool,
    /// Whether openComposer's durable SSH key was installed, so later logins need no password.
    pub key_installed: bool,
}

fn stamp() -> String {
    chrono::Local::now().format("%Y-%d-%m--%H-%M-%S").to_string()
}

/// Emits a `takeover-progress` event and a log line for each stage, so the wizard shows a live
/// checklist and the log captures where a run got to. Stages: `connect`, `trust`, `mqtt`,
/// `reboot`, `identity`; status is `running` | `ok` | `skip` | `error`. The account email and
/// password are never put in a detail string or the log.
pub struct Prog<'a> {
    app: &'a Arc<App>,
    host: String,
}

impl<'a> Prog<'a> {
    pub fn new(app: &'a Arc<App>, host: &str) -> Self {
        Self { app, host: host.to_string() }
    }
    fn step(&self, stage: &str, status: &str, detail: Option<&str>) {
        let detail = detail.unwrap_or("");
        if status == "error" {
            tracing::warn!(target: "takeover", host = %self.host, stage, %detail, "stage failed");
        } else {
            tracing::info!(target: "takeover", host = %self.host, stage, status, %detail, "stage");
        }
        self.app.emit(
            "takeover-progress",
            serde_json::json!({ "host": self.host, "stage": stage, "status": status, "detail": detail }),
        );
    }
    fn run(&self, stage: &str) {
        self.step(stage, "running", None);
    }
    fn ok(&self, stage: &str, detail: Option<&str>) {
        self.step(stage, "ok", detail);
    }
    fn skip(&self, stage: &str, detail: Option<&str>) {
        self.step(stage, "skip", detail);
    }
    fn err(&self, stage: &str, detail: &str) {
        self.step(stage, "error", Some(detail));
    }
}

/// `patched/already/missing` as a short line for the `trust` stage detail.
fn trust_summary(a: &swap::Applied) -> String {
    format!("{} patched, {} already trusted, {} not present", a.patched.len(), a.already.len(), a.missing.len())
}

/// Try the root SSH login ladder once, off the async runtime: openComposer's stored key
/// first (so a box we have already set up needs no password), then the password candidates
/// (dealer, MAC-derived, factory). `None` if nothing connected.
async fn ssh_ladder(
    host: &str,
    era: TakeoverEra,
    dealer: Option<String>,
    mac: Option<String>,
    key_pem: Option<String>,
) -> Option<ssh::Ssh> {
    let host = host.to_string();
    tokio::task::spawn_blocking(move || {
        let mut cands: Vec<(String, ssh::Auth)> = Vec::new();
        if let Some(pem) = key_pem {
            cands.push(("root".into(), ssh::Auth::KeyPem(pem)));
        }
        cands.extend(ssh::candidates(era, dealer.as_deref(), mac.as_deref()));
        ssh::first_working(&host, &cands)
    })
    .await
    .ok()
    .flatten()
}

/// Log in as root, turning SSH on first only if the box needs it — so one call covers a
/// range of controllers.
///
/// Older controllers run dropbear on boot (SSH on by default — on OS 3.x it is even locked
/// on), so the common path is a plain password login that needs no Control4 account at all.
/// When the login ladder can't get in — a 4.2+ box, which ships password SSH off, or any box
/// a dealer switched it off on — and the owner's account is available, openComposer signs in
/// to the controller's own REST API and turns SSH on (an `sshd_config` edit on openssh, or
/// starting dropbear otherwise), then logs in. The enable is self-detecting, so the exact
/// OS era need not be known.
pub async fn root_login(
    prog: &Prog<'_>,
    host: &str,
    era: TakeoverEra,
    dealer: Option<String>,
    mac: Option<String>,
    account_email: &Option<String>,
    account_password: &Option<String>,
    key_pem: Option<String>,
) -> AppResult<ssh::Ssh> {
    prog.step("connect", "running", Some("connecting over SSH"));
    if let Some(s) = ssh_ladder(host, era, dealer.clone(), mac.clone(), key_pem.clone()).await {
        return Ok(s);
    }
    match (account_email, account_password) {
        (Some(email), Some(pw)) if !email.is_empty() && !pw.is_empty() => {
            // Sign in to the controller's REST API and turn password SSH on. `pw` is used
            // for this one request and dropped here — never stored or logged.
            prog.step("connect", "running", Some("SSH is off — signing in to your Control4 account to turn it on"));
            let boot = Bootstrap::sign_in(host, email, pw, None)
                .await
                .map_err(|e| AppError::Other(e.to_string()))?;
            prog.step("connect", "running", Some("turning SSH on"));
            boot.enable_password_ssh().await.map_err(|e| AppError::Other(e.to_string()))?;
            prog.step("connect", "running", Some("logging in as root"));
            ssh_ladder(host, era, dealer, mac, key_pem).await.ok_or_else(|| {
                AppError::Other(format!(
                    "turned SSH on with your Control4 account on {host}, but still could not log \
                     in as root — the controller may need a moment; try again"
                ))
            })
        }
        _ => Err(AppError::Other(format!(
            "could not log in as root on {host}. If this controller has SSH switched off \
             (the default on OS 4.2+), enter your Control4 account email and password and \
             openComposer will turn it on for you."
        ))),
    }
}

/// Run the takeover: gain root (a plain login where SSH is on, using the owner's account to
/// turn it on first where it ships off — see [`root_login`]), append the CA to every
/// client-CA chain present, reboot if anything changed, then issue and import an
/// openComposer client certificate signed by that CA.
///
/// This writes to the controller and reboots it; the caller must have the owner's explicit
/// go-ahead before calling.
pub async fn run(app: &Arc<App>, p: Params) -> AppResult<Report> {
    let prog = Prog::new(app, &p.host);
    tracing::info!(target: "takeover", host = %p.host, os = %p.os_version, mqtt = p.mqtt, reboot = p.reboot, "takeover requested");
    prog.run("connect");

    // Prepare (local only): read the era from the OS version, load/generate the CA and the
    // durable SSH key. A failure here is reported on the first stage.
    let prep: AppResult<_> = (|| {
        let version = Version::parse(&p.os_version)
            .ok_or_else(|| AppError::Other(format!("could not read an OS version from {:?}", p.os_version)))?;
        let era = Dialect::for_version(version).takeover_era();
        let chains: Vec<&'static str> = c4_takeover::client_ca_chains(era).to_vec();
        let ca = load_or_generate_ca(app)?;
        let ca_label = stored_ca(app).ok().flatten().map(|s| s.label).unwrap_or_default();
        let ca_cert = ca.cert_pem().to_string();
        let (ssh_priv, ssh_pub) = load_or_generate_ssh_key(app)?;
        Ok((era, chains, ca, ca_label, ca_cert, ssh_priv, ssh_pub))
    })();
    let (era, chains, ca, ca_label, ca_cert, ssh_priv, ssh_pub) = match prep {
        Ok(v) => v,
        Err(e) => {
            prog.err("connect", &e.to_string());
            return Err(e);
        }
    };

    // 1. Get root. SSH is on by default on older controllers (a plain login, no Control4
    //    account); on a box that ships SSH off (OS 4.2+, or one a dealer disabled), `root_login`
    //    uses the owner's account to turn it on first.
    let session = match root_login(
        &prog,
        &p.host,
        era,
        p.dealer_password.clone(),
        p.mac.clone(),
        &p.account_email,
        &p.account_password,
        Some(ssh_priv),
    )
    .await
    {
        Ok(s) => s,
        Err(e) => {
            prog.err("connect", &e.to_string());
            return Err(e);
        }
    };

    // 1b. Install our key into root's authorized_keys so later logins (a revert, diagnostics,
    //     a re-run) need neither the account nor the MAC password. Best-effort.
    let key_installed = {
        let session = session.clone();
        let pubk = ssh_pub.clone();
        tokio::task::spawn_blocking(move || ssh::install_authorized_key(&session, &pubk))
            .await
            .map(|r| r.is_ok())
            .unwrap_or(false)
    };
    prog.ok("connect", Some(if key_installed { "logged in; installed a key for next time" } else { "logged in as root" }));

    // 3. Read, plan, and apply the chain swap (all blocking SSH).
    prog.run("trust");
    let stamp = stamp();
    let chain_result = {
        let session = session.clone();
        let ca_cert = ca_cert.clone();
        let chains = chains.clone();
        let stamp = stamp.clone();
        tokio::task::spawn_blocking(move || -> Result<_, String> {
            let read = swap::read_chains(&session, &chains);
            let plan = swap::plan(&read, &ca_cert, &stamp);
            let applied = swap::apply(&session, &plan).map_err(|e| e.to_string())?;
            Ok(applied)
        })
        .await
        .map_err(|e| AppError::Other(e.to_string()))
        .and_then(|r| r.map_err(AppError::Other))
    };
    let applied = match chain_result {
        Ok(a) => {
            prog.ok("trust", Some(&trust_summary(&a)));
            a
        }
        Err(e) => {
            prog.err("trust", &e.to_string());
            return Err(e);
        }
    };

    // Keep the original chains locally too, so a revert never depends on the controller.
    if !applied.patched.is_empty() {
        let dir = local_backups(app);
        let _ = std::fs::create_dir_all(&dir);
        for (path, original) in &applied.patched {
            let safe = path.trim_start_matches('/').replace('/', "_");
            let _ = std::fs::write(dir.join(format!("{safe}.{stamp}.backup")), original);
        }
    }

    // 4. The MQTT bus (OS 4.2+, opt-in): append our signing cert to api.pem and restart the
    // broker plugin so it accepts tokens we sign. No reboot — the plugin respawns itself.
    let mut mqtt_patched = false;
    if era == TakeoverEra::Modern && p.mqtt {
        prog.run("mqtt");
        let signing = match load_or_generate_signing(app) {
            Ok(s) => s,
            Err(e) => {
                prog.err("mqtt", &e.to_string());
                return Err(e);
            }
        };
        let session = session.clone();
        let stamp = stamp.clone();
        let mqtt_result = tokio::task::spawn_blocking(move || -> Result<bool, String> {
            let api = c4_takeover::paths::API_PEM;
            let Some(current) = session.read_file(api) else { return Ok(false) };
            let patch = signing.patch_api_pem(&current);
            if !patch.changed {
                return Ok(false);
            }
            let backup = swap::backup_path(api, &stamp);
            session.run(&format!("cp -p {api} {backup}"), true).map_err(|e| e.to_string())?;
            session.put_stream(patch.chain.as_bytes(), &format!("cat > {api}")).map_err(|e| e.to_string())?;
            session.run(&c4_takeover::mqtt::restart_plugin_cmd(), false).map_err(|e| e.to_string())?;
            Ok(true)
        })
        .await
        .map_err(|e| AppError::Other(e.to_string()))
        .and_then(|r| r.map_err(AppError::Other));
        match mqtt_result {
            Ok(v) => {
                mqtt_patched = v;
                prog.ok("mqtt", Some(if v { "message bus set up" } else { "already set up" }));
            }
            Err(e) => {
                prog.err("mqtt", &e.to_string());
                return Err(e);
            }
        }
    } else {
        prog.skip("mqtt", None);
    }

    // 5. Reboot if a chain changed and the caller asked (so the new trust takes effect).
    let mut rebooted = false;
    if applied.reboot_needed() && p.reboot {
        prog.run("reboot");
        let session = session.clone();
        let reboot_result = tokio::task::spawn_blocking(move || swap::reboot(&session))
            .await
            .map_err(|e| AppError::Other(e.to_string()))
            .and_then(|r| r.map_err(|e| AppError::Other(e.to_string())));
        match reboot_result {
            Ok(_) => {
                rebooted = true;
                prog.ok("reboot", Some("rebooting — back in a few minutes"));
            }
            Err(e) => {
                prog.err("reboot", &e.to_string());
                return Err(e);
            }
        }
    } else {
        prog.skip("reboot", Some(if applied.reboot_needed() { "reboot it yourself to apply" } else { "nothing changed" }));
    }

    // 6. Issue our client cert under the CA and import it as the identity to connect with.
    prog.run("identity");
    let issued = match ca.issue_composer(COMPOSER_CN) {
        Ok(i) => i,
        Err(e) => {
            let e = AppError::Other(e.to_string());
            prog.err("identity", &e.to_string());
            return Err(e);
        }
    };
    let id = crate::certs::StoredIdentity {
        cert_pem: issued.cert_pem,
        key_pem: issued.key_pem,
        label: format!("issued by {}", ca.common_name()),
    };
    if let Err(e) = app.set_identity(id).map_err(AppError::from) {
        prog.err("identity", &e.to_string());
        return Err(e);
    }
    prog.ok("identity", Some("client certificate ready"));
    tracing::info!(target: "takeover", host = %p.host, "takeover complete");

    Ok(Report {
        era: format!("{era:?}"),
        patched: applied.patched.into_iter().map(|(p, _)| p).collect(),
        already_patched: applied.already,
        missing: applied.missing,
        rebooted,
        issued_cn: COMPOSER_CN.into(),
        ca_label,
        mqtt_patched,
        key_installed,
    })
}

/// What a revert needs: the same way back in as the takeover, for the same controller.
#[derive(Clone, Debug, Deserialize)]
pub struct RevertParams {
    pub host: String,
    pub os_version: String,
    pub account_email: Option<String>,
    pub account_password: Option<String>,
    pub dealer_password: Option<String>,
    pub mac: Option<String>,
    pub reboot: bool,
}

/// Undo a takeover: take our CA back out of every trust chain, strip our MQTT signing cert
/// from `api.pem`, turn password SSH back off (OS 4.2+), and reboot if a chain changed. The
/// imported client identity is left in place for the owner to remove in Settings.
pub async fn revert(app: &Arc<App>, p: RevertParams) -> AppResult<Report> {
    let prog = Prog::new(app, &p.host);
    tracing::info!(target: "takeover", host = %p.host, os = %p.os_version, "revert requested");
    prog.run("connect");
    let version = Version::parse(&p.os_version)
        .ok_or_else(|| AppError::Other(format!("could not read an OS version from {:?}", p.os_version)))
        .inspect_err(|e| prog.err("connect", &e.to_string()))?;
    let dialect = Dialect::for_version(version);
    let era = dialect.takeover_era();
    let chains: Vec<&'static str> = c4_takeover::client_ca_chains(era).to_vec();

    let ca = load_or_generate_ca(app).inspect_err(|e| prog.err("connect", &e.to_string()))?;
    let ca_cert = ca.cert_pem().to_string();
    let ca_label = stored_ca(app).ok().flatten().map(|s| s.label).unwrap_or_default();

    // Getting root for a revert mirrors the takeover: our installed key logs in with no
    // password where the takeover set it up; otherwise fall back to the password ladder, and
    // to the account to turn SSH on first on a box that ships it off.
    let key_pem = stored_ssh_key(app).inspect_err(|e| prog.err("connect", &e.to_string()))?.map(|(private_pem, _)| private_pem);
    let session = match root_login(
        &prog,
        &p.host,
        era,
        p.dealer_password.clone(),
        p.mac.clone(),
        &p.account_email,
        &p.account_password,
        key_pem,
    )
    .await
    {
        Ok(s) => {
            prog.ok("connect", Some("logged in as root"));
            s
        }
        Err(e) => {
            prog.err("connect", &e.to_string());
            return Err(e);
        }
    };

    prog.run("trust");
    let stamp = stamp();
    let applied = {
        let session = session.clone();
        let ca_cert = ca_cert.clone();
        let chains = chains.clone();
        let stamp = stamp.clone();
        let signing = load_or_generate_signing(app).ok();
        tokio::task::spawn_blocking(move || -> Result<_, String> {
            // Take the CA back out of the trust chains.
            let read = swap::read_chains(&session, &chains);
            let plan = swap::plan_revert(&read, &ca_cert, &stamp);
            let applied = swap::apply(&session, &plan).map_err(|e| e.to_string())?;
            // Strip our MQTT signing cert from api.pem and restart the plugin.
            if let Some(signing) = signing {
                let api = c4_takeover::paths::API_PEM;
                if let Some(current) = session.read_file(api) {
                    let kept: Vec<String> = c4_takeover::certchain::cert_blocks(&current)
                        .into_iter()
                        .filter(|b| !c4_takeover::certchain::is_stale_ca(b, c4_takeover::mqtt::SIGNING_CN))
                        .collect();
                    let mut rebuilt = kept.join("\n");
                    if !rebuilt.is_empty() {
                        rebuilt.push('\n');
                    }
                    let _ = &signing; // keypair stays stored; only the remote cert is removed
                    if rebuilt.trim() != current.trim() {
                        session.put_stream(rebuilt.as_bytes(), &format!("cat > {api}")).map_err(|e| e.to_string())?;
                        session.run(&c4_takeover::mqtt::restart_plugin_cmd(), false).map_err(|e| e.to_string())?;
                    }
                }
            }
            // OS 4.2+: turn password SSH back off.
            if era == TakeoverEra::Modern {
                ssh::disable_password_auth(&session).map_err(|e| e.to_string())?;
            }
            Ok(applied)
        })
        .await
        .map_err(|e| AppError::Other(e.to_string()))
        .and_then(|r| r.map_err(AppError::Other))
    };
    let applied = match applied {
        Ok(a) => {
            prog.ok("trust", Some(&trust_summary(&a)));
            a
        }
        Err(e) => {
            prog.err("trust", &e.to_string());
            return Err(e);
        }
    };

    let mut rebooted = false;
    if applied.reboot_needed() && p.reboot {
        prog.run("reboot");
        let session = session.clone();
        let reboot_result = tokio::task::spawn_blocking(move || swap::reboot(&session))
            .await
            .map_err(|e| AppError::Other(e.to_string()))
            .and_then(|r| r.map_err(|e| AppError::Other(e.to_string())));
        match reboot_result {
            Ok(_) => {
                rebooted = true;
                prog.ok("reboot", Some("rebooting — back in a few minutes"));
            }
            Err(e) => {
                prog.err("reboot", &e.to_string());
                return Err(e);
            }
        }
    } else {
        prog.skip("reboot", Some(if applied.reboot_needed() { "reboot it yourself to apply" } else { "nothing changed" }));
    }
    tracing::info!(target: "takeover", host = %p.host, "revert complete");

    Ok(Report {
        era: format!("{era:?}"),
        patched: applied.patched.into_iter().map(|(p, _)| p).collect(),
        already_patched: applied.already,
        missing: applied.missing,
        rebooted,
        issued_cn: String::new(),
        ca_label,
        mqtt_patched: false,
        key_installed: false,
    })
}
