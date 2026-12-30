# Alphex Server

Alphex Server is the headless Rust edition. It shares the same workspace and capability/resource contracts as Desktop.

Run:

    cargo run -p alphex-server -- --self-test
    cargo run -p alphex-server -- --serve 127.0.0.1:7100

The service exposes GET /health and GET /status. It binds to localhost by default. Public binding must only be used behind a trusted deployment and access-control layer.

This is a functional user-space service, not a bootable Server OS. Native boot, drivers, distributed orchestration, persistent state, and recovery services remain future work.
