#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod associations;
mod chrome;
mod clipboard;
mod desktop;
mod fs_browser;
mod i18n;
#[cfg(test)]
mod overlay_spec;
#[cfg(windows)]
mod paste_progress;
mod platform;
mod theme;
mod update;
#[cfg(windows)]
mod window_chrome;

fn main() -> eframe::Result {
    let mut args = std::env::args_os().skip(1).peekable();
    if let Some(info) = desktop::parse_cli_info(args.peek().map(std::ffi::OsString::as_os_str)) {
        std::process::exit(desktop::run_cli_info(info));
    }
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
    match desktop::Launch::parse(args) {
        desktop::Launch::Extract(
            path,
            mode @ (desktop::Destination::Here
            | desktop::Destination::Folder
            | desktop::Destination::Smart),
        ) => desktop::run_compact_extract(path, mode),
        desktop::Launch::QuickCreate(paths, format) => {
            desktop::run_compact_quick_create(paths, format)
        }
        launch => desktop::run(launch),
    }
}
