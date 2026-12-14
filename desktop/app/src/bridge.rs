//! The page's one command. Window-level methods are answered here; every other
//! name goes to the core, with the same names and argument order the pywebview
//! bridge used.

use anyhow::Result;
use serde_json::{json, Value};
use std::time::Duration;
use tauri::AppHandle;
use tauri_plugin_notification::NotificationExt;

use crate::shell::{self, focus_main};

// Long enough for the answer to reach the page so it can say it is restarting.
const RESTART_DELAY: Duration = Duration::from_millis(1500);

#[tauri::command]
pub async fn api(app: AppHandle, method: String, args: Vec<Value>) -> Result<Value, String> {
    call(&app, &method, args).await.map_err(|e| format!("{e:#}"))
}

/// The dev surface's eval answers come back through here, keyed by request id.
#[tauri::command]
pub fn dev_eval_result(app: AppHandle, id: u64, ok: bool, value: String) {
    #[cfg(debug_assertions)]
    shell::shell(&app).dev.resolve(id, ok, value);
    #[cfg(not(debug_assertions))]
    let _ = (app, id, ok, value);
}

fn str_arg(args: &[Value], i: usize) -> String {
    match args.get(i) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Null) | None => String::new(),
        Some(other) => other.to_string(),
    }
}

fn bool_arg(args: &[Value], i: usize) -> bool {
    match args.get(i) {
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().is_some_and(|f| f != 0.0),
        Some(Value::String(s)) => matches!(s.as_str(), "true" | "1"),
        _ => false,
    }
}

pub async fn call(app: &AppHandle, method: &str, args: Vec<Value>) -> Result<Value> {
    let shell = shell::shell(app);
    // Covers reach the page as local cache addresses; Discord and the Windows
    // media overlay need the public URL behind them.
    let args: Vec<Value> = if matches!(method, "update_media_controls" | "update_discord_presence") {
        args.into_iter()
            .map(|v| match v {
                Value::String(s) => Value::String(shell.core.proxy.original_url(&s)),
                other => other,
            })
            .collect()
    } else {
        args
    };
    Ok(match method {
        "update_media_controls" => {
            let title = str_arg(&args, 0);
            let artist = str_arg(&args, 1);
            let playing = bool_arg(&args, 2);
            shell.media.update(&title, &artist, playing, bool_arg(&args, 3), &str_arg(&args, 4));
            notify_song(app, &title, &artist, playing);
            Value::Null
        }
        "get_discord_presence" => shell.discord.status(),
        "set_discord_presence" => shell.discord.configure(args.first().unwrap_or(&Value::Null)),
        "update_discord_presence" => {
            shell.discord.update(&args);
            Value::Null
        }

        "get_popout" => shell.popout.state(app),
        "open_popout" => {
            shell.core.prefs.set_popout(json!({ "enabled": true }));
            shell.popout.open(app);
            shell.popout.state(app)
        }
        "close_popout" => {
            shell.core.prefs.set_popout(json!({ "enabled": false }));
            shell.popout.close(app);
            shell.popout.state(app)
        }
        "set_popout_pinned" => {
            shell.popout.set_pinned(app, bool_arg(&args, 0));
            shell.popout.state(app)
        }
        "set_popout_collapsed" => {
            shell.popout.set_collapsed(app, bool_arg(&args, 0));
            shell.popout.state(app)
        }
        "focus_main" => {
            focus_main(app);
            Value::Null
        }

        "sign_in" => {
            crate::signin::sign_in(app).await?;
            Value::Null
        }
        "sign_out" => {
            crate::signin::sign_out(app).await?;
            Value::Null
        }

        "dev_log" => {
            if cfg!(debug_assertions) {
                renderer_log(args.first().unwrap_or(&Value::Null));
            }
            Value::Null
        }
        "quit_app" => {
            shell::quit(app);
            Value::Null
        }
        "install_update" => {
            let result = shell.core.call(method, args).await?;
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(RESTART_DELAY).await;
                shell::quit(&app);
            });
            result
        }

        _ => shell.core.call(method, args).await?,
    })
}

fn renderer_log(entry: &Value) {
    let message = entry.get("message").and_then(Value::as_str).unwrap_or("");
    let source = match (entry.get("source").and_then(Value::as_str), entry.get("line").and_then(Value::as_i64)) {
        (Some(src), Some(line)) if !src.is_empty() => format!(" ({src}:{line})"),
        _ => String::new(),
    };
    match entry.get("level").and_then(Value::as_str) {
        Some("error") => log::error!(target: "renderer", "{message}{source}"),
        Some("warn") => log::warn!(target: "renderer", "{message}{source}"),
        _ => log::info!(target: "renderer", "{message}{source}"),
    }
}

/// A Windows toast for a new song, only while the window is out of sight.
fn notify_song(app: &AppHandle, title: &str, artist: &str, playing: bool) {
    use parking_lot::Mutex;
    static LAST: Mutex<String> = Mutex::new(String::new());
    if title.is_empty() || !playing {
        return;
    }
    let key = format!("{title}\u{1}{artist}");
    {
        let mut last = LAST.lock();
        if *last == key {
            return;
        }
        *last = key;
    }
    let shell = shell::shell(app);
    if shell.core.prefs.setting("songNotifications").as_bool() != Some(true) || !shell::main_hidden(app) {
        return;
    }
    let shown = app.notification().builder().title(title).body(artist).show();
    if let Err(e) = shown {
        log::warn!("Could not show the song notification: {e}");
    }
}
