//! Album and artist pages.
use crate::api::Core;
use anyhow::{bail, Result};
use serde_json::Value;
use std::sync::Arc;

pub async fn get_album(_c: &Arc<Core>, _browse_id: &str, _force: bool) -> Result<Value> { bail!("not implemented") }
pub async fn get_artist(_c: &Arc<Core>, _channel_id: &str, _force: bool) -> Result<Value> { bail!("not implemented") }
pub async fn get_artist_albums(_c: &Arc<Core>, _channel_id: &str, _params: &str) -> Result<Value> { bail!("not implemented") }
