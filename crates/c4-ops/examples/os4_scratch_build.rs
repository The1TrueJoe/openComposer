//! OS4 from-scratch create-project verification: against an **empty bare** Virtual Director,
//! build site → building → floor → room → device using openComposer's own ops, exactly as
//! Composer does on a blank project, and re-read GetItems after each call to prove the item
//! actually lands (not just a non-error reply).
//!
//!   OS4_WRITE_PROBE=1 C4_CERT=… C4_KEY=… \
//!     cargo run -p c4-ops --example os4_scratch_build -- <host> [<driver.c4z>]
//!
//! This is the live check behind "OS4 write support": a blank project has no site/building/
//! floor/room to copy a template from, so AddLocation/AddRoom fall back to the built-in
//! `FALLBACK_*` bodies in `ops.rs`. It confirms a real 4.3.0 Director accepts those minimal
//! bodies, uses the same item type codes (2/3/4/8), and returns the bare new id AddItem expects.
//!
//! THIS WRITES — disposable Virtual Director only; it refuses to run without OS4_WRITE_PROBE=1.

use c4_project::ItemKind;
use c4_ops::{template_for, LocationKind, Op};
use c4_director::Director;
use control4_soap::soap::Identity;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    if std::env::var("OS4_WRITE_PROBE").ok().as_deref() != Some("1") {
        eprintln!("refusing to run: this example WRITES. Set OS4_WRITE_PROBE=1 (Virtual Director only).");
        std::process::exit(2);
    }
    let mut args = std::env::args().skip(1);
    let host = args.next().expect("usage: os4_scratch_build <host> [driver]");
    let driver = args.next().unwrap_or_else(|| "control4_thermostat_c4therm.c4z".into());

    let id = Identity::from_pem(
        &std::fs::read(std::env::var("C4_CERT")?)?,
        &std::fs::read(std::env::var("C4_KEY")?)?,
    )?;
    let d = Director::connect(&host, &id, None).await?;
    println!("== {host}: {} {} (verified dialect: {})", d.info.name, d.info.version, d.info.verified_version);

    let start = c4_ops::snapshot::Snapshot::read(&d).await?;
    let root = start
        .project
        .items
        .values()
        .find(|i| i.kind == ItemKind::Project)
        .map(|i| i.id)
        .expect("no project root item");
    println!("   start: {} items (empty project), root id {root}", start.project.items.len());

    // Apply one op the way the app does: template_for(catalog, op) then op.apply, and re-read.
    // Returns the id of the newly created item of `want` kind.
    async fn step(d: &Director, op: Op, want: ItemKind, label: &str) -> Result<u32, Box<dyn std::error::Error>> {
        let cat = d.catalog().await?;
        let tmpl = template_for(&cat, &op);
        let is_fallback = tmpl.map(|t| t.contains(".gif") || t.contains("roomdevice.c4i")).unwrap_or(false);
        let before: std::collections::BTreeSet<u32> = c4_ops::snapshot::Snapshot::read(&d).await?.project.items.keys().copied().collect();
        let applied = op.apply(d, tmpl).await?;
        let snap = c4_ops::snapshot::Snapshot::read(&d).await?;
        // The new item of the wanted kind that wasn't there before.
        let new = snap
            .project
            .items
            .values()
            .find(|i| i.kind == want && !before.contains(&i.id));
        match new {
            Some(it) => {
                println!(
                    "   {label}: {} (template={}) → reply ids {:?}; landed id {} kind {:?}(code {}) parent {:?}",
                    if is_fallback { "FALLBACK body" } else { "captured template" },
                    tmpl.map(|_| "set").unwrap_or("none"),
                    applied.created,
                    it.id,
                    it.kind,
                    it.kind.code(),
                    it.parent,
                );
                Ok(it.id)
            }
            None => Err(format!("{label}: item did not land (reply ids {:?})", applied.created).into()),
        }
    }

    let site = step(&d, Op::AddLocation { parent: root, kind: LocationKind::Site, name: "oC Test Site".into() }, ItemKind::Site, "AddLocation site").await?;
    let bldg = step(&d, Op::AddLocation { parent: site, kind: LocationKind::Building, name: "oC Test Building".into() }, ItemKind::Building, "AddLocation building").await?;
    let floor = step(&d, Op::AddLocation { parent: bldg, kind: LocationKind::Floor, name: "oC Test Floor".into() }, ItemKind::Floor, "AddLocation floor").await?;
    let room = step(&d, Op::AddRoom { floor, name: "oC Test Room".into() }, ItemKind::Room, "AddRoom").await?;
    let device = step(&d, Op::AddDevice { room, name: "oC Test Device".into(), driver: driver.clone() }, ItemKind::Device, "AddDevice").await?;

    // Prove the whole chain is connected parent→child in a fresh read.
    let snap = c4_ops::snapshot::Snapshot::read(&d).await?;
    let p = &snap.project;
    let par = |id: u32| p.items.get(&id).and_then(|i| i.parent);
    let chain_ok = par(site) == Some(root)
        && par(bldg) == Some(site)
        && par(floor) == Some(bldg)
        && par(room) == Some(floor)
        && par(device) == Some(room);
    println!("\n   TREE: root {root} → site {site} → building {bldg} → floor {floor} → room {room} → device {device}");
    println!("   chain intact in fresh GetItems: {chain_ok}  (project now {} items)", p.items.len());
    if !chain_ok {
        return Err("hierarchy not connected as expected".into());
    }

    // Clean up: remove the site; report whether Director cascades the subtree.
    Op::RemoveItem { id: site }.apply(&d, None).await?;
    let after = c4_ops::snapshot::Snapshot::read(&d).await?;
    let remaining: Vec<u32> = [site, bldg, floor, room, device].into_iter().filter(|id| after.project.items.contains_key(id)).collect();
    println!("   cleanup RemoveItem site {site}: remaining probe items {remaining:?} ({} items left)", after.project.items.len());
    for id in remaining {
        let _ = Op::RemoveItem { id }.apply(&d, None).await;
    }
    let final_snap = c4_ops::snapshot::Snapshot::read(&d).await?;
    println!("   final: {} items", final_snap.project.items.len());
    Ok(())
}
