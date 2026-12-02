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
