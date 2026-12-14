//! Parser for the moods payloads.
//!
//! ytmusicapi's `get_mood_categories` drops the tile color: the art is a solid
//! `leftStripeColor` on the button renderer, not a thumbnail. Reading the
//! browse response here keeps it, so the UI can draw the tile YouTube draws.

use super::home::{playlist, section_list};
use crate::nav;
use crate::yt::nav::{arr, str_of};
use serde_json::{json, Value};
use std::collections::HashSet;

pub const BROWSE_ID: &str = "FEmusic_moods_and_genres";
pub const CATEGORY_BROWSE_ID: &str = "FEmusic_moods_and_genres_category";

/// An ARGB integer with an opaque alpha (4290018303 is `#b47bff`).
fn color(value: Option<&Value>) -> Option<String> {
    let value = value?.as_u64().filter(|v| *v > 0)?;
    Some(format!("#{:06x}", value & 0xFF_FFFF))
}

fn category(item: &Value) -> Option<Value> {
    let button = item.get("musicNavigationButtonRenderer")?;
    let title = str_of(nav!(button, "buttonText", "runs", 0, "text")).filter(|t| !t.trim().is_empty())?;
    let params = str_of(nav!(button, "clickCommand", "browseEndpoint", "params")).filter(|p| !p.is_empty())?;
    let solid = button.get("solid");
    let color = solid.and_then(|s| color(s.get("leftStripeColor")).or_else(|| color(s.get("rightStripeColor"))));
    Some(json!({ "title": title.trim(), "params": params, "color": color }))
}

/// The Moods & genres sections in YouTube's order, with their tile colors.
pub fn sections(response: &Value) -> Vec<Value> {
    arr(section_list(response).and_then(|s| s.get("contents")))
        .iter()
        .filter_map(|row| {
            let grid = row.get("gridRenderer")?;
            let title = str_of(nav!(grid, "header", "gridHeaderRenderer", "title", "runs", 0, "text")).filter(|t| !t.trim().is_empty())?;
            let categories: Vec<Value> = arr(grid.get("items")).iter().filter_map(category).collect();
            (!categories.is_empty()).then(|| json!({ "title": title.trim(), "categories": categories }))
        })
        .collect()
}

/// One category's playlists in `PlaylistSummary` shape. YouTube repeats a
/// playlist across a category's shelves and the card keys by `playlistId`, so
/// the first row for an id is kept, in YouTube's order.
pub fn playlists(response: &Value) -> Vec<Value> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for section in arr(section_list(response).and_then(|s| s.get("contents"))) {
        let rows = section
            .get("gridRenderer")
            .and_then(|g| g.get("items"))
            .or_else(|| nav!(section, "musicCarouselShelfRenderer", "contents"))
            .or_else(|| nav!(section, "musicImmersiveCarouselShelfRenderer", "contents"));
        for row in arr(rows) {
            let Some(parsed) = row.get("musicTwoRowItemRenderer").and_then(playlist) else { continue };
            let Some(id) = parsed.get("playlistId").and_then(Value::as_str).filter(|id| !id.is_empty()) else { continue };
            let Some(title) = parsed.get("title").and_then(Value::as_str).map(str::trim).filter(|t| !t.is_empty()) else { continue };
            if !seen.insert(id.to_string()) {
                continue;
            }
            let mut summary = json!({
                "title": title,
                "playlistId": id,
                "thumbnails": parsed.get("thumbnails").cloned().unwrap_or(json!([])),
                "description": parsed.get("description").and_then(Value::as_str).unwrap_or(""),
                "owned": parsed.get("owned").and_then(Value::as_bool).unwrap_or(false),
            });
            if let Some(count) = parsed.get("count").and_then(Value::as_str).filter(|c| !c.trim().is_empty()) {
                summary["count"] = json!(count);
            }
            out.push(summary);
        }
    }
    out
}
