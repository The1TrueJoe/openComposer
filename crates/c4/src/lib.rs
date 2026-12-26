//! Control4 Director client: protocol, project model, semantic diff, `.c4p` backups,
//! SDDP discovery, the online driver database and the OS update catalog.
//!
//! The system manager (`c4-sysman`), the web API (`c4-webapi`), Zigbee meshes (`c4-zigbee`),
//! the media database (`c4-media`),
//! the remote-support relay finder (`c4-director`) and the c4soap protocol with its
//! `<devicecommand>` builder (`control4-soap`) are crates of their own.
//!
//! Nothing here knows about the desktop app or MCP; `app/` builds on it.

pub mod agent_ops;
pub mod agents;
pub mod c4p;
pub mod camera;
pub mod controller_files;
pub mod devicecommand;
pub mod dialect;
pub mod diff;
pub mod director;
pub mod driver_update;
pub mod driver_docs;
pub mod driver_updates;
pub mod drivers;
pub mod intercom;
pub mod keypad;
pub mod lua_output;
pub mod migrate;
pub mod model;
pub mod navigator;
pub mod ops;
pub mod program;
pub mod reach;
pub mod registry;
pub mod relay;
pub mod remote;
pub mod scenes;
pub mod sddp;
pub mod state_tree;
pub mod swap;
// ponytail: for modules not yet switched to `control4_soap` itself; goes in crate split stage B.
pub use control4_soap::{soap, xml};

/// How openComposer identifies itself to a controller's HTTP services (the web API broker and
/// driver web tabs): the honest product name and version. It deliberately does not impersonate
/// Composer.
pub const USER_AGENT: &str = concat!("openComposer/", env!("CARGO_PKG_VERSION"));
pub mod takeover;
pub mod ui_events;
pub mod undo;
pub mod user_access;
pub mod updates;
pub mod variable_events;
pub mod zigbee_status;

pub use director::{Catalog, Director, DirectorError, DirectorInfo, Snapshot};
pub use model::{Names, Project};
pub use ops::Op;
pub use soap::Identity;
