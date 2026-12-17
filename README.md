# 注音雙拼輸入法（原型）

每個字兩鍵：第一鍵聲母，第二鍵韻母組合，聲調可選；畫面顯示注音。預設用自然碼雙拼鍵位，也有小鶴、微軟雙拼、大千式注音雙拼，以及一般的注音（大千）模式。

- `crates/zsp-core`：Rust 核心（鍵位方案、詞庫、選字、使用者學詞）
- `crates/zsp-cli`：終端機試打原型
- `crates/zsp-ffi`：給各平台外殼用的 C 介面
- `macos/`：macOS 輸入法（Swift + InputMethodKit）
- `schemes/*.json`：鍵位方案（xiaohe 小鶴、ziranma 自然碼、mspy 微軟、daqian 大千式、zhuyin 一般注音）；拼音雙拼三套由 `tools/gen_pinyin_schemes.py` 依 RIME 公開規則產生
- `data/sample.tsv`：開發用範例詞庫，頻率是假的
- `trial.html`：網頁試打頁（開發用）
- `site/public/`：官網 zhuyin.taiwan.im（`index.html` 介紹、下載、常見問題；`practice.html` 網頁練習；`what-is-zhuyin-shuangpin.html` 教學文章；`privacy.html` 隱私權政策）

Android 設定頁的「練習打字」和 iPhone App 的「練習」分頁：照字按鍵練目前的鍵位，單字、詞語、弱點三種模式；字表來自 `site/public/data/practice.json`，判定在 `crates/zsp-core/src/practice.rs`。

網頁練習頁 `site/public/practice.html`（zhuyin.taiwan.im/practice）多了「關卡」模式（預設）：依 `practice.json` 字表裡韻母出現的多寡排序（字表按詞頻排，以 1／名次加權），每關多 6 個韻母，聲母一開始全開；最近 20 題按鍵正確率達 90% 解鎖下一關，已解鎖的關卡可以手動選。每鍵熟練度（答對 +1、答錯 −2，半衰期 7 天）以鍵盤熱度色顯示；「弱點」模式改用會衰減的錯誤分數（半衰期 3 天）；每天 3 分鐘目標與連續達標天數；速度紀錄只跟自己的最佳比。紀錄都存在瀏覽器的 localStorage（`zsp-` 開頭，依鍵位分開）。純邏輯在頁面裡的 `PracticeLogic`（`<script id="practice-logic">`，可用 node `require` 測試）。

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
- 效能：`cargo run --release -p zsp-cli --example bench -- data/generated` 依評估句逐鍵重播（輸入 → 畫面文字 → 候選 → 焦點）。2026-12 在 M 系列 Mac：平均每鍵 0.26 ms、p99 1.7 ms、16–19 字長句 1.7 ms；實際占用記憶體約 4 MB（詞庫與語言模型用 mmap，lm.bin 11 MB、dict.bin 7.7 MB）。
- 目前評估（275 句）：不打聲調字正確率 96.6%、整句全對 215/275；每字都打聲調 98.9%、254/275。評估句是自己寫的，分數偏樂觀。正式商用前要向國教院書面確認授權版本與標示文字。

## macOS 輸入法

```
./macos/build.sh     # 產生 target/macos/ZhuyinShuangpin.app
./macos/install.sh   # 裝到 ~/Library/Input Methods，並把詞庫、模型複製到 ~/Library/Application Support/ZhuyinShuangpin
```

接著到「系統設定 → 鍵盤 → 輸入方式 → 編輯 → ＋ → 繁體中文」加入「注音雙拼」。

**發佈安裝檔（.pkg）**：

```
./macos/package.sh               # 簽名 + 公證 + staple → target/macos/ZhuyinShuangpin-<版本>.pkg
./macos/package.sh --dev         # 沒有憑證時試做：不簽名、不公證（-dev.pkg，不要發佈）
./macos/package.sh --no-notarize # 簽名但不公證
```

- 版本號取自 `macos/Info.plist` 的 `CFBundleShortVersionString`；發新版前改它（和 `CFBundleVersion`）。
- 需要（一次性）：團隊 2JNWA862PG 的「Developer ID Application」與「Developer ID Installer」憑證（只有帳號持有人能建立，Xcode 不行就到 developer.apple.com 用 CSR 建）；公證帳號用 App Store Connect API 金鑰：`xcrun notarytool store-credentials zsp-notary --key ~/.appstoreconnect/private_keys/AuthKey_<ID>.p8 --key-id <ID> --issuer <Issuer ID>`（也可以改用 `--apple-id` 加 App 專用密碼）。沒有這個鑰匙圈設定時，直接用 `secrets/asc-api-key.json`。缺什麼腳本會說。
- 詞庫與模型讀 `data/generated/dict.bin`、`lm.bin`（或 `ZSP_DATA_DIR`），打包進 App 的 `Contents/Resources`。
- 只裝給目前的使用者：`~/Library/Input Methods/ZhuyinShuangpin.app`（不用管理者密碼、不用登出，和 `install.sh` 的開發版是同一個位置，會直接蓋掉它）。只支援 Apple silicon、macOS 13 以上；在 Intel Mac 上打開安裝檔會直接說明不支援。安裝後（postinstall）自動結束舊版、重新啟動 TextInputMenuAgent、登錄並啟用輸入法，再切換到注音雙拼；第一次使用時會顯示一次歡迎畫面和鍵位圖。舊版 .pkg 若裝過 `/Library/Input Methods/ZhuyinShuangpin.app`，要自己刪掉（`sudo rm -rf`），兩份同時存在時系統不一定用新的。使用者的 `user.json`、`settings.json` 仍在 `~/Library/Application Support/ZhuyinShuangpin`。
- App 啟動時，`Contents/Resources` 有 dict.bin 和 lm.bin 就用那份，否則（`install.sh` 的開發版）讀使用者資料夾裡的。

按鍵：字母打雙拼；每個字後面可以按 Shift＋數字打聲調（1–4 一到四聲、5 輕聲，可省略）；空白或 Enter 送出整句；1–9 選字（選完會學起來）；Shift＋Enter 送出原本的英文字母；Esc 取消；Delete 刪掉最後一個字（還沒打完的字只刪一鍵）；刪字時前面的字維持原樣（打「麒麟」刪掉「麟」，留下的是「麒」，不會變回「其」），接著打別的字，「麒」也會留著；但重打的音和刪掉的很像（打錯重打）、下一個字能和那個位置組成詞（「甜點」刪「點」改打ㄑㄧ →「天氣」），或補打的聲調不合時，會重新選；標點自動轉全形（選單「標點：全形／半形」可改；`"` `'` 輪流打「」『』，`/` 打、）；Shift＋字母直接打英文；組字時按到其他符號鍵，先送出句子再打那個符號。組字區預設顯示轉換好的字（焦點詞粗底線），選單「組字區顯示注音」可改回注音；第二鍵接不上時，游標下方會列出可以接的鍵。

- 跟內建注音一樣：← →（或 Tab／Shift＋Tab）移到句子裡的其他詞（粗底線標示），↓ 或空白展開那個詞的候選；展開後 ← → 移動反白、空白或 Enter 選取、↓ ↑ 翻頁（第一頁按 ↑ 或 Esc 收起）。候選列表裡 ⏎ 開頭的是整句，• 結尾的是學過的詞。也可以直接按數字選字換掉焦點詞；連續選的字會合成詞學起來（課＋金→課金）。選單「數字鍵打聲調」打開後，數字直接打聲調、Shift＋數字選字，展開候選後數字也能直接選（聲調可大幅減少選字，見下方評估）。候選第 1 個永遠是那個位置原本自動選的詞，選錯了按 1 就還原；只有送出時還留著的選字才會學。
- 選過的字詞會排到最前面（即使上下文偏好別的字）。選錯了：在候選列表按 Option＋數字，把那個學到的字詞忘掉（游標下方會顯示「已忘記：…」）；選單「學過的詞…」可以搜尋、刪除或全部重設。選單「鍵位圖…」顯示目前方案每個鍵的聲母和韻母。
- 單按一下 Shift 切換中／英文（預設開，選單可關）；英文模式時游標下方一直顯示「英」。開著 Caps Lock 時跟系統一樣打大寫英文。
**注音（大千）模式**：一鍵一個注音符號，跟一般注音輸入法一樣。空白在最後一個字還沒有聲調時是一聲，再按一次才送出；6 3 4 7 是二三四聲和輕聲。數字和 `, . / ; -` 都是注音鍵，所以選字改用 Shift＋數字（或按 ↓ 展開候選後直接按數字），Shift＋`,` `.` 打全形逗號、句號。Delete 在字還沒打聲調時一次刪一個符號。注音模式和大千式注音雙拼在所有平台都這樣處理（iPhone 會多一排數字鍵）。

單獨打注音符號：只打第一鍵再按空白（`b` 空白 → ㄅ），或用數字從候選選（`a` → ㄚ ㄞ ㄠ ㄢ ㄤ）；或先按 `` ` `` 進入符號模式，照大千鍵盤位置連續打（`` ` `` `1qa` 空白 → ㄅㄆㄇ）。
使用者詞庫存在 `~/Library/Application Support/ZhuyinShuangpin/user.json`。

換鍵位：點選單列的 ㄓ 圖示 →「鍵位方案」，可選自然碼、小鶴、微軟雙拼、大千式、注音（大千），立即生效，選擇記在同一資料夾的 `settings.json`。要用自己的鍵位，把方案檔存成 `scheme.json` 放進資料夾（選單「打開資料夾」），選單就會多出「自訂」。同一個選單的「同步…」可以登入 Google、在多台裝置間同步學過的詞（見下方「加密同步」）。

## iPhone 上傳 TestFlight

```
cd ios
xcodebuild -project ZhuyinShuangpin.xcodeproj -scheme ZhuyinApp -configuration Release \
  -destination 'generic/platform=iOS' -archivePath build/ZhuyinShuangpin.xcarchive -allowProvisioningUpdates archive
xcodebuild -exportArchive -archivePath build/ZhuyinShuangpin.xcarchive -exportOptionsPlist export.plist \
  -exportPath build/export -allowProvisioningUpdates   # method app-store-connect、destination upload、固定私人 team；build 號在 project.yml 自己加
```

用 Xcode 裡登入的帳號持有人身分簽名（「App 管理」權限的 API 金鑰不能用雲端發佈憑證）。App Store Connect 上的 App：注音雙拼（SKU zhuyin-shuangpin-ios，主要語言繁體中文）。

## Android 上傳 Google Play

```
ZSP_VERSION_CODE=<每次加一> ./android/build.sh --release   # → android/app/build/outputs/bundle/release/app-release.aab
bundle exec fastlane android beta                       # 上傳到封閉測試（Alpha），版本資訊放 fastlane/metadata/android/zh-TW/changelogs/<versionCode>.txt
```

上傳金鑰在 `secrets/android-upload.jks`，密碼在 `secrets/android-upload.properties`（都不進 git，**要另外備份**；弄丟了要請 Google Play 重設上傳金鑰）。Google Play 用自己的應用程式簽署金鑰重新簽名，所以 Google 登入的 Android OAuth 用戶端要加上 Play Console「應用程式完整性」裡那把金鑰的 SHA-1。Play Console：開發者帳戶 sheepskinwolf（個人），App「注音雙拼」，套件 `im.taiwan.zhuyin`。

## 加密同步（伺服器已上線；iPhone、Android、Mac、Windows 已接上）

學過的詞可以在多台裝置間同步，伺服器只看得到加密過的資料。

- 第一台裝置安靜地產生一組**復原碼**（32 個字元，不要求使用者抄），加密金鑰由它導出（HKDF-SHA256 → XChaCha20-Poly1305），只存在裝置上。弄丟所有裝置上的復原碼，雲端資料就救不回來（本機詞庫不受影響）。
- 新裝置拿到復原碼的方式（`crates/zsp-sync/src/pair.rs`），依序：
  1. **iCloud 鑰匙圈**（iPhone、Mac）：可同步的鑰匙圈項目，服務 `im.taiwan.zhuyin.sync.code`、帳號 `code`、群組 `2JNWA862PG.im.taiwan.zhuyin.shared`。同一個 Apple ID 的裝置登入後自動帶入，用同步驗證，碼不對就忽略。Mac 版要嵌入 Developer ID 描述檔 `macos/ZhuyinShuangpin.provisionprofile` 才有這個權限（`package.sh` 會放進去；`build.sh` 的開發版沒有）。
  2. **QR 配對**（`ZSP:P:…`）：新裝置產生一次性 X25519 金鑰，QR 裡是公鑰；已同步的手機掃描後把復原碼加密給它，放在伺服器 `/v1/pair/{id}`（同帳號、10 分鐘、讀一次就刪）。公鑰經相機傳遞，伺服器只轉送密文、也換不掉公鑰。
  3. **電腦顯示復原碼 QR**（`ZSP:C:…`）：給新手機掃，不經伺服器。
  4. 手動輸入（只有兩台都是電腦時才需要）。
- 每個詞分裝置計次、忘掉的詞會留下記錄，所以合併順序不影響結果，在一台忘掉的詞也不會被別台的舊資料同步回來（`zsp-core` 的 `UserDict::merge`）。
- `crates/zsp-sync`：復原碼、加解密、同步流程（下載 → 合併 → 有新東西才上傳；別台剛寫過就重來）。
- `sync/`：Cloudflare Worker + D1。登入用 Google／Apple 的 ID token 換工作階段，每個帳號存一份加密資料和版本號。也能刪除帳號（App Store 規定）。

```
cd sync
./test/run.sh          # 全新的本機 D1 + wrangler dev（埠 8790），API 測試跑兩次：不需訂閱、需要訂閱
RUST=1 ./test/run.sh   # 連 zsp-sync／zsp-ffi／zsp-android 經伺服器同步的 ignored 測試一起跑
```

`test/run.sh` 用 `node test/env.mjs` 產生的環境：假登入（`DEV_LOGIN=1`）、測試用的假 Apple 根憑證（`APPLE_TEST_ROOT`）、指向 `api.mjs` 內建假 Play API 的服務帳戶。這些只在 `DEV_LOGIN=1` 時有效；測試金鑰在 `sync/test/fixtures`（`make-fixtures.sh` 可重做，不保護任何東西）。手動開：`printf 'DEV_LOGIN=1\n' > .dev.vars && npx wrangler d1 migrations apply zsp-sync --local && npx wrangler dev --port 8790`，再 `node test/api.mjs`（沒有測試環境時購買的部分會略過）。

伺服器已部署在 `https://sync.zhuyin.taiwan.im`（D1 資料庫 `zsp-sync`，正式環境沒有假登入）。改了程式或資料表：

```
cd sync
npx wrangler d1 migrations apply zsp-sync --remote   # 有新的 migrations 才需要
npx wrangler deploy
```

Google 登入已設定（Cloud 專案 `zhuyin-shuangpin`，同意畫面已正式發布，任何 Google 帳號都能登入）。iPhone（關於 → 同步學過的詞；Apple／Google 登入）和 Android（設定 → 同步設定；Google 登入，Credential Manager）已接上；Android 正式版要把 release 簽章的 SHA-1 加進 OAuth 用戶端。Mac、Windows 見下方。訂閱見下方「同步方案」；Mac／Windows 還沒有購買畫面，伺服器回 402 時顯示「需要訂閱」。

**Mac／Windows（只有 Google 登入）**：輸入法選單（Mac 選單列 ㄓ 圖示、Windows 工作列 中/英 按鈕右鍵）→「同步…」。登入在預設瀏覽器進行（Google 的 installed-app 流程：`http://127.0.0.1:<隨機埠>/` 接回呼 + PKCE，程式在 `crates/zsp-sync/src/oauth.rs`，feature `desktop-oauth`，兩個平台共用）。第一台裝置自動產生復原碼；新裝置用 iCloud 鑰匙圈（Mac）、QR 配對或手動輸入取得；之後使用輸入法時安靜同步，最多每 10 分鐘一次（在詞庫複本上連網，結果再合併回執行中的引擎，打字不用等）。

- **要先設定**：Google「桌面」用戶端（`999109964231-pkcvrjshfv7kd35omphnbjpo89kvvl8k`）換 token 時一定要帶 client secret（Google 說明這種密鑰不算機密，會跟著 App 發佈，但不放進 git）。建置前放進 `secrets/google-desktop-client-secret`（已忽略）或環境變數 `ZSP_GOOGLE_DESKTOP_SECRET`，`./macos/build.sh`、`windows/package.sh` 會編進去；沒有的話登入會顯示「缺少桌面用戶端密鑰」。
- Mac：token 和復原碼存在登入鑰匙圈（服務名 `dev.zsp.inputmethod.ZhuyinShuangpin.sync`）。開發版是臨時簽名，每次重編後第一次讀鑰匙圈可能會詢問。看畫面不用安裝：`target/macos/ZhuyinShuangpin.app/Contents/MacOS/ZhuyinShuangpin --sync-window signin|progress|new|enter|ready|joining|pair|pair-wait|joined|showcode|showqr [--snapshot 檔名.png]`（假資料，不存不傳）。
- Windows：同步視窗跑在自己的程序（`rundll32 zhuyin_shuangpin.dll,SyncWindow`，不在打字的 App 裡等瀏覽器）；token 和復原碼用 DPAPI 加密存在 `%APPDATA%\ZhuyinShuangpin\sync.dat`，上次同步時間在 `sync-state.json`。Windows 上 HTTPS 用系統的 SChannel 和憑證庫（交叉編譯不需要 C 工具鏈）。還沒在真的 Windows 上跑過。
- 沒做 Mac 的 Sign in with Apple：要在 Developer ID 版本嵌入有 Sign in with Apple 能力的描述檔（輸入法的 bundle id 要另建 App ID、併入 `im.taiwan.zhuyin` 的群組），伺服器的 `APPLE_CLIENT_IDS` 也要加上它。帳號依登入身分區分：iPhone 用 Apple 登入的帳號和 Google 帳號是兩個帳號，就算輸入同一組復原碼也不會互通；要讓電腦一起同步，手機請改用 Google 登入。

### 同步方案（訂閱）

打字永遠免費；同步是付費功能，只用 App 內購買：年繳（主要）`im.taiwan.zhuyin.sync.yearly`、月繳 `im.taiwan.zhuyin.sync.monthly`，App Store 訂閱群組「同步方案」，Google Play 用同樣的訂閱 ID，基本方案 `yearly`／`monthly`。價格與免費試用在商店後台設定，App 顯示商店給的在地價格。

- 伺服器（`sync/src/purchase.ts`、`apple.ts`、`google.ts`，資料表 `migrations/0002_subscriptions.sql`）：
  - `GET /v1/me` → `{subscribed, expires (ms|null), platform, product_id, required}`
  - `POST /v1/purchase/apple {signedTransaction}`：StoreKit 2 的 JWS 在伺服器上直接驗（x5c 憑證鏈到內嵌的 Apple Root CA - G3、Apple 的標記 OID、bundle id、產品、到期、退款），回傳同 `/v1/me`
  - `POST /v1/purchase/google {productId, purchaseToken}`：用服務帳戶呼叫 Play Developer API `purchases.subscriptionsv2.get`；沒設 `GOOGLE_PLAY_SERVICE_ACCOUNT` 回 503
  - `POST /v1/notifications/apple`：App Store Server Notifications V2（同樣驗簽）；`POST /v1/notifications/google?token=…`：Play 即時開發人員通知（Pub/Sub 推送），只會向 Google 重查伺服器已知的 purchase token
  - 一筆訂閱屬於最後回報它的帳號（換帳號後「恢復購買」會搬過去）；比較舊的商店資料不會蓋掉新的
  - `REQUIRE_SUBSCRIPTION="1"` 時，`GET/PUT /v1/dict` 沒有有效訂閱回 `402 {"error":"subscription required"}`；登入、登出、`/v1/me`、購買、刪除帳號不受影響。`wrangler.jsonc` 預設 `"0"`，現在的測試者照常用
- `zsp-sync`：`Client::me()`、`report_apple()`、`report_google()`、`Error::PaymentRequired`；C 介面 `zsp_sync_me`、`zsp_sync_report_apple`（狀態 `-7` = 需要訂閱）；JNI `syncMe`、`syncReportGoogle`（錯誤種類 `payment_required`）
- iPhone（StoreKit 2，`ios/App/Store.swift`）：伺服器要求訂閱而帳號沒有時，同步畫面改顯示方案、購買、恢復購買、隱私權政策與 Apple 標準 EULA；交易送伺服器確認後才 `finish()`；App 啟動時處理 `Transaction.updates`。`ios/StoreKit/Products.storekit`（測試用價格）已設在 scheme 的 Run（Xcode 執行時可在模擬器試買；模擬器的交易是 Xcode 本機簽的，正式伺服器不會接受）。`-syncDemo paywall` 可截圖
- Android（Play Billing 9.1.0，`Billing.kt`）：同樣的流程；伺服器確認後才 acknowledge，沒確認的購買下次打開同步畫面會重送；恢復購買 = `queryPurchasesAsync`

伺服器設定（部署時）：

```
cd sync
npx wrangler secret put GOOGLE_PLAY_SERVICE_ACCOUNT   # 貼上 Play 服務帳戶的 JSON 金鑰
npx wrangler secret put GOOGLE_RTDN_TOKEN             # 任一長亂數；Pub/Sub 推送網址加 ?token=<它>
# 要開始收費時，把 wrangler.jsonc 的 REQUIRE_SUBSCRIPTION 改成 "1" 再 deploy
```

商店後台：App Store Connect 要簽「付費 App」協議、建訂閱群組和兩個產品、把 App Store Server Notifications（V2）的正式與沙盒網址都設成 `https://sync.zhuyin.taiwan.im/v1/notifications/apple`；Play Console 建兩個訂閱（基本方案 `yearly`／`monthly`）、建服務帳戶並在「使用者和權限」給它看財務資料／管理訂單的權限、在 Pub/Sub 建主題（授權 `google-play-developer-notifications@system.gserviceaccount.com` 發布）和推送訂閱到 `https://sync.zhuyin.taiwan.im/v1/notifications/google?token=…`，再在「營利設定」填主題名稱。

## 授權

程式碼以 [GNU GPL v3](LICENSE) 授權。詞庫與詞頻資料沿用各自的授權：國家教育研究院《通用詞頻表》CC BY、McBopomofo（小麥注音）MIT、libchewing 資料 CC BY 4.0；雙拼方案規則參考 RIME rime-double-pinyin。
