//! One log file in the data dir, which is all a release build has since it
//! runs without a console; a debug build also prints to the terminal.

use simplelog::{CombinedLogger, ConfigBuilder, LevelFilter, SharedLogger, TermLogger, WriteLogger};
use std::fs::OpenOptions;

pub fn init() {
    let config = ConfigBuilder::new()
        .set_time_format_rfc3339()
        .set_time_offset_to_local()
        .unwrap_or_else(|builder| builder)
        // The window crates log every event-loop hiccup at info.
        .add_filter_ignore_str("tao")
        .add_filter_ignore_str("wry")
        .add_filter_ignore_str("tracing")
        .build();
    let mut loggers: Vec<Box<dyn SharedLogger>> = Vec::new();
    if let Ok(file) = OpenOptions::new().create(true).append(true).open(ytm_core::paths::log_path()) {
        loggers.push(WriteLogger::new(LevelFilter::Info, config.clone(), file));
    }
    if cfg!(debug_assertions) {
        loggers.push(TermLogger::new(
            LevelFilter::Info,
            config,
            simplelog::TerminalMode::Stderr,
            simplelog::ColorChoice::Auto,
        ));
    }
    let _ = CombinedLogger::init(loggers);
}

/// The last `limit` lines of the log file, for the dev control surface.
#[cfg(debug_assertions)]
pub fn tail(limit: usize) -> Vec<String> {
    use std::io::{Read, Seek, SeekFrom};
    const WINDOW: u64 = 512 * 1024;
    let Ok(mut file) = std::fs::File::open(ytm_core::paths::log_path()) else { return Vec::new() };
    let len = file.metadata().map(|m| m.len()).unwrap_or(0);
    let _ = file.seek(SeekFrom::Start(len.saturating_sub(WINDOW)));
    let mut raw = Vec::new();
    let _ = file.read_to_end(&mut raw);
    let text = String::from_utf8_lossy(&raw);
    let lines: Vec<&str> = text.lines().collect();
    lines[lines.len().saturating_sub(limit)..].iter().map(|l| l.to_string()).collect()
}
