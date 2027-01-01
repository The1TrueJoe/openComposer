//! The MQTT viewer (Network › MQTT) and its tools: watch the active controller's broker, read
//! what it has carried, and publish one message through an approval.
//!
//! The broker listens on TLS port 8883 and wants a client certificate issued by a CA in its own
//! chain (`/etc/mosquitto/certs/ca-chain.pem`), which the takeover adds openComposer's CA to
//! (Settings › Takeover adds it on a controller taken over before that); on OS 4.2+ a signed
//! token too, which the takeover's message-bus step makes possible. openComposer presents its own client
//! certificate and, where the takeover set one up, a token signed with its own key.
//!
//! What it is not: a broker admin. Reads never send anything but a subscribe; a publish is an
//! [`Op::MqttPublish`] like any other change, and a sent message can't be taken back.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use c4_mqtt::client::{self, Broker, Phase};
use c4_mqtt::store::{Limits, Query, Store};
use c4_ops::Op;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::actions::outcome;
use crate::approvals;
use crate::state::{App, AppError, AppResult, Session};

/// The broker's TLS port on a controller.
pub const PORT: u16 = 8883;
const MAX_LISTEN: u64 = 60;

#[derive(Clone, Debug, Serialize)]
pub struct WatchState {
    /// connecting, connected, subscribed, stopped or failed.
    pub phase: String,
    pub filter: String,
    pub broker: String,
    pub started_ms: u64,
    pub error: Option<String>,
    /// How openComposer logged in, in words (no secrets).
    pub login: String,
}

struct Watcher {
    store: Arc<Mutex<Store>>,
    stop: tokio::sync::watch::Sender<bool>,
    state: Arc<Mutex<WatchState>>,
}

fn watchers() -> &'static Mutex<HashMap<String, Watcher>> {
    static W: OnceLock<Mutex<HashMap<String, Watcher>>> = OnceLock::new();
    W.get_or_init(Default::default)
}

/// How to reach the active (or named) controller's broker as openComposer.
async fn broker(app: &Arc<App>, s: &Session) -> AppResult<(Broker, String, bool)> {
    let saved = app.resolve_director(Some(&s.id))?;
    let (_, port) = c4_soap::soap::split_addr(&saved.host, 0);
    if port != 0 {
        return Err(AppError::Other(format!(
            "{} is reached through a forwarded port ({}), so its MQTT broker (port {PORT}) can't be; forward {PORT} too and connect to the controller's own address",
            saved.name, saved.host
        )));
    }
    let (host, identity, pin) = app.sysman_target(s).await?;
    let (tls, _) = c4_soap::soap::tls_config(&identity, None).map_err(|e| AppError::Other(e.to_string()))?;
    let cert_pem = app
        .identity
        .read()
        .unwrap()
        .as_ref()
        .map(|i| i.cert_pem.clone())
        .unwrap_or_default();
    let user_cn = c4_takeover::ca::common_name_of(&cert_pem).unwrap_or_default();
    let modern = c4_dialect::Version::parse(&s.director.info.version)
        .map(c4_dialect::Dialect::for_version)
        .is_some_and(|d| d.has_mqtt_jwt_auth());
    let (mut username, mut password, mut login) = (None, None, format!("client certificate {user_cn}"));
    if modern {
        match crate::takeover::stored_signing(app)? {
            Some(signing) => {
                // The token names the controller by its common name, as the takeover set it up.
                let cn = c4_sysman::command(&host, &identity, pin.as_deref(), "commonname")
                    .await
                    .map(|l| l.join("").trim().to_string())
                    .unwrap_or_default();
                let now = chrono::Utc::now().timestamp();
                let token = signing
                    .sign_token(&cn, &user_cn, now - 60, now + 3600)
                    .map_err(|e| AppError::Other(e.to_string()))?;
                username = Some(user_cn.clone());
                password = Some(token);
                login = format!("client certificate {user_cn} and a token signed by openComposer's message-bus key");
            }
            None => {
                login = format!(
                    "client certificate {user_cn} only: this OS also wants a signed token, which needs the takeover's message bus step (Settings › Takeover)"
                )
            }
        }
    }
    let id = uuid::Uuid::new_v4().simple().to_string();
    Ok((
        Broker {
            host: host.host,
            route: host.route,
            port: PORT,
            tls: Arc::new(tls),
            username,
            password,
            client_id: format!("openComposer-{}", &id[..8]),
        },
        login,
        modern,
    ))
}

/// The broker's refusal, with what it means for this controller.
fn explain(e: client::MqttError, modern: bool) -> String {
    match &e {
        client::MqttError::Certificate { .. } if !modern => format!(
            "{e}. The broker only accepts certificates from the authorities in its own chain: if this controller was taken over before openComposer added its authority there, Settings › Takeover adds it, and a controller restart applies it"
        ),
        client::MqttError::Refused { .. } if modern => {
            format!("{e}. This OS also wants a token signed by a key it trusts; run the takeover's message bus step (Settings › Takeover)")
        }
        _ => e.to_string(),
    }
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct WatchArgs {
    /// Director id, name or host. Omit for the active Director.
    #[serde(default)]
    pub director: Option<String>,
    /// Topic filter to subscribe to (`#` for everything, the default; `+` matches one level).
    #[serde(default)]
    pub filter: Option<String>,
    /// Stop watching instead.
    #[serde(default)]
    pub stop: bool,
    /// Forget the messages seen so far.
    #[serde(default)]
    pub clear: bool,
}

/// Start (or restart with another filter, or stop) the live watch the MQTT page reads from.
pub async fn watch(app: &Arc<App>, a: WatchArgs) -> AppResult<Value> {
    let id = app.resolve_director(a.director.as_deref())?.id;
    if a.stop {
        if let Some(w) = watchers().lock().unwrap().remove(&id) {
            let _ = w.stop.send(true);
            let mut st = w.state.lock().unwrap().clone();
            st.phase = "stopped".into();
            return Ok(json!({ "state": st }));
        }
        return Ok(json!({ "state": null }));
    }
    let filter = a.filter.clone().filter(|f| !f.trim().is_empty()).unwrap_or_else(|| "#".into());
    c4_mqtt::topic::check_filter(&filter).map_err(AppError::Other)?;
    {
        let mut all = watchers().lock().unwrap();
        let same = all.get(&id).map(|w| {
            if a.clear {
                w.store.lock().unwrap().clear();
            }
            let st = w.state.lock().unwrap().clone();
            let running = matches!(st.phase.as_str(), "connecting" | "connected" | "subscribed");
            (running && st.filter == filter).then_some(st)
        });
        match same {
            Some(Some(st)) => return Ok(json!({ "state": st })),
            Some(None) => {
                if let Some(w) = all.remove(&id) {
                    let _ = w.stop.send(true);
                }
            }
            None => {}
        }
    }
    let s = app.session(a.director.as_deref()).await?;
    let (b, login, modern) = broker(app, &s).await?;
    let state = Arc::new(Mutex::new(WatchState {
        phase: "connecting".into(),
        filter: filter.clone(),
        broker: format!("{}:{}", b.host, b.port),
        started_ms: client::now_ms(),
        error: None,
        login,
    }));
    let store = Arc::new(Mutex::new(Store::new(Limits::default())));
    let (tx, rx) = tokio::sync::watch::channel(false);
    // The MQTT page hears `mqtt` when there is something new to read, at most 4 times a second.
    let fresh = Arc::new(tokio::sync::Notify::new());
    let done = Arc::new(std::sync::atomic::AtomicBool::new(false));
    {
        let (app, id, fresh, done) = (app.clone(), id.clone(), fresh.clone(), done.clone());
        tokio::spawn(async move {
            use std::sync::atomic::Ordering;
            loop {
                fresh.notified().await;
                app.emit("mqtt", json!({ "director": id }));
                if done.load(Ordering::Relaxed) {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(250)).await;
            }
        });
    }
    {
        let (state, store) = (state.clone(), store.clone());
        tokio::spawn(async move {
            let (st, heard) = (state.clone(), fresh.clone());
            let r = client::watch(&b, &filter, store, rx, move |p| {
                let phase = match p {
                    Phase::Connected => "connected",
                    Phase::Subscribed => "subscribed",
                    Phase::Message => return heard.notify_one(),
                };
                st.lock().unwrap().phase = phase.into();
                heard.notify_one();
            })
            .await;
            {
                let mut s = state.lock().unwrap();
                match r {
                    Ok(()) => s.phase = "stopped".into(),
                    Err(e) => {
                        tracing::info!(target: "mqtt", error = %e, "MQTT watch ended");
                        s.phase = "failed".into();
                        s.error = Some(explain(e, modern));
                    }
                }
            }
            done.store(true, std::sync::atomic::Ordering::Relaxed);
            fresh.notify_one();
        });
    }
    let st = state.lock().unwrap().clone();
    watchers().lock().unwrap().insert(id, Watcher { store, stop: tx, state });
    Ok(json!({ "state": st }))
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct SnapshotArgs {
    /// Director id, name or host. Omit for the active Director.
    #[serde(default)]
    pub director: Option<String>,
    /// Only topics with a message in the last this many seconds. Without a live watch, how long
    /// to listen (default 5, at most 60).
    #[serde(default)]
    pub seconds: Option<u64>,
    /// Only topics matching this MQTT filter; a plain topic name picks that one topic.
    #[serde(default)]
    pub filter: Option<String>,
    /// Only topics whose name contains this text (any case).
    #[serde(default)]
    pub contains: Option<String>,
    /// Characters of each payload returned (default 2000, at most 65536).
    #[serde(default)]
    pub payload_cap: Option<usize>,
    /// Messages per topic, newest first (default 1, at most 20).
    #[serde(default)]
    pub history: Option<usize>,
    /// Topics returned at most (default 500), the most recently seen.
    #[serde(default)]
    pub limit: Option<usize>,
}

fn query(a: &SnapshotArgs, since_secs: Option<u64>) -> Query {
    Query {
        since_ms: since_secs.map(|s| client::now_ms().saturating_sub(s * 1000)),
        filter: a.filter.clone().filter(|f| !f.trim().is_empty()),
        contains: a.contains.clone(),
        payload_cap: a.payload_cap.unwrap_or(2_000).clamp(16, 65_536),
        history: a.history.unwrap_or(1).clamp(1, 20),
        limit: a.limit.unwrap_or(500).clamp(1, 5_000),
    }
}

/// What the broker carried: from the live watch when the MQTT page runs one, else by listening
/// on `#` for a few seconds. Payloads are capped.
pub async fn snapshot(app: &Arc<App>, a: SnapshotArgs) -> AppResult<Value> {
    let id = app.resolve_director(a.director.as_deref())?.id;
    let live = {
        let all = watchers().lock().unwrap();
        all.get(&id).map(|w| (w.store.clone(), w.state.lock().unwrap().clone()))
    };
    if let Some((store, state)) = live {
        let snap = store.lock().unwrap().snapshot(&query(&a, a.seconds));
        return Ok(json!({ "live": true, "state": state, "snapshot": snap }));
    }
    let secs = a.seconds.unwrap_or(5).clamp(1, MAX_LISTEN);
    listen(app, a.director.as_deref(), "#", secs, &a).await
}

async fn listen(app: &Arc<App>, director: Option<&str>, filter: &str, secs: u64, a: &SnapshotArgs) -> AppResult<Value> {
    c4_mqtt::topic::check_filter(filter).map_err(AppError::Other)?;
    let s = app.session(director).await?;
    let (b, login, modern) = broker(app, &s).await?;
    let store = Arc::new(Mutex::new(Store::new(Limits::default())));
    client::listen(&b, filter, secs, store.clone())
        .await
        .map_err(|e| AppError::Other(explain(e, modern)))?;
    let snap = store.lock().unwrap().snapshot(&query(a, None));
    Ok(
        json!({ "live": false, "listened_seconds": secs, "filter": filter, "broker": format!("{}:{}", b.host, b.port), "login": login, "snapshot": snap }),
    )
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct SubscribeArgs {
    /// Director id, name or host. Omit for the active Director.
    #[serde(default)]
    pub director: Option<String>,
    /// Topic filter (`#` for everything, the default; `+` matches one level).
    #[serde(default)]
    pub filter: Option<String>,
    /// How long to wait for messages, 1 to 60 seconds (default 10).
    #[serde(default)]
    pub seconds: Option<u64>,
    /// Characters of each payload returned (default 2000).
    #[serde(default)]
    pub payload_cap: Option<usize>,
    /// Messages per topic, newest first (default 5, at most 20).
    #[serde(default)]
    pub history: Option<usize>,
}

/// Subscribe to a filter for a while and return every topic that carried a message (retained
/// ones arrive at once). Reads only.
pub async fn subscribe(app: &Arc<App>, a: SubscribeArgs) -> AppResult<Value> {
    let filter = a.filter.clone().filter(|f| !f.trim().is_empty()).unwrap_or_else(|| "#".into());
    let secs = a.seconds.unwrap_or(10).clamp(1, MAX_LISTEN);
    let q = SnapshotArgs {
        payload_cap: a.payload_cap,
        history: Some(a.history.unwrap_or(5)),
        ..Default::default()
    };
    listen(app, a.director.as_deref(), &filter, secs, &q).await
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct PublishArgs {
    /// Director id, name or host. Omit for the active Director.
    #[serde(default)]
    pub director: Option<String>,
    /// The topic to publish to (no + or #).
    pub topic: String,
    /// The message, as text (JSON is sent as typed).
    #[serde(default)]
    pub payload: String,
    /// Keep it on the broker as the topic's retained message, for every later subscriber.
    #[serde(default)]
    pub retain: bool,
    /// Why, shown on the approval card.
    #[serde(default)]
    pub reason: Option<String>,
}

/// Propose publishing one message (one approval). It can't be taken back once sent.
pub async fn publish(app: &Arc<App>, a: PublishArgs, source: &str) -> AppResult<Value> {
    c4_mqtt::topic::check_topic(&a.topic).map_err(AppError::Other)?;
    c4_mqtt::topic::check_payload(a.payload.as_bytes()).map_err(AppError::Other)?;
    app.ensure_writable(&app.resolve_director(a.director.as_deref())?)?;
    let op = Op::MqttPublish {
        topic: a.topic,
        payload: a.payload,
        retain: a.retain,
    };
    let r = approvals::propose(app, a.director.as_deref(), vec![op], a.reason, source).await?;
    Ok(outcome(&r))
}

/// Send an approved publish. Only approvals call this.
pub async fn send(app: &Arc<App>, s: &Session, topic: &str, payload: &str, retain: bool) -> AppResult<String> {
    let (b, _, modern) = broker(app, s).await?;
    client::publish(&b, topic, payload.as_bytes(), retain)
        .await
        .map_err(|e| AppError::Other(explain(e, modern)))?;
    Ok(format!("the broker at {}:{} acknowledged the message on {topic}", b.host, b.port))
}
