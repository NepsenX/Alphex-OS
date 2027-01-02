#!/usr/bin/env bash
# Dependency-free baseline verification for the native Alphex kernel.
# Uses the direct Rust toolchain and the local build script; no Cargo or
# network access is required.
set -Eeuo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
RUSTC="${RUSTC:-/home/oracusai_nepsenx/.rustup/toolchains/stable-x86_64-unknown-linux-gnu/bin/rustc}"
if [[ ! -x "$RUSTC" ]]; then
  RUSTC="$(command -v rustc || true)"
fi
[[ -n "$RUSTC" && -x "$RUSTC" ]] || { echo "ERROR: rustc not found" >&2; exit 1; }

TMP="${TMPDIR:-/tmp}"
TEST_BIN="${TMP}/alphex-boot-check-tests-$$"
trap 'rm -f "$TEST_BIN"' EXIT

echo "==> Building boot kernel and embedded user ELFs"
RUSTC="$RUSTC" bash "$ROOT/kernel/alphex-boot/build.sh"

echo "==> Building and running alphex-boot-check unit tests"
"$RUSTC" \
  --edition=2024 \
  --test \
  -D warnings \
  -o "$TEST_BIN" \
  "$ROOT/crates/alphex-boot-check/src/lib.rs"
"$TEST_BIN"

echo "==> Baseline verification complete"
