//! The controllers a program may reach, and how. A [`Site`] is one controller: its address,
//! the proxy it is reached through, if any, the certificates pinned for it and its
//! [`AccessMode`]. A site off this computer's network can also say what LAN discovery would
//! have found: the controller's own address and MAC, and its neighbours. [`file`] reads sites from a sites
//! file. [`Site::connect`] and [`Site::connect_web_api`] open its Director and web API, pinning
//! the certificate on first contact. [`Sessions`] keeps one Director connection per site and
//! reopens it after it drops.
//!
//! What it is not: approvals or the project model. The access mode is recorded here; whoever
//! sends changes enforces it.

#[cfg(doctest)]
#[doc = include_str!("../README.md")]
pub struct ReadmeDoctests;

pub mod file;

use std::collections::HashMap;

use c4_director::{Director, DirectorError};
use c4_net::{Route, RouteError, Target};
use c4_webapi::{Broker, BrokerError};
use c4_soap::soap::{Identity, split_addr};
use serde::{Deserialize, Serialize};

/// What a program may do on a site.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AccessMode {
    /// Every change is refused.
    ReadOnly,
    /// Changes wait for someone to approve them.
    Approve,
    /// Changes apply at once; larger batches (undo, driver swap, scene import) still ask.
    Auto,
    /// Every change applies at once, batches included. For unattended automation, where
    /// nobody is there to approve and the owner's OK was given up front.
    Bypass,
}

impl AccessMode {
    /// The name the sites file and saved settings use.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::ReadOnly => "read_only",
            Self::Approve => "approve",
            Self::Auto => "auto",
            Self::Bypass => "bypass",
        }
    }

    /// Whether changes may be sent at all, approved or not.
    pub fn allows_writes(&self) -> bool {
        !matches!(self, Self::ReadOnly)
    }
}

/// One controller a program may reach.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Site {
    /// Stable id; keep it when the address changes.
    pub id: String,
    pub name: String,
    /// The Director's address: a host, or `host:port` when it is reached through a forwarded
    /// port, a tunnel or a VPN.
    pub host: String,
    /// SHA-256 of the controller's TLS certificate, pinned on first connect.
    pub fingerprint: Option<String>,
    /// Explicit SHA-256 pin for a separate System Manager certificate on port 5810.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sysman_fingerprint: Option<String>,
    pub mode: AccessMode,
    /// Use the controller's web API (driver files). Asking it for a token changes nothing, but
    /// it can be switched off per site.
    #[serde(default = "yes")]
    pub web_api: bool,
    /// Web API address when it isn't `host:443` (a Virtual Director serves it on
    /// 127.0.0.1:8443 of its own PC).
    #[serde(default)]
    pub web_api_addr: Option<String>,
    #[serde(default)]
    pub web_api_fingerprint: Option<String>,
    /// A SOCKS5 proxy every connection to the site goes through
    /// (`socks5://[user:password@]host:port`): the Director, the system manager, MQTT, SSH and
    /// the web API. Unset: direct.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proxy: Option<String>,
    /// The controller's own address, for its other services, when `host` doesn't give it (a
    /// forwarded port). Through a proxy, an address on the site's own network.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub address: Option<String>,
    /// The controller's MAC, when this computer can't look it up (it isn't on the same network).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mac: Option<String>,
    /// Other devices on the site's network, for what a LAN scan from here can't see.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub neighbours: Vec<Neighbour>,
}

/// A device on a site's network, as supplied rather than discovered.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Neighbour {
    pub address: String,
    /// `aa:bb:cc:dd:ee:ff`.
    pub mac: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

pub(crate) fn yes() -> bool {
    true
}

impl Site {
    /// Use exactly one trusted pin. Never retry a mismatch with a different key.
    pub fn sysman_pin<'a>(&'a self, director: &'a str) -> &'a str {
        self.sysman_fingerprint.as_deref().unwrap_or(director)
    }

    /// The web API's address: its own when set, otherwise the usual port on the Director's host.
    pub fn web_api_addr(&self) -> String {
        self.web_api_addr
            .clone()
            .unwrap_or_else(|| split_addr(&self.host, 0).0)
    }

    /// The controller's own address, for its other services (the system manager, SSH).
    /// `None` when the Director is reached through a forwarded port, which leads only to
    /// Director.
    pub fn controller_host(&self) -> Option<String> {
        if let Some(a) = self
            .address
            .as_deref()
            .map(str::trim)
            .filter(|a| !a.is_empty())
        {
            return Some(a.into());
        }
        let (host, port) = split_addr(&self.host, 0);
        (port == 0).then_some(host)
    }

    /// How connections to the site go: through its proxy, or directly.
    pub fn route(&self) -> Result<Route, RouteError> {
        Route::parse(self.proxy.as_deref())
    }

    /// [`Self::controller_host`] with the way there.
    pub fn controller(&self) -> Result<Option<Target>, RouteError> {
        let route = self.route()?;
        Ok(self.controller_host().map(|h| Target::new(h, route)))
    }

    /// The MAC supplied for `host`: the controller's, or a neighbour's. `None` means look it up
    /// on this computer's own network, as before.
    pub fn mac_for(&self, host: &str) -> Option<&str> {
        let host = host.trim();
        let controller = [Some(split_addr(&self.host, 0).0), self.controller_host()]
            .into_iter()
            .flatten()
            .any(|c| c.eq_ignore_ascii_case(host));
        if controller && let Some(m) = self.mac.as_deref() {
            return Some(m);
        }
        self.neighbours
            .iter()
            .find(|n| n.address.eq_ignore_ascii_case(host))
            .map(|n| n.mac.as_str())
    }

    /// Open the site's Director, checking its certificate against the pin when there is one.
    pub async fn connect(&self, identity: &Identity) -> Result<Director, DirectorError> {
        Director::connect_via(
            &self.route()?,
            &self.host,
            identity,
            self.fingerprint.as_deref(),
        )
        .await
    }

    /// Pin the certificate `d` presented when none was pinned yet. True when the site changed,
    /// so the caller saves it.
    pub fn learn_pin(&mut self, d: &Director) -> bool {
        if self.fingerprint.is_some() {
            return false;
        }
        self.fingerprint = Some(d.info.server_fingerprint.clone());
        true
    }

    /// Open the site's web API and get a token. Changes nothing on the controller.
    pub async fn connect_web_api(
        &self,
        identity: &Identity,
        user_agent: &str,
    ) -> Result<Broker, BrokerError> {
        Broker::connect_via(
            &self.route()?,
            &self.web_api_addr(),
            identity,
            self.web_api_fingerprint.as_deref(),
            user_agent,
        )
        .await
    }

    /// [`Self::learn_pin`] for the web API's certificate.
    pub fn learn_web_api_pin(&mut self, b: &Broker) -> bool {
        if self.web_api_fingerprint.is_some() {
            return false;
        }
        self.web_api_fingerprint = Some(b.fingerprint.clone());
        true
    }
}

/// The site `which` names (its id, or its host or name in any case), or with `which` unset
/// the `active` one, else the first.
pub fn find<'a>(sites: &'a [Site], active: Option<&str>, which: Option<&str>) -> Option<&'a Site> {
    match which.map(str::trim).filter(|w| !w.is_empty()) {
        Some(w) => sites.iter().find(|s| {
            s.id == w || s.host.eq_ignore_ascii_case(w) || s.name.eq_ignore_ascii_case(w)
        }),
        None => active
            .and_then(|a| sites.iter().find(|s| s.id == a))
            .or_else(|| sites.first()),
    }
}

/// One Director connection per site, reopened when it has closed. For a program that needs
/// only the connection; one that caches what it reads keeps that beside it.
#[derive(Default)]
pub struct Sessions {
    open: tokio::sync::Mutex<HashMap<String, Director>>,
}

impl Sessions {
    /// The site's open connection, or a new one. A certificate seen for the first time is
    /// pinned in `site` ([`Site::learn_pin`]): save the site when its fingerprint changed.
    pub async fn get(
        &self,
        site: &mut Site,
        identity: &Identity,
    ) -> Result<Director, DirectorError> {
        let mut open = self.open.lock().await;
        if let Some(d) = open.get(&site.id) {
            if !d.conn.is_closed() {
                return Ok(d.clone());
            }
        }
        let d = site.connect(identity).await?;
        site.learn_pin(&d);
        open.insert(site.id.clone(), d.clone());
        Ok(d)
    }

    /// Ids of the sites with an open connection.
    pub async fn connected(&self) -> Vec<String> {
        self.open
            .lock()
            .await
            .iter()
            .filter(|(_, d)| !d.conn.is_closed())
            .map(|(id, _)| id.clone())
            .collect()
    }

    /// Close the site's connection, if one is open.
    pub async fn close(&self, id: &str) {
        let d = self.open.lock().await.remove(id);
        if let Some(d) = d {
            d.conn.close().await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn site(id: &str, name: &str, host: &str) -> Site {
        Site {
            id: id.into(),
            name: name.into(),
            host: host.into(),
            fingerprint: None,
            mode: AccessMode::ReadOnly,
            web_api: true,
            web_api_addr: None,
            sysman_fingerprint: None,
            web_api_fingerprint: None,
            proxy: None,
            address: None,
            mac: None,
            neighbours: vec![],
        }
    }

    #[test]
    fn mode_names_match_serde() {
        for m in [
            AccessMode::ReadOnly,
            AccessMode::Approve,
            AccessMode::Auto,
            AccessMode::Bypass,
        ] {
            assert_eq!(serde_json::to_value(&m).unwrap(), m.as_str());
        }
        assert!(!AccessMode::ReadOnly.allows_writes());
        assert!(AccessMode::Bypass.allows_writes());
    }

    #[test]
    fn finds_by_id_host_or_name() {
        let sites = [
            site("a", "Smith residence", "10.0.0.5"),
            site("b", "Lake cabin", "cabin.vpn.example"),
        ];
        assert_eq!(find(&sites, None, Some("b")).unwrap().id, "b");
        assert_eq!(
            find(&sites, None, Some("CABIN.vpn.example")).unwrap().id,
            "b"
        );
        assert_eq!(
            find(&sites, None, Some(" smith residence ")).unwrap().id,
            "a"
        );
        assert!(find(&sites, None, Some("c")).is_none());
        assert_eq!(find(&sites, Some("b"), None).unwrap().id, "b");
        assert_eq!(find(&sites, Some("gone"), Some("")).unwrap().id, "a");
        assert!(find(&[], None, None).is_none());
    }

    #[test]
    fn addresses() {
        let mut s = site("a", "A", "10.0.0.5");
        assert_eq!(s.controller_host().as_deref(), Some("10.0.0.5"));
        assert_eq!(s.web_api_addr(), "10.0.0.5");
        s.host = "127.0.0.1:15021".into();
        assert_eq!(s.controller_host(), None);
        assert_eq!(s.web_api_addr(), "127.0.0.1");
        s.web_api_addr = Some("127.0.0.1:18443".into());
        assert_eq!(s.web_api_addr(), "127.0.0.1:18443");
        // A forwarded Director whose controller's own address is supplied.
        s.address = Some("192.168.1.50".into());
        assert_eq!(s.controller_host().as_deref(), Some("192.168.1.50"));
    }

    #[test]
    fn routes_and_supplied_macs() {
        let mut s = site("a", "A", "192.168.1.50");
        assert_eq!(s.route().unwrap(), Route::Direct);
        assert_eq!(s.controller().unwrap().unwrap().route, Route::Direct);
        s.proxy = Some("socks5://jump.example:1080".into());
        let t = s.controller().unwrap().unwrap();
        assert_eq!(t.host, "192.168.1.50");
        assert!(!t.route.is_direct());
        s.proxy = Some("http://nope".into());
        assert!(s.route().is_err());

        assert_eq!(s.mac_for("192.168.1.50"), None);
        s.mac = Some("00:0f:ff:01:02:03".into());
        s.neighbours = vec![Neighbour {
            address: "192.168.1.60".into(),
            mac: "aa:bb:cc:dd:ee:ff".into(),
            name: None,
        }];
        assert_eq!(s.mac_for("192.168.1.50"), Some("00:0f:ff:01:02:03"));
        assert_eq!(s.mac_for("192.168.1.60"), Some("aa:bb:cc:dd:ee:ff"));
        assert_eq!(s.mac_for("192.168.1.70"), None);
    }

    #[test]
    fn saved_form_is_unchanged() {
        // Settings written by earlier builds still read, and web_api defaults on.
        let s: Site = serde_json::from_str(
            r#"{"id":"a","name":"A","host":"h","fingerprint":null,"mode":"approve"}"#,
        )
        .unwrap();
        assert!(s.web_api);
        assert_eq!(s.mode, AccessMode::Approve);
        assert!(s.proxy.is_none() && s.neighbours.is_empty());
        // And the new fields stay out of what is saved until they are set.
        let saved = serde_json::to_string(&s).unwrap();
        assert!(!saved.contains("proxy") && !saved.contains("neighbours"));
    }
}
