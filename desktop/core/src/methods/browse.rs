//! Album and artist pages.
use crate::api::Core;
use crate::cache::{self, ALBUM, ARTIST};
use crate::methods::session;
use crate::yt::nav as n;
use crate::yt::parse::{album, artist};
use anyhow::{anyhow, bail, Result};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;

const AUDIO_PLAYLIST_PREFIX: &str = "OLAK5uy_";

pub async fn get_album(c: &Arc<Core>, browse_id: &str, force: bool) -> Result<Value> {
    let browse_id = browse_id.trim();
    if browse_id.is_empty() {
        bail!("Album browse id is required");
    }
    if !browse_id.starts_with(AUDIO_PLAYLIST_PREFIX) {
        return c.cached(&ALBUM, browse_id, force, || fetch_album(c, browse_id.to_string())).await;
    }
    // An audio playlist id is an alias: the album is stored under its browse
    // id, and under the alias too so the next open skips the resolve.
    if !force {
        if let Some(entry) = c.store.read(&ALBUM, browse_id) {
            return Ok(cache::annotate(&entry.payload, true, cache::is_stale(&ALBUM, &entry)));
        }
    }
    session::require(c).await?;
    let resolved = resolve_album_id(c, browse_id).await?;
    log::info!("Resolved album {browse_id} to {resolved}");
    let payload = c.cached(&ALBUM, &resolved, force, || fetch_album(c, resolved.clone())).await?;
    c.store.write(&ALBUM, browse_id, &payload);
    Ok(payload)
}

/// The `MPREb_` page behind an album's audio playlist. The playlist's own
/// browse page links its album from the header.
async fn resolve_album_id(c: &Arc<Core>, playlist_id: &str) -> Result<String> {
    let response = c.client.browse(&format!("VL{playlist_id}"), None).await?;
    let mut ids = Vec::new();
    n::find_all(&response, "browseId", &mut ids);
    ids.into_iter()
        .filter_map(Value::as_str)
        .find(|id| id.starts_with("MPRE"))
        .map(str::to_string)
        .ok_or_else(|| anyhow!("Could not find the album for {playlist_id}"))
}

async fn fetch_album(c: &Arc<Core>, browse_id: String) -> Result<Value> {
    session::require(c).await?;
    let response = c.client.browse(&browse_id, None).await?;
    let mut payload = album::parse_album(&response, &browse_id).ok_or_else(|| anyhow!("YouTube Music returned no album for {browse_id}"))?;
    payload["dominantColor"] = json!(crate::color::dominant_color(c, &payload["thumbnails"]).await);
    log::info!(
        "Album '{}' fetched ({} tracks)",
        payload["title"].as_str().unwrap_or(""),
        payload["tracks"].as_array().map_or(0, Vec::len)
    );
    Ok(payload)
}

pub async fn get_artist(c: &Arc<Core>, channel_id: &str, force: bool) -> Result<Value> {
    let channel_id = channel_id.trim();
    let channel_id = channel_id.strip_prefix("MPLA").unwrap_or(channel_id);
    if channel_id.is_empty() {
        bail!("Artist channel id is required");
    }
    c.cached(&ARTIST, channel_id, force, || async {
        session::require(c).await?;
        let response = c.client.browse(channel_id, None).await?;
        let mut payload = artist::parse_artist(&response, channel_id).ok_or_else(|| anyhow!("YouTube Music returned no artist for {channel_id}"))?;
        let (color, durations) = tokio::join!(
            crate::color::dominant_color(c, &payload["thumbnails"]),
            missing_durations(c, &payload["songs"]),
        );
        payload["dominantColor"] = json!(color);
        fill_durations(&mut payload["songs"], &durations);
        log::info!("Artist '{}' fetched", payload["name"].as_str().unwrap_or(""));
        Ok(payload)
    })
    .await
}

/// The artist song shelf lists title and album only. The durations are on the
/// "Top songs" playlist the shelf links to, whose first rows are the shelf.
async fn missing_durations(c: &Arc<Core>, songs: &Value) -> HashMap<String, (String, i64)> {
    let items = n::arr(songs.get("items"));
    let missing = items.iter().any(|i| i["videoId"].as_str().is_some_and(|v| !v.is_empty()) && i["duration"].as_str().is_none_or(str::is_empty));
    let Some(browse_id) = songs.get("browseId").and_then(Value::as_str).filter(|_| missing) else { return HashMap::new() };
    match c.client.browse(browse_id, None).await {
        Ok(response) => artist::playlist_durations(&response).into_iter().map(|(id, d, s)| (id, (d, s))).collect(),
        Err(e) => {
            log::warn!("Failed to fetch top song durations for {browse_id}: {e:#}");
            HashMap::new()
        }
    }
}

fn fill_durations(songs: &mut Value, durations: &HashMap<String, (String, i64)>) {
    let Some(items) = songs.get_mut("items").and_then(Value::as_array_mut) else { return };
    for item in items {
        if item["duration"].as_str().is_some_and(|d| !d.is_empty()) {
            continue;
        }
        let Some((duration, seconds)) = item["videoId"].as_str().and_then(|id| durations.get(id)) else { continue };
        item["duration"] = json!(duration);
        item["durationSeconds"] = json!(seconds);
    }
}

/// Every release behind an artist shelf's "More". `channel_id` and `params`
/// are the shelf's own browse id and params, not the artist's channel.
pub async fn get_artist_albums(c: &Arc<Core>, channel_id: &str, params: &str) -> Result<Value> {
    if channel_id.is_empty() || params.is_empty() {
        bail!("Artist albums need a shelf browse id and params");
    }
    session::require(c).await?;
    let response = c.client.browse(channel_id, Some(params)).await?;
    let (mut items, mut token) = artist::parse_release_grid(&response);
    while let Some(next) = token.take() {
        let page = c.client.browse_continuation(&next).await?;
        let (more, after) = artist::parse_release_continuation(&page);
        if more.is_empty() {
            break;
        }
        items.extend(more);
        token = after;
    }
    log::info!("Artist albums fetched ({} items)", items.len());
    Ok(Value::Array(items))
}
