//! The controller's system manager (sysmand): a line-at-a-time text service on TCP 5810, over
//! the same mutual TLS as Director's port 5021 and with the same certificate, so Director's pin
//! applies. Composer's controller Logging tab uses it to show and set log levels, and that is
//! all openComposer uses it for: it also starts, stops and reboots things, which nothing here
//! sends.
//!
//! A command is one line. The answer is lines ending in `OK`, or an `ERROR: <why>` line and
//! then `ERROR` (`OK` seen on OS 3.4 and 4.3, `ERROR` on 3.4). `log` answers with a table: a
//! header, then one row per logger (name, type, level, status, appender, destination; a named
//! logger with no destination of its own leaves the last two empty). One name can have more
//! than one row: `director` is both a syslog and a program logger, and setting it changes only
//! the program row (seen on OS 3.4).

use std::sync::Arc;
use std::time::Duration;

use rustls::pki_types::ServerName;
use serde::Serialize;
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;

use crate::soap::{Identity, SoapError, tls_config};

pub const PORT: u16 = 5810;

/// The levels `log help` lists, most to least severe. `default` hands the logger back to the
/// global default.
pub const LEVELS: &[&str] = &["fatal", "emerg", "alert", "crit", "error", "warning", "notice", "info", "debug", "trace", "default"];

/// Connecting, plus the whole answer (`log` is about 9 KB).
const TIMEOUT: Duration = Duration::from_secs(15);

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

/// Send one command on a connection of its own and return the answer's lines before `OK`.
pub async fn command(host: &str, identity: &Identity, pin: Option<&str>, line: &str) -> Result<Vec<String>> {
    let (config, _) = tls_config(identity, pin)?;
    let run = async {
        let tcp = connect_any(host).await.map_err(|source| SysmanError::Connect { host: host.into(), source })?;
        let name = ServerName::try_from(host.to_string())
            .map_err(|e| SysmanError::Connect { host: host.into(), source: std::io::Error::other(e) })?;
        let mut tls = TlsConnector::from(Arc::new(config))
            .connect(name, tcp)
            .await
            .map_err(|source| SysmanError::Connect { host: host.into(), source })?;
        let read_err = |source| SysmanError::Read { command: line.into(), source };
        tls.write_all(format!("{line}\n").as_bytes()).await.map_err(read_err)?;
        read_answer(&mut BufReader::new(tls)).await.map_err(read_err)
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
async fn read_answer<R: AsyncBufRead + Unpin>(r: &mut R) -> std::io::Result<std::result::Result<Vec<String>, Vec<String>>> {
    let mut lines = Vec::new();
    let mut buf = String::new();
    loop {
        buf.clear();
        if r.read_line(&mut buf).await? == 0 {
            return Err(std::io::Error::new(std::io::ErrorKind::UnexpectedEof, "the connection closed before OK or ERROR"));
        }
        match buf.trim_end_matches(['\r', '\n']) {
            "OK" => return Ok(Ok(lines)),
            "ERROR" => return Ok(Err(lines)),
            l => lines.push(l.to_string()),
        }
    }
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

    #[tokio::test]
    async fn an_answer_ends_at_ok_or_error() {
        let mut ok: &[u8] = b"Logging for director set to debug\r\nOK\n\nleft over";
        assert_eq!(read_answer(&mut ok).await.unwrap(), Ok(lines("Logging for director set to debug")));
        let mut err: &[u8] = b"ERROR: Cannot find logger nosuch\nERROR\n";
        assert_eq!(read_answer(&mut err).await.unwrap(), Err(lines("ERROR: Cannot find logger nosuch")));
        let mut cut: &[u8] = b"partial\n";
        assert!(read_answer(&mut cut).await.is_err());
    }
}
