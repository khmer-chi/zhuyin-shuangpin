//! Key scheme: turns key strokes into toneless Zhuyin syllables.
//!
//! 雙拼 schemes: every syllable is exactly two keys: the first key is the initial
//! (聲母), or for syllables without an initial, the first Zhuyin symbol of the final;
//! the second key is the whole final (介音＋韻母). An optional third key adds the tone.
//!
//! 注音 schemes (`"kind": "zhuyin"`): one key per Zhuyin symbol, as on a normal
//! Zhuyin keyboard. A syllable ends at a tone key, or where the next symbol can't
//! continue it (ㄓㄨ + ㄥ continues, ㄓㄨㄥ + ㄨ starts a new syllable).

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

/// Bopomofo symbol on each key of the standard 大千 keyboard (used by the
/// symbol mode: ` then keys types Zhuyin symbols directly).
pub fn daqian_symbol(key: char) -> Option<char> {
    const KEYS: &str = "1qaz2wsxedcrfv5tgbyhnujm8ik,9ol.0p;/-6347";
    const SYMS: &str = "ㄅㄆㄇㄈㄉㄊㄋㄌㄍㄎㄏㄐㄑㄒㄓㄔㄕㄖㄗㄘㄙㄧㄨㄩㄚㄛㄜㄝㄞㄟㄠㄡㄢㄣㄤㄥㄦˊˇˋ˙";
    let i = KEYS.chars().position(|k| k == key.to_ascii_lowercase())?;
    SYMS.chars().nth(i)
}

/// The user-editable key binding file (same format the web trial page exports).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SchemeConfig {
    pub name: String,
    /// "zhuyin" = one key per symbol (init + single-symbol fin entries); default 雙拼
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub kind: String,
    /// initial (ㄅ…ㄙ) → key
    pub init: HashMap<String, String>,
    /// first symbol of a final, used when the syllable has no initial → key
    pub zero: HashMap<String, String>,
    /// final ("" = empty final, as in 知 ㄓ) → key
    pub fin: HashMap<String, String>,
    /// tone number "1".."5" → key
    pub tone: HashMap<String, String>,
    /// Optional explicit codes per syllable, e.g. "ㄢ": ["an", "aj"] (first = canonical,
    /// rest = accepted aliases). Pinyin shuangpin presets use this, because their codes
    /// follow pinyin spelling (yan, wen…) rather than a per-symbol rule.
    #[serde(default)]
    pub syllables: HashMap<String, Vec<String>>,
    /// Syllables a preset intentionally leaves out (rare ones that collide).
    #[serde(default)]
    pub dropped: Vec<String>,
}

impl SchemeConfig {
    pub fn from_json(text: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(text)
    }
}

/// A toneless syllable plus the tone the user typed, if any.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Syllable {
    pub zhuyin: String,
    pub tone: Option<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Conflict {
    /// Two syllables would be typed with the same two keys.
    Duplicate { keys: (char, char), a: String, b: String },
    /// A syllable cannot be typed because a slot has no key.
    Missing { syllable: String, slot: String },
    /// A tone key is also a first key, so "syllable + tone" and "next syllable" collide.
    ToneIsFirstKey { tone: u8, key: char },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParseError {
    NotAFirstKey { pos: usize, key: char },
    InvalidPair { pos: usize, keys: (char, char) },
    StrayTone { pos: usize, key: char },
    Incomplete { pos: usize, key: char },
}

impl std::fmt::Display for ParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ParseError::NotAFirstKey { pos, key } => write!(f, "第 {} 鍵「{}」不能當第一鍵", pos + 1, key),
            ParseError::InvalidPair { pos, keys } => {
                write!(f, "第 {} 鍵「{}{}」不是一個音節", pos + 1, keys.0, keys.1)
            }
            ParseError::StrayTone { pos, key } => write!(f, "第 {} 鍵「{}」是聲調，要接在一個字後面", pos + 1, key),
            ParseError::Incomplete { pos, key } => write!(f, "第 {} 鍵「{}」後面還少一鍵", pos + 1, key),
        }
    }
}

impl std::error::Error for ParseError {}

pub struct Scheme {
    pub name: String,
    decode: HashMap<(char, char), String>,
    encode: HashMap<String, (char, char)>,
    first_keys: HashSet<char>,
    tone_keys: HashMap<char, u8>,
    /// Some for 注音 schemes
    zhuyin: Option<ZhuyinKeys>,
}

/// One key per Zhuyin symbol.
struct ZhuyinKeys {
    key_sym: HashMap<char, char>,
    sym_key: HashMap<char, char>,
    /// every syllable, and every prefix of one
    valid: HashSet<String>,
    prefixes: HashSet<String>,
}

impl ZhuyinKeys {
    fn compile(cfg: &SchemeConfig, conflicts: &mut Vec<Conflict>) -> ZhuyinKeys {
        let mut key_sym: HashMap<char, char> = HashMap::new();
        let mut sym_key: HashMap<char, char> = HashMap::new();
        let singles = cfg.init.iter().chain(cfg.fin.iter()).chain(cfg.zero.iter());
        let mut pairs: Vec<_> = singles.filter(|(z, _)| z.chars().count() == 1).collect();
        pairs.sort();
        for (z, k) in pairs {
            let (Some(sym), Some(key)) = (z.chars().next(), one_key(k)) else { continue };
            if let Some(&other) = key_sym.get(&key) {
                if other != sym {
                    conflicts.push(Conflict::Duplicate { keys: (key, key), a: other.to_string(), b: z.clone() });
                    continue;
                }
            }
            key_sym.insert(key, sym);
            sym_key.insert(sym, key);
        }
        let mut valid = HashSet::new();
        let mut prefixes = HashSet::new();
        for (initial, fin) in crate::inventory::syllables() {
            let zy = format!("{initial}{fin}");
            if let Some(missing) = zy.chars().find(|c| !sym_key.contains_key(c)) {
                conflicts.push(Conflict::Missing { syllable: zy, slot: missing.to_string() });
                continue;
            }
            let chars: Vec<char> = zy.chars().collect();
            for n in 1..=chars.len() {
                prefixes.insert(chars[..n].iter().collect::<String>());
            }
            valid.insert(zy);
        }
        ZhuyinKeys { key_sym, sym_key, valid, prefixes }
    }
}

fn one_key(s: &str) -> Option<char> {
    let mut it = s.chars();
    let c = it.next()?;
    if it.next().is_some() {
        return None;
    }
    Some(c.to_ascii_lowercase())
}

fn two_keys(code: &str) -> Option<(char, char)> {
    let mut it = code.chars().map(|c| c.to_ascii_lowercase());
    let pair = (it.next()?, it.next()?);
    it.next().is_none().then_some(pair)
}

/// Code from the per-symbol rule: first key = initial (or first symbol of the final
/// when there is no initial), second key = the final.
fn rule_code(cfg: &SchemeConfig, initial: &str, fin: &str) -> Result<(char, char), String> {
    let k1 = if initial.is_empty() {
        let first = fin.chars().next().map(String::from).unwrap_or_default();
        cfg.zero.get(&first).and_then(|k| one_key(k)).ok_or(first)?
    } else {
        cfg.init.get(initial).and_then(|k| one_key(k)).ok_or(initial.to_string())?
    };
    let k2 = cfg
        .fin
        .get(fin)
        .and_then(|k| one_key(k))
        .ok_or(if fin.is_empty() { "（空韻）".to_string() } else { fin.to_string() })?;
    Ok((k1, k2))
}

impl Scheme {
    /// Build the lookup tables. Conflicts are reported, not fatal; on a duplicate
    /// the first syllable keeps the key pair.
    pub fn compile(cfg: &SchemeConfig) -> (Scheme, Vec<Conflict>) {
        let mut decode = HashMap::new();
        let mut encode = HashMap::new();
        let mut conflicts = Vec::new();
        let zhuyin = (cfg.kind == "zhuyin").then(|| ZhuyinKeys::compile(cfg, &mut conflicts));

        for (initial, fin) in if zhuyin.is_none() { crate::inventory::syllables() } else { Vec::new() } {
            let zy = format!("{initial}{fin}");
            let codes: Vec<(char, char)> = if !cfg.syllables.is_empty() {
                match cfg.syllables.get(&zy) {
                    Some(list) => list.iter().filter_map(|c| two_keys(c)).collect(),
                    None if cfg.dropped.contains(&zy) => continue,
                    None => Vec::new(),
                }
            } else {
                match rule_code(cfg, initial, fin) {
                    Ok(code) => vec![code],
                    Err(slot) => {
                        conflicts.push(Conflict::Missing { syllable: zy, slot });
                        continue;
                    }
                }
            };
            if codes.is_empty() {
                conflicts.push(Conflict::Missing { syllable: zy.clone(), slot: zy });
                continue;
            }
            for &code in &codes {
                match decode.get(&code) {
                    Some(prev) if *prev != zy => {
                        conflicts.push(Conflict::Duplicate { keys: code, a: String::clone(prev), b: zy.clone() })
                    }
                    Some(_) => {}
                    None => {
                        decode.insert(code, zy.clone());
                    }
                }
            }
            encode.insert(zy, codes[0]);
        }

        let first_keys: HashSet<char> = match &zhuyin {
            Some(z) => z.key_sym.keys().copied().collect(),
            None => decode.keys().map(|k| k.0).collect(),
        };
        let mut tone_keys = HashMap::new();
        let mut tones: Vec<_> = cfg.tone.iter().collect();
        tones.sort();
        for (t, k) in tones {
            let (Ok(t), Some(k)) = (t.parse::<u8>(), one_key(k)) else { continue };
            if first_keys.contains(&k) {
                conflicts.push(Conflict::ToneIsFirstKey { tone: t, key: k });
            } else {
                tone_keys.insert(k, t);
            }
        }

        (Scheme { name: cfg.name.clone(), decode, encode, first_keys, tone_keys, zhuyin }, conflicts)
    }

    pub fn is_zhuyin(&self) -> bool {
        self.zhuyin.is_some()
    }

    /// Parse a whole key string into syllables.
    pub fn parse(&self, input: &str) -> Result<Vec<Syllable>, ParseError> {
        if let Some(z) = &self.zhuyin {
            return self.parse_zhuyin(z, input);
        }
        let mut out: Vec<Syllable> = Vec::new();
        let mut pending: Option<(usize, char)> = None;
        for (pos, c) in input.chars().map(|c| c.to_ascii_lowercase()).enumerate() {
            match pending.take() {
                None => {
                    if let Some(&t) = self.tone_keys.get(&c) {
                        match out.last_mut() {
                            Some(last) if last.tone.is_none() => last.tone = Some(t),
                            _ => return Err(ParseError::StrayTone { pos, key: c }),
                        }
                    } else if self.first_keys.contains(&c) {
                        pending = Some((pos, c));
                    } else {
                        return Err(ParseError::NotAFirstKey { pos, key: c });
                    }
                }
                Some((p, k1)) => match self.decode.get(&(k1, c)) {
                    Some(zy) => out.push(Syllable { zhuyin: zy.clone(), tone: None }),
                    None => return Err(ParseError::InvalidPair { pos: p, keys: (k1, c) }),
                },
            }
        }
        if let Some((pos, key)) = pending {
            return Err(ParseError::Incomplete { pos, key });
        }
        Ok(out)
    }

    fn parse_zhuyin(&self, z: &ZhuyinKeys, input: &str) -> Result<Vec<Syllable>, ParseError> {
        let mut out: Vec<Syllable> = Vec::new();
        // the syllable being typed: its symbols and where it started
        let mut cur = String::new();
        let mut start = (0, ' ');
        let close = |cur: &mut String, start: (usize, char), next: (usize, char), out: &mut Vec<Syllable>| {
            if z.valid.contains(cur.as_str()) {
                out.push(Syllable { zhuyin: std::mem::take(cur), tone: None });
                Ok(())
            } else {
                Err(ParseError::InvalidPair { pos: start.0, keys: (start.1, next.1) })
            }
        };
        let mut last = (0, ' ');
        for (pos, c) in input.chars().map(|c| c.to_ascii_lowercase()).enumerate() {
            last = (pos, c);
            if let Some(&t) = self.tone_keys.get(&c) {
                if !cur.is_empty() {
                    close(&mut cur, start, (pos, c), &mut out)?;
                }
                match out.last_mut() {
                    Some(l) if l.tone.is_none() => l.tone = Some(t),
                    _ => return Err(ParseError::StrayTone { pos, key: c }),
                }
                continue;
            }
            let Some(&sym) = z.key_sym.get(&c) else { return Err(ParseError::NotAFirstKey { pos, key: c }) };
            let mut next = cur.clone();
            next.push(sym);
            if z.prefixes.contains(&next) {
                if cur.is_empty() {
                    start = (pos, c);
                }
                cur = next;
                continue;
            }
            if !cur.is_empty() {
                close(&mut cur, start, (pos, c), &mut out)?;
            }
            if !z.prefixes.contains(&sym.to_string()) {
                return Err(ParseError::NotAFirstKey { pos, key: c });
            }
            cur.push(sym);
            start = (pos, c);
        }
        if !cur.is_empty() && !z.valid.contains(&cur) {
            return Err(ParseError::Incomplete { pos: last.0, key: last.1 });
        }
        if !cur.is_empty() {
            out.push(Syllable { zhuyin: cur, tone: None });
        }
        Ok(out)
    }

    /// Every key sequence that types this toneless syllable (the canonical one first).
    pub fn codes_for(&self, zhuyin: &str) -> Vec<String> {
        let Some(first) = self.keys_for(zhuyin) else { return Vec::new() };
        let mut out = vec![first];
        if self.zhuyin.is_none() {
            let mut more: Vec<String> =
                self.decode.iter().filter(|(_, z)| z.as_str() == zhuyin).map(|((a, b), _)| format!("{a}{b}")).collect();
            more.sort();
            more.retain(|c| *c != out[0]);
            out.extend(more);
        }
        out
    }

    /// Keys typed for a syllable (without its tone).
    pub fn key_count(&self, zhuyin: &str) -> usize {
        if self.zhuyin.is_some() { zhuyin.chars().count() } else { 2 }
    }

    /// Zhuyin symbols a first key can start, in Zhuyin order (自然碼: v → [ㄓ], a → [ㄚ ㄞ ㄢ ㄠ ㄤ]).
    pub fn first_key_symbols(&self, key: char) -> Vec<char> {
        if let Some(z) = &self.zhuyin {
            return z.key_sym.get(&key).copied().into_iter().collect();
        }
        let mut syms: Vec<char> =
            self.encode.iter().filter(|(_, code)| code.0 == key).filter_map(|(zy, _)| zy.chars().next()).collect();
        syms.sort_unstable();
        syms.dedup();
        syms
    }

    /// What to show for a dangling first key: its symbol when unambiguous, else the key.
    pub fn first_key_label(&self, key: char) -> String {
        match self.first_key_symbols(key)[..] {
            [one] => one.to_string(),
            _ => key.to_string(),
        }
    }

    /// True if `key` types a syllable part or a tone (not counting space).
    pub fn uses_key(&self, key: char) -> bool {
        let k = key.to_ascii_lowercase();
        k != ' ' && (self.first_keys.contains(&k) || self.tone_keys.contains_key(&k) || self.decode.keys().any(|p| p.1 == k))
    }

    /// True if `key` types a Zhuyin symbol (an initial or final), not just a tone. Decides
    /// whether the digits are part of the keyboard (注音) or free to pick candidates: the
    /// pinyin schemes use 1–5 only as tones.
    pub fn types_symbol(&self, key: char) -> bool {
        let k = key.to_ascii_lowercase();
        self.first_keys.contains(&k) || self.decode.keys().any(|p| p.1 == k)
    }

    pub fn is_tone_key(&self, key: char) -> bool {
        self.tone_keys.contains_key(&key)
    }

    /// The first key of a toneless syllable in a two-key scheme (None for 注音 schemes).
    pub fn first_key_of(&self, zhuyin: &str) -> Option<char> {
        if self.zhuyin.is_some() {
            return None;
        }
        self.encode.get(zhuyin).map(|c| c.0)
    }

    /// Keys for a toneless syllable, e.g. "ㄓㄨㄥ" → "5c".
    pub fn keys_for(&self, zhuyin: &str) -> Option<String> {
        if let Some(z) = &self.zhuyin {
            return z.valid.contains(zhuyin).then(|| zhuyin.chars().map(|c| z.sym_key[&c]).collect());
        }
        self.encode.get(zhuyin).map(|(a, b)| format!("{a}{b}"))
    }

    pub fn syllable_count(&self) -> usize {
        if let Some(z) = &self.zhuyin {
            return z.valid.len();
        }
        self.encode.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn default_scheme() -> (Scheme, Vec<Conflict>) {
        Scheme::compile(&crate::preset("daqian").unwrap())
    }

    #[test]
    fn all_presets_compile_cleanly() {
        for (id, _) in crate::PRESETS {
            let (s, conflicts) = Scheme::compile(&crate::preset(id).unwrap());
            assert!(conflicts.is_empty(), "{id}: {conflicts:?}");
            assert!(s.syllable_count() >= 410, "{id}");
        }
    }

    #[test]
    fn xiaohe_examples() {
        let (s, _) = Scheme::compile(&crate::preset("xiaohe").unwrap());
        assert_eq!(zy(&s, "vswf"), ["ㄓㄨㄥ", "ㄨㄣ"]); // 中文 zhong wen
        assert_eq!(zy(&s, "aneryi"), ["ㄢ", "ㄦ", "ㄧ"]); // 安 而 一
        assert_eq!(zy(&s, "junvyt"), ["ㄐㄩ", "ㄋㄩ", "ㄩㄝ"]); // 居 女 月
        assert_eq!(zy(&s, "jv"), ["ㄐㄩ"]); // alias
        assert_eq!(zy(&s, "vi"), ["ㄓ"]); // 知 zhi
        assert_eq!(s.keys_for("ㄢ").unwrap(), "an");
    }

    #[test]
    fn mspy_and_ziranma_examples() {
        let (ms, _) = Scheme::compile(&crate::preset("mspy").unwrap());
        assert_eq!(zy(&ms, "ojx;"), ["ㄢ", "ㄒㄧㄥ"]); // 安 星
        let (zr, _) = Scheme::compile(&crate::preset("ziranma").unwrap());
        assert_eq!(zy(&zr, "vsyy"), ["ㄓㄨㄥ", "ㄧㄥ"]); // 中 英
    }

    fn zy(s: &Scheme, keys: &str) -> Vec<String> {
        s.parse(keys).unwrap().into_iter().map(|x| x.zhuyin).collect()
    }

    #[test]
    fn default_scheme_has_no_conflicts() {
        let (s, conflicts) = default_scheme();
        assert!(conflicts.is_empty(), "{conflicts:?}");
        assert!(s.syllable_count() > 400);
    }

    #[test]
    fn parses_examples() {
        let (s, _) = default_scheme();
        assert_eq!(zy(&s, "5cjx"), ["ㄓㄨㄥ", "ㄨㄣ"]);
        assert_eq!(zy(&s, "ew"), ["ㄍㄨㄛ"]);
        assert_eq!(zy(&s, "5u00uu"), ["ㄓ", "ㄢ", "ㄧ"]);
        assert_eq!(zy(&s, "vrmr"), ["ㄒㄩㄝ", "ㄩㄝ"]);
    }

    #[test]
    fn tones_are_optional() {
        let (s, _) = default_scheme();
        let out = s.parse("5c jx6").unwrap();
        assert_eq!(out[0].tone, Some(1));
        assert_eq!(out[1].tone, Some(2));
    }

    #[test]
    fn reports_errors() {
        let (s, _) = default_scheme();
        assert!(matches!(s.parse("5"), Err(ParseError::Incomplete { .. })));
        assert!(matches!(s.parse("6"), Err(ParseError::StrayTone { .. })));
        // ㄅ + ㄨㄥ (c) is not a syllable
        assert!(matches!(s.parse("1c"), Err(ParseError::InvalidPair { .. })));
    }

    #[test]
    fn digits_are_symbols_only_on_zhuyin_keyboards() {
        for (id, digits) in [("ziranma", false), ("xiaohe", false), ("mspy", false), ("zhuyin", true), ("daqian", true)] {
            let (s, _) = Scheme::compile(&crate::preset(id).unwrap());
            assert_eq!(s.types_symbol('1'), digits, "{id}");
        }
    }

    #[test]
    fn zhuyin_one_key_per_symbol() {
        let (s, conflicts) = Scheme::compile(&crate::preset("zhuyin").unwrap());
        assert!(conflicts.is_empty(), "{conflicts:?}");
        assert!(s.is_zhuyin());
        assert_eq!(zy(&s, "5j/jp6"), ["ㄓㄨㄥ", "ㄨㄣ"]); // ㄓㄨㄥ ㄨㄣˊ, no tone on the first
        assert_eq!(zy(&s, "5/"), ["ㄓㄥ"]);
        assert_eq!(zy(&s, "5j/jp"), ["ㄓㄨㄥ", "ㄨㄣ"]);
        assert_eq!(zy(&s, "vu0"), ["ㄒㄧㄢ"]); // greedy
        assert_eq!(zy(&s, "vu 0"), ["ㄒㄧ", "ㄢ"]); // a tone splits it
        assert_eq!(zy(&s, "5"), ["ㄓ"]); // 知
        let t = s.parse("5j/ jp6").unwrap();
        assert_eq!((t[0].tone, t[1].tone), (Some(1), Some(2)));
        assert!(matches!(s.parse("r"), Err(ParseError::Incomplete { .. }))); // ㄐ needs more
        assert!(matches!(s.parse("r8"), Err(ParseError::InvalidPair { .. }))); // ㄐㄚ
        assert!(matches!(s.parse("6"), Err(ParseError::StrayTone { .. })));
        assert_eq!(s.keys_for("ㄒㄧㄢ").unwrap(), "vu0");
        assert_eq!(s.key_count("ㄒㄧㄢ"), 3);
    }

    #[test]
    fn zhuyin_unfinished_syllables_are_one_key() {
        // the session shows an unfinished syllable as one dangling key, so every
        // unfinished prefix longer than one symbol must start with a finished one
        let (s, _) = Scheme::compile(&crate::preset("zhuyin").unwrap());
        let z = s.zhuyin.as_ref().unwrap();
        for p in &z.prefixes {
            let chars: Vec<char> = p.chars().collect();
            if chars.len() > 1 && !z.valid.contains(p) {
                let head: String = chars[..chars.len() - 1].iter().collect();
                assert!(z.valid.contains(&head), "{p}");
            }
        }
    }

    #[test]
    fn detects_duplicates_after_rebinding() {
        let mut cfg = crate::preset("daqian").unwrap();
        // put ㄧㄝ on the same key as ㄧㄚ: ㄉㄧㄚ and ㄉㄧㄝ now collide
        cfg.fin.insert("ㄧㄝ".into(), "q".into());
        let (_, conflicts) = Scheme::compile(&cfg);
        assert!(conflicts.iter().any(|c| matches!(c, Conflict::Duplicate { .. })));
    }
}
