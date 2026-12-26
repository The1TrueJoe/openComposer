//! Read-only smoke test against real Directors.
//!
//!   C4_CERT=client.pem C4_KEY=client.key cargo run -p opencomposer-core --example live -- <host> [<other-host>]
//!
//! Connects, snapshots, reads the driver catalog, discovered devices and Zigbee nodes,
//! and with a second host prints the semantic diff between the two projects.

use c4_ops::diff::{DiffOptions, diff};
use c4_director::ZigbeeQuery;
use c4_director::Director;
use control4_soap::soap::Identity;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let hosts: Vec<String> = std::env::args().skip(1).collect();
    let id = Identity::from_pem(&std::fs::read(std::env::var("C4_CERT")?)?, &std::fs::read(std::env::var("C4_KEY")?)?)?;
    let mut snaps = Vec::new();
    for host in &hosts {
        let t = std::time::Instant::now();
        let d = Director::connect(host, &id, None).await?;
        println!("== {host}: {} {} (verified dialect: {}) fp {}…", d.info.name, d.info.version, d.info.verified_version, &d.info.server_fingerprint[..16]);
        let s = c4_ops::snapshot::Snapshot::read(&d).await?;
        let p = &s.project;
        println!("   snapshot: {} items, {} connections, {} network, {} variables, {} events with code  ({:?})",
            p.items.len(), p.bindings.len(), p.network_bindings.len(), p.variables.len(), p.programming.len(), t.elapsed());
        let cat = d.catalog().await?;
        let names = cat.names();
        println!("   catalog: {} driver definitions, {} connection names, room template: {}", cat.devices.len(), names.connections.len(), cat.room_template.is_some());
        let phys = d.physical_devices().await?;
        println!("   discovered: {} physical devices, e.g. {:?}", phys.len(), phys.first().map(|p| (&p.device_type, &p.address)));
        match d.zigbee(None, ZigbeeQuery::Nodes).await {
            Ok(v) => println!("   zigbee nodes: count={}", v["count"]),
            Err(e) => println!("   zigbee: {e}"),
        }
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_secs() as i64;
        for server in d.zigbee_servers().await {
            let mut m = d.zigbee_mesh(server, now).await;
            opencomposer_core::zigbee_status::attach_devices(&mut m, p);
            println!("   zigbee mesh {} ({}): channel {:?}, {} access points, {} nodes ({} identified){}", m.server, m.name,
                m.channel, m.zaps.len(), m.nodes.len(), m.nodes.iter().filter(|n| n.device.is_some()).count(),
                if m.errors.is_empty() { String::new() } else { format!(", errors: {:?}", m.errors) });
        }
        snaps.push((host.clone(), s, names));
    }
    if let [(ha, a, _), (hb, b, names)] = snaps.as_slice() {
        let d = diff(&a.project, &b.project, &a.agents, &b.agents, names, DiffOptions::default());
        println!("\n== diff {ha} → {hb}: +{} -{} ~{}", d.summary.added, d.summary.removed, d.summary.changed);
        for c in d.changes.iter().take(25) {
            println!("   {}", serde_json::to_string(c)?.chars().take(220).collect::<String>());
        }
    }
    Ok(())
}
