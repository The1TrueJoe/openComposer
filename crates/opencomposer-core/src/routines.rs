//! One routine setting per approval. Re-read at dispatch because an X4
//! Navigator can change a selection while the approval card is open.
use crate::{
    actions::outcome,
    approvals,
    state::{App, AppError, AppResult},
};
use c4_ops::routine::{Field, fields};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RoutineArgs {
    pub director: Option<String>,
    pub id: u32,
    /// Setting id from get_item.routine.
    pub field: String,
    /// Unchanged value from the same read.
    pub expected: String,
    /// Whole number, HHMM, single-line text or complete comma-separated list of choice values.
    pub value: String,
    pub reason: Option<String>,
}
fn current(snapshot: &c4_ops::snapshot::Snapshot, id: u32, key: &str) -> Result<Field, String> {
    fields(snapshot, id)
        .and_then(|fields| fields.into_iter().find(|f| f.id == key))
        .ok_or_else(|| {
            "Setting is unavailable. Reload the routine and check its visible fields.".into()
        })
}
pub async fn set_routine_field(app: &Arc<App>, a: RoutineArgs, source: &str) -> AppResult<Value> {
    let saved = app.resolve_director(a.director.as_deref())?;
    app.ensure_writable(&saved)?;
    let session = app.session(Some(&saved.id)).await?;
    let field =
        current(session.snapshot(true).await?.as_ref(), a.id, &a.field).map_err(AppError::Other)?;
    let op = field
        .change(a.id, &a.expected, &a.value)
        .map_err(AppError::Other)?;
    if field.matches(&a.value) {
        return Ok(json!({"status":"unchanged","message":"The routine already has this setting."}));
    }
    let sent = op.clone();
    let reason = a.reason.or_else(|| {
        Some(format!(
            "Change {} from {} to {}",
            field.label, a.expected, a.value
        ))
    });
    let site = &saved;
    let run = || async move {
        let _lock = session.write_lock.lock().await;
        let fresh = session.snapshot(true).await.map_err(|e| e.to_string())?;
        if current(&fresh, a.id, &a.field)? != field {
            return Err(
                "Routine setting or choices changed during approval. Reload and review them."
                    .into(),
            );
        }
        // The site can be edited or removed while an approval is pending.
        let active = app
            .session(Some(&site.id))
            .await
            .map_err(|e| e.to_string())?;
        let now = app
            .resolve_director(Some(&site.id))
            .map_err(|e| e.to_string())?;
        app.ensure_writable(&now).map_err(|e| e.to_string())?;
        if !Arc::ptr_eq(&active, &session) || site.host != now.host || site.mode != now.mode {
            return Err(
                "The controller connection or access mode changed. Reload the routine.".into(),
            );
        }
        let applied = sent
            .apply(&session.director, None)
            .await
            .map_err(|e| e.to_string())?;
        // Allow time for the routine driver to persist its Objects. Only poll the read.
        for ms in [250, 750, 1500] {
            tokio::time::sleep(Duration::from_millis(ms)).await;
            if let Ok(snap) = session.snapshot(true).await {
                if current(&snap, a.id, &a.field).is_ok_and(|f| f.matches(&a.value)) {
                    return Ok(applied);
                }
            }
        }
        Err(
            "Command sent but Director did not confirm the new setting. Reload before retrying."
                .into(),
        )
    };
    let approval = approvals::propose_run(app, Some(&saved.id), op, reason, source, run).await?;
    let mut result = outcome(&approval);
    if let Some(error) = approval.error {
        result["message"] = json!(error);
    }
    if matches!(
        approval.status,
        approvals::Status::Applied | approvals::Status::Failed
    ) {
        app.emit("project-changed", json!({"director":saved.id}));
    }
    Ok(result)
}
