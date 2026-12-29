# 05 — Footprint Report (AARI-RDP-02)

## What was measured

**Process measured:** the standalone persistence reference binary, `persistence_predictor bench 10000000`. It does a loop of 10,000,000 predictions and reads its own peak RSS (`VmHWM`) from `/proc/self/status`.

**Process NOT measured:** the full AARI core, the full Alphex OS, or any target device. **The full AARI 128 MB RAM target was NOT measured and is NOT claimed as passed.**

## Host

- CPU: Intel Xeon Processor @ 2.60 GHz, 2 vCPU, CPU only, no GPU.
- Compiler: gcc 12.2.0 (Debian 12.2.0-14+deb12u1), `-std=c11 -O2 -Wall -Wextra -Werror`.
- Sandbox host, not an Alphex target device.

## Results

| Item | Value | Notes |
|---|---:|---|
| Binary size (unstripped) | 16,576 bytes | `persistence_predictor`, built as above |
| Model/state size | 0 bytes | Stateless. No trained parameters. |
| Latency | 7.473 ns per prediction | mean over 10,000,000 calls, includes loop overhead |
| Peak RSS of the bench process | 884 KiB | `VmHWM`, whole process including libc |
| Heap allocations in predictor | none | Pure function, stack only |

## Comparison with the earlier AARI-RDP-01 artifacts (recorded, not re-measured)

| Artifact | Binary | Peak RSS | Source |
|---|---:|---:|---|
| Tree C smoke executable (AARI-RDP-01) | 16,232 bytes | 512 KiB | `metrics.json`, measured in the earlier run |
| Persistence C bench (this run) | 16,576 bytes | 884 KiB | this run; includes benchmark loop and `/proc` read |

## Budget status

- AARI budget: 128 MB RAM, 200 MB local ROM/package/state.
- The persistence binary is far below both limits, but **this is a component measurement only**. It does not show that the full AARI process fits in 128 MB. That requires measurement of the complete AARI process on target hardware.
