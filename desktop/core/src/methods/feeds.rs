//! Home, Explore, Moods & genres, Charts and the Related tab.
use crate::api::Core;
use crate::cache::{CHARTS, EXPLORE, HOME, MOODS, MOOD_PLAYLISTS, RELATED};
use crate::methods::session;
use crate::nav;
use crate::yt::nav::{arr, str_of};
use crate::yt::parse::{charts, explore, home, moods, related};
use anyhow::Result;
use serde_json::{json, Value};
use std::sync::Arc;

/// Home rarely runs past a handful of pages; the cap only guards a token loop.
const HOME_PAGES: usize = 12;

/// A feed YouTube answered with nothing the app can show. It is returned as
/// the empty payload and left uncached, so the next read asks again.
#[derive(Debug)]
struct Nothing;

impl std::fmt::Display for Nothing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the feed had nothing this app can show")
    }
}

impl std::error::Error for Nothing {}

fn nothing_as(result: Result<Value>, empty: Value) -> Result<Value> {
    match result {
        Err(e) if e.is::<Nothing>() => Ok(empty),
        other => other,
    }
}

async fn home_sections(c: &Arc<Core>) -> Result<Vec<Value>> {
    let first = c.client.browse("FEmusic_home", None).await?;
    let list = home::section_list(&first);
    let mut sections = home::mixed_content(arr(list.and_then(|l| l.get("contents"))));
    let mut token = list.and_then(|l| str_of(nav!(l, "continuations", 0, "nextContinuationData", "continuation")));
    // Each page's token comes from the page before it, so this cannot overlap.
    for _ in 0..HOME_PAGES {
        let Some(current) = token.take() else { break };
        let page = c.client.browse_continuation(&current).await?;
        let Some(more) = nav!(&page, "continuationContents", "sectionListContinuation") else { break };
        let parsed = home::mixed_content(arr(more.get("contents")));
        if parsed.is_empty() {
            break;
        }
        sections.extend(parsed);
        token = str_of(nav!(more, "continuations", 0, "nextContinuationData", "continuation"));
    }
    Ok(sections)
}

pub async fn get_home(c: &Arc<Core>, force: bool) -> Result<Value> {
    let empty = json!({ "shelves": [] });
    let result = c
        .cached(&HOME, "feed", force, || async {
            session::require(c).await?;
            let shelves = home::shelves(&home_sections(c).await?);
            if shelves.is_empty() {
                log::warn!("Home feed had no shelf this app can show");
                return Err(Nothing.into());
            }
            Ok(json!({ "shelves": shelves }))
        })
        .await;
    match nothing_as(result, empty.clone()) {
        // The page paints its empty state over a failed background read; only
        // an explicit refresh is shown the error.
        Err(e) if !force => {
            log::warn!("Home read failed: {e:#}");
            Ok(empty)
        }
        other => other,
    }
}

pub async fn get_quick_picks(c: &Arc<Core>) -> Result<Value> {
    Ok(home::quick_picks(&get_home(c, false).await?))
}

pub async fn get_explore(c: &Arc<Core>, force: bool) -> Result<Value> {
    let result = c
        .cached(&EXPLORE, "feed", force, || async {
            session::require(c).await?;
            let sections = explore::sections(&*c.client.browse("FEmusic_explore", None).await?);
            if sections.is_empty() {
                log::warn!("Explore feed had no section this app can show");
                return Err(Nothing.into());
            }
            Ok(json!({ "sections": sections }))
        })
        .await;
    nothing_as(result, json!({ "sections": [] }))
}

pub async fn get_mood_categories(c: &Arc<Core>, force: bool) -> Result<Value> {
    let result = c
        .cached(&MOODS, "all", force, || async {
            session::require(c).await?;
            let sections = moods::sections(&*c.client.browse(moods::BROWSE_ID, None).await?);
            if sections.is_empty() {
                log::warn!("Moods and genres returned no section this app can show");
                return Err(Nothing.into());
            }
            Ok(json!({ "sections": sections }))
        })
        .await;
    nothing_as(result, json!({ "sections": [] }))
}

/// `params` arrives decoded: the route reads it with `decodeURIComponent`.
pub async fn get_mood_playlists(c: &Arc<Core>, params: &str, force: bool) -> Result<Value> {
    let token = params.trim();
    if token.is_empty() {
        return Ok(json!({ "playlists": [] }));
    }
    c.cached(&MOOD_PLAYLISTS, token, force, || async {
        session::require(c).await?;
        let response = c.client.browse(moods::CATEGORY_BROWSE_ID, Some(token)).await?;
        Ok(json!({ "playlists": moods::playlists(&response) }))
    })
    .await
}

pub async fn get_charts(c: &Arc<Core>, country: Option<&str>, force: bool) -> Result<Value> {
    let code = charts::country_code(country);
    c.cached(&CHARTS, &code, force, || async {
        session::require(c).await?;
        let body = json!({ "browseId": "FEmusic_charts", "formData": { "selectedValues": [&code] } });
        Ok(charts::charts(&*c.client.post("browse", body).await?, &code))
    })
    .await
}

/// The Related tab's sections. An answer of none is stable and cached; a
/// failed read is raised and left uncached.
pub async fn get_song_related(c: &Arc<Core>, related_id: &str) -> Result<Value> {
    let id = related_id.trim();
    if id.is_empty() {
        return Ok(json!([]));
    }
    if let Some(hit) = c.store.read(&RELATED, id) {
        if let Some(sections) = hit.payload.get("sections").filter(|s| s.is_array()) {
            return Ok(sections.clone());
        }
    }
    session::require(c).await?;
    let sections = Value::Array(related::sections(&*c.client.browse(id, None).await?));
    c.store.write(&RELATED, id, &json!({ "sections": &sections }));
    Ok(sections)
}
