//! A client for a Control4 controller's Director.
//!
//! For now it holds only [`sidecar`]: finding Composer Pro's remote-support relay on this
//! computer so a Director can be reached through it. The c4soap session, the per-version dialects
//! and the event readers are still in openComposer's `c4` crate and are due to move here.

pub mod sidecar;
