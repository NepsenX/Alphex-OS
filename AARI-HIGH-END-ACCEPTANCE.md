# AARI High-End Acceptance Targets

**Status:** Target specification. None of these targets is achieved until a named device, workload build, benchmark and test report prove it.

## 1. System and AARI resource targets

The Alphex 1.0 constrained profile targets:

- 128 MiB RAM for the **whole minimum system profile**, not just AARI.
- 200 MiB for the total native system image and required persistent system files.
- No required GPU; CPU-only execution and software rendering.
- CPU use only within the host/device policy.

AARI must fit inside the whole-system RAM and storage budgets. The earlier 128 MiB AARI process ceiling is not an additional allowance and must not be added on top of the OS budget. AARI's actual sub-budget must be measured after the kernel, user space, services and Desktop/Server profile are accounted for.

The current Docker preview is tested with a 128 MiB container memory limit. This is not proof that a complete native Linux OS fits within 128 MiB. The 200 MiB native image remains unproven until the kernel, rootfs, applications, modules and required state are assembled and measured.

## 2. Graphics: 3D points rendered as 2D

Alphex 1.0's CPU-only graphics design accepts a 3D point stream from Co-Model or another scene provider, projects points to 2D pixel coordinates, then draws them through a software renderer.

- No GPU is required.
- 160 FPS is the maximum output cap, corresponding to a 6.25 ms frame budget.
- At least 1 FPS is a minimum measured acceptance target for a named scene and device.
- Actual FPS and frame time depend on CPU, resolution, point count and display environment.
- The current 192-point source is deterministic demo geometry, not a trained Co-Model or a general 3D game engine.

This pipeline can display point-based visual scenes. It does not make arbitrary 3D games or high-complexity rendering automatically fit a 128 MiB, GPU-less device.

## 3. AARI is not one model

AARI coordinates workload execution through DSA-1 analysis, DSA-2 planning, an approved worker, verification and audit/rollback.

A large code model, model server, compiler, debugger or game is a separately measured workload. It must never be silently counted as fitting inside the constrained system profile.

## 4. Around 1 million parameters

A 1-million-parameter model's raw weights are approximately:
- FP32: 4 MB decimal.
- FP16: 2 MB decimal.
- Ideal packed 4-bit: 0.5 MB decimal.

Tokenizer, runtime, activations, KV cache, context and supporting libraries add memory. Measure the actual runtime before selecting a local route.

## 5. Around 1 trillion parameters

A one-trillion-parameter dense model's raw weights alone are roughly:
- FP16: 2 TB decimal.
- Ideal 4-bit: 500 GB decimal.

This cannot run inside the Alphex 128 MiB system profile. DSA may use a verified, explicitly authorized multi-device/remote deployment or return unsupported/unknown. Segmentation cannot make a monolithic model's full weights disappear.

## 6. Workload acceptance

A workload is accepted only when its exact manifest and device test prove required constraints. Missing data stays UNKNOWN. DSA may select local, verified smaller/quantized, safe segmented, authorized remote, queued or unsupported routes. Predicted FPS is not a substitute for measured FPS.

## 7. Defensive security and debugging

Security models rank risk; deterministic checks and OS policy enforce permissions. The debugger must reproduce failures in isolation, prepare minimal patches, run required tests and preserve rollback. No model can guarantee every bug is fixed or grant itself elevated authority.

## 8. No unsupported superiority claims

The 1.0 Foundation is not proven better than Windows or every Linux distribution. Publish reproducible results for named hardware, workloads, resource use, security and compatibility. Universal superiority requires independent evidence and is not claimed.
