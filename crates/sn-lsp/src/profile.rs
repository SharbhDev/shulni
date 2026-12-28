//! Local `LspProfile` enum decoupled from `srx_sn::ir::TargetProfile` (`ADR-0009`).

/// Target compilation profile configured for an LSP session.
///
/// Variant names mirror `srx_sn::ir::TargetProfile` so `Debug` output used in
/// diagnostic result IDs remains byte-identical across decoupling.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LspProfile {
    #[default]
    HostOsSlab,
    McuStaticVault,
}

impl LspProfile {
    /// Returns the CLI `--profile` flag value expected by `srx-sn worker --stdio`.
    #[must_use]
    pub const fn as_cli_flag(self) -> &'static str {
        match self {
            Self::HostOsSlab => "host",
            Self::McuStaticVault => "rp2350",
        }
    }
}

/// Parses a CLI `--profile` value into an [`LspProfile`].
pub fn parse_profile(raw: &str) -> Result<LspProfile, String> {
    match raw {
        "host" | "HostOsSlab" => Ok(LspProfile::HostOsSlab),
        "rp2350" | "mcu" | "McuStaticVault" | "McuRp2350" => Ok(LspProfile::McuStaticVault),
        other => Err(format!(
            "Unknown profile '{other}'. Expected 'host' or 'rp2350'."
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::{LspProfile, parse_profile};

    #[test]
    fn parses_profile_aliases_and_formats_cli_flags() {
        assert_eq!(parse_profile("host"), Ok(LspProfile::HostOsSlab));
        assert_eq!(parse_profile("HostOsSlab"), Ok(LspProfile::HostOsSlab));
        assert_eq!(parse_profile("rp2350"), Ok(LspProfile::McuStaticVault));
        assert_eq!(parse_profile("mcu"), Ok(LspProfile::McuStaticVault));
        assert_eq!(
            parse_profile("McuStaticVault"),
            Ok(LspProfile::McuStaticVault)
        );
        assert_eq!(parse_profile("McuRp2350"), Ok(LspProfile::McuStaticVault));
        assert!(parse_profile("unknown").is_err());

        assert_eq!(LspProfile::HostOsSlab.as_cli_flag(), "host");
        assert_eq!(LspProfile::McuStaticVault.as_cli_flag(), "rp2350");
        assert_eq!(format!("{:?}", LspProfile::HostOsSlab), "HostOsSlab");
        assert_eq!(
            format!("{:?}", LspProfile::McuStaticVault),
            "McuStaticVault"
        );
    }
}
