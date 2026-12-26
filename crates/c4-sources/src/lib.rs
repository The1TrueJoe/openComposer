//! What a room's sources offer and the artwork navigators show for them.
//!
//! A source is an item a room can watch or listen to (a player, a tuner, a media service). Its
//! content is what can be picked inside it:
//! - **apps**: universal minidrivers bound to the source's `RF_MINI_APP` connections (a Roku's
//!   App Switcher has `App 1`..`App 25`). Picking one is the room selecting the minidriver's
//!   proxy; the minidriver then hands the room to its player and has it open the app.
//! - **channels and stations**: the tuner's broadcast records in Director's media database
//!   (`c4-media`). Picking one selects the tuner in the room and tunes it.
//! - **favorites**: the navigators' pinned items for the room (the controller's web API).
//!
//! Artwork comes from what the driver declares ([`art`]): its proxy's
//! `navigator_display_option` icons, its media service `UI` icon group, or the item's own
//! package image. URLs a driver hands out are fetched by the app with limits ([`fetch`]) and kept
//! in a small on-disk cache ([`cache`]); nothing is loaded straight from the network by a UI.
//!
//! What this crate is NOT: a Director client (callers read the project, the catalog and the
//! channel lists, and send the steps a [`content::Content`] names), or a media-service browser
//! (a media service's own screens need the device answering; they are only listed).

pub mod art;
pub mod cache;
pub mod content;
pub mod fetch;

/// Why artwork couldn't be had.
#[derive(Debug, thiserror::Error)]
pub enum ArtError {
    #[error("“{0}” isn't an artwork reference openComposer gave out")]
    BadRef(String),
    #[error("“{0}” isn't an http or https address")]
    BadUrl(String),
    #[error("that file isn't a picture (PNG, JPEG, GIF, WebP, BMP or icon)")]
    NotAnImage,
    #[error("that picture is over the {limit} byte limit")]
    TooBig { limit: u64 },
    #[error("couldn't fetch the picture: {0}")]
    Http(String),
    #[error("couldn't keep the picture: {0}")]
    Io(#[from] std::io::Error),
}
