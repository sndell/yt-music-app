//! An album browse page (`MPREb_…`) as the page's `AlbumDetails`, a port of
//! ytmusicapi's `get_album` plus the app's `_normalize_album`.
//!
//! `dominantColor` is left null here; the method fills it, because it needs
//! the network.

use crate::nav;
use crate::yt::nav::{self as n};
use crate::yt::parse::track::{parse_tracks, TrackOptions};
use serde_json::{json, Value};

const SONG: &str = "MUSIC_VIDEO_TYPE_ATV";
const VIDEO: &str = "MUSIC_VIDEO_TYPE_OMV";

pub fn parse_album(response: &Value, browse_id: &str) -> Option<Value> {
    let two = response.pointer("/contents/twoColumnBrowseResultsRenderer")?;
    let header = nav!(two, "tabs", 0, "tabRenderer", "content", "sectionListRenderer", "contents", 0, "musicResponsiveHeaderRenderer")?;

    let title = first_run_text(header.get("title"));
    let album_type = Some(first_run_text(header.get("subtitle"))).filter(|t| !t.is_empty()).unwrap_or_else(|| "Album".into());
    let description = n::text(nav!(header, "description", "musicDescriptionShelfRenderer", "description"));
    let thumbnails = n::thumbnails(header);
    let subtitle = n::runs(header.get("subtitle"));
    let year = n::parse_song_runs(subtitle.get(2..).unwrap_or(&[]), false).year.unwrap_or_default();
    let artists = people(n::runs(header.get("straplineTextOne")));

    let second = n::runs(header.get("secondSubtitle"));
    let run_text = |i: usize| second.get(i).and_then(|r| r.get("text")).and_then(Value::as_str).unwrap_or("").to_string();
    let (track_count, duration) = if second.len() > 1 {
        (run_text(0).chars().filter(char::is_ascii_digit).collect::<String>().parse::<i64>().unwrap_or(0), run_text(2))
    } else {
        (0, run_text(0))
    };

    let buttons = header.get("buttons").unwrap_or(&Value::Null);
    let audio_playlist_id = n::find_first(buttons, "musicPlayButtonRenderer").and_then(|play| {
        let endpoint = play.get("playNavigationEndpoint")?;
        n::str_of(nav!(endpoint, "watchEndpoint", "playlistId")).or_else(|| n::str_of(nav!(endpoint, "watchPlaylistEndpoint", "playlistId")))
    });

    let sections = n::arr(nav!(two, "secondaryContents", "sectionListRenderer", "contents"));
    let rows = sections.first().map(|s| n::arr(nav!(s, "musicShelfRenderer", "contents"))).unwrap_or(&[]);
    let parsed = parse_tracks(rows, TrackOptions { album: true, ..Default::default() });
    let duration_seconds: i64 = parsed.iter().filter_map(|t| t.get("durationSeconds").and_then(Value::as_i64)).sum();
    let tracks: Vec<Value> = parsed
        .into_iter()
        .map(|track| album_track(track, &title, browse_id, &thumbnails, &artists))
        .collect();

    // ytmusicapi names a carousel by its item size: the small one is
    // recommendations, the medium one the album's other versions.
    let other_versions: Vec<Value> = sections
        .iter()
        .skip(1)
        .filter_map(|s| s.get("musicCarouselShelfRenderer"))
        .filter(|c| c.get("itemSize").and_then(Value::as_str) == Some("COLLECTION_STYLE_ITEM_SIZE_MEDIUM"))
        .flat_map(|c| n::arr(c.get("contents")))
        .filter_map(|item| item.get("musicTwoRowItemRenderer"))
        .filter_map(other_version)
        .collect();

    Some(json!({
        "browseId": browse_id,
        "title": title,
        "type": album_type,
        "description": description,
        "artists": artists,
        "year": year,
        "trackCount": track_count,
        "duration": duration,
        "durationSeconds": duration_seconds,
        "audioPlaylistId": audio_playlist_id.filter(|id| !id.is_empty()),
        "thumbnails": thumbnails,
        "dominantColor": Value::Null,
        "tracks": tracks,
        "otherVersions": other_versions,
    }))
}

/// The page's `Track` for one album row. Album rows carry no art, and a row
/// with no artist of its own is credited to the album's artists.
fn album_track(mut track: Value, title: &str, browse_id: &str, art: &Value, artists: &[Value]) -> Value {
    let Some(map) = track.as_object_mut() else { return track };
    map.remove("trackNumber");
    map.insert(
        "album".into(),
        if title.is_empty() { Value::Null } else { json!({ "name": title, "id": browse_id }) },
    );
    if map.get("artists").and_then(Value::as_array).is_none_or(Vec::is_empty) {
        map.insert("artists".into(), json!(artists));
    } else if let Some(list) = map.get_mut("artists").and_then(Value::as_array_mut) {
        list.iter_mut().for_each(blank_missing_id);
    }
    if map.get("thumbnails").and_then(Value::as_array).is_none_or(Vec::is_empty) {
        map.insert("thumbnails".into(), art.clone());
    }
    let video_type = map.get("videoType").and_then(Value::as_str);
    if video_type != Some(SONG) && video_type != Some(VIDEO) {
        map.insert("videoType".into(), json!(SONG));
    }
    map.insert("views".into(), Value::Null);
    track
}

fn other_version(item: &Value) -> Option<Value> {
    let browse_id = n::str_of(nav!(item, "title", "runs", 0, "navigationEndpoint", "browseEndpoint", "browseId")).filter(|id| !id.is_empty())?;
    Some(json!({
        "title": first_run_text(item.get("title")),
        "year": release_year(item),
        "browseId": browse_id,
        "thumbnails": n::thumbnails(item),
        "explicit": n::is_explicit(item),
    }))
}

/// ytmusicapi's `_parse_album_single_subtitle`: the first subtitle run is the
/// year when it is a number, else the type with the year two runs later.
pub fn release_year(item: &Value) -> String {
    let runs = n::runs(item.get("subtitle"));
    let at = |i: usize| runs.get(i).and_then(|r| r.get("text")).and_then(Value::as_str).unwrap_or("");
    let numeric = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_numeric());
    if numeric(at(0)) {
        at(0).to_string()
    } else if numeric(at(2)) {
        at(2).to_string()
    } else {
        String::new()
    }
}

pub fn first_run_text(node: Option<&Value>) -> String {
    n::str_of(node.and_then(|v| nav!(v, "runs", 0, "text"))).unwrap_or_default()
}

/// ytmusicapi's `parse_artists_runs` (every other run), with the app's rule
/// that a missing id is an empty string.
pub fn people(runs: &[Value]) -> Vec<Value> {
    runs.iter()
        .step_by(2)
        .filter_map(|r| {
            let name = r.get("text")?.as_str()?.to_string();
            (!name.is_empty()).then(|| json!({ "name": name, "id": n::browse_id(r).unwrap_or_default() }))
        })
        .collect()
}

pub fn blank_missing_id(person: &mut Value) {
    if person.get("id").is_none_or(Value::is_null) {
        person["id"] = json!("");
    }
}
