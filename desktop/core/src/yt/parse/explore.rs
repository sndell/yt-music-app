//! Parser for the explore payloads.
//!
//! ytmusicapi's `get_explore` keys each carousel by where its title links and
//! drops the carousel's own title, so the titles here are the app's own and
//! stay put while the account's feed reshuffles. Rows map to the Home card;
//! the section, not the id, says whether a `videoId` row is a song or a video.

use super::home::{album, home_item, section_list, song_flat};
use crate::nav;
use crate::yt::nav::{arr, artists_from_runs, browse_id, str_of, thumbnails};
use serde_json::{json, Map, Value};

/// key, title, layout, item kind. YouTube's order decides where a section lands.
const SECTIONS: [(&str, &str, &str, &str); 5] = [
    ("new_releases", "New releases", "cards", "album"),
    ("top_songs", "Top songs", "songs", "song"),
    ("moods_and_genres", "Moods & genres", "moods", ""),
    ("trending", "Trending", "songs", "song"),
    ("new_videos", "New videos", "cards", "video"),
];

/// ytmusicapi's `parse_video`. A row without a watch link takes its id from
/// the queue-add menu entry.
fn video(data: &Value) -> Option<Value> {
    let runs = arr(nav!(data, "subtitle", "runs"));
    let video_id = str_of(nav!(data, "navigationEndpoint", "watchEndpoint", "videoId")).or_else(|| {
        arr(nav!(data, "menu", "menuRenderer", "items")).iter().find_map(|entry| {
            str_of(nav!(entry, "menuServiceItemRenderer", "serviceEndpoint", "queueAddEndpoint", "queueTarget", "videoId"))
        })
    })?;
    let views = runs.last().and_then(|r| r.get("text")).and_then(Value::as_str).and_then(|t| t.split(' ').next());
    let mut map = Map::new();
    map.insert("title".into(), json!(nav!(data, "title", "runs", 0, "text")));
    map.insert("videoId".into(), json!(video_id));
    map.insert("artists".into(), Value::Array(artists_from_runs(runs)));
    map.insert("thumbnails".into(), thumbnails(data));
    if let Some(views) = views {
        map.insert("views".into(), json!(views));
    }
    Some(Value::Object(map))
}

fn categories(contents: &[Value]) -> Vec<Value> {
    let mut seen = std::collections::HashSet::new();
    contents
        .iter()
        .filter_map(|genre| {
            let button = genre.get("musicNavigationButtonRenderer")?;
            let title = str_of(nav!(button, "buttonText", "runs", 0, "text"))?;
            let params = str_of(nav!(button, "clickCommand", "browseEndpoint", "params")).filter(|p| !p.is_empty())?;
            if title.trim().is_empty() || !seen.insert(params.clone()) {
                return None;
            }
            // The explore carousel carries no tile color, unlike the moods page.
            Some(json!({ "title": title.trim(), "params": params, "color": null }))
        })
        .collect()
}

fn items(contents: &[Value], renderer: &str, parse: fn(&Value) -> Option<Value>, kind: &str) -> Vec<Value> {
    contents
        .iter()
        .filter_map(|row| row.get(renderer))
        .filter_map(parse)
        .filter_map(|raw| home_item(&raw))
        .filter_map(|mut item| {
            if kind == "album" {
                // A release the album route cannot open is dropped, not relabelled.
                return (item["kind"] == "album").then_some(item);
            }
            item["kind"] = json!(kind);
            Some(item)
        })
        .collect()
}

/// Every section the page can render, in the order the feed returns them.
pub fn sections(response: &Value) -> Vec<Value> {
    let mut found: Vec<(&str, Value)> = Vec::new();
    for row in arr(section_list(response).and_then(|s| s.get("contents"))) {
        let Some(carousel) = row.get("musicCarouselShelfRenderer") else { continue };
        let Some(link) = nav!(carousel, "header", "musicCarouselShelfBasicHeaderRenderer", "title", "runs", 0).and_then(browse_id) else {
            continue;
        };
        let contents = arr(carousel.get("contents"));
        let key = match link.as_str() {
            "FEmusic_new_releases_albums" => "new_releases",
            "FEmusic_moods_and_genres" => "moods_and_genres",
            "FEmusic_new_releases_videos" => "new_videos",
            id if id.starts_with("VLPL") => "top_songs",
            id if id.starts_with("VLOLA") => "trending",
            _ => continue,
        };
        let Some(&(_, title, layout, kind)) = SECTIONS.iter().find(|s| s.0 == key) else { continue };
        let (items, categories) = match key {
            "moods_and_genres" => (Vec::new(), categories(contents)),
            "new_releases" => (items(contents, "musicTwoRowItemRenderer", |d| Some(album(d)), kind), Vec::new()),
            "new_videos" => (items(contents, "musicTwoRowItemRenderer", video, kind), Vec::new()),
            _ => (items(contents, "musicResponsiveListItemRenderer", song_flat, kind), Vec::new()),
        };
        if items.is_empty() && categories.is_empty() {
            continue;
        }
        let section = json!({ "key": key, "title": title, "layout": layout, "items": items, "categories": categories });
        // ytmusicapi builds a mapping, so a repeated key keeps its first place.
        match found.iter_mut().find(|(k, _)| *k == key) {
            Some(slot) => slot.1 = section,
            None => found.push((key, section)),
        }
    }
    found.into_iter().map(|(_, section)| section).collect()
}
