//! 注音雙拼 input method core: key scheme, dictionary, conversion and user learning.
//! Platform shells (macOS, Windows, iOS, Android) call into this crate.

mod blob;
pub mod dict;
pub mod engine;
pub mod inventory;
pub mod lm;
pub mod practice;
pub mod scheme;
pub mod session;
pub mod user;

pub use dict::Dictionary;
pub use engine::{Candidate, Engine, DEFAULT_LAMBDA};
pub use lm::Bigram;
pub use practice::{Drill, Press};
pub use scheme::{Conflict, ParseError, Scheme, SchemeConfig, Syllable};
pub use session::Session;
pub use user::UserDict;

/// Built-in key schemes: (id, JSON). The first one is the default.
pub const PRESETS: &[(&str, &str)] = &[
    ("ziranma", include_str!("../../../schemes/ziranma.json")),
    ("xiaohe", include_str!("../../../schemes/xiaohe.json")),
    ("mspy", include_str!("../../../schemes/mspy.json")),
    ("daqian", include_str!("../../../schemes/daqian.json")),
    ("zhuyin", include_str!("../../../schemes/zhuyin.json")),
];

/// Load a built-in scheme by id (xiaohe 小鶴, ziranma 自然碼, mspy 微軟, daqian 大千式注音雙拼, zhuyin 一般注音).
pub fn preset(id: &str) -> Option<SchemeConfig> {
    PRESETS.iter().find(|(k, _)| *k == id).map(|(_, json)| SchemeConfig::from_json(json).expect("preset is valid JSON"))
}
/// A tiny hand-made sample dictionary for development only. Not real frequency data.
pub const SAMPLE_DICT_TSV: &str = include_str!("../../../data/sample.tsv");
