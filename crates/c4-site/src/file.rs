//! The sites file: the controllers a server may reach, as JSON.
//!
//! ```json
//! { "sites": [ { "id": "smith", "name": "Smith residence", "host": "10.20.0.11", "mode": "bypass" } ] }
//! ```
//!
//! Each entry takes `id`, `name`, `host` and `mode`, and optionally `fingerprint`, `web_api`
//! and `web_api_addr` (see [`Entry`]). Anything else is refused, so a misspelt key fails
//! instead of being ignored.

use std::collections::HashSet;

use serde::Deserialize;

use crate::{AccessMode, Site};

#[derive(Deserialize)]
struct SitesFile {
    sites: Vec<Entry>,
}

/// One controller in the sites file.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    /// Stable id clients use to name the site; keep it when the address changes.
    pub id: String,
    pub name: String,
    /// Address or hostname of the controller (or a tunnel or VPN address that reaches it).
    pub host: String,
    pub mode: AccessMode,
    /// SHA-256 of the controller's certificate. Unset: pinned on first connect.
    #[serde(default)]
    pub fingerprint: Option<String>,
    #[serde(default = "crate::yes")]
    pub web_api: bool,
    #[serde(default)]
    pub web_api_addr: Option<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum FileError {
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error("every site needs its own non-empty id (\"{0}\")")]
    Id(String),
}

/// The sites in a sites file's text, each with its own non-empty id.
pub fn parse(text: &str) -> Result<Vec<Entry>, FileError> {
    let f: SitesFile = serde_json::from_str(text)?;
    let mut seen = HashSet::new();
    for s in &f.sites {
        if s.id.trim().is_empty() || !seen.insert(s.id.clone()) {
            return Err(FileError::Id(s.id.clone()));
        }
    }
    Ok(f.sites)
}

impl Entry {
    /// This entry as a [`Site`], keeping the pins an earlier run learned for the same id at
    /// the same address, so a changed certificate is refused instead of trusted afresh. A
    /// fingerprint in the file wins.
    pub fn to_site(&self, earlier: &[Site]) -> Site {
        let kept = earlier
            .iter()
            .find(|d| d.id == self.id && d.host == self.host);
        Site {
            id: self.id.clone(),
            name: self.name.clone(),
            host: self.host.clone(),
            fingerprint: self
                .fingerprint
                .clone()
                .or_else(|| kept.and_then(|d| d.fingerprint.clone())),
            mode: self.mode.clone(),
            web_api: self.web_api,
            web_api_addr: self.web_api_addr.clone(),
            web_api_fingerprint: kept.and_then(|d| d.web_api_fingerprint.clone()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXAMPLE: &str = include_str!("../../../server/sites.example.json");

    #[test]
    fn reads_the_example() {
        let sites = parse(EXAMPLE).unwrap();
        assert_eq!(sites.len(), 2);
        assert_eq!(sites[0].mode, AccessMode::Bypass);
        assert_eq!(sites[1].mode, AccessMode::ReadOnly);
        assert!(sites.iter().all(|s| s.web_api && s.fingerprint.is_none()));
    }

    #[test]
    fn refuses_bad_files() {
        let one = |extra: &str| {
            format!(r#"{{"sites":[{{"id":"a","name":"A","host":"h","mode":"auto"{extra}}}]}}"#)
        };
        assert!(parse(&one("")).is_ok());
        assert!(matches!(
            parse(&one(r#","fingerprnt":"x""#)),
            Err(FileError::Json(_))
        ));
        assert!(matches!(
            parse(&one(r#","mode":"maybe""#)),
            Err(FileError::Json(_))
        ));
        let dup = r#"{"sites":[{"id":"a","name":"A","host":"h","mode":"auto"},{"id":"a","name":"B","host":"i","mode":"auto"}]}"#;
        assert!(matches!(parse(dup), Err(FileError::Id(id)) if id == "a"));
        let blank = r#"{"sites":[{"id":" ","name":"A","host":"h","mode":"auto"}]}"#;
        assert!(matches!(parse(blank), Err(FileError::Id(_))));
    }

    #[test]
    fn keeps_pins_for_the_same_site_and_address() {
        let e = parse(r#"{"sites":[{"id":"a","name":"A","host":"10.0.0.5","mode":"bypass"}]}"#)
            .unwrap()
            .remove(0);
        let mut earlier = e.to_site(&[]);
        earlier.fingerprint = Some("dir".into());
        earlier.web_api_fingerprint = Some("web".into());
        let again = e.to_site(std::slice::from_ref(&earlier));
        assert_eq!(again.fingerprint.as_deref(), Some("dir"));
        assert_eq!(again.web_api_fingerprint.as_deref(), Some("web"));
        // Moved: pinned afresh.
        let mut moved = e.clone();
        moved.host = "10.0.0.6".into();
        let m = moved.to_site(std::slice::from_ref(&earlier));
        assert!(m.fingerprint.is_none() && m.web_api_fingerprint.is_none());
        // The file's own fingerprint wins.
        let mut pinned = e.clone();
        pinned.fingerprint = Some("file".into());
        assert_eq!(
            pinned.to_site(&[earlier]).fingerprint.as_deref(),
            Some("file")
        );
    }
}
