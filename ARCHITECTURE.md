# Alphex OS architecture — Linux kernel edition

## Product definition

Alphex is a customized Linux distribution, not a new independent kernel and not a Linux userspace emulator. It ships two editions over one shared Linux base:

- **Desktop:** graphical Alphex workstation.
- **Server:** headless Alphex workload and service host.

Both editions use the same kernel baseline, ABI, Rust system services, Blood policy language, update trust model, ADI provider interfaces and package/runtime registry.

## Layers

1. **Linux kernel:** process scheduling, virtual memory, drivers, filesystems, networking, namespaces, cgroups, seccomp and device isolation. Alphex initially consumes the distribution-supplied kernel and publishes a configuration fragment for required capabilities.
2. **ADI providers:** narrow, explicit adapters for telemetry the Linux kernel already exposes through documented interfaces such as /proc, /sys and selected device APIs. The initial Rust provider reads CPU tick counters from /proc/stat and memory from /proc/meminfo. GPU and storage metrics remain Unknown until implemented.
3. **UPUP:** validates, timestamps and transports approved ADI observations. It does not inspect hidden registers, bypass permissions or act as a physical processor.
4. **AI services:** Rust user-space estimators and workload advisers. AI has no direct kernel authority; privileged operations are checked by normal OS policy and the kernel.
5. **Alphex system services:** Blood updater, app router, desktop/server services, system monitor and workload coordinator.
6. **Applications:** native Linux applications first, with optional compatibility runtimes for selected external formats.

## AI, UPUP and ADI relationship

~~~text
Linux drivers / kernel accounting
        | exposed telemetry only
        v
      ADI provider
        v
   UPUP validation
        v
 Rust AI / workload adviser
        | proposals only
        v
Alphex policy service
        | approved request
        v
Linux kernel enforcement
~~~

AI does not run in privileged kernel context. A model cannot directly set capabilities, load drivers, change kernel parameters or turn off isolation. The policy service requests bounded operations; Linux enforces the resulting controls.

## Blood update chain

Blood 1.0.0 policy -> HTTPS manifest -> Ed25519 verification -> bounded package download -> SHA-256 verification -> staged package. Activation is blocked until signed A/B boot slots, anti-rollback state and recovery are tested. The repository's example key is intentionally unset.

## App runtimes

- Linux ELF, .deb, Flatpak and AppImage use native Linux facilities.
- Windows PE installers/executables use Wine when installed; support is per-application.
- Android APKs use Waydroid when a supported Binder-enabled Linux kernel and graphics/session configuration are present.
- macOS bundles have no general compatibility promise on Linux. Darling is experimental and does not provide universal macOS GUI support. macOS virtualization has separate hardware and licensing constraints.

## Browser

Blood Browser is a Rust host for the native platform WebView (WebKitGTK on Linux). It is not a browser engine written from scratch. Browser security depends on the platform engine's sandboxing, updates and configuration.

## Security boundaries

The kernel remains the authority for process isolation and resource enforcement. The App Router never silently elevates an installer. Blood rejects unsigned or non-HTTPS updates. UPUP rejects impossible telemetry and keeps missing values explicitly Unknown.
