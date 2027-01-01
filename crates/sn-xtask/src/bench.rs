//! Pure-Rust zero-dependency benchmark and probe runners for Shulni (`sn` / `.sn`).
//!
//! Subcommands (`cargo xtask bench <subcommand>`):
//! - `verify`   : Validate all 20 `tasks.yaml` verifier labels and grade candidate outputs.
//! - `bpe`      : Check BPE token budget locally or delegate exact counting to `cargo xtask g2`.
//! - `fixtures` : Generate deterministic seeded `.sn` corpora (`10k`/`100k LOC`).
//! - `g0`          : Run ARM64 `G0` effect-overhead parity timing and `G1` `10k LOC` check timing.
//! - `sram`        : Evaluate RP2350 dual-core static SRAM budget and zero-heap symbol rules.
//! - `c11-devloop` : Run out-of-band C11/C23 dev-loop benchmark (clang/gcc/optional ftlc).

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::fs::{self, DirBuilder};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

const MAX_BENCH_FILE_BYTES: u64 = 16 * 1024 * 1024;
const MAX_SU_DIR_ENTRIES: usize = 4096;
const MAX_FIXTURE_LOC: usize = 1_000_000;
const MAX_G0_CHECK_ITERS: usize = 100_000;
const MAX_G0_CHECK_WARMUP: usize = 10_000;
const MAX_BENCH_STDERR_BYTES: usize = 2_048;
const MAX_CMD_FIRST_LINE_BYTES: usize = 256;

fn sanitize_subprocess_snippet(raw: &[u8]) -> String {
    let text = String::from_utf8_lossy(raw);
    crate::scrub_terminal_text(text.trim(), MAX_BENCH_STDERR_BYTES, true)
}

fn sanitize_cmd_first_line(raw: &[u8]) -> String {
    let text = String::from_utf8_lossy(raw);
    let Some(first) = text.lines().next() else {
        return "unknown".to_owned();
    };
    let clean: String = crate::scrub_terminal_text(first.trim(), MAX_CMD_FIRST_LINE_BYTES, false)
        .chars()
        .map(|c| if matches!(c, '\n' | '\t') { ' ' } else { c })
        .collect();
    let trimmed = clean.trim();
    if trimmed.is_empty() {
        "unknown".to_owned()
    } else {
        trimmed.to_owned()
    }
}

pub(crate) fn reject_symlink_or_nonfile(path: &Path) -> Result<(), String> {
    crate::reject_symlink_or_nonfile(path)
}

pub(crate) fn read_regular_utf8_capped(path: &Path, max_bytes: u64) -> Result<String, String> {
    crate::read_regular_utf8_capped(path, max_bytes)
}

pub(crate) fn write_atomic_nofollow(path: &Path, bytes: &[u8]) -> Result<(), String> {
    crate::write_atomic_nofollow(path, bytes)
}

/// Pinned upstream `anomalyco/blood` reference commit (`MIT`, not vendored).
pub const BLOOD_PINNED_SHA: &str = "5b22354522fbf5e11ea254f064f26bdf06eeab5a";

/// All 20 sorted verifier labels from `bench/llm/tasks.yaml`.
pub const VERIFIER_LABELS: [&str; 20] = [
    "abi_size_offset",
    "abi_version_check",
    "c11_static_assert",
    "cas_stale_reject",
    "contract_parse_check",
    "dirty_rect_merge",
    "effect_row_check",
    "negative_input_check",
    "no_panic_check",
    "oq2_format_select",
    "sn_inv_01_pass",
    "sn_inv_01_reject",
    "sn_ir_02_pass",
    "sn_ir_03_pass",
    "spsc_lossless",
    "state_transition",
    "unit_boundary",
    "unit_overflow",
    "unit_roundtrip",
    "yaml_schema_check",
];

/// RP2350 static SRAM ceiling in bytes (`256 KiB`).
pub const RP2350_LIMIT_BYTES: u64 = 262_144;
/// Fixed `CryptoArena` reservation in bytes (`24 KiB`).
pub const CRYPTO_ARENA_BYTES: u64 = 24_576;
/// Fixed dual-core ISR stack reservation in bytes (`4 KiB`).
pub const DUAL_ISR_BYTES: u64 = 4_096;
/// Default SPSC ring buffer reservation in bytes.
pub const DEFAULT_SPSC_RING_BYTES: u64 = 8_200;
/// Forbidden dynamic-heap symbols under RP2350 freestanding builds.
pub const FORBIDDEN_HEAP_SYMBOLS: [&str; 6] =
    ["malloc", "free", "_sbrk", "sbrk", "calloc", "realloc"];

static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// Parsed output from `probes/blood/bench_driver.c`.
#[derive(Debug, Clone, PartialEq)]
pub struct BloodParityResult {
    pub checksum: String,
    pub rounds: u64,
    pub iters: u64,
    pub c11_p50_ns: u64,
    pub c11_p95_ns: u64,
    pub c11_p99_ns: u64,
    pub switch_p50_ns: u64,
    pub switch_p95_ns: u64,
    pub switch_p99_ns: u64,
    pub sn_p50_ns: u64,
    pub sn_p95_ns: u64,
    pub sn_p99_ns: u64,
    pub overhead_pct: f64,
    pub overhead_vs_switch_pct: f64,
    pub within_10pct: bool,
    pub within_10pct_vs_switch: bool,
}

pub(crate) struct TempDirGuard {
    path: PathBuf,
}

impl TempDirGuard {
    pub(crate) fn create(prefix: &str) -> Result<Self, String> {
        let base = std::env::temp_dir();
        let pid = std::process::id();
        for _ in 0..64 {
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
            let path = base.join(format!("{prefix}-{pid}-{nanos}-{seq}"));
            let mut builder = DirBuilder::new();
            builder.recursive(false);
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                builder.mode(0o700);
            }
            match builder.create(&path) {
                Ok(()) => return Ok(Self { path }),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => {
                    return Err(format!(
                        "failed creating temp dir '{}': {e}",
                        path.display()
                    ));
                }
            }
        }
        Err(format!("failed creating unique temp dir for '{prefix}'"))
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

pub(crate) fn json_str(raw: &str) -> String {
    format!("\"{}\"", crate::json_escape(raw))
}

pub(crate) fn next_flag_value(
    args: &[String],
    idx: &mut usize,
    flag: &str,
) -> Result<String, String> {
    *idx += 1;
    let val = args
        .get(*idx)
        .ok_or_else(|| format!("missing value for {flag}"))?;
    if val.is_empty() || val.chars().any(crate::is_control_or_invisible) {
        return Err(format!(
            "invalid value for {flag}: empty or contains forbidden control/invisible characters"
        ));
    }
    Ok(val.clone())
}

pub(crate) fn parse_usize_flag(val: &str, flag: &str) -> Result<usize, String> {
    if val.is_empty() || !val.bytes().all(|b| b.is_ascii_digit()) {
        let safe = crate::scrub_terminal_text(val, MAX_ERR_TOKEN_BYTES, false);
        return Err(format!(
            "invalid integer for {flag} ('{safe}'): expected unsigned ASCII digits"
        ));
    }
    val.parse::<usize>().map_err(|e| {
        let safe = crate::scrub_terminal_text(val, MAX_ERR_TOKEN_BYTES, false);
        format!("invalid integer for {flag} ('{safe}'): {e}")
    })
}

pub(crate) fn parse_u64_flag(val: &str, flag: &str) -> Result<u64, String> {
    if val.is_empty() || !val.bytes().all(|b| b.is_ascii_digit()) {
        let safe = crate::scrub_terminal_text(val, MAX_ERR_TOKEN_BYTES, false);
        return Err(format!(
            "invalid integer for {flag} ('{safe}'): expected unsigned ASCII digits"
        ));
    }
    val.parse::<u64>().map_err(|e| {
        let safe = crate::scrub_terminal_text(val, MAX_ERR_TOKEN_BYTES, false);
        format!("invalid integer for {flag} ('{safe}'): {e}")
    })
}

const MAX_BENCH_PATH_BYTES: usize = 4_096;
const MAX_ERR_TOKEN_BYTES: usize = 64;

fn is_windows_reserved_device_name(seg: &str) -> bool {
    let stem = seg.split('.').next().unwrap_or(seg).trim_end_matches(' ');
    let upper = stem.to_ascii_uppercase();
    matches!(
        upper.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "CONIN$"
            | "CONOUT$"
            | "COM0"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT0"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

pub(crate) fn validate_bench_input_path(flag: &str, raw: &str) -> Result<(), String> {
    if raw.trim().is_empty()
        || raw != raw.trim()
        || raw.len() > MAX_BENCH_PATH_BYTES
        || raw.starts_with('-')
        || raw.chars().any(crate::is_control_or_invisible)
    {
        return Err(format!("invalid path for {flag}"));
    }
    for comp in Path::new(raw).components() {
        if let std::path::Component::Normal(os) = comp {
            let Some(seg) = os.to_str() else {
                return Err(format!("invalid path for {flag}"));
            };
            if seg.split(['/', '\\']).any(|sub| {
                sub.contains(':')
                    || sub.ends_with(' ')
                    || (sub.ends_with('.') && sub != "." && sub != "..")
                    || is_windows_reserved_device_name(sub)
            }) {
                return Err(format!("invalid path for {flag}"));
            }
        }
    }
    Ok(())
}

pub(crate) fn validate_bench_output_path(flag: &str, raw: &str) -> Result<(), String> {
    validate_bench_input_path(flag, raw)?;
    for comp in Path::new(raw).components() {
        match comp {
            std::path::Component::ParentDir => {
                return Err(format!("output path for {flag} must not contain '..'"));
            }
            std::path::Component::Normal(os)
                if os
                    .to_str()
                    .is_some_and(|seg| seg.split(['/', '\\']).any(|sub| sub == "..")) =>
            {
                return Err(format!("output path for {flag} must not contain '..'"));
            }
            _ => {}
        }
    }
    Ok(())
}

pub(crate) fn ensure_real_parent_dir(parent: &Path) -> Result<(), String> {
    crate::ensure_safe_dir_nofollow(parent)
}

fn print_bench_usage() {
    println!("Usage: cargo xtask bench <subcommand> [flags]");
    println!("  verify [flags]    Validate 20 tasks.yaml verifiers or grade a file");
    println!("  bpe [flags]       Check BPE budget or count tokens via cargo xtask g2");
    println!("  fixtures [flags]  Generate deterministic seeded .sn corpora");
    println!("  g0 [flags]        Run ARM64 G0 effect-overhead and G1 10k LOC timings");
    println!("  sram [flags]         Evaluate RP2350 static SRAM budget and heap symbols");
    println!(
        "  llg [flags]          G15 llguidance per-token mask latency receipt (excluded crate)"
    );
    println!(
        "  c11-devloop [flags]  Out-of-band C11/C23 dev-loop benchmark (clang/gcc/optional ftlc)"
    );
    println!("  asset-gen [flags]    Track 4 Phase 1.5 sn-asset-gen empirical benchmark");
}

/// Entry point for `cargo xtask bench`.
pub fn run(repo_root: &Path, args: &[String]) -> Result<(), String> {
    let Some(sub) = args.first().map(String::as_str) else {
        print_bench_usage();
        return Err("Missing bench subcommand.".to_owned());
    };
    let rest = &args[1..];
    match sub {
        "verify" => run_verify(repo_root, rest),
        "bpe" => run_bpe(repo_root, rest),
        "fixtures" => run_fixtures(rest),
        "g0" => run_g0(repo_root, rest),
        "sram" if rest.iter().any(|a| a == "--receipt") => {
            crate::sram_receipt::run(repo_root, rest)
        }
        "sram" => run_sram(rest),
        "c11-devloop" => crate::bench_devloop::run_c11_devloop(repo_root, rest),
        "llg" => crate::bench_llg::run_llg(repo_root, rest),
        "asset-gen" => crate::bench_asset_gen::run(repo_root, rest),
        "-h" | "--help" | "help" => {
            print_bench_usage();
            Ok(())
        }
        other => {
            print_bench_usage();
            let safe = crate::scrub_terminal_text(other, MAX_ERR_TOKEN_BYTES, false);
            Err(format!("Unknown bench subcommand: '{safe}'."))
        }
    }
}

// ---------------------------------------------------------------------------
// 1. verify (replaces crates/srx-sn/bench/blood/verify.py)
// ---------------------------------------------------------------------------

fn verifier_self_test_cases(label: &str) -> Option<(&'static str, &'static str)> {
    match label {
        "abi_size_offset" => Some((
            "_Static_assert(sizeof(x) == 16 && offsetof(s, a) == 0, \"ok\");",
            "int x;",
        )),
        "unit_roundtrip" => Some(("pub fn encode() -> U64 ! {} { 0 }", "const X = 1")),
        "unit_boundary" => Some(("if x <= 10 { 1 } else { 0 }", "let x = 1")),
        "unit_overflow" => Some(("trap_add_u64(a, b)", "a + b")),
        "effect_row_check" => Some(("pub fn f() -> Unit ! {Io} {}", "pub fn f() {}")),
        "state_transition" => Some(("match state { 0 => 1, _ => 0 }", "let x = 0")),
        "sn_ir_02_pass" => Some(("pub fn f() -> U64 ! {} { 1 }", "call_indirect()")),
        "sn_ir_03_pass" => Some((
            "let g = acq()\nunlock(g)\nyield_io()",
            "let g: LockGuard = acq()\nyield_io()",
        )),
        "no_panic_check" => Some(("pub fn f() -> U64 ! {} { 0 }", "x.unwrap()")),
        "contract_parse_check" => Some((
            "pub fn f(x: U64) -> U64 ! {} requires x > 0 { x }",
            "pub fn f() {}",
        )),
        "negative_input_check" => Some(("if x == 0 { return Err(1) }", "let x = 1")),
        "cas_stale_reject" => Some(("expect_body_hash = \"abc\"", "let x = 1")),
        "c11_static_assert" => Some(("_Static_assert(1, \"ok\");", "int x;")),
        "abi_version_check" => Some(("#define SRX_ABI_VERSION 1u", "#define V 1")),
        "yaml_schema_check" => Some(("schema_version: 2\n", "version: 1\n")),
        "sn_inv_01_reject" => Some((
            "fn f(k: Secret<Bytes>) { k.clone() }",
            "fn f(k: Secret<Bytes>) { ct_eq(k, k) }",
        )),
        "sn_inv_01_pass" => Some((
            "fn f(k: Secret<Bytes>) { ct_eq(k, k) }",
            "fn f(k: Secret<Bytes>) { k == k }",
        )),
        "dirty_rect_merge" => Some(("let r = merge(x0, y0)", "let a = 1")),
        "oq2_format_select" => Some(("DRM_FORMAT_C8 else RGB565", "RGBA8888")),
        "spsc_lossless" => Some(("struct spsc { head: U32, tail: U32 }", "let z = 0")),
        _ => None,
    }
}

fn run_verify_self_test() -> Result<(), String> {
    if VERIFIER_LABELS.len() != 20 {
        return Err(format!(
            "expected 20 verifiers, got {}",
            VERIFIER_LABELS.len()
        ));
    }
    for label in VERIFIER_LABELS {
        let Some((good, bad)) = verifier_self_test_cases(label) else {
            return Err(format!("missing self-test case for verifier '{label}'"));
        };
        let (ok_good, msg_good) = crate::g2::verify_output(label, good);
        if !ok_good {
            return Err(format!(
                "self-test failed: {label} rejected good input ({msg_good})"
            ));
        }
        let (ok_bad, msg_bad) = crate::g2::verify_output(label, bad);
        if ok_bad {
            return Err(format!(
                "self-test failed: {label} accepted bad input ({msg_bad})"
            ));
        }
    }
    Ok(())
}

/// Extract all `verifier: "<label>"` values from `tasks.yaml`.
pub fn extract_task_verifiers(tasks_yaml: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for line in tasks_yaml.lines() {
        let Some(pos) = line.find("verifier:") else {
            continue;
        };
        let rest = line[pos + "verifier:".len()..].trim();
        if let Some(after_open) = rest.strip_prefix('"')
            && let Some(end_quote) = after_open.find('"')
        {
            out.insert(after_open[..end_quote].to_owned());
        }
    }
    out
}

fn check_tasks_verifier_coverage(tasks_path: &Path) -> Result<(usize, usize), String> {
    let text = read_regular_utf8_capped(tasks_path, MAX_BENCH_FILE_BYTES).map_err(|e| {
        format!(
            "failed reading tasks manifest '{}': {e}",
            tasks_path.display()
        )
    })?;
    let required = extract_task_verifiers(&text);
    let known: BTreeSet<&str> = VERIFIER_LABELS.into_iter().collect();
    let missing: Vec<String> = required
        .iter()
        .filter(|label| !known.contains(label.as_str()))
        .cloned()
        .collect();
    if !missing.is_empty() {
        return Err(format!("uncovered verifier labels: {missing:?}"));
    }
    Ok((VERIFIER_LABELS.len(), required.len()))
}

pub(crate) fn resolve_input_path(repo_root: &Path, raw: &str) -> PathBuf {
    let candidate = PathBuf::from(raw);
    if candidate.exists() || candidate.is_absolute() {
        candidate
    } else {
        repo_root.join(candidate)
    }
}

fn run_verify(repo_root: &Path, args: &[String]) -> Result<(), String> {
    let mut list_verifiers = false;
    let mut self_test = false;
    let mut check_tasks: Option<PathBuf> = None;
    let mut verifier: Option<String> = None;
    let mut file_path: Option<PathBuf> = None;
    let mut srx_sn: Option<PathBuf> = None;
    let mut seen: BTreeSet<&str> = BTreeSet::new();

    let mut i = 0;
    while i < args.len() {
        let flag = args[i].as_str();
        match flag {
            "--list-verifiers" => {
                if !seen.insert(flag) {
                    return Err("Duplicate verify flag: '--list-verifiers'".to_owned());
                }
                list_verifiers = true;
            }
            "--self-test" => {
                if !seen.insert(flag) {
                    return Err("Duplicate verify flag: '--self-test'".to_owned());
                }
                self_test = true;
            }
            "--check-tasks" => {
                if !seen.insert(flag) {
                    return Err("Duplicate verify flag: '--check-tasks'".to_owned());
                }
                let raw = next_flag_value(args, &mut i, "--check-tasks")?;
                validate_bench_input_path(flag, &raw)?;
                check_tasks = Some(resolve_input_path(repo_root, &raw));
            }
            "--verifier" => {
                if !seen.insert(flag) {
                    return Err("Duplicate verify flag: '--verifier'".to_owned());
                }
                verifier = Some(next_flag_value(args, &mut i, "--verifier")?);
            }
            "--file" => {
                if !seen.insert(flag) {
                    return Err("Duplicate verify flag: '--file'".to_owned());
                }
                let raw = next_flag_value(args, &mut i, "--file")?;
                validate_bench_input_path(flag, &raw)?;
                file_path = Some(resolve_input_path(repo_root, &raw));
            }
            "--srx-sn" => {
                if !seen.insert(flag) {
                    return Err("Duplicate verify flag: '--srx-sn'".to_owned());
                }
                let raw = next_flag_value(args, &mut i, "--srx-sn")?;
                validate_bench_input_path(flag, &raw)?;
                srx_sn = Some(resolve_input_path(repo_root, &raw));
            }
            "-h" | "--help" => {
                println!(
                    "Usage: cargo xtask bench verify [--list-verifiers] [--self-test] [--check-tasks <path>] [--verifier <label> --file <path>] [--srx-sn <bin>]"
                );
                return Ok(());
            }
            other => {
                let safe = crate::scrub_terminal_text(other, MAX_ERR_TOKEN_BYTES, false);
                return Err(format!("Unknown verify flag: '{safe}'"));
            }
        }
        i += 1;
    }

    if list_verifiers {
        let items: Vec<String> = VERIFIER_LABELS.iter().map(|l| json_str(l)).collect();
        println!("[{}]", items.join(", "));
        return Ok(());
    }

    if self_test {
        run_verify_self_test()?;
    }

    if let Some(tasks_path) = check_tasks {
        let (total, covered) = check_tasks_verifier_coverage(&tasks_path)?;
        println!("{{\"status\": \"ok\", \"verifiers\": {total}, \"covered\": {covered}}}");
        return Ok(());
    }

    if let Some(label) = verifier {
        if !VERIFIER_LABELS.contains(&label.as_str()) {
            return Err(format!("unknown verifier label '{label}'"));
        }
        let Some(target) = file_path else {
            return Err("--verifier requires --file".to_owned());
        };
        let src = read_regular_utf8_capped(&target, MAX_BENCH_FILE_BYTES)
            .map_err(|e| format!("failed reading '{}': {e}", target.display()))?;
        let (mut ok, detail_static) = crate::g2::verify_output(&label, &src);
        let mut detail = detail_static.to_owned();
        if ok
            && let Some(bin) = srx_sn
            && target.extension().and_then(|e| e.to_str()) == Some("sn")
        {
            if let Some(parent) = bin.parent().filter(|p| !p.as_os_str().is_empty()) {
                crate::reject_symlink_ancestors(parent)?;
            }
            reject_symlink_or_nonfile(&bin)?;
            let out = Command::new(&bin)
                .arg("check")
                .arg(&target)
                .output()
                .map_err(|e| format!("failed spawning '{}': {e}", bin.display()))?;
            if !out.status.success() {
                ok = false;
                let clean = sanitize_subprocess_snippet(&out.stderr);
                detail = if clean.is_empty() {
                    "srx-sn check failed".to_owned()
                } else {
                    clean
                };
            }
        }
        println!(
            "{{\"verifier\": {}, \"ok\": {ok}, \"detail\": {}}}",
            json_str(&label),
            json_str(&detail)
        );
        return if ok {
            Ok(())
        } else {
            Err(format!("verifier '{label}' failed: {detail}"))
        };
    }

    if self_test {
        println!(
            "{{\"status\": \"ok\", \"self_test\": \"passed\", \"verifiers\": {}}}",
            VERIFIER_LABELS.len()
        );
        return Ok(());
    }

    if file_path.is_some() {
        return Err("--file requires --verifier".to_owned());
    }

    println!(
        "Usage: cargo xtask bench verify [--list-verifiers] [--self-test] [--check-tasks <path>] [--verifier <label> --file <path>] [--srx-sn <bin>]"
    );
    Ok(())
}

// ---------------------------------------------------------------------------
// 2. bpe (replaces crates/srx-sn/bench/blood/tokenize_bpe.py)
// ---------------------------------------------------------------------------

/// Evaluate a token count against a maximum budget and return `(ok, json)`.
pub fn check_bpe_budget(token_count: usize, max_tokens: usize) -> (bool, String) {
    let ok = token_count <= max_tokens;
    let status = if ok { "ok" } else { "exceeded" };
    let json = format!(
        "{{\"status\": \"{status}\", \"tokens\": {token_count}, \"max_tokens\": {max_tokens}}}"
    );
    (ok, json)
}

fn run_bpe(repo_root: &Path, args: &[String]) -> Result<(), String> {
    let mut self_test = false;
    let mut max_tokens: usize = 2000;
    let mut model = "qwen2.5-coder:7b".to_owned();
    let mut ollama_url = "http://127.0.0.1:11434".to_owned();
    let mut srx_sn: Option<String> = None;
    let mut seen: BTreeSet<&str> = BTreeSet::new();

    let mut i = 0;
    while i < args.len() {
        let flag = args[i].as_str();
        match flag {
            "--self-test" => {
                if !seen.insert(flag) {
                    return Err("Duplicate bpe flag: '--self-test'".to_owned());
                }
                self_test = true;
            }
            "--max-tokens" => {
                if !seen.insert(flag) {
                    return Err("Duplicate bpe flag: '--max-tokens'".to_owned());
                }
                let raw = next_flag_value(args, &mut i, "--max-tokens")?;
                max_tokens = parse_usize_flag(&raw, "--max-tokens")?;
            }
            "--model" => {
                if !seen.insert(flag) {
                    return Err("Duplicate bpe flag: '--model'".to_owned());
                }
                model = next_flag_value(args, &mut i, "--model")?;
            }
            "--endpoint" | "--ollama-url" => {
                if !seen.insert("--endpoint") {
                    return Err(format!("Duplicate bpe flag: '{flag}'"));
                }
                let flag_owned = flag.to_owned();
                ollama_url = next_flag_value(args, &mut i, &flag_owned)?;
            }
            "--srx-sn" => {
                if !seen.insert(flag) {
                    return Err("Duplicate bpe flag: '--srx-sn'".to_owned());
                }
                let raw = next_flag_value(args, &mut i, "--srx-sn")?;
                validate_bench_input_path("--srx-sn", &raw)?;
                srx_sn = Some(raw);
            }
            "-h" | "--help" => {
                println!(
                    "Usage: cargo xtask bench bpe [--self-test] [--max-tokens <n>] [--model <name>] [--endpoint <url>] [--srx-sn <bin>]"
                );
                return Ok(());
            }
            other => {
                let safe = crate::scrub_terminal_text(other, MAX_ERR_TOKEN_BYTES, false);
                return Err(format!("Unknown bpe flag: '{safe}'"));
            }
        }
        i += 1;
    }

    if self_test {
        let (ok_pass, rep_pass) = check_bpe_budget(1800, max_tokens);
        if max_tokens >= 1800 && (!ok_pass || !rep_pass.contains("\"status\": \"ok\"")) {
            return Err(format!("self-test failed: {rep_pass}"));
        }
        let (ok_fail, rep_fail) = check_bpe_budget(max_tokens.saturating_add(50), max_tokens);
        if ok_fail || !rep_fail.contains("\"status\": \"exceeded\"") {
            return Err(format!("self-test failed: {rep_fail}"));
        }
        println!("{{\"status\": \"ok\", \"self_test\": \"passed\"}}");
        return Ok(());
    }

    let mut g2_args = vec![
        "--count-bpe-only".to_owned(),
        "--model".to_owned(),
        model,
        "--endpoint".to_owned(),
        ollama_url,
    ];
    if let Some(bin) = srx_sn {
        g2_args.push("--srx-sn".to_owned());
        g2_args.push(bin);
    }
    crate::g2::run(repo_root, &g2_args)
}

// ---------------------------------------------------------------------------
// 3. fixtures (replaces crates/srx-sn/bench/blood/gen_fixtures.py)
// ---------------------------------------------------------------------------

fn next_splitmix64(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// Generate a deterministic seeded `.sn` benchmark corpus.
pub fn generate_corpus(target_loc: usize, seed: u64) -> String {
    let mut state = seed;
    let mut lines: Vec<String> = Vec::with_capacity(target_loc.saturating_add(6));
    let mut fn_idx: usize = 0;
    while lines.len() < target_loc {
        let c1 = 1 + (next_splitmix64(&mut state) % 997);
        let c2 = 1 + (next_splitmix64(&mut state) % 991);
        lines.push(format!(
            "pub fn synth_{fn_idx}(a: U64, b: U64) -> U64 ! {{}} {{"
        ));
        lines.push(format!("    let t0: U64 = a + {c1}"));
        lines.push(format!("    let t1: U64 = b + {c2}"));
        lines.push("    t0 ^ t1".to_owned());
        lines.push("}".to_owned());
        lines.push(String::new());
        fn_idx += 1;
    }
    let mut out = lines.join("\n");
    out.push('\n');
    out
}

fn run_fixtures(args: &[String]) -> Result<(), String> {
    let mut self_test = false;
    let mut loc: usize = 10_000;
    let mut seed: u64 = 42;
    let mut out_path: Option<PathBuf> = None;
    let mut seen: BTreeSet<&str> = BTreeSet::new();

    let mut i = 0;
    while i < args.len() {
        let flag = args[i].as_str();
        match flag {
            "--self-test" => {
                if !seen.insert(flag) {
                    return Err("Duplicate fixtures flag: '--self-test'".to_owned());
                }
                self_test = true;
            }
            "--loc" => {
                if !seen.insert(flag) {
                    return Err("Duplicate fixtures flag: '--loc'".to_owned());
                }
                let raw = next_flag_value(args, &mut i, "--loc")?;
                loc = parse_usize_flag(&raw, "--loc")?;
                if loc == 0 || loc > MAX_FIXTURE_LOC {
                    return Err(format!("--loc must be in 1..={MAX_FIXTURE_LOC}"));
                }
            }
            "--seed" => {
                if !seen.insert(flag) {
                    return Err("Duplicate fixtures flag: '--seed'".to_owned());
                }
                let raw = next_flag_value(args, &mut i, "--seed")?;
                seed = parse_u64_flag(&raw, "--seed")?;
            }
            "--out" => {
                if !seen.insert(flag) {
                    return Err("Duplicate fixtures flag: '--out'".to_owned());
                }
                let raw = next_flag_value(args, &mut i, "--out")?;
                validate_bench_output_path("--out", &raw)?;
                out_path = Some(PathBuf::from(raw));
            }
            "-h" | "--help" => {
                println!(
                    "Usage: cargo xtask bench fixtures [--self-test] [--loc <n>] [--seed <n>] [--out <path>]"
                );
                return Ok(());
            }
            other => {
                let safe = crate::scrub_terminal_text(other, MAX_ERR_TOKEN_BYTES, false);
                return Err(format!("Unknown fixtures flag: '{safe}'"));
            }
        }
        i += 1;
    }

    if self_test {
        let a = generate_corpus(200, 42);
        let b = generate_corpus(200, 42);
        if a != b {
            return Err("self-test failed: non-deterministic output".to_owned());
        }
        let line_count = a.lines().count();
        if line_count < 200 {
            return Err(format!(
                "self-test failed: expected >= 200 lines, got {line_count}"
            ));
        }
        println!("{{\"status\": \"ok\", \"self_test\": \"passed\", \"lines\": {line_count}}}");
        return Ok(());
    }

    let corpus = generate_corpus(loc, seed);
    if let Some(path) = out_path {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            ensure_real_parent_dir(parent)?;
        }
        write_atomic_nofollow(&path, corpus.as_bytes())
            .map_err(|e| format!("failed writing '{}': {e}", path.display()))?;
        let line_count = corpus.lines().count();
        let path_str = path.to_string_lossy();
        println!(
            "{{\"status\": \"ok\", \"out\": {}, \"lines\": {line_count}, \"seed\": {seed}}}",
            json_str(&path_str)
        );
    } else {
        print!("{corpus}");
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// 4. sram (replaces crates/srx-sn/probes/rp2350/check_sram.py)
// ---------------------------------------------------------------------------

/// Parse GCC `-fstack-usage` (`.su`) output into `{func_name: max_bytes}`.
pub fn parse_stack_usage(su_text: &str) -> BTreeMap<String, u64> {
    let mut usage = BTreeMap::new();
    for line in su_text.lines() {
        let mut parts = line.trim().split('\t');
        let (Some(loc_and_fn), Some(bytes_str)) = (parts.next(), parts.next()) else {
            continue;
        };
        let Some((_, fn_raw)) = loc_and_fn.rsplit_once(':') else {
            continue;
        };
        let fn_name = fn_raw.trim();
        let Ok(frame_bytes) = bytes_str.trim().parse::<u64>() else {
            continue;
        };
        let entry = usage.entry(fn_name.to_owned()).or_insert(0);
        if frame_bytes > *entry {
            *entry = frame_bytes;
        }
    }
    usage
}

/// Return sorted forbidden dynamic-heap symbols present in `nm` output.
pub fn check_forbidden_symbols(nm_text: &str) -> Vec<String> {
    let mut found = BTreeSet::new();
    for line in nm_text.lines() {
        let Some(last) = line.split_whitespace().last() else {
            continue;
        };
        let stripped = last.trim_start_matches('_');
        if FORBIDDEN_HEAP_SYMBOLS.contains(&stripped) || FORBIDDEN_HEAP_SYMBOLS.contains(&last) {
            found.insert(last.to_owned());
        }
    }
    found.into_iter().collect()
}

/// Sum `.data` and `.bss` columns from Berkeley `arm-none-eabi-size` output.
pub fn parse_size_data_bss(size_text: &str) -> u64 {
    let mut non_empty = size_text.lines().map(str::trim).filter(|ln| !ln.is_empty());
    let _header = non_empty.next();
    let Some(data_line) = non_empty.next() else {
        return 0;
    };
    let cols: Vec<&str> = data_line.split_whitespace().collect();
    if cols.len() < 3 {
        return 0;
    }
    let data = cols[1].parse::<u64>().unwrap_or(0);
    let bss = cols[2].parse::<u64>().unwrap_or(0);
    data.saturating_add(bss)
}

/// Evaluate total static SRAM against the `256 KiB` ceiling and zero-heap rule.
pub fn evaluate_sram_budget(
    core0_bytes: u64,
    core1_bytes: u64,
    spsc_ring_bytes: u64,
    data_bss_bytes: u64,
    dual_isr_bytes: u64,
    crypto_arena_bytes: u64,
    nm_text: &str,
) -> (bool, String) {
    let total_bytes = core0_bytes
        .saturating_add(core1_bytes)
        .saturating_add(spsc_ring_bytes)
        .saturating_add(data_bss_bytes)
        .saturating_add(dual_isr_bytes)
        .saturating_add(crypto_arena_bytes);
    let forbidden = check_forbidden_symbols(nm_text);
    let within_limit = total_bytes <= RP2350_LIMIT_BYTES;
    let ok = within_limit && forbidden.is_empty();
    let status = if ok { "ok" } else { "fail" };
    let forbidden_json: Vec<String> = forbidden.iter().map(|s| json_str(s)).collect();
    let json = format!(
        "{{\"status\": \"{status}\", \"limit_bytes\": {RP2350_LIMIT_BYTES}, \
         \"core0_bytes\": {core0_bytes}, \"core1_bytes\": {core1_bytes}, \
         \"spsc_ring_bytes\": {spsc_ring_bytes}, \"data_bss_bytes\": {data_bss_bytes}, \
         \"dual_isr_bytes\": {dual_isr_bytes}, \"crypto_arena_bytes\": {crypto_arena_bytes}, \
         \"total_bytes\": {total_bytes}, \"within_limit\": {within_limit}, \
         \"forbidden_symbols\": [{}]}}",
        forbidden_json.join(", ")
    );
    (ok, json)
}

fn run_sram_self_test() -> Result<(), String> {
    let su_sample =
        "rp2350.c:10:1:sn_core0_step\t128\tstatic\nrp2350.c:30:1:sn_core1_drain\t96\tstatic\n";
    let usage = parse_stack_usage(su_sample);
    if usage.get("sn_core0_step").copied() != Some(128)
        || usage.get("sn_core1_drain").copied() != Some(96)
    {
        return Err("self-test failed: parse_stack_usage mismatch".to_owned());
    }
    let (ok_pass, rep_pass) = evaluate_sram_budget(
        128,
        96,
        DEFAULT_SPSC_RING_BYTES,
        512,
        DUAL_ISR_BYTES,
        CRYPTO_ARENA_BYTES,
        "00000000 T sn_core0_step\n00000040 T sn_core1_drain\n",
    );
    if !ok_pass || !rep_pass.contains("\"status\": \"ok\"") {
        return Err(format!("self-test failed: expected pass, got {rep_pass}"));
    }
    let (ok_over, rep_over) = evaluate_sram_budget(
        200_000,
        60_000,
        DEFAULT_SPSC_RING_BYTES,
        0,
        DUAL_ISR_BYTES,
        CRYPTO_ARENA_BYTES,
        "00000000 T sn_core0_step\n",
    );
    if ok_over || !rep_over.contains("\"within_limit\": false") {
        return Err(format!(
            "self-test failed: expected over-budget fail, got {rep_over}"
        ));
    }
    let (ok_sym, rep_sym) = evaluate_sram_budget(
        128,
        96,
        DEFAULT_SPSC_RING_BYTES,
        0,
        DUAL_ISR_BYTES,
        CRYPTO_ARENA_BYTES,
        "         U malloc\n00000000 T sn_core0_step\n",
    );
    if ok_sym || !rep_sym.contains("\"malloc\"") {
        return Err(format!(
            "self-test failed: expected malloc rejection, got {rep_sym}"
        ));
    }
    Ok(())
}

fn eval_rp2350_sram_json(
    c_file: Option<&Path>,
    abi_dir: Option<&Path>,
    spsc_ring_bytes: u64,
) -> Result<(bool, String), String> {
    let (Some(gcc), Some(nm)) = (
        crate::g2::find_in_path("arm-none-eabi-gcc"),
        crate::g2::find_in_path("arm-none-eabi-nm"),
    ) else {
        let json = format!(
            "{{\"status\": \"unmeasured\", \"reason\": \"arm-none-eabi-gcc not found\", \
             \"limit_bytes\": {RP2350_LIMIT_BYTES}, \"crypto_arena_bytes\": {CRYPTO_ARENA_BYTES}, \
             \"dual_isr_bytes\": {DUAL_ISR_BYTES}}}"
        );
        return Ok((true, json));
    };

    let Some(c_path) = c_file else {
        let json = format!(
            "{{\"status\": \"unmeasured\", \"reason\": \"no --c-file provided\", \
             \"limit_bytes\": {RP2350_LIMIT_BYTES}}}"
        );
        return Ok((true, json));
    };

    let tmp = TempDirGuard::create("rp2350-sram")?;
    let obj_path = tmp.path().join("probe.o");
    let su_path = tmp.path().join("probe.su");

    let mut cmd = Command::new(&gcc);
    cmd.current_dir(tmp.path())
        .args([
            "-mcpu=cortex-m33",
            "-mthumb",
            "-std=c11",
            "-ffreestanding",
            "-fstack-usage",
            "-O2",
            "-c",
        ])
        .arg(c_path)
        .arg("-o")
        .arg(&obj_path);
    if let Some(inc) = abi_dir {
        cmd.arg("-I").arg(inc);
    }
    let cc_out = cmd
        .output()
        .map_err(|e| format!("failed spawning arm-none-eabi-gcc: {e}"))?;
    if !cc_out.status.success() {
        return Err(sanitize_subprocess_snippet(&cc_out.stderr));
    }

    let nm_out = Command::new(&nm)
        .arg(&obj_path)
        .output()
        .map_err(|e| format!("failed spawning arm-none-eabi-nm: {e}"))?;
    if !nm_out.status.success() {
        return Err(sanitize_subprocess_snippet(&nm_out.stderr));
    }
    let nm_text = String::from_utf8_lossy(&nm_out.stdout);

    let mut su_text = String::new();
    if su_path.is_file() {
        su_text = read_regular_utf8_capped(&su_path, MAX_BENCH_FILE_BYTES).unwrap_or_default();
    } else if let Ok(entries) = fs::read_dir(tmp.path()) {
        for entry in entries.take(MAX_SU_DIR_ENTRIES).flatten() {
            let p = entry.path();
            if p.extension().and_then(|e| e.to_str()) == Some("su")
                && let Ok(text) = read_regular_utf8_capped(&p, MAX_BENCH_FILE_BYTES)
            {
                su_text.push_str(&text);
                su_text.push('\n');
            }
        }
    }

    let usage = parse_stack_usage(&su_text);
    let max_frame = usage.values().copied().max().unwrap_or(0);
    let core0_bytes = usage.get("sn_core0_step").copied().unwrap_or(max_frame);
    let core1_bytes = usage.get("sn_core1_drain").copied().unwrap_or(max_frame);

    let mut data_bss_bytes = 0;
    if let Some(size_tool) = crate::g2::find_in_path("arm-none-eabi-size")
        && let Ok(sz_out) = Command::new(&size_tool).arg(&obj_path).output()
        && sz_out.status.success()
    {
        data_bss_bytes = parse_size_data_bss(&String::from_utf8_lossy(&sz_out.stdout));
    }

    Ok(evaluate_sram_budget(
        core0_bytes,
        core1_bytes,
        spsc_ring_bytes,
        data_bss_bytes,
        DUAL_ISR_BYTES,
        CRYPTO_ARENA_BYTES,
        &nm_text,
    ))
}

fn run_sram(args: &[String]) -> Result<(), String> {
    let mut self_test = false;
    let mut c_file: Option<PathBuf> = None;
    let mut abi_dir: Option<PathBuf> = None;
    let mut spsc_ring_bytes: u64 = DEFAULT_SPSC_RING_BYTES;
    let mut seen: BTreeSet<&str> = BTreeSet::new();

    let mut i = 0;
    while i < args.len() {
        let flag = args[i].as_str();
        match flag {
            "--self-test" => {
                if !seen.insert(flag) {
                    return Err("Duplicate sram flag: '--self-test'".to_owned());
                }
                self_test = true;
            }
            "--c-file" => {
                if !seen.insert(flag) {
                    return Err("Duplicate sram flag: '--c-file'".to_owned());
                }
                let raw = next_flag_value(args, &mut i, "--c-file")?;
                validate_bench_input_path(flag, &raw)?;
                c_file = Some(PathBuf::from(raw));
            }
            "--abi-dir" => {
                if !seen.insert(flag) {
                    return Err("Duplicate sram flag: '--abi-dir'".to_owned());
                }
                let raw = next_flag_value(args, &mut i, "--abi-dir")?;
                validate_bench_input_path(flag, &raw)?;
                abi_dir = Some(PathBuf::from(raw));
            }
            "--spsc-ring-bytes" => {
                if !seen.insert(flag) {
                    return Err("Duplicate sram flag: '--spsc-ring-bytes'".to_owned());
                }
                let raw = next_flag_value(args, &mut i, "--spsc-ring-bytes")?;
                spsc_ring_bytes = parse_u64_flag(&raw, "--spsc-ring-bytes")?;
            }
            "-h" | "--help" => {
                println!(
                    "Usage: cargo xtask bench sram [--self-test] [--c-file <path>] [--abi-dir <dir>] [--spsc-ring-bytes <n>]\n       cargo xtask bench sram --receipt <path.md> [--srx-sn <bin>]"
                );
                return Ok(());
            }
            other => {
                let safe = crate::scrub_terminal_text(other, MAX_ERR_TOKEN_BYTES, false);
                return Err(format!("Unknown sram flag: '{safe}'"));
            }
        }
        i += 1;
    }

    if self_test {
        run_sram_self_test()?;
        println!("{{\"status\": \"ok\", \"self_test\": \"passed\"}}");
        return Ok(());
    }

    let (ok, json) = eval_rp2350_sram_json(c_file.as_deref(), abi_dir.as_deref(), spsc_ring_bytes)?;
    println!("{json}");
    if ok {
        Ok(())
    } else {
        Err("RP2350 SRAM budget or zero-heap check failed.".to_owned())
    }
}

// ---------------------------------------------------------------------------
// 5. g0 (replaces crates/srx-sn/bench/blood/run_g0.py)
// ---------------------------------------------------------------------------

/// Return the requested percentile of nanosecond samples, converted to milliseconds.
pub fn percentile_ns(samples: &[u128], pct: usize) -> f64 {
    if samples.is_empty() {
        return 0.0;
    }
    let mut ordered = samples.to_vec();
    ordered.sort_unstable();
    let idx = (ordered.len().saturating_mul(pct) / 100).min(ordered.len() - 1);
    (ordered[idx] as f64) / 1_000_000.0
}

fn parse_ns_kv(fields: &BTreeMap<&str, &str>, key: &str) -> Option<u64> {
    let raw = fields.get(key)?;
    raw.strip_suffix("ns")?.parse::<u64>().ok()
}

/// Parse the `blood_parity ok ...` summary line emitted by `bench_driver.c`.
pub fn parse_blood_parity_line(output: &str) -> Option<BloodParityResult> {
    for line in output.lines() {
        let trimmed = line.trim();
        let Some(pos) = trimmed.find("blood_parity ok ") else {
            continue;
        };
        let rest = &trimmed[pos + "blood_parity ok ".len()..];
        let mut fields = BTreeMap::new();
        for tok in rest.split_whitespace() {
            if let Some((k, v)) = tok.split_once('=') {
                fields.insert(k, v);
            }
        }
        let checksum = (*fields.get("checksum")?).to_owned();
        if !checksum.starts_with("0x") {
            continue;
        }
        let rounds = fields.get("rounds")?.parse::<u64>().ok()?;
        let iters = fields.get("iters")?.parse::<u64>().ok()?;
        let c11_p50_ns = parse_ns_kv(&fields, "c11_p50")?;
        let c11_p95_ns = parse_ns_kv(&fields, "c11_p95")?;
        let c11_p99_ns = parse_ns_kv(&fields, "c11_p99")?;
        let switch_p50_ns = parse_ns_kv(&fields, "switch_p50")?;
        let switch_p95_ns = parse_ns_kv(&fields, "switch_p95")?;
        let switch_p99_ns = parse_ns_kv(&fields, "switch_p99")?;
        let sn_p50_ns = parse_ns_kv(&fields, "sn_p50")?;
        let sn_p95_ns = parse_ns_kv(&fields, "sn_p95")?;
        let sn_p99_ns = parse_ns_kv(&fields, "sn_p99")?;
        let overhead_pct = fields.get("overhead_pct")?.parse::<f64>().ok()?;
        let overhead_vs_switch_pct = fields.get("overhead_vs_switch_pct")?.parse::<f64>().ok()?;
        return Some(BloodParityResult {
            checksum,
            rounds,
            iters,
            c11_p50_ns,
            c11_p95_ns,
            c11_p99_ns,
            switch_p50_ns,
            switch_p95_ns,
            switch_p99_ns,
            sn_p50_ns,
            sn_p95_ns,
            sn_p99_ns,
            overhead_pct,
            overhead_vs_switch_pct,
            within_10pct: overhead_pct <= 10.0,
            within_10pct_vs_switch: overhead_vs_switch_pct <= 10.0,
        });
    }
    None
}

pub(crate) fn run_cmd_first_line(program: &str, args: &[&str]) -> String {
    let Ok(out) = Command::new(program).args(args).output() else {
        return "unknown".to_owned();
    };
    if !out.status.success() {
        return "unknown".to_owned();
    }
    sanitize_cmd_first_line(&out.stdout)
}

pub(crate) fn locate_or_build_srx_sn(
    repo_root: &Path,
    explicit: Option<&Path>,
) -> Result<PathBuf, String> {
    if let Some(path) = explicit {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            crate::reject_symlink_ancestors(parent)?;
        }
        reject_symlink_or_nonfile(path)?;
        return Ok(path.to_path_buf());
    }
    crate::verify::resolve_srx_sn_release(repo_root)
}

fn run_g0_self_test() -> Result<(), String> {
    let sample = "blood_parity ok checksum=0x1234567890abcdef rounds=100000 iters=10000 \
        c11_p50=120000ns c11_p95=125000ns c11_p99=130000ns \
        switch_p50=210000ns switch_p95=220000ns switch_p99=230000ns \
        sn_p50=123000ns sn_p95=129000ns sn_p99=134000ns \
        overhead_pct=2.50 overhead_vs_switch_pct=-41.43";
    let Some(parsed) = parse_blood_parity_line(sample) else {
        return Err("self-test failed: parse_blood_parity_line returned None".to_owned());
    };
    if (parsed.overhead_pct - 2.5).abs() > f64::EPSILON
        || parsed.rounds != 100_000
        || parsed.switch_p50_ns != 210_000
        || !parsed.within_10pct
        || !parsed.within_10pct_vs_switch
    {
        return Err(format!("self-test failed: parse mismatch {parsed:?}"));
    }
    let samples: Vec<u128> = (1..=100).map(|i| i * 1_000_000).collect();
    let p99 = percentile_ns(&samples, 99);
    if p99 < 99.0 {
        return Err(format!("self-test failed: percentile mismatch {p99}"));
    }
    Ok(())
}

fn run_g0(repo_root: &Path, args: &[String]) -> Result<(), String> {
    let mut self_test = false;
    let mut iters: u64 = 10_000;
    let mut rounds: u64 = 100_000;
    let mut check_iters: usize = 100;
    let mut check_warmup: usize = 10;
    let mut json_out: Option<PathBuf> = None;
    let mut srx_sn_explicit: Option<PathBuf> = None;
    let mut seen: BTreeSet<&str> = BTreeSet::new();

    let mut i = 0;
    while i < args.len() {
        let flag = args[i].as_str();
        match flag {
            "--self-test" => {
                if !seen.insert(flag) {
                    return Err("Duplicate g0 flag: '--self-test'".to_owned());
                }
                self_test = true;
            }
            "--iters" => {
                if !seen.insert(flag) {
                    return Err("Duplicate g0 flag: '--iters'".to_owned());
                }
                let raw = next_flag_value(args, &mut i, "--iters")?;
                iters = parse_u64_flag(&raw, "--iters")?;
                if iters == 0 {
                    return Err("--iters must be >= 1".to_owned());
                }
            }
            "--rounds" => {
                if !seen.insert(flag) {
                    return Err("Duplicate g0 flag: '--rounds'".to_owned());
                }
                let raw = next_flag_value(args, &mut i, "--rounds")?;
                rounds = parse_u64_flag(&raw, "--rounds")?;
                if rounds == 0 {
                    return Err("--rounds must be >= 1".to_owned());
                }
            }
            "--check-iters" => {
                if !seen.insert(flag) {
                    return Err("Duplicate g0 flag: '--check-iters'".to_owned());
                }
                let raw = next_flag_value(args, &mut i, "--check-iters")?;
                check_iters = parse_usize_flag(&raw, "--check-iters")?;
                if check_iters == 0 || check_iters > MAX_G0_CHECK_ITERS {
                    return Err(format!("--check-iters must be in 1..={MAX_G0_CHECK_ITERS}"));
                }
            }
            "--check-warmup" => {
                if !seen.insert(flag) {
                    return Err("Duplicate g0 flag: '--check-warmup'".to_owned());
                }
                let raw = next_flag_value(args, &mut i, "--check-warmup")?;
                check_warmup = parse_usize_flag(&raw, "--check-warmup")?;
                if check_warmup > MAX_G0_CHECK_WARMUP {
                    return Err(format!("--check-warmup must be <= {MAX_G0_CHECK_WARMUP}"));
                }
            }
            "--json-out" => {
                if !seen.insert(flag) {
                    return Err("Duplicate g0 flag: '--json-out'".to_owned());
                }
                let raw = next_flag_value(args, &mut i, "--json-out")?;
                validate_bench_output_path("--json-out", &raw)?;
                json_out = Some(PathBuf::from(raw));
            }
            "--srx-sn" => {
                if !seen.insert(flag) {
                    return Err("Duplicate g0 flag: '--srx-sn'".to_owned());
                }
                let raw = next_flag_value(args, &mut i, "--srx-sn")?;
                validate_bench_input_path("--srx-sn", &raw)?;
                srx_sn_explicit = Some(resolve_input_path(repo_root, &raw));
            }
            "-h" | "--help" => {
                println!(
                    "Usage: cargo xtask bench g0 [--self-test] [--iters <n>] [--rounds <n>] [--check-iters <n>] [--check-warmup <n>] [--json-out <path>] [--srx-sn <bin>]"
                );
                return Ok(());
            }
            other => {
                let safe = crate::scrub_terminal_text(other, MAX_ERR_TOKEN_BYTES, false);
                return Err(format!("Unknown g0 flag: '{safe}'"));
            }
        }
        i += 1;
    }

    if self_test {
        run_g0_self_test()?;
        println!(
            "{{\"status\": \"ok\", \"self_test\": \"passed\", \"blood_pinned_sha\": \"{BLOOD_PINNED_SHA}\"}}"
        );
        return Ok(());
    }

    let srx_sn_bin = locate_or_build_srx_sn(repo_root, srx_sn_explicit.as_deref())?;
    let probes_blood = repo_root.join("probes/blood");
    let tasks_yaml = repo_root.join("bench/llm/tasks.yaml");

    let cpu = if cfg!(target_os = "macos") {
        run_cmd_first_line("sysctl", &["-n", "machdep.cpu.brand_string"])
    } else {
        run_cmd_first_line("uname", &["-p"])
    };
    let platform = format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH);
    let tc = crate::cc_driver::CcToolchain::detect()?;
    let cc_ver = tc
        .as_ref()
        .map(|t| run_cmd_first_line(&t.bin, &["--version"]))
        .unwrap_or_else(|| "unmeasured".to_owned());
    let rustc_ver = run_cmd_first_line("rustc", &["--version"]);
    let root_str = repo_root.to_string_lossy();
    let shulni_sha = run_cmd_first_line("git", &["-C", &root_str, "rev-parse", "--short", "HEAD"]);

    let tmp = TempDirGuard::create("shulni-g0")?;
    let out_dir = tmp.path().join("out");
    let abi_dir = tmp.path().join("abi");
    crate::ensure_safe_dir_nofollow(&out_dir)?;
    crate::ensure_safe_dir_nofollow(&abi_dir)?;

    let emit_out = Command::new(&srx_sn_bin)
        .arg("emit-c11")
        .arg("--out-dir")
        .arg(&out_dir)
        .arg("--abi-dir")
        .arg(&abi_dir)
        .arg(probes_blood.join("main.sn"))
        .output()
        .map_err(|e| format!("failed running srx-sn emit-c11: {e}"))?;
    if !emit_out.status.success() {
        return Err(sanitize_subprocess_snippet(&emit_out.stderr));
    }

    let g0_json = if let Some(ref tc) = tc {
        let driver_bin = tmp
            .path()
            .join(format!("blood_bench{}", std::env::consts::EXE_SUFFIX));
        let emitted_c = out_dir.join("main.c");
        let base_c = probes_blood.join("baseline.c");
        let drv_c = probes_blood.join("bench_driver.c");
        let iters_arg = format!("SRX_BENCH_ITERS={iters}u");
        let rounds_arg = format!("SRX_BENCH_ROUNDS={rounds}u");
        let opts = crate::cc_driver::CompileOpts {
            opt: "-O2",
            defines: &["SRX_BLOOD_HEADER=\"main.h\"", &iters_arg, &rounds_arg],
            ..crate::cc_driver::CompileOpts::default()
        };
        let mut cc_cmd = tc.build_command(
            &[&abi_dir],
            &[&emitted_c, &base_c, &drv_c],
            &driver_bin,
            &opts,
        )?;
        let cc_out = cc_cmd
            .output()
            .map_err(|e| format!("failed spawning {}: {e}", tc.bin))?;
        if !cc_out.status.success() {
            return Err(sanitize_subprocess_snippet(&cc_out.stderr));
        }
        let run_out = Command::new(&driver_bin)
            .output()
            .map_err(|e| format!("failed running blood_bench: {e}"))?;
        if !run_out.status.success() {
            return Err(sanitize_subprocess_snippet(&run_out.stderr));
        }
        let stdout = String::from_utf8_lossy(&run_out.stdout);
        let Some(p) = parse_blood_parity_line(&stdout) else {
            return Err(format!(
                "unexpected bench output: {}",
                sanitize_subprocess_snippet(&run_out.stdout)
            ));
        };
        format!(
            "{{\"status\": \"ok\", \"checksum\": {}, \"rounds\": {}, \"iters\": {}, \
             \"c11_p50_ns\": {}, \"c11_p95_ns\": {}, \"c11_p99_ns\": {}, \
             \"switch_p50_ns\": {}, \"switch_p95_ns\": {}, \"switch_p99_ns\": {}, \
             \"sn_p50_ns\": {}, \"sn_p95_ns\": {}, \"sn_p99_ns\": {}, \
             \"overhead_pct\": {:.2}, \"overhead_vs_switch_pct\": {:.2}, \
             \"within_10pct\": {}, \"within_10pct_vs_switch\": {}}}",
            json_str(&p.checksum),
            p.rounds,
            p.iters,
            p.c11_p50_ns,
            p.c11_p95_ns,
            p.c11_p99_ns,
            p.switch_p50_ns,
            p.switch_p95_ns,
            p.switch_p99_ns,
            p.sn_p50_ns,
            p.sn_p95_ns,
            p.sn_p99_ns,
            p.overhead_pct,
            p.overhead_vs_switch_pct,
            p.within_10pct,
            p.within_10pct_vs_switch
        )
    } else {
        "{\"status\": \"unmeasured\", \"reason\": \"clang not found\"}".to_owned()
    };

    let fixture_path = tmp.path().join("bench10k.sn");
    write_atomic_nofollow(&fixture_path, generate_corpus(10_000, 42).as_bytes())
        .map_err(|e| format!("failed writing bench10k.sn: {e}"))?;

    for _ in 0..check_warmup {
        let w = Command::new(&srx_sn_bin)
            .arg("check")
            .arg(&fixture_path)
            .output()
            .map_err(|e| format!("failed spawning srx-sn check warmup: {e}"))?;
        if !w.status.success() {
            return Err(sanitize_subprocess_snippet(&w.stderr));
        }
    }

    let mut samples_ns = Vec::with_capacity(check_iters);
    for _ in 0..check_iters {
        let t0 = Instant::now();
        let c = Command::new(&srx_sn_bin)
            .arg("check")
            .arg(&fixture_path)
            .output()
            .map_err(|e| format!("failed spawning srx-sn check: {e}"))?;
        let elapsed = t0.elapsed().as_nanos();
        if !c.status.success() {
            return Err(sanitize_subprocess_snippet(&c.stderr));
        }
        samples_ns.push(elapsed);
    }

    let p50_ms = percentile_ns(&samples_ns, 50);
    let p95_ms = percentile_ns(&samples_ns, 95);
    let p99_ms = percentile_ns(&samples_ns, 99);
    let within_100ms = p99_ms <= 100.0;

    let blood_ref = if crate::g2::find_in_path("blood").is_none() {
        "{\"status\": \"unmeasured\", \"reason\": \"blood binary not found\"}"
    } else {
        "{\"status\": \"unmeasured\", \"reason\": \"blood runner not yet executed\"}"
    };

    let (_, rp2350_json) = eval_rp2350_sram_json(None, None, DEFAULT_SPSC_RING_BYTES)
        .unwrap_or_else(|_| (true, "{\"status\": \"unmeasured\"}".to_owned()));

    let g2_verifiers_json =
        match run_verify_self_test().and_then(|()| check_tasks_verifier_coverage(&tasks_yaml)) {
            Ok((total, covered)) => {
                format!("{{\"status\": \"ok\", \"verifiers\": {total}, \"covered\": {covered}}}")
            }
            Err(_) => "{\"status\": \"fail\"}".to_owned(),
        };

    let mut report = String::new();
    let _ = writeln!(report, "{{");
    let _ = writeln!(report, "  \"status\": \"ok\",");
    let _ = writeln!(report, "  \"metadata\": {{");
    let _ = writeln!(report, "    \"platform\": {},", json_str(&platform));
    let _ = writeln!(
        report,
        "    \"arch\": {},",
        json_str(std::env::consts::ARCH)
    );
    let _ = writeln!(report, "    \"cpu\": {},", json_str(&cpu));
    let _ = writeln!(report, "    \"cc\": {},", json_str(&cc_ver));
    let _ = writeln!(report, "    \"rustc\": {},", json_str(&rustc_ver));
    let _ = writeln!(report, "    \"shulni_sha\": {},", json_str(&shulni_sha));
    let _ = writeln!(report, "    \"blood_pinned_sha\": \"{BLOOD_PINNED_SHA}\"");
    let _ = writeln!(report, "  }},");
    let _ = writeln!(report, "  \"g0_arm64_effect_overhead\": {g0_json},");
    let _ = writeln!(
        report,
        "  \"g1_check_10k_loc\": {{\"status\": \"ok\", \"mode\": \"cold_cli_process\", \
         \"warmup\": {check_warmup}, \"iters\": {check_iters}, \"p50_ms\": {p50_ms:.3}, \
         \"p95_ms\": {p95_ms:.3}, \"p99_ms\": {p99_ms:.3}, \"limit_p99_ms\": 100.0, \
         \"within_100ms\": {within_100ms}}},"
    );
    let _ = writeln!(report, "  \"blood_o3_reference\": {blood_ref},");
    let _ = writeln!(report, "  \"rp2350_sram\": {rp2350_json},");
    let _ = writeln!(report, "  \"g2_verifiers\": {g2_verifiers_json}");
    let _ = write!(report, "}}");

    if let Some(path) = json_out {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            ensure_real_parent_dir(parent)?;
        }
        write_atomic_nofollow(&path, format!("{report}\n").as_bytes())
            .map_err(|e| format!("failed writing '{}': {e}", path.display()))?;
    }
    println!("{report}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bench_io_enforces_cap_and_rejects_symlinks() {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "sn-xtask-bench-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        assert!(fs::create_dir_all(&dir).is_ok());

        let file = dir.join("report.json");
        assert!(write_atomic_nofollow(&file, b"{\"status\":\"ok\"}\n").is_ok());
        assert!(read_regular_utf8_capped(&file, 64).is_ok());
        assert!(read_regular_utf8_capped(&file, 4).is_err());

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let link = dir.join("link.json");
            assert!(symlink(&file, &link).is_ok());
            assert!(read_regular_utf8_capped(&link, 64).is_err());
            assert!(write_atomic_nofollow(&link, b"nope").is_err());

            let outside = dir.join("outside");
            let existing_sub = outside.join("existing_sub");
            assert!(fs::create_dir_all(&existing_sub).is_ok());
            assert!(write_atomic_nofollow(&existing_sub.join("real.json"), b"{}\n").is_ok());
            let link_dir = dir.join("link_dir");
            assert!(symlink(&outside, &link_dir).is_ok());
            assert!(ensure_real_parent_dir(&link_dir.join("existing_sub")).is_err());
            assert!(ensure_real_parent_dir(&link_dir.join("existing_sub/new_sub")).is_err());
            assert!(!existing_sub.join("new_sub").exists());
            assert!(write_atomic_nofollow(&link_dir.join("existing_sub/r.json"), b"nope").is_err());
            assert!(
                read_regular_utf8_capped(&link_dir.join("existing_sub/real.json"), 64).is_err()
            );
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn verify_all_20_labels_pass_and_reject() -> Result<(), String> {
        run_verify_self_test()
    }

    #[test]
    fn verify_tasks_yaml_coverage() -> Result<(), String> {
        let root = crate::detect_repo_root()?;
        let tasks_path = root.join("bench/llm/tasks.yaml");
        let (total, covered) = check_tasks_verifier_coverage(&tasks_path)?;
        assert_eq!(total, 20);
        assert_eq!(covered, 20);
        Ok(())
    }

    #[test]
    fn bpe_budget_pass_and_exceeded() {
        let (ok, ok_json) = check_bpe_budget(1800, 2000);
        assert!(ok);
        assert!(ok_json.contains("\"status\": \"ok\""));
        let (over, over_json) = check_bpe_budget(2050, 2000);
        assert!(!over);
        assert!(over_json.contains("\"status\": \"exceeded\""));
    }

    #[test]
    fn fixtures_generator_is_deterministic() {
        let a = generate_corpus(200, 42);
        let b = generate_corpus(200, 42);
        let c = generate_corpus(200, 43);
        assert_eq!(a, b);
        assert_ne!(a, c);
        assert!(a.lines().count() >= 200);
        assert!(a.contains("pub fn synth_0(a: U64, b: U64) -> U64 ! {} {"));
    }

    #[test]
    fn sram_budget_and_symbol_checks() -> Result<(), String> {
        run_sram_self_test()?;
        let size_sample = "   text\t   data\t    bss\t    dec\t    hex\tfilename\n   1024\t    256\t    512\t   1792\t    700\tprobe.o\n";
        assert_eq!(parse_size_data_bss(size_sample), 768);
        assert_eq!(
            check_forbidden_symbols("         U _sbrk\n         U malloc\n0000 T main\n"),
            vec!["_sbrk".to_owned(), "malloc".to_owned()]
        );
        Ok(())
    }

    #[test]
    fn g0_parity_line_and_percentiles() -> Result<(), String> {
        run_g0_self_test()?;
        assert!(parse_blood_parity_line("unrelated output").is_none());
        assert_eq!(percentile_ns(&[], 99), 0.0);
        Ok(())
    }

    #[test]
    fn cli_parsers_reject_signed_duplicates_controls_and_bounds() {
        assert!(parse_usize_flag("+10", "--loc").is_err());
        assert!(parse_usize_flag("", "--loc").is_err());
        assert!(parse_usize_flag("12a", "--loc").is_err());
        assert!(parse_u64_flag("+10", "--seed").is_err());
        assert!(parse_u64_flag("", "--seed").is_err());
        assert!(parse_u64_flag("12a", "--seed").is_err());

        let usize_err = parse_usize_flag("sk_live_bench_canary", "--loc")
            .err()
            .unwrap_or_default();
        assert!(usize_err.contains("[REDACTED:K-INV-12]"), "{usize_err}");
        assert!(!usize_err.contains("bench_canary"), "{usize_err}");

        let u64_err = parse_u64_flag("\x1b[31mSRX-PQC-SK1:u64_canary", "--seed")
            .err()
            .unwrap_or_default();
        assert!(u64_err.contains("[REDACTED:K-INV-12]"), "{u64_err}");
        assert!(!u64_err.contains("u64_canary"), "{u64_err}");
        assert!(!u64_err.contains('\x1b'), "{u64_err}");

        assert!(
            run_fixtures(&[
                "--loc".to_owned(),
                "1".to_owned(),
                "--loc".to_owned(),
                "2".to_owned()
            ])
            .is_err()
        );
        assert!(run_fixtures(&["--loc".to_owned(), "0".to_owned()]).is_err());
        assert!(run_fixtures(&["--loc".to_owned(), "2000000".to_owned()]).is_err());
        assert!(run_fixtures(&["--out".to_owned(), "out\u{202E}.sn".to_owned()]).is_err());

        let root = Path::new(".");
        assert!(run_verify(root, &["--self-test".to_owned(), "--self-test".to_owned()]).is_err());
        assert!(run_verify(root, &["--file".to_owned(), "a.sn".to_owned()]).is_err());
        assert!(
            run_bpe(
                root,
                &[
                    "--endpoint".to_owned(),
                    "http://127.0.0.1:11434".to_owned(),
                    "--ollama-url".to_owned(),
                    "http://127.0.0.1:11434".to_owned()
                ]
            )
            .is_err()
        );
        assert!(run_bpe(root, &["--model".to_owned(), "m\nx".to_owned()]).is_err());
        assert!(run_sram(&["--self-test".to_owned(), "--self-test".to_owned()]).is_err());
        assert!(run_sram(&["--spsc-ring-bytes".to_owned(), "+64".to_owned()]).is_err());
        assert!(run_g0(root, &["--check-iters".to_owned(), "100001".to_owned()]).is_err());
        assert!(run_g0(root, &["--check-warmup".to_owned(), "10001".to_owned()]).is_err());
        assert!(run_g0(root, &["--iters".to_owned(), "0".to_owned()]).is_err());
        assert!(run_g0(root, &["--rounds".to_owned(), "0".to_owned()]).is_err());
        assert!(
            run_g0(
                root,
                &["--json-out".to_owned(), "a\u{202E}.json".to_owned()]
            )
            .is_err()
        );
    }

    #[test]
    fn temp_dir_guard_creates_private_dir_and_cleans_up() -> Result<(), String> {
        let path = {
            let guard = TempDirGuard::create("sn-bench-priv")?;
            let meta = fs::symlink_metadata(guard.path()).map_err(|e| e.to_string())?;
            assert!(meta.file_type().is_dir() && !meta.file_type().is_symlink());
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                assert_eq!(meta.permissions().mode() & 0o777, 0o700);
            }
            guard.path().to_path_buf()
        };
        assert!(!path.exists());
        Ok(())
    }

    #[test]
    fn bench_sanitizers_strip_escapes_redact_split_secrets_and_bound_output() {
        let dirty = concat!(
            "\x1b[31merr\u{009B}2J\x1b]0;title\x07\u{202E}\u{FE0F} ",
            "SRX-PQC-\rSK1:bench_cr ",
            "Bea\x1b[31mrer bench_jwt ",
            "SRX-SECRET:bench_sec",
        );
        let clean = sanitize_subprocess_snippet(dirty.as_bytes());
        for forbidden in [
            "\x1b",
            "\u{009B}",
            "title",
            "\u{202E}",
            "\u{FE0F}",
            "\r",
            "bench_cr",
            "bench_jwt",
            "bench_sec",
        ] {
            assert!(
                !clean.contains(forbidden),
                "unexpected {forbidden:?} in {clean:?}"
            );
        }
        assert_eq!(clean.matches("[REDACTED:K-INV-12]").count(), 3);

        let long_utf8 = "é".repeat(MAX_BENCH_STDERR_BYTES);
        let trunc = sanitize_subprocess_snippet(long_utf8.as_bytes());
        assert!(trunc.ends_with(" ... [truncated]"), "{trunc:?}");

        assert_eq!(
            sanitize_cmd_first_line("\x1b[31m\u{202E}\u{FE0F}".as_bytes()),
            "unknown"
        );
        assert_eq!(sanitize_cmd_first_line(b""), "unknown");
        let ver = sanitize_cmd_first_line(b"rustc 1.92.0\t\x1b[32mok\x1b[0m\nsecond line");
        assert_eq!(ver, "rustc 1.92.0 ok");
    }

    #[test]
    fn bench_path_validators_reject_traversal_reserved_dash_oversize_and_bidi() {
        assert!(validate_bench_input_path("--corpus", "../probes").is_ok());
        assert!(validate_bench_input_path("--corpus", "").is_err());
        assert!(validate_bench_input_path("--corpus", "--other").is_err());
        assert!(validate_bench_input_path("--corpus", "a\u{202E}b").is_err());
        let oversize = "a".repeat(MAX_BENCH_PATH_BYTES + 1);
        assert!(validate_bench_input_path("--corpus", &oversize).is_err());
        for bad in [
            "   ",
            " ../probes",
            "../probes ",
            "dir/CON",
            "dir/out.",
            "dir/sub /file",
            "dir/out:ads",
            r"dir\CON",
            r"dir\out.\file",
            r"dir\sub \file",
            r"dir\out:ads",
        ] {
            assert!(
                validate_bench_input_path("--corpus", bad).is_err(),
                "expected input rejection for {bad:?}"
            );
        }

        assert!(validate_bench_output_path("--out", "target/out.json").is_ok());
        for bad in [
            "../out.json",
            "--out",
            "   ",
            " target/out.json",
            "target/out.json ",
            "CON.md",
            "dir/CONIN$",
            "COM0",
            "nul .json",
            "dir/out.",
            "dir/sub /out.json",
            "dir/out:ads",
            r"dir\..\escape.json",
            r"dir\CON.json",
            r"dir\COM0",
            r"dir\out.\file",
            r"dir\sub \file",
            r"dir\out:ads",
            "out\u{202E}.json",
            oversize.as_str(),
        ] {
            assert!(
                validate_bench_output_path("--out", bad).is_err(),
                "expected rejection for {bad:?}"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn locate_or_build_srx_sn_rejects_symlink_binary() -> Result<(), String> {
        let tmp = TempDirGuard::create("sn-bench-bin-sym")?;
        let real = tmp.path().join("srx-sn-real");
        let link = tmp.path().join("srx-sn-link");
        fs::write(&real, b"#!/bin/sh\n").map_err(|e| e.to_string())?;
        std::os::unix::fs::symlink(&real, &link).map_err(|e| e.to_string())?;
        assert!(locate_or_build_srx_sn(tmp.path(), Some(&real)).is_ok());
        assert!(locate_or_build_srx_sn(tmp.path(), Some(&link)).is_err());
        Ok(())
    }

    #[test]
    fn remaining_bench_subcommands_validate_paths_and_scrub_unknown_tokens() {
        let s = |xs: &[&str]| xs.iter().map(|v| (*v).to_owned()).collect::<Vec<_>>();
        let root = Path::new(".");

        for bad in [
            s(&["--out", "../escape.sn"]),
            s(&["--out", "CON.sn"]),
            s(&["--out", "--seed"]),
        ] {
            assert!(
                run_fixtures(&bad).is_err(),
                "fixtures should reject {bad:?}"
            );
        }
        for bad in [
            s(&["--json-out", "../escape.json"]),
            s(&["--json-out", "CONIN$"]),
            s(&["--srx-sn", "--self-test"]),
        ] {
            assert!(run_g0(root, &bad).is_err(), "g0 should reject {bad:?}");
        }
        for bad in [
            s(&["--check-tasks", "--self-test"]),
            s(&["--file", "--self-test"]),
            s(&["--srx-sn", "--self-test"]),
        ] {
            assert!(
                run_verify(root, &bad).is_err(),
                "verify should reject {bad:?}"
            );
        }
        assert!(run_bpe(root, &s(&["--srx-sn", "--self-test"])).is_err());
        assert!(run_sram(&s(&["--c-file", "--self-test"])).is_err());
        assert!(run_sram(&s(&["--abi-dir", "--self-test"])).is_err());

        let dirty = "--\x1b[31mSRX-SECRET:b_tok";
        for (label, err) in [
            ("run", run(root, &s(&[dirty])).err().unwrap_or_default()),
            (
                "verify",
                run_verify(root, &s(&[dirty])).err().unwrap_or_default(),
            ),
            ("bpe", run_bpe(root, &s(&[dirty])).err().unwrap_or_default()),
            (
                "fixtures",
                run_fixtures(&s(&[dirty])).err().unwrap_or_default(),
            ),
            ("sram", run_sram(&s(&[dirty])).err().unwrap_or_default()),
            ("g0", run_g0(root, &s(&[dirty])).err().unwrap_or_default()),
        ] {
            assert!(!err.contains('\x1b'), "{label} leaked ESC: {err}");
            assert!(!err.contains("b_tok"), "{label} leaked secret: {err}");
            assert!(
                err.contains("[REDACTED:K-INV-12]"),
                "{label} missing redaction: {err}"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn run_verify_rejects_symlink_srx_sn_binary() -> Result<(), String> {
        let tmp = TempDirGuard::create("sn-bench-verify-sym")?;
        let sn_file = tmp.path().join("ok.sn");
        write_atomic_nofollow(&sn_file, b"pub fn encode() -> U64 ! {} { 0 }\n")?;
        let real = tmp.path().join("srx-sn-real");
        let link = tmp.path().join("srx-sn-link");
        fs::write(&real, b"#!/bin/sh\nexit 0\n").map_err(|e| e.to_string())?;
        std::os::unix::fs::symlink(&real, &link).map_err(|e| e.to_string())?;

        let err = run_verify(
            tmp.path(),
            &[
                "--verifier".to_owned(),
                "unit_roundtrip".to_owned(),
                "--file".to_owned(),
                sn_file.to_string_lossy().into_owned(),
                "--srx-sn".to_owned(),
                link.to_string_lossy().into_owned(),
            ],
        );
        assert!(err.is_err());
        Ok(())
    }
}
