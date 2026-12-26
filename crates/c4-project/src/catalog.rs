//! Driver definitions: what each item's driver declares (connections, events, properties,
//! commands, conditionals, web tabs), read from Director's `GetItems` or a driver file's
//! `<devicedata>`, plus the events Control4's built-in proxies have that their definitions
//! leave out.
//!
//! Parsing only. Reading `GetItems` is the Director client's job; agents' own events and
//! commands (which come from their stored state) are added on top by whoever has the agents.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use control4_soap::xml::{child, child_text, child_u32, inner_xml};

use crate::{Names, event_key};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ConnectionDef {
    pub id: u32,
    pub name: String,
    pub consumer: bool,
    pub conn_type: u32,
    pub classes: Vec<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PropertyDef {
    pub name: String,
    pub prop_type: String,
    pub default: Option<String>,
    pub readonly: bool,
    pub items: Vec<String>,
    /// What people call each of `items`, when those are ids (a timer's); empty otherwise.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub labels: Vec<String>,
    pub minimum: Option<String>,
    pub maximum: Option<String>,
}

/// A command programming can send to a device (Composer's "Device Specific Commands").
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct CommandDef {
    pub name: String,
    /// Composer's line template; `NAME` stands for the device.
    pub description: String,
    pub params: Vec<PropertyDef>,
}

/// A test programming can make on a device (Composer's Conditionals and Loops tabs). DriverWorks
/// drivers declare a `type`; Control4's built-in proxies (light_v2's LOAD_ON) leave it out,
/// and some name theirs by number only. Shaped for programming's line editor (`program::shape`).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct ConditionalDef {
    pub id: Option<u32>,
    pub name: String,
    /// SIMPLE, BOOL, NUMBER, STRING, LIST, ROOM, DEVICE (upper-cased); empty when undeclared.
    pub kind: String,
    /// Composer's line template: `NAME` for the device, `LOGIC` for the comparison.
    pub description: String,
    pub statement: String,
    pub true_text: Option<String>,
    pub false_text: Option<String>,
    pub items: Vec<String>,
    pub minimum: Option<String>,
    pub maximum: Option<String>,
    /// For a built-in proxy conditional (`program::builtin_conditionals`): the
    /// parameters Composer sends, each as text, in place of the words of the description.
    #[serde(default)]
    pub builtin_params: Vec<String>,
}

/// What a device's driver declares, from the `devicedata` in `GetItems`.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct DeviceInfo {
    pub id: u32,
    pub manufacturer: String,
    pub model: String,
    pub driver_name: String,
    pub version: String,
    pub search_type: String,
    pub control_method: String,
    pub proxies: Vec<String>,
    pub connections: Vec<ConnectionDef>,
    pub events: BTreeMap<u32, String>,
    /// `events` holds ids from a measured table rather than the driver's own list
    /// ([`builtin_proxy_events`]): it may not be every event the proxy has on
    /// every OS, so an id outside it isn't refused.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub events_partial: bool,
    pub properties: Vec<PropertyDef>,
    pub actions: Vec<(String, String)>,
    pub commands: Vec<CommandDef>,
    /// `<conditionals>`: what an If or While can test on it.
    #[serde(default)]
    pub conditionals: Vec<ConditionalDef>,
    /// `<small image_source="c4z">icons/device_sm.png</small>`: where the driver's own icon
    /// lives inside its package (`www/<path>`). `None` for drivers using Composer's images.
    pub icon: Option<String>,
    /// Web tabs the driver declares (`<tabs><tab name file/>`): pages in its www folder.
    pub tabs: Vec<DriverTab>,
    /// `<capabilities>` as declared, e.g. `supports_color` = `True`, `dimmer` = `True`.
    pub capabilities: BTreeMap<String, String>,
    /// Capabilities that hold elements rather than text (`navigator_display_option`, a media
    /// service's `UI`), as written, by tag (several of one tag one after another). `capabilities`
    /// has them as empty text.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub capability_xml: BTreeMap<String, String>,
    /// The item's own image as Director keeps it (`<itemdata><large_image>`, else
    /// `small_image`): `c4z:<driver>/<path>` for one in a driver package.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item_image: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct DriverTab {
    pub name: String,
    /// Path inside the package's www folder, e.g. `html/index.html`.
    pub file: String,
}

/// Driver definitions for every item, keyed by item id.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Catalog {
    pub devices: BTreeMap<u32, DeviceInfo>,
    /// A room's `<item>` data, reused when creating rooms (Director wants the room
    /// driver's full definition in `AddItem`).
    #[serde(skip)]
    pub room_template: Option<String>,
    /// The same for sites (2), buildings (3) and floors (4): their `<itemdata>` only.
    #[serde(skip)]
    pub location_templates: BTreeMap<u32, String>,
}

impl Catalog {
    /// Driver definitions for every item of a `GetItems` reply (`raw` is the reply `doc` was
    /// parsed from, for the templates' verbatim XML).
    pub fn from_items(doc: &roxmltree::Document, raw: &str) -> Self {
        let mut cat = Catalog::default();
        for item in doc.descendants().filter(|n| n.has_tag_name("item")) {
            if let Some(kind @ (2 | 3 | 4)) = child_u32(item, "type") {
                if !cat.location_templates.contains_key(&kind) {
                    // A fresh tag: Composer gives every location its own.
                    let itemdata: String = child(item, "itemdata")
                        .map(|n| {
                            n.children()
                                .filter(|c| c.is_element() && !c.has_tag_name("tag"))
                                .map(|c| raw[c.range()].to_string())
                                .collect()
                        })
                        .unwrap_or_default();
                    cat.location_templates.insert(kind, format!("<item><itemdata>{itemdata}</itemdata></item>"));
                }
            }
            let (Some(id), Some(dd)) = (child_u32(item, "id"), child(item, "devicedata")) else { continue };
            let mut info = item_info(id, item, dd);
            add_builtin_proxy_events(&mut info, item_driver_file(item));
            if cat.room_template.is_none() && child_u32(item, "type") == Some(8) {
                let itemdata = child(item, "itemdata").map(|n| inner_xml(n, raw)).unwrap_or_default();
                cat.room_template = Some(format!(
                    "<item><itemdata>{itemdata}</itemdata><devicedata>{}</devicedata></item>",
                    inner_xml(dd, raw)
                ));
            }
            cat.devices.insert(id, info);
        }
        cat
    }

    /// Supplement declared events with those currently reported by this owner.
    pub fn add_runtime_events(&mut self, device: u32, live: BTreeMap<u32, String>) {
        let info = self.devices.entry(device).or_insert_with(|| DeviceInfo { id: device, ..Default::default() });
        for (id, name) in live {
            info.events.entry(id).or_insert(name);
        }
    }

    /// Add connections Director reports for a device that its driver file doesn't declare
    /// (made at runtime with `C4:AddDynamicBinding`, such as a relay controller's relay
    /// input). Declared connections keep their definitions.
    pub fn add_runtime_connections(&mut self, device: u32, live: Vec<ConnectionDef>) {
        let info = self.devices.entry(device).or_insert_with(|| DeviceInfo { id: device, ..Default::default() });
        for c in live {
            if !info.connections.iter().any(|d| d.id == c.id) {
                info.connections.push(c);
            }
        }
    }

    pub fn names(&self) -> Names {
        let mut n = Names::default();
        for (id, d) in &self.devices {
            for c in &d.connections {
                n.connections.insert(format!("{id}:{}", c.id), c.name.clone());
            }
            for (e, name) in &d.events {
                n.events.insert(event_key(*id, *e), name.clone());
            }
        }
        n
    }
}

fn conditional_def(c: roxmltree::Node<'_, '_>) -> ConditionalDef {
    let t = |n: &str| child_text(c, n).map(String::from);
    let mut items: Vec<String> = child(c, "items")
        .map(|i| i.children().filter_map(|x| x.text()).map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect())
        .unwrap_or_default();
    // Dynamic conditionals (GetConditionals) give their list as one comma-separated string.
    if let Some(list) = child_text(c, "list_items") {
        items.extend(list.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()));
    }
    ConditionalDef {
        id: child_u32(c, "id"),
        name: t("name").unwrap_or_default(),
        kind: t("type").unwrap_or_default().to_uppercase(),
        description: t("description").unwrap_or_default(),
        statement: t("condition_statement").unwrap_or_default(),
        true_text: t("true_text"),
        false_text: t("false_text"),
        items,
        minimum: t("minimum"),
        maximum: t("maximum"),
        builtin_params: vec![],
    }
}

// The driver definition and GET_EVENTS both list event children.
pub fn event_names(events: roxmltree::Node) -> BTreeMap<u32, String> {
    events.children().filter(|e| e.has_tag_name("event")).filter_map(|e| {
        Some((child_u32(e, "id")?, child_text(e, "name").unwrap_or_default().into()))
    }).collect()
}

/// Build a [`DeviceInfo`] from a `<devicedata>` node: a device's or proxy's declarative
/// interface — proxies, connections, events, properties, actions, icon, capabilities, web tabs,
/// commands and conditionals. Shared by [`Director::catalog`], which reads this document from
/// `GetItems`, and the `c4-mgmt-package` crate, which reads the identical document from a management
/// package's driver files, so both parse it one way. `id` is the project item id when known
/// (a package definition has no item, so it passes 0).
pub fn device_info_from_devicedata(id: u32, dd: roxmltree::Node<'_, '_>) -> DeviceInfo {
    let t = |n: &str| child_text(dd, n).unwrap_or_default().to_string();
    let mut info = DeviceInfo {
        id,
        manufacturer: t("manufacturer"),
        model: t("model"),
        driver_name: t("name"),
        version: t("version"),
        search_type: t("search_type"),
        control_method: t("controlmethod"),
        ..Default::default()
    };
    if let Some(px) = child(dd, "proxies") {
        info.proxies = px.children().filter_map(|c| c.text()).map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
    }
    if let Some(cs) = child(dd, "connections") {
        for c in cs.children().filter(|c| c.has_tag_name("connection")) {
            info.connections.push(ConnectionDef {
                id: child_u32(c, "id").unwrap_or(0),
                name: child_text(c, "connectionname").unwrap_or_default().into(),
                consumer: child_text(c, "consumer").is_some_and(|v| v.eq_ignore_ascii_case("true")),
                conn_type: child_u32(c, "type").unwrap_or(0),
                classes: c
                    .descendants()
                    .filter(|n| n.has_tag_name("classname"))
                    .filter_map(|n| n.text())
                    .map(|s| s.trim().to_string())
                    .collect(),
            });
        }
    }
    if let Some(evs) = child(dd, "events") {
        info.events = event_names(evs);
    }
    if let Some(props) = child(dd, "config").and_then(|c| child(c, "properties")) {
        for pr in props.children().filter(|c| c.has_tag_name("property")) {
            info.properties.push(PropertyDef {
                name: child_text(pr, "name").unwrap_or_default().into(),
                prop_type: child_text(pr, "type").unwrap_or_default().into(),
                default: child_text(pr, "default").map(String::from),
                readonly: child_text(pr, "readonly").is_some_and(|v| v.eq_ignore_ascii_case("true")),
                items: child(pr, "items")
                    .map(|i| i.children().filter_map(|c| c.text()).map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect())
                    .unwrap_or_default(),
                labels: vec![],
                minimum: child_text(pr, "minimum").map(String::from),
                maximum: child_text(pr, "maximum").map(String::from),
            });
        }
    }
    if let Some(acts) = child(dd, "config").and_then(|c| child(c, "actions")) {
        for a in acts.children().filter(|c| c.has_tag_name("action")) {
            info.actions.push((
                child_text(a, "name").unwrap_or_default().into(),
                child_text(a, "command").unwrap_or_default().into(),
            ));
        }
    }
    info.icon = child(dd, "small")
        .filter(|n| n.attribute("image_source") == Some("c4z"))
        .and_then(|n| n.text())
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty());
    if let Some(caps) = child(dd, "capabilities") {
        info.capabilities = caps
            .children()
            .filter(|c| c.is_element())
            .map(|c| (c.tag_name().name().to_string(), c.text().unwrap_or_default().trim().to_string()))
            .collect();
        // One per proxy can share a tag (`navigator_display_option proxybindingid=…`): kept together.
        let text = dd.document().input_text();
        for c in caps.children().filter(|c| c.is_element() && c.children().any(|x| x.is_element())) {
            info.capability_xml.entry(c.tag_name().name().to_string()).or_default().push_str(&text[c.range()]);
        }
    }
    info.tabs = dd
        .descendants()
        .filter(|n| n.has_tag_name("tab"))
        .filter_map(|t| Some(DriverTab { name: t.attribute("name")?.to_string(), file: t.attribute("file")?.to_string() }))
        .collect();
    if let Some(cmds) = child(dd, "commands") {
        for c in cmds.children().filter(|c| c.has_tag_name("command")) {
            info.commands.push(CommandDef {
                name: child_text(c, "name").unwrap_or_default().into(),
                description: child_text(c, "description").unwrap_or_default().into(),
                params: child(c, "params")
                    .map(|ps| {
                        ps.children()
                            .filter(|p| p.has_tag_name("param"))
                            .map(|p| PropertyDef {
                                name: child_text(p, "name").unwrap_or_default().into(),
                                prop_type: child_text(p, "type").unwrap_or_default().into(),
                                items: child(p, "items")
                                    .map(|i| i.children().filter_map(|c| c.text()).map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect())
                                    .unwrap_or_default(),
                                minimum: child_text(p, "minimum").map(String::from),
                                maximum: child_text(p, "maximum").map(String::from),
                                ..Default::default()
                            })
                            .collect()
                    })
                    .unwrap_or_default(),
            });
        }
    }
    if let Some(cs) = child(dd, "conditionals") {
        info.conditionals = cs.children().filter(|c| c.has_tag_name("conditional")).map(conditional_def).collect();
    }
    info
}

/// The events Composer offers on a built-in proxy that its definition leaves out
/// ([`builtin_proxy_events`]), so programming can list, name and check them.
/// An event the definition does declare keeps its own name.
pub fn add_builtin_proxy_events(info: &mut DeviceInfo, driver: &str) {
    let table = builtin_proxy_events(driver);
    for (id, name) in table {
        info.events.entry(*id).or_insert_with(|| (*name).to_string());
    }
    info.events_partial |= !table.is_empty();
}

/// Events Composer offers on Control4's built-in proxies that Director doesn't list: `GetItems`
/// leaves such a proxy's `<events>` empty (and `GET_EVENTS` answers with the driver's own),
/// yet programming under these ids is stored and runs. Keyed by the proxy's driver file. Each
/// was measured on a Control4 controller by a rule under every id, fired by the lock's own
/// notices; Director stores no names for them, so the names are the ones Composer shows.
pub fn builtin_proxy_events(driver: &str) -> &'static [(u32, &'static str)] {
    match driver.to_ascii_lowercase().as_str() {
        // lock.c4i (measured on OS 3.4): 1/2 on every change to locked/unlocked; 3/4 when the
        // driver says the change was manual (LOCK_STATUS_CHANGED MANUAL true), 5/6 when it
        // wasn't (false or left out); 7 on a change to fault; 8-10 on each BATTERY_STATUS_CHANGED.
        // A status that doesn't change fires nothing.
        "lock.c4i" => &[
            (1, "Locked"),
            (2, "Unlocked"),
            (3, "Locked Manually"),
            (4, "Unlocked Manually"),
            (5, "Locked Proxy"),
            (6, "Unlocked Proxy"),
            (7, "Fault"),
            (8, "Battery Normal"),
            (9, "Battery Warning"),
            (10, "Battery Critical"),
        ],
        _ => &[],
    }
}

/// The driver file a `GetItems` item runs, read as `Project::add_item_tree` reads it.
fn item_driver_file<'a>(item: roxmltree::Node<'a, '_>) -> &'a str {
    child(item, "itemdata").and_then(|d| child_text(d, "config_data_file")).or_else(|| child_text(item, "c4i")).unwrap_or_default()
}

// Light and keypad proxies can offer gestures outside their event list.
// Keep them on the proxy. The physical driver can advertise the same capabilities.
fn item_info(id: u32, item: roxmltree::Node, dd: roxmltree::Node) -> DeviceInfo {
    let mut info = device_info_from_devicedata(id, dd);
    let image = |tag: &str| child(item, "itemdata").and_then(|d| child_text(d, tag)).map(str::trim).filter(|t| !t.is_empty()).map(String::from);
    info.item_image = image("large_image").or_else(|| image("small_image"));
    let driver = Some(item_driver_file(item));
    if child_u32(item, "type") != Some(7) {
        return info;
    }
    let enabled = |key: &str| info.capabilities.get(key).is_some_and(|v| v.eq_ignore_ascii_case("true"));
    if driver.is_some_and(|f| f.eq_ignore_ascii_case("light_v2.c4i")) &&
        enabled("has_button_events") && !enabled("hide_proxy_events")
    {
        // Director uses different IDs here than on legacy lights.
        for (id, label) in [
            (5001, "Top Button Released"),
            (5002, "Top Button Pushed"),
            (5003, "Top Single Tap"),
            (5004, "Top Double Tap"),
            (5005, "Top Triple Tap"),
            (5006, "Bottom Button Released"),
            (5007, "Bottom Button Pushed"),
            (5008, "Bottom Single Tap"),
            (5009, "Bottom Double Tap"),
            (5010, "Bottom Triple Tap"),
        ] {
            info.events.entry(id).or_insert_with(|| label.into());
        }
    } else if driver.is_some_and(|f| f.eq_ignore_ascii_case("light.c4i")) {
        // Some proxies supply descriptions but no event names.
        for (id, label) in [
            (1, "Top Button Pushed"),
            (2, "Top Button Released"),
            (3, "Bottom Button Pushed"),
            (4, "Bottom Button Released"),
            (5, "Level Changes"),
        ] {
            if let Some(name) = info.events.get_mut(&id).filter(|name| name.trim().is_empty()) {
                *name = label.into();
            }
        }

        // There is no single-tap flag. A paddle with multi-tap support also
        // offers a single tap, distinct from its immediate push and release.
        for (side, single, double, triple) in [
            ("Top", 5001, enabled("double_tap_top"), enabled("triple_tap_top")),
            ("Bottom", 5101, enabled("double_tap_bottom"), enabled("triple_tap_bottom")),
        ] {
            for (id, gesture, supported) in [
                (single, "Single", double || triple),
                (single + 1, "Double", double),
                (single + 2, "Triple", triple),
            ] {
                if supported {
                    info.events.entry(id).or_insert_with(|| format!("{side} {gesture} Tap"));
                }
            }
        }
    } else if info.manufacturer == "Control4" {
        // Tap groups follow the physical position. The two-button keypad uses the
        // outer positions, so its second group is 5201, not the light proxy's 5101.
        // Saved Programming on OS 3.4.3 confirms each group by its triple tap; some
        // single and double ids on the larger keypads follow the sequence.
        let positions: &[u32] = match info.model.as_str() {
            "LSZ-3W1" => &[0, 2],
            "KPZ-3B1" => &[0, 1, 2],
            "KPZ-6B1" => &[0, 1, 2, 3, 4, 5],
            _ => &[],
        };
        for (button, position) in (1..).zip(positions) {
            let (press, single) = (position * 2 + 1, position * 100 + 5001);
            for (id, action) in [
                (press, "Press"), (press + 1, "Release"),
                (single, "Single Tap"), (single + 1, "Double Tap"), (single + 2, "Triple Tap"),
            ] {
                let name = info.events.entry(id).or_default();
                if name.trim().is_empty() {
                    *name = format!("Button {button} {action}");
                }
            }
        }
    }
    info
}

/// The `<binding>`s of a `GetBindingsByDevice` reply. `provider` 1 is an output.
pub fn parse_live_connections(root: roxmltree::Node) -> Vec<ConnectionDef> {
    root.descendants()
        .filter(|n| n.has_tag_name("binding") && child(*n, "bindingid").is_some())
        .map(|b| ConnectionDef {
            id: child_u32(b, "bindingid").unwrap_or(0),
            name: child_text(b, "name").unwrap_or_default().into(),
            consumer: child_text(b, "provider").is_some_and(|v| v.trim() == "0"),
            conn_type: child_u32(b, "type").unwrap_or(0),
            classes: child(b, "bindingclasses")
                .map(|cs| {
                    cs.children()
                        .filter(|c| c.has_tag_name("bindingclass"))
                        .filter_map(|c| child_text(c, "class"))
                        .map(|t| t.trim().to_string())
                        .collect()
                })
                .unwrap_or_default(),
        })
        .collect()
}

#[cfg(test)]
mod paddle_tests {
    use super::*;

    fn events_for(xml: &str) -> BTreeMap<u32, String> {
        let doc = roxmltree::Document::parse(xml).unwrap();
        let item = doc.root_element();
        item_info(10, item, child(item, "devicedata").unwrap()).events
    }

    #[test]
    fn two_button_keypad_uses_outer_tap_banks() {
        let xml = r#"<item><type>7</type><devicedata>
            <manufacturer>Control4</manufacturer><model>LSZ-3W1</model>
            <events><event><id>1</id></event><event><id>2</id></event>
            <event><id>5</id></event><event><id>6</id></event></events>
            </devicedata></item>"#;
        let events = events_for(xml);
        assert_eq!(events.keys().copied().collect::<Vec<_>>(), [1, 2, 5, 6, 5001, 5002, 5003, 5201, 5202, 5203]);
        assert_eq!(events[&1], "Button 1 Press");
        assert_eq!(events[&6], "Button 2 Release");
        assert_eq!(events[&5002], "Button 1 Double Tap");
        assert_eq!(events[&5203], "Button 2 Triple Tap");
        assert_eq!(events_for(&xml.replace("LSZ-3W1", "Other")).len(), 4);
        let named = xml.replace("<id>1</id>", "<id>1</id><name>Custom</name>");
        assert_eq!(events_for(&named)[&1], "Custom");
    }

    #[test]
    fn larger_keypads_name_every_button_position() {
        for (model, buttons) in [("KPZ-3B1", 3), ("KPZ-6B1", 6)] {
            let declared: String = (1..=12).map(|id| format!("<event><id>{id}</id></event>")).collect();
            let events = events_for(&format!(
                "<item><type>7</type><devicedata><manufacturer>Control4</manufacturer>\
                 <model>{model}</model><events>{declared}</events></devicedata></item>"
            ));
            assert_eq!(events.len(), 12 + 3 * buttons as usize);
            for button in 1..=buttons {
                let tap = 5000 + 100 * (button - 1);
                assert_eq!(events[&(button * 2 - 1)], format!("Button {button} Press"));
                assert_eq!(events[&(button * 2)], format!("Button {button} Release"));
                assert_eq!(events[&(tap + 1)], format!("Button {button} Single Tap"));
                assert_eq!(events[&(tap + 2)], format!("Button {button} Double Tap"));
                assert_eq!(events[&(tap + 3)], format!("Button {button} Triple Tap"));
            }
            // The three-button driver also declares events for buttons it doesn't have.
            assert!((buttons * 2 + 1..=12).all(|id| events[&id].is_empty()));
        }
    }

    #[test]
    fn light_v2_paddles_use_their_own_runtime_events() {
        let parse = |kind, buttons, hidden| {
            let xml = format!(r#"<item><type>{kind}</type><itemdata><config_data_file>light_v2.c4i</config_data_file></itemdata>
                <devicedata><capabilities><has_button_events>{buttons}</has_button_events><hide_proxy_events>{hidden}</hide_proxy_events>
                </capabilities><events><event><id>5002</id><name>Custom push</name></event></events></devicedata></item>"#);
            events_for(&xml)
        };
        let events = parse(7, true, false);
        assert_eq!(events.keys().copied().collect::<Vec<_>>(), [5001, 5002, 5003, 5004, 5005, 5006, 5007, 5008, 5009, 5010]);
        assert_eq!(events[&5001], "Top Button Released");
        assert_eq!(events[&5002], "Custom push");
        assert_eq!(events[&5003], "Top Single Tap");
        assert_eq!(events[&5008], "Bottom Single Tap");
        assert_eq!(events[&5009], "Bottom Double Tap");
        assert_eq!(events[&5010], "Bottom Triple Tap");
        assert_eq!(parse(7, false, false).len(), 1);
        assert_eq!(parse(7, true, true).len(), 1);
        assert_eq!(parse(6, true, false).len(), 1);
    }

    #[test]
    fn legacy_light_labels_only_fill_blank_declared_events() {
        let xml = r#"<item><type>7</type><itemdata><config_data_file>light.c4i</config_data_file></itemdata>
            <devicedata><events>
                <event><id>1</id><description>Upper press</description></event>
                <event><id>2</id><name/></event>
                <event><id>3</id></event>
                <event><id>4</id><name> </name></event>
                <event><id>5</id></event>
            </events></devicedata></item>"#;
        let events = events_for(xml);
        assert_eq!(events[&1], "Top Button Pushed");
        assert_eq!(events[&2], "Top Button Released");
        assert_eq!(events[&3], "Bottom Button Pushed");
        assert_eq!(events[&4], "Bottom Button Released");
        assert_eq!(events[&5], "Level Changes");
        assert_eq!(events.len(), 5);
    }

    #[test]
    fn only_enabled_light_proxy_taps_extend_declared_events() {
        let parse = |kind, file: &str, bottom: bool| {
            let xml = format!(r#"<item><type>{kind}</type><itemdata><config_data_file>{file}</config_data_file></itemdata>
                <devicedata><capabilities><double_tap_top>True</double_tap_top><double_tap_bottom>False</double_tap_bottom>
                <triple_tap_bottom>{bottom}</triple_tap_bottom></capabilities><events><event><id>1</id><name>Pushed</name></event></events></devicedata></item>"#);
            events_for(&xml)
        };
        let events = parse(7, "light.c4i", true);
        assert_eq!(events[&1], "Pushed");
        assert!(!events.contains_key(&2));
        assert_eq!(events[&5001], "Top Single Tap");
        assert_eq!(events[&5101], "Bottom Single Tap");
        assert_eq!(events[&5002], "Top Double Tap");
        assert!(!events.contains_key(&5102));
        assert!(!events.contains_key(&5003));
        assert_eq!(events[&5103], "Bottom Triple Tap");
        assert!(!parse(7, "light.c4i", false).contains_key(&5101));
        assert_eq!(parse(6, "switch.c4i", true).len(), 1);
        assert_eq!(parse(7, "light_v2.c4i", true).len(), 1);
    }
}

#[cfg(test)]
mod live_connection_tests {
    use super::*;


    #[test]
    fn reads_a_runtime_relay_input() {
        let raw = r#"<c4soap name="GetBindingsByDevice" result="1"><bindings><binding><bindingclasses><bindingclass><autobind>0</autobind><class>RELAY</class></bindingclass></bindingclasses><bindingid>1</bindingid><deviceid>236</deviceid><name>Open-Close</name><provider>0</provider><type>1</type></binding><binding><bindingclasses><bindingclass><class>BUTTON_LINK</class></bindingclass></bindingclasses><bindingid>500</bindingid><name>Toggle</name><provider>1</provider><type>1</type></binding></bindings></c4soap>"#;
        let doc = roxmltree::Document::parse(raw).unwrap();
        let got = parse_live_connections(doc.root_element());
        assert_eq!(got.len(), 2);
        assert_eq!((got[0].id, got[0].name.as_str(), got[0].consumer, got[0].classes.clone()), (1, "Open-Close", true, vec!["RELAY".to_string()]));
        assert!(!got[1].consumer);

        let mut cat = Catalog::default();
        cat.devices.insert(236, DeviceInfo { id: 236, connections: vec![got[1].clone()], ..Default::default() });
        cat.add_runtime_connections(236, got);
        assert_eq!(cat.devices[&236].connections.iter().map(|c| c.id).collect::<Vec<_>>(), vec![500, 1]);
    }
}

#[cfg(test)]
mod builtin_event_tests {
    use super::*;

    #[test]
    fn a_lock_proxy_gets_its_events() {
        // A lock proxy as GetItems has it: no events of its own.
        let mut info = DeviceInfo { id: 937, ..Default::default() };
        add_builtin_proxy_events(&mut info, "Lock.c4i");
        assert_eq!(info.events.len(), 10);
        assert_eq!(info.events[&1], "Locked");
        assert_eq!(info.events[&6], "Unlocked Proxy");
        assert_eq!(info.events[&10], "Battery Critical");
        assert!(info.events_partial);
        // A declared event keeps its name; another driver gets nothing.
        let mut declared = DeviceInfo { events: [(1, "Bolted".to_string())].into(), ..Default::default() };
        add_builtin_proxy_events(&mut declared, "lock.c4i");
        assert_eq!(declared.events[&1], "Bolted");
        let mut other = DeviceInfo::default();
        add_builtin_proxy_events(&mut other, "light_v2.c4i");
        assert!(other.events.is_empty());
        let names = Catalog { devices: [(937, info)].into(), ..Default::default() }.names();
        assert_eq!(names.event(937, 3), Some("Locked Manually"));
    }

    #[test]
    fn an_item_is_keyed_by_its_driver_file() {
        // As GetItems has them: the proxy names lock.c4i in itemdata, the protocol device its own c4z.
        let xml = "<items>\
            <item><id>937</id><itemdata><config_data_file>lock.c4i</config_data_file></itemdata></item>\
            <item><id>936</id><c4i>openable_lock.c4z</c4i><itemdata/></item>\
            <item><id>5</id><c4i>Lock.c4i</c4i></item>\
            </items>";
        let doc = roxmltree::Document::parse(xml).unwrap();
        let files: Vec<&str> = doc.descendants().filter(|n| n.has_tag_name("item")).map(item_driver_file).collect();
        assert_eq!(files, ["lock.c4i", "openable_lock.c4z", "Lock.c4i"]);
        let mut protocol = DeviceInfo::default();
        add_builtin_proxy_events(&mut protocol, files[1]);
        assert!(protocol.events.is_empty() && !protocol.events_partial);
    }

    #[test]
    fn reads_one_or_many_runtime_events_by_id() {
        let parse = |xml: &str| super::event_names(roxmltree::Document::parse(xml).unwrap().root_element());
        assert_eq!(parse("<events><event><id>10</id><name>Pressed</name></event></events>")[&10], "Pressed");
        let names = parse("<events><event><id>11</id><name>Upper tap</name><sort_order>-1</sort_order></event>
            <event><id>12</id><name>Lower tap</name></event></events>");
        assert_eq!(names[&11], "Upper tap");
        assert_eq!(names[&12], "Lower tap");
    }
}

#[cfg(test)]
mod artwork_tests {
    use super::*;

    #[test]
    fn nested_capabilities_and_the_item_image_are_kept() {
        let xml = r#"<item><type>7</type><itemdata><small_image>c4z:roku/icons/device_sm.png</small_image><large_image>c4z:roku/icons/device_lg.png</large_image></itemdata><devicedata>
            <capabilities><has_discrete_volume_control>False</has_discrete_volume_control>
            <navigator_display_option proxybindingid="5002" type="xml"><display_icons><Icon width="300" height="300">controller://driver/roku/icons/device/experience_300.png</Icon></display_icons></navigator_display_option>
            <navigator_display_option proxybindingid="5003" type="xml"><display_icons><Icon width="70" height="70">controller://driver/roku/icons/device/experience_70.png</Icon></display_icons></navigator_display_option>
            </capabilities></devicedata></item>"#;
        let doc = roxmltree::Document::parse(xml).unwrap();
        let item = doc.root_element();
        let info = item_info(10, item, child(item, "devicedata").unwrap());
        assert_eq!(info.capabilities["has_discrete_volume_control"], "False");
        assert_eq!(info.capabilities["navigator_display_option"], "");
        let nav = &info.capability_xml["navigator_display_option"];
        assert!(nav.starts_with(r#"<navigator_display_option proxybindingid="5002""#));
        assert!(nav.contains("experience_70.png"), "both kept");
        assert!(!info.capability_xml.contains_key("has_discrete_volume_control"));
        assert_eq!(info.item_image.as_deref(), Some("c4z:roku/icons/device_lg.png"));
    }
}
