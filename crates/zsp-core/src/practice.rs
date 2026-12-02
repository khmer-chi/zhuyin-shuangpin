//! Typing drill (the app's 練習 screen): type a word key by key in the active scheme.
//! Tones are optional, as in normal typing: a tone key is ignored.

use crate::dict::split_tone;
use crate::scheme::Scheme;

/// One character of the drill.
#[derive(Debug, Clone, PartialEq)]
pub struct DrillSyllable {
    pub han: String,
    /// Zhuyin with tone, for display (輕聲 mark first: ˙ㄉㄜ)
    pub zhuyin: String,
    /// key sequences that type it; the first is the one to teach
    pub codes: Vec<String>,
}

/// What a key press did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Press {
    /// not part of the drill (a tone, or the drill is over)
    Ignored,
    /// right key, the character isn't finished yet
    Right,
    /// right key, and it finished a character
    CharDone,
    /// right key, and it finished the whole word
    WordDone,
    /// wrong key; this is the key that was wanted
    Wrong(char),
}

#[derive(Debug, Clone)]
pub struct Drill {
    pub text: String,
    pub syllables: Vec<DrillSyllable>,
    /// index of the character being typed
    pub pos: usize,
    /// keys typed so far for it
    pub prefix: String,
    /// any wrong key in this word
    pub missed: bool,
}

impl Drill {
    /// `reading`: space-separated Zhuyin with tones, one per character ("ㄨㄛˇ ㄇㄣˊ").
    /// None if a syllable can't be typed in this scheme.
    pub fn new(scheme: &Scheme, text: &str, reading: &str) -> Option<Drill> {
        let parts: Vec<&str> = reading.split_whitespace().collect();
        let chars: Vec<char> = text.chars().collect();
        if parts.len() != chars.len() || chars.is_empty() {
            return None;
        }
        let mut syllables = Vec::new();
        for (han, part) in chars.iter().zip(parts) {
            let (bare, tone) = split_tone(part);
            let codes = scheme.codes_for(&bare);
            if codes.is_empty() {
                return None;
            }
            let zhuyin = match tone {
                5 => format!("˙{bare}"),
                2 => format!("{bare}ˊ"),
                3 => format!("{bare}ˇ"),
                4 => format!("{bare}ˋ"),
                _ => bare,
            };
            syllables.push(DrillSyllable { han: han.to_string(), zhuyin, codes });
        }
        Some(Drill { text: text.to_string(), syllables, pos: 0, prefix: String::new(), missed: false })
    }

    pub fn done(&self) -> bool {
        self.pos >= self.syllables.len()
    }

    /// The key to press next.
    pub fn expected(&self) -> Option<char> {
        let s = self.syllables.get(self.pos)?;
        let code = s.codes.iter().find(|c| c.starts_with(&self.prefix)).unwrap_or(&s.codes[0]);
        code.chars().nth(self.prefix.chars().count())
    }

    pub fn press(&mut self, scheme: &Scheme, key: char) -> Press {
        let key = key.to_ascii_lowercase();
        let Some(s) = self.syllables.get(self.pos) else { return Press::Ignored };
        let mut next = self.prefix.clone();
        next.push(key);
        let fits = |c: &&String| c.starts_with(&next);
        if !s.codes.iter().any(|c| fits(&c)) {
            // tones are optional: a tone key that isn't part of the code is ignored
            if scheme.is_tone_key(key) || key == ' ' {
                return Press::Ignored;
            }
            self.missed = true;
            return Press::Wrong(self.expected().unwrap_or(key));
        }
        if s.codes.iter().any(|c| *c == next) {
            self.pos += 1;
            self.prefix.clear();
            return if self.done() { Press::WordDone } else { Press::CharDone };
        }
        self.prefix = next;
        Press::Right
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scheme(id: &str) -> Scheme {
        Scheme::compile(&crate::preset(id).unwrap()).0
    }

    #[test]
    fn drills_a_word_key_by_key() {
        let s = scheme("ziranma");
        let mut d = Drill::new(&s, "中文", "ㄓㄨㄥ ㄨㄣˊ").unwrap();
        assert_eq!(d.syllables[1].zhuyin, "ㄨㄣˊ");
        assert_eq!(d.expected(), Some('v'));
        assert_eq!(d.press(&s, 'x'), Press::Wrong('v'));
        assert!(d.missed);
        assert_eq!(d.press(&s, 'v'), Press::Right);
        assert_eq!(d.press(&s, 's'), Press::CharDone);
        assert_eq!(d.press(&s, '2'), Press::Ignored); // tone: optional
        assert_eq!(d.press(&s, 'w'), Press::Right);
        assert_eq!(d.press(&s, 'f'), Press::WordDone);
        assert_eq!(d.press(&s, 'a'), Press::Ignored);
    }

    #[test]
    fn zhuyin_codes_are_one_key_per_symbol() {
        let s = scheme("zhuyin");
        let mut d = Drill::new(&s, "先", "ㄒㄧㄢ").unwrap();
        assert_eq!(d.syllables[0].codes[0], "vu0");
        assert_eq!(d.press(&s, 'v'), Press::Right);
        assert_eq!(d.press(&s, 'u'), Press::Right);
        assert_eq!(d.press(&s, ' '), Press::Ignored); // tone 1 key
        assert_eq!(d.press(&s, '0'), Press::WordDone);
    }

    #[test]
    fn aliases_count() {
        let s = scheme("xiaohe");
        let mut d = Drill::new(&s, "居", "ㄐㄩ").unwrap();
        assert!(d.syllables[0].codes.len() >= 2, "{:?}", d.syllables[0].codes); // ju / jv
        d.press(&s, 'j');
        assert_eq!(d.press(&s, 'v'), Press::WordDone);
    }

    #[test]
    fn neutral_tone_shows_first() {
        let d = Drill::new(&scheme("ziranma"), "的", "ㄉㄜ˙").unwrap();
        assert_eq!(d.syllables[0].zhuyin, "˙ㄉㄜ");
    }
}
