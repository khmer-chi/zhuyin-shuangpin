//! Engine data and settings on disk (platform independent, unit tested).
//!
//! * dictionary / language model (read only): `dict.bin`, `lm.bin` in the first of
//!   the data directories that has them (next to the DLL, or its `data\` folder)
//! * per-user (`%APPDATA%\ZhuyinShuangpin`): `settings.json` (`{"scheme": "ziranma"}`)
//!   and `user.json` (learned words)

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use zsp_core::{Bigram, Dictionary, Engine, Scheme, UserDict};

/// Key scheme ids with their menu names.
pub const SCHEMES: &[(&str, &str)] =
    &[("ziranma", "自然碼"), ("xiaohe", "小鶴"), ("mspy", "微軟雙拼"), ("daqian", "大千式注音雙拼"), ("zhuyin", "注音（大千）")];

pub struct Store {
    pub engine: Engine,
    pub scheme_id: String,
    /// 數字鍵打聲調 (settings.json "digits": "tone")
    pub tone_digits: bool,
    /// 成對括號 (settings.json "pairs"), on unless turned off
    pub pairs: bool,
    user_dir: PathBuf,
    user_mtime: Option<SystemTime>,
    settings_mtime: Option<SystemTime>,
}

fn mtime(p: &Path) -> Option<SystemTime> {
    std::fs::metadata(p).and_then(|m| m.modified()).ok()
}

fn read_scheme_id(user_dir: &Path) -> String {
    std::fs::read_to_string(user_dir.join("settings.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .and_then(|v| v.get("scheme")?.as_str().map(str::to_string))
        .filter(|id| zsp_core::preset(id).is_some())
        .unwrap_or_else(|| "ziranma".into())
}

fn read_tone_digits(user_dir: &Path) -> bool {
    std::fs::read_to_string(user_dir.join("settings.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .and_then(|v| v.get("digits")?.as_str().map(|d| d == "tone"))
        .unwrap_or(false)
}

fn read_pairs(user_dir: &Path) -> bool {
    std::fs::read_to_string(user_dir.join("settings.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .and_then(|v| v.get("pairs")?.as_bool())
        .unwrap_or(true)
}

fn compile(id: &str) -> Scheme {
    Scheme::compile(&zsp_core::preset(id).or_else(|| zsp_core::preset("ziranma")).expect("built-in scheme")).0
}

fn read_user(path: &Path) -> UserDict {
    std::fs::read_to_string(path).ok().and_then(|t| UserDict::from_json(&t).ok()).unwrap_or_default()
}

impl Store {
    /// Load the dictionary from the first of `data_dirs` that has `dict.bin` (the
    /// small built-in sample otherwise) and the user's files from `user_dir`.
    pub fn load(data_dirs: &[PathBuf], user_dir: PathBuf) -> Result<Store, String> {
        let data = data_dirs.iter().find(|d| d.join("dict.bin").exists());
        let dict = match data {
            Some(d) => Dictionary::open(&d.join("dict.bin"))?,
            None => Dictionary::from_tsv(zsp_core::SAMPLE_DICT_TSV)?,
        };
        let scheme_id = read_scheme_id(&user_dir);
        let user_path = user_dir.join("user.json");
        let mut engine = Engine::new(compile(&scheme_id), dict, read_user(&user_path));
        if let Some(lm) = data.map(|d| d.join("lm.bin")).filter(|p| p.exists()) {
            engine = engine.with_lm(Bigram::open(&lm)?);
        }
        Ok(Store {
            engine,
            scheme_id,
            tone_digits: read_tone_digits(&user_dir),
            pairs: read_pairs(&user_dir),
            user_mtime: mtime(&user_path),
            settings_mtime: mtime(&user_dir.join("settings.json")),
            user_dir,
        })
    }

    /// Pick up changes another process (another app with the input method) wrote.
    pub fn refresh(&mut self) {
        let settings = self.user_dir.join("settings.json");
        if mtime(&settings) != self.settings_mtime {
            self.settings_mtime = mtime(&settings);
            self.tone_digits = read_tone_digits(&self.user_dir);
            self.pairs = read_pairs(&self.user_dir);
            let id = read_scheme_id(&self.user_dir);
            if id != self.scheme_id {
                self.engine.scheme = compile(&id);
                self.scheme_id = id;
            }
        }
        let user = self.user_dir.join("user.json");
        if mtime(&user) != self.user_mtime {
            self.user_mtime = mtime(&user);
            self.engine.user = read_user(&user);
        }
    }

    /// Switch the key scheme and remember it. False for an unknown id.
    pub fn set_scheme(&mut self, id: &str) -> bool {
        if zsp_core::preset(id).is_none() {
            return false;
        }
        self.engine.scheme = compile(id);
        self.scheme_id = id.to_string();
        self.save_settings();
        true
    }

    /// 數字鍵打聲調 on or off; remembered.
    pub fn set_tone_digits(&mut self, on: bool) {
        self.tone_digits = on;
        self.save_settings();
    }

    /// 成對括號 on or off; remembered.
    pub fn set_pairs(&mut self, on: bool) {
        self.pairs = on;
        self.save_settings();
    }

    fn save_settings(&mut self) {
        let path = self.user_dir.join("settings.json");
        let json = serde_json::json!({
            "scheme": self.scheme_id,
            "digits": if self.tone_digits { "tone" } else { "select" },
            "pairs": self.pairs,
        });
        if self.write(&path, &json.to_string()) {
            self.settings_mtime = mtime(&path);
        }
    }

    /// Save the learned words.
    pub fn save_user(&mut self) {
        let path = self.user_dir.join("user.json");
        if self.write(&path, &self.engine.user.to_json()) {
            self.user_mtime = mtime(&path);
        }
    }

    /// Merge synced words into the live dictionary and save. True if anything changed.
    pub fn absorb(&mut self, synced: &UserDict) -> bool {
        if self.engine.user.covers(synced) {
            return false;
        }
        self.engine.user.merge(synced);
        self.save_user();
        true
    }

    pub fn user_dir(&self) -> &Path {
        &self.user_dir
    }

    fn write(&self, path: &Path, text: &str) -> bool {
        // write then rename so another process never reads half a file
        let tmp = path.with_extension("tmp");
        std::fs::create_dir_all(&self.user_dir).is_ok()
            && std::fs::write(&tmp, text).is_ok()
            && std::fs::rename(&tmp, path).is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("zsp-windows-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn loads_defaults_and_persists_settings() {
        let dir = temp_dir("store");
        let mut s = Store::load(&[dir.join("nothing")], dir.clone()).unwrap();
        assert_eq!(s.scheme_id, "ziranma");
        assert!(!s.set_scheme("nope"));
        assert!(s.set_scheme("xiaohe"));
        s.save_user();
        let again = Store::load(&[], dir.clone()).unwrap();
        assert_eq!(again.scheme_id, "xiaohe");
        assert!(!again.tone_digits);
        s.set_tone_digits(true);
        let again = Store::load(&[], dir.clone()).unwrap();
        assert_eq!((again.scheme_id.as_str(), again.tone_digits), ("xiaohe", true));
        assert!(again.pairs); // on by default
        s.set_pairs(false);
        let again = Store::load(&[], dir.clone()).unwrap();
        assert_eq!((again.tone_digits, again.pairs), (true, false));
        assert!(dir.join("user.json").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn refresh_sees_other_process() {
        let dir = temp_dir("refresh");
        let mut a = Store::load(&[], dir.clone()).unwrap();
        let mut b = Store::load(&[], dir.clone()).unwrap();
        b.set_pairs(false);
        b.set_scheme("mspy");
        a.refresh();
        assert!(!a.pairs);
        assert_eq!(a.scheme_id, "mspy");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn every_menu_scheme_exists() {
        for (id, _) in SCHEMES {
            assert!(zsp_core::preset(id).is_some(), "{id}");
        }
        assert_eq!(SCHEMES.len(), zsp_core::PRESETS.len());
    }
}
