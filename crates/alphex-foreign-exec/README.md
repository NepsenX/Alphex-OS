# alphex-foreign-exec

Host-tested execution **models** for foreign binaries on Alphex OS.

> **Honest scope:** this crate is a safe-Rust (`#![forbid(unsafe_code)]`) host
> model only. It is **not wired into the boot kernel** and **cannot execute
> foreign binaries on hardware or inside the kernel**. It does not map real
> virtual memory, create processes, enter ring 3, or run instructions. There is
> **no Windows or macOS native ABI runtime**, no Wine, no Waydroid/ART, and no
> Android Bionic runtime. All "plans" are plain data structures validated on
> the host, and unsupported targets fail closed with typed errors.

## Modules

### `linux` — static Linux x86-64 ELF64 plan model

Reuses `alphex_compat::linux_loader` through direct rlib linking and adds an
explicit `PT_DYNAMIC` rejection:

- validates ELF64 identity (`EI_CLASS`, little-endian, `ET_EXEC`, `EM_X86_64`);
- rejects `PT_INTERP` and `PT_DYNAMIC` (dynamic linking unsupported);
- rejects misaligned/overlapping/empty/out-of-range segments, address and size
  overflow, file ranges past EOF, `filesz > memsz`, W^X segments (writable +
  executable), out-of-range entry points, and stack/image overlap;
- returns data-only memory segment layout, initial stack image (`argc`, `argv`,
  `envp`, `auxv`), and initial register plan (`RIP` entry, `RSP` stack).

### `syscall` — Linux x86-64 syscall compatibility dispatcher model

- Translates raw Linux x86-64 syscall requests through
  `alphex_linux_abi::translate` into validated `alphex_abi::Syscall` values.
- Validates user buffers against an in-memory `ForeignMemory` model
  (`InMemoryUserSpace` for tests).
- Dispatches to an `AlphexSyscallHost` trait; `MockSyscallHost` models an
  in-memory descriptor table with stdin/stdout/stderr, `open`/`close`,
  `read`/`write`, `getpid`, `exit`/`exit_group`, `sched_yield`, and
  `clock_gettime`.
- Unsupported Linux syscalls fail closed with typed
  `DispatchError::Unsupported { number, name, reason }` and map to Linux
  `-ENOSYS`; malformed arguments map to `-EINVAL`, pointer faults to
  `-EFAULT`, response overflow to `-EOVERFLOW`, and host errno values become
  negative Linux-style `RAX` responses.

### `windows` — PE64 classification/parsing, fail closed

Bounded PE32+ header parser (DOS header, `e_lfanew`, `PE\0\0`, COFF header,
optional header magic `0x20B`, alignments, image size, entry RVA, bounded
section table). Malformed input returns typed `PeError`s. A structurally valid
PE64 **always** fails execution planning:
`UnsupportedKind::WindowsNativeAbi` (or `UnsupportedArchitecture` for
non-x86-64 machines). `alphex_compat` detection/planning is used for
classification.

### `android` — ELF64 Linux-ABI-subset model, fail closed

- Classifies ELF64 vs APK heuristic using `alphex-compat` (honest limitation:
  ELF64 headers do not reliably identify Android, so Android ELF64 is an
  explicit caller target choice).
- Rejects APK input (`AndroidApk`), PIE/`ET_DYN`, `PT_INTERP`, `PT_DYNAMIC`,
  and non-x86-64 machines with typed unsupported errors.
- Static x86-64 ELF64 input is planned via the Linux loader model as an
  Android Linux-ABI-subset model only; this is not a Bionic/ART runtime.

### `macos` — Mach-O classification/parsing, fail closed

Bounded thin 64-bit Mach-O parser (both byte orders, load-command bounds,
`LC_MAIN` entry offset) and universal/fat header parser (32-bit and 64-bit fat
arch entry formats, bounded slice ranges). Malformed input returns typed
`MachOError`s. Every valid Mach-O execution plan **always** fails closed with
`UnsupportedKind::MacOsNativeAbi` (or `UnsupportedArchitecture` for non-x86-64
thin images).

## Verification

Built and tested offline with the direct `rustc` toolchain
(`--edition=2024 -D warnings`), using dependency rlibs built into
`/tmp/foreign-libs`:

- `alphex-abi` rlib compiled cleanly (`--cfg 'feature="std"'`)
- `alphex-compat` rlib compiled cleanly
- `alphex-linux-abi` rlib compiled cleanly
- `alphex-foreign-exec` rlib compiled cleanly with `-D warnings`
- `alphex-foreign-exec` tests: **42 tests passed**, 0 failed (`--test`)

No Cargo, network access, or external dependencies were used. `Cargo.toml`
declares only path dependencies on the three existing local crates.

## Limitations

- Models only: no real address-space mapping, no CPU emulation, no kernel
  integration, no hardware execution of foreign binaries.
- Linux path accepts only static x86-64 `ET_EXEC` ELF64 images; PIE, dynamic
  linking, TLS setup, vDSO, signals, and syscall return-to-user are modeled
  only as data/plan structures.
- Syscall dispatch covers only the Linux syscalls translated by
  `alphex-linux-abi` and only against the in-memory mock host; real kernel
  memory copies and capability enforcement are not implemented here.
- Windows PE64, macOS Mach-O, and Android APK execution are intentionally
  unsupported and fail closed; PE/Mach-O parsing is header-level only.
- Sections/load commands are bounds-checked but no relocation, import
  resolution, or OS loader semantics are implemented.
