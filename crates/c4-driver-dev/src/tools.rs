//! Which development tools this computer has. openComposer runs the user's own copies and
//! installs none; for a missing one it says where to get it.

use std::path::PathBuf;

use crate::template::Copier;

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Tool {
    pub name: &'static str,
    pub path: Option<String>,
    /// What it's for here.
    pub used_for: &'static str,
    /// Where to get it.
    pub install_url: &'static str,
    /// One line on installing it.
    pub install_hint: &'static str,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Tools {
    pub copier: Tool,
    pub uvx: Tool,
    pub pipx: Tool,
    pub make: Tool,
    pub git: Tool,
    pub gh: Tool,
}

impl Tools {
    /// Look each tool up with `which` (a PATH search the caller provides).
    pub fn detect(which: impl Fn(&str) -> Option<PathBuf>) -> Self {
        let find = |n: &str| which(n).map(|p| p.display().to_string());
        Self {
            copier: Tool {
                name: "copier",
                path: find("copier"),
                used_for: "making a project from the Finite Labs template",
                install_url: "https://copier.readthedocs.io/en/stable/#installation",
                install_hint: "Install uv (then uvx runs copier for you), or pipx install copier.",
            },
            uvx: Tool {
                name: "uvx",
                path: find("uvx"),
                used_for: "running copier without installing it",
                install_url: "https://docs.astral.sh/uv/getting-started/installation/",
                install_hint: "Install uv from its website; it brings uvx.",
            },
            pipx: Tool {
                name: "pipx",
                path: find("pipx"),
                used_for: "installing copier (pipx install copier)",
                install_url: "https://pipx.pypa.io/stable/installation/",
                install_hint: "Install pipx, then run pipx install copier.",
            },
            make: Tool {
                name: "make",
                path: find("make"),
                used_for: "building template projects (make init, make package)",
                install_url: "https://www.gnu.org/software/make/",
                install_hint: "On macOS: xcode-select --install. On Windows: from MSYS2 or Chocolatey (choco install make).",
            },
            git: Tool {
                name: "git",
                path: find("git"),
                used_for: "cloning registry drivers and committing fixes",
                install_url: "https://git-scm.com/downloads",
                install_hint: "Install Git from git-scm.com.",
            },
            gh: Tool {
                name: "gh",
                path: find("gh"),
                used_for: "forking a registry driver and opening a pull request in your browser",
                install_url: "https://cli.github.com/",
                install_hint: "Install GitHub CLI, then run gh auth login once.",
            },
        }
    }

    /// How to run copier here: `copier` itself, else `uvx copier`, else `None`.
    pub fn copier(&self) -> Option<Copier> {
        self.copier
            .path
            .clone()
            .map(Copier::Copier)
            .or_else(|| self.uvx.path.clone().map(Copier::Uvx))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with(found: &'static [&'static str]) -> Tools {
        Tools::detect(|n| {
            found
                .contains(&n)
                .then(|| PathBuf::from(format!("/bin/{n}")))
        })
    }

    #[test]
    fn copier_is_preferred_then_uvx() {
        assert_eq!(
            with(&["copier", "uvx"]).copier(),
            Some(Copier::Copier("/bin/copier".into()))
        );
        assert_eq!(
            with(&["uvx"]).copier(),
            Some(Copier::Uvx("/bin/uvx".into()))
        );
        assert_eq!(with(&["git"]).copier(), None);
    }

    #[test]
    fn missing_tools_say_where_to_get_them() {
        let t = with(&[]);
        for tool in [&t.copier, &t.uvx, &t.pipx, &t.make, &t.git, &t.gh] {
            assert!(tool.path.is_none());
            assert!(tool.install_url.starts_with("https://"), "{}", tool.name);
        }
    }
}
