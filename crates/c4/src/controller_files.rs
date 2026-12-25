//! The parts of a full backup that aren't in the project: the media database (`mm.db`), the
//! identity database (`identity.db`) and the controller's image and announcement folders.
//!
//! Director doesn't carry these and the web API only serves wallpapers, so they are read over
//! SSH as root, with the key the takeover installed ([`crate::takeover::ssh`]). Nothing here
//! writes to the controller: it runs `find`, `stat`, `du`, `cat` and `tar -c`, nothing else.
//! Where the databases live isn't assumed: they are found by name, and the newest copy wins.
//!
//! Not here: putting these back on a controller (that needs its daemons stopped and isn't
//! done), and wallpapers, which come through the web API instead.

use std::collections::BTreeMap;
use std::io::Read;

use crate::takeover::ssh::{Ssh, SshError};

/// The databases a full backup carries, by file name; each lands at the top of the `.c4p`.
pub const DATABASES: [&str; 2] = ["mm.db", "identity.db"];

/// Folders under the controller's `/media` copied whole, under the same name in the `.c4p`.
pub const MEDIA_FOLDERS: [&str; 2] = ["images", "announcements"];

/// Where the media folders are (the web API serves wallpapers from the same place).
pub const MEDIA_ROOT: &str = "/media";

/// One database file is never bigger than this.
pub const MAX_DATABASE: usize = 256 << 20;

/// All media folders together are never bigger than this; a folder that doesn't fit is left out.
pub const MAX_MEDIA: u64 = 512 << 20;

const SQLITE_MAGIC: &[u8] = b"SQLite format 3\0";

/// What was read, and what wasn't and why.
#[derive(Debug, Default)]
pub struct Fetched {
    /// `.c4p` entry name → bytes (`mm.db`, `images/…`).
    pub files: BTreeMap<String, Vec<u8>>,
    pub notes: Vec<String>,
}

/// A path as one shell word.
pub fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

/// Lists every file named like one of [`DATABASES`] as `<mtime> <size> <path>`, skipping the
/// kernel's own filesystems and network mounts (an EA-1 mounts the other controllers' media
/// shares over CIFS, and their databases aren't this one's).
pub fn find_command() -> String {
    let names = DATABASES
        .iter()
        .map(|n| format!("-name {}", sh_quote(n)))
        .collect::<Vec<_>>()
        .join(" -o ");
    format!(
        "NET=$(awk '$3 ~ /^(cifs|smb|nfs|fuse|sshfs|9p)/ {{printf \" -o -path %s\", $2}}' /proc/mounts 2>/dev/null); \
         find / \\( -path /proc -o -path /sys -o -path /dev -o -path /run -o -path /tmp $NET \\) -prune -o -type f \\( {names} \\) -print 2>/dev/null \
         | while read -r f; do echo \"$(stat -c '%Y %s' \"$f\" 2>/dev/null || echo 0 0) $f\"; done"
    )
}

/// One `find_command` line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    pub mtime: u64,
    pub size: u64,
    pub path: String,
}

pub fn parse_hits(out: &str) -> Vec<Hit> {
    out.lines()
        .filter_map(|l| {
            let mut it = l.trim().splitn(3, ' ');
            let mtime = it.next()?.parse().ok()?;
            let size = it.next()?.parse().ok()?;
            let path = it.next()?.trim().to_string();
            path.starts_with('/').then_some(Hit { mtime, size, path })
        })
        .collect()
}

/// Copies left behind by updates or by hand, which aren't the live database.
fn looks_like_a_copy(path: &str) -> bool {
    let p = path.to_ascii_lowercase();
    [
        "backup", "bak", "/old", "orig", "restore", "/tmp", "snapshot",
    ]
    .iter()
    .any(|w| p.contains(w))
}

/// The live copy of `name` among the hits: not one that looks like a spare copy, then the
/// newest, then the biggest. Empty files don't count.
pub fn pick<'a>(hits: &'a [Hit], name: &str) -> Option<&'a Hit> {
    hits.iter()
        .filter(|h| h.size > 0 && h.path.rsplit('/').next() == Some(name))
        .max_by_key(|h| (!looks_like_a_copy(&h.path), h.mtime, h.size))
}

/// `<KB> <folder>` for each media folder that exists. The folders are symlinks on an EA-1
/// (`/media/images` → `/mnt/internal/images`), so each is named with a trailing slash.
pub fn du_command() -> String {
    let dirs = MEDIA_FOLDERS
        .iter()
        .map(|d| sh_quote(d))
        .collect::<Vec<_>>()
        .join(" ");
    let root = sh_quote(MEDIA_ROOT);
    format!(
        "for d in {dirs}; do [ -d {root}/\"$d\"/ ] && echo \"$(du -sk {root}/\"$d\"/ | cut -f1) $d\"; done; true"
    )
}

/// A tar of one media folder's contents (paths start `./`), from inside it so its symlink is
/// followed but none below it is.
pub fn tar_command(folder: &str) -> String {
    format!(
        "cd {}/{}/ && tar -cf - .",
        sh_quote(MEDIA_ROOT),
        sh_quote(folder)
    )
}

pub fn parse_du(out: &str) -> Vec<(String, u64)> {
    out.lines()
        .filter_map(|l| {
            let (kb, dir) = l.trim().split_once(' ')?;
            let dir = dir.trim();
            MEDIA_FOLDERS
                .contains(&dir)
                .then(|| (dir.to_string(), kb.parse::<u64>().unwrap_or(0) * 1024))
        })
        .collect()
}

/// A tar stream's regular files as `.c4p` entries under `folder`, keeping only plain relative
/// paths (nothing absolute, nothing climbing out).
pub fn untar(bytes: &[u8], folder: &str) -> std::io::Result<BTreeMap<String, Vec<u8>>> {
    let mut out = BTreeMap::new();
    let mut ar = tar::Archive::new(bytes);
    for entry in ar.entries()? {
        let mut e = entry?;
        if !e.header().entry_type().is_file() {
            continue;
        }
        let path = e.path()?.into_owned();
        let parts: Option<Vec<String>> = path
            .components()
            .filter(|c| !matches!(c, std::path::Component::CurDir))
            .map(|c| match c {
                std::path::Component::Normal(s) => s.to_str().map(String::from),
                _ => None,
            })
            .collect();
        let Some(parts) = parts.filter(|p| !p.is_empty()) else {
            continue;
        };
        let mut data = Vec::new();
        e.read_to_end(&mut data)?;
        out.insert(format!("{folder}/{}", parts.join("/")), data);
    }
    Ok(out)
}

/// Read the databases and media folders. Blocking (SSH); run it off the async executor.
/// A part that can't be read is noted and the rest still come back.
pub fn fetch(ssh: &Ssh) -> Result<Fetched, SshError> {
    let mut f = Fetched::default();
    // The first call proves the login; if that fails there is nothing to note, only an error.
    let hits = parse_hits(&ssh.run(&find_command(), false)?);
    for name in DATABASES {
        let Some(hit) = pick(&hits, name) else {
            f.notes.push(format!("no {name} on the controller"));
            continue;
        };
        match ssh.run_bytes(&format!("cat {}", sh_quote(&hit.path)), true, MAX_DATABASE) {
            Ok(bytes) if bytes.starts_with(SQLITE_MAGIC) => {
                f.files.insert(name.to_string(), bytes);
            }
            Ok(_) => f
                .notes
                .push(format!("{} isn't a SQLite database; left out", hit.path)),
            Err(e) => f.notes.push(format!("couldn't read {}: {e}", hit.path)),
        }
    }
    let mut room = MAX_MEDIA;
    for (dir, size) in parse_du(&ssh.run(&du_command(), false).unwrap_or_default()) {
        if size > room {
            f.notes.push(format!(
                "{MEDIA_ROOT}/{dir} is {} MB, more than a backup takes; left out",
                size >> 20
            ));
            continue;
        }
        // tar adds headers and padding to what du counted.
        match ssh.run_bytes(&tar_command(&dir), true, (size + (16 << 20)) as usize) {
            Ok(bytes) => match untar(&bytes, &dir) {
                Ok(files) => {
                    room = room.saturating_sub(files.values().map(|b| b.len() as u64).sum());
                    f.files.extend(files);
                }
                Err(e) => f
                    .notes
                    .push(format!("couldn't unpack {MEDIA_ROOT}/{dir}: {e}")),
            },
            Err(e) => f
                .notes
                .push(format!("couldn't copy {MEDIA_ROOT}/{dir}: {e}")),
        }
    }
    Ok(f)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_the_live_database() {
        let hits = parse_hits(
            "1700000000 40960 /mnt/internal/c4/mm.db\n\
             1800000000 40960 /mnt/internal/backup/mm.db\n\
             1600000000 0 /etc/mm.db\n\
             1650000000 8192 /var/lib/identity.db\n\
             junk line\n",
        );
        assert_eq!(hits.len(), 4);
        // The newer one is a backup copy, so the older live one wins.
        assert_eq!(pick(&hits, "mm.db").unwrap().path, "/mnt/internal/c4/mm.db");
        assert_eq!(
            pick(&hits, "identity.db").unwrap().path,
            "/var/lib/identity.db"
        );
        assert!(pick(&parse_hits("1 0 /x/mm.db"), "mm.db").is_none());
    }

    #[test]
    fn quotes_paths_for_the_shell() {
        assert_eq!(sh_quote("/a b/it's.db"), r"'/a b/it'\''s.db'");
        assert!(find_command().contains("-name 'mm.db' -o -name 'identity.db'"));
    }

    #[test]
    fn reads_du_lines_for_known_folders_only() {
        assert_eq!(
            parse_du("12 images\n3 announcements\n9 wallpaper\n"),
            [
                ("images".to_string(), 12 * 1024),
                ("announcements".to_string(), 3 * 1024)
            ]
        );
    }

    #[test]
    fn untar_files_land_under_the_folder() {
        let mut b = tar::Builder::new(Vec::new());
        for (path, data) in [("./album/a.jpg", &b"jpg"[..]), ("./b.png", &b"png"[..])] {
            let mut h = tar::Header::new_gnu();
            h.set_size(data.len() as u64);
            h.set_mode(0o644);
            h.set_cksum();
            b.append_data(&mut h, path, data).unwrap();
        }
        let bytes = b.into_inner().unwrap();
        let files = untar(&bytes, "images").unwrap();
        assert_eq!(
            files.keys().collect::<Vec<_>>(),
            ["images/album/a.jpg", "images/b.png"]
        );
        assert_eq!(files["images/b.png"], b"png");
    }

    #[test]
    fn commands_match_what_was_run_on_a_controller() {
        // The exact text checked against an EA-1 (OS 3.3, BusyBox 1.27).
        assert_eq!(
            du_command(),
            r#"for d in 'images' 'announcements'; do [ -d '/media'/"$d"/ ] && echo "$(du -sk '/media'/"$d"/ | cut -f1) $d"; done; true"#
        );
        assert_eq!(
            tar_command("images"),
            "cd '/media'/'images'/ && tar -cf - ."
        );
        assert!(
            find_command().contains(r#"{printf " -o -path %s", $2}"#),
            "{}",
            find_command()
        );
        assert!(
            find_command()
                .contains(r"-prune -o -type f \( -name 'mm.db' -o -name 'identity.db' \) -print"),
            "{}",
            find_command()
        );
    }
}
