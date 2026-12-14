//! The `next` endpoint: the queue's playlist panel (ytmusicapi's
//! `parse_watch_playlist`), the tab browse ids, the tuner chips, and the like
//! state and year the player reads for the playing song.

use crate::{nav, nav_str};
use crate::yt::nav::{self as n};
use serde_json::{json, Map, Value};

const LIKE_STATUSES: [&str; 3] = ["LIKE", "DISLIKE", "INDIFFERENT"];

pub fn watch_next_renderer(response: &Value) -> Option<&Value> {
    nav!(response, "contents", "singleColumnMusicWatchNextResultsRenderer", "tabbedRenderer", "watchNextTabbedResultsRenderer")
}

/// The `playlistPanelRenderer` of a first `next` answer.
pub fn playlist_panel(renderer: &Value) -> Option<&Value> {
    nav!(renderer, "tabs", 0, "tabRenderer", "content", "musicQueueRenderer", "content", "playlistPanelRenderer")
}

/// The lyrics and related browse ids, from the tabs beside the queue.
pub fn tab_browse_ids(renderer: &Value) -> (Option<String>, Option<String>) {
    let (mut lyrics, mut related) = (None, None);
    for tab in n::arr(renderer.get("tabs")) {
        let Some(tab) = tab.get("tabRenderer") else { continue };
        if tab.get("unselectable").is_some() {
            continue;
        }
        let Some(endpoint) = nav!(tab, "endpoint", "browseEndpoint") else { continue };
        let page = nav_str!(endpoint, "browseEndpointContextSupportedConfigs", "browseEndpointContextMusicConfig", "pageType");
        let id = n::str_of(endpoint.get("browseId"));
        match page {
            Some("MUSIC_PAGE_TYPE_TRACK_LYRICS") => lyrics = id,
            Some("MUSIC_PAGE_TYPE_TRACK_RELATED") => related = id,
            _ => {}
        }
    }
    (lyrics, related)
}

/// The playlist id of the first plain panel row, which names the queue.
pub fn panel_playlist_id(contents: &[Value]) -> Option<String> {
    contents.iter().find_map(|x| n::str_of(nav!(x, "playlistPanelVideoRenderer", "navigationEndpoint", "watchEndpoint", "playlistId")).filter(|s| !s.is_empty()))
}

pub fn parse_watch_tracks(contents: &[Value]) -> Vec<Value> {
    let mut tracks = Vec::new();
    for result in contents {
        let (data, counterpart) = match result.get("playlistPanelVideoWrapperRenderer") {
            Some(wrapper) => (
                nav!(wrapper, "primaryRenderer", "playlistPanelVideoRenderer"),
                nav!(wrapper, "counterpart", 0, "counterpartRenderer", "playlistPanelVideoRenderer"),
            ),
            None => (result.get("playlistPanelVideoRenderer"), None),
        };
        let Some(data) = data else { continue };
        if data.get("unplayableText").is_some() {
            continue;
        }
        let Some(mut track) = parse_watch_track(data) else { continue };
        if let Some(other) = counterpart.and_then(parse_watch_track) {
            track.insert("counterpart".into(), Value::Object(other));
        }
        tracks.push(Value::Object(track));
    }
    tracks
}

fn parse_watch_track(data: &Value) -> Option<Map<String, Value>> {
    let video_id = n::str_of(data.get("videoId"))?;
    let mut like_status = Value::Null;
    for item in n::arr(nav!(data, "menu", "menuRenderer", "items")) {
        // The toggle's default action is the one it would take, so a "like"
        // action means the song is not liked yet.
        match nav_str!(item, "toggleMenuServiceItemRenderer", "defaultServiceEndpoint", "likeEndpoint", "status") {
            Some("LIKE") => like_status = json!("INDIFFERENT"),
            Some("INDIFFERENT") => like_status = json!("LIKE"),
            _ => {}
        }
    }
    let mut track = Map::new();
    track.insert("videoId".into(), json!(video_id));
    track.insert("title".into(), json!(n::str_of(nav!(data, "title", "runs", 0, "text"))));
    track.insert("length".into(), json!(n::str_of(nav!(data, "lengthText", "runs", 0, "text"))));
    track.insert(
        "thumbnail".into(),
        nav!(data, "thumbnail", "thumbnails").and_then(Value::as_array).map(|t| n::clean_thumbnails(t)).unwrap_or(Value::Null),
    );
    track.insert("likeStatus".into(), like_status);
    track.insert("videoType".into(), json!(data.get("navigationEndpoint").and_then(n::video_type_of)));
    for key in ["inLibrary", "feedbackTokens", "pinnedToListenAgain", "listenAgainFeedbackTokens"] {
        track.insert(key.into(), Value::Null);
    }
    track.extend(song_menu_data(data));

    if let Some(byline) = data.get("longBylineText") {
        let info = n::parse_song_runs(n::runs(Some(byline)), false);
        if !info.artists.is_empty() {
            track.insert("artists".into(), json!(info.artists));
        }
        if let Some(album) = info.album {
            track.insert("album".into(), album);
        }
        if let Some(views) = info.views {
            track.insert("views".into(), json!(views));
        }
        if let Some(duration) = info.duration {
            track.insert("duration".into(), json!(duration));
            track.insert("duration_seconds".into(), json!(info.duration_seconds));
        }
        if let Some(year) = info.year {
            track.insert("year".into(), json!(year));
        }
    }
    Some(track)
}

/// ytmusicapi's `parse_song_menu_data`: library and listen-again state with
/// their feedback tokens. A row with no menu reports nothing.
fn song_menu_data(data: &Value) -> Map<String, Value> {
    let mut out = Map::new();
    if data.get("menu").is_none() {
        return out;
    }
    for item in n::arr(nav!(data, "menu", "menuRenderer", "items")) {
        let Some(menu) = item.get("toggleMenuServiceItemRenderer").or_else(|| item.get("menuServiceItemRenderer")) else { continue };
        out.entry("inLibrary").or_insert(json!(false));
        out.entry("pinnedToListenAgain").or_insert(json!(false));
        let icon = nav_str!(menu, "defaultIcon", "iconType").or_else(|| nav_str!(menu, "icon", "iconType"));
        let token = |endpoint: &str| json!(n::str_of(nav!(menu, endpoint, "feedbackEndpoint", "feedbackToken")));
        let toggled = menu.get("isToggled").and_then(Value::as_bool).unwrap_or(false);
        match icon {
            Some("KEEP") => {
                out.insert("pinnedToListenAgain".into(), json!(toggled));
                out.insert("listenAgainFeedbackTokens".into(), json!({ "pin": token("defaultServiceEndpoint"), "unpin": token("toggledServiceEndpoint") }));
            }
            Some("KEEP_OFF") => {
                out.insert("pinnedToListenAgain".into(), json!(true));
                out.insert("listenAgainFeedbackTokens".into(), json!({ "pin": token("toggledServiceEndpoint"), "unpin": token("defaultServiceEndpoint") }));
            }
            Some("BOOKMARK_BORDER") => {
                out.insert("inLibrary".into(), json!(toggled));
                out.insert("feedbackTokens".into(), json!({ "add": token("defaultServiceEndpoint"), "remove": token("toggledServiceEndpoint") }));
            }
            Some("BOOKMARK") => {
                out.insert("inLibrary".into(), json!(true));
                out.insert("feedbackTokens".into(), json!({ "add": token("toggledServiceEndpoint"), "remove": token("defaultServiceEndpoint") }));
            }
            _ => {}
        }
    }
    out
}

/// The panel continuation token. A playlist pages with `nextContinuationData`,
/// a radio with `nextRadioContinuationData`.
pub fn panel_token(panel: &Value, radio: bool) -> Option<String> {
    let key = if radio { "nextRadioContinuationData" } else { "nextContinuationData" };
    n::str_of(nav!(panel, "continuations", 0, key, "continuation"))
}

/// The like state the player shows for one video. The watch rows' own like
/// state cannot be used: ytmusicapi documents that its INDIFFERENT can also
/// mean a dislike.
pub fn like_status_in(payload: &Value, video_id: &str) -> Option<String> {
    let mut buttons = Vec::new();
    n::find_all(payload, "likeButtonRenderer", &mut buttons);
    buttons.into_iter().find_map(|button| {
        let status = button.get("likeStatus")?.as_str()?;
        (nav_str!(button, "target", "videoId") == Some(video_id) && LIKE_STATUSES.contains(&status)).then(|| status.to_string())
    })
}

/// The year a song's panel byline shows ("artist • album • year"). Music
/// videos, uploads and mixes put views there instead and have none.
pub fn year_in(payload: &Value, video_id: &str) -> Option<String> {
    let mut panels = Vec::new();
    n::find_all(payload, "playlistPanelVideoRenderer", &mut panels);
    panels.into_iter().filter(|p| nav_str!(p, "videoId") == Some(video_id)).find_map(|p| {
        n::parse_song_runs(n::runs(p.get("longBylineText")), false).year.filter(|y| !y.is_empty())
    })
}

/// The genre chips above a song mix's queue, each with the playlist that
/// retunes it.
pub fn tuner_chips(response: &Value) -> Vec<Value> {
    let queue = watch_next_renderer(response).and_then(|r| nav!(r, "tabs", 0, "tabRenderer", "content", "musicQueueRenderer"));
    let chips = queue.map(|q| n::arr(nav!(q, "subHeaderChipCloud", "chipCloudRenderer", "chips"))).unwrap_or(&[]);
    chips
        .iter()
        .filter_map(|chip| chip.get("chipCloudChipRenderer"))
        .filter_map(|chip| {
            let text = n::text(chip.get("text"));
            if text.is_empty() || text == "Save" {
                return None;
            }
            let playlist_id = nav_str!(chip, "navigationEndpoint", "queueUpdateCommand", "fetchContentsCommand", "watchEndpoint", "playlistId")
                .filter(|s| !s.is_empty())?;
            Some(json!({ "id": text, "text": text, "playlistId": playlist_id }))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: &str, like_action: &str, byline: Value) -> Value {
        json!({
            "videoId": id,
            "title": { "runs": [{ "text": format!("title {id}") }] },
            "lengthText": { "runs": [{ "text": "3:07" }] },
            "longBylineText": byline,
            "navigationEndpoint": { "watchEndpoint": { "videoId": id, "playlistId": "RDAMVMx",
                "watchEndpointMusicSupportedConfigs": { "watchEndpointMusicConfig": { "musicVideoType": "MUSIC_VIDEO_TYPE_ATV" } } } },
            "menu": { "menuRenderer": { "items": [
                { "toggleMenuServiceItemRenderer": { "defaultServiceEndpoint": { "likeEndpoint": { "status": like_action } } } }
            ] } }
        })
    }

    #[test]
    fn wrapper_rows_carry_their_counterpart() {
        let byline = json!({ "runs": [
            { "text": "Artist", "navigationEndpoint": { "browseEndpoint": { "browseId": "UCa" } } },
            { "text": " • " },
            { "text": "Album", "navigationEndpoint": { "browseEndpoint": { "browseId": "MPREb_a" } } },
            { "text": " • " },
            { "text": "2020" }
        ] });
        let contents = vec![
            json!({ "playlistPanelVideoWrapperRenderer": {
                "primaryRenderer": { "playlistPanelVideoRenderer": row("song", "LIKE", byline.clone()) },
                "counterpart": [{ "counterpartRenderer": { "playlistPanelVideoRenderer": row("video", "INDIFFERENT", json!({ "runs": [{ "text": "6.6K views" }] })) } }]
            } }),
            json!({ "playlistPanelVideoRenderer": { "videoId": "gone", "unplayableText": {} } }),
        ];
        let tracks = parse_watch_tracks(&contents);
        assert_eq!(tracks.len(), 1);
        let song = &tracks[0];
        assert_eq!(song["videoId"], "song");
        assert_eq!(song["likeStatus"], "INDIFFERENT");
        assert_eq!(song["year"], "2020");
        assert_eq!(song["album"]["id"], "MPREb_a");
        assert_eq!(song["videoType"], "MUSIC_VIDEO_TYPE_ATV");
        assert_eq!(song["counterpart"]["videoId"], "video");
        assert_eq!(song["counterpart"]["likeStatus"], "LIKE");
        assert_eq!(song["counterpart"]["views"], "6.6K");
        assert_eq!(year_in(&json!(contents), "song").as_deref(), Some("2020"));
    }

    #[test]
    fn like_status_reads_the_matching_button() {
        let payload = json!({ "a": [
            { "likeButtonRenderer": { "target": { "videoId": "other" }, "likeStatus": "LIKE" } },
            { "likeButtonRenderer": { "target": { "videoId": "v" }, "likeStatus": "DISLIKE" } }
        ] });
        assert_eq!(like_status_in(&payload, "v").as_deref(), Some("DISLIKE"));
        assert_eq!(like_status_in(&payload, "none"), None);
    }
}
