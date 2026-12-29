# Alphex Server OS 1.0 Foundation

Alphex Server OS is the headless edition of Alphex. It shares the portable core with Desktop OS and selects the server operating profile instead of the visual desktop profile.

## Current state

The current executable is a profile and resource-contract smoke test. It is not a running daemon, complete server user space, browser runtime or bootable native Server OS.

    make build/alphex-server
    build/alphex-server --self-test
    build/alphex-server --version

## Deployment targets

1. Native Server OS: boots a Linux kernel and a headless root filesystem on supported server hardware. The bootable image is not implemented yet.
2. Browser-hosted Server Runtime: the intended compatible core is compiled to WebAssembly and executed by the Service Worker on PC and mobile browsers. The implementation is not present yet and must respect browser lifecycle, storage and networking restrictions.

There is no separate Mobile OS edition. Browser support is a deployment mode of Server OS.

## Resource design targets

- 128 MiB RAM target for the constrained system profile.
- 200 MiB persistent native system-image target.
- No required GPU.
- Browser execution must checkpoint state and recover after Service Worker termination.

These are targets, not certified whole-OS measurements.
