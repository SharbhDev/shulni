//! 60-second `probes/blood/main.sn` repair demo (`cargo xtask demo agent-edit`).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

const MAX_SN_BYTES: u64 = 1024 * 1024;
const MAX_LEASE_ENTRIES: usize = 1_024;
const MAX_ERR_TOKEN_BYTES: usize = 64;
const MAX_STDERR_CHARS: usize = 512;
const MIX_ADD_OK: &str = "\
@no_trap
fn mix_add(acc: U64, step: U64) -> U64 ! {} {
    let v = acc + step * 11400714819323198485 + 1
    v ^ v >> 17
}
";
const MIX_ADD_BAD: &str = "\
@no_trap
fn mix_add(acc: U64, step: U64) -> U64 ! {} {
    missing_mix(acc, step)
}
";

/// Run the blood-probe check, fail, `@fn:k` repair, and re-check loop.
pub fn run(repo_root: &Path, args: &[String]) -> Result<(), String> {
    match args.first().map(String::as_str) {
        Some("-h" | "--help" | "help") => {
            if args.len() > 1 {
                return Err("demo help accepts no extra arguments.".to_owned());
            }
            println!("Usage: cargo xtask demo agent-edit");
            Ok(())
        }
        Some("agent-edit") => {
            if args.len() > 1 {
                return Err("demo agent-edit accepts no extra arguments.".to_owned());
            }
            run_agent_edit(repo_root)
        }
        Some(other) => Err(format!(
            "Unknown demo subcommand '{}' (expected `agent-edit`).",
            sanitize_token(other, MAX_ERR_TOKEN_BYTES)
        )),
        None => Err("Missing demo subcommand (expected `agent-edit`).".to_owned()),
    }
}

fn is_system_root_symlink(path: &Path) -> bool {
    #[cfg(target_os = "macos")]
    {
        matches!(path.to_str(), Some("/var" | "/tmp" | "/etc"))
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = path;
        false
    }
}

fn check_safe_ancestors_nofollow(dir: &Path) -> Result<(), String> {
    for ancestor in dir.ancestors() {
        if ancestor.as_os_str().is_empty() || is_system_root_symlink(ancestor) {
            continue;
        }
        match fs::symlink_metadata(ancestor) {
            Ok(meta) => {
                if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
                    return Err(format!(
                        "Refusing to traverse symlink or non-directory ancestor '{}'.",
                        ancestor.display()
                    ));
                }
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound => continue,
            Err(err) => {
                return Err(format!(
                    "Failed inspecting ancestor '{}': {err}",
                    ancestor.display()
                ));
            }
        }
    }
    Ok(())
}

fn ensure_real_dir_nofollow(dir: &Path) -> Result<(), String> {
    if dir.as_os_str().is_empty() {
        return Err("Directory path must not be empty.".to_owned());
    }
    check_safe_ancestors_nofollow(dir)?;
    let mut to_create = Vec::new();
    let mut cur = dir;
    loop {
        if cur.as_os_str().is_empty() {
            break;
        }
        match fs::symlink_metadata(cur) {
            Ok(meta) => {
                if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
                    return Err(format!(
                        "Refusing to use symlink or non-directory '{}'.",
                        cur.display()
                    ));
                }
                break;
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                to_create.push(cur.to_path_buf());
                match cur.parent() {
                    Some(parent) => cur = parent,
                    None => break,
                }
            }
            Err(err) => {
                return Err(format!("Failed inspecting '{}': {err}", cur.display()));
            }
        }
    }
    for segment in to_create.into_iter().rev() {
        match fs::create_dir(&segment) {
            Ok(()) => {}
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {
                if !crate::is_real_dir(&segment) {
                    return Err(format!(
                        "Path '{}' is not a real non-symlink directory.",
                        segment.display()
                    ));
                }
            }
            Err(err) => {
                return Err(format!(
                    "Failed creating directory '{}': {err}",
                    segment.display()
                ));
            }
        }
    }
    if !crate::is_real_dir(dir) {
        return Err(format!(
            "Directory '{}' is not a real non-symlink directory.",
            dir.display()
        ));
    }
    Ok(())
}

fn is_real_regular_file(path: &Path) -> bool {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty())
        && check_safe_ancestors_nofollow(parent).is_err()
    {
        return false;
    }
    fs::symlink_metadata(path).is_ok_and(|m| !m.file_type().is_symlink() && m.file_type().is_file())
}

fn sanitize_token(raw: &str, max_bytes: usize) -> String {
    let scrubbed = crate::scrub_terminal_text(raw, max_bytes, false);
    scrubbed
        .chars()
        .map(|c| if matches!(c, '\n' | '\t') { ' ' } else { c })
        .collect()
}

fn run_agent_edit(repo_root: &Path) -> Result<(), String> {
    let bin = find_srx_sn(repo_root)?;
    let src_probe = repo_root.join("probes/blood/main.sn");
    let scratch = repo_root.join(".srx/learn-scratch/agent-edit");
    let cache = scratch.join("cache");
    let work = scratch.join("main.sn");
    let broken = scratch.join("broken.sn");
    let patch_bad = scratch.join("bad.sn");
    let patch_ok = scratch.join("ok.sn");
    let candidate = scratch.join("candidate.sn");

    ensure_real_dir_nofollow(&cache)?;
    let original = read_capped(&src_probe)?;
    write_file(&work, original.as_bytes())?;
    write_file(
        &broken,
        original
            .replace(
                MIX_ADD_OK.trim_end(),
                "fn mix_add(acc: U64, step: U64) -> U64 ! {} {\n    missing_mix(acc, step)\n}",
            )
            .as_bytes(),
    )?;
    write_file(&patch_bad, MIX_ADD_BAD.as_bytes())?;
    write_file(&patch_ok, MIX_ADD_OK.as_bytes())?;

    run_check(&bin, &work, true)?;
    println!("demo: check probes/blood copy PASS");

    run_check(&bin, &broken, false)?;
    println!("demo: check broken mix_add FAIL (expected)");

    run_cmd(
        &bin,
        &[
            "cas-index",
            "--cache-dir",
            &cache.display().to_string(),
            "--epoch",
            "0",
            &work.display().to_string(),
        ],
        true,
    )?;
    let handle = find_mix_add_handle(&cache)?;
    println!("demo: indexed {handle} for mix_add");

    run_cmd(
        &bin,
        &[
            "cas-patch",
            "--cache-dir",
            &cache.display().to_string(),
            "--epoch",
            "0",
            "--target",
            &work.display().to_string(),
            "--handle",
            &handle,
            "--patch-file",
            &patch_bad.display().to_string(),
            "--lock-contracts",
            "--emit-candidate",
            &candidate.display().to_string(),
        ],
        false,
    )?;
    println!("demo: preview bad @fn patch FAIL (expected)");

    let before = read_capped(&work)?;
    run_cmd(
        &bin,
        &[
            "cas-patch",
            "--cache-dir",
            &cache.display().to_string(),
            "--epoch",
            "0",
            "--target",
            &work.display().to_string(),
            "--handle",
            &handle,
            "--patch-file",
            &patch_ok.display().to_string(),
            "--lock-contracts",
            "--emit-candidate",
            &candidate.display().to_string(),
        ],
        true,
    )?;
    let after_preview = read_capped(&work)?;
    if after_preview != before {
        return Err("demo: preview mutated the original .sn file.".to_owned());
    }
    println!("demo: preview good @fn patch PASS; original file intact");

    run_cmd(
        &bin,
        &[
            "cas-patch",
            "--cache-dir",
            &cache.display().to_string(),
            "--epoch",
            "0",
            "--target",
            &work.display().to_string(),
            "--handle",
            &handle,
            "--patch-file",
            &patch_ok.display().to_string(),
            "--lock-contracts",
        ],
        true,
    )?;
    run_check(&bin, &work, true)?;
    println!("demo: repair {handle} and re-check PASS");
    println!("OK: 60-second agent-edit demo completed on probes/blood/main.sn");
    Ok(())
}

fn find_srx_sn(repo_root: &Path) -> Result<PathBuf, String> {
    let exe = format!("srx-sn{}", std::env::consts::EXE_SUFFIX);
    let dbg = repo_root.join("target/debug").join(&exe);
    if is_real_regular_file(&dbg) {
        return Ok(dbg);
    }
    let status = Command::new("cargo")
        .args([
            "build",
            "--manifest-path",
            &repo_root.join("Cargo.toml").display().to_string(),
            "-p",
            "srx-sn",
        ])
        .status()
        .map_err(|e| format!("Failed invoking cargo build -p srx-sn: {e}"))?;
    if !status.success() {
        return Err("Failed building srx-sn binary.".to_owned());
    }
    if is_real_regular_file(&dbg) {
        Ok(dbg)
    } else {
        Err("Built srx-sn binary not found at target/debug/srx-sn.".to_owned())
    }
}

fn find_mix_add_handle(cache: &Path) -> Result<String, String> {
    let leases = cache.join("leases");
    check_safe_ancestors_nofollow(&leases)?;
    if !crate::is_real_dir(&leases) {
        return Err(format!(
            "demo: leases directory '{}' must be a real non-symlink directory.",
            leases.display()
        ));
    }
    let entries = fs::read_dir(&leases).map_err(|e| format!("Failed reading leases: {e}"))?;
    for (idx, entry) in entries.enumerate() {
        if idx >= MAX_LEASE_ENTRIES {
            return Err(format!(
                "demo: leases directory exceeds {MAX_LEASE_ENTRIES} entries."
            ));
        }
        let entry = entry.map_err(|e| format!("Failed reading lease entry: {e}"))?;
        let ft = entry
            .file_type()
            .map_err(|e| format!("Failed inspecting lease entry: {e}"))?;
        if ft.is_symlink() || !ft.is_file() {
            continue;
        }
        let path = entry.path();
        if path.extension().and_then(|s| s.to_str()) != Some("yaml") {
            continue;
        }
        let body = read_capped(&path)?;
        let mut current_handle = None;
        for line in body.lines() {
            let trimmed = line.trim();
            if let Some(rest) = trimmed.strip_prefix("- handle:") {
                current_handle = Some(rest.trim().trim_matches('"').to_owned());
            } else if trimmed == "name: \"mix_add\""
                && let Some(handle) = current_handle
            {
                let valid = handle.len() <= MAX_ERR_TOKEN_BYTES
                    && handle.strip_prefix("@fn:").is_some_and(|digits| {
                        !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
                    });
                if !valid {
                    return Err(format!(
                        "demo: invalid mix_add handle '{}' in CAS sidecar.",
                        sanitize_token(&handle, MAX_ERR_TOKEN_BYTES)
                    ));
                }
                return Ok(handle);
            }
        }
    }
    Err("demo: mix_add handle not found in CAS sidecar.".to_owned())
}

fn run_check(bin: &Path, file: &Path, expect_ok: bool) -> Result<(), String> {
    run_cmd(bin, &["check", &file.display().to_string()], expect_ok).map(|_| ())
}

fn run_cmd(bin: &Path, args: &[&str], expect_ok: bool) -> Result<(), String> {
    let out = Command::new(bin)
        .args(args)
        .output()
        .map_err(|e| format!("Failed spawning srx-sn: {e}"))?;
    if out.status.success() == expect_ok {
        Ok(())
    } else {
        let stderr = String::from_utf8_lossy(&out.stderr);
        let safe_stderr = sanitize_token(&stderr, MAX_STDERR_CHARS);
        Err(format!(
            "srx-sn {} unexpected status {}: {safe_stderr}",
            args.first().copied().unwrap_or("cmd"),
            out.status
        ))
    }
}

fn read_capped(path: &Path) -> Result<String, String> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        check_safe_ancestors_nofollow(parent)?;
    }
    crate::read_regular_utf8_capped(path, MAX_SN_BYTES)
        .map_err(|e| format!("Failed reading '{}': {e}", path.display()))
}

fn write_file(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        check_safe_ancestors_nofollow(parent)?;
    }
    crate::bench::write_atomic_nofollow(path, bytes)
        .map_err(|e| format!("Failed writing '{}': {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    fn unique_dir(label: &str) -> PathBuf {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        std::env::temp_dir().join(format!(
            "sn-xtask-agent-edit-{label}-{}-{nanos}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ))
    }

    #[test]
    fn run_handles_help_and_sanitizes_unknown_subcommands() {
        let root = Path::new(".");
        assert!(run(root, &["--help".to_owned()]).is_ok());
        assert!(run(root, &["--help".to_owned(), "extra".to_owned()]).is_err());
        assert!(run(root, &[]).is_err());
        assert!(run(root, &["agent-edit".to_owned(), "extra".to_owned()]).is_err());

        let err = run(root, &["bad\x1b[31m\u{202E}cmd".to_owned()])
            .err()
            .unwrap_or_default();
        assert!(!err.contains('\x1b'), "raw ESC leaked: {err}");
        assert!(!err.contains("[31m"), "ANSI params leaked: {err}");
        assert!(!err.contains('\u{202E}'), "raw BiDi leaked: {err}");
        assert!(err.contains("badcmd"), "expected stripped token: {err}");
    }

    #[test]
    fn sanitize_token_strips_ansi_c1_vs_and_redacts_split_secrets() {
        let dirty = concat!(
            "\x1b[31mpre\u{009B}2J\x1b]0;title\x07\u{202E}\u{FE0F} ",
            "SRX-PQC-\rSK1:ae_canary ",
            "Bea\x1b[32mrer ae_jwt ",
            "ghp_ae_tok\nline2\ttabbed",
        );
        let clean = sanitize_token(dirty, 256);
        for forbidden in [
            "\x1b",
            "[31m",
            "\u{009B}",
            "title",
            "\u{202E}",
            "\u{FE0F}",
            "\r",
            "\n",
            "\t",
            "ae_canary",
            "ae_jwt",
            "ae_tok",
        ] {
            assert!(
                !clean.contains(forbidden),
                "unexpected {forbidden:?} in {clean:?}"
            );
        }
        assert!(clean.contains("[REDACTED:K-INV-12]"), "{clean:?}");
        assert!(clean.contains("line2 tabbed"), "{clean:?}");

        let multibyte = "é".repeat(20);
        let trunc = sanitize_token(&multibyte, 9);
        assert_eq!(trunc, "é".repeat(4));
    }

    #[test]
    fn find_mix_add_handle_validates_entries_and_blocks_bad_handles() -> Result<(), String> {
        let dir = unique_dir("leases");
        let leases = dir.join("leases");
        ensure_real_dir_nofollow(&leases)?;

        let ok_yaml = "- handle: \"@fn:42\"\n  name: \"mix_add\"\n";
        write_file(&leases.join("ok.yaml"), ok_yaml.as_bytes())?;
        assert_eq!(find_mix_add_handle(&dir)?, "@fn:42");

        for bad_handle in ["--bad", "@fn:0\u{202E}", "@fn:abc", "@fn:", "mix_add"] {
            let bad_yaml = format!("- handle: \"{bad_handle}\"\n  name: \"mix_add\"\n");
            write_file(&leases.join("ok.yaml"), bad_yaml.as_bytes())?;
            assert!(
                find_mix_add_handle(&dir).is_err(),
                "expected rejection for handle {bad_handle:?}"
            );
        }

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let _ = fs::remove_file(leases.join("ok.yaml"));
            let outside = dir.join("outside.yaml");
            write_file(&outside, ok_yaml.as_bytes())?;
            symlink(&outside, leases.join("link.yaml")).map_err(|e| e.to_string())?;
            assert!(find_mix_add_handle(&dir).is_err());

            let link_cache = dir.join("link_cache");
            let real_leases = dir.join("real_leases");
            ensure_real_dir_nofollow(&real_leases)?;
            write_file(&real_leases.join("ok.yaml"), ok_yaml.as_bytes())?;
            ensure_real_dir_nofollow(&link_cache)?;
            symlink(&real_leases, link_cache.join("leases")).map_err(|e| e.to_string())?;
            assert!(find_mix_add_handle(&link_cache).is_err());
        }

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn fs_helpers_reject_symlinks_and_oversized_files() -> Result<(), String> {
        let dir = unique_dir("fs");
        ensure_real_dir_nofollow(&dir)?;

        let file = dir.join("probe.sn");
        write_file(&file, b"ok")?;
        assert!(is_real_regular_file(&file));
        assert_eq!(read_capped(&file)?, "ok");

        let big = dir.join("big.sn");
        let oversized = vec![b'a'; (MAX_SN_BYTES as usize) + 1];
        write_file(&big, &oversized)?;
        assert!(read_capped(&big).is_err());

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let outside = dir.join("outside");
            ensure_real_dir_nofollow(&outside)?;
            let link_dir = dir.join("link_dir");
            symlink(&outside, &link_dir).map_err(|e| e.to_string())?;
            assert!(ensure_real_dir_nofollow(&link_dir.join("nested")).is_err());
            assert!(write_file(&link_dir.join("x.sn"), b"no").is_err());
            assert!(read_capped(&link_dir.join("x.sn")).is_err());

            let link_file = dir.join("link.sn");
            symlink(&file, &link_file).map_err(|e| e.to_string())?;
            assert!(!is_real_regular_file(&link_file));
            assert!(write_file(&link_file, b"no").is_err());
            assert!(read_capped(&link_file).is_err());
        }

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }
}
