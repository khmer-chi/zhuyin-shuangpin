#!/bin/bash
# Build the macOS input method bundle into target/macos/ZhuyinShuangpin.app
set -euo pipefail
cd "$(dirname "$0")/.."
source "$HOME/.cargo/env" 2>/dev/null || true
cargo build --release -p zsp-ffi
APP=target/macos/ZhuyinShuangpin.app
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources/zh_TW.lproj" "$APP/Contents/Resources/en.lproj"
swiftc -O -import-objc-header macos/zsp.h macos/main.swift macos/InputController.swift \
  -Ltarget/release -lzsp_ffi -framework Cocoa -framework InputMethodKit \
  -o "$APP/Contents/MacOS/ZhuyinShuangpin"
cp macos/Info.plist "$APP/Contents/"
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
