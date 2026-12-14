//! The page and the Rust side agree on what they say to each other.
//!
//! The method list the page calls (`ui/src/lib/api/generated/methods.ts`) is
//! hand-maintained now that Rust is the backend, so this test is what keeps it
//! honest: every method the page can call has a handler in the core
//! dispatcher or the desktop bridge, every handler is reachable from the
//! page, and every event Rust pushes is one the page listens for.

use regex::Regex;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

fn read(rel: &str) -> String {
    std::fs::read_to_string(repo().join(rel)).unwrap_or_else(|e| panic!("read {rel}: {e}"))
}

fn rust_sources(dir: &Path, out: &mut Vec<String>) {
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            rust_sources(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(std::fs::read_to_string(path).unwrap());
        }
    }
}

fn matches(re: &str, text: &str) -> BTreeSet<String> {
    Regex::new(re).unwrap().captures_iter(text).map(|c| c[1].to_string()).collect()
}

/// Methods outside the page contract on purpose.
const INTERNAL: &[&str] = &["dev_log", "quit_app"];

#[test]
fn every_page_method_has_a_handler_and_back() {
    let methods_ts = read("ui/src/lib/api/generated/methods.ts");
    let shipped = methods_ts.split("export interface InternalMethods").next().unwrap();
    let page = matches(r"(?m)^\s{2}(\w+): \{ params", shipped);
    assert!(page.len() > 50, "parsed only {} methods from methods.ts", page.len());

    let mut handled = matches(r#"(?m)^\s*"(\w+)" =>"#, &read("desktop/core/src/api.rs"));
    handled.extend(matches(r#"(?m)^\s*"(\w+)" =>"#, &read("desktop/app/src/bridge.rs")));

    let missing: Vec<_> = page.difference(&handled).collect();
    assert!(missing.is_empty(), "methods.ts lists methods no Rust handler answers: {missing:?}");
    let unreachable: Vec<_> = handled.difference(&page).filter(|m| !INTERNAL.contains(&m.as_str())).collect();
    assert!(unreachable.is_empty(), "Rust handles methods the page cannot call; add them to methods.ts: {unreachable:?}");

    let bridge_ts = read("ui/src/lib/api/generated/bridge.ts");
    let wrapped = matches(r#"callPython\("(\w+)""#, &bridge_ts);
    let unwrapped: Vec<_> = page.difference(&wrapped).collect();
    assert!(unwrapped.is_empty(), "bridge.ts has no wrapper for: {unwrapped:?}");
}

#[test]
fn every_pushed_event_is_one_the_page_knows() {
    let events_ts = read("ui/src/features/player/lib/appEvents.ts");
    let declared = matches(r#""(\w+)""#, events_ts.split("APP_EVENTS").nth(1).unwrap().split(';').next().unwrap());

    let mut sources = Vec::new();
    rust_sources(&repo().join("desktop/core/src"), &mut sources);
    rust_sources(&repo().join("desktop/app/src"), &mut sources);
    let pushed = matches(r#"dispatch\("(\w+)""#, &sources.join("\n"));

    let unknown: Vec<_> = pushed.difference(&declared).collect();
    assert!(unknown.is_empty(), "Rust pushes events appEvents.ts does not declare: {unknown:?}");
    let dead: Vec<_> = declared.difference(&pushed).collect();
    assert!(dead.is_empty(), "appEvents.ts declares events nothing pushes: {dead:?}");
}

#[test]
fn only_the_transport_touches_the_native_bridge() {
    // The renderer log reaches `window.pywebview.api`, which the transport shims
    // onto the Tauri bridge, so it works in both windows.
    let allowed = ["lib/api/transport.ts", "types/webview.d.ts", "dev/mockBackend.ts", "dev/rendererLog.ts", "lib/pythonEvents.ts"];
    let mut offenders = Vec::new();
    let root = repo().join("ui/src");
    let mut stack = vec![root.clone()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            let rel = path.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/");
            if !(rel.ends_with(".ts") || rel.ends_with(".tsx")) || allowed.contains(&rel.as_str()) {
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap();
            if text.contains("window.pywebview") || text.contains("__TAURI_INTERNALS__") || text.contains("@tauri-apps/api") {
                offenders.push(rel);
            }
        }
    }
    assert!(offenders.is_empty(), "only the transport may reach the native bridge: {offenders:?}");
}
