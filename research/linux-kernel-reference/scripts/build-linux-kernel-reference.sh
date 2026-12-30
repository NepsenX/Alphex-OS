#!/usr/bin/env bash
set -euo pipefail

# Build only from a caller-supplied, reviewed Linux source tree.
SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
KERNEL_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
CONFIG_DIR="$KERNEL_DIR/configs"
SOURCE_DIR=""
DRY_RUN=false
JOBS=2

usage() {
  cat <<EOF
Usage: $(basename "$0") [OPTIONS]
  --source <path>   Path to extracted Linux LTS source directory
  --jobs <N>        Maximum parallel build jobs (default: 2)
  --dry-run         Show planned steps without building
  -h, --help        Show this help message
EOF
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --source)
      [[ $# -ge 2 ]] || { echo "Missing value for --source" >&2; exit 2; }
      SOURCE_DIR="$2"
      shift 2
      ;;
    --jobs)
      [[ $# -ge 2 ]] || { echo "Missing value for --jobs" >&2; exit 2; }
      JOBS="$2"
      shift 2
      ;;
    --dry-run)
      DRY_RUN=true
      shift
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      echo "Unknown option: $1" >&2
      usage
      exit 2
      ;;
  esac
done

if [[ ! "$JOBS" =~ ^[1-9][0-9]*$ ]] || (( JOBS > 64 )); then
  echo "Error: --jobs must be an integer from 1 through 64." >&2
  exit 2
fi

shopt -s nullglob
fragment_count=0
for frag in "$CONFIG_DIR"/*.config; do fragment_count=$((fragment_count + 1)); done
if (( fragment_count == 0 )); then
  echo "Error: no kernel config fragments found in $CONFIG_DIR." >&2
  exit 1
fi

echo "=== Alphex-Kernel Build ==="
echo "Build jobs: $JOBS"
echo "Config fragments ($fragment_count):"
for frag in "$CONFIG_DIR"/*.config; do echo "  - $(basename "$frag")"; done

if [[ "$DRY_RUN" == true ]]; then
  echo "[dry-run] make -C <linux-lts> defconfig"
  echo "[dry-run] merge reviewed Alphex config fragments"
  echo "[dry-run] make -C <linux-lts> olddefconfig"
  echo "[dry-run] make -C <linux-lts> -j$JOBS bzImage modules"
  exit 0
fi

if [[ -z "$SOURCE_DIR" || ! -d "$SOURCE_DIR" ]]; then
  echo "Error: pass a valid Linux source directory using --source <path>." >&2
  exit 2
fi
if [[ ! -x "$SOURCE_DIR/scripts/kconfig/merge_config.sh" ]]; then
  echo "Error: merge_config.sh not found in $SOURCE_DIR." >&2
  exit 1
fi

make -C "$SOURCE_DIR" defconfig
"$SOURCE_DIR/scripts/kconfig/merge_config.sh" -m -O "$SOURCE_DIR" \
  "$SOURCE_DIR/.config" "$CONFIG_DIR"/*.config
make -C "$SOURCE_DIR" olddefconfig
make -C "$SOURCE_DIR" -j"$JOBS" bzImage modules
echo "Kernel build completed. No kernel was installed."
