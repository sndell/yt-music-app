//! Discord rich presence for the song that is playing, over Discord's local pipe.
//!
//! The application id ships with the app. It is not a secret: the pipe has no
//! authentication, so the id only picks the name and art the card shows under.
//! Nothing is sent while Discord is closed or the setting is off.

use discord_rich_presence::{DiscordIpc, DiscordIpcClient};
use parking_lot::{Condvar, Mutex};
use regex::Regex;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::mpsc;
use std::sync::{Arc, OnceLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use ytm_core::Core;

const CLIENT_ID: &str = "1558993268094668981";
const PREF_KEY: &str = "discord";
const MAX_IMAGE_LEN: usize = 256;
const MIN_INTERVAL: Duration = Duration::from_secs(1);
// Discord takes five SET_ACTIVITY calls per twenty seconds for one user and app
// and drops the rest with no error frame, so a skipped-through queue would
// leave the card on a song two tracks back with nothing in the log.
const RATE_LIMIT: usize = 5;
const RATE_WINDOW: Duration = Duration::from_secs(20);
// Re-sending the same activity proves the pipe is alive and keeps the card from
// ageing out, for one of the five calls the window allows.
const KEEPALIVE: Duration = Duration::from_secs(20);
const REJECT_BACKOFF: Duration = Duration::from_secs(5);
// Opening the pipe is quick; a client that accepts it and never answers the
// handshake would park the thread for the session without a deadline.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(12);
const RESPONSE_TIMEOUT: Duration = Duration::from_secs(8);
const MAX_IMAGE_MEMO: usize = 256;

#[derive(Clone, PartialEq)]
struct Track {
    title: String,
    artist: String,
    album: String,
    playing: bool,
    elapsed: f64,
    duration: f64,
    artwork: String,
    video_id: String,
    /// The wall clock this position belongs to, so a publish that waits does
    /// not draw the bar from a stale position.
    started_at: f64,
}

impl Track {
    fn key(&self) -> String {
        format!(
            "{}\u{1}{}\u{1}{}\u{1}{}\u{1}{:.1}\u{1}{:.1}\u{1}{}\u{1}{}",
            self.title, self.artist, self.album, self.playing, self.elapsed, self.duration, self.artwork, self.video_id
        )
    }
}

#[derive(Clone)]
enum Desired {
    Idle,
    Clear,
    Show(Track),
}

impl Desired {
    fn key(&self) -> Option<String> {
        match self {
            Desired::Idle => None,
            Desired::Clear => Some("clear".into()),
            Desired::Show(t) => Some(t.key()),
        }
    }
}

struct Shared {
    enabled: bool,
    connected: bool,
    state: &'static str,
    message: String,
    desired: Desired,
    epoch: u64,
    rejected: bool,
    wedged: bool,
    stop: bool,
    wake: bool,
}

struct Inner {
    shared: Mutex<Shared>,
    signal: Condvar,
    core: Arc<Core>,
}

pub struct Discord {
    inner: Arc<Inner>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

fn disabled_by_env() -> bool {
    std::env::var("YTM_DISCORD").as_deref() == Ok("0")
}

fn now_secs() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

fn flag(v: &Value) -> bool {
    match v {
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0),
        Value::String(s) => matches!(s.trim().to_lowercase().as_str(), "1" | "true" | "yes"),
        _ => false,
    }
}

fn seconds(v: &Value) -> f64 {
    let n = match v {
        Value::Number(n) => n.as_f64().unwrap_or(0.0),
        Value::String(s) => s.trim().parse().unwrap_or(0.0),
        _ => 0.0,
    };
    if n.is_finite() && n >= 0.0 { n } else { 0.0 }
}

fn text(v: &Value) -> String {
    match v {
        Value::String(s) => s.trim().to_string(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

fn clip(value: &str, limit: usize) -> String {
    let value = value.split_whitespace().collect::<Vec<_>>().join(" ");
    if value.chars().count() <= limit {
        return value;
    }
    if limit <= 1 {
        return value.chars().take(limit).collect();
    }
    let cut: String = value.chars().take(limit - 1).collect();
    format!("{}\u{2026}", cut.trim_end())
}

fn video_id_ok(id: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^[A-Za-z0-9_-]{11}$").expect("static regex")).is_match(id)
}

/// An https cover Discord can fetch. Google thumbnails are asked for at 512px.
fn cover_url(artwork: &str, video_id: &str) -> Option<String> {
    let artwork = artwork.trim();
    let mut candidates = Vec::new();
    if artwork.starts_with("https://") {
        if artwork.contains("googleusercontent.com") || artwork.contains("ggpht.com") {
            let base = artwork.split('=').next().unwrap_or(artwork);
            candidates.push(format!("{base}=w512-h512-l90-rj"));
        } else {
            candidates.push(artwork.to_string());
        }
    }
    if video_id_ok(video_id) {
        candidates.push(format!("https://i.ytimg.com/vi/{video_id}/hqdefault.jpg"));
    }
    candidates.into_iter().find(|u| u.len() <= MAX_IMAGE_LEN)
}

fn listening_state(artist: &str, album: &str) -> String {
    let artist = clip(artist, 128);
    let album = clip(album, 128);
    let line = if !artist.is_empty() && !album.is_empty() && !artist.to_lowercase().contains(&album.to_lowercase()) {
        format!("{artist} \u{2014} {album}")
    } else if !artist.is_empty() {
        artist
    } else if !album.is_empty() {
        album
    } else {
        "YouTube Music".into()
    };
    clip(&line, 128)
}

fn listen_url(video_id: &str) -> Option<String> {
    video_id_ok(video_id).then(|| format!("https://music.youtube.com/watch?v={video_id}"))
}

/// The image key Discord takes: the cover URL (0), its proxy form (1), or none (2).
fn image_form(url: Option<&str>, mode: u8) -> Option<String> {
    let url = url?;
    match mode {
        0 => Some(url.to_string()),
        1 => {
            let (protocol, rest) = url.split_once("://")?;
            let proxied = format!("mp:external/ytmusic/{protocol}/{rest}");
            (proxied.len() <= MAX_IMAGE_LEN).then_some(proxied)
        }
        _ => None,
    }
}

fn activity(track: &Track, buttons: bool, image: Option<String>) -> Value {
    let url = listen_url(&track.video_id);
    let details = match clip(&track.title, 128) {
        t if t.is_empty() => "YouTube Music".to_string(),
        t => t,
    };
    // 2 is LISTENING; status_display_type 2 names the card after `details`.
    let mut a = json!({
        "type": 2,
        "status_display_type": 2,
        "details": details,
        "state": listening_state(&track.artist, &track.album),
    });
    let mut assets = serde_json::Map::new();
    if let Some(url) = &url {
        a["details_url"] = json!(url);
        assets.insert("large_url".into(), json!(url));
    }
    // No large_text: Discord prints it as its own line, and the album is
    // already in the artist line.
    if let Some(image) = image {
        assets.insert("large_image".into(), json!(image));
    }
    if !assets.is_empty() {
        a["assets"] = Value::Object(assets);
    }
    if track.playing {
        // Anchored to when the page reported the position, not when the pipe
        // got to it, so a reconnect or a wait on the rate window cannot jump
        // the bar backwards.
        let elapsed_ms = (track.elapsed * 1000.0) as i64;
        let start = (track.started_at * 1000.0) as i64;
        let duration_ms = (track.duration * 1000.0) as i64;
        let mut ts = json!({ "start": start });
        if duration_ms > elapsed_ms + 500 {
            ts["end"] = json!(start + duration_ms);
        }
        a["timestamps"] = ts;
    }
    if buttons {
        if let Some(url) = url {
            a["buttons"] = json!([{ "label": "Listen", "url": url }]);
        }
    }
    a
}

enum PipeError {
    /// Discord is closed, restarted, or the pipe broke.
    Unavailable(String),
    /// Discord answered the call with an error frame.
    Rejected(String),
    InvalidId,
}

/// Run one pipe operation on a thread of its own, because a pipe read has no
/// deadline. A timeout abandons the client with the thread.
fn guarded<T: Send + 'static>(
    client: DiscordIpcClient,
    timeout: Duration,
    op: impl FnOnce(&mut DiscordIpcClient) -> Result<T, PipeError> + Send + 'static,
) -> Result<(DiscordIpcClient, T), (Option<DiscordIpcClient>, PipeError)> {
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new()
        .name("discord-pipe".into())
        .spawn(move || {
            let mut client = client;
            let result = op(&mut client);
            let _ = tx.send((client, result));
        })
        .map_err(|e| (None, PipeError::Unavailable(e.to_string())))?;
    match rx.recv_timeout(timeout) {
        Ok((client, Ok(value))) => Ok((client, value)),
        Ok((client, Err(e))) => Err((Some(client), e)),
        Err(_) => Err((None, PipeError::Unavailable("Discord did not answer in time".into()))),
    }
}

fn unavailable(e: impl std::fmt::Display) -> PipeError {
    PipeError::Unavailable(e.to_string())
}

/// Send one command and read frames until its answer, so replies never pile up in the pipe.
fn request(client: &mut DiscordIpcClient, mut body: Value) -> Result<Value, PipeError> {
    let nonce = format!("{:x}", rand_nonce());
    body["nonce"] = json!(nonce);
    client.send(body, 1).map_err(unavailable)?;
    for _ in 0..8 {
        let (op, frame) = client.recv().map_err(unavailable)?;
        if op == 2 {
            return Err(PipeError::Unavailable(format!("Discord closed the pipe: {frame}")));
        }
        if frame.get("nonce").and_then(Value::as_str) != Some(nonce.as_str()) {
            continue;
        }
        if frame.get("evt").and_then(Value::as_str) == Some("ERROR") {
            let message = frame.pointer("/data/message").and_then(Value::as_str).unwrap_or("error");
            return Err(PipeError::Rejected(message.to_string()));
        }
        return Ok(frame);
    }
    Err(PipeError::Unavailable("Discord sent no answer for the call".into()))
}

fn rand_nonce() -> u128 {
    let t = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    t ^ (std::process::id() as u128) << 64
}

fn handshake(client: &mut DiscordIpcClient) -> Result<(), PipeError> {
    client.connect_ipc().map_err(unavailable)?;
    client.send(json!({ "v": 1, "client_id": CLIENT_ID }), 0).map_err(unavailable)?;
    let (op, frame) = client.recv().map_err(unavailable)?;
    if op == 2 {
        let message = frame.get("message").and_then(Value::as_str).unwrap_or("");
        let code = frame.get("code").and_then(Value::as_i64).unwrap_or(0);
        if code == 4000 || message.to_lowercase().contains("client id") {
            return Err(PipeError::InvalidId);
        }
        return Err(PipeError::Unavailable(format!("Discord closed the handshake: {frame}")));
    }
    Ok(())
}

fn set_activity(activity: Option<Value>) -> Value {
    json!({
        "cmd": "SET_ACTIVITY",
        "args": { "pid": std::process::id(), "activity": activity },
    })
}

/// What the worker thread keeps between ticks.
struct Worker {
    inner: Arc<Inner>,
    client: Option<DiscordIpcClient>,
    shown: bool,
    sent_key: Option<String>,
    sent_epoch: Option<u64>,
    keepalive_at: Instant,
    failed_key: Option<String>,
    retry_at: Instant,
    last_ipc: Option<Instant>,
    slots: Vec<Instant>,
    image_modes: HashMap<String, u8>,
    backoff: Duration,
    reported_wait: bool,
    allow_buttons: bool,
}

/// A tick that has to wait: for the rate window, or a pipe that is not there.
struct Retry(Duration);

impl Discord {
    pub fn start(core: Arc<Core>) -> Self {
        let enabled = load_enabled(&core);
        let active = enabled && !disabled_by_env();
        let inner = Arc::new(Inner {
            shared: Mutex::new(Shared {
                enabled,
                connected: false,
                state: if active { "connecting" } else { "off" },
                message: if active { "Connecting to Discord...".into() } else { String::new() },
                desired: Desired::Idle,
                epoch: 0,
                rejected: false,
                wedged: false,
                stop: false,
                wake: active,
            }),
            signal: Condvar::new(),
            core,
        });
        let worker = inner.clone();
        let thread = std::thread::Builder::new()
            .name("discord-presence".into())
            .spawn(move || Worker::new(worker).run())
            .ok();
        Self { inner, thread: Mutex::new(thread) }
    }

    pub fn status(&self) -> Value {
        snapshot(&self.inner.shared.lock())
    }

    pub fn configure(&self, enabled: &Value) -> Value {
        // The environment turned it off, so the switch must not save a choice
        // that would never take effect.
        if disabled_by_env() {
            return self.status();
        }
        let on = flag(enabled);
        let snapshot = {
            let mut s = self.inner.shared.lock();
            s.enabled = on;
            s.rejected = false;
            s.wedged = false;
            s.epoch += 1;
            s.connected = false;
            if on {
                s.state = "connecting";
                s.message = "Connecting to Discord...".into();
            } else {
                s.state = "off";
                s.message.clear();
            }
            s.wake = true;
            snapshot(&s)
        };
        self.inner.core.prefs.set_raw(PREF_KEY, json!({ "enabled": on }));
        self.inner.signal.notify_all();
        snapshot
    }

    pub fn update(&self, args: &[Value]) {
        let arg = |i: usize| args.get(i).cloned().unwrap_or(Value::Null);
        let title = text(&arg(0));
        let desired = if title.is_empty() || !flag(&arg(3)) {
            // A paused song is not shown at all: Discord would keep a frozen
            // bar and the old track on screen.
            Desired::Clear
        } else {
            let duration = seconds(&arg(5));
            let mut position = seconds(&arg(4));
            if duration > 0.0 {
                position = position.min(duration);
            }
            let position = position.min(24.0 * 60.0 * 60.0);
            Desired::Show(Track {
                title,
                artist: text(&arg(1)),
                album: text(&arg(2)),
                playing: true,
                elapsed: position,
                duration,
                artwork: text(&arg(6)),
                video_id: text(&arg(7)),
                started_at: now_secs() - position,
            })
        };
        {
            let mut s = self.inner.shared.lock();
            let mut desired = desired;
            // The same song sent again keeps its anchor, so a repeated report
            // cannot nudge the progress bar.
            if let (Desired::Show(prev), Desired::Show(next)) = (&s.desired, &mut desired) {
                if prev.key() == next.key() {
                    next.started_at = prev.started_at;
                }
            }
            s.desired = desired;
            s.wake = true;
        }
        self.inner.signal.notify_all();
    }

    pub fn shutdown(&self) {
        {
            let mut s = self.inner.shared.lock();
            s.stop = true;
            s.wake = true;
        }
        self.inner.signal.notify_all();
        if let Some(thread) = self.thread.lock().take() {
            let deadline = Instant::now() + Duration::from_secs(2);
            while !thread.is_finished() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(20));
            }
        }
    }
}

/// The saved switch, in `preferences.json` under `discord`. The Python build
/// kept it in `discord.json` and defaulted to on, so that file is the fallback.
fn load_enabled(core: &Core) -> bool {
    if let Some(enabled) = core.prefs.raw(PREF_KEY).and_then(|v| v.get("enabled").and_then(Value::as_bool)) {
        return enabled;
    }
    std::fs::read(ytm_core::paths::data_dir().join("discord.json"))
        .ok()
        .and_then(|raw| serde_json::from_slice::<Value>(&raw).ok())
        .map(|v| v.get("enabled").and_then(Value::as_bool).unwrap_or(false))
        .unwrap_or(true)
}

fn snapshot(s: &Shared) -> Value {
    if disabled_by_env() {
        return json!({
            "enabled": false,
            "connected": false,
            "state": "off",
            "message": "Discord rich presence is off for this instance.",
        });
    }
    json!({ "enabled": s.enabled, "connected": s.connected, "state": s.state, "message": s.message })
}

impl Worker {
    fn new(inner: Arc<Inner>) -> Self {
        let now = Instant::now();
        Self {
            inner,
            client: None,
            shown: false,
            sent_key: None,
            sent_epoch: None,
            keepalive_at: now,
            failed_key: None,
            retry_at: now,
            last_ipc: None,
            slots: Vec::new(),
            image_modes: HashMap::new(),
            backoff: Duration::from_secs(2),
            reported_wait: false,
            allow_buttons: true,
        }
    }

    fn run(mut self) {
        let mut delay: Option<Duration> = None;
        loop {
            {
                let mut s = self.inner.shared.lock();
                if !s.wake && !s.stop {
                    match delay {
                        Some(d) => {
                            self.inner.signal.wait_for(&mut s, d);
                        }
                        None => self.inner.signal.wait(&mut s),
                    }
                }
                s.wake = false;
                if s.stop {
                    break;
                }
            }
            delay = match self.tick() {
                Ok(d) => d,
                Err(Retry(d)) => Some(d),
            };
        }
        self.drop_client(true);
    }

    fn set(&self, state: &'static str, message: &str) {
        let mut s = self.inner.shared.lock();
        s.state = state;
        s.message = message.to_string();
        s.connected = state == "connected";
    }

    fn tick(&mut self) -> Result<Option<Duration>, Retry> {
        let (enabled, desired, epoch, rejected, wedged) = {
            let s = self.inner.shared.lock();
            (s.enabled, s.desired.clone(), s.epoch, s.rejected, s.wedged)
        };
        if disabled_by_env() || !enabled {
            self.sent_key = None;
            self.sent_epoch = None;
            self.drop_client(true);
            return Ok(None);
        }
        if rejected || wedged {
            return Ok(None);
        }
        if let Some(failed) = &self.failed_key {
            let now = Instant::now();
            if desired.key().as_ref() == Some(failed) && now < self.retry_at {
                return Ok(Some((self.retry_at - now).max(Duration::from_millis(500))));
            }
            self.failed_key = None;
        }
        let result = self.ensure().and_then(|ready| {
            if ready { self.publish_desired(&desired, epoch) } else { Ok(Ok(None)) }
        });
        match result {
            Ok(Ok(delay)) => Ok(delay),
            Ok(Err(retry)) => Err(retry),
            Err(PipeError::InvalidId) => {
                self.inner.shared.lock().rejected = true;
                self.drop_client(false);
                self.set("invalid", "Discord rejected this app's application ID.");
                log::warn!("Discord rejected the application ID");
                Ok(None)
            }
            Err(PipeError::Unavailable(reason)) | Err(PipeError::Rejected(reason)) => {
                self.drop_client(false);
                if !self.reported_wait {
                    log::info!("Discord rich presence is waiting: {reason}");
                    self.reported_wait = true;
                }
                self.set("waiting", "Discord isn't reachable. If the desktop app is already open, restart it.");
                let delay = self.backoff;
                self.backoff = (self.backoff * 2).min(Duration::from_secs(30));
                Err(Retry(delay))
            }
        }
    }

    fn ensure(&mut self) -> Result<bool, PipeError> {
        if self.client.is_some() {
            return Ok(true);
        }
        self.set("connecting", "Connecting to Discord...");
        let client = DiscordIpcClient::new(CLIENT_ID).map_err(unavailable)?;
        let client = match guarded(client, CONNECT_TIMEOUT, handshake) {
            Ok((client, ())) => client,
            Err((None, PipeError::Unavailable(_))) => {
                // Accepted the pipe and never answered: remembered, so the
                // retries do not pile up parked threads. The switch clears it.
                self.inner.shared.lock().wedged = true;
                log::warn!(
                    "Discord accepted the connection but never answered the handshake; \
                     not retrying until the setting is turned off and on"
                );
                return Err(PipeError::Unavailable("handshake timed out".into()));
            }
            Err((client, e)) => {
                if let Some(mut c) = client {
                    let _ = c.close();
                }
                return Err(e);
            }
        };
        let keep = {
            let s = self.inner.shared.lock();
            !s.stop && s.enabled
        };
        if !keep {
            let mut client = client;
            let _ = client.close();
            return Ok(false);
        }
        self.client = Some(client);
        self.allow_buttons = true;
        self.reported_wait = false;
        self.backoff = Duration::from_secs(2);
        self.sent_key = None;
        log::info!("Discord rich presence connected");
        Ok(true)
    }

    /// Spend one of Discord's calls, or say how long to wait for one.
    fn take_slot(&mut self) -> Result<(), Retry> {
        let now = Instant::now();
        if let Some(last) = self.last_ipc {
            if now - last < MIN_INTERVAL {
                return Err(Retry(MIN_INTERVAL - (now - last)));
            }
        }
        self.slots.retain(|slot| now - *slot < RATE_WINDOW);
        if self.slots.len() >= RATE_LIMIT {
            return Err(Retry(RATE_WINDOW - (now - self.slots[0]) + Duration::from_millis(200)));
        }
        self.slots.push(now);
        self.last_ipc = Some(now);
        Ok(())
    }

    /// Keep the image form Discord took for this cover, so a refused cover
    /// does not cost two or three of the five calls on every publish.
    fn remember_image(&mut self, url: &str, mode: u8) {
        if self.image_modes.len() >= MAX_IMAGE_MEMO {
            self.image_modes.clear();
        }
        self.image_modes.insert(url.to_string(), mode);
    }

    fn call(&mut self, body: Value) -> Result<Value, PipeError> {
        let Some(client) = self.client.take() else {
            return Err(PipeError::Unavailable("not connected".into()));
        };
        match guarded(client, RESPONSE_TIMEOUT, move |c| request(c, body)) {
            Ok((client, frame)) => {
                self.client = Some(client);
                Ok(frame)
            }
            Err((client, e)) => {
                self.client = client;
                Err(e)
            }
        }
    }

    /// The outer error is the pipe; the inner one a wait for the rate window.
    fn publish_desired(&mut self, desired: &Desired, epoch: u64) -> Result<Result<Option<Duration>, Retry>, PipeError> {
        if matches!(desired, Desired::Idle) {
            self.mark_connected();
            return Ok(Ok(None));
        }
        let key = desired.key();
        let now = Instant::now();
        if key == self.sent_key && Some(epoch) == self.sent_epoch {
            match desired {
                Desired::Clear => return Ok(Ok(None)),
                _ if now < self.keepalive_at => {
                    return Ok(Ok(Some((self.keepalive_at - now).max(Duration::from_millis(500)))))
                }
                _ => {}
            }
        }
        let outcome = match desired {
            Desired::Clear => {
                if self.shown && self.client.is_some() {
                    if let Err(retry) = self.take_slot() {
                        return Ok(Err(retry));
                    }
                    self.call(set_activity(None)).map(|_| log::info!("Discord presence cleared"))
                } else {
                    Ok(())
                }
                .map(|()| self.shown = false)
            }
            Desired::Show(track) => match self.publish(track)? {
                Ok(()) => {
                    self.shown = true;
                    Ok(())
                }
                Err(Ok(retry)) => return Ok(Err(retry)),
                Err(Err(e)) => Err(e),
            },
            Desired::Idle => Ok(()),
        };
        match outcome {
            Ok(()) => {}
            Err(PipeError::Rejected(reason)) => {
                // Not delivered: the same song is tried again rather than the
                // card staying on the previous one for the whole track.
                log::warn!("Discord rejected presence: {reason}");
                self.failed_key = key;
                self.retry_at = Instant::now() + REJECT_BACKOFF;
                self.set("error", "Couldn't update Discord presence.");
                return Ok(Ok(Some(REJECT_BACKOFF)));
            }
            Err(e) => return Err(e),
        }
        self.sent_key = key;
        self.sent_epoch = Some(epoch);
        self.failed_key = None;
        self.keepalive_at = Instant::now() + KEEPALIVE;
        self.mark_connected();
        Ok(Ok(match desired {
            Desired::Show(_) => Some(KEEPALIVE),
            _ => None,
        }))
    }

    fn mark_connected(&mut self) {
        let still = {
            let s = self.inner.shared.lock();
            s.enabled && !s.stop
        };
        if !still {
            self.drop_client(true);
            return;
        }
        self.set("connected", "Connected to Discord.");
    }

    /// Ok(Ok) published; Ok(Err(Ok)) wait for a slot; Ok(Err(Err)) a refusal left after every fallback.
    #[allow(clippy::type_complexity)]
    fn publish(&mut self, track: &Track) -> Result<Result<(), Result<Retry, PipeError>>, PipeError> {
        let mut buttons = self.allow_buttons;
        let url = cover_url(&track.artwork, &track.video_id);
        let mut mode = url.as_ref().map_or(2, |u| self.image_modes.get(u).copied().unwrap_or(0));
        let mut stripped = false;
        loop {
            if let Err(retry) = self.take_slot() {
                return Ok(Err(Ok(retry)));
            }
            let body = set_activity(Some(activity(track, buttons, image_form(url.as_deref(), mode))));
            match self.call(body) {
                Ok(_) => {
                    self.allow_buttons = buttons;
                    if let Some(u) = &url {
                        self.remember_image(u, mode);
                    }
                    log::info!("Discord presence: {} (playing)", track.title);
                    return Ok(Ok(()));
                }
                Err(PipeError::Rejected(reason)) => {
                    let lower = reason.to_lowercase();
                    if buttons && lower.contains("button") {
                        buttons = false;
                        log::info!("Discord presence buttons are not available for this application");
                        continue;
                    }
                    if let Some(u) = url.clone() {
                        if mode < 2 && ["image", "asset", "url", "icon"].iter().any(|t| lower.contains(t)) {
                            mode += 1;
                            self.remember_image(&u, mode);
                            log::info!("Discord cover was rejected ({reason}); trying another image form");
                            continue;
                        }
                    }
                    if !stripped && (buttons || mode < 2) {
                        buttons = false;
                        mode = 2;
                        if let Some(u) = url.clone() {
                            self.remember_image(&u, mode);
                        }
                        stripped = true;
                        log::info!("Discord rejected the presence payload ({reason}); retrying with text only");
                        continue;
                    }
                    return Ok(Err(Err(PipeError::Rejected(reason))));
                }
                Err(e) => return Err(e),
            }
        }
    }

    fn drop_client(&mut self, clear: bool) {
        let shown = std::mem::replace(&mut self.shown, false);
        let Some(client) = self.client.take() else { return };
        // Closing can block on a dead pipe as much as a read can.
        let _ = guarded(client, Duration::from_secs(2), move |c| {
            if clear && shown {
                let _ = request(c, set_activity(None));
            }
            let _ = c.close();
            Ok(())
        });
    }
}
