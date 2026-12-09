//! C interface for platform shells (macOS InputMethodKit first).
//! One global engine; any number of sessions. All strings are UTF-8; strings the
//! library returns must be released with `zsp_string_free`.

use std::ffi::{c_char, CStr, CString};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use zsp_core::{Bigram, Dictionary, Drill, Engine, Press, Scheme, SchemeConfig, Session, UserDict};

struct Global {
    engine: Engine,
    user_path: PathBuf,
    dir: PathBuf,
    /// preset id, or "custom" for the data dir's scheme.json
    scheme_id: String,
    /// plain digits type tones (Shift + digit picks); default: digits pick
    tone_digits: bool,
}

const CUSTOM: &str = "custom";

/// The scheme chosen in settings.json ({"scheme": "<id>"}), if any.
fn settings_scheme(text: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(text).ok()?;
    v.get("scheme")?.as_str().map(String::from)
}

/// "digits": "tone" in settings.json: plain digits type tones.
fn settings_tone_digits(text: &str) -> bool {
    let v: serde_json::Value = serde_json::from_str(text).unwrap_or_default();
    v.get("digits").and_then(|c| c.as_str()) == Some("tone")
}

fn save_settings(g: &Global) {
    let json = serde_json::json!({
        "scheme": g.scheme_id,
        "digits": if g.tone_digits { "tone" } else { "select" },
    })
    .to_string();
    if let Err(e) = std::fs::write(g.dir.join("settings.json"), json) {
        eprintln!("zsp: settings.json: {e}");
    }
}

/// Scheme config for `id` (a preset id or "custom").
fn scheme_config(dir: &std::path::Path, id: &str) -> Result<SchemeConfig, String> {
    if id == CUSTOM {
        let t = std::fs::read_to_string(dir.join("scheme.json")).map_err(|e| format!("scheme.json: {e}"))?;
        return SchemeConfig::from_json(&t).map_err(|e| e.to_string());
    }
    zsp_core::preset(id).ok_or_else(|| format!("沒有鍵位方案 {id}"))
}

/// Which scheme to start with: settings.json, else scheme.json if present, else 自然碼.
fn initial_scheme_id(dir: &std::path::Path) -> String {
    if let Some(id) = std::fs::read_to_string(dir.join("settings.json")).ok().and_then(|t| settings_scheme(&t)) {
        if id == CUSTOM || zsp_core::preset(&id).is_some() {
            return id;
        }
    }
    if dir.join("scheme.json").exists() { CUSTOM.into() } else { "ziranma".into() }
}

static GLOBAL: OnceLock<Mutex<Global>> = OnceLock::new();

fn with<R>(f: impl FnOnce(&mut Global) -> R) -> Option<R> {
    let m = GLOBAL.get()?;
    let mut g = m.lock().unwrap_or_else(|e| e.into_inner());
    Some(f(&mut g))
}

fn out(s: String) -> *mut c_char {
    CString::new(s).map(CString::into_raw).unwrap_or(std::ptr::null_mut())
}

/// `res`: read-only data (dict.bin / lm.bin or their text forms); `dir`: the user's
/// writable files (settings.json, scheme.json, user.json). The same folder on macOS; on
/// iOS the keyboard extension's bundle and the App Group container.
fn load(res: &Path, dir: &Path) -> Result<Global, String> {
    let read = |name: &str| std::fs::read_to_string(dir.join(name)).ok();
    let read_res = |name: &str| std::fs::read_to_string(res.join(name)).ok();
    let scheme_id = initial_scheme_id(dir);
    let (scheme, _) = Scheme::compile(&scheme_config(dir, &scheme_id)?);
    // prefer the compact memory-mapped files; text files still work
    let dict = if res.join("dict.bin").exists() {
        Dictionary::open(&res.join("dict.bin"))?
    } else {
        Dictionary::from_tsv(&read_res("dict.tsv").unwrap_or_else(|| zsp_core::SAMPLE_DICT_TSV.to_string()))?
    };
    let user_path = dir.join("user.json");
    let user = read("user.json").map(|t| UserDict::from_json(&t)).transpose().map_err(|e| e.to_string())?;
    let mut engine = Engine::new(scheme, dict, user.unwrap_or_default());
    if res.join("lm.bin").exists() {
        engine = engine.with_lm(Bigram::open(&res.join("lm.bin"))?);
    } else if let Some(t) = read_res("static_lm.arpa") {
        engine = engine.with_lm(Bigram::from_arpa(&t)?);
    }
    let tone_digits = settings_tone_digits(&std::fs::read_to_string(dir.join("settings.json")).unwrap_or_default());
    Ok(Global { engine, user_path, dir: dir.to_path_buf(), scheme_id, tone_digits })
}

fn init(res: &Path, dir: &Path) -> i32 {
    if GLOBAL.get().is_some() {
        return 1;
    }
    match load(res, dir) {
        Ok(g) => {
            let _ = GLOBAL.set(Mutex::new(g));
            0
        }
        Err(e) => {
            eprintln!("zsp_init: {e}");
            -1
        }
    }
}

/// Like `zsp_init`, but read-only data (dict.bin, lm.bin) comes from `resource_dir` and the
/// user's files (user.json, settings.json, scheme.json) from `user_dir`.
/// Returns 0 on success, 1 if already initialised, -1 on error.
///
/// # Safety
/// Both arguments must be valid NUL-terminated UTF-8 strings.
#[no_mangle]
pub unsafe extern "C" fn zsp_init_with(resource_dir: *const c_char, user_dir: *const c_char) -> i32 {
    if resource_dir.is_null() || user_dir.is_null() {
        return -1;
    }
    let (Ok(res), Ok(dir)) = (CStr::from_ptr(resource_dir).to_str(), CStr::from_ptr(user_dir).to_str()) else {
        return -1;
    };
    init(Path::new(res), Path::new(dir))
}

/// Load data from `data_dir` (dict.bin or dict.tsv, lm.bin or static_lm.arpa, settings.json,
/// scheme.json, user.json; all optional).
/// Returns 0 on success, 1 if already initialised, -1 on error.
///
/// # Safety
/// `data_dir` must be a valid NUL-terminated UTF-8 string.
#[no_mangle]
pub unsafe extern "C" fn zsp_init(data_dir: *const c_char) -> i32 {
    if data_dir.is_null() {
        return -1;
    }
    let Ok(dir) = CStr::from_ptr(data_dir).to_str() else { return -1 };
    init(Path::new(dir), Path::new(dir))
}

/// Switch the key scheme (preset id or "custom") and remember it in settings.json.
/// Returns 1 on success. Sessions should be cancelled afterwards.
///
/// # Safety
/// `id` must be a valid NUL-terminated UTF-8 string.
#[no_mangle]
pub unsafe extern "C" fn zsp_set_scheme(id: *const c_char) -> i32 {
    if id.is_null() {
        return 0;
    }
    let Ok(id) = CStr::from_ptr(id).to_str() else { return 0 };
    with(|g| match scheme_config(&g.dir, id) {
        Ok(cfg) => {
            g.engine.scheme = Scheme::compile(&cfg).0;
            g.scheme_id = id.to_string();
            save_settings(g);
            1
        }
        Err(e) => {
            eprintln!("zsp_set_scheme: {e}");
            0
        }
    })
    .unwrap_or(0)
}

/// 1 if plain digits type tones (Shift + digit picks a candidate), 0 if digits pick (default).
#[no_mangle]
pub extern "C" fn zsp_tone_digits() -> i32 {
    with(|g| g.tone_digits as i32).unwrap_or(0)
}

/// 1 if the active scheme types something with `key` (a symbol, initial, final or tone key).
#[no_mangle]
pub extern "C" fn zsp_is_scheme_key(key: u32) -> i32 {
    let Some(c) = char::from_u32(key) else { return 0 };
    with(|g| g.engine.scheme.uses_key(c) as i32).unwrap_or(0)
}

/// 1 if plain digits go to the input (tones with 數字鍵打聲調, or a 注音 scheme whose
/// symbols are on the digits); Shift + digit then picks a candidate.
#[no_mangle]
pub extern "C" fn zsp_digit_keys() -> i32 {
    with(|g| (g.tone_digits || g.engine.scheme.types_symbol('1')) as i32).unwrap_or(0)
}

/// The typing-practice word in progress (練習打字), checked against the active scheme.
static DRILL: Mutex<Option<Drill>> = Mutex::new(None);

/// Start a practice word: `text` (Han) with its `reading` (Zhuyin, syllables separated by
/// spaces). Returns "han\tzhuyin\tkeys" per character, or NULL if the scheme can't type it.
/// Free with `zsp_string_free`.
///
/// # Safety
/// Both arguments must be valid NUL-terminated UTF-8 strings.
#[no_mangle]
pub unsafe extern "C" fn zsp_drill_start(text: *const c_char, reading: *const c_char) -> *mut c_char {
    if text.is_null() || reading.is_null() {
        return std::ptr::null_mut();
    }
    let (Ok(t), Ok(r)) = (CStr::from_ptr(text).to_str(), CStr::from_ptr(reading).to_str()) else {
        return std::ptr::null_mut();
    };
    let d = with(|g| Drill::new(&g.engine.scheme, t, r)).flatten();
    let lines = d.as_ref().map(|d| {
        d.syllables.iter().map(|s| format!("{}\t{}\t{}", s.han, s.zhuyin, s.codes[0])).collect::<Vec<_>>().join("\n")
    });
    *DRILL.lock().unwrap_or_else(|e| e.into_inner()) = d;
    lines.map(out).unwrap_or(std::ptr::null_mut())
}

/// A key in the practice word: 0 ignored, 1 right, 2 character done, 3 word done; a wrong
/// key returns minus the wanted key's code point.
#[no_mangle]
pub extern "C" fn zsp_drill_press(key: u32) -> i32 {
    let Some(c) = char::from_u32(key) else { return 0 };
    let mut drill = DRILL.lock().unwrap_or_else(|e| e.into_inner());
    let Some(d) = drill.as_mut() else { return 0 };
    match with(|g| d.press(&g.engine.scheme, c)) {
        Some(Press::Right) => 1,
        Some(Press::CharDone) => 2,
        Some(Press::WordDone) => 3,
        Some(Press::Wrong(want)) => -(want as i32),
        _ => 0,
    }
}

/// The next key to press in the practice word (0 if none).
#[no_mangle]
pub extern "C" fn zsp_drill_expected() -> u32 {
    DRILL.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|d| d.expected()).map(|c| c as u32).unwrap_or(0)
}

/// Set whether plain digits type tones, and save it.
#[no_mangle]
pub extern "C" fn zsp_set_tone_digits(on: i32) {
    with(|g| {
        g.tone_digits = on != 0;
        save_settings(g);
    });
}

/// Id of the active scheme.
#[no_mangle]
pub extern "C" fn zsp_current_scheme() -> *mut c_char {
    with(|g| out(g.scheme_id.clone())).unwrap_or(std::ptr::null_mut())
}

/// Available schemes, one "id\tname" per line; "custom" only if scheme.json exists.
#[no_mangle]
pub extern "C" fn zsp_schemes() -> *mut c_char {
    with(|g| {
        let mut lines: Vec<String> = zsp_core::PRESETS
            .iter()
            .filter_map(|(id, _)| zsp_core::preset(id).map(|c| format!("{id}\t{}", c.name)))
            .collect();
        if g.dir.join("scheme.json").exists() {
            lines.push(format!("{CUSTOM}\t自訂（scheme.json）"));
        }
        out(lines.join("\n"))
    })
    .unwrap_or(std::ptr::null_mut())
}

#[no_mangle]
pub extern "C" fn zsp_session_new() -> *mut Session {
    Box::into_raw(Box::new(Session::new()))
}

/// # Safety
/// `s` must come from `zsp_session_new` and not be used afterwards.
#[no_mangle]
pub unsafe extern "C" fn zsp_session_free(s: *mut Session) {
    if !s.is_null() {
        drop(Box::from_raw(s));
    }
}

/// Feed one key (a Unicode scalar). 1 = accepted, 0 = rejected.
///
/// # Safety
/// `s` must be a live session.
#[no_mangle]
pub unsafe extern "C" fn zsp_session_input(s: *mut Session, key: u32) -> i32 {
    let (Some(s), Some(c)) = (s.as_mut(), char::from_u32(key)) else { return 0 };
    with(|g| s.input(&g.engine, c) as i32).unwrap_or(0)
}

/// # Safety
/// `s` must be a live session.
#[no_mangle]
pub unsafe extern "C" fn zsp_session_backspace(s: *mut Session) -> i32 {
    let Some(s) = s.as_mut() else { return 0 };
    with(|g| s.backspace(&g.engine) as i32).unwrap_or(0)
}

/// # Safety
/// `s` must be a live session.
#[no_mangle]
pub unsafe extern "C" fn zsp_session_is_composing(s: *const Session) -> i32 {
    s.as_ref().is_some_and(|s| s.is_composing()) as i32
}

/// 1 when the next key is a final (a first key waits for its second).
/// # Safety
/// `s` must be a live session or null.
#[no_mangle]
pub unsafe extern "C" fn zsp_session_awaiting_final(s: *const Session) -> i32 {
    let Some(s) = s.as_ref() else { return 0 };
    with(|g| s.awaiting_final(&g.engine)).unwrap_or(false) as i32
}

/// # Safety
/// `s` must be a live session.
#[no_mangle]
pub unsafe extern "C" fn zsp_session_cancel(s: *mut Session) {
    if let Some(s) = s.as_mut() {
        s.cancel();
    }
}

/// # Safety
/// `s` must be a live session.
#[no_mangle]
pub unsafe extern "C" fn zsp_session_preedit(s: *const Session) -> *mut c_char {
    let Some(s) = s.as_ref() else { return std::ptr::null_mut() };
    with(|g| out(s.preedit(&g.engine))).unwrap_or(std::ptr::null_mut())
}

/// Candidates joined with '\n'.
///
/// # Safety
/// `s` must be a live session.
#[no_mangle]
pub unsafe extern "C" fn zsp_session_candidates(s: *const Session, limit: u32) -> *mut c_char {
    let Some(s) = s.as_ref() else { return std::ptr::null_mut() };
    with(|g| out(s.candidates(&g.engine, limit as usize).join("\n"))).unwrap_or(std::ptr::null_mut())
}

fn save(g: &Global) {
    if let Some(dir) = g.user_path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(&g.user_path, g.engine.user.to_json());
}

/// Merge another user.json (e.g. words learned by the iOS keyboard while it had no
/// full access) into the user dictionary and save it. Returns 1 if merged, 0 if the
/// file is missing, -1 if it can't be read.
///
/// # Safety
/// `path` must be a valid NUL-terminated UTF-8 string.
#[no_mangle]
pub unsafe extern "C" fn zsp_merge_user_file(path: *const c_char) -> i32 {
    if path.is_null() {
        return -1;
    }
    let Ok(path) = CStr::from_ptr(path).to_str() else { return -1 };
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return 0,
        Err(_) => return -1,
    };
    let Ok(other) = UserDict::from_json(&text) else { return -1 };
    with(|g| {
        if !g.engine.user.covers(&other) {
            g.engine.user.merge(&other);
            save(g);
        }
        1
    })
    .unwrap_or(-1)
}

/// Pick candidate `index`. Returns the text to commit, or NULL while input remains.
///
/// # Safety
/// `s` must be a live session.
#[no_mangle]
pub unsafe extern "C" fn zsp_session_select(s: *mut Session, index: u32) -> *mut c_char {
    let Some(s) = s.as_mut() else { return std::ptr::null_mut() };
    with(|g| {
        let r = s.select(&mut g.engine, index as usize);
        save(g);
        r.map(out).unwrap_or(std::ptr::null_mut())
    })
    .unwrap_or(std::ptr::null_mut())
}

/// Move the focus one word left (delta < 0) or right. 1 if composing.
///
/// # Safety
/// `s` must be a live session.
#[no_mangle]
pub unsafe extern "C" fn zsp_session_move(s: *mut Session, delta: i32) -> i32 {
    let Some(s) = s.as_mut() else { return 0 };
    with(|g| s.move_focus(&g.engine, delta) as i32).unwrap_or(0)
}

/// UTF-16 range of the focused word inside the preedit. 1 if there is one.
///
/// # Safety
/// `s` must be a live session; `start` and `len` must be valid pointers.
#[no_mangle]
pub unsafe extern "C" fn zsp_session_focus(s: *const Session, start: *mut u32, len: *mut u32) -> i32 {
    let Some(s) = s.as_ref() else { return 0 };
    match with(|g| s.focus_range(&g.engine)).flatten() {
        Some((a, b)) if !start.is_null() && !len.is_null() => {
            *start = a as u32;
            *len = b as u32;
            1
        }
        _ => 0,
    }
}

/// Forget the learned candidate at `index` (at the focus). 1 if removed.
///
/// # Safety
/// `s` must be a live session.
#[no_mangle]
pub unsafe extern "C" fn zsp_session_forget(s: *mut Session, index: u32) -> i32 {
    let Some(s) = s.as_mut() else { return 0 };
    with(|g| {
        let removed = s.forget(&mut g.engine, index as usize);
        if removed {
            save(g);
        }
        removed as i32
    })
    .unwrap_or(0)
}

/// One letter per candidate (same `limit` as zsp_session_candidates): 's' the whole
/// sentence, 'l' a word the user taught, 'w' anything else.
///
/// # Safety
/// `s` must be a live session.
#[no_mangle]
pub unsafe extern "C" fn zsp_session_candidate_kinds(s: *const Session, limit: u32) -> *mut c_char {
    let Some(s) = s.as_ref() else { return std::ptr::null_mut() };
    with(|g| out(String::from_utf8(s.candidate_kinds(&g.engine, limit as usize)).unwrap_or_default()))
        .unwrap_or(std::ptr::null_mut())
}

/// The keys out of `keys` that the session would take now (after a first key: the
/// second keys that make a syllable).
///
/// # Safety
/// `s` must be a live session; `keys` a valid NUL-terminated UTF-8 string.
#[no_mangle]
pub unsafe extern "C" fn zsp_session_accepted_keys(s: *const Session, keys: *const c_char) -> *mut c_char {
    let Some(s) = s.as_ref() else { return std::ptr::null_mut() };
    if keys.is_null() {
        return std::ptr::null_mut();
    }
    let Ok(keys) = CStr::from_ptr(keys).to_str() else { return std::ptr::null_mut() };
    with(|g| out(s.accepted_keys(&g.engine, keys))).unwrap_or(std::ptr::null_mut())
}

/// The conversion as characters (what Space commits), for an inline composition that
/// shows characters; `start`/`len` get the focused word (UTF-16), or len 0.
///
/// # Safety
/// `s` must be a live session; `start` and `len` valid pointers or NULL.
#[no_mangle]
pub unsafe extern "C" fn zsp_session_inline(s: *const Session, start: *mut u32, len: *mut u32) -> *mut c_char {
    let Some(s) = s.as_ref() else { return std::ptr::null_mut() };
    let Some((text, focus)) = with(|g| s.inline(&g.engine)) else { return std::ptr::null_mut() };
    let (a, b) = focus.unwrap_or((0, 0));
    if !start.is_null() {
        *start = a as u32;
    }
    if !len.is_null() {
        *len = b as u32;
    }
    out(text)
}

/// Learned words, most picked first, one per line: word \t zhuyin (space separated) \t count.
#[no_mangle]
pub extern "C" fn zsp_user_words(limit: u32) -> *mut c_char {
    with(|g| {
        let lines: Vec<String> = g
            .engine
            .user
            .entries()
            .into_iter()
            .take(limit as usize)
            .map(|(w, syls, c)| format!("{w}\t{}\t{c}", syls.join(" ")))
            .collect();
        out(lines.join("\n"))
    })
    .unwrap_or(std::ptr::null_mut())
}

/// Forget one learned word (`zhuyin` space separated, as zsp_user_words gives it). 1 if removed.
///
/// # Safety
/// `word` and `zhuyin` must be valid NUL-terminated UTF-8 strings.
#[no_mangle]
pub unsafe extern "C" fn zsp_user_forget(word: *const c_char, zhuyin: *const c_char) -> i32 {
    if word.is_null() || zhuyin.is_null() {
        return 0;
    }
    let (Ok(word), Ok(zhuyin)) = (CStr::from_ptr(word).to_str(), CStr::from_ptr(zhuyin).to_str()) else { return 0 };
    let syls: Vec<String> = zhuyin.split_whitespace().map(String::from).collect();
    with(|g| {
        let removed = g.engine.user.forget(word, &syls);
        if removed {
            save(g);
        }
        removed as i32
    })
    .unwrap_or(0)
}

/// Forget every learned word. Returns how many there were.
#[no_mangle]
pub extern "C" fn zsp_user_reset() -> i32 {
    with(|g| {
        let n = g.engine.user.forget_all();
        save(g);
        n as i32
    })
    .unwrap_or(0)
}

/// # Safety
/// `s` must be a live session.
#[no_mangle]
pub unsafe extern "C" fn zsp_session_commit(s: *mut Session) -> *mut c_char {
    let Some(s) = s.as_mut() else { return std::ptr::null_mut() };
    with(|g| {
        let text = s.commit(&mut g.engine);
        save(g);
        out(text)
    })
    .unwrap_or(std::ptr::null_mut())
}

/// # Safety
/// `s` must be a live session.
#[no_mangle]
pub unsafe extern "C" fn zsp_session_commit_raw(s: *mut Session) -> *mut c_char {
    let Some(s) = s.as_mut() else { return std::ptr::null_mut() };
    out(s.commit_raw())
}

/// 1 if `key` is a tone key in the active scheme (then plain digits don't select candidates).
#[no_mangle]
pub extern "C" fn zsp_is_tone_key(key: u32) -> i32 {
    let Some(c) = char::from_u32(key) else { return 0 };
    with(|g| g.engine.scheme.is_tone_key(c) as i32).unwrap_or(0)
}

/// # Safety
/// `p` must come from this library, or be NULL.
#[no_mangle]
pub unsafe extern "C" fn zsp_string_free(p: *mut c_char) {
    if !p.is_null() {
        drop(CString::from_raw(p));
    }
}

// ---- encrypted sync (crates/zsp-sync) ----
//
// Blocking network calls: call them off the main thread. Status codes (also in zsp.h):
// 0 ok, -1 bad arguments / engine not started, -2 not logged in (log in again),
// -3 the cloud copy was made with another recovery code, -4 the recovery code is mistyped,
// -5 network error, -6 server error, -7 syncing needs the paid sync plan.

const SYNC_BAD_ARGS: i32 = -1;

fn sync_status(e: &zsp_sync::Error) -> i32 {
    use zsp_sync::Error::*;
    match e {
        NotLoggedIn => -2,
        WrongKey => -3,
        BadCode => -4,
        Network(_) => -5,
        Server(402, _) => SYNC_PAYMENT_REQUIRED,
        Server(..) => -6,
        PaymentRequired => -7,
        PairExpired => SYNC_PAIR_EXPIRED,
        OtherAccount => SYNC_OTHER_ACCOUNT,
    }
}

const SYNC_PAIR_EXPIRED: i32 = -11;
const SYNC_OTHER_ACCOUNT: i32 = -12;
const SYNC_NOT_OUR_QR: i32 = -13;

/// 402 from the server: the account needs a subscription.
const SYNC_PAYMENT_REQUIRED: i32 = -7;
const SYNC_CANCELLED: i32 = -8;
const SYNC_NO_CLIENT_SECRET: i32 = -9;
const SYNC_TIMED_OUT: i32 = -10;

/// Sign in with Google in the default browser (loopback redirect + PKCE, see
/// `zsp_sync::oauth`) and return Google's ID token for `zsp_sync_login` (free with
/// `zsp_string_free`), or NULL with `*status` < 0: -8 cancelled, -9 this build has no
/// desktop client secret, -10 timed out, -5 network, -6 Google refused. Blocks until the
/// browser comes back (up to 5 minutes); `zsp_sync_cancel_sign_in` stops it.
///
/// # Safety
/// `status` NULL or a valid pointer.
#[cfg(target_os = "macos")]
#[no_mangle]
pub unsafe extern "C" fn zsp_sync_google_sign_in(status: *mut i32) -> *mut c_char {
    use zsp_sync::oauth::{self, SignInError::*};
    let (code, token) = match oauth::sign_in(&oauth::Config::google(), oauth::open_browser) {
        Ok(t) => (0, out(t)),
        Err(e) => {
            eprintln!("zsp: Google sign-in: {e}");
            let s = match e {
                Cancelled => SYNC_CANCELLED,
                MissingSecret => SYNC_NO_CLIENT_SECRET,
                TimedOut => SYNC_TIMED_OUT,
                Network(_) => -5,
                Refused(_) => -6,
            };
            (s, std::ptr::null_mut())
        }
    };
    if !status.is_null() {
        *status = code;
    }
    token
}

/// Stop a `zsp_sync_google_sign_in` waiting for the browser.
#[cfg(target_os = "macos")]
#[no_mangle]
pub extern "C" fn zsp_sync_cancel_sign_in() {
    zsp_sync::oauth::cancel();
}

/// 1 if the account already has synced data (another device set up the recovery code),
/// 0 if not, or a negative status.
///
/// # Safety
/// The strings must be valid NUL-terminated UTF-8.
#[no_mangle]
pub unsafe extern "C" fn zsp_sync_has_data(base_url: *const c_char, token: *const c_char) -> i32 {
    let (Some(b), Some(t)) = (arg(base_url), arg(token)) else { return SYNC_BAD_ARGS };
    zsp_sync::Client::new(b, t).has_data().map_or_else(|e| sync_status(&e), i32::from)
}

/// An entitlement call's result as JSON (free with `zsp_string_free`), or NULL with `*status`.
unsafe fn entitlement_out(r: Option<Result<zsp_sync::Entitlement, zsp_sync::Error>>, status: *mut i32) -> *mut c_char {
    let (code, json) = match r {
        Some(Ok(e)) => (0, out(serde_json::to_string(&e).expect("json"))),
        Some(Err(e)) => (sync_status(&e), std::ptr::null_mut()),
        None => (SYNC_BAD_ARGS, std::ptr::null_mut()),
    };
    if !status.is_null() {
        *status = code;
    }
    json
}

/// The account's sync plan: `{"subscribed":bool,"expires":ms|null,"platform":…,"product_id":…,
/// "required":bool}` (free with `zsp_string_free`), or NULL with `*status` < 0.
///
/// # Safety
/// The strings must be valid NUL-terminated UTF-8; `status` NULL or a valid pointer.
#[no_mangle]
pub unsafe extern "C" fn zsp_sync_me(base_url: *const c_char, token: *const c_char, status: *mut i32) -> *mut c_char {
    let r = match (arg(base_url), arg(token)) {
        (Some(b), Some(t)) => Some(zsp_sync::Client::new(b, t).me()),
        _ => None,
    };
    entitlement_out(r, status)
}

/// Report an App Store purchase (StoreKit 2 `Transaction.jwsRepresentation`) so the server can
/// verify it. Returns the account's plan like `zsp_sync_me`, or NULL with `*status` < 0
/// (-6 if the server refused the transaction).
///
/// # Safety
/// The strings must be valid NUL-terminated UTF-8; `status` NULL or a valid pointer.
#[no_mangle]
pub unsafe extern "C" fn zsp_sync_report_apple(
    base_url: *const c_char,
    token: *const c_char,
    signed_transaction: *const c_char,
    status: *mut i32,
) -> *mut c_char {
    let r = match (arg(base_url), arg(token), arg(signed_transaction)) {
        (Some(b), Some(t), Some(s)) => Some(zsp_sync::Client::new(b, t).report_apple(s)),
        _ => None,
    };
    entitlement_out(r, status)
}

// ---- moving the recovery code by QR code (zsp_sync::pair) ----

/// New device: a pairing request, as an opaque state string to hand back to the calls
/// below (keep it in memory only; free with `zsp_string_free`).
#[no_mangle]
pub extern "C" fn zsp_pair_new() -> *mut c_char {
    out(zsp_sync::PairRequest::new().to_state())
}

/// The text of the QR code to show for a pairing state, or NULL if `state` is invalid.
///
/// # Safety
/// `state` must be a valid NUL-terminated UTF-8 string.
#[no_mangle]
pub unsafe extern "C" fn zsp_pair_qr_text(state: *const c_char) -> *mut c_char {
    arg(state).and_then(zsp_sync::PairRequest::from_state).map_or(std::ptr::null_mut(), |r| out(r.qr_text()))
}

/// New device: open the pairing slot on the server (before showing the QR code). 0 or < 0.
///
/// # Safety
/// The strings must be valid NUL-terminated UTF-8.
#[no_mangle]
pub unsafe extern "C" fn zsp_sync_pair_open(base_url: *const c_char, token: *const c_char, state: *const c_char) -> i32 {
    let (Some(b), Some(t), Some(r)) = (arg(base_url), arg(token), arg(state).and_then(zsp_sync::PairRequest::from_state)) else {
        return SYNC_BAD_ARGS;
    };
    zsp_sync::Client::new(b, t).pair_open(&r).map_or_else(|e| sync_status(&e), |_| 0)
}

/// New device: the recovery code once the other device has sent it ("XXXX-…", free with
/// `zsp_string_free`); NULL with `*status` 0 while still waiting, or < 0 (-11: the slot
/// expired after 10 minutes: start over with a new state).
///
/// # Safety
/// The strings must be valid NUL-terminated UTF-8; `status` NULL or a valid pointer.
#[no_mangle]
pub unsafe extern "C" fn zsp_sync_pair_poll(base_url: *const c_char, token: *const c_char, state: *const c_char, status: *mut i32) -> *mut c_char {
    let (code, text) = match (arg(base_url), arg(token), arg(state).and_then(zsp_sync::PairRequest::from_state)) {
        (Some(b), Some(t), Some(r)) => match zsp_sync::Client::new(b, t).pair_poll(&r) {
            Ok(Some(c)) => (0, out(c.to_display())),
            Ok(None) => (0, std::ptr::null_mut()),
            Err(e) => (sync_status(&e), std::ptr::null_mut()),
        },
        _ => (SYNC_BAD_ARGS, std::ptr::null_mut()),
    };
    if !status.is_null() {
        *status = code;
    }
    text
}

/// What a scanned QR code is: 1 another device's pairing request (answer it with
/// `zsp_sync_pair_send`), 2 a recovery code (read it with `zsp_qr_code`), 0 neither.
///
/// # Safety
/// `text` must be a valid NUL-terminated UTF-8 string.
#[no_mangle]
pub unsafe extern "C" fn zsp_qr_kind(text: *const c_char) -> i32 {
    match arg(text).and_then(zsp_sync::parse_qr) {
        Some(zsp_sync::Scanned::Pair { .. }) => 1,
        Some(zsp_sync::Scanned::Code(_)) => 2,
        None => 0,
    }
}

/// The recovery code in a scanned code QR ("XXXX-…", free with `zsp_string_free`), or NULL.
///
/// # Safety
/// `text` must be a valid NUL-terminated UTF-8 string.
#[no_mangle]
pub unsafe extern "C" fn zsp_qr_code(text: *const c_char) -> *mut c_char {
    match arg(text).and_then(zsp_sync::parse_qr) {
        Some(zsp_sync::Scanned::Code(c)) => out(c.to_display()),
        _ => std::ptr::null_mut(),
    }
}

/// Answer a scanned pairing QR code with this device's recovery code. 0, or < 0
/// (-11 expired or already used, -12 the other device is signed in to another account,
/// -13 not a pairing QR code, -4 bad recovery code).
///
/// # Safety
/// The strings must be valid NUL-terminated UTF-8.
#[no_mangle]
pub unsafe extern "C" fn zsp_sync_pair_send(base_url: *const c_char, token: *const c_char, qr_text: *const c_char, code: *const c_char) -> i32 {
    let (Some(b), Some(t), Some(q), Some(c)) = (arg(base_url), arg(token), arg(qr_text), arg(code)) else { return SYNC_BAD_ARGS };
    let Some(zsp_sync::Scanned::Pair { id, to }) = zsp_sync::parse_qr(q) else { return SYNC_NOT_OUR_QR };
    let Ok(code) = zsp_sync::RecoveryCode::parse(c) else { return -4 };
    zsp_sync::Client::new(b, t).pair_send(&id, &to, &code).map_or_else(|e| sync_status(&e), |_| 0)
}

/// The QR text that carries a recovery code itself (for a computer to show a phone), or NULL.
///
/// # Safety
/// `code` must be a valid NUL-terminated UTF-8 string.
#[no_mangle]
pub unsafe extern "C" fn zsp_code_qr_text(code: *const c_char) -> *mut c_char {
    arg(code).and_then(|c| zsp_sync::RecoveryCode::parse(c).ok()).map_or(std::ptr::null_mut(), |c| out(c.qr_text()))
}

/// QR code modules for `text`: `*width` × `*width` characters, row by row, '1' dark and
/// '0' light (free with `zsp_string_free`); leave a light margin of 4 modules around it.
///
/// # Safety
/// `text` must be a valid NUL-terminated UTF-8 string; `width` a valid pointer.
#[no_mangle]
pub unsafe extern "C" fn zsp_qr_modules(text: *const c_char, width: *mut i32) -> *mut c_char {
    let Some((w, m)) = arg(text).and_then(zsp_sync::qr_modules) else { return std::ptr::null_mut() };
    if !width.is_null() {
        *width = w as i32;
    }
    out(m.iter().map(|&d| if d { '1' } else { '0' }).collect::<String>())
}

/// Non-null C string as &str.
unsafe fn arg<'a>(p: *const c_char) -> Option<&'a str> {
    if p.is_null() {
        return None;
    }
    CStr::from_ptr(p).to_str().ok()
}

/// Exchange a Google / Apple ID token (`provider` "google" or "apple") at `base_url` for a
/// session token. Returns the token (free with `zsp_string_free`), or NULL with `*status`
/// set to a negative status (`status` may be NULL).
///
/// # Safety
/// The strings must be valid NUL-terminated UTF-8; `status` NULL or a valid pointer.
#[no_mangle]
pub unsafe extern "C" fn zsp_sync_login(
    base_url: *const c_char,
    provider: *const c_char,
    id_token: *const c_char,
    status: *mut i32,
) -> *mut c_char {
    let (code, token) = match (arg(base_url), arg(provider), arg(id_token)) {
        (Some(b), Some(p), Some(t)) => match zsp_sync::Client::login(b, p, t) {
            Ok(token) => (0, out(token)),
            Err(e) => (sync_status(&e), std::ptr::null_mut()),
        },
        _ => (SYNC_BAD_ARGS, std::ptr::null_mut()),
    };
    if !status.is_null() {
        *status = code;
    }
    token
}

/// A new random recovery code, "XXXX-XXXX-…" (8 groups of 4). Free with `zsp_string_free`.
#[no_mangle]
pub extern "C" fn zsp_sync_new_code() -> *mut c_char {
    out(zsp_sync::RecoveryCode::generate().to_display())
}

/// A typed recovery code in its canonical form (forgives case, spaces, I/L/O), or NULL if
/// it isn't a valid code. Free with `zsp_string_free`.
///
/// # Safety
/// `text` must be a valid NUL-terminated UTF-8 string.
#[no_mangle]
pub unsafe extern "C" fn zsp_sync_normalize_code(text: *const c_char) -> *mut c_char {
    arg(text)
        .and_then(|t| zsp_sync::RecoveryCode::parse(t).ok())
        .map(|c| out(c.to_display()))
        .unwrap_or(std::ptr::null_mut())
}

/// Sync the engine's user dictionary: take in user.json as another process (the keyboard)
/// left it, then download, merge, upload — without holding the engine during the network
/// calls — and save user.json. Returns ≥ 0 on success (bit 1: words were downloaded,
/// bit 2: words were uploaded), or a negative status.
fn sync_engine(client: &zsp_sync::Client, code: &zsp_sync::RecoveryCode) -> i32 {
    let Some(mut copy) = with(|g| {
        take_in_user_file(g);
        g.engine.user.clone()
    }) else {
        return SYNC_BAD_ARGS;
    };
    match client.sync(code, &mut copy) {
        Ok(r) => {
            if r.downloaded {
                with(|g| {
                    g.engine.user.merge(&copy);
                    save(g);
                });
            }
            r.downloaded as i32 | (r.uploaded as i32) << 1
        }
        Err(e) => sync_status(&e),
    }
}

/// Merge in user.json from disk if it has something the engine doesn't (another process
/// sharing the folder may have written it since we loaded it), and save the union.
fn take_in_user_file(g: &mut Global) {
    let Ok(text) = std::fs::read_to_string(&g.user_path) else { return };
    let Ok(disk) = UserDict::from_json(&text) else { return };
    if !g.engine.user.covers(&disk) {
        g.engine.user.merge(&disk);
        save(g);
    }
}

/// See `sync_engine`.
///
/// # Safety
/// The strings must be valid NUL-terminated UTF-8.
#[no_mangle]
pub unsafe extern "C" fn zsp_sync_run(base_url: *const c_char, token: *const c_char, code: *const c_char) -> i32 {
    let (Some(b), Some(t), Some(c)) = (arg(base_url), arg(token), arg(code)) else { return SYNC_BAD_ARGS };
    match zsp_sync::RecoveryCode::parse(c) {
        Ok(code) => sync_engine(&zsp_sync::Client::new(b, t), &code),
        Err(e) => sync_status(&e),
    }
}

/// End the session on the server. 0 or a negative status.
///
/// # Safety
/// The strings must be valid NUL-terminated UTF-8.
#[no_mangle]
pub unsafe extern "C" fn zsp_sync_logout(base_url: *const c_char, token: *const c_char) -> i32 {
    let (Some(b), Some(t)) = (arg(base_url), arg(token)) else { return SYNC_BAD_ARGS };
    zsp_sync::Client::new(b, t).logout().map_or_else(|e| sync_status(&e), |_| 0)
}

/// Delete the account and its cloud copy (local words stay). 0 or a negative status.
///
/// # Safety
/// The strings must be valid NUL-terminated UTF-8.
#[no_mangle]
pub unsafe extern "C" fn zsp_sync_delete_account(base_url: *const c_char, token: *const c_char) -> i32 {
    let (Some(b), Some(t)) = (arg(base_url), arg(token)) else { return SYNC_BAD_ARGS };
    zsp_sync::Client::new(b, t).delete_account().map_or_else(|e| sync_status(&e), |_| 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cs(s: &str) -> CString {
        CString::new(s).unwrap()
    }

    unsafe fn take(p: *mut c_char) -> Option<String> {
        if p.is_null() {
            return None;
        }
        let s = CStr::from_ptr(p).to_str().unwrap().to_string();
        zsp_string_free(p);
        Some(s)
    }

    #[test]
    fn recovery_codes_through_the_c_api() {
        unsafe {
            let code = take(zsp_sync_new_code()).unwrap();
            assert_eq!(code.len(), 39);
            let sloppy = cs(&code.to_lowercase().replace('-', " "));
            assert_eq!(take(zsp_sync_normalize_code(sloppy.as_ptr())).as_deref(), Some(code.as_str()));
            assert!(take(zsp_sync_normalize_code(cs("ABCD-EFGH").as_ptr())).is_none());
            assert!(take(zsp_sync_normalize_code(std::ptr::null())).is_none());
            assert_ne!(take(zsp_sync_new_code()).unwrap(), code);
        }
    }

    #[test]
    fn sync_statuses() {
        use zsp_sync::Error::*;
        assert_eq!(sync_status(&NotLoggedIn), -2);
        assert_eq!(sync_status(&WrongKey), -3);
        assert_eq!(sync_status(&BadCode), -4);
        assert_eq!(sync_status(&Network("x".into())), -5);
        assert_eq!(sync_status(&Server(500, "x".into())), -6);
        assert_eq!(sync_status(&Server(402, "x".into())), -7);
        unsafe {
            assert_eq!(zsp_sync_has_data(cs("http://127.0.0.1:9").as_ptr(), cs("t").as_ptr()), -5);
            assert_eq!(zsp_sync_has_data(std::ptr::null(), cs("t").as_ptr()), -1);
        }
        assert_eq!(sync_status(&PaymentRequired), -7);
        unsafe {
            let mut status = 1;
            assert!(zsp_sync_me(cs("http://127.0.0.1:9").as_ptr(), std::ptr::null(), &mut status).is_null());
            assert_eq!(status, -1);
            assert!(zsp_sync_me(cs("http://127.0.0.1:9").as_ptr(), cs("t").as_ptr(), &mut status).is_null());
            assert_eq!(status, -5);
            let s = cs("jws");
            assert!(zsp_sync_report_apple(cs("http://127.0.0.1:9").as_ptr(), cs("t").as_ptr(), s.as_ptr(), &mut status).is_null());
            assert_eq!(status, -5);
        }
        unsafe {
            let (b, t) = (cs("http://127.0.0.1:9"), cs("token"));
            // a mistyped code fails before any network call
            assert_eq!(zsp_sync_run(b.as_ptr(), t.as_ptr(), cs("nope").as_ptr()), -4);
            assert_eq!(zsp_sync_run(b.as_ptr(), std::ptr::null(), cs("nope").as_ptr()), -1);
            let mut status = 1;
            assert!(zsp_sync_login(b.as_ptr(), std::ptr::null(), t.as_ptr(), &mut status).is_null());
            assert_eq!(status, -1);
            // nothing listens on port 9
            assert!(zsp_sync_login(b.as_ptr(), cs("google").as_ptr(), t.as_ptr(), &mut status).is_null());
            assert_eq!(status, -5);
            assert_eq!(zsp_sync_logout(b.as_ptr(), t.as_ptr()), -5);
        }
    }

    #[test]
    fn takes_in_words_another_process_saved() {
        let dir = std::env::temp_dir().join(format!("zsp-take-in-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut g = load(&dir, &dir).unwrap();
        let k = |z: &str| vec![z.to_string()];
        g.engine.user.learn("課金", &k("ㄎㄜˋㄐㄧㄣ"));
        save(&g);
        // the keyboard (another process) learned a word and saved after we loaded
        let mut kb = UserDict::from_json(&std::fs::read_to_string(&g.user_path).unwrap()).unwrap();
        kb.learn("美", &k("ㄇㄟˇ"));
        std::fs::write(&g.user_path, kb.to_json()).unwrap();
        g.engine.user.learn("課金", &k("ㄎㄜˋㄐㄧㄣ"));
        take_in_user_file(&mut g);
        assert_eq!(g.engine.user.count("美", &k("ㄇㄟˇ")), 1);
        assert_eq!(g.engine.user.count("課金", &k("ㄎㄜˋㄐㄧㄣ")), 2);
        let saved = UserDict::from_json(&std::fs::read_to_string(&g.user_path).unwrap()).unwrap();
        assert_eq!(saved.count("課金", &k("ㄎㄜˋㄐㄧㄣ")), 2);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Through the C API against the local server (see zsp-sync's ignored test):
    /// `ZSP_SYNC_URL=http://localhost:8788 cargo test -p zsp-ffi -- --ignored`.
    #[test]
    #[ignore]
    fn engine_syncs_through_the_server() {
        let base = std::env::var("ZSP_SYNC_URL").unwrap_or_else(|_| "http://localhost:8788".into());
        let who = format!("ffi-{}", std::process::id());
        let token = zsp_sync::Client::login_dev(&base, &who).unwrap();
        let code = zsp_sync::RecoveryCode::generate();
        let k = |z: &str| vec![z.to_string()];
        unsafe {
            let mut status = 1;
            let (b, t) = (cs(&base), cs(&token));
            let me = take(zsp_sync_me(b.as_ptr(), t.as_ptr(), &mut status)).unwrap();
            assert_eq!(status, 0);
            let me: zsp_sync::Entitlement = serde_json::from_str(&me).unwrap();
            assert!(!me.subscribed);
            assert_eq!(me.may_sync(), !me.required);
            let jws = cs("a.b.c");
            assert!(zsp_sync_report_apple(b.as_ptr(), t.as_ptr(), jws.as_ptr(), &mut status).is_null());
            assert_eq!(status, -6, "the server refuses a transaction it can't verify");
        }
        zsp_sync::Client::new(&base, &token).grant_dev(None).unwrap();
        // another device puts a word in the cloud
        let mut other = UserDict::default();
        other.learn("美", &k("ㄇㄟˇ"));
        zsp_sync::Client::new(&base, &token).sync(&code, &mut other).unwrap();

        let dir = std::env::temp_dir().join(format!("zsp-ffi-sync-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (b, t, c) = (cs(&base), cs(&token), cs(&code.to_display()));
        unsafe {
            assert!(zsp_init(cs(dir.to_str().unwrap()).as_ptr()) >= 0);
            with(|g| g.engine.user.learn("課金", &k("ㄎㄜˋㄐㄧㄣ")));
            assert_eq!(zsp_sync_run(b.as_ptr(), t.as_ptr(), c.as_ptr()), 3, "downloaded and uploaded");
            assert_eq!(with(|g| g.engine.user.count("美", &k("ㄇㄟˇ"))), Some(1));
            let saved = UserDict::from_json(&std::fs::read_to_string(dir.join("user.json")).unwrap()).unwrap();
            assert_eq!(saved.count("美", &k("ㄇㄟˇ")), 1);
            assert_eq!(zsp_sync_run(b.as_ptr(), t.as_ptr(), c.as_ptr()), 0, "nothing new");
            let wrong = cs(&zsp_sync::RecoveryCode::generate().to_display());
            assert_eq!(zsp_sync_run(b.as_ptr(), t.as_ptr(), wrong.as_ptr()), -3);
            assert_eq!(zsp_sync_delete_account(b.as_ptr(), t.as_ptr()), 0);
            assert_eq!(zsp_sync_run(b.as_ptr(), t.as_ptr(), c.as_ptr()), -2);
        }
        let mut status = 0;
        let fake = cs("not-a-real-id-token");
        assert!(unsafe { zsp_sync_login(cs(&base).as_ptr(), cs("google").as_ptr(), fake.as_ptr(), &mut status) }.is_null());
        assert_eq!(status, -2, "the server answers 401 to a malformed ID token");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn reads_settings() {
        assert_eq!(settings_scheme(r#"{"scheme":"xiaohe"}"#).as_deref(), Some("xiaohe"));
        assert_eq!(settings_scheme("{}"), None);
        assert!(!settings_tone_digits(""));
        assert!(!settings_tone_digits(r#"{"scheme":"xiaohe"}"#));
        assert!(settings_tone_digits(r#"{"scheme":"xiaohe","digits":"tone"}"#));
        assert_eq!(settings_scheme("not json"), None);
    }

    #[test]
    fn picks_initial_scheme() {
        let dir = std::env::temp_dir().join(format!("zsp-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(initial_scheme_id(&dir), "ziranma");
        std::fs::write(dir.join("scheme.json"), "{}").unwrap();
        assert_eq!(initial_scheme_id(&dir), "custom");
        std::fs::write(dir.join("settings.json"), r#"{"scheme":"mspy"}"#).unwrap();
        assert_eq!(initial_scheme_id(&dir), "mspy");
        std::fs::write(dir.join("settings.json"), r#"{"scheme":"nope"}"#).unwrap();
        assert_eq!(initial_scheme_id(&dir), "custom");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
