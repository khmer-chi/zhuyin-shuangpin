//! Typing benchmark: replays the eval sentences key by key the way the IME shells do
//! (input → preedit → candidates → focus), and reports per-key latency.
//!
//!   cargo run --release -p zsp-cli --example bench -- data/generated [eval.tsv] [repeat]
//!   /usr/bin/time -l …   for peak memory
use std::path::Path;
use std::time::Instant;
use zsp_core::{Bigram, Dictionary, Engine, Scheme, Session, UserDict};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let dir = Path::new(args.get(1).map(String::as_str).unwrap_or("data/generated"));
    let eval = args.get(2).cloned().unwrap_or_else(|| dir.join("eval.tsv").display().to_string());
    let repeat: usize = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(3);

    let t0 = Instant::now();
    let (scheme, _) = Scheme::compile(&zsp_core::preset("ziranma").unwrap());
    let dict = Dictionary::open(&dir.join("dict.bin")).unwrap();
    let mut e = Engine::new(scheme, dict, UserDict::default()).with_lm(Bigram::open(&dir.join("lm.bin")).unwrap());
    let load = t0.elapsed();

    let lines: Vec<(String, String)> = std::fs::read_to_string(&eval)
        .unwrap()
        .lines()
        .filter_map(|l| l.split_once('\t').map(|(k, w)| (k.to_string(), w.to_string())))
        .collect();
    let mut times: Vec<f64> = Vec::new();
    let mut by_len: Vec<(usize, f64)> = Vec::new();
    let mut right = 0;
    for _ in 0..repeat {
        right = 0;
        for (keys, want) in &lines {
            let mut s = Session::new();
            for (i, c) in keys.chars().enumerate() {
                let t = Instant::now();
                s.input(&e, c);
                let pre = s.preedit(&e);
                let cands = s.candidates(&e, 60);
                let _ = s.focus_range(&e);
                let dt = t.elapsed().as_secs_f64() * 1e3;
                std::hint::black_box((pre, cands));
                times.push(dt);
                by_len.push(((i + 1) / 2, dt));
            }
            if s.commit(&mut e) == *want {
                right += 1;
            }
            e.user = UserDict::default(); // don't let learning change later runs
        }
    }
    times.sort_by(|a, b| a.total_cmp(b));
    let pct = |p: f64| times[((times.len() - 1) as f64 * p) as usize];
    let total: f64 = times.iter().sum();
    println!("load {:.1} ms; {} keys; mean {:.3} ms, p50 {:.3}, p90 {:.3}, p99 {:.3}, max {:.3} ms; total {:.0} ms; sentences right {}/{}",
        load.as_secs_f64() * 1e3, times.len(), total / times.len() as f64, pct(0.5), pct(0.9), pct(0.99), times[times.len() - 1], total, right, lines.len());
    // latency by sentence length (syllables so far)
    let mut buckets = std::collections::BTreeMap::<usize, (f64, usize)>::new();
    for (n, dt) in by_len {
        let b = buckets.entry(n / 4 * 4).or_default();
        b.0 += dt;
        b.1 += 1;
    }
    for (n, (sum, k)) in buckets {
        println!("  {:>2}–{:>2} syllables: mean {:.3} ms", n, n + 3, sum / k as f64);
    }
}
