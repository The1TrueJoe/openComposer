//! The System page and its tools: how the controller itself is doing (memory, load, disks,
//! processes, services, network, software, kernel log), its log files followed live, and the
//! few things its system manager may be asked to do. Everything goes through the system
//! manager's own port ([`c4_sysman`]) with the Director's identity and pin: no SSH, no
//! takeover needed.
//!
//! What it is not: a shell. Actions are the closed set in [`c4_sysman::SysmanAction`], each one
//! approved like any other change. Live logs reach only this window (they can hold driver
//! secrets), never an assistant.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use c4_ops::Op;
use c4_sysman::{self as sysman, SysmanAction};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::actions::outcome;
use crate::approvals;
use crate::state::{App, AppError, AppResult};

fn sys_err(e: sysman::SysmanError) -> AppError {
    AppError::Other(e.to_string())
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct SystemArgs {
    /// Director id, name or host. Omit for the active Director.
    #[serde(default)]
    pub director: Option<String>,
    // The window also asks for `live_watch`: `live`, and a shared reader sending `system-live`
    // for a minute. Left out of the text below, which is the assistant's tool description.
    /// What to read: `overview` (the default: identity, load, memory, disks, services and the
    /// busiest processes), `live` (load, memory and every process; cheap, fine to repeat),
    /// `about`, `services`, `system` (disks, interfaces, sockets, process details, packages,
    /// kernel log), `timezones`, `logs` (loggers and the log files the page can follow),
    /// `maintenance` (controllers that can be restarted), `recovery` (restarts being followed), or
    /// `driver_memory` (each driver's memory history from the log archive, by category and room).
    #[serde(default)]
    pub part: Option<String>,
    /// For `driver_memory`: `category` or `room` totals only. Omit for both.
    #[serde(default)]
    pub group: Option<String>,
}

/// How often the live view reads a controller. Polled: the system manager has no push. One
/// reader per controller, shared by every window watching it, which hear `system-live`.
const LIVE_EVERY: Duration = Duration::from_secs(5);
/// How long one watch keeps the reader going; a window renews as readings arrive.
const LIVE_LEASE: Duration = Duration::from_secs(60);

#[derive(Default)]
struct LiveFeed {
    until: Option<Instant>,
    last: Option<(Instant, Value)>,
    running: bool,
}

fn feeds() -> &'static Mutex<HashMap<String, LiveFeed>> {
    static F: OnceLock<Mutex<HashMap<String, LiveFeed>>> = OnceLock::new();
    F.get_or_init(Default::default)
}

/// The live reading now (the reader's last one if it is fresh), and the reader kept going.
async fn live_watch(app: &Arc<App>, s: &crate::state::Session) -> AppResult<Value> {
    let site = s.id.clone();
    let (start, last) = {
        let mut g = feeds().lock().unwrap();
        let f = g.entry(site.clone()).or_default();
        f.until = Some(Instant::now() + LIVE_LEASE);
        let start = !f.running;
        f.running = true;
        (start, f.last.clone().filter(|(at, _)| at.elapsed() < LIVE_EVERY).map(|(_, v)| v))
    };
    if start {
        tokio::spawn(live_reader(app.clone(), site.clone()));
    }
    if let Some(v) = last {
        return Ok(v);
    }
    let (host, identity, pin) = app.sysman_target(s).await?;
    let v = json!(sysman::procpoll(&host, &identity, pin.as_deref()).await.map_err(sys_err)?);
    if let Some(f) = feeds().lock().unwrap().get_mut(&site) {
        f.last = Some((Instant::now(), v.clone()));
    }
    Ok(v)
}

async fn live_reader(app: Arc<App>, site: String) {
    loop {
        tokio::time::sleep(LIVE_EVERY).await;
        {
            let mut g = feeds().lock().unwrap();
            let Some(f) = g.get_mut(&site) else { return };
            if !f.until.is_some_and(|u| Instant::now() < u) {
                f.running = false;
                return;
            }
        }
        // Not connected this moment: try again next time, while the lease lasts.
        let Some(s) = app.existing_session(&site).await else { continue };
        let read = async {
            let (host, identity, pin) = app.sysman_target(&s).await?;
            sysman::procpoll(&host, &identity, pin.as_deref()).await.map_err(sys_err)
        };
        let v = match read.await {
            Ok(p) => {
                let p = json!(p);
                if let Some(f) = feeds().lock().unwrap().get_mut(&site) {
                    f.last = Some((Instant::now(), p.clone()));
                }
                json!({ "director": site, "poll": p })
            }
            Err(e) => json!({ "director": site, "error": e.to_string() }),
        };
        app.emit("system-live", v);
    }
}

/// How the controller is doing, read from its system manager.
pub async fn controller_system(app: &Arc<App>, a: SystemArgs) -> AppResult<Value> {
    if a.part.as_deref() == Some("recovery") {
        let site = app.resolve_director(a.director.as_deref())?;
        return Ok(crate::maintenance::recovery(app, &site.id));
    }
    let s = app.session(a.director.as_deref()).await?;
    if a.part.as_deref() == Some("driver_memory") {
        let by = a.group.as_deref();
        if by.is_some_and(|g| g != "category" && g != "room") {
            return Err(AppError::Other("group is `category` or `room`; omit it for both.".into()));
        }
        let (_, bytes) = app.broker(&s).await?.bounded_snapshot(128 * 1024 * 1024).await.map_err(|e| AppError::Other(e.to_string()))?;
        let mut report = tokio::task::spawn_blocking(move || crate::driver_memory::report(bytes))
            .await.map_err(|e| AppError::Other(e.to_string()))?.map_err(AppError::Other)?;
        let (snap, catalog) = (s.snapshot(false).await?, s.catalog(false).await?);
        // Shares of the controller's RAM are left out when its system manager can't be read.
        let ram = match app.sysman_target(&s).await {
            Ok((host, identity, pin)) => sysman::procpoll(&host, &identity, pin.as_deref()).await.ok().map(|p| p.memory.total_kb * 1024),
            Err(_) => None,
        };
        crate::driver_memory::group(&mut report, &snap.project, &catalog, ram, by);
        return Ok(report);
    }
    if a.part.as_deref() == Some("live_watch") {
        return live_watch(app, &s).await;
    }
    let (host, identity, pin) = app.sysman_target(&s).await?;
    let pin = pin.as_deref();
    let part = a.part.as_deref().unwrap_or("overview");
    let seen = |list: &[sysman::sysinfo::Service]| app.events.services(&s.id, list);
    Ok(match part {
        "maintenance" => crate::maintenance::inventory(&s).await?,
        "live" => json!(sysman::procpoll(&host, &identity, pin).await.map_err(sys_err)?),
        "about" => json!(sysman::about(&host, &identity, pin).await.map_err(sys_err)?),
        "services" => {
            let services = sysman::services(&host, &identity, pin).await.map_err(sys_err)?;
            seen(services.as_slice());
            json!({ "services": services.iter().map(service_guide).collect::<Vec<_>>() })
        }
        "system" => json!(sysman::sysinfo(&host, &identity, pin).await.map_err(sys_err)?),
        "timezones" => json!({ "timezones": sysman::timezones(&host, &identity, pin).await.map_err(sys_err)? }),
        "logs" => {
            let loggers = sysman::loggers(&host, &identity, pin, None).await.map_err(sys_err)?;
            json!({ "files": sysman::sysinfo::log_files(&loggers), "loggers": loggers, "levels": sysman::LEVELS })
        }
        "overview" => {
            let (about, live, services, info) = tokio::join!(
                sysman::about(&host, &identity, pin),
                sysman::procpoll(&host, &identity, pin),
                sysman::services(&host, &identity, pin),
                sysman::sysinfo(&host, &identity, pin),
            );
            let about = about.map_err(sys_err)?;
            let live = live.map_err(sys_err)?;
            if let Ok(list) = &services {
                seen(list.as_slice());
            }
            let mut busiest = live.processes.clone();
            busiest.sort_by(|a, b| b.rss_kb.cmp(&a.rss_kb));
            busiest.truncate(8);
            let mut cpu = live.processes.iter().filter(|p| p.cpu > 0.0).cloned().collect::<Vec<_>>();
            cpu.sort_by(|a, b| b.cpu.total_cmp(&a.cpu));
            cpu.truncate(8);
            let info = info.ok();
            json!({
                "about": about,
                "load": live.load,
                "memory": live.memory,
                "processes": live.processes.len(),
                "most_memory": busiest,
                "most_cpu": cpu,
                "services": services.ok(),
                "uname": info.as_ref().map(|i| i.uname.clone()),
                "disks": info.as_ref().map(|i| i.disks.clone()),
                "interfaces": info.as_ref().map(|i| i.interfaces.iter().filter(|x| !x.loopback && x.ipv4.is_some()).cloned().collect::<Vec<_>>()),
            })
        }
        other => return Err(AppError::Other(format!("“{other}” isn't a part; use overview, live, about, services, system, timezones, logs, maintenance, recovery or driver_memory"))),
    })
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ControllerActionArgs {
    #[serde(default)]
    pub director: Option<String>,
    /// What to do, e.g. `{"action": "restart_service", "service": "ntpd"}` (service names come
    /// from controller_system's services), `{"action": "set_timezone", "timezone":
    /// "America/Denver"}`, `{"action": "sync_time"}` or `{"action": "reboot"}`. `stop_service`
    /// keeps a service stopped, boot included, until `start_service`. `pause_service` freezes
    /// one in place until `continue_service`; pausing director or mosquitto hangs the controller's
    /// control system or its MQTT clients, so prefer a restart.
    pub change: SysmanAction,
    #[serde(default)]
    pub reason: Option<String>,
}

/// One approved system manager action.
pub async fn controller_action(app: &Arc<App>, a: ControllerActionArgs, source: &str) -> AppResult<Value> {
    a.change.validate().map_err(AppError::Other)?;
    if a.change == SysmanAction::Reboot || matches!(&a.change, SysmanAction::RestartService { service } if service == "director") {
        let saved = app.resolve_director(a.director.as_deref())?;
        app.ensure_writable(&saved)?;
        let target = saved.controller().map_err(|e| AppError::Other(e.to_string()))?
            .ok_or_else(|| AppError::Other("Set the site's controller address before restarting.".into()))?;
        let pin = saved.fingerprint.as_deref().filter(|v| !v.is_empty())
            .ok_or_else(|| AppError::Other("Connect to this controller first to verify its identity.".into()))?;
        let pin = saved.sysman_pin(pin);
        let identity = app.identity_for_use().await?;
        let session = app.existing_session(&saved.id).await;
        let op = Op::ControllerAction { action: a.change.clone() };
        let result = approvals::propose_run(app, Some(&saved.id), op, a.reason, source, || async {
            let _lock = match &session {
                Some(s) => Some(s.write_lock.try_lock().map_err(|_| "Another change is running. Try again once it finishes.".to_owned())?),
                None => None,
            };
            let current = app.resolve_director(Some(&saved.id)).map_err(|e| e.to_string())?;
            app.ensure_writable(&current).map_err(|e| e.to_string())?;
            if current.fingerprint != saved.fingerprint || current.sysman_fingerprint != saved.sysman_fingerprint || current.controller().ok().flatten().as_ref() != Some(&target) {
                return Err("Controller changed during approval. Refresh before retrying.".into());
            }
            let notes = if a.change == SysmanAction::Reboot {
                crate::maintenance::restart(app, &saved.id, None, target, identity, pin.to_owned()).await?
            } else {
                let services = sysman::services(&target, &identity, Some(pin)).await.map_err(|e| e.to_string())?;
                if !services.iter().any(|s| s.name == "director" && s.enabled) { return Err("Director is not enabled.".into()); }
                if let Some(s) = &session {
                    let _ = tokio::time::timeout(std::time::Duration::from_secs(2), s.director.conn.close()).await;
                }
                a.change.run(&target, &identity, Some(pin)).await.map_err(|e| e.to_string())?
            };
            Ok(c4_director::Applied { created: vec![], notes })
        }).await?;
        let mut out = outcome(&result);
        out["notes"] = json!(result.applied.iter().flat_map(|x| x.notes.clone()).collect::<Vec<_>>());
        return Ok(out);
    }
    let s = app.session(a.director.as_deref()).await?;
    app.ensure_writable(&app.resolve_director(a.director.as_deref())?)?;
    let (host, identity, pin) = app.sysman_target(&s).await?;
    // Catch a misspelt name here, not as the system manager's terse refusal after approval.
    match &a.change {
        SysmanAction::SetTimezone { timezone } => {
            let zones = sysman::timezones(&host, &identity, pin.as_deref()).await.map_err(sys_err)?;
            if !zones.iter().any(|z| z == timezone) {
                return Err(AppError::Other(format!("The controller doesn't know the time zone “{timezone}”; controller_system part timezones lists them.")));
            }
        }
        SysmanAction::StartService { service }
        | SysmanAction::StopService { service }
        | SysmanAction::RestartService { service }
        | SysmanAction::PauseService { service }
        | SysmanAction::ContinueService { service } => {
            let services = sysman::services(&host, &identity, pin.as_deref()).await.map_err(sys_err)?;
            app.events.services(&s.id, &services);
            let Some(found) = services.iter().find(|x| &x.name == service) else {
                let names: Vec<&str> = services.iter().map(|x| x.name.as_str()).collect();
                return Err(AppError::Other(format!("The controller has no service “{service}”; it has {}.", names.join(", "))));
            };
            // The system manager only brings back services it keeps running.
            if matches!(a.change, SysmanAction::RestartService { .. }) && !found.enabled {
                return Err(AppError::Other(format!("{service} is stopped, so there's nothing to restart; start it instead.")));
            }
        }
        SysmanAction::SyncTime | SysmanAction::Reboot => {}
    }
    let r = approvals::propose(app, a.director.as_deref(), vec![Op::ControllerAction { action: a.change }], a.reason, source).await?;
    let mut out = outcome(&r);
    out["notes"] = json!(r.applied.iter().flat_map(|x| x.notes.clone()).collect::<Vec<_>>());
    Ok(out)
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct NetTestArgs {
    #[serde(default)]
    pub director: Option<String>,
    /// A host name or address for the controller to try. Omit to check its own default targets.
    #[serde(default)]
    pub host: Option<String>,
    /// A TCP port on `host` to try.
    #[serde(default)]
    pub port: Option<u16>,
}

/// Whether the controller itself can reach a host, in its own words. Changes nothing.
pub async fn controller_net_test(app: &Arc<App>, a: NetTestArgs) -> AppResult<Value> {
    let s = app.session(a.director.as_deref()).await?;
    let (host, identity, pin) = app.sysman_target(&s).await?;
    let said = sysman::net_test(&host, &identity, pin.as_deref(), a.host.as_deref().map(str::trim).filter(|h| !h.is_empty()), a.port).await.map_err(sys_err)?;
    Ok(json!({ "answer": said }))
}

// ---- live logs ----------------------------------------------------------------------------------

/// Logs being followed, by id, so the page can stop one.
fn tails() -> &'static Mutex<HashMap<u64, tokio::task::AbortHandle>> {
    static T: OnceLock<Mutex<HashMap<u64, tokio::task::AbortHandle>>> = OnceLock::new();
    T.get_or_init(Default::default)
}

/// More than this and the oldest is stopped: a page that forgot to stop one shouldn't leave
/// connections open on the controller.
const MAX_TAILS: usize = 4;

/// Start following `file` on the controller. Lines arrive as `controller-log` events
/// `{id, lines}`; the last one has `ended: true` and, if it failed, `error`.
pub async fn start_tail(app: &Arc<App>, director: Option<String>, file: String) -> AppResult<u64> {
    sysman::check_file(&file).map_err(sys_err)?;
    let s = app.session(director.as_deref()).await?;
    let (host, identity, pin) = app.sysman_target(&s).await?;
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let app2 = app.clone();
    let task = tokio::spawn(async move {
        let emit = app2.clone();
        let r = sysman::tail(&host, &identity, pin.as_deref(), &file, move |lines| {
            emit.emit("controller-log", json!({ "id": id, "lines": lines }));
            true
        })
        .await;
        app2.emit("controller-log", json!({ "id": id, "lines": [], "ended": true, "error": r.err().map(|e| e.to_string()) }));
        tails().lock().unwrap().remove(&id);
    });
    let mut t = tails().lock().unwrap();
    t.insert(id, task.abort_handle());
    if t.len() > MAX_TAILS {
        if let Some(oldest) = t.keys().min().copied() {
            if let Some(h) = t.remove(&oldest) {
                h.abort();
            }
        }
    }
    Ok(id)
}

/// Stop following a log. Unknown ids (already ended) are fine.
pub fn stop_tail(id: u64) {
    if let Some(h) = tails().lock().unwrap().remove(&id) {
        h.abort();
    }
}

fn service_guide(s: &sysman::sysinfo::Service) -> Value {
    let symptom = match s.name.as_str() {
        "navigator" | "control4-osd" => "TV menus frozen or missing",
        "director" => "Automation, scenes or keypads unresponsive",
        "zap" | "zserver2" => "Zigbee devices offline",
        "zwaved" => "Z-Wave devices offline",
        "broker" | "nginx" => "Apps or backups cannot connect",
        "sddpd" => "New devices missing from discovery",
        "ntpd" => "Controller clock incorrect",
        "spotifyd" => "Spotify Connect unavailable",
        "shaird" => "AirPlay unavailable",
        _ => "",
    };
    json!({ "name": s.name, "enabled": s.enabled, "state": s.state, "symptom": symptom,
        "restart_impact": sysman::impact(&s.name, false) })
}

#[test]
fn service_guide_distinguishes_tv_and_project_interruptions() {
    let guide = |name: &str| service_guide(&sysman::sysinfo::Service { name: name.into(), enabled: true, state: "enabled".into() });
    assert!(guide("navigator")["symptom"].as_str().unwrap().contains("TV"));
    assert_ne!(guide("director")["restart_impact"], guide("navigator")["restart_impact"]);
    assert_eq!(guide("other")["symptom"], "");
}
