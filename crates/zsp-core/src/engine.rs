//! Conversion: syllables → characters.
//!
//! v0 model: unigram word frequencies plus user counts, best path by dynamic
//! programming over the syllable lattice. Bigrams come later.

use crate::dict::Dictionary;
use crate::scheme::{Scheme, Syllable};
use crate::user::UserDict;

/// Each time the user picks a word it counts like this many corpus occurrences.
const USER_BOOST: f64 = 2000.0;
/// Penalty per syllable whose typed tone differs from the dictionary tone.
const TONE_MISMATCH: f64 = 3.0;
/// Score for showing raw Zhuyin when nothing in the dictionary matches.
const UNKNOWN: f64 = -30.0;

#[derive(Debug, Clone, PartialEq)]
pub struct Candidate {
    pub word: String,
    /// number of syllables this candidate consumes
    pub len: usize,
    pub score: f64,
}

pub struct Engine {
    pub scheme: Scheme,
    pub dict: Dictionary,
    pub user: UserDict,
}

fn keys(syls: &[Syllable]) -> Vec<String> {
    syls.iter().map(|s| s.zhuyin.clone()).collect()
}

impl Engine {
    pub fn new(scheme: Scheme, dict: Dictionary, user: UserDict) -> Self {
        Engine { scheme, dict, user }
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
                let score = (freq + 1.0).ln() - ln_total - mismatches as f64 * TONE_MISMATCH;
                match out.iter_mut().find(|c| c.word == word && c.len == len) {
                    Some(c) if c.score < score => c.score = score,
                    Some(_) => {}
                    None => out.push(Candidate { word: word.to_string(), len, score }),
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
        let mut best: Vec<Option<(f64, usize, Candidate)>> = vec![None; n + 1];
        let mut score_at = vec![f64::NEG_INFINITY; n + 1];
        score_at[0] = 0.0;
        for i in 0..n {
            if score_at[i] == f64::NEG_INFINITY {
                continue;
            }
            let mut cands = self.words_at(&syls[i..]);
            if !cands.iter().any(|c| c.len == 1) {
                cands.push(Candidate { word: syls[i].zhuyin.clone(), len: 1, score: UNKNOWN });
            }
            for c in cands {
                let j = i + c.len;
                let s = score_at[i] + c.score;
                if s > score_at[j] {
                    score_at[j] = s;
                    best[j] = Some((s, i, c));
                }
            }
        }
        let mut path = Vec::new();
        let mut j = n;
        while j > 0 {
            let (_, i, c) = best[j].clone().expect("every position is reachable");
            path.push(c);
            j = i;
        }
        path.reverse();
        path
    }

    /// Candidates for the next pick: longest words first, then by score.
    pub fn candidates(&self, syls: &[Syllable], limit: usize) -> Vec<Candidate> {
        let mut c = self.words_at(syls);
        c.sort_by(|a, b| b.len.cmp(&a.len).then(b.score.total_cmp(&a.score)));
        if c.is_empty() && !syls.is_empty() {
            c.push(Candidate { word: syls[0].zhuyin.clone(), len: 1, score: UNKNOWN });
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
