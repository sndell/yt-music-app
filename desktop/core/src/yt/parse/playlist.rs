//! Playlist pages: the library list, a playlist's header and first page, and
//! the continuation pages after it. A port of ytmusicapi's `get_playlist`,
//! `parse_playlist_header_meta` and `get_library_playlists`, plus what it drops:
//! the add time of every row and the token for the next page.

use crate::{nav, nav_str};
use crate::yt::nav as n;
use crate::yt::parse::track::{parse_tracks, view_count, TrackOptions};
use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};

static COUNT: Lazy<Regex> = Lazy::new(|| Regex::new(r"\d+ ").expect("count pattern"));

/// One page of the library's playlist grid and the token after it. The first
/// page and its continuations use different wrappers.
pub fn library_page(response: &Value) -> (Vec<Value>, Option<String>) {
    let grid = n::find_first(response, "gridRenderer").or_else(|| nav!(response, "continuationContents", "gridContinuation"));
    let Some(grid) = grid else { return (Vec::new(), None) };
    let playlists = n::arr(grid.get("items"))
        .iter()
        .filter_map(|item| item.get("musicTwoRowItemRenderer"))
        .filter_map(library_playlist)
        .collect();
    let token = n::str_of(nav!(grid, "continuations", 0, "nextContinuationData", "continuation"));
    (playlists, token)
}

/// ytmusicapi's `parse_playlist`. The grid opens with a "New playlist" tile,
/// which links to a create dialog rather than a browse id, so it drops out here.
fn library_playlist(data: &Value) -> Option<Value> {
    let title_run = nav!(data, "title", "runs", 0)?;
    let browse = n::browse_id(title_run)?;
    let id = browse.strip_prefix("VL").unwrap_or(&browse).to_string();
    let owned = n::arr(nav!(data, "menu", "menuRenderer", "items")).iter().any(|item| {
        nav_str!(item, "menuNavigationItemRenderer", "navigationEndpoint", "playlistEditorEndpoint", "playlistId") == Some(id.as_str())
    });
    let mut playlist = json!({
        "title": title_run.get("text").and_then(Value::as_str),
        "playlistId": id,
        "thumbnails": n::thumbnails(data),
        "owned": owned,
    });
    let runs = n::runs(data.get("subtitle"));
    if !runs.is_empty() {
        playlist["description"] = json!(n::text(data.get("subtitle")));
        let second = nav_str!(data, "subtitle", "runs", 2, "text").unwrap_or("");
        if runs.len() == 3 && COUNT.is_match(second) {
            playlist["count"] = json!(second.split(' ').next());
            playlist["author"] = json!(n::artists_from_runs(&runs[..1]));
        }
    }
    Some(playlist)
}

/// The header fields of a playlist page, or None for the stub YouTube serves
/// while a freshly created playlist is still being prepared (no header section).
pub struct Header {
    pub payload: Value,
    pub collaborative: bool,
    /// The header's own song count. None for a generated mix that never ends.
    pub track_count: Option<i64>,
}

pub fn header(response: &Value, requested_id: &str) -> Option<Header> {
    let data = nav!(response, "contents", "twoColumnBrowseResultsRenderer", "tabs", 0, "tabRenderer", "content", "sectionListRenderer", "contents", 0)?;
    let editable = data.get("musicEditablePlaylistDetailHeaderRenderer");
    let owned = editable.is_some();
    let (header, id, privacy) = match editable {
        Some(edit) => (
            nav!(edit, "header", "musicResponsiveHeaderRenderer")?,
            n::str_of(edit.get("playlistId")),
            nav_str!(edit, "editHeader", "musicPlaylistEditHeaderRenderer", "privacy").unwrap_or("PRIVATE").to_string(),
        ),
        None => {
            let header = data.get("musicResponsiveHeaderRenderer")?;
            let id = n::str_of(nav!(header, "buttons", 1, "musicPlayButtonRenderer", "playNavigationEndpoint", "watchEndpoint", "playlistId"));
            (header, id, "PUBLIC".to_string())
        }
    };
    // ytmusicapi leaves the id None when the play button is not where it looks
    // (a mix puts a shuffle toggle there); the page addresses it by the id it asked for.
    let id = id.unwrap_or_else(|| requested_id.strip_prefix("VL").unwrap_or(requested_id).to_string());
    let description = nav!(header, "description", "musicDescriptionShelfRenderer", "description").map(|d| n::text(Some(d)));

    let mut collaborative = false;
    let mut author = json!({ "name": "", "id": null });
    let mut collaborators = Value::Null;
    if let Some(stack) = nav!(header, "facepile", "avatarStackViewModel") {
        let context = nav!(stack, "rendererContext");
        let command = context.and_then(|c| nav!(c, "commandContext", "onTap", "innertubeCommand"));
        let tag = command.and_then(|c| nav_str!(c, "showEngagementPanelEndpoint", "identifier", "tag"));
        if tag == Some("PAplaylist_collaborate") {
            collaborative = true;
            collaborators = json!({
                "text": context.and_then(|c| nav_str!(c, "accessibilityContext", "label")),
                "avatars": n::arr(stack.get("avatars")).iter().filter_map(|a| nav!(a, "avatarViewModel", "image", "sources", 0)).collect::<Vec<_>>(),
            });
            author = json!({ "name": n::text(stack.get("text")), "id": null });
        } else {
            author = json!({
                "name": n::text(stack.get("text")),
                "id": command.and_then(|c| nav_str!(c, "browseEndpoint", "browseId")),
            });
        }
    }

    // "26K views • 1,759 tracks • 3 days", "105 songs • 6+ hours" or "3,397 songs".
    let second = n::runs(header.get("secondSubtitle"));
    let run_text = |i: usize| second.get(i).and_then(|r| r.get("text")).and_then(Value::as_str);
    let has_views = if second.len() > 3 { 2 } else { 0 };
    let views = if has_views > 0 { run_text(0).and_then(view_count) } else { None };
    let duration = if second.len() > 1 { run_text(has_views + 2).unwrap_or("").to_string() } else { String::new() };
    let track_count = run_text(has_views).and_then(|t| {
        let digits: String = t.chars().filter(char::is_ascii_digit).collect();
        digits.parse::<i64>().ok()
    });

    // The subtitle reads "Playlist • Public • 2026" when owned, "Playlist • 2026" otherwise.
    let subtitle = n::runs(header.get("subtitle"));
    let skip = if owned { 4 } else { 2 };
    let year = n::parse_song_runs(subtitle.get(skip..).unwrap_or(&[]), false).year.unwrap_or_default();

    let mut payload = json!({
        "owned": owned,
        "id": id,
        "privacy": privacy,
        "description": description,
        "views": views,
        "duration": duration,
        "trackCount": track_count,
        "title": n::text(header.get("title")),
        "thumbnails": n::thumbnails(header),
        "author": author,
        "year": year,
    });
    if collaborative {
        payload["collaborators"] = collaborators;
    }
    Some(Header { payload, collaborative, track_count })
}

/// The first page of rows on a playlist page and the token for the next one.
pub fn first_page(response: &Value, collaborative: bool) -> (Vec<Value>, Option<String>) {
    let shelf = nav!(response, "contents", "twoColumnBrowseResultsRenderer", "secondaryContents", "sectionListRenderer", "contents", 0, "musicPlaylistShelfRenderer")
        .or_else(|| n::find_first(response, "musicPlaylistShelfRenderer"));
    let items = n::arr(shelf.and_then(|s| s.get("contents")));
    rows(response, items, collaborative)
}

/// One continuation page of rows and the token after it.
pub fn continuation_page(response: &Value, collaborative: bool) -> (Vec<Value>, Option<String>) {
    let items = n::arr(nav!(response, "onResponseReceivedActions", 0, "appendContinuationItemsAction", "continuationItems"));
    rows(response, items, collaborative)
}

fn rows(response: &Value, items: &[Value], collaborative: bool) -> (Vec<Value>, Option<String>) {
    if items.is_empty() {
        return (Vec::new(), None);
    }
    let mut tracks = parse_tracks(items, TrackOptions { album: false, collaborative });
    apply_added_dates(&mut tracks, response);
    (tracks, next_token(items))
}

/// ytmusicapi's `get_continuation_token`: the trailing continuation item,
/// whose command may sit inside a `commandExecutorCommand` list.
fn next_token(items: &[Value]) -> Option<String> {
    let last = items.last()?.get("continuationItemRenderer")?;
    let endpoint = last.get("continuationEndpoint")?;
    if let Some(token) = nav_str!(endpoint, "continuationCommand", "token") {
        return Some(token.to_string());
    }
    n::arr(nav!(endpoint, "commandExecutorCommand", "commands"))
        .iter()
        .find(|c| nav_str!(c, "continuationCommand", "request") == Some("CONTINUATION_REQUEST_TYPE_BROWSE"))
        .and_then(|c| n::str_of(nav!(c, "continuationCommand", "token")))
}

/// Stamp `addedAt` from `playlistItemData.voteSortValue`, which ytmusicapi
/// drops. An owned playlist matches by `setVideoId`; anyone else's comes back
/// with no add time or a different set id, so the rest match by video id in
/// page order.
fn apply_added_dates(tracks: &mut [Value], response: &Value) {
    let mut found = Vec::new();
    n::find_all(response, "playlistItemData", &mut found);
    let mut by_set: HashMap<&str, i64> = HashMap::new();
    let mut by_video: HashMap<&str, VecDeque<i64>> = HashMap::new();
    for item in found {
        let Some(value) = item.get("voteSortValue").and_then(Value::as_i64).filter(|v| *v > 0) else { continue };
        if let Some(set) = item.get("playlistSetVideoId").and_then(Value::as_str).filter(|s| !s.is_empty()) {
            by_set.insert(set, value);
        }
        if let Some(video) = item.get("videoId").and_then(Value::as_str).filter(|s| !s.is_empty()) {
            by_video.entry(video).or_default().push_back(value);
        }
    }
    if by_set.is_empty() && by_video.is_empty() {
        return;
    }
    for track in tracks.iter_mut() {
        let set = track.get("setVideoId").and_then(Value::as_str).filter(|s| !s.is_empty());
        let mut value = set.and_then(|s| by_set.get(s).copied());
        if value.is_none() {
            let video = track.get("videoId").and_then(Value::as_str).unwrap_or("");
            value = by_video.get_mut(video).and_then(|q| q.pop_front());
        }
        if let Some(v) = value {
            track["addedAt"] = json!(v);
        }
    }
}
