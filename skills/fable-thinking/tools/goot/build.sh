#!/usr/bin/env bash
# Build the `goot` binary and install it into ../bin/goot.
#
#   ./build.sh              # auto: static musl if available, otherwise glibc
#   MODE=gnu ./build.sh     # force a glibc build
#   MODE=static ./build.sh  # force a static musl build (needs the musl std)
#
# The musl target follows the host: on an x86-64 box that is
# x86_64-unknown-linux-musl, on an aarch64 box aarch64-unknown-linux-musl.
# A hard-coded target built the wrong architecture and shipped a binary that
# could not run on the machine it was built for.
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

# The musl target that matches this host.
host_musl_target() {
  local host=""
  if have_rustc; then
    host="$(rustc -vV 2>/dev/null | sed -n 's/^host: //p')"
  fi
  if [ -z "$host" ]; then
    # No rustc: fall back to the machine architecture.
    case "$(uname -m)" in
      x86_64|amd64) host="x86_64-unknown-linux-gnu" ;;
      aarch64|arm64) host="aarch64-unknown-linux-gnu" ;;
      *) return 1 ;;
    esac
  fi
  case "$host" in
    *-linux-gnu) echo "${host%-linux-gnu}-linux-musl" ;;
    *-linux-musl) echo "$host" ;;
    *) return 1 ;;
  esac
}

musl_available() {
  have_cargo || return 1
  local target
  target="$(host_musl_target)" || return 1
  rustup target list --installed 2>/dev/null | grep -q -- "$target"
}

build_with_cargo() {
  local target_flag=()
  local target_dir="target"
  local want_musl=0
  local target=""

  case "$mode" in
    auto)   if musl_available; then want_musl=1; fi ;;
    gnu)    want_musl=0 ;;
    static) want_musl=1 ;;
    *)      echo "error: unknown MODE=$mode (use auto, gnu or static)" >&2; exit 1 ;;
  esac

  if [ "$want_musl" -eq 1 ]; then
    target="$(host_musl_target)" || {
      echo "error: cannot work out the musl target for this host" >&2
      exit 1
    }
    if ! rustup target list --installed 2>/dev/null | grep -q -- "$target"; then
      echo "error: the musl target $target is not installed." >&2
      echo "       install it with: rustup target add $target" >&2
      echo "       or build against glibc instead: MODE=gnu ./build.sh" >&2
      exit 1
    fi
    target_flag=(--target "$target")
    target_dir="target/$target"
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
