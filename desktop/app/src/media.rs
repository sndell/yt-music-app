//! Windows media keys and the media flyout, through the main window's SMTC session.
//!
//! The session is OS-wide, so only one window may hold it: the main window's
//! HWND, and nothing when `YTM_MEDIA_KEYS=0` (a second dev instance).

use base64::Engine;
use parking_lot::Mutex;
use souvlaki::{MediaControlEvent, MediaControls, MediaMetadata, MediaPlayback, PlatformConfig};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use tauri::WebviewWindow;

use crate::shell::dispatch;

// The SMTC objects souvlaki holds are agile WinRT objects, callable from any thread.
struct Controls(MediaControls);
unsafe impl Send for Controls {}

#[derive(Default)]
pub struct Media {
    controls: Mutex<Option<Controls>>,
    /// title, artist, artwork last published, so a play/pause does not reload the cover.
    shown: Mutex<(String, String, String)>,
    cover_slot: AtomicUsize,
    pub playing: AtomicBool,
}

fn enabled() -> bool {
    std::env::var("YTM_MEDIA_KEYS").as_deref() != Ok("0")
}

impl Media {
    pub fn attach(&self, window: &WebviewWindow) {
        if !enabled() {
            log::info!("Media keys are off for this instance");
            return;
        }
        let hwnd = match window.hwnd() {
            Ok(hwnd) => hwnd.0,
            Err(e) => {
                log::warn!("Media controls unavailable: {e}");
                return;
            }
        };
        let config = PlatformConfig { dbus_name: "ytmusic", display_name: "YTMusic", hwnd: Some(hwnd) };
        let mut controls = match MediaControls::new(config) {
            Ok(c) => c,
            Err(e) => {
                log::warn!("Media controls unavailable: {e:?}");
                return;
            }
        };
        let attached = controls.attach(|event| match event {
            MediaControlEvent::Play => dispatch("play"),
            MediaControlEvent::Pause => dispatch("pause"),
            MediaControlEvent::Next => dispatch("next"),
            MediaControlEvent::Previous => dispatch("previous"),
            _ => {}
        });
        if let Err(e) = attached {
            log::warn!("Media keys unavailable: {e:?}");
            return;
        }
        // Nothing is playing yet; an enabled session with no song would show an empty flyout.
        let _ = controls.set_playback(MediaPlayback::Stopped);
        *self.controls.lock() = Some(Controls(controls));
        log::info!("Media controls attached");
    }

    pub fn update(&self, title: &str, artist: &str, playing: bool, _has_next: bool, artwork: &str) {
        self.playing.store(playing && !title.is_empty(), Ordering::SeqCst);
        let mut guard = self.controls.lock();
        let Some(Controls(controls)) = guard.as_mut() else { return };
        if title.is_empty() {
            let _ = controls.set_playback(MediaPlayback::Stopped);
            *self.shown.lock() = Default::default();
            return;
        }
        let key = (title.to_string(), artist.to_string(), artwork.to_string());
        if *self.shown.lock() != key {
            let cover = self.cover_url(artwork);
            let metadata = MediaMetadata {
                title: Some(title),
                artist: Some(artist),
                album: None,
                cover_url: cover.as_deref(),
                duration: None,
            };
            match controls.set_metadata(metadata) {
                Ok(()) => *self.shown.lock() = key,
                Err(e) => log::warn!("Failed to update media controls: {e:?}"),
            }
        }
        let playback = if playing { MediaPlayback::Playing { progress: None } } else { MediaPlayback::Paused { progress: None } };
        if let Err(e) = controls.set_playback(playback) {
            log::warn!("Failed to update media playback state: {e:?}");
        }
    }

    /// SMTC loads a cover from a URI or a file. A data URL becomes a file, in
    /// one of two slots so the flyout is never reading the one being rewritten.
    fn cover_url(&self, artwork: &str) -> Option<String> {
        if artwork.starts_with("https://") || artwork.starts_with("http://") {
            return Some(artwork.to_string());
        }
        let (header, payload) = artwork.strip_prefix("data:")?.split_once(',')?;
        if !header.contains(";base64") {
            return None;
        }
        let bytes = base64::engine::general_purpose::STANDARD.decode(payload.trim()).ok()?;
        let ext = if header.contains("png") { "png" } else if header.contains("webp") { "webp" } else { "jpg" };
        let slot = self.cover_slot.fetch_add(1, Ordering::SeqCst) % 2;
        let path = ytm_core::paths::data_dir().join(format!("media-cover-{slot}.{ext}"));
        std::fs::write(&path, bytes).ok()?;
        // StorageFile wants a plain absolute path: no .. and no \\?\ prefix.
        let full = std::fs::canonicalize(&path).ok()?;
        let full = full.to_string_lossy();
        Some(format!("file://{}", full.trim_start_matches(r"\\?\")))
    }
}
