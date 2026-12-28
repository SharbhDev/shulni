//! Pure `#![no_std]`, zero-alloc FIPS 180-4 SHA-512, RFC 2104 HMAC-SHA256,
//! RFC 5869 HKDF-SHA256, and `ADR-0010` composite `M'` pre-hash framing.

use crate::crypto::{COMPSIG_RAND_BYTES, CryptoError, encode_compsig_m_prime};
use crate::entropy::{Sha256, sha256_digest};

/// SHA-256 block size in bytes.
const SHA256_BLOCK_BYTES: usize = 64;

/// SHA-512 block size in bytes.
pub const SHA512_BLOCK_BYTES: usize = 128;

/// SHA-512 digest length in bytes.
pub const SHA512_DIGEST_BYTES: usize = 64;

/// Maximum RFC 5869 HKDF-SHA256 output length (`255 * 32`).
pub const HKDF_SHA256_MAX_OUTPUT_BYTES: usize = 255 * 32;

const SHA512_INIT: [u64; 8] = [
    0x6a09_e667_f3bc_c908,
    0xbb67_ae85_84ca_a73b,
    0x3c6e_f372_fe94_f82b,
    0xa54f_f53a_5f1d_36f1,
    0x510e_527f_ade6_82d1,
    0x9b05_688c_2b3e_6c1f,
    0x1f83_d9ab_fb41_bd6b,
    0x5be0_cd19_137e_2179,
];

const SHA512_K: [u64; 80] = [
    0x428a_2f98_d728_ae22,
    0x7137_4491_23ef_65cd,
    0xb5c0_fbcf_ec4d_3b2f,
    0xe9b5_dba5_8189_dbbc,
    0x3956_c25b_f348_b538,
    0x59f1_11f1_b605_d019,
    0x923f_82a4_af19_4f9b,
    0xab1c_5ed5_da6d_8118,
    0xd807_aa98_a303_0242,
    0x1283_5b01_4570_6fbe,
    0x2431_85be_4ee4_b28c,
    0x550c_7dc3_d5ff_b4e2,
    0x72be_5d74_f27b_896f,
    0x80de_b1fe_3b16_96b1,
    0x9bdc_06a7_25c7_1235,
    0xc19b_f174_cf69_2694,
    0xe49b_69c1_9ef1_4ad2,
    0xefbe_4786_384f_25e3,
    0x0fc1_9dc6_8b8c_d5b5,
    0x240c_a1cc_77ac_9c65,
    0x2de9_2c6f_592b_0275,
    0x4a74_84aa_6ea6_e483,
    0x5cb0_a9dc_bd41_fbd4,
    0x76f9_88da_8311_53b5,
    0x983e_5152_ee66_dfab,
    0xa831_c66d_2db4_3210,
    0xb003_27c8_98fb_213f,
    0xbf59_7fc7_beef_0ee4,
    0xc6e0_0bf3_3da8_8fc2,
    0xd5a7_9147_930a_a725,
    0x06ca_6351_e003_826f,
    0x1429_2967_0a0e_6e70,
    0x27b7_0a85_46d2_2ffc,
    0x2e1b_2138_5c26_c926,
    0x4d2c_6dfc_5ac4_2aed,
    0x5338_0d13_9d95_b3df,
    0x650a_7354_8baf_63de,
    0x766a_0abb_3c77_b2a8,
    0x81c2_c92e_47ed_aee6,
    0x9272_2c85_1482_353b,
    0xa2bf_e8a1_4cf1_0364,
    0xa81a_664b_bc42_3001,
    0xc24b_8b70_d0f8_9791,
    0xc76c_51a3_0654_be30,
    0xd192_e819_d6ef_5218,
    0xd699_0624_5565_a910,
    0xf40e_3585_5771_202a,
    0x106a_a070_32bb_d1b8,
    0x19a4_c116_b8d2_d0c8,
    0x1e37_6c08_5141_ab53,
    0x2748_774c_df8e_eb99,
    0x34b0_bcb5_e19b_48a8,
    0x391c_0cb3_c5c9_5a63,
    0x4ed8_aa4a_e341_8acb,
    0x5b9c_ca4f_7763_e373,
    0x682e_6ff3_d6b2_b8a3,
    0x748f_82ee_5def_b2fc,
    0x78a5_636f_4317_2f60,
    0x84c8_7814_a1f0_ab72,
    0x8cc7_0208_1a64_39ec,
    0x90be_fffa_2363_1e28,
    0xa450_6ceb_de82_bde9,
    0xbef9_a3f7_b2c6_7915,
    0xc671_78f2_e372_532b,
    0xca27_3ece_ea26_619c,
    0xd186_b8c7_21c0_c207,
    0xeada_7dd6_cde0_eb1e,
    0xf57d_4f7f_ee6e_d178,
    0x06f0_67aa_7217_6fba,
    0x0a63_7dc5_a2c8_98a6,
    0x113f_9804_bef9_0dae,
    0x1b71_0b35_131c_471b,
    0x28db_77f5_2304_7d84,
    0x32ca_ab7b_40c7_2493,
    0x3c9e_be0a_15c9_bebc,
    0x431d_67c4_9c10_0d4c,
    0x4cc5_d4be_cb3e_42b6,
    0x597f_299c_fc65_7e2a,
    0x5fcb_6fab_3ad6_faec,
    0x6c44_198c_4a47_5817,
];

/// Incremental FIPS 180-4 SHA-512 digest state.
pub struct Sha512 {
    h: [u64; 8],
    buf: [u8; SHA512_BLOCK_BYTES],
    buf_len: usize,
    total_bits: u128,
}

impl Default for Sha512 {
    fn default() -> Self {
        Self::new()
    }
}

impl Sha512 {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            h: SHA512_INIT,
            buf: [0u8; SHA512_BLOCK_BYTES],
            buf_len: 0,
            total_bits: 0,
        }
    }

    pub fn update(&mut self, data: &[u8]) {
        self.total_bits = self.total_bits.wrapping_add((data.len() as u128) * 8);
        let mut idx = 0usize;
        while idx < data.len() {
            let take = (SHA512_BLOCK_BYTES - self.buf_len).min(data.len() - idx);
            self.buf[self.buf_len..self.buf_len + take].copy_from_slice(&data[idx..idx + take]);
            self.buf_len += take;
            idx += take;
            if self.buf_len == SHA512_BLOCK_BYTES {
                compress_sha512(&mut self.h, &self.buf);
                self.buf_len = 0;
            }
        }
    }

    #[must_use]
    pub fn finalize(mut self) -> [u8; SHA512_DIGEST_BYTES] {
        self.buf[self.buf_len] = 0x80;
        self.buf_len += 1;
        if self.buf_len > 112 {
            self.buf[self.buf_len..].fill(0);
            compress_sha512(&mut self.h, &self.buf);
            self.buf_len = 0;
        }
        self.buf[self.buf_len..112].fill(0);
        self.buf[112..128].copy_from_slice(&self.total_bits.to_be_bytes());
        compress_sha512(&mut self.h, &self.buf);

        let mut out = [0u8; SHA512_DIGEST_BYTES];
        for (i, word) in self.h.iter().enumerate() {
            out[i * 8..i * 8 + 8].copy_from_slice(&word.to_be_bytes());
        }
        out
    }
}

fn compress_sha512(h: &mut [u64; 8], block: &[u8; SHA512_BLOCK_BYTES]) {
    let mut w = [0u64; 80];
    for (i, slot) in w.iter_mut().take(16).enumerate() {
        let base = i * 8;
        *slot = u64::from_be_bytes([
            block[base],
            block[base + 1],
            block[base + 2],
            block[base + 3],
            block[base + 4],
            block[base + 5],
            block[base + 6],
            block[base + 7],
        ]);
    }
    for i in 16..80 {
        let s0 = w[i - 15].rotate_right(1) ^ w[i - 15].rotate_right(8) ^ (w[i - 15] >> 7);
        let s1 = w[i - 2].rotate_right(19) ^ w[i - 2].rotate_right(61) ^ (w[i - 2] >> 6);
        w[i] = w[i - 16]
            .wrapping_add(s0)
            .wrapping_add(w[i - 7])
            .wrapping_add(s1);
    }

    let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = *h;
    for i in 0..80 {
        let s1 = e.rotate_right(14) ^ e.rotate_right(18) ^ e.rotate_right(41);
        let ch = (e & f) ^ ((!e) & g);
        let temp1 = hh
            .wrapping_add(s1)
            .wrapping_add(ch)
            .wrapping_add(SHA512_K[i])
            .wrapping_add(w[i]);
        let s0 = a.rotate_right(28) ^ a.rotate_right(34) ^ a.rotate_right(39);
        let maj = (a & b) ^ (a & c) ^ (b & c);
        let temp2 = s0.wrapping_add(maj);

        hh = g;
        g = f;
        f = e;
        e = d.wrapping_add(temp1);
        d = c;
        c = b;
        b = a;
        a = temp1.wrapping_add(temp2);
    }

    h[0] = h[0].wrapping_add(a);
    h[1] = h[1].wrapping_add(b);
    h[2] = h[2].wrapping_add(c);
    h[3] = h[3].wrapping_add(d);
    h[4] = h[4].wrapping_add(e);
    h[5] = h[5].wrapping_add(f);
    h[6] = h[6].wrapping_add(g);
    h[7] = h[7].wrapping_add(hh);
    crate::wipe::zeroize_u64s(&mut w);
}

/// Computes a FIPS 180-4 SHA-512 digest without heap allocation.
#[must_use]
pub fn sha512_digest(data: &[u8]) -> [u8; SHA512_DIGEST_BYTES] {
    let mut hasher = Sha512::new();
    hasher.update(data);
    hasher.finalize()
}

/// Pre-hashes `r || msg` with SHA-512 and encodes `ADR-0010` composite `M'` framing.
pub fn compsig_prehash_m_prime(
    msg: &[u8],
    ctx: &[u8],
    r: &[u8; COMPSIG_RAND_BYTES],
    out: &mut [u8],
) -> Result<usize, CryptoError> {
    let mut hasher = Sha512::new();
    hasher.update(r);
    hasher.update(msg);
    let mut ph = hasher.finalize();
    let res = encode_compsig_m_prime(ctx, r, &ph, out);
    crate::wipe::zeroize_bytes(&mut ph);
    res
}

fn prepare_hmac_key(key: &[u8]) -> ([u8; SHA256_BLOCK_BYTES], [u8; SHA256_BLOCK_BYTES]) {
    let mut k_pad = [0u8; SHA256_BLOCK_BYTES];
    if key.len() > SHA256_BLOCK_BYTES {
        let mut hashed = sha256_digest(key);
        k_pad[..32].copy_from_slice(&hashed);
        crate::wipe::zeroize_bytes(&mut hashed);
    } else {
        k_pad[..key.len()].copy_from_slice(key);
    }
    let mut ipad = [0x36u8; SHA256_BLOCK_BYTES];
    let mut opad = [0x5cu8; SHA256_BLOCK_BYTES];
    for i in 0..SHA256_BLOCK_BYTES {
        ipad[i] ^= k_pad[i];
        opad[i] ^= k_pad[i];
    }
    crate::wipe::zeroize_bytes(&mut k_pad);
    (ipad, opad)
}

/// Computes RFC 2104 HMAC-SHA256 without heap allocation.
#[must_use]
pub fn hmac_sha256(key: &[u8], data: &[u8]) -> [u8; 32] {
    let (mut ipad, mut opad) = prepare_hmac_key(key);
    let mut inner = Sha256::new();
    inner.update(&ipad);
    inner.update(data);
    let mut inner_digest = inner.finalize();

    let mut outer = Sha256::new();
    outer.update(&opad);
    outer.update(&inner_digest);
    let out = outer.finalize();
    crate::wipe::zeroize_bytes(&mut ipad);
    crate::wipe::zeroize_bytes(&mut opad);
    crate::wipe::zeroize_bytes(&mut inner_digest);
    out
}

/// Computes RFC 5869 HKDF-SHA256 Extract (`salt` defaults to 32 zero bytes when empty).
#[must_use]
pub fn hkdf_sha256_extract(salt: &[u8], ikm: &[u8]) -> [u8; 32] {
    if salt.is_empty() {
        hmac_sha256(&[0u8; 32], ikm)
    } else {
        hmac_sha256(salt, ikm)
    }
}

/// Computes RFC 5869 HKDF-SHA256 Expand into `out` (capped at `255 * 32` bytes).
pub fn hkdf_sha256_expand(prk: &[u8; 32], info: &[u8], out: &mut [u8]) -> Result<(), CryptoError> {
    if out.len() > HKDF_SHA256_MAX_OUTPUT_BYTES {
        return Err(CryptoError::BufferTooSmall);
    }
    let (mut ipad, mut opad) = prepare_hmac_key(prk);
    let mut prev = [0u8; 32];
    let mut prev_len = 0usize;
    let mut pos = 0usize;
    let mut counter: u8 = 1;

    while pos < out.len() {
        let mut inner = Sha256::new();
        inner.update(&ipad);
        if prev_len > 0 {
            inner.update(&prev[..prev_len]);
        }
        inner.update(info);
        inner.update(&[counter]);
        let mut inner_digest = inner.finalize();

        let mut outer = Sha256::new();
        outer.update(&opad);
        outer.update(&inner_digest);
        let mut block = outer.finalize();
        crate::wipe::zeroize_bytes(&mut inner_digest);

        let take = (out.len() - pos).min(32);
        out[pos..pos + take].copy_from_slice(&block[..take]);
        pos += take;
        prev = block;
        crate::wipe::zeroize_bytes(&mut block);
        prev_len = 32;
        counter = counter.wrapping_add(1);
    }
    crate::wipe::zeroize_bytes(&mut ipad);
    crate::wipe::zeroize_bytes(&mut opad);
    crate::wipe::zeroize_bytes(&mut prev);
    Ok(())
}

impl Sha512 {
    fn wipe(&mut self) {
        crate::wipe::zeroize_u64s(&mut self.h);
        crate::wipe::zeroize_bytes(&mut self.buf);
        self.buf_len = 0;
        self.total_bits = 0;
    }
}

impl Drop for Sha512 {
    fn drop(&mut self) {
        self.wipe();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha512_drop_clears_state_and_buffer() {
        let mut h = Sha512::new();
        h.update(b"sensitive-sha512-material");
        assert!(h.buf.iter().any(|&b| b != 0));
        h.wipe();
        assert!(h.h.iter().all(|&w| w == 0));
        assert!(h.buf.iter().all(|&b| b == 0));
        assert_eq!(h.buf_len, 0);
        assert_eq!(h.total_bits, 0);
    }
}
