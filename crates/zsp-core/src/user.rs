//! User dictionary: words the user picked, with how often. This is the data that
//! is synced (encrypted) between devices.
//!
//! Each word keeps one counter per device and, once forgotten, the counters it had
//! when it was forgotten. The visible count is what each device learned since then.
//! Merging takes the larger of each counter, so merging is order-free and repeatable,
//! and a word forgotten on one device does not come back from another device's
//! older copy (only new picks bring it back).

use std::collections::hash_map::RandomState;
use std::collections::{BTreeMap, HashMap};
use std::hash::{BuildHasher, Hasher};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};

/// Per-device counters.
type Counts = BTreeMap<String, u32>;

#[derive(Debug, Clone, Default, PartialEq)]
struct Entry {
    counts: Counts,
    /// counters at the time the word was forgotten
    forgot: Counts,
}

impl Entry {
    fn count(&self) -> u32 {
        self.counts.iter().map(|(d, &c)| c.saturating_sub(self.forgot.get(d).copied().unwrap_or(0))).sum()
    }

    fn merge(&mut self, other: &Entry) {
        for (map, theirs) in [(&mut self.counts, &other.counts), (&mut self.forgot, &other.forgot)] {
            for (d, &c) in theirs {
                let mine = map.entry(d.clone()).or_default();
                *mine = (*mine).max(c);
            }
        }
    }
}

/// One word as stored in user.json.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct UserEntry {
    pub word: String,
    pub syllables: Vec<String>,
    /// visible count (all a file had before devices were tracked)
    pub count: u32,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub devices: Counts,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub forgot: Counts,
}

#[derive(Serialize, Deserialize)]
struct File {
    device: String,
    words: Vec<UserEntry>,
}

#[derive(Debug, Clone)]
pub struct UserDict {
    /// this device's name in the counters
    device: String,
    map: HashMap<Vec<String>, HashMap<String, Entry>>,
    max_len: usize,
    /// changes on every edit (unique across all dictionaries), so cached conversions
    /// can tell they are stale
    generation: u64,
}

static GENERATION: AtomicU64 = AtomicU64::new(1);

fn next_generation() -> u64 {
    GENERATION.fetch_add(1, Ordering::Relaxed)
}

impl Default for UserDict {
    fn default() -> Self {
        UserDict { device: new_device_id(), map: HashMap::new(), max_len: 0, generation: next_generation() }
    }
}

/// A random id for a new install (std's hasher seeds come from the OS).
fn new_device_id() -> String {
    let mut h = RandomState::new().build_hasher();
    h.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0));
    let a = h.finish();
    let b = RandomState::new().build_hasher().finish();
    format!("{a:016x}{b:016x}")
}

impl UserDict {
    /// Read user.json: `{"device": .., "words": [..]}`, or the older plain list of words.
    pub fn from_json(text: &str) -> Result<Self, serde_json::Error> {
        let mut u = UserDict::default();
        if text.trim().is_empty() {
            return Ok(u);
        }
        let entries = if text.trim_start().starts_with('[') {
            serde_json::from_str::<Vec<UserEntry>>(text)?
        } else {
            let f: File = serde_json::from_str(text)?;
            u.device = f.device;
            f.words
        };
        for e in entries {
            let mut entry = Entry { counts: e.devices, forgot: e.forgot };
            if entry.counts.is_empty() && e.count > 0 {
                // an old file: everything in it was learned on this device
                entry.counts.insert(u.device.clone(), e.count);
            }
            u.insert(e.syllables, e.word, entry);
        }
        Ok(u)
    }

    pub fn to_json(&self) -> String {
        let mut words: Vec<UserEntry> = self
            .map
            .iter()
            .flat_map(|(syls, words)| {
                words.iter().map(|(w, e)| UserEntry {
                    word: w.clone(),
                    syllables: syls.clone(),
                    count: e.count(),
                    devices: e.counts.clone(),
                    forgot: e.forgot.clone(),
                })
            })
            .collect();
        words.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.word.cmp(&b.word)).then_with(|| a.syllables.cmp(&b.syllables)));
        serde_json::to_string_pretty(&File { device: self.device.clone(), words }).expect("user dict serializes")
    }

    fn insert(&mut self, syls: Vec<String>, word: String, entry: Entry) {
        self.generation = next_generation();
        self.max_len = self.max_len.max(syls.len());
        self.map.entry(syls).or_default().entry(word).or_default().merge(&entry);
    }

    /// This device's id in the counters.
    pub fn device(&self) -> &str {
        &self.device
    }

    /// Changes whenever the dictionary does.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn learn(&mut self, word: &str, syls: &[String]) {
        self.generation = next_generation();
        self.max_len = self.max_len.max(syls.len());
        let e = self.map.entry(syls.to_vec()).or_default().entry(word.to_string()).or_default();
        *e.counts.entry(self.device.clone()).or_default() += 1;
    }

    /// Forget a learned word. The entry stays (with its counters) so syncing
    /// doesn't bring it back. True if it was visible.
    pub fn forget(&mut self, word: &str, syls: &[String]) -> bool {
        let Some(e) = self.map.get_mut(syls).and_then(|w| w.get_mut(word)) else { return false };
        let was = e.count() > 0;
        e.forgot = e.counts.clone();
        self.generation = next_generation();
        was
    }

    pub fn count(&self, word: &str, syls: &[String]) -> u32 {
        self.map.get(syls).and_then(|w| w.get(word)).map(Entry::count).unwrap_or(0)
    }

    /// Learned words for these syllables (forgotten ones left out).
    pub fn words(&self, syls: &[String]) -> impl Iterator<Item = (&str, u32)> {
        self.map
            .get(syls)
            .into_iter()
            .flat_map(|w| w.iter().map(|(k, e)| (k.as_str(), e.count())).filter(|&(_, c)| c > 0))
    }

    /// Every learned word still visible: (word, syllables, times picked), most picked first.
    pub fn entries(&self) -> Vec<(String, Vec<String>, u32)> {
        let mut out: Vec<(String, Vec<String>, u32)> = self
            .map
            .iter()
            .flat_map(|(syls, words)| {
                words.iter().map(|(w, e)| (w.clone(), syls.clone(), e.count())).filter(|e| e.2 > 0)
            })
            .collect();
        out.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| a.0.cmp(&b.0)).then_with(|| a.1.cmp(&b.1)));
        out
    }

    /// Forget every learned word (kept as forgotten, so syncing doesn't bring them back).
    /// Returns how many were visible.
    pub fn forget_all(&mut self) -> usize {
        let mut n = 0;
        for words in self.map.values_mut() {
            for e in words.values_mut() {
                if e.count() > 0 {
                    n += 1;
                }
                e.forgot = e.counts.clone();
            }
        }
        self.generation = next_generation();
        n
    }

    pub fn max_len(&self) -> usize {
        self.max_len
    }

    /// True if merging `other` in would change nothing.
    pub fn covers(&self, other: &UserDict) -> bool {
        other.map.iter().all(|(syls, words)| {
            words.iter().all(|(word, e)| {
                let mine = self.map.get(syls).and_then(|w| w.get(word));
                let le = |theirs: &Counts, f: fn(&Entry) -> &Counts| {
                    theirs.iter().all(|(d, &c)| mine.and_then(|m| f(m).get(d)).copied().unwrap_or(0) >= c)
                };
                le(&e.counts, |m| &m.counts) && le(&e.forgot, |m| &m.forgot)
            })
        })
    }

    /// Take in another device's copy. Order-free and repeatable.
    pub fn merge(&mut self, other: &UserDict) {
        for (syls, words) in &other.map {
            for (word, e) in words {
                self.insert(syls.clone(), word.clone(), e.clone());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(z: &str) -> Vec<String> {
        vec![z.to_string()]
    }

    #[test]
    fn round_trips_json() {
        let mut u = UserDict::default();
        u.learn("鐘", &s("ㄓㄨㄥ"));
        u.learn("鐘", &s("ㄓㄨㄥ"));
        let back = UserDict::from_json(&u.to_json()).unwrap();
        assert_eq!(back.count("鐘", &s("ㄓㄨㄥ")), 2);
        assert_eq!(back.device(), u.device());
    }

    #[test]
    fn reads_the_old_list_format() {
        let old = r#"[{"word":"鐘","syllables":["ㄓㄨㄥ"],"count":3}]"#;
        let mut u = UserDict::from_json(old).unwrap();
        assert_eq!(u.count("鐘", &s("ㄓㄨㄥ")), 3);
        u.learn("鐘", &s("ㄓㄨㄥ"));
        assert_eq!(UserDict::from_json(&u.to_json()).unwrap().count("鐘", &s("ㄓㄨㄥ")), 4);
    }

    #[test]
    fn merge_adds_up_devices_and_is_repeatable() {
        let (mut a, mut b) = (UserDict::default(), UserDict::default());
        a.learn("鐘", &s("ㄓㄨㄥ"));
        b.learn("鐘", &s("ㄓㄨㄥ"));
        b.learn("鐘", &s("ㄓㄨㄥ"));
        a.merge(&b);
        a.merge(&b); // syncing twice changes nothing
        b.merge(&a);
        assert!(a.covers(&b) && b.covers(&a));
        b.learn("鐘", &s("ㄓㄨㄥ"));
        assert!(!a.covers(&b) && b.covers(&a));
        a.merge(&b);
        assert_eq!(a.count("鐘", &s("ㄓㄨㄥ")), 4);
    }

    #[test]
    fn forgotten_words_stay_forgotten_after_sync() {
        let (mut a, mut b) = (UserDict::default(), UserDict::default());
        a.learn("美", &s("ㄇㄟˇ"));
        b.merge(&a);
        assert!(b.forget("美", &s("ㄇㄟˇ")));
        assert_eq!(b.words(&s("ㄇㄟˇ")).count(), 0);
        b.merge(&a); // a's old copy must not bring it back
        a.merge(&b);
        assert_eq!(a.count("美", &s("ㄇㄟˇ")), 0);
        assert_eq!(b.count("美", &s("ㄇㄟˇ")), 0);
        // picking it again later does
        a.learn("美", &s("ㄇㄟˇ"));
        b.merge(&a);
        assert_eq!(b.count("美", &s("ㄇㄟˇ")), 1);
    }
}
