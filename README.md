# Alphex OS

One Rust system foundation. Two editions. One independent kernel architecture.

Alphex is a Rust-first, ASI-oriented operating-system project. Active system, Desktop, Server, browser, update, intelligence, and kernel-contract implementations are Rust. Python and C build dependencies have been removed from the active system path. Historical data, reports, and metrics remain as research evidence.

## Editions

| Edition | Role |
|---|---|
| Alphex Desktop | Visual workstation for system observation, experiments, diagnostics, application launching, and operator control. |
| Alphex Server | Headless execution service for workloads, telemetry, and shared system APIs. |

Both editions use one independent-kernel architecture, shared Rust contracts, capability model, ADI and UPUP boundaries, and common services. There is no Mobile edition.

## Rust architecture

- alphex-kernel-core: no_std capability, task-state, and resource-policy primitives.
- alphex-core: shared edition identity and system contracts.
- alphex-upup: typed ADI/UPUP telemetry contracts with explicit Unknown values.
- alphex-ai: bounded advisory estimator; no trained weights or privileged authority.
- Blood: declarative system-update language interpreted by Rust.
- bloodd: signed manifest verification, HTTPS package download, SHA-256 validation, and staged updates.
- Blood Browser: Rust WebView host using the platform WebKitGTK engine on Linux.
- Alphex Desktop: refreshed native Rust control surface.
- Alphex Server: headless Rust health/status service.

## Build

Install a current stable Rust toolchain. On Debian/Ubuntu, install the native GUI/WebView dependencies:

    sudo apt-get update
    sudo apt-get install -y build-essential pkg-config libgtk-3-dev libwebkit2gtk-4.1-dev libxkbcommon-dev libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev libgl1-mesa-dev

Then run:

    cargo fmt --all
    cargo test --workspace --all-targets
    cargo build --workspace --release

Run Desktop:

    cargo run -p alphex-desktop

Run Server:

    cargo run -p alphex-server -- --serve 127.0.0.1:7100

Run Blood Browser:

    cargo run -p blood-browser -- --url https://www.example.com

Validate the Blood policy:

    cargo run -p bloodd -- --check-policy

## Docker and noVNC

    bash scripts/test-alphex.sh --install-deps --docker

Open Cloud Shell Web Preview on port 6080 after the script reports the browser interface ready. Stop it with the Docker command printed by the script. Docker shares the host kernel and does not boot Alphex.

## Honest implementation status

| Component | Status |
|---|---|
| Rust workspace | Added; compilation must be confirmed by CI. |
| Desktop | Native Rust user-space UI; not a native kernel compositor. |
| Server | Rust HTTP health/status service; not a bootable Server OS. |
| Blood | Policy parser, Ed25519 verification, bounded downloads, SHA-256 validation, and package staging. Sample release key is unset. |
| Blood Browser | Rust window host with embedded platform WebView; Linux engine is WebKitGTK. Not a new browser engine. |
| Kernel | no_std policy primitives; no bootable independent kernel yet. |
| UPUP / ADI | Rust contracts exist, but no live hardware providers. |
| AI | Advisory estimator only; no trained production model. |
| 1B+ training | Future Rust research work; no billion-row training run is claimed. |

The 128 MiB RAM and 200 MiB storage numbers remain design targets, not certified whole-OS measurements. Automatic update activation remains disabled until native boot slots and rollback are implemented.
