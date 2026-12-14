//! The desktop shell: the main window, the popout, sign-in, media keys,
//! Discord, the tray, and the bridge that hands every page call to the core.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod bridge;
#[cfg(debug_assertions)]
mod devctl;
mod discord;
mod logging;
mod media;
mod popout;
mod shell;
mod signin;
mod tray;

fn main() {
    logging::init();
    log::info!(
        "YTMusic {} starting, data in {}",
        ytm_core::updates::VERSION,
        ytm_core::paths::data_dir().display()
    );
    // TODO(updates): call `ytm_core::updates::cleanup_old_exe();` here once the core exposes it.
    let core = ytm_core::Core::new(cfg!(not(debug_assertions)));
    shell::run(core);
}
