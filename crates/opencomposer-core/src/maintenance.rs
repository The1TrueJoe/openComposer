//! Only reboot identified project controllers. Keep following a reboot after the
//! Director session or the requesting window has gone away.
use crate::state::{App, AppResult, Session};
use c4_ops::Op;
use c4_project::{NetworkBinding, Project};
use c4_sysman::{SysmanAction, command, fingerprint, sysinfo::model_and_mac};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

#[derive(Default)]
pub struct Restarts(Mutex<HashMap<(String, u32), (Instant, &'static str, bool)>>);

pub fn recovery(app: &App, site: &str) -> Value {
    let mut rows = app.restarts.0.lock().unwrap();
    rows.retain(|_, (at, _, _)| at.elapsed().as_secs() < 1800);
    json!(rows.iter().filter(|((id,_),_)| id == site).map(|((_,device),(_,status,active))|
        json!({ "device": device, "status": status, "active": active })).collect::<Vec<_>>())
}

fn eligible(p: &Project, b: &NetworkBinding, primary: u32, uuid: &str) -> bool {
    primary != 0
        && b.device != primary
        && b.device != 0
        && c4_migrate::is_controller(p, b.device)
        && b.address_type == 1
        && b.address
            .parse::<std::net::Ipv4Addr>()
            .is_ok_and(|ip| ip.is_private())
        && b.uuid.starts_with("c4:")
        && !b.uuid.eq_ignore_ascii_case(uuid)
        && mac(&b.uuid).is_some()
        && p.network_bindings
            .iter()
            .filter(|n| {
                n.address_type == 1
                    && (n.device == b.device
                        || n.address == b.address
                        || n.uuid.eq_ignore_ascii_case(&b.uuid))
            })
            .count()
            == 1
}

fn mac(uuid: &str) -> Option<&str> {
    let value = uuid.rsplit('-').next()?;
    (value.len() == 12 && value.bytes().all(|x| x.is_ascii_hexdigit())).then_some(value)
}

// Immediately after a Director restart the handshake can return device ID zero.
// Only a unique loopback binding is strong enough to substitute for the missing ID.
fn primary_id(p: &Project, device: u32) -> u32 {
    if device != 0 {
        return device;
    }
    let mut local = p.network_bindings.iter().filter(|b| {
        b.address_type == 1 && b.address == "127.0.0.1" && c4_migrate::is_controller(p, b.device)
    });
    match (local.next(), local.next()) {
        (Some(b), None) => b.device,
        _ => 0,
    }
}

pub async fn inventory(s: &Session) -> AppResult<Value> {
    let snapshot = s.snapshot(true).await?;
    let p = &snapshot.project;
    let info = &s.director.info;
    let primary = primary_id(p, info.device_id);
    let mut rows = Vec::new();
    for &id in p
        .items
        .keys()
        .filter(|&&id| id != primary && c4_migrate::is_controller(p, id))
    {
        let b = p
            .network_bindings
            .iter()
            .find(|b| b.device == id && b.address_type == 1);
        let reboot =
            b.filter(|b| eligible(p, b, primary, &info.uuid))
                .map(|b| Op::RebootSecondary {
                    device: id,
                    address: b.address.clone(),
                    uuid: b.uuid.clone(),
                });
        rows.push(json!({ "device": id, "name": p.path(id), "address": b.map(|b| &b.address).cloned().unwrap_or_default(), "reboot": reboot }));
    }
    Ok(json!({ "controllers": rows }))
}

fn verified(uuid: &str, common: &str, role: &str) -> bool {
    role.trim() == "0"
        && mac(uuid).is_some_and(|expected| {
            model_and_mac(common)
                .1
                .is_some_and(|actual| actual.replace(':', "").eq_ignore_ascii_case(expected))
        })
}

pub async fn secondary(
    app: &Arc<App>,
    s: &Session,
    device: u32,
    address: &str,
    uuid: &str,
) -> Result<Vec<String>, String> {
    let snapshot = s.snapshot(false).await.map_err(|e| e.to_string())?;
    let p = &snapshot.project;
    let info = &s.director.info;
    if !p.network_bindings.iter().any(|b| {
        b.device == device
            && b.address == address
            && b.uuid == uuid
            && eligible(p, b, primary_id(p, info.device_id), &info.uuid)
    }) {
        return Err(
            "This is no longer a uniquely identified secondary controller. Refresh Maintenance."
                .into(),
        );
    }
    let (mut to, identity, primary_pin) = app.sysman_target(s).await.map_err(|e| e.to_string())?;
    to.host = address.into();
    let pin = fingerprint(&to, &identity)
        .await
        .map_err(|e| e.to_string())?;
    if pin.eq_ignore_ascii_case(&info.server_fingerprint)
        || primary_pin.is_some_and(|p| pin.eq_ignore_ascii_case(&p))
    {
        return Err("Refusing to reboot the primary as a secondary.".into());
    }
    let read = |line| command(&to, &identity, Some(&pin), line);
    let common = read("commonname")
        .await
        .map_err(|e| e.to_string())?
        .join("");
    let role = read("net director")
        .await
        .map_err(|e| e.to_string())?
        .join("");
    if !verified(uuid, common.trim(), &role) {
        return Err(format!(
            "Could not verify {address} as the expected secondary controller. Check the binding and Director role."
        ));
    }
    restart(app, &s.id, Some(device), to, identity, pin).await
}

pub async fn primary(app: &Arc<App>, s: &Session) -> Result<Vec<String>, String> {
    let (to, identity, pin) = app.sysman_target(s).await.map_err(|e| e.to_string())?;
    restart(
        app,
        &s.id,
        None,
        to,
        identity,
        pin.ok_or("Missing controller fingerprint")?,
    )
    .await
}

pub(crate) async fn restart(
    app: &Arc<App>,
    site: &str,
    secondary: Option<u32>,
    to: c4_net::Target,
    identity: c4_soap::soap::Identity,
    pin: String,
) -> Result<Vec<String>, String> {
    // A primary may have no live Director session (and thus no device ID).
    // Use the same key before and after the session reconnects.
    let key = (site.to_owned(), secondary.unwrap_or(0));
    let start = Instant::now();
    {
        let mut rows = app.restarts.0.lock().unwrap();
        if rows
            .get(&key)
            .is_some_and(|(at, _, active)| *active && at.elapsed().as_secs() < 360)
        {
            return Err("Already following this controller's restart.".into());
        }
        rows.insert(key.clone(), (start, "Sending reboot", true));
    }
    app.emit("recovery", json!({ "director": key.0 }));
    let result = SysmanAction::Reboot.run(&to, &identity, Some(&pin)).await;
    let mut notes = result.map_err(|e| {
        app.restarts
            .0
            .lock()
            .unwrap()
            .insert(key.clone(), (start, "Reboot request failed", false));
        app.emit("recovery", json!({ "director": key.0 }));
        e.to_string()
    })?;
    let app = app.clone();
    tokio::spawn(async move {
        let mut down = false;
        // Polled: a restarting controller can't say when it's back. Once here for every window,
        // which hears `recovery` when the status changes.
        loop {
            tokio::time::sleep(Duration::from_secs(4)).await;
            let up = tokio::time::timeout(
                Duration::from_secs(5),
                command(&to, &identity, Some(&pin), "commonname"),
            )
            .await
            .is_ok_and(|v| v.is_ok_and(|lines| !lines.join("").trim().is_empty()));
            if !up && !down && secondary.is_none() {
                // A reboot can leave the old TCP socket half-open for minutes.
                if let Some(session) = app.existing_session(&key.0).await {
                    if app.resolve_director(Some(&key.0)).is_ok_and(|site| {
                        site.controller().ok().flatten().as_ref() == Some(&to)
                            && site.sysman_pin(&session.director.info.server_fingerprint)
                                .eq_ignore_ascii_case(&pin)
                    }) {
                        let _ = tokio::time::timeout(
                            Duration::from_secs(2),
                            session.director.conn.close(),
                        )
                        .await;
                    }
                }
            }
            down |= !up;
            let (status, active) = progress(down, up, start.elapsed().as_secs() >= 300);
            let was = app
                .restarts
                .0
                .lock()
                .unwrap()
                .insert(key.clone(), (start, status, active));
            if was.is_none_or(|(_, s, a)| s != status || a != active) {
                app.emit("recovery", json!({ "director": key.0 }));
            }
            if !active {
                break;
            }
        }
    });
    notes.push("Follow the system manager in Maintenance.".into());
    Ok(notes)
}

fn progress(down: bool, up: bool, expired: bool) -> (&'static str, bool) {
    match (down, up, expired) {
        (true, true, _) => ("System manager back online", false),
        (_, false, true) => ("Still unreachable after five minutes", false),
        (_, true, true) => ("Online, reboot unconfirmed", false),
        (_, false, _) => ("Offline, waiting for return", true),
        _ => ("Waiting for disconnect", true),
    }
}

#[test]
fn secondary_identity_and_recovery() {
    let id = "c4:control4_ea1-Den-000FFF000001";
    let common = "control4_ea1_000fff000001";
    assert!(verified(id, common, "0"));
    assert!(!verified(id, common, "1"));
    assert!(!verified(id, common, ""));
    assert!(!verified(id, "control4_ea1_000fff000002", "0"));
    assert!(progress(false, true, false).1);
    assert_ne!(progress(false, true, true), progress(true, true, true));
    assert!(!progress(true, false, true).1);
}

#[test]
fn missing_handshake_id_requires_one_loopback_controller() {
    use c4_project::{Item, ItemKind};
    let mut p = Project::default();
    for id in [20, 30] {
        p.items.insert(
            id,
            Item {
                id,
                name: "CORE".into(),
                kind: ItemKind::Device,
                parent: None,
                children: vec![id + 1],
                driver: None,
                properties: Default::default(),
            },
        );
        p.items.insert(
            id + 1,
            Item {
                id: id + 1,
                name: "Control".into(),
                kind: ItemKind::Proxy,
                parent: Some(id),
                children: vec![],
                driver: Some("controller.c4i".into()),
                properties: Default::default(),
            },
        );
        p.network_bindings.push(NetworkBinding {
            device: id,
            binding: 6001,
            address_type: 1,
            address: "127.0.0.1".into(),
            search_type: String::new(),
            uuid: String::new(),
            status: String::new(),
        });
        assert_eq!(primary_id(&p, 0), if id == 20 { 20 } else { 0 });
    }
    assert_eq!(primary_id(&p, 30), 30);
}
