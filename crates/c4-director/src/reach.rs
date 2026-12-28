//! Which of a controller's services answer from here: Director (5021), the web API (443) and
//! the system manager (5810). For a controller reached over a path to its site rather than
//! its LAN (a site VPN, a WireGuard or Tailscale subnet route, an SSH or port forward, or an
//! open Composer remote session), so the person or agent can tell "the path is down" from
//! "the path forwards only Director" before connecting.
//!
//! What this is not: it opens no remote session and touches no cloud service. Each probe is
//! a plain TCP connect, with no TLS and no certificate, so it is read-only and needs nothing
//! the controller would log as a client.

use std::time::{Duration, Instant};

use serde::Serialize;

use control4_soap::soap::{TLS_PORT, split_addr};

/// One service and where it was looked for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Target {
    /// `director`, `web_api` or `sysman`.
    pub service: &'static str,
    pub host: String,
    pub port: u16,
}

/// A probed service: whether a TCP connect succeeded, and how long it took.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Probe {
    #[serde(flatten)]
    pub target: Target,
    pub reachable: bool,
    /// Connect time in milliseconds, when it answered: a tunnel's latency shows here.
    pub ms: Option<u64>,
}

/// Where each service should be for a Director at `host` (`host` or `host:port`, as a saved
/// Director's address is written) and an optional separate web API address (`host` or
/// `host:port`, port 443 when left out). The web API and sysmand sit on the Director's host
/// unless the web API is given elsewhere, as for a forwarded Director.
pub fn targets(host: &str, web_api_addr: Option<&str>) -> Vec<Target> {
    let (dhost, dport) = split_addr(host, TLS_PORT);
    let (whost, wport) = match web_api_addr.map(str::trim).filter(|s| !s.is_empty()) {
        Some(w) => split_addr(w, 443),
        None => (dhost.clone(), 443),
    };
    vec![
        Target { service: "director", host: dhost.clone(), port: dport },
        Target { service: "web_api", host: whost, port: wport },
        Target { service: "sysman", host: dhost, port: c4_sysman::PORT },
    ]
}

/// Probe every target in parallel by `route`, each with `timeout`. Results come back in
/// `targets` order.
pub async fn probe(route: &c4_net::Route, targets: Vec<Target>, timeout: Duration) -> Vec<Probe> {
    let mut set = tokio::task::JoinSet::new();
    for (i, t) in targets.into_iter().enumerate() {
        let route = route.clone();
        set.spawn(async move {
            let start = Instant::now();
            let ok = matches!(tokio::time::timeout(timeout, route.connect(&t.host, t.port)).await, Ok(Ok(_)));
            let ms = ok.then(|| start.elapsed().as_millis() as u64);
            (i, Probe { target: t, reachable: ok, ms })
        });
    }
    let mut out = Vec::new();
    while let Some(Ok(p)) = set.join_next().await {
        out.push(p);
    }
    out.sort_by_key(|(i, _)| *i);
    out.into_iter().map(|(_, p)| p).collect()
}

/// What the probes mean for connecting, in a sentence for the person reading it.
pub fn verdict(probes: &[Probe]) -> &'static str {
    let up = |s: &str| probes.iter().any(|p| p.target.service == s && p.reachable);
    match (up("director"), up("web_api"), up("sysman")) {
        (false, false, false) => {
            "Nothing answered. The path to the site (VPN, tunnel, port forward or Composer remote \
             session) is down or doesn't route to this address, or the controller is off."
        }
        (false, _, _) => {
            "The controller's host answers but Director doesn't on its port: check the Director \
             port (5021, or the forwarded one) and that this is the primary controller."
        }
        (true, true, true) => "Director, the web API and the system manager all answer: connect as usual.",
        (true, true, false) => {
            "Director and the web API answer; the system manager (5810) doesn't, so the System \
             page and log levels won't work over this path. Forward 5810 too if they're needed."
        }
        (true, false, true) => {
            "Director and the system manager answer; the web API doesn't, so driver files and \
             driver web tabs won't work. Forward 443 too, or set the Director's web API address."
        }
        (true, false, false) => {
            "Only Director answers, as through a single forwarded port: programming works; driver \
             files, driver web tabs, the System page and log levels need 443 and 5810 forwarded too."
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn probe_of(service: &'static str, reachable: bool) -> Probe {
        Probe { target: Target { service, host: "h".into(), port: 1 }, reachable, ms: reachable.then_some(5) }
    }

    #[test]
    fn targets_follow_the_director_host() {
        let t = targets("10.8.0.20", None);
        assert_eq!(
            t,
            vec![
                Target { service: "director", host: "10.8.0.20".into(), port: 5021 },
                Target { service: "web_api", host: "10.8.0.20".into(), port: 443 },
                Target { service: "sysman", host: "10.8.0.20".into(), port: 5810 },
            ]
        );
    }

    #[test]
    fn a_forwarded_director_keeps_its_port_and_a_separate_web_api() {
        let t = targets("127.0.0.1:15021", Some("127.0.0.1:18443"));
        assert_eq!((t[0].host.as_str(), t[0].port), ("127.0.0.1", 15021));
        assert_eq!((t[1].host.as_str(), t[1].port), ("127.0.0.1", 18443));
        assert_eq!((t[2].host.as_str(), t[2].port), ("127.0.0.1", 5810));
        // A blank web API address means "not set".
        assert_eq!(targets("c.local", Some("  "))[1].host, "c.local");
    }

    #[test]
    fn verdicts_name_what_is_missing() {
        let v = |d, w, s| verdict(&[probe_of("director", d), probe_of("web_api", w), probe_of("sysman", s)]);
        assert!(v(false, false, false).starts_with("Nothing answered"));
        assert!(v(false, true, true).contains("Director doesn't"));
        assert!(v(true, true, true).contains("connect as usual"));
        assert!(v(true, true, false).contains("5810"));
        assert!(v(true, false, true).contains("443"));
        assert!(v(true, false, false).starts_with("Only Director"));
    }

    #[tokio::test]
    async fn probe_reports_a_listener_and_a_closed_port_in_order() {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let open = l.local_addr().unwrap().port();
        // Bind then drop to get a port that's very likely closed.
        let closed = {
            let c = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            c.local_addr().unwrap().port()
        };
        let got = probe(
            &c4_net::Route::Direct,
            vec![
                Target { service: "director", host: "127.0.0.1".into(), port: open },
                Target { service: "sysman", host: "127.0.0.1".into(), port: closed },
            ],
            Duration::from_millis(500),
        )
        .await;
        assert_eq!(got.len(), 2);
        assert!(got[0].reachable && got[0].ms.is_some());
        assert!(!got[1].reachable && got[1].ms.is_none());
    }
}
