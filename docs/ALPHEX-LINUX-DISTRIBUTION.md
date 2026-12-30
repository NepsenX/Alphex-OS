# Alphex Linux distribution build

Alphex uses Debian's Linux kernel and package ecosystem as the first distribution base. It customizes the root filesystem, branding, Desktop/Server profiles, service set, Blood tooling, browser host and app router.

## Build artifact

scripts/build-alphex-rootfs.sh creates a root filesystem archive for the host architecture (x86_64 or aarch64). The script builds Rust binaries, bootstraps Debian stable, installs the distribution kernel and system packages, adds Alphex binaries/services and exports a tar.gz archive.

The archive is a **root filesystem**, not an ISO, USB installer or complete disk image. A later image builder must add partition layout, UEFI/BIOS bootloader, initramfs, signed boot policy, installer, recovery and tested A/B update slots.

## Desktop profile

The current profile installs XFCE/LightDM as a stable session base and launches the Alphex Control Center on login. This lets the Rust UI provide Alphex-specific system controls while the complete desktop shell and window management are still being customized.

## Server profile

The Server edition omits the graphical session in its future minimal profile. The first rootfs builder is a shared reference environment; a production Server image should use a smaller package list and enable only required services.

## Kernel and runtime packages

The Linux kernel remains distribution-supplied and security-maintained. The x86_64 kernel feature fragment lists required cgroups, namespaces, seccomp, BPF, overlayfs and optional Android Binder capabilities. The release pipeline must inspect the actual kernel configuration rather than assuming the fragment was applied.

Wine and Waydroid are optional, not part of the minimal image. Wine is app-dependent. Waydroid needs Binder and a supported graphics/session environment. macOS application support is experimental and not generally promised.
