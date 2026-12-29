//! Exit codes and structured diagnostics for standalone `sn-asset-gen`.

use std::fmt;

pub const EXIT_OK: u8 = 0;
pub const EXIT_STALE: u8 = 1;
pub const EXIT_CLI: u8 = 2;
pub const EXIT_ERROR: u8 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FixKind {
    Mechanical,
    CapabilityChange,
    PqcUnsafe,
}

impl FixKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Mechanical => "Mechanical",
            Self::CapabilityChange => "CapabilityChange",
            Self::PqcUnsafe => "PqcUnsafe",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiagCode {
    AssetInvalidSpec,
    AssetUnsupportedKind,
    AssetPathUnsafe,
    AssetSecretLeak,
    AssetRodataCap,
    AssetStaleOutput,
}

impl DiagCode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::AssetInvalidSpec => "ASSET_INVALID_SPEC",
            Self::AssetUnsupportedKind => "ASSET_UNSUPPORTED_KIND",
            Self::AssetPathUnsafe => "ASSET_PATH_UNSAFE",
            Self::AssetSecretLeak => "ASSET_SECRET_LEAK",
            Self::AssetRodataCap => "ASSET_RODATA_CAP",
            Self::AssetStaleOutput => "ASSET_STALE_OUTPUT",
        }
    }

    pub const fn exit_code(self) -> u8 {
        match self {
            Self::AssetStaleOutput => EXIT_STALE,
            _ => EXIT_ERROR,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    pub code: DiagCode,
    pub fix_kind: FixKind,
    pub path: String,
    pub message: String,
}

impl Diagnostic {
    pub fn new(
        code: DiagCode,
        fix_kind: FixKind,
        path: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            code,
            fix_kind,
            path: path.into(),
            message: message.into(),
        }
    }

    pub fn invalid_spec(path: impl Into<String>, message: impl Into<String>) -> Self {
        Self::new(
            DiagCode::AssetInvalidSpec,
            FixKind::Mechanical,
            path,
            message,
        )
    }

    pub fn unsupported_kind(path: impl Into<String>, message: impl Into<String>) -> Self {
        Self::new(
            DiagCode::AssetUnsupportedKind,
            FixKind::CapabilityChange,
            path,
            message,
        )
    }

    pub fn path_unsafe(path: impl Into<String>, message: impl Into<String>) -> Self {
        Self::new(DiagCode::AssetPathUnsafe, FixKind::PqcUnsafe, path, message)
    }

    pub fn secret_leak(path: impl Into<String>, message: impl Into<String>) -> Self {
        Self::new(DiagCode::AssetSecretLeak, FixKind::PqcUnsafe, path, message)
    }

    pub fn rodata_cap(path: impl Into<String>, message: impl Into<String>) -> Self {
        Self::new(DiagCode::AssetRodataCap, FixKind::Mechanical, path, message)
    }

    pub fn stale_output(path: impl Into<String>, message: impl Into<String>) -> Self {
        Self::new(
            DiagCode::AssetStaleOutput,
            FixKind::Mechanical,
            path,
            message,
        )
    }
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} ({}): {}: {}",
            self.code.as_str(),
            self.fix_kind.as_str(),
            self.path,
            self.message
        )
    }
}
