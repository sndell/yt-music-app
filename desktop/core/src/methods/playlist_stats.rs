//! Per-playlist usage events for the "Add to playlist" recommendations row.
//!
//! Recent adds weigh more than plays and both fade with a three-day half-life,
//! so the top of the row follows what the user reaches for lately rather than
//! all-time favourites. The file keeps the Python build's format, so an
//! upgrade keeps the ranking.

use parking_lot::Mutex;
use serde_json::{Map, Value};
use std::collections::HashMap;
use std::path::PathBuf;

const KINDS: [(&str, f64); 2] = [("add", 1.5), ("play", 1.0)];
const MAX_EVENTS: usize = 40;
const HALF_LIFE_SECONDS: f64 = 86_400.0 * 3.0;
/// Past this many playlists of one kind, the ones untouched for a month go.
const PRUNE_ABOVE: usize = 500;
const PRUNE_AGE: f64 = 86_400.0 * 30.0;

static LOCK: Mutex<()> = Mutex::new(());

type Stats = HashMap<String, HashMap<String, Vec<f64>>>;

fn path() -> PathBuf {
    crate::paths::data_dir().join("playlist_stats.json")
}

fn now() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

fn load() -> Stats {
    let raw = std::fs::read(path()).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok());
    let mut stats = Stats::new();
    for (kind, _) in KINDS {
        let mut entries = HashMap::new();
        if let Some(map) = raw.as_ref().and_then(|r| r.get(kind)).and_then(Value::as_object) {
            for (id, events) in map {
                let stamps: Vec<f64> = events.as_array().into_iter().flatten().filter_map(Value::as_f64).filter(|t| *t > 0.0).collect();
                if !stamps.is_empty() {
                    entries.insert(id.clone(), stamps);
                }
            }
        }
        stats.insert(kind.to_string(), entries);
    }
    stats
}

fn save(stats: &Stats) {
    let mut out = Map::new();
    for (kind, entries) in stats {
        out.insert(kind.clone(), serde_json::to_value(entries).unwrap_or_default());
    }
    let target = path();
    let tmp = target.with_extension("json.tmp");
    let written = serde_json::to_vec(&Value::Object(out)).ok().and_then(|body| std::fs::write(&tmp, body).ok());
    if written.is_none() || std::fs::rename(&tmp, &target).is_err() {
        log::warn!("Could not save playlist stats to {}", target.display());
    }
}

/// Append one usage event. Best effort: a stats failure never fails the caller.
pub fn record(playlist_id: &str, kind: &str) {
    if playlist_id.is_empty() || !KINDS.iter().any(|(k, _)| *k == kind) {
        return;
    }
    let _guard = LOCK.lock();
    let mut stats = load();
    let entries = stats.entry(kind.to_string()).or_default();
    let events = entries.entry(playlist_id.to_string()).or_default();
    events.push(now());
    if events.len() > MAX_EVENTS {
        events.drain(..events.len() - MAX_EVENTS);
    }
    if entries.len() > PRUNE_ABOVE {
        let cutoff = now() - PRUNE_AGE;
        entries.retain(|_, kept| kept.last().is_some_and(|t| *t >= cutoff));
    }
    save(&stats);
}

pub fn forget(playlist_id: &str) {
    let _guard = LOCK.lock();
    let mut stats = load();
    // Every entry must lose the playlist, so no short-circuiting `any`.
    let mut changed = false;
    for entries in stats.values_mut() {
        changed |= entries.remove(playlist_id).is_some();
    }
    if changed {
        save(&stats);
    }
}

/// Every playlist's decayed score, read once for a ranking.
pub fn scores() -> impl Fn(&str) -> f64 {
    let stats = load();
    let at = now();
    move |playlist_id: &str| {
        KINDS
            .iter()
            .map(|(kind, weight)| {
                let events = stats.get(*kind).and_then(|e| e.get(playlist_id));
                events.into_iter().flatten().map(|t| weight * 2f64.powf(-(at - t) / HALF_LIFE_SECONDS)).sum::<f64>()
            })
            .sum()
    }
}
