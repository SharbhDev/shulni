//! Pure `#![no_std]`, zero-alloc RFC 8439 `ChaCha20-Poly1305`, `HChaCha20`,
//! and `XChaCha20-Poly1305` AEAD (`ADR-0010`).

use crate::crypto::{CryptoError, XCHACHA20_NONCE_BYTES, XCHACHA20_TAG_BYTES, ct_eq_bytes};
use core::hint::black_box;

pub const CHACHA20_KEY_BYTES: usize = 32;
pub const CHACHA20_NONCE_BYTES: usize = 12;
pub const HCHACHA20_NONCE_BYTES: usize = 16;
pub const POLY1305_KEY_BYTES: usize = 32;
pub const POLY1305_TAG_BYTES: usize = XCHACHA20_TAG_BYTES;
/// Maximum RFC 8439 plaintext/ciphertext length before the 32-bit block counter wraps to `0`.
pub const MAX_CHACHA20_PLAINTEXT_BYTES: u64 = (u32::MAX as u64) * 64;

const CHACHA_CONSTANTS: [u32; 4] = [0x6170_7865, 0x3320_646e, 0x7962_2d32, 0x6b20_6574];

fn read_u32_le(bytes: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([bytes[off], bytes[off + 1], bytes[off + 2], bytes[off + 3]])
}

fn zeroize(buf: &mut [u8]) {
    crate::wipe::zeroize_bytes(buf);
}

fn zeroize_u32s(buf: &mut [u32]) {
    crate::wipe::zeroize_u32s(buf);
}

#[inline]
fn quarter_round(state: &mut [u32; 16], a: usize, b: usize, c: usize, d: usize) {
    state[a] = state[a].wrapping_add(state[b]);
    state[d] ^= state[a];
    state[d] = state[d].rotate_left(16);

    state[c] = state[c].wrapping_add(state[d]);
    state[b] ^= state[c];
    state[b] = state[b].rotate_left(12);

    state[a] = state[a].wrapping_add(state[b]);
    state[d] ^= state[a];
    state[d] = state[d].rotate_left(8);

    state[c] = state[c].wrapping_add(state[d]);
    state[b] ^= state[c];
    state[b] = state[b].rotate_left(7);
}

fn chacha20_rounds(state: &mut [u32; 16]) {
    for _ in 0..10 {
        // Column rounds
        quarter_round(state, 0, 4, 8, 12);
        quarter_round(state, 1, 5, 9, 13);
        quarter_round(state, 2, 6, 10, 14);
        quarter_round(state, 3, 7, 11, 15);
        // Diagonal rounds
        quarter_round(state, 0, 5, 10, 15);
        quarter_round(state, 1, 6, 11, 12);
        quarter_round(state, 2, 7, 8, 13);
        quarter_round(state, 3, 4, 9, 14);
    }
}

/// Computes one 64-byte RFC 8439 `ChaCha20` keystream block.
#[must_use]
pub fn chacha20_block(
    key: &[u8; CHACHA20_KEY_BYTES],
    counter: u32,
    nonce: &[u8; CHACHA20_NONCE_BYTES],
) -> [u8; 64] {
    let mut initial = [
        CHACHA_CONSTANTS[0],
        CHACHA_CONSTANTS[1],
        CHACHA_CONSTANTS[2],
        CHACHA_CONSTANTS[3],
        read_u32_le(key, 0),
        read_u32_le(key, 4),
        read_u32_le(key, 8),
        read_u32_le(key, 12),
        read_u32_le(key, 16),
        read_u32_le(key, 20),
        read_u32_le(key, 24),
        read_u32_le(key, 28),
        counter,
        read_u32_le(nonce, 0),
        read_u32_le(nonce, 4),
        read_u32_le(nonce, 8),
    ];
    let mut work = initial;
    chacha20_rounds(&mut work);
    let mut out = [0u8; 64];
    for i in 0..16 {
        let sum = work[i].wrapping_add(initial[i]).to_le_bytes();
        let off = i * 4;
        out[off..off + 4].copy_from_slice(&sum);
    }
    zeroize_u32s(&mut initial);
    zeroize_u32s(&mut work);
    out
}

/// Computes the 32-byte `HChaCha20` subkey (`draft-irtf-cfrg-xchacha` §2.2).
#[must_use]
pub fn hchacha20(key: &[u8; CHACHA20_KEY_BYTES], nonce: &[u8; HCHACHA20_NONCE_BYTES]) -> [u8; 32] {
    let mut state = [
        CHACHA_CONSTANTS[0],
        CHACHA_CONSTANTS[1],
        CHACHA_CONSTANTS[2],
        CHACHA_CONSTANTS[3],
        read_u32_le(key, 0),
        read_u32_le(key, 4),
        read_u32_le(key, 8),
        read_u32_le(key, 12),
        read_u32_le(key, 16),
        read_u32_le(key, 20),
        read_u32_le(key, 24),
        read_u32_le(key, 28),
        read_u32_le(nonce, 0),
        read_u32_le(nonce, 4),
        read_u32_le(nonce, 8),
        read_u32_le(nonce, 12),
    ];
    chacha20_rounds(&mut state);
    let mut out = [0u8; 32];
    for i in 0..4 {
        out[i * 4..i * 4 + 4].copy_from_slice(&state[i].to_le_bytes());
    }
    for i in 0..4 {
        out[16 + i * 4..16 + i * 4 + 4].copy_from_slice(&state[12 + i].to_le_bytes());
    }
    zeroize_u32s(&mut state);
    out
}

fn chacha20_xor(
    key: &[u8; CHACHA20_KEY_BYTES],
    initial_counter: u32,
    nonce: &[u8; CHACHA20_NONCE_BYTES],
    data: &mut [u8],
) -> Result<(), CryptoError> {
    let blocks = u64::try_from(data.len().div_ceil(64)).map_err(|_| CryptoError::BufferTooSmall)?;
    if blocks > 0 && u64::from(initial_counter).saturating_add(blocks - 1) > u64::from(u32::MAX) {
        return Err(CryptoError::BufferTooSmall);
    }
    let mut counter = initial_counter;
    let mut pos = 0usize;
    while pos < data.len() {
        let mut block = chacha20_block(key, counter, nonce);
        let take = (data.len() - pos).min(64);
        for i in 0..take {
            data[pos + i] ^= block[i];
        }
        zeroize(&mut block);
        pos += take;
        if pos < data.len() {
            counter = counter.checked_add(1).ok_or(CryptoError::BufferTooSmall)?;
        }
    }
    Ok(())
}

/// Constant-time radix-$2^{26}$ RFC 8439 `Poly1305` authenticator.
struct Poly1305 {
    r: [u32; 5],
    s: [u32; 4],
    pad: [u32; 4],
    h: [u32; 5],
    buf: [u8; 16],
    buf_len: usize,
}

impl Drop for Poly1305 {
    fn drop(&mut self) {
        zeroize_u32s(&mut self.r);
        zeroize_u32s(&mut self.s);
        zeroize_u32s(&mut self.pad);
        zeroize_u32s(&mut self.h);
        zeroize(&mut self.buf);
        self.buf_len = black_box(0);
    }
}

impl Poly1305 {
    fn new(key: &[u8; POLY1305_KEY_BYTES]) -> Self {
        let t0 = read_u32_le(key, 0);
        let t1 = read_u32_le(key, 4);
        let t2 = read_u32_le(key, 8);
        let t3 = read_u32_le(key, 12);

        let r0 = t0 & 0x03ff_ffff;
        let r1 = ((t0 >> 26) | (t1 << 6)) & 0x03ff_ff03;
        let r2 = ((t1 >> 20) | (t2 << 12)) & 0x03ff_c0ff;
        let r3 = ((t2 >> 14) | (t3 << 18)) & 0x03f0_3fff;
        let r4 = (t3 >> 8) & 0x000f_ffff;

        Self {
            r: [r0, r1, r2, r3, r4],
            s: [r1 * 5, r2 * 5, r3 * 5, r4 * 5],
            pad: [
                read_u32_le(key, 16),
                read_u32_le(key, 20),
                read_u32_le(key, 24),
                read_u32_le(key, 28),
            ],
            h: [0; 5],
            buf: [0; 16],
            buf_len: 0,
        }
    }

    fn process_block(&mut self, block: &[u8; 16], is_final: bool) {
        let hibit = if is_final { 0u32 } else { 1u32 << 24 };
        let t0 = read_u32_le(block, 0);
        let t1 = read_u32_le(block, 4);
        let t2 = read_u32_le(block, 8);
        let t3 = read_u32_le(block, 12);

        let h0 = u64::from(self.h[0].wrapping_add(t0 & 0x03ff_ffff));
        let h1 = u64::from(self.h[1].wrapping_add(((t0 >> 26) | (t1 << 6)) & 0x03ff_ffff));
        let h2 = u64::from(self.h[2].wrapping_add(((t1 >> 20) | (t2 << 12)) & 0x03ff_ffff));
        let h3 = u64::from(self.h[3].wrapping_add(((t2 >> 14) | (t3 << 18)) & 0x03ff_ffff));
        let h4 = u64::from(self.h[4].wrapping_add((t3 >> 8) | hibit));

        let r0 = u64::from(self.r[0]);
        let r1 = u64::from(self.r[1]);
        let r2 = u64::from(self.r[2]);
        let r3 = u64::from(self.r[3]);
        let r4 = u64::from(self.r[4]);

        let s1 = u64::from(self.s[0]);
        let s2 = u64::from(self.s[1]);
        let s3 = u64::from(self.s[2]);
        let s4 = u64::from(self.s[3]);

        let d0 = h0 * r0 + h1 * s4 + h2 * s3 + h3 * s2 + h4 * s1;
        let mut d1 = h0 * r1 + h1 * r0 + h2 * s4 + h3 * s3 + h4 * s2;
        let mut d2 = h0 * r2 + h1 * r1 + h2 * r0 + h3 * s4 + h4 * s3;
        let mut d3 = h0 * r3 + h1 * r2 + h2 * r1 + h3 * r0 + h4 * s4;
        let mut d4 = h0 * r4 + h1 * r3 + h2 * r2 + h3 * r1 + h4 * r0;

        let mut c = d0 >> 26;
        let mut nh0 = (d0 as u32) & 0x03ff_ffff;
        d1 += c;
        c = d1 >> 26;
        let mut nh1 = (d1 as u32) & 0x03ff_ffff;
        d2 += c;
        c = d2 >> 26;
        let nh2 = (d2 as u32) & 0x03ff_ffff;
        d3 += c;
        c = d3 >> 26;
        let nh3 = (d3 as u32) & 0x03ff_ffff;
        d4 += c;
        c = d4 >> 26;
        let nh4 = (d4 as u32) & 0x03ff_ffff;

        nh0 = nh0.wrapping_add((c as u32).wrapping_mul(5));
        let carry = nh0 >> 26;
        nh0 &= 0x03ff_ffff;
        nh1 = nh1.wrapping_add(carry);

        self.h = [nh0, nh1, nh2, nh3, nh4];
    }

    fn update(&mut self, mut data: &[u8]) {
        while !data.is_empty() {
            let take = data.len().min(16 - self.buf_len);
            self.buf[self.buf_len..self.buf_len + take].copy_from_slice(&data[..take]);
            self.buf_len += take;
            data = &data[take..];
            if self.buf_len == 16 {
                let mut block = self.buf;
                self.process_block(&block, false);
                zeroize(&mut block);
                self.buf_len = 0;
            }
        }
    }

    fn update_pad16(&mut self, len: usize) {
        let rem = len % 16;
        if rem != 0 {
            let zeros = [0u8; 16];
            self.update(&zeros[..16 - rem]);
        }
    }

    fn finalize(mut self) -> [u8; POLY1305_TAG_BYTES] {
        if self.buf_len > 0 {
            let mut last = self.buf;
            last[self.buf_len] = 1;
            let mut i = self.buf_len + 1;
            while i < 16 {
                last[i] = 0;
                i += 1;
            }
            self.process_block(&last, true);
            zeroize(&mut last);
        }

        let mut h0 = self.h[0];
        let mut h1 = self.h[1];
        let mut h2 = self.h[2];
        let mut h3 = self.h[3];
        let mut h4 = self.h[4];

        // Full carry propagation
        let mut c = h1 >> 26;
        h1 &= 0x03ff_ffff;
        h2 = h2.wrapping_add(c);
        c = h2 >> 26;
        h2 &= 0x03ff_ffff;
        h3 = h3.wrapping_add(c);
        c = h3 >> 26;
        h3 &= 0x03ff_ffff;
        h4 = h4.wrapping_add(c);
        c = h4 >> 26;
        h4 &= 0x03ff_ffff;
        h0 = h0.wrapping_add(c.wrapping_mul(5));
        c = h0 >> 26;
        h0 &= 0x03ff_ffff;
        h1 = h1.wrapping_add(c);

        // Compute h + (-p) = h + 5 - 2^130
        let mut g0 = h0.wrapping_add(5);
        c = g0 >> 26;
        g0 &= 0x03ff_ffff;
        let mut g1 = h1.wrapping_add(c);
        c = g1 >> 26;
        g1 &= 0x03ff_ffff;
        let mut g2 = h2.wrapping_add(c);
        c = g2 >> 26;
        g2 &= 0x03ff_ffff;
        let mut g3 = h3.wrapping_add(c);
        c = g3 >> 26;
        g3 &= 0x03ff_ffff;
        let g4 = h4.wrapping_add(c).wrapping_sub(1u32 << 26);

        // Select h if g4 < 0 (bit 31 set), else g
        let mask = (g4 >> 31).wrapping_sub(1);
        let inv = !mask;
        h0 = (h0 & inv) | (g0 & mask);
        h1 = (h1 & inv) | (g1 & mask);
        h2 = (h2 & inv) | (g2 & mask);
        h3 = (h3 & inv) | (g3 & mask);
        h4 = (h4 & inv) | (g4 & mask);

        // Pack h into 4x32-bit little-endian words mod 2^128
        let mut w0 = h0 | (h1 << 26);
        let mut w1 = (h1 >> 6) | (h2 << 20);
        let mut w2 = (h2 >> 12) | (h3 << 14);
        let mut w3 = (h3 >> 18) | (h4 << 8);

        // Add pad mod 2^128
        let mut acc = u64::from(w0) + u64::from(self.pad[0]);
        w0 = acc as u32;
        acc = (acc >> 32) + u64::from(w1) + u64::from(self.pad[1]);
        w1 = acc as u32;
        acc = (acc >> 32) + u64::from(w2) + u64::from(self.pad[2]);
        w2 = acc as u32;
        acc = (acc >> 32) + u64::from(w3) + u64::from(self.pad[3]);
        w3 = acc as u32;

        let mut tag = [0u8; POLY1305_TAG_BYTES];
        tag[0..4].copy_from_slice(&w0.to_le_bytes());
        tag[4..8].copy_from_slice(&w1.to_le_bytes());
        tag[8..12].copy_from_slice(&w2.to_le_bytes());
        tag[12..16].copy_from_slice(&w3.to_le_bytes());
        tag
    }
}

/// Computes the one-shot RFC 8439 `Poly1305` 16-byte authentication tag.
#[must_use]
pub fn poly1305_mac(key: &[u8; POLY1305_KEY_BYTES], msg: &[u8]) -> [u8; POLY1305_TAG_BYTES] {
    let mut mac = Poly1305::new(key);
    mac.update(msg);
    mac.finalize()
}

fn compute_aead_tag(
    otk: &[u8; POLY1305_KEY_BYTES],
    aad_prefix: &[u8],
    aad_body: &[u8],
    ct: &[u8],
) -> Result<[u8; POLY1305_TAG_BYTES], CryptoError> {
    let aad_len = aad_prefix
        .len()
        .checked_add(aad_body.len())
        .ok_or(CryptoError::BufferTooSmall)?;
    let mut mac = Poly1305::new(otk);
    mac.update(aad_prefix);
    mac.update(aad_body);
    mac.update_pad16(aad_len);
    mac.update(ct);
    mac.update_pad16(ct.len());
    mac.update(&(aad_len as u64).to_le_bytes());
    mac.update(&(ct.len() as u64).to_le_bytes());
    Ok(mac.finalize())
}

pub(crate) fn chacha20_poly1305_seal_parts(
    key: &[u8; CHACHA20_KEY_BYTES],
    nonce: &[u8; CHACHA20_NONCE_BYTES],
    aad_prefix: &[u8],
    aad_body: &[u8],
    plaintext: &[u8],
    out: &mut [u8],
) -> Result<usize, CryptoError> {
    if (plaintext.len() as u64) > MAX_CHACHA20_PLAINTEXT_BYTES {
        return Err(CryptoError::BufferTooSmall);
    }
    let need = plaintext
        .len()
        .checked_add(POLY1305_TAG_BYTES)
        .ok_or(CryptoError::BufferTooSmall)?;
    if out.len() < need {
        return Err(CryptoError::BufferTooSmall);
    }
    let mut otk_block = chacha20_block(key, 0, nonce);
    let mut otk = [0u8; POLY1305_KEY_BYTES];
    otk.copy_from_slice(&otk_block[..POLY1305_KEY_BYTES]);
    zeroize(&mut otk_block);

    out[..plaintext.len()].copy_from_slice(plaintext);
    if let Err(err) = chacha20_xor(key, 1, nonce, &mut out[..plaintext.len()]) {
        zeroize(&mut otk);
        zeroize(&mut out[..need]);
        return Err(err);
    }
    let tag_res = compute_aead_tag(&otk, aad_prefix, aad_body, &out[..plaintext.len()]);
    zeroize(&mut otk);
    let mut tag = match tag_res {
        Ok(t) => t,
        Err(err) => {
            zeroize(&mut out[..need]);
            return Err(err);
        }
    };
    out[plaintext.len()..need].copy_from_slice(&tag);
    zeroize(&mut tag);
    Ok(need)
}

pub(crate) fn chacha20_poly1305_open_parts(
    key: &[u8; CHACHA20_KEY_BYTES],
    nonce: &[u8; CHACHA20_NONCE_BYTES],
    aad_prefix: &[u8],
    aad_body: &[u8],
    ciphertext_and_tag: &[u8],
    out: &mut [u8],
) -> Result<usize, CryptoError> {
    if ciphertext_and_tag.len() < POLY1305_TAG_BYTES {
        zeroize(out);
        return Err(CryptoError::VerificationFailed);
    }
    let ct_len = ciphertext_and_tag.len() - POLY1305_TAG_BYTES;
    if (ct_len as u64) > MAX_CHACHA20_PLAINTEXT_BYTES {
        zeroize(out);
        return Err(CryptoError::BufferTooSmall);
    }
    if out.len() < ct_len {
        zeroize(out);
        return Err(CryptoError::BufferTooSmall);
    }
    let ct = &ciphertext_and_tag[..ct_len];
    let tag = &ciphertext_and_tag[ct_len..];

    let mut otk_block = chacha20_block(key, 0, nonce);
    let mut otk = [0u8; POLY1305_KEY_BYTES];
    otk.copy_from_slice(&otk_block[..POLY1305_KEY_BYTES]);
    zeroize(&mut otk_block);

    let expected_res = compute_aead_tag(&otk, aad_prefix, aad_body, ct);
    zeroize(&mut otk);
    let mut expected = match expected_res {
        Ok(t) => t,
        Err(err) => {
            zeroize(out);
            return Err(err);
        }
    };

    let tag_ok = ct_eq_bytes(&expected, tag);
    zeroize(&mut expected);
    if !tag_ok {
        zeroize(out);
        return Err(CryptoError::VerificationFailed);
    }
    out[..ct_len].copy_from_slice(ct);
    if let Err(err) = chacha20_xor(key, 1, nonce, &mut out[..ct_len]) {
        zeroize(out);
        return Err(err);
    }
    Ok(ct_len)
}

/// Seals `plaintext` with RFC 8439 `ChaCha20-Poly1305` (`out = ct || tag`).
pub fn chacha20_poly1305_seal(
    key: &[u8; CHACHA20_KEY_BYTES],
    nonce: &[u8; CHACHA20_NONCE_BYTES],
    aad: &[u8],
    plaintext: &[u8],
    out: &mut [u8],
) -> Result<usize, CryptoError> {
    chacha20_poly1305_seal_parts(key, nonce, b"", aad, plaintext, out)
}

/// Verifies tag in constant time and decrypts RFC 8439 `ChaCha20-Poly1305`.
pub fn chacha20_poly1305_open(
    key: &[u8; CHACHA20_KEY_BYTES],
    nonce: &[u8; CHACHA20_NONCE_BYTES],
    aad: &[u8],
    ciphertext_and_tag: &[u8],
    out: &mut [u8],
) -> Result<usize, CryptoError> {
    chacha20_poly1305_open_parts(key, nonce, b"", aad, ciphertext_and_tag, out)
}

fn derive_xchacha_subkey_and_nonce(
    key: &[u8; CHACHA20_KEY_BYTES],
    nonce: &[u8; XCHACHA20_NONCE_BYTES],
) -> ([u8; CHACHA20_KEY_BYTES], [u8; CHACHA20_NONCE_BYTES]) {
    let mut h_nonce = [0u8; HCHACHA20_NONCE_BYTES];
    h_nonce.copy_from_slice(&nonce[..16]);
    let subkey = hchacha20(key, &h_nonce);
    zeroize(&mut h_nonce);
    let mut subnonce = [0u8; CHACHA20_NONCE_BYTES];
    subnonce[4..12].copy_from_slice(&nonce[16..24]);
    (subkey, subnonce)
}

/// Seals `plaintext` with `XChaCha20-Poly1305` authenticating `aad_prefix || aad_body`.
pub fn xchacha20_poly1305_seal_parts(
    key: &[u8; CHACHA20_KEY_BYTES],
    nonce: &[u8; XCHACHA20_NONCE_BYTES],
    aad_prefix: &[u8],
    aad_body: &[u8],
    plaintext: &[u8],
    out: &mut [u8],
) -> Result<usize, CryptoError> {
    let (mut subkey, mut subnonce) = derive_xchacha_subkey_and_nonce(key, nonce);
    let res =
        chacha20_poly1305_seal_parts(&subkey, &subnonce, aad_prefix, aad_body, plaintext, out);
    zeroize(&mut subkey);
    zeroize(&mut subnonce);
    res
}

/// Verifies tag in constant time and decrypts `XChaCha20-Poly1305` with split AAD.
pub fn xchacha20_poly1305_open_parts(
    key: &[u8; CHACHA20_KEY_BYTES],
    nonce: &[u8; XCHACHA20_NONCE_BYTES],
    aad_prefix: &[u8],
    aad_body: &[u8],
    ciphertext_and_tag: &[u8],
    out: &mut [u8],
) -> Result<usize, CryptoError> {
    let (mut subkey, mut subnonce) = derive_xchacha_subkey_and_nonce(key, nonce);
    let res = chacha20_poly1305_open_parts(
        &subkey,
        &subnonce,
        aad_prefix,
        aad_body,
        ciphertext_and_tag,
        out,
    );
    zeroize(&mut subkey);
    zeroize(&mut subnonce);
    res
}

/// Seals `plaintext` with `XChaCha20-Poly1305` (`out = ct || tag`).
pub fn xchacha20_poly1305_seal(
    key: &[u8; CHACHA20_KEY_BYTES],
    nonce: &[u8; XCHACHA20_NONCE_BYTES],
    aad: &[u8],
    plaintext: &[u8],
    out: &mut [u8],
) -> Result<usize, CryptoError> {
    xchacha20_poly1305_seal_parts(key, nonce, b"", aad, plaintext, out)
}

/// Verifies tag in constant time and decrypts `XChaCha20-Poly1305`.
pub fn xchacha20_poly1305_open(
    key: &[u8; CHACHA20_KEY_BYTES],
    nonce: &[u8; XCHACHA20_NONCE_BYTES],
    aad: &[u8],
    ciphertext_and_tag: &[u8],
    out: &mut [u8],
) -> Result<usize, CryptoError> {
    xchacha20_poly1305_open_parts(key, nonce, b"", aad, ciphertext_and_tag, out)
}

#[cfg(test)]
mod aead_zeroize_tests {
    use super::*;

    #[test]
    fn zeroize_helpers_and_xchacha_split_aad_roundtrip() -> Result<(), CryptoError> {
        let mut bytes = [0xA5u8; 32];
        zeroize(&mut bytes);
        assert_eq!(bytes, [0u8; 32]);

        let mut words = [0xDEAD_BEEF_u32; 8];
        zeroize_u32s(&mut words);
        assert_eq!(words, [0u32; 8]);

        let key = [0x42u8; CHACHA20_KEY_BYTES];
        let nonce = [0x24u8; XCHACHA20_NONCE_BYTES];
        let msg = b"shulni aead zeroize test";
        let mut ct = [0u8; 64];
        let written = xchacha20_poly1305_seal_parts(&key, &nonce, b"pre:", b"body", msg, &mut ct)?;
        assert_eq!(written, msg.len() + POLY1305_TAG_BYTES);

        let mut pt = [0u8; 64];
        let opened =
            xchacha20_poly1305_open_parts(&key, &nonce, b"pre:", b"body", &ct[..written], &mut pt)?;
        assert_eq!(&pt[..opened], msg);
        assert_eq!(MAX_CHACHA20_PLAINTEXT_BYTES, (u32::MAX as u64) * 64);
        Ok(())
    }

    #[test]
    fn aead_open_wipes_full_output_buffer_on_every_error_path() -> Result<(), CryptoError> {
        let key = [0x42u8; CHACHA20_KEY_BYTES];
        let nonce12 = [0x11u8; CHACHA20_NONCE_BYTES];
        let nonce24 = [0x24u8; XCHACHA20_NONCE_BYTES];
        let msg = b"sensitive-plaintext";
        let mut ct = [0u8; 64];
        let n12 = chacha20_poly1305_seal(&key, &nonce12, b"aad", msg, &mut ct)?;

        // Short ciphertext (< tag) wipes output buffer.
        let mut out = [0xA5u8; 64];
        assert_eq!(
            chacha20_poly1305_open(&key, &nonce12, b"aad", &ct[..8], &mut out),
            Err(CryptoError::VerificationFailed)
        );
        assert!(out.iter().all(|&b| b == 0));

        // Undersized output buffer wipes output buffer.
        let mut short = [0xA5u8; 4];
        assert_eq!(
            chacha20_poly1305_open(&key, &nonce12, b"aad", &ct[..n12], &mut short),
            Err(CryptoError::BufferTooSmall)
        );
        assert!(short.iter().all(|&b| b == 0));

        // Tag mismatch wipes the entire oversized output buffer, not just ct_len prefix.
        let mut tampered = ct;
        tampered[n12 - 1] ^= 0x01;
        out.fill(0xA5);
        assert_eq!(
            chacha20_poly1305_open(&key, &nonce12, b"aad", &tampered[..n12], &mut out),
            Err(CryptoError::VerificationFailed)
        );
        assert!(out.iter().all(|&b| b == 0));

        // XChaCha20-Poly1305 wrong AAD wipes full output buffer.
        let n24 = xchacha20_poly1305_seal(&key, &nonce24, b"aad", msg, &mut ct)?;
        out.fill(0x5Au8);
        assert_eq!(
            xchacha20_poly1305_open(&key, &nonce24, b"bad", &ct[..n24], &mut out),
            Err(CryptoError::VerificationFailed)
        );
        assert!(out.iter().all(|&b| b == 0));
        Ok(())
    }

    #[test]
    fn chacha20_xor_rejects_u32_counter_wraparound() {
        let key = [0x11u8; CHACHA20_KEY_BYTES];
        let nonce = [0x22u8; CHACHA20_NONCE_BYTES];
        let mut single_block = [0u8; 64];
        assert!(chacha20_xor(&key, u32::MAX, &nonce, &mut single_block).is_ok());

        let mut two_blocks = [0u8; 65];
        assert_eq!(
            chacha20_xor(&key, u32::MAX, &nonce, &mut two_blocks),
            Err(CryptoError::BufferTooSmall)
        );
    }
}
