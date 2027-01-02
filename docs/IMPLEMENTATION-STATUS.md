# Alphex Implementation Status

**Last updated:** 2027-01-02
**Scope:** Honest snapshot of implemented code vs plan. No claim is made that
Alphex is faster, smaller or more compatible than Windows, Ubuntu, Kali, Kylin,
TOSS, HPE Cray OS or RHEL without named-hardware benchmark evidence.

## Implemented and locally verified

Verified via direct `rustc --edition=2024 --test <crate lib.rs>` (and
`apps/alphex-browser-cli/src/main.rs`) per crate with `-D warnings` (Cargo
workspace builds are not used in this environment because external registry
dependencies are not cached and network access is unavailable). Crates with
path dependencies were built as rlibs into `/tmp/trlibs-all` and linked with
`--extern` for verification (`/tmp/run_all_tests.sh`, `-D warnings` on every
build and test binary).

**Total: 1503 tests passed across 36 test binaries (0 failed) in the M9 baseline; Session 2 added 5 and Session 4 added 9 `alphex-kernel` tests (crate now 143, re-run 2027-01-02; 1517 combined, other suites not re-run in this session).** (M9 update: boot-check grew to 42 tests; M9 kernel integration also fixed a MADT IOAPIC-entry field-offset bug in `alphex-platform::acpi` discovered by testing against real QEMU ACPI tables, with the parser tests/fixture updated accordingly.)

| Component | Files | Verification |
|---|---|---|
| Kernel core (capabilities, scheduler, preemptive scheduler model, process lifecycle model, IPC, paging, syscall dispatcher, memory map, heap, ELF64, VM, user page-table helpers, user virtual-memory model) | `kernel/alphex-kernel/src/*` | `rustc --test -D warnings` → **143 tests passed** (was 129; Session 2 added 5 deterministic `preemptive` tests; Session 4 added 9 `lifecycle` tests: 64-slot fixed process table, monotonic PID allocation with wrap/active-skip, spawn/run/preempt/block/unblock/exit/wait_child/wait_any, zombie slot/PID retention until reap, deterministic lowest-PID `wait_any`, orphan reparenting to kernel and immediate zombie reap, kernel-owned auto-reap, capacity and invalid-transition/error cases; **host-tested models only, not wired into the boot kernel**); `no_std` rlib builds clean with `-D warnings`; earlier `user_mm` tests (29) cover demand-zero anonymous `mmap`, partial `munmap`, `brk`, fork-style COW with frame refcounts, W^X/permission faults, OOM rollback and range validation; audit fixed missing `GRANT` check on capability derive, IPC payload length panic, IPC existence oracle |
| Blood domains parser (`kind kernel\|crypto\|network\|ai`) | `crates/blood-lang/src/domains.rs` | `rustc --test` → 9 tests passed; audit added quote-aware comments, strict scalars/endpoints, duplicate-directive rejection |
| Blood language crate (full) | `crates/blood-lang` | not built offline (external deps `serde`/`sha2`/`ed25519-dalek`/`hex` uncached) |
| Identity/trust store | `crates/alphex-identity/src/lib.rs` | `rustc --test` → 9 tests passed; `NodeId`, encoded keys, fail-closed `TrustStore` (unknown/revoked peers rejected) |
| P2P stack (framing, sessions, replay, assembler) | `crates/alphex-p2p/src/*` | `rustc --test` → 32 tests passed; audit fixed frame loss on malformed header after valid frame |
| Crypto core (SHA-256/512, HMAC, HKDF, ChaCha20, Poly1305, ChaCha20-Poly1305, XChaCha20-Poly1305, BLAKE3, X25519, Ed25519, constant-time equality) | `crates/alphex-crypto/src/*` | `rustc --test -D warnings` → 104 tests passed (91 known-answer/basic tests + 13 deterministic property tests; FIPS 180-4, RFC 4231, RFC 5869, RFC 8439, draft-irtf-cfrg-xchacha, BLAKE3 reference vectors, RFC 7748, RFC 8032); internal constant-time review fixed secret-dependent branches in Ed25519 scalar helpers; deterministic property tests cover streaming splits, AEAD roundtrip/tamper/nonce, X25519 commutativity/clamping/low-order, Ed25519 seeds/verify/mutations, BLAKE3 modes/XOF, no-panic large inputs; **not** a formal side-channel audit and **not** coverage-guided fuzzing |
| Authored crypto benchmark baseline | `benchmarks/crypto_primitives.rs`, `benchmarks/run_crypto.sh`, `benchmarks/CRYPTO-BASELINE.md` | `run_crypto.sh` exit 0 across 16 benchmarks; single-host internal baseline only, no superiority claim, no formal side-channel certification |
| Authenticated encrypted P2P channel | `crates/alphex-secure-channel/src/{lib.rs,framing.rs,trust.rs}` | `rustc --test` (with `--extern alphex_crypto`, `alphex_identity`, `alphex_p2p`) → 66 tests passed; `-D warnings` clean; Ed25519 + X25519 + HKDF-SHA-256 + XChaCha20-Poly1305 handshake/session, bounded frame codec, fail-closed trust verification |
| Framed transport wiring (secure channel + p2p framing + TrustStore + TCP/memory) | `crates/alphex-transport/src/lib.rs` | `rustc --test` (with dependency rlibs) → 28 tests passed; `-D warnings` clean; blocking `TcpTransport` and deterministic `MemoryTransport`, handshake/encrypted frame exchange, trust rejection before signature verification; no async/rekey/TLS |
| Policy evaluator (Blood -> runtime) | `crates/alphex-policy/src/lib.rs` | `rustc --test` → 24 tests passed |
| In-memory VFS with quotas + versioned CRC32 snapshot | `crates/alphex-fs/src/*` | `rustc --test` → 32 tests passed; audit fixed slot-reuse snapshot roundtrip and tree/cycle validation |
| Init/service manager core | `crates/alphex-init/src/lib.rs` | `rustc --test` → 20 tests passed |
| AARI/DSA advisory core | `crates/alphex-aari/src/lib.rs` | `rustc --test` → 18 tests passed |
| App compatibility planner | `crates/alphex-compat/src/lib.rs` | `rustc --test` → 44 tests passed (25 existing + 19 `linux_loader` tests); audit fixed truncated/spoofed ELF/PE header classification bypass |
| Linux x86-64 ELF64 loader plan | `crates/alphex-compat/src/linux_loader.rs` | Pure-safe, dependency-free loader planning: validates static x86-64 `ET_EXEC` ELF64 (headers/PHDR bounds, magic/class/endian/machine/type, entry in executable segment, W^X rejection, alignment/overflow, null-page and `< 0x0000_8000_0000_0000` user bounds, `PT_INTERP` rejection, segment/size caps), sorts page-aligned load mappings with zero-fill info, computes page-aligned `brk_start`, builds deterministic `argc/argv/envp/auxv` stack layout with 16-byte-aligned `RSP` and `InitialRegisters` (`RIP=entry`). **Loader plan only**: no memory mapping, process execution, dynamic linking, Linux syscalls, or binary running; adds 19 tests |
| Network packet parser (IPv4/UDP/TCP/IPv6/checksum) | `crates/alphex-net/src/lib.rs` | `rustc --test` → 33 tests passed |
| HTTP/1.1 + URL parser | `crates/alphex-http/src/lib.rs` | `rustc --test` → 36 tests passed; audit fixed malformed IPv6 literal acceptance and reason-phrase control chars |
| HTML tokenizer + DOM (Blood Browser) | `crates/alphex-html/src/lib.rs` | `rustc --test` → 40 tests passed; audit fixed quadratic attribute dedup |
| CSS parser + selectors + cascade (Blood Browser) | `crates/alphex-css/src/*` | `rustc --test` → 82 tests passed; audit fixed quadratic `!important` stripping and exponential selector backtracking |
| Box-model layout engine (Blood Browser) | `crates/alphex-layout/src/*` | `rustc --test` → 49 tests passed; `-D warnings` clean |
| Software renderer (Blood Browser) | `crates/alphex-render/src/*` | `rustc --test` → 59 tests passed; `-D warnings` clean; 5x7 ASCII + Latin-1/extras bitmap font, framebuffer, clipping, alpha compositing, PPM |
| Browser pipeline (HTML -> CSS -> JS/DOM -> layout -> paint/fonts -> PPM) | `crates/alphex-browser-engine/src/*` | `rustc --test` (with `--extern` rlibs) → 73 tests passed; `-D warnings` clean; `render_page_scripted`/`ScriptedPage` execute inline `<script>` elements in document order against the parsed DOM before CSS/layout/paint with `ScriptLimits` (per-script limits, page-wide total step budget, max scripts); script syntax/runtime/limit errors fail closed with `ScriptRenderError`; external `<script src>` skipped; `HostTree` DOM supports `createElement`/`appendChild`/`removeChild` (move/re-append, cycle/depth/node-limit rejection, stale handles) and `ScriptedPage.title` metadata (initial `<title>` text, updated by `document.title`); paints page/element backgrounds, solid borders (dashed/dotted/double approximated as solid, documented), scalable bitmap text with inherited color/font-size |
| Standalone mini JavaScript engine | `crates/alphex-js/src/*` | `rustc --test -D warnings` → 78 tests passed; `#![forbid(unsafe_code)]`; lexer/parser/tree-walking interpreter with closures, arrows, `this`, `new`, try/catch/finally, arrays/objects/strings/Math/console, configurable `JsLimits` (steps/depth/source/string/array) and `Host` DOM/output API (`getElementById`, `textContent`, `innerText`, `className`, `setAttribute`/`getAttribute`, `createElement`, `appendChild`, `removeChild`, `document.title` get/set, logging capture) wired into `alphex-browser-engine`/CLI; still a subset: no `document.body`/`querySelector`/text nodes/innerHTML, events, timers, network APIs, regex, classes, async, modules, or external script loading |
| Web loader + render CLI | `apps/alphex-browser-cli/src/*` | `rustc --test -D warnings` → 60 tests passed; binary builds `-D warnings` clean; local file/stdin/`http://` fetch (redirects, chunked, limits), inline/linked CSS, inline JavaScript execution enabled by default with `--no-js` and `--max-script-steps N` (1..=100,000,000, default 1,000,000), summary reports executed/error/log counts; script failures exit 1 with no output; smoke-tested inline DOM mutation changes pixels vs `--no-js`; `https://` rejected (no TLS), no cookies/external scripts/images |
| UPUP observation contract | `crates/alphex-upup/src/lib.rs` | `rustc --test` → 7 tests passed; `no_std`; audit fixed zero provider-id acceptance |
| Bounded online AI estimator | `crates/alphex-ai/src/lib.rs` | `rustc --test` → 9 tests passed; `no_std`; audit fixed forecast overflow saturation |
| Linux ADI telemetry adapter | `crates/alphex-linux-adi/src/lib.rs` | `rustc --test` → 7 tests passed; audit hardened `/proc/stat` + `/proc/meminfo` parsing and non-Linux fallback |
| Kernel-core policy primitives (allocation-free `KernelPolicy` parser + default-deny syscall policy + M9 `BOOT_KERNEL_POLICY`) | `crates/alphex-kernel-core/src/{lib.rs,policy.rs}` | `rustc --test -D warnings` → 29 tests passed; `no_std`; parse/default-deny/authorize_syscall/max_user_pages/authorize_user_window/task_count/rules; `BOOT_KERNEL_POLICY` (M9, 36 rules) allows PID 1 `2,6,7,8,17,18`, PID 2 `1..=14` (15/16 denied), PID 3 `1..=16`, `max_user_pages=512`; **wired into the M9 boot kernel** (parsed at boot, enforced after decode/memory validation before dispatch) |
| Shared edition contracts | `crates/alphex-core/src/lib.rs` | `rustc --test` → 2 tests passed; build no longer requires `CARGO_PKG_VERSION` env |
| Boot ELF (M9: `syscall` MSR entry, ACPI boot parse, IPC/capability, mmap/munmap, wait timeout, verified in QEMU/GRUB) | `kernel/alphex-boot/`, `kernel/alphex-boot/BOOT-TEST.md` | ELF64 Multiboot1 image (`build/alphex-kernel.elf`, 1106744 bytes, SHA-256 `a1f75eba6385b66d9fd83548f59bddfb0e24e572bf01cdb7db14222e427a866f`; embedded static user ELFs `build/user-hello.elf` 9040 bytes SHA-256 `c8d136b530e98528fdf4ea6da087d5597712d12fc007a5088795dc316745c56a` and `build/user-second.elf` 8944 bytes SHA-256 `0024463ba8cc4232afb6481c69127adefb7b1cf914b2a39a225ca1fe43935211`) with M3 features (Multiboot1 memory-map parsing, 256 KiB `.bss` heap + `GlobalAlloc` self-test, 8259 PIC remap + PIT ~100 Hz, `int3` breakpoint recovery, timer wait), M4 ring-3 bring-up (7-entry GDT + TSS, DPL=3 `int 0x80` gate), M5 native ABI v1 dispatcher (links `no_std` `alphex-abi`), M6 embedded ELF loading/validation, M7 per-process W^X page tables + round-robin scheduler, M8 (explicit `.bss`/`.ubss` zeroing; Blood kernel policy `ALPHEX_POLICY_OK tasks=3 rules=36 max_user_pages=512`; static `no_std` RAMFS fds 3..=7; `Ready`/`Running`/`Waiting`/`Exited`/`Reaped` with blocking `wait`/reap and frame reclamation; per-process ring-0 stacks + `TSS.rsp0`; IRQ0/PIT timer preemption armed by PID 2's policy-denied `munmap`; user stack top `USER_REGION_END - 8`), and M9 additions: `syscall`/`sysret` MSR fast entry (`EFER.SCE`, `STAR` with GDT user data `0x1B` at index 3 before user code `0x23` at index 4, `LSTAR=0x100146`, `FMASK=TF\|IF`, `KERNEL_GS_BASE` kstack cell; `ALPHEX_SYSCALL_MSR_OK lstar=0x100146`; ring-3 `getpid` from PID 1/2/3 uses the fast path, other traced syscalls stay on `int 0x80`); boot-time ACPI RSDP/RSDT/XSDT/MADT parse through the linked safe `no_std` `alphex-platform::acpi` crate, fail-closed (`ALPHEX_ACPI_FAIL <tag>` + `ALPHEX_KERNEL_PANIC`) with `ALPHEX_ACPI_OK rev=0 tables=5 lapic=0xfee00000 cpus=1` (q35) / `tables=4` (pc), diagnostic only; static per-PID capability tables (8 slots) and 4-slot x 64-byte mailboxes backing `ipc_send`/`ipc_recv`/`cap_grant`/`cap_revoke`/`cap_query` (PID 2 granted IPC `READ\|WRITE\|GRANT\|REVOKE`, PID 3 `READ` only so its `cap_grant` fails with `-1`), logging `ALPHEX_IPC_SEND`/`ALPHEX_IPC_RECV`; eager zero-filled anonymous `mmap`/`munmap` in `[0x300000, 0x310000)` (16-page cap, W^X RWX -> `-22`, OOM rollback, PTE clear + frame return, no demand paging/COW/`brk`); `wait` timeout expiry via IRQ0 (deferred waiter resumed with `-110` `ETIMEDOUT`, `SCHED_SWITCH reason=timeout`, `ALPHEX_WAIT_TIMEOUT`, deferred `SYSCALL_RETURN`) while the long wait still completes through `WAIT_OK`; stacks `SYSCALL_STACK` 32 KiB and `KSTACK_P2`/`KSTACK_P3` 24 KiB each (reduced from 32 KiB to keep `.bss` below 2 MiB so `.utext` stays at `0x200000`), `sp0=0x1b5120`/`0x1bb120`; `.bss` `0x12e000..0x1fc270`, heap `0x1bc000..0x1fc000`, PML4/PDPT/PD `0x12e000..0x131000`; ELF CR3s `0x135000` (PID 2) / `0x14b000` (PID 3). **Booted in QEMU 8.2.2 + GRUB2 Multiboot1 (`q35` and `pc`, TCG)**: `/tmp/m9-serial-q35.log` (20816 bytes, 623 lines, SHA-256 `cf3b0a218adb18b3610986b56dd6dc9ddf4b80d1780ac3fec82435e6d6559269`) and `/tmp/m9-serial-pc.log` (20048 bytes, 599 lines, SHA-256 `8d2704a74793b96a03308a0781c52351f478919590c30078bd64a1682311a220`) show the M9 boot prefix, exact 56-syscall trace (`seq=1..=56`; seq 8/54/56 no return, seq 52 return deferred after `WAIT_OK`), 2 ELF loads (`bytes=2140`/`1807`, 2 segments each), 2 `KSTACK_LOAD` records, 3 `ProcessExit`/`UserExit` all code 0, 9 scheduler switches + 9 non-preempt CR3 switches (preemption pairs may appear anywhere inside the allowed region), 1 policy deny `(2,16)` at seq 32, timing-dependent preemption pairs only after seq 32 return and before seq 52 entry (q35 225 pairs: 112x2->3 + 113x3->2; pc 213 pairs: 106x2->3 + 107x3->2), `WAIT_TIMEOUT waiter=2 child=3` and `WAIT_OK waiter=2 child=3 status=0`, 2 frame reclaims `(3,22,22)`/`(2,22,44)`, and `ALPHEX_SCHED_IDLE`; `alphex-boot-check` reports 12/12 image checks, all 49 markers, and accepts both logs. Limits: preemption is still armed only by the built-in PID 2 `munmap` denial and round-robins PID 2/PID 3 only; PID 1 still runs on the coarse boot 2 MiB user page with the shared initial stack; frames only from the fixed 96-frame pool (max 32 recorded per process); no demand paging/COW/`brk`, no `mprotect`/file mappings, anonymous `mmap` capped at 16 pages; IPC/capability model fixed to PID 2/PID 3, non-blocking 64-byte mailboxes, no general object table/signals/restartable waits; no persistent filesystem wired to the kernel; `syscall` fast path only boot-verified for zero-argument `getpid` (no buffer syscall or fault test through it); ACPI parsed diagnostically only (no IOAPIC/LAPIC/AP startup), no UEFI handoff, drivers, SMP, or Linux/Windows/Android/macOS binary execution; the realtime `clock` reads the CMOS RTC synchronously (bounded UIP wait, no NMI/RTC interrupts/timezone/NTP/cross-core locking; boot exercises the CMOS read/decode path fail-closed, the ring-3 Realtime return path is not separately traced by boot-check); M8/M7/M6/M5/M4/M3/M2 records retained in `BOOT-TEST.md` |
| Boot image static + serial log checker | `crates/alphex-boot-check/src/*` | `rustc --test -D warnings` → 42 tests passed (was 41; updated to the M9 contract with new tests for M9 MSR/ACPI/IPC/timeout records); pure-Rust ELF64/Multiboot1 parser and serial-log validator; checks W^X segments, load addresses >= 1 MiB, entry in executable segment, Multiboot1 header/checksum/flags within first 8 KiB, long-mode symbols/instruction encodings, `.bss` page-table/stack/heap layout (NOBITS `.bss` containing the 12 KiB aligned page tables, the bootstrap stack, the three ring-0 stacks and the 256 KiB aligned `alphex_heap`), 49 embedded markers, exact M9 boot prefix (`ALPHEX_SYSCALL_MSR_OK lstar` non-zero, `ALPHEX_BOOT`, memory map, heap, `ALPHEX_POLICY_OK tasks=3 rules=36 max_user_pages=512`, `ALPHEX_RAMFS_OK files=0 handles=0`, `ALPHEX_ACPI_OK rev<=2` with non-zero tables/lapic/cpus, breakpoint, timer, `BOOT_OK`, `USER_ENTER`), exact 56-syscall trace (`seq=1..=56`, expected `(nr, ret)`, `cpl=3`, no return line for seq 8/54/56, deferred return of seq 52 after `WAIT_OK`, fast-path getpid 1/2/3, IPC send/receive, capability values, mmap `3145728` / RWX `-22` / munmap `0`, wait timeout `-110`), two ELF loads (`pid=2` entry `0x200000`, `bytes=2140`, CR3 `0x135000`; `pid=3` `bytes=1807`, CR3 `0x14b000`), two `KSTACK_LOAD` records (`sp0=0x1b5120`/`0x1bb120`), `WX_PAGING active=1`, `ELF_ENTER pid=2`, nine `SCHED_SWITCH` records and nine non-preempt `CR3_SWITCH` records, one policy deny `(2,16)`, timing-dependent `ALPHEX_PREEMPT`/`ALPHEX_CR3_SWITCH` pairs only between the seq 32 return and seq 52 entry (each pair adjacent, both directions, at least two pairs), `WAIT_TIMEOUT`/`WAIT_OK`, frame reclaims `(3,22,22)`/`(2,22,44)`, three `PROCESS_EXIT`/`USER_EXIT code=0` records `[(1,0),(3,0),(2,0)]`, payload markers (`P2_A/B/C`, `P3_A/B/C`, `P2_TIMEOUT_OK`, `P2_FS_OK`, `P3_FS_OK`, `P2_SPIN`, `P3_SPIN`, `P2_WAIT_OK`), `ALPHEX_SCHED_IDLE`, and rejects extra/unexpected lines, denied syscalls at wrong points, wrong cpl/return/pid/bytes/exit code, missing markers, load failures, exceptions/panics/bad magic; binary `alphex-boot-check <elf> [serial.log]` exits 0 on valid input and 1 on a tampered log |
| Native syscall ABI v1 | `crates/alphex-abi/src/*`, `kernel/abi/syscall.md` | `rustc --test -D warnings` → 28 tests passed; dependency-free, `#![forbid(unsafe_code)]`; builds as `no_std` rlib for the kernel (`std` feature only for host/tests); syscall numbers 1..18, Linux-errno-matching error type (incl. `AbiError::Fault` → `EFAULT`), flags/rights/prot/map/clock types, 56-byte LE request / 8-byte response encoding, user-range/pointer/buffer validation and `UserMemory` trait; spec matches implementation. **Wired into `kernel/alphex-boot` M5–M9** via the `int 0x80` dispatcher and the M9 `syscall`/`sysret` fast entry (see boot row); all 18 ABI numbers have boot-kernel dispatch in M9 (policy still restricts per-PID allow lists) |
| Linux x86-64 syscall translation | `crates/alphex-linux-abi/src/*`, `README.md` | `rustc --test -D warnings` → 49 tests passed (was 30; added `UnsupportedReason` categories, `TranslateError::Unsupported { number, name, reason }`, `unsupported_reason(number)`, explicit fail-closed classifications for stat/fstat/mprotect/brk/prctl/clone/execve/wait4/sockets etc.); translates Linux nr 0/1/2/3/9/11/24/39/60/228/231/257 to `alphex-abi`, re-validating translated requests; flags translated/rejected explicitly; typed `Unsupported`/`InvalidArgument`/`Fault` errors and Linux errno mapping. Model layer only; not wired into kernel/user mode and cannot execute Linux binaries |
| Release integrity tooling (manifest/SBOM/signature) | `crates/alphex-release/src/*`, `README.md` | `rustc --test -D warnings` → 28 tests passed; dependency-free except `alphex-crypto`; `#![forbid(unsafe_code)]`; sorted canonical SHA-256 file manifests (`ALPHEX-MANIFEST-V1`), deterministic file-level CycloneDX-like SBOM (optional explicit RFC 3339 timestamp), detached Ed25519 signatures over manifest digest (`ALPHEX-SIG-V1`), strict verification with typed mismatches, CLI `manifest/sbom/sign/verify/hash`; security audit hardened `hash_file` with Linux/Android `O_NOFOLLOW | O_NONBLOCK` open + descriptor metadata re-check after hashing, re-validated directories before scanning, refused `sign` output overwriting key/manifest paths, and CLI manifest/SBOM/sign outputs now write via a same-directory `create_new` temp file + sync + atomic rename so an existing output symlink is replaced rather than followed (temp cleaned on failure); smoke-tested manifest/sbom/sign/verify ok (exit 0), tampered file detected (exit 1). Residual limits: directory traversal still path-based (symlink-swap check-to-use race on intermediate dirs), non-regular outputs fail rename only where the platform refuses replacement, concurrent same-mtime/mode in-place rewrite is best-effort; no PKI/key management, file-level SBOM only, CLI reads raw seed from local file |
| Policy-gated system supervisor model | `crates/alphex-system/src/*`, `README.md` | `rustc --test -D warnings` → 43 tests passed (was 31; added 12 follow-up tests for bounded capability grant/revoke/query with privilege-escalation denial, typed IPC try_send/try_recv/poll with queue/payload caps and authorization-first errors, audit records); `#![forbid(unsafe_code)]`; composes `alphex-policy` (deny-by-default Blood policy + explicit IPC allowlist), `alphex-init` (lifecycle), `alphex-fs` (per-service workspace + `storage_bytes` quota), `alphex-kernel-core` (requested/granted capabilities, budgets), bounded IPC queues (64 msgs, 64 KiB payload), bounded immutable audit log (512 entries + drop counter); `from_blood_source` parses kernel domain policy; security audit fixed dependency capability bypass so each started service/dependency is authorized from its own runtime grant (not the requester's grant). Wait/reap/frame accounting and the new IPC/capability endpoints are host-tested supervisor models: this crate is **not** linked into the boot kernel (the boot kernel has its own minimal scheduler/wait/reclaim implementation), spawns no OS processes, provides no real sockets/blocking wakeups, and provides no OS-level isolation |
| No-heap ram filesystem model + M8 syscall backend | `crates/alphex-ramfs/src/lib.rs`, `README.md` | `rustc --test -D warnings` → 36 tests passed (was 32; added M8 `stat_handle`/`FileStat::encode_abi` tests); `#![forbid(unsafe_code)]`, `no_std` outside tests, no heap allocation (fixed storage: 16 files, 128-byte paths, 4096-byte files, 16 open handles); path validation, create/write/read/truncate/remove/exists/stat/list, open/read_handle/write_handle/seek_handle/close_handle, stale-handle invalidation, and 32-byte `FileStat::encode_abi` (documented as Alphex ABI layout, not Linux `struct stat`). **Wired into the M8 boot kernel** as a static `RamFs` backing per-process fds 3..7 for `open`/`close`/`stat`/`read`/`write`; still single-threaded, volatile, no symlinks/permissions/timestamps/persistence and no VFS layer |
| CMOS RTC decoder (safe `no_std`) | `crates/alphex-rtc/src/lib.rs`, `README.md` | `rustc --test -D warnings` → 14 tests passed; `#![forbid(unsafe_code)]`; BCD/binary, 12/24-hour, optional century with 2000 fallback, calendar/leap-year validation, Unix seconds, 16-byte ABI clock record; wired into `kernel/alphex-boot` boot check + `clock(Realtime)` (boot CMOS read/decode exercised in QEMU; ring-3 Realtime return path not separately traced by boot-check); no port I/O/NMI/timezone/NTP/locking |
| Persistent block-backed filesystem model | `crates/alphex-persist-fs/src/{lib.rs,tests.rs}`, `README.md` | `rustc --test -D warnings` → 62 tests passed; `#![forbid(unsafe_code)]`, `no_std` outside tests, no heap allocation; `BlockDevice` 4096-byte block trait, little-endian superblock + 8-entry file table, CRC32 superblock/per-file integrity, free-block accounting, format/mount/create/write/read/truncate/remove/list/stat/flush, host tests for remount persistence, corruption/full-disk/bounds. **Model crate only, not wired into boot kernel/VFS**; single-threaded, fixed caps (8 files, 48-byte paths, 64 KiB files, 2–512 blocks), no permissions/timestamps/directories, no journaling/crash atomicity |
| Platform/firmware/virtio models (safe `no_std`) | `crates/alphex-platform/src/*.rs`, `README.md` | `rustc --test -D warnings` → 80 tests passed; `#![forbid(unsafe_code)]`, `no_std` outside tests, dependency-free; ACPI RSDP v1/v2 + RSDT/XSDT + MADT (LAPIC/IOAPIC/ISO/override, checksum/length/bounds/overflow rejection), UEFI memory-map descriptor parsing/classification by stride, APIC timer divisor/frequency checked math + IPI target/vector/xAPIC/x2APIC encoding, MADT SMP topology summary, virtio split virtqueue layout/ring/chain validation with cycle/depth/bounds checks. **ACPI parser linked into the M9 boot kernel** as a `no_std` rlib for boot-time RSDP/RSDT/XSDT/MADT parsing (fail-closed; diagnostic log only, no IOAPIC/LAPIC programming); M9 integration fixed a MADT IOAPIC-record field-offset bug (address at offset 4, GSI base at offset 8) and updated the parser test helper + `smp` test fixture. UEFI/APIC/SMP/virtio remain **host-tested models only**; no MMIO/port I/O/DMA/AP startup/virtio negotiation/indirect descriptors/packed queue, UEFI handoff absent (Multiboot1/BIOS only) |
| Foreign binary execution models (Linux ELF64 plan + syscall dispatcher; PE64/Mach-O/Android fail-closed) | `crates/alphex-foreign-exec/src/*`, `README.md` | `rustc --test -D warnings` (with `alphex-abi`/`alphex-compat`/`alphex-linux-abi` rlibs) → 42 tests passed; `#![forbid(unsafe_code)]`; static Linux x86-64 ELF64 execution plan (segments/stack/argv/envp/auxv/registers, `PT_INTERP`+`PT_DYNAMIC` rejection, W^X/overflow/overlap checks reusing `alphex_compat::linux_loader`), Linux x86-64 syscall dispatcher translating through `alphex-linux-abi` into `alphex-abi` requests against a mock `AlphexSyscallHost` with `-ENOSYS`/`-EINVAL`/`-EFAULT`/`-EOVERFLOW` mapping, bounded PE64/Mach-O (thin+fat)/Android parsers that always fail execution closed with typed unsupported errors. **Host-tested models only, not wired into the boot kernel; no Windows/macOS/Android native ABI runtime; cannot execute foreign binaries** |
| Kernel primitive benchmarks | `benchmarks/kernel_primitives.rs`, `benchmarks/run.sh`, `benchmarks/BASELINE.md`, `benchmarks/CRYPTO-BASELINE.md` | `run.sh` / `run_crypto.sh` (16 crypto benchmarks) exited 0 on 2026-12-31/2027-01-01 captures; single-host internal baselines only, no superiority claim, no formal side-channel audit, not re-run in this session |
| Track B (Alphex on Linux) build preflight + rootfs manifest | `scripts/check-linux-build.sh`, `scripts/build-alphex-rootfs.sh`, `docs/TRACK-B-LINUX-HIGH-END.md` | Preflight (2027-01-02) **blocked**: `blockers=2` (`debootstrap` missing; no Cargo registry cache/`vendor/`), `warnings=4`, passwordless sudo available (invoke builder via `sudo`), Docker socket accessible, default `OUT_DIR` on `/home` tight (~420 MiB), `/tmp` scratch ~29 GiB PASS. Rootfs builder supports `ALPHEX_OUT_DIR`/`ALPHEX_MIN_FREE_MIB` and emits `alphex-<arch>-rootfs.manifest.txt` (archive/package/binary SHA-256 hashes, added in `219dcba`). Rootfs build **not run**; no bootable installer/disk image; kernel config fragment unverified against a built kernel; profiles unpackaged. See `ALPHEX-RELEASE-STATUS.md` §Track B |
| Blood CLI domain check | `apps/blood-cli/src/main.rs` | validated with stubbed `blood_lang`; full crate deps not fetched |
| Master plan + ADRs | `docs/ALPHEX-MASTER-PLAN.md`, `docs/adr/` | documented; dual-track strategy in ADR-0004/0005 |

## Audit hardening summary

Independent audit passes over the existing crates fixed:

- **M9 kernel integration (2027-01-02):** boot-time ACPI parsing through
  `alphex-platform::acpi` uncovered that the MADT IOAPIC record parser read
  the GSI base from offset 4 and the MMIO address from offset 8; per the ACPI
  specification (and QEMU's tables) the 32-bit IOAPIC address is at offset 4
  and the 32-bit GSI base at offset 8. The parser and its test helper were
  fixed and the `alphex-platform` suite (80 tests) re-run clean. The new M9
  kernel paths (MSR syscall/sysret stub and GDT selector order, boot ACPI
  fail-closed flow, per-PID capability/mailbox backends, eager anonymous
  mmap/munmap validation and rollback, wait-timeout IRQ path) were exercised
  in QEMU serial logs and reviewed internally; no bug requiring a further fix
  was found. This is an internal review, not a formal audit.

- **Post-M8 additions (2027-01-02):** an internal audit of `alphex-rtc`
  (+ kernel CMOS wiring), `alphex-persist-fs`, `alphex-platform`,
  `alphex-system` (IPC/capability endpoints) and `kernel/alphex-kernel`
  `user_mm` reviewed bounds/overflow/panic paths, privilege-escalation and
  existence-oracle ordering, COW refcount rollback and OOM atomicity,
  checked arithmetic in the ACPI/UEFI/virtio parsers, and the 12-hour
  BCD/century/leap-year/Unix conversion paths. No correctness or security
  bug requiring a fix was found; all risky indexing uses checked `.get()`
  or pre-validated bounds, mutations are validate-then-apply (atomic on
  error), and no `unsafe` exists outside the documented kernel port-I/O
  helpers. This is an internal review, not a formal audit or
  certification.

- **Kernel:** capability derive now requires `Rights::GRANT` on the source;
  manually constructed IPC messages with oversized `len` clamp instead of
  panicking; `IpcSend` checks `Rights::WRITE` before probing target task
  existence (removes an existence oracle).
- **Compat:** ELF64 requires a full 64-byte header with `EI_DATA == LSB`;
  PE requires a full 24-byte signature + COFF header before arch detection,
  preventing truncated-header architecture spoofing from being allowed.
- **FS snapshot:** valid snapshots with slot-reused `child_id < parent_id`
  round-trip; decode validates parent links, cycles, missing parents and
  root-disconnected nodes; encode checks every live node reaches the root.
- **P2P assembler:** malformed header no longer discards previously parsed
  valid frames in the same chunk.
- **HTTP:** strict IPv6 literal validation; reason phrases reject control
  characters (HTAB allowed).
- **HTML/CSS DoS:** linear-time attribute dedup, linear-time `!important`
  stripping, and memoized selector matching (no exponential backtracking on
  cyclic parent chains).
- **UPUP/AI/ADI/domains:** zero provider-id rejected; forecast overflow
  saturates instead of reporting zero; `/proc` parsers reject malformed
  values and use `MemFree+Buffers+Cached` fallback when `MemAvailable` is
  absent; non-Linux ADI validates snapshots; Blood domain parser uses
  quote-aware comments, strict scalars/endpoints and rejects duplicate
  singleton directives.
- **Crypto:** internal constant-time review removed secret-dependent branches
  in Ed25519 scalar helpers and hardened equality comparison; deterministic
  property tests added. Not a formal audit.
- **Release tooling (security pass):** `hash_file` now opens with
  `O_NOFOLLOW | O_NONBLOCK` on Linux/Android, rejects non-regular files from
  the opened descriptor, re-checks size/mtime/mode after hashing, and
  `walk_dir` re-validates directories before scanning; `sign` refuses output
  paths resolving to the key or manifest; CLI manifest/SBOM/sign outputs are
  written atomically via `create_new` temp file + sync + rename, replacing an
  existing output symlink entry without writing through it. Regression tests
  added (28 tests).
- **System supervisor (security pass):** fixed dependency capability bypass;
  each service and each dependency is now authorized against its own granted
  capabilities before lifecycle start. Regression tests added (24 tests after
  M7 bounded process-table/scheduler expansion).
- **Kernel M4/M5/M6/M7 (internal verification):** ring-3 user page requires USER
  at PML4/PDPT while PD[0] keeps the kernel supervisor-only; syscall handler
  enforces `CPL=3`, uses the `no_std` `alphex-abi` decoder and active-CR3
  `KernelUserMemory` validation (PRESENT+USER at every level, 4 KiB and boot
  2 MiB leaves, leaf read/write/execute permissions; writes to RX/R+NX user
  pages return `EFAULT`); the M7 loader validates type/bounds/alignment/
  overlap/W^X before allocating per-process PML4/PDPT/PD/PT tables and frames
  from a static 96-frame zeroing pool, maps code RX, rodata R+NX, stack
  RW+NX (EFER.NXE enabled), checks the entry leaf is executable and not
  writable, and logs CR3 switches; scheduler switches CR3 together with the
  saved 20-qword frame context. Limits: PID 1 runs on the boot 2 MiB user
  page before W^X tables activate; the TSS syscall stack is shared; no
  formal kernel security audit or user-mode privilege-escalation test has
  been performed.


## Not yet implemented / known limitations

- **Kernel image is still bring-up only (M9):** serial output, GDT/IDT,
  1 GiB identity paging, Multiboot1 memory-map parsing, 256 KiB static heap
  with self-test, PIC/PIT IRQs, breakpoint recovery, a 7-entry GDT + TSS,
  minimal ring-3 execution, a native ABI v1 dispatcher (`int 0x80` plus the
  M9 `syscall`/`sysret` fast entry) for `read`/`write`/`open`/`close`/
  `stat`/`getpid`/`exit`/`yield`/`wait`/`ipc_send`/`ipc_recv`/`cap_grant`/
  `cap_revoke`/`cap_query`/`mmap`/`munmap`/`clock`/`debug_log`, embedded
  static ELF loading, per-process page tables with 4 KiB W^X/NX mappings,
  cooperative round-robin scheduling, Blood kernel policy, static RAMFS,
  blocking `wait` with timeout expiry/reap, frame reclamation, per-process
  kernel/TSS stacks, timer preemption (armed only by PID 2's denied
  `munmap`), boot ACPI parse, fixed-single-core IPC/capability backends, and
  eager anonymous `mmap`/`munmap` exist in `kernel/alphex-boot` and were
  booted in QEMU. Still missing from the image: general-purpose preemptive
  scheduling/time-slice accounting/priorities, demand paging/COW/`brk`,
  `mprotect`/file-backed mappings, page-fault-driven handling, more than 16
  anonymous `mmap` pages, persistent filesystem backing, general capability
  objects/signals/blocking IPC/restartable waits, buffer-carrying syscalls
  or fault tests through `syscall`, APIC/IOAPIC programming, UEFI handoff,
  drivers, SMP, and realtime/NTP integration. M9 limits: only two embedded
  static ELF layouts from a fixed 96-frame pool with no argv/envp/fork/exec;
  PID 1 runs on the coarse 2 MiB boot user page with the shared initial
  stack; the `syscall` fast path is only boot-verified for zero-argument
  `getpid`; the host-testable `alphex-kernel` crate's other modules (only
  `elf` and `uservm` are linked) are not wired into the image.
- **Boot test scope:** M9 was verified on QEMU 8.2.2 TCG (`q35`/`pc`) via
  GRUB2 Multiboot1 (`BOOT-TEST.md`); not tested on physical hardware, UEFI,
  KVM acceleration, SMP, exception handlers other than the `#BP` probe,
  ring-3 I/O permission enforcement, buffer syscalls through `syscall`,
  interrupt/heap stress, malformed-ELF/syscall fuzzing, bad-pointer races
  across CR3 switches, user page-fault handling, general preemptive
  scheduling, or adversarial process isolation (e.g. attempts to read another
  process's physical frames). QEMU/GRUB tooling lives only in `/tmp` and is
  not committed or system-installed. The `alphex-boot-check` serial contract
  accepts the M9 logs only; older M8/M7/... logs are kept in `BOOT-TEST.md`
  as historical records.
- **Crypto:** not a formal side-channel audit; safe-Rust constant-time
  behavior is not assembly-verified; no secret zeroization; no SIMD/parallel
  acceleration; property tests are deterministic, not coverage-guided
  fuzzing. Production use requires independently audited crates. The
  `benchmarks/CRYPTO-BASELINE.md` numbers are single-host internal baseline
  values only.
- **Secure channel/transport:** wired through `alphex-transport` with
  blocking `TcpTransport` and in-memory `MemoryTransport`, including
  `alphex-p2p` framing and `alphex-identity` TrustStore; not wired to kernel
  sockets or NIC drivers; no async runtime, TLS, rekeying, session
  resumption, or graceful close; protocol not formally audited; callers must
  supply fresh secure randomness.
- **Blood Browser:** inline JS (`alphex-js`, 78 tests) runs against a DOM
  subset before CSS/layout/paint in `alphex-browser-engine` (73 tests) and
  the CLI (60 tests), with a page-wide step budget and fail-closed errors;
  `createElement`/`appendChild`/`removeChild` and `document.title` metadata
  (not synced back to the `<title>` node or surfaced by the CLI) exist.
  Limits: no `document.body`, `querySelector`, text nodes, `innerHTML`,
  events, timers, network APIs, external `<script src>` fetching, regex,
  classes, async, modules, or browser storage; no images, gradients,
  shadows, text decorations, or real web font files; dashed/dotted/double
  borders paint solid; border color is one resolved color per box; font is
  bitmap (ASCII + Latin-1 + selected Unicode); no float/flex/grid layout. CLI
  fetches plain HTTP only (no TLS), no cookies.
- **Blood policy enforcement daemon in kernel/services:** `alphex-system` is
  an in-process policy-gated supervisor model (43 tests, including bounded
  process table/round-robin scheduler simulation and M8 `Reaped`/wait/reap/
  frame-accounting helpers); it is not linked into the boot kernel, spawns no
  OS processes, and provides no OS-level isolation. In contrast,
  `alphex-kernel-core` policy (29 tests, 36-rule `BOOT_KERNEL_POLICY`),
  `alphex-ramfs` (36 tests), and the ACPI parser of `alphex-platform`
  (80 tests) are `no_std` models now **wired into the M9 boot kernel**
  (policy parsed/enforced at boot and syscall dispatch; static RAMFS backing
  per-process fds 3..=7; ACPI parsed at boot for diagnostics). The boot kernel
  additionally has its own fixed per-PID IPC/capability backends; it is not
  linked to `alphex-system`. Kernel policy still has no daemon, dynamic policy
  reload, general per-object capability object manager, or formal audit;
  `max_user_pages` is parsed/logged but mappings remain the fixed 512-page
  window (anonymous `mmap` is capped at 16 pages).
- **Drivers and real storage/network transport** (virtio, block/network
  devices, filesystem persistence)
- **Compatibility layers:** `alphex-compat` is a decision planner plus a
  static ELF64 loader *plan* (`linux_loader.rs`; rejects dynamic `PT_INTERP`,
  maps nothing, spawns nothing), `alphex-abi` is the native syscall contract
  now linked into the M5–M9 kernel image, and `alphex-linux-abi` translates
  a subset of Linux x86-64 syscalls into that contract and classifies
  unsupported numbers with typed reasons (49 tests; model layer only, not
  wired into kernel/user mode). The M9 kernel loader uses
  `alphex_kernel::elf::parse_elf64` plus `alphex_kernel::uservm` for its two
  embedded static user ELFs, not the `linux_loader.rs` plan. There is no
  Linux binary execution, no Windows / Android / macOS syscall translation or
  binary execution, and the kernel ring-3 programs do not use
  `alphex-linux-abi`.

- **AARI/UPUP/DSA production integration and trained models**
- **Release engineering:** `alphex-release` provides manifest/SBOM/Ed25519
  signing tooling (28 tests, CLI smoke-tested), but no signed release
  artifacts/provenance have been produced, and there is no PKI/key management,
  transparency log, reproducible-build verification, or hardware
  qualification. Residual race limits: path-based directory scan, atomic
  same-directory temp+rename CLI outputs (existing symlink replaced, not
  followed; intermediate directory symlink-swap race remains), and
  best-effort concurrent modification detection.

- **Full workspace Cargo build:** not verified offline because
  `blood-lang`/`desktop`/`bloodd` dependencies (`serde`, `sha2`,
  `ed25519-dalek`, `hex`, `eframe`, `reqwest`, etc.) are not cached.

## High-end OS gap

The native M9 kernel is a bring-up prototype, not a usable high-end OS for
coding, authorized security work, gaming, daily work, LLM serving, or AGI
hosting. No general process creation, persistent filesystem, network stack,
display/GPU/audio/input drivers, shell/toolchain/libc, Linux binary runtime,
accelerator support, or LLM runtime exists; AGI is not a capability this
project can claim. See [`SUPER-OS-ROADMAP.md`](SUPER-OS-ROADMAP.md) for the
capability matrix, required architecture, and staged native-kernel program
K10–K20.

## Comparison / superiority rule

Current repository state cannot support any superiority claim over another OS.
See `benchmarks/README.md` for the reproducible benchmark protocol,
`benchmarks/BASELINE.md` and `benchmarks/CRYPTO-BASELINE.md` for internal
single-host baselines, and `docs/ALPHEX-MASTER-PLAN.md` for acceptance gates.
Future comparisons require the same named hardware, same workload, raw logs,
medians/p95 and failure cases.
