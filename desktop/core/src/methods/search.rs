//! Search and its suggestions.
use crate::api::Core;
use anyhow::{bail, Result};
use serde_json::Value;
use std::sync::Arc;

pub async fn search(_c: &Arc<Core>, _query: &str, _filter: Option<&str>, _scope: Option<&str>, _limit: i64) -> Result<Value> { bail!("not implemented") }
pub async fn suggestions(_c: &Arc<Core>, _query: &str) -> Result<Value> { bail!("not implemented") }
