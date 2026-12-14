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
        let state = AppState { http, shared: Arc::clone(&shared) };
        std::thread::Builder::new()
            .name("audio-proxy".into())
            .spawn(move || {
                let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().expect("proxy runtime");
                runtime.block_on(async move {
                    let listener = tokio::net::TcpListener::from_std(listener).expect("proxy listener");
                    let app = Router::new().route("/audio/{token}", get(audio).options(audio)).with_state(state);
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

    /// Whether the player's read of this upstream URL was refused.
    pub fn refused(&self, url: &str) -> bool {
        self.shared.refused.lock().contains(url)
    }
}
