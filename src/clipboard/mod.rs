#[cfg(windows)]
mod stream;
#[cfg(windows)]
mod win32_ole;

#[cfg(windows)]
pub(crate) use win32_ole::{Clipboard, Selection, drag_archive, drag_local, drag_threshold};

#[cfg(any(not(windows), test))]
mod linux;

#[cfg(not(windows))]
#[allow(unused_imports)]
pub(crate) use linux::{Clipboard, Selection, drag_archive, drag_local, drag_threshold};
