//! Parser for the related payloads.
//!
//! A song with nothing related answers with a `messageRenderer` ("No extra
//! content available") and no section list, which is an empty tab rather than
//! an error. Rows map to the Home card; the about-the-artist block becomes one
//! text row so every section has the same shape. YouTube repeats rows within a
//! section, so they are kept once per primary id, in YouTube's order.

use super::home::{home_item, mixed_content};
use crate::nav;
use crate::yt::nav::arr;
use serde_json::{json, Value};
use std::collections::HashSet;

fn text_item(text: &str) -> Value {
    json!({
        "kind": "text", "title": text.trim(), "subtitle": "", "artists": [], "thumbnails": [],
        "videoId": null, "playlistId": null, "browseId": null, "explicit": false,
    })
}

fn row_key(item: &Value) -> Option<String> {
    ["videoId", "playlistId", "browseId"]
        .iter()
        .find_map(|field| item.get(*field).and_then(Value::as_str).filter(|v| !v.is_empty()).map(|v| format!("{field}:{v}")))
}

pub fn sections(response: &Value) -> Vec<Value> {
    let rows = arr(nav!(response, "contents", "sectionListRenderer", "contents"));
    mixed_content(rows)
        .iter()
        .filter_map(|section| {
            let title = section.get("title").and_then(Value::as_str).map(str::trim).filter(|t| !t.is_empty())?;
            let items: Vec<Value> = match section.get("contents") {
                Some(Value::String(text)) if !text.trim().is_empty() => vec![text_item(text)],
                Some(Value::Array(contents)) => {
                    let mut seen = HashSet::new();
                    contents
                        .iter()
                        .filter_map(home_item)
                        .filter(|item| row_key(item).is_none_or(|key| seen.insert(key)))
                        .collect()
                }
                _ => Vec::new(),
            };
            (!items.is_empty()).then(|| json!({ "title": title, "items": items }))
        })
        .collect()
}
