//! Pure-Rust zero-dependency `G2` local-LLM evaluation and BPE budget harness (`cargo xtask g2`).
//!
//! Communicates with local Ollama over `std::net::TcpStream` HTTP/1.1, reads protected
//! `bench/llm/tasks.yaml` without modifying it, grades all 20 verifier labels
//! plus live `srx-sn check` on `.sn` arms, and reports task-clustered 95% bootstrap CIs.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs::{self, DirBuilder};
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const MAX_G2_FILE_BYTES: u64 = 4 * 1024 * 1024;
const MAX_HTTP_RESPONSE_BYTES: u64 = 16 * 1024 * 1024;
const MAX_G2_SEEDS: usize = 64;
const MAX_G2_DIAG_BYTES: usize = 2_048;
const MAX_HTTP_HEADERS: usize = 128;
const MAX_HTTP_CHUNKS: usize = 4_096;
const HELDOUT_TASKS: &str = "bench/llm/heldout_tasks.yaml";
const EVAL_MANIFEST: &str = "bench/blood/eval.yaml";

fn sanitize_g2_diag(raw: &str) -> String {
    crate::scrub_terminal_text(raw.trim(), MAX_G2_DIAG_BYTES, true)
}

fn sanitize_g2_token(raw: &str) -> String {
    crate::scrub_terminal_text(raw, 128, false)
}

struct TempDirGuard(PathBuf);

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn read_regular_utf8_capped(path: &Path, max_bytes: u64) -> Result<String, String> {
    crate::read_regular_utf8_capped(path, max_bytes)
}

const DEFAULT_MODEL: &str = "qwen2.5-coder:7b";
const DEFAULT_ENDPOINT: &str = "http://127.0.0.1:11434";
const STDLIB_INDEX_MAX_TOKENS: u64 = 2000;
const CRYPTO_INDEX_MAX_TOKENS: u64 = 260;
const GUIDE_CARD_MAX_TOKENS: u64 = 400;
const TURN_PROMPT_MAX_TOKENS: u64 = 4000;
const MAX_COMPLETION_TOKENS: u64 = 1024;
const REPAIR_CODE_CHARS: usize = 2400;
const REPAIR_DIAG_CHARS: usize = 1800;
const REVISION_TRIGGER_PP: f64 = 10.0;
const BOOTSTRAP_RESAMPLES: usize = 2000;
const HTTP_TIMEOUT_SECS: u64 = 600;

const GUIDE_TOPICS: [&str; 9] = [
    "base", "slice", "lease", "math", "crypto", "sys", "entropy", "reactor", "spsc",
];

const BLOOD_GUIDE_CARD: &str = "\
# Blood Reference Card (anomalyco/blood pin 5b223545, MIT)
# Module: namespace g2eval
# Variables: mutable by default (`let acc: u64 = 0`); do not write `let mut`
# Functions: pub fn f(x: u32) -> u64 needs { std.sys.Fs } fails { std.sys.IoError } { body }
# Types: u8, u32, u64, i32, i64, bool, str, [T; N], Option<T>, Vec<T>
# Variants: .Some(v), .None, .Ok(v), .Err(e); cast with x.to_u64() not `as`
# Wrapping math: annotate @overflow(wrap) on wrapping functions
# Contracts: requires x > 0  ensures { r => r >= x }
# Security: never clone/compare/format secret handles; use ct_eq(a, b)
";

const FORBIDDEN_KEYWORDS: [&str; 8] = [
    "async", "await", "unsafe", "macro", "dyn", "yield", "goto", "setjmp",
];

#[derive(Clone, Debug, PartialEq, Eq)]
struct TaskSpec {
    id: String,
    split: Split,
    category: String,
    title: String,
    target_loc: u32,
    prompt_budget_tokens: u32,
    verifier: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Split {
    Tuning,
    Heldout,
}

impl Split {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Tuning => "tuning",
            Self::Heldout => "heldout",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Arm {
    RawRust,
    ConstrainedRust,
    ShulniMinimal,
    ShulniWithGuidePull,
    BloodWithGuide,
}

impl Arm {
    fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim() {
            "raw_rust" => Ok(Self::RawRust),
            "constrained_rust" => Ok(Self::ConstrainedRust),
            "shulni_minimal" | "shulini_minimal" => Ok(Self::ShulniMinimal),
            "shulni_with_guide_pull" => Ok(Self::ShulniWithGuidePull),
            "blood_with_guide" => Ok(Self::BloodWithGuide),
            other => Err(format!("Unknown G2 arm '{}'.", sanitize_g2_token(other))),
        }
    }

    const fn as_str(self) -> &'static str {
        match self {
            Self::RawRust => "raw_rust",
            Self::ConstrainedRust => "constrained_rust",
            Self::ShulniMinimal => "shulni_minimal",
            Self::ShulniWithGuidePull => "shulni_with_guide_pull",
            Self::BloodWithGuide => "blood_with_guide",
        }
    }

    const fn is_shulni(self) -> bool {
        matches!(self, Self::ShulniMinimal | Self::ShulniWithGuidePull)
    }

    const fn fence_lang(self) -> &'static str {
        match self {
            Self::RawRust | Self::ConstrainedRust => "rust",
            Self::ShulniMinimal | Self::ShulniWithGuidePull => "sn",
            Self::BloodWithGuide => "blood",
        }
    }
}

#[derive(Clone, Debug)]
struct TrialRecord {
    arm: Arm,
    task_id: String,
    split: Split,
    category: String,
    seed: u64,
    verifier_pass_1: bool,
    compiler_pass_1: Option<bool>,
    pass_1: bool,
    verifier_pass_repair: bool,
    compiler_pass_repair: Option<bool>,
    pass_repair: bool,
    prompt_tokens_turn1: u64,
    prompt_tokens_max: u64,
    prompt_tokens_total: u64,
    eval_tokens_total: u64,
    elapsed_ms: u64,
    verifier_detail: String,
    compiler_detail: String,
}

#[derive(Clone, Debug)]
struct ArmSummary {
    arm: String,
    tasks: usize,
    trials: usize,
    compiler_graded: bool,
    verifier_pass_1_rate: f64,
    verifier_pass_repair_rate: f64,
    compiler_pass_1_rate: Option<f64>,
    compiler_pass_repair_rate: Option<f64>,
    pass_1_rate: f64,
    pass_1_ci_low: f64,
    pass_1_ci_high: f64,
    pass_repair_rate: f64,
    pass_repair_ci_low: f64,
    pass_repair_ci_high: f64,
    pqc_pass_1_rate: f64,
    pqc_pass_repair_rate: f64,
    pqc_trials: usize,
    max_prompt_tokens: u64,
    avg_prompt_tokens_turn1: f64,
    total_tokens: u64,
    total_tokens_ci: (f64, f64),
    over_budget_turns: usize,
    total_elapsed_ms: u64,
}

#[derive(Clone, Debug)]
struct BpeItem {
    name: String,
    tokens: u64,
    max_tokens: u64,
    ok: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Backend {
    Ollama,
    LlamaServer,
}

impl Backend {
    fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim() {
            "ollama" => Ok(Self::Ollama),
            "llama-server" | "llamacpp" => Ok(Self::LlamaServer),
            other => Err(format!(
                "Unknown G2 backend '{}'.",
                sanitize_g2_token(other)
            )),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Suite {
    Default,
    EditXyz,
}

impl Suite {
    fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim() {
            "default" => Ok(Self::Default),
            "edit-xyz" | "edit_xyz" => Ok(Self::EditXyz),
            other => Err(format!(
                "Unknown G2 suite '{}'. Expected 'default' or 'edit-xyz'.",
                sanitize_g2_token(other)
            )),
        }
    }

    const fn as_str(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::EditXyz => "edit-xyz",
        }
    }

    const fn tasks_rel_path(self) -> &'static str {
        match self {
            Self::Default => "bench/llm/tasks.yaml",
            Self::EditXyz => "bench/llm/edit_tasks.yaml",
        }
    }

    const fn expected_count(self) -> usize {
        match self {
            Self::Default => 30,
            Self::EditXyz => 10,
        }
    }
}

#[derive(Clone, Debug)]
struct Config {
    suite: Suite,
    backend: Backend,
    model: String,
    endpoint: String,
    arms: Vec<Arm>,
    task_filter: Option<Vec<String>>,
    seeds: usize,
    max_repair_turns: usize,
    srx_sn_bin: Option<PathBuf>,
    grammar_sn: bool,
    grammar_gbnf: Option<PathBuf>,
    out_json: Option<PathBuf>,
    self_test: bool,
    count_bpe_only: bool,
    with_bpe: bool,
    digest_only: bool,
    compare: Option<PathBuf>,
    candidate: Option<PathBuf>,
    allow_drift: bool,
}

fn default_arms() -> Vec<Arm> {
    vec![
        Arm::ConstrainedRust,
        Arm::RawRust,
        Arm::ShulniMinimal,
        Arm::ShulniWithGuidePull,
        Arm::BloodWithGuide,
    ]
}

fn parse_strict_usize(raw: &str, flag: &str) -> Result<usize, String> {
    if raw.is_empty()
        || (raw.len() > 1 && raw.starts_with('0'))
        || !raw.bytes().all(|b| b.is_ascii_digit())
    {
        return Err(format!(
            "Bad {flag} '{}': expected unsigned ASCII digits without leading zeros.",
            sanitize_g2_token(raw)
        ));
    }
    raw.parse::<usize>()
        .map_err(|e| format!("Bad {flag} '{}': {e}", sanitize_g2_token(raw)))
}

fn validate_arg_value(raw: &str, flag: &str) -> Result<(), String> {
    if raw.is_empty() || raw.chars().any(crate::is_control_or_invisible) {
        return Err(format!(
            "Invalid {flag} value: empty or contains forbidden control/invisible characters."
        ));
    }
    Ok(())
}

fn parse_args(args: &[String]) -> Result<Config, String> {
    let mut cfg = Config {
        suite: Suite::Default,
        backend: Backend::Ollama,
        model: DEFAULT_MODEL.to_owned(),
        endpoint: DEFAULT_ENDPOINT.to_owned(),
        arms: default_arms(),
        task_filter: None,
        seeds: 3,
        max_repair_turns: 1,
        srx_sn_bin: None,
        grammar_sn: false,
        grammar_gbnf: None,
        out_json: None,
        self_test: false,
        count_bpe_only: false,
        with_bpe: false,
        digest_only: false,
        compare: None,
        candidate: None,
        allow_drift: false,
    };
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    let mut i = 0usize;
    while i < args.len() {
        let flag = args[i].as_str();
        match flag {
            "--digest-only" | "--allow-drift" => {
                if !seen.insert(flag) {
                    return Err(format!("Duplicate g2 flag '{flag}'."));
                }
                if flag == "--digest-only" {
                    cfg.digest_only = true;
                } else {
                    cfg.allow_drift = true;
                }
            }
            "--compare" | "--candidate" => {
                if !seen.insert(flag) {
                    return Err(format!("Duplicate g2 flag '{flag}'."));
                }
                i += 1;
                let raw = args
                    .get(i)
                    .ok_or_else(|| format!("g2 {flag} requires a receipt path."))?;
                crate::bench::validate_bench_input_path(flag, raw)?;
                if flag == "--compare" {
                    cfg.compare = Some(PathBuf::from(raw));
                } else {
                    cfg.candidate = Some(PathBuf::from(raw));
                }
            }
            "--self-test" => {
                if !seen.insert(flag) {
                    return Err("Duplicate g2 flag '--self-test'.".to_owned());
                }
                cfg.self_test = true;
            }
            "--count-bpe-only" => {
                if !seen.insert(flag) {
                    return Err("Duplicate g2 flag '--count-bpe-only'.".to_owned());
                }
                cfg.count_bpe_only = true;
            }
            "--with-bpe" => {
                if !seen.insert(flag) {
                    return Err("Duplicate g2 flag '--with-bpe'.".to_owned());
                }
                cfg.with_bpe = true;
            }
            "--grammar-sn" => {
                if !seen.insert(flag) {
                    return Err("Duplicate g2 flag '--grammar-sn'.".to_owned());
                }
                cfg.grammar_sn = true;
            }
            "--suite" => {
                if !seen.insert(flag) {
                    return Err("Duplicate g2 flag '--suite'.".to_owned());
                }
                i += 1;
                let raw = args
                    .get(i)
                    .ok_or_else(|| "g2 --suite requires 'default' or 'edit-xyz'.".to_owned())?;
                validate_arg_value(raw, "--suite")?;
                cfg.suite = Suite::parse(raw)?;
            }
            "--backend" => {
                if !seen.insert(flag) {
                    return Err("Duplicate g2 flag '--backend'.".to_owned());
                }
                i += 1;
                let raw = args.get(i).ok_or_else(|| {
                    "g2 --backend requires 'ollama' or 'llama-server'.".to_owned()
                })?;
                validate_arg_value(raw, "--backend")?;
                cfg.backend = Backend::parse(raw)?;
            }
            "--grammar-gbnf" => {
                if !seen.insert(flag) {
                    return Err("Duplicate g2 flag '--grammar-gbnf'.".to_owned());
                }
                i += 1;
                let raw = args
                    .get(i)
                    .ok_or_else(|| "g2 --grammar-gbnf requires a file path.".to_owned())?;
                crate::bench::validate_bench_input_path("--grammar-gbnf", raw)?;
                cfg.grammar_gbnf = Some(PathBuf::from(raw));
            }
            "--model" => {
                if !seen.insert(flag) {
                    return Err("Duplicate g2 flag '--model'.".to_owned());
                }
                i += 1;
                let raw = args
                    .get(i)
                    .ok_or_else(|| "g2 --model requires a value.".to_owned())?;
                validate_arg_value(raw, "--model")?;
                cfg.model = raw.clone();
            }
            "--endpoint" => {
                if !seen.insert(flag) {
                    return Err("Duplicate g2 flag '--endpoint'.".to_owned());
                }
                i += 1;
                let raw = args
                    .get(i)
                    .ok_or_else(|| "g2 --endpoint requires a URL.".to_owned())?;
                validate_arg_value(raw, "--endpoint")?;
                cfg.endpoint = raw.clone();
            }
            "--arms" => {
                if !seen.insert(flag) {
                    return Err("Duplicate g2 flag '--arms'.".to_owned());
                }
                i += 1;
                let raw = args
                    .get(i)
                    .ok_or_else(|| "g2 --arms requires a comma-separated list.".to_owned())?;
                validate_arg_value(raw, "--arms")?;
                let mut parsed = Vec::new();
                for part in raw.split(',').filter(|s| !s.trim().is_empty()) {
                    let a = Arm::parse(part)?;
                    if !parsed.contains(&a) {
                        parsed.push(a);
                    }
                }
                if parsed.is_empty() {
                    return Err("g2 --arms must name at least one arm.".to_owned());
                }
                cfg.arms = parsed;
            }
            "--tasks" => {
                if !seen.insert(flag) {
                    return Err("Duplicate g2 flag '--tasks'.".to_owned());
                }
                i += 1;
                let raw = args
                    .get(i)
                    .ok_or_else(|| "g2 --tasks requires 'all' or task IDs.".to_owned())?;
                validate_arg_value(raw, "--tasks")?;
                if raw.trim() == "all" {
                    cfg.task_filter = None;
                } else {
                    let ids: Vec<String> = raw
                        .split(',')
                        .map(|s| s.trim().to_owned())
                        .filter(|s| !s.is_empty())
                        .collect();
                    if ids.is_empty() {
                        return Err("g2 --tasks list is empty.".to_owned());
                    }
                    cfg.task_filter = Some(ids);
                }
            }
            "--seeds" => {
                if !seen.insert(flag) {
                    return Err("Duplicate g2 flag '--seeds'.".to_owned());
                }
                i += 1;
                let raw = args
                    .get(i)
                    .ok_or_else(|| "g2 --seeds requires an integer.".to_owned())?;
                validate_arg_value(raw, "--seeds")?;
                let n = parse_strict_usize(raw, "--seeds")?;
                if !(1..=MAX_G2_SEEDS).contains(&n) {
                    return Err(format!("--seeds must be in 1..={MAX_G2_SEEDS}."));
                }
                cfg.seeds = n;
            }
            "--max-repair-turns" => {
                if !seen.insert(flag) {
                    return Err("Duplicate g2 flag '--max-repair-turns'.".to_owned());
                }
                i += 1;
                let raw = args
                    .get(i)
                    .ok_or_else(|| "g2 --max-repair-turns requires 0..=3.".to_owned())?;
                validate_arg_value(raw, "--max-repair-turns")?;
                let n = parse_strict_usize(raw, "--max-repair-turns")?;
                if n > 3 {
                    return Err("--max-repair-turns must be <= 3.".to_owned());
                }
                cfg.max_repair_turns = n;
            }
            "--srx-sn" => {
                if !seen.insert(flag) {
                    return Err("Duplicate g2 flag '--srx-sn'.".to_owned());
                }
                i += 1;
                let raw = args
                    .get(i)
                    .ok_or_else(|| "g2 --srx-sn requires a binary path.".to_owned())?;
                crate::bench::validate_bench_input_path("--srx-sn", raw)?;
                cfg.srx_sn_bin = Some(PathBuf::from(raw));
            }
            "--out-json" => {
                if !seen.insert(flag) {
                    return Err("Duplicate g2 flag '--out-json'.".to_owned());
                }
                i += 1;
                let raw = args
                    .get(i)
                    .ok_or_else(|| "g2 --out-json requires a file path.".to_owned())?;
                crate::bench::validate_bench_output_path("--out-json", raw)?;
                cfg.out_json = Some(PathBuf::from(raw));
            }
            other => {
                return Err(format!(
                    "Unknown g2 argument '{}'.",
                    sanitize_g2_token(other)
                ));
            }
        }
        i += 1;
    }
    if cfg.compare.is_none() && (cfg.candidate.is_some() || cfg.allow_drift) {
        return Err("--candidate and --allow-drift require --compare.".to_owned());
    }
    if cfg.compare.is_some() && (cfg.self_test || cfg.count_bpe_only) {
        return Err("--compare requires a run receipt, not a self-test or BPE check.".to_owned());
    }
    Ok(cfg)
}

fn validate_splits(tuned: &[TaskSpec], heldout: &[TaskSpec]) -> Result<(), String> {
    if tuned.len() != Suite::Default.expected_count()
        || !(10..=20).contains(&heldout.len())
        || tuned.iter().any(|task| task.split != Split::Tuning)
        || heldout.iter().any(|task| task.split != Split::Heldout)
    {
        return Err("G2 needs 30 tuning tasks and 10–20 explicit held-out tasks.".to_owned());
    }
    validate_ids(tuned.iter().chain(heldout))
}

fn validate_ids<'a>(tasks: impl Iterator<Item = &'a TaskSpec>) -> Result<(), String> {
    let mut ids = BTreeSet::new();
    for task in tasks {
        if task.id.is_empty()
            || !task
                .id
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
            || !ids.insert(&task.id)
        {
            return Err("G2 task IDs must be safe and unique.".to_owned());
        }
    }
    Ok(())
}

fn digest_fields(fields: &[(&str, &str)]) -> String {
    let mut bytes = Vec::new();
    for &(key, value) in fields {
        for part in [key, value] {
            bytes.extend_from_slice(&(part.len() as u64).to_be_bytes());
            bytes.extend_from_slice(part.as_bytes());
        }
    }
    crate::sha256::sha256_hex(&bytes)
}

fn check_digest(base: Option<&str>, candidate: Option<&str>, allow: bool) -> Result<(), String> {
    if matches!((base, candidate), (Some(base), Some(candidate)) if base == candidate) {
        return Ok(());
    }
    if allow {
        eprintln!("G2 warning: harness digests differ or are missing; comparison is exploratory.");
        return Ok(());
    }
    Err("G2 refuses to compare different or missing harness digests. Use --allow-drift for exploratory comparisons.".to_owned())
}

fn read_receipt_digest(path: &Path) -> Result<Option<String>, String> {
    let raw = read_regular_utf8_capped(path, MAX_G2_FILE_BYTES)?;
    if !raw.starts_with("{\"status\":\"ok\",\"suite\":") {
        return Err("G2 comparison requires measured run receipts from --out-json.".to_owned());
    }
    if let Some(digest) = json_extract_string(&raw, "harness_sha256") {
        if digest.len() != 64
            || !digest
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        {
            return Err("G2 receipt contains an invalid harness_sha256.".to_owned());
        }
        return Ok(Some(digest));
    }
    Ok(None)
}

fn harness_digest(
    manifests: &[(&str, String)],
    cfg: &Config,
    selected: &[TaskSpec],
    stdlib_index: &str,
    guide_cards: &BTreeMap<String, String>,
    generated_grammar: &str,
    sn_grammar: Option<&str>,
) -> String {
    let settings = format!(
        "{}:{:?}:{}:{}:{}",
        cfg.suite.as_str(),
        cfg.backend,
        cfg.seeds,
        cfg.max_repair_turns,
        sn_grammar.is_some()
    );
    let mut fields = vec![
        ("g2-harness-v1", include_str!("g2.rs")),
        ("settings", &settings),
        ("generated-gbnf", generated_grammar),
        ("active-gbnf", sn_grammar.unwrap_or("")),
        ("stdlib-index", stdlib_index),
        ("blood-guide", BLOOD_GUIDE_CARD),
    ];
    fields.extend(manifests.iter().map(|(path, raw)| (*path, raw.as_str())));
    fields.extend(guide_cards.iter().map(|(k, v)| (k.as_str(), v.as_str())));
    fields.extend(cfg.arms.iter().map(|arm| ("selected-arm", arm.as_str())));
    fields.extend(
        selected
            .iter()
            .map(|task| ("selected-task", task.id.as_str())),
    );
    digest_fields(&fields)
}

fn load_harness_manifests(repo_root: &Path) -> Result<[(&'static str, String); 4], String> {
    let read = |path: &'static str| -> Result<_, String> {
        Ok((
            path,
            read_regular_utf8_capped(&repo_root.join(path), MAX_G2_FILE_BYTES)?,
        ))
    };
    Ok([
        read(Suite::Default.tasks_rel_path())?,
        read(Suite::EditXyz.tasks_rel_path())?,
        read(HELDOUT_TASKS)?,
        read(EVAL_MANIFEST)?,
    ])
}

/// Entry point for `cargo xtask g2`.
pub fn run(repo_root: &Path, args: &[String]) -> Result<(), String> {
    let cfg = parse_args(args)?;
    let base_digest = cfg
        .compare
        .as_deref()
        .map(read_receipt_digest)
        .transpose()?;
    if let Some(candidate) = cfg.candidate.as_deref() {
        let candidate = read_receipt_digest(candidate)?;
        check_digest(
            base_digest.as_ref().and_then(Option::as_deref),
            candidate.as_deref(),
            cfg.allow_drift,
        )?;
        let matched = candidate.is_some() && base_digest == Some(candidate);
        println!("{{\"status\":\"ok\",\"harness_match\":{matched}}}");
        return Ok(());
    }
    let manifests = load_harness_manifests(repo_root)?;
    let mut all_tasks = parse_tasks_yaml(match cfg.suite {
        Suite::Default => &manifests[0].1,
        Suite::EditXyz => &manifests[1].1,
    })?;
    let tuning_count = all_tasks.len();
    if cfg.suite == Suite::Default {
        let heldout = parse_tasks_yaml(&manifests[2].1)?;
        validate_splits(&all_tasks, &heldout)?;
        all_tasks.extend(heldout);
    } else {
        validate_ids(all_tasks.iter())?;
    }

    if cfg.self_test {
        run_self_test_for_suite(cfg.suite, &all_tasks[..tuning_count])?;
        println!(
            "{{\"status\":\"ok\",\"suite\":\"{}\",\"self_test\":\"passed\",\"tasks\":{},\"heldout_tasks\":{},\"verifiers\":22}}",
            cfg.suite.as_str(),
            tuning_count,
            all_tasks.len() - tuning_count
        );
        return Ok(());
    }

    let selected: Vec<TaskSpec> = if let Some(ids) = &cfg.task_filter {
        for id in ids {
            if !all_tasks.iter().any(|task| &task.id == id) {
                return Err(format!(
                    "Unknown G2 task ID '{}' in --tasks filter.",
                    sanitize_g2_token(id)
                ));
            }
        }
        all_tasks
            .into_iter()
            .filter(|task| ids.contains(&task.id))
            .collect()
    } else {
        all_tasks
    };

    let srx_sn = resolve_srx_sn_bin(repo_root, cfg.srx_sn_bin.as_deref())?;
    let stdlib_index = run_srx_sn_capture(&srx_sn, &["stdlib-index"])?;
    let guide_cards = GUIDE_TOPICS
        .iter()
        .map(|topic| {
            Ok((
                (*topic).to_owned(),
                run_srx_sn_capture(&srx_sn, &["guide", topic])?,
            ))
        })
        .collect::<Result<BTreeMap<_, _>, String>>()?;
    let generated_grammar = run_srx_sn_capture(&srx_sn, &["grammar-ebnf", "--gbnf"])?;
    let override_grammar = cfg
        .grammar_gbnf
        .as_deref()
        .map(|path| read_regular_utf8_capped(path, MAX_G2_FILE_BYTES))
        .transpose()?;
    let sn_grammar = override_grammar
        .as_deref()
        .or_else(|| cfg.grammar_sn.then_some(generated_grammar.as_str()));
    if cfg.backend == Backend::Ollama && sn_grammar.is_some() {
        return Err("G2 grammar constraints require --backend llama-server.".to_owned());
    }
    let digest = harness_digest(
        &manifests,
        &cfg,
        &selected,
        &stdlib_index,
        &guide_cards,
        &generated_grammar,
        sn_grammar,
    );
    if let Some(base) = &base_digest {
        check_digest(base.as_deref(), Some(&digest), cfg.allow_drift)?;
    }
    if cfg.digest_only {
        println!("{{\"harness_sha256\":\"{digest}\"}}");
        return Ok(());
    }

    let endpoint = match Endpoint::parse(&cfg.endpoint) {
        Ok(ep) => ep,
        Err(msg) => {
            println!(
                "{{\"status\":\"unmeasured\",\"reason\":\"{}\"}}",
                crate::json_escape(&msg)
            );
            return Ok(());
        }
    };

    match cfg.backend {
        Backend::Ollama => {
            let tags_body = match http_request(&endpoint, "GET", "/api/tags", None) {
                Ok(b) => b,
                Err(err) => {
                    println!(
                        "{{\"status\":\"unmeasured\",\"reason\":\"{}\"}}",
                        crate::json_escape(&format!("Ollama unreachable: {err}"))
                    );
                    return Ok(());
                }
            };
            if !model_present_in_tags(&tags_body, &cfg.model) {
                println!(
                    "{{\"status\":\"unmeasured\",\"reason\":\"{}\"}}",
                    crate::json_escape(&format!(
                        "Model '{}' not found in local Ollama tags.",
                        sanitize_g2_token(&cfg.model)
                    ))
                );
                return Ok(());
            }
        }
        Backend::LlamaServer => {
            if let Err(err) = http_request(&endpoint, "GET", "/health", None) {
                println!(
                    "{{\"status\":\"unmeasured\",\"reason\":\"{}\"}}",
                    crate::json_escape(&format!("llama-server unreachable: {err}"))
                );
                return Ok(());
            }
        }
    }

    if cfg.count_bpe_only {
        let bpe = measure_bpe_budgets(
            &endpoint,
            cfg.backend,
            &cfg.model,
            &stdlib_index,
            &guide_cards,
        )?;
        let all_ok = bpe.iter().all(|b| b.ok);
        let out = render_bpe_json(&cfg.model, &bpe);
        if let Some(ref p) = cfg.out_json {
            write_output_file(p, &out)?;
        }
        println!("{out}");
        if !all_ok {
            return Err("One or more G15 BPE budgets exceeded.".to_owned());
        }
        return Ok(());
    }

    let bpe_items = if cfg.with_bpe {
        measure_bpe_budgets(
            &endpoint,
            cfg.backend,
            &cfg.model,
            &stdlib_index,
            &guide_cards,
        )?
    } else {
        Vec::new()
    };

    let rustc_bin = find_in_path("rustc");
    let blood_bin = find_in_path("blood");
    let tmp_dir_guard = TempDirGuard(make_temp_dir("g2-run")?);
    let tmp_dir = tmp_dir_guard.0.as_path();
    let mut trials = Vec::with_capacity(cfg.arms.len() * selected.len() * cfg.seeds);
    let wall_start = Instant::now();
    for &arm in &cfg.arms {
        for task in &selected {
            let guide_topic = guide_topic_for_category(&task.category);
            let card = guide_cards
                .get(guide_topic)
                .map(String::as_str)
                .unwrap_or("");
            for seed_idx in 0..cfg.seeds {
                let seed = 42u64 + seed_idx as u64;
                let temp = if cfg.seeds == 1 { 0.0 } else { 0.2 };
                let trial = run_single_trial(
                    repo_root,
                    cfg.backend,
                    &endpoint,
                    &cfg.model,
                    &srx_sn,
                    rustc_bin.as_deref(),
                    blood_bin.as_deref(),
                    sn_grammar,
                    tmp_dir,
                    arm,
                    task,
                    &stdlib_index,
                    card,
                    seed,
                    temp,
                    cfg.max_repair_turns,
                )?;
                trials.push(trial);
            }
        }
    }
    drop(tmp_dir_guard);
    let wall_ms = u64::try_from(wall_start.elapsed().as_millis()).unwrap_or(0);

    let mut summaries = Vec::with_capacity(cfg.arms.len());
    for &arm in &cfg.arms {
        let arm_trials: Vec<&TrialRecord> = trials.iter().filter(|t| t.arm == arm).collect();
        summaries.push(summarize_arm(arm, &arm_trials));
    }
    let delta_pp = compute_revision_delta(&summaries);
    let json = render_receipt_json(
        &cfg, &digest, &bpe_items, &summaries, &trials, delta_pp, wall_ms,
    );
    if let Some(ref p) = cfg.out_json {
        write_output_file(p, &json)?;
    }
    println!("{json}");
    Ok(())
}

fn write_output_file(path: &Path, content: &str) -> Result<(), String> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        crate::ensure_safe_dir_nofollow(parent)?;
    }
    crate::write_atomic_nofollow(path, content.as_bytes())
        .map_err(|e| format!("Failed writing '{}': {e}", path.display()))
}

fn is_safe_regular_bin(path: &Path) -> Result<bool, String> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        crate::reject_symlink_ancestors(parent)?;
    }
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(format!(
            "Failed inspecting srx-sn binary '{}': {e}",
            sanitize_g2_token(&path.display().to_string())
        )),
        Ok(meta) if crate::is_symlink_or_reparse(&meta) || !meta.file_type().is_file() => {
            Err(format!(
                "srx-sn binary '{}' must be a regular non-symlink file.",
                sanitize_g2_token(&path.display().to_string())
            ))
        }
        Ok(_) => Ok(true),
    }
}

fn resolve_srx_sn_bin(repo_root: &Path, explicit: Option<&Path>) -> Result<PathBuf, String> {
    if let Some(p) = explicit {
        if is_safe_regular_bin(p)? {
            return Ok(p.to_path_buf());
        }
        return Err(format!(
            "srx-sn binary not found at '{}'.",
            sanitize_g2_token(&p.display().to_string())
        ));
    }
    let ext = std::env::consts::EXE_SUFFIX;
    for rel in [
        format!("target/release/srx-sn{ext}"),
        format!("target/debug/srx-sn{ext}"),
    ] {
        let cand = repo_root.join(rel);
        if is_safe_regular_bin(&cand)? {
            return Ok(cand);
        }
    }
    Err("srx-sn binary not found; build it or pass --srx-sn <path>.".to_owned())
}

fn run_srx_sn_capture(bin: &Path, args: &[&str]) -> Result<String, String> {
    let out = Command::new(bin)
        .args(args)
        .output()
        .map_err(|e| format!("Failed running '{}': {e}", bin.display()))?;
    if !out.status.success() {
        return Err(format!(
            "srx-sn {:?} failed: {}",
            args,
            sanitize_g2_diag(&String::from_utf8_lossy(&out.stderr))
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn make_temp_dir(label: &str) -> Result<PathBuf, String> {
    static TMP_DIR_SEQ: AtomicU64 = AtomicU64::new(0);
    let base = std::env::temp_dir();
    let pid = std::process::id();
    for _ in 0..64 {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or(Duration::ZERO)
            .as_nanos();
        let seq = TMP_DIR_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = base.join(format!("sn-xtask-{label}-{pid}-{nanos}-{seq}"));
        let mut builder = DirBuilder::new();
        builder.recursive(false);
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        match builder.create(&dir) {
            Ok(()) => return Ok(dir),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("Failed creating temp dir: {e}")),
        }
    }
    Err("Failed creating unique temp dir.".to_owned())
}

fn guide_topic_for_category(category: &str) -> &'static str {
    match category {
        "data_layout" | "abi_framing" => "slice",
        "effects_state" => "reactor",
        "contracts_errors" => "base",
        "pqc_opacity" => "crypto",
        "misery_ui_mcu" => "spsc",
        _ => "base",
    }
}

fn is_c11_or_yaml_verifier(verifier: &str) -> bool {
    matches!(
        verifier,
        "abi_size_offset" | "c11_static_assert" | "yaml_schema_check"
    )
}

fn extract_crypto_index_slice(stdlib_index: &str) -> String {
    let mut lines = Vec::new();
    let mut in_crypto = false;
    for line in stdlib_index.lines() {
        if line.starts_with("sn-base-crypto:") {
            in_crypto = true;
        } else if in_crypto && !line.starts_with(' ') && !line.is_empty() {
            break;
        }
        if in_crypto {
            lines.push(line);
        }
    }
    let mut out = lines.join("\n");
    if !out.is_empty() {
        out.push('\n');
    }
    out
}

fn parse_llama_tokenize_count(body: &str) -> Result<u64, String> {
    let key_idx = body
        .find("\"tokens\"")
        .ok_or_else(|| "llama-server /tokenize response missing 'tokens' field.".to_owned())?;
    let after_key = body[key_idx + "\"tokens\"".len()..].trim_start();
    let after_colon = after_key
        .strip_prefix(':')
        .ok_or_else(|| "llama-server /tokenize 'tokens' field missing ':'.".to_owned())?
        .trim_start();
    let rest = after_colon
        .strip_prefix('[')
        .ok_or_else(|| "llama-server /tokenize 'tokens' field is not an array.".to_owned())?;
    let end_idx = rest
        .find(']')
        .ok_or_else(|| "llama-server /tokenize 'tokens' array is unterminated.".to_owned())?;
    let inner = rest[..end_idx].trim();
    if inner.is_empty() {
        return Ok(0);
    }
    let mut count = 0u64;
    for part in inner.split(',') {
        let tok = part.trim();
        if tok.is_empty() || tok.parse::<i64>().is_err() {
            return Err(format!(
                "llama-server /tokenize returned non-integer token '{tok}'."
            ));
        }
        count = count.saturating_add(1);
    }
    Ok(count)
}

fn count_raw_tokens(
    endpoint: &Endpoint,
    backend: Backend,
    model: &str,
    text: &str,
) -> Result<u64, String> {
    match backend {
        Backend::Ollama => {
            let payload = format!(
                "{{\"model\":\"{}\",\"prompt\":\"{}\",\"raw\":true,\"stream\":false,\"options\":{{\"num_predict\":1}}}}",
                crate::json_escape(model),
                crate::json_escape(text),
            );
            let body = http_request(endpoint, "POST", "/api/generate", Some(&payload))?;
            if let Some(err) = json_extract_string(&body, "error") {
                return Err(format!("Ollama error: {err}"));
            }
            json_extract_u64(&body, "prompt_eval_count")
                .ok_or_else(|| "Ollama response missing 'prompt_eval_count'.".to_owned())
        }
        Backend::LlamaServer => {
            let payload = format!("{{\"content\":\"{}\"}}", crate::json_escape(text));
            let body = http_request(endpoint, "POST", "/tokenize", Some(&payload))?;
            if let Some(err) = json_extract_string(&body, "error") {
                return Err(format!("llama-server error: {err}"));
            }
            parse_llama_tokenize_count(&body)
        }
    }
}

fn measure_bpe_budgets(
    endpoint: &Endpoint,
    backend: Backend,
    model: &str,
    stdlib_index: &str,
    guide_cards: &BTreeMap<String, String>,
) -> Result<Vec<BpeItem>, String> {
    let mut out = Vec::new();
    let idx_tok = count_raw_tokens(endpoint, backend, model, stdlib_index)?;
    out.push(BpeItem {
        name: "stdlib-index".to_owned(),
        tokens: idx_tok,
        max_tokens: STDLIB_INDEX_MAX_TOKENS,
        ok: idx_tok <= STDLIB_INDEX_MAX_TOKENS,
    });
    let crypto_slice = extract_crypto_index_slice(stdlib_index);
    let crypto_tok = count_raw_tokens(endpoint, backend, model, &crypto_slice)?;
    out.push(BpeItem {
        name: "crypto-index-slice".to_owned(),
        tokens: crypto_tok,
        max_tokens: CRYPTO_INDEX_MAX_TOKENS,
        ok: crypto_tok <= CRYPTO_INDEX_MAX_TOKENS,
    });
    for topic in GUIDE_TOPICS {
        if let Some(card) = guide_cards.get(topic) {
            let tok = count_raw_tokens(endpoint, backend, model, card)?;
            out.push(BpeItem {
                name: format!("guide:{topic}"),
                tokens: tok,
                max_tokens: GUIDE_CARD_MAX_TOKENS,
                ok: tok <= GUIDE_CARD_MAX_TOKENS,
            });
        }
    }
    let blood_tok = count_raw_tokens(endpoint, backend, model, BLOOD_GUIDE_CARD)?;
    out.push(BpeItem {
        name: "blood-guide-card".to_owned(),
        tokens: blood_tok,
        max_tokens: GUIDE_CARD_MAX_TOKENS,
        ok: blood_tok <= GUIDE_CARD_MAX_TOKENS,
    });
    Ok(out)
}

fn build_prompts(
    arm: Arm,
    task: &TaskSpec,
    stdlib_index: &str,
    guide_card: &str,
) -> (String, String) {
    let output_hint = match task.verifier.as_str() {
        "abi_size_offset" | "c11_static_assert" => {
            "Emit only one ```c fenced code block containing C11 struct definitions and _Static_assert checks."
        }
        "yaml_schema_check" => {
            "Emit only one ```yaml fenced code block containing schema_version: 1 and source-map fields."
        }
        _ => match arm {
            Arm::RawRust | Arm::ConstrainedRust => {
                "Emit only one ```rust fenced code block. Do not add explanations."
            }
            Arm::ShulniMinimal | Arm::ShulniWithGuidePull => {
                "Emit only one ```sn fenced code block using valid Shulni (.sn) syntax. Do not add explanations."
            }
            Arm::BloodWithGuide => {
                "Emit only one ```blood fenced code block using valid Blood syntax. Do not add explanations."
            }
        },
    };
    let sys = match arm {
        Arm::RawRust => "You are a systems programmer. Solve the task concisely in Rust.".to_owned(),
        Arm::ConstrainedRust => {
            "You are a systems programmer. Emit safe #![no_std] Rust without unsafe, panic!, .unwrap(), or .expect().".to_owned()
        }
        Arm::ShulniMinimal => format!(
            "You are a Shulni (.sn) programmer. Follow these rules and stdlib index:\n{stdlib_index}"
        ),
        Arm::ShulniWithGuidePull => format!(
            "You are a Shulni (.sn) programmer. Follow this index and pulled guide card:\n{stdlib_index}\n{guide_card}"
        ),
        Arm::BloodWithGuide => {
            format!("You are a Blood programmer. Follow this reference card:\n{BLOOD_GUIDE_CARD}")
        }
    };
    let sn_hint = if arm.is_shulni() && !is_c11_or_yaml_verifier(&task.verifier) {
        if task.verifier == "sn_inv_01_reject" {
            " Show a minimal violating function using Secret<Bytes> that triggers SN-INV-01."
        } else {
            " Use explicit pub fn ... -> Ret ! {Effects} signatures with zero forbidden keywords."
        }
    } else if task.verifier == "sn_inv_01_reject" {
        " Show a minimal violating function using Secret<Bytes> that attempts clone or ==."
    } else {
        ""
    };
    let user = format!(
        "Task {} ({}): {}\nTarget length: ~{} LOC.\n{}{}",
        task.id, task.category, task.title, task.target_loc, output_hint, sn_hint
    );
    (sys, user)
}

fn extract_code_block(reply: &str) -> String {
    let mut best: Option<&str> = None;
    let mut rest = reply;
    while let Some(open_idx) = rest.find("```") {
        let after_open = &rest[open_idx + 3..];
        let Some(nl_idx) = after_open.find('\n') else {
            break;
        };
        let body_start = &after_open[nl_idx + 1..];
        if let Some(close_idx) = body_start.find("```") {
            let candidate = body_start[..close_idx].trim();
            if !candidate.is_empty() && best.is_none_or(|b| candidate.len() > b.len()) {
                best = Some(candidate);
            }
            rest = &body_start[close_idx + 3..];
        } else {
            let candidate = body_start.trim();
            if !candidate.is_empty() && best.is_none() {
                best = Some(candidate);
            }
            break;
        }
    }
    best.unwrap_or(reply.trim()).to_owned()
}

pub(crate) fn find_in_path(tool: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    let ext = std::env::consts::EXE_SUFFIX;
    for dir in std::env::split_paths(&path_var) {
        let cand = dir.join(format!("{tool}{ext}"));
        if cand.is_file() {
            return Some(cand);
        }
        if !ext.is_empty() {
            let bare = dir.join(tool);
            if bare.is_file() {
                return Some(bare);
            }
        }
    }
    None
}

fn check_rust_compiler(
    rustc: &Path,
    tmp_dir: &Path,
    task: &TaskSpec,
    seed: u64,
    code: &str,
    constrained: bool,
) -> (bool, String) {
    let file = tmp_dir.join(format!("{}_{seed}.rs", task.id));
    let rmeta = tmp_dir.join(format!("{}_{seed}.rmeta", task.id));
    if let Err(e) = crate::write_atomic_nofollow(&file, code.as_bytes()) {
        return (false, format!("write failed: {e}"));
    }
    let mut cmd = Command::new(rustc);
    cmd.args([
        "--edition",
        "2024",
        "--crate-type",
        "lib",
        "--emit=metadata",
        "-A",
        "dead_code",
        "-A",
        "unused_variables",
        "-A",
        "unused_imports",
        "-A",
        "unused_mut",
    ]);
    if constrained {
        cmd.args(["-F", "unsafe_code"]);
    }
    cmd.arg("-o").arg(&rmeta).arg(&file);
    let out = match cmd.output() {
        Ok(o) => o,
        Err(e) => {
            let _ = fs::remove_file(&file);
            return (false, format!("spawn rustc failed: {e}"));
        }
    };
    let stderr = sanitize_g2_diag(&String::from_utf8_lossy(&out.stderr));
    let _ = fs::remove_file(&file);
    let _ = fs::remove_file(&rmeta);
    if task.verifier == "sn_inv_01_reject" {
        let ok = !out.status.success();
        let detail = if ok {
            "rustc rejected violating snippet as expected".to_owned()
        } else {
            "expected rustc rejection for sn_inv_01_reject, but check passed".to_owned()
        };
        (ok, detail)
    } else if out.status.success() {
        (true, "rustc check passed".to_owned())
    } else {
        (false, stderr)
    }
}

fn check_blood_compiler(
    blood: &Path,
    tmp_dir: &Path,
    task: &TaskSpec,
    seed: u64,
    code: &str,
) -> (bool, String) {
    let pkg_dir = tmp_dir.join(format!("blood_{}_{seed}", task.id));
    let _ = fs::remove_dir_all(&pkg_dir);
    if let Err(e) = crate::ensure_safe_dir_nofollow(&pkg_dir) {
        return (false, format!("mkdir failed: {e}"));
    }
    let pkg_manifest =
        "Package {\n    name: \"g2eval\"\n    version: \"0.1.0\"\n    entry: \"g2eval.main\"\n}\n";
    if let Err(e) =
        crate::write_atomic_nofollow(&pkg_dir.join("package.blood"), pkg_manifest.as_bytes())
    {
        let _ = fs::remove_dir_all(&pkg_dir);
        return (false, format!("write package.blood failed: {e}"));
    }
    let wrapped = if code.trim_start().starts_with("namespace ") {
        code.to_owned()
    } else {
        format!("namespace g2eval\n\n{code}\n")
    };
    let file = pkg_dir.join("main.blood");
    if let Err(e) = crate::write_atomic_nofollow(&file, wrapped.as_bytes()) {
        let _ = fs::remove_dir_all(&pkg_dir);
        return (false, format!("write failed: {e}"));
    }
    let out = match Command::new(blood)
        .current_dir(&pkg_dir)
        .args(["check", "main.blood"])
        .output()
    {
        Ok(o) => o,
        Err(e) => {
            let _ = fs::remove_dir_all(&pkg_dir);
            return (false, format!("spawn blood failed: {e}"));
        }
    };
    let stderr = sanitize_g2_diag(&String::from_utf8_lossy(&out.stderr));
    let stdout = sanitize_g2_diag(&String::from_utf8_lossy(&out.stdout));
    let _ = fs::remove_dir_all(&pkg_dir);
    if task.verifier == "sn_inv_01_reject" {
        let ok = !out.status.success();
        let detail = if ok {
            "blood check rejected violating snippet as expected".to_owned()
        } else {
            "expected blood rejection for sn_inv_01_reject, but check passed".to_owned()
        };
        (ok, detail)
    } else if out.status.success() {
        (true, "blood check passed".to_owned())
    } else if !stderr.is_empty() {
        (false, stderr)
    } else {
        (false, stdout)
    }
}

fn sn_uses_stdlib(code: &str) -> bool {
    code.lines().any(|line| {
        let t = line.trim_start();
        t.starts_with("use sn_base::")
            || t.starts_with("pub use sn_base::")
            || t.starts_with("use sn_sys::")
            || t.starts_with("pub use sn_sys::")
    })
}

fn escape_toml_path(path: &Path) -> String {
    let s = path.to_string_lossy();
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => {
                let _ = write!(out, "\\u{:04X}", c as u32);
            }
            c => out.push(c),
        }
    }
    out
}

fn check_sn_compiler(
    repo_root: &Path,
    srx_sn: &Path,
    tmp_dir: &Path,
    task: &TaskSpec,
    seed: u64,
    code: &str,
) -> (bool, String) {
    let base_dir = repo_root.join("stdlib/sn-base");
    let sys_dir = repo_root.join("stdlib/sn-sys");
    let out = if sn_uses_stdlib(code)
        && fs::symlink_metadata(base_dir.join("sn.toml")).is_ok_and(|m| m.file_type().is_file())
        && fs::symlink_metadata(sys_dir.join("sn.toml")).is_ok_and(|m| m.file_type().is_file())
    {
        let pkg_dir = tmp_dir.join(format!("sn_pkg_{}_{seed}", task.id));
        let src_dir = pkg_dir.join("src");
        let _ = fs::remove_dir_all(&pkg_dir);
        if let Err(e) = crate::ensure_safe_dir_nofollow(&src_dir) {
            return (false, format!("mkdir failed: {e}"));
        }
        let manifest = pkg_dir.join("sn.toml");
        let manifest_body = format!(
            "[package]\nname = \"g2eval\"\nversion = \"0.1.0\"\nentry = \"src/lib.sn\"\n\n[dependencies]\nsn_base = {{ path = \"{}\" }}\nsn_sys = {{ path = \"{}\" }}\n",
            escape_toml_path(&base_dir),
            escape_toml_path(&sys_dir),
        );
        if let Err(e) = crate::write_atomic_nofollow(&manifest, manifest_body.as_bytes()) {
            let _ = fs::remove_dir_all(&pkg_dir);
            return (false, format!("write sn.toml failed: {e}"));
        }
        if let Err(e) = crate::write_atomic_nofollow(&src_dir.join("lib.sn"), code.as_bytes()) {
            let _ = fs::remove_dir_all(&pkg_dir);
            return (false, format!("write src/lib.sn failed: {e}"));
        }
        let res = Command::new(srx_sn)
            .args(["pkg-check"])
            .arg(&manifest)
            .output();
        let _ = fs::remove_dir_all(&pkg_dir);
        match res {
            Ok(o) => o,
            Err(e) => return (false, format!("spawn srx-sn pkg-check failed: {e}")),
        }
    } else {
        let file = tmp_dir.join(format!("{}_{seed}.sn", task.id));
        if let Err(e) = crate::write_atomic_nofollow(&file, code.as_bytes()) {
            return (false, format!("write failed: {e}"));
        }
        let res = Command::new(srx_sn).args(["check"]).arg(&file).output();
        let _ = fs::remove_file(&file);
        match res {
            Ok(o) => o,
            Err(e) => return (false, format!("spawn srx-sn failed: {e}")),
        }
    };
    let raw_stderr = String::from_utf8_lossy(&out.stderr);
    let raw_stdout = String::from_utf8_lossy(&out.stdout);
    let raw_diag = if !raw_stderr.trim().is_empty() {
        raw_stderr.as_ref()
    } else {
        raw_stdout.as_ref()
    };
    let has_sn_inv_01 = raw_diag.contains("SN_INV_01");
    let diag = sanitize_g2_diag(raw_diag);
    if task.verifier == "sn_inv_01_reject" {
        let ok = !out.status.success() && has_sn_inv_01;
        let detail = if ok {
            "rejected with SN_INV_01 as expected".to_owned()
        } else if out.status.success() {
            "expected SN_INV_01 rejection, but srx-sn check passed".to_owned()
        } else {
            diag
        };
        (ok, detail)
    } else if out.status.success() {
        (true, "srx-sn check passed".to_owned())
    } else {
        (false, diag)
    }
}

fn parse_llama_chat_response(body: &str) -> Result<(String, u64, u64), String> {
    if let Some(err) = json_extract_string(body, "message")
        && body.contains("\"error\"")
    {
        return Err(format!(
            "llama-server error: {}",
            crate::scrub_terminal_text(&err, 512, true)
        ));
    }
    let reply = json_extract_string(body, "content").unwrap_or_default();
    let (p_tok, e_tok) = reported_tokens(body, "prompt_tokens", "completion_tokens")?;
    Ok((reply, p_tok, e_tok))
}

fn reported_tokens(body: &str, prompt: &str, completion: &str) -> Result<(u64, u64), String> {
    let prompt = json_extract_u64(body, prompt).filter(|count| *count > 0);
    let completion = json_extract_u64(body, completion);
    prompt
        .zip(completion)
        .ok_or_else(|| "G2 inference response lacks prompt or completion token usage.".to_owned())
}

fn repair_fence_lang(arm: Arm, verifier: &str) -> &'static str {
    match verifier {
        "abi_size_offset" | "c11_static_assert" => "c",
        "yaml_schema_check" => "yaml",
        _ => arm.fence_lang(),
    }
}

fn build_repair_prompt(
    arm: Arm,
    task: &TaskSpec,
    prev_code: &str,
    v_ok: bool,
    v_msg: &str,
    c_opt: Option<bool>,
    c_msg: &str,
) -> String {
    let prev_snippet: String = prev_code.chars().take(REPAIR_CODE_CHARS).collect();
    let mut diag = String::new();
    if !v_ok {
        let _ = write!(diag, "Verifier '{}' failed: {v_msg}. ", task.verifier);
    }
    if let Some(false) = c_opt {
        let truncated: String = c_msg.chars().take(REPAIR_DIAG_CHARS).collect();
        let _ = write!(diag, "Compiler diagnostics:\n{truncated}\n");
    }
    let fence = repair_fence_lang(arm, &task.verifier);
    format!(
        "Previous {} attempt for task {} ({}) failed.\n```{fence}\n{prev_snippet}\n```\n{diag}Fix ONLY the reported errors while preserving all task requirements. Emit only one ```{fence} fenced code block.",
        arm.as_str(),
        task.id,
        task.title,
    )
}

#[allow(clippy::too_many_arguments)]
fn run_single_trial(
    repo_root: &Path,
    backend: Backend,
    endpoint: &Endpoint,
    model: &str,
    srx_sn: &Path,
    rustc_bin: Option<&Path>,
    blood_bin: Option<&Path>,
    sn_grammar: Option<&str>,
    tmp_dir: &Path,
    arm: Arm,
    task: &TaskSpec,
    stdlib_index: &str,
    guide_card: &str,
    seed: u64,
    temp: f64,
    max_repair_turns: usize,
) -> Result<TrialRecord, String> {
    let (sys, mut user) = build_prompts(arm, task, stdlib_index, guide_card);
    let mut prompt_tokens_turn1 = 0u64;
    let mut prompt_tokens_max = 0u64;
    let mut prompt_tokens_total = 0u64;
    let mut eval_tokens_total = 0u64;
    let t0 = Instant::now();

    let mut verifier_pass_1 = false;
    let mut compiler_pass_1: Option<bool> = None;
    let mut pass_1 = false;
    let mut verifier_pass_cur = false;
    let mut compiler_pass_cur: Option<bool> = None;
    let mut pass_cur = false;
    let mut verifier_detail = String::new();
    let mut compiler_detail = String::new();

    let active_grammar = if arm.is_shulni() && !is_c11_or_yaml_verifier(&task.verifier) {
        sn_grammar
    } else {
        None
    };

    for turn in 0..=max_repair_turns {
        let (reply, p_tok, e_tok) = match backend {
            Backend::Ollama => {
                let payload = format!(
                    "{{\"model\":\"{}\",\"system\":\"{}\",\"prompt\":\"{}\",\"stream\":false,\"options\":{{\"seed\":{seed},\"temperature\":{temp:.2},\"num_predict\":{MAX_COMPLETION_TOKENS}}}}}",
                    crate::json_escape(model),
                    crate::json_escape(&sys),
                    crate::json_escape(&user),
                );
                let body = http_request(endpoint, "POST", "/api/generate", Some(&payload))?;
                if let Some(err) = json_extract_string(&body, "error") {
                    return Err(format!("Ollama generate error: {err}"));
                }
                let (prompt, completion) =
                    reported_tokens(&body, "prompt_eval_count", "eval_count")?;
                (
                    json_extract_string(&body, "response").unwrap_or_default(),
                    prompt,
                    completion,
                )
            }
            Backend::LlamaServer => {
                let grammar_field = if let Some(g) = active_grammar {
                    format!(",\"grammar\":\"{}\"", crate::json_escape(g))
                } else {
                    String::new()
                };
                let payload = format!(
                    "{{\"model\":\"{}\",\"messages\":[{{\"role\":\"system\",\"content\":\"{}\"}},{{\"role\":\"user\",\"content\":\"{}\"}}],\"seed\":{seed},\"temperature\":{temp:.2},\"max_tokens\":{MAX_COMPLETION_TOKENS}{grammar_field}}}",
                    crate::json_escape(model),
                    crate::json_escape(&sys),
                    crate::json_escape(&user),
                );
                let body = http_request(endpoint, "POST", "/v1/chat/completions", Some(&payload))?;
                parse_llama_chat_response(&body)?
            }
        };
        if turn == 0 {
            prompt_tokens_turn1 = p_tok;
        }
        prompt_tokens_max = prompt_tokens_max.max(p_tok);
        prompt_tokens_total = prompt_tokens_total.saturating_add(p_tok);
        eval_tokens_total = eval_tokens_total.saturating_add(e_tok);

        let code = extract_code_block(&reply);
        let (v_ok, v_msg) = verify_output(&task.verifier, &code);
        let (c_opt, c_msg) = if is_c11_or_yaml_verifier(&task.verifier) {
            (None, String::new())
        } else {
            match arm {
                Arm::ShulniMinimal | Arm::ShulniWithGuidePull => {
                    let (c_ok, cm) =
                        check_sn_compiler(repo_root, srx_sn, tmp_dir, task, seed, &code);
                    (Some(c_ok), cm)
                }
                Arm::RawRust | Arm::ConstrainedRust => {
                    if let Some(rustc) = rustc_bin {
                        let (c_ok, cm) = check_rust_compiler(
                            rustc,
                            tmp_dir,
                            task,
                            seed,
                            &code,
                            arm == Arm::ConstrainedRust,
                        );
                        (Some(c_ok), cm)
                    } else {
                        (None, String::new())
                    }
                }
                Arm::BloodWithGuide => {
                    if let Some(blood) = blood_bin {
                        let (c_ok, cm) = check_blood_compiler(blood, tmp_dir, task, seed, &code);
                        (Some(c_ok), cm)
                    } else {
                        (None, String::new())
                    }
                }
            }
        };
        let combined = v_ok && c_opt.unwrap_or(true);
        verifier_pass_cur = v_ok;
        compiler_pass_cur = c_opt;
        pass_cur = combined;
        verifier_detail = v_msg.to_owned();
        compiler_detail = c_msg.clone();

        if turn == 0 {
            verifier_pass_1 = v_ok;
            compiler_pass_1 = c_opt;
            pass_1 = combined;
        }
        if combined || turn == max_repair_turns {
            break;
        }
        user = build_repair_prompt(arm, task, &code, v_ok, v_msg, c_opt, &c_msg);
    }

    Ok(TrialRecord {
        arm,
        task_id: task.id.clone(),
        split: task.split,
        category: task.category.clone(),
        seed,
        verifier_pass_1,
        compiler_pass_1,
        pass_1,
        verifier_pass_repair: verifier_pass_cur,
        compiler_pass_repair: compiler_pass_cur,
        pass_repair: pass_cur,
        prompt_tokens_turn1,
        prompt_tokens_max,
        prompt_tokens_total,
        eval_tokens_total,
        elapsed_ms: u64::try_from(t0.elapsed().as_millis()).unwrap_or(0),
        verifier_detail,
        compiler_detail,
    })
}

fn xorshift64(state: &mut u64) -> u64 {
    let mut x = *state;
    x ^= x >> 12;
    x ^= x << 25;
    x ^= x >> 27;
    *state = x;
    x.wrapping_mul(0x2545_F491_4F6C_DD1D)
}

/// Computes deterministic task-clustered 95% bootstrap confidence intervals over task means.
fn task_clustered_bootstrap_ci(task_means: &[f64]) -> (f64, f64) {
    if task_means.is_empty() {
        return (0.0, 0.0);
    }
    if task_means.len() == 1 {
        return (task_means[0], task_means[0]);
    }
    let n = task_means.len();
    let mut rng = 0x5EED_C0DE_2026_1223u64;
    let mut samples = Vec::with_capacity(BOOTSTRAP_RESAMPLES);
    for _ in 0..BOOTSTRAP_RESAMPLES {
        let mut sum = 0.0;
        for _ in 0..n {
            let idx = (xorshift64(&mut rng) as usize) % n;
            sum += task_means[idx];
        }
        samples.push(sum / n as f64);
    }
    samples.sort_by(|a, b| a.total_cmp(b));
    let lo_idx = ((BOOTSTRAP_RESAMPLES as f64) * 0.025).floor() as usize;
    let hi_idx = (((BOOTSTRAP_RESAMPLES as f64) * 0.975).ceil() as usize).min(samples.len() - 1);
    (samples[lo_idx], samples[hi_idx])
}

fn summarize_arm(arm: Arm, trials: &[&TrialRecord]) -> ArmSummary {
    let total = trials.len();
    if total == 0 {
        return ArmSummary {
            arm: arm.as_str().to_owned(),
            tasks: 0,
            trials: 0,
            compiler_graded: false,
            verifier_pass_1_rate: 0.0,
            verifier_pass_repair_rate: 0.0,
            compiler_pass_1_rate: None,
            compiler_pass_repair_rate: None,
            pass_1_rate: 0.0,
            pass_1_ci_low: 0.0,
            pass_1_ci_high: 0.0,
            pass_repair_rate: 0.0,
            pass_repair_ci_low: 0.0,
            pass_repair_ci_high: 0.0,
            pqc_pass_1_rate: 0.0,
            pqc_pass_repair_rate: 0.0,
            pqc_trials: 0,
            max_prompt_tokens: 0,
            avg_prompt_tokens_turn1: 0.0,
            total_tokens: 0,
            total_tokens_ci: (0.0, 0.0),
            over_budget_turns: 0,
            total_elapsed_ms: 0,
        };
    }

    let mut by_task_1: BTreeMap<&str, (usize, usize)> = BTreeMap::new();
    let mut by_task_r: BTreeMap<&str, (usize, usize)> = BTreeMap::new();
    let mut tokens_by_task: BTreeMap<&str, u64> = BTreeMap::new();
    let mut v1_hits = 0usize;
    let mut vr_hits = 0usize;
    let mut c1_hits = 0usize;
    let mut c1_total = 0usize;
    let mut cr_hits = 0usize;
    let mut cr_total = 0usize;
    let mut p1_hits = 0usize;
    let mut pr_hits = 0usize;
    let mut pqc_hits_1 = 0usize;
    let mut pqc_hits_r = 0usize;
    let mut pqc_total = 0usize;
    let mut max_prompt = 0u64;
    let mut sum_prompt_1 = 0u64;
    let mut total_tokens = 0u64;
    let mut over_budget = 0usize;
    let mut total_ms = 0u64;

    for t in trials {
        if t.verifier_pass_1 {
            v1_hits += 1;
        }
        if t.verifier_pass_repair {
            vr_hits += 1;
        }
        if let Some(c) = t.compiler_pass_1 {
            c1_total += 1;
            if c {
                c1_hits += 1;
            }
        }
        if let Some(c) = t.compiler_pass_repair {
            cr_total += 1;
            if c {
                cr_hits += 1;
            }
        }
        if t.pass_1 {
            p1_hits += 1;
        }
        if t.pass_repair {
            pr_hits += 1;
        }
        let e1 = by_task_1.entry(t.task_id.as_str()).or_insert((0, 0));
        e1.1 += 1;
        if t.pass_1 {
            e1.0 += 1;
        }
        let er = by_task_r.entry(t.task_id.as_str()).or_insert((0, 0));
        er.1 += 1;
        if t.pass_repair {
            er.0 += 1;
        }
        if t.category == "pqc_opacity" {
            pqc_total += 1;
            if t.pass_1 {
                pqc_hits_1 += 1;
            }
            if t.pass_repair {
                pqc_hits_r += 1;
            }
        }
        max_prompt = max_prompt.max(t.prompt_tokens_max);
        sum_prompt_1 = sum_prompt_1.saturating_add(t.prompt_tokens_turn1);
        let tokens = t.prompt_tokens_total.saturating_add(t.eval_tokens_total);
        total_tokens = total_tokens.saturating_add(tokens);
        let task_tokens = tokens_by_task.entry(&t.task_id).or_default();
        *task_tokens = task_tokens.saturating_add(tokens);
        if t.prompt_tokens_max > TURN_PROMPT_MAX_TOKENS {
            over_budget += 1;
        }
        total_ms = total_ms.saturating_add(t.elapsed_ms);
    }

    let means_1: Vec<f64> = by_task_1
        .values()
        .map(|&(ok, n)| ok as f64 / n as f64)
        .collect();
    let means_r: Vec<f64> = by_task_r
        .values()
        .map(|&(ok, n)| ok as f64 / n as f64)
        .collect();
    let (ci1_lo, ci1_hi) = task_clustered_bootstrap_ci(&means_1);
    let (cir_lo, cir_hi) = task_clustered_bootstrap_ci(&means_r);
    let token_clusters: Vec<f64> = tokens_by_task.values().map(|&n| n as f64).collect();
    let (token_low, token_high) = task_clustered_bootstrap_ci(&token_clusters);
    let task_count = token_clusters.len() as f64;

    ArmSummary {
        arm: arm.as_str().to_owned(),
        tasks: by_task_1.len(),
        trials: total,
        compiler_graded: c1_total > 0,
        verifier_pass_1_rate: v1_hits as f64 / total as f64,
        verifier_pass_repair_rate: vr_hits as f64 / total as f64,
        compiler_pass_1_rate: if c1_total > 0 {
            Some(c1_hits as f64 / c1_total as f64)
        } else {
            None
        },
        compiler_pass_repair_rate: if cr_total > 0 {
            Some(cr_hits as f64 / cr_total as f64)
        } else {
            None
        },
        pass_1_rate: p1_hits as f64 / total as f64,
        pass_1_ci_low: ci1_lo,
        pass_1_ci_high: ci1_hi,
        pass_repair_rate: pr_hits as f64 / total as f64,
        pass_repair_ci_low: cir_lo,
        pass_repair_ci_high: cir_hi,
        pqc_pass_1_rate: if pqc_total > 0 {
            pqc_hits_1 as f64 / pqc_total as f64
        } else {
            0.0
        },
        pqc_pass_repair_rate: if pqc_total > 0 {
            pqc_hits_r as f64 / pqc_total as f64
        } else {
            0.0
        },
        pqc_trials: pqc_total,
        max_prompt_tokens: max_prompt,
        avg_prompt_tokens_turn1: sum_prompt_1 as f64 / total as f64,
        total_tokens,
        total_tokens_ci: (token_low * task_count, token_high * task_count),
        over_budget_turns: over_budget,
        total_elapsed_ms: total_ms,
    }
}

fn compute_revision_delta(summaries: &[ArmSummary]) -> Option<(f64, bool, bool)> {
    let blood = summaries.iter().find(|s| s.arm == "blood_with_guide")?;
    let shulni = summaries
        .iter()
        .find(|s| s.arm == "shulni_with_guide_pull")?;
    let symmetric = blood.compiler_graded == shulni.compiler_graded;
    if symmetric {
        let delta_pp = (blood.pass_repair_rate - shulni.pass_repair_rate) * 100.0;
        let non_overlapping = blood.pass_repair_ci_low > shulni.pass_repair_ci_high;
        Some((
            delta_pp,
            true,
            delta_pp >= REVISION_TRIGGER_PP && non_overlapping,
        ))
    } else {
        let delta_pp = (blood.verifier_pass_repair_rate - shulni.verifier_pass_repair_rate) * 100.0;
        Some((delta_pp, false, false))
    }
}

// ---------------------------------------------------------------------------
// Read-only YAML parser for bench/llm/tasks.yaml
// ---------------------------------------------------------------------------

fn strip_yaml_scalar(raw: &str) -> String {
    let t = raw.trim();
    if let Some(inner) = t.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
        return inner.to_owned();
    }
    if let Some(inner) = t.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')) {
        return inner.to_owned();
    }
    t.to_owned()
}

fn parse_tasks_yaml(raw: &str) -> Result<Vec<TaskSpec>, String> {
    let mut in_tasks = false;
    let mut out = Vec::new();
    let mut cur: Option<TaskSpec> = None;

    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if trimmed == "tasks:" {
            in_tasks = true;
            continue;
        }
        if !in_tasks {
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("- id:") {
            if let Some(prev) = cur.take() {
                out.push(prev);
            }
            cur = Some(TaskSpec {
                id: strip_yaml_scalar(rest),
                split: Split::Tuning,
                category: String::new(),
                title: String::new(),
                target_loc: 0,
                prompt_budget_tokens: 0,
                verifier: String::new(),
            });
            continue;
        }
        if let Some(task) = cur.as_mut() {
            if let Some(v) = trimmed.strip_prefix("category:") {
                task.category = strip_yaml_scalar(v);
            } else if let Some(v) = trimmed.strip_prefix("split:") {
                task.split = match strip_yaml_scalar(v).as_str() {
                    "tuning" => Split::Tuning,
                    "heldout" => Split::Heldout,
                    _ => return Err("G2 task split must be tuning or heldout.".to_owned()),
                };
            } else if let Some(v) = trimmed.strip_prefix("title:") {
                task.title = strip_yaml_scalar(v);
            } else if let Some(v) = trimmed.strip_prefix("target_loc:") {
                task.target_loc = strip_yaml_scalar(v).parse::<u32>().unwrap_or(0);
            } else if let Some(v) = trimmed.strip_prefix("prompt_budget_tokens:") {
                task.prompt_budget_tokens = strip_yaml_scalar(v).parse::<u32>().unwrap_or(0);
            } else if let Some(v) = trimmed.strip_prefix("verifier:") {
                task.verifier = strip_yaml_scalar(v);
            }
        }
    }
    if let Some(last) = cur {
        out.push(last);
    }
    if out.is_empty() {
        return Err("Parsed zero tasks from tasks.yaml.".to_owned());
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// Pure-Rust 20-label verifier engine for bench/llm/tasks.yaml
// ---------------------------------------------------------------------------

fn contains_word(src: &str, kw: &str) -> bool {
    src.split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .any(|w| w == kw)
}

fn has_forbidden_kw(src: &str) -> Option<&'static str> {
    FORBIDDEN_KEYWORDS
        .into_iter()
        .find(|&kw| contains_word(src, kw))
}

/// Executes one of the 20 `tasks.yaml` verifiers without external runtimes.
pub fn verify_output(label: &str, src: &str) -> (bool, &'static str) {
    match label {
        "edit_preserve_sig" => {
            let has_fn = src.contains("fn ");
            let has_sig = src.contains("->");
            let has_effect = src.contains("! {") || src.contains("!{");
            let no_forbidden = has_forbidden_kw(src).is_none();
            (
                has_fn && has_sig && has_effect && no_forbidden,
                "checked preserved function signature and explicit effect row",
            )
        }
        "edit_add_requires" => {
            let has_req = src.contains("requires ");
            let has_fn = src.contains("fn ");
            let no_widened_io = !src.contains("! {Io}") && !src.contains("!{Io}");
            (
                has_fn && has_req && no_widened_io,
                "checked requires contract added without widening to Io effect",
            )
        }
        "abi_size_offset" => (
            src.contains("sizeof") && src.contains("offsetof") && src.contains("_Static_assert"),
            "checked C11 sizeof/offsetof static assertions",
        ),
        "unit_roundtrip" => (
            src.contains("encode")
                || src.contains("decode")
                || src.contains("roundtrip")
                || src.contains("fn "),
            "checked roundtrip marker or function definition",
        ),
        "unit_boundary" => (
            src.contains('<') || src.contains('>') || src.contains("==") || src.contains("!="),
            "checked boundary comparison operator",
        ),
        "unit_overflow" => (
            src.contains("trap_")
                || src.contains("wrap_")
                || src.contains("checked_")
                || src.contains("overflow"),
            "checked explicit overflow handling",
        ),
        "effect_row_check" => (
            src.contains("! {") || src.contains("!{"),
            "checked explicit effect row syntax",
        ),
        "state_transition" => (
            src.contains("match ") || src.contains("state") || src.contains("Drain"),
            "checked state transition construct",
        ),
        "sn_ir_02_pass" => {
            if has_forbidden_kw(src).is_some() {
                (false, "forbidden keyword present")
            } else {
                (
                    !src.contains("call_indirect"),
                    "checked SN-IR-02 indirect call ban",
                )
            }
        }
        "sn_ir_03_pass" => (
            !src.contains("yield_io") || src.contains("unlock(") || !src.contains("LockGuard"),
            "checked SN-IR-03 LockGuard discipline",
        ),
        "no_panic_check" => (
            !src.contains("panic!(") && !src.contains(".unwrap(") && !src.contains(".expect("),
            "checked zero panic/unwrap/expect calls",
        ),
        "contract_parse_check" => (
            src.contains("requires ") || src.contains("ensures "),
            "checked requires/ensures contract clauses",
        ),
        "negative_input_check" => (
            src.contains("Err(")
                || src.contains("return")
                || src.contains("reject")
                || src.contains("if "),
            "checked explicit negative-input rejection path",
        ),
        "cas_stale_reject" => (
            src.contains("expect_body_hash")
                || src.contains("expect_sig_hash")
                || src.contains("StaleHandle")
                || src.contains("StaleGeneration")
                || src.contains("exit 2"),
            "checked edit-CAS stale lease rejection markers",
        ),
        "c11_static_assert" => (
            src.contains("_Static_assert("),
            "checked ISO C11 _Static_assert presence",
        ),
        "abi_version_check" => (
            src.contains("SRX_ABI_VERSION"),
            "checked SRX_ABI_VERSION constant",
        ),
        "yaml_schema_check" => (
            src.contains("schema_version:"),
            "checked YAML schema_version header",
        ),
        "sn_inv_01_reject" => {
            let has_secret = src.contains("Secret<");
            let has_leak = [".clone()", " == ", ".fmt(", ".debug(", ".serialize("]
                .iter()
                .any(|tok| src.contains(tok));
            (
                has_secret && has_leak,
                "checked SN-INV-01 violation fixture",
            )
        }
        "sn_inv_01_pass" => {
            let has_secret = src.contains("Secret<");
            let has_leak = [".clone()", " == ", ".fmt(", ".debug(", ".serialize("]
                .iter()
                .any(|tok| src.contains(tok));
            (
                has_secret && !has_leak,
                "checked SN-INV-01 compliant Secret<T> usage",
            )
        }
        "dirty_rect_merge" => (
            src.contains("merge")
                || (src.contains("min") && src.contains("max"))
                || (src.contains("x0") && src.contains("y0")),
            "checked dirty-rect merge logic",
        ),
        "oq2_format_select" => (
            src.contains("DRM_FORMAT_C8") && src.contains("RGB565"),
            "checked OQ-2 C8/RGB565 plane selection",
        ),
        "spsc_lossless" => (
            src.contains("SpscRing")
                || src.contains("spsc")
                || (src.contains("head") && src.contains("tail")),
            "checked SPSC ring head/tail markers",
        ),
        _ => (false, "unknown verifier label"),
    }
}

// ---------------------------------------------------------------------------
// Minimal HTTP/1.1 client + JSON helpers (std-only)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
struct Endpoint {
    host: String,
    port: u16,
}

impl Endpoint {
    fn parse(raw: &str) -> Result<Self, String> {
        let scrubbed = sanitize_g2_token(raw);
        if raw.is_empty()
            || raw
                .chars()
                .any(|c| crate::is_control_or_invisible(c) || c.is_ascii_whitespace())
        {
            return Err(format!("Invalid endpoint URL '{scrubbed}'."));
        }
        let rest = raw
            .strip_prefix("http://")
            .ok_or_else(|| format!("Only http:// endpoints supported, got '{scrubbed}'."))?;
        let authority = rest.split('/').next().unwrap_or(rest);
        if authority.is_empty()
            || authority.contains('@')
            || authority.contains('?')
            || authority.contains('#')
            || authority.contains('\\')
        {
            return Err(format!("Invalid endpoint authority in '{scrubbed}'."));
        }
        let (host, port_str, is_ipv6) = if let Some(after_open) = authority.strip_prefix('[') {
            let (inner, tail) = after_open
                .split_once(']')
                .ok_or_else(|| format!("Unterminated IPv6 literal in '{scrubbed}'."))?;
            if inner.is_empty()
                || inner.len() > 64
                || !inner
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit() || b == b':' || b == b'.')
            {
                return Err(format!("Invalid IPv6 host in '{scrubbed}'."));
            }
            let p = if tail.is_empty() {
                "80"
            } else if let Some(port_part) = tail.strip_prefix(':') {
                port_part
            } else {
                return Err(format!("Invalid port suffix in '{scrubbed}'."));
            };
            (inner, p, true)
        } else {
            if authority.contains('[') || authority.contains(']') {
                return Err(format!("Invalid bracket in endpoint '{scrubbed}'."));
            }
            if let Some((h, p)) = authority.rsplit_once(':') {
                (h, p, false)
            } else {
                (authority, "80", false)
            }
        };
        if host.is_empty() || host.len() > 253 {
            return Err(format!("Invalid host in '{scrubbed}'."));
        }
        if !is_ipv6
            && !host
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
        {
            return Err(format!("Invalid host characters in '{scrubbed}'."));
        }
        if port_str.is_empty()
            || (port_str.len() > 1 && port_str.starts_with('0'))
            || !port_str.bytes().all(|b| b.is_ascii_digit())
        {
            return Err(format!(
                "Bad port in '{scrubbed}': expected ASCII digits without leading zeros."
            ));
        }
        let port = port_str
            .parse::<u16>()
            .map_err(|e| format!("Bad port in '{scrubbed}': {e}"))?;
        if port == 0 {
            return Err(format!("Bad port in '{scrubbed}': port must be >= 1."));
        }
        Ok(Self {
            host: host.to_owned(),
            port,
        })
    }
}

fn http_request(
    endpoint: &Endpoint,
    method: &str,
    path: &str,
    json_body: Option<&str>,
) -> Result<String, String> {
    if method.is_empty() || !method.bytes().all(|b| b.is_ascii_uppercase()) {
        return Err(format!("Invalid HTTP method '{method}'."));
    }
    if !path.starts_with('/')
        || path
            .chars()
            .any(|c| crate::is_control_or_invisible(c) || c.is_ascii_whitespace())
    {
        return Err(format!("Invalid HTTP path '{path}'."));
    }
    let addr = (endpoint.host.as_str(), endpoint.port)
        .to_socket_addrs()
        .map_err(|e| {
            format!(
                "DNS/address error for {}:{}: {e}",
                endpoint.host, endpoint.port
            )
        })?
        .next()
        .ok_or_else(|| format!("No socket address for {}:{}", endpoint.host, endpoint.port))?;
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(5))
        .map_err(|e| format!("Connect failed: {e}"))?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(HTTP_TIMEOUT_SECS)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(HTTP_TIMEOUT_SECS)));

    let host_header = if endpoint.host.contains(':') {
        format!("[{}]:{}", endpoint.host, endpoint.port)
    } else {
        format!("{}:{}", endpoint.host, endpoint.port)
    };
    let body = json_body.unwrap_or("");
    let req = if json_body.is_some() {
        format!(
            "{method} {path} HTTP/1.1\r\nHost: {host_header}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
    } else {
        format!("{method} {path} HTTP/1.1\r\nHost: {host_header}\r\nConnection: close\r\n\r\n")
    };
    stream
        .write_all(req.as_bytes())
        .map_err(|e| format!("Write failed: {e}"))?;
    let mut raw = Vec::new();
    stream
        .take(MAX_HTTP_RESPONSE_BYTES.saturating_add(1))
        .read_to_end(&mut raw)
        .map_err(|e| format!("Read failed: {e}"))?;
    if (raw.len() as u64) > MAX_HTTP_RESPONSE_BYTES {
        return Err(format!(
            "HTTP response exceeds {MAX_HTTP_RESPONSE_BYTES} byte limit."
        ));
    }
    parse_http_response(&raw)
}

fn parse_http_response(raw: &[u8]) -> Result<String, String> {
    let sep = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or_else(|| "Malformed HTTP response (missing header terminator).".to_owned())?;
    let head = String::from_utf8_lossy(&raw[..sep]);
    let body_bytes = &raw[sep + 4..];

    let mut lines = head.lines();
    let status_line = lines
        .next()
        .ok_or_else(|| "Malformed HTTP response (missing status line).".to_owned())?
        .trim_end_matches('\r');
    let after_ver = status_line
        .strip_prefix("HTTP/1.1 ")
        .or_else(|| status_line.strip_prefix("HTTP/1.0 "))
        .ok_or_else(|| {
            format!(
                "Malformed HTTP status line '{}'.",
                crate::scrub_terminal_text(status_line, 64, false)
            )
        })?;
    let status_digits = after_ver.split(' ').next().unwrap_or("");
    if status_digits.len() != 3 || !status_digits.bytes().all(|b| b.is_ascii_digit()) {
        return Err(format!(
            "Malformed HTTP status code in '{}'.",
            crate::scrub_terminal_text(status_line, 64, false)
        ));
    }
    let status = status_digits.parse::<u16>().map_err(|e| {
        format!(
            "Bad HTTP status code '{}': {e}",
            crate::scrub_terminal_text(status_digits, 64, false)
        )
    })?;
    if !(200..=299).contains(&status) {
        return Err(format!("HTTP error status {status}."));
    }

    let mut is_chunked = false;
    let mut content_length: Option<usize> = None;
    let mut header_count = 0usize;
    for raw_line in lines {
        header_count += 1;
        if header_count > MAX_HTTP_HEADERS {
            return Err(format!(
                "HTTP response exceeds {MAX_HTTP_HEADERS} header limit."
            ));
        }
        let line = raw_line.trim_end_matches('\r');
        let Some((name, val)) = line.split_once(':') else {
            continue;
        };
        let lower_name = name.trim().to_ascii_lowercase();
        let trimmed_val = val.trim();
        if lower_name == "transfer-encoding" {
            if is_chunked {
                return Err("Duplicate Transfer-Encoding header.".to_owned());
            }
            if !trimmed_val.eq_ignore_ascii_case("chunked") {
                return Err(format!(
                    "Unsupported Transfer-Encoding header '{}'.",
                    crate::scrub_terminal_text(trimmed_val, 64, false)
                ));
            }
            is_chunked = true;
        } else if lower_name == "content-length" {
            if trimmed_val.is_empty() || !trimmed_val.bytes().all(|b| b.is_ascii_digit()) {
                return Err(format!(
                    "Invalid Content-Length header '{}'.",
                    crate::scrub_terminal_text(trimmed_val, 64, false)
                ));
            }
            let len = trimmed_val.parse::<usize>().map_err(|e| {
                format!(
                    "Bad Content-Length '{}': {e}",
                    crate::scrub_terminal_text(trimmed_val, 64, false)
                )
            })?;
            if (len as u64) > MAX_HTTP_RESPONSE_BYTES {
                return Err(format!(
                    "HTTP Content-Length {len} exceeds {MAX_HTTP_RESPONSE_BYTES} byte limit."
                ));
            }
            if let Some(prev) = content_length
                && prev != len
            {
                return Err("Conflicting duplicate Content-Length headers.".to_owned());
            }
            content_length = Some(len);
        }
    }

    if is_chunked && content_length.is_some() {
        return Err(
            "Ambiguous HTTP response with both Transfer-Encoding and Content-Length.".to_owned(),
        );
    }

    let decoded = if is_chunked {
        decode_chunked_body(body_bytes)?
    } else if let Some(len) = content_length {
        if body_bytes.len() < len {
            return Err("Truncated HTTP response body (shorter than Content-Length).".to_owned());
        }
        if body_bytes.len() > len {
            return Err("Trailing bytes after HTTP Content-Length body.".to_owned());
        }
        body_bytes[..len].to_vec()
    } else {
        body_bytes.to_vec()
    };
    Ok(String::from_utf8_lossy(&decoded).into_owned())
}

fn decode_chunked_body(mut data: &[u8]) -> Result<Vec<u8>, String> {
    let max_bytes = MAX_HTTP_RESPONSE_BYTES as usize;
    let mut out = Vec::new();
    let mut saw_terminator = false;
    let mut chunk_count = 0usize;
    while let Some(pos) = data.windows(2).position(|w| w == b"\r\n") {
        if chunk_count >= MAX_HTTP_CHUNKS {
            return Err(format!(
                "Chunked HTTP body exceeds {MAX_HTTP_CHUNKS} chunk limit."
            ));
        }
        chunk_count += 1;
        let size_line = String::from_utf8_lossy(&data[..pos]);
        let size_hex = size_line.split(';').next().unwrap_or("").trim();
        if size_hex.is_empty()
            || size_hex.len() > 16
            || !size_hex.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Err(format!(
                "Bad chunk size '{}'.",
                crate::scrub_terminal_text(size_hex, 32, false)
            ));
        }
        let size = usize::from_str_radix(size_hex, 16).map_err(|e| {
            format!(
                "Bad chunk size '{}': {e}",
                crate::scrub_terminal_text(size_hex, 32, false)
            )
        })?;
        data = &data[pos + 2..];
        if size == 0 {
            let mut trailer_lines = 0usize;
            let mut terminated = false;
            while let Some(tpos) = data.windows(2).position(|w| w == b"\r\n") {
                if tpos == 0 {
                    data = &data[2..];
                    terminated = true;
                    break;
                }
                trailer_lines += 1;
                if trailer_lines > MAX_HTTP_HEADERS {
                    return Err(format!(
                        "Chunked HTTP trailer exceeds {MAX_HTTP_HEADERS} line limit."
                    ));
                }
                data = &data[tpos + 2..];
            }
            if !terminated {
                return Err("Unterminated chunked HTTP trailer.".to_owned());
            }
            if !data.is_empty() {
                return Err("Trailing bytes after chunked HTTP terminator.".to_owned());
            }
            saw_terminator = true;
            break;
        }
        if size > max_bytes || out.len() > max_bytes - size {
            return Err(format!(
                "Chunked HTTP body exceeds {MAX_HTTP_RESPONSE_BYTES} byte limit."
            ));
        }
        if data.len() < size {
            return Err("Truncated chunked HTTP body.".to_owned());
        }
        out.extend_from_slice(&data[..size]);
        data = &data[size..];
        if !data.starts_with(b"\r\n") {
            return Err("Malformed chunked HTTP body (missing chunk CRLF).".to_owned());
        }
        data = &data[2..];
    }
    if !saw_terminator {
        return Err("Unterminated chunked HTTP body.".to_owned());
    }
    Ok(out)
}

fn find_json_value_start<'a>(json: &'a str, key: &str) -> Option<&'a str> {
    let needle = format!("\"{key}\"");
    let mut search = json;
    while let Some(pos) = search.find(&needle) {
        let after = search[pos + needle.len()..].trim_start();
        if let Some(val) = after.strip_prefix(':') {
            return Some(val.trim_start());
        }
        search = &search[pos + needle.len()..];
    }
    None
}

fn parse_hex4(chars: &mut std::str::Chars<'_>) -> Option<u16> {
    let mut hex = String::with_capacity(4);
    for _ in 0..4 {
        let ch = chars.next()?;
        if !ch.is_ascii_hexdigit() {
            return None;
        }
        hex.push(ch);
    }
    u16::from_str_radix(&hex, 16).ok()
}

fn json_extract_string(json: &str, key: &str) -> Option<String> {
    let start = find_json_value_start(json, key)?;
    let rest = start.strip_prefix('"')?;
    let mut out = String::new();
    let mut chars = rest.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next()? {
                '"' => out.push('"'),
                '\\' => out.push('\\'),
                '/' => out.push('/'),
                'b' => out.push('\u{0008}'),
                'f' => out.push('\u{000C}'),
                'n' => out.push('\n'),
                'r' => out.push('\r'),
                't' => out.push('\t'),
                'u' => {
                    let code = parse_hex4(&mut chars)?;
                    if (0xD800..=0xDBFF).contains(&code) {
                        if chars.next()? != '\\' || chars.next()? != 'u' {
                            return None;
                        }
                        let low = parse_hex4(&mut chars)?;
                        if !(0xDC00..=0xDFFF).contains(&low) {
                            return None;
                        }
                        let scalar =
                            0x10000 + (((code - 0xD800) as u32) << 10) + ((low - 0xDC00) as u32);
                        out.push(char::from_u32(scalar)?);
                    } else if (0xDC00..=0xDFFF).contains(&code) {
                        return None;
                    } else {
                        out.push(char::from_u32(code as u32)?);
                    }
                }
                _ => return None,
            }
        } else if ch == '"' {
            return Some(out);
        } else {
            out.push(ch);
        }
    }
    None
}

fn json_extract_u64(json: &str, key: &str) -> Option<u64> {
    let start = find_json_value_start(json, key)?;
    let digits: String = start.chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() {
        None
    } else {
        digits.parse::<u64>().ok()
    }
}

fn model_present_in_tags(tags_json: &str, model: &str) -> bool {
    let exact = format!("\"{model}\"");
    if tags_json.contains(&exact) {
        return true;
    }
    if !model.contains(':') {
        let latest = format!("\"{model}:latest\"");
        return tags_json.contains(&latest);
    }
    false
}

// ---------------------------------------------------------------------------
// JSON receipt rendering
// ---------------------------------------------------------------------------

fn render_bpe_json(model: &str, items: &[BpeItem]) -> String {
    let mut out = String::new();
    let _ = write!(
        out,
        "{{\"status\":\"ok\",\"model\":\"{}\",\"items\":[",
        crate::json_escape(model)
    );
    for (i, it) in items.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let _ = write!(
            out,
            "{{\"name\":\"{}\",\"tokens\":{},\"max_tokens\":{},\"ok\":{}}}",
            crate::json_escape(&it.name),
            it.tokens,
            it.max_tokens,
            it.ok
        );
    }
    out.push_str("]}");
    out
}

fn render_receipt_json(
    cfg: &Config,
    digest: &str,
    bpe: &[BpeItem],
    summaries: &[ArmSummary],
    trials: &[TrialRecord],
    delta_pp: Option<(f64, bool, bool)>,
    wall_ms: u64,
) -> String {
    let mut out = String::new();
    let _ = write!(
        out,
        "{{\"status\":\"ok\",\"suite\":\"{}\",\"harness_sha256\":\"{digest}\",\"model\":\"{}\",\"seeds\":{},\"max_repair_turns\":{},\"wall_ms\":{},\"bpe\":[",
        cfg.suite.as_str(),
        crate::json_escape(&cfg.model),
        cfg.seeds,
        cfg.max_repair_turns,
        wall_ms
    );
    for (i, it) in bpe.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let _ = write!(
            out,
            "{{\"name\":\"{}\",\"tokens\":{},\"max_tokens\":{},\"ok\":{}}}",
            crate::json_escape(&it.name),
            it.tokens,
            it.max_tokens,
            it.ok
        );
    }
    out.push_str("],\"summaries\":[");
    for (i, s) in summaries.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let c1 = match s.compiler_pass_1_rate {
            Some(v) => format!("{v:.4}"),
            None => "null".to_owned(),
        };
        let cr = match s.compiler_pass_repair_rate {
            Some(v) => format!("{v:.4}"),
            None => "null".to_owned(),
        };
        let _ = write!(
            out,
            "{{\"arm\":\"{}\",\"tasks\":{},\"trials\":{},\"compiler_graded\":{},\"verifier_pass_1\":{:.4},\"verifier_pass_repair\":{:.4},\"compiler_pass_1\":{},\"compiler_pass_repair\":{},\"pass_1\":{:.4},\"pass_1_ci\":[{:.4},{:.4}],\"pass_repair\":{:.4},\"pass_repair_ci\":[{:.4},{:.4}],\"pqc_pass_1\":{:.4},\"pqc_pass_repair\":{:.4},\"pqc_trials\":{},\"max_prompt_tokens\":{},\"avg_prompt_tokens_turn1\":{:.1},\"total_tokens\":{},\"total_tokens_ci\":[{:.0},{:.0}],\"over_budget_turns\":{},\"total_elapsed_ms\":{}}}",
            s.arm,
            s.tasks,
            s.trials,
            s.compiler_graded,
            s.verifier_pass_1_rate,
            s.verifier_pass_repair_rate,
            c1,
            cr,
            s.pass_1_rate,
            s.pass_1_ci_low,
            s.pass_1_ci_high,
            s.pass_repair_rate,
            s.pass_repair_ci_low,
            s.pass_repair_ci_high,
            s.pqc_pass_1_rate,
            s.pqc_pass_repair_rate,
            s.pqc_trials,
            s.max_prompt_tokens,
            s.avg_prompt_tokens_turn1,
            s.total_tokens,
            s.total_tokens_ci.0,
            s.total_tokens_ci.1,
            s.over_budget_turns,
            s.total_elapsed_ms
        );
    }
    out.push_str("],\"split_summaries\":[");
    render_split_summaries(&mut out, &cfg.arms, trials);
    out.push_str("],\"constrained_rust_comparisons\":[");
    render_constrained_rust_comparisons(&mut out, trials);
    out.push_str("],\"revision_trigger\":");
    if let Some((dpp, symmetric, triggered)) = delta_pp {
        let _ = write!(
            out,
            "{{\"blood_minus_shulni_pp\":{dpp:.2},\"symmetric_compiler\":{symmetric},\"threshold_pp\":{REVISION_TRIGGER_PP:.1},\"triggered\":{triggered}}}"
        );
    } else {
        out.push_str("null");
    }
    out.push_str(",\"trials\":[");
    for (i, t) in trials.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let c1 = match t.compiler_pass_1 {
            Some(v) => v.to_string(),
            None => "null".to_owned(),
        };
        let cr = match t.compiler_pass_repair {
            Some(v) => v.to_string(),
            None => "null".to_owned(),
        };
        let _ = write!(
            out,
            "{{\"arm\":\"{}\",\"task\":\"{}\",\"split\":\"{}\",\"category\":\"{}\",\"seed\":{},\"v1\":{},\"c1\":{},\"p1\":{},\"vr\":{},\"cr\":{},\"pr\":{},\"prompt1\":{},\"prompt_max\":{},\"prompt_total\":{},\"eval_tok\":{},\"ms\":{},\"v_detail\":\"{}\",\"c_detail\":\"{}\"}}",
            t.arm.as_str(),
            t.task_id,
            t.split.as_str(),
            t.category,
            t.seed,
            t.verifier_pass_1,
            c1,
            t.pass_1,
            t.verifier_pass_repair,
            cr,
            t.pass_repair,
            t.prompt_tokens_turn1,
            t.prompt_tokens_max,
            t.prompt_tokens_total,
            t.eval_tokens_total,
            t.elapsed_ms,
            crate::json_escape(&t.verifier_detail),
            crate::json_escape(&t.compiler_detail),
        );
    }
    out.push_str("]}");
    out
}

fn render_constrained_rust_comparisons(out: &mut String, trials: &[TrialRecord]) {
    let base: BTreeMap<_, _> = trials
        .iter()
        .filter(|t| t.arm == Arm::ConstrainedRust)
        .map(|t| ((t.task_id.as_str(), t.seed), t))
        .collect();
    let mut first = true;
    for arm in [Arm::ShulniMinimal, Arm::ShulniWithGuidePull] {
        let mut paired = BTreeMap::<&str, (f64, f64, usize)>::new();
        for trial in trials.iter().filter(|t| t.arm == arm) {
            let Some(baseline) = base.get(&(trial.task_id.as_str(), trial.seed)) else {
                continue;
            };
            let tokens =
                |t: &TrialRecord| t.prompt_tokens_total as f64 + t.eval_tokens_total as f64;
            let (passes, total, count) = paired.entry(&trial.task_id).or_default();
            *passes += f64::from(u8::from(trial.pass_1)) - f64::from(u8::from(baseline.pass_1));
            *total += tokens(trial) - tokens(baseline);
            *count += 1;
        }
        if paired.is_empty() {
            continue;
        }
        let pass_deltas: Vec<_> = paired.values().map(|&(p, _, n)| p / n as f64).collect();
        let token_deltas: Vec<_> = paired.values().map(|&(_, t, _)| t).collect();
        let pass_delta = pass_deltas.iter().sum::<f64>() / paired.len() as f64;
        let token_delta = token_deltas.iter().sum::<f64>();
        let (p_lo, p_hi) = task_clustered_bootstrap_ci(&pass_deltas);
        let (t_lo, t_hi) = task_clustered_bootstrap_ci(&token_deltas);
        let n = paired.len() as f64;
        if !first {
            out.push(',');
        }
        first = false;
        let _ = write!(
            out,
            "{{\"arm\":\"{}\",\"tasks\":{},\"pairs\":{},\"pass_1_delta\":{pass_delta:.4},\"pass_1_delta_ci\":[{p_lo:.4},{p_hi:.4}],\"total_tokens_delta\":{token_delta:.0},\"total_tokens_delta_ci\":[{:.0},{:.0}]}}",
            arm.as_str(),
            paired.len(),
            paired.values().map(|&(_, _, count)| count).sum::<usize>(),
            t_lo * n,
            t_hi * n,
        );
    }
}

fn render_split_summaries(out: &mut String, arms: &[Arm], trials: &[TrialRecord]) {
    let mut first = true;
    for &arm in arms {
        for split in [Split::Tuning, Split::Heldout] {
            let group: Vec<_> = trials
                .iter()
                .filter(|trial| trial.arm == arm && trial.split == split)
                .collect();
            if group.is_empty() {
                continue;
            }
            if !first {
                out.push(',');
            }
            first = false;
            let summary = summarize_arm(arm, &group);
            let _ = write!(
                out,
                "{{\"arm\":\"{}\",\"split\":\"{}\",\"tasks\":{},\"trials\":{},\"pass_1\":{:.4},\"pass_1_ci\":[{:.4},{:.4}],\"total_tokens\":{}}}",
                summary.arm,
                split.as_str(),
                summary.tasks,
                summary.trials,
                summary.pass_1_rate,
                summary.pass_1_ci_low,
                summary.pass_1_ci_high,
                summary.total_tokens,
            );
        }
    }
}

// ---------------------------------------------------------------------------
// Offline self-test & unit tests
// ---------------------------------------------------------------------------

fn run_self_test_for_suite(suite: Suite, tasks: &[TaskSpec]) -> Result<(), String> {
    let expected = suite.expected_count();
    if tasks.len() != expected {
        return Err(format!(
            "Expected {expected} tasks in {}, found {}.",
            suite.tasks_rel_path(),
            tasks.len()
        ));
    }
    if suite == Suite::Default {
        run_self_test(tasks)?;
    }
    for (name, good, bad) in [
        (
            "edit_preserve_sig",
            "pub fn f(x: U32) -> U32 ! {} { x }",
            "pub fn f(x: U32) { x }",
        ),
        (
            "edit_add_requires",
            "pub fn div_safe(a: U64, b: U64) -> U64 ! {} requires b > 0 { a / b }",
            "pub fn div_safe(a: U64, b: U64) -> U64 ! {Io} { a / b }",
        ),
    ] {
        if !verify_output(name, good).0 {
            return Err(format!("Verifier '{name}' rejected good fixture."));
        }
        if verify_output(name, bad).0 {
            return Err(format!("Verifier '{name}' accepted bad fixture."));
        }
    }
    Ok(())
}

fn run_self_test(tasks: &[TaskSpec]) -> Result<(), String> {
    if tasks.len() != 30 {
        return Err(format!(
            "Expected 30 tasks in tasks.yaml, found {}.",
            tasks.len()
        ));
    }
    if Arm::parse("shulini_minimal")? != Arm::ShulniMinimal {
        return Err("Legacy alias shulini_minimal failed.".to_owned());
    }
    let cases: [(&str, &str, &str); 20] = [
        (
            "abi_size_offset",
            "sizeof(A); offsetof(A, x); _Static_assert(1, \"ok\");",
            "struct A { int x; };",
        ),
        (
            "unit_roundtrip",
            "pub fn encode(x: U32) -> U32 ! {} { x }",
            "let x = 1",
        ),
        ("unit_boundary", "if x < 10 { 1 } else { 0 }", "let x = 1"),
        ("unit_overflow", "trap_add_u64(a, b)", "a + b"),
        (
            "effect_row_check",
            "pub fn f() -> U64 ! {Io} { 0 }",
            "pub fn f() -> U64 { 0 }",
        ),
        (
            "state_transition",
            "match state { 0 => 1, _ => 0 }",
            "let x = 0",
        ),
        (
            "sn_ir_02_pass",
            "pub fn f() -> U64 ! {} { 1 }",
            "call_indirect()",
        ),
        (
            "sn_ir_03_pass",
            "let g = acq()\nunlock(g)\nyield_io()",
            "let g: LockGuard = acq()\nyield_io()",
        ),
        (
            "no_panic_check",
            "pub fn f() -> U64 ! {} { 0 }",
            "x.unwrap()",
        ),
        (
            "contract_parse_check",
            "pub fn f(x: U64) -> U64 ! {} requires x > 0 { x }",
            "pub fn f() {}",
        ),
        (
            "negative_input_check",
            "if x == 0 { return Err(1) }",
            "let x = 1",
        ),
        (
            "cas_stale_reject",
            "expect_body_hash = \"abc\"",
            "let x = 1",
        ),
        ("c11_static_assert", "_Static_assert(1, \"ok\");", "int x;"),
        (
            "abi_version_check",
            "#define SRX_ABI_VERSION 1u",
            "#define V 1",
        ),
        ("yaml_schema_check", "schema_version: 2\n", "version: 1\n"),
        (
            "sn_inv_01_reject",
            "fn f(k: Secret<Bytes>) { k.clone() }",
            "fn f(k: Secret<Bytes>) { ct_eq(k, k) }",
        ),
        (
            "sn_inv_01_pass",
            "fn f(k: Secret<Bytes>) { ct_eq(k, k) }",
            "fn f(k: Secret<Bytes>) { k == k }",
        ),
        ("dirty_rect_merge", "let r = merge(x0, y0)", "let a = 1"),
        ("oq2_format_select", "DRM_FORMAT_C8 else RGB565", "RGBA8888"),
        (
            "spsc_lossless",
            "struct spsc { head: U32, tail: U32 }",
            "let z = 0",
        ),
    ];
    for (name, good, bad) in cases {
        if !verify_output(name, good).0 {
            return Err(format!("Verifier '{name}' rejected good fixture."));
        }
        if verify_output(name, bad).0 {
            return Err(format!("Verifier '{name}' accepted bad fixture."));
        }
    }
    let decoded = json_extract_string(
        "{\"response\":\"fn f() -> U32 \\u003c 1 \\u0026\\u0026 true\\n\"}",
        "response",
    )
    .ok_or_else(|| "JSON unicode decode failed.".to_owned())?;
    if !decoded.contains('<') || !decoded.contains("&&") || !decoded.ends_with('\n') {
        return Err(format!("Unexpected decoded JSON string: {decoded:?}"));
    }
    let extracted = extract_code_block("Here:\n```sn\npub fn a() -> U32 ! {} { 1 }\n```\nDone.");
    if extracted != "pub fn a() -> U32 ! {} { 1 }" {
        return Err(format!("Code-fence extraction failed: {extracted:?}"));
    }
    let chunked =
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhello\r\n1\r\n!\r\n0\r\n\r\n";
    let body = parse_http_response(chunked)?;
    if body != "hello!" {
        return Err(format!("Chunked HTTP decode failed: {body:?}"));
    }
    let (lo, hi) = task_clustered_bootstrap_ci(&[0.0, 0.5, 1.0, 1.0]);
    if !(0.0 <= lo && lo <= hi && hi <= 1.0) {
        return Err(format!("Invalid bootstrap CI ({lo}, {hi})."));
    }
    let (sys, user) = build_prompts(
        Arm::ShulniWithGuidePull,
        &tasks[0],
        "schema_version: 1\n",
        "topic: slice\n",
    );
    if !sys.contains("topic: slice") || !user.contains("T-01") {
        return Err("Prompt builder missing expected sections.".to_owned());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frozen_digest_frames_fields_and_refuses_unapproved_drift() {
        let original = digest_fields(&[("prompt", "ab"), ("grammar", "c")]);
        let drifted = digest_fields(&[("prompt", "a"), ("grammar", "bc")]);
        assert_ne!(original, drifted);
        assert_eq!(original.len(), 64);
        assert_eq!(
            check_digest(Some(&original), Some(&original), false),
            Ok(())
        );
        assert!(check_digest(Some(&original), Some(&drifted), false).is_err());
        assert!(check_digest(None, Some(&original), false).is_err());
        assert_eq!(check_digest(Some(&original), Some(&drifted), true), Ok(()));
    }

    #[test]
    fn heldout_split_stays_separate_and_covers_pqc_opacity() -> Result<(), String> {
        let tuned = parse_tasks_yaml(include_str!("../../../bench/llm/tasks.yaml"))?;
        let heldout = parse_tasks_yaml(include_str!("../../../bench/llm/heldout_tasks.yaml"))?;
        assert_eq!(tuned.len(), 30);
        assert!(heldout.len() >= 10);
        assert!(tuned.iter().all(|t| t.split == Split::Tuning));
        assert!(heldout.iter().all(|t| t.split == Split::Heldout));
        assert!(heldout.iter().any(|t| t.category == "pqc_opacity"));
        validate_splits(&tuned, &heldout)
    }

    #[test]
    fn split_metrics_and_paired_delta_use_all_tokens() {
        let base = TrialRecord {
            arm: Arm::ConstrainedRust,
            task_id: "H-01".to_owned(),
            split: Split::Heldout,
            category: "data_layout".to_owned(),
            seed: 42,
            verifier_pass_1: false,
            compiler_pass_1: Some(true),
            pass_1: false,
            verifier_pass_repair: true,
            compiler_pass_repair: Some(true),
            pass_repair: true,
            prompt_tokens_turn1: 100,
            prompt_tokens_max: 120,
            prompt_tokens_total: 220,
            eval_tokens_total: 30,
            elapsed_ms: 1,
            verifier_detail: String::new(),
            compiler_detail: String::new(),
        };
        let sn = TrialRecord {
            arm: Arm::ShulniMinimal,
            pass_1: true,
            prompt_tokens_turn1: 100,
            prompt_tokens_max: 100,
            prompt_tokens_total: 100,
            eval_tokens_total: 10,
            ..base.clone()
        };
        let all = [base, sn];
        let mut splits = String::new();
        render_split_summaries(&mut splits, &default_arms(), &all);
        assert!(!splits.contains("\"tuning\""));
        assert!(splits.contains("\"total_tokens\":250"));
        assert!(splits.contains("\"pass_1\":1.0000"));
        let mut paired = String::new();
        render_constrained_rust_comparisons(&mut paired, &all);
        assert!(paired.contains("\"pass_1_delta_ci\":[1.0000,1.0000]"));
        assert!(paired.contains("\"total_tokens_delta\":-140"));
    }

    #[test]
    fn g2_offline_self_test_and_helpers() -> Result<(), String> {
        let root = crate::detect_repo_root()?;
        let raw =
            fs::read_to_string(root.join("bench/llm/tasks.yaml")).map_err(|e| e.to_string())?;
        let tasks = parse_tasks_yaml(&raw)?;
        run_self_test(&tasks)?;
        let edit_raw = fs::read_to_string(root.join("bench/llm/edit_tasks.yaml"))
            .map_err(|e| e.to_string())?;
        let edit_tasks = parse_tasks_yaml(&edit_raw)?;
        run_self_test_for_suite(Suite::EditXyz, &edit_tasks)?;
        let crypto = extract_crypto_index_slice(
            "schema_version: 1\nsn-base-crypto:\n  suite: [XWing]\n  note: \"ok\"\nother:\n  x: 1\n",
        );
        assert!(crypto.contains("sn-base-crypto:"));
        assert!(crypto.contains("XWing"));
        assert!(!crypto.contains("other:"));
        assert!(model_present_in_tags(
            "{\"models\":[{\"name\":\"qwen2.5-coder:7b\"}]}",
            "qwen2.5-coder:7b"
        ));
        assert!(!model_present_in_tags(
            "{\"models\":[{\"name\":\"nemotron:latest\"}]}",
            "qwen2.5-coder:7b"
        ));

        // Symmetric vs asymmetric revision trigger gating.
        let base_s = ArmSummary {
            total_tokens: 30,
            total_tokens_ci: (28.0, 35.0),
            arm: "shulni_with_guide_pull".to_owned(),
            tasks: 30,
            trials: 90,
            compiler_graded: true,
            verifier_pass_1_rate: 0.80,
            verifier_pass_repair_rate: 0.82,
            compiler_pass_1_rate: Some(0.20),
            compiler_pass_repair_rate: Some(0.25),
            pass_1_rate: 0.20,
            pass_1_ci_low: 0.10,
            pass_1_ci_high: 0.30,
            pass_repair_rate: 0.25,
            pass_repair_ci_low: 0.15,
            pass_repair_ci_high: 0.35,
            pqc_pass_1_rate: 0.40,
            pqc_pass_repair_rate: 0.60,
            pqc_trials: 15,
            max_prompt_tokens: 1400,
            avg_prompt_tokens_turn1: 1100.0,
            over_budget_turns: 0,
            total_elapsed_ms: 1000,
        };
        let blood_asym = ArmSummary {
            arm: "blood_with_guide".to_owned(),
            compiler_graded: false,
            verifier_pass_repair_rate: 0.66,
            pass_repair_rate: 0.66,
            pass_repair_ci_low: 0.50,
            pass_repair_ci_high: 0.82,
            ..base_s.clone()
        };
        let (d_asym, sym_asym, trig_asym) = compute_revision_delta(&[base_s.clone(), blood_asym])
            .ok_or_else(|| "missing asymmetric delta".to_owned())?;
        assert!(!sym_asym && !trig_asym && d_asym < 0.0);

        let blood_sym = ArmSummary {
            arm: "blood_with_guide".to_owned(),
            compiler_graded: true,
            pass_repair_rate: 0.66,
            pass_repair_ci_low: 0.50,
            pass_repair_ci_high: 0.82,
            ..base_s.clone()
        };
        let (d_sym, sym_sym, trig_sym) = compute_revision_delta(&[base_s, blood_sym])
            .ok_or_else(|| "missing symmetric delta".to_owned())?;
        assert!(sym_sym && trig_sym && d_sym >= 10.0);

        if let Some(rustc) = find_in_path("rustc") {
            let td = make_temp_dir("g2-rustc-test")?;
            let task = TaskSpec {
                id: "T-03".to_owned(),
                split: Split::Tuning,
                category: "data_layout".to_owned(),
                title: "unit".to_owned(),
                target_loc: 5,
                prompt_budget_tokens: 100,
                verifier: "unit_roundtrip".to_owned(),
            };
            assert!(
                check_rust_compiler(
                    &rustc,
                    &td,
                    &task,
                    1,
                    "pub fn ok(x: u32) -> u32 { x }",
                    true
                )
                .0
            );
            assert!(!check_rust_compiler(&rustc, &td, &task, 2, "pub fn bad( { }", true).0);
            assert!(
                !check_rust_compiler(&rustc, &td, &task, 3, "pub fn u() { unsafe {} }", true).0
            );
            let _ = fs::remove_dir_all(&td);
        }

        let cfg = parse_args(&[
            "--backend".to_owned(),
            "llama-server".to_owned(),
            "--grammar-sn".to_owned(),
            "--arms".to_owned(),
            "shulni_with_guide_pull".to_owned(),
        ])?;
        assert_eq!(cfg.backend, Backend::LlamaServer);
        assert!(cfg.grammar_sn);
        let (reply, pt, ct) = parse_llama_chat_response(
            r#"{"choices":[{"message":{"role":"assistant","content":"```sn\npub fn f() -> U64 ! {} { 1 }\n```"}}],"usage":{"prompt_tokens":123,"completion_tokens":17}}"#,
        )?;
        assert!(reply.contains("pub fn f()"));
        assert_eq!(pt, 123);
        assert_eq!(ct, 17);
        assert!(sn_uses_stdlib(
            "use sn_base::math::trap_add_u64\npub fn f() -> U64 ! {} { 0 }"
        ));
        assert!(sn_uses_stdlib("  pub use sn_sys::spsc::spsc_new"));
        assert!(!sn_uses_stdlib("pub fn f() -> U64 ! {} { 0 }"));
        assert!(!sn_uses_stdlib(
            "// use sn_base::math::trap_add_u64\npub fn f() -> U64 ! {} { 0 }"
        ));
        assert_eq!(
            escape_toml_path(Path::new("/tmp/a\"b\\c")),
            "/tmp/a\\\"b\\\\c"
        );
        assert_eq!(
            repair_fence_lang(Arm::ShulniWithGuidePull, "abi_size_offset"),
            "c"
        );
        assert_eq!(
            repair_fence_lang(Arm::ShulniWithGuidePull, "yaml_schema_check"),
            "yaml"
        );
        assert_eq!(
            repair_fence_lang(Arm::ShulniWithGuidePull, "unit_roundtrip"),
            "sn"
        );
        let long_code = "a".repeat(REPAIR_CODE_CHARS + 100);
        let c_task = TaskSpec {
            id: "T-01".to_owned(),
            split: Split::Tuning,
            category: "data_layout".to_owned(),
            title: "layout".to_owned(),
            target_loc: 10,
            prompt_budget_tokens: 100,
            verifier: "abi_size_offset".to_owned(),
        };
        let rp = build_repair_prompt(
            Arm::ShulniWithGuidePull,
            &c_task,
            &long_code,
            false,
            "missing sizeof",
            Some(false),
            "boom",
        );
        assert!(rp.contains("```c\n"));
        assert!(rp.contains("missing sizeof"));
        assert!(rp.contains("boom"));
        assert!(rp.contains(&"a".repeat(REPAIR_CODE_CHARS)));
        assert!(!rp.contains(&"a".repeat(REPAIR_CODE_CHARS + 1)));
        Ok(())
    }

    #[test]
    fn g2_io_enforces_cap_and_rejects_symlinks() {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "sn-xtask-g2-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        assert!(fs::create_dir_all(&dir).is_ok());

        let file = dir.join("receipt.json");
        assert!(write_output_file(&file, "{\"ok\":true}\n").is_ok());
        assert!(read_regular_utf8_capped(&file, 64).is_ok());
        assert!(read_regular_utf8_capped(&file, 4).is_err());

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let link = dir.join("link.json");
            assert!(symlink(&file, &link).is_ok());
            assert!(read_regular_utf8_capped(&link, 64).is_err());
            assert!(write_output_file(&link, "nope").is_err());

            let outside = dir.join("outside");
            let existing_sub = outside.join("existing_sub");
            assert!(fs::create_dir_all(&existing_sub).is_ok());
            assert!(write_output_file(&existing_sub.join("real.json"), "{}\n").is_ok());
            let link_dir = dir.join("link_dir");
            assert!(symlink(&outside, &link_dir).is_ok());
            assert!(write_output_file(&link_dir.join("existing_sub/r.json"), "nope").is_err());
            assert!(
                write_output_file(&link_dir.join("existing_sub/new_sub/r.json"), "nope").is_err()
            );
            assert!(!existing_sub.join("new_sub").exists());
            assert!(
                read_regular_utf8_capped(&link_dir.join("existing_sub/real.json"), 64).is_err()
            );
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn parse_llama_tokenize_count_handles_valid_empty_and_malformed() -> Result<(), String> {
        assert_eq!(parse_llama_tokenize_count("{\"tokens\": [1, 22, 333]}")?, 3);
        assert_eq!(parse_llama_tokenize_count("{\"tokens\":[]}")?, 0);
        assert!(parse_llama_tokenize_count("{\"count\": 3}").is_err());
        assert!(parse_llama_tokenize_count("{\"tokens\": [1, \"x\"]}").is_err());
        assert!(parse_llama_tokenize_count("{\"tokens\": [1, 2").is_err());
        Ok(())
    }

    #[test]
    fn endpoint_parse_validates_ipv6_userinfo_ports_and_controls() -> Result<(), String> {
        let ep1 = Endpoint::parse("http://127.0.0.1:11434")?;
        assert_eq!(ep1.host, "127.0.0.1");
        assert_eq!(ep1.port, 11434);
        let ep2 = Endpoint::parse("http://[::1]:11434")?;
        assert_eq!(ep2.host, "::1");
        assert_eq!(ep2.port, 11434);
        let ep3 = Endpoint::parse("http://localhost")?;
        assert_eq!(ep3.host, "localhost");
        assert_eq!(ep3.port, 80);

        for bad in [
            "https://127.0.0.1:11434",
            "http://127.0.0.1:11434\r\nX: 1",
            "http://127.0.0.1:11434/path with space",
            "http://127.0.0.1\u{202E}:11434",
            "http://127.0.0.1@evil.example:80",
            "http://127.0.0.1:0",
            "http://127.0.0.1:+80",
            "http://:11434",
            "http://[::1",
        ] {
            assert!(Endpoint::parse(bad).is_err(), "expected error for {bad:?}");
        }
        Ok(())
    }

    #[test]
    fn http_response_parser_enforces_status_content_length_and_chunk_framing() {
        assert!(parse_http_response(b"HTTP/1.1 500 Internal Server Error\r\n\r\nerr").is_err());
        assert!(parse_http_response(b"HTTP/1.1 404 Not Found\r\n\r\n").is_err());
        assert!(parse_http_response(b"ICY 200 OK\r\n\r\n{}").is_err());
        assert!(
            parse_http_response(b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\nshort").is_err()
        );
        assert!(
            parse_http_response(
                b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nContent-Length: 3\r\n\r\nabc"
            )
            .is_err()
        );
        assert!(
            parse_http_response(
                b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2\r\nhi\r\n"
            )
            .is_err()
        );
        assert!(
            parse_http_response(
                b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2\r\nhi0\r\n\r\n"
            )
            .is_err()
        );
        assert!(
            parse_http_response(
                b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n+2\r\nhi\r\n0\r\n\r\n"
            )
            .is_err()
        );
    }

    #[test]
    fn json_extract_string_decodes_surrogate_pairs_and_rejects_lone_surrogates() {
        assert_eq!(
            json_extract_string("{\"s\":\"\\uD83D\\uDE00\"}", "s").as_deref(),
            Some("😀")
        );
        assert!(json_extract_string("{\"s\":\"\\uD83D\"}", "s").is_none());
        assert!(json_extract_string("{\"s\":\"\\uDE00\"}", "s").is_none());
    }

    #[test]
    fn parse_args_rejects_duplicates_signed_seeds_controls_and_escapes_toml_paths() {
        assert!(parse_args(&["--self-test".to_owned(), "--self-test".to_owned()]).is_err());
        assert!(parse_args(&["--seeds".to_owned(), "+3".to_owned()]).is_err());
        assert!(parse_args(&["--seeds".to_owned(), "65".to_owned()]).is_err());
        assert!(parse_args(&["--model".to_owned(), "m\u{202E}x".to_owned()]).is_err());
        assert!(parse_args(&["--out-json".to_owned(), "a\nb.json".to_owned()]).is_err());
        assert!(parse_args(&["--compare".to_owned(), "../base.json".to_owned()]).is_ok());
        for flag in [
            "--compare",
            "--candidate",
            "--grammar-gbnf",
            "--srx-sn",
            "--out-json",
        ] {
            for bad in [
                " untrimmed ",
                "-bad",
                "a/CON.json",
                "a\\NUL",
                "a/foo:ads",
                "a/bar.",
            ] {
                assert!(
                    parse_args(&[flag.to_owned(), bad.to_owned()]).is_err(),
                    "expected rejection for {flag} {bad:?}"
                );
            }
        }
        assert!(parse_args(&["--out-json".to_owned(), "../escape.json".to_owned()]).is_err());
        assert!(parse_args(&["--out-json".to_owned(), "a\\..\\b.json".to_owned()]).is_err());
        assert_eq!(
            escape_toml_path(Path::new("/tmp/a\nb\rc")),
            "/tmp/a\\nb\\rc"
        );
    }

    #[test]
    fn http_parser_blocks_smuggling_trailers_and_g2_diag_scrubs_secrets() -> Result<(), String> {
        assert_eq!(
            parse_http_response(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nhi")?,
            "hi"
        );
        assert_eq!(
            parse_http_response(
                b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2\r\nhi\r\n0\r\n\r\n"
            )?,
            "hi"
        );
        for bad in [
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nContent-Length: 2\r\n\r\n2\r\nhi\r\n0\r\n\r\n".as_slice(),
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: gzip\r\n\r\nhi".as_slice(),
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n\r\n".as_slice(),
            b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nhiX".as_slice(),
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2\r\nhi\r\n0\r\n".as_slice(),
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2\r\nhi\r\n0\r\n\r\nextra".as_slice(),
        ] {
            assert!(
                parse_http_response(bad).is_err(),
                "expected rejection for {:?}",
                String::from_utf8_lossy(bad)
            );
        }

        let dirty = concat!(
            "\x1b[31merr\u{009B}2J\x1b]0;title\x07\u{202E}\u{FE0F} ",
            "SRX-PQC-\rSK1:g2_cr ",
            "Bea\x1b[32mrer g2_jwt ",
            "SRX-SECRET:g2_sec",
        );
        let clean = sanitize_g2_diag(dirty);
        for forbidden in [
            "\x1b", "\u{009B}", "title", "\u{202E}", "\u{FE0F}", "\r", "g2_cr", "g2_jwt", "g2_sec",
        ] {
            assert!(
                !clean.contains(forbidden),
                "unexpected {forbidden:?} in {clean:?}"
            );
        }
        assert_eq!(clean.matches("[REDACTED:K-INV-12]").count(), 3);

        let huge = "é".repeat(MAX_G2_DIAG_BYTES);
        let trunc = sanitize_g2_diag(&huge);
        assert!(trunc.ends_with(" ... [truncated]"), "{trunc:?}");
        Ok(())
    }

    #[test]
    fn cli_and_endpoint_errors_scrub_secrets_and_reject_leading_zeros() {
        let dirty = "--bogus=\x1b[31m\u{202E}SRX-SECRET:g2_cli_canary";
        let err = parse_args(&[dirty.to_owned()]).err().unwrap_or_default();
        assert!(err.contains("[REDACTED:K-INV-12]"), "unexpected: {err}");
        assert!(!err.contains("g2_cli_canary"), "leaked secret: {err}");
        assert!(!err.contains('\x1b') && !err.contains('\u{202E}'));

        let seeds_err = parse_args(&["--seeds".to_owned(), "01".to_owned()])
            .err()
            .unwrap_or_default();
        assert!(
            seeds_err.contains("leading zeros"),
            "unexpected: {seeds_err}"
        );

        let ep_err = Endpoint::parse("http://127.0.0.1:080")
            .err()
            .unwrap_or_default();
        assert!(ep_err.contains("leading zeros"), "unexpected: {ep_err}");

        let ep_dirty = Endpoint::parse("ftp://\x1b[31m\u{202E}SRX-SECRET:g2_ep_canary")
            .err()
            .unwrap_or_default();
        assert!(
            ep_dirty.contains("[REDACTED:K-INV-12]"),
            "unexpected: {ep_dirty}"
        );
        assert!(
            !ep_dirty.contains("g2_ep_canary"),
            "leaked secret: {ep_dirty}"
        );
        assert!(!ep_dirty.contains('\x1b') && !ep_dirty.contains('\u{202E}'));
    }

    #[cfg(unix)]
    #[test]
    fn resolve_srx_sn_bin_rejects_symlink_binary_and_symlink_target() -> Result<(), String> {
        use std::os::unix::fs::symlink;
        let dir = make_temp_dir("g2-resolve-sym")?;
        let real_dir = dir.join("real");
        assert!(fs::create_dir_all(&real_dir).is_ok());
        let exe = format!("srx-sn{}", std::env::consts::EXE_SUFFIX);
        let real_bin = real_dir.join(&exe);
        assert!(fs::write(&real_bin, b"stub").is_ok());

        let sym_bin = dir.join("sym_srx_sn");
        assert!(symlink(&real_bin, &sym_bin).is_ok());
        assert!(resolve_srx_sn_bin(&dir, Some(&sym_bin)).is_err());

        let sym_target = dir.join("target");
        assert!(symlink(&real_dir, &sym_target).is_ok());
        assert!(resolve_srx_sn_bin(&dir, None).is_err());

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }
}
