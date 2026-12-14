//! The always-on-top player: a second window on the same page with `?popout=1`.
//!
//! It never plays audio. The main window owns the only `<audio>` element and
//! mirrors its state over a BroadcastChannel, so an open popout cannot play a
//! song twice or write the account's history twice. Frameless means no native
//! resize grip, so its two sizes are set from here.

use parking_lot::Mutex;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tauri::{AppHandle, LogicalSize, Manager, WebviewUrl, WebviewWindowBuilder, Window, WindowEvent};
use ytm_core::prefs::{POPOUT_COLLAPSED_HEIGHT, POPOUT_HEIGHT, POPOUT_WIDTH};

use crate::shell::{self, BROWSER_ARGS};

pub const LABEL: &str = "popout";
// A move fires once per pixel while dragging; one write per pause is enough.
const SAVE_DELAY: Duration = Duration::from_millis(600);
const SCREEN_MARGIN: f64 = 24.0;

#[derive(Default)]
struct Geometry {
    width: f64,
    height: f64,
    x: Option<f64>,
    y: Option<f64>,
}

#[derive(Default)]
pub struct Popout {
    geometry: Arc<Mutex<Geometry>>,
    open: Mutex<bool>,
    save_generation: Arc<AtomicU64>,
}

/// A monitor's rectangle in its own logical pixels.
fn logical_rect(m: &tauri::Monitor) -> (f64, f64, f64, f64) {
    let scale = m.scale_factor();
    let (p, s) = (m.position(), m.size());
    (p.x as f64 / scale, p.y as f64 / scale, s.width as f64 / scale, s.height as f64 / scale)
}

fn corner(app: &AppHandle, width: f64) -> (f64, f64) {
    match app.primary_monitor().ok().flatten() {
        Some(m) => {
            let (x, y, w, _) = logical_rect(&m);
            (x + w - width - SCREEN_MARGIN, y + SCREEN_MARGIN)
        }
        None => (0.0, 0.0),
    }
}

/// A saved rectangle the user can still see: a monitor may have been unplugged.
fn reachable(app: &AppHandle, x: f64, y: f64, width: f64, height: f64) -> bool {
    app.available_monitors().unwrap_or_default().iter().any(|m| {
        let (mx, my, mw, mh) = logical_rect(m);
        mx < x + width && x < mx + mw && my < y + height && y < my + mh
    })
}

fn number(v: &Value, key: &str) -> Option<f64> {
    v.get(key).and_then(Value::as_f64)
}

impl Popout {
    pub fn is_open(&self) -> bool {
        *self.open.lock()
    }

    /// The saved choices plus whether the window is up right now.
    pub fn state(&self, app: &AppHandle) -> Value {
        let prefs = shell::shell(app).core.prefs.popout();
        json!({
            "open": self.is_open(),
            "pinned": prefs["pinned"].as_bool().unwrap_or(true),
            "collapsed": prefs["collapsed"].as_bool().unwrap_or(false),
        })
    }

    /// Reopen at launch when the player last left it open.
    pub fn restore(&self, app: &AppHandle) {
        let enabled = shell::shell(app).core.prefs.popout()["enabled"].as_bool() == Some(true);
        if enabled {
            self.open(app);
        }
    }

    pub fn open(&self, app: &AppHandle) {
        let mut open = self.open.lock();
        if *open || app.get_webview_window(LABEL).is_some() {
            *open = true;
            return;
        }
        let prefs = shell::shell(app).core.prefs.popout();
        let bounds = &prefs["bounds"];
        let width = number(bounds, "width").unwrap_or(POPOUT_WIDTH as f64);
        let full = number(bounds, "height").unwrap_or(POPOUT_HEIGHT as f64);
        let collapsed = prefs["collapsed"].as_bool() == Some(true);
        let height = if collapsed { POPOUT_COLLAPSED_HEIGHT as f64 } else { full };
        let (x, y) = match (number(bounds, "x"), number(bounds, "y")) {
            (Some(x), Some(y)) if reachable(app, x, y, width, height) => (x, y),
            _ => corner(app, width),
        };
        *self.geometry.lock() = Geometry { width, height: full, x: Some(x), y: Some(y) };

        let built = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("index.html?popout=1".into()))
            .title("YTMusic Player")
            .inner_size(width, height)
            .position(x, y)
            .decorations(false)
            .shadow(true)
            .resizable(false)
            .maximizable(false)
            .focused(false)
            .always_on_top(prefs["pinned"].as_bool() != Some(false))
            .background_color(tauri::window::Color(0x0b, 0x0b, 0x0d, 255))
            .data_directory(shell::webview_dir())
            .additional_browser_args(BROWSER_ARGS)
            .disable_drag_drop_handler()
            .build();
        match built {
            Ok(window) => {
                shell::disable_browser_menu(&window);
                *open = true;
                log::info!("Popout open at {width}x{height}");
            }
            Err(e) => log::error!("Could not open the popout window: {e}"),
        }
    }

    /// Close the window. Whether it reopens at launch is the caller's choice.
    pub fn close(&self, app: &AppHandle) {
        let was_open = std::mem::replace(&mut *self.open.lock(), false);
        if let Some(window) = app.get_webview_window(LABEL) {
            let _ = window.destroy();
        } else if was_open {
            self.save_bounds(app);
        }
    }

    /// Close with the main window, keeping `enabled` so the next launch reopens it.
    pub fn close_for_exit(&self, app: &AppHandle) {
        if self.is_open() {
            self.save_bounds(app);
        }
        self.close(app);
    }

    pub fn set_pinned(&self, app: &AppHandle, pinned: bool) {
        let stored = shell::shell(app).core.prefs.set_popout(json!({ "pinned": pinned }));
        if let Some(window) = app.get_webview_window(LABEL) {
            let _ = window.set_always_on_top(stored["pinned"].as_bool() != Some(false));
        }
    }

    pub fn set_collapsed(&self, app: &AppHandle, collapsed: bool) {
        let stored = shell::shell(app).core.prefs.set_popout(json!({ "collapsed": collapsed }));
        let Some(window) = app.get_webview_window(LABEL) else { return };
        let geometry = self.geometry.lock();
        let height = if stored["collapsed"].as_bool() == Some(true) {
            POPOUT_COLLAPSED_HEIGHT as f64
        } else {
            geometry.height
        };
        let _ = window.set_size(LogicalSize::new(geometry.width, height));
    }

    pub fn on_event(&self, window: &Window, event: &WindowEvent) {
        let app = window.app_handle();
        match event {
            WindowEvent::Moved(position) => {
                let scale = window.scale_factor().unwrap_or(1.0);
                {
                    let mut g = self.geometry.lock();
                    g.x = Some(position.x as f64 / scale);
                    g.y = Some(position.y as f64 / scale);
                }
                let generation = self.save_generation.fetch_add(1, Ordering::SeqCst) + 1;
                let counter = self.save_generation.clone();
                let app = app.clone();
                tauri::async_runtime::spawn(async move {
                    tokio::time::sleep(SAVE_DELAY).await;
                    if counter.load(Ordering::SeqCst) == generation {
                        shell::shell(&app).popout.save_bounds(&app);
                    }
                });
            }
            WindowEvent::Destroyed => {
                *self.open.lock() = false;
                self.save_bounds(app);
                log::info!("Popout closed");
            }
            _ => {}
        }
    }

    /// The full height is stored even while collapsed, so expanding comes back.
    fn save_bounds(&self, app: &AppHandle) {
        let g = self.geometry.lock();
        if g.width <= 0.0 {
            return;
        }
        let mut bounds = json!({ "width": g.width.round() as i64, "height": g.height.round() as i64 });
        if let (Some(x), Some(y)) = (g.x, g.y) {
            bounds["x"] = json!(x.round() as i64);
            bounds["y"] = json!(y.round() as i64);
        }
        shell::shell(app).core.prefs.set_popout(json!({ "bounds": bounds }));
    }
}
