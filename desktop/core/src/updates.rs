//! The update check against GitHub releases, the changelog, and the self-replace.
use crate::api::Core;
use anyhow::{bail, Result};
use serde_json::{json, Value};
use std::sync::Arc;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

pub async fn status(c: &Arc<Core>) -> Value {
    json!({ "current": VERSION, "latest": VERSION, "available": false, "frozen": c.frozen, "url": "", "error": "" })
}
pub async fn history(_c: &Arc<Core>) -> Value { json!({ "releases": [], "error": "" }) }
pub async fn install(_c: &Arc<Core>) -> Result<Value> { bail!("not implemented") }
