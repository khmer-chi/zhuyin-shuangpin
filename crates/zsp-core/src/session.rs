//! Typing session: the state of one composition, independent of any platform.
//!
//! Keys go in one at a time; the session keeps the raw keys, the words the user
//! chose anywhere in the sentence (pins) and a focus (the word ← → moved to), and
//! produces the preedit text, the candidate list and the final committed text.
//!
//! Typing ` enters symbol mode: following keys are read as the 大千 keyboard and
//! produce Zhuyin symbols themselves (` 1 q a → ㄅㄆㄇ).

use crate::engine::{Candidate, Engine};
use crate::scheme::{daqian_symbol, ParseError, Syllable};

/// Longest phrase (in syllables) learned from consecutive picks.
const MAX_PHRASE: usize = 6;

/// Key that starts symbol mode.
pub const SYMBOL_KEY: char = '`';

/// A word the user chose: (first syllable, syllables covered, word).
type Pin = (usize, usize, String);

#[derive(Default, Debug)]
pub struct Session {
    keys: String,
    /// words the user chose, sorted by position, never overlapping
    pins: Vec<Pin>,
    /// syllable position whose candidates are offered; None = first position not pinned
    focus: Option<usize>,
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

    /// Position the candidates are for; equals the syllable count when only a
    /// dangling first key (or nothing) is left.
    fn focus_at(&self, n: usize) -> usize {
        if let Some(f) = self.focus.filter(|&f| f < n) {
            return f;
        }
        let mut pos = 0;
        while let Some(p) = self.pins.iter().find(|p| p.0 == pos) {
            pos += p.1;
        }
        pos.min(n)
    }

    /// Best conversion honoring the pins, split at the focus.
    fn segments(&self, engine: &Engine, syls: &[Syllable]) -> Vec<Candidate> {
        let f = self.focus_at(syls.len());
        engine.convert_with(syls, &self.pins, &[f])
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
        // typing goes on at the end
        self.focus = None;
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
            // 注音: one symbol at a time until the syllable has its tone
            (None, Some(last)) if engine.scheme.is_zhuyin() && last.tone.is_none() => 1,
            (None, Some(last)) => engine.scheme.key_count(&last.zhuyin) + last.tone.is_some() as usize,
            (None, None) => 1,
        };
        if self.keys.is_empty() {
            return false;
        }
        for _ in 0..drop {
            self.keys.pop();
        }
        let n = self.parse(engine).0.len();
        self.pins.retain(|p| p.0 + p.1 <= n);
        self.focus = None;
        true
    }

    pub fn cancel(&mut self) {
        self.keys.clear();
        self.pins.clear();
        self.focus = None;
        self.symbols = None;
    }

    /// Text shown inline while composing: the conversion (with the user's choices)
    /// and the Zhuyin label of a dangling first key.
    pub fn preedit(&self, engine: &Engine) -> String {
        if let Some(buf) = &self.symbols {
            return if buf.is_empty() { SYMBOL_KEY.to_string() } else { buf.clone() };
        }
        let (syls, pending) = self.parse(engine);
        let mut out: String = self.segments(engine, &syls).into_iter().map(|c| c.word).collect();
        if let Some(k) = pending {
            out.push_str(&engine.scheme.first_key_label(k));
        }
        out
    }

    /// The focused word inside `preedit`, as (start, len) in UTF-16 code units.
    pub fn focus_range(&self, engine: &Engine) -> Option<(usize, usize)> {
        if self.symbols.is_some() {
            return None;
        }
        let (syls, pending) = self.parse(engine);
        let f = self.focus_at(syls.len());
        let mut start = 0;
        let mut pos = 0;
        for c in self.segments(engine, &syls) {
            let len = c.word.encode_utf16().count();
            if pos == f {
                return Some((start, len));
            }
            start += len;
            pos += c.len;
        }
        let k = pending?;
        Some((start, engine.scheme.first_key_label(k).encode_utf16().count()))
    }

    /// Move the focus one word left (delta < 0) or right. False if not composing.
    pub fn move_focus(&mut self, engine: &Engine, delta: i32) -> bool {
        if self.symbols.is_some() || self.keys.is_empty() {
            return false;
        }
        let (syls, _) = self.parse(engine);
        let f = self.focus_at(syls.len());
        let mut starts: Vec<usize> = Vec::new();
        let mut pos = 0;
        for c in self.segments(engine, &syls) {
            starts.push(pos);
            pos += c.len;
        }
        let i = starts.iter().position(|&s| s == f).unwrap_or(starts.len());
        let j = if delta < 0 { i.saturating_sub(1) } else { (i + 1).min(starts.len().saturating_sub(1)) };
        if let Some(&s) = starts.get(j) {
            self.focus = Some(s);
        }
        true
    }

    /// Syllables the candidates at the focus may span (up to the next pin).
    fn focus_span<'a>(&self, syls: &'a [Syllable]) -> (usize, &'a [Syllable]) {
        let f = self.focus_at(syls.len());
        let end = self.pins.iter().map(|p| p.0).filter(|&p| p > f).min().unwrap_or(syls.len());
        (f, &syls[f..end])
    }

    /// Candidates for the focused span. The first is the automatic choice there (what
    /// the sentence would say without the user's pick at this spot), so a wrong pick
    /// is undone by picking the first candidate again.
    fn focus_candidates(&self, engine: &Engine, syls: &[Syllable], limit: usize) -> Vec<Candidate> {
        let (f, span) = self.focus_span(syls);
        let mut list = engine.candidates(span, limit);
        let others: Vec<Pin> = self.pins.iter().filter(|p| p.0 != f).cloned().collect();
        let auto = engine.convert_with(syls, &others, &[f]).into_iter().scan(0, |pos, c| {
            let start = *pos;
            *pos += c.len;
            Some((start, c))
        });
        if let Some((_, a)) = auto.into_iter().find(|(start, c)| *start == f && c.len <= span.len()) {
            list.retain(|c| !(c.word == a.word && c.len == a.len));
            list.insert(0, a);
            list.truncate(limit);
        }
        list
    }

    /// Candidates for the focused position.
    pub fn candidates(&self, engine: &Engine, limit: usize) -> Vec<String> {
        if self.symbols.is_some() {
            return Vec::new();
        }
        let (syls, pending) = self.parse(engine);
        let (_, span) = self.focus_span(&syls);
        if span.is_empty() {
            // only a dangling first key left: offer the Zhuyin symbols it stands for
            let Some(k) = pending else { return Vec::new() };
            return engine.scheme.first_key_symbols(k).into_iter().take(limit).map(String::from).collect();
        }
        self.focus_candidates(engine, &syls, limit).into_iter().map(|c| c.word).collect()
    }

    /// Pick candidate `index` for the focused position. Returns the text to commit
    /// once every syllable has been chosen by the user.
    pub fn select(&mut self, engine: &mut Engine, index: usize) -> Option<String> {
        if self.symbols.is_some() {
            return None;
        }
        let (syls, pending) = self.parse(engine);
        let (f, span) = self.focus_span(&syls);
        if span.is_empty() {
            let sym = *engine.scheme.first_key_symbols(pending?).get(index)?;
            let mut text = self.finish(engine, &syls);
            text.push(sym);
            return Some(text);
        }
        let cand = self.focus_candidates(engine, &syls, index + 1).into_iter().nth(index)?;
        // nothing is learned yet: only what is still chosen at commit time
        let end = f + cand.len;
        self.pins.retain(|p| p.0 + p.1 <= f || p.0 >= end);
        self.pins.push((f, cand.len, cand.word));
        self.pins.sort_by_key(|p| p.0);
        self.focus = None;
        // go on with the next word the user hasn't chosen
        if end < syls.len() && !self.pins.iter().any(|p| p.0 == end) {
            self.focus = Some(end);
        }
        let covered: usize = self.pins.iter().map(|p| p.1).sum();
        if covered == syls.len() && pending.is_none() {
            Some(self.finish(engine, &syls))
        } else {
            None
        }
    }

    /// Forget learned candidate `index` at the focus. True if something was removed.
    pub fn forget(&mut self, engine: &mut Engine, index: usize) -> bool {
        if self.symbols.is_some() {
            return false;
        }
        let (syls, _) = self.parse(engine);
        let (f, _) = self.focus_span(&syls);
        let Some(cand) = self.focus_candidates(engine, &syls, index + 1).into_iter().nth(index) else { return false };
        let removed = engine.forget(&cand.word, &syls[f..f + cand.len]);
        if removed {
            self.pins.retain(|p| !(p.0 == f && p.2 == cand.word));
        }
        removed
    }

    /// Commit the conversion (with the user's choices).
    pub fn commit(&mut self, engine: &mut Engine) -> String {
        if let Some(buf) = self.symbols.take() {
            self.cancel();
            return buf;
        }
        let (syls, pending) = self.parse(engine);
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
        self.cancel();
        out
    }

    fn finish(&mut self, engine: &mut Engine, syls: &[Syllable]) -> String {
        let segs = engine.convert_with(syls, &self.pins, &[]);
        let text: String = segs.iter().map(|c| c.word.as_str()).collect();
        // Learn the words still chosen now (a wrong pick that was changed again is not
        // learned). Words the user picked one after another also become one phrase
        // (課 + 金 → 課金), so it comes out whole next time. Never the whole sentence.
        for (start, len, word) in &self.pins {
            engine.learn(word, &syls[*start..start + len]);
        }
        let mut i = 0;
        while i < self.pins.len() {
            let mut j = i + 1;
            while j < self.pins.len() && self.pins[j].0 == self.pins[j - 1].0 + self.pins[j - 1].1 {
                j += 1;
            }
            let (start, end) = (self.pins[i].0, self.pins[j - 1].0 + self.pins[j - 1].1);
            if j - i > 1 && end - start <= MAX_PHRASE {
                let phrase: String = self.pins[i..j].iter().map(|p| p.2.as_str()).collect();
                engine.learn(&phrase, &syls[start..end]);
            }
            i = j;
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
    fn fixing_one_word_does_not_learn_the_sentence() {
        let mut e = engine();
        let mut s = Session::new();
        type_keys(&mut s, &e, "womztm"); // 我每天
        s.move_focus(&e, -1);
        s.move_focus(&e, -1);
        s.move_focus(&e, 1);
        let i = s.candidates(&e, 9).iter().position(|c| c == "美").unwrap();
        s.select(&mut e, i);
        let text = s.commit(&mut e);
        assert_eq!(text.chars().nth(1), Some('美'));
        let sylls = e.scheme.parse("womztm").unwrap();
        let k: Vec<String> = sylls.iter().map(|x| x.zhuyin.clone()).collect();
        assert_eq!(e.user.count(&text, &k), 0, "whole sentence must not be learned");
    }

    #[test]
    fn first_candidate_is_the_automatic_choice() {
        let mut e = engine();
        let mut s = Session::new();
        type_keys(&mut s, &e, "womztm"); // 我每天
        s.move_focus(&e, -1);
        s.move_focus(&e, -1);
        s.move_focus(&e, 1);
        let (start, len) = s.focus_range(&e).unwrap();
        let auto: String = s.preedit(&e).chars().skip(start).take(len).collect();
        assert_eq!(s.candidates(&e, 9)[0], auto, "the word shown comes first");
        // a wrong pick, then the first candidate brings the automatic word back
        let i = s.candidates(&e, 9).iter().position(|c| c == "美").unwrap();
        s.select(&mut e, i);
        s.move_focus(&e, -1);
        while s.focus_range(&e).unwrap().0 != start {
            s.move_focus(&e, 1);
        }
        assert_eq!(s.candidates(&e, 9)[0], auto);
        s.select(&mut e, 0);
        let text = s.commit(&mut e);
        assert_eq!(text.chars().skip(start).take(len).collect::<String>(), auto);
        // the wrong pick was not learned
        let k: Vec<String> = e.scheme.parse("mz").unwrap().iter().map(|x| x.zhuyin.clone()).collect();
        assert_eq!(e.user.count("美", &k), 0);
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
    fn arrows_fix_a_word_in_the_middle() {
        let mut e = engine();
        let mut s = Session::new();
        type_keys(&mut s, &e, "womztm"); // 我每天
        let before = s.preedit(&e);
        assert!(s.move_focus(&e, -1)); // back from 天 … to the previous word
        s.move_focus(&e, -1);
        s.move_focus(&e, -1);
        assert_eq!(s.focus_range(&e), Some((0, 1)));
        s.move_focus(&e, 1);
        let (start, _) = s.focus_range(&e).unwrap();
        assert_eq!(start, 1);
        let cands = s.candidates(&e, 9);
        let i = cands.iter().position(|c| c == "美").expect("美 offered at the focus");
        assert_eq!(s.select(&mut e, i), None);
        let after = s.preedit(&e);
        assert_ne!(before, after);
        assert_eq!(after.chars().nth(1), Some('美'));
        assert_eq!(s.commit(&mut e), after);
    }

    #[test]
    fn forget_removes_a_learned_word() {
        let mut e = engine();
        let mut s = Session::new();
        type_keys(&mut s, &e, "vs");
        let i = s.candidates(&e, 9).iter().position(|c| c == "鐘").unwrap();
        s.select(&mut e, i);
        type_keys(&mut s, &e, "vs");
        assert_eq!(s.candidates(&e, 9)[0], "鐘");
        assert!(s.forget(&mut e, 0));
        assert_ne!(s.candidates(&e, 9)[0], "鐘");
        assert!(!s.forget(&mut e, 0)); // 中 was never learned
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
    fn zhuyin_mode_types_symbol_by_symbol() {
        let (scheme, _) = Scheme::compile(&crate::preset("zhuyin").unwrap());
        let mut e = Engine::new(scheme, Dictionary::from_tsv(crate::SAMPLE_DICT_TSV).unwrap(), UserDict::default());
        let mut s = Session::new();
        type_keys(&mut s, &e, "5j/"); // ㄓㄨㄥ
        assert!(s.input(&e, ' ')); // space = first tone while the syllable has none
        assert!(!s.input(&e, ' ')); // then it's not a key: the shell commits
        type_keys(&mut s, &e, "jp6"); // ㄨㄣˊ
        assert_eq!(s.preedit(&e), "中文");
        assert!(s.backspace(&e)); // a syllable with its tone goes whole
        type_keys(&mut s, &e, "jp");
        assert!(s.backspace(&e)); // without a tone: one symbol
        assert_eq!(s.raw_keys(), "5j/ j");
        type_keys(&mut s, &e, "p6");
        assert_eq!(s.commit(&mut e), "中文");
    }

    #[test]
    fn commit_raw_returns_letters() {
        let e = engine();
        let mut s = Session::new();
        type_keys(&mut s, &e, "vswf");
        assert_eq!(s.commit_raw(), "vswf");
    }
}
