use srx_sn::cc_driver::{CStd, CcToolchain, SanMode};

pub(super) fn selected(tc: &CcToolchain, default: SanMode) -> Result<SanMode, String> {
    let profile = match std::env::var("SRX_SN_TEST_SANITIZER") {
        Ok(value) => Some(value),
        Err(std::env::VarError::NotPresent) => None,
        Err(std::env::VarError::NotUnicode(_)) => {
            return Err("SRX_SN_TEST_SANITIZER must be valid UTF-8.".to_owned());
        }
    };
    resolve(profile.as_deref(), tc, default)
}

fn resolve(profile: Option<&str>, tc: &CcToolchain, default: SanMode) -> Result<SanMode, String> {
    let Some(profile) = profile else {
        return Ok(default);
    };
    let mode = match profile {
        "asan-ubsan" => SanMode::AsanUbsan,
        "msan" => SanMode::Msan,
        "tsan" => SanMode::Tsan,
        _ => return Err("Set SRX_SN_TEST_SANITIZER to asan-ubsan, msan, or tsan.".to_owned()),
    };
    if tc.c_std != CStd::C11 || tc.is_msvc_like() {
        return Err("The CI sanitizer profiles require a GNU-style ISO C11 compiler.".to_owned());
    }
    Ok(if default == SanMode::None {
        default
    } else {
        mode
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selected_ci_profile_is_explicit_and_does_not_change_unsanitized_compiles() {
        let tc = CcToolchain::from_parts("clang", CStd::C11).unwrap_or_else(|e| panic!("{e}"));
        for (profile, mode) in [
            ("asan-ubsan", SanMode::AsanUbsan),
            ("msan", SanMode::Msan),
            ("tsan", SanMode::Tsan),
        ] {
            assert_eq!(resolve(Some(profile), &tc, SanMode::Ubsan), Ok(mode));
        }
        assert_eq!(resolve(None, &tc, SanMode::Ubsan), Ok(SanMode::Ubsan));
        assert_eq!(resolve(Some("msan"), &tc, SanMode::None), Ok(SanMode::None));
        assert!(resolve(Some("msna"), &tc, SanMode::Ubsan).is_err());
    }

    #[test]
    fn selected_ci_profile_rejects_msvc_and_alternate_dialects() {
        for (name, dialect) in [("cl.exe", CStd::C11), ("clang", CStd::C23)] {
            let tc = CcToolchain::from_parts(name, dialect).unwrap_or_else(|e| panic!("{e}"));
            assert!(resolve(Some("asan-ubsan"), &tc, SanMode::Ubsan).is_err());
        }
    }
}
