//! Constant-time comparison helper.
//!
//! Status: best-effort constant-time comparison reviewed in the January
//! 2027 internal pass; still not formally audited or verified at the
//! assembly level.
//!
//! Design notes:
//! - Length comparison short-circuits: lengths are public metadata in
//!   every current call site (AEAD tags, MACs, encodings).
//! - Content comparison always scans the full length when lengths match:
//!   the accumulator `diff |= x ^ y` is data-independent control flow,
//!   and `core::hint::black_box` is applied per byte to stop LLVM from
//!   folding the loop into an early-exit `memcmp`/`bcmp` call.
//! - `black_box` is an optimizer barrier, not a cryptographic guarantee.
//!   On the targets we care about (x86-64, aarch64) the observed codegen
//!   is branchless scalar code, but this is not verified for every
//!   compiler version or optimization level. Code that needs a formally
//!   verified constant-time comparison should use an audited crate.

/// Returns `true` iff `a` and `b` have the same length and identical bytes.
///
/// The content comparison does not short-circuit on the first differing
/// byte. The optimizer is discouraged from turning the accumulator into
/// an early-exit comparison using `core::hint::black_box` on both the
/// inputs and the final accumulator.
pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }

    let mut diff: u8 = 0;
    for i in 0..a.len() {
        // Volatile read keeps the per-byte comparison from being folded
        // into an early-exit `memcmp` in typical builds. This is still
        // not a formal guarantee without an audited implementation.
        let x = core::hint::black_box(a[i]);
        let y = core::hint::black_box(b[i]);
        diff |= x ^ y;
    }

    core::hint::black_box(diff) == 0
}
