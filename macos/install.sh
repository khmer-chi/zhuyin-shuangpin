#!/bin/bash
# Install the built input method for the current user and copy the local data files.
set -euo pipefail
cd "$(dirname "$0")/.."
DATA="$HOME/Library/Application Support/ZhuyinShuangpin"
DEST="$HOME/Library/Input Methods/ZhuyinShuangpin.app"
mkdir -p "$DATA" "$HOME/Library/Input Methods"
# compact memory-mapped data (build with: zsp --build-data data/generated); drop old text copies
if [ -f data/generated/dict.bin ]; then
  cp data/generated/dict.bin "$DATA/" && rm -f "$DATA/dict.tsv"
elif [ -f data/generated/dict.tsv ]; then
  cp data/generated/dict.tsv "$DATA/"
fi
if [ -f data/generated/lm.bin ]; then
  cp data/generated/lm.bin "$DATA/" && rm -f "$DATA/static_lm.arpa"
elif [ -f data/raw/static_lm.arpa ]; then
  cp data/raw/static_lm.arpa "$DATA/"
fi
pkill -x ZhuyinShuangpin || true
rm -rf "$DEST"
cp -R target/macos/ZhuyinShuangpin.app "$DEST"
swift macos/register.swift "$DEST"
# the input menu sometimes drops a re-installed input method until it restarts (it relaunches itself)
killall TextInputMenuAgent 2>/dev/null || true
echo "安裝到 ${DEST}；資料在 ${DATA}"
if [ -d "/Library/Input Methods/ZhuyinShuangpin.app" ]; then
  echo "注意：/Library/Input Methods 也有一份（舊版 .pkg 裝的），兩份同時存在時系統不一定用這份；要測開發版請先 sudo rm -rf \"/Library/Input Methods/ZhuyinShuangpin.app\""
fi
