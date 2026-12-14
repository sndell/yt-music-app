//! Lyrics translation through Google's public translate endpoints, which need
//! no key and no client library.
//!
//! The whole lyric goes in as one block, because a line read with its
//! neighbours translates better. Google echoes the original beside each
//! translated segment, which is how a reply split at different line breaks is
//! caught; that block is then sent again a line per `q` through `translate_a/t`,
//! whose reply always carries one entry per `q`, so the timed highlight stays
//! on the matching words.

use crate::api::Core;
use crate::cache::{self, LYRICS_TRANSLATED};
use anyhow::{bail, Result};
use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Duration;

const BLOCK_ENDPOINT: &str = "https://translate.googleapis.com/translate_a/single";
const LINES_ENDPOINT: &str = "https://translate.googleapis.com/translate_a/t";
const TIMEOUT: Duration = Duration::from_secs(15);
const BLOCK_CHARS: usize = 4000;
const QUERY_CHARS: usize = 4000;

static LANGUAGE: Lazy<Regex> = Lazy::new(|| Regex::new(r"^[a-zA-Z]{2}(-[a-zA-Z]{2,4})?$").expect("language pattern"));

pub async fn translate_lyrics(c: &Arc<Core>, video_id: &str, language: &str) -> Result<Value> {
    let ident = video_id.trim();
    if ident.is_empty() {
        bail!("video id is required");
    }
    let language = match language.trim() {
        l if LANGUAGE.is_match(l) => l,
        _ => "en",
    };
    let key = format!("{language}:{ident}");
    if let Some(entry) = c.store.read(&LYRICS_TRANSLATED, &key) {
        return Ok(cache::annotate(&entry.payload, true, false));
    }

    let original = crate::lyrics::get_lyrics(c, ident).await?;
    let mut payload = json!({
        "language": null, "translated": false, "lyrics": null, "source": null, "hasTimestamps": false, "lines": [],
    });
    let timed: Vec<&Value> = crate::yt::nav::arr(original.get("lines")).iter().filter(|l| l.is_object()).collect();
    let lines: Vec<String> = if !timed.is_empty() {
        timed.iter().map(|l| l.get("text").and_then(Value::as_str).unwrap_or("").to_string()).collect()
    } else {
        match original.get("lyrics").and_then(Value::as_str) {
            Some(text) if !text.trim().is_empty() => text.split('\n').map(str::to_string).collect(),
            _ => Vec::new(),
        }
    };

    if !lines.is_empty() {
        if let Some((translated, detected)) = translate_lines(c.client.http(), &lines, language).await {
            let is_translated = detected.as_deref() != Some(language);
            payload["language"] = json!(detected);
            payload["translated"] = json!(is_translated);
            if is_translated {
                let text = translated.join("\n");
                payload["lyrics"] = if text.trim().is_empty() { Value::Null } else { json!(text.trim()) };
                payload["source"] = original.get("source").cloned().unwrap_or(Value::Null);
                // The timings are the original's and only fit a translation
                // that carries the same lines back.
                if !timed.is_empty() && translated.len() == timed.len() {
                    payload["hasTimestamps"] = json!(true);
                    payload["lines"] = timed
                        .iter()
                        .zip(&translated)
                        .map(|(line, text)| {
                            let mut line = (*line).clone();
                            line["text"] = json!(text);
                            line
                        })
                        .collect();
                }
            }
        }
    }

    // A failed request is not an answer, so it stays uncached and the next
    // press retries. "Already in that language" is an answer that will not change.
    let answered = payload["translated"] == true || payload["language"].is_string();
    if answered {
        c.store.write(&LYRICS_TRANSLATED, &key, &payload);
    }
    log::info!("Lyrics translation for {ident}: {} -> {language}", payload["language"].as_str().unwrap_or("?"));
    Ok(cache::annotate(&payload, false, false))
}

/// One translation per line and the detected source language, or `None` when
/// a request failed.
async fn translate_lines(http: &reqwest::Client, lines: &[String], target: &str) -> Option<(Vec<String>, Option<String>)> {
    let mut translated = Vec::with_capacity(lines.len());
    let mut language: Option<String> = None;
    for block in split_blocks(lines) {
        let (text, original, detected) = translate_block(http, &block.join("\n"), target).await?;
        if language.is_none() {
            language = detected;
        }
        let split: Vec<&str> = text.split('\n').collect();
        if original.split('\n').count() == block.len() && split.len() == block.len() {
            translated.extend(split.into_iter().map(str::to_string));
            continue;
        }
        translated.extend(translate_individually(http, block, target).await?);
    }
    Some((translated, language))
}

async fn request(http: &reqwest::Client, url: &str, fields: &[(&str, &str)], post: bool) -> Option<Value> {
    let builder = if post { http.post(url).form(fields) } else { http.get(format!("{url}?{}", encode(fields))) };
    let result = async { builder.header("user-agent", "Mozilla/5.0").timeout(TIMEOUT).send().await?.error_for_status()?.json::<Value>().await }.await;
    result.map_err(|e| log::warn!("Lyrics translation request failed: {e}")).ok()
}

/// Returns (translated, echoed original, detected language).
async fn translate_block(http: &reqwest::Client, text: &str, target: &str) -> Option<(String, String, Option<String>)> {
    let fields = [("client", "gtx"), ("sl", "auto"), ("tl", target), ("dt", "t"), ("q", text)];
    let data = request(http, BLOCK_ENDPOINT, &fields, true).await?;
    parse_block(&data)
}

fn parse_block(data: &Value) -> Option<(String, String, Option<String>)> {
    let segments: Vec<&Vec<Value>> = data.get(0)?.as_array()?.iter().filter_map(Value::as_array).collect();
    let pick = |i: usize| segments.iter().filter_map(|s| s.get(i).and_then(Value::as_str)).collect::<String>();
    let language = data.get(2).and_then(Value::as_str).map(str::to_string);
    Some((pick(0), pick(1), language))
}

/// A line read without its neighbours translates blunter, which is why this is
/// only the fallback. `translate_a/t` answers a POST with a 302 and then
/// refuses the GET that follows, so it is sent as a GET from the start.
async fn translate_individually(http: &reqwest::Client, lines: &[String], target: &str) -> Option<Vec<String>> {
    let mut translated = Vec::with_capacity(lines.len());
    for batch in query_batches(lines) {
        let mut fields = vec![("client", "gtx"), ("sl", "auto"), ("tl", target)];
        fields.extend(batch.iter().map(|line| ("q", line.as_str())));
        let data = request(http, LINES_ENDPOINT, &fields, false).await?;
        let entries = data.as_array().filter(|e| e.len() == batch.len())?;
        translated.extend(entries.iter().map(|e| e.get(0).and_then(Value::as_str).unwrap_or("").to_string()));
    }
    Some(translated)
}

fn encode(fields: &[(&str, &str)]) -> String {
    url::form_urlencoded::Serializer::new(String::new()).extend_pairs(fields).finish()
}

fn split_blocks(lines: &[String]) -> Vec<&[String]> {
    group(lines, BLOCK_CHARS, |line| line.chars().count())
}

/// A line of CJK encodes to nine times its own length, so the measure is the
/// encoded field rather than the lyric.
fn query_batches(lines: &[String]) -> Vec<&[String]> {
    group(lines, QUERY_CHARS, |line| encode(&[("q", line)]).len())
}

fn group(lines: &[String], limit: usize, size_of: impl Fn(&str) -> usize) -> Vec<&[String]> {
    let mut groups = Vec::new();
    let (mut start, mut size) = (0, 0);
    for (i, line) in lines.iter().enumerate() {
        let len = size_of(line.as_str());
        if i > start && size + len + 1 > limit {
            groups.push(&lines[start..i]);
            start = i;
            size = 0;
        }
        size += len + 1;
    }
    if start < lines.len() {
        groups.push(&lines[start..]);
    }
    groups
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn batches_measure_the_encoded_query() {
        let cjk: Vec<String> = (0..20).map(|_| "\u{611b}\u{3057}\u{3066}\u{308b}".repeat(20)).collect();
        // 80 characters a line, 720 once encoded: five lines to a batch.
        assert_eq!(split_blocks(&cjk).len(), 1);
        let batches = query_batches(&cjk);
        assert_eq!(batches.iter().map(|b| b.len()).sum::<usize>(), 20);
        assert!(batches.iter().all(|b| b.iter().map(|l| encode(&[("q", l)]).len() + 1).sum::<usize>() <= QUERY_CHARS));
        assert_eq!(batches[0].len(), 5);
    }

    /// Live: `cargo test -p ytm-core --lib translate -- --ignored`.
    #[tokio::test]
    #[ignore]
    async fn line_fallback_answers_one_entry_per_line() {
        let lines = vec!["\u{77e5}\u{308a}\u{305f}\u{3044}".to_string(), "Hola amigo".to_string()];
        let out = translate_individually(&reqwest::Client::new(), &lines, "en").await.expect("reply");
        assert_eq!(out.len(), 2);
        assert!(out.iter().all(|l| !l.is_empty()));
    }

    #[test]
    fn block_reply_reads_translation_original_and_language() {
        let data = json!([[["Hello\n", "Hola\n", null], ["world", "mundo", null]], null, "es"]);
        assert_eq!(parse_block(&data), Some(("Hello\nworld".into(), "Hola\nmundo".into(), Some("es".into()))));
    }
}
