# Application and driver compatibility

## Device drivers

Linux in-tree drivers are written against Linux internal APIs. Those interfaces are not a stable kernel-driver ABI. Alphex therefore defines its own Alphex Driver Interface (ADI).

Possible reuse paths, each subject to review:

- Port a driver to ADI, preserving original license and notices.
- Build a narrow adapter around a portable protocol implementation.
- Reuse the hardware specification and write a native driver.
- Run an isolated Linux compatibility environment for hardware that cannot yet be supported natively.

Do not link Linux kernel drivers directly into the Alphex kernel without a reviewed API adapter and tests.

## Application runtimes

The application compatibility layer is a set of isolated runtimes, not one magic executable loader:

- Linux user-space: ELF + selected Linux syscall compatibility.
- Windows: Wine-like API translation, or a full guest VM when application compatibility requires it.
- Android: ART/AOSP userspace with Android framework and Binder-compatible services; device and graphics support is a separate requirement.
- macOS: a limited research runtime or a properly licensed guest environment on supported Apple hardware. Broad macOS GUI compatibility is not promised.
- Portable apps: a WebAssembly/WASI-oriented Alphex package target for supported workloads.

A single App Hub may inspect a package and choose the best available runtime. It must show which runtime is used, whether the app is native/emulated/virtualized, required permissions and known compatibility gaps.

## Security

Each compatibility runtime runs with its own identity, filesystem view, process limits, device grants and network policy. Imported applications do not receive host administrator rights by default.
