# Alphex OS

> **Direction update:** Active development targets an Alphex-owned Rust kernel
> (`kernel/alphex-boot`, `kernel/alphex-kernel`, syscall contract
> `kernel/abi/syscall.md`) under `docs/ALPHEX-MASTER-PLAN.md` and ADR-0001/0002.
> The Linux-distribution description below documents the earlier legacy
> prototype and is not a statement that the bootable Rust kernel is complete.
> See `docs/IMPLEMENTATION-STATUS.md` for the verified current state and
> [`docs/SUPER-OS-ROADMAP.md`](docs/SUPER-OS-ROADMAP.md) for the honest
> high-end OS gap analysis and long-term staged plan (coding, security lab,
> gaming, daily work, LLM/agent hosting; AGI is not claimed), and
> [`docs/TRACK-B-LINUX-HIGH-END.md`](docs/TRACK-B-LINUX-HIGH-END.md) for the
> Linux-based Track B profile/build plan (reuses Linux; not an own kernel).

**A customized Linux operating system with a Rust-built Alphex experience.**

Alphex uses the Linux kernel as its real kernel. Alphex adds its own Desktop and Server editions, system services, AI advisory layer, UPUP/ADI telemetry path, Blood system language and updater, Blood Browser, application compatibility router, branding and installation profile.

## Exactly two editions

| Edition | Purpose |
|---|---|
| **Alphex Desktop** | A graphical workstation with the Alphex control surface, application hub, system monitor, Blood Update Center and Blood Browser. |
| **Alphex Server** | A headless Linux system for managed workloads, telemetry, AI-assisted operations and server services. |

Both editions share the Linux kernel baseline, ABI, security configuration, Rust service contracts, UPUP/ADI provider interfaces, Blood tooling and package policy.

## System architecture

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

## Included Rust programs

- **alphex-desktop** — Alphex graphical control surface.
- **alphex-server** — headless service with health, status and ADI telemetry endpoints.
- **blood** — preinstalled Blood 1.0.0 policy-language CLI.
- **bloodd** — signed update manifest verifier and package stager.
- **blood-browser** — Rust WebView browser host using the platform web engine.
- **alphex-app** — format-aware app installer/launcher for supported runtimes.

## Application compatibility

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

## Build an Alphex Linux root filesystem

A Debian-based root filesystem builder is provided:

~~~bash
sudo bash scripts/build-alphex-rootfs.sh
~~~

It produces a rootfs archive under out/. It is **not yet an installer ISO or a verified bootable disk image**. A disk-image/UEFI installer and hardware qualification are separate release gates.

## Blood automatic updates

Blood 1.0.0 is installed as the system policy language. bloodd checks HTTPS manifests, requires Ed25519 signatures and SHA-256 validation, and stages downloads. The sample policy intentionally has no release public key and a placeholder source; updates remain fail-closed until NepsenX publishes a signed release manifest and key. Activation also requires verified A/B boot slots and rollback.

## Verification status

| Component | Current state |
|---|---|
| Linux kernel | Uses the host/distribution Linux kernel; no Alphex-owned kernel fork. |
| ADI | Live CPU and memory provider from Linux procfs; GPU and storage remain Unknown. |
| UPUP | Rust telemetry contracts and validation. |
| AI | Rust advisory estimator foundation; no production-trained ASI model claimed. |
| Blood | Versioned policy language, CLI, signature verifier and staging updater. |
| Blood Browser | Linux WebKitGTK host; it is not a new browser engine. |
| App compatibility | Native Linux path plus optional Wine/Waydroid dispatch; macOS is not generally supported. |
| Desktop / Server | Rust user-space programs; they are not themselves the Linux kernel. |
| Full OS image | Rootfs build path only; installer ISO and hardware boot acceptance remain incomplete. |

The 128 MiB RAM and 200 MiB storage figures are not treated as whole-OS requirements or certified measurements.
