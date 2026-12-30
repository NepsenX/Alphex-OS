# UPUP / Co-Model v1

**UPUP = Ultimate Processor Unit Program.** Co-Model is the public subsystem name; UPUP is its hardware-observation and orchestration program.

UPUP is the transparent “glass” between exposed hardware telemetry and the ASI runtime. It is not a physical CPU, does not replace CPU/GPU/NPU, and cannot see hidden internal state that firmware or an approved ADI provider does not expose.

## Flow

Hardware counters and sensors -> Alphex Driver Interface (ADI) providers -> UPUP observation stream -> specialist estimators -> AARI / 2DSA planning -> kernel policy revalidation -> bounded execution.

UPUP normalizes CPU, GPU, NPU, memory, storage, network and interconnect observations. Unknown measurements remain unknown, not zero. Hints are short-lived, workload-scoped, model-attributed and tied to the source observation sequence.

## Authority

UPUP runs in user mode. It may suggest placement, segment size, resource budgets and checkpoint intervals. It cannot write processor control registers, modify firmware, load drivers, grant capabilities, alter kernel policy or directly preempt tasks. Kernel policy and the deterministic scheduler remain authoritative.

The C v1 interface currently validates observation and advisory-hint structures only. It is not a live hardware sensor, model runtime or scheduler integration.
