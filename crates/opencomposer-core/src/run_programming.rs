//! Running programming now: one line, or a whole event's script, as if the event had fired.
//!
//! What it is: openComposer's own runner. Director has no call that runs an event's script
//! (on the 3.3.3 Virtual Director every likely name, FireEvent, ExecuteEvent, RunEvent,
//! ExecuteCodeItem and the like, answers "Unknown or invalid method"), so the script's
//! commands are sent one after another, each as `SendToDevice` to the device its line names,
//! with the line's own command and parameters. Seen on the Virtual Director: a stored "Turn on"
//! line sent that way turned the light proxy on, as the line does when its event fires.
//! Delays wait, comments are skipped, Stop ends the run, switched-off lines (and what they
//! hold) are left out.
//!
//! What it is not: Director's evaluator. A script that tests something (If, While), sets a
//! variable, or passes a variable as a parameter is refused before anything is sent, with the
//! line named, rather than run differently from how Director would run it. Each run is one
//! `Op::RunScript` approval; the window confirms first, and an assistant gets a card on an
//! Approve Director.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use c4_director::Applied;
use c4_ops::Op;
use c4_ops::program::{self, Control};
use c4_project::{CodeItem, Project};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::approvals;
use crate::state::{App, AppError, AppResult};

/// The most a run may wait in Delays, so a run ends while someone is still watching.
const MAX_WAIT: Duration = Duration::from_secs(120);

#[derive(Debug, Deserialize, JsonSchema)]
pub struct RunProgrammingArgs {
    #[serde(default)]
    pub director: Option<String>,
    /// The device or agent whose event holds the programming (get_programming → events[].device.id).
    pub device: u32,
    /// The event (get_programming → events[].event).
    pub event: u32,
    /// Run only this line (get_programming → lines[].id), a command; without it, the whole script.
    #[serde(default)]
    pub line: Option<u32>,
    /// Why, shown on the approval card.
    #[serde(default)]
    pub reason: Option<String>,
}

/// One thing the runner does.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "step", rename_all = "snake_case")]
pub enum Step {
    Send { device: u32, command: String, params: Vec<c4_ops::CodeParam>, text: String },
    Wait { ms: u64, text: String },
}

impl Step {
    fn text(&self) -> &str {
        match self {
            Step::Send { text, .. } | Step::Wait { text, .. } => text,
        }
    }
}

/// A line's parameters, refused when one is a variable or anything else not written into the
/// line (code_command reads only `<static>` values, so such a param would go out empty).
fn static_params(c: &CodeItem) -> Result<Vec<c4_ops::CodeParam>, String> {
    // Every <value> holds a <static> when the line's values are written into it.
    if c.cmdcond.matches("<value").count() > c.cmdcond.matches("<static").count() {
        return Err("it takes a parameter from a variable".into());
    }
    program::code_command(c).map(|(_, p)| p).ok_or_else(|| "it has no command".into())
}

/// What a run of `code` (or of its line `only`) sends and waits, in order, or why it can't run.
pub fn plan(p: &Project, code: &[CodeItem], only: Option<u32>) -> Result<Vec<Step>, String> {
    let mut steps = Vec::new();
    match only {
        Some(id) => {
            let c = program::find(code, id).ok_or_else(|| format!("there is no line #{id} under that event"))?;
            if program::role(c) != "command" {
                return Err(format!("“{}” isn't a command, so there's nothing to send", program::code_text(c, p)));
            }
            add(p, c, &mut steps)?;
        }
        None => {
            walk(p, code, &mut steps)?;
        }
    }
    if steps.iter().all(|s| matches!(s, Step::Wait { .. })) {
        return Err("there are no commands to run (switched-off lines are left out)".into());
    }
    let waited: u64 = steps.iter().map(|s| if let Step::Wait { ms, .. } = s { *ms } else { 0 }).sum();
    if Duration::from_millis(waited) > MAX_WAIT {
        return Err(format!(
            "its delays add up to {} s, more than the {} s a run may wait; run its lines one at a time instead",
            waited / 1000,
            MAX_WAIT.as_secs()
        ));
    }
    Ok(steps)
}

/// Returns `false` once a Stop is reached: nothing after it runs.
fn walk(p: &Project, code: &[CodeItem], steps: &mut Vec<Step>) -> Result<bool, String> {
    for c in code {
        if !c.enabled {
            continue;
        }
        let text = program::code_text(c, p);
        match program::role(c) {
            "comment" => {}
            "stop" => return Ok(false),
            "delay" => match program::parse_control(c) {
                Some(Control::Delay { ms }) => steps.push(Step::Wait { ms: ms.into(), text }),
                _ => return Err(format!("the delay “{text}” can't be read")),
            },
            "command" => add(p, c, steps)?,
            "if" | "while" | "else" => {
                return Err(format!(
                    "it tests something (“{text}”), and openComposer runs only scripts without If or While; run its lines one at a time instead"
                ));
            }
            "variable" => return Err(format!("it sets a variable (“{text}”), which openComposer doesn't run; run its other lines one at a time")),
            "break" => return Err(format!("it has a Break (“{text}”) outside a loop openComposer could run")),
            other => return Err(format!("it has a line openComposer doesn't run ({other}: “{text}”)")),
        }
    }
    Ok(true)
}

fn add(p: &Project, c: &CodeItem, steps: &mut Vec<Step>) -> Result<(), String> {
    let text = program::code_text(c, p);
    let (command, _) = program::code_command(c).ok_or_else(|| format!("“{text}” has no command to send"))?;
    let params = static_params(c).map_err(|why| format!("“{text}” can't be run: {why}"))?;
    steps.push(Step::Send { device: c.device, command, params, text });
    Ok(())
}

/// The `run_programming` tool and the Programming page's Run buttons.
pub async fn run_programming(app: &Arc<App>, a: RunProgrammingArgs, source: &str) -> AppResult<Value> {
    let saved = app.resolve_director(a.director.as_deref())?;
    app.ensure_writable(&saved)?;
    let s = app.session(Some(&saved.id)).await?;
    let snap = s.snapshot(true).await?;
    let p = &snap.project;
    let code = p.programming.get(&c4_project::event_key(a.device, a.event)).cloned().unwrap_or_default();
    if code.is_empty() {
        return Err(AppError::Other(format!("Nothing is programmed under event {} of {}.", a.event, p.name_of(a.device))));
    }
    let steps = plan(p, &code, a.line).map_err(|why| AppError::Other(format!("Nothing was sent: {why}.")))?;

    let log: Arc<Mutex<Vec<Value>>> = Arc::default();
    let keep = log.clone();
    let session = s.clone();
    let todo = steps.clone();
    let op = Op::RunScript { device: a.device, event: a.event, line: a.line };
    let r = approvals::propose_confirmed_run(app, Some(&saved.id), op, a.reason, source, move || async move {
        let mut notes = Vec::new();
        for step in &todo {
            let entry = match step {
                Step::Wait { ms, .. } => {
                    tokio::time::sleep(Duration::from_millis(*ms)).await;
                    json!({ "text": step.text(), "status": "waited" })
                }
                Step::Send { device, command, params, .. } => {
                    let op = Op::SendCommand { device: *device, command: command.clone(), params: params.clone() };
                    match op.apply(&session.director, None).await {
                        Ok(_) => json!({ "text": step.text(), "status": "sent" }),
                        Err(e) => {
                            // Stop at the first refusal: later lines may count on this one.
                            let failed = json!({ "text": step.text(), "status": "failed", "error": e.to_string() });
                            keep.lock().unwrap().push(failed);
                            return Err(format!("“{}” was refused ({e}); nothing after it was sent", step.text()));
                        }
                    }
                }
            };
            notes.push(format!("{}: {}", entry["status"].as_str().unwrap_or_default(), step.text()));
            keep.lock().unwrap().push(entry);
        }
        Ok(Applied { created: vec![], notes })
    })
    .await?;
    let ran = log.lock().unwrap().clone();
    let mut out = crate::actions::outcome(&r);
    out["steps"] = json!(ran);
    out["planned"] = json!(steps.len());
    out["note"] = json!("Run by openComposer one command at a time, as Director has no call that runs a script.");
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(id: u32, device: u32, kind: u32, display: &str, cmdcond: &str, enabled: bool) -> CodeItem {
        CodeItem { id, kind, device, display: display.into(), enabled, cmdcond: cmdcond.into(), children: vec![], expression: vec![] }
    }
    fn cmd(name: &str, params: &str) -> String {
        format!(r#"<devicecommand owneridtype="" owneriditem="-1"><command>{name}</command><params>{params}</params></devicecommand>"#)
    }
    fn project() -> Project {
        Project::parse(include_str!("../../c4-project/tests/fixtures/sample-project.xml")).unwrap()
    }

    #[test]
    fn a_script_runs_its_commands_and_delays_in_order() {
        let p = project();
        let delay = cmd("DELAY", r#"<param><name>time</name><value type="INTEGER"><static>1500</static></value></param>"#);
        let level = cmd("SET_LEVEL", r#"<param><name>LEVEL</name><value type="INTEGER"><static>40</static></value></param>"#);
        let code = vec![
            line(1, 20, 1, "Turn on the NAME", &cmd("ON", ""), true),
            line(2, 100002, 1, "Wait 1.5 seconds", &delay, true),
            line(3, 20, 1, "Set NAME to 40", &level, true),
            line(4, 20, 1, "Turn off the NAME", &cmd("OFF", ""), false),
            line(5, 0, program::kind::COMMENT, "just a note", "", true),
        ];
        let steps = plan(&p, &code, None).unwrap();
        assert_eq!(steps.len(), 3);
        assert!(matches!(&steps[0], Step::Send { device: 20, command, .. } if command == "ON"));
        assert!(matches!(&steps[1], Step::Wait { ms: 1500, .. }));
        match &steps[2] {
            Step::Send { params, .. } => assert_eq!(params[0].value, "40"),
            s => panic!("{s:?}"),
        }
        // One line alone.
        let one = plan(&p, &code, Some(3)).unwrap();
        assert_eq!(one.len(), 1);
        assert!(plan(&p, &code, Some(2)).unwrap_err().contains("isn't a command"));
    }

    #[test]
    fn what_cannot_be_run_is_refused_before_anything_is_sent() {
        let p = project();
        let mut iff = line(1, 20, program::kind::CONDITIONAL, "If NAME is on", "<devicecondition/>", true);
        iff.children.push(line(2, 20, 1, "Turn off the NAME", &cmd("OFF", ""), true));
        assert!(plan(&p, &[iff], None).unwrap_err().contains("tests something"));
        let var = cmd("SET_LEVEL", r#"<param><name>LEVEL</name><value type="INTEGER"><variable>1</variable></value></param>"#);
        assert!(plan(&p, &[line(1, 20, 1, "Set NAME to [var]", &var, true)], None).unwrap_err().contains("from a variable"));
        let long = cmd("DELAY", r#"<param><name>time</name><value type="INTEGER"><static>600000</static></value></param>"#);
        let code = vec![line(1, 20, 1, "Turn on", &cmd("ON", ""), true), line(2, 100002, 1, "Wait", &long, true)];
        assert!(plan(&p, &code, None).unwrap_err().contains("delays add up"));
        assert!(plan(&p, &[line(1, 20, 1, "Off", &cmd("OFF", ""), false)], None).unwrap_err().contains("no commands"));
    }

    #[test]
    fn stop_ends_the_run() {
        let p = project();
        let stop = cmd("RETURN", "");
        let code = vec![
            line(1, 20, 1, "Turn on", &cmd("ON", ""), true),
            line(2, 100002, 1, "Stop", &stop, true),
            line(3, 20, 1, "Turn off", &cmd("OFF", ""), true),
        ];
        assert_eq!(plan(&p, &code, None).unwrap().len(), 1);
    }
}
