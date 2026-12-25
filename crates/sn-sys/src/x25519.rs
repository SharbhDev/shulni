//! Pure `#![no_std]`, zero-alloc, constant-time RFC 7748 `X25519` over `GF(2^255 - 19)`.

use core::hint::black_box;
use sn_base::{CryptoError, ct_eq_bytes};

pub const X25519_KEY_BYTES: usize = 32;
pub const X25519_BASEPOINT: [u8; X25519_KEY_BYTES] = [
    9, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
];

const MASK51: u64 = (1u64 << 51) - 1;
const FOUR_P0: u64 = (1u64 << 53) - 76;
const FOUR_P_LIMB: u64 = (1u64 << 53) - 4;
const A24: u128 = 121_665;

fn read_u64_le(bytes: &[u8; 32], off: usize) -> u64 {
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

pub(crate) fn zeroize(buf: &mut [u8]) {
    for b in buf.iter_mut() {
        *b = 0;
    }
    let _ = black_box(buf);
}

/// Field element mod `2^255 - 19` in 5×51-bit radix.
#[derive(Clone, Copy)]
pub(crate) struct Fe25519([u64; 5]);

impl Fe25519 {
    pub(crate) const ZERO: Self = Self([0; 5]);
    pub(crate) const ONE: Self = Self([1, 0, 0, 0, 0]);

    pub(crate) fn from_bytes(bytes: &[u8; 32]) -> Self {
        let l0 = read_u64_le(bytes, 0);
        let l1 = read_u64_le(bytes, 6);
        let l2 = read_u64_le(bytes, 12);
        let l3 = read_u64_le(bytes, 19);
        let l4 = read_u64_le(bytes, 24);
        Self([
            l0 & MASK51,
            (l1 >> 3) & MASK51,
            (l2 >> 6) & MASK51,
            (l3 >> 1) & MASK51,
            (l4 >> 12) & MASK51,
        ])
    }

    pub(crate) fn reduce(&mut self) {
        let t = &mut self.0;
        let mut c = t[0] >> 51;
        t[0] &= MASK51;
        t[1] += c;
        c = t[1] >> 51;
        t[1] &= MASK51;
        t[2] += c;
        c = t[2] >> 51;
        t[2] &= MASK51;
        t[3] += c;
        c = t[3] >> 51;
        t[3] &= MASK51;
        t[4] += c;
        c = t[4] >> 51;
        t[4] &= MASK51;
        t[0] += c * 19;
        c = t[0] >> 51;
        t[0] &= MASK51;
        t[1] += c;
    }

    pub(crate) fn add(self, rhs: Self) -> Self {
        Self([
            self.0[0] + rhs.0[0],
            self.0[1] + rhs.0[1],
            self.0[2] + rhs.0[2],
            self.0[3] + rhs.0[3],
            self.0[4] + rhs.0[4],
        ])
    }

    pub(crate) fn sub(self, rhs: Self) -> Self {
        Self([
            (self.0[0] + FOUR_P0) - rhs.0[0],
            (self.0[1] + FOUR_P_LIMB) - rhs.0[1],
            (self.0[2] + FOUR_P_LIMB) - rhs.0[2],
            (self.0[3] + FOUR_P_LIMB) - rhs.0[3],
            (self.0[4] + FOUR_P_LIMB) - rhs.0[4],
        ])
    }

    pub(crate) fn neg(mut self) -> Self {
        self.reduce();
        Self::ZERO.sub(self)
    }

    pub(crate) fn mul(self, rhs: Self) -> Self {
        let a0 = u128::from(self.0[0]);
        let a1 = u128::from(self.0[1]);
        let a2 = u128::from(self.0[2]);
        let a3 = u128::from(self.0[3]);
        let a4 = u128::from(self.0[4]);

        let b0 = u128::from(rhs.0[0]);
        let b1 = u128::from(rhs.0[1]);
        let b2 = u128::from(rhs.0[2]);
        let b3 = u128::from(rhs.0[3]);
        let b4 = u128::from(rhs.0[4]);

        let b1_19 = b1 * 19;
        let b2_19 = b2 * 19;
        let b3_19 = b3 * 19;
        let b4_19 = b4 * 19;

        let mut d0 = a0 * b0 + a1 * b4_19 + a2 * b3_19 + a3 * b2_19 + a4 * b1_19;
        let mut d1 = a0 * b1 + a1 * b0 + a2 * b4_19 + a3 * b3_19 + a4 * b2_19;
        let mut d2 = a0 * b2 + a1 * b1 + a2 * b0 + a3 * b4_19 + a4 * b3_19;
        let mut d3 = a0 * b3 + a1 * b2 + a2 * b1 + a3 * b0 + a4 * b4_19;
        let mut d4 = a0 * b4 + a1 * b3 + a2 * b2 + a3 * b1 + a4 * b0;

        let mut c = d0 >> 51;
        d0 &= u128::from(MASK51);
        d1 += c;
        c = d1 >> 51;
        d1 &= u128::from(MASK51);
        d2 += c;
        c = d2 >> 51;
        d2 &= u128::from(MASK51);
        d3 += c;
        c = d3 >> 51;
        d3 &= u128::from(MASK51);
        d4 += c;
        c = d4 >> 51;
        d4 &= u128::from(MASK51);
        d0 += c * 19;
        c = d0 >> 51;
        d0 &= u128::from(MASK51);
        d1 += c;

        Self([d0 as u64, d1 as u64, d2 as u64, d3 as u64, d4 as u64])
    }

    pub(crate) fn square(self) -> Self {
        self.mul(self)
    }

    pub(crate) fn pow2k(self, k: usize) -> Self {
        let mut out = self;
        for _ in 0..k {
            out = out.square();
        }
        out
    }

    fn mul_a24(self) -> Self {
        let mut d0 = u128::from(self.0[0]) * A24;
        let mut d1 = u128::from(self.0[1]) * A24;
        let mut d2 = u128::from(self.0[2]) * A24;
        let mut d3 = u128::from(self.0[3]) * A24;
        let mut d4 = u128::from(self.0[4]) * A24;

        let mut c = d0 >> 51;
        d0 &= u128::from(MASK51);
        d1 += c;
        c = d1 >> 51;
        d1 &= u128::from(MASK51);
        d2 += c;
        c = d2 >> 51;
        d2 &= u128::from(MASK51);
        d3 += c;
        c = d3 >> 51;
        d3 &= u128::from(MASK51);
        d4 += c;
        c = d4 >> 51;
        d4 &= u128::from(MASK51);
        d0 += c * 19;
        c = d0 >> 51;
        d0 &= u128::from(MASK51);
        d1 += c;

        Self([d0 as u64, d1 as u64, d2 as u64, d3 as u64, d4 as u64])
    }

    fn pow22501_and_11(self) -> (Self, Self) {
        let t0 = self.square();
        let t1 = t0.pow2k(2).mul(self);
        let t0 = t0.mul(t1);
        let t2 = t0.square();
        let t1 = t1.mul(t2);
        let t2 = t1.pow2k(5).mul(t1);
        let t3 = t2.pow2k(10).mul(t2);
        let t3 = t3.pow2k(20).mul(t3);
        let t3 = t3.pow2k(10).mul(t2);
        let t4 = t3.pow2k(50).mul(t3);
        let t4 = t4.pow2k(100).mul(t4);
        let t4 = t4.pow2k(50).mul(t3);
        (t4, t0)
    }

    /// Multiplicative inverse via Fermat's little theorem `self^(2^255 - 21) mod p`.
    pub(crate) fn invert(self) -> Self {
        let (t4, t0) = self.pow22501_and_11();
        t4.pow2k(5).mul(t0)
    }

    /// Computes `self^((p - 5) / 8) = self^(2^252 - 3) mod p`.
    pub(crate) fn pow22523(self) -> Self {
        let (t4, _) = self.pow22501_and_11();
        t4.pow2k(2).mul(self)
    }

    pub(crate) fn to_bytes(mut self) -> [u8; 32] {
        self.reduce();
        self.reduce();

        let [mut h0, mut h1, mut h2, mut h3, mut h4] = self.0;
        let mut q = (h0 + 19) >> 51;
        q = (h1 + q) >> 51;
        q = (h2 + q) >> 51;
        q = (h3 + q) >> 51;
        q = (h4 + q) >> 51;

        h0 += 19 * q;
        let mut c = h0 >> 51;
        h0 &= MASK51;
        h1 += c;
        c = h1 >> 51;
        h1 &= MASK51;
        h2 += c;
        c = h2 >> 51;
        h2 &= MASK51;
        h3 += c;
        c = h3 >> 51;
        h3 &= MASK51;
        h4 += c;
        h4 &= MASK51;

        let mut out = [0u8; 32];
        out[0..8].copy_from_slice(&(h0 | (h1 << 51)).to_le_bytes());
        let w1 = (h1 >> 13) | (h2 << 38);
        out[8..16].copy_from_slice(&w1.to_le_bytes());
        let w2 = (h2 >> 26) | (h3 << 25);
        out[16..24].copy_from_slice(&w2.to_le_bytes());
        let w3 = (h3 >> 39) | (h4 << 12);
        out[24..32].copy_from_slice(&w3.to_le_bytes());
        out
    }

    pub(crate) fn is_negative(self) -> u8 {
        self.to_bytes()[0] & 1
    }

    pub(crate) fn is_zero(self) -> bool {
        ct_eq_bytes(&self.to_bytes(), &[0u8; 32])
    }

    pub(crate) fn zeroize(&mut self) {
        self.0.fill(0);
        let _ = black_box(&mut self.0);
    }

    pub(crate) fn ct_select(choice: u64, a: Self, b: Self) -> Self {
        let mask = 0u64.wrapping_sub(choice);
        Self([
            a.0[0] ^ (mask & (a.0[0] ^ b.0[0])),
            a.0[1] ^ (mask & (a.0[1] ^ b.0[1])),
            a.0[2] ^ (mask & (a.0[2] ^ b.0[2])),
            a.0[3] ^ (mask & (a.0[3] ^ b.0[3])),
            a.0[4] ^ (mask & (a.0[4] ^ b.0[4])),
        ])
    }
}

#[inline]
fn cswap(swap: u64, x: &mut Fe25519, y: &mut Fe25519) {
    let mask = 0u64.wrapping_sub(swap);
    for i in 0..5 {
        let t = mask & (x.0[i] ^ y.0[i]);
        x.0[i] ^= t;
        y.0[i] ^= t;
    }
}

/// Computes the constant-time RFC 7748 `X25519` scalar multiplication.
#[must_use]
pub fn x25519(scalar: &[u8; X25519_KEY_BYTES], u_coord: &[u8; X25519_KEY_BYTES]) -> [u8; 32] {
    let mut k = *scalar;
    k[0] &= 248;
    k[31] &= 127;
    k[31] |= 64;

    let x1 = Fe25519::from_bytes(u_coord);
    let mut x2 = Fe25519::ONE;
    let mut z2 = Fe25519::ZERO;
    let mut x3 = x1;
    let mut z3 = Fe25519::ONE;
    let mut swap = 0u64;

    let mut t = 254usize;
    loop {
        let kt = u64::from((k[t >> 3] >> (t & 7)) & 1);
        swap ^= kt;
        cswap(swap, &mut x2, &mut x3);
        cswap(swap, &mut z2, &mut z3);
        swap = kt;

        let a = x2.add(z2);
        let aa = a.square();
        let b = x2.sub(z2);
        let bb = b.square();
        let e = aa.sub(bb);
        let c = x3.add(z3);
        let d = x3.sub(z3);
        let da = d.mul(a);
        let cb = c.mul(b);

        x3 = da.add(cb).square();
        z3 = x1.mul(da.sub(cb).square());
        x2 = aa.mul(bb);
        z2 = e.mul(aa.add(e.mul_a24()));

        if t == 0 {
            break;
        }
        t -= 1;
    }

    cswap(swap, &mut x2, &mut x3);
    cswap(swap, &mut z2, &mut z3);
    zeroize(&mut k);

    let mut inv_z2 = z2.invert();
    let mut res = x2.mul(inv_z2);
    let out = res.to_bytes();
    x2.zeroize();
    z2.zeroize();
    x3.zeroize();
    z3.zeroize();
    inv_z2.zeroize();
    res.zeroize();
    out
}

/// Derives an `X25519` public key from a private scalar.
#[must_use]
pub fn x25519_basepoint(scalar: &[u8; X25519_KEY_BYTES]) -> [u8; X25519_KEY_BYTES] {
    x25519(scalar, &X25519_BASEPOINT)
}

/// Computes `X25519` and rejects all-zero scalars and low-order all-zero outputs in constant time.
pub fn x25519_checked(
    scalar: &[u8; X25519_KEY_BYTES],
    peer_pk: &[u8; X25519_KEY_BYTES],
) -> Result<[u8; X25519_KEY_BYTES], CryptoError> {
    if ct_eq_bytes(scalar, &[0u8; X25519_KEY_BYTES]) {
        return Err(CryptoError::VerificationFailed);
    }
    let ss = x25519(scalar, peer_pk);
    if ct_eq_bytes(&ss, &[0u8; X25519_KEY_BYTES]) {
        return Err(CryptoError::VerificationFailed);
    }
    Ok(ss)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn x25519_checked_rejects_all_zero_scalar() {
        let zero = [0u8; X25519_KEY_BYTES];
        assert_eq!(
            x25519_checked(&zero, &X25519_BASEPOINT),
            Err(CryptoError::VerificationFailed)
        );
    }
}
