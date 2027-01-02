#!/usr/bin/env bash
set -Eeuo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
OUT_DIR="${ALPHEX_OUT_DIR:-$ROOT_DIR/out}"
SUITE="${ALPHEX_DEBIAN_SUITE:-stable}"
ROOTFS="${ALPHEX_ROOTFS:-$OUT_DIR/alphex-rootfs}"
MIRROR="${ALPHEX_DEBIAN_MIRROR:-https://deb.debian.org/debian}"
MIN_FREE_MIB="${ALPHEX_MIN_FREE_MIB:-5120}"
KERNEL_PACKAGE="${ALPHEX_KERNEL_PACKAGE:-}"
KERNEL_VERSION_PIN="${ALPHEX_KERNEL_VERSION:-}"
FRAGMENT="$ROOT_DIR/kernel/configs/alphex-x86_64.fragment"
CONFIG_VERIFIER="$ROOT_DIR/scripts/verify-trackb-kernel-config.sh"

fail() { echo "ERROR: $*" >&2; exit 1; }
info() { echo "INFO: $*"; }

[[ "$MIN_FREE_MIB" =~ ^[0-9]+$ ]] || fail "ALPHEX_MIN_FREE_MIB must be a non-negative integer (got: $MIN_FREE_MIB)"
[[ "$(id -u)" -eq 0 ]] || fail "run with sudo; debootstrap and chroot require root."
command -v debootstrap >/dev/null 2>&1 || fail "install debootstrap first."
command -v chroot >/dev/null 2>&1 || fail "chroot is required."
command -v cargo >/dev/null 2>&1 || fail "install the Rust stable toolchain first."
command -v tar >/dev/null 2>&1 || fail "tar is required."
command -v sha256sum >/dev/null 2>&1 || fail "sha256sum is required for build verification."
command -v df >/dev/null 2>&1 || fail "df is required to check free disk space."
command -v awk >/dev/null 2>&1 || fail "awk is required to write the package list."

case "$(uname -m)" in
  x86_64) ARCH=amd64 ;;
  aarch64) ARCH=arm64 ;;
  *) fail "unsupported build host architecture: $(uname -m). Use x86_64 or aarch64." ;;
esac
if [[ -z "$KERNEL_PACKAGE" ]]; then
  case "$ARCH" in
    amd64) KERNEL_PACKAGE=linux-image-amd64 ;;
    arm64) KERNEL_PACKAGE=linux-image-arm64 ;;
  esac
fi
[[ "$KERNEL_PACKAGE" =~ ^linux-image-[a-z0-9][a-z0-9.+-]*$ ]] || fail "ALPHEX_KERNEL_PACKAGE must be a linux-image-* package name (got: $KERNEL_PACKAGE)"
if [[ -n "$KERNEL_VERSION_PIN" ]]; then
  [[ "$KERNEL_VERSION_PIN" =~ ^[A-Za-z0-9.+:~_-]+$ ]] || fail "ALPHEX_KERNEL_VERSION contains unsupported characters: $KERNEL_VERSION_PIN"
  KERNEL_VERSION_PINNED=true
else
  KERNEL_VERSION_PINNED=false
fi
if [[ "$SUITE" != "stable" ]]; then
  SUITE_PINNED=true
else
  SUITE_PINNED=false
fi
if [[ "$SUITE_PINNED" == true && "$KERNEL_VERSION_PINNED" == true ]]; then
  PINNED=true
else
  PINNED=false
fi
[[ -r "$FRAGMENT" ]] || fail "required kernel config fragment is missing: $FRAGMENT"
[[ -r "$CONFIG_VERIFIER" ]] || fail "kernel config verifier is missing: $CONFIG_VERIFIER"

ARCHIVE="$OUT_DIR/alphex-$ARCH-rootfs.tar.gz"
MANIFEST="$OUT_DIR/alphex-$ARCH-rootfs.manifest.txt"
PACKAGE_LIST="$OUT_DIR/alphex-$ARCH-packages.txt"

cd "$ROOT_DIR"

# Create the output directory before expensive work so early failures are clear.
mkdir -p "$OUT_DIR"

existing_ancestor() {
  local path="$1"
  while [[ ! -e "$path" ]]; do
    path="$(dirname "$path")"
  done
  printf '%s\n' "$path"
}

check_free_space() {
  local label="$1" path="$2" probe avail
  probe="$(existing_ancestor "$path")"
  avail="$(df -Pm "$probe" | awk 'NR==2 {print $4}')"
  [[ "$avail" =~ ^[0-9]+$ ]] || fail "unable to determine free disk space for $label ($path investigated at $probe)."
  if (( avail < MIN_FREE_MIB )); then
    fail "$label has only ${avail} MiB free at $probe (need >= ${MIN_FREE_MIB} MiB). Set ALPHEX_OUT_DIR/ALPHEX_ROOTFS to a filesystem with more space or lower ALPHEX_MIN_FREE_MIB explicitly."
  fi
  info "free disk for $label: ${avail} MiB available at $probe (minimum ${MIN_FREE_MIB} MiB)"
}

# Check both the archive destination and the rootfs staging location before
# running cargo or debootstrap, since either may live on a different filesystem.
check_free_space "OUT_DIR" "$OUT_DIR"
check_free_space "ROOTFS parent" "$ROOTFS"

BINARIES=(alphex-desktop alphex-server bloodd blood blood-browser alphex-app)

[[ ! -e "$ROOTFS" ]] || fail "rootfs target already exists: $ROOTFS (remove it explicitly before rebuilding)."

cargo build --workspace --release
for binary in "${BINARIES[@]}"; do
  [[ -x "$ROOT_DIR/target/release/$binary" ]] || fail "missing release binary: $binary"
done

list_installed_kernel_packages() {
  awk '
    /^Package:/ { pkg=$2 }
    /^Version:/ { ver=$2 }
    /^Architecture:/ { arch=$2 }
    /^Status:/ { status=$0 }
    /^$/ {
      if (pkg ~ /^linux-image-/ && status ~ /installed/) {
        printf "%s\t%s\t%s\n", pkg, ver, arch
      }
      pkg=""; ver=""; arch=""; status=""
    }
    END {
      if (pkg ~ /^linux-image-/ && status ~ /installed/) {
        printf "%s\t%s\t%s\n", pkg, ver, arch
      }
    }
  ' "$ROOTFS/var/lib/dpkg/status"
}

load_kernel_package_state() {
  local status_file="$ROOTFS/var/lib/dpkg/status"
  [[ -r "$status_file" ]] || fail "rootfs dpkg status database is missing or unreadable: $status_file"

  local -a entries=()
  local -a concrete=()
  local pkg ver arch
  while IFS=$'\t' read -r pkg ver arch; do
    [[ -n "$pkg" ]] && entries+=("$pkg"$'\t'"$ver")
  done < <(list_installed_kernel_packages)

  KERNEL_PACKAGE_VERSION=""
  KERNEL_INSTALLED_PACKAGE=""
  KERNEL_INSTALLED_VERSION=""
  KERNEL_RELEASE=""

  local entry
  for entry in "${entries[@]}"; do
    pkg="${entry%%$'\t'*}"
    ver="${entry#*$'\t'}"
    if [[ "$pkg" == "$KERNEL_PACKAGE" ]]; then
      KERNEL_PACKAGE_VERSION="$ver"
    fi
  done

  case "$KERNEL_PACKAGE" in
    linux-image-amd64|linux-image-arm64)
      for entry in "${entries[@]}"; do
        pkg="${entry%%$'\t'*}"
        ver="${entry#*$'\t'}"
        case "$pkg" in
          linux-image-amd64|linux-image-arm64) continue ;;
        esac
        concrete+=("$pkg"$'\t'"$ver")
      done
      ;;
    *)
      # A custom kernel package may itself be a concrete image package or a
      # meta package that pulls in exactly one concrete linux-image-* package.
      for entry in "${entries[@]}"; do
        pkg="${entry%%$'\t'*}"
        ver="${entry#*$'\t'}"
        [[ "$pkg" == "$KERNEL_PACKAGE" ]] && continue
        concrete+=("$pkg"$'\t'"$ver")
      done
      if [[ "${#concrete[@]}" -eq 0 ]]; then
        [[ -n "$KERNEL_PACKAGE_VERSION" ]] || fail "kernel package $KERNEL_PACKAGE is not installed in the rootfs according to $status_file"
        concrete+=("$KERNEL_PACKAGE"$'\t'"$KERNEL_PACKAGE_VERSION")
      fi
      ;;
  esac

  [[ "${#concrete[@]}" -ge 1 ]] || fail "no installed concrete linux-image-* package found in $status_file (requested $KERNEL_PACKAGE)"
  if [[ "${#concrete[@]}" -gt 1 ]]; then
    fail "multiple concrete linux-image-* packages installed in rootfs (${concrete[*]}); cannot identify a single installed kernel version. Rebuild from a clean rootfs or pin one kernel package."
  fi

  KERNEL_INSTALLED_PACKAGE="${concrete[0]%%$'\t'*}"
  KERNEL_INSTALLED_VERSION="${concrete[0]#*$'\t'}"
  KERNEL_RELEASE="${KERNEL_INSTALLED_PACKAGE#linux-image-}"
  [[ -n "$KERNEL_INSTALLED_VERSION" ]] || fail "unable to determine installed version for $KERNEL_INSTALLED_PACKAGE from $status_file"
}

reconcile_kernel_version_pin() {
  load_kernel_package_state
  if [[ "$KERNEL_VERSION_PINNED" != true ]]; then
    info "kernel version unpinned; installing current $SUITE package for $KERNEL_PACKAGE (installed: $KERNEL_INSTALLED_PACKAGE=$KERNEL_INSTALLED_VERSION)"
    return 0
  fi
  if [[ "$KERNEL_INSTALLED_VERSION" == "$KERNEL_VERSION_PIN" ]]; then
    info "kernel version pin satisfied: $KERNEL_INSTALLED_PACKAGE=$KERNEL_INSTALLED_VERSION"
    return 0
  fi
  info "installed kernel version $KERNEL_INSTALLED_PACKAGE=$KERNEL_INSTALLED_VERSION does not match ALPHEX_KERNEL_VERSION=$KERNEL_VERSION_PIN; attempting exact package install"
  chroot "$ROOTFS" /usr/bin/env DEBIAN_FRONTEND=noninteractive /usr/bin/apt-get update \
    || fail "apt-get update failed while trying to install pinned kernel version $KERNEL_VERSION_PIN"
  chroot "$ROOTFS" /usr/bin/env DEBIAN_FRONTEND=noninteractive /usr/bin/apt-get install -y --allow-downgrades --no-install-recommends "${KERNEL_PACKAGE}=${KERNEL_VERSION_PIN}" \
    || fail "unable to install exact pinned kernel package ${KERNEL_PACKAGE}=${KERNEL_VERSION_PIN}"
  load_kernel_package_state
  if [[ "$KERNEL_INSTALLED_VERSION" != "$KERNEL_VERSION_PIN" ]]; then
    fail "installed kernel version $KERNEL_INSTALLED_PACKAGE=$KERNEL_INSTALLED_VERSION does not match ALPHEX_KERNEL_VERSION=$KERNEL_VERSION_PIN after exact install"
  fi
  info "kernel version pin installed: $KERNEL_INSTALLED_PACKAGE=$KERNEL_INSTALLED_VERSION"
}

verify_installed_kernel_config() {
  local -a candidates=()
  local -a matching=()
  local f rel candidate_hash first_hash

  shopt -s nullglob
  for f in "$ROOTFS"/boot/config-* "$ROOTFS"/usr/lib/modules/*/config; do
    if [[ -f "$f" && -r "$f" ]]; then
      candidates+=("$f")
    fi
  done
  shopt -u nullglob

  if [[ "${#candidates[@]}" -eq 0 ]]; then
    fail "installed kernel package $KERNEL_INSTALLED_PACKAGE did not provide /boot/config-* or /usr/lib/modules/*/config in the rootfs; cannot verify required kernel fragment $FRAGMENT (refusing to create archive/manifest)."
  fi

  for f in "${candidates[@]}"; do
    case "$f" in
      "$ROOTFS/boot/config-$KERNEL_RELEASE"|"$ROOTFS/usr/lib/modules/$KERNEL_RELEASE/config")
        matching+=("$f")
        ;;
    esac
  done
  if [[ "${#matching[@]}" -gt 0 ]]; then
    candidates=("${matching[@]}")
  fi

  if [[ "${#candidates[@]}" -gt 1 ]]; then
    first_hash="$(sha256sum "${candidates[0]}" | awk '{print $1}')"
    for f in "${candidates[@]}"; do
      candidate_hash="$(sha256sum "$f" | awk '{print $1}')"
      if [[ "$candidate_hash" != "$first_hash" ]]; then
        fail "multiple differing kernel config files found in rootfs (${candidates[*]}); cannot choose which actual config to verify"
      fi
    done
  fi

  KERNEL_CONFIG_HOST=""
  for f in "${candidates[@]}"; do
    case "$f" in
      "$ROOTFS"/boot/config-*)
        KERNEL_CONFIG_HOST="$f"
        break
        ;;
    esac
  done
  if [[ -z "$KERNEL_CONFIG_HOST" ]]; then
    KERNEL_CONFIG_HOST="${candidates[0]}"
  fi
  rel="${KERNEL_CONFIG_HOST#"$ROOTFS"}"
  info "verifying installed kernel config $rel against $FRAGMENT"

  if ! VERIFIED_FRAGMENT_OPTIONS="$(bash "$CONFIG_VERIFIER" "$FRAGMENT" "$KERNEL_CONFIG_HOST")"; then
    fail "installed kernel config $rel does not satisfy required fragment $FRAGMENT; refusing to create archive or manifest"
  fi
  [[ -n "$VERIFIED_FRAGMENT_OPTIONS" ]] || fail "kernel config verifier returned no verified options for $FRAGMENT"

  KERNEL_CONFIG_REL="$rel"
  KERNEL_CONFIG_SHA256="$(sha256sum "$KERNEL_CONFIG_HOST" | awk '{print $1}')"
  KERNEL_FRAGMENT_REL="${FRAGMENT#"$ROOT_DIR/"}"
  KERNEL_FRAGMENT_SHA256="$(sha256sum "$FRAGMENT" | awk '{print $1}')"
  KERNEL_VERIFIED_OPTIONS="$VERIFIED_FRAGMENT_OPTIONS"
  KERNEL_VERIFIED_OPTION_COUNT="$(printf '%s\n' "$VERIFIED_FRAGMENT_OPTIONS" | awk 'NF { n++ } END { print n + 0 }')"
  info "verified $KERNEL_VERIFIED_OPTION_COUNT required kernel config option(s) in $rel"
}

INCLUDE="systemd,systemd-sysv,dbus,dbus-x11,network-manager,sudo,ca-certificates,curl,locales,$KERNEL_PACKAGE,xserver-xorg,xfce4,lightdm,fonts-dejavu-core,libgtk-3-0,libwebkit2gtk-4.1-0,libxkbcommon0,libxkbcommon-x11-0,libxcb1,libxcb-render0,libxcb-shape0,libxcb-xfixes0,libgl1,libgl1-mesa-dri,flatpak,xdg-utils,policykit-1"
debootstrap --arch="$ARCH" --variant=minbase --include="$INCLUDE" "$SUITE" "$ROOTFS" "$MIRROR"

reconcile_kernel_version_pin

mkdir -p "$ROOTFS/etc/alphex" "$ROOTFS/var/lib/alphex/updates"
install -D -m 0755 "$ROOT_DIR/target/release/alphex-desktop" "$ROOTFS/usr/bin/alphex-desktop"
install -D -m 0755 "$ROOT_DIR/target/release/alphex-server" "$ROOTFS/usr/bin/alphex-server"
install -D -m 0755 "$ROOT_DIR/target/release/bloodd" "$ROOTFS/usr/bin/bloodd"
install -D -m 0755 "$ROOT_DIR/target/release/blood" "$ROOTFS/usr/bin/blood"
install -D -m 0755 "$ROOT_DIR/target/release/blood-browser" "$ROOTFS/usr/bin/blood-browser"
install -D -m 0755 "$ROOT_DIR/target/release/alphex-app" "$ROOTFS/usr/bin/alphex-app"
install -D -m 0644 "$ROOT_DIR/config/system-update.blood" "$ROOTFS/etc/alphex/system-update.blood"
install -D -m 0644 "$ROOT_DIR/packaging/linux/alphex-server.service" "$ROOTFS/etc/systemd/system/alphex-server.service"
install -D -m 0644 "$ROOT_DIR/packaging/linux/alphex-bloodd.service" "$ROOTFS/etc/systemd/system/alphex-bloodd.service"
install -D -m 0644 "$ROOT_DIR/packaging/linux/alphex-desktop.desktop" "$ROOTFS/usr/share/applications/alphex-desktop.desktop"
install -D -m 0644 "$ROOT_DIR/packaging/linux/alphex-blood-browser.desktop" "$ROOTFS/usr/share/applications/alphex-blood-browser.desktop"

cat > "$ROOTFS/etc/hostname" <<'HOSTNAME'
alphex
HOSTNAME
cat > "$ROOTFS/etc/os-release" <<'OSRELEASE'
NAME="Alphex OS"
PRETTY_NAME="Alphex OS"
ID=alphex
ID_LIKE=debian
VERSION="1.2.0"
VERSION_ID="1.2.0"
HOME_URL="https://github.com/NepsenX/Alphex-OS"
OSRELEASE

mkdir -p "$ROOTFS/etc/xdg/autostart"
cat > "$ROOTFS/etc/xdg/autostart/alphex-control-center.desktop" <<'AUTOSTART'
[Desktop Entry]
Type=Application
Name=Alphex Control Center
Exec=/usr/bin/alphex-desktop
OnlyShowIn=XFCE;
X-GNOME-Autostart-enabled=true
AUTOSTART

chroot "$ROOTFS" /usr/sbin/useradd --create-home --shell /bin/bash --groups sudo,video,audio alphex
chroot "$ROOTFS" /usr/sbin/passwd --lock alphex
printf 'en_US.UTF-8 UTF-8\n' > "$ROOTFS/etc/locale.gen"
chroot "$ROOTFS" /usr/sbin/locale-gen
systemctl --root="$ROOTFS" enable NetworkManager lightdm alphex-server
systemctl --root="$ROOTFS" disable alphex-bloodd || true

# ADR-0005 gate: fail closed before cleaning or archiving if the actual
# installed kernel config does not contain every required fragment option.
verify_installed_kernel_config

chroot "$ROOTFS" /usr/bin/apt-get clean
rm -rf "$ROOTFS/var/lib/apt/lists"

tar --numeric-owner --xattrs --acls -C "$ROOTFS" -czf "$ARCHIVE" .

# Package list reference: parse the rootfs dpkg database directly so no host
# dpkg-query dependency is required.
PACKAGE_LIST_REF="unavailable (no dpkg status database in rootfs)"
PACKAGE_LIST_SHA256="unavailable"
PACKAGE_COUNT="0"
if [[ -r "$ROOTFS/var/lib/dpkg/status" ]]; then
  awk '
    /^Package:/ { pkg=$2 }
    /^Version:/ { ver=$2 }
    /^Architecture:/ { arch=$2 }
    /^$/ {
      if (pkg != "") { printf "%s\t%s\t%s\n", pkg, ver, arch }
      pkg=""; ver=""; arch=""
    }
    END {
      if (pkg != "") { printf "%s\t%s\t%s\n", pkg, ver, arch }
    }
  ' "$ROOTFS/var/lib/dpkg/status" > "$PACKAGE_LIST"
  if [[ -s "$PACKAGE_LIST" ]]; then
    PACKAGE_COUNT="$(wc -l < "$PACKAGE_LIST" | tr -d ' ')"
    PACKAGE_LIST_SHA256="$(sha256sum "$PACKAGE_LIST" | awk '{print $1}')"
    PACKAGE_LIST_REF="$PACKAGE_LIST"
  else
    rm -f "$PACKAGE_LIST"
  fi
fi

ARCHIVE_SHA256="$(sha256sum "$ARCHIVE" | awk '{print $1}')"
ARCHIVE_SIZE_BYTES="$(wc -c < "$ARCHIVE" | tr -d ' ')"
BUILD_DATE_UTC="$(date -u +%Y-%m-%dT%H:%M:%SZ)"

{
  printf 'ALPHEX-ROOTFS-MANIFEST-V1\n'
  printf 'DATE_UTC=%s\n' "$BUILD_DATE_UTC"
  printf 'SUITE=%s\n' "$SUITE"
  printf 'SUITE_PINNED=%s\n' "$SUITE_PINNED"
  printf 'ARCH=%s\n' "$ARCH"
  printf 'HOST_ARCH=%s\n' "$(uname -m)"
  printf 'KERNEL_PACKAGE=%s\n' "$KERNEL_PACKAGE"
  printf 'KERNEL_PACKAGE_VERSION=%s\n' "$KERNEL_PACKAGE_VERSION"
  printf 'KERNEL_INSTALLED_PACKAGE=%s\n' "$KERNEL_INSTALLED_PACKAGE"
  printf 'KERNEL_INSTALLED_VERSION=%s\n' "$KERNEL_INSTALLED_VERSION"
  if [[ "$KERNEL_VERSION_PINNED" == true ]]; then
    printf 'KERNEL_VERSION_PIN=%s\n' "$KERNEL_VERSION_PIN"
  else
    printf 'KERNEL_VERSION_PIN=UNPINNED\n'
  fi
  printf 'KERNEL_VERSION_PINNED=%s\n' "$KERNEL_VERSION_PINNED"
  printf 'PINNED=%s\n' "$PINNED"
  printf 'KERNEL_CONFIG_PATH=%s\n' "$KERNEL_CONFIG_REL"
  printf 'KERNEL_CONFIG_SHA256=%s\n' "$KERNEL_CONFIG_SHA256"
  printf 'KERNEL_CONFIG_FRAGMENT=%s\n' "$KERNEL_FRAGMENT_REL"
  printf 'KERNEL_CONFIG_FRAGMENT_SHA256=%s\n' "$KERNEL_FRAGMENT_SHA256"
  printf 'KERNEL_CONFIG_VERIFIED_OPTIONS_COUNT=%s\n' "$KERNEL_VERIFIED_OPTION_COUNT"
  while IFS= read -r verified_option; do
    [[ -n "$verified_option" ]] || continue
    printf 'KERNEL_CONFIG_VERIFIED_OPTION=%s\n' "$verified_option"
  done <<< "$KERNEL_VERIFIED_OPTIONS"
  printf 'MIRROR=%s\n' "$MIRROR"
  printf 'ROOTFS_ARCHIVE=%s\n' "$ARCHIVE"
  printf 'ROOTFS_ARCHIVE_SHA256=%s\n' "$ARCHIVE_SHA256"
  printf 'ROOTFS_ARCHIVE_SIZE_BYTES=%s\n' "$ARCHIVE_SIZE_BYTES"
  printf 'PACKAGE_LIST=%s\n' "$PACKAGE_LIST_REF"
  printf 'PACKAGE_COUNT=%s\n' "$PACKAGE_COUNT"
  printf 'PACKAGE_LIST_SHA256=%s\n' "$PACKAGE_LIST_SHA256"
  for binary in "${BINARIES[@]}"; do
    digest="$(sha256sum "$ROOT_DIR/target/release/$binary" | awk '{print $1}')"
    printf 'BINARY_SHA256 %s=%s\n' "$binary" "$digest"
  done
  printf 'NOTE=Binaries are the release build outputs from target/release installed into /usr/bin in the rootfs.\n'
  printf 'NOTE=This is a Linux root filesystem archive, not a bootable installer, ISO, or disk image.\n'
  printf 'NOTE=Blood updates remain disabled until a real signed release key and endpoint are configured.\n'
  printf 'NOTE=Kernel config gate passed: KERNEL_CONFIG_PATH lists every required option in %s with matching values.\n' "$KERNEL_FRAGMENT_REL"
  printf 'NOTE=PINNED=true only when SUITE is an explicit codename (not stable) and ALPHEX_KERNEL_VERSION is set; archive snapshot pinning is not performed.\n'
} > "$MANIFEST"

echo "ROOTFS_ARCHIVE=$ARCHIVE"
echo "ROOTFS_MANIFEST=$MANIFEST"
if [[ "$PACKAGE_LIST_REF" != unavailable* ]]; then
  echo "PACKAGE_LIST=$PACKAGE_LIST_REF"
fi
echo "NOTE=This is a Linux root filesystem archive, not an installer ISO or bootable disk image."
echo "NOTE=Blood updates remain disabled until a real signed release key and endpoint are configured."
