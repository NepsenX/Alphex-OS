# Alphex Kernel Primitives Baseline

## Capture metadata

- **Captured (UTC):** 2026-12-31T07:48Z (date UTC `Thu Dec 31 07:47:55 UTC 2026` at environment inspection)
- **Repository:** `/home/oracusai_nepsenx/alphex-os`
- **Git HEAD:** `64a55a0803241f7af151a0bd8b66d8a0d6a3857c`
- **Git state at capture:** `kernel/alphex-kernel/` and `benchmarks/` were both untracked (`??`); source hashes below identify the exact measured code. Nothing was committed or pushed.
- **Compiler:** `rustc 1.101.0 (4fe83d837 2026-12-22)`, LLVM `23.1.8`, host `x86_64-unknown-linux-gnu`
- **Rustc binary:** `/home/oracusai_nepsenx/.rustup/toolchains/stable-x86_64-unknown-linux-gnu/bin/rustc`
- **Host kernel:** `Linux cs-739795606997-default 6.18.66+ #1 SMP Sat Dec 5 17:30:37 UTC 2026 x86_64 x86_64 x86_64 GNU/Linux`
- **CPU:** `Intel(R) Xeon(R) CPU @ 2.20GHz`; 2 online vCPUs (`CPU(s): 2`, list `0,1`); KVM hypervisor; 1 socket, 1 core, 2 threads per core
- **Memory:** 7.8 GiB visible (`free -h`), 0 swap
- **CPU governor:** not available in this environment (`/sys/devices/system/cpu/cpu0/cpufreq/scaling_governor` does not exist); benchmark was not CPU-pinned (`taskset` not used)
- **Virtualization/OS images:** `qemu-system-x86_64` not found; `/dev/kvm` absent; no Windows, Ubuntu, Kali, or RHEL images present
- **Build mode:** `rustc --edition 2024 -O` for both the unmodified `no_std` kernel rlib and the std benchmark binary; no LTO, no external crates
- **Warmup / measurement:** 3 discarded warmup repetitions, 21 measured repetitions per benchmark
- **Statistic:** per-repetition sample = `elapsed_ns / total_ops_per_rep`; median (p50) and nearest-rank p95 (`ceil(0.95 * 21) = 20`th of 21 sorted samples); raw samples retained
- **Exit status:** 0 (all in-loop correctness assertions passed)

## Exact commands

```bash
cd /home/oracusai_nepsenx/alphex-os
RUSTC=/home/oracusai_nepsenx/.rustup/toolchains/stable-x86_64-unknown-linux-gnu/bin/rustc \
  ./benchmarks/run.sh
```

`run.sh` performs these compiler invocations with the configured `RUSTC`:

```bash
"$RUSTC" --edition 2024 -O --crate-type rlib --crate-name alphex_kernel \
  /home/oracusai_nepsenx/alphex-os/kernel/alphex-kernel/src/lib.rs \
  -o /tmp/libalphex_kernel.rlib

"$RUSTC" --edition 2024 -O \
  /home/oracusai_nepsenx/alphex-os/benchmarks/kernel_primitives.rs \
  --extern alphex_kernel=/tmp/libalphex_kernel.rlib \
  -o /tmp/alphex-kernel-bench

/tmp/alphex-kernel-bench
```

## Source hashes (SHA-256)

```text
98742264594b7f635f92c1f7da04c8f328f0601d8544c366b9f7b7d4eaa681f9  kernel/alphex-kernel/src/lib.rs
d09f7c28065abc04a44bfa2885349cf9402b0da752b7b2f6783c4a47a9e2140a  kernel/alphex-kernel/src/capability.rs
48628011dcb0187f737e578c3e6023f39dc1ca10db52332fe481b660949024f6  kernel/alphex-kernel/src/ipc.rs
4972f9436087f75a2704b50024c1fe3ce75823e92bf19f4d9b9e5bb08532df9a  kernel/alphex-kernel/src/paging.rs
60a3f057eab8c43d7b484704363d7ec8eef202ff3fc499c2ad0965418f0a94c4  kernel/alphex-kernel/src/scheduler.rs
63fec4e5768838575c1040ba84a94f10e1d157e4d5a0db458f38a7d3ce3ff3ae  kernel/alphex-kernel/src/syscall.rs
06eb6368b789edd8bf4a33d8d8746802d7626869ff046624bd83f20f33b8146a  benchmarks/kernel_primitives.rs
6babc3a0c4b0a7b15870f389350fcb59b7589fb3d6cad05007cfc6b47ca2f171  benchmarks/run.sh
```

## Captured raw output (verbatim)

```text
{"type":"config","harness":"alphex-kernel-primitives","version":"1","warmup_reps":3,"reps":21,"p95_method":"nearest-rank over per-repetition ns/op samples"}
{"type":"measurement","benchmark":"frame_alloc_free_single","unit":"ns per alloc+free cycle","description":"one FrameAllocator lowest-frame allocate then free cycle over the full 4096-frame region","iterations_per_rep":200000,"units_per_iteration":1,"total_ops_per_rep":200000,"warmup_reps":3,"reps":21,"min_ns_per_op":7.267,"median_ns_per_op":7.832,"p95_ns_per_op":9.649,"max_ns_per_op":11.019,"median_us_per_op":0.007832,"p95_us_per_op":0.009649,"samples_ns_per_op":[8.140,7.964,7.562,7.862,11.019,7.979,7.344,7.766,7.948,7.796,7.521,7.486,7.267,7.775,7.772,7.878,9.279,9.649,8.063,7.681,7.832]}
{"type":"measurement","benchmark":"frame_alloc_free_full_capacity","unit":"ns per frame alloc+free pair (avg over 4096-frame cycle)","description":"drain all 4096 managed frames, observe exhaustion, free all frames, verify full refill","iterations_per_rep":100,"units_per_iteration":4096,"total_ops_per_rep":409600,"warmup_reps":3,"reps":21,"min_ns_per_op":20.314,"median_ns_per_op":20.608,"p95_ns_per_op":21.498,"max_ns_per_op":22.124,"median_us_per_op":0.020608,"p95_us_per_op":0.021498,"samples_ns_per_op":[21.326,20.745,22.124,20.973,20.359,20.497,20.803,20.503,20.314,20.748,20.577,20.408,20.536,21.498,20.675,20.782,20.514,20.608,20.559,21.190,20.489]}
{"type":"measurement","benchmark":"capability_grant_revoke_single","unit":"ns per grant+revoke cycle","description":"one CapabilityTable grant then revoke cycle on an otherwise empty table","iterations_per_rep":200000,"units_per_iteration":1,"total_ops_per_rep":200000,"warmup_reps":3,"reps":21,"min_ns_per_op":4.024,"median_ns_per_op":4.079,"p95_ns_per_op":4.133,"max_ns_per_op":4.992,"median_us_per_op":0.004079,"p95_us_per_op":0.004133,"samples_ns_per_op":[4.057,4.049,4.042,4.055,4.051,4.104,4.075,4.024,4.090,4.992,4.133,4.109,4.088,4.093,4.094,4.079,4.064,4.069,4.104,4.125,4.059]}
{"type":"measurement","benchmark":"capability_fill_drain_full_capacity","unit":"ns per grant+revoke pair (avg over 64-slot fill/drain)","description":"grant all 64 capability slots, observe capacity error, revoke all slots, verify empty table","iterations_per_rep":1000,"units_per_iteration":64,"total_ops_per_rep":64000,"warmup_reps":3,"reps":21,"min_ns_per_op":17.033,"median_ns_per_op":17.115,"p95_ns_per_op":17.707,"max_ns_per_op":17.935,"median_us_per_op":0.017115,"p95_us_per_op":0.017707,"samples_ns_per_op":[17.072,17.036,17.040,17.063,17.091,17.115,17.053,17.423,17.158,17.393,17.186,17.296,17.071,17.033,17.080,17.935,17.051,17.707,17.271,17.148,17.276]}
{"type":"measurement","benchmark":"message_queue_push_pop_single","unit":"ns per push+pop cycle","description":"one MessageQueue push then pop cycle with a 16-byte payload at occupancy one","iterations_per_rep":200000,"units_per_iteration":1,"total_ops_per_rep":200000,"warmup_reps":3,"reps":21,"min_ns_per_op":14.219,"median_ns_per_op":14.377,"p95_ns_per_op":14.781,"max_ns_per_op":15.219,"median_us_per_op":0.014377,"p95_us_per_op":0.014781,"samples_ns_per_op":[14.253,14.263,14.781,14.382,15.219,14.748,14.473,14.285,14.284,14.310,14.520,14.511,14.251,14.716,14.389,14.338,14.219,14.293,14.377,14.248,14.549]}
{"type":"measurement","benchmark":"message_queue_push_pop_burst","unit":"ns per push+pop pair (avg over 16-message burst)","description":"fill all 16 queue slots in FIFO order, observe capacity error, drain all slots and verify payloads","iterations_per_rep":10000,"units_per_iteration":16,"total_ops_per_rep":160000,"warmup_reps":3,"reps":21,"min_ns_per_op":18.929,"median_ns_per_op":19.050,"p95_ns_per_op":19.804,"max_ns_per_op":19.925,"median_us_per_op":0.019050,"p95_us_per_op":0.019804,"samples_ns_per_op":[19.695,19.169,19.089,19.176,19.066,18.984,19.251,18.991,18.929,18.961,19.615,18.930,19.050,18.965,19.060,18.982,19.925,19.804,19.045,18.941,19.022]}
{"type":"measurement","benchmark":"scheduler_spawn_next_charge_single","unit":"ns per scheduler init+spawn+next+charge cycle","description":"fresh Scheduler per cycle: spawn one task, select it with next_ready, charge its full budget, verify no ready task remains","iterations_per_rep":200000,"units_per_iteration":1,"total_ops_per_rep":200000,"warmup_reps":3,"reps":21,"min_ns_per_op":134.160,"median_ns_per_op":135.376,"p95_ns_per_op":142.544,"max_ns_per_op":150.603,"median_us_per_op":0.135376,"p95_us_per_op":0.142544,"samples_ns_per_op":[134.160,137.335,137.734,142.544,134.866,135.802,135.280,134.603,136.876,134.830,137.168,134.964,135.013,134.831,141.868,135.376,135.693,134.567,135.085,150.603,140.548]}
{"type":"measurement","benchmark":"scheduler_spawn_next_charge_full","unit":"ns per task (avg spawn+next_ready+charge over 32-task cycle)","description":"fresh Scheduler per cycle: spawn 32 mixed-class tasks, drain via next_ready+charge in expected priority order, verify capacity limit and final idle state","iterations_per_rep":5000,"units_per_iteration":32,"total_ops_per_rep":160000,"warmup_reps":3,"reps":21,"min_ns_per_op":161.327,"median_ns_per_op":163.002,"p95_ns_per_op":168.765,"max_ns_per_op":174.576,"median_us_per_op":0.163002,"p95_us_per_op":0.168765,"samples_ns_per_op":[168.765,165.803,162.562,161.882,163.363,162.181,163.413,167.989,165.034,164.323,165.221,161.685,162.134,165.342,161.582,161.897,174.576,163.002,161.327,162.128,161.519]}
{"type":"measurement","benchmark":"scheduler_next_ready_32_tasks","unit":"ns per next_ready call","description":"immutable next_ready selection over a fixed 32-task mixed-class ready set","iterations_per_rep":200000,"units_per_iteration":1,"total_ops_per_rep":200000,"warmup_reps":3,"reps":21,"min_ns_per_op":163.374,"median_ns_per_op":167.719,"p95_ns_per_op":226.349,"max_ns_per_op":260.278,"median_us_per_op":0.167719,"p95_us_per_op":0.226349,"samples_ns_per_op":[209.590,260.278,194.758,168.217,176.529,226.349,177.986,165.851,164.252,164.400,166.217,163.374,176.615,166.958,166.899,171.768,167.221,167.719,168.063,164.233,166.765]}

Alphex kernel primitive microbenchmarks
Single-host internal baseline only; not a comparison against any other OS.
benchmark                                median ns/op    p95 ns/op    min ns/op median us/op    p95 us/op
frame_alloc_free_single                         7.832        9.649        7.267     0.007832     0.009649
frame_alloc_free_full_capacity                 20.608       21.498       20.314     0.020608     0.021498
capability_grant_revoke_single                  4.079        4.133        4.024     0.004079     0.004133
capability_fill_drain_full_capacity            17.115       17.707       17.033     0.017115     0.017707
message_queue_push_pop_single                  14.377       14.781       14.219     0.014377     0.014781
message_queue_push_pop_burst                   19.050       19.804       18.929     0.019050     0.019804
scheduler_spawn_next_charge_single            135.376      142.544      134.160     0.135376     0.142544
scheduler_spawn_next_charge_full              163.002      168.765      161.327     0.163002     0.168765
scheduler_next_ready_32_tasks                 167.719      226.349      163.374     0.167719     0.226349

Units are defined per benchmark in the JSON lines and benchmarks/README.md.
All correctness checks passed; process status is success.
{"type":"summary","harness":"alphex-kernel-primitives","version":"1","benchmarks":9,"status":"ok"}
```

## Summary from this run

| Benchmark | Median (ns/op) | p95 (ns/op) | Median (us/op) | p95 (us/op) |
|---|---:|---:|---:|---:|
| `frame_alloc_free_single` | 7.832 | 9.649 | 0.007832 | 0.009649 |
| `frame_alloc_free_full_capacity` | 20.608 | 21.498 | 0.020608 | 0.021498 |
| `capability_grant_revoke_single` | 4.079 | 4.133 | 0.004079 | 0.004133 |
| `capability_fill_drain_full_capacity` | 17.115 | 17.707 | 0.017115 | 0.017707 |
| `message_queue_push_pop_single` | 14.377 | 14.781 | 0.014377 | 0.014781 |
| `message_queue_push_pop_burst` | 19.050 | 19.804 | 0.019050 | 0.019804 |
| `scheduler_spawn_next_charge_single` | 135.376 | 142.544 | 0.135376 | 0.142544 |
| `scheduler_spawn_next_charge_full` | 163.002 | 168.765 | 0.163002 | 0.168765 |
| `scheduler_next_ready_32_tasks` | 167.719 | 226.349 | 0.167719 | 0.226349 |

## Honest interpretation and limitations

- **This is a single-host internal baseline, not a cross-OS comparison.** No
  other operating system was booted or measured; QEMU, `/dev/kvm`, and OS
  images are absent in this environment. These numbers provide no evidence that
  Alphex is faster than Windows, Ubuntu, RHEL, or Kali, and no such claim is
  made.
- The measured code is the early, host-testable `alphex-kernel` scaffold
  (bitmap, fixed arrays, bounded queues/tables, minimal scheduler model), not a
  booted kernel or OS subsystem path.
- Measurements include harness overhead, cross-crate (non-LTO) function calls,
  and in-loop correctness checks. They are microbenchmark timings, not isolated
  instruction costs.
- The host is a shared 2-vCPU KVM guest with no exposed CPU governor and no CPU
  affinity pinning. Noise is visible in the raw data: `scheduler_next_ready_32_tasks`
  has median 167.719 ns/op but p95 226.349 ns/op and max 260.278 ns/op. The
  samples are reported without trimming.
- `scheduler_spawn_next_charge_single` includes `Scheduler::new()` every cycle
  because the scheduler API has no despawn; it is not directly comparable to
  per-call spawn cost in the 32-task case.
- Both `kernel/alphex-kernel/` and `benchmarks/` were untracked at capture time;
  reruns against modified sources require recording new hashes and a new
  baseline rather than editing these numbers.
