//! The Communication agent (`control4_agent_videointercom.c4i`, intercom): what it answers and
//! what it takes, as Composer's Communication editor uses it.
//!
//! Every command is a `<devicecommand>` to the agent's item over `SendToDevice`. Reads
//! (`GET_ENDPOINT_LIST`, `GET_GROUPS`, `GET_TIMEOUT`, the Communication Server and gateway
//! reads) are parsed here; changes are [`Command`]s the caller wraps in its own call type.
//!
//! Verified on the Virtual Director: every read, groups (create, members, ring type, rename,
//! delete) and the answer timeout. The Communication Server, external device and advanced
//! writes ([`IntercomChange`]) match what Composer sends but haven't been sent to a controller.
//!
//! SIP passwords never leave this module: the parsers skip them, and the one write that takes
//! one ([`ExDeviceSpec`]) never serializes it.
//!
//! Protocol only: no project model, no app types.

use roxmltree::Node;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// One agent command: its name and `(param, type, value)` params, in order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Command {
    pub name: &'static str,
    pub params: Vec<(&'static str, &'static str, String)>,
}

impl Command {
    fn new(name: &'static str, params: Vec<(&'static str, &'static str, String)>) -> Self {
        Self { name, params }
    }
}

/// Item ids from here up are external devices (SIP phones, the mobile app), not project items.
pub const EXTERNAL_FROM: u32 = 101000;

/// The answer ("popup") timeout range the agent takes, in seconds, and its default.
pub const TIMEOUT_MIN: u32 = 10;
pub const TIMEOUT_MAX: u32 = 120;
pub const TIMEOUT_DEFAULT: u32 = 40;

/// How a group's call rings its members.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum RingType {
    /// Every member at once.
    #[default]
    #[serde(rename = "RING_ALL", alias = "ring_all")]
    RingAll,
    /// One member after another, in the group's order.
    #[serde(rename = "HUNT", alias = "hunt")]
    Hunt,
}

impl RingType {
    pub fn wire(self) -> &'static str {
        match self {
            Self::RingAll => "RING_ALL",
            Self::Hunt => "HUNT",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::RingAll => "ring all",
            Self::Hunt => "hunt (one after another)",
        }
    }

    /// Missing or unknown reads as ring all, as the agent treats it.
    pub fn parse(s: &str) -> Self {
        if s.trim().eq_ignore_ascii_case("HUNT") {
            Self::Hunt
        } else {
            Self::RingAll
        }
    }
}

fn text(n: Node<'_, '_>, tag: &str) -> String {
    n.children()
        .find(|c| c.has_tag_name(tag))
        .and_then(|c| c.text())
        .unwrap_or_default()
        .trim()
        .to_string()
}

fn num(n: Node<'_, '_>, tag: &str) -> Option<u32> {
    text(n, tag).parse().ok()
}

fn truthy(s: &str) -> bool {
    s.eq_ignore_ascii_case("true") || s == "1"
}

fn flag(n: Node<'_, '_>, tag: &str) -> bool {
    truthy(&text(n, tag))
}

fn doc(xml: &str) -> Option<roxmltree::Document<'_>> {
    roxmltree::Document::parse(xml).ok()
}

/// The text of the first element named `tag` anywhere in `xml`.
pub fn tag_text(xml: &str, tag: &str) -> Option<String> {
    let d = doc(xml)?;
    let n = d.descendants().find(|n| n.has_tag_name(tag))?;
    Some(n.text().unwrap_or_default().trim().to_string())
}

/// A device name as the agent writes it: ``Room`Name``, which Composer shows as "Room - Name".
pub fn display_name(s: &str) -> String {
    s.replace('`', " - ")
}

// ---- Groups and members --------------------------------------------------------------------------

/// A group member as `GET_GROUPS` and `GET_DEVICES` list it (its SIP password left out).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Member {
    pub id: u32,
    pub name: String,
    pub room: String,
    pub door_station: bool,
    pub mobile_user: bool,
    /// The SIP user; `admin` is never a member.
    #[serde(default)]
    pub user: String,
}

impl Member {
    /// Composer's rule for who may be in a group: a local device that isn't a door station,
    /// or an external one that is the mobile app; never the SIP `admin` user.
    pub fn can_join(&self) -> bool {
        if self.user.eq_ignore_ascii_case("admin") {
            return false;
        }
        if self.id >= EXTERNAL_FROM {
            self.mobile_user
        } else {
            !self.door_station
        }
    }
}

fn member(n: Node<'_, '_>) -> Option<Member> {
    Some(Member {
        id: num(n, "deviceId")?,
        name: display_name(&text(n, "name")),
        room: text(n, "room"),
        door_station: flag(n, "isDoorStation"),
        mobile_user: flag(n, "isMobileUser"),
        user: text(n, "user"),
    })
}

/// A group as `GET_GROUPS` answers it. Id 0 is the agent's own "All".
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Group {
    pub id: u32,
    pub name: String,
    pub ring_type: RingType,
    pub members: Vec<Member>,
}

/// Every `<group>` with a `groupId` (any reply holding `<groups>`: `GET_GROUPS`,
/// `GET_ENDPOINT_LIST`).
pub fn parse_groups(xml: &str) -> Vec<Group> {
    let Some(d) = doc(xml) else { return vec![] };
    d.descendants()
        .filter(|n| n.has_tag_name("group"))
        .filter_map(|g| {
            let id = num(g, "groupId")?;
            let members = g
                .children()
                .find(|c| c.has_tag_name("devices"))
                .map(|ds| {
                    ds.children()
                        .filter(|c| c.has_tag_name("device"))
                        .filter_map(member)
                        .collect()
                })
                .unwrap_or_default();
            Some(Group {
                id,
                name: text(g, "name"),
                ring_type: RingType::parse(&text(g, "ringType")),
                members,
            })
        })
        .collect()
}

/// The local intercom devices `GET_DEVICES` lists (a `<devices>` not inside a group).
pub fn parse_devices(xml: &str) -> Vec<Member> {
    let Some(d) = doc(xml) else { return vec![] };
    d.descendants()
        .filter(|n| {
            n.has_tag_name("device")
                && !n
                    .ancestors()
                    .any(|a| a.has_tag_name("group") || a.has_tag_name("device_list"))
        })
        .filter(|n| n.children().any(|c| c.has_tag_name("deviceId")))
        .filter_map(member)
        .collect()
}

/// `SET_GROUP_DEVICES`'s `xml`: the members in order, by id only. The agent fills in each
/// member's name, room and SIP details from its own record (seen on the Virtual Director).
pub fn members_xml(ids: &[u32]) -> String {
    let inner: String = ids
        .iter()
        .map(|id| format!("<device><deviceId>{id}</deviceId></device>"))
        .collect();
    format!("<devices>{inner}</devices>")
}

/// Why `name` can't be a group's name, as Composer's dialog checks it: not empty, at most 30
/// characters, none of `'`, `@`, `!` (the name is the SIP address, `name@controller`), and not
/// "All", the agent's own group.
pub fn group_name_problem(name: &str) -> Option<String> {
    let n = name.trim();
    if n.is_empty() {
        return Some("a group needs a name".into());
    }
    if n.chars().count() > 30 {
        return Some(format!(
            "a group name is at most 30 characters (“{n}” has {})",
            n.chars().count()
        ));
    }
    if let Some(c) = n.chars().find(|c| matches!(c, '\'' | '@' | '!')) {
        return Some(format!("a group name can't have {c} in it"));
    }
    if n.eq_ignore_ascii_case("all") {
        return Some("“All” is the agent's own group of every device".into());
    }
    None
}

// ---- Endpoints (GET_ENDPOINT_LIST) ----------------------------------------------------------------

/// One intercom endpoint (a touch screen, door station…) as `GET_ENDPOINT_LIST` reports it.
/// Do Not Disturb and Monitor Mode are the endpoint's own settings (set on the touch screen),
/// so they're read here and never written.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Endpoint {
    pub id: u32,
    pub name: String,
    pub door_station: bool,
    pub has_camera: bool,
    pub has_dnd: bool,
    /// `dndSetting` as the agent has it.
    pub dnd: String,
    pub has_monitor_mode: bool,
    /// `monitorMode` as the agent has it.
    pub monitor_mode: String,
    pub auto_answer: String,
    pub exclude_from_nav: bool,
    /// `currentState`: 0 not ready, 1 idle, 2 busy, 3 at its call limit.
    pub state: Option<u32>,
}

pub fn state_label(state: u32) -> &'static str {
    match state {
        0 => "not ready",
        1 => "idle",
        2 => "busy",
        3 => "at its call limit",
        _ => "unknown",
    }
}

pub fn parse_endpoints(xml: &str) -> Vec<Endpoint> {
    let Some(d) = doc(xml) else { return vec![] };
    let Some(list) = d.descendants().find(|n| n.has_tag_name("endpoint_list")) else {
        return vec![];
    };
    let Some(devices) = list.children().find(|c| c.has_tag_name("devices")) else {
        return vec![];
    };
    devices
        .children()
        .filter(|c| c.has_tag_name("device"))
        .filter_map(|dev| {
            let props = dev.children().find(|c| c.has_tag_name("device_props"))?;
            let state = dev.children().find(|c| c.has_tag_name("device_state"));
            let s = |tag: &str| state.map(|st| text(st, tag)).unwrap_or_default();
            Some(Endpoint {
                id: num(props, "deviceId")?,
                name: display_name(&text(props, "displayName")),
                door_station: flag(props, "isDoorStation"),
                has_camera: flag(props, "hasCamera"),
                has_dnd: flag(props, "hasDoNotDisturb"),
                dnd: s("dndSetting"),
                has_monitor_mode: flag(props, "hasMonitorMode"),
                monitor_mode: s("monitorMode"),
                auto_answer: s("autoAnswer"),
                exclude_from_nav: truthy(&s("excludeFromNav")),
                state: s("currentState").parse().ok(),
            })
        })
        .collect()
}

/// `GET_TIMEOUT`'s `<timeout><value>40</value></timeout>`; out of range reads as the default,
/// as Composer shows it.
pub fn parse_timeout(xml: &str) -> Option<u32> {
    let v: u32 = tag_text(xml, "value")?.parse().ok()?;
    Some(if (TIMEOUT_MIN..=TIMEOUT_MAX).contains(&v) {
        v
    } else {
        TIMEOUT_DEFAULT
    })
}

// ---- External devices ------------------------------------------------------------------------------

/// An external device (`GET_EXDEVICES`): a SIP phone or the mobile app. Its password isn't kept.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ExDevice {
    pub id: u32,
    pub caller_id: String,
    pub sip_aor: String,
    pub email: String,
    pub door_station: bool,
    pub mobile_user: bool,
    pub exclude_from_nav: bool,
}

pub fn parse_exdevices(xml: &str) -> Vec<ExDevice> {
    let Some(d) = doc(xml) else { return vec![] };
    d.descendants()
        .filter(|n| n.has_tag_name("exdevice"))
        .filter_map(|n| {
            Some(ExDevice {
                id: num(n, "deviceId")?,
                caller_id: text(n, "callerId"),
                sip_aor: text(n, "sipAOR"),
                email: text(n, "email"),
                door_station: flag(n, "isDoorStation"),
                mobile_user: flag(n, "isMobileUser"),
                exclude_from_nav: flag(n, "excludeFromNav"),
            })
        })
        .collect()
}

/// What `add_external_device`/`edit_external_device` send: the agent takes all of it on every
/// add and edit, the password included.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ExDeviceSpec {
    /// The name calls from it show.
    pub caller_id: String,
    /// Its SIP address, `user@host`.
    pub sip_aor: String,
    /// Its SIP password. Never shown or returned once given.
    #[serde(default, skip_serializing)]
    pub password: Option<String>,
    #[serde(default)]
    pub email: String,
    #[serde(default)]
    pub door_station: bool,
    #[serde(default)]
    pub mobile_user: bool,
    #[serde(default)]
    pub exclude_from_nav: bool,
    /// A camera to show with its calls: the camera's name, device and proxy ids.
    #[serde(default)]
    pub alt_camera: Option<AltCamera>,
    /// Up to two custom buttons on the call screen: their labels (none = not used).
    #[serde(default)]
    pub custom_button1: Option<String>,
    #[serde(default)]
    pub custom_button2: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AltCamera {
    pub name: String,
    pub device: u32,
    pub proxy: u32,
}

impl ExDeviceSpec {
    fn validate(&self) -> Result<(), String> {
        if self.caller_id.trim().is_empty() {
            return Err("an external device needs a caller id".into());
        }
        let aor = self.sip_aor.trim();
        if aor
            .split_once('@')
            .is_none_or(|(u, h)| u.is_empty() || h.is_empty())
        {
            return Err(format!("the SIP address is user@host (got “{aor}”)"));
        }
        if self.password.as_deref().is_none_or(str::is_empty) {
            return Err(
                "give the device's SIP password: the agent takes it on every add and edit".into(),
            );
        }
        Ok(())
    }

    /// The 17 params `ADD_EXDEVICE`/`EDIT_EXDEVICE` take; `id` -1 for a new one.
    fn params(&self, id: i64) -> Vec<(&'static str, &'static str, String)> {
        let b = |v: bool| if v { "True" } else { "False" }.to_string();
        let cam = self.alt_camera.clone().unwrap_or_default();
        let has_cam = self.alt_camera.is_some();
        let button = |l: &Option<String>| {
            (
                l.as_deref().is_some_and(|s| !s.trim().is_empty()),
                l.clone().unwrap_or_default().trim().to_string(),
            )
        };
        let (b1, l1) = button(&self.custom_button1);
        let (b2, l2) = button(&self.custom_button2);
        vec![
            ("deviceId", "STRING", id.to_string()),
            ("callerId", "STRING", self.caller_id.trim().into()),
            ("sipAOR", "STRING", self.sip_aor.trim().into()),
            (
                "password",
                "STRING",
                self.password.clone().unwrap_or_default(),
            ),
            ("email", "STRING", self.email.trim().into()),
            ("useAltCamera", "BOOL", b(has_cam)),
            ("altCameraName", "STRING", cam.name),
            ("altCameraDevId", "STRING", cam.device.to_string()),
            ("altCameraProxyId", "STRING", cam.proxy.to_string()),
            ("isDoorStation", "BOOL", b(self.door_station)),
            ("isMobileUser", "BOOL", b(self.mobile_user)),
            ("currentState", "STRING", "0".into()),
            ("useCustomButton1", "BOOL", b(b1)),
            ("customButton1Label", "STRING", l1),
            ("useCustomButton2", "BOOL", b(b2)),
            ("customButton2Label", "STRING", l2),
            ("excludeFromNav", "BOOL", b(self.exclude_from_nav)),
        ]
    }
}

// ---- Communication Server and advanced settings -------------------------------------------------

/// The Communication Server mode (`GET_COMMSERVER_MODE`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CommServerMode {
    Disabled,
    /// Connect to another controller that is a Communication Server.
    Client,
    /// This controller is the Communication Server (a CA-10, CORE 5 or EA-5 only).
    Server,
}

impl CommServerMode {
    pub fn wire(self) -> &'static str {
        match self {
            Self::Disabled => "Disabled",
            Self::Client => "Client",
            Self::Server => "Server",
        }
    }

    /// `None` for "Not Set" (the agent hasn't settled yet) or an empty reply.
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "disabled" => Some(Self::Disabled),
            "client" => Some(Self::Client),
            "server" => Some(Self::Server),
            _ => None,
        }
    }
}

/// The controllers that may be a Communication Server, by `GET_PROXY_SERVER`'s `deviceName`.
pub fn can_be_server(device_name: &str) -> bool {
    ["Control4 CA-10", "Control4 CORE 5", "Control4 EA-5"]
        .iter()
        .any(|m| m.eq_ignore_ascii_case(device_name.trim()))
}

/// A residence controller a Communication Server knows.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CommServerController {
    /// Letters, digits and `_`.
    pub name: String,
    /// IPv4, with an optional `:port`.
    pub address: String,
    /// Digits only.
    pub extension: String,
    /// Letters, digits and `_`.
    pub group: String,
}

fn word(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// IPv4 with an optional `:port`.
pub fn is_address(s: &str) -> bool {
    let (ip, port) = match s.split_once(':') {
        Some((ip, port)) => (ip, Some(port)),
        None => (s, None),
    };
    ip.parse::<std::net::Ipv4Addr>().is_ok()
        && port.is_none_or(|p| p.parse::<u16>().is_ok_and(|p| p > 0))
}

impl CommServerController {
    fn validate(&self) -> Result<(), String> {
        if !word(self.name.trim()) {
            return Err(format!(
                "a controller name is letters, digits and _ (got “{}”)",
                self.name
            ));
        }
        if !word(self.group.trim()) {
            return Err(format!(
                "a controller group is letters, digits and _ (got “{}”)",
                self.group
            ));
        }
        if !is_address(self.address.trim()) {
            return Err(format!(
                "a controller address is an IPv4 address with an optional :port (got “{}”)",
                self.address
            ));
        }
        let ext = self.extension.trim();
        if ext.is_empty() || !ext.chars().all(|c| c.is_ascii_digit()) {
            return Err(format!("an extension is digits (got “{ext}”)"));
        }
        Ok(())
    }

    fn xml(&self) -> String {
        let e = control4_soap::xml::escape;
        format!(
            "<controller><name>{}</name><address>{}</address><extension>{}</extension><group>{}</group></controller>",
            e(self.name.trim()),
            e(self.address.trim()),
            e(self.extension.trim()),
            e(self.group.trim())
        )
    }
}

pub fn parse_controllers(xml: &str) -> Vec<CommServerController> {
    let Some(d) = doc(xml) else { return vec![] };
    d.descendants()
        .filter(|n| n.has_tag_name("controller"))
        .map(|n| CommServerController {
            name: text(n, "name"),
            address: text(n, "address"),
            extension: text(n, "extension"),
            group: text(n, "group"),
        })
        .collect()
}

/// `GET_COMMSERVER_EVENTS`: `<events><event id="1">NAME</event>…</events>`, as (id, name).
pub fn parse_events(xml: &str) -> Vec<(u32, String)> {
    let Some(d) = doc(xml) else { return vec![] };
    d.descendants()
        .filter(|n| n.has_tag_name("event"))
        .filter_map(|n| {
            Some((
                n.attribute("id")?.trim().parse().ok()?,
                n.text().unwrap_or_default().trim().to_string(),
            ))
        })
        .collect()
}

/// One of the Advanced tab's on/off settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum IntercomOption {
    /// TLS to the SIP gateway.
    GatewayTls,
    /// Encrypted media (SRTP) with the gateway.
    GatewaySrtp,
    /// Secure all communication.
    StrictSecurity,
    NewAltCameraMode,
    /// Take a snapshot when a doorbell is pressed.
    SnapshotOnDoorbell,
}

impl IntercomOption {
    pub const ALL: [IntercomOption; 5] = [
        Self::GatewayTls,
        Self::GatewaySrtp,
        Self::StrictSecurity,
        Self::NewAltCameraMode,
        Self::SnapshotOnDoorbell,
    ];

    /// (read command, reply element, write command, write param).
    pub fn wire(self) -> (&'static str, &'static str, &'static str, &'static str) {
        match self {
            Self::GatewayTls => ("GetGatewayTls", "gateway_tls", "GatewayTls", "tls"),
            Self::GatewaySrtp => ("GetGatewaySrtp", "gateway_srtp", "GatewaySrtp", "srtp"),
            Self::StrictSecurity => (
                "GET_STRICT",
                "use_strict_security",
                "SET_STRICT",
                "use_strict_security",
            ),
            Self::NewAltCameraMode => (
                "GET_NEW_ALT_CAMERA_MODE",
                "alt_camera_mode",
                "SET_NEW_ALT_CAMERA_MODE",
                "new_alt_camera_mode",
            ),
            Self::SnapshotOnDoorbell => (
                "GET_SNAPSHOT_UPLOADER_ENABLED",
                "snapshot_uploader_enabled",
                "SET_SNAPSHOT_UPLOADER_ENABLED",
                "snapshot_uploader_enabled",
            ),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::GatewayTls => "gateway TLS",
            Self::GatewaySrtp => "gateway SRTP",
            Self::StrictSecurity => "secure all communication",
            Self::NewAltCameraMode => "new alternate camera mode",
            Self::SnapshotOnDoorbell => "snapshot on doorbell press",
        }
    }

    /// The setting from its read's reply (`<use_strict_security><value>False</value>…` or
    /// `<gateway_tls>true</gateway_tls>`); `None` when the reply doesn't say.
    pub fn parse(self, xml: &str) -> Option<bool> {
        let d = doc(xml)?;
        let n = d.descendants().find(|n| n.has_tag_name(self.wire().1))?;
        let t = n
            .children()
            .find(|c| c.has_tag_name("value"))
            .and_then(|v| v.text())
            .or(n.text())?
            .trim()
            .to_string();
        (!t.is_empty()).then(|| truthy(&t))
    }
}

/// `GET_PROXY_SERVER`: which SIP proxy the agent uses and the controller's model.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ProxyServer {
    /// 0 = SipProxy, 1 = FreeSwitch.
    pub proxy_type: Option<u32>,
    pub device: Option<u32>,
    pub proxy: Option<u32>,
    pub device_name: String,
}

pub fn parse_proxy_server(xml: &str) -> ProxyServer {
    let Some(d) = doc(xml) else {
        return ProxyServer::default();
    };
    let Some(n) = d.descendants().find(|n| n.has_tag_name("proxyServer")) else {
        return ProxyServer::default();
    };
    ProxyServer {
        proxy_type: num(n, "proxyType"),
        device: num(n, "deviceId"),
        proxy: num(n, "proxyId"),
        device_name: text(n, "deviceName"),
    }
}

// ---- Changes not verified on a controller -----------------------------------------------------------

/// A Communication agent setting besides its groups and timeout: the Communication Server,
/// external devices and the Advanced tab. These match what Composer sends but haven't been
/// sent to a controller (Server mode needs a CA-10, CORE 5 or EA-5).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "setting", rename_all = "snake_case")]
pub enum IntercomChange {
    /// Disabled, Client (connect to a Communication Server) or Server.
    CommServerMode {
        mode: CommServerMode,
    },
    /// Connect to the Communication Server at `address` (IPv4, optional `:port`); sets Client mode too.
    CommServerAddress {
        address: String,
    },
    /// Server mode: add a residence controller.
    AddCommServerController {
        controller: CommServerController,
    },
    /// Server mode: change the residence controller named `original`.
    EditCommServerController {
        original: String,
        controller: CommServerController,
    },
    RemoveCommServerController {
        name: String,
    },
    /// A remote event other controllers can send ("When remote event NAME is received").
    AddCommServerEvent {
        name: String,
    },
    EditCommServerEvent {
        original: String,
        name: String,
    },
    RemoveCommServerEvent {
        name: String,
    },
    /// One of the Advanced tab's on/off settings.
    Option {
        option: IntercomOption,
        on: bool,
    },
    /// Ask the agent to re-register with the SIP gateway ("Refresh Gateway").
    RefreshGateway,
    AddExternalDevice {
        device: ExDeviceSpec,
    },
    /// Change external device `id` (from 101000). Give the whole spec, the password included.
    EditExternalDevice {
        id: u32,
        device: ExDeviceSpec,
    },
    RemoveExternalDevice {
        id: u32,
    },
}

impl IntercomChange {
    pub fn validate(&self) -> Result<(), String> {
        let event = |n: &str| {
            if word(n.trim()) {
                Ok(())
            } else {
                Err(format!(
                    "a remote event name is letters, digits and _ (got “{n}”)"
                ))
            }
        };
        let ex = |id: u32| {
            if id >= EXTERNAL_FROM {
                Ok(())
            } else {
                Err(format!(
                    "external devices have ids from {EXTERNAL_FROM} (got {id})"
                ))
            }
        };
        match self {
            Self::CommServerMode { .. } | Self::Option { .. } | Self::RefreshGateway => Ok(()),
            Self::CommServerAddress { address } => {
                if is_address(address.trim()) {
                    Ok(())
                } else {
                    Err(format!(
                        "the server address is an IPv4 address with an optional :port (got “{address}”)"
                    ))
                }
            }
            Self::AddCommServerController { controller } => controller.validate(),
            Self::EditCommServerController {
                original,
                controller,
            } => {
                if original.trim().is_empty() {
                    return Err("say which controller to change (its current name)".into());
                }
                controller.validate()
            }
            Self::RemoveCommServerController { name } => {
                if name.trim().is_empty() {
                    Err("say which controller to remove".into())
                } else {
                    Ok(())
                }
            }
            Self::AddCommServerEvent { name } | Self::RemoveCommServerEvent { name } => event(name),
            Self::EditCommServerEvent { original, name } => event(original).and(event(name)),
            Self::AddExternalDevice { device } => device.validate(),
            Self::EditExternalDevice { id, device } => ex(*id).and(device.validate()),
            Self::RemoveExternalDevice { id } => ex(*id),
        }
    }

    /// One line for an approval card. Passwords are never in it.
    pub fn describe(&self) -> String {
        match self {
            Self::CommServerMode { mode } => {
                format!("Set the Communication Server mode to {}", mode.wire())
            }
            Self::CommServerAddress { address } => {
                format!("Connect to the Communication Server at {}", address.trim())
            }
            Self::AddCommServerController { controller: c } => format!(
                "Add residence controller “{}” ({}, extension {}, group {})",
                c.name.trim(),
                c.address.trim(),
                c.extension.trim(),
                c.group.trim()
            ),
            Self::EditCommServerController {
                original,
                controller: c,
            } => format!(
                "Change residence controller “{}” to “{}” ({}, extension {}, group {})",
                original.trim(),
                c.name.trim(),
                c.address.trim(),
                c.extension.trim(),
                c.group.trim()
            ),
            Self::RemoveCommServerController { name } => {
                format!("Remove residence controller “{}”", name.trim())
            }
            Self::AddCommServerEvent { name } => format!("Add remote event “{}”", name.trim()),
            Self::EditCommServerEvent { original, name } => format!(
                "Rename remote event “{}” to “{}”",
                original.trim(),
                name.trim()
            ),
            Self::RemoveCommServerEvent { name } => {
                format!("Remove remote event “{}”", name.trim())
            }
            Self::Option { option, on } => {
                format!("Turn {} {}", option.label(), if *on { "on" } else { "off" })
            }
            Self::RefreshGateway => "Refresh the intercom gateway".into(),
            Self::AddExternalDevice { device } => format!(
                "Add external intercom device “{}” ({})",
                device.caller_id.trim(),
                device.sip_aor.trim()
            ),
            Self::EditExternalDevice { id, device } => format!(
                "Change external intercom device #{id} to “{}” ({})",
                device.caller_id.trim(),
                device.sip_aor.trim()
            ),
            Self::RemoveExternalDevice { id } => format!("Remove external intercom device #{id}"),
        }
    }

    /// What the agent is sent, as Composer sends it.
    pub fn commands(&self) -> Vec<Command> {
        let s = |v: &str| v.trim().to_string();
        let tf = |v: bool| if v { "true" } else { "false" }.to_string();
        let controllers =
            |inner: String| format!("<commserver><controllers>{inner}</controllers></commserver>");
        match self {
            Self::CommServerMode { mode } => vec![Command::new(
                "SET_COMMSERVER_MODE",
                vec![("mode", "STRING", mode.wire().into())],
            )],
            Self::CommServerAddress { address } => vec![
                Command::new(
                    "SET_COMMSERVER_MODE",
                    vec![("mode", "STRING", "Client".into())],
                ),
                Command::new(
                    "SET_COMMSERVER_ADDRESS",
                    vec![("address", "STRING", s(address))],
                ),
            ],
            Self::AddCommServerController { controller } => vec![Command::new(
                "ADD_COMMSERVER_CONTROLLER",
                vec![("data", "xml", controllers(controller.xml()))],
            )],
            Self::EditCommServerController {
                original,
                controller: c,
            } => vec![Command::new(
                "EDIT_COMMSERVER_CONTROLLER",
                vec![
                    ("original", "STRING", s(original)),
                    ("name", "STRING", s(&c.name)),
                    ("address", "STRING", s(&c.address)),
                    ("extension", "STRING", s(&c.extension)),
                    ("group", "STRING", s(&c.group)),
                ],
            )],
            Self::RemoveCommServerController { name } => {
                let inner = format!(
                    "<controller><name>{}</name></controller>",
                    control4_soap::xml::escape(name.trim())
                );
                vec![Command::new(
                    "REMOVE_COMMSERVER_CONTROLLER",
                    vec![("data", "xml", controllers(inner))],
                )]
            }
            Self::AddCommServerEvent { name } => vec![Command::new(
                "ADD_COMMSERVER_EVENT",
                vec![("name", "STRING", s(name))],
            )],
            Self::EditCommServerEvent { original, name } => vec![Command::new(
                "EDIT_COMMSERVER_EVENT",
                vec![
                    ("original", "STRING", s(original)),
                    ("name", "STRING", s(name)),
                ],
            )],
            Self::RemoveCommServerEvent { name } => vec![Command::new(
                "REMOVE_COMMSERVER_EVENT",
                vec![("name", "STRING", s(name))],
            )],
            Self::Option { option, on } => {
                let (_, _, write, param) = option.wire();
                vec![Command::new(write, vec![(param, "STRING", tf(*on))])]
            }
            Self::RefreshGateway => vec![Command::new("GatewayChanged", vec![])],
            Self::AddExternalDevice { device } => {
                vec![Command::new("ADD_EXDEVICE", device.params(-1))]
            }
            Self::EditExternalDevice { id, device } => {
                vec![Command::new("EDIT_EXDEVICE", device.params(*id as i64))]
            }
            Self::RemoveExternalDevice { id } => vec![Command::new(
                "REMOVE_EXDEVICE",
                vec![("deviceId", "STRING", id.to_string())],
            )],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ENDPOINTS: &str = "<endpoint_list><devices><device><device_props><deviceId>536</deviceId><hasCamera>True</hasCamera><isDoorStation>False</isDoorStation><hasDoNotDisturb>True</hasDoNotDisturb><hasMonitorMode>True</hasMonitorMode><displayName>Living Room`T3</displayName><sipUserName>u536</sipUserName></device_props><device_state><deviceId>536</deviceId><excludeFromNav>False</excludeFromNav><dndSetting>False</dndSetting><autoAnswer>False</autoAnswer><currentState>1</currentState><monitorMode>False</monitorMode></device_state><custom_buttons/></device></devices><exdevices/><groups><group><groupId>0</groupId><name>All</name><sipAOR>All@10.0.0.146</sipAOR><ringType>RING_ALL</ringType><devices><device><deviceId>536</deviceId><key>user@</key><user>user</user><password>secret</password><name>Living Room`T3</name><room>Living Room</room><state>1</state><isDoorStation>False</isDoorStation><isMobileUser>False</isMobileUser></device></devices></group><group><groupId>2</groupId><name>Upstairs</name><ringType>HUNT</ringType><devices/></group></groups></endpoint_list>";

    #[test]
    fn reads_endpoints_and_groups_without_passwords() {
        let e = parse_endpoints(ENDPOINTS);
        assert_eq!(e.len(), 1);
        assert_eq!(
            (e[0].id, e[0].name.as_str(), e[0].dnd.as_str(), e[0].state),
            (536, "Living Room - T3", "False", Some(1))
        );
        assert!(e[0].has_dnd && e[0].has_monitor_mode && !e[0].door_station);
        let g = parse_groups(ENDPOINTS);
        assert_eq!(g.len(), 2);
        assert_eq!(
            (g[0].id, g[0].name.as_str(), g[0].ring_type),
            (0, "All", RingType::RingAll)
        );
        assert_eq!(g[0].members[0].room, "Living Room");
        assert_eq!(
            (g[1].name.as_str(), g[1].ring_type, g[1].members.len()),
            ("Upstairs", RingType::Hunt, 0)
        );
        assert!(!serde_json::to_string(&g).unwrap().contains("secret"));
    }

    #[test]
    fn members_go_by_id_in_order() {
        assert_eq!(
            members_xml(&[536, 540]),
            "<devices><device><deviceId>536</deviceId></device><device><deviceId>540</deviceId></device></devices>"
        );
        assert_eq!(members_xml(&[]), "<devices></devices>");
    }

    #[test]
    fn group_names_follow_composers_rules() {
        assert!(group_name_problem("Upstairs").is_none());
        assert!(group_name_problem("  ").is_some());
        assert!(group_name_problem("all").is_some());
        assert!(group_name_problem("a@b").is_some());
        assert!(group_name_problem(&"x".repeat(31)).is_some());
    }

    #[test]
    fn who_can_join_a_group() {
        let m = |id, door, mobile, user: &str| Member {
            id,
            door_station: door,
            mobile_user: mobile,
            user: user.into(),
            ..Default::default()
        };
        assert!(m(536, false, false, "user").can_join());
        assert!(!m(536, true, false, "user").can_join());
        assert!(!m(101000, false, false, "user").can_join());
        assert!(m(101001, false, true, "user").can_join());
        assert!(!m(536, false, false, "admin").can_join());
    }

    #[test]
    fn reads_timeout_and_options() {
        assert_eq!(
            parse_timeout("<timeout><value>45</value></timeout>"),
            Some(45)
        );
        assert_eq!(
            parse_timeout("<timeout><value>500</value></timeout>"),
            Some(TIMEOUT_DEFAULT)
        );
        assert_eq!(
            IntercomOption::StrictSecurity
                .parse("<use_strict_security><value>False</value></use_strict_security>"),
            Some(false)
        );
        assert_eq!(
            IntercomOption::GatewayTls.parse("<gateway_tls>true</gateway_tls>"),
            Some(true)
        );
        assert_eq!(IntercomOption::NewAltCameraMode.parse(""), None);
        assert_eq!(CommServerMode::parse("Not Set"), None);
        assert_eq!(parse_proxy_server("<proxyServer><proxyType>1</proxyType><deviceId>0</deviceId><proxyId>0</proxyId><deviceName>NA</deviceName></proxyServer>").proxy_type, Some(1));
        assert_eq!(
            parse_events("<events><event id=\"3\">Doorbell</event></events>"),
            vec![(3, "Doorbell".to_string())]
        );
    }

    #[test]
    fn comm_server_changes_are_checked_and_sent_as_composer_does() {
        let c = CommServerController {
            name: "Unit_1".into(),
            address: "10.0.0.5:5060".into(),
            extension: "101".into(),
            group: "North".into(),
        };
        let add = IntercomChange::AddCommServerController {
            controller: c.clone(),
        };
        add.validate().unwrap();
        let cmds = add.commands();
        assert_eq!(cmds[0].name, "ADD_COMMSERVER_CONTROLLER");
        assert_eq!(
            cmds[0].params[0].2,
            "<commserver><controllers><controller><name>Unit_1</name><address>10.0.0.5:5060</address><extension>101</extension><group>North</group></controller></controllers></commserver>"
        );
        assert!(
            IntercomChange::AddCommServerController {
                controller: CommServerController {
                    extension: "1a".into(),
                    ..c.clone()
                }
            }
            .validate()
            .is_err()
        );
        assert!(
            IntercomChange::CommServerAddress {
                address: "server.local".into()
            }
            .validate()
            .is_err()
        );
        let to = IntercomChange::CommServerAddress {
            address: "10.0.0.9".into(),
        }
        .commands();
        assert_eq!(
            (to[0].name, to[1].name),
            ("SET_COMMSERVER_MODE", "SET_COMMSERVER_ADDRESS")
        );
        let strict = IntercomChange::Option {
            option: IntercomOption::StrictSecurity,
            on: true,
        }
        .commands();
        assert_eq!(
            strict[0].params,
            vec![("use_strict_security", "STRING", "true".to_string())]
        );
    }

    #[test]
    fn external_device_password_is_sent_but_never_shown() {
        let spec = ExDeviceSpec {
            caller_id: "Gate".into(),
            sip_aor: "gate@10.0.0.7".into(),
            password: Some("pw123".into()),
            door_station: true,
            ..Default::default()
        };
        let change = IntercomChange::AddExternalDevice {
            device: spec.clone(),
        };
        change.validate().unwrap();
        let p = &change.commands()[0].params;
        assert_eq!(p.len(), 17);
        assert_eq!(p[0].2, "-1");
        assert!(p.iter().any(|(n, _, v)| *n == "password" && v == "pw123"));
        assert!(!change.describe().contains("pw123"));
        assert!(!serde_json::to_string(&change).unwrap().contains("pw123"));
        assert!(
            IntercomChange::AddExternalDevice {
                device: ExDeviceSpec {
                    password: None,
                    ..spec
                }
            }
            .validate()
            .is_err()
        );
    }
}
