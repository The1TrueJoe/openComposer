//! The Network page's terminal: an interactive login to a device on the LAN over SSH, or telnet
//! where that is all a device offers, on a pseudo-terminal the window draws. One session per
//! tab; output goes to the window as `lan-terminal-output` `{id, data}` (base64) and the end as
//! `lan-terminal-exit` `{id, code, error}`. The activity log notes each opening and closing,
//! never what was typed.
//!
//! SSH host keys are checked: the first time a device is reached the window shows its key's
//! fingerprint to accept ([`HOST_KEY_UNKNOWN`]), and a key that later changes is refused
//! ([`HOST_KEY_CHANGED`]) until the person forgets the old one. Accepted keys are kept in
//! `known_hosts.json` in the data folder. Logins are typed by the person and kept only when
//! they choose to, the password in the OS keyring and the host and user in `lan_logins.json`.
//!
//! A Control4 controller of a saved site follows the controller terminal's rules
//! ([`crate::terminal`]): root over openComposer's own key, none on a Read-only Director, a
//! confirmation once per run on an Approve one, and no telnet.
//!
//! What it is not: an assistant tool. Only the window opens one.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use base64::Engine;
use chrono::{DateTime, Utc};
use russh::keys::{HashAlg, PublicKeyOrCertificate};
use russh::{ChannelMsg, Disconnect, client};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::mpsc;

use crate::approvals::UI_SOURCE;
use crate::state::{App, AppError, AppResult};
use crate::telnet::Telnet;

/// The window shows the fingerprint (the JSON after this) and asks before connecting.
pub const HOST_KEY_UNKNOWN: &str = "HOST_KEY_UNKNOWN:";
/// The device's key isn't the one accepted before (the JSON after this says both).
pub const HOST_KEY_CHANGED: &str = "HOST_KEY_CHANGED:";
/// The device wants a user name or a (different) password.
pub const NEEDS_LOGIN: &str = "NEEDS_LOGIN:";

const KEYRING_SERVICE: &str = "openComposer";
const MAX_SESSIONS: usize = 12;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Protocol {
    #[default]
    Ssh,
    Telnet,
}

impl Protocol {
    fn port(self) -> u16 {
        match self {
            Protocol::Ssh => 22,
            Protocol::Telnet => 23,
        }
    }
    fn name(self) -> &'static str {
        match self {
            Protocol::Ssh => "SSH",
            Protocol::Telnet => "telnet",
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct OpenArgs {
    pub host: String,
    #[serde(default)]
    pub port: Option<u16>,
    #[serde(default)]
    pub protocol: Protocol,
    #[serde(default)]
    pub user: Option<String>,
    /// Typed by the person; when absent, a password saved for this login is used.
    #[serde(default)]
    pub password: Option<String>,
    /// Keep the password in the OS keyring once it has worked.
    #[serde(default)]
    pub save: bool,
    /// The fingerprint the person accepted after [`HOST_KEY_UNKNOWN`].
    #[serde(default)]
    pub accept_host_key: Option<String>,
    /// The controller's root-shell warning was confirmed.
    #[serde(default)]
    pub confirmed: bool,
    pub cols: u32,
    pub rows: u32,
}

/// A login kept for next time. The password itself is in the OS keyring.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct SavedLogin {
    pub host: String,
    pub port: u16,
    pub protocol: Protocol,
    pub user: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct KnownHost {
    algorithm: String,
    fingerprint: String,
    added: DateTime<Utc>,
}

enum Input {
    Data(Vec<u8>),
    Resize(u32, u32),
    Close,
}

fn sessions() -> &'static Mutex<HashMap<u64, mpsc::UnboundedSender<Input>>> {
    static S: OnceLock<Mutex<HashMap<u64, mpsc::UnboundedSender<Input>>>> = OnceLock::new();
    S.get_or_init(Default::default)
}

/// `host:port`, as the host-key and login files key it.
fn key_of(host: &str, port: u16) -> String {
    format!("{}:{port}", host.trim().to_ascii_lowercase())
}

/// A host name or address, nothing that could be read as options or a path.
fn check_host(host: &str) -> AppResult<String> {
    let h = host.trim();
    if h.is_empty() || h.starts_with('-') || !h.chars().all(|c| c.is_ascii_alphanumeric() || ".-:[]_%".contains(c)) {
        return Err(AppError::Other(format!("“{h}” isn't a host name or address")));
    }
    Ok(h.trim_start_matches('[').trim_end_matches(']').to_string())
}

fn known_path(app: &App) -> PathBuf {
    app.paths.data.join("known_hosts.json")
}
fn logins_path(app: &App) -> PathBuf {
    app.paths.data.join("lan_logins.json")
}

fn read_json<T: for<'de> Deserialize<'de> + Default>(path: &PathBuf) -> T {
    std::fs::read(path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn write_json<T: Serialize>(path: &PathBuf, v: &T) {
    if let Ok(bytes) = serde_json::to_vec_pretty(v) {
        let tmp = path.with_extension("json.tmp");
        if std::fs::write(&tmp, bytes).is_ok() {
            crate::config::restrict(&tmp);
            let _ = std::fs::rename(tmp, path);
        }
    }
}

fn keyring_account(l: &SavedLogin) -> String {
    format!("lan-login:{}@{}", l.user, key_of(&l.host, l.port))
}

fn saved_password(l: &SavedLogin) -> Option<String> {
    keyring::Entry::new(KEYRING_SERVICE, &keyring_account(l)).ok()?.get_password().ok()
}

/// Keep a login that worked: the password in the keyring, the rest in `lan_logins.json`.
fn save_login(app: &App, l: &SavedLogin, password: Option<&str>) -> Result<(), String> {
    if let Some(pw) = password {
        keyring::Entry::new(KEYRING_SERVICE, &keyring_account(l))
            .and_then(|e| e.set_password(pw))
            .map_err(|e| format!("the password wasn't saved: this computer's keyring said {e}"))?;
    }
    let path = logins_path(app);
    let mut all: Vec<SavedLogin> = read_json(&path);
    all.retain(|x| x != l);
    all.insert(0, l.clone());
    write_json(&path, &all);
    Ok(())
}

/// Logins kept on this computer (no passwords).
pub fn logins(app: &Arc<App>) -> AppResult<Value> {
    let all: Vec<SavedLogin> = read_json(&logins_path(app));
    Ok(json!({ "logins": all }))
}

#[derive(Debug, Deserialize)]
pub struct ForgetLogin {
    pub host: String,
    pub port: u16,
    pub protocol: Protocol,
    pub user: String,
}

/// Forget a saved login and its password.
pub fn forget_login(app: &Arc<App>, a: ForgetLogin) -> AppResult<Value> {
    let l = SavedLogin { host: a.host, port: a.port, protocol: a.protocol, user: a.user };
    if let Ok(e) = keyring::Entry::new(KEYRING_SERVICE, &keyring_account(&l)) {
        let _ = e.delete_credential();
    }
    let path = logins_path(app);
    let mut all: Vec<SavedLogin> = read_json(&path);
    all.retain(|x| *x != l);
    write_json(&path, &all);
    Ok(json!({ "logins": all }))
}

#[derive(Debug, Deserialize)]
pub struct ForgetHostKey {
    pub host: String,
    #[serde(default)]
    pub port: Option<u16>,
}

/// Forget an accepted host key, so the next connection asks again.
pub fn forget_host_key(app: &Arc<App>, a: ForgetHostKey) -> AppResult<Value> {
    let host = check_host(&a.host)?;
    let path = known_path(app);
    let mut known: BTreeMap<String, KnownHost> = read_json(&path);
    let removed = known.remove(&key_of(&host, a.port.unwrap_or(22))).is_some();
    write_json(&path, &known);
    app.log(UI_SOURCE, "lan_terminal", format!("forgot the SSH host key of {host}"), true, 0);
    Ok(json!({ "forgotten": removed }))
}

/// [`open`], already on the heap: the caller's frame then holds a pointer, not the SSH
/// connect's large future, which every action's frame would otherwise carry (#120).
pub fn open_boxed(app: &Arc<App>, a: OpenArgs) -> Pin<Box<dyn Future<Output = AppResult<Value>> + Send + '_>> {
    Box::pin(open(app, a))
}

/// Open a session; returns its id and what it is connected to.
pub async fn open(app: &Arc<App>, a: OpenArgs) -> AppResult<Value> {
    let host = check_host(&a.host)?;
    let port = a.port.filter(|p| *p != 0).unwrap_or(a.protocol.port());
    let (cols, rows) = (a.cols.clamp(10, 1000), a.rows.clamp(2, 500));
    if sessions().lock().unwrap().len() >= MAX_SESSIONS {
        return Err(AppError::Other(format!("{MAX_SESSIONS} terminals are open; close one first")));
    }
    // A saved site's controller: the controller terminal's rules, whatever was typed.
    if let Some(site) = app.site_at(&host) {
        if a.protocol == Protocol::Telnet {
            return Err(AppError::Other(format!(
                "{host} is {}'s controller. Its terminal is SSH with openComposer's key, so telnet isn't used for it.",
                site.name
            )));
        }
        crate::terminal::root_shell_gate(&site, a.confirmed)?;
        let ssh = crate::takeover::key_login(app, &host).await?;
        let (reader, writer) = ssh
            .open_shell("xterm-256color", cols, rows)
            .await
            .map_err(|e| AppError::Other(format!("the shell didn't start: {e}")))?;
        let label = format!("root on {} ({host})", site.name);
        let id = start(app, label.clone(), Backend::Controller(reader, writer));
        return Ok(json!({ "id": id, "host": host, "port": 22, "protocol": "ssh", "label": label, "controller": site.name, "notes": [] }));
    }

    let route = app.route_to(&host)?;
    let login = SavedLogin { host: host.clone(), port, protocol: a.protocol, user: a.user.clone().unwrap_or_default().trim().to_string() };
    let typed = a.password.clone().filter(|p| !p.is_empty());
    let mut notes = vec![];
    let (label, backend) = match a.protocol {
        Protocol::Telnet => {
            let stream = tokio::time::timeout(CONNECT_TIMEOUT, route.connect(&host, port))
                .await
                .map_err(|_| AppError::Other(format!("{host}:{port} didn't answer within 10 seconds")))?
                .map_err(|e| AppError::Other(format!("couldn't reach {host}:{port}: {e}")))?;
            (format!("telnet {host}:{port}"), Backend::Telnet(stream, Telnet::new(cols as u16, rows as u16)))
        }
        Protocol::Ssh => {
            if login.user.is_empty() {
                return Err(AppError::Other(format!("{NEEDS_LOGIN} Enter the user name to log in to {host} with.")));
            }
            let password = typed.clone().or_else(|| saved_password(&login));
            let (handle, ch) = ssh_connect(app, &route, &host, port, &login.user, password.as_deref(), a.accept_host_key.as_deref(), cols, rows).await?;
            (format!("{}@{host}{}", login.user, if port == 22 { String::new() } else { format!(":{port}") }), Backend::Ssh(handle, ch))
        }
    };
    // Telnet logins happen on screen, so only the host and user are kept for it.
    if a.save && (a.protocol == Protocol::Telnet || !login.user.is_empty()) {
        let pw = if a.protocol == Protocol::Ssh { typed.as_deref() } else { None };
        if let Err(e) = save_login(app, &login, pw) {
            notes.push(e);
        }
    }
    let id = start(app, label.clone(), backend);
    Ok(json!({ "id": id, "host": host, "port": port, "protocol": a.protocol, "label": label, "controller": null, "notes": notes }))
}

/// Remembers the key the device showed, and accepts only the one expected.
struct HostCheck {
    expected: Option<String>,
    seen: Arc<Mutex<Option<(String, String)>>>,
}

impl client::Handler for HostCheck {
    type Error = russh::Error;

    async fn check_server_key(&mut self, key: &PublicKeyOrCertificate) -> Result<bool, Self::Error> {
        let data = match key {
            PublicKeyOrCertificate::PublicKey { key, .. } => key.key_data().clone(),
            PublicKeyOrCertificate::Certificate(c) => c.public_key().clone(),
        };
        let fp = data.fingerprint(HashAlg::Sha256).to_string();
        *self.seen.lock().unwrap() = Some((data.algorithm().as_str().to_string(), fp.clone()));
        Ok(self.expected.as_deref() == Some(fp.as_str()))
    }
}

#[allow(clippy::too_many_arguments)]
async fn ssh_connect(
    app: &App,
    route: &c4_net::Route,
    host: &str,
    port: u16,
    user: &str,
    password: Option<&str>,
    accepted: Option<&str>,
    cols: u32,
    rows: u32,
) -> AppResult<(client::Handle<HostCheck>, russh::Channel<client::Msg>)> {
    let path = known_path(app);
    let mut known: BTreeMap<String, KnownHost> = read_json(&path);
    let k = key_of(host, port);
    let stored = known.get(&k).cloned();
    let seen = Arc::new(Mutex::new(None));
    let check = HostCheck {
        expected: stored.as_ref().map(|s| s.fingerprint.clone()).or(accepted.map(str::to_string)),
        seen: seen.clone(),
    };
    let config = Arc::new(client::Config {
        inactivity_timeout: None,
        keepalive_interval: Some(Duration::from_secs(30)),
        keepalive_max: 4,
        preferred: c4_takeover::ssh::preferred(),
        ..Default::default()
    });
    let connect = async {
        let stream = route.connect(host, port).await.map_err(|e| format!("couldn't reach {host}:{port}: {e}"))?;
        client::connect_stream(config, stream, check).await.map_err(|e| e.to_string())
    };
    let result = tokio::time::timeout(CONNECT_TIMEOUT, connect).await;
    let seen_key = seen.lock().unwrap().clone();
    let mut handle = match result {
        Err(_) => return Err(AppError::Other(format!("{host}:{port} didn't finish the SSH handshake within 10 seconds"))),
        Ok(Ok(h)) => h,
        Ok(Err(e)) => {
            return Err(match (seen_key, stored) {
                (Some((algorithm, fp)), Some(old)) if old.fingerprint != fp => AppError::Other(format!(
                    "{HOST_KEY_CHANGED}{}",
                    json!({ "host": host, "port": port, "algorithm": algorithm, "fingerprint": fp, "previous": old.fingerprint, "accepted": old.added })
                )),
                (Some((algorithm, fp)), None) if accepted != Some(fp.as_str()) => {
                    AppError::Other(format!("{HOST_KEY_UNKNOWN}{}", json!({ "host": host, "port": port, "algorithm": algorithm, "fingerprint": fp })))
                }
                _ => AppError::Other(format!("SSH to {host}:{port} failed: {e}")),
            });
        }
    };
    if stored.is_none() {
        if let Some((algorithm, fingerprint)) = seen_key {
            known.insert(k, KnownHost { algorithm, fingerprint, added: Utc::now() });
            write_json(&path, &known);
        }
    }
    let t = |e: russh::Error| AppError::Other(format!("SSH to {host}: {e}"));
    let ok = match password {
        Some(pw) => {
            handle.authenticate_password(user, pw).await.map_err(t)?.success() || keyboard_interactive(&mut handle, user, pw).await
        }
        None => handle.authenticate_none(user).await.map_err(t)?.success(),
    };
    if !ok {
        let _ = handle.disconnect(Disconnect::ByApplication, "", "").await;
        return Err(AppError::Other(match password {
            Some(_) => format!("{NEEDS_LOGIN} {host} turned down that user name and password."),
            None => format!("{NEEDS_LOGIN} {host} wants a password for {user}."),
        }));
    }
    let ch = handle.channel_open_session().await.map_err(t)?;
    ch.request_pty(true, "xterm-256color", cols, rows, 0, 0, &[]).await.map_err(t)?;
    ch.request_shell(true).await.map_err(t)?;
    Ok((handle, ch))
}

/// Devices that log in by prompt (keyboard-interactive) get the password for each hidden prompt.
async fn keyboard_interactive(handle: &mut client::Handle<HostCheck>, user: &str, pw: &str) -> bool {
    use russh::client::KeyboardInteractiveAuthResponse as R;
    let Ok(mut r) = handle.authenticate_keyboard_interactive_start(user, None::<String>).await else { return false };
    for _ in 0..4 {
        match r {
            R::Success => return true,
            R::Failure { .. } => return false,
            R::InfoRequest { prompts, .. } => {
                let answers = prompts.iter().map(|p| if p.echo { String::new() } else { pw.to_string() }).collect();
                match handle.authenticate_keyboard_interactive_respond(answers).await {
                    Ok(next) => r = next,
                    Err(_) => return false,
                }
            }
        }
    }
    false
}

enum Backend {
    Controller(c4_takeover::ssh::ShellReader, c4_takeover::ssh::ShellWriter),
    Ssh(client::Handle<HostCheck>, russh::Channel<client::Msg>),
    Telnet(c4_net::Stream, Telnet),
}

fn start(app: &Arc<App>, label: String, backend: Backend) -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let (tx, rx) = mpsc::unbounded_channel::<Input>();
    sessions().lock().unwrap().insert(id, tx);
    app.log(UI_SOURCE, "lan_terminal", format!("opened a terminal: {label}"), true, 0);
    let app = app.clone();
    tokio::spawn(async move {
        let started = Instant::now();
        let out = |bytes: &[u8]| {
            app.emit("lan-terminal-output", json!({ "id": id, "data": base64::engine::general_purpose::STANDARD.encode(bytes) }));
        };
        let (code, error) = match backend {
            Backend::Controller(r, w) => pump_controller(r, w, rx, &out).await,
            Backend::Ssh(h, ch) => pump_ssh(h, ch, rx, &out).await,
            Backend::Telnet(s, t) => pump_telnet(s, t, rx, &out).await,
        };
        sessions().lock().unwrap().remove(&id);
        let secs = started.elapsed().as_secs();
        app.log(UI_SOURCE, "lan_terminal", format!("closed {label} after {}m {}s", secs / 60, secs % 60), error.is_none(), started.elapsed().as_millis() as u64);
        app.emit("lan-terminal-exit", json!({ "id": id, "code": code, "error": error }));
    });
    id
}

type Ended = (Option<u32>, Option<String>);

async fn pump_controller(
    mut reader: c4_takeover::ssh::ShellReader,
    writer: c4_takeover::ssh::ShellWriter,
    mut rx: mpsc::UnboundedReceiver<Input>,
    out: &impl Fn(&[u8]),
) -> Ended {
    use c4_takeover::ssh::ShellEvent;
    let (mut code, mut error) = (None, None);
    loop {
        tokio::select! {
            ev = reader.next() => match ev {
                Some(ShellEvent::Output(b)) => out(&b),
                Some(ShellEvent::Exit(c)) => code = c,
                None => break,
            },
            input = rx.recv() => match input {
                Some(Input::Data(b)) => if let Err(e) = writer.send(&b).await { error = Some(e.to_string()); break; },
                Some(Input::Resize(c, r)) => { let _ = writer.resize(c, r).await; }
                Some(Input::Close) | None => break,
            },
        }
    }
    writer.close().await;
    (code, error)
}

async fn pump_ssh(
    handle: client::Handle<HostCheck>,
    ch: russh::Channel<client::Msg>,
    mut rx: mpsc::UnboundedReceiver<Input>,
    out: &impl Fn(&[u8]),
) -> Ended {
    let (mut read, write) = ch.split();
    let (mut code, mut error) = (None, None);
    loop {
        tokio::select! {
            msg = read.wait() => match msg {
                Some(ChannelMsg::Data { data }) | Some(ChannelMsg::ExtendedData { data, .. }) => out(&data),
                Some(ChannelMsg::ExitStatus { exit_status }) => code = Some(exit_status),
                Some(ChannelMsg::Close) | None => break,
                _ => {}
            },
            input = rx.recv() => match input {
                Some(Input::Data(b)) => if let Err(e) = write.data(&b[..]).await { error = Some(e.to_string()); break; },
                Some(Input::Resize(c, r)) => { let _ = write.window_change(c, r, 0, 0).await; }
                Some(Input::Close) | None => break,
            },
        }
    }
    let _ = write.eof().await;
    let _ = write.close().await;
    let _ = handle.disconnect(Disconnect::ByApplication, "", "").await;
    (code, error)
}

async fn pump_telnet(stream: c4_net::Stream, mut t: Telnet, mut rx: mpsc::UnboundedReceiver<Input>, out: &impl Fn(&[u8])) -> Ended {
    let (mut read, mut write) = tokio::io::split(stream);
    let mut buf = vec![0u8; 8192];
    let mut error = None;
    loop {
        tokio::select! {
            n = read.read(&mut buf) => match n {
                Ok(0) => break,
                Ok(n) => {
                    let (show, reply) = t.feed(&buf[..n]);
                    if !show.is_empty() {
                        out(&show);
                    }
                    if !reply.is_empty() && write.write_all(&reply).await.is_err() {
                        break;
                    }
                }
                Err(e) => { error = Some(e.to_string()); break; }
            },
            input = rx.recv() => match input {
                Some(Input::Data(b)) => {
                    if t.local_echo() {
                        let shown: Vec<u8> = b.iter().flat_map(|&c| if c == b'\r' { vec![b'\r', b'\n'] } else { vec![c] }).collect();
                        out(&shown);
                    }
                    if let Err(e) = write.write_all(&t.encode(&b)).await { error = Some(e.to_string()); break; }
                }
                Some(Input::Resize(c, r)) => {
                    if let Some(naws) = t.resize(c as u16, r as u16) {
                        let _ = write.write_all(&naws).await;
                    }
                }
                Some(Input::Close) | None => break,
            },
        }
    }
    let _ = write.shutdown().await;
    (None, error)
}

fn send(id: u64, input: Input) -> AppResult<()> {
    let tx = sessions().lock().unwrap().get(&id).cloned();
    tx.and_then(|tx| tx.send(input).ok()).ok_or_else(|| AppError::Other("that terminal has closed".into()))
}

#[derive(Debug, Deserialize)]
pub struct InputArgs {
    pub id: u64,
    pub data: String,
}

pub fn input(a: InputArgs) -> AppResult<Value> {
    send(a.id, Input::Data(a.data.into_bytes()))?;
    Ok(Value::Null)
}

#[derive(Debug, Deserialize)]
pub struct ResizeArgs {
    pub id: u64,
    pub cols: u32,
    pub rows: u32,
}

pub fn resize(a: ResizeArgs) -> AppResult<Value> {
    send(a.id, Input::Resize(a.cols.clamp(10, 1000), a.rows.clamp(2, 500)))?;
    Ok(Value::Null)
}

#[derive(Debug, Deserialize)]
pub struct CloseArgs {
    pub id: u64,
}

/// Hang up. An id that already ended is fine.
pub fn close(a: CloseArgs) -> AppResult<Value> {
    let _ = send(a.id, Input::Close);
    Ok(Value::Null)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hosts_are_plain_names_or_addresses() {
        assert_eq!(check_host(" 192.168.1.20 ").unwrap(), "192.168.1.20");
        assert_eq!(check_host("[fe80::1%en0]").unwrap(), "fe80::1%en0");
        assert_eq!(check_host("switch-1.local").unwrap(), "switch-1.local");
        for bad in ["", "-oProxyCommand=x", "a b", "host;rm", "a/b"] {
            assert!(check_host(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn login_keys() {
        assert_eq!(key_of("Switch.LOCAL", 22), "switch.local:22");
        let l = SavedLogin { host: "10.0.0.2".into(), port: 2222, protocol: Protocol::Ssh, user: "admin".into() };
        assert_eq!(keyring_account(&l), "lan-login:admin@10.0.0.2:2222");
        assert_eq!((Protocol::Ssh.port(), Protocol::Telnet.port()), (22, 23));
    }
}
