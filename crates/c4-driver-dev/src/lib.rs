//! Driver development on this computer, without a controller.
//!
//! - [`template`]: a new driver project from Finite Labs' Copier template, run with the user's
//!   own `copier` (or `uvx copier`). Nothing of the template is copied into openComposer.
//! - [`build`]: how a project builds (its own `make package`, a command the user set, or a plain
//!   folder for `c4-driver-pack`) and which `.c4z` a build produced.
//! - [`tests`]: the saved test steps (`opencomposer-tests.json`) and a runner over any [`tests::Bench`].
//! - [`git`]: the `git`/`gh` commands to fork and clone a registry driver and to prepare a pull
//!   request. Opening the pull request is left to the user.
//! - [`tools`]: which of those tools this computer has, and where to get the missing ones.
//!
//! What this is not: a controller client. Installing and testing on a controller is the app's.

pub mod build;
pub mod git;
pub mod template;
pub mod tests;
pub mod tools;

use std::path::PathBuf;

/// A program and its arguments, run without a shell, shown to the user as one line.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Cmd {
    pub program: String,
    pub args: Vec<String>,
    /// Folder to run in (the current one when `None`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cwd: Option<PathBuf>,
}

impl Cmd {
    pub fn new(
        program: impl Into<String>,
        args: impl IntoIterator<Item = impl Into<String>>,
    ) -> Self {
        Self {
            program: program.into(),
            args: args.into_iter().map(Into::into).collect(),
            cwd: None,
        }
    }

    pub fn current_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.cwd = Some(dir.into());
        self
    }

    /// The command as a person would type it, quoting what needs quoting.
    pub fn display(&self) -> String {
        std::iter::once(self.program.as_str())
            .chain(self.args.iter().map(String::as_str))
            .map(quote)
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// A `std::process::Command` for it (the caller sets PATH and output handling).
    pub fn command(&self) -> std::process::Command {
        let mut c = std::process::Command::new(&self.program);
        c.args(&self.args);
        if let Some(d) = &self.cwd {
            c.current_dir(d);
        }
        c
    }
}

fn quote(s: &str) -> String {
    if !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_./\\:=@+,%".contains(c))
    {
        s.to_string()
    } else {
        format!("\"{}\"", s.replace('"', "\\\""))
    }
}

#[cfg(test)]
mod cmd_tests {
    use super::Cmd;

    #[test]
    fn display_quotes_spaces_and_quotes() {
        let c = Cmd::new("git", ["commit", "-m", "Fix the \"on\" state"]);
        assert_eq!(c.display(), r#"git commit -m "Fix the \"on\" state""#);
        assert_eq!(Cmd::new("make", ["package"]).display(), "make package");
    }
}
