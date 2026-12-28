//! Pure `#![no_std]`, zero-alloc FIPS 203 `ML-KEM-768` and full hybrid `X-Wing` KEM
//! (`ML-KEM-768` + `X25519` + `SHA3-256` combiner per `ADR-0010`).

use crate::crypto::{CryptoError, ct_eq_bytes};

use crate::sha3::{
    SHA3_256_DIGEST_BYTES, SHA3_512_DIGEST_BYTES, Sha3_512, Shake128, Shake256, sha3_256_digest,
    shake256_xof, xwing_combine,
};
use crate::wipe::zeroize_bytes as zeroize;
use crate::x25519::{X25519_KEY_BYTES, x25519, x25519_basepoint, x25519_checked};

pub const MLKEM768_EK_BYTES: usize = crate::crypto::MLKEM768_EK_BYTES;
pub const MLKEM768_DK_BYTES: usize = 2400;
pub const MLKEM768_CT_BYTES: usize = crate::crypto::MLKEM768_CT_BYTES;
pub const MLKEM768_SS_BYTES: usize = crate::crypto::MLKEM768_SS_BYTES;
pub const MLKEM768_SEED_BYTES: usize = 64;
pub const MLKEM768_ENCAP_SEED_BYTES: usize = 32;

pub const XWING_SEED_BYTES: usize = 32;
pub const XWING_ENCAP_SEED_BYTES: usize = 64;
pub const XWING_PK_BYTES: usize = crate::crypto::XWING_PK_BYTES;
pub const XWING_CT_BYTES: usize = crate::crypto::XWING_CT_BYTES;
pub const XWING_SS_BYTES: usize = 32;

/// `RFC 10024` `X25519MLKEM768` client key share length (`ML-KEM-768` `ek` || `X25519` `pk`).
pub const X25519MLKEM768_CLIENT_SHARE_BYTES: usize =
    crate::crypto::X25519MLKEM768_CLIENT_SHARE_BYTES;

/// `RFC 10024` `X25519MLKEM768` server key share length (`ML-KEM-768` `ct` || `X25519` `pk`).
pub const X25519MLKEM768_SERVER_SHARE_BYTES: usize =
    crate::crypto::X25519MLKEM768_SERVER_SHARE_BYTES;

/// `RFC 10024` `X25519MLKEM768` concatenated shared secret length (`pq_ss` || `x_ss`).
pub const X25519MLKEM768_SS_BYTES: usize = crate::crypto::X25519MLKEM768_SS_BYTES;

const K: usize = 3;
const N: usize = 256;
const Q: u32 = 3329;
const Q_U16: u16 = 3329;
const INV_128_MOD_Q: u16 = 3303;
const BARRETT_M: u64 = 20_642_678; // floor(2^36 / 3329)
const COMPRESS_M: u64 = 20_642_679; // floor(2^36 / 3329) + 1
const DK_PKE_BYTES: usize = 384 * K; // 1152
const C1_BYTES: usize = 320 * K; // 960

type Poly = [u16; N];

const ZETAS: [u16; 128] = [
    1, 1729, 2580, 3289, 2642, 630, 1897, 848, 1062, 1919, 193, 797, 2786, 3260, 569, 1746, 296,
    2447, 1339, 1476, 3046, 56, 2240, 1333, 1426, 2094, 535, 2882, 2393, 2879, 1974, 821, 289, 331,
    3253, 1756, 1197, 2304, 2277, 2055, 650, 1977, 2513, 632, 2865, 33, 1320, 1915, 2319, 1435,
    807, 452, 1438, 2868, 1534, 2402, 2647, 2617, 1481, 648, 2474, 3110, 1227, 910, 17, 2761, 583,
    2649, 1637, 723, 2288, 1100, 1409, 2662, 3281, 233, 756, 2156, 3015, 3050, 1703, 1651, 2789,
    1789, 1847, 952, 1461, 2687, 939, 2308, 2437, 2388, 733, 2337, 268, 641, 1584, 2298, 2037,
    3220, 375, 2549, 2090, 1645, 1063, 319, 2773, 757, 2099, 561, 2466, 2594, 2804, 1092, 403,
    1026, 1143, 2150, 2775, 886, 1722, 1212, 1874, 1029, 2110, 2935, 885, 2154,
];

const GAMMAS: [u16; 128] = [
    17, 3312, 2761, 568, 583, 2746, 2649, 680, 1637, 1692, 723, 2606, 2288, 1041, 1100, 2229, 1409,
    1920, 2662, 667, 3281, 48, 233, 3096, 756, 2573, 2156, 1173, 3015, 314, 3050, 279, 1703, 1626,
    1651, 1678, 2789, 540, 1789, 1540, 1847, 1482, 952, 2377, 1461, 1868, 2687, 642, 939, 2390,
    2308, 1021, 2437, 892, 2388, 941, 733, 2596, 2337, 992, 268, 3061, 641, 2688, 1584, 1745, 2298,
    1031, 2037, 1292, 3220, 109, 375, 2954, 2549, 780, 2090, 1239, 1645, 1684, 1063, 2266, 319,
    3010, 2773, 556, 757, 2572, 2099, 1230, 561, 2768, 2466, 863, 2594, 735, 2804, 525, 1092, 2237,
    403, 2926, 1026, 2303, 1143, 2186, 2150, 1179, 2775, 554, 886, 2443, 1722, 1607, 1212, 2117,
    1874, 1455, 1029, 2300, 2110, 1219, 2935, 394, 885, 2444, 2154, 1175,
];

fn is_all_zero(slice: &[u8]) -> bool {
    let mut acc = 0u8;
    for &b in slice {
        acc |= b;
    }
    core::hint::black_box(acc) == 0
}

fn zeroize_poly(p: &mut Poly) {
    crate::wipe::zeroize_u16s(p);
}

#[inline]
fn cond_sub_q(x: u32) -> u16 {
    let diff = x.wrapping_sub(Q);
    let mask = 0u32.wrapping_sub(diff >> 31);
    (diff.wrapping_add(Q & mask)) as u16
}

#[inline]
fn add_mod_q(a: u16, b: u16) -> u16 {
    cond_sub_q(u32::from(a) + u32::from(b))
}

#[inline]
fn sub_mod_q(a: u16, b: u16) -> u16 {
    cond_sub_q(u32::from(a) + Q - u32::from(b))
}

#[inline]
fn mod_q_u64(x: u64) -> u16 {
    let q_est = (x * BARRETT_M) >> 36;
    let r = x - q_est * u64::from(Q);
    cond_sub_q(r as u32)
}

#[inline]
fn mul_mod_q(a: u16, b: u16) -> u16 {
    mod_q_u64(u64::from(a) * u64::from(b))
}

/// Division-free constant-time compression (`d` in `{1, 4, 10}`).
#[inline]
fn compress_d(x: u16, d: u32) -> u16 {
    let v = (u64::from(x) << d) + 1664;
    let mask = (1u64 << d) - 1;
    (((v * COMPRESS_M) >> 36) & mask) as u16
}

#[inline]
fn decompress_d(y: u16, d: u32) -> u16 {
    ((u32::from(y) * Q + (1u32 << (d - 1))) >> d) as u16
}

fn ct_select_bytes<const LEN: usize>(pick_a: bool, a: &[u8; LEN], b: &[u8; LEN]) -> [u8; LEN] {
    let mask = 0u8.wrapping_sub(u8::from(pick_a));
    let mut out = [0u8; LEN];
    for i in 0..LEN {
        out[i] = b[i] ^ (mask & (a[i] ^ b[i]));
    }
    out
}

fn poly_add_assign(dst: &mut Poly, rhs: &Poly) {
    for i in 0..N {
        dst[i] = add_mod_q(dst[i], rhs[i]);
    }
}

fn poly_sub(a: &Poly, b: &Poly) -> Poly {
    let mut out = [0u16; N];
    for i in 0..N {
        out[i] = sub_mod_q(a[i], b[i]);
    }
    out
}

fn ntt(a: &mut Poly) {
    let mut i = 1usize;
    let mut len = 128usize;
    while len >= 2 {
        let mut start = 0usize;
        while start < N {
            let zeta = ZETAS[i];
            i += 1;
            for j in start..start + len {
                let t = mul_mod_q(zeta, a[j + len]);
                let aj = a[j];
                a[j + len] = sub_mod_q(aj, t);
                a[j] = add_mod_q(aj, t);
            }
            start += 2 * len;
        }
        len /= 2;
    }
}

fn inv_ntt(a: &mut Poly) {
    let mut i = 127usize;
    let mut len = 2usize;
    while len <= 128 {
        let mut start = 0usize;
        while start < N {
            let zeta = ZETAS[i];
            i = i.wrapping_sub(1);
            for j in start..start + len {
                let t = a[j];
                let u = a[j + len];
                a[j] = add_mod_q(t, u);
                a[j + len] = mul_mod_q(zeta, sub_mod_q(u, t));
            }
            start += 2 * len;
        }
        len *= 2;
    }
    for coeff in a.iter_mut() {
        *coeff = mul_mod_q(*coeff, INV_128_MOD_Q);
    }
}

fn mul_ntts_add_assign(acc: &mut Poly, f: &Poly, g: &Poly) {
    for i in 0..128 {
        let a0 = u64::from(f[2 * i]);
        let a1 = u64::from(f[2 * i + 1]);
        let b0 = u64::from(g[2 * i]);
        let b1 = u64::from(g[2 * i + 1]);
        let gamma = u64::from(GAMMAS[i]);
        let a1b1 = u64::from(mod_q_u64(a1 * b1));
        let h0 = mod_q_u64(a0 * b0 + a1b1 * gamma);
        let h1 = mod_q_u64(a0 * b1 + a1 * b0);
        acc[2 * i] = add_mod_q(acc[2 * i], h0);
        acc[2 * i + 1] = add_mod_q(acc[2 * i + 1], h1);
    }
}

/// Streams matrix entry `A[i][j]` via `SHAKE128(rho || b1 || b2)` without an 840 B scratch buffer.
fn sample_ntt(rho: &[u8; 32], b1: u8, b2: u8) -> Poly {
    let mut xof = Shake128::new();
    xof.update(rho);
    xof.update(&[b1, b2]);
    let mut reader = xof.finalize_xof();
    let mut out = [0u16; N];
    let mut pos = 0usize;
    let mut chunk = [0u8; 3];
    while pos < N {
        reader.squeeze(&mut chunk);
        let d1 = u16::from(chunk[0]) | (u16::from(chunk[1] & 0x0F) << 8);
        let d2 = (u16::from(chunk[1]) >> 4) | (u16::from(chunk[2]) << 4);
        if d1 < Q_U16 {
            out[pos] = d1;
            pos += 1;
        }
        if d2 < Q_U16 && pos < N {
            out[pos] = d2;
            pos += 1;
        }
    }
    out
}

fn sample_poly_cbd2(sigma: &[u8; 32], nonce: u8) -> Poly {
    let mut xof = Shake256::new();
    xof.update(sigma);
    xof.update(&[nonce]);
    let mut reader = xof.finalize_xof();
    let mut buf = [0u8; 128];
    reader.squeeze(&mut buf);
    let mut out = [0u16; N];
    for (i, &byte) in buf.iter().enumerate() {
        let a0 = u16::from((byte & 1) + ((byte >> 1) & 1));
        let b0 = u16::from(((byte >> 2) & 1) + ((byte >> 3) & 1));
        let a1 = u16::from(((byte >> 4) & 1) + ((byte >> 5) & 1));
        let b1 = u16::from(((byte >> 6) & 1) + ((byte >> 7) & 1));
        out[2 * i] = sub_mod_q(a0, b0);
        out[2 * i + 1] = sub_mod_q(a1, b1);
    }
    zeroize(&mut buf);
    out
}

fn byte_encode_12(poly: &Poly, out: &mut [u8; 384]) {
    for i in 0..128 {
        let c0 = poly[2 * i] % Q_U16;
        let c1 = poly[2 * i + 1] % Q_U16;
        out[3 * i] = c0 as u8;
        out[3 * i + 1] = ((c0 >> 8) | (c1 << 4)) as u8;
        out[3 * i + 2] = (c1 >> 4) as u8;
    }
}

fn byte_decode_12(bytes: &[u8; 384]) -> Poly {
    let mut out = [0u16; N];
    for i in 0..128 {
        let b0 = u16::from(bytes[3 * i]);
        let b1 = u16::from(bytes[3 * i + 1]);
        let b2 = u16::from(bytes[3 * i + 2]);
        out[2 * i] = b0 | ((b1 & 0x0F) << 8);
        out[2 * i + 1] = (b1 >> 4) | (b2 << 4);
    }
    out
}

fn byte_encode_compress_10(poly: &Poly, out: &mut [u8; 320]) {
    for i in 0..64 {
        let c0 = u64::from(compress_d(poly[4 * i], 10));
        let c1 = u64::from(compress_d(poly[4 * i + 1], 10));
        let c2 = u64::from(compress_d(poly[4 * i + 2], 10));
        let c3 = u64::from(compress_d(poly[4 * i + 3], 10));
        let bits = c0 | (c1 << 10) | (c2 << 20) | (c3 << 30);
        out[5 * i] = bits as u8;
        out[5 * i + 1] = (bits >> 8) as u8;
        out[5 * i + 2] = (bits >> 16) as u8;
        out[5 * i + 3] = (bits >> 24) as u8;
        out[5 * i + 4] = (bits >> 32) as u8;
    }
}

fn byte_decode_decompress_10(bytes: &[u8; 320]) -> Poly {
    let mut out = [0u16; N];
    for i in 0..64 {
        let bits = u64::from(bytes[5 * i])
            | (u64::from(bytes[5 * i + 1]) << 8)
            | (u64::from(bytes[5 * i + 2]) << 16)
            | (u64::from(bytes[5 * i + 3]) << 24)
            | (u64::from(bytes[5 * i + 4]) << 32);
        out[4 * i] = decompress_d((bits & 0x3FF) as u16, 10);
        out[4 * i + 1] = decompress_d(((bits >> 10) & 0x3FF) as u16, 10);
        out[4 * i + 2] = decompress_d(((bits >> 20) & 0x3FF) as u16, 10);
        out[4 * i + 3] = decompress_d(((bits >> 30) & 0x3FF) as u16, 10);
    }
    out
}

fn byte_encode_compress_4(poly: &Poly, out: &mut [u8; 128]) {
    for i in 0..128 {
        let c0 = compress_d(poly[2 * i], 4) as u8;
        let c1 = compress_d(poly[2 * i + 1], 4) as u8;
        out[i] = c0 | (c1 << 4);
    }
}

fn byte_decode_decompress_4(bytes: &[u8; 128]) -> Poly {
    let mut out = [0u16; N];
    for (i, &b) in bytes.iter().enumerate() {
        out[2 * i] = decompress_d(u16::from(b & 0x0F), 4);
        out[2 * i + 1] = decompress_d(u16::from(b >> 4), 4);
    }
    out
}

fn byte_encode_compress_1(poly: &Poly, out: &mut [u8; 32]) {
    for (i, slot) in out.iter_mut().enumerate() {
        let mut byte = 0u8;
        for bit in 0..8 {
            byte |= (compress_d(poly[8 * i + bit], 1) as u8) << bit;
        }
        *slot = byte;
    }
}

fn byte_decode_decompress_1(bytes: &[u8; 32]) -> Poly {
    let mut out = [0u16; N];
    for (i, &byte) in bytes.iter().enumerate() {
        for bit in 0..8 {
            out[8 * i + bit] = decompress_d(u16::from((byte >> bit) & 1), 1);
        }
    }
    out
}

fn kpke_keygen(d: &[u8; 32]) -> ([u8; MLKEM768_EK_BYTES], [u8; DK_PKE_BYTES]) {
    let mut g = Sha3_512::new();
    g.update(d);
    g.update(&[K as u8]);
    let mut gh = g.finalize();
    let mut rho = [0u8; 32];
    let mut sigma = [0u8; 32];
    rho.copy_from_slice(&gh[..32]);
    sigma.copy_from_slice(&gh[32..64]);
    zeroize(&mut gh);

    let mut s = [[0u16; N]; K];
    for (i, poly) in s.iter_mut().enumerate() {
        *poly = sample_poly_cbd2(&sigma, i as u8);
        ntt(poly);
    }

    let mut ek = [0u8; MLKEM768_EK_BYTES];
    let mut dk_pke = [0u8; DK_PKE_BYTES];
    for i in 0..K {
        let mut acc = sample_poly_cbd2(&sigma, (K + i) as u8);
        ntt(&mut acc);
        for (j, sj) in s.iter().enumerate() {
            let a_ij = sample_ntt(&rho, j as u8, i as u8);
            mul_ntts_add_assign(&mut acc, &a_ij, sj);
        }
        let mut chunk = [0u8; 384];
        byte_encode_12(&acc, &mut chunk);
        ek[384 * i..384 * (i + 1)].copy_from_slice(&chunk);
        zeroize_poly(&mut acc);
    }
    ek[DK_PKE_BYTES..].copy_from_slice(&rho);

    for (i, si) in s.iter_mut().enumerate() {
        let mut chunk = [0u8; 384];
        byte_encode_12(si, &mut chunk);
        dk_pke[384 * i..384 * (i + 1)].copy_from_slice(&chunk);
        zeroize(&mut chunk);
        zeroize_poly(si);
    }
    zeroize(&mut sigma);
    (ek, dk_pke)
}

fn kpke_encrypt(
    ek: &[u8; MLKEM768_EK_BYTES],
    m: &[u8; 32],
    r: &[u8; 32],
) -> [u8; MLKEM768_CT_BYTES] {
    let mut rho = [0u8; 32];
    rho.copy_from_slice(&ek[DK_PKE_BYTES..]);

    let mut y = [[0u16; N]; K];
    for (i, poly) in y.iter_mut().enumerate() {
        *poly = sample_poly_cbd2(r, i as u8);
        ntt(poly);
    }

    let mut ct = [0u8; MLKEM768_CT_BYTES];
    for i in 0..K {
        let mut acc = [0u16; N];
        for (j, yj) in y.iter().enumerate() {
            let a_ji = sample_ntt(&rho, i as u8, j as u8);
            mul_ntts_add_assign(&mut acc, &a_ji, yj);
        }
        inv_ntt(&mut acc);
        let mut e1 = sample_poly_cbd2(r, (K + i) as u8);
        poly_add_assign(&mut acc, &e1);
        zeroize_poly(&mut e1);
        let mut c1_chunk = [0u8; 320];
        byte_encode_compress_10(&acc, &mut c1_chunk);
        ct[320 * i..320 * (i + 1)].copy_from_slice(&c1_chunk);
        zeroize_poly(&mut acc);
    }

    let mut acc_v = [0u16; N];
    for (i, yi) in y.iter().enumerate() {
        let mut t_bytes = [0u8; 384];
        t_bytes.copy_from_slice(&ek[384 * i..384 * (i + 1)]);
        let t_i = byte_decode_12(&t_bytes);
        mul_ntts_add_assign(&mut acc_v, &t_i, yi);
    }
    inv_ntt(&mut acc_v);
    let mut e2 = sample_poly_cbd2(r, (2 * K) as u8);
    let mut mu = byte_decode_decompress_1(m);
    poly_add_assign(&mut acc_v, &e2);
    poly_add_assign(&mut acc_v, &mu);
    zeroize_poly(&mut e2);
    zeroize_poly(&mut mu);
    let mut c2 = [0u8; 128];
    byte_encode_compress_4(&acc_v, &mut c2);
    ct[C1_BYTES..].copy_from_slice(&c2);
    zeroize_poly(&mut acc_v);

    for yi in &mut y {
        zeroize_poly(yi);
    }
    ct
}

fn kpke_decrypt(dk_pke: &[u8; DK_PKE_BYTES], ct: &[u8; MLKEM768_CT_BYTES]) -> [u8; 32] {
    let mut acc = [0u16; N];
    for i in 0..K {
        let mut u_bytes = [0u8; 320];
        u_bytes.copy_from_slice(&ct[320 * i..320 * (i + 1)]);
        let mut u_i = byte_decode_decompress_10(&u_bytes);
        ntt(&mut u_i);
        let mut s_bytes = [0u8; 384];
        s_bytes.copy_from_slice(&dk_pke[384 * i..384 * (i + 1)]);
        let mut s_i = byte_decode_12(&s_bytes);
        mul_ntts_add_assign(&mut acc, &s_i, &u_i);
        zeroize(&mut s_bytes);
        zeroize_poly(&mut s_i);
        zeroize_poly(&mut u_i);
    }
    inv_ntt(&mut acc);
    let mut v_bytes = [0u8; 128];
    v_bytes.copy_from_slice(&ct[C1_BYTES..]);
    let v = byte_decode_decompress_4(&v_bytes);
    let mut w = poly_sub(&v, &acc);
    let mut msg = [0u8; 32];
    byte_encode_compress_1(&w, &mut msg);
    zeroize_poly(&mut acc);
    zeroize_poly(&mut w);
    msg
}

/// Validates FIPS 203 section 7.2 encapsulation key modulus bounds (`c < 3329`).
#[must_use]
pub fn mlkem768_validate_ek(ek: &[u8; MLKEM768_EK_BYTES]) -> bool {
    let mut ok = 1u8;
    for i in 0..(128 * K) {
        let b0 = u16::from(ek[3 * i]);
        let b1 = u16::from(ek[3 * i + 1]);
        let b2 = u16::from(ek[3 * i + 2]);
        let c0 = b0 | ((b1 & 0x0F) << 8);
        let c1 = (b1 >> 4) | (b2 << 4);
        ok &= u8::from(c0 < Q_U16);
        ok &= u8::from(c1 < Q_U16);
    }
    ok == 1
}

/// Generates an `ML-KEM-768` keypair deterministically from `seed = d || z`.
#[must_use]
pub fn mlkem768_keygen_deterministic(
    seed: &[u8; MLKEM768_SEED_BYTES],
) -> ([u8; MLKEM768_EK_BYTES], [u8; MLKEM768_DK_BYTES]) {
    let mut d = [0u8; 32];
    d.copy_from_slice(&seed[..32]);
    let (ek, mut dk_pke) = kpke_keygen(&d);
    let h_ek: [u8; SHA3_256_DIGEST_BYTES] = sha3_256_digest(&ek);

    let mut dk = [0u8; MLKEM768_DK_BYTES];
    dk[..DK_PKE_BYTES].copy_from_slice(&dk_pke);
    dk[DK_PKE_BYTES..DK_PKE_BYTES + MLKEM768_EK_BYTES].copy_from_slice(&ek);
    dk[DK_PKE_BYTES + MLKEM768_EK_BYTES..DK_PKE_BYTES + MLKEM768_EK_BYTES + 32]
        .copy_from_slice(&h_ek);
    dk[DK_PKE_BYTES + MLKEM768_EK_BYTES + 32..].copy_from_slice(&seed[32..64]);

    zeroize(&mut d);
    zeroize(&mut dk_pke);
    (ek, dk)
}

/// Encapsulates against `ek` deterministically using 32-byte randomness `m`.
pub fn mlkem768_encapsulate_deterministic(
    ek: &[u8; MLKEM768_EK_BYTES],
    m: &[u8; MLKEM768_ENCAP_SEED_BYTES],
) -> Result<([u8; MLKEM768_CT_BYTES], [u8; MLKEM768_SS_BYTES]), CryptoError> {
    if !mlkem768_validate_ek(ek) {
        return Err(CryptoError::VerificationFailed);
    }
    let h_ek = sha3_256_digest(ek);
    let mut g = Sha3_512::new();
    g.update(m);
    g.update(&h_ek);
    let mut kr: [u8; SHA3_512_DIGEST_BYTES] = g.finalize();
    let mut k_ss = [0u8; MLKEM768_SS_BYTES];
    let mut r = [0u8; 32];
    k_ss.copy_from_slice(&kr[..32]);
    r.copy_from_slice(&kr[32..64]);
    let ct = kpke_encrypt(ek, m, &r);
    zeroize(&mut kr);
    zeroize(&mut r);
    Ok((ct, k_ss))
}

/// Decapsulates `ct` under `dk` with constant-time implicit rejection (FIPS 203).
#[must_use]
pub fn mlkem768_decapsulate(
    dk: &[u8; MLKEM768_DK_BYTES],
    ct: &[u8; MLKEM768_CT_BYTES],
) -> [u8; MLKEM768_SS_BYTES] {
    let mut dk_pke = [0u8; DK_PKE_BYTES];
    let mut ek = [0u8; MLKEM768_EK_BYTES];
    let mut h = [0u8; 32];
    let mut z = [0u8; 32];
    dk_pke.copy_from_slice(&dk[..DK_PKE_BYTES]);
    ek.copy_from_slice(&dk[DK_PKE_BYTES..DK_PKE_BYTES + MLKEM768_EK_BYTES]);
    h.copy_from_slice(&dk[DK_PKE_BYTES + MLKEM768_EK_BYTES..DK_PKE_BYTES + MLKEM768_EK_BYTES + 32]);
    z.copy_from_slice(&dk[DK_PKE_BYTES + MLKEM768_EK_BYTES + 32..]);

    let mut m_prime = kpke_decrypt(&dk_pke, ct);
    let mut g = Sha3_512::new();
    g.update(&m_prime);
    g.update(&h);
    let mut kr = g.finalize();
    let mut k_prime = [0u8; MLKEM768_SS_BYTES];
    let mut r_prime = [0u8; 32];
    k_prime.copy_from_slice(&kr[..32]);
    r_prime.copy_from_slice(&kr[32..64]);

    let mut j = Shake256::new();
    j.update(&z);
    j.update(ct);
    let mut k_bar = [0u8; MLKEM768_SS_BYTES];
    j.finalize_xof().squeeze(&mut k_bar);

    let mut c_prime = kpke_encrypt(&ek, &m_prime, &r_prime);
    let equal = ct_eq_bytes(ct, &c_prime);
    let out = ct_select_bytes(equal, &k_prime, &k_bar);

    zeroize(&mut dk_pke);
    zeroize(&mut z);
    zeroize(&mut m_prime);
    zeroize(&mut kr);
    zeroize(&mut r_prime);
    zeroize(&mut k_prime);
    zeroize(&mut k_bar);
    zeroize(&mut c_prime);
    out
}

/// Derives the hybrid `X-Wing` public key (`1216 B`) from a 32-byte seed.
#[must_use]
pub fn xwing_keygen_deterministic(seed: &[u8; XWING_SEED_BYTES]) -> [u8; XWING_PK_BYTES] {
    let mut expanded = [0u8; 96];
    shake256_xof(seed, &mut expanded);
    let mut ml_seed = [0u8; MLKEM768_SEED_BYTES];
    let mut sk_x = [0u8; X25519_KEY_BYTES];
    ml_seed.copy_from_slice(&expanded[..64]);
    sk_x.copy_from_slice(&expanded[64..96]);
    let (ek_m, mut dk_m) = mlkem768_keygen_deterministic(&ml_seed);
    let pk_x = x25519_basepoint(&sk_x);

    let mut pk = [0u8; XWING_PK_BYTES];
    pk[..MLKEM768_EK_BYTES].copy_from_slice(&ek_m);
    pk[MLKEM768_EK_BYTES..].copy_from_slice(&pk_x);

    zeroize(&mut expanded);
    zeroize(&mut ml_seed);
    zeroize(&mut sk_x);
    zeroize(&mut dk_m);
    pk
}

/// Encapsulates a full hybrid `X-Wing` ciphertext (`1120 B`) and 32-byte shared secret.
pub fn xwing_encapsulate_deterministic(
    pk: &[u8; XWING_PK_BYTES],
    eseed: &[u8; XWING_ENCAP_SEED_BYTES],
) -> Result<([u8; XWING_CT_BYTES], [u8; XWING_SS_BYTES]), CryptoError> {
    let mut ek_m = [0u8; MLKEM768_EK_BYTES];
    let mut pk_x = [0u8; X25519_KEY_BYTES];
    ek_m.copy_from_slice(&pk[..MLKEM768_EK_BYTES]);
    pk_x.copy_from_slice(&pk[MLKEM768_EK_BYTES..]);
    if is_all_zero(&ek_m) || is_all_zero(&pk_x) {
        return Err(CryptoError::VerificationFailed);
    }

    let mut eseed_m = [0u8; MLKEM768_ENCAP_SEED_BYTES];
    let mut eseed_x = [0u8; X25519_KEY_BYTES];
    eseed_m.copy_from_slice(&eseed[..32]);
    eseed_x.copy_from_slice(&eseed[32..64]);

    let (ct_m, mut ss_m) = match mlkem768_encapsulate_deterministic(&ek_m, &eseed_m) {
        Ok(pair) => pair,
        Err(err) => {
            zeroize(&mut eseed_m);
            zeroize(&mut eseed_x);
            return Err(err);
        }
    };
    let mut ss_x = match x25519_checked(&eseed_x, &pk_x) {
        Ok(ss) => ss,
        Err(err) => {
            zeroize(&mut eseed_m);
            zeroize(&mut eseed_x);
            zeroize(&mut ss_m);
            return Err(err);
        }
    };
    let ct_x = x25519_basepoint(&eseed_x);
    let mut ss = xwing_combine(&ss_m, &ss_x, &ct_x, &pk_x);
    if is_all_zero(&ct_m)
        || is_all_zero(&ct_x)
        || is_all_zero(&ss_m)
        || is_all_zero(&ss_x)
        || is_all_zero(&ss)
    {
        zeroize(&mut eseed_m);
        zeroize(&mut eseed_x);
        zeroize(&mut ss_m);
        zeroize(&mut ss_x);
        zeroize(&mut ss);
        return Err(CryptoError::VerificationFailed);
    }

    let mut ct = [0u8; XWING_CT_BYTES];
    ct[..MLKEM768_CT_BYTES].copy_from_slice(&ct_m);
    ct[MLKEM768_CT_BYTES..].copy_from_slice(&ct_x);

    zeroize(&mut eseed_m);
    zeroize(&mut eseed_x);
    zeroize(&mut ss_m);
    zeroize(&mut ss_x);
    Ok((ct, ss))
}

/// Decapsulates a full hybrid `X-Wing` ciphertext (`1120 B`) from a 32-byte seed.
#[must_use]
pub fn xwing_decapsulate(
    seed: &[u8; XWING_SEED_BYTES],
    ct: &[u8; XWING_CT_BYTES],
) -> [u8; XWING_SS_BYTES] {
    let mut expanded = [0u8; 96];
    shake256_xof(seed, &mut expanded);
    let mut ml_seed = [0u8; MLKEM768_SEED_BYTES];
    let mut sk_x = [0u8; X25519_KEY_BYTES];
    ml_seed.copy_from_slice(&expanded[..64]);
    sk_x.copy_from_slice(&expanded[64..96]);
    let (_ek_m, mut dk_m) = mlkem768_keygen_deterministic(&ml_seed);
    let pk_x = x25519_basepoint(&sk_x);

    let mut ct_m = [0u8; MLKEM768_CT_BYTES];
    let mut ct_x = [0u8; X25519_KEY_BYTES];
    ct_m.copy_from_slice(&ct[..MLKEM768_CT_BYTES]);
    ct_x.copy_from_slice(&ct[MLKEM768_CT_BYTES..]);

    let mut ss_m = mlkem768_decapsulate(&dk_m, &ct_m);
    let mut ss_x = x25519(&sk_x, &ct_x);
    let ss = xwing_combine(&ss_m, &ss_x, &ct_x, &pk_x);

    zeroize(&mut expanded);
    zeroize(&mut ml_seed);
    zeroize(&mut sk_x);
    zeroize(&mut dk_m);
    zeroize(&mut ss_m);
    zeroize(&mut ss_x);
    ss
}

/// Generates an `RFC 10024` `X25519MLKEM768` client share (`ek || x25519_pk`, `1216 B`).
#[must_use]
pub fn x25519_mlkem768_client_keygen_deterministic(
    mlkem_seed64: &[u8; MLKEM768_SEED_BYTES],
    x25519_sk: &[u8; X25519_KEY_BYTES],
) -> (
    [u8; X25519MLKEM768_CLIENT_SHARE_BYTES],
    [u8; MLKEM768_DK_BYTES],
) {
    let (ek, dk) = mlkem768_keygen_deterministic(mlkem_seed64);
    let x_pk = x25519_basepoint(x25519_sk);
    let mut client_share = [0u8; X25519MLKEM768_CLIENT_SHARE_BYTES];
    client_share[..MLKEM768_EK_BYTES].copy_from_slice(&ek);
    client_share[MLKEM768_EK_BYTES..].copy_from_slice(&x_pk);
    (client_share, dk)
}

/// Encapsulates an `RFC 10024` `X25519MLKEM768` server share (`ct || x25519_pk`, `1120 B`).
///
/// Rejects low-order peer `X25519` keys and non-canonical `ML-KEM-768` encapsulation keys.
pub fn x25519_mlkem768_server_encap_deterministic(
    client_share: &[u8; X25519MLKEM768_CLIENT_SHARE_BYTES],
    mlkem_encap_seed32: &[u8; MLKEM768_ENCAP_SEED_BYTES],
    server_x25519_sk: &[u8; X25519_KEY_BYTES],
) -> Result<
    (
        [u8; X25519MLKEM768_SERVER_SHARE_BYTES],
        [u8; X25519MLKEM768_SS_BYTES],
    ),
    CryptoError,
> {
    let ek: &[u8; MLKEM768_EK_BYTES] = client_share[..MLKEM768_EK_BYTES]
        .try_into()
        .map_err(|_| CryptoError::VerificationFailed)?;
    let client_x_pk: &[u8; X25519_KEY_BYTES] = client_share[MLKEM768_EK_BYTES..]
        .try_into()
        .map_err(|_| CryptoError::VerificationFailed)?;
    if is_all_zero(ek) || is_all_zero(client_x_pk) {
        return Err(CryptoError::VerificationFailed);
    }

    let mut x_ss = x25519_checked(server_x25519_sk, client_x_pk)?;
    let (ct, mut pq_ss) = match mlkem768_encapsulate_deterministic(ek, mlkem_encap_seed32) {
        Ok(pair) => pair,
        Err(err) => {
            zeroize(&mut x_ss);
            return Err(err);
        }
    };
    let server_x_pk = x25519_basepoint(server_x25519_sk);
    if is_all_zero(&ct) || is_all_zero(&server_x_pk) || is_all_zero(&pq_ss) || is_all_zero(&x_ss) {
        zeroize(&mut pq_ss);
        zeroize(&mut x_ss);
        return Err(CryptoError::VerificationFailed);
    }

    let mut server_share = [0u8; X25519MLKEM768_SERVER_SHARE_BYTES];
    server_share[..MLKEM768_CT_BYTES].copy_from_slice(&ct);
    server_share[MLKEM768_CT_BYTES..].copy_from_slice(&server_x_pk);

    let mut ss = [0u8; X25519MLKEM768_SS_BYTES];
    ss[..MLKEM768_SS_BYTES].copy_from_slice(&pq_ss);
    ss[MLKEM768_SS_BYTES..].copy_from_slice(&x_ss);

    zeroize(&mut pq_ss);
    zeroize(&mut x_ss);
    Ok((server_share, ss))
}

/// Decapsulates an `RFC 10024` `X25519MLKEM768` server share into `pq_ss || x_ss` (`64 B`).
///
/// Rejects low-order peer `X25519` keys and uses FIPS 203 implicit rejection for `ct`.
pub fn x25519_mlkem768_client_decap(
    mlkem_dk: &[u8; MLKEM768_DK_BYTES],
    client_x25519_sk: &[u8; X25519_KEY_BYTES],
    server_share: &[u8; X25519MLKEM768_SERVER_SHARE_BYTES],
) -> Result<[u8; X25519MLKEM768_SS_BYTES], CryptoError> {
    let ct: &[u8; MLKEM768_CT_BYTES] = server_share[..MLKEM768_CT_BYTES]
        .try_into()
        .map_err(|_| CryptoError::VerificationFailed)?;
    let server_x_pk: &[u8; X25519_KEY_BYTES] = server_share[MLKEM768_CT_BYTES..]
        .try_into()
        .map_err(|_| CryptoError::VerificationFailed)?;
    if is_all_zero(mlkem_dk) || is_all_zero(ct) || is_all_zero(server_x_pk) {
        return Err(CryptoError::VerificationFailed);
    }

    let mut x_ss = x25519_checked(client_x25519_sk, server_x_pk)?;
    let mut pq_ss = mlkem768_decapsulate(mlkem_dk, ct);
    if is_all_zero(&pq_ss) || is_all_zero(&x_ss) {
        zeroize(&mut pq_ss);
        zeroize(&mut x_ss);
        return Err(CryptoError::VerificationFailed);
    }

    let mut ss = [0u8; X25519MLKEM768_SS_BYTES];
    ss[..MLKEM768_SS_BYTES].copy_from_slice(&pq_ss);
    ss[MLKEM768_SS_BYTES..].copy_from_slice(&x_ss);

    zeroize(&mut pq_ss);
    zeroize(&mut x_ss);
    Ok(ss)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xwing_encapsulate_rejects_low_order_x25519_peer_key_and_bad_ek() {
        let seed = [0x42u8; XWING_SEED_BYTES];
        let eseed = [0x24u8; XWING_ENCAP_SEED_BYTES];
        let mut pk = xwing_keygen_deterministic(&seed);

        // Zeroing the X25519 public key tail yields a low-order peer point.
        pk[MLKEM768_EK_BYTES..].fill(0);
        assert_eq!(
            xwing_encapsulate_deterministic(&pk, &eseed),
            Err(CryptoError::VerificationFailed)
        );

        // Non-canonical ML-KEM-768 coefficient (0xFFF >= 3329) must also fail closed.
        let mut bad_ek_pk = xwing_keygen_deterministic(&seed);
        bad_ek_pk[0] = 0xFF;
        bad_ek_pk[1] = 0xFF;
        assert_eq!(
            xwing_encapsulate_deterministic(&bad_ek_pk, &eseed),
            Err(CryptoError::VerificationFailed)
        );

        // Zeroing the ML-KEM-768 encapsulation key prefix must also fail closed.
        let mut zero_ek_pk = xwing_keygen_deterministic(&seed);
        zero_ek_pk[..MLKEM768_EK_BYTES].fill(0);
        assert_eq!(
            xwing_encapsulate_deterministic(&zero_ek_pk, &eseed),
            Err(CryptoError::VerificationFailed)
        );
    }

    #[test]
    fn x25519_mlkem768_rejects_all_zero_keys_and_shares() {
        let mlkem_seed = [0x11u8; MLKEM768_SEED_BYTES];
        let encap_seed = [0x22u8; MLKEM768_ENCAP_SEED_BYTES];
        let client_x_sk = [0x33u8; X25519_KEY_BYTES];
        let server_x_sk = [0x44u8; X25519_KEY_BYTES];

        let (client_share, mlkem_dk) =
            x25519_mlkem768_client_keygen_deterministic(&mlkem_seed, &client_x_sk);
        let encap =
            x25519_mlkem768_server_encap_deterministic(&client_share, &encap_seed, &server_x_sk);
        assert!(encap.is_ok());
        let Ok((server_share, server_ss)) = encap else {
            return;
        };
        assert_eq!(
            x25519_mlkem768_client_decap(&mlkem_dk, &client_x_sk, &server_share),
            Ok(server_ss)
        );

        assert_eq!(
            x25519_mlkem768_server_encap_deterministic(
                &[0u8; X25519MLKEM768_CLIENT_SHARE_BYTES],
                &encap_seed,
                &server_x_sk,
            ),
            Err(CryptoError::VerificationFailed)
        );

        let mut zero_ek_share = client_share;
        zero_ek_share[..MLKEM768_EK_BYTES].fill(0);
        assert_eq!(
            x25519_mlkem768_server_encap_deterministic(&zero_ek_share, &encap_seed, &server_x_sk),
            Err(CryptoError::VerificationFailed)
        );

        let mut zero_x_share = client_share;
        zero_x_share[MLKEM768_EK_BYTES..].fill(0);
        assert_eq!(
            x25519_mlkem768_server_encap_deterministic(&zero_x_share, &encap_seed, &server_x_sk),
            Err(CryptoError::VerificationFailed)
        );

        assert_eq!(
            x25519_mlkem768_client_decap(&[0u8; MLKEM768_DK_BYTES], &client_x_sk, &server_share,),
            Err(CryptoError::VerificationFailed)
        );

        assert_eq!(
            x25519_mlkem768_client_decap(
                &mlkem_dk,
                &client_x_sk,
                &[0u8; X25519MLKEM768_SERVER_SHARE_BYTES],
            ),
            Err(CryptoError::VerificationFailed)
        );

        let mut zero_ct_server = server_share;
        zero_ct_server[..MLKEM768_CT_BYTES].fill(0);
        assert_eq!(
            x25519_mlkem768_client_decap(&mlkem_dk, &client_x_sk, &zero_ct_server),
            Err(CryptoError::VerificationFailed)
        );

        let mut zero_x_server = server_share;
        zero_x_server[MLKEM768_CT_BYTES..].fill(0);
        assert_eq!(
            x25519_mlkem768_client_decap(&mlkem_dk, &client_x_sk, &zero_x_server),
            Err(CryptoError::VerificationFailed)
        );
    }
}
