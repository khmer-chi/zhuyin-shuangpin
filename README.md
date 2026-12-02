# 注音雙拼輸入法（原型）

每個字兩鍵：第一鍵聲母，第二鍵韻母組合，聲調可選；畫面顯示注音。預設用自然碼雙拼鍵位，也有小鶴、微軟雙拼和大千式注音雙拼。

- `crates/zsp-core`：Rust 核心（鍵位方案、詞庫、選字、使用者學詞）
- `crates/zsp-cli`：終端機試打原型
- `schemes/*.json`：鍵位方案（xiaohe 小鶴、ziranma 自然碼、mspy 微軟、daqian 大千式）；拼音雙拼三套由 `tools/gen_pinyin_schemes.py` 依 RIME 公開規則產生
- `data/sample.tsv`：開發用範例詞庫，頻率是假的
- `trial.html`：網頁試打頁

```
cargo test
cargo run --bin zsp            # 試打（自然碼）：輸入 vswf 按 Enter → 中文
cargo run --bin zsp -- --scheme daqian   # 換鍵位方案
cargo run --bin zsp -- --dict 詞庫.tsv --scheme 鍵位.json --user user.json
```
