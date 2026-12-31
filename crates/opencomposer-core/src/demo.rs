//! Demo mode: the sample house (`c4_demo`) opened as a site, so openComposer can be tried with
//! no controller and no certificate. Every page, the agent and MCP see it as the active site.
//!
//! How writes stay in the demo: the session talks to a pretend Director on an in-memory stream
//! (nothing on the network), and an approved change is predicted onto the session's copy of the
//! project instead of being sent (`approvals.rs`). The demo site is never written to the config
//! file (`Config::save`), so it is gone after a restart, and leaving it throws its changes away.
//!
//! What it is not: a simulator. Paths that need the controller itself (web API, system manager,
//! SSH) say the demo can't do them.

use std::sync::Arc;

use c4_director::{Director, DirectorError};
use c4_site::{AccessMode, Site};

use crate::state::{App, AppError, AppResult};

/// The demo site's id.
pub const DEMO_ID: &str = "demo";
/// Its address: `.invalid` never resolves, so nothing aimed at it can leave this computer.
pub const DEMO_HOST: &str = "demo.opencomposer.invalid";

pub fn is_demo(site: &Site) -> bool {
    site.id == DEMO_ID
}

pub fn is_demo_id(id: &str) -> bool {
    id == DEMO_ID
}

fn site() -> Site {
    Site {
        id: DEMO_ID.into(),
        name: format!("{} (demo)", c4_demo::house::PROJECT),
        host: DEMO_HOST.into(),
        fingerprint: None,
        sysman_fingerprint: None,
        mode: AccessMode::Approve,
        web_api: false,
        web_api_addr: None,
        web_api_fingerprint: None,
        proxy: None,
        address: None,
        mac: None,
        neighbours: vec![],
    }
}

/// Connect to the pretend Director over `stream`, with the demo's own throwaway identity.
pub(crate) async fn connect(stream: tokio::io::DuplexStream, saved: &Site) -> Result<Director, DirectorError> {
    let (cert, key) = c4_demo::client_identity();
    let identity = c4_soap::soap::Identity::from_pem(cert.as_bytes(), key.as_bytes())?;
    Director::connect_over(stream, DEMO_HOST, &saved.host, &identity, None).await
}

/// The error for something only a real controller has.
pub fn not_in_demo(what: &str) -> AppError {
    AppError::Other(format!(
        "the demo house has no real controller, so {what} isn't available in the demo; leave the demo and connect a controller to use it"
    ))
}

/// Open the demo house and make it the active site. The site that was active comes back when
/// the demo is left.
pub async fn open(app: &Arc<App>) -> AppResult<Site> {
    let demo = site();
    app.update_config(|c| {
        if !c.directors.iter().any(|d| d.id == DEMO_ID) {
            c.directors.push(demo.clone());
        }
        if c.active_director.as_deref() != Some(DEMO_ID) {
            c.demo_return = c.active_director.take();
            c.active_director = Some(DEMO_ID.into());
        }
    })?;
    if let Err(e) = app.session(Some(DEMO_ID)).await {
        let _ = leave(app).await;
        return Err(e);
    }
    app.log("app", "open_demo", format!("opened the demo house, {}", c4_demo::house::PROJECT), true, 0);
    Ok(demo)
}

/// Close the demo: its changes are dropped, changes still waiting for approval are declined,
/// and the site that was active before it is active again.
pub async fn leave(app: &Arc<App>) -> AppResult<()> {
    app.approvals.decline_site(DEMO_ID, "the demo was closed");
    app.disconnect(DEMO_ID).await;
    app.update_config(|c| {
        c.directors.retain(|d| d.id != DEMO_ID);
        if c.active_director.as_deref() == Some(DEMO_ID) || c.active_director.is_none() {
            let back = c.demo_return.take().filter(|r| c.directors.iter().any(|d| &d.id == r));
            c.active_director = back.or_else(|| c.directors.first().map(|d| d.id.clone()));
        }
    })?;
    *app.demo.lock().unwrap() = c4_demo::Demo::new();
    app.log("app", "leave_demo", "closed the demo house; its changes were dropped".into(), true, 0);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use c4_ops::Op;

    fn app() -> (Arc<App>, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("oc-demo-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        (App::new(crate::config::Paths { data: dir.clone() }), dir)
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn the_demo_opens_reads_takes_a_change_and_leaves_no_trace() {
        let (app, dir) = app();
        open(&app).await.unwrap();
        let s = app.session(None).await.unwrap();
        assert!(s.demo);
        let snap = s.snapshot(false).await.unwrap();
        assert_eq!(snap.project.name, c4_demo::house::PROJECT);
        let cat = s.catalog(false).await.unwrap();
        assert!(cat.devices.contains_key(&61));

        // A rename, approved: it lands on the demo's copy and stays through a refresh.
        let id = {
            let app = app.clone();
            tokio::spawn(async move {
                crate::approvals::propose(&app, None, vec![Op::RenameItem { id: 35, name: "Reading Lamps".into() }], None, "test").await
            })
        };
        // Approve it once its card is waiting.
        loop {
            let waiting = app.approvals.list().into_iter().find(|a| a.status == crate::approvals::Status::Pending);
            if waiting.is_some_and(|a| app.approvals.decide(&a.id, true, None)) {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        let done = id.await.unwrap().unwrap();
        assert_eq!(done.status, crate::approvals::Status::Applied, "{:?}", done.error);
        let after = app.session(None).await.unwrap().snapshot(true).await.unwrap();
        assert_eq!(after.project.name_of(35), "Reading Lamps");

        // Never saved: the config file has no demo site.
        let saved = std::fs::read_to_string(app.paths.config()).unwrap();
        assert!(!saved.contains(DEMO_HOST));

        leave(&app).await.unwrap();
        assert!(app.config().directors.iter().all(|d| d.id != DEMO_ID));
        open(&app).await.unwrap();
        let fresh = app.session(None).await.unwrap().snapshot(false).await.unwrap();
        assert_eq!(fresh.project.name_of(35), "Living Room Lamps");
        let _ = std::fs::remove_dir_all(dir);
    }
}
