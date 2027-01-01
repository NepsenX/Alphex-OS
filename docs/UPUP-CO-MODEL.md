# Co-Model / UPUP — Hardware “Glass” for Alphex

UPUP means **Ultimate Processor Unit Program**, using the project owner's expansion. It is Co-Model's observation and orchestration plane: a transparent lens between hardware telemetry and advanced intelligence workloads.

## What the glass can see

Only hardware data actually exposed through firmware interfaces, device counters and approved Alphex Driver Interface (ADI) providers. That may include CPU utilization/frequency/temperature/power, memory pressure and bandwidth, accelerator utilization/queues, storage I/O, network throughput and interconnect health. Missing or unsupported fields are explicitly UNKNOWN.

It cannot inspect every transistor or infer unexposed hardware state. Hardware-specific support and permissions determine the actual view.

## Pipeline

1. ADI providers collect bounded, read-only telemetry.
2. UPUP validates identity, sequence, timestamp, field-validity mask and units.
3. Specialist models estimate workload demand, bottlenecks, thermal/power trends and device placement.
4. AARI / DSA-1 analyzes evidence; DSA-2 proposes bounded segments and checkpoints.
5. UPUP issues a short-lived advisory hint tied to a workload, model and observation sequence.
6. Alphex kernel rechecks the current policy, quotas, device ownership and freshness before any action.

## Separation of authority

UPUP is not a physical processor or a kernel brain. ML predicts; UPUP observes and proposes; AARI coordinates; the deterministic kernel decides what is permitted. A model cannot write CPU control registers, change firmware, grant itself capabilities or bypass policy.

## Editions

- **Desktop:** visual ASI workstation for live observation, experimentation, simulation, diagnostics and operator inspection.
- **Server:** headless multi-node execution, accelerator orchestration, telemetry aggregation, checkpointing and recovery.

Both share one kernel, ABI, ADI, UPUP contracts and common services. No third OS edition is planned.

## Current implementation state

The C v1 contract defines observation and hint structures plus validation. Unit tests cover malformed identities, field ranges, partial memory data, policy limits and expired hints. Live sensor drivers, ADI providers, model inference, event transport and kernel enforcement are future work. The current 2D Co-Model scene is a static visual illustration; it is not UPUP.
