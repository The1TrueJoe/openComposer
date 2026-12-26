//! A project as of one moment: the model, the built-in agents' state and the XML both came
//! from. Read here rather than in the Director client so the client knows no agent types.

use c4_project::Project;

use crate::agents::AgentState;
use crate::director::{Director, DirectorError};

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
        let xml = director.upload().await?;
        Ok(Self { project: Project::parse(&xml)?, agents: AgentState::parse(&xml), xml })
    }
}
