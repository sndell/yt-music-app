//! The loopback audio proxy.
//!
//! googlevideo answers CORS only for youtube.com, and a media element without
//! CORS is tainted: the Web Audio equalizer would output silence. So the page
//! plays `http://127.0.0.1:<port>/audio/<token>`, and this server replays the
//! element's `Range` at googlevideo and answers CORS itself. Only URLs the
//! stream resolver registered get a token, so the port is not an open proxy.
//!
//! It runs on its own thread and runtime, so it is up before any window and
//! keeps streaming while the UI thread is busy.

use axum::body::Body;
use axum::extract::{Path, State};
use base64::Engine;
use sha2::{Digest, Sha256};
use std::path::PathBuf;
use std::time::Duration;
use axum::http::{HeaderMap, HeaderValue, Method, Response, StatusCode};
use axum::routing::get;
use axum::Router;
use futures_util::TryStreamExt;
use parking_lot::Mutex;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

#[derive(Default)]
struct Shared {
    tokens: Mutex<HashMap<String, (String, String)>>,
    refused: Mutex<HashSet<String>>,
}

pub struct Proxy {
    port: u16,
    shared: Arc<Shared>,
}

#[derive(Clone)]
struct AppState {
    http: reqwest::Client,
    shared: Arc<Shared>,
    images: PathBuf,
}

/// Hosts the image route fetches from, so the port is not an open proxy.
const IMAGE_HOSTS: &[&str] = &["googleusercontent.com", "ggpht.com", "ytimg.com", "gstatic.com"];
const IMAGE_PREFIX: &str = "/img/";
/// Covers kept on disk before the oldest are pruned at startup.
const IMAGE_CACHE_BYTES: u64 = 300 * 1024 * 1024;

fn image_allowed(url: &str) -> bool {
    url::Url::parse(url).ok().is_some_and(|u| {
        u.scheme() == "https" && u.host_str().is_some_and(|h| IMAGE_HOSTS.iter().any(|allowed| h == *allowed || h.ends_with(&format!(".{allowed}"))))
    })
}

/// Covers go through here instead of straight to Google: yt3.googleusercontent
/// answers a burst of requests (a home page is about fifty covers) with HTTP
/// 429, and a cover read once is then served from disk on every later view.
async fn image(
    State(state): State<AppState>,
    Path(encoded): Path<String>,
    axum::extract::Query(query): axum::extract::Query<HashMap<String, String>>,
) -> Response<Body> {
    let reply = Response::builder().header("access-control-allow-origin", "*").header("cross-origin-resource-policy", "cross-origin");
    let Some(url) = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(encoded.as_bytes()).ok().and_then(|b| String::from_utf8(b).ok()) else {
        return reply.status(StatusCode::BAD_REQUEST).body(Body::empty()).unwrap();
    };
    if !image_allowed(&url) {
        return reply.status(StatusCode::FORBIDDEN).body(Body::empty()).unwrap();
    }
    // `?size=N` asks Google's image host for the same picture at N pixels,
    // which it takes in the URL (`=w60-h60-l90-rj` or `=s192`).
    let url = match query.get("size").and_then(|s| s.parse::<u32>().ok()).filter(|n| (16..=2048).contains(n)) {
        Some(n) if url.contains("googleusercontent.com") || url.contains("ggpht.com") => {
            let sized = regex::Regex::new(r"=w\d+-h\d+").unwrap().replace(&url, format!("=w{n}-h{n}").as_str()).to_string();
            regex::Regex::new(r"=s\d+").unwrap().replace(&sized, format!("=s{n}").as_str()).to_string()
        }
        _ => url,
    };
    let file = state.images.join(hex::encode(&Sha256::digest(url.as_bytes())[..16]));
    let cached = tokio::fs::read(&file).await.ok().filter(|b| !b.is_empty());
    let bytes = match cached {
        Some(bytes) => bytes,
        None => {
            let mut fetched = None;
            for attempt in 0..4u64 {
                if attempt > 0 {
                    tokio::time::sleep(Duration::from_millis(250 * attempt * attempt)).await;
                }
                match state.http.get(&url).timeout(Duration::from_secs(15)).send().await {
                    Ok(r) if r.status().is_success() => {
                        fetched = r.bytes().await.ok().map(|b| b.to_vec());
                        break;
                    }
                    Ok(r) if r.status().as_u16() == 429 || r.status().is_server_error() => continue,
                    _ => break,
                }
            }
            let Some(bytes) = fetched else {
                return reply.status(StatusCode::BAD_GATEWAY).body(Body::empty()).unwrap();
            };
            let (file, body) = (file.clone(), bytes.clone());
            tokio::spawn(async move {
                let tmp = file.with_extension("tmp");
                if tokio::fs::write(&tmp, &body).await.is_ok() {
                    let _ = tokio::fs::rename(&tmp, &file).await;
                }
            });
            bytes
        }
    };
    let kind = match image::guess_format(&bytes) {
        Ok(image::ImageFormat::Png) => "image/png",
        Ok(image::ImageFormat::WebP) => "image/webp",
        Ok(image::ImageFormat::Gif) => "image/gif",
        _ => "image/jpeg",
    };
    reply
        .status(StatusCode::OK)
        .header("content-type", kind)
        .header("cache-control", "public, max-age=604800, immutable")
        .body(Body::from(bytes))
        .unwrap()
}

/// Drop the least recently written covers once the folder passes its budget.
fn prune_images(dir: &std::path::Path) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut files: Vec<_> = entries
        .flatten()
        .filter_map(|e| {
            let meta = e.metadata().ok()?;
            Some((meta.modified().ok()?, meta.len(), e.path()))
        })
        .collect();
    let mut total: u64 = files.iter().map(|f| f.1).sum();
    if total <= IMAGE_CACHE_BYTES {
        return;
    }
    files.sort_by_key(|f| f.0);
    for (_, len, path) in files {
        if total <= IMAGE_CACHE_BYTES * 3 / 4 {
            break;
        }
        if std::fs::remove_file(&path).is_ok() {
            total -= len;
        }
    }
}

const CORS: [(&str, &str); 4] = [
    ("access-control-allow-origin", "*"),
    ("access-control-allow-headers", "range"),
    ("access-control-expose-headers", "content-length, content-range, accept-ranges"),
    ("cross-origin-resource-policy", "cross-origin"),
];

async fn audio(State(state): State<AppState>, Path(token): Path<String>, method: Method, headers: HeaderMap) -> Response<Body> {
    let mut reply = Response::builder();
    for (k, v) in CORS {
        reply = reply.header(k, v);
    }
    if method == Method::OPTIONS {
        return reply.status(StatusCode::NO_CONTENT).body(Body::empty()).unwrap();
    }
    let Some((url, agent)) = state.shared.tokens.lock().get(&token).cloned() else {
        return reply.status(StatusCode::NOT_FOUND).body(Body::empty()).unwrap();
    };
    let range = headers.get("range").and_then(|v| v.to_str().ok()).unwrap_or("bytes=0-").to_string();
    let upstream = state.http.get(&url).header("user-agent", &agent).header("range", &range).send().await;
    let upstream = match upstream {
        Ok(r) => r,
        Err(e) => {
            log::warn!("Audio proxy: upstream failed for Range {range}: {e}");
            return reply.status(StatusCode::BAD_GATEWAY).body(Body::empty()).unwrap();
        }
    };
    let status = upstream.status();
    if status.as_u16() >= 400 {
        log::warn!("Audio proxy: {token} upstream HTTP {} for Range {range}", status.as_u16());
        if status.as_u16() != 416 {
            state.shared.refused.lock().insert(url.clone());
        }
    }
    reply = reply.status(status.as_u16()).header("accept-ranges", "bytes");
    for name in ["content-type", "content-length", "content-range"] {
        if let Some(value) = upstream.headers().get(name) {
            if let Ok(v) = HeaderValue::from_bytes(value.as_bytes()) {
                reply = reply.header(name, v);
            }
        }
    }
    let stream = upstream.bytes_stream().map_err(std::io::Error::other);
    reply.body(Body::from_stream(stream)).unwrap()
}

impl Proxy {
    pub fn start(http: reqwest::Client) -> Self {
        let shared = Arc::new(Shared::default());
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind audio proxy");
        listener.set_nonblocking(true).ok();
        let port = listener.local_addr().map(|a| a.port()).unwrap_or(0);
        let images = crate::paths::cache_dir().join("img");
        let _ = std::fs::create_dir_all(&images);
        let prune_dir = images.clone();
        std::thread::spawn(move || prune_images(&prune_dir));
        let state = AppState { http, shared: Arc::clone(&shared), images };
        std::thread::Builder::new()
            .name("audio-proxy".into())
            .spawn(move || {
                let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().expect("proxy runtime");
                runtime.block_on(async move {
                    let listener = tokio::net::TcpListener::from_std(listener).expect("proxy listener");
                    let app = Router::new()
                        .route("/audio/{token}", get(audio).options(audio))
                        .route("/img/{encoded}", get(image))
                        .with_state(state);
                    if let Err(e) = axum::serve(listener, app).await {
                        log::error!("Audio proxy stopped: {e}");
                    }
                });
            })
            .ok();
        log::info!("Audio proxy on 127.0.0.1:{port}");
        Self { port, shared }
    }

    /// Register a resolved URL and return the address the page plays.
    pub fn register(&self, video_id: &str, url: &str, user_agent: &str) -> String {
        let token = format!("{video_id}-{:08x}", rand::random::<u32>());
        let mut tokens = self.shared.tokens.lock();
        if tokens.len() > 256 {
            tokens.clear();
        }
        tokens.insert(token.clone(), (url.to_string(), user_agent.to_string()));
        format!("http://127.0.0.1:{}/audio/{token}", self.port)
    }

    /// The local address that serves (and caches) one cover.
    pub fn image_url(&self, url: &str) -> String {
        if !image_allowed(url) {
            return url.to_string();
        }
        format!("http://127.0.0.1:{}{IMAGE_PREFIX}{}", self.port, base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(url))
    }

    /// The Google URL behind a local cover address, for callers that must
    /// hand the real one on (Discord, the media overlay, colour reads).
    pub fn original_url(&self, url: &str) -> String {
        let prefix = format!("http://127.0.0.1:{}{IMAGE_PREFIX}", self.port);
        url.strip_prefix(&prefix)
            .and_then(|enc| base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(enc).ok())
            .and_then(|b| String::from_utf8(b).ok())
            .unwrap_or_else(|| url.to_string())
    }

    /// Point every cover in a payload at the local image route. Done per
    /// response, not in the store, because the port changes every launch.
    pub fn localize_images(&self, value: &mut serde_json::Value) {
        use serde_json::Value;
        match value {
            Value::Object(map) => {
                for (key, child) in map.iter_mut() {
                    if key == "thumbnails" || key == "thumbnail" {
                        if let Value::Array(list) = child {
                            for item in list {
                                if let Some(Value::String(url)) = item.get_mut("url") {
                                    *url = self.image_url(url);
                                }
                            }
                            continue;
                        }
                    }
                    self.localize_images(child);
                }
            }
            Value::Array(list) => list.iter_mut().for_each(|v| self.localize_images(v)),
            _ => {}
        }
    }

    /// Whether the player's read of this upstream URL was refused.
    pub fn refused(&self, url: &str) -> bool {
        self.shared.refused.lock().contains(url)
    }
}
