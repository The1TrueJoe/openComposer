//! OS4 cross-check: package-sourced built-in proxy definitions vs a live Director.
//!
//!   cargo run -p c4-mgmt-package --example os4_xcheck -- <package_dir> [<live_host>]
//!   (live needs C4_CERT / C4_KEY, like the `live` example)
//!
//! Loads a management package with `MgmtPackage::load`, dumps the built-in proxy interfaces
//! (events/commands/conditionals) the loader extracts, and — when a live host is given —
//! connects and cross-checks the live Director's catalog devices against the package: for any
//! built-in-proxy device whose events `GetItems` returns *unnamed*, the package supplies the
//! names, and we report matches/mismatches by id.

use c4_director::Director;
use control4_soap::soap::Identity;
use c4_mgmt_package::MgmtPackage;
use std::path::Path;

fn dump_proxy(pkg: &MgmtPackage, control: &str) {
    match pkg.proxy(control) {
        None => println!("  [{control}] — not present in package"),
        Some(p) => {
            let d = &p.def;
            println!(
                "  [{control}]  source={}  events={} commands={} conditionals={} connections={} props={}",
                p.source,
                d.events.len(),
                d.commands.len(),
                d.conditionals.len(),
                d.connections.len(),
                d.properties.len(),
            );
            if !d.events.is_empty() {
                println!("    events (id = NAME):");
                for (id, name) in &d.events {
                    println!("      {id:>6} = {name}");
                }
            }
            if !d.conditionals.is_empty() {
                println!("    conditionals (id name [kind]: template):");
                for c in &d.conditionals {
                    println!(
                        "      {:>6} {} [{}]: {}",
                        c.id.map(|i| i.to_string()).unwrap_or_else(|| "-".into()),
                        c.name,
                        c.kind,
                        c.description
                    );
                }
            }
            if !d.commands.is_empty() {
                println!("    commands (NAME: template):");
                for c in &d.commands {
                    println!("      {}: {}", c.name, c.description);
                }
            }
        }
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let pkg_dir = args.next().expect("usage: os4_xcheck <package_dir> [live_host]");
    let host = args.next();

    let pkg = MgmtPackage::load(Path::new(&pkg_dir))?;
    println!(
        "== package label={} version={:?} root={}",
        pkg.label,
        pkg.version,
        pkg.root.display()
    );
    println!(
        "   loaded: {} proxies, {} agents, {} warnings",
        pkg.proxies.len(),
        pkg.agents.len(),
        pkg.warnings.len()
    );
    for w in pkg.warnings.iter().take(15) {
        println!("   warn: {w}");
    }

    // The headline built-in proxy the cross-check centers on, plus a few others if present.
    let focus = ["light_v2", "fan", "fan_v2", "tv", "relay", "aswitch", "contactsingle_v2"];
    println!("\n== focus built-in proxy interfaces (from package) ==");
    for c in &focus {
        dump_proxy(&pkg, c);
    }

    // A compact table of every proxy the package names, with interface sizes, so the reader can
    // see the full built-in surface the loader recovered from the real OS4 set.
    println!("\n== all proxies (control: ev/cmd/cond) ==");
    for (control, p) in &pkg.proxies {
        let d = &p.def;
        if !d.events.is_empty() || !d.conditionals.is_empty() {
            println!(
                "   {control}: {}ev {}cmd {}cond  (binds {:?})",
                d.events.len(),
                d.commands.len(),
                d.conditionals.len(),
                p.binds
            );
        }
    }

    if let Some(host) = host {
        let id = Identity::from_pem(
            &std::fs::read(std::env::var("C4_CERT")?)?,
            &std::fs::read(std::env::var("C4_KEY")?)?,
        )?;
        let d = Director::connect(&host, &id, None).await?;
        println!(
            "\n== LIVE {host}: {} {} (verified dialect: {}) fp {}…",
            d.info.name,
            d.info.version,
            d.info.verified_version,
            &d.info.server_fingerprint[..16]
        );
        let cat = d.catalog().await?;
        println!("   live catalog: {} devices", cat.devices.len());

        // Dump the full live DeviceInfo for the first device bound to each focus proxy, so we can
        // see exactly what a live built-in-proxy device's GetItems devicedata actually carries.
        let mut seen: std::collections::BTreeSet<&str> = Default::default();
        for (id, dev) in &cat.devices {
            for proxy in &dev.proxies {
                if focus.contains(&proxy.as_str()) && seen.insert(proxy.as_str()) {
                    println!(
                        "   live sample item {id} ({proxy}): driver={:?} events={} commands={} conditionals={} connections={} props={} actions={}",
                        dev.driver_name,
                        dev.events.len(),
                        dev.commands.len(),
                        dev.conditionals.len(),
                        dev.connections.len(),
                        dev.properties.len(),
                        dev.actions.len(),
                    );
                }
            }
        }

        let mut compared = 0usize;
        for (id, dev) in &cat.devices {
            // A built-in-proxy device: it binds a proxy the package defines, and GetItems left
            // some of its event ids unnamed. Cross-check those ids against the package.
            for proxy in &dev.proxies {
                let Some(pdef) = pkg.proxy(proxy) else { continue };
                compared += 1;
                let mut named = 0;
                let mut missing = Vec::new();
                for (eid, live_name) in &dev.events {
                    match pdef.def.events.get(eid) {
                        Some(_) if live_name.is_empty() => named += 1,
                        Some(pkg_name) if live_name != pkg_name => {
                            missing.push(format!("id {eid}: live={live_name:?} pkg={pkg_name:?}"))
                        }
                        Some(_) => {}
                        None => missing.push(format!("id {eid}: live={live_name:?} NOT in package")),
                    }
                }
                println!(
                    "   item {id} binds {proxy}: live events={} pkg-named {named} mismatches {}",
                    dev.events.len(),
                    missing.len()
                );
                for m in missing.iter().take(10) {
                    println!("      {m}");
                }
            }
        }
        if compared == 0 {
            println!(
                "   (no live device binds a package proxy — bare Director with an empty project; \
                 a device-level id cross-check needs a populated project)"
            );
        }
    }

    Ok(())
}
