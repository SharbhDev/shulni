//! Pure `#![no_std]`, zero-alloc, constant-time RFC 8032 `Ed25519` signatures
//! and `ADR-0010` `COMPSIG` (`id-MLDSA65-Ed25519-SHA512`) classical leg verification.

use crate::crypto::{
    COMPSIG_M_PRIME_FIXED_BYTES, COMPSIG_RAND_BYTES, CryptoError, DomainTag, ct_eq_bytes,
};

use crate::digest::{Sha512, compsig_prehash_m_prime, sha512_digest};
use crate::wipe::{zeroize_bytes, zeroize_u64s};
use crate::x25519::Fe25519;

pub const ED25519_SEED_BYTES: usize = 32;
pub const ED25519_PUBLIC_KEY_BYTES: usize = 32;
pub const ED25519_SIGNATURE_BYTES: usize = 64;

const EDWARDS_D_BYTES: [u8; 32] = [
    0xa3, 0x78, 0x59, 0x13, 0xca, 0x4d, 0xeb, 0x75, 0xab, 0xd8, 0x41, 0x41, 0x4d, 0x0a, 0x70, 0x00,
    0x98, 0xe8, 0x79, 0x77, 0x79, 0x40, 0xc7, 0x8c, 0x73, 0xfe, 0x6f, 0x2b, 0xee, 0x6c, 0x03, 0x52,
];

const EDWARDS_2D_BYTES: [u8; 32] = [
    0x59, 0xf1, 0xb2, 0x26, 0x94, 0x9b, 0xd6, 0xeb, 0x56, 0xb1, 0x83, 0x82, 0x9a, 0x14, 0xe0, 0x00,
    0x30, 0xd1, 0xf3, 0xee, 0xf2, 0x80, 0x8e, 0x19, 0xe7, 0xfc, 0xdf, 0x56, 0xdc, 0xd9, 0x06, 0x24,
];

const SQRT_M1_BYTES: [u8; 32] = [
    0xb0, 0xa0, 0x0e, 0x4a, 0x27, 0x1b, 0xee, 0xc4, 0x78, 0xe4, 0x2f, 0xad, 0x06, 0x18, 0x43, 0x2f,
    0xa7, 0xd7, 0xfb, 0x3d, 0x99, 0x00, 0x4d, 0x2b, 0x0b, 0xdf, 0xc1, 0x4f, 0x80, 0x24, 0x83, 0x2b,
];

const BASE_X_BYTES: [u8; 32] = [
    0x1a, 0xd5, 0x25, 0x8f, 0x60, 0x2d, 0x56, 0xc9, 0xb2, 0xa7, 0x25, 0x95, 0x60, 0xc7, 0x2c, 0x69,
    0x5c, 0xdc, 0xd6, 0xfd, 0x31, 0xe2, 0xa4, 0xc0, 0xfe, 0x53, 0x6e, 0xcd, 0xd3, 0x36, 0x69, 0x21,
];

const BASE_Y_BYTES: [u8; 32] = [
    0x58, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66,
    0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66,
];

/// Subgroup order `L = 2^252 + 27742317777372353535851937790883648493` (little-endian limbs).
const SCALAR_L: [u64; 4] = [
    0x5812_631a_5cf5_d3ed,
    0x14de_f9de_a2f7_9cd6,
    0x0000_0000_0000_0000,
    0x1000_0000_0000_0000,
];

#[derive(Clone, Copy)]
struct ExtendedPoint {
    x: Fe25519,
    y: Fe25519,
    z: Fe25519,
    t: Fe25519,
}

impl ExtendedPoint {
    const IDENTITY: Self = Self {
        x: Fe25519::ZERO,
        y: Fe25519::ONE,
        z: Fe25519::ONE,
        t: Fe25519::ZERO,
    };

    fn basepoint() -> Self {
        let x = Fe25519::from_bytes(&BASE_X_BYTES);
        let y = Fe25519::from_bytes(&BASE_Y_BYTES);
        Self {
            x,
            y,
            z: Fe25519::ONE,
            t: x.mul(y),
        }
    }

    fn ct_select(choice: u64, a: Self, b: Self) -> Self {
        Self {
            x: Fe25519::ct_select(choice, a.x, b.x),
            y: Fe25519::ct_select(choice, a.y, b.y),
            z: Fe25519::ct_select(choice, a.z, b.z),
            t: Fe25519::ct_select(choice, a.t, b.t),
        }
    }

    fn zeroize(&mut self) {
        self.x.zeroize();
        self.y.zeroize();
        self.z.zeroize();
        self.t.zeroize();
    }

    /// Extended twisted Edwards doubling (`dbl-2008-hwcd`).
    fn double(self) -> Self {
        let a = self.x.square();
        let b = self.y.square();
        let zz = self.z.square();
        let c = zz.add(zz);
        let h = a.add(b);
        let xy = self.x.add(self.y);
        let e = h.sub(xy.square());
        let mut g = a.sub(b);
        g.reduce();
        let f = c.add(g);
        Self {
            x: e.mul(f),
            y: g.mul(h),
            z: f.mul(g),
            t: e.mul(h),
        }
    }

    /// Complete extended twisted Edwards addition (`add-2008-hwcd-3`, `k = 2*d`).
    fn add(self, rhs: Self) -> Self {
        let d2 = Fe25519::from_bytes(&EDWARDS_2D_BYTES);
        let a = self.y.sub(self.x).mul(rhs.y.sub(rhs.x));
        let b = self.y.add(self.x).mul(rhs.y.add(rhs.x));
        let c = self.t.mul(d2).mul(rhs.t);
        let zz = self.z.mul(rhs.z);
        let d = zz.add(zz);
        let e = b.sub(a);
        let f = d.sub(c);
        let g = d.add(c);
        let h = b.add(a);
        Self {
            x: e.mul(f),
            y: g.mul(h),
            z: f.mul(g),
            t: e.mul(h),
        }
    }

    /// Constant-time binary double-and-add scalar multiplication.
    fn scalar_mul(self, scalar: &[u8; 32]) -> Self {
        let mut acc = Self::IDENTITY;
        let mut i = 255usize;
        loop {
            acc = acc.double();
            let bit = u64::from((scalar[i >> 3] >> (i & 7)) & 1);
            let mut sum = acc.add(self);
            acc = Self::ct_select(bit, acc, sum);
            sum.zeroize();
            if i == 0 {
                break;
            }
            i -= 1;
        }
        acc
    }

    fn is_small_order(self) -> bool {
        let eight = self.double().double().double();
        ct_eq_bytes(&eight.to_bytes(), &Self::IDENTITY.to_bytes())
    }

    fn to_bytes(mut self) -> [u8; 32] {
        let mut recip = self.z.invert();
        let mut x = self.x.mul(recip);
        let mut y = self.y.mul(recip);
        let mut out = y.to_bytes();
        out[31] |= x.is_negative() << 7;
        recip.zeroize();
        x.zeroize();
        y.zeroize();
        self.zeroize();
        out
    }

    /// Strict RFC 8032 section 5.1.3 point decoding.
    fn from_bytes(bytes: &[u8; 32]) -> Result<Self, CryptoError> {
        let x_sign = bytes[31] >> 7;
        let mut y_bytes = *bytes;
        y_bytes[31] &= 0x7F;
        let y = Fe25519::from_bytes(&y_bytes);
        if !ct_eq_bytes(&y.to_bytes(), &y_bytes) {
            return Err(CryptoError::VerificationFailed);
        }

        let y2 = y.square();
        let u = y2.sub(Fe25519::ONE);
        let d = Fe25519::from_bytes(&EDWARDS_D_BYTES);
        let v = d.mul(y2).add(Fe25519::ONE);
        let v3 = v.square().mul(v);
        let v7 = v3.square().mul(v);
        let mut x = u.mul(v3).mul(u.mul(v7).pow22523());

        let vx2 = v.mul(x.square());
        if ct_eq_bytes(&vx2.to_bytes(), &u.to_bytes()) {
            // x is valid
        } else if ct_eq_bytes(&vx2.to_bytes(), &u.neg().to_bytes()) {
            x = x.mul(Fe25519::from_bytes(&SQRT_M1_BYTES));
        } else {
            return Err(CryptoError::VerificationFailed);
        }

        if x.is_zero() && x_sign == 1 {
            return Err(CryptoError::VerificationFailed);
        }
        if x.is_negative() != x_sign {
            x = x.neg();
        }
        Ok(Self {
            x,
            y,
            z: Fe25519::ONE,
            t: x.mul(y),
        })
    }
}

fn read_u64_le_slice(bytes: &[u8], off: usize) -> u64 {
    u64::from_le_bytes([
        bytes[off],
        bytes[off + 1],
        bytes[off + 2],
        bytes[off + 3],
        bytes[off + 4],
        bytes[off + 5],
        bytes[off + 6],
        bytes[off + 7],
    ])
}

fn bytes_to_u64x4(bytes: &[u8; 32]) -> [u64; 4] {
    [
        read_u64_le_slice(bytes, 0),
        read_u64_le_slice(bytes, 8),
        read_u64_le_slice(bytes, 16),
        read_u64_le_slice(bytes, 24),
    ]
}

fn sub_l_if_gte(rem: &mut [u64; 4]) {
    let mut diff = [0u64; 4];
    let mut borrow = 0u64;
    for i in 0..4 {
        let (d0, b0) = rem[i].overflowing_sub(SCALAR_L[i]);
        let (d1, b1) = d0.overflowing_sub(borrow);
        diff[i] = d1;
        borrow = u64::from(b0) | u64::from(b1);
    }
    let mask = 0u64.wrapping_sub(1 - borrow);
    for i in 0..4 {
        rem[i] = (rem[i] & !mask) | (diff[i] & mask);
    }
}

fn is_canonical_scalar(s: &[u8; 32]) -> bool {
    let limbs = bytes_to_u64x4(s);
    let mut borrow = 0u64;
    for i in 0..4 {
        let (d0, b0) = limbs[i].overflowing_sub(SCALAR_L[i]);
        let (_, b1) = d0.overflowing_sub(borrow);
        borrow = u64::from(b0) | u64::from(b1);
    }
    borrow == 1
}

fn reduce_u512_mod_l(limbs: &[u64; 8]) -> [u8; 32] {
    let mut rem = [0u64; 4];
    let mut bit_idx = 511usize;
    loop {
        let carry_in = (limbs[bit_idx >> 6] >> (bit_idx & 63)) & 1;
        let mut c = carry_in;
        for limb in &mut rem {
            let next_c = *limb >> 63;
            *limb = (*limb << 1) | c;
            c = next_c;
        }
        sub_l_if_gte(&mut rem);
        if bit_idx == 0 {
            break;
        }
        bit_idx -= 1;
    }
    let mut out = [0u8; 32];
    for i in 0..4 {
        out[i * 8..i * 8 + 8].copy_from_slice(&rem[i].to_le_bytes());
    }
    zeroize_u64s(&mut rem);
    out
}

fn reduce_scalar_64(bytes: &[u8; 64]) -> [u8; 32] {
    let mut limbs = [0u64; 8];
    for (i, slot) in limbs.iter_mut().enumerate() {
        *slot = read_u64_le_slice(bytes, i * 8);
    }
    let out = reduce_u512_mod_l(&limbs);
    zeroize_u64s(&mut limbs);
    out
}

fn scalar_mul_add(a: &[u8; 32], b: &[u8; 32], c: &[u8; 32]) -> [u8; 32] {
    let mut al = bytes_to_u64x4(a);
    let mut bl = bytes_to_u64x4(b);
    let mut cl = bytes_to_u64x4(c);
    let mut acc = [0u64; 8];

    for i in 0..4 {
        let mut carry = 0u128;
        for j in 0..4 {
            let prod = u128::from(al[i]) * u128::from(bl[j]) + u128::from(acc[i + j]) + carry;
            acc[i + j] = prod as u64;
            carry = prod >> 64;
        }
        for slot in &mut acc[(i + 4)..8] {
            let sum = u128::from(*slot) + carry;
            *slot = sum as u64;
            carry = sum >> 64;
        }
    }

    let mut carry = 0u128;
    for i in 0..4 {
        let sum = u128::from(acc[i]) + u128::from(cl[i]) + carry;
        acc[i] = sum as u64;
        carry = sum >> 64;
    }
    for slot in &mut acc[4..8] {
        let sum = u128::from(*slot) + carry;
        *slot = sum as u64;
        carry = sum >> 64;
    }

    let out = reduce_u512_mod_l(&acc);
    zeroize_u64s(&mut al);
    zeroize_u64s(&mut bl);
    zeroize_u64s(&mut cl);
    zeroize_u64s(&mut acc);
    out
}

fn clamp_scalar(s: &mut [u8; 32]) {
    s[0] &= 248;
    s[31] &= 127;
    s[31] |= 64;
}

/// Derives the compressed RFC 8032 `Ed25519` public key from a 32-byte seed.
#[must_use]
pub fn ed25519_public_key(seed: &[u8; ED25519_SEED_BYTES]) -> [u8; ED25519_PUBLIC_KEY_BYTES] {
    let mut h = sha512_digest(seed);
    let mut s = [0u8; 32];
    s.copy_from_slice(&h[..32]);
    clamp_scalar(&mut s);
    let mut pt = ExtendedPoint::basepoint().scalar_mul(&s);
    let pk = pt.to_bytes();
    pt.zeroize();
    zeroize_bytes(&mut h);
    zeroize_bytes(&mut s);
    pk
}

/// Computes a deterministic RFC 8032 `Ed25519` signature over `msg`.
#[must_use]
pub fn ed25519_sign(seed: &[u8; ED25519_SEED_BYTES], msg: &[u8]) -> [u8; ED25519_SIGNATURE_BYTES] {
    let mut h = sha512_digest(seed);
    let mut s = [0u8; 32];
    s.copy_from_slice(&h[..32]);
    clamp_scalar(&mut s);
    let mut prefix = [0u8; 32];
    prefix.copy_from_slice(&h[32..64]);

    let mut pk_pt = ExtendedPoint::basepoint().scalar_mul(&s);
    let pk = pk_pt.to_bytes();
    pk_pt.zeroize();

    let mut r_hasher = Sha512::new();
    r_hasher.update(&prefix);
    r_hasher.update(msg);
    let mut r_hash = r_hasher.finalize();
    let mut r = reduce_scalar_64(&r_hash);
    let mut r_pt = ExtendedPoint::basepoint().scalar_mul(&r);
    let r_enc = r_pt.to_bytes();
    r_pt.zeroize();

    let mut k_hasher = Sha512::new();
    k_hasher.update(&r_enc);
    k_hasher.update(&pk);
    k_hasher.update(msg);
    let mut k_hash = k_hasher.finalize();
    let mut k = reduce_scalar_64(&k_hash);

    let s_sig = scalar_mul_add(&k, &s, &r);
    let mut sig = [0u8; ED25519_SIGNATURE_BYTES];
    sig[..32].copy_from_slice(&r_enc);
    sig[32..64].copy_from_slice(&s_sig);

    zeroize_bytes(&mut h);
    zeroize_bytes(&mut s);
    zeroize_bytes(&mut prefix);
    zeroize_bytes(&mut r_hash);
    zeroize_bytes(&mut r);
    zeroize_bytes(&mut k_hash);
    zeroize_bytes(&mut k);
    sig
}

/// Verifies an RFC 8032 `Ed25519` signature with strict canonical scalar and point checks.
pub fn ed25519_verify(
    pk: &[u8; ED25519_PUBLIC_KEY_BYTES],
    msg: &[u8],
    sig: &[u8; ED25519_SIGNATURE_BYTES],
) -> Result<(), CryptoError> {
    let mut r_bytes = [0u8; 32];
    let mut s_bytes = [0u8; 32];
    r_bytes.copy_from_slice(&sig[..32]);
    s_bytes.copy_from_slice(&sig[32..64]);
    if !is_canonical_scalar(&s_bytes) {
        return Err(CryptoError::VerificationFailed);
    }

    let a_pt = ExtendedPoint::from_bytes(pk)?;
    if a_pt.is_small_order() {
        return Err(CryptoError::VerificationFailed);
    }
    let r_pt = ExtendedPoint::from_bytes(&r_bytes)?;
    if r_pt.is_small_order() {
        return Err(CryptoError::VerificationFailed);
    }

    let mut k_hasher = Sha512::new();
    k_hasher.update(&r_bytes);
    k_hasher.update(pk);
    k_hasher.update(msg);
    let k = reduce_scalar_64(&k_hasher.finalize());

    let lhs = ExtendedPoint::basepoint().scalar_mul(&s_bytes).to_bytes();
    let rhs = r_pt.add(a_pt.scalar_mul(&k)).to_bytes();
    if ct_eq_bytes(&lhs, &rhs) {
        Ok(())
    } else {
        Err(CryptoError::VerificationFailed)
    }
}

/// Verifies the classical `Ed25519` leg of `ADR-0010` `COMPSIG-MLDSA65-Ed25519-SHA512`.
pub fn ed25519_verify_compsig_leg(
    vk: &[u8; ED25519_PUBLIC_KEY_BYTES],
    ctx: DomainTag<'_>,
    r: &[u8; COMPSIG_RAND_BYTES],
    msg: &[u8],
    sig: &[u8; ED25519_SIGNATURE_BYTES],
) -> Result<(), CryptoError> {
    let mut m_prime_buf = [0u8; COMPSIG_M_PRIME_FIXED_BYTES + 64];
    let len = compsig_prehash_m_prime(msg, ctx.as_str().as_bytes(), r, &mut m_prime_buf)?;
    ed25519_verify(vk, &m_prime_buf[..len], sig)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scalar_mul_add_constant_time_carry_propagation_matches_mod_l() {
        let zero = [0u8; 32];
        assert_eq!(scalar_mul_add(&zero, &zero, &zero), zero);

        // (2^256 - 1)^2 + (2^256 - 1) = (2^256 - 1) * 2^256.
        let max_s = [0xFFu8; 32];
        let expected_limbs = [0u64, 0, 0, 0, u64::MAX, u64::MAX, u64::MAX, u64::MAX];
        assert_eq!(
            scalar_mul_add(&max_s, &max_s, &max_s),
            reduce_u512_mod_l(&expected_limbs)
        );

        let low = [
            0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00,
        ];
        let high_carry = [
            0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFE, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF,
            0xFF, 0xFF, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xFF, 0xFF, 0xFF, 0xFF,
            0xFF, 0xFF, 0xFF, 0x7F,
        ];
        assert_eq!(
            scalar_mul_add(&high_carry, &max_s, &low),
            scalar_mul_add(&max_s, &high_carry, &low)
        );
        assert_eq!(
            scalar_mul_add(&high_carry, &low, &max_s),
            scalar_mul_add(&low, &high_carry, &max_s)
        );
    }

    #[test]
    fn ed25519_verify_rejects_identity_and_small_order_forgery_points() {
        // Identity point (0, 1) has encoded form [1, 0, ..., 0]; with R = identity and s = 0,
        // unguarded [s]B == R + [k]A accepts every message.
        let mut identity_pk = [0u8; 32];
        identity_pk[0] = 1;
        let mut forged_sig = [0u8; 64];
        forged_sig[0] = 1;
        assert_eq!(
            ed25519_verify(&identity_pk, b"any message", &forged_sig),
            Err(CryptoError::VerificationFailed)
        );

        // Order-2 torsion point (0, -1) = p - 1 = [0xec, 0xff, ..., 0x7f]
        let mut order2_pk = [0xffu8; 32];
        order2_pk[0] = 0xec;
        order2_pk[31] = 0x7f;
        let mut order2_sig = [0u8; 64];
        order2_sig[..32].copy_from_slice(&order2_pk);
        assert_eq!(
            ed25519_verify(&order2_pk, b"forged", &order2_sig),
            Err(CryptoError::VerificationFailed)
        );
    }

    #[test]
    fn ed25519_sign_verify_roundtrip_and_rejects_bit_flip() {
        let seed = [0x5Au8; ED25519_SEED_BYTES];
        let pk = ed25519_public_key(&seed);
        let msg = b"shulni ed25519 hardening roundtrip";
        let sig = ed25519_sign(&seed, msg);
        assert!(ed25519_verify(&pk, msg, &sig).is_ok());

        let mut bad_msg = *msg;
        bad_msg[0] ^= 0x01;
        assert_eq!(
            ed25519_verify(&pk, &bad_msg, &sig),
            Err(CryptoError::VerificationFailed)
        );

        let mut bad_sig = sig;
        bad_sig[63] ^= 0x01;
        assert_eq!(
            ed25519_verify(&pk, msg, &bad_sig),
            Err(CryptoError::VerificationFailed)
        );
    }
}
