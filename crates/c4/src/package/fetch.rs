//! Fetching a management package for a requested OS version into a local cache.
//!
//! WHAT THIS IS. The interface, cache layout, and backend for *obtaining* a package when the
//! owner doesn't already have one on disk, so [`super::MgmtPackage::load`] has a directory to
//! read. The source is pluggable behind [`PackageSource`]; the real backend
//! ([`Control4UpdatesSource`]) downloads from Control4's public update service and extracts it.
//!
//! WHAT THIS IS NOT. It does not run the downloaded installer, speak to a controller, or sign in.
//! The whole path is anonymous HTTP + a declarative-manifest extraction.
//!
//! HOW THE DOWNLOAD WORKS (this is the "Gary fetcher" of the task — the real mechanism turned out
//! to be Control4's own anonymous update service, not the jailbreak tool). For an OS version
//! `major.minor.patch.build`:
//!   1. The management set is published next to the Composer installers at a fixed URL,
//!      `https://update2.control4.com/release/<ver>-res+Composer/win/Drivers-<ver>-res.exe`
//!      (the `Drivers-` sibling of the `ComposerPro-*`/`ComposerHE-*` packages). It can also be
//!      resolved from the `Updates2x` SOAP catalog, which additionally returns an MD5 `Checksum`.
//!   2. GET it anonymously and, when a checksum is known, verify MD5.
//!   3. The file is a **Windows Inno Setup `.exe`** wrapping the controller-side
//!      `Agents/Director/Drivers` tree. To stay cross-platform we **never execute it**: we extract
//!      it with `innoextract` (mac/linux/win) and hand the extracted tree to the loader, which
//!      finds the declarative `.c4i`/`.c4z` manifests wherever they land.
//!
//! Network and `innoextract` are only touched by [`Control4UpdatesSource::fetch`]; everything a
//! unit test needs (URL building, the `Drivers-` name filter, MD5 verification, SOAP parsing,
//! cache layout) is a pure function tested offline.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Control4's update-catalog SOAP endpoint, and the beta fallback.
pub const UPDATES_ENDPOINT: &str = "https://services.control4.com/Updates2x/v2_0/Updates.asmx";
pub const UPDATES_ENDPOINT_BETA: &str = "https://services.control4.com/Updates2x-external/v2_0/Updates.asmx";
/// Where the package files themselves are served (same host as the Composer installers).
pub const UPDATE_FILES_HOST: &str = "https://update2.control4.com";

#[derive(Debug, thiserror::Error)]
pub enum FetchError {
    #[error("couldn't prepare the package cache at {path}: {source}")]
    Io { path: PathBuf, source: std::io::Error },
    #[error("couldn't download {url}: {source}")]
    Http { url: String, source: reqwest::Error },
    #[error("downloading {url} returned HTTP {status}")]
    Status { url: String, status: u16 },
    #[error("{name} downloaded but its MD5 doesn't match the catalog ({got} ≠ {want}); not using it")]
    Checksum { name: String, got: String, want: String },
    #[error("the update catalog listed no `Drivers-` package for version {version}")]
    NoDriverPackage { version: String },
    #[error("couldn't read the update catalog: {0}")]
    Catalog(String),
    #[error("innoextract is required to unpack the management package but {0}. Install it (e.g. `brew install innoextract` / `apt install innoextract`) and retry.")]
    Innoextract(String),
}

/// A place a management package can be fetched from. The real one downloads from Control4; a test
/// supplies its own. `fetch` must leave a loadable package directory at `dest` and return it.
///
/// `fetch` is async to fit the rest of the crate's reqwest usage; it also runs a subprocess
/// (`innoextract`), so a caller on an async runtime should drive it on a task that may block.
#[allow(async_fn_in_trait)]
pub trait PackageSource {
    /// A short name for the backend, used in diagnostics.
    fn name(&self) -> &'static str;
    /// Fetch the package for `version` into the already-created directory `dest`, returning the
    /// directory to hand to [`super::MgmtPackage::load`] (normally `dest` itself).
    async fn fetch(&self, version: &str, dest: &Path) -> Result<PathBuf, FetchError>;
}

/// The cache directory for a version under `cache_root`: `<cache_root>/<version>`. The version is
/// sanitised to a single path component so a crafted value can't escape the cache root.
pub fn cache_dir_for(cache_root: &Path, version: &str) -> PathBuf {
    cache_root.join(sanitize_version(version))
}

/// Ensure the package for `version` is available locally, returning its directory. A populated
/// cache dir short-circuits the source (so repeated loads and offline use don't re-fetch).
pub async fn fetch_package<S: PackageSource>(source: &S, version: &str, cache_root: &Path) -> Result<PathBuf, FetchError> {
    let dir = cache_dir_for(cache_root, version);
    if is_populated(&dir) {
        return Ok(dir);
    }
    std::fs::create_dir_all(&dir).map_err(|source| FetchError::Io { path: dir.clone(), source })?;
    source.fetch(version, &dir).await
}

/// Whether a cache dir already holds a usable package: it exists and contains at least one
/// declarative driver file (directly or nested).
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
    dir.is_dir() && has_driver(dir, 6)
}

// ---- Pure resolution/verification helpers (offline-testable) ---------------------------------

/// The direct download URL for a version's management set, e.g.
/// `https://update2.control4.com/release/4.3.0.766043-res+Composer/win/Drivers-4.3.0.766043-res.exe`.
/// A trailing `-res` already on `version` is not doubled.
pub fn package_exe_url(version: &str) -> String {
    let v = version.strip_suffix("-res").unwrap_or(version);
    format!("{UPDATE_FILES_HOST}/release/{v}-res+Composer/win/Drivers-{v}-res.exe")
}

/// Whether a catalog entry's `Name` is the management set (the `Drivers-` package), as opposed to
/// its `ComposerPro-*`/`ComposerHE-*` siblings.
pub fn is_driver_package(name: &str) -> bool {
    name.starts_with("Drivers-")
}

/// Force a package URL to HTTPS (the catalog sometimes returns `http`).
pub fn https_url(url: &str) -> String {
    match url.strip_prefix("http://") {
        Some(rest) => format!("https://{rest}"),
        None => url.to_string(),
    }
}

/// Verify downloaded bytes against an expected MD5 (hex, case-insensitive). An empty expected
/// checksum means "not provided" and passes.
pub fn verify_md5(name: &str, bytes: &[u8], expected_hex: &str) -> Result<(), FetchError> {
    let want = expected_hex.trim().to_ascii_lowercase();
    if want.is_empty() {
        return Ok(());
    }
    use md5::Digest;
    let got = hex::encode(md5::Md5::digest(bytes));
    if got != want {
        return Err(FetchError::Checksum { name: name.to_string(), got, want });
    }
    Ok(())
}

/// One package in the update catalog.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct PackageEntry {
    pub name: String,
    pub url: String,
    pub size: Option<u64>,
    /// MD5, hex. Empty when the catalog didn't give one.
    pub checksum: String,
}

/// The SOAP body for `GetPackagesByVersion(version)` against the `Updates2x` service. The exact
/// request shape isn't verified live (optiplex blackholes `services.control4.com`), so the direct
/// URL in [`package_exe_url`] is the primary path; this is here for callers that resolve through
/// the catalog to obtain a `Checksum`.
pub fn packages_by_version_body(version: &str) -> String {
    format!(
        concat!(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?>",
            "<soap:Envelope xmlns:soap=\"http://schemas.xmlsoap.org/soap/envelope/\">",
            "<soap:Body><GetPackagesByVersion xmlns=\"http://services.control4.com/\">",
            "<version>{}</version>",
            "</GetPackagesByVersion></soap:Body></soap:Envelope>"
        ),
        xml_escape(version)
    )
}

/// Parse a `GetPackagesByVersion` SOAP response into its packages. Tolerant of namespaces: it
/// keys on local element names (`Package`, `Name`, `Url`, `Size`, `Checksum`).
pub fn parse_packages(xml: &str) -> Vec<PackageEntry> {
    let Ok(doc) = roxmltree::Document::parse(xml) else { return Vec::new() };
    let field = |n: roxmltree::Node, tag: &str| {
        n.children()
            .find(|c| c.has_tag_name(tag) || c.tag_name().name() == tag)
            .and_then(|c| c.text())
            .unwrap_or_default()
            .trim()
            .to_string()
    };
    doc.descendants()
        .filter(|n| n.tag_name().name() == "Package")
        .map(|n| PackageEntry {
            name: field(n, "Name"),
            url: field(n, "Url"),
            size: field(n, "Size").parse().ok(),
            checksum: field(n, "Checksum"),
        })
        .collect()
}

/// Pick the management-set entry (the `Drivers-` package) from a catalog listing.
pub fn driver_package(entries: &[PackageEntry]) -> Option<&PackageEntry> {
    entries.iter().find(|e| is_driver_package(&e.name))
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn sanitize_version(version: &str) -> String {
    let mut cleaned: String = version
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_' { c } else { '_' })
        .collect();
    while cleaned.contains("..") {
        cleaned = cleaned.replace("..", "_");
    }
    match cleaned.trim_matches('.') {
        "" => "_".to_string(),
        trimmed => trimmed.to_string(),
    }
}

// ---- The real backend ------------------------------------------------------------------------

/// Downloads a management package from Control4's anonymous update service and extracts it with
/// `innoextract`. Anonymous throughout — no account, token, or cookie.
#[derive(Clone, Debug, Default)]
pub struct Control4UpdatesSource {
    /// Resolve the download URL (and MD5) through the SOAP catalog first, falling back to the
    /// direct URL pattern. Off by default: the direct pattern is the verified path, and the
    /// catalog request shape is not yet confirmed live.
    pub use_catalog: bool,
}

impl PackageSource for Control4UpdatesSource {
    fn name(&self) -> &'static str {
        "control4-updates"
    }

    async fn fetch(&self, version: &str, dest: &Path) -> Result<PathBuf, FetchError> {
        // innoextract is required before we spend a ~117 MB download — fail early if it's missing.
        ensure_innoextract()?;

        let http = reqwest::Client::builder()
            .user_agent(crate::soap::USER_AGENT)
            .build()
            .map_err(|source| FetchError::Http { url: UPDATE_FILES_HOST.into(), source })?;

        // Resolve the URL (and a checksum, if the catalog gave one).
        let (url, checksum) = if self.use_catalog {
            match self.resolve_from_catalog(&http, version).await {
                Ok(entry) => (https_url(&entry.url), entry.checksum),
                // The direct pattern is reliable; fall back to it rather than fail on the catalog.
                Err(_) => (package_exe_url(version), String::new()),
            }
        } else {
            (package_exe_url(version), String::new())
        };

        let name = url.rsplit('/').next().unwrap_or("Drivers.exe").to_string();
        let bytes = get_bytes(&http, &url).await?;
        verify_md5(&name, &bytes, &checksum)?;

        // Write the installer to a temp path under the cache dir, extract, then remove it. We
        // never run the .exe — innoextract only reads it.
        let exe_path = dest.join(&name);
        std::fs::write(&exe_path, &bytes).map_err(|source| FetchError::Io { path: exe_path.clone(), source })?;
        run_innoextract(&exe_path, dest)?;
        let _ = std::fs::remove_file(&exe_path);

        Ok(dest.to_path_buf())
    }
}

impl Control4UpdatesSource {
    async fn resolve_from_catalog(&self, http: &reqwest::Client, version: &str) -> Result<PackageEntry, FetchError> {
        let body = packages_by_version_body(version);
        let mut last = String::new();
        for endpoint in [UPDATES_ENDPOINT, UPDATES_ENDPOINT_BETA] {
            match http
                .post(endpoint)
                .header("Content-Type", "text/xml; charset=utf-8")
                .header("SOAPAction", "\"http://services.control4.com/GetPackagesByVersion\"")
                .body(body.clone())
                .send()
                .await
                .and_then(|r| r.error_for_status())
            {
                Ok(resp) => {
                    let xml = resp.text().await.map_err(|e| FetchError::Catalog(e.to_string()))?;
                    if let Some(entry) = driver_package(&parse_packages(&xml)) {
                        return Ok(entry.clone());
                    }
                    return Err(FetchError::NoDriverPackage { version: version.to_string() });
                }
                Err(e) => last = e.to_string(),
            }
        }
        Err(FetchError::Catalog(last))
    }
}

async fn get_bytes(http: &reqwest::Client, url: &str) -> Result<Vec<u8>, FetchError> {
    let resp = http.get(url).send().await.map_err(|source| FetchError::Http { url: url.into(), source })?;
    if !resp.status().is_success() {
        return Err(FetchError::Status { url: url.into(), status: resp.status().as_u16() });
    }
    Ok(resp.bytes().await.map_err(|source| FetchError::Http { url: url.into(), source })?.to_vec())
}

/// Confirm `innoextract` is on PATH.
fn ensure_innoextract() -> Result<(), FetchError> {
    match std::process::Command::new("innoextract").arg("--version").output() {
        Ok(out) if out.status.success() => Ok(()),
        Ok(_) => Err(FetchError::Innoextract("it exited with an error when probed".into())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Err(FetchError::Innoextract("it isn't on PATH".into())),
        Err(e) => Err(FetchError::Innoextract(format!("couldn't run it: {e}"))),
    }
}

/// Extract the Inno Setup installer `exe` into `dest` (never executing it).
fn run_innoextract(exe: &Path, dest: &Path) -> Result<(), FetchError> {
    let out = std::process::Command::new("innoextract")
        .arg("--extract")
        .arg("--output-dir")
        .arg(dest)
        .arg(exe)
        .output()
        .map_err(|e| FetchError::Innoextract(format!("couldn't run it: {e}")))?;
    if !out.status.success() {
        return Err(FetchError::Innoextract(format!("extraction failed: {}", String::from_utf8_lossy(&out.stderr).trim())));
    }
    Ok(())
}

#[cfg(test)]
mod tests;
