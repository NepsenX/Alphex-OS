# Blood system language

**Installed language version: Blood 1.0.0**

Blood is Alphex's declarative system policy language. It is parsed and validated by Rust. The initial standard library covers update policy, release channels, trusted signing keys, checks and staged installation. Blood is intentionally not an unrestricted shell language and does not execute arbitrary command strings.

Example:

~~~blood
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
~~~

Commands:
- **blood --version** reports the installed language version.
- **blood check FILE** validates a policy.
- **blood show-default** prints the bundled system policy.
- **bloodd --once** performs a single update check when the policy contains a valid HTTPS endpoint and a configured release key.
- **bloodd --daemon** performs periodic checks based on the policy.

A signed manifest contains schema version, product, channel, version, package URL, SHA-256, package size and Ed25519 signature. The signature covers a canonical newline-separated representation. The updater caps manifest downloads at 1 MiB and package downloads at 256 MiB, checks signatures and digests, and stages data atomically.

The sample policy intentionally has a placeholder URL and no public key. It is valid to parse but actual update checks are fail-closed. Never place a private signing key in this repository.

Blood can validate policies, check releases, verify and stage packages. It cannot activate a system image until Alphex has signed A/B boot slots, anti-rollback state and tested recovery.
