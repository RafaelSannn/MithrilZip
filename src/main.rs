#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod desktop;
mod i18n;
mod platform;
#[cfg(windows)]
mod update;

fn main() -> eframe::Result {
    #[cfg(windows)]
    update::lock_installation();
    desktop::run(desktop::Launch::parse(std::env::args_os().skip(1)))
}
