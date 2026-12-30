# Alphex Native ABI and Linux Compatibility ABI

Alphex defines its own native ABI. It does not make internal kernel functions part of the application ABI.

## Native application ABI

The first native ABI will define:

- ELF64 executable and shared-object loading.
- Process/thread creation and exit.
- Virtual memory mappings.
- File descriptors and file operations.
- Signals and synchronization primitives.
- IPC and capability handles.
- Network sockets.
- Clock, timer and event interfaces.
- Stable error codes and version negotiation.

The application ABI must be documented, versioned and covered by compatibility tests before third-party apps depend on it.

## Linux compatibility ABI

A separate compatibility subsystem will translate a tested subset of Linux user-space calls into Alphex kernel operations. It will be expanded by evidence from real application traces, not by claiming that every Linux syscall is already supported.

A useful compatibility target needs more than a syscall table. It also needs ELF loading, thread semantics, futex-like synchronization, signals, virtual memory behavior, file and socket semantics, expected pseudo-filesystems, ioctl handling and library/runtime behavior.

## Policy

- Native Alphex ABI and Linux compatibility ABI are distinct.
- A compatibility bug must not weaken kernel capabilities or isolation.
- Unsupported calls fail clearly and are logged in a developer-readable way.
- Kernel-internal interfaces may change without breaking native applications.
- An application compatibility result is recorded per architecture, app version and runtime build.
