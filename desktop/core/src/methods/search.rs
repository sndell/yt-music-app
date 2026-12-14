//! Search and its suggestions.
use crate::api::Core;
use crate::methods::session;
use crate::yt::parse::search as parse;
use anyhow::Result;
use serde_json::{json, Value};
use std::sync::atomic::Ordering;
use std::sync::Arc;

const MAX_LIMIT: i64 = 100;

/// Signed in while the session works, so results follow the account's region
/// and language; signed out otherwise, because search needs no account.
async fn post_public(c: &Arc<Core>, endpoint: &str, body: Value) -> Result<Arc<Value>> {
    if c.client.signed_in() && !c.session.expired.load(Ordering::SeqCst) {
        match c.client.post_signed(endpoint, body.clone()).await {
            Ok(response) => return Ok(response),
            Err(e) => log::warn!("Signed-in {endpoint} failed, retrying signed out: {e:#}"),
        }
    }
    c.client.post_anon(endpoint, body).await
}

pub async fn search(c: &Arc<Core>, query: &str, filter: Option<&str>, scope: Option<&str>, limit: i64) -> Result<Value> {
    let text = query.trim();
    if text.is_empty() {
        return Ok(json!([]));
    }
    let limit = if limit <= 0 { 30 } else { limit.min(MAX_LIMIT) } as usize;
    let scope = scope.filter(|s| matches!(*s, "library" | "uploads"));
    let mut filter = filter.filter(|f| parse::FILTERS.contains(f));
    // ytmusicapi rejects these pairings; drop the filter rather than fail.
    if scope == Some("uploads") || (scope == Some("library") && matches!(filter, Some("community_playlists" | "featured_playlists"))) {
        filter = None;
    }

    let mut body = json!({ "query": text });
    if let Some(params) = parse::params(filter, scope) {
        body["params"] = json!(params);
    }
    let started = std::time::Instant::now();
    let response = if scope.is_some() {
        session::require(c).await?;
        c.client.post_signed("search", body).await?
    } else {
        post_public(c, "search", body).await?
    };
    let (mut results, continuations) = parse::parse(&response, filter, scope);

    for cont in continuations {
        let mut token = Some(cont.token.clone());
        while let Some(t) = token.take() {
            if results.len() >= limit {
                break;
            }
            let body = json!({ "continuation": t });
            let page = if scope.is_some() { c.client.post_signed("search", body).await? } else { post_public(c, "search", body).await? };
            let (rows, next) = parse::parse_continuation(&page, &cont);
            if rows.is_empty() {
                break;
            }
            results.extend(rows);
            token = next;
        }
    }
    log::info!("Search '{text}' returned {} results in {:?}", results.len(), started.elapsed());
    Ok(Value::Array(results))
}

/// A failed request answers an empty list, so the field keeps accepting
/// typing and the search below it still runs.
pub async fn suggestions(c: &Arc<Core>, query: &str) -> Result<Value> {
    let text = query.trim();
    if text.is_empty() {
        return Ok(json!([]));
    }
    match post_public(c, "music/get_search_suggestions", json!({ "input": text })).await {
        Ok(response) => Ok(json!(parse::suggestions(&response))),
        Err(e) => {
            log::warn!("Search suggestions failed: {e:#}");
            Ok(json!([]))
        }
    }
}
