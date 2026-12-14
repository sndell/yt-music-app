//! Parser for the search payloads: a port of ytmusicapi's `mixins/search.py`
//! and `parsers/search.py`, flattened straight into the page's `SearchResult`
//! the way `_search_result` in `app/features/music/normalize.py` did.

use crate::nav;
use crate::yt::nav::{self as n};
use serde_json::{json, Value};

const MRLIR: &str = "musicResponsiveListItemRenderer";
/// The English labels a top-result card's subtitle starts with, in
/// ytmusicapi's `ALL_RESULT_TYPES` order. The client asks for `hl=en`.
const RESULT_TYPES: [&str; 9] = ["album", "artist", "playlist", "song", "video", "station", "profile", "podcast", "episode"];

pub const FILTERS: [&str; 10] = [
    "songs", "videos", "albums", "artists", "playlists", "community_playlists", "featured_playlists", "profiles", "podcasts", "episodes",
];

/// ytmusicapi's `get_search_params` with `ignore_spelling` off.
pub fn params(filter: Option<&str>, scope: Option<&str>) -> Option<String> {
    let param2 = |f: &str| match f {
        "songs" => "II",
        "videos" => "IQ",
        "albums" => "IY",
        "artists" => "Ig",
        "playlists" => "Io",
        "profiles" => "JY",
        "podcasts" => "JQ",
        "episodes" => "JI",
        _ => "",
    };
    match (scope, filter) {
        (None, None) => None,
        (Some("uploads"), _) => Some("agIYAw%3D%3D".into()),
        (Some("library"), None) => Some("agIYBA%3D%3D".into()),
        (Some("library"), Some(f)) => Some(format!("EgWKAQ{}AWoKEAUQCRADEAoYBA%3D%3D", param2(f))),
        (_, Some("playlists")) => Some("Eg-KAQwIABAAGAAgACgBMABqChAEEAMQCRAFEAo%3D".into()),
        (_, Some("featured_playlists")) => Some("EgeKAQQoADgBagwQDhAKEAMQBBAJEAU%3D".into()),
        (_, Some("community_playlists")) => Some("EgeKAQQoAEABagwQDhAKEAMQBBAJEAU%3D".into()),
        (_, Some(f)) => Some(format!("EgWKAQ{}AWoMEA4QChADEAQQCRAF", param2(f))),
        (Some(_), None) => None,
    }
}

/// A shelf whose rows continue on another page, and how to read them.
pub struct Continuation {
    pub token: String,
    pub result_type: Option<String>,
    pub category: Option<String>,
}

/// What ytmusicapi's row parsers produce, reduced to the fields the page uses.
#[derive(Default)]
struct Row {
    result_type: Option<String>,
    category: Option<String>,
    title: Option<String>,
    artist: Option<String>,
    artists: Vec<Value>,
    album: Option<Value>,
    video_id: Option<String>,
    video_type: Option<String>,
    browse_id: Option<String>,
    duration: Option<String>,
    duration_seconds: Option<i64>,
    views: Option<String>,
    year: Option<String>,
    explicit: bool,
    in_library: bool,
    album_type: Option<String>,
    item_count: Option<Value>,
    author: Option<String>,
    subscribers: Option<String>,
    name: Option<String>,
    thumbnails: Value,
}

impl Row {
    fn take_song_runs(&mut self, runs: &[Value], skip_type_spec: bool) {
        let info = n::parse_song_runs(runs, skip_type_spec);
        self.artists = info.artists;
        if info.album.is_some() {
            self.album = info.album;
        }
        self.views = info.views.or(self.views.take());
        self.duration = info.duration.or(self.duration.take());
        self.duration_seconds = info.duration_seconds.or(self.duration_seconds);
        self.year = info.year.or(self.year.take());
    }
}

fn run_text(runs: &[Value], index: usize) -> Option<String> {
    n::str_of(nav!(runs.get(index)?, "text"))
}

/// ytmusicapi's `get_item_text`: one run of one flex column.
fn item_text(data: &Value, column: usize, run: usize) -> Option<String> {
    run_text(n::flex_runs(data, column), run)
}

fn nav_browse_id(data: &Value) -> Option<String> {
    n::str_of(nav!(data, "navigationEndpoint", "browseEndpoint", "browseId"))
}

/// The search response's sections, top to bottom, and the shelves that
/// continue. Mirrors the loop in ytmusicapi's `search`.
pub fn parse(response: &Value, filter: Option<&str>, scope: Option<&str>) -> (Vec<Value>, Vec<Continuation>) {
    let mut out = Vec::new();
    let mut continuations = Vec::new();
    let Some(contents) = response.get("contents") else { return (out, continuations) };
    let results = match contents.get("tabbedSearchResultsRenderer") {
        Some(tabbed) => {
            let tab = match (scope, filter) {
                (Some("library"), None) => 1,
                (Some("uploads"), None) => 2,
                _ => 0,
            };
            nav!(tabbed, "tabs", tab, "tabRenderer", "content")
        }
        None => Some(contents),
    };
    let sections = n::arr(results.and_then(|r| nav!(r, "sectionListRenderer", "contents")));

    let uploads = scope == Some("uploads");
    let internal_filter = match filter {
        Some(f) if f.contains("playlists") => Some("playlists"),
        Some(f) => Some(f),
        None if uploads => Some("uploads"),
        None => None,
    };
    let mut result_type: Option<String> = uploads.then(|| "upload".into());

    for section in sections {
        let mut category = None;
        let rows: &[Value];
        let mut shelf = None;
        if let Some(card) = section.get("musicCardShelfRenderer") {
            out.extend(normalize(top_result(card)));
            let mut contents = n::arr(card.get("contents"));
            if contents.is_empty() {
                continue;
            }
            if let Some(message) = contents[0].get("messageRenderer") {
                category = n::str_of(nav!(message, "text", "runs", 0, "text"));
                contents = &contents[1..];
            }
            rows = contents;
        } else if let Some(music) = section.get("musicShelfRenderer") {
            rows = n::arr(music.get("contents"));
            if !rows.first().is_some_and(|r| r.get(MRLIR).is_some()) {
                continue;
            }
            category = n::str_of(nav!(music, "title", "runs", 0, "text"));
            shelf = Some(music);
        } else if let Some(item) = section.get("itemSectionRenderer") {
            rows = n::arr(item.get("contents"));
            if !rows.first().is_some_and(|r| r.get(MRLIR).is_some()) {
                continue;
            }
        } else {
            continue;
        }

        let plain = section.get("musicCardShelfRenderer").is_none();
        if plain && !uploads {
            if let Some(f) = internal_filter {
                let singular = &f[..f.len() - 1];
                if category.as_deref().is_some_and(|c| !c.to_lowercase().contains(singular)) {
                    continue;
                }
                result_type = Some(singular.to_string());
            }
        }

        out.extend(rows.iter().filter_map(|r| r.get(MRLIR)).filter_map(|r| normalize(row(r, result_type.as_deref(), category.as_deref()))));

        if internal_filter.is_some() {
            if let Some(token) = shelf.and_then(next_token) {
                continuations.push(Continuation { token, result_type: result_type.clone(), category: category.clone() });
            }
        }
    }
    (out, continuations)
}

/// One continuation page of a filtered shelf, and its next token.
pub fn parse_continuation(response: &Value, cont: &Continuation) -> (Vec<Value>, Option<String>) {
    let Some(shelf) = nav!(response, "continuationContents", "musicShelfContinuation") else { return (Vec::new(), None) };
    let rows = n::arr(shelf.get("contents"))
        .iter()
        .filter_map(|r| r.get(MRLIR))
        .filter_map(|r| normalize(row(r, cont.result_type.as_deref(), cont.category.as_deref())))
        .collect();
    (rows, next_token(shelf))
}

fn next_token(shelf: &Value) -> Option<String> {
    n::str_of(nav!(shelf, "continuations", 0, "nextContinuationData", "continuation"))
}

/// ytmusicapi's `parse_top_result`.
fn top_result(data: &Value) -> Row {
    let subtitle = n::runs(data.get("subtitle"));
    let label = run_text(subtitle, 0).unwrap_or_default().to_lowercase();
    let result_type = if label.is_empty() {
        None
    } else {
        Some(RESULT_TYPES.iter().find(|t| **t == label).copied().unwrap_or("album").to_string())
    };
    let mut row = Row {
        category: Some(n::str_of(nav!(data, "header", "musicCardShelfHeaderBasicRenderer", "title", "runs", 0, "text")).unwrap_or_else(|| "Top result".into())),
        thumbnails: n::thumbnails(data),
        ..Default::default()
    };
    let title_runs = n::runs(data.get("title"));
    let title = run_text(title_runs, 0);
    let title_link = title_runs.first().and_then(nav_browse_id);
    match result_type.as_deref() {
        Some("artist") => {
            row.subscribers = run_text(subtitle, 2).and_then(|s| s.split(' ').next().map(str::to_string));
            row.take_song_runs(title_runs, false);
            // ytmusicapi leaves the card's artist without a name or browse id,
            // which made the card unopenable; both are on the title run.
            row.artist = title;
            row.browse_id = title_link;
        }
        Some("song") | Some("video") | Some("album") => {
            row.video_id = n::str_of(nav!(data, "onTap", "watchEndpoint", "videoId"));
            row.video_type = data.get("onTap").and_then(n::video_type_of);
            row.title = title;
            row.take_song_runs(subtitle.get(2..).unwrap_or(&[]), false);
            if result_type.as_deref() == Some("album") {
                row.browse_id = title_link;
            }
        }
        Some("playlist") => {
            row.title = title;
            // As with the artist card, the id is on the title run.
            row.browse_id = title_link;
        }
        Some("episode") => {
            row.title = title;
            let play = nav!(data, "thumbnailOverlay", "musicItemThumbnailOverlayRenderer", "content", "musicPlayButtonRenderer", "playNavigationEndpoint");
            row.video_id = play.and_then(|p| n::str_of(nav!(p, "watchEndpoint", "videoId")));
            row.video_type = play.and_then(n::video_type_of);
        }
        _ => {}
    }
    row.result_type = result_type;
    row
}

/// ytmusicapi's `parse_search_result`.
fn row(data: &Value, result_type: Option<&str>, category: Option<&str>) -> Row {
    let default_offset = if result_type.is_none() || result_type == Some("album") { 2 } else { 0 };
    let play = nav!(data, "overlay", "musicItemThumbnailOverlayRenderer", "content", "musicPlayButtonRenderer", "playNavigationEndpoint");
    let video_type = play.and_then(n::video_type_of);
    let browse_id = nav_browse_id(data);

    let result_type = match result_type {
        Some(t) => t.to_string(),
        None => match &browse_id {
            Some(id) => {
                const PREFIXES: [(&str, &str); 8] = [
                    ("VM", "playlist"),
                    ("RD", "playlist"),
                    ("VL", "playlist"),
                    ("MPLA", "artist"),
                    ("MPRE", "album"),
                    ("MPSP", "podcast"),
                    ("MPED", "episode"),
                    ("UC", "artist"),
                ];
                PREFIXES.iter().find(|(p, _)| id.starts_with(p)).map(|(_, t)| t.to_string()).unwrap_or_default()
            }
            None => match video_type.as_deref() {
                Some("MUSIC_VIDEO_TYPE_ATV") => "song".into(),
                Some("MUSIC_VIDEO_TYPE_PODCAST_EPISODE") => "episode".into(),
                _ => "video".into(),
            },
        },
    };

    let mut row = Row { category: category.map(str::to_string), thumbnails: n::thumbnails(data), ..Default::default() };
    let t = result_type.as_str();
    if t == "artist" {
        row.artist = item_text(data, 0, 0);
    } else {
        row.title = item_text(data, 0, 0);
    }
    match t {
        "album" => row.album_type = item_text(data, 1, 0),
        "playlist" => {
            let runs = n::flex_runs(data, 1);
            let has_author = runs.len() == default_offset + 3;
            let info = run_text(runs, if has_author { 2 } else { 0 }).unwrap_or_default();
            let mut words = info.split(' ');
            if let (Some(count), Some("songs")) = (words.next(), words.next()) {
                let digits = count.replace(',', "");
                row.item_count = Some(match digits.parse::<i64>() {
                    Ok(number) if count.chars().all(|c| c.is_ascii_digit()) => json!(number),
                    _ => json!(count),
                });
            }
            row.author = if has_author { run_text(runs, default_offset) } else { None };
        }
        "station" => row.video_id = n::str_of(nav!(data, "navigationEndpoint", "watchEndpoint", "videoId")),
        "profile" => row.name = item_text(data, 1, 2),
        "song" => row.in_library = n::menu_library(data).0,
        "upload" => {
            match &browse_id {
                None => {
                    row.video_id = n::str_of(nav!(n::flex_runs(data, 0).first().unwrap_or(&Value::Null), "navigationEndpoint", "watchEndpoint", "videoId"));
                    row.take_song_runs(n::flex_runs(data, 1), false);
                    row.result_type = Some("song".into());
                }
                Some(id) => {
                    row.browse_id = Some(id.clone());
                    if id.contains("artist") {
                        row.result_type = Some("artist".into());
                    } else {
                        let runs = n::flex_runs(data, 1);
                        row.artist = run_text(runs, 2);
                        row.result_type = Some("album".into());
                    }
                }
            }
            return row;
        }
        _ => {}
    }
    if matches!(t, "song" | "video" | "episode") {
        row.video_id = play.and_then(|p| n::str_of(nav!(p, "watchEndpoint", "videoId")));
        row.video_type = video_type;
    }
    if matches!(t, "song" | "video" | "album") {
        let mut runs: Vec<Value> = n::flex_runs(data, 1).to_vec();
        if n::flex_column(data, 2).is_some() {
            // A dummy separator keeps the even/odd pairing across the columns.
            runs.push(json!({ "text": "" }));
            runs.extend(n::flex_runs(data, 2).iter().cloned());
        }
        row.take_song_runs(&runs, true);
    }
    if matches!(t, "artist" | "album" | "playlist" | "profile" | "podcast") {
        row.browse_id = browse_id;
    }
    if matches!(t, "song" | "album") {
        row.explicit = nav!(data, "badges", 0, "musicInlineBadgeRenderer", "accessibilityData", "accessibilityData", "label").is_some();
    }
    row.result_type = Some(result_type);
    row
}

/// `_people`: named entries only, a missing id as "".
fn people(list: &[Value]) -> Vec<Value> {
    list.iter()
        .filter_map(|p| {
            let name = p.get("name")?.as_str().filter(|s| !s.is_empty())?;
            Some(json!({ "name": name, "id": p.get("id").and_then(Value::as_str).unwrap_or("") }))
        })
        .collect()
}

fn count_label(count: &Option<Value>) -> String {
    let text = match count {
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::String(s)) if s.replace(',', "").trim().chars().all(|c| c.is_ascii_digit()) && !s.trim().is_empty() => s.clone(),
        _ => return String::new(),
    };
    if text.replace(',', "").trim() == "1" { "1 song".into() } else { format!("{text} songs") }
}

fn join(parts: &[&str]) -> String {
    parts.iter().filter(|p| !p.is_empty()).copied().collect::<Vec<_>>().join(" • ")
}

/// `_search_result`: one row in the page's `SearchResult` shape.
fn normalize(row: Row) -> Option<Value> {
    let raw_type = row.result_type.clone().unwrap_or_default();
    let browse_id = row.browse_id.filter(|s| !s.is_empty());
    let video_id = row.video_id.filter(|s| !s.is_empty());
    let kind = match raw_type.as_str() {
        k @ ("song" | "video" | "album" | "artist" | "playlist" | "profile" | "podcast" | "episode") => k,
        _ => {
            let id = browse_id.as_deref().unwrap_or("");
            if video_id.is_some() {
                "song"
            } else if id.starts_with("MPRE") {
                "album"
            } else if id.starts_with("UC") || id.starts_with("MPLA") {
                "artist"
            } else if ["VL", "PL", "RD", "VM"].iter().any(|p| id.starts_with(p)) {
                "playlist"
            } else {
                return None;
            }
        }
    };
    let mut title = row.title.filter(|s| !s.is_empty());
    if title.is_none() && kind == "artist" {
        title = row.artist.clone().filter(|s| !s.is_empty());
    }
    let title = title?;

    let mut artists = people(&row.artists);
    if artists.is_empty() {
        if let Some(single) = row.artist.as_deref().filter(|s| !s.is_empty()) {
            artists.push(json!({ "name": single, "id": "" }));
        }
    }
    let album = row.album.as_ref().and_then(|a| {
        let name = a.get("name")?.as_str().filter(|s| !s.is_empty())?;
        Some(json!({ "name": name, "id": a.get("id").and_then(Value::as_str).unwrap_or("") }))
    });
    let year = row.year.filter(|s| !s.is_empty());
    let video_type = match row.video_type.as_deref() {
        Some(t @ ("MUSIC_VIDEO_TYPE_ATV" | "MUSIC_VIDEO_TYPE_OMV")) => t.to_string(),
        _ if kind == "video" => "MUSIC_VIDEO_TYPE_OMV".into(),
        _ => "MUSIC_VIDEO_TYPE_ATV".into(),
    };
    let names = n::joined_names(&artists);
    let subtitle = match kind {
        "song" | "video" => {
            let plays = row.views.as_deref().map(|v| format!("{v} plays")).unwrap_or_default();
            let album_name = album.as_ref().and_then(|a| a["name"].as_str()).unwrap_or("");
            let line = join(&[&n::joined_names(&people(&row.artists)), &plays, album_name]);
            if line.is_empty() { names.clone() } else { line }
        }
        "album" => join(&[row.album_type.as_deref().filter(|s| !s.is_empty()).unwrap_or("Album"), &names, year.as_deref().unwrap_or("")]),
        "artist" => row.subscribers.clone().unwrap_or_default(),
        "playlist" => join(&[row.author.as_deref().unwrap_or(""), &count_label(&row.item_count)]),
        _ => row.name.clone().unwrap_or_default(),
    };
    let playlist_id = (kind == "playlist")
        .then(|| browse_id.as_deref().map(|id| id.strip_prefix("VL").unwrap_or(id).to_string()))
        .flatten();

    Some(json!({
        "kind": kind,
        "title": title,
        "subtitle": subtitle,
        "artists": artists,
        "album": album,
        "thumbnails": row.thumbnails,
        "videoId": video_id,
        "browseId": browse_id,
        "playlistId": playlist_id,
        "duration": row.duration.unwrap_or_default(),
        "durationSeconds": row.duration_seconds.unwrap_or(0),
        "views": row.views,
        "explicit": row.explicit,
        "inLibrary": row.in_library,
        "year": year,
        "itemCount": row.item_count.filter(Value::is_i64),
        "videoType": video_type,
        "category": row.category.filter(|s| !s.is_empty()),
        "resultType": raw_type,
    }))
}

/// Plain text of each suggestion in the first section; the second holds
/// entity rows ytmusicapi never read either.
pub fn suggestions(response: &Value) -> Vec<String> {
    n::arr(nav!(response, "contents", 0, "searchSuggestionsSectionRenderer", "contents"))
        .iter()
        .filter_map(|s| s.get("historySuggestionRenderer").or_else(|| s.get("searchSuggestionRenderer")))
        .filter_map(|s| n::str_of(nav!(s, "navigationEndpoint", "searchEndpoint", "query")))
        .filter(|s| !s.is_empty())
        .collect()
}
