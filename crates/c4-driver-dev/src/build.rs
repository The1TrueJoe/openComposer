//! How a driver project builds, and which `.c4z` the build made.
//!
//! In order: a build command the user set; the project's own Makefile when it has a `package`
//! target (Finite Labs template projects: `make init` once, then `make package`); otherwise a
//! plain folder with `driver.xml`, which the caller packs with `c4-driver-pack`.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::Cmd;

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Plan {
    /// The project's Makefile. `init` when `make init` has to run first (its environment isn't
    /// set up yet).
    Make { init: bool },
    /// A command the user set, run in the project folder through the system shell.
    Command { command: String },
    /// A folder with no build of its own: `dir` holds driver.xml and is packed as it is.
    Pack { dir: PathBuf },
    /// Nothing to build with.
    Unknown { reason: String },
}

const MAKEFILES: [&str; 3] = ["GNUmakefile", "makefile", "Makefile"];

/// Target names a Makefile defines (`name:` at the start of a line; not variables or patterns).
pub fn makefile_targets(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in text.lines() {
        if line.starts_with(['\t', ' ', '#', '.']) {
            continue;
        }
        let Some((head, rest)) = line.split_once(':') else {
            continue;
        };
        // `x := y` and `x ::= y` are assignments.
        if rest.starts_with('=')
            || rest.starts_with(":=")
            || head.contains('=')
            || head.contains('%')
            || head.contains('$')
        {
            continue;
        }
        for t in head.split_whitespace() {
            if !out.iter().any(|o| o == t) {
                out.push(t.to_string());
            }
        }
    }
    out
}

fn makefile(dir: &Path) -> Option<String> {
    MAKEFILES
        .iter()
        .find_map(|m| std::fs::read_to_string(dir.join(m)).ok())
}

/// The folder holding driver.xml: the project itself, or one folder down (`src/`, `driver/`…).
pub fn driver_dir(dir: &Path) -> Option<PathBuf> {
    if dir.join("driver.xml").is_file() {
        return Some(dir.to_path_buf());
    }
    let mut subs: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| {
            p.is_dir()
                && !p
                    .file_name()
                    .is_some_and(|n| n.to_string_lossy().starts_with('.'))
        })
        .filter(|p| p.join("driver.xml").is_file())
        .collect();
    subs.sort();
    // Only when it's unambiguous.
    (subs.len() == 1).then(|| subs.remove(0))
}

pub fn plan(dir: &Path, custom: Option<&str>) -> Plan {
    if let Some(c) = custom.map(str::trim).filter(|c| !c.is_empty()) {
        return Plan::Command {
            command: c.to_string(),
        };
    }
    if let Some(text) = makefile(dir) {
        let targets = makefile_targets(&text);
        if targets.iter().any(|t| t == "package") {
            let init = targets.iter().any(|t| t == "init") && !dir.join(".venv").exists();
            return Plan::Make { init };
        }
    }
    match driver_dir(dir) {
        Some(d) => Plan::Pack { dir: d },
        None => Plan::Unknown {
            reason: "This folder has no Makefile with a package target and no driver.xml (here or one folder down). \
                Set a build command for it, or point openComposer at the folder that holds driver.xml."
                .into(),
        },
    }
}

/// The commands a plan runs, in order (none for [`Plan::Pack`], which packs in-process).
pub fn steps(plan: &Plan, dir: &Path, make: &str) -> Vec<Cmd> {
    match plan {
        Plan::Make { init } => {
            let mut v = Vec::new();
            if *init {
                v.push(Cmd::new(make, ["init"]).current_dir(dir));
            }
            v.push(Cmd::new(make, ["package"]).current_dir(dir));
            v
        }
        Plan::Command { command } => vec![shell(command).current_dir(dir)],
        Plan::Pack { .. } | Plan::Unknown { .. } => Vec::new(),
    }
}

/// A command line run by the system shell.
pub fn shell(command: &str) -> Cmd {
    if cfg!(windows) {
        Cmd::new("cmd", ["/C", command])
    } else {
        Cmd::new("sh", ["-c", command])
    }
}

/// `.c4z` files under `dir` written at or after `since`, newest first. Skips version control,
/// Python environments and node_modules.
pub fn built_packages(dir: &Path, since: SystemTime) -> Vec<PathBuf> {
    let mut found: Vec<(SystemTime, PathBuf)> = walkdir::WalkDir::new(dir)
        .max_depth(5)
        .into_iter()
        .filter_entry(|e| {
            !matches!(
                e.file_name().to_str(),
                Some(".git" | ".venv" | "venv" | "node_modules" | "__pycache__")
            )
        })
        .filter_map(|e| e.ok())
        .filter(|e| {
            e.file_type().is_file()
                && e.path()
                    .extension()
                    .is_some_and(|x| x.eq_ignore_ascii_case("c4z"))
        })
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path().to_path_buf())))
        .filter(|(t, _)| *t >= since)
        .collect();
    found.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    found.into_iter().map(|(_, p)| p).collect()
}

/// A driver file name for a packed folder: the folder's name, lowercase, `.c4z`.
pub fn default_filename(dir: &Path) -> String {
    let base = dir
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "driver".into());
    let clean: String = base
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || "_-.".contains(c) {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect();
    format!("{}.c4z", clean.trim_matches('_'))
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAKEFILE: &str = "DISTRIBUTIONS := oss\nVENV := .venv\n\nhelp: ## Show this help\n\t@echo help\ninit: $(VENV_STAMP) ## setup\n\
        package: preprocess docs ## build\n\t@echo pkg\n.PHONY: package init\n%.o: %.c\n\tcc\n";

    #[test]
    fn reads_makefile_targets() {
        assert_eq!(makefile_targets(MAKEFILE), ["help", "init", "package"]);
    }

    #[test]
    fn plans_in_order() {
        let d = tempfile::tempdir().unwrap();
        assert!(matches!(plan(d.path(), None), Plan::Unknown { .. }));
        std::fs::write(d.path().join("driver.xml"), "<devicedata/>").unwrap();
        assert_eq!(
            plan(d.path(), None),
            Plan::Pack {
                dir: d.path().to_path_buf()
            }
        );
        std::fs::write(d.path().join("Makefile"), MAKEFILE).unwrap();
        assert_eq!(plan(d.path(), None), Plan::Make { init: true });
        std::fs::create_dir(d.path().join(".venv")).unwrap();
        assert_eq!(plan(d.path(), None), Plan::Make { init: false });
        assert_eq!(
            plan(d.path(), Some(" ./build.sh ")),
            Plan::Command {
                command: "./build.sh".into()
            }
        );
    }

    #[test]
    fn make_steps_run_init_first_when_needed() {
        let s = steps(&Plan::Make { init: true }, Path::new("/p"), "make");
        assert_eq!(
            s.iter().map(Cmd::display).collect::<Vec<_>>(),
            ["make init", "make package"]
        );
        assert_eq!(s[0].cwd.as_deref(), Some(Path::new("/p")));
        assert_eq!(
            steps(&Plan::Make { init: false }, Path::new("/p"), "make").len(),
            1
        );
    }

    #[test]
    fn finds_driver_xml_one_folder_down() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("src")).unwrap();
        std::fs::write(d.path().join("src/driver.xml"), "<devicedata/>").unwrap();
        assert_eq!(
            plan(d.path(), None),
            Plan::Pack {
                dir: d.path().join("src")
            }
        );
    }

    #[test]
    fn finds_new_packages_newest_first() {
        let d = tempfile::tempdir().unwrap();
        let since = SystemTime::now() - std::time::Duration::from_secs(2);
        std::fs::create_dir_all(d.path().join("build/oss")).unwrap();
        std::fs::create_dir_all(d.path().join(".venv")).unwrap();
        std::fs::write(d.path().join("build/oss/acme.c4z"), "z").unwrap();
        std::fs::write(d.path().join(".venv/other.c4z"), "z").unwrap();
        let found = built_packages(d.path(), since);
        assert_eq!(found, [d.path().join("build/oss/acme.c4z")]);
        assert!(
            built_packages(
                d.path(),
                SystemTime::now() + std::time::Duration::from_secs(60)
            )
            .is_empty()
        );
    }

    #[test]
    fn default_filename_is_tidy() {
        assert_eq!(
            default_filename(Path::new("/x/Acme Shades")),
            "acme_shades.c4z"
        );
    }
}
