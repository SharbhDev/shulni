//! Pure-`std` verification verdict and obligation report types shared by
//! both `in-process-oracle` analysis and standalone `sn-verify` host mode.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObligationKind {
    Bounds,
    DivZero,
    DivOverflow,
    ShiftRange,
    Ensures,
    VacuousRequires,
    Overflow,
}

impl ObligationKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Bounds => "OBL_BOUNDS",
            Self::DivZero | Self::DivOverflow => "OBL_DIV",
            Self::ShiftRange => "OBL_SHIFT",
            Self::Ensures => "OBL_ENSURES",
            Self::VacuousRequires => "SN_VERIFY_VACUOUS_REQUIRES",
            Self::Overflow => "OBL_OVERFLOW",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObligationStatus {
    Proved,
    Refuted,
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ObligationReport {
    pub kind: ObligationKind,
    pub line: usize,
    pub col: usize,
    pub status: ObligationStatus,
    pub detail: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VerifyVerdict {
    Proved,
    Refuted,
    Unknown,
    Unsupported,
    Unavailable,
}

impl VerifyVerdict {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Proved => "proved",
            Self::Refuted => "refuted",
            Self::Unknown => "unknown",
            Self::Unsupported => "unsupported",
            Self::Unavailable => "unavailable",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FnAnalysis {
    pub verdict: VerifyVerdict,
    pub proved: usize,
    pub refuted: usize,
    pub unknown: usize,
    pub vacuous: bool,
    pub cex: String,
    pub obligations: Vec<ObligationReport>,
}
