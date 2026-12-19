//! The payload store: a memory tier in front of JSON files on disk.
//!
//! One `Family` per payload kind carries its TTL, how old a payload may be
//! before a read also refreshes it behind the page (`refresh_after`), and a
//! version that goes into every key. Bump the version when a payload's shape
//! changes; old files then miss and age out.
//!
//! Reads hit memory first (a warm route change costs microseconds), then disk
//! (a cold launch paints without the network), and only then YouTube.

use parking_lot::Mutex;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

const MINUTE: u64 = 60;
const HOUR: u64 = 60 * MINUTE;
const DAY: u64 = 24 * HOUR;
const WEEK: u64 = 7 * DAY;
/// Memory entries kept before the oldest are dropped. Disk keeps everything.
const MEMORY_ENTRIES: usize = 512;

#[derive(Debug, Clone, Copy)]
pub struct Family {
    pub name: &'static str,
    pub ttl: u64,
    /// A payload younger than this paints and stops; an older one paints and
    /// is refreshed. 0 means every cached read also refreshes.
    pub refresh_after: u64,
    pub version: u32,
}

macro_rules! family {
    ($id:ident, $name:expr, $ttl:expr, $refresh:expr, $ver:expr) => {
        pub const $id: Family = Family { name: $name, ttl: $ttl, refresh_after: $refresh, version: $ver };
    };
}

family!(PLAYLIST, "playlist", WEEK, 0, 1);
family!(LIBRARY_PLAYLISTS, "playlists", WEEK, 10 * MINUTE, 1);
family!(HOME, "home", WEEK, 30 * MINUTE, 1);
family!(EXPLORE, "explore", WEEK, 6 * HOUR, 1);
family!(RELATED, "related", WEEK, 0, 1);
family!(MOODS, "moods", WEEK, 6 * HOUR, 1);
family!(MOOD_PLAYLISTS, "moods-playlists", WEEK, HOUR, 1);
family!(CHARTS, "charts", DAY, HOUR, 1);
family!(LIBRARY_SONGS, "library-songs", WEEK, 30 * MINUTE, 1);
family!(LIBRARY_ALBUMS, "library-albums", WEEK, 30 * MINUTE, 1);
family!(LIBRARY_ARTISTS, "library-artists", WEEK, 30 * MINUTE, 1);
family!(ALBUM, "album", WEEK, 0, 1);
family!(ARTIST, "artist", WEEK, 0, 1);
family!(LYRICS, "lyrics", WEEK, 0, 1);
family!(LYRICS_TRANSLATED, "lyrics-translated", WEEK, 0, 1);
family!(TUNER, "tuner", DAY / 2, 0, 1);
family!(TRACK_ANALYSIS, "track-analysis", 26 * WEEK, 0, 1);
family!(THUMB, "thumb", DAY, 0, 1);
family!(COLOR, "color", 4 * WEEK, 0, 4);
family!(SONG_INFO, "song-info", HOUR, 0, 1);

#[derive(Debug, Clone)]
pub struct Entry {
    pub fetched_at: u64,
    pub payload: Arc<Value>,
}

impl Entry {
    pub fn age(&self) -> u64 {
        now().saturating_sub(self.fetched_at)
    }
}

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

pub fn is_stale(family: &Family, entry: &Entry) -> bool {
    family.refresh_after == 0 || entry.age() >= family.refresh_after
}

pub struct Store {
    root: PathBuf,
    memory: Mutex<HashMap<String, (u64, Entry)>>,
    tick: Mutex<u64>,
    pending: Mutex<Vec<std::thread::JoinHandle<()>>>,
}

impl Store {
    pub fn new(root: PathBuf) -> Self {
        Self { root, memory: Mutex::new(HashMap::new()), tick: Mutex::new(0), pending: Mutex::new(Vec::new()) }
    }

    fn key(family: &Family, id: &str) -> String {
        format!("{}:v{}:{}", family.name, family.version, id)
    }

    fn file(&self, family: &Family, key: &str) -> PathBuf {
        let digest = hex::encode(Sha256::digest(key.as_bytes()));
        self.root.join(family.name).join(format!("{}.json", &digest[..32]))
    }

    fn touch(&self) -> u64 {
        let mut tick = self.tick.lock();
        *tick += 1;
        *tick
    }

    fn remember(&self, key: String, entry: Entry) {
        let stamp = self.touch();
        let mut memory = self.memory.lock();
        memory.insert(key, (stamp, entry));
        if memory.len() > MEMORY_ENTRIES {
            let mut stamps: Vec<u64> = memory.values().map(|(s, _)| *s).collect();
            stamps.sort_unstable();
            let cut = stamps[memory.len() - MEMORY_ENTRIES * 3 / 4];
            memory.retain(|_, (s, _)| *s >= cut);
        }
    }

    pub fn read(&self, family: &Family, id: &str) -> Option<Entry> {
        let key = Self::key(family, id);
        if let Some((_, entry)) = self.memory.lock().get(&key).cloned() {
            if entry.age() < family.ttl {
                return Some(entry);
            }
        }
        let path = self.file(family, &key);
        let raw = std::fs::read(&path).ok()?;
        let stored: Value = serde_json::from_slice(&raw).ok()?;
        if stored.get("key").and_then(Value::as_str) != Some(key.as_str()) {
            return None;
        }
        let fetched_at = stored.get("fetchedAt").and_then(Value::as_u64)?;
        let entry = Entry { fetched_at, payload: Arc::new(stored.get("payload")?.clone()) };
        if entry.age() >= family.ttl {
            let _ = std::fs::remove_file(path);
            return None;
        }
        self.remember(key, entry.clone());
        Some(entry)
    }

    pub fn write(&self, family: &Family, id: &str, payload: &Value) {
        let key = Self::key(family, id);
        let mut clean = payload.clone();
        if let Some(map) = clean.as_object_mut() {
            map.remove("fromCache");
            map.remove("stale");
        }
        let entry = Entry { fetched_at: now(), payload: Arc::new(clean) };
        let path = self.file(family, &key);
        let body = json!({ "key": key, "fetchedAt": entry.fetched_at, "payload": &*entry.payload });
        self.remember(key, entry);
        // The disk write leaves the caller's path: a big library list is
        // several megabytes and nothing waits for it.
        let handle = std::thread::spawn(move || {
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let tmp = path.with_extension("tmp");
            if std::fs::write(&tmp, serde_json::to_vec(&body).unwrap_or_default()).is_ok() {
                let _ = std::fs::rename(&tmp, &path);
            }
        });
        let mut pending = self.pending.lock();
        pending.retain(|h| !h.is_finished());
        pending.push(handle);
    }

    /// Wait for background disk writes, before a short-lived process exits.
    pub fn flush(&self) {
        let pending: Vec<_> = std::mem::take(&mut *self.pending.lock());
        for handle in pending {
            let _ = handle.join();
        }
    }

    pub fn drop(&self, family: &Family, id: &str) -> bool {
        let key = Self::key(family, id);
        let had = self.memory.lock().remove(&key).is_some();
        let removed = std::fs::remove_file(self.file(family, &key)).is_ok();
        had || removed
    }

    /// Every live entry of one family, as (id, payload).
    pub fn entries(&self, family: &Family) -> Vec<(String, Value)> {
        let prefix = format!("{}:v{}:", family.name, family.version);
        let mut out = Vec::new();
        let Ok(dir) = std::fs::read_dir(self.root.join(family.name)) else { return out };
        for file in dir.flatten() {
            let Ok(raw) = std::fs::read(file.path()) else { continue };
            let Ok(stored) = serde_json::from_slice::<Value>(&raw) else { continue };
            let Some(key) = stored.get("key").and_then(Value::as_str) else { continue };
            if let (Some(id), Some(payload)) = (key.strip_prefix(&prefix), stored.get("payload")) {
                out.push((id.to_string(), payload.clone()));
            }
        }
        out
    }

    pub fn clear(&self) -> usize {
        self.memory.lock().clear();
        let mut count = 0;
        if let Ok(dir) = std::fs::read_dir(&self.root) {
            for family in dir.flatten() {
                if let Ok(files) = std::fs::read_dir(family.path()) {
                    for file in files.flatten() {
                        if std::fs::remove_file(file.path()).is_ok() {
                            count += 1;
                        }
                    }
                }
            }
        }
        count
    }
}

/// Mark a payload with where it came from, the way the page's
/// `showCachedThenRefresh` reads it.
pub fn annotate(payload: &Value, from_cache: bool, stale: bool) -> Value {
    let mut out = payload.clone();
    if let Some(map) = out.as_object_mut() {
        map.insert("fromCache".into(), Value::Bool(from_cache));
        if from_cache {
            map.insert("stale".into(), Value::Bool(stale));
        }
    }
    out
}
