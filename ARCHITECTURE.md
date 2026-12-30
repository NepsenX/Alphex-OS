# Alphex OS — ASI-Native Independent Architecture

**Product rule:** exactly two editions, one independently designed kernel and shared system services.  
**Primary target:** advanced autonomous intelligence workloads.  
**Kernel rule:** Alphex owns its kernel and native interfaces. Linux is a selective source of reusable code and a compatibility target, not the product kernel.

## 1. System purpose

Alphex provides the compute, memory, communication, orchestration, persistence and execution foundation for advanced autonomous intelligence. ASI is a long-term target; no ASI capability is claimed by the present code.

## 2. Two editions

| Edition | Purpose |
|---|---|
| **Desktop** | Visual ASI workstation: runtime observation, experiments, simulation, diagnostics, development and operator inspection. |
| **Server** | Headless execution fabric: multi-node workloads, accelerator orchestration, shared runtimes, telemetry, checkpointing and recovery. |

Both editions share the same kernel, native ABI, capability model, ADI, UPUP contracts and core services. No Mobile edition.

## 3. Kernel architecture

The planned first kernel is a capability-based microkernel. The trusted core owns CPU privilege, address-space boundaries, memory management, interrupt dispatch, timers, process/thread lifecycle, scheduling, IPC and capability checks. Drivers, storage, networking, accelerator providers, telemetry, inference and high-level services run isolated in user mode where practical.

```text
UEFI / firmware
  -> Alphex boot manager
  -> independent Alphex kernel
       CPU scheduling / virtual memory / interrupts / IPC / capabilities
  -> native user-mode services
       ADI device providers / UPUP / AARI / DSA / storage / network
  -> Alphex Desktop OR Alphex Server
```

First bring-up target: x86_64 UEFI in QEMU. Initial vertical slice: serial diagnostics, boot memory-map validation, physical page allocator, virtual memory, IDT/interrupts, timer, task scheduler, isolated tasks and capability-checked IPC.

## 4. Co-Model / UPUP

UPUP (Ultimate Processor Unit Program) is the hardware-observation and orchestration plane — the “glass” between hardware signals exposed through ADI and the ASI runtime. It normalizes telemetry and runs user-mode specialist estimators. AARI coordinates estimates and DSA proposes bounded workload segments/checkpoints. The kernel independently validates freshness, provenance, ownership, quotas and policy before any effect.

UPUP is not a CPU or a privileged kernel controller. It cannot inspect unavailable registers, change firmware, load drivers or grant capabilities. Missing measurements remain UNKNOWN.

## 5. ML architecture

Use multiple measurable specialists, not one opaque kernel brain:

- CPU demand and scheduling-latency forecast.
- memory working-set / bandwidth / NUMA pressure forecast.
- GPU/NPU utilization, queue and accelerator-memory forecast.
- storage/network throughput and contention forecast.
- thermal, power and hardware-health anomaly estimates.

AARI coordinates; DSA-1 audits telemetry and model outputs; DSA-2 plans bounded work segments and checks results. Every specialist must beat a declared baseline on grouped, temporal validation and test sets. Models only issue advisory hints.

## 6. Linux source reuse

Alphex is neither an upstream Linux kernel nor a Linux distribution. Linux-origin files may be ported selectively after source-file SPDX/license, dependency, provenance and portability review. Linux in-kernel drivers depend on Linux-specific internal interfaces and must be adapted to ADI. A separate Linux user-space compatibility layer is distinct from kernel source reuse.

## 7. ASI workload governance

Each workload has explicit CPU, memory, accelerator, storage, network and time envelopes. The execution lifecycle is:

`Intent -> Plan -> Capability check -> Resource estimate -> Kernel policy validation -> Bounded execution -> Verification -> Audit -> Checkpoint / rollback`

Normal work may proceed only within previously granted capability and quota boundaries. Changes to boot, kernel, identity, encryption, security policy or other privileged system state require explicit authorized operator approval.

## 8. Actual implementation status

The repository currently contains a user-space SDL2 Desktop shell preview, a Server-profile smoke test, research-only AARI/DSA components and UPUP v1 validators. No independent kernel boot, ADI drivers, live UPUP inference, full OS editions or 1B+ model training are complete.
