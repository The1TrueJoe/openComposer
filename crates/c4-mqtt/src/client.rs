//! Talking to a broker: watch a filter until told to stop, listen for a while, or publish one
//! message. TLS only, with the caller's rustls config, so the caller decides the client
//! certificate and how the broker's certificate is checked.

use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rumqttc::{
    AsyncClient, ConnectReturnCode, ConnectionError, Event, MqttOptions, Packet, QoS, SubscribeReasonCode, TlsConfiguration, Transport,
};

use crate::store::Store;
use crate::topic;

/// Where the broker is and how to log in.
#[derive(Clone)]
pub struct Broker {
    pub host: String,
    pub port: u16,
    pub tls: Arc<rustls::ClientConfig>,
    /// Sent with `password` when set (a token, on brokers that want one).
    pub username: Option<String>,
    pub password: Option<String>,
    pub client_id: String,
    /// Directly, or through a proxy (by a local forward: the MQTT client dials by address).
    pub route: c4_net::Route,
}

impl Broker {
    fn addr(&self) -> String {
        format!("{}:{}", self.host, self.port)
    }

    /// Where to dial: the broker, or the forward to it while `at` is kept.
    async fn forward(&self) -> Result<c4_net::Forward, MqttError> {
        self.route
            .forward(&self.host, self.port)
            .await
            .map_err(|e| MqttError::Unreachable { addr: self.addr(), why: e.to_string() })
    }

    fn options(&self, at: &c4_net::Forward) -> MqttOptions {
        let mut o = MqttOptions::new(self.client_id.clone(), at.host.clone(), at.port);
        o.set_keep_alive(Duration::from_secs(30));
        o.set_clean_session(true);
        // rumqttc's default incoming cap (10 KiB) is smaller than many state payloads.
        o.set_max_packet_size(1024 * 1024, topic::MAX_PAYLOAD + 70_000);
        o.set_transport(Transport::tls_with_config(TlsConfiguration::Rustls(self.tls.clone())));
        if let Some(u) = &self.username {
            o.set_credentials(u.clone(), self.password.clone().unwrap_or_default());
        }
        o
    }
}

#[derive(Debug, thiserror::Error)]
pub enum MqttError {
    #[error("the broker at {addr} didn't answer: {why}")]
    Unreachable { addr: String, why: String },
    #[error(
        "the broker at {addr} turned down the TLS connection ({why}): it accepts only client certificates issued by a CA in its own chain"
    )]
    Certificate { addr: String, why: String },
    #[error("the broker at {addr} refused the login: {why}")]
    Refused { addr: String, why: String },
    #[error("the broker refused the subscription to “{0}”")]
    Subscription(String),
    #[error("the connection to the broker at {addr} dropped: {why}")]
    Dropped { addr: String, why: String },
    #[error("no answer from the broker at {addr} after {secs} s")]
    Timeout { addr: String, secs: u64 },
    #[error("{0}")]
    Invalid(String),
}

/// What [`watch`] reports as it goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Connected,
    Subscribed,
    /// A message went into the store.
    Message,
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn refused(code: ConnectReturnCode) -> String {
    match code {
        ConnectReturnCode::RefusedProtocolVersion => "it doesn't speak MQTT 3.1.1".into(),
        ConnectReturnCode::BadClientId => "it rejected the client id".into(),
        ConnectReturnCode::ServiceUnavailable => "it says it is unavailable".into(),
        ConnectReturnCode::BadUserNamePassword => "the token or password was wrong".into(),
        ConnectReturnCode::NotAuthorized => "this client isn't authorised".into(),
        ConnectReturnCode::Success => "no reason given".into(),
    }
}

fn classify(b: &Broker, e: ConnectionError, connected: bool) -> MqttError {
    let addr = b.addr();
    let why = e.to_string();
    // TLS 1.3 rejects a client certificate after the handshake, so it arrives as an I/O error
    // carrying the alert.
    let lower = why.to_lowercase();
    let cert = lower.contains("alert") || lower.contains("certificate") || lower.contains("unknownca") || lower.contains("handshake");
    match e {
        ConnectionError::ConnectionRefused(code) => MqttError::Refused { addr, why: refused(code) },
        _ if cert && !connected => MqttError::Certificate { addr, why },
        ConnectionError::NetworkTimeout => MqttError::Timeout { addr, secs: 30 },
        _ if connected => MqttError::Dropped { addr, why },
        _ => MqttError::Unreachable { addr, why },
    }
}

/// Subscribe to `filter` and put every message into `store` until `stop` turns true (or its
/// sender goes). Returns the first error; the caller decides whether to try again.
pub async fn watch(
    b: &Broker,
    filter: &str,
    store: Arc<Mutex<Store>>,
    mut stop: tokio::sync::watch::Receiver<bool>,
    mut on_phase: impl FnMut(Phase) + Send,
) -> Result<(), MqttError> {
    topic::check_filter(filter).map_err(MqttError::Invalid)?;
    let at = b.forward().await?;
    let (client, mut events) = AsyncClient::new(b.options(&at), 64);
    let mut connected = false;
    loop {
        tokio::select! {
            r = stop.changed() => {
                if r.is_err() || *stop.borrow() {
                    let _ = client.disconnect().await;
                    let _ = tokio::time::timeout(Duration::from_secs(1), events.poll()).await;
                    return Ok(());
                }
            }
            r = events.poll() => match r {
                Ok(Event::Incoming(Packet::ConnAck(ack))) => {
                    if ack.code != ConnectReturnCode::Success {
                        return Err(MqttError::Refused { addr: b.addr(), why: refused(ack.code) });
                    }
                    connected = true;
                    on_phase(Phase::Connected);
                    client.subscribe(filter, QoS::AtMostOnce).await.map_err(|e| MqttError::Invalid(e.to_string()))?;
                }
                Ok(Event::Incoming(Packet::SubAck(s))) => {
                    if s.return_codes.iter().any(|c| matches!(c, SubscribeReasonCode::Failure)) {
                        return Err(MqttError::Subscription(filter.to_string()));
                    }
                    on_phase(Phase::Subscribed);
                }
                Ok(Event::Incoming(Packet::Publish(p))) => {
                    if let Ok(mut s) = store.lock() {
                        s.push(&p.topic, &p.payload, p.retain, p.qos as u8, now_ms());
                    }
                    on_phase(Phase::Message);
                }
                Ok(_) => {}
                Err(e) => return Err(classify(b, e, connected)),
            }
        }
    }
}

/// Listen on `filter` for `secs` seconds, putting messages into `store`. Fails only if the
/// broker can't be reached or refuses; a quiet broker is an empty store.
pub async fn listen(b: &Broker, filter: &str, secs: u64, store: Arc<Mutex<Store>>) -> Result<(), MqttError> {
    let (tx, rx) = tokio::sync::watch::channel(false);
    let timer = async move {
        tokio::time::sleep(Duration::from_secs(secs)).await;
        let _ = tx.send(true);
        // Keep the sender alive until the watcher has seen it.
        tokio::time::sleep(Duration::from_secs(5)).await;
    };
    tokio::select! {
        r = watch(b, filter, store, rx, |_| {}) => r,
        _ = timer => Ok(()),
    }
}

/// Publish one message at QoS 1 and wait for the broker's acknowledgement. Nothing is sent
/// unless the topic and payload pass [`topic::check_topic`] and [`topic::check_payload`].
pub async fn publish(b: &Broker, topic_name: &str, payload: &[u8], retain: bool) -> Result<(), MqttError> {
    topic::check_topic(topic_name).map_err(MqttError::Invalid)?;
    topic::check_payload(payload).map_err(MqttError::Invalid)?;
    let at = b.forward().await?;
    let (client, mut events) = AsyncClient::new(b.options(&at), 8);
    let secs = 15;
    let run = async {
        let mut connected = false;
        loop {
            match events.poll().await {
                Ok(Event::Incoming(Packet::ConnAck(ack))) => {
                    if ack.code != ConnectReturnCode::Success {
                        return Err(MqttError::Refused {
                            addr: b.addr(),
                            why: refused(ack.code),
                        });
                    }
                    connected = true;
                    client
                        .publish(topic_name, QoS::AtLeastOnce, retain, payload.to_vec())
                        .await
                        .map_err(|e| MqttError::Invalid(e.to_string()))?;
                }
                Ok(Event::Incoming(Packet::PubAck(_))) => {
                    let _ = client.disconnect().await;
                    let _ = tokio::time::timeout(Duration::from_secs(1), events.poll()).await;
                    return Ok(());
                }
                Ok(_) => {}
                Err(e) => return Err(classify(b, e, connected)),
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(secs), run)
        .await
        .map_err(|_| MqttError::Timeout { addr: b.addr(), secs })?
}
