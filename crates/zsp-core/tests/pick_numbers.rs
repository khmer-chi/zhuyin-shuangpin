//! Picking candidate N gives what the list shows at N, with the real dictionary and model
//! (skipped when data/generated is not built).
use std::path::Path;
use zsp_core::{Bigram, Dictionary, Engine, Scheme, Session, Syllable, UserDict};

fn real_engine() -> Option<Engine> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/generated");
    if !dir.join("dict.bin").exists() || !dir.join("lm.bin").exists() {
        eprintln!("data/generated not built: skipped");
        return None;
    }
    let (scheme, _) = Scheme::compile(&zsp_core::preset("ziranma").unwrap());
    let dict = Dictionary::open(&dir.join("dict.bin")).unwrap();
    Some(Engine::new(scheme, dict, UserDict::default()).with_lm(Bigram::open(&dir.join("lm.bin")).unwrap()))
}

fn check(e: &mut Engine, keys: &str) -> Vec<String> {
    let mut s = Session::new();
    for k in keys.chars() { s.input(e, k); }
    let shown = s.candidates(e, 90);
    for (i, want) in shown.iter().enumerate() {
        // a fresh engine each time: a pick is learned and reorders the list
        let e = &mut real_engine().unwrap();
        let mut s = Session::new();
        for k in keys.chars() { s.input(e, k); }
        let got = s.select(e, i).unwrap_or_else(|| s.conversion(e));
        assert!(got.starts_with(want.as_str()), "{keys}: #{} shows {want}, picking it gave {got}", i + 1);
    }
    shown
}

#[test]
fn numbers_pick_what_is_shown() {
    let Some(mut e) = real_engine() else { return };
    // 我嗎 is the sentence and also a dictionary word, which the list hides after the sentence
    let shown = check(&mut e, "woma");
    eprintln!("woma: {:?}", &shown[..shown.len().min(5)]);
    for keys in ["vswf", "womztm", "nihk", "jintmqiqi", "tamf"] {
        check(&mut e, keys);
    }
}

#[test]
fn a_learned_place_name_comes_at_the_last_initial() {
    let Some(mut e) = real_engine() else { return };
    // learned as a word (picking the whole sentence is not learned)
    let syls: Vec<Syllable> = ["ㄒㄧㄣ", "ㄅㄟ", "ㄕ"].iter().map(|z| Syllable { zhuyin: z.to_string(), tone: None }).collect();
    e.learn("新北市", &syls);
    e.learn("新北市", &syls);
    let mut s = Session::new();
    for k in "xnbzu".chars() { s.input(&e, k); } // 新北 + ㄕ…
    let c = s.candidates(&e, 9);
    assert_eq!(c[1], "新北市", "{c:?}"); // after the first candidate, which never moves
    assert_eq!(s.select(&mut e, 1).as_deref(), Some("新北市"));
}

#[test]
fn a_learned_place_name_comes_after_its_first_syllables() {
    let Some(mut e) = real_engine() else { return };
    let syls: Vec<Syllable> = ["ㄊㄞ", "ㄓㄨㄥ", "ㄕ"].iter().map(|z| Syllable { zhuyin: z.to_string(), tone: None }).collect();
    e.learn("臺中市", &syls);
    e.learn("臺中市", &syls);
    let mut s = Session::new();
    for k in "tlvs".chars() { s.input(&e, k); } // 臺中
    let c = s.candidates(&e, 9);
    assert_eq!(c[1], "臺中市", "{c:?}");
    assert_eq!(s.candidate_kinds(&e, 9)[1], b'l');
    // the typed words still come first, and the rest is unchanged
    assert_ne!(c[0], "臺中市");
    assert_eq!(s.select(&mut e, 1).as_deref(), Some("臺中市"));
    // one syllable typed is not enough
    let mut s = Session::new();
    for k in "tl".chars() { s.input(&e, k); }
    assert!(!s.candidates(&e, 9).contains(&"臺中市".to_string()));
}
