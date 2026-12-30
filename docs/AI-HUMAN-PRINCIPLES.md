# Intelligence and operator principles

Alphex is designed for advanced autonomous intelligence workloads. Human operators are responsible for setting the operating envelope, approving privileged system changes, inspecting evidence and recovering service when required.

- Models estimate and recommend; the kernel enforces.
- Every autonomous workload is isolated and receives explicit, least-privilege capabilities.
- Resource limits cover CPU, RAM, accelerator, storage, network and time.
- UPUP observations carry provider/device identity, sequence, timestamp and field validity.
- Unknown, stale or malformed telemetry never becomes an implicit zero or permission.
- Actions are bounded, observable, logged and checkpointable.
- Kernel, boot, identity, encryption and security-policy changes require authorized operator approval.
- Predictions are evaluated against simple baselines on held-out temporal and device groups before promotion.

ASI is an engineering objective, not a current claim about this repository.
