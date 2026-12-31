//! In-process SSH to a controller, for the older takeover path and for landing the CA
//! chain files.
//!
//! This uses the pure-Rust [`russh`] client, so the takeover needs **no external
//! `sshpass`/`plink` helper** on any platform — the missing helper used to be the one
//! thing that made "Set up access" fail on a stock Windows box. russh builds on `ring`
//! (same crypto backend as the rest of the takeover, and it cross-compiles to Windows cleanly),
//! so there is nothing to install.
//!
//! These controllers' sshd ranges from modern (Dropbear 2020: curve25519-sha256,
//! chacha20-poly1305, rsa-sha2-256) down to old (diffie-hellman-group14-sha1, ssh-rsa).
//! [`preferred`] offers both, modern first, so one client reaches the whole fleet without
//! the legacy `-o` juggling the system `ssh` needed.
//!
//! Each call opens its own connection, runs one command, and disconnects — stateless, like
//! the shell-out it replaces. [`Ssh::open_shell`] is the one long-lived exception: an
//! interactive shell on a pseudo-terminal, for the window's terminal. The transport is not the policy: it does not decide which
//! password to try or when to swap a cert. The caller (an `Op`, driven through approvals)
//! does that, against a controller the owner has OK'd.

use std::borrow::Cow;
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use russh::keys::{PrivateKey, PrivateKeyWithHashAlg, PublicKeyOrCertificate};
use russh::{ChannelMsg, ChannelReadHalf, ChannelWriteHalf, Disconnect, Preferred, client, cipher, kex, mac};

/// How long to wait for the TCP connect + SSH handshake + auth before giving up.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// Drop an idle connection after this (a command has already finished by then).
const INACTIVITY_TIMEOUT: Duration = Duration::from_secs(20);
/// Retries through the ~1-in-10 spurious login refusal these controllers exhibit.
const AUTH_TRIES: usize = 3;
const RETRY_DELAY: Duration = Duration::from_millis(600);
/// An interactive shell can sit idle for hours: no inactivity cut-off, a keepalive instead,
/// and the connection is dropped after this many unanswered ones.
const SHELL_KEEPALIVE: Duration = Duration::from_secs(30);
const SHELL_KEEPALIVE_MAX: usize = 4;

#[derive(Debug, thiserror::Error)]
pub enum SshError {
    #[error("{host}: `{cmd}` failed ({code}): {msg}")]
    Command { host: String, cmd: String, code: i32, msg: String },
    #[error("{host}: could not connect over SSH: {msg}")]
    Connect { host: String, msg: String },
    #[error("{host}: SSH authentication failed (no password worked)")]
    Auth { host: String },
    #[error("{host}: SSH error: {msg}")]
    Transport { host: String, msg: String },
    #[error("could not generate an SSH key: {0}")]
    KeyGen(String),
    #[error("{host}: `{cmd}` sent more than {max} bytes; stopped")]
    TooLarge { host: String, cmd: String, max: usize },
}

impl SshError {
    /// Transient failures (a refused login, a dropped handshake) are worth another try;
    /// a command that genuinely exited non-zero, or a local key-generation failure, is not.
    fn retryable(&self) -> bool {
        !matches!(self, SshError::Command { .. } | SshError::KeyGen(_) | SshError::TooLarge { .. })
    }
}

/// How a connection authenticates. Passwords come from the caller's ladder (dealer-set,
/// MAC-derived, or factory); a key is used once the takeover has installed one, so later
/// connections need no password at all.
#[derive(Clone, Debug)]
pub enum Auth {
    Password(String),
    /// Path to a private key file (OpenSSH format).
    Key(std::path::PathBuf),
    /// An in-memory OpenSSH private key (PEM), as openComposer stores its own durable key.
    KeyPem(String),
}

/// A controller we can run commands on.
#[derive(Clone, Debug)]
pub struct Ssh {
    pub host: String,
    pub user: String,
    pub auth: Auth,
    /// Directly, or through the site's proxy.
    pub route: c4_net::Route,
}

/// The algorithms to offer, modern first then the legacy ones old controllers still run.
/// russh's own default drops `diffie-hellman-group14-sha1` (and older), which some of
/// these boxes only speak, so the kex/cipher/mac lists are widened here. The default host
/// keys already include `ssh-rsa`, so they are reused as-is. Public for other SSH clients that
/// reach the same kinds of old LAN gear.
pub fn preferred() -> Preferred {
    Preferred {
        kex: Cow::Owned(vec![
            kex::CURVE25519,
            kex::CURVE25519_PRE_RFC_8731,
            kex::DH_G14_SHA256,
            kex::DH_GEX_SHA256,
            kex::ECDH_SHA2_NISTP256,
            // Legacy boxes:
            kex::DH_G14_SHA1,
            kex::DH_GEX_SHA1,
            kex::DH_G1_SHA1,
            kex::EXTENSION_SUPPORT_AS_CLIENT,
        ]),
        cipher: Cow::Owned(vec![
            cipher::CHACHA20_POLY1305,
            cipher::AES_256_GCM,
            cipher::AES_128_GCM,
            cipher::AES_256_CTR,
            cipher::AES_192_CTR,
            cipher::AES_128_CTR,
            // Legacy boxes:
            cipher::AES_256_CBC,
            cipher::AES_128_CBC,
        ]),
        // Default host keys already span ed25519 / ecdsa / rsa-sha2-* / ssh-rsa.
        key: Preferred::DEFAULT.key.clone(),
        mac: Cow::Owned(vec![
            mac::HMAC_SHA256_ETM,
            mac::HMAC_SHA512_ETM,
            mac::HMAC_SHA256,
            mac::HMAC_SHA512,
            // Legacy boxes:
            mac::HMAC_SHA1,
        ]),
        host_key_certificates: Cow::Borrowed(&[]),
        compression: Preferred::DEFAULT.compression.clone(),
    }
}

/// Accept any host key: these are LAN controllers reached by IP with no known-hosts store,
/// so this is trust-on-first-use, exactly what the system `ssh` did with
/// `StrictHostKeyChecking=no`. The trust that matters is the mutual-TLS client cert we
/// mint afterwards, not the SSH host key.
struct AcceptAnyHost;

impl client::Handler for AcceptAnyHost {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        _server_public_key: &PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        Ok(true)
    }
}

/// Drive an async future to completion from a blocking context.
///
/// The `Ssh` methods are blocking and are called from `tokio::task::spawn_blocking`, where
/// a runtime context is already entered — so building a runtime and `block_on`-ing it right
/// here would panic ("cannot start a runtime from within a runtime"). Running it on a fresh
/// OS thread, which has no runtime context, side-steps that. The thread is scoped so the
/// future may borrow `self`/`cmd`/`stdin` without `'static`.
fn block_on<F>(fut: F) -> F::Output
where
    F: Future + Send,
    F::Output: Send,
{
    std::thread::scope(|scope| {
        scope
            .spawn(|| {
                let rt = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .expect("build a current-thread runtime for SSH");
                rt.block_on(fut)
            })
            .join()
            .expect("SSH worker thread panicked")
    })
}

impl Ssh {
    pub fn new(host: impl Into<String>, user: impl Into<String>, auth: Auth) -> Self {
        Ssh { host: host.into(), user: user.into(), auth, route: c4_net::Route::Direct }
    }

    /// The same login, reached by `route`.
    pub fn via(mut self, route: c4_net::Route) -> Self {
        self.route = route;
        self
    }

    /// Connect and authenticate, returning a live session handle.
    async fn open(&self) -> Result<client::Handle<AcceptAnyHost>, SshError> {
        self.open_with(client::Config {
            inactivity_timeout: Some(INACTIVITY_TIMEOUT),
            preferred: preferred(),
            ..Default::default()
        })
        .await
    }

    async fn open_with(&self, config: client::Config) -> Result<client::Handle<AcceptAnyHost>, SshError> {
        let config = Arc::new(config);
        let connect = async {
            let stream = self.route.connect(&self.host, 22).await?;
            client::connect_stream(config, stream, AcceptAnyHost).await
        };
        let mut handle = tokio::time::timeout(CONNECT_TIMEOUT, connect)
            .await
            .map_err(|_| SshError::Connect { host: self.host.clone(), msg: "timed out".into() })?
            .map_err(|e| SshError::Connect { host: self.host.clone(), msg: e.to_string() })?;

        let authed = match &self.auth {
            Auth::Password(pw) => handle
                .authenticate_password(&self.user, pw)
                .await
                .map_err(|e| SshError::Transport { host: self.host.clone(), msg: e.to_string() })?
                .success(),
            Auth::Key(path) => {
                let key = russh::keys::load_secret_key(path, None).map_err(|e| {
                    SshError::Transport {
                        host: self.host.clone(),
                        msg: format!("load key {}: {e}", path.display()),
                    }
                })?;
                self.auth_with_key(&mut handle, key).await?
            }
            Auth::KeyPem(pem) => {
                let key = PrivateKey::from_openssh(pem).map_err(|e| SshError::Transport {
                    host: self.host.clone(),
                    msg: format!("decode stored key: {e}"),
                })?;
                self.auth_with_key(&mut handle, key).await?
            }
        };
        if !authed {
            return Err(SshError::Auth { host: self.host.clone() });
        }
        Ok(handle)
    }

    /// Authenticate a live handle with an already-loaded private key, negotiating the best
    /// RSA signature hash the server supports. Shared by [`Auth::Key`] and [`Auth::KeyPem`].
    async fn auth_with_key(
        &self,
        handle: &mut client::Handle<AcceptAnyHost>,
        key: PrivateKey,
    ) -> Result<bool, SshError> {
        let hash = handle
            .best_supported_rsa_hash()
            .await
            .map_err(|e| SshError::Transport { host: self.host.clone(), msg: e.to_string() })?
            .flatten();
        Ok(handle
            .authenticate_publickey(&self.user, PrivateKeyWithHashAlg::new(Arc::new(key), hash))
            .await
            .map_err(|e| SshError::Transport { host: self.host.clone(), msg: e.to_string() })?
            .success())
    }

    /// Open, run one command (optionally feeding `stdin` to it), collect stdout, disconnect.
    async fn exec_once(
        &self,
        cmd: &str,
        stdin: Option<&[u8]>,
        check: bool,
        max: Option<usize>,
    ) -> Result<Vec<u8>, SshError> {
        let handle = self.open().await?;
        let transport =
            |e: russh::Error| SshError::Transport { host: self.host.clone(), msg: e.to_string() };

        let mut channel = handle.channel_open_session().await.map_err(transport)?;
        channel.exec(true, cmd).await.map_err(transport)?;
        if let Some(data) = stdin {
            channel.data(data).await.map_err(transport)?;
            channel.eof().await.map_err(transport)?;
        }

        let mut stdout: Vec<u8> = Vec::new();
        let mut stderr: Vec<u8> = Vec::new();
        let mut code: Option<u32> = None;
        while let Some(msg) = channel.wait().await {
            match msg {
                ChannelMsg::Data { ref data } => {
                    stdout.extend_from_slice(data);
                    if max.is_some_and(|m| stdout.len() > m) {
                        let _ = handle.disconnect(Disconnect::ByApplication, "", "").await;
                        return Err(SshError::TooLarge { host: self.host.clone(), cmd: cmd.to_string(), max: max.unwrap_or_default() });
                    }
                }
                ChannelMsg::ExtendedData { ref data, .. } => stderr.extend_from_slice(data),
                ChannelMsg::ExitStatus { exit_status } => code = Some(exit_status),
                _ => {}
            }
        }
        let _ = handle.disconnect(Disconnect::ByApplication, "", "").await;

        let code = code.unwrap_or(0);
        if check && code != 0 {
            let msg = String::from_utf8_lossy(if stderr.is_empty() { &stdout } else { &stderr });
            return Err(SshError::Command {
                host: self.host.clone(),
                cmd: cmd.to_string(),
                code: code as i32,
                msg: msg.trim().chars().take(300).collect(),
            });
        }
        Ok(stdout)
    }

    /// Blocking: run `exec_once`, retrying transient login/handshake failures.
    fn exec(&self, cmd: &str, stdin: Option<&[u8]>, check: bool) -> Result<String, SshError> {
        self.exec_bytes(cmd, stdin, check, None).map(|out| String::from_utf8_lossy(&out).into_owned())
    }

    fn exec_bytes(&self, cmd: &str, stdin: Option<&[u8]>, check: bool, max: Option<usize>) -> Result<Vec<u8>, SshError> {
        let mut last: Option<SshError> = None;
        for attempt in 0..AUTH_TRIES {
            match block_on(self.exec_once(cmd, stdin, check, max)) {
                Ok(out) => return Ok(out),
                Err(e) if !e.retryable() => return Err(e),
                Err(e) => {
                    last = Some(e);
                    if attempt + 1 < AUTH_TRIES {
                        std::thread::sleep(RETRY_DELAY);
                    }
                }
            }
        }
        Err(last.expect("loop sets it on every error path"))
    }

    /// Run a remote command, capturing stdout. With `check`, a non-zero exit is an error.
    pub fn run(&self, cmd: &str, check: bool) -> Result<String, SshError> {
        self.exec(cmd, None, check)
    }

    /// Run a remote command and keep its stdout as bytes (a file or a tar stream). Stops with
    /// [`SshError::TooLarge`] once more than `max` bytes arrive.
    pub fn run_bytes(&self, cmd: &str, check: bool, max: usize) -> Result<Vec<u8>, SshError> {
        self.exec_bytes(cmd, None, check, Some(max))
    }

    /// Reachable and authenticating?
    pub fn ok(&self) -> bool {
        self.run("echo oc-ok", false).map(|o| o.trim() == "oc-ok").unwrap_or(false)
    }

    pub fn read_file(&self, path: &str) -> Option<String> {
        let out = self.run(&format!("cat {path} 2>/dev/null"), false).ok()?;
        (!out.trim().is_empty()).then_some(out)
    }

    pub fn exists(&self, path: &str) -> bool {
        self.run(&format!("test -e {path} && echo oc-yes"), false)
            .map(|o| o.trim() == "oc-yes")
            .unwrap_or(false)
    }

    /// Pipe bytes into a remote command's stdin — how a chain file lands, without scp.
    pub fn put_stream(&self, data: &[u8], remote_cmd: &str) -> Result<String, SshError> {
        self.exec(remote_cmd, Some(data), true)
    }

    /// Blocking: run a command, optionally feeding it `stdin`, and keep its stdout as bytes. A
    /// non-zero exit is an error carrying its stderr; more than `max` bytes stops it.
    pub fn run_with(&self, cmd: &str, stdin: Option<&[u8]>, max: usize) -> Result<Vec<u8>, SshError> {
        self.exec_bytes(cmd, stdin, true, Some(max))
    }

    /// An interactive login shell on a pseudo-terminal of `cols` x `rows`, as `ssh -t` gives.
    /// Async, on the caller's runtime, which must outlive the shell. Read with
    /// [`ShellReader::next`]; type, resize and close with the [`ShellWriter`].
    pub async fn open_shell(&self, term: &str, cols: u32, rows: u32) -> Result<(ShellReader, ShellWriter), SshError> {
        let handle = self.open_long_lived().await?;
        let transport = |e: russh::Error| SshError::Transport { host: self.host.clone(), msg: e.to_string() };
        let channel = handle.channel_open_session().await.map_err(transport)?;
        channel.request_pty(true, term, cols, rows, 0, 0, &[]).await.map_err(transport)?;
        channel.request_shell(true).await.map_err(transport)?;
        let (read, write) = channel.split();
        Ok((ShellReader { read }, ShellWriter { write, handle, host: self.host.clone() }))
    }

    /// A long-lived command with no terminal (`sh`, for a session that keeps its folder and
    /// variables between commands): its stdin is what the [`ShellWriter`] sends.
    pub async fn open_stream(&self, cmd: &str) -> Result<(ShellReader, ShellWriter), SshError> {
        let handle = self.open_long_lived().await?;
        let transport = |e: russh::Error| SshError::Transport { host: self.host.clone(), msg: e.to_string() };
        let channel = handle.channel_open_session().await.map_err(transport)?;
        channel.exec(true, cmd).await.map_err(transport)?;
        let (read, write) = channel.split();
        Ok((ShellReader { read }, ShellWriter { write, handle, host: self.host.clone() }))
    }

    /// Connect for something that may sit idle: no inactivity cut-off, keepalives instead.
    /// Retries the login through the controllers' spurious refusals.
    async fn open_long_lived(&self) -> Result<client::Handle<AcceptAnyHost>, SshError> {
        let mut last = None;
        for attempt in 0..AUTH_TRIES {
            let config = client::Config {
                inactivity_timeout: None,
                keepalive_interval: Some(SHELL_KEEPALIVE),
                keepalive_max: SHELL_KEEPALIVE_MAX,
                preferred: preferred(),
                ..Default::default()
            };
            match self.open_with(config).await {
                Ok(handle) => return Ok(handle),
                Err(e) if !e.retryable() => return Err(e),
                Err(e) => last = Some(e),
            }
            if attempt + 1 < AUTH_TRIES {
                tokio::time::sleep(RETRY_DELAY).await;
            }
        }
        Err(last.expect("loop sets it on every error path"))
    }

    /// Blocking: run one command and keep stdout, stderr and the exit status apart, each cut at
    /// `max` bytes, giving up after `timeout`. A failed login is retried; the command itself is
    /// never sent twice.
    pub fn run_captured(&self, cmd: &str, timeout: Duration, max: usize) -> Result<Captured, SshError> {
        block_on(self.capture_once(cmd, timeout, max))
    }

    async fn capture_once(&self, cmd: &str, timeout: Duration, max: usize) -> Result<Captured, SshError> {
        let mut handle = None;
        let mut last = None;
        for attempt in 0..AUTH_TRIES {
            match self.open().await {
                Ok(h) => {
                    handle = Some(h);
                    break;
                }
                Err(e) if !e.retryable() => return Err(e),
                Err(e) => last = Some(e),
            }
            if attempt + 1 < AUTH_TRIES {
                tokio::time::sleep(RETRY_DELAY).await;
            }
        }
        let Some(handle) = handle else { return Err(last.expect("loop sets it on every error path")) };
        let transport = |e: russh::Error| SshError::Transport { host: self.host.clone(), msg: e.to_string() };
        let mut channel = handle.channel_open_session().await.map_err(transport)?;
        channel.exec(true, cmd).await.map_err(transport)?;
        channel.eof().await.map_err(transport)?;
        let mut out = Captured::default();
        let read = async {
            while let Some(msg) = channel.wait().await {
                match msg {
                    ChannelMsg::Data { ref data } => keep(&mut out.stdout, data, max, &mut out.truncated),
                    ChannelMsg::ExtendedData { ref data, .. } => keep(&mut out.stderr, data, max, &mut out.truncated),
                    ChannelMsg::ExitStatus { exit_status } => out.exit = Some(exit_status),
                    _ => {}
                }
                if out.truncated && out.stdout.len() >= max && out.stderr.len() >= max {
                    break;
                }
            }
        };
        if tokio::time::timeout(timeout, read).await.is_err() {
            out.timed_out = true;
        }
        let _ = handle.disconnect(Disconnect::ByApplication, "", "").await;
        Ok(out)
    }
}

fn keep(to: &mut Vec<u8>, data: &[u8], max: usize, truncated: &mut bool) {
    let room = max.saturating_sub(to.len());
    if data.len() > room {
        *truncated = true;
    }
    to.extend_from_slice(&data[..data.len().min(room)]);
}

/// What one command printed and how it ended.
#[derive(Clone, Debug, Default)]
pub struct Captured {
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    /// None when it was cut off (a timeout) or the server didn't say.
    pub exit: Option<u32>,
    /// Some output was past the cap and left out.
    pub truncated: bool,
    /// It was still running at the timeout; the connection was closed on it.
    pub timed_out: bool,
}

/// What an interactive shell sends back.
#[derive(Debug)]
pub enum ShellEvent {
    /// Terminal output, raw bytes (stdout and stderr share the pseudo-terminal).
    Output(Vec<u8>),
    /// The shell exited, with its status when the server said.
    Exit(Option<u32>),
}

/// The reading side of [`Ssh::open_shell`].
pub struct ShellReader {
    read: ChannelReadHalf,
}

impl ShellReader {
    /// The next output, or the exit. `None` once the channel is closed.
    pub async fn next(&mut self) -> Option<ShellEvent> {
        loop {
            match self.read.wait().await? {
                ChannelMsg::Data { data } | ChannelMsg::ExtendedData { data, .. } => return Some(ShellEvent::Output(data.to_vec())),
                ChannelMsg::ExitStatus { exit_status } => return Some(ShellEvent::Exit(Some(exit_status))),
                ChannelMsg::ExitSignal { .. } => return Some(ShellEvent::Exit(None)),
                ChannelMsg::Close => return None,
                _ => {}
            }
        }
    }
}

/// The writing side of [`Ssh::open_shell`]; it owns the connection, so dropping it hangs up.
pub struct ShellWriter {
    write: ChannelWriteHalf<client::Msg>,
    handle: client::Handle<AcceptAnyHost>,
    host: String,
}

impl ShellWriter {
    /// Keystrokes or pasted text, as the terminal encodes them.
    pub async fn send(&self, bytes: &[u8]) -> Result<(), SshError> {
        self.write.data(bytes).await.map_err(|e| SshError::Transport { host: self.host.clone(), msg: e.to_string() })
    }

    /// The terminal was resized to `cols` x `rows`.
    pub async fn resize(&self, cols: u32, rows: u32) -> Result<(), SshError> {
        self.write.window_change(cols, rows, 0, 0).await.map_err(|e| SshError::Transport { host: self.host.clone(), msg: e.to_string() })
    }

    /// No more input: the command reads end of file and can finish (`wc -c` then prints its
    /// count), while its output can still be read.
    pub async fn eof(&self) -> Result<(), SshError> {
        self.write.eof().await.map_err(|e| SshError::Transport { host: self.host.clone(), msg: e.to_string() })
    }

    /// Hang up: close the channel and the connection.
    pub async fn close(self) {
        let _ = self.write.eof().await;
        let _ = self.write.close().await;
        let _ = self.handle.disconnect(Disconnect::ByApplication, "", "").await;
    }
}

/// The factory root password, valid up to OS 3.0 and again after the OS-4.2 bootstrap
/// re-enables password SSH. On a 3.1–4.1 box the MAC-derived one is tried before it.
pub const FACTORY_PASSWORD: &str = "t0talc0ntr0l4!";

/// The ordered list of `(user, auth)` logins to try for a password takeover, best first:
/// a dealer-supplied password, then the MAC-derived default (only for a Control4 unit, and
/// only where that era uses it), then the factory password. All as `root`.
///
/// This is just the ordering; [`first_working`] is what actually tries them. On OS 4.2+
/// the caller runs the REST bootstrap first and then this ladder finds the factory login.
pub fn candidates(
    era: c4_dialect::TakeoverEra,
    dealer_password: Option<&str>,
    mac: Option<&str>,
) -> Vec<(String, Auth)> {
    use c4_dialect::TakeoverEra;
    let mut out: Vec<(String, Auth)> = Vec::new();
    if let Some(pw) = dealer_password.filter(|p| !p.trim().is_empty()) {
        out.push(("root".into(), Auth::Password(pw.to_string())));
    }
    // The MAC-derived default only exists from OS 3.1; don't bother on Legacy.
    if era != TakeoverEra::Legacy {
        if let Some(mac) = mac {
            if super::authderive::is_control4_mac(mac) {
                if let Some(pw) = super::authderive::derive_root_pw(mac) {
                    out.push(("root".into(), Auth::Password(pw)));
                }
            }
        }
    }
    out.push(("root".into(), Auth::Password(FACTORY_PASSWORD.into())));
    out
}

/// Try each login in order, by `route`; return the first that answers. Blocking.
pub fn first_working(host: &str, route: &c4_net::Route, candidates: &[(String, Auth)]) -> Option<Ssh> {
    for (user, auth) in candidates {
        let ssh = Ssh::new(host, user.clone(), auth.clone()).via(route.clone());
        if ssh.ok() {
            return Some(ssh);
        }
    }
    None
}

/// Generate a fresh keypair for durable key login, returning `(private-key OpenSSH PEM,
/// one-line OpenSSH public key)`. RSA because every controller's SSH accepts it, from the
/// oldest Dropbear to modern OpenSSH; the key is generated in-process from OS entropy, so
/// there is nothing to install and no `ssh-keygen` to shell out to.
pub fn generate_keypair(comment: &str) -> Result<(String, String), SshError> {
    let mut rng = OsRng;
    let mut key = PrivateKey::random(&mut rng, russh::keys::Algorithm::Rsa { hash: None })
        .map_err(|e| SshError::KeyGen(e.to_string()))?;
    key.set_comment(comment);
    let pem = key
        .to_openssh(russh::keys::ssh_key::LineEnding::LF)
        .map_err(|e| SshError::KeyGen(e.to_string()))?
        .to_string();
    let public = key.public_key().to_openssh().map_err(|e| SshError::KeyGen(e.to_string()))?;
    Ok((pem, public))
}

/// Append `public_key` (one OpenSSH authorized_keys line) to root's `authorized_keys`,
/// creating `~/.ssh` with safe permissions if needed, and only if the key is not already
/// there — so a re-run does not stack duplicates. This is how a takeover earns durable key
/// access after the one-time password (or bootstrap) login, so later runs need no password.
///
/// Writes the file the box's SSH daemon actually reads: OpenSSH (OS 4.2+) reads
/// `$HOME/.ssh/authorized_keys`; Control4's Dropbear reads `/etc/.ssh/authorized_keys`
/// (verified — its host keys live there too, and `$HOME/.ssh` is ignored), so that one is
/// written whenever it exists. `grep -qF` keeps a re-run from stacking duplicates; the
/// `grep||echo` is braced so a failed setup can't fall through to a blind append.
pub fn install_authorized_key(ssh: &Ssh, public_key: &str) -> Result<(), SshError> {
    let key = public_key.trim();
    // `chmod go-w` (not a fixed mode) only strips group/other write — what both daemons
    // require — so an existing file's read bits, e.g. Control4's 644 on /etc/.ssh, are left
    // as found.
    let script = format!(
        "add() {{ \
           d=\"$1\"; mkdir -p \"$d\" && chmod go-w \"$d\" && \
           touch \"$d/authorized_keys\" && chmod go-w \"$d/authorized_keys\" && \
           {{ grep -qF {key:?} \"$d/authorized_keys\" || echo {key:?} >> \"$d/authorized_keys\"; }}; \
         }}; \
         add \"$HOME/.ssh\"; \
         [ -d /etc/.ssh ] && add /etc/.ssh; \
         true"
    );
    ssh.run(&script, true).map(|_| ())
}

/// An OS-entropy RNG that satisfies ssh-key's `rand_core` (0.10) `CryptoRng`, for one-time
/// key generation. Backed by `getrandom`, so no extra `rand` version is pulled in.
struct OsRng;

impl russh::keys::ssh_key::rand_core::TryRng for OsRng {
    type Error = std::convert::Infallible;
    fn try_next_u32(&mut self) -> Result<u32, Self::Error> {
        let mut b = [0u8; 4];
        self.try_fill_bytes(&mut b)?;
        Ok(u32::from_ne_bytes(b))
    }
    fn try_next_u64(&mut self) -> Result<u64, Self::Error> {
        let mut b = [0u8; 8];
        self.try_fill_bytes(&mut b)?;
        Ok(u64::from_ne_bytes(b))
    }
    fn try_fill_bytes(&mut self, dst: &mut [u8]) -> Result<(), Self::Error> {
        getrandom::fill(dst).expect("OS entropy source");
        Ok(())
    }
}
impl russh::keys::ssh_key::rand_core::TryCryptoRng for OsRng {}

/// Turn password SSH back off and reload sshd — the reverse of the OS-4.2 bootstrap, for a
/// takeover revert. Only flips the `PasswordAuthentication yes` the bootstrap set, so a box
/// that already allowed passwords is unchanged.
pub fn disable_password_auth(ssh: &Ssh) -> Result<(), SshError> {
    ssh.run(
        "sed -i 's/^PasswordAuthentication yes/PasswordAuthentication no/' /etc/ssh/sshd_config; \
         pkill -HUP sshd",
        false,
    )
    .map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use russh::keys::Algorithm;

    #[test]
    fn generated_keypair_is_rsa_and_round_trips() {
        let (pem, public) = generate_keypair("openComposer@test").unwrap();
        assert!(public.starts_with("ssh-rsa "), "public: {public}");
        assert!(public.contains("openComposer@test"));
        // The stored PEM decodes back to a usable private key — what `Auth::KeyPem` does.
        let key = PrivateKey::from_openssh(&pem).unwrap();
        assert_eq!(key.public_key().to_openssh().unwrap(), public);
    }

    #[test]
    fn preferred_offers_both_modern_and_legacy() {
        let p = preferred();
        // Modern (what a Dropbear-2020 box negotiates).
        assert!(p.kex.contains(&kex::CURVE25519));
        assert!(p.cipher.contains(&cipher::CHACHA20_POLY1305));
        // Legacy (what an old controller only speaks) is offered too.
        assert!(p.kex.contains(&kex::DH_G14_SHA1));
        assert!(p.cipher.contains(&cipher::AES_256_CTR));
        assert!(p.mac.contains(&mac::HMAC_SHA1));
        // Host keys include bare ssh-rsa for old boxes.
        assert!(p.key.contains(&Algorithm::Rsa { hash: None }));
    }

    #[test]
    fn candidate_ladder_order() {
        use c4_dialect::TakeoverEra;
        let mac = "00:0F:FF:00:00:01";

        // Derived era, dealer pw + a Control4 MAC: dealer, then derived, then factory.
        let c = candidates(TakeoverEra::Derived, Some("dealerpw"), Some(mac));
        let pw = |a: &Auth| match a {
            Auth::Password(p) => p.clone(),
            _ => String::new(),
        };
        assert_eq!(pw(&c[0].1), "dealerpw");
        assert_eq!(pw(&c[2].1), FACTORY_PASSWORD);
        assert_eq!(c.len(), 3);

        // Legacy era skips the MAC-derived password entirely.
        let c = candidates(TakeoverEra::Legacy, None, Some(mac));
        assert_eq!(c.len(), 1);
        assert_eq!(pw(&c[0].1), FACTORY_PASSWORD);

        // A non-Control4 MAC contributes no derived password.
        let c = candidates(TakeoverEra::Derived, None, Some("ac:de:48:00:11:22"));
        assert_eq!(c.len(), 1);
    }
}
