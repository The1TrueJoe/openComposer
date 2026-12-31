//! Every event Director pushes, read into one typed value, for a live view of the house.
//!
//! Director doesn't push anything when a programming event fires (a button press, a device
//! event). What it does push is what those leave behind: variable changes, a driver's Lua
//! output, the data a driver or proxy sends its UI (`<light_level>100</light_level>`) and a
//! device's network binding going online or offline. Heartbeats (`OnAlive`) and replies are
//! left out. It keeps nothing: [`crate::lua_output`] and the other readers buffer.

use std::collections::BTreeMap;

use c4_soap::soap::Event;
use serde::Serialize;

/// One pushed event.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Push {
    /// `OnVariableChanged`.
    Variable { device: u32, variable: u32, value: String },
    /// A driver printed (`LUA_OUTPUT`).
    Output { device: u32, text: String },
    /// What a driver or proxy sent its UI: a `devicecommand`, an agent's status, or a bare
    /// element (`<light_level>100</light_level>` gives `light_level` with `value` 100).
    Data { device: u32, command: String, params: BTreeMap<String, String> },
    /// `OnNetworkBindingStatusChanged`: `status` is Director's word, `online` or `offline`.
    Network { device: u32, binding: u32, status: String },
    /// Any other event, by name (Zigbee, media and the like).
    Other { device: Option<u32>, name: String },
}

impl Push {
    /// The device it is about, when it names one.
    pub fn device(&self) -> Option<u32> {
        match self {
            Self::Variable { device, .. } | Self::Output { device, .. } | Self::Data { device, .. } | Self::Network { device, .. } => Some(*device),
            Self::Other { device, .. } => *device,
        }
    }

    /// The `type` it is tagged with.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Variable { .. } => "variable",
            Self::Output { .. } => "output",
            Self::Data { .. } => "data",
            Self::Network { .. } => "network",
            Self::Other { .. } => "other",
        }
    }
}

/// Events that say nothing about the house.
const SKIP: [&str; 2] = ["OnAlive", "Disconnected"];

/// Read one pushed event; `None` for heartbeats and anything unreadable.
pub fn read(e: &Event) -> Option<Push> {
    if SKIP.contains(&e.name.as_str()) {
        return None;
    }
    match e.name.as_str() {
        "OnVariableChanged" => {
            let (device, variable, value) = crate::variable_events::parse_variable_changed(&e.raw)?;
            Some(Push::Variable { device, variable, value })
        }
        "OnDataToUI" => {
            if let Some((device, _, text)) = crate::lua_output::parse_lua_output(&e.raw) {
                // A driver that prints the Zigbee mesh event prints its network key too.
                return Some(Push::Output { device, text: c4_zigbee::redact_text(&text).into_owned() });
            }
            if let Some((device, command, mut params)) = crate::ui_events::parse_ui_message(&e.raw) {
                // The whole element again; the fields are already in `params`.
                params.remove("xml");
                return Some(Push::Data { device, command, params });
            }
            bare_data(&e.raw)
        }
        "OnNetworkBindingStatusChanged" => Some(Push::Network {
            device: e.param("iddevice")?.trim().parse().ok()?,
            binding: e.param("idbinding")?.trim().parse().ok()?,
            status: e.param("status")?.trim().to_string(),
        }),
        name => Some(Push::Other { device: e.param("iddevice").and_then(|d| d.trim().parse().ok()), name: name.to_string() }),
    }
}

/// `OnDataToUI` whose data is a bare element: its name, and its text as `value` or its
/// elements' texts by name.
fn bare_data(raw: &str) -> Option<Push> {
    let doc = roxmltree::Document::parse(raw).ok()?;
    let param = |name: &str| doc.descendants().find(|n| n.has_tag_name("param") && n.attribute("name") == Some(name));
    let device = param("iddevice")?.text()?.trim().parse().ok()?;
    let el = param("data")?.children().find(|c| c.is_element())?;
    let mut params = BTreeMap::new();
    let kids: Vec<_> = el.children().filter(|c| c.is_element()).collect();
    if kids.is_empty() {
        params.insert("value".to_string(), el.text().unwrap_or_default().trim().to_string());
    } else {
        for k in kids {
            if !k.children().any(|g| g.is_element()) {
                params.insert(k.tag_name().name().to_string(), k.text().unwrap_or_default().trim().to_string());
            }
        }
    }
    Some(Push::Data { device, command: el.tag_name().name().to_string(), params })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(name: &str, body: &str) -> Event {
        Event { name: name.into(), raw: format!(r#"<c4soap async="1" name="{name}" result="0">{body}</c4soap>"#) }
    }

    #[test]
    fn a_light_turning_on() {
        // As the Virtual Director pushed it for a light proxy's ON.
        let v = ev("OnVariableChanged", r#"<param name="iddevice" type="ulong">1026</param><param name="idvariable" type="ulong">1001</param><param name="type" type="ulong">2</param><param name="value" type="int">100</param>"#);
        assert_eq!(read(&v), Some(Push::Variable { device: 1026, variable: 1001, value: "100".into() }));
        let d = ev("OnDataToUI", r#"<param name="iddevice" type="ulong">1026</param><param name="data" type="xml"><light_level>100</light_level></param><param name="time" type="ulong">1798745800</param>"#);
        let Some(Push::Data { device, command, params }) = read(&d) else { panic!("{:?}", read(&d)) };
        assert_eq!((device, command.as_str(), params["value"].as_str()), (1026, "light_level", "100"));
    }

    #[test]
    fn nested_data_keeps_its_leaves() {
        let d = ev("OnDataToUI", r#"<param name="iddevice" type="ulong">7</param><param name="data" type="xml"><state><level>40</level><on>1</on><more><x>1</x></more></state></param>"#);
        let Some(Push::Data { command, params, .. }) = read(&d) else { panic!() };
        assert_eq!(command, "state");
        assert_eq!(params.len(), 2);
        assert_eq!(params["on"], "1");
    }

    #[test]
    fn driver_output_and_commands() {
        let o = ev("OnDataToUI", r#"<param name="iddevice" type="ulong">1156</param><param name="data" type="xml"><devicecommand><command>LUA_OUTPUT</command><params><param><name>Text</name><value type="XML"><static>Switch not found</static></value></param></params></devicecommand></param>"#);
        assert_eq!(read(&o), Some(Push::Output { device: 1156, text: "Switch not found".into() }));
        let c = ev("OnDataToUI", r#"<param name="iddevice" type="ulong">30</param><param name="data" type="xml"><devicecommand><command>SETUP_REPLY</command><params><param><name>ok</name><value type="STRING"><static>1</static></value></param></params></devicecommand></param>"#);
        let Some(Push::Data { command, params, .. }) = read(&c) else { panic!() };
        assert_eq!((command.as_str(), params["ok"].as_str()), ("SETUP_REPLY", "1"));
    }

    #[test]
    fn network_status_and_others() {
        let n = ev("OnNetworkBindingStatusChanged", r#"<param name="iddevice" type="ulong">405</param><param name="idbinding" type="ulong">6001</param><param name="status" type="string">offline</param>"#);
        assert_eq!(read(&n), Some(Push::Network { device: 405, binding: 6001, status: "offline".into() }));
        assert_eq!(read(&ev("OnAlive", r#"<param name="status" type="string">Idle</param>"#)), None);
        let z = read(&ev("OnZigbeeNodesChanged", "")).unwrap();
        assert_eq!((z.kind(), z.device()), ("other", None));
    }
}
