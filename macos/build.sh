#!/bin/bash
# Build the macOS input method bundle into target/macos/ZhuyinShuangpin.app
set -euo pipefail
cd "$(dirname "$0")/.."
source "$HOME/.cargo/env" 2>/dev/null || true
# Apple silicon only; must match LSMinimumSystemVersion in macos/Info.plist
MIN_MACOS=$(/usr/libexec/PlistBuddy -c "Print :LSMinimumSystemVersion" macos/Info.plist)
export MACOSX_DEPLOYMENT_TARGET="$MIN_MACOS"
cargo build --release -p zsp-ffi --target aarch64-apple-darwin
LIB=target/aarch64-apple-darwin/release
APP=target/macos/ZhuyinShuangpin.app
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources/zh_TW.lproj" "$APP/Contents/Resources/en.lproj"
swiftc -O -target "arm64-apple-macos$MIN_MACOS" -import-objc-header macos/zsp.h macos/main.swift macos/InputController.swift macos/SyncWindow.swift macos/Windows.swift \
  -L"$LIB" -lzsp_ffi -framework Cocoa -framework Carbon -framework InputMethodKit -framework Security -framework UserNotifications \
  -o "$APP/Contents/MacOS/ZhuyinShuangpin"
cp macos/Info.plist "$APP/Contents/"
# the schemes' key tables, for the 鍵位圖 window and the second-key hint
mkdir -p "$APP/Contents/Resources/schemes"
cp schemes/*.json "$APP/Contents/Resources/schemes/"
for l in zh_TW en; do
  printf '"CFBundleName" = "注音雙拼";\n"dev.zsp.inputmethod.ZhuyinShuangpin.Hant" = "注音雙拼";\n' > "$APP/Contents/Resources/$l.lproj/InfoPlist.strings"
done
swift macos/make_icon.swift "$APP/Contents/Resources/icon.tiff"
# app icon (Finder, About, System Settings) from macos/AppIcon.png
ICONSET=target/macos/AppIcon.iconset
rm -rf "$ICONSET" && mkdir -p "$ICONSET"
for s in 16 32 128 256 512; do
  sips -z $s $s macos/AppIcon.png --out "$ICONSET/icon_${s}x${s}.png" >/dev/null
  sips -z $((s*2)) $((s*2)) macos/AppIcon.png --out "$ICONSET/icon_${s}x${s}@2x.png" >/dev/null
done
iconutil -c icns "$ICONSET" -o "$APP/Contents/Resources/AppIcon.icns"
codesign --force --sign - "$APP"
echo "built $APP"
