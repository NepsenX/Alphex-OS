# Blood language

Blood is Alphex's declarative system-update policy language. It is parsed and interpreted by Rust. It is not an unrestricted scripting language and cannot execute arbitrary shell commands.

Example:

    blood 1
    system "Alphex OS"
    channel stable
    source "https://updates.example.invalid/alphex/v1/manifest.json"
    check boot
    check interval 6h
    key unset
    require signature ed25519
    require rollback
    install stage_then_reboot

Directives define the system name, release channel, HTTPS manifest source, startup and periodic checks, the Ed25519 public key, required signature and rollback rules, and staging behavior. Intervals are bounded from one minute to one year.

A signed manifest contains schema version, product, channel, version, package URL, SHA-256, package size, and Ed25519 signature. The signature covers a canonical newline-separated representation of those fields. The updater caps manifest downloads at 1 MiB and package downloads at 256 MiB, validates the signature and package digest, and writes a staged bundle atomically.

The sample policy intentionally contains an invalid placeholder URL and no public key. It is safe to parse but real updates remain blocked. Never store a private signing key in this repository.

Blood can check, verify, download, and stage packages. It does not activate an image yet. Activation must wait for a working Alphex bootloader, A/B system slots, anti-rollback state, and tested recovery.
