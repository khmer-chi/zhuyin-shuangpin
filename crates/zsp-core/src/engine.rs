//! Conversion: syllables → characters.
//!
//! Model: unigram word frequencies (plus user counts), optionally interpolated with a
//! word bigram model: P(w | prev) = λ·P_bigram(w | prev) + (1 − λ)·P_unigram(w).
//! Best path by beam search over the syllable lattice, keeping the last word as state.

use crate::dict::Dictionary;
use crate::lm::Bigram;
use crate::scheme::{Scheme, Syllable};
use crate::user::UserDict;

/// Each time the user picks a word it counts like this many corpus occurrences.
const USER_BOOST: f64 = 2000.0;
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
}

pub struct Engine {
    pub scheme: Scheme,
    pub dict: Dictionary,
    pub user: UserDict,
    pub lm: Option<Bigram>,
    pub lambda: f64,
}

struct State {
    score: f64,
    /// (position, index in that position's states) of the previous word
    back: Option<(usize, usize)>,
    cand: Candidate,
}

fn keys(syls: &[Syllable]) -> Vec<String> {
    syls.iter().map(|s| s.zhuyin.clone()).collect()
}

impl Engine {
    pub fn new(scheme: Scheme, dict: Dictionary, user: UserDict) -> Self {
        Engine { scheme, dict, user, lm: None, lambda: DEFAULT_LAMBDA }
    }

    pub fn with_lm(mut self, lm: Bigram) -> Self {
        self.lm = Some(lm);
        self
    }

    /// Log score of `c` following `prev`.
    fn transition(&self, prev: Option<&str>, c: &Candidate) -> f64 {
        match (&self.lm, prev) {
            (Some(lm), Some(p)) => {
                let bi = lm.prob(p, &c.word).unwrap_or(0.0);
                // the typed tone must also outweigh context, so the penalty applies to both parts
                (self.lambda * bi + (1.0 - self.lambda) * (c.score + c.penalty).exp()).ln() - c.penalty
            }
            _ => c.score,
        }
    }

    fn max_len(&self) -> usize {
        self.dict.max_len().max(self.user.max_len()).max(1)
    }

    /// All words that start at the beginning of `syls`, any length.
    fn words_at(&self, syls: &[Syllable]) -> Vec<Candidate> {
        let ln_total = (self.dict.total() as f64).ln();
        let mut out: Vec<Candidate> = Vec::new();
        for len in 1..=self.max_len().min(syls.len()) {
            let part = &syls[..len];
            let k = keys(part);
            let mut push = |word: &str, freq: f64, mismatches: usize| {
                let penalty = mismatches as f64 * TONE_MISMATCH;
                let score = (freq + 1.0).ln() - ln_total - penalty;
                match out.iter_mut().find(|c| c.word == word && c.len == len) {
                    Some(c) if c.score < score => {
                        c.score = score;
                        c.penalty = penalty;
                    }
                    Some(_) => {}
                    None => out.push(Candidate { word: word.to_string(), len, score, penalty }),
                }
            };
            for e in self.dict.lookup(&k) {
                let mismatches =
                    part.iter().zip(&e.tones).filter(|(s, t)| s.tone.is_some_and(|typed| typed != **t)).count();
                let user = self.user.count(&e.word, &k) as f64;
                push(&e.word, e.freq as f64 + user * USER_BOOST, mismatches);
            }
            for (word, count) in self.user.words(&k) {
                push(word, count as f64 * USER_BOOST, 0);
            }
        }
        out
    }

    /// Best whole-sentence conversion, as the list of words on the best path.
    pub fn convert(&self, syls: &[Syllable]) -> Vec<Candidate> {
        let n = syls.len();
        let mut states: Vec<Vec<State>> = (0..=n).map(|_| Vec::new()).collect();
        states[0].push(State { score: 0.0, back: None, cand: Candidate { word: String::new(), len: 0, score: 0.0, penalty: 0.0 } });
        for i in 0..n {
            if states[i].is_empty() {
                continue;
            }
            states[i].sort_by(|a, b| b.score.total_cmp(&a.score));
            states[i].truncate(BEAM);
            let mut cands = self.words_at(&syls[i..]);
            if !cands.iter().any(|c| c.len == 1) {
                cands.push(Candidate { word: syls[i].zhuyin.clone(), len: 1, score: UNKNOWN, penalty: 0.0 });
            }
            for si in 0..states[i].len() {
                let (base, prev) = (states[i][si].score, (i > 0).then(|| states[i][si].cand.word.clone()));
                for c in &cands {
                    let score = base + self.transition(prev.as_deref(), c);
                    let j = i + c.len;
                    match states[j].iter_mut().find(|s| s.cand.word == c.word) {
                        Some(s) if s.score >= score => {}
                        Some(s) => {
                            s.score = score;
                            s.back = Some((i, si));
                        }
                        None => states[j].push(State { score, back: Some((i, si)), cand: c.clone() }),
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

    /// Candidates for the next pick: longest words first, then by score.
    pub fn candidates(&self, syls: &[Syllable], limit: usize) -> Vec<Candidate> {
        let mut c = self.words_at(syls);
        c.sort_by(|a, b| b.len.cmp(&a.len).then(b.score.total_cmp(&a.score)));
        if c.is_empty() && !syls.is_empty() {
            c.push(Candidate { word: syls[0].zhuyin.clone(), len: 1, score: UNKNOWN, penalty: 0.0 });
        }
        c.truncate(limit);
        c
    }

    /// Remember that the user chose `word` for these syllables.
    pub fn learn(&mut self, word: &str, syls: &[Syllable]) {
        // Raw Zhuyin fallbacks are not words; don't learn them.
        if word.chars().any(|c| ('\u{3105}'..='\u{312F}').contains(&c)) {
            return;
        }
        self.user.learn(word, &keys(syls));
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
    fn unknown_syllable_falls_back_to_zhuyin() {
        let e = engine();
        assert_eq!(sentence(&e, "1f"), "ㄅㄧㄥ"); // 冰 is not in the sample dictionary
    }
}
