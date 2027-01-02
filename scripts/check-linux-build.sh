#!/usr/bin/env bash
# Non-destructive Track B Linux-based image build preflight.
# Does not install packages, run cargo builds, or change host state.
set -Eeuo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
BLOCKERS=0
WARNINGS=0

pass() { printf '[PASS] %s\n' "$*"; }
warn() { printf '[WARN] %s\n' "$*"; WARNINGS=$((WARNINGS + 1)); }
block() { printf '[BLOCK] %s\n' "$*"; BLOCKERS=$((BLOCKERS + 1)); }

has_cmd() { command -v "$1" >/dev/null 2>&1; }

echo "Alphex Track B Linux build preflight"
echo "root=$ROOT"
echo "host_arch=$(uname -m) host_kernel=$(uname -r)"
echo

# Required source inputs.
for f in \
  Cargo.toml \
  scripts/build-alphex-rootfs.sh \
  config/system-update.blood \
  packaging/linux/alphex-server.service \
  packaging/linux/alphex-bloodd.service \
  packaging/linux/alphex-desktop.desktop \
  packaging/linux/alphex-blood-browser.desktop \
  kernel/configs/alphex-x86_64.fragment; do
  if [[ -e "$ROOT/$f" ]]; then
    pass "source present: $f"
  else
    block "missing source input: $f"
  fi
done
echo

# Host privileges and tooling required by scripts/build-alphex-rootfs.sh.
if [[ "$(id -u)" -eq 0 ]]; then
  pass "running as root (required by debootstrap/chroot rootfs build)"
else
  block "rootfs build requires root (current uid=$(id -u)); run via sudo/container builder"
fi

for tool in debootstrap chroot tar; do
  if has_cmd "$tool"; then
    pass "tool present: $tool"
  else
    block "tool missing: $tool"
  fi
done

# Rust toolchain. Prefer direct rustc to avoid rustup network sync.
RUSTC="${RUSTC:-/home/oracusai_nepsenx/.rustup/toolchains/stable-x86_64-unknown-linux-gnu/bin/rustc}"
if [[ -x "$RUSTC" ]] && "$RUSTC" --version >/dev/null 2>&1; then
  pass "direct rustc: $("$RUSTC" --version)"
else
  if has_cmd rustc; then
    warn "direct rustc path not used; rustc in PATH: $(rustc --version 2>/dev/null || echo unknown)"
  else
    block "rustc not found"
  fi
fi
if has_cmd cargo; then
  pass "cargo command present (not executed by preflight)"
else
  block "cargo command missing (rootfs script runs cargo build --workspace --release)"
fi

# Cargo dependency availability offline.
CARGO_HOME_DIR="${CARGO_HOME:-$HOME/.cargo}"
if [[ -d "$CARGO_HOME_DIR/registry/cache" ]] || [[ -d "$ROOT/vendor" ]]; then
  pass "cargo cache/vendor directory exists"
else
  block "no cargo registry cache or vendor directory; workspace build cannot be assumed offline"
fi

# Optional image/boot test tools.
for tool in docker qemu-system-x86_64 grub-mkrescue xorriso; do
  if has_cmd "$tool"; then
    pass "optional tool present: $tool"
  else
    warn "optional tool missing: $tool"
  fi
done
if [[ -e /dev/kvm ]]; then
  if [[ -r /dev/kvm && -w /dev/kvm ]]; then
    pass "/dev/kvm is available for accelerated VM testing"
  else
    warn "/dev/kvm exists but is not read/write accessible"
  fi
else
  warn "/dev/kvm absent (TCG-only emulation)"
fi

# Host resources.
mem_mib="$(awk '/MemTotal:/ {printf "%d", $2/1024}' /proc/meminfo)"
if [[ "$mem_mib" -ge 4096 ]]; then
  pass "host RAM: ${mem_mib} MiB"
else
  warn "host RAM: ${mem_mib} MiB (limited for desktop/LLM builds and testing)"
fi
avail_mib="$(df -Pm "$ROOT" | awk 'NR==2 {print $4}')"
if [[ "$avail_mib" -ge 5120 ]]; then
  pass "free disk near repo: ${avail_mib} MiB"
else
  warn "free disk near repo: ${avail_mib} MiB (rootfs + toolchain + images may need several GiB)"
fi

# Kernel fragment sanity.
frag="$ROOT/kernel/configs/alphex-x86_64.fragment"
if [[ -f "$frag" ]]; then
  required_opts="CONFIG_CGROUPS CONFIG_NAMESPACES CONFIG_SECCOMP CONFIG_OVERLAY_FS"
  for opt in $required_opts; do
    if grep -qE "^${opt}=y|^${opt}=m" "$frag"; then
      pass "kernel fragment lists $opt"
    else
      warn "kernel fragment does not list $opt (verify against target kernel)"
    fi
  done
  if grep -q '^#' "$frag"; then
    warn "fragment contains comments or unset options; verify with target kernel olddefconfig"
  fi
fi
echo

echo "Summary: blockers=$BLOCKERS warnings=$WARNINGS"
if [[ "$BLOCKERS" -gt 0 ]]; then
  echo "Track B rootfs build is NOT ready on this host."
  exit 1
fi
echo "Preflight blockers clear; rootfs build may still require network access."
