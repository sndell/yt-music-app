//! Parser for the home payloads, and the carousel item parsers the other
//! discovery pages share.
//!
//! The item parsers port ytmusicapi's (`parse_mixed_content`, `parse_song`,
//! `parse_album`, `parse_playlist`, ...) into its own intermediate shape, and
//! `home_item` then maps that shape to the card the UI renders, the way the
//! Python app's `_home_item` did. Keeping the two steps apart is what lets
//! Explore, Related and the mood pages reuse one card mapping.

use crate::nav;
use crate::nav_str;
use crate::yt::nav::{arr, artists_from_runs, browse_id, flex_column, is_explicit, parse_song_runs, str_of, thumbnails};
use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::{json, Map, Value};

const SONG_VIDEO_TYPE: &str = "MUSIC_VIDEO_TYPE_ATV";
const KNOWN_VIDEO_TYPES: [&str; 3] = [SONG_VIDEO_TYPE, "MUSIC_VIDEO_TYPE_OMV", "MUSIC_VIDEO_TYPE_UGC"];

/// The section list under the single browse tab.
pub fn section_list(response: &Value) -> Option<&Value> {
    nav!(response, "contents", "singleColumnBrowseResultsRenderer", "tabs", 0, "tabRenderer", "content", "sectionListRenderer")
}

fn title_text(data: &Value) -> Option<String> {
    str_of(nav!(data, "title", "runs", 0, "text"))
}

fn title_browse_id(data: &Value) -> Option<String> {
    nav!(data, "title", "runs", 0).and_then(browse_id)
}

fn put(map: &mut Map<String, Value>, key: &str, value: Option<String>) {
    if let Some(value) = value {
        map.insert(key.into(), Value::String(value));
    }
}

fn song_runs_into(map: &mut Map<String, Value>, runs: &[Value]) {
    let parsed = parse_song_runs(runs, true);
    map.insert("artists".into(), Value::Array(parsed.artists));
    if let Some(album) = parsed.album {
        map.insert("album".into(), album);
    }
    put(map, "views", parsed.views);
}

/// A `musicTwoRowItemRenderer`, keyed by the page its title opens.
pub fn two_row(data: &Value) -> Option<Value> {
    let page = nav_str!(
        data, "title", "runs", 0, "navigationEndpoint", "browseEndpoint",
        "browseEndpointContextSupportedConfigs", "browseEndpointContextMusicConfig", "pageType"
    );
    match page {
        None => {
            if let Some(playlist_id) = nav_str!(data, "navigationEndpoint", "watchPlaylistEndpoint", "playlistId") {
                return Some(json!({ "title": title_text(data), "playlistId": playlist_id, "thumbnails": thumbnails(data) }));
            }
            nav_str!(data, "navigationEndpoint", "watchEndpoint", "videoId")?;
            Some(song(data))
        }
        Some("MUSIC_PAGE_TYPE_ALBUM") | Some("MUSIC_PAGE_TYPE_AUDIOBOOK") => Some(album(data)),
        Some("MUSIC_PAGE_TYPE_ARTIST") | Some("MUSIC_PAGE_TYPE_USER_CHANNEL") => Some(related_artist(data)),
        Some("MUSIC_PAGE_TYPE_PLAYLIST") => playlist(data),
        // Podcast shows and anything newer have no page in this app.
        _ => None,
    }
}

/// ytmusicapi's `parse_song`. It reads no video type, so `home_item` falls
/// back to the art's shape to spot a video.
fn song(data: &Value) -> Value {
    let mut map = Map::new();
    put(&mut map, "title", title_text(data));
    put(&mut map, "videoId", str_of(nav!(data, "navigationEndpoint", "watchEndpoint", "videoId")));
    put(&mut map, "playlistId", str_of(nav!(data, "navigationEndpoint", "watchEndpoint", "playlistId")));
    map.insert("thumbnails".into(), thumbnails(data));
    song_runs_into(&mut map, arr(nav!(data, "subtitle", "runs")));
    Value::Object(map)
}

pub fn album(data: &Value) -> Value {
    let runs = arr(nav!(data, "subtitle", "runs"));
    let artists: Vec<Value> = runs
        .iter()
        .filter(|run| run.get("navigationEndpoint").is_some())
        .map(|run| json!({ "name": run.get("text").cloned().unwrap_or(Value::Null), "id": browse_id(run) }))
        .collect();
    let play = nav!(data, "thumbnailOverlay", "musicItemThumbnailOverlayRenderer", "content", "musicPlayButtonRenderer", "playNavigationEndpoint");
    let audio_playlist_id = play.and_then(|p| {
        str_of(nav!(p, "watchPlaylistEndpoint", "playlistId")).or_else(|| str_of(nav!(p, "watchEndpoint", "playlistId")))
    });
    let mut map = Map::new();
    put(&mut map, "title", title_text(data));
    map.insert("artists".into(), Value::Array(artists));
    put(&mut map, "browseId", title_browse_id(data));
    put(&mut map, "audioPlaylistId", audio_playlist_id);
    map.insert("thumbnails".into(), thumbnails(data));
    map.insert("isExplicit".into(), Value::Bool(is_explicit(data)));
    if let Some(first) = runs.first().and_then(|r| r.get("text")).and_then(Value::as_str) {
        if first.chars().all(|c| c.is_ascii_digit()) {
            map.insert("year".into(), json!(first));
        } else {
            map.insert("type".into(), json!(first));
        }
    }
    Value::Object(map)
}

fn related_artist(data: &Value) -> Value {
    let subscribers = nav_str!(data, "subtitle", "runs", 0, "text").and_then(|s| s.split(' ').next()).map(str::to_string);
    json!({
        "title": title_text(data),
        "browseId": title_browse_id(data),
        "subscribers": subscribers,
        "thumbnails": thumbnails(data),
    })
}

static COUNT: Lazy<Regex> = Lazy::new(|| Regex::new(r"\d+ ").expect("static regex"));

/// ytmusicapi's `parse_playlist`; None when the title opens no playlist.
pub fn playlist(data: &Value) -> Option<Value> {
    let id = title_browse_id(data)?;
    let playlist_id = id.get(2..)?.to_string();
    let owned = arr(nav!(data, "menu", "menuRenderer", "items")).iter().any(|item| {
        nav_str!(item, "menuNavigationItemRenderer", "navigationEndpoint", "playlistEditorEndpoint", "playlistId") == Some(&playlist_id)
    });
    let mut map = Map::new();
    put(&mut map, "title", title_text(data));
    map.insert("playlistId".into(), json!(playlist_id));
    map.insert("thumbnails".into(), thumbnails(data));
    map.insert("owned".into(), Value::Bool(owned));
    if let Some(runs) = nav!(data, "subtitle", "runs").and_then(Value::as_array) {
        let description: String = runs.iter().filter_map(|r| r.get("text").and_then(Value::as_str)).collect();
        map.insert("description".into(), json!(description));
        let second = runs.get(2).and_then(|r| r.get("text")).and_then(Value::as_str).unwrap_or("");
        if runs.len() == 3 && COUNT.is_match(second) {
            map.insert("count".into(), json!(second.split(' ').next().unwrap_or("")));
            map.insert("author".into(), Value::Array(artists_from_runs(&runs[..1])));
        }
    }
    Some(Value::Object(map))
}

/// ytmusicapi's `parse_song_flat`, for a `musicResponsiveListItemRenderer`.
pub fn song_flat(data: &Value) -> Option<Value> {
    let first = flex_column(data, 0)?;
    let play = nav!(data, "overlay", "musicItemThumbnailOverlayRenderer", "content", "musicPlayButtonRenderer", "playNavigationEndpoint");
    let video_id = str_of(nav!(first, "text", "runs", 0, "navigationEndpoint", "watchEndpoint", "videoId"))
        .or_else(|| play.and_then(|p| str_of(nav!(p, "watchEndpoint", "videoId"))));
    let video_type = play.and_then(|p| {
        str_of(nav!(p, "watchEndpoint", "watchEndpointMusicSupportedConfigs", "watchEndpointMusicConfig", "musicVideoType"))
    });
    let mut map = Map::new();
    put(&mut map, "title", str_of(nav!(first, "text", "runs", 0, "text")));
    put(&mut map, "videoId", video_id);
    put(&mut map, "videoType", video_type);
    put(&mut map, "playlistId", play.and_then(|p| str_of(nav!(p, "watchEndpoint", "playlistId"))));
    map.insert("thumbnails".into(), thumbnails(data));
    map.insert("isExplicit".into(), Value::Bool(is_explicit(data)));
    let byline = flex_column(data, 1).map(|c| arr(nav!(c, "text", "runs"))).unwrap_or(&[]);
    song_runs_into(&mut map, byline);
    if let Some(run) = flex_column(data, 2).and_then(|c| nav!(c, "text", "runs", 0)) {
        if run.get("navigationEndpoint").is_some() {
            map.insert("album".into(), json!({ "name": run.get("text"), "id": browse_id(run) }));
        }
    }
    Some(Value::Object(map))
}

/// ytmusicapi's `parse_episode`, for a `musicMultiRowListItemRenderer`.
fn episode(data: &Value) -> Value {
    let mut map = Map::new();
    put(&mut map, "title", title_text(data));
    put(&mut map, "videoId", str_of(nav!(data, "onTap", "watchEndpoint", "videoId")));
    put(&mut map, "browseId", title_browse_id(data));
    put(
        &mut map,
        "videoType",
        str_of(nav!(data, "onTap", "watchEndpoint", "watchEndpointMusicSupportedConfigs", "watchEndpointMusicConfig", "musicVideoType")),
    );
    map.insert("thumbnails".into(), thumbnails(data));
    Value::Object(map)
}

/// ytmusicapi's `parse_mixed_content`: one `{title, contents}` per shelf, where
/// `contents` is the parsed items, or a string for a description shelf.
pub fn mixed_content(rows: &[Value]) -> Vec<Value> {
    let mut out = Vec::new();
    for row in rows {
        if let Some(shelf) = row.get("musicDescriptionShelfRenderer") {
            out.push(json!({
                "title": nav!(shelf, "header", "runs", 0, "text"),
                "contents": nav!(shelf, "description", "runs", 0, "text"),
            }));
            continue;
        }
        let Some(results) = row.as_object().and_then(|m| m.values().next()) else { continue };
        let Some(contents) = results.get("contents").and_then(Value::as_array) else { continue };
        let header = nav!(results, "header", "musicCarouselShelfBasicHeaderRenderer");
        // Some carousels carry only a strapline ("MORE FROM") for a title.
        let title = header.and_then(|h| {
            str_of(nav!(h, "title", "runs", 0, "text")).or_else(|| str_of(nav!(h, "strapline", "runs", 0, "text")))
        });
        let items: Vec<Value> = contents
            .iter()
            .filter_map(|result| {
                if let Some(data) = result.get("musicTwoRowItemRenderer") {
                    two_row(data)
                } else if let Some(data) = result.get("musicResponsiveListItemRenderer") {
                    song_flat(data)
                } else {
                    result.get("musicMultiRowListItemRenderer").map(episode)
                }
            })
            .collect();
        out.push(json!({ "title": title, "contents": items }));
    }
    out
}

fn text_of<'a>(item: &'a Value, key: &str) -> Option<&'a str> {
    item.get(key).and_then(Value::as_str).filter(|s| !s.is_empty())
}

/// Named people with the id as a string, "" when YouTube links none.
fn people(value: Option<&Value>) -> Vec<Value> {
    arr(value)
        .iter()
        .filter_map(|person| {
            let name = text_of(person, "name")?;
            Some(json!({ "name": name, "id": person.get("id").and_then(Value::as_str).unwrap_or("") }))
        })
        .collect()
}

fn joined(people: &[Value]) -> String {
    crate::yt::nav::joined_names(people)
}

fn dotted(parts: &[&str]) -> String {
    parts.iter().filter(|p| !p.is_empty()).cloned().collect::<Vec<_>>().join(" • ")
}

fn song_subtitle(item: &Value, artists: &[Value]) -> String {
    let views = item.get("views").and_then(Value::as_str).map(|v| format!("{v} plays")).unwrap_or_default();
    let album = nav_str!(item, "album", "name").unwrap_or("");
    dotted(&[&joined(artists), &views, album])
}

fn album_subtitle(item: &Value, artists: &[Value]) -> String {
    let kind = text_of(item, "type").unwrap_or("Album");
    dotted(&[kind, &joined(artists)])
}

fn playlist_subtitle(item: &Value, authors: &[Value]) -> String {
    let count = item.get("count").and_then(Value::as_str).map(str::trim).filter(|c| !c.is_empty());
    let label = match count {
        Some(c) if c.replace(',', "") == "1" => "1 song".to_string(),
        Some(c) => format!("{c} songs"),
        None => String::new(),
    };
    let subtitle = dotted(&[&joined(authors), &label]);
    if !subtitle.is_empty() {
        return subtitle;
    }
    item.get("description").and_then(Value::as_str).unwrap_or("").to_string()
}

/// Wider than tall: the one signal that a shelf reporting ATV holds videos.
fn landscape(thumbnails: &Value) -> bool {
    for thumb in arr(Some(thumbnails)) {
        if let (Some(w), Some(h)) = (thumb.get("width").and_then(Value::as_i64), thumb.get("height").and_then(Value::as_i64)) {
            if h > 0 {
                return w > h;
            }
        }
    }
    false
}

/// One parsed item as the card the UI renders, or None when nothing in the
/// app can open it (a podcast show, a mix id the playlist route cannot read).
pub fn home_item(item: &Value) -> Option<Value> {
    let title = item.get("title").and_then(Value::as_str).filter(|t| !t.trim().is_empty())?;
    let thumbnails = item.get("thumbnails").filter(|t| t.is_array()).cloned().unwrap_or(json!([]));
    let explicit = item.get("isExplicit").and_then(Value::as_bool).unwrap_or(false);
    let video_id = text_of(item, "videoId");
    let browse_id = text_of(item, "browseId");
    let audio_playlist_id = text_of(item, "audioPlaylistId");
    let playlist_id = text_of(item, "playlistId");
    let card = |kind: &str, subtitle: String, artists: Vec<Value>, video: Option<&str>, playlist: Option<&str>, browse: Option<&str>| {
        json!({
            "kind": kind, "title": title, "subtitle": subtitle, "artists": artists, "thumbnails": thumbnails,
            "videoId": video, "playlistId": playlist, "browseId": browse, "explicit": explicit,
        })
    };
    if let Some(video_id) = video_id {
        let artists = people(item.get("artists"));
        let mut video_type = text_of(item, "videoType").filter(|t| KNOWN_VIDEO_TYPES.contains(t)).unwrap_or(SONG_VIDEO_TYPE);
        // Some video shelves report ATV, so the 16:9 art decides.
        if video_type == SONG_VIDEO_TYPE && landscape(&thumbnails) {
            video_type = "MUSIC_VIDEO_TYPE_OMV";
        }
        let mut out = card("song", song_subtitle(item, &artists), artists, Some(video_id), None, browse_id);
        out["videoType"] = json!(video_type);
        return Some(out);
    }
    if let Some(id) = browse_id.filter(|b| b.starts_with("MPRE")) {
        let artists = people(item.get("artists"));
        return Some(card("album", album_subtitle(item, &artists), artists, None, audio_playlist_id, Some(id)));
    }
    if let Some(id) = browse_id.filter(|b| b.starts_with("UC")) {
        let subtitle = item.get("subscribers").and_then(Value::as_str).unwrap_or("").to_string();
        return Some(card("artist", subtitle, people(item.get("artists")), None, None, Some(id)));
    }
    if let Some(id) = audio_playlist_id.filter(|p| p.starts_with("OLAK5uy_")) {
        let artists = people(item.get("artists"));
        return Some(card("album", album_subtitle(item, &artists), artists, None, Some(id), None));
    }
    if let Some(id) = playlist_id {
        let authors = people(item.get("author"));
        return Some(card("playlist", playlist_subtitle(item, &authors), authors, None, Some(id), None));
    }
    None
}

/// Quick picks is the feed's one vertical list; every other shelf is a row.
/// Titles change between accounts and over time, so nothing else is named.
fn layout(title: &str) -> &'static str {
    if title.trim().eq_ignore_ascii_case("quick picks") {
        "list"
    } else {
        "row"
    }
}

/// Every shelf in feed order, minus the ones with nothing the app can open
/// (podcast shows are the usual case: the playlist route cannot read a show).
pub fn shelves(sections: &[Value]) -> Vec<Value> {
    let mut out = Vec::new();
    let mut skipped = Vec::new();
    for section in sections {
        let Some(title) = section.get("title").and_then(Value::as_str).filter(|t| !t.trim().is_empty()) else { continue };
        let Some(contents) = section.get("contents").and_then(Value::as_array) else { continue };
        let items: Vec<Value> = contents.iter().filter_map(home_item).collect();
        if items.is_empty() {
            skipped.push(title);
            continue;
        }
        out.push(json!({ "title": title, "layout": layout(title), "items": items }));
    }
    if !skipped.is_empty() {
        log::info!("Home shelves skipped (nothing openable): {}", skipped.join(", "));
    }
    out
}

/// The Quick picks shelf in the older title-and-tracks shape.
pub fn quick_picks(home: &Value) -> Value {
    for shelf in arr(home.get("shelves")) {
        if shelf.get("layout").and_then(Value::as_str) != Some("list") {
            continue;
        }
        let tracks: Vec<Value> = arr(shelf.get("items"))
            .iter()
            .filter(|item| item.get("kind").and_then(Value::as_str) == Some("song"))
            .filter_map(|item| {
                let video_id = text_of(item, "videoId")?;
                Some(json!({
                    "videoId": video_id,
                    "title": item.get("title").and_then(Value::as_str).unwrap_or(""),
                    "artists": item.get("artists").filter(|a| a.is_array()).cloned().unwrap_or(json!([])),
                    "album": null,
                    "thumbnails": item.get("thumbnails").filter(|t| t.is_array()).cloned().unwrap_or(json!([])),
                    "duration": "",
                    "durationSeconds": 0,
                    "isExplicit": item.get("explicit").and_then(Value::as_bool).unwrap_or(false),
                }))
            })
            .collect();
        let title = text_of(shelf, "title").unwrap_or("Quick picks");
        return json!({ "title": title, "tracks": tracks });
    }
    json!({ "title": "Quick picks", "tracks": [] })
}
