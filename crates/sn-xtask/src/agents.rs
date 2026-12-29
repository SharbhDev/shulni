//! Local zero-dependency `agents render|check` backed by shared `agents_core`.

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

const MAX_MCP_CONFIG_BYTES: u64 = 64 * 1024;

fn write_mcp_file(path: &Path, content: &str) -> Result<(), String> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        crate::ensure_safe_dir_nofollow(parent)?;
    }
    crate::write_atomic_nofollow(path, content.as_bytes())
}

fn check_mcp_file(path: &Path, expected: &str) -> Result<(), String> {
    let actual = crate::read_regular_utf8_capped(path, MAX_MCP_CONFIG_BYTES).map_err(|_| {
        format!(
            "{} (missing, symlinked, oversized, or unreadable)",
            path.display()
        )
    })?;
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
        EXPECTED_AGENTS_CORE_SHA256, MAX_MCP_CONFIG_BYTES, agents_core_sha256,
        agents_core_sha256_matches_expected, check_mcp_file, write_mcp_file,
    };
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};

    #[test]
    fn agents_core_digest_matches_locked_parity_hash() {
        assert!(
            agents_core_sha256_matches_expected(),
            "agents_core.rs SHA-256 {} != expected {EXPECTED_AGENTS_CORE_SHA256}",
            agents_core_sha256()
        );
    }

    #[test]
    fn mcp_file_io_rejects_symlinks_ancestors_and_oversized_configs() -> Result<(), String> {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "sn-xtask-agents-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        let cfg = dir.join("nested/mcp.json");
        write_mcp_file(&cfg, "{}\n")?;
        check_mcp_file(&cfg, "{}\n")?;

        let big_cfg = dir.join("big.json");
        let big = "a".repeat((MAX_MCP_CONFIG_BYTES as usize) + 1);
        write_mcp_file(&big_cfg, &big)?;
        assert!(check_mcp_file(&big_cfg, &big).is_err());

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let outside_file = dir.join("outside.json");
            write_mcp_file(&outside_file, "keep\n")?;
            let link_file = dir.join("link.json");
            symlink(&outside_file, &link_file).map_err(|e| e.to_string())?;
            assert!(write_mcp_file(&link_file, "overwrite\n").is_err());
            assert_eq!(
                fs::read_to_string(&outside_file).map_err(|e| e.to_string())?,
                "keep\n"
            );
            assert!(check_mcp_file(&link_file, "keep\n").is_err());

            let outside_dir = dir.join("outside_dir");
            let existing_sub = outside_dir.join("existing_sub");
            fs::create_dir_all(&existing_sub).map_err(|e| e.to_string())?;
            let inside_cfg = existing_sub.join("mcp.json");
            write_mcp_file(&inside_cfg, "{}\n")?;
            let link_dir = dir.join("link_dir");
            symlink(&outside_dir, &link_dir).map_err(|e| e.to_string())?;

            assert!(write_mcp_file(&link_dir.join("existing_sub/mcp.json"), "bad\n").is_err());
            assert!(
                write_mcp_file(&link_dir.join("existing_sub/new_sub/mcp.json"), "bad\n").is_err()
            );
            assert!(!existing_sub.join("new_sub").exists());
            assert!(check_mcp_file(&link_dir.join("existing_sub/mcp.json"), "{}\n").is_err());
        }
        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }
}
