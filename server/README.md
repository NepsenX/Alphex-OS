# Alphex Server

The Server edition is a headless Rust service that runs on the Linux kernel. It exposes:
- GET /health — liveness.
- GET /status — edition, Linux kernel and service capability metadata.
- GET /telemetry — ADI/UPUP CPU and memory observations from Linux procfs. Missing GPU/storage metrics are returned as null/Unknown.

The current endpoint binds to 127.0.0.1 by default. Remote access requires an authenticated API gateway and TLS; do not expose the unauthenticated preview endpoint to a public network.

This service is not an independent kernel or complete ASI compute scheduler. Linux remains responsible for process, memory, device and isolation enforcement.
