#!/bin/bash
# Build the Rust core (crates/zsp-ffi) for iOS devices and the simulator, package it as
# ios/build/ZspFFI.xcframework, and copy the compact data files (dict.bin, lm.bin) into
# ios/build/Data for the keyboard extension.
#
# Data comes from $ZSP_DATA (default: data/generated). Make it with:
#   ./target/release/zsp --dict data/generated/dict.tsv --lm data/raw/static_lm.arpa --build-data data/generated
set -euo pipefail
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
export IPHONEOS_DEPLOYMENT_TARGET=16.0

DATA="${ZSP_DATA:-data/generated}"
for f in dict.bin lm.bin; do
  if [ ! -f "$DATA/$f" ]; then
    echo "找不到 $DATA/$f。先用 zsp --build-data 產生，或設定 ZSP_DATA 指到放 .bin 的資料夾。" >&2
    exit 1
  fi
done

for t in aarch64-apple-ios aarch64-apple-ios-sim; do
  cargo build --release -p zsp-ffi --target "$t"
done

OUT=ios/build
rm -rf "$OUT/ZspFFI.xcframework" "$OUT/include"
mkdir -p "$OUT/include" "$OUT/Data"
cp macos/zsp.h "$OUT/include/zsp.h"
cat > "$OUT/include/module.modulemap" <<'EOF'
module ZspFFI {
  header "zsp.h"
  export *
}
EOF
xcodebuild -create-xcframework \
  -library target/aarch64-apple-ios/release/libzsp_ffi.a -headers "$OUT/include" \
  -library target/aarch64-apple-ios-sim/release/libzsp_ffi.a -headers "$OUT/include" \
  -output "$OUT/ZspFFI.xcframework" >/dev/null
cp "$DATA/dict.bin" "$DATA/lm.bin" "$OUT/Data/"
echo "built $OUT/ZspFFI.xcframework and $OUT/Data"
