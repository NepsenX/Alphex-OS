# Alphex Benchmarks

This directory contains host-side microbenchmark harnesses:

- `kernel_primitives.rs` / `run.sh` — kernel primitives in `kernel/alphex-kernel`
  (baseline record: `BASELINE.md`).
- `crypto_primitives.rs` / `run_crypto.sh` — cryptographic primitives in
  `crates/alphex-crypto` (baseline record: `CRYPTO-BASELINE.md`; internal
  single-host baseline only, not a formal side-channel audit or a comparison
  against another implementation).

The kernel harness measures the bounded primitives in
`kernel/alphex-kernel`:

- `FrameAllocator` (paging frame bitmap allocator)
- `CapabilityTable` (grant / revoke capability slots)
- `MessageQueue` (bounded IPC message queue)
- `Scheduler` (spawn / select / charge task model)

The harness compiles the unmodified kernel crate as a `no_std` rlib and links it
into a `std` benchmark binary using only `rustc`, `std::time::Instant`, and
`std::hint::black_box`. It has no external crates and does not run Cargo or any
workspace build.

## Scope and honesty statement

**These benchmarks do not compare Alphex against Windows, Ubuntu, RHEL, or Kali
and cannot prove that Alphex is faster than any other operating system.**

At the time of the baseline in `BASELINE.md`:

- `qemu-system-x86_64` is not installed and `/dev/kvm` does not exist.
- No Windows, Ubuntu, Kali, or RHEL disk images or installations are available
  on this host.
- Alphex itself is not booted: `alphex-kernel` is an early host-testable
  scaffold, not a bootable kernel image.

Therefore this directory establishes **internal, single-host baselines** for the
kernel primitive implementations and defines a **protocol** for fair comparisons
that can be run later on named hardware. No result in this directory is evidence
of cross-OS superiority, and no numbers may be reported as such.

## Methodology

### Build and linking

- The kernel crate (`kernel/alphex-kernel/src/lib.rs`) is compiled directly with
  `rustc --edition 2024 -O --crate-type rlib --crate-name alphex_kernel`.
- The benchmark binary (`kernel_primitives.rs`) is compiled with
  `rustc --edition 2024 -O` and links the rlib via `--extern`.
- Both sides use `-O`; there is no LTO. Because the primitives live in a
  separate rlib, the numbers include cross-crate function-call overhead and are
  not inlined instruction-level timings.
- No other build flags, target CPUs, `RUSTFLAGS`, or profile overrides are used
  by `run.sh`.

### Timing

- Time source: `std::time::Instant` (monotonic clock).
- Warmup: 3 full repetitions per benchmark, discarded.
- Measurement: 21 timed repetitions per benchmark (`reps = 21`).
- Each repetition executes a fixed number of iterations and records a single
  sample in **nanoseconds per operation**:
  `elapsed_ns / (iterations_per_rep * units_per_iteration)`.
- Reported statistics across the 21 samples:
  - **median (p50)** of the per-repetition samples;
  - **p95** using nearest-rank over samples:
    `ceil(0.95 * 21) = 20`, i.e. the 20th of 21 sorted samples;
  - min and max for context.
- All 21 raw per-repetition samples are printed in each JSON line; nothing is
  trimmed, averaged away, or excluded. If the host is noisy, that noise appears
  in the p95 and raw samples (see the `scheduler_next_ready_32_tasks` baseline).
- Results are microbenchmarks of single-threaded, allocation-free primitive
  calls. They exclude kernel boot, interrupts, hardware page-table walks, actual
  syscall entry, filesystem, drivers, and user/kernel transitions.

### Correctness validation

Every timed loop validates each operation with `expect`/`assert_eq!` and checks
end-of-batch invariants (`free_frames`, `active_count`, queue emptiness/capacity,
capacity error variants, scheduler ready state and deterministic priority
order). A failed check panics and aborts with a non-zero exit status; the harness
cannot silently report numbers for broken operations.

Because validation runs inside the timed loops, measurements include the checks
and loop overhead. They should be read as end-to-end harness-level costs of the
primitive calls, not as isolated instruction counts.

### Environment control (and current limitations)

For a defensible comparison, record and control:

- same physical host / VM topology for all candidates;
- CPU model, core count, memory, firmware, and virtualization layer;
- CPU frequency governor (set to `performance` where available), turbo state,
  and CPU affinity (`taskset`), with background load documented;
- exact commit hash, source file hashes, compiler versions, build commands, and
  kernel configuration.

In the current environment the CPU governor is not exposed
(`/sys/devices/system/cpu/cpu0/cpufreq/scaling_governor` is missing), the host
is a shared KVM guest with 2 vCPUs, and the benchmark was not pinned to a CPU.
The baseline must be treated as indicative internal reference data, not a
precision timing certificate.

## Benchmark definitions

Each JSON measurement includes `iterations_per_rep`, `units_per_iteration`,
`total_ops_per_rep`, and the exact unit string.

| Benchmark | Workload per timed repetition | Unit |
|---|---|---|
| `frame_alloc_free_single` | 200,000 iterations: `allocate()` then `free()` on the lowest-index frame over a fully managed 4096-frame region | ns per alloc+free cycle |
| `frame_alloc_free_full_capacity` | 100 cycles: allocate all 4096 frames in order (asserting returned indices), verify `allocate() == None`, free all 4096, verify full refill | ns per frame alloc+free pair, averaged over 4096 frames |
| `capability_grant_revoke_single` | 200,000 iterations: `grant()` then `revoke()` on an otherwise empty 64-slot table | ns per grant+revoke cycle |
| `capability_fill_drain_full_capacity` | 1,000 cycles: grant all 64 slots, verify `CapacityExceeded` on the 65th, revoke all, verify empty and `NotAllocated` on an extra revoke | ns per grant+revoke pair, averaged over 64 slots |
| `message_queue_push_pop_single` | 200,000 iterations: push and pop one pre-built 16-byte message at occupancy one | ns per push+pop cycle |
| `message_queue_push_pop_burst` | 10,000 cycles: fill all 16 slots in FIFO order, verify `CapacityExceeded`, drain all 16 verifying full message equality, verify empty | ns per push+pop pair, averaged over 16 messages |
| `scheduler_spawn_next_charge_single` | 200,000 cycles: fresh `Scheduler::new()`, spawn one task, `next_ready() == Some(id)`, charge full budget, `next_ready() == None` | ns per init+spawn+next_ready+charge cycle |
| `scheduler_spawn_next_charge_full` | 5,000 cycles: fresh `Scheduler::new()`, spawn 32 mixed-class/priority tasks with 1 ms budgets, verify capacity limit, drain all 32 in deterministic priority order via `next_ready()` + `charge()` | ns per task, averaged over 32 tasks (spawn+select+charge) |
| `scheduler_next_ready_32_tasks` | 200,000 calls to `next_ready()` on a fixed 32-task ready set; `black_box` prevents hoisting the immutable call | ns per `next_ready` call |

Notes:

- `FrameAllocator::MAX_FRAMES` is 4096, `MAX_CAPABILITIES` is 64,
  `QUEUE_CAPACITY` is 16, and `MAX_TASKS` is 32.
- `Scheduler` has no despawn API; single-task cycles therefore include
  constructing a fresh `Scheduler::new()` each cycle. The full-capacity case
  amortizes that initialization over 32 tasks.

## How to run

Use the toolchain binary directly (do not rely on rustup/rustc wrappers):

```bash
cd /home/oracusai_nepsenx/alphex-os
RUSTC=/home/oracusai_nepsenx/.rustup/toolchains/stable-x86_64-unknown-linux-gnu/bin/rustc \
  ./benchmarks/run.sh
```

`run.sh` defaults to `${RUSTC:-rustc}` when `RUSTC` is not set. It:

1. compiles `kernel/alphex-kernel/src/lib.rs` to `/tmp/libalphex_kernel.rlib`;
2. compiles `benchmarks/kernel_primitives.rs` to `/tmp/alphex-kernel-bench`;
3. runs `/tmp/alphex-kernel-bench`.

Capture raw output with:

```bash
RUSTC=/home/oracusai_nepsenx/.rustup/toolchains/stable-x86_64-unknown-linux-gnu/bin/rustc \
  ./benchmarks/run.sh | tee /tmp/alphex-kernel-bench-$(date -u +%Y%m%dT%H%M%SZ).txt
```

Output consists of JSON object lines (`config`, `measurement`, `summary`)
followed by a human-readable table. The process exits 0 only if all checks pass.

## Baseline record and reproducibility

`BASELINE.md` contains the date, host details, `rustc` version, exact commands,
git commit hash, SHA-256 hashes of the kernel sources and benchmark source, and
the verbatim captured output from an actual run.

At baseline capture time, both `kernel/alphex-kernel/` and `benchmarks/` were
untracked in git, so the repository HEAD alone does not identify the measured
code. Source hashes are included for that reason. Any edit to the kernel
primitives or benchmark harness invalidates the baseline until rerun.

## Adding external baselines later

Cross-OS comparison is a separate future phase. Follow this protocol:

1. **Freeze what is measured.** Record the exact git commit/tag (or source
   hashes if uncommitted), compiler and linker versions, build flags, kernel
   config, image checksums, and benchmark binary checksum for every candidate.
2. **Name the hardware.** Record CPU model, core/thread count, RAM, storage,
   firmware/UEFI version, VM or bare-metal status, host kernel/hypervisor, and
   host load. Do not label results only as "fast" or "slow" without hardware.
3. **Control the platform.** Where the host allows it, set the CPU governor to
   `performance`, disable frequency scaling variables, pin the benchmark to a
   dedicated CPU with `taskset`, stop unrelated workloads, and measure on the
   same physical host for VM-vs-VM comparisons.
4. **Define the equivalence first.** A host primitive microbenchmark is not the
   same thing as an OS subsystem path. Before measuring another OS, define which
   operation is being compared (for example, a syscall round trip, page
   allocation via mmap/VirtualAlloc, IPC send/receive, or scheduler yield) and
   implement equivalent workloads against each OS. Compare only like with like;
   keep internal primitive benchmarks separate from OS-level benchmarks.
5. **Run enough repetitions and keep raw data.** Use the same warmup and
   repetition rules (or a documented superset), interleave or randomize
   candidate order to reduce drift, preserve raw samples, and report median,
   p95, min, max, and failures. Do not drop unfavorable runs.
6. **Store results without overwriting history.** Suggested future layout:
   `benchmarks/external/<date>-<hardware-id>/<os>-<version>/` with `raw.txt`,
   `metadata.json` (commit, compiler, image hash, CPU governor, affinity, kernel
   command line), and a short `NOTES.md`. A comparison summary should cite the
   artifact hashes and hardware ID for every number.
7. **State conclusions at the granularity of the data.** A microbenchmark on
   one workload and one host supports only a claim about that workload on that
   host. It does not establish that one OS is generally faster than another.

External baselines require images/hardware that are not present in this
environment (QEMU, real hardware, and licensed/named OS images). Until those
exist and the protocol above is followed, no external comparison numbers should
be published.
