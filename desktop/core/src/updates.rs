//! The update check against GitHub releases, the changelog, and the self-replace.
//!
//! Windows will not let a process delete or overwrite its own image, but it
//! will let the image be renamed. So the swap is a generated cmd script that
//! waits until the exe can be renamed, renames it to `<name>.old`, moves the
//! downloaded build into its place, and starts it. The `.old` copy is removed
//! on the next start, which is also the moment the new build has proven it runs.
//!
//! The check reads the release list rather than `/releases/latest`, because the
//! repo tagged `alpha-1` and `alpha-2` before it had versions.

use crate::api::Core;
use anyhow::{anyhow, bail, Context, Result};
use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::AsyncWriteExt;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

const REPO: &str = "sndell/yt-music-app";
const ASSET: &str = "YTMusic.exe";
const USER_AGENT: &str = "YTMusic-updater/2.0";
/// One check is plenty; the window can stay open for days.
const CHECK_TTL: Duration = Duration::from_secs(6 * 60 * 60);
/// A failed check is not worth a request per visit to Settings.
const ERROR_TTL: Duration = Duration::from_secs(60);
const CHECK_TIMEOUT: Duration = Duration::from_secs(8);
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(10 * 60);
/// Lets the bridge answer and the page paint "Restarting" before the process goes.
const EXIT_DELAY: Duration = Duration::from_millis(800);
/// About two minutes of one-second waits for the old exe to let go.
const HELPER_TRIES: u32 = 120;

#[derive(Clone)]
struct Release {
    tag: String,
    version: String,
    url: String,
    size: u64,
    digest: String,
    download: String,
}

#[derive(Default)]
struct Check {
    release: Option<Release>,
    history: Vec<Value>,
    error: String,
    checked_at: Option<Instant>,
}

/// Held across the request, so overlapping calls share one check.
static CHECK: Lazy<tokio::sync::Mutex<Check>> = Lazy::new(Default::default);

pub async fn status(c: &Arc<Core>) -> Value {
    // A dev build has no exe to replace, so it does not ask GitHub at all.
    let (release, error) = if c.frozen { latest(c).await } else { (None, String::new()) };
    json!({
        "current": VERSION,
        "latest": release.as_ref().map(|r| r.version.as_str()).unwrap_or(""),
        "available": release.as_ref().is_some_and(|r| is_newer(&r.version, VERSION)),
        "frozen": c.frozen,
        "url": release.as_ref().map(|r| r.url.as_str()).unwrap_or(""),
        "error": error,
    })
}

/// Every published version, newest first. It reads the list the update check
/// already fetched, so opening the changelog after Settings costs no request.
pub async fn history(c: &Arc<Core>) -> Value {
    latest(c).await;
    let check = CHECK.lock().await;
    json!({ "releases": check.history, "error": check.error })
}

pub async fn install(c: &Arc<Core>) -> Result<Value> {
    if !c.frozen {
        bail!("Updates install in the packaged YTMusic.exe, not a dev window.");
    }
    let target = std::env::current_exe().context("Cannot find the running exe.")?;
    let (release, error) = latest(c).await;
    let release = release.ok_or_else(|| anyhow!(if error.is_empty() { "Could not read the newest release.".into() } else { error }))?;
    if !is_newer(&release.version, VERSION) {
        bail!("{VERSION} is already the newest release.");
    }
    check_writable(&target)?;

    // Beside the exe, so the helper's move is a rename on the same volume.
    let downloaded = sibling(&target, ".new");
    download(c, &release, &downloaded).await?;
    let folder = crate::paths::data_dir().join("update");
    std::fs::create_dir_all(&folder)?;
    let script = folder.join("install-update.cmd");
    std::fs::write(&script, helper_script())?;
    spawn(&script, &target, &downloaded, &release.version)?;
    log::info!("Update {} downloaded to {}; helper {}", release.version, downloaded.display(), script.display());

    std::thread::spawn(|| {
        std::thread::sleep(EXIT_DELAY);
        std::process::exit(0);
    });
    Ok(json!({ "version": release.version, "restarting": true }))
}

/// Removes what a finished update leaves beside the exe. By the time the app
/// calls this the new build has started, so the previous exe is not needed,
/// and a `.part` can only be a download that never finished.
pub fn cleanup_old_exe() {
    let Ok(exe) = std::env::current_exe() else { return };
    for leftover in [sibling(&exe, ".old"), sibling(&exe, ".new.part")] {
        if leftover.is_file() {
            match std::fs::remove_file(&leftover) {
                Ok(()) => log::info!("Removed {}", leftover.display()),
                Err(e) => log::warn!("Could not remove {}: {e}", leftover.display()),
            }
        }
    }
}

fn sibling(exe: &Path, suffix: &str) -> PathBuf {
    let mut name = exe.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

async fn latest(c: &Arc<Core>) -> (Option<Release>, String) {
    let mut check = CHECK.lock().await;
    let age = check.checked_at.map(|at| at.elapsed());
    if check.release.is_some() && age.is_some_and(|a| a < CHECK_TTL) {
        return (check.release.clone(), String::new());
    }
    if !check.error.is_empty() && age.is_some_and(|a| a < ERROR_TTL) {
        return (None, check.error.clone());
    }
    match fetch_releases(c).await {
        Ok(list) => {
            check.history = parse_history(&list);
            match pick_latest(&list) {
                Some(release) => {
                    check.release = Some(release);
                    check.error.clear();
                }
                None => {
                    check.release = None;
                    check.error = "No release has a YTMusic.exe asset.".into();
                }
            }
        }
        Err(e) => {
            check.release = None;
            check.error = e;
            log::info!("Update check failed: {}", check.error);
        }
    }
    check.checked_at = Some(Instant::now());
    (check.release.clone(), check.error.clone())
}

async fn fetch_releases(c: &Arc<Core>) -> std::result::Result<Vec<Value>, String> {
    let url = format!("https://api.github.com/repos/{REPO}/releases?per_page=30");
    let response = c
        .client
        .http()
        .get(url)
        .header("user-agent", USER_AGENT)
        .header("accept", "application/vnd.github+json")
        .timeout(CHECK_TIMEOUT)
        .send()
        .await
        .map_err(|e| format!("Could not reach GitHub: {}", root_cause(&e)))?;
    if !response.status().is_success() {
        return Err(format!("GitHub answered HTTP {}.", response.status().as_u16()));
    }
    match response.json::<Value>().await {
        Ok(Value::Array(list)) => Ok(list),
        _ => Err("GitHub returned an unexpected release list.".into()),
    }
}

fn root_cause(e: &dyn std::error::Error) -> String {
    let mut cause = e;
    while let Some(next) = cause.source() {
        cause = next;
    }
    cause.to_string()
}

/// Published, versioned releases as (sort key, release JSON).
fn published(list: &[Value]) -> impl Iterator<Item = ((u64, u64, u64), &Value)> + '_ {
    list.iter().filter_map(|item| {
        if item.get("draft") == Some(&json!(true)) || item.get("prerelease") == Some(&json!(true)) {
            return None;
        }
        Some((version_key(item.get("tag_name")?.as_str()?)?, item))
    })
}

fn pick_latest(list: &[Value]) -> Option<Release> {
    published(list)
        .filter_map(|(key, item)| {
            let asset = item.get("assets")?.as_array()?.iter().find(|a| {
                a.get("name").and_then(Value::as_str) == Some(ASSET)
                    && a.get("state").and_then(Value::as_str) == Some("uploaded")
                    && a.get("browser_download_url").and_then(Value::as_str).is_some_and(|u| !u.is_empty())
            })?;
            let field = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
            let tag = field(item, "tag_name");
            Some((
                key,
                Release {
                    version: tag.trim_start_matches('v').to_string(),
                    tag,
                    url: field(item, "html_url"),
                    size: asset.get("size").and_then(Value::as_u64).unwrap_or(0),
                    digest: field(asset, "digest"),
                    download: field(asset, "browser_download_url"),
                },
            ))
        })
        .max_by_key(|(key, _)| *key)
        .map(|(_, release)| release)
}

fn parse_history(list: &[Value]) -> Vec<Value> {
    let mut found: Vec<_> = published(list)
        .map(|(key, item)| {
            let field = |k: &str| item.get(k).and_then(Value::as_str).unwrap_or("");
            let (summary, changes) = notes(field("body"));
            (
                key,
                json!({
                    "version": field("tag_name").trim_start_matches('v'),
                    "date": field("published_at"),
                    "url": field("html_url"),
                    "summary": summary,
                    "changes": changes,
                }),
            )
        })
        .collect();
    found.sort_by_key(|entry| std::cmp::Reverse(entry.0));
    found.into_iter().map(|(_, entry)| entry).collect()
}

static TAG: Lazy<Regex> = Lazy::new(|| Regex::new(r"^v?(\d+)\.(\d+)\.(\d+)$").expect("tag pattern"));

fn version_key(text: &str) -> Option<(u64, u64, u64)> {
    let caps = TAG.captures(text.trim())?;
    let part = |i: usize| caps.get(i)?.as_str().parse().ok();
    Some((part(1)?, part(2)?, part(3)?))
}

fn is_newer(candidate: &str, current: &str) -> bool {
    matches!((version_key(candidate), version_key(current)), (Some(a), Some(b)) if a > b)
}

/// A trailing "([#77](...), [abc1234](...))" credit list after a title.
static CREDITS: Lazy<Regex> = Lazy::new(|| Regex::new(r"\s*\((?:\[[^\]]*\]\([^)]*\)(?:\s*,\s*)?)+\)").expect("credits pattern"));
static LINK: Lazy<Regex> = Lazy::new(|| Regex::new(r"\[([^\]]*)\]\([^)]*\)").expect("link pattern"));
static ORPHAN_SPACE: Lazy<Regex> = Lazy::new(|| Regex::new(r"\s+([.,;:!?])").expect("space pattern"));

/// The words of a line of notes, without the markup a dialog cannot show.
/// Credits go first, while the links that make them a credit list are still
/// there; flattening links first would leave "(#77, #78)" behind.
fn plain(text: &str) -> String {
    let text = CREDITS.replace_all(text, "");
    let text = LINK.replace_all(&text, "$1").replace("**", "").replace('`', "");
    ORPHAN_SPACE.replace_all(&text, "$1").split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The title a bullet leads with and the sentence that explains it. The notes
/// have used "**Title.** explanation" and "**Title** ([#7](...)): explanation";
/// a bullet with no title of its own keeps all its words.
fn split_bullet(raw: &str) -> (String, String) {
    if let Some(end) = raw.strip_prefix("**").and_then(|rest| rest.find("**")).map(|i| i + 2).filter(|&end| end > 2) {
        let title = plain(&raw[2..end]).trim_end_matches([' ', '.', ':']).to_string();
        let rest = plain(&raw[end + 2..]).trim_start_matches([' ', '.', ':', '\u{2014}', '\u{2013}', '-']).to_string();
        return (title, rest);
    }
    let text = plain(raw);
    if let Some((head, tail)) = text.split_once(": ") {
        if head.chars().count() <= 60 {
            return (head.trim_end_matches([' ', '.']).to_string(), tail.to_string());
        }
    }
    (text, String::new())
}

/// A release's notes as an opening sentence and the changes it lists.
///
/// Two shapes have shipped: a `### Heading` with a paragraph under it, and a
/// bullet that leads with a bold title. Reading both into a title and the
/// sentence that explains it lets the dialog say what a change means instead
/// of only naming it. The Install section closes every release and is not a change.
pub(crate) fn notes(body: &str) -> (String, Vec<Value>) {
    let mut summary: Vec<String> = Vec::new();
    let mut changes: Vec<Value> = Vec::new();
    // The change that the paragraphs which follow are explaining.
    let mut owner: Option<usize> = None;
    let mut minor = false;

    for raw in body.replace('\u{feff}', "").lines() {
        let line = raw.trim();
        if line.to_lowercase().starts_with("## install") {
            break;
        }
        if let Some(heading) = line.strip_prefix("## ") {
            // "## What's new since v0.4.2" is a label, not a change; the oldest
            // release opened its smaller list with "## Also included".
            if plain(heading).to_lowercase() == "also included" {
                minor = true;
            }
            owner = None;
            continue;
        }
        if let Some(heading) = line.strip_prefix("### ") {
            let text = plain(heading);
            if text.to_lowercase() == "also included" {
                minor = true;
                owner = None;
                continue;
            }
            changes.push(json!({ "title": text, "detail": "", "minor": false }));
            owner = Some(changes.len() - 1);
            continue;
        }
        if let Some(item) = line.strip_prefix("- ").or_else(|| line.strip_prefix("* ")) {
            let item = item.trim();
            owner = None;
            if minor {
                // A smaller item is one short line; splitting it would leave a
                // title with no explanation under it.
                changes.push(json!({ "title": plain(item), "detail": "", "minor": true }));
                continue;
            }
            let (title, detail) = split_bullet(item);
            if title.is_empty() {
                continue;
            }
            let explained = !detail.is_empty();
            changes.push(json!({ "title": title, "detail": detail, "minor": false }));
            if !explained {
                owner = Some(changes.len() - 1);
            }
            continue;
        }
        if line.is_empty() {
            continue;
        }
        let text = plain(line);
        if let Some(i) = owner {
            let detail = format!("{} {text}", changes[i]["detail"].as_str().unwrap_or(""));
            changes[i]["detail"] = json!(detail.trim());
        } else if changes.is_empty() {
            // A paragraph before the first change opens the release.
            summary.push(text);
        }
    }

    for change in &mut changes {
        // A detail taken from after a title's colon continues that sentence.
        let detail = change["detail"].as_str().unwrap_or("");
        let mut chars = detail.chars();
        if let Some(first) = chars.next().filter(|c| c.is_lowercase()) {
            change["detail"] = json!(first.to_uppercase().chain(chars).collect::<String>());
        }
    }
    (summary.join(" "), changes)
}

/// Fetches the asset and proves it is the published one before it takes its
/// final name: a truncated download or an HTML error page must never be able
/// to replace a working exe.
async fn download(c: &Arc<Core>, release: &Release, destination: &Path) -> Result<()> {
    let partial = sibling(destination, ".part");
    let result = async {
        let mut response = c
            .client
            .http()
            .get(&release.download)
            .header("user-agent", USER_AGENT)
            .timeout(DOWNLOAD_TIMEOUT)
            .send()
            .await?
            .error_for_status()?;
        let mut file = tokio::fs::File::create(&partial).await?;
        let mut digest = Sha256::new();
        let mut written = 0u64;
        while let Some(chunk) = response.chunk().await? {
            file.write_all(&chunk).await?;
            digest.update(&chunk);
            written += chunk.len() as u64;
        }
        file.flush().await?;
        anyhow::Ok((written, hex::encode(digest.finalize())))
    }
    .await;
    let fail = |message: String| {
        let _ = std::fs::remove_file(&partial);
        anyhow!(message)
    };
    let (written, sha) = result.map_err(|e| fail(format!("Could not download {}: {e}", release.tag)))?;
    if release.size > 0 && written != release.size {
        return Err(fail(format!("{} arrived as {written} bytes, not the {} the release lists.", release.tag, release.size)));
    }
    if let Some(expected) = release.digest.strip_prefix("sha256:") {
        if !expected.eq_ignore_ascii_case(&sha) {
            return Err(fail(format!("{} does not match the sha256 the release lists.", release.tag)));
        }
    }
    std::fs::rename(&partial, destination).map_err(|e| fail(format!("Could not keep the download: {e}")))?;
    log::info!("Downloaded {} ({written} bytes, sha256 {})", release.tag, &sha[..12]);
    Ok(())
}

/// Fails with the folder's name, not halfway through a swap.
fn check_writable(target: &Path) -> Result<()> {
    let folder = target.parent().ok_or_else(|| anyhow!("Cannot find the folder of {}.", target.display()))?;
    let probe = folder.join(".write-test");
    if std::fs::write(&probe, b"").and_then(|_| std::fs::remove_file(&probe)).is_err() {
        bail!(
            "{} is not writable, so the exe cannot be replaced. Move YTMusic.exe somewhere this account owns and try again.",
            folder.display()
        );
    }
    if std::fs::metadata(target).map(|m| m.permissions().readonly()).unwrap_or(false) {
        bail!("{} is read-only. Clear the read-only attribute and try again.", target.file_name().map(|n| n.to_string_lossy()).unwrap_or_default());
    }
    Ok(())
}

/// Runs the helper outside this process with no window of its own. The paths
/// go through the environment because cmd expands `%` inside a quoted argument
/// too, and a folder name may hold one.
fn spawn(script: &Path, target: &Path, downloaded: &Path, version: &str) -> Result<()> {
    let folder = script.parent().unwrap_or(Path::new("."));
    let mut command = std::process::Command::new("cmd.exe");
    command
        .arg("/c")
        .arg(script)
        .current_dir(folder)
        .env("YTM_EXE", target)
        .env("YTM_NEW", downloaded)
        .env("YTM_LOG", folder.join("install.log"))
        .env("YTM_VERSION", version)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(DETACHED_PROCESS | CREATE_NO_WINDOW);
    }
    command.spawn().context("Could not start the update helper")?;
    Ok(())
}

fn helper_script() -> String {
    format!(
        r#"@echo off
setlocal
rem Written by desktop/core/src/updates.rs. Paths arrive in the environment because
rem cmd expands a % inside a quoted argument too, and a folder name may hold one.
set "EXE=%YTM_EXE%"
set "NEW=%YTM_NEW%"
set "LOG=%YTM_LOG%"
set "TRIES=0"

:rename
rem Windows refuses to delete or overwrite a running image but allows a rename.
rem A rename that works is the only reliable sign the old process has let go.
move /y "%EXE%" "%EXE%.old" >nul 2>&1
if not errorlevel 1 goto install
set /a TRIES+=1
if %TRIES% geq {HELPER_TRIES} goto timeout
rem The helper has no console, so `timeout` refuses its input; ping waits.
ping -n 2 127.0.0.1 >nul
goto rename

:install
move /y "%NEW%" "%EXE%" >nul 2>&1
if errorlevel 1 goto restore
echo [%date% %time%] installed %YTM_VERSION% >>"%LOG%" 2>&1
rem WebView2's own processes can outlive the window by a moment and hold the
rem profile in %LOCALAPPDATA%; starting too soon makes the new window fail.
ping -n 3 127.0.0.1 >nul
start "" "%EXE%"
exit /b 0

:restore
rem Put the old exe back, so double-clicking it still opens something.
move /y "%EXE%.old" "%EXE%" >nul 2>&1
echo [%date% %time%] could not put %YTM_VERSION% in place; kept the previous exe >>"%LOG%" 2>&1
exit /b 1

:timeout
echo [%date% %time%] timed out waiting for %EXE% to be released >>"%LOG%" 2>&1
exit /b 1
"#
    )
    .replace("\r\n", "\n")
    .replace('\n', "\r\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each `.md` is a real release body from `gh release view`; the `.json`
    /// beside it is what the Python `_notes` read from it.
    fn check(tag: &str, body: &str, expected: &str) {
        let (summary, changes) = notes(body);
        let expected: Value = serde_json::from_str(expected).expect("fixture");
        assert_eq!(json!({ "summary": summary, "changes": changes }), expected, "{tag}");
    }

    #[test]
    fn notes_match_the_python_reader() {
        macro_rules! fixture {
            ($tag:literal) => {
                check(
                    $tag,
                    include_str!(concat!("../tests/fixtures/releases/", $tag, ".md")),
                    include_str!(concat!("../tests/fixtures/releases/", $tag, ".json")),
                )
            };
        }
        fixture!("v0.1.0");
        fixture!("v0.4.1");
        fixture!("v1.0.1");
        fixture!("v1.0.2");
    }

    #[test]
    fn notes_shapes() {
        let (summary, changes) = notes(
            "Intro line.\n\n## What's new\n\n- **Fast** ([#7](https://x/7), [abc](https://x/abc)): it is `quick` .\n- Plain: lower start\n\n## Also included\n- Small [thing](https://x) ([#9](https://x/9))\n\n## Install\n- **Not** a change.",
        );
        assert_eq!(summary, "Intro line.");
        assert_eq!(changes[0], json!({ "title": "Fast", "detail": "It is quick.", "minor": false }));
        assert_eq!(changes[1], json!({ "title": "Plain", "detail": "Lower start", "minor": false }));
        assert_eq!(changes[2], json!({ "title": "Small thing", "detail": "", "minor": true }));
        assert_eq!(changes.len(), 3);
    }

    /// Live: `cargo test -p ytm-core --lib updates -- --ignored`.
    #[tokio::test]
    #[ignore]
    async fn frozen_status_reads_the_newest_release() {
        let status = status(&Core::new(true)).await;
        assert_eq!(status["error"], "");
        assert!(version_key(status["latest"].as_str().unwrap_or("")).is_some(), "{status}");
        assert!(status["url"].as_str().is_some_and(|u| u.starts_with("https://github.com/")));
    }

    #[test]
    fn versions_compare_as_numbers() {
        assert!(is_newer("2.0.10", "2.0.9"));
        assert!(!is_newer("v2.0.0", "2.0.0"));
        assert!(!is_newer("alpha-2", "0.0.1"));
        assert_eq!(version_key("v1.0.2"), Some((1, 0, 2)));
    }

    #[test]
    fn helper_script_waits_renames_and_restores() {
        let script = helper_script();
        assert!(script.contains("\r\n") && !script.replace("\r\n", "").contains('\n'));
        assert!(script.is_ascii());
        assert!(script.contains("move /y \"%EXE%\" \"%EXE%.old\" >nul 2>&1\r\nif not errorlevel 1 goto install"));
        assert!(script.contains("if %TRIES% geq 120 goto timeout"));
        assert!(script.contains("ping -n 2 127.0.0.1 >nul\r\ngoto rename"));
        assert!(script.contains("move /y \"%NEW%\" \"%EXE%\""));
        assert!(script.contains("move /y \"%EXE%.old\" \"%EXE%\""));
        assert!(script.contains("start \"\" \"%EXE%\""));
        assert!(!script.contains("timeout /") && !script.contains("_PYI_"));
    }
}
