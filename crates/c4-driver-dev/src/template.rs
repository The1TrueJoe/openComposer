//! New driver projects from Finite Labs' Copier template.
//!
//! openComposer doesn't copy, vendor or bundle the template: it runs the user's own `copier`
//! (or `uvx copier`) against the template's repository, into a folder the user picked. The
//! template is AGPL-3.0, so a driver made from it is too; the app says so before it runs.
//!
//! Copier asks its questions on a terminal, which an app doesn't have, so the answers the
//! template has no default for are passed with `--data` and the rest take their defaults
//! (`--defaults`). `--trust` is what the template's own instructions use: it lets the template
//! run its setup tasks.

use std::path::Path;

use crate::Cmd;

pub const TEMPLATE_URL: &str = "https://github.com/finitelabs/control4-driver-template";
pub const TEMPLATE_NAME: &str = "Finite Labs driver template";
pub const AUTHOR: &str = "Finite Labs";
pub const AUTHOR_URL: &str = "https://github.com/finitelabs";
pub const LICENSE: &str = "AGPL-3.0";
pub const LICENSE_URL: &str = "https://www.gnu.org/licenses/agpl-3.0.html";
/// What the user is told before a project is made.
pub const LICENSE_NOTE: &str = "The template is Finite Labs' work, licensed AGPL-3.0. A driver made from it is AGPL-3.0 too: \
    if you share or sell it, you share its source under the same licence.";
/// Building a project made from the template: `make init` once (it sets up the project's
/// Python environment), then `make package`. See the template's README.
pub const BUILD_NOTE: &str = "Build with make init (once), then make package. The project's README lists what the build needs.";

/// Repository visibility the template records (it has no default for it).
#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    serde::Serialize,
    serde::Deserialize,
    schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Visibility {
    #[default]
    Private,
    Public,
}

impl Visibility {
    fn as_str(self) -> &'static str {
        match self {
            Self::Private => "private",
            Self::Public => "public",
        }
    }
}

/// The template's questions that have no default.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
pub struct Answers {
    /// Project (and repository) name, e.g. control4-acme-shades.
    pub project_name: String,
    /// GitHub organisation or user the project will live under.
    pub github_org: String,
    /// Short name the README uses for the driver, e.g. acme_shades.
    pub driver_slug: String,
    /// One line about the driver.
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub visibility: Visibility,
}

impl Answers {
    /// What's wrong with the answers, for the person to fix, or `None`.
    pub fn problem(&self) -> Option<String> {
        let name = self.project_name.trim();
        if name.is_empty() {
            return Some("Give the project a name, e.g. control4-acme-shades.".into());
        }
        if !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
        {
            return Some(
                "The project name becomes a repository name: use letters, digits, - _ and . only."
                    .into(),
            );
        }
        if self.github_org.trim().is_empty() || self.github_org.contains('/') {
            return Some(
                "Say which GitHub account or organisation the project is for (just its name)."
                    .into(),
            );
        }
        let slug = self.driver_slug.trim();
        if slug.is_empty()
            || !slug
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        {
            return Some("The driver's short name uses lowercase letters, digits and _ only, e.g. acme_shades.".into());
        }
        None
    }
}

/// How copier is run on this computer.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(tag = "via", content = "path", rename_all = "snake_case")]
pub enum Copier {
    /// `copier` on PATH.
    Copier(String),
    /// `uvx copier`: uv fetches and runs copier.
    Uvx(String),
}

/// The command that makes a project in `dest` (which must not exist yet, or be empty).
pub fn copier_command(tool: &Copier, a: &Answers, dest: &Path) -> Cmd {
    let (program, mut args) = match tool {
        Copier::Copier(p) => (p.clone(), vec![]),
        Copier::Uvx(p) => (p.clone(), vec!["copier".to_string()]),
    };
    args.extend(["copy", "--trust", "--defaults"].map(String::from));
    let mut data = vec![
        ("project_name", a.project_name.trim().to_string()),
        ("github_org", a.github_org.trim().to_string()),
        ("repo_visibility", a.visibility.as_str().to_string()),
        ("readme_driver_slug", a.driver_slug.trim().to_string()),
    ];
    if let Some(d) = a
        .description
        .as_deref()
        .map(str::trim)
        .filter(|d| !d.is_empty())
    {
        data.push(("project_description", d.to_string()));
    }
    for (k, v) in data {
        args.push("--data".into());
        args.push(format!("{k}={v}"));
    }
    args.push(TEMPLATE_URL.into());
    args.push(dest.to_string_lossy().into_owned());
    Cmd {
        program,
        args,
        cwd: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answers() -> Answers {
        Answers {
            project_name: "control4-acme-shades".into(),
            github_org: "someone".into(),
            driver_slug: "acme_shades".into(),
            description: Some("Acme shades over IP".into()),
            visibility: Visibility::Public,
        }
    }

    #[test]
    fn copier_command_passes_the_answers_and_the_template_url() {
        let c = copier_command(
            &Copier::Copier("/usr/local/bin/copier".into()),
            &answers(),
            Path::new("/tmp/acme"),
        );
        assert_eq!(c.program, "/usr/local/bin/copier");
        assert_eq!(
            c.args,
            [
                "copy",
                "--trust",
                "--defaults",
                "--data",
                "project_name=control4-acme-shades",
                "--data",
                "github_org=someone",
                "--data",
                "repo_visibility=public",
                "--data",
                "readme_driver_slug=acme_shades",
                "--data",
                "project_description=Acme shades over IP",
                TEMPLATE_URL,
                "/tmp/acme",
            ]
        );
    }

    #[test]
    fn uvx_runs_copier_through_uv() {
        let mut a = answers();
        a.description = None;
        a.visibility = Visibility::Private;
        let c = copier_command(&Copier::Uvx("uvx".into()), &a, Path::new("acme"));
        assert_eq!(c.program, "uvx");
        assert_eq!(&c.args[..4], ["copier", "copy", "--trust", "--defaults"]);
        assert!(c.args.contains(&"repo_visibility=private".to_string()));
        assert!(!c.args.iter().any(|x| x.starts_with("project_description")));
        assert_eq!(c.args.last().unwrap(), "acme");
    }

    #[test]
    fn answers_are_checked() {
        assert!(answers().problem().is_none());
        let mut a = answers();
        a.project_name = "has space".into();
        assert!(a.problem().is_some());
        let mut a = answers();
        a.driver_slug = "Acme-Shades".into();
        assert!(a.problem().is_some());
        let mut a = answers();
        a.github_org = "".into();
        assert!(a.problem().is_some());
    }
}
