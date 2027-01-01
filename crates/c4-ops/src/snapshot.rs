//! A project as of one moment: the model, the built-in agents' state and the XML both came
//! from. Read here rather than in the Director client so the client knows no agent types.

use c4_project::Project;

use crate::agents::AgentState;
use c4_director::{Director, DirectorError};

/// A project as of one moment, with the XML it came from (kept for backups).
#[derive(Clone, Debug)]
pub struct Snapshot {
    pub project: Project,
    /// Built-in agents' stored state, parsed from the same `xml`. Kept beside `project` so the
    /// model carries no agent types; predict/diff/approval take it alongside the project.
    pub agents: AgentState,
    pub xml: String,
}

impl Snapshot {
    /// The whole project, as a backup would capture it.
    pub async fn read(director: &Director) -> Result<Self, DirectorError> {
        Self::from_xml(director.upload().await?)
    }

    /// A project from its XML. Blocking: a big project takes a while to parse.
    pub fn from_xml(xml: String) -> Result<Self, DirectorError> {
        Ok(Self { project: Project::parse(&xml)?, agents: AgentState::parse(&xml), xml })
    }
}
