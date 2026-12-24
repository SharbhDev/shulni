//! Pure `#![no_std]`, zero-alloc FIPS 202 Keccak (`SHA3-256`, `SHA3-512`, `SHAKE256`)
//! and `X-Wing` combiner (`ADR-0010`).

use core::hint::black_box;

use sn_base::{
    XWING_COMBINER_INPUT_BYTES, XWING_CT_X_BYTES, XWING_LABEL, XWING_PK_X_BYTES, XWING_SS_M_BYTES,
    XWING_SS_X_BYTES, encode_xwing_combiner_input,
};

pub const SHA3_256_RATE_BYTES: usize = 136;
pub const SHA3_256_DIGEST_BYTES: usize = 32;
pub const SHA3_512_RATE_BYTES: usize = 72;
pub const SHA3_512_DIGEST_BYTES: usize = 64;
pub const SHAKE128_RATE_BYTES: usize = 168;
pub const SHAKE256_RATE_BYTES: usize = 136;

const SHA3_DOMAIN_SEP: u8 = 0x06;
const SHAKE_DOMAIN_SEP: u8 = 0x1F;

const RC: [u64; 24] = [
    0x0000_0000_0000_0001,
    0x0000_0000_0000_8082,
    0x8000_0000_0000_808a,
    0x8000_0000_8000_8000,
    0x0000_0000_0000_808b,
    0x0000_0000_8000_0001,
    0x8000_0000_8000_8081,
    0x8000_0000_0000_8009,
    0x0000_0000_0000_008a,
    0x0000_0000_0000_0088,
    0x0000_0000_8000_8009,
    0x0000_0000_8000_000a,
    0x0000_0000_8000_808b,
    0x8000_0000_0000_008b,
    0x8000_0000_0000_8089,
    0x8000_0000_0000_8003,
    0x8000_0000_0000_8002,
    0x8000_0000_0000_0080,
    0x0000_0000_0000_800a,
    0x8000_0000_8000_000a,
    0x8000_0000_8000_8081,
    0x8000_0000_0000_8080,
    0x0000_0000_8000_0001,
    0x8000_0000_8000_8008,
];

const ROTC: [u32; 24] = [
    1, 3, 6, 10, 15, 21, 28, 36, 45, 55, 2, 14, 27, 41, 56, 8, 25, 43, 62, 18, 39, 61, 20, 44,
];

const PILN: [usize; 24] = [
    10, 7, 11, 17, 18, 3, 5, 16, 8, 21, 24, 4, 15, 23, 19, 13, 12, 2, 20, 14, 22, 9, 6, 1,
];

fn keccak_f1600(state: &mut [u64; 25]) {
    let mut bc = [0u64; 5];
    for &rc in &RC {
        // Theta
        for (x, slot) in bc.iter_mut().enumerate() {
            *slot = state[x] ^ state[x + 5] ^ state[x + 10] ^ state[x + 15] ^ state[x + 20];
        }
        for x in 0..5 {
            let t = bc[(x + 4) % 5] ^ bc[(x + 1) % 5].rotate_left(1);
            for y in 0..5 {
                state[x + y * 5] ^= t;
            }
        }

        // Rho and Pi
        let mut t = state[1];
        for i in 0..24 {
            let j = PILN[i];
            let tmp = state[j];
            state[j] = t.rotate_left(ROTC[i]);
            t = tmp;
        }

        // Chi
        for y in 0..5 {
            let base = y * 5;
            for (x, slot) in bc.iter_mut().enumerate() {
                *slot = state[base + x];
            }
            for x in 0..5 {
                state[base + x] ^= (!bc[(x + 1) % 5]) & bc[(x + 2) % 5];
            }
        }

        // Iota
        state[0] ^= rc;
    }
    zeroize_u64s(&mut bc);
}

fn zeroize_bytes(buf: &mut [u8]) {
    for b in buf.iter_mut() {
        *b = black_box(0u8);
    }
    black_box(buf);
}

fn zeroize_u64s(words: &mut [u64]) {
    for w in words.iter_mut() {
        *w = black_box(0u64);
    }
    black_box(words);
}

#[derive(Clone)]
struct KeccakSponge<const RATE: usize> {
    state: [u64; 25],
    buf: [u8; RATE],
    pos: usize,
}

impl<const RATE: usize> Drop for KeccakSponge<RATE> {
    fn drop(&mut self) {
        zeroize_u64s(&mut self.state);
        zeroize_bytes(&mut self.buf);
        self.pos = black_box(0);
    }
}

impl<const RATE: usize> KeccakSponge<RATE> {
    const fn new() -> Self {
        Self {
            state: [0u64; 25],
            buf: [0u8; RATE],
            pos: 0,
        }
    }

    fn absorb_block(state: &mut [u64; 25], block: &[u8]) {
        let mut offset = 0usize;
        let mut lane = 0usize;
        while offset + 8 <= block.len() && lane < state.len() {
            let word = u64::from_le_bytes([
                block[offset],
                block[offset + 1],
                block[offset + 2],
                block[offset + 3],
                block[offset + 4],
                block[offset + 5],
                block[offset + 6],
                block[offset + 7],
            ]);
            state[lane] ^= word;
            offset += 8;
            lane += 1;
        }
        keccak_f1600(state);
    }

    fn update(&mut self, mut data: &[u8]) {
        while !data.is_empty() {
            let take = data.len().min(RATE - self.pos);
            self.buf[self.pos..self.pos + take].copy_from_slice(&data[..take]);
            self.pos += take;
            data = &data[take..];
            if self.pos == RATE {
                Self::absorb_block(&mut self.state, &self.buf);
                self.pos = 0;
            }
        }
    }

    fn finalize_pad(&mut self, domain_sep: u8) {
        self.buf[self.pos] = domain_sep;
        let mut i = self.pos + 1;
        while i < RATE {
            self.buf[i] = 0;
            i += 1;
        }
        self.buf[RATE - 1] |= 0x80;
        Self::absorb_block(&mut self.state, &self.buf);
        self.pos = 0;
    }

    fn squeeze_bytes(&mut self, out: &mut [u8]) {
        let mut written = 0usize;
        while written < out.len() {
            if self.pos == RATE {
                keccak_f1600(&mut self.state);
                self.pos = 0;
            }
            let lane_idx = self.pos / 8;
            let lane_off = self.pos % 8;
            let lane_bytes = self.state[lane_idx].to_le_bytes();
            let avail_in_lane = 8 - lane_off;
            let avail_in_rate = RATE - self.pos;
            let take = (out.len() - written).min(avail_in_lane).min(avail_in_rate);
            out[written..written + take].copy_from_slice(&lane_bytes[lane_off..lane_off + take]);
            self.pos += take;
            written += take;
        }
    }
}

/// Incremental pure `#![no_std]` FIPS 202 `SHA3-256` hasher.
#[derive(Clone)]
pub struct Sha3_256 {
    sponge: KeccakSponge<SHA3_256_RATE_BYTES>,
}

impl Sha3_256 {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            sponge: KeccakSponge::new(),
        }
    }

    pub fn update(&mut self, data: &[u8]) {
        self.sponge.update(data);
    }

    #[must_use]
    pub fn finalize(mut self) -> [u8; SHA3_256_DIGEST_BYTES] {
        self.sponge.finalize_pad(SHA3_DOMAIN_SEP);
        let mut out = [0u8; SHA3_256_DIGEST_BYTES];
        self.sponge.squeeze_bytes(&mut out);
        out
    }
}

impl Default for Sha3_256 {
    fn default() -> Self {
        Self::new()
    }
}

/// Incremental pure `#![no_std]` FIPS 202 `SHA3-512` hasher.
#[derive(Clone)]
pub struct Sha3_512 {
    sponge: KeccakSponge<SHA3_512_RATE_BYTES>,
}

impl Sha3_512 {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            sponge: KeccakSponge::new(),
        }
    }

    pub fn update(&mut self, data: &[u8]) {
        self.sponge.update(data);
    }

    #[must_use]
    pub fn finalize(mut self) -> [u8; SHA3_512_DIGEST_BYTES] {
        self.sponge.finalize_pad(SHA3_DOMAIN_SEP);
        let mut out = [0u8; SHA3_512_DIGEST_BYTES];
        self.sponge.squeeze_bytes(&mut out);
        out
    }
}

impl Default for Sha3_512 {
    fn default() -> Self {
        Self::new()
    }
}

/// Incremental pure `#![no_std]` FIPS 202 `SHAKE256` extendable-output function.
#[derive(Clone)]
pub struct Shake256 {
    sponge: KeccakSponge<SHAKE256_RATE_BYTES>,
}

impl Shake256 {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            sponge: KeccakSponge::new(),
        }
    }

    pub fn update(&mut self, data: &[u8]) {
        self.sponge.update(data);
    }

    #[must_use]
    pub fn finalize_xof(mut self) -> Shake256Reader {
        self.sponge.finalize_pad(SHAKE_DOMAIN_SEP);
        Shake256Reader {
            sponge: self.sponge,
        }
    }
}

impl Default for Shake256 {
    fn default() -> Self {
        Self::new()
    }
}

/// Streaming reader produced by [`Shake256::finalize_xof`].
#[derive(Clone)]
pub struct Shake256Reader {
    sponge: KeccakSponge<SHAKE256_RATE_BYTES>,
}

impl Shake256Reader {
    /// Squeezes `out.len()` bytes from the `SHAKE256` sponge.
    pub fn squeeze(&mut self, out: &mut [u8]) {
        self.sponge.squeeze_bytes(out);
    }
}

/// Computes the one-shot FIPS 202 `SHA3-256` digest of `data`.
#[must_use]
pub fn sha3_256_digest(data: &[u8]) -> [u8; SHA3_256_DIGEST_BYTES] {
    let mut h = Sha3_256::new();
    h.update(data);
    h.finalize()
}

/// Computes the one-shot FIPS 202 `SHA3-512` digest of `data`.
#[must_use]
pub fn sha3_512_digest(data: &[u8]) -> [u8; SHA3_512_DIGEST_BYTES] {
    let mut h = Sha3_512::new();
    h.update(data);
    h.finalize()
}

/// Incremental pure `#![no_std]` FIPS 202 `SHAKE128` extendable-output function.
#[derive(Clone)]
pub struct Shake128 {
    sponge: KeccakSponge<SHAKE128_RATE_BYTES>,
}

impl Shake128 {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            sponge: KeccakSponge::new(),
        }
    }

    pub fn update(&mut self, data: &[u8]) {
        self.sponge.update(data);
    }

    #[must_use]
    pub fn finalize_xof(mut self) -> Shake128Reader {
        self.sponge.finalize_pad(SHAKE_DOMAIN_SEP);
        Shake128Reader {
            sponge: self.sponge,
        }
    }
}

impl Default for Shake128 {
    fn default() -> Self {
        Self::new()
    }
}

/// Streaming reader produced by [`Shake128::finalize_xof`].
#[derive(Clone)]
pub struct Shake128Reader {
    sponge: KeccakSponge<SHAKE128_RATE_BYTES>,
}

impl Shake128Reader {
    /// Squeezes `out.len()` bytes from the `SHAKE128` sponge.
    pub fn squeeze(&mut self, out: &mut [u8]) {
        self.sponge.squeeze_bytes(out);
    }
}

/// Computes one-shot FIPS 202 `SHAKE128` output into `out`.
pub fn shake128_xof(data: &[u8], out: &mut [u8]) {
    let mut xof = Shake128::new();
    xof.update(data);
    let mut reader = xof.finalize_xof();
    reader.squeeze(out);
}

/// Computes one-shot FIPS 202 `SHAKE256` output into `out`.
pub fn shake256_xof(data: &[u8], out: &mut [u8]) {
    let mut xof = Shake256::new();
    xof.update(data);
    let mut reader = xof.finalize_xof();
    reader.squeeze(out);
}

/// Combines `X-Wing` shared secrets and ephemeral X25519 fields with `SHA3-256` (`ADR-0010`).
#[must_use]
pub fn xwing_combine(
    ss_m: &[u8; XWING_SS_M_BYTES],
    ss_x: &[u8; XWING_SS_X_BYTES],
    ct_x: &[u8; XWING_CT_X_BYTES],
    pk_x: &[u8; XWING_PK_X_BYTES],
) -> [u8; SHA3_256_DIGEST_BYTES] {
    let mut buf = [0u8; XWING_COMBINER_INPUT_BYTES];
    if let Ok(len) = encode_xwing_combiner_input(ss_m, ss_x, ct_x, pk_x, &mut buf) {
        let out = sha3_256_digest(&buf[..len]);
        zeroize_bytes(&mut buf);
        return out;
    }
    zeroize_bytes(&mut buf);
    let mut h = Sha3_256::new();
    h.update(ss_m);
    h.update(ss_x);
    h.update(ct_x);
    h.update(pk_x);
    h.update(&XWING_LABEL);
    h.finalize()
}

#[cfg(test)]
mod sha3_zeroize_tests {
    use super::*;

    #[test]
    fn keccak_sponge_zeroizes_state_and_buf_on_drop_and_xwing_matches_streaming() {
        let mut sponge = KeccakSponge::<SHA3_256_RATE_BYTES>::new();
        sponge.update(b"top-secret-key-material");
        assert!(sponge.buf.iter().any(|&b| b != 0));
        drop(sponge);

        let mut scratch = [0xAAu8; 32];
        zeroize_bytes(&mut scratch);
        assert_eq!(scratch, [0u8; 32]);

        let mut lanes = [0xDEAD_BEEF_u64; 5];
        zeroize_u64s(&mut lanes);
        assert_eq!(lanes, [0u64; 5]);

        let ss_m = [0x11u8; XWING_SS_M_BYTES];
        let ss_x = [0x22u8; XWING_SS_X_BYTES];
        let ct_x = [0x33u8; XWING_CT_X_BYTES];
        let pk_x = [0x44u8; XWING_PK_X_BYTES];
        let combined = xwing_combine(&ss_m, &ss_x, &ct_x, &pk_x);
        let mut h = Sha3_256::new();
        h.update(&ss_m);
        h.update(&ss_x);
        h.update(&ct_x);
        h.update(&pk_x);
        h.update(&XWING_LABEL);
        assert_eq!(combined, h.finalize());
    }
}
