# alphex-system

Policy-gated, host-testable system runtime supervisor model for Alphex OS. It
composes existing crates into one deterministic runtime:

- `alphex-policy` — deny-by-default Blood `PolicySet`; every runtime operation
  is checked before execution. IPC send/receive has no Blood kernel action, so
  it additionally requires an explicit runtime allowlist entry.
- `alphex-init` — service registry, dependency-ordered start, dependent-aware
  stop, restart policy, and failure reports.
- `alphex-kernel-core` — per-service capability sets (requested, then granted)
  and non-zero resource budgets.
- `alphex-fs` — per-service workspace directory inside an in-memory VFS with
  path confinement and per-service `storage_bytes` quota enforcement.
- Bounded IPC queues (`MAX_IPC_QUEUE = 64`, `MAX_IPC_PAYLOAD_BYTES = 64 KiB`).
- Bounded immutable audit log (`MAX_AUDIT_ENTRIES = 512`, sequence-numbered,
  with dropped-record counter).

## Process table and scheduler model

`process::ProcessTable` (re-exported as `alphex_system::ProcessTable`) is a
bounded, deterministic, in-process process model used by `SystemRuntime`:

- **Capacity:** fixed at `MAX_PROCESSES = 16` retained entries, including
  exited-but-unreaped entries. A full table returns
  `SystemError::ProcessTableFull { limit }`.
- **PIDs:** allocated monotonically from 1; PID 0 is rejected everywhere
  (`InvalidPid(0)`), and PIDs are never reused, even after reaping.
- **States:** `ProcessState::{Ready, Running, Exited}`. At most one process is
  `Running`. Spawned processes enter `Ready`.
- **Parent/child:** `spawn(parent: Option<u32>, name: &str)` records an
  optional parent PID; parentless spawns remain valid roots, and a supplied
  parent must exist and not be exited/reaped. Names are bounded to
  `MAX_PROCESS_NAME_BYTES = 32` ASCII `[A-Za-z0-9._-]` characters and must be
  unique among retained entries.
- **Address-space tag:** each process receives a monotonically increasing,
  never-reused `address_space: u32` identity tag (starting at 1) that models
  isolation identity only.
- **Scheduler:** `schedule_next()` and `yield_now()` implement deterministic
  round-robin selection by ascending PID, wrapping after the last scheduled
  PID. `schedule_next()` returns `None` when no process is `Ready`;
  `yield_now()` returns `None` when no process is `Running`.
- **Exit/wait/reap (M8 zombie semantics):** `exit(code)` exits the currently
  running process; `exit_pid(pid, code)` exits a specific `Ready`/`Running`
  process. An exited process remains in the table as a zombie
  (`ProcessState::Exited`) with its exit code until reaped. Legacy
  `wait(pid)` and `wait_child(parent, pid)` preserve their `Option<ExitStatus>`
  shape. The strict M8 API `wait_child_status(parent, target, poll_only)`
  validates that `parent` exists and (when `target != 0`) that `target` is an
  exited direct child; `target == 0` selects any exited direct child in
  deterministic lowest/oldest PID order. On success the child transitions to
  `ProcessState::Reaped`, its entry is removed to free the table slot, and
  `ExitStatus { pid, code }` is returned. It fails closed with `InvalidPid(0)`,
  `UnknownProcess`, `NotChild`, or `WaitWouldBlock` (EAGAIN-like) for live
  children; polling with `target == 0` and no exited child returns `Ok(None)`,
  while a blocking request returns `WaitWouldBlock`. Zombie entries still count
  against `MAX_PROCESSES`.
- **Frame accounting (M8 model):** each process carries `frames_allocated:
  u32` and `frames_reclaimed: u64`; the table tracks a fixed shared frame pool
  (`MAX_TOTAL_FRAMES = 256`) with per-process cap
  (`MAX_FRAMES_PER_PROCESS = 64`). `allocate_frames(pid, count)` is bounded and
  rejects exited/unknown/PID-0 targets or over-limit requests with
  `FrameAllocationExceeded`. `reclaim_frames(pid)` returns reclaimed frames and
  is idempotent: unknown, already-reaped, or already-reclaimed PIDs return `0`
  without changing counters. Frames are reclaimed automatically on exit and
  again defensively (without double-counting) on reap. Table-wide accessors
  expose `free_frame_count()`, `frames_in_use()`, and `reclaimed_frames()`.
- **Bounded event history:** spawn/schedule/yield/exit/reap/frame-reclaim
  transitions are recorded as sequence-numbered `ProcessEvent`s capped at
  `MAX_PROCESS_EVENTS = 128` with an `events_dropped()` counter. Reaping emits
  `Reaped`; freeing frames emits `FramesReclaimed`.
- **Runtime integration and policy:** `SystemRuntime` owns a `ProcessTable`
  and exposes audited process methods:
  - `spawn_process(actor, parent, name)` — requires
    `Operation::ProcessSpawn` -> Blood `spawn-task` policy action; audited as
    `process.spawn` for roots and `process.spawn-child` when `parent` is
    supplied.
  - `schedule_process(actor)`, `yield_process(actor)` — require
    `Operation::ProcessSchedule` -> `spawn-task`.
  - `exit_process(actor, code)`, `exit_process_pid(actor, pid, code)` — require
    `Operation::ProcessExit` -> `spawn-task`.
  - `wait_process(actor, pid)` — requires `Operation::ProcessWait` ->
    `spawn-task`; legacy behavior audited as `process.wait`.
  - `wait_child_process(actor, parent, target, poll_only)` — requires
    `Operation::ProcessWait` -> `spawn-task`; audited as `process.reap`.
  - `map_process_frames(actor, pid, count)` — requires
    `Operation::ProcessMap` -> `spawn-task`; audited as `process.map`.
  - `reclaim_process_frames(actor, pid)` — requires
    `Operation::ProcessReclaim` -> `spawn-task`; audited as `process.reclaim`.
  - Read-only accessors `process_table()` and `process(pid)` are not audited.
  These methods reuse the existing `authorize` gate, so the deny-by-default
  Blood policy applies and every outcome is appended to the bounded audit log.
  They do not require service registration, do not consume kernel capability
  grants, and do not start or stop `alphex-init` services; the service
  capability/start checks are unchanged and remain separate.

## Capability management

Per-service capabilities are still stored as a fixed [`CapabilitySet`] over
the eight `alphex-kernel-core` capabilities. All mutating and query paths are
routed through `SystemRuntime` with Blood policy gating and audit records:

- `request_capability(actor, capability)` — self-request only; requires
  `Operation::CapabilityRequest` (`spawn-task`). Duplicate requests collapse
  into one pending entry. Audited as `capability.request`.
- `grant_capability(actor, service, capability)` — requires
  `Operation::CapabilityGrant` (`manage-services`) and a matching pending
  request (`CapabilityNotRequested` otherwise). If `actor` is a registered
  service, it must already hold `capability`, otherwise the grant fails closed
  with `SystemError::PrivilegeEscalation` (code `privilege-escalation`), the
  pending request is preserved, and nothing is granted. Unregistered
  controller actors are governed by policy alone. Audited as
  `capability.grant`.
- `revoke_capability(actor, service, capability)` — requires
  `Operation::CapabilityRevoke` (`manage-services`). Removes the grant and
  cancels any pending request for that capability; revocation is idempotent
  and takes effect for the next start gate (it does not stop a running
  service). Audited as `capability.revoke`.
- `query_capabilities(actor, service)` — requires
  `Operation::CapabilityQuery` (`manage-services`) and returns a
  `CapabilitySummary { service, granted, pending }` containing two fixed
  `CapabilitySet` bit sets plus stable name accessors (at most
  `MAX_CAPABILITY_QUERY_ENTRIES = 8` names each). Authorization is checked
  before target registration is inspected, so unauthorized actors receive
  `PolicyDenied` regardless of whether the target exists. Audited as
  `capability.query` with a bounded, 128-byte-truncated target label.
- `capability_set(service)` remains as a legacy un-audited read-only accessor
  for compatibility; use `query_capabilities` when policy gating/auditing is
  required.

## Typed IPC endpoints

The legacy `ipc_send` / `ipc_receive` / `ipc_pending` methods are preserved
unchanged for compatibility. The typed endpoint API adds explicit validation,
liveness checks, and non-blocking poll semantics over the same bounded queues:

- `IpcEndpoint::new(name)` validates sender/recipient identifiers with the
  service-name rules (`[A-Za-z0-9][A-Za-z0-9._-]*`, max 64 bytes) and returns
  `InvalidIpcEndpoint` for malformed input.
- `ipc_try_send(&from, &to, payload) -> Result<IpcSendReceipt, SystemError>` —
  checks `Operation::IpcSend` allowlist first, then requires both endpoints to
  be registered and `Running` (`UnknownService` / `ServiceNotRunning`),
  enforces `MAX_IPC_PAYLOAD_BYTES` and `MAX_IPC_QUEUE`, and returns
  `IpcSendReceipt { from, to, bytes, queued }`. Audited as `ipc.send`.
- `ipc_try_recv(&endpoint) -> Result<Option<IpcMessage>, SystemError>` —
  requires `Operation::IpcReceive` allowlist and a `Running` service; returns
  `Ok(None)` on an empty inbox (explicit poll/try-recv semantics) rather than
  `IpcQueueEmpty`. Audited as `ipc.try-recv`.
- `ipc_poll_depth(&endpoint) -> Result<usize, SystemError>` — requires
  `Operation::IpcReceive` allowlist and a `Running` service; returns the
  bounded queue depth (`<= MAX_IPC_QUEUE`). Audited as `ipc.poll`.
- Authorization is checked before registration/state lookup, and the sender
  is validated before the recipient is inspected, so unallowlisted actors get
  identical `PolicyDenied` errors for existing and non-existent targets.
- Each recipient owns an independent FIFO queue; a full queue for one
  recipient does not block sends to another.

## Scope and honest limits

- In-process supervisor model only: it does not spawn OS processes or threads,
  enforce isolation, or wire into the Rust kernel (`kernel/alphex-boot`) or
  Linux compatibility layer. Policy checks protect only operations routed
  through `SystemRuntime`.
- The process table is a model, not a kernel scheduler: it performs no real
  CPU context switch, runs no code, and its `address_space` tag is only an
  identity token, not an MMU/OS-level memory isolation boundary.
- M8 wait/reap and frame accounting are host-tested models only: there is no
  real blocking/suspend queue, no reparenting/orphan adoption (waiting requires
  the recorded parent still retained), no signal delivery/wake API, no page
  tables or MMU, and frame counts are abstract counters rather than physical
  pages. Reaped entries are removed immediately so their slot is reusable.
- No persistence: process table entries, scheduler events, workspaces, IPC
  queues, and audit records are in-memory only and disappear when the runtime
  is dropped.
- Capability names are the identifiers accepted by the Blood kernel policy
  parser; unknown capability strings cannot be granted and therefore fail the
  service start gate.
- Revoking a capability does not stop a currently running service; it is
  re-checked on the next start. There is no live revocation signal into
  already-running work.
- Privilege-escalation protection is scoped to `grant_capability`: a
  registered service actor must already hold the capability it grants. It is
  not a full ACL or delegation model, and unregistered controller actors are
  trusted to whatever Blood `manage-services` policy allows.
- Typed IPC endpoints are still an in-process model: no OS-level channels,
  sockets, shared memory, blocking/wakeup primitives, or kernel routing.
  Messages are copied into per-service `VecDeque`s in memory and disappear
  with the runtime. Liveness checks require `ServiceState::Running` only for
  the new typed endpoints; legacy `ipc_send`/`ipc_receive` keep their original
  registered-service checks for compatibility.
- Service dependency starts verify each dependency's required capabilities
  against that dependency's own runtime grant (not the requesting service's
  grant), then pass the union of required capabilities to `alphex-init`'s
  managed lifecycle.
- The VFS is in-memory and non-persistent; its fixed quotas (`MAX_NODES = 128`,
  `MAX_TOTAL_BYTES = 256 KiB`) also bound the runtime.

## Verification

Built and tested directly with `rustc` (no Cargo/network needed) against
locally built dependency rlibs in `/tmp/system-libs`; see
`docs/IMPLEMENTATION-STATUS.md` for repository-wide status. At time of
writing: 43 unit tests pass with `-D warnings` (the original 31 supervisor,
process-table, and M8 tests preserved plus 12 focused capability-management
and typed-IPC tests).
