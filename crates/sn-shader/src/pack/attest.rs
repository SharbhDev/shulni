//! Detached RFC 8032 Ed25519 attestation for `SRXSPK01` shader packs.

use std::fmt::Write as _;
use std::hint::black_box;
use std::sync::atomic::{Ordering, compiler_fence};

use sn_sys::ed25519::{
    ED25519_PUBLIC_KEY_BYTES, ED25519_SEED_BYTES, ED25519_SIGNATURE_BYTES, ed25519_sign,
    ed25519_verify,
};

use crate::pack::codec::verify_parse_err;
use crate::pack::{DIGEST_LEN, VerifiedShaderPack, is_all_zero_bytes, verify_shader_pack};
use crate::types::ShaderError;

/// Domain separation prefix signed ahead of `pack_blake3`.
pub const ATTEST_DOMAIN: &[u8] = b"srx-shader-pack-v1\0";

const ATTEST_MSG_LEN: usize = ATTEST_DOMAIN.len() + DIGEST_LEN;

fn build_attest_message(pack_blake3: &[u8; DIGEST_LEN]) -> [u8; ATTEST_MSG_LEN] {
    let mut msg = [0u8; ATTEST_MSG_LEN];
    msg[..ATTEST_DOMAIN.len()].copy_from_slice(ATTEST_DOMAIN);
    msg[ATTEST_DOMAIN.len()..].copy_from_slice(pack_blake3);
    msg
}

/// Verifies `pack_bytes` and signs `ATTEST_DOMAIN || pack_blake3` with Ed25519.
pub fn sign_shader_pack(
    pack_bytes: &[u8],
    seed: &[u8; ED25519_SEED_BYTES],
) -> Result<[u8; ED25519_SIGNATURE_BYTES], ShaderError> {
    if is_all_zero_bytes(seed) {
        return Err(verify_parse_err(
            "<pack>",
            "Ed25519 signing seed must not be all zeros",
        ));
    }
    let verified = verify_shader_pack(pack_bytes)?;
    let msg = build_attest_message(&verified.pack_blake3);
    Ok(ed25519_sign(seed, &msg))
}

/// Verifies `pack_bytes` integrity and its detached Ed25519 signature.
///
/// Rejects all-zero public keys, all-zero signatures, identity points, and small-order torsion keys.
pub fn verify_shader_pack_signature(
    pack_bytes: &[u8],
    pubkey: &[u8; ED25519_PUBLIC_KEY_BYTES],
    sig: &[u8; ED25519_SIGNATURE_BYTES],
) -> Result<VerifiedShaderPack, ShaderError> {
    if is_all_zero_bytes(pubkey) {
        return Err(verify_parse_err(
            "<pack>",
            "Ed25519 public key must not be all zeros",
        ));
    }
    if is_all_zero_bytes(sig) {
        return Err(verify_parse_err(
            "<pack>",
            "Ed25519 signature must not be all zeros",
        ));
    }
    let verified = verify_shader_pack(pack_bytes)?;
    let msg = build_attest_message(&verified.pack_blake3);
    ed25519_verify(pubkey, &msg, sig)
        .map_err(|_| verify_parse_err("<pack>", "Ed25519 pack signature verification failed"))?;
    Ok(verified)
}

/// Encodes 32 bytes as 64 lowercase hexadecimal characters.
#[must_use]
pub fn encode_hex_32(bytes: &[u8; 32]) -> String {
    encode_hex_slice(bytes)
}

/// Encodes 64 bytes as 128 lowercase hexadecimal characters.
#[must_use]
pub fn encode_hex_64(bytes: &[u8; 64]) -> String {
    encode_hex_slice(bytes)
}

/// Decodes exactly 64 lowercase hexadecimal characters into 32 bytes.
pub fn decode_hex_32(raw: &str) -> Result<[u8; 32], String> {
    decode_hex_fixed::<32>(raw)
}

/// Decodes exactly 128 lowercase hexadecimal characters into 64 bytes.
pub fn decode_hex_64(raw: &str) -> Result<[u8; 64], String> {
    decode_hex_fixed::<64>(raw)
}

/// Overwrites `buf` with zeros using a compiler fence to discourage elision.
#[inline(never)]
pub fn zeroize_bytes_safe(buf: &mut [u8]) {
    for byte in buf.iter_mut() {
        *byte = 0;
        let _ = black_box(&mut *byte);
    }
    compiler_fence(Ordering::SeqCst);
}

fn encode_hex_slice(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(out, "{b:02x}");
    }
    out
}

fn decode_hex_fixed<const N: usize>(raw: &str) -> Result<[u8; N], String> {
    let expected = N * 2;
    if raw.len() != expected {
        return Err(format!(
            "expected {expected} lowercase hex chars, got {}",
            raw.len()
        ));
    }
    let bytes = raw.as_bytes();
    let mut out = [0u8; N];
    for (idx, slot) in out.iter_mut().enumerate() {
        let hi = hex_nibble(bytes[idx * 2])
            .ok_or_else(|| "invalid lowercase hexadecimal character".to_owned())?;
        let lo = hex_nibble(bytes[idx * 2 + 1])
            .ok_or_else(|| "invalid lowercase hexadecimal character".to_owned())?;
        *slot = (hi << 4) | lo;
    }
    Ok(out)
}

const fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        _ => None,
    }
}
