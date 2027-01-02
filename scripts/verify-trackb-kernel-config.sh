#!/usr/bin/env bash
# Verify that an actual Linux kernel config satisfies the required Track B
# configuration fragment (ADR-0005).
#
# Usage: scripts/verify-trackb-kernel-config.sh <fragment> <kernel-config>
#
# The fragment may contain blank lines, comments (starting with '#') and
# required options written as CONFIG_NAME=y or CONFIG_NAME=m. Every required
# option must appear verbatim in the actual kernel config (e.g. /boot/config-*).
# On success the verified options are printed to stdout, one per line, in
# fragment order. On failure the reason is printed to stderr and the script
# exits non-zero.
set -Eeuo pipefail

fail() { echo "ERROR: $*" >&2; exit 1; }

[[ "$#" -eq 2 ]] || fail "usage: $0 <fragment> <kernel-config>"
FRAGMENT="$1"
KERNEL_CONFIG="$2"

[[ -r "$FRAGMENT" ]] || fail "kernel fragment is missing or unreadable: $FRAGMENT"
[[ -f "$KERNEL_CONFIG" && -r "$KERNEL_CONFIG" ]] || fail "actual kernel config is missing or unreadable: $KERNEL_CONFIG"

failures=0
verified=()

lineno=0
while IFS= read -r raw_line || [[ -n "$raw_line" ]]; do
  lineno=$((lineno + 1))
  line="${raw_line%$'\r'}"
  # Trim leading and trailing whitespace.
  line="${line#"${line%%[![:space:]]*}"}"
  line="${line%"${line##*[![:space:]]}"}"

  [[ -z "$line" ]] && continue
  [[ "$line" == \#* ]] && continue

  if [[ ! "$line" =~ ^CONFIG_[A-Za-z0-9_]+=[ym]$ ]]; then
    echo "ERROR: $FRAGMENT:$lineno: unsupported fragment line (expected CONFIG_NAME=y or CONFIG_NAME=m): $line" >&2
    failures=$((failures + 1))
    continue
  fi

  option="${line%%=*}"
  if grep -Fqx -- "$line" "$KERNEL_CONFIG"; then
    verified+=("$line")
    continue
  fi

  actual="$(grep -E "^${option}=" "$KERNEL_CONFIG" | tail -n 1 || true)"
  if [[ -n "$actual" ]]; then
    echo "ERROR: required option mismatch for $option: fragment requires '$line', actual config has '$actual' ($KERNEL_CONFIG)" >&2
  elif grep -Fqx -- "# ${option} is not set" "$KERNEL_CONFIG"; then
    echo "ERROR: required option missing for $option: fragment requires '$line', actual config has it not set ($KERNEL_CONFIG)" >&2
  else
    echo "ERROR: required option missing for $option: fragment requires '$line', option not found in actual config ($KERNEL_CONFIG)" >&2
  fi
  failures=$((failures + 1))
done < "$FRAGMENT"

if [[ "${#verified[@]}" -eq 0 && "$failures" -eq 0 ]]; then
  fail "fragment contains no required options: $FRAGMENT"
fi

if [[ "$failures" -ne 0 ]]; then
  fail "kernel config verification failed: $failures required fragment option(s) not satisfied ($KERNEL_CONFIG)"
fi

for line in "${verified[@]}"; do
  printf '%s\n' "$line"
done
