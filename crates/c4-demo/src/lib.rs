//! A pretend Director for a house that doesn't exist, so openComposer can be tried with no
//! controller. [`Demo::open`] gives a stream to it; a client connects over that stream as it
//! would to a controller (see the README). [`house`] is the sample project itself.
//!
//! What it is not: a Director. It stores no project changes, and it has no web API, system
//! manager or SSH; a client keeps its own copy of the project for edits and says what the
//! demo can't do.

mod director;
pub mod house;

pub use director::{Demo, VERSION, client_identity};
