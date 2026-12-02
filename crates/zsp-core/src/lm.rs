//! Word bigram language model (ARPA text format, log10 probabilities).
//!
//! Developed against libchewing's CC BY 4.0 model trained on CC-100
//! (codeberg.org/chewing/libchewing-data, dict/chewing_v4/static_lm.arpa).

use std::collections::HashMap;

#[derive(Default)]
pub struct Bigram {
    ids: HashMap<String, u32>,
    bi: HashMap<(u32, u32), f32>,
}

impl Bigram {
    pub fn from_arpa(text: &str) -> Result<Self, String> {
        let mut lm = Bigram::default();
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
                        1 => {
                            if let Some(w) = cols.next() {
                                let id = lm.ids.len() as u32;
                                lm.ids.entry(w.to_string()).or_insert(id);
                            }
                        }
                        2 => {
                            let (Some(a), Some(b)) = (cols.next(), cols.next()) else { continue };
                            let (Some(&a), Some(&b)) = (lm.ids.get(a), lm.ids.get(b)) else { continue };
                            lm.bi.insert((a, b), p);
                        }
                        _ => {}
                    }
                }
            }
        }
        if lm.bi.is_empty() {
            return Err("ARPA 檔裡沒有 2-grams".into());
        }
        Ok(lm)
    }

    /// P(word | prev), or None when the pair is not in the model.
    pub fn prob(&self, prev: &str, word: &str) -> Option<f64> {
        let a = *self.ids.get(prev)?;
        let b = *self.ids.get(word)?;
        self.bi.get(&(a, b)).map(|lp| 10f64.powf(*lp as f64))
    }

    pub fn len(&self) -> usize {
        self.bi.len()
    }

    pub fn is_empty(&self) -> bool {
        self.bi.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_arpa() {
        let lm = Bigram::from_arpa("\\data\\\nngram 1=2\nngram 2=1\n\n\\1-grams:\n-1.0 需要\n-2.0 再\n\n\\2-grams:\n-0.5 需要 再\n\\end\\\n").unwrap();
        assert!((lm.prob("需要", "再").unwrap() - 10f64.powf(-0.5)).abs() < 1e-9);
        assert!(lm.prob("再", "需要").is_none());
    }
}
