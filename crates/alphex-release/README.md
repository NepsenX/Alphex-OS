# alphex-release

Dependency-free (except `alphex-crypto`) release integrity tooling for Alphex OS
file trees:

- `manifest` — canonical, sorted `ALPHEX-MANIFEST-V1` file manifests with
  SHA-256 digests and an aggregate manifest digest.
- `sbom` — deterministic CycloneDX-like file-level SBOM (JSON) with optional
  explicit RFC 3339 timestamp.
- `sign` / `verify` — detached Ed25519 signatures over the manifest digest
  (`ALPHEX-SIG-V1`), fail-closed verification, and directory verification
  against the manifest.
- `hash` — SHA-256 of a single file.

## Scope and honest limits

- Integrity tooling only: no PKI, transparency log, revocation, or key
  management. A signature is meaningful only if the expected public key is
  trusted out of band.
- The CLI reads a raw 32-byte or 64-hex-character Ed25519 seed from a local
  file; key generation and custody are the operator's responsibility.
- File-level SBOM only: it lists files with SHA-256 hashes and the workspace
  `MIT` license; it does not resolve package dependencies.
- Scanning rejects symlinks, non-regular files, non-UTF-8 names, and paths with
  backslashes; it has no ignore rules (including `.git`) and is not an atomic
  snapshot. On Linux/Android file hashing opens with `O_NOFOLLOW | O_NONBLOCK`
  and re-checks the opened descriptor's metadata (size/mtime/mode) after
  reading to detect concurrent modification; directory traversal is still
  path-based and a check-to-use race on intermediate directories/symlink swaps
  cannot be fully closed without descriptor-relative `openat` (no `unsafe`/libc
  dependency). `sign` refuses to overwrite the signing-key or manifest file if
  the signature output path resolves to the same file. CLI manifest/SBOM/sign
  outputs are written via a same-directory `create_new` temporary file, synced,
  and atomically renamed into place; an existing output symlink is replaced as
  an entry without writing through to its target (Unix semantics), and temp
  files are removed on failure.
- Cryptographic primitives come from `alphex-crypto`, which implements SHA-256
  and Ed25519 from public specifications in safe Rust but has not been
  formally or independently side-channel audited.

## Verification

Built and tested directly with `rustc` (no Cargo/network needed):

```bash
rustc --edition=2024 --crate-type rlib --crate-name alphex_crypto \
  crates/alphex-crypto/src/lib.rs -D warnings -o /tmp/trlibs-rel/libalphex_crypto.rlib
rustc --edition=2024 --test crates/alphex-release/src/lib.rs -D warnings \
  -L dependency=/tmp/trlibs-rel \
  --extern alphex_crypto=/tmp/trlibs-rel/libalphex_crypto.rlib -o /tmp/release-test
```

Result at time of writing: 28 unit tests pass with `-D warnings`.
