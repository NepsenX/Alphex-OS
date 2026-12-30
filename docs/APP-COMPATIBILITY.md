# Alphex application compatibility

## Compatibility policy

Alphex is Linux-based. Native Linux applications are the first-class platform. Other formats are routed to their own runtime where one exists. **Installable does not mean universally runnable**: runtime coverage, CPU architecture, graphics APIs, system services and the individual app all matter.

## Format matrix

| Format | Install / run path | Status |
|---|---|---|
| Linux ELF | Native Linux ABI | First-class |
| .deb | APT/dpkg | First-class on Debian-based Alphex |
| Flatpak / Flatpakref | Flatpak | Optional runtime |
| AppImage | Native Linux userspace | App-dependent |
| Windows .exe / .msi | Wine | Optional; application-specific |
| Android .apk | Waydroid / Android framework | Optional; requires supported kernel/session |
| macOS .app / .dmg | Darling research path only | Experimental; no general GUI compatibility promise |

## Kernel and runtime requirements

### Linux

The distro supplies a Linux kernel and normal Linux userspace libraries. App packages must match a supported CPU architecture and dependency set.

### Windows

Wine maps parts of the Windows API to Linux. It does not implement every Windows feature or guarantee all applications work. Games and applications that depend on kernel drivers, DRM, anti-cheat, unusual graphics APIs or proprietary device services may fail. Wine is optional and is not installed by the minimal image builder by default.

### Android

Waydroid provides an Android userspace in a container-like environment. It needs a compatible kernel with Binder support, graphics integration, namespaces and a supported compositor/session. Installing an APK does not guarantee Google Play services, DRM or hardware-specific APIs.

### macOS

A macOS application bundle depends on Apple frameworks, signing, system services and sometimes Apple-specific hardware or GPU interfaces. Darling is an experimental compatibility project, not a full macOS implementation. Alphex will not claim universal macOS app installation or execution. Any future support must be validated per application and must respect Apple's licensing and hardware restrictions.

## Alphex App Router

alphex-app install FILE chooses only a known installer route:
- .deb via authenticated APT elevation.
- Flatpak package/ref through Flatpak.
- APK through Waydroid.
- EXE/MSI through Wine.

alphex-app run FILE launches a known Wine executable, AppImage or validated ELF binary. macOS bundles are rejected with an explanatory message rather than passed to an unverified runtime.

The future .alx package manifest will include publisher signature, version, architecture, ABI/runtime requirement, capabilities, dependencies, integrity hash, update channel, uninstall and rollback metadata.

## App Hub security

The App Hub must display source, publisher, architecture, runtime, permission requests, compatibility rating and update origin. AI may explain or recommend an install plan, but it cannot accept permissions or elevate an app for the user. Sandboxing uses Linux namespaces, seccomp and cgroups where available.
