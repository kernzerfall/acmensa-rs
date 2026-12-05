#!/bin/bash
# Builds release binaries of acmensa-cli for all distribution targets
# and collects them in ./dist.
#
# Requirements:
#   rustup target add x86_64-pc-windows-gnu x86_64-unknown-linux-musl
#   mingw-w64-gcc (x86_64-w64-mingw32-gcc) for the Windows target
set -euo pipefail

cd "$(dirname "$0")"

TARGETS=(
  x86_64-pc-windows-gnu
  x86_64-unknown-linux-musl
)

BIN=acmensa-cli
VERSION=$(cargo metadata --no-deps --format-version 1 |
  sed -n 's/.*"name":"acmensa-cli","version":"\([^"]*\)".*/\1/p')
DIST=dist

# Override `-Ctarget-cpu=native` from .cargo/config.toml so the binaries
# run on any x86_64 machine, not just this one.
export RUSTFLAGS=""

mkdir -p "$DIST"

for target in "${TARGETS[@]}"; do
  echo "==> Building $target"
  cargo build --release --locked -p "$BIN" --target "$target"

  ext=""
  [[ $target == *windows* ]] && ext=".exe"

  out="$DIST/$BIN-$VERSION-$target$ext"
  cp "target/$target/release/$BIN$ext" "$out"
  echo "    -> $out ($(du -h "$out" | cut -f1))"
done
