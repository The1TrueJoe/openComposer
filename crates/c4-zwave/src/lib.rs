//! Z-Wave as Composer drives it: through the controller's Z-Wave agent, never the radio.
//!
//! Every request is a device command to the agent (`SendToDeviceAsync`), and every answer and
//! progress report comes back as the agent's `OnDataToUI` push with a `<zwave>` root, read here
//! by [`parse_push`]. [`ZwaveAction`] is the closed set of mesh changes openComposer offers
//! (add, remove, remove a failed node, neighbour update, Z-Wave memory), each one call, matching
//! what Composer sends. [`ready`] is the check Composer makes before it touches the mesh, and
//! [`explain`] words each push for a person.
//!
//! Untested: the Virtual Director has no Z-Wave, and no controller with a Z-Wave module has
//! answered any of this yet.

use std::collections::BTreeMap;

use control4_soap::devicecommand::DeviceCommand;
use control4_soap::soap::Call;
use serde::{Deserialize, Serialize, Serializer};

/// The Z-Wave agent's driver (item type 9).
pub const AGENT_DRIVER: &str = "control4_agent_zwave";

/// Network bindings to a Z-Wave node use this address type.
pub const ADDRESS_TYPE: u32 = 8;

/// One controller in the agent's `GET_CONTROLLER_STATUS` answer.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct Controller {
    pub device: u32,
    /// notReady, firmwareUpdateRequired, notSecure, secure, secureS2 or secureS0.
    pub status: String,
    /// noDetail, moduleNotPresent, moduleCommFailure, invalidCountryCode, firmwareFileNotFound,
    /// lostSocket or timeout.
    pub detail: String,
    /// Z-Wave is enabled on this controller.
    pub selected: bool,
    /// The controller's own node address.
    pub module_uuid: String,
    pub suc_uuid: String,
    /// suc, realPrimary, sis, secondary, inclusion, nodeIdServerPresent, otherNetwork.
    pub roles: Vec<String>,
    pub node_count: u32,
}

impl Controller {
    /// Composer adds and removes nodes only through a secure (or plain, not-yet-secure) controller.
    pub fn usable(&self) -> bool {
        matches!(
            self.status.as_str(),
            "secure" | "secureS0" | "secureS2" | "notSecure"
        )
    }

    pub fn secondary(&self) -> bool {
        self.roles.iter().any(|r| r == "secondary")
    }

    pub fn s2(&self) -> bool {
        self.status == "secureS2"
    }

    /// The mesh (home) id, from the module address.
    pub fn home_id(&self) -> Option<String> {
        NodeAddress::parse(&self.module_uuid).map(|a| a.home)
    }
}

/// The controller Composer would use for add, remove, remove failed and neighbour update, or
/// why there is none.
pub fn ready(controllers: &[Controller]) -> Result<&Controller, String> {
    let c = controllers
        .iter()
        .find(|c| c.selected && c.usable())
        .ok_or("there's no selected and secure Z-Wave controller, so the mesh can't be changed")?;
    if c.secondary() {
        return Err("the selected Z-Wave controller is a secondary controller, so the mesh can't be changed from it".into());
    }
    Ok(c)
}

/// A node address, `<prefix>:<home id hex>:<node id hex>`, as the agent writes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NodeAddress {
    pub home: String,
    pub node: String,
}

impl NodeAddress {
    pub fn parse(uuid: &str) -> Option<Self> {
        let mut parts = uuid.trim().split(':');
        let (_prefix, home, node) = (parts.next()?, parts.next()?, parts.next()?);
        let hex = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_hexdigit());
        (parts.next().is_none() && hex(home) && hex(node)).then(|| Self {
            home: home.to_ascii_lowercase(),
            node: node.to_ascii_lowercase(),
        })
    }

    /// How Composer shows the node: `0x1a`.
    pub fn label(&self) -> String {
        format!("0x{}", self.node)
    }
}

/// One `<zwave>` push from the agent.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct Push {
    /// The request it answers, or a push type: AddRemoveNodeMsg, ConfigurationMsg,
    /// DeviceStatusMsg, DaemonStatusMsg, ManageNvmMsg, FirmwareUpdateMsg.
    pub command: String,
    pub result: String,
    /// agent or daemon.
    pub actor: String,
    pub operation: String,
    /// `response` on a reply to a request.
    pub role: String,
    /// Every other single-valued child (uuid, timeout, abort, display_dsk, percent_complete, …).
    pub fields: BTreeMap<String, String>,
    /// Set on a `GET_CONTROLLER_STATUS` answer.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub controllers: Option<Vec<Controller>>,
}

impl Push {
    pub fn field(&self, name: &str) -> &str {
        self.fields
            .get(name)
            .map(String::as_str)
            .unwrap_or_default()
    }

    pub fn ok(&self) -> bool {
        self.result == "success"
    }
}

/// The `<zwave>` element anywhere in `xml` (a bare push, or the whole `OnDataToUI` event).
pub fn parse_push(xml: &str) -> Option<Push> {
    let doc = roxmltree::Document::parse(xml).ok()?;
    let z = doc.descendants().find(|n| n.has_tag_name("zwave"))?;
    let text = |n: roxmltree::Node| n.text().unwrap_or_default().trim().to_string();
    let mut p = Push::default();
    for c in z.children().filter(|c| c.is_element()) {
        match c.tag_name().name() {
            "command" => p.command = text(c),
            "result" => p.result = text(c),
            "actor" => p.actor = text(c),
            "operation" => p.operation = text(c),
            "role" => p.role = text(c),
            "controllers" => {
                p.controllers = Some(
                    c.children()
                        .filter(|x| x.has_tag_name("controller"))
                        .filter_map(controller)
                        .collect(),
                )
            }
            name if !c.children().any(|g| g.is_element()) => {
                p.fields.insert(name.to_string(), text(c));
            }
            _ => {}
        }
    }
    (!p.command.is_empty()).then_some(p)
}

fn controller(n: roxmltree::Node) -> Option<Controller> {
    let get = |name: &str| {
        n.children()
            .find(|c| c.has_tag_name(name))
            .and_then(|c| c.text())
            .unwrap_or_default()
            .trim()
            .to_string()
    };
    // Composer skips entries with no device id.
    let device = get("deviceid").parse().ok()?;
    Some(Controller {
        device,
        status: get("status"),
        detail: get("detail"),
        selected: get("selected").eq_ignore_ascii_case("true"),
        module_uuid: get("module_uuid"),
        suc_uuid: get("suc_uuid"),
        roles: get("role")
            .split('|')
            .map(str::trim)
            .filter(|r| !r.is_empty() && *r != "none")
            .map(String::from)
            .collect(),
        node_count: get("node_count").parse().unwrap_or(0),
    })
}

/// Ask the agent for its controllers; answered by a `GET_CONTROLLER_STATUS` push. Changes nothing.
pub fn status_call(agent: u32) -> Call {
    agent_call(agent, DeviceCommand::new("GET_CONTROLLER_STATUS"))
}

fn agent_call(agent: u32, cmd: DeviceCommand) -> Call {
    Call::new("SendToDeviceAsync")
        .num("iddevice", agent)
        .xml("data", cmd)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    /// Open add or remove mode.
    Enter,
    /// Close it again.
    Abort,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Nvm {
    /// Save the controller's Z-Wave memory (the mesh) on the controller.
    Save,
    /// Put the saved memory back.
    Restore,
}

/// A change to the Z-Wave mesh, through the agent. A closed set, so every approval says exactly
/// what will happen. Replace Failed is not here: Composer no longer offers it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(tag = "zwave", rename_all = "snake_case")]
pub enum ZwaveAction {
    /// Add mode (include a device), or cancel it.
    AddToMesh { operation: Mode },
    /// Remove mode (exclude a device), or cancel it.
    RemoveFromMesh { operation: Mode },
    /// An S2 device's PIN, while add mode waits for it: the 5 digits printed on the device, and
    /// the rest of its key as the agent showed it (`display_dsk` without the masked first block).
    AddDsk {
        #[serde(serialize_with = "masked")]
        pin: String,
        remainder: String,
    },
    /// Drop a node the controller can no longer reach. It must be factory reset to join again.
    RemoveFailed { node: String },
    /// Ask a node to find its neighbours again.
    NeighborUpdate { node: String },
    /// Save or restore the controller's Z-Wave memory, as a full backup and restore does.
    ManageNvm { operation: Nvm },
    /// Answer the agent's question whether to restore a saved network it found.
    AuthorizeNvm { restore: bool },
}

/// The PIN never leaves openComposer except to the controller: approval cards, the activity
/// log and assistants see it masked. A masked PIN sent back is refused by [`ZwaveAction::validate`].
fn masked<S: Serializer>(_: &str, s: S) -> Result<S::Ok, S::Error> {
    s.serialize_str("*****")
}

impl ZwaveAction {
    pub fn command(&self) -> &'static str {
        match self {
            Self::AddToMesh { .. } => "ADD_TO_MESH",
            Self::RemoveFromMesh { .. } => "REMOVE_FROM_MESH",
            Self::AddDsk { .. } => "ADD_DSK",
            Self::RemoveFailed { .. } => "REMOVE_FAILED",
            Self::NeighborUpdate { .. } => "NEIGHBOR_UPDATE",
            Self::ManageNvm { .. } | Self::AuthorizeNvm { .. } => "MANAGE_NVM",
        }
    }

    /// The call Composer sends for it, to the agent.
    pub fn call(&self, agent: u32) -> Call {
        let mode = |m: &Mode| match m {
            Mode::Enter => "enter",
            Mode::Abort => "abort",
        };
        let cmd = DeviceCommand::new(self.command());
        let cmd = match self {
            Self::AddToMesh { operation } | Self::RemoveFromMesh { operation } => {
                cmd.param("operation", "STRING", mode(operation))
            }
            Self::AddDsk { pin, remainder } => cmd.param(
                "dsk",
                "password",
                format!("{}{}", pin.trim(), dash(remainder)),
            ),
            Self::RemoveFailed { node } => {
                cmd.param("operation", "STRING", "enter")
                    .param("uuid", "STRING", node.trim())
            }
            Self::NeighborUpdate { node } => cmd.param("uuid", "STRING", node.trim()),
            Self::ManageNvm { operation } => cmd.param(
                "operation",
                "STRING",
                if *operation == Nvm::Save {
                    "save"
                } else {
                    "restore"
                },
            ),
            Self::AuthorizeNvm { restore } => cmd.param("operation", "STRING", "authorize").param(
                "result",
                "STRING",
                if *restore { "success" } else { "failure" },
            ),
        };
        agent_call(agent, cmd)
    }

    /// Whether Composer first checks for a selected, secure, primary controller ([`ready`]).
    pub fn needs_ready_controller(&self) -> bool {
        matches!(
            self,
            Self::AddToMesh {
                operation: Mode::Enter
            } | Self::RemoveFromMesh {
                operation: Mode::Enter
            } | Self::RemoveFailed { .. }
                | Self::NeighborUpdate { .. }
        )
    }

    pub fn validate(&self) -> Result<(), String> {
        match self {
            Self::AddDsk { pin, remainder } => {
                let pin = pin.trim();
                if pin.len() != 5 || !pin.chars().all(|c| c.is_ascii_digit()) {
                    return Err("the S2 PIN is the 5 digits printed on the device (the first block of its key)".into());
                }
                let rest = dash(remainder);
                let groups: Vec<&str> = rest.trim_start_matches('-').split('-').collect();
                if groups
                    .iter()
                    .any(|g| g.is_empty() || !g.chars().all(|c| c.is_ascii_digit()))
                {
                    return Err("the rest of the key is groups of digits joined by dashes, as the controller showed it".into());
                }
                Ok(())
            }
            Self::RemoveFailed { node } | Self::NeighborUpdate { node } => {
                NodeAddress::parse(node).map(|_| ()).ok_or_else(|| {
                    format!("“{node}” isn't a Z-Wave node address (prefix:home id:node id)")
                })
            }
            _ => Ok(()),
        }
    }

    /// One line for an approval card. Every write is untested on a controller.
    pub fn describe(&self) -> String {
        let node = |n: &str| {
            NodeAddress::parse(n)
                .map(|a| a.label())
                .unwrap_or_else(|| n.to_string())
        };
        let what = match self {
            Self::AddToMesh {
                operation: Mode::Enter,
            } => "Open Z-Wave add mode to include a device".to_string(),
            Self::AddToMesh {
                operation: Mode::Abort,
            } => "Cancel Z-Wave add mode".to_string(),
            Self::RemoveFromMesh {
                operation: Mode::Enter,
            } => "Open Z-Wave remove mode to exclude a device".to_string(),
            Self::RemoveFromMesh {
                operation: Mode::Abort,
            } => "Cancel Z-Wave remove mode".to_string(),
            Self::AddDsk { .. } => "Give the joining Z-Wave device its S2 PIN (*****)".to_string(),
            Self::RemoveFailed { node: n } => {
                format!("Remove failed Z-Wave node {} from the mesh", node(n))
            }
            Self::NeighborUpdate { node: n } => {
                format!("Ask Z-Wave node {} to update its neighbours", node(n))
            }
            Self::ManageNvm {
                operation: Nvm::Save,
            } => "Save the controller's Z-Wave memory on the controller".to_string(),
            Self::ManageNvm {
                operation: Nvm::Restore,
            } => "Restore the controller's saved Z-Wave memory".to_string(),
            Self::AuthorizeNvm { restore: true } => {
                "Restore the saved Z-Wave network the controller found".to_string()
            }
            Self::AuthorizeNvm { restore: false } => {
                "Don't restore the saved Z-Wave network the controller found".to_string()
            }
        };
        format!("{what} (untested)")
    }
}

fn dash(remainder: &str) -> String {
    let r = remainder.trim();
    if r.starts_with('-') {
        r.to_string()
    } else {
        format!("-{r}")
    }
}

/// The part of an S2 key the agent shows (`display_dsk`) that the user doesn't type: the
/// masked first block (`xxxxx`) taken off, its dash kept.
pub fn dsk_remainder(display_dsk: &str) -> String {
    let d = display_dsk.trim();
    let rest = d.trim_start_matches(|c: char| c.eq_ignore_ascii_case(&'x'));
    dash(rest)
}

/// What a push means, in words, or None for one that says nothing new (a plain reply).
pub fn explain(p: &Push) -> Option<String> {
    let node = || {
        NodeAddress::parse(p.field("uuid"))
            .map(|a| a.label())
            .unwrap_or_default()
    };
    let secs = || {
        p.fields
            .get("timeout")
            .filter(|t| !t.is_empty())
            .map(|t| format!(" for {t} s"))
            .unwrap_or_default()
    };
    let busy = "The Z-Wave agent is busy with another operation.";
    let none = "There's no selected Z-Wave controller.";
    Some(match (p.command.as_str(), p.operation.as_str(), p.result.as_str()) {
        (_, _, "busy") => busy.into(),
        (_, _, "noSelectedController") => none.into(),
        ("AddRemoveNodeMsg", _, _) if p.field("abort").eq_ignore_ascii_case("true") => "Cancelled.".into(),
        ("AddRemoveNodeMsg", "add", "success") if p.field("uuid").is_empty() => format!("Add mode is open{}: put the device in inclusion mode.", secs()),
        ("AddRemoveNodeMsg", "add", "success") => format!("Device {} joined the mesh; configuring it.", node()),
        ("AddRemoveNodeMsg", "input_dsk", "success") => format!(
            "The device joins with S2: enter the 5-digit PIN printed on it. The rest of its key is {}.",
            dsk_remainder(p.field("display_dsk"))
        ),
        ("AddRemoveNodeMsg", "remove", "success") if p.field("uuid").is_empty() => format!("Remove mode is open{}: put the device in exclusion mode.", secs()),
        ("AddRemoveNodeMsg", "remove", "success") => format!("Device {} left the mesh.", node()),
        ("AddRemoveNodeMsg", "remove", "noNodeTimeout") => "Nothing was removed before remove mode timed out.".into(),
        ("AddRemoveNodeMsg", "remove", "noSuchDevice") => "A device the project didn't know was removed.".into(),
        ("AddRemoveNodeMsg", _, "driverDisabled") => "A device was added, but its driver is disabled.".into(),
        ("AddRemoveNodeMsg", "remove", r) => format!("Nothing was removed ({r})."),
        ("AddRemoveNodeMsg", _, r) => format!("No device was added ({r})."),
        ("ADD_DSK", _, _) => "The PIN was taken; adding the device to the mesh.".into(),
        ("ConfigurationMsg", "finish", "success") => {
            let sec = p.field("security_status");
            if sec.contains("Z-Wave S2") {
                format!("Device {} is configured and joined securely (S2).", node())
            } else if sec.contains("Z-Wave S0") {
                format!("Device {} is configured; it joined at the lower S0 security level.", node())
            } else {
                format!("Device {} is configured but couldn't join securely; remove it and add it again.", node())
            }
        }
        ("ConfigurationMsg", op, "success") => format!("Configuring device {} ({op}).", node()),
        ("ConfigurationMsg", _, "timeout") => format!("Configuring device {} timed out.", node()),
        ("ConfigurationMsg", _, r) => format!("Configuring device {} failed ({r}).", node()),
        ("DeviceStatusMsg", _, _) if p.field("security_status") == "notSecure" => {
            format!("Device {} failed to join securely: remove it and identify it again.", node())
        }
        ("DeviceStatusMsg", _, _) => format!("Device {} is {}.", node(), p.field("device_status")),
        ("REMOVE_FAILED", _, "success") => "The failed node was removed.".into(),
        ("REMOVE_FAILED", _, "inProgress" | "inProcess") => "Removing the failed node…".into(),
        ("REMOVE_FAILED", _, _) if p.field("status") == "nodeNotFailed" => "That node isn't in a failed state, so it wasn't removed.".into(),
        ("REMOVE_FAILED", _, r) => match p.field("status") {
            "" => format!("The failed node wasn't removed ({r})."),
            st => format!("The failed node wasn't removed ({r}, {st})."),
        },
        ("NEIGHBOR_UPDATE", _, r) => format!("Neighbour update: {r}."),
        ("ManageNvmMsg", "authorize", _) => "The controller found a saved Z-Wave network. Restore it?".into(),
        ("ManageNvmMsg", op, "inProgress") => format!("Z-Wave memory {op}: {}%.", p.field("percent_complete")),
        ("ManageNvmMsg", _, "nosuchfile") => "There's no saved Z-Wave memory on the controller.".into(),
        ("ManageNvmMsg", op, "success") => format!("Z-Wave memory {op} finished."),
        ("ManageNvmMsg", op, r) => format!("Z-Wave memory {op} failed ({r})."),
        ("DaemonStatusMsg", _, _) => format!("Z-Wave on controller #{} is now {}.", p.field("deviceid"), p.field("status")),
        ("FirmwareUpdateMsg", _, "updateModuleTypeInvalid" | "updateCountryCodeInvalid") => {
            "The Z-Wave module needs the project's location (country): set it in the project settings.".into()
        }
        ("FirmwareUpdateMsg", _, _) => format!("Z-Wave module firmware update: {}%.", p.field("percent_complete")),
        ("ADD_TO_MESH" | "REMOVE_FROM_MESH", _, "success") => return None,
        ("ADD_TO_MESH", _, r) => format!("Add mode didn't open ({r})."),
        ("REMOVE_FROM_MESH", _, r) => format!("Remove mode didn't open ({r})."),
        (_, _, "success" | "") => return None,
        (c, _, r) => format!("{c}: {r}."),
    })
}

#[cfg(test)]
mod tests;
