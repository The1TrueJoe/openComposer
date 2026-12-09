//! Fetcher tests. The resolution/verification/cache logic is pure and tested offline; the one
//! test that actually downloads from Control4 is gated on `C4_FETCH_LIVE` (and needs innoextract),
//! like the repo's live tests.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;

// ---- Pure resolution/verification (offline) --------------------------------------------------

#[test]
fn builds_the_direct_download_url() {
    assert_eq!(
        package_exe_url("4.3.0.766043"),
        "https://update2.control4.com/release/4.3.0.766043-res+Composer/win/Drivers-4.3.0.766043-res.exe"
    );
    // A version already carrying -res isn't doubled.
    assert_eq!(package_exe_url("4.0.0.757714"), package_exe_url("4.0.0.757714-res"));
}

#[test]
fn picks_the_drivers_package_not_its_siblings() {
    assert!(is_driver_package("Drivers-4.3.0.766043-res"));
    assert!(!is_driver_package("ComposerPro-4.3.0.766043-res"));
    assert!(!is_driver_package("ComposerHE-4.3.0.766043-res"));
}

#[test]
fn forces_https() {
    assert_eq!(https_url("http://update2.control4.com/x"), "https://update2.control4.com/x");
    assert_eq!(https_url("https://update2.control4.com/x"), "https://update2.control4.com/x");
}

#[test]
fn md5_check_matches_known_vector_and_rejects_mismatch() {
    // MD5("abc") = 900150983cd24fb0d6963f7d28e17f72
    assert!(verify_md5("p", b"abc", "900150983cd24fb0d6963f7d28e17f72").is_ok());
    assert!(verify_md5("p", b"abc", "900150983CD24FB0D6963F7D28E17F72").is_ok()); // case-insensitive
    assert!(verify_md5("p", b"abc", "").is_ok()); // no checksum provided → pass
    let err = verify_md5("p", b"abc", "deadbeef").unwrap_err();
    assert!(matches!(err, FetchError::Checksum { .. }));
}

#[test]
fn parses_catalog_and_selects_the_management_set() {
    // A GetPackagesByVersion answer for 4.3.0.766043-res+Composer, plus a sibling.
    let xml = r#"<?xml version="1.0"?>
      <soap:Envelope xmlns:soap="http://schemas.xmlsoap.org/soap/envelope/">
        <soap:Body><GetPackagesByVersionResponse xmlns="http://services.control4.com/updates/v2_0/">
          <GetPackagesByVersionResult>
            <Package><Name>ComposerPro-4.3.0.766043-res.exe</Name><Url>http://update2.control4.com/release/x/ComposerPro.exe</Url><Size>200000000</Size><Checksum>aaaa</Checksum></Package>
            <Package><Name>Drivers-4.3.0.766043-res.exe</Name><Url>http://update2.control4.com/release/4.3.0.766043-res+Composer/win/Drivers-4.3.0.766043-res.exe</Url><Size>117007648</Size><Checksum>f3910be55a63b9fa239ac0aaf0c6d43a</Checksum></Package>
          </GetPackagesByVersionResult>
        </GetPackagesByVersionResponse></soap:Body></soap:Envelope>"#;
    let pkgs = c4::updates::parse_packages("GetPackagesByVersion", xml).unwrap();
    assert_eq!(pkgs.len(), 2);
    let set = driver_package(&pkgs).expect("the Drivers- entry");
    assert_eq!(set.name, "Drivers-4.3.0.766043-res.exe");
    assert_eq!(set.checksum, "f3910be55a63b9fa239ac0aaf0c6d43a");
    assert_eq!(set.size, 117_007_648);
    assert_eq!(set.url, package_exe_url("4.3.0.766043"));
}

#[test]
fn composer_release_name_for_a_version() {
    assert_eq!(composer_release_name("4.3.0.766043"), "4.3.0.766043-res+Composer");
    assert_eq!(composer_release_name("4.3.0.766043-res"), "4.3.0.766043-res+Composer");
    assert_eq!(composer_release_name("4.3.0.766043-res+Composer"), "4.3.0.766043-res+Composer");
}

// ---- Cache layout (offline) ------------------------------------------------------------------

#[test]
fn cache_dir_is_root_plus_version() {
    assert_eq!(cache_dir_for(Path::new("/cache"), "3.3.3"), PathBuf::from("/cache/3.3.3"));
    assert_eq!(cache_dir_for(Path::new("/cache"), "4.3.0.766043"), PathBuf::from("/cache/4.3.0.766043"));
}

#[test]
fn cache_dir_cannot_escape_root() {
    let root = Path::new("/cache");
    let dir = cache_dir_for(root, "../../etc/4.3");
    assert_eq!(dir.parent(), Some(root), "sanitised version must be a direct child of the cache root");
    assert!(!dir.to_string_lossy().contains(".."));
    assert_eq!(cache_dir_for(root, ".."), PathBuf::from("/cache/_"));
    assert_eq!(cache_dir_for(root, ""), PathBuf::from("/cache/_"));
}

#[test]
fn populated_only_when_a_driver_file_is_present() {
    let scratch = Scratch::new("pop");
    let dir = scratch.path().join("3.3.3");
    assert!(!is_populated(&dir));
    std::fs::create_dir_all(dir.join("Drivers/Virtual")).unwrap();
    assert!(!is_populated(&dir));
    std::fs::write(dir.join("Drivers/Virtual/light_v2.c4i"), b"<devicedata/>").unwrap();
    assert!(is_populated(&dir));
}

// ---- fetch_package cache behaviour, with a fake source (no network) ---------------------------

struct NeverSource;
impl PackageSource for NeverSource {
    fn name(&self) -> &'static str {
        "never"
    }
    async fn fetch(&self, _v: &str, _dest: &Path) -> Result<PathBuf, FetchError> {
        panic!("fetch_package hit the source when the package was already cached");
    }
}

struct CountingSource(AtomicUsize);
impl PackageSource for CountingSource {
    fn name(&self) -> &'static str {
        "counting"
    }
    async fn fetch(&self, _v: &str, dest: &Path) -> Result<PathBuf, FetchError> {
        self.0.fetch_add(1, Ordering::Relaxed);
        std::fs::write(dest.join("marker.c4i"), b"<devicedata/>").unwrap();
        Ok(dest.to_path_buf())
    }
}

#[tokio::test]
async fn fetch_uses_cache_and_skips_source_when_present() {
    let scratch = Scratch::new("hit");
    let cached = cache_dir_for(scratch.path(), "3.3.3");
    std::fs::create_dir_all(&cached).unwrap();
    std::fs::write(cached.join("light_v2.c4i"), b"<devicedata/>").unwrap();

    let got = fetch_package(&NeverSource, "3.3.3", scratch.path()).await.unwrap();
    assert_eq!(got, cached);
}

#[tokio::test]
async fn fetch_calls_source_on_miss_then_caches() {
    let scratch = Scratch::new("miss");
    let source = CountingSource(AtomicUsize::new(0));

    let dir = fetch_package(&source, "3.3.3", scratch.path()).await.unwrap();
    assert_eq!(dir, cache_dir_for(scratch.path(), "3.3.3"));
    assert_eq!(source.0.load(Ordering::Relaxed), 1);

    let again = fetch_package(&source, "3.3.3", scratch.path()).await.unwrap();
    assert_eq!(again, dir);
    assert_eq!(source.0.load(Ordering::Relaxed), 1, "second fetch comes from cache");
}

// ---- Gated live download (network + innoextract) ---------------------------------------------

#[tokio::test]
async fn live_download_and_extract() {
    // Opt-in: set C4_FETCH_LIVE=<version> (e.g. 4.3.0.766043). Skips otherwise, and skips with a
    // clear note if innoextract isn't installed.
    let Some(version) = std::env::var("C4_FETCH_LIVE").ok().filter(|v| !v.is_empty()) else {
        eprintln!("C4_FETCH_LIVE unset; skipping live download test");
        return;
    };
    let scratch = Scratch::new("live");
    let source = Control4UpdatesSource::default();
    match fetch_package(&source, &version, scratch.path()).await {
        Ok(dir) => {
            let pkg = crate::MgmtPackage::load(&dir).expect("load fetched package");
            assert!(!pkg.proxies.is_empty(), "fetched package had no proxy definitions");
        }
        Err(FetchError::Innoextract(why)) => eprintln!("skipping live test: innoextract unavailable ({why})"),
        Err(e) => panic!("live fetch failed: {e}"),
    }
}

// ---- helpers ---------------------------------------------------------------------------------

struct Scratch(PathBuf);
impl Scratch {
    fn new(tag: &str) -> Self {
        static N: AtomicUsize = AtomicUsize::new(0);
        let p = std::env::temp_dir().join(format!("oc-fetch-{tag}-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir_all(&p).unwrap();
        Scratch(p)
    }
    fn path(&self) -> &Path {
        &self.0
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
