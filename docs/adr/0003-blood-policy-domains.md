# ADR-0003: Blood policy domains stay declarative and backward compatible

**Status:** Accepted for new development
**Date:** 2026-12-31

## Context

Blood 1.0.0 currently validates update policy. Alphex needs policies for kernel capabilities, crypto, P2P, AI/AARI and applications. Blood must never become an unrestricted shell or contain private secrets.

## Decision

- Keep Blood line-oriented, declarative and non-Turing-complete.
- Preserve existing `blood 1` update policy parsing unchanged.
- Add separate policy files using `kind <domain>` (`update`, `kernel`, `crypto`, `network`, `ai`) with typed validators.
- Blood contains public keys and policy values only. Private keys live in a protected keystore.
- Invalid or incomplete policy fails closed; kernel/services refuse to start with unsafe defaults.

## Consequences

- Small, auditable language; no arbitrary code execution.
- Rust enforces mechanism; Blood declares intent and limits.
- Each new domain requires grammar, validator, example and negative tests.

## Acceptance evidence

- Backward-compatible tests for `config/system-update.blood`.
- Unknown-directive and invalid-value rejection tests for each domain.
- Kernel/service integration test proving invalid policy blocks startup.
