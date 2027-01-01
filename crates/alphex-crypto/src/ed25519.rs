//! Ed25519 signatures (RFC 8032) over the twisted Edwards curve
//! `-x^2 + y^2 = 1 + d x^2 y^2` modulo `p = 2^255 - 19`.
//!
//! Status: reference-style implementation written directly from the public
//! RFC 8032 specification and cross-checked against an independent
//! integer-arithmetic reference implementation. An internal side-channel
//! review (January 2027) removed the secret-dependent branches that were
//! previously present in the scalar-arithmetic helpers used by signing
//! (the `r >= L` test in the modular reduction and the carry-propagation
//! loops of the fused multiply-add); see `reduce_limbs_mod_l` and
//! `mul_add_mod_l`. All remaining branches run on public data only
//! (signature bytes, point encodings, message lengths, and the public
//! exponents used for inversion/square roots).
//!
//! This is an engineering review, **not** a formal side-channel audit:
//! constant-time behavior relies on typical codegen for safe Rust
//! (branchless masked selects and value-position comparisons) with no
//! verified assembly, and no defense against power, electromagnetic, or
//! cache-probing attacks is claimed. Production code should use a
//! reviewed, audited crate.
//!
//! Verification is strict: signatures with `S >= L` are rejected,
//! non-canonical point encodings are rejected, and small-order public
//! keys (all eight torsion encodings) are rejected.

use crate::sha512::sha512;
use crate::x25519::field::{select, Fe};

// ---------------------------------------------------------------------
// Public constants (independently verified against pure-integer math)
// ---------------------------------------------------------------------

/// `d = -121665/121666 mod p`, canonical little-endian.
const D_BYTES: [u8; 32] = [
    0xa3, 0x78, 0x59, 0x13, 0xca, 0x4d, 0xeb, 0x75, 0xab, 0xd8, 0x41, 0x41, 0x4d, 0x0a, 0x70, 0x00,
    0x98, 0xe8, 0x79, 0x77, 0x79, 0x40, 0xc7, 0x8c, 0x73, 0xfe, 0x6f, 0x2b, 0xee, 0x6c, 0x03, 0x52,
];

/// `sqrt(-1) = 2^((p-1)/4) mod p`, canonical little-endian.
const SQRT_M1_BYTES: [u8; 32] = [
    0xb0, 0xa0, 0x0e, 0x4a, 0x27, 0x1b, 0xee, 0xc4, 0x78, 0xe4, 0x2f, 0xad, 0x06, 0x18, 0x43, 0x2f,
    0xa7, 0xd7, 0xfb, 0x3d, 0x99, 0x00, 0x4d, 0x2b, 0x0b, 0xdf, 0xc1, 0x4f, 0x80, 0x24, 0x83, 0x2b,
];

/// Exponent `(p+3)/8 = 2^252 - 2`, little-endian (for square-root recovery).
const EXP_P3_8: [u8; 32] = [
    0xfe, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
    0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
    0xff, 0x0f,
];

/// Group order `L = 2^252 + 27742317777372353535851937790883648493`,
/// little-endian (RFC 8032 section 5.1).
const L_BYTES: [u8; 32] = [
    0xed, 0xd3, 0xf5, 0x5c, 0x1a, 0x63, 0x12, 0x58, 0xd6, 0x9c, 0xf7, 0xa2, 0xde, 0xf9, 0xde,
    0x14, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x10,
];

/// `L` in little-endian 64-bit limbs (fifth limb zero for 320-bit compares).
const L_EXT: [u64; 5] = [
    0x5812_631a_5cf5_d3ed,
    0x14de_f9de_a2f7_9cd6,
    0x0000_0000_0000_0000,
    0x1000_0000_0000_0000,
    0x0000_0000_0000_0000,
];

/// The compressed base point `B` (standard encoding `0x5866...66`).
const B_ENCODED: [u8; 32] = [
    0x58, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66,
    0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66,
    0x66, 0x66,
];

/// The eight valid encodings of small-order (torsion) points. Public keys
/// matching any of these are rejected during verification.
const SMALL_ORDER_ENCODINGS: [[u8; 32]; 8] = [
    [
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00,
    ],
    [
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x80,
    ],
    [
        0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00,
    ],
    [
        0x26, 0xe8, 0x95, 0x8f, 0xc2, 0xb2, 0x27, 0xb0, 0x45, 0xc3, 0xf4, 0x89, 0xf2, 0xef, 0x98,
        0xf0, 0xd5, 0xdf, 0xac, 0x05, 0xd3, 0xc6, 0x33, 0x39, 0xb1, 0x38, 0x02, 0x88, 0x6d, 0x53,
        0xfc, 0x05,
    ],
    [
        0x26, 0xe8, 0x95, 0x8f, 0xc2, 0xb2, 0x27, 0xb0, 0x45, 0xc3, 0xf4, 0x89, 0xf2, 0xef, 0x98,
        0xf0, 0xd5, 0xdf, 0xac, 0x05, 0xd3, 0xc6, 0x33, 0x39, 0xb1, 0x38, 0x02, 0x88, 0x6d, 0x53,
        0xfc, 0x85,
    ],
    [
        0xc7, 0x17, 0x6a, 0x70, 0x3d, 0x4d, 0xd8, 0x4f, 0xba, 0x3c, 0x0b, 0x76, 0x0d, 0x10, 0x67,
        0x0f, 0x2a, 0x20, 0x53, 0xfa, 0x2c, 0x39, 0xcc, 0xc6, 0x4e, 0xc7, 0xfd, 0x77, 0x92, 0xac,
        0x03, 0x7a,
    ],
    [
        0xc7, 0x17, 0x6a, 0x70, 0x3d, 0x4d, 0xd8, 0x4f, 0xba, 0x3c, 0x0b, 0x76, 0x0d, 0x10, 0x67,
        0x0f, 0x2a, 0x20, 0x53, 0xfa, 0x2c, 0x39, 0xcc, 0xc6, 0x4e, 0xc7, 0xfd, 0x77, 0x92, 0xac,
        0x03, 0xfa,
    ],
    [
        0xec, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
        0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
        0xff, 0x7f,
    ],
];

// ---------------------------------------------------------------------
// Field helper (negation)
// ---------------------------------------------------------------------

/// Negates a field element: `(p - v) mod p`; zero stays zero.
fn fe_neg(v: &Fe) -> Fe {
    Fe::ZERO.sub(v)
}

// ---------------------------------------------------------------------
// Extended twisted Edwards point arithmetic (a = -1)
// ---------------------------------------------------------------------

/// A point in extended twisted Edwards coordinates `(X:Y:Z:T)` with
/// `x = X/Z`, `y = Y/Z`, `xy = T/Z`.
#[derive(Clone, Copy)]
struct Point {
    x: Fe,
    y: Fe,
    z: Fe,
    t: Fe,
}

impl Point {
    /// The neutral element `(0, 1)`.
    const IDENTITY: Point = Point {
        x: Fe::ZERO,
        y: Fe::ONE,
        z: Fe::ONE,
        t: Fe::ZERO,
    };

    /// Unified addition (complete for this curve because `d` is a
    /// non-square and `a = -1` is a square). Also valid for doubling.
    fn add(&self, other: &Point) -> Point {
        // add-2008-hwcd-3 (a = -1, k = 2d):
        // A = (Y1-X1)*(Y2-X2)   B = (Y1+X1)*(Y2+X2)
        // C = 2d*T1*T2          D = 2*Z1*Z2
        // E = B-A  F = D-C  G = D+C  H = B+A
        // X3 = E*F  Y3 = G*H  T3 = E*H  Z3 = F*G
        let d = Fe::from_bytes(&D_BYTES);
        let a = self.y.sub(&self.x).mul(&other.y.sub(&other.x));
        let b = self.y.add(&self.x).mul(&other.y.add(&other.x));
        let c = d.mul(&self.t).mul(&other.t);
        let c = c.add(&c);
        let dd = self.z.mul(&other.z);
        let dd = dd.add(&dd);
        let e = b.sub(&a);
        let f = dd.sub(&c);
        let g = dd.add(&c);
        let h = b.add(&a);
        Point {
            x: e.mul(&f),
            y: g.mul(&h),
            z: f.mul(&g),
            t: e.mul(&h),
        }
    }

    /// Doubling via the complete unified addition formula.
    fn double(&self) -> Point {
        self.add(self)
    }

    /// Scalar multiplication, MSB-first, with branchless point select so
    /// the secret scalar does not drive control flow.
    fn scalar_mul(&self, scalar: &[u8; 32]) -> Point {
        let mut acc = Point::IDENTITY;
        for i in (0..256usize).rev() {
            acc = acc.double();
            let bit = ((scalar[i / 8] >> (i % 8)) & 1) as u64;
            let sum = acc.add(self);
            acc = select_point(bit, &sum, &acc);
        }
        acc
    }

    /// Compresses to the 32-byte RFC 8032 encoding (`y` with the sign bit
    /// of `x` in the top bit).
    ///
    /// Side-channel note: the sign bit read from the canonical `x`
    /// encoding is a data-dependent bit select, not a branch, so no
    /// control flow depends on secret coordinates.
    fn compress(&self) -> [u8; 32] {
        let z_inv = self.z.invert();
        let x = self.x.mul(&z_inv);
        let y = self.y.mul(&z_inv);
        let mut out = y.to_bytes();
        out[31] |= (x.to_bytes()[0] & 1) << 7;
        out
    }

    /// True when this is the neutral element (value comparison of `y`
    /// and `z`, since equal values can carry different limb encodings).
    /// Used only on public points during verification.
    fn is_identity(&self) -> bool {
        self.x.is_zero() && constant_time_fe_eq(&self.y, &self.z)
    }
}

/// Branchless point select: `a` when `bit == 1`, else `b`.
fn select_point(bit: u64, a: &Point, b: &Point) -> Point {
    Point {
        x: select(bit, &a.x, &b.x),
        y: select(bit, &a.y, &b.y),
        z: select(bit, &a.z, &b.z),
        t: select(bit, &a.t, &b.t),
    }
}

/// Decompresses a 32-byte encoding (RFC 8032 section 5.2.4).
///
/// Returns `None` for non-canonical `y >= p`, points not on the curve, and
/// the `x = 0, sign = 1` degenerate case.
///
/// Side-channel note: `bytes` is the public point encoding being decoded
/// (attacker-supplied during verification), so the branches on
/// `is_ge_p`, square-ness, and the sign fixup leak only public data.
fn decompress(bytes: &[u8; 32]) -> Option<Point> {
    let sign_x = bytes[31] >> 7;
    let mut y_bytes = *bytes;
    y_bytes[31] &= 0x7f;

    let y = Fe::from_bytes(&y_bytes);
    // Non-canonical y (>= p) is rejected.
    if y.is_ge_p() {
        return None;
    }

    // x^2 = (y^2 - 1) / (d*y^2 + 1)
    let d = Fe::from_bytes(&D_BYTES);
    let yy = y.square();
    let u = yy.sub(&Fe::ONE);
    let v = d.mul(&yy).add(&Fe::ONE);
    let xx = u.mul(&v.invert());

    // Candidate x = xx^((p+3)/8); correct with sqrt(-1) if needed.
    // Comparisons use canonical encodings: equal values can carry
    // different limb representations, so limb equality is not reliable.
    let mut x = xx.pow(&EXP_P3_8);
    if !constant_time_fe_eq(&x.square(), &xx) {
        x = x.mul(&Fe::from_bytes(&SQRT_M1_BYTES));
        if !constant_time_fe_eq(&x.square(), &xx) {
            return None; // not a square: no point with this y
        }
    }

    if x.is_zero() && sign_x == 1 {
        return None; // x = 0 with sign bit set is invalid
    }
    // Branchless negation when the sign bit does not match: computes both
    // candidates and selects with a mask derived from the public sign bit.
    let sign_mismatch = ((x.to_bytes()[0] & 1) ^ sign_x) as u64;
    let mask = 0u64.wrapping_sub(sign_mismatch);
    let neg = fe_neg(&x);
    let mut x_l = [0u64; 5];
    for i in 0..5 {
        x_l[i] = (x.0[i] & !mask) | (neg.0[i] & mask);
    }
    x = Fe(x_l);

    Some(Point {
        x,
        y,
        z: Fe::ONE,
        t: x.mul(&y),
    })
}

/// Decodes the base point from its standard encoding.
fn base_point() -> Point {
    // SAFETY-free: constant input is known-good; failure would mean the
    // implementation is broken and tests will catch it.
    decompress(&B_ENCODED).expect("base point encoding must decode")
}

// ---------------------------------------------------------------------
// Scalar arithmetic modulo L
// ---------------------------------------------------------------------

/// True when the 32-byte little-endian scalar is `>= L` (invalid for S).
///
/// `S` is attacker-controlled public data (part of the signature being
/// verified), so early exit here is not a side-channel concern.
fn scalar_ge_l(scalar: &[u8; 32]) -> bool {
    for i in (0..32).rev() {
        match scalar[i].cmp(&L_BYTES[i]) {
            core::cmp::Ordering::Greater => return true,
            core::cmp::Ordering::Less => return false,
            core::cmp::Ordering::Equal => continue,
        }
    }
    true // equal to L
}

/// Branchless `>=` test on two little-endian 320-bit limb vectors.
///
/// Computes a `gt`/`lt` flag for every limb position without early exit,
/// then resolves the flags from the most significant limb down. All ten
/// comparisons always execute regardless of the values.
fn limbs_ge(r: &[u64; 5], l: &[u64; 5]) -> u64 {
    // flags[j] bit 0: r[j] < l[j]; bit 1: r[j] > l[j] (always computed).
    let mut lt = 0u64; // set iff some limb is strictly less
    let mut gt = 0u64; // set iff some limb is strictly greater
    for j in 0..5 {
        // x < y  <=>  (x - y) borrows, for 64-bit values.
        let (diff, borrow) = r[j].overflowing_sub(l[j]);
        let _ = diff;
        lt |= (borrow as u64) << j;
        // x > y  <=>  (y - x) borrows.
        let (_, borrow_rev) = l[j].overflowing_sub(r[j]);
        gt |= (borrow_rev as u64) << j;
    }
    // Resolve from the most significant limb (j = 4) down: the first limb
    // where they differ decides, and the decision latches. `decided` is a
    // branchless latch (no early exit), `result` holds the outcome.
    let mut result = 1u64; // value returned when all limbs are equal
    let mut decided = 0u64; // 0 until the first (highest) differing limb
    for j in (0..5).rev() {
        let this_lt = (lt >> j) & 1;
        let this_gt = (gt >> j) & 1;
        let differs = this_lt | this_gt;
        let take = differs & !decided; // 1 iff this limb makes the decision
        result = (result & !take) | (this_gt & take);
        decided |= take;
    }
    result
}

/// Reduces an arbitrary-length little-endian limb vector modulo `L` using
/// binary long division (bit-by-bit, invariant: accumulator < L).
///
/// Side-channel note: the loop bounds are public (input length only); the
/// `r >= L` test is branchless ([`limbs_ge`]) and the conditional
/// subtraction is masked, so no branch depends on the secret scalar.
/// This helper is used to reduce the nonce-derived scalars during
/// signing.
fn reduce_limbs_mod_l(limbs: &[u64]) -> [u8; 32] {
    let mut r = [0u64; 5]; // invariant: value(r) < L < 2^253
    let total_bits = limbs.len() * 64;
    for i in (0..total_bits).rev() {
        let bit = (limbs[i / 64] >> (i % 64)) & 1;
        // r = 2*r + bit  (r < L < 2^253, so 2r+bit < 2^254: fits)
        let mut carry = bit;
        for limb in r.iter_mut() {
            let next = *limb >> 63;
            *limb = (*limb << 1) | carry;
            carry = next;
        }
        debug_assert_eq!(carry, 0, "accumulator overflow: invariant broken");

        // Branchless conditional subtract: if r >= L, r -= L.
        // (The r == L case subtracts too, which keeps the invariant.)
        let ge = limbs_ge(&r, &L_EXT);
        let mask = 0u64.wrapping_sub(ge);
        let mut borrow = 0u64;
        for j in 0..5 {
            let sub = L_EXT[j] & mask;
            let (d1, b1) = r[j].overflowing_sub(sub);
            let (d2, b2) = d1.overflowing_sub(borrow);
            r[j] = d2;
            borrow = (b1 || b2) as u64;
        }
    }

    let mut out = [0u8; 32];
    for i in 0..4 {
        out[8 * i..8 * i + 8].copy_from_slice(&r[i].to_le_bytes());
    }
    out
}

/// Reduces a 64-byte little-endian integer modulo `L`.
fn reduce_mod_l(input: &[u8; 64]) -> [u8; 32] {
    let mut limbs = [0u64; 8];
    for i in 0..8 {
        limbs[i] = u64::from_le_bytes(input[8 * i..8 * i + 8].try_into().unwrap());
    }
    reduce_limbs_mod_l(&limbs)
}

/// Computes `(k * a + r) mod L` for 32-byte little-endian inputs.
///
/// Side-channel note: `k`, `a`, and `r` are secret during signing
/// (`k` is the per-message challenge, `a` the long-term secret scalar,
/// `r` the nonce-derived scalar), so all carry propagation here runs a
/// fixed number of iterations with no data-dependent loop conditions
/// (instead of the previous `while carry != 0` loops, which branched on
/// secret values).
fn mul_add_mod_l(k: &[u8; 32], a: &[u8; 32], r: &[u8; 32]) -> [u8; 32] {
    let load = |src: &[u8; 32]| -> [u64; 4] {
        [
            u64::from_le_bytes(src[0..8].try_into().unwrap()),
            u64::from_le_bytes(src[8..16].try_into().unwrap()),
            u64::from_le_bytes(src[16..24].try_into().unwrap()),
            u64::from_le_bytes(src[24..32].try_into().unwrap()),
        ]
    };
    let k_l = load(k);
    let a_l = load(a);
    let r_l = load(r);

    // 512-bit schoolbook product into 9 limbs (top limb for safety).
    // Carry propagation runs a fixed number of iterations with no
    // data-dependent loop conditions: once a carry becomes zero the
    // remaining iterations add zero and are no-ops.
    let mut acc = [0u64; 9];
    for i in 0..4 {
        let mut carry: u128 = 0;
        for j in 0..4 {
            let t = (k_l[i] as u128) * (a_l[j] as u128) + (acc[i + j] as u128) + carry;
            acc[i + j] = t as u64;
            carry = t >> 64;
        }
        // Fold the row carry through the remaining limbs. The carry is at
        // most 2^64 - 1 and acc[idx] is at most 2^64 - 1, so a further
        // overflow can propagate; the fixed-trip loop settles it.
        let mut overflow = carry;
        for idx in (i + 4)..9 {
            let t = (acc[idx] as u128) + overflow;
            acc[idx] = t as u64;
            overflow = t >> 64;
        }
    }

    // Add r into the low 4 limbs, propagating the carry upward the same
    // fixed-iteration way.
    let mut carry: u128 = 0;
    for i in 0..4 {
        let t = (acc[i] as u128) + (r_l[i] as u128) + carry;
        acc[i] = t as u64;
        carry = t >> 64;
    }
    let mut overflow = carry;
    for idx in 4..9 {
        let t = (acc[idx] as u128) + overflow;
        acc[idx] = t as u64;
        overflow = t >> 64;
    }

    reduce_limbs_mod_l(&acc)
}

/// Expands a 32-byte seed into the clamped scalar and hash prefix.
fn expand_seed(seed: &[u8; 32]) -> ([u8; 32], [u8; 32]) {
    let h = sha512(seed);
    let mut scalar: [u8; 32] = h[..32].try_into().unwrap();
    scalar[0] &= 248;
    scalar[31] &= 127;
    scalar[31] |= 64;
    let prefix: [u8; 32] = h[32..].try_into().unwrap();
    (scalar, prefix)
}

// ---------------------------------------------------------------------
// Public API (RFC 8032 sections 5.1.5-5.1.7)
// ---------------------------------------------------------------------

/// Computes the 32-byte public key for a 32-byte seed.
pub fn public_key(seed: &[u8; 32]) -> [u8; 32] {
    let (scalar, _) = expand_seed(seed);
    base_point().scalar_mul(&scalar).compress()
}

/// Signs `message` with the 32-byte seed, returning a 64-byte signature.
pub fn sign(seed: &[u8; 32], message: &[u8]) -> [u8; 64] {
    let (scalar, prefix) = expand_seed(seed);
    let pk_enc = base_point().scalar_mul(&scalar).compress();

    // r = SHA512(prefix || M) mod L ; R = [r]B
    let mut r_input = Vec::with_capacity(32 + message.len());
    r_input.extend_from_slice(&prefix);
    r_input.extend_from_slice(message);
    let r = reduce_mod_l(&sha512(&r_input));
    let r_enc = base_point().scalar_mul(&r).compress();

    // k = SHA512(R || A || M) mod L
    let mut k_input = Vec::with_capacity(64 + message.len());
    k_input.extend_from_slice(&r_enc);
    k_input.extend_from_slice(&pk_enc);
    k_input.extend_from_slice(message);
    let k = reduce_mod_l(&sha512(&k_input));

    // S = (r + k * a) mod L
    let s = mul_add_mod_l(&k, &scalar, &r);

    let mut sig = [0u8; 64];
    sig[..32].copy_from_slice(&r_enc);
    sig[32..].copy_from_slice(&s);
    sig
}

/// Constant-time equality of two field elements' canonical encodings.
///
/// Both operands are weakly reduced to canonical bytes, then compared
/// byte-wise without early exit. Used only where the comparison result
/// feeds a decision on attacker-supplied public data during
/// decompression, so the constant-time property is defense in depth
/// rather than a strict requirement; it keeps the comparison routine
/// uniform with [`crate::ct::constant_time_eq`].
fn constant_time_fe_eq(a: &Fe, b: &Fe) -> bool {
    let ab = a.to_bytes();
    let bb = b.to_bytes();
    let mut diff: u8 = 0;
    for i in 0..32 {
        diff |= ab[i] ^ bb[i];
    }
    diff == 0
}

/// Verifies a signature (strict):
///
/// - rejects `S >= L`
/// - rejects non-canonical and off-curve point encodings
/// - rejects small-order and identity public keys
///
/// Side-channel note: every input to verification is public, so the
/// branches above leak no secret; the final encoding comparison uses
/// [`crate::ct::constant_time_eq`] as uniform practice.
pub fn verify(public: &[u8; 32], message: &[u8], signature: &[u8; 64]) -> bool {
    let r_enc: [u8; 32] = signature[..32].try_into().unwrap();
    let s_enc: [u8; 32] = signature[32..].try_into().unwrap();

    // Strict: S must be in [0, L).
    if scalar_ge_l(&s_enc) {
        return false;
    }

    // Small-order public keys are rejected (all torsion encodings).
    if SMALL_ORDER_ENCODINGS.iter().any(|enc| enc == public) {
        return false;
    }

    let Some(a_point) = decompress(public) else {
        return false;
    };
    if a_point.is_identity() {
        return false;
    }
    let Some(r_point) = decompress(&r_enc) else {
        return false;
    };

    // k = SHA512(R || A || M) mod L
    let mut k_input = Vec::with_capacity(64 + message.len());
    k_input.extend_from_slice(&r_enc);
    k_input.extend_from_slice(public);
    k_input.extend_from_slice(message);
    let k = reduce_mod_l(&sha512(&k_input));

    // Check [S]B == R + [k]A by comparing compressed encodings.
    let lhs = base_point().scalar_mul(&s_enc).compress();
    let rhs = r_point.add(&a_point.scalar_mul(&k)).compress();
    crate::ct::constant_time_eq(&lhs, &rhs)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex_decode(s: &str) -> Vec<u8> {
        let s = s.trim();
        let b = s.as_bytes();
        let mut out = Vec::with_capacity(s.len() / 2);
        for i in (0..s.len()).step_by(2) {
            let hi = (b[i] as char).to_digit(16).unwrap() as u8;
            let lo = (b[i + 1] as char).to_digit(16).unwrap() as u8;
            out.push((hi << 4) | lo);
        }
        out
    }

    fn arr32(s: &str) -> [u8; 32] {
        hex_decode(s).try_into().unwrap()
    }

    fn arr64(s: &str) -> [u8; 64] {
        hex_decode(s).try_into().unwrap()
    }

    fn hex_encode(b: &[u8]) -> String {
        let mut s = String::with_capacity(b.len() * 2);
        for byte in b {
            use core::fmt::Write as _;
            let _ = write!(&mut s, "{byte:02x}");
        }
        s
    }

    // ---------------------------------------------------------------
    // RFC 8032 section 7.1 known-answer vectors
    // ---------------------------------------------------------------

    #[test]
    fn rfc8032_test1_empty_message() {
        let seed = arr32(
            "9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60",
        );
        let pk = arr32(
            "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a",
        );
        let sig = arr64(
            "e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e06522490155\
             5fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b",
        );
        assert_eq!(hex_encode(&public_key(&seed)), hex_encode(&pk));
        let computed = sign(&seed, b"");
        assert_eq!(hex_encode(&computed), hex_encode(&sig));
        assert!(verify(&pk, b"", &sig));
        assert!(verify(&pk, b"", &computed));
    }

    #[test]
    fn rfc8032_test2_one_byte_message() {
        let seed = arr32(
            "4ccd089b28ff96da9db6c346ec114e0f5b8a319f35aba624da8cf6ed4fb8a6fb",
        );
        let pk = arr32(
            "3d4017c3e843895a92b70aa74d1b7ebc9c982ccf2ec4968cc0cd55f12af4660c",
        );
        let sig = arr64(
            "92a009a9f0d4cab8720e820b5f642540a2b27b5416503f8fb3762223ebdb69da\
             085ac1e43e15996e458f3613d0f11d8c387b2eaeb4302aeeb00d291612bb0c00",
        );
        let msg = [0x72u8];
        assert_eq!(hex_encode(&public_key(&seed)), hex_encode(&pk));
        let computed = sign(&seed, &msg);
        assert_eq!(hex_encode(&computed), hex_encode(&sig));
        assert!(verify(&pk, &msg, &sig));
    }

    #[test]
    fn rfc8032_test3_two_byte_message() {
        let seed = arr32(
            "c5aa8df43f9f837bedb7442f31dcb7b166d38535076f094b85ce3a2e0b4458f7",
        );
        let pk = arr32(
            "fc51cd8e6218a1a38da47ed00230f0580816ed13ba3303ac5deb911548908025",
        );
        let sig = arr64(
            "6291d657deec24024827e69c3abe01a30ce548a284743a445e3680d7db5ac3ac\
             18ff9b538d16f290ae67f760984dc6594a7c15e9716ed28dc027beceea1ec40a",
        );
        let msg = [0xafu8, 0x82];
        assert_eq!(hex_encode(&public_key(&seed)), hex_encode(&pk));
        let computed = sign(&seed, &msg);
        assert_eq!(hex_encode(&computed), hex_encode(&sig));
        assert!(verify(&pk, &msg, &sig));
    }

    // ---------------------------------------------------------------
    // Roundtrip and negative tests
    // ---------------------------------------------------------------

    #[test]
    fn sign_verify_roundtrip() {
        let seed = [7u8; 32];
        let message = b"Alphex OS Ed25519 roundtrip test message";
        let pk = public_key(&seed);
        let sig = sign(&seed, message);
        assert!(verify(&pk, message, &sig));
        assert!(!verify(&pk, b"other message", &sig));
    }

    #[test]
    fn tampered_signature_is_rejected() {
        let seed = [9u8; 32];
        let message = b"integrity check";
        let pk = public_key(&seed);
        let sig = sign(&seed, message);

        let mut bad_r = sig;
        bad_r[3] ^= 1;
        assert!(!verify(&pk, message, &bad_r));

        let mut bad_s = sig;
        bad_s[40] ^= 1;
        assert!(!verify(&pk, message, &bad_s));
    }

    #[test]
    fn wrong_public_key_is_rejected() {
        let seed = [11u8; 32];
        let message = b"mismatched key";
        let sig = sign(&seed, message);
        let wrong_pk = public_key(&[12u8; 32]);
        assert!(!verify(&wrong_pk, message, &sig));
    }

    #[test]
    fn s_out_of_range_is_rejected() {
        let seed = [13u8; 32];
        let message = b"S range check";
        let pk = public_key(&seed);
        let sig = sign(&seed, message);

        // S = L exactly: rejected.
        let mut s_eq_l = sig;
        s_eq_l[32..].copy_from_slice(&L_BYTES);
        assert!(!verify(&pk, message, &s_eq_l));

        // S = L + 1: rejected.
        let mut s_over = sig;
        let mut s = L_BYTES;
        s[0] = s[0].wrapping_add(1);
        s_over[32..].copy_from_slice(&s);
        assert!(!verify(&pk, message, &s_over));

        // Sanity: unmodified signature still verifies.
        assert!(verify(&pk, message, &sig));
    }

    #[test]
    fn non_canonical_public_key_is_rejected() {
        let seed = [15u8; 32];
        let message = b"canonical check";
        let sig = sign(&seed, message);
        // y = 2^255 - 1 (>= p): non-canonical encoding.
        let bad_pk = [0xffu8; 32];
        assert!(!verify(&bad_pk, message, &sig));
    }

    #[test]
    fn small_order_public_keys_are_rejected() {
        let seed = [17u8; 32];
        let message = b"torsion check";
        let sig = sign(&seed, message);
        for enc in SMALL_ORDER_ENCODINGS.iter() {
            assert!(!verify(enc, message, &sig), "small-order key accepted");
        }
        // The identity encoding is in the blacklist and also rejected by
        // the explicit identity check.
        let mut identity = [0u8; 32];
        identity[0] = 1;
        assert!(!verify(&identity, message, &sig));
    }

    #[test]
    fn base_point_decodes_and_is_not_identity() {
        let b = base_point();
        assert!(!b.is_identity());
        assert_eq!(b.compress(), B_ENCODED);
        // Doubling the identity keeps the identity.
        let id = Point::IDENTITY;
        assert!(id.double().is_identity());
        assert!(id.add(&b).compress() == b.compress());
    }

    #[test]
    fn scalar_reduction_matches_independent_reference() {
        // SHA-512 of b"reduce-check" reduced mod L, computed independently
        // in Python with pure big integers:
        //   h = sha512(b"reduce-check"); int.from_bytes(h, 'little') % L
        let h = sha512(b"reduce-check");
        assert_eq!(
            hex_encode(&reduce_mod_l(&h)),
            "98660d73d2a0e919995b6b740835c2a194fa175cfc85fa15a8bbc031fc27bb05"
        );
        // Edge: (2^512 - 1) mod L, also from Python.
        let max512 = [0xffu8; 64];
        assert_eq!(
            hex_encode(&reduce_mod_l(&max512)),
            "000f9c44e31106a447938568a71b0ed065bef517d273ecce3d9a307c1b419903"
        );
    }

    #[test]
    fn mul_add_mod_l_matches_independent_reference() {
        // (k * a + r) mod L computed independently in Python:
        //   k = sha512(b"k-input")[0:32] mod L
        //   a = 2^254 + 12345
        //   r = sha512(b"r-input")[0:32] mod L
        let k = arr32("97ddf2da8af58599f50b7721969abc538fbf421ce19423db7b043bc468fb060c");
        let a = arr32("3930000000000000000000000000000000000000000000000000000000000040");
        let r = arr32("f96dc050dc3dfa3b13dbdd752c2f97a4062f26e7beb122748d4bb333d876d804");
        assert_eq!(
            hex_encode(&mul_add_mod_l(&k, &a, &r)),
            "8c98565f31b931eecd8abbf7da975a0e3ea94f70109ff0475c5f08f433656303"
        );
    }
}
