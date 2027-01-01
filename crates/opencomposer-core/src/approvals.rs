//! Every change to a Director goes through here, whoever asks for it.
//!
//! 1. The ops are applied to a fresh snapshot in memory; anything that doesn't apply
//!    cleanly is refused before a person is asked.
//! 2. The predicted semantic diff becomes an approval card in the app.
//! 3. On approval the current project is saved as a restore point, the ops run, the
//!    project is read back, and the real diff is checked against the prediction.
//!
//! The caller (an MCP client, the in-app agent, or the UI) waits for the outcome.

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use c4_ops::diff::{Change, Diff, DiffOptions, diff};
use c4_director::Applied;
use c4_ops::snapshot::Snapshot;
use c4_project::{REDACTED, is_sensitive_property};
use c4_ops::Op;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use tokio::sync::oneshot;

use crate::backups;
use c4_site::{AccessMode, Site};
use crate::state::{App, AppError, AppResult, Session};

const DECISION_TIMEOUT: Duration = Duration::from_secs(15 * 60);

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Pending,
    Denied,
    Expired,
    Applying,
    Applied,
    Failed,
}

#[derive(Clone, Debug, Serialize)]
pub struct Verification {
    /// Predicted changes that happened.
    pub matched: usize,
    /// Predicted changes that did not happen.
    pub missing: Vec<String>,
    /// Changes nobody predicted: usually Director's own follow-ups (proxies, auto-made
    /// connections, driver variables), shown so nothing happens unseen.
    pub side_effects: Diff,
}

#[derive(Clone, Debug, Serialize)]
pub struct Approval {
    pub id: String,
    pub created: DateTime<Utc>,
    pub decided: Option<DateTime<Utc>>,
    pub director_id: String,
    pub director_name: String,
    pub project: String,
    pub source: String,
    pub reason: Option<String>,
    pub ops: Vec<Op>,
    pub descriptions: Vec<String>,
    pub diff: Diff,
    pub status: Status,
    pub note: Option<String>,
    pub error: Option<String>,
    pub applied: Vec<Applied>,
    pub restore_point: Option<String>,
    pub verification: Option<Verification>,
    /// Whether this applied change can be undone, and what an undo would leave as it is.
    pub undo: Option<UndoInfo>,
    /// The change this one undid.
    pub undo_of: Option<String>,
    /// What each driver file being installed or updated is, read from the file itself.
    pub drivers: Vec<DriverFile>,
    /// What each controller file change touches now, with the diff of a text edit.
    pub files: Vec<c4_files::Preview>,
}

/// A driver file an approval puts on the controller, as the card shows it: what's inside,
/// where it came from, and what it replaces.
#[derive(Clone, Debug, Serialize)]
pub struct DriverFile {
    pub filename: String,
    /// The driver's own name, manufacturer, model and version, from its driver.xml.
    pub name: Option<String>,
    pub manufacturer: Option<String>,
    pub model: Option<String>,
    pub version: Option<i64>,
    pub control_method: Option<String>,
    pub kb: u64,
    pub source: String,
    /// The version already on the controller, when one is (None if it isn't, or it couldn't
    /// be asked).
    pub installed_version: Option<i64>,
    pub installed: Option<bool>,
    /// Devices in the project running this driver now.
    pub in_use: usize,
}

#[derive(Clone, Debug, Serialize)]
pub struct UndoInfo {
    /// Changes an undo would propose (0: nothing can be undone with changes; use the restore point).
    pub changes: usize,
    pub not_undone: Vec<String>,
    /// The approval that undid it, once one was applied.
    pub undone_by: Option<String>,
}

/// The project before and after an applied change, kept so it can be undone.
struct Basis {
    id: String,
    before: Arc<Snapshot>,
    after: Arc<Snapshot>,
}

/// Changes that can still be undone. Snapshots hold the whole project, so keep a few.
const UNDO_DEPTH: usize = 10;

#[derive(Default)]
pub struct Approvals {
    all: Mutex<Vec<Approval>>,
    waiters: Mutex<HashMap<String, oneshot::Sender<(bool, Option<String>)>>>,
    bases: Mutex<Vec<Basis>>,
}

impl Approvals {
    pub fn list(&self) -> Vec<Approval> {
        self.all.lock().unwrap().iter().rev().cloned().collect()
    }

    pub fn get(&self, id: &str) -> Option<Approval> {
        self.all.lock().unwrap().iter().find(|a| a.id == id).cloned()
    }

    /// Record the user's decision. Returns false if nothing was waiting.
    pub fn decide(&self, id: &str, approve: bool, note: Option<String>) -> bool {
        match self.waiters.lock().unwrap().remove(id) {
            Some(tx) => tx.send((approve, note)).is_ok(),
            None => false,
        }
    }

    /// Keep what undoing an applied change needs, and say what an undo would do.
    fn keep_for_undo(&self, id: &str, ops: &[Op], before: Arc<Snapshot>, after: Arc<Snapshot>) -> UndoInfo {
        let plan = c4_ops::undo::plan(
            ops,
            c4_ops::undo::State { project: &before.project, agents: &before.agents },
            c4_ops::undo::State { project: &after.project, agents: &after.agents },
        );
        let mut bases = self.bases.lock().unwrap();
        bases.push(Basis { id: id.into(), before, after });
        if bases.len() > UNDO_DEPTH {
            bases.remove(0);
        }
        UndoInfo { changes: plan.ops.len(), not_undone: plan.not_undone, undone_by: None }
    }

    fn update(&self, app: &App, id: &str, f: impl FnOnce(&mut Approval)) -> Option<Approval> {
        let mut all = self.all.lock().unwrap();
        let a = all.iter_mut().find(|a| a.id == id)?;
        let was = a.status;
        f(a);
        let out = a.clone();
        drop(all);
        app.emit("approval", &out);
        if out.status != was {
            app.events.change(&out);
        }
        Some(out)
    }
}

/// Mask credential-like property values before a diff is shown or returned.
pub fn redact(mut d: Diff) -> Diff {
    for c in &mut d.changes {
        if let Change::PropertyChanged { property, from, to, .. } = c {
            if is_sensitive_property(property) {
                for v in [from, to] {
                    if v.as_deref().is_some_and(|s| !s.is_empty()) {
                        *v = Some(REDACTED.into());
                    }
                }
            }
        }
    }
    d
}

/// The source name for clicks in the window itself (those changes skip the card).
pub const UI_SOURCE: &str = "You (openComposer)";

fn ask_for(ops: &[Op]) -> Ask {
    // Show the package we're about to upload with the project addition.
    if ops.iter().any(|o| matches!(o, Op::AddDriverAgent { from_library: true, .. })) { Ask::EvenFromUi } else { Ask::Normal }
}

/// Propose ops on a Director, wait for a decision, apply, verify.
pub async fn propose(app: &Arc<App>, director: Option<&str>, ops: Vec<Op>, reason: Option<String>, source: &str) -> AppResult<Approval> {
    let ask = ask_for(&ops);
    propose_with(app, director, ops, reason, source, None, ask).await
}

/// [`propose`], but always shown as a card, even on an auto-apply Director: for a batch
/// worked out by openComposer (a scene import) rather than one the user or agent wrote out.
pub async fn propose_reviewed(app: &Arc<App>, director: Option<&str>, ops: Vec<Op>, reason: Option<String>, source: &str) -> AppResult<Approval> {
    propose_with(app, director, ops, reason, source, None, Ask::Always).await
}

/// [`propose`] for a later step of a plan the person already approved as a whole (the project
/// move): no card of its own, but every other check, the restore point and the verification run.
/// Only the project move calls it, and only with `parent`, the id of the move's own approved card
/// (the one that loaded the project on this Director, listing these steps). No tool reaches it.
pub(crate) async fn propose_preapproved(app: &Arc<App>, director: Option<&str>, parent: &str, ops: Vec<Op>, reason: Option<String>, source: &str) -> AppResult<Approval> {
    let saved = app.resolve_director(director)?;
    let p = app.approvals.get(parent);
    follow_up_allowed(p.as_ref().map(|a| (a.status, a.director_id.as_str(), a.ops.as_slice())), &saved.id).map_err(AppError::Other)?;
    propose_with(app, Some(&saved.id), ops, reason, source, None, Ask::Preapproved).await
}

/// Whether a follow-up may skip its card: its parent card was approved and applied, on the same
/// Director, and was a project move's (it loaded a project).
fn follow_up_allowed(parent: Option<(Status, &str, &[Op])>, director: &str) -> Result<(), String> {
    let Some((status, on, ops)) = parent else {
        return Err("a follow-up step needs the project move's approved card".into());
    };
    if status != Status::Applied {
        return Err("the project move's card wasn't approved and applied, so its follow-ups don't run".into());
    }
    if on != director {
        return Err("the project move's card was for another Director".into());
    }
    if !ops.iter().any(|o| matches!(o, Op::LoadProject { .. })) {
        return Err("that card isn't a project move's".into());
    }
    Ok(())
}

/// When a batch skips its card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ask {
    /// Card for an assistant on an Approve Director; none for the user's own clicks.
    Normal,
    /// Card on Approve and Auto, whoever asked (an undo, a driver swap, a scene import).
    Always,
    /// Card on Approve, whoever asked; none on Auto (Lua, see [`propose_command`]).
    EvenFromUi,
    /// No card: part of a plan approved on an earlier card ([`propose_preapproved`]).
    Preapproved,
}

/// Whether a batch applies without a card. Bypass never asks: nobody is watching it.
fn skips_card(mode: &AccessMode, from_ui: bool, ask: Ask) -> bool {
    match mode {
        AccessMode::Bypass => true,
        _ if ask == Ask::Preapproved => true,
        AccessMode::Auto => ask != Ask::Always,
        AccessMode::Approve | AccessMode::ReadOnly => from_ui && ask == Ask::Normal,
    }
}

/// Propose the undo of an applied change: the ops that take the project back, approved like
/// any change. What ops can't put back is listed; the restore point covers the rest.
pub async fn undo(app: &Arc<App>, id: &str, reason: Option<String>, source: &str) -> AppResult<Approval> {
    let a = app.approvals.get(id).ok_or_else(|| AppError::Other(format!("no change {id} in this session")))?;
    if a.status != Status::Applied {
        return Err(AppError::Other("only an applied change can be undone".into()));
    }
    if let Some(by) = a.undo.as_ref().and_then(|u| u.undone_by.clone()) {
        return Err(AppError::Other(format!("this change was already undone (by {by})")));
    }
    let basis = {
        let bases = app.approvals.bases.lock().unwrap();
        bases.iter().find(|b| b.id == id).map(|b| (b.before.clone(), b.after.clone()))
    };
    let restore = a.restore_point.as_deref().map(|r| format!(" Load its restore point instead: {r}")).unwrap_or_default();
    let Some((before, after)) = basis else {
        return Err(AppError::Other(format!("only the last {UNDO_DEPTH} changes made in this session can be undone.{restore}")));
    };
    let live = app.session(Some(&a.director_id)).await?.snapshot(true).await?;
    let plan = c4_ops::undo::plan_on(
        &a.ops,
        c4_ops::undo::State { project: &before.project, agents: &before.agents },
        c4_ops::undo::State { project: &after.project, agents: &after.agents },
        &live.agents,
    );
    if plan.ops.is_empty() {
        return Err(AppError::Other(format!("nothing in this change can be undone with changes ({}).{restore}", plan.not_undone.join("; "))));
    }
    let title = a.descriptions.first().cloned().unwrap_or_else(|| "a change".into());
    let mut why = format!("Undo “{title}”");
    if !plan.not_undone.is_empty() {
        why.push_str(&format!(". Not put back: {}", plan.not_undone.join("; ")));
    }
    if let Some(r) = reason {
        why = format!("{why}. {r}");
    }
    let r = propose_with(app, Some(&a.director_id), plan.ops, Some(why), source, Some((id, &after)), Ask::Always).await?;
    if r.status == Status::Applied {
        app.approvals.update(app, id, |a| {
            if let Some(u) = a.undo.as_mut() {
                u.undone_by = Some(r.id.clone());
            }
        });
    }
    Ok(r)
}

/// Show the card (or skip it, see [`skips_card`]) and wait for the answer: the approver's note
/// when approved, else the approval as it ended (declined or expired).
async fn decide(app: &Arc<App>, saved: &Site, approval: &Approval, source: &str, ask: Ask) -> Result<Option<String>, Approval> {
    let id = approval.id.clone();
    // The approval card needs the proposed text. Keep routine messages out of logs and OS notifications.
    let routine = matches!(approval.ops.as_slice(), [Op::SendCommand { command, .. }] if command.eq_ignore_ascii_case("SnapletCommand"));
    let summary = if routine { &["Change a routine setting".to_string()][..] } else { &approval.descriptions[..] };
    // The user's own UI actions apply straight away, as a trusted ("auto") Director does; an
    // agent's change waits for its approval card: the card is there to review what an agent
    // proposed, not what the user did themselves. See `Ask` for the batches that ask anyway.
    let (approved, note) = if skips_card(&saved.mode, source == UI_SOURCE, ask) {
        if saved.mode == AccessMode::Bypass {
            tracing::info!(target: "opencomposer::activity", director = %saved.name, %source, "bypass: applying without approval: {:?}", summary);
        }
        (true, None)
    } else {
        let (tx, rx) = oneshot::channel();
        app.approvals.waiters.lock().unwrap().insert(id.clone(), tx);
        app.emit("approval", approval);
        app.emit("attention", serde_json::json!({ "kind": "approval", "id": id, "title": summary.first() }));
        match tokio::time::timeout(DECISION_TIMEOUT, rx).await {
            Ok(Ok(d)) => d,
            _ => {
                app.approvals.waiters.lock().unwrap().remove(&id);
                let a = app.approvals.update(app, &id, |a| {
                    a.status = Status::Expired;
                    a.decided = Some(Utc::now());
                });
                return Err(a.unwrap_or_else(|| approval.clone()));
            }
        }
    };
    if !approved {
        let a = app.approvals.update(app, &id, |a| {
            a.status = Status::Denied;
            a.decided = Some(Utc::now());
            a.note = note;
        });
        return Err(a.unwrap_or_else(|| approval.clone()));
    }
    app.approvals.update(app, &id, |a| {
        a.status = Status::Applying;
        a.decided = Some(Utc::now());
        a.note = note.clone();
    });
    Ok(note)
}

/// A command to equipment that is approved like a change on an Approve Director (Lua: it can do
/// anything in the driver), but kept light: the project isn't re-read, checked, diffed or
/// verified before or after, and no restore point is taken, since a command changes no project
/// data. Its result is the driver's reply (and what it prints). The card is shown on Approve
/// whoever asks; Auto and Bypass send it at once.
pub async fn propose_command(app: &Arc<App>, director: Option<&str>, op: Op, reason: Option<String>, source: &str) -> AppResult<Approval> {
    let saved = app.resolve_director(director)?;
    let session = app.session(Some(&saved.id)).await?;
    let sent = op.clone();
    propose_run(app, Some(&saved.id), op, reason, source, || async move { sent.apply(&session.director, None).await.map_err(|e| e.to_string()) }).await
}

/// [`propose_command`] for something the app runs itself rather than sends to Director (a
/// shell command on the controller): same card rules, and `run` does the work once approved.
pub async fn propose_run<F, Fut>(app: &Arc<App>, director: Option<&str>, op: Op, reason: Option<String>, source: &str, run: F) -> AppResult<Approval>
where
    F: FnOnce() -> Fut,
    Fut: std::future::Future<Output = Result<Applied, String>>,
{
    Box::pin(run_after_card(app, director, op, reason, source, run, Ask::EvenFromUi)).await
}

/// [`propose_run`] for a run the window has already asked the user to confirm (running
/// programming now): no second card for the user's own click; an assistant still gets one on
/// an Approve Director.
pub async fn propose_confirmed_run<F, Fut>(app: &Arc<App>, director: Option<&str>, op: Op, reason: Option<String>, source: &str, run: F) -> AppResult<Approval>
where
    F: FnOnce() -> Fut,
    Fut: std::future::Future<Output = Result<Applied, String>>,
{
    Box::pin(run_after_card(app, director, op, reason, source, run, Ask::Normal)).await
}

// Boxed by both callers: inline, the extra layer made every shell and file arm's future bigger,
// and a Windows debug test thread ran out of stack (#120).
async fn run_after_card<F, Fut>(app: &Arc<App>, director: Option<&str>, op: Op, reason: Option<String>, source: &str, run: F, ask: Ask) -> AppResult<Approval>
where
    F: FnOnce() -> Fut,
    Fut: std::future::Future<Output = Result<Applied, String>>,
{
    if op.changes_project() {
        return Err(AppError::Other("only commands to equipment can skip the project check".into()));
    }
    let saved = app.resolve_director(director)?;
    app.ensure_writable(&saved)?;
    // A reboot must still be available if Director cannot serve the project.
    // These actions name only the site, never a device in the project.
    let maintenance = matches!(&op, Op::ControllerAction { .. });
    let (project, description) = if maintenance {
        (saved.name.clone(), op.describe(&Default::default(), &Default::default()))
    } else {
        let session = app.session(Some(&saved.id)).await?;
        let held = session.snapshot(false).await?;
        (held.project.name.clone(), op.describe(&held.project, &held.agents))
    };
    let approval = Approval {
        id: uuid::Uuid::new_v4().to_string(),
        created: Utc::now(),
        decided: None,
        director_id: saved.id.clone(),
        director_name: saved.name.clone(),
        project,
        source: source.into(),
        reason,
        descriptions: vec![description],
        ops: vec![op.clone()],
        diff: Diff::default(),
        status: Status::Pending,
        note: None,
        error: None,
        applied: vec![],
        restore_point: None,
        verification: None,
        undo: None,
        undo_of: None,
        drivers: vec![],
        files: vec![],
    };
    app.approvals.all.lock().unwrap().push(approval.clone());
    if let Err(done) = decide(app, &saved, &approval, source, if maintenance { Ask::Normal } else { ask }).await {
        return Ok(done);
    }
    let result = run().await;
    let a = app.approvals.update(app, &approval.id, |a| match result {
        Ok(r) => {
            a.status = Status::Applied;
            a.applied = vec![r];
        }
        Err(e) => {
            a.status = Status::Failed;
            a.error = Some(e);
        }
    });
    Ok(a.unwrap_or(approval))
}

async fn propose_with(
    app: &Arc<App>,
    director: Option<&str>,
    mut ops: Vec<Op>,
    reason: Option<String>,
    source: &str,
    undo: Option<(&str, &Snapshot)>,
    ask: Ask,
) -> AppResult<Approval> {
    if ops.is_empty() {
        return Err(AppError::Other("no changes were given".into()));
    }
    if let Some(what) = ops.iter().find_map(Op::not_captured) {
        return Err(AppError::Other(format!(
            "openComposer can't send this yet: {what} hasn't been captured from Composer, so nothing was sent. Make this change in Composer for now."
        )));
    }
    let saved = app.resolve_director(director)?;
    app.ensure_writable(&saved)?;
    let session = app.session(Some(&saved.id)).await?;
    let _turn = session.write_lock.lock().await;

    let before = session.snapshot(true).await?;
    let agent_files = crate::driver_agents::prepare(app, &session, &before, undo.map(|(_, after)| after), &mut ops).await?;
    let catalog = with_runtime_connections(&session, &ops, session.catalog(false).await?).await;
    // Ask only owners whose event the catalog doesn't already name.
    let owners: Vec<u32> = ops
        .iter()
        .filter_map(code_event)
        .filter(|(device, event)| !catalog.devices.get(*device).is_some_and(|d| d.events.contains_key(*event)))
        .map(|(device, _)| *device)
        .collect();
    let catalog = session.with_live_events(catalog, &before.project, owners).await;
    // What the changes are checked and predicted against: the snapshot plus the variables the
    // devices they program on created while running, which the project file leaves out. The
    // before and predicted projects both have them, so they don't show in the diff.
    let base = with_runtime_variables(&session, &ops, &before.project, &before.project).await;
    // Programming lines get their text and variable types from the project and drivers.
    let n = ops.len();
    for (i, op) in ops.iter_mut().enumerate() {
        c4_ops::program::complete(op, &base, &catalog)
            .map_err(|e| AppError::Other(if n > 1 { format!("change {} of {n}: {e}", i + 1) } else { e }))?;
    }
    check_connections(&ops, &catalog, &base)?;
    check_properties(&ops, &catalog, &base)?;
    check_actions(&ops, &catalog, &base)?;
    check_code(&ops, &catalog, &base)?;
    c4_ops::check_new_variable_refs(&ops, &base).map_err(AppError::Other)?;
    c4_ops::check_new_line_refs(&ops, &base).map_err(AppError::Other)?;
    check_drivers(app, &session, &ops).await?;
    check_keypads(&session, &ops, &base).await?;
    crate::agent_views::check_live(&session.director, &base, &ops).await.map_err(AppError::Other)?;
    crate::navigators::resolve_button_menus(&session.director, &mut ops).await.map_err(AppError::Other)?;
    let names = catalog.names();
    let mut predicted = base.clone();
    let mut predicted_agents = before.agents.clone();
    let mut descriptions = Vec::new();
    // The id each new lighting scene is predicted to get, so later changes to it in the same
    // batch can be pointed at the id the agent really gives it.
    let mut new_scenes: Vec<Option<u32>> = Vec::new();
    let mut new_items = CreatedItems::default();
    for (i, op) in ops.iter_mut().enumerate() {
        // Against the project as the earlier changes leave it, as they will be applied.
        op.prepare(&predicted, &predicted_agents);
        descriptions.push(op.describe(&predicted, &predicted_agents));
        let free = match op {
            Op::AddLightingScene { agent, .. } => Some(c4_ops::undo::free_scene_id(&predicted_agents, *agent)),
            _ => None,
        };
        new_scenes.push(free);
        new_items.predict(op, &mut predicted, &mut predicted_agents)
            .map_err(|e| AppError::Other(format!("change {} of {n} can't be applied: {e}", i + 1)))?;
    }
    let predicted_diff = redact(diff(&base, &predicted, &before.agents, &predicted_agents, &names, DiffOptions { runtime: true }));
    // An undo puts things back as they were before the change; anything edited since then is
    // overwritten (or, for an added device, removed with what was wired to it). Say which.
    let mut reason = reason;
    if let Some((_, after)) = undo {
        let since = diff(&after.project, &before.project, &after.agents, &before.agents, &names, DiffOptions::default());
        let clash = conflicts(&since, &predicted_diff);
        if !clash.is_empty() {
            let warn = format!(
                "Changed since that change, and this undo touches it too: {}. Check the diff: undoing puts these back",
                clash.join(", ")
            );
            reason = Some(match reason {
                Some(r) => format!("{r}. {warn}"),
                None => warn,
            });
        }
    }

    let id = uuid::Uuid::new_v4().to_string();
    let approval = Approval {
        id: id.clone(),
        created: Utc::now(),
        decided: None,
        director_id: saved.id.clone(),
        director_name: saved.name.clone(),
        project: before.project.name.clone(),
        source: source.into(),
        reason,
        ops: ops.clone(),
        descriptions,
        diff: predicted_diff.clone(),
        status: Status::Pending,
        note: None,
        error: None,
        applied: vec![],
        restore_point: None,
        verification: None,
        undo: None,
        undo_of: undo.map(|(id, _)| id.to_owned()),
        drivers: driver_files(app, &session, &ops, &before.project).await,
        files: crate::files::previews(app, &saved, &ops).await,
    };
    app.approvals.all.lock().unwrap().push(approval.clone());

    let note = match decide(app, &saved, &approval, source, ask).await {
        Ok(note) => note,
        Err(done) => return Ok(done),
    };
    app.approvals.update(app, &id, |a| {
        a.status = Status::Applying;
        a.decided = Some(Utc::now());
        a.note = note.clone();
    });

    let (applied, error, ops) = apply_all(app, &session, ops, &new_scenes, &mut new_items, &agent_files).await;
    let ok = error.is_none();
    // The last agent add just fetched the complete project and refreshed the session.
    let verified_tail = ok && matches!(ops.last(), Some(Op::AddDriverAgent { .. }));
    if !applied.is_empty() || ok {
        if !verified_tail {
            session.invalidate().await;
        }
        // Show the applied project right away. The restore point and the verification below are
        // bookkeeping; holding the view until they finish is what makes every edit feel laggy.
        app.emit("project-changed", serde_json::json!({ "director": saved.id }));
    }
    // Save the restore point off the critical path. It captures the pre-change snapshot we still
    // hold, so writing it after applying is fine — only a command or Action leaves nothing to put
    // back. The card's restore-point link fills in once the write lands.
    // A partial write still needs a way back, including an agent added before a failed readback.
    if ops.iter().take(applied.len()).any(Op::changes_project) {
        let (app2, saved2, before2, id2) = (app.clone(), saved.clone(), before.clone(), id.clone());
        let version = session.director.info.version.clone();
        tokio::task::spawn_blocking(move || match backups::save_snapshot(&app2, &saved2, &version, &before2, "before change") {
            Ok(p) => { app2.approvals.update(&app2, &id2, |a| a.restore_point = Some(p.display().to_string())); }
            Err(e) => tracing::warn!("restore point not saved: {e}"),
        });
    }
    let mut undo = None;
    let verification = match session.snapshot(!verified_tail).await {
        Ok(after) => {
            let names = session.names().await.unwrap_or(names);
            // Compare like with like: the prediction named the live variables of the devices
            // these changes program on, so name them in the project as it is now too.
            let now = with_runtime_variables(&session, &ops, &after.project, &before.project).await;
            let actual = redact(diff(&base, &now, &before.agents, &after.agents, &names, DiffOptions::default()));
            if ok {
                undo = Some(app.approvals.keep_for_undo(&id, &ops, before.clone(), after));
            }
            Some(verify(new_items.for_verification(predicted_diff), actual))
        }
        Err(e) => {
            tracing::warn!("could not re-read project after applying: {e}");
            None
        }
    };
    let a = app.approvals.update(app, &id, |a| {
        a.status = if ok { Status::Applied } else { Status::Failed };
        a.error = error;
        a.applied = applied;
        // restore_point is filled in by the background task above once its write lands.
        a.verification = verification;
        a.undo = undo;
        a.ops = ops;
    });
    Ok(a.unwrap_or(approval))
}

/// Read each installed or updated driver file, and ask the controller which version it has.
async fn driver_files(app: &Arc<App>, session: &Session, ops: &[Op], p: &c4_project::Project) -> Vec<DriverFile> {
    let files: Vec<(&str, &str, &[u8])> = ops
        .iter()
        .filter_map(|o| match o {
            Op::InstallDriver { filename, source, bytes } | Op::UpdateDriver { filename, source, bytes, .. } => {
                Some((filename.as_str(), source.as_str(), bytes.as_slice()))
            }
            _ => None,
        })
        .collect();
    if files.is_empty() {
        return vec![];
    }
    let broker = app.broker(session).await.ok();
    let mut out = Vec::new();
    for (filename, source, bytes) in files {
        let meta = c4_drivers::LocalDriver::read(filename, bytes);
        let (installed, installed_version) = match &broker {
            Some(b) => match b.driver_info(filename).await {
                Ok(Some(v)) => (Some(true), v.get("version").and_then(|x| x.as_i64().or_else(|| x.as_str()?.parse().ok()))),
                Ok(None) => (Some(false), None),
                Err(_) => (None, None),
            },
            None => (None, None),
        };
        let in_use = p.devices_running(filename).count();
        let some = |s: &str| (!s.is_empty()).then(|| s.to_string());
        out.push(DriverFile {
            filename: filename.into(),
            name: meta.as_ref().and_then(|m| some(&m.name)),
            manufacturer: meta.as_ref().and_then(|m| some(&m.manufacturer)),
            model: meta.as_ref().and_then(|m| some(&m.model)),
            version: meta.as_ref().and_then(|m| m.version),
            control_method: meta.as_ref().and_then(|m| some(&m.control_method)),
            kb: (bytes.len() as u64).div_ceil(1024),
            source: source.into(),
            installed,
            installed_version,
            in_use,
        });
    }
    out
}

/// Plans and migrations can pair a file with a room addition without going through add_driver.
fn room_driver_files(ops: &[Op]) -> AppResult<BTreeSet<&str>> {
    let mut wanted: BTreeSet<_> = ops
        .iter()
        .filter_map(|o| match o {
            Op::AddDevice { driver, .. } => Some(driver.as_str()),
            _ => None,
        })
        .collect();
    for op in ops {
        if let Op::InstallDriver { filename, bytes, .. } = op
            && wanted.iter().any(|d| d.eq_ignore_ascii_case(filename))
        {
            if c4_drivers::LocalDriver::read(filename, bytes).is_some_and(|d| d.is_agent) {
                return Err(crate::driver_agents::in_room(filename));
            }
            wanted.retain(|d| !d.eq_ignore_ascii_case(filename));
        }
    }
    Ok(wanted)
}

/// Check room driver types and availability before proposing a change.
async fn check_drivers(app: &Arc<App>, session: &Session, ops: &[Op]) -> AppResult<()> {
    let wanted = room_driver_files(ops)?;
    let removing: Vec<&str> = ops
        .iter()
        .filter_map(|o| match o {
            Op::RemoveDriverFile { filename } => Some(filename.as_str()),
            _ => None,
        })
        .collect();
    if wanted.is_empty() && removing.is_empty() {
        return Ok(());
    }
    if let Some(d) = removing.iter().find(|d| !c4_ops::is_driver_file_name(d)) {
        return Err(AppError::Other(c4_ops::OpError::BadDriverFile(d.to_string()).to_string()));
    }
    // Older Directors without the web API can still add a room driver. Once
    // connected, an unreadable reply cannot establish the file's presence or type.
    let Ok(broker) = app.broker(session).await else { return Ok(()) };
    for d in removing {
        if broker.driver_info(d).await.map_err(|e| AppError::Other(e.to_string()))?.is_none() {
            return Err(AppError::Other(format!("{d} isn't on this controller (controller_drivers lists the files it has)")));
        }
    }
    for d in wanted {
        match broker.driver_info(d).await.map_err(|e| AppError::Other(e.to_string()))? {
            Some(info) if info["isAgent"] == true => return Err(crate::driver_agents::in_room(d)),
            None => return Err(AppError::Other(format!(
                "{d} isn't on this controller yet; install it first with install_driver \
                 (from a file on this computer, a backup that contains it, or another Director)"
            ))),
            _ => {}
        }
    }
    Ok(())
}

/// A keypad's buttons live on its proxy, not in the project, so each button change is checked,
/// in order, against what the keypad reports now: a button that isn't there or one that would
/// overlap another is refused before the keypad gets a command it would mishandle.
async fn check_keypads(session: &Session, ops: &[Op], p: &c4_project::Project) -> AppResult<()> {
    let n = ops.len();
    let mut keypads: HashMap<u32, Vec<c4_ops::keypad::KeypadButton>> = HashMap::new();
    for (i, op) in ops.iter().enumerate() {
        let Op::KeypadButton { keypad, change } = op else { continue };
        if !keypads.contains_key(keypad) {
            let reply = session.director.agent_read(*keypad, "GET_PROPERTIES", &[]).await?;
            let buttons = c4_ops::keypad::parse_buttons(&reply).ok_or_else(|| {
                AppError::Other(format!(
                    "“{}” reports no keypad buttons; give the keypad's proxy (get_item on the keypad → children)",
                    p.name_of(*keypad)
                ))
            })?;
            keypads.insert(*keypad, buttons);
        }
        let buttons = keypads.get_mut(keypad).expect("read above");
        change.apply(buttons).map_err(|e| AppError::Other(if n > 1 { format!("change {} of {n}: {e}", i + 1) } else { e }))?;
    }
    Ok(())
}

/// Whether the controller has stopped listing a driver file it was just told to delete. Its
/// list can lag the DELETE by a moment (seen on a controller: a file still listed right after
/// the DELETE was gone on the next read), so look a few times before calling it still there.
async fn gone_from_store(b: &c4_webapi::Broker, filename: &str) -> Result<bool, c4_webapi::BrokerError> {
    for _ in 0..10 {
        if b.driver_info(filename).await?.is_none() {
            return Ok(true);
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    Ok(false)
}

/// Property values are checked against the driver's declared schema, as Composer's
/// property grid would restrict them.
fn check_properties(ops: &[Op], cat: &c4_project::catalog::Catalog, p: &c4_project::Project) -> AppResult<()> {
    for op in ops {
        let Op::SetProperty { device, name, value } = op else { continue };
        let who = p.name_of(*device);
        let Some(def) = cat.devices.get(device).and_then(|d| d.properties.iter().find(|x| x.name == *name)) else {
            return Err(AppError::Other(format!("“{who}” has no property “{name}” (get_item lists its properties)")));
        };
        if def.readonly {
            return Err(AppError::Other(format!("“{who}” property “{name}” is read-only; the driver sets it")));
        }
        // A DEVICE_SELECTOR's `items` are the c4i/c4z filters for the devices it offers; its
        // value is the chosen device ids, comma-separated (empty clears it).
        if def.prop_type.contains("DEVICE_SELECTOR") {
            for part in value.split(',').map(str::trim).filter(|x| !x.is_empty()) {
                if part.parse::<u32>().ok().and_then(|id| p.item(id)).is_none() {
                    return Err(AppError::Other(format!(
                        "“{name}” takes device ids, comma-separated; {part} is not a device in this project"
                    )));
                }
            }
            continue;
        }
        // A LIST property's `items` are only what driver.xml declared; the driver can replace the
        // choices at runtime (`C4:UpdatePropertyList`), so a value outside that static list may be
        // perfectly valid. Director is the authority when the change is applied, so don't refuse a
        // LIST value here — only enforce a genuinely fixed list for other item-bearing types.
        if !def.prop_type.contains("LIST") && !def.items.is_empty() && !def.items.iter().any(|i| i == value) {
            return Err(AppError::Other(format!("“{name}” must be one of: {}", def.items.join(", "))));
        }
        if def.prop_type.contains("INTEGER") || def.prop_type.contains("FLOAT") {
            let v: f64 = value.parse().map_err(|_| AppError::Other(format!("“{name}” needs a number")))?;
            let bound = |b: &Option<String>| b.as_deref().and_then(|x| x.parse::<f64>().ok());
            if bound(&def.minimum).is_some_and(|m| v < m) || bound(&def.maximum).is_some_and(|m| v > m) {
                return Err(AppError::Other(format!(
                    "“{name}” must be between {} and {}",
                    def.minimum.clone().unwrap_or_default(),
                    def.maximum.clone().unwrap_or_default()
                )));
            }
        }
    }
    Ok(())
}

fn code_event(op: &Op) -> Option<(&u32, &u32)> {
    match op {
        Op::AddCode { device, event, .. }
        | Op::AddConditional { device, event, .. }
        | Op::AddElse { device, event, .. }
        | Op::AddControl { device, event, .. }
        | Op::AddVariableCommand { device, event, .. }
        | Op::EditCode { device, event, .. }
        | Op::CopyCode { device, event, .. }
        | Op::AddConditionPart { device, event, .. }
        | Op::RemoveConditionPart { device, event, .. } => Some((device, event)),
        _ => None,
    }
}

/// Programming lines must hang off an event the device declares and send a command the
/// target declares (when it declares any — proxies' built-in commands aren't listed).
fn check_code(ops: &[Op], cat: &c4_project::catalog::Catalog, p: &c4_project::Project) -> AppResult<()> {
    for op in ops {
        let Some((device, event)) = code_event(op) else { continue };
        if let Some(d) = cat.devices.get(device) {
            // A table-filled list (a lock proxy's) was measured on one OS only: don't refuse past it.
            if !d.events.is_empty() && !d.events_partial && !d.events.contains_key(event) {
                if ops.iter().any(|o| matches!(o, Op::AddTimer { agent, .. } if agent == device)) {
                    return Err(AppError::Other(format!("“{}” has no event {event} yet: add the timer first, then program it in a later change", p.name_of(*device))));
                }
                if ops.iter().any(|o| matches!(o, Op::AddMacro { agent, .. } if agent == device)) {
                    return Err(AppError::Other(format!("“{}” has no macro {event} yet: add the macro first, then add its steps in a later change", p.name_of(*device))));
                }
                let have: Vec<String> = d.events.iter().map(|(id, n)| format!("{id} {n}")).collect();
                return Err(AppError::Other(format!(
                    "“{}” has no event {event}; its events are: {}",
                    p.name_of(*device),
                    have.join(", ")
                )));
            }
        }
        let (Op::AddCode { target, command, .. } | Op::EditCode { line: c4_ops::program::LineSpec::AddCode { target, command, .. }, .. }) = op else { continue };
        if let Some(t) = cat.devices.get(target) {
            if !t.commands.is_empty() && !t.commands.iter().any(|c| c.name == *command) {
                let have: Vec<&str> = t.commands.iter().map(|c| c.name.as_str()).collect();
                return Err(AppError::Other(format!(
                    "“{}” has no command “{command}”; its commands are: {}",
                    p.name_of(*target),
                    have.join(", ")
                )));
            }
        }
    }
    Ok(())
}

fn check_actions(ops: &[Op], cat: &c4_project::catalog::Catalog, p: &c4_project::Project) -> AppResult<()> {
    for op in ops {
        let Op::RunAction { device, command } = op else { continue };
        let actions = cat.devices.get(device).map(|d| &d.actions);
        if !actions.is_some_and(|a| a.iter().any(|(_, c)| c == command)) {
            let have: Vec<String> = actions.into_iter().flatten().map(|(n, c)| format!("{n} ({c})")).collect();
            return Err(AppError::Other(format!(
                "“{}” has no action “{command}”{}",
                p.name_of(*device),
                if have.is_empty() { String::new() } else { format!("; its actions are: {}", have.join(", ")) }
            )));
        }
    }
    Ok(())
}

/// The project with the live variables of every device the changes test or set a variable
/// on. A device Director can't list keeps what the project file has, and `complete` then says
/// which variable it lacks. The lines changed are looked up in `lines_in`, the project before,
/// so the project after reads the same devices even when the change moved a line off one.
async fn with_runtime_variables(session: &Session, ops: &[Op], p: &c4_project::Project, lines_in: &c4_project::Project) -> c4_project::Project {
    let mut devices: Vec<u32> = ops.iter().flat_map(c4_ops::program::variable_devices).collect();
    // A line being removed, moved or switched on or off is described by its text, which can
    // name such variables too.
    for op in ops {
        let (Op::RemoveCode { device, event, id, .. }
        | Op::MoveCode { device, event, id, .. }
        | Op::SetCodeEnabled { device, event, id, .. }
        | Op::EditCode { device, event, id, .. }
        | Op::AddConditionPart { device, event, id, .. }
        | Op::RemoveConditionPart { device, event, id, .. }) = op
        else {
            continue;
        };
        let code = lines_in.programming.get(&c4_project::event_key(*device, *event));
        // An AND/OR part is described with the If it belongs to.
        let line = code.and_then(|c| c4_ops::program::find(c, *id).or_else(|| c4_ops::program::find_part(c, *id).map(|(owner, _)| owner)));
        if let Some(line) = line {
            devices.extend(c4_ops::program::variable_devices_in(std::slice::from_ref(line)));
        }
    }
    // Copied lines name the same variables as the ones they copy.
    for op in ops {
        let Op::CopyCode { from_device, from_event, ids, .. } = op else { continue };
        if let Some(code) = lines_in.programming.get(&c4_project::event_key(*from_device, *from_event)) {
            devices.extend(c4_ops::program::variable_devices_in(&c4_ops::program::copy_lines(code, ids).unwrap_or_default()));
        }
    }
    devices.sort_unstable();
    devices.dedup();
    let mut base = p.clone();
    for d in devices {
        if let Ok(live) = session.director.live_variables(d).await {
            base.add_runtime_variables(live);
        }
    }
    base
}

/// A connection a driver adds at runtime isn't in its driver file, so the catalog lacks it.
/// For each device a new connection names a connection the catalog doesn't have, read what
/// Director has for it now, so [`check_connections`] sees the same connections Composer does.
async fn with_runtime_connections(session: &Session, ops: &[Op], catalog: Arc<c4_project::catalog::Catalog>) -> Arc<c4_project::catalog::Catalog> {
    let declared = |dev: u32, binding: u32| catalog.devices.get(&dev).is_some_and(|d| d.connections.iter().any(|c| c.id == binding));
    let mut missing: Vec<u32> = ops
        .iter()
        .filter_map(|op| match op {
            Op::AddConnection { consumer_device, consumer_binding, provider_device, provider_binding, .. } => Some([
                (*consumer_device, *consumer_binding),
                (*provider_device, *provider_binding),
            ]),
            _ => None,
        })
        .flatten()
        .filter(|(dev, binding)| !declared(*dev, *binding))
        .map(|(dev, _)| dev)
        .collect();
    missing.sort_unstable();
    missing.dedup();
    if missing.is_empty() {
        return catalog;
    }
    let mut merged = (*catalog).clone();
    for dev in missing {
        // A device Director can't list keeps the catalog's connections; check_connections then
        // says which connection it lacks.
        if let Ok(live) = session.director.live_connections(dev).await {
            merged.add_runtime_connections(dev, live);
        }
    }
    Arc::new(merged)
}

/// Director accepts `AddBinding` for connections that don't exist (and silently does
/// nothing), so check both ends against the drivers' declared connections first.
fn check_connections(ops: &[Op], cat: &c4_project::catalog::Catalog, p: &c4_project::Project) -> AppResult<()> {
    let declared = |dev: u32, binding: u32| cat.devices.get(&dev).and_then(|d| d.connections.iter().find(|c| c.id == binding));
    for op in ops {
        let Op::AddConnection { consumer_device, consumer_binding, provider_device, provider_binding, class, .. } = op else {
            continue;
        };
        for (dev, binding, want_consumer, role) in [
            (*consumer_device, *consumer_binding, true, "input"),
            (*provider_device, *provider_binding, false, "output"),
        ] {
            let Some(c) = declared(dev, binding) else {
                return Err(AppError::Other(format!(
                    "“{}” (#{dev}) has no connection #{binding}",
                    p.name_of(dev)
                )));
            };
            if c.consumer != want_consumer {
                return Err(AppError::Other(format!("“{}” connection “{}” is not an {role}", p.name_of(dev), c.name)));
            }
            if !c.classes.iter().any(|k| k.eq_ignore_ascii_case(class)) {
                return Err(AppError::Other(format!(
                    "“{}” connection “{}” doesn't carry {class} (it carries {})",
                    p.name_of(dev),
                    c.name,
                    c.classes.join(", ")
                )));
            }
            if let Some(proxy) = crate::views::proxy_connection_owner(p, cat, dev, c, class) {
                return Err(AppError::Other(format!(
                    "“{}” (#{dev}) has no {class} connection #{binding}: it belongs to its proxy #{proxy} “{}”",
                    p.name_of(dev),
                    p.name_of(proxy)
                )));
            }
        }
    }
    Ok(())
}

/// Director also allocates IDs for proxies. Keep one mapping for the outgoing
/// changes and their verification, preserving the original approval preview.
#[derive(Default)]
struct CreatedItems {
    predicted: Vec<Option<u32>>,
    last_device: Option<u32>,
    confirmed: HashMap<u32, u32>,
}

impl CreatedItems {
    fn predict(&mut self, op: &mut Op, p: &mut c4_project::Project, agents: &mut c4_ops::agents::AgentState) -> Result<(), String> {
        // A zero identify target means the most recent AddDevice, even if a room
        // or agent has been created since. Refuse an orphan before any write.
        if let Op::AddNetworkBinding { device, .. } = op && *device == 0 {
            *device = self.last_device.ok_or("identify needs a device added earlier in the same change")?;
        }
        op.predict(p, agents).map_err(|e| e.to_string())?;
        let id = op.creates_item().then_some(p.next_item_id);
        if matches!(op, Op::AddDevice { .. }) {
            self.last_device = id;
        }
        self.predicted.push(id);
        Ok(())
    }

    fn record(&mut self, at: usize, applied: &Applied) {
        if let (Some(predicted), Some(&real)) = (self.predicted[at], applied.created.first()) {
            self.confirmed.insert(predicted, real);
        }
    }

    fn retarget(&self, op: &mut Op) -> Result<(), String> {
        if let Op::AddNetworkBinding { device, .. } = op
            && !self.confirmed.contains_key(device) && self.predicted.contains(&Some(*device))
        {
            return Err("Director did not return the new device ID. Check the project before identifying it.".into());
        }
        op.retarget_items(&self.confirmed);
        Ok(())
    }

    fn for_verification(&self, mut diff: Diff) -> Diff {
        for change in &mut diff.changes {
            if let Change::ProgrammingChanged { owner, .. } = change
                && let Some(&real) = self.confirmed.get(&owner.id)
            {
                owner.id = real;
            }
        }
        diff
    }
}

/// Apply the ops in order. Returns the ops as sent (a new scene's id corrected to the agent's).
async fn apply_all(
    app: &Arc<App>, session: &Session, mut ops: Vec<Op>, new_scenes: &[Option<u32>], new_items: &mut CreatedItems,
    agent_files: &crate::driver_agents::AgentFiles,
) -> (Vec<Applied>, Option<String>, Vec<Op>) {
    let catalog = if ops.iter().any(|o| matches!(o, Op::AddRoom { .. } | Op::AddLocation { .. })) {
        session.catalog(false).await.ok()
    } else {
        None
    };
    let mut applied = Vec::new();
    // Secondary-only batches cannot change project bindings. Refresh once after
    // approval, then check each endpoint's identity and role immediately before reboot.
    if ops.iter().any(|op| matches!(op, Op::RebootSecondary { .. })) {
        if !ops.iter().all(|op| matches!(op, Op::RebootSecondary { .. })) {
            return (applied, Some("Submit secondary reboots separately from other changes.".into()), ops);
        }
        if let Err(e) = session.snapshot(true).await {
            return (applied, Some(e.to_string()), ops);
        }
    }
    let total = ops.len();
    // Ops already pointed at a real scene id, so a later new scene's prediction can't catch them.
    let mut retargeted = vec![false; total];
    // Driver files uploaded and waiting for the agent call that applies them together.
    let mut pending_updates: Vec<(String, bool)> = Vec::new();
    // Files in the current run of updates that couldn't be uploaded, with why.
    let mut failed_uploads: Vec<(String, String)> = Vec::new();
    for i in 0..total {
        if let Err(e) = new_items.retarget(&mut ops[i]) {
            return (applied, Some(e), ops);
        }
        // The scenes before a new one is added, so its id is the one that wasn't there.
        let scenes_before = match (&ops[i], new_scenes.get(i)) {
            (Op::AddLightingScene { agent, .. }, Some(Some(_))) => scene_list(session, *agent).await,
            _ => None,
        };
        let op = &ops[i];
        if let Err(e) = crate::driver_agents::before_apply(app, session, &ops, i, agent_files).await {
            return (applied, Some(e.to_string()), ops);
        }
        // A channel change as sent, with the id Director gave it or what it was, for undo.
        let mut filled: Option<Op> = None;
        let result = match op {
            Op::RepairNetworkBinding { device, binding, address, search_type, detected, .. } => async {
                let snap = session.snapshot(true).await.map_err(|e| e.to_string())?;
                let seen = session.director.physical_devices().await.map_err(|e| e.to_string())?;
                let proposed = serde_json::json!(op);
                if !crate::actions::project_findings(&snap.project, &seen).iter().any(|r| r["repair"] == proposed) {
                    return Err("Discovery or binding changed. Refresh Network and review the addresses.".to_string());
                }
                let write = Op::AddNetworkBinding { device: *device, binding: *binding, address_type: 1, address: address.clone(), search_type: search_type.clone() };
                let result = write.apply(&session.director, None).await.map_err(|e| e.to_string())?;
                let now = session.snapshot(true).await.map_err(|e| e.to_string())?;
                if !now.project.network_bindings.iter().any(|b| b.device == *device && b.binding == *binding && b.uuid.eq_ignore_ascii_case(address) && b.address == *detected) {
                    return Err("Refresh sent, but Director has not confirmed the new address. Check Network before retrying.".into());
                }
                Ok(result)
            }.await,
            Op::MediaChannel { device, change } => {
                let mut change = change.clone();
                let r = session.director.channel_change(*device, &mut change).await.map_err(|e| e.to_string());
                filled = Some(Op::MediaChannel { device: *device, change });
                r
            }
            Op::InstallDriver { filename, bytes, .. } => match app.broker(session).await {
                Ok(b) => b
                    .install_driver(filename, bytes.clone())
                    .await
                    .map(|_| Applied { created: vec![], notes: vec![format!("installed {filename}")] })
                    .map_err(|e| e.to_string()),
                Err(e) => Err(e.to_string()),
            },
            Op::RemoveDriverFile { filename } => match app.broker(session).await {
                Ok(b) => match b.delete_driver(filename).await {
                    // Read it back: only a file the controller no longer lists counts as deleted.
                    Ok(()) => match gone_from_store(&b, filename).await {
                        Ok(true) => Ok(Applied { created: vec![], notes: vec![format!("deleted {filename}")] }),
                        Ok(false) => Err(format!("the controller accepted deleting {filename} but still lists it 5 seconds later")),
                        Err(e) => Err(format!("{filename} was deleted, but reading the driver list back failed: {e}")),
                    },
                    Err(e) => Err(format!("{filename} couldn't be deleted, nothing changed: {e}")),
                },
                Err(e) => Err(e.to_string()),
            },
            Op::AddWallpaper { name, bytes } => match app.broker(session).await {
                Ok(b) => match b.put_wallpaper(name, bytes.clone()).await {
                    // Read it back: only an image the controller lists counts as added.
                    Ok(()) => match b.wallpapers("custom").await {
                        Ok(names) if names.iter().any(|n| n == name) => Ok(Applied { created: vec![], notes: vec![format!("added wallpaper {name}")] }),
                        Ok(_) => Err(format!("the controller accepted wallpaper {name} but doesn't list it")),
                        Err(e) => Err(format!("{name} was uploaded, but reading the wallpapers back failed: {e}")),
                    },
                    Err(e) => Err(format!("{name} couldn't be uploaded, nothing changed: {e}")),
                },
                Err(e) => Err(e.to_string()),
            },
            Op::RemoveWallpaper { name } => match app.broker(session).await {
                Ok(b) => match b.delete_wallpaper(name).await {
                    Ok(()) => Ok(Applied { created: vec![], notes: vec![format!("deleted wallpaper {name}")] }),
                    Err(e) => Err(format!("{name} couldn't be deleted, nothing changed: {e}")),
                },
                Err(e) => Err(e.to_string()),
            },
            Op::ResetZigbeeCounters { server } => match app.broker(session).await {
                Ok(b) => b
                    .reset_zigbee_counters(*server)
                    .await
                    .map(|_| Applied { created: vec![], notes: vec!["the Zigbee node health counters are back at zero".into()] })
                    .map_err(|e| e.to_string()),
                Err(e) => Err(e.to_string()),
            },
            Op::ZwaveControl { agent, action } => session
                .director
                .zwave(*agent, action)
                .await
                .map(|_| Applied { created: vec![], notes: vec![format!("sent {} to the Z-Wave agent", action.command())] })
                .map_err(|e| e.to_string()),
            // Composer's own route first (c4soap PIP); the web API's if Director doesn't take it.
            Op::RefreshNavigators => match session.director.send_calls(op.calls(None)).await {
                Ok(_) => Ok(Applied { created: vec![], notes: vec!["asked every navigator to load its configuration again".into()] }),
                Err(pip) => match app.broker(session).await {
                    Ok(b) => b
                        .refresh_navigators()
                        .await
                        .map(|_| Applied { created: vec![], notes: vec![format!("Director didn't take PIP ({pip}); asked every navigator through the web API instead")] })
                        .map_err(|e| format!("Director didn't take PIP ({pip}) and the web API failed too: {e}")),
                    Err(e) => Err(format!("Director didn't take PIP ({pip}) and the web API isn't reachable: {e}")),
                },
            },
            // Updates for one agent in a row upload one by one, then go to the agent as one call,
            // so a Director restart one of them needs can't cut off the rest. A file that won't
            // upload is left out with a note and the rest carry on; the agent applies whichever did.
            Op::UpdateDriver { filename, bytes, agent, restart, .. } => match app.broker(session).await {
                Ok(b) => {
                    let upload = b.install_driver(filename, bytes.clone()).await.map_err(|e| e.to_string());
                    let last = !matches!(ops.get(i + 1), Some(Op::UpdateDriver { agent: next, .. }) if next == agent);
                    let note = match &upload {
                        Ok(()) => {
                            pending_updates.push((filename.clone(), *restart));
                            format!("uploaded {filename}")
                        }
                        Err(e) => {
                            failed_uploads.push((filename.clone(), e.clone()));
                            crate::actions::not_updated_note(filename, e)
                        }
                    };
                    if !last {
                        Ok(Applied { created: vec![], notes: vec![note] })
                    } else {
                        let files = std::mem::take(&mut pending_updates);
                        let failed = std::mem::take(&mut failed_uploads);
                        finish_driver_updates(session, *agent, files, failed, note).await
                    }
                }
                Err(e) => Err(e.to_string()),
            },
            Op::StartOsUpdate { agent, release, catalog, .. } => session
                .director
                .start_os_update(*agent, release, catalog)
                .await
                .map(|_| Applied { created: vec![], notes: vec![format!("asked the Update Manager agent to install {release}")] })
                .map_err(|e| e.to_string()),
            Op::SetLogLevel { logger, level } => app
                .set_log_level(session, logger, level)
                .await
                .map(|rows| {
                    let now: Vec<String> = rows.iter().map(|r| format!("{} {}", r.kind, r.level)).collect();
                    Applied { created: vec![], notes: vec![format!("{logger} now logs at {}", now.join(", "))] }
                })
                .map_err(|e| e.to_string()),
            Op::RelayEnrol { relay } => match app.resolve_director(Some(&session.id)) {
                Ok(saved) => crate::relay::enrol(app, &saved, relay).await.map(|notes| Applied { created: vec![], notes }).map_err(|e| e.to_string()),
                Err(e) => Err(e.to_string()),
            },
            Op::RelayUnenrol => match app.resolve_director(Some(&session.id)) {
                Ok(saved) => crate::relay::unenrol(app, &saved).await.map(|notes| Applied { created: vec![], notes }).map_err(|e| e.to_string()),
                Err(e) => Err(e.to_string()),
            },
            Op::ControllerFile { change } => match crate::files::apply(app, &session.id, change).await {
                Ok((done, notes)) => {
                    filled = Some(Op::ControllerFile { change: done });
                    Ok(Applied { created: vec![], notes })
                }
                Err(e) => Err(e),
            },
            Op::ControllerShell { .. } => Err("a shell command runs through controller_shell, not a batch of changes".into()),
            Op::RunScript { .. } => Err("programming runs through run_programming, not a batch of changes".into()),
            Op::MqttPublish { topic, payload, retain } => crate::mqtt::send(app, session, topic, payload, *retain)
                .await
                .map(|note| Applied { created: vec![], notes: vec![note] })
                .map_err(|e| e.to_string()),
            Op::BrokerTrust { trust } => crate::takeover::broker_trust(app, session, *trust)
                .await
                .map(|notes| Applied { created: vec![], notes })
                .map_err(|e| e.to_string()),
            Op::RebootSecondary { device, address, uuid } => crate::maintenance::secondary(app, session, *device, address, uuid).await
                .map(|notes| Applied { created: vec![], notes }),
            Op::ControllerAction { action: c4_sysman::SysmanAction::Reboot } => crate::maintenance::primary(app, session).await
                .map(|notes| Applied { created: vec![], notes }),
            Op::ControllerAction { action } => match app.sysman_target(session).await {
                Ok((host, identity, pin)) => action
                    .run(&host, &identity, pin.as_deref())
                    .await
                    .map(|said| Applied { created: vec![], notes: said.into_iter().filter(|l| !l.trim().is_empty()).collect() })
                    .map_err(|e| e.to_string()),
                Err(e) => Err(e.to_string()),
            },
            _ => op.apply(&session.director, catalog.as_ref().and_then(|c| c4_ops::template_for(c, op))).await.map_err(|e| e.to_string()),
        };
        match result {
            Ok(mut a) => {
                if let Op::AddDriverAgent { driver, project, from_library, .. } = op
                    && let Err(e) = crate::driver_agents::confirm_added(agent_files, *project, driver, &mut a, session.snapshot(true).await)
                {
                    applied.push(a);
                    let installed = if *from_library { format!("Installed {driver}. ") } else { String::new() };
                    let msg = format!("{installed}Could not verify the agent addition. {e} No further changes were attempted.");
                    return (applied, Some(msg), ops);
                }
                if let Some(note) = room_group_landed(session, op).await {
                    a.notes.push(note);
                }
                new_items.record(i, &a);
                if let (Op::AddLightingScene { agent, name }, Some(Some(predicted))) = (op, new_scenes.get(i)) {
                    let (agent, predicted) = (*agent, *predicted);
                    let real = scene_list(session, agent).await.and_then(|now| new_scene_id(scenes_before.as_deref(), &now, name));
                    match real {
                        Some(real) if real != predicted => retarget_scene(&mut ops, &mut retargeted, i + 1, agent, predicted, real),
                        Some(_) => {}
                        None if ops[i + 1..].iter().any(|o| scene_of(o, agent) == Some(predicted)) => {
                            applied.push(a);
                            let msg = format!("change {} of {total} added a lighting scene, but the agent didn't list it, so the rest were not attempted", i + 1);
                            return (applied, Some(msg), ops);
                        }
                        None => {}
                    }
                }
                if let Some(f) = filled.take() {
                    ops[i] = f;
                }
                applied.push(a)
            }
            Err(e) => {
                let msg = if total > 1 { format!("change {} of {total} failed, the rest were not attempted: {e}", i + 1) } else { e };
                return (applied, Some(msg), ops);
            }
        }
    }
    (applied, None, ops)
}

/// The end of a run of driver updates for one agent: ask it to apply the files that uploaded.
/// Uploads that failed are named in the notes (and the run fails only when none uploaded).
async fn finish_driver_updates(session: &Session, agent: u32, files: Vec<(String, bool)>, failed: Vec<(String, String)>, last_note: String) -> Result<Applied, String> {
    if files.is_empty() {
        return Err(match failed.as_slice() {
            [(f, e)] => format!("{f} couldn't be uploaded, nothing changed: {e}"),
            _ => format!(
                "none of the driver files could be uploaded, nothing changed: {}",
                failed.iter().map(|(f, e)| format!("{f} ({e})")).collect::<Vec<_>>().join("; ")
            ),
        });
    }
    let names = files.iter().map(|f| f.0.as_str()).collect::<Vec<_>>().join(", ");
    session
        .director
        .update_drivers(agent, &files)
        .await
        .map(|_| {
            let mut notes = vec![last_note, format!("asked the Driver Update agent to apply {names}")];
            if !failed.is_empty() {
                notes.push(format!("left out, not uploaded: {}", failed.iter().map(|f| f.0.as_str()).collect::<Vec<_>>().join(", ")));
            }
            Applied { created: vec![], notes }
        })
        // Half done: say which half, so nobody assumes the devices moved over.
        .map_err(|e| format!("{names} uploaded, but the Driver Update agent didn't take the update ({e}); devices still run the old version"))
}

/// The Advanced Lighting agent's scenes, as (id, name).
/// A room group's rooms as the agent has them after a change: on the Virtual Director one
/// `MODIFY_GROUP` dropped a room, so what landed is read back and told when it differs.
async fn room_group_landed(session: &Session, op: &Op) -> Option<String> {
    let (agent, name, rooms) = match op {
        Op::AddRoomGroup { agent, name, rooms } | Op::ModifyRoomGroup { agent, name, rooms, .. } => (*agent, name.trim(), rooms),
        _ => return None,
    };
    let reply = session.director.agent_read(agent, "GET_GROUPS", &[]).await.ok()?;
    let groups = c4_ops::agents::parse_media_groups(&reply);
    let got = match op {
        Op::ModifyRoomGroup { id, .. } => groups.iter().find(|g| g.id == *id),
        _ => groups.iter().rev().find(|g| g.name.eq_ignore_ascii_case(name)).or_else(|| groups.iter().max_by_key(|g| g.id)),
    };
    let Some(g) = got else { return Some(format!("the room group “{name}” wasn't in the agent's list afterwards")) };
    let mut want = rooms.clone();
    let mut have = g.rooms.clone();
    want.sort_unstable();
    want.dedup();
    have.sort_unstable();
    if want == have {
        return None;
    }
    let p = session.snapshot(false).await.ok()?;
    let names = |ids: &[u32]| ids.iter().map(|r| p.project.name_of(*r)).collect::<Vec<_>>().join(", ");
    Some(format!("the room group “{}” has {} (asked for {})", g.name, names(&have), names(&want)))
}

async fn scene_list(session: &Session, agent: u32) -> Option<Vec<(u32, String)>> {
    let list = session.director.agent_read(agent, "GET_SCENE_LIST", &[]).await.ok()?;
    Some(c4_ops::agents::parse_scene_list(&list).into_iter().map(|s| (s.id, s.name)).collect())
}

/// The id the agent gave a scene just added as `name`: the one in `now` that wasn't in
/// `before`. Another scene may already have that name, so the name only picks between new
/// ones. Without a `before` list, fall back to the first scene with the name.
fn new_scene_id(before: Option<&[(u32, String)]>, now: &[(u32, String)], name: &str) -> Option<u32> {
    let named = |s: &(u32, String)| s.1.trim().eq_ignore_ascii_case(name.trim());
    let Some(before) = before else { return now.iter().find(|s| named(s)).map(|s| s.0) };
    let new: Vec<&(u32, String)> = now.iter().filter(|s| !before.iter().any(|b| b.0 == s.0)).collect();
    new.iter().find(|s| named(s)).or(if new.len() == 1 { new.first() } else { None }).map(|s| s.0)
}

/// What both diffs touch, by name: the items, agents and records changed since a change that
/// an undo of it would change again.
fn conflicts(since: &Diff, undo: &Diff) -> Vec<String> {
    let undo: BTreeSet<String> = undo.changes.iter().flat_map(subjects_of).map(|(k, _)| k).collect();
    let mut out: Vec<String> = Vec::new();
    for (k, label) in since.changes.iter().flat_map(subjects_of) {
        if undo.contains(&k) && !out.contains(&label) {
            out.push(label);
        }
    }
    out
}

/// What a change is about, as (key, name). Items are keyed by id, so a rename on either side
/// still matches; a record an agent keeps (a scene, a schedule entry) is its own subject, so
/// two different scenes on one agent don't clash.
fn subjects_of(c: &Change) -> Vec<(String, String)> {
    let item = |i: &c4_ops::diff::ItemRef| (format!("item:{}", i.id), format!("“{}”", i.name));
    match c {
        Change::ItemAdded { item: i, .. }
        | Change::ItemRemoved { item: i, .. }
        | Change::ItemRenamed { item: i, .. }
        | Change::ItemMoved { item: i, .. }
        | Change::DriverChanged { item: i, .. }
        | Change::PropertyChanged { item: i, .. }
        | Change::NetworkAdded { item: i, .. }
        | Change::NetworkRemoved { item: i, .. }
        | Change::NetworkChanged { item: i, .. } => vec![item(i)],
        Change::VariableAdded { owner, .. }
        | Change::VariableRemoved { owner, .. }
        | Change::VariableChanged { owner, .. }
        | Change::ProgrammingChanged { owner, .. } => vec![item(owner)],
        Change::ConnectionAdded { connection: x } | Change::ConnectionRemoved { connection: x, .. } => {
            vec![item(&x.consumer.device), item(&x.provider.device)]
        }
        Change::ScheduleAdded { owner, name, .. }
        | Change::ScheduleRemoved { owner, name, .. }
        | Change::ScheduleChanged { owner, name, .. } => {
            vec![(format!("sched:{}:{}", owner.id, name.to_lowercase()), format!("the scheduled event “{name}”"))]
        }
        Change::AgentRecordAdded { owner, what, name, .. }
        | Change::AgentRecordRemoved { owner, what, name, .. }
        | Change::AgentRecordChanged { owner, what, name, .. } => {
            vec![(format!("rec:{}:{what}:{}", owner.id, name.to_lowercase()), format!("the {what} “{name}”"))]
        }
    }
}

fn scene_of(op: &Op, on: u32) -> Option<u32> {
    match op {
        Op::SetSceneLight { agent, scene, .. }
        | Op::RemoveSceneLight { agent, scene, .. }
        | Op::RenameLightingScene { agent, scene, .. }
        | Op::SetSceneSettings { agent, scene, .. }
        | Op::SetSceneMemberOptions { agent, scene, .. }
        | Op::RemoveLightingScene { agent, scene } if *agent == on => Some(*scene),
        _ => None,
    }
}

/// Point the later changes to a new scene at the id the agent gave it.
fn retarget_scene(ops: &mut [Op], done: &mut [bool], start: usize, on: u32, from: u32, to: u32) {
    for (op, done) in ops.iter_mut().zip(done.iter_mut()).skip(start) {
        if *done {
            continue;
        }
        if let Op::SetSceneLight { agent, scene, .. }
        | Op::RemoveSceneLight { agent, scene, .. }
        | Op::RenameLightingScene { agent, scene, .. }
        | Op::SetSceneSettings { agent, scene, .. }
        | Op::SetSceneMemberOptions { agent, scene, .. }
        | Op::RemoveLightingScene { agent, scene } = op
        {
            if *agent == on && *scene == from {
                *scene = to;
                *done = true;
            }
        }
    }
}

fn verify(predicted: Diff, actual: Diff) -> Verification {
    let want: BTreeSet<String> = predicted.changes.iter().map(Change::key).collect();
    let got: BTreeSet<String> = actual.changes.iter().map(Change::key).collect();
    let mut side_effects = actual.clone();
    // Drivers re-encrypt stored credentials on every save; that churn can't be shown and isn't news.
    side_effects.changes.retain(|c| {
        !want.contains(&c.key()) && !matches!(c, Change::PropertyChanged { property, .. } if is_sensitive_property(property))
    });
    side_effects.summary = Default::default();
    let mut missing: Vec<String> = want.difference(&got).cloned().collect();
    // An event's programming is checked line by line: Director can answer a call and store
    // something else, or nothing (an Else it won't take still says result="1").
    let result = |lines: &[c4_ops::diff::CodeLine]| -> Vec<(usize, String, bool)> {
        lines.iter().filter(|l| l.op != c4_ops::diff::LineOp::Removed).map(|l| (l.depth, l.text.clone(), l.enabled)).collect()
    };
    for p in &predicted.changes {
        let Change::ProgrammingChanged { lines, .. } = p else { continue };
        let got = actual.changes.iter().find(|a| a.key() == p.key());
        if let Some(Change::ProgrammingChanged { lines: actual_lines, .. }) = got {
            if result(lines) != result(actual_lines) {
                missing.push(format!("{} (its lines came out differently than predicted)", p.key()));
            }
        }
    }
    Verification { matched: want.len() - missing.len(), missing, side_effects }
}

#[cfg(test)]
mod tests {
    use super::*;
    use c4_project::catalog::{Catalog, ConnectionDef, DeviceInfo};
    use c4_project::{Item, ItemKind, Project};
    use serde_json::json;

    fn agent(driver: &str, from_library: bool) -> Op {
        Op::AddDriverAgent { driver: driver.into(), name: "Service".into(), project: 0, from_library }
    }

    #[test]
    fn mixed_batch_identifies_the_device_and_verifies_the_assigned_agent() {
        let base = Project::parse("<currentstate><systemitems><item><id>1</id><type>1</type><name>Sample</name>
            <subitems><item><id>40</id><type>8</type><name>Room</name></item></subitems></item></systemitems></currentstate>").unwrap();
        let mut p = base.clone();
        let mut agents = Default::default();
        let mut created = CreatedItems::default();
        let mut ops = [
            Op::AddDevice { room: 40, driver: "lights.c4z".into(), name: "Combo".into() },
            agent("service.c4z", false),
            Op::AddNetworkBinding { device: 0, binding: 6001, address_type: 1, address: "192.0.2.1".into(), search_type: String::new() },
            Op::AddControl { device: 42, event: 7, parent: 0, before: 0, control: c4_ops::program::Control::Delay { ms: 1000 } },
        ];
        assert!(created.predict(&mut ops[2], &mut p, &mut agents).is_err());
        for op in &mut ops {
            op.prepare(&p, &agents);
            created.predict(op, &mut p, &mut agents).unwrap();
        }
        assert_eq!(p.network_bindings[0].device, 41);
        let changes = |p: &Project| diff(&base, p, &agents, &agents, &Default::default(), Default::default());
        let preview = changes(&p);
        assert!(created.retarget(&mut ops[2]).is_err(), "no ID was returned yet");
        // A combo driver's proxy took 42. Director gave the new agent 43.
        for (index, id) in [41, 43].into_iter().enumerate() {
            created.record(index, &Applied { created: vec![id], notes: vec![] });
        }
        created.retarget(&mut ops[2]).unwrap();
        created.retarget(&mut ops[3]).unwrap();
        assert!(matches!(ops[2], Op::AddNetworkBinding { device: 41, .. }));
        assert!(matches!(ops[3], Op::AddControl { device: 43, .. }));
        let mut p = Project::parse("<currentstate><systemitems><item><id>1</id><type>1</type><name>Sample</name><subitems>
            <item><id>40</id><type>8</type><name>Room</name><subitems>
            <item><id>41</id><type>6</type><name>Combo</name><c4i>lights.c4z</c4i><subitems>
            <item><id>42</id><type>7</type><name>Lights proxy</name></item></subitems></item></subitems></item>
            <item><id>43</id><type>9</type><name>Service</name><c4i>service.c4z</c4i></item>
            </subitems></item></systemitems></currentstate>").unwrap();
        for op in &ops[2..] {
            op.predict(&mut p, &mut Default::default()).unwrap();
        }
        let result = verify(created.for_verification(preview.clone()), changes(&p));
        assert!(result.missing.is_empty(), "{:?}", result.missing);
        assert!(result.side_effects.changes.is_empty());
        assert!(preview.changes.iter().any(|c| c.key() == "code:42:7"));
        p.programming.clear();
        assert_eq!(verify(created.for_verification(preview), changes(&p)).missing, ["code:43:7"]);
    }

    #[test]
    fn same_title_does_not_hide_a_missing_agent_package() {
        let base = Project::parse("<currentstate><systemitems><item><id>1</id><type>1</type><name>Sample</name></item></systemitems></currentstate>").unwrap();
        let mut p = base.clone();
        let agents = c4_ops::agents::AgentState::default();
        let changes = |p: &Project| diff(&base, p, &agents, &agents, &Default::default(), Default::default());
        let mut add = |file: &str| {
            let mut op = agent(file, false);
            op.prepare(&p, &agents);
            op.predict(&mut p, &mut agents.clone()).unwrap();
            changes(&p)
        };
        let actual = add("one.c4z");
        let predicted = add("Two.c4z");
        let result = verify(predicted, actual);
        assert_eq!(result.matched, 1);
        assert_eq!(result.missing, ["agent+:two.c4z:Service"]);
    }

    #[test]
    fn built_in_agent_readback_accepts_equivalent_driver_extensions() {
        let project = |ext| Project::parse(&format!("<currentstate><systemitems><item><id>1</id><type>1</type>
            <name>Sample</name><subitems><item><id>7</id><type>9</type><name>Buttons</name>
            <c4i>control4_agent_custombuttons.{ext}</c4i></item></subitems></item></systemitems></currentstate>")).unwrap();
        let base = Project::parse("<currentstate><systemitems><item><id>1</id><type>1</type><name>Sample</name></item></systemitems></currentstate>").unwrap();
        let changes = |ext| diff(&base, &project(ext), &Default::default(), &Default::default(), &Default::default(), Default::default());
        let result = verify(changes("c4w"), changes("c4i"));
        assert_eq!(result.matched, 1);
        assert!(result.missing.is_empty() && result.side_effects.changes.is_empty());
    }

    #[test]
    fn plans_check_the_uploaded_file_before_putting_it_in_a_room() {
        let add = Op::AddDevice { room: 11, name: "Service".into(), driver: "Service.c4i".into() };
        let install = |flag: bool| Op::InstallDriver {
            filename: "service.c4i".into(), source: "library".into(),
            bytes: format!("<devicedata><agent>{flag}</agent></devicedata>").into_bytes(),
        };
        assert!(room_driver_files(&[install(true), add.clone()]).is_err());
        assert!(room_driver_files(&[install(false), add.clone()]).unwrap().is_empty());
        assert!(room_driver_files(&[install(true)]).unwrap().is_empty());
        assert_eq!(room_driver_files(&[add]).unwrap(), BTreeSet::from(["Service.c4i"]));
    }

    #[test]
    fn who_gets_a_card() {
        use AccessMode::*;
        assert_eq!(ask_for(&[agent("one.c4z", false)]), Ask::Normal);
        assert_eq!(ask_for(&[agent("one.c4z", false), agent("two.c4z", true)]), Ask::EvenFromUi);
        // (mode, from the UI, ask) → applies without a card
        let cases = [
            (Approve, false, Ask::Normal, false),
            (Approve, true, Ask::Normal, true),
            (Approve, true, Ask::EvenFromUi, false),
            (Approve, false, Ask::EvenFromUi, false),
            (Approve, true, Ask::Always, false),
            (Auto, false, Ask::Normal, true),
            (Auto, false, Ask::EvenFromUi, true),
            (Auto, true, Ask::Always, false),
            (Bypass, false, Ask::Always, true),
            (Bypass, false, Ask::EvenFromUi, true),
            (Approve, false, Ask::Preapproved, true),
            (Auto, false, Ask::Preapproved, true),
        ];
        for (mode, ui, ask, skip) in cases {
            assert_eq!(skips_card(&mode, ui, ask), skip, "{mode:?} ui={ui} {ask:?}");
        }
    }


    #[test]
    fn follow_ups_need_the_moves_applied_card() {
        let load = [Op::LoadProject { label: "x".into(), xml: String::new() }];
        let other = [Op::RefreshNavigators];
        assert!(follow_up_allowed(None, "d0").is_err());
        assert!(follow_up_allowed(Some((Status::Pending, "d0", &load)), "d0").is_err());
        assert!(follow_up_allowed(Some((Status::Denied, "d0", &load)), "d0").is_err());
        assert!(follow_up_allowed(Some((Status::Applied, "d1", &load)), "d0").is_err());
        assert!(follow_up_allowed(Some((Status::Applied, "d0", &other)), "d0").is_err());
        assert!(follow_up_allowed(Some((Status::Applied, "d0", &load)), "d0").is_ok());
    }
    #[test]
    fn programming_checks_the_runtime_event_on_its_owner() {
        let mut catalog = Catalog::default();
        let mut info = DeviceInfo { id: 10, ..Default::default() };
        info.events.insert(1, "Unavailable".into());
        catalog.devices.insert(10, info);
        let project = Project::default();
        let ops = [Op::AddCode {
            device: 10, event: 12, parent: 0, before: 0, target: 20,
            command: "ON".into(), params: vec![], display: "Turn on NAME".into(),
        }];
        assert!(check_code(&ops, &catalog, &project).is_err());
        catalog.add_runtime_events(10, [(1, "Echo".into()), (12, "Lower tap".into())].into());
        assert_eq!(catalog.names().event(10, 1), Some("Unavailable"));
        assert!(check_code(&ops, &catalog, &project).is_ok());
        assert_eq!(catalog.names().event(10, 12), Some("Lower tap"));
    }

    #[test]
    fn a_table_filled_event_list_refuses_no_id() {
        // A lock proxy's events come from a table measured on one OS: an id past it is let through,
        // while a driver's own list still refuses an id it doesn't declare.
        let comment = |device, event| Op::AddControl {
            device,
            event,
            parent: 0,
            before: 0,
            control: c4_ops::program::Control::Comment { text: "x".into() },
        };
        let mut lock = DeviceInfo { id: 937, ..Default::default() };
        c4_project::catalog::add_builtin_proxy_events(&mut lock, "lock.c4i");
        let own = DeviceInfo { id: 936, events: [(10, "Online".to_string())].into(), ..Default::default() };
        let catalog = Catalog { devices: [(937, lock), (936, own)].into(), ..Default::default() };
        let project = Project::default();
        assert!(check_code(&[comment(937, 5)], &catalog, &project).is_ok());
        assert!(check_code(&[comment(937, 11)], &catalog, &project).is_ok());
        assert!(check_code(&[comment(936, 10)], &catalog, &project).is_ok());
        assert!(check_code(&[comment(936, 11)], &catalog, &project).is_err());
    }

    #[test]
    fn parent_connection_is_hidden_only_for_classes_owned_by_its_proxy() {
        let item = |id, kind, parent, children| Item {
            id,
            name: format!("Item {id}"),
            kind,
            parent,
            children,
            driver: None,
            properties: Default::default(),
        };
        let mut project = Project::default();
        project.items.insert(10, item(10, ItemKind::Device, None, vec![11]));
        project.items.insert(11, item(11, ItemKind::Proxy, Some(10), vec![]));
        project.items.insert(20, item(20, ItemKind::Device, None, vec![]));

        let connection = |consumer, conn_type, classes: &[&str]| ConnectionDef {
            id: 1,
            name: "Test connection".into(),
            consumer,
            conn_type,
            classes: classes.iter().map(|class| (*class).into()).collect(),
        };
        let mut catalog = Catalog::default();
        for (id, consumer) in [(10, true), (20, false)] {
            catalog.devices.insert(id, DeviceInfo {
                id,
                connections: vec![connection(consumer, 1, &["COORDINATOR", "RELAY"])],
                ..Default::default()
            });
        }
        let connect = |device, class: &str| Op::AddConnection {
            consumer_device: device, consumer_binding: 1,
            provider_device: 20, provider_binding: 1,
            class: class.into(), consumer_name: String::new(),
        };
        for (proxy, visible_classes) in [
            (connection(false, 1, &["TEMPERATURE_VALUE"]), json!(["COORDINATOR", "RELAY"])),
            (connection(false, 1, &["COORDINATOR"]), json!(["COORDINATOR", "RELAY"])),
            (connection(true, 1, &["TEMPERATURE_VALUE"]), json!(["COORDINATOR", "RELAY"])),
            (connection(true, 2, &["COORDINATOR"]), json!(["COORDINATOR", "RELAY"])),
            (connection(true, 1, &["relay"]), json!(["COORDINATOR"])),
            (connection(true, 1, &["COORDINATOR", "RELAY"]), json!([])),
        ] {
            catalog.devices.insert(11, DeviceInfo { id: 11, connections: vec![proxy], ..Default::default() });
            let view = crate::views::item(&project, &catalog, 10, &Default::default()).unwrap();
            let connections = view["connections"].as_array().unwrap();
            if visible_classes == json!([]) {
                assert!(connections.is_empty());
            } else {
                assert_eq!(connections.len(), 1);
                assert_eq!(connections[0]["classes"], visible_classes);
            }
            for class in ["COORDINATOR", "RELAY"] {
                let result = check_connections(&[connect(10, class)], &catalog, &project);
                if visible_classes.as_array().unwrap().contains(&json!(class)) {
                    result.unwrap();
                } else {
                    assert!(result.unwrap_err().to_string().contains("belongs to its proxy #11"));
                    check_connections(&[connect(11, class)], &catalog, &project).unwrap();
                }
            }
        }
    }

    #[test]
    fn subdriver_proxies_sharing_a_physical_connection_show_it_once() {
        let item = |id, kind, parent, children| Item {
            id, name: format!("Item {id}"), kind, parent, children, driver: None, properties: Default::default(),
        };
        let mut project = Project::default();
        // A Roku: one device with three subdriver proxies, each declaring the same HDMI output.
        project.items.insert(10, item(10, ItemKind::Device, None, vec![11, 12, 13]));
        for p in [11, 12, 13] {
            project.items.insert(p, item(p, ItemKind::Proxy, Some(10), vec![]));
        }
        project.items.insert(20, item(20, ItemKind::Device, None, vec![])); // a TV it feeds

        let hdmi_out = ConnectionDef { id: 2000, name: "HDMI Out".into(), consumer: false, conn_type: 1, classes: vec!["HDMI".into()] };
        let mut catalog = Catalog::default();
        for p in [11, 12, 13] {
            catalog.devices.insert(p, DeviceInfo { id: p, connections: vec![hdmi_out.clone()], ..Default::default() });
        }
        catalog.devices.insert(20, DeviceInfo {
            id: 20, connections: vec![ConnectionDef { id: 1, name: "HDMI In".into(), consumer: true, conn_type: 1, classes: vec!["HDMI".into()] }],
            ..Default::default()
        });
        // Only proxy 12 is actually wired to the TV.
        project.bindings.push(c4_project::Binding {
            consumer_device: 20, consumer_binding: 1, provider_device: 12, provider_binding: 2000,
            consumer_name: String::new(), classes: vec!["HDMI".into()],
        });

        let view = crate::views::item(&project, &catalog, 10, &Default::default()).unwrap();
        let children = view["children"].as_array().unwrap();
        // The HDMI port shows once — on the wired proxy — not once per subdriver.
        let with_conn: Vec<_> = children.iter().filter(|c| !c["connections"].as_array().unwrap().is_empty()).collect();
        assert_eq!(with_conn.len(), 1, "the shared connection is shown by one subdriver, not three");
        assert_eq!(with_conn[0]["id"], 12);
        let conn = &with_conn[0]["connections"].as_array().unwrap()[0];
        assert_eq!(conn["classes"], json!(["HDMI"]));
        assert_eq!(conn["connected_to"].as_array().unwrap().len(), 1);
    }

    fn light(scene: u32) -> Op {
        Op::SetSceneLight { agent: 3, scene, light: 900, steps: vec![], now: Default::default() }
    }

    #[test]
    fn a_new_scene_is_the_one_that_was_not_there() {
        let before = [(0, "Evening".to_string())];
        // A scene called "Evening" already exists; the undo re-adds another "Evening" as 3.
        let now = [(0, "Evening".to_string()), (3, "Evening".to_string())];
        assert_eq!(new_scene_id(Some(&before), &now, "evening"), Some(3));
        // The agent renamed it on the way in: still the only new one.
        assert_eq!(new_scene_id(Some(&before), &[(0, "Evening".into()), (4, "Evening 2".into())], "Evening"), Some(4));
        // No list from before: the name is all there is.
        assert_eq!(new_scene_id(None, &now, "Evening"), Some(0));
    }

    #[test]
    fn new_scene_ids_follow_the_agent() {
        // Two new scenes predicted as 1 and 2; the agent gives them 2 and 5.
        let mut ops = vec![light(1), light(2), light(7)];
        let mut done = vec![false; 3];
        retarget_scene(&mut ops, &mut done, 0, 3, 1, 2);
        retarget_scene(&mut ops, &mut done, 0, 3, 2, 5);
        let scenes: Vec<u32> = ops.iter().filter_map(|o| scene_of(o, 3)).collect();
        assert_eq!(scenes, [2, 5, 7], "the first scene's lights aren't moved to the second");
    }
}
