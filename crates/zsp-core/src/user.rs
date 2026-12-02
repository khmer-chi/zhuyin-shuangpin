//! User dictionary: words the user picked, with how often. This is the data that
//! will later be synced (encrypted) between devices.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct UserEntry {
    pub word: String,
    pub syllables: Vec<String>,
    pub count: u32,
}

#[derive(Debug, Default)]
pub struct UserDict {
    map: HashMap<Vec<String>, HashMap<String, u32>>,
    max_len: usize,
}

impl UserDict {
    pub fn from_json(text: &str) -> Result<Self, serde_json::Error> {
        if text.trim().is_empty() {
            return Ok(UserDict::default());
        }
        let entries: Vec<UserEntry> = serde_json::from_str(text)?;
        let mut u = UserDict::default();
        for e in entries {
            u.max_len = u.max_len.max(e.syllables.len());
            *u.map.entry(e.syllables).or_default().entry(e.word).or_default() += e.count;
        }
        Ok(u)
    }

    pub fn to_json(&self) -> String {
        let mut entries: Vec<UserEntry> = self
            .map
            .iter()
            .flat_map(|(syls, words)| {
                words.iter().map(|(w, c)| UserEntry { word: w.clone(), syllables: syls.clone(), count: *c })
            })
            .collect();
        entries.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.word.cmp(&b.word)));
        serde_json::to_string_pretty(&entries).expect("user dict serializes")
    }

    pub fn learn(&mut self, word: &str, syls: &[String]) {
        self.max_len = self.max_len.max(syls.len());
        *self.map.entry(syls.to_vec()).or_default().entry(word.to_string()).or_default() += 1;
    }

    /// Undo one `learn` (the count goes down by one; gone at zero).
    pub fn unlearn(&mut self, word: &str, syls: &[String]) {
        let Some(words) = self.map.get_mut(syls) else { return };
        if let Some(c) = words.get_mut(word) {
            *c -= 1;
            if *c == 0 {
                words.remove(word);
            }
        }
        if words.is_empty() {
            self.map.remove(syls);
        }
    }

    pub fn forget(&mut self, word: &str, syls: &[String]) -> bool {
        let Some(words) = self.map.get_mut(syls) else { return false };
        let removed = words.remove(word).is_some();
        if words.is_empty() {
            self.map.remove(syls);
        }
        removed
    }

    pub fn count(&self, word: &str, syls: &[String]) -> u32 {
        self.map.get(syls).and_then(|w| w.get(word)).copied().unwrap_or(0)
    }

    pub fn words(&self, syls: &[String]) -> impl Iterator<Item = (&str, u32)> {
        self.map.get(syls).into_iter().flat_map(|w| w.iter().map(|(k, v)| (k.as_str(), *v)))
    }

    pub fn max_len(&self) -> usize {
        self.max_len
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_json() {
        let mut u = UserDict::default();
        let s = vec!["ㄓㄨㄥ".to_string()];
        u.learn("鐘", &s);
        u.learn("鐘", &s);
        let back = UserDict::from_json(&u.to_json()).unwrap();
        assert_eq!(back.count("鐘", &s), 2);
    }
}
