#!/usr/bin/env bash
# Validate an Alphex Track B rootfs build manifest (B1 gate helper).
#
# Usage:
#   scripts/validate-trackb-manifest.sh <manifest>
#   scripts/validate-trackb-manifest.sh --schema-only <manifest>
#
# Default mode verifies the schema AND that the rootfs archive exists with the
# recorded size and SHA-256. --schema-only checks only the manifest fields
# (useful when the archive was moved or has not been delivered yet).
#
# This validates build metadata only. It does not prove the rootfs boots, that
# the kernel config was truly applied at runtime, or that the artifact is a
# bootable installer/ISO (it is a rootfs tarball).
set -Eeuo pipefail

fail() { echo "ERROR: $*" >&2; exit 1; }

SCHEMA_ONLY=0
if [[ "${1:-}" == "--schema-only" ]]; then
  SCHEMA_ONLY=1
  shift
fi
[[ "$#" -eq 1 ]] || fail "usage: $0 [--schema-only] <manifest>"
MANIFEST="$1"
[[ -f "$MANIFEST" && -r "$MANIFEST" ]] || fail "manifest is missing or unreadable: $MANIFEST"

errors=0
err() { echo "ERROR: $*" >&2; errors=$((errors + 1)); }

declare -A values=()
first_line=""
lineno=0
while IFS= read -r line || [[ -n "$line" ]]; do
  lineno=$((lineno + 1))
  line="${line%$'\r'}"
  if [[ "$lineno" -eq 1 ]]; then
    first_line="$line"
    continue
  fi
  [[ -z "$line" ]] && continue
  if [[ "$line" == BINARY_SHA256\ * ]]; then
    # Format: BINARY_SHA256 <name>=<hex>
    rest="${line#BINARY_SHA256 }"
    if [[ "$rest" != *"="* ]]; then
      err "$MANIFEST:$lineno: malformed BINARY_SHA256 line"
      continue
    fi
    bin_name="${rest%%=*}"
    bin_hash="${rest#*=}"
    [[ "$bin_name" =~ ^[a-z0-9-]+$ ]] || err "$MANIFEST:$lineno: invalid binary name: $bin_name"
    [[ "$bin_hash" =~ ^[0-9a-f]{64}$ ]] || err "$MANIFEST:$lineno: invalid SHA-256 for binary $bin_name"
    key="BINARY_SHA256:$bin_name"
    value="$bin_hash"
  else
    if [[ "$line" != *=* ]]; then
      err "$MANIFEST:$lineno: malformed line (missing '='): $line"
      continue
    fi
    key="${line%%=*}"
    value="${line#*=}"
  fi
  if [[ -n "${values[$key]+set}" ]]; then
    err "$MANIFEST:$lineno: duplicate key: $key"
  fi
  values["$key"]="$value"
done < "$MANIFEST"

[[ "$first_line" == "ALPHEX-ROOTFS-MANIFEST-V1" ]] || err "first line must be ALPHEX-ROOTFS-MANIFEST-V1 (got: $first_line)"

require_key() {
  local key="$1"
  if [[ -z "${values[$key]+set}" || -z "${values[$key]}" ]]; then
    err "missing required key: $key"
  fi
}

require_hex64() {
  local key="$1"
  require_key "$key"
  if [[ -n "${values[$key]+set}" && ! "${values[$key]}" =~ ^[0-9a-f]{64}$ ]]; then
    err "$key must be a lowercase 64-hex SHA-256 (got: ${values[$key]})"
  fi
}

for key in DATE_UTC SUITE ARCH HOST_ARCH KERNEL_PACKAGE ROOTFS_ARCHIVE \
  ROOTFS_ARCHIVE_SHA256 ROOTFS_ARCHIVE_SIZE_BYTES PACKAGE_LIST PACKAGE_COUNT \
  KERNEL_INSTALLED_PACKAGE KERNEL_INSTALLED_VERSION KERNEL_CONFIG_PATH \
  KERNEL_CONFIG_SHA256 KERNEL_CONFIG_VERIFIED_OPTIONS_COUNT PINNED \
  SUITE_PINNED KERNEL_VERSION_PINNED; do
  require_key "$key"
done

[[ "${values[DATE_UTC]:-}" =~ ^[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}Z$ ]] \
  || err "DATE_UTC must be YYYY-MM-DDTHH:MM:SSZ"
[[ "${values[ARCH]:-}" == "amd64" || "${values[ARCH]:-}" == "arm64" ]] \
  || err "ARCH must be amd64 or arm64"
[[ "${values[ROOTFS_ARCHIVE_SIZE_BYTES]:-}" =~ ^[0-9]+$ ]] \
  || err "ROOTFS_ARCHIVE_SIZE_BYTES must be an integer"
[[ "${values[PACKAGE_COUNT]:-}" =~ ^[0-9]+$ ]] \
  || err "PACKAGE_COUNT must be an integer"
[[ "${values[KERNEL_CONFIG_VERIFIED_OPTIONS_COUNT]:-}" =~ ^[1-9][0-9]*$ ]] \
  || err "KERNEL_CONFIG_VERIFIED_OPTIONS_COUNT must be a positive integer"
[[ "${values[PINNED]:-}" == "true" || "${values[PINNED]:-}" == "false" ]] \
  || err "PINNED must be true or false"
[[ "${values[SUITE_PINNED]:-}" == "true" || "${values[SUITE_PINNED]:-}" == "false" ]] \
  || err "SUITE_PINNED must be true or false"
[[ "${values[KERNEL_VERSION_PINNED]:-}" == "true" || "${values[KERNEL_VERSION_PINNED]:-}" == "false" ]] \
  || err "KERNEL_VERSION_PINNED must be true or false"

require_hex64 ROOTFS_ARCHIVE_SHA256
require_hex64 KERNEL_CONFIG_SHA256

for binary in alphex-desktop alphex-server bloodd blood blood-browser alphex-app; do
  require_hex64 "BINARY_SHA256:$binary"
done

# Saturation/honesty check: rootfs archives must not be labeled as bootable
# installers or ISOs.
if [[ "${values[NOTE]:-}" != *"not a bootable installer"* && "${values[NOTE]:-}" != *"root filesystem archive"* ]]; then
  # Multiple NOTE lines are legal; scan raw lines.
  if ! grep -q '^NOTE=.*root filesystem archive' "$MANIFEST"; then
    err "manifest must contain the NOTE that this is a root filesystem archive, not a bootable installer/ISO"
  fi
fi

if [[ "$SCHEMA_ONLY" -eq 0 && "$errors" -eq 0 ]]; then
  archive="${values[ROOTFS_ARCHIVE]}"
  [[ -f "$archive" && -r "$archive" ]] || err "rootfs archive is missing or unreadable: $archive"
  if [[ -f "$archive" && -r "$archive" ]]; then
    actual_size="$(wc -c < "$archive" | tr -d ' ')"
    [[ "$actual_size" == "${values[ROOTFS_ARCHIVE_SIZE_BYTES]}" ]] \
      || err "archive size mismatch: manifest=${values[ROOTFS_ARCHIVE_SIZE_BYTES]} actual=$actual_size"
    actual_hash="$(sha256sum "$archive" | awk '{print $1}')"
    [[ "$actual_hash" == "${values[ROOTFS_ARCHIVE_SHA256]}" ]] \
      || err "archive SHA-256 mismatch: manifest=${values[ROOTFS_ARCHIVE_SHA256]} actual=$actual_hash"
  fi
fi

if [[ "$errors" -ne 0 ]]; then
  fail "manifest validation failed with $errors error(s): $MANIFEST"
fi

echo "PASS: Track B rootfs manifest valid ($MANIFEST, schema_only=$SCHEMA_ONLY)"
