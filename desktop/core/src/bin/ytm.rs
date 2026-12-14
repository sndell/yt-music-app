//! Headless driver for the core: `ytm <method> [json args...]`.
//!
//! Runs the same `Core::call` the desktop window does, against the same data
//! dir, without a window. Reads are safe; a write method changes the signed-in
//! account exactly like the app's own buttons.
//!
//!     cargo run -p ytm-core --bin ytm -- get_home
//!     cargo run -p ytm-core --bin ytm -- search '"daft punk"' '"songs"'
//!     cargo run -p ytm-core --bin ytm -- --raw browse '"FEmusic_home"'

use serde_json::Value;

#[tokio::main]
async fn main() {
    simplelog::TermLogger::init(
        simplelog::LevelFilter::Info,
        simplelog::Config::default(),
        simplelog::TerminalMode::Stderr,
        simplelog::ColorChoice::Never,
    )
    .ok();
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let raw = args.first().is_some_and(|a| a == "--raw");
    if raw {
        args.remove(0);
    }
    let Some(method) = args.first().cloned() else {
        eprintln!("usage: ytm [--raw] <method> [json args...]");
        std::process::exit(2);
    };
    let params: Vec<Value> = args[1..]
        .iter()
        .map(|a| serde_json::from_str(a).unwrap_or_else(|_| Value::String(a.clone())))
        .collect();
    let core = ytm_core::Core::new(false);
    let result = if raw {
        // `--raw <endpoint> <body>` sends one InnerTube request and prints the
        // untouched answer, for writing a parser against the real shape.
        let body = params.first().cloned().unwrap_or(Value::Null);
        let body = match body {
            Value::String(id) => serde_json::json!({ "browseId": id }),
            other => other,
        };
        core.client.post(&method, body).await.map(|v| (*v).clone())
    } else {
        core.call(&method, params).await
    };
    core.store.flush();
    match result {
        Ok(value) => println!("{}", serde_json::to_string_pretty(&value).unwrap_or_default()),
        Err(e) => {
            eprintln!("error: {e:#}");
            std::process::exit(1);
        }
    }
}
