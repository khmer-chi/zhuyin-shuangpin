#!/bin/bash
# Make the signed, notarized installer target/macos/ZhuyinShuangpin-<version>.pkg.
#
#   ./macos/package.sh                 # release: Developer ID signing + notarization + staple
#   ./macos/package.sh --no-notarize   # signed, not notarized (other Macs will refuse it)
#   ./macos/package.sh --dev           # no certificates: ad-hoc app, unsigned pkg (-dev.pkg), no notarization
#   ./macos/package.sh --skip-build    # reuse target/macos/ZhuyinShuangpin.app
#
# The pkg installs for the current user into ~/Library/Input Methods (no admin password, usable
# without logging out) with dict.bin / lm.bin inside the app's Resources; user files stay in ~/Library/Application Support/ZhuyinShuangpin.
# Env: ZSP_DATA_DIR (default data/generated), ZSP_APP_IDENTITY, ZSP_INSTALLER_IDENTITY,
# ZSP_NOTARY_PROFILE (default zsp-notary; without it, secrets/asc-api-key.json is used).
set -euo pipefail
cd "$(dirname "$0")/.."

TEAM=2JNWA862PG
PROFILE=${ZSP_NOTARY_PROFILE:-zsp-notary}
DEV=0 NOTARIZE=1 BUILD=1
for a in "$@"; do
  case "$a" in
    --dev) DEV=1; NOTARIZE=0 ;;
    --no-notarize) NOTARIZE=0 ;;
    --skip-build) BUILD=0 ;;
    -h|--help) sed -n '2,13p' "$0"; exit 0 ;;
    *) echo "不認得的參數：${a}（可用 --dev、--no-notarize、--skip-build）" >&2; exit 2 ;;
  esac
done

die() { printf '\n✗ %s\n' "$*" >&2; exit 1; }
step() { printf '\n▸ %s\n' "$*"; }

# ---------- preflight: everything that can be missing, before spending time on a build ----------
[ "$(uname -m)" = arm64 ] || die "請在 Apple silicon Mac 上打包（只支援 arm64；Intel Mac 上的安裝程式會說明不支援）。"

DATA=${ZSP_DATA_DIR:-data/generated}
if [ -z "${ZSP_DATA_DIR:-}" ] && [ ! -f "$DATA/dict.bin" ]; then
  # in a git worktree the generated data usually lives in the main checkout
  MAIN=$(cd "$(git rev-parse --git-common-dir 2>/dev/null)/.." 2>/dev/null && pwd) || true
  if [ -n "$MAIN" ] && [ -f "$MAIN/data/generated/dict.bin" ]; then DATA="$MAIN/data/generated"; fi
fi
for f in dict.bin lm.bin; do
  [ -f "$DATA/$f" ] || die "找不到 $DATA/${f}。先照 README「資料」一節產生詞庫和語言模型：
  cargo run --release --bin zsp -- --dict data/generated/dict.tsv --lm data/generated/lm.arpa --build-data data/generated
或用 ZSP_DATA_DIR=<資料夾> 指定 dict.bin、lm.bin 所在位置。"
done

if [ $DEV = 0 ] && [ -z "${ZSP_GOOGLE_DESKTOP_SECRET:-}" ] && [ ! -s secrets/google-desktop-client-secret ]; then
  die "找不到 Google 電腦版用戶端密鑰（secrets/google-desktop-client-secret 或 ZSP_GOOGLE_DESKTOP_SECRET），
沒有它「同步…」無法用 Google 登入。在 git worktree 裡打包時，從主目錄複製 secrets/ 過來或設定環境變數。"
fi

if [ $DEV = 0 ]; then
  APP_ID=${ZSP_APP_IDENTITY:-$(security find-identity -v -p codesigning | grep -o "\"Developer ID Application: [^\"]*($TEAM)\"" | head -1 | tr -d '"' || true)}
  INST_ID=${ZSP_INSTALLER_IDENTITY:-$(security find-identity -v | grep -o "\"Developer ID Installer: [^\"]*($TEAM)\"" | head -1 | tr -d '"' || true)}
  missing=()
  [ -n "$APP_ID" ] || missing+=("Developer ID Application")
  [ -n "$INST_ID" ] || missing+=("Developer ID Installer")
  if [ ${#missing[@]} -gt 0 ]; then
    die "鑰匙圈裡找不到團隊 $TEAM 的憑證：${missing[*]}
建立方式：Xcode → Settings（設定）→ Accounts → 選 Apple ID 與團隊 chi wang ($TEAM) → Manage Certificates…
→ 左下角 ＋ → 分別選「Developer ID Application」和「Developer ID Installer」。
建好後用這兩行確認（應該各看到一筆含 ($TEAM) 的項目）：
  security find-identity -v -p codesigning | grep 'Developer ID Application'
  security find-identity -v | grep 'Developer ID Installer'
只想先試做流程、不簽名：./macos/package.sh --dev"
  fi
  NOTARY=(--keychain-profile "$PROFILE")
  NOTARY_NAME="鑰匙圈設定 $PROFILE"
  if [ $NOTARIZE = 1 ] && ! xcrun notarytool history "${NOTARY[@]}" >/dev/null 2>&1 && [ -s secrets/asc-api-key.json ]; then
    # no keychain profile: the project's App Store Connect API key, as a .p8 only while this runs
    KEYDIR=$(mktemp -d)
    trap 'rm -rf "$KEYDIR"' EXIT
    read -r KEY_ID ISSUER < <(python3 -I - "$KEYDIR/key.p8" <<'PY'
import json, os, sys
d = json.load(open("secrets/asc-api-key.json"))
with os.fdopen(os.open(sys.argv[1], os.O_WRONLY | os.O_CREAT, 0o600), "w") as f:
    f.write(d["key"])
print(d["key_id"], d["issuer_id"])
PY
)
    NOTARY=(--key "$KEYDIR/key.p8" --key-id "$KEY_ID" --issuer "$ISSUER")
    NOTARY_NAME="secrets/asc-api-key.json"
  fi
  if [ $NOTARIZE = 1 ] && ! xcrun notarytool history "${NOTARY[@]}" >/dev/null 2>&1; then
    die "找不到公證（notarization）用的鑰匙圈設定「${PROFILE}」，或它無法登入。在終端機執行（<id> 換成你的 Apple ID 電子郵件）：
  xcrun notarytool store-credentials $PROFILE --apple-id <id> --team-id $TEAM
它會要你輸入「App 專用密碼」：到 https://account.apple.com（appleid.apple.com）→ 登入與安全性 → App 專用密碼 產生一組，自己貼進去（不是 Apple ID 密碼）。
暫時不公證：./macos/package.sh --no-notarize"
  fi
  echo "App 簽名：$APP_ID"
  echo "安裝檔簽名：$INST_ID"
  if [ $NOTARIZE = 1 ]; then echo "公證設定：$NOTARY_NAME"; fi
fi

# ---------- build ----------
APP=target/macos/ZhuyinShuangpin.app
if [ $BUILD = 1 ]; then
  step "建置 App"
  ./macos/build.sh
fi
[ -d "$APP" ] || die "找不到 ${APP}，先執行 ./macos/build.sh（或拿掉 --skip-build）。"

plist() { /usr/libexec/PlistBuddy -c "Print :$1" "$APP/Contents/Info.plist"; }
VERSION=$(plist CFBundleShortVersionString)
BUILD_NO=$(plist CFBundleVersion)
BUNDLE_ID=$(plist CFBundleIdentifier)
MIN_MACOS=$(plist LSMinimumSystemVersion)
PKG_ID="$BUNDLE_ID.pkg"
NAME=ZhuyinShuangpin
if [ $DEV = 1 ]; then OUT=target/macos/$NAME-$VERSION-dev.pkg; else OUT=target/macos/$NAME-$VERSION.pkg; fi
echo "版本 $VERSION ($BUILD_NO)，macOS $MIN_MACOS 以上，arm64"

# ---------- stage: a copy of the app with the data inside (target/macos/*.app stays a dev build) ----------
STAGE=target/macos/pkg
rm -rf "$STAGE"
mkdir -p "$STAGE/root" "$STAGE/scripts" "$STAGE/resources" "$STAGE/packages"
STAGED="$STAGE/root/$NAME.app"
ditto "$APP" "$STAGED"
cp "$DATA/dict.bin" "$DATA/lm.bin" "$STAGED/Contents/Resources/"
xattr -cr "$STAGED"

# ---------- sign the app, nested code first ----------
step "簽名 App"
if [ $DEV = 1 ]; then
  SIGN=(codesign --force --options runtime --sign -)
else
  SIGN=(codesign --force --options runtime --timestamp --sign "$APP_ID")
fi
MAIN_EXE="$STAGED/Contents/MacOS/$(plist CFBundleExecutable)"
# any other Mach-O (helpers, dylibs) gets signed before the bundle that seals it; deepest first
while IFS= read -r f; do
  [ "$f" = "$MAIN_EXE" ] && continue
  if file -b "$f" | grep -q Mach-O; then "${SIGN[@]}" "$f"; fi
done < <(find "$STAGED/Contents" -type f | awk '{ print gsub("/", "/"), $0 }' | sort -rn | cut -d' ' -f2-)
# Developer ID: embed the provisioning profile that allows the iCloud Keychain access group
# (the recovery code shared with the iPhone app). Without it the app works, minus that.
ENT=()
PROFILE_FILE=macos/ZhuyinShuangpin.provisionprofile
if [ $DEV = 0 ] && [ -f "$PROFILE_FILE" ]; then
  PROFILE_END=$(security cms -D -i "$PROFILE_FILE" | plutil -extract ExpirationDate raw -o - - 2>/dev/null || echo "")
  if [ -n "$PROFILE_END" ] && [[ "$PROFILE_END" > "$(date -u +%Y-%m-%dT%H:%M:%SZ)" ]]; then
    cp "$PROFILE_FILE" "$STAGED/Contents/embedded.provisionprofile"
    ENT=(--entitlements macos/ZhuyinShuangpin.entitlements)
    echo "描述檔：${PROFILE_FILE}（到 ${PROFILE_END}）"
  else
    echo "⚠ ${PROFILE_FILE} 已過期或讀不到，這次不含 iCloud 鑰匙圈共用復原碼。"
  fi
elif [ $DEV = 0 ]; then
  echo "⚠ 找不到 ${PROFILE_FILE}，這次不含 iCloud 鑰匙圈共用復原碼。"
fi
"${SIGN[@]}" ${ENT[@]+"${ENT[@]}"} "$STAGED"
codesign --verify --strict --deep --verbose=2 "$STAGED"
codesign -d --verbose=2 "$STAGED" 2>&1 | grep -E '^(Authority|TeamIdentifier|Timestamp|CodeDirectory)' || true

# ---------- installer scripts and texts ----------
cat > "$STAGE/scripts/postinstall" <<'EOS'
#!/bin/bash
# Runs after the app is copied to ~/Library/Input Methods (current-user install, no admin
# password). A per-user input method is picked up right away; /Library ones need a logout.
DEST="${2%/}"
case "$DEST" in */Input\ Methods) ;; *) DEST="$HOME/Library/Input Methods" ;; esac
APP="$DEST/ZhuyinShuangpin.app"
run_as_user() {
  if [ "$(/usr/bin/id -u)" = 0 ]; then
    U=$(/usr/bin/stat -f %Su /dev/console)
    [ -n "$U" ] && [ "$U" != root ] && [ "$U" != loginwindow ] || return 0
    /bin/launchctl asuser "$(/usr/bin/id -u "$U")" /usr/bin/sudo -u "$U" "$@"
  else
    "$@"
  fi
}
# quit the running copy; the system starts the new one the next time the input method is used
run_as_user /usr/bin/pkill -x ZhuyinShuangpin || true
# the text input agent caches the list of input sources; restart it so the new bundle is seen
run_as_user /usr/bin/killall TextInputMenuAgent 2>/dev/null || true
/bin/sleep 1
# register, enable and switch to it (the first time it's used it shows a welcome with the key map)
run_as_user "$APP/Contents/MacOS/ZhuyinShuangpin" --register --select || true
exit 0
EOS
chmod 755 "$STAGE/scripts/postinstall"

cat > "$STAGE/resources/conclusion.html" <<'EOS'
<!DOCTYPE html>
<html lang="zh-Hant"><head><meta charset="utf-8"></head>
<body style="font-family: -apple-system, 'PingFang TC', sans-serif; font-size: 13px;">
<h3>注音雙拼已安裝</h3>
<p>已經切換到「注音雙拼」（選單列的 ㄓ），可以直接打字；第一次使用會顯示鍵位圖，之後從 ㄓ 選單 →「鍵位圖…」也能打開。</p>
<p>如果還是別的輸入法：點選單列的輸入法圖示，選「注音雙拼」。</p>
<p>如果清單裡沒有：打開「系統設定 → 鍵盤 → 輸入方式 → 編輯 → ＋ → 繁體中文」，加入「注音雙拼」。</p>
<p>想用 Caps Lock 切換到 ABC（「系統設定 → 鍵盤 → 輸入方式」裡的「使用大寫鎖定鍵切換 ABC」），第一次安裝後要登出再登入一次才會生效。</p>
<p>更新安裝後，切換一次輸入法就會用新版。學過的詞存在 ~/Library/Application Support/ZhuyinShuangpin，不受更新影響。</p>
</body></html>
EOS

# ---------- component package ----------
step "建立安裝檔"
COMPONENT_PLIST="$STAGE/component.plist"
pkgbuild --analyze --root "$STAGE/root" "$COMPONENT_PLIST" >/dev/null
# install exactly at ~/Library/Input Methods, never "relocate" onto another copy with the same bundle id
/usr/libexec/PlistBuddy -c "Set :0:BundleIsRelocatable false" \
  -c "Set :0:BundleIsVersionChecked false" \
  -c "Set :0:BundleOverwriteAction upgrade" "$COMPONENT_PLIST"
pkgbuild --root "$STAGE/root" --component-plist "$COMPONENT_PLIST" \
  --install-location "/Library/Input Methods" --scripts "$STAGE/scripts" \
  --identifier "$PKG_ID" --version "$VERSION" --min-os-version "$MIN_MACOS" \
  "$STAGE/packages/$NAME.pkg"

cat > "$STAGE/distribution.xml" <<EOS
<?xml version="1.0" encoding="utf-8"?>
<installer-gui-script minSpecVersion="2">
  <title>注音雙拼</title>
  <conclusion file="conclusion.html" mime-type="text/html"/>
  <!-- x86_64 too, only so an Intel Mac reaches the installation check below and says why, instead of a generic refusal -->
  <options customize="never" require-scripts="false" hostArchitectures="arm64,x86_64"/>
  <installation-check script="appleSilicon()"/>
  <script>
  function appleSilicon() {
    if (system.sysctl('hw.optional.arm64') == 1) { return true; }
    my.result.type = 'Fatal';
    my.result.title = '這台 Mac 不能安裝注音雙拼';
    my.result.message = '注音雙拼只支援 Apple 晶片（M1 以後）的 Mac，這台是 Intel 處理器的 Mac。可以在「關於這台 Mac」查看晶片。iPhone 和 Android 版不受影響。';
    return false;
  }
  </script>
  <domains enable_localSystem="false" enable_anywhere="false" enable_currentUserHome="true"/>
  <volume-check>
    <allowed-os-versions><os-version min="$MIN_MACOS"/></allowed-os-versions>
  </volume-check>
  <choices-outline>
    <line choice="default"><line choice="$PKG_ID"/></line>
  </choices-outline>
  <choice id="default"/>
  <choice id="$PKG_ID" visible="false"><pkg-ref id="$PKG_ID"/></choice>
  <pkg-ref id="$PKG_ID" version="$VERSION" onConclusion="none">$NAME.pkg</pkg-ref>
</installer-gui-script>
EOS

rm -f "$OUT"
if [ $DEV = 1 ]; then
  productbuild --distribution "$STAGE/distribution.xml" --resources "$STAGE/resources" \
    --package-path "$STAGE/packages" "$OUT"
else
  productbuild --distribution "$STAGE/distribution.xml" --resources "$STAGE/resources" \
    --package-path "$STAGE/packages" --sign "$INST_ID" --timestamp "$OUT"
  pkgutil --check-signature "$OUT"
fi

# ---------- notarize ----------
if [ $NOTARIZE = 1 ]; then
  step "公證（上傳到 Apple，通常幾分鐘）"
  RESULT="$STAGE/notary.json"
  xcrun notarytool submit "$OUT" "${NOTARY[@]}" --wait --output-format json > "$RESULT" || true
  STATUS=$(plutil -extract status raw "$RESULT" 2>/dev/null || echo "?")
  SUB_ID=$(plutil -extract id raw "$RESULT" 2>/dev/null || echo "")
  if [ "$STATUS" != Accepted ]; then
    cat "$RESULT" >&2
    if [ -n "$SUB_ID" ]; then xcrun notarytool log "$SUB_ID" "${NOTARY[@]}" >&2 || true; fi
    die "公證沒有通過（狀態：${STATUS}）。上面是 Apple 的紀錄。"
  fi
  echo "公證通過（${SUB_ID}）"
  xcrun stapler staple "$OUT"
  xcrun stapler validate "$OUT"
fi

# ---------- Gatekeeper checks ----------
if [ $DEV = 0 ]; then
  step "Gatekeeper 檢查"
  if [ $NOTARIZE = 1 ]; then
    spctl -a -vv -t install "$OUT"
    spctl -a -vv -t execute "$STAGED"
  else
    echo "（沒有公證，Gatekeeper 會拒絕，以下僅供參考）"
    spctl -a -vv -t install "$OUT" || true
    spctl -a -vv -t execute "$STAGED" || true
  fi
fi

printf '\n✓ %s（%s）\n' "$OUT" "$(du -h "$OUT" | cut -f1)"
if [ $DEV = 1 ]; then
  echo "  這是未簽名的測試版，只能在本機用 sudo installer -pkg 或右鍵打開安裝，不要發佈。"
elif [ $NOTARIZE = 0 ]; then
  echo "  已簽名但沒有公證，其他 Mac 下載後會被 Gatekeeper 擋下，不要發佈。"
fi
