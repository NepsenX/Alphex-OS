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

### ENGINE-01 — Streaming parameters are not bounded

Files: `engine/alphex_stream.c`, `engine/alphex_stream.py`

- The C program accepts dimensions, layer counts and tile rows without checking parse errors, zero values, practical maxima or multiplication overflow.
- In C, `tile_rows=0` makes the row loop fail to make progress when `dim > 0`.
- Very large dimensions can cause integer overflow, unreasonable allocations or excessive disk I/O.
- The Python reference does not validate positive values and does not explicitly reject a truncated model read before unpacking it.
- The claimed memory footprint is only demonstrated for selected small parameters. It is not enforced for arbitrary command-line inputs.

**Required fix:** strict argument parsing; positive and maximum bounds; checked multiplication; bounded allocation; short-read detection; explicit error codes; tests for zero, negative, malformed, huge and truncated inputs.

### ENGINE-02 — The current ML governor is a demonstration, not a trained model

File: `engine/alphex_ml_governor.c`

- It initializes hand-written weights and performs 50 epochs over four hard-coded synthetic rows.
- Those four examples do not constitute a representative training/evaluation dataset.
- Training and inference are mixed into `main()`; no versioned offline model export, feature schema, held-out evaluation or model manifest exists.
- It does not validate finite/range-bounded feature inputs.
- The printed action names are illustrative strings; the program does not enforce an OS action.
- The `drop pagecache` suggestion must not become an automatic action. It can cause avoidable I/O and performance regressions.

**Required fix:** separate offline training from target inference; use a versioned generated model; retain deterministic fallback rules; validate inputs; return an advisory decision with confidence/UNKNOWN; let a separate policy gate authorize actions. Do not expose destructive memory or process controls directly to the model.

### ENGINE-03 — Streaming memory target is not enforced

Files: `engine/alphex_stream.c`, `engine/alphex_stream.py`

- The tile buffer is bounded only by the caller's `tile_rows` value.
- The process does not self-enforce a 20 MiB cap or report cgroup `memory.peak`.
- A small tile buffer does not mean the whole process is under the AARI budget; vectors, runtime, libraries and other allocations also count.

**Required fix:** define a documented maximum dimension/tile size; measure peak RSS and cgroup memory; test at the maximum supported input; separate the demo's memory claim from a production inference claim.

## 3. Kernel and build findings

### KERNEL-01 — Config fragments are not pinned or validated against a kernel revision

The repository has seven fragments, but no pinned Linux commit/tag or CI job that merges them against a specific source tree and verifies the resolved options. Kernel configuration symbols change across versions and architectures.

**Required fix:** select a candidate LTS only after hardware review; pin commit/tag; run `olddefconfig`; fail CI for unknown/overridden requested symbols; save the final config and diff; test x86_64 and ARM64 separately.

### KERNEL-02 — Build parallelism is not resource-limited

File: `kernel/scripts/build-alphex-kernel.sh`

The script builds with `-j$(nproc)`. That can use all host cores and is not aligned with a 0.1-CPU target runtime requirement. Kernel compilation belongs on a development/CI host, not inside AARI's constrained runtime.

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
2. The Service Worker concept must not be described as an always-on Linux server. Browser Service Workers are event-driven and may be terminated while idle.
3. VCloud is a browser runtime/workspace component, not a physical server, VPS or conventional virtual machine.
4. Remove the proposed Blackhole SW layer; Co-Model should integrate through native and browser adapters.
5. A browser P2P network needs peer rendezvous/signaling and ICE configuration. “No central application backend” does not remove the connection-bootstrap problem.
6. The 20 MiB / 200 MB / 0.1-CPU / no-GPU limits can apply to AARI's core process, not the whole Linux/Android OS or full browser.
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

- This review inspected the GitHub files listed above but did not compile them, boot a kernel, run on physical hardware, measure RSS/CPU or verify every Kconfig symbol against a selected upstream kernel.
- No model was trained as part of this review.
- No kernel patch was applied.
- Findings must be rechecked after code changes and after the kernel baseline is selected.
