//! 注音雙拼 for Windows: a TSF text service in an in-proc COM DLL.
//!
//! `keys` (key handling), `store` (data files, settings), `sync` and `syncui` (the
//! 同步 window's logic and layout math) are plain Rust and tested on every platform;
//! the COM / TSF / Win32 glue in `win` only builds on Windows.

pub mod keys;
pub mod store;
pub mod sync;
pub mod syncui;

#[cfg(windows)]
mod win;
