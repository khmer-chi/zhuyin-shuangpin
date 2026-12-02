//! Word bigram language model, read from ARPA text (log10 probabilities).
//!
//! Developed against libchewing's CC BY 4.0 model trained on CC-100
//! (codeberg.org/chewing/libchewing-data, dict/chewing_v4/static_lm.arpa).
//!
//! In memory (and on disk as `lm.bin`) it is one compact byte block that can be
//! memory-mapped:
//!
//! ```text
//! header   "ZSPL" version u32, n_words u32, n_bigrams u32
//! words    string table (sorted; a word's id is its index)
//! bigrams  n_bigrams × (prev id u32, word id u32, log10 p × 1000 as i16), sorted by (prev, word)
//! ```

use crate::blob::{u32_at, Blob, StrTable};

const MAGIC: &[u8; 4] = b"ZSPL";
const VERSION: u32 = 1;
const HEADER: usize = 16;
const REC: usize = 10;

pub struct Bigram {
    blob: Blob,
    words: StrTable,
    bigrams: usize,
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
        for (a, b, p) in recs {
            out.extend(a.to_le_bytes());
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
        if b.len() < HEADER || &b[..4] != MAGIC || u32_at(b, 4) != VERSION {
            return Err("不是這個版本的語言模型檔".into());
        }
        let (n_words, n) = (u32_at(b, 8) as usize, u32_at(b, 12) as usize);
        let (words, bigrams) = StrTable::read(b, HEADER, n_words)?;
        if bigrams + n * REC > b.len() {
            return Err("語言模型檔太短".into());
        }
        Ok(Bigram { words, bigrams, n, blob })
    }

    /// The compact bytes (what `lm.bin` holds).
    pub fn bytes(&self) -> &[u8] {
        &self.blob
    }

    /// P(word | prev), or None when the pair is not in the model.
    pub fn prob(&self, prev: &str, word: &str) -> Option<f64> {
        let b = &self.blob[..];
        let key = (self.words.find(b, prev)?, self.words.find(b, word)?);
        let (mut lo, mut hi) = (0, self.n);
        while lo < hi {
            let mid = (lo + hi) / 2;
            let at = self.bigrams + mid * REC;
            match (u32_at(b, at), u32_at(b, at + 4)).cmp(&key) {
                std::cmp::Ordering::Less => lo = mid + 1,
                std::cmp::Ordering::Greater => hi = mid,
                std::cmp::Ordering::Equal => {
                    let lp = i16::from_le_bytes([b[at + 8], b[at + 9]]);
                    return Some(10f64.powf(lp as f64 / 1000.0));
                }
            }
        }
        None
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

    #[test]
    fn parses_arpa() {
        let lm = Bigram::from_arpa("\\data\\\nngram 1=2\nngram 2=1\n\n\\1-grams:\n-1.0 需要\n-2.0 再\n\n\\2-grams:\n-0.5 需要 再\n\\end\\\n").unwrap();
        let lm = Bigram::from_bytes(lm.bytes().to_vec()).unwrap();
        assert!((lm.prob("需要", "再").unwrap() - 10f64.powf(-0.5)).abs() < 1e-9);
        assert!(lm.prob("再", "需要").is_none());
        assert!(lm.prob("沒有", "再").is_none());
    }
}
