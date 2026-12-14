//! Where state lives.
//!
//! `YTM_DATA_DIR` wins. A release build uses `%LOCALAPPDATA%\YTMusic`, the
//! folder the previous (Python) build used, so an upgrade keeps its sign-in
//! (`browser.json`) and `preferences.json`. Our own cache sits in `cache-rs`
//! beside the old one, since the formats differ.

use std::path::PathBuf;

pub fn data_dir() -> PathBuf {
    let root = if let Ok(dir) = std::env::var("YTM_DATA_DIR") {
        PathBuf::from(dir.trim())
    } else if cfg!(debug_assertions) {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join(".data")
    } else {
        let local = std::env::var("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|_| PathBuf::from("."));
        local.join("YTMusic")
    };
    let _ = std::fs::create_dir_all(&root);
    root
}

pub fn cache_dir() -> PathBuf {
    let dir = std::env::var("YTM_CACHE_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| data_dir().join("cache-rs"));
    let _ = std::fs::create_dir_all(&dir);
    dir
}

pub fn auth_path() -> PathBuf {
    data_dir().join("browser.json")
}

pub fn log_path() -> PathBuf {
    data_dir().join("ytmusic.log")
}
