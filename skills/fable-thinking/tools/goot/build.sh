#!/usr/bin/env bash
# Build the `goot` binary and install it into ../bin/goot.
#
#   ./build.sh              # auto: static musl if available, otherwise glibc
#   MODE=gnu ./build.sh     # force a glibc build
#   MODE=static ./build.sh  # force a static musl build (needs the musl std)
#
# Requirements: a Rust toolchain. Nothing else — the crate has zero
# dependencies, so no crates.io access is needed.
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
cd "$here"

# The binary the skill actually ships: <skill>/bin/goot
out_dir="$(cd ../.. && pwd)/bin"
mkdir -p "$out_dir"

mode="${MODE:-auto}"

have_cargo() { command -v cargo >/dev/null 2>&1; }
have_rustc() { command -v rustc >/dev/null 2>&1; }

musl_available() {
  have_cargo || return 1
  rustup target list --installed 2>/dev/null | grep -q "x86_64-unknown-linux-musl"
}

build_with_cargo() {
  local target_flag=()
  local target_dir="target"
  if [ "$mode" = "static" ] || { [ "$mode" = "auto" ] && musl_available; }; then
    target_flag=(--target x86_64-unknown-linux-musl)
    target_dir="target/x86_64-unknown-linux-musl"
  fi
  cargo build --release "${target_flag[@]}"
  cp "$target_dir/release/goot" "$out_dir/goot"
}

# Fallback for a bare rustc: build the lib, then link the binary against it.
build_with_rustc() {
  local tmp
  tmp="$(mktemp -d)"
  trap 'rm -rf "$tmp"' EXIT
  rustc --edition 2021 -O --crate-type=lib --crate-name goot src/lib.rs -o "$tmp/libgoot.rlib"
  rustc --edition 2021 -O --extern "goot=$tmp/libgoot.rlib" src/main.rs -o "$out_dir/goot"
}

if have_cargo; then
  build_with_cargo
elif have_rustc; then
  echo "note: cargo not found — building with rustc only (glibc, not static)"
  build_with_rustc
else
  echo "error: no Rust toolchain found. Install rustup: https://rustup.rs" >&2
  exit 1
fi

chmod +x "$out_dir/goot"
echo "built $out_dir/goot"
"$out_dir/goot" --version
file "$out_dir/goot" 2>/dev/null || true
