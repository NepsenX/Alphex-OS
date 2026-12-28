#!/usr/bin/env bash
set -euo pipefail

# Alphex-Kernel modular configuration & build script (blueprint)
# Merges all independent config parts in kernel/configs/ onto a Linux LTS tree.

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
KERNEL_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"
CONFIG_DIR="${KERNEL_DIR}/configs"

SOURCE_DIR=""
DRY_RUN=false

usage() {
  cat <<EOF
Usage: $(basename "$0") [OPTIONS]

Options:
  --source <path>   Path to extracted Linux LTS source directory
  --dry-run         Show planned steps and config fragments without building
  -h, --help        Show this help message
EOF
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --source)
      SOURCE_DIR="${2:-}"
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
      exit 1
      ;;
  esac
done

FRAGMENTS=("${CONFIG_DIR}"/*.config)

echo "=== Alphex-Kernel Build Blueprint ==="
echo "Config fragments (${#FRAGMENTS[@]}):"
for frag in "${FRAGMENTS[@]}"; do
  echo "  - $(basename "${frag}")"
done

if [[ "${DRY_RUN}" == true ]]; then
  echo ""
  echo "[dry-run] Would run:"
  echo "  1. make -C <linux-lts> defconfig"
  echo "  2. <linux-lts>/scripts/kconfig/merge_config.sh -m .config ${FRAGMENTS[*]}"
  echo "  3. make -C <linux-lts> olddefconfig"
  echo "  4. make -C <linux-lts> -j\$(nproc) bzImage modules"
  exit 0
fi

if [[ -z "${SOURCE_DIR}" || ! -d "${SOURCE_DIR}" ]]; then
  echo "Error: Please pass a valid Linux LTS source directory via --source <path>." >&2
  exit 1
fi

if [[ ! -x "${SOURCE_DIR}/scripts/kconfig/merge_config.sh" ]]; then
  echo "Error: merge_config.sh not found in ${SOURCE_DIR}." >&2
  exit 1
fi

echo ""
echo "Generating base defconfig..."
make -C "${SOURCE_DIR}" defconfig

echo "Merging Alphex-Kernel modular fragments..."
"${SOURCE_DIR}/scripts/kconfig/merge_config.sh" -m -O "${SOURCE_DIR}" "${SOURCE_DIR}/.config" "${FRAGMENTS[@]}"

echo "Resolving dependencies..."
make -C "${SOURCE_DIR}" olddefconfig

echo "Starting build..."
make -C "${SOURCE_DIR}" -j"$(nproc)" bzImage modules

echo "Done! Alphex-Kernel build completed."
