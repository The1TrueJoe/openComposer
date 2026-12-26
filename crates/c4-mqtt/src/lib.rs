//! Watching and publishing on an MQTT broker.
//!
//! * [`topic`]: filter matching (`+`, `#`) and the checks a topic or payload must pass before
//!   anything is sent.
//! * [`store`]: what a watcher keeps, capped per topic and in topics, and the snapshot it
//!   hands out (payloads cut to size, JSON pretty-printed).
//! * [`client`]: subscribe until told to stop, listen for a while, or publish one message, over
//!   TLS with the caller's rustls config (client certificate, server verification).
//!
//! What it is not: a broker, a bridge or a retained-message editor. Nothing is published
//! unless the caller asks for exactly one message.

pub mod client;
pub mod store;
pub mod topic;
