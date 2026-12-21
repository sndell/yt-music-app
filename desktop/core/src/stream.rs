//! Playable audio for a song.
//!
//! The signed-in web client signs its URLs with a cipher only the player
//! script can solve, so this resolver asks the clients that answer with plain
//! URLs instead: VisionOS, then Android VR, requested anonymously on the www
//! endpoint with the session's visitor id. Both are requested at once and the
//! first in preference order that passes verification wins.
//!
//! Every URL is verified with two small ranged reads, the head and the end of
//! the file, because a gated URL answers the first megabyte or so and 403s the
//! rest. The end comes from the file's own length: a fixed offset is past the
//! end of a short song and googlevideo answers 416, which reads like a refusal.
//!
//! YouTube gates by visitor id: some ids are refused for every song while the
//! next one minted plays them all. So a refusal of that kind replaces the id and
//! asks again.

use crate::api::Core;
use crate::cache::TRACK_ANALYSIS;
use anyhow::{anyhow, bail, Result};
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

const VERIFY_BYTES: u64 = 2047;
const DEADLINE: Duration = Duration::from_secs(25);
/// Visitor ids tried for one song. About one new id in five is refused.
const VISITOR_TRIES: usize = 5;

/// A refusal aimed at the visitor id rather than the song.
#[derive(Debug)]
struct VisitorRefused(String);

impl std::fmt::Display for VisitorRefused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for VisitorRefused {}

struct ClientSpec {
    name: &'static str,
    context: fn() -> Value,
    header_name: &'static str,
    header_version: &'static str,
    user_agent: &'static str,
}

const CLIENTS: &[ClientSpec] = &[
    ClientSpec {
        name: "VISIONOS",
        context: || {
            json!({
                "clientName": "VISIONOS", "clientVersion": "1.02", "deviceMake": "Apple",
                "deviceModel": "RealityDevice17,1", "osName": "visionOS", "osVersion": "26.5.23O471",
                "hl": "en"
            })
        },
        header_name: "101",
        header_version: "1.02",
        user_agent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 15_7_3) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Safari/605.1.15",
    },
    ClientSpec {
        name: "ANDROID_VR",
        context: || {
            json!({
                "clientName": "ANDROID_VR", "clientVersion": "1.65.10", "deviceMake": "Oculus",
                "deviceModel": "Quest 3", "androidSdkVersion": 32, "osName": "Android", "osVersion": "12L",
                "hl": "en"
            })
        },
        header_name: "28",
        header_version: "1.65.10",
        user_agent: "com.google.android.apps.youtube.vr.oculus/1.65.10 (Linux; U; Android 12L; eureka-user Build/SQ3A.220605.009.A1) gzip",
    },
];

#[derive(Clone)]
struct Resolved {
    expires: Instant,
    payload: Value,
    upstream: String,
    user_agent: String,
    client: &'static str,
}

#[derive(Default)]
pub struct Streams {
    cache: Mutex<HashMap<String, Resolved>>,
    /// Clients the player could not read for a song; tried last after that.
    refused: Mutex<HashMap<String, HashSet<&'static str>>>,
    sts: Mutex<Option<(Instant, i64)>>,
    /// Video ids being resolved, so a prefetch and a click share one lookup.
    pending: tokio::sync::Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
}

/// The player script's signature timestamp, which the player request echoes.
async fn signature_timestamp(core: &Arc<Core>) -> Option<i64> {
    if let Some((at, sts)) = *core.streams.sts.lock() {
        if at.elapsed() < Duration::from_secs(12 * 3600) {
            return Some(sts);
        }
    }
    let http = core.client.http();
    let js = core.client.player_js_url().await.filter(|j| !j.is_empty())?;
    let js = if js.starts_with("http") { js } else { format!("https://music.youtube.com{js}") };
    let script = http.get(&js).send().await.ok()?.text().await.ok()?;
    let sts: i64 = regex::Regex::new(r"signatureTimestamp[:=](\d+)").ok()?.captures(&script)?.get(1)?.as_str().parse().ok()?;
    *core.streams.sts.lock() = Some((Instant::now(), sts));
    Some(sts)
}

/// Fetch what a cold first song would otherwise wait for (the visitor id and
/// the signature timestamp) and the session check every account read
/// waits on, all at once.
pub async fn warm(core: &Arc<Core>) {
    let _ = tokio::join!(
        core.client.visitor_id(),
        signature_timestamp(core),
        crate::methods::session::authenticated(core),
    );
}

fn audio_formats(data: &Value) -> Vec<&Value> {
    crate::yt::nav::arr(data.pointer("/streamingData/adaptiveFormats"))
        .iter()
        .filter(|f| f.get("mimeType").and_then(Value::as_str).is_some_and(|m| m.starts_with("audio/")))
        .filter(|f| f.get("drmFamilies").is_none())
        .filter(|f| f.get("url").and_then(Value::as_str).is_some())
        .collect()
}

fn pick<'v>(formats: &[&'v Value], saver: bool) -> Option<&'v Value> {
    let rank = |f: &&Value| {
        let bitrate = f.get("bitrate").and_then(Value::as_i64).unwrap_or(0);
        let quality = match f.get("audioQuality").and_then(Value::as_str) {
            Some("AUDIO_QUALITY_HIGH") => 3,
            Some("AUDIO_QUALITY_MEDIUM") => 2,
            Some("AUDIO_QUALITY_LOW") => 1,
            _ => 0,
        };
        // Opus in WebM plays everywhere WebView2 does and is the better codec
        // at the same bitrate, so it wins ties.
        let opus = f.get("mimeType").and_then(Value::as_str).is_some_and(|m| m.contains("opus")) as i64;
        (quality, bitrate, opus)
    };
    if saver {
        formats.iter().min_by_key(|f| rank(f)).copied()
    } else {
        formats.iter().max_by_key(|f| rank(f)).copied()
    }
}

async fn player_response(core: &Arc<Core>, spec: &ClientSpec, video_id: &str, sts: Option<i64>) -> Result<Value> {
    let mut body = json!({ "videoId": video_id, "contentCheckOk": true, "racyCheckOk": true });
    if let Some(sts) = sts {
        body["playbackContext"] = json!({ "contentPlaybackContext": { "signatureTimestamp": sts } });
    }
    let headers = [
        ("user-agent", spec.user_agent.to_string()),
        ("x-youtube-client-name", spec.header_name.to_string()),
        ("x-youtube-client-version", spec.header_version.to_string()),
        ("origin", "https://www.youtube.com".to_string()),
        ("x-origin", "https://www.youtube.com".to_string()),
    ];
    core.client.post_as("https://www.youtube.com", "player", (spec.context)(), body, &headers).await
}

async fn range_read(http: &reqwest::Client, url: &str, agent: &str, start: u64) -> Result<(u16, Option<u64>, String)> {
    let response = http
        .get(url)
        .header("user-agent", agent)
        .header("range", format!("bytes={start}-{}", start + VERIFY_BYTES))
        .timeout(Duration::from_secs(8))
        .send()
        .await?;
    let status = response.status().as_u16();
    let headers = response.headers();
    let total = headers
        .get("content-range")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.rsplit('/').next())
        .and_then(|v| v.parse().ok())
        .or_else(|| (status == 200).then(|| response.content_length()).flatten());
    let kind = headers
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_lowercase();
    Ok((status, total, kind))
}

async fn verify(http: &reqwest::Client, url: &str, agent: &str) -> Result<String> {
    let (status, total, kind) = range_read(http, url, agent, 0).await?;
    if !(status == 200 || status == 206) || !kind.starts_with("audio/") {
        bail!("HTTP {status} {kind}");
    }
    let last = |t: u64| t.saturating_sub(VERIFY_BYTES + 1);
    let offset = total.map(last).unwrap_or(2_000_000);
    let (mut deep, deep_total, _) = range_read(http, url, agent, offset).await?;
    if deep == 416 {
        if let Some(t) = deep_total.filter(|t| *t > 0 && last(*t) < offset) {
            deep = range_read(http, url, agent, last(t)).await?.0;
        }
    }
    if deep == 403 {
        return Err(VisitorRefused("HTTP 403 past the start of the file".into()).into());
    }
    if !(deep == 200 || deep == 206) {
        bail!("HTTP {deep} at the end of the file");
    }
    Ok(format!("HTTP {status} {kind}"))
}

async fn attempt(core: &Arc<Core>, spec: &'static ClientSpec, video_id: &str, sts: Option<i64>, saver: bool) -> Result<Resolved> {
    let data = player_response(core, spec, video_id, sts).await?;
    let status = data.pointer("/playabilityStatus/status").and_then(Value::as_str).unwrap_or("");
    if status != "OK" {
        let reason = data.pointer("/playabilityStatus/reason").and_then(Value::as_str).map(str::to_string);
        // The age gate shares this status, and no visitor id gets past that one.
        if status == "LOGIN_REQUIRED" && reason.as_deref().is_some_and(|r| r.contains("bot")) {
            return Err(VisitorRefused(reason.unwrap_or_default()).into());
        }
        bail!(reason.unwrap_or_else(|| format!("{} refused this song", spec.name)));
    }
    let formats = audio_formats(&data);
    let chosen = pick(&formats, saver).ok_or_else(|| anyhow!("{} served no audio formats", spec.name))?;
    let url = chosen.get("url").and_then(Value::as_str).unwrap_or_default().to_string();
    let detail = verify(core.client.http(), &url, spec.user_agent).await?;
    let expires_in = data.pointer("/streamingData/expiresInSeconds").and_then(Value::as_str).and_then(|s| s.parse().ok()).unwrap_or(6 * 3600u64);
    log::info!("Audio stream {video_id} itag={} ({}, {detail})", chosen.get("itag").and_then(Value::as_i64).unwrap_or(0), spec.name);
    let payload = json!({
        "url": "",
        "mimeType": chosen.get("mimeType").and_then(Value::as_str).unwrap_or(""),
        "bitrate": chosen.get("bitrate").and_then(Value::as_i64).unwrap_or(0),
        "itag": chosen.get("itag").and_then(Value::as_i64).unwrap_or(0),
        "audioQuality": chosen.get("audioQuality").and_then(Value::as_str).unwrap_or(""),
        "expiresInSeconds": expires_in,
        // YouTube's own loudness figure for the song, in dB relative to its
        // target. The page turns it into a gain when "Normalize volume" is on.
        "loudnessDb": data.pointer("/playerConfig/audioConfig/loudnessDb").and_then(Value::as_f64),
        "durationSeconds": chosen.get("approxDurationMs").and_then(Value::as_str).and_then(|s| s.parse::<f64>().ok()).map(|ms| ms / 1000.0),
    });
    Ok(Resolved {
        expires: Instant::now() + Duration::from_secs(expires_in.saturating_sub(60)),
        payload,
        upstream: url,
        user_agent: spec.user_agent.to_string(),
        client: spec.name,
    })
}

fn served(core: &Arc<Core>, video_id: &str, resolved: &Resolved) -> Value {
    let mut payload = resolved.payload.clone();
    payload["url"] = json!(core.proxy.register(video_id, &resolved.upstream, &resolved.user_agent));
    payload
}

async fn resolve(core: &Arc<Core>, video_id: &str, refresh: bool) -> Result<Resolved> {
    {
        let mut cache = core.streams.cache.lock();
        if let Some(cached) = cache.get(video_id).cloned() {
            if core.proxy.refused(&cached.upstream) {
                log::warn!("Audio stream {video_id}: the player could not read the {} stream; trying other clients first", cached.client);
                core.streams.refused.lock().entry(video_id.to_string()).or_default().insert(cached.client);
                cache.remove(video_id);
            } else if !refresh && cached.expires > Instant::now() {
                return Ok(cached);
            } else {
                cache.remove(video_id);
            }
        }
    }
    let refused = core.streams.refused.lock().get(video_id).cloned().unwrap_or_default();
    let saver = core.prefs.setting("audioQuality").as_str() == Some("saver");
    let sts = signature_timestamp(core).await;
    let mut order: Vec<&'static ClientSpec> = CLIENTS.iter().collect();
    order.sort_by_key(|c| refused.contains(c.name));

    let mut failures = Vec::new();
    for round in 1..=VISITOR_TRIES {
        let visitor = core.client.visitor_id().await;
        // Ask every client at once, then take the first success in preference
        // order: the preferred client's answer is not held up by a slower one.
        let handles: Vec<_> = order
            .iter()
            .map(|spec| {
                let (core, id) = (Arc::clone(core), video_id.to_string());
                let spec: &'static ClientSpec = spec;
                tokio::spawn(async move { tokio::time::timeout(DEADLINE, attempt(&core, spec, &id, sts, saver)).await })
            })
            .collect();
        failures.clear();
        let mut visitor_refused = false;
        for (spec, handle) in order.iter().zip(handles) {
            let result = match handle.await {
                Ok(Ok(result)) => result,
                Ok(Err(_)) => Err(anyhow!("timed out")),
                Err(e) => Err(anyhow!("{e}")),
            };
            match result {
                Ok(resolved) => {
                    core.streams.cache.lock().insert(video_id.to_string(), resolved.clone());
                    return Ok(resolved);
                }
                Err(e) => {
                    log::warn!("Audio stream {video_id}: {} attempt failed: {e:#}", spec.name);
                    visitor_refused |= e.is::<VisitorRefused>();
                    failures.push(format!("{}: {e}", spec.name));
                }
            }
        }
        if !visitor_refused || round == VISITOR_TRIES || !core.client.renew_visitor(visitor.as_deref()).await {
            break;
        }
        log::info!("Audio stream {video_id}: YouTube refused this visitor id; trying a new one");
    }
    bail!("This song could not be played. {}", failures.join("; "))
}

async fn resolve_once(core: &Arc<Core>, video_id: &str, refresh: bool) -> Result<Resolved> {
    let gate = {
        let mut pending = core.streams.pending.lock().await;
        Arc::clone(pending.entry(video_id.to_string()).or_default())
    };
    let _held = gate.lock().await;
    let result = resolve(core, video_id, refresh).await;
    core.streams.pending.lock().await.remove(video_id);
    result
}

pub async fn get_audio_stream(core: &Arc<Core>, video_id: &str, refresh: bool) -> Result<Value> {
    let resolved = resolve_once(core, video_id, refresh).await?;
    Ok(served(core, video_id, &resolved))
}

/// Resolve the next song while this one plays, so a skip starts at once.
pub fn prefetch(core: &Arc<Core>, video_id: &str) -> Value {
    let core = Arc::clone(core);
    let id = video_id.to_string();
    tokio::spawn(async move {
        if let Err(e) = resolve_once(&core, &id, false).await {
            log::info!("Prefetch of {id} failed: {e:#}");
        }
    });
    Value::Null
}

const ANALYSIS_NUMBERS: [&str; 6] = ["v", "duration", "start", "end", "tailStart", "bpm"];
const GRID_NUMBERS: [&str; 7] = ["period", "anchor", "confidence", "barConfidence", "from", "until", "jitter"];

fn finite(value: &Value, keys: &[&str]) -> bool {
    keys.iter().all(|key| value.get(key).and_then(Value::as_f64).is_some_and(f64::is_finite))
}

/// What the page measured of a song's beat, or null for a song it has not measured.
pub fn get_track_analysis(core: &Arc<Core>, video_id: &str) -> Value {
    core.store.read(&TRACK_ANALYSIS, video_id).map(|e| (*e.payload).clone()).unwrap_or(Value::Null)
}

/// Keeps the page's measurement of a song. The page decodes and measures; this
/// only refuses a shape the player could not plan from.
pub fn store_track_analysis(core: &Arc<Core>, video_id: &str, analysis: &Value) -> Result<Value> {
    let grid = |key: &str| match analysis.get(key) {
        None | Some(Value::Null) => Some(Value::Null),
        Some(grid) if finite(grid, &GRID_NUMBERS) => {
            Some(Value::Object(GRID_NUMBERS.iter().map(|k| (k.to_string(), grid[*k].clone())).collect()))
        }
        Some(_) => None,
    };
    let (Some(intro), Some(outro)) = (grid("intro"), grid("outro")) else {
        bail!("The track analysis has a beat grid with a missing number");
    };
    if video_id.is_empty() || !finite(analysis, &ANALYSIS_NUMBERS) {
        bail!("The track analysis is missing a number");
    }
    let mut payload: serde_json::Map<String, Value> =
        ANALYSIS_NUMBERS.iter().map(|k| (k.to_string(), analysis[*k].clone())).collect();
    payload.insert("intro".into(), intro);
    payload.insert("outro".into(), outro);
    let payload = Value::Object(payload);
    core.store.write(&TRACK_ANALYSIS, video_id, &payload);
    Ok(payload)
}
