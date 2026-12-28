//! Local zero-dependency `agents render|check` backed by shared `agents_core`.

use std::fs;
use std::path::Path;

use crate::agents_core::{self, RepoConfig};
use crate::sha256::sha256_hex;

/// Locked SHA-256 of `agents_core.rs`.
pub const EXPECTED_AGENTS_CORE_SHA256: &str =
    "d96c3fd88b32576699396170b7bdaf827db0d435fc16eb24000bf33eea446158";

const CONFIG: RepoConfig = RepoConfig {
    rule_stem: "shulni",
    cursor_desc: "Canonical Shulni workspace rules",
};

const GROK_MCP_TOML: &str = "[mcp_servers.srx-sn]\ncommand = \"cargo\"\nargs = [\"run\", \"--quiet\", \"-p\", \"srx-sn\", \"--\", \"mcp\"]\nenabled = true\nstartup_timeout_sec = 120\n";

const CURSOR_MCP_JSON: &str = "{\n  \"mcpServers\": {\n    \"srx-sn\": {\n      \"type\": \"stdio\",\n      \"command\": \"cargo\",\n      \"args\": [\"run\", \"--quiet\", \"-p\", \"srx-sn\", \"--\", \"mcp\"]\n    }\n  }\n}\n";

fn write_mcp_file(path: &Path, content: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Failed creating '{}': {e}", parent.display()))?;
    }
    fs::write(path, content.as_bytes())
        .map_err(|e| format!("Failed writing '{}': {e}", path.display()))
}

fn check_mcp_file(path: &Path, expected: &str) -> Result<(), String> {
    let actual = fs::read_to_string(path)
        .map_err(|_| format!("{} (missing or unreadable)", path.display()))?;
    if actual != expected {
        return Err(format!("{} (content drift)", path.display()));
    }
    Ok(())
}

/// Render all canonical agent rules, front-doors, skills, and hook configs.
pub fn render(repo_root: &Path) -> Result<(), String> {
    agents_core::render(repo_root, CONFIG)?;
    write_mcp_file(&repo_root.join(".grok/config.toml"), GROK_MCP_TOML)?;
    write_mcp_file(&repo_root.join(".cursor/mcp.json"), CURSOR_MCP_JSON)?;
    Ok(())
}

/// Verify projected agent files match canonical sources without external `srx-flow`.
pub fn check(repo_root: &Path) -> Result<(), String> {
    agents_core::check(repo_root, CONFIG)?;
    check_mcp_file(&repo_root.join(".grok/config.toml"), GROK_MCP_TOML)?;
    check_mcp_file(&repo_root.join(".cursor/mcp.json"), CURSOR_MCP_JSON)?;
    Ok(())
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
