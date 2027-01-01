#!/usr/bin/env bash
set -euo pipefail

RUSTC="${RUSTC:-rustc}"

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/.." && pwd)"

KERNEL_LIB="${REPO_ROOT}/kernel/alphex-kernel/src/lib.rs"
BENCH_SRC="${SCRIPT_DIR}/kernel_primitives.rs"
OUT_RLIB="/tmp/libalphex_kernel.rlib"
OUT_BIN="/tmp/alphex-kernel-bench"

if [ ! -f "${KERNEL_LIB}" ]; then
    echo "error: kernel source not found at ${KERNEL_LIB}" >&2
    exit 1
fi

if [ ! -f "${BENCH_SRC}" ]; then
    echo "error: benchmark source not found at ${BENCH_SRC}" >&2
    exit 1
fi

# Build the unmodified no_std kernel crate as an optimized rlib so the
# benchmark executes the real primitive implementations.
"${RUSTC}" \
    --edition 2024 \
    -O \
    --crate-type rlib \
    --crate-name alphex_kernel \
    "${KERNEL_LIB}" \
    -o "${OUT_RLIB}"

"${RUSTC}" \
    --edition 2024 \
    -O \
    "${BENCH_SRC}" \
    --extern "alphex_kernel=${OUT_RLIB}" \
    -o "${OUT_BIN}"

exec "${OUT_BIN}"
