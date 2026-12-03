//! 注音雙拼 for Windows: a TSF text service in an in-proc COM DLL.
//!
//! `keys` (key handling) and `store` (data files, settings) are plain Rust and
//! tested on every platform; the COM / TSF / Win32 glue in `win` only builds on
//! Windows.

pub mod keys;
pub mod store;
pub mod sync;

#[cfg(windows)]
mod win;
