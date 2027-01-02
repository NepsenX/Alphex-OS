# Alphex OS Master Plan — Blood + Rust Native Operating System

**Status:** Architecture and execution plan for **Track A (native Rust kernel prototype, M9 QEMU-verified)**; the project now runs a dual-track strategy under [ADR-0004](adr/0004-dual-track-product-strategy.md) and [ADR-0005](adr/0005-linux-kernel-customization-policy.md).
**Date:** 2026-12-31 (status banner updated 2027-01-02)
**Owner:** NepsenX
**Track scope:** This document describes the long-term **Track A** native-kernel direction. It does not describe the near-term **Track B — Alphex on Linux** product track (Linux kernel + Debian userspace, rootfs/packaging/services), which is scoped separately in [`TRACK-B-LINUX-HIGH-END.md`](TRACK-B-LINUX-HIGH-END.md). The earlier Linux-only direction in `ARCHITECTURE.md`, `kernel/README.md` and `docs/NATIVE-OS-ROADMAP.md` is **not superseded or discarded**; it remains the Track B record.
**Related:** [`SUPER-OS-ROADMAP.md`](SUPER-OS-ROADMAP.md) (honest high-end gap + K10–K20), [`SPRINT-7DAY-A-B.md`](SPRINT-7DAY-A-B.md) (7-session pilot), [`IMPLEMENTATION-STATUS.md`](IMPLEMENTATION-STATUS.md) (verified state).

---

## 1. Mission

Build a complete, own-kernel operating system written in Rust, governed by the
Blood declarative policy language, with:

- a small and fast native kernel,
- a capability-based security model,
- Blood as the system policy and configuration language,
- Rust for kernel, drivers, services, crypto, P2P, tooling and user interface,
- Blood Browser as the native browser product,
- native and compatibility application execution paths,
- AARI as the bounded intelligence and orchestration layer,
- reproducible evidence for every performance, memory, security and compatibility claim.

### Non-negotiable principles

1. **Own boot flow, kernel, ABI, scheduler, IPC, memory management and capability model.**
2. **Blood declares policy; Rust implements mechanism; the kernel enforces authority.**
3. **AI and ML are advisory. Models never receive ambient privilege or bypass policy.**
4. **Fail closed on invalid policy, missing telemetry, bad signatures, unknown peers and unsupported hardware.**
5. **Memory safety first:** Rust throughout, minimal `unsafe`, explicit audits for every `unsafe` block.
6. **Low footprint is a measured target, not a slogan.** Every target requires a named device and benchmark report.
7. **No unsupported superiority claims.** Compare named workloads on named hardware.
8. **No fabricated data, tests, benchmarks, licenses or completed milestones.**
9. **Reuse upstream code only after provenance, license and security review.**
10. **Every autonomous action is bounded, observable, auditable and recoverable.**

---

## 2. Product editions

| Edition | Purpose | Profile |
|---|---|---|
| **Alphex Desktop** | Visual workstation, developer machine, AARI operator console | Software compositor, Blood Browser, app hub, system monitor |
| **Alphex Server** | Headless compute and supercomputer node | No GUI, deterministic services, cluster telemetry, AARI/DSA |

Both editions share the same kernel, Blood policy engine, ABI, crypto, identity,
P2P stack, package model and update system.

---

## 3. Target metrics (provisional until measured)

These are engineering targets. None is achieved until a benchmark report proves it.

| Area | Target | Evidence required |
|---|---|---|
| Minimum profile RAM | <= 128 MiB whole system; kernel ideal <= 16 MiB | cgroup/VM RSS, QEMU hardware profile |
| Persistent image | <= 200 MiB minimum profile | reproducible image size report |
| Boot time | <= 3 s to init on reference QEMU/hardware | timestamped boot log |
| Kernel binary | <= 2 MiB uncompressed initial core | size report + symbols policy |
| Syscall overhead | <= 1.5x best measured baseline on same host | microbenchmark report |
| Context switch | <= 10 us reference target | benchmark against baseline |
| Idle CPU | < 1% on reference node | measured trace |
| Update staging | bounded memory, atomic, verifiable | integration test + logs |
| Compatibility | Linux native; Windows/Android optional; macOS research only | per-app test matrix |
| AARI core runtime | fits inside whole-system budget; separate measured sub-budget | footprint report |

**Rule:** a claim is accepted only with: commit hash, device/VM profile, command,
raw logs, result summary, failure cases and comparison baseline.

---

## 4. System architecture

```text
+--------------------------------------------------------------+
| Applications: native Alphex apps, Blood Browser, CLI,        |
| compatibility runtimes (optional)                             |
+--------------------------------------------------------------+
| System services: alphex-init, service manager, package mgr,   |
| net, fs, update daemon, AARI/DSA/UPUP services                |
+--------------------------------------------------------------+
| Blood policy layer: signed policy -> typed runtime plan       |
| domains: kernel, update, crypto, p2p, ai, apps                |
+--------------------------------------------------------------+
| Syscall ABI + capability IPC + native libraries               |
+--------------------------------------------------------------+
| Alphex kernel: scheduler, VM, IPC, capabilities, audit,       |
| driver framework, filesystem/VFS, network core                |
+--------------------------------------------------------------+
| HAL + drivers: virtio, NVMe/AHCI, serial, framebuffer,        |
| timers, interrupts, network, optional accelerators            |
+--------------------------------------------------------------+
| Boot: UEFI -> signed loader -> measured boot -> kernel        |
+--------------------------------------------------------------+
| Hardware: x86_64 first, aarch64 second                         |
+--------------------------------------------------------------+
```

### Authority graph

```text
Blood policy (signed, declarative)
        |
        v
Kernel policy engine (checks signatures, compiles bounded rules)
        |
        +--> capability grants / quotas / device access / network policy
        |
AARI/UPUP/DSA: observe + estimate + propose only
        |
        v
Kernel: allow / reject / limit / audit
```

---

## 5. Kernel specification (`alphex-kernel`)

### 5.1 Kernel type

Start with a **capability-based hybrid kernel** in Rust:

- small privileged core: memory, scheduling, interrupts, IPC, capabilities, audit;
- in-kernel fast paths where measured performance requires them;
- move non-critical services (filesystem, network, drivers, AARI) to user space;
- keep interfaces explicit so components can be moved between kernel and user space without changing contracts.

This avoids both an unmaintainable microkernel-only first step and a monolithic kernel that cannot isolate drivers.

### 5.2 Boot and firmware

1. UEFI entry; x86_64 first, aarch64 second.
2. Initial boot via a reviewed UEFI/Limine-compatible protocol; own loader later.
3. Kernel and Blood policy bundle are signed; public key is compiled into boot chain.
4. Measured boot event log; signature failure or policy parse failure stops boot with a clear screen.
5. Provide QEMU targets (`qemu-system-x86_64`) before physical hardware.

### 5.3 Memory management

- Physical frame allocator with bitmap/buddy strategy and testable accounting.
- Virtual memory with per-process page tables, kernel/user separation, W^X.
- Demand paging, copy-on-write fork, guard pages, canary stack pages.
- Zero pages before user exposure; no kernel pointer leakage.
- OOM policy: deterministic killer + AARI hints bounded by kernel policy.
- Kernel heap with allocation size classes and fail-closed limits.

### 5.4 Scheduler

- Fair scheduler baseline with per-task budgets; optional real-time class.
- SMP-ready run queues, task migration, affinity masks.
- AARI hints only adjust bounded weights/priorities within Blood policy limits.
- Measurable latency accounting; no unmeasured scheduler promises.
- Task states follow the existing `alphex-kernel-core` contract.

### 5.5 IPC and capabilities

- Capability handles with typed rights: read, write, execute, grant, revoke, map.
- Endpoint/port IPC with message size limits and async notifications.
- Shared memory and channel transfer only through explicit capability derivation.
- All capability operations audited.
- No global privileged service a process can call without a capability.

### 5.6 Syscall ABI

- Stable numbered syscall table, versioned ABI, explicit pointer validation.
- User/kernel copy helpers reject integer overflow, cross-page leaks and invalid ranges.
- Always return structured error codes; no panic across syscall boundary.
- ABI definitions documented in `kernel/abi/`.
- Compatibility layer for Linux ABI is a separate user-space/native subsystem, not the kernel core.

### 5.7 Drivers and HAL

Priority order:

1. serial, VGA/framebuffer, PIT/APIC timers, USB keyboard/mouse (QEMU)
2. virtio-blk / AHCI / NVMe storage
3. virtio-net / e1000 network
4. filesystem drivers
5. optional GPU/accelerator drivers (policy-gated, least privilege)
6. real hardware qualification profiles

Driver interface (ADI: Alphex Driver Interface) is narrow, versioned and
permission-checked. Drivers cannot access arbitrary physical memory.

### 5.8 Kernel security

- Capability-only authority; no ambient root concept for normal services.
- Kernel address space layout randomization; stack guard pages; SMEP/SMAP/NX.
- Syscall filtering and per-service sandbox profiles driven by Blood policy.
- Audit ring buffer for security events, readable only by policy-authorized services.
- Signed kernel modules/services with rollback-safe update slots.
- Kernel self-tests and boot-time integrity checks.

---

## 6. Blood language plan

Blood remains a **declarative, non-Turing-complete policy language**.
No secrets, no arbitrary code, no sockets and no crypto implementation inside Blood.

### 6.1 Policy domains (separate files, one grammar)

| File | Domain | Key directives (proposed) |
|---|---|---|
| `/etc/alphex/system-update.blood` | Updates | existing `blood 1` policy unchanged |
| `/etc/alphex/kernel.blood` | Kernel policy | `kind kernel`, capability grants, memory/CPU quotas, device allowlist, sandbox profiles |
| `/etc/alphex/crypto.blood` | Crypto policy | allowed/hardened suites, required signatures, key rotation, minimum digest |
| `/etc/alphex/network.blood` | P2P/network | listen, bootstrap peers, allowlist, max peers/messages, timeouts |
| `/etc/alphex/ai.blood` | AARI/DSA policy | telemetry providers, model allowlist, resource envelope, action classes, audit retention |

### 6.2 Compatibility rule

- Existing `blood 1` update policy remains valid without changes.
- New domain files use the same line-oriented grammar with a `kind <domain>` marker.
- Unknown directive, invalid value, missing required field or bad signature: reject and fail closed.
- Blood parses public keys and policy only; private keys live in protected keystore.

### 6.3 Future Blood evolution

- Formal grammar document and parser differential tests.
- Schema versioning and migration tooling.
- Signed policy bundles distributed over HTTPS or verified P2P.
- Dry-run compiler output: `blood compile FILE` emits typed plan for review.

---

## 7. Rust workspace plan

```text
kernel/
  alphex-kernel/          # no_std kernel core
  alphex-hal/             # hardware abstraction contracts
  alphex-boot/            # bootloader integration / signed boot
  abi/                    # syscall and capability ABI specs
crates/
  blood-lang/             # parser + validators + typed policy plans
  alphex-crypto/          # Ed25519, X25519, ChaCha20-Poly1305, SHA-256/BLAKE3, HKDF
  alphex-identity/        # node keys, node IDs, trust store, revocation
  alphex-p2p/             # secure transport, Noise/QUIC option, framing, peer manager
  alphex-policy/          # Blood policy -> runtime plan/capabilities/limits
  alphex-kernel-core/     # shared no_std policy/task primitives (existing, evolve)
  alphex-upup/            # observation validation contracts (existing, evolve)
  alphex-linux-adi/       # existing Linux telemetry adapter (compat only)
  alphex-ai/              # AARI/DSA estimator primitives (existing, evolve)
  alphex-fs/              # filesystem formats, journaling/CoW, checksums
  alphex-net/             # network protocols / packet handling
apps/
  alphex-init/            # PID 1 service manager
  alphex-shell/           # core CLI
  alphex-pkg/             # package manager
  blood-cli/              # existing `blood` CLI
  bloodd/                 # update daemon
  alphex-p2pd/            # P2P daemon
  alphex-server/          # existing server (evolve to native)
  alphex-desktop/         # existing preview UI (evolve)
  blood-browser/          # browser host
  alphex-app/             # native app router / compatibility launcher
  aari-core/              # AARI/DSA coordinator service
```

### Dependency policy

Only add a crate after license, maintenance, audit and footprint review.
Prefer pure-Rust, no-unsafe, no-network-build dependencies. Pin versions and
commit `Cargo.lock` for reproducible builds.

---

## 8. Crypto, identity and P2P

### 8.1 Crypto (`alphex-crypto`)

- Ed25519 signatures (compatible with existing Blood manifest model).
- X25519 key exchange; ChaCha20-Poly1305 or XChaCha20-Poly1305 AEAD.
- SHA-256 (existing), optional BLAKE3 after review; HKDF key derivation.
- CSPRNG via OS entropy source; constant-time comparisons; zeroize secrets.
- Domain-separated canonical payloads for update manifests, peer messages and policy bundles.
- No custom cryptographic primitives; use reviewed crates.

### 8.2 Identity (`alphex-identity`)

- Node identity = Ed25519 keypair; public ID encoded as `alphex1...`.
- Private keys stored with `0600` permissions in protected keystore; never in Blood or logs.
- Trust store from Blood policy + local authorized additions.
- Rotation, revocation and audit events.

### 8.3 P2P (`alphex-p2p`)

- Transport abstraction: start lightweight (TCP + Noise mutual handshake) or QUIC/rustls; decide by footprint benchmark.
- Mutual authentication binds peer ID to public key.
- Bounded framing: max frame, max message, max peers, timeouts, rate limits, replay protection.
- Peer discovery: explicit bootstrap peers from Blood policy first; optional mDNS later.
- Use cases: signed update manifest/package distribution, cluster telemetry, AARI node coordination.
- All remote data is untrusted until signature/digest/policy validation passes.

---

## 9. Filesystem, networking and graphics

### 9.1 Filesystem

- Own transactional filesystem target: CoW, checksums, snapshots, atomic updates, rollback.
- Initial milestone uses in-memory ramfs and read-only initramfs.
- Later support FAT32/ext4 read via reviewed drivers or user-space servers for compatibility.
- Host tools for image creation and fsck; no untested write support on real hardware.

### 9.2 Networking

- User-space network service initially; kernel provides packet/TX/RX capability paths.
- Reuse reviewed protocol crates (e.g. smoltcp) after license/safety review; avoid writing TCP/IP from scratch in first phase.
- Firewall and network permissions controlled by Blood policy.

### 9.3 Graphics and desktop

- Software framebuffer + CPU compositor first; optional GPU later.
- Existing Alphex Desktop UI evolves after kernel/ABI stabilize.
- No GPU required for minimum profile.
- Point-to-2D software pipeline from existing proposal remains an optional low-footprint renderer.

---

## 10. Blood Browser plan

Blood Browser is a native Rust browser host. For an own-kernel OS, browser engine is a major project:

| Phase | Approach | Constraint |
|---|---|---|
| B0 | Existing host WebView preview | research only |
| B1 | Evaluate Servo / WebKit port strategy for Alphex ABI | license + build feasibility report |
| B2 | Port minimal HTML/CSS/JS subset with sandboxed renderer process | security review |
| B3 | Tab/profile/download/permission manager | tests |
| B4 | Hardware/kernel sandbox integration | policy-gated capabilities |

No claim of "full browser" until standards tests and security review pass.
Browser renderer processes are sandboxed with least privilege.

---

## 11. Application compatibility strategy

| Format | Approach | Honest status |
|---|---|---|
| Native Alphex | Native ABI + Rust SDK | First-class target |
| Linux ELF | User-space Linux ABI compatibility layer/syscall translation | Planned after native ABI |
| `.deb`/Flatpak/AppImage | Compatibility services built on Linux ABI layer | Depends on ABI layer |
| Windows EXE/MSI | Wine port to Alphex compatibility ABI | Optional, app-dependent |
| Android APK | Waydroid-like container with Binder support | Optional, hardware-dependent |
| macOS APP/DMG | Research/VM only | Not universally supported |

**Rule:** never claim "runs everything". Publish a per-application compatibility matrix.

---

## 12. AARI / UPUP / DSA plan

### 12.1 Layered intelligence

1. **ADI providers:** read-only hardware telemetry interfaces.
2. **UPUP:** validation, timestamps, device attribution, Unknown preservation.
3. **Specialist models:** CPU demand, memory pressure, storage/network, accelerator, thermal/power.
4. **DSA-1:** telemetry quality, freshness, distribution checks, confidence audit.
5. **AARI coordinator:** combines estimates into workload resource view.
6. **DSA-2:** bounded segmentation/placement/checkpoint plans.
7. **Kernel policy gate:** deterministic capability/quota check and enforcement.
8. **Audit + rollback:** every action logged, recoverable.

### 12.2 Model strategy

- Start with deterministic baselines + tiny CPU-only models (KB–low MB) before any large model.
- Quantized inference runtime suitable for constrained profile; measure RSS/latency.
- Training offline on approved, licensed, deduplicated data with grouped temporal splits.
- Separate model cards for each target; no mixing targets.
- 1B+ observation claim requires verified manifest, rights, dedup, checksums and training logs.
- No GPU required for core AARI runtime; optional accelerators are policy-gated.
- Automatic DSA scheduling: AARI proposes, DSA-2 plans, kernel enforces quotas.

### 12.3 Security AI

- Anomaly/risk scoring is advisory; deterministic policy remains authority.
- Model artifacts are signed and loaded under Blood `kind ai` policy.
- Prompt/model input untrusted; sandboxed inference service; no privileged syscalls.
- Automatic debugging/repair requires isolated sandbox, tests, rollback and operator approval for high-impact changes.

---

## 13. Multi-task execution model (parallel workstreams)

Work is split into independent streams that can run concurrently with clear contracts.
Each task must produce code/docs/tests and a status report: DONE / BLOCKED / NOT STARTED.

| Track | Mission | Immediate tasks | Dependencies |
|---|---|---|---|
| T0 Program | Architecture, specs, decisions, risk register | finalize this plan; ADR template; LICENSE/SBOM policy | none |
| T1 Kernel core | no_std primitives, memory, scheduler, capabilities | frame allocator; address types; capability table; task state tests | none |
| T2 Boot/platform | UEFI/Limine, QEMU boot, serial, panic | boot crate; QEMU script; boot-time signature check design | T1 |
| T3 Blood | policy parser/validators, kernel/crypto/p2p/ai domains | grammar spec; new `kind` validators; tests | T0 |
| T4 Crypto/identity | crypto crate, keys, trust store | suite decision; key encoding; envelope signing; tests | T3 |
| T5 P2P | transport, handshake, framing, peer policy | transport decision benchmark; loopback 2-node test | T4 |
| T6 Drivers/FS/net | HAL, virtio, storage, ramfs/CoW fs, network service | virtio specs; ramfs; smoltcp evaluation | T1,T2 |
| T7 Userland/ABI | init, shell, pkg, syscall ABI | ABI draft; minimal init design; ELF loader plan | T1 |
| T8 Blood Browser | engine evaluation, host, sandbox | Servo/WebKit feasibility report; host UI contract | T0 |
| T9 App compat | Linux ABI, Wine, Waydroid, matrix | format matrix; Linux syscall gap analysis | T7 |
| T10 AARI/UPUP/DSA | telemetry, models, coordinator, safety | existing docs audit; baseline model plan; ADI schemas | T0 |
| T11 QA/Release | CI, QEMU tests, fuzz, benchmarks, signed images | CI matrix; benchmark protocol; SBOM | all |

Parallel rules:
- contracts in `docs/` and `kernel/abi/` are frozen before parallel implementation;
- each track owns distinct files/crates; no track edits another track's code without coordination;
- integration points require tests before merge;
- every week produces working, testable artifacts, not only documents.

---

## 14. Milestones and gates

| Milestone | Deliverable | Acceptance gate |
|---|---|---|
| M0 | Master plan + ADR + repo baseline | docs reviewed; existing tests inventoried |
| M1 | Kernel core host-testable crate | unit tests pass; no_std build check |
| M2 | Bootable kernel on QEMU serial | boot log captured; panic path tested |
| M3 | Memory + interrupts + timer | frame allocator + paging tests; timer tick verification |
| M4 | User mode + syscall ABI | ring3 hello syscall; invalid pointer tests |
| M5 | Scheduler + IPC + capabilities | two tasks communicate; capability revocation test |
| M6 | Init + ramfs + shell | boot to interactive shell in QEMU |
| M7 | Storage + network + drivers | read file from virtio disk; ping/TCP loopback |
| M8 | Blood kernel/update policy integration | invalid policy refuses boot/service; valid policy enforced |
| M9 | Crypto + identity + P2P | 2-node authenticated encrypted messaging test |
| M10 | Blood Browser MVP | render local HTML/CSS subset in sandboxed process |
| M11 | App compatibility | native ELF; Linux ABI subset; documented Wine/Waydroid status |
| M12 | AARI/UPUP/DSA integration | live telemetry -> validated plan -> policy-gated action + audit |
| M13 | Desktop edition | graphical session on native OS; software rendering |
| M14 | Release qualification | signed reproducible image; hardware matrix; SBOM; rollback test |

**Rule:** a milestone is not complete because code exists; it is complete only when its acceptance evidence exists.

---

## 15. Quality, security and release process

- `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test`.
- `#![forbid(unsafe_code)]` where feasible; every `unsafe` block documented and reviewed.
- Fuzzing: Blood parser, manifest parser, P2P framing, syscall pointer validation.
- Miri/loom where applicable for concurrency/unsafe.
- QEMU automated boot tests; physical hardware test matrix later.
- Reproducible builds, signed artifacts, SBOM, provenance, license review.
- Secrets never in repo; gitleaks/secret scanning in CI.
- Threat model per component before handling untrusted network/package data.

---

## 16. Risks and mitigations

| Risk | Impact | Mitigation |
|---|---|---|
| Kernel scope too large | project stalls | milestone gates; QEMU-first; reuse reviewed drivers/crates |
| Rust OS ecosystem immaturity | driver/boot gaps | small HAL contracts; upstream-friendly patches; fallback docs |
| App compatibility expectations | false claims | explicit matrix; compatibility layers are optional separate subsystems |
| Browser engine effort underestimated | delayed | phased evaluation; host preview first; no full-browser claims early |
| AARI model/hardware limits | unsafe promises | small CPU models, evidence-first, measured 128 MiB budget |
| Supply-chain/dependency risk | security | pinned deps, cargo audit, license review, minimal deps |
| Limited dev machine resources | slow builds | target-specific builds, avoid parallel heavy jobs, minimal QEMU profiles |
| Data/compute limits for 1B training | blocked research | honest blocker reports; no fabricated data |

---

## 17. Immediate execution queue (historical — completed early-sprint items)

This queue was written on 2026-12-31 for the initial native-kernel work. It is
kept as a historical record; most items have since been acted on (see
[`IMPLEMENTATION-STATUS.md`](IMPLEMENTATION-STATUS.md) for exact verified
state) and current work is tracked in
[`SPRINT-7DAY-A-B.md`](SPRINT-7DAY-A-B.md) and
[`SUPER-OS-ROADMAP.md`](SUPER-OS-ROADMAP.md). Do not read this section as an
open task list.

Original priority order and disposition:

1. **P0 — T0:** approve/refine this master plan; create ADR-0001 (own kernel direction), ADR-0002 (hybrid kernel), ADR-0003 (Blood domains). — **Done:** docs/adr/0001–0003 exist; dual-track ADR-0004/0005 added later.
2. **P0 — T3:** write Blood grammar spec v2 (`kind` domains) and add parser tests for backward compatibility. — **Partially done:** `blood-lang` domain parser implemented/tested offline (`domains.rs` 9 tests); full crate deps uncached and no standalone grammar spec v2 document.
3. **P0 — T1:** create host-testable `alphex-kernel` core crate (frames, address types, capabilities, task states) without external deps. — **Done:** `kernel/alphex-kernel` exists (143 host tests).
4. **P1 — T0:** finalize crypto suite and P2P transport decision with footprint comparison. — **Partially done:** crypto/P2P crates implemented and host-tested; transport decision/benchmark document not finalized.
5. **P1 — T2:** QEMU boot target research and minimal boot crate scaffold. — **Done:** `kernel/alphex-boot` M9 QEMU/GRUB bring-up (see BOOT-TEST.md).
6. **P1 — T11:** CI guardrails and `cargo fmt/clippy/test` baseline once toolchain/deps are available on the build host. — **Open:** `.github/workflows/ci.yml` exists but has not been run here; offline workspace Cargo build remains unverified.
7. **P2 — T10:** convert existing AARI/UPUP research into an implementation contract and threat model. — **Open:** host-tested contracts/estimator exist; threat model not written.
8. **P2 — T8/T9:** write Blood Browser engine feasibility and app compatibility gap analysis. — **Partially done:** browser engine subset/JS interpreter and compatibility planners exist with docs, but no full engine feasibility report.

---

## 18. Honest current status

- This document is the original **Track A** plan and target specification; the
  verified implementation inventory and boot evidence live in
  [`IMPLEMENTATION-STATUS.md`](IMPLEMENTATION-STATUS.md) and
  [`../kernel/alphex-boot/BOOT-TEST.md`](../kernel/alphex-boot/BOOT-TEST.md).
- A native Rust bring-up kernel now exists (`kernel/alphex-boot`, M9): it
  boots in QEMU/GRUB with Multiboot1, links `alphex-abi` and `no_std` model
  crates, runs static ring-3 ELFs, and has a minimal syscall/RAMFS/IPC/
  capability/mmap/wait-timeout subset. It is **not** a usable OS: there is no
  general process creation, persistent storage, network, display/GPU, shell,
  toolchain, Linux binary runtime, or LLM/AGI runtime, and it has not booted
  on physical hardware or under UEFI/KVM/SMP. The host-tested preemptive
  scheduler and process-lifecycle models in `alphex-kernel` are not wired
  into the boot kernel.
- Many other components (Blood parser, crypto, P2P, browser engine subset,
  foreign-execution planners, platform/APIC models) are host-tested models,
  not integrated subsystems.
- **Track B — Alphex on Linux** is the near-term product track alongside
  Track A under [ADR-0004](adr/0004-dual-track-product-strategy.md) and
  [ADR-0005](adr/0005-linux-kernel-customization-policy.md): Linux kernel +
  Debian rootfs + Alphex services. It does not own a kernel, its rootfs build
  is currently blocked on this host (`debootstrap` missing, no Cargo cache),
  and it has no bootable installer/disk image yet. See
  [`TRACK-B-LINUX-HIGH-END.md`](TRACK-B-LINUX-HIGH-END.md),
  [`SPRINT-7DAY-A-B.md`](SPRINT-7DAY-A-B.md),
  [`NATIVE-OS-ROADMAP.md`](NATIVE-OS-ROADMAP.md) (historical Track B
  Linux roadmap) and [`SUPER-OS-ROADMAP.md`](SUPER-OS-ROADMAP.md).
- The high-end capability gap and staged native-kernel program (K10–K20) are
  documented in [`SUPER-OS-ROADMAP.md`](SUPER-OS-ROADMAP.md). The milestone
  table in §14 is historical and is superseded for the native-kernel track by
  that roadmap.
- Nothing in this plan should be reported as complete without the acceptance
  evidence listed above.
