//! Where an OS update stands, device by device: what the Update Manager agent reports for every
//! controller, touch screen and remote, and its progress while an update runs. Touch screen and
//! remote firmware comes with the system update; there is no separate install.
//!
//! Releases, the pre-flight check and starting or cancelling an update are in `actions`
//! (`os_updates`, `os_update_check`, `start_os_update`, `cancel_os_update`); the calls and the
//! event folding are in `c4_updates::manager`.

use std::sync::Arc;
use std::time::Duration;

use c4_updates::manager::{self, Progress, Read};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::state::{App, AppResult};

#[derive(Debug, Deserialize, JsonSchema)]
pub struct OsUpdateStatusArgs {
    #[serde(default)]
    pub director: Option<String>,
    /// Ask the agent again, as Composer does when its Update Manager opens. False only reads
    /// what it has pushed since (cheap, for following an update). Default true.
    #[serde(default = "yes")]
    pub ask: bool,
}

fn yes() -> bool {
    true
}

/// Every device the Update Manager agent updates, by name, with its version, state and
/// progress, and the agent's own state, packages fetched and installed, and messages. Read-only.
pub async fn os_update_status(app: &Arc<App>, a: OsUpdateStatusArgs) -> AppResult<Value> {
    let s = app.session(a.director.as_deref()).await?;
    let snap = s.snapshot(false).await?;
    let p = &snap.project;
    let firmware = "Touch screen and remote firmware comes with the system update: the controller updates every device that isn't on the release.";
    let Some(agent) = c4_updates::find_agent(p) else {
        return Ok(
            json!({ "agent": null, "answered": false, "devices": [], "firmware_note": firmware,
            "note": format!("This project has no Update Manager agent ({}), so devices can't be updated from here.", c4_updates::AGENT_DRIVER) }),
        );
    };
    let d = &s.director;
    let mark = d.ui.mark();
    let (mut windows, mut restriction) = (None, None);
    if a.ask {
        windows = manager::parse_is_win32(&d.os_update_read(agent, Read::IsWin32).await?);
        restriction = manager::parse_restriction(
            &d.os_update_read(agent, Read::RestrictedVersionCheck)
                .await?,
        );
        for read in manager::ON_OPEN {
            d.os_update_read(agent, read).await?;
        }
        // Each device answers within a moment of the first.
        let _ = d
            .ui_replies(
                agent,
                mark,
                Some("device_status"),
                None,
                Duration::from_secs(5),
            )
            .await;
        tokio::time::sleep(Duration::from_millis(800)).await;
    }
    let pushed = d.ui.since(agent, 0);
    let answered = pushed.iter().any(|m| m.seq > mark);
    let progress = Progress::from_events(
        pushed
            .iter()
            .filter_map(|m| m.params.get("xml").map(String::as_str)),
    );
    let devices: Vec<Value> = progress
        .devices
        .iter()
        .map(|dev| {
            let step = progress.steps.iter().find(|s| s.id == dev.id);
            let percent = match (dev.updated, dev.total, dev.retrieved_bytes, dev.total_bytes) {
                (Some(u), Some(t), _, _) if t > 0 => Some((u * 100 / t).min(100)),
                (_, _, Some(r), Some(t)) if t > 0 => Some((r * 100 / t).min(100)),
                _ => None,
            };
            json!({
                "id": dev.id, "name": p.name_of(dev.id), "room": p.item(dev.id).and_then(|i| i.parent).map(|r| p.name_of(r)),
                "kind": manager::device_kind(&dev.model), "model": dev.model, "address": dev.address, "version": dev.version,
                "online": dev.online, "state": dev.state, "failed": dev.failed, "percent": percent,
                "step": step.map(|s| json!({ "state": s.state, "package": s.package })),
                "controller": dev.id == d.info.device_id,
            })
        })
        .collect();
    let note = (!answered && a.ask).then_some(
        "The Update Manager agent didn't answer. A Virtual Director answers these with nothing; on a controller, try again in a moment.",
    );
    Ok(json!({
        "agent": agent, "answered": answered, "state": progress.state, "windows": windows, "restriction": restriction,
        "devices": devices, "update_info": progress.update_info, "retrieved": progress.retrieved,
        "downloaded": progress.downloaded, "updated": progress.updated, "messages": progress.messages,
        "repositories": progress.repositories, "restarting": progress.restarting, "finished": progress.finished,
        "firmware_note": firmware, "note": note,
    }))
}
