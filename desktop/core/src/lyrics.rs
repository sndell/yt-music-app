//! Lyrics, plain and timed.
//!
//! Lyrics are read from an `MPLYt…` browse id, which only the watch-next
//! response carries; a queue track has none of its own. Timed lines come from
//! YouTube Music's Android client, which answers HTTP 400 to a request that
//! carries the web cookie and its SAPISIDHASH, so that read goes out unsigned.

use crate::api::Core;
use crate::cache::LYRICS;
use crate::nav;
use anyhow::{bail, Result};
use serde_json::{json, Value};
use std::sync::Arc;

const MUSIC_HOST: &str = "https://music.youtube.com";

pub fn empty() -> Value {
    json!({ "lyrics": null, "source": null, "hasTimestamps": false, "lines": [] })
}

pub async fn get_lyrics(c: &Arc<Core>, video_id: &str) -> Result<Value> {
    let ident = video_id.trim();
    if ident.is_empty() {
        bail!("video id is required");
    }
    // A failed lookup returns an error and so stays uncached; a song YouTube
    // answered for with no lyrics is cached like any other answer.
    c.cached(&LYRICS, ident, false, || async move {
        let browse_id = if ident.starts_with("MPLYt") { Some(ident.to_string()) } else { browse_id(c, ident).await? };
        let payload = match browse_id {
            Some(id) => read(c, &id).await?,
            None => empty(),
        };
        log::info!(
            "Lyrics for {ident}: {}",
            if payload["hasTimestamps"] == true { "timed" } else if payload["lyrics"].is_string() { "text" } else { "none" }
        );
        Ok(payload)
    })
    .await
}

async fn browse_id(c: &Arc<Core>, video_id: &str) -> Result<Option<String>> {
    let response = c.client.post("next", json!({ "videoId": video_id, "isAudioOnly": true })).await?;
    let tabs = nav!(&response, "contents", "singleColumnMusicWatchNextResultsRenderer", "tabbedRenderer", "watchNextTabbedResultsRenderer", "tabs");
    // The lyrics tab is the second one, but a song without lyrics keeps the
    // tab and marks it `unselectable`, so match the page type, not the index.
    Ok(crate::yt::nav::arr(tabs)
        .iter()
        .filter_map(|tab| tab.get("tabRenderer"))
        .filter(|tab| tab.get("unselectable").is_none())
        .filter_map(|tab| nav!(tab, "endpoint", "browseEndpoint"))
        .find(|endpoint| {
            crate::nav_str!(endpoint, "browseEndpointContextSupportedConfigs", "browseEndpointContextMusicConfig", "pageType")
                == Some("MUSIC_PAGE_TYPE_TRACK_LYRICS")
        })
        .and_then(|endpoint| endpoint.get("browseId")?.as_str())
        .filter(|id| !id.is_empty())
        .map(str::to_string))
}

async fn read(c: &Arc<Core>, browse_id: &str) -> Result<Value> {
    // Both reads leave at once: the timed one is a separate round trip on
    // another client, and waiting for the plain text first doubled the time.
    let (plain, timed) = tokio::join!(c.client.post("browse", json!({ "browseId": browse_id })), timed(c, browse_id));
    let mut payload = plain_lyrics(&*plain?);
    if payload["lyrics"].is_string() {
        if let Some(timed) = timed {
            if payload["source"].is_null() {
                payload["source"] = timed["source"].clone();
            }
            payload["hasTimestamps"] = json!(true);
            payload["lines"] = timed["lines"].clone();
        }
    }
    Ok(payload)
}

fn plain_lyrics(response: &Value) -> Value {
    let mut payload = empty();
    let Some(shelf) = nav!(response, "contents", "sectionListRenderer", "contents", 0, "musicDescriptionShelfRenderer") else {
        return payload;
    };
    let text = crate::yt::nav::text(shelf.get("description"));
    if !text.trim().is_empty() {
        payload["lyrics"] = json!(text);
    }
    // ytmusicapi looks for the attribution beside the description and never
    // finds it; YouTube puts it in the footer.
    let source = crate::yt::nav::text(shelf.get("footer"));
    if !source.trim().is_empty() {
        payload["source"] = json!(source);
    }
    payload
}

/// The timed lines, or `None` when the song has no timings or the read failed.
async fn timed(c: &Arc<Core>, browse_id: &str) -> Option<Value> {
    let client = json!({ "clientName": "ANDROID_MUSIC", "clientVersion": "7.21.50", "hl": c.client.language });
    let headers = [("origin", MUSIC_HOST.to_string()), ("x-origin", MUSIC_HOST.to_string())];
    let response = match c.client.post_as(MUSIC_HOST, "browse", client, json!({ "browseId": browse_id }), &headers).await {
        Ok(response) => response,
        Err(e) => {
            log::warn!("Timed lyrics read failed for {browse_id}: {e:#}");
            return None;
        }
    };
    timed_lyrics(&response)
}

fn timed_lyrics(response: &Value) -> Option<Value> {
    let data = nav!(response, "contents", "elementRenderer", "newElement", "type", "componentType", "model", "timedLyricsModel", "lyricsData")?;
    let raw = data.get("timedLyricsData")?.as_array()?;
    // ytmusicapi treats a list where any line lacks a cue range as untimed.
    let mut lines = Vec::with_capacity(raw.len());
    for line in raw {
        let cue = line.get("cueRange")?;
        let ms = |key: &str| -> i64 {
            match cue.get(key) {
                Some(Value::String(s)) => s.parse().unwrap_or(0),
                Some(v) => v.as_f64().map(|f| f as i64).unwrap_or(0),
                None => 0,
            }
        };
        let Some(text) = line.get("lyricLine").and_then(Value::as_str) else { continue };
        lines.push(json!({ "text": text, "startMs": ms("startTimeMilliseconds"), "endMs": ms("endTimeMilliseconds") }));
    }
    if lines.is_empty() {
        return None;
    }
    let source = data.get("sourceMessage").and_then(Value::as_str).filter(|s| !s.trim().is_empty());
    Some(json!({ "source": source, "lines": lines }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timed_lines_need_every_cue() {
        let response = |second: Value| {
            json!({ "contents": { "elementRenderer": { "newElement": { "type": { "componentType": { "model": { "timedLyricsModel": { "lyricsData": {
                "sourceMessage": "Source: LyricFind",
                "timedLyricsData": [
                    { "lyricLine": "one", "cueRange": { "startTimeMilliseconds": "10", "endTimeMilliseconds": "20", "metadata": { "id": "1" } } },
                    second,
                ]
            } } } } } } } } })
        };
        let timed = timed_lyrics(&response(json!({ "lyricLine": "two", "cueRange": { "startTimeMilliseconds": "20", "endTimeMilliseconds": "30" } }))).unwrap();
        assert_eq!(timed["lines"][1], json!({ "text": "two", "startMs": 20, "endMs": 30 }));
        assert!(timed_lyrics(&response(json!({ "lyricLine": "two" }))).is_none());
    }
}
