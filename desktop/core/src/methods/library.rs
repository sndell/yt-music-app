//! The saved library lists and listening history.
use crate::api::Core;
use crate::cache::{self, Family};
use crate::methods::session;
use crate::yt::parse::library as parse;
use anyhow::{Context, Result};
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Instant;

const SONGS_LIMIT: usize = 5000;
const ALBUMS_LIMIT: usize = 1000;
const ARTISTS_LIMIT: usize = 2000;

/// Read a library list and every continuation after it.
///
/// YouTube Music has no offset for these lists and each token comes from the
/// page before, so the pages are sequential. What can overlap does: the next
/// page is requested the moment its token is read, and the current page is
/// parsed while that request is in flight.
async fn read_all(c: &Arc<Core>, browse_id: &str, renderer: &str, limit: usize, parse_rows: fn(&[Value]) -> Vec<Value>) -> Result<Vec<Value>> {
    let started = Instant::now();
    let first = c.client.browse(browse_id, None).await?;
    let Some(list) = parse::library_list(&first, renderer) else { return Ok(Vec::new()) };

    let fetch = |token: String| {
        let client = c.client.clone();
        // ytmusicapi sends the token in the query string, where %3D arrives
        // decoded; the body carries it as is, so decode it here.
        let token = urlencoding::decode(&token).map(|t| t.into_owned()).unwrap_or(token);
        tokio::spawn(async move { client.browse_continuation(&token).await })
    };

    let mut pending = crate::yt::nav::continuation_token(list).map(fetch);
    let mut out = parse_rows(parse::rows(list));
    let mut pages = 1;
    while let Some(request) = pending.take() {
        let response = request.await.context("library page task")??;
        let Some(page) = parse::continuation_page(&response) else { break };
        let rows = parse::rows(page);
        if rows.is_empty() {
            break;
        }
        if out.len() + rows.len() < limit {
            pending = crate::yt::nav::continuation_token(page).map(fetch);
        }
        out.extend(parse_rows(rows));
        pages += 1;
    }
    log::info!("{browse_id}: {} rows from {pages} pages in {:?}", out.len(), started.elapsed());
    Ok(out)
}

#[allow(clippy::too_many_arguments)]
async fn cached_list(c: &Arc<Core>, family: &Family, key: &str, force: bool, browse_id: &str, renderer: &str, limit: usize, parse_rows: fn(&[Value]) -> Vec<Value>) -> Result<Value> {
    c.cached(family, "all", force, || async {
        session::require(c).await?;
        let rows = read_all(c, browse_id, renderer, limit, parse_rows).await?;
        Ok(json!({ key: rows }))
    })
    .await
}

pub async fn songs(c: &Arc<Core>, force: bool) -> Result<Value> {
    cached_list(c, &cache::LIBRARY_SONGS, "songs", force, "FEmusic_liked_videos", "musicShelfRenderer", SONGS_LIMIT, parse::songs).await
}

pub async fn albums(c: &Arc<Core>, force: bool) -> Result<Value> {
    cached_list(c, &cache::LIBRARY_ALBUMS, "albums", force, "FEmusic_liked_albums", "gridRenderer", ALBUMS_LIMIT, parse::albums).await
}

pub async fn artists(c: &Arc<Core>, force: bool) -> Result<Value> {
    cached_list(c, &cache::LIBRARY_ARTISTS, "artists", force, "FEmusic_library_corpus_track_artists", "musicShelfRenderer", ARTISTS_LIMIT, parse::artists).await
}

/// Not cached: every play appends to the history, so a stored page would
/// leave out the song the user just heard.
pub async fn history(c: &Arc<Core>) -> Result<Value> {
    session::require(c).await?;
    let response = c.client.browse("FEmusic_history", None).await.context("Could not read your history.")?;
    Ok(json!({ "songs": parse::history(&response)? }))
}
