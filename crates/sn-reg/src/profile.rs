//! Local `TargetProfile` enum decoupling `sn-reg` from `srx-sn` (`ADR-0009`).

/// Target execution profile matching `srx-sn --profile <host|rp2350>`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TargetProfile {
    #[default]
    HostOsSlab,
    McuStaticVault,
}

impl TargetProfile {
    /// Parses a profile token (`"host"` or `"rp2350"`).
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw {
            "host" | "host-os-slab" | "HostOsSlab" => Ok(Self::HostOsSlab),
            "rp2350" | "mcu" | "mcu-static-vault" | "McuStaticVault" => Ok(Self::McuStaticVault),
            other => Err(format!(
                "Invalid target profile '{other}' (expected 'host' or 'rp2350')."
            )),
        }
    }

    /// Returns the canonical CLI flag value for `srx-sn --profile`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::HostOsSlab => "host",
            Self::McuStaticVault => "rp2350",
        }
    }
}
