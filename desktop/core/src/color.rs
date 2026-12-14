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
            return format!("{}=w300-h300-l90-rj", &url[..i]);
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

/// ColorThief's palette (modified median cut quantization, MMCQ), ported so
/// a header colour matches what the previous build showed. Pixels are binned
/// at 5 bits per channel, near-white is skipped, the box with the most pixels
/// is split until 3/4 of the swatches exist, then the box with the most
/// pixels times volume. The second phase is what keeps a small accent (a
/// title, a logo) as its own swatch instead of averaging it into the gray.
fn palette(bytes: &[u8], count: usize) -> Vec<((u8, u8, u8), u32)> {
    let Ok(image) = image::load_from_memory(bytes) else { return Vec::new() };
    let image = image.to_rgb8();
    let mut histo = vec![0u32; 1 << 15];
    // ColorThief's quality=6 samples every sixth pixel.
    for (i, p) in image.pixels().enumerate() {
        if i % 6 != 0 {
            continue;
        }
        let [r, g, b] = p.0;
        if r > 250 && g > 250 && b > 250 {
            continue;
        }
        histo[idx(r >> 3, g >> 3, b >> 3)] += 1;
    }
    let mut first = VBox { r1: 31, r2: 0, g1: 31, g2: 0, b1: 31, b2: 0 };
    let mut any = false;
    for r in 0..32u8 {
        for g in 0..32u8 {
            for b in 0..32u8 {
                if histo[idx(r, g, b)] > 0 {
                    any = true;
                    first.r1 = first.r1.min(r);
                    first.r2 = first.r2.max(r);
                    first.g1 = first.g1.min(g);
                    first.g2 = first.g2.max(g);
                    first.b1 = first.b1.min(b);
                    first.b2 = first.b2.max(b);
                }
            }
        }
    }
    if !any {
        return vec![((255, 255, 255), 1)];
    }
    // A box that cannot split (one bin, or one pixel) is set aside rather
    // than retried: ColorThief retries it until its iteration cap, which on a
    // mostly-white cover stalls the second phase before the accent splits off.
    let mut open = vec![first];
    let mut done: Vec<VBox> = Vec::new();
    for (target, by_volume) in [((count * 3) / 4, false), (count, true)] {
        while open.len() + done.len() < target {
            let key = |b: &VBox| {
                let c = b.count(&histo) as u64;
                if by_volume { c * b.volume() } else { c }
            };
            let Some((i, _)) = open.iter().enumerate().max_by_key(|(_, b)| key(b)) else { break };
            let chosen = open.swap_remove(i);
            match chosen.split(&histo) {
                Some((a, Some(b))) => {
                    open.push(a);
                    open.push(b);
                }
                _ => done.push(chosen),
            }
        }
    }
    let boxes: Vec<VBox> = open.into_iter().chain(done).collect();
    let mut out: Vec<_> = boxes.iter().filter_map(|b| b.average(&histo)).collect();
    out.sort_by_key(|swatch| std::cmp::Reverse(swatch.1));
    out
}

fn idx(r: u8, g: u8, b: u8) -> usize {
    ((r as usize) << 10) | ((g as usize) << 5) | b as usize
}

#[derive(Clone, Copy)]
struct VBox {
    r1: u8,
    r2: u8,
    g1: u8,
    g2: u8,
    b1: u8,
    b2: u8,
}

impl VBox {
    fn volume(&self) -> u64 {
        (self.r2 - self.r1 + 1) as u64 * (self.g2 - self.g1 + 1) as u64 * (self.b2 - self.b1 + 1) as u64
    }

    fn count(&self, histo: &[u32]) -> u32 {
        let mut n = 0;
        for r in self.r1..=self.r2 {
            for g in self.g1..=self.g2 {
                for b in self.b1..=self.b2 {
                    n += histo[idx(r, g, b)];
                }
            }
        }
        n
    }

    fn average(&self, histo: &[u32]) -> Option<((u8, u8, u8), u32)> {
        let (mut n, mut rs, mut gs, mut bs) = (0f64, 0f64, 0f64, 0f64);
        for r in self.r1..=self.r2 {
            for g in self.g1..=self.g2 {
                for b in self.b1..=self.b2 {
                    let h = histo[idx(r, g, b)] as f64;
                    n += h;
                    rs += h * (r as f64 + 0.5) * 8.0;
                    gs += h * (g as f64 + 0.5) * 8.0;
                    bs += h * (b as f64 + 0.5) * 8.0;
                }
            }
        }
        if n == 0.0 {
            return None;
        }
        Some((((rs / n) as u8, (gs / n) as u8, (bs / n) as u8), n as u32))
    }

    fn get(&self, axis: usize) -> (u8, u8) {
        match axis {
            0 => (self.r1, self.r2),
            1 => (self.g1, self.g2),
            _ => (self.b1, self.b2),
        }
    }

    fn set(&mut self, axis: usize, lo: u8, hi: u8) {
        match axis {
            0 => (self.r1, self.r2) = (lo, hi),
            1 => (self.g1, self.g2) = (lo, hi),
            _ => (self.b1, self.b2) = (lo, hi),
        }
    }

    /// ColorThief's `medianCutApply`.
    fn split(&self, histo: &[u32]) -> Option<(VBox, Option<VBox>)> {
        if self.count(histo) == 1 {
            return Some((*self, None));
        }
        let widths = [self.r2 - self.r1, self.g2 - self.g1, self.b2 - self.b1];
        let axis = if widths[0] >= widths[1] && widths[0] >= widths[2] { 0 } else if widths[1] >= widths[2] { 1 } else { 2 };
        let (lo, hi) = self.get(axis);
        let mut partial = [0u64; 32];
        let mut total = 0u64;
        for i in lo..=hi {
            let mut slice = *self;
            slice.set(axis, i, i);
            total += slice.count(histo) as u64;
            partial[i as usize] = total;
        }
        for i in lo..=hi {
            if partial[i as usize] > total / 2 {
                let (mut a, mut b) = (*self, *self);
                let left = (i - lo) as i32;
                let right = (hi - i) as i32;
                let mut d2 = if left <= right {
                    (hi as i32 - 1).min(i as i32 + right / 2)
                } else {
                    (lo as i32).max(i as i32 - 1 - left / 2)
                };
                while d2 >= 0 && partial[d2 as usize] == 0 {
                    d2 += 1;
                }
                let d2 = d2.clamp(lo as i32, hi as i32 - 1).max(lo as i32) as u8;
                if d2 >= hi {
                    return None;
                }
                a.set(axis, lo, d2);
                b.set(axis, d2 + 1, hi);
                return Some((a, Some(b)));
            }
        }
        None
    }
}

fn pick(palette: &[((u8, u8, u8), u32)], vibrant: bool) -> Option<(u8, u8, u8)> {
    let mut best = None;
    let mut best_score = 0.0;
    let mut lively = None;
    let mut lively_score = 0.0;
    for &((r, g, b), _) in palette {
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
    let picked = tokio::task::spawn_blocking(move || pick(&palette(&bytes, 20), vibrant)).await.ok()?;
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
