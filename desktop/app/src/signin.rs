//! Sign-in, the silent session refresh, and sign-out, all on the main WebView2 profile.
//!
//! There is no refresh token: the saved sign-in is a copy of the profile's
//! cookies, and only a page load in that profile mints a fresh set. Cookies are
//! read with WebView2's cookie manager, which deadlocks on the main thread, so
//! every read here runs from an async task.

use anyhow::{anyhow, bail, Result};
use futures_util::FutureExt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tauri::webview::PageLoadEvent;
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent};
use tokio::sync::Mutex;
use url::Url;
use ytm_core::yt::auth::Auth;
use ytm_core::Core;

use crate::shell::{self, BROWSER_ARGS};

const SIGN_IN_URL: &str = "https://accounts.google.com/ServiceLogin?service=youtube&continue=https://music.youtube.com/";
const MUSIC_URL: &str = "https://music.youtube.com/";
const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(15 * 60);
const REFRESH_LOAD_TIMEOUT: Duration = Duration::from_secs(20);
// The page sets its cookies while it boots, after the load event.
const SETTLE: Duration = Duration::from_millis(1500);
const POLL: Duration = Duration::from_millis(400);

/// One sign-in, refresh or sign-out at a time: each replaces the saved cookies.
static AUTH_LOCK: Mutex<()> = Mutex::const_new(());

/// Page-load and close flags for a helper window, set from its event handlers.
#[derive(Default)]
struct Watch {
    loaded: AtomicBool,
    closed: AtomicBool,
}

fn helper_window(app: &AppHandle, label: &str, url: &str, visible: bool) -> Result<(WebviewWindow, Arc<Watch>)> {
    if let Some(old) = app.get_webview_window(label) {
        let _ = old.destroy();
    }
    let watch = Arc::new(Watch::default());
    let on_load = watch.clone();
    let window = WebviewWindowBuilder::new(app, label, WebviewUrl::External(Url::parse(url)?))
        .title("Sign in to YouTube Music")
        .inner_size(1024.0, 768.0)
        .center()
        .visible(visible)
        .focused(visible)
        .data_directory(shell::webview_dir())
        .additional_browser_args(BROWSER_ARGS)
        .on_page_load(move |_, payload| {
            if payload.event() == PageLoadEvent::Finished {
                on_load.loaded.store(true, Ordering::SeqCst);
            } else {
                on_load.loaded.store(false, Ordering::SeqCst);
            }
        })
        .build()?;
    let on_close = watch.clone();
    window.on_window_event(move |event| {
        if matches!(event, WindowEvent::Destroyed | WindowEvent::CloseRequested { .. }) {
            on_close.closed.store(true, Ordering::SeqCst);
        }
    });
    Ok((window, watch))
}

fn on_music(window: &WebviewWindow) -> bool {
    window.url().ok().and_then(|u| u.host_str().map(|h| h == "music.youtube.com")).unwrap_or(false)
}

fn music_cookies(window: &WebviewWindow) -> Result<Vec<(String, String)>> {
    let url = Url::parse(MUSIC_URL)?;
    let cookies = window.cookies_for_url(url)?;
    Ok(cookies.into_iter().map(|c| (c.name().to_string(), c.value().to_string())).collect())
}

/// The `sign_in` method: a visible Google sign-in that ends on YouTube Music.
/// A profile that is already signed in passes straight through. Closing the
/// window cancels.
pub async fn sign_in(app: &AppHandle) -> Result<()> {
    let _guard = AUTH_LOCK.try_lock().map_err(|_| anyhow!("Authentication is already being updated."))?;
    let core = shell::shell(app).core.clone();
    let (window, watch) = helper_window(app, "signin", SIGN_IN_URL, true)?;
    log::info!("Opened the YouTube Music sign-in window");
    let started = Instant::now();
    let mut music_since: Option<Instant> = None;
    let mut rejected: Option<String> = None;
    let result = loop {
        tokio::time::sleep(POLL).await;
        if watch.closed.load(Ordering::SeqCst) {
            break Err(anyhow!("Sign-in was cancelled."));
        }
        if started.elapsed() > SIGN_IN_TIMEOUT {
            break Err(anyhow!("Sign-in timed out."));
        }
        if !on_music(&window) || !watch.loaded.load(Ordering::SeqCst) {
            music_since = None;
            continue;
        }
        let since = *music_since.get_or_insert_with(Instant::now);
        if since.elapsed() < SETTLE {
            continue;
        }
        let pairs = match music_cookies(&window) {
            Ok(pairs) => pairs,
            Err(e) if watch.closed.load(Ordering::SeqCst) => break Err(anyhow!("Sign-in was cancelled: {e}")),
            Err(e) => {
                log::warn!("Could not read sign-in cookies: {e}");
                continue;
            }
        };
        // A signed-out music.youtube.com is a page to log in from, not a failure.
        let Ok(auth) = Auth::from_cookies(&pairs, "0") else { continue };
        if rejected.as_deref() == Some(auth.cookie.as_str()) {
            continue;
        }
        match ytm_core::methods::session::adopt(&core, auth.clone()).await {
            Ok(()) => break Ok(()),
            Err(e) => {
                log::warn!("Sign-in cookies were rejected: {e:#}");
                rejected = Some(auth.cookie);
            }
        }
    };
    let _ = window.destroy();
    match &result {
        Ok(()) => log::info!("YouTube Music sign-in saved"),
        Err(e) => log::info!("Sign-in ended: {e}"),
    }
    result
}

/// Reload YouTube Music in the signed-in profile, hidden, and hand back the
/// fresh cookies. Nothing ever shows: a signed-out profile is a failure the
/// session check reports, not a window. The account index is the saved one,
/// never a guess, since the profile may hold a second Google account.
async fn refresh(app: AppHandle, core: Arc<Core>) -> Result<Auth> {
    let _guard = AUTH_LOCK.try_lock().map_err(|_| anyhow!("Authentication is already being updated."))?;
    let auth_user = core.client.auth().map(|a| a.auth_user).unwrap_or_else(|| "0".into());
    let (window, watch) = helper_window(&app, "refresh", MUSIC_URL, false)?;
    let started = Instant::now();
    let result = async {
        while !watch.loaded.load(Ordering::SeqCst) {
            if watch.closed.load(Ordering::SeqCst) {
                bail!("The refresh window closed.");
            }
            if started.elapsed() > REFRESH_LOAD_TIMEOUT {
                bail!("YouTube Music did not load.");
            }
            tokio::time::sleep(POLL).await;
        }
        tokio::time::sleep(SETTLE).await;
        if !on_music(&window) {
            bail!("YouTube Music is signed out.");
        }
        Auth::from_cookies(&music_cookies(&window)?, &auth_user)
    }
    .await;
    let _ = window.destroy();
    result
}

pub fn install_refresher(app: &AppHandle, core: &Arc<Core>) {
    let app = app.clone();
    let for_refresh = core.clone();
    core.set_refresher(Arc::new(move || refresh(app.clone(), for_refresh.clone()).boxed()));
}

fn google_or_youtube(domain: &str) -> bool {
    let domain = domain.trim_start_matches('.').to_ascii_lowercase();
    ["google.com", "youtube.com", "googleusercontent.com", "ggpht.com", "gstatic.com", "googlevideo.com"]
        .iter()
        .any(|root| domain == *root || domain.ends_with(&format!(".{root}")) || domain.starts_with("google."))
}

/// The `sign_out` method: drop the profile's Google and YouTube cookies, so the
/// next sign-in asks for an account, then forget the saved copy.
pub async fn sign_out(app: &AppHandle) -> Result<()> {
    let _guard = AUTH_LOCK.try_lock().map_err(|_| anyhow!("Authentication is already being updated."))?;
    let window = app
        .get_webview_window(shell::MAIN)
        .ok_or_else(|| anyhow!("The app window is not open, so its data could not be cleared."))?;
    let cookies = window.cookies()?;
    let mut removed = 0;
    for cookie in cookies.iter().filter(|c| c.domain().is_some_and(google_or_youtube)) {
        match window.delete_cookie(cookie.clone()) {
            Ok(()) => removed += 1,
            Err(e) => log::warn!("Could not delete cookie {}: {e}", cookie.name()),
        }
    }
    log::info!("Cleared {removed} Google and YouTube cookies from the WebView profile");
    ytm_core::methods::session::sign_out(&shell::shell(app).core);
    Ok(())
}
