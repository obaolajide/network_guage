#![cfg_attr(not(test), windows_subsystem = "windows")]
#![cfg_attr(windows, allow(dead_code))]

#[path = "../attribution.rs"]
mod attribution;
#[cfg(windows)]
#[path = "../attribution_windows.rs"]
mod attribution_windows;
#[cfg(windows)]
#[path = "../windows.rs"]
mod collector;
#[cfg(windows)]
#[path = "../desktop.rs"]
mod desktop;
#[path = "../desktop_model.rs"]
mod desktop_model;
#[cfg(windows)]
#[path = "../history.rs"]
mod history;
#[path = "../sampler.rs"]
mod sampler;
#[cfg(windows)]
#[path = "../tray.rs"]
mod tray;
#[path = "../ui_presentation.rs"]
mod ui_presentation;
#[path = "../units.rs"]
mod units;

fn main() {
    #[cfg(windows)]
    if let Err(error) = desktop::run() {
        desktop::show_error(&error.to_string());
    }
    #[cfg(not(windows))]
    eprintln!("DataTrace Desktop requires Windows.");
}
