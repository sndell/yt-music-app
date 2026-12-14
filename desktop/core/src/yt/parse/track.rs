//! One song row (`musicResponsiveListItemRenderer`) as the page's `Track`.
//!
//! A port of ytmusicapi's `parse_playlist_item`: the columns are recognised by
//! what they link to, because their order differs between playlists, the
//! library, history, uploads and albums.

use crate::nav;
use crate::yt::nav::{self as n, RunKind};
use serde_json::{json, Value};

#[derive(Default, Clone, Copy)]
pub struct TrackOptions {
    /// Album track lists use fixed columns: title, artist, (plays).
    pub album: bool,
    /// Collaborative playlists put duration between artist and album.
    pub collaborative: bool,
}

pub fn parse_tracks(items: &[Value], options: TrackOptions) -> Vec<Value> {
    items
        .iter()
        .filter_map(|item| item.get("musicResponsiveListItemRenderer"))
        .filter_map(|data| parse_track(data, options))
        .collect()
}

pub fn parse_track(data: &Value, options: TrackOptions) -> Option<Value> {
    let mut video_id: Option<String> = None;
    let mut set_video_id: Option<String> = None;
    for item in n::arr(nav!(data, "menu", "menuRenderer", "items")) {
        if let Some(edit) = nav!(item, "menuServiceItemRenderer", "serviceEndpoint", "playlistEditEndpoint") {
            set_video_id = n::str_of(nav!(edit, "actions", 0, "setVideoId"));
            video_id = n::str_of(nav!(edit, "actions", 0, "removedVideoId"));
        }
    }
    let (in_library, _) = n::menu_library(data);

    let mut like = None;
    if let Some(play) = nav!(data, "overlay", "musicItemThumbnailOverlayRenderer", "content", "musicPlayButtonRenderer", "playNavigationEndpoint") {
        if let Some(id) = n::str_of(nav!(play, "watchEndpoint", "videoId")) {
            video_id = Some(id);
        }
        like = n::menu_like_status(data);
    }
    // Some rows (history, uploads) carry the id only on the title link.
    let is_available = data.get("musicItemRendererDisplayPolicy").and_then(Value::as_str)
        != Some("MUSIC_ITEM_RENDERER_DISPLAY_POLICY_GREY_OUT");
    let preset = !is_available || options.album;

    let mut title_index = preset.then_some(0usize);
    let mut artist_index = preset.then_some(1usize);
    let mut album_index = if options.collaborative { Some(3) } else if preset { Some(2) } else { None };
    let mut duration_index = None;
    let mut user_channels = Vec::new();
    let mut unrecognized = None;

    let columns = n::arr(data.get("flexColumns")).len();
    for index in 0..columns {
        let Some(column) = n::flex_column(data, index) else { continue };
        let run = nav!(column, "text", "runs", 0);
        let endpoint = run.and_then(|r| r.get("navigationEndpoint"));
        let Some(endpoint) = endpoint else {
            if let Some(run) = run.filter(|r| r.get("text").is_some()) {
                if matches!(n::parse_run(run), RunKind::Duration(_)) {
                    duration_index = Some(index);
                } else if unrecognized.is_none() {
                    unrecognized = Some(index);
                }
            }
            continue;
        };
        if endpoint.get("watchEndpoint").is_some() {
            title_index = Some(index);
            if video_id.is_none() {
                video_id = n::str_of(nav!(endpoint, "watchEndpoint", "videoId"));
            }
        } else if endpoint.get("browseEndpoint").is_some() {
            let page = n::str_of(nav!(
                endpoint,
                "browseEndpoint",
                "browseEndpointContextSupportedConfigs",
                "browseEndpointContextMusicConfig",
                "pageType"
            ));
            match page.as_deref() {
                Some("MUSIC_PAGE_TYPE_ARTIST") | Some("MUSIC_PAGE_TYPE_UNKNOWN") => artist_index = Some(index),
                Some("MUSIC_PAGE_TYPE_ALBUM") | Some("MUSIC_PAGE_TYPE_AUDIOBOOK") => album_index = Some(index),
                Some("MUSIC_PAGE_TYPE_USER_CHANNEL") => user_channels.push(index),
                Some("MUSIC_PAGE_TYPE_NON_MUSIC_AUDIO_TRACK_PAGE") => title_index = Some(index),
                _ => {}
            }
        }
    }
    if artist_index.is_none() {
        artist_index = unrecognized.or_else(|| user_channels.last().copied());
    }

    let title = title_index.and_then(|i| n::flex_runs(data, i).first()).and_then(|r| r.get("text")).and_then(Value::as_str).unwrap_or("").to_string();
    if title == "Song deleted" {
        return None;
    }
    let artists: Vec<Value> = artist_index
        .map(|i| n::artists_from_runs(n::flex_runs(data, i)))
        .unwrap_or_default();
    let album = album_index.and_then(|i| {
        let column = n::flex_column(data, i)?;
        let name = n::text(column.get("text"));
        if name.is_empty() {
            return None;
        }
        Some(json!({ "name": name, "id": n::browse_id(nav!(column, "text", "runs", 0)?) }))
    });
    let views = if options.album { n::flex_text(data, 2) } else { None };

    let mut duration = duration_index.and_then(|i| n::flex_text(data, i));
    if let Some(fixed) = n::fixed_column(data, 0) {
        let t = n::text(fixed.get("text"));
        if !t.is_empty() {
            duration = Some(t);
        }
    }
    let duration = duration.unwrap_or_default();
    let duration_seconds = n::parse_duration(&duration).unwrap_or(0);

    let video_type = n::str_of(nav!(
        data, "menu", "menuRenderer", "items", 0, "menuNavigationItemRenderer", "navigationEndpoint",
        "watchEndpoint", "watchEndpointMusicSupportedConfigs", "watchEndpointMusicConfig", "musicVideoType"
    ))
    .or_else(|| {
        title_index
            .and_then(|i| nav!(n::flex_column(data, i)?, "text", "runs", 0, "navigationEndpoint"))
            .and_then(n::video_type_of)
    })
    .unwrap_or_else(|| "MUSIC_VIDEO_TYPE_ATV".into());

    let mut track = json!({
        "videoId": video_id?,
        "title": title,
        "artists": artists,
        "album": album,
        "likeStatus": like.unwrap_or_else(|| "INDIFFERENT".into()),
        "inLibrary": in_library,
        "thumbnails": n::thumbnails(data),
        "isAvailable": is_available,
        "isExplicit": n::is_explicit(data),
        "videoType": video_type,
        "views": views.as_deref().and_then(view_count),
        "duration": duration,
        "durationSeconds": duration_seconds,
        "setVideoId": set_video_id.unwrap_or_default(),
    });
    if options.album {
        let number = n::text(data.get("index")).parse::<i64>().ok();
        track["trackNumber"] = json!(number);
    }
    Some(track)
}

/// "1.2M plays" → 1200000. Albums list plays per track.
pub fn view_count(text: &str) -> Option<i64> {
    let head = text.split_whitespace().next()?;
    let (number, scale) = match head.chars().last()? {
        'K' | 'k' => (&head[..head.len() - 1], 1e3),
        'M' => (&head[..head.len() - 1], 1e6),
        'B' => (&head[..head.len() - 1], 1e9),
        _ => (head, 1.0),
    };
    let number: f64 = number.replace(',', "").parse().ok()?;
    Some((number * scale) as i64)
}
