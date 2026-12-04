#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod chrome;
#[cfg(windows)]
mod clipboard;
mod desktop;
mod i18n;
mod platform;
mod theme;
#[cfg(windows)]
mod update;

fn main() -> eframe::Result {
    let mut args = std::env::args_os().skip(1).peekable();
    if args.next_if(|arg| arg == "--batch-cli").is_some() {
        std::process::exit(desktop::run_batch_cli(args));
    }
    #[cfg(windows)]
    update::lock_installation();
    desktop::run(desktop::Launch::parse(args))
}
