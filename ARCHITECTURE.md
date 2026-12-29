# Alphex OS — Unified Architecture

**Status:** Proposed architecture / engineering specification  
**Scope:** Desktop Linux, Mobile integration, and a browser-hosted peer runtime  
**Principle:** One portable intelligence core; platform-specific operating-system and runtime adapters.

---

## 1. Product definition

Alphex OS is a family of compatible runtimes, not one identical boot image that can be installed unchanged on every device.

The shared layer contains:

- **AARI** — Alphex Adaptive Resource Intelligence: resource governor, workload planner, diagnostics coordinator, security-policy assistant and health monitor.
- **Co-Model** — the local/distributed model and data-processing runtime. It integrates directly with the native OS on supported devices and through a browser-compatible adapter in the web runtime.
- **2DSA (Dual DSA)** — two distinct but coordinated engines controlled by AARI's ML intelligence:
  - **DSA-1 — Data Science & Algorithms:** prepares and validates telemetry, performs statistical analysis and feature engineering, discovers workload patterns, chooses and evaluates compact algorithms/models, and produces evidence-backed resource estimates.
  - **DSA-2 — Dynamic Segmentation Algorithm:** consumes DSA-1/AARI predictions to partition workloads into bounded segments, order and schedule those segments, enforce memory-aware chunk limits, checkpoint verified results and resume safely.
- **Oracus integration** — the user-facing agent/application layer. Oracus is a workload managed by the platform; it is not the Linux kernel.
- **Portable contracts** — versioned telemetry, task, storage, model and policy interfaces implemented by platform adapters.

The same core logic can be reused, but the executable, permissions, persistence, networking and hardware integration differ by platform.

## 2. Three target environments

### 2.1 Alphex Desktop OS — native Linux

This is the first real bootable Alphex OS target.

```mermaid
flowchart TB
  HW[PC / laptop / supported ARM device] --> K[Linux kernel + drivers]
  K --> U[Minimal Linux user space]
  U --> S[Init, cgroups v2, storage, networking]
  S --> D[Lightweight desktop / window manager]
  S --> A[AARI service]
  S --> C[Co-Model native runtime]
  D --> O[Oracus application]
  A --> O
  A --> C
  D --> V[VCloud browser workspace]
  V --> SW[Service Worker adapter]
```

Recommended development sequence:

1. Build a bootable x86_64 prototype first.
2. Reuse the same portable AARI/Co-Model contracts on ARM64 after the x86_64 test baseline is stable.
3. Start with a maintained Linux distribution and a minimal user space so driver and package compatibility are available.
4. Only move to a fully custom Buildroot/Yocto image when the required package set and update strategy are understood.

**Base-system options to evaluate:**

- **Debian/Ubuntu minimal:** pragmatic first desktop prototype with a broad application and driver ecosystem. Ubuntu Server/Desktop are distributions built on the Linux kernel; they are not kernels.
- **Buildroot:** suitable for a deliberately small, appliance-style image. It can generate a toolchain, root filesystem, kernel image and bootloader for supported targets. It is a strong candidate for a later minimal Alphex image, but a full desktop/browser experience needs careful package and update planning.
- **Yocto/OpenEmbedded:** evaluate if Alphex needs a long-lived, reproducible product build with multiple board profiles and controlled layers. Its flexibility adds build-system complexity.

Do not combine several base distributions into one release. Choose one baseline, pin it, publish the exact source revision and test it on real target hardware.

### 2.2 Alphex Mobile — shared core, mobile-specific host

Android is already a Linux-based software stack, but it is not simply a desktop Linux distribution with a small screen. Android includes its own userspace, runtime, framework and hardware abstraction layer.

**Initial mobile strategy:**

- Ship an Alphex mobile application / launcher / node integration on supported Android versions.
- Reuse portable AARI policies, DSA logic, Co-Model interfaces and model formats where the platform permits.
- Use Android-approved APIs and permission boundaries for background work, storage, networking and device management.
- Do not promise that one generic Alphex kernel image can boot on all Android phones. Kernel, bootloader, device tree, drivers, verified boot and vendor interfaces are device-specific.
- Treat a native mobile-Linux port as a separate hardware-supported track, not as the first mobile milestone.

### 2.3 Alphex Server OS — OS runtime hosted inside Service Worker

The intended implementation is explicit: **Alphex Server OS runs inside the browser's Service Worker (SW) execution environment.** This is the hosting/runtime layer for the Alphex Server OS logic. It is not an OS that is created by P2P, and P2P is not the mechanism that builds or constitutes this Server OS.

P2P is a separate networking capability. It may allow multiple online Alphex instances to exchange messages or data, including instances that run Alphex Server OS, but it is not the Server OS itself.

The browser platform still imposes important technical boundaries: a Service Worker is event-driven, controls requests for its origin, and may be stopped while idle and started again for a later event. It is not a conventional always-on Linux daemon, cannot simply bind arbitrary server ports, and cannot promise 24/7 execution. Persist state in IndexedDB/Cache or other supported durable browser storage, and make every task restart-safe.

```mermaid
flowchart TB
  WEB[Alphex web application / secure origin] --> SW[Alphex Server OS hosted inside Service Worker]
  SW --> P[Persistent browser storage: IndexedDB / Cache / supported file storage]
  SW --> W[Short-lived workers / WebAssembly tasks]
  W --> A[AARI browser adapter]
  W --> C[Co-Model browser adapter]
  A --> D[DSA: bounded browser jobs]
  SW -. separate optional network feature .-> P2P[P2P networking adapter]
  P2P <--> PEERS[Other online Alphex instances]
  P2P --> BOOT[Peer rendezvous / signaling / ICE configuration]
```

Rules:

- The Server OS executes within the SW environment; it is not created by peer-to-peer networking.
- Treat P2P as a separate optional communications subsystem. It can connect independent Server OS/browser nodes, but it does not supply their operating-system runtime.
- A P2P/WebRTC implementation still needs a peer rendezvous/signaling and ICE configuration design. The exact mechanism is an open implementation decision.
- A domain name is an origin/discovery/configuration point; it does not automatically reveal every user's IP address or connect every browser to every other browser.
- The SW may be terminated while idle. The Server OS runtime must persist task state and recover after restart. It cannot promise 24/7 execution or unrestricted socket/port access.
- Use Web Workers or WebAssembly for suitable bounded compute. Keep SW event handlers short and restart-safe.
- Keep user consent, quotas, per-peer authentication, rate limits, integrity checks and abuse reporting in the P2P protocol.
- This browser-hosted Server OS remains distinct from a future native headless Linux server image.

## 3. VCloud and Co-Model corrections

### VCloud

VCloud is a **browser Service Worker-based workspace/runtime component**. It is not a VPS, physical server, remote virtual machine or an independent backend server.

It may coordinate cached resources, isolated browser tasks and supported WebAssembly workloads. It cannot directly boot a conventional Linux kernel inside a Service Worker. A future Linux-in-browser experiment would require a separate, explicitly scoped WebAssembly/emulation project and would have substantial performance and compatibility constraints.

### Co-Model

Remove the proposed **Blackhole SW** layer from the architecture. It is not a required component.

Co-Model should integrate:

- directly as a native service/runtime on Alphex Desktop OS;
- through a platform adapter on Android;
- through a browser-compatible worker/WebAssembly adapter in the Alphex peer runtime.

One logical API does not mean one binary runs identically in all three environments. Each adapter must respect its platform's lifecycle and security model.

## 4. AARI — system intelligence and control plane

AARI is the coordination layer that observes workload health, estimates resource cost, plans bounded execution, diagnoses failures and proposes safe remediation.

AARI may be the **intelligence head** of Alphex, but it must not become an unrestricted kernel authority. The kernel, operating-system permissions and deterministic policy gate remain the final enforcement boundary.

### AARI components

| Component | Responsibility | Required fallback |
|---|---|---|
| Telemetry collector | Read approved CPU, memory, PSI, I/O, process and task metrics | Missing/stale input becomes UNKNOWN |
| Feature processor | Validate, normalize, timestamp and version telemetry | Reject malformed/out-of-range data |
| Compact ML inference | Predict pressure, task cost and likely failure category | Deterministic rules |
| DSA planner | Split tasks, estimate budget, checkpoint and resume | Sequential bounded execution |
| Debugger coordinator | Read diagnostics, reproduce in isolation, propose minimal fixes, run tests | Report only; no patch |
| Code/security filter | Block or quarantine clearly disallowed behaviour and classify uncertainty | Deny execution of untrusted items |
| Policy gate | Enforce permission and approval levels | Default deny for high-impact operations |
| Health/rollback manager | Detect regressions, stop automation and restore known-good state | Safe mode |
| Audit log | Record evidence, model version, decisions, approvals and results | Bounded local log + optional export |

### AARI action levels

1. **OBSERVE** — collect only approved telemetry and logs.
2. **RECOMMEND** — return a diagnosis and a proposed action.
3. **TEST** — reproduce or test in an isolated workspace.
4. **APPLY-LOW-RISK** — apply an allowlisted, reversible change in a disposable worktree after tests pass.
5. **ADMIN-APPROVAL** — required for kernel, bootloader, filesystem, network, permission, identity, security-policy or system-service changes.

A model prediction must never bypass the policy gate.

## 5. AARI Debugger and repair workflow

AARI should reduce avoidable regressions, not promise that bugs can never occur.

```mermaid
flowchart TD
  E[Compiler / test / runtime error] --> S[Capture minimal sanitized evidence]
  S --> C[Classify severity and component]
  C --> R[Reproduce in isolated worktree]
  R --> G[Find likely cause + confidence]
  G --> P[Prepare smallest candidate patch]
  P --> T[Formatter + compiler + static checks + unit/regression tests]
  T --> Q{All required checks pass?}
  Q -->|No| X[Discard patch / rollback / report]
  Q -->|Yes, low impact| A[Apply in isolated branch]
  Q -->|High impact| H[Require administrator review]
  A --> M[Monitor for regression]
  H --> M
  M -->|Regression| X
  M -->|No regression in test window| F[Record evidence and checkpoint]
```

- Prefer compiler diagnostics, static analysis, type checks, reproducible tests and small rule-based repairs before ML-generated changes.
- Keep a clean baseline and change one small area at a time.
- Never test untrusted patches against the live OS.
- Do not modify the running kernel, bootloader or security boundary automatically.
- A test pass is evidence, not proof that no regression exists.
- AARI's tiny resident process may orchestrate repair. Compilers, language servers, test runners and code-generation models are separate helper workloads and need their own resource limits. They cannot be assumed to fit inside AARI's 20 MiB budget.

## 6. Security and code filter

The filter is a defensive policy component. Its goal is to prevent disallowed or unauthorized code from being generated, executed or integrated into Alphex.

- Detect behaviour and context, not only filenames or keywords.
- Deny or quarantine clearly malicious/destructive actions, credential theft, unauthorized persistence, unauthorized access and attempts to bypass system permissions.
- Do not automatically delete files or silently remove legitimate diagnostic, development or administration components.
- Keep an allowlist tied to signed packages, explicit user/admin intent and verified provenance.
- Treat an uncertain classification as **UNKNOWN** and block execution until reviewed.
- Record the reason and evidence; provide a restore path for quarantined items.
- Never give an ML model permission to rewrite its own security policy.

## 7. DSA — Dynamic Segmentation Algorithm

DSA is a deterministic workload planner, assisted by ML cost estimates.

**Task lifecycle:**

`QUEUED → VALIDATE → ESTIMATE → SPLIT → RUN_ONE_SEGMENT → VERIFY → CHECKPOINT → NEXT_SEGMENT → COMPLETE`

On failure:

`RUN_ONE_SEGMENT → STOP → PRESERVE_CHECKPOINT → RETRY_WITH_LIMIT / ROLLBACK / REPORT`

Requirements:

- Split work by dependencies and memory/time cost, not by arbitrary equal byte counts alone.
- Run one segment at a time by default.
- Bound input, output, queue, retry count, temporary files and execution time.
- Persist a checkpoint only after output validation.
- Never mark a partially written output complete.
- Stop when a budget is exceeded or repeated verification fails.
- Parallelize only when dependency analysis and the active platform budget permit it.
- Let ML estimate cost; deterministic limits enforce the actual budget.

## 8. Runtime budget — what 20 MB means

The requested limits are realistic only as a **per-process AARI-core budget**, not as the budget for the whole operating system.

| Resource | AARI core target | Interpretation |
|---|---:|---|
| Resident memory | ≤ 20 MiB peak RSS | AARI's own resident process, measured under load |
| Local package/state | ≤ 200 MB | Binary, model, configuration, bounded cache and logs |
| CPU | Minimum 0.1 CPU; elastic maximum up to available host CPU | 0.1 CPU is the minimum starting allocation, not a cap. AARI/DSA may scale to the maximum CPU capacity the host/device policy makes available. |
| GPU | None | CPU-only inference |

Important:

- A Linux kernel, init system, device drivers, desktop, Android framework or full browser cannot fit inside 20 MiB. The full OS has a separate device-level hardware budget.
- The CPU range is **minimum 0.1 CPU to the maximum CPU capacity made available by the host/device policy**. The 0.1 figure is not the upper quota. AARI may use more CPU when permitted; no GPU is required.
- Child tools such as compilers and tests are separate workloads. DSA must start them sequentially and apply explicit per-tool limits.
- Measure AARI with cgroup v2 `memory.peak`, `cpu.stat`, elapsed time and process-level RSS. Report the exact CPU allocation/usage, workload and test duration.
- The 200 MB local cap does not include remote provider quotas. Remote storage is finite, rate-limited and subject to provider availability, terms and retention rules.

## 9. Storage and peer-network model

Treat BasePic, ImgBasket and TempFile.org as optional provider adapters, not infinite storage guarantees.

Every remote object reference should have a manifest containing:

- object ID and provider;
- URL or provider key;
- size and MIME type;
- SHA-256 checksum;
- creation/retrieval time;
- retention/expiry class;
- encryption and access policy;
- source and license where applicable.

Keep essential metadata and recovery instructions locally. Never store credentials, private keys or unredacted private user data in public object storage. Use provider quotas, bounded retries, exponential backoff, checksum verification and a safe fallback when a provider is unavailable.

## 10. Linux kernel and build strategy

The existing `kernel/configs/` fragments are **candidates**, not yet a validated production kernel.

- Pin one exact upstream LTS revision after testing the required hardware.
- Maintain separate x86_64 and ARM64 configurations.
- Validate every Kconfig symbol against that exact source tree; save the resolved `.config` and config diff.
- Benchmark memory features individually and in combinations. Do not enable zram, zswap, THP, KSM or experimental scheduler changes just because they are available.
- Maintain a security-update and upstream-backport process.
- Build on CI/development machines. Never use the target device's AARI 0.1-CPU quota as the kernel build budget.
- The current build script's `nproc` parallelism must become an explicit configurable build limit before it is used on constrained build hosts.
- Produce signed, reproducible artifacts and a known-good rollback image before device installation.

Useful upstream references:

- Linux kernel releases and long-term support: https://www.kernel.org/category/releases.html
- Linux kernel documentation: https://docs.kernel.org/
- Buildroot: https://buildroot.org/ and https://github.com/buildroot/buildroot
- Yocto Project: https://www.yoctoproject.org/ and https://docs.yoctoproject.org/
- Android platform architecture: https://developer.android.com/guide/platform
- Service Worker lifecycle: https://developer.mozilla.org/en-US/docs/Web/API/ServiceWorkerGlobalScope
- WebRTC peer connections and signaling: https://webrtc.org/getting-started/peer-connections
- emlearn: https://github.com/emlearn/emlearn

## 11. Recommended model strategy

Do not try to fit a general-purpose language model into 20 MiB.

First models should be narrow and measurable:

1. **Pressure classifier:** small decision tree or linear model using validated telemetry.
2. **Short-horizon predictor:** EWMA / simple regression first; replace only with measured improvement.
3. **Task-cost estimator:** small regression/tree model based on past task class and input size.
4. **Diagnostic triage:** deterministic error-code/rule mapping plus a compact prioritization model.
5. **Security filter:** allowlists, signatures, deterministic rules and provenance first; ML may rank uncertain events but must not make privilege decisions.

Train offline, validate on held-out machines/time periods, export a compact C model and measure the actual generated binary, RSS, CPU time and latency. emlearn is a candidate because it can convert supported scikit-learn/Keras models to C99 inference code; its published minimums are not a guarantee for an Alphex model. Measure the actual artifact.

Complex code repair should use compilers, static analyzers, tests, safe templates and (when available) a separately budgeted Co-Model/Oracus worker. The small model can triage and route; it cannot be assumed to generate reliable complex patches by itself.

## 12. Implementation roadmap

| Stage | Deliverable | Exit condition |
|---|---|---|
| 0. Architecture lock | This document, hardware matrix, threat model, budget definitions | All platform boundaries and limits approved |
| 1. Native desktop prototype | Bootable x86_64 minimal Linux image, Oracus launch, AARI service | Reproducible boot and measured idle/load profile |
| 2. AARI core | Telemetry, policy gate, DSA, audit log, safe mode | Unit tests and 20 MiB/0.1-CPU target demonstrated |
| 3. Co-Model integration | Native adapter + versioned model manifest | Deterministic compatibility and resource tests |
| 4. Repair sandbox | Reproduce, patch, test, review and rollback | No direct live-system patching; rollback tests pass |
| 5. Browser peer runtime | Service Worker + WebAssembly/Web Worker + restart-safe storage | Survives SW restart; online P2P tests and clear quota behavior |
| 6. Mobile integration | Android app/node using portable contracts | Supported-device/API matrix and permission tests |
| 7. Hardening and release | Signed images, update process, recovery image, hardware matrix | External review, reproducible build and rollback verified |

## 13. Decisions that must remain open until evidence exists

- Exact Linux LTS tag and supported CPU architectures.
- Debian/Ubuntu minimal versus Buildroot versus Yocto for the native image.
- Desktop shell/window manager and graphics stack.
- Android integration scope and first supported phones.
- Browser peer discovery/signaling design and provider dependencies.
- Co-Model model format and supported model families.
- Exact AARI memory accounting boundary and helper-process budgets.
- Remote storage provider quotas, retention and legal terms.

**Engineering rule:** Alphex should be ambitious in capability and conservative in authority. AARI predicts and coordinates; DSA bounds work; the OS enforces permissions; tests provide evidence; rollback protects the system.
