//! Browsing both driver sources by manufacturer, category and model, a page at a time, for the
//! driver library's bulk download.
//!
//! This module builds the queries and filters; it doesn't download or pace anything. Files come
//! from [`crate::download_checked`] and [`crate::registry::download`], and how often those are
//! called is up to the caller.
//!
//! The two sources name categories differently (Control4's database says `Audio/Video`, the
//! registry `av`), so a category filter is matched through [`same_category`].

use serde::{Deserialize, Serialize};

use crate::registry::RegistryDriver;
use crate::{DriverDoc, SOLR, SearchResult};

/// What to show. Every field is optional; empty means "any".
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Filter {
    /// Free text, as the search box takes it.
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub manufacturer: String,
    #[serde(default)]
    pub category: String,
    /// Part of the model name, any case.
    #[serde(default)]
    pub model: String,
}

impl Filter {
    pub fn is_empty(&self) -> bool {
        [&self.text, &self.manufacturer, &self.category, &self.model].iter().all(|s| s.trim().is_empty())
    }
}

/// A filter value and how many drivers have it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Count {
    pub name: String,
    pub count: u64,
}

/// The values a filter can take, from one source.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Facets {
    pub manufacturers: Vec<Count>,
    pub categories: Vec<Count>,
}

/// Groups of category names that mean the same thing in the two sources, Control4's database's
/// own name (as it spells it) first.
const CATEGORY_ALIASES: &[&[&str]] = &[
    &["Audio/Video", "av"],
    &["Lights", "lighting"],
    &["Cameras", "camera"],
    &["Blinds/Shades", "shades"],
    &["Comfort", "climate"],
    &["User Interface", "ui"],
    &["Others", "utility"],
];

fn alias_group(name: &str) -> Option<&'static [&'static str]> {
    let name = name.trim();
    CATEGORY_ALIASES.iter().copied().find(|g| g.iter().any(|x| x.eq_ignore_ascii_case(name)))
}

/// Whether two category names mean the same thing: equal in any case, or in one alias group.
pub fn same_category(a: &str, b: &str) -> bool {
    a.trim().eq_ignore_ascii_case(b.trim()) || alias_group(a).is_some_and(|g| g.iter().any(|x| x.eq_ignore_ascii_case(b.trim())))
}

/// A value inside a quoted Solr phrase: quotes and backslashes can't end it early.
fn phrase(v: &str) -> String {
    v.trim().replace(['"', '\\'], "")
}

/// A word inside a Solr wildcard term, with the query syntax's own characters escaped.
fn wild(w: &str) -> String {
    let mut out = String::new();
    for c in w.chars() {
        if "+-&|!(){}[]^\"~*?:\\/ ".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// The Solr `q` and `fq` parameters for a filter. Text goes in `q` (scored); the rest are filter
/// queries, so they narrow without changing the order.
pub fn solr_params(f: &Filter) -> (String, Vec<String>) {
    let q = if f.text.trim().is_empty() { "*:*".to_string() } else { f.text.trim().to_string() };
    let mut fq = Vec::new();
    if !f.manufacturer.trim().is_empty() {
        fq.push(format!("manufacturer:\"{}\"", phrase(&f.manufacturer)));
    }
    if !f.category.trim().is_empty() {
        // The database's own name when the filter is one of the registry's.
        let name = alias_group(&f.category).map(|g| g[0].to_string()).unwrap_or_else(|| f.category.trim().to_string());
        fq.push(format!("category:\"{}\"", phrase(&name)));
    }
    let words: Vec<String> = f.model.split_whitespace().map(|w| format!("model:*{}*", wild(w))).collect();
    if !words.is_empty() {
        fq.push(words.join(" AND "));
    }
    (q, fq)
}

/// One page of Control4's database for a filter, `rows` from `start`. A file listed more than
/// once (older versions kept beside the newest) appears once, at its highest version.
pub async fn control4_page(http: &reqwest::Client, f: &Filter, start: u64, rows: u32) -> reqwest::Result<SearchResult> {
    let (q, fq) = solr_params(f);
    let mut query: Vec<(&str, String)> =
        vec![("q", q), ("wt", "json".into()), ("start", start.to_string()), ("rows", rows.clamp(1, 500).to_string()), ("sort", "manufacturer asc, model asc".into())];
    for x in fq {
        query.push(("fq", x));
    }
    let v: serde_json::Value = http.get(SOLR).query(&query).send().await?.error_for_status()?.json().await?;
    let docs: Vec<DriverDoc> = v["response"]["docs"].as_array().map(|a| a.iter().map(DriverDoc::from_solr).collect()).unwrap_or_default();
    Ok(SearchResult { total: v["response"]["numFound"].as_u64().unwrap_or(0), drivers: newest_per_file(docs) })
}

/// Keep one entry per file name (any case), the highest version, in the order first seen.
pub fn newest_per_file(docs: Vec<DriverDoc>) -> Vec<DriverDoc> {
    let mut out: Vec<DriverDoc> = Vec::with_capacity(docs.len());
    for d in docs {
        match out.iter_mut().find(|o| o.filename.eq_ignore_ascii_case(&d.filename)) {
            Some(o) if d.version > o.version => *o = d,
            Some(_) => {}
            None => out.push(d),
        }
    }
    out
}

/// Solr's facet list, `[name, count, name, count…]`, as counts; empty names dropped.
fn parse_facet(v: &serde_json::Value) -> Vec<Count> {
    let a = v.as_array().cloned().unwrap_or_default();
    a.chunks(2)
        .filter_map(|p| Some(Count { name: p.first()?.as_str()?.to_string(), count: p.get(1)?.as_u64()? }))
        .filter(|c| !c.name.trim().is_empty())
        .collect()
}

/// Manufacturers and categories in Control4's database for a filter, by name. Each list leaves
/// out the filter's own value of it, so the other choices stay visible; the database takes no
/// Solr local params, so that is two light queries (`rows=0`).
pub async fn control4_facets(http: &reqwest::Client, f: &Filter) -> reqwest::Result<Facets> {
    let manufacturers = facet(http, &Filter { manufacturer: String::new(), ..f.clone() }, "manufacturer").await?;
    let categories = facet(http, &Filter { category: String::new(), ..f.clone() }, "category").await?;
    Ok(Facets { manufacturers, categories })
}

async fn facet(http: &reqwest::Client, f: &Filter, field: &str) -> reqwest::Result<Vec<Count>> {
    let (q, fq) = solr_params(f);
    let mut query: Vec<(&str, String)> = vec![
        ("q", q),
        ("wt", "json".into()),
        ("rows", "0".into()),
        ("facet", "true".into()),
        ("facet.field", field.into()),
        ("facet.limit", "-1".into()),
        ("facet.mincount", "1".into()),
        ("facet.sort", "index".into()),
    ];
    for x in fq {
        query.push(("fq", x));
    }
    let v: serde_json::Value = http.get(SOLR).query(&query).send().await?.error_for_status()?.json().await?;
    Ok(parse_facet(&v["facet_counts"]["facet_fields"][field]))
}

fn registry_category_match(d: &RegistryDriver, category: &str) -> bool {
    d.categories.iter().any(|c| same_category(c, category)) || d.types.iter().any(|t| same_category(&t.label, category) || same_category(&t.slug, category))
}

/// The registry's drivers that match a filter (retired ones left out), by manufacturer and model.
pub fn registry_filter(all: Vec<RegistryDriver>, f: &Filter) -> Vec<RegistryDriver> {
    let m = f.manufacturer.trim();
    let c = f.category.trim();
    let model: Vec<String> = f.model.split_whitespace().map(str::to_ascii_lowercase).collect();
    let text = f.text.trim();
    let mut out: Vec<RegistryDriver> = all
        .into_iter()
        .filter(|d| !d.retired)
        .filter(|d| m.is_empty() || d.manufacturer.as_deref().is_some_and(|x| x.trim().eq_ignore_ascii_case(m)))
        .filter(|d| c.is_empty() || registry_category_match(d, c))
        .filter(|d| {
            let have = d.model.as_deref().unwrap_or("").to_ascii_lowercase();
            model.iter().all(|w| have.contains(w.as_str()))
        })
        .filter(|d| text.is_empty() || d.matches(text))
        .collect();
    let key = |d: &RegistryDriver| (d.manufacturer.clone().unwrap_or_default().to_ascii_lowercase(), d.model.clone().unwrap_or_default().to_ascii_lowercase());
    out.sort_by_key(key);
    out
}

/// Manufacturers and categories among the registry's drivers (retired ones left out), by name.
pub fn registry_facets(all: &[RegistryDriver]) -> Facets {
    let mut m: std::collections::BTreeMap<String, (String, u64)> = Default::default();
    let mut c: std::collections::BTreeMap<String, (String, u64)> = Default::default();
    for d in all.iter().filter(|d| !d.retired) {
        if let Some(x) = d.manufacturer.as_deref().map(str::trim).filter(|x| !x.is_empty()) {
            m.entry(x.to_ascii_lowercase()).or_insert_with(|| (x.to_string(), 0)).1 += 1;
        }
        for x in d.categories.iter().map(|x| x.trim()).filter(|x| !x.is_empty()) {
            c.entry(x.to_ascii_lowercase()).or_insert_with(|| (x.to_string(), 0)).1 += 1;
        }
    }
    let list = |b: std::collections::BTreeMap<String, (String, u64)>| b.into_values().map(|(name, count)| Count { name, count }).collect();
    Facets { manufacturers: list(m), categories: list(c) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn categories_match_across_sources() {
        assert!(same_category("Audio/Video", "av"));
        assert!(same_category("AV", "audio/video"));
        assert!(same_category("Lights", "lights"));
        assert!(same_category("Comfort", "climate"));
        assert!(!same_category("Lights", "av"));
        assert!(!same_category("Security", "sensors"));
    }

    #[test]
    fn solr_params_filter_without_scoring() {
        let f = Filter { manufacturer: "Sony".into(), category: "av".into(), model: "STR-DN 840".into(), ..Default::default() };
        let (q, fq) = solr_params(&f);
        assert_eq!(q, "*:*");
        assert_eq!(fq, ["manufacturer:\"Sony\"", "category:\"Audio/Video\"", "model:*STR\\-DN* AND model:*840*"]);
        // A quote can't close the phrase early.
        let (_, fq) = solr_params(&Filter { manufacturer: "a\" OR x:\"y".into(), ..Default::default() });
        assert_eq!(fq, ["manufacturer:\"a OR x:y\""]);
        let (q, fq) = solr_params(&Filter { text: " denon ".into(), ..Default::default() });
        assert_eq!((q.as_str(), fq.len()), ("denon", 0));
    }

    #[test]
    fn facets_read_solr_pairs() {
        let v = serde_json::json!(["Sony", 3183, "", 4, "LG", 7453]);
        assert_eq!(parse_facet(&v), [Count { name: "Sony".into(), count: 3183 }, Count { name: "LG".into(), count: 7453 }]);
    }

    #[test]
    fn one_entry_per_file_at_its_newest() {
        let d = |f: &str, v: i64| DriverDoc { filename: f.into(), version: Some(v), ..Default::default() };
        let got = newest_per_file(vec![d("a.c4z", 3), d("b.c4z", 1), d("A.c4z", 7), d("a.c4z", 5)]);
        assert_eq!(got.iter().map(|x| (x.filename.as_str(), x.version)).collect::<Vec<_>>(), [("A.c4z", Some(7)), ("b.c4z", Some(1))]);
    }

    #[test]
    fn registry_filter_by_maker_category_and_model() {
        let r = |id: &str, m: &str, model: &str, cats: &[&str], retired: bool| RegistryDriver {
            id: id.into(),
            filename: format!("{id}.c4z"),
            manufacturer: Some(m.into()),
            model: Some(model.into()),
            categories: cats.iter().map(|c| c.to_string()).collect(),
            retired,
            ..Default::default()
        };
        let all = vec![
            r("a", "Acme", "Amp 200", &["av"], false),
            r("b", "acme", "Shade Pro", &["shades"], false),
            r("c", "Acme", "Amp 300", &["av"], true),
            r("d", "Other", "Amp 200", &["av"], false),
        ];
        let f = Filter { manufacturer: "ACME".into(), category: "Audio/Video".into(), model: "amp".into(), ..Default::default() };
        assert_eq!(registry_filter(all.clone(), &f).iter().map(|d| d.id.as_str()).collect::<Vec<_>>(), ["a"]);
        let facets = registry_facets(&all);
        assert_eq!(facets.manufacturers, [Count { name: "Acme".into(), count: 2 }, Count { name: "Other".into(), count: 1 }]);
        assert_eq!(facets.categories.iter().map(|c| (c.name.as_str(), c.count)).collect::<Vec<_>>(), [("av", 2), ("shades", 1)]);
    }
}
