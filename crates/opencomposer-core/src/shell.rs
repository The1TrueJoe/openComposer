//! `controller_shell`: run a command on the controller as root over the takeover's SSH login,
//! for assistants (the window has its own terminal, [`crate::terminal`]).
//!
//! Each command is approved like Lua in `send_command`: on an Approve Director a card shows the
//! whole command, whoever sends it; Auto and Bypass run it at once. Plainly read-only commands
//! ([`c4_files::command::read_only`]: `ls`, `cat`, `ps`, `df`…) skip the card, and run on a
//! Read-only Director too. Commands that name the flash, eMMC or bootloader devices are refused
//! ([`c4_files::command::refusal`]). The activity log records every command and how it ended.
//!
//! A session (`controller_shell_session`) keeps one `sh` running between commands, so `cd` and
//! variables carry over. It has no terminal: full-screen programs don't work, and each command's
//! stdin is empty.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use c4_files::command;
use c4_ops::Op;
use c4_takeover::ssh::{self, ShellEvent, ShellReader, ShellWriter};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use c4_director::Applied;

use crate::approvals;
use crate::config::AccessMode;
use crate::state::{App, AppError, AppResult};

const TIMEOUT_DEFAULT: u64 = 30;
const TIMEOUT_MAX: u64 = 600;
const OUTPUT_DEFAULT: usize = 64 << 10;
const OUTPUT_MAX: usize = 1 << 20;

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ShellArgs {
    /// Director id, name or host. Omit for the active Director.
    #[serde(default)]
    pub director: Option<String>,
    /// The command line, run by the controller's `sh` as root.
    pub command: String,
    /// Folder to run it in (a full path). In a session, the session's own folder is used instead.
    #[serde(default)]
    pub cwd: Option<String>,
    /// Seconds before it's cut off (default 30, at most 600).
    #[serde(default)]
    pub timeout_seconds: Option<u64>,
    /// Bytes of stdout and of stderr kept (default 64 KB, at most 1 MB); the rest is dropped.
    #[serde(default)]
    pub max_bytes: Option<usize>,
    /// A session from controller_shell_session to run it in, keeping its folder and variables.
    #[serde(default)]
    pub session: Option<String>,
    /// Why, shown on the approval card.
    #[serde(default)]
    pub reason: Option<String>,
}

/// What a command printed and how it ended.
#[derive(Debug, Default, Clone, serde::Serialize)]
struct Ran {
    stdout: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    stderr: String,
    exit_code: Option<u32>,
    truncated: bool,
    timed_out: bool,
}

fn summary(cmd: &str) -> String {
    let one: String = cmd.split_whitespace().collect::<Vec<_>>().join(" ");
    if one.chars().count() > 200 {
        format!("{}…", one.chars().take(200).collect::<String>())
    } else {
        one
    }
}

/// Run one command on the controller; see the module docs for when it asks first.
pub async fn controller_shell(app: &Arc<App>, a: ShellArgs, source: &str) -> AppResult<Value> {
    let t = Instant::now();
    let cmd = a.command.trim().to_string();
    if cmd.is_empty() {
        return Err(AppError::Other("no command was given".into()));
    }
    if let Some(why) = command::refusal(&cmd) {
        app.log(source, "controller_shell", format!("{} (refused)", summary(&cmd)), false, 0);
        return Err(AppError::Other(why));
    }
    let cwd = match a.cwd.as_deref().filter(|d| !d.trim().is_empty()) {
        Some(d) => Some(c4_files::normalize(d).map_err(AppError::Other)?),
        None => None,
    };
    let saved = app.resolve_director(a.director.as_deref())?;
    let read_only = command::read_only(&cmd);
    if !read_only && saved.mode == AccessMode::ReadOnly {
        return Err(AppError::ReadOnly(saved.name.clone()));
    }
    let timeout = Duration::from_secs(a.timeout_seconds.unwrap_or(TIMEOUT_DEFAULT).clamp(1, TIMEOUT_MAX));
    let max = a.max_bytes.unwrap_or(OUTPUT_DEFAULT).clamp(1024, OUTPUT_MAX);
    let host = crate::files::ssh_host(&saved);

    let run = {
        let (app, host, cmd, cwd, session) = (app.clone(), host.clone(), cmd.clone(), cwd.clone(), a.session.clone());
        move || async move {
            match session {
                Some(id) => in_session(&id, &host, &cmd, timeout, max).await,
                None => one_shot(&app, &host, &cmd, cwd.as_deref(), timeout, max).await,
            }
        }
    };
    let (ran, approval) = if read_only {
        (run().await, None)
    } else {
        let out: Arc<Mutex<Option<Result<Ran, String>>>> = Arc::default();
        let keep = out.clone();
        let op = Op::ControllerShell {
            command: cmd.clone(),
            cwd: cwd.clone(),
        };
        let r = approvals::propose_run(app, Some(&saved.id), op, a.reason, source, move || async move {
            let r = run().await;
            let applied = match &r {
                Ok(ran) => Ok(Applied {
                    created: vec![],
                    notes: vec![ended(ran)],
                }),
                Err(e) => Err(e.clone()),
            };
            *keep.lock().unwrap() = Some(r);
            applied
        })
        .await?;
        let got = out.lock().unwrap().take();
        match got {
            Some(ran) => (ran, Some(r.id)),
            // Declined or expired: nothing ran.
            None => return Ok(crate::actions::outcome(&r)),
        }
    };
    let ms = t.elapsed().as_millis() as u64;
    match ran {
        Ok(ran) => {
            app.log(
                source,
                "controller_shell",
                format!("{} → {}", summary(&cmd), ended(&ran)),
                ran.exit_code == Some(0),
                ms,
            );
            let mut v = json!(ran);
            if let Some(id) = approval {
                v["approval_id"] = json!(id);
            }
            Ok(v)
        }
        Err(e) => {
            app.log(source, "controller_shell", format!("{} → {e}", summary(&cmd)), false, ms);
            Err(AppError::Other(e))
        }
    }
}

fn ended(r: &Ran) -> String {
    match (r.timed_out, r.exit_code) {
        (true, _) => "timed out".into(),
        (_, Some(c)) => format!("exit {c}"),
        _ => "ended".into(),
    }
}

async fn one_shot(app: &Arc<App>, host: &str, cmd: &str, cwd: Option<&str>, timeout: Duration, max: usize) -> Result<Ran, String> {
    let ssh = crate::takeover::key_login_recent(app, host).await.map_err(|e| e.to_string())?;
    let line = command::in_folder(cmd, cwd);
    let c = tokio::task::spawn_blocking(move || ssh.run_captured(&line, timeout, max))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| {
            crate::takeover::key_login_failed(&ssh_err_host(&e));
            e.to_string()
        })?;
    Ok(Ran {
        stdout: String::from_utf8_lossy(&c.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&c.stderr).into_owned(),
        exit_code: c.exit,
        truncated: c.truncated,
        timed_out: c.timed_out,
    })
}

fn ssh_err_host(e: &ssh::SshError) -> String {
    match e {
        ssh::SshError::Connect { host, .. } | ssh::SshError::Auth { host } | ssh::SshError::Transport { host, .. } => host.clone(),
        _ => String::new(),
    }
}

// ---- sessions -------------------------------------------------------------------------------

struct Session {
    director: String,
    host: String,
    io: tokio::sync::Mutex<(ShellReader, ShellWriter)>,
    used: Mutex<Instant>,
}

fn sessions() -> &'static Mutex<HashMap<String, Arc<Session>>> {
    static S: OnceLock<Mutex<HashMap<String, Arc<Session>>>> = OnceLock::new();
    S.get_or_init(Default::default)
}

/// Sessions open at once, and how long one may sit unused before it's closed.
const MAX_SESSIONS: usize = 4;
const IDLE: Duration = Duration::from_secs(15 * 60);

/// Close sessions nobody used lately.
fn sweep() {
    let stale: Vec<Arc<Session>> = {
        let mut m = sessions().lock().unwrap();
        let ids: Vec<String> = m
            .iter()
            .filter(|(_, s)| s.used.lock().unwrap().elapsed() > IDLE)
            .map(|(k, _)| k.clone())
            .collect();
        ids.iter().filter_map(|k| m.remove(k)).collect()
    };
    for s in stale {
        tokio::spawn(async move {
            if let Ok(s) = Arc::try_unwrap(s) {
                let (_, w) = s.io.into_inner();
                w.close().await;
            }
        });
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SessionArgs {
    #[serde(default)]
    pub director: Option<String>,
    /// `open` (returns a session id), `close`, or `list`.
    pub action: String,
    /// The session to close.
    #[serde(default)]
    pub session: Option<String>,
}

/// Open, close or list persistent shell sessions for controller_shell.
pub async fn controller_shell_session(app: &Arc<App>, a: SessionArgs, source: &str) -> AppResult<Value> {
    sweep();
    match a.action.as_str() {
        "open" => {
            let saved = app.resolve_director(a.director.as_deref())?;
            let host = crate::files::ssh_host(&saved);
            if sessions().lock().unwrap().len() >= MAX_SESSIONS {
                return Err(AppError::Other(format!(
                    "{MAX_SESSIONS} sessions are open; close one first (controller_shell_session close)"
                )));
            }
            let ssh = crate::takeover::key_login(app, &host).await?;
            let io = ssh
                .open_stream("sh")
                .await
                .map_err(|e| AppError::Other(format!("the session didn't start: {e}")))?;
            let id = uuid::Uuid::new_v4().simple().to_string()[..12].to_string();
            sessions().lock().unwrap().insert(
                id.clone(),
                Arc::new(Session {
                    director: saved.name.clone(),
                    host: host.clone(),
                    io: tokio::sync::Mutex::new(io),
                    used: Mutex::new(Instant::now()),
                }),
            );
            app.log(source, "controller_shell_session", format!("opened session {id} on {}", saved.name), true, 0);
            Ok(
                json!({ "session": id, "director": saved.name, "host": host, "note": "Pass this id as controller_shell's session. It starts in /; closed after 15 minutes unused." }),
            )
        }
        "close" => {
            let id = a.session.ok_or_else(|| AppError::Other("give the session to close".into()))?;
            let s = sessions()
                .lock()
                .unwrap()
                .remove(&id)
                .ok_or_else(|| AppError::Other(format!("no session {id} (it may have closed)")))?;
            let mut io = s.io.lock().await;
            let _ = io.1.send(b"exit\n").await;
            drop(io);
            app.log(source, "controller_shell_session", format!("closed session {id} on {}", s.director), true, 0);
            Ok(json!({ "closed": id }))
        }
        "list" => {
            let m = sessions().lock().unwrap();
            Ok(
                json!({ "sessions": m.iter().map(|(k, s)| json!({ "session": k, "director": s.director, "host": s.host, "idle_seconds": s.used.lock().unwrap().elapsed().as_secs() })).collect::<Vec<_>>() }),
            )
        }
        other => Err(AppError::Other(format!("“{other}” isn't an action; use open, close or list"))),
    }
}

/// Run `cmd` in a session: its output (stdout and stderr together) up to the line that marks
/// its end with the exit status. A command still running at the timeout leaves the session out
/// of step, so the session is closed.
async fn in_session(id: &str, host: &str, cmd: &str, timeout: Duration, max: usize) -> Result<Ran, String> {
    let s = sessions()
        .lock()
        .unwrap()
        .get(id)
        .cloned()
        .ok_or_else(|| format!("no session {id} (it may have closed); open another with controller_shell_session"))?;
    if s.host != host {
        return Err(format!("session {id} is on {}, not this controller", s.director));
    }
    *s.used.lock().unwrap() = Instant::now();
    let mut io = s.io.lock().await;
    let token = format!("__oc_end_{}", uuid::Uuid::new_v4().simple());
    let line = format!("{{\n{cmd}\n}} </dev/null 2>&1; printf '\\n{token} %s\\n' \"$?\"\n");
    io.1.send(line.as_bytes()).await.map_err(|e| e.to_string())?;
    let mut buf: Vec<u8> = Vec::new();
    let mut ran = Ran::default();
    let read = async {
        loop {
            match io.0.next().await {
                Some(ShellEvent::Output(b)) => {
                    buf.extend_from_slice(&b);
                    if let Some(code) = end_marker(&buf, &token) {
                        return Some(code);
                    }
                }
                Some(ShellEvent::Exit(_)) | None => return None,
            }
        }
    };
    let code = tokio::time::timeout(timeout, read).await;
    drop(io);
    let text = String::from_utf8_lossy(&buf).into_owned();
    let body = text.split(&format!("\n{token} ")).next().unwrap_or("").to_string();
    ran.truncated = body.len() > max;
    ran.stdout = if ran.truncated { body.chars().take(max).collect() } else { body };
    match code {
        Ok(Some(c)) => ran.exit_code = Some(c),
        Ok(None) => {
            sessions().lock().unwrap().remove(id);
            return Err(format!("session {id} ended (the shell exited); open another"));
        }
        Err(_) => {
            ran.timed_out = true;
            if let Some(s) = sessions().lock().unwrap().remove(id) {
                tokio::spawn(async move {
                    if let Ok(s) = Arc::try_unwrap(s) {
                        let (_, w) = s.io.into_inner();
                        w.close().await;
                    }
                });
            }
            ran.stderr = format!("still running after {}s: the session was closed; open another", timeout.as_secs());
        }
    }
    Ok(ran)
}

/// The exit status after `token`, once its whole line has arrived.
fn end_marker(buf: &[u8], token: &str) -> Option<u32> {
    let text = String::from_utf8_lossy(buf);
    let at = text.rfind(&format!("{token} "))?;
    let rest = &text[at + token.len() + 1..];
    let line = rest.split_once('\n')?.0;
    line.trim().parse().ok()
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_end_marker_needs_its_whole_line() {
        let t = "__oc_end_abc";
        assert_eq!(super::end_marker(b"hi\n__oc_end_abc 0\n", t), Some(0));
        assert_eq!(super::end_marker(b"hi\n__oc_end_abc 12", t), None);
        assert_eq!(super::end_marker(b"__oc_end_abc 127\n", t), Some(127));
        assert_eq!(super::end_marker(b"no marker\n", t), None);
    }
}
