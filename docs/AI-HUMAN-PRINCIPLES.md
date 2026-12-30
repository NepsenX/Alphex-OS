# Alphex Human + AI Operating Principles

## Goal

Alphex aims to make a computer feel understandable and predictable while allowing capable AI assistants to reduce repetitive work. ASI is a long-term research aspiration, not a current product capability or a safety exemption.

## Non-negotiable boundaries

1. The operating system's deterministic permission system is authoritative. AI may recommend; it cannot grant itself privileges.
2. AI agents run unprivileged with bounded CPU, memory, storage, process and network access.
3. Filesystem, network, boot, update, identity, encryption and security-policy changes require a human-readable plan and explicit approval.
4. Each plan names affected files/services, expected changes, risk and rollback path.
5. Supported actions generate an inspectable audit record without silently collecting unrelated personal content.
6. Users can stop an agent, inspect activity, revoke access and restore a known-good state.
7. External model services are opt-in and disclose what data leaves the device.
8. Model-generated text is never passed to an unrestricted administrator shell.
9. The OS remains useful without an AI connection, account or subscription.
10. Accessibility, localization, user choice and predictable interaction take priority over maximum automation.

## AI action lifecycle

Intent → Plan → Permission preview → Human approval → Sandboxed action → Verification → Audit → Rollback or completion.

An AI service cannot bypass this lifecycle for privileged operations.

## Human comfort requirements

- Simple onboarding and recovery.
- Keyboard-first navigation and screen-reader semantics.
- Scalable text, readable contrast, localization and reduced motion.
- Notifications with context and a clear action; no manipulative urgency.
- Explainable settings and reversible personalization.
- Desktop remains fully usable when AI is switched off.

## Release gates

A shipped assistant requires a threat model, least-privilege broker, sandbox tests, data-flow documentation, an action allow-list, audit/rollback tests, offline behavior, abuse tests and independent security review.
