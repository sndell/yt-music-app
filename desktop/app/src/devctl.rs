//! Debug builds only: a loopback HTTP surface so an agent can drive the app
//! without seeing the screen. `desktop/devctl.ps1` is its client, and finds the
//! port in `<data dir>/dev.json`.

use axum::extract::{Query, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use parking_lot::Mutex;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use tauri::{AppHandle, Manager};
use tokio::sync::oneshot;

use crate::shell::{self, MAIN};

const EVAL_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Default)]
pub struct Dev {
    pending: Mutex<HashMap<u64, oneshot::Sender<(bool, String)>>>,
    next: AtomicU64,
}

impl Dev {
    pub fn resolve(&self, id: u64, ok: bool, value: String) {
        if let Some(tx) = self.pending.lock().remove(&id) {
            let _ = tx.send((ok, value));
        }
    }
}

fn discovery_path() -> std::path::PathBuf {
    ytm_core::paths::data_dir().join("dev.json")
}

pub fn start(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let listener = match tokio::net::TcpListener::bind("127.0.0.1:0").await {
            Ok(l) => l,
            Err(e) => return log::warn!("Dev control server did not start: {e}"),
        };
        let port = listener.local_addr().map(|a| a.port()).unwrap_or(0);
        let info = json!({ "pid": std::process::id(), "port": port });
        if let Err(e) = std::fs::write(discovery_path(), info.to_string()) {
            log::warn!("Could not write dev.json: {e}");
        }
        log::info!("Dev control server on http://127.0.0.1:{port}");
        let router = Router::new()
            .route("/health", get(health))
            .route("/call", post(call))
            .route("/eval", post(eval))
            .route("/logs", get(logs))
            .with_state(app);
        if let Err(e) = axum::serve(listener, router).await {
            log::warn!("Dev control server stopped: {e}");
        }
    });
}

pub fn stop() {
    let _ = std::fs::remove_file(discovery_path());
}

async fn health(State(app): State<AppHandle>) -> Json<Value> {
    let shell = shell::shell(&app);
    let main_url = app.get_webview_window(MAIN).and_then(|w| w.url().ok()).map(|u| u.to_string());
    Json(json!({
        "pid": std::process::id(),
        "loaded": shell.loaded.load(Ordering::SeqCst),
        "url": main_url,
        "popoutOpen": shell.popout.is_open(),
        "tray": app.tray_by_id(crate::tray::ID).is_some(),
        "windows": app.webview_windows().keys().cloned().collect::<Vec<_>>(),
        "dataDir": ytm_core::paths::data_dir(),
    }))
}

#[derive(Deserialize)]
struct CallBody {
    method: String,
    #[serde(default)]
    args: Vec<Value>,
}

async fn call(State(app): State<AppHandle>, Json(body): Json<CallBody>) -> Json<Value> {
    Json(match crate::bridge::call(&app, &body.method, body.args).await {
        Ok(data) => json!({ "success": true, "data": data }),
        Err(e) => json!({ "success": false, "error": format!("{e:#}") }),
    })
}

#[derive(Deserialize)]
struct EvalBody {
    js: String,
    #[serde(default)]
    window: Option<String>,
}

/// Runs the script in the page and waits for the value, awaiting a promise.
/// The answer comes back through the `dev_eval_result` command.
async fn eval(State(app): State<AppHandle>, Json(body): Json<EvalBody>) -> Json<Value> {
    let label = body.window.unwrap_or_else(|| MAIN.into());
    let Some(window) = app.get_webview_window(&label) else {
        return Json(json!({ "success": false, "error": format!("No window named {label}") }));
    };
    let shell = shell::shell(&app);
    let id = shell.dev.next.fetch_add(1, Ordering::SeqCst) + 1;
    let (tx, rx) = oneshot::channel();
    shell.dev.pending.lock().insert(id, tx);
    let source = serde_json::to_string(&body.js).unwrap_or_else(|_| "\"\"".into());
    let script = format!(
        r#"(async () => {{
  let ok = true, value;
  try {{ value = await (0, eval)({source}); }}
  catch (e) {{ ok = false; value = String((e && e.stack) || e); }}
  let text;
  try {{ text = JSON.stringify(value === undefined ? null : value); }} catch (e) {{ text = JSON.stringify(String(value)); }}
  window.__TAURI_INTERNALS__.invoke('dev_eval_result', {{ id: {id}, ok, value: text ?? 'null' }});
}})();"#
    );
    if let Err(e) = window.eval(script) {
        shell.dev.pending.lock().remove(&id);
        return Json(json!({ "success": false, "error": e.to_string() }));
    }
    match tokio::time::timeout(EVAL_TIMEOUT, rx).await {
        Ok(Ok((ok, text))) => {
            let value: Value = serde_json::from_str(&text).unwrap_or(Value::String(text));
            Json(if ok { json!({ "success": true, "data": value }) } else { json!({ "success": false, "error": value }) })
        }
        _ => {
            shell.dev.pending.lock().remove(&id);
            Json(json!({ "success": false, "error": "The page did not answer within 10 s." }))
        }
    }
}

#[derive(Deserialize)]
struct LogsQuery {
    limit: Option<usize>,
}

async fn logs(Query(q): Query<LogsQuery>) -> Json<Value> {
    Json(json!({ "lines": crate::logging::tail(q.limit.unwrap_or(100)) }))
}
