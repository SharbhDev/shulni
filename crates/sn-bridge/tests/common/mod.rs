//! Shared `srx-sn` CLI harness helpers for `sn-bridge` integration tests (`ADR-0009`).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

/// Resolves (or builds once) the `srx-sn` CLI binary without a Cargo dep on `srx-sn`.
pub fn srx_sn_bin(repo_root: &Path) -> Result<PathBuf, String> {
    static BIN: OnceLock<PathBuf> = OnceLock::new();
    if let Some(cached) = BIN.get() {
        return Ok(cached.clone());
    }
    let exe_name = format!("srx-sn{}", std::env::consts::EXE_SUFFIX);
    let mut candidates = Vec::new();
    if let Some(env_p) = std::env::var_os("SRX_SN_BIN") {
        let p = PathBuf::from(env_p);
        if p.is_file() {
            let _ = BIN.set(p.clone());
            return Ok(p);
        }
    }
    if let Ok(cur_exe) = std::env::current_exe()
        && let Some(profile_dir) = cur_exe.parent().and_then(Path::parent)
    {
        candidates.push(profile_dir.join(&exe_name));
    }
    candidates.push(repo_root.join("target/debug").join(&exe_name));
    candidates.push(repo_root.join("target/release").join(&exe_name));

    for cand in candidates {
        if cand.is_file() {
            let _ = BIN.set(cand.clone());
            return Ok(cand);
        }
    }

    let status = Command::new("cargo")
        .args(["build", "--manifest-path"])
        .arg(repo_root.join("Cargo.toml"))
        .args(["-p", "srx-sn"])
        .status()
        .map_err(|e| format!("failed invoking cargo build -p srx-sn: {e}"))?;
    if !status.success() {
        return Err("cargo build -p srx-sn failed".to_owned());
    }
    let built = repo_root.join("target/debug").join(&exe_name);
    if !built.is_file() {
        return Err(format!(
            "built srx-sn binary missing at {}",
            built.display()
        ));
    }
    let _ = BIN.set(built.clone());
    Ok(built)
}

/// Runs `srx-sn` with `args`, returning stdout on exit 0 or a formatted error otherwise.
pub fn run_srx_sn(bin: &Path, args: &[&str]) -> Result<String, String> {
    let out = Command::new(bin)
        .args(args)
        .output()
        .map_err(|e| format!("spawn {} {:?}: {e}", bin.display(), args))?;
    if !out.status.success() {
        return Err(format!(
            "srx-sn {:?} failed ({:?}):\nstdout: {}\nstderr: {}",
            args,
            out.status.code(),
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Extracts an unsigned integer field value for `key` from deterministic `srx-sn budget` JSON.
pub fn extract_json_usize(json: &str, key: &str) -> Result<usize, String> {
    let needle = format!("\"{key}\":");
    let start = json
        .find(&needle)
        .ok_or_else(|| format!("JSON missing key '{key}'"))?
        + needle.len();
    let rest = json[start..].trim_start();
    let end = rest
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(rest.len());
    if end == 0 {
        return Err(format!("JSON key '{key}' is not an unsigned integer"));
    }
    rest[..end]
        .parse::<usize>()
        .map_err(|e| format!("failed parsing JSON key '{key}': {e}"))
}

fn unquote_yaml_val(raw: &str) -> String {
    let trimmed = raw.trim();
    trimmed
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .or_else(|| {
            trimmed
                .strip_prefix('\'')
                .and_then(|s| s.strip_suffix('\''))
        })
        .unwrap_or(trimmed)
        .to_owned()
}

fn strip_yaml_comment(raw: &str) -> &str {
    raw.split('#').next().unwrap_or(raw).trim()
}

fn parse_u32_hex_yaml(raw: &str) -> Result<u32, String> {
    let trimmed = strip_yaml_comment(raw);
    let hex = trimmed
        .strip_prefix("0x")
        .or_else(|| trimmed.strip_prefix("0X"))
        .unwrap_or(trimmed);
    u32::from_str_radix(hex, 16).map_err(|e| format!("invalid hex u32 '{trimmed}': {e}"))
}

struct TrapSiteCheck {
    mod_tag_24: u32,
    fn_tag_24: u32,
    local_idx: u8,
    site_id: u32,
    fault_kind: u8,
    fn_name: String,
    body_hash: String,
}

fn finalize_site(site: TrapSiteCheck, seen_site_ids: &mut BTreeSet<u32>) -> Result<(), String> {
    if site.mod_tag_24 == 0 {
        return Err("mod_tag_24 must be non-zero".to_owned());
    }
    if site.fn_tag_24 == 0 {
        return Err("fn_tag_24 must be non-zero".to_owned());
    }
    if site.local_idx < 1 {
        return Err("local_idx must be >= 1".to_owned());
    }
    if site.fault_kind > 11 {
        return Err(format!("fault_kind {} out of range", site.fault_kind));
    }
    if site.fn_name.is_empty() {
        return Err("trap site fn_name missing".to_owned());
    }
    if site.body_hash.is_empty() {
        return Err("trap site body_hash missing".to_owned());
    }
    if !seen_site_ids.insert(site.site_id) {
        return Err(format!("duplicate site_id 0x{:08x}", site.site_id));
    }
    Ok(())
}

/// Validates a `.map.yaml` `schema_version: 2` source map emitted by `srx-sn pkg-emit-c11`.
pub fn validate_source_map_v2_yaml(
    yaml: &str,
    expected_profile: &str,
    expected_trap_sink: &str,
    require_non_empty: bool,
) -> Result<(), String> {
    let mut schema_version: Option<u32> = None;
    let mut profile = String::new();
    let mut trap_sink = String::new();
    let mut in_trap_sites = false;
    let mut current: Option<TrapSiteCheck> = None;
    let mut seen_site_ids = BTreeSet::new();
    let mut site_count = 0usize;

    for raw_line in yaml.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if trimmed == "trap_sites:" {
            in_trap_sites = true;
            continue;
        }
        if !in_trap_sites {
            if let Some(rest) = trimmed.strip_prefix("schema_version:") {
                schema_version = Some(
                    strip_yaml_comment(rest)
                        .parse::<u32>()
                        .map_err(|e| format!("invalid schema_version '{rest}': {e}"))?,
                );
            } else if let Some(rest) = trimmed.strip_prefix("profile:") {
                profile = unquote_yaml_val(rest);
            } else if let Some(rest) = trimmed.strip_prefix("trap_sink:") {
                trap_sink = unquote_yaml_val(rest);
            }
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("- mod_tag_24:") {
            if let Some(prev) = current.take() {
                finalize_site(prev, &mut seen_site_ids)?;
                site_count += 1;
            }
            let mod_tag_24 = strip_yaml_comment(rest)
                .parse::<u32>()
                .map_err(|e| format!("invalid mod_tag_24 '{rest}': {e}"))?;
            current = Some(TrapSiteCheck {
                mod_tag_24,
                fn_tag_24: 0,
                local_idx: 0,
                site_id: 0,
                fault_kind: 0,
                fn_name: String::new(),
                body_hash: String::new(),
            });
            continue;
        }
        let Some(ts) = current.as_mut() else {
            continue;
        };
        if let Some(rest) = trimmed.strip_prefix("fn_tag_24:") {
            ts.fn_tag_24 = strip_yaml_comment(rest)
                .parse::<u32>()
                .map_err(|e| format!("invalid fn_tag_24 '{rest}': {e}"))?;
        } else if let Some(rest) = trimmed.strip_prefix("local_idx:") {
            ts.local_idx = strip_yaml_comment(rest)
                .parse::<u8>()
                .map_err(|e| format!("invalid local_idx '{rest}': {e}"))?;
        } else if let Some(rest) = trimmed.strip_prefix("site_id:") {
            ts.site_id = parse_u32_hex_yaml(rest)?;
        } else if let Some(rest) = trimmed.strip_prefix("fault_kind:") {
            ts.fault_kind = strip_yaml_comment(rest)
                .parse::<u8>()
                .map_err(|e| format!("invalid fault_kind '{rest}': {e}"))?;
        } else if let Some(rest) = trimmed.strip_prefix("fn_name:") {
            ts.fn_name = unquote_yaml_val(rest);
        } else if let Some(rest) = trimmed.strip_prefix("body_hash:") {
            ts.body_hash = unquote_yaml_val(rest);
        }
    }
    if let Some(last) = current.take() {
        finalize_site(last, &mut seen_site_ids)?;
        site_count += 1;
    }

    if schema_version != Some(2) {
        return Err(format!(
            "expected source map schema_version 2, got {schema_version:?}"
        ));
    }
    if profile != expected_profile {
        return Err(format!(
            "expected source map profile '{expected_profile}', got '{profile}'"
        ));
    }
    if trap_sink != expected_trap_sink {
        return Err(format!(
            "expected source map trap_sink '{expected_trap_sink}', got '{trap_sink}'"
        ));
    }
    if require_non_empty && site_count == 0 {
        return Err("expected mapped defense-in-depth trap sites".to_owned());
    }
    Ok(())
}

/// Host C compiler driver convention for `sn-bridge` integration tests.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code)]
pub enum CcDriver {
    GnuClang,
    ClangCl,
    MsvcCl,
}

#[allow(dead_code)]
pub fn detect_cc_driver(bin: &str) -> CcDriver {
    let fname = Path::new(bin)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(bin);
    let fname = fname.rsplit('\\').next().unwrap_or(fname);
    let lower = fname.trim().to_ascii_lowercase();
    if lower == "clang-cl" || lower == "clang-cl.exe" {
        CcDriver::ClangCl
    } else if lower == "cl" || lower == "cl.exe" {
        CcDriver::MsvcCl
    } else {
        CcDriver::GnuClang
    }
}

#[allow(dead_code)]
pub fn detect_c_std() -> Result<&'static str, String> {
    match std::env::var("SRX_SN_C_STD") {
        Ok(v) => match v.trim() {
            "" | "c11" => Ok("c11"),
            "c23" => Ok("c23"),
            "c++23" | "cpp23" => Ok("c++23"),
            other => Err(format!(
                "Invalid SRX_SN_C_STD='{other}'; expected 'c11', 'c23', or 'c++23'."
            )),
        },
        Err(std::env::VarError::NotPresent) => Ok("c11"),
        Err(std::env::VarError::NotUnicode(_)) => Err("Invalid non-UTF-8 SRX_SN_C_STD.".to_owned()),
    }
}

#[allow(dead_code)]
fn is_link_input(path: &Path) -> bool {
    matches!(
        path.extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase)
            .as_deref(),
        Some("o" | "obj" | "a" | "lib" | "so" | "dylib")
    )
}

#[allow(dead_code)]
pub fn detect_c11_cc() -> Option<(String, CcDriver, &'static str)> {
    let c_std = detect_c_std().ok()?;
    if let Ok(explicit) = std::env::var("SRX_SN_CC")
        && !explicit.trim().is_empty()
    {
        let bin = explicit.trim().to_owned();
        let driver = detect_cc_driver(&bin);
        if driver == CcDriver::MsvcCl && c_std == "c23" {
            return None;
        }
        return Some((bin, driver, c_std));
    }
    if cfg!(target_env = "msvc") && Command::new("cl").output().is_ok() && c_std != "c23" {
        return Some(("cl".to_owned(), CcDriver::MsvcCl, c_std));
    }
    let candidates: &[&str] = if c_std == "c++23" {
        &["clang++", "c++", "g++", "clang", "gcc", "cc"]
    } else {
        &["clang", "gcc", "cc"]
    };
    for cand in candidates {
        if Command::new(cand).arg("--version").output().is_ok() {
            return Some(((*cand).to_owned(), CcDriver::GnuClang, c_std));
        }
    }
    None
}

#[allow(dead_code, clippy::too_many_arguments)]
pub fn build_local_cc_cmd(
    cc: &str,
    driver: CcDriver,
    c_std: &str,
    include_dir: &Path,
    sources: &[&Path],
    out: &Path,
    compile_only: bool,
    ubsan: bool,
) -> Command {
    let mut cmd = Command::new(cc);
    let is_cpp23 = c_std == "c++23";
    match driver {
        CcDriver::GnuClang => {
            cmd.args([
                format!("-std={c_std}"),
                "-pedantic-errors".to_owned(),
                "-Wall".to_owned(),
                "-Wextra".to_owned(),
                "-Werror".to_owned(),
            ]);
            if is_cpp23 {
                cmd.args(["-fno-exceptions", "-fno-rtti"]);
            }
            if ubsan && cfg!(unix) {
                cmd.arg("-fsanitize=undefined");
            }
            if compile_only {
                cmd.arg("-c");
            }
            cmd.arg("-I").arg(include_dir);
            let mut in_cpp_mode = false;
            for s in sources {
                if is_cpp23 && !is_link_input(s) {
                    if !in_cpp_mode {
                        cmd.args(["-x", "c++"]);
                        in_cpp_mode = true;
                    }
                    cmd.arg(s);
                } else {
                    if in_cpp_mode {
                        cmd.args(["-x", "none"]);
                        in_cpp_mode = false;
                    }
                    cmd.arg(s);
                }
            }
            cmd.arg("-o").arg(out);
        }
        CcDriver::ClangCl => {
            cmd.arg("/nologo");
            if is_cpp23 {
                cmd.args([
                    "/clang:-std=c++23",
                    "/clang:-pedantic-errors",
                    "/clang:-fno-exceptions",
                    "/clang:-fno-rtti",
                ]);
            } else {
                cmd.args([
                    format!("/clang:-std={c_std}"),
                    "/clang:-pedantic-errors".to_owned(),
                ]);
            }
            cmd.args(["/W4", "/WX", "/fp:strict", "/MT"]);
            if compile_only {
                cmd.arg("/c");
                cmd.arg(format!("/I{}", include_dir.display()));
                for s in sources {
                    if is_cpp23 && !is_link_input(s) {
                        cmd.arg("/Tp");
                    }
                    cmd.arg(s);
                }
                cmd.arg(format!("/Fo:{}", out.display()));
            } else {
                cmd.arg(format!("/I{}", include_dir.display()));
                for s in sources {
                    if is_cpp23 && !is_link_input(s) {
                        cmd.arg("/Tp");
                    }
                    cmd.arg(s);
                }
                if let Some(parent) = out.parent().filter(|p| !p.as_os_str().is_empty()) {
                    cmd.arg(format!("/Fo:{}/", parent.display()));
                }
                cmd.arg(format!("/Fe:{}", out.display()));
            }
        }
        CcDriver::MsvcCl => {
            if is_cpp23 {
                cmd.args([
                    "/nologo",
                    "/std:c++23",
                    "/EHs-c-",
                    "/GR-",
                    "/W4",
                    "/WX",
                    "/permissive-",
                    "/D_HAS_EXCEPTIONS=0",
                ]);
            } else {
                cmd.args(["/nologo", "/std:c11", "/W4", "/WX", "/permissive-"]);
            }
            if compile_only {
                cmd.arg("/c");
                cmd.arg(format!("/I{}", include_dir.display()));
                for s in sources {
                    if is_cpp23 && !is_link_input(s) {
                        cmd.arg("/Tp");
                    }
                    cmd.arg(s);
                }
                cmd.arg(format!("/Fo:{}", out.display()));
            } else {
                cmd.arg(format!("/I{}", include_dir.display()));
                for s in sources {
                    if is_cpp23 && !is_link_input(s) {
                        cmd.arg("/Tp");
                    }
                    cmd.arg(s);
                }
                if let Some(parent) = out.parent().filter(|p| !p.as_os_str().is_empty()) {
                    cmd.arg(format!("/Fo:{}/", parent.display()));
                }
                cmd.arg(format!("/Fe:{}", out.display()));
            }
        }
    }
    cmd
}
