//! Lyrics translation through Google's public translate endpoints.
use crate::api::Core;
use anyhow::{bail, Result};
use serde_json::Value;
use std::sync::Arc;

pub async fn translate_lyrics(_c: &Arc<Core>, _video_id: &str, _language: &str) -> Result<Value> { bail!("not implemented") }
