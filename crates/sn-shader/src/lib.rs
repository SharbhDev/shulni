//! `sn-shader` — isolated pure-safe WGSL verifier and offline `naga` compiler filter.

pub mod emit_naga;
pub mod envelope;
pub mod frontend_sn;
pub mod pack;
pub mod scrub;
pub mod types;
pub mod verify;

use std::time::{Duration, Instant};

use crate::emit_naga::NagaEmitter;
use crate::envelope::build_envelope;
use crate::types::{EnvelopeV1, ProfileTier, ShaderError, ShaderTarget};
use crate::verify::verify_source;

/// Verifies WGSL source under `profile` and compiles a single target into `EnvelopeV1`.
pub fn compile_source(
    file: &str,
    source: &str,
    profile: ProfileTier,
    target: ShaderTarget,
    timeout_ms: u32,
) -> Result<EnvelopeV1, ShaderError> {
    if timeout_ms == 0 {
        return Err(ShaderError::timeout(file, timeout_ms));
    }
    let deadline = Instant::now() + Duration::from_millis(u64::from(timeout_ms));
    let verified = verify_source(file, source, profile, timeout_ms)?;
    let emitter = NagaEmitter;
    let payload = emitter.emit_with_deadline(
        &verified.module,
        &verified.info,
        target,
        file,
        Some(deadline),
        timeout_ms,
    )?;
    build_envelope(
        source.as_bytes(),
        profile,
        target,
        verified.uniforms,
        verified.cost_receipt,
        &payload,
        file,
    )
}
