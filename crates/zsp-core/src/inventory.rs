//! Mandarin syllable inventory (Taiwan Zhuyin), written compactly in pinyin.

const GKH: &str = "a e ai ei ao ou an en ang eng u ua uo uai ui uan un uang ong";
const JQX: &str = "i ia ie iao iu ian in iang ing v ve van vn iong";

const INV: &[(&str, &str)] = &[
    ("b", "a o ai ei ao an en ang eng i ie iao ian in ing u"),
    ("p", "a o ai ei ao ou an en ang eng i ie iao ian in ing u"),
    ("m", "a o e ai ei ao ou an en ang eng i ie iao iu ian in ing u"),
    ("f", "a o ei ou an en ang eng u"),
    ("d", "a e ai ei ao ou an en ang eng i ia ie iao iu ian ing u uo ui uan un ong"),
    ("t", "a e ai ao ou an ang eng i ie iao ian ing u uo ui uan un ong"),
    ("n", "a e ai ei ao ou an en ang eng i ie iao iu ian in iang ing u uo uan ong v ve"),
    ("l", "a o e ai ei ao ou an ang eng i ia ie iao iu ian in iang ing u uo uan un ong v ve"),
    ("g", GKH),
    ("k", GKH),
    ("h", GKH),
    ("j", JQX),
    ("q", JQX),
    ("x", JQX),
    ("zh", "a e ai ei ao ou an en ang eng - u ua uo uai ui uan un uang ong"),
    ("ch", "a e ai ao ou an en ang eng - u ua uo uai ui uan un uang ong"),
    ("sh", "a e ai ei ao ou an en ang eng - u ua uo uai ui uan un uang"),
    ("r", "e ao ou an en ang eng - u ua uo ui uan un ong"),
    ("z", "a e ai ei ao ou an en ang eng - u uo ui uan un ong"),
    ("c", "a e ai ao ou an en ang eng - u uo ui uan un ong"),
    ("s", "a e ai ao ou an en ang eng - u uo ui uan un ong"),
    (
        "",
        "a o e ê ai ei ao ou an en ang er i ia io ie iai iao iu ian in iang ing u ua uo uai ui uan un uang ong v ve van vn iong",
    ),
];

fn initial(py: &str) -> &'static str {
    match py {
        "b" => "ㄅ", "p" => "ㄆ", "m" => "ㄇ", "f" => "ㄈ", "d" => "ㄉ", "t" => "ㄊ", "n" => "ㄋ",
        "l" => "ㄌ", "g" => "ㄍ", "k" => "ㄎ", "h" => "ㄏ", "j" => "ㄐ", "q" => "ㄑ", "x" => "ㄒ",
        "zh" => "ㄓ", "ch" => "ㄔ", "sh" => "ㄕ", "r" => "ㄖ", "z" => "ㄗ", "c" => "ㄘ", "s" => "ㄙ",
        "" => "",
        other => panic!("unknown initial {other}"),
    }
}

fn final_(py: &str) -> &'static str {
    match py {
        "a" => "ㄚ", "o" => "ㄛ", "e" => "ㄜ", "ê" => "ㄝ", "ai" => "ㄞ", "ei" => "ㄟ", "ao" => "ㄠ",
        "ou" => "ㄡ", "an" => "ㄢ", "en" => "ㄣ", "ang" => "ㄤ", "eng" => "ㄥ", "er" => "ㄦ",
        "i" => "ㄧ", "ia" => "ㄧㄚ", "io" => "ㄧㄛ", "ie" => "ㄧㄝ", "iai" => "ㄧㄞ", "iao" => "ㄧㄠ",
        "iu" => "ㄧㄡ", "ian" => "ㄧㄢ", "in" => "ㄧㄣ", "iang" => "ㄧㄤ", "ing" => "ㄧㄥ",
        "u" => "ㄨ", "ua" => "ㄨㄚ", "uo" => "ㄨㄛ", "uai" => "ㄨㄞ", "ui" => "ㄨㄟ", "uan" => "ㄨㄢ",
        "un" => "ㄨㄣ", "uang" => "ㄨㄤ", "ong" => "ㄨㄥ",
        "v" => "ㄩ", "ve" => "ㄩㄝ", "van" => "ㄩㄢ", "vn" => "ㄩㄣ", "iong" => "ㄩㄥ",
        "-" => "",
        other => panic!("unknown final {other}"),
    }
}

/// All (initial, final) pairs in Zhuyin. Initial is "" for syllables without one;
/// final is "" for the bare ㄓㄔㄕㄖㄗㄘㄙ syllables.
pub fn syllables() -> Vec<(&'static str, &'static str)> {
    INV.iter()
        .flat_map(|(i, list)| list.split(' ').map(move |f| (initial(i), final_(f))))
        .collect()
}
