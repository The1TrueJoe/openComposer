//! Naming the devices on each Zigbee mesh from the project, and the project-wide overview
//! (Composer's Zigbee Network view and Zigbee Health page). Reading the zserver's answers, and
//! keeping the mesh keys out of them, is the `c4_zigbee` crate; this is the part that needs the
//! project model.

use serde::Serialize;

use c4_zigbee::{DeviceRef, Health, Node};
// What director.rs reaches as `crate::zigbee_status::…`, until it imports c4_zigbee itself.
pub(crate) use c4_zigbee::{Mesh, apply_mesh, parse_nodes, parse_server, parse_servers, parse_zap_info, parse_zaps, redact_json, redact_text, reply_text};

/// Name the project devices bound to each node and access point (by Zigbee address).
pub fn attach_devices(m: &mut Mesh, project: &crate::Project) {
    let find = |eui: &str| {
        project
            .network_bindings
            .iter()
            .find(|b| b.address_type == 3 && b.address.eq_ignore_ascii_case(eui))
            .map(|b| DeviceRef { binding: Some(b.binding), ..device_ref(project, b.device) })
    };
    for n in &mut m.nodes {
        n.device = find(&n.eui);
    }
    for z in &mut m.zaps {
        // An access point is a controller's own radio, which no Zigbee binding names. The
        // coordinator is the server's own radio (Composer's Zigbee settings call it the "ZAP
        // coordinator" and list it under the server). ponytail: a mesh with extra,
        // non-coordinator access points on other controllers leaves those unnamed; matching
        // their IP to the controllers' network connections would name them.
        z.device = find(&z.eui).or_else(|| {
            z.coordinator.then(|| DeviceRef { name: controller_name(project, m.server), ..device_ref(project, m.server) })
        });
    }
    m.name = controller_name(project, m.server);
    m.room = project.room_of(m.server).map(|r| r.name.clone());
}

/// A controller device keeps its driver's generic name ("Control4 EA-1"); the dealer's name
/// for it ("Front EA-1") is on its `controller.c4i` proxy, which is what Composer shows.
fn controller_name(p: &crate::Project, id: u32) -> String {
    p.item(id)
        .and_then(|d| d.children.iter().filter_map(|c| p.item(*c)).find(|c| c.driver.as_deref().is_some_and(|f| f.eq_ignore_ascii_case("controller.c4i"))))
        .map(|c| c.name.clone())
        .unwrap_or_else(|| p.name_of(id))
}

fn device_ref(p: &crate::Project, id: u32) -> DeviceRef {
    DeviceRef { id, name: p.name_of(id), room: p.room_of(id).map(|r| r.name.clone()), binding: None }
}

/// Every mesh in the project, counted and checked.
#[derive(Clone, Debug, Default, Serialize, schemars::JsonSchema)]
pub struct Overview {
    pub meshes: Vec<Mesh>,
    pub summary: Summary,
    /// Project devices with a Zigbee address that no mesh reports (removed from the mesh,
    /// or never joined). Left empty when a mesh didn't answer, since it could be on that one.
    pub not_on_any_mesh: Vec<Unjoined>,
    /// Things worth a look across meshes, in words.
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug, Default, Serialize, schemars::JsonSchema)]
pub struct Summary {
    pub meshes: usize,
    pub nodes: usize,
    /// Nodes a project device is bound to (Composer's "Identified").
    pub identified: usize,
    pub online: usize,
    pub healthy: usize,
    pub warning: usize,
    pub critical: usize,
}

#[derive(Clone, Debug, Default, Serialize, schemars::JsonSchema)]
pub struct Unjoined {
    pub device: DeviceRef,
    pub address: String,
    pub product: String,
}

/// Composer's Zigbee view recommends staying under this many nodes on one mesh.
const MESH_NODE_LIMIT: usize = 70;

/// Name the devices on every mesh and add up the whole picture.
pub fn overview(mut meshes: Vec<Mesh>, project: &crate::Project) -> Overview {
    for m in &mut meshes {
        attach_devices(m, project);
    }
    let nodes: Vec<&Node> = meshes.iter().flat_map(|m| &m.nodes).collect();
    let count = |h: Health| nodes.iter().filter(|n| n.health == h).count();
    let summary = Summary {
        meshes: meshes.len(),
        nodes: nodes.len(),
        identified: nodes.iter().filter(|n| n.device.is_some()).count(),
        online: nodes.iter().filter(|n| n.online).count(),
        healthy: count(Health::Healthy),
        warning: count(Health::Warning),
        critical: count(Health::Critical),
    };
    let all_answered = meshes.iter().all(|m| !m.errors.iter().any(|e| e.starts_with("nodes")));
    let not_on_any_mesh = if all_answered {
        project
            .network_bindings
            .iter()
            .filter(|b| b.address_type == 3 && !b.address.is_empty())
            .filter(|b| !nodes.iter().any(|n| n.eui.eq_ignore_ascii_case(&b.address)))
            .map(|b| Unjoined { device: DeviceRef { binding: Some(b.binding), ..device_ref(project, b.device) }, address: b.address.clone(), product: b.search_type.clone() })
            .collect()
    } else {
        vec![]
    };
    let mut warnings = vec![];
    for (i, a) in meshes.iter().enumerate() {
        if let Some(b) = meshes[i + 1..].iter().find(|b| b.channel.is_some() && b.channel == a.channel) {
            warnings.push(format!("{} and {} are both on Zigbee channel {}; meshes nearby work better on different channels.",
                a.name, b.name, a.channel.unwrap_or_default()));
        }
        if a.nodes.len() >= MESH_NODE_LIMIT {
            warnings.push(format!("{}'s mesh has {} nodes; keep a mesh under {MESH_NODE_LIMIT}.", a.name, a.nodes.len()));
        }
        if let Some(e) = a.errors.first() {
            warnings.push(format!("{} didn't answer every Zigbee read ({e}).", a.name));
        }
    }
    Overview { meshes, summary, not_on_any_mesh, warnings }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overview_names_devices_and_finds_the_missing() {
        let mut p = crate::Project::default();
        let nb = |device: u32, address: &str| crate::model::NetworkBinding {
            device, binding: 6001, address_type: 3, address: address.into(), uuid: address.into(),
            search_type: "c4:control4_sr250b:C4-SR250B".into(), status: "online".into(),
        };
        p.network_bindings = vec![nb(46, "000fff00004f8987"), nb(99, "000fff0000aaaaaa")];
        let nodes = vec![Node { eui: "000fff00004f8987".into(), online: true, ..Default::default() }];
        let a = Mesh { server: 30, channel: Some(24), nodes, ..Default::default() };
        let b = Mesh { server: 1005, channel: Some(24), ..Default::default() };
        let o = overview(vec![a, b], &p);
        assert_eq!(o.meshes[0].nodes[0].device.as_ref().map(|d| (d.id, d.binding)), Some((46, Some(6001))));
        assert_eq!((o.summary.nodes, o.summary.identified, o.summary.healthy), (1, 1, 1));
        assert_eq!(o.not_on_any_mesh.len(), 1);
        assert_eq!(o.not_on_any_mesh[0].device.id, 99);
        assert!(o.warnings.iter().any(|w| w.contains("channel 24")), "{:?}", o.warnings);
    }
}
