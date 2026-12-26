//! Scheduled driver updates: while `driver_updates.auto` is on, check each Director's drivers
//! every `every_hours` and propose the updates in one approval through `actions::update_drivers`.
//! An Approve Director gets an approval card; an Auto or Bypass Director applies them; a
//! read-only one is skipped. Off by default.
//!
//! The desktop app checks the Directors it is connected to; the server checks every site.

use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use serde_json::json;

use crate::actions::{self, UpdateDriversArgs};
use crate::config::AccessMode;
use crate::state::App;

/// Who the activity log and approval cards say asked.
pub const SOURCE: &str = "Scheduled driver updates";

/// Whether a scheduled check is due.
pub fn due(last: Option<DateTime<Utc>>, every_hours: u32, now: DateTime<Utc>) -> bool {
    last.is_none_or(|l| now - l >= chrono::Duration::hours(every_hours.max(1) as i64))
}

/// Run forever, looking every 10 minutes whether a check is due.
pub async fn run(app: Arc<App>, all_saved: bool) {
    // Give the app time to connect first.
    tokio::time::sleep(Duration::from_secs(120)).await;
    loop {
        let cfg = app.config().driver_updates;
        if cfg.auto && due(cfg.last_run, cfg.every_hours, Utc::now()) {
            if let Err(e) = app.update_config(|c| c.driver_updates.last_run = Some(Utc::now())) {
                tracing::warn!("scheduled driver updates: couldn't save the time of this run: {e}");
            }
            run_once(&app, all_saved).await;
        }
        tokio::time::sleep(Duration::from_secs(600)).await;
    }
}

async fn run_once(app: &Arc<App>, all_saved: bool) {
    let cfg = app.config();
    let writable = |id: &str| cfg.director(id).is_some_and(|d| d.mode != AccessMode::ReadOnly);
    let ids: Vec<String> = if all_saved {
        cfg.directors.iter().map(|d| d.id.clone()).filter(|id| writable(id)).collect()
    } else {
        app.connected().await.into_iter().filter(|id| writable(id)).collect()
    };
    for id in ids {
        // One task per Director: an approval card waiting on one doesn't hold up the others.
        let app = app.clone();
        tokio::spawn(async move {
            let t = Instant::now();
            let args = UpdateDriversArgs { director: Some(id.clone()), ..Default::default() };
            let r = actions::update_drivers(&app, args, SOURCE).await;
            let summary = match &r {
                Ok(v) => format!("{id}: {}", v["status"].as_str().unwrap_or("done")),
                Err(e) => format!("{id}: {e}"),
            };
            tracing::info!(target: "opencomposer::activity", "scheduled driver updates: {summary}");
            app.log(SOURCE, "update_drivers", summary, r.is_ok(), t.elapsed().as_millis() as u64);
            let result = match r {
                Ok(v) => v,
                Err(e) => json!({ "status": "error", "message": e.to_string() }),
            };
            app.emit("driver-updates", json!({ "director": id, "result": result }));
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn due_after_the_interval() {
        let now = Utc::now();
        assert!(due(None, 24, now));
        assert!(!due(Some(now - chrono::Duration::hours(23)), 24, now));
        assert!(due(Some(now - chrono::Duration::hours(24)), 24, now));
        // 0 hours is treated as 1, never a busy loop.
        assert!(!due(Some(now - chrono::Duration::minutes(30)), 0, now));
    }
}
