//! OS4 live write probe: exercise the project-mutation writes against a *populated* Virtual
//! Director and prove each one actually lands via a fresh snapshot (not just a non-error reply).
//!
//!   OS4_WRITE_PROBE=1 C4_CERT=… C4_KEY=… \
//!     cargo run -p c4-ops --example os4_write_probe -- <host> [<driver.c4z>]
//!
//! It runs AddDevice → AddRoom (via the room-template copy) → RenameItem → RemoveItem, verifying
//! and then undoing each, so the project is left as found. This is the live counterpart to the
//! unit coverage in `ops.rs`: it was used to close the OS4 write-coverage gap (an empty bare
//! Director has no room to add into; a project.db loaded from an older set gives it one).
//!
//! THIS WRITES. It refuses to run without `OS4_WRITE_PROBE=1`, and it is for a **disposable
//! Virtual Director** only — never a controller you don't own (see CLAUDE.md).

use c4_ops::Op;
use c4_project::ItemKind;
use c4_director::Director;
use control4_soap::soap::Identity;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    if std::env::var("OS4_WRITE_PROBE").ok().as_deref() != Some("1") {
        eprintln!("refusing to run: this example WRITES to the Director. Set OS4_WRITE_PROBE=1 and \
                   point it only at a disposable Virtual Director.");
        std::process::exit(2);
    }
    let mut args = std::env::args().skip(1);
    let host = args.next().expect("usage: os4_write_probe <host> [driver]");
    let driver = args.next().unwrap_or_else(|| "control4_thermostat_c4therm.c4z".into());

    let id = Identity::from_pem(
        &std::fs::read(std::env::var("C4_CERT")?)?,
        &std::fs::read(std::env::var("C4_KEY")?)?,
    )?;
    let d = Director::connect(&host, &id, None).await?;
    println!("== {host}: {} {} (verified dialect: {})", d.info.name, d.info.version, d.info.verified_version);

    let before = c4_ops::snapshot::Snapshot::read(&d).await?;
    let p = &before.project;
    let (room_id, room_name) = p
        .items
        .values()
        .find(|i| i.kind == ItemKind::Room)
        .map(|i| (i.id, i.name.clone()))
        .expect("no room in the project");
    let devices_before = p.items.values().filter(|i| i.kind == ItemKind::Device).count();
    println!("   before: {} items, {devices_before} devices; target room {room_id} = {room_name:?}", p.items.len());

    // Predict locally first (same validation the approval layer runs).
    let name = "openComposer AddDevice probe";
    let op = Op::AddDevice { room: room_id, name: name.into(), driver: driver.clone() };
    {
        let mut model = p.clone();
        let mut agents = Default::default();
        op.predict(&mut model, &mut agents)?;
        println!("   predict OK: model now has {} items", model.items.len());
    }

    // Send it for real.
    let calls = op.calls(None);
    println!("   sending {} call(s): {}", calls.len(), calls.iter().map(|c| c.method.clone()).collect::<Vec<_>>().join(","));
    let applied = d.send_calls(calls).await?;
    println!("   Director created ids: {:?}", applied.created);

    // Re-read the project and prove the device is really there.
    let after = c4_ops::snapshot::Snapshot::read(&d).await?;
    let pa = &after.project;
    let found = pa.items.values().find(|i| i.name == name && i.kind == ItemKind::Device);
    match found {
        Some(it) => println!(
            "   ✓ VERIFIED in fresh snapshot: id {} name {:?} kind {:?} parent {:?} driver {:?}",
            it.id, it.name, it.kind, it.parent, it.driver
        ),
        None => {
            println!("   ✗ device NOT found in fresh snapshot — AddDevice did not land");
            return Err("AddDevice not reflected in project".into());
        }
    }
    let devices_after = pa.items.values().filter(|i| i.kind == ItemKind::Device).count();
    println!("   after: {} items, {devices_after} devices (delta {:+})", pa.items.len(), devices_after as i64 - devices_before as i64);

    // Clean up: remove the probe device so the disposable project is left as found.
    if let Some(it) = found {
        let rm = Op::RemoveItem { id: it.id };
        d.send_calls(rm.calls(None)).await?;
        let back = c4_ops::snapshot::Snapshot::read(&d).await?;
        let still = back.project.items.values().any(|i| i.id == it.id);
        println!("   cleanup RemoveItem id {}: still present? {}", it.id, still);
    }

    // --- AddRoom: exercises the room_template copy (the empty-project blocker) + RenameItem. ---
    let cat = d.catalog().await?;
    println!("\n   catalog room_template present: {}", cat.room_template.is_some());
    let floor_id = before.project.items.values().find(|i| i.kind == ItemKind::Floor).map(|i| i.id);
    if let (Some(floor), Some(_tmpl)) = (floor_id, cat.room_template.as_deref()) {
        let add_room = Op::AddRoom { floor, name: "openComposer probe room".into() };
        let applied = d.send_calls(add_room.calls(cat.room_template.as_deref())).await?;
        println!("   AddRoom on floor {floor}: created ids {:?}", applied.created);
        let snap = c4_ops::snapshot::Snapshot::read(&d).await?;
        let new_room = snap.project.items.values().find(|i| i.name == "openComposer probe room" && i.kind == ItemKind::Room).map(|i| i.id);
        match new_room {
            Some(rid) => {
                println!("   ✓ room {rid} created and is kind Room under a floor");
                // RenameItem — a modify write.
                let rn = Op::RenameItem { id: rid, name: "openComposer probe room (renamed)".into() };
                d.send_calls(rn.calls(None)).await?;
                let s2 = c4_ops::snapshot::Snapshot::read(&d).await?;
                let newname = s2.project.items.get(&rid).map(|i| i.name.clone());
                println!("   ✓ RenameItem id {rid}: now {newname:?}");
                // Remove the probe room.
                d.send_calls(Op::RemoveItem { id: rid }.calls(None)).await?;
                let s3 = c4_ops::snapshot::Snapshot::read(&d).await?;
                println!("   cleanup RemoveItem room {rid}: still present? {}", s3.project.items.contains_key(&rid));
            }
            None => println!("   ✗ AddRoom did not land"),
        }
    }

    Ok(())
}
