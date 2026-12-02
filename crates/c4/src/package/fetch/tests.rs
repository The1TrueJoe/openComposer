//! Fetcher cache-layout tests. No network: the download backend is stubbed, and the cache logic
//! is exercised with temp dirs and a fake source.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;

/// A unique scratch dir under the system temp dir, removed on drop.
struct Scratch(PathBuf);
impl Scratch {
    fn new(tag: &str) -> Self {
        static N: AtomicUsize = AtomicUsize::new(0);
        let p = std::env::temp_dir().join(format!(
            "oc-fetch-{tag}-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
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

/// A source that fails the test if it is ever asked to fetch — proves the cache short-circuit.
struct NeverSource;
impl PackageSource for NeverSource {
    fn name(&self) -> &'static str {
        "never"
    }
    fn fetch(&self, _v: &str, _dest: &Path) -> Result<PathBuf, FetchError> {
        panic!("fetch_package hit the network when the package was already cached");
    }
}

/// A source that records how many times it was called and writes a marker driver file.
struct CountingSource(AtomicUsize);
impl PackageSource for CountingSource {
    fn name(&self) -> &'static str {
        "counting"
    }
    fn fetch(&self, _v: &str, dest: &Path) -> Result<PathBuf, FetchError> {
        self.0.fetch_add(1, Ordering::Relaxed);
        std::fs::write(dest.join("marker.c4i"), b"<devicedata/>").unwrap();
        Ok(dest.to_path_buf())
    }
}

#[test]
fn cache_dir_is_root_plus_version() {
    let root = Path::new("/cache");
    assert_eq!(cache_dir_for(root, "3.3.3"), PathBuf::from("/cache/3.3.3"));
    assert_eq!(cache_dir_for(root, "4.3.0.766029"), PathBuf::from("/cache/4.3.0.766029"));
}

#[test]
fn cache_dir_cannot_escape_root() {
    let root = Path::new("/cache");
    // A version carrying separators or `..` must stay a single component under the root.
    let dir = cache_dir_for(root, "../../etc/4.3");
    assert_eq!(dir.parent(), Some(root), "sanitised version must be a direct child of the cache root");
    assert!(!dir.to_string_lossy().contains(".."));
    // An all-dots version doesn't alias the root or a parent.
    assert_eq!(cache_dir_for(root, ".."), PathBuf::from("/cache/_"));
    assert_eq!(cache_dir_for(root, ""), PathBuf::from("/cache/_"));
}

#[test]
fn populated_only_when_a_driver_file_is_present() {
    let scratch = Scratch::new("pop");
    let dir = scratch.path().join("3.3.3");
    assert!(!is_populated(&dir), "missing dir is not populated");
    std::fs::create_dir_all(dir.join("Drivers/Virtual")).unwrap();
    assert!(!is_populated(&dir), "dir with no driver files is not populated");
    std::fs::write(dir.join("Drivers/Virtual/light_v2.c4i"), b"<devicedata/>").unwrap();
    assert!(is_populated(&dir), "a nested .c4i makes it populated");
}

#[test]
fn fetch_uses_cache_and_skips_source_when_present() {
    let scratch = Scratch::new("hit");
    // Pre-populate the version's cache dir.
    let cached = cache_dir_for(scratch.path(), "3.3.3");
    std::fs::create_dir_all(&cached).unwrap();
    std::fs::write(cached.join("light_v2.c4i"), b"<devicedata/>").unwrap();

    // NeverSource panics if touched; a cache hit must return without calling it.
    let got = fetch_package(&NeverSource, "3.3.3", scratch.path()).unwrap();
    assert_eq!(got, cached);
}

#[test]
fn fetch_calls_source_on_miss_then_caches() {
    let scratch = Scratch::new("miss");
    let source = CountingSource(AtomicUsize::new(0));

    let dir = fetch_package(&source, "3.3.3", scratch.path()).unwrap();
    assert_eq!(dir, cache_dir_for(scratch.path(), "3.3.3"));
    assert_eq!(source.0.load(Ordering::Relaxed), 1, "source called once on a cache miss");

    // Now that the marker driver file exists, a second fetch is a cache hit: source not called.
    let again = fetch_package(&source, "3.3.3", scratch.path()).unwrap();
    assert_eq!(again, dir);
    assert_eq!(source.0.load(Ordering::Relaxed), 1, "second fetch must come from cache");
}

#[test]
fn gary_backend_is_unimplemented_not_a_panic() {
    let scratch = Scratch::new("gary");
    let gary = GarySource::default();
    let err = fetch_package(&gary, "4.3.0", scratch.path()).unwrap_err();
    assert!(matches!(err, FetchError::Unimplemented { backend: "Gary", .. }), "got {err:?}");
    // The error is informative enough to show the owner.
    assert!(err.to_string().contains("4.3.0"));
}
