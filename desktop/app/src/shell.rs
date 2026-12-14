//! The app's lifetime: the main window, the shared state every module reads,
//! closing to the tray, and the order things stop in.

use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tauri::webview::PageLoadEvent;
use tauri::{AppHandle, Emitter, Manager, RunEvent, WebviewUrl, WebviewWindow, WebviewWindowBuilder, Window, WindowEvent};
use ytm_core::Core;

use crate::{discord, media, popout, signin, tray};

pub const MAIN: &str = "main";
const TITLE: &str = "YTMusic";
const WARM_DELAY: Duration = Duration::from_secs(2);

/// Every window on the one WebView2 profile has to be created with the same
/// arguments, or WebView2 refuses the second. wry's defaults are repeated
/// because passing any arguments replaces them. Hardware media keys are taken
/// from the page so they reach the app's own SMTC session instead of the
/// `<audio>` element.
pub const BROWSER_ARGS: &str =
    "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection,HardwareMediaKeyHandling";

pub fn webview_dir() -> PathBuf {
    // The folder the Python build used, so an upgrade keeps its Google
    // session and the silent sign-in refresh works on the first launch.
    ytm_core::paths::data_dir().join("webview-data")
}

pub struct Shell {
    pub core: Arc<Core>,
    pub media: media::Media,
    pub discord: discord::Discord,
    pub popout: popout::Popout,
    pub loaded: AtomicBool,
    started: AtomicBool,
    pub quitting: AtomicBool,
    launched: std::time::Instant,
    #[cfg(debug_assertions)]
    pub dev: crate::devctl::Dev,
}

pub fn shell(app: &AppHandle) -> Arc<Shell> {
    app.state::<Arc<Shell>>().inner().clone()
}

pub fn run(core: Arc<Core>) {
    let launched = std::time::Instant::now();
    let mut builder = tauri::Builder::default();
    // Registered first, so a second launch hands over before it builds anything.
    // Release only: the lock is per app identifier, so a dev build would hand
    // over to an installed release and exit without a word. Dev data dirs
    // already keep two dev builds apart.
    if !cfg!(debug_assertions) {
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| focus_main(app)));
    }
    let app = builder
        .plugin(tauri_plugin_notification::init())
        .invoke_handler(tauri::generate_handler![crate::bridge::api, crate::bridge::dev_eval_result])
        .setup(move |app| {
            let handle = app.handle().clone();
            let shell = Arc::new(Shell {
                launched,
                core: core.clone(),
                media: media::Media::default(),
                discord: discord::Discord::start(core.clone()),
                popout: popout::Popout::default(),
                loaded: AtomicBool::new(false),
                started: AtomicBool::new(false),
                quitting: AtomicBool::new(false),
                #[cfg(debug_assertions)]
                dev: Default::default(),
            });
            app.manage(shell.clone());
            install_events(&handle);
            signin::install_refresher(&handle, &core);
            let main = build_main(&handle)?;
            shell.media.attach(&main);
            if let Err(e) = tray::install(&handle) {
                log::warn!("Could not add the tray icon: {e}");
            }
            #[cfg(debug_assertions)]
            crate::devctl::start(&handle);
            Ok(())
        })
        .on_window_event(on_window_event)
        .build(tauri::generate_context!())
        .expect("could not start the YTMusic window");

    app.run(|app, event| {
        if let RunEvent::Exit = event {
            let shell = shell(app);
            shell.discord.shutdown();
            #[cfg(debug_assertions)]
            crate::devctl::stop();
            log::info!("YTMusic stopped");
        }
    });
}

fn install_events(app: &AppHandle) {
    let app = app.clone();
    ytm_core::events::install(move |action, payload| {
        let body = json!({ "action": action, "payload": payload });
        if let Err(e) = app.emit_to(MAIN, "app-event", body) {
            log::warn!("Could not send {action} to the page: {e}");
        }
    });
}

fn build_main(app: &AppHandle) -> tauri::Result<WebviewWindow> {
    let mut builder = WebviewWindowBuilder::new(app, MAIN, WebviewUrl::App("index.html".into()))
        .title(TITLE)
        .inner_size(1280.0, 720.0)
        .resizable(true)
        // The page's own background, so a cold start does not flash white.
        .background_color(tauri::window::Color(0, 0, 0, 255))
        .data_directory(webview_dir())
        .additional_browser_args(BROWSER_ARGS)
        // Tauri's file-drop handler replaces WebView2's and breaks HTML5 drag
        // events, which the rows use (`draggable`, `dataTransfer`). The app
        // takes no file drops.
        .disable_drag_drop_handler()
        .on_page_load(|window, payload| {
            if payload.event() == PageLoadEvent::Finished {
                page_loaded(window.app_handle());
            }
        });
    if cfg!(debug_assertions) {
        builder = builder.devtools(true);
    }
    let window = builder.build()?;
    disable_browser_menu(&window);
    Ok(window)
}

/// The page draws its own menus; WebView2's would open over them on a right click.
pub fn disable_browser_menu(window: &WebviewWindow) {
    let _ = window.with_webview(|webview| {
        // SAFETY: the controller is live for the duration of this callback.
        unsafe {
            if let Ok(core) = webview.controller().CoreWebView2() {
                if let Ok(settings) = core.Settings() {
                    let _ = settings.SetAreDefaultContextMenusEnabled(false);
                }
            }
        }
    });
}

fn page_loaded(app: &AppHandle) {
    let shell = shell(app);
    shell.loaded.store(true, Ordering::SeqCst);
    if shell.started.swap(true, Ordering::SeqCst) {
        return;
    }
    log::info!("Page loaded {} ms after launch", shell.launched.elapsed().as_millis());
    let core = shell.core.clone();
    tauri::async_runtime::spawn(async move {
        // The first song is the slow one until the visitor id and the player
        // script are in hand; fetch them while the user is still browsing.
        tokio::time::sleep(WARM_DELAY).await;
        ytm_core::stream::warm(&core).await;
    });
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        shell.popout.restore(&app);
    });
}

fn on_window_event(window: &Window, event: &WindowEvent) {
    let app = window.app_handle();
    match window.label() {
        MAIN => match event {
            WindowEvent::CloseRequested { api, .. } => {
                let shell = shell(app);
                let to_tray = shell.core.prefs.setting("closeToTray").as_bool() == Some(true);
                if to_tray && !shell.quitting.load(Ordering::SeqCst) {
                    api.prevent_close();
                    let _ = window.hide();
                    return;
                }
                // A surviving popout would keep the process alive with no player.
                shell.popout.close_for_exit(app);
            }
            WindowEvent::Destroyed => app.exit(0),
            _ => {}
        },
        popout::LABEL => shell(app).popout.on_event(window, event),
        _ => {}
    }
}

/// Bring the main window forward from the tray, the popout or a second launch.
pub fn focus_main(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(MAIN) {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

/// Quit for real, from the tray or the dev surface, even with close-to-tray on.
pub fn quit(app: &AppHandle) {
    let shell = shell(app);
    shell.quitting.store(true, Ordering::SeqCst);
    shell.popout.close_for_exit(app);
    app.exit(0);
}

/// Whether the user cannot see the main window right now.
pub fn main_hidden(app: &AppHandle) -> bool {
    app.get_webview_window(MAIN).is_none_or(|w| {
        !w.is_visible().unwrap_or(true) || w.is_minimized().unwrap_or(false)
    })
}

pub fn dispatch(action: &str) {
    ytm_core::events::dispatch(action, Value::Null);
}
