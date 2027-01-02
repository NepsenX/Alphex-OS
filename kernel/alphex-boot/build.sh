#!/usr/bin/env bash
set -Eeuo pipefail

ROOT="$(cd "$(dirname "$0")" && pwd)"
RUSTC="${RUSTC:-rustc}"
OUT="$ROOT/build"
mkdir -p "$OUT"

# M10 general time-slice preemption build is opt-in; the default build keeps
# the verified M9 binary and its embedded user ELFs unchanged.
M10=0
if [ "${ALPHEX_M10:-0}" = "1" ] || [ "${ALPHEX_M10:-0}" = "true" ]; then
  M10=1
fi

build_user() {
  local source="$1"
  local output="$2"
  "$RUSTC" \
    --edition=2024 \
    -O \
    --target x86_64-unknown-linux-gnu \
    --crate-type bin \
    -D warnings \
    -C panic=abort \
    -C relocation-model=static \
    -C code-model=small \
    -C debuginfo=0 \
    -C linker=ld \
    -C link-arg=-T"$ROOT/user/user.ld" \
    -C link-arg=-nostdlib \
    -C link-arg=-no-pie \
    -C link-arg=--build-id=none \
    -o "$output" \
    "$source"
}

# Build the two standalone ring-3 user ELFs (M7, PID 2 and PID 3) that the
# kernel embeds and loads into separate per-process page tables.
if [ "$M10" = "1" ]; then
  build_user "$ROOT/user/user-m10-p2.rs" "$OUT/user-m10-p2.elf"
  build_user "$ROOT/user/user-m10-p3.rs" "$OUT/user-m10-p3.elf"
else
  build_user "$ROOT/user/hello.rs" "$OUT/user-hello.elf"
  build_user "$ROOT/user/second.rs" "$OUT/user-second.elf"
fi

# Build the native syscall ABI crate as a no_std rlib for the bare-metal image.
"$RUSTC" \
  --edition=2024 \
  --crate-type rlib \
  --crate-name alphex_abi \
  -D warnings \
  -o "$OUT/libalphex_abi.rlib" \
  "$ROOT/../../crates/alphex-abi/src/lib.rs"

# Build the allocation-free ELF64 parser crate (no_std) for the kernel loader.
"$RUSTC" \
  --edition=2024 \
  --crate-type rlib \
  --crate-name alphex_kernel \
  -D warnings \
  -o "$OUT/libalphex_kernel.rlib" \
  "$ROOT/../../kernel/alphex-kernel/src/lib.rs"

# Build the allocation-free kernel policy crate (no_std) for M8 enforcement.
"$RUSTC" \
  --edition=2024 \
  --crate-type rlib \
  --crate-name alphex_kernel_core \
  -D warnings \
  -o "$OUT/libalphex_kernel_core.rlib" \
  "$ROOT/../../crates/alphex-kernel-core/src/lib.rs"

# Build the fixed-capacity RAM filesystem crate (no_std, safe) for M8 syscalls.
"$RUSTC" \
  --edition=2024 \
  --crate-type rlib \
  --crate-name alphex_ramfs \
  -D warnings \
  -o "$OUT/libalphex_ramfs.rlib" \
  "$ROOT/../../crates/alphex-ramfs/src/lib.rs"

# Build the safe CMOS RTC decoder (no_std) for the realtime clock syscall.
"$RUSTC" \
  --edition=2024 \
  --crate-type rlib \
  --crate-name alphex_rtc \
  -D warnings \
  -o "$OUT/libalphex_rtc.rlib" \
  "$ROOT/../../crates/alphex-rtc/src/lib.rs"

# Build the safe firmware/platform table parsers (no_std) for the ACPI boot parse.
"$RUSTC" \
  --edition=2024 \
  --crate-type rlib \
  --crate-name alphex_platform \
  -D warnings \
  -o "$OUT/libalphex_platform.rlib" \
  "$ROOT/../../crates/alphex-platform/src/lib.rs"

KERNEL_OUT="$OUT/alphex-kernel.elf"
EXTRA_FLAGS=()
if [ "$M10" = "1" ]; then
  KERNEL_OUT="$OUT/alphex-kernel-m10.elf"
  EXTRA_FLAGS=(--cfg alphex_m10_preempt)
fi

"$RUSTC" \
  --edition=2024 \
  -O \
  --target x86_64-unknown-linux-gnu \
  --crate-type bin \
  -D warnings \
  "${EXTRA_FLAGS[@]}" \
  -C panic=abort \
  -C relocation-model=static \
  -C code-model=kernel \
  -C linker=ld \
  -C link-arg=-T"$ROOT/linker.ld" \
  -C link-arg=-nostdlib \
  -C link-arg=-no-pie \
  -C link-arg=--build-id=none \
  --extern alphex_abi="$OUT/libalphex_abi.rlib" \
  --extern alphex_kernel="$OUT/libalphex_kernel.rlib" \
  --extern alphex_kernel_core="$OUT/libalphex_kernel_core.rlib" \
  --extern alphex_ramfs="$OUT/libalphex_ramfs.rlib" \
  --extern alphex_rtc="$OUT/libalphex_rtc.rlib" \
  --extern alphex_platform="$OUT/libalphex_platform.rlib" \
  -o "$KERNEL_OUT" \
  "$ROOT/src/main.rs"

echo "KERNEL_ELF=$KERNEL_OUT"
sha256sum "$KERNEL_OUT"
