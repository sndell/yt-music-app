//! The InnerTube transport: one HTTP client, the WEB_REMIX context, and the
//! signed/anonymous split.
//!
//! Identical requests that overlap share one network round trip
//! (`single_flight`), which is what lets the page prefetch on hover without
//! doubling the call the click makes a moment later.

use super::auth::{Auth, ORIGIN};
use anyhow::{anyhow, bail, Result};
use futures_util::future::{BoxFuture, FutureExt, Shared};
use parking_lot::{Mutex, RwLock};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

pub const USER_AGENT: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/141.0.0.0 Safari/537.36";
pub const API_KEY: &str = "AIzaSyC9XL3ZjWddXya6X74dJoCTL-WEYFDNX30";
const BASE: &str = "https://music.youtube.com/youtubei/v1/";

type Flight = Shared<BoxFuture<'static, std::result::Result<Arc<Value>, Arc<String>>>>;

pub struct Client {
    http: reqwest::Client,
    base: RwLock<String>,
    auth: RwLock<Option<Auth>>,
    visitor: RwLock<Option<String>>,
    js_url: RwLock<Option<String>>,
    /// Held while a visitor id is replaced, so songs that fail together share one.
    renewing: tokio::sync::Mutex<()>,
    inflight: Mutex<HashMap<String, Flight>>,
    pub language: String,
    pub location: RwLock<Option<String>>,
}

pub fn client_version() -> String {
    format!("1.{}.01.00", chrono::Utc::now().format("%Y%m%d"))
}

impl Client {
    pub fn new(auth: Option<Auth>) -> Arc<Self> {
        let http = reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .gzip(true)
            .brotli(true)
            .pool_idle_timeout(Duration::from_secs(90))
            .tcp_keepalive(Duration::from_secs(30))
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(25))
            .build()
            .expect("http client");
        let visitor = auth.as_ref().and_then(|a| a.visitor_id.clone());
        Arc::new(Self {
            http,
            base: RwLock::new(BASE.into()),
            auth: RwLock::new(auth),
            visitor: RwLock::new(visitor),
            js_url: RwLock::new(None),
            renewing: tokio::sync::Mutex::new(()),
            inflight: Mutex::new(HashMap::new()),
            language: "en".into(),
            location: RwLock::new(None),
        })
    }

    pub fn http(&self) -> &reqwest::Client {
        &self.http
    }

    /// Send InnerTube requests somewhere else, so a test can play YouTube.
    #[doc(hidden)]
    pub fn set_base(&self, base: String) {
        *self.base.write() = base;
    }

    pub fn auth(&self) -> Option<Auth> {
        self.auth.read().clone()
    }

    pub fn set_auth(&self, auth: Option<Auth>) {
        *self.auth.write() = auth;
    }

    pub fn signed_in(&self) -> bool {
        self.auth.read().is_some()
    }

    pub fn context(&self) -> Value {
        let mut client = json!({
            "clientName": "WEB_REMIX",
            "clientVersion": client_version(),
            "hl": self.language,
        });
        if let Some(gl) = self.location.read().clone() {
            client["gl"] = json!(gl);
        }
        json!({ "client": client, "user": {} })
    }

    /// The anonymous visitor id YouTube hands every page load. Requests
    /// without one meet the bot wall on the stream clients. It is kept on disk
    /// for a day with the player script's URL, so a warm launch fetches neither.
    pub async fn visitor_id(&self) -> Option<String> {
        if let Some(v) = self.visitor.read().clone() {
            return Some(v);
        }
        self.bootstrap().await.map(|(visitor, _)| visitor)
    }

    /// The player script's URL, from the same page load as the visitor id.
    pub async fn player_js_url(&self) -> Option<String> {
        if let Some(url) = self.js_url.read().clone() {
            return Some(url);
        }
        self.bootstrap().await.map(|(_, js)| js)
    }

    async fn bootstrap(&self) -> Option<(String, String)> {
        let path = crate::paths::data_dir().join("visitor.json");
        let now = chrono::Utc::now().timestamp();
        if let Some(saved) = std::fs::read(&path).ok().and_then(|raw| serde_json::from_slice::<Value>(&raw).ok()) {
            let fresh = saved.get("at").and_then(Value::as_i64).is_some_and(|at| now - at < 24 * 3600);
            if let (true, Some(v), Some(js)) = (fresh, saved.get("visitor").and_then(Value::as_str), saved.get("jsUrl").and_then(Value::as_str)) {
                *self.visitor.write() = Some(v.to_string());
                *self.js_url.write() = Some(js.to_string());
                return Some((v.to_string(), js.to_string()));
            }
        }
        self.mint_visitor(ORIGIN).await
    }

    /// Replace a visitor id YouTube refuses to stream to. False when no new one
    /// could be had. A caller that lost the race to another song's renewal keeps
    /// that song's id instead of asking for one more.
    pub async fn renew_visitor(&self, stale: Option<&str>) -> bool {
        let _held = self.renewing.lock().await;
        if self.visitor.read().as_deref() != stale {
            return true;
        }
        // Either page now and then answers with a redirect loop instead of itself.
        for origin in [ORIGIN, "https://www.youtube.com"] {
            if self.mint_visitor(origin).await.is_some() {
                return true;
            }
        }
        false
    }

    /// Load a page as a new visitor and keep the id it hands out.
    async fn mint_visitor(&self, origin: &str) -> Option<(String, String)> {
        // SOCS=CAI answers the EU consent wall ("reject all"); without it the
        // page is a redirect to consent.youtube.com and carries no ytcfg.
        let page = self.http.get(origin).header("cookie", "SOCS=CAI").send().await.ok()?.text().await.ok()?;
        let visitor = regex::Regex::new(r#""VISITOR_DATA":"([^"]+)""#).ok()?.captures(&page)?.get(1)?.as_str().to_string();
        let js = regex::Regex::new(r#""jsUrl":"([^"]+)""#).ok()?.captures(&page).and_then(|c| c.get(1)).map(|m| m.as_str().to_string()).unwrap_or_default();
        *self.visitor.write() = Some(visitor.clone());
        *self.js_url.write() = Some(js.clone());
        let path = crate::paths::data_dir().join("visitor.json");
        let now = chrono::Utc::now().timestamp();
        let _ = std::fs::write(&path, json!({ "at": now, "visitor": visitor, "jsUrl": js }).to_string());
        Some((visitor, js))
    }

    async fn send(&self, endpoint: &str, mut body: Value, signed: bool) -> Result<Value> {
        let context = self.context();
        if let Some(map) = body.as_object_mut() {
            map.entry("context").or_insert(context);
        }
        let url = format!("{}{endpoint}?alt=json&prettyPrint=false&key={API_KEY}", self.base.read());
        let mut request = self
            .http
            .post(&url)
            .header("content-type", "application/json")
            .header("origin", ORIGIN)
            .header("x-origin", ORIGIN)
            .header("referer", format!("{ORIGIN}/"))
            .header("x-youtube-client-name", "67")
            .header("x-youtube-client-version", client_version());
        if let Some(visitor) = self.visitor_id().await {
            request = request.header("x-goog-visitor-id", visitor);
        }
        if signed {
            let auth = self.auth().ok_or_else(|| anyhow!("Sign in to YouTube Music first."))?;
            request = request
                .header("cookie", &auth.cookie)
                .header("x-goog-authuser", &auth.auth_user)
                .header("authorization", auth.authorization(ORIGIN)?);
        }
        let response = request.json(&body).send().await?;
        let status = response.status();
        let text = response.text().await?;
        if !status.is_success() {
            let message = serde_json::from_str::<Value>(&text)
                .ok()
                .and_then(|v| v.pointer("/error/message").and_then(Value::as_str).map(str::to_string))
                .unwrap_or_else(|| text.chars().take(200).collect());
            bail!("YouTube Music answered HTTP {} for {endpoint}: {message}", status.as_u16());
        }
        Ok(serde_json::from_str(&text)?)
    }

    async fn flight(self: &Arc<Self>, endpoint: &str, body: Value, signed: bool) -> Result<Arc<Value>> {
        let key = format!("{signed}|{endpoint}|{body}");
        let flight = {
            let mut inflight = self.inflight.lock();
            if let Some(existing) = inflight.get(&key) {
                existing.clone()
            } else {
                let me = Arc::clone(self);
                let endpoint = endpoint.to_string();
                let cleanup = key.clone();
                let fut: BoxFuture<'static, _> = async move {
                    let out = me.send(&endpoint, body, signed).await.map(Arc::new).map_err(|e| Arc::new(format!("{e:#}")));
                    me.inflight.lock().remove(&cleanup);
                    out
                }
                .boxed();
                let shared = fut.shared();
                inflight.insert(key, shared.clone());
                shared
            }
        };
        flight.await.map_err(|e| anyhow!("{e}"))
    }

    /// A request signed as the account when there is one, anonymous otherwise.
    pub async fn post(self: &Arc<Self>, endpoint: &str, body: Value) -> Result<Arc<Value>> {
        let signed = self.signed_in();
        self.flight(endpoint, body, signed).await
    }

    /// A request that must carry the account; fails when signed out.
    pub async fn post_signed(self: &Arc<Self>, endpoint: &str, body: Value) -> Result<Arc<Value>> {
        self.flight(endpoint, body, true).await
    }

    /// A request that must not carry the account (search fallback, timed lyrics).
    pub async fn post_anon(self: &Arc<Self>, endpoint: &str, body: Value) -> Result<Arc<Value>> {
        self.flight(endpoint, body, false).await
    }

    pub async fn browse(self: &Arc<Self>, browse_id: &str, params: Option<&str>) -> Result<Arc<Value>> {
        let mut body = json!({ "browseId": browse_id });
        if let Some(p) = params {
            body["params"] = json!(p);
        }
        self.post("browse", body).await
    }

    /// A continuation of an earlier browse, by its token.
    pub async fn browse_continuation(self: &Arc<Self>, token: &str) -> Result<Arc<Value>> {
        self.post("browse", json!({ "continuation": token })).await
    }

    /// The same request sent from an arbitrary client context, anonymous, to
    /// an arbitrary InnerTube host. Used for the mobile lyrics client and the
    /// stream clients, which present themselves as something other than web.
    pub async fn post_as(
        &self,
        host: &str,
        endpoint: &str,
        client: Value,
        mut body: Value,
        headers: &[(&str, String)],
    ) -> Result<Value> {
        body["context"] = json!({ "client": client });
        let url = format!("{host}/youtubei/v1/{endpoint}?prettyPrint=false&key={API_KEY}");
        let mut request = self.http.post(&url).header("content-type", "application/json");
        if let Some(visitor) = self.visitor_id().await {
            request = request.header("x-goog-visitor-id", visitor);
        }
        for (name, value) in headers {
            request = request.header(*name, value);
        }
        let response = request.json(&body).send().await?;
        let status = response.status();
        let text = response.text().await?;
        if !status.is_success() {
            bail!("HTTP {} from {endpoint}", status.as_u16());
        }
        Ok(serde_json::from_str(&text)?)
    }
}
