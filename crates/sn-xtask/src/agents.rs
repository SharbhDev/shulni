//! Local zero-dependency `agents render|check` backed by shared `agents_core`.

use std::path::Path;

use crate::agents_core::{self, RepoConfig};
use crate::sha256::sha256_hex;

/// Locked SHA-256 of `agents_core.rs` (kept byte-identical with `pn-xtask`).
pub const EXPECTED_AGENTS_CORE_SHA256: &str =
    "b551f2e31580329cb6e22bf28c9a1dd36d93bba4d5a096693156e7517294e61a";

const CONFIG: RepoConfig = RepoConfig {
    rule_stem: "shulni",
    cursor_desc: "Canonical Shulni workspace rules",
};

/// Render all canonical agent rules, front-doors, skills, and hook configs.
pub fn render(repo_root: &Path) -> Result<(), String> {
    agents_core::render(repo_root, CONFIG)
}

/// Verify projected agent files match canonical sources without external `srx-flow`.
pub fn check(repo_root: &Path) -> Result<(), String> {
    agents_core::check(repo_root, CONFIG)
}

/// Return the SHA-256 hex digest of the compiled `agents_core.rs` source.
pub fn agents_core_sha256() -> String {
    sha256_hex(include_bytes!("agents_core.rs"))
}

/// Verify `agents_core.rs` matches the locked cross-repo parity digest.
pub fn agents_core_sha256_matches_expected() -> bool {
    agents_core_sha256() == EXPECTED_AGENTS_CORE_SHA256
}

#[cfg(test)]
mod tests {
    use super::{
        EXPECTED_AGENTS_CORE_SHA256, agents_core_sha256, agents_core_sha256_matches_expected,
    };

    #[test]
    fn agents_core_digest_matches_locked_parity_hash() {
        assert!(
            agents_core_sha256_matches_expected(),
            "agents_core.rs SHA-256 {} != expected {EXPECTED_AGENTS_CORE_SHA256}",
            agents_core_sha256()
        );
    }
}
