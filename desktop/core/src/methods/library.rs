//! The saved library lists and listening history.
use crate::api::Core;
use anyhow::{bail, Result};
use serde_json::Value;
use std::sync::Arc;

pub async fn songs(_c: &Arc<Core>, _force: bool) -> Result<Value> { bail!("not implemented") }
pub async fn albums(_c: &Arc<Core>, _force: bool) -> Result<Value> { bail!("not implemented") }
pub async fn artists(_c: &Arc<Core>, _force: bool) -> Result<Value> { bail!("not implemented") }
pub async fn history(_c: &Arc<Core>) -> Result<Value> { bail!("not implemented") }
