//! Loading a Control4 management package as a version-definition library.
//!
//! WHAT THIS IS. A reader for the *declarative* manifests inside a per-OS "management set".
//! Composer Pro's "Version Independence" downloads one of these sets (Director + Agents + Drivers
//! + Broker under `Shared/<ver>/`) rather than bundling a fixed version; openComposer does the
//! same with a package the owner supplies at runtime — the same model as the client certificate
//! they supply — and learns each OS version's built-in proxy interfaces (events, command
//! line-templates, conditionals, properties, connections) from the real package instead of us
//! hand-encoding every version. This closes the gap where `GetItems` returns a built-in proxy's
//! events by id but leaves them unnamed (see `CLAUDE.md`): the names live in the package.
//!
//! WHAT THIS IS NOT. It does not read, port, or run any Control4 *code*. A driver package is a
//! declarative `driver.xml` plus Lua; we parse only the XML, never the Lua, and never a compiled
//! `.c4w`/`.c4d.dll` (those are Windows PE binaries) or Broker JavaScript. openComposer ships
//! none of Control4's files; the package stays on the owner's disk, read as data.
//!
//! PACKAGE REALITY (observed on OS 3.3.x sets, the only ones available for development). The
//! declarative drivers and proxy *interfaces* live in `Drivers/Virtual/` as `.c4i` (a bare
//! `<devicedata>` document) and `.c4z` (a zip whose `driver.xml` is that document). A proxy's
//! interface is itself one of these files, e.g. `light_v2.c4i`, whose `<control>` element names
//! the proxy (`light_v2`) and whose `<events>`/`<commands>`/`<conditionals>` are what programming
//! shows for any device bound to it. A device driver (e.g. `adaptive_phase_dimmer.c4i`) instead
//! names its driver in `<control>` and the proxy it binds in `<proxy>light_v2</proxy>`. Built-in
//! *agents* ship only as compiled `.c4a.dll` + Broker JS in 3.3.x, with no declarative manifest,
//! so [`MgmtPackage::agents`] is empty for those sets. The map exists for packages that *do* ship
//! declarative agent drivers (a `.c4z` whose `<control>` names an agent); none were found in 3.x.

pub mod fetch;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use c4_dialect::Version;
use c4_project::catalog::{device_info_from_devicedata, DeviceInfo};

#[derive(Debug, thiserror::Error)]
pub enum PackageError {
    #[error("management package path {0} is not a directory")]
    NotADir(PathBuf),
    #[error("couldn't read management package at {path}: {source}")]
    Io { path: PathBuf, source: std::io::Error },
}

/// One declarative driver manifest from a package: a proxy interface or a device driver.
#[derive(Clone, Debug, Default)]
pub struct ProxyDef {
    /// The driver/proxy code: the `<control>` element (e.g. `light_v2`). This is the map key in
    /// [`MgmtPackage::proxies`]/[`MgmtPackage::agents`]; a device referencing `<proxy>light_v2`
    /// is resolved to the entry whose control is `light_v2`.
    pub control: String,
    /// Proxy names this manifest binds (`<proxy>` elements). Empty for a proxy-interface file,
    /// which *is* the proxy rather than binding one.
    pub binds: Vec<String>,
    /// Where it came from inside the package, relative to the package root (for diagnostics).
    pub source: String,
    /// The declarative interface — connections, events, commands, conditionals, properties —
    /// parsed the same way `GetItems` is, via [`device_info_from_devicedata`].
    pub def: DeviceInfo,
}

/// A loaded management package: its version and the declarative definitions parsed from it.
#[derive(Clone, Debug, Default)]
pub struct MgmtPackage {
    /// The folder name the package was loaded from, e.g. `3.3.3` (kept verbatim for messages).
    pub label: String,
    /// The parsed version, when the label looked like one. `None` leaves the package usable as a
    /// library but not auto-applied to a Director (see [`c4_dialect::Dialect::package_applies`]).
    pub version: Option<Version>,
    /// The package root that was loaded (a `Shared/<ver>/` or extracted-package directory).
    pub root: PathBuf,
    /// Proxy/driver interfaces, keyed by `<control>`.
    pub proxies: BTreeMap<String, ProxyDef>,
    /// Declarative agent interfaces, keyed by `<control>` (empty for 3.x packages — see header).
    pub agents: BTreeMap<String, ProxyDef>,
    /// Files that were skipped because their `driver.xml` couldn't be read or parsed. Kept so a
    /// caller can surface "loaded N definitions, skipped M" rather than fail the whole package.
    pub warnings: Vec<String>,
}

impl MgmtPackage {
    /// Load the declarative manifests from a management set at `path` (a `Shared/<ver>/` folder,
    /// or an extracted package directory). Reads `.c4i`/`.c4z` driver files under `Drivers/`
    /// (falling back to the whole tree if there is no `Drivers/`), skips compiled and code files,
    /// and never fails on one bad file — those go in [`MgmtPackage::warnings`].
    pub fn load(path: &Path) -> Result<Self, PackageError> {
        if !path.is_dir() {
            return Err(PackageError::NotADir(path.to_path_buf()));
        }
        let label = path.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_string();
        let version = Version::parse(&label);

        let mut pkg = MgmtPackage { label, version, root: path.to_path_buf(), ..Default::default() };

        // Two layouts carry the same tree. An *installed* set is `Shared/<ver>/{Agents,Director,
        // Drivers,...}`. A *freshly fetched* set, after innoextract unpacks the Inno Setup
        // installer, nests that tree under `app/` (`app/Drivers/Virtual/...`). Accept either, so
        // the fetcher can hand us its extraction dir unchanged.
        let base = {
            let app = path.join("app");
            if app.join("Drivers").is_dir() || app.join("Director").is_dir() { app } else { path.to_path_buf() }
        };

        // Declarative drivers live under Drivers/ (Virtual, Control). If there's no Drivers/
        // subtree (a caller pointed us at a single extracted driver dir), scan what we were given.
        let scan_root = {
            let drivers = base.join("Drivers");
            if drivers.is_dir() { drivers } else { base }
        };

        let mut files = Vec::new();
        collect_driver_files(&scan_root, &mut files).map_err(|source| PackageError::Io { path: scan_root.clone(), source })?;
        files.sort();

        for file in files {
            match load_manifest(&file, path) {
                Ok(Some(def)) => {
                    // Classify by control/name: an agent manifest keys into `agents`, everything
                    // else into `proxies`. On a duplicate control, prefer a richer interface (one
                    // that actually declares events/commands/conditionals) so a proxy definition
                    // wins over a thin stub with the same control.
                    let map = if is_agent(&def) { &mut pkg.agents } else { &mut pkg.proxies };
                    match map.get(&def.control) {
                        Some(existing) if interface_weight(existing) >= interface_weight(&def) => {}
                        _ => {
                            map.insert(def.control.clone(), def);
                        }
                    }
                }
                Ok(None) => {} // not a declarative driver (no <devicedata>/<control>); ignore quietly
                Err(why) => pkg.warnings.push(why),
            }
        }
        Ok(pkg)
    }

    /// The definition for a proxy by name (what a device's `<proxy>` would reference), e.g.
    /// `light_v2`. Looks in `proxies` then `agents`.
    pub fn proxy(&self, name: &str) -> Option<&ProxyDef> {
        self.proxies.get(name).or_else(|| self.agents.get(name))
    }

    /// How many proxy and agent definitions were loaded.
    pub fn len(&self) -> usize {
        self.proxies.len() + self.agents.len()
    }

    pub fn is_empty(&self) -> bool {
        self.proxies.is_empty() && self.agents.is_empty()
    }
}

/// A manifest keys into `agents` when its control or source names a Control4 agent. 3.x packages
/// have no such declarative files, so in practice this is always false there; it keeps the agent
/// map correct for any future package that ships declarative agent drivers.
fn is_agent(def: &ProxyDef) -> bool {
    let c = def.control.to_ascii_lowercase();
    let s = def.source.to_ascii_lowercase();
    c.contains("agent") || s.contains("/agents/") || s.contains("\\agents\\")
}

/// A rough "how much interface does this declare" score, used to break control-name ties in
/// favour of the real proxy definition over a thin driver that reuses a generic control.
fn interface_weight(def: &ProxyDef) -> usize {
    def.def.events.len() + def.def.commands.len() + def.def.conditionals.len()
}

/// Parse one driver file into a [`ProxyDef`]. `Ok(None)` for a file that is a valid XML document
/// but not a driver (no `<devicedata>`); `Err` for one we meant to read but couldn't.
fn load_manifest(file: &Path, pkg_root: &Path) -> Result<Option<ProxyDef>, String> {
    // `/` on every OS: `source` is shown to people and compared in tests, and a Windows `\` would differ per host.
    let rel = file.strip_prefix(pkg_root).unwrap_or(file).to_string_lossy().replace('\\', "/");
    let bytes = std::fs::read(file).map_err(|e| format!("{rel}: {e}"))?;
    let filename = file.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    let Some(xml) = c4_drivers::driver_xml(filename, &bytes) else {
        return Err(format!("{rel}: no driver.xml inside"));
    };
    let doc = roxmltree::Document::parse_with_options(&xml, roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() })
        .map_err(|e| format!("{rel}: {e}"))?;
    let Some(dd) = doc.descendants().find(|n| n.has_tag_name("devicedata")) else {
        return Ok(None);
    };

    let control = control4_soap::xml::child_text(dd, "control").unwrap_or_default().trim().to_string();
    // The proxy a device binds is a direct `<proxy>name</proxy>` child (the package's device
    // drivers do not wrap it in `<proxies>` the way a live project's `GetItems` does).
    let binds: Vec<String> = dd
        .children()
        .filter(|n| n.has_tag_name("proxy"))
        .filter_map(|n| n.text())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();

    // A file with neither a control code nor a bound proxy isn't a driver we can key; skip it.
    if control.is_empty() && binds.is_empty() {
        return Ok(None);
    }
    // Fall back to the file stem for the key when a proxy-interface file leaves `<control>` empty
    // but is clearly named after its proxy.
    let control = if control.is_empty() {
        file.file_stem().and_then(|s| s.to_str()).unwrap_or_default().to_string()
    } else {
        control
    };

    Ok(Some(ProxyDef { control, binds, source: rel, def: device_info_from_devicedata(0, dd) }))
}

/// Recursively collect `.c4i`/`.c4z` files under `dir`, skipping `node_modules` (Broker's bundled
/// JavaScript dependencies, never driver data) to keep the scan quick.
fn collect_driver_files(dir: &Path, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let ft = entry.file_type()?;
        if ft.is_dir() {
            if path.file_name().and_then(|n| n.to_str()) == Some("node_modules") {
                continue;
            }
            collect_driver_files(&path, out)?;
        } else if ft.is_file() {
            if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
                let ext = ext.to_ascii_lowercase();
                if ext == "c4i" || ext == "c4z" {
                    out.push(path);
                }
            }
        }
    }
    Ok(())
}

// ---- Consumers over the catalog and dialect types ---------------------------------------------
//
// These extend c4-project's `Catalog` and c4-dialect's `Dialect` from outside, so this crate
// depends on those and they never depend on this one. Free functions rather than methods for the
// same reason.

/// Fill in built-in proxy event names on a Director's [`c4_project::catalog::Catalog`] from a loaded
/// package.
///
/// `GetItems` returns a built-in-proxy device (a light, a TV) with its event *ids* but no names —
/// Control4 keeps those in the proxy definition, which ships in the management package, not in the
/// project (the "proxy event names" gap in openComposer's `CLAUDE.md`). For each of a device's
/// proxies, any event the package defines that the device is missing (absent id, or an id whose
/// name came through blank) is filled in. Additive and gated: it only adds names, never overwrites
/// one Director already gave, and does nothing when no package is loaded. Returns the number added.
///
/// Whether a package *applies* to a given Director is version policy — see [`package_applies`].
pub fn name_proxy_events(catalog: &mut c4_project::catalog::Catalog, package: &MgmtPackage) -> usize {
    let mut added = 0;
    for device in catalog.devices.values_mut() {
        for proxy in &device.proxies {
            let Some(def) = package.proxy(proxy) else { continue };
            for (eid, name) in &def.def.events {
                if name.is_empty() {
                    continue;
                }
                match device.events.get(eid) {
                    Some(existing) if !existing.is_empty() => {} // keep what Director named
                    _ => {
                        device.events.insert(*eid, name.clone());
                        added += 1;
                    }
                }
            }
        }
    }
    added
}

/// Whether a loaded package describes a Director's version, i.e. may be used to name its built-in
/// proxies' events/conditionals/commands with [`name_proxy_events`].
///
/// Policy: the package must match on major and minor (a 3.3.x package for a 3.3.x Director).
/// Built-in proxy interfaces are stable within a minor line, so patch/build need not match;
/// requiring the minor avoids naming events from a mismatched OS. A package whose version couldn't
/// be parsed from its folder name doesn't apply.
pub fn package_applies(dialect: &c4_dialect::Dialect, package: &MgmtPackage) -> bool {
    matches!(package.version, Some(v) if v.major == dialect.version.major && v.minor == dialect.version.minor)
}

#[cfg(test)]
mod tests;
