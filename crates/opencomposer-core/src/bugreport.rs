//! "Report a bug": what openComposer knows about a problem, gathered into one text with the
//! things that identify a house or a person taken out, for the person to read and attach to a
//! GitHub issue. Nothing is sent anywhere from here.

use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

use regex::Regex;
use serde::Serialize;

use crate::state::App;

/// Lines of the app's log to include, newest last.
const LOG_LINES: usize = 1500;
/// Activity entries to include, newest last.
const ACTIVITY: usize = 200;

#[derive(Clone, Debug, Serialize)]
pub struct BugReport {
    /// The whole report, already anonymized.
    pub text: String,
    pub version: String,
    /// "macOS 15.2 (aarch64)".
    pub os: String,
    /// "OS 3.3.3.660628" for the active controller, when connected.
    pub controller: Option<String>,
    /// How many distinct things were replaced, by kind ("addresses": 3, ...).
    pub removed: Vec<(String, usize)>,
}

pub async fn collect(app: &Arc<App>, version: &str, include_log: bool) -> BugReport {
    let os = os_description();
    let config = app.config();
    let mut r = redactor(&config.directors, hostname());

    let connected = app.connected().await;
    let mut controller = None;
    let mut text = String::new();
    text.push_str(&format!("openComposer {version}\n{os}\n\n## Controllers\n"));
    if config.directors.is_empty() {
        text.push_str("None set up.\n");
    }
    for d in &config.directors {
        let on = connected.contains(&d.id);
        let info = if on { app.session(Some(&d.id)).await.ok().map(|s| s.director.info.clone()) } else { None };
        let os = info.as_ref().map(|i| format!("OS {}", i.version));
        if Some(&d.id) == config.active_director.as_ref() {
            controller = os.clone();
        }
        text.push_str(&format!(
            "- {} at {}: {}, {}{}{}\n",
            d.name,
            d.host,
            if on { "connected" } else { "not connected" },
            format!("{:?}", d.mode).to_lowercase(),
            os.map(|o| format!(", {o}")).unwrap_or_default(),
            if Some(&d.id) == config.active_director.as_ref() { " (active)" } else { "" },
        ));
    }

    text.push_str("\n## Recent activity\n");
    let activity = app.activity();
    let start = activity.len().saturating_sub(ACTIVITY);
    if activity.is_empty() {
        text.push_str("Nothing yet.\n");
    }
    for a in &activity[start..] {
        text.push_str(&format!(
            "{} {} {} {} ({} ms): {}\n",
            a.at.format("%Y-%m-%d %H:%M:%S"),
            if a.ok { "ok  " } else { "FAIL" },
            a.source,
            a.tool,
            a.ms,
            a.summary.replace('\n', " "),
        ));
    }

    if include_log {
        text.push_str("\n## App log\n");
        text.push_str(&log_tail(app, LOG_LINES));
        text.push('\n');
    }

    let text = r.apply(&text);
    BugReport { text, version: version.to_string(), os, controller, removed: r.counts() }
}

/// The anonymizer with every name the person chose (controllers, proxies, this computer)
/// and their home folder loaded. Crash records use it too, so both say the same things.
pub(crate) fn redactor(directors: &[c4_site::Site], host: Option<String>) -> Redactor {
    let mut r = Redactor::new();
    // Longest first (`Redactor::name` sorts) so a name that contains another is replaced whole.
    let mut names: Vec<(String, &'static str)> = vec![];
    for d in directors {
        names.push((d.name.clone(), "controller"));
        names.push((d.host.clone(), "controller"));
        names.extend(d.address.clone().map(|a| (a, "controller")));
        if let Ok(c4_net::Route::Socks5(p)) = d.route() {
            names.push((p.host, "proxy"));
        }
    }
    if let Some(h) = host {
        names.push((h, "computer"));
    }
    if let Some(home) = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }) {
        r.home = Some(home.to_string_lossy().into_owned());
    }
    for (n, kind) in names {
        r.name(&n, kind);
    }
    r
}

fn log_tail(app: &App, n: usize) -> String {
    log_tail_in(&app.paths.logs(), n)
}

/// The last `n` lines of the newest two rolling log files in `dir`.
pub(crate) fn log_tail_in(dir: &std::path::Path, n: usize) -> String {
    let mut files: Vec<_> = std::fs::read_dir(dir).map(|d| d.flatten().map(|e| e.path()).filter(|p| p.is_file()).collect()).unwrap_or_default();
    files.sort();
    let mut text = String::new();
    for p in files.iter().rev().take(2).rev() {
        if let Ok(s) = std::fs::read_to_string(p) {
            text.push_str(&s);
        }
    }
    let lines: Vec<&str> = text.lines().collect();
    if lines.is_empty() {
        return "No log entries yet.".into();
    }
    lines[lines.len().saturating_sub(n)..].join("\n")
}

pub(crate) fn hostname() -> Option<String> {
    let out = std::process::Command::new("hostname").output().ok()?;
    let h = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let short = h.split('.').next().unwrap_or("").to_string();
    (short.len() > 1).then_some(short)
}

pub(crate) fn os_description() -> String {
    let arch = std::env::consts::ARCH;
    let version = || -> Option<String> {
        if cfg!(target_os = "macos") {
            let out = std::process::Command::new("sw_vers").arg("-productVersion").output().ok()?;
            Some(format!("macOS {}", String::from_utf8_lossy(&out.stdout).trim()))
        } else if cfg!(target_os = "windows") {
            let out = std::process::Command::new("cmd").args(["/C", "ver"]).output().ok()?;
            Some(String::from_utf8_lossy(&out.stdout).trim().to_string())
        } else {
            let s = std::fs::read_to_string("/etc/os-release").ok()?;
            let line = s.lines().find(|l| l.starts_with("PRETTY_NAME="))?;
            Some(line.trim_start_matches("PRETTY_NAME=").trim_matches('"').to_string())
        }
    };
    format!("{} ({arch})", version().filter(|v| !v.is_empty()).unwrap_or_else(|| std::env::consts::OS.to_string()))
}

// ---- anonymizing ---------------------------------------------------------------------------

/// Replaces what identifies a house or a person with stand-ins that stay the same across the
/// report (the same address is always `<ip-2>`), so a log still reads as a story.
pub struct Redactor {
    names: Vec<(String, &'static str)>,
    pub home: Option<String>,
    seen: HashMap<(&'static str, String), usize>,
    next: HashMap<&'static str, usize>,
}

fn rules() -> &'static [(&'static str, Regex)] {
    static R: OnceLock<Vec<(&'static str, Regex)>> = OnceLock::new();
    R.get_or_init(|| {
        let r = |s: &str| Regex::new(s).expect("valid pattern");
        vec![
            // Secrets first, so nothing inside them is matched as something milder.
            ("secret", r(r"(?i)\bbearer\s+[A-Za-z0-9._~+/=-]{8,}|\bBasic\s+[A-Za-z0-9+/]{16,}={0,2}")),
            ("secret", r(r#"(?i)\b(password|passwd|pwd|token|secret|api[_-]?key|authorization|cookie|pin)\b(\s*[=:]\s*|"\s*:\s*")("[^"]*"|[^\s,;&"'}]+)"#)),
            // PINs and codes an agent stores as XML, plain or escaped inside another reply.
            ("secret", r(r"(?i)(<(?:password|passwd|pin|pin_?code|passcode|user_?code|access_?code|code)\b[^>/]*)(>)([^<]+)")),
            ("secret", r(r"(?i)(&lt;(?:password|passwd|pin|pin_?code|passcode|user_?code|access_?code|code)\b[^&]*?)(&gt;)([^&]+)")),
            ("secret", r(r"\beyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}\b")),
            ("secret", r(r"-----BEGIN [A-Z ]+-----[\s\S]*?-----END [A-Z ]+-----")),
            ("email", r(r"\b[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}\b")),
            ("uuid", r(r"(?i)\b[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}\b")),
            ("fingerprint", r(r"(?i)\b[0-9a-f]{32,}\b|\b(?:[0-9a-f]{2}:){15,}[0-9a-f]{2}\b")),
            ("mac", r(r"(?i)\b[0-9a-f]{1,2}(?::[0-9a-f]{1,2}){5}\b|\b[0-9a-f]{2}(?:-[0-9a-f]{2}){5}\b")),
            // Control4 names carry the MAC: control4_ea1_000FFF9163CB, Living-EA1-000FFF9163CB.
            ("mac", r(r"(?i)000fff[0-9a-f]{6}")),
            ("ip", r(r"\b(?:25[0-5]|2[0-4]\d|1?\d?\d)(?:\.(?:25[0-5]|2[0-4]\d|1?\d?\d)){3}\b")),
            ("ip", r(r"(?i)\b(?:[0-9a-f]{1,4}:){3,7}[0-9a-f]{1,4}\b|\bfe80::[0-9a-f:]+")),
            ("path", r(r"(?i)(/Users/|/home/|[A-Z]:\\Users\\)[^/\\\s]+")),
        ]
    })
}

impl Default for Redactor {
    fn default() -> Self {
        Self::new()
    }
}

impl Redactor {
    pub fn new() -> Self {
        Self { names: vec![], home: None, seen: HashMap::new(), next: HashMap::new() }
    }

    /// Something the person named (a controller, a computer): replaced wherever it appears.
    pub fn name(&mut self, name: &str, kind: &'static str) {
        let n = name.trim();
        if n.len() >= 3 && !self.names.iter().any(|(x, _)| x == n) {
            self.names.push((n.to_string(), kind));
            self.names.sort_by_key(|(x, _)| std::cmp::Reverse(x.len()));
        }
    }

    fn token(&mut self, kind: &'static str, value: &str) -> String {
        if kind == "secret" {
            *self.next.entry(kind).or_default() += 1;
            return "<removed>".into();
        }
        let key = (kind, value.to_lowercase());
        let n = match self.seen.get(&key) {
            Some(n) => *n,
            None => {
                let n = self.next.entry(kind).or_default();
                *n += 1;
                let n = *n;
                self.seen.insert(key, n);
                n
            }
        };
        format!("<{kind}-{n}>")
    }

    pub fn apply(&mut self, text: &str) -> String {
        let mut s = text.to_string();
        if let Some(home) = self.home.clone().filter(|h| h.len() > 3) {
            s = s.replace(&home, "~");
        }
        for (name, kind) in self.names.clone() {
            if s.contains(&name) {
                let t = self.token(kind, &name);
                s = s.replace(&name, &t);
            }
        }
        for (kind, re) in rules() {
            let kind = *kind;
            s = re
                .replace_all(&s, |c: &regex::Captures| {
                    let m = &c[0];
                    match kind {
                        "ip" if is_harmless_ip(m) => m.to_string(),
                        // Keep the key, drop the value: "password=<removed>".
                        "secret" if c.get(3).is_some() => format!("{}{}<removed>", &c[1], &c[2]),
                        "path" => format!("{}<user>", &c[1]),
                        _ => self.token(kind, m),
                    }
                })
                .into_owned();
        }
        s
    }

    pub fn counts(&self) -> Vec<(String, usize)> {
        let label = |k: &str| match k {
            "ip" => "addresses",
            "mac" => "hardware addresses",
            "controller" => "controller names",
            "computer" => "computer names",
            "email" => "email addresses",
            "uuid" => "ids",
            "fingerprint" => "fingerprints and keys",
            "secret" => "passwords and tokens",
            _ => "other",
        };
        let mut v: Vec<(String, usize)> = self.next.iter().map(|(k, n)| (label(k).to_string(), *n)).collect();
        v.sort();
        v
    }
}

/// Loopback, unspecified and broadcast addresses say nothing about a house, and a version
/// number like 3.3.3.660628 isn't an address (the last part is over 255, so it never matches).
fn is_harmless_ip(s: &str) -> bool {
    matches!(s, "127.0.0.1" | "0.0.0.0" | "255.255.255.255" | "255.255.255.0") || s.starts_with("127.")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn red(text: &str) -> String {
        let mut r = Redactor::new();
        r.name("Living Room EA", "controller");
        r.name("ea1.local", "controller");
        r.home = Some("/Users/sam".into());
        r.apply(text)
    }

    #[test]
    fn addresses_get_the_same_stand_in_each_time() {
        let out = red("connect 192.168.1.20:5021 failed; retry 192.168.1.20 then 10.0.0.7");
        assert_eq!(out, "connect <ip-1>:5021 failed; retry <ip-1> then <ip-2>");
    }

    #[test]
    fn loopback_and_versions_stay() {
        let out = red("listening on 127.0.0.1:7710, controller OS 3.3.3.660628");
        assert_eq!(out, "listening on 127.0.0.1:7710, controller OS 3.3.3.660628");
    }

    #[test]
    fn names_macs_and_control4_names_go() {
        let out = red("Living Room EA (control4_ea1_000FFF9163CB, 00:0f:ff:91:63:cb) at ea1.local");
        assert_eq!(out, "<controller-1> (control4_ea1_<mac-2>, <mac-1>) at <controller-2>");
    }

    #[test]
    fn secrets_keep_their_key() {
        let out = red(r#"Authorization: Bearer abcdef0123456789 password=hunter22 {"token":"xyz123"}"#);
        assert!(!out.contains("abcdef0123456789") && !out.contains("hunter22") && !out.contains("xyz123"), "{out}");
        assert!(out.contains("password=<removed>"), "{out}");
    }

    #[test]
    fn agent_codes_are_removed() {
        let out = red("<control4_agent_access><code>4821</code><hide_digits>True</hide_digits></control4_agent_access> &lt;pin_code&gt;9911&lt;/pin_code&gt;");
        assert!(!out.contains("4821") && !out.contains("9911"), "{out}");
        assert!(out.contains("<code><removed></code>") && out.contains("<hide_digits>True"), "{out}");
    }

    #[test]
    fn home_paths_emails_and_ids() {
        let out = red("wrote /Users/sam/Library/x.log and /home/alex/y for joe@example.com id 3f2504e0-4f89-11d3-9a0c-0305e82c3301");
        assert_eq!(out, "wrote ~/Library/x.log and /home/<user>/y for <email-1> id <uuid-1>");
    }

    #[test]
    fn long_hex_is_a_fingerprint() {
        let out = red("pin 9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08");
        assert_eq!(out, "pin <fingerprint-1>");
    }

    #[test]
    fn counts_by_kind() {
        let mut r = Redactor::new();
        r.apply("1.2.3.4 5.6.7.8 1.2.3.4 a@b.co");
        let c = r.counts();
        assert!(c.contains(&("addresses".into(), 2)) && c.contains(&("email addresses".into(), 1)), "{c:?}");
    }
}
