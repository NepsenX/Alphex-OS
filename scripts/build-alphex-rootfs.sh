#!/usr/bin/env bash
set -Eeuo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
OUT_DIR="${ALPHEX_OUT_DIR:-$ROOT_DIR/out}"
SUITE="${ALPHEX_DEBIAN_SUITE:-stable}"
ROOTFS="${ALPHEX_ROOTFS:-$OUT_DIR/alphex-rootfs}"
MIRROR="${ALPHEX_DEBIAN_MIRROR:-https://deb.debian.org/debian}"
MIN_FREE_MIB="${ALPHEX_MIN_FREE_MIB:-5120}"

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
  x86_64) ARCH=amd64; KERNEL_PACKAGE=linux-image-amd64 ;;
  aarch64) ARCH=arm64; KERNEL_PACKAGE=linux-image-arm64 ;;
  *) fail "unsupported build host architecture: $(uname -m). Use x86_64 or aarch64." ;;
esac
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

INCLUDE="systemd,systemd-sysv,dbus,dbus-x11,network-manager,sudo,ca-certificates,curl,locales,$KERNEL_PACKAGE,xserver-xorg,xfce4,lightdm,fonts-dejavu-core,libgtk-3-0,libwebkit2gtk-4.1-0,libxkbcommon0,libxkbcommon-x11-0,libxcb1,libxcb-render0,libxcb-shape0,libxcb-xfixes0,libgl1,libgl1-mesa-dri,flatpak,xdg-utils,policykit-1"
debootstrap --arch="$ARCH" --variant=minbase --include="$INCLUDE" "$SUITE" "$ROOTFS" "$MIRROR"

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
  printf 'ARCH=%s\n' "$ARCH"
  printf 'HOST_ARCH=%s\n' "$(uname -m)"
  printf 'KERNEL_PACKAGE=%s\n' "$KERNEL_PACKAGE"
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
} > "$MANIFEST"

echo "ROOTFS_ARCHIVE=$ARCHIVE"
echo "ROOTFS_MANIFEST=$MANIFEST"
if [[ "$PACKAGE_LIST_REF" != unavailable* ]]; then
  echo "PACKAGE_LIST=$PACKAGE_LIST_REF"
fi
echo "NOTE=This is a Linux root filesystem archive, not an installer ISO or bootable disk image."
echo "NOTE=Blood updates remain disabled until a real signed release key and endpoint are configured."
