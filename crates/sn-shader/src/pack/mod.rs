//! Deterministic little-endian binary `SRXSPK01` shader pack builder and verifier.
//!
//! Security scope: `SRXSPK01` hashes (`pack_blake3`, `payload_blake3`) provide **integrity only**.
//! Untrusted hosts MUST verify a detached Ed25519 signature or re-run sandboxed compilation
//! before GPU submission.

mod attest;
mod codec;

use std::time::{Duration, Instant};

use crate::emit_naga::NagaEmitter;
use crate::types::{
    COMPILER_VER, CostReceipt, MAX_PAYLOAD_BYTES, ProfileTier, ShaderError, ShaderTarget,
    UniformField,
};
use crate::verify::verify_source;

pub use self::attest::{
    ATTEST_DOMAIN, decode_hex_32, decode_hex_64, encode_hex_32, encode_hex_64, sign_shader_pack,
    verify_shader_pack_signature, zeroize_bytes_safe,
};
pub use self::codec::encode_pack_summary_json;
use self::codec::{
    Cursor, decode_profile_tier, encode_profile_tier, encode_target_id, read_cost_receipt,
    read_targets, read_uniforms, size_error, validate_clean_utf8, validate_cost_receipt,
    validate_uniforms, verify_parse_err, write_cost_receipt, write_len_str,
};

/// Eight-byte magic header for the `SRXSPK01` binary shader pack container.
pub const PACK_MAGIC: &[u8; 8] = b"SRXSPK01";

/// Supported `SRXSPK01` binary schema version.
pub const PACK_SCHEMA_VER: u16 = 1;

/// Maximum accepted `SRXSPK01` binary pack size in bytes (`320 KiB`).
pub const MAX_PACK_BYTES: usize = 320 * 1024;

/// Maximum UTF-8 byte length for `compiler_ver`.
pub const MAX_COMPILER_VER_BYTES: usize = 64;

/// Maximum reflected uniform entries per shader pack.
pub const MAX_UNIFORMS: usize = 64;

/// Maximum UTF-8 byte length for a uniform field name or type label.
pub const MAX_UNIFORM_STR_BYTES: usize = 64;

/// Maximum UTF-8 byte length for a target shader-model label.
pub const MAX_TARGET_MODEL_BYTES: usize = 32;

/// Canonical backend target order stored in every `SRXSPK01` pack.
pub const CANONICAL_TARGETS: [ShaderTarget; 4] = [
    ShaderTarget::Wgsl,
    ShaderTarget::Msl,
    ShaderTarget::HlslSm5,
    ShaderTarget::Spirv,
];

pub(crate) const DIGEST_LEN: usize = 32;

pub(crate) fn is_all_zero_bytes(bytes: &[u8]) -> bool {
    bytes.iter().all(|&b| b == 0)
}

const MIN_PACK_HEADER_BYTES: usize = 8 + 2 + 1 + 1;
const MIN_PACK_BYTES: usize = MIN_PACK_HEADER_BYTES + DIGEST_LEN;

/// Verified single-target payload extracted from an `SRXSPK01` pack.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerifiedTargetPayload {
    /// Backend shader target.
    pub target: ShaderTarget,
    /// Canonical shader-model label (for example `wgsl-1.0`).
    pub target_model: String,
    /// Raw BLAKE3 digest of `payload`.
    pub payload_blake3: [u8; DIGEST_LEN],
    /// Verified backend payload bytes.
    pub payload: Vec<u8>,
}

/// Verified multi-target `SRXSPK01` shader pack metadata and payloads.
///
/// Note: hashes verify integrity only, not origin authenticity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerifiedShaderPack {
    /// Binary container schema version (`1`).
    pub schema_ver: u16,
    /// Compiler version string embedded at build time.
    pub compiler_ver: String,
    /// Verified profile tier.
    pub profile_tier: ProfileTier,
    /// Requires downstream backends to disable fast-math NaN/Inf assumptions.
    pub no_fast_math: bool,
    /// Raw BLAKE3 digest of the WGSL input UTF-8 bytes.
    pub source_blake3: [u8; DIGEST_LEN],
    /// Verified static cost metrics.
    pub cost_receipt: CostReceipt,
    /// Reflected uniform buffer fields.
    pub uniforms: Vec<UniformField>,
    /// Verified backend payloads in canonical order `[Wgsl, Msl, HlslSm5, Spirv]`.
    pub targets: [VerifiedTargetPayload; 4],
    /// Raw BLAKE3 digest over all bytes before the trailing checksum.
    pub pack_blake3: [u8; DIGEST_LEN],
}

/// Verifies WGSL source once, emits all four targets, and serializes a deterministic `SRXSPK01` pack.
pub fn build_shader_pack(
    source: &str,
    profile: ProfileTier,
    timeout_ms: u32,
) -> Result<Vec<u8>, ShaderError> {
    build_shader_pack_with_label("<stdin>", source, profile, timeout_ms)
}

/// Same as [`build_shader_pack`], with a caller-supplied diagnostic file label.
pub fn build_shader_pack_with_label(
    file: &str,
    source: &str,
    profile: ProfileTier,
    timeout_ms: u32,
) -> Result<Vec<u8>, ShaderError> {
    if timeout_ms == 0 {
        return Err(ShaderError::timeout(file, timeout_ms));
    }
    let deadline = Instant::now()
        .checked_add(Duration::from_millis(u64::from(timeout_ms)))
        .ok_or_else(|| ShaderError::timeout(file, timeout_ms))?;
    let verified = verify_source(file, source, profile, timeout_ms)?;

    validate_cost_receipt(file, profile, &verified.cost_receipt)?;
    validate_clean_utf8(file, COMPILER_VER, MAX_COMPILER_VER_BYTES, "compiler_ver")?;
    validate_uniforms(file, &verified.uniforms, &verified.cost_receipt)?;

    let emitter = NagaEmitter;
    let mut payloads: Vec<(ShaderTarget, Vec<u8>)> = Vec::with_capacity(CANONICAL_TARGETS.len());
    for target in CANONICAL_TARGETS {
        let bytes = emitter.emit_with_deadline(
            &verified.module,
            &verified.info,
            target,
            file,
            Some(deadline),
            timeout_ms,
        )?;
        if bytes.len() > MAX_PAYLOAD_BYTES {
            return Err(size_error(
                file,
                MAX_PAYLOAD_BYTES,
                bytes.len(),
                "emitted payload exceeds byte cap",
            ));
        }
        payloads.push((target, bytes));
    }

    let source_blake3 = *blake3::hash(source.as_bytes()).as_bytes();
    serialize_pack(
        file,
        profile,
        &source_blake3,
        &verified.cost_receipt,
        &verified.uniforms,
        &payloads,
    )
}

/// Parses and validates an untrusted `SRXSPK01` binary shader pack.
///
/// Security scope: validates structure, budgets, and BLAKE3 integrity only.
/// Verify a detached Ed25519 signature or recompile in a sandbox before GPU submission.
pub fn verify_shader_pack(bytes: &[u8]) -> Result<VerifiedShaderPack, ShaderError> {
    const LABEL: &str = "<pack>";
    if bytes.len() > MAX_PACK_BYTES {
        return Err(size_error(
            LABEL,
            MAX_PACK_BYTES,
            bytes.len(),
            "shader pack exceeds maximum byte limit",
        ));
    }
    if bytes.len() < MIN_PACK_BYTES {
        return Err(verify_parse_err(LABEL, "shader pack is truncated"));
    }

    let mut header = Cursor::new(bytes, LABEL);
    let magic = header.read_array::<8>("magic")?;
    if &magic != PACK_MAGIC {
        return Err(verify_parse_err(LABEL, "invalid shader pack magic"));
    }
    let schema_ver = header.read_u16_le("schema_ver")?;
    if schema_ver != PACK_SCHEMA_VER {
        return Err(verify_parse_err(
            LABEL,
            format!("unsupported schema_ver {schema_ver}"),
        ));
    }
    let profile_tier = decode_profile_tier(LABEL, header.read_u8("profile_tier")?)?;
    let no_fast_math = header.read_u8("no_fast_math")?;
    if no_fast_math != 1 {
        return Err(verify_parse_err(LABEL, "no_fast_math must equal 1"));
    }

    let body_len = bytes
        .len()
        .checked_sub(DIGEST_LEN)
        .ok_or_else(|| verify_parse_err(LABEL, "shader pack is truncated"))?;
    let body = bytes
        .get(..body_len)
        .ok_or_else(|| verify_parse_err(LABEL, "shader pack body slice out of bounds"))?;
    let trailer_slice = bytes
        .get(body_len..)
        .ok_or_else(|| verify_parse_err(LABEL, "shader pack checksum slice out of bounds"))?;
    let pack_blake3: [u8; DIGEST_LEN] = trailer_slice
        .try_into()
        .map_err(|_| verify_parse_err(LABEL, "invalid pack_blake3 length"))?;
    if is_all_zero_bytes(&pack_blake3) {
        return Err(verify_parse_err(LABEL, "pack_blake3 must not be all-zero"));
    }

    if blake3::hash(body) != blake3::Hash::from_bytes(pack_blake3) {
        return Err(verify_parse_err(LABEL, "pack_blake3 checksum mismatch"));
    }

    let mut cursor = Cursor::new(body, LABEL);
    let _ = cursor.read_array::<MIN_PACK_HEADER_BYTES>("header")?;

    let compiler_ver = cursor.read_string(MAX_COMPILER_VER_BYTES, "compiler_ver")?;
    let source_blake3 = cursor.read_array::<DIGEST_LEN>("source_blake3")?;
    if is_all_zero_bytes(&source_blake3) {
        return Err(verify_parse_err(
            LABEL,
            "source_blake3 must not be all-zero",
        ));
    }
    let cost_receipt = read_cost_receipt(&mut cursor, profile_tier)?;
    let uniforms = read_uniforms(&mut cursor, &cost_receipt)?;
    let targets = read_targets(&mut cursor)?;

    if !cursor.is_empty() {
        return Err(verify_parse_err(
            LABEL,
            format!("shader pack has {} trailing bytes", cursor.remaining()),
        ));
    }

    Ok(VerifiedShaderPack {
        schema_ver,
        compiler_ver,
        profile_tier,
        no_fast_math: true,
        source_blake3,
        cost_receipt,
        uniforms,
        targets,
        pack_blake3,
    })
}

fn serialize_pack(
    file: &str,
    profile: ProfileTier,
    source_blake3: &[u8; DIGEST_LEN],
    cost: &CostReceipt,
    uniforms: &[UniformField],
    payloads: &[(ShaderTarget, Vec<u8>)],
) -> Result<Vec<u8>, ShaderError> {
    if payloads.len() != CANONICAL_TARGETS.len() {
        return Err(ShaderError::emit(
            file,
            "expected exactly 4 target payloads",
        ));
    }

    let mut out = Vec::with_capacity(4096);
    out.extend_from_slice(PACK_MAGIC);
    out.extend_from_slice(&PACK_SCHEMA_VER.to_le_bytes());
    out.push(encode_profile_tier(profile));
    out.push(1);
    write_len_str(
        file,
        &mut out,
        COMPILER_VER,
        MAX_COMPILER_VER_BYTES,
        "compiler_ver",
    )?;
    out.extend_from_slice(source_blake3);
    write_cost_receipt(file, &mut out, cost)?;

    let uniform_count = u16::try_from(uniforms.len())
        .map_err(|_| verify_parse_err(file, "uniform count overflows u16"))?;
    out.extend_from_slice(&uniform_count.to_le_bytes());
    for field in uniforms {
        write_len_str(
            file,
            &mut out,
            &field.name,
            MAX_UNIFORM_STR_BYTES,
            "uniform name",
        )?;
        write_len_str(
            file,
            &mut out,
            &field.ty,
            MAX_UNIFORM_STR_BYTES,
            "uniform ty",
        )?;
        out.extend_from_slice(&field.offset_bytes.to_le_bytes());
    }

    for (expected, (target, bytes)) in CANONICAL_TARGETS.iter().zip(payloads.iter()) {
        if target != expected {
            return Err(ShaderError::emit(file, "target order is not canonical"));
        }
        let target_model = target.target_model();
        out.push(encode_target_id(*target));
        write_len_str(
            file,
            &mut out,
            target_model,
            MAX_TARGET_MODEL_BYTES,
            "target_model",
        )?;
        let digest = *blake3::hash(bytes).as_bytes();
        out.extend_from_slice(&digest);
        let payload_len = u32::try_from(bytes.len())
            .map_err(|_| verify_parse_err(file, "payload length overflows u32"))?;
        out.extend_from_slice(&payload_len.to_le_bytes());
        out.extend_from_slice(bytes);

        let projected = out
            .len()
            .checked_add(DIGEST_LEN)
            .ok_or_else(|| verify_parse_err(file, "pack byte size overflow"))?;
        if projected > MAX_PACK_BYTES {
            return Err(size_error(
                file,
                MAX_PACK_BYTES,
                projected,
                "shader pack exceeds maximum byte limit",
            ));
        }
    }

    let final_len = out
        .len()
        .checked_add(DIGEST_LEN)
        .ok_or_else(|| verify_parse_err(file, "pack byte size overflow"))?;
    if final_len > MAX_PACK_BYTES {
        return Err(size_error(
            file,
            MAX_PACK_BYTES,
            final_len,
            "shader pack exceeds maximum byte limit",
        ));
    }

    let pack_hash = *blake3::hash(&out).as_bytes();
    out.extend_from_slice(&pack_hash);
    Ok(out)
}
