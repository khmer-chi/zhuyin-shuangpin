//! Android binding: the keyboard state behind the JNI calls in `jni_api`.
//!
//! `Ime` owns the engine and one typing session (an Android IME service has one
//! input at a time). It is plain Rust so it can be tested on the host.

use std::path::{Path, PathBuf};

use zsp_core::{Bigram, Dictionary, Drill, Engine, Press, Scheme, SchemeConfig, Session, UserDict};

#[cfg(target_os = "android")]
mod jni_api;
pub mod sync;

pub const DEFAULT_SCHEME: &str = "ziranma";

pub struct Ime {
    pub engine: Engine,
    pub session: Session,
    user_dir: PathBuf,
    scheme_id: String,
    /// the 練習 screen's current word
    drill: Option<Drill>,
}

/// The scheme chosen in settings.json ({"scheme": "<id>"}), if it is a known preset.
fn settings_scheme(dir: &Path) -> Option<String> {
    let text = std::fs::read_to_string(dir.join("settings.json")).ok()?;
    let v: serde_json::Value = serde_json::from_str(&text).ok()?;
    let id = v.get("scheme")?.as_str()?;
    zsp_core::preset(id).map(|_| id.to_string())
}

impl Ime {
    /// Load dict.bin / lm.bin from `resource_dir` (falling back to the small sample
    /// dictionary) and user.json / settings.json from `user_dir`.
    pub fn new(resource_dir: &Path, user_dir: &Path) -> Result<Ime, String> {
        let scheme_id = settings_scheme(user_dir).unwrap_or_else(|| DEFAULT_SCHEME.to_string());
        let cfg: SchemeConfig = zsp_core::preset(&scheme_id).ok_or("unknown scheme")?;
        let (scheme, _) = Scheme::compile(&cfg);
        let dict_path = resource_dir.join("dict.bin");
        let dict = if dict_path.exists() {
            Dictionary::open(&dict_path)?
        } else {
            Dictionary::from_tsv(zsp_core::SAMPLE_DICT_TSV)?
        };
        let user = match std::fs::read_to_string(user_dir.join("user.json")) {
            Ok(t) => UserDict::from_json(&t).map_err(|e| e.to_string())?,
            Err(_) => UserDict::default(),
        };
        let mut engine = Engine::new(scheme, dict, user);
        let lm_path = resource_dir.join("lm.bin");
        if lm_path.exists() {
            engine = engine.with_lm(Bigram::open(&lm_path)?);
        }
        Ok(Ime { engine, session: Session::new(), user_dir: user_dir.to_path_buf(), scheme_id, drill: None })
    }

    /// Write user.json (via a temp file, so a crash never leaves it half written).
    pub fn save(&self) {
        let path = self.user_dir.join("user.json");
        let tmp = self.user_dir.join("user.json.tmp");
        if std::fs::write(&tmp, self.engine.user.to_json()).is_ok() {
            let _ = std::fs::rename(tmp, path);
        }
    }

    pub fn input(&mut self, key: char) -> bool {
        self.session.input(&self.engine, key)
    }

    pub fn backspace(&mut self) -> bool {
        self.session.backspace(&self.engine)
    }

    pub fn preedit(&self) -> String {
        self.session.preedit(&self.engine)
    }

    pub fn candidates(&self, limit: usize) -> Vec<String> {
        self.session.candidates(&self.engine, limit)
    }

    /// Pick candidate `index`; Some(text) when the whole input is now committed.
    pub fn select(&mut self, index: usize) -> Option<String> {
        let r = self.session.select(&mut self.engine, index);
        self.save();
        r
    }

    pub fn commit(&mut self) -> String {
        let t = self.session.commit(&mut self.engine);
        self.save();
        t
    }

    pub fn commit_raw(&mut self) -> String {
        self.session.commit_raw()
    }

    /// The focused word inside the preedit, as (start, len) in UTF-16 units.
    pub fn focus_range(&self) -> Option<(usize, usize)> {
        self.session.focus_range(&self.engine)
    }

    pub fn move_focus(&mut self, delta: i32) -> bool {
        self.session.move_focus(&self.engine, delta)
    }

    pub fn forget(&mut self, index: usize) -> bool {
        let removed = self.session.forget(&mut self.engine, index);
        if removed {
            self.save();
        }
        removed
    }

    /// One letter per candidate: 's' sentence, 'l' learned word, 'w' other.
    pub fn candidate_kinds(&self, limit: usize) -> String {
        String::from_utf8(self.session.candidate_kinds(&self.engine, limit)).unwrap_or_default()
    }

    pub fn accepted_keys(&self, keys: &str) -> String {
        self.session.accepted_keys(&self.engine, keys)
    }

    /// Learned words as "word\tzhuyin\tcount" lines, most picked first.
    pub fn user_words(&self, limit: usize) -> String {
        let lines: Vec<String> = self
            .engine
            .user
            .entries()
            .into_iter()
            .take(limit)
            .map(|(w, syls, c)| format!("{w}\t{}\t{c}", syls.join(" ")))
            .collect();
        lines.join("\n")
    }

    pub fn user_forget(&mut self, word: &str, zhuyin: &str) -> bool {
        let syls: Vec<String> = zhuyin.split_whitespace().map(String::from).collect();
        let removed = self.engine.user.forget(word, &syls);
        if removed {
            self.save();
        }
        removed
    }

    pub fn user_reset(&mut self) -> usize {
        let n = self.engine.user.forget_all();
        self.save();
        n
    }

    /// Switch to a preset scheme and remember it in settings.json.
    pub fn set_scheme(&mut self, id: &str) -> bool {
        let Some(cfg) = zsp_core::preset(id) else { return false };
        self.session.cancel();
        self.engine.scheme = Scheme::compile(&cfg).0;
        self.scheme_id = id.to_string();
        let _ = std::fs::write(self.user_dir.join("settings.json"), serde_json::json!({ "scheme": id }).to_string());
        true
    }

    /// Pick up a scheme changed by the settings screen, which writes settings.json.
    pub fn reload_settings(&mut self) {
        if let Some(id) = settings_scheme(&self.user_dir) {
            if id != self.scheme_id {
                self.set_scheme(&id);
            }
        }
    }

    /// Start a drill word. Returns "han\tzhuyin\tcode" per character, or None if the
    /// active scheme can't type it.
    pub fn drill_start(&mut self, text: &str, reading: &str) -> Option<String> {
        self.drill = Drill::new(&self.engine.scheme, text, reading);
        let d = self.drill.as_ref()?;
        Some(d.syllables.iter().map(|s| format!("{}\t{}\t{}", s.han, s.zhuyin, s.codes[0])).collect::<Vec<_>>().join("\n"))
    }

    /// 0 ignored, 1 right, 2 character done, 3 word done; a wrong key returns minus the
    /// wanted key's code point.
    pub fn drill_press(&mut self, key: char) -> i32 {
        let Some(d) = self.drill.as_mut() else { return 0 };
        match d.press(&self.engine.scheme, key) {
            Press::Ignored => 0,
            Press::Right => 1,
            Press::CharDone => 2,
            Press::WordDone => 3,
            Press::Wrong(want) => -(want as i32),
        }
    }

    /// The next key to press (0 if none).
    pub fn drill_expected(&self) -> u32 {
        self.drill.as_ref().and_then(|d| d.expected()).map(|c| c as u32).unwrap_or(0)
    }

    pub fn current_scheme(&self) -> &str {
        &self.scheme_id
    }
}

/// "id\tname" per line for the built-in schemes.
pub fn schemes() -> String {
    zsp_core::PRESETS
        .iter()
        .filter_map(|(id, _)| zsp_core::preset(id).map(|c| format!("{id}\t{}", c.name)))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Zhuyin labels per key for drawing the keyboard: "key\tinitials\tfinals\tzero" per
/// line, labels separated by spaces (e.g. finals "ㄧㄚ ㄨㄚ"); zero = the first symbols of
/// syllables without an initial that start on this key (自然碼 w → ㄨ). Only keys that
/// carry something.
pub fn key_labels(id: &str) -> String {
    let Some(cfg) = zsp_core::preset(id) else { return String::new() };
    let mut keys: Vec<String> = cfg.init.values().chain(cfg.fin.values()).cloned().collect();
    keys.sort();
    keys.dedup();
    let pick = |m: &std::collections::HashMap<String, String>, k: &str| {
        let mut v: Vec<&str> =
            m.iter().filter(|(z, key)| key.as_str() == k && !z.is_empty()).map(|(z, _)| z.as_str()).collect();
        v.sort_by_key(|z| (z.chars().count(), z.to_string()));
        v.join(" ")
    };
    let marks = ["", "ˉ", "ˊ", "ˇ", "ˋ", "˙"];
    let tone = |k: &str| -> String {
        cfg.tone.iter().filter(|(_, key)| key.as_str() == k).filter_map(|(t, _)| t.parse::<usize>().ok()).map(|t| marks[t.min(5)]).collect()
    };
    // On 注音 layouts (symbols on the digits) the tone keys 3 4 6 7 are labelled with
    // their marks. Other schemes keep tones off the drawn keyboard (it has a tone row).
    let digit_layout = keys.iter().any(|k| k.chars().all(|c| c.is_ascii_digit()));
    for t in cfg.tone.values() {
        if digit_layout && t != " " && !keys.contains(t) {
            keys.push(t.clone());
        }
    }
    keys.sort();
    keys.iter()
        .filter(|k| k.as_str() != " ")
        .map(|k| {
            let fin = pick(&cfg.fin, k);
            let fin = if fin.is_empty() { tone(k) } else { fin };
            let zero = if digit_layout { String::new() } else { pick(&cfg.zero, k) };
            format!("{k}\t{}\t{fin}\t{zero}", pick(&cfg.init, k))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drill_round_trip() {
        let dir = tmp();
        let mut ime = Ime::new(&dir, &dir).unwrap();
        assert_eq!(ime.drill_start("中", "ㄓㄨㄥ").unwrap(), "中\tㄓㄨㄥ\tvs");
        assert_eq!(ime.drill_expected(), 'v' as u32);
        assert_eq!(ime.drill_press('x'), -('v' as i32));
        assert_eq!(ime.drill_press('v'), 1);
        assert_eq!(ime.drill_press('s'), 3);
    }

    #[test]
    fn key_labels_mark_zhuyin_tone_keys_only() {
        let z = key_labels("zhuyin");
        assert!(z.lines().any(|l| l == "1\tㄅ\t\t"), "{z}");
        assert!(z.lines().any(|l| l == "6\t\tˊ\t"), "{z}");
        assert!(!key_labels("ziranma").lines().any(|l| l.starts_with(|c: char| c.is_ascii_digit())));
    }

    fn tmp() -> PathBuf {
        let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let d = std::env::temp_dir().join(format!("zsp-android-test-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn types_and_commits_with_sample_dict() {
        let dir = tmp();
        let mut ime = Ime::new(&dir, &dir).unwrap();
        for k in "vswf".chars() {
            assert!(ime.input(k));
        }
        assert_eq!(ime.preedit(), "ㄓㄨㄥ ㄨㄣ");
        assert_eq!(ime.commit(), "中文");
        assert!(dir.join("user.json").exists());
    }

    #[test]
    fn scheme_choice_persists() {
        let dir = tmp();
        let mut ime = Ime::new(&dir, &dir).unwrap();
        assert_eq!(ime.current_scheme(), "ziranma");
        assert!(ime.set_scheme("xiaohe"));
        assert!(!ime.set_scheme("nope"));
        let again = Ime::new(&dir, &dir).unwrap();
        assert_eq!(again.current_scheme(), "xiaohe");
    }

    #[test]
    fn labels_cover_keys() {
        let l = key_labels("ziranma");
        let v = l.lines().find(|x| x.starts_with("v\t")).unwrap();
        assert!(v.contains("ㄓ"), "{v}");
        let w = l.lines().find(|x| x.starts_with("w\t")).unwrap();
        assert!(w.ends_with("\tㄨ"), "w starts syllables without an initial: {w}");
        assert!(schemes().lines().count() >= 4);
    }
}
