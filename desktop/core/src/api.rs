//! The page's API: one entry point, `Core::call(method, args)`, mapping the
//! method names in `ui/src/lib/api/generated/methods.ts` to Rust.
//!
//! Arguments arrive positionally, exactly as the page passes them, so the UI
//! contract did not have to change when the backend did.

use crate::cache::{self, Family, Store};
use crate::methods;
use crate::prefs::Prefs;
use crate::yt::auth::Auth;
use crate::yt::Client;
use anyhow::{anyhow, bail, Result};
use futures_util::future::BoxFuture;
use parking_lot::RwLock;
use serde_json::{json, Value};
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

/// A call still running after this is logged. Only a playlist or library of
/// many thousand songs should ever reach it.
const SLOW_CALL: Duration = Duration::from_secs(30);

pub type Refresher = Arc<dyn Fn() -> BoxFuture<'static, Result<Auth>> + Send + Sync>;

pub struct Core {
    pub client: Arc<Client>,
    pub store: Store,
    pub prefs: Prefs,
    pub streams: crate::stream::Streams,
    pub proxy: crate::proxy::Proxy,
    pub session: methods::session::Session,
    /// Installed by the desktop app: reloads YouTube Music in the signed-in
    /// WebView profile, hidden, and returns the fresh cookies.
    pub refresher: RwLock<Option<Refresher>>,
    pub frozen: bool,
}

impl Core {
    pub fn new(frozen: bool) -> Arc<Self> {
        let auth = Auth::load(&crate::paths::auth_path());
        let client = Client::new(auth);
        let proxy = crate::proxy::Proxy::start(client.http().clone());
        Arc::new(Self {
            client,
            store: Store::new(crate::paths::cache_dir()),
            prefs: Prefs::load(crate::paths::data_dir().join("preferences.json")),
            streams: Default::default(),
            proxy,
            session: Default::default(),
            refresher: RwLock::new(None),
            frozen,
        })
    }

    pub fn set_refresher(&self, refresher: Refresher) {
        *self.refresher.write() = Some(refresher);
    }

    /// Paint from the store when allowed, else fetch, store and return.
    pub async fn cached<F, Fut>(&self, family: &Family, id: &str, force: bool, fetch: F) -> Result<Value>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Result<Value>>,
    {
        if !force {
            if let Some(entry) = self.store.read(family, id) {
                return Ok(cache::annotate(&entry.payload, true, cache::is_stale(family, &entry)));
            }
        }
        let fresh = fetch().await?;
        self.store.write(family, id, &fresh);
        Ok(cache::annotate(&fresh, false, false))
    }

    pub async fn call(self: &Arc<Self>, method: &str, args: Vec<Value>) -> Result<Value> {
        let args = args
            .into_iter()
            .map(|v| match v {
                // The page hands covers back (colour reads, inlining) as the
                // local addresses it was given.
                Value::String(s) => Value::String(self.proxy.original_url(&s)),
                other => other,
            })
            .collect();
        let mut work = std::pin::pin!(self.dispatch(method, args));
        let answer = match tokio::time::timeout(SLOW_CALL, &mut work).await {
            Ok(answer) => answer,
            Err(_) => {
                log::warn!("{method} is still running after {} s", SLOW_CALL.as_secs());
                work.await
            }
        };
        let mut value = answer.inspect_err(|e| log::warn!("{method} failed: {e:#}"))?;
        self.proxy.localize_images(&mut value);
        Ok(value)
    }

    async fn dispatch(self: &Arc<Self>, method: &str, args: Vec<Value>) -> Result<Value> {
        let a = Args(args);
        let c = self;
        use methods::*;
        Ok(match method {
            // Covers
            "get_cover_color" => json!(crate::color::cover_color(c, &a.str(0)?).await),
            "inline_thumbnail" => json!(crate::color::inline_thumbnail(c, &a.str(0)?).await),

            // Feeds
            "get_home" => feeds::get_home(c, a.flag(0)).await?,
            "get_quick_picks" => feeds::get_quick_picks(c).await?,
            "get_explore" => feeds::get_explore(c, a.flag(0)).await?,
            "get_mood_categories" => feeds::get_mood_categories(c, a.flag(0)).await?,
            "get_mood_playlists" => feeds::get_mood_playlists(c, &a.str(0)?, a.flag(1)).await?,
            "get_charts" => feeds::get_charts(c, a.opt_str(0).as_deref(), a.flag(1)).await?,
            "get_song_related" => feeds::get_song_related(c, &a.str(0)?).await?,

            // Search
            "search" => search::search(c, &a.str(0)?, a.opt_str(1).as_deref(), a.opt_str(2).as_deref(), a.int(3, 20)).await?,
            "get_search_suggestions" => search::suggestions(c, &a.str(0)?).await?,

            // Library and playlists
            "get_playlists" => playlists::get_playlists(c, a.flag(0)).await?,
            "get_library_songs" => library::songs(c, a.flag(1)).await?,
            "get_library_albums" => library::albums(c, a.flag(1)).await?,
            "get_library_artists" => library::artists(c, a.flag(1)).await?,
            "get_history" => library::history(c).await?,
            "shuffle_tracks" => playlists::shuffle_tracks(a.str_list(0)),
            "get_playlist_items" => playlists::get_playlist_items(c, &a.str(0)?, a.flag(1)).await?,
            "get_playlist_page" => playlists::get_playlist_page(c, &a.str(0)?, &a.str(1)?).await?,
            "get_playlist_all_tracks" => playlists::get_playlist_all_tracks(c, &a.str(0)?).await?,
            "get_playlist_shuffle_tracks" => playlists::get_playlist_shuffle_tracks(c, &a.str(0)?).await?,
            "move_playlist_item" => playlists::move_playlist_item(c, &a.str(0)?, &a.str(1)?, a.opt_str(2).as_deref()).await?,
            "add_playlist_items" => playlists::add_playlist_items(c, &a.str(0)?, a.str_list(1), a.flag(2)).await?,
            "remove_playlist_items" => playlists::remove_playlist_items(c, &a.str(0)?, a.value(1)).await?,
            "remove_playlist_videos" => playlists::remove_playlist_videos(c, &a.str(0)?, a.str_list(1), a.value(2)).await?,
            "edit_playlist" => playlists::edit_playlist(c, &a.str(0)?, a.value(1)).await?,
            "delete_playlist" => playlists::delete_playlist(c, &a.str(0)?).await?,
            "create_playlist" => playlists::create_playlist(
                c,
                &a.str(0)?,
                &a.opt_str(1).unwrap_or_default(),
                &a.opt_str(2).unwrap_or_else(|| "PRIVATE".into()),
                a.str_list(3),
            )
            .await?,
            "rate_playlist" => playlists::rate_playlist(c, &a.str(0)?, &a.str(1)?).await?,
            "get_recommended_playlists" => playlists::recommended(c, a.int(0, 6)),
            "record_playlist_play" => playlists::record_play(c, &a.str(0)?),
            "invalidate_playlist_cache" => playlists::invalidate(c, a.str_list(0)),
            "clear_all_cache" => json!({ "cleared": c.store.clear() }),

            // Albums and artists
            "get_album" => browse::get_album(c, &a.str(0)?, a.flag(1)).await?,
            "get_artist" => browse::get_artist(c, &a.str(0)?, a.flag(1)).await?,
            "get_artist_albums" => browse::get_artist_albums(c, &a.str(0)?, &a.str(1)?).await?,

            // Watch, songs and lyrics
            "get_watch_playlist" => watch::get_watch_playlist(c, a.opt_str(0), a.opt_str(1), a.flag(2), a.flag(3)).await?,
            "get_playlist_shuffle_opener" => watch::get_playlist_shuffle_opener(c, &a.str(0)?).await?,
            "get_queue_tuner" => watch::get_queue_tuner(c, &a.str(0)?).await?,
            "get_song_info" => watch::get_song_info(c, &a.str(0)?).await?,
            "rate_song" => watch::rate_song(c, &a.str(0)?, &a.str(1)?).await?,
            "add_song_to_history" => watch::add_song_to_history(c, &a.str(0)?).await?,
            "get_lyrics" => crate::lyrics::get_lyrics(c, &a.str(0)?).await?,
            "translate_lyrics" => crate::translate::translate_lyrics(c, &a.str(0)?, &a.opt_str(1).unwrap_or_else(|| "en".into())).await?,

            // Audio
            "get_audio_stream" => crate::stream::get_audio_stream(c, &a.str(0)?, a.flag(1)).await?,
            "prefetch_audio_stream" => crate::stream::prefetch(c, &a.str(0)?),
            "get_track_analysis" => crate::stream::get_track_analysis(c, &a.str(0)?),
            "store_track_analysis" => crate::stream::store_track_analysis(c, &a.str(0)?, &a.value(1))?,
            "report_playback_error" => {
                log::warn!(
                    "Playback error for {}: MediaError {} {}{}",
                    a.str(0)?,
                    a.int(1, 0),
                    a.opt_str(2).unwrap_or_default(),
                    if a.flag(3) { " (after a retry)" } else { "" }
                );
                Value::Null
            }

            // Session
            "is_signed_in" => session::is_signed_in(c).await,
            "sign_out" => session::sign_out(c),

            // Preferences
            "get_volume" => json!(c.prefs.volume()),
            "set_volume" => json!(c.prefs.set_volume(&a.value(0))),
            "get_horizontal_nav" => json!(c.prefs.flag("horizontal_nav")),
            "set_horizontal_nav" => json!(c.prefs.set_flag("horizontal_nav", &a.value(0))),
            "get_equalizer" => c.prefs.equalizer(),
            "set_equalizer" => c.prefs.set_equalizer(&a.value(0)),
            "get_crossfade_seconds" => json!(c.prefs.crossfade_seconds()),
            "set_crossfade_seconds" => json!(c.prefs.set_crossfade_seconds(&a.value(0))),
            "get_automix" => json!(c.prefs.flag_or("automix", true)),
            "set_automix" => {
                if let Some(enabled) = a.value(0).as_bool() {
                    c.prefs.set_flag("automix", &json!(enabled));
                }
                json!(c.prefs.flag_or("automix", true))
            }
            "get_settings" => c.prefs.settings(),
            "set_setting" => c.prefs.set_setting(&a.str(0)?, a.value(1))?,
            "get_saved_session" => c.prefs.raw("session").unwrap_or(Value::Null),
            "save_session" => {
                // The queue and position to resume on the next launch.
                let value = a.value(0);
                let mut values = value;
                if let Some(map) = values.as_object_mut() {
                    map.insert("savedAt".into(), json!(cache::now()));
                }
                c.prefs.set_raw("session", values);
                Value::Null
            }

            // Updates
            "get_update_status" => crate::updates::status(c).await,
            "get_update_history" => crate::updates::history(c).await,
            "install_update" => crate::updates::install(c).await?,

            other => bail!("Unknown method {other}"),
        })
    }
}

/// Positional arguments with forgiving readers: a missing optional argument
/// is its default, a wrong type for a required one is an error.
pub struct Args(pub Vec<Value>);

impl Args {
    pub fn value(&self, i: usize) -> Value {
        self.0.get(i).cloned().unwrap_or(Value::Null)
    }

    pub fn str(&self, i: usize) -> Result<String> {
        match self.0.get(i) {
            Some(Value::String(s)) => Ok(s.clone()),
            Some(Value::Number(n)) => Ok(n.to_string()),
            _ => Err(anyhow!("Argument {} must be a string", i + 1)),
        }
    }

    pub fn opt_str(&self, i: usize) -> Option<String> {
        match self.0.get(i) {
            Some(Value::String(s)) if !s.is_empty() => Some(s.clone()),
            _ => None,
        }
    }

    pub fn flag(&self, i: usize) -> bool {
        match self.0.get(i) {
            Some(Value::Bool(b)) => *b,
            Some(Value::String(s)) => s == "true" || s == "1",
            _ => false,
        }
    }

    pub fn int(&self, i: usize, default: i64) -> i64 {
        match self.0.get(i) {
            Some(Value::Number(n)) => n.as_f64().map(|f| f as i64).unwrap_or(default),
            Some(Value::String(s)) => s.parse().unwrap_or(default),
            _ => default,
        }
    }

    pub fn float(&self, i: usize) -> Result<f64> {
        match self.0.get(i) {
            Some(Value::Number(n)) => n.as_f64().ok_or_else(|| anyhow!("Argument {} must be a number", i + 1)),
            Some(Value::String(s)) => s.parse().map_err(|_| anyhow!("Argument {} must be a number", i + 1)),
            _ => Err(anyhow!("Argument {} must be a number", i + 1)),
        }
    }

    pub fn str_list(&self, i: usize) -> Vec<String> {
        match self.0.get(i) {
            Some(Value::Array(list)) => list.iter().filter_map(|v| v.as_str().map(str::to_string)).collect(),
            Some(Value::String(s)) if !s.is_empty() => vec![s.clone()],
            _ => Vec::new(),
        }
    }
}
