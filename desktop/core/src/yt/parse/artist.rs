//! An artist channel page as the page's `ArtistDetails`, a port of
//! ytmusicapi's `get_artist` plus the app's `_normalize_artist`, and the
//! release grid behind a shelf's "More" (`get_artist_albums`).
//!
//! `dominantColor` and missing song durations are filled by the method.

use crate::nav;
use crate::yt::nav::{self as n};
use crate::yt::parse::album::{blank_missing_id, first_run_text, release_year};
use crate::yt::parse::track::{parse_tracks, TrackOptions};
use serde_json::{json, Value};

/// Carousel titles as YouTube Music names them in English, which is the
/// language every request asks for (ytmusicapi's `en` locale).
const ALBUMS: &str = "albums";
const SINGLES: &str = "singles & eps";
const SHOWS: &str = "audiobooks and shows";
const VIDEOS: &str = "videos";
const RELATED: &str = "fans might also like";

pub fn parse_artist(response: &Value, channel_id: &str) -> Option<Value> {
    let results = n::arr(
        nav!(response, "contents", "singleColumnBrowseResultsRenderer", "tabs", 0, "tabRenderer", "content", "sectionListRenderer", "contents")
            // Some artist pages use the two-column layout (ytmusicapi #929).
            .or_else(|| nav!(response, "contents", "twoColumnBrowseResultsRenderer", "tabs", 0, "tabRenderer", "content", "sectionListRenderer", "contents")),
    );
    let header = nav!(response, "header", "musicImmersiveHeaderRenderer")
        .or_else(|| nav!(response, "header", "musicVisualHeaderRenderer"))?;

    let mut description = Value::Null;
    let mut views = String::new();
    if let Some(shelf) = n::find_first(&Value::Array(results.to_vec()), "musicDescriptionShelfRenderer") {
        description = json!(n::text(shelf.get("description")));
        views = first_run_text(shelf.get("subheader"));
    }
    let subscribe = nav!(header, "subscriptionButton", "subscribeButtonRenderer");
    let playlist_of = |button: &str| n::str_of(nav!(header, button, "buttonRenderer", "navigationEndpoint", "watchEndpoint", "playlistId")).filter(|s| !s.is_empty());
    let monthly = first_run_text(header.get("monthlyListenerCount")).replace(" monthly audience", "");

    let songs = results.first().and_then(|r| r.get("musicShelfRenderer")).map(|shelf| {
        let browse_id = n::str_of(nav!(shelf, "title", "runs", 0, "navigationEndpoint", "browseEndpoint", "browseId")).filter(|s| !s.is_empty());
        let items: Vec<Value> = parse_tracks(n::arr(shelf.get("contents")), TrackOptions::default())
            .into_iter()
            .map(|track| artist_track(track, channel_id))
            .collect();
        json!({ "browseId": browse_id, "params": Value::Null, "items": items })
    });

    let carousel = |title: &str| {
        results.iter().filter_map(|r| r.get("musicCarouselShelfRenderer")).find(|c| {
            first_run_text(nav!(c, "header", "musicCarouselShelfBasicHeaderRenderer", "title")).to_lowercase() == title
        })
    };
    let shelf = |title: &str, parse: &dyn Fn(&Value) -> Option<Value>, with_params: bool| {
        carousel(title).map(|c| {
            let title_run = nav!(c, "header", "musicCarouselShelfBasicHeaderRenderer", "title", "runs", 0);
            let browse = title_run.and_then(|r| nav!(r, "navigationEndpoint", "browseEndpoint"));
            let items: Vec<Value> = n::arr(c.get("contents")).iter().filter_map(|i| i.get("musicTwoRowItemRenderer")).filter_map(parse).collect();
            json!({
                "browseId": browse.and_then(|b| n::str_of(b.get("browseId"))).filter(|s| !s.is_empty()),
                "params": if with_params { browse.and_then(|b| n::str_of(b.get("params"))).filter(|s| !s.is_empty()) } else { None },
                "items": items,
            })
        })
    };
    let release = |default_type: &'static str| move |item: &Value| release_item(item, default_type, false);
    let related: Vec<Value> = carousel(RELATED)
        .map(|c| n::arr(c.get("contents")).iter().filter_map(|i| i.get("musicTwoRowItemRenderer")).filter_map(related_artist).collect())
        .unwrap_or_default();

    Some(json!({
        "channelId": channel_id,
        "name": first_run_text(header.get("title")),
        "description": description,
        "views": views,
        "subscribers": subscribe.map(|s| first_run_text(s.get("subscriberCountText"))).unwrap_or_default(),
        "monthlyListeners": monthly,
        "thumbnails": n::thumbnails(header),
        "dominantColor": Value::Null,
        "shuffleId": playlist_of("playButton"),
        "radioId": playlist_of("startRadioButton"),
        "songs": songs,
        "albums": shelf(ALBUMS, &release("Album"), true),
        "singles": shelf(SINGLES, &release("Single"), true),
        "shows": shelf(SHOWS, &release("Show"), true),
        "videos": shelf(VIDEOS, &video, false),
        "related": related,
    }))
}

/// ytmusicapi's `parse_playlist_items` row as the app's `_artist_track`: the
/// shelf knows no like state or video kind, so those are the defaults.
fn artist_track(track: Value, channel_id: &str) -> Value {
    let get = |k: &str| track.get(k).cloned().unwrap_or(Value::Null);
    let video_id = track.get("videoId").and_then(Value::as_str).unwrap_or("").to_string();
    let mut artists: Vec<Value> = track.get("artists").and_then(Value::as_array).cloned().unwrap_or_default();
    artists.retain(|a| a.get("name").and_then(Value::as_str).is_some_and(|s| !s.is_empty()));
    artists.iter_mut().for_each(blank_missing_id);
    if artists.len() == 1 && artists[0]["id"] == "" {
        artists[0]["id"] = json!(channel_id);
    }
    let album = get("album");
    let album = album.get("name").and_then(Value::as_str).filter(|s| !s.is_empty()).map(|name| {
        json!({ "name": name, "id": album.get("id").and_then(Value::as_str).unwrap_or("") })
    });
    json!({
        "videoId": video_id,
        "title": get("title"),
        "artists": artists,
        "album": album,
        "likeStatus": "INDIFFERENT",
        "inLibrary": get("inLibrary").as_bool().unwrap_or(false),
        "thumbnails": get("thumbnails"),
        "isAvailable": !video_id.is_empty(),
        "isExplicit": get("isExplicit").as_bool().unwrap_or(false),
        "videoType": "MUSIC_VIDEO_TYPE_ATV",
        "views": Value::Null,
        "duration": get("duration"),
        "durationSeconds": get("durationSeconds").as_i64().unwrap_or(0),
        "setVideoId": get("setVideoId").as_str().unwrap_or(""),
    })
}

/// A release card (`musicTwoRowItemRenderer`) as `ArtistRelease`; anything
/// that is not an album page (`MPRE…`) is dropped. `grid` cards (the "More"
/// page) put the type in the subtitle's first run and the year after it.
fn release_item(item: &Value, default_type: &str, grid: bool) -> Option<Value> {
    let browse_id = n::str_of(nav!(item, "title", "runs", 0, "navigationEndpoint", "browseEndpoint", "browseId"))?;
    if !browse_id.starts_with("MPRE") {
        return None;
    }
    let (kind, year) = if grid {
        let runs = n::runs(item.get("subtitle"));
        let kind = if item.pointer("/subtitle/runs").is_some() { first_run_text(item.get("subtitle")) } else { String::new() };
        (kind, n::parse_song_runs(runs.get(2..).unwrap_or(&[]), false).year.unwrap_or_default())
    } else {
        let first = first_run_text(item.get("subtitle"));
        let year = release_year(item);
        (if first.is_empty() || first == year { String::new() } else { first }, year)
    };
    Some(json!({
        "title": first_run_text(item.get("title")),
        "year": year,
        "type": if kind.is_empty() { default_type.to_string() } else { kind },
        "browseId": browse_id,
        "thumbnails": n::thumbnails(item),
        "explicit": n::is_explicit(item),
    }))
}

/// ytmusicapi's `parse_video`. The id sits on the title, or for some cards
/// only on the menu's "add to queue" item.
fn video(item: &Value) -> Option<Value> {
    let video_id = n::str_of(nav!(item, "navigationEndpoint", "watchEndpoint", "videoId"))
        .or_else(|| {
            n::arr(nav!(item, "menu", "menuRenderer", "items")).iter().find_map(|entry| {
                n::str_of(nav!(entry, "menuServiceItemRenderer", "serviceEndpoint", "queueAddEndpoint", "queueTarget", "videoId"))
            })
        })
        .filter(|s| !s.is_empty())?;
    let runs = n::runs(item.get("subtitle"));
    let views = runs.last().and_then(|r| r.get("text")).and_then(Value::as_str).and_then(|t| t.split(' ').next()).unwrap_or("");
    Some(json!({
        "title": first_run_text(item.get("title")),
        "videoId": video_id,
        "views": views,
        "thumbnails": n::thumbnails(item),
        "playlistId": n::str_of(nav!(item, "navigationEndpoint", "watchEndpoint", "playlistId")).filter(|s| !s.is_empty()),
    }))
}

fn related_artist(item: &Value) -> Option<Value> {
    let browse_id = n::str_of(nav!(item, "title", "runs", 0, "navigationEndpoint", "browseEndpoint", "browseId"))?;
    if !browse_id.starts_with("UC") {
        return None;
    }
    let subscribers = first_run_text(item.get("subtitle"));
    Some(json!({
        "title": first_run_text(item.get("title")),
        "browseId": browse_id,
        "subscribers": subscribers.split(' ').next().unwrap_or(""),
        "thumbnails": n::thumbnails(item),
    }))
}

/// The release grid behind an artist shelf's "More": its items and the
/// continuation token for the rest, if any.
pub fn parse_release_grid(response: &Value) -> (Vec<Value>, Option<String>) {
    let section = nav!(response, "contents", "singleColumnBrowseResultsRenderer", "tabs", 0, "tabRenderer", "content", "sectionListRenderer", "contents", 0);
    let Some(section) = section else { return (Vec::new(), None) };
    let grid = nav!(section, "gridRenderer");
    let items = grid.map(|g| n::arr(g.get("items"))).unwrap_or_else(|| n::arr(nav!(section, "musicCarouselShelfRenderer", "contents")));
    (release_cards(items), grid.and_then(grid_token))
}

/// A `gridContinuation` answer: more cards and the next token.
pub fn parse_release_continuation(response: &Value) -> (Vec<Value>, Option<String>) {
    let Some(grid) = nav!(response, "continuationContents", "gridContinuation") else { return (Vec::new(), None) };
    (release_cards(n::arr(grid.get("items"))), grid_token(grid))
}

fn grid_token(grid: &Value) -> Option<String> {
    n::str_of(nav!(grid, "continuations", 0, "nextContinuationData", "continuation"))
}

fn release_cards(items: &[Value]) -> Vec<Value> {
    items.iter().filter_map(|i| i.get("musicTwoRowItemRenderer")).filter_map(|i| release_item(i, "Album", true)).collect()
}

/// The first page of tracks of a playlist browse, for the durations the
/// artist's song shelf leaves out.
pub fn playlist_durations(response: &Value) -> Vec<(String, String, i64)> {
    let Some(shelf) = n::find_first(response, "musicPlaylistShelfRenderer") else { return Vec::new() };
    parse_tracks(n::arr(shelf.get("contents")), TrackOptions::default())
        .iter()
        .filter_map(|t| {
            let id = t.get("videoId")?.as_str()?.to_string();
            let duration = t.get("duration")?.as_str()?.trim().to_string();
            (!id.is_empty() && !duration.is_empty()).then(|| (id, duration, t.get("durationSeconds").and_then(Value::as_i64).unwrap_or(0)))
        })
        .collect()
}
