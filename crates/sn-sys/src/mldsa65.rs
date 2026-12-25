//! Pure `#![no_std]`, zero-alloc FIPS 204 `ML-DSA-65` and full hybrid `COMPSIG`
//! (`id-MLDSA65-Ed25519-SHA512`) wire-compatible with Track A `srx-pqc-sys` (`ADR-0010`).

use core::hint::black_box;

use sn_base::{
    COMPSIG_M_PRIME_FIXED_BYTES, COMPSIG_MLDSA65_ED25519_LABEL, COMPSIG_RAND_BYTES, CryptoError,
    ct_eq_bytes, validate_compsig_oid,
};

use crate::digest::compsig_prehash_m_prime;
use crate::ed25519::{
    ED25519_PUBLIC_KEY_BYTES, ED25519_SEED_BYTES, ED25519_SIGNATURE_BYTES, ed25519_public_key,
    ed25519_sign, ed25519_verify,
};
use crate::sha3::{SHAKE128_RATE_BYTES, SHAKE256_RATE_BYTES, Shake128, Shake256, shake256_xof};

/// FIPS 204 `ML-DSA-65` key generation seed length in bytes.
pub const MLDSA65_SEED_BYTES: usize = 32;

/// FIPS 204 `ML-DSA-65` signing randomness length in bytes.
pub const MLDSA65_RND_BYTES: usize = 32;

/// FIPS 204 `ML-DSA-65` verification (public) key length in bytes.
pub const MLDSA65_VK_BYTES: usize = sn_base::MLDSA65_VK_BYTES;

/// FIPS 204 `ML-DSA-65` signing (private) key length in bytes.
pub const MLDSA65_SK_BYTES: usize = 4032;

/// FIPS 204 `ML-DSA-65` signature length in bytes.
pub const MLDSA65_SIG_BYTES: usize = sn_base::MLDSA65_SIG_BYTES;

/// FIPS 204 `ML-DSA-65` maximum context string length in bytes.
pub const MLDSA65_MAX_CTX_BYTES: usize = sn_base::MLDSA65_MAX_CTX_BYTES;

/// Compact `McuStaticVault` seed length expanded into a 64-byte `COMPSIG` keypair seed.
pub const COMPSIG_SEED32_BYTES: usize = 32;

/// Full hybrid `COMPSIG` key generation seed length (`ML-DSA-65` 32 B + `Ed25519` 32 B).
pub const COMPSIG_KEYGEN_SEED_BYTES: usize = MLDSA65_SEED_BYTES + ED25519_SEED_BYTES;

/// Full hybrid `COMPSIG` signing randomness length (`r` 32 B + `ML-DSA-65` 32 B).
pub const COMPSIG_SIGN_RAND_BYTES: usize = COMPSIG_RAND_BYTES + MLDSA65_RND_BYTES;

/// Full hybrid `COMPSIG` verification (public) key length (`1952 + 32 = 1984 B`).
pub const COMPSIG_VK_BYTES: usize = sn_base::COMPSIG_VK_BYTES;

/// Full hybrid `COMPSIG` signing (private) key length (`4032 + 32 = 4064 B`).
pub const COMPSIG_SK_BYTES: usize = MLDSA65_SK_BYTES + ED25519_SEED_BYTES;

/// Full hybrid `COMPSIG` signature length (`r` 32 B + `ML-DSA-65` 3309 B + `Ed25519` 64 B).
pub const COMPSIG_SIG_BYTES: usize = sn_base::COMPSIG_SIG_BYTES;

// FIPS 204 Table 1 / Table 2 parameters for ML-DSA-65.
const N: usize = 256;
const Q: u32 = 8_380_417;
const Q_I32: i32 = 8_380_417;
const Q_U64: u64 = 8_380_417;
const D: usize = 13;
const TAU: usize = 49;
const LAMBDA_BYTES: usize = 48;
const GAMMA1: u32 = 1 << 19; // 524_288
const GAMMA2: u32 = (Q - 1) / 32; // 261_888
const K: usize = 6;
const L: usize = 5;
const ETA: u32 = 4;
const BETA: u32 = 196;
const OMEGA: usize = 55;
const INV_256: u32 = 8_347_681;
const ZETA_ROOT: u64 = 1_753;

// floor(2^64 / 8_380_417) for exact division-free Barrett reduction of products < Q^2.
const BARRETT_MU: u128 = 2_201_172_575_745;

const T1_POLY_BYTES: usize = 320;
const T0_POLY_BYTES: usize = 416;
const S_POLY_BYTES: usize = 128;
const W1_POLY_BYTES: usize = 128;
const W1_TOTAL_BYTES: usize = K * W1_POLY_BYTES; // 768
const Z_POLY_BYTES: usize = 640;
const HINT_BYTES: usize = OMEGA + K; // 61
const TR_BYTES: usize = 64;
const MU_BYTES: usize = 64;
const RHO_BYTES: usize = 32;
const RHO_PRIME_BYTES: usize = 64;
const KEY_BYTES: usize = 32;

const MAX_SIGN_KAPPA: u16 = u16::MAX - (L as u16);

type Poly = [u32; N];

const fn bitrev8(mut x: u8) -> u8 {
    let mut r = 0u8;
    let mut i = 0;
    while i < 8 {
        r = (r << 1) | (x & 1);
        x >>= 1;
        i += 1;
    }
    r
}

const fn pow_mod_q(mut base: u64, mut exp: u8) -> u32 {
    let mut acc = 1u64;
    base %= Q_U64;
    while exp > 0 {
        if (exp & 1) == 1 {
            acc = (acc * base) % Q_U64;
        }
        base = (base * base) % Q_U64;
        exp >>= 1;
    }
    acc as u32
}

const fn build_zetas() -> [u32; N] {
    let mut out = [0u32; N];
    let mut i = 0usize;
    while i < N {
        out[i] = pow_mod_q(ZETA_ROOT, bitrev8(i as u8));
        i += 1;
    }
    out
}

const ZETAS: [u32; N] = build_zetas();

fn zeroize_bytes(buf: &mut [u8]) {
    for b in buf.iter_mut() {
        *b = 0;
    }
    let _ = black_box(buf);
}

fn zeroize_poly(p: &mut Poly) {
    for c in p.iter_mut() {
        *c = 0;
    }
    let _ = black_box(p);
}

fn zeroize_i32_poly(p: &mut [i32; N]) {
    for c in p.iter_mut() {
        *c = 0;
    }
    let _ = black_box(p);
}

fn zeroize_polys<const M: usize>(ps: &mut [Poly; M]) {
    for p in ps.iter_mut() {
        zeroize_poly(p);
    }
}

fn is_all_zero(slice: &[u8]) -> bool {
    let mut acc = 0u8;
    for &b in slice {
        acc |= b;
    }
    black_box(acc) == 0
}

#[inline]
fn cond_sub_q(x: u32) -> u32 {
    let diff = x.wrapping_sub(Q);
    let mask = 0u32.wrapping_sub(diff >> 31);
    diff.wrapping_add(Q & mask)
}

#[inline]
fn add_q(a: u32, b: u32) -> u32 {
    cond_sub_q(a + b)
}

#[inline]
fn sub_q(a: u32, b: u32) -> u32 {
    cond_sub_q(a + Q - b)
}

#[inline]
fn neg_q(a: u32) -> u32 {
    cond_sub_q(Q - a)
}

#[inline]
fn mul_q(a: u32, b: u32) -> u32 {
    let prod = u64::from(a) * u64::from(b);
    let q_hat = ((u128::from(prod) * BARRETT_MU) >> 64) as u64;
    let rem = prod - q_hat * Q_U64;
    cond_sub_q(rem as u32)
}

#[inline]
fn to_centered(x: u32) -> i32 {
    let v = x as i32;
    let mask = ((Q_I32 / 2) - v) >> 31;
    v - (mask & Q_I32)
}

#[inline]
fn poly_norm_exceeds(p: &Poly, bound: u32) -> bool {
    let mut fail = 0u32;
    for &c in p {
        fail |= u32::from(to_centered(c).unsigned_abs() >= bound);
    }
    black_box(fail) != 0
}

#[inline]
fn poly_norm_i32_exceeds(p: &[i32; N], bound: u32) -> bool {
    let mut fail = 0u32;
    for &c in p {
        fail |= u32::from(c.unsigned_abs() >= bound);
    }
    black_box(fail) != 0
}

/// Forward FIPS 204 NTT (Cooley-Tukey, bit-reversed order).
fn ntt(a: &mut Poly) {
    let mut m = 0usize;
    let mut len = 128usize;
    while len >= 1 {
        let mut start = 0usize;
        while start < N {
            m += 1;
            let z = ZETAS[m];
            let mut j = start;
            while j < start + len {
                let t = mul_q(z, a[j + len]);
                a[j + len] = sub_q(a[j], t);
                a[j] = add_q(a[j], t);
                j += 1;
            }
            start += 2 * len;
        }
        len >>= 1;
    }
}

/// Inverse FIPS 204 NTT (Gentleman-Sande, scaled by `256^-1 mod Q`).
fn inv_ntt(a: &mut Poly) {
    let mut m = N;
    let mut len = 1usize;
    while len < N {
        let mut start = 0usize;
        while start < N {
            m -= 1;
            let z = neg_q(ZETAS[m]);
            let mut j = start;
            while j < start + len {
                let t = a[j];
                a[j] = add_q(t, a[j + len]);
                a[j + len] = mul_q(sub_q(t, a[j + len]), z);
                j += 1;
            }
            start += 2 * len;
        }
        len <<= 1;
    }
    for coeff in a.iter_mut() {
        *coeff = mul_q(*coeff, INV_256);
    }
}

#[inline]
fn poly_add_assign(dst: &mut Poly, rhs: &Poly) {
    for i in 0..N {
        dst[i] = add_q(dst[i], rhs[i]);
    }
}

#[inline]
fn poly_mul_acc(acc: &mut Poly, a: &Poly, b: &Poly) {
    for i in 0..N {
        acc[i] = add_q(acc[i], mul_q(a[i], b[i]));
    }
}

#[inline]
fn poly_pointwise_mul(a: &Poly, b: &Poly) -> Poly {
    let mut out = [0u32; N];
    for i in 0..N {
        out[i] = mul_q(a[i], b[i]);
    }
    out
}

/// Branchless FIPS 204 Algorithm 35 (`Power2Round`).
#[inline]
fn power2round(r: u32) -> (u32, i32) {
    let r0_u = (r & 8191) as i32;
    let mask = (4096 - r0_u) >> 31;
    let r0 = r0_u - (8192 & mask);
    let r1 = ((r as i32 - r0) >> D) as u32;
    (r1, r0)
}

/// Branchless FIPS 204 Algorithm 36 (`Decompose`) verified exact for all `0..Q`.
#[inline]
fn decompose(r: u32) -> (u32, i32) {
    let mut r1 = (r + 127) >> 7;
    r1 = (r1 * 1025 + (1 << 21)) >> 22;
    r1 &= 15;
    let mut r0 = (r as i32) - (r1 as i32) * (2 * GAMMA2 as i32);
    let mask = (((Q_I32 - 1) / 2) - r0) >> 31;
    r0 -= mask & Q_I32;
    (r1, r0)
}

/// FIPS 204 Algorithm 39 (`MakeHint`).
#[inline]
fn make_hint(z: u32, r: u32) -> u8 {
    let (r1, _) = decompose(r);
    let (v1, _) = decompose(add_q(r, z));
    u8::from(r1 != v1)
}

/// FIPS 204 Algorithm 40 (`UseHint`).
#[inline]
fn use_hint(h: u8, r: u32) -> u32 {
    let (r1, r0) = decompose(r);
    if h == 1 {
        if r0 > 0 {
            (r1 + 1) & 15
        } else {
            (r1 + 15) & 15
        }
    } else {
        r1
    }
}

/// FIPS 204 Algorithm 30 (`RejNTTPoly`) streaming `SHAKE128` matrix entry `A_hat[r][s]`.
fn rej_ntt_poly(rho: &[u8; RHO_BYTES], s: u8, r: u8) -> Poly {
    let mut xof = Shake128::new();
    xof.update(rho);
    xof.update(&[s, r]);
    let mut reader = xof.finalize_xof();

    let mut out = [0u32; N];
    let mut buf = [0u8; SHAKE128_RATE_BYTES];
    let mut count = 0usize;
    while count < N {
        reader.squeeze(&mut buf);
        let mut idx = 0usize;
        while idx + 3 <= SHAKE128_RATE_BYTES && count < N {
            let b0 = u32::from(buf[idx]);
            let b1 = u32::from(buf[idx + 1]);
            let b2 = u32::from(buf[idx + 2] & 0x7F);
            idx += 3;
            let val = b0 | (b1 << 8) | (b2 << 16);
            if val < Q {
                out[count] = val;
                count += 1;
            }
        }
    }
    out
}

/// FIPS 204 Algorithm 31 (`RejBoundedPoly`) with `eta = 4`.
fn rej_bounded_poly(rho_prime: &[u8; RHO_PRIME_BYTES], nonce: u16) -> Poly {
    let mut xof = Shake256::new();
    xof.update(rho_prime);
    xof.update(&nonce.to_le_bytes());
    let mut reader = xof.finalize_xof();

    let mut out = [0u32; N];
    let mut buf = [0u8; SHAKE256_RATE_BYTES];
    let mut count = 0usize;
    while count < N {
        reader.squeeze(&mut buf);
        for &byte in &buf {
            if count == N {
                break;
            }
            let t0 = u32::from(byte & 0x0F);
            if t0 < 9 {
                out[count] = sub_q(ETA, t0);
                count += 1;
            }
            if count == N {
                break;
            }
            let t1 = u32::from(byte >> 4);
            if t1 < 9 {
                out[count] = sub_q(ETA, t1);
                count += 1;
            }
        }
    }
    zeroize_bytes(&mut buf);
    out
}

/// FIPS 204 Algorithm 29 (`SampleInBall`) with `tau = 49`.
fn sample_in_ball(c_tilde: &[u8; LAMBDA_BYTES]) -> Poly {
    let mut xof = Shake256::new();
    xof.update(c_tilde);
    let mut reader = xof.finalize_xof();

    let mut buf = [0u8; SHAKE256_RATE_BYTES];
    reader.squeeze(&mut buf);
    let mut signs = u64::from_le_bytes([
        buf[0], buf[1], buf[2], buf[3], buf[4], buf[5], buf[6], buf[7],
    ]);
    let mut pos = 8usize;

    let mut c = [0u32; N];
    let mut i = N - TAU;
    while i < N {
        let j = loop {
            if pos == buf.len() {
                reader.squeeze(&mut buf);
                pos = 0;
            }
            let b = usize::from(buf[pos]);
            pos += 1;
            if b <= i {
                break b;
            }
        };
        c[i] = c[j];
        c[j] = if (signs & 1) == 1 { Q - 1 } else { 1 };
        signs >>= 1;
        i += 1;
    }
    c
}

/// Unpacks 20-bit signed coefficients (`z` or `y`) as `GAMMA1 - v mod Q`.
fn unpack_gamma1_poly(bytes: &[u8; Z_POLY_BYTES]) -> Poly {
    let mut out = [0u32; N];
    let mut i = 0usize;
    let mut off = 0usize;
    while i < N {
        let b0 = u32::from(bytes[off]);
        let b1 = u32::from(bytes[off + 1]);
        let b2 = u32::from(bytes[off + 2]);
        let b3 = u32::from(bytes[off + 3]);
        let b4 = u32::from(bytes[off + 4]);
        let w0 = b0 | (b1 << 8) | ((b2 & 0x0F) << 16);
        let w1 = (b2 >> 4) | (b3 << 4) | (b4 << 12);
        out[i] = sub_q(GAMMA1, w0);
        out[i + 1] = sub_q(GAMMA1, w1);
        i += 2;
        off += 5;
    }
    out
}

/// Packs 20-bit signed coefficients (`z`) as `GAMMA1 - c`.
fn pack_gamma1_poly(p: &Poly, out: &mut [u8; Z_POLY_BYTES]) {
    let mut i = 0usize;
    let mut off = 0usize;
    while i < N {
        let w0 = (GAMMA1 as i32 - to_centered(p[i])) as u32;
        let w1 = (GAMMA1 as i32 - to_centered(p[i + 1])) as u32;
        out[off] = w0 as u8;
        out[off + 1] = (w0 >> 8) as u8;
        out[off + 2] = (((w0 >> 16) & 0x0F) | (w1 << 4)) as u8;
        out[off + 3] = (w1 >> 4) as u8;
        out[off + 4] = (w1 >> 12) as u8;
        i += 2;
        off += 5;
    }
}

/// FIPS 204 Algorithm 34 (`ExpandMask`) for a single polynomial `mu + r`.
fn expand_mask_poly(rho_pp: &[u8; 64], nonce: u16) -> Poly {
    let mut xof = Shake256::new();
    xof.update(rho_pp);
    xof.update(&nonce.to_le_bytes());
    let mut reader = xof.finalize_xof();
    let mut raw = [0u8; Z_POLY_BYTES];
    reader.squeeze(&mut raw);
    let poly = unpack_gamma1_poly(&raw);
    zeroize_bytes(&mut raw);
    poly
}

fn pack_eta_poly(p: &Poly, out: &mut [u8; S_POLY_BYTES]) {
    for i in 0..S_POLY_BYTES {
        let c0 = (ETA as i32 - to_centered(p[2 * i])) as u8;
        let c1 = (ETA as i32 - to_centered(p[2 * i + 1])) as u8;
        out[i] = c0 | (c1 << 4);
    }
}

fn unpack_eta_poly(bytes: &[u8; S_POLY_BYTES]) -> Result<Poly, CryptoError> {
    let mut out = [0u32; N];
    for (i, &byte) in bytes.iter().enumerate() {
        let v0 = u32::from(byte & 0x0F);
        let v1 = u32::from(byte >> 4);
        if v0 > 2 * ETA || v1 > 2 * ETA {
            return Err(CryptoError::VerificationFailed);
        }
        out[2 * i] = sub_q(ETA, v0);
        out[2 * i + 1] = sub_q(ETA, v1);
    }
    Ok(out)
}

fn pack_t1_poly(p: &Poly, out: &mut [u8; T1_POLY_BYTES]) {
    let mut i = 0usize;
    let mut off = 0usize;
    while i < N {
        let c0 = p[i];
        let c1 = p[i + 1];
        let c2 = p[i + 2];
        let c3 = p[i + 3];
        out[off] = c0 as u8;
        out[off + 1] = ((c0 >> 8) | (c1 << 2)) as u8;
        out[off + 2] = ((c1 >> 6) | (c2 << 4)) as u8;
        out[off + 3] = ((c2 >> 4) | (c3 << 6)) as u8;
        out[off + 4] = (c3 >> 2) as u8;
        i += 4;
        off += 5;
    }
}

fn unpack_t1_poly(bytes: &[u8; T1_POLY_BYTES]) -> Poly {
    let mut out = [0u32; N];
    let mut i = 0usize;
    let mut off = 0usize;
    while i < N {
        let b0 = u32::from(bytes[off]);
        let b1 = u32::from(bytes[off + 1]);
        let b2 = u32::from(bytes[off + 2]);
        let b3 = u32::from(bytes[off + 3]);
        let b4 = u32::from(bytes[off + 4]);
        out[i] = (b0 | (b1 << 8)) & 0x03FF;
        out[i + 1] = ((b1 >> 2) | (b2 << 6)) & 0x03FF;
        out[i + 2] = ((b2 >> 4) | (b3 << 4)) & 0x03FF;
        out[i + 3] = ((b3 >> 6) | (b4 << 2)) & 0x03FF;
        i += 4;
        off += 5;
    }
    out
}

fn pack_t0_poly(p: &[i32; N], out: &mut [u8; T0_POLY_BYTES]) {
    let half = 1i32 << (D - 1);
    let mut i = 0usize;
    let mut off = 0usize;
    while i < N {
        let mut t = [0u32; 8];
        for j in 0..8 {
            t[j] = (half - p[i + j]) as u32;
        }
        out[off] = t[0] as u8;
        out[off + 1] = ((t[0] >> 8) | (t[1] << 5)) as u8;
        out[off + 2] = (t[1] >> 3) as u8;
        out[off + 3] = ((t[1] >> 11) | (t[2] << 2)) as u8;
        out[off + 4] = ((t[2] >> 6) | (t[3] << 7)) as u8;
        out[off + 5] = (t[3] >> 1) as u8;
        out[off + 6] = ((t[3] >> 9) | (t[4] << 4)) as u8;
        out[off + 7] = (t[4] >> 4) as u8;
        out[off + 8] = ((t[4] >> 12) | (t[5] << 1)) as u8;
        out[off + 9] = ((t[5] >> 7) | (t[6] << 6)) as u8;
        out[off + 10] = (t[6] >> 2) as u8;
        out[off + 11] = ((t[6] >> 10) | (t[7] << 3)) as u8;
        out[off + 12] = (t[7] >> 5) as u8;
        i += 8;
        off += 13;
    }
}

fn unpack_t0_poly(bytes: &[u8; T0_POLY_BYTES]) -> Poly {
    let half = 1u32 << (D - 1);
    let mut out = [0u32; N];
    let mut i = 0usize;
    let mut off = 0usize;
    while i < N {
        let b0 = u32::from(bytes[off]);
        let b1 = u32::from(bytes[off + 1]);
        let b2 = u32::from(bytes[off + 2]);
        let b3 = u32::from(bytes[off + 3]);
        let b4 = u32::from(bytes[off + 4]);
        let b5 = u32::from(bytes[off + 5]);
        let b6 = u32::from(bytes[off + 6]);
        let b7 = u32::from(bytes[off + 7]);
        let b8 = u32::from(bytes[off + 8]);
        let b9 = u32::from(bytes[off + 9]);
        let b10 = u32::from(bytes[off + 10]);
        let b11 = u32::from(bytes[off + 11]);
        let b12 = u32::from(bytes[off + 12]);

        let t0 = (b0 | (b1 << 8)) & 0x1FFF;
        let t1 = ((b1 >> 5) | (b2 << 3) | (b3 << 11)) & 0x1FFF;
        let t2 = ((b3 >> 2) | (b4 << 6)) & 0x1FFF;
        let t3 = ((b4 >> 7) | (b5 << 1) | (b6 << 9)) & 0x1FFF;
        let t4 = ((b6 >> 4) | (b7 << 4) | (b8 << 12)) & 0x1FFF;
        let t5 = ((b8 >> 1) | (b9 << 7)) & 0x1FFF;
        let t6 = ((b9 >> 6) | (b10 << 2) | (b11 << 10)) & 0x1FFF;
        let t7 = ((b11 >> 3) | (b12 << 5)) & 0x1FFF;

        out[i] = sub_q(half, t0);
        out[i + 1] = sub_q(half, t1);
        out[i + 2] = sub_q(half, t2);
        out[i + 3] = sub_q(half, t3);
        out[i + 4] = sub_q(half, t4);
        out[i + 5] = sub_q(half, t5);
        out[i + 6] = sub_q(half, t6);
        out[i + 7] = sub_q(half, t7);
        i += 8;
        off += 13;
    }
    out
}

fn pack_w1_poly(p: &[u32; N], out: &mut [u8; W1_POLY_BYTES]) {
    for i in 0..W1_POLY_BYTES {
        out[i] = ((p[2 * i] & 0x0F) | ((p[2 * i + 1] & 0x0F) << 4)) as u8;
    }
}

/// FIPS 204 Algorithm 21 (`HintBitUnpack`) with strict canonical checks.
fn unpack_hints(bytes: &[u8; HINT_BYTES]) -> Result<[[u8; N]; K], CryptoError> {
    let mut h = [[0u8; N]; K];
    let mut idx = 0usize;
    for (row, h_row) in h.iter_mut().enumerate() {
        let limit = usize::from(bytes[OMEGA + row]);
        if limit < idx || limit > OMEGA {
            return Err(CryptoError::VerificationFailed);
        }
        let first = idx;
        while idx < limit {
            if idx > first && bytes[idx - 1] >= bytes[idx] {
                return Err(CryptoError::VerificationFailed);
            }
            h_row[usize::from(bytes[idx])] = 1;
            idx += 1;
        }
    }
    for &trailing in &bytes[idx..OMEGA] {
        if trailing != 0 {
            return Err(CryptoError::VerificationFailed);
        }
    }
    Ok(h)
}

fn compute_mu(tr: &[u8; TR_BYTES], ctx: &[u8], msg: &[u8]) -> [u8; MU_BYTES] {
    let mut xof = Shake256::new();
    xof.update(tr);
    xof.update(&[0u8, ctx.len() as u8]);
    xof.update(ctx);
    xof.update(msg);
    let mut mu = [0u8; MU_BYTES];
    xof.finalize_xof().squeeze(&mut mu);
    mu
}

/// Deterministic FIPS 204 `ML-DSA-65` keypair generation (Algorithm 6).
#[must_use]
pub fn mldsa65_keygen_deterministic(
    seed: &[u8; MLDSA65_SEED_BYTES],
) -> ([u8; MLDSA65_VK_BYTES], [u8; MLDSA65_SK_BYTES]) {
    let mut xof = Shake256::new();
    xof.update(seed);
    xof.update(&[K as u8, L as u8]);
    let mut expanded = [0u8; RHO_BYTES + RHO_PRIME_BYTES + KEY_BYTES];
    xof.finalize_xof().squeeze(&mut expanded);

    let mut rho = [0u8; RHO_BYTES];
    let mut rho_prime = [0u8; RHO_PRIME_BYTES];
    let mut k_key = [0u8; KEY_BYTES];
    rho.copy_from_slice(&expanded[..RHO_BYTES]);
    rho_prime.copy_from_slice(&expanded[RHO_BYTES..RHO_BYTES + RHO_PRIME_BYTES]);
    k_key.copy_from_slice(&expanded[RHO_BYTES + RHO_PRIME_BYTES..]);
    zeroize_bytes(&mut expanded);

    let mut s1 = [[0u32; N]; L];
    for (i, poly) in s1.iter_mut().enumerate() {
        *poly = rej_bounded_poly(&rho_prime, i as u16);
    }
    let mut s2 = [[0u32; N]; K];
    for (i, poly) in s2.iter_mut().enumerate() {
        *poly = rej_bounded_poly(&rho_prime, (L + i) as u16);
    }
    zeroize_bytes(&mut rho_prime);

    let mut s1_hat = s1;
    for poly in &mut s1_hat {
        ntt(poly);
    }

    let mut vk = [0u8; MLDSA65_VK_BYTES];
    let mut sk = [0u8; MLDSA65_SK_BYTES];
    vk[..RHO_BYTES].copy_from_slice(&rho);

    let mut sk_t0_off = RHO_BYTES + KEY_BYTES + TR_BYTES + (L + K) * S_POLY_BYTES;
    let mut vk_off = RHO_BYTES;
    for (r, s2_r) in s2.iter().enumerate() {
        let mut acc = [0u32; N];
        for (s, s1_hat_s) in s1_hat.iter().enumerate() {
            let a_rs = rej_ntt_poly(&rho, s as u8, r as u8);
            poly_mul_acc(&mut acc, &a_rs, s1_hat_s);
        }
        inv_ntt(&mut acc);
        poly_add_assign(&mut acc, s2_r);

        let mut t1 = [0u32; N];
        let mut t0 = [0i32; N];
        for j in 0..N {
            let (hi, lo) = power2round(acc[j]);
            t1[j] = hi;
            t0[j] = lo;
        }
        let mut t1_bytes = [0u8; T1_POLY_BYTES];
        pack_t1_poly(&t1, &mut t1_bytes);
        vk[vk_off..vk_off + T1_POLY_BYTES].copy_from_slice(&t1_bytes);
        vk_off += T1_POLY_BYTES;

        let mut t0_bytes = [0u8; T0_POLY_BYTES];
        pack_t0_poly(&t0, &mut t0_bytes);
        sk[sk_t0_off..sk_t0_off + T0_POLY_BYTES].copy_from_slice(&t0_bytes);
        sk_t0_off += T0_POLY_BYTES;
        zeroize_bytes(&mut t0_bytes);
        zeroize_poly(&mut acc);
    }
    zeroize_polys(&mut s1_hat);

    let mut tr = [0u8; TR_BYTES];
    shake256_xof(&vk, &mut tr);

    let mut off = 0usize;
    sk[off..off + RHO_BYTES].copy_from_slice(&rho);
    off += RHO_BYTES;
    sk[off..off + KEY_BYTES].copy_from_slice(&k_key);
    off += KEY_BYTES;
    sk[off..off + TR_BYTES].copy_from_slice(&tr);
    off += TR_BYTES;
    for p in &s1 {
        let mut buf = [0u8; S_POLY_BYTES];
        pack_eta_poly(p, &mut buf);
        sk[off..off + S_POLY_BYTES].copy_from_slice(&buf);
        off += S_POLY_BYTES;
        zeroize_bytes(&mut buf);
    }
    for p in &s2 {
        let mut buf = [0u8; S_POLY_BYTES];
        pack_eta_poly(p, &mut buf);
        sk[off..off + S_POLY_BYTES].copy_from_slice(&buf);
        off += S_POLY_BYTES;
        zeroize_bytes(&mut buf);
    }

    zeroize_bytes(&mut k_key);
    zeroize_polys(&mut s1);
    zeroize_polys(&mut s2);
    (vk, sk)
}

/// Deterministic or hedged FIPS 204 `ML-DSA-65` signing (`Algorithm 2` + `Algorithm 7`).
pub fn mldsa65_sign_deterministic(
    sk: &[u8; MLDSA65_SK_BYTES],
    msg: &[u8],
    ctx: &[u8],
    rnd: &[u8; MLDSA65_RND_BYTES],
) -> Result<[u8; MLDSA65_SIG_BYTES], CryptoError> {
    if ctx.len() > MLDSA65_MAX_CTX_BYTES {
        return Err(CryptoError::InvalidDomainTag);
    }
    if is_all_zero(sk) {
        return Err(CryptoError::VerificationFailed);
    }

    let mut rho = [0u8; RHO_BYTES];
    let mut k_key = [0u8; KEY_BYTES];
    let mut tr = [0u8; TR_BYTES];
    let mut off = 0usize;
    rho.copy_from_slice(&sk[off..off + RHO_BYTES]);
    off += RHO_BYTES;
    k_key.copy_from_slice(&sk[off..off + KEY_BYTES]);
    off += KEY_BYTES;
    tr.copy_from_slice(&sk[off..off + TR_BYTES]);
    off += TR_BYTES;

    let mut s1_hat = [[0u32; N]; L];
    let mut s2_hat = [[0u32; N]; K];
    let mut t0_hat = [[0u32; N]; K];

    let mut decode_ok = true;
    for poly in &mut s1_hat {
        let mut buf = [0u8; S_POLY_BYTES];
        buf.copy_from_slice(&sk[off..off + S_POLY_BYTES]);
        off += S_POLY_BYTES;
        match unpack_eta_poly(&buf) {
            Ok(mut p) => {
                ntt(&mut p);
                *poly = p;
            }
            Err(_) => {
                decode_ok = false;
            }
        }
        zeroize_bytes(&mut buf);
    }
    for poly in &mut s2_hat {
        let mut buf = [0u8; S_POLY_BYTES];
        buf.copy_from_slice(&sk[off..off + S_POLY_BYTES]);
        off += S_POLY_BYTES;
        match unpack_eta_poly(&buf) {
            Ok(mut p) => {
                ntt(&mut p);
                *poly = p;
            }
            Err(_) => {
                decode_ok = false;
            }
        }
        zeroize_bytes(&mut buf);
    }
    if !decode_ok {
        zeroize_bytes(&mut k_key);
        zeroize_polys(&mut s1_hat);
        zeroize_polys(&mut s2_hat);
        return Err(CryptoError::VerificationFailed);
    }
    for poly in &mut t0_hat {
        let mut buf = [0u8; T0_POLY_BYTES];
        buf.copy_from_slice(&sk[off..off + T0_POLY_BYTES]);
        off += T0_POLY_BYTES;
        let mut p = unpack_t0_poly(&buf);
        ntt(&mut p);
        *poly = p;
        zeroize_bytes(&mut buf);
    }

    let mu = compute_mu(&tr, ctx, msg);
    let mut rho_pp_xof = Shake256::new();
    rho_pp_xof.update(&k_key);
    rho_pp_xof.update(rnd);
    rho_pp_xof.update(&mu);
    let mut rho_pp = [0u8; 64];
    rho_pp_xof.finalize_xof().squeeze(&mut rho_pp);
    zeroize_bytes(&mut k_key);

    let mut sig = [0u8; MLDSA65_SIG_BYTES];
    let mut kappa = 0u16;
    let mut result = Err(CryptoError::VerificationFailed);

    while kappa <= MAX_SIGN_KAPPA {
        let base_kappa = kappa;
        kappa = kappa.saturating_add(L as u16);

        let mut y_hat = [[0u32; N]; L];
        for (i, poly) in y_hat.iter_mut().enumerate() {
            let mut p = expand_mask_poly(&rho_pp, base_kappa + i as u16);
            ntt(&mut p);
            *poly = p;
        }

        let mut w = [[0u32; N]; K];
        let mut w1_bytes = [0u8; W1_TOTAL_BYTES];
        for (r, w_r) in w.iter_mut().enumerate() {
            let mut acc = [0u32; N];
            for (s, y_hat_s) in y_hat.iter().enumerate() {
                let a_rs = rej_ntt_poly(&rho, s as u8, r as u8);
                poly_mul_acc(&mut acc, &a_rs, y_hat_s);
            }
            inv_ntt(&mut acc);
            let mut w1_r = [0u32; N];
            for j in 0..N {
                w1_r[j] = decompose(acc[j]).0;
            }
            let mut packed = [0u8; W1_POLY_BYTES];
            pack_w1_poly(&w1_r, &mut packed);
            w1_bytes[r * W1_POLY_BYTES..(r + 1) * W1_POLY_BYTES].copy_from_slice(&packed);
            *w_r = acc;
        }
        zeroize_polys(&mut y_hat);

        let mut c_xof = Shake256::new();
        c_xof.update(&mu);
        c_xof.update(&w1_bytes);
        let mut c_tilde = [0u8; LAMBDA_BYTES];
        c_xof.finalize_xof().squeeze(&mut c_tilde);

        let mut c_hat = sample_in_ball(&c_tilde);
        ntt(&mut c_hat);

        let mut z_ok = true;
        for (i, s1_hat_i) in s1_hat.iter().enumerate() {
            let mut y_i = expand_mask_poly(&rho_pp, base_kappa + i as u16);
            let mut cs1_i = poly_pointwise_mul(&c_hat, s1_hat_i);
            inv_ntt(&mut cs1_i);
            poly_add_assign(&mut y_i, &cs1_i);
            zeroize_poly(&mut cs1_i);
            if poly_norm_exceeds(&y_i, GAMMA1 - BETA) {
                zeroize_poly(&mut y_i);
                z_ok = false;
                break;
            }
            let mut packed = [0u8; Z_POLY_BYTES];
            pack_gamma1_poly(&y_i, &mut packed);
            sig[LAMBDA_BYTES + i * Z_POLY_BYTES..LAMBDA_BYTES + (i + 1) * Z_POLY_BYTES]
                .copy_from_slice(&packed);
            zeroize_bytes(&mut packed);
            zeroize_poly(&mut y_i);
        }
        if !z_ok {
            zeroize_polys(&mut w);
            continue;
        }

        let hint_off = LAMBDA_BYTES + L * Z_POLY_BYTES;
        sig[hint_off..].fill(0);
        let mut hint_idx = 0usize;
        let mut row_ok = true;

        for r in 0..K {
            let mut cs2_r = poly_pointwise_mul(&c_hat, &s2_hat[r]);
            inv_ntt(&mut cs2_r);
            let mut w_minus_cs2 = [0u32; N];
            let mut r0_r = [0i32; N];
            for j in 0..N {
                let d = sub_q(w[r][j], cs2_r[j]);
                w_minus_cs2[j] = d;
                r0_r[j] = decompose(d).1;
            }
            zeroize_poly(&mut cs2_r);
            let r0_exceeds = poly_norm_i32_exceeds(&r0_r, GAMMA2 - BETA);
            zeroize_i32_poly(&mut r0_r);
            if r0_exceeds {
                zeroize_poly(&mut w_minus_cs2);
                row_ok = false;
                break;
            }

            let mut ct0_r = poly_pointwise_mul(&c_hat, &t0_hat[r]);
            inv_ntt(&mut ct0_r);
            if poly_norm_exceeds(&ct0_r, GAMMA2) {
                zeroize_poly(&mut w_minus_cs2);
                zeroize_poly(&mut ct0_r);
                row_ok = false;
                break;
            }

            for j in 0..N {
                let plus = add_q(w_minus_cs2[j], ct0_r[j]);
                let bit = make_hint(neg_q(ct0_r[j]), plus);
                if bit != 0 {
                    if hint_idx >= OMEGA {
                        row_ok = false;
                        break;
                    }
                    sig[hint_off + hint_idx] = j as u8;
                    hint_idx += 1;
                }
            }
            zeroize_poly(&mut w_minus_cs2);
            zeroize_poly(&mut ct0_r);
            if !row_ok {
                break;
            }
            sig[hint_off + OMEGA + r] = hint_idx as u8;
        }
        zeroize_polys(&mut w);

        if row_ok {
            sig[..LAMBDA_BYTES].copy_from_slice(&c_tilde);
            result = Ok(sig);
            break;
        }
    }

    zeroize_bytes(&mut rho_pp);
    zeroize_polys(&mut s1_hat);
    zeroize_polys(&mut s2_hat);
    zeroize_polys(&mut t0_hat);
    if result.is_err() {
        zeroize_bytes(&mut sig);
    }
    result
}

/// FIPS 204 `ML-DSA-65` signature verification (`Algorithm 3` + `Algorithm 8`).
pub fn mldsa65_verify(
    vk: &[u8; MLDSA65_VK_BYTES],
    msg: &[u8],
    ctx: &[u8],
    sig: &[u8; MLDSA65_SIG_BYTES],
) -> Result<(), CryptoError> {
    if ctx.len() > MLDSA65_MAX_CTX_BYTES {
        return Err(CryptoError::InvalidDomainTag);
    }
    if is_all_zero(vk) || is_all_zero(sig) {
        return Err(CryptoError::VerificationFailed);
    }

    let mut rho = [0u8; RHO_BYTES];
    rho.copy_from_slice(&vk[..RHO_BYTES]);

    let mut c_tilde = [0u8; LAMBDA_BYTES];
    c_tilde.copy_from_slice(&sig[..LAMBDA_BYTES]);

    let hint_off = LAMBDA_BYTES + L * Z_POLY_BYTES;
    let mut hint_bytes = [0u8; HINT_BYTES];
    hint_bytes.copy_from_slice(&sig[hint_off..]);
    let hints = unpack_hints(&hint_bytes)?;

    let mut z_hat = [[0u32; N]; L];
    for (i, poly) in z_hat.iter_mut().enumerate() {
        let mut z_buf = [0u8; Z_POLY_BYTES];
        z_buf.copy_from_slice(
            &sig[LAMBDA_BYTES + i * Z_POLY_BYTES..LAMBDA_BYTES + (i + 1) * Z_POLY_BYTES],
        );
        let mut z_i = unpack_gamma1_poly(&z_buf);
        if poly_norm_exceeds(&z_i, GAMMA1 - BETA) {
            return Err(CryptoError::VerificationFailed);
        }
        ntt(&mut z_i);
        *poly = z_i;
    }

    let mut tr = [0u8; TR_BYTES];
    shake256_xof(vk, &mut tr);
    let mu = compute_mu(&tr, ctx, msg);

    let mut c_hat = sample_in_ball(&c_tilde);
    ntt(&mut c_hat);

    let mut w1_bytes = [0u8; W1_TOTAL_BYTES];
    for (r, h_r) in hints.iter().enumerate() {
        let mut acc = [0u32; N];
        for (s, z_hat_s) in z_hat.iter().enumerate() {
            let a_rs = rej_ntt_poly(&rho, s as u8, r as u8);
            poly_mul_acc(&mut acc, &a_rs, z_hat_s);
        }
        let mut t1_buf = [0u8; T1_POLY_BYTES];
        let t1_start = RHO_BYTES + r * T1_POLY_BYTES;
        t1_buf.copy_from_slice(&vk[t1_start..t1_start + T1_POLY_BYTES]);
        let mut t1_scaled = unpack_t1_poly(&t1_buf);
        for coeff in &mut t1_scaled {
            *coeff <<= D;
        }
        ntt(&mut t1_scaled);
        let ct1 = poly_pointwise_mul(&c_hat, &t1_scaled);
        for j in 0..N {
            acc[j] = sub_q(acc[j], ct1[j]);
        }
        inv_ntt(&mut acc);

        let mut w1_r = [0u32; N];
        for j in 0..N {
            w1_r[j] = use_hint(h_r[j], acc[j]);
        }
        let mut packed = [0u8; W1_POLY_BYTES];
        pack_w1_poly(&w1_r, &mut packed);
        w1_bytes[r * W1_POLY_BYTES..(r + 1) * W1_POLY_BYTES].copy_from_slice(&packed);
    }

    let mut c_xof = Shake256::new();
    c_xof.update(&mu);
    c_xof.update(&w1_bytes);
    let mut c_tilde_prime = [0u8; LAMBDA_BYTES];
    c_xof.finalize_xof().squeeze(&mut c_tilde_prime);

    if ct_eq_bytes(&c_tilde_prime, &c_tilde) {
        Ok(())
    } else {
        Err(CryptoError::VerificationFailed)
    }
}

/// Deterministic hybrid `COMPSIG` (`id-MLDSA65-Ed25519-SHA512`) keypair from a 64-byte seed.
#[must_use]
pub fn compsig_keypair_from_seed64(
    seed64: &[u8; COMPSIG_KEYGEN_SEED_BYTES],
) -> ([u8; COMPSIG_VK_BYTES], [u8; COMPSIG_SK_BYTES]) {
    let mut mldsa_seed = [0u8; MLDSA65_SEED_BYTES];
    let mut ed_seed = [0u8; ED25519_SEED_BYTES];
    mldsa_seed.copy_from_slice(&seed64[..MLDSA65_SEED_BYTES]);
    ed_seed.copy_from_slice(&seed64[MLDSA65_SEED_BYTES..]);

    let (mldsa_vk, mut mldsa_sk) = mldsa65_keygen_deterministic(&mldsa_seed);
    let ed_vk = ed25519_public_key(&ed_seed);

    let mut vk = [0u8; COMPSIG_VK_BYTES];
    vk[..MLDSA65_VK_BYTES].copy_from_slice(&mldsa_vk);
    vk[MLDSA65_VK_BYTES..].copy_from_slice(&ed_vk);

    let mut sk = [0u8; COMPSIG_SK_BYTES];
    sk[..MLDSA65_SK_BYTES].copy_from_slice(&mldsa_sk);
    sk[MLDSA65_SK_BYTES..].copy_from_slice(&ed_seed);

    zeroize_bytes(&mut mldsa_seed);
    zeroize_bytes(&mut ed_seed);
    zeroize_bytes(&mut mldsa_sk);
    (vk, sk)
}

/// Deterministic hybrid `COMPSIG` keypair from a compact 32-byte vault seed.
#[must_use]
pub fn compsig_keypair_from_seed32(
    seed32: &[u8; COMPSIG_SEED32_BYTES],
) -> ([u8; COMPSIG_VK_BYTES], [u8; COMPSIG_SK_BYTES]) {
    let mut seed64 = [0u8; COMPSIG_KEYGEN_SEED_BYTES];
    shake256_xof(seed32, &mut seed64);
    let pair = compsig_keypair_from_seed64(&seed64);
    zeroize_bytes(&mut seed64);
    pair
}

/// Signs `msg` with context `ctx` using full hybrid `COMPSIG` (`r || mldsa_sig || ed_sig`).
pub fn compsig_sign_deterministic(
    sk: &[u8; COMPSIG_SK_BYTES],
    msg: &[u8],
    ctx: &[u8],
    rand64: &[u8; COMPSIG_SIGN_RAND_BYTES],
) -> Result<[u8; COMPSIG_SIG_BYTES], CryptoError> {
    if ctx.len() > MLDSA65_MAX_CTX_BYTES {
        return Err(CryptoError::InvalidDomainTag);
    }

    let mldsa_sk: &[u8; MLDSA65_SK_BYTES] = sk[..MLDSA65_SK_BYTES]
        .try_into()
        .map_err(|_| CryptoError::VerificationFailed)?;
    let ed_seed: &[u8; ED25519_SEED_BYTES] = sk[MLDSA65_SK_BYTES..]
        .try_into()
        .map_err(|_| CryptoError::VerificationFailed)?;
    if is_all_zero(mldsa_sk) || is_all_zero(ed_seed) {
        return Err(CryptoError::VerificationFailed);
    }

    let mut r = [0u8; COMPSIG_RAND_BYTES];
    let mut mldsa_rand = [0u8; MLDSA65_RND_BYTES];
    r.copy_from_slice(&rand64[..COMPSIG_RAND_BYTES]);
    mldsa_rand.copy_from_slice(&rand64[COMPSIG_RAND_BYTES..]);

    let mut m_prime_buf = [0u8; COMPSIG_M_PRIME_FIXED_BYTES + MLDSA65_MAX_CTX_BYTES];
    let m_prime_res = compsig_prehash_m_prime(msg, ctx, &r, &mut m_prime_buf);
    let m_prime_len = match m_prime_res {
        Ok(len) => len,
        Err(err) => {
            zeroize_bytes(&mut r);
            zeroize_bytes(&mut mldsa_rand);
            zeroize_bytes(&mut m_prime_buf);
            return Err(err);
        }
    };

    let mldsa_sig_res = mldsa65_sign_deterministic(
        mldsa_sk,
        &m_prime_buf[..m_prime_len],
        COMPSIG_MLDSA65_ED25519_LABEL.as_bytes(),
        &mldsa_rand,
    );
    zeroize_bytes(&mut mldsa_rand);
    let mldsa_sig = match mldsa_sig_res {
        Ok(sig) => sig,
        Err(err) => {
            zeroize_bytes(&mut r);
            zeroize_bytes(&mut m_prime_buf);
            return Err(err);
        }
    };

    let ed_sig = ed25519_sign(ed_seed, &m_prime_buf[..m_prime_len]);
    zeroize_bytes(&mut m_prime_buf);

    let mut out = [0u8; COMPSIG_SIG_BYTES];
    out[..COMPSIG_RAND_BYTES].copy_from_slice(&r);
    zeroize_bytes(&mut r);
    out[COMPSIG_RAND_BYTES..COMPSIG_RAND_BYTES + MLDSA65_SIG_BYTES].copy_from_slice(&mldsa_sig);
    out[COMPSIG_RAND_BYTES + MLDSA65_SIG_BYTES..].copy_from_slice(&ed_sig);
    Ok(out)
}

/// Verifies BOTH `ML-DSA-65` and `Ed25519` legs with a non-short-circuit strict AND-combiner.
pub fn compsig_verify(
    vk: &[u8; COMPSIG_VK_BYTES],
    msg: &[u8],
    ctx: &[u8],
    sig: &[u8; COMPSIG_SIG_BYTES],
) -> Result<(), CryptoError> {
    if ctx.len() > MLDSA65_MAX_CTX_BYTES {
        return Err(CryptoError::InvalidDomainTag);
    }

    let mldsa_vk: &[u8; MLDSA65_VK_BYTES] = vk[..MLDSA65_VK_BYTES]
        .try_into()
        .map_err(|_| CryptoError::VerificationFailed)?;
    let ed_vk: &[u8; ED25519_PUBLIC_KEY_BYTES] = vk[MLDSA65_VK_BYTES..]
        .try_into()
        .map_err(|_| CryptoError::VerificationFailed)?;
    let r: &[u8; COMPSIG_RAND_BYTES] = sig[..COMPSIG_RAND_BYTES]
        .try_into()
        .map_err(|_| CryptoError::VerificationFailed)?;
    let mldsa_end = COMPSIG_RAND_BYTES + MLDSA65_SIG_BYTES;
    let mldsa_sig: &[u8; MLDSA65_SIG_BYTES] = sig[COMPSIG_RAND_BYTES..mldsa_end]
        .try_into()
        .map_err(|_| CryptoError::VerificationFailed)?;
    let ed_sig: &[u8; ED25519_SIGNATURE_BYTES] = sig[mldsa_end..]
        .try_into()
        .map_err(|_| CryptoError::VerificationFailed)?;

    if is_all_zero(mldsa_vk) || is_all_zero(ed_vk) || is_all_zero(mldsa_sig) || is_all_zero(ed_sig)
    {
        return Err(CryptoError::VerificationFailed);
    }

    let mut m_prime_buf = [0u8; COMPSIG_M_PRIME_FIXED_BYTES + MLDSA65_MAX_CTX_BYTES];
    let m_prime_len = compsig_prehash_m_prime(msg, ctx, r, &mut m_prime_buf)?;
    let mldsa_ok = mldsa65_verify(
        mldsa_vk,
        &m_prime_buf[..m_prime_len],
        COMPSIG_MLDSA65_ED25519_LABEL.as_bytes(),
        mldsa_sig,
    )
    .is_ok();
    let ed_ok = ed25519_verify(ed_vk, &m_prime_buf[..m_prime_len], ed_sig).is_ok();
    zeroize_bytes(&mut m_prime_buf);

    if mldsa_ok & ed_ok {
        Ok(())
    } else {
        Err(CryptoError::VerificationFailed)
    }
}

/// Verifies a full hybrid `COMPSIG` signature only when `oid` equals `OID_MLDSA65_ED25519_SHA512`.
pub fn compsig_verify_with_oid(
    oid: &str,
    vk: &[u8; COMPSIG_VK_BYTES],
    msg: &[u8],
    ctx: &[u8],
    sig: &[u8; COMPSIG_SIG_BYTES],
) -> Result<(), CryptoError> {
    validate_compsig_oid(oid)?;
    compsig_verify(vk, msg, ctx, sig)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_all_zero_secret_key_public_key_and_signature() {
        let zero_sk = [0u8; MLDSA65_SK_BYTES];
        let zero_vk = [0u8; MLDSA65_VK_BYTES];
        let zero_sig = [0u8; MLDSA65_SIG_BYTES];
        let rnd = [0u8; MLDSA65_RND_BYTES];

        assert_eq!(
            mldsa65_sign_deterministic(&zero_sk, b"msg", b"ctx", &rnd),
            Err(CryptoError::VerificationFailed)
        );
        assert_eq!(
            mldsa65_verify(&zero_vk, b"msg", b"ctx", &zero_sig),
            Err(CryptoError::VerificationFailed)
        );
        let (vk, sk) = mldsa65_keygen_deterministic(&[0x42u8; MLDSA65_SEED_BYTES]);
        assert_eq!(
            mldsa65_verify(&vk, b"msg", b"ctx", &zero_sig),
            Err(CryptoError::VerificationFailed)
        );
        let sig = mldsa65_sign_deterministic(&sk, b"msg", b"ctx", &rnd);
        assert!(sig.is_ok());
        if let Ok(valid_sig) = sig {
            assert_eq!(
                mldsa65_verify(&zero_vk, b"msg", b"ctx", &valid_sig),
                Err(CryptoError::VerificationFailed)
            );
        }
    }
}
