//! Browser sign-in: a cookie jar copied from a signed-in music.youtube.com
//! session, plus the account index (`x-goog-authuser`).
//!
//! It is saved as `browser.json` in the header shape the previous build (and
//! ytmusicapi) wrote, so an existing sign-in carries over. There is no
//! refresh token: Google stops accepting the copy after a while, and only a
//! page load in the signed-in WebView profile mints a fresh set.

use anyhow::{anyhow, bail, Result};
use serde_json::{json, Map, Value};
use sha1::{Digest, Sha1};
use std::path::Path;

pub const ORIGIN: &str = "https://music.youtube.com";

#[derive(Debug, Clone)]
pub struct Auth {
    pub cookie: String,
    pub auth_user: String,
    pub visitor_id: Option<String>,
}

fn header(map: &Map<String, Value>, name: &str) -> Option<String> {
    map.iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .and_then(|(_, v)| v.as_str().map(str::to_string))
}

pub fn cookie_value(cookie: &str, name: &str) -> Option<String> {
    cookie.split(';').find_map(|part| {
        let (key, value) = part.trim().split_once('=')?;
        (key.trim() == name).then(|| value.trim().trim_matches('"').to_string())
    })
}

impl Auth {
    pub fn new(cookie: String, auth_user: String) -> Result<Self> {
        let auth = Self { cookie, auth_user, visitor_id: None };
        auth.sapisid()?;
        Ok(auth)
    }

    pub fn sapisid(&self) -> Result<String> {
        cookie_value(&self.cookie, "__Secure-3PAPISID")
            .or_else(|| cookie_value(&self.cookie, "SAPISID"))
            .ok_or_else(|| anyhow!("The saved sign-in has no __Secure-3PAPISID cookie."))
    }

    /// `SAPISIDHASH <ts>_<sha1(ts sapisid origin)>`, recomputed per request.
    pub fn authorization(&self, origin: &str) -> Result<String> {
        let ts = chrono::Utc::now().timestamp().to_string();
        let mut hasher = Sha1::new();
        hasher.update(format!("{ts} {} {origin}", self.sapisid()?));
        Ok(format!("SAPISIDHASH {ts}_{}", hex::encode(hasher.finalize())))
    }

    pub fn load(path: &Path) -> Option<Self> {
        let raw = std::fs::read(path).ok()?;
        let parsed: Value = serde_json::from_slice(&raw).ok()?;
        let map = parsed.as_object()?;
        let cookie = header(map, "cookie")?;
        let auth_user = header(map, "x-goog-authuser").unwrap_or_else(|| "0".into());
        let mut auth = Self::new(cookie, auth_user).ok()?;
        auth.visitor_id = header(map, "x-goog-visitor-id");
        Some(auth)
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        let body = json!({
            "user-agent": crate::yt::client::USER_AGENT,
            "accept": "*/*",
            "accept-encoding": "gzip, deflate",
            "content-type": "application/json",
            "content-encoding": "gzip",
            "origin": ORIGIN,
            "cookie": self.cookie,
            "x-goog-authuser": self.auth_user,
            "x-origin": ORIGIN,
            "authorization": "SAPISIDHASH",
        });
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(&body)?)?;
        std::fs::rename(&tmp, path)?;
        Ok(())
    }

    /// Build from (name, value) cookie pairs read out of the WebView profile.
    pub fn from_cookies(pairs: &[(String, String)], auth_user: &str) -> Result<Self> {
        if !pairs.iter().any(|(k, _)| k == "__Secure-3PAPISID") {
            bail!("YouTube Music is signed out.");
        }
        let cookie = pairs.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("; ");
        Self::new(cookie, auth_user.to_string())
    }
}
