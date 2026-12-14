//! Playlists: reading, paging, writes, and the add-to-playlist recommendations.
use crate::api::Core;
use anyhow::{bail, Result};
use serde_json::{json, Value};
use std::sync::Arc;

pub async fn get_playlists(_c: &Arc<Core>, _force: bool) -> Result<Value> { bail!("not implemented") }
pub fn shuffle_tracks(mut ids: Vec<String>) -> Value {
    use rand::seq::SliceRandom;
    ids.shuffle(&mut rand::thread_rng());
    json!(ids)
}
pub async fn get_playlist_items(_c: &Arc<Core>, _id: &str, _force: bool) -> Result<Value> { bail!("not implemented") }
pub async fn get_playlist_page(_c: &Arc<Core>, _id: &str, _token: &str) -> Result<Value> { bail!("not implemented") }
pub async fn get_playlist_all_tracks(_c: &Arc<Core>, _id: &str) -> Result<Value> { bail!("not implemented") }
pub async fn get_playlist_shuffle_tracks(_c: &Arc<Core>, _id: &str) -> Result<Value> { bail!("not implemented") }
pub async fn move_playlist_item(_c: &Arc<Core>, _id: &str, _set_video_id: &str, _before: Option<&str>) -> Result<Value> { bail!("not implemented") }
pub async fn add_playlist_items(_c: &Arc<Core>, _id: &str, _video_ids: Vec<String>, _duplicates: bool) -> Result<Value> { bail!("not implemented") }
pub async fn remove_playlist_items(_c: &Arc<Core>, _id: &str, _items: Value) -> Result<Value> { bail!("not implemented") }
pub async fn remove_playlist_videos(_c: &Arc<Core>, _id: &str, _video_ids: Vec<String>, _set_video_ids: Value) -> Result<Value> { bail!("not implemented") }
pub async fn edit_playlist(_c: &Arc<Core>, _id: &str, _patch: Value) -> Result<Value> { bail!("not implemented") }
pub async fn delete_playlist(_c: &Arc<Core>, _id: &str) -> Result<Value> { bail!("not implemented") }
pub async fn create_playlist(_c: &Arc<Core>, _title: &str, _description: &str, _privacy: &str, _video_ids: Vec<String>) -> Result<Value> { bail!("not implemented") }
pub async fn rate_playlist(_c: &Arc<Core>, _id: &str, _rating: &str) -> Result<Value> { bail!("not implemented") }
pub fn recommended(_c: &Arc<Core>, _limit: i64) -> Value { json!({ "playlistIds": [] }) }
pub fn record_play(_c: &Arc<Core>, _id: &str) -> Value { Value::Null }
pub fn invalidate(_c: &Arc<Core>, _ids: Vec<String>) -> Value { json!({ "invalidated": [], "not_found": [] }) }
