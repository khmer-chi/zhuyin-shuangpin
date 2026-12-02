#!/bin/bash
# Install the built input method for the current user and copy the local data files.
set -euo pipefail
cd "$(dirname "$0")/.."
DATA="$HOME/Library/Application Support/ZhuyinShuangpin"
DEST="$HOME/Library/Input Methods/ZhuyinShuangpin.app"
mkdir -p "$DATA" "$HOME/Library/Input Methods"
[ -f data/generated/dict.tsv ] && cp data/generated/dict.tsv "$DATA/"
[ -f data/raw/static_lm.arpa ] && cp data/raw/static_lm.arpa "$DATA/"
pkill -x ZhuyinShuangpin || true
rm -rf "$DEST"
cp -R target/macos/ZhuyinShuangpin.app "$DEST"
swift macos/register.swift "$DEST"
echo "安裝到 ${DEST}；資料在 ${DATA}"
