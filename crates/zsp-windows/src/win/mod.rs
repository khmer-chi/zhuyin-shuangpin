//! Windows glue: COM server, TSF text service, candidate window, language bar.

mod candwin;
mod dll;
mod dpapi;
mod langbar;
mod register;
mod service;
mod syncwin;

use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, OnceLock};

use crate::store::Store;

fn utf16(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

/// Folders searched for dict.bin / lm.bin: next to the DLL, its `data\` folder,
/// the parent's `data\` (the x86 / arm64 DLLs live in subfolders), then
/// `%ProgramFiles%\ZhuyinShuangpin\data` (the 64-bit Program Files, also from
/// 32-bit processes).
fn data_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(dir) = dll::dll_path().parent() {
        dirs.push(dir.to_path_buf());
        dirs.push(dir.join("data"));
        if let Some(up) = dir.parent() {
            dirs.push(up.join("data"));
        }
    }
    for var in ["ProgramW6432", "ProgramFiles"] {
        if let Some(pf) = std::env::var_os(var) {
            dirs.push(PathBuf::from(pf).join("ZhuyinShuangpin").join("data"));
        }
    }
    dirs
}

/// `%APPDATA%\ZhuyinShuangpin` for settings.json and user.json.
fn user_dir() -> PathBuf {
    match std::env::var_os("APPDATA") {
        Some(p) => PathBuf::from(p).join("ZhuyinShuangpin"),
        None => std::env::temp_dir().join("ZhuyinShuangpin"),
    }
}

static STORE: OnceLock<Mutex<Store>> = OnceLock::new();

/// The engine shared by every text service in this process.
fn store() -> MutexGuard<'static, Store> {
    STORE
        .get_or_init(|| {
            let store = Store::load(&data_dirs(), user_dir())
                .or_else(|_| Store::load(&[], user_dir()))
                .expect("the built-in sample dictionary loads");
            Mutex::new(store)
        })
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}
