# Alphex release status

Current architecture direction: Linux kernel distribution, not an independent kernel.

## Implemented in source

- Rust workspace with Desktop, Server, Blood, Blood Browser, app router, AI contracts and UPUP.
- Linux procfs ADI provider for CPU and memory.
- Server endpoints: /health, /status and /telemetry.
- Blood policy CLI and fail-closed signed update staging.
- Linux application routing to native ELF, .deb, Flatpak, AppImage, optional Wine and optional Waydroid.

## Not yet release-qualified

- No signed installer ISO or bootable disk image is included in this commit.
- Rootfs builder output has not yet been run and validated on physical hardware.
- No custom Linux kernel patchset is required or claimed; the supplied distro kernel is the kernel baseline.
- AI is an advisory estimator foundation, not a production-trained or autonomous system.
- GPU, storage and accelerator ADI providers are not implemented.
- macOS GUI applications are not generally compatible.
- Wine and Waydroid require installation and per-app/per-device qualification.
- Blood's example release key and manifest endpoint are placeholders; update activation remains disabled.

Release acceptance requires reproducible image builds, kernel config evidence, hardware boot tests, app compatibility matrix, update signature and rollback tests, security review and SBOM.
