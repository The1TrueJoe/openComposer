//! Wi-Fi against Zigbee (Network › Wi-Fi, the `wifi_channels` tool): the Wi-Fi this computer
//! hears, by 2.4 GHz channel and strength, with the Zigbee channel of every mesh Director runs,
//! and where they meet in one plain sentence each.
//!
//! What it is not: a survey of the controller's own spot. It hears what this computer hears,
//! so stand near the controller. Read-only: the OS's own scan, and Zigbee reads from Director.

use std::sync::Arc;

use c4_netscan::wifi::{self, ZigbeeChannel};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::state::{App, AppError, AppResult};

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct WifiArgs {
    /// Director id, name or host whose Zigbee channels to overlay. Omit for the active one; the
    /// scan runs without one.
    #[serde(default)]
    pub director: Option<String>,
}

/// Scan nearby Wi-Fi and lay it against the site's Zigbee channels. Read-only.
pub async fn wifi_channels(app: &Arc<App>, a: WifiArgs) -> AppResult<Value> {
    let scan = tokio::task::spawn_blocking(wifi::scan);
    let mut notes = vec![];
    let zigbee = match app.session(a.director.as_deref()).await {
        Ok(s) => match s.snapshot(false).await {
            Ok(snap) => {
                let o = crate::actions::zigbee_overview_of(&s, &snap.project, None).await;
                if o.meshes.is_empty() {
                    notes.push("This project has no Zigbee mesh to compare against.".to_string());
                }
                o.meshes
                    .iter()
                    .filter_map(|m| Some(json!({ "server": m.server, "name": m.name, "channel": m.channel? })))
                    .collect::<Vec<_>>()
            }
            Err(e) => {
                notes.push(format!("Director's Zigbee channels couldn't be read: {e}"));
                vec![]
            }
        },
        Err(_) => {
            notes.push("Connect to a Director to see its Zigbee channels here.".to_string());
            vec![]
        }
    };
    let channels: Vec<ZigbeeChannel> = zigbee
        .iter()
        .filter_map(|z| Some(ZigbeeChannel { channel: z["channel"].as_u64()? as u32, name: z["name"].as_str().unwrap_or_default().to_string() }))
        .collect();
    let scan = scan.await.map_err(|e| AppError::Other(e.to_string()))?;
    let (networks, source, scan_error) = match scan {
        Ok(s) => {
            notes.extend(s.notes);
            (s.networks, s.source, None)
        }
        Err(e) => (vec![], String::new(), Some(e)),
    };
    let findings = wifi::findings(&networks, &channels);
    let clear = if networks.is_empty() { vec![] } else { wifi::clear_channels(&networks) };
    Ok(json!({
        "networks": networks,
        "source": source,
        "scan_error": scan_error,
        "zigbee": zigbee,
        "findings": findings,
        "clear_zigbee_channels": clear,
        "faint_dbm": wifi::FAINT_DBM,
        "strong_dbm": wifi::STRONG_DBM,
        "notes": notes,
    }))
}
