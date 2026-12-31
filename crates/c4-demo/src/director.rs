//! The pretend Director: a c4soap server over TLS, on an in-memory stream, that answers for
//! the sample house. One [`Demo`] is one house: every stream it opens sees the same live values.
//!
//! What it answers: the connect handshake (`GetVersionInfo`, `GetDirectorInfo`), `Upload`,
//! `GetItems`, `GetVariablesByDevice` and `GetItem` from the house; a keypad's buttons
//! (`GET_PROPERTIES`); the Zigbee reads, with an empty mesh. Commands to lights, the
//! thermostat, the lock and the TVs change their live values. Any other call is answered with
//! success and an empty body, and changes nothing: the pretend Director stores no edits.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::sync::{Arc, Mutex, OnceLock};

use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream};

use crate::house::{self, esc};

/// The Director version the pretend controller reports.
pub const VERSION: &str = "3.3.3.0";

#[derive(Clone)]
struct Var {
    id: u32,
    name: &'static str,
    kind: u32,
    value: String,
}

fn var(id: u32, name: &'static str, kind: u32, value: &str) -> Var {
    Var { id, name, kind, value: value.into() }
}

/// The sample house's live values, shared by every connection to it.
#[derive(Clone)]
pub struct Demo {
    live: Arc<Mutex<BTreeMap<u32, Vec<Var>>>>,
}

impl Default for Demo {
    fn default() -> Self {
        Self::new()
    }
}

impl Demo {
    pub fn new() -> Self {
        let mut live = BTreeMap::new();
        let levels = [(31, 70), (33, 0), (35, 45), (37, 0), (39, 0), (41, 100), (43, 0)];
        for (proxy, level) in levels {
            live.insert(
                proxy,
                vec![var(1000, "LIGHT_STATE", 4, if level > 0 { "1" } else { "0" }), var(1001, "LIGHT_LEVEL", 2, &level.to_string())],
            );
        }
        for (tv, on) in [(61, true), (67, false)] {
            live.insert(
                tv,
                vec![
                    var(1000, "POWER_STATE", 4, if on { "1" } else { "0" }),
                    var(1001, "CURRENT_VOLUME_LEVEL", 2, "24"),
                    var(1002, "CURRENT_INPUT", 2, "1000"),
                    var(1003, "CURRENT_MUTE", 4, "0"),
                ],
            );
        }
        live.insert(
            71,
            vec![
                var(1000, "HVAC_MODE", 1, "Heat"),
                var(1001, "TEMPERATURE_F", 3, "70"),
                var(1002, "HEAT_SETPOINT_F", 3, "69"),
                var(1003, "COOL_SETPOINT_F", 3, "76"),
                var(1004, "HUMIDITY", 2, "41"),
            ],
        );
        live.insert(91, vec![var(1000, "LOCK_STATUS", 1, "locked"), var(1001, "BATTERY_LEVEL", 2, "86")]);
        live.insert(
            11,
            vec![
                var(1000, "CURRENT_SELECTED_DEVICE", 2, "65"),
                var(1001, "CURRENT_VIDEO_DEVICE", 2, "65"),
                var(1002, "POWER_STATE", 4, "1"),
                var(1003, "CURRENT_VOLUME", 2, "32"),
                var(1004, "IS_MUTED", 4, "0"),
            ],
        );
        Self { live: Arc::new(Mutex::new(live)) }
    }

    /// A new connection to the pretend Director: hand it to
    /// `c4_soap::soap::Connection::connect_over` as the stream to a controller. Needs a Tokio
    /// runtime; the server side runs as a task on it until the client closes its end.
    pub fn open(&self) -> DuplexStream {
        let (client, server) = tokio::io::duplex(1 << 20);
        let me = self.clone();
        tokio::spawn(async move { me.serve(server).await });
        client
    }

    async fn serve(&self, stream: DuplexStream) {
        let Ok(tls) = acceptor().accept(stream).await else { return };
        let (mut r, mut w) = tokio::io::split(tls);
        let mut buf: Vec<u8> = Vec::new();
        let mut chunk = vec![0u8; 1 << 16];
        loop {
            let n = match r.read(&mut chunk).await {
                Ok(0) | Err(_) => return,
                Ok(n) => n,
            };
            buf.extend_from_slice(&chunk[..n]);
            while let Some(pos) = buf.iter().position(|b| *b == 0) {
                let msg: Vec<u8> = buf.drain(..=pos).collect();
                let text = String::from_utf8_lossy(&msg[..msg.len() - 1]).into_owned();
                for reply in self.answer(&text) {
                    let mut out = reply.into_bytes();
                    out.push(0);
                    if w.write_all(&out).await.is_err() || w.flush().await.is_err() {
                        return;
                    }
                }
            }
        }
    }

    /// The replies to one message: none for an async call that has no answer, one for a
    /// synchronous call, an event for an async Zigbee read.
    pub fn answer(&self, msg: &str) -> Vec<String> {
        let Ok(doc) = roxmltree::Document::parse(msg) else { return vec![] };
        let root = doc.root_element();
        let method = root.attribute("name").unwrap_or_default().to_string();
        let params: BTreeMap<String, roxmltree::Node> = root
            .children()
            .filter(|c| c.has_tag_name("param"))
            .filter_map(|c| Some((c.attribute("name")?.to_string(), c)))
            .collect();
        let text = |name: &str| params.get(name).and_then(|n| n.text()).unwrap_or_default().trim().to_string();
        let num = |name: &str| text(name).parse::<u32>().unwrap_or(0);
        if root.attribute("async").is_some_and(|a| a.eq_ignore_ascii_case("true")) {
            return zigbee_event(&method, num("iddevice")).into_iter().collect();
        }
        let body = match method.as_str() {
            "GetVersionInfo" => format!(r#"<versions><version name="Director" version="{VERSION}" /></versions>"#),
            "GetDirectorInfo" => format!(
                "<directorinfo><name>{}</name><uuid>demo-juniper-house</uuid><devId>{}</devId></directorinfo>",
                esc(house::PROJECT),
                house::CONTROLLER
            ),
            "Upload" => house::upload_xml(),
            "GetItems" => house::items_xml(),
            "GetVariablesByDevice" => self.variables(num("iddevice")),
            "SendToDevice" => {
                let cmd = params
                    .get("data")
                    .and_then(|d| d.descendants().find(|n| n.has_tag_name("devicecommand")))
                    .and_then(c4_soap::devicecommand::DeviceCommand::from_node);
                match cmd {
                    Some(c) => {
                        let args: BTreeMap<String, String> = c.params.iter().map(|p| (p.name.clone(), p.value.trim().to_string())).collect();
                        self.device_command(num("iddevice"), c.command.trim(), &args)
                    }
                    None => String::new(),
                }
            }
            _ => String::new(),
        };
        vec![format!(r#"<c4soap name="{}" seq="0" result="1">{body}</c4soap>"#, esc(&method))]
    }

    fn variables(&self, device: u32) -> String {
        let live = self.live.lock().unwrap();
        let mut out = String::from("<variables>");
        for v in live.get(&device).into_iter().flatten() {
            let _ = write!(
                out,
                r#"<variable deviceid="{device}" variableid="{}" name="{}" type="{}" readonly="1" hidden="0" description="">{}</variable>"#,
                v.id,
                v.name,
                v.kind,
                esc(&v.value)
            );
        }
        out.push_str("</variables>");
        out
    }

    /// A devicecommand: a read answered from the house, or a command that changes a live value.
    fn device_command(&self, device: u32, command: &str, args: &BTreeMap<String, String>) -> String {
        if command == "GET_PROPERTIES" && house::driver_of(device) == Some("keypad_proxy.c4i") {
            let mut out = String::from("<BUTTON_LIST_INFO>");
            for (id, name) in house::keypad_buttons(device) {
                let _ = write!(
                    out,
                    "<KEYPAD_BUTTON_INFO><BUTTON_ID>{id}</BUTTON_ID><NAME>{}</NAME><SLOTS>1</SLOTS><LED_BEHAVIOR>0</LED_BEHAVIOR><ON_COLOR>0000ff</ON_COLOR><OFF_COLOR>000000</OFF_COLOR><CURRENT_COLOR>000000</CURRENT_COLOR><ENGRAVING>{}</ENGRAVING></KEYPAD_BUTTON_INFO>",
                    esc(name),
                    esc(&name.to_uppercase())
                );
            }
            out.push_str("</BUTTON_LIST_INFO>");
            return out;
        }
        let mut live = self.live.lock().unwrap();
        let Some(vars) = live.get_mut(&device) else { return String::new() };
        let arg = |k: &str| args.get(k).cloned().unwrap_or_default();
        let tv = device == 61 || device == 67;
        let changes: Vec<(&str, String)> = match command {
            "ON" if tv => vec![("POWER_STATE", "1".into())],
            "OFF" if tv => vec![("POWER_STATE", "0".into())],
            "ON" => vec![("LIGHT_LEVEL", "100".into()), ("LIGHT_STATE", "1".into())],
            "OFF" => vec![("LIGHT_LEVEL", "0".into()), ("LIGHT_STATE", "0".into())],
            "TOGGLE" => {
                let on = vars.iter().any(|v| v.name == "LIGHT_STATE" && v.value == "1");
                if on {
                    vec![("LIGHT_LEVEL", "0".into()), ("LIGHT_STATE", "0".into())]
                } else {
                    vec![("LIGHT_LEVEL", "100".into()), ("LIGHT_STATE", "1".into())]
                }
            }
            "SET_LEVEL" | "RAMP_TO_LEVEL" => {
                let level = arg("LEVEL").parse::<u32>().unwrap_or(0).min(100);
                vec![("LIGHT_LEVEL", level.to_string()), ("LIGHT_STATE", if level > 0 { "1" } else { "0" }.into())]
            }
            "SET_VOLUME_LEVEL" => vec![("CURRENT_VOLUME_LEVEL", arg("LEVEL"))],
            "SET_INPUT" => vec![("CURRENT_INPUT", arg("INPUT"))],
            "SET_SETPOINT_HEAT" => vec![("HEAT_SETPOINT_F", arg("SETPOINT"))],
            "SET_SETPOINT_COOL" => vec![("COOL_SETPOINT_F", arg("SETPOINT"))],
            "SET_MODE_HVAC" => vec![("HVAC_MODE", arg("MODE"))],
            "LOCK" => vec![("LOCK_STATUS", "locked".into())],
            "UNLOCK" => vec![("LOCK_STATUS", "unlocked".into())],
            _ => vec![],
        };
        for (name, value) in changes {
            if let Some(v) = vars.iter_mut().find(|v| v.name == name) {
                v.value = value;
            }
        }
        String::new()
    }
}

/// The house has no Zigbee radios on its pretend controller: each Zigbee read gets its event at
/// once, empty, instead of the client waiting out its timeout.
fn zigbee_event(method: &str, server: u32) -> Option<String> {
    let (event, param) = match method {
        "GetZigbeeZserverInfo" => ("OnZigbeeZserverChanged", "zserver"),
        "GetZigbeeMeshInfo" => ("OnZigbeeMeshChanged", "mesh"),
        "GetAllZigbeeNodes" => ("OnZigbeeNodesChanged", "znodes"),
        "GetZigbeeZaps" => ("OnZigbeeZapsChanged", "zaps"),
        _ => return None,
    };
    Some(format!(
        r#"<c4soap name="{event}" async="1"><param name="id" type="number">{server}</param><param name="{param}" type="string"></param></c4soap>"#
    ))
}

/// The pretend controller's certificate, made once per run.
fn acceptor() -> tokio_rustls::TlsAcceptor {
    static ACCEPTOR: OnceLock<tokio_rustls::TlsAcceptor> = OnceLock::new();
    ACCEPTOR
        .get_or_init(|| {
            let cert = rcgen::generate_simple_self_signed(vec!["demo.opencomposer.invalid".to_string()]).expect("a self-signed certificate");
            let der = cert.cert.der().clone();
            let key = rustls::pki_types::PrivateKeyDer::Pkcs8(cert.key_pair.serialize_der().into());
            let provider = Arc::new(rustls::crypto::ring::default_provider());
            let config = rustls::ServerConfig::builder_with_provider(provider)
                .with_safe_default_protocol_versions()
                .expect("ring supports the default TLS versions")
                .with_no_client_auth()
                .with_single_cert(vec![der], key)
                .expect("the demo certificate");
            tokio_rustls::TlsAcceptor::from(Arc::new(config))
        })
        .clone()
}

/// A throwaway client identity (certificate PEM, key PEM), for connecting to the pretend
/// Director without a real certificate. Made once per run.
pub fn client_identity() -> (String, String) {
    static ID: OnceLock<(String, String)> = OnceLock::new();
    ID.get_or_init(|| {
        let cert = rcgen::generate_simple_self_signed(vec!["opencomposer-demo-client".to_string()]).expect("a self-signed certificate");
        (cert.cert.pem(), cert.key_pair.serialize_pem())
    })
    .clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_client_connects_reads_and_commands() {
        let demo = Demo::new();
        let (cert, key) = client_identity();
        let id = c4_soap::soap::Identity::from_pem(cert.as_bytes(), key.as_bytes()).unwrap();
        let conn = c4_soap::soap::Connection::connect_over(demo.open(), "demo.opencomposer.invalid", &id, None).await.unwrap();
        let v = conn.call(c4_soap::soap::Call::new("GetVersionInfo")).await.unwrap();
        assert!(v.raw.contains(VERSION));
        let up = conn.call(c4_soap::soap::Call::new("Upload").num("flags", 32)).await.unwrap();
        assert!(c4_project::Project::parse(up.body()).is_ok());
        let cmd = c4_soap::devicecommand::DeviceCommand::new("SET_LEVEL").params([("LEVEL", "INTEGER", "30")]);
        conn.call(c4_soap::soap::Call::new("SendToDevice").num("iddevice", 35).xml("data", cmd)).await.unwrap();
        let vars = conn.call(c4_soap::soap::Call::new("GetVariablesByDevice").num("iddevice", 35)).await.unwrap();
        assert!(vars.raw.contains(r#"name="LIGHT_LEVEL" type="2" readonly="1" hidden="0" description="">30<"#), "{}", vars.raw);
        let keys = conn.call(c4_soap::soap::Call::new("SendToDevice").num("iddevice", 51).xml("data", c4_soap::devicecommand::DeviceCommand::new("GET_PROPERTIES"))).await.unwrap();
        assert!(keys.body().contains("<NAME>Pendants</NAME>"));
    }
}
