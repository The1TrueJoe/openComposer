//! A small on-disk cache for artwork: pictures only (checked by their bytes, not their name or
//! a server's word), each under a size limit, the whole folder under another. The oldest-used
//! files go first when it is full.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use sha2::{Digest, Sha256};

use crate::ArtError;

/// Picture types the cache keeps. No SVG: it can carry script.
const ALLOWED: [&str; 7] = [
    "image/png",
    "image/jpeg",
    "image/gif",
    "image/webp",
    "image/bmp",
    "image/x-icon",
    "image/vnd.microsoft.icon",
];

/// The picture type of `bytes`, when it is one the cache keeps.
pub fn sniff(bytes: &[u8]) -> Option<&'static str> {
    let t = infer::get(bytes)?;
    ALLOWED.iter().copied().find(|m| *m == t.mime_type())
}

/// A picture in the cache.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cached {
    pub path: PathBuf,
    pub mime: &'static str,
    pub bytes: u64,
}

pub struct ArtCache {
    dir: PathBuf,
    max_total: u64,
    max_item: u64,
}

impl ArtCache {
    /// Defaults the app uses: 64 MB in all, 4 MB a picture.
    pub const TOTAL: u64 = 64 << 20;
    pub const ITEM: u64 = 4 << 20;

    pub fn new(dir: impl Into<PathBuf>, max_total: u64, max_item: u64) -> Self {
        Self {
            dir: dir.into(),
            max_total,
            max_item: max_item.min(max_total),
        }
    }

    pub fn max_item(&self) -> u64 {
        self.max_item
    }

    fn file(&self, key: &str) -> PathBuf {
        self.dir.join(format!(
            "{}.img",
            hex::encode(Sha256::digest(key.as_bytes()))
        ))
    }

    /// The cached picture for `key`, marked as just used.
    pub fn get(&self, key: &str) -> Option<Cached> {
        let path = self.file(key);
        let bytes = std::fs::read(&path).ok()?;
        let mime = sniff(&bytes)?;
        if let Ok(f) = std::fs::File::options().write(true).open(&path) {
            let _ = f.set_modified(SystemTime::now());
        }
        Some(Cached {
            path,
            mime,
            bytes: bytes.len() as u64,
        })
    }

    /// Keep `bytes` for `key`, if they are a picture under the limit; then trim the folder.
    pub fn put(&self, key: &str, bytes: &[u8]) -> Result<Cached, ArtError> {
        if bytes.len() as u64 > self.max_item {
            return Err(ArtError::TooBig {
                limit: self.max_item,
            });
        }
        let mime = sniff(bytes).ok_or(ArtError::NotAnImage)?;
        std::fs::create_dir_all(&self.dir)?;
        let path = self.file(key);
        // Written beside, then renamed: a reader never sees half a file.
        let tmp = path.with_extension(format!("tmp{}", std::process::id()));
        std::fs::write(&tmp, bytes)?;
        std::fs::rename(&tmp, &path)?;
        self.trim(&path);
        Ok(Cached {
            path,
            mime,
            bytes: bytes.len() as u64,
        })
    }

    /// Remove the oldest-used pictures until the folder is under its limit (`keep` stays).
    fn trim(&self, keep: &Path) {
        let Ok(rd) = std::fs::read_dir(&self.dir) else {
            return;
        };
        let mut files: Vec<(SystemTime, u64, PathBuf)> = rd
            .flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "img"))
            .filter_map(|e| {
                let m = e.metadata().ok()?;
                Some((
                    m.modified().unwrap_or(SystemTime::UNIX_EPOCH),
                    m.len(),
                    e.path(),
                ))
            })
            .collect();
        let mut total: u64 = files.iter().map(|f| f.1).sum();
        files.sort_by_key(|f| f.0);
        for (_, len, path) in files {
            if total <= self.max_total {
                break;
            }
            if path != keep && std::fs::remove_file(&path).is_ok() {
                total = total.saturating_sub(len);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // The smallest valid headers of each kind are enough for the sniffer.
    fn png(extra: usize) -> Vec<u8> {
        let mut v = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        v.resize(v.len() + extra, 0);
        v
    }

    #[test]
    fn only_pictures_are_kept() {
        assert_eq!(sniff(&png(8)), Some("image/png"));
        assert_eq!(sniff(b"\xff\xd8\xff\xe0\0\x10JFIF\0"), Some("image/jpeg"));
        assert_eq!(sniff(b"GIF89a\x01\0\x01\0"), Some("image/gif"));
        assert_eq!(
            sniff(b"<svg xmlns=\"http://www.w3.org/2000/svg\"><script/></svg>"),
            None,
            "no SVG"
        );
        assert_eq!(sniff(b"<html><body>404</body></html>"), None);
        assert_eq!(sniff(b""), None);
    }

    #[test]
    fn put_then_get_and_refusals() {
        let dir = tempfile::tempdir().unwrap();
        let c = ArtCache::new(dir.path(), 1 << 20, 1000);
        assert!(c.get("driver:a/b.png").is_none());
        let put = c.put("driver:a/b.png", &png(10)).unwrap();
        assert_eq!(put.mime, "image/png");
        assert_eq!(c.get("driver:a/b.png"), Some(put));
        assert!(matches!(
            c.put("k", b"<html>no</html>"),
            Err(ArtError::NotAnImage)
        ));
        assert!(matches!(
            c.put("k", &png(2000)),
            Err(ArtError::TooBig { limit: 1000 })
        ));
        assert!(c.get("k").is_none());
    }

    #[test]
    fn the_oldest_used_go_when_full() {
        let dir = tempfile::tempdir().unwrap();
        let c = ArtCache::new(dir.path(), 2500, 1000);
        c.put("one", &png(900)).unwrap();
        c.put("two", &png(900)).unwrap();
        // "one" used last, so "two" is the oldest when a third doesn't fit.
        let old = SystemTime::now() - std::time::Duration::from_secs(60);
        std::fs::File::options()
            .write(true)
            .open(c.file("two"))
            .unwrap()
            .set_modified(old)
            .unwrap();
        c.put("three", &png(900)).unwrap();
        assert!(c.get("one").is_some());
        assert!(c.get("two").is_none());
        assert!(c.get("three").is_some());
    }
}
