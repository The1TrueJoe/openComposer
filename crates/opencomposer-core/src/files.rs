//! The controller's files (System › Files, the file tools): browse, read and download over the
//! takeover's root SSH login with openComposer's own key, and change them as approved
//! `Op::ControllerFile`s, each keeping a copy of what it replaces under the backups folder
//! (`backups/controller-files/<director>/`) so undo can put it back.
//!
//! The commands and the path policy are [`c4_files`]; this module finds the login and the keep
//! folder and wires them to approvals. What it is not: a way around approvals. Reads change
//! nothing; every write is an op.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use c4_files::{FileChange, Runner};
use c4_ops::Op;
use c4_takeover::ssh;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::actions::outcome;
use crate::approvals;
use crate::config::SavedDirector;
use crate::state::{App, AppError, AppResult};

/// Runs `c4_files` commands over one SSH login.
pub(crate) struct SshRunner(pub ssh::Ssh);

impl Runner for SshRunner {
    fn run(&self, cmd: &str, stdin: Option<&[u8]>, max: usize) -> Result<Vec<u8>, String> {
        self.0.run_with(cmd, stdin, max).map_err(|e| match e {
            ssh::SshError::Command { msg, code, .. } => format!("the controller said: {msg} (exit {code})"),
            e => e.to_string(),
        })
    }
}

/// The controller's address for SSH: the Director's host without its port.
pub(crate) fn ssh_host(saved: &SavedDirector) -> String {
    control4_soap::soap::split_addr(&saved.host, 0).0
}

/// openComposer's root login on the Director's controller, with its own key only.
pub(crate) async fn login(app: &App, saved: &SavedDirector) -> AppResult<SshRunner> {
    crate::takeover::key_login_recent(app, &ssh_host(saved)).await.map(SshRunner)
}

/// Where a change on this Director keeps what it replaced.
pub fn keep_dir(app: &App, director_id: &str) -> PathBuf {
    let safe: String = director_id
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect();
    app.paths.backups().join("controller-files").join(safe)
}

/// Run blocking SSH work off the runtime; a login failure is forgotten so the next call tests the key again.
async fn blocking<T: Send + 'static>(host: String, f: impl FnOnce() -> Result<T, String> + Send + 'static) -> AppResult<T> {
    match tokio::task::spawn_blocking(f).await {
        Ok(Ok(v)) => Ok(v),
        Ok(Err(e)) => {
            if e.contains("authentication failed") || e.contains("could not connect") {
                crate::takeover::key_login_failed(&host);
            }
            Err(AppError::Other(e))
        }
        Err(e) => Err(AppError::Other(e.to_string())),
    }
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct ListFilesArgs {
    /// Director id, name or host. Omit for the active Director.
    #[serde(default)]
    pub director: Option<String>,
    /// Full path of a folder on the controller. Omit for `/`.
    #[serde(default)]
    pub path: Option<String>,
}

/// One folder on the controller: names, kinds, sizes, owners, modes, link targets.
pub async fn list_controller_files(app: &Arc<App>, a: ListFilesArgs) -> AppResult<Value> {
    let saved = app.resolve_director(a.director.as_deref())?;
    let run = login(app, &saved).await?;
    let path = a.path.unwrap_or_else(|| "/".into());
    let l = blocking(ssh_host(&saved), move || c4_files::list(&run, &path)).await?;
    Ok(json!(l))
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ReadFileArgs {
    #[serde(default)]
    pub director: Option<String>,
    /// Full path of a file on the controller.
    pub path: String,
    /// How much to read, up to 1 MB (default 64 KB). A longer file comes back cut off.
    #[serde(default)]
    pub max_bytes: Option<usize>,
}

const READ_DEFAULT: usize = 64 << 10;
const READ_MAX: usize = 1 << 20;

/// A text file's contents, up to a cap. Binary files aren't returned, only their size.
pub async fn read_controller_file(app: &Arc<App>, a: ReadFileArgs) -> AppResult<Value> {
    let saved = app.resolve_director(a.director.as_deref())?;
    let run = login(app, &saved).await?;
    let max = a.max_bytes.unwrap_or(READ_DEFAULT).clamp(1, READ_MAX);
    let path = a.path;
    let f = blocking(ssh_host(&saved), move || c4_files::read(&run, &path, max)).await?;
    let mut v = json!(f);
    if f.binary {
        v["note"] = json!("a binary file: its contents aren't shown; download it with download_controller_file");
    } else if f.truncated {
        v["note"] = json!(format!("only the first {max} bytes; ask with a larger max_bytes (up to 1 MB) or download it"));
    }
    Ok(v)
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct DownloadFileArgs {
    #[serde(default)]
    pub director: Option<String>,
    /// Full path of a file or folder on the controller. A folder comes as a `.tar.gz`.
    pub path: String,
    /// Where to save it on this computer: a file path, or a folder to save it in under its own name.
    pub to: String,
}

/// Save a controller file (or a folder, as `.tar.gz`) on this computer. Changes nothing on the controller.
pub async fn download_controller_file(app: &Arc<App>, a: DownloadFileArgs) -> AppResult<Value> {
    let saved = app.resolve_director(a.director.as_deref())?;
    let run = login(app, &saved).await?;
    let path = a.path.clone();
    let got = blocking(ssh_host(&saved), move || c4_files::fetch(&run, &path)).await?;
    let to = Path::new(&a.to);
    let to = if to.is_dir() { to.join(&got.name) } else { to.to_path_buf() };
    std::fs::write(&to, &got.bytes).map_err(|e| AppError::Other(format!("couldn't save {}: {e}", to.display())))?;
    Ok(json!({ "saved": to.display().to_string(), "bytes": got.bytes.len(), "folder": got.folder }))
}

/// A change to the controller's files, as an assistant or the window asks for it.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(tag = "change", rename_all = "snake_case")]
pub enum FileEdit {
    /// Write text to a file, new or replacing one (the old file is kept for undo).
    Write {
        path: String,
        text: String,
    },
    /// Copy a file from this computer into a folder on the controller, under its own name or `name`.
    Upload {
        from: String,
        to: String,
        #[serde(default)]
        name: Option<String>,
    },
    /// Delete a file, link or folder (everything in it); a copy is kept for undo.
    Delete {
        path: String,
    },
    /// Rename or move; refused when something is already at `to`.
    Rename {
        from: String,
        to: String,
    },
    NewFolder {
        path: String,
    },
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ChangeFileArgs {
    #[serde(default)]
    pub director: Option<String>,
    pub change: FileEdit,
    /// Why, shown on the approval card.
    #[serde(default)]
    pub reason: Option<String>,
}

impl FileEdit {
    fn into_change(self) -> AppResult<FileChange> {
        let mut c = match self {
            FileEdit::Write { path, text } => FileChange::Write {
                path,
                text: Some(text),
                bytes: vec![],
                from: None,
                kept: None,
            },
            FileEdit::Upload { from, to, name } => {
                let local = Path::new(&from);
                let meta = std::fs::metadata(local).map_err(|e| AppError::Other(format!("couldn't read {from}: {e}")))?;
                if !meta.is_file() {
                    return Err(AppError::Other(format!("{from} isn't a file")));
                }
                if meta.len() as usize > c4_files::WRITE_MAX {
                    return Err(AppError::Other(format!(
                        "{from} is larger than openComposer uploads ({} MB)",
                        c4_files::WRITE_MAX >> 20
                    )));
                }
                let bytes = std::fs::read(local).map_err(|e| AppError::Other(format!("couldn't read {from}: {e}")))?;
                let name = name
                    .filter(|n| !n.trim().is_empty())
                    .unwrap_or_else(|| local.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
                if name.is_empty() || name.contains('/') {
                    return Err(AppError::Other(format!("“{name}” isn't a file name")));
                }
                let dir = c4_files::normalize(&to).map_err(AppError::Other)?;
                FileChange::Write {
                    path: c4_files::join(&dir, &name),
                    text: None,
                    bytes,
                    from: Some(from),
                    kept: None,
                }
            }
            FileEdit::Delete { path } => FileChange::Delete { path, kept: None },
            FileEdit::Rename { from, to } => FileChange::Rename { from, to },
            FileEdit::NewFolder { path } => FileChange::NewFolder { path },
        };
        c.check().map_err(AppError::Other)?;
        Ok(c)
    }
}

/// One approved change to the controller's files; undo puts back what it replaced.
pub async fn change_controller_file(app: &Arc<App>, a: ChangeFileArgs, source: &str) -> AppResult<Value> {
    let change = a.change.into_change()?;
    let saved = app.resolve_director(a.director.as_deref())?;
    app.ensure_writable(&saved)?;
    // Say up front when there's no key login, not after the card is approved.
    login(app, &saved).await?;
    let r = approvals::propose(app, Some(&saved.id), vec![Op::ControllerFile { change }], a.reason, source).await?;
    let mut out = outcome(&r);
    out["notes"] = json!(r.applied.iter().flat_map(|x| x.notes.clone()).collect::<Vec<_>>());
    Ok(out)
}

/// Apply one approved change (from `approvals::apply_all`): the change as applied, with what it
/// kept filled in for undo, and notes for the card.
pub(crate) async fn apply(app: &Arc<App>, director_id: &str, change: &FileChange) -> Result<(FileChange, Vec<String>), String> {
    let saved = app.resolve_director(Some(director_id)).map_err(|e| e.to_string())?;
    let run = login(app, &saved).await.map_err(|e| e.to_string())?;
    let keep = keep_dir(app, &saved.id);
    let change = change.clone();
    blocking(ssh_host(&saved), move || c4_files::apply(&run, &change, &keep))
        .await
        .map_err(|e| e.to_string())
}

/// What each file change in `ops` touches now, for the approval card. Best effort: a preview
/// that can't be read says why instead.
pub(crate) async fn previews(app: &Arc<App>, saved: &SavedDirector, ops: &[Op]) -> Vec<c4_files::Preview> {
    let changes: Vec<FileChange> = ops
        .iter()
        .filter_map(|o| if let Op::ControllerFile { change } = o { Some(change.clone()) } else { None })
        .collect();
    if changes.is_empty() {
        return vec![];
    }
    let run = match login(app, saved).await {
        Ok(r) => Arc::new(r),
        Err(e) => {
            return changes
                .iter()
                .map(|c| c4_files::Preview {
                    path: c.paths()[0].to_string(),
                    now: format!("couldn't look: {e}"),
                    diff: None,
                })
                .collect();
        }
    };
    let mut out = Vec::new();
    for c in changes {
        let r = run.clone();
        let path = c.paths()[0].to_string();
        let p = tokio::task::spawn_blocking(move || c4_files::preview(r.as_ref(), &c)).await;
        out.push(match p {
            Ok(Ok(p)) => p,
            Ok(Err(e)) => c4_files::Preview {
                path,
                now: format!("couldn't look: {e}"),
                diff: None,
            },
            Err(e) => c4_files::Preview {
                path,
                now: format!("couldn't look: {e}"),
                diff: None,
            },
        });
    }
    out
}
