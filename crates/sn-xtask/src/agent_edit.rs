//! 60-second `probes/blood/main.sn` repair demo (`cargo xtask demo agent-edit`).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const MAX_SN_BYTES: u64 = 1024 * 1024;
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
        Some("agent-edit") => {
            if args.len() > 1 {
                return Err("demo agent-edit accepts no extra arguments.".to_owned());
            }
            run_agent_edit(repo_root)
        }
        Some(other) => Err(format!(
            "Unknown demo subcommand '{other}' (expected `agent-edit`)."
        )),
        None => Err("Missing demo subcommand (expected `agent-edit`).".to_owned()),
    }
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

    fs::create_dir_all(&cache).map_err(|e| format!("Failed creating demo scratch: {e}"))?;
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
    if dbg.is_file() {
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
    if dbg.is_file() {
        Ok(dbg)
    } else {
        Err("Built srx-sn binary not found at target/debug/srx-sn.".to_owned())
    }
}

fn find_mix_add_handle(cache: &Path) -> Result<String, String> {
    let leases = cache.join("leases");
    let entries = fs::read_dir(&leases).map_err(|e| format!("Failed reading leases: {e}"))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("Failed reading lease entry: {e}"))?;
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
        Err(format!(
            "srx-sn {} unexpected status {}: {stderr}",
            args.first().copied().unwrap_or("cmd"),
            out.status
        ))
    }
}

fn read_capped(path: &Path) -> Result<String, String> {
    let meta = fs::symlink_metadata(path)
        .map_err(|e| format!("Failed stating '{}': {e}", path.display()))?;
    if meta.file_type().is_symlink() || !meta.file_type().is_file() {
        return Err(format!("'{}' must be a regular file.", path.display()));
    }
    if meta.len() > MAX_SN_BYTES {
        return Err(format!("'{}' exceeds demo size cap.", path.display()));
    }
    fs::read_to_string(path).map_err(|e| format!("Failed reading '{}': {e}", path.display()))
}

fn write_file(path: &Path, bytes: &[u8]) -> Result<(), String> {
    fs::write(path, bytes).map_err(|e| format!("Failed writing '{}': {e}", path.display()))
}
