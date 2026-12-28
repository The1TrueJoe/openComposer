//! What drivers push to their UI (`C4:SendDataToUI`): the replies and progress a driver's
//! web tab or Composer page receives after it sends the driver a command.
//!
//! Director pushes these as `OnDataToUI` events carrying a `devicecommand`. This keeps the
//! last few per device, like [`crate::lua_output::LuaLog`] does for Lua output, so a caller
//! can send a driver a command and read what the driver answered.

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex};

use control4_soap::devicecommand::DeviceCommand;

#[derive(Clone, Debug, serde::Serialize)]
pub struct UiMessage {
    /// Counts messages seen since openComposer connected; lets a caller tell new from old.
    pub seq: u64,
    pub command: String,
    /// Each param's name and value, as the driver sent it.
    pub params: BTreeMap<String, String>,
}

#[derive(Clone, Default)]
pub struct UiLog {
    inner: Arc<Mutex<(u64, BTreeMap<u32, VecDeque<UiMessage>>)>>,
}

const KEEP_PER_DEVICE: usize = 200;

impl UiLog {
    pub fn push(&self, device: u32, command: String, params: BTreeMap<String, String>) {
        let mut g = self.inner.lock().unwrap();
        g.0 += 1;
        let seq = g.0;
        let q = g.1.entry(device).or_default();
        q.push_back(UiMessage {
            seq,
            command,
            params,
        });
        while q.len() > KEEP_PER_DEVICE {
            q.pop_front();
        }
    }

    /// The sequence number of the newest message seen so far (0 if none).
    pub fn mark(&self) -> u64 {
        self.inner.lock().unwrap().0
    }

    /// The device's messages that arrived after `mark`, oldest first.
    pub fn since(&self, device: u32, mark: u64) -> Vec<UiMessage> {
        let g = self.inner.lock().unwrap();
        g.1.get(&device)
            .map(|q| q.iter().filter(|m| m.seq > mark).cloned().collect())
            .unwrap_or_default()
    }
}

/// A DYNAMIC_LIST property's current choices, as the driver publishes them with
/// `C4:UpdatePropertyList` (an `UPDATE_PROPERTY_LIST` push). These are NOT in `GetItems`, and the
/// driver only publishes them at init or when asked (`GET_PROPERTIES`), so we keep the latest per
/// (device, property name) as they arrive.
#[derive(Clone, Default)]
pub struct PropertyLists {
    inner: Arc<Mutex<BTreeMap<(u32, String), Vec<String>>>>,
}

impl PropertyLists {
    /// Record a list from an `UPDATE_PROPERTY_LIST` push (its `Value` is comma-joined; a leading
    /// empty entry is the driver's "(Select)" blank and is kept so the control can show it).
    pub fn set_from_push(&self, device: u32, params: &BTreeMap<String, String>) {
        let (Some(name), Some(value)) = (params.get("Name"), params.get("Value")) else { return };
        let items: Vec<String> = value.split(',').map(|s| s.trim().to_string()).collect();
        self.inner.lock().unwrap().insert((device, name.clone()), items);
    }

    /// Every list captured for a device so far: property name -> choices.
    pub fn for_device(&self, device: u32) -> BTreeMap<String, Vec<String>> {
        self.inner
            .lock()
            .unwrap()
            .iter()
            .filter(|((d, _), _)| *d == device)
            .map(|((_, name), v)| (name.clone(), v.clone()))
            .collect()
    }

    /// Whether anything is stored for this device yet.
    pub fn has(&self, device: u32) -> bool {
        self.inner.lock().unwrap().keys().any(|(d, _)| *d == device)
    }
}

/// `(device, command, params)` from an `OnDataToUI` event, other than Lua output. The Update
/// Manager agent pushes `<updateagent><status>…</status>…</updateagent>` instead: its status is
/// the command, its single-valued fields the params, and the whole element is `xml`. The Z-Wave
/// agent pushes `<zwave><command>…</command>…</zwave>`, kept the same way.
pub fn parse_ui_message(raw: &str) -> Option<(u32, String, BTreeMap<String, String>)> {
    let doc = roxmltree::Document::parse(raw).ok()?;
    let device = doc
        .descendants()
        .find(|n| n.has_tag_name("param") && n.attribute("name") == Some("iddevice"))?
        .text()?
        .trim()
        .parse()
        .ok()?;
    if let Some(u) = doc.descendants().find(|n| n.has_tag_name("updateagent")) {
        let mut params: BTreeMap<String, String> = u
            .children()
            .filter(|c| c.is_element() && !c.children().any(|g| g.is_element()))
            .map(|c| (c.tag_name().name().to_string(), c.text().unwrap_or_default().trim().to_string()))
            .collect();
        let status = params.remove("status")?;
        params.insert("xml".into(), raw[u.range()].to_string());
        return Some((device, status, params));
    }
    if let Some(z) = doc.descendants().find(|n| n.has_tag_name("zwave")) {
        let (command, params) = zwave_push(&raw[z.range()])?;
        return Some((device, command, params));
    }
    let cmd = doc.descendants().find(|n| n.has_tag_name("devicecommand")).and_then(DeviceCommand::from_node)?;
    if cmd.command == "LUA_OUTPUT" {
        return None;
    }
    let params = cmd.params.into_iter().map(|p| (p.name, p.value)).collect();
    Some((device, cmd.command, params))
}

/// A Z-Wave agent push as `(command, params)`.
#[cfg(feature = "zwave")]
fn zwave_push(xml: &str) -> Option<(String, BTreeMap<String, String>)> {
    let p = c4_zwave::parse_push(xml)?;
    let mut params = p.fields;
    for (k, v) in [("result", p.result), ("actor", p.actor), ("operation", p.operation), ("role", p.role)] {
        if !v.is_empty() {
            params.insert(k.into(), v);
        }
    }
    params.insert("xml".into(), xml.to_string());
    Some((p.command, params))
}

/// Without the `zwave` feature, Z-Wave pushes aren't read.
#[cfg(not(feature = "zwave"))]
fn zwave_push(_xml: &str) -> Option<(String, BTreeMap<String, String>)> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_driver_reply() {
        let raw = r#"<c4soap async="1" name="OnDataToUI" result="0"><param name="iddevice" type="ulong">30</param><param name="data" type="xml"><devicecommand><command>SETUP_REPLY</command><params><param><name>json</name><value type="STRING"><static>{"request":"a1","rows":[]}</static></value></param></params></devicecommand></param></c4soap>"#;
        let (device, command, params) = parse_ui_message(raw).unwrap();
        assert_eq!((device, command.as_str()), (30, "SETUP_REPLY"));
        assert_eq!(params["json"], r#"{"request":"a1","rows":[]}"#);
    }

    #[test]
    fn reads_update_agent_pushes() {
        let raw = r#"<c4soap async="1" name="OnDataToUI" result="0"><param name="iddevice" type="ulong">100200</param><param name="data" type="xml"><updateagent><status>device_status</status><deviceid>52</deviceid><devicetype>ts-t4-tabletop8</devicetype><version>3.4.3.727848-res</version><devicestate>Updating</devicestate><valueinfo/></updateagent></param><param name="time" type="ulong">1700000000</param></c4soap>"#;
        let (device, command, params) = parse_ui_message(raw).unwrap();
        assert_eq!((device, command.as_str()), (100200, "device_status"));
        assert_eq!((params["deviceid"].as_str(), params["devicestate"].as_str()), ("52", "Updating"));
        assert!(params["xml"].starts_with("<updateagent>") && params["xml"].ends_with("</updateagent>"));
    }

    #[test]
    #[cfg(feature = "zwave")]
    fn reads_zwave_agent_pushes() {
        let raw = r#"<c4soap async="1" name="OnDataToUI" result="0"><param name="iddevice" type="ulong">100123</param><param name="data" type="xml"><zwave><command>AddRemoveNodeMsg</command><result>success</result><actor>agent</actor><operation>add</operation><timeout>60</timeout><abort>false</abort><uuid/></zwave></param></c4soap>"#;
        let (device, command, params) = parse_ui_message(raw).unwrap();
        assert_eq!((device, command.as_str()), (100123, "AddRemoveNodeMsg"));
        assert_eq!((params["result"].as_str(), params["operation"].as_str(), params["timeout"].as_str()), ("success", "add", "60"));
        assert!(params["xml"].starts_with("<zwave>"));
    }

    #[test]
    fn leaves_lua_output_to_its_own_log() {
        let raw = r#"<c4soap async="1" name="OnDataToUI" result="0"><param name="iddevice" type="ulong">30</param><param name="data" type="xml"><devicecommand><command>LUA_OUTPUT</command><params /></devicecommand></param></c4soap>"#;
        assert!(parse_ui_message(raw).is_none());
    }

    #[test]
    fn keeps_messages_per_device_in_order() {
        let log = UiLog::default();
        log.push(1, "A".into(), BTreeMap::new());
        let mark = log.mark();
        log.push(2, "B".into(), BTreeMap::new());
        log.push(1, "C".into(), BTreeMap::new());
        let got: Vec<String> = log.since(1, mark).into_iter().map(|m| m.command).collect();
        assert_eq!(got, vec!["C".to_string()]);
    }
}
