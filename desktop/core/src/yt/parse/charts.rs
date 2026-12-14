//! Parser for the charts payloads.
//!
//! The carousels carry no machine-readable identity, so they are told apart by
//! their contents, as ytmusicapi does: playlist charts link to a `VL` id and
//! the artist chart is a list of responsive rows. The country list is bare
//! codes from the form's own options; YouTube names only the one it served.

use super::home::section_list;
use crate::nav;
use crate::yt::nav::{arr, browse_id, flex_column, str_of, thumbnails};
use serde_json::{json, Value};
use std::collections::HashSet;

/// YouTube's code for the global chart, the one option that is not a country.
pub const GLOBAL: &str = "ZZ";

/// Section titles, in the order YouTube draws them.
const TITLES: [(&str, &str); 5] =
    [("daily", "Daily"), ("weekly", "Weekly"), ("videos", "Top videos"), ("genres", "Genres"), ("languages", "Languages")];

pub fn country_code(country: Option<&str>) -> String {
    let code = country.unwrap_or("").trim().to_ascii_uppercase();
    if code.len() == 2 && code.chars().all(|c| c.is_ascii_alphabetic()) {
        code
    } else {
        GLOBAL.to_string()
    }
}

pub fn empty(country: &str) -> Value {
    json!({ "country": country, "countryName": "", "countries": [], "sections": [], "artists": [] })
}

fn countries(response: &Value, first: Option<&Value>) -> (Vec<String>, String) {
    let selected = first.and_then(|row| {
        str_of(nav!(
            row, "musicShelfRenderer", "subheaders", 0, "musicSideAlignedItemRenderer", "startItems", 0,
            "musicSortFilterButtonRenderer", "title", "runs", 0, "text"
        ))
    });
    let mut seen = HashSet::new();
    let codes = arr(nav!(response, "frameworkUpdates", "entityBatchUpdate", "mutations"))
        .iter()
        .filter_map(|m| str_of(nav!(m, "payload", "musicFormBooleanChoice", "opaqueToken")))
        .map(|code| code.trim().to_ascii_uppercase())
        .filter(|code| !code.is_empty() && seen.insert(code.clone()))
        .collect();
    (codes, selected.map(|s| s.trim().to_string()).unwrap_or_default())
}

fn playlist_rows(contents: &[Value]) -> Vec<Value> {
    let mut seen = HashSet::new();
    contents
        .iter()
        .filter_map(|row| {
            let data = row.get("musicTwoRowItemRenderer")?;
            let id = nav!(data, "title", "runs", 0).and_then(browse_id)?.get(2..)?.to_string();
            let title = str_of(nav!(data, "title", "runs", 0, "text"))?;
            if id.is_empty() || title.trim().is_empty() || !seen.insert(id.clone()) {
                return None;
            }
            Some(json!({ "title": title.trim(), "playlistId": id, "thumbnails": thumbnails(data), "description": "", "owned": false }))
        })
        .collect()
}

fn trend(icon: Option<&str>) -> Option<&'static str> {
    match icon? {
        "ARROW_DROP_UP" => Some("up"),
        "ARROW_DROP_DOWN" => Some("down"),
        "ARROW_CHART_NEUTRAL" => Some("neutral"),
        _ => None,
    }
}

/// The top-artist chart in rank order. A signed-out read carries no rank or
/// trend, so a row without them still lists.
fn artist_rows(contents: &[Value]) -> Vec<Value> {
    let mut seen = HashSet::new();
    contents
        .iter()
        .filter_map(|row| {
            let data = row.get("musicResponsiveListItemRenderer")?;
            let id = browse_id(data).filter(|id| !id.is_empty())?;
            let name = flex_column(data, 0).and_then(|c| str_of(nav!(c, "text", "runs", 0, "text")))?;
            if name.trim().is_empty() || !seen.insert(id.clone()) {
                return None;
            }
            let subscribers = flex_column(data, 1)
                .and_then(|c| str_of(nav!(c, "text", "runs", 0, "text")))
                .and_then(|s| s.split(' ').next().map(str::to_string))
                .filter(|s| !s.trim().is_empty());
            let index = nav!(data, "customIndexColumn", "musicCustomIndexColumnRenderer");
            let rank = index.and_then(|i| str_of(nav!(i, "text", "runs", 0, "text"))).map(|r| r.trim().to_string()).filter(|r| !r.is_empty());
            let trend = trend(index.and_then(|i| nav!(i, "icon", "iconType")).and_then(Value::as_str));
            Some(json!({
                "browseId": id, "name": name.trim(), "subscribers": subscribers,
                "thumbnails": thumbnails(data), "rank": rank, "trend": trend,
            }))
        })
        .collect()
}

pub fn charts(response: &Value, country: &str) -> Value {
    let rows = arr(section_list(response).and_then(|s| s.get("contents")));
    let (countries, country_name) = countries(response, rows.first());
    let carousels: Vec<&[Value]> = rows
        .iter()
        .skip(1)
        .filter_map(|row| nav!(row, "musicCarouselShelfRenderer", "contents").and_then(Value::as_array))
        .filter(|c| !c.is_empty())
        .map(Vec::as_slice)
        .collect();
    let playlist_carousels: Vec<&[Value]> = carousels
        .iter()
        .copied()
        .filter(|c| nav!(&c[0], "musicTwoRowItemRenderer", "title", "runs", 0).and_then(browse_id).is_some_and(|id| id.starts_with("VL")))
        .collect();
    let artists = carousels.iter().find(|c| c[0].get("musicResponsiveListItemRenderer").is_some()).map(|c| artist_rows(c));

    let mut names = vec!["videos"];
    match country {
        "US" => names.push("genres"),
        "IN" => names.push("languages"),
        _ => {}
    }
    // A premium session gets daily and weekly carousels where a free one has
    // the single "videos" one.
    if playlist_carousels.len() > names.len() {
        names.splice(0..1, ["daily", "weekly"]);
    }
    // YouTube omits categories unpredictably, so a trailing name can go unused.
    let mut lists: Vec<(&str, Vec<Value>)> = names.into_iter().zip(playlist_carousels).map(|(n, c)| (n, playlist_rows(c))).collect();
    let sections: Vec<Value> = TITLES
        .iter()
        .filter_map(|(key, title)| {
            let index = lists.iter().position(|(n, _)| n == key)?;
            let (_, playlists) = lists.swap_remove(index);
            (!playlists.is_empty()).then(|| json!({ "key": key, "title": title, "playlists": playlists }))
        })
        .collect();
    json!({
        "country": country,
        "countryName": country_name,
        "countries": countries,
        "sections": sections,
        "artists": artists.unwrap_or_default(),
    })
}
