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
                "Invalid target profile '{}' (expected 'host' or 'rp2350').",
                crate::sanitize_err_token(other)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_accepts_known_profiles_and_scrubs_invalid_tokens() {
        assert_eq!(TargetProfile::parse("host"), Ok(TargetProfile::HostOsSlab));
        assert_eq!(
            TargetProfile::parse("rp2350"),
            Ok(TargetProfile::McuStaticVault)
        );
        let secret_err = TargetProfile::parse("\x1b[31mBearer tok_prof_secret")
            .err()
            .unwrap_or_default();
        assert!(!secret_err.contains('\x1b'));
        assert!(!secret_err.contains("tok_prof_secret"));
        assert!(secret_err.contains("[REDACTED:K-INV-12]"));

        let long_err = TargetProfile::parse(&"p".repeat(400))
            .err()
            .unwrap_or_default();
        assert!(long_err.len() < 260, "unbounded error: {}", long_err.len());
    }
}
