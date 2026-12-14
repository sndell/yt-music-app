//! Playlists: reading, paging, writes, and the add-to-playlist recommendations.
//!
//! A playlist is read a page at a time and cached as it goes: the first read is
//! the header plus about a hundred rows and a `nextToken`, and each later page
//! is appended to the cached payload while it still follows it. Every write
//! drops what it made stale, including the sidebar's list.

#[path = "playlist_stats.rs"]
mod stats;

use crate::api::Core;
use crate::cache::{LIBRARY_PLAYLISTS, PLAYLIST};
use crate::methods::session;
use crate::yt::parse::playlist as parse;
use anyhow::{anyhow, bail, Result};
use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

const EDIT: &str = "browse/edit_playlist";
const PRIVACY: [&str; 3] = ["PUBLIC", "PRIVATE", "UNLISTED"];

pub async fn get_playlists(c: &Arc<Core>, force: bool) -> Result<Value> {
    c.cached(&LIBRARY_PLAYLISTS, "all", force, || async {
        session::require(c).await?;
        let first = c.client.browse("FEmusic_liked_playlists", None).await?;
        let (mut playlists, mut token) = parse::library_page(&first);
        let mut seen = HashSet::new();
        while let Some(t) = token.filter(|t| seen.insert(t.clone())) {
            let page = c.client.browse_continuation(&t).await?;
            let (more, next) = parse::library_page(&page);
            if more.is_empty() {
                break;
            }
            playlists.extend(more);
            token = next;
        }
        log::info!("Playlists fetched (count: {})", playlists.len());
        Ok(json!({ "playlists": playlists }))
    })
    .await
}

pub fn shuffle_tracks(mut ids: Vec<String>) -> Value {
    use rand::seq::SliceRandom;
    ids.retain(|id| !id.is_empty());
    // OsRng is the OS CSPRNG, so every ordering is equally likely and none is
    // predictable from a seed.
    ids.shuffle(&mut rand::rngs::OsRng);
    json!(ids)
}

fn browse_id(id: &str) -> String {
    if id.starts_with("VL") { id.to_string() } else { format!("VL{id}") }
}

/// The header and first page as the page's `PlaylistDetails`, minus the color.
async fn read_first(c: &Arc<Core>, id: &str) -> Result<(Value, Option<String>, bool)> {
    let response = c.client.browse(&browse_id(id), None).await?;
    // A playlist created moments ago answers with a stub page and no header
    // until YouTube has prepared it (15 s to minutes).
    let header = parse::header(&response, id)
        .ok_or_else(|| anyhow!("YouTube Music is still preparing this playlist. Try again in a moment."))?;
    let (tracks, token) = parse::first_page(&response, header.collaborative);
    let mut payload = header.payload;
    // A generated mix reports no count and never ends, so it stays at one page.
    let token = header.track_count.and(token);
    payload["trackCount"] = json!(header.track_count.unwrap_or(tracks.len() as i64));
    payload["durationSeconds"] = json!(duration_of(&tracks));
    payload["tracks"] = Value::Array(tracks);
    payload["nextToken"] = json!(token);
    Ok((payload, token, header.collaborative))
}

fn duration_of(tracks: &[Value]) -> i64 {
    tracks.iter().filter_map(|t| t.get("durationSeconds").and_then(Value::as_i64)).sum()
}

async fn with_color(c: &Arc<Core>, mut payload: Value) -> Value {
    payload["dominantColor"] = json!(crate::color::dominant_color(c, &payload["thumbnails"]).await);
    payload
}

/// The header and every row, following the tokens to the end.
async fn read_whole(c: &Arc<Core>, id: &str) -> Result<Value> {
    let (mut payload, mut token, collaborative) = read_first(c, id).await?;
    let mut tracks = match payload["tracks"].take() {
        Value::Array(list) => list,
        _ => Vec::new(),
    };
    let mut seen = HashSet::new();
    while let Some(t) = token.filter(|t| seen.insert(t.clone())) {
        let response = c.client.browse_continuation(&t).await?;
        let (page, next) = parse::continuation_page(&response, collaborative);
        if page.is_empty() {
            break;
        }
        tracks.extend(page);
        token = next;
    }
    payload["tracks"] = Value::Array(tracks);
    payload["nextToken"] = Value::Null;
    Ok(payload)
}

pub async fn get_playlist_items(c: &Arc<Core>, id: &str, force: bool) -> Result<Value> {
    c.cached(&PLAYLIST, id, force, || async {
        session::require(c).await?;
        let (payload, token, _) = read_first(c, id).await?;
        log::info!(
            "Playlist '{}' fetched (tracks: {}, more: {})",
            payload["title"].as_str().unwrap_or(""),
            payload["tracks"].as_array().map_or(0, Vec::len),
            token.is_some()
        );
        Ok(with_color(c, payload).await)
    })
    .await
}

pub async fn get_playlist_page(c: &Arc<Core>, id: &str, token: &str) -> Result<Value> {
    if id.is_empty() || token.is_empty() {
        bail!("A playlist id and page token are required");
    }
    session::require(c).await?;
    let cached = c.store.read(&PLAYLIST, id).map(|e| (*e.payload).clone());
    let collaborative = cached.as_ref().is_some_and(|p| p.get("collaborators").is_some_and(|v| !v.is_null()));
    let response = c.client.browse_continuation(token).await?;
    let (tracks, next) = parse::continuation_page(&response, collaborative);
    log::info!("Playlist '{id}' page fetched (tracks: {}, more: {})", tracks.len(), next.is_some());
    // Append only while this page still follows the cached one: a second
    // loader replaying the token would duplicate rows, and a cache a refresh
    // already replaced would be corrupted.
    if let Some(mut cached) = cached.filter(|p| p.get("nextToken").and_then(Value::as_str) == Some(token)) {
        if let Some(list) = cached.get_mut("tracks").and_then(Value::as_array_mut) {
            list.extend(tracks.iter().cloned());
        }
        cached["nextToken"] = json!(next);
        c.store.write(&PLAYLIST, id, &cached);
    }
    Ok(json!({ "tracks": tracks, "nextToken": next }))
}

/// Always from YouTube: queueing and a write's row lookup act on the rows as
/// they are now.
pub async fn get_playlist_all_tracks(c: &Arc<Core>, id: &str) -> Result<Value> {
    if id.is_empty() {
        bail!("A playlist id is required");
    }
    session::require(c).await?;
    let mut payload = read_whole(c, id).await?;
    let tracks = payload["tracks"].take();
    log::info!("Playlist '{id}' read whole (tracks: {})", tracks.as_array().map_or(0, Vec::len));
    Ok(json!({ "tracks": tracks }))
}

/// From the cache when it holds every page; otherwise read whole once and
/// stored, so the next shuffle and the view's warm open both start from it.
pub async fn get_playlist_shuffle_tracks(c: &Arc<Core>, id: &str) -> Result<Value> {
    if id.is_empty() {
        bail!("A playlist id is required");
    }
    if let Some(entry) = c.store.read(&PLAYLIST, id) {
        if entry.payload.get("nextToken").is_some_and(Value::is_null) {
            if let Some(tracks) = entry.payload.get("tracks").filter(|t| t.is_array()) {
                log::info!("Playlist '{id}' shuffled from cache (tracks: {})", tracks.as_array().map_or(0, Vec::len));
                return Ok(json!({ "tracks": tracks }));
            }
        }
    }
    session::require(c).await?;
    let payload = with_color(c, read_whole(c, id).await?).await;
    c.store.write(&PLAYLIST, id, &payload);
    log::info!("Playlist '{id}' read whole for shuffle (tracks: {})", payload["tracks"].as_array().map_or(0, Vec::len));
    Ok(json!({ "tracks": payload["tracks"] }))
}

// Writes. Each request body is built by a pure function below so the tests can
// hold it against the body ytmusicapi sends.

fn bare(id: &str) -> &str {
    id.strip_prefix("VL").unwrap_or(id)
}

fn move_body(id: &str, set_video_id: &str, before: Option<&str>) -> Value {
    let mut action = json!({ "action": "ACTION_MOVE_VIDEO_BEFORE", "setVideoId": set_video_id });
    if let Some(before) = before {
        action["movedSetVideoIdSuccessor"] = json!(before);
    }
    json!({ "playlistId": bare(id), "actions": [action] })
}

fn add_body(id: &str, video_ids: &[String], duplicates: bool) -> Value {
    let actions: Vec<Value> = video_ids
        .iter()
        .map(|v| {
            let mut action = json!({ "action": "ACTION_ADD_VIDEO", "addedVideoId": v });
            // ytmusicapi's naming: "skip" the dedupe check, so a duplicate goes in.
            if duplicates {
                action["dedupeOption"] = json!("DEDUPE_OPTION_SKIP");
            }
            action
        })
        .collect();
    json!({ "playlistId": bare(id), "actions": actions })
}

fn remove_body(id: &str, rows: &[(String, String)]) -> Value {
    let actions: Vec<Value> = rows
        .iter()
        .map(|(video, set)| json!({ "setVideoId": set, "removedVideoId": video, "action": "ACTION_REMOVE_VIDEO" }))
        .collect();
    json!({ "playlistId": bare(id), "actions": actions })
}

/// ytmusicapi skips an empty title or description, so neither can be cleared.
fn edit_body(id: &str, title: Option<&str>, description: Option<&str>, privacy: Option<&str>) -> Value {
    let mut actions = Vec::new();
    if let Some(t) = title.filter(|t| !t.is_empty()) {
        actions.push(json!({ "action": "ACTION_SET_PLAYLIST_NAME", "playlistName": t }));
    }
    if let Some(d) = description.filter(|d| !d.is_empty()) {
        actions.push(json!({ "action": "ACTION_SET_PLAYLIST_DESCRIPTION", "playlistDescription": d }));
    }
    if let Some(p) = privacy.filter(|p| !p.is_empty()) {
        actions.push(json!({ "action": "ACTION_SET_PLAYLIST_PRIVACY", "playlistPrivacy": p }));
    }
    json!({ "playlistId": bare(id), "actions": actions })
}

fn delete_body(id: &str) -> Value {
    json!({ "playlistId": bare(id) })
}

static TAG: Lazy<Regex> = Lazy::new(|| Regex::new(r"<[^>]+>").expect("tag pattern"));

/// YouTube refuses HTML in a description, and a title with `<` or `>` crashes
/// the playlist on YouTube Music's side.
fn create_body(title: &str, description: &str, privacy: &str, video_ids: &[String]) -> Result<Value> {
    if title.contains('<') || title.contains('>') {
        bail!("A playlist title cannot contain < or >");
    }
    let mut body = json!({
        "title": title,
        "description": TAG.replace_all(description, ""),
        "privacyStatus": privacy,
    });
    if !video_ids.is_empty() {
        body["videoIds"] = json!(video_ids);
    }
    Ok(body)
}

fn rate_request(id: &str, rating: &str) -> Result<(&'static str, Value)> {
    let endpoint = match rating {
        "LIKE" => "like/like",
        "DISLIKE" => "like/dislike",
        "INDIFFERENT" => "like/removelike",
        other => bail!("Invalid rating: {other}"),
    };
    Ok((endpoint, json!({ "target": { "playlistId": id } })))
}

/// The `STATUS_SUCCEEDED` an edit answers with, or the failure as an error.
fn edit_status(response: &Value, fallback: &str) -> Result<String> {
    match response.get("status").and_then(Value::as_str) {
        Some(status) if status.contains("SUCCEEDED") => Ok(status.to_string()),
        Some(status) if !status.is_empty() => bail!("{status}"),
        _ => bail!("{fallback}"),
    }
}

/// The sidebar list paints from disk on launch, so a deleted or retitled row
/// would stay on screen until its refresh window passed.
fn forget_list(c: &Core) {
    c.store.drop(&LIBRARY_PLAYLISTS, "all");
}

fn forget_playlist(c: &Core, id: &str) {
    c.store.drop(&PLAYLIST, id);
    forget_list(c);
}

fn require_id(id: &str) -> Result<()> {
    if id.is_empty() {
        bail!("A playlist id is required");
    }
    Ok(())
}

pub async fn move_playlist_item(c: &Arc<Core>, id: &str, set_video_id: &str, before: Option<&str>) -> Result<Value> {
    require_id(id)?;
    if set_video_id.is_empty() {
        bail!("A setVideoId is required");
    }
    let before = before.filter(|b| !b.is_empty());
    let response = c.client.post_signed(EDIT, move_body(id, set_video_id, before)).await?;
    let status = edit_status(&response, "Could not reorder the playlist")?;
    reorder_cached(c, id, set_video_id, before);
    Ok(json!({ "status": status }))
}

fn reorder_cached(c: &Core, id: &str, set_video_id: &str, before: Option<&str>) {
    let Some(entry) = c.store.read(&PLAYLIST, id) else { return };
    let mut cached = (*entry.payload).clone();
    let Some(tracks) = cached.get_mut("tracks").and_then(Value::as_array_mut) else { return };
    let same = |t: &Value, s: &str| t.get("setVideoId").and_then(Value::as_str) == Some(s);
    let Some(from) = tracks.iter().position(|t| same(t, set_video_id)) else { return };
    let item = tracks.remove(from);
    let to = before.and_then(|b| tracks.iter().position(|t| same(t, b))).unwrap_or(tracks.len());
    tracks.insert(to, item);
    c.store.write(&PLAYLIST, id, &cached);
}

fn contains_all(tracks: Option<&Value>, video_ids: &[String]) -> bool {
    let present: HashSet<&str> = tracks
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|t| t.get("videoId").and_then(Value::as_str))
        .collect();
    video_ids.iter().all(|v| present.contains(v.as_str()))
}

/// Whether every id already sits in the playlist. A cached hit answers for
/// free; a cached miss is no answer, since the cache can hold only the pages
/// that loaded, so the whole list is read before deciding.
async fn playlist_contains(c: &Arc<Core>, id: &str, video_ids: &[String]) -> bool {
    if let Some(entry) = c.store.read(&PLAYLIST, id) {
        if contains_all(entry.payload.get("tracks"), video_ids) {
            return true;
        }
    }
    match read_whole(c, id).await {
        Ok(payload) => contains_all(payload.get("tracks"), video_ids),
        Err(e) => {
            log::warn!("Could not check whether {video_ids:?} is in {id}: {e:#}");
            false
        }
    }
}

pub async fn add_playlist_items(c: &Arc<Core>, id: &str, video_ids: Vec<String>, duplicates: bool) -> Result<Value> {
    require_id(id)?;
    let ids: Vec<String> = video_ids.into_iter().filter(|v| !v.is_empty()).collect();
    if ids.is_empty() {
        bail!("At least one video id is required");
    }
    let response = c.client.post_signed(EDIT, add_body(id, &ids, duplicates)).await?;
    let status = match edit_status(&response, "Could not add to the playlist") {
        Ok(status) => status,
        // YouTube rejects an add whose songs are already there. That is an
        // answer, not a failure: the picker offers "Add anyway".
        Err(_) if !duplicates && playlist_contains(c, id, &ids).await => {
            log::info!("Playlist {id} already has {ids:?}");
            return Ok(json!({ "status": "DUPLICATE", "setVideoIds": {}, "duplicate": true }));
        }
        Err(e) => return Err(e),
    };
    forget_playlist(c, id);
    stats::record(id, "add");
    let mut added = Map::new();
    for result in crate::yt::nav::arr(response.get("playlistEditResults")) {
        let Some(data) = result.get("playlistEditVideoAddedResultData") else { continue };
        if let (Some(video), Some(set)) = (data.get("videoId").and_then(Value::as_str), data.get("setVideoId").and_then(Value::as_str)) {
            added.insert(video.to_string(), json!(set));
        }
    }
    Ok(json!({ "status": status, "setVideoIds": added, "duplicate": false }))
}

async fn remove_rows(c: &Arc<Core>, id: &str, rows: &[(String, String)]) -> Result<String> {
    let response = c.client.post_signed(EDIT, remove_body(id, rows)).await?;
    let status = edit_status(&response, "Could not remove from the playlist")?;
    forget_playlist(c, id);
    Ok(status)
}

pub async fn remove_playlist_items(c: &Arc<Core>, id: &str, items: Value) -> Result<Value> {
    require_id(id)?;
    let rows: Vec<(String, String)> = crate::yt::nav::arr(Some(&items))
        .iter()
        .filter_map(|item| {
            let video = item.get("videoId")?.as_str()?;
            let set = item.get("setVideoId")?.as_str()?;
            Some((video.to_string(), set.to_string()))
        })
        .collect();
    if rows.is_empty() {
        bail!("Each item needs a videoId and a setVideoId");
    }
    Ok(json!({ "status": remove_rows(c, id, &rows).await? }))
}

/// One row per video id, so the picker's toggle never wipes out duplicate
/// copies the user meant to keep. Ids the caller has no `setVideoId` for are
/// looked up in the whole playlist, since the cache may hold only some pages.
pub async fn remove_playlist_videos(c: &Arc<Core>, id: &str, video_ids: Vec<String>, set_video_ids: Value) -> Result<Value> {
    require_id(id)?;
    let ids: Vec<String> = video_ids.into_iter().filter(|v| !v.is_empty()).collect();
    if ids.is_empty() {
        bail!("At least one video id is required");
    }
    let mut known: HashMap<String, String> = set_video_ids
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(video, set)| Some((video.clone(), set.as_str().filter(|s| !s.is_empty())?.to_string())))
        .collect();
    if ids.iter().any(|v| !known.contains_key(v)) {
        let tracks = read_whole(c, id).await.map(|mut p| p["tracks"].take()).unwrap_or(Value::Null);
        for video in ids.iter().filter(|v| !known.contains_key(*v)).cloned().collect::<Vec<_>>() {
            // The last copy is the one added most recently.
            let last = crate::yt::nav::arr(Some(&tracks))
                .iter()
                .filter(|t| t.get("videoId").and_then(Value::as_str) == Some(video.as_str()))
                .filter_map(|t| t.get("setVideoId").and_then(Value::as_str).filter(|s| !s.is_empty()))
                .next_back()
                .map(str::to_string);
            if let Some(set) = last {
                known.insert(video, set);
            }
        }
    }
    let rows: Vec<(String, String)> = ids.iter().filter_map(|v| Some((v.clone(), known.get(v)?.clone()))).collect();
    if rows.is_empty() {
        bail!("That song is not in the playlist");
    }
    let status = remove_rows(c, id, &rows).await?;
    Ok(json!({ "status": status, "removed": rows.len() }))
}

pub async fn edit_playlist(c: &Arc<Core>, id: &str, patch: Value) -> Result<Value> {
    require_id(id)?;
    let patch = match patch {
        Value::Null => Map::new(),
        Value::Object(map) => map,
        _ => bail!("The patch must be an object with title, description or privacy"),
    };
    let title = match patch.get("title") {
        None | Some(Value::Null) => None,
        Some(Value::String(t)) if !t.trim().is_empty() => Some(t.trim().to_string()),
        _ => bail!("The title cannot be empty"),
    };
    let description = match patch.get("description") {
        None | Some(Value::Null) => None,
        Some(Value::String(d)) => Some(d.clone()),
        _ => bail!("The description must be text"),
    };
    let privacy = match patch.get("privacy") {
        None | Some(Value::Null) => None,
        Some(p) => {
            let upper = p.as_str().unwrap_or("").to_uppercase();
            if !PRIVACY.contains(&upper.as_str()) {
                bail!("Privacy must be PUBLIC, PRIVATE or UNLISTED");
            }
            Some(upper)
        }
    };
    if title.is_none() && description.is_none() && privacy.is_none() {
        bail!("At least one of title, description or privacy is required");
    }
    let body = edit_body(id, title.as_deref(), description.as_deref(), privacy.as_deref());
    let response = c.client.post_signed(EDIT, body).await?;
    let status = edit_status(&response, "Could not update the playlist")?;
    forget_playlist(c, id);
    Ok(json!({ "status": status }))
}

pub async fn delete_playlist(c: &Arc<Core>, id: &str) -> Result<Value> {
    require_id(id)?;
    let response = c.client.post_signed("playlist/delete", delete_body(id)).await?;
    // A successful delete answers with no status at all; only a status that
    // does not say SUCCEEDED means the playlist is still there.
    if let Some(status) = response.get("status").and_then(Value::as_str) {
        if !status.contains("SUCCEEDED") {
            bail!("{}", if status.is_empty() { "Could not delete the playlist" } else { status });
        }
    }
    stats::forget(id);
    forget_playlist(c, id);
    Ok(json!({ "status": "SUCCEEDED" }))
}

pub async fn create_playlist(c: &Arc<Core>, title: &str, description: &str, privacy: &str, video_ids: Vec<String>) -> Result<Value> {
    let title = title.trim();
    if title.is_empty() {
        bail!("A title is required");
    }
    let privacy = privacy.to_uppercase();
    if !PRIVACY.contains(&privacy.as_str()) {
        bail!("Privacy must be PUBLIC, PRIVATE or UNLISTED");
    }
    let description = description.trim();
    let ids: Vec<String> = video_ids.into_iter().filter(|v| !v.is_empty()).collect();
    let response = c.client.post_signed("playlist/create", create_body(title, description, &privacy, &ids)?).await?;
    let Some(playlist_id) = response.get("playlistId").and_then(Value::as_str).filter(|p| !p.is_empty()) else {
        bail!("Could not create the playlist");
    };
    if ids.is_empty() {
        // Only an empty playlist can be described without reading it back,
        // and reading it back fails until YouTube has prepared it.
        c.store.write(&PLAYLIST, playlist_id, &created_header(playlist_id, title, description, &privacy));
    }
    forget_list(c);
    log::info!("Created playlist {playlist_id} ({} songs)", ids.len());
    Ok(json!({ "playlistId": playlist_id }))
}

fn created_header(id: &str, title: &str, description: &str, privacy: &str) -> Value {
    json!({
        "owned": true,
        "id": id,
        "privacy": privacy,
        "description": if description.is_empty() { Value::Null } else { json!(description) },
        "views": null,
        "duration": "",
        "trackCount": 0,
        "title": title,
        "thumbnails": [],
        "author": { "name": "", "id": null },
        "year": "",
        "durationSeconds": 0,
        "tracks": [],
        "nextToken": null,
        "dominantColor": null,
    })
}

pub async fn rate_playlist(c: &Arc<Core>, id: &str, rating: &str) -> Result<Value> {
    require_id(id)?;
    let (endpoint, body) = rate_request(id, rating)?;
    c.client.post_signed(endpoint, body).await?;
    forget_list(c);
    log::info!("Rated playlist {id} as {rating}");
    Ok(json!({ "status": "OK" }))
}

/// The add-to-playlist row: the user's own playlists ranked by recent adds
/// and plays. Read from the stored list, which the sidebar keeps warm; with
/// nothing recorded yet, the library's own order (most recently touched) holds.
pub fn recommended(c: &Arc<Core>, limit: i64) -> Value {
    let limit = limit.clamp(0, 8) as usize;
    let candidates: Vec<String> = c
        .store
        .read(&LIBRARY_PLAYLISTS, "all")
        .map(|entry| {
            crate::yt::nav::arr(entry.payload.get("playlists"))
                .iter()
                .filter(|p| p.get("owned").and_then(Value::as_bool) != Some(false))
                .filter_map(|p| p.get("playlistId").and_then(Value::as_str))
                .filter(|id| !id.is_empty() && *id != "LM")
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    if limit == 0 || candidates.is_empty() {
        return json!({ "playlistIds": [] });
    }
    let score = stats::scores();
    let mut scored: Vec<(f64, &String)> = candidates.iter().map(|id| (score(id), id)).filter(|(s, _)| *s > 0.0).collect();
    scored.sort_by(|a, b| b.0.total_cmp(&a.0));
    let ranked: Vec<&String> = if scored.is_empty() { candidates.iter().collect() } else { scored.into_iter().map(|(_, id)| id).collect() };
    json!({ "playlistIds": ranked.into_iter().take(limit).collect::<Vec<_>>() })
}

pub fn record_play(_c: &Arc<Core>, id: &str) -> Value {
    stats::record(id, "play");
    Value::Null
}

pub fn invalidate(c: &Arc<Core>, ids: Vec<String>) -> Value {
    let (invalidated, not_found): (Vec<String>, Vec<String>) = ids.into_iter().partition(|id| c.store.drop(&PLAYLIST, id));
    json!({ "invalidated": invalidated, "not_found": not_found })
}

#[cfg(test)]
mod tests {
    //! Each body is the one ytmusicapi 1.x builds for the same call, captured
    //! by replacing its `_send_request`, so nothing reached the account.
    use super::*;

    fn ids(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn move_matches_ytmusicapi() {
        assert_eq!(
            move_body("VLPLx", "A", Some("B")),
            json!({"playlistId": "PLx", "actions": [{"action": "ACTION_MOVE_VIDEO_BEFORE", "setVideoId": "A", "movedSetVideoIdSuccessor": "B"}]})
        );
        assert_eq!(
            move_body("PLx", "A", None),
            json!({"playlistId": "PLx", "actions": [{"action": "ACTION_MOVE_VIDEO_BEFORE", "setVideoId": "A"}]})
        );
    }

    #[test]
    fn add_matches_ytmusicapi() {
        assert_eq!(
            add_body("PLx", &ids(&["v1", "v2"]), false),
            json!({"playlistId": "PLx", "actions": [{"action": "ACTION_ADD_VIDEO", "addedVideoId": "v1"}, {"action": "ACTION_ADD_VIDEO", "addedVideoId": "v2"}]})
        );
        assert_eq!(
            add_body("PLx", &ids(&["v1"]), true),
            json!({"playlistId": "PLx", "actions": [{"action": "ACTION_ADD_VIDEO", "addedVideoId": "v1", "dedupeOption": "DEDUPE_OPTION_SKIP"}]})
        );
    }

    #[test]
    fn remove_matches_ytmusicapi() {
        let rows = vec![("v1".to_string(), "s1".to_string()), ("v2".to_string(), "s2".to_string())];
        assert_eq!(
            remove_body("PLx", &rows),
            json!({"playlistId": "PLx", "actions": [
                {"setVideoId": "s1", "removedVideoId": "v1", "action": "ACTION_REMOVE_VIDEO"},
                {"setVideoId": "s2", "removedVideoId": "v2", "action": "ACTION_REMOVE_VIDEO"}
            ]})
        );
    }

    #[test]
    fn edit_matches_ytmusicapi() {
        assert_eq!(
            edit_body("PLx", Some("T"), Some("D"), Some("UNLISTED")),
            json!({"playlistId": "PLx", "actions": [
                {"action": "ACTION_SET_PLAYLIST_NAME", "playlistName": "T"},
                {"action": "ACTION_SET_PLAYLIST_DESCRIPTION", "playlistDescription": "D"},
                {"action": "ACTION_SET_PLAYLIST_PRIVACY", "playlistPrivacy": "UNLISTED"}
            ]})
        );
        assert_eq!(
            edit_body("PLx", None, Some(""), Some("PUBLIC")),
            json!({"playlistId": "PLx", "actions": [{"action": "ACTION_SET_PLAYLIST_PRIVACY", "playlistPrivacy": "PUBLIC"}]})
        );
    }

    #[test]
    fn delete_matches_ytmusicapi() {
        assert_eq!(delete_body("VLPLx"), json!({"playlistId": "PLx"}));
    }

    #[test]
    fn create_matches_ytmusicapi() {
        assert_eq!(
            create_body("My list", "a <b>bold</b> note", "PRIVATE", &[]).unwrap(),
            json!({"title": "My list", "description": "a bold note", "privacyStatus": "PRIVATE"})
        );
        assert_eq!(
            create_body("My list", "", "PUBLIC", &ids(&["v1"])).unwrap(),
            json!({"title": "My list", "description": "", "privacyStatus": "PUBLIC", "videoIds": ["v1"]})
        );
        assert!(create_body("a <b>", "", "PRIVATE", &[]).is_err());
    }

    #[test]
    fn rate_matches_ytmusicapi() {
        let target = json!({"target": {"playlistId": "PLx"}});
        assert_eq!(rate_request("PLx", "LIKE").unwrap(), ("like/like", target.clone()));
        assert_eq!(rate_request("PLx", "INDIFFERENT").unwrap(), ("like/removelike", target.clone()));
        assert_eq!(rate_request("PLx", "DISLIKE").unwrap(), ("like/dislike", target));
        assert!(rate_request("PLx", "LOVE").is_err());
    }

    #[test]
    fn edit_status_reads_success_and_failure() {
        assert_eq!(edit_status(&json!({"status": "STATUS_SUCCEEDED"}), "x").unwrap(), "STATUS_SUCCEEDED");
        assert!(edit_status(&json!({"status": "STATUS_FAILED"}), "x").is_err());
        assert!(edit_status(&json!({"actions": []}), "x").is_err());
    }
}
