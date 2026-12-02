//! System dictionary: word → Zhuyin syllables → frequency.
//!
//! Text format (one entry per line, tab separated):
//! `詞<TAB>ㄓㄨㄥ ㄨㄣˊ<TAB>頻率`. Lines starting with `#` are comments.

use std::collections::HashMap;

#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub word: String,
    /// tone per syllable, 1..=5 (5 = 輕聲)
    pub tones: Vec<u8>,
    pub freq: u32,
}

#[derive(Debug, Default)]
pub struct Dictionary {
    map: HashMap<Vec<String>, Vec<Entry>>,
    total: u64,
    max_len: usize,
}

/// Split "˙ㄉㄜ" / "ㄨㄣˊ" into ("ㄉㄜ", 5) / ("ㄨㄣ", 2).
pub fn split_tone(token: &str) -> (String, u8) {
    let mut tone = 1;
    let mut bare = String::new();
    for c in token.chars() {
        match c {
            'ˊ' => tone = 2,
            'ˇ' => tone = 3,
            'ˋ' => tone = 4,
            '˙' => tone = 5,
            'ˉ' => tone = 1,
            _ => bare.push(c),
        }
    }
    (bare, tone)
}

impl Dictionary {
    pub fn from_tsv(text: &str) -> Result<Self, String> {
        let mut d = Dictionary::default();
        for (n, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let cols: Vec<&str> = line.split('\t').collect();
            let [word, reading, freq] = cols[..] else {
                return Err(format!("第 {} 行應該有 3 欄（詞、注音、頻率）", n + 1));
            };
            let freq: u32 = freq.trim().parse().map_err(|_| format!("第 {} 行的頻率不是數字", n + 1))?;
            let (syls, tones): (Vec<String>, Vec<u8>) = reading.split_whitespace().map(split_tone).unzip();
            if syls.len() != word.chars().count() {
                return Err(format!("第 {} 行「{}」字數和注音數不一樣", n + 1, word));
            }
            d.insert(word, syls, tones, freq);
        }
        Ok(d)
    }

    pub fn insert(&mut self, word: &str, syls: Vec<String>, tones: Vec<u8>, freq: u32) {
        self.total += freq as u64;
        self.max_len = self.max_len.max(syls.len());
        self.map.entry(syls).or_default().push(Entry { word: word.to_string(), tones, freq });
    }

    pub fn lookup(&self, syls: &[String]) -> &[Entry] {
        self.map.get(syls).map(Vec::as_slice).unwrap_or(&[])
    }

    pub fn total(&self) -> u64 {
        self.total.max(1)
    }

    pub fn max_len(&self) -> usize {
        self.max_len
    }

    pub fn len(&self) -> usize {
        self.map.values().map(Vec::len).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_tones() {
        assert_eq!(split_tone("ㄨㄣˊ"), ("ㄨㄣ".into(), 2));
        assert_eq!(split_tone("˙ㄉㄜ"), ("ㄉㄜ".into(), 5));
        assert_eq!(split_tone("ㄓㄨㄥ"), ("ㄓㄨㄥ".into(), 1));
    }

    #[test]
    fn rejects_mismatched_length() {
        assert!(Dictionary::from_tsv("中文\tㄓㄨㄥ\t1").is_err());
    }
}
