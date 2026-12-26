//! Saved driver tests: `opencomposer-tests.json` in the project folder, and a runner.
//!
//! A test is a list of steps: send a command, wait for an event, wait for a variable to take a
//! value, check the Lua output for some text, pause. Waits look at what happened since the last
//! command was sent (or the test began), so an event that fires before the wait step starts
//! still counts. The runner drives any [`Bench`]; the app's bench is a device on a controller.

use std::path::Path;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

pub const FILE: &str = "opencomposer-tests.json";

/// What the event tap prints for each event a driver fires (see the app's bench).
pub const EVENT_MARK: &str = "[openComposer event] ";

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct TestFile {
    #[serde(default = "one")]
    pub version: u32,
    #[serde(default)]
    pub tests: Vec<Test>,
}

fn one() -> u32 {
    1
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Test {
    pub name: String,
    #[serde(default)]
    pub steps: Vec<Step>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Param {
    pub name: String,
    pub value: String,
    /// STRING (default), NUMBER, BOOL…, as the driver's command declares it.
    #[serde(default = "string_type", rename = "type")]
    pub kind: String,
}

fn string_type() -> String {
    "STRING".into()
}

fn default_timeout() -> u64 {
    5000
}

/// One step. `timeout_ms` defaults to 5000.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Step {
    /// Send one of the driver's commands to its device (to its proxy with `to_proxy`).
    SendCommand {
        command: String,
        #[serde(default)]
        params: Vec<Param>,
        #[serde(default)]
        to_proxy: bool,
    },
    /// Wait for the driver to fire this event (by name).
    WaitEvent {
        event: String,
        #[serde(default = "default_timeout")]
        timeout_ms: u64,
    },
    /// Wait for a variable (by name) to change to this value, or to a value containing it.
    WaitVariable {
        variable: String,
        value: String,
        #[serde(default)]
        contains: bool,
        #[serde(default = "default_timeout")]
        timeout_ms: u64,
    },
    /// Wait for a Lua output line containing this text (any case).
    LuaContains {
        text: String,
        #[serde(default = "default_timeout")]
        timeout_ms: u64,
    },
    /// Pause.
    Delay { ms: u64 },
}

impl Step {
    /// One line for a result list.
    pub fn summary(&self) -> String {
        match self {
            Step::SendCommand {
                command,
                params,
                to_proxy,
            } => {
                let ps = params
                    .iter()
                    .map(|p| format!("{}={}", p.name, p.value))
                    .collect::<Vec<_>>()
                    .join(", ");
                let to = if *to_proxy { " to the proxy" } else { "" };
                if ps.is_empty() {
                    format!("Send {command}{to}")
                } else {
                    format!("Send {command} ({ps}){to}")
                }
            }
            Step::WaitEvent { event, timeout_ms } => {
                format!("Event {event} fires within {} s", secs(*timeout_ms))
            }
            Step::WaitVariable {
                variable,
                value,
                contains,
                timeout_ms,
            } => {
                let how = if *contains { "contains" } else { "is" };
                format!(
                    "{variable} {how} \"{value}\" within {} s",
                    secs(*timeout_ms)
                )
            }
            Step::LuaContains { text, timeout_ms } => {
                format!("Lua prints \"{text}\" within {} s", secs(*timeout_ms))
            }
            Step::Delay { ms } => format!("Wait {} s", secs(*ms)),
        }
    }

    pub fn needs_events(&self) -> bool {
        matches!(self, Step::WaitEvent { .. })
    }
}

fn secs(ms: u64) -> String {
    let s = ms as f64 / 1000.0;
    if s.fract() == 0.0 {
        format!("{s:.0}")
    } else {
        format!("{s:.1}")
    }
}

#[derive(Debug, thiserror::Error)]
pub enum TestFileError {
    #[error("couldn't read {path}: {source}")]
    Read {
        path: String,
        source: std::io::Error,
    },
    #[error("{path} isn't a valid test file: {source}")]
    Parse {
        path: String,
        source: serde_json::Error,
    },
    #[error("couldn't write {path}: {source}")]
    Write {
        path: String,
        source: std::io::Error,
    },
}

/// The project's tests; none when it has no test file yet.
pub fn load(dir: &Path) -> Result<TestFile, TestFileError> {
    let path = dir.join(FILE);
    match std::fs::read_to_string(&path) {
        Ok(text) => serde_json::from_str(&text).map_err(|source| TestFileError::Parse {
            path: path.display().to_string(),
            source,
        }),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(TestFile {
            version: 1,
            tests: vec![],
        }),
        Err(source) => Err(TestFileError::Read {
            path: path.display().to_string(),
            source,
        }),
    }
}

pub fn save(dir: &Path, f: &TestFile) -> Result<(), TestFileError> {
    let path = dir.join(FILE);
    let mut text = serde_json::to_string_pretty(f).expect("a test file serialises");
    text.push('\n');
    std::fs::write(&path, text).map_err(|source| TestFileError::Write {
        path: path.display().to_string(),
        source,
    })
}

/// Add a step to the named test (made if missing), at `index` or at the end.
pub fn add_step(f: &mut TestFile, test: &str, step: Step, index: Option<usize>) {
    let t = match f.tests.iter().position(|t| t.name == test) {
        Some(i) => &mut f.tests[i],
        None => {
            f.tests.push(Test {
                name: test.to_string(),
                steps: vec![],
            });
            f.tests.last_mut().unwrap()
        }
    };
    let at = index.unwrap_or(t.steps.len()).min(t.steps.len());
    t.steps.insert(at, step);
}

/// Something to run steps against: a device on a controller, or a fake in tests. Reads are
/// sequence-numbered so the runner can ask for "everything since this point".
#[allow(async_fn_in_trait)]
pub trait Bench {
    /// The newest sequence numbers of Lua lines and of variable changes seen so far.
    fn mark(&self) -> (u64, u64);
    /// Lua lines after `seq`, as `(seq, text)`.
    fn lua_since(&self, seq: u64) -> Vec<(u64, String)>;
    /// Variable changes after `seq`, as `(seq, name, value)`.
    fn variables_since(&self, seq: u64) -> Vec<(u64, String, String)>;
    /// A variable's value right now, if the bench can read it.
    async fn variable_now(&self, name: &str) -> Option<String>;
    async fn send(&self, command: &str, params: &[Param], to_proxy: bool) -> Result<(), String>;
    async fn sleep(&self, d: Duration);
}

#[derive(Clone, Debug, Serialize)]
pub struct StepResult {
    pub index: usize,
    pub step: String,
    pub ok: bool,
    pub ms: u64,
    pub detail: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct TestResult {
    pub name: String,
    pub ok: bool,
    pub steps: Vec<StepResult>,
}

const POLL: Duration = Duration::from_millis(200);

/// Run one test. A failed step ends the test; the steps after it aren't run.
pub async fn run(bench: &impl Bench, test: &Test) -> TestResult {
    let mut since = bench.mark();
    let mut out = Vec::new();
    let mut ok = true;
    for (index, step) in test.steps.iter().enumerate() {
        let started = Instant::now();
        let (passed, detail) = match step {
            Step::SendCommand {
                command,
                params,
                to_proxy,
            } => {
                since = bench.mark();
                match bench.send(command, params, *to_proxy).await {
                    Ok(()) => (true, "sent".to_string()),
                    Err(e) => (false, e),
                }
            }
            Step::Delay { ms } => {
                bench.sleep(Duration::from_millis(*ms)).await;
                (true, String::new())
            }
            Step::WaitEvent { event, timeout_ms } => {
                let want = event.trim().to_lowercase();
                wait(bench, *timeout_ms, || {
                    bench.lua_since(since.0).into_iter().find_map(|(_, l)| {
                        let name = l.trim().strip_prefix(EVENT_MARK.trim_end())?.trim();
                        (name.to_lowercase() == want).then(|| format!("fired {name}"))
                    })
                })
                .await
                .map_or(
                    (
                        false,
                        format!("{event} didn't fire within {} s", secs(*timeout_ms)),
                    ),
                    |d| (true, d),
                )
            }
            Step::LuaContains { text, timeout_ms } => {
                let want = text.to_lowercase();
                wait(bench, *timeout_ms, || {
                    bench
                        .lua_since(since.0)
                        .into_iter()
                        .find(|(_, l)| l.to_lowercase().contains(&want))
                        .map(|(_, l)| l)
                })
                .await
                .map_or(
                    (
                        false,
                        format!(
                            "no Lua line contained \"{text}\" within {} s",
                            secs(*timeout_ms)
                        ),
                    ),
                    |d| (true, d),
                )
            }
            Step::WaitVariable {
                variable,
                value,
                contains,
                timeout_ms,
            } => {
                let matches = |v: &str| {
                    if *contains {
                        v.contains(value.as_str())
                    } else {
                        v == value
                    }
                };
                let seen = wait(bench, *timeout_ms, || {
                    bench
                        .variables_since(since.1)
                        .into_iter()
                        .rev()
                        .find(|(_, n, v)| n.eq_ignore_ascii_case(variable) && matches(v))
                        .map(|(_, _, v)| format!("{variable} = {v}"))
                })
                .await;
                match seen {
                    Some(d) => (true, d),
                    // Setting a variable to the value it already has sends no change.
                    None => match bench.variable_now(variable).await {
                        Some(v) if matches(&v) => {
                            (true, format!("{variable} was already {v} (no change seen)"))
                        }
                        Some(v) => (
                            false,
                            format!(
                                "{variable} is \"{v}\", not \"{value}\", after {} s",
                                secs(*timeout_ms)
                            ),
                        ),
                        None => (
                            false,
                            format!(
                                "{variable} didn't change within {} s, and the device has no variable by that name",
                                secs(*timeout_ms)
                            ),
                        ),
                    },
                }
            }
        };
        out.push(StepResult {
            index,
            step: step.summary(),
            ok: passed,
            ms: started.elapsed().as_millis() as u64,
            detail,
        });
        if !passed {
            ok = false;
            break;
        }
    }
    TestResult {
        name: test.name.clone(),
        ok,
        steps: out,
    }
}

async fn wait(
    bench: &impl Bench,
    timeout_ms: u64,
    mut found: impl FnMut() -> Option<String>,
) -> Option<String> {
    let deadline = Instant::now() + Duration::from_millis(timeout_ms);
    loop {
        if let Some(d) = found() {
            return Some(d);
        }
        if Instant::now() >= deadline {
            return None;
        }
        bench.sleep(POLL).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// A driver that answers SAY_HELLO by printing, setting LAST_HELLO and firing Hello Said.
    #[derive(Default)]
    struct Fake {
        lua: Mutex<Vec<(u64, String)>>,
        vars: Mutex<Vec<(u64, String, String)>>,
        seq: Mutex<u64>,
        sent: Mutex<Vec<String>>,
    }

    impl Fake {
        fn next(&self) -> u64 {
            let mut s = self.seq.lock().unwrap();
            *s += 1;
            *s
        }
    }

    impl Bench for Fake {
        fn mark(&self) -> (u64, u64) {
            let s = *self.seq.lock().unwrap();
            (s, s)
        }
        fn lua_since(&self, seq: u64) -> Vec<(u64, String)> {
            self.lua
                .lock()
                .unwrap()
                .iter()
                .filter(|(s, _)| *s > seq)
                .cloned()
                .collect()
        }
        fn variables_since(&self, seq: u64) -> Vec<(u64, String, String)> {
            self.vars
                .lock()
                .unwrap()
                .iter()
                .filter(|(s, ..)| *s > seq)
                .cloned()
                .collect()
        }
        async fn variable_now(&self, name: &str) -> Option<String> {
            self.vars
                .lock()
                .unwrap()
                .iter()
                .rev()
                .find(|(_, n, _)| n == name)
                .map(|(_, _, v)| v.clone())
        }
        async fn send(
            &self,
            command: &str,
            params: &[Param],
            _to_proxy: bool,
        ) -> Result<(), String> {
            self.sent.lock().unwrap().push(command.to_string());
            if command != "SAY_HELLO" {
                return Err(format!("{command} isn't a command of this driver"));
            }
            let who = params.first().map(|p| p.value.clone()).unwrap_or_default();
            let s = self.next();
            self.lua.lock().unwrap().push((s, format!("Hello, {who}")));
            let s = self.next();
            self.vars
                .lock()
                .unwrap()
                .push((s, "LAST_HELLO".into(), format!("Hello, {who}")));
            let s = self.next();
            self.lua
                .lock()
                .unwrap()
                .push((s, format!("{EVENT_MARK}Hello Said")));
            Ok(())
        }
        async fn sleep(&self, _d: Duration) {
            tokio::task::yield_now().await;
        }
    }

    fn hello(timeout_ms: u64) -> Test {
        Test {
            name: "hello".into(),
            steps: vec![
                Step::SendCommand {
                    command: "SAY_HELLO".into(),
                    params: vec![Param {
                        name: "Who".into(),
                        value: "bench".into(),
                        kind: "STRING".into(),
                    }],
                    to_proxy: false,
                },
                Step::WaitEvent {
                    event: "hello said".into(),
                    timeout_ms,
                },
                Step::WaitVariable {
                    variable: "LAST_HELLO".into(),
                    value: "bench".into(),
                    contains: true,
                    timeout_ms,
                },
                Step::LuaContains {
                    text: "HELLO, BENCH".into(),
                    timeout_ms,
                },
            ],
        }
    }

    #[tokio::test]
    async fn passing_test_reports_every_step() {
        let r = run(&Fake::default(), &hello(1000)).await;
        assert!(r.ok, "{r:?}");
        assert_eq!(r.steps.len(), 4);
        assert_eq!(r.steps[1].detail, "fired Hello Said");
        assert_eq!(r.steps[2].detail, "LAST_HELLO = Hello, bench");
    }

    #[tokio::test]
    async fn a_failed_step_stops_the_test() {
        let mut t = hello(10);
        t.steps.insert(
            1,
            Step::WaitEvent {
                event: "Never".into(),
                timeout_ms: 10,
            },
        );
        let r = run(&Fake::default(), &t).await;
        assert!(!r.ok);
        assert_eq!(r.steps.len(), 2);
        assert!(
            r.steps[1].detail.contains("didn't fire"),
            "{}",
            r.steps[1].detail
        );
    }

    #[tokio::test]
    async fn waits_only_count_what_followed_the_last_command() {
        let f = Fake::default();
        f.send(
            "SAY_HELLO",
            &[Param {
                name: "Who".into(),
                value: "earlier".into(),
                kind: "STRING".into(),
            }],
            false,
        )
        .await
        .unwrap();
        let t = Test {
            name: "stale".into(),
            steps: vec![Step::LuaContains {
                text: "earlier".into(),
                timeout_ms: 10,
            }],
        };
        assert!(!run(&f, &t).await.ok);
    }

    #[tokio::test]
    async fn variable_already_at_the_value_passes() {
        let f = Fake::default();
        f.send(
            "SAY_HELLO",
            &[Param {
                name: "Who".into(),
                value: "x".into(),
                kind: "STRING".into(),
            }],
            false,
        )
        .await
        .unwrap();
        let t = Test {
            name: "v".into(),
            steps: vec![Step::WaitVariable {
                variable: "LAST_HELLO".into(),
                value: "Hello, x".into(),
                contains: false,
                timeout_ms: 10,
            }],
        };
        let r = run(&f, &t).await;
        assert!(r.ok && r.steps[0].detail.contains("already"), "{r:?}");
    }

    #[tokio::test]
    async fn send_errors_fail_the_step() {
        let t = Test {
            name: "bad".into(),
            steps: vec![Step::SendCommand {
                command: "NOPE".into(),
                params: vec![],
                to_proxy: false,
            }],
        };
        let r = run(&Fake::default(), &t).await;
        assert!(!r.ok && r.steps[0].detail.contains("isn't a command"));
    }

    #[test]
    fn file_round_trips_and_add_step_makes_tests() {
        let d = tempfile::tempdir().unwrap();
        let mut f = load(d.path()).unwrap();
        assert!(f.tests.is_empty());
        add_step(&mut f, "hello", Step::Delay { ms: 500 }, None);
        add_step(
            &mut f,
            "hello",
            Step::LuaContains {
                text: "hi".into(),
                timeout_ms: 2000,
            },
            Some(0),
        );
        save(d.path(), &f).unwrap();
        let back = load(d.path()).unwrap();
        assert_eq!(back, f);
        assert_eq!(
            back.tests[0].steps[0].summary(),
            "Lua prints \"hi\" within 2 s"
        );
        let text = std::fs::read_to_string(d.path().join(FILE)).unwrap();
        assert!(text.contains("\"kind\": \"lua_contains\""), "{text}");
    }

    #[test]
    fn steps_parse_with_defaults() {
        let s: Step = serde_json::from_str(r#"{"kind":"wait_event","event":"Pushed"}"#).unwrap();
        assert_eq!(
            s,
            Step::WaitEvent {
                event: "Pushed".into(),
                timeout_ms: 5000
            }
        );
        let s: Step = serde_json::from_str(
            r#"{"kind":"send_command","command":"ON","params":[{"name":"LEVEL","value":"50"}]}"#,
        )
        .unwrap();
        assert!(matches!(s, Step::SendCommand { ref params, .. } if params[0].kind == "STRING"));
    }
}
