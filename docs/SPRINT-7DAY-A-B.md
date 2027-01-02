# 7-session A+B pilot sprint (honest scope)

**Status:** planning document, 2027-01-02. This is not a claim that a
high-end OS can be built in one week.

## Reality check

The user's target is an operating system that is genuinely strong for coding,
authorized security work, gaming, daily work, local LLM inference and agent
hosting. A high-end OS at that level is a multi-year, multi-engineer program
with physical hardware and external security review — not a 7-hour sprint.
One week with about one hour (or slightly more) per day can produce a focused
pilot sprint: a secure baseline, two-track ADR, several verified increments
and a clear backlog. It cannot produce a daily-driver OS, GPU/gaming stack,
LLM runtime, or AGI platform.

Track A = native Alphex Rust kernel. Track B = Alphex Linux-based product.
See `docs/adr/0004-dual-track-product-strategy.md`.

## Sprint goal (what "done" means after 7 sessions)

By the end of the 7 sessions, the repository should have:

1. A clean, credential-free Git remote and reproducible baseline commands.
2. An accepted dual-track ADR and an honest capability/limitations matrix.
3. At least two verifiable native-kernel code increments (scheduler and/or
   process lifecycle) with tests, or an explicit blocker report if the
   increment cannot be completed safely.
4. Track B preflight/build evidence that is actually runnable in this
   environment (or a clear list of missing prerequisites such as root,
   `debootstrap`, network and full Cargo dependency availability).
5. Updated docs and local commits, with no false "super OS" claim and no
   push until the exposed token is revoked/rotated and authorization is given.

Not in scope for the 7 sessions: complete OS, persistent filesystem, network
stack, GUI/GPU/gaming, LLM runtime/AGI, physical-hardware qualification,
external security audit, universal app compatibility.

## Session plan (60–120 minutes each)

### Session 1 — Safety, decisions, baseline (mostly complete)

- Sanitize Git remote URL (remove embedded token; never print it).
- Add ADR-0004 (A+B dual track) and this sprint plan.
- Add/execute a dependency-free kernel baseline verification script.
- Record exact baseline: test count, boot-check tests, image checks.
- **Deliverable:** clean remote, docs, baseline log.
- **Done when:** `scripts/verify-kernel-baseline.sh` passes and git working
  tree is clean after commit.
- **Blocker to report:** token must be revoked/rotated by the user; push
  remains blocked until then.

### Session 2 — Track A: M10a scheduler design + host-tested slice model

**Status: completed 2027-01-02 (host-tested model only; commit `8aadb3a`).** Added
`kernel/alphex-kernel/src/preemptive.rs` (`PreemptiveScheduler`): fixed-size
preemptive time-slice model with class/priority selection, round-robin
tie-breaking, slice expiry/refill, block/unblock, cooperative yield and
wait-time priority aging. Five deterministic tests cover slice expiry,
blocked-task exclusion/wakeup, normal-class starvation bound (low priority
runs after 48 aging ticks), realtime-class dominance and idle/invalid input.
`rustc --test -D warnings` passed **134** `alphex-kernel` tests; `no_std` rlib
build passed. **Not wired into the boot kernel**; `BOOT-TEST.md` unchanged.

- **Deliverable:** unit tests for general preemption policy. (done)
- **Done when:** new tests pass via direct `rustc --test -D warnings`; docs
  note clearly that the boot kernel is not wired to it yet unless it is.

### Session 3 — Track A: M10a wire general preemption (or narrow increment)

**Status: in progress; M10 boot integration not yet verified here.** Any
boot-kernel wiring must keep the deterministic M9 trace/boot-check contract
verifiable; the host-tested `preemptive`/`lifecycle` models in
`kernel/alphex-kernel` are **not** claimed as wired into `kernel/alphex-boot`.

- If Session 2 model is solid, wire time-slice preemption into the kernel
  with a dedicated test process/mode so the deterministic existing trace
  remains verifiable.
- If the trace/boot-check complexity exceeds the session, stop and keep the
  host-tested model; write a precise blocker note instead of destabilizing
  the verified boot path.
- **Deliverable:** either verified QEMU boot log with general preemption, or
  a documented design patch and tests.
- **Done when:** QEMU log (if rebuildable with ephemeral tooling) and
  boot-check tests pass; no preemption outside expected test region.

### Session 4 — Track A: process lifecycle or exception hardening

**Status: completed 2027-01-02 (host-tested lifecycle model only; commit `f07d5ae`).** Added
`kernel/alphex-kernel/src/lifecycle.rs` with 9 tests covering PID allocation,
spawn/exit/wait/reap, multi-child wait, orphan reparenting, capacity and invalid
transitions. `alphex-kernel` is now at **143 tests** (up from 134); `no_std`
rlib builds clean. **Not wired into the boot kernel**, so no serial markers,
`BOOT-TEST.md` or `syscall.md` changes were made.

- **Deliverable:** tested code increment with serial markers; update
  `BOOT-TEST.md` and `syscall.md` only for verified behavior. (model only;
  boot integration remains open)
- **Done when:** baseline test suite plus new tests pass and limits are
  documented.

### Session 5 — Track B: preflight and reproducible rootfs check

**Status: partially done 2027-01-02 (preflight report + builder manifest support; rootfs build blocked).**
`scripts/check-linux-build.sh` reports `blockers=2` (`debootstrap` missing; no
Cargo cache/vendor), with passwordless sudo, Docker socket access and `/tmp`
scratch space passing and default `OUT_DIR` tight. `scripts/build-alphex-rootfs.sh`
supports `ALPHEX_OUT_DIR`/`ALPHEX_MIN_FREE_MIB` and emits a manifest with
archive/package/binary hashes (commit `219dcba`); **the rootfs build itself has
not been run** and no bootable installer/image exists. Pinned versions and
kernel-config verification remain open. See `TRACK-B-LINUX-HIGH-END.md` §6/§8.

- Inspect `scripts/build-alphex-rootfs.sh`, `packaging/`, `.github/workflows`.
- Run a non-destructive preflight check for required tools/privileges/network
  and produce a machine-readable manifest or report under `docs/` (do not
  install packages by default; do not run `cargo build` offline if deps are
  uncached).
- **Deliverable:** honest Track B build-readiness report listing exact
  missing prerequisites and next commands.
- **Done when:** a reader can tell whether the rootfs path can run in this
  environment and why/why not.

### Session 6 — Track B: minimal artifact or CI smoke improvement

- Add one small, testable Track B artifact/check that works within the
  environment (for example a rootfs manifest/version check script, installer
  layout validator, or CI config lint) without claiming a bootable OS.
- If a real rootfs build is possible only with external packages/network,
  document it as not verified here.
- **Deliverable:** tested script or CI check, plus release-labeling rules
  ("Alphex on Linux" vs "native kernel prototype").
- **Done when:** script self-test passes and docs are updated.

### Session 7 — Verification, security review, report

- Re-run all feasible baseline tests and image/boot checks.
- Review diffs for secrets, unsafe code rationales, false claims and stale
  status lines.
- Update `IMPLEMENTATION-STATUS.md`, `SUPER-OS-ROADMAP.md` if needed.
- Commit locally; do not push without authorization and token rotation.
- **Deliverable:** final honest sprint report: completed, files, tests actually
  run, blockers, next high-value step.

## Scheduling rule

If a session's scope does not fit 1–2 hours, stop at a safe, tested checkpoint
and write down the blocker. Never mark an acceptance gate complete without
evidence. The K10–K20 roadmap remains the long-term path; this sprint only
starts it (and validates Track B readiness).
