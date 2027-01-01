//! Compact JSON views of a project for assistants and the UI.
//!
//! A snapshot is large (1.5 MB of XML for a typical house), so these shape it into
//! what a question needs: the room tree, one item in depth, the connection list.
//! Credential-like property values are masked here, at the boundary.

use c4_project::catalog::{Catalog, ConnectionDef, DeviceInfo};
use c4_project::{CodeItem, ItemKind, REDACTED, is_sensitive_property, event_key};
use c4_project::Project;
use serde_json::{Value, json};

fn masked(name: &str, value: &str) -> String {
    if is_sensitive_property(name) && !value.is_empty() { REDACTED.into() } else { value.into() }
}

fn short_item(p: &Project, id: u32) -> Value {
    match p.item(id) {
        Some(i) => json!({ "id": id, "name": p.name_of(id), "kind": i.kind.label(), "driver": i.driver }),
        None => json!({ "id": id, "name": format!("#{id}") }),
    }
}

/// A room's navigator menus (Watch, Listen, Lights…): every device each menu can list, whether
/// the room hides it, in the menu's order. From the room's stored lists; None if it isn't a room.
pub fn navigator(p: &Project, room: u32) -> Option<Value> {
    let r = p.item(room).filter(|i| i.kind == ItemKind::Room)?;
    let empty = Default::default();
    let lists = p.rooms.get(&room).unwrap_or(&empty);
    let known = c4_project::ROOM_MENUS.iter().map(|(k, _)| *k);
    let extra = lists.lists.keys().map(String::as_str).filter(|k| !c4_project::ROOM_MENUS.iter().any(|(m, _)| m == k));
    let menus: Vec<Value> = known
        .chain(extra)
        .map(|list| {
            let mut entries: Vec<(u32, String, Value)> = lists
                .lists
                .get(list)
                .into_iter()
                .flatten()
                .filter_map(|e| {
                    let it = p.item(e.device)?;
                    let name = p.name_of(e.device);
                    Some((e.order, name.clone(), json!({ "id": e.device, "name": name, "kind": it.kind.label(), "driver": it.driver,
                        "room": p.room_of(e.device).map(|x| x.name.clone()), "room_id": p.room_of(e.device).map(|x| x.id), "hidden": e.hidden,
                        "order": (e.order != u32::MAX).then_some(e.order) })))
                })
                .collect();
            // Hand-ordered entries first, in their order; the rest by name, as navigators list them.
            entries.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.to_lowercase().cmp(&b.1.to_lowercase())));
            json!({ "list": list, "label": c4_project::room_menu_label(list), "entries": entries.into_iter().map(|e| e.2).collect::<Vec<_>>() })
        })
        .collect();
    Some(json!({ "room": room, "name": r.name, "hidden": lists.hidden, "stored": p.rooms.contains_key(&room), "menus": menus }))
}

/// Rooms with their devices (proxies folded away), plus agents and counts.
pub fn overview(p: &Project) -> Value {
    let mut rooms = Vec::new();
    for room in p.items.values().filter(|i| i.kind == ItemKind::Room) {
        let devices: Vec<Value> = room
            .children
            .iter()
            .filter_map(|c| p.item(*c))
            .filter(|d| d.kind == ItemKind::Device)
            .map(|d| json!({ "id": d.id, "name": p.name_of(d.id), "driver": d.driver }))
            .collect();
        let location: Vec<String> = p.ancestors(room.id).iter().map(|a| a.name.clone()).collect();
        rooms.push(json!({ "id": room.id, "name": room.name, "location": location.join(" › "), "devices": devices }));
    }
    let agents: Vec<Value> = p
        .items
        .values()
        .filter(|i| i.kind == ItemKind::Agent)
        .map(|a| json!({ "id": a.id, "name": a.name, "driver": a.driver }))
        .collect();
    let count = |k: ItemKind| p.items.values().filter(|i| i.kind == k).count();
    json!({
        "project": p.name,
        "counts": {
            "rooms": count(ItemKind::Room), "devices": count(ItemKind::Device), "agents": count(ItemKind::Agent),
            "connections": p.bindings.len(), "network_bindings": p.network_bindings.len(),
            "events_with_programming": p.programming.len(),
        },
        "rooms": rooms,
        "agents": agents,
    })
}

/// The site/building/floor/room/device tree, for the UI's project pane.
pub fn tree(p: &Project) -> Value {
    fn node(p: &Project, id: u32) -> Value {
        let it = &p.items[&id];
        // A device's only proxy is the device as far as anyone is concerned: fold it in.
        let sole = p.sole_proxy(id).map(|x| x.id);
        let children: Vec<Value> =
            it.children.iter().filter(|c| p.items.contains_key(c) && Some(**c) != sole).map(|c| node(p, *c)).collect();
        json!({ "id": id, "name": p.name_of(id), "kind": it.kind.label(), "driver": it.driver, "proxy": sole,
            "children": children })
    }
    match p.root {
        Some(r) => node(p, r),
        None => json!(null),
    }
}

/// Search items by name, driver file or room.
pub fn find(p: &Project, query: &str, kind: Option<&str>) -> Value {
    let q = query.to_lowercase();
    let hits: Vec<Value> = p
        .items
        .values()
        .filter(|i| kind.is_none_or(|k| i.kind.label() == k))
        .filter(|i| {
            q.is_empty()
                || i.name.to_lowercase().contains(&q)
                || p.name_of(i.id).to_lowercase().contains(&q)
                || i.driver.as_deref().is_some_and(|d| d.to_lowercase().contains(&q))
                || p.room_of(i.id).is_some_and(|r| r.name.to_lowercase().contains(&q))
        })
        .take(100)
        .map(|i| json!({ "id": i.id, "name": p.name_of(i.id), "kind": i.kind.label(), "driver": i.driver, "path": p.path(i.id) }))
        .collect();
    json!({ "matches": hits })
}

fn device_info(d: &DeviceInfo) -> Value {
    json!({
        "manufacturer": d.manufacturer, "model": d.model, "driver_name": d.driver_name,
        "version": d.version, "control_method": d.control_method, "search_type": d.search_type,
        "proxies": d.proxies, "capabilities": d.capabilities,
    })
}

/// Combo drivers can repeat a proxy's connection in their own definition.
/// Binding numbers can also be reused for different connections on the two items.
pub(crate) fn proxy_connection_owner(
    p: &Project, cat: &Catalog, device: u32, connection: &ConnectionDef, class: &str,
) -> Option<u32> {
    p.item(device)?.children.iter().copied().find(|id| {
        p.item(*id).is_some_and(|item| item.kind == ItemKind::Proxy)
            && cat.devices.get(id).is_some_and(|proxy| {
                proxy.connections.iter().any(|candidate| {
                    candidate.id == connection.id
                        && candidate.consumer == connection.consumer
                        && candidate.conn_type == connection.conn_type
                        && candidate.classes.iter().any(|name| name.eq_ignore_ascii_case(class))
                })
            })
    })
}

/// Several subdriver proxies of one device can each declare the same physical connection (same id,
/// side, type and class) — a Roku's HDMI out shows up once per subdriver. Only one should carry it:
/// the proxy that's actually wired, else the lowest id, so the port is listed once, not two or
/// three times. Returns that owner when `device` is a proxy whose siblings repeat the connection,
/// and `None` when there's nothing to merge (one declarer, or `device` isn't a proxy).
fn subdriver_connection_owner(
    p: &Project, cat: &Catalog, device: u32, connection: &ConnectionDef, class: &str,
) -> Option<u32> {
    let item = p.item(device)?;
    if item.kind != ItemKind::Proxy {
        return None;
    }
    // Standalone proxies in the same room each own their ports, even when their
    // drivers use identical binding numbers and classes.
    let parent = p.item(item.parent?)?;
    if parent.kind != ItemKind::Device {
        return None;
    }
    let declares = |id: u32| {
        cat.devices.get(&id).is_some_and(|d| {
            d.connections.iter().any(|candidate| {
                candidate.id == connection.id
                    && candidate.consumer == connection.consumer
                    && candidate.conn_type == connection.conn_type
                    && candidate.classes.iter().any(|name| name.eq_ignore_ascii_case(class))
            })
        })
    };
    let siblings: Vec<u32> = parent.children.iter().copied()
        .filter(|id| p.item(*id).is_some_and(|i| i.kind == ItemKind::Proxy) && declares(*id))
        .collect();
    if siblings.len() <= 1 {
        return None;
    }
    // The one with the real wiring keeps the connection and its peers; the rest are phantom copies.
    let wired = siblings.iter().copied().find(|&id| {
        p.bindings.iter().any(|b| {
            (b.consumer_device == id && b.consumer_binding == connection.id)
                || (b.provider_device == id && b.provider_binding == connection.id)
        })
    });
    Some(wired.unwrap_or_else(|| siblings.iter().copied().min().unwrap()))
}

#[test]
fn matching_proxy_ports_are_shared_only_under_one_device() {
    use c4_project::Item;

    let mut project = Project::default();
    let mut catalog = Catalog::default();
    for id in 1..=3 {
        project.items.insert(id, Item {
            id, name: format!("Item {id}"), driver: None, properties: Default::default(),
            kind: if id == 1 { ItemKind::Room } else { ItemKind::Proxy },
            parent: (id != 1).then_some(1),
            children: if id == 1 { vec![2, 3] } else { vec![] },
        });
        if id != 1 {
            catalog.devices.insert(id, DeviceInfo {
                id,
                connections: vec![ConnectionDef {
                    id: 100, name: "Relay".into(), consumer: false, conn_type: 1, classes: vec!["RELAY".into()],
                }],
                ..Default::default()
            });
        }
    }
    assert_eq!(connections_of(&project, &catalog, 2).len(), 1);
    assert_eq!(connections_of(&project, &catalog, 3).len(), 1);

    project.items.get_mut(&1).unwrap().kind = ItemKind::Device;
    assert_eq!(connections_of(&project, &catalog, 2).len(), 1);
    assert!(connections_of(&project, &catalog, 3).is_empty());
}

/// Connection definitions of one item, with what each is connected to.
fn connections_of(p: &Project, cat: &Catalog, id: u32) -> Vec<Value> {
    let Some(info) = cat.devices.get(&id) else { return vec![] };
    let names = cat.names();
    info.connections
        .iter()
        // Type 4 (ids 6000-6999) is how the device is reached on the network — what
        // `add_network_binding` identifies, not something to wire. See `network_connections`.
        .filter(|c| c.conn_type != 4)
        .filter_map(|c| {
            let classes: Vec<_> = c.classes.iter()
                .filter(|class| proxy_connection_owner(p, cat, id, c, class).is_none()
                    && subdriver_connection_owner(p, cat, id, c, class).is_none_or(|owner| owner == id))
                .collect();
            if !c.classes.is_empty() && classes.is_empty() {
                return None;
            }
            let peers: Vec<Value> = p
                .bindings
                .iter()
                .filter_map(|b| {
                    if b.consumer_device == id && b.consumer_binding == c.id {
                        Some(json!({ "device": short_item(p, b.provider_device), "binding": b.provider_binding,
                            "connection": names.connection(b.provider_device, b.provider_binding), "classes": b.classes }))
                    } else if b.provider_device == id && b.provider_binding == c.id {
                        Some(json!({ "device": short_item(p, b.consumer_device), "binding": b.consumer_binding,
                            "connection": b.consumer_name, "classes": b.classes }))
                    } else {
                        None
                    }
                })
                .collect();
            Some(json!({ "id": c.id, "name": c.name, "role": if c.consumer { "input" } else { "output" }, "type": c.conn_type,
                "classes": classes, "connected_to": peers }))
        })
        .collect()
}

fn code_lines(p: &Project, code: &[CodeItem], depth: usize, out: &mut Vec<Value>) {
    for c in code {
        // The command and its parameters, so a line can be re-added elsewhere (moved).
        let (command, params) = c4_ops::program::code_command(c).unzip();
        out.push(json!({ "depth": depth, "text": c4_ops::program::code_text(c, p), "enabled": c.enabled, "id": c.id, "target": c.device,
            "kind": c.kind, "role": c4_ops::program::role(c), "display": c.display, "command": command,
            "params": params.unwrap_or_default(),
            // What an If/While tests and a Delay/comment holds, so a line can be edited in place.
            "condition": c4_ops::program::parse_condition(c), "control": c4_ops::program::parse_control(c),
            // An If's AND/OR parts in order (an AND or OR, then a test…), and its own test without them.
            "head": (!c.expression.is_empty()).then(|| c4_ops::program::render(&c.display, c.device, p)),
            "parts": c.expression.iter().map(|x| json!({ "id": x.id, "kind": x.kind, "text": c4_ops::program::code_text(x, p), "target": x.device,
                "operator": c4_ops::program::Joiner::of(x), "condition": c4_ops::program::parse_condition(x) })).collect::<Vec<_>>() }));
        code_lines(p, &c.children, depth + 1, out);
    }
}

/// Devices running the given driver files (any driver when `files` is empty), with the version
/// Director reports and the named properties.
pub fn instances(p: &Project, cat: &Catalog, files: &[String], properties: &[String]) -> Value {
    let rows: Vec<Value> = p
        .items
        .values()
        .filter_map(|it| {
            let driver = it.driver.as_deref()?;
            if !files.is_empty() && !files.iter().any(|f| f.eq_ignore_ascii_case(driver)) {
                return None;
            }
            if files.is_empty() && !driver.to_ascii_lowercase().ends_with(".c4z") {
                return None;
            }
            let info = cat.devices.get(&it.id);
            let props: serde_json::Map<String, Value> = properties
                .iter()
                .map(|n| {
                    let v = it.properties.get(n).cloned().or_else(|| {
                        info.and_then(|d| d.properties.iter().find(|def| &def.name == n)).and_then(|def| def.default.clone())
                    });
                    (n.clone(), v.map(|v| Value::String(masked(n, &v))).unwrap_or(Value::Null))
                })
                .collect();
            Some(json!({ "id": it.id, "name": p.name_of(it.id), "room": p.room_of(it.id).map(|r| r.name.clone()),
                "driver": driver, "version": info.map(|d| d.version.clone()), "properties": props }))
        })
        .collect();
    Value::Array(rows)
}

/// Everything about one item: driver, properties (with schema), connections, network
/// identity, variables, events with their programming, and child proxies.
pub fn item(p: &Project, cat: &Catalog, id: u32, runtime_lists: &std::collections::BTreeMap<String, Vec<String>>) -> Option<Value> {
    let it = p.item(id)?;
    let info = cat.devices.get(&id);
    let properties: Vec<Value> = match info {
        Some(d) if !d.properties.is_empty() => d
            .properties
            .iter()
            .map(|def| {
                let v = it.properties.get(&def.name).cloned().or_else(|| def.default.clone()).unwrap_or_default();
                // A DYNAMIC_LIST's choices aren't in the catalog; use what the driver published.
                let options = if def.items.is_empty() { runtime_lists.get(&def.name).cloned().unwrap_or_default() } else { def.items.clone() };
                json!({ "name": def.name, "value": masked(&def.name, &v), "type": def.prop_type,
                    "readonly": def.readonly, "options": options, "min": def.minimum, "max": def.maximum })
            })
            .collect(),
        _ => it.properties.iter().map(|(k, v)| json!({ "name": k, "value": masked(k, v) })).collect(),
    };
    // A device shown under its sole proxy's name is shown with the proxy's state and events
    // too: the tree folds the proxy away, so this is the only place they appear.
    let sole = p.sole_proxy(id).map(|x| x.id);
    let own = [Some(id), sole];
    let mut events = Vec::new();
    for dev in own.into_iter().flatten() {
        let Some(d) = cat.devices.get(&dev) else { continue };
        for (eid, name) in &d.events {
            let mut lines = Vec::new();
            if let Some(code) = p.programming.get(&event_key(dev, *eid)) {
                code_lines(p, code, 0, &mut lines);
            }
            events.push(json!({ "id": eid, "device": dev, "name": name, "programming": lines }));
        }
    }
    let children: Vec<Value> = it
        .children
        .iter()
        .filter_map(|c| p.item(*c))
        .map(|c| json!({ "id": c.id, "name": p.name_of(c.id), "kind": c.kind.label(), "driver": c.driver,
            "connections": connections_of(p, cat, c.id) }))
        .collect();
    Some(json!({
        "id": id, "name": p.name_of(id), "kind": it.kind.label(), "path": p.path(id),
        // Renaming a device with one proxy renames the proxy (where its name lives).
        "proxy": p.sole_proxy(id).map(|x| x.id), "driver_title": (p.sole_proxy(id).is_some()).then(|| it.name.clone()),
        "room": p.room_of(id).map(|r| r.name.clone()), "driver": it.driver,
        "device": info.map(device_info),
        "properties": properties,
        "actions": info.map(|d| d.actions.iter().map(|(n, c)| json!({ "name": n, "command": c })).collect::<Vec<_>>()),
        "commands": info.map(|d| &d.commands),
        "conditionals": info.map(|d| conditionals(d)),
        "connections": connections_of(p, cat, id),
        "network": p.network_bindings.iter().filter(|n| n.device == id).collect::<Vec<_>>(),
        "network_connections": info.map(|d| d.connections.iter().filter(|c| c.conn_type == 4)
            .map(|c| json!({ "id": c.id, "name": c.name, "classes": c.classes })).collect::<Vec<_>>()).unwrap_or_default(),
        "light_leds": crate::light_leds::settings(p, id),
        "channels": tuner(p, cat, id).map(|(device, search, kind)| json!({ "device": device, "search_type": search, "kind": kind })),
        "variables": p.variables.iter().filter(|v| own.contains(&Some(v.device))).collect::<Vec<_>>(),
        "events": events,
        "children": children,
    }))
}

/// The item whose channel list Composer's Media › Channels edits for `id`: the item itself when
/// its driver declares a `broadcast_search_type`, else its sole proxy when that one does. With
/// the search type and the kind of channel new ones default to.
pub fn tuner(p: &Project, cat: &Catalog, id: u32) -> Option<(u32, String, c4_media::ChannelKind)> {
    let caps = |i: u32| cat.devices.get(&i).and_then(|d| c4_media::tuner_kind(d.capabilities.iter().map(|(k, v)| (k.as_str(), v.as_str()))));
    if let Some((search, kind)) = caps(id) {
        return Some((id, search, kind));
    }
    let sole = p.sole_proxy(id)?.id;
    caps(sole).map(|(search, kind)| (sole, search, kind))
}

/// What an If or While can test on a device: each conditional with the comparisons and
/// parameters it takes, or why it can't be added (Control4's built-in value-taking ones).
fn conditionals(d: &DeviceInfo) -> Vec<Value> {
    d.conditionals
        .iter()
        .chain(&c4_ops::program::builtin_conditionals(d))
        .map(|c| {
            let s = c4_ops::program::shape(c);
            json!({ "id": c.id, "name": c.name, "type": c.kind, "description": c.description,
                "statement": c.statement, "logic": s.logic, "params": s.params, "unsupported": s.unsupported })
        })
        .collect()
}

/// Variables programming can test and set, with the item each belongs to. Hidden ones only
/// when asked for; `programmable` says whether openComposer can write lines for its type.
pub fn variables(p: &Project, device: Option<u32>, hidden: bool) -> Value {
    let rows: Vec<Value> = p
        .variables
        .iter()
        .filter(|v| device.is_none_or(|d| v.device == d))
        .filter(|v| hidden || !v.hidden)
        .map(|v| {
            // The project's own variables belong to the Variables agent, which isn't an item.
            let owner = if p.item(v.device).is_none() && v.device == c4_ops::program::VARIABLES_AGENT { "Variables".into() } else { p.name_of(v.device) };
            json!({ "device": v.device, "id": v.id, "name": v.name, "owner": owner,
                "type": v.var_type, "type_name": c4_ops::program::var_type::label(v.var_type), "readonly": v.readonly,
                "hidden": v.hidden, "value": masked(&v.name, &v.value),
                "programmable": c4_ops::program::var_type::programmable(v.var_type) })
        })
        .collect();
    json!({ "variables": rows })
}

/// Every connection definition in the project, optionally filtered.
pub fn connections(p: &Project, cat: &Catalog, device: Option<u32>, class: Option<&str>, unconnected_only: bool) -> Value {
    let class = class.map(str::to_uppercase);
    let mut rows = Vec::new();
    for (id, info) in &cat.devices {
        if device.is_some_and(|d| d != *id && p.item(*id).and_then(|i| i.parent) != Some(d)) {
            continue;
        }
        let Some(it) = p.item(*id) else { continue };
        for c in connections_of(p, cat, *id) {
            let connected = c["connected_to"].as_array().is_some_and(|a| !a.is_empty());
            if unconnected_only && connected {
                continue;
            }
            if let Some(cl) = &class {
                if !c["classes"].as_array().is_some_and(|a| a.iter().any(|x| x.as_str() == Some(cl))) {
                    continue;
                }
            }
            rows.push(json!({ "device": { "id": id, "name": p.name_of(it.id), "room": p.room_of(*id).map(|r| r.name.clone()) },
                "connection": c }));
        }
        let _ = info;
    }
    json!({ "connections": rows })
}

/// Programming per event, readable.
pub fn programming(p: &Project, cat: &Catalog, device: Option<u32>) -> Value {
    let names = cat.names();
    let events: Vec<Value> = p
        .programming
        .iter()
        .filter_map(|(k, code)| {
            let (d, e) = k.split_once(':')?;
            let (d, e): (u32, u32) = (d.parse().ok()?, e.parse().ok()?);
            if device.is_some_and(|x| x != d) {
                return None;
            }
            let mut lines = Vec::new();
            code_lines(p, code, 0, &mut lines);
            // A project variable's change event: owned by the Variables agent (no item) and
            // numbered by the variable, so neither the catalog nor the items name it.
            if d == c4_ops::program::VARIABLES_AGENT && p.item(d).is_none() {
                let name = c4_ops::program::variable_event_name(p, d, e);
                return Some(json!({ "device": { "id": d, "name": "Variables", "kind": "agent" }, "event": e, "event_name": name,
                    "variable": { "device": d, "id": e }, "lines": lines }));
            }
            Some(json!({ "device": short_item(p, d), "event": e, "event_name": names.event(d, e), "lines": lines }))
        })
        .collect();
    json!({ "events": events })
}

pub fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A project variable's change event, as Composer stored one on a 3.4.3 controller: the
    /// Variables agent isn't an item, so it is named here, with the variable.
    #[test]
    fn a_variable_change_event_is_named() {
        let mut p = Project::parse(include_str!("../../c4-project/tests/fixtures/sample-project.xml")).unwrap();
        p.variables.push(c4_project::Variable {
            device: 100001, id: 945, name: "LockTest.".into(), var_type: 2, readonly: false, hidden: false,
            description: String::new(), value: "0".into(),
        });
        let op = c4_ops::Op::AddCode {
            device: 100001, event: 945, parent: 0, before: 0, target: 21, command: "OPEN".into(), params: vec![],
            display: "Lock the NAME".into(),
        };
        op.predict(&mut p, &mut Default::default()).unwrap();
        let v = programming(&p, &Catalog::default(), Some(100001));
        let ev = &v["events"][0];
        assert_eq!(ev["device"]["name"], "Variables");
        assert_eq!(ev["event"], 945);
        assert_eq!(ev["event_name"], "When the variable LockTest. changes");
        assert_eq!(ev["variable"]["id"], 945);
        assert_eq!(ev["lines"].as_array().unwrap().len(), 1);
    }
}

#[cfg(test)]
mod lock_event_tests {
    use super::*;

    /// A lock proxy's events aren't in its definition; programming under them is named from
    /// the built-in table, as in Composer.
    #[test]
    fn a_lock_proxys_events_are_named() {
        let mut p = Project::parse(include_str!("../../c4-project/tests/fixtures/sample-project.xml")).unwrap();
        p.programming.insert(c4_project::event_key(21, 5), vec![]);
        let mut info = c4_project::catalog::DeviceInfo { id: 21, ..Default::default() };
        c4_project::catalog::add_builtin_proxy_events(&mut info, "lock.c4i");
        let cat = Catalog { devices: [(21, info)].into(), ..Default::default() };
        let v = programming(&p, &cat, Some(21));
        assert_eq!(v["events"][0]["event_name"], "Locked Proxy");
    }
}

#[test]
fn a_tuner_is_found_on_the_item_or_its_sole_proxy() {
    use c4_project::Item;

    let mut project = Project::default();
    let mut catalog = Catalog::default();
    let item = |id: u32, kind: ItemKind, parent: Option<u32>, children: Vec<u32>| Item {
        id, name: format!("Item {id}"), driver: None, properties: Default::default(), kind, parent, children,
    };
    project.items.insert(1, item(1, ItemKind::Room, None, vec![2]));
    project.items.insert(2, item(2, ItemKind::Device, Some(1), vec![3]));
    project.items.insert(3, item(3, ItemKind::Proxy, Some(2), vec![]));
    project.items.insert(4, item(4, ItemKind::Proxy, Some(1), vec![]));
    let caps = |pairs: &[(&str, &str)]| pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
    catalog.devices.insert(3, DeviceInfo { id: 3, capabilities: caps(&[("broadcast_search_type", "FM"), ("audio_only_default", "True")]), ..Default::default() });
    catalog.devices.insert(4, DeviceInfo { id: 4, capabilities: caps(&[("dimmer", "True")]), ..Default::default() });

    assert_eq!(tuner(&project, &catalog, 3), Some((3, "FM".into(), c4_media::ChannelKind::Audio)));
    // The device stands for its only proxy, as in the tree.
    assert_eq!(tuner(&project, &catalog, 2), Some((3, "FM".into(), c4_media::ChannelKind::Audio)));
    assert_eq!(tuner(&project, &catalog, 4), None);
    assert_eq!(tuner(&project, &catalog, 1), None);
}
