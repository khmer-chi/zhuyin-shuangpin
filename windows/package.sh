#!/bin/sh
# Cross-compile the Windows input method from macOS/Linux and collect everything
# install.ps1 needs into target/windows-package (copy that folder to the PC).
# Needs: cargo install cargo-xwin; rustup target add x86_64-pc-windows-msvc
#        i686-pc-windows-msvc aarch64-pc-windows-msvc
set -e
cd "$(dirname "$0")/.."
out=target/windows-package
rm -rf "$out"
for pair in x64:x86_64 x86:i686 arm64:aarch64; do
  dir=${pair%%:*}
  target=${pair#*:}-pc-windows-msvc
  cargo xwin build --release -p zsp-windows --target "$target" --xwin-arch x86,x86_64,aarch64
  mkdir -p "$out/$dir"
  cp "target/$target/release/zhuyin_shuangpin.dll" "$out/$dir/"
done
mkdir -p "$out/data"
for f in dict.bin lm.bin; do
  if [ -f "data/generated/$f" ]; then
    cp "data/generated/$f" "$out/data/"
  else
    echo "warning: data/generated/$f missing; the input method falls back to the tiny sample dictionary" >&2
  fi
done
cp windows/zhuyin.ico windows/install.ps1 windows/README.md "$out/"
echo "packaged into $out"
ls -lR "$out"
