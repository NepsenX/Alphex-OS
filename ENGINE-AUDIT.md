# Alphex-OS Repository Audit — Initial Findings

**Audit date:** 2026-12-29  
**Branch:** `design/alphex-multiplatform-aari`  
**Scope:** Files present in the repository at the time of review. This is a source review, not a boot test or hardware benchmark.

## 1. Repository state observed

The repository currently contains:

- `README.md` — describes a lightweight desktop-focused Linux OS concept.
- `kernel/README.md`, seven kernel config fragments and `kernel/scripts/build-alphex-kernel.sh`.
- `engine/alphex_ml_governor.c` — a small C logistic-regression demonstration.
- `engine/alphex_stream.c` and `engine/alphex_stream.py` — disk-backed tiled matrix streaming demonstrations.
- `.github/workflows/ci.yml` — compiles/runs the C and Python demonstrations and performs a kernel-script dry run.
- `AARI-5H-AGENT-BRIEF.md` — earlier research brief, superseded by the rewritten brief in this branch.

There is no bootable ISO, Linux source tree, root filesystem, bootloader configuration, installer, device tree, desktop image, Android port or Service Worker implementation in the repository at this audit point. The project is at prototype/specification stage, not a functioning multi-platform OS yet.

## 2. High-priority findings

### ENGINE-01 — Streaming argument bounds added; runtime measurements pending

Files: `engine/alphex_stream.c`, `engine/alphex_stream.py`

**Branch change made:** both demonstrations now reject zero/negative/malformed/out-of-range values, enforce maximum dimensions/layers/tile rows and cap the generated file at 256 MiB. The C implementation uses a unique temporary file; the Python implementation checks short reads before unpacking.

**Still required:** run the updated CI workflow, add direct truncated-file unit tests, and measure process/cgroup memory under the largest supported parameters. The 20 MiB AARI target is not proven by these input bounds.

### ENGINE-02 — Governor clearly labelled as synthetic and advisory; real model still absent

File: `engine/alphex_ml_governor.c`

**Branch change made:** output now identifies the program as a synthetic smoke test, calls the result an uncalibrated score rather than a probability, validates normalized finite features and prints recommendations only. Direct action-like labels such as dropping page cache have been removed. The OS policy gate is stated as the authority.

**Still required:** create an offline training/export pipeline, feature schema, real labelled dataset, held-out evaluation, model manifest, C-export equivalence test and target-device footprint report. No real AARI model has been trained in this change.

### ENGINE-03 — Demo allocations bounded; AARI runtime budget not enforced

Files: `engine/alphex_stream.c`, `engine/alphex_stream.py`

**Branch change made:** fixed maximum dimensions and tile rows bound the demo's own allocations and generated file.

**Still required:** the demonstration does not enforce a 20 MiB process/cgroup limit, and its measurement is not a production AARI benchmark. Measure cgroup `memory.peak`, CPU usage and latency on a target-like environment. A small tile buffer alone does not prove the whole process fits the AARI budget.

## 3. Kernel and build findings

### KERNEL-01 — Config fragments are not pinned or validated against a kernel revision

The repository has seven fragments, but no pinned Linux commit/tag or CI job that merges them against a specific source tree and verifies the resolved options. Kernel configuration symbols change across versions and architectures.

**Required fix:** select a candidate LTS only after hardware review; pin commit/tag; run `olddefconfig`; fail CI for unknown/overridden requested symbols; save the final config and diff; test x86_64 and ARM64 separately.

### KERNEL-02 — Build parallelism is not resource-limited

File: `kernel/scripts/build-alphex-kernel.sh`

The script builds with `-j$(nproc)`, which may use all cores on the build host. Kernel compilation belongs on a development/CI host, not inside AARI's resident runtime. The 0.1 CPU figure is AARI's minimum starting allocation, not its maximum; AARI may scale up to the host's permitted CPU capacity.

**Required fix:** add an explicit `--jobs N` argument with a conservative default, validate it, log host/compiler/source versions and keep the AARI runtime budget separate from build-host resources.

### KERNEL-03 — The kernel documentation is inconsistent

- The README describes six core fragments while the repository contains seven, including `07-kspp-hardening.config`.
- A proposed “Part 6 — Smart Foreground Boost” conflicts with the existing driver part.
- The proposed BORE scheduler work is experimental and is not the same thing as the existing hardening fragment.
- Several aggressive memory/hardening options need per-device benchmarking; enabling every option is not automatically faster or smaller.

**Required fix:** align part numbers, label experimental features as opt-in and benchmark profile combinations on real devices.

### KERNEL-04 — Build output is not a release pipeline yet

The build script is a reference blueprint. It does not yet define signed release artifacts, a root filesystem, bootloader/installer, image verification, update strategy or known-good recovery image.

**Required fix:** implement those only after the first target and base distribution are selected.

## 4. Architecture gaps

1. The README is desktop-focused and does not describe Mobile or the browser-hosted peer runtime.
2. Alphex Server OS is intended to run inside the browser Service Worker. It is not created by P2P. The SW is event-driven and may be terminated while idle, so the runtime needs persistent state and restart recovery.
3. VCloud is a browser runtime/workspace component, not a physical server, VPS or conventional virtual machine.
4. Remove the proposed Blackhole SW layer; Co-Model should integrate through native and browser adapters.
5. P2P is a separate optional networking feature, not the mechanism that creates Alphex Server OS. If P2P/WebRTC is used, peer rendezvous/signaling and ICE configuration still need a design.
6. The 20 MiB / 200 MB / no-GPU limits apply to AARI's core process/package. CPU allocation starts at a minimum of 0.1 CPU and may scale up to the maximum CPU capacity permitted by the host/device; 0.1 CPU is not a maximum cap. These limits do not apply to the whole Linux/Android OS or full browser.
7. Code repair requires isolated execution, tests, approvals for high-impact changes and a working rollback path.

## 5. Proposed order of engineering work

| Priority | Work | Why first |
|---|---|---|
| P0 | Fix and test command-line bounds in both streaming demos | Prevent hangs, excessive allocations and invalid input |
| P0 | Make the ML governor inference-only and advisory | Remove misleading synthetic “training” and unsafe action labels |
| P0 | Pin a kernel source revision and validate config fragments | Make kernel builds reproducible |
| P1 | Add CI tests for edge cases, memory and CPU measurement | Turn claims into evidence |
| P1 | Choose first native target and rootfs strategy | A real OS needs a defined boot target |
| P1 | Implement AARI policy gate, DSA and audit log | The model must not own privileges |
| P2 | Build repair sandbox and rollback workflow | Safe automatic remediation |
| P2 | Build browser peer adapter with restart-safe state | Validate the P2P/browser product idea |
| P3 | Android integration after desktop contracts stabilize | Avoid multiplying platform-specific unknowns too early |

## 6. Review limitations

- The updated C/Python demos and CI workflow have been changed on this branch, but CI has not yet been confirmed successful at the time this audit was written.
- This review has not booted a kernel, run on physical hardware, measured the AARI target RSS/CPU or verified every Kconfig symbol against a selected upstream kernel.
- No real model was trained as part of this review; the governor remains a synthetic smoke demonstration.
- No Linux kernel patch or device installation was performed.
- Recheck all findings after CI and hardware validation.
