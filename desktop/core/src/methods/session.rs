//! Whether the saved sign-in still works, and what to do when it stops.
//!
//! `responseContext` on every response carries `logged_in` (GFEEDBACK) and
//! `yt_li` (CSI). A session Google ended reads `0` there. The answer is kept
//! for a minute so a page reading several lists pays for one check, and a
//! cached read is served before the check is ever asked.

use crate::api::Core;
use crate::events;
use crate::yt::auth::Auth;
use anyhow::{anyhow, bail, Result};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Mutex;
use tokio::time::Instant;

const CHECK_TTL: Duration = Duration::from_secs(60);
/// A check that could not reach YouTube says nothing about the sign-in. It is
/// kept just long enough that a burst of reads shares one failure.
const FAILED_CHECK_TTL: Duration = Duration::from_secs(5);
/// Every account read waits on a refresh, so one that hangs is given up on.
const REFRESH_TIMEOUT: Duration = Duration::from_secs(30);
/// Between a failed refresh and the next. A profile that is signed out fails
/// each time, but one that failed while the network was away does not.
const REFRESH_COOLDOWN: Duration = Duration::from_secs(10 * 60);

#[derive(Default)]
pub struct Session {
    /// The last answer and when it runs out. Held across the whole check, so
    /// a burst of reads asks once. It is not reentrant: nothing `authenticated`
    /// calls while holding it may lock it again, or every account read waits
    /// forever.
    checked: Mutex<Option<(Instant, bool)>>,
    pub expired: AtomicBool,
    /// When the next refresh may run, after one that failed.
    refresh_after: parking_lot::Mutex<Option<Instant>>,
}

impl Session {
    pub fn reset(&self) {
        if let Ok(mut c) = self.checked.try_lock() {
            *c = None;
        }
        self.clear_failure();
    }

    /// Forget an expired sign-in; returns whether there was one.
    fn clear_failure(&self) -> bool {
        *self.refresh_after.lock() = None;
        self.expired.swap(false, Ordering::SeqCst)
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

/// Switch to a fresh cookie set and save it, after checking YouTube accepts it.
/// Leaves `checked` alone, because the refresh runs this while holding it.
async fn accept(core: &Arc<Core>, auth: Auth) -> Result<()> {
    let previous = core.client.auth();
    core.client.set_auth(Some(auth.clone()));
    match account_menu_ok(core).await {
        Ok(true) => {
            auth.save(&crate::paths::auth_path())?;
            // `sign_out` drops the cookies before the file, so whichever of the
            // two runs last removes it.
            if !core.client.signed_in() {
                let _ = std::fs::remove_file(crate::paths::auth_path());
                bail!("Signed out while the sign-in was being checked.");
            }
            Ok(())
        }
        other => {
            if core.client.signed_in() {
                core.client.set_auth(previous);
            }
            match other {
                Err(e) => Err(e),
                _ => bail!("YouTube Music did not accept this sign-in. The account menu came back signed out."),
            }
        }
    }
}

/// Adopt the cookies of a sign-in the user just made.
pub async fn adopt(core: &Arc<Core>, auth: Auth) -> Result<()> {
    let mut checked = core.session.checked.lock().await;
    accept(core, auth).await?;
    core.session.clear_failure();
    *checked = Some((Instant::now() + CHECK_TTL, true));
    drop(checked);
    events::dispatch("sessionChanged", json!({ "signedIn": true }));
    Ok(())
}

async fn try_refresh(core: &Arc<Core>) -> bool {
    if core.session.refresh_after.lock().is_some_and(|at| Instant::now() < at) {
        return false;
    }
    let Some(refresher) = core.refresher.read().clone() else { return false };
    log::info!("Refreshing the YouTube Music sign-in from the saved profile");
    // On its own task, so the deadline holds even if a WebView2 call blocks.
    let refreshed = match tokio::time::timeout(REFRESH_TIMEOUT, tokio::spawn(refresher())).await {
        // The user may have signed out while the page loaded.
        Ok(Ok(Ok(_))) if !core.client.signed_in() => return false,
        Ok(Ok(Ok(auth))) => accept(core, auth).await,
        Ok(Ok(Err(e))) => Err(e),
        Ok(Err(e)) => Err(e.into()),
        Err(_) => Err(anyhow!("no answer in {} s", REFRESH_TIMEOUT.as_secs())),
    };
    if let Err(e) = refreshed {
        log::warn!("Could not refresh the YouTube Music session: {e:#}");
        *core.session.refresh_after.lock() = Some(Instant::now() + REFRESH_COOLDOWN);
        return false;
    }
    log::info!("YouTube Music session refreshed from the saved profile");
    true
}

/// True when YouTube accepts the saved sign-in. Kept for a minute.
pub async fn authenticated(core: &Arc<Core>) -> bool {
    if !core.client.signed_in() {
        return false;
    }
    let mut checked = core.session.checked.lock().await;
    if let Some((until, ok)) = *checked {
        if Instant::now() < until {
            return ok;
        }
    }
    let mut keep = CHECK_TTL;
    let ok = match account_menu_ok(core).await {
        Ok(true) => true,
        Ok(false) => {
            let refreshed = try_refresh(core).await;
            if !refreshed && core.client.signed_in() && !core.session.expired.swap(true, Ordering::SeqCst) {
                log::warn!("YouTube Music session expired: the saved sign-in is no longer accepted");
                events::dispatch("sessionExpired", Value::Null);
            }
            refreshed
        }
        Err(e) => {
            log::warn!("Authentication check failed: {e:#}");
            keep = FAILED_CHECK_TTL;
            false
        }
    };
    *checked = Some((Instant::now() + keep, ok));
    drop(checked);
    // The reads that waited go on with the new cookies. Only a page that was
    // told the sign-in had expired needs to hear that it is back.
    if ok && core.session.clear_failure() {
        events::dispatch("sessionChanged", json!({ "signedIn": true }));
    }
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

/// Browse a page of the account's own. A session that ended since the last
/// check gets a normal page with nothing on it, which would replace a cached
/// library with an empty one, so that answer is checked again, not returned.
pub async fn browse(core: &Arc<Core>, browse_id: &str) -> Result<Arc<Value>> {
    require(core).await?;
    let response = core.client.browse(browse_id, None).await?;
    if logged_in_flag(&response) != Some(false) {
        return Ok(response);
    }
    *core.session.checked.lock().await = None;
    require(core).await?;
    let response = core.client.browse(browse_id, None).await?;
    if logged_in_flag(&response) == Some(false) {
        bail!("YouTube Music answered as if signed out. Try again.");
    }
    Ok(response)
}

pub async fn is_signed_in(core: &Arc<Core>) -> Value {
    let saved = core.client.signed_in();
    let expired = saved && core.session.expired.load(Ordering::SeqCst);
    json!({ "signedIn": saved && !expired, "expired": expired })
}

pub fn sign_out(core: &Arc<Core>) -> Value {
    let path = crate::paths::auth_path();
    core.client.set_auth(None);
    let _ = std::fs::remove_file(&path);
    core.session.reset();
    let cleared = core.store.clear();
    log::info!("Signed out and cleared {cleared} cached items");
    events::dispatch("sessionChanged", json!({ "signedIn": false }));
    Value::Null
}
