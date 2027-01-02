# Alphex release status

**Last updated:** 2027-01-02
**Strategy:** dual-track per [ADR-0004](adr/0004-dual-track-product-strategy.md) and
[ADR-0005](adr/0005-linux-kernel-customization-policy.md). Artifacts and claims
are scoped per track and must never be conflated.

## Track A — Native Rust kernel prototype (M9, QEMU-verified)

- Verified artifact: `kernel/alphex-boot` M9 boot image (Multiboot1/BIOS via
  GRUB2) was booted in QEMU 8.2.2 TCG on emulated `q35` and `pc`; serial
  console only, three fixed tasks, no physical hardware, UEFI or KVM test.
  See [`../kernel/alphex-boot/BOOT-TEST.md`](../kernel/alphex-boot/BOOT-TEST.md).
- Host-tested kernel crate: `kernel/alphex-kernel` passes 143 tests under
  `rustc --test -D warnings`; preemptive-scheduler (5 tests) and
  process-lifecycle (9 tests) models are host-tested only and **not** wired
  into the boot kernel. `alphex-boot-check` passes 42 tests.
- Not release-qualified: this is a tiny bring-up prototype, **not** a daily
  driver. No general process creation, persistent filesystem, network/GPU/audio
  drivers, shell/toolchain/libc, SMP, UEFI handoff, Linux/Windows/Android/macOS
  binary runtime, LLM runtime or external security audit. See
  [`IMPLEMENTATION-STATUS.md`](IMPLEMENTATION-STATUS.md) and
  [`SUPER-OS-ROADMAP.md`](SUPER-OS-ROADMAP.md) (K10–K20 staged program).

## Track B — Alphex on Linux (product track)

Implemented in source:

- Rust user-space programs: Desktop, Server, Blood CLI, bloodd, Blood Browser
  host, app router, AI/UPUP contracts.
- Linux procfs ADI provider for CPU and memory.
- Server endpoints: /health, /status and /telemetry.
- Blood policy CLI and fail-closed signed update staging.
- Linux application routing to native ELF, .deb, Flatpak, AppImage, optional
  Wine and optional Waydroid.

Build status:

- Rootfs builder `scripts/build-alphex-rootfs.sh` supports `ALPHEX_OUT_DIR`,
  `ALPHEX_MIN_FREE_MIB` and writes `alphex-<arch>-rootfs.manifest.txt` with
  archive/package-list/binary SHA-256 hashes.
- Preflight `scripts/check-linux-build.sh` on the current host:
  **blocked** with `blockers=2` (`debootstrap` missing; no Cargo registry
  cache or `vendor/`), `warnings=4`. Passwordless sudo is available (builder
  must run via `sudo`), Docker socket is accessible, and `/tmp` scratch has
  ~29 GiB free while the default `OUT_DIR` under `/home` is tight (~422 MiB).
  Rootfs build has **not** been run. Details:
  [`TRACK-B-LINUX-HIGH-END.md`](TRACK-B-LINUX-HIGH-END.md) §6/§8.

Not yet release-qualified:

- **No bootable image or installer:** no installer ISO, bootable disk image,
  UEFI/BIOS boot path, A/B update slots or hardware qualification exists. The
  rootfs builder output is a root-filesystem archive only, and this build is
  currently blocked.
- **No profile packaging:** Desktop/Server are only a minimal base; developer,
  gaming, security-lab, AI/LLM and agent runtime profiles are planned, not
  packaged or gate-verified.
- Kernel customization fragment `kernel/configs/alphex-x86_64.fragment` is
  intent only; actual kernel config verification, pinned suite/kernel versions
  and reproducible-build evidence remain open.
- The canonical update unit is `packaging/linux/alphex-bloodd.service` (used
  by the rootfs builder); `packaging/systemd/alphex-bloodd.service` is a stale
  duplicate awaiting cleanup. The generated `alphex` service user is currently
  in the `sudo` group and the update unit runs as `User=root` (disabled by
  default in the rootfs build); least-privilege review remains open.
- AI is an advisory estimator foundation, not a production-trained or
  autonomous system.
- GPU, storage and accelerator ADI providers are not implemented.
- macOS GUI applications are not generally compatible.
- Wine and Waydroid require installation and per-app/per-device qualification.
- Blood's example release key and manifest endpoint are placeholders; update
  activation remains disabled.

Release acceptance requires reproducible image builds, verified kernel
config evidence, bootable installer/disk image, hardware boot tests, profile
gates, app compatibility matrix, update signature and rollback tests, security
review and SBOM.
