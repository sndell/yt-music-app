//! The session check against a local stand-in for YouTube.
//!
//! Every account read waits on this check, so a check that never answers looks
//! like a dead connection: playlists and queues load forever while songs, which
//! need no account, keep playing. Nothing here reaches the network.

use anyhow::anyhow;
use axum::http::{HeaderMap, StatusCode};
use axum::routing::post;
use axum::Router;
use futures_util::FutureExt;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{Mutex, MutexGuard};
use ytm_core::cache::LIBRARY_PLAYLISTS;
use ytm_core::methods::session::{self, authenticated};
use ytm_core::yt::auth::Auth;
use ytm_core::Core;

/// The tests share one data dir and one event sink, so they take turns.
static TURN: Mutex<()> = Mutex::const_new(());
/// Long enough for a slow machine, short enough to fail a hang.
const PATIENCE: Duration = Duration::from_secs(20);

struct Rig {
    core: Arc<Core>,
    /// While set, the account menu answers HTTP 500.
    down: Arc<AtomicBool>,
    events: Arc<parking_lot::Mutex<Vec<String>>>,
    _turn: MutexGuard<'static, ()>,
}

fn sign_in(state: &str) -> Auth {
    Auth::new(format!("__Secure-3PAPISID=test; state={state}"), "0".into()).unwrap()
}

/// A signed-in core whose saved cookies are `state`. Only `live` ones count as
/// signed in on the stand-in.
async fn rig(state: &str) -> Rig {
    let turn = TURN.lock().await;
    let dir = std::env::temp_dir().join(format!("ytm-session-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::env::set_var("YTM_DATA_DIR", &dir);
    let _ = std::fs::remove_file(ytm_core::paths::auth_path());
    // A fresh visitor id on disk, so no request goes looking for one.
    let visitor = json!({ "at": chrono::Utc::now().timestamp(), "visitor": "v", "jsUrl": "/js" });
    std::fs::write(dir.join("visitor.json"), visitor.to_string()).unwrap();

    let down = Arc::new(AtomicBool::new(false));
    let broken = down.clone();
    // Any page: an empty one that says whether the request was signed in.
    let menu = move |headers: HeaderMap| async move {
        if broken.load(Ordering::SeqCst) {
            return Err(StatusCode::INTERNAL_SERVER_ERROR);
        }
        let live = headers.get("cookie").and_then(|c| c.to_str().ok()).is_some_and(|c| c.contains("state=live"));
        let params = json!([{ "key": "logged_in", "value": if live { "1" } else { "0" } }]);
        Ok(json!({ "responseContext": { "serviceTrackingParams": [{ "params": params }] } }).to_string())
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, Router::new().route("/account/account_menu", post(menu.clone())).route("/browse", post(menu))).await });

    let core = Core::new(false);
    core.client.set_base(base);
    core.client.set_auth(Some(sign_in(state)));
    let events = Arc::new(parking_lot::Mutex::new(Vec::new()));
    let seen = events.clone();
    ytm_core::events::install(move |name, _: Value| seen.lock().push(name.to_string()));
    Rig { core, down, events, _turn: turn }
}

async fn check(core: &Arc<Core>) -> bool {
    tokio::time::timeout(PATIENCE, authenticated(core)).await.expect("the session check never answered")
}

/// Move past a wait without sitting through it.
async fn skip(time: Duration) {
    tokio::time::pause();
    tokio::time::advance(time).await;
    tokio::time::resume();
}

#[tokio::test]
async fn a_stale_sign_in_is_refreshed_and_reads_go_on() {
    let rig = rig("stale").await;
    let refreshes = Arc::new(AtomicUsize::new(0));
    let count = refreshes.clone();
    rig.core.set_refresher(Arc::new(move || {
        count.fetch_add(1, Ordering::SeqCst);
        async { Ok(sign_in("live")) }.boxed()
    }));

    // A page asks for several lists at once; one refresh serves them all.
    let (a, b, c) = tokio::join!(check(&rig.core), check(&rig.core), check(&rig.core));
    assert!(a && b && c);
    assert_eq!(refreshes.load(Ordering::SeqCst), 1);
    // The waiting reads go on with the new cookies, so the page has nothing to reload.
    assert!(rig.events.lock().is_empty());
    assert!(Auth::load(&ytm_core::paths::auth_path()).unwrap().cookie.contains("state=live"));

    // Google ends the session again hours later, in the same run.
    rig.core.client.set_auth(Some(sign_in("stale")));
    skip(Duration::from_secs(3600)).await;
    assert!(check(&rig.core).await);
    assert_eq!(refreshes.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn a_refresh_that_hangs_is_given_up_on() {
    let rig = rig("stale").await;
    rig.core.set_refresher(Arc::new(|| {
        async {
            // With the clock paused, an idle runtime jumps to the next deadline.
            tokio::time::pause();
            std::future::pending::<anyhow::Result<Auth>>().await
        }
        .boxed()
    }));
    assert!(!authenticated(&rig.core).await);
    assert_eq!(*rig.events.lock(), ["sessionExpired"]);
    assert!(session::require(&rig.core).await.unwrap_err().to_string().contains("expired"));
}

#[tokio::test]
async fn a_failed_refresh_is_tried_again_later() {
    let rig = rig("stale").await;
    let tries = Arc::new(AtomicUsize::new(0));
    let count = tries.clone();
    rig.core.set_refresher(Arc::new(move || {
        let first = count.fetch_add(1, Ordering::SeqCst) == 0;
        async move { if first { Err(anyhow!("YouTube Music did not load.")) } else { Ok(sign_in("live")) } }.boxed()
    }));
    assert!(!check(&rig.core).await);

    // Not on every check: each try loads a hidden page.
    skip(Duration::from_secs(120)).await;
    assert!(!check(&rig.core).await);
    assert_eq!(tries.load(Ordering::SeqCst), 1);

    skip(Duration::from_secs(600)).await;
    assert!(check(&rig.core).await);
    assert_eq!(*rig.events.lock(), ["sessionExpired", "sessionChanged"]);
}

#[tokio::test]
async fn an_unreachable_youtube_is_asked_again_within_seconds() {
    let rig = rig("live").await;
    rig.down.store(true, Ordering::SeqCst);
    assert!(!check(&rig.core).await);
    assert!(session::require(&rig.core).await.unwrap_err().to_string().contains("could not be reached"));

    rig.down.store(false, Ordering::SeqCst);
    skip(Duration::from_secs(6)).await;
    assert!(check(&rig.core).await);
    assert!(rig.events.lock().is_empty());
}

#[tokio::test]
async fn a_new_sign_in_clears_an_expired_one() {
    let rig = rig("stale").await;
    assert!(!check(&rig.core).await);
    assert!(tokio::time::timeout(PATIENCE, session::adopt(&rig.core, sign_in("stale"))).await.unwrap().is_err());
    tokio::time::timeout(PATIENCE, session::adopt(&rig.core, sign_in("live"))).await.unwrap().unwrap();
    assert!(check(&rig.core).await);
    assert_eq!(*rig.events.lock(), ["sessionExpired", "sessionChanged"]);
}

#[tokio::test]
async fn a_signed_out_answer_never_replaces_the_cached_library() {
    let rig = rig("live").await;
    let saved = json!({ "playlists": [{ "playlistId": "PLx" }] });
    rig.core.store.write(&LIBRARY_PLAYLISTS, "all", &saved);
    assert!(check(&rig.core).await);

    // Google ends the session while the last check still counts.
    rig.core.client.set_auth(Some(sign_in("stale")));
    let read = tokio::time::timeout(PATIENCE, rig.core.call("get_playlists", vec![json!(true)])).await.unwrap();
    assert!(read.is_err());
    assert_eq!(*rig.core.store.read(&LIBRARY_PLAYLISTS, "all").unwrap().payload, saved);

    // With a profile that can refresh, the same read just works.
    rig.core.client.set_auth(Some(sign_in("live")));
    skip(Duration::from_secs(700)).await;
    assert!(check(&rig.core).await);
    rig.core.client.set_auth(Some(sign_in("stale")));
    rig.core.set_refresher(Arc::new(|| async { Ok(sign_in("live")) }.boxed()));
    let read = tokio::time::timeout(PATIENCE, rig.core.call("get_playlists", vec![json!(true)])).await.unwrap();
    assert_eq!(read.unwrap()["fromCache"], false);
    rig.core.store.flush();
}

#[tokio::test]
async fn a_sign_out_during_a_refresh_sticks() {
    let rig = rig("stale").await;
    let core = Arc::downgrade(&rig.core);
    rig.core.set_refresher(Arc::new(move || {
        let core = core.upgrade().unwrap();
        async move {
            session::sign_out(&core);
            Ok(sign_in("live"))
        }
        .boxed()
    }));
    assert!(!check(&rig.core).await);
    assert!(!rig.core.client.signed_in());
    assert!(!ytm_core::paths::auth_path().exists());
    assert_eq!(*rig.events.lock(), ["sessionChanged"]);
}
