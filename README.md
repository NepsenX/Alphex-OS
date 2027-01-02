# Alphex OS

> **Strategic scope — dual-track strategy ([ADR-0004](docs/adr/0004-dual-track-product-strategy.md)):**
> Alphex development has two explicitly labeled tracks that must not be conflated:
>
> - **Track A — Native Rust kernel prototype (M9, QEMU-verified):** `kernel/alphex-boot`,
>   `kernel/alphex-kernel`, native syscall contract `kernel/abi/syscall.md` and the
>   long-term K10–K20 plan in [`docs/SUPER-OS-ROADMAP.md`](docs/SUPER-OS-ROADMAP.md).
>   It booted in QEMU/GRUB (TCG, q35/pc) with serial output only. It is a tiny
>   bring-up prototype, **not** a daily driver: no general process creation,
>   persistent filesystem, network/GPU drivers, UEFI or physical-hardware testing.
> - **Track B — Alphex on Linux (product track):** a customized Linux distribution
>   built on the Linux kernel and Debian userspace, with Alphex Desktop/Server
>   services, Blood tooling, policies and profiles. It reuses the Linux kernel
>   under [ADR-0005](docs/adr/0005-linux-kernel-customization-policy.md) and does
>   **not** claim an Alphex-owned kernel. Its rootfs build is currently **blocked
>   on this host** (`debootstrap` missing, no Cargo cache) and there is **no
>   bootable installer ISO or disk image** yet; see
>   [`docs/TRACK-B-LINUX-HIGH-END.md`](docs/TRACK-B-LINUX-HIGH-END.md).
>
> Verified current state is in [`docs/IMPLEMENTATION-STATUS.md`](docs/IMPLEMENTATION-STATUS.md).
> Sprint plan: [`docs/SPRINT-7DAY-A-B.md`](docs/SPRINT-7DAY-A-B.md).
> High-end OS gap analysis: [`docs/SUPER-OS-ROADMAP.md`](docs/SUPER-OS-ROADMAP.md)
> (coding, security lab, gaming, daily work, LLM/agent hosting; AGI is not claimed).

## Track B — Alphex on Linux (product track)

**A customized Linux operating system with a Rust-built Alphex experience.**

Alphex on Linux uses the Linux kernel as its real kernel. Alphex adds its own Desktop and Server editions, system services, AI advisory layer, UPUP/ADI telemetry path, Blood system language and updater, Blood Browser, application compatibility router, branding and installation profile. This section describes **Track B only**; it is not a statement that Track A's native kernel is complete.

### Track B editions

| Edition | Purpose |
|---|---|
| **Alphex Desktop** | A graphical workstation with the Alphex control surface, application hub, system monitor, Blood Update Center and Blood Browser. |
| **Alphex Server** | A headless Linux system for managed workloads, telemetry, AI-assisted operations and server services. |

Both editions share the Linux kernel baseline, ABI, security configuration, Rust service contracts, UPUP/ADI provider interfaces, Blood tooling and package policy.

### Track B system architecture

~~~text
Hardware
   |
   v
Linux kernel (scheduler, memory, drivers, filesystems, namespaces, cgroups)
   |
   +-- Linux ADI providers (/proc, /sys, approved device interfaces)
   |      |
   |      v
   |    UPUP observation and validation
   |      |
   |      v
   |    Rust AI advisory services (never kernel authority)
   |
   +-- Linux application ABI
   |      +-- Native Linux ELF / .deb / Flatpak / AppImage
   |      +-- Windows EXE/MSI via optional Wine
   |      +-- Android APK via optional Waydroid
   |      +-- macOS APP/DMG: experimental research only; not universal
   |
   +-- Alphex system services
          +-- Blood language + bloodd updater
          +-- Blood Browser
          +-- Alphex App Router
          +-- Desktop or Server edition
          +-- AI / workload coordinator
~~~

AI is deliberately outside the privileged kernel. It can recommend and forecast; the Linux kernel and deterministic service policy enforce permissions, cgroups, namespaces, seccomp, device access and resource limits. UPUP sees only measurements exposed through approved ADI providers. Unknown measurements remain Unknown.

### Included Rust programs

- **alphex-desktop** — Alphex graphical control surface.
- **alphex-server** — headless service with health, status and ADI telemetry endpoints.
- **blood** — preinstalled Blood 1.0.0 policy-language CLI.
- **bloodd** — signed update manifest verifier and package stager.
- **blood-browser** — Rust WebView browser host using the platform web engine.
- **alphex-app** — format-aware app installer/launcher for supported runtimes.

### Application compatibility (Track B)

| Format | Route |
|---|---|
| Linux ELF, .deb, Flatpak, AppImage | Native Linux |
| Windows .exe / .msi | Wine, optional and app-dependent |
| Android .apk | Waydroid, optional and environment-dependent |
| macOS .app / .dmg | No general Linux compatibility promise; Darling remains experimental |

One App Hub can manage formats, but a single installer cannot make different operating-system APIs universally compatible. The App Router checks the required runtime and fails clearly when it is missing.

## Build the Rust workspace

On Debian/Ubuntu:

~~~bash
sudo apt-get update
sudo apt-get install -y build-essential pkg-config libgtk-3-dev libwebkit2gtk-4.1-dev \
  libxkbcommon-dev libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev libgl1-mesa-dev
~~~

Then:

~~~bash
cargo fmt --all -- --check
cargo test --workspace --all-targets
cargo build --workspace --release
~~~

Run the components:

~~~bash
cargo run -p alphex-desktop
cargo run -p alphex-server -- --serve 127.0.0.1:7100
cargo run -p blood-cli -- --version
cargo run -p blood-cli -- check config/system-update.blood
cargo run -p blood-browser -- --url https://www.example.com
cargo run -p alphex-app -- --self-test
~~~

## Build an Alphex Linux root filesystem (Track B)

A Debian-based root filesystem builder is provided. It requires root (`debootstrap`/`chroot`), network access and a populated Cargo cache or vendor directory. On a host whose repo filesystem is tight, point `ALPHEX_OUT_DIR` at a scratch filesystem such as `/tmp`:

~~~bash
sudo ALPHEX_OUT_DIR=/tmp/alphex-out bash scripts/build-alphex-rootfs.sh
~~~

The builder honours `ALPHEX_OUT_DIR` and `ALPHEX_MIN_FREE_MIB`, and writes a manifest next to the archive (`alphex-<arch>-rootfs.manifest.txt`) recording the archive hash/size, package list hash/count and SHA-256 hashes of the installed Alphex binaries. Pinning exact suite/kernel versions and verifying the kernel config against the built kernel remain open (see [`docs/TRACK-B-LINUX-HIGH-END.md`](docs/TRACK-B-LINUX-HIGH-END.md)).

The output is **not yet an installer ISO or a verified bootable disk image**, and optional profiles (developer, gaming, security lab, AI/LLM) are not packaged yet. A disk-image/UEFI installer, profile packaging and hardware qualification are separate release gates. On the current development host the preflight reports `blockers=2` (`debootstrap` missing, no Cargo cache/vendor), so the rootfs build has not been run here.

## Track A — native Rust kernel prototype

`kernel/alphex-kernel` contains host-tested `no_std` kernel-core primitives (143 tests, including preemptive-scheduler and process-lifecycle models that are **not** wired into the boot kernel). `kernel/alphex-boot` is the M9 Multiboot1/QEMU bring-up image (serial-only, fixed three tasks, volatile RAMFS, no network/storage/GPU drivers, no UEFI or physical-hardware testing). See [`kernel/alphex-kernel/README.md`](kernel/alphex-kernel/README.md), [`kernel/alphex-boot/BOOT-TEST.md`](kernel/alphex-boot/BOOT-TEST.md) and [`docs/IMPLEMENTATION-STATUS.md`](docs/IMPLEMENTATION-STATUS.md). It is a prototype, not a usable operating system.

## Blood automatic updates

Blood 1.0.0 is installed as the system policy language. bloodd checks HTTPS manifests, requires Ed25519 signatures and SHA-256 validation, and stages downloads. The sample policy intentionally has no release public key and a placeholder source; updates remain fail-closed until NepsenX publishes a signed release manifest and key. Activation also requires verified A/B boot slots and rollback.

## Verification status

| Component | Track | Current state |
|---|---|---|
| Native kernel core (`alphex-kernel`) | A | `rustc --test -D warnings` → 143 tests passed; preemptive scheduler (5 tests) and process lifecycle (9 tests) are host-tested models only, not wired into the boot kernel. |
| Native boot kernel (M9) | A | QEMU/TCG via GRUB2 Multiboot1 (`q35`/`pc`), serial console only; tiny prototype, not a daily driver, no UEFI/physical hardware/network/storage/GPU. |
| Host Linux kernel | B | Uses the distribution-supplied Linux kernel (Track B does not own or fork a kernel; Track A is the separate native kernel prototype). Kernel config fragment is intent only and has not been verified against a built kernel. |
| ADI | B | Live CPU and memory provider from Linux procfs; GPU and storage remain Unknown. |
| UPUP | shared | Rust telemetry contracts and validation. |
| AI | shared | Rust advisory estimator foundation; no production-trained ASI model claimed. |
| Blood | shared | Versioned policy language, CLI, signature verifier and staging updater. |
| Blood Browser | B | Linux WebKitGTK host; it is not a new browser engine. |
| App compatibility | B | Native Linux path plus optional Wine/Waydroid dispatch; macOS is not generally supported. |
| Desktop / Server | B | Rust user-space programs; they are not themselves the Linux kernel. |
| Full OS image | B | Rootfs builder + manifest support only; rootfs build blocked on this host (`debootstrap` missing, no Cargo cache), not run. No installer ISO, bootable disk image, profile packaging or hardware boot acceptance. |

The 128 MiB RAM and 200 MiB storage figures are not treated as whole-OS requirements or certified measurements.
