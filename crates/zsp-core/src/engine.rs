//! Conversion: syllables → characters.
//!
//! Model: unigram word frequencies (plus user counts), optionally interpolated with a
//! word bigram model: P(w | prev) = λ·P_bigram(w | prev) + (1 − λ)·P_unigram(w).
//! Best path by beam search over the syllable lattice, keeping the last word as state.

use crate::dict::Dictionary;
use crate::lm::Bigram;
use crate::scheme::{Scheme, Syllable};
use crate::user::UserDict;

/// A learned word is placed at least this far (log) above the best word it competes with
/// (same syllables), plus a little for how often it was picked. Only that far: a word
/// that is already ahead gains nothing, so a character picked many times (是) doesn't
/// outweigh the longer words it sits in (城市 must not become 成是).
const LEARN_MARGIN: f64 = 1.0;
/// Extra per ln(times picked): orders learned words against each other.
const LEARN_PER_PICK: f64 = 0.1;

fn learn_boost(learned: u32) -> f64 {
    LEARN_MARGIN + LEARN_PER_PICK * (learned as f64).ln()
}
/// Penalty per syllable whose typed tone differs from the dictionary tone.
const TONE_MISMATCH: f64 = 6.0;
/// Score for showing raw Zhuyin when nothing in the dictionary matches.
const UNKNOWN: f64 = -30.0;
/// States kept per lattice position during search.
const BEAM: usize = 24;
/// Default bigram interpolation weight. 0.2–0.5 scored best on our 20-sentence eval
/// with NAER unigrams (libchewing uses 0.8 with its own unigrams). Retune on a bigger set.
pub const DEFAULT_LAMBDA: f64 = 0.5;

#[derive(Debug, Clone, PartialEq)]
pub struct Candidate {
    pub word: String,
    /// number of syllables this candidate consumes
    pub len: usize,
    pub score: f64,
    /// tone-mismatch penalty already included in `score`; also applied to the bigram part
    pub penalty: f64,
    /// how many times the user picked this word for these syllables
    pub learned: u32,
    /// the word's id in the bigram model, looked up once
    pub lm: Option<u32>,
}

impl Candidate {
    fn raw(word: &str, len: usize, score: f64) -> Self {
        Candidate { word: word.to_string(), len, score, penalty: 0.0, learned: 0, lm: None }
    }
}

pub struct Engine {
    pub scheme: Scheme,
    pub dict: Dictionary,
    pub user: UserDict,
    pub lm: Option<Bigram>,
    pub lambda: f64,
    /// recent conversions: one keystroke asks for the same sentence several times
    /// (text, candidates, focus)
    memo: std::sync::Mutex<Vec<(MemoKey, Vec<Candidate>)>>,
}

#[derive(PartialEq)]
struct MemoKey {
    syls: Vec<Syllable>,
    pins: Vec<(usize, usize, String)>,
    fixed: Vec<(usize, char)>,
    breaks: Vec<usize>,
    user: u64,
    lambda: u64,
    lm: bool,
}

const MEMO: usize = 4;

struct State {
    score: f64,
    /// (position, index in that position's states) of the previous word
    back: Option<(usize, usize)>,
    cand: Candidate,
}

/// In context too, a learned word sits just above the best word it competes with (same
/// syllables), so the bigram can't undo what the user chose.
fn boost_learned(cands: &[Candidate], t: &mut [f64]) {
    for a in 0..cands.len() {
        if cands[a].learned == 0 {
            continue;
        }
        let rival = (0..cands.len())
            .filter(|&b| cands[b].learned == 0 && cands[b].len == cands[a].len)
            .map(|b| t[b])
            .fold(f64::NEG_INFINITY, f64::max);
        t[a] = t[a].max(rival + learn_boost(cands[a].learned) - cands[a].penalty);
    }
}

fn keys(syls: &[Syllable]) -> Vec<String> {
    syls.iter().map(|s| s.zhuyin.clone()).collect()
}

impl Engine {
    pub fn new(scheme: Scheme, dict: Dictionary, user: UserDict) -> Self {
        Engine { scheme, dict, user, lm: None, lambda: DEFAULT_LAMBDA, memo: Default::default() }
    }

    pub fn with_lm(mut self, lm: Bigram) -> Self {
        self.lm = Some(lm);
        self
    }

    /// Log score of `c` following `prev` (None at the start of the sentence; Some(None)
    /// after a word the bigram model doesn't know; else the model's records for prev).
    fn transition(&self, prev: Option<Option<&std::ops::Range<usize>>>, c: &Candidate) -> f64 {
        match (&self.lm, prev) {
            (Some(lm), Some(p)) => {
                let bi = p.zip(c.lm).and_then(|(r, w)| lm.prob_in(r, w)).unwrap_or(0.0);
                // the typed tone must also outweigh context, so the penalty applies to both parts
                (self.lambda * bi + (1.0 - self.lambda) * (c.score + c.penalty).exp()).ln() - c.penalty
            }
            _ => c.score,
        }
    }

    fn max_len(&self) -> usize {
        self.dict.max_len().max(self.user.max_len()).max(1)
    }

    /// Unigram score of the best dictionary-only segmentation of `syls`
    /// (what typing them without the learned word would give).
    fn dict_path_score(&self, syls: &[Syllable]) -> f64 {
        let ln_total = (self.dict.total() as f64).ln();
        let n = syls.len();
        let mut best = vec![f64::NEG_INFINITY; n + 1];
        best[0] = 0.0;
        for i in 0..n {
            if best[i] == f64::NEG_INFINITY {
                continue;
            }
            for len in 1..=self.dict.max_len().min(n - i) {
                let top = self.dict.lookup(&keys(&syls[i..i + len])).map(|e| e.freq).max();
                let step = match top {
                    Some(f) => (f as f64 + 1.0).ln() - ln_total,
                    None if len == 1 => UNKNOWN,
                    None => continue,
                };
                best[i + len] = best[i + len].max(best[i] + step);
            }
        }
        best[n]
    }

    /// All words that start at the beginning of `syls`, any length.
    fn words_at(&self, syls: &[Syllable]) -> Vec<Candidate> {
        let ln_total = (self.dict.total() as f64).ln();
        let mut out: Vec<Candidate> = Vec::new();
        for len in 1..=self.max_len().min(syls.len()) {
            let part = &syls[..len];
            let k = keys(part);
            let mut group: Vec<Candidate> = Vec::new();
            let mut push = |word: &str, freq: f64, mismatches: usize, learned: u32| {
                let penalty = mismatches as f64 * TONE_MISMATCH;
                let score = (freq + 1.0).ln() - ln_total - penalty;
                match group.iter_mut().find(|c| c.word == word) {
                    Some(c) if c.score < score => {
                        c.score = score;
                        c.penalty = penalty;
                    }
                    Some(_) => {}
                    None => group.push(Candidate { word: word.to_string(), len, score, penalty, learned, lm: None }),
                }
            };
            for e in self.dict.lookup(&k) {
                let mismatches =
                    part.iter().zip(e.tones).filter(|(s, t)| s.tone.is_some_and(|typed| typed != **t)).count();
                push(e.word, e.freq as f64, mismatches, self.user.count(e.word, &k));
            }
            for (word, count) in self.user.words(&k) {
                push(word, 0.0, 0, count);
            }
            // Learned words go just above the best word they compete with. A learned
            // phrase the dictionary doesn't have competes with the plain segmentation.
            let top = group.iter().filter(|c| c.learned == 0).map(|c| c.score).fold(f64::NEG_INFINITY, f64::max);
            let rival = if top.is_finite() { top } else { self.dict_path_score(part) };
            for c in group.iter_mut().filter(|c| c.learned > 0) {
                // a typed tone that does not match still counts against it
                c.score = c.score.max(rival + learn_boost(c.learned) - c.penalty);
            }
            // Learned words rank by how often they were picked (是 picked 2 times stays
            // below 事 picked 10 times): the most picked one takes the best place, the
            // others only move down, never up (a character picked once, like 者, must not
            // come close to 這 picked a hundred times and win on context), and a typed
            // tone that does not match still counts against a word.
            let best = group.iter().filter(|c| c.learned > 0).map(|c| c.score).fold(f64::NEG_INFINITY, f64::max);
            let most = group.iter().map(|c| c.learned).max().unwrap_or(0);
            if most > 0 {
                for c in group.iter_mut().filter(|c| c.learned > 0) {
                    let by_picks = LEARN_PER_PICK * ((c.learned as f64).ln() - (most as f64).ln());
                    // equal picks: the word that scored higher stays ahead
                    let v = best + by_picks - 1e-3 * (best - c.score).min(1.0) - c.penalty;
                    c.score = if c.learned == most { v.max(c.score) } else { v.min(c.score) };
                }
            }
            if let Some(lm) = &self.lm {
                for c in group.iter_mut() {
                    c.lm = lm.id(&c.word);
                }
            }
            out.extend(group);
        }
        out
    }

    /// Remember that the user chose `word` for these syllables.
    pub fn learn(&mut self, word: &str, syls: &[Syllable]) {
        // Raw Zhuyin fallbacks are not words; don't learn them.
        if word.chars().any(|c| ('\u{3105}'..='\u{312F}').contains(&c)) {
            return;
        }
        self.user.learn(word, &keys(syls));
    }

    /// Drop what was learned about `word` for these syllables. True if anything was removed.
    pub fn forget(&mut self, word: &str, syls: &[Syllable]) -> bool {
        self.user.forget(word, &keys(syls))
    }

    /// Best whole-sentence conversion, as the list of words on the best path.
    pub fn convert(&self, syls: &[Syllable]) -> Vec<Candidate> {
        self.convert_with(syls, &[], &[])
    }

    /// Like `convert`, but each pin (start, len, word) forces `word` over those
    /// syllables, and no word crosses a position listed in `breaks`.
    pub fn convert_with(&self, syls: &[Syllable], pins: &[(usize, usize, String)], breaks: &[usize]) -> Vec<Candidate> {
        self.convert_fixed(syls, pins, &[], breaks)
    }

    /// Like `convert_with`, but the syllable at each (position, character) in `fixed` reads
    /// as that character, in whatever word fits there. Pins win over it.
    pub fn convert_fixed(
        &self,
        syls: &[Syllable],
        pins: &[(usize, usize, String)],
        fixed: &[(usize, char)],
        breaks: &[usize],
    ) -> Vec<Candidate> {
        let key = MemoKey {
            syls: syls.to_vec(),
            pins: pins.to_vec(),
            fixed: fixed.to_vec(),
            breaks: breaks.to_vec(),
            user: self.user.generation(),
            lambda: self.lambda.to_bits(),
            lm: self.lm.is_some(),
        };
        let mut memo = self.memo.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(i) = memo.iter().position(|(k, _)| *k == key) {
            let hit = memo.remove(i);
            let out = hit.1.clone();
            memo.push(hit);
            return out;
        }
        drop(memo);
        let out = self.search(syls, pins, fixed, breaks);
        let mut memo = self.memo.lock().unwrap_or_else(|e| e.into_inner());
        if memo.len() >= MEMO {
            memo.remove(0);
        }
        memo.push((key, out.clone()));
        out
    }

    /// True if the dictionary reads `c` as this syllable, with the tone if one was typed.
    pub fn reads(&self, c: char, syl: &Syllable) -> bool {
        self.dict
            .lookup(std::slice::from_ref(&syl.zhuyin))
            .any(|e| e.word.chars().eq([c]) && syl.tone.is_none_or(|t| e.tones.first() == Some(&t)))
    }

    fn search(
        &self,
        syls: &[Syllable],
        pins: &[(usize, usize, String)],
        fixed: &[(usize, char)],
        breaks: &[usize],
    ) -> Vec<Candidate> {
        let n = syls.len();
        let fixed: Vec<(usize, char)> =
            fixed.iter().copied().filter(|f| !pins.iter().any(|p| p.0 <= f.0 && f.0 < p.0 + p.1)).collect();
        let fits = |i: usize, c: &Candidate| {
            fixed.iter().filter(|f| i <= f.0 && f.0 < i + c.len).all(|f| {
                c.word.chars().count() == c.len && c.word.chars().nth(f.0 - i) == Some(f.1)
            })
        };
        // what stands at a position no word covers
        let unknown = |i: usize| match fixed.iter().find(|f| f.0 == i) {
            Some(f) => Candidate::raw(&f.1.to_string(), 1, UNKNOWN),
            None => Candidate::raw(&syls[i].zhuyin, 1, UNKNOWN),
        };
        let mut states: Vec<Vec<State>> = (0..=n).map(|_| Vec::new()).collect();
        states[0].push(State { score: 0.0, back: None, cand: Candidate::raw("", 0, 0.0) });
        // the words starting at each position, looked up once
        let at: Vec<Vec<Candidate>> = (0..n)
            .map(|i| {
                let mut words = self.words_at(&syls[i..]);
                words.retain(|c| fits(i, c));
                words
            })
            .collect();
        for i in 0..n {
            if states[i].is_empty() {
                continue;
            }
            states[i].sort_by(|a, b| b.score.total_cmp(&a.score));
            states[i].truncate(BEAM);
            let cands: Vec<Candidate> = if let Some((_, len, word)) = pins.iter().find(|p| p.0 == i) {
                let found = at[i].iter().find(|c| c.len == *len && &c.word == word).cloned();
                vec![found.unwrap_or_else(|| Candidate::raw(word, *len, 0.0))]
            } else {
                // words may not run into a pinned span
                let limit =
                    pins.iter().map(|p| p.0).chain(breaks.iter().copied()).filter(|&p| p > i).min().unwrap_or(n);
                let mut cands: Vec<Candidate> = at[i].iter().filter(|c| i + c.len <= limit).cloned().collect();
                if !cands.iter().any(|c| c.len == 1) {
                    cands.push(unknown(i));
                }
                cands
            };
            // for each learned phrase here: the shorter words that could cover its syllables
            let splits: Vec<(usize, Vec<Vec<Candidate>>)> = cands
                .iter()
                .enumerate()
                .filter(|(_, c)| c.learned > 0 && c.len > 1)
                .map(|(a, c)| {
                    let subs = (0..c.len)
                        .map(|p| {
                            let rest = c.len - p;
                            let mut v: Vec<Candidate> =
                                at[i + p].iter().filter(|x| x.len <= rest && !(p == 0 && x.len == rest)).cloned().collect();
                            if !v.iter().any(|x| x.len == 1) {
                                v.push(unknown(i + p));
                            }
                            v
                        })
                        .collect();
                    (a, subs)
                })
                .collect();
            // where each candidate's state lives at its end position (one per word there)
            let slots: Vec<usize> = cands
                .iter()
                .map(|c| {
                    let j = i + c.len;
                    match states[j].iter().position(|s| s.cand.lm == c.lm && s.cand.word == c.word) {
                        Some(k) => k,
                        None => {
                            states[j].push(State { score: f64::NEG_INFINITY, back: None, cand: c.clone() });
                            states[j].len() - 1
                        }
                    }
                })
                .collect();
            for si in 0..states[i].len() {
                let base = states[i][si].score;
                let follows = match (&self.lm, states[i][si].cand.lm) {
                    (Some(lm), Some(p)) if i > 0 => Some(lm.follows(p)),
                    _ => None,
                };
                let prev = (i > 0).then_some(follows.as_ref());
                let mut t: Vec<f64> = cands.iter().map(|c| self.transition(prev, c)).collect();
                boost_learned(&cands, &mut t);
                // A learned phrase also beats the same syllables split into shorter words
                // (which may be learned too: 是 picked often must not turn 新北市 into 新被是).
                for (a, subs) in &splits {
                    let rival = self.split_score(prev, subs);
                    t[*a] = t[*a].max(rival + learn_boost(cands[*a].learned));
                }
                for ((c, t), &k) in cands.iter().zip(&t).zip(&slots) {
                    let score = base + t;
                    let s = &mut states[i + c.len][k];
                    if score > s.score {
                        s.score = score;
                        s.back = Some((i, si));
                    }
                }
            }
        }
        let Some(mut idx) = (0..states[n].len()).max_by(|&a, &b| states[n][a].score.total_cmp(&states[n][b].score))
        else {
            return Vec::new();
        };
        let mut path = Vec::new();
        let mut pos = n;
        while pos > 0 {
            let st = &states[pos][idx];
            path.push(st.cand.clone());
            let (p, i) = st.back.expect("non-start state has a predecessor");
            pos = p;
            idx = i;
        }
        path.reverse();
        path
    }

    /// Best score of covering a span with the words in `subs` (subs[p]: the words that
    /// start p syllables in and end inside the span), after context `first`.
    fn split_score(&self, first: Option<Option<&std::ops::Range<usize>>>, subs: &[Vec<Candidate>]) -> f64 {
        const KEEP: usize = 8;
        let l = subs.len();
        let mut best: Vec<Vec<(f64, Option<u32>)>> = vec![Vec::new(); l + 1];
        best[0].push((0.0, None));
        for p in 0..l {
            let mut from = std::mem::take(&mut best[p]);
            from.sort_by(|a, b| b.0.total_cmp(&a.0));
            from.truncate(KEEP);
            for (base, id) in from {
                let follows = match (&self.lm, id) {
                    (Some(lm), Some(w)) if p > 0 => Some(lm.follows(w)),
                    _ => None,
                };
                let prev = if p == 0 { first } else { Some(follows.as_ref()) };
                let mut t: Vec<f64> = subs[p].iter().map(|c| self.transition(prev, c)).collect();
                boost_learned(&subs[p], &mut t);
                for (c, t) in subs[p].iter().zip(t) {
                    best[p + c.len].push((base + t, c.lm));
                }
            }
        }
        best[l].iter().map(|s| s.0).fold(f64::NEG_INFINITY, f64::max)
    }

    /// Candidates for the next pick: longest words first, then by score.
    pub fn candidates(&self, syls: &[Syllable], limit: usize) -> Vec<Candidate> {
        let mut c = self.words_at(syls);
        c.sort_by(|a, b| b.len.cmp(&a.len).then(b.score.total_cmp(&a.score)));
        if c.is_empty() && !syls.is_empty() {
            c.push(Candidate::raw(&syls[0].zhuyin, 1, UNKNOWN));
        }
        c.truncate(limit);
        c
    }

}

#[cfg(test)]
mod tests {
    use super::*;

    fn engine() -> Engine {
        let (scheme, _) = Scheme::compile(&crate::preset("daqian").unwrap());
        let dict = Dictionary::from_tsv(include_str!("../../../data/sample.tsv")).unwrap();
        Engine::new(scheme, dict, UserDict::default())
    }

    fn sentence(e: &Engine, keys: &str) -> String {
        let syls = e.scheme.parse(keys).unwrap();
        e.convert(&syls).into_iter().map(|c| c.word).collect()
    }

    #[test]
    fn converts_sentences() {
        let e = engine();
        assert_eq!(sentence(&e, "5cjx"), "中文");
        assert_eq!(sentence(&e, "w9jzgjbjz8"), "臺灣輸入法");
        assert_eq!(sentence(&e, "jwaowa2.mcgdqs28yu"), "我每天都用雙拼打字");
        assert_eq!(sentence(&e, "g.ruep2asl2khudjutwc1j"), "手機跟電腦的詞庫要同步");
    }

    #[test]
    fn converts_with_xiaohe() {
        let (scheme, _) = Scheme::compile(&crate::preset("xiaohe").unwrap());
        let dict = Dictionary::from_tsv(include_str!("../../../data/sample.tsv")).unwrap();
        let e = Engine::new(scheme, dict, UserDict::default());
        // 我每天都用雙拼打字: wo mei tian dou yong shuang pin da zi
        assert_eq!(sentence(&e, "womwtmdzysulpbdazi"), "我每天都用雙拼打字");
    }

    #[test]
    fn tone_disambiguates() {
        let e = engine();
        // ㄓㄨㄥ alone is 中; with 4th tone it should prefer 重
        assert_eq!(sentence(&e, "5c"), "中");
        assert_eq!(sentence(&e, "5c4"), "重");
    }

    #[test]
    fn learned_characters_rank_by_picks() {
        let mut e = engine();
        let syls = e.scheme.parse("5c").unwrap();
        let words: Vec<String> = e.candidates(&syls, 9).into_iter().map(|c| c.word).collect();
        let (a, b) = (words[0].clone(), words[1].clone());
        e.learn(&a, &syls);
        for _ in 0..5 {
            e.learn(&b, &syls);
        }
        assert_eq!(e.candidates(&syls, 2).iter().map(|c| c.word.as_str()).collect::<Vec<_>>(), [b.as_str(), a.as_str()]);
        for _ in 0..10 {
            e.learn(&a, &syls);
        }
        assert_eq!(e.candidates(&syls, 1)[0].word, a);
    }

    #[test]
    fn learning_changes_ranking() {
        let mut e = engine();
        let syls = e.scheme.parse("5c").unwrap();
        assert_eq!(e.candidates(&syls, 1)[0].word, "中");
        e.learn("鐘", &syls);
        assert_eq!(e.candidates(&syls, 1)[0].word, "鐘");
    }

    #[test]
    fn learns_new_phrases() {
        let mut e = engine();
        let syls = e.scheme.parse("5c2l").unwrap(); // ㄓㄨㄥ ㄉㄠ
        e.learn("中道", &syls);
        assert_eq!(sentence(&e, "5c2l"), "中道");
    }

    #[test]
    fn learned_word_beats_frequency_and_context() {
        let mut e = engine();
        // a bigram model that strongly prefers 我→中
        let lm = Bigram::from_arpa("\\1-grams:\n-1 我\n-1 中\n-1 鐘\n\\2-grams:\n-0.01 我 中\n\\end\\\n").unwrap();
        e = e.with_lm(lm);
        assert_eq!(sentence(&e, "jw5c"), "我中");
        let syls = e.scheme.parse("5c").unwrap();
        e.learn("鐘", &syls);
        assert_eq!(sentence(&e, "jw5c"), "我鐘");
        assert!(e.forget("鐘", &syls));
        assert_eq!(sentence(&e, "jw5c"), "我中");
    }

    #[test]
    fn pins_force_a_word() {
        let e = engine();
        let syls = e.scheme.parse("jwaowa").unwrap(); // 我 每天
        let out: String =
            e.convert_with(&syls, &[(1, 1, "美".to_string())], &[]).into_iter().map(|c| c.word).collect();
        assert_eq!(out, "我美天");
    }

    #[test]
    fn unknown_syllable_falls_back_to_zhuyin() {
        let e = engine();
        assert_eq!(sentence(&e, "1f"), "ㄅㄧㄥ"); // 冰 is not in the sample dictionary
    }
}
