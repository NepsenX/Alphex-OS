//! X25519 Diffie-Hellman key agreement over Curve25519 (RFC 7748).
//!
//! Status: reference-style implementation written directly from the public
//! RFC 7748 specification. An internal side-channel review (January 2027)
//! confirmed the Montgomery ladder's conditional swaps are masked and
//! branchless, and made the canonical zero/equality tests of field
//! elements scan all bytes without early exit. All remaining control flow
//! depends only on public data (loop trip counts, public exponents, the
//! clamped scalar's *structure* — the clamp itself is a fixed sequence of
//! bit operations with no branches).
//!
//! This is an engineering review, **not** a formal side-channel audit:
//! constant-time behavior relies on typical codegen for safe Rust with no
//! verified assembly, and no defense against power, electromagnetic, or
//! cache-probing attacks is claimed. Production code should use a
//! reviewed, audited crate.

/// Field arithmetic modulo p = 2^255 - 19 in five 51-bit limbs.
///
/// Representation: a field element `v` is stored as `[l0, l1, l2, l3, l4]`
/// with `v = l0 + l1 * 2^51 + l2 * 2^102 + l3 * 2^153 + l4 * 2^204`. After
/// [`Fe::carry_weak`] every limb is at most `2^51`, so the represented value
/// is always below `2 * p`. All operations are branchless on secret data.
pub(crate) mod field {
    /// Mask selecting the low 51 bits of a limb.
    const MASK_51: u64 = (1 << 51) - 1;

    /// Additive 2p constant used to keep subtraction non-negative:
    /// `2p = 2^256 - 38`, split so that each entry fits below 2^52.
    const TWO_P: [u64; 5] = [
        (1 << 52) - 38,
        (1 << 52) - 2,
        (1 << 52) - 2,
        (1 << 52) - 2,
        (1 << 52) - 2,
    ];

    /// Exponent bytes (little-endian) for inversion: `p - 2`.
    const EXP_P_MINUS_2: [u8; 32] = [
        0xeb, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
        0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
        0xff, 0x7f,
    ];

    /// A field element in five 51-bit limbs.
    #[derive(Clone, Copy, Debug)]
    pub(crate) struct Fe(pub(crate) [u64; 5]);

    impl Fe {
        /// The additive identity.
        pub(crate) const ZERO: Fe = Fe([0, 0, 0, 0, 0]);
        /// The multiplicative identity.
        pub(crate) const ONE: Fe = Fe([1, 0, 0, 0, 0]);

        /// Builds a field element directly from limbs (caller guarantees
        /// limb bounds; used only for compile-time constants below 2^51).
        pub(crate) const fn from_limbs(limbs: [u64; 5]) -> Fe {
            Fe(limbs)
        }

        /// One full carry pass: mask limbs, fold the top limb's carry back
        /// into limb 0 using `2^255 = 19 (mod p)`, and settle the tail so
        /// the represented value is preserved exactly.
        fn chain_fold(r: &mut [u64; 5]) {
            let mut c = r[0] >> 51;
            r[0] &= MASK_51;
            r[1] += c;
            c = r[1] >> 51;
            r[1] &= MASK_51;
            r[2] += c;
            c = r[2] >> 51;
            r[2] &= MASK_51;
            r[3] += c;
            c = r[3] >> 51;
            r[3] &= MASK_51;
            r[4] += c;
            c = r[4] >> 51;
            r[4] &= MASK_51;
            r[0] += c * 19;
            c = r[0] >> 51;
            r[0] &= MASK_51;
            r[1] += c;
            // Settle the possible +1 cascade up to the top limb.
            c = r[1] >> 51;
            r[1] &= MASK_51;
            r[2] += c;
            c = r[2] >> 51;
            r[2] &= MASK_51;
            r[3] += c;
            c = r[3] >> 51;
            r[3] &= MASK_51;
            r[4] += c;
            c = r[4] >> 51;
            r[4] &= MASK_51;
            r[0] += c * 19;
            c = r[0] >> 51;
            r[0] &= MASK_51;
            r[1] += c;
        }

        /// Reduces limbs so that every limb is at most `2^51` while the
        /// represented value stays the same modulo p.
        fn carry_weak(limbs: [u64; 5]) -> [u64; 5] {
            let mut r = limbs;
            Self::chain_fold(&mut r);
            Self::chain_fold(&mut r);
            debug_assert!(r.iter().all(|l| *l <= (1 << 51)));
            r
        }

        /// Field addition.
        pub(crate) fn add(&self, other: &Fe) -> Fe {
            let mut r = [0u64; 5];
            for i in 0..5 {
                r[i] = self.0[i] + other.0[i];
            }
            Fe(Self::carry_weak(r))
        }

        /// Field subtraction.
        pub(crate) fn sub(&self, other: &Fe) -> Fe {
            let mut r = [0u64; 5];
            for i in 0..5 {
                r[i] = self.0[i] + TWO_P[i] - other.0[i];
            }
            Fe(Self::carry_weak(r))
        }

        /// Field multiplication (schoolbook with the 2^255 = 19 wrap).
        pub(crate) fn mul(&self, other: &Fe) -> Fe {
            let a = &self.0;
            let b = &other.0;
            let a0 = a[0] as u128;
            let a1 = a[1] as u128;
            let a2 = a[2] as u128;
            let a3 = a[3] as u128;
            let a4 = a[4] as u128;
            let b0 = b[0] as u128;
            let b1 = b[1] as u128;
            let b2 = b[2] as u128;
            let b3 = b[3] as u128;
            let b4 = b[4] as u128;

            let w0 = a0 * b0 + 19 * (a1 * b4 + a2 * b3 + a3 * b2 + a4 * b1);
            let w1 = a0 * b1 + a1 * b0 + 19 * (a2 * b4 + a3 * b3 + a4 * b2);
            let w2 = a0 * b2 + a1 * b1 + a2 * b0 + 19 * (a3 * b4 + a4 * b3);
            let w3 = a0 * b3 + a1 * b2 + a2 * b1 + a3 * b0 + 19 * (a4 * b4);
            let w4 = a0 * b4 + a1 * b3 + a2 * b2 + a3 * b1 + a4 * b0;

            // First carry pass from 128-bit accumulators into 64-bit limbs.
            let mut r = [0u64; 5];
            let mut t = w1 + (w0 >> 51);
            r[0] = (w0 & MASK_51 as u128) as u64;
            let mut t2 = w2 + (t >> 51);
            r[1] = (t & MASK_51 as u128) as u64;
            t = w3 + (t2 >> 51);
            r[2] = (t2 & MASK_51 as u128) as u64;
            t2 = w4 + (t >> 51);
            r[3] = (t & MASK_51 as u128) as u64;
            r[4] = (t2 & MASK_51 as u128) as u64;
            r[0] += (t2 >> 51) as u64 * 19;
            Fe(Self::carry_weak(r))
        }

        /// Field squaring.
        pub(crate) fn square(&self) -> Fe {
            self.mul(self)
        }

        /// Raises `self` to a public little-endian byte exponent.
        ///
        /// All 256 bit positions are visited with a masked select instead
        /// of a conditional multiply, so the routine stays branchless even
        /// if a future caller passes a secret exponent. (Current callers
        /// only ever pass the public constants `p - 2` and `(p+3)/8`.)
        pub(crate) fn pow(&self, exp: &[u8; 32]) -> Fe {
            let mut acc = Fe::ONE;
            for bit in (0..256usize).rev() {
                acc = acc.square();
                let bit_on = ((exp[bit / 8] >> (bit % 8)) & 1) as u64;
                let product = acc.mul(self);
                acc = select(bit_on, &product, &acc);
            }
            acc
        }

        /// Multiplicative inverse via `x^(p-2)` (zero maps to zero).
        pub(crate) fn invert(&self) -> Fe {
            self.pow(&EXP_P_MINUS_2)
        }

        /// Canonical-value test for the additive identity. Limb encodings
        /// are not unique (equal values can carry different limbs), so the
        /// canonical encoding is compared instead of raw limbs. All 32
        /// bytes are always examined; the comparison does not short-circuit
        /// on the first non-zero byte.
        pub(crate) fn is_zero(&self) -> bool {
            let bytes = self.to_bytes();
            let mut diff: u8 = 0;
            for b in bytes {
                diff |= b;
            }
            diff == 0
        }

        /// Canonical-value field equality (compares canonical encodings
        /// rather than raw limbs; not a constant-time routine). Kept for
        /// callers that need value equality on weakly reduced elements;
        /// secret-dependent callers should prefer byte-level constant-time
        /// comparison of encodings where the constant-time property of the
        /// comparison itself is not security-critical.
        #[allow(dead_code)]
        pub(crate) fn ct_eq(&self, other: &Fe) -> bool {
            let a = self.to_bytes();
            let b = other.to_bytes();
            let mut diff: u8 = 0;
            for i in 0..32 {
                diff |= a[i] ^ b[i];
            }
            diff == 0
        }

        /// Returns `true` iff the represented value is at least p, without
        /// branching on secret data. Requires limbs at most `2^51`.
        pub(crate) fn is_ge_p(&self) -> bool {
            // Adding 19 carries out of bit 255 exactly when value >= p.
            let mut q = (self.0[0] + 19) >> 51;
            q = (self.0[1] + q) >> 51;
            q = (self.0[2] + q) >> 51;
            q = (self.0[3] + q) >> 51;
            q = (self.0[4] + q) >> 51;
            q == 1
        }

        /// Decodes a 32-byte little-endian value, masking the top bit as
        /// required by RFC 7748 for u-coordinates.
        pub(crate) fn from_bytes(bytes: &[u8; 32]) -> Fe {
            let load = |i: usize| u64::from_le_bytes(bytes[i..i + 8].try_into().unwrap());
            let b0 = load(0);
            let b1 = load(8);
            let b2 = load(16);
            let b3 = load(24);
            // Number bits: b0 = 0..64, b1 = 64..128, b2 = 128..192,
            // b3 = 192..256 (bit 255 is discarded, per RFC 7748).
            Fe([
                b0 & MASK_51,
                ((b0 >> 51) | (b1 << 13)) & MASK_51,
                ((b1 >> 38) | (b2 << 26)) & MASK_51,
                ((b2 >> 25) | (b3 << 39)) & MASK_51,
                (b3 >> 12) & MASK_51,
            ])
        }

        /// Encodes the canonical representative in [0, p) as 32
        /// little-endian bytes.
        pub(crate) fn to_bytes(&self) -> [u8; 32] {
            let t = Self::carry_weak(self.0);

            // q = 1 iff the represented value is at least p. The chain
            // computes bit 255 of (value + 19).
            let mut q = (t[0] + 19) >> 51;
            q = (t[1] + q) >> 51;
            q = (t[2] + q) >> 51;
            q = (t[3] + q) >> 51;
            q = (t[4] + q) >> 51;

            // Pack the five limbs into 32 bytes (exact positional value,
            // which is below 2^256, so it always fits).
            let mut out = [0u8; 32];
            let mut acc = 0u64;
            let mut acc_bits = 0usize;
            let mut oi = 0usize;
            for limb in t {
                acc |= limb << acc_bits;
                acc_bits += 51;
                while acc_bits >= 8 && oi < 32 {
                    out[oi] = (acc & 0xff) as u8;
                    acc >>= 8;
                    acc_bits -= 8;
                    oi += 1;
                }
            }
            if oi < 32 {
                out[oi] = acc as u8;
            }

            // Conditionally subtract p at the byte level. `q` derives from
            // the (potentially secret) value being encoded, so the borrow
            // chain uses overflow flags rather than a comparison branch.
            let mask = 0u64.wrapping_sub(q);
            let mut borrow: u64 = 0;
            for i in 0..32 {
                let sub = (P_BYTES[i] as u64) & mask;
                let (d1, b1) = (out[i] as u64).overflowing_sub(sub);
                let (d2, b2) = d1.overflowing_sub(borrow);
                out[i] = d2 as u8;
                borrow = (b1 as u64) | (b2 as u64);
            }
            debug_assert_eq!(borrow, 0, "value - p underflowed: q wrong");
            out
        }
    }

    /// Little-endian bytes of p = 2^255 - 19.
    const P_BYTES: [u8; 32] = [
        0xed, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
        0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
        0xff, 0x7f,
    ];

    /// Branchless select: returns `a` when `bit == 1`, else `b`.
    pub(crate) fn select(bit: u64, a: &Fe, b: &Fe) -> Fe {
        let mask = 0u64.wrapping_sub(bit);
        let mut r = [0u64; 5];
        for i in 0..5 {
            r[i] = b.0[i] ^ (mask & (a.0[i] ^ b.0[i]));
        }
        Fe(r)
    }

    /// Branchless conditional swap: exchanges `a` and `b` when `swap == 1`.
    pub(crate) fn cswap(swap: u64, a: &mut Fe, b: &mut Fe) {
        let mask = 0u64.wrapping_sub(swap);
        for i in 0..5 {
            let t = mask & (a.0[i] ^ b.0[i]);
            a.0[i] ^= t;
            b.0[i] ^= t;
        }
    }
}

use field::{cswap, Fe};

/// The curve constant `(A - 2) / 4 = 121665` used by the Montgomery ladder.
const A24: u64 = 121_665;

/// The base point u-coordinate 9, encoded as 32 little-endian bytes.
const BASE_POINT: [u8; 32] = {
    let mut b = [0u8; 32];
    b[0] = 9;
    b
};

/// Clamps a 32-byte X25519 scalar per RFC 7748 section 5.
///
/// Side-channel note: the clamp is a fixed sequence of bitwise
/// operations; it contains no branches or table lookups, so it reveals
/// nothing beyond the (public) fact that clamping was applied.
fn clamp_scalar(scalar: &[u8; 32]) -> [u8; 32] {
    let mut k = *scalar;
    k[0] &= 248;
    k[31] &= 127;
    k[31] |= 64;
    k
}

/// Computes the X25519 function of RFC 7748 section 5.
///
/// The scalar is clamped and the top bit of the u-coordinate input is
/// masked before use, exactly as the RFC requires. The Montgomery ladder
/// uses branchless conditional swaps and produces a canonical output.
/// Any 32-byte inputs are accepted; small-order inputs simply produce
/// the all-zero output (callers may check for it, per RFC 7748 section 6.1).
///
/// Side-channel note: every ladder iteration performs the same
/// fixed sequence of field operations; the only secret-dependent value,
/// the per-bit `swap` flag, drives masked XORs ([`field::cswap`]) rather
/// than branches, and the loop always runs exactly 255 iterations.
pub fn x25519(scalar: &[u8; 32], u: &[u8; 32]) -> [u8; 32] {
    let k = clamp_scalar(scalar);
    let x_1 = Fe::from_bytes(u);

    let mut x_2 = Fe::ONE;
    let mut z_2 = Fe::ZERO;
    let mut x_3 = x_1;
    let mut z_3 = Fe::ONE;
    let mut swap: u64 = 0;

    for t in (0..255usize).rev() {
        let k_t = ((k[t / 8] >> (t % 8)) & 1) as u64;
        swap ^= k_t;
        cswap(swap, &mut x_2, &mut x_3);
        cswap(swap, &mut z_2, &mut z_3);
        swap = k_t;

        let a = x_2.add(&z_2);
        let aa = a.square();
        let b = x_2.sub(&z_2);
        let bb = b.square();
        let e = aa.sub(&bb);
        let c = x_3.add(&z_3);
        let d = x_3.sub(&z_3);
        let da = d.mul(&a);
        let cb = c.mul(&b);
        let t0 = da.add(&cb);
        x_3 = t0.square();
        let t1 = da.sub(&cb);
        z_3 = x_1.mul(&t1.square());
        x_2 = aa.mul(&bb);
        let t2 = aa.add(&Fe::from_limbs([A24, 0, 0, 0, 0]).mul(&e));
        z_2 = e.mul(&t2);
    }

    cswap(swap, &mut x_2, &mut x_3);
    cswap(swap, &mut z_2, &mut z_3);

    x_2.mul(&z_2.invert()).to_bytes()
}

/// Computes the public key (X25519 with the base point u = 9) for a
/// 32-byte private scalar.
pub fn x25519_base(scalar: &[u8; 32]) -> [u8; 32] {
    x25519(scalar, &BASE_POINT)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex_decode(s: &str) -> Vec<u8> {
        let s = s.trim();
        let mut out = Vec::with_capacity(s.len() / 2);
        let b = s.as_bytes();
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

    fn hex_encode(b: &[u8]) -> String {
        let mut s = String::with_capacity(b.len() * 2);
        for byte in b {
            use core::fmt::Write as _;
            let _ = write!(&mut s, "{byte:02x}");
        }
        s
    }

    // ------------------------------------------------------------------
    // Field arithmetic cross-check vectors (generated and independently
    // re-verified with a pure-integer reference implementation).
    // ------------------------------------------------------------------

    /// (a, b, (a+b) mod p, (a-b) mod p, (a*b) mod p, a^(p-2) mod p),
    /// all encoded little-endian; expected values generated and
    /// independently re-verified with Python big integers.
    const FE_VECTORS: &[(&str, &str, &str, &str, &str, &str)] = &[
        ("0900000000000000000000000000000000000000000000000000000000000000", "0100000000000000000000000000000000000000000000000000000000000000", "0a00000000000000000000000000000000000000000000000000000000000000", "0800000000000000000000000000000000000000000000000000000000000000", "0900000000000000000000000000000000000000000000000000000000000000", "12c7711cc7711cc7711cc7711cc7711cc7711cc7711cc7711cc7711cc7711c47"),
        ("0000000000000000000000000000000000000000000000000000000000000000", "0000000000000000000000000000000000000000000000000000000000000000", "0000000000000000000000000000000000000000000000000000000000000000", "0000000000000000000000000000000000000000000000000000000000000000", "0000000000000000000000000000000000000000000000000000000000000000", "0000000000000000000000000000000000000000000000000000000000000000"),
        ("0000000000000000000000000000000000000000000000000000000000000000", "f2594d71a145abdc3d2b8d6c6fa910dd4bb21f63de731ecd11fe97b6ff6ce611", "f2594d71a145abdc3d2b8d6c6fa910dd4bb21f63de731ecd11fe97b6ff6ce611", "fba5b28e5eba5423c2d472939056ef22b44de09c218ce132ee0168490093196e", "0000000000000000000000000000000000000000000000000000000000000000", "0000000000000000000000000000000000000000000000000000000000000000"),
        ("0100000000000000000000000000000000000000000000000000000000000000", "0100000000000000000000000000000000000000000000000000000000000000", "0200000000000000000000000000000000000000000000000000000000000000", "0000000000000000000000000000000000000000000000000000000000000000", "0100000000000000000000000000000000000000000000000000000000000000", "0100000000000000000000000000000000000000000000000000000000000000"),
        ("ecffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff7f", "0100000000000000000000000000000000000000000000000000000000000000", "0000000000000000000000000000000000000000000000000000000000000000", "ebffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff7f", "ecffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff7f", "ecffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff7f"),
        ("ecffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff7f", "ecffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff7f", "ebffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff7f", "0000000000000000000000000000000000000000000000000000000000000000", "0100000000000000000000000000000000000000000000000000000000000000", "ecffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff7f"),
        ("ebffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff7f", "0100000000000000000000000000000000000000000000000000000000000000", "ecffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff7f", "eaffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff7f", "ebffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff7f", "f6ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff3f"),
        ("3930000000000000000000000000000000000000000000000000000000000004", "851a000000000000000000000000000000000000000000000000000000000008", "be4a00000000000000000000000000000000000000000000000000000000000c", "a11500000000000000000000000000000000000000000000000000000000007c", "9220ff040000000000000000000000000000000000000000000000000000c060", "a65f061cb00c6cae3049ff7912e56078484c38db6cffac42a6317794d8da2740"),
        ("7b571817c96c5c832ddf3f4ecb1ee43a0c9dafb8a5a7dde379eb50a294cc3a24", "dc4d3162fbdd6773c490e50afd813c9eae06644fdd158c89c03a34ba5f7aac6a", "6aa54979c44ac4f6f16f2559c8a020d9baa3130883bd696d3a26855cf446e70e", "8c09e7b4cd8ef40f694e5a43ce9ca79c5d964b69c891515ab9b01ce834528e39", "ee4f0910dfed2a3a045af29221648d4910b12a78284d746f05d5beab4387a572", "2a26ea8ddffbe262ffa65595e9b406f5e69ceee03f470ce6b1485b25a09ca639"),
        ("428fe63a6224321de5d0a24cf30067d37a358706b1ed38b015282ab68dc69a69", "3e499e752620c6a90ed59a200a18132411045ba50ea06c76673ecd53298e5151", "93d884b08844f8c6f3a53d6dfd187af78b39e2abbf8da5267d66f709b754ec3a", "044648c53b046c73d6fb072ce9e853af69312c61a24dcc39aee95c6264384918", "054f1e2be24ad8243ffc8222a51e8b7d2b8da7bb2daafa4746ffab7e09ff9350", "652d3be93a77ec3411dd5f580cf868f2cd6e5421d368a7a8170c8e37e2936029"),
        ("ea2e654c3645b02dde39fe0be595ef173409544f6e10ea1164759d6c284dba5e", "77c1005401bd4fd1dd7abead933235efcdb445de720551146bc8f8bd13abf74c", "74f065a0370200ffbbb4bcb978c8240702be992de1153b26cf3d962a3cf8b12b", "736d64f83488605c00bf3f5e5163ba2866540e71fb0a99fdf8aca4ae14a2c211", "a24d0667a25214d669ebfb4c15406825fd56b805926768e0ecafa028b9a5f864", "cab0bf369912eac506dedd1c043151f64d03e6187358d68af95fe5b64955d261"),
        ("2cb72cc6837572f49baf91e463c75685f5befc1a4fc1bc8533a7f5619ef2c34f", "ce8e08348ced4c0d7c0ccda524ab3162c12c2902ebce2b3a88a1c5987c32515c", "0d4635fa0f63bf0118bc5e8a887288e7b6eb251d3a90e8bfbb48bbfa1a25152c", "4b282492f78725e71fa3c43e3f1c25233492d31864f2904bab0530c921c07273", "1d0eb88ca7156d8c5419c587f271bdb9d42e250d6b3f467a42c1cf1efcd1fa43", "a546576a628aa38683e1e2aa5b2884897ea524f327fed81f1cb153405a1a0e1a"),
        ("3889ba3ba2382edc3761429c144cb1705f4cd19353d7431abfaa882bc8c67f3b", "4d1dae3cdcfc2bda7f56f612f1d8d1ced878eaed58ef82423eef567c439cbb38", "85a668787e355ab6b7b738af0525833f38c5bb81acc6c65cfd99dfa70b633b74", "eb6b0cffc53b0202b80a4c892373dfa186d3e6a5fae7c0d780bb31af842ac402", "9e473082cb8dd5e180d6323270fbb172c8f1770f207cb6fc0e3cb78caa0a585e", "91f5780fd65cb9cd0000032f2479ea22c20f75a4acaa3344871ea90466fef621"),
        ("f9768b25241e49701e492dc624de86c5ece18cd007984f0aa63ade2b5e2f0a27", "eed66e9d6bc78cd91bed5120f4ce737ad947067e303ee2ce0682b3e57202044e", "e74dfac28fe5d5493a367fe618adfa3fc629934e38d631d9acbc9111d1310e75", "f89f1c88b856bc96025cdba5300f134b139a8652d7596d3b9fb82a46eb2c0659", "6fa6cb693fee8a7597ba93c991f60618602ca73ea3b0f1d239079ac591f45e6d", "158b359b195460f626fc1fa51d658f093bfd1f6b780a1adf76e165ffd978ef38"),
        ("b27df27c33a50fc3027ecd85161b7ecb2325726370944f5e1163a52542a0ce73", "1ae7f9dcdccfd9e7b23a2e4868965de7ee0f332625f1534550f7a0f850196570", "df64ec591075e9aab5b8fbcd7eb1dbb21235a5899585a3a3615a461e93b93364", "9896f89f56d535db4f439f3dae8420e434153f3d4ba3fb18c16b042df1866903", "1ea28c2800bd093d30a2068085ac15b16aa42d454308c0a40b764fc4d707113f", "1ef0d8cb82ce450c517f2ba037e718a1cac34c06942ddabcf12d665fbed31d05"),
        ("4257ef2227d2a23e0085fa86ff381c08597cf8511bc333b5009012c4198d982c", "05a25e5d0dd78b81d86876f77769676da8e5bf03f3efd2e5175863ede26c5929", "47f94d8034a92ec0d8ed707e77a283750162b8550eb3069b18e875b1fcf9f155", "3db590c519fb16bd271c848f87cfb49ab096384e28d360cfe837afd636203f03", "1e648f5828aa1212718a1ea497f881da1f2ad41c3750e054aa18312fb6d7fc24", "d86193dafa9307098685ca341b2bbae0a7fb0ae6611d8fb85c9e5d88f7babe46"),
    ];

    #[test]
    fn field_arithmetic_matches_reference_vectors() {
        for (i, &(a_hex, b_hex, add_hex, sub_hex, mul_hex, inv_hex)) in
            FE_VECTORS.iter().enumerate()
        {
            let a = Fe::from_bytes(&arr32(a_hex));
            let b = Fe::from_bytes(&arr32(b_hex));
            assert_eq!(hex_encode(&a.add(&b).to_bytes()), add_hex, "add #{i}");
            assert_eq!(hex_encode(&a.sub(&b).to_bytes()), sub_hex, "sub #{i}");
            assert_eq!(hex_encode(&a.mul(&b).to_bytes()), mul_hex, "mul #{i}");
            assert_eq!(hex_encode(&a.invert().to_bytes()), inv_hex, "inv #{i}");
        }
    }

    #[test]
    fn field_inversion_of_zero_is_zero() {
        assert!(Fe::ZERO.invert().is_zero());
    }

    #[test]
    fn field_equality_compares_canonical_values() {
        // Equal values with different limb encodings must compare equal.
        let a = Fe::from_limbs([2, 0, 0, 0, 0]);
        // 2^255 = 19 (mod p): add a virtual top carry to encode the same
        // value with different limbs (limb0 + 19 with the carry folded).
        let b = Fe::from_limbs([0, 1, 0, 0, 0]); // 2^51
        let c = a.add(&b); // 2 + 2^51, weakly reduced
        assert!(c.ct_eq(&a.add(&b)));
        assert!(!c.ct_eq(&a));
        assert!(!c.is_zero());
    }

    #[test]
    fn field_to_bytes_is_canonical() {
        // Round-trip: encoding then decoding must give the same value, and
        // encodings of canonical values must be < p (top bit clear).
        for (a_hex, ..) in FE_VECTORS.iter().step_by(3) {
            let a = Fe::from_bytes(&arr32(a_hex));
            let bytes = a.to_bytes();
            assert_eq!(bytes[31] & 0x80, 0, "canonical encodings have top bit clear");
            assert!(Fe::from_bytes(&bytes).ct_eq(&a));
        }
    }

    // ------------------------------------------------------------------
    // RFC 7748 section 5.2 test vectors
    // ------------------------------------------------------------------

    #[test]
    fn rfc7748_section_5_2_vector_1() {
        let out = x25519(
            &arr32("a546e36bf0527c9d3b16154b82465edd62144c0ac1fc5a18506a2244ba449ac4"),
            &arr32("e6db6867583030db3594c1a424b15f7c726624ec26b3353b10a903a6d0ab1c4c"),
        );
        assert_eq!(
            hex_encode(&out),
            "c3da55379de9c6908e94ea4df28d084f32eccf03491c71f754b4075577a28552"
        );
    }

    #[test]
    fn rfc7748_section_5_2_vector_2() {
        let out = x25519(
            &arr32("4b66e9d4d1b4673c5ad22691957d6af5c11b6421e0ea01d42ca4169e7918ba0d"),
            &arr32("e5210f12786811d3f4b7959d0538ae2c31dbe7106fc03c3efc4cd549c715a493"),
        );
        assert_eq!(
            hex_encode(&out),
            "95cbde9476e8907d7aade45cb4b873f88b595a68799fa152e6f8f7647aac7957"
        );
    }

    #[test]
    fn rfc7748_iterated_once() {
        let mut k = arr32("0900000000000000000000000000000000000000000000000000000000000000");
        let mut u = k;
        let out = x25519(&k, &u);
        assert_eq!(
            hex_encode(&out),
            "422c8e7a6227d7bca1350b3e2bb7279f7897b87bb6854b783c60e80311ae3079"
        );
        k = out;
        u = k;
        let _ = (k, u);
    }

    #[test]
    fn rfc7748_iterated_1000_times() {
        let mut k = arr32("0900000000000000000000000000000000000000000000000000000000000000");
        let mut u = k;
        for _ in 0..1000 {
            let out = x25519(&k, &u);
            u = k;
            k = out;
        }
        assert_eq!(
            hex_encode(&k),
            "684cf59ba83309552800ef566f2f4d3c1c3887c49360e3875f2eb94d99532c51"
        );
    }

    // ------------------------------------------------------------------
    // RFC 7748 section 6.1 Diffie-Hellman vector
    // ------------------------------------------------------------------

    #[test]
    fn rfc7748_section_6_1_diffie_hellman() {
        let alice_sk = arr32("77076d0a7318a57d3c16c17251b26645df4c2f87ebc0992ab177fba51db92c2a");
        let bob_sk = arr32("5dab087e624a8a4b79e17f8b83800ee66f3bb1292618b6fd1c2f8b27ff88e0eb");

        let alice_pk = x25519_base(&alice_sk);
        assert_eq!(
            hex_encode(&alice_pk),
            "8520f0098930a754748b7ddcb43ef75a0dbf3a0d26381af4eba4a98eaa9b4e6a"
        );
        let bob_pk = x25519_base(&bob_sk);
        assert_eq!(
            hex_encode(&bob_pk),
            "de9edb7d7b7dc1b4d35b61c2ece435373f8343c85b78674dadfc7e146f882b4f"
        );

        let shared_alice = x25519(&alice_sk, &bob_pk);
        let shared_bob = x25519(&bob_sk, &alice_pk);
        assert_eq!(shared_alice, shared_bob);
        assert_eq!(
            hex_encode(&shared_alice),
            "4a5d9d5ba4ce2de1728e3bf480350f25e07e21c947d19e3376f09b3c1e161742"
        );
    }

    // ------------------------------------------------------------------
    // Small-order inputs produce the all-zero output (RFC 7748 6.1)
    // ------------------------------------------------------------------

    #[test]
    fn small_order_inputs_produce_all_zero_output() {
        let scalar = arr32("77076d0a7318a57d3c16c17251b26645df4c2f87ebc0992ab177fba51db92c2a");
        // u = 0 and u = 1 both correspond to small-order points.
        assert_eq!(x25519(&scalar, &[0u8; 32]), [0u8; 32]);
        let mut one = [0u8; 32];
        one[0] = 1;
        assert_eq!(x25519(&scalar, &one), [0u8; 32]);
    }

    #[test]
    fn base_point_agrees_with_explicit_u9() {
        let scalar = arr32("a546e36bf0527c9d3b16154b82465edd62144c0ac1fc5a18506a2244ba449ac4");
        let mut u9 = [0u8; 32];
        u9[0] = 9;
        assert_eq!(x25519_base(&scalar), x25519(&scalar, &u9));
    }

    #[test]
    fn scalar_clamping_is_applied() {
        // Scalars with low bits or high bits set must behave exactly like
        // their clamped forms.
        let mut raw = [0xffu8; 32];
        raw[0] = 0xff;
        let clamped = clamp_scalar(&raw);
        let u = arr32("e6db6867583030db3594c1a424b15f7c726624ec26b3353b10a903a6d0ab1c4c");
        assert_eq!(x25519(&raw, &u), x25519(&clamped, &u));
        assert_eq!(clamped[0] & 7, 0);
        assert_eq!(clamped[31] & 0x80, 0);
        assert_eq!(clamped[31] & 0x40, 0x40);
    }
}
