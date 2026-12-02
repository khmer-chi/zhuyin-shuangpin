//! Word bigram language model, read from ARPA text (log10 probabilities).
//!
//! Developed against libchewing's CC BY 4.0 model trained on CC-100
//! (codeberg.org/chewing/libchewing-data, dict/chewing_v4/static_lm.arpa).
//!
//! In memory (and on disk as `lm.bin`) it is one compact byte block that can be
//! memory-mapped:
//!
//! ```text
//! header   "ZSPL" version u32 (2), n_words u32, n_bigrams u32
//! words    string table (sorted; a word's id is its index)
//! offsets  (n_words + 1) × u32: the bigrams after word i are records offsets[i]..offsets[i+1]
//! records  n_bigrams × (word id u32, log10 p × 1000 as i16), sorted by (prev, word)
//! ```
//!
//! Version 1 files (records of prev u32, word u32, i16; no offsets) are still read.

use crate::blob::{u32_at, Blob, StrTable};

const MAGIC: &[u8; 4] = b"ZSPL";
const VERSION: u32 = 2;
const HEADER: usize = 16;

pub struct Bigram {
    blob: Blob,
    words: StrTable,
    n_words: usize,
    /// v2: start of the offsets table; None for v1
    offsets: Option<usize>,
    records: usize,
    /// record size and where the word id / log prob sit in a record
    rec: usize,
    word_at: usize,
    lp_at: usize,
    n: usize,
}

impl Bigram {
    pub fn from_arpa(text: &str) -> Result<Self, String> {
        let mut unigrams: Vec<&str> = Vec::new();
        let mut pairs: Vec<(&str, &str, f32)> = Vec::new();
        let mut section = 0;
        for (n, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            match line {
                "\\1-grams:" => section = 1,
                "\\2-grams:" => section = 2,
                "\\end\\" => break,
                _ if line.starts_with('\\') || line.starts_with("ngram ") => {}
                _ => {
                    let mut cols = line.split_whitespace();
                    let p: f32 = cols
                        .next()
                        .and_then(|p| p.parse().ok())
                        .ok_or_else(|| format!("第 {} 行機率格式錯誤", n + 1))?;
                    match section {
                        1 => unigrams.extend(cols.next()),
                        2 => {
                            if let (Some(a), Some(b)) = (cols.next(), cols.next()) {
                                pairs.push((a, b, p));
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        if pairs.is_empty() {
            return Err("ARPA 檔裡沒有 2-grams".into());
        }
        unigrams.sort_unstable();
        unigrams.dedup();
        let id = |w: &str| unigrams.binary_search(&w).ok().map(|i| i as u32);
        let mut recs: Vec<(u32, u32, i16)> = pairs
            .iter()
            .filter_map(|(a, b, p)| Some((id(a)?, id(b)?, (p * 1000.0).round().clamp(-32768.0, 0.0) as i16)))
            .collect();
        recs.sort_unstable_by_key(|r| (r.0, r.1));
        recs.dedup_by_key(|r| (r.0, r.1));
        let mut out = Vec::new();
        out.extend(MAGIC);
        out.extend(VERSION.to_le_bytes());
        out.extend((unigrams.len() as u32).to_le_bytes());
        out.extend((recs.len() as u32).to_le_bytes());
        StrTable::write(&mut out, &unigrams);
        let mut at = 0usize;
        for w in 0..=unigrams.len() as u32 {
            while at < recs.len() && recs[at].0 < w {
                at += 1;
            }
            out.extend((at as u32).to_le_bytes());
        }
        for (_, b, p) in recs {
            out.extend(b.to_le_bytes());
            out.extend(p.to_le_bytes());
        }
        Self::from_blob(Blob::Owned(out))
    }

    /// Open an `lm.bin` written by `bytes()`, memory-mapped.
    pub fn open(path: &std::path::Path) -> Result<Self, String> {
        Self::from_blob(Blob::map(path).map_err(|e| format!("{}：{e}", path.display()))?)
    }

    pub fn from_bytes(bytes: Vec<u8>) -> Result<Self, String> {
        Self::from_blob(Blob::Owned(bytes))
    }

    fn from_blob(blob: Blob) -> Result<Self, String> {
        let b = &blob[..];
        let version = if b.len() >= HEADER && &b[..4] == MAGIC { u32_at(b, 4) } else { 0 };
        if version != 1 && version != 2 {
            return Err("不是這個版本的語言模型檔".into());
        }
        let (n_words, n) = (u32_at(b, 8) as usize, u32_at(b, 12) as usize);
        let (words, end) = StrTable::read(b, HEADER, n_words)?;
        let lm = if version == 2 {
            let records = end + (n_words + 1) * 4;
            Bigram { words, n_words, offsets: Some(end), records, rec: 6, word_at: 0, lp_at: 4, n, blob }
        } else {
            Bigram { words, n_words, offsets: None, records: end, rec: 10, word_at: 4, lp_at: 8, n, blob }
        };
        if lm.records + n * lm.rec > lm.blob.len() {
            return Err("語言模型檔太短".into());
        }
        Ok(lm)
    }

    /// The compact bytes (what `lm.bin` holds).
    pub fn bytes(&self) -> &[u8] {
        &self.blob
    }

    /// The word's id in the model (look it up once, then use `prob_id`).
    pub fn id(&self, word: &str) -> Option<u32> {
        self.words.find(&self.blob[..], word)
    }

    /// P(word | prev), or None when the pair is not in the model.
    pub fn prob(&self, prev: &str, word: &str) -> Option<f64> {
        self.prob_id(self.id(prev)?, self.id(word)?)
    }

    /// Records for `prev` (all its bigrams), to look up many words after one prev.
    pub fn follows(&self, prev: u32) -> std::ops::Range<usize> {
        let b = &self.blob[..];
        if prev as usize >= self.n_words {
            return 0..0;
        }
        if let Some(off) = self.offsets {
            let at = off + prev as usize * 4;
            return u32_at(b, at) as usize..u32_at(b, at + 4) as usize;
        }
        // v1: records carry prev; binary search for its run
        let first = |key: u32| {
            let (mut lo, mut hi) = (0, self.n);
            while lo < hi {
                let mid = (lo + hi) / 2;
                if u32_at(b, self.records + mid * self.rec) < key { lo = mid + 1 } else { hi = mid }
            }
            lo
        };
        first(prev)..first(prev + 1)
    }

    /// P(word | prev) within `follows(prev)`.
    pub fn prob_in(&self, range: &std::ops::Range<usize>, word: u32) -> Option<f64> {
        let b = &self.blob[..];
        let (mut lo, mut hi) = (range.start, range.end);
        while lo < hi {
            let mid = (lo + hi) / 2;
            let at = self.records + mid * self.rec;
            match u32_at(b, at + self.word_at).cmp(&word) {
                std::cmp::Ordering::Less => lo = mid + 1,
                std::cmp::Ordering::Greater => hi = mid,
                std::cmp::Ordering::Equal => {
                    let lp = i16::from_le_bytes([b[at + self.lp_at], b[at + self.lp_at + 1]]);
                    return Some(10f64.powf(lp as f64 / 1000.0));
                }
            }
        }
        None
    }

    /// P(word | prev) by ids.
    pub fn prob_id(&self, prev: u32, word: u32) -> Option<f64> {
        self.prob_in(&self.follows(prev), word)
    }

    pub fn len(&self) -> usize {
        self.n
    }

    pub fn is_empty(&self) -> bool {
        self.n == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Old v1 bytes for the same model, built by hand.
    fn v1(words: &[&str], recs: &[(u32, u32, i16)]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend(MAGIC);
        out.extend(1u32.to_le_bytes());
        out.extend((words.len() as u32).to_le_bytes());
        out.extend((recs.len() as u32).to_le_bytes());
        StrTable::write(&mut out, words);
        for (a, b, p) in recs {
            out.extend(a.to_le_bytes());
            out.extend(b.to_le_bytes());
            out.extend(p.to_le_bytes());
        }
        out
    }

    #[test]
    fn reads_version_1() {
        // words sorted: 再 需要 (by bytes)
        let lm = Bigram::from_bytes(v1(&["再", "需要"], &[(1, 0, -500)])).unwrap();
        assert!((lm.prob("需要", "再").unwrap() - 10f64.powf(-0.5)).abs() < 1e-9);
        assert!(lm.prob("再", "需要").is_none());
    }

    #[test]
    fn parses_arpa() {
        let lm = Bigram::from_arpa("\\data\\\nngram 1=2\nngram 2=1\n\n\\1-grams:\n-1.0 需要\n-2.0 再\n\n\\2-grams:\n-0.5 需要 再\n\\end\\\n").unwrap();
        let lm = Bigram::from_bytes(lm.bytes().to_vec()).unwrap();
        assert!((lm.prob("需要", "再").unwrap() - 10f64.powf(-0.5)).abs() < 1e-9);
        assert!(lm.prob("再", "需要").is_none());
        assert!(lm.prob("沒有", "再").is_none());
    }
}
