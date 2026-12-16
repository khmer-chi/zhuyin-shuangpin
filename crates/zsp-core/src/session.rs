//! Typing session: the state of one composition, independent of any platform.
//!
//! Keys go in one at a time; the session keeps the raw keys, the words the user
//! chose anywhere in the sentence (pins) and a focus (the word ← → moved to), and
//! produces the preedit text, the candidate list and the final committed text.
//!
//! The preedit shows Zhuyin until a word is chosen: only chosen words appear as
//! characters. The first candidate is the automatic conversion of everything from the
//! focus on, so the sentence the keyboard would commit is visible before Space.
//!
//! Typing ` enters symbol mode: following keys are read as the 大千 keyboard and
//! produce Zhuyin symbols themselves (` 1 q a → ㄅㄆㄇ).

use crate::engine::{Candidate, Engine};
use crate::scheme::{daqian_symbol, ParseError, Syllable};

/// Longest phrase (in syllables) learned from consecutive picks.
const MAX_PHRASE: usize = 6;

/// Key that starts symbol mode.
pub const SYMBOL_KEY: char = '`';

/// A chosen word: (first syllable, syllables covered, word, picked by the user).
/// Words accepted with the sentence candidate are chosen but not learned.
type Pin = (usize, usize, String, bool);
/// A word in the sentence: (first syllable, syllables covered, word).
type Word = (usize, usize, String);
/// Characters left when the end of their word was deleted: (first syllable, characters,
/// the syllable deleted right after them).
type Fixed = (usize, Vec<char>, Syllable);
/// A learned word that goes on from what was typed: (first syllable, word, its syllables).
type Completion = (usize, String, Vec<String>);
/// At most this many learned words are offered to go on from what was typed.
const MAX_COMPLETIONS: usize = 1;
/// Only words picked this many times are offered to go on from what was typed.
const MIN_PICKS_TO_GO_ON: u32 = 2;

/// Candidates offered besides the base ones.
#[derive(Default)]
struct Extras {
    /// ？ or ！ after the first candidate
    mark: Option<char>,
    /// learned words going on from what was typed (or finishing a dangling first key),
    /// after the first candidate and the mark: the first candidate never moves
    after: Vec<Completion>,
}

/// Where a candidate comes from.
enum Slot {
    Completion(Completion),
    /// the first base candidate plus ？ or ！
    Mark(char),
    /// a candidate of `base_candidates`
    Base(usize),
}

/// The words of `before` (how `old` read) that are still there when only `new` is left,
/// the last one cut short if need be. When nothing but a tone (or a dangling key) was
/// deleted, only the word that tone belongs to is chosen again: it can still be the same.
fn words_left(old: &[Syllable], before: &[Word], new: &[Syllable]) -> Vec<Word> {
    if new.len() >= old.len() && new.iter().zip(old).all(|(a, b)| a.zhuyin == b.zhuyin) {
        let same = new.iter().zip(old).take_while(|(a, b)| a.tone == b.tone).count();
        return before.iter().filter(|w| w.0 + w.1 <= same).cloned().collect();
    }
    let same = new
        .iter()
        .zip(old)
        .take_while(|(a, b)| a.zhuyin == b.zhuyin && (a.tone == b.tone || a.tone.is_none()))
        .count();
    let mut out = Vec::new();
    for (start, len, word) in before.iter().filter(|w| w.0 < same) {
        let left = (same - start).min(*len);
        if left == *len {
            out.push((*start, *len, word.clone()));
        } else if word.chars().count() == *len {
            out.push((*start, left, word.chars().take(left).collect()));
        }
    }
    out
}

/// The characters left of the last word in `before` when its end, and nothing else, was
/// deleted down to `left` syllables.
fn cut_word(old: &[Syllable], before: &[Word], left: usize) -> Option<Fixed> {
    let (start, len, word) = before.last()?;
    if !(*start < left && left < start + len) || start + len != old.len() || word.chars().count() != *len {
        return None;
    }
    Some((*start, word.chars().take(left - start).collect(), old[left].clone()))
}

/// Typed again after a mistake: the first or the last key is the same.
fn typed_again(engine: &Engine, a: &Syllable, b: &Syllable) -> bool {
    match (engine.scheme.keys_for(&a.zhuyin), engine.scheme.keys_for(&b.zhuyin)) {
        (Some(a), Some(b)) => a.chars().next() == b.chars().next() || a.chars().last() == b.chars().last(),
        _ => a.zhuyin == b.zhuyin,
    }
}

/// Syllables as Zhuyin with the tone typed, one space between them: ㄓㄨㄥ ㄨㄣˊ.
fn zhuyin_keys(syls: &[Syllable]) -> Vec<String> {
    syls.iter().map(|s| s.zhuyin.clone()).collect()
}

fn zhuyin_text(syls: &[Syllable]) -> String {
    let parts: Vec<String> = syls
        .iter()
        .map(|s| {
            let mark = match s.tone {
                Some(2) => "ˊ",
                Some(3) => "ˇ",
                Some(4) => "ˋ",
                Some(5) => "˙",
                _ => "",
            };
            format!("{}{mark}", s.zhuyin)
        })
        .collect();
    parts.join(" ")
}

#[derive(Default, Debug, Clone)]
pub struct Session {
    keys: String,
    /// words the user chose, sorted by position, never overlapping
    pins: Vec<Pin>,
    /// syllable position whose candidates are offered; None = first position not pinned
    focus: Option<usize>,
    /// Some while in symbol mode: the symbols typed so far
    symbols: Option<String>,
    /// the user moved the focus with ← →: only then is the focused word highlighted
    navigated: bool,
    /// Words that stay as they were while deleting: people type 麒麟 and delete 麟 to get
    /// 麒. They stand in for the automatic choice until typing goes on: not picks, so
    /// never learned, and a pick over them wins.
    kept: Vec<Word>,
    /// Of those, the characters of a word cut short stay when typing goes on too, in
    /// whatever word fits there (see `fixed_now`).
    fixed: Vec<Fixed>,
    /// what was typed, and how it read, before the first of the deletions in a row
    before: Option<(Vec<Syllable>, Vec<Word>)>,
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

    /// True when the next key is a final: a first key was typed and waits for its
    /// second. Keyboards show only the finals on the keys then, otherwise the initials.
    pub fn awaiting_final(&self, engine: &Engine) -> bool {
        self.symbols.is_none() && self.parse(engine).1.is_some()
    }

    /// Complete syllables plus a dangling first key, if any.
    fn parse(&self, engine: &Engine) -> (Vec<Syllable>, Option<char>) {
        parse_partial(engine, &self.keys).unwrap_or_default()
    }

    /// `pins` as the engine takes them, with the kept words they leave room for.
    fn engine_pins<'a>(&self, pins: impl IntoIterator<Item = &'a Pin>) -> Vec<Word> {
        let mut out: Vec<Word> = pins.into_iter().map(|p| (p.0, p.1, p.2.clone())).collect();
        let chosen = out.len();
        for k in &self.kept {
            if out[..chosen].iter().all(|p| p.0 + p.1 <= k.0 || k.0 + k.1 <= p.0) {
                out.push(k.clone());
            }
        }
        out
    }

    /// The characters that must stay: not when what was deleted after them is typed again
    /// (that was a typing mistake, not a way to get 麒), nor when the next syllable makes a
    /// word with them by itself (甜點 without 點, then ㄑㄧ: 天氣), nor with a tone they
    /// don't have.
    fn fixed_now(&self, engine: &Engine, syls: &[Syllable]) -> Vec<(usize, char)> {
        let mut out = Vec::new();
        if self.fixed.is_empty() {
            return out;
        }
        let free = engine.convert_with(syls, &self.engine_pins(&self.pins), &[]);
        let joined = |at: usize| {
            let mut pos = 0;
            free.iter().any(|c| {
                pos += c.len;
                pos - c.len < at && at < pos
            })
        };
        for (start, chars, deleted) in &self.fixed {
            let end = start + chars.len();
            if syls.get(end).is_some_and(|s| typed_again(engine, s, deleted)) || joined(end) {
                continue;
            }
            let here = chars.iter().enumerate().map(|(i, &c)| (start + i, c));
            out.extend(here.filter(|&(p, c)| syls.get(p).is_some_and(|s| s.tone.is_none() || engine.reads(c, s))));
        }
        out
    }

    /// The conversion with these pins and the characters that stay after deleting.
    fn convert<'a>(
        &self,
        engine: &Engine,
        syls: &[Syllable],
        pins: impl IntoIterator<Item = &'a Pin>,
        breaks: &[usize],
    ) -> Vec<Candidate> {
        engine.convert_fixed(syls, &self.engine_pins(pins), &self.fixed_now(engine, syls), breaks)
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
        self.convert(engine, syls, &self.pins, &[f])
    }

    /// The preedit and the focused part of it (UTF-16 start, length): chosen words as
    /// characters, everything else as Zhuyin, then the label of a dangling first key.
    fn display(&self, engine: &Engine) -> (String, Option<(usize, usize)>) {
        if let Some(buf) = &self.symbols {
            return (if buf.is_empty() { SYMBOL_KEY.to_string() } else { buf.clone() }, None);
        }
        let (syls, pending) = self.parse(engine);
        let f = self.focus_at(syls.len());
        let mut out = String::new();
        let mut focus = None;
        let mut pos = 0;
        let mut after_zhuyin = false;
        let mut push = |out: &mut String, piece: &str, zhuyin: bool| {
            if zhuyin && after_zhuyin {
                out.push(' ');
            }
            after_zhuyin = zhuyin;
            let start = out.encode_utf16().count();
            out.push_str(piece);
            (start, piece.encode_utf16().count())
        };
        for c in self.segments(engine, &syls) {
            let chosen = self.pins.iter().any(|p| p.0 == pos && p.1 == c.len);
            let piece = if chosen { c.word } else { zhuyin_text(&syls[pos..pos + c.len]) };
            let range = push(&mut out, &piece, !chosen);
            if pos == f {
                focus = Some(range);
            }
            pos += c.len;
        }
        if let Some(k) = pending {
            let range = push(&mut out, &engine.scheme.first_key_label(k), true);
            focus = focus.or(Some(range));
        }
        (out, focus)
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
        // what was deleted may have been a mistake: choose again with what comes now, but
        // for the characters in `fixed`
        self.kept.clear();
        self.before = None;
        // typing goes on at the end
        self.focus = None;
        self.navigated = false;
        true
    }

    pub fn backspace(&mut self, engine: &Engine) -> bool {
        if let Some(buf) = &mut self.symbols {
            if buf.pop().is_none() {
                self.symbols = None;
            }
            return true;
        }
        // One key at a time: the preedit shows Zhuyin, so deleting the final leaves the
        // initial, and a tone goes on its own.
        if self.keys.is_empty() {
            return false;
        }
        let (old, words) = self.before.take().unwrap_or_else(|| {
            let (syls, _) = self.parse(engine);
            let mut pos = 0;
            let words = self.segments(engine, &syls).into_iter().map(|c| {
                pos += c.len;
                (pos - c.len, c.len, c.word)
            });
            let words = words.collect();
            (syls, words)
        });
        let (last, _) = self.parse(engine);
        self.keys.pop();
        let (syls, _) = self.parse(engine);
        // a pick goes when its syllables do, also when one only got shorter (注音: ㄒㄧㄢ → ㄒㄧ)
        let same = syls.iter().zip(&last).take_while(|(a, b)| a.zhuyin == b.zhuyin).count();
        self.pins.retain(|p| p.0 + p.1 <= same);
        self.kept = words_left(&old, &words, &syls);
        self.fixed.retain(|f| f.0 + f.1.len() <= same);
        if let Some(cut) = cut_word(&old, &words, syls.len()) {
            self.fixed.retain(|f| f.0 + f.1.len() <= cut.0);
            self.fixed.push(cut);
        }
        // not the user's own picks: picking the first candidate must still undo those
        let pins = &self.pins;
        self.kept.retain(|k| pins.iter().all(|p| p.0 + p.1 <= k.0 || k.0 + k.1 <= p.0));
        self.before = Some((old, words));
        self.focus = None;
        self.navigated = false;
        true
    }

    pub fn cancel(&mut self) {
        self.keys.clear();
        self.pins.clear();
        self.kept.clear();
        self.fixed.clear();
        self.before = None;
        self.focus = None;
        self.symbols = None;
        self.navigated = false;
    }

    /// Text shown inline while composing: Zhuyin, with the words already chosen as
    /// characters.
    pub fn preedit(&self, engine: &Engine) -> String {
        self.display(engine).0
    }

    /// The focused word inside `preedit`, as (start, len) in UTF-16 code units. Only
    /// once the user has moved with ← →: while typing, the first candidate is the
    /// whole sentence, so highlighting one word would suggest it replaces only that.
    pub fn focus_range(&self, engine: &Engine) -> Option<(usize, usize)> {
        if !self.navigated {
            return None;
        }
        self.display(engine).1
    }

    /// What Space would commit now: the conversion with the words chosen so far.
    pub fn conversion(&self, engine: &Engine) -> String {
        if let Some(buf) = &self.symbols {
            return buf.clone();
        }
        let (syls, _) = self.parse(engine);
        self.segments(engine, &syls).into_iter().map(|c| c.word).collect()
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
        self.navigated = true;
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
        let others = self.pins.iter().filter(|p| p.0 != f);
        let auto = self.convert(engine, syls, others, &[f]).into_iter().scan(0, |pos, c| {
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

    /// The automatic conversion of the focused span (up to the next chosen word) as
    /// (first syllable, word) pairs, when it is more than one word. Offered as the
    /// first candidate.
    /// Word candidate `index` as listed by `candidates` after the sentence: words that read the same
    /// as the sentence are left out there, so they must be skipped here too.
    fn word_after_sentence(&self, engine: &Engine, syls: &[Syllable], sentence: &str, index: usize) -> Option<Candidate> {
        self.focus_candidates(engine, syls, index + 2).into_iter().filter(|c| c.word != sentence).nth(index)
    }

    fn sentence(&self, engine: &Engine, syls: &[Syllable]) -> Option<Vec<(usize, Candidate)>> {
        let (f, span) = self.focus_span(syls);
        let end = f + span.len();
        let others = self.pins.iter().filter(|p| p.0 != f);
        let mut pos = 0;
        let mut out = Vec::new();
        for c in self.convert(engine, syls, others, &[f]) {
            let len = c.len;
            if pos >= f && pos + len <= end {
                out.push((pos, c));
            }
            pos += len;
        }
        (out.len() > 1).then_some(out)
    }

    /// Candidates for the focused position: learned words that finish the dangling first
    /// key, the sentence from the focus on (if it is longer than one word), the sentence
    /// with ？ or ！ when it ends in a particle like 嗎 or 啊, learned words that go on
    /// from what was typed (台中 → 台中市), then the words at the focus.
    pub fn candidates(&self, engine: &Engine, limit: usize) -> Vec<String> {
        let base = self.base_candidates(engine, limit);
        let x = self.extras(engine, base.first().map(String::as_str));
        let mut list: Vec<String> = Vec::new();
        let mut rest = base.into_iter();
        if let Some(first) = rest.next() {
            if let Some(m) = x.mark {
                list.push(format!("{first}{m}"));
                list.insert(list.len() - 1, first);
            } else {
                list.push(first);
            }
            list.extend(x.after.into_iter().map(|c| c.1));
        }
        list.extend(rest);
        list.truncate(limit);
        list
    }

    /// What is offered besides the base candidates.
    fn extras(&self, engine: &Engine, first: Option<&str>) -> Extras {
        let mut x = Extras::default();
        if self.symbols.is_some() {
            return x;
        }
        let (syls, pending) = self.parse(engine);
        let (f, span) = self.focus_span(&syls);
        if span.is_empty() || f + span.len() != syls.len() {
            return x;
        }
        if pending.is_none() {
            x.mark = first.and_then(|w| self.closing_mark(engine, &syls, w));
        }
        // not while the user is fixing an earlier word with ← →
        if !self.navigated {
            // 新北 + ㄕ → 新北市 (one syllable typed is enough: 你 + ㄏ → 你好);
            // 台中 → 台中市 (two at least, or every word would offer one)
            let min_typed = if pending.is_some() { 1 } else { 2 };
            x.after = self.continuations(engine, &syls, pending, min_typed);
            x.after.retain(|c| Some(c.1.as_str()) != first);
        }
        x
    }

    /// Learned words that begin with the last `min_typed` or more syllables typed (in the
    /// focused span) and go on past them; with a dangling first key, the next syllable
    /// must start with it. The longest match first, then the most picked.
    fn continuations(&self, engine: &Engine, syls: &[Syllable], pending: Option<char>, min_typed: usize) -> Vec<Completion> {
        let (_, span) = self.focus_span(syls);
        let typed = zhuyin_keys(syls);
        let mut found: Vec<(usize, u32, Completion)> = Vec::new();
        // a word picked once is often two picks that were merged (我們 + 藥用什麼), not a
        // word the user means to type again
        for (word, keys, count) in engine.user.entries().into_iter().filter(|e| e.2 >= MIN_PICKS_TO_GO_ON) {
            for m in min_typed..keys.len().min(span.len() + 1) {
                if let Some(k) = pending {
                    if engine.scheme.first_key_of(&keys[m]) != Some(k) {
                        continue;
                    }
                }
                let start = syls.len() - m;
                if keys[..m] == typed[start..] {
                    found.push((m, count, (start, word.clone(), keys.clone())));
                }
            }
        }
        found.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)).then(a.2 .2.len().cmp(&b.2 .2.len())));
        let mut out: Vec<Completion> = Vec::new();
        for (_, _, c) in found {
            if out.len() == MAX_COMPLETIONS {
                break;
            }
            // only what picking it can type (a word learned with another scheme may not be)
            if !out.iter().any(|o| o.1 == c.1) && self.completion_keys(engine, &c).is_some() {
                out.push(c);
            }
        }
        out
    }

    /// The keys that type all of a completion's syllables, if parsing them gives exactly
    /// those (注音 runs ㄒㄧ + ㄢ together as ㄒㄧㄢ: such a word is not offered).
    fn completion_keys(&self, engine: &Engine, c: &Completion) -> Option<String> {
        let (start, _, keys) = c;
        let (syls, pending) = self.parse(engine);
        let rest: String = keys.get(syls.len() - start..)?.iter().map(|z| engine.scheme.keys_for(z)).collect::<Option<_>>()?;
        let mut typed = self.keys.clone();
        if pending.is_some() {
            typed.pop();
        }
        typed.push_str(&rest);
        let (got, dangling) = parse_partial(engine, &typed)?;
        let want = syls[..*start].iter().map(|s| s.zhuyin.as_str()).chain(keys.iter().map(String::as_str));
        (dangling.is_none() && got.len() == start + keys.len() && got.iter().map(|s| s.zhuyin.as_str()).eq(want)).then_some(typed)
    }

    /// ？ when `first` (the first base candidate) ends in a question particle, ！ when it
    /// ends in an exclamation one, and picking it would commit everything.
    fn closing_mark(&self, engine: &Engine, syls: &[Syllable], first: &str) -> Option<char> {
        let mark = match first.chars().last()? {
            '嗎' | '呢' | '吗' => '？',
            '啊' | '呀' | '啦' | '哇' | '喔' | '耶' | '唷' | '囉' | '欸' => '！',
            _ => return None,
        };
        let (f, span) = self.focus_span(syls);
        let before: usize = self.pins.iter().filter(|p| p.0 < f).map(|p| p.1).sum();
        if before != f || f + span.len() != syls.len() {
            return None;
        }
        // the sentence covers the span; a single word must too
        let fits = self.sentence(engine, syls).is_some()
            || self.focus_candidates(engine, syls, 1).first().is_some_and(|c| c.len == span.len());
        fits.then_some(mark)
    }

    /// Where candidate `index` comes from.
    fn locate(&self, engine: &Engine, index: usize) -> Slot {
        let base = self.base_candidates(engine, 1);
        let mut x = self.extras(engine, base.first().map(String::as_str));
        let i = index;
        if i == 0 || base.is_empty() {
            return Slot::Base(i);
        }
        let mut i = i - 1;
        if let Some(m) = x.mark {
            if i == 0 {
                return Slot::Mark(m);
            }
            i -= 1;
        }
        if i < x.after.len() {
            return Slot::Completion(x.after.swap_remove(i));
        }
        Slot::Base(i - x.after.len() + 1)
    }

    fn base_candidates(&self, engine: &Engine, limit: usize) -> Vec<String> {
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
        let words = self.focus_candidates(engine, &syls, limit).into_iter().map(|c| c.word);
        match self.sentence(engine, &syls) {
            Some(sent) if limit > 0 => {
                let first: String = sent.into_iter().map(|(_, c)| c.word).collect();
                let mut list = vec![first.clone()];
                list.extend(words.filter(|w| *w != first).take(limit - 1));
                list
            }
            _ => words.collect(),
        }
    }

    /// What each of `candidates(engine, limit)` is: b's' the whole sentence (picking it
    /// learns nothing), b'l' a word the user taught, b'w' any other word or symbol.
    pub fn candidate_kinds(&self, engine: &Engine, limit: usize) -> Vec<u8> {
        let base = self.base_candidates(engine, limit);
        let x = self.extras(engine, base.first().map(String::as_str));
        let mut kinds: Vec<u8> = Vec::new();
        let mut rest = self.base_kinds(engine, limit).into_iter();
        if let Some(first) = rest.next() {
            kinds.push(first);
            if x.mark.is_some() {
                kinds.push(b'w');
            }
            kinds.extend(std::iter::repeat_n(b'l', x.after.len()));
        }
        kinds.extend(rest);
        kinds.truncate(limit);
        kinds
    }

    fn base_kinds(&self, engine: &Engine, limit: usize) -> Vec<u8> {
        let list = self.base_candidates(engine, limit);
        if self.symbols.is_some() || list.is_empty() {
            return vec![b'w'; list.len()];
        }
        let (syls, _) = self.parse(engine);
        let (f, span) = self.focus_span(&syls);
        if span.is_empty() {
            return vec![b'w'; list.len()];
        }
        let sentence = self.sentence(engine, &syls).map(|s| s.into_iter().map(|(_, c)| c.word).collect::<String>());
        let words = self.focus_candidates(engine, &syls, limit + 1);
        list.iter()
            .enumerate()
            .map(|(i, w)| {
                if i == 0 && sentence.as_deref() == Some(w.as_str()) {
                    return b's';
                }
                let learned = words.iter().any(|c| {
                    &c.word == w && engine.user.count(&c.word, &zhuyin_keys(&syls[f..f + c.len])) > 0
                });
                if learned { b'l' } else { b'w' }
            })
            .collect()
    }

    /// Which of `keys` `input` would take now: after a first key, only the second keys
    /// that make a syllable with it. Keyboards dim the others.
    pub fn accepted_keys(&self, engine: &Engine, keys: &str) -> String {
        keys.chars()
            .filter(|&k| {
                let mut s = self.clone();
                s.input(engine, k)
            })
            .collect()
    }

    /// The conversion as it would be committed, and the focused word in it (UTF-16 start,
    /// len), then the label of a dangling first key. For inline display that shows
    /// characters rather than Zhuyin (the Mac's composition), like the system Zhuyin IME.
    pub fn inline(&self, engine: &Engine) -> (String, Option<(usize, usize)>) {
        if let Some(buf) = &self.symbols {
            return (if buf.is_empty() { SYMBOL_KEY.to_string() } else { buf.clone() }, None);
        }
        let (syls, pending) = self.parse(engine);
        let f = self.focus_at(syls.len());
        let mut out = String::new();
        let mut focus = None;
        let mut pos = 0;
        for c in self.segments(engine, &syls) {
            let start = out.encode_utf16().count();
            out.push_str(&c.word);
            if pos == f {
                focus = Some((start, c.word.encode_utf16().count()));
            }
            pos += c.len;
        }
        if let Some(k) = pending {
            let start = out.encode_utf16().count();
            let label = engine.scheme.first_key_label(k);
            out.push_str(&label);
            focus = focus.or(Some((start, label.encode_utf16().count())));
        }
        (out, focus)
    }

    /// Pick candidate `index` for the focused position. Returns the text to commit
    /// once every syllable has been chosen by the user.
    pub fn select(&mut self, engine: &mut Engine, index: usize) -> Option<String> {
        if self.symbols.is_some() {
            return None;
        }
        // deleting after a pick starts from how it reads then
        self.before = None;
        match self.locate(engine, index) {
            Slot::Base(i) => self.select_base(engine, i),
            Slot::Mark(m) => self.select_base(engine, 0).map(|mut t| {
                t.push(m);
                t
            }),
            Slot::Completion((start, word, keys)) => {
                // type the rest of the word, then take it and commit
                self.keys = self.completion_keys(engine, &(start, word.clone(), keys.clone()))?;
                let (syls, _) = self.parse(engine);
                self.pins.retain(|p| p.0 + p.1 <= start);
                self.pins.push((start, keys.len(), word, true));
                Some(self.finish(engine, &syls))
            }
        }
    }

    fn select_base(&mut self, engine: &mut Engine, index: usize) -> Option<String> {
        let (syls, pending) = self.parse(engine);
        let (f, span) = self.focus_span(&syls);
        if span.is_empty() {
            let sym = *engine.scheme.first_key_symbols(pending?).get(index)?;
            let mut text = self.finish(engine, &syls);
            text.push(sym);
            return Some(text);
        }
        let mut end = None;
        let mut sentence_text = None;
        if let Some(sent) = self.sentence(engine, &syls) {
            if index == 0 {
                // the whole sentence: chosen, but these are the keyboard's own words, not learned
                let e = f + span.len();
                self.pins.retain(|p| p.0 + p.1 <= f || p.0 >= e);
                self.pins.extend(sent.into_iter().map(|(pos, c)| (pos, c.len, c.word, false)));
                end = Some(e);
            } else {
                sentence_text = Some(sent.into_iter().map(|(_, c)| c.word).collect::<String>());
            }
        }
        let end = match end {
            Some(e) => e,
            None => {
                let cand = match &sentence_text {
                    Some(t) => self.word_after_sentence(engine, &syls, t, index - 1)?,
                    None => self.focus_candidates(engine, &syls, index + 1).into_iter().nth(index)?,
                };
                // nothing is learned yet: only what is still chosen at commit time
                let e = f + cand.len;
                self.pins.retain(|p| p.0 + p.1 <= f || p.0 >= e);
                self.pins.push((f, cand.len, cand.word, true));
                e
            }
        };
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
        match self.locate(engine, index) {
            Slot::Base(i) => self.forget_base(engine, i),
            Slot::Mark(_) => false,
            Slot::Completion((_, word, keys)) => {
                let syls: Vec<Syllable> = keys.into_iter().map(|zhuyin| Syllable { zhuyin, tone: None }).collect();
                engine.forget(&word, &syls)
            }
        }
    }

    fn forget_base(&mut self, engine: &mut Engine, index: usize) -> bool {
        let (syls, _) = self.parse(engine);
        let (f, _) = self.focus_span(&syls);
        let cand = match self.sentence(engine, &syls) {
            Some(sent) => {
                // the sentence is not a learned word
                let Some(i) = index.checked_sub(1) else { return false };
                let text: String = sent.into_iter().map(|(_, c)| c.word).collect();
                self.word_after_sentence(engine, &syls, &text, i)
            }
            None => self.focus_candidates(engine, &syls, index + 1).into_iter().nth(index),
        };
        let Some(cand) = cand else { return false };
        let removed = engine.forget(&cand.word, &syls[f..f + cand.len]);
        if removed {
            self.kept.retain(|k| !(k.0 == f && k.2 == cand.word));
            self.fixed.retain(|x| x.0 + x.1.len() <= f || f + cand.len <= x.0);
            self.before = None;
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
        let segs = self.convert(engine, syls, &self.pins, &[]);
        let text: String = segs.iter().map(|c| c.word.as_str()).collect();
        // Learn the words the user picked that are still chosen now (a wrong pick that
        // was changed again is not learned). Words picked one after another also become
        // one phrase (課 + 金 → 課金), so it comes out whole next time. Never the whole
        // sentence, nor words accepted with it.
        let picked: Vec<&Pin> = self.pins.iter().filter(|p| p.3).collect();
        for (start, len, word, _) in &picked {
            engine.learn(word, &syls[*start..start + len]);
        }
        let mut i = 0;
        while i < picked.len() {
            let mut j = i + 1;
            while j < picked.len() && picked[j].0 == picked[j - 1].0 + picked[j - 1].1 {
                j += 1;
            }
            let (start, end) = (picked[i].0, picked[j - 1].0 + picked[j - 1].1);
            if j - i > 1 && end - start <= MAX_PHRASE {
                let phrase: String = picked[i..j].iter().map(|p| p.2.as_str()).collect();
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
        assert_eq!(s.preedit(&e), "ㄓㄨㄥ ㄨㄣ");
        assert_eq!(s.conversion(&e), "中文");
        assert_eq!(s.commit(&mut e), "中文");
        assert!(!s.is_composing());
    }

    #[test]
    fn shows_pending_first_key() {
        let e = engine();
        let mut s = Session::new();
        type_keys(&mut s, &e, "vsw");
        assert_eq!(s.preedit(&e), "ㄓㄨㄥ ㄨ");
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
        assert_eq!(s.conversion(&e), "中道");
    }

    fn pick_word(e: &mut Engine, keys: &str, word: &str) {
        let mut s = Session::new();
        type_keys(&mut s, e, keys);
        let i = s.candidates(e, 20).iter().position(|w| w == word).unwrap();
        if s.select(e, i).is_none() {
            s.commit(e);
        }
    }

    #[test]
    fn a_learned_word_comes_before_its_last_syllable_is_done() {
        let mut e = engine();
        let mut s = Session::new();
        type_keys(&mut s, &e, "nih"); // ㄋㄧ + ㄏ…
        assert_ne!(s.candidates(&e, 9).first().map(String::as_str), Some("你好"));
        pick_word(&mut e, "nihk", "你好");
        // once is not enough: it may be two picks merged
        assert_ne!(s.candidates(&e, 9).first().map(String::as_str), Some("你好"));
        pick_word(&mut e, "nihk", "你好");
        // after the first candidate, which stays where it was
        let c = s.candidates(&e, 9);
        assert_eq!(c[1], "你好", "{c:?}");
        assert_ne!(c[0], "你好");
        assert_eq!(s.candidate_kinds(&e, 9)[1], b'l');
        assert_eq!(s.select(&mut e, 1).as_deref(), Some("你好"));
        assert!(!s.is_composing());
        // forgetting it there works too
        type_keys(&mut s, &e, "nih");
        assert!(s.forget(&mut e, 1));
        assert!(!s.candidates(&e, 9).contains(&"你好".to_string()));
    }

    #[test]
    fn only_completions_that_can_be_typed_are_offered() {
        let syl = |z: &[&str]| z.iter().map(|z| Syllable { zhuyin: z.to_string(), tone: None }).collect::<Vec<_>>();
        // 注音 runs ㄒㄧ + ㄢ together: 我西安 can't be typed after 我西, so it isn't offered
        let (scheme, _) = Scheme::compile(&crate::preset("zhuyin").unwrap());
        let mut e = Engine::new(scheme, Dictionary::from_tsv(crate::SAMPLE_DICT_TSV).unwrap(), UserDict::default());
        for _ in 0..2 {
            e.learn("我西安", &syl(&["ㄨㄛ", "ㄒㄧ", "ㄢ"]));
        }
        let mut s = Session::new();
        type_keys(&mut s, &e, "jivu");
        assert!(!s.candidates(&e, 9).contains(&"我西安".to_string()));
        for i in 0..s.candidates(&e, 9).len() {
            let mut t = s.clone();
            t.select(&mut e, i); // and nothing panics
        }
        // ㄌㄛ has no keys in 自然碼: 你好咯 (learned elsewhere) isn't offered either
        let mut e = engine();
        for _ in 0..2 {
            e.learn("你好咯", &syl(&["ㄋㄧ", "ㄏㄠ", "ㄌㄛ"]));
        }
        let mut s = Session::new();
        type_keys(&mut s, &e, "nihk");
        assert!(!s.candidates(&e, 9).contains(&"你好咯".to_string()));
    }

    #[test]
    fn closing_particles_offer_a_mark() {
        let mut e = engine();
        let mut s = Session::new();
        type_keys(&mut s, &e, "ma");
        assert_eq!(&s.candidates(&e, 9)[..2], ["嗎", "嗎？"]);
        assert_eq!(s.candidate_kinds(&e, 9).len(), s.candidates(&e, 9).len());
        assert_eq!(s.select(&mut e, 1).as_deref(), Some("嗎？"));
        type_keys(&mut s, &e, "nihkma");
        let c = s.candidates(&e, 9);
        assert_eq!(c[1], format!("{}？", c[0]));
        assert_eq!(s.select(&mut e, 1), Some(format!("{}？", c[0])));
        type_keys(&mut s, &e, "la");
        assert_eq!(&s.candidates(&e, 9)[..2], ["啦", "啦！"]);
        assert_eq!(s.select(&mut e, 1).as_deref(), Some("啦！"));
        // not offered when picking would leave words still to choose
        type_keys(&mut s, &e, "nih");
        assert!(!s.candidates(&e, 9).iter().any(|w| w.ends_with('？')));
    }

    #[test]
    fn characters_picked_often_do_not_break_words() {
        let mut e = engine();
        for _ in 0..50 {
            pick_word(&mut e, "wf", "問");
            pick_word(&mut e, "vs", "鐘");
        }
        let mut s = Session::new();
        type_keys(&mut s, &e, "vswf");
        assert_eq!(s.conversion(&e), "中文", "a word beats characters picked on their own");
    }

    #[test]
    fn a_learned_phrase_beats_its_learned_parts() {
        let mut e = engine();
        for _ in 0..50 {
            pick_word(&mut e, "wf", "問");
            pick_word(&mut e, "vs", "鐘");
        }
        // 中 then 聞, picked one after another: learned as the phrase 中聞
        let mut s = Session::new();
        type_keys(&mut s, &e, "vswf");
        let i = s.candidates(&e, 20).iter().position(|w| w == "中").unwrap();
        assert_eq!(s.select(&mut e, i), None);
        let i = s.candidates(&e, 20).iter().position(|w| w == "聞").unwrap();
        assert_eq!(s.select(&mut e, i).as_deref(), Some("中聞"));
        type_keys(&mut s, &e, "vswf");
        assert_eq!(s.conversion(&e), "中聞", "picked once, it comes first next time");
    }

    #[test]
    fn kinds_mark_the_sentence_and_learned_words() {
        let mut e = engine();
        pick_word(&mut e, "wf", "聞");
        let mut s = Session::new();
        type_keys(&mut s, &e, "womztm"); // 我每天: sentence first
        let k = s.candidate_kinds(&e, 9);
        assert_eq!(k[0], b's');
        assert!(k[1..].iter().all(|&c| c == b'w'));
        let mut s = Session::new();
        type_keys(&mut s, &e, "wf");
        let list = s.candidates(&e, 9);
        let k = s.candidate_kinds(&e, 9);
        let i = list.iter().position(|w| w == "聞").unwrap();
        assert_eq!(k[i], b'l');
        assert_eq!(k.iter().filter(|&&c| c == b'l').count(), 1);
    }

    #[test]
    fn accepted_keys_after_a_first_key() {
        let e = engine();
        let mut s = Session::new();
        let all = "abcdefghijklmnopqrstuvwxyz";
        assert!(s.accepted_keys(&e, all).len() > 15);
        type_keys(&mut s, &e, "b");
        let ok = s.accepted_keys(&e, all);
        assert!(ok.contains('z'), "ㄅㄟ"); // 北
        assert!(!ok.contains('r'), "b + r is not a syllable");
        assert_eq!(s.raw_keys(), "b", "checking keys changes nothing");
    }

    #[test]
    fn inline_shows_characters_and_the_focus() {
        let e = engine();
        let mut s = Session::new();
        type_keys(&mut s, &e, "vswf");
        assert_eq!(s.inline(&e).0, "中文");
        s.move_focus(&e, 1);
        let (text, focus) = s.inline(&e);
        assert_eq!(text, "中文");
        assert!(focus.is_some());
        type_keys(&mut s, &e, "v");
        assert!(s.inline(&e).0.starts_with("中文"));
    }

    #[test]
    fn learned_words_can_be_listed_and_reset() {
        let mut e = engine();
        pick_word(&mut e, "wf", "聞");
        let list = e.user.entries();
        assert!(list.iter().any(|(w, _, c)| w == "聞" && *c == 1));
        assert_eq!(e.user.forget_all(), list.len());
        assert!(e.user.entries().is_empty());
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
        s.move_focus(&e, 1); // to 每天
        let auto = s.candidates(&e, 9)[0].clone();
        assert_eq!(s.conversion(&e).chars().skip(1).collect::<String>(), auto, "the automatic word comes first");
        // a wrong pick, then the first candidate brings the automatic word back
        let i = s.candidates(&e, 9).iter().position(|c| c == "美").unwrap();
        s.select(&mut e, i);
        s.move_focus(&e, -1); // back from 天 to 美
        assert_eq!(s.candidates(&e, 9)[0], auto);
        s.select(&mut e, 0);
        let text = s.commit(&mut e);
        assert_eq!(text.chars().skip(1).collect::<String>(), auto);
        // the wrong pick was not learned
        let k: Vec<String> = e.scheme.parse("mz").unwrap().iter().map(|x| x.zhuyin.clone()).collect();
        assert_eq!(e.user.count("美", &k), 0);
    }

    #[test]
    fn preedit_shows_zhuyin_until_a_word_is_chosen() {
        let mut e = engine();
        let mut s = Session::new();
        type_keys(&mut s, &e, "vswf2"); // ㄓㄨㄥ ㄨㄣˊ
        assert_eq!(s.preedit(&e), "ㄓㄨㄥ ㄨㄣˊ");
        // focus on the first syllable when 中 and 文 are separate words
        let i = s.candidates(&e, 20).iter().position(|w| w == "中").unwrap();
        s.select(&mut e, i);
        assert_eq!(s.preedit(&e), "中ㄨㄣˊ");
        assert_eq!(s.focus_range(&e), None, "no highlight until ← → are used");
        s.move_focus(&e, 1); // already on the last word: stays on ㄨㄣˊ
        assert_eq!(s.focus_range(&e), Some((1, 3)));
        s.input(&e, 'b'); // typing on hides the highlight again
        assert_eq!(s.focus_range(&e), None);
    }

    #[test]
    fn sentence_comes_first_and_is_not_learned() {
        let mut e = engine();
        let mut s = Session::new();
        type_keys(&mut s, &e, "womztm"); // 我每天
        let sentence = s.conversion(&e);
        let cands = s.candidates(&e, 9);
        assert_eq!(cands[0], sentence);
        assert!(cands[1..].iter().all(|c| c != &sentence));
        assert_eq!(s.select(&mut e, 0).as_deref(), Some(sentence.as_str()));
        assert!(!s.is_composing());
        let k: Vec<String> = e.scheme.parse("womztm").unwrap().iter().map(|x| x.zhuyin.clone()).collect();
        assert_eq!(e.user.count(&sentence, &k), 0);
        let k: Vec<String> = e.scheme.parse("mztm").unwrap().iter().map(|x| x.zhuyin.clone()).collect();
        assert_eq!(e.user.count("每天", &k), 0, "words accepted with the sentence are not learned");
        // the sentence candidate cannot be forgotten
        type_keys(&mut s, &e, "womztm");
        assert!(!s.forget(&mut e, 0));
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
        assert!(s.backspace(&e)); // removes ㄣ: 中 + dangling ㄨ, pick still valid
        assert_eq!(s.preedit(&e), "中ㄨ");
        assert!(s.backspace(&e)); // removes ㄨ
        assert_eq!(s.preedit(&e), "中");
        assert!(s.backspace(&e)); // removes ㄨㄥ: the pick no longer fits and is dropped
        assert_eq!(s.preedit(&e), "ㄓ");
        assert!(s.backspace(&e));
        assert!(!s.is_composing());
    }

    /// ㄑㄧ alone is 其 here, ㄑㄧ ㄌㄧㄣ is 麒麟.
    fn qilin() -> Engine {
        let (scheme, _) = Scheme::compile(&crate::preset("ziranma").unwrap());
        let tsv = format!(
            "{}\n其\tㄑㄧˊ\t900\n麒\tㄑㄧˊ\t10\n林\tㄌㄧㄣˊ\t500\n麟\tㄌㄧㄣˊ\t10\n麒麟\tㄑㄧˊ ㄌㄧㄣˊ\t90000\n",
            crate::SAMPLE_DICT_TSV
        );
        Engine::new(scheme, Dictionary::from_tsv(&tsv).unwrap(), UserDict::default())
    }

    #[test]
    fn deleting_keeps_the_characters_before() {
        for keys in ["qiln", "qi2ln2"] {
            let mut e = qilin();
            let mut s = Session::new();
            type_keys(&mut s, &e, "qi");
            assert_eq!(s.conversion(&e), "其");
            s.cancel();
            type_keys(&mut s, &e, keys);
            assert_eq!(s.conversion(&e), "麒麟");
            while s.parse(&e).0.len() > 1 {
                assert!(s.backspace(&e));
                assert!(s.conversion(&e).starts_with('麒'), "{}", s.conversion(&e));
            }
            assert!(s.backspace(&e)); // the dangling ㄌ
            assert_eq!(s.conversion(&e), "麒");
            assert_eq!(s.inline(&e).0, "麒");
            assert_eq!(s.candidates(&e, 9)[0], "麒");
            assert_eq!(s.commit(&mut e), "麒");
            assert!(e.user.entries().is_empty(), "deleting is not a pick");
            // nothing is left over for the next word
            type_keys(&mut s, &e, "qi");
            assert_eq!(s.conversion(&e), "其");
        }
    }

    #[test]
    fn deleting_a_picked_word_keeps_its_first_character() {
        let mut e = qilin();
        let mut s = Session::new();
        type_keys(&mut s, &e, "qilnvs");
        let i = s.candidates(&e, 9).iter().position(|w| w == "麒麟").unwrap();
        s.select(&mut e, i);
        for _ in 0..4 {
            assert!(s.backspace(&e));
        }
        assert_eq!(s.conversion(&e), "麒");
        assert_eq!(s.commit(&mut e), "麒");
        assert!(e.user.entries().is_empty());
    }

    #[test]
    fn deleting_a_tone_leaves_the_words_before_it() {
        let old: Vec<Syllable> = [("ㄨㄛ", 3), ("ㄕ", 4), ("ㄓㄜ", 4)]
            .iter()
            .map(|(z, t)| Syllable { zhuyin: z.to_string(), tone: Some(*t) })
            .collect();
        let mut new = old.clone();
        new[2].tone = None;
        let words: Vec<Word> = ["我", "是", "這"].iter().enumerate().map(|(i, w)| (i, 1, w.to_string())).collect();
        assert_eq!(words_left(&old, &words, &new), words[..2]);
        // a dangling key deleted: nothing changes
        assert_eq!(words_left(&old, &words, &old), words);
    }

    #[test]
    fn kept_characters_survive_a_pick_and_another_deletion() {
        let mut e = qilin();
        let mut s = Session::new();
        type_keys(&mut s, &e, "vsqiln");
        s.backspace(&e); // 中麒 + ㄌ
        assert_eq!(s.conversion(&e), "中麒");
        s.move_focus(&e, -1);
        while s.focus != Some(0) {
            s.move_focus(&e, -1);
        }
        let i = s.candidates(&e, 9).iter().position(|w| w == "鐘").unwrap();
        s.select(&mut e, i);
        assert_eq!(s.conversion(&e), "鐘麒");
        s.backspace(&e); // ㄌ
        assert_eq!(s.conversion(&e), "鐘麒");
    }

    #[test]
    fn a_pick_goes_when_its_syllable_gets_shorter() {
        let (scheme, _) = Scheme::compile(&crate::preset("zhuyin").unwrap());
        let dict = Dictionary::from_tsv("見\tㄒㄧㄢˋ\t5\n線\tㄒㄧㄢˋ\t50\n西\tㄒㄧ\t50\n我\tㄨㄛˇ\t50\n").unwrap();
        let mut e = Engine::new(scheme, dict, UserDict::default());
        let mut s = Session::new();
        type_keys(&mut s, &e, "ji3vu0"); // ㄨㄛˇ ㄒㄧㄢ
        s.move_focus(&e, -1);
        s.move_focus(&e, 1);
        let i = s.candidates(&e, 9).iter().position(|w| w == "見").unwrap();
        s.select(&mut e, i);
        assert_eq!(s.conversion(&e), "我見");
        s.backspace(&e);
        assert_eq!(s.conversion(&e), "我西");
        s.commit(&mut e);
        assert!(e.user.entries().is_empty());
    }

    #[test]
    fn a_wrong_pick_can_still_be_undone_after_deleting() {
        let mut e = qilin();
        let mut s = Session::new();
        type_keys(&mut s, &e, "vswf");
        let i = s.candidates(&e, 9).iter().position(|w| w == "鐘").unwrap();
        s.select(&mut e, i);
        s.backspace(&e);
        s.backspace(&e);
        assert_eq!(s.conversion(&e), "鐘");
        s.move_focus(&e, -1);
        assert_eq!(s.candidates(&e, 9)[0], "中");
        assert_eq!(s.select(&mut e, 0).as_deref(), Some("中"));
    }

    #[test]
    fn typing_on_keeps_the_character_of_a_cut_word() {
        let mut e = qilin();
        let mut s = Session::new();
        type_keys(&mut s, &e, "qiln");
        s.backspace(&e);
        s.backspace(&e);
        type_keys(&mut s, &e, "vswf");
        assert_eq!(s.conversion(&e), "麒中文");
        // deleting and typing again after it doesn't lose it
        s.backspace(&e);
        s.backspace(&e);
        type_keys(&mut s, &e, "wf");
        assert_eq!(s.conversion(&e), "麒中文");
        assert_eq!(s.candidates(&e, 9)[0], "麒中文");
        assert_eq!(s.commit(&mut e), "麒中文");
        assert!(e.user.entries().is_empty(), "deleting is not a pick");
        type_keys(&mut s, &e, "qivswf");
        assert_eq!(s.conversion(&e), "其中文", "nothing is left over");
    }

    #[test]
    fn a_kept_character_takes_its_own_tone_only() {
        let e = qilin();
        for (tone, want) in [("2", "麒中文"), ("4", "其中文")] {
            let mut s = Session::new();
            type_keys(&mut s, &e, "qiln");
            s.backspace(&e);
            s.backspace(&e);
            type_keys(&mut s, &e, tone);
            type_keys(&mut s, &e, "vswf");
            assert_eq!(s.conversion(&e), want);
        }
    }

    #[test]
    fn typing_the_deleted_syllable_again_chooses_again() {
        let e = qilin();
        // ㄌㄧㄣ was a mistake for ㄌㄧ (same first key) or ㄅㄧㄣ (same second key)
        for again in ["li", "bn"] {
            let mut s = Session::new();
            type_keys(&mut s, &e, "qiln");
            s.backspace(&e);
            s.backspace(&e);
            type_keys(&mut s, &e, again);
            assert!(s.conversion(&e).starts_with('其'), "{}", s.conversion(&e));
        }
    }

    #[test]
    fn a_word_made_with_the_next_syllable_chooses_again() {
        let (scheme, _) = Scheme::compile(&crate::preset("ziranma").unwrap());
        let dict = "天\tㄊㄧㄢ\t90\n甜\tㄊㄧㄢˊ\t10\n甜點\tㄊㄧㄢˊ ㄉㄧㄢˇ\t900\n天氣\tㄊㄧㄢ ㄑㄧˋ\t900\n氣\tㄑㄧˋ\t90\n中\tㄓㄨㄥ\t90\n";
        let e = Engine::new(scheme, Dictionary::from_tsv(dict).unwrap(), UserDict::default());
        for (next, want) in [("qi", "天氣"), ("vs", "甜中")] {
            let mut s = Session::new();
            type_keys(&mut s, &e, "tmdm");
            assert_eq!(s.conversion(&e), "甜點");
            s.backspace(&e);
            s.backspace(&e);
            assert_eq!(s.conversion(&e), "甜");
            type_keys(&mut s, &e, next);
            assert_eq!(s.conversion(&e), want);
        }
    }

    #[test]
    fn a_kept_character_can_join_the_next_word() {
        let (scheme, _) = Scheme::compile(&crate::preset("ziranma").unwrap());
        let dict = "其\tㄑㄧˊ\t900\n麒\tㄑㄧˊ\t10\n麒麟\tㄑㄧˊ ㄌㄧㄣˊ\t90000\n中\tㄓㄨㄥ\t90\n麒中\tㄑㄧˊ ㄓㄨㄥ\t50\n";
        let mut e = Engine::new(scheme, Dictionary::from_tsv(dict).unwrap(), UserDict::default());
        let mut s = Session::new();
        type_keys(&mut s, &e, "qiln");
        s.backspace(&e);
        s.backspace(&e);
        type_keys(&mut s, &e, "vs");
        assert_eq!(s.segments(&e, &s.parse(&e).0)[0].word, "麒中");
        // the user can still pick another character there
        let i = s.candidates(&e, 9).iter().position(|w| w == "其").unwrap();
        s.select(&mut e, i);
        assert_eq!(s.conversion(&e), "其中");
    }

    #[test]
    fn another_character_can_be_picked_over_a_kept_one() {
        let mut e = qilin();
        let mut s = Session::new();
        type_keys(&mut s, &e, "qiln");
        s.backspace(&e);
        s.backspace(&e);
        let i = s.candidates(&e, 9).iter().position(|w| w == "其").unwrap();
        assert_eq!(s.select(&mut e, i).as_deref(), Some("其"));
    }

    #[test]
    fn backspace_deletes_one_key() {
        let e = engine();
        let mut s = Session::new();
        type_keys(&mut s, &e, "vswf2b"); // ㄓㄨㄥ ㄨㄣˊ + dangling ㄅ
        assert!(s.backspace(&e)); // the dangling key
        assert_eq!(s.preedit(&e), "ㄓㄨㄥ ㄨㄣˊ");
        assert!(s.backspace(&e)); // the tone
        assert_eq!(s.preedit(&e), "ㄓㄨㄥ ㄨㄣ");
        assert!(s.backspace(&e)); // the final: the initial is left
        assert_eq!(s.preedit(&e), "ㄓㄨㄥ ㄨ");
        for _ in 0..3 {
            assert!(s.backspace(&e));
        }
        assert_eq!(s.raw_keys(), "");
        assert!(!s.backspace(&e));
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
        let before = s.conversion(&e);
        assert!(s.move_focus(&e, -1)); // back from 天 … to the previous word
        s.move_focus(&e, -1);
        s.move_focus(&e, -1);
        assert_eq!(s.focus_range(&e), Some((0, 2))); // ㄨㄛ
        s.move_focus(&e, 1);
        assert_eq!(s.focus_range(&e), Some((3, 6))); // ㄇㄟ ㄊㄧㄢ
        let cands = s.candidates(&e, 9);
        let i = cands.iter().position(|c| c == "美").expect("美 offered at the focus");
        assert_eq!(s.select(&mut e, i), None);
        assert_eq!(s.preedit(&e), "ㄨㄛ美ㄊㄧㄢ");
        let after = s.conversion(&e);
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
        assert_eq!(s.conversion(&e), "中");
        type_keys(&mut s, &e, "4"); // ㄓㄨㄥˋ
        assert_eq!(s.preedit(&e), "ㄓㄨㄥˋ");
        assert_eq!(s.conversion(&e), "重");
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
        assert_eq!(s.conversion(&e), "中文");
        assert!(s.backspace(&e)); // one key at a time: the tone
        assert!(s.backspace(&e)); // then ㄣ
        assert_eq!(s.raw_keys(), "5j/ j");
        type_keys(&mut s, &e, "p6");
        assert_eq!(s.commit(&mut e), "中文");
    }

    #[test]
    fn awaiting_final_after_a_first_key() {
        let e = engine();
        let mut s = Session::new();
        assert!(!s.awaiting_final(&e));
        type_keys(&mut s, &e, "v");
        assert!(s.awaiting_final(&e));
        type_keys(&mut s, &e, "s");
        assert!(!s.awaiting_final(&e));
        type_keys(&mut s, &e, "w");
        assert!(s.awaiting_final(&e));
        assert!(s.backspace(&e));
        assert!(!s.awaiting_final(&e));
    }

    #[test]
    fn commit_raw_returns_letters() {
        let e = engine();
        let mut s = Session::new();
        type_keys(&mut s, &e, "vswf");
        assert_eq!(s.commit_raw(), "vswf");
    }
}
