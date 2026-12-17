//! Platform-independent key handling for the Windows text service.
//!
//! Windows hands the text service virtual-key codes; this module turns them into
//! [`Key`]s and runs the same key behaviour as the macOS input method
//! (macos/InputController.swift) on top of [`zsp_core::Session`]. The TSF layer only
//! has to apply the returned [`Outcome`] (insert committed text, redraw the
//! composition and candidate window). Everything here is plain Rust and is unit
//! tested on any platform.

use zsp_core::{Engine, Session};

/// Candidates shown per page (picked with 1–9).
pub const PAGE: usize = 9;
/// How many candidates are fetched for paging with ↑ ↓.
const MAX_CANDIDATES: usize = PAGE * 10;

/// A key, independent of keyboard layout details. Letters are lowercase; `Punct`
/// holds the unshifted US-layout character of the key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Letter(char),
    Digit(u8),
    Punct(char),
    Space,
    Enter,
    Backspace,
    Escape,
    Tab,
    Left,
    Right,
    Up,
    Down,
    Shift,
    /// Ctrl, Alt, Win, Caps Lock: never handled by themselves
    Modifier,
    Other,
}

/// Modifier state at the time of the key press.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mods {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    /// Caps Lock is on
    pub caps: bool,
}

/// Map a Windows virtual-key code to a [`Key`] (US layout positions, which is what
/// the 雙拼 schemes are defined on).
pub fn from_vk(vk: u32) -> Key {
    match vk {
        0x41..=0x5A => Key::Letter((b'a' + (vk - 0x41) as u8) as char),
        0x30..=0x39 => Key::Digit((vk - 0x30) as u8),
        0x60..=0x69 => Key::Digit((vk - 0x60) as u8), // numpad
        0xBA => Key::Punct(';'),
        0xBB => Key::Punct('='),
        0xBC => Key::Punct(','),
        0xBD => Key::Punct('-'),
        0xBE => Key::Punct('.'),
        0xBF => Key::Punct('/'),
        0xC0 => Key::Punct('`'),
        0xDB => Key::Punct('['),
        0xDC => Key::Punct('\\'),
        0xDD => Key::Punct(']'),
        0xDE => Key::Punct('\''),
        0x20 => Key::Space,
        0x0D => Key::Enter,
        0x08 => Key::Backspace,
        0x1B => Key::Escape,
        0x09 => Key::Tab,
        0x25 => Key::Left,
        0x26 => Key::Up,
        0x27 => Key::Right,
        0x28 => Key::Down,
        0x10 | 0xA0 | 0xA1 => Key::Shift,
        0x11 | 0x12 | 0x14 | 0x5B | 0x5C | 0xA2..=0xA5 => Key::Modifier,
        _ => Key::Other,
    }
}

/// The character a US keyboard types for an unshifted key when Shift is held.
fn shifted(c: char) -> char {
    match c {
        '1' => '!',
        '2' => '@',
        '3' => '#',
        '4' => '$',
        '5' => '%',
        '6' => '^',
        '7' => '&',
        '8' => '*',
        '9' => '(',
        '0' => ')',
        ';' => ':',
        '=' => '+',
        ',' => '<',
        '-' => '_',
        '.' => '>',
        '/' => '?',
        '`' => '~',
        '[' => '{',
        '\\' => '|',
        ']' => '}',
        '\'' => '"',
        c => c.to_ascii_uppercase(),
    }
}

/// Full-width punctuation typed in Chinese mode (same table as macOS).
pub fn full_width(c: char) -> Option<&'static str> {
    Some(match c {
        ',' => "，",
        '.' => "。",
        '?' => "？",
        '!' => "！",
        ':' => "：",
        ';' => "；",
        '(' => "（",
        ')' => "）",
        '[' => "「",
        ']' => "」",
        '{' => "『",
        '}' => "』",
        '\\' => "、",
        '<' => "《",
        '>' => "》",
        '~' => "～",
        _ => return None,
    })
}

/// 成對括號: the brackets that are typed as a pair.
const PAIRS: [(char, char); 4] = [('「', '」'), ('『', '』'), ('（', '）'), ('《', '》')];

/// What is right after the caret, as far as the application tells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Next {
    /// the end of the text
    End,
    Char(char),
    /// the application does not let us look
    Unknown,
}

/// How a typed bracket goes into the document.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BracketEdit {
    /// insert it as it is
    Plain,
    /// insert it with this closing bracket, caret in between
    Pair(char),
    /// it is already there: only move the caret past it
    StepOver,
}

/// Decide how the bracket `c` is typed before `next`; `selected` when it replaces
/// selected text.
pub fn bracket_edit(c: char, next: Next, selected: bool) -> BracketEdit {
    if let Some((_, close)) = PAIRS.iter().find(|p| p.0 == c) {
        let room = match next {
            Next::End => true,
            Next::Char(n) => {
                n.is_whitespace() || n == '\0' || "，。！？、；：」』）》〉】〕”’…,.!?;:)]}".contains(n)
            }
            Next::Unknown => false,
        };
        return if room { BracketEdit::Pair(*close) } else { BracketEdit::Plain };
    }
    if !selected && next == Next::Char(c) && PAIRS.iter().any(|p| p.1 == c) {
        return BracketEdit::StepOver;
    }
    BracketEdit::Plain
}

/// Whether the characters around the caret are an empty pair.
pub fn is_empty_pair(around: &str) -> bool {
    let mut chars = around.chars();
    matches!((chars.next(), chars.next(), chars.next()), (Some(a), Some(b), None) if PAIRS.contains(&(a, b)))
}

/// What the text service should do after a key.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    /// the key was consumed (otherwise it goes on to the application)
    pub eaten: bool,
    /// text to insert into the document (ends the composition first)
    pub commit: String,
    /// `commit` ends with a bracket to type by [`bracket_edit`] (成對括號)
    pub bracket: bool,
    /// composition text / candidates may have changed: redraw
    pub refresh: bool,
    /// the user dictionary changed: save it
    pub learned: bool,
    /// Chinese / English mode changed: update the language bar
    pub mode_changed: bool,
    pub beep: bool,
}

impl Outcome {
    fn eaten() -> Self {
        Outcome { eaten: true, refresh: true, ..Default::default() }
    }
}

/// One text service's typing state: the core session plus the candidate page,
/// the highlighted candidate and Chinese / English mode.
#[derive(Default)]
pub struct Controller {
    session: Session,
    /// English mode (toggled by a single Shift tap)
    pub english: bool,
    all: Vec<String>,
    page: usize,
    highlight: usize,
    /// the highlight was moved with ← →, so Space picks it
    moved: bool,
    /// Shift is down and nothing else was pressed since
    shift_tap: bool,
    /// 數字鍵打聲調: plain digits type tones and Shift + digit picks
    pub tone_digits: bool,
    /// the scheme types symbols with the digits (注音 / 大千式): plain digits are input
    pub digit_symbols: bool,
    /// 成對括號: an opening bracket brings its closing one
    pub pairs: bool,
    /// the last key inserted a pair, which Backspace takes back whole
    open_pair: bool,
}

impl Controller {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_composing(&self) -> bool {
        self.session.is_composing()
    }

    pub fn preedit(&self, e: &Engine) -> String {
        self.session.preedit(e)
    }

    /// The focused word inside the preedit, in UTF-16 units.
    pub fn focus(&self, e: &Engine) -> Option<(usize, usize)> {
        self.session.focus_range(e)
    }

    /// Candidates on the current page.
    pub fn page_candidates(&self) -> &[String] {
        let start = (self.page * PAGE).min(self.all.len());
        &self.all[start..(start + PAGE).min(self.all.len())]
    }

    /// Highlighted candidate on the current page.
    pub fn highlight(&self) -> usize {
        self.highlight
    }

    /// (current page, number of pages), both from 1; (0, 0) when there are none.
    pub fn page_info(&self) -> (usize, usize) {
        if self.all.is_empty() {
            (0, 0)
        } else {
            (self.page + 1, self.all.len().div_ceil(PAGE))
        }
    }

    /// Commit whatever is being composed (e.g. the input method is switched away).
    pub fn finish(&mut self, e: &mut Engine) -> Outcome {
        if self.is_composing() {
            self.commit(e)
        } else {
            Outcome::default()
        }
    }

    /// Drop the composition without inserting anything (e.g. the application ended it).
    pub fn reset(&mut self) {
        self.session.cancel();
        self.open_pair = false;
        self.clear_candidates();
    }

    /// The text service inserted an empty pair and left the caret inside.
    pub fn pair_inserted(&mut self) {
        self.open_pair = true;
    }

    pub fn forget_pair(&mut self) {
        self.open_pair = false;
    }

    /// Whether this key deletes the pair just inserted, provided the caret is still
    /// inside it (the text service checks the document).
    pub fn deletes_pair(&self, key: Key, m: Mods) -> bool {
        self.open_pair && key == Key::Backspace && m == Mods::default() && !self.english && !self.is_composing()
    }

    /// TSF's OnTestKeyDown: note the key for Shift-tap detection (TSF does not
    /// call OnKeyDown for keys we decline) and say whether we want it.
    pub fn test_key_down(&mut self, key: Key, m: Mods) -> bool {
        self.shift_tap = key == Key::Shift && !m.ctrl && !m.alt;
        if !matches!(key, Key::Shift | Key::Modifier) && !self.deletes_pair(key, m) {
            self.open_pair = false;
        }
        self.wants(key, m)
    }

    /// Whether the text service wants to see this key down at all. It may say
    /// yes to keys that `key_down` then lets through.
    pub fn wants(&self, key: Key, m: Mods) -> bool {
        let composing = self.is_composing();
        match key {
            Key::Shift | Key::Modifier => false,
            _ if m.ctrl || m.alt => composing,
            Key::Letter(_) if m.caps => true,
            _ if m.caps => composing,
            _ if self.english => false,
            _ if composing => true,
            Key::Letter(_) => !m.shift,
            Key::Digit(_) if self.digit_symbols && !m.shift => true,
            Key::Digit(d) => m.shift && full_width(shifted((b'0' + d) as char)).is_some(),
            Key::Punct(_) => true,
            _ => false,
        }
    }

    /// Handle a key down.
    pub fn key_down(&mut self, e: &mut Engine, key: Key, m: Mods) -> Outcome {
        self.shift_tap = key == Key::Shift && !m.ctrl && !m.alt;
        if matches!(key, Key::Shift | Key::Modifier) {
            return Outcome::default();
        }
        self.open_pair = false;
        let composing = self.is_composing();

        // Caps Lock: English, lowercase unless Shift is held.
        if m.caps && !m.ctrl && !m.alt {
            let mut o = Outcome::default();
            if composing {
                o = self.commit(e);
                o.eaten = false;
            }
            if let Key::Letter(c) = key {
                o.commit.push(if m.shift { c.to_ascii_uppercase() } else { c });
                o.eaten = true;
            }
            return o;
        }
        if self.english {
            return Outcome::default();
        }
        // Alt + digit while composing: forget the learned candidate at that position.
        if m.alt && !m.ctrl && composing {
            if let Key::Digit(d @ 1..=9) = key {
                let index = self.page * PAGE + d as usize - 1;
                return if self.session.forget(e, index) {
                    self.refresh(e);
                    Outcome { learned: true, ..Outcome::eaten() }
                } else {
                    Outcome { eaten: true, beep: true, ..Default::default() }
                };
            }
        }
        if m.ctrl || m.alt {
            if composing {
                let mut o = self.commit(e);
                o.eaten = false;
                return o;
            }
            return Outcome::default();
        }

        match key {
            Key::Backspace | Key::Escape | Key::Enter | Key::Space | Key::Left | Key::Right | Key::Up | Key::Down
            | Key::Tab
                if !composing =>
            {
                Outcome::default()
            }
            Key::Backspace => {
                self.session.backspace(e);
                self.refresh(e);
                Outcome::eaten()
            }
            Key::Escape => {
                self.reset();
                Outcome::eaten()
            }
            Key::Enter if m.shift => {
                let text = self.session.commit_raw();
                self.clear_candidates();
                Outcome { commit: text, ..Outcome::eaten() }
            }
            Key::Enter => self.commit(e),
            Key::Space => {
                if self.moved && self.highlight < self.page_candidates().len() {
                    self.select(e, self.page * PAGE + self.highlight)
                } else if self.session.input(e, ' ') {
                    // 注音: space is the first tone when the last syllable has none
                    self.refresh(e);
                    Outcome::eaten()
                } else {
                    self.commit(e)
                }
            }
            Key::Left | Key::Right => self.step(key == Key::Right),
            Key::Up | Key::Down => {
                let next = self.page as isize + if key == Key::Down { 1 } else { -1 };
                if next >= 0 && (next as usize) * PAGE < self.all.len() {
                    self.page = next as usize;
                    self.highlight = 0;
                    self.moved = false;
                    Outcome::eaten()
                } else {
                    Outcome { eaten: true, beep: true, ..Default::default() }
                }
            }
            Key::Tab => {
                if self.session.move_focus(e, if m.shift { -1 } else { 1 }) {
                    self.refresh(e);
                    Outcome::eaten()
                } else {
                    Outcome { eaten: true, beep: true, ..Default::default() }
                }
            }
            Key::Digit(d) if composing => {
                let c = (b'0' + d) as char;
                let digits_in = self.tone_digits || self.digit_symbols;
                if m.shift != digits_in {
                    // Shift + digit = tone (plain digit with 數字鍵打聲調)
                    return if self.session.input(e, c) {
                        self.refresh(e);
                        Outcome::eaten()
                    } else if digits_in {
                        // not a tone here: send the sentence, then the digit
                        let mut o = self.commit(e);
                        o.commit.push(c);
                        o
                    } else {
                        Outcome { eaten: true, beep: true, ..Default::default() }
                    };
                }
                if !self.page_candidates().is_empty() {
                    let n = d as usize;
                    return if (1..=self.page_candidates().len()).contains(&n) {
                        self.select(e, self.page * PAGE + n - 1)
                    } else {
                        Outcome { eaten: true, beep: true, ..Default::default() }
                    };
                }
                // no candidates (symbol mode): the digit is input
                self.typed(e, c, m, composing)
            }
            Key::Digit(d) => {
                let c = (b'0' + d) as char;
                self.typed(e, if m.shift { shifted(c) } else { c }, m, composing)
            }
            Key::Letter(c) => {
                if m.shift {
                    // Shift + letter: plain uppercase English
                    let mut o = if composing { self.commit(e) } else { Outcome::default() };
                    o.eaten = false;
                    return o;
                }
                self.typed(e, c, m, composing)
            }
            // 注音 keyboards have ㄝ ㄡ on , . : Shift gives the comma and full stop
            Key::Punct(p @ (',' | '.')) if m.shift && e.scheme.uses_key(p) => {
                let mut o = if composing { self.commit(e) } else { Outcome::eaten() };
                o.commit.push(if p == ',' { '，' } else { '。' });
                o.eaten = true;
                o
            }
            Key::Punct(p) => self.typed(e, if m.shift { shifted(p) } else { p }, m, composing),
            Key::Shift | Key::Modifier => Outcome::default(),
            Key::Other => Outcome { eaten: composing, ..Default::default() },
        }
    }

    /// Handle a key up. A Shift released with nothing pressed in between toggles
    /// Chinese / English.
    pub fn key_up(&mut self, e: &mut Engine, key: Key) -> Outcome {
        if key == Key::Shift && std::mem::take(&mut self.shift_tap) {
            return self.toggle_english(e);
        }
        Outcome::default()
    }

    /// Switch Chinese / English; switching to English commits the composition.
    pub fn toggle_english(&mut self, e: &mut Engine) -> Outcome {
        self.english = !self.english;
        let mut o = if self.english && self.is_composing() { self.commit(e) } else { Outcome::default() };
        o.eaten = false;
        o.mode_changed = true;
        o
    }

    /// A printable character: letters (and, in symbol mode, the whole 大千 keyboard)
    /// go to the core; otherwise full-width punctuation or pass-through.
    fn typed(&mut self, e: &mut Engine, c: char, m: Mods, composing: bool) -> Outcome {
        let upper = c.is_ascii_uppercase();
        if !upper && !(c.is_ascii_digit() && !composing && !self.digit_symbols) && self.session.input(e, c) {
            self.refresh(e);
            return Outcome::eaten();
        }
        if let Some(p) = full_width(c) {
            let mut o = if composing { self.commit(e) } else { Outcome::eaten() };
            o.commit.push_str(p);
            o.bracket = self.pairs && PAIRS.iter().any(|(open, close)| p.starts_with([*open, *close]));
            o.eaten = true;
            return o;
        }
        if m.shift || upper {
            let mut o = if composing { self.commit(e) } else { Outcome::default() };
            o.eaten = false;
            return o;
        }
        if composing {
            return Outcome { eaten: true, beep: true, ..Default::default() };
        }
        Outcome::default()
    }

    /// ← → : previous / next candidate, crossing pages.
    fn step(&mut self, forward: bool) -> Outcome {
        let n = self.page_candidates().len();
        if n == 0 {
            return Outcome { eaten: true, beep: true, ..Default::default() };
        }
        if forward {
            if self.highlight + 1 < n {
                self.highlight += 1;
            } else if (self.page + 1) * PAGE < self.all.len() {
                self.page += 1;
                self.highlight = 0;
            }
        } else if self.highlight > 0 {
            self.highlight -= 1;
        } else if self.page > 0 {
            self.page -= 1;
            self.highlight = PAGE - 1;
        }
        self.moved = true;
        Outcome::eaten()
    }

    fn select(&mut self, e: &mut Engine, index: usize) -> Outcome {
        match self.session.select(e, index) {
            Some(text) => {
                self.clear_candidates();
                Outcome { commit: text, learned: true, ..Outcome::eaten() }
            }
            None => {
                self.refresh(e);
                Outcome { learned: true, ..Outcome::eaten() }
            }
        }
    }

    fn commit(&mut self, e: &mut Engine) -> Outcome {
        let text = self.session.commit(e);
        self.clear_candidates();
        Outcome { commit: text, learned: true, ..Outcome::eaten() }
    }

    fn refresh(&mut self, e: &Engine) {
        self.all = if self.session.preedit(e).is_empty() { Vec::new() } else { self.session.candidates(e, MAX_CANDIDATES) };
        self.page = 0;
        self.highlight = 0;
        self.moved = false;
    }

    fn clear_candidates(&mut self) {
        self.all.clear();
        self.page = 0;
        self.highlight = 0;
        self.moved = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zsp_core::{Dictionary, Scheme, UserDict};

    fn engine_with(tsv: &str) -> Engine {
        let (scheme, _) = Scheme::compile(&zsp_core::preset("ziranma").unwrap());
        Engine::new(scheme, Dictionary::from_tsv(tsv).unwrap(), UserDict::default())
    }

    fn engine() -> Engine {
        engine_with(zsp_core::SAMPLE_DICT_TSV)
    }

    const NONE: Mods = Mods { shift: false, ctrl: false, alt: false, caps: false };
    const SHIFT: Mods = Mods { shift: true, ctrl: false, alt: false, caps: false };

    fn typ(c: &mut Controller, e: &mut Engine, keys: &str) {
        for k in keys.chars() {
            let o = c.key_down(e, Key::Letter(k), NONE);
            assert!(o.eaten, "{k} not eaten");
        }
    }

    #[test]
    fn maps_virtual_keys() {
        assert_eq!(from_vk(0x41), Key::Letter('a'));
        assert_eq!(from_vk(0x5A), Key::Letter('z'));
        assert_eq!(from_vk(0x35), Key::Digit(5));
        assert_eq!(from_vk(0x65), Key::Digit(5));
        assert_eq!(from_vk(0xBA), Key::Punct(';'));
        assert_eq!(from_vk(0xC0), Key::Punct('`'));
        assert_eq!(from_vk(0xA0), Key::Shift);
        assert_eq!(from_vk(0x70), Key::Other); // F1
    }

    #[test]
    fn types_and_commits_with_space() {
        let (mut e, mut c) = (engine(), Controller::new());
        typ(&mut c, &mut e, "vswf");
        assert_eq!(c.preedit(&e), "ㄓㄨㄥ ㄨㄣ");
        assert!(!c.page_candidates().is_empty());
        let o = c.key_down(&mut e, Key::Space, NONE);
        assert_eq!((o.eaten, o.commit.as_str()), (true, "中文"));
        assert!(!c.is_composing());
        // not composing: Space goes to the application
        assert!(!c.key_down(&mut e, Key::Space, NONE).eaten);
    }

    #[test]
    fn digit_selects_and_shift_digit_is_a_tone() {
        let (mut e, mut c) = (engine(), Controller::new());
        typ(&mut c, &mut e, "vs");
        let o = c.key_down(&mut e, Key::Digit(4), SHIFT);
        assert!(o.eaten && o.commit.is_empty());
        assert_eq!(c.preedit(&e), "ㄓㄨㄥˋ");
        let o = c.key_down(&mut e, Key::Digit(1), NONE);
        assert_eq!(o.commit, "重");
        assert!(o.learned);
    }

    #[test]
    fn shift_tap_toggles_english() {
        let (mut e, mut c) = (engine(), Controller::new());
        typ(&mut c, &mut e, "vs");
        c.key_down(&mut e, Key::Shift, SHIFT);
        let o = c.key_up(&mut e, Key::Shift);
        assert!(o.mode_changed && c.english);
        assert_eq!(o.commit, "中"); // composition committed on the way to English
        assert!(!c.wants(Key::Letter('a'), NONE));
        assert!(!c.key_down(&mut e, Key::Letter('a'), NONE).eaten);
        // Shift used as a modifier is not a tap
        c.key_down(&mut e, Key::Shift, SHIFT);
        c.key_down(&mut e, Key::Letter('a'), SHIFT);
        assert!(!c.key_up(&mut e, Key::Shift).mode_changed);
        c.key_down(&mut e, Key::Shift, SHIFT);
        c.key_up(&mut e, Key::Shift);
        assert!(!c.english);
        // TSF path: keys we decline only reach OnTestKeyDown
        assert!(!c.test_key_down(Key::Shift, SHIFT));
        assert!(!c.test_key_down(Key::Letter('a'), SHIFT));
        assert!(!c.key_up(&mut e, Key::Shift).mode_changed);
        // Ctrl+Shift (switching keyboards) is not a tap
        c.test_key_down(Key::Modifier, Mods { ctrl: true, ..NONE });
        c.test_key_down(Key::Shift, Mods { ctrl: true, shift: true, ..NONE });
        assert!(!c.key_up(&mut e, Key::Shift).mode_changed);
        assert_eq!(from_vk(0x11), Key::Modifier);
    }

    #[test]
    fn caps_lock_types_lowercase() {
        let (mut e, mut c) = (engine(), Controller::new());
        let caps = Mods { caps: true, ..NONE };
        assert_eq!(c.key_down(&mut e, Key::Letter('a'), caps).commit, "a");
        assert_eq!(c.key_down(&mut e, Key::Letter('a'), Mods { shift: true, ..caps }).commit, "A");
        assert!(!c.key_down(&mut e, Key::Digit(1), caps).eaten);
    }

    #[test]
    fn punctuation_is_full_width() {
        let (mut e, mut c) = (engine(), Controller::new());
        assert_eq!(c.key_down(&mut e, Key::Punct(','), NONE).commit, "，");
        assert_eq!(c.key_down(&mut e, Key::Punct(','), SHIFT).commit, "《");
        assert_eq!(c.key_down(&mut e, Key::Digit(1), SHIFT).commit, "！");
        typ(&mut c, &mut e, "vswf");
        let o = c.key_down(&mut e, Key::Punct('.'), NONE);
        assert_eq!(o.commit, "中文。");
        // a key with no full-width form passes through when idle
        assert!(!c.key_down(&mut e, Key::Punct('='), NONE).eaten);
    }

    #[test]
    fn opening_bracket_pairs_where_there_is_room() {
        for (open, close) in PAIRS {
            for next in [Next::End, Next::Char('\n'), Next::Char(' '), Next::Char('　'), Next::Char('。'), Next::Char(close)] {
                assert_eq!(bracket_edit(open, next, false), BracketEdit::Pair(close), "{open} {next:?}");
            }
            for next in ['中', 'a', '1', open, '「', '(', '😀'] {
                assert_eq!(bracket_edit(open, Next::Char(next), false), BracketEdit::Plain, "{open} {next}");
            }
            assert_eq!(bracket_edit(open, Next::Unknown, false), BracketEdit::Plain);
        }
    }

    #[test]
    fn closing_bracket_steps_over_itself_only() {
        for (_, close) in PAIRS {
            assert_eq!(bracket_edit(close, Next::Char(close), false), BracketEdit::StepOver);
            assert_eq!(bracket_edit(close, Next::Char(close), true), BracketEdit::Plain); // replaces the selection
            for next in [Next::End, Next::Unknown, Next::Char('中'), Next::Char('】')] {
                assert_eq!(bracket_edit(close, next, false), BracketEdit::Plain);
            }
        }
        assert_eq!(bracket_edit('」', Next::Char('』'), false), BracketEdit::Plain);
        assert_eq!(bracket_edit('，', Next::Char('，'), false), BracketEdit::Plain);
    }

    #[test]
    fn brackets_are_marked_only_when_pairs_is_on() {
        let keys = [
            (Key::Punct('['), NONE, "「"),
            (Key::Punct(']'), NONE, "」"),
            (Key::Punct('['), SHIFT, "『"),
            (Key::Punct(']'), SHIFT, "』"),
            (Key::Digit(9), SHIFT, "（"),
            (Key::Digit(0), SHIFT, "）"),
            (Key::Punct(','), SHIFT, "《"),
            (Key::Punct('.'), SHIFT, "》"),
        ];
        for pairs in [true, false] {
            let (mut e, mut c) = (engine(), Controller { pairs, ..Controller::new() });
            for (key, m, text) in keys {
                let o = c.key_down(&mut e, key, m);
                assert_eq!((o.eaten, o.commit.as_str(), o.bracket), (true, text, pairs));
            }
            // the composition goes first; other punctuation is not a bracket
            typ(&mut c, &mut e, "vswf");
            let o = c.key_down(&mut e, Key::Punct('['), NONE);
            assert_eq!((o.commit.as_str(), o.bracket), ("中文「", pairs));
            assert!(!c.key_down(&mut e, Key::Punct(','), NONE).bracket);
            // quotes have no full-width form here: they still go to the application
            assert!(!c.key_down(&mut e, Key::Punct('\''), NONE).eaten);
            assert!(!c.key_down(&mut e, Key::Punct('\''), SHIFT).eaten);
            // English mode
            c.english = true;
            assert_eq!(c.key_down(&mut e, Key::Punct('['), NONE), Outcome::default());
        }
    }

    #[test]
    fn backspace_deletes_only_the_pair_just_inserted() {
        let (mut e, mut c) = (engine(), Controller { pairs: true, ..Controller::new() });
        assert!(!c.deletes_pair(Key::Backspace, NONE));
        c.pair_inserted();
        // Shift going down or up and repeated tests keep it
        c.test_key_down(Key::Shift, SHIFT);
        c.test_key_down(Key::Backspace, NONE);
        assert!(c.deletes_pair(Key::Backspace, NONE));
        assert!(!c.deletes_pair(Key::Backspace, Mods { ctrl: true, ..NONE }));
        // the key itself uses it up
        assert!(!c.key_down(&mut e, Key::Backspace, NONE).eaten);
        assert!(!c.deletes_pair(Key::Backspace, NONE));
        // any other key ends it, also one that only reaches OnTestKeyDown
        c.pair_inserted();
        c.test_key_down(Key::Left, NONE);
        assert!(!c.deletes_pair(Key::Backspace, NONE));
        // while composing, Backspace edits the composition
        c.pair_inserted();
        typ(&mut c, &mut e, "vs");
        c.pair_inserted();
        assert!(!c.deletes_pair(Key::Backspace, NONE));

        for (around, yes) in [("「」", true), ("《》", true), ("「』", false), ("「", false), ("」「", false), ("「」」", false), ("", false)] {
            assert_eq!(is_empty_pair(around), yes, "{around}");
        }
    }

    #[test]
    fn shift_letter_and_ctrl_pass_through_after_commit() {
        let (mut e, mut c) = (engine(), Controller::new());
        typ(&mut c, &mut e, "vs");
        let o = c.key_down(&mut e, Key::Letter('a'), SHIFT);
        assert_eq!((o.eaten, o.commit.as_str()), (false, "中"));
        typ(&mut c, &mut e, "vs");
        let o = c.key_down(&mut e, Key::Letter('c'), Mods { ctrl: true, ..NONE });
        assert_eq!((o.eaten, o.commit.as_str()), (false, "中"));
        assert!(!c.wants(Key::Letter('c'), Mods { ctrl: true, ..NONE }));
    }

    #[test]
    fn enter_backspace_escape() {
        let (mut e, mut c) = (engine(), Controller::new());
        typ(&mut c, &mut e, "vswf");
        assert_eq!(c.key_down(&mut e, Key::Enter, SHIFT).commit, "vswf");
        typ(&mut c, &mut e, "vswf");
        c.key_down(&mut e, Key::Backspace, NONE);
        assert_eq!(c.preedit(&e), "ㄓㄨㄥ ㄨ");
        c.key_down(&mut e, Key::Escape, NONE);
        assert!(!c.is_composing());
        typ(&mut c, &mut e, "vs");
        assert_eq!(c.key_down(&mut e, Key::Enter, NONE).commit, "中");
    }

    #[test]
    fn arrows_highlight_and_page() {
        // 12 characters with the same reading → two pages
        let tsv: String = "一二三四五六七八九十百千".chars().enumerate().map(|(i, ch)| format!("{ch}\tㄓㄨㄥ\t{}\n", 100 - i)).collect();
        let (mut e, mut c) = (engine_with(&tsv), Controller::new());
        typ(&mut c, &mut e, "vs");
        assert_eq!(c.page_info(), (1, 2));
        assert_eq!(c.page_candidates().len(), 9);
        c.key_down(&mut e, Key::Down, NONE);
        assert_eq!(c.page_info(), (2, 2));
        assert_eq!(c.page_candidates()[0], "十");
        assert!(c.key_down(&mut e, Key::Down, NONE).beep);
        // digit picks on the current page
        let o = c.key_down(&mut e, Key::Digit(2), NONE);
        assert_eq!(o.commit, "百");
        // → twice then Space picks the third
        typ(&mut c, &mut e, "vs");
        c.key_down(&mut e, Key::Right, NONE);
        c.key_down(&mut e, Key::Right, NONE);
        assert_eq!(c.highlight(), 2);
        let third = c.page_candidates()[2].clone();
        assert_eq!(c.key_down(&mut e, Key::Space, NONE).commit, third);
    }

    #[test]
    fn alt_digit_forgets() {
        let (mut e, mut c) = (engine(), Controller::new());
        typ(&mut c, &mut e, "vs");
        let i = c.page_candidates().iter().position(|w| w == "鐘").unwrap();
        c.key_down(&mut e, Key::Digit(i as u8 + 1), NONE);
        typ(&mut c, &mut e, "vs");
        assert_eq!(c.page_candidates()[0], "鐘");
        let o = c.key_down(&mut e, Key::Digit(1), Mods { alt: true, ..NONE });
        assert!(o.eaten && o.learned);
        assert_ne!(c.page_candidates()[0], "鐘");
    }

    #[test]
    fn tab_moves_word_focus() {
        let (mut e, mut c) = (engine(), Controller::new());
        typ(&mut c, &mut e, "womztm"); // 我每天
        let before = c.focus(&e);
        assert!(c.key_down(&mut e, Key::Tab, NONE).eaten);
        assert_ne!(c.focus(&e), before);
    }

    #[test]
    fn zhuyin_scheme_types_symbols_on_every_key() {
        let (scheme, _) = Scheme::compile(&zsp_core::preset("zhuyin").unwrap());
        let tsv = "中\tㄓㄨㄥ\t900\n文\tㄨㄣ\t800\n";
        let mut e = Engine::new(scheme, Dictionary::from_tsv(tsv).unwrap(), UserDict::default());
        let mut c = Controller { digit_symbols: true, ..Default::default() };
        assert!(c.wants(Key::Digit(5), NONE));
        for k in [Key::Digit(5), Key::Letter('j'), Key::Punct('/')] {
            assert!(c.key_down(&mut e, k, NONE).eaten); // ㄓ ㄨ ㄥ
        }
        assert!(c.key_down(&mut e, Key::Space, NONE).eaten); // first tone, still composing
        assert!(c.is_composing());
        for k in [Key::Letter('j'), Key::Letter('p'), Key::Digit(6)] {
            c.key_down(&mut e, k, NONE); // ㄨㄣˊ
        }
        assert_eq!(c.key_down(&mut e, Key::Space, NONE).commit, "中文");
        assert_eq!(c.key_down(&mut e, Key::Punct(','), SHIFT).commit, "，");
    }

    #[test]
    fn tone_digits_swaps_digit_roles() {
        let (mut e, mut c) = (engine(), Controller { tone_digits: true, ..Controller::new() });
        typ(&mut c, &mut e, "vs");
        // plain 4 is the tone: 重
        let o = c.key_down(&mut e, Key::Digit(4), NONE);
        assert!(o.eaten && o.commit.is_empty());
        assert_eq!(c.preedit(&e), "ㄓㄨㄥˋ");
        // a second tone is not possible: commit, then the digit
        assert_eq!(c.key_down(&mut e, Key::Digit(3), NONE).commit, "重3");
        // Shift + digit picks
        typ(&mut c, &mut e, "vs");
        let first = c.page_candidates()[0].clone();
        assert_eq!(c.key_down(&mut e, Key::Digit(1), SHIFT).commit, first);
    }

    #[test]
    fn symbol_mode_via_backtick() {
        let (mut e, mut c) = (engine(), Controller::new());
        assert!(c.wants(Key::Punct('`'), NONE));
        assert!(c.key_down(&mut e, Key::Punct('`'), NONE).eaten);
        c.key_down(&mut e, Key::Digit(1), NONE);
        c.key_down(&mut e, Key::Letter('q'), NONE);
        assert_eq!(c.key_down(&mut e, Key::Space, NONE).commit, "ㄅㄆ");
    }
}
