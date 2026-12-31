//! The controller's system manager (sysmand): a line-at-a-time text service on TCP 5810, over
//! mutual TLS. Use the site's System Manager pin when configured, otherwise Director's pin.
//! Composer's controller Logging tab uses it to show and set log levels; openComposer's
//! System page also reads the machine's health from it ([`sysinfo`](mod@crate::sysinfo)), follows log files
//! live, and runs the few actions in [`SysmanAction`]. Its `help` lists more (network setup,
//! backups, restarting or killing every daemon); nothing here sends those.
//!
//! A command is one line. The answer is lines ending in `OK`, or an `ERROR: <why>` line and
//! then `ERROR` (`OK` seen on OS 3.4 and 4.3, `ERROR` on 3.4). `log` answers with a table: a
//! header, then one row per logger (name, type, level, status, appender, destination; a named
//! logger with no destination of its own leaves the last two empty). One name can have more
//! than one row: `director` is both a syslog and a program logger, and setting it changes only
//! the program row (seen on OS 3.4). `tail <file>` never ends: it sends the file's last lines,
//! then each new one, until the connection closes (seen on OS 3.3); a file that doesn't exist
//! answers `Usage: tail <file>` and `OK`.
//!
//! The crate root is the transport and the closed set of actions; [`sysinfo`](mod@sysinfo) parses what the
//! machine reports. Authentication is the caller's client identity and the service certificate pin
//! ([`c4_soap::soap::Identity`]); nothing here stores either.

use std::sync::Arc;
use std::time::Duration;

use rustls::pki_types::ServerName;
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncRead, AsyncWriteExt};
use tokio_rustls::{TlsConnector, client::TlsStream};
use tokio_stream::StreamExt;
use tokio_util::codec::{AnyDelimiterCodec, FramedRead, LinesCodec};

use c4_net::{Stream, Target};
use c4_soap::soap::{Identity, SoapError, tls_config};

pub mod sysinfo;
use crate::sysinfo::{About, ProcPoll, Service, SysInfo};

pub const PORT: u16 = 5810;

/// The levels `log help` lists, most to least severe. `default` hands the logger back to the
/// global default.
pub const LEVELS: &[&str] = &["fatal", "emerg", "alert", "crit", "error", "warning", "notice", "info", "debug", "trace", "default"];

/// Connecting, plus the whole answer (`log` is about 9 KB).
const TIMEOUT: Duration = Duration::from_secs(15);
/// The longest line read; a peer can't make one grow without bound.
const MAX_LINE: usize = 1 << 20;

#[derive(Debug, thiserror::Error)]
pub enum SysmanError {
    #[error(transparent)]
    Tls(#[from] SoapError),
    #[error("the controller's system manager is unreachable at {host}:{}: {source}", PORT)]
    Connect { host: String, source: std::io::Error },
    #[error("the controller's system manager refused “{command}”: {reason}")]
    Refused { command: String, reason: String },
    #[error("the controller's system manager didn't answer “{command}” within {} s", TIMEOUT.as_secs())]
    Timeout { command: String },
    #[error("the controller's system manager stopped answering “{command}”: {source}")]
    Read { command: String, source: std::io::Error },
    #[error("{0}")]
    BadArgument(String),
}

pub type Result<T, E = SysmanError> = std::result::Result<T, E>;

/// One row of `log`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Logger {
    pub logger: String,
    /// syslog, program, named or driver.
    #[serde(rename = "type")]
    pub kind: String,
    pub level: String,
    /// `set`, or `defaulted` when it follows the global default.
    pub status: String,
    pub appender: String,
    pub destination: String,
}

/// A logger name as `log` lists them. Anything else is refused before it is sent: a space or a
/// line break would let the name carry a second argument or a second command, and `help` and
/// `reload` are `log`'s own subcommands.
pub fn check_logger(name: &str) -> Result<()> {
    let ok = !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'));
    if !ok || matches!(name, "help" | "reload") {
        return Err(SysmanError::BadArgument(format!("“{name}” isn't a logger name; call log_level without a level for the list")));
    }
    Ok(())
}

pub fn check_level(level: &str) -> Result<()> {
    if !LEVELS.contains(&level) {
        return Err(SysmanError::BadArgument(format!("“{level}” isn't a log level; use one of {}", LEVELS.join(", "))));
    }
    Ok(())
}

/// The rows of a `log` answer, header skipped.
pub fn parse_loggers(lines: &[String]) -> Vec<Logger> {
    lines
        .iter()
        .filter_map(|line| {
            let mut t = line.split_whitespace();
            let (logger, kind, level, status) = (t.next()?, t.next()?, t.next()?, t.next()?);
            if (logger, kind) == ("Logger", "Type") {
                return None;
            }
            Some(Logger {
                logger: logger.into(),
                kind: kind.into(),
                level: level.into(),
                status: status.into(),
                appender: t.next().unwrap_or_default().into(),
                destination: t.collect::<Vec<_>>().join(" "),
            })
        })
        .collect()
}

/// Every logger, or the rows for one.
pub async fn loggers(host: &Target, identity: &Identity, pin: Option<&str>, name: Option<&str>) -> Result<Vec<Logger>> {
    let line = match name {
        Some(n) => {
            check_logger(n)?;
            format!("log {n}")
        }
        None => "log".to_string(),
    };
    Ok(parse_loggers(&command(host, identity, pin, &line).await?))
}

/// Set `name` to `level` and read it back. Returns the rows as the controller now has them;
/// an answer of `OK` whose readback shows the level on none of the name's rows counts as a
/// failure (a set changes one row of a name that has several).
pub async fn set_level(host: &Target, identity: &Identity, pin: Option<&str>, name: &str, level: &str) -> Result<Vec<Logger>> {
    check_logger(name)?;
    check_level(level)?;
    let line = format!("log {name} {level}");
    command(host, identity, pin, &line).await?;
    let rows = loggers(host, identity, pin, Some(name)).await?;
    if !took(&rows, level) {
        let now: Vec<String> = rows.iter().map(|r| format!("{} {} ({})", r.kind, r.level, r.status)).collect();
        return Err(SysmanError::Refused { command: line, reason: format!("it answered OK, but {name} reads back as {}", now.join(", ")) });
    }
    Ok(rows)
}

/// Whether a readback shows `level` set. A set changes one row of a name that has several, so
/// one row is enough. `default` shows the global default's level, whatever it is, so only the
/// status says it took.
fn took(rows: &[Logger], level: &str) -> bool {
    rows.iter().any(|r| if level == "default" { r.status == "defaulted" } else { r.level == level })
}

/// A connection of its own to the system manager.
async fn open(to: &Target, identity: &Identity, pin: Option<&str>) -> Result<TlsStream<Stream>> {
    Ok(open_seen(to, identity, pin).await?.0)
}

async fn open_seen(to: &Target, identity: &Identity, pin: Option<&str>) -> Result<(TlsStream<Stream>, String)> {
    let (config, seen) = tls_config(identity, pin)?;
    let host = to.host.as_str();
    let tcp = to.route.connect(host, PORT).await.map_err(|source| SysmanError::Connect { host: host.into(), source })?;
    let name = ServerName::try_from(host.to_string()).map_err(|e| SysmanError::Connect { host: host.into(), source: std::io::Error::other(e) })?;
    let stream = TlsConnector::from(Arc::new(config)).connect(name, tcp).await.map_err(|source| SysmanError::Connect { host: host.into(), source })?;
    let fingerprint = seen.lock().ok().and_then(|v| v.clone()).unwrap_or_default();
    Ok((stream, fingerprint))
}

/// Bind subsequent identity checks and reboot to the same secondary's TLS certificate.
pub async fn fingerprint(to: &Target, identity: &Identity) -> Result<String> {
    let (_, pin) = tokio::time::timeout(TIMEOUT, open_seen(to, identity, None)).await
        .map_err(|_| SysmanError::Timeout { command: "controller identification".into() })??;
    if pin.is_empty() { return Err(SysmanError::BadArgument("No certificate fingerprint".into())); }
    Ok(pin)
}

/// Send one command on a connection of its own and return the answer's lines before `OK`.
pub async fn command(host: &Target, identity: &Identity, pin: Option<&str>, line: &str) -> Result<Vec<String>> {
    let end = tokio::time::Instant::now() + TIMEOUT;
    let tls = tokio::time::timeout_at(end, open(host, identity, pin)).await
        .map_err(|_| SysmanError::Timeout { command: line.into() })??;
    exchange(tls, line, end).await
}

async fn exchange<S: AsyncRead + tokio::io::AsyncWrite + Unpin>(
    mut stream: S, line: &str, end: tokio::time::Instant,
) -> Result<Vec<String>> {
    let timeout = || SysmanError::Timeout { command: line.into() };
    let io = |source| SysmanError::Read { command: line.into(), source };
    tokio::time::timeout_at(end, stream.write_all(format!("{line}\n").as_bytes())).await
        .map_err(|_| timeout())?.map_err(io)?;
    // Shutdown can interrupt the reply. Follow recovery without sending a second reboot.
    match tokio::time::timeout_at(end, read_answer(stream)).await {
        Err(_) | Ok(Err(_)) if line == "reboot" =>
            Ok(vec!["Reboot sent without acknowledgement. Check recovery before retrying.".into()]),
        Err(_) => Err(timeout()),
        Ok(Err(e)) => Err(io(e)),
        Ok(Ok(Ok(lines))) => Ok(lines),
        Ok(Ok(Err(lines))) => {
            let reason: Vec<&str> = lines.iter().map(|l| l.strip_prefix("ERROR:").unwrap_or(l).trim()).filter(|l| !l.is_empty()).collect();
            Err(SysmanError::Refused { command: line.into(), reason: reason.join("; ") })
        }
    }
}

// ---- the machine --------------------------------------------------------------------------------

/// Every service the system manager runs and whether it starts at boot.
pub async fn services(host: &Target, identity: &Identity, pin: Option<&str>) -> Result<Vec<Service>> {
    Ok(sysinfo::parse_services(&command(host, identity, pin, "status").await?))
}

/// Load, memory and processes: cheap enough to ask every few seconds.
pub async fn procpoll(host: &Target, identity: &Identity, pin: Option<&str>) -> Result<ProcPoll> {
    Ok(sysinfo::parse_procpoll(&command(host, identity, pin, "procpoll").await?.join("\n")))
}

/// Disks, interfaces, sockets, processes, packages and the kernel log (about 60 KB; the
/// controller runs `dpkg -l` and `netstat` for it, so ask on demand, not on a timer).
pub async fn sysinfo(host: &Target, identity: &Identity, pin: Option<&str>) -> Result<SysInfo> {
    Ok(sysinfo::parse_sysinfo(&command(host, identity, pin, "sysinfo").await?.join("\n")))
}

/// Who the controller is and what its clock says. Each part is its own command, asked
/// together; a part the controller refuses is left empty rather than failing the rest.
pub async fn about(host: &Target, identity: &Identity, pin: Option<&str>) -> Result<About> {
    let one = |line: &'static str| async move { command(host, identity, pin, line).await.map(|l| l.join(" ").trim().to_string()) };
    let (cn, uuid, tag, version, date, time, zone) =
        tokio::join!(one("commonname"), one("uuid"), one("servicetag"), one("systemversion"), one("date"), one("time"), one("timezone"));
    let (net, director) = tokio::join!(command(host, identity, pin, "net real"), command(host, identity, pin, "net director"));
    // A controller that can't be reached fails every part; say so instead of showing blanks.
    let common_name = match (cn, &version) {
        (Err(e), Err(_)) => return Err(e),
        (cn, _) => cn.unwrap_or_default(),
    };
    let net = sysinfo::key_values(&net.unwrap_or_default());
    let (model, mac) = sysinfo::model_and_mac(&common_name);
    Ok(About {
        model,
        mac,
        common_name,
        uuid: uuid.unwrap_or_default(),
        service_tag: tag.unwrap_or_default(),
        system_version: version.unwrap_or_default(),
        hostname: net.get("hostname").cloned().unwrap_or_default(),
        nameservers: ["nameserver1", "nameserver2", "nameserver3"].iter().filter_map(|k| net.get(*k)).filter(|v| !v.is_empty()).cloned().collect(),
        director_host: director.map(|l| l.join("").trim() == "1").unwrap_or(false),
        date: date.unwrap_or_default(),
        time: time.unwrap_or_default(),
        timezone: zone.unwrap_or_default(),
    })
}

/// The zone names `timezone` accepts.
pub async fn timezones(host: &Target, identity: &Identity, pin: Option<&str>) -> Result<Vec<String>> {
    Ok(command(host, identity, pin, "timezones").await?.into_iter().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect())
}

/// Whether the controller can reach `host` (and `port`), in its own words. With no host it
/// checks its own default targets.
pub async fn net_test(host: &Target, identity: &Identity, pin: Option<&str>, target: Option<&str>, port: Option<u16>) -> Result<Vec<String>> {
    let line = match target {
        Some(t) => {
            check_host(t)?;
            match port {
                Some(p) => format!("net test {t} {p}"),
                None => format!("net test {t}"),
            }
        }
        None => "net test".into(),
    };
    command(host, identity, pin, &line).await
}

/// A host name or address to test: letters, digits, dots, dashes and colons only, so it can't
/// carry a second argument or command.
pub fn check_host(h: &str) -> Result<()> {
    if h.is_empty() || h.len() > 253 || !h.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':')) {
        return Err(SysmanError::BadArgument(format!("“{h}” isn't a host name or address")));
    }
    Ok(())
}

// ---- following a log ------------------------------------------------------------------------

/// A file `tail` may follow: an absolute path of plain characters, never `..`. The System page
/// offers the files `log` lists.
pub fn check_file(path: &str) -> Result<()> {
    let ok = path.starts_with('/')
        && path.len() < 512
        && !path.split('/').any(|p| p == "..")
        && path.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '_' | '-' | '.'));
    if !ok {
        return Err(SysmanError::BadArgument(format!("“{path}” isn't a log file path")));
    }
    Ok(())
}

/// Follow `file` until the connection drops or `lines` returns false. Lines come in batches
/// (at most every quarter second) so a busy log doesn't flood the caller. Returns an error if
/// the file doesn't exist.
pub async fn tail(host: &Target, identity: &Identity, pin: Option<&str>, file: &str, mut lines: impl FnMut(Vec<String>) -> bool + Send) -> Result<()> {
    check_file(file)?;
    let command = format!("tail {file}");
    let mut tls = tokio::time::timeout(TIMEOUT, open(host, identity, pin)).await.map_err(|_| SysmanError::Timeout { command: command.clone() })??;
    let read_err = |source| SysmanError::Read { command: command.clone(), source };
    tls.write_all(format!("{command}\n").as_bytes()).await.map_err(read_err)?;
    // Log lines needn't be UTF-8, so they're split as bytes and decoded lossily.
    let mut frames = FramedRead::new(tls, AnyDelimiterCodec::new_with_max_length(b"\n".to_vec(), Vec::new(), MAX_LINE))
        .map(|r| r.map(|b| String::from_utf8_lossy(&b).trim_end_matches('\r').to_string()).map_err(std::io::Error::other));
    let first = match frames.next().await {
        None => return Ok(()),
        Some(line) => line.map_err(read_err)?,
    };
    if first.starts_with("Usage: tail") {
        return Err(SysmanError::Refused { command: command.clone(), reason: format!("{file} doesn't exist on the controller") });
    }
    let batches = tokio_stream::once(Ok::<_, std::io::Error>(first)).chain(frames).chunks_timeout(TAIL_BATCH, Duration::from_millis(250));
    let mut batches = std::pin::pin!(batches);
    while let Some(batch) = batches.next().await {
        let batch = batch.into_iter().collect::<std::io::Result<Vec<String>>>().map_err(read_err)?;
        if !lines(batch) {
            return Ok(());
        }
    }
    Ok(())
}

/// The most lines [`tail`] hands over at once.
const TAIL_BATCH: usize = 1000;

// ---- actions ----------------------------------------------------------------------------------

/// What openComposer may ask the system manager to do. A closed set, so every approval card
/// says exactly what will happen. Network setup, backups, `shutdown`, `restart` (every daemon)
/// and the rest of `help` are left out on purpose: they can take a controller off the network
/// or stop it for good, and nothing here could put it back.
///
/// The system manager keeps every enabled service running: `kill` stops one and it starts it
/// again a few seconds later, `disable` stops one and keeps it stopped (boot included), and
/// `enable` starts it. `suspend` and `resume` only freeze and thaw the process (SIGSTOP and
/// SIGCONT, same pid), so they're Pause and Continue here, not Stop and Start. All seen on a
/// 3.3.3 controller.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, schemars::JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum SysmanAction {
    /// Start a stopped service, now and at every boot (`enable`).
    #[serde(alias = "enable_service")]
    StartService { service: String },
    /// Stop a service. It stays stopped, after a controller restart too, until it is started
    /// again (`disable`).
    #[serde(alias = "disable_service")]
    StopService { service: String },
    /// Stop a running service and let the system manager start it again (`kill`).
    RestartService { service: String },
    /// Freeze a service where it is (`suspend`). It holds its connections but answers nothing
    /// until continued.
    PauseService { service: String },
    /// Let a paused service run again (`resume`).
    ContinueService { service: String },
    /// Set the clock from its time server now (`ntpsync`).
    SyncTime,
    /// Change the controller's time zone (`timezone <zone>`), a name from `timezones`.
    SetTimezone { timezone: String },
    /// Restart the controller. Everything on it stops for a few minutes.
    Reboot,
}

/// What a service's process should look like once an action has taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Expect {
    /// Running under a new pid.
    Restarted,
    /// No process by the service's name.
    Gone,
    /// A process by the service's name.
    Running,
}

/// Whether the processes named after the service (`now`) show the action took, given the ones
/// there before it was sent.
pub fn settled(expect: Expect, before: &[u32], now: &[u32]) -> bool {
    match expect {
        Expect::Restarted => !now.is_empty() && now.iter().all(|p| !before.contains(p)),
        Expect::Gone => now.is_empty(),
        Expect::Running => !now.is_empty(),
    }
}

/// How long to wait for a service to stop or come back. Director takes longest.
const SETTLE: Duration = Duration::from_secs(45);
/// How long to look for a started service's process; it appears as soon as it's started.
const START_SETTLE: Duration = Duration::from_secs(20);

/// What stopping, restarting or pausing a service interrupts, for the approval card and the
/// page's confirm. Empty when nothing on the controller is known to depend on it.
pub fn impact(service: &str, pause: bool) -> &'static str {
    match (service, pause) {
        ("director", false) => "The project stops: lights, scenes, keypads, remotes and touch screens don't respond, and Composer and openComposer disconnect until it's running again",
        ("director", true) => "Director freezes: the whole control system hangs, and nothing responds until it's continued",
        ("mosquitto", false) => "Every MQTT client drops, Zigbee included. On a 3.3 controller the Zigbee services didn't reconnect after the broker restarted, so Zigbee devices may not respond until the controller restarts",
        ("mosquitto", true) => "The MQTT broker freezes: Zigbee and every other client stop getting messages until it's continued",
        ("broker" | "nginx", false) => "The web API drops: apps, openComposer's driver files and backups and the MQTT login need it until it's back",
        ("broker" | "nginx", true) => "The web API freezes: apps and openComposer's driver files and backups hang until it's continued",
        ("zap" | "zserver2", _) => "Zigbee devices stop responding until it's running again",
        ("zwaved", _) => "Z-Wave devices stop responding until it's running again",
        ("dropbear" | "sshd", _) => "Open SSH sessions drop, openComposer's terminal and file browser included",
        ("navigator" | "control4-osd", _) => "The on-screen navigator on the controller's video output goes away until it's back",
        _ => "",
    }
}

// CORE controllers report a path and arguments, older controllers the executable alone.
fn service_process(command: &str, name: &str) -> bool {
    command.split_whitespace().next().and_then(|p| p.rsplit('/').next()) == Some(name)
}

#[test]
fn process_identity_ignores_arguments_and_directories() {
    assert!(service_process("/control4/bin/director cwd=", "director"));
    assert!(service_process("/app/bin/control4-osd --con", "control4-osd"));
    assert!(!service_process("other --director", "director"));
}

impl SysmanAction {
    /// The command lines, sent in order on their own connections.
    pub fn lines(&self) -> Vec<String> {
        match self {
            Self::StartService { service } => vec![format!("enable {service}")],
            Self::StopService { service } => vec![format!("disable {service}")],
            Self::RestartService { service } => vec![format!("kill {service}")],
            Self::PauseService { service } => vec![format!("suspend {service}")],
            Self::ContinueService { service } => vec![format!("resume {service}")],
            Self::SyncTime => vec!["ntpsync".into()],
            Self::SetTimezone { timezone } => vec![format!("timezone {timezone}")],
            Self::Reboot => vec!["reboot".into()],
        }
    }

    /// The service it acts on, if any.
    pub fn service(&self) -> Option<&str> {
        match self {
            Self::StartService { service } | Self::StopService { service } | Self::RestartService { service } | Self::PauseService { service } | Self::ContinueService { service } => Some(service),
            Self::SyncTime | Self::SetTimezone { .. } | Self::Reboot => None,
        }
    }

    /// What its process should look like afterwards. Pause and Continue keep the same pid, and
    /// the process list doesn't show a process's state, so they aren't checked.
    pub fn expect(&self) -> Option<Expect> {
        match self {
            Self::StartService { .. } => Some(Expect::Running),
            Self::StopService { .. } => Some(Expect::Gone),
            Self::RestartService { .. } => Some(Expect::Restarted),
            _ => None,
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        if let Self::SetTimezone { timezone } = self {
            let ok = !timezone.is_empty() && timezone.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '_' | '-' | '+'));
            return if ok { Ok(()) } else { Err(format!("“{timezone}” isn't a time zone name")) };
        }
        let Some(service) = self.service() else { return Ok(()) };
        if service.is_empty() || !service.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.')) {
            return Err(format!("“{service}” isn't a service name"));
        }
        // It answers every command here, so once stopped nothing could start it again.
        if service == "sysmand" {
            return Err("the system manager can't be stopped or changed from itself".into());
        }
        Ok(())
    }

    pub fn describe(&self) -> String {
        let warn = |s: &str, pause: bool| match impact(s, pause) {
            "" => String::new(),
            w => format!(". {w}"),
        };
        match self {
            Self::StartService { service } => format!("Start the controller's {service} service, now and at every boot"),
            Self::StopService { service } => format!("Stop the controller's {service} service until it's started again, after a controller restart too{}", warn(service, false)),
            Self::RestartService { service } => format!("Restart the controller's {service} service{}", warn(service, false)),
            Self::PauseService { service } => format!("Pause the controller's {service} service (it freezes until continued){}", warn(service, true)),
            Self::ContinueService { service } => format!("Continue the controller's paused {service} service"),
            Self::SyncTime => "Set the controller's clock from its time server".into(),
            Self::SetTimezone { timezone } => format!("Set the controller's time zone to {timezone}"),
            Self::Reboot => "Restart the controller (everything on it stops for a few minutes)".into(),
        }
    }

    /// Send it. A restart closes the connection before it answers, which counts as sent. A
    /// service start, stop or restart then waits for the process list to show it took.
    pub async fn run(&self, host: &Target, identity: &Identity, pin: Option<&str>) -> Result<Vec<String>> {
        self.validate().map_err(SysmanError::BadArgument)?;
        let pids = |p: ProcPoll, name: &str| p.processes.iter().filter(|x| service_process(&x.name, name)).map(|x| x.pid).collect::<Vec<_>>();
        let watch = match (self.service(), self.expect()) {
            (Some(s), Some(e)) => Some((s, e, pids(procpoll(host, identity, pin).await?, s))),
            _ => None,
        };
        let mut out = Vec::new();
        for line in self.lines() {
            match command(host, identity, pin, &line).await {
                Ok(l) => out.extend(l),
                Err(e) => return Err(e),
            }
        }
        let Some((service, expect, before)) = watch else { return Ok(out) };
        // A service whose process has another name can't be followed.
        if before.is_empty() && expect != Expect::Running {
            out.push(format!("No process is named {service}, so whether it took wasn't checked"));
            return Ok(out);
        }
        let start = tokio::time::Instant::now();
        let limit = if expect == Expect::Running { START_SETTLE } else { SETTLE };
        let mut now = before.clone();
        loop {
            tokio::time::sleep(Duration::from_secs(2)).await;
            // A missed read is retried until the limit, not taken as a failure.
            if let Ok(p) = procpoll(host, identity, pin).await {
                now = pids(p, service);
                if settled(expect, &before, &now) {
                    let list = now.iter().map(u32::to_string).collect::<Vec<_>>().join(", ");
                    out.push(match expect {
                        Expect::Restarted => format!("{service} is running again (pid {list})"),
                        Expect::Gone => format!("{service} has stopped"),
                        Expect::Running => format!("{service} is running (pid {list})"),
                    });
                    return Ok(out);
                }
            }
            if start.elapsed() < limit {
                continue;
            }
            let secs = limit.as_secs();
            return match expect {
                // Its process may run under another name.
                Expect::Running => {
                    out.push(format!("No process named {service} showed up within {secs} s; if it runs under another name that's expected, otherwise check System › Services"));
                    Ok(out)
                }
                Expect::Restarted if now.iter().any(|p| before.contains(p)) => Err(self.late(service, "was still running under its old pid", secs)),
                Expect::Restarted => Err(self.late(service, "wasn't running", secs)),
                Expect::Gone => Err(self.late(service, "was still running", secs)),
            };
        }
    }

    fn late(&self, service: &str, what: &str, secs: u64) -> SysmanError {
        SysmanError::Refused { command: self.lines().join("; "), reason: format!("it was accepted, but {service} {what} after {secs} s; check System › Services") }
    }
}

/// Lines up to the closing `OK` (`Ok`) or `ERROR` (`Err`), without it.
async fn read_answer<R: AsyncRead + Unpin>(r: R) -> std::io::Result<std::result::Result<Vec<String>, Vec<String>>> {
    let mut frames = FramedRead::new(r, LinesCodec::new_with_max_length(MAX_LINE));
    let mut lines = Vec::new();
    while let Some(line) = frames.next().await {
        match line.map_err(std::io::Error::other)? {
            l if l == "OK" => return Ok(Ok(lines)),
            l if l == "ERROR" => return Ok(Err(lines)),
            l => lines.push(l),
        }
    }
    Err(std::io::Error::new(std::io::ErrorKind::UnexpectedEof, "the connection closed before OK or ERROR"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn reboot_timeout_depends_on_completed_write() {
        let deadline = || tokio::time::Instant::now() + Duration::from_millis(25);
        let (client, _peer) = tokio::io::duplex(1);
        assert!(matches!(exchange(client, "reboot", deadline()).await, Err(SysmanError::Timeout { .. })));
        let (client, _peer) = tokio::io::duplex(64);
        assert!(exchange(client, "reboot", deadline()).await.unwrap()[0].contains("without acknowledgement"));
        let (client, _peer) = tokio::io::duplex(64);
        assert!(matches!(exchange(client, "status", deadline()).await, Err(SysmanError::Timeout { .. })));
    }

    #[tokio::test]
    async fn reboot_refusal_is_distinct_from_disconnect() {
        let deadline = || tokio::time::Instant::now() + Duration::from_secs(1);
        let (client, mut peer) = tokio::io::duplex(64);
        peer.write_all(b"ERROR: denied\nERROR\n").await.unwrap();
        assert!(matches!(exchange(client, "reboot", deadline()).await, Err(SysmanError::Refused { .. })));
        let (client, mut peer) = tokio::io::duplex(64);
        peer.shutdown().await.unwrap();
        assert!(exchange(client, "reboot", deadline()).await.unwrap()[0].contains("without acknowledgement"));
    }

    fn lines(s: &str) -> Vec<String> {
        s.lines().map(String::from).collect()
    }

    #[test]
    fn parses_rows_with_and_without_a_destination() {
        let rows = parse_loggers(&lines(
            "Logger                    Type     Level    Status    Appender        Destination\n\
             director                  syslog   debug    set       file            /var/log/debug/director.log\n\
             director                  program  trace    set       rootAppender    localhost,director,uucp\n\
             example_nl                named    error    defaulted\n",
        ));
        assert_eq!(rows.len(), 3);
        assert_eq!((rows[1].logger.as_str(), rows[1].kind.as_str(), rows[1].level.as_str()), ("director", "program", "trace"));
        assert_eq!(rows[1].destination, "localhost,director,uucp");
        assert_eq!((rows[2].status.as_str(), rows[2].appender.as_str(), rows[2].destination.as_str()), ("defaulted", "", ""));
    }

    #[test]
    fn a_set_took_when_any_of_the_names_rows_shows_it() {
        // `log director info` on OS 3.4: the program row moved, the syslog row stayed.
        let rows = parse_loggers(&lines(
            "director  syslog   debug  set  file          /var/log/debug/director.log\n\
             director  program  info   set  rootAppender  localhost,director,uucp\n",
        ));
        assert!(took(&rows, "info"));
        assert!(!took(&rows, "trace"));
        assert!(!took(&rows, "default"));
        assert!(!took(&[], "info"));
        let defaulted = parse_loggers(&lines("example_nl  named  error  defaulted\n"));
        assert!(took(&defaulted, "default"));
    }

    #[test]
    fn refuses_names_that_could_carry_more_than_a_name() {
        for bad in ["", "director debug", "director\nreboot", "help", "reload", "a;b"] {
            assert!(check_logger(bad).is_err(), "{bad:?}");
        }
        for good in ["director", "driver_debug_nl", "voice-x.y"] {
            assert!(check_logger(good).is_ok(), "{good:?}");
        }
    }

    #[test]
    fn levels_are_the_ones_log_help_lists() {
        assert!(check_level("debug").is_ok());
        assert!(check_level("default").is_ok());
        assert!(check_level("verbose").is_err());
        assert!(check_level("DEBUG").is_err());
    }

    #[test]
    fn service_actions_map_to_what_really_stops_and_restarts() {
        let svc = |f: fn(String) -> SysmanAction| f("crond".into()).lines();
        // `suspend`/`resume` only freeze and thaw (SIGSTOP/SIGCONT), so they're Pause/Continue.
        assert_eq!(svc(|service| SysmanAction::StartService { service }), vec!["enable crond"]);
        assert_eq!(svc(|service| SysmanAction::StopService { service }), vec!["disable crond"]);
        assert_eq!(svc(|service| SysmanAction::RestartService { service }), vec!["kill crond"]);
        assert_eq!(svc(|service| SysmanAction::PauseService { service }), vec!["suspend crond"]);
        assert_eq!(svc(|service| SysmanAction::ContinueService { service }), vec!["resume crond"]);
        for a in [SysmanAction::StartService { service: "x".into() }, SysmanAction::StopService { service: "x".into() }, SysmanAction::RestartService { service: "x".into() }] {
            assert!(!a.lines().iter().any(|l| l.starts_with("suspend") || l.starts_with("resume")), "{a:?}");
            assert!(a.expect().is_some(), "{a:?}");
        }
        assert_eq!(SysmanAction::PauseService { service: "x".into() }.expect(), None);
        assert_eq!(SysmanAction::Reboot.service(), None);
    }

    #[test]
    fn old_enable_and_disable_names_still_read() {
        let a: SysmanAction = serde_json::from_value(serde_json::json!({ "action": "enable_service", "service": "ntpd" })).unwrap();
        assert_eq!(a, SysmanAction::StartService { service: "ntpd".into() });
        let a: SysmanAction = serde_json::from_value(serde_json::json!({ "action": "disable_service", "service": "ntpd" })).unwrap();
        assert_eq!(a, SysmanAction::StopService { service: "ntpd".into() });
        let json = serde_json::to_value(SysmanAction::PauseService { service: "ntpd".into() }).unwrap();
        assert_eq!(json, serde_json::json!({ "action": "pause_service", "service": "ntpd" }));
    }

    #[test]
    fn a_service_settles_by_its_pids() {
        assert!(settled(Expect::Restarted, &[2692], &[16871]));
        assert!(!settled(Expect::Restarted, &[2692], &[2692]));
        assert!(!settled(Expect::Restarted, &[2692], &[]));
        assert!(!settled(Expect::Restarted, &[10, 11], &[11, 12]));
        assert!(settled(Expect::Gone, &[2692], &[]));
        assert!(!settled(Expect::Gone, &[2692], &[2692]));
        assert!(settled(Expect::Running, &[], &[17518]));
        assert!(!settled(Expect::Running, &[], &[]));
    }

    #[test]
    fn cards_say_what_a_restart_or_pause_interrupts() {
        let d = SysmanAction::RestartService { service: "mosquitto".into() }.describe();
        assert!(d.contains("Zigbee") && d.contains("until the controller restarts"), "{d}");
        let d = SysmanAction::RestartService { service: "director".into() }.describe();
        assert!(d.contains("project stops"), "{d}");
        let d = SysmanAction::PauseService { service: "director".into() }.describe();
        assert!(d.contains("freezes") && d.contains("hangs"), "{d}");
        let d = SysmanAction::StopService { service: "crond".into() }.describe();
        assert!(d.contains("after a controller restart too"), "{d}");
        assert_eq!(SysmanAction::RestartService { service: "crond".into() }.describe(), "Restart the controller's crond service");
    }

    #[test]
    fn actions_refuse_extra_words() {
        assert_eq!(SysmanAction::SetTimezone { timezone: "America/New_York".into() }.lines(), vec!["timezone America/New_York"]);
        assert!(SysmanAction::SetTimezone { timezone: "Etc/GMT+5".into() }.validate().is_ok());
        for bad in ["", "a b", "a\nreboot", "x;y"] {
            assert!(SysmanAction::StopService { service: bad.into() }.validate().is_err(), "{bad:?}");
            assert!(SysmanAction::RestartService { service: bad.into() }.validate().is_err(), "{bad:?}");
            assert!(SysmanAction::SetTimezone { timezone: bad.into() }.validate().is_err(), "{bad:?}");
        }
        assert!(SysmanAction::StopService { service: "sysmand".into() }.validate().is_err());
        assert!(SysmanAction::RestartService { service: "sysmand".into() }.validate().is_err());
        assert!(SysmanAction::PauseService { service: "sysmand".into() }.validate().is_err());
        assert!(SysmanAction::Reboot.validate().is_ok());
        let json = serde_json::to_value(SysmanAction::StartService { service: "ntpd".into() }).unwrap();
        assert_eq!(json, serde_json::json!({ "action": "start_service", "service": "ntpd" }));
    }

    #[test]
    fn log_files_and_hosts_are_plain() {
        assert!(check_file("/var/log/debug/director.log").is_ok());
        for bad in ["var/log/x", "/var/../etc/shadow", "/var/log/a b", "/x\nreboot"] {
            assert!(check_file(bad).is_err(), "{bad:?}");
        }
        assert!(check_host("192.168.1.1").is_ok());
        assert!(check_host("example.com").is_ok());
        assert!(check_host("a b").is_err());
    }

    #[tokio::test]
    async fn an_answer_ends_at_ok_or_error() {
        let ok: &[u8] = b"Logging for director set to debug\r\nOK\n\nleft over";
        assert_eq!(read_answer(ok).await.unwrap(), Ok(lines("Logging for director set to debug")));
        let err: &[u8] = b"ERROR: Cannot find logger nosuch\nERROR\n";
        assert_eq!(read_answer(err).await.unwrap(), Err(lines("ERROR: Cannot find logger nosuch")));
        let cut: &[u8] = b"partial\n";
        assert!(read_answer(cut).await.is_err());
    }
}
