# 注音雙拼輸入法（原型）

每個字兩鍵：第一鍵聲母，第二鍵韻母組合，聲調可選；畫面顯示注音。預設用自然碼雙拼鍵位，也有小鶴、微軟雙拼和大千式注音雙拼。

- `crates/zsp-core`：Rust 核心（鍵位方案、詞庫、選字、使用者學詞）
- `crates/zsp-cli`：終端機試打原型
- `crates/zsp-ffi`：給各平台外殼用的 C 介面
- `macos/`：macOS 輸入法（Swift + InputMethodKit）
- `schemes/*.json`：鍵位方案（xiaohe 小鶴、ziranma 自然碼、mspy 微軟、daqian 大千式）；拼音雙拼三套由 `tools/gen_pinyin_schemes.py` 依 RIME 公開規則產生
- `data/sample.tsv`：開發用範例詞庫，頻率是假的
- `trial.html`：網頁試打頁

```
cargo test
cargo run --bin zsp            # 試打（自然碼）：輸入 vswf 按 Enter → 中文
cargo run --bin zsp -- --scheme daqian   # 換鍵位方案
cargo run --bin zsp -- --dict 詞庫.tsv --scheme 鍵位.json --user user.json
```

## 真實詞庫（開發用）

原始資料不放進 git（`data/raw/`、`data/generated/` 已忽略）：

```
mkdir -p data/raw && cd data/raw
curl -sSLO https://raw.githubusercontent.com/openvanilla/McBopomofo/master/Source/Data/BPMFBase.txt
curl -sSLO https://raw.githubusercontent.com/openvanilla/McBopomofo/master/Source/Data/BPMFMappings.txt
curl -sSLO https://raw.githubusercontent.com/openvanilla/McBopomofo/master/Source/Data/heterophony1.list
curl -sSL -o naer_freq.xlsx 'https://coct.naer.edu.tw/file/files/%E9%80%9A%E7%94%A8%E8%A9%9E%E9%A0%BB%E8%A1%A8%20-%20%E5%AE%9A%E7%A8%BF1141208.xlsx'
cd ../..
curl -sSL -o data/raw/static_lm.arpa https://codeberg.org/chewing/libchewing-data/media/branch/main/dict/chewing_v4/static_lm.arpa
python3 -I tools/build_dict.py data/raw data/generated/dict.tsv
python3 -I tools/adjust_lm.py data/raw/static_lm.arpa data/lm_adjust.tsv > data/generated/lm.arpa
cargo run --release --bin zsp -- --dict data/generated/dict.tsv --lm data/generated/lm.arpa --build-data data/generated
python3 -I tools/make_eval.py data/generated/dict.tsv schemes/ziranma.json data/eval_sentences.txt > data/generated/eval.tsv
python3 -I tools/make_eval.py data/generated/dict.tsv schemes/ziranma.json data/eval_sentences.txt --tones > data/generated/eval_tones.tsv
cargo run --release --bin zsp -- --eval data/generated/eval.tsv > eval.out   # 有本機資料時會自動載入詞庫與語言模型
python3 -I tools/eval_errors.py data/generated/dict.tsv eval.out              # 錯字分類：聲調能不能救
```

- 讀音：小麥注音 McBopomofo（MIT）。小麥的詞頻（phrase.occ）來源未公開，不使用。
- 詞頻：國家教育研究院〈通用詞頻表〉2025-12-08 定稿（CC BY）。
- 前後文（bigram）：新酷音 libchewing-data `chewing_v4/static_lm.arpa`，以 CC-100 訓練（CC BY 4.0）。內插權重 `--lambda`，預設 0.5。`data/lm_adjust.tsv` 放有通則根據的調整（例如預設用「你」不用「妳」）。
- 目前評估（275 句）：不打聲調字正確率 96.6%、整句全對 215/275；每字都打聲調 98.9%、254/275。評估句是自己寫的，分數偏樂觀。正式商用前要向國教院書面確認授權版本與標示文字。

## macOS 輸入法

```
./macos/build.sh     # 產生 target/macos/ZhuyinShuangpin.app
./macos/install.sh   # 裝到 ~/Library/Input Methods，並把詞庫、模型複製到 ~/Library/Application Support/ZhuyinShuangpin
```

接著到「系統設定 → 鍵盤 → 輸入方式 → 編輯 → ＋ → 繁體中文」加入「注音雙拼」。

按鍵：字母打雙拼；每個字後面可以按 Shift＋數字打聲調（1–4 一到四聲、5 輕聲，可省略）；空白或 Enter 送出整句；1–9 選字（選完會學起來）；Shift＋Enter 送出原本的英文字母；Esc 取消；Delete 刪掉最後一個字（還沒打完的字只刪一鍵）；標點自動轉全形；Shift＋字母直接打英文。

- ← → 選上一個／下一個候選字（按空白選取），↑ ↓ 候選字翻頁。Tab／Shift＋Tab 移到句子裡的其他詞（粗底線標示），再選字換掉那個詞；連續選的字會合成詞學起來（課＋金→課金）。選單「數字鍵打聲調」打開後，數字直接打聲調、Shift＋數字選字（聲調可大幅減少選字，見下方評估）。候選第 1 個永遠是那個位置原本自動選的詞，選錯了按 1 就還原；只有送出時還留著的選字才會學。
- 選過的字詞會排到最前面（即使上下文偏好別的字）。選錯了：在候選列表按 Option＋數字，把那個學到的字詞忘掉。
- 單按一下 Shift 切換中／英文；開著 Caps Lock 時打小寫英文（加 Shift 打大寫）。
單獨打注音符號：只打第一鍵再按空白（`b` 空白 → ㄅ），或用數字從候選選（`a` → ㄚ ㄞ ㄠ ㄢ ㄤ）；或先按 `` ` `` 進入符號模式，照大千鍵盤位置連續打（`` ` `` `1qa` 空白 → ㄅㄆㄇ）。
使用者詞庫存在 `~/Library/Application Support/ZhuyinShuangpin/user.json`。

換鍵位：點選單列的 ㄓ 圖示 →「鍵位方案」，可選自然碼、小鶴、微軟雙拼、大千式（實驗；數字鍵還會跟選字衝突），立即生效，選擇記在同一資料夾的 `settings.json`。要用自己的鍵位，把方案檔存成 `scheme.json` 放進資料夾（選單「打開資料夾」），選單就會多出「自訂」。
