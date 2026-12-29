//! Unconditional CLI tests for zero-oracle `sn-verify` behavior (`ADR-0009`).

use std::process::Command;

#[test]
fn sn_verify_help_exits_2_with_usage() -> Result<(), String> {
    let bin = env!("CARGO_BIN_EXE_sn-verify");
    let out = Command::new(bin)
        .arg("--help")
        .env_remove("SRX_BACKEND_SN_VERIFY")
        .env_remove("SRX_SN_BACKEND")
        .output()
        .map_err(|e| format!("spawn sn-verify --help: {e}"))?;
    assert_eq!(out.status.code(), Some(2), "expected exit 2 for --help");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("usage: sn-verify"),
        "expected usage line in stderr: {stderr}"
    );
    Ok(())
}

#[cfg(not(feature = "in-process-oracle"))]
#[test]
fn zero_oracle_sn_verify_rejects_rust_backend_with_exit_4_oracle_retired() -> Result<(), String> {
    let bin = env!("CARGO_BIN_EXE_sn-verify");

    for var_name in ["SRX_BACKEND_SN_VERIFY", "SRX_SN_BACKEND"] {
        let other_var = if var_name == "SRX_BACKEND_SN_VERIFY" {
            "SRX_SN_BACKEND"
        } else {
            "SRX_BACKEND_SN_VERIFY"
        };
        let out = Command::new(bin)
            .args(["check", "a.sn"])
            .env(var_name, "rust")
            .env_remove(other_var)
            .output()
            .map_err(|e| format!("spawn sn-verify ({var_name}=rust): {e}"))?;
        assert_eq!(
            out.status.code(),
            Some(4),
            "expected exit 4 for {var_name}=rust"
        );
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            stderr.contains("SRX_ERR_ORACLE_RETIRED"),
            "expected SRX_ERR_ORACLE_RETIRED in stderr for {var_name}=rust: {stderr}"
        );
    }

    let bad = Command::new(bin)
        .args(["check", "a.sn"])
        .env("SRX_BACKEND_SN_VERIFY", "bogus")
        .env_remove("SRX_SN_BACKEND")
        .output()
        .map_err(|e| format!("spawn sn-verify (bogus): {e}"))?;
    assert_eq!(
        bad.status.code(),
        Some(2),
        "expected exit 2 for invalid env"
    );

    let disabled = Command::new(bin)
        .args(["check", "a.sn"])
        .env_remove("SRX_BACKEND_SN_VERIFY")
        .env_remove("SRX_SN_BACKEND")
        .output()
        .map_err(|e| format!("spawn sn-verify (no oracle): {e}"))?;
    assert_eq!(
        disabled.status.code(),
        Some(2),
        "expected exit 2 for zero-oracle check"
    );
    Ok(())
}
