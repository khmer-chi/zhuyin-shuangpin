//! Terminal prototype: type 注音雙拼 keys, pick candidates, watch it learn.
//!
//! Usage: zsp [--scheme scheme.json] [--dict words.tsv] [--user user.json]

use std::io::{self, BufRead, Write};
use std::path::PathBuf;

use zsp_core::{Dictionary, Engine, Scheme, SchemeConfig, Syllable, UserDict};

struct Args {
    scheme: Option<PathBuf>,
    dict: Option<PathBuf>,
    user: PathBuf,
    eval: Option<PathBuf>,
    lm: Option<PathBuf>,
    lambda: Option<f64>,
    build_data: Option<PathBuf>,
}

fn parse_args() -> Result<Args, String> {
    let mut a = Args { scheme: None, dict: None, user: PathBuf::from("user.json"), eval: None, lm: None, lambda: None, build_data: None };
    let mut it = std::env::args().skip(1);
    while let Some(flag) = it.next() {
        let mut val = || it.next().ok_or(format!("{flag} 後面要接檔案路徑"));
        match flag.as_str() {
            "--scheme" => a.scheme = Some(val()?.into()),
            "--dict" => a.dict = Some(val()?.into()),
            "--user" => a.user = val()?.into(),
            "--eval" => a.eval = Some(val()?.into()),
            "--lm" => a.lm = Some(val()?.into()),
            "--build-data" => a.build_data = Some(val()?.into()),
            "--lambda" => a.lambda = Some(val()?.parse().map_err(|_| "--lambda 要接 0 到 1 的數字".to_string())?),
            "-h" | "--help" => {
                println!("zsp [--scheme ziranma|xiaohe|mspy|daqian|鍵位.json] [--dict 詞庫.tsv] [--lm 模型.arpa] [--lambda 0.8] [--user 使用者詞庫.json] [--eval 評估.tsv] [--build-data 輸出資料夾]");
                std::process::exit(0);
            }
            other => return Err(format!("不認得的參數：{other}")),
        }
    }
    Ok(a)
}

fn read(path: &PathBuf) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|e| format!("讀不到 {}：{e}", path.display()))
}

fn build() -> Result<(Engine, PathBuf, Option<PathBuf>), String> {
    let args = parse_args()?;
    // --scheme takes a preset id (xiaohe / ziranma / mspy / daqian) or a JSON file
    let cfg = match &args.scheme {
        None => zsp_core::preset(zsp_core::PRESETS[0].0).expect("default preset"),
        Some(p) => match zsp_core::preset(&p.to_string_lossy()) {
            Some(cfg) => cfg,
            None => SchemeConfig::from_json(&read(p)?).map_err(|e| format!("鍵位檔格式錯誤：{e}"))?,
        },
    };
    let (scheme, conflicts) = Scheme::compile(&cfg);
    for c in &conflicts {
        eprintln!("鍵位衝突：{c:?}");
    }
    // Without flags, use the locally built real data when it exists.
    let local = |p: &str| Some(PathBuf::from(p)).filter(|p| p.exists());
    let dict_path = args.dict.clone().or_else(|| local("data/generated/dict.bin")).or_else(|| local("data/generated/dict.tsv"));
    let lm_path = args.lm.clone().or_else(|| local("data/generated/lm.bin")).or_else(|| local("data/raw/static_lm.arpa"));
    let is_bin = |p: &PathBuf| p.extension().is_some_and(|e| e == "bin");
    let dict = match &dict_path {
        Some(p) if is_bin(p) => Dictionary::open(p)?,
        Some(p) => Dictionary::from_tsv(&read(p)?)?,
        None => Dictionary::from_tsv(zsp_core::SAMPLE_DICT_TSV)?,
    };
    let user = if args.user.exists() {
        UserDict::from_json(&read(&args.user)?).map_err(|e| format!("使用者詞庫格式錯誤：{e}"))?
    } else {
        UserDict::default()
    };
    println!("鍵位：{}（{} 個音節）  詞庫：{} 筆  使用者詞庫：{}", scheme.name, scheme.syllable_count(), dict.len(), args.user.display());
    let mut engine = Engine::new(scheme, dict, user);
    if let Some(p) = &lm_path {
        let lm = if is_bin(p) { zsp_core::Bigram::open(p)? } else { zsp_core::Bigram::from_arpa(&read(p)?)? };
        println!("語言模型：{} 組 bigram", lm.len());
        engine = engine.with_lm(lm);
    }
    if let Some(l) = args.lambda {
        engine.lambda = l;
    }
    if let Some(dir) = &args.build_data {
        // compact, memory-mappable copies for the IME and the iOS keyboard
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let write = |name: &str, bytes: &[u8]| {
            std::fs::write(dir.join(name), bytes).map_err(|e| format!("寫不進 {name}：{e}"))
        };
        write("dict.bin", engine.dict.bytes())?;
        if let Some(lm) = &engine.lm {
            write("lm.bin", lm.bytes())?;
        }
        println!("已寫入 {}", dir.display());
        std::process::exit(0);
    }
    Ok((engine, args.user, args.eval))
}

fn show_syllables(e: &Engine, syls: &[Syllable]) -> String {
    syls.iter()
        .map(|s| format!("{}({})", s.zhuyin, e.scheme.keys_for(&s.zhuyin).unwrap_or_default()))
        .collect::<Vec<_>>()
        .join(" ")
}

fn prompt(stdin: &mut impl BufRead, text: &str) -> Option<String> {
    print!("{text}");
    io::stdout().flush().ok();
    let mut line = String::new();
    match stdin.read_line(&mut line) {
        Ok(0) | Err(_) => None,
        Ok(_) => Some(line.trim_end_matches(['\n', '\r']).to_string()),
    }
}

fn main() {
    let (mut engine, user_path, eval) = match build() {
        Ok(x) => x,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    };
    if let Some(path) = eval {
        let text = read(&path).unwrap_or_else(|e| {
            eprintln!("{e}");
            std::process::exit(1)
        });
        run_eval(&engine, &text);
        return;
    }
    let example: String = ["ㄓㄨㄥ", "ㄨㄣ"].iter().filter_map(|z| engine.scheme.keys_for(z)).collect();
    println!("輸入按鍵後按 Enter（例：{example} ＝ 中文）。:q 離開。\n");
    let stdin = io::stdin();
    let mut stdin = stdin.lock();

    while let Some(line) = prompt(&mut stdin, "鍵> ") {
        if line == ":q" {
            break;
        }
        if line.trim().is_empty() {
            continue;
        }
        let syls = match engine.scheme.parse(&line) {
            Ok(s) => s,
            Err(err) => {
                println!("  ✗ {err}\n");
                continue;
            }
        };
        println!("  {}", show_syllables(&engine, &syls));

        let mut rest: &[Syllable] = &syls;
        let mut committed = String::new();
        let mut picks = 0;
        while !rest.is_empty() {
            let best: String = engine.convert(rest).into_iter().map(|c| c.word).collect();
            let cands = engine.candidates(rest, 9);
            println!("  整句：{committed}[{best}]");
            let list: Vec<String> = cands.iter().enumerate().map(|(i, c)| format!("{}.{}", i + 1, c.word)).collect();
            println!("  {}", list.join("  "));
            let Some(ans) = prompt(&mut stdin, "  Enter 送出整句／數字選詞／x 放棄> ") else { return };
            let ans = ans.trim();
            if ans.is_empty() {
                committed.push_str(&best);
                rest = &[];
            } else if ans == ":q" {
                return;
            } else if ans == "x" {
                committed.clear();
                break;
            } else if let Some(c) = ans.parse::<usize>().ok().and_then(|n| cands.get(n.wrapping_sub(1))) {
                engine.learn(&c.word, &rest[..c.len]);
                committed.push_str(&c.word);
                picks += 1;
                rest = &rest[c.len..];
            } else {
                println!("  請輸入 1–{} 的數字", cands.len());
            }
        }
        if !committed.is_empty() {
            // A sentence built from several picks becomes a new phrase.
            if picks > 1 && committed.chars().count() == syls.len() {
                engine.learn(&committed, &syls);
            }
            println!("  ⇒ {committed}\n");
            if let Err(e) = std::fs::write(&user_path, engine.user.to_json()) {
                eprintln!("  存不了使用者詞庫：{e}");
            }
        }
    }
}

/// Both forms are accepted in Taiwan usage, so the eval doesn't count them as errors.
fn normalize(s: &str) -> String {
    s.chars().map(|c| match c { '臺' => '台', '週' => '周', '裏' => '裡', other => other }).collect()
}

/// Eval file lines: <keys><TAB><expected sentence>. Reports character and sentence accuracy.
fn run_eval(engine: &Engine, text: &str) {
    let (mut chars, mut right, mut sents, mut sents_right) = (0usize, 0usize, 0usize, 0usize);
    for line in text.lines().filter(|l| !l.trim().is_empty() && !l.starts_with('#')) {
        let Some((keys, expected)) = line.split_once('\t') else { continue };
        let got: String = match engine.scheme.parse(keys) {
            Ok(syls) => engine.convert(&syls).into_iter().map(|c| c.word).collect(),
            Err(e) => format!("（{e}）"),
        };
        let (got, expected) = (normalize(&got), normalize(expected));
        let exp: Vec<char> = expected.chars().collect();
        let ok = got.chars().zip(&exp).filter(|(a, b)| a == *b).count();
        chars += exp.len();
        right += ok;
        sents += 1;
        if got == expected.as_str() {
            sents_right += 1;
            println!("  ✓ {expected}");
        } else {
            println!("  ✗ {expected}\n    → {got}");
        }
    }
    println!(
        "\n字正確率 {:.1}%（{right}/{chars}），整句全對 {sents_right}/{sents}",
        100.0 * right as f64 / chars.max(1) as f64
    );
}
