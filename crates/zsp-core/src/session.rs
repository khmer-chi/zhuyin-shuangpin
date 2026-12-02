//! Typing session: the state of one composition, independent of any platform.
//!
//! Keys go in one at a time; the session keeps the raw keys, the words the user
//! already picked for the front of the sentence, and produces the preedit text,
//! the candidate list and the final committed text.
//!
//! Typing ` enters symbol mode: following keys are read as the 大千 keyboard and
//! produce Zhuyin symbols themselves (` 1 q a → ㄅㄆㄇ).

use crate::engine::Engine;
use crate::scheme::{daqian_symbol, ParseError, Syllable};

/// Key that starts symbol mode.
pub const SYMBOL_KEY: char = '`';

#[derive(Default, Debug)]
pub struct Session {
    keys: String,
    /// words picked for the front, with how many syllables each covers
    picks: Vec<(String, usize)>,
    /// Some while in symbol mode: the symbols typed so far
    symbols: Option<String>,
}

impl Session {
    pub fn new() -> Self {
        Session::default()
    }

    pub fn is_composing(&self) -> bool {
        !self.keys.is_empty() || self.symbols.is_some()
    }

    pub fn raw_keys(&self) -> &str {
        &self.keys
    }

    /// Complete syllables plus a dangling first key, if any.
    fn parse(&self, engine: &Engine) -> (Vec<Syllable>, Option<char>) {
        parse_partial(engine, &self.keys).unwrap_or_default()
    }

    fn picked_len(&self) -> usize {
        self.picks.iter().map(|p| p.1).sum()
    }

    /// Add a key. Returns false (and changes nothing) if it can't continue the input.
    pub fn input(&mut self, engine: &Engine, key: char) -> bool {
        if let Some(buf) = &mut self.symbols {
            return daqian_symbol(key).map(|s| buf.push(s)).is_some();
        }
        if key == SYMBOL_KEY && self.keys.is_empty() {
            self.symbols = Some(String::new());
            return true;
        }
        let mut next = self.keys.clone();
        next.push(key.to_ascii_lowercase());
        if parse_partial(engine, &next).is_none() {
            return false;
        }
        self.keys = next;
        true
    }

    pub fn backspace(&mut self, engine: &Engine) -> bool {
        if let Some(buf) = &mut self.symbols {
            if buf.pop().is_none() {
                self.symbols = None;
            }
            return true;
        }
        // Delete a whole character (its two keys plus a tone, if typed) once it is
        // complete; a dangling first key is deleted on its own.
        let (syls, pending) = self.parse(engine);
        let drop = match (pending, syls.last()) {
            (Some(_), _) => 1,
            (None, Some(last)) => 2 + last.tone.is_some() as usize,
            (None, None) => 1,
        };
        if self.keys.is_empty() {
            return false;
        }
        for _ in 0..drop {
            self.keys.pop();
        }
        let n = self.parse(engine).0.len();
        while self.picked_len() > n {
            self.picks.pop();
        }
        true
    }

    pub fn cancel(&mut self) {
        self.keys.clear();
        self.picks.clear();
        self.symbols = None;
    }

    /// Text shown inline while composing: picked words, best conversion of the rest,
    /// and the Zhuyin label of a dangling first key.
    pub fn preedit(&self, engine: &Engine) -> String {
        if let Some(buf) = &self.symbols {
            return if buf.is_empty() { SYMBOL_KEY.to_string() } else { buf.clone() };
        }
        let (syls, pending) = self.parse(engine);
        let mut out: String = self.picks.iter().map(|p| p.0.as_str()).collect();
        let rest = &syls[self.picked_len().min(syls.len())..];
        out.extend(engine.convert(rest).into_iter().map(|c| c.word));
        if let Some(k) = pending {
            out.push_str(&engine.scheme.first_key_label(k));
        }
        out
    }

    /// Candidates for the first not-yet-picked position.
    pub fn candidates(&self, engine: &Engine, limit: usize) -> Vec<String> {
        if self.symbols.is_some() {
            return Vec::new();
        }
        let (syls, pending) = self.parse(engine);
        let rest = &syls[self.picked_len().min(syls.len())..];
        if rest.is_empty() {
            // only a dangling first key left: offer the Zhuyin symbols it stands for
            let Some(k) = pending else { return Vec::new() };
            return engine.scheme.first_key_symbols(k).into_iter().take(limit).map(String::from).collect();
        }
        engine.candidates(rest, limit).into_iter().map(|c| c.word).collect()
    }

    /// Pick candidate `index`. Returns the text to commit when the whole input is covered.
    pub fn select(&mut self, engine: &mut Engine, index: usize) -> Option<String> {
        if self.symbols.is_some() {
            return None;
        }
        let (syls, pending) = self.parse(engine);
        let start = self.picked_len();
        if start == syls.len() {
            let sym = *engine.scheme.first_key_symbols(pending?).get(index)?;
            let mut text: String = self.picks.iter().map(|p| p.0.as_str()).collect();
            text.push(sym);
            self.cancel();
            return Some(text);
        }
        let cand = engine.candidates(&syls[start..], index + 1).into_iter().nth(index)?;
        engine.learn(&cand.word, &syls[start..start + cand.len]);
        self.picks.push((cand.word, cand.len));
        if self.picked_len() == syls.len() && pending.is_none() {
            Some(self.finish(engine, &syls))
        } else {
            None
        }
    }

    /// Commit picked words plus the best conversion of the rest.
    pub fn commit(&mut self, engine: &mut Engine) -> String {
        if let Some(buf) = self.symbols.take() {
            self.cancel();
            return buf;
        }
        let (syls, pending) = self.parse(engine);
        let start = self.picked_len().min(syls.len());
        for c in engine.convert(&syls[start..]) {
            self.picks.push((c.word, c.len));
        }
        let mut text = self.finish(engine, &syls);
        // a dangling first key commits as its (first) Zhuyin symbol: b + space → ㄅ
        if let Some(sym) = pending.and_then(|k| engine.scheme.first_key_symbols(k).first().copied()) {
            text.push(sym);
        }
        text
    }

    /// Commit the typed keys as plain letters.
    pub fn commit_raw(&mut self) -> String {
        if let Some(buf) = self.symbols.take() {
            return buf;
        }
        let out = std::mem::take(&mut self.keys);
        self.picks.clear();
        out
    }

    fn finish(&mut self, engine: &mut Engine, syls: &[Syllable]) -> String {
        let text: String = self.picks.iter().map(|p| p.0.as_str()).collect();
        // A sentence the user assembled from several picks becomes a phrase.
        let user_picked = self.picks.len() > 1 && text.chars().count() == syls.len();
        if user_picked {
            engine.learn(&text, syls);
        }
        self.cancel();
        text
    }
}

/// Parse keys, allowing one dangling first key at the end. None if the keys are invalid.
fn parse_partial(engine: &Engine, keys: &str) -> Option<(Vec<Syllable>, Option<char>)> {
    match engine.scheme.parse(keys) {
        Ok(s) => Some((s, None)),
        Err(ParseError::Incomplete { pos, key }) if pos + 1 == keys.chars().count() => {
            let head: String = keys.chars().take(pos).collect();
            engine.scheme.parse(&head).ok().map(|s| (s, Some(key)))
        }
        Err(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Dictionary, Scheme, UserDict};

    fn engine() -> Engine {
        let (scheme, _) = Scheme::compile(&crate::preset("ziranma").unwrap());
        let dict = Dictionary::from_tsv(crate::SAMPLE_DICT_TSV).unwrap();
        Engine::new(scheme, dict, UserDict::default())
    }

    fn type_keys(s: &mut Session, e: &Engine, keys: &str) {
        for k in keys.chars() {
            assert!(s.input(e, k), "key {k} rejected");
        }
    }

    #[test]
    fn composes_and_commits() {
        let mut e = engine();
        let mut s = Session::new();
        type_keys(&mut s, &e, "vswf"); // 中文
        assert_eq!(s.preedit(&e), "中文");
        assert_eq!(s.commit(&mut e), "中文");
        assert!(!s.is_composing());
    }

    #[test]
    fn shows_pending_first_key() {
        let e = engine();
        let mut s = Session::new();
        type_keys(&mut s, &e, "vsw");
        assert_eq!(s.preedit(&e), "中ㄨ");
    }

    #[test]
    fn rejects_invalid_keys() {
        let e = engine();
        let mut s = Session::new();
        assert!(!s.input(&e, '1')); // not a first key in 自然碼
        type_keys(&mut s, &e, "b");
        assert!(!s.input(&e, 'r')); // b + r (uan) is not a syllable
        assert_eq!(s.raw_keys(), "b");
    }

    #[test]
    fn select_then_commit_learns_phrase() {
        let mut e = engine();
        let mut s = Session::new();
        type_keys(&mut s, &e, "vsdk"); // ㄓㄨㄥ ㄉㄠ
        let cands = s.candidates(&e, 9);
        let i = cands.iter().position(|w| w == "中").unwrap();
        assert_eq!(s.select(&mut e, i), None);
        let j = s.candidates(&e, 9).iter().position(|w| w == "道").unwrap();
        assert_eq!(s.select(&mut e, j).as_deref(), Some("中道"));
        type_keys(&mut s, &e, "vsdk");
        assert_eq!(s.preedit(&e), "中道");
    }

    #[test]
    fn backspace_drops_picks_past_the_end() {
        let mut e = engine();
        let mut s = Session::new();
        type_keys(&mut s, &e, "vs");
        s.select(&mut e, 0); // finishes immediately: single syllable
        type_keys(&mut s, &e, "vswf");
        let i = s.candidates(&e, 9).iter().position(|w| w == "中").unwrap();
        s.select(&mut e, i);
        assert!(s.backspace(&e)); // removes 文 (both keys): "vs", pick still valid
        assert_eq!(s.preedit(&e), "中");
        assert!(s.backspace(&e)); // removes 中: nothing left, pick dropped
        assert!(!s.is_composing());
    }

    #[test]
    fn backspace_deletes_whole_character() {
        let e = engine();
        let mut s = Session::new();
        type_keys(&mut s, &e, "vswf2b"); // 中 文ˊ + dangling ㄅ
        assert!(s.backspace(&e)); // dangling key only
        assert_eq!(s.raw_keys(), "vswf2");
        assert!(s.backspace(&e)); // 文 with its tone
        assert_eq!(s.raw_keys(), "vs");
        assert!(s.backspace(&e));
        assert_eq!(s.raw_keys(), "");
    }

    #[test]
    fn dangling_initial_commits_as_symbol() {
        let mut e = engine();
        let mut s = Session::new();
        type_keys(&mut s, &e, "b");
        assert_eq!(s.preedit(&e), "ㄅ");
        assert_eq!(s.candidates(&e, 9), ["ㄅ"]);
        assert_eq!(s.commit(&mut e), "ㄅ");
        type_keys(&mut s, &e, "vswfb"); // 中文 + ㄅ
        assert_eq!(s.commit(&mut e), "中文ㄅ");
    }

    #[test]
    fn ambiguous_first_key_offers_symbols() {
        let mut e = engine();
        let mut s = Session::new();
        type_keys(&mut s, &e, "a");
        assert_eq!(s.candidates(&e, 9), ["ㄚ", "ㄞ", "ㄠ", "ㄢ", "ㄤ"]);
        assert_eq!(s.select(&mut e, 3).as_deref(), Some("ㄢ"));
    }

    #[test]
    fn symbol_mode_types_daqian_symbols() {
        let mut e = engine();
        let mut s = Session::new();
        type_keys(&mut s, &e, "`1qa");
        assert_eq!(s.preedit(&e), "ㄅㄆㄇ");
        assert!(s.candidates(&e, 9).is_empty());
        assert_eq!(s.commit(&mut e), "ㄅㄆㄇ");
        type_keys(&mut s, &e, "`5j/");
        assert!(s.backspace(&e));
        assert_eq!(s.commit(&mut e), "ㄓㄨ");
        type_keys(&mut s, &e, "`");
        assert!(s.backspace(&e)); // leaves symbol mode
        assert!(!s.is_composing());
    }

    #[test]
    fn number_tones_pick_the_right_character() {
        let mut e = engine();
        let mut s = Session::new();
        type_keys(&mut s, &e, "vs");
        assert_eq!(s.preedit(&e), "中");
        type_keys(&mut s, &e, "4"); // ㄓㄨㄥˋ
        assert_eq!(s.preedit(&e), "重");
        assert!(!s.input(&e, '4')); // a second tone is rejected
        type_keys(&mut s, &e, "wf2"); // 文 ㄨㄣˊ
        assert_eq!(s.commit(&mut e), "重文");
    }

    #[test]
    fn commit_raw_returns_letters() {
        let e = engine();
        let mut s = Session::new();
        type_keys(&mut s, &e, "vswf");
        assert_eq!(s.commit_raw(), "vswf");
    }
}
