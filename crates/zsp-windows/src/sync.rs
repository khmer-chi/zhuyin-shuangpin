//! Encrypted sync of the learned words (`zsp-sync`), the platform-independent half.
//!
//! Files in the user folder (`%APPDATA%\ZhuyinShuangpin`):
//! * `sync.dat`: the session token and recovery code, JSON sealed by the caller's
//!   `protect` (DPAPI `CryptProtectData` on Windows, see `win::dpapi`)
//! * `sync-state.json`: when the last sync happened / was last tried (not secret)
//!
//! The 同步 window (`win::syncwin`, its own rundll32 process) signs in and syncs
//! user.json directly; every app with the input method also syncs quietly at most
//! every 10 minutes into its live engine (`win::autosync`). Both work on a copy of
//! the dictionary and merge the result back, so typing never waits for the network.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::json;
use zsp_core::UserDict;
use zsp_sync::{Client, Error, RecoveryCode, Report};

use crate::store::Store;

pub const BASE_URL: &str = "https://sync.zhuyin.taiwan.im";
/// quiet syncs from the input method happen at most this often
pub const AUTO_INTERVAL_SECS: u64 = 10 * 60;

const SECRETS: &str = "sync.dat";
const STATE: &str = "sync-state.json";

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Session token and recovery code (display form).
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Secrets {
    pub token: Option<String>,
    pub code: Option<String>,
}

impl Secrets {
    pub fn ready(&self) -> bool {
        self.token.is_some() && self.code.is_some()
    }

    /// Read `sync.dat`, opened with `unprotect`. Missing or unreadable: signed out.
    pub fn load(dir: &Path, unprotect: impl Fn(&[u8]) -> Option<Vec<u8>>) -> Secrets {
        let Some(plain) = std::fs::read(dir.join(SECRETS)).ok().and_then(|b| unprotect(&b)) else {
            return Secrets::default();
        };
        let v: serde_json::Value = serde_json::from_slice(&plain).unwrap_or_default();
        let s = |k: &str| v[k].as_str().filter(|s| !s.is_empty()).map(str::to_string);
        Secrets { token: s("token"), code: s("code") }
    }

    /// Write `sync.dat` sealed with `protect`; with nothing to keep, delete it.
    pub fn save(&self, dir: &Path, protect: impl Fn(&[u8]) -> Option<Vec<u8>>) -> bool {
        let path = dir.join(SECRETS);
        if self.token.is_none() && self.code.is_none() {
            return std::fs::remove_file(&path).is_ok() || !path.exists();
        }
        let plain = json!({ "token": self.token, "code": self.code }).to_string();
        match protect(plain.as_bytes()) {
            Some(sealed) => write_atomic(dir, &path, &sealed),
            None => false,
        }
    }
}

/// When the last sync succeeded and when one was last started (Unix seconds).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct State {
    pub last_sync: Option<u64>,
    pub last_attempt: Option<u64>,
}

impl State {
    pub fn load(dir: &Path) -> State {
        let v: serde_json::Value =
            std::fs::read_to_string(dir.join(STATE)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        State { last_sync: v["last_sync"].as_u64(), last_attempt: v["last_attempt"].as_u64() }
    }

    pub fn save(&self, dir: &Path) {
        let text = json!({ "last_sync": self.last_sync, "last_attempt": self.last_attempt }).to_string();
        write_atomic(dir, &dir.join(STATE), text.as_bytes());
    }

    /// Whether a quiet sync is due at `now`.
    pub fn due(&self, now: u64) -> bool {
        self.last_attempt.map_or(true, |t| now < t || now - t >= AUTO_INTERVAL_SECS)
    }
}

fn write_atomic(dir: &Path, path: &Path, bytes: &[u8]) -> bool {
    let tmp = path.with_extension("tmp");
    std::fs::create_dir_all(dir).is_ok() && std::fs::write(&tmp, bytes).is_ok() && std::fs::rename(&tmp, path).is_ok()
}

/// Claim the next quiet sync for this process: false if another process (or this one)
/// tried less than 10 minutes ago.
pub fn claim_auto_sync(dir: &Path, now: u64) -> bool {
    let mut state = State::load(dir);
    if !state.due(now) {
        return false;
    }
    state.last_attempt = Some(now);
    state.save(dir);
    true
}

/// Record a successful sync.
pub fn record_success(dir: &Path, now: u64) {
    let mut state = State::load(dir);
    state.last_sync = Some(now);
    state.save(dir);
}

/// "剛剛", "5 分鐘前", "3 小時前", "2 天前".
pub fn ago(then: u64, now: u64) -> String {
    let s = now.saturating_sub(then);
    match s {
        0..=59 => "剛剛".into(),
        60..=3599 => format!("{} 分鐘前", s / 60),
        3600..=86399 => format!("{} 小時前", s / 3600),
        _ => format!("{} 天前", s / 86400),
    }
}

/// A sync error for the user, one line. Unknown server answers (such as 402 from a future
/// subscription check) get a readable message instead of the raw response.
pub fn describe(e: &Error) -> String {
    match e {
        Error::NotLoggedIn => "登入已過期，請重新登入。".into(),
        Error::WrongKey => "雲端的資料是用另一組復原碼加密的。請從已經同步的裝置重新加入，或輸入它「查看復原碼」顯示的復原碼。".into(),
        Error::BadCode => "復原碼不正確，請檢查有沒有打錯。".into(),
        Error::Network(_) => "連不上同步伺服器，請檢查網路。".into(),
        Error::Server(402, _) | Error::PaymentRequired => "這個帳號需要訂閱同步方案才能同步（在手機 App 裡購買）。".into(),
        Error::PairExpired => "QR code 已過期或已經用過，請重新產生一個。".into(),
        Error::OtherAccount => "兩台裝置登入的不是同一個 Google 帳號。".into(),
        Error::Server(s, _) => format!("同步伺服器發生錯誤（{s}），請稍後再試。"),
    }
}

pub fn describe_report(r: &Report) -> &'static str {
    match (r.downloaded, r.uploaded) {
        (false, false) => "已同步，沒有新的詞。",
        (true, false) => "已同步：下載了新的詞。",
        (false, true) => "已同步：上傳了這台電腦的新詞。",
        (true, true) => "已同步：下載也上傳了新的詞。",
    }
}

fn read_user(path: &Path) -> UserDict {
    std::fs::read_to_string(path).ok().and_then(|t| UserDict::from_json(&t).ok()).unwrap_or_default()
}

/// Sync `user.json` in `dir` (the 同步 window has no engine): sync a copy, then merge the
/// result into whatever is on disk by then (an app may have saved meanwhile) and write it.
pub fn sync_file(dir: &Path, base: &str, token: &str, code: &str) -> Result<Report, Error> {
    let code = RecoveryCode::parse(code)?;
    let path: PathBuf = dir.join("user.json");
    let mut copy = read_user(&path);
    let report = Client::new(base, token).sync(&code, &mut copy)?;
    if report.downloaded {
        let mut disk = read_user(&path);
        disk.merge(&copy);
        if !write_atomic(dir, &path, disk.to_json().as_bytes()) {
            return Err(Error::Network("無法寫入 user.json".into()));
        }
    }
    Ok(report)
}

/// Sync the live engine: copy the dictionary under the lock, talk to the server without
/// it, merge the result back. `with_store` runs a closure with the locked store.
pub fn sync_store(
    with_store: impl Fn(&mut dyn FnMut(&mut Store)),
    base: &str,
    token: &str,
    code: &str,
) -> Result<Report, Error> {
    let code = RecoveryCode::parse(code)?;
    let mut copy = UserDict::default();
    with_store(&mut |s: &mut Store| {
        s.refresh();
        copy = s.engine.user.clone();
    });
    let report = Client::new(base, token).sync(&code, &mut copy)?;
    if report.downloaded {
        with_store(&mut |s: &mut Store| {
            s.absorb(&copy);
        });
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("zsp-windows-sync-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    // stand-ins for DPAPI
    fn seal(b: &[u8]) -> Option<Vec<u8>> {
        Some(b.iter().map(|x| x ^ 0x5a).collect())
    }

    #[test]
    fn secrets_are_sealed_and_cleared() {
        let dir = temp_dir("secrets");
        assert_eq!(Secrets::load(&dir, seal), Secrets::default());
        let s = Secrets { token: Some("tok".into()), code: Some("ABCD".into()) };
        assert!(s.save(&dir, seal));
        let raw = std::fs::read(dir.join(SECRETS)).unwrap();
        assert!(!String::from_utf8_lossy(&raw).contains("tok"), "stored sealed");
        assert_eq!(Secrets::load(&dir, seal), s);
        assert!(Secrets::load(&dir, |_| None).token.is_none(), "can't unseal: signed out");
        assert!(Secrets::default().save(&dir, seal));
        assert!(!dir.join(SECRETS).exists());
        assert!(!Secrets { token: Some("t".into()), code: None }.save(&dir, |_| None));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn auto_sync_is_throttled_across_processes() {
        let dir = temp_dir("throttle");
        assert!(claim_auto_sync(&dir, 1000));
        assert!(!claim_auto_sync(&dir, 1000 + 599));
        assert!(claim_auto_sync(&dir, 1000 + 600));
        assert!(claim_auto_sync(&dir, 10), "clock went back");
        record_success(&dir, 50);
        assert_eq!(State::load(&dir), State { last_sync: Some(50), last_attempt: Some(10) });
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn messages() {
        assert_eq!(ago(100, 130), "剛剛");
        assert_eq!(ago(0, 300), "5 分鐘前");
        assert_eq!(ago(0, 7200), "2 小時前");
        assert_eq!(ago(0, 3 * 86400), "3 天前");
        assert!(describe(&Error::Server(402, "{\"error\":\"subscription\"}".into())).contains("訂閱"));
        assert!(describe(&Error::Server(418, "teapot".into())).contains("418"));
        assert!(!describe(&Error::Network("x".into())).contains('\n'));
    }

    #[test]
    fn bad_code_or_no_server_fails_cleanly() {
        let dir = temp_dir("fail");
        assert!(matches!(sync_file(&dir, "http://127.0.0.1:9", "t", "nope"), Err(Error::BadCode)));
        let code = RecoveryCode::generate().to_display();
        assert!(matches!(sync_file(&dir, "http://127.0.0.1:9", "t", &code), Err(Error::Network(_))));
        assert!(!dir.join("user.json").exists());
        let store = std::sync::Mutex::new(Store::load(&[], dir.clone()).unwrap());
        let with = |f: &mut dyn FnMut(&mut Store)| f(&mut store.lock().unwrap());
        assert!(matches!(sync_store(with, "http://127.0.0.1:9", "t", &code), Err(Error::Network(_))));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Against the local server (`cd sync && npx wrangler dev --port 8788`, DEV_LOGIN=1):
    /// `ZSP_SYNC_URL=http://localhost:8788 cargo test -p zsp-windows -- --ignored`.
    #[test]
    #[ignore]
    fn window_and_live_engine_sync_through_the_server() {
        let base = std::env::var("ZSP_SYNC_URL").unwrap_or_else(|_| "http://localhost:8788".into());
        let token = Client::login_dev(&base, &format!("win-{}", std::process::id())).unwrap();
        let code = RecoveryCode::generate().to_display();
        let k = |z: &str| vec![z.to_string()];
        let (a, b) = (temp_dir("pc-a"), temp_dir("pc-b"));
        // PC A: the window syncs user.json
        let mut words = UserDict::default();
        words.learn("課金", &k("ㄎㄜˋㄐㄧㄣ"));
        std::fs::write(a.join("user.json"), words.to_json()).unwrap();
        assert!(sync_file(&a, &base, &token, &code).unwrap().uploaded);
        // PC B: an app's live engine picks it up
        let store = std::sync::Mutex::new(Store::load(&[], b.clone()).unwrap());
        let with = |f: &mut dyn FnMut(&mut Store)| f(&mut store.lock().unwrap());
        assert!(sync_store(with, &base, &token, &code).unwrap().downloaded);
        assert_eq!(store.lock().unwrap().engine.user.count("課金", &k("ㄎㄜˋㄐㄧㄣ")), 1);
        assert_eq!(read_user(&b.join("user.json")).count("課金", &k("ㄎㄜˋㄐㄧㄣ")), 1);
        Client::new(&base, &token).delete_account().unwrap();
    }
}
