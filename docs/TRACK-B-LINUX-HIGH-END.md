# Track B — Linux-based Alphex high-end OS plan (honest scope)

Status: **planning document, 2027-01-02.** Track B reuses the Linux kernel
and Debian/Linux ecosystem; it is **not** an Alphex-owned kernel. The native
Rust kernel remains Track A (`docs/SUPER-OS-ROADMAP.md`). No "super kernel
ever" claim is permitted without measured evidence on named hardware.

## 1. What "use Linux and upgrade Linux" can and cannot mean

A real Linux-based high-end OS is achievable by:

1. Pinning a stable upstream/LTS kernel and a Debian or similar userspace base.
2. Applying a **small, reviewable kernel configuration and patch set** for
   Alphex requirements: cgroups v2, namespaces, seccomp, Landlock/AppArmor,
   IOMMU, DMA, zram/swap, containers, virtualization, GPU/accelerator support,
   controller/input support and low-latency options where measured.
3. Building Alphex-owned userspace services on top: Blood policy/update
   tooling, desktop/server control surface, app router, compatibility
   profiles, sandboxed AI/agent services, audit and recovery.
4. Validating with benchmarks, hardware tests, security review and signed
   reproducible releases.

It does **not** mean:

- rebranding upstream Linux as a new "super kernel";
- applying random scheduler/BPF patches and claiming speedups without paired
  benchmarks and failure data;
- running AI/LLM services with kernel privilege;
- promising every game, every Windows/macOS app, or AGI.

The Linux kernel is mature and security-maintained by a large community.
Alphex should reuse that strength and add integration, policy, profiles,
hardening and honest qualification rather than fork it unnecessarily.

## 2. Kernel customization policy

See ADR-0005 (`docs/adr/0005-linux-kernel-customization-policy.md`).

- Base on a pinned upstream LTS/stable release or the distribution's
  security-maintained kernel package. Track exact version, config and
  provenance in the SBOM.
- Keep `kernel/configs/alphex-x86_64.fragment` as required feature intent;
  verify options against the selected kernel tree with `make olddefconfig`
  (never assume a fragment applied).
- No out-of-tree patch unless it has: a written requirement, upstream link
  or patch provenance, a test, a rollback story and a benchmark if claiming
  performance. Candidate experiments (sched_ext policies, low-latency tuning,
  filesystem tweaks) stay opt-in and measured.
- GPU: use Mesa/RADV/ANV/Intel drivers where open; NVIDIA proprietary drivers
  are an optional packaging profile with license/secure-boot trade-offs.
- Security: Secure Boot/module signing where possible, IOMMU on where
  supported, unprivileged user namespaces policy, BPF restrictions, locked
  down `kptr_restrict`/`dmesg_restrict`, auditd, signed packages, A/B
  rootfs updates and rollback.
- No disabled security mitigations for benchmark wins.

## 3. Alphex profiles (what "do them all" means in Track B)

Track B should ship **one base OS with explicit optional profiles**, not a
single bloated image:

| Profile | Contents | Verification gate |
|---|---|---|
| **Base Desktop** | Debian base, XFCE/LightDM or selected desktop session, Alphex control center, browser host, audio/network/printing/VPN, software center (Flatpak/apt), backups | clean QEMU boot + physical boot, login, suspend/resume, update + rollback |
| **Developer / Coding** | rustc/cargo (or rustup), C/C++/Clang, Python, git, editors, debuggers/profilers, Podman/Distrobox, SSH, man pages/docs, build tools | compile and run a native project from source offline; run containerized build; debug a crashing program |
| **Gaming** | 32-bit multiarch, Mesa Vulkan/OpenGL, Steam/Proton optional (license/user opt-in), GameMode, MangoHud, controller/HID support, GPU driver manager; Wine optional | named games/apps on named hardware with FPS and known failures; anti-cheat/DRM limits documented |
| **Authorized Security Lab** | QEMU/KVM, libvirt, Podman/Docker rootless, Wireshark/tcpdump, nmap, audit tools, isolated lab networks, snapshot/rollback | isolated VM/container lab, packet capture with least privilege, no default listening services; no malware or unauthorized-access automation |
| **AI / LLM Workload** | Optional GPU/accelerator drivers (CUDA/ROCm where licensed/supported), Vulkan compute, llama.cpp/Ollama-class inference service packaged unprivileged, model store with hashes, memory/thermal controls | measured tokens/sec and RAM on named hardware/model; sandboxed service; no model kernel authority |
| **Agent / Autonomy Runtime** | Sandboxed service orchestration, capability/Blood-policy gates, audit logs, checkpoint/restore, multi-node scheduling hooks | policy-bypass and sandbox-escape tests; deterministic denial tests; no AGI claim |

All profiles share the same base and policy layer. A profile is not "done"
because an APT metapackage exists; its gate must be executed.

## 4. Delivery stages for Track B

### B0 — Preflight and reproducible baseline (current)

- Run `scripts/check-linux-build.sh`; record missing hosts prerequisites.
- Pin base suite/snapshot, kernel version/config, package manifest, Alphex
  binary hashes and build environment.
- **Gate:** every host prerequisite either passes or is listed as a blocker;
  no unverified "ready" claim.
- **Status:** preflight script done and run (2027-01-02); pinned
  suite/kernel versions and reproducible-build evidence still open.

### B1 — Reproducible rootfs artifact (in progress, build not run)

- Extend `scripts/build-alphex-rootfs.sh` to accept pinned versions and emit
  a manifest/SBOM; build from a clean host or container.
- Verify installed kernel config actually contains the fragment options.
- **Gate:** repeatable rootfs tarball with hashes; service files enabled and
  checked; no secrets in image.
- **Status:** builder now supports `ALPHEX_OUT_DIR`, `ALPHEX_MIN_FREE_MIB`
  and emits `ALPHEX-ROOTFS-MANIFEST-V1` (`alphex-<arch>-rootfs.manifest.txt`)
  with archive/package-list/binary SHA-256 hashes (commit `219dcba`).
  Pinned versions, actual kernel-config verification, service-file checks and
  the rootfs build itself remain open; rootfs build is blocked on this host.

### B2 — Bootable image and installer

- Use a maintained image builder (live-build/debos/mkosi or equivalent) to
  produce a UEFI+BIOS disk/ISO with kernel, initramfs, bootloader, installer,
  recovery and A/B update slots.
- Boot the built image in QEMU and on one named physical x86_64 machine.
- **Gate:** clean install, first boot, reboot persistence, update/rollback,
  recovery mode, serial/framebuffer log.

### B3 — Daily-driver desktop qualification

- Test browser, file manager, terminal, audio, Wi-Fi/Ethernet, suspend/resume,
  printing, VPN, screen sharing, accessibility, locale/keyboard.
- **Gate:** named hardware daily-driver checklist; known issues listed.

### B4 — Developer profile

- Package toolchains/editors/debuggers/containers and offline docs; verify
  compiling and debugging a real project.
- **Gate:** reproducible coding workflow test on the installed OS.

### B5 — Gaming profile

- Open GPU stack + controller/audio/display; optional Steam/Proton/Wine.
- **Gate:** named-game compatibility matrix with hardware/FPS/limitations.
  Do not promise anti-cheat compatibility.

### B6 — Authorized security lab profile

- Isolated VMs/containers, capture/audit tooling, hardening baseline.
- **Gate:** internal security review, external audit plan, negative tests.
  Only authorized defensive/testing use is supported.

### B7 — AI/LLM workload profile

- Accelerator drivers, inference engine packaging, model store, sandboxed
  systemd units, resource limits and audit.
- **Gate:** measured inference on named hardware/model; sandbox tests.
- **AGI:** not a deliverable. An OS can host agents; it cannot create AGI.

### B8 — Release qualification

- Signed reproducible image, SBOM, secure boot/update chain, rollback test,
  hardware compatibility list, support/security response docs, external
  audit and honest release notes.

## 5. Track A / Track B relationship

- Track B may reuse stable Alphex-owned crates (Blood, crypto, ABI models)
  and the native kernel may later adopt Linux UAPI lessons, but neither
  track's artifacts may be mislabeled as the other.
- Track B is the pragmatic route to a usable coding/work/gaming/AI machine
  now; Track A remains the long-term own-kernel R&D path.
- Both tracks follow the same honesty rule: no "super OS" or "super kernel"
  claim without measured acceptance evidence.

## 6. Baseline preflight (2027-01-02, this host; updated after commit `219dcba`)

`bash scripts/check-linux-build.sh` was run (non-destructive) on the current
development host (`x86_64`, host kernel `6.18.66+`, 7943 MiB RAM) with the
current script. Result: `Summary: blockers=2 warnings=4`, exit status 1.

- **Blockers (2):** `debootstrap` missing; no Cargo registry cache
  (`$HOME/.cargo/registry/cache`) or `vendor/` directory, so the workspace
  build cannot be assumed offline.
- **Privileges (PASS):** current user is `uid 1000` (not root), but
  passwordless sudo works; `scripts/build-alphex-rootfs.sh` must be invoked
  via `sudo`.
- **Docker (PASS, optional):** Docker binary present and
  `/var/run/docker.sock` is accessible as `uid 1000` (optional container
  builder).
- **Disk:** default `OUT_DIR` (`<repo>/out`) has ~422 MiB free, below the
  5120 MiB threshold — reported as `[INFO]`, tight for rootfs staging/output.
  Build scratch `/tmp` has ~29 GiB free (`[PASS]`); use
  `ALPHEX_OUT_DIR=/tmp/alphex-out` for the rootfs build.
- **Warnings (4):** optional `qemu-system-x86_64`, `grub-mkrescue` and
  `xorriso` not on PATH; `/dev/kvm` absent (TCG-only emulation). The
  fragment-comment warning was refined to ignore the benign header line (the
  fragment still must be verified against the target kernel with
  `olddefconfig`; it has no `# CONFIG_* is not set` lines today).
- **Passed:** all checked source inputs; `chroot`, `tar`, `sha256sum`, `df`,
  `awk`, `systemctl`; `rustc 1.101.0` (PATH `rustc` is a rustup proxy, so the
  preflight resolves the installed direct toolchain binary to avoid a network
  sync); `cargo` command present (not executed by preflight); host RAM
  7943 MiB; kernel fragment lists `CONFIG_CGROUPS`, `CONFIG_NAMESPACES`,
  `CONFIG_SECCOMP`, `CONFIG_OVERLAY_FS`.

Therefore Track B rootfs build is **not runnable on this host as-is**. It
needs a host/container with `debootstrap` (and root, network/apt access),
several GiB free disk at `ALPHEX_OUT_DIR` (e.g. `/tmp/alphex-out`), and either
network-fetched Cargo dependencies or a populated vendor/cache. The preflight
script did not install packages or modify host state.

Rootfs builder capability added in commit `219dcba`:
`scripts/build-alphex-rootfs.sh` now supports `ALPHEX_OUT_DIR` and
`ALPHEX_MIN_FREE_MIB`, checks free space for both `OUT_DIR` and rootfs staging,
and writes `alphex-<arch>-rootfs.manifest.txt` (`ALPHEX-ROOTFS-MANIFEST-V1`)
with the archive SHA-256/size, package-list SHA-256/count and per-binary
SHA-256 hashes. It still requires pinned versions and actual kernel-config
verification, and **the rootfs build has not been run on this host**.

## 7. Immediate next actions

1. Provision a build host/container with `debootstrap` (or install it on an
   authorized host), root/network access and a populated Cargo cache/vendor;
   run `sudo ALPHEX_OUT_DIR=/tmp/alphex-out bash scripts/build-alphex-rootfs.sh`
   and record the manifest and result (B1).
2. Add pinned Debian suite/kernel versions and verify the built kernel config
   against `kernel/configs/alphex-x86_64.fragment` (B1).
3. Add an image builder path for a bootable UEFI/BIOS installer/disk image
   with bootloader, recovery and A/B slots (B2) — currently missing.
4. Package and gate the desktop/developer/gaming/security/AI profiles in that
   order (B3–B7), since later profiles depend on a stable bootable base.

## 8. Known packaging and security gaps (not fixed)

- **Duplicate systemd unit:** `packaging/linux/alphex-bloodd.service` is the
  canonical unit installed by `scripts/build-alphex-rootfs.sh`. The file
  `packaging/systemd/alphex-bloodd.service` is a stale duplicate with a
  different `ExecStart`/user/state path and is a known cleanup item; it is
  not used by the rootfs build. Do not treat it as the active unit.
- **Least-privilege caveat:** the rootfs builder creates the `alphex` user
  with `--groups sudo,video,audio` and locks its password, and
  `alphex-server.service` runs as `User=alphex`. Membership in `sudo` means
  the service account can escalate if not restricted by policy; moving the
  service user out of `sudo` and into a dedicated unprivileged account is
  remaining security work, not claimed fixed.
- **bloodd unit runs as root:** `packaging/linux/alphex-bloodd.service` uses
  `User=root`; the rootfs builder disables it by default
  (`systemctl --root ... disable alphex-bloodd || true`), and updates remain
  fail-closed until a real signed release key is configured. Dropping to a
  dedicated user with tighter file permissions remains follow-up work.
- **No bootable image/installer/profiles:** there is no ISO, disk image or
  installer, and optional profiles are not packaged yet (see B2/B3–B7).
