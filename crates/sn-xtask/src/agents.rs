//! Local zero-dependency `agents render|check` backed by shared `agents_core`.

use std::path::Path;

use crate::agents_core::{self, RepoConfig};
use crate::sha256::sha256_hex;

/// Locked SHA-256 of `agents_core.rs`.
pub const EXPECTED_AGENTS_CORE_SHA256: &str =
    "27a52e6416b0f8c30b998f43eef15de59f5a064f34207e2b163d6fd4c77b1854";

const CONFIG: RepoConfig = RepoConfig {
    rule_stem: "shulni",
    cursor_desc: "Canonical Shulni workspace rules",
};

const GROK_MCP_TOML: &str = "[mcp_servers.srx-sn]\ncommand = \"sh\"\nargs = [\"-c\", \"if [ -x \\\"$HOME/.local/bin/srx-sn\\\" ]; then exec \\\"$HOME/.local/bin/srx-sn\\\" mcp; fi; CARGO_TARGET_DIR=\\\"${SRX_STATE_ROOT:-$HOME/.local/state/srx}/tools-target/shulni\\\" exec cargo run --quiet -p srx-sn -- mcp\"]\nenabled = true\nstartup_timeout_sec = 120\n";

const CURSOR_MCP_JSON: &str = "{\n  \"mcpServers\": {\n    \"srx-sn\": {\n      \"type\": \"stdio\",\n      \"command\": \"sh\",\n      \"args\": [\"-c\", \"if [ -x \\\"$HOME/.local/bin/srx-sn\\\" ]; then exec \\\"$HOME/.local/bin/srx-sn\\\" mcp; fi; CARGO_TARGET_DIR=\\\"${SRX_STATE_ROOT:-$HOME/.local/state/srx}/tools-target/shulni\\\" exec cargo run --quiet -p srx-sn -- mcp\"]\n    }\n  }\n}\n";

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

fn validate_door_index(readme: &str, doors: &[&str]) -> Result<(), String> {
    let heading = format!("## Door List (`{}`)", doors.len());
    let list = format!("`{}`.", doors.join("`, `"));
    let mut entries = readme
        .lines()
        .skip_while(|line| !line.starts_with("## Door List"));
    if entries.next() != Some(heading.as_str())
        || entries.find(|line| !line.trim().is_empty()) != Some(list.as_str())
    {
        return Err(
            ".agents/README.md: match the door count and list to .agents/doors/.".to_owned(),
        );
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
    let doors_dir = repo_root.join(".agents/doors");
    let paths = crate::collect_files_with_ext(&doors_dir, "md")?;
    let doors = paths
        .iter()
        .filter(|path| path.parent() == Some(doors_dir.as_path()))
        .filter_map(|path| path.file_stem().and_then(|name| name.to_str()))
        .collect::<Vec<_>>();
    let readme = crate::read_regular_utf8_capped(
        &repo_root.join(".agents/README.md"),
        MAX_MCP_CONFIG_BYTES,
    )?;
    validate_door_index(&readme, &doors)?;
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
        agents_core_sha256_matches_expected, check_mcp_file, validate_door_index, write_mcp_file,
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
    fn door_index_rejects_stale_count_and_substituted_entries() {
        let doors = ["check", "onboard"];
        let valid = "## Door List (`2`)\n\n`check`, `onboard`.\n";
        assert!(validate_door_index(valid, &doors).is_ok());
        assert!(validate_door_index(&valid.replace("(`2`)", "(`1`)"), &doors).is_err());
        assert!(validate_door_index(&valid.replace("onboard", "review"), &doors).is_err());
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
