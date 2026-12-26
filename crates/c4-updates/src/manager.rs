//! The Update Manager agent's other calls and its events: the reads Composer sends when its
//! Update Manager opens, the component-repository commands, and what the agent pushes while an
//! update runs (each device's state and progress, packages fetched and installed, messages).
//!
//! Touch screens and remotes get their firmware this way too: there is no per-device install,
//! the agent updates every device not on the release it was given.
//!
//! The reads were answered by a 3.3.3 controller (`GET_IS_WIN32`, `RESTRICTED_VERSION_CHECK`,
//! `GET_AGENT_STATE`, `GET_AGENT_STATUS`, `GET_DEVICES_STATUS`, `GET_COMPONENT_REPOSITORIES`,
//! `GET_USB_VERSIONS_ASYNC`); a Virtual Director answers them with nothing. The events seen
//! only during an update are read as Composer reads them, unverified.
//!
//! Builds calls and reads events; sending them is the Director client's job.

use std::collections::BTreeMap;

use serde::Serialize;

use control4_soap::devicecommand::DeviceCommand;
use control4_soap::soap::Call;

use crate::{DeviceStatus, Evaluation, parse_evaluation};

/// A parameterless question for the agent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Read {
    /// Whether the agent runs on Windows (a Virtual Director): Composer won't update then.
    /// Answered in the reply.
    IsWin32,
    /// The version fragment a release must contain to be offered, if any. Answered in the reply.
    RestrictedVersionCheck,
    /// Packages fetched and installed so far: `downloaded_packages`, `updated_packages`.
    AgentStatus,
    /// Idle, updating or pending: `agent_state`.
    AgentState,
    /// One `device_status` per device.
    DevicesStatus,
    /// Has the agent push its whole state again; Composer sends it when its window opens.
    SyncUpdateState,
    /// What an update will fetch per model: `update_info`. Composer sends it after `START_UPDATE`.
    UpdateInfo,
    /// Releases on a USB stick: `versions_available`.
    UsbVersions,
    /// Where the controller gets components from: `component_status`.
    ComponentRepositories,
}

impl Read {
    pub fn command(self) -> &'static str {
        match self {
            Self::IsWin32 => "GET_IS_WIN32",
            Self::RestrictedVersionCheck => "RESTRICTED_VERSION_CHECK",
            Self::AgentStatus => "GET_AGENT_STATUS",
            Self::AgentState => "GET_AGENT_STATE",
            Self::DevicesStatus => "GET_DEVICES_STATUS",
            Self::SyncUpdateState => "SYNC_UPDATE_STATE",
            Self::UpdateInfo => "GET_UPDATE_INFO",
            Self::UsbVersions => "GET_USB_VERSIONS_ASYNC",
            Self::ComponentRepositories => "GET_COMPONENT_REPOSITORIES",
        }
    }

    /// Answered in the reply rather than by events.
    pub fn in_reply(self) -> bool {
        matches!(self, Self::IsWin32 | Self::RestrictedVersionCheck)
    }
}

/// What Composer asks when its Update Manager opens, in order (after [`Read::IsWin32`]).
pub const ON_OPEN: [Read; 4] = [
    Read::AgentStatus,
    Read::AgentState,
    Read::DevicesStatus,
    Read::SyncUpdateState,
];

/// One read: `SendToDevice` for those answered in the reply, `SendToDeviceAsync` for the rest.
pub fn read_call(agent: u32, read: Read) -> Call {
    let method = if read.in_reply() {
        "SendToDevice"
    } else {
        "SendToDeviceAsync"
    };
    Call::new(method)
        .num("iddevice", agent)
        .xml("data", DeviceCommand::new(read.command()))
}

/// Where components come from unless the controller says otherwise.
pub const DEFAULT_REPO: &str = "http://update.control4.com/production/release";

/// Has the agent check a component repository (`distro` = the controller's short OS version,
/// `3.3.3`). Not offered in the app: what it leads to isn't known.
pub fn refresh_components_call(agent: u32, repo: &str, distro: &str) -> Call {
    let data = DeviceCommand::new("REFRESH_COMPONENT_STATUS")
        .param("REPO_URL", "STRING", repo)
        .param("REPO_DISTRO", "STRING", distro)
        .param("REPO_COMPONENT", "STRING", "main")
        .param("DEVICE_IDS", "STRING", "");
    Call::new("SendToDeviceAsync")
        .num("iddevice", agent)
        .xml("data", data)
}

/// Installs the components found. Not offered in the app: it installs on the controller.
pub fn update_components_call(agent: u32) -> Call {
    Call::new("SendToDeviceAsync")
        .num("iddevice", agent)
        .xml("data", DeviceCommand::new("UPDATE_COMPONENTS"))
}

/// `GET_IS_WIN32`'s reply (`<runningwindows>0</runningwindows>`): Some(true) on Windows.
pub fn parse_is_win32(reply: &str) -> Option<bool> {
    let doc = roxmltree::Document::parse(reply).ok()?;
    let t = doc
        .descendants()
        .find(|n| n.has_tag_name("runningwindows"))?
        .text()?
        .trim()
        .to_string();
    Some(t == "1" || t.eq_ignore_ascii_case("true"))
}

/// `RESTRICTED_VERSION_CHECK`'s reply: the fragment offered releases must contain, if any
/// (`<version/>` when none).
pub fn parse_restriction(reply: &str) -> Option<String> {
    let doc = roxmltree::Document::parse(reply).ok()?;
    let t = doc
        .descendants()
        .find(|n| n.has_tag_name("version"))?
        .text()?
        .trim()
        .to_string();
    (!t.is_empty()).then_some(t)
}

/// The agent's own state (`agent_state`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentState {
    Unknown,
    Idle,
    Updating,
    /// An update is waiting to start.
    Pending,
}

impl AgentState {
    fn from_code(code: &str) -> Self {
        match code.trim() {
            "1" => Self::Idle,
            "2" => Self::Updating,
            "3" => Self::Pending,
            _ => Self::Unknown,
        }
    }
}

/// What an update fetches for one model (`update_info`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct ModelUpdate {
    pub model: String,
    pub packages: Option<u64>,
    pub bytes: Option<u64>,
    pub target_version: String,
    /// Devices of this model that will update; 0 = none.
    pub count: Option<u32>,
}

/// One device's current step (`device_progress`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct DeviceProgress {
    pub id: u32,
    /// `downloading` or `upgrading`.
    pub state: String,
    pub package: String,
}

/// Packages done of a total.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Count {
    pub done: u64,
    pub total: u64,
}

/// A component repository the controller uses.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Repository {
    pub url: String,
    pub distribution: String,
    pub component: String,
}

/// One `<updateagent>` push.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    DeviceStatus(DeviceStatus),
    DeviceProgress(DeviceProgress),
    AgentState(AgentState),
    UpdateInfo(Vec<ModelUpdate>),
    /// Bytes fetched per model.
    Retrieved(Vec<(String, u64)>),
    Downloaded(Count),
    Updated(Count),
    Message(String),
    /// `USB` or `WEB`, and the releases found.
    Versions {
        kind: String,
        versions: Vec<String>,
    },
    Components {
        action: String,
        state: String,
        repositories: Vec<Repository>,
    },
    /// The controller is about to restart.
    UpdatingDirector,
    Evaluation(Evaluation),
    Other(String),
}

fn text(n: roxmltree::Node, tag: &str) -> String {
    n.children()
        .find(|c| c.has_tag_name(tag))
        .and_then(|c| c.text())
        .unwrap_or_default()
        .trim()
        .to_string()
}

fn num<T: std::str::FromStr>(n: roxmltree::Node, tag: &str) -> Option<T> {
    text(n, tag).parse().ok()
}

fn children<'a, 'i>(
    n: roxmltree::Node<'a, 'i>,
    tag: &'static str,
) -> impl Iterator<Item = roxmltree::Node<'a, 'i>> {
    n.children().filter(move |c| c.has_tag_name(tag))
}

/// An `<updateagent>` element (a `UiMessage`'s `xml` param), read.
pub fn parse_event(xml: &str) -> Option<Event> {
    let doc = roxmltree::Document::parse(xml).ok()?;
    let root = doc.descendants().find(|n| n.has_tag_name("updateagent"))?;
    let status = text(root, "status");
    let leaves: BTreeMap<String, String> = root
        .children()
        .filter(|c| c.is_element() && !c.children().any(|g| g.is_element()))
        .map(|c| {
            (
                c.tag_name().name().to_string(),
                c.text().unwrap_or_default().trim().to_string(),
            )
        })
        .collect();
    Some(match status.as_str() {
        "device_status" => Event::DeviceStatus(DeviceStatus::from_params(&leaves)?),
        "device_progress" => Event::DeviceProgress(DeviceProgress {
            id: num(root, "deviceid")?,
            state: text(root, "state"),
            package: text(root, "package"),
        }),
        "agent_state" => Event::AgentState(AgentState::from_code(&text(root, "state"))),
        "update_info" => Event::UpdateInfo(
            children(root, "device_type")
                .map(|t| ModelUpdate {
                    model: text(t, "name"),
                    packages: num(t, "packages"),
                    bytes: num(t, "payload_size"),
                    target_version: text(t, "target_version"),
                    count: num(t, "count"),
                })
                .collect(),
        ),
        "retrieve_progress" => Event::Retrieved(
            children(root, "device_type")
                .map(|t| (text(t, "name"), num(t, "bytes_retrieved").unwrap_or(0)))
                .collect(),
        ),
        "downloaded_packages" => Event::Downloaded(Count {
            done: num(root, "downloaded").unwrap_or(0),
            total: num(root, "total").unwrap_or(0),
        }),
        "updated_packages" => Event::Updated(Count {
            done: num(root, "updated").unwrap_or(0),
            total: num(root, "total").unwrap_or(0),
        }),
        "info_message" => Event::Message(text(root, "message")),
        "versions_available" => Event::Versions {
            kind: text(root, "type"),
            versions: children(root, "version")
                .filter_map(|v| v.text())
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty())
                .collect(),
        },
        "component_status" => Event::Components {
            action: text(root, "action"),
            state: text(root, "state"),
            repositories: root
                .descendants()
                .filter(|n| n.has_tag_name("repository"))
                .map(|r| Repository {
                    url: text(r, "url"),
                    distribution: text(r, "distribution"),
                    component: text(r, "component"),
                })
                .collect(),
        },
        "updating_director" => Event::UpdatingDirector,
        "update_evaluation_result" => Event::Evaluation(parse_evaluation(xml)?),
        other => Event::Other(other.to_string()),
    })
}

/// Messages kept in [`Progress`].
const KEEP_MESSAGES: usize = 20;

/// Everything the agent has said, folded into where things stand: the latest of each event.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Progress {
    pub state: Option<AgentState>,
    /// Every device it reported, latest state each, in the order first seen.
    pub devices: Vec<DeviceStatus>,
    /// The step each updating device is on.
    pub steps: Vec<DeviceProgress>,
    pub update_info: Vec<ModelUpdate>,
    /// Bytes fetched per model.
    pub retrieved: BTreeMap<String, u64>,
    pub downloaded: Option<Count>,
    pub updated: Option<Count>,
    /// The last few `info_message`s, oldest first.
    pub messages: Vec<String>,
    pub usb_versions: Option<Vec<String>>,
    pub repositories: Vec<Repository>,
    /// The controller said it is about to restart.
    pub restarting: bool,
    /// The agent went from updating back to idle.
    pub finished: bool,
}

impl Progress {
    pub fn apply(&mut self, e: Event) {
        match e {
            Event::DeviceStatus(d) => match self.devices.iter_mut().find(|x| x.id == d.id) {
                Some(x) => *x = d,
                None => self.devices.push(d),
            },
            Event::DeviceProgress(p) => {
                self.steps.retain(|s| s.id != p.id);
                self.steps.push(p);
            }
            Event::AgentState(s) => {
                if self.state == Some(AgentState::Updating) && s == AgentState::Idle {
                    self.finished = true;
                }
                if s == AgentState::Updating {
                    self.finished = false;
                    self.restarting = false;
                }
                self.state = Some(s);
            }
            Event::UpdateInfo(u) => self.update_info = u,
            Event::Retrieved(r) => self.retrieved.extend(r),
            Event::Downloaded(c) => self.downloaded = Some(c),
            Event::Updated(c) => self.updated = Some(c),
            Event::Message(m) if !m.is_empty() => {
                self.messages.push(m);
                let over = self.messages.len().saturating_sub(KEEP_MESSAGES);
                self.messages.drain(..over);
            }
            Event::Versions { kind, versions } if kind.eq_ignore_ascii_case("USB") => {
                self.usb_versions = Some(versions)
            }
            Event::Components { repositories, .. } if !repositories.is_empty() => {
                self.repositories = repositories
            }
            Event::UpdatingDirector => self.restarting = true,
            _ => {}
        }
    }

    /// Folds `xml` pushes, oldest first.
    pub fn from_events<'a>(xmls: impl IntoIterator<Item = &'a str>) -> Self {
        let mut p = Self::default();
        for e in xmls.into_iter().filter_map(parse_event) {
            p.apply(e);
        }
        p
    }
}

/// What kind of device the agent named, from its catalog model (`ea1`, `ts-t4-tabletop8`,
/// `sr260`), for grouping. Best effort: models not seen yet are `Other`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DeviceKind {
    Controller,
    TouchScreen,
    Remote,
    Other,
}

pub fn device_kind(model: &str) -> DeviceKind {
    let m = model.trim().to_ascii_lowercase();
    let digit_after = |prefix: &str| {
        m.strip_prefix(prefix)
            .is_some_and(|r| r.starts_with(|c: char| c.is_ascii_digit()))
    };
    if m.starts_with("ts-") || m.starts_with("t3") || m.starts_with("t4") || m.starts_with("t5") {
        DeviceKind::TouchScreen
    } else if digit_after("sr")
        || m.contains("remote")
        || m.starts_with("neeo")
        || m.starts_with("halo")
    {
        DeviceKind::Remote
    } else if ["ea", "ca", "hc", "eal"].iter().any(|p| digit_after(p)) || m.starts_with("core") {
        DeviceKind::Controller
    } else {
        DeviceKind::Other
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_as_composer_sends_them() {
        let x = read_call(100116, Read::IsWin32).encode(false);
        assert!(
            x.contains(r#"name="SendToDevice""#)
                && x.contains("<command>GET_IS_WIN32</command>")
                && x.contains(">100116<"),
            "{x}"
        );
        let y = read_call(100116, Read::SyncUpdateState).encode(true);
        assert!(
            y.contains(r#"name="SendToDeviceAsync""#)
                && y.contains("<command>SYNC_UPDATE_STATE</command>"),
            "{y}"
        );
        let r = refresh_components_call(100116, DEFAULT_REPO, "3.3.3").encode(true);
        for p in ["REPO_URL", "REPO_DISTRO", "REPO_COMPONENT", "DEVICE_IDS"] {
            assert!(r.contains(&format!("<name>{p}</name>")), "{p}: {r}");
        }
        assert!(
            update_components_call(1)
                .encode(true)
                .contains("UPDATE_COMPONENTS")
        );
    }

    #[test]
    fn replies_from_a_controller() {
        // As a 3.3.3 controller answered.
        assert_eq!(
            parse_is_win32(
                r#"<c4soap name="SendToDevice" result="1"><runningwindows>0</runningwindows></c4soap>"#
            ),
            Some(false)
        );
        assert_eq!(
            parse_is_win32(r#"<c4soap name="SendToDevice" result="1"/>"#),
            None,
            "a Virtual Director answers nothing"
        );
        assert_eq!(
            parse_restriction(r#"<c4soap name="SendToDevice" result="1"><version/></c4soap>"#),
            None
        );
        assert_eq!(
            parse_restriction("<version>4.2</version>").as_deref(),
            Some("4.2")
        );
    }

    #[test]
    fn folds_what_a_controller_pushed() {
        // The pushes a 3.3.3 controller sent for GET_AGENT_STATE, GET_AGENT_STATUS, GET_DEVICES_STATUS,
        // GET_COMPONENT_REPOSITORIES and GET_USB_VERSIONS_ASYNC.
        let seen = [
            "<updateagent><status>agent_state</status><state>1</state></updateagent>",
            "<updateagent><status>downloaded_packages</status><total>0</total><downloaded>0</downloaded></updateagent>",
            "<updateagent><status>updated_packages</status><total>0</total><updated>0</updated></updateagent>",
            "<updateagent><status>device_status</status><deviceid>30</deviceid><devicetype>ea1</devicetype><address>192.168.1.172</address><version>3.3.3.660628-res</version><online>1</online><total>0</total><updated>0</updated><totalsize>0</totalsize><retrievedsize>0</retrievedsize><devicestate>Idle</devicestate><valueinfo/></updateagent>",
            "<updateagent><status>device_status</status><deviceid>1217</deviceid><devicetype>ea1</devicetype><address>192.168.1.153</address><version>3.3.3.660628-res</version><online>1</online><total>0</total><updated>0</updated><totalsize>0</totalsize><retrievedsize>0</retrievedsize><devicestate>Idle</devicestate><valueinfo/></updateagent>",
            "<updateagent><status>component_status</status><action>get_component_repositories</action><state>success</state><data><deviceid>30</deviceid><repositories><repository><url>https://update.control4.com/production/release</url><distribution>3.3.3</distribution><component>main</component></repository></repositories></data></updateagent>",
            "<updateagent><status>versions_available</status><type>USB</type></updateagent>",
        ];
        let p = Progress::from_events(seen);
        assert_eq!(p.state, Some(AgentState::Idle));
        assert_eq!(
            p.devices.iter().map(|d| d.id).collect::<Vec<_>>(),
            [30, 1217]
        );
        assert_eq!(p.downloaded, Some(Count { done: 0, total: 0 }));
        assert_eq!(p.repositories[0].distribution, "3.3.3");
        assert_eq!(p.usb_versions, Some(vec![]));
        assert!(!p.finished);
    }

    #[test]
    fn follows_an_update() {
        let mut p = Progress::default();
        let ev = |x: &str| parse_event(x).unwrap();
        p.apply(ev(
            "<updateagent><status>agent_state</status><state>2</state></updateagent>",
        ));
        p.apply(ev("<updateagent><status>update_info</status><device_type><name>ts-t4-tabletop8</name><packages>12</packages><payload_size>9000</payload_size><target_version>3.4.3.741643-res</target_version><count>1</count></device_type></updateagent>"));
        p.apply(ev("<updateagent><status>device_status</status><deviceid>52</deviceid><devicetype>ts-t4-tabletop8</devicetype><version>3.3.3.660628-res</version><online>1</online><total>12</total><updated>3</updated><totalsize>9000</totalsize><retrievedsize>4500</retrievedsize><devicestate>Downloading</devicestate></updateagent>"));
        p.apply(ev("<updateagent><status>device_status</status><deviceid>52</deviceid><devicetype>ts-t4-tabletop8</devicetype><version>3.3.3.660628-res</version><online>1</online><total>12</total><updated>6</updated><devicestate>Updating</devicestate></updateagent>"));
        p.apply(ev("<updateagent><status>device_progress</status><deviceid>52</deviceid><state>upgrading</state><package>navigator</package></updateagent>"));
        p.apply(ev("<updateagent><status>info_message</status><message>Updating devices</message></updateagent>"));
        p.apply(ev("<updateagent><status>retrieve_progress</status><device_type><name>ts-t4-tabletop8</name><bytes_retrieved>9000</bytes_retrieved></device_type></updateagent>"));
        assert_eq!(p.devices.len(), 1, "one row per device, the latest");
        assert_eq!(
            (p.devices[0].state.as_str(), p.devices[0].updated),
            ("Updating", Some(6))
        );
        assert_eq!(p.update_info[0].count, Some(1));
        assert_eq!(p.steps[0].package, "navigator");
        assert_eq!(p.retrieved["ts-t4-tabletop8"], 9000);
        p.apply(ev(
            "<updateagent><status>updating_director</status></updateagent>",
        ));
        assert!(p.restarting);
        p.apply(ev(
            "<updateagent><status>agent_state</status><state>1</state></updateagent>",
        ));
        assert!(p.finished, "updating then idle");
        assert!(matches!(
            parse_event("<updateagent><status>something_new</status></updateagent>"),
            Some(Event::Other(_))
        ));
    }

    #[test]
    fn device_kinds() {
        assert_eq!(device_kind("ts-t4-tabletop8"), DeviceKind::TouchScreen);
        assert_eq!(device_kind("ea1"), DeviceKind::Controller);
        assert_eq!(device_kind("core5"), DeviceKind::Controller);
        assert_eq!(device_kind("sr260"), DeviceKind::Remote);
        assert_eq!(device_kind("searchlight"), DeviceKind::Other);
    }
}
