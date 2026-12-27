//! Shulni wrapper around shared pure-`std` `learn_core`.

use std::path::Path;

use crate::learn_core;
use crate::sha256::sha256_hex;

/// Locked SHA-256 of `learn_core.rs` (kept byte-identical with `pn-xtask` and `srx-xtask`).
pub const EXPECTED_LEARN_CORE_SHA256: &str =
    "d26521a09ca92ff3bce95ab47763eb96cb3d9a6948c0510a1dcec9252380300c";

/// Return the SHA-256 hex digest of the compiled `learn_core.rs` source.
pub fn learn_core_sha256() -> String {
    sha256_hex(include_bytes!("learn_core.rs"))
}

/// Verify `learn_core.rs` matches the locked cross-repo parity digest.
pub fn learn_core_sha256_matches_expected() -> bool {
    learn_core_sha256() == EXPECTED_LEARN_CORE_SHA256
}

/// Run `cargo xtask learn` subcommands against `repo_root`.
pub fn run(repo_root: &Path, args: &[String]) -> Result<(), String> {
    let code = learn_core::run_learn_cli(repo_root, args)?;
    if code == 0 {
        Ok(())
    } else {
        Err(format!("learn command failed with exit code {code}."))
    }
}

#[cfg(test)]
mod tests {
    use super::{
        EXPECTED_LEARN_CORE_SHA256, learn_core_sha256, learn_core_sha256_matches_expected,
    };

    #[test]
    fn learn_core_sha256_matches_expected_parity() {
        assert!(
            learn_core_sha256_matches_expected(),
            "learn_core.rs SHA-256 {} != expected {EXPECTED_LEARN_CORE_SHA256}",
            learn_core_sha256()
        );
    }
}
