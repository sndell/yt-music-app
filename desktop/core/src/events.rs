//! Rust-to-page pushes. The app installs a sink that emits to the main
//! window; the CLI leaves the default, which only logs.

use parking_lot::RwLock;
use serde_json::Value;
use std::sync::Arc;

type Sink = Arc<dyn Fn(&str, Value) + Send + Sync>;

static SINK: RwLock<Option<Sink>> = RwLock::new(None);

pub fn install(sink: impl Fn(&str, Value) + Send + Sync + 'static) {
    *SINK.write() = Some(Arc::new(sink));
}

pub fn dispatch(action: &str, payload: Value) {
    let sink = SINK.read().clone();
    match sink {
        Some(sink) => sink(action, payload),
        None => log::info!("event {action}: {payload}"),
    }
}
