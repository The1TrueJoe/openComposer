//! Working on a registry driver's code: fork and clone it, then prepare a pull request.
//!
//! With GitHub CLI (`gh`): clone the repository, then `gh repo fork --remote` makes the user's
//! fork their `origin` and the original `upstream`. With plain git: clone the repository; the
//! user forks it on GitHub and adds the fork as a remote themselves.
//!
//! A pull request is prepared here (a branch and a commit) and handed back as commands and a
//! compare page. Pushing to the fork and `gh pr create --web` run only when the user clicks
//! "Open a pull request" in the app, and then the browser opens for them to finish: nothing
//! is ever posted on the user's behalf.

use std::path::Path;

use crate::Cmd;

/// `owner/repo` from a GitHub remote URL (https or ssh), or `None` for anything else.
pub fn github_repo(url: &str) -> Option<String> {
    let url = url.trim();
    let rest = url
        .strip_prefix("https://github.com/")
        .or_else(|| url.strip_prefix("http://github.com/"))
        .or_else(|| url.strip_prefix("git@github.com:"))
        .or_else(|| url.strip_prefix("ssh://git@github.com/"))?;
    let rest = rest.trim_end_matches('/').trim_end_matches(".git");
    let mut parts = rest.split('/');
    let (owner, repo) = (parts.next()?, parts.next()?);
    (!owner.is_empty() && !repo.is_empty() && parts.next().is_none())
        .then(|| format!("{owner}/{repo}"))
}

/// The commands that fork and clone `repo` (`owner/repo`) into `dest`.
pub fn fork_and_clone(repo: &str, dest: &Path, gh: Option<&str>, git: &str) -> Vec<Cmd> {
    let dest_s = dest.to_string_lossy().into_owned();
    match gh {
        Some(gh) => vec![
            Cmd::new(gh, ["repo", "clone", repo, dest_s.as_str()]),
            Cmd::new(gh, ["repo", "fork", "--remote"]).current_dir(dest),
        ],
        None => vec![Cmd::new(
            git,
            [
                "clone",
                format!("https://github.com/{repo}.git").as_str(),
                dest_s.as_str(),
            ],
        )],
    }
}

/// A branch name from a short description: `fix/<words>`.
pub fn branch_name(title: &str) -> String {
    let slug: String = title
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect::<String>()
        .split('-')
        .filter(|w| !w.is_empty())
        .take(6)
        .collect::<Vec<_>>()
        .join("-");
    format!(
        "fix/{}",
        if slug.is_empty() {
            "driver".to_string()
        } else {
            slug
        }
    )
}

/// Branch and commit everything changed in `dir`. Runs locally only.
pub fn prepare(dir: &Path, git: &str, branch: &str, message: &str) -> Vec<Cmd> {
    vec![
        Cmd::new(git, ["switch", "-c", branch]).current_dir(dir),
        Cmd::new(git, ["add", "-A"]).current_dir(dir),
        Cmd::new(git, ["commit", "-m", message]).current_dir(dir),
    ]
}

/// Push the branch to the user's fork (`origin`).
pub fn push(dir: &Path, git: &str, branch: &str) -> Cmd {
    Cmd::new(git, ["push", "-u", "origin", branch]).current_dir(dir)
}

/// Open the pull request form in the browser, against `upstream` (`owner/repo`), for the user
/// to finish. Pushes nothing by itself.
pub fn pr_create(dir: &Path, gh: &str, upstream: &str, title: &str, body: &str) -> Cmd {
    Cmd::new(
        gh,
        [
            "pr", "create", "--web", "--repo", upstream, "--title", title, "--body", body,
        ],
    )
    .current_dir(dir)
}

/// GitHub's page comparing the fork's branch with the original repository's default branch,
/// where the user can open the pull request themselves.
pub fn compare_url(upstream: &str, fork_owner: &str, branch: &str) -> String {
    format!("https://github.com/{upstream}/compare/{fork_owner}:{branch}?expand=1")
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct Ran {
    pub command: String,
    pub ok: bool,
    pub output: String,
}

/// Run commands in order until one fails. `path` is the PATH to run them with.
pub fn run_all(cmds: &[Cmd], path: Option<&str>) -> Vec<Ran> {
    let mut out = Vec::new();
    for c in cmds {
        let mut command = c.command();
        if let Some(p) = path {
            command.env("PATH", p);
        }
        let r = match command.output() {
            Ok(o) => Ran {
                command: c.display(),
                ok: o.status.success(),
                output: format!(
                    "{}{}",
                    String::from_utf8_lossy(&o.stdout),
                    String::from_utf8_lossy(&o.stderr)
                )
                .trim()
                .to_string(),
            },
            Err(e) => Ran {
                command: c.display(),
                ok: false,
                output: format!("couldn't run {}: {e}", c.program),
            },
        };
        let ok = r.ok;
        out.push(r);
        if !ok {
            break;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn reads_github_remotes() {
        assert_eq!(
            github_repo("https://github.com/finitelabs/control4-esphome.git").as_deref(),
            Some("finitelabs/control4-esphome")
        );
        assert_eq!(
            github_repo("git@github.com:someone/HA.Light.git").as_deref(),
            Some("someone/HA.Light")
        );
        assert_eq!(
            github_repo("https://github.com/a/b/").as_deref(),
            Some("a/b")
        );
        assert_eq!(github_repo("https://gitlab.com/a/b"), None);
        assert_eq!(github_repo("https://github.com/a"), None);
    }

    #[test]
    fn fork_and_clone_commands() {
        let dest = PathBuf::from("/work/esphome");
        let with_gh = fork_and_clone("finitelabs/control4-esphome", &dest, Some("gh"), "git");
        assert_eq!(
            with_gh.iter().map(Cmd::display).collect::<Vec<_>>(),
            [
                "gh repo clone finitelabs/control4-esphome /work/esphome",
                "gh repo fork --remote"
            ]
        );
        assert_eq!(with_gh[1].cwd.as_deref(), Some(dest.as_path()));
        let plain = fork_and_clone("finitelabs/control4-esphome", &dest, None, "git");
        assert_eq!(
            plain[0].display(),
            "git clone https://github.com/finitelabs/control4-esphome.git /work/esphome"
        );
    }

    #[test]
    fn pull_request_commands() {
        let d = Path::new("/w");
        assert_eq!(
            branch_name("Fix the ON state, again!"),
            "fix/fix-the-on-state-again"
        );
        assert_eq!(branch_name("!!"), "fix/driver");
        let p = prepare(d, "git", "fix/x", "Fix x");
        assert_eq!(
            p.iter().map(Cmd::display).collect::<Vec<_>>(),
            [
                "git switch -c fix/x",
                "git add -A",
                "git commit -m \"Fix x\""
            ]
        );
        assert_eq!(
            push(d, "git", "fix/x").display(),
            "git push -u origin fix/x"
        );
        assert_eq!(
            pr_create(d, "gh", "o/r", "Fix x", "Tested").display(),
            "gh pr create --web --repo o/r --title \"Fix x\" --body Tested"
        );
        assert_eq!(
            compare_url("o/r", "me", "fix/x"),
            "https://github.com/o/r/compare/me:fix/x?expand=1"
        );
    }

    fn git(dir: &Path, args: &[&str]) {
        let o = std::process::Command::new("git")
            .args(args)
            .current_dir(dir)
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@example.invalid")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@example.invalid")
            .output()
            .expect("git runs");
        assert!(
            o.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&o.stderr)
        );
    }

    /// Prepare and push against a local bare repository standing in for the fork: no network.
    #[test]
    fn dry_run_against_a_local_bare_repository() {
        let root = tempfile::tempdir().unwrap();
        let fork = root.path().join("fork.git");
        let work = root.path().join("work");
        std::fs::create_dir_all(&work).unwrap();
        git(
            root.path(),
            &["init", "--bare", "-b", "main", fork.to_str().unwrap()],
        );
        git(&work, &["init", "-b", "main"]);
        std::fs::write(work.join("driver.lua"), "print('v1')\n").unwrap();
        git(&work, &["add", "-A"]);
        git(&work, &["commit", "-m", "first"]);
        git(&work, &["remote", "add", "origin", fork.to_str().unwrap()]);
        git(&work, &["push", "-u", "origin", "main"]);

        std::fs::write(work.join("driver.lua"), "print('v2')\n").unwrap();
        let branch = branch_name("Print v2");
        let mut cmds = prepare(&work, "git", &branch, "Print v2");
        cmds.push(push(&work, "git", &branch));
        let committer = [
            ("GIT_AUTHOR_NAME", "t"),
            ("GIT_AUTHOR_EMAIL", "t@example.invalid"),
            ("GIT_COMMITTER_NAME", "t"),
            ("GIT_COMMITTER_EMAIL", "t@example.invalid"),
        ];
        for c in &cmds {
            let mut command = c.command();
            command.envs(committer);
            let o = command.output().unwrap();
            assert!(
                o.status.success(),
                "{}: {}",
                c.display(),
                String::from_utf8_lossy(&o.stderr)
            );
        }
        let heads = std::process::Command::new("git")
            .args(["ls-remote", "--heads", fork.to_str().unwrap()])
            .output()
            .unwrap();
        let heads = String::from_utf8_lossy(&heads.stdout);
        assert!(heads.contains("refs/heads/fix/print-v2"), "{heads}");
        // run_all stops at the first failure.
        let ran = run_all(
            &[
                Cmd::new("git", ["switch", "-c", "fix/print-v2"]).current_dir(&work),
                Cmd::new("git", ["status"]).current_dir(&work),
            ],
            None,
        );
        assert_eq!(ran.len(), 1);
        assert!(!ran[0].ok);
    }
}
