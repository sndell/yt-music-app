//! Parser for the library payloads: a port of ytmusicapi's
//! `parsers/library.py` plus the normalization `music_api.py` applied.

use crate::nav;
use crate::yt::nav::{self as n};
use crate::yt::parse::track::{parse_tracks, TrackOptions};
use anyhow::{bail, Result};
use serde_json::{json, Value};

/// The shelf (`musicShelfRenderer`) or grid (`gridRenderer`) holding a library
/// list. ytmusicapi's `get_library_contents`: the list sits directly in the
/// section list, inside an `itemSectionRenderer`, or, for an empty library,
/// under a later tab.
pub fn library_list<'v>(response: &'v Value, renderer: &str) -> Option<&'v Value> {
    let tabs = n::arr(nav!(response, "contents", "singleColumnBrowseResultsRenderer", "tabs"));
    let section_list = |tab: usize| nav!(tabs.get(tab)?, "tabRenderer", "content", "sectionListRenderer", "contents");
    match section_list(0) {
        Some(sections) => n::arr(Some(sections)).iter().find_map(|s| {
            s.get(renderer).or_else(|| nav!(s, "itemSectionRenderer", "contents", 0, renderer))
        }),
        None => {
            let tab = if tabs.len() < 3 { 1 } else { 2 };
            nav!(section_list(tab)?, 0, renderer)
        }
    }
}

/// The page a continuation answered with: the old `continuationContents`
/// wrapper or the newer append action.
pub fn continuation_page(response: &Value) -> Option<&Value> {
    if let Some(page) = response.get("continuationContents").and_then(Value::as_object).and_then(|m| m.values().next()) {
        return Some(page);
    }
    nav!(response, "onResponseReceivedActions", 0, "appendContinuationItemsAction")
}

/// The rows of a list or continuation page, whichever key carries them.
pub fn rows(node: &Value) -> &[Value] {
    n::arr(node.get("contents").or_else(|| node.get("items")).or_else(|| node.get("continuationItems")))
}

/// Tracks in the page's shape. `_album_track` wrote a missing artist or album
/// id as "", so the shared row parser's nulls are rewritten here.
pub fn songs(rows: &[Value]) -> Vec<Value> {
    let mut tracks = parse_tracks(rows, TrackOptions::default());
    for track in &mut tracks {
        if let Some(artists) = track.get_mut("artists").and_then(Value::as_array_mut) {
            for artist in artists {
                if artist.get("id").is_some_and(Value::is_null) {
                    artist["id"] = json!("");
                }
            }
        }
        if let Some(album) = track.get_mut("album").filter(|a| a.is_object()) {
            if album.get("id").is_some_and(Value::is_null) {
                album["id"] = json!("");
            }
        }
    }
    tracks
}

/// `parse_albums` over `musicTwoRowItemRenderer` grid cells.
pub fn albums(rows: &[Value]) -> Vec<Value> {
    rows.iter()
        .filter_map(|r| r.get("musicTwoRowItemRenderer"))
        .filter_map(|data| {
            let title_run = nav!(data, "title", "runs", 0)?;
            let browse_id = n::browse_id(title_run)?;
            let playlist_id = n::str_of(nav!(
                data, "menu", "menuRenderer", "items", 0, "menuNavigationItemRenderer", "navigationEndpoint", "watchPlaylistEndpoint", "playlistId"
            ))
            .or_else(|| {
                n::str_of(nav!(
                    data, "thumbnailOverlay", "musicItemThumbnailOverlayRenderer", "content", "musicPlayButtonRenderer",
                    "playNavigationEndpoint", "watchPlaylistEndpoint", "playlistId"
                ))
            });
            let subtitle = n::runs(data.get("subtitle"));
            let info = n::parse_song_runs(subtitle.get(2..).unwrap_or(&[]), false);
            let artists: Vec<Value> = info
                .artists
                .into_iter()
                .map(|a| json!({ "name": a["name"], "id": a["id"].as_str().unwrap_or("") }))
                .collect();
            Some(json!({
                "browseId": browse_id,
                "playlistId": playlist_id,
                "title": title_run.get("text").and_then(Value::as_str).unwrap_or(""),
                "type": subtitle.first().and_then(|r| r.get("text")).and_then(Value::as_str).unwrap_or(""),
                "thumbnails": n::thumbnails(data),
                "artists": artists,
                "year": info.year,
            }))
        })
        .collect()
}

/// `parse_artists` plus `get_library_artists`' normalization: the channel id
/// without the "MPLA" prefix, and the subtitle read as a song count.
pub fn artists(rows: &[Value]) -> Vec<Value> {
    rows.iter()
        .filter_map(|r| r.get("musicResponsiveListItemRenderer"))
        .filter_map(|data| {
            let browse_id = n::browse_id(data).filter(|id| !id.is_empty())?;
            let channel_id = if browse_id.starts_with("MPLAUC") { browse_id[4..].to_string() } else { browse_id };
            // For a library artist this subtitle is the number of the
            // artist's songs saved here ("25 songs"), not the channel's
            // subscribers, which only the artist page reports.
            let subtitle = n::flex_runs(data, 1).first().and_then(|r| r.get("text")).and_then(Value::as_str).unwrap_or("");
            let count = subtitle.split(' ').next().unwrap_or("").replace(',', "");
            let name = n::flex_runs(data, 0).first().and_then(|r| r.get("text")).and_then(Value::as_str).unwrap_or("");
            Some(json!({
                "browseId": channel_id,
                "name": name,
                "songCount": if !count.is_empty() && count.chars().all(|c| c.is_ascii_digit()) { count.parse::<i64>().unwrap_or(0) } else { 0 },
                "thumbnails": n::thumbnails(data),
            }))
        })
        .collect()
}

/// Every shelf of `FEmusic_history` ("Today", "Yesterday", ...), newest first.
pub fn history(response: &Value) -> Result<Vec<Value>> {
    let sections = n::arr(nav!(
        response, "contents", "singleColumnBrowseResultsRenderer", "tabs", 0, "tabRenderer", "content", "sectionListRenderer", "contents"
    ));
    let mut out = Vec::new();
    for section in sections {
        if let Some(shelf) = section.get("musicShelfRenderer") {
            out.extend(songs(n::arr(shelf.get("contents"))));
        } else if let Some(notice) = section.get("musicNotifierShelfRenderer") {
            // YouTube answers a paused or unavailable history with a notice.
            bail!("{}", n::text(notice.get("title")));
        }
    }
    Ok(out)
}
