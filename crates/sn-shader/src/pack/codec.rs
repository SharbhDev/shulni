//! Binary codec, validation helpers, cursor, and JSON summary serializer for `SRXSPK01`.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use crate::envelope::push_json_str;
use crate::pack::attest::encode_hex_32;
use crate::pack::{
    CANONICAL_TARGETS, DIGEST_LEN, MAX_TARGET_MODEL_BYTES, MAX_UNIFORM_STR_BYTES, MAX_UNIFORMS,
    VerifiedShaderPack, VerifiedTargetPayload, is_all_zero_bytes,
};
use crate::types::{
    CostReceipt, DiagnosticCode, MAX_BUILTIN_TEXTURE_SAMPLES, MAX_LOCAL_BYTES, MAX_LOOP_TRIP,
    MAX_PAYLOAD_BYTES, MAX_SOURCE_BYTES, MAX_UNIFORM_BYTES, MAX_WEIGHTED_OPS, ProfileTier,
    ShaderDiagnostic, ShaderError, ShaderTarget, UniformField, is_disallowed_unicode,
};

/// Encodes a verified `SRXSPK01` pack summary as canonical deterministic JSON.
#[must_use]
pub fn encode_pack_summary_json(pack: &VerifiedShaderPack) -> String {
    let mut out = String::with_capacity(512);
    out.push('{');
    let _ = write!(out, "\"schema_ver\":{},", pack.schema_ver);
    out.push_str("\"compiler_ver\":");
    push_json_str(&mut out, &pack.compiler_ver);
    out.push_str(",\"profile_tier\":");
    push_json_str(&mut out, pack.profile_tier.as_str());
    let _ = write!(out, ",\"no_fast_math\":{}", pack.no_fast_math);
    out.push_str(",\"source_blake3\":");
    push_json_str(&mut out, &encode_hex_32(&pack.source_blake3));
    out.push_str(",\"pack_blake3\":");
    push_json_str(&mut out, &encode_hex_32(&pack.pack_blake3));
    out.push_str(",\"cost_receipt\":{");
    let _ = write!(
        out,
        "\"source_bytes\":{},\"weighted_ir_ops\":{},\"texture_samples\":{},\"uniform_bytes\":{},\"local_bytes\":{},\"max_loop_trip\":{}",
        pack.cost_receipt.source_bytes,
        pack.cost_receipt.weighted_ir_ops,
        pack.cost_receipt.texture_samples,
        pack.cost_receipt.uniform_bytes,
        pack.cost_receipt.local_bytes,
        pack.cost_receipt.max_loop_trip
    );
    out.push_str("},\"uniforms\":[");
    for (idx, field) in pack.uniforms.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        out.push_str("{\"name\":");
        push_json_str(&mut out, &field.name);
        out.push_str(",\"ty\":");
        push_json_str(&mut out, &field.ty);
        let _ = write!(out, ",\"offset_bytes\":{}}}", field.offset_bytes);
    }
    out.push_str("],\"targets\":[");
    for (idx, target) in pack.targets.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        out.push_str("{\"target\":");
        push_json_str(&mut out, target.target.as_str());
        out.push_str(",\"target_model\":");
        push_json_str(&mut out, &target.target_model);
        out.push_str(",\"payload_blake3\":");
        push_json_str(&mut out, &encode_hex_32(&target.payload_blake3));
        let _ = write!(out, ",\"payload_len\":{}}}", target.payload.len());
    }
    out.push_str("]}");
    out
}

pub(crate) fn write_cost_receipt(
    file: &str,
    out: &mut Vec<u8>,
    cost: &CostReceipt,
) -> Result<(), ShaderError> {
    let source_bytes = u32::try_from(cost.source_bytes)
        .map_err(|_| verify_parse_err(file, "source_bytes overflows u32"))?;
    let texture_samples = u8::try_from(cost.texture_samples)
        .map_err(|_| verify_parse_err(file, "texture_samples overflows u8"))?;
    let max_loop_trip = u8::try_from(cost.max_loop_trip)
        .map_err(|_| verify_parse_err(file, "max_loop_trip overflows u8"))?;

    out.extend_from_slice(&source_bytes.to_le_bytes());
    out.extend_from_slice(&cost.weighted_ir_ops.to_le_bytes());
    out.push(texture_samples);
    out.extend_from_slice(&cost.uniform_bytes.to_le_bytes());
    out.extend_from_slice(&cost.local_bytes.to_le_bytes());
    out.push(max_loop_trip);
    Ok(())
}

pub(crate) fn read_cost_receipt(
    cursor: &mut Cursor<'_>,
    profile: ProfileTier,
) -> Result<CostReceipt, ShaderError> {
    let source_bytes = cursor.read_u32_le("cost_receipt.source_bytes")?;
    let weighted_ir_ops = cursor.read_u32_le("cost_receipt.weighted_ir_ops")?;
    let texture_samples = cursor.read_u8("cost_receipt.texture_samples")?;
    let uniform_bytes = cursor.read_u32_le("cost_receipt.uniform_bytes")?;
    let local_bytes = cursor.read_u32_le("cost_receipt.local_bytes")?;
    let max_loop_trip = cursor.read_u8("cost_receipt.max_loop_trip")?;

    let source_usize = usize::try_from(source_bytes)
        .map_err(|_| verify_parse_err(cursor.label, "source_bytes overflows usize"))?;
    let receipt = CostReceipt {
        source_bytes: source_usize,
        weighted_ir_ops,
        texture_samples: u32::from(texture_samples),
        uniform_bytes,
        local_bytes,
        max_loop_trip: u32::from(max_loop_trip),
    };
    validate_cost_receipt(cursor.label, profile, &receipt)?;
    Ok(receipt)
}

pub(crate) fn read_uniforms(
    cursor: &mut Cursor<'_>,
    cost: &CostReceipt,
) -> Result<Vec<UniformField>, ShaderError> {
    let count = usize::from(cursor.read_u16_le("uniform_count")?);
    if count > MAX_UNIFORMS {
        return Err(verify_bound_err(
            cursor.label,
            DiagnosticCode::Uniform,
            MAX_UNIFORMS as u64,
            count as u64,
            "uniform count exceeds maximum limit",
        ));
    }
    let mut uniforms = Vec::with_capacity(count);
    let mut seen_names: BTreeSet<String> = BTreeSet::new();
    for _ in 0..count {
        let name = cursor.read_string(MAX_UNIFORM_STR_BYTES, "uniform.name")?;
        if !seen_names.insert(name.clone()) {
            return Err(verify_parse_err(
                cursor.label,
                format!("duplicate uniform field name '{name}'"),
            ));
        }
        let ty = cursor.read_string(MAX_UNIFORM_STR_BYTES, "uniform.ty")?;
        let offset_bytes = cursor.read_u32_le("uniform.offset_bytes")?;
        if cost.uniform_bytes == 0 || offset_bytes >= cost.uniform_bytes {
            return Err(verify_bound_err(
                cursor.label,
                DiagnosticCode::Uniform,
                u64::from(cost.uniform_bytes),
                u64::from(offset_bytes),
                "uniform field offset exceeds uniform_bytes",
            ));
        }
        uniforms.push(UniformField {
            name,
            ty,
            offset_bytes,
        });
    }
    Ok(uniforms)
}

fn validate_spirv_header(file: &str, payload: &[u8]) -> Result<(), ShaderError> {
    const SPIRV_MAGIC_LE: [u8; 4] = [0x03, 0x02, 0x23, 0x07];
    const MIN_SPIRV_BYTES: usize = 20;
    const SPIRV_VER_MIN: u32 = 0x0001_0000;
    const SPIRV_VER_MAX: u32 = 0x0001_0300;
    const SPIRV_VER_RESERVED_MASK: u32 = 0xFF00_00FF;
    const MAX_SPIRV_ID_BOUND: u32 = 65_536;

    if payload.len() < MIN_SPIRV_BYTES
        || !payload.len().is_multiple_of(4)
        || !payload.starts_with(&SPIRV_MAGIC_LE)
    {
        return Err(verify_parse_err(
            file,
            "spirv payload has invalid header or alignment",
        ));
    }
    let version = u32::from_le_bytes(
        payload
            .get(4..8)
            .and_then(|s| s.try_into().ok())
            .ok_or_else(|| verify_parse_err(file, "truncated spirv version word"))?,
    );
    if (version & SPIRV_VER_RESERVED_MASK) != 0
        || !(SPIRV_VER_MIN..=SPIRV_VER_MAX).contains(&version)
    {
        return Err(verify_parse_err(
            file,
            "spirv payload has unsupported version word",
        ));
    }
    let bound = u32::from_le_bytes(
        payload
            .get(12..16)
            .and_then(|s| s.try_into().ok())
            .ok_or_else(|| verify_parse_err(file, "truncated spirv bound word"))?,
    );
    if bound == 0 || bound > MAX_SPIRV_ID_BOUND {
        return Err(verify_parse_err(
            file,
            "spirv payload ID bound out of range",
        ));
    }
    let schema = u32::from_le_bytes(
        payload
            .get(16..20)
            .and_then(|s| s.try_into().ok())
            .ok_or_else(|| verify_parse_err(file, "truncated spirv schema word"))?,
    );
    if schema != 0 {
        return Err(verify_parse_err(
            file,
            "spirv payload reserved schema word must be zero",
        ));
    }
    Ok(())
}

pub(crate) fn read_targets(
    cursor: &mut Cursor<'_>,
) -> Result<[VerifiedTargetPayload; 4], ShaderError> {
    let mut parsed: Vec<VerifiedTargetPayload> = Vec::with_capacity(CANONICAL_TARGETS.len());
    for expected in CANONICAL_TARGETS {
        let target_id = cursor.read_u8("target.target_id")?;
        let target = decode_target_id(cursor.label, target_id)?;
        if target != expected {
            return Err(verify_parse_err(
                cursor.label,
                format!(
                    "expected target '{}' at canonical slot, found '{}'",
                    expected.as_str(),
                    target.as_str()
                ),
            ));
        }
        let target_model = cursor.read_string(MAX_TARGET_MODEL_BYTES, "target.target_model")?;
        if target_model != expected.target_model() {
            return Err(verify_parse_err(
                cursor.label,
                format!(
                    "target_model mismatch for '{}': found '{target_model}'",
                    target.as_str()
                ),
            ));
        }
        let payload_blake3 = cursor.read_array::<DIGEST_LEN>("target.payload_blake3")?;
        if is_all_zero_bytes(&payload_blake3) {
            return Err(verify_parse_err(
                cursor.label,
                format!(
                    "payload_blake3 must not be all-zero for target '{}'",
                    target.as_str()
                ),
            ));
        }
        let payload_len = cursor.read_u32_le("target.payload_len")?;
        let payload_len_usize = usize::try_from(payload_len)
            .map_err(|_| verify_parse_err(cursor.label, "payload_len overflows usize"))?;
        if payload_len_usize > MAX_PAYLOAD_BYTES {
            return Err(size_error(
                cursor.label,
                MAX_PAYLOAD_BYTES,
                payload_len_usize,
                "target payload exceeds maximum byte limit",
            ));
        }
        let payload = cursor.read_slice(payload_len_usize, "target.payload_bytes")?;
        if payload.is_empty() {
            return Err(verify_parse_err(
                cursor.label,
                format!("empty payload for target '{}'", target.as_str()),
            ));
        }
        if target == ShaderTarget::Spirv {
            validate_spirv_header(cursor.label, payload)?;
        }
        if blake3::hash(payload) != blake3::Hash::from_bytes(payload_blake3) {
            return Err(verify_parse_err(
                cursor.label,
                format!("payload_blake3 mismatch for target '{}'", target.as_str()),
            ));
        }
        if target.is_text() && std::str::from_utf8(payload).is_err() {
            return Err(verify_parse_err(
                cursor.label,
                format!(
                    "text payload for target '{}' is not valid UTF-8",
                    target.as_str()
                ),
            ));
        }
        parsed.push(VerifiedTargetPayload {
            target,
            target_model,
            payload_blake3,
            payload: payload.to_vec(),
        });
    }

    parsed
        .try_into()
        .map_err(|_| verify_parse_err(cursor.label, "expected exactly 4 targets"))
}

pub(crate) fn validate_cost_receipt(
    file: &str,
    profile: ProfileTier,
    cost: &CostReceipt,
) -> Result<(), ShaderError> {
    if cost.source_bytes > MAX_SOURCE_BYTES {
        return Err(size_error(
            file,
            MAX_SOURCE_BYTES,
            cost.source_bytes,
            "source_bytes exceeds maximum byte limit",
        ));
    }
    if cost.weighted_ir_ops > MAX_WEIGHTED_OPS {
        return Err(verify_bound_err(
            file,
            DiagnosticCode::Cost,
            u64::from(MAX_WEIGHTED_OPS),
            u64::from(cost.weighted_ir_ops),
            "weighted_ir_ops exceeds budget",
        ));
    }
    let max_samples = match profile {
        ProfileTier::Layer0BgV1 => 0,
        ProfileTier::BuiltinPostFxV1 => MAX_BUILTIN_TEXTURE_SAMPLES,
    };
    if cost.texture_samples > max_samples {
        return Err(verify_bound_err(
            file,
            DiagnosticCode::Resource,
            u64::from(max_samples),
            u64::from(cost.texture_samples),
            "texture_samples exceeds profile limit",
        ));
    }
    if cost.uniform_bytes > MAX_UNIFORM_BYTES {
        return Err(verify_bound_err(
            file,
            DiagnosticCode::Uniform,
            u64::from(MAX_UNIFORM_BYTES),
            u64::from(cost.uniform_bytes),
            "uniform_bytes exceeds budget",
        ));
    }
    if cost.local_bytes > MAX_LOCAL_BYTES {
        return Err(verify_bound_err(
            file,
            DiagnosticCode::Local,
            u64::from(MAX_LOCAL_BYTES),
            u64::from(cost.local_bytes),
            "local_bytes exceeds budget",
        ));
    }
    if cost.max_loop_trip > MAX_LOOP_TRIP {
        return Err(verify_bound_err(
            file,
            DiagnosticCode::Loop,
            u64::from(MAX_LOOP_TRIP),
            u64::from(cost.max_loop_trip),
            "max_loop_trip exceeds budget",
        ));
    }
    Ok(())
}

pub(crate) fn validate_uniforms(
    file: &str,
    uniforms: &[UniformField],
    cost: &CostReceipt,
) -> Result<(), ShaderError> {
    if uniforms.len() > MAX_UNIFORMS {
        return Err(verify_bound_err(
            file,
            DiagnosticCode::Uniform,
            MAX_UNIFORMS as u64,
            uniforms.len() as u64,
            "uniform count exceeds maximum limit",
        ));
    }
    let mut seen_names: BTreeSet<&str> = BTreeSet::new();
    for field in uniforms {
        validate_clean_utf8(file, &field.name, MAX_UNIFORM_STR_BYTES, "uniform name")?;
        if !seen_names.insert(field.name.as_str()) {
            return Err(verify_parse_err(
                file,
                format!("duplicate uniform field name '{}'", field.name),
            ));
        }
        validate_clean_utf8(file, &field.ty, MAX_UNIFORM_STR_BYTES, "uniform ty")?;
        if cost.uniform_bytes == 0 || field.offset_bytes >= cost.uniform_bytes {
            return Err(verify_bound_err(
                file,
                DiagnosticCode::Uniform,
                u64::from(cost.uniform_bytes),
                u64::from(field.offset_bytes),
                "uniform field offset exceeds uniform_bytes",
            ));
        }
    }
    Ok(())
}

pub(crate) fn write_len_str(
    file: &str,
    out: &mut Vec<u8>,
    value: &str,
    max_len: usize,
    field: &str,
) -> Result<(), ShaderError> {
    validate_clean_utf8(file, value, max_len, field)?;
    let len = u16::try_from(value.len())
        .map_err(|_| verify_parse_err(file, format!("{field} length overflows u16")))?;
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(value.as_bytes());
    Ok(())
}

pub(crate) fn validate_clean_utf8(
    file: &str,
    value: &str,
    max_len: usize,
    field: &str,
) -> Result<(), ShaderError> {
    if value.is_empty() {
        return Err(verify_parse_err(file, format!("{field} must not be empty")));
    }
    if value.len() > max_len {
        return Err(verify_bound_err(
            file,
            DiagnosticCode::Size,
            max_len as u64,
            value.len() as u64,
            format!("{field} exceeds maximum byte limit"),
        ));
    }
    if value.chars().any(is_disallowed_unicode) {
        return Err(verify_parse_err(
            file,
            format!("{field} contains disallowed control or bidi character"),
        ));
    }
    Ok(())
}

pub(crate) const fn encode_profile_tier(profile: ProfileTier) -> u8 {
    match profile {
        ProfileTier::Layer0BgV1 => 0,
        ProfileTier::BuiltinPostFxV1 => 1,
    }
}

pub(crate) fn decode_profile_tier(file: &str, raw: u8) -> Result<ProfileTier, ShaderError> {
    match raw {
        0 => Ok(ProfileTier::Layer0BgV1),
        1 => Ok(ProfileTier::BuiltinPostFxV1),
        _ => Err(verify_parse_err(
            file,
            format!("invalid profile_tier value {raw}"),
        )),
    }
}

pub(crate) const fn encode_target_id(target: ShaderTarget) -> u8 {
    match target {
        ShaderTarget::Wgsl => 0,
        ShaderTarget::Msl => 1,
        ShaderTarget::HlslSm5 => 2,
        ShaderTarget::Spirv => 3,
    }
}

fn decode_target_id(file: &str, raw: u8) -> Result<ShaderTarget, ShaderError> {
    match raw {
        0 => Ok(ShaderTarget::Wgsl),
        1 => Ok(ShaderTarget::Msl),
        2 => Ok(ShaderTarget::HlslSm5),
        3 => Ok(ShaderTarget::Spirv),
        _ => Err(verify_parse_err(
            file,
            format!("invalid target_id value {raw}"),
        )),
    }
}

pub(crate) fn size_error(file: &str, bound: usize, actual: usize, message: &str) -> ShaderError {
    ShaderError::verify(ShaderDiagnostic::bounded(
        file,
        1,
        1,
        DiagnosticCode::Size,
        bound as u64,
        actual as u64,
        message,
    ))
}

fn verify_bound_err(
    file: &str,
    code: DiagnosticCode,
    bound: u64,
    actual: u64,
    message: impl Into<String>,
) -> ShaderError {
    ShaderError::verify(ShaderDiagnostic::bounded(
        file, 1, 1, code, bound, actual, message,
    ))
}

pub(crate) fn verify_parse_err(file: &str, message: impl Into<String>) -> ShaderError {
    ShaderError::verify(ShaderDiagnostic::simple(
        file,
        1,
        1,
        DiagnosticCode::Parse,
        message,
    ))
}

pub(crate) struct Cursor<'a> {
    data: &'a [u8],
    offset: usize,
    pub(crate) label: &'a str,
}

impl<'a> Cursor<'a> {
    pub(crate) const fn new(data: &'a [u8], label: &'a str) -> Self {
        Self {
            data,
            offset: 0,
            label,
        }
    }

    pub(crate) const fn remaining(&self) -> usize {
        self.data.len().saturating_sub(self.offset)
    }

    pub(crate) const fn is_empty(&self) -> bool {
        self.remaining() == 0
    }

    pub(crate) fn read_slice(&mut self, len: usize, field: &str) -> Result<&'a [u8], ShaderError> {
        let end = self
            .offset
            .checked_add(len)
            .ok_or_else(|| verify_parse_err(self.label, format!("{field} offset overflow")))?;
        let slice = self.data.get(self.offset..end).ok_or_else(|| {
            verify_parse_err(self.label, format!("truncated while reading {field}"))
        })?;
        self.offset = end;
        Ok(slice)
    }

    pub(crate) fn read_array<const N: usize>(
        &mut self,
        field: &str,
    ) -> Result<[u8; N], ShaderError> {
        let slice = self.read_slice(N, field)?;
        slice
            .try_into()
            .map_err(|_| verify_parse_err(self.label, format!("invalid length for {field}")))
    }

    pub(crate) fn read_u8(&mut self, field: &str) -> Result<u8, ShaderError> {
        let arr = self.read_array::<1>(field)?;
        Ok(arr[0])
    }

    pub(crate) fn read_u16_le(&mut self, field: &str) -> Result<u16, ShaderError> {
        let arr = self.read_array::<2>(field)?;
        Ok(u16::from_le_bytes(arr))
    }

    pub(crate) fn read_u32_le(&mut self, field: &str) -> Result<u32, ShaderError> {
        let arr = self.read_array::<4>(field)?;
        Ok(u32::from_le_bytes(arr))
    }

    pub(crate) fn read_string(
        &mut self,
        max_len: usize,
        field: &str,
    ) -> Result<String, ShaderError> {
        let len = usize::from(self.read_u16_le(field)?);
        if len > max_len {
            return Err(verify_bound_err(
                self.label,
                DiagnosticCode::Size,
                max_len as u64,
                len as u64,
                format!("{field} exceeds maximum byte limit"),
            ));
        }
        let raw = self.read_slice(len, field)?;
        let text = std::str::from_utf8(raw)
            .map_err(|_| verify_parse_err(self.label, format!("{field} is not valid UTF-8")))?;
        validate_clean_utf8(self.label, text, max_len, field)?;
        Ok(text.to_owned())
    }
}
