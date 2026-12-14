//! Cover colors and inlined thumbnails.
//!
//! A palette is quantized from a small render of the cover (5 bits per
//! channel), and the swatch with the best saturation + value wins. The
//! vibrant pick for the queue wash weights saturation and skips near-grays,
//! falling back to the plain pick for a black-and-white cover.

use crate::api::Core;
use crate::cache::{COLOR, THUMB};
use base64::Engine;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;

fn saturation_value(r: u8, g: u8, b: u8) -> (f64, f64) {
    let (r, g, b) = (r as f64 / 255.0, g as f64 / 255.0, b as f64 / 255.0);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let sat = if max == 0.0 { 0.0 } else { (max - min) / max };
    (sat * 100.0, max * 100.0)
}

/// A smaller rendition of a googleusercontent cover, which every size accepts.
pub fn small_url(url: &str) -> String {
    if let Some(i) = url.rfind("=w") {
        if url.contains("googleusercontent") {
            return format!("{}=w120-h120-l90-rj", &url[..i]);
        }
    }
    url.to_string()
}

async fn fetch(core: &Arc<Core>, url: &str) -> Option<bytes::Bytes> {
    let response = core.client.http().get(url).timeout(std::time::Duration::from_secs(10)).send().await.ok()?;
    if !response.status().is_success() {
        return None;
    }
    response.bytes().await.ok()
}

fn palette(bytes: &[u8]) -> Vec<((u8, u8, u8), u32)> {
    let Ok(image) = image::load_from_memory(bytes) else { return Vec::new() };
    let image = image.thumbnail(64, 64).to_rgb8();
    let mut buckets: HashMap<(u8, u8, u8), (u32, u64, u64, u64)> = HashMap::new();
    for px in image.pixels() {
        let [r, g, b] = px.0;
        let key = (r >> 3, g >> 3, b >> 3);
        let e = buckets.entry(key).or_default();
        e.0 += 1;
        e.1 += r as u64;
        e.2 += g as u64;
        e.3 += b as u64;
    }
    let mut out: Vec<_> = buckets
        .into_values()
        .map(|(n, r, g, b)| (((r / n as u64) as u8, (g / n as u64) as u8, (b / n as u64) as u8), n))
        .collect();
    out.sort_by(|a, b| b.1.cmp(&a.1));
    out.truncate(24);
    out
}

fn pick(palette: &[((u8, u8, u8), u32)], vibrant: bool) -> Option<(u8, u8, u8)> {
    let mut best = None;
    let mut best_score = 0.0;
    let mut lively = None;
    let mut lively_score = 0.0;
    let total: u32 = palette.iter().map(|p| p.1).sum::<u32>().max(1);
    for &((r, g, b), count) in palette {
        // A swatch must cover some of the cover to count, or a speck wins.
        if (count as f64) / (total as f64) < 0.01 {
            continue;
        }
        let (s, v) = saturation_value(r, g, b);
        if s + v > best_score {
            best_score = s + v;
            best = Some((r, g, b));
        }
        let chroma = r.max(g).max(b) - r.min(g).min(b);
        if vibrant && s >= 18.0 && chroma >= 24 && r.max(g).max(b) >= 40 {
            let weighted = s * 1.8 + v * 0.55;
            if weighted > lively_score {
                lively_score = weighted;
                lively = Some((r, g, b));
            }
        }
    }
    lively.or(best)
}

async fn color(core: &Arc<Core>, url: &str, vibrant: bool) -> Option<String> {
    if !url.starts_with("http") {
        return None;
    }
    let key = format!("{}|{url}", vibrant as u8);
    if let Some(hit) = core.store.read(&COLOR, &key) {
        return hit.payload.get("color").and_then(Value::as_str).map(str::to_string);
    }
    let bytes = fetch(core, &small_url(url)).await?;
    let picked = tokio::task::spawn_blocking(move || pick(&palette(&bytes), vibrant)).await.ok()?;
    let hex = picked.map(|(r, g, b)| format!("#{r:02x}{g:02x}{b:02x}"));
    core.store.write(&COLOR, &key, &json!({ "color": hex }));
    hex
}

pub async fn cover_color(core: &Arc<Core>, url: &str) -> Option<String> {
    color(core, url, true).await
}

/// The header color of a playlist, album or artist page.
pub async fn dominant_color(core: &Arc<Core>, thumbnails: &Value) -> Option<String> {
    let url = thumbnails.as_array()?.last()?.get("url")?.as_str()?.to_string();
    color(core, &url, false).await
}

pub async fn inline_thumbnail(core: &Arc<Core>, url: &str) -> Option<String> {
    if !url.starts_with("http") {
        return None;
    }
    if let Some(hit) = core.store.read(&THUMB, url) {
        return hit.payload.get("data").and_then(Value::as_str).map(str::to_string);
    }
    let response = core.client.http().get(url).send().await.ok()?;
    let kind = response.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("image/jpeg").to_string();
    let bytes = response.bytes().await.ok()?;
    if bytes.len() > 250_000 {
        return None;
    }
    let data = format!("data:{kind};base64,{}", base64::engine::general_purpose::STANDARD.encode(&bytes));
    core.store.write(&THUMB, url, &json!({ "data": data }));
    Some(data)
}
