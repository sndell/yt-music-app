//! Lyrics, plain and timed.
use crate::api::Core;
use anyhow::{bail, Result};
use serde_json::Value;
use std::sync::Arc;

pub async fn get_lyrics(_c: &Arc<Core>, _video_id: &str) -> Result<Value> { bail!("not implemented") }
