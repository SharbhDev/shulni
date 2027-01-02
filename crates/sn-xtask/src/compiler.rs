//! Pure-Rust convenience wrapper for offline ISO C11/C23 `stage0_min.c` bootstrap builds (`ADR-0009`, `ADR-0011`).

use crate::cc_driver::{CStd, CcDriver, CcToolchain, CompileOpts};
use crate::compiler_seed::SeedScale;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const STAGE0_EXPORT_ROOTS: &str = "stage0_entry__stage0_includes_subsystem,stage0_entry__stage0_validate_input_bytes,stage0_entry__stage0_validate_c_std,stage0_entry__stage0_status_code,stage0_entry__stage0_ddc_all_match,stage0_entry__stage0_ddc_quorum_ok,stage0_entry__stage0_resolve_backend,stage0_entry__stage0_backend_exit_code";
const MAX_VERSION_LINE_CHARS: usize = 160;
pub(crate) const MAX_DDC_ARTIFACT_BYTES: u64 = 16 * 1024 * 1024;

fn sanitize_arg_for_err(raw: &str) -> String {
    crate::verify::sanitize_stderr_snippet(raw.as_bytes())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CompilerAction {
    Help,
    Build {
        cc: String,
        c_std: CStd,
        out_dir: PathBuf,
        seed: Option<PathBuf>,
        entry: Option<PathBuf>,
    },
    EmitSeed {
        scale: SeedScale,
        out: PathBuf,
    },
    Ddc {
        cc_a: Option<String>,
        cc_b: Option<String>,
        c_std: CStd,
        out_dir: PathBuf,
        receipt: Option<PathBuf>,
        require_distinct: bool,
    },
    StudioWasm {
        out_dir: PathBuf,
        budget_bytes: usize,
    },
    BuildNative {
        cc: Option<String>,
        c_std: CStd,
        out: Option<PathBuf>,
    },
}

const MAX_TOKEN_BYTES: usize = 4_096;

fn validate_token(flag: &str, raw: &str) -> Result<String, String> {
    if raw.trim().is_empty()
        || raw != raw.trim()
        || raw.len() > MAX_TOKEN_BYTES
        || raw.starts_with('-')
        || raw.chars().any(crate::is_control_or_invisible)
    {
        return Err(format!("Invalid {flag} value."));
    }
    Ok(raw.to_owned())
}

fn validate_input_path(flag: &str, raw: &str) -> Result<PathBuf, String> {
    crate::bench::validate_bench_input_path(flag, raw)?;
    Ok(PathBuf::from(raw))
}

fn validate_output_path(flag: &str, raw: &str) -> Result<PathBuf, String> {
    crate::bench::validate_bench_output_path(flag, raw)?;
    Ok(PathBuf::from(raw))
}

pub fn print_usage() {
    println!(
        "Usage: cargo xtask compiler build [--cc <cc>] [--c-std <c11|c23>] [--seed <path>] [--entry <path>] [--out <dir>]"
    );
    println!(
        "  Compile bootstrap/stage0/stage0_min.c with ISO C11/C23 and emit stage2a.c (ADR-0009 Phase 2, ADR-0011)."
    );
    println!("       cargo xtask compiler emit-seed [--scale <core|host|selfhost>] [--out <path>]");
    println!(
        "  Assemble a single-file ISO C11/C23 stage0_min.c seed from DCE-pruned wave4/selfhost (ADR-0009)."
    );
    println!(
        "       cargo xtask compiler ddc [--cc-a <cc>] [--cc-b <cc>] [--c-std <c11|c23>] [--out <dir>] [--receipt <path>] [--require-distinct]"
    );
    println!(
        "  Verify dual-CC Stage 0 seed pruning and Stage 2a -> 2b == 2c SHA-256 DDC (ADR-0009)."
    );
    println!("       cargo xtask compiler studio-wasm [--out <dir>] [--budget-bytes <n>]");
    println!("  Emit DCE-pruned studio_wasm WASM and verify exact exports and budget (ADR-0009).");
    println!(
        "       cargo xtask compiler build-native [--cc <cc>] [--c-std <c11|c23>] [--out <path>]"
    );
    println!(
        "  Build and smoke-test native self-hosted srx-sn from SeedScale::Selfhost (ADR-0009)."
    );
}

fn parse_budget_bytes(raw: &str) -> Result<usize, String> {
    let val = validate_token("--budget-bytes", raw)?;
    if val.is_empty() || !val.bytes().all(|b| b.is_ascii_digit()) {
        return Err(format!(
            "Invalid --budget-bytes '{}' (expected positive integer).",
            sanitize_arg_for_err(&val)
        ));
    }
    let parsed = val.parse::<usize>().map_err(|_| {
        format!(
            "Invalid --budget-bytes '{}' (expected positive integer).",
            sanitize_arg_for_err(&val)
        )
    })?;
    if parsed == 0 {
        return Err("--budget-bytes must be greater than zero.".to_owned());
    }
    Ok(parsed)
}

fn parse_studio_wasm_args(args: &[String]) -> Result<CompilerAction, String> {
    let mut out_dir: Option<PathBuf> = None;
    let mut budget_bytes: Option<usize> = None;
    let mut i = 1usize;
    while i < args.len() {
        let arg = args[i].as_str();
        if let Some(val) = arg.strip_prefix("--out=") {
            if out_dir.is_some() {
                return Err("Duplicate --out flag for `compiler studio-wasm`.".to_owned());
            }
            out_dir = Some(validate_output_path("--out", val)?);
            i += 1;
            continue;
        }
        if let Some(val) = arg.strip_prefix("--budget-bytes=") {
            if budget_bytes.is_some() {
                return Err("Duplicate --budget-bytes flag for `compiler studio-wasm`.".to_owned());
            }
            budget_bytes = Some(parse_budget_bytes(val)?);
            i += 1;
            continue;
        }
        match arg {
            "--out" => {
                if out_dir.is_some() {
                    return Err("Duplicate --out flag for `compiler studio-wasm`.".to_owned());
                }
                let Some(val) = args.get(i + 1) else {
                    return Err("Missing value for --out.".to_owned());
                };
                out_dir = Some(validate_output_path("--out", val)?);
                i += 2;
            }
            "--budget-bytes" => {
                if budget_bytes.is_some() {
                    return Err(
                        "Duplicate --budget-bytes flag for `compiler studio-wasm`.".to_owned()
                    );
                }
                let Some(val) = args.get(i + 1) else {
                    return Err("Missing value for --budget-bytes.".to_owned());
                };
                budget_bytes = Some(parse_budget_bytes(val)?);
                i += 2;
            }
            "-h" | "--help" => {
                if args.len() != 2 {
                    return Err("Unexpected arguments alongside --help.".to_owned());
                }
                return Ok(CompilerAction::Help);
            }
            other => {
                return Err(format!(
                    "Unknown argument '{}' for `compiler studio-wasm`.",
                    sanitize_arg_for_err(other)
                ));
            }
        }
    }
    Ok(CompilerAction::StudioWasm {
        out_dir: out_dir.unwrap_or_else(|| PathBuf::from("target/studio-wasm")),
        budget_bytes: budget_bytes.unwrap_or(crate::studio_wasm::DEFAULT_STUDIO_WASM_BUDGET_BYTES),
    })
}

fn parse_c_std_flag(subcmd: &str, raw: &str) -> Result<CStd, String> {
    let val = validate_token("--c-std", raw)?;
    let parsed = CStd::parse(Some(&val))?;
    if !matches!(parsed, CStd::C11 | CStd::C23) {
        return Err(format!(
            "Invalid --c-std '{}' for `compiler {subcmd}` (expected 'c11' or 'c23').",
            sanitize_arg_for_err(&val)
        ));
    }
    Ok(parsed)
}

fn parse_ddc_args(args: &[String]) -> Result<CompilerAction, String> {
    let mut cc_a: Option<String> = None;
    let mut cc_b: Option<String> = None;
    let mut c_std: Option<CStd> = None;
    let mut out_dir: Option<PathBuf> = None;
    let mut receipt: Option<PathBuf> = None;
    let mut require_distinct = false;
    let mut i = 1usize;
    while i < args.len() {
        let arg = args[i].as_str();
        if let Some(val) = arg.strip_prefix("--cc-a=") {
            if cc_a.is_some() {
                return Err("Duplicate --cc-a flag for `compiler ddc`.".to_owned());
            }
            cc_a = Some(validate_token("--cc-a", val)?);
            i += 1;
            continue;
        }
        if let Some(val) = arg.strip_prefix("--cc-b=") {
            if cc_b.is_some() {
                return Err("Duplicate --cc-b flag for `compiler ddc`.".to_owned());
            }
            cc_b = Some(validate_token("--cc-b", val)?);
            i += 1;
            continue;
        }
        if let Some(val) = arg.strip_prefix("--c-std=") {
            if c_std.is_some() {
                return Err("Duplicate --c-std flag for `compiler ddc`.".to_owned());
            }
            c_std = Some(parse_c_std_flag("ddc", val)?);
            i += 1;
            continue;
        }
        if let Some(val) = arg.strip_prefix("--out=") {
            if out_dir.is_some() {
                return Err("Duplicate --out flag for `compiler ddc`.".to_owned());
            }
            out_dir = Some(validate_output_path("--out", val)?);
            i += 1;
            continue;
        }
        if let Some(val) = arg.strip_prefix("--receipt=") {
            if receipt.is_some() {
                return Err("Duplicate --receipt flag for `compiler ddc`.".to_owned());
            }
            receipt = Some(validate_output_path("--receipt", val)?);
            i += 1;
            continue;
        }
        match arg {
            "--cc-a" => {
                if cc_a.is_some() {
                    return Err("Duplicate --cc-a flag for `compiler ddc`.".to_owned());
                }
                let Some(val) = args.get(i + 1) else {
                    return Err("Missing value for --cc-a.".to_owned());
                };
                cc_a = Some(validate_token("--cc-a", val)?);
                i += 2;
            }
            "--cc-b" => {
                if cc_b.is_some() {
                    return Err("Duplicate --cc-b flag for `compiler ddc`.".to_owned());
                }
                let Some(val) = args.get(i + 1) else {
                    return Err("Missing value for --cc-b.".to_owned());
                };
                cc_b = Some(validate_token("--cc-b", val)?);
                i += 2;
            }
            "--c-std" => {
                if c_std.is_some() {
                    return Err("Duplicate --c-std flag for `compiler ddc`.".to_owned());
                }
                let Some(val) = args.get(i + 1) else {
                    return Err("Missing value for --c-std.".to_owned());
                };
                c_std = Some(parse_c_std_flag("ddc", val)?);
                i += 2;
            }
            "--out" => {
                if out_dir.is_some() {
                    return Err("Duplicate --out flag for `compiler ddc`.".to_owned());
                }
                let Some(val) = args.get(i + 1) else {
                    return Err("Missing value for --out.".to_owned());
                };
                out_dir = Some(validate_output_path("--out", val)?);
                i += 2;
            }
            "--receipt" => {
                if receipt.is_some() {
                    return Err("Duplicate --receipt flag for `compiler ddc`.".to_owned());
                }
                let Some(val) = args.get(i + 1) else {
                    return Err("Missing value for --receipt.".to_owned());
                };
                receipt = Some(validate_output_path("--receipt", val)?);
                i += 2;
            }
            "--require-distinct" => {
                if require_distinct {
                    return Err("Duplicate --require-distinct flag for `compiler ddc`.".to_owned());
                }
                require_distinct = true;
                i += 1;
            }
            "-h" | "--help" => {
                if args.len() != 2 {
                    return Err("Unexpected arguments alongside --help.".to_owned());
                }
                return Ok(CompilerAction::Help);
            }
            other => {
                return Err(format!(
                    "Unknown argument '{}' for `compiler ddc`.",
                    sanitize_arg_for_err(other)
                ));
            }
        }
    }
    Ok(CompilerAction::Ddc {
        cc_a,
        cc_b,
        c_std: c_std.unwrap_or(CStd::C11),
        out_dir: out_dir.unwrap_or_else(|| PathBuf::from("target/ddc")),
        receipt,
        require_distinct,
    })
}

fn parse_seed_scale_flag(raw: &str) -> Result<SeedScale, String> {
    let val = validate_token("--scale", raw)?;
    match val.as_str() {
        "core" => Ok(SeedScale::Core),
        "host" => Ok(SeedScale::Host),
        "selfhost" => Ok(SeedScale::Selfhost),
        other => Err(format!(
            "Invalid --scale '{}' for `compiler emit-seed` (expected 'core', 'host', or 'selfhost').",
            sanitize_arg_for_err(other)
        )),
    }
}

fn parse_emit_seed_args(args: &[String]) -> Result<CompilerAction, String> {
    let mut scale: Option<SeedScale> = None;
    let mut out: Option<PathBuf> = None;
    let mut i = 1usize;
    while i < args.len() {
        let arg = args[i].as_str();
        if let Some(val) = arg.strip_prefix("--scale=") {
            if scale.is_some() {
                return Err("Duplicate --scale flag for `compiler emit-seed`.".to_owned());
            }
            scale = Some(parse_seed_scale_flag(val)?);
            i += 1;
            continue;
        }
        if let Some(val) = arg.strip_prefix("--out=") {
            if out.is_some() {
                return Err("Duplicate --out flag for `compiler emit-seed`.".to_owned());
            }
            out = Some(validate_output_path("--out", val)?);
            i += 1;
            continue;
        }
        match arg {
            "--scale" => {
                if scale.is_some() {
                    return Err("Duplicate --scale flag for `compiler emit-seed`.".to_owned());
                }
                let Some(val) = args.get(i + 1) else {
                    return Err("Missing value for --scale.".to_owned());
                };
                scale = Some(parse_seed_scale_flag(val)?);
                i += 2;
            }
            "--out" => {
                if out.is_some() {
                    return Err("Duplicate --out flag for `compiler emit-seed`.".to_owned());
                }
                let Some(val) = args.get(i + 1) else {
                    return Err("Missing value for --out.".to_owned());
                };
                out = Some(validate_output_path("--out", val)?);
                i += 2;
            }
            "-h" | "--help" => {
                if args.len() != 2 {
                    return Err("Unexpected arguments alongside --help.".to_owned());
                }
                return Ok(CompilerAction::Help);
            }
            other => {
                return Err(format!(
                    "Unknown argument '{}' for `compiler emit-seed`.",
                    sanitize_arg_for_err(other)
                ));
            }
        }
    }
    Ok(CompilerAction::EmitSeed {
        scale: scale.unwrap_or(SeedScale::Core),
        out: out.unwrap_or_else(|| PathBuf::from("target/stage0/stage0_min.c")),
    })
}

fn parse_build_native_args(args: &[String]) -> Result<CompilerAction, String> {
    let mut cc: Option<String> = None;
    let mut c_std: Option<CStd> = None;
    let mut out: Option<PathBuf> = None;
    let mut i = 1usize;
    while i < args.len() {
        let arg = args[i].as_str();
        if let Some(val) = arg.strip_prefix("--cc=") {
            if cc.is_some() {
                return Err("Duplicate --cc flag for `compiler build-native`.".to_owned());
            }
            cc = Some(validate_token("--cc", val)?);
            i += 1;
            continue;
        }
        if let Some(val) = arg.strip_prefix("--c-std=") {
            if c_std.is_some() {
                return Err("Duplicate --c-std flag for `compiler build-native`.".to_owned());
            }
            c_std = Some(parse_c_std_flag("build-native", val)?);
            i += 1;
            continue;
        }
        if let Some(val) = arg.strip_prefix("--out=") {
            if out.is_some() {
                return Err("Duplicate --out flag for `compiler build-native`.".to_owned());
            }
            out = Some(validate_output_path("--out", val)?);
            i += 1;
            continue;
        }
        match arg {
            "--cc" => {
                if cc.is_some() {
                    return Err("Duplicate --cc flag for `compiler build-native`.".to_owned());
                }
                let Some(val) = args.get(i + 1) else {
                    return Err("Missing value for --cc.".to_owned());
                };
                cc = Some(validate_token("--cc", val)?);
                i += 2;
            }
            "--c-std" => {
                if c_std.is_some() {
                    return Err("Duplicate --c-std flag for `compiler build-native`.".to_owned());
                }
                let Some(val) = args.get(i + 1) else {
                    return Err("Missing value for --c-std.".to_owned());
                };
                c_std = Some(parse_c_std_flag("build-native", val)?);
                i += 2;
            }
            "--out" => {
                if out.is_some() {
                    return Err("Duplicate --out flag for `compiler build-native`.".to_owned());
                }
                let Some(val) = args.get(i + 1) else {
                    return Err("Missing value for --out.".to_owned());
                };
                out = Some(validate_output_path("--out", val)?);
                i += 2;
            }
            "-h" | "--help" => {
                if args.len() != 2 {
                    return Err("Unexpected arguments alongside --help.".to_owned());
                }
                return Ok(CompilerAction::Help);
            }
            other => {
                return Err(format!(
                    "Unknown argument '{}' for `compiler build-native`.",
                    sanitize_arg_for_err(other)
                ));
            }
        }
    }
    Ok(CompilerAction::BuildNative {
        cc,
        c_std: c_std.unwrap_or(CStd::C11),
        out,
    })
}

pub fn parse_args(args: &[String]) -> Result<CompilerAction, String> {
    let Some(first) = args.first().map(String::as_str) else {
        return Err(
            "Missing compiler subcommand (expected `build`, `build-native`, `emit-seed`, `ddc`, or `studio-wasm`)."
                .to_owned(),
        );
    };
    if matches!(first, "-h" | "--help" | "help") {
        if args.len() > 1 {
            return Err(format!("Unexpected arguments after '{first}'."));
        }
        return Ok(CompilerAction::Help);
    }
    if first == "emit-seed" {
        return parse_emit_seed_args(args);
    }
    if first == "ddc" {
        return parse_ddc_args(args);
    }
    if first == "studio-wasm" {
        return parse_studio_wasm_args(args);
    }
    if first == "build-native" {
        return parse_build_native_args(args);
    }
    if first != "build" {
        return Err(format!(
            "Unknown compiler subcommand: '{}'.",
            sanitize_arg_for_err(first)
        ));
    }

    let mut cc: Option<String> = None;
    let mut c_std: Option<CStd> = None;
    let mut out_dir: Option<PathBuf> = None;
    let mut seed: Option<PathBuf> = None;
    let mut entry: Option<PathBuf> = None;
    let mut i = 1usize;
    while i < args.len() {
        let arg = args[i].as_str();
        if let Some(val) = arg.strip_prefix("--cc=") {
            if cc.is_some() {
                return Err("Duplicate --cc flag for `compiler build`.".to_owned());
            }
            cc = Some(validate_token("--cc", val)?);
            i += 1;
            continue;
        }
        if let Some(val) = arg.strip_prefix("--c-std=") {
            if c_std.is_some() {
                return Err("Duplicate --c-std flag for `compiler build`.".to_owned());
            }
            c_std = Some(parse_c_std_flag("build", val)?);
            i += 1;
            continue;
        }
        if let Some(val) = arg.strip_prefix("--out=") {
            if out_dir.is_some() {
                return Err("Duplicate --out flag for `compiler build`.".to_owned());
            }
            out_dir = Some(validate_output_path("--out", val)?);
            i += 1;
            continue;
        }
        if let Some(val) = arg.strip_prefix("--seed=") {
            if seed.is_some() {
                return Err("Duplicate --seed flag for `compiler build`.".to_owned());
            }
            seed = Some(validate_input_path("--seed", val)?);
            i += 1;
            continue;
        }
        if let Some(val) = arg.strip_prefix("--entry=") {
            if entry.is_some() {
                return Err("Duplicate --entry flag for `compiler build`.".to_owned());
            }
            entry = Some(validate_input_path("--entry", val)?);
            i += 1;
            continue;
        }
        match arg {
            "--cc" => {
                if cc.is_some() {
                    return Err("Duplicate --cc flag for `compiler build`.".to_owned());
                }
                let Some(val) = args.get(i + 1) else {
                    return Err("Missing value for --cc.".to_owned());
                };
                cc = Some(validate_token("--cc", val)?);
                i += 2;
            }
            "--c-std" => {
                if c_std.is_some() {
                    return Err("Duplicate --c-std flag for `compiler build`.".to_owned());
                }
                let Some(val) = args.get(i + 1) else {
                    return Err("Missing value for --c-std.".to_owned());
                };
                c_std = Some(parse_c_std_flag("build", val)?);
                i += 2;
            }
            "--out" => {
                if out_dir.is_some() {
                    return Err("Duplicate --out flag for `compiler build`.".to_owned());
                }
                let Some(val) = args.get(i + 1) else {
                    return Err("Missing value for --out.".to_owned());
                };
                out_dir = Some(validate_output_path("--out", val)?);
                i += 2;
            }
            "--seed" => {
                if seed.is_some() {
                    return Err("Duplicate --seed flag for `compiler build`.".to_owned());
                }
                let Some(val) = args.get(i + 1) else {
                    return Err("Missing value for --seed.".to_owned());
                };
                seed = Some(validate_input_path("--seed", val)?);
                i += 2;
            }
            "--entry" => {
                if entry.is_some() {
                    return Err("Duplicate --entry flag for `compiler build`.".to_owned());
                }
                let Some(val) = args.get(i + 1) else {
                    return Err("Missing value for --entry.".to_owned());
                };
                entry = Some(validate_input_path("--entry", val)?);
                i += 2;
            }
            "-h" | "--help" => {
                if args.len() != 2 {
                    return Err("Unexpected arguments alongside --help.".to_owned());
                }
                return Ok(CompilerAction::Help);
            }
            other => {
                return Err(format!(
                    "Unknown argument '{}' for `compiler build`.",
                    sanitize_arg_for_err(other)
                ));
            }
        }
    }

    Ok(CompilerAction::Build {
        cc: cc.unwrap_or_else(|| "cc".to_owned()),
        c_std: c_std.unwrap_or(CStd::C11),
        out_dir: out_dir.unwrap_or_else(|| PathBuf::from("target/bootstrap")),
        seed,
        entry,
    })
}

pub(crate) fn is_regular_non_symlink(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .is_ok_and(|m| !crate::is_symlink_or_reparse(&m) && m.file_type().is_file())
}

pub(crate) fn reject_symlink_ancestors(dir: &Path) -> Result<(), String> {
    crate::reject_symlink_ancestors(dir)
}

pub(crate) fn reject_symlink_output_target(path: &Path) -> Result<(), String> {
    crate::reject_symlink_or_nonfile(path)
}

fn sanitize_compiler_version_line(raw: &[u8]) -> String {
    let text = String::from_utf8_lossy(raw);
    let line = text.lines().next().unwrap_or("").trim();
    crate::scrub_terminal_text(line, MAX_VERSION_LINE_CHARS * 4, false)
        .chars()
        .filter(|&c| !matches!(c, '\n' | '\t') && !crate::is_control_or_invisible(c))
        .take(MAX_VERSION_LINE_CHARS)
        .collect()
}

fn query_compiler_version(tc: &CcToolchain) -> String {
    let flag = if matches!(tc.driver, CcDriver::MsvcCl | CcDriver::ClangCl) {
        "/?"
    } else {
        "--version"
    };
    let Ok(out) = Command::new(&tc.bin).arg(flag).output() else {
        return String::new();
    };
    if !out.status.success() && !matches!(tc.driver, CcDriver::MsvcCl | CcDriver::ClangCl) {
        return String::new();
    }
    let raw = if !out.stdout.is_empty() {
        out.stdout
    } else {
        out.stderr
    };
    sanitize_compiler_version_line(&raw)
}

fn toolchains_are_distinct(bin_a: &str, ver_a: &str, bin_b: &str, ver_b: &str) -> bool {
    let norm_a = ver_a.trim();
    let norm_b = ver_b.trim();
    bin_a != bin_b && !norm_a.is_empty() && !norm_b.is_empty() && norm_a != norm_b
}

pub(crate) fn run_checked_cmd(cmd: &mut Command, label: &str) -> Result<(), String> {
    let out = cmd
        .output()
        .map_err(|e| format!("Failed spawning {label}: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "{label} failed ({:?}): {}",
            out.status.code(),
            crate::verify::sanitize_stderr_snippet(&out.stderr)
        ));
    }
    Ok(())
}

pub(crate) fn compile_with_tc(
    tc: &CcToolchain,
    include_dir: &Path,
    sources: &[&Path],
    output: &Path,
    label: &str,
) -> Result<(), String> {
    reject_symlink_output_target(output)?;
    let mut cmd = tc.build_command(&[include_dir], sources, output, &CompileOpts::default())?;
    run_checked_cmd(&mut cmd, label)
}

pub(crate) fn compile_standalone_with_tc(
    tc: &CcToolchain,
    source: &Path,
    output: &Path,
    opt: &str,
    label: &str,
) -> Result<(), String> {
    reject_symlink_output_target(output)?;
    let extra_flags: &[&str] = if tc.driver == CcDriver::MsvcCl {
        &["/wd4244"]
    } else {
        &[]
    };
    let opts = CompileOpts {
        opt,
        extra_flags,
        ..CompileOpts::default()
    };
    let mut cmd = tc.build_command(&[], &[source], output, &opts)?;
    run_checked_cmd(&mut cmd, label)
}

fn resolve_ddc_toolchains(
    cc_a: Option<&str>,
    cc_b: Option<&str>,
    c_std: CStd,
    require_distinct: bool,
) -> Result<(CcToolchain, CcToolchain, bool), String> {
    let tc_a = match cc_a {
        Some(bin) => CcToolchain::from_parts(bin.to_owned(), c_std)?,
        None => {
            let detected =
                CcToolchain::detect()?.ok_or("No C compiler detected for compiler ddc.")?;
            CcToolchain::from_parts(detected.bin, c_std)?
        }
    };
    let tc_b = match cc_b {
        Some(bin) => CcToolchain::from_parts(bin.to_owned(), c_std)?,
        None => {
            let alt = if tc_a.bin.to_ascii_lowercase().contains("clang") {
                "gcc"
            } else {
                "clang"
            };
            if Command::new(alt)
                .arg("--version")
                .output()
                .is_ok_and(|o| o.status.success())
            {
                CcToolchain::from_parts(alt.to_owned(), c_std)?
            } else {
                tc_a.clone()
            }
        }
    };
    let ver_a = query_compiler_version(&tc_a);
    let ver_b = query_compiler_version(&tc_b);
    let distinct = toolchains_are_distinct(&tc_a.bin, &ver_a, &tc_b.bin, &ver_b);
    if require_distinct && !distinct {
        return Err(format!(
            "Distinct C compilers required (--require-distinct), but '{}' and '{}' resolved to the same toolchain.",
            tc_a.bin, tc_b.bin
        ));
    }
    Ok((tc_a, tc_b, distinct))
}

pub(crate) fn exe_name(stem: &str) -> String {
    format!("{stem}{}", std::env::consts::EXE_SUFFIX)
}

fn seed_driver_c_source() -> &'static str {
    concat!(
        "#include \"srx_sn_compiler.h\"\n",
        "int main(void) {\n",
        "    if (!sn_stage0_entry__stage0_includes_subsystem(SRX_STAGE0_ENTRY__STAGE0SUBSYSTEM_STAGE0_ENTRY__SUBLEX)) return 1;\n",
        "    if (sn_stage0_entry__stage0_includes_subsystem(SRX_STAGE0_ENTRY__STAGE0SUBSYSTEM_STAGE0_ENTRY__SUBLSP)) return 2;\n",
        "    if (sn_stage0_entry__stage0_status_code(sn_stage0_entry__stage0_validate_input_bytes(0u)) != 1u) return 3;\n",
        "    if (sn_stage0_entry__stage0_status_code(sn_stage0_entry__stage0_validate_c_std(11u)) != 0u) return 4;\n",
        "    if (sn_stage0_entry__stage0_status_code(sn_stage0_entry__stage0_validate_c_std(23u)) != 0u) return 5;\n",
        "    if (!sn_stage0_entry__stage0_ddc_all_match(1u, 2u, 1u, 2u, 1u, 2u)) return 6;\n",
        "    if (!sn_stage0_entry__stage0_ddc_quorum_ok(1u, 2u, 1u, 2u, 3u, 4u)) return 7;\n",
        "    if (sn_stage0_entry__stage0_backend_exit_code(sn_stage0_entry__stage0_resolve_backend(1u, 1u)) != 4u) return 8;\n",
        "    return 0;\n",
        "}\n",
    )
}

fn validate_ddc_inputs(repo_root: &Path) -> Result<(PathBuf, PathBuf, PathBuf), String> {
    let compiler_manifest = repo_root.join("compiler/srx-sn/sn.toml");
    let lexer_sn = repo_root.join("wave4/stage2/lexer.sn");
    let driver_c = repo_root.join("wave4/stage2/stage2_driver.c");
    for (label, path) in [
        ("compiler manifest", &compiler_manifest),
        ("Stage 2 lexer source", &lexer_sn),
        ("Stage 2 driver source", &driver_c),
    ] {
        if !is_regular_non_symlink(path) {
            return Err(format!(
                "Missing or symlinked {label} '{}' for `compiler ddc`.",
                path.display()
            ));
        }
    }
    Ok((compiler_manifest, lexer_sn, driver_c))
}

fn run_ddc(
    repo_root: &Path,
    cc_a: Option<&str>,
    cc_b: Option<&str>,
    c_std: CStd,
    out_dir: &Path,
    receipt: Option<&Path>,
    require_distinct: bool,
) -> Result<(), String> {
    let out_abs = if out_dir.is_absolute() {
        out_dir.to_path_buf()
    } else {
        repo_root.join(out_dir)
    };
    let receipt_abs = receipt.map(|p| {
        if p.is_absolute() {
            p.to_path_buf()
        } else {
            repo_root.join(p)
        }
    });
    reject_symlink_ancestors(&out_abs)?;
    if let Some(ref rpath) = receipt_abs {
        if let Some(parent) = rpath.parent().filter(|p| !p.as_os_str().is_empty()) {
            reject_symlink_ancestors(parent)?;
        }
        reject_symlink_output_target(rpath)?;
    }

    let (compiler_manifest, lexer_sn, driver_c) = validate_ddc_inputs(repo_root)?;
    let (tc_a, tc_b, distinct) = resolve_ddc_toolchains(cc_a, cc_b, c_std, require_distinct)?;
    let srx_sn = crate::verify::resolve_srx_sn_for_probe(repo_root)?;

    let seed_dir = out_abs.join("stage0_seed");
    let seed_abi = seed_dir.join("abi");
    let s2a_dir = out_abs.join("stage2a");
    let s2a_abi = s2a_dir.join("abi");
    let s2b_a_dir = out_abs.join("stage2b_a");
    let s2b_a_abi = s2b_a_dir.join("abi");
    let s2b_b_dir = out_abs.join("stage2b_b");
    let s2b_b_abi = s2b_b_dir.join("abi");
    let s2c_a_dir = out_abs.join("stage2c_a");
    let s2c_a_abi = s2c_a_dir.join("abi");
    let s2c_b_dir = out_abs.join("stage2c_b");
    let s2c_b_abi = s2c_b_dir.join("abi");
    for d in [
        &seed_abi, &s2a_abi, &s2b_a_abi, &s2b_b_abi, &s2c_a_abi, &s2c_b_abi,
    ] {
        crate::ensure_safe_dir_nofollow(d)?;
    }

    // Check 1: DCE-pruned compiler/srx-sn stage0_entry seed on both toolchains.
    let seed_c = seed_dir.join("srx_sn_compiler.c");
    reject_symlink_output_target(&seed_c)?;
    run_checked_cmd(
        Command::new(&srx_sn)
            .args([
                "pkg-emit-c11",
                "--profile",
                "host",
                "--locked",
                "--export-roots",
                STAGE0_EXPORT_ROOTS,
                "--out-dir",
            ])
            .arg(&seed_dir)
            .arg("--abi-dir")
            .arg(&seed_abi)
            .arg(&compiler_manifest),
        "srx-sn pkg-emit-c11 stage0_entry",
    )?;
    let seed_c_bytes = crate::read_regular_bytes_capped(&seed_c, MAX_DDC_ARTIFACT_BYTES)
        .map_err(|e| format!("Failed reading '{}': {e}", seed_c.display()))?;
    let seed_c_text = String::from_utf8_lossy(&seed_c_bytes);
    let stage0_pruned_loc = seed_c_text.lines().count();
    let stage0_pruned_c_sha256 = crate::sha256::sha256_hex(&seed_c_bytes);

    let seed_driver = seed_dir.join("seed_driver.c");
    reject_symlink_output_target(&seed_driver)?;
    crate::write_atomic_nofollow(&seed_driver, seed_driver_c_source().as_bytes())?;

    let seed_bin_a = seed_dir.join(exe_name("seed_a"));
    let seed_bin_b = seed_dir.join(exe_name("seed_b"));
    compile_with_tc(
        &tc_a,
        &seed_abi,
        &[&seed_c, &seed_driver],
        &seed_bin_a,
        "compile stage0_seed (cc_a)",
    )?;
    compile_with_tc(
        &tc_b,
        &seed_abi,
        &[&seed_c, &seed_driver],
        &seed_bin_b,
        "compile stage0_seed (cc_b)",
    )?;
    run_checked_cmd(&mut Command::new(&seed_bin_a), "run stage0_seed (cc_a)")?;
    run_checked_cmd(&mut Command::new(&seed_bin_b), "run stage0_seed (cc_b)")?;

    // Check 2: Two-stage multi-CC DDC (Stage 2a -> Stage 2b -> Stage 2c) on wave4/stage2/lexer.sn.
    let s2a_c = s2a_dir.join("lexer.c");
    let s2a_h = s2a_abi.join("lexer.h");
    reject_symlink_output_target(&s2a_c)?;
    reject_symlink_output_target(&s2a_h)?;
    run_checked_cmd(
        Command::new(&srx_sn)
            .args(["emit-c11", "--out-dir"])
            .arg(&s2a_dir)
            .arg("--abi-dir")
            .arg(&s2a_abi)
            .arg(&lexer_sn),
        "srx-sn emit-c11 lexer.sn",
    )?;
    let s2a_bin_a = s2a_dir.join(exe_name("stage2a_a"));
    let s2a_bin_b = s2a_dir.join(exe_name("stage2a_b"));
    compile_with_tc(
        &tc_a,
        &s2a_abi,
        &[&s2a_c, &driver_c],
        &s2a_bin_a,
        "compile stage2a (cc_a)",
    )?;
    compile_with_tc(
        &tc_b,
        &s2a_abi,
        &[&s2a_c, &driver_c],
        &s2a_bin_b,
        "compile stage2a (cc_b)",
    )?;
    run_checked_cmd(
        Command::new(&s2a_bin_a).arg("--self-test"),
        "stage2a_a --self-test",
    )?;
    run_checked_cmd(
        Command::new(&s2a_bin_b).arg("--self-test"),
        "stage2a_b --self-test",
    )?;

    let s2b_a_c = s2b_a_dir.join("lexer.c");
    let s2b_a_h = s2b_a_abi.join("lexer.h");
    let s2b_b_c = s2b_b_dir.join("lexer.c");
    let s2b_b_h = s2b_b_abi.join("lexer.h");
    for out_path in [&s2b_a_c, &s2b_a_h, &s2b_b_c, &s2b_b_h] {
        reject_symlink_output_target(out_path)?;
    }
    run_checked_cmd(
        Command::new(&s2a_bin_a)
            .arg("--bootstrap-emit")
            .arg(&lexer_sn)
            .arg(&s2a_c)
            .arg(&s2a_h)
            .arg(&s2b_a_c)
            .arg(&s2b_a_h),
        "stage2a_a --bootstrap-emit",
    )?;
    run_checked_cmd(
        Command::new(&s2a_bin_b)
            .arg("--bootstrap-emit")
            .arg(&lexer_sn)
            .arg(&s2a_c)
            .arg(&s2a_h)
            .arg(&s2b_b_c)
            .arg(&s2b_b_h),
        "stage2a_b --bootstrap-emit",
    )?;

    let s2b_bin_a = s2b_a_dir.join(exe_name("stage2b_a"));
    let s2b_bin_b = s2b_b_dir.join(exe_name("stage2b_b"));
    compile_with_tc(
        &tc_a,
        &s2b_a_abi,
        &[&s2b_a_c, &driver_c],
        &s2b_bin_a,
        "compile stage2b (cc_a)",
    )?;
    compile_with_tc(
        &tc_b,
        &s2b_b_abi,
        &[&s2b_b_c, &driver_c],
        &s2b_bin_b,
        "compile stage2b (cc_b)",
    )?;

    let s2c_a_c = s2c_a_dir.join("lexer.c");
    let s2c_a_h = s2c_a_abi.join("lexer.h");
    let s2c_b_c = s2c_b_dir.join("lexer.c");
    let s2c_b_h = s2c_b_abi.join("lexer.h");
    for out_path in [&s2c_a_c, &s2c_a_h, &s2c_b_c, &s2c_b_h] {
        reject_symlink_output_target(out_path)?;
    }
    run_checked_cmd(
        Command::new(&s2b_bin_a)
            .arg("--bootstrap-emit")
            .arg(&lexer_sn)
            .arg(&s2b_a_c)
            .arg(&s2b_a_h)
            .arg(&s2c_a_c)
            .arg(&s2c_a_h),
        "stage2b_a --bootstrap-emit",
    )?;
    run_checked_cmd(
        Command::new(&s2b_bin_b)
            .arg("--bootstrap-emit")
            .arg(&lexer_sn)
            .arg(&s2b_b_c)
            .arg(&s2b_b_h)
            .arg(&s2c_b_c)
            .arg(&s2c_b_h),
        "stage2b_b --bootstrap-emit",
    )?;

    let hash_file = |p: &Path| -> Result<String, String> {
        let bytes = crate::read_regular_bytes_capped(p, MAX_DDC_ARTIFACT_BYTES)
            .map_err(|e| format!("Failed reading '{}': {e}", p.display()))?;
        Ok(crate::sha256::sha256_hex(&bytes))
    };
    let h_2b_a_c = hash_file(&s2b_a_c)?;
    let h_2b_b_c = hash_file(&s2b_b_c)?;
    let h_2c_a_c = hash_file(&s2c_a_c)?;
    let h_2c_b_c = hash_file(&s2c_b_c)?;
    if h_2b_a_c != h_2b_b_c || h_2b_a_c != h_2c_a_c || h_2b_a_c != h_2c_b_c {
        return Err(format!(
            "Multi-CC DDC C mismatch: 2b_a={h_2b_a_c} 2b_b={h_2b_b_c} 2c_a={h_2c_a_c} 2c_b={h_2c_b_c}"
        ));
    }
    let h_2b_a_h = hash_file(&s2b_a_h)?;
    let h_2b_b_h = hash_file(&s2b_b_h)?;
    let h_2c_a_h = hash_file(&s2c_a_h)?;
    let h_2c_b_h = hash_file(&s2c_b_h)?;
    if h_2b_a_h != h_2b_b_h || h_2b_a_h != h_2c_a_h || h_2b_a_h != h_2c_b_h {
        return Err(format!(
            "Multi-CC DDC H mismatch: 2b_a={h_2b_a_h} 2b_b={h_2b_b_h} 2c_a={h_2c_a_h} 2c_b={h_2c_b_h}"
        ));
    }

    let stage2_core_math_c_sha256 =
        crate::compiler_ddc::run_stage2_core_ddc(repo_root, &srx_sn, &tc_a, &tc_b, &out_abs)?;
    let seed_report = crate::compiler_seed::verify_single_file_seed_ddc(
        repo_root,
        &srx_sn,
        &tc_a,
        &tc_b,
        &out_abs,
        &stage2_core_math_c_sha256,
    )?;

    let receipt_text = format!(
        "ddc_schema_version=1\nc_std={}\ncc_a={}\ncc_b={}\ndistinct_compilers={}\nstage0_pruned_loc={}\nstage0_pruned_c_sha256={}\nstage2b_c_sha256={}\nstage2b_h_sha256={}\nstage2_core_math_c_sha256={}\nstage0_min_seed_loc={}\nstage0_min_seed_sha256={}\nstage0_host_lpce_c_sha256={}\nstage0_host_compiler_pkg_c_sha256={}\nstage0_selfhost_seed_loc={}\nstage0_selfhost_seed_sha256={}\nstage2b_fixed_point_c_sha256={}\nstage0_host_tools_sn_verify_c_sha256={}\nstage0_host_stdlib_sn_bridge_c_sha256={}\nstatus=PASS\n",
        c_std.as_str(),
        tc_a.bin,
        tc_b.bin,
        distinct,
        stage0_pruned_loc,
        stage0_pruned_c_sha256,
        h_2b_a_c,
        h_2b_a_h,
        stage2_core_math_c_sha256,
        seed_report.artifact.loc,
        seed_report.artifact.sha256,
        seed_report.lpce_c_sha256,
        seed_report.compiler_pkg_c_sha256,
        seed_report.selfhost.selfhost_seed_loc,
        seed_report.selfhost.selfhost_seed_sha256,
        seed_report.selfhost.stage2b_fixed_point_c_sha256,
        seed_report.selfhost.tools_sn_verify_c_sha256,
        seed_report.selfhost.stdlib_sn_bridge_c_sha256,
    );
    if let Some(ref rpath) = receipt_abs {
        if let Some(parent) = rpath.parent().filter(|p| !p.as_os_str().is_empty()) {
            crate::ensure_safe_dir_nofollow(parent)?;
        }
        reject_symlink_output_target(rpath)?;
        crate::write_atomic_nofollow(rpath, receipt_text.as_bytes())?;
    }
    print!("{receipt_text}");
    Ok(())
}

pub fn run(repo_root: &Path, raw_args: &[String]) -> Result<(), String> {
    match parse_args(raw_args)? {
        CompilerAction::Help => {
            print_usage();
            Ok(())
        }
        CompilerAction::Ddc {
            cc_a,
            cc_b,
            c_std,
            out_dir,
            receipt,
            require_distinct,
        } => run_ddc(
            repo_root,
            cc_a.as_deref(),
            cc_b.as_deref(),
            c_std,
            &out_dir,
            receipt.as_deref(),
            require_distinct,
        ),
        CompilerAction::StudioWasm {
            out_dir,
            budget_bytes,
        } => crate::studio_wasm::run_studio_wasm(repo_root, &out_dir, budget_bytes),
        CompilerAction::EmitSeed { scale, out } => {
            crate::compiler_seed::run_emit_seed(repo_root, &out, scale)
        }
        CompilerAction::BuildNative { cc, c_std, out } => {
            let bin = crate::compiler_native::build_native_compiler(
                repo_root,
                cc.as_deref(),
                c_std,
                out.as_deref(),
            )?;
            println!("Built and smoke-tested '{}'.", bin.display());
            Ok(())
        }
        CompilerAction::Build {
            cc,
            c_std,
            out_dir,
            seed,
            entry,
        } => {
            let default_entry = entry.is_none();
            let seed = match seed {
                Some(p) if p.is_absolute() => p,
                Some(p) => repo_root.join(p),
                None => repo_root.join("bootstrap/stage0/stage0_min.c"),
            };
            let entry = match entry {
                Some(p) if p.is_absolute() => p,
                Some(p) => repo_root.join(p),
                None => repo_root.join("compiler/srx-sn/src/main.sn"),
            };
            if let Some(parent) = seed.parent().filter(|p| !p.as_os_str().is_empty()) {
                reject_symlink_ancestors(parent)?;
            }
            if let Some(parent) = entry.parent().filter(|p| !p.as_os_str().is_empty()) {
                reject_symlink_ancestors(parent)?;
            }
            if !is_regular_non_symlink(&seed) {
                return Err(format!(
                    "Missing Phase 2 seed '{}' (ADR-0009).",
                    seed.display()
                ));
            }
            if !is_regular_non_symlink(&entry) {
                return Err(format!(
                    "Missing Phase 2 compiler entry '{}' (ADR-0009).",
                    entry.display()
                ));
            }
            let out_abs = if out_dir.is_absolute() {
                out_dir
            } else {
                repo_root.join(out_dir)
            };
            crate::ensure_safe_dir_nofollow(&out_abs)?;

            let stage1_bin = out_abs.join(exe_name("stage1_min"));
            let stage2a_c = out_abs.join("stage2a.c");
            reject_symlink_output_target(&stage1_bin)?;
            reject_symlink_output_target(&stage2a_c)?;

            let tc = CcToolchain::from_parts(cc, c_std)?;
            let mut compile_cmd = tc.build_command(
                &[],
                &[&seed],
                &stage1_bin,
                &CompileOpts {
                    opt: "-O2",
                    ..CompileOpts::default()
                },
            )?;
            run_checked_cmd(&mut compile_cmd, "compile stage0_min.c")?;

            let emit_cmd = if c_std == CStd::C23 {
                "emit-c23"
            } else {
                "emit-c11"
            };
            let emit_input = if default_entry
                && crate::compiler_seed_scale::can_bundle_compiler_pkg(repo_root)
            {
                let bundle_path = out_abs.join("compiler_bundle.sn");
                reject_symlink_output_target(&bundle_path)?;
                let bundle_src =
                    crate::compiler_seed_scale::bundle_compiler_srx_sn_package(repo_root)?;
                crate::write_atomic_nofollow(&bundle_path, bundle_src.as_bytes())?;
                bundle_path
            } else {
                entry
            };
            let mut emit = Command::new(&stage1_bin);
            emit.arg(emit_cmd)
                .arg(&emit_input)
                .arg("-o")
                .arg(&stage2a_c);
            run_checked_cmd(&mut emit, &format!("stage1_min {emit_cmd}"))?;
            println!(
                "Built '{}' ({}) and emitted '{}'.",
                stage1_bin.display(),
                c_std.as_str(),
                stage2a_c.display()
            );
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{CompilerAction, parse_args, run};
    use std::path::PathBuf;

    fn strs(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn parses_compiler_build_args_and_rejects_bad_flags() {
        use crate::cc_driver::CStd;
        assert_eq!(parse_args(&strs(&["--help"])), Ok(CompilerAction::Help));
        assert_eq!(
            parse_args(&strs(&["build"])),
            Ok(CompilerAction::Build {
                cc: "cc".to_owned(),
                c_std: CStd::C11,
                out_dir: PathBuf::from("target/bootstrap"),
                seed: None,
                entry: None,
            })
        );
        assert_eq!(
            parse_args(&strs(&[
                "build", "--cc", "clang", "--c-std", "c23", "--out", "out_dir"
            ])),
            Ok(CompilerAction::Build {
                cc: "clang".to_owned(),
                c_std: CStd::C23,
                out_dir: PathBuf::from("out_dir"),
                seed: None,
                entry: None,
            })
        );
        assert_eq!(
            parse_args(&strs(&[
                "build",
                "--cc=gcc-15",
                "--c-std=c11",
                "--out=bdir"
            ])),
            Ok(CompilerAction::Build {
                cc: "gcc-15".to_owned(),
                c_std: CStd::C11,
                out_dir: PathBuf::from("bdir"),
                seed: None,
                entry: None,
            })
        );
        assert_eq!(
            parse_args(&strs(&[
                "build",
                "--seed",
                "target/s0.c",
                "--entry=stdlib/sn-base/src/math.sn"
            ])),
            Ok(CompilerAction::Build {
                cc: "cc".to_owned(),
                c_std: CStd::C11,
                out_dir: PathBuf::from("target/bootstrap"),
                seed: Some(PathBuf::from("target/s0.c")),
                entry: Some(PathBuf::from("stdlib/sn-base/src/math.sn")),
            })
        );
        assert!(parse_args(&strs(&["build", "--seed", "a", "--seed=b"])).is_err());
        assert!(parse_args(&strs(&["build", "--entry", "a", "--entry=b"])).is_err());
        assert!(parse_args(&strs(&["build", "--seed"])).is_err());
        assert!(parse_args(&strs(&["build", "--entry"])).is_err());
        assert!(parse_args(&strs(&["build", "--seed", "-bad"])).is_err());
        assert!(parse_args(&strs(&["build", "--entry", "-bad"])).is_err());
        assert!(parse_args(&[]).is_err());
        assert!(parse_args(&strs(&["unknown"])).is_err());
        assert!(parse_args(&strs(&["build", "--cc"])).is_err());
        assert!(parse_args(&strs(&["build", "--c-std"])).is_err());
        assert!(parse_args(&strs(&["build", "--c-std=c++23"])).is_err());
        assert!(parse_args(&strs(&["build", "--c-std=c11", "--c-std", "c23"])).is_err());
        assert!(parse_args(&strs(&["build", "--cc", "bad\u{202E}"])).is_err());
        assert!(parse_args(&strs(&["build", "--cc", "   "])).is_err());
        assert!(parse_args(&strs(&["build", "--out", "   "])).is_err());
        assert!(parse_args(&strs(&["build", "--cc", "bad\u{3164}"])).is_err());
        assert!(parse_args(&strs(&["build", "--out", "bad\u{3164}"])).is_err());
        let oversized = "a".repeat(super::MAX_TOKEN_BYTES + 1);
        assert!(parse_args(&strs(&["build", "--cc", &oversized])).is_err());
        assert!(parse_args(&strs(&["build", "--out", &oversized])).is_err());
        assert!(parse_args(&strs(&["build", "--cc=gcc", "--cc", "clang"])).is_err());
        assert!(parse_args(&strs(&["build", "--out", "-bad"])).is_err());
    }

    #[test]
    fn compiler_build_offline_mock_seed_emits_stage2a() -> Result<(), String> {
        use std::fs;
        use std::time::{SystemTime, UNIX_EPOCH};

        let Some(tc) = crate::cc_driver::CcToolchain::detect()? else {
            return Ok(());
        };
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "sn-xtask-compiler-offline-{}-{nanos}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        let seed_dir = dir.join("bootstrap/stage0");
        let entry_dir = dir.join("compiler/srx-sn/src");
        let out_dir = dir.join("out");
        fs::create_dir_all(&seed_dir).map_err(|e| e.to_string())?;
        fs::create_dir_all(&entry_dir).map_err(|e| e.to_string())?;
        let mock_seed = concat!(
            "#include <stdio.h>\n",
            "#include <string.h>\n",
            "int main(int argc, char **argv) {\n",
            "    FILE *fp;\n",
            "    if (argc != 5) return 1;\n",
            "    if (strcmp(argv[1], \"emit-c11\") != 0) return 2;\n",
            "    if (strcmp(argv[3], \"-o\") != 0) return 3;\n",
            "    fp = fopen(argv[4], \"wb\");\n",
            "    if (!fp) return 4;\n",
            "    if (fputs(\"/* mock stage2a */\\nint main(void) { return 0; }\\n\", fp) == EOF) {\n",
            "        fclose(fp);\n",
            "        return 5;\n",
            "    }\n",
            "    return fclose(fp) == 0 ? 0 : 6;\n",
            "}\n",
        );
        fs::write(seed_dir.join("stage0_min.c"), mock_seed.as_bytes())
            .map_err(|e| e.to_string())?;
        fs::write(entry_dir.join("main.sn"), b"fn main() -> U64 { 0 }\n")
            .map_err(|e| e.to_string())?;

        let out_str = out_dir.display().to_string();
        run(
            &dir,
            &strs(&[
                "build", "--cc", &tc.bin, "--c-std", "c11", "--out", &out_str,
            ]),
        )?;

        let stage1_bin = out_dir.join(super::exe_name("stage1_min"));
        let stage2a_c = out_dir.join("stage2a.c");
        assert!(super::is_regular_non_symlink(&stage1_bin));
        assert!(super::is_regular_non_symlink(&stage2a_c));
        let content = fs::read_to_string(&stage2a_c).map_err(|e| e.to_string())?;
        assert!(
            content.contains("/* mock stage2a */"),
            "unexpected stage2a.c content: {content}"
        );

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn compiler_build_rejects_symlink_out_ancestor_and_output_target() -> Result<(), String> {
        use std::fs;
        use std::os::unix::fs::symlink;

        let dir =
            std::env::temp_dir().join(format!("sn-xtask-compiler-sym-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let seed_dir = dir.join("bootstrap/stage0");
        let entry_dir = dir.join("compiler/srx-sn/src");
        let real_out = dir.join("real_out");
        let link_out = dir.join("link_out");
        fs::create_dir_all(&seed_dir).map_err(|e| e.to_string())?;
        fs::create_dir_all(&entry_dir).map_err(|e| e.to_string())?;
        fs::create_dir_all(&real_out).map_err(|e| e.to_string())?;
        fs::write(
            seed_dir.join("stage0_min.c"),
            b"int main(void){return 0;}\n",
        )
        .map_err(|e| e.to_string())?;
        fs::write(entry_dir.join("main.sn"), b"fn main() -> U64 { 0 }\n")
            .map_err(|e| e.to_string())?;
        symlink(&real_out, &link_out).map_err(|e| e.to_string())?;

        let nested = link_out.join("nested").display().to_string();
        assert!(run(&dir, &strs(&["build", "--out", &nested])).is_err());

        let target_out = dir.join("target_out");
        fs::create_dir_all(&target_out).map_err(|e| e.to_string())?;
        let dummy = dir.join("dummy");
        fs::write(&dummy, b"x").map_err(|e| e.to_string())?;

        symlink(&dummy, target_out.join("stage1_min")).map_err(|e| e.to_string())?;
        let out_str = target_out.display().to_string();
        assert!(run(&dir, &strs(&["build", "--out", &out_str])).is_err());

        let _ = fs::remove_file(target_out.join("stage1_min"));
        symlink(&dummy, target_out.join("stage2a.c")).map_err(|e| e.to_string())?;
        assert!(run(&dir, &strs(&["build", "--out", &out_str])).is_err());

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn compiler_build_fails_closed_when_phase2_seed_is_missing() {
        let dir =
            std::env::temp_dir().join(format!("sn-xtask-compiler-miss-{}", std::process::id()));
        let res = run(&dir, &strs(&["build"]));
        assert!(res.is_err());
        if let Err(msg) = res {
            assert!(msg.contains("stage0_min.c"), "unexpected error: {msg}");
        }
    }

    #[test]
    fn parses_compiler_ddc_args_and_rejects_bad_flags() {
        use crate::cc_driver::CStd;
        assert_eq!(
            parse_args(&strs(&["ddc"])),
            Ok(CompilerAction::Ddc {
                cc_a: None,
                cc_b: None,
                c_std: CStd::C11,
                out_dir: PathBuf::from("target/ddc"),
                receipt: None,
                require_distinct: false,
            })
        );
        assert_eq!(
            parse_args(&strs(&[
                "ddc",
                "--cc-a",
                "gcc",
                "--cc-b=clang",
                "--c-std=c23",
                "--out",
                "out/ddc",
                "--receipt=out/r.txt",
                "--require-distinct",
            ])),
            Ok(CompilerAction::Ddc {
                cc_a: Some("gcc".to_owned()),
                cc_b: Some("clang".to_owned()),
                c_std: CStd::C23,
                out_dir: PathBuf::from("out/ddc"),
                receipt: Some(PathBuf::from("out/r.txt")),
                require_distinct: true,
            })
        );
        assert_eq!(
            parse_args(&strs(&["ddc", "--help"])),
            Ok(CompilerAction::Help)
        );
        assert!(parse_args(&strs(&["ddc", "--c-std=c++23"])).is_err());
        assert!(parse_args(&strs(&["ddc", "--cc-a", "gcc", "--cc-a=clang"])).is_err());
        assert!(parse_args(&strs(&["ddc", "--cc-b", "gcc", "--cc-b=clang"])).is_err());
        assert!(parse_args(&strs(&["ddc", "--require-distinct", "--require-distinct"])).is_err());
        assert!(parse_args(&strs(&["ddc", "--receipt", "bad\u{202E}"])).is_err());
        assert!(parse_args(&strs(&["ddc", "--cc-a", "-bad"])).is_err());
        let oversized = "a".repeat(super::MAX_TOKEN_BYTES + 1);
        assert!(parse_args(&strs(&["ddc", "--cc-b", &oversized])).is_err());
    }

    #[test]
    fn ddc_rejects_identical_toolchains_when_require_distinct() {
        assert!(!super::toolchains_are_distinct(
            "clang",
            "Apple clang version 21.0.0",
            "gcc",
            "Apple clang version 21.0.0",
        ));
        assert!(!super::toolchains_are_distinct(
            "clang",
            "clang 21.0.0",
            "clang",
            "gcc 14.2.0",
        ));
        assert!(!super::toolchains_are_distinct(
            "gcc", "", "clang", "clang 21"
        ));
        assert!(super::toolchains_are_distinct(
            "gcc",
            "gcc (Ubuntu 13.3.0) 13.3.0",
            "clang",
            "Ubuntu clang version 18.1.3",
        ));
    }

    #[cfg(unix)]
    #[test]
    fn compiler_ddc_rejects_symlink_out_and_receipt() -> Result<(), String> {
        use std::fs;
        use std::os::unix::fs::symlink;

        let dir =
            std::env::temp_dir().join(format!("sn-xtask-compiler-ddc-sym-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let real_out = dir.join("real_out");
        let link_out = dir.join("link_out");
        let dummy = dir.join("dummy");
        let receipt_link = dir.join("receipt_link.txt");
        fs::create_dir_all(&real_out).map_err(|e| e.to_string())?;
        fs::write(&dummy, b"x").map_err(|e| e.to_string())?;
        symlink(&real_out, &link_out).map_err(|e| e.to_string())?;
        symlink(&dummy, &receipt_link).map_err(|e| e.to_string())?;

        let out_str = link_out.display().to_string();
        assert!(run(&dir, &strs(&["ddc", "--out", &out_str])).is_err());

        let valid_out = dir.join("valid_out").display().to_string();
        let rec_str = receipt_link.display().to_string();
        assert!(
            run(
                &dir,
                &strs(&["ddc", "--out", &valid_out, "--receipt", &rec_str])
            )
            .is_err()
        );

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn compiler_parse_args_sanitizes_unknown_tokens() {
        let dirty = "\x1b[31m\u{202E}bad-tok";
        for args in [
            vec![dirty],
            vec!["build", dirty],
            vec!["ddc", dirty],
            vec!["studio-wasm", dirty],
        ] {
            let err = match parse_args(&strs(&args)) {
                Ok(_) => panic!("expected parse error for {args:?}"),
                Err(e) => e,
            };
            assert!(!err.contains('\x1b'), "ESC leaked in {err:?}");
            assert!(!err.contains('\u{202E}'), "RLO leaked in {err:?}");
        }
    }

    #[test]
    fn compiler_parse_args_hardens_budget_tokens_and_paths() {
        assert!(parse_args(&strs(&["studio-wasm", "--budget-bytes", "+1024"])).is_err());
        let budget_err = parse_args(&strs(&[
            "studio-wasm",
            "--budget-bytes",
            "sk_live_budget_canary",
        ]))
        .err()
        .unwrap_or_default();
        assert!(
            budget_err.contains("[REDACTED:K-INV-12]"),
            "unexpected: {budget_err}"
        );
        assert!(
            !budget_err.contains("budget_canary"),
            "secret leaked: {budget_err}"
        );

        assert!(parse_args(&strs(&["build", "--cc", " clang "])).is_err());
        assert!(parse_args(&strs(&["build", "--out", " out "])).is_err());
        assert!(parse_args(&strs(&["build", "--seed", "../seed.c"])).is_ok());

        for bad in [
            vec!["build", "--out", "../escape"],
            vec!["build", "--out", "a/CON.c"],
            vec!["ddc", "--receipt", "a\\LPT0.txt"],
            vec!["emit-seed", "--out", "a/foo:ads"],
            vec!["build-native", "--out", "a/bar."],
            vec!["build", "--seed", "a/CONIN$"],
            vec!["build", "--entry", "a/foo:stream"],
        ] {
            assert!(
                parse_args(&strs(&bad)).is_err(),
                "expected rejection for {bad:?}"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn validate_ddc_inputs_rejects_symlink_inputs() -> Result<(), String> {
        use std::fs;
        use std::os::unix::fs::symlink;

        let dir = std::env::temp_dir().join(format!(
            "sn-xtask-compiler-inputs-sym-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        let manifest_dir = dir.join("compiler/srx-sn");
        let wave_dir = dir.join("wave4/stage2");
        fs::create_dir_all(&manifest_dir).map_err(|e| e.to_string())?;
        fs::create_dir_all(&wave_dir).map_err(|e| e.to_string())?;
        let real_manifest = manifest_dir.join("sn.toml");
        let real_lexer = wave_dir.join("lexer.sn");
        let real_driver = wave_dir.join("stage2_driver.c");
        fs::write(&real_manifest, b"").map_err(|e| e.to_string())?;
        fs::write(&real_lexer, b"").map_err(|e| e.to_string())?;
        fs::write(&real_driver, b"").map_err(|e| e.to_string())?;
        assert!(super::validate_ddc_inputs(&dir).is_ok());

        let target = dir.join("target.txt");
        fs::write(&target, b"").map_err(|e| e.to_string())?;
        fs::remove_file(&real_manifest).map_err(|e| e.to_string())?;
        symlink(&target, &real_manifest).map_err(|e| e.to_string())?;
        assert!(super::validate_ddc_inputs(&dir).is_err());

        fs::remove_file(&real_manifest).map_err(|e| e.to_string())?;
        fs::write(&real_manifest, b"").map_err(|e| e.to_string())?;
        fs::remove_file(&real_lexer).map_err(|e| e.to_string())?;
        symlink(&target, &real_lexer).map_err(|e| e.to_string())?;
        assert!(super::validate_ddc_inputs(&dir).is_err());

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn parses_compiler_studio_wasm_args_and_rejects_bad_flags() {
        assert_eq!(
            parse_args(&strs(&["studio-wasm"])),
            Ok(CompilerAction::StudioWasm {
                out_dir: PathBuf::from("target/studio-wasm"),
                budget_bytes: crate::studio_wasm::DEFAULT_STUDIO_WASM_BUDGET_BYTES,
            })
        );
        assert_eq!(
            parse_args(&strs(&[
                "studio-wasm",
                "--out",
                "out/sw",
                "--budget-bytes=16384",
            ])),
            Ok(CompilerAction::StudioWasm {
                out_dir: PathBuf::from("out/sw"),
                budget_bytes: 16_384,
            })
        );
        assert_eq!(
            parse_args(&strs(&["studio-wasm", "--help"])),
            Ok(CompilerAction::Help)
        );
        assert!(parse_args(&strs(&["studio-wasm", "--budget-bytes", "0"])).is_err());
        assert!(parse_args(&strs(&["studio-wasm", "--budget-bytes", "abc"])).is_err());
        assert!(parse_args(&strs(&["studio-wasm", "--out", "a", "--out=b"])).is_err());
        assert!(
            parse_args(&strs(&[
                "studio-wasm",
                "--budget-bytes=1",
                "--budget-bytes",
                "2"
            ]))
            .is_err()
        );
        assert!(parse_args(&strs(&["studio-wasm", "--unknown"])).is_err());
    }

    #[test]
    fn ddc_sanitizes_version_lines_and_c1_secret_args() {
        assert_eq!(
            super::sanitize_compiler_version_line(b"Apple clang version 21.0.0\nline2"),
            "Apple clang version 21.0.0"
        );
        let dirty_ver = super::sanitize_compiler_version_line(
            "\x1b[31mclang\u{009B}2J\u{202E} SRX-PQC-\rSK1:ver_tok_1".as_bytes(),
        );
        assert!(dirty_ver.contains("[REDACTED:K-INV-12]"), "{dirty_ver}");
        assert!(!dirty_ver.contains("ver_tok_1"), "{dirty_ver}");
        assert!(!dirty_ver.contains('\x1b'));
        assert!(!dirty_ver.contains('\u{009B}'));
        assert!(!dirty_ver.contains('\u{202E}'));

        let err = parse_args(&strs(&["ddc", "--bad-\x1b[31mSRX-PQC-SK1:ddc_canary_1"]))
            .err()
            .unwrap_or_default();
        assert!(err.contains("[REDACTED:K-INV-12]"), "{err}");
        assert!(!err.contains("ddc_canary_1"), "{err}");
        assert!(!err.contains('\x1b'));
    }

    #[test]
    fn parses_compiler_emit_seed_args_and_rejects_bad_flags() {
        assert_eq!(
            parse_args(&strs(&["emit-seed"])),
            Ok(CompilerAction::EmitSeed {
                scale: super::SeedScale::Core,
                out: PathBuf::from("target/stage0/stage0_min.c"),
            })
        );
        assert_eq!(
            parse_args(&strs(&[
                "emit-seed",
                "--scale",
                "host",
                "--out",
                "target/s0.c"
            ])),
            Ok(CompilerAction::EmitSeed {
                scale: super::SeedScale::Host,
                out: PathBuf::from("target/s0.c"),
            })
        );
        assert_eq!(
            parse_args(&strs(&["emit-seed", "--scale=core", "--out=target/s1.c"])),
            Ok(CompilerAction::EmitSeed {
                scale: super::SeedScale::Core,
                out: PathBuf::from("target/s1.c"),
            })
        );
        assert_eq!(
            parse_args(&strs(&[
                "emit-seed",
                "--scale=selfhost",
                "--out=target/s2.c"
            ])),
            Ok(CompilerAction::EmitSeed {
                scale: super::SeedScale::Selfhost,
                out: PathBuf::from("target/s2.c"),
            })
        );
        assert_eq!(
            parse_args(&strs(&["emit-seed", "--help"])),
            Ok(CompilerAction::Help)
        );
        assert!(parse_args(&strs(&["emit-seed", "--out"])).is_err());
        assert!(parse_args(&strs(&["emit-seed", "--out", "a", "--out=b"])).is_err());
        assert!(parse_args(&strs(&["emit-seed", "--scale"])).is_err());
        assert!(parse_args(&strs(&["emit-seed", "--scale", "core", "--scale=host"])).is_err());
        assert!(parse_args(&strs(&["emit-seed", "--scale", "tiny"])).is_err());
        assert!(parse_args(&strs(&["emit-seed", "--unknown"])).is_err());
        assert!(parse_args(&strs(&["emit-seed", "--help", "extra"])).is_err());
    }

    #[test]
    fn ci_workflow_wires_ddc_studio_wasm_oracle_soak_and_zero_cargo_bootstrap() -> Result<(), String>
    {
        let ci_path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.github/workflows/ci.yml");
        let content = std::fs::read_to_string(&ci_path)
            .map_err(|e| format!("read {}: {e}", ci_path.display()))?;
        for expected in [
            "cargo xtask gates check-oracle-soak",
            "cargo xtask compiler ddc --cc-a gcc --cc-b clang --c-std c11 --require-distinct",
            "cargo xtask compiler studio-wasm",
            "zero-cargo-bootstrap:",
            "PATH=\"/usr/bin:/bin\"",
            "stage0_selfhost.c",
            "stage0_selfhost_seed_sha256",
            "stage0_host_compiler_pkg_c_sha256",
            "stage0_host_tools_sn_verify_c_sha256",
            "stage0_host_stdlib_sn_bridge_c_sha256",
            "stage0_host_lpce_c_sha256",
            "sn_srx_sn_compiler_self_check",
            "sn_verify_tools_sn_verify_self_check",
            "sn_sn_bridge_parity_suite",
            "stdlib-index",
            "grammar-ebnf",
            "guide --json",
            "inspect-wave --json --stem rules",
            "budget wave1/lint/rules.sn",
            "graph index --depot-dir",
            "graph import --check --depot-dir",
            "frontier-encode",
            "frontier-decode",
            "fix-plan --json",
            "repo-map --json wave1/lint/rules.sn",
            "cas-index --cache-dir",
            "cas-patch --cache-dir",
            "emit-wasm --out-dir",
            "pkg-emit-wasm --profile host --locked",
            "map-trap --map",
            "mcp --cache-dir",
            "worker --stdio",
        ] {
            assert!(
                content.contains(expected),
                "missing '{expected}' in .github/workflows/ci.yml"
            );
        }
        Ok(())
    }

    #[test]
    fn reuse_toml_covers_phase2_stage0_seed_dir() -> Result<(), String> {
        let reuse_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../REUSE.toml");
        let content = std::fs::read_to_string(&reuse_path)
            .map_err(|e| format!("read {}: {e}", reuse_path.display()))?;
        assert!(
            content.contains("\"bootstrap/stage0/**\""),
            "missing bootstrap/stage0/** annotation in REUSE.toml"
        );
        Ok(())
    }

    #[test]
    fn parses_compiler_build_native_args_and_rejects_bad_flags() {
        use crate::cc_driver::CStd;
        assert_eq!(
            parse_args(&strs(&["build-native"])),
            Ok(CompilerAction::BuildNative {
                cc: None,
                c_std: CStd::C11,
                out: None,
            })
        );
        assert_eq!(
            parse_args(&strs(&[
                "build-native",
                "--cc",
                "clang",
                "--c-std=c23",
                "--out",
                "target/native/srx-sn",
            ])),
            Ok(CompilerAction::BuildNative {
                cc: Some("clang".to_owned()),
                c_std: CStd::C23,
                out: Some(PathBuf::from("target/native/srx-sn")),
            })
        );
        assert_eq!(
            parse_args(&strs(&["build-native", "--help"])),
            Ok(CompilerAction::Help)
        );
        assert!(parse_args(&strs(&["build-native", "--c-std=c++23"])).is_err());
        assert!(parse_args(&strs(&["build-native", "--cc", "gcc", "--cc=clang"])).is_err());
        assert!(parse_args(&strs(&["build-native", "--out", "-bad"])).is_err());
        assert!(parse_args(&strs(&["build-native", "--unknown"])).is_err());
    }
}
