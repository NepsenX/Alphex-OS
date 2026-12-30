# Alphex system engine

Alphex's system engine is the Rust service layer above the Linux kernel. Linux owns privileged kernel functions. ADI providers read approved kernel-exposed telemetry; UPUP validates observations; AI services produce advisory outputs; deterministic service policy and Linux enforce limits.

This directory documents the system boundary. It does not contain a second kernel or grant user-space AI privileged access.
