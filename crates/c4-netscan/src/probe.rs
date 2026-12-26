//! A gentle TCP connect sweep: at most [`MAX_RATE`] connects a second and [`MAX_IN_FLIGHT`] at
//! once, each closed as soon as it opens. Nothing is sent on the connection.

use std::net::Ipv4Addr;
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::net::TcpStream;

pub const MAX_RATE: u32 = 500;
pub const MAX_PORTS: usize = 32;
const MAX_IN_FLIGHT: usize = 256;

/// A port that answered: open, or refused (a host is there, the port is closed).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Answer {
    pub ip: Ipv4Addr,
    pub port: u16,
    pub open: bool,
}

async fn knock(ip: Ipv4Addr, port: u16, timeout: Duration) -> Option<Answer> {
    match tokio::time::timeout(timeout, TcpStream::connect((ip, port))).await {
        Ok(Ok(s)) => {
            drop(s);
            Some(Answer { ip, port, open: true })
        }
        Ok(Err(e)) if e.kind() == std::io::ErrorKind::ConnectionRefused => Some(Answer { ip, port, open: false }),
        _ => None,
    }
}

/// Every port on every target, port by port so no one host gets a burst. Returns the answers,
/// how many connects were started, and whether `stop` cut it short.
pub async fn sweep(
    targets: &[Ipv4Addr],
    ports: &[u16],
    rate: u32,
    timeout: Duration,
    mut stop: tokio::sync::watch::Receiver<bool>,
) -> (Vec<Answer>, usize, bool) {
    let gap = Duration::from_secs(1) / rate.clamp(1, MAX_RATE);
    let mut tick = tokio::time::interval(gap);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let slots = Arc::new(tokio::sync::Semaphore::new(MAX_IN_FLIGHT));
    let mut set = tokio::task::JoinSet::new();
    let mut started = 0;
    let mut stopped = false;
    'all: for &port in ports {
        for &ip in targets {
            tokio::select! {
                _ = tick.tick() => {}
                r = stop.changed() => if r.is_err() || *stop.borrow() { stopped = true; break 'all; },
            }
            if *stop.borrow() {
                stopped = true;
                break 'all;
            }
            let Ok(slot) = slots.clone().acquire_owned().await else {
                break 'all;
            };
            started += 1;
            set.spawn(async move {
                let a = knock(ip, port, timeout).await;
                drop(slot);
                a
            });
        }
    }
    let mut out = Vec::new();
    while let Some(r) = set.join_next().await {
        if let Ok(Some(a)) = r {
            out.push(a);
        }
    }
    out.sort_by_key(|a| (a.ip, a.port));
    (out, started, stopped)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn finds_an_open_and_a_refused_port_on_loopback() {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let open = l.local_addr().unwrap().port();
        // A port that was just free is very likely refused.
        let closed = {
            let t = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            t.local_addr().unwrap().port()
        };
        let (_tx, rx) = tokio::sync::watch::channel(false);
        let ip: Ipv4Addr = "127.0.0.1".parse().unwrap();
        let (a, n, stopped) = sweep(&[ip], &[open, closed], 100, Duration::from_millis(500), rx).await;
        assert_eq!(n, 2);
        assert!(!stopped);
        assert!(a.contains(&Answer {
            ip,
            port: open,
            open: true
        }));
        assert!(a.iter().all(|x| x.port != closed || !x.open));
    }

    #[tokio::test]
    async fn stops_when_asked() {
        let (tx, rx) = tokio::sync::watch::channel(false);
        tx.send(true).unwrap();
        let targets: Vec<Ipv4Addr> = (1..=50).map(|i| Ipv4Addr::new(127, 0, 0, i)).collect();
        let (_, n, stopped) = sweep(&targets, &[9], 10, Duration::from_millis(100), rx).await;
        assert!(stopped);
        assert!(n <= 1);
    }
}
