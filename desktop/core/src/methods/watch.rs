//! The queue (watch playlist), its tuner, and per-song state: like, year, history.
use crate::api::Core;
use anyhow::{bail, Result};
use serde_json::Value;
use std::sync::Arc;

pub async fn get_watch_playlist(_c: &Arc<Core>, _video_id: Option<String>, _playlist_id: Option<String>, _radio: bool, _shuffle: bool) -> Result<Value> { bail!("not implemented") }
pub async fn get_queue_tuner(_c: &Arc<Core>, _video_id: &str) -> Result<Value> { bail!("not implemented") }
pub async fn get_song_info(_c: &Arc<Core>, _video_id: &str) -> Result<Value> { bail!("not implemented") }
pub async fn rate_song(_c: &Arc<Core>, _video_id: &str, _rating: &str) -> Result<Value> { bail!("not implemented") }
pub async fn add_song_to_history(_c: &Arc<Core>, _video_id: &str) -> Result<Value> { bail!("not implemented") }
