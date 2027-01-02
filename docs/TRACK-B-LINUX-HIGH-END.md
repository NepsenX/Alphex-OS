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

### B1 — Reproducible rootfs artifact

- Extend `scripts/build-alphex-rootfs.sh` to accept pinned versions and emit
  a manifest/SBOM; build from a clean host or container.
- Verify installed kernel config actually contains the fragment options.
- **Gate:** repeatable rootfs tarball with hashes; service files enabled and
  checked; no secrets in image.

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

## 6. Baseline preflight (2027-01-02, this host)

`bash scripts/check-linux-build.sh` was run (non-destructive) on the current
development host (`x86_64`, host kernel `6.18.66+`, 7943 MiB RAM):

- **Blockers:** current user is `uid 1000` (root required); `debootstrap`
  missing; no Cargo registry cache or `vendor/` directory for the workspace
  build.
- **Warnings:** only 424 MiB free disk near the repo (far below what a rootfs
  + toolchain + disk image needs); `/dev/kvm` absent; optional
  `qemu-system-x86_64`/`grub-mkrescue`/`xorriso` not on PATH (the earlier
  QEMU/GRUB binaries were ephemeral in `/tmp` and are gone).
- **Passed:** source inputs, `chroot`/`tar`, direct `rustc 1.101.0`, `cargo`
  command present (not executed to avoid rustup dependency sync), Docker
  binary present, and the kernel fragment lists cgroups/namespaces/seccomp/
  overlayfs.

Therefore Track B rootfs build is **not runnable on this host as-is**. It
needs a build host/container with root, `debootstrap`, network/apt access,
several GiB free disk, and either network-fetched Cargo dependencies or a
populated vendor cache. The script itself did not install packages or modify
host state.

## 7. Immediate next actions

1. Complete B0 preflight on a host with root/network/disk capacity and record
   the result.
2. Add pinned versions and manifest output to the rootfs builder (B1).
3. Add an image builder path for a bootable UEFI/BIOS installer (B2).
4. Run the desktop/developer/gaming/security/AI profile gates in that order,
   since later profiles depend on a stable bootable base.
