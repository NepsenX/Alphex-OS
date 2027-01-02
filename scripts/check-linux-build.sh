#!/usr/bin/env bash
# Non-destructive Track B Linux-based image build preflight.
# Does not install packages, run cargo builds, or change host state.
set -Eeuo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
BLOCKERS=0
WARNINGS=0
MIN_FREE_MIB="${ALPHEX_MIN_FREE_MIB:-5120}"
OUT_DIR="${ALPHEX_OUT_DIR:-$ROOT/out}"
SCRATCH_DIR="${TMPDIR:-/tmp}"

pass() { printf '[PASS] %s\n' "$*"; }
info() { printf '[INFO] %s\n' "$*"; }
warn() { printf '[WARN] %s\n' "$*"; WARNINGS=$((WARNINGS + 1)); }
block() { printf '[BLOCK] %s\n' "$*"; BLOCKERS=$((BLOCKERS + 1)); }

has_cmd() { command -v "$1" >/dev/null 2>&1; }

existing_ancestor() {
  local path="$1"
  while [[ ! -e "$path" ]]; do
    path="$(dirname "$path")"
  done
  printf '%s\n' "$path"
}

free_mib() {
  df -Pm "$1" 2>/dev/null | awk 'NR==2 {print $4}'
}

echo "Alphex Track B Linux build preflight"
echo "root=$ROOT"
echo "host_arch=$(uname -m) host_kernel=$(uname -r)"
echo

if [[ ! "$MIN_FREE_MIB" =~ ^[0-9]+$ ]]; then
  block "ALPHEX_MIN_FREE_MIB must be a non-negative integer (got: $MIN_FREE_MIB); using 5120 for this report"
  MIN_FREE_MIB=5120
fi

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
elif has_cmd sudo && sudo -n true >/dev/null 2>&1; then
  pass "not root (uid=$(id -u)); passwordless sudo works, so scripts/build-alphex-rootfs.sh must be invoked via sudo"
else
  block "rootfs build requires root (current uid=$(id -u)); passwordless sudo unavailable; run via sudo/container builder"
fi

# Required host tools. These match the commands scripts/build-alphex-rootfs.sh
# requires (debootstrap, chroot, tar, sha256sum, df, awk) plus systemctl,
# which the rootfs builder invokes with --root to enable/disable services.
for tool in debootstrap chroot tar sha256sum df awk systemctl; do
  if has_cmd "$tool"; then
    pass "tool present: $tool"
  else
    if [[ "$tool" == systemctl ]]; then
      block "tool missing: systemctl (used by scripts/build-alphex-rootfs.sh systemctl --root ...)"
    else
      block "tool missing: $tool"
    fi
  fi
done

# Rust toolchain. Resolution order: explicit RUSTC env, rustc in PATH, then
# fallback toolchain path. Direct rustc invocation avoids rustup network sync.
RUSTC_FALLBACK="/home/oracusai_nepsenx/.rustup/toolchains/stable-x86_64-unknown-linux-gnu/bin/rustc"
RUSTC_BIN=""
RUSTC_NOTE=""
if [[ -n "${RUSTC:-}" ]]; then
  if [[ "$RUSTC" == */* ]]; then
    RUSTC_BIN="$RUSTC"
  elif has_cmd "$RUSTC"; then
    RUSTC_BIN="$(command -v "$RUSTC")"
  else
    RUSTC_BIN="$RUSTC"
  fi
elif has_cmd rustc; then
  path_rustc="$(command -v rustc)"
  real_rustc="$(readlink -f "$path_rustc" 2>/dev/null || printf '%s' "$path_rustc")"
  if [[ "$(basename "$path_rustc")" == rustup || "$(basename "$real_rustc")" == rustup ]] && [[ -x "$RUSTC_FALLBACK" ]]; then
    # A rustup proxy may try to download/update a toolchain on invocation.
    # Prefer the installed direct toolchain binary to stay non-destructive.
    RUSTC_BIN="$RUSTC_FALLBACK"
    RUSTC_NOTE=" (command -v rustc is a rustup proxy; using installed direct toolchain)"
  else
    RUSTC_BIN="$path_rustc"
  fi
elif [[ -x "$RUSTC_FALLBACK" ]]; then
  RUSTC_BIN="$RUSTC_FALLBACK"
fi
if [[ -n "$RUSTC_BIN" && -x "$RUSTC_BIN" ]] && "$RUSTC_BIN" --version >/dev/null 2>&1; then
  pass "rustc: $("$RUSTC_BIN" --version) ($RUSTC_BIN)${RUSTC_NOTE}"
else
  block "rustc not found or not runnable (set RUSTC or install rustc)"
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

# Optional image/boot test tools. Docker is reported with socket accessibility.
if has_cmd docker; then
  pass "optional tool present: docker"
  DOCKER_SOCK="${DOCKER_HOST:-unix:///var/run/docker.sock}"
  case "$DOCKER_SOCK" in
    unix://*) DOCKER_SOCK="${DOCKER_SOCK#unix://}" ;;
  esac
  if [[ -S "$DOCKER_SOCK" ]]; then
    if [[ -r "$DOCKER_SOCK" && -w "$DOCKER_SOCK" ]]; then
      pass "docker socket accessible: $DOCKER_SOCK (optional container builder)"
    elif has_cmd sudo && sudo -n true >/dev/null 2>&1; then
      info "docker socket not accessible as uid=$(id -u) ($DOCKER_SOCK); passwordless sudo is available for a sudo docker fallback (optional)"
    else
      info "docker socket present but not read/write accessible as uid=$(id -u): $DOCKER_SOCK (optional)"
    fi
  else
    if [[ -n "${DOCKER_HOST:-}" ]]; then
      info "DOCKER_HOST=$DOCKER_HOST is not a local unix socket; daemon accessibility was not verified (optional)"
    else
      warn "docker socket not found at $DOCKER_SOCK (optional container builder)"
    fi
  fi
else
  warn "optional tool missing: docker"
fi
for tool in qemu-system-x86_64 grub-mkrescue xorriso; do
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

# Disk space for both the default archive destination and build scratch.
out_probe="$(existing_ancestor "$OUT_DIR")"
scratch_probe="$(existing_ancestor "$SCRATCH_DIR")"
out_avail="$(free_mib "$out_probe" || true)"
scratch_avail="$(free_mib "$scratch_probe" || true)"
out_ok=0
scratch_ok=0
if [[ "$out_avail" =~ ^[0-9]+$ ]] && (( out_avail >= MIN_FREE_MIB )); then
  out_ok=1
fi
if [[ "$scratch_avail" =~ ^[0-9]+$ ]] && (( scratch_avail >= MIN_FREE_MIB )); then
  scratch_ok=1
fi

if [[ "$out_ok" -eq 1 ]]; then
  pass "free disk for OUT_DIR ($OUT_DIR at $out_probe): ${out_avail} MiB (>= ${MIN_FREE_MIB} MiB)"
else
  info "OUT_DIR ($OUT_DIR at $out_probe) has ${out_avail:-unknown} MiB free (< ${MIN_FREE_MIB} MiB; tight for rootfs output/staging)"
fi
if [[ "$scratch_ok" -eq 1 ]]; then
  pass "free disk for build scratch ($SCRATCH_DIR at $scratch_probe): ${scratch_avail} MiB (>= ${MIN_FREE_MIB} MiB)"
else
  info "build scratch ($SCRATCH_DIR at $scratch_probe) has ${scratch_avail:-unknown} MiB free (< ${MIN_FREE_MIB} MiB)"
fi

if [[ "$out_ok" -eq 0 && "$scratch_ok" -eq 0 ]]; then
  warn "both rootfs OUT_DIR and build scratch are below ${MIN_FREE_MIB} MiB free; rootfs build would fail its disk space check"
elif [[ "$out_ok" -eq 1 ]]; then
  pass "disk space sufficient for rootfs build output and staging"
else
  pass "build scratch has enough space; set ALPHEX_OUT_DIR=$SCRATCH_DIR/alphex-out before running the rootfs build (default OUT_DIR at $out_probe is tight)"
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
  if grep -qE '^# CONFIG_[A-Za-z0-9_]+ is not set' "$frag"; then
    warn "fragment contains unset options (# CONFIG_* is not set); verify with target kernel olddefconfig"
  elif grep -vE '^[[:space:]]*$|^# Alphex Linux kernel feature fragment' "$frag" | grep -q '^[[:space:]]*#'; then
    warn "fragment contains comments; verify with target kernel olddefconfig"
  fi
fi
echo

echo "Summary: blockers=$BLOCKERS warnings=$WARNINGS"
if [[ "$BLOCKERS" -gt 0 ]]; then
  echo "Track B rootfs build is NOT ready on this host."
  exit 1
fi
if [[ "$out_ok" -eq 0 && "$scratch_ok" -eq 1 ]]; then
  echo "Preflight blockers clear; set ALPHEX_OUT_DIR=$SCRATCH_DIR/alphex-out (default OUT_DIR has limited space) before building; rootfs build still requires network access."
else
  echo "Preflight blockers clear; rootfs build may still require network access."
fi
