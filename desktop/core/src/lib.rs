//! YouTube Music, natively. Everything that talks to YouTube, keeps state on
//! disk, or shapes a payload for the page lives here, free of any window code,
//! so the `ytm` CLI can drive the same methods the desktop app does.

pub mod api;
pub mod cache;
pub mod color;
pub mod events;
pub mod lyrics;
pub mod methods;
pub mod paths;
pub mod prefs;
pub mod proxy;
pub mod stream;
pub mod translate;
pub mod updates;
pub mod yt;

pub use api::Core;

pub type Result<T> = anyhow::Result<T>;
