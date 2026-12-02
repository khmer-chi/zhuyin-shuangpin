//! System dictionary: Zhuyin syllables → words with tones and frequency.
//!
//! Text format (one entry per line, tab separated):
//! `詞<TAB>ㄓㄨㄥ ㄨㄣˊ<TAB>頻率`. Lines starting with `#` are comments.
//!
//! In memory (and on disk as `dict.bin`) it is one compact byte block that can be
//! memory-mapped:
//!
//! ```text
//! header   "ZSPD" version u32, total u64, max_len u32, n_syl u32, n_keys u32, n_entries u32
//! syllables  string table (sorted bare Zhuyin syllables; a syllable's id is its index)
//! keys       n_keys × (first syllable id index u32, length u32, first entry u32, entry count u32), sorted
//! key ids    u16 syllable ids, all keys back to back
//! entries    n_entries × (word offset u32, word byte length u32, freq u32)
//! words      word bytes, each followed by one tone byte per syllable
//! ```

use crate::blob::{u16_at, u32_at, u64_at, Blob, StrTable};

const MAGIC: &[u8; 4] = b"ZSPD";
const VERSION: u32 = 1;
const HEADER: usize = 32;

/// One dictionary word for a reading.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Entry<'a> {
    pub word: &'a str,
    /// tone per syllable, 1..=5 (5 = 輕聲)
    pub tones: &'a [u8],
    pub freq: u32,
}

pub struct Dictionary {
    blob: Blob,
    total: u64,
    max_len: usize,
    syls: StrTable,
    keys: usize,
    n_keys: usize,
    key_ids: usize,
    entries: usize,
    n_entries: usize,
    words: usize,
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
        let mut rows: Vec<(Vec<String>, String, Vec<u8>, u32)> = Vec::new();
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
            rows.push((syls, word.to_string(), tones, freq));
        }
        Self::from_bytes(build(rows))
    }

    /// Open a `dict.bin` written by `bytes()`, memory-mapped.
    pub fn open(path: &std::path::Path) -> Result<Self, String> {
        let blob = Blob::map(path).map_err(|e| format!("{}：{e}", path.display()))?;
        Self::from_blob(blob)
    }

    pub fn from_bytes(bytes: Vec<u8>) -> Result<Self, String> {
        Self::from_blob(Blob::Owned(bytes))
    }

    fn from_blob(blob: Blob) -> Result<Self, String> {
        let b = &blob[..];
        if b.len() < HEADER || &b[..4] != MAGIC || u32_at(b, 4) != VERSION {
            return Err("不是這個版本的詞庫檔".into());
        }
        let total = u64_at(b, 8);
        let max_len = u32_at(b, 16) as usize;
        let (n_syl, n_keys, n_entries) = (u32_at(b, 20) as usize, u32_at(b, 24) as usize, u32_at(b, 28) as usize);
        let (syls, end) = StrTable::read(b, HEADER, n_syl)?;
        let keys = end;
        let key_ids = keys + n_keys * 16;
        let n_ids = if n_keys == 0 { 0 } else { (u32_at(b, keys + (n_keys - 1) * 16) + u32_at(b, keys + (n_keys - 1) * 16 + 4)) as usize };
        let entries = key_ids + n_ids * 2;
        let words = entries + n_entries * 12;
        if words > b.len() {
            return Err("詞庫檔太短".into());
        }
        Ok(Dictionary { total, max_len, syls, keys, n_keys, key_ids, entries, n_entries, words, blob })
    }

    /// The compact bytes (what `dict.bin` holds).
    pub fn bytes(&self) -> &[u8] {
        &self.blob
    }

    fn key_cmp(&self, k: usize, ids: &[u16]) -> std::cmp::Ordering {
        let b = &self.blob[..];
        let at = self.keys + k * 16;
        let (start, len) = (u32_at(b, at) as usize, u32_at(b, at + 4) as usize);
        let key = (0..len).map(|i| u16_at(b, self.key_ids + (start + i) * 2));
        key.cmp(ids.iter().copied())
    }

    /// Words for exactly these (bare) syllables.
    pub fn lookup<'a>(&'a self, syls: &[String]) -> impl Iterator<Item = Entry<'a>> + 'a {
        let b = &self.blob[..];
        let ids: Option<Vec<u16>> = syls.iter().map(|s| self.syls.find(b, s).map(|i| i as u16)).collect();
        let range = ids.and_then(|ids| {
            let (mut lo, mut hi) = (0, self.n_keys);
            while lo < hi {
                let mid = (lo + hi) / 2;
                match self.key_cmp(mid, &ids) {
                    std::cmp::Ordering::Less => lo = mid + 1,
                    std::cmp::Ordering::Greater => hi = mid,
                    std::cmp::Ordering::Equal => {
                        let at = self.keys + mid * 16;
                        let first = u32_at(b, at + 8) as usize;
                        return Some(first..first + u32_at(b, at + 12) as usize);
                    }
                }
            }
            None
        });
        let n = syls.len();
        range.unwrap_or(0..0).map(move |i| {
            let at = self.entries + i * 12;
            let (off, len, freq) = (u32_at(b, at) as usize, u32_at(b, at + 4) as usize, u32_at(b, at + 8));
            let start = self.words + off;
            let word = std::str::from_utf8(&b[start..start + len]).unwrap_or("");
            Entry { word, tones: &b[start + len..start + len + n], freq }
        })
    }

    pub fn total(&self) -> u64 {
        self.total.max(1)
    }

    pub fn max_len(&self) -> usize {
        self.max_len
    }

    pub fn len(&self) -> usize {
        self.n_entries
    }

    pub fn is_empty(&self) -> bool {
        self.n_entries == 0
    }
}

fn build(mut rows: Vec<(Vec<String>, String, Vec<u8>, u32)>) -> Vec<u8> {
    let mut syl_names: Vec<&str> = rows.iter().flat_map(|r| r.0.iter().map(String::as_str)).collect();
    syl_names.sort_unstable();
    syl_names.dedup();
    let id = |s: &str| syl_names.binary_search(&s).unwrap() as u16;
    let mut keyed: Vec<(Vec<u16>, usize)> = rows.iter().enumerate().map(|(i, r)| (r.0.iter().map(|s| id(s)).collect(), i)).collect();
    // same reading together, most frequent first
    keyed.sort_by(|a, b| a.0.cmp(&b.0).then(rows[b.1].3.cmp(&rows[a.1].3)));

    let total: u64 = rows.iter().map(|r| r.3 as u64).sum();
    let max_len = rows.iter().map(|r| r.0.len()).max().unwrap_or(0);
    let mut keys: Vec<u8> = Vec::new();
    let mut key_ids: Vec<u8> = Vec::new();
    let mut entries: Vec<u8> = Vec::new();
    let mut words: Vec<u8> = Vec::new();
    let (mut n_keys, mut n_ids) = (0u32, 0u32);
    let mut i = 0;
    while i < keyed.len() {
        let mut j = i;
        while j < keyed.len() && keyed[j].0 == keyed[i].0 {
            j += 1;
        }
        let k = &keyed[i].0;
        keys.extend(n_ids.to_le_bytes());
        keys.extend((k.len() as u32).to_le_bytes());
        keys.extend((i as u32).to_le_bytes());
        keys.extend(((j - i) as u32).to_le_bytes());
        for s in k {
            key_ids.extend(s.to_le_bytes());
        }
        n_ids += k.len() as u32;
        n_keys += 1;
        for (_, r) in &keyed[i..j] {
            let (_, word, tones, freq) = &rows[*r];
            entries.extend((words.len() as u32).to_le_bytes());
            entries.extend((word.len() as u32).to_le_bytes());
            entries.extend(freq.to_le_bytes());
            words.extend(word.as_bytes());
            words.extend(tones);
        }
        i = j;
    }
    let mut out = Vec::new();
    out.extend(MAGIC);
    out.extend(VERSION.to_le_bytes());
    out.extend(total.to_le_bytes());
    out.extend((max_len as u32).to_le_bytes());
    out.extend((syl_names.len() as u32).to_le_bytes());
    out.extend(n_keys.to_le_bytes());
    out.extend((keyed.len() as u32).to_le_bytes());
    StrTable::write(&mut out, &syl_names);
    out.extend(keys);
    out.extend(key_ids);
    out.extend(entries);
    out.extend(words);
    rows.clear();
    out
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

    #[test]
    fn looks_up_and_round_trips_bytes() {
        let d = Dictionary::from_tsv("中\tㄓㄨㄥ\t10\n鐘\tㄓㄨㄥ\t20\n中文\tㄓㄨㄥ ㄨㄣˊ\t5\n").unwrap();
        let d = Dictionary::from_bytes(d.bytes().to_vec()).unwrap();
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        let words: Vec<_> = d.lookup(&s(&["ㄓㄨㄥ"])).map(|e| (e.word, e.freq)).collect();
        assert_eq!(words, [("鐘", 20), ("中", 10)]);
        let e = d.lookup(&s(&["ㄓㄨㄥ", "ㄨㄣ"])).next().unwrap();
        assert_eq!((e.word, e.tones), ("中文", &[1u8, 2][..]));
        assert_eq!(d.lookup(&s(&["ㄅㄚ"])).count(), 0);
        assert_eq!((d.len(), d.max_len(), d.total()), (3, 2, 35));
    }
}
