//! The queue (watch playlist), its tuner, and per-song state: like, year, history.
use crate::api::Core;
use crate::cache::{PLAYLIST, SONG_INFO, TUNER};
use crate::methods::session;
use crate::nav;
use crate::yt::auth::ORIGIN;
use crate::yt::nav as n;
use crate::yt::parse::watch as w;
use anyhow::{anyhow, bail, Result};
use rand::Rng;
use serde_json::{json, Value};
use std::sync::Arc;

/// ytmusicapi's default `limit` for `get_watch_playlist`, which the Python
/// app used: continuations are read until at least this many tracks.
const WATCH_LIMIT: usize = 25;
const RADIO_PARAMS: &str = "wAEB";
const SHUFFLE_PARAMS: &str = "wAEB8gECKAE%3D";
const SONG: &str = "MUSIC_VIDEO_TYPE_ATV";
/// The client playback nonce alphabet the web player draws from.
const CPN_ALPHABET: &[u8] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789-_";

/// The library playlist's radio. A bare playlist id plays the list in order.
fn radio_playlist_id(playlist_id: &str) -> String {
    let bare = playlist_id.strip_prefix("VL").unwrap_or(playlist_id);
    if bare.starts_with("RDAMPL") { bare.to_string() } else { format!("RDAMPL{bare}") }
}

/// The `next` body ytmusicapi's `get_watch_playlist` sends, and whether the
/// queue is a plain playlist (which pages differently from a radio).
fn watch_body(video_id: Option<&str>, playlist_id: Option<&str>, radio: bool, shuffle: bool) -> Result<(Value, bool)> {
    let mut body = json!({
        "enablePersistentPlaylistPanel": true,
        "isAudioOnly": true,
        "tunerSettingValue": "AUTOMIX_SETTING_NORMAL",
    });
    if video_id.is_none() && playlist_id.is_none() {
        bail!("A video id or a playlist id is required");
    }
    let mut playlist_id = playlist_id.map(str::to_string);
    if let Some(video) = video_id {
        body["videoId"] = json!(video);
        playlist_id.get_or_insert_with(|| format!("RDAMVM{video}"));
        if !(radio || shuffle) {
            body["watchEndpointMusicSupportedConfigs"] = json!({
                "watchEndpointMusicConfig": { "hasPersistentPlaylistPanel": true, "musicVideoType": SONG }
            });
        }
    }
    let mut is_playlist = false;
    if let Some(id) = &playlist_id {
        let id = id.strip_prefix("VL").unwrap_or(id);
        is_playlist = id.starts_with("PL") || id.starts_with("OLA");
        body["playlistId"] = json!(id);
        if shuffle {
            body["params"] = json!(SHUFFLE_PARAMS);
        }
    }
    if radio {
        body["params"] = json!(RADIO_PARAMS);
    }
    Ok((body, is_playlist))
}

fn song_body(video_id: &str) -> Value {
    json!({
        "enablePersistentPlaylistPanel": true,
        "isAudioOnly": true,
        "videoId": video_id,
        "playlistId": format!("RDAMVM{video_id}"),
    })
}

pub async fn get_watch_playlist(c: &Arc<Core>, video_id: Option<String>, playlist_id: Option<String>, radio: bool, shuffle: bool) -> Result<Value> {
    session::require(c).await?;
    let mut playlist_id = playlist_id;
    if let (true, Some(id), None) = (radio, &playlist_id, &video_id) {
        playlist_id = Some(radio_playlist_id(id));
    }
    // Playing a library playlist (not one of YouTube's mixes) scores it for
    // the add-to-playlist recommendations.
    if let Some(id) = playlist_id.as_deref().filter(|id| !id.starts_with("RD") && !id.starts_with("LM")) {
        crate::methods::playlists::record_play(c, id);
    }
    let (body, is_playlist) = watch_body(video_id.as_deref(), playlist_id.as_deref(), radio, shuffle)?;
    let response = c.client.post("next", body.clone()).await?;
    let renderer = w::watch_next_renderer(&response).ok_or_else(|| anyhow!("YouTube Music returned no queue"))?;
    let (lyrics, related) = w::tab_browse_ids(renderer);
    let mut panel = w::playlist_panel(renderer).cloned().ok_or_else(|| match &playlist_id {
        Some(id) => anyhow!("YouTube Music returned no queue for {id}. A private playlist can cause this."),
        None => anyhow!("YouTube Music returned no queue"),
    })?;
    let contents = n::arr(panel.get("contents"));
    let queue_id = w::panel_playlist_id(contents);
    let mut tracks = w::parse_watch_tracks(contents);

    let first = tracks.len();
    while tracks.len() - first < WATCH_LIMIT.saturating_sub(first) {
        let Some(token) = w::panel_token(&panel, !is_playlist) else { break };
        let mut next = body.clone();
        next["continuation"] = json!(token);
        let page = c.client.post("next", next).await?;
        let Some(more) = nav!(&page, "continuationContents", "playlistPanelContinuation") else { break };
        let parsed = w::parse_watch_tracks(n::arr(more.get("contents")));
        if parsed.is_empty() {
            break;
        }
        tracks.extend(parsed);
        panel = more.clone();
    }

    if let Some(video) = video_id.as_deref() {
        remember_song_info(c, &response, video);
        // A song radio's body is the tuner's, so its chips come for free.
        if radio && playlist_id.is_none() {
            let chips = w::tuner_chips(&response);
            if !chips.is_empty() {
                c.store.write(&TUNER, video, &json!({ "chips": chips }));
            }
        }
    }
    Ok(json!({ "tracks": tracks, "playlistId": queue_id, "lyrics": lyrics, "related": related }))
}

/// YouTube's own shuffle of a playlist: one `next` request that answers with a
/// random song from anywhere in the list and about fifty more after it. A true
/// shuffle plays from this while the whole list is still being read page by
/// page (about ten seconds for 1,700 songs), then swaps in its own order.
/// Records no play, because the true shuffle already counted this one.
pub async fn get_playlist_shuffle_opener(c: &Arc<Core>, playlist_id: &str) -> Result<Value> {
    if playlist_id.is_empty() {
        bail!("A playlist id is required");
    }
    session::require(c).await?;
    let (body, _) = watch_body(None, Some(playlist_id), false, true)?;
    let response = c.client.post("next", body).await?;
    let tracks = w::watch_next_renderer(&response)
        .and_then(w::playlist_panel)
        .map(|panel| w::parse_watch_tracks(n::arr(panel.get("contents"))))
        .unwrap_or_default();
    log::info!("Shuffle opener for '{playlist_id}': {} tracks", tracks.len());
    Ok(json!({ "tracks": tracks }))
}

/// Keep the playing song's like state and year from a `next` answer the
/// queue already paid for, so the player's song-info read is a memo hit.
fn remember_song_info(c: &Arc<Core>, response: &Value, video_id: &str) {
    if let Some(status) = w::like_status_in(response, video_id) {
        c.store.write(&SONG_INFO, video_id, &json!({ "likeStatus": status, "year": w::year_in(response, video_id) }));
    }
}

pub async fn get_queue_tuner(c: &Arc<Core>, video_id: &str) -> Result<Value> {
    let video_id = video_id.trim();
    if video_id.is_empty() {
        return Ok(json!([]));
    }
    if let Some(entry) = c.store.read(&TUNER, video_id) {
        if let Some(chips) = entry.payload.get("chips").filter(|c| c.is_array()) {
            return Ok(chips.clone());
        }
    }
    let (body, _) = watch_body(Some(video_id), None, true, false)?;
    let chips = match c.client.post("next", body).await {
        Ok(response) => w::tuner_chips(&response),
        Err(e) => {
            log::warn!("Failed to fetch queue tuner: {e:#}");
            return Ok(json!([]));
        }
    };
    if !chips.is_empty() {
        c.store.write(&TUNER, video_id, &json!({ "chips": chips }));
    }
    Ok(Value::Array(chips))
}

pub async fn get_song_info(c: &Arc<Core>, video_id: &str) -> Result<Value> {
    if video_id.is_empty() {
        bail!("video id is required");
    }
    if let Some(entry) = c.store.read(&SONG_INFO, video_id) {
        return Ok(json!({ "likeStatus": entry.payload["likeStatus"], "year": entry.payload["year"] }));
    }
    let response = c.client.post("next", song_body(video_id)).await?;
    // Music videos and other non-song videos carry no like button here.
    let status = w::like_status_in(&response, video_id).unwrap_or_else(|| "INDIFFERENT".into());
    let info = json!({ "likeStatus": status, "year": w::year_in(&response, video_id) });
    c.store.write(&SONG_INFO, video_id, &info);
    Ok(info)
}

fn rate_request(video_id: &str, rating: &str) -> Result<(&'static str, Value)> {
    let endpoint = match rating {
        "LIKE" => "like/like",
        "DISLIKE" => "like/dislike",
        "INDIFFERENT" => "like/removelike",
        other => bail!("Invalid rating: {other}"),
    };
    Ok((endpoint, json!({ "target": { "videoId": video_id } })))
}

pub async fn rate_song(c: &Arc<Core>, video_id: &str, rating: &str) -> Result<Value> {
    if video_id.is_empty() {
        bail!("video id is required");
    }
    let (endpoint, body) = rate_request(video_id, rating)?;
    c.client.post_signed(endpoint, body).await?;
    update_cached_like_status(c, video_id, rating).await;
    log::info!("Rated {video_id} as {rating}");
    Ok(json!({ "likeStatus": rating }))
}

/// Keep every cached copy of the song's like state in step with a rating:
/// the playlists that list it and the player's song-info memo.
async fn update_cached_like_status(c: &Arc<Core>, video_id: &str, rating: &str) {
    if let Some(entry) = c.store.read(&SONG_INFO, video_id) {
        let mut info = (*entry.payload).clone();
        info["likeStatus"] = json!(rating);
        c.store.write(&SONG_INFO, video_id, &info);
    }
    let core = Arc::clone(c);
    let (video_id, rating) = (video_id.to_string(), rating.to_string());
    let result = tokio::task::spawn_blocking(move || {
        for (id, mut playlist) in core.store.entries(&PLAYLIST) {
            let Some(tracks) = playlist.get_mut("tracks").and_then(Value::as_array_mut) else { continue };
            let mut changed = false;
            for track in tracks.iter_mut().filter(|t| t["videoId"] == video_id.as_str() && t["likeStatus"] != rating.as_str()) {
                track["likeStatus"] = json!(rating);
                changed = true;
            }
            if changed {
                core.store.write(&PLAYLIST, &id, &playlist);
            }
        }
    })
    .await;
    if let Err(e) = result {
        log::warn!("Could not update cached like status: {e}");
    }
}

/// Days since the epoch, less one: ytmusicapi's default signature timestamp.
fn signature_timestamp() -> i64 {
    chrono::Utc::now().timestamp() / 86_400 - 1
}

fn playback_nonce() -> String {
    let mut rng = rand::thread_rng();
    (0..16).map(|_| CPN_ALPHABET[rng.gen_range(0..CPN_ALPHABET.len())] as char).collect()
}

/// ytmusicapi's `add_history_item` URL: the player's stats URL with the
/// version, client and a fresh playback nonce appended.
fn history_url(base: &str, cpn: &str) -> Result<url::Url> {
    let mut url = url::Url::parse(base)?;
    url.query_pairs_mut().append_pair("ver", "2").append_pair("c", "WEB_REMIX").append_pair("cpn", cpn);
    Ok(url)
}

pub async fn add_song_to_history(c: &Arc<Core>, video_id: &str) -> Result<Value> {
    if video_id.is_empty() || session::require(c).await.is_err() {
        return Ok(json!({ "added": false }));
    }
    match send_history(c, video_id).await {
        Ok(added) => Ok(json!({ "added": added })),
        Err(e) => {
            log::warn!("Failed to add {video_id} to history: {e:#}");
            Ok(json!({ "added": false }))
        }
    }
}

async fn send_history(c: &Arc<Core>, video_id: &str) -> Result<bool> {
    let body = json!({
        "playbackContext": { "contentPlaybackContext": { "signatureTimestamp": signature_timestamp() } },
        "video_id": video_id,
    });
    let song = c.client.post_signed("player", body).await?;
    // Music videos and other non-song videos stay out of the history.
    let video_type = nav!(&song, "videoDetails", "musicVideoType").and_then(Value::as_str);
    if video_type != Some(SONG) {
        log::info!("Skipped history for {video_id} ({})", video_type.unwrap_or("no type"));
        return Ok(false);
    }
    let base = nav!(&song, "playbackTracking", "videostatsPlaybackUrl", "baseUrl")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow!("The player answer has no playback tracking URL"))?;
    let url = history_url(base, &playback_nonce())?;
    let auth = c.client.auth().ok_or_else(|| anyhow!("Sign in to YouTube Music first."))?;
    let mut request = c
        .client
        .http()
        .get(url)
        .header("cookie", &auth.cookie)
        .header("x-goog-authuser", &auth.auth_user)
        .header("authorization", auth.authorization(ORIGIN)?)
        .header("origin", ORIGIN)
        .header("x-origin", ORIGIN);
    if let Some(visitor) = c.client.visitor_id().await {
        request = request.header("x-goog-visitor-id", visitor);
    }
    let status = request.send().await?.status();
    if status.as_u16() == 204 {
        log::info!("Added {video_id} to history");
        Ok(true)
    } else {
        log::warn!("History update for {video_id} returned {status}");
        Ok(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_url_appends_the_player_params() {
        let base = "https://music.youtube.com/api/stats/playback?cl=1&docid=abc&ei=xyz";
        let url = history_url(base, "ABCDEFGHIJKLMNOP").unwrap();
        assert_eq!(url.as_str(), "https://music.youtube.com/api/stats/playback?cl=1&docid=abc&ei=xyz&ver=2&c=WEB_REMIX&cpn=ABCDEFGHIJKLMNOP");
    }

    #[test]
    fn playback_nonce_is_sixteen_alphabet_chars() {
        let cpn = playback_nonce();
        assert_eq!(cpn.len(), 16);
        assert!(cpn.bytes().all(|b| CPN_ALPHABET.contains(&b)));
        assert_ne!(cpn, playback_nonce());
    }

    #[test]
    fn rate_endpoints_match_ytmusicapi() {
        for (rating, endpoint) in [("LIKE", "like/like"), ("DISLIKE", "like/dislike"), ("INDIFFERENT", "like/removelike")] {
            let (got, body) = rate_request("vid", rating).unwrap();
            assert_eq!(got, endpoint);
            assert_eq!(body, json!({ "target": { "videoId": "vid" } }));
        }
        assert!(rate_request("vid", "MEH").is_err());
    }

    #[test]
    fn watch_body_follows_ytmusicapi() {
        let (body, playlist) = watch_body(Some("v"), None, false, false).unwrap();
        assert!(!playlist);
        assert_eq!(body["playlistId"], "RDAMVMv");
        assert!(body.get("params").is_none());
        assert_eq!(body["watchEndpointMusicSupportedConfigs"]["watchEndpointMusicConfig"]["musicVideoType"], SONG);

        let (body, _) = watch_body(Some("v"), None, true, false).unwrap();
        assert_eq!(body["params"], RADIO_PARAMS);
        assert!(body.get("watchEndpointMusicSupportedConfigs").is_none());

        let (body, playlist) = watch_body(None, Some("VLPLabc"), false, true).unwrap();
        assert!(playlist);
        assert_eq!(body["playlistId"], "PLabc");
        assert_eq!(body["params"], SHUFFLE_PARAMS);
        assert!(body.get("videoId").is_none());

        assert_eq!(radio_playlist_id("VLPLabc"), "RDAMPLPLabc");
        assert_eq!(radio_playlist_id("RDAMPLPLabc"), "RDAMPLPLabc");
        assert!(watch_body(None, None, false, false).is_err());
    }

    #[test]
    fn signature_timestamp_is_yesterday_in_days() {
        let days = chrono::Utc::now().timestamp() / 86_400;
        assert_eq!(signature_timestamp(), days - 1);
    }
}
