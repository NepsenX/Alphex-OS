# Alphex OS - Rust system architecture

Product rule: exactly two editions, one independent kernel architecture, and one shared Rust service layer.

## Editions

- Desktop: visual workstation, operator controls, diagnostics, system applications, and Blood Browser.
- Server: headless workload host, telemetry/status endpoints, and shared execution services.

Both editions consume the same kernel architecture and system contracts. There is no Mobile edition.

## System layers

1. Boot and trusted kernel: planned x86_64 UEFI entry, memory map, page allocator, interrupt handling, scheduler, address spaces, IPC, and capability enforcement.
2. Rust kernel core: current no_std primitives for capability, task-state, and resource policy. This crate is not a bootable image.
3. ADI and UPUP: typed Rust telemetry contracts; absent signals remain explicitly Unknown. No live hardware providers are present.
4. Shared services: edition metadata, Blood update coordination, and common security policy.
5. Intelligence: bounded advisory estimators. Models may suggest resource forecasts but cannot grant privileges or override deterministic kernel policy.
6. Applications: Desktop shell, Server service, Blood Browser, and Blood updater.

## UPUP and ADI

UPUP (Ultimate Processor Unit Program) is the observation and coordination plane between approved ADI providers and the intelligence runtime. It may consume only telemetry explicitly exposed by trusted providers. Missing measurements remain UNKNOWN. UPUP cannot inspect unexposed registers, change firmware, load drivers, or grant capabilities.

## Blood update chain

Blood policy -> HTTPS manifest -> Ed25519 signature check -> bounded package download -> SHA-256 check -> staged package -> boot-slot activation after rollback checks.

The updater fails closed when the release key is missing, the manifest is unsigned, a URL is not HTTPS, a package is oversized, or the digest differs. Staging exists; native boot-slot activation does not. Automatic activation must wait for a real boot manager, A/B slots, and tested rollback.

## Browser boundary

Blood Browser is written in Rust and hosts the platform WebView. Linux uses WebKitGTK through Wry. The rendering engine is a platform dependency, not Alphex-owned browser-engine code.

## Current status

The active executable implementation is Rust. Desktop and Server are user-space applications. The independent kernel has not yet booted on hardware or in QEMU. No ASI runtime or production-trained model is claimed.
