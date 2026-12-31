//! Open C4 Drivers — a second driver source beside Control4's own database ([`crate`]).
//!
//! `openc4drivers.github.io` publishes a static catalog: `api/v1/search.json` (the light list
//! openComposer searches) and `api/v1/drivers/<id>.json` (one driver's versions, bundled docs and
//! the GitHub repo it comes from). The files themselves are the authors' own GitHub release
//! assets; each version carries a sha256 the download is checked against before it is installed.

use serde::{Deserialize, Serialize};

pub const BASE: &str = "https://openc4drivers.github.io/api/v1";

#[derive(Debug, thiserror::Error)]
pub enum RegistryError {
    #[error("the driver registry is unreachable: {0}")]
    Http(#[from] reqwest::Error),
    #[error("the registry has no driver {0}")]
    NotFound(String),
    #[error("{0} has no downloadable version")]
    NoVersion(String),
    #[error("{name} downloaded but its checksum doesn't match the registry ({got} ≠ {want}); not using it")]
    Checksum { name: String, got: String, want: String },
}

/// One driver as the registry's search list (`search.json`) carries it. Fields the list omits are
/// left empty; the GitHub repo is `owner/repo`, and [`Self::repo_url`] builds its web address.
/// A device type a driver offers, as the registry labels it.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct TypeTag {
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub slug: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct RegistryDriver {
    pub id: String,
    #[serde(default)]
    pub filename: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub manufacturer: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub owner: String,
    /// `owner/repo` on GitHub (empty for a non-GitHub listing).
    #[serde(default)]
    pub repo: String,
    #[serde(default)]
    pub categories: Vec<String>,
    #[serde(default)]
    pub proxies: Vec<String>,
    /// Device types the driver offers, as `{label, slug}` (e.g. Thermostat/thermostat).
    #[serde(default)]
    pub types: Vec<TypeTag>,
    /// The listed release's tag, e.g. `v1.0`.
    #[serde(default)]
    pub tag: String,
    #[serde(default)]
    pub channel: String,
    #[serde(default)]
    pub license: Option<String>,
    #[serde(default)]
    pub encrypted: bool,
    #[serde(default)]
    pub description: Option<String>,
    /// Direct download of the listed release's `.c4z`.
    #[serde(default)]
    pub download: Option<String>,
    #[serde(default)]
    pub size: Option<u64>,
    #[serde(default)]
    pub stars: Option<u64>,
    #[serde(default)]
    pub retired: bool,
}

/// A driver's GitHub pages: where to read its code, report a problem and get a release.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct GithubLinks {
    pub repo_url: String,
    pub issues_url: String,
    pub releases_url: String,
}

impl GithubLinks {
    /// From `owner/repo`; `None` for anything else, so a listing can't point at another site.
    pub fn of(repo: &str) -> Option<Self> {
        let ok = |p: &str| !p.is_empty() && p != "." && p != ".." && p.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b));
        let (owner, name) = repo.trim().split_once('/')?;
        if !ok(owner) || !ok(name) {
            return None;
        }
        let base = format!("https://github.com/{owner}/{name}");
        Some(Self { issues_url: format!("{base}/issues"), releases_url: format!("{base}/releases"), repo_url: base })
    }
}

impl RegistryDriver {
    /// The driver's GitHub repository page, when it has one.
    pub fn repo_url(&self) -> Option<String> {
        self.links().map(|l| l.repo_url)
    }

    pub fn links(&self) -> Option<GithubLinks> {
        GithubLinks::of(&self.repo)
    }

    pub(crate) fn matches(&self, needle: &str) -> bool {
        let hay = [
            self.id.as_str(),
            &self.filename,
            &self.name,
            self.manufacturer.as_deref().unwrap_or(""),
            self.model.as_deref().unwrap_or(""),
            &self.owner,
            &self.repo,
            self.description.as_deref().unwrap_or(""),
        ];
        let mut text = hay.join(" ").to_ascii_lowercase();
        text.push(' ');
        text.push_str(&self.categories.join(" ").to_ascii_lowercase());
        text.push(' ');
        text.push_str(&self.proxies.join(" ").to_ascii_lowercase());
        for t in &self.types {
            text.push(' ');
            text.push_str(&t.label.to_ascii_lowercase());
            text.push(' ');
            text.push_str(&t.slug.to_ascii_lowercase());
        }
        needle.split_whitespace().all(|w| text.contains(&w.to_ascii_lowercase()))
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct RegistrySearch {
    pub total: usize,
    pub drivers: Vec<RegistryDriver>,
}

/// Free-text search of the registry. The catalog is a single small JSON file, so the match is done
/// here (every whitespace-separated word must appear in the name, maker, model, file, repo,
/// description, a category or a proxy). An empty query returns the first `rows` drivers.
pub async fn search(http: &reqwest::Client, text: &str, rows: u32) -> Result<RegistrySearch, RegistryError> {
    let all = catalog(http).await?;
    let needle = text.trim();
    let mut hits: Vec<RegistryDriver> =
        if needle.is_empty() { all } else { all.into_iter().filter(|d| d.matches(needle)).collect() };
    // Retired drivers last, then most-starred first — the registry site's own default.
    hits.sort_by(|a, b| a.retired.cmp(&b.retired).then(b.stars.unwrap_or(0).cmp(&a.stars.unwrap_or(0))));
    let total = hits.len();
    hits.truncate(rows.clamp(1, 100) as usize);
    Ok(RegistrySearch { total, drivers: hits })
}

/// Every driver the registry lists (`search.json`).
pub async fn catalog(http: &reqwest::Client) -> Result<Vec<RegistryDriver>, RegistryError> {
    Ok(http.get(format!("{BASE}/search.json")).send().await?.error_for_status()?.json().await?)
}

/// The registry's newest version of each of `filenames` it lists, as update offers. A file name
/// more than one registry driver uses (forks) is skipped and named in the second list: which one
/// is installed can't be told from the name.
pub async fn latest_versions(http: &reqwest::Client, filenames: &[String]) -> Result<(Vec<crate::updates::Offer>, Vec<String>), RegistryError> {
    let all = catalog(http).await?;
    let mut offers = Vec::new();
    let mut ambiguous = Vec::new();
    for f in filenames {
        let hits: Vec<&RegistryDriver> = all.iter().filter(|d| !d.retired && d.filename.eq_ignore_ascii_case(f)).collect();
        let d = match hits.as_slice() {
            [d] => *d,
            [] => continue,
            _ => {
                ambiguous.push(f.clone());
                continue;
            }
        };
        let Ok(det) = detail(http, &d.id).await else { continue };
        let Some(v) = det.preferred() else { continue };
        let Some(version) = v.driver_version else { continue };
        offers.push(crate::updates::Offer {
            filename: d.filename.clone(),
            version,
            source: crate::updates::Source::Openc4drivers,
            from: format!("registry:{}@{}", d.id, v.tag),
            release: (!v.tag.is_empty()).then(|| v.tag.clone()),
            notes_url: (!v.release_url.is_empty()).then(|| v.release_url.clone()),
            min_os: None,
        });
    }
    Ok((offers, ambiguous))
}

/// The registry's listing for a driver file name (any case), to tell an installed driver that
/// came from the registry from one that didn't. `None` when forks share the name: which one is
/// installed can't be told from it.
pub async fn by_filename(http: &reqwest::Client, filename: &str) -> Result<Option<RegistryDriver>, RegistryError> {
    let mut hits: Vec<RegistryDriver> = catalog(http).await?.into_iter().filter(|d| !d.filename.is_empty() && d.filename.eq_ignore_ascii_case(filename)).collect();
    Ok(if hits.len() == 1 { hits.pop() } else { None })
}

/// A string the registry may write as `null` (a release without a checksum, say), read as "".
fn null_as_empty<'de, D: serde::Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    Ok(Option::<String>::deserialize(d)?.unwrap_or_default())
}

/// One published version of a registry driver.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct RegistryVersion {
    #[serde(default, deserialize_with = "null_as_empty")]
    pub tag: String,
    #[serde(default, deserialize_with = "null_as_empty")]
    pub title: String,
    #[serde(default, deserialize_with = "null_as_empty")]
    pub channel: String,
    #[serde(default, deserialize_with = "null_as_empty")]
    pub published: String,
    #[serde(default, deserialize_with = "null_as_empty")]
    pub url: String,
    #[serde(default, deserialize_with = "null_as_empty")]
    pub sha256: String,
    #[serde(default)]
    pub size: Option<u64>,
    #[serde(default, deserialize_with = "null_as_empty")]
    pub notes_html: String,
    #[serde(default, deserialize_with = "null_as_empty")]
    pub release_url: String,
    /// The `<version>` in this release's `driver.xml`.
    #[serde(default)]
    pub driver_version: Option<i64>,
}

/// A registry driver's full record (`drivers/<id>.json`): its version history, what it works with,
/// and its bundled documentation. `doc` and the rest of the record are passed through as-is for a
/// caller to show.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct RegistryDetail {
    pub id: String,
    #[serde(default, deserialize_with = "null_as_empty")]
    pub filename: String,
    #[serde(default, deserialize_with = "null_as_empty")]
    pub name: String,
    #[serde(default, deserialize_with = "null_as_empty")]
    pub owner: String,
    #[serde(default, deserialize_with = "null_as_empty")]
    pub repo: String,
    #[serde(default)]
    pub versions: Vec<RegistryVersion>,
    #[serde(default)]
    pub works_with: Vec<String>,
    #[serde(default)]
    pub requires: Vec<String>,
    /// Bundled docs: `{html, text, files}`, passed through untouched.
    #[serde(default)]
    pub doc: serde_json::Value,
    /// Everything else the record carries, kept so a caller can show it without a new field here.
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

impl RegistryDetail {
    pub fn repo_url(&self) -> Option<String> {
        self.links().map(|l| l.repo_url)
    }

    pub fn links(&self) -> Option<GithubLinks> {
        GithubLinks::of(&self.repo)
    }

    /// The version to install by default: the newest `stable`-channel release if any, else the
    /// first listed (the registry lists newest first).
    pub fn preferred(&self) -> Option<&RegistryVersion> {
        self.versions
            .iter()
            .find(|v| v.channel.eq_ignore_ascii_case("stable") && !v.url.is_empty())
            .or_else(|| self.versions.iter().find(|v| !v.url.is_empty()))
    }
}

fn id_path(id: &str) -> String {
    id.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// A registry driver's full record by id.
pub async fn detail(http: &reqwest::Client, id: &str) -> Result<RegistryDetail, RegistryError> {
    let r = http.get(format!("{BASE}/drivers/{}.json", id_path(id))).send().await?;
    if r.status().as_u16() == 404 {
        return Err(RegistryError::NotFound(id.into()));
    }
    Ok(r.error_for_status()?.json().await?)
}

/// Download a registry driver's `.c4z`, checked against the version's sha256. With `tag`, that
/// exact release; without, [`RegistryDetail::preferred`]. Returns the bytes and the version used.
pub async fn download(http: &reqwest::Client, id: &str, tag: Option<&str>) -> Result<(Vec<u8>, RegistryVersion), RegistryError> {
    let det = detail(http, id).await?;
    let ver = match tag {
        Some(t) => det.versions.iter().find(|v| v.tag.eq_ignore_ascii_case(t) && !v.url.is_empty()),
        None => det.preferred(),
    }
    .ok_or_else(|| RegistryError::NoVersion(id.into()))?
    .clone();
    let bytes = download_release(http, &det.filename, &ver).await?;
    Ok((bytes, ver))
}

/// Download one release whose record is already read (from [`detail`]), checked against its
/// sha256, so a caller that looked at the versions first doesn't ask for the record again.
pub async fn download_release(http: &reqwest::Client, filename: &str, ver: &RegistryVersion) -> Result<Vec<u8>, RegistryError> {
    let bytes = http.get(&ver.url).send().await?.error_for_status()?.bytes().await?.to_vec();
    let want = ver.sha256.to_ascii_lowercase();
    if !want.is_empty() {
        use sha2::Digest;
        let got = hex::encode(sha2::Sha256::digest(&bytes));
        if got != want {
            return Err(RegistryError::Checksum { name: filename.to_string(), got, want });
        }
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_release_with_no_checksum_still_reads() {
        let d: RegistryDetail = serde_json::from_value(serde_json::json!({
            "id": "x", "filename": "x.c4z", "repo": "o/x", "owner": "o",
            "versions": [{ "tag": "v1.0.0", "url": "https://example.com/x.c4z", "sha256": null, "size": 10 }],
        }))
        .unwrap();
        assert_eq!(d.versions[0].sha256, "");
        assert_eq!(d.versions[0].tag, "v1.0.0");
    }

    #[test]
    fn search_entry_maps_and_matches() {
        let d: RegistryDriver = serde_json::from_value(serde_json::json!({
            "id": "AirGradient_LocalAPI", "filename": "AirGradient_LocalAPI.c4z",
            "name": "AirGradient Air Quality Monitor (Local API)", "manufacturer": "AirGradient",
            "model": "Local API", "owner": "HomelabEngineer", "repo": "HomelabEngineer/Control4-AirGradientLocalAPI",
            "categories": ["sensors", "climate"], "proxies": ["sensor"], "tag": "v1.0",
            "channel": "stable", "stars": 7, "download": "https://example/AirGradient_LocalAPI.c4z",
        }))
        .unwrap();
        assert_eq!(d.repo_url().as_deref(), Some("https://github.com/HomelabEngineer/Control4-AirGradientLocalAPI"));
        assert!(d.matches("airgradient"));
        assert!(d.matches("air quality sensors")); // name word + category word
        assert!(!d.matches("lutron"));
    }

    #[test]
    fn github_links_only_for_owner_repo() {
        let l = GithubLinks::of("openc4drivers/example").unwrap();
        assert_eq!(l.issues_url, "https://github.com/openc4drivers/example/issues");
        assert_eq!(l.releases_url, "https://github.com/openc4drivers/example/releases");
        for bad in ["", "noslash", "a/b/c", "../x", "a/..", "evil.com/x?y", "a b/c"] {
            assert!(GithubLinks::of(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn preferred_prefers_stable_with_a_file() {
        let det = RegistryDetail {
            versions: vec![
                RegistryVersion { tag: "v2-beta".into(), channel: "beta".into(), url: "u2".into(), ..Default::default() },
                RegistryVersion { tag: "v1".into(), channel: "stable".into(), url: "u1".into(), ..Default::default() },
            ],
            ..Default::default()
        };
        assert_eq!(det.preferred().unwrap().tag, "v1");
    }
}
