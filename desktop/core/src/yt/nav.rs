//! Walking YouTube's renderer trees.
//!
//! `nav!(value, "contents", 0, "musicShelfRenderer")` returns `Option<&Value>`
//! and never panics; every parser is written against these helpers so a shape
//! YouTube moved costs one missing field, not the whole payload.

use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::{json, Value};

pub enum Seg<'a> {
    Key(&'a str),
    Index(usize),
}

impl<'a> From<&'a str> for Seg<'a> {
    fn from(k: &'a str) -> Self {
        Seg::Key(k)
    }
}

impl From<i32> for Seg<'_> {
    fn from(i: i32) -> Self {
        Seg::Index(i as usize)
    }
}

pub fn at<'v>(value: &'v Value, path: &[Seg]) -> Option<&'v Value> {
    let mut node = value;
    for seg in path {
        node = match seg {
            Seg::Key(k) => node.get(*k)?,
            Seg::Index(i) => node.get(*i)?,
        };
    }
    Some(node)
}

#[macro_export]
macro_rules! nav {
    ($value:expr $(, $seg:expr)* $(,)?) => {
        $crate::yt::nav::at($value, &[$($crate::yt::nav::Seg::from($seg)),*])
    };
}

/// `nav!` that reads a string.
#[macro_export]
macro_rules! nav_str {
    ($value:expr $(, $seg:expr)* $(,)?) => {
        $crate::nav!($value $(, $seg)*).and_then(|v| v.as_str())
    };
}

pub fn str_of(value: Option<&Value>) -> Option<String> {
    value.and_then(Value::as_str).map(str::to_string)
}

/// The array at a node, or an empty slice.
pub fn arr(value: Option<&Value>) -> &[Value] {
    value.and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[])
}

/// Text of a `{runs: [...]}` or `{simpleText}` node, runs joined.
pub fn text(value: Option<&Value>) -> String {
    let Some(value) = value else { return String::new() };
    if let Some(simple) = value.get("simpleText").and_then(Value::as_str) {
        return simple.to_string();
    }
    if let Some(content) = value.get("content").and_then(Value::as_str) {
        return content.to_string();
    }
    arr(value.get("runs")).iter().filter_map(|r| r.get("text").and_then(Value::as_str)).collect()
}

pub fn runs(value: Option<&Value>) -> &[Value] {
    arr(value.and_then(|v| v.get("runs")))
}

/// The thumbnail list under any of the wrappers YouTube uses.
pub fn thumbnails(node: &Value) -> Value {
    const PATHS: &[&[&str]] = &[
        &["thumbnail", "musicThumbnailRenderer", "thumbnail", "thumbnails"],
        &["thumbnailRenderer", "musicThumbnailRenderer", "thumbnail", "thumbnails"],
        &["thumbnail", "croppedSquareThumbnailRenderer", "thumbnail", "thumbnails"],
        &["thumbnailRenderer", "croppedSquareThumbnailRenderer", "thumbnail", "thumbnails"],
        &["musicThumbnailRenderer", "thumbnail", "thumbnails"],
        &["croppedSquareThumbnailRenderer", "thumbnail", "thumbnails"],
        &["thumbnail", "thumbnails"],
        &["thumbnails"],
    ];
    for path in PATHS {
        let mut cur = Some(node);
        for key in *path {
            cur = cur.and_then(|c| c.get(*key));
        }
        if let Some(list) = cur.and_then(Value::as_array) {
            return clean_thumbnails(list);
        }
    }
    json!([])
}

pub fn clean_thumbnails(list: &[Value]) -> Value {
    Value::Array(
        list.iter()
            .filter_map(|t| {
                let url = t.get("url")?.as_str()?;
                let url = if url.starts_with("//") { format!("https:{url}") } else { url.to_string() };
                Some(json!({
                    "url": url,
                    "width": t.get("width").and_then(Value::as_i64).unwrap_or(0),
                    "height": t.get("height").and_then(Value::as_i64).unwrap_or(0),
                }))
            })
            .collect(),
    )
}

/// Column `index` of a `musicResponsiveListItemRenderer`, if it has runs.
pub fn flex_column(item: &Value, index: usize) -> Option<&Value> {
    let column = item.get("flexColumns")?.get(index)?.get("musicResponsiveListItemFlexColumnRenderer")?;
    column.get("text")?.get("runs")?;
    Some(column)
}

pub fn fixed_column(item: &Value, index: usize) -> Option<&Value> {
    let column = item.get("fixedColumns")?.get(index)?.get("musicResponsiveListItemFixedColumnRenderer")?;
    column.get("text")?;
    Some(column)
}

pub fn flex_text(item: &Value, index: usize) -> Option<String> {
    flex_column(item, index).map(|c| text(c.get("text")))
}

pub fn flex_runs(item: &Value, index: usize) -> &[Value] {
    flex_column(item, index).map(|c| runs(c.get("text"))).unwrap_or(&[])
}

pub fn browse_id(node: &Value) -> Option<String> {
    str_of(nav!(node, "navigationEndpoint", "browseEndpoint", "browseId"))
}

pub fn page_type(node: &Value) -> Option<String> {
    str_of(nav!(
        node,
        "navigationEndpoint",
        "browseEndpoint",
        "browseEndpointContextSupportedConfigs",
        "browseEndpointContextMusicConfig",
        "pageType"
    ))
}

pub fn watch_video_id(endpoint_owner: &Value) -> Option<String> {
    str_of(nav!(endpoint_owner, "navigationEndpoint", "watchEndpoint", "videoId"))
}

pub fn video_type_of(endpoint: &Value) -> Option<String> {
    str_of(nav!(endpoint, "watchEndpoint", "watchEndpointMusicSupportedConfigs", "watchEndpointMusicConfig", "musicVideoType"))
}

pub fn parse_duration(text: &str) -> Option<i64> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    let mut seconds = 0i64;
    for part in text.split(':') {
        if part.is_empty() || !part.chars().all(|c| c.is_ascii_digit()) {
            return None;
        }
        seconds = seconds * 60 + part.parse::<i64>().ok()?;
    }
    Some(seconds)
}

pub fn format_duration(seconds: i64) -> String {
    let (h, m, s) = (seconds / 3600, (seconds % 3600) / 60, seconds % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// "1 hour, 3 minutes" style for collection totals.
pub fn format_total(seconds: i64) -> String {
    let (h, m) = (seconds / 3600, (seconds % 3600) / 60);
    match (h, m) {
        (0, m) => format!("{m} minute{}", if m == 1 { "" } else { "s" }),
        (h, 0) => format!("{h} hour{}", if h == 1 { "" } else { "s" }),
        (h, m) => format!("{h} hour{}, {m} minute{}", if h == 1 { "" } else { "s" }, if m == 1 { "" } else { "s" }),
    }
}

static DURATION_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"^(\d+:)*\d+:\d+$").unwrap());
static YEAR_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"^\d{4}$").unwrap());
static VIEWS_PREFIX: Lazy<Regex> = Lazy::new(|| Regex::new(r"^\D*?[\s:\x{ff1a}\x{200e}-\x{200f}\x{202a}-\x{202e}]").unwrap());
static LATIN: Lazy<Regex> = Lazy::new(|| Regex::new(r"[a-zA-Z]").unwrap());

pub fn parse_views(text: &str) -> Option<String> {
    let mut text = text.to_string();
    let mut prefixed = false;
    if !LATIN.is_match(&text) {
        let replaced = VIEWS_PREFIX.replace(&text, "").to_string();
        prefixed = replaced != text;
        text = replaced;
    }
    if !text.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        return None;
    }
    if !prefixed && text.is_ascii() && !text.contains(' ') {
        return None;
    }
    let head: Vec<&str> = text.split(' ').next().unwrap_or("").split('\u{a0}').collect();
    Some(head.iter().take(2).cloned().collect::<Vec<_>>().join("\u{a0}"))
}

/// What one byline run is.
pub enum RunKind {
    Album { name: String, id: Option<String> },
    Artist { name: String, id: Option<String> },
    Duration(String),
    Year(String),
    Views(String),
}

pub fn parse_run(run: &Value) -> RunKind {
    let text = run.get("text").and_then(Value::as_str).unwrap_or("").to_string();
    if run.get("navigationEndpoint").is_some() {
        let id = browse_id(run);
        if id.as_deref().is_some_and(|i| i.starts_with("MPRE") || i.contains("release_detail")) {
            return RunKind::Album { name: text, id };
        }
        return RunKind::Artist { name: text, id };
    }
    if DURATION_RE.is_match(&text) {
        return RunKind::Duration(text);
    }
    if YEAR_RE.is_match(&text) {
        return RunKind::Year(text);
    }
    if let Some(views) = parse_views(&text) {
        return RunKind::Views(views);
    }
    RunKind::Artist { name: text, id: None }
}

#[derive(Debug, Default, Clone)]
pub struct SongRuns {
    pub artists: Vec<Value>,
    pub album: Option<Value>,
    pub views: Option<String>,
    pub duration: Option<String>,
    pub duration_seconds: Option<i64>,
    pub year: Option<String>,
}

fn is_separator(run: &Value) -> bool {
    run.get("text").and_then(Value::as_str) == Some(" • ")
}

/// ytmusicapi's `parse_song_runs`: even runs are data, odd ones separators.
pub fn parse_song_runs(runs: &[Value], skip_type_spec: bool) -> SongRuns {
    let mut runs = runs;
    if skip_type_spec
        && runs.len() > 2
        && runs[0].get("navigationEndpoint").is_none()
        && matches!(parse_run(&runs[0]), RunKind::Artist { .. })
        && is_separator(&runs[1])
        && !matches!(parse_run(&runs[2]), RunKind::Album { .. })
    {
        runs = &runs[2..];
    }
    let mut out = SongRuns::default();
    for (i, run) in runs.iter().enumerate() {
        if i % 2 == 1 {
            continue;
        }
        match parse_run(run) {
            RunKind::Album { name, id } => out.album = Some(json!({ "name": name, "id": id })),
            RunKind::Artist { name, id } => out.artists.push(json!({ "name": name, "id": id })),
            RunKind::Views(v) => out.views = Some(v),
            RunKind::Duration(d) => {
                out.duration_seconds = parse_duration(&d);
                out.duration = Some(d);
            }
            RunKind::Year(y) => out.year = Some(y),
        }
    }
    out
}

/// Artist runs before the first " • ", every other run (the separators " & " and ", " sit between).
pub fn artists_from_runs(runs: &[Value]) -> Vec<Value> {
    let end = runs.iter().position(is_separator).unwrap_or(runs.len());
    runs[..end]
        .iter()
        .step_by(2)
        .filter_map(|r| {
            let name = r.get("text")?.as_str()?.to_string();
            Some(json!({ "name": name, "id": browse_id(r) }))
        })
        .collect()
}

pub fn joined_names(people: &[Value]) -> String {
    people.iter().filter_map(|p| p.get("name").and_then(Value::as_str)).collect::<Vec<_>>().join(", ")
}

/// Whether a renderer carries the "E" badge.
pub fn is_explicit(node: &Value) -> bool {
    let badges = arr(node.get("badges")).iter().chain(arr(node.get("subtitleBadges")));
    for badge in badges {
        let icon = nav_str!(badge, "musicInlineBadgeRenderer", "icon", "iconType");
        if icon == Some("MUSIC_EXPLICIT_BADGE") {
            return true;
        }
        if nav_str!(badge, "musicInlineBadgeRenderer", "accessibilityData", "accessibilityData", "label") == Some("Explicit") {
            return true;
        }
    }
    false
}

/// Like status shown by a menu's top-level like button, if any.
pub fn menu_like_status(item: &Value) -> Option<String> {
    str_of(nav!(item, "menu", "menuRenderer", "topLevelButtons", 0, "likeButtonRenderer", "likeStatus"))
}

/// Library state and feedback tokens from a song's context menu.
pub fn menu_library(item: &Value) -> (bool, Option<Value>) {
    let mut in_library = false;
    let mut tokens = None;
    for entry in arr(nav!(item, "menu", "menuRenderer", "items")) {
        let Some(menu) = entry.get("toggleMenuServiceItemRenderer") else { continue };
        let icon = nav_str!(menu, "defaultIcon", "iconType");
        let token = |key: &str| str_of(nav!(menu, key, "feedbackEndpoint", "feedbackToken"));
        let toggled = menu.get("isToggled").and_then(Value::as_bool).unwrap_or(false);
        match icon {
            Some("BOOKMARK_BORDER") | Some("LIBRARY_ADD") => {
                in_library = toggled;
                tokens = Some(json!({"add": token("defaultServiceEndpoint"), "remove": token("toggledServiceEndpoint")}));
            }
            Some("BOOKMARK") | Some("LIBRARY_SAVED") | Some("LIBRARY_REMOVE") => {
                in_library = true;
                tokens = Some(json!({"add": token("toggledServiceEndpoint"), "remove": token("defaultServiceEndpoint")}));
            }
            _ => {}
        }
    }
    (in_library, tokens)
}

/// shuffle and radio playlist ids from an item's menu.
pub fn menu_watch_ids(item: &Value) -> (Option<String>, Option<String>) {
    let mut shuffle = None;
    let mut radio = None;
    for entry in arr(nav!(item, "menu", "menuRenderer", "items")) {
        let Some(nav_item) = entry.get("menuNavigationItemRenderer") else { continue };
        let id = str_of(nav!(nav_item, "navigationEndpoint", "watchPlaylistEndpoint", "playlistId"))
            .or_else(|| str_of(nav!(nav_item, "navigationEndpoint", "watchEndpoint", "playlistId")));
        match nav_str!(nav_item, "icon", "iconType") {
            Some("MUSIC_SHUFFLE") => shuffle = id,
            Some("MIX") => radio = id,
            _ => {}
        }
    }
    (shuffle, radio)
}

/// Continuation token of a shelf, either the old `continuations` list or a
/// trailing `continuationItemRenderer`.
pub fn continuation_token(node: &Value) -> Option<String> {
    if let Some(t) = str_of(nav!(node, "continuations", 0, "nextContinuationData", "continuation")) {
        return Some(t);
    }
    let items = node.get("contents").or_else(|| node.get("items")).or_else(|| node.get("continuationItems"));
    let last = arr(items).last()?;
    str_of(nav!(last, "continuationItemRenderer", "continuationEndpoint", "continuationCommand", "token"))
}

/// Depth-first search for every object under `key`.
pub fn find_all<'v>(value: &'v Value, key: &str, out: &mut Vec<&'v Value>) {
    match value {
        Value::Object(map) => {
            for (k, v) in map {
                if k == key {
                    out.push(v);
                }
                find_all(v, key, out);
            }
        }
        Value::Array(list) => list.iter().for_each(|v| find_all(v, key, out)),
        _ => {}
    }
}

pub fn find_first<'v>(value: &'v Value, key: &str) -> Option<&'v Value> {
    match value {
        Value::Object(map) => {
            if let Some(v) = map.get(key) {
                return Some(v);
            }
            map.values().find_map(|v| find_first(v, key))
        }
        Value::Array(list) => list.iter().find_map(|v| find_first(v, key)),
        _ => None,
    }
}

/// Integer from text like "1,234 songs" or "25".
pub fn leading_int(text: &str) -> Option<i64> {
    let digits: String = text.chars().take_while(|c| c.is_ascii_digit() || *c == ',' || *c == '.' || *c == '\u{a0}' || *c == ' ')
        .filter(|c| c.is_ascii_digit()).collect();
    digits.parse().ok()
}
