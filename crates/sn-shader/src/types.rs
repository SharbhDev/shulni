//! Core data types, limits, and diagnostics for the `sn-shader` compiler filter.

use std::fmt;

/// Exact Phase-1 JSON envelope schema version.
pub const SCHEMA_VER: u32 = 1;

/// Compiler version embedded in envelopes (aligned to crate `VERSION`).
pub const COMPILER_VER: &str = env!("CARGO_PKG_VERSION");

/// Maximum accepted WGSL input size in bytes.
pub const MAX_SOURCE_BYTES: usize = 16_384;

/// Maximum raw bracket, parenthesis, or brace nesting depth.
pub const MAX_NESTING_DEPTH: usize = 32;

/// Maximum allowed loop nesting depth.
pub const MAX_LOOP_NESTING: u32 = 1;

/// Maximum constant trip count `K` for any loop `0..K`.
pub const MAX_LOOP_TRIP: u32 = 16;

/// Maximum cumulative weighted IR operation cost across a shader.
pub const MAX_WEIGHTED_OPS: u32 = 256;

/// Maximum static total emitted IR operation cost across all branches.
pub const MAX_STATIC_OPS: u32 = 256;

/// Maximum total uniform buffer bytes.
pub const MAX_UNIFORM_BYTES: u32 = 256;

/// Maximum total local and private variable bytes.
pub const MAX_LOCAL_BYTES: u32 = 1_024;

/// Maximum emitted backend payload size in bytes.
pub const MAX_PAYLOAD_BYTES: usize = 65_536;

/// Maximum texture sample/fetch calls permitted in `builtin_post_fx_v1`.
pub const MAX_BUILTIN_TEXTURE_SAMPLES: u32 = 8;

/// Default cooperative timeout budget in milliseconds.
pub const DEFAULT_TIMEOUT_MS: u32 = 250;

/// Maximum permitted `--timeout-ms` CLI budget in milliseconds.
pub const MAX_TIMEOUT_MS: u32 = 5_000;

/// Exit code for static verification failure.
pub const EXIT_VERIFY_FAIL: i32 = 2;

/// Exit code for backend emission failure.
pub const EXIT_EMIT_FAIL: i32 = 3;

/// Exit code for cooperative timeout expiry.
pub const EXIT_TIMEOUT: i32 = 124;

/// Output shader backend target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShaderTarget {
    /// Metal Shading Language 2.1.
    Msl,
    /// HLSL Shader Model 5.0 (Windows FXC target).
    HlslSm5,
    /// SPIR-V 1.3 binary words (little-endian).
    Spirv,
    /// WebGPU Shading Language 1.0.
    Wgsl,
}

impl ShaderTarget {
    /// Parses a CLI `--target` value.
    #[must_use]
    pub fn parse_cli(raw: &str) -> Option<Self> {
        match raw {
            "msl" => Some(Self::Msl),
            "hlsl" => Some(Self::HlslSm5),
            "spv" => Some(Self::Spirv),
            "wgsl" => Some(Self::Wgsl),
            _ => None,
        }
    }

    /// Returns the canonical envelope target name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Msl => "msl",
            Self::HlslSm5 => "hlsl",
            Self::Spirv => "spv",
            Self::Wgsl => "wgsl",
        }
    }

    /// Returns the canonical shader-model label.
    #[must_use]
    pub const fn target_model(self) -> &'static str {
        match self {
            Self::Msl => "msl-2.1",
            Self::HlslSm5 => "hlsl-5.0",
            Self::Spirv => "spv-1.3",
            Self::Wgsl => "wgsl-1.0",
        }
    }

    /// Returns `true` when the emitted payload is UTF-8 text.
    #[must_use]
    pub const fn is_text(self) -> bool {
        !matches!(self, Self::Spirv)
    }
}

/// Security and resource profile tier.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProfileTier {
    /// User generative background shader: zero textures, samplers, or storage.
    Layer0BgV1,
    /// Release-signed post-effect profile: up to 8 texture samples.
    BuiltinPostFxV1,
}

impl ProfileTier {
    /// Parses a CLI `--profile` value.
    #[must_use]
    pub fn parse_cli(raw: &str) -> Option<Self> {
        match raw {
            "layer0_bg_v1" => Some(Self::Layer0BgV1),
            "builtin_post_fx_v1" => Some(Self::BuiltinPostFxV1),
            _ => None,
        }
    }

    /// Returns the canonical profile identifier.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Layer0BgV1 => "layer0_bg_v1",
            Self::BuiltinPostFxV1 => "builtin_post_fx_v1",
        }
    }
}

/// Machine-readable diagnostic code emitted by `sn-shader`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiagnosticCode {
    /// Source or payload byte cap exceeded.
    Size,
    /// Invisible Unicode bidirectional control character detected.
    Bidi,
    /// Bracket or expression nesting depth exceeded.
    Depth,
    /// Call graph cycle detected by Tarjan SCC.
    Recursion,
    /// Unbounded, nested, mutated, or over-bound loop rejected.
    Loop,
    /// Disallowed stage, binding, resource, atomic, or barrier rejected.
    Resource,
    /// Weighted IR operation budget exceeded.
    Cost,
    /// Uniform byte budget exceeded.
    Uniform,
    /// Local/private memory byte budget exceeded.
    Local,
    /// Cooperative deadline expired.
    Timeout,
    /// UTF-8, WGSL parse, validation, or backend emission failure.
    Parse,
}

impl DiagnosticCode {
    /// Returns the canonical `E_FX_*` string code.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Size => "E_FX_SIZE",
            Self::Bidi => "E_FX_BIDI",
            Self::Depth => "E_FX_DEPTH",
            Self::Recursion => "E_FX_RECURSION",
            Self::Loop => "E_FX_LOOP",
            Self::Resource => "E_FX_RESOURCE",
            Self::Cost => "E_FX_COST",
            Self::Uniform => "E_FX_UNIFORM",
            Self::Local => "E_FX_LOCAL",
            Self::Timeout => "E_FX_TIMEOUT",
            Self::Parse => "E_FX_PARSE",
        }
    }
}

impl fmt::Display for DiagnosticCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Structured shader diagnostic with location and bound metadata.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShaderDiagnostic {
    /// Source file label (typically `<stdin>`).
    pub file: String,
    /// 1-based line number.
    pub line: u32,
    /// 1-based column number.
    pub col: u32,
    /// Machine-readable diagnostic code.
    pub code: DiagnosticCode,
    /// Optional enforced upper bound.
    pub bound: Option<u64>,
    /// Optional observed value.
    pub actual: Option<u64>,
    /// Short factual message.
    pub message: String,
}

impl ShaderDiagnostic {
    /// Creates a diagnostic without numeric bounds.
    #[must_use]
    pub fn simple(
        file: impl Into<String>,
        line: u32,
        col: u32,
        code: DiagnosticCode,
        message: impl Into<String>,
    ) -> Self {
        Self {
            file: file.into(),
            line,
            col,
            code,
            bound: None,
            actual: None,
            message: message.into(),
        }
    }

    /// Creates a diagnostic with numeric bound and actual values.
    #[must_use]
    pub fn bounded(
        file: impl Into<String>,
        line: u32,
        col: u32,
        code: DiagnosticCode,
        bound: u64,
        actual: u64,
        message: impl Into<String>,
    ) -> Self {
        Self {
            file: file.into(),
            line,
            col,
            code,
            bound: Some(bound),
            actual: Some(actual),
            message: message.into(),
        }
    }
}

impl fmt::Display for ShaderDiagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}:{}:{}: {}: {}",
            self.file, self.line, self.col, self.code, self.message
        )?;
        if let (Some(bound), Some(actual)) = (self.bound, self.actual) {
            write!(f, " (bound={bound}, actual={actual})")?;
        }
        Ok(())
    }
}

/// Compiler error carrying a structured diagnostic and process exit code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShaderError {
    /// Structured diagnostic record.
    pub diagnostic: ShaderDiagnostic,
    /// Suggested CLI exit code (`2`, `3`, or `124`).
    pub exit_code: i32,
}

impl ShaderError {
    /// Constructs a static verification error (exit code `2`).
    #[must_use]
    pub const fn verify(diagnostic: ShaderDiagnostic) -> Self {
        Self {
            diagnostic,
            exit_code: EXIT_VERIFY_FAIL,
        }
    }

    /// Constructs a backend emission error (exit code `3`).
    #[must_use]
    pub fn emit(file: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            diagnostic: ShaderDiagnostic::simple(file, 1, 1, DiagnosticCode::Parse, message),
            exit_code: EXIT_EMIT_FAIL,
        }
    }

    /// Constructs a cooperative timeout error (exit code `124`).
    #[must_use]
    pub fn timeout(file: impl Into<String>, budget_ms: u32) -> Self {
        Self {
            diagnostic: ShaderDiagnostic::bounded(
                file,
                1,
                1,
                DiagnosticCode::Timeout,
                u64::from(budget_ms),
                u64::from(budget_ms),
                "cooperative timeout expired",
            ),
            exit_code: EXIT_TIMEOUT,
        }
    }
}

impl fmt::Display for ShaderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.diagnostic.fmt(f)
    }
}

impl std::error::Error for ShaderError {}

/// Verified static cost metrics attached to an output envelope.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CostReceipt {
    /// Input UTF-8 byte length.
    pub source_bytes: usize,
    /// Post-inline weighted IR operation count.
    pub weighted_ir_ops: u32,
    /// Total texture sample/fetch operations (loop-multiplied).
    pub texture_samples: u32,
    /// Total uniform buffer size in bytes.
    pub uniform_bytes: u32,
    /// Total local and private variable size in bytes.
    pub local_bytes: u32,
    /// Maximum constant loop trip count observed.
    pub max_loop_trip: u32,
}

/// Reflected uniform field metadata.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UniformField {
    /// Field name.
    pub name: String,
    /// Canonical WGSL type string.
    pub ty: String,
    /// Byte offset from the start of the uniform buffer.
    pub offset_bytes: u32,
}

/// Phase-1 single-target output envelope (`schema_ver == 1`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EnvelopeV1 {
    /// Exact schema version (`1`).
    pub schema_ver: u32,
    /// Compiler version string.
    pub compiler_ver: &'static str,
    /// Verified profile tier.
    pub profile_tier: ProfileTier,
    /// Target backend.
    pub target: ShaderTarget,
    /// Target shader-model string.
    pub target_model: &'static str,
    /// Lowercase hex BLAKE3 digest of input UTF-8 bytes.
    pub source_blake3: String,
    /// Lowercase hex BLAKE3 digest of emitted payload bytes.
    pub payload_blake3: String,
    /// Reflected uniform fields.
    pub uniforms: Vec<UniformField>,
    /// Verified static cost receipt.
    pub cost_receipt: CostReceipt,
    /// Requires downstream backends to disable fast-math NaN/Inf assumptions.
    pub no_fast_math: bool,
    /// UTF-8 payload for text targets (`wgsl`, `msl`, `hlsl`).
    pub payload_utf8: Option<String>,
    /// Standard base64 payload for binary targets (`spv`).
    pub payload_b64: Option<String>,
}

/// Returns `true` for control, BiDi, invisible-format, filler, variation-selector,
/// and Unicode tag scalar values forbidden in shader inputs, metadata, and terminal output.
#[must_use]
pub const fn is_disallowed_unicode(ch: char) -> bool {
    matches!(ch, '\u{0000}'..='\u{001F}' | '\u{007F}'..='\u{009F}')
        || crate::scrub::is_disallowed_invisible(ch)
}
