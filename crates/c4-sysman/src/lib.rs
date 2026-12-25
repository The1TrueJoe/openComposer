//! The controller's system manager (sysmand): a line-at-a-time text service on TCP 5810, over
//! the same mutual TLS as Director's port 5021 and with the same certificate, so Director's pin
//! applies. Composer's controller Logging tab uses it to show and set log levels; openComposer's
//! System page also reads the machine's health from it ([`sysinfo`](mod@crate::sysinfo)), follows log files
//! live, and runs the few actions in [`SysmanAction`]. Its `help` lists more (network setup,
//! backups, killing every daemon); nothing here sends those.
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
//! machine reports. Authentication is the caller's Director identity and certificate pin
//! ([`control4_soap::soap::Identity`]); nothing here stores either.

use std::sync::Arc;
use std::time::Duration;

use rustls::pki_types::ServerName;
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncRead, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio_rustls::{TlsConnector, client::TlsStream};
use tokio_stream::StreamExt;
use tokio_util::codec::{AnyDelimiterCodec, FramedRead, LinesCodec};

use control4_soap::soap::{Identity, SoapError, tls_config};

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
pub async fn loggers(host: &str, identity: &Identity, pin: Option<&str>, name: Option<&str>) -> Result<Vec<Logger>> {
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
pub async fn set_level(host: &str, identity: &Identity, pin: Option<&str>, name: &str, level: &str) -> Result<Vec<Logger>> {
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
async fn open(host: &str, identity: &Identity, pin: Option<&str>) -> Result<TlsStream<TcpStream>> {
    let (config, _) = tls_config(identity, pin)?;
    let tcp = connect_any(host).await.map_err(|source| SysmanError::Connect { host: host.into(), source })?;
    let name = ServerName::try_from(host.to_string()).map_err(|e| SysmanError::Connect { host: host.into(), source: std::io::Error::other(e) })?;
    TlsConnector::from(Arc::new(config)).connect(name, tcp).await.map_err(|source| SysmanError::Connect { host: host.into(), source })
}

/// Send one command on a connection of its own and return the answer's lines before `OK`.
pub async fn command(host: &str, identity: &Identity, pin: Option<&str>, line: &str) -> Result<Vec<String>> {
    let run = async {
        let mut tls = open(host, identity, pin).await?;
        let read_err = |source| SysmanError::Read { command: line.into(), source };
        tls.write_all(format!("{line}\n").as_bytes()).await.map_err(read_err)?;
        read_answer(tls).await.map_err(read_err)
    };
    match tokio::time::timeout(TIMEOUT, run).await {
        Err(_) => Err(SysmanError::Timeout { command: line.into() }),
        Ok(Err(e)) => Err(e),
        Ok(Ok(Ok(lines))) => Ok(lines),
        Ok(Ok(Err(lines))) => {
            let reason: Vec<&str> = lines.iter().map(|l| l.strip_prefix("ERROR:").unwrap_or(l).trim()).filter(|l| !l.is_empty()).collect();
            Err(SysmanError::Refused { command: line.into(), reason: reason.join("; ") })
        }
    }
}

// ---- the machine --------------------------------------------------------------------------------

/// Every service the system manager runs and whether it starts at boot.
pub async fn services(host: &str, identity: &Identity, pin: Option<&str>) -> Result<Vec<Service>> {
    Ok(sysinfo::parse_services(&command(host, identity, pin, "status").await?))
}

/// Load, memory and processes: cheap enough to ask every few seconds.
pub async fn procpoll(host: &str, identity: &Identity, pin: Option<&str>) -> Result<ProcPoll> {
    Ok(sysinfo::parse_procpoll(&command(host, identity, pin, "procpoll").await?.join("\n")))
}

/// Disks, interfaces, sockets, processes, packages and the kernel log (about 60 KB; the
/// controller runs `dpkg -l` and `netstat` for it, so ask on demand, not on a timer).
pub async fn sysinfo(host: &str, identity: &Identity, pin: Option<&str>) -> Result<SysInfo> {
    Ok(sysinfo::parse_sysinfo(&command(host, identity, pin, "sysinfo").await?.join("\n")))
}

/// Who the controller is and what its clock says. Each part is its own command, asked
/// together; a part the controller refuses is left empty rather than failing the rest.
pub async fn about(host: &str, identity: &Identity, pin: Option<&str>) -> Result<About> {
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
pub async fn timezones(host: &str, identity: &Identity, pin: Option<&str>) -> Result<Vec<String>> {
    Ok(command(host, identity, pin, "timezones").await?.into_iter().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect())
}

/// Whether the controller can reach `host` (and `port`), in its own words. With no host it
/// checks its own default targets.
pub async fn net_test(host: &str, identity: &Identity, pin: Option<&str>, target: Option<&str>, port: Option<u16>) -> Result<Vec<String>> {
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
pub async fn tail(host: &str, identity: &Identity, pin: Option<&str>, file: &str, mut lines: impl FnMut(Vec<String>) -> bool + Send) -> Result<()> {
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
/// says exactly what will happen. Network setup, backups, `kill`, `shutdown` and the rest of
/// `help` are left out on purpose: they can take a controller off the network or stop it for
/// good, and nothing here could put it back.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, schemars::JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum SysmanAction {
    /// Start a stopped service (`resume`).
    StartService { service: String },
    /// Stop a service until it is started again or the controller restarts (`suspend`).
    StopService { service: String },
    /// Stop a service and start it again.
    RestartService { service: String },
    /// Start a service at boot (`enable`).
    EnableService { service: String },
    /// Don't start a service at boot (`disable`).
    DisableService { service: String },
    /// Set the clock from its time server now (`ntpsync`).
    SyncTime,
    /// Change the controller's time zone (`timezone <zone>`), a name from `timezones`.
    SetTimezone { timezone: String },
    /// Restart the controller. Everything on it stops for a few minutes.
    Reboot,
}

impl SysmanAction {
    /// The command lines, sent in order on their own connections.
    pub fn lines(&self) -> Vec<String> {
        match self {
            Self::StartService { service } => vec![format!("resume {service}")],
            Self::StopService { service } => vec![format!("suspend {service}")],
            Self::RestartService { service } => vec![format!("suspend {service}"), format!("resume {service}")],
            Self::EnableService { service } => vec![format!("enable {service}")],
            Self::DisableService { service } => vec![format!("disable {service}")],
            Self::SyncTime => vec!["ntpsync".into()],
            Self::SetTimezone { timezone } => vec![format!("timezone {timezone}")],
            Self::Reboot => vec!["reboot".into()],
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        let service = match self {
            Self::StartService { service } | Self::StopService { service } | Self::RestartService { service } | Self::EnableService { service } | Self::DisableService { service } => service,
            Self::SetTimezone { timezone } => {
                let ok = !timezone.is_empty() && timezone.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '_' | '-' | '+'));
                return if ok { Ok(()) } else { Err(format!("“{timezone}” isn't a time zone name")) };
            }
            Self::SyncTime | Self::Reboot => return Ok(()),
        };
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
        let warn = |s: &str| match s {
            "director" => " (the project stops running until it's back)",
            "dropbear" | "sshd" => " (SSH logins)",
            "nginx" | "broker" => " (the controller's web API)",
            "mosquitto" => " (the controller's MQTT broker)",
            _ => "",
        };
        match self {
            Self::StartService { service } => format!("Start the controller's {service} service"),
            Self::StopService { service } => format!("Stop the controller's {service} service{}", warn(service)),
            Self::RestartService { service } => format!("Restart the controller's {service} service{}", warn(service)),
            Self::EnableService { service } => format!("Start the controller's {service} service at boot"),
            Self::DisableService { service } => format!("Don't start the controller's {service} service at boot{}", warn(service)),
            Self::SyncTime => "Set the controller's clock from its time server".into(),
            Self::SetTimezone { timezone } => format!("Set the controller's time zone to {timezone}"),
            Self::Reboot => "Restart the controller (everything on it stops for a few minutes)".into(),
        }
    }

    /// Send it. A restart closes the connection before it answers, which counts as sent.
    pub async fn run(&self, host: &str, identity: &Identity, pin: Option<&str>) -> Result<Vec<String>> {
        self.validate().map_err(SysmanError::BadArgument)?;
        let mut out = Vec::new();
        for line in self.lines() {
            match command(host, identity, pin, &line).await {
                Ok(l) => out.extend(l),
                Err(SysmanError::Read { .. } | SysmanError::Timeout { .. }) if matches!(self, Self::Reboot) => out.push("the controller closed the connection to restart".into()),
                Err(e) => return Err(e),
            }
        }
        Ok(out)
    }
}

/// Try every address `host` resolves to at once and keep the first that answers, as Director's
/// connect does: a `.local` name often resolves first to an IPv6 link-local address that never
/// connects.
async fn connect_any(host: &str) -> std::io::Result<TcpStream> {
    let addrs: Vec<_> = tokio::net::lookup_host((host, PORT)).await?.collect();
    let mut set = tokio::task::JoinSet::new();
    for addr in addrs {
        set.spawn(TcpStream::connect(addr));
    }
    let mut last = std::io::Error::new(std::io::ErrorKind::NotFound, "the name didn't resolve");
    while let Some(res) = set.join_next().await {
        match res {
            Ok(Ok(s)) => return Ok(s),
            Ok(Err(e)) => last = e,
            Err(e) => last = std::io::Error::other(e),
        }
    }
    Err(last)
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
    fn actions_are_one_command_each_and_refuse_extra_words() {
        assert_eq!(SysmanAction::RestartService { service: "director".into() }.lines(), vec!["suspend director", "resume director"]);
        assert_eq!(SysmanAction::SetTimezone { timezone: "America/New_York".into() }.lines(), vec!["timezone America/New_York"]);
        assert!(SysmanAction::SetTimezone { timezone: "Etc/GMT+5".into() }.validate().is_ok());
        for bad in ["", "a b", "a\nreboot", "x;y"] {
            assert!(SysmanAction::StopService { service: bad.into() }.validate().is_err(), "{bad:?}");
            assert!(SysmanAction::SetTimezone { timezone: bad.into() }.validate().is_err(), "{bad:?}");
        }
        assert!(SysmanAction::StopService { service: "sysmand".into() }.validate().is_err());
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
