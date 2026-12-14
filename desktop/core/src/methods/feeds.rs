//! Home, Explore, Moods & genres, Charts and the Related tab.
use crate::api::Core;
use anyhow::{bail, Result};
use serde_json::Value;
use std::sync::Arc;

pub async fn get_home(_c: &Arc<Core>, _force: bool) -> Result<Value> { bail!("not implemented") }
pub async fn get_quick_picks(_c: &Arc<Core>) -> Result<Value> { bail!("not implemented") }
pub async fn get_explore(_c: &Arc<Core>, _force: bool) -> Result<Value> { bail!("not implemented") }
pub async fn get_mood_categories(_c: &Arc<Core>, _force: bool) -> Result<Value> { bail!("not implemented") }
pub async fn get_mood_playlists(_c: &Arc<Core>, _params: &str, _force: bool) -> Result<Value> { bail!("not implemented") }
pub async fn get_charts(_c: &Arc<Core>, _country: Option<&str>, _force: bool) -> Result<Value> { bail!("not implemented") }
pub async fn get_song_related(_c: &Arc<Core>, _related_id: &str) -> Result<Value> { bail!("not implemented") }
