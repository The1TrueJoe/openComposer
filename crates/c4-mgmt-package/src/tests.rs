//! Management-package loader + consumer tests.
//!
//! Two kinds, so the suite never depends on committed Control4 data:
//!   * **Real-sample** tests parse a staged 3.3.x set and are gated on `C4_MGMT_PACKAGE` (the
//!     path to a `Shared/<ver>/` or `<ver>/` directory). Like the repo's live tests, they skip
//!     cleanly when it's unset — nothing in the repo or CI holds a Control4 file.
//!   * **Synthetic** tests build tiny `<devicedata>` documents *we* author in a temp dir, so the
//!     classification, keying and consumer merge are covered with no Control4 data at all.

use std::path::PathBuf;

use super::*;
use c4_dialect::{Dialect, Version};
use c4_project::catalog::{Catalog, DeviceInfo};

/// The staged real sample's version dir, from `C4_MGMT_PACKAGE`. `None` → the test self-skips.
fn real_sample() -> Option<PathBuf> {
    match std::env::var_os("C4_MGMT_PACKAGE") {
        Some(p) if !p.is_empty() => {
            let path = PathBuf::from(p);
            if path.is_dir() {
                return Some(path);
            }
            eprintln!("C4_MGMT_PACKAGE={path:?} is not a directory; skipping");
            None
        }
        _ => {
            eprintln!("C4_MGMT_PACKAGE unset; skipping real-package test");
            None
        }
    }
}

// ---- Real-sample tests (gated) ---------------------------------------------------------------

#[test]
fn parses_light_v2_proxy_from_real_package() {
    let Some(dir) = real_sample() else { return };
    let pkg = MgmtPackage::load(&dir).expect("load package");

    // light_v2's declarative interface is keyed by its <control>.
    let light = pkg.proxy("light_v2").expect("package defines the light_v2 proxy");

    // Events: the "unnamed by GetItems" names we're after. PUSH=2, LIGHT_ON=100.
    assert_eq!(light.def.events.get(&2).map(String::as_str), Some("PUSH"));
    assert_eq!(light.def.events.get(&100).map(String::as_str), Some("LIGHT_ON"));

    // A conditional with its LOGIC/VALUE line template.
    let is_bright = light
        .def
        .conditionals
        .iter()
        .find(|c| c.name == "IS_BRIGHTNESS_CURRENT")
        .expect("IS_BRIGHTNESS_CURRENT conditional");
    assert!(is_bright.description.contains("LOGIC"), "template was {:?}", is_bright.description);
    assert!(is_bright.description.contains("VALUE"));

    // A command with its line template.
    let set_level = light.def.commands.iter().find(|c| c.name == "SET_LEVEL").expect("SET_LEVEL command");
    assert!(set_level.description.contains("NAME"), "template was {:?}", set_level.description);

    // The version came from the folder name.
    assert_eq!(pkg.version.map(|v| v.major), Some(3));
}

#[test]
fn names_proxy_events_on_a_catalog_from_real_package() {
    let Some(dir) = real_sample() else { return };
    let pkg = MgmtPackage::load(&dir).expect("load package");

    // A light device as GetItems would give it: the proxy bound, event ids but no names.
    let mut cat = Catalog::default();
    cat.devices.insert(
        100,
        DeviceInfo { id: 100, proxies: vec!["light_v2".into()], ..Default::default() },
    );

    let added = crate::name_proxy_events(&mut cat, &pkg);
    assert!(added > 0, "should have named some events");
    assert_eq!(cat.devices[&100].events.get(&2).map(String::as_str), Some("PUSH"));

    // A 3.3.x package applies to a 3.3.x Director, not a 4.2 one.
    assert!(crate::package_applies(&Dialect::for_version(Version::parse("3.3.3").unwrap()), &pkg));
    assert!(!crate::package_applies(&Dialect::for_version(Version::parse("4.2.1").unwrap()), &pkg));
}

#[test]
fn real_3x_package_ships_no_declarative_agents() {
    // Documents package reality: built-in agents are compiled .c4a.dll + Broker JS in 3.3.x,
    // with no declarative manifest, so the agents map is empty. (The map still exists for a
    // future package that ships declarative agent drivers — covered by the synthetic test.)
    let Some(dir) = real_sample() else { return };
    let pkg = MgmtPackage::load(&dir).expect("load package");
    assert!(pkg.agents.is_empty(), "unexpected declarative agents: {:?}", pkg.agents.keys().collect::<Vec<_>>());
    assert!(!pkg.proxies.is_empty(), "expected some proxy/driver definitions");
}

// ---- Synthetic tests (no Control4 data, no env) ----------------------------------------------

/// A temp dir removed on drop.
struct TmpDir(PathBuf);
impl TmpDir {
    fn new() -> Self {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static N: AtomicUsize = AtomicUsize::new(0);
        let p = std::env::temp_dir().join(format!("oc-pkg-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir_all(p.join("Drivers/Virtual")).unwrap();
        TmpDir(p)
    }
    fn write(&self, rel: &str, body: &str) {
        let path = self.0.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, body).unwrap();
    }
}
impl Drop for TmpDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

// A proxy-interface document (our own authorship, not a Control4 file): control names the proxy,
// and it declares an event.
const PROXY_XML: &str = r#"<devicedata>
  <name>Demo Light</name>
  <control>demo_light_v2</control>
  <proxy/>
  <events>
    <event><id>2</id><name>PUSH</name><description>When NAME is pushed</description></event>
    <event><id>100</id><name>LIGHT_ON</name><description>When NAME turns on</description></event>
  </events>
  <conditionals>
    <conditional><id>0</id><name>LOAD_ON</name><description>NAME is on</description></conditional>
  </conditionals>
</devicedata>"#;

// A device driver that binds the proxy via <proxy>, with its own <control>.
const DEVICE_XML: &str = r#"<devicedata>
  <name>Demo Dimmer</name>
  <control>demo_dimmer_driver</control>
  <proxy name="Demo Dimmer">demo_light_v2</proxy>
</devicedata>"#;

// An agent-style document: control names a Control4 agent, so it keys into `agents`.
const AGENT_XML: &str = r#"<devicedata>
  <name>Demo Scheduler</name>
  <control>control4_agent_demo</control>
  <commands>
    <command><id>1</id><name>ADD_EVENT</name><description>Add an event to NAME</description></command>
  </commands>
</devicedata>"#;

#[test]
fn classifies_proxies_and_agents_and_extracts_binds() {
    let tmp = TmpDir::new();
    tmp.write("Drivers/Virtual/demo_light_v2.c4i", PROXY_XML);
    tmp.write("Drivers/Virtual/demo_dimmer.c4i", DEVICE_XML);
    tmp.write("Drivers/Virtual/control4_agent_demo.c4i", AGENT_XML);

    let pkg = MgmtPackage::load(tmp.0.as_path()).expect("load synthetic package");

    // Proxy interface keyed by control, with its events parsed.
    let proxy = pkg.proxies.get("demo_light_v2").expect("proxy keyed by control");
    assert_eq!(proxy.def.events.get(&2).map(String::as_str), Some("PUSH"));

    // Device driver keyed by its own control, binding the proxy name.
    let device = pkg.proxies.get("demo_dimmer_driver").expect("device driver keyed by control");
    assert_eq!(device.binds, vec!["demo_light_v2".to_string()]);

    // Agent lands in the agents map, not proxies, and carries its command schema.
    assert!(pkg.proxies.get("control4_agent_demo").is_none());
    let agent = pkg.agents.get("control4_agent_demo").expect("agent keyed into agents map");
    assert_eq!(agent.def.commands.first().map(|c| c.name.as_str()), Some("ADD_EVENT"));
}

#[test]
fn loads_an_app_rooted_extracted_package() {
    // A freshly fetched package nests the Shared/<ver>/ tree under app/ after innoextract
    // (app/Drivers/Virtual/...), unlike an installed set. load must accept that root too.
    let tmp = TmpDir::new();
    tmp.write("app/Drivers/Virtual/demo_light_v2.c4i", PROXY_XML);
    // A Director-side file that must be ignored (the real tree has compiled .c4w binaries here).
    tmp.write("app/Director/Drivers/placeholder.txt", "not a driver");

    let pkg = MgmtPackage::load(tmp.0.as_path()).expect("load app-rooted package");
    let proxy = pkg.proxies.get("demo_light_v2").expect("proxy found under app/Drivers/Virtual");
    assert_eq!(proxy.def.events.get(&2).map(String::as_str), Some("PUSH"));
    assert_eq!(proxy.source, "app/Drivers/Virtual/demo_light_v2.c4i");
}

#[test]
fn consumer_fills_missing_names_but_keeps_director_names() {
    let tmp = TmpDir::new();
    tmp.write("Drivers/Virtual/demo_light_v2.c4i", PROXY_XML);
    let pkg = MgmtPackage::load(tmp.0.as_path()).unwrap();

    let mut cat = Catalog::default();
    // Device bound to the proxy: event 2 unnamed (as GetItems leaves it), event 100 already named
    // by Director with something we must not clobber.
    let mut dev = DeviceInfo { id: 7, proxies: vec!["demo_light_v2".into()], ..Default::default() };
    dev.events.insert(100, "DIRECTOR_NAME".into());
    cat.devices.insert(7, dev);

    let added = crate::name_proxy_events(&mut cat, &pkg);
    assert_eq!(added, 1, "only the one missing event should be filled");
    assert_eq!(cat.devices[&7].events.get(&2).map(String::as_str), Some("PUSH")); // filled
    assert_eq!(cat.devices[&7].events.get(&100).map(String::as_str), Some("DIRECTOR_NAME")); // kept
}

#[test]
fn consumer_is_a_noop_without_a_matching_proxy() {
    // No package definitions at all: a device keeps exactly what it had.
    let empty = MgmtPackage::default();
    let mut cat = Catalog::default();
    cat.devices.insert(1, DeviceInfo { id: 1, proxies: vec!["light_v2".into()], ..Default::default() });
    assert_eq!(crate::name_proxy_events(&mut cat, &empty), 0);
    assert!(cat.devices[&1].events.is_empty());
}
