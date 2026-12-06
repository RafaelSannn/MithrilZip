#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod associations;
mod chrome;
#[cfg(windows)]
mod clipboard;
mod desktop;
mod fs_browser;
mod i18n;
#[cfg(windows)]
mod paste_progress;
mod platform;
mod theme;
#[cfg(windows)]
mod update;
#[cfg(windows)]
mod window_chrome;

fn main() -> eframe::Result {
    if let Some(res) = desktop::maybe_capture() {
        return res;
    }
    let mut args = std::env::args_os().skip(1).peekable();
    if args.next_if(|arg| arg == "--batch-cli").is_some() {
        std::process::exit(desktop::run_batch_cli(args));
    }
    #[cfg(windows)]
    if args
        .next_if(|arg| arg == "--paste-progress-window")
        .is_some()
    {
        return paste_progress::run(args);
    }
    #[cfg(windows)]
    update::lock_installation();
    desktop::run(desktop::Launch::parse(args))
}
