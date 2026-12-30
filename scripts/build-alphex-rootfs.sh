#!/usr/bin/env bash
set -Eeuo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
OUT_DIR="$ROOT_DIR/out"
SUITE="${ALPHEX_DEBIAN_SUITE:-stable}"
ROOTFS="${ALPHEX_ROOTFS:-$OUT_DIR/alphex-rootfs}"
MIRROR="${ALPHEX_DEBIAN_MIRROR:-https://deb.debian.org/debian}"

fail() { echo "ERROR: $*" >&2; exit 1; }
[[ "$(id -u)" -eq 0 ]] || fail "run with sudo; debootstrap and chroot require root."
command -v debootstrap >/dev/null 2>&1 || fail "install debootstrap first."
command -v chroot >/dev/null 2>&1 || fail "chroot is required."
command -v cargo >/dev/null 2>&1 || fail "install the Rust stable toolchain first."

case "$(uname -m)" in
  x86_64) ARCH=amd64; KERNEL_PACKAGE=linux-image-amd64 ;;
  aarch64) ARCH=arm64; KERNEL_PACKAGE=linux-image-arm64 ;;
  *) fail "unsupported build host architecture: $(uname -m). Use x86_64 or aarch64." ;;
esac

cd "$ROOT_DIR"
cargo build --workspace --release
for binary in alphex-desktop alphex-server bloodd blood blood-browser alphex-app; do
  [[ -x "$ROOT_DIR/target/release/$binary" ]] || fail "missing release binary: $binary"
done

mkdir -p "$OUT_DIR"
[[ ! -e "$ROOTFS" ]] || fail "rootfs target already exists: $ROOTFS (remove it explicitly before rebuilding)."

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

tar --numeric-owner --xattrs --acls -C "$ROOTFS" -czf "$OUT_DIR/alphex-$ARCH-rootfs.tar.gz" .
echo "ROOTFS_ARCHIVE=$OUT_DIR/alphex-$ARCH-rootfs.tar.gz"
echo "NOTE=This is a Linux root filesystem archive, not an installer ISO or bootable disk image."
echo "NOTE=Blood updates remain disabled until a real signed release key and endpoint are configured."
