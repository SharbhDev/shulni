//! `cargo xtask bench llg`: `G15` llguidance per-token mask latency receipt.
//!
//! `std`-only orchestration. The MIT `llguidance` stack lives in the excluded
//! `bench/llguidance` crate; this runner never links it. Steps:
//!
//! 1. Export the live Lark grammar with `srx-sn grammar-ebnf`.
//! 2. Fetch the pinned `Qwen2.5-Coder` `tokenizer.json` with `curl` into `.srx/llg-cache/`
//!    and verify its SHA-256 (or use `--synthetic` for the single-byte tokenizer).
//! 3. Replay the `.sn` corpus through `sn-bench-llg` and time every `compute_mask()`.
//! 4. Sample host load before and after. Publish the receipt only from a quiet host.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::bench::{
    locate_or_build_srx_sn, next_flag_value, parse_usize_flag, resolve_input_path,
    run_cmd_first_line, validate_bench_input_path, validate_bench_output_path,
    write_atomic_nofollow,
};

/// Pinned `Qwen/Qwen2.5-Coder-7B-Instruct` revision (`Apache-2.0`, not vendored).
pub const QWEN_TOKENIZER_REV: &str = "c03e6d358207e414f1eca0bb1891e29f1db0e242";
/// SHA-256 of `tokenizer.json` at [`QWEN_TOKENIZER_REV`].
pub const QWEN_TOKENIZER_SHA256: &str =
    "c0382117ea329cdf097041132f6d735924b697924d6f6fc3945713e96ce87539";
const QWEN_TOKENIZER_REPO: &str = "Qwen/Qwen2.5-Coder-7B-Instruct";
/// Exact `llguidance` version pinned in `bench/llguidance/Cargo.toml` (spec `OQ-4`).
pub const LLGUIDANCE_VERSION: &str = "1.11.0";
/// A host is quiet when the 1-minute load average is at most this fraction of logical cores.
pub const QUIET_LOAD_RATIO: f64 = 0.5;
const DEFAULT_CORPUS: [&str; 6] = ["stdlib", "learn", "wave1", "wave3", "wave4", "probes"];
const DEFAULT_RECEIPT: &str = "bench/llguidance/RESULTS.md";
const MAX_WARMUP: usize = 20;
const MAX_CORPUS_FILES: usize = 4_096;
const MAX_CORPUS_DEPTH: usize = 32;
const MAX_CORPUS_ENTRIES: usize = 65_536;
const MAX_TOKENIZER_BYTES: u64 = 64 * 1024 * 1024;
const MAX_TASKS_YAML_BYTES: u64 = 2 * 1024 * 1024;
const MAX_ERR_TOKEN_BYTES: usize = 64;

/// Gate outcome for one benchmark run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Quiet host, at least one accepted file, and `p95 <= threshold`.
    Pass,
    /// Quiet host, but `p95 > threshold` or zero accepted files.
    Fail,
    /// Loaded host: the latency numbers do not count as evidence.
    Invalid,
}

impl Verdict {
    fn label(self) -> &'static str {
        match self {
            Self::Pass => "PASS",
            Self::Fail => "FAIL",
            Self::Invalid => "INVALID (loaded host)",
        }
    }
}

/// Parses the 1-minute load average from `sysctl -n vm.loadavg` or `/proc/loadavg` text.
pub fn parse_loadavg(raw: &str) -> Option<f64> {
    raw.split_whitespace()
        .map(|t| t.trim_matches(|c| c == '{' || c == '}'))
        .find(|t| !t.is_empty())
        .and_then(|t| t.parse::<f64>().ok())
        .filter(|v| v.is_finite() && *v >= 0.0)
}

/// Returns `true` when `load1 <= cores * QUIET_LOAD_RATIO`.
pub fn is_quiet(load1: f64, cores: usize) -> bool {
    cores > 0 && load1 <= cores as f64 * QUIET_LOAD_RATIO
}

/// Reads `llguidance_p95_max_ms` from `bench/llm/tasks.yaml` text.
pub fn parse_p95_threshold(tasks_yaml: &str) -> Option<f64> {
    tasks_yaml.lines().find_map(|line| {
        let rest = line.trim().strip_prefix("llguidance_p95_max_ms:")?;
        rest.split('#')
            .next()?
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite() && *v > 0.0)
    })
}

/// Extracts a top-level numeric field such as `"p95_ms":1.234` from one JSON line.
pub fn json_field_f64(json: &str, key: &str) -> Option<f64> {
    let needle = format!("\"{key}\":");
    let start = json.find(&needle)? + needle.len();
    let tail = &json[start..];
    let end = tail
        .find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-' || c == 'e' || c == 'E'))
        .unwrap_or(tail.len());
    tail[..end].parse::<f64>().ok()
}

/// Extracts a top-level string field such as `"tokenizer":"x"` from one JSON line.
pub fn json_field_str<'a>(json: &'a str, key: &str) -> Option<&'a str> {
    let needle = format!("\"{key}\":\"");
    let start = json.find(&needle)? + needle.len();
    let tail = &json[start..];
    Some(&tail[..tail.find('"')?])
}

/// Combines host load, accepted file count, and `p95` into a gate verdict.
pub fn verdict(quiet: bool, files_accepted: u64, p95_ms: f64, threshold_ms: f64) -> Verdict {
    if !quiet {
        Verdict::Invalid
    } else if files_accepted > 0 && p95_ms <= threshold_ms {
        Verdict::Pass
    } else {
        Verdict::Fail
    }
}

/// Inputs for [`render_receipt`].
pub struct ReceiptInput<'a> {
    pub date_utc: &'a str,
    pub git_head: &'a str,
    pub host: &'a str,
    pub cores: usize,
    pub load_before: f64,
    pub load_after: f64,
    pub tokenizer: &'a str,
    pub threshold_ms: f64,
    pub verdict: Verdict,
    pub summary_json: &'a str,
    pub command: &'a str,
}

/// Renders the ASD-STE100 Markdown receipt for one run.
pub fn render_receipt(r: &ReceiptInput<'_>) -> String {
    let f = |k: &str| json_field_f64(r.summary_json, k).unwrap_or(-1.0);
    let mut out = String::new();
    let _ = writeln!(out, "# llguidance Mask Latency Receipt (`G15`)\n");
    let _ = writeln!(out, "* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)");
    let _ = writeln!(out, "* **Version:** `0.0.1`");
    let _ = writeln!(out, "* **Status:** Generated receipt");
    let _ = writeln!(out, "* **Standard:** ASD-STE100 Issue 9\n");
    let _ = writeln!(
        out,
        "`cargo xtask bench llg` generates this file. Do not edit it by hand.\n"
    );
    let _ = writeln!(out, "## Verdict\n");
    let _ = writeln!(
        out,
        "**{}**: `p95 = {:.3} ms` against the `G15` limit of `{:.0} ms`.\n",
        r.verdict.label(),
        f("p95_ms"),
        r.threshold_ms
    );
    if r.verdict == Verdict::Invalid {
        let _ = writeln!(
            out,
            "The host load exceeded `{QUIET_LOAD_RATIO}` times the logical core count. These numbers do not count as `G15` evidence.\n"
        );
    }
    let _ = writeln!(out, "## Run\n");
    let _ = writeln!(out, "| Field | Value |\n| :--- | :--- |");
    let _ = writeln!(out, "| Date (UTC) | `{}` |", r.date_utc);
    let _ = writeln!(out, "| Commit | `{}` |", r.git_head);
    let _ = writeln!(out, "| Host | `{}` |", r.host);
    let _ = writeln!(out, "| Logical cores | `{}` |", r.cores);
    let _ = writeln!(
        out,
        "| Load average (1 min, before / after) | `{:.2}` / `{:.2}` |",
        r.load_before, r.load_after
    );
    let _ = writeln!(out, "| `llguidance` | `{LLGUIDANCE_VERSION}` (`MIT`) |");
    let _ = writeln!(out, "| Tokenizer | `{}` |", r.tokenizer);
    let _ = writeln!(out, "| Vocabulary size | `{}` |", f("vocab_size"));
    let _ = writeln!(
        out,
        "| Corpus files (accepted / total) | `{}` / `{}` |",
        f("files_accepted"),
        f("files")
    );
    let _ = writeln!(out, "| Mask samples | `{}` |", f("mask_samples"));
    let _ = writeln!(out, "| Command | `{}` |\n", r.command);
    let _ = writeln!(out, "## Per-Token `compute_mask()` Latency\n");
    let _ = writeln!(out, "| Statistic | Milliseconds |\n| :--- | ---: |");
    for (label, key) in [
        ("p50", "p50_ms"),
        ("p95", "p95_ms"),
        ("p99", "p99_ms"),
        ("max", "max_ms"),
        ("mean", "mean_ms"),
    ] {
        let _ = writeln!(out, "| {label} | {:.3} |", f(key));
    }
    let _ = writeln!(out, "\n## Method\n");
    let _ = writeln!(
        out,
        "* The runner exports the grammar with `srx-sn grammar-ebnf` and loads it with `TopLevelGrammar::from_lark`."
    );
    let _ = writeln!(
        out,
        "* Each corpus file replays token by token through one `Matcher`. The runner times each `compute_mask()` call with `Instant`."
    );
    let _ = writeln!(
        out,
        "* Files that the Wave 0 grammar subset rejects stop at the first rejected token. Their samples do not count."
    );
    let _ = writeln!(
        out,
        "* Percentiles use the nearest-rank method over all samples from accepted files after warmup.\n"
    );
    let _ = writeln!(
        out,
        "## Raw Summary\n\n```json\n{}\n```",
        r.summary_json.trim()
    );
    out
}

struct LlgArgs {
    tokenizer: Option<PathBuf>,
    synthetic: bool,
    warmup: usize,
    corpus: Vec<PathBuf>,
    out: PathBuf,
    allow_loaded: bool,
    srx_sn: Option<PathBuf>,
}

fn parse_args(repo_root: &Path, args: &[String]) -> Result<LlgArgs, String> {
    let mut parsed = LlgArgs {
        tokenizer: None,
        synthetic: false,
        warmup: 1,
        corpus: Vec::new(),
        out: repo_root.join(DEFAULT_RECEIPT),
        allow_loaded: false,
        srx_sn: None,
    };
    let mut seen = BTreeSet::new();
    let mut i = 0;
    while i < args.len() {
        let flag = args[i].as_str();
        match flag {
            "--tokenizer" => {
                if !seen.insert(flag) {
                    return Err("Duplicate bench llg flag: '--tokenizer'".to_owned());
                }
                let v = next_flag_value(args, &mut i, flag)?;
                validate_bench_input_path(flag, &v)?;
                parsed.tokenizer = Some(resolve_input_path(repo_root, &v));
            }
            "--synthetic" => {
                if !seen.insert(flag) {
                    return Err("Duplicate bench llg flag: '--synthetic'".to_owned());
                }
                parsed.synthetic = true;
            }
            "--warmup" => {
                if !seen.insert(flag) {
                    return Err("Duplicate bench llg flag: '--warmup'".to_owned());
                }
                let v = next_flag_value(args, &mut i, flag)?;
                let n = parse_usize_flag(&v, flag)?;
                if n > MAX_WARMUP {
                    return Err(format!("--warmup must be <= {MAX_WARMUP}"));
                }
                parsed.warmup = n;
            }
            "--corpus" => {
                let v = next_flag_value(args, &mut i, flag)?;
                validate_bench_input_path(flag, &v)?;
                parsed.corpus.push(resolve_input_path(repo_root, &v));
            }
            "--out" => {
                if !seen.insert(flag) {
                    return Err("Duplicate bench llg flag: '--out'".to_owned());
                }
                let v = next_flag_value(args, &mut i, flag)?;
                validate_bench_output_path("--out", &v)?;
                parsed.out = resolve_input_path(repo_root, &v);
            }
            "--srx-sn" => {
                if !seen.insert(flag) {
                    return Err("Duplicate bench llg flag: '--srx-sn'".to_owned());
                }
                let v = next_flag_value(args, &mut i, flag)?;
                validate_bench_input_path(flag, &v)?;
                parsed.srx_sn = Some(resolve_input_path(repo_root, &v));
            }
            "--allow-loaded" => {
                if !seen.insert(flag) {
                    return Err("Duplicate bench llg flag: '--allow-loaded'".to_owned());
                }
                parsed.allow_loaded = true;
            }
            "-h" | "--help" => {
                print_usage();
                return Err("help requested".to_owned());
            }
            other => {
                let safe = crate::scrub_terminal_text(other, MAX_ERR_TOKEN_BYTES, false);
                return Err(format!("Unknown bench llg flag '{safe}'."));
            }
        }
        i += 1;
    }
    if parsed.synthetic && parsed.tokenizer.is_some() {
        return Err("--synthetic and --tokenizer are mutually exclusive.".to_owned());
    }
    if parsed.corpus.is_empty() {
        parsed.corpus = DEFAULT_CORPUS.iter().map(|d| repo_root.join(d)).collect();
    }
    Ok(parsed)
}

fn print_usage() {
    println!(
        "Usage: cargo xtask bench llg [--synthetic | --tokenizer <tokenizer.json>] [--warmup <n>]"
    );
    println!(
        "                            [--corpus <dir>]... [--out <RESULTS.md>] [--allow-loaded]"
    );
}

fn collect_sn(dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
    crate::reject_symlink_ancestors(dir)?;
    let mut visited = 0usize;
    collect_sn_depth(dir, out, 0, &mut visited)
}

fn collect_sn_depth(
    dir: &Path,
    out: &mut Vec<PathBuf>,
    depth: usize,
    visited: &mut usize,
) -> Result<(), String> {
    if depth > MAX_CORPUS_DEPTH {
        return Err(format!("corpus nesting exceeds {MAX_CORPUS_DEPTH} levels"));
    }
    let Ok(meta) = fs::symlink_metadata(dir) else {
        return Ok(());
    };
    if crate::is_symlink_or_reparse(&meta) {
        return Ok(());
    }
    if meta.file_type().is_file() {
        if dir.extension().is_some_and(|e| e == "sn") {
            out.push(dir.to_path_buf());
        }
        return Ok(());
    }
    if !meta.file_type().is_dir() {
        return Ok(());
    }
    let mut entries: Vec<PathBuf> = Vec::new();
    for entry in fs::read_dir(dir).map_err(|e| format!("read_dir '{}': {e}", dir.display()))? {
        if *visited >= MAX_CORPUS_ENTRIES {
            return Err(format!(
                "corpus directory scan exceeds {MAX_CORPUS_ENTRIES} entries"
            ));
        }
        *visited += 1;
        let entry = entry.map_err(|e| format!("read_dir entry '{}': {e}", dir.display()))?;
        entries.push(entry.path());
    }
    entries.sort();
    for p in entries {
        if p.file_name().is_some_and(|n| n == "target") {
            continue;
        }
        collect_sn_depth(&p, out, depth + 1, visited)?;
        if out.len() > MAX_CORPUS_FILES {
            return Err(format!("corpus exceeds {MAX_CORPUS_FILES} files"));
        }
    }
    Ok(())
}

fn sample_load() -> Option<f64> {
    if let Ok(raw) = fs::read_to_string("/proc/loadavg") {
        return parse_loadavg(&raw);
    }
    let out = Command::new("sysctl")
        .args(["-n", "vm.loadavg"])
        .output()
        .ok()?;
    parse_loadavg(&String::from_utf8_lossy(&out.stdout))
}

fn ensure_tokenizer(repo_root: &Path) -> Result<PathBuf, String> {
    let dir = repo_root.join(".srx").join("llg-cache");
    let path = dir.join(format!("qwen2.5-coder-{QWEN_TOKENIZER_REV}-tokenizer.json"));
    crate::ensure_safe_dir_nofollow(&dir)?;
    crate::reject_symlink_or_nonfile(&path)?;
    if !path.exists() {
        let url = format!(
            "https://huggingface.co/{QWEN_TOKENIZER_REPO}/resolve/{QWEN_TOKENIZER_REV}/tokenizer.json"
        );
        let tmp = dir.join(format!(".tokenizer.{}.part", std::process::id()));
        crate::reject_symlink_or_nonfile(&tmp)?;
        let status = Command::new("curl")
            .args(["-sfL", "--proto", "=https", "--max-time", "300", "-o"])
            .arg(&tmp)
            .arg(&url)
            .status()
            .map_err(|e| format!("curl: {e}"))?;
        if !status.success() {
            let _ = fs::remove_file(&tmp);
            return Err(format!("download failed: {url} (use --synthetic offline)"));
        }
        let bytes = match crate::read_regular_bytes_capped(&tmp, MAX_TOKENIZER_BYTES) {
            Ok(b) => b,
            Err(e) => {
                let _ = fs::remove_file(&tmp);
                return Err(e);
            }
        };
        let digest = crate::sha256::sha256_hex(&bytes);
        if digest != QWEN_TOKENIZER_SHA256 {
            let _ = fs::remove_file(&tmp);
            return Err(format!(
                "tokenizer SHA-256 mismatch for '{}': got {digest}, want {QWEN_TOKENIZER_SHA256}",
                path.display()
            ));
        }
        let commit_res = write_atomic_nofollow(&path, &bytes);
        let _ = fs::remove_file(&tmp);
        commit_res?;
        return Ok(path);
    }
    let bytes = crate::read_regular_bytes_capped(&path, MAX_TOKENIZER_BYTES)?;
    let digest = crate::sha256::sha256_hex(&bytes);
    if digest != QWEN_TOKENIZER_SHA256 {
        return Err(format!(
            "tokenizer SHA-256 mismatch for '{}': got {digest}, want {QWEN_TOKENIZER_SHA256}",
            path.display()
        ));
    }
    Ok(path)
}

/// Entry point for `cargo xtask bench llg`.
pub fn run_llg(repo_root: &Path, args: &[String]) -> Result<(), String> {
    let a = parse_args(repo_root, args)?;
    let threshold = crate::read_regular_utf8_capped(
        &repo_root.join("bench/llm/tasks.yaml"),
        MAX_TASKS_YAML_BYTES,
    )
    .ok()
    .and_then(|t| parse_p95_threshold(&t))
    .ok_or("bench/llm/tasks.yaml lacks llguidance_p95_max_ms")?;

    let work = repo_root.join("target").join("llg");
    crate::ensure_safe_dir_nofollow(&work)?;
    let srx_sn = locate_or_build_srx_sn(repo_root, a.srx_sn.as_deref())?;
    let grammar_out = Command::new(&srx_sn)
        .arg("grammar-ebnf")
        .output()
        .map_err(|e| format!("srx-sn grammar-ebnf: {e}"))?;
    if !grammar_out.status.success() || grammar_out.stdout.is_empty() {
        return Err("srx-sn grammar-ebnf failed".to_owned());
    }
    let grammar = work.join("grammar.lark");
    write_atomic_nofollow(&grammar, &grammar_out.stdout)?;

    let (tok_arg, tok_label) = if a.synthetic {
        (
            None,
            "synthetic single-byte (llguidance ApproximateTokEnv)".to_owned(),
        )
    } else if let Some(p) = a.tokenizer.clone() {
        let label = format!("custom {}", p.display());
        (Some(p), label)
    } else {
        let p = ensure_tokenizer(repo_root)?;
        (
            Some(p),
            format!(
                "{QWEN_TOKENIZER_REPO}@{} tokenizer.json (sha256 {})",
                &QWEN_TOKENIZER_REV[..12],
                &QWEN_TOKENIZER_SHA256[..12]
            ),
        )
    };

    let mut files = Vec::new();
    for dir in &a.corpus {
        collect_sn(dir, &mut files)?;
    }
    if files.is_empty() {
        return Err("no .sn corpus files found".to_owned());
    }

    let manifest = repo_root.join("bench/llguidance/Cargo.toml");
    let build = Command::new("cargo")
        .args(["build", "--release", "--quiet", "--manifest-path"])
        .arg(&manifest)
        .status()
        .map_err(|e| format!("cargo build sn-bench-llg: {e}"))?;
    if !build.success() {
        return Err("cargo build of bench/llguidance failed".to_owned());
    }
    let bin = repo_root.join("bench/llguidance/target/release/sn-bench-llg");

    let cores = std::thread::available_parallelism().map_or(1, std::num::NonZero::get);
    let load_before = sample_load().unwrap_or(f64::INFINITY);
    let mut cmd = Command::new(&bin);
    cmd.arg("--grammar").arg(&grammar);
    cmd.args(["--warmup", &a.warmup.to_string()]);
    if let Some(t) = &tok_arg {
        cmd.arg("--tokenizer").arg(t);
    }
    cmd.args(&files);
    let out = cmd.output().map_err(|e| format!("sn-bench-llg: {e}"))?;
    let load_after = sample_load().unwrap_or(f64::INFINITY);
    if !out.status.success() {
        return Err(format!(
            "sn-bench-llg failed: {}",
            crate::scrub_terminal_text(&String::from_utf8_lossy(&out.stderr), 4_096, true)
        ));
    }
    let summary = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    println!("{summary}");

    let quiet = is_quiet(load_before, cores) && is_quiet(load_after, cores);
    let accepted = json_field_f64(&summary, "files_accepted").unwrap_or(0.0) as u64;
    let p95 = json_field_f64(&summary, "p95_ms").unwrap_or(f64::INFINITY);
    let v = verdict(quiet, accepted, p95, threshold);
    let command = format!(
        "cargo xtask bench llg{}",
        if a.synthetic { " --synthetic" } else { "" }
    );
    let receipt = render_receipt(&ReceiptInput {
        date_utc: &run_cmd_first_line("date", &["-u", "+%Y-%m-%dT%H:%M:%SZ"]),
        git_head: &run_cmd_first_line("git", &["rev-parse", "--short=12", "HEAD"]),
        host: &run_cmd_first_line("uname", &["-sm"]),
        cores,
        load_before,
        load_after,
        tokenizer: &tok_label,
        threshold_ms: threshold,
        verdict: v,
        summary_json: &summary,
        command: &command,
    });
    let target = if quiet || a.allow_loaded {
        a.out.clone()
    } else {
        work.join("RESULTS.loaded.md")
    };
    if let Some(parent) = target.parent() {
        crate::ensure_safe_dir_nofollow(parent)?;
    }
    write_atomic_nofollow(&target, receipt.as_bytes())?;
    println!("{}: receipt written to {}", v.label(), target.display());
    match v {
        Verdict::Pass => Ok(()),
        Verdict::Fail => Err(format!(
            "G15 llguidance p95 {p95:.3} ms > {threshold} ms or no accepted files"
        )),
        Verdict::Invalid => Err(format!(
            "host load {load_before:.2}/{load_after:.2} exceeds {QUIET_LOAD_RATIO} x {cores} cores; receipt not published (rerun on a quiet host)"
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_macos_and_linux_loadavg() {
        assert_eq!(parse_loadavg("{ 3.21 2.10 1.50 }\n"), Some(3.21));
        assert_eq!(parse_loadavg("0.50 0.40 0.30 1/200 1234\n"), Some(0.5));
        assert_eq!(parse_loadavg(""), None);
        assert_eq!(parse_loadavg("{ nan }"), None);
    }

    #[test]
    fn quiet_requires_load_at_most_half_the_cores() {
        assert!(is_quiet(4.0, 8));
        assert!(!is_quiet(4.1, 8));
        assert!(!is_quiet(75.0, 16));
        assert!(!is_quiet(0.0, 0));
        assert!(!is_quiet(f64::INFINITY, 8));
    }

    #[test]
    fn reads_threshold_from_tasks_yaml() {
        assert_eq!(
            parse_p95_threshold("schema: 1\nllguidance_p95_max_ms: 50 # G15\n"),
            Some(50.0)
        );
        assert_eq!(parse_p95_threshold("llguidance_p95_max_ms: -1\n"), None);
        assert_eq!(parse_p95_threshold("other: 2\n"), None);
    }

    #[test]
    fn repo_tasks_yaml_pins_fifty_ms() -> Result<(), String> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let text =
            fs::read_to_string(root.join("bench/llm/tasks.yaml")).map_err(|e| e.to_string())?;
        assert_eq!(parse_p95_threshold(&text), Some(50.0));
        Ok(())
    }

    #[test]
    fn extracts_json_fields() {
        let j = r#"{"tokenizer":"q","files_accepted":3,"p95_ms":1.250,"rejected":[]}"#;
        assert_eq!(json_field_f64(j, "p95_ms"), Some(1.25));
        assert_eq!(json_field_f64(j, "files_accepted"), Some(3.0));
        assert_eq!(json_field_str(j, "tokenizer"), Some("q"));
        assert_eq!(json_field_f64(j, "missing"), None);
    }

    #[test]
    fn verdict_rejects_loaded_hosts_and_slow_or_empty_runs() {
        assert_eq!(verdict(true, 5, 10.0, 50.0), Verdict::Pass);
        assert_eq!(verdict(true, 5, 50.0, 50.0), Verdict::Pass);
        assert_eq!(verdict(true, 5, 50.1, 50.0), Verdict::Fail);
        assert_eq!(verdict(true, 0, 1.0, 50.0), Verdict::Fail);
        assert_eq!(verdict(false, 5, 1.0, 50.0), Verdict::Invalid);
    }

    #[test]
    fn receipt_records_load_and_marks_loaded_runs_invalid() {
        let summary = r#"{"vocab_size":151665,"files":4,"files_accepted":3,"mask_samples":900,"p50_ms":0.1,"p95_ms":0.4,"p99_ms":0.9,"max_ms":2.0,"mean_ms":0.2}"#;
        let input = ReceiptInput {
            date_utc: "2026-12-30T00:00:00Z",
            git_head: "abc",
            host: "Darwin arm64",
            cores: 16,
            load_before: 75.0,
            load_after: 70.0,
            tokenizer: "qwen",
            threshold_ms: 50.0,
            verdict: Verdict::Invalid,
            summary_json: summary,
            command: "cargo xtask bench llg",
        };
        let md = render_receipt(&input);
        assert!(md.contains("* **Standard:** ASD-STE100 Issue 9"));
        assert!(md.contains("**INVALID (loaded host)**"));
        assert!(md.contains("`75.00` / `70.00`"));
        assert!(md.contains("| p95 | 0.400 |"));
        assert!(md.contains("do not count as `G15` evidence"));
    }

    #[test]
    fn collect_sn_rejects_excessive_nesting() -> Result<(), String> {
        let tmp = crate::bench::TempDirGuard::create("llg-depth")?;
        let mut cur = tmp.path().to_path_buf();
        for i in 0..=(MAX_CORPUS_DEPTH + 1) {
            cur = cur.join(format!("d{i}"));
        }
        fs::create_dir_all(&cur).map_err(|e| e.to_string())?;
        let mut files = Vec::new();
        assert!(collect_sn(tmp.path(), &mut files).is_err());
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn ensure_tokenizer_rejects_symlink_dir_and_file() -> Result<(), String> {
        let tmp = crate::bench::TempDirGuard::create("llg-sym")?;
        let outside = tmp.path().join("outside");
        fs::create_dir_all(&outside).map_err(|e| e.to_string())?;
        let repo_sym_dir = tmp.path().join("repo-sym-dir");
        fs::create_dir_all(repo_sym_dir.join(".srx")).map_err(|e| e.to_string())?;
        std::os::unix::fs::symlink(&outside, repo_sym_dir.join(".srx").join("llg-cache"))
            .map_err(|e| e.to_string())?;
        assert!(ensure_tokenizer(&repo_sym_dir).is_err());

        let repo_sym_file = tmp.path().join("repo-sym-file");
        let cache = repo_sym_file.join(".srx").join("llg-cache");
        fs::create_dir_all(&cache).map_err(|e| e.to_string())?;
        let outside_tok = outside.join("tok.json");
        fs::write(&outside_tok, b"{}").map_err(|e| e.to_string())?;
        let target = cache.join(format!("qwen2.5-coder-{QWEN_TOKENIZER_REV}-tokenizer.json"));
        std::os::unix::fs::symlink(&outside_tok, &target).map_err(|e| e.to_string())?;
        assert!(ensure_tokenizer(&repo_sym_file).is_err());
        Ok(())
    }

    #[test]
    fn parse_args_rejects_duplicates_warmup_overflow_bad_paths_and_scrubs_unknown() {
        let s = |xs: &[&str]| xs.iter().map(|v| (*v).to_owned()).collect::<Vec<_>>();
        let root = Path::new(".");
        let ok = parse_args(root, &s(&["--corpus", "a", "--corpus", "b", "--synthetic"]));
        assert!(ok.is_ok());

        for bad in [
            s(&["--synthetic", "--synthetic"]),
            s(&["--tokenizer", "a.json", "--tokenizer", "b.json"]),
            s(&["--warmup", "1", "--warmup", "2"]),
            s(&["--warmup", "21"]),
            s(&["--out", "a.md", "--out", "b.md"]),
            s(&["--srx-sn", "a", "--srx-sn", "b"]),
            s(&["--allow-loaded", "--allow-loaded"]),
            s(&["--tokenizer", "--synthetic"]),
            s(&["--corpus", "--synthetic"]),
            s(&["--srx-sn", "--synthetic"]),
            s(&["--out", "../escape.md"]),
            s(&["--out", "CON.md"]),
            s(&["--out", "dir/nul .md"]),
        ] {
            assert!(
                parse_args(root, &bad).is_err(),
                "expected rejection for {bad:?}"
            );
        }

        let err = parse_args(root, &s(&["--\x1b[31mSRX-SECRET:tok"]))
            .err()
            .unwrap_or_default();
        assert!(!err.contains('\x1b'), "raw ESC leaked: {err}");
        assert!(!err.contains("tok"), "secret leaked: {err}");
        assert!(
            err.contains("[REDACTED:K-INV-12]"),
            "expected redaction: {err}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn collect_sn_rejects_symlink_ancestor_and_skips_symlink_entries() -> Result<(), String> {
        let tmp = crate::bench::TempDirGuard::create("llg-sym-anc")?;
        let real = tmp.path().join("real");
        let link = tmp.path().join("link");
        let outside = tmp.path().join("outside");
        fs::create_dir_all(real.join("sub")).map_err(|e| e.to_string())?;
        fs::create_dir_all(&outside).map_err(|e| e.to_string())?;
        fs::write(real.join("ok.sn"), "fn main() -> i32 { 0 }\n").map_err(|e| e.to_string())?;
        fs::write(outside.join("escape.sn"), "fn main() -> i32 { 1 }\n")
            .map_err(|e| e.to_string())?;
        std::os::unix::fs::symlink(&real, &link).map_err(|e| e.to_string())?;
        std::os::unix::fs::symlink(outside.join("escape.sn"), real.join("sym.sn"))
            .map_err(|e| e.to_string())?;
        std::os::unix::fs::symlink(&outside, real.join("sym_dir")).map_err(|e| e.to_string())?;
        let mut files = Vec::new();
        assert!(collect_sn(&link.join("sub"), &mut files).is_err());
        collect_sn(&real, &mut files)?;
        assert_eq!(files, vec![real.join("ok.sn")]);
        Ok(())
    }
}
