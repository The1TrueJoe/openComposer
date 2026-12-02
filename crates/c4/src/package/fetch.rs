//! Fetching a management package for a requested OS version into a local cache.
//!
//! WHAT THIS IS. The interface and on-disk cache layout for *obtaining* a package when the owner
//! doesn't already have one on disk, so [`super::MgmtPackage::load`] has a directory to read. The
//! download backend is pluggable behind [`PackageSource`]; the cache layout and the
//! "already cached?" decision ([`fetch_package`]) are here and fully testable without a network.
//!
//! WHAT THIS IS NOT. It does not itself speak to any controller, decrypt anything, or ship any
//! Control4 file. It only places a fetched package under a cache directory.
//!
//! GARY BACKEND (pending). The real source is the "Gary" tool, which can download a management
//! package for an arbitrary OS version (the newer v9.3 targets OS 4.3). How it authenticates and
//! where it pulls the set from is being reverse-engineered in a sibling effort; until that lands,
//! [`GarySource`] returns [`FetchError::Unimplemented`] (never a panic) so callers degrade to
//! "load a package the owner supplied by hand". When the mechanism arrives, implement
//! `GarySource::fetch` and nothing else here changes.

use std::path::{Path, PathBuf};

#[derive(Debug, thiserror::Error)]
pub enum FetchError {
    #[error("couldn't prepare the package cache at {path}: {source}")]
    Io { path: PathBuf, source: std::io::Error },
    #[error("fetching management packages via {backend} isn't implemented yet: {detail}")]
    Unimplemented { backend: &'static str, detail: String },
    #[error("{backend} couldn't fetch the {version} package: {detail}")]
    Backend { backend: &'static str, version: String, detail: String },
}

/// A place a management package can be fetched from. One implementation downloads via Gary; a
/// test can supply its own. `fetch` must leave a loadable package directory at `dest` (the
/// version's cache dir) and return it.
pub trait PackageSource {
    /// A short name for the backend, used in errors and diagnostics.
    fn name(&self) -> &'static str;
    /// Fetch the package for `version` into the already-created directory `dest`, returning the
    /// directory to hand to [`super::MgmtPackage::load`] (normally `dest` itself).
    fn fetch(&self, version: &str, dest: &Path) -> Result<PathBuf, FetchError>;
}

/// The cache directory for a given version under `cache_root`: `<cache_root>/<version>`.
///
/// The version string is sanitised to a single path component so a crafted version can't escape
/// the cache root (no separators, no `..`); anything unusual becomes `_`.
pub fn cache_dir_for(cache_root: &Path, version: &str) -> PathBuf {
    cache_root.join(sanitize_version(version))
}

/// Ensure the package for `version` is available locally, returning its directory.
///
/// If the version's cache dir already holds a package, returns it without touching `source` —
/// so repeated loads, and offline use, don't re-fetch. Otherwise creates the dir and delegates
/// to `source`. The caller then [`super::MgmtPackage::load`]s the returned path.
pub fn fetch_package(source: &dyn PackageSource, version: &str, cache_root: &Path) -> Result<PathBuf, FetchError> {
    let dir = cache_dir_for(cache_root, version);
    if is_populated(&dir) {
        return Ok(dir);
    }
    std::fs::create_dir_all(&dir).map_err(|source| FetchError::Io { path: dir.clone(), source })?;
    source.fetch(version, &dir)
}

/// Whether a cache dir already holds a usable package: it exists and contains at least one
/// declarative driver file (directly or nested). Cheap and side-effect free; a half-written dir
/// with no driver files reads as not-populated and is re-fetched.
pub fn is_populated(dir: &Path) -> bool {
    fn has_driver(dir: &Path, depth: usize) -> bool {
        let Ok(rd) = std::fs::read_dir(dir) else { return false };
        for entry in rd.flatten() {
            let path = entry.path();
            match entry.file_type() {
                Ok(ft) if ft.is_file() => {
                    if matches!(path.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()).as_deref(), Some("c4i") | Some("c4z")) {
                        return true;
                    }
                }
                Ok(ft) if ft.is_dir() && depth > 0 => {
                    if has_driver(&path, depth - 1) {
                        return true;
                    }
                }
                _ => {}
            }
        }
        false
    }
    dir.is_dir() && has_driver(dir, 4)
}

fn sanitize_version(version: &str) -> String {
    // Keep only characters a version uses; everything else (notably path separators) becomes `_`,
    // so the result is a single path component that can't escape the cache root.
    let mut cleaned: String = version
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_' { c } else { '_' })
        .collect();
    // Collapse any run of dots: a bare `.`/`..` component (or one left after stripping separators)
    // must never read as "this dir"/"parent dir".
    while cleaned.contains("..") {
        cleaned = cleaned.replace("..", "_");
    }
    match cleaned.trim_matches('.') {
        "" => "_".to_string(),
        trimmed => trimmed.to_string(),
    }
}

/// The Gary backend. Fetches a management package for any OS version via the Gary tool. The
/// download mechanism (auth + source) is pending reverse-engineering; see the module header.
#[derive(Clone, Debug, Default)]
pub struct GarySource {
    /// How to reach the controller/service Gary pulls from (host, credentials handle, …). Left
    /// opaque until the mechanism is known; carried here so the public shape is stable.
    pub target: Option<String>,
}

impl PackageSource for GarySource {
    fn name(&self) -> &'static str {
        "Gary"
    }

    fn fetch(&self, version: &str, _dest: &Path) -> Result<PathBuf, FetchError> {
        // ponytail: the Gary download path isn't implemented — the mechanism (how newer Gary
        // authenticates and where it pulls each OS version's set from) is being reverse-engineered
        // separately. Upgrade path: implement this to download into `_dest` and return it. Until
        // then callers fall back to a package the owner supplied by hand.
        Err(FetchError::Unimplemented {
            backend: "Gary",
            detail: format!("the download mechanism for version {version} is still being reverse-engineered"),
        })
    }
}

#[cfg(test)]
mod tests;
