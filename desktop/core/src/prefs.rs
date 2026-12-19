//! Small preferences that survive a restart, in `preferences.json`.
//!
//! The file keeps the keys the previous build wrote (`volume`, `equalizer`,
//! `crossfade_seconds`, `popout`, ...), so an upgrade keeps its settings.
//! Newer options live under `settings`, a flat map the page reads whole.

use parking_lot::Mutex;
use serde_json::{json, Map, Value};
use std::path::PathBuf;

pub const EQUALIZER_BANDS: usize = 10;
const GAIN_LIMIT: f64 = 12.0;
const DEFAULT_VOLUME: i64 = 50;
const DEFAULT_CROSSFADE: i64 = 6;
const MAX_CROSSFADE: i64 = 12;
pub const POPOUT_WIDTH: i64 = 380;
pub const POPOUT_HEIGHT: i64 = 560;
pub const POPOUT_COLLAPSED_HEIGHT: i64 = 120;

pub struct Prefs {
    path: PathBuf,
    values: Mutex<Map<String, Value>>,
}

fn number(value: Option<&Value>) -> Option<f64> {
    match value? {
        Value::Number(n) => n.as_f64(),
        _ => None,
    }
}

fn gain(value: Option<&Value>) -> Option<f64> {
    number(value).filter(|v| v.is_finite()).map(|v| (v.clamp(-GAIN_LIMIT, GAIN_LIMIT) * 10.0).round() / 10.0)
}

/// Defaults for the options under `settings`. A key missing here is refused
/// by `set_setting`, so a typo in the page cannot grow the file.
pub fn default_settings() -> Map<String, Value> {
    let defaults = json!({
        // Accent hue for the UI, a `#rrggbb` string or "auto" to follow the cover.
        "accent": "#e5484d",
        // Closing the main window keeps playing in the tray.
        "closeToTray": false,
        // A Windows notification when a new song starts while the window is hidden.
        "songNotifications": true,
        // Resume the last queue and position on launch.
        "resumeSession": true,
        // Audio quality: "high" picks the best stream, "saver" the smallest.
        "audioQuality": "high",
        // Normalise loudness between songs using YouTube's loudness figure.
        "normalizeVolume": true,
        // Compact rows in long lists.
        "compactLists": false,
        // Reduce motion: no animated backgrounds or scrolling titles.
        "reduceMotion": false
    });
    defaults.as_object().cloned().unwrap_or_default()
}

impl Prefs {
    pub fn load(path: PathBuf) -> Self {
        let values = std::fs::read(&path)
            .ok()
            .and_then(|raw| serde_json::from_slice::<Value>(&raw).ok())
            .and_then(|v| v.as_object().cloned())
            .unwrap_or_default();
        Self { path, values: Mutex::new(values) }
    }

    fn save(&self, values: &Map<String, Value>) {
        let tmp = self.path.with_extension("json.tmp");
        if let Ok(body) = serde_json::to_vec_pretty(values) {
            if std::fs::write(&tmp, body).is_ok() {
                let _ = std::fs::rename(&tmp, &self.path);
            }
        }
    }

    fn put(&self, key: &str, value: Value) {
        let mut values = self.values.lock();
        if values.get(key) == Some(&value) {
            return;
        }
        values.insert(key.to_string(), value);
        self.save(&values);
    }

    pub fn raw(&self, key: &str) -> Option<Value> {
        self.values.lock().get(key).cloned()
    }

    pub fn volume(&self) -> i64 {
        number(self.raw("volume").as_ref()).map(|v| v.round().clamp(0.0, 100.0) as i64).unwrap_or(DEFAULT_VOLUME)
    }

    pub fn set_volume(&self, value: &Value) -> i64 {
        // A string is refused, the way the old setter did, so a CLI call with an
        // unparsed argument cannot zero the volume.
        let Some(level) = number(Some(value)) else { return self.volume() };
        let level = level.round().clamp(0.0, 100.0) as i64;
        self.put("volume", json!(level));
        level
    }

    pub fn flag(&self, key: &str) -> bool {
        self.raw(key).and_then(|v| v.as_bool()).unwrap_or(false)
    }

    /// A flag that is on until the user turns it off.
    pub fn flag_or(&self, key: &str, default: bool) -> bool {
        self.raw(key).and_then(|v| v.as_bool()).unwrap_or(default)
    }

    pub fn set_flag(&self, key: &str, value: &Value) -> bool {
        match value.as_bool() {
            Some(enabled) => {
                self.put(key, json!(enabled));
                enabled
            }
            None => self.flag(key),
        }
    }

    pub fn equalizer(&self) -> Value {
        self.raw("equalizer")
            .and_then(|v| Self::clean_equalizer(&v))
            .unwrap_or_else(|| json!({"enabled": false, "preamp": 0.0, "bass": 0.0, "treble": 0.0, "bands": vec![0.0; EQUALIZER_BANDS]}))
    }

    fn clean_equalizer(value: &Value) -> Option<Value> {
        let bands = value.get("bands")?.as_array()?;
        if bands.len() != EQUALIZER_BANDS {
            return None;
        }
        let gains: Option<Vec<f64>> = bands.iter().map(|b| gain(Some(b))).collect();
        Some(json!({
            "enabled": value.get("enabled")?.as_bool()?,
            "preamp": gain(value.get("preamp"))?,
            "bass": gain(value.get("bass"))?,
            "treble": gain(value.get("treble"))?,
            "bands": gains?,
        }))
    }

    pub fn set_equalizer(&self, value: &Value) -> Value {
        let mut next = self.equalizer();
        if let Some(enabled) = value.get("enabled").and_then(Value::as_bool) {
            next["enabled"] = json!(enabled);
        }
        for key in ["preamp", "bass", "treble"] {
            if let Some(g) = gain(value.get(key)) {
                next[key] = json!(g);
            }
        }
        if let Some(bands) = value.get("bands").and_then(Value::as_array) {
            if bands.len() == EQUALIZER_BANDS {
                let gains: Option<Vec<f64>> = bands.iter().map(|b| gain(Some(b))).collect();
                if let Some(gains) = gains {
                    next["bands"] = json!(gains);
                }
            }
        }
        self.put("equalizer", next.clone());
        next
    }

    pub fn crossfade_seconds(&self) -> i64 {
        number(self.raw("crossfade_seconds").as_ref())
            .map(|v| (v.round() as i64).clamp(0, MAX_CROSSFADE))
            .unwrap_or(DEFAULT_CROSSFADE)
    }

    pub fn set_crossfade_seconds(&self, value: &Value) -> i64 {
        let Some(seconds) = number(Some(value)) else { return self.crossfade_seconds() };
        let seconds = (seconds.round() as i64).clamp(0, MAX_CROSSFADE);
        self.put("crossfade_seconds", json!(seconds));
        seconds
    }

    /// The popout's stored state: enabled, pinned (default on), collapsed and bounds.
    pub fn popout(&self) -> Value {
        let stored = self.raw("popout").unwrap_or(json!({}));
        let bounds = stored.get("bounds").cloned().unwrap_or(json!({}));
        let int = |key: &str, low: i64, high: i64| {
            number(bounds.get(key)).map(|v| v as i64).filter(|v| (low..=high).contains(v))
        };
        let mut clean = Map::new();
        for (key, low, high) in [
            ("x", -20000, 20000),
            ("y", -20000, 20000),
            ("width", POPOUT_WIDTH, 1600),
            ("height", POPOUT_COLLAPSED_HEIGHT, 1600),
        ] {
            if let Some(v) = int(key, low, high) {
                clean.insert(key.into(), json!(v));
            }
        }
        json!({
            "enabled": stored.get("enabled").and_then(Value::as_bool) == Some(true),
            "pinned": stored.get("pinned").and_then(Value::as_bool) != Some(false),
            "collapsed": stored.get("collapsed").and_then(Value::as_bool) == Some(true),
            "bounds": clean,
        })
    }

    pub fn set_popout(&self, changes: Value) -> Value {
        let mut current = self.popout();
        if let Some(map) = changes.as_object() {
            for (key, value) in map {
                current[key.as_str()] = value.clone();
            }
        }
        self.put("popout", current);
        self.popout()
    }

    pub fn settings(&self) -> Value {
        let mut out = default_settings();
        if let Some(stored) = self.raw("settings").and_then(|v| v.as_object().cloned()) {
            for (key, value) in stored {
                if let Some(default) = out.get(&key) {
                    if std::mem::discriminant(default) == std::mem::discriminant(&value) {
                        out.insert(key, value);
                    }
                }
            }
        }
        Value::Object(out)
    }

    pub fn set_setting(&self, key: &str, value: Value) -> anyhow::Result<Value> {
        let defaults = default_settings();
        let Some(default) = defaults.get(key) else { anyhow::bail!("Unknown setting {key}") };
        if std::mem::discriminant(default) != std::mem::discriminant(&value) {
            anyhow::bail!("Setting {key} expects a {}", match default {
                Value::Bool(_) => "boolean",
                Value::String(_) => "string",
                Value::Number(_) => "number",
                _ => "value",
            });
        }
        let mut stored = self.raw("settings").and_then(|v| v.as_object().cloned()).unwrap_or_default();
        stored.insert(key.to_string(), value);
        self.put("settings", Value::Object(stored));
        Ok(self.settings())
    }

    pub fn setting(&self, key: &str) -> Value {
        self.settings().get(key).cloned().unwrap_or(Value::Null)
    }
}

impl Prefs {
    pub fn set_raw(&self, key: &str, value: Value) {
        self.put(key, value);
    }
}
