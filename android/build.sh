#!/bin/sh
# Build the Android debug APK: Rust core (cargo-ndk) → jniLibs, dictionaries → assets, Gradle.
# Needs: rustup targets aarch64-linux-android x86_64-linux-android, cargo-ndk, Android SDK + NDK.
# Run from anywhere: android/build.sh
set -eu
HERE=$(cd "$(dirname "$0")" && pwd)
ROOT=$(cd "$HERE/.." && pwd)
DATA=${ZSP_DATA:-/Volumes/ChiLab/zhuyin-shuangpin/data/generated}
SDK=${ANDROID_HOME:-$HOME/Library/Android/sdk}
NDK=${ANDROID_NDK_HOME:-$(ls -d "$SDK"/ndk/* 2>/dev/null | sort -V | tail -n 1)}

for f in dict.bin lm.bin; do
  if [ ! -f "$DATA/$f" ]; then
    echo "error: $DATA/$f is missing. Generate the dictionaries first (see README), or set ZSP_DATA." >&2
    exit 1
  fi
done

echo "== Rust core ($NDK)"
cd "$ROOT"
ANDROID_NDK_HOME="$NDK" cargo ndk -t arm64-v8a -t x86_64 -P 26 \
  -o "$HERE/app/src/main/jniLibs" build --release -p zsp-android

echo "== dictionaries"
mkdir -p "$HERE/app/src/main/assets"
cp "$DATA/dict.bin" "$DATA/lm.bin" "$HERE/app/src/main/assets/"
cp "$ROOT/site/public/data/practice.json" "$HERE/app/src/main/assets/"

echo "== APK"
[ -f "$HERE/local.properties" ] || echo "sdk.dir=$SDK" > "$HERE/local.properties"
cd "$HERE"
./gradlew assembleDebug
echo "APK: $HERE/app/build/outputs/apk/debug/app-debug.apk"
