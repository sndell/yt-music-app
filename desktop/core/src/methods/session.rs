//! Whether the saved sign-in still works, and what to do when it stops.
//!
//! `responseContext` on every response carries `logged_in` (GFEEDBACK) and
//! `yt_li` (CSI). A session Google ended reads `0` there. The answer is kept
//! for a minute so a page reading several lists pays for one check, and a
//! cached read is served before the check is ever asked.

use crate::api::Core;
use crate::events;
use crate::yt::auth::Auth;
use anyhow::{bail, Result};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::Mutex;

const CHECK_TTL: Duration = Duration::from_secs(60);

#[derive(Default)]
pub struct Session {
    checked: Mutex<Option<(Instant, bool)>>,
    pub expired: AtomicBool,
    refresh_tried: AtomicBool,
}

impl Session {
    pub fn reset(&self) {
        if let Ok(mut c) = self.checked.try_lock() {
            *c = None;
        }
        self.expired.store(false, Ordering::SeqCst);
        self.refresh_tried.store(false, Ordering::SeqCst);
    }
}

/// YouTube's own answer to "is this request signed in", or None when absent.
pub fn logged_in_flag(response: &Value) -> Option<bool> {
    let mut seen = Vec::new();
    for service in crate::yt::nav::arr(response.pointer("/responseContext/serviceTrackingParams")) {
        for param in crate::yt::nav::arr(service.get("params")) {
            let key = param.get("key").and_then(Value::as_str);
            if matches!(key, Some("logged_in") | Some("yt_li")) {
                seen.push(param.get("value").and_then(Value::as_str).unwrap_or("").to_string());
            }
        }
    }
    if seen.iter().any(|v| v == "1") {
        Some(true)
    } else if seen.iter().any(|v| v == "0") {
        Some(false)
    } else {
        None
    }
}

async fn account_menu_ok(core: &Arc<Core>) -> Result<bool> {
    let response = core.client.post_signed("account/account_menu", json!({})).await?;
    Ok(match logged_in_flag(&response) {
        Some(flag) => flag,
        None => crate::yt::nav::find_first(&response, "activeAccountHeaderRenderer").is_some(),
    })
}

/// Adopt a fresh cookie set and save it, after checking YouTube accepts it.
pub async fn adopt(core: &Arc<Core>, auth: Auth) -> Result<()> {
    let previous = core.client.auth();
    core.client.set_auth(Some(auth.clone()));
    match account_menu_ok(core).await {
        Ok(true) => {
            auth.save(&crate::paths::auth_path())?;
            core.session.reset();
            *core.session.checked.lock().await = Some((Instant::now(), true));
            events::dispatch("sessionChanged", json!({ "signedIn": true }));
            Ok(())
        }
        other => {
            core.client.set_auth(previous);
            match other {
                Err(e) => Err(e),
                _ => bail!("YouTube Music did not accept this sign-in. The account menu came back signed out."),
            }
        }
    }
}

async fn try_refresh(core: &Arc<Core>) -> bool {
    if core.session.refresh_tried.swap(true, Ordering::SeqCst) {
        return false;
    }
    let Some(refresher) = core.refresher.read().clone() else { return false };
    log::info!("Refreshing the YouTube Music sign-in from the saved profile");
    match refresher().await {
        Ok(auth) => match adopt(core, auth).await {
            Ok(()) => {
                log::info!("YouTube Music session refreshed from the saved profile");
                true
            }
            Err(e) => {
                log::info!("Could not refresh the YouTube Music session: {e:#}");
                false
            }
        },
        Err(e) => {
            log::info!("Could not refresh the YouTube Music session: {e:#}");
            false
        }
    }
}

/// True when YouTube accepts the saved sign-in. Kept for a minute.
pub async fn authenticated(core: &Arc<Core>) -> bool {
    if !core.client.signed_in() {
        return false;
    }
    let mut checked = core.session.checked.lock().await;
    if let Some((at, ok)) = *checked {
        if at.elapsed() < CHECK_TTL {
            return ok;
        }
    }
    let ok = match account_menu_ok(core).await {
        Ok(true) => true,
        Ok(false) => {
            let refreshed = try_refresh(core).await && account_menu_ok(core).await.unwrap_or(false);
            if !refreshed && !core.session.expired.swap(true, Ordering::SeqCst) {
                log::warn!("YouTube Music session expired: the saved sign-in is no longer accepted");
                events::dispatch("sessionExpired", Value::Null);
            }
            refreshed
        }
        Err(e) => {
            // A network error says nothing about the session.
            log::warn!("Authentication check failed: {e:#}");
            false
        }
    };
    if ok {
        core.session.expired.store(false, Ordering::SeqCst);
    }
    *checked = Some((Instant::now(), ok));
    ok
}

/// Fail with the sentence the page shows when an account read cannot run.
pub async fn require(core: &Arc<Core>) -> Result<()> {
    if !core.client.signed_in() {
        bail!("Sign in to YouTube Music to see this.");
    }
    if !authenticated(core).await {
        if core.session.expired.load(Ordering::SeqCst) {
            bail!("Your YouTube Music sign-in expired. Sign in again from Settings.");
        }
        bail!("YouTube Music could not be reached. Check your connection.");
    }
    Ok(())
}

pub async fn is_signed_in(core: &Arc<Core>) -> Value {
    let saved = core.client.signed_in();
    let expired = saved && core.session.expired.load(Ordering::SeqCst);
    json!({ "signedIn": saved && !expired, "expired": expired })
}

pub fn sign_out(core: &Arc<Core>) -> Value {
    let path = crate::paths::auth_path();
    let _ = std::fs::remove_file(&path);
    core.client.set_auth(None);
    core.session.reset();
    let cleared = core.store.clear();
    log::info!("Signed out and cleared {cleared} cached items");
    events::dispatch("sessionChanged", json!({ "signedIn": false }));
    Value::Null
}
