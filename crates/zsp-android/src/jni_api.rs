//! JNI entry points for `im.taiwan.zhuyin.Native` (all static methods).
//! One global `Ime`, created by `init`; every call after that locks it.

use std::path::Path;
use std::sync::Mutex;

use jni::objects::{JClass, JString};
use jni::sys::{jboolean, jint, jstring, JNI_FALSE, JNI_TRUE};
use jni::JNIEnv;

use crate::Ime;

static IME: Mutex<Option<Ime>> = Mutex::new(None);

fn with<R>(f: impl FnOnce(&mut Ime) -> R) -> Option<R> {
    let mut g = IME.lock().unwrap_or_else(|e| e.into_inner());
    g.as_mut().map(f)
}

fn jbool(b: bool) -> jboolean {
    if b {
        JNI_TRUE
    } else {
        JNI_FALSE
    }
}

fn jstr(env: &mut JNIEnv, s: &str) -> jstring {
    env.new_string(s).map(|s| s.into_raw()).unwrap_or(std::ptr::null_mut())
}

fn rstr(env: &mut JNIEnv, s: &JString) -> String {
    env.get_string(s).map(|s| s.into()).unwrap_or_default()
}

#[no_mangle]
pub extern "system" fn Java_im_taiwan_zhuyin_Native_init(mut env: JNIEnv, _: JClass, res: JString, user: JString) -> jboolean {
    let (res, user) = (rstr(&mut env, &res), rstr(&mut env, &user));
    let mut g = IME.lock().unwrap_or_else(|e| e.into_inner());
    if g.is_some() {
        return JNI_TRUE;
    }
    match Ime::new(Path::new(&res), Path::new(&user)) {
        Ok(ime) => {
            *g = Some(ime);
            JNI_TRUE
        }
        Err(_) => JNI_FALSE,
    }
}

#[no_mangle]
pub extern "system" fn Java_im_taiwan_zhuyin_Native_input(_: JNIEnv, _: JClass, key: jint) -> jboolean {
    let Some(c) = char::from_u32(key as u32) else { return JNI_FALSE };
    jbool(with(|i| i.input(c)).unwrap_or(false))
}

#[no_mangle]
pub extern "system" fn Java_im_taiwan_zhuyin_Native_backspace(_: JNIEnv, _: JClass) -> jboolean {
    jbool(with(|i| i.backspace()).unwrap_or(false))
}

#[no_mangle]
pub extern "system" fn Java_im_taiwan_zhuyin_Native_isComposing(_: JNIEnv, _: JClass) -> jboolean {
    jbool(with(|i| i.session.is_composing()).unwrap_or(false))
}

#[no_mangle]
pub extern "system" fn Java_im_taiwan_zhuyin_Native_awaitingFinal(_: JNIEnv, _: JClass) -> jboolean {
    jbool(with(|i| i.session.awaiting_final(&i.engine)).unwrap_or(false))
}

#[no_mangle]
pub extern "system" fn Java_im_taiwan_zhuyin_Native_cancel(_: JNIEnv, _: JClass) {
    with(|i| i.session.cancel());
}

#[no_mangle]
pub extern "system" fn Java_im_taiwan_zhuyin_Native_preedit(mut env: JNIEnv, _: JClass) -> jstring {
    let s = with(|i| i.preedit()).unwrap_or_default();
    jstr(&mut env, &s)
}

#[no_mangle]
pub extern "system" fn Java_im_taiwan_zhuyin_Native_candidates(mut env: JNIEnv, _: JClass, limit: jint) -> jstring {
    let s = with(|i| i.candidates(limit.max(0) as usize).join("\n")).unwrap_or_default();
    jstr(&mut env, &s)
}

/// Returns the committed text, or null while there is still input left.
#[no_mangle]
pub extern "system" fn Java_im_taiwan_zhuyin_Native_select(mut env: JNIEnv, _: JClass, index: jint) -> jstring {
    match with(|i| i.select(index.max(0) as usize)).flatten() {
        Some(t) => jstr(&mut env, &t),
        None => std::ptr::null_mut(),
    }
}

#[no_mangle]
pub extern "system" fn Java_im_taiwan_zhuyin_Native_commit(mut env: JNIEnv, _: JClass) -> jstring {
    let s = with(|i| i.commit()).unwrap_or_default();
    jstr(&mut env, &s)
}

#[no_mangle]
pub extern "system" fn Java_im_taiwan_zhuyin_Native_commitRaw(mut env: JNIEnv, _: JClass) -> jstring {
    let s = with(|i| i.commit_raw()).unwrap_or_default();
    jstr(&mut env, &s)
}

#[no_mangle]
pub extern "system" fn Java_im_taiwan_zhuyin_Native_moveFocus(_: JNIEnv, _: JClass, delta: jint) -> jboolean {
    jbool(with(|i| i.move_focus(delta)).unwrap_or(false))
}

/// The focused word as start << 32 | len (UTF-16 units), or -1.
#[no_mangle]
pub extern "system" fn Java_im_taiwan_zhuyin_Native_focusRange(_: JNIEnv, _: JClass) -> jni::sys::jlong {
    with(|i| i.focus_range()).flatten().map_or(-1, |(s, l)| ((s as i64) << 32) | l as i64)
}

#[no_mangle]
pub extern "system" fn Java_im_taiwan_zhuyin_Native_forget(_: JNIEnv, _: JClass, index: jint) -> jboolean {
    jbool(with(|i| i.forget(index.max(0) as usize)).unwrap_or(false))
}

/// One letter per candidate: 's' sentence, 'l' learned word, 'w' other.
#[no_mangle]
pub extern "system" fn Java_im_taiwan_zhuyin_Native_candidateKinds(mut env: JNIEnv, _: JClass, limit: jint) -> jstring {
    let s = with(|i| i.candidate_kinds(limit.max(0) as usize)).unwrap_or_default();
    jstr(&mut env, &s)
}

/// The keys out of `keys` that input would take now.
#[no_mangle]
pub extern "system" fn Java_im_taiwan_zhuyin_Native_acceptedKeys(mut env: JNIEnv, _: JClass, keys: JString) -> jstring {
    let keys = rstr(&mut env, &keys);
    let s = with(|i| i.accepted_keys(&keys)).unwrap_or_default();
    jstr(&mut env, &s)
}

#[no_mangle]
pub extern "system" fn Java_im_taiwan_zhuyin_Native_userWords(mut env: JNIEnv, _: JClass, limit: jint) -> jstring {
    let s = with(|i| i.user_words(limit.max(0) as usize)).unwrap_or_default();
    jstr(&mut env, &s)
}

#[no_mangle]
pub extern "system" fn Java_im_taiwan_zhuyin_Native_userForget(mut env: JNIEnv, _: JClass, word: JString, zhuyin: JString) -> jboolean {
    let (word, zhuyin) = (rstr(&mut env, &word), rstr(&mut env, &zhuyin));
    jbool(with(|i| i.user_forget(&word, &zhuyin)).unwrap_or(false))
}

#[no_mangle]
pub extern "system" fn Java_im_taiwan_zhuyin_Native_userReset(_: JNIEnv, _: JClass) -> jint {
    with(|i| i.user_reset() as jint).unwrap_or(0)
}

#[no_mangle]
pub extern "system" fn Java_im_taiwan_zhuyin_Native_setScheme(mut env: JNIEnv, _: JClass, id: JString) -> jboolean {
    let id = rstr(&mut env, &id);
    jbool(with(|i| i.set_scheme(&id)).unwrap_or(false))
}

#[no_mangle]
pub extern "system" fn Java_im_taiwan_zhuyin_Native_reloadSettings(_: JNIEnv, _: JClass) {
    with(|i| i.reload_settings());
}

#[no_mangle]
pub extern "system" fn Java_im_taiwan_zhuyin_Native_currentScheme(mut env: JNIEnv, _: JClass) -> jstring {
    let s = with(|i| i.current_scheme().to_string()).unwrap_or_else(|| crate::DEFAULT_SCHEME.to_string());
    jstr(&mut env, &s)
}

#[no_mangle]
pub extern "system" fn Java_im_taiwan_zhuyin_Native_schemes(mut env: JNIEnv, _: JClass) -> jstring {
    let s = crate::schemes();
    jstr(&mut env, &s)
}

#[no_mangle]
pub extern "system" fn Java_im_taiwan_zhuyin_Native_keyLabels(mut env: JNIEnv, _: JClass, id: JString) -> jstring {
    let id = rstr(&mut env, &id);
    let s = crate::key_labels(&id);
    jstr(&mut env, &s)
}

#[no_mangle]
pub extern "system" fn Java_im_taiwan_zhuyin_Native_drillStart(mut env: JNIEnv, _: JClass, text: JString, reading: JString) -> jstring {
    let (text, reading) = (rstr(&mut env, &text), rstr(&mut env, &reading));
    match with(|i| i.drill_start(&text, &reading)).flatten() {
        Some(s) => jstr(&mut env, &s),
        None => std::ptr::null_mut(),
    }
}

#[no_mangle]
pub extern "system" fn Java_im_taiwan_zhuyin_Native_drillPress(_: JNIEnv, _: JClass, key: jint) -> jint {
    let Some(c) = char::from_u32(key as u32) else { return 0 };
    with(|i| i.drill_press(c)).unwrap_or(0)
}

#[no_mangle]
pub extern "system" fn Java_im_taiwan_zhuyin_Native_drillExpected(_: JNIEnv, _: JClass) -> jint {
    with(|i| i.drill_expected() as jint).unwrap_or(0)
}

// ---- 同步 (crate::sync): blocking network calls, never on the main thread ----

/// "ok\t<session token>" or "<error kind>\t<message>".
#[no_mangle]
pub extern "system" fn Java_im_taiwan_zhuyin_Native_syncLogin(mut env: JNIEnv, _: JClass, base: JString, provider: JString, id_token: JString) -> jstring {
    let (base, provider, id_token) = (rstr(&mut env, &base), rstr(&mut env, &provider), rstr(&mut env, &id_token));
    let s = crate::sync::login(&base, &provider, &id_token);
    jstr(&mut env, &s)
}

#[no_mangle]
pub extern "system" fn Java_im_taiwan_zhuyin_Native_syncNewCode(mut env: JNIEnv, _: JClass) -> jstring {
    let s = crate::sync::new_code();
    jstr(&mut env, &s)
}

/// The code in display form, or null if it is mistyped.
#[no_mangle]
pub extern "system" fn Java_im_taiwan_zhuyin_Native_syncNormalizeCode(mut env: JNIEnv, _: JClass, text: JString) -> jstring {
    let text = rstr(&mut env, &text);
    match crate::sync::normalize_code(&text) {
        Some(s) => jstr(&mut env, &s),
        None => std::ptr::null_mut(),
    }
}

/// The sync plan: "ok\t<subscribed 0/1>\t<expires ms>\t<platform>\t<product id>\t<required 0/1>".
#[no_mangle]
pub extern "system" fn Java_im_taiwan_zhuyin_Native_syncMe(mut env: JNIEnv, _: JClass, base: JString, token: JString) -> jstring {
    let (base, token) = (rstr(&mut env, &base), rstr(&mut env, &token));
    let s = crate::sync::me(&base, &token);
    jstr(&mut env, &s)
}

/// Report a Play purchase for the server to verify; the plan after, like `syncMe`.
#[no_mangle]
pub extern "system" fn Java_im_taiwan_zhuyin_Native_syncReportGoogle(
    mut env: JNIEnv,
    _: JClass,
    base: JString,
    token: JString,
    product_id: JString,
    purchase_token: JString,
) -> jstring {
    let (base, token) = (rstr(&mut env, &base), rstr(&mut env, &token));
    let (product_id, purchase_token) = (rstr(&mut env, &product_id), rstr(&mut env, &purchase_token));
    let s = crate::sync::report_google(&base, &token, &product_id, &purchase_token);
    jstr(&mut env, &s)
}

/// "ok\t1" if the account already has synced data, "ok\t0" if not.
#[no_mangle]
pub extern "system" fn Java_im_taiwan_zhuyin_Native_syncHasData(mut env: JNIEnv, _: JClass, base: JString, token: JString) -> jstring {
    let (base, token) = (rstr(&mut env, &base), rstr(&mut env, &token));
    let s = crate::sync::has_data(&base, &token);
    jstr(&mut env, &s)
}

/// "ok\t<downloaded 0/1>\t<uploaded 0/1>". Syncs a copy of the user dictionary
/// (the keyboard stays usable meanwhile), then merges the result into the live
/// engine and saves user.json.
#[no_mangle]
pub extern "system" fn Java_im_taiwan_zhuyin_Native_syncNow(mut env: JNIEnv, _: JClass, base: JString, token: JString, code: JString) -> jstring {
    let (base, token, code) = (rstr(&mut env, &base), rstr(&mut env, &token), rstr(&mut env, &code));
    let s = match with(|i| i.engine.user.clone()) {
        None => "not_ready\t輸入法還沒載入".to_string(),
        Some(local) => {
            let (s, merged) = crate::sync::sync(&base, &token, &code, local);
            if let Some(m) = merged {
                with(|i| i.absorb(&m));
            }
            s
        }
    };
    jstr(&mut env, &s)
}

#[no_mangle]
pub extern "system" fn Java_im_taiwan_zhuyin_Native_syncLogout(mut env: JNIEnv, _: JClass, base: JString, token: JString) -> jstring {
    let (base, token) = (rstr(&mut env, &base), rstr(&mut env, &token));
    let s = crate::sync::logout(&base, &token);
    jstr(&mut env, &s)
}

#[no_mangle]
pub extern "system" fn Java_im_taiwan_zhuyin_Native_syncDeleteAccount(mut env: JNIEnv, _: JClass, base: JString, token: JString) -> jstring {
    let (base, token) = (rstr(&mut env, &base), rstr(&mut env, &token));
    let s = crate::sync::delete_account(&base, &token);
    jstr(&mut env, &s)
}

// ---- moving the recovery code by QR code ----

fn opt(env: &mut JNIEnv, s: Option<String>) -> jstring {
    match s {
        Some(s) => jstr(env, &s),
        None => std::ptr::null_mut(),
    }
}

/// "<state>\t<qr text>": a new device's pairing request.
#[no_mangle]
pub extern "system" fn Java_im_taiwan_zhuyin_Native_pairNew(mut env: JNIEnv, _: JClass) -> jstring {
    let s = crate::sync::pair_new();
    jstr(&mut env, &s)
}

#[no_mangle]
pub extern "system" fn Java_im_taiwan_zhuyin_Native_syncPairOpen(mut env: JNIEnv, _: JClass, base: JString, token: JString, state: JString) -> jstring {
    let (base, token, state) = (rstr(&mut env, &base), rstr(&mut env, &token), rstr(&mut env, &state));
    let s = crate::sync::pair_open(&base, &token, &state);
    jstr(&mut env, &s)
}

/// "ok\t<code>" once the other device sent it, "ok\t" while waiting.
#[no_mangle]
pub extern "system" fn Java_im_taiwan_zhuyin_Native_syncPairPoll(mut env: JNIEnv, _: JClass, base: JString, token: JString, state: JString) -> jstring {
    let (base, token, state) = (rstr(&mut env, &base), rstr(&mut env, &token), rstr(&mut env, &state));
    let s = crate::sync::pair_poll(&base, &token, &state);
    jstr(&mut env, &s)
}

/// A scanned QR code; `code` is this device's recovery code or null. "ok\tsent",
/// "ok\tcode\t<code>", or an error kind and message.
#[no_mangle]
pub extern "system" fn Java_im_taiwan_zhuyin_Native_syncScan(mut env: JNIEnv, _: JClass, base: JString, token: JString, qr: JString, code: JString) -> jstring {
    let (base, token, qr) = (rstr(&mut env, &base), rstr(&mut env, &token), rstr(&mut env, &qr));
    let code = if code.is_null() { None } else { Some(rstr(&mut env, &code)) };
    let s = crate::sync::scan(&base, &token, &qr, code.as_deref());
    jstr(&mut env, &s)
}

#[no_mangle]
pub extern "system" fn Java_im_taiwan_zhuyin_Native_codeQrText(mut env: JNIEnv, _: JClass, code: JString) -> jstring {
    let code = rstr(&mut env, &code);
    let s = crate::sync::code_qr_text(&code);
    opt(&mut env, s)
}

/// "<width>\t<'1'/'0' × width²>" or null.
#[no_mangle]
pub extern "system" fn Java_im_taiwan_zhuyin_Native_qrModules(mut env: JNIEnv, _: JClass, text: JString) -> jstring {
    let text = rstr(&mut env, &text);
    let s = crate::sync::qr_modules(&text);
    opt(&mut env, s)
}
