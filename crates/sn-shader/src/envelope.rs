//! Pure-Rust deterministic JSON serializer and base64 encoder for `EnvelopeV1`.

use std::fmt::Write as _;

use crate::types::{
    CostReceipt, EnvelopeV1, ProfileTier, SCHEMA_VER, ShaderDiagnostic, ShaderError, ShaderTarget,
    UniformField,
};

const BASE64_TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
const MAX_DIAG_FIELD_BYTES: usize = 4_096;

/// Builds a validated `EnvelopeV1` with BLAKE3 digests over source and payload bytes.
pub fn build_envelope(
    source_bytes: &[u8],
    profile_tier: ProfileTier,
    target: ShaderTarget,
    uniforms: Vec<UniformField>,
    cost_receipt: CostReceipt,
    payload: &[u8],
    file: &str,
) -> Result<EnvelopeV1, ShaderError> {
    let source_blake3 = blake3::hash(source_bytes).to_hex().to_string();
    let payload_blake3 = blake3::hash(payload).to_hex().to_string();

    let (payload_utf8, payload_b64) = if target.is_text() {
        let text = std::str::from_utf8(payload)
            .map_err(|err| ShaderError::emit(file, format!("non-utf8 payload: {err}")))?;
        (Some(text.to_owned()), None)
    } else {
        (None, Some(encode_base64(payload)))
    };

    Ok(EnvelopeV1 {
        schema_ver: SCHEMA_VER,
        compiler_ver: crate::types::COMPILER_VER,
        profile_tier,
        target,
        target_model: target.target_model(),
        source_blake3,
        payload_blake3,
        uniforms,
        cost_receipt,
        no_fast_math: true,
        payload_utf8,
        payload_b64,
    })
}

/// Encodes `EnvelopeV1` as canonical deterministic JSON.
#[must_use]
pub fn encode_envelope_json(env: &EnvelopeV1) -> String {
    let mut out = String::with_capacity(512);
    out.push('{');
    let _ = write!(out, "\"schema_ver\":{},", env.schema_ver);
    out.push_str("\"compiler_ver\":");
    push_json_str(&mut out, env.compiler_ver);
    out.push_str(",\"profile_tier\":");
    push_json_str(&mut out, env.profile_tier.as_str());
    out.push_str(",\"target\":");
    push_json_str(&mut out, env.target.as_str());
    out.push_str(",\"target_model\":");
    push_json_str(&mut out, env.target_model);
    out.push_str(",\"source_blake3\":");
    push_json_str(&mut out, &env.source_blake3);
    out.push_str(",\"payload_blake3\":");
    push_json_str(&mut out, &env.payload_blake3);
    out.push_str(",\"uniforms\":[");
    for (idx, field) in env.uniforms.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        out.push_str("{\"name\":");
        push_json_str(&mut out, &field.name);
        out.push_str(",\"ty\":");
        push_json_str(&mut out, &field.ty);
        let _ = write!(out, ",\"offset_bytes\":{}}}", field.offset_bytes);
    }
    out.push_str("],\"cost_receipt\":{");
    let _ = write!(
        out,
        "\"source_bytes\":{},\"weighted_ir_ops\":{},\"texture_samples\":{},\"uniform_bytes\":{},\"local_bytes\":{},\"max_loop_trip\":{}",
        env.cost_receipt.source_bytes,
        env.cost_receipt.weighted_ir_ops,
        env.cost_receipt.texture_samples,
        env.cost_receipt.uniform_bytes,
        env.cost_receipt.local_bytes,
        env.cost_receipt.max_loop_trip
    );
    let _ = write!(out, "}},\"no_fast_math\":{}", env.no_fast_math);
    if let Some(text) = &env.payload_utf8 {
        out.push_str(",\"payload_utf8\":");
        push_json_str(&mut out, text);
    } else if let Some(b64) = &env.payload_b64 {
        out.push_str(",\"payload_b64\":");
        push_json_str(&mut out, b64);
    }
    out.push('}');
    out
}

/// Encodes a `ShaderDiagnostic` as canonical deterministic JSON.
#[must_use]
pub fn encode_diagnostic_json(diag: &ShaderDiagnostic) -> String {
    let safe_file = crate::scrub::scrub_terminal_text(&diag.file, MAX_DIAG_FIELD_BYTES);
    let safe_message = crate::scrub::scrub_terminal_text(&diag.message, MAX_DIAG_FIELD_BYTES);
    let mut out = String::with_capacity(192);
    out.push_str("{\"file\":");
    push_json_str(&mut out, &safe_file);
    let _ = write!(
        out,
        ",\"line\":{},\"col\":{},\"code\":",
        diag.line, diag.col
    );
    push_json_str(&mut out, diag.code.as_str());
    if let Some(bound) = diag.bound {
        let _ = write!(out, ",\"bound\":{bound}");
    } else {
        out.push_str(",\"bound\":null");
    }
    if let Some(actual) = diag.actual {
        let _ = write!(out, ",\"actual\":{actual}");
    } else {
        out.push_str(",\"actual\":null");
    }
    out.push_str(",\"message\":");
    push_json_str(&mut out, &safe_message);
    out.push('}');
    out
}

/// Encodes arbitrary bytes into standard padded RFC 4648 base64.
#[must_use]
pub fn encode_base64(input: &[u8]) -> String {
    let mut out = String::with_capacity(input.len().div_ceil(3).saturating_mul(4));
    let (chunks, rem) = input.as_chunks::<3>();
    for chunk in chunks {
        let b0 = usize::from(chunk[0]);
        let b1 = usize::from(chunk[1]);
        let b2 = usize::from(chunk[2]);
        out.push(char::from(BASE64_TABLE[(b0 >> 2) & 0x3f]));
        out.push(char::from(BASE64_TABLE[((b0 & 0x03) << 4) | (b1 >> 4)]));
        out.push(char::from(BASE64_TABLE[((b1 & 0x0f) << 2) | (b2 >> 6)]));
        out.push(char::from(BASE64_TABLE[b2 & 0x3f]));
    }
    if rem.len() == 1 {
        let b0 = usize::from(rem[0]);
        out.push(char::from(BASE64_TABLE[(b0 >> 2) & 0x3f]));
        out.push(char::from(BASE64_TABLE[(b0 & 0x03) << 4]));
        out.push('=');
        out.push('=');
    } else if rem.len() == 2 {
        let b0 = usize::from(rem[0]);
        let b1 = usize::from(rem[1]);
        out.push(char::from(BASE64_TABLE[(b0 >> 2) & 0x3f]));
        out.push(char::from(BASE64_TABLE[((b0 & 0x03) << 4) | (b1 >> 4)]));
        out.push(char::from(BASE64_TABLE[(b1 & 0x0f) << 2]));
        out.push('=');
    }
    out
}

fn push_json_str(out: &mut String, s: &str) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20
                || ('\u{007F}'..='\u{009F}').contains(&c)
                || crate::scrub::is_disallowed_invisible(c) =>
            {
                let mut buf = [0u16; 2];
                for unit in c.encode_utf16(&mut buf) {
                    let _ = write!(out, "\\u{unit:04x}");
                }
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::DiagnosticCode;

    #[test]
    fn encode_diagnostic_json_scrubs_secrets_and_escapes_supplementary_invisibles() {
        let diag = ShaderDiagnostic::simple(
            "bad\x1b[31mSRX-PQC-SK1:file_canary",
            1,
            2,
            DiagnosticCode::Parse,
            "oops ghp_msg_canary\u{E0001}",
        );
        let json = encode_diagnostic_json(&diag);
        assert!(json.contains("[REDACTED:K-INV-12]"), "json={json}");
        assert!(!json.contains("file_canary"), "leaked file canary: {json}");
        assert!(!json.contains("msg_canary"), "leaked msg canary: {json}");
        assert!(!json.contains('\x1b'), "leaked escape: {json}");

        let mut escaped = String::new();
        push_json_str(&mut escaped, "a\u{E0001}b");
        assert_eq!(escaped, "\"a\\udb40\\udc01b\"");
    }
}
