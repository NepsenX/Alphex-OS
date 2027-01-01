#!/usr/bin/env bash
set -euo pipefail

RUSTC="${RUSTC:-rustc}"

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/.." && pwd)"

CRYPTO_LIB="${REPO_ROOT}/crates/alphex-crypto/src/lib.rs"
BENCH_SRC="${SCRIPT_DIR}/crypto_primitives.rs"
OUT_RLIB="/tmp/libalphex_crypto.rlib"
OUT_BIN="/tmp/alphex-crypto-bench"

if [ ! -f "${CRYPTO_LIB}" ]; then
    echo "error: crypto source not found at ${CRYPTO_LIB}" >&2
    exit 1
fi

if [ ! -f "${BENCH_SRC}" ]; then
    echo "error: benchmark source not found at ${BENCH_SRC}" >&2
    exit 1
fi

# Build the unmodified crypto crate as an optimized rlib so the benchmark
# executes the real primitive implementations.
"${RUSTC}" \
    --edition 2024 \
    -O \
    --crate-type rlib \
    --crate-name alphex_crypto \
    "${CRYPTO_LIB}" \
    -o "${OUT_RLIB}"

"${RUSTC}" \
    --edition 2024 \
    -O \
    "${BENCH_SRC}" \
    --extern "alphex_crypto=${OUT_RLIB}" \
    -o "${OUT_BIN}"

exec "${OUT_BIN}"
