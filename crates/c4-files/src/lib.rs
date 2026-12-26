//! Files on a controller over a root shell: list a folder, read a file, fetch a file or a
//! folder (as `.tar.gz`), and change them (write, delete, rename, new folder, put back), each
//! change keeping a copy of what it replaces so it can be undone.
//!
//! Everything is plain POSIX/BusyBox shell (`find`, `stat`, `head`, `cat`, `tar`): an OS 3.x
//! controller runs Dropbear with no SFTP server, so SFTP would leave most of the fleet out, while
//! these commands exist on every controller (BusyBox) and on any Linux box (GNU).
//!
//! What this is not: a transport or a policy engine for who may change what. The caller runs the
//! commands over its own login through [`Runner`] and decides when a change is allowed (in
//! openComposer, an approved `Op`). [`write_refusal`] only blocks paths no file manager should
//! touch: device nodes and the kernel's views, the boot files, the SSH keys.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Runs one shell command on the controller.
pub trait Runner {
    /// Run `cmd` (`sh -c`), feeding it `stdin`, and return its stdout. A non-zero exit is an
    /// error worded from its stderr; more than `max` bytes of output is an error too.
    fn run(&self, cmd: &str, stdin: Option<&[u8]>, max: usize) -> Result<Vec<u8>, String>;
}

/// Output cap for listing a folder.
pub const LIST_MAX_BYTES: usize = 8 << 20;
/// Entries shown for one folder; the rest are counted but not listed.
pub const LIST_MAX_ENTRIES: usize = 5000;
/// The largest thing a change keeps a copy of (and so the largest it will replace or delete).
pub const COPY_MAX: usize = 64 << 20;
/// The largest file written in one change.
pub const WRITE_MAX: usize = 64 << 20;
/// The largest download, a file or a folder's archive.
pub const FETCH_MAX: usize = 256 << 20;
/// Small answers (a probe, a size).
const SMALL: usize = 64 << 10;

// ---- paths ----------------------------------------------------------------------------------

/// A full path, tidied: starts with `/`, no `.`, empty parts or trailing slash. `..` is refused
/// rather than resolved, so a path means what it says on the approval card.
pub fn normalize(path: &str) -> Result<String, String> {
    let p = path.trim();
    if !p.starts_with('/') {
        return Err(format!("“{p}” isn't a full path; give it from the root, like /etc/hosts"));
    }
    if p.contains(['\0', '\n', '\r']) {
        return Err("a path can't hold line breaks or NUL characters".into());
    }
    let mut parts = Vec::new();
    for part in p.split('/') {
        match part {
            "" | "." => {}
            ".." => return Err(format!("give “{p}” without “..”")),
            x => parts.push(x),
        }
    }
    Ok(format!("/{}", parts.join("/")))
}

/// The folder holding `path` (`/` for a top-level entry).
pub fn parent(path: &str) -> String {
    match path.rfind('/') {
        Some(0) | None => "/".into(),
        Some(i) => path[..i].into(),
    }
}

/// The last part of `path`.
pub fn base(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// `dir` and `name` joined.
pub fn join(dir: &str, name: &str) -> String {
    if dir == "/" { format!("/{name}") } else { format!("{dir}/{name}") }
}

fn under(path: &str, dir: &str) -> bool {
    path == dir || path.starts_with(&format!("{dir}/"))
}

/// Why `path` (normalized) may not be created, changed or deleted, if it may not.
pub fn write_refusal(path: &str) -> Option<String> {
    if path == "/" {
        return Some("the root folder can't be changed".into());
    }
    let why = if under(path, "/dev") {
        "/dev holds the controller's devices, its flash and eMMC among them; writing there could leave it unable to start"
    } else if under(path, "/proc") || under(path, "/sys") {
        "/proc and /sys are the kernel's live view of the system, not files"
    } else if under(path, "/boot") {
        "/boot holds what the controller starts from; a mistake there can stop it from booting"
    } else if under(path, "/etc/.ssh") || under(path, "/.ssh") || under(path, "/root/.ssh") || under(path, "/etc/ssh") || under(path, "/etc/dropbear") {
        "it holds the SSH host keys and openComposer's own login key; a change there could lock openComposer out"
    } else if under(path, "/mnt/internal/net") {
        "it's another controller's media, mounted over the network; change it on that controller"
    } else {
        return None;
    };
    Some(format!("{path} can't be changed here: {why}"))
}

/// Why `path` may not be deleted or renamed: [`write_refusal`], and the top-level folders
/// (`/etc`, `/bin`, `/control4`…), which the controller can't run without.
pub fn removal_refusal(path: &str) -> Option<String> {
    write_refusal(path)
        .or_else(|| (path.matches('/').count() == 1).then(|| format!("{path} is a top-level system folder; openComposer won't delete or rename it")))
}

/// `s` quoted for `sh`.
pub fn quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

// ---- listing --------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    File,
    Folder,
    Link,
    /// A device node, socket or pipe.
    Other,
}

impl Kind {
    fn from_mode(mode: u32) -> Kind {
        match mode & 0o170000 {
            0o040000 => Kind::Folder,
            0o100000 => Kind::File,
            0o120000 => Kind::Link,
            _ => Kind::Other,
        }
    }
}

/// One entry of a folder.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Entry {
    pub name: String,
    pub path: String,
    pub kind: Kind,
    pub size: u64,
    /// Last change, seconds since 1970 (UTC).
    pub modified: i64,
    /// `rwxr-xr-x`.
    pub mode: String,
    pub owner: String,
    pub group: String,
    /// What a link points at, as written.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    /// What a link's target is (none when it's dangling), so a link to a folder opens like one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_kind: Option<Kind>,
}

/// A folder's entries: folders first, then by name.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Listing {
    pub path: String,
    pub entries: Vec<Entry>,
    /// How many entries there were, when more than [`LIST_MAX_ENTRIES`] were left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub truncated_from: Option<usize>,
}

/// One `stat` line per entry, then the target of each link. Tab-separated; the name goes last
/// so a tab in it survives.
pub fn list_command(dir: &str) -> String {
    format!(
        "D={d}; [ -d \"$D\" ] || {{ echo \"$D isn't a folder\" >&2; exit 2; }}; \
         find \"$D\" -mindepth 1 -maxdepth 1 -exec stat -c 'E\t%f\t%s\t%Y\t%U\t%G\t%n' {{}} + 2>/dev/null; \
         find \"$D\" -mindepth 1 -maxdepth 1 -type l -exec sh -c 'for f; do printf \"L\\t%s\\t%s\\t%s\\n\" \"$(stat -L -c %f -- \"$f\" 2>/dev/null)\" \"$(readlink -- \"$f\")\" \"$f\"; done' sh {{}} + 2>/dev/null; \
         true",
        d = quote(dir)
    )
}

/// `rwxr-xr-x` from a mode's permission bits.
pub fn mode_string(mode: u32) -> String {
    let mut s = String::with_capacity(9);
    for shift in [6, 3, 0] {
        let b = (mode >> shift) & 7;
        s.push(if b & 4 != 0 { 'r' } else { '-' });
        s.push(if b & 2 != 0 { 'w' } else { '-' });
        s.push(if b & 1 != 0 { 'x' } else { '-' });
    }
    s
}

/// Read what [`list_command`] printed for `dir`. Lines that don't parse (a name with a line
/// break in it) are left out.
pub fn parse_list(dir: &str, out: &str) -> Listing {
    let mut entries: Vec<Entry> = Vec::new();
    let mut links: Vec<(Option<Kind>, String, String)> = Vec::new();
    for line in out.lines() {
        if let Some(rest) = line.strip_prefix("E\t") {
            let f: Vec<&str> = rest.splitn(6, '\t').collect();
            let [mode, size, mtime, owner, group, full] = f[..] else { continue };
            let Ok(mode) = u32::from_str_radix(mode, 16) else { continue };
            let name = base(full).to_string();
            if name.is_empty() {
                continue;
            }
            entries.push(Entry {
                path: join(dir, &name),
                name,
                kind: Kind::from_mode(mode),
                size: size.parse().unwrap_or(0),
                modified: mtime.parse().unwrap_or(0),
                mode: mode_string(mode),
                owner: owner.into(),
                group: group.into(),
                target: None,
                target_kind: None,
            });
        } else if let Some(rest) = line.strip_prefix("L\t") {
            let f: Vec<&str> = rest.splitn(3, '\t').collect();
            let [mode, target, full] = f[..] else { continue };
            let kind = u32::from_str_radix(mode, 16).ok().map(Kind::from_mode);
            links.push((kind, target.into(), base(full).into()));
        }
    }
    for (kind, target, name) in links {
        if let Some(e) = entries.iter_mut().find(|e| e.name == name) {
            e.target = Some(target);
            e.target_kind = kind;
        }
    }
    let folder = |e: &Entry| e.kind == Kind::Folder || e.target_kind == Some(Kind::Folder);
    entries.sort_by(|a, b| {
        folder(b)
            .cmp(&folder(a))
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            .then_with(|| a.name.cmp(&b.name))
    });
    let total = entries.len();
    let truncated_from = (total > LIST_MAX_ENTRIES).then_some(total);
    entries.truncate(LIST_MAX_ENTRIES);
    Listing {
        path: dir.into(),
        entries,
        truncated_from,
    }
}

/// List the folder at `dir`.
pub fn list(run: &dyn Runner, dir: &str) -> Result<Listing, String> {
    let dir = normalize(dir)?;
    let out = run.run(&list_command(&dir), None, LIST_MAX_BYTES)?;
    Ok(parse_list(&dir, &String::from_utf8_lossy(&out)))
}

// ---- reading --------------------------------------------------------------------------------

/// A file's text, as far as it was read.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct FileText {
    pub path: String,
    /// What the file system says (0 for most files under /proc).
    pub size: u64,
    /// The text, when the file is text. None for a binary file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    pub binary: bool,
    /// Only the first part was read.
    pub truncated: bool,
}

/// The size, then the first `max` + 1 bytes (one more than shown, to tell a cut-off file).
pub fn read_command(path: &str, max: usize) -> String {
    format!(
        "P={p}; [ -f \"$P\" ] || {{ echo \"$P isn't a file\" >&2; exit 2; }}; stat -L -c %s -- \"$P\"; head -c {n} -- \"$P\"",
        p = quote(path),
        n = max + 1
    )
}

/// Whether bytes look like a binary file rather than text: a NUL, or something that isn't
/// UTF-8 (a character cut off at the very end of a partial read is fine).
pub fn looks_binary(bytes: &[u8], cut: bool) -> bool {
    if bytes.contains(&0) {
        return true;
    }
    match std::str::from_utf8(bytes) {
        Ok(_) => false,
        Err(e) => !(cut && e.error_len().is_none() && bytes.len() - e.valid_up_to() < 4),
    }
}

/// Read what [`read_command`] printed.
pub fn parse_read(path: &str, out: &[u8], max: usize) -> Result<FileText, String> {
    let nl = out
        .iter()
        .position(|b| *b == b'\n')
        .ok_or_else(|| format!("{path}: the controller's answer had no size"))?;
    let size = String::from_utf8_lossy(&out[..nl]).trim().parse().unwrap_or(0);
    let mut body = &out[nl + 1..];
    let truncated = body.len() > max;
    if truncated {
        body = &body[..max];
    }
    let binary = looks_binary(body, truncated);
    let text = (!binary).then(|| {
        let valid = std::str::from_utf8(body).map(|_| body.len()).unwrap_or_else(|e| e.valid_up_to());
        String::from_utf8_lossy(&body[..valid]).into_owned()
    });
    Ok(FileText {
        path: path.into(),
        size,
        text,
        binary,
        truncated,
    })
}

/// Read up to `max` bytes of the file at `path`.
pub fn read(run: &dyn Runner, path: &str, max: usize) -> Result<FileText, String> {
    let path = normalize(path)?;
    let out = run.run(&read_command(&path, max), None, max + SMALL)?;
    parse_read(&path, &out, max)
}

/// A file's bytes, or a folder as a `.tar.gz`, to save on this computer.
#[derive(Clone, Debug)]
pub struct Fetched {
    /// A file name for it: the file's own, or the folder's with `.tar.gz`.
    pub name: String,
    pub folder: bool,
    pub bytes: Vec<u8>,
}

fn tar_command(path: &str) -> String {
    let (dir, name) = (parent(path), base(path));
    format!("cd -- {d} && tar -czf - {n}", d = quote(&dir), n = quote(&format!("./{name}")))
}

/// Download the file or folder at `path`, up to [`FETCH_MAX`].
pub fn fetch(run: &dyn Runner, path: &str) -> Result<Fetched, String> {
    let path = normalize(path)?;
    let name = if path == "/" { "root".to_string() } else { base(&path).to_string() };
    match probe(run, &path)? {
        There::File => Ok(Fetched {
            name,
            folder: false,
            bytes: run.run(&format!("cat -- {}", quote(&path)), None, FETCH_MAX).map_err(|e| too_big(e, &path))?,
        }),
        There::Folder => Ok(Fetched {
            name: format!("{name}.tar.gz"),
            folder: true,
            bytes: run.run(&tar_command(&path), None, FETCH_MAX).map_err(|e| too_big(e, &path))?,
        }),
        There::Link(t) => Err(format!("{path} is a link to {t}; open {t} instead")),
        There::Device => Err(format!("{path} is a device node, not a file")),
        There::Special => Err(format!("{path} is a socket or pipe, not a file")),
        There::Nothing => Err(format!("there's nothing at {path}")),
    }
}

fn too_big(e: String, path: &str) -> String {
    if e.contains("more than") {
        format!("{path} is larger than openComposer downloads in one go ({} MB)", FETCH_MAX >> 20)
    } else {
        e
    }
}

// ---- changes --------------------------------------------------------------------------------

/// What was at a path before a change, kept so the change can be undone. `File` and `Folder`
/// copies are files in the caller's keep folder.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Kept {
    Nothing,
    File {
        copy: String,
        size: u64,
    },
    /// A `.tar.gz` of the folder, holding `./<name>/…`.
    Folder {
        copy: String,
        size: u64,
    },
    Link {
        target: String,
    },
}

/// One change to the controller's files.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "change", rename_all = "snake_case")]
pub enum FileChange {
    /// Put a file at `path`, replacing what's there: `text` (from the editor or an assistant)
    /// or bytes read from a file on this computer.
    Write {
        path: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
        #[serde(skip)]
        #[schemars(skip)]
        bytes: Vec<u8>,
        /// The file on this computer the bytes came from, for the approval card.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(skip)]
        kept: Option<Kept>,
    },
    /// Delete a file, link or folder (with everything in it).
    Delete {
        path: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(skip)]
        kept: Option<Kept>,
    },
    /// Rename or move; refused when something is already at `to`.
    Rename {
        from: String,
        to: String,
    },
    NewFolder {
        path: String,
    },
    /// Put back what a change kept (undo). Only from openComposer's own copies.
    Restore {
        path: String,
        copy: Kept,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(skip)]
        kept: Option<Kept>,
    },
}

fn size_label(n: usize) -> String {
    match n {
        n if n < 1024 => format!("{n} bytes"),
        n if n < 1 << 20 => format!("{} KB", n.div_ceil(1024)),
        n => format!("{:.1} MB", n as f64 / (1u64 << 20) as f64),
    }
}

impl FileChange {
    /// What a Write puts there.
    pub fn content(&self) -> Option<Vec<u8>> {
        match self {
            FileChange::Write { text: Some(t), .. } => Some(t.as_bytes().to_vec()),
            FileChange::Write { bytes, .. } => Some(bytes.clone()),
            _ => None,
        }
    }

    /// One line for an approval card.
    pub fn describe(&self) -> String {
        match self {
            FileChange::Write { path, from: Some(f), .. } => {
                format!(
                    "Upload {} to {path} ({})",
                    base(&f.replace('\\', "/")),
                    size_label(self.content().map_or(0, |c| c.len()))
                )
            }
            FileChange::Write { path, .. } => format!("Save {path} on the controller ({})", size_label(self.content().map_or(0, |c| c.len()))),
            FileChange::Delete { path, .. } => format!("Delete {path} from the controller (openComposer keeps a copy to put back)"),
            FileChange::Rename { from, to } => format!("Rename {from} to {to} on the controller"),
            FileChange::NewFolder { path } => format!("Create the folder {path} on the controller"),
            FileChange::Restore { path, .. } => format!("Put {path} back on the controller from openComposer's copy"),
        }
    }

    /// The paths it touches.
    pub fn paths(&self) -> Vec<&str> {
        match self {
            FileChange::Rename { from, to } => vec![from, to],
            FileChange::Write { path, .. } | FileChange::Delete { path, .. } | FileChange::NewFolder { path } | FileChange::Restore { path, .. } => vec![path],
        }
    }

    /// Tidy its paths and refuse the ones no change may touch. Changes nothing remotely.
    pub fn check(&mut self) -> Result<(), String> {
        match self {
            FileChange::Write { path, .. } | FileChange::NewFolder { path } | FileChange::Restore { path, .. } => {
                *path = normalize(path)?;
                write_refusal(path).map_or(Ok(()), Err)?;
            }
            FileChange::Delete { path, .. } => {
                *path = normalize(path)?;
                removal_refusal(path).map_or(Ok(()), Err)?;
            }
            FileChange::Rename { from, to } => {
                *from = normalize(from)?;
                *to = normalize(to)?;
                removal_refusal(from).map_or(Ok(()), Err)?;
                write_refusal(to).map_or(Ok(()), Err)?;
                if from == to || under(to, from) {
                    return Err(format!("{from} can't be renamed to {to}"));
                }
            }
        }
        if let Some(c) = self.content().filter(|c| c.len() > WRITE_MAX) {
            return Err(format!(
                "that's {}; openComposer writes files up to {} MB",
                size_label(c.len()),
                WRITE_MAX >> 20
            ));
        }
        Ok(())
    }

    /// The change that takes this one back, once applied (what it replaced is known then).
    pub fn undo(&self) -> Result<FileChange, String> {
        let back = |path: &String, k: &Kept| match k {
            Kept::Nothing => FileChange::Delete {
                path: path.clone(),
                kept: None,
            },
            k => FileChange::Restore {
                path: path.clone(),
                copy: k.clone(),
                kept: None,
            },
        };
        match self {
            FileChange::Write { path, kept: Some(k), .. } | FileChange::Restore { path, kept: Some(k), .. } => Ok(back(path, k)),
            FileChange::Delete {
                path,
                kept: Some(k @ (Kept::File { .. } | Kept::Folder { .. } | Kept::Link { .. })),
            } => Ok(FileChange::Restore {
                path: path.clone(),
                copy: k.clone(),
                kept: None,
            }),
            FileChange::Rename { from, to } => Ok(FileChange::Rename {
                from: to.clone(),
                to: from.clone(),
            }),
            FileChange::NewFolder { path } => Ok(FileChange::Delete {
                path: path.clone(),
                kept: None,
            }),
            _ => Err(format!("{} (what it replaced wasn't kept)", self.paths().join(", "))),
        }
    }
}

/// What is at a path right now.
#[derive(Clone, Debug, PartialEq)]
enum There {
    Nothing,
    File,
    Folder,
    Link(String),
    Device,
    Special,
}

fn probe_command(path: &str) -> String {
    format!(
        "P={p}; if [ -L \"$P\" ]; then echo L; readlink -- \"$P\"; elif [ -b \"$P\" ] || [ -c \"$P\" ]; then echo D; \
         elif [ -d \"$P\" ]; then echo F; elif [ -f \"$P\" ]; then echo R; elif [ -e \"$P\" ]; then echo S; else echo N; fi",
        p = quote(path)
    )
}

fn probe(run: &dyn Runner, path: &str) -> Result<There, String> {
    let out = String::from_utf8_lossy(&run.run(&probe_command(path), None, SMALL)?).into_owned();
    let mut lines = out.lines();
    Ok(match lines.next().unwrap_or("").trim() {
        "L" => There::Link(lines.next().unwrap_or("").to_string()),
        "D" => There::Device,
        "F" => There::Folder,
        "R" => There::File,
        "S" => There::Special,
        _ => There::Nothing,
    })
}

/// `path` with its folder's links resolved (`readlink -f`), so a link can't carry a change
/// into a refused place.
fn resolved(run: &dyn Runner, path: &str) -> Result<String, String> {
    let dir = parent(path);
    let out = run.run(&format!("readlink -f -- {} 2>/dev/null || true", quote(&dir)), None, SMALL)?;
    let real = String::from_utf8_lossy(&out).trim().to_string();
    let real = if real.is_empty() { dir } else { normalize(&real)? };
    Ok(if path == "/" { real } else { join(&real, base(path)) })
}

fn refuse_resolved(run: &dyn Runner, path: &str, removing: bool) -> Result<(), String> {
    let real = resolved(run, path)?;
    if real != path {
        let why = if removing { removal_refusal(&real) } else { write_refusal(&real) };
        if let Some(why) = why {
            return Err(format!("{path} is really {real}: {why}"));
        }
    }
    Ok(())
}

static NEXT_COPY: AtomicU64 = AtomicU64::new(1);

/// A fresh file name in `keep` for a copy of `path`.
fn copy_path(keep: &Path, path: &str, folder: bool) -> PathBuf {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let n = NEXT_COPY.fetch_add(1, Ordering::Relaxed);
    let flat: String = path
        .trim_start_matches('/')
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') { c } else { '_' })
        .take(120)
        .collect();
    keep.join(format!("{secs}-{n}-{flat}{}", if folder { ".tar.gz" } else { "" }))
}

fn save_copy(keep: &Path, path: &str, folder: bool, bytes: &[u8]) -> Result<String, String> {
    std::fs::create_dir_all(keep).map_err(|e| format!("couldn't make {}: {e}", keep.display()))?;
    let to = copy_path(keep, path, folder);
    std::fs::write(&to, bytes).map_err(|e| format!("couldn't keep a copy of {path} in {}: {e}", to.display()))?;
    Ok(to.display().to_string())
}

/// Keep a copy of what's at `path` in `keep`, before a change replaces or deletes it.
fn keep_copy(run: &dyn Runner, path: &str, there: &There, keep: &Path) -> Result<Kept, String> {
    let big = |e: String| {
        if e.contains("more than") {
            format!(
                "{path} is larger than openComposer keeps a copy of ({} MB), so it won't replace or delete it",
                COPY_MAX >> 20
            )
        } else {
            e
        }
    };
    Ok(match there {
        There::Nothing => Kept::Nothing,
        There::File => {
            let bytes = run.run(&format!("cat -- {}", quote(path)), None, COPY_MAX).map_err(big)?;
            Kept::File {
                size: bytes.len() as u64,
                copy: save_copy(keep, path, false, &bytes)?,
            }
        }
        There::Folder => {
            let bytes = run.run(&tar_command(path), None, COPY_MAX).map_err(big)?;
            Kept::Folder {
                size: bytes.len() as u64,
                copy: save_copy(keep, path, true, &bytes)?,
            }
        }
        There::Link(t) => Kept::Link { target: t.clone() },
        There::Device => return Err(format!("{path} is a device node; openComposer won't touch it")),
        There::Special => return Err(format!("{path} is a socket or pipe; openComposer won't touch it")),
    })
}

/// Write `bytes` to `path` through a temporary file beside it, keeping an existing file's
/// owner and mode (`cp -p`, then overwrite), so a cut connection leaves the old file whole.
fn write_command(path: &str) -> String {
    format!(
        "P={p}; T=\"$P.oc-new\"; rm -f -- \"$T\"; if [ -f \"$P\" ] && [ ! -L \"$P\" ]; then cp -p -- \"$P\" \"$T\" || exit 1; fi; \
         cat > \"$T\" && mv -f -- \"$T\" \"$P\" || {{ rm -f -- \"$T\"; exit 1; }}; stat -c %s -- \"$P\"",
        p = quote(path)
    )
}

fn write_bytes(run: &dyn Runner, path: &str, bytes: &[u8]) -> Result<String, String> {
    let out = run.run(&write_command(path), Some(bytes), SMALL)?;
    let size: usize = String::from_utf8_lossy(&out).trim().parse().unwrap_or(usize::MAX);
    if size != bytes.len() {
        return Err(format!("{path} is {size} bytes after writing {}; check it", bytes.len()));
    }
    Ok(format!("wrote {path} ({})", size_label(size)))
}

/// A copy the change is told to put back must be one of the caller's own.
fn own_copy(keep: &Path, copy: &str) -> Result<Vec<u8>, String> {
    let keep = std::fs::canonicalize(keep).map_err(|e| format!("{}: {e}", keep.display()))?;
    let at = std::fs::canonicalize(copy).map_err(|e| format!("openComposer's copy {copy} is gone: {e}"))?;
    if !at.starts_with(&keep) {
        return Err(format!("{copy} isn't one of openComposer's own copies"));
    }
    std::fs::read(&at).map_err(|e| format!("couldn't read {copy}: {e}"))
}

/// Apply one change, keeping a copy of what it replaces in `keep`. Returns the change with
/// what was kept filled in (what [`FileChange::undo`] needs) and notes for the card.
pub fn apply(run: &dyn Runner, change: &FileChange, keep: &Path) -> Result<(FileChange, Vec<String>), String> {
    let mut change = change.clone();
    change.check()?;
    let mut notes = Vec::new();
    match &mut change {
        FileChange::Write { path, kept, .. } => {
            refuse_resolved(run, path, false)?;
            let there = probe(run, path)?;
            match &there {
                There::Folder => return Err(format!("{path} is a folder")),
                There::Link(t) => return Err(format!("{path} is a link to {t}; open {t} to change it")),
                _ => {}
            }
            *kept = Some(keep_copy(run, path, &there, keep)?);
        }
        FileChange::Delete { path, kept } => {
            refuse_resolved(run, path, true)?;
            let there = probe(run, path)?;
            if there == There::Nothing {
                return Err(format!("there's nothing at {path}"));
            }
            let k = keep_copy(run, path, &there, keep)?;
            let rm = if there == There::Folder { "rm -rf" } else { "rm -f" };
            run.run(
                &format!(
                    "{rm} -- {p}; if [ -e {p} ] || [ -L {p} ]; then echo \"{path} is still there\" >&2; exit 1; fi",
                    p = quote(path)
                ),
                None,
                SMALL,
            )?;
            notes.push(format!("deleted {path}; a copy is in {}", copy_of(&k)));
            *kept = Some(k);
        }
        FileChange::Rename { from, to } => {
            refuse_resolved(run, from, true)?;
            refuse_resolved(run, to, false)?;
            run.run(
                &format!(
                    "P={p}; Q={q}; if [ -e \"$Q\" ] || [ -L \"$Q\" ]; then echo \"$Q already exists\" >&2; exit 2; fi; \
                     if [ ! -e \"$P\" ] && [ ! -L \"$P\" ]; then echo \"there's nothing at $P\" >&2; exit 2; fi; \
                     if [ -b \"$P\" ] || [ -c \"$P\" ]; then echo \"$P is a device node\" >&2; exit 2; fi; mv -- \"$P\" \"$Q\"",
                    p = quote(from),
                    q = quote(to)
                ),
                None,
                SMALL,
            )?;
            notes.push(format!("renamed {from} to {to}"));
        }
        FileChange::NewFolder { path } => {
            refuse_resolved(run, path, false)?;
            run.run(&format!("mkdir -- {}", quote(path)), None, SMALL)?;
            notes.push(format!("created {path}"));
        }
        FileChange::Restore { path, copy, kept } => {
            refuse_resolved(run, path, false)?;
            let there = probe(run, path)?;
            match copy {
                Kept::File { copy, .. } => {
                    if matches!(there, There::Folder | There::Link(_)) {
                        return Err(format!("something else is at {path} now (a folder or a link); move it away first"));
                    }
                    let bytes = own_copy(keep, copy)?;
                    let k = keep_copy(run, path, &there, keep)?;
                    notes.push(write_bytes(run, path, &bytes)?);
                    *kept = Some(k);
                }
                Kept::Folder { copy, .. } => {
                    if there != There::Nothing {
                        return Err(format!("something is at {path} now; move it away first"));
                    }
                    let bytes = own_copy(keep, copy)?;
                    run.run(
                        &format!("mkdir -p -- {d} && cd -- {d} && tar -xzf -", d = quote(&parent(path))),
                        Some(&bytes),
                        SMALL,
                    )?;
                    notes.push(format!("put the folder {path} back"));
                    *kept = Some(Kept::Nothing);
                }
                Kept::Link { target } => {
                    if there != There::Nothing {
                        return Err(format!("something is at {path} now; move it away first"));
                    }
                    run.run(&format!("ln -s -- {} {}", quote(target), quote(path)), None, SMALL)?;
                    notes.push(format!("put the link {path} → {target} back"));
                    *kept = Some(Kept::Nothing);
                }
                Kept::Nothing => return Err(format!("there's nothing to put back at {path}")),
            }
        }
    }
    // A write's bytes go last, once what it replaces is safely kept.
    if let FileChange::Write { path, .. } = &change {
        let bytes = change.content().unwrap_or_default();
        notes.push(write_bytes(run, path, &bytes)?);
        if let FileChange::Write {
            kept: Some(k @ Kept::File { .. }),
            ..
        } = &change
        {
            notes.push(format!("the old file is in {}", copy_of(k)));
        }
    }
    Ok((change, notes))
}

fn copy_of(k: &Kept) -> String {
    match k {
        Kept::File { copy, .. } | Kept::Folder { copy, .. } => copy.clone(),
        Kept::Link { target } => format!("the link's target {target} (only the link is gone)"),
        Kept::Nothing => "nothing".into(),
    }
}

// ---- previews -------------------------------------------------------------------------------

/// What a change will do, for the approval card: what's there now and, for a text file, the diff.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Preview {
    pub path: String,
    /// A short sentence: "replaces a 2 KB file", "new file", "a folder of 12 items".
    pub now: String,
    /// A unified diff, for text written over text (or a new text file).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diff: Option<String>,
}

/// The largest file a preview reads to diff.
const PREVIEW_MAX: usize = 512 << 10;

/// Unified diff of `old` to `new`, with three lines of context.
pub fn unified_diff(old: &str, new: &str, path: &str) -> String {
    similar::TextDiff::from_lines(old, new)
        .unified_diff()
        .context_radius(3)
        .header(&format!("a{path}"), &format!("b{path}"))
        .to_string()
}

/// Look at what a change touches, for its approval card. Changes nothing.
pub fn preview(run: &dyn Runner, change: &FileChange) -> Result<Preview, String> {
    let mut c = change.clone();
    c.check()?;
    let path = c.paths()[0].to_string();
    let there = probe(run, &path)?;
    let mut diff = None;
    let now = match (&there, &c) {
        (There::Nothing, FileChange::Rename { .. } | FileChange::Delete { .. }) => format!("there's nothing at {path} now"),
        (There::Nothing, _) => "nothing there yet".into(),
        (There::File, _) => {
            let f = read(run, &path, PREVIEW_MAX)?;
            if let (FileChange::Write { .. }, Some(old)) = (&c, &f.text) {
                if let Some(new) = c.content().and_then(|b| String::from_utf8(b).ok()) {
                    if !f.truncated {
                        diff = Some(unified_diff(old, &new, &path));
                    }
                }
            }
            format!("a {} {}file", size_label(f.size as usize), if f.binary { "binary " } else { "" })
        }
        (There::Folder, _) => {
            let l = list(run, &path)?;
            format!("a folder of {} items", l.truncated_from.unwrap_or(l.entries.len()))
        }
        (There::Link(t), _) => format!("a link to {t}"),
        (There::Device, _) => "a device node".into(),
        (There::Special, _) => "a socket or pipe".into(),
    };
    if diff.is_none() && there == There::Nothing {
        if let Some(new) = c.content().and_then(|b| String::from_utf8(b).ok()).filter(|t| t.len() <= PREVIEW_MAX) {
            diff = Some(unified_diff("", &new, &path));
        }
    }
    Ok(Preview { path, now, diff })
}

pub mod command;

#[cfg(test)]
mod tests;
