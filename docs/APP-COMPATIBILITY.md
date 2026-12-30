# Alphex Universal Application Strategy

## Goal

The user sees one App Hub and one install flow. Underneath, Alphex selects a compatible runtime for the app's original platform. "One place to install and manage applications" does not mean that every Windows, Linux, macOS and Android binary is the same binary or that every app is guaranteed to work.

## Alphex package format

The planned native package format is .alx. Its manifest describes:

- App identity, publisher, version and signature.
- Architecture-specific executable assets.
- Native Alphex, Linux, Windows, Android, macOS or portable WASM target.
- Runtime requirement and minimum ABI version.
- Declared filesystem, network, device and account capabilities.
- Required dependencies and data migration.
- Update channel, integrity hashes and uninstall/rollback metadata.

The App Hub checks signatures and origin, detects the target format, presents the runtime and permission request, and only installs or runs after user approval. It never executes an unknown installer automatically.

## Runtime plan

| App platform | Planned runtime | Compatibility promise |
|---|---|---|
| Alphex native .alx | Native ABI | First-class target |
| Linux ELF | Linux syscall compatibility | Gradually expanded; per-app test matrix |
| Windows .exe/.msi | Wine-like API translation or licensed VM | App-dependent; not universal |
| Android .apk | Android ART/framework runtime and required system services | Hardware and framework dependent |
| macOS .app/.dmg | Research compatibility runtime or licensed virtualization | Limited; no broad promise |
| WASM/WASI | Sandboxed portable runtime | Only supported APIs and app classes |

## One App Hub behavior

For every app, the UI displays:

- Original platform and executable architecture.
- Chosen runtime and whether execution is native, translated or virtualized.
- Permission requests, especially files, microphone, camera, network and devices.
- Compatibility status and any missing features.
- Update source and signature status.
- Clear uninstall and app-data deletion controls.

## Isolation and AI

Each application receives a least-privilege sandbox. The AI assistant can explain compatibility and prepare an install plan, but cannot accept permissions, disable isolation or elevate an application without human approval.
