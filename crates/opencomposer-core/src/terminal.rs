//! The window's terminal (System › Terminal): an interactive root shell on the controller over
//! the takeover's SSH login, with openComposer's own key, on a pseudo-terminal the window draws.
//!
//! Output goes to the window as `terminal-output` events `{id, data}` (base64, so a character
//! split across two reads stays whole); `terminal-exit` `{id, code, error}` says it ended. The
//! activity log records each shell opening and closing, never what was typed.
//!
//! What it is not: an assistant tool. Only the window opens it. A Read-only Director has no
//! terminal; on an Approve Director the window confirms once per run of the app, since what's
//! typed here skips approvals and undo.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

use base64::Engine;
use c4_takeover::ssh::ShellEvent;
use serde_json::{Value, json};
use tokio::sync::mpsc;

use crate::approvals::UI_SOURCE;
use c4_site::AccessMode;
use crate::state::{App, AppError, AppResult};

/// What the window sends to a shell.
enum Input {
    Data(Vec<u8>),
    Resize(u32, u32),
    Close,
}

fn shells() -> &'static Mutex<HashMap<u64, mpsc::UnboundedSender<Input>>> {
    static S: OnceLock<Mutex<HashMap<u64, mpsc::UnboundedSender<Input>>>> = OnceLock::new();
    S.get_or_init(Default::default)
}

/// Directors whose root-shell warning was confirmed in this run of the app.
fn confirmed() -> &'static Mutex<HashSet<String>> {
    static C: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    C.get_or_init(Default::default)
}

/// Shells open at once; past this the window is asked to close one.
const MAX_SHELLS: usize = 8;

/// The prefix of the error that asks the window to confirm first.
pub const CONFIRM: &str = "CONFIRM_ROOT_SHELL:";

/// Open a root shell on the Director's controller, `cols` x `rows`. Returns its id and who it's
/// on, for the banner. On an Approve Director the first one in a run fails with [`CONFIRM`]
/// until the window asks again with `confirmed`.
pub async fn open(app: &Arc<App>, director: Option<String>, cols: u32, rows: u32, confirm: bool) -> AppResult<Value> {
    let saved = app.resolve_director(director.as_deref())?;
    root_shell_gate(&saved, confirm)?;
    if shells().lock().unwrap().len() >= MAX_SHELLS {
        return Err(AppError::Other(format!("{MAX_SHELLS} terminals are open; close one first")));
    }
    let host = crate::files::ssh_host(&saved);
    let ssh = crate::takeover::key_login(app, &host).await?;
    let (mut reader, writer) = ssh
        .open_shell("xterm-256color", cols.clamp(10, 1000), rows.clamp(2, 500))
        .await
        .map_err(|e| AppError::Other(format!("the shell didn't start: {e}")))?;

    static NEXT: AtomicU64 = AtomicU64::new(1);
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let (tx, mut rx) = mpsc::unbounded_channel::<Input>();
    shells().lock().unwrap().insert(id, tx);
    app.log(UI_SOURCE, "terminal", format!("opened a root shell on {} ({host})", saved.name), true, 0);

    let (app2, name) = (app.clone(), saved.name.clone());
    tokio::spawn(async move {
        let started = Instant::now();
        let b64 = base64::engine::general_purpose::STANDARD;
        let mut code: Option<u32> = None;
        let mut error: Option<String> = None;
        loop {
            tokio::select! {
                ev = reader.next() => match ev {
                    Some(ShellEvent::Output(bytes)) => app2.emit("terminal-output", json!({ "id": id, "data": b64.encode(&bytes) })),
                    Some(ShellEvent::Exit(c)) => code = c,
                    None => break,
                },
                input = rx.recv() => match input {
                    Some(Input::Data(bytes)) => {
                        if let Err(e) = writer.send(&bytes).await {
                            error = Some(e.to_string());
                            break;
                        }
                    }
                    Some(Input::Resize(c, r)) => { let _ = writer.resize(c, r).await; }
                    Some(Input::Close) | None => break,
                },
            }
        }
        writer.close().await;
        shells().lock().unwrap().remove(&id);
        let mins = started.elapsed().as_secs() / 60;
        let secs = started.elapsed().as_secs() % 60;
        app2.log(
            UI_SOURCE,
            "terminal",
            format!("closed the root shell on {name} after {mins}m {secs}s"),
            error.is_none(),
            started.elapsed().as_millis() as u64,
        );
        app2.emit("terminal-exit", json!({ "id": id, "code": code, "error": error }));
    });
    Ok(json!({ "id": id, "director": saved.name, "host": host }))
}

/// The rules for a root shell on a controller, wherever it is opened from: none on a Read-only
/// Director, and on an Approve one a [`CONFIRM`] once per run of the app.
pub(crate) fn root_shell_gate(saved: &c4_site::Site, confirm: bool) -> AppResult<()> {
    match saved.mode {
        AccessMode::ReadOnly => Err(AppError::Other(format!(
            "{} is read-only in openComposer, and a root shell can change anything, so there's no terminal for it. Set it to Approve or Auto in Settings to use one.",
            saved.name
        ))),
        AccessMode::Approve if !confirmed().lock().unwrap().contains(&saved.id) => {
            if !confirm {
                return Err(AppError::Other(format!(
                    "{CONFIRM} You're opening a root shell on {}. What you type runs at once as root: it skips openComposer's approvals, and it can't be undone from here.",
                    saved.name
                )));
            }
            confirmed().lock().unwrap().insert(saved.id.clone());
            Ok(())
        }
        _ => Ok(()),
    }
}

fn send(id: u64, input: Input) -> AppResult<()> {
    let tx = shells().lock().unwrap().get(&id).cloned();
    match tx {
        Some(tx) => tx.send(input).map_err(|_| AppError::Other("that terminal has closed".into())),
        None => Err(AppError::Other("that terminal has closed".into())),
    }
}

/// Keystrokes or pasted text, as the terminal encodes them.
pub fn input(id: u64, data: String) -> AppResult<()> {
    send(id, Input::Data(data.into_bytes()))
}

/// The window resized the terminal.
pub fn resize(id: u64, cols: u32, rows: u32) -> AppResult<()> {
    send(id, Input::Resize(cols.clamp(10, 1000), rows.clamp(2, 500)))
}

/// Hang up. Unknown ids (already ended) are fine.
pub fn close(id: u64) {
    let _ = send(id, Input::Close);
}
