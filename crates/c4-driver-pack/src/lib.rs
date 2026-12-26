//! Packs a Control4 driver folder into a `.c4z`.
//!
//! A `.c4z` is a zip with `driver.xml` at its root, next to the Lua and the rest of the driver's
//! files. This writes that zip, unencrypted, from a folder: every file except the ones the
//! ignore list leaves out (built-in defaults plus a `.c4zignore` in gitignore syntax), with the
//! packed `driver.xml` given a new `<modified>` date and, if asked, a new `<version>`. The source
//! folder is never changed.
//!
//! It is for folders with no build of their own (a driver repository that ships plain source).
//! A project with its own build (a Makefile with a `package` target) builds itself. Encrypted
//! drivers are out of scope: this never encrypts and never calls any other packager.

use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};

use ignore::gitignore::{Gitignore, GitignoreBuilder};

/// Left out of every package: version control, editor and OS clutter, build output, earlier
/// packages, and openComposer's own test file.
pub const DEFAULT_IGNORES: &[&str] = &[
    ".git/",
    ".github/",
    ".gitignore",
    ".gitattributes",
    ".gitmodules",
    ".vscode/",
    ".idea/",
    ".venv/",
    "node_modules/",
    "build/",
    "dist/",
    ".DS_Store",
    "Thumbs.db",
    "*.swp",
    "*.c4z",
    ".c4zignore",
    "opencomposer-tests.json",
];

/// The ignore file a folder can add, one gitignore pattern per line.
pub const IGNORE_FILE: &str = ".c4zignore";

#[derive(Debug, thiserror::Error)]
pub enum PackError {
    #[error("{0} has no driver.xml at its top level; a .c4z needs one at its root")]
    NoDriverXml(PathBuf),
    #[error("driver.xml isn't valid XML ({0}); fix it before packing")]
    BadXml(String),
    #[error("couldn't read {path}: {source}")]
    Read {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("couldn't write the package: {0}")]
    Zip(#[from] zip::result::ZipError),
    #[error("couldn't write the package: {0}")]
    Io(#[from] std::io::Error),
    #[error("the ignore list has a bad pattern: {0}")]
    Ignore(#[from] ignore::Error),
}

/// What to stamp into the packed `driver.xml`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Version {
    /// Keep the folder's version.
    #[default]
    Keep,
    /// One more than the folder's version (a whole number), so a controller sees it as newer.
    Bump,
    /// This version.
    Set(String),
}

#[derive(Clone, Debug, Default)]
pub struct Options {
    pub version: Version,
    /// The `<modified>` date, already formatted (see [`modified_stamp`]). `None` keeps the
    /// folder's.
    pub modified: Option<String>,
    /// More patterns to leave out, in gitignore syntax.
    pub ignore: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct Packed {
    pub bytes: Vec<u8>,
    /// Paths inside the package, `/`-separated, `driver.xml` first.
    pub files: Vec<String>,
    /// The packed driver's `<version>`, if it has one.
    pub version: Option<String>,
}

/// `<modified>` as drivers write it: `MM/DD/YYYY h:mm AM`.
pub fn modified_stamp(at: chrono::NaiveDateTime) -> String {
    at.format("%m/%d/%Y %-I:%M %p").to_string()
}

/// The top-level `<version>` of a driver.xml.
pub fn version_of(xml: &str) -> Option<String> {
    let doc = roxmltree::Document::parse(xml).ok()?;
    let root = doc.root_element();
    root.children()
        .find(|n| n.has_tag_name("version"))
        .and_then(|n| n.text())
        .map(|t| t.trim().to_string())
}

/// `xml` with its top-level `<version>` and `<modified>` replaced (added when missing). The rest
/// of the text, layout included, is left as it was.
pub fn stamp(xml: &str, version: &Version, modified: Option<&str>) -> Result<String, PackError> {
    let doc = roxmltree::Document::parse(xml).map_err(|e| PackError::BadXml(e.to_string()))?;
    let root = doc.root_element();
    let new_version = match version {
        Version::Keep => None,
        Version::Set(v) => Some(v.trim().to_string()),
        Version::Bump => {
            let now = version_of(xml)
                .and_then(|v| v.parse::<u64>().ok())
                .unwrap_or(0);
            Some((now + 1).to_string())
        }
    };
    // Edits as (range, replacement), applied from the end so earlier ranges stay valid.
    let mut edits: Vec<(std::ops::Range<usize>, String)> = Vec::new();
    // Where a missing element goes: just inside the root, before its first child.
    let insert_at = root
        .first_child()
        .map(|c| c.range().start)
        .unwrap_or_else(|| root.range().end);
    for (tag, value) in [
        ("version", new_version),
        ("modified", modified.map(str::to_string)),
    ] {
        let Some(value) = value else { continue };
        let text = format!("<{tag}>{}</{tag}>", escape(&value));
        match root.children().find(|n| n.has_tag_name(tag)) {
            Some(n) => edits.push((n.range(), text)),
            None => edits.push((insert_at..insert_at, text)),
        }
    }
    edits.sort_by_key(|(r, _)| std::cmp::Reverse(r.start));
    let mut out = xml.to_string();
    for (r, text) in edits {
        out.replace_range(r, &text);
    }
    Ok(out)
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn defaults(dir: &Path, extra: &[String]) -> Result<Gitignore, PackError> {
    let mut b = GitignoreBuilder::new(dir);
    for p in DEFAULT_IGNORES
        .iter()
        .map(|s| s.to_string())
        .chain(extra.iter().cloned())
    {
        b.add_line(None, &p)?;
    }
    Ok(b.build()?)
}

/// The files that would go into the package, relative and `/`-separated, sorted, `driver.xml`
/// first.
pub fn files(dir: &Path, extra_ignores: &[String]) -> Result<Vec<String>, PackError> {
    if !dir.join("driver.xml").is_file() {
        return Err(PackError::NoDriverXml(dir.to_path_buf()));
    }
    let skip = defaults(dir, extra_ignores)?;
    let root = dir.to_path_buf();
    let walk = ignore::WalkBuilder::new(dir)
        .standard_filters(false)
        .hidden(false)
        .parents(false)
        .follow_links(false)
        .add_custom_ignore_filename(IGNORE_FILE)
        .filter_entry(move |e| {
            let is_dir = e.file_type().is_some_and(|t| t.is_dir());
            e.path() == root
                || !skip
                    .matched_path_or_any_parents(e.path(), is_dir)
                    .is_ignore()
        })
        .build();
    let mut out = Vec::new();
    for entry in walk {
        let entry = entry?;
        if !entry.file_type().is_some_and(|t| t.is_file()) {
            continue;
        }
        let rel = entry.path().strip_prefix(dir).unwrap_or(entry.path());
        let name = rel
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join("/");
        out.push(name);
    }
    out.sort_by(|a, b| {
        (a != "driver.xml")
            .cmp(&(b != "driver.xml"))
            .then_with(|| a.cmp(b))
    });
    Ok(out)
}

/// Pack `dir` into a `.c4z` in memory.
pub fn pack(dir: &Path, opts: &Options) -> Result<Packed, PackError> {
    let names = files(dir, &opts.ignore)?;
    let read = |name: &str| {
        let path = dir.join(name);
        std::fs::read(&path).map_err(|source| PackError::Read { path, source })
    };
    let xml_raw = read("driver.xml")?;
    let xml = String::from_utf8_lossy(&xml_raw);
    // A byte-order mark would come back at the top of the stamped file; keep it off.
    let xml = xml.trim_start_matches('\u{feff}');
    let stamped = stamp(xml, &opts.version, opts.modified.as_deref())?;
    let version = version_of(&stamped);
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let deflated = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for name in &names {
        z.start_file(name.as_str(), deflated)?;
        if name == "driver.xml" {
            z.write_all(stamped.as_bytes())?;
        } else {
            z.write_all(&read(name)?)?;
        }
    }
    let bytes = z.finish()?.into_inner();
    Ok(Packed {
        bytes,
        files: names,
        version,
    })
}

/// Pack `dir` and write the package to `out`.
pub fn pack_to(dir: &Path, out: &Path, opts: &Options) -> Result<Packed, PackError> {
    let p = pack(dir, opts)?;
    if let Some(parent) = out.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(out, &p.bytes)?;
    Ok(p)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    const XML: &str = "<devicedata>\n  <name>Test</name>\n  <created>01/02/2026 9:00 AM</created>\n  <modified>01/02/2026 9:00 AM</modified>\n  <version>7</version>\n  <config><version>keep me</version></config>\n</devicedata>\n";

    fn folder() -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        let w = |p: &str, s: &str| {
            let path = d.path().join(p);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, s).unwrap();
        };
        w("driver.xml", XML);
        w("driver.lua", "print('hi')");
        w("www/documentation.html", "<p>docs</p>");
        w("www/icons/device_sm.png", "png");
        w(".git/HEAD", "ref");
        w("old.c4z", "zip");
        w("opencomposer-tests.json", "{}");
        w("notes/private.txt", "secret");
        w(".c4zignore", "notes/\n");
        d
    }

    fn entries(bytes: &[u8]) -> Vec<(String, String)> {
        let mut z = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
        (0..z.len())
            .map(|i| {
                let mut f = z.by_index(i).unwrap();
                let mut s = String::new();
                f.read_to_string(&mut s).unwrap();
                (f.name().unwrap().into_owned(), s)
            })
            .collect()
    }

    #[test]
    fn layout_has_driver_xml_at_the_root_and_honours_ignores() {
        let d = folder();
        let p = pack(d.path(), &Options::default()).unwrap();
        let names: Vec<String> = entries(&p.bytes).into_iter().map(|(n, _)| n).collect();
        assert_eq!(
            names,
            [
                "driver.xml",
                "driver.lua",
                "www/documentation.html",
                "www/icons/device_sm.png"
            ]
        );
        assert_eq!(p.files, names);
    }

    #[test]
    fn extra_ignores_apply() {
        let d = folder();
        let p = pack(
            d.path(),
            &Options {
                ignore: vec!["www/icons/".into()],
                ..Default::default()
            },
        )
        .unwrap();
        assert!(
            !p.files.iter().any(|f| f.starts_with("www/icons")),
            "{:?}",
            p.files
        );
    }

    #[test]
    fn missing_driver_xml_is_refused() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("driver.lua"), "").unwrap();
        assert!(matches!(
            pack(d.path(), &Options::default()),
            Err(PackError::NoDriverXml(_))
        ));
    }

    #[test]
    fn stamps_version_and_modified_in_the_packed_copy_only() {
        let d = folder();
        let opts = Options {
            version: Version::Bump,
            modified: Some("12/25/2026 3:04 PM".into()),
            ..Default::default()
        };
        let p = pack(d.path(), &opts).unwrap();
        let xml = &entries(&p.bytes)[0].1;
        assert!(xml.contains("<version>8</version>"), "{xml}");
        assert!(
            xml.contains("<modified>12/25/2026 3:04 PM</modified>"),
            "{xml}"
        );
        // The nested <version> and <created> are untouched, and so is the folder.
        assert!(
            xml.contains("<config><version>keep me</version></config>"),
            "{xml}"
        );
        assert!(
            xml.contains("<created>01/02/2026 9:00 AM</created>"),
            "{xml}"
        );
        assert_eq!(p.version.as_deref(), Some("8"));
        assert_eq!(
            std::fs::read_to_string(d.path().join("driver.xml")).unwrap(),
            XML
        );
    }

    #[test]
    fn stamp_sets_keeps_and_adds() {
        let set = stamp(XML, &Version::Set("42".into()), None).unwrap();
        assert!(
            set.contains("<version>42</version>")
                && set.contains("<modified>01/02/2026 9:00 AM</modified>")
        );
        assert_eq!(stamp(XML, &Version::Keep, None).unwrap(), XML);
        let bare = "<devicedata><name>X</name></devicedata>";
        let added = stamp(bare, &Version::Bump, Some("01/01/2027 12:00 AM")).unwrap();
        assert_eq!(version_of(&added).as_deref(), Some("1"));
        assert!(
            added.contains("<modified>01/01/2027 12:00 AM</modified>"),
            "{added}"
        );
        assert!(roxmltree::Document::parse(&added).is_ok());
        assert!(matches!(
            stamp("<devicedata>", &Version::Keep, None),
            Err(PackError::BadXml(_))
        ));
    }

    #[test]
    fn modified_stamp_matches_driver_format() {
        let at = chrono::NaiveDate::from_ymd_opt(2026, 3, 7)
            .unwrap()
            .and_hms_opt(15, 4, 0)
            .unwrap();
        assert_eq!(modified_stamp(at), "03/07/2026 3:04 PM");
        let morning = chrono::NaiveDate::from_ymd_opt(2026, 12, 25)
            .unwrap()
            .and_hms_opt(9, 30, 0)
            .unwrap();
        assert_eq!(modified_stamp(morning), "12/25/2026 9:30 AM");
    }
}
