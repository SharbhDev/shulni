//! Stateless, zero-dependency host C11 differential equivalence runner (`cargo xtask sn-diff`).

use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::fmt::Write as _;
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const MAX_DIFF_SOURCE_BYTES: u64 = 16 * 1024 * 1024;
const MAX_DIFF_OUTPUT_BYTES: u64 = 4 * 1024 * 1024;
const MAX_DIFF_SAMPLES: usize = 1_000_000;
const MAX_DIFF_TIMEOUT_MS: u64 = 600_000;

fn read_regular_utf8_capped(path: &Path, max_bytes: u64) -> Result<String, String> {
    crate::read_regular_utf8_capped(path, max_bytes)
}

const DEFAULT_SEED: u64 = 0x5EED_5401;
const DEFAULT_SAMPLES: usize = 10_000;
const DEFAULT_TIMEOUT_MS: u64 = 10_000;
const MAX_ARRAY_LEN: usize = 64;
const MAX_CEX_LEN: usize = 200;
const MAX_BOUNDARY_VECTORS: usize = 256;

struct TempDirGuard {
    path: PathBuf,
}

impl TempDirGuard {
    fn create() -> Result<Self, String> {
        static DIFF_TMP_SEQ: AtomicU64 = AtomicU64::new(0);
        let base = env::temp_dir();
        let pid = std::process::id();
        for _ in 0..64 {
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or(Duration::ZERO)
                .as_nanos();
            let seq = DIFF_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
            let path = base.join(format!("shulni-sn-diff-{pid}-{nanos}-{seq}"));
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
                        "Failed creating temp dir '{}': {e}",
                        path.display()
                    ));
                }
            }
        }
        Err("Failed creating unique temp dir for sn-diff.".to_owned())
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

#[derive(Clone, Debug)]
struct DiffArgs {
    baseline: PathBuf,
    candidate: PathBuf,
    target_fn: String,
    seed: u64,
    samples: usize,
    timeout_ms: u64,
    srx_sn_bin: Option<PathBuf>,
    require_sanitizers: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum DiffTy {
    Unit,
    Bool,
    U8,
    U16,
    U32,
    U64,
    I8,
    I16,
    I32,
    I64,
    Option(Box<DiffTy>),
    Result(Box<DiffTy>, Box<DiffTy>),
    Array(Box<DiffTy>, usize),
    UnitEnum(String),
    TaggedEnum(String),
    Struct(String),
}

impl DiffTy {
    fn mangle(&self) -> String {
        match self {
            Self::Unit => "unit".to_owned(),
            Self::Bool => "bool".to_owned(),
            Self::U8 => "u8".to_owned(),
            Self::U16 => "u16".to_owned(),
            Self::U32 => "u32".to_owned(),
            Self::U64 => "u64".to_owned(),
            Self::I8 => "i8".to_owned(),
            Self::I16 => "i16".to_owned(),
            Self::I32 => "i32".to_owned(),
            Self::I64 => "i64".to_owned(),
            Self::Option(inner) => format!("opt_{}", inner.mangle()),
            Self::Result(ok, err) => format!("res_{}_{}", ok.mangle(), err.mangle()),
            Self::Array(inner, len) => format!("arr_{}_{len}", inner.mangle()),
            Self::UnitEnum(name) | Self::TaggedEnum(name) | Self::Struct(name) => name.clone(),
        }
    }

    fn c_type(&self) -> String {
        match self {
            Self::Unit => "void".to_owned(),
            Self::Bool | Self::U8 => "uint8_t".to_owned(),
            Self::U16 => "uint16_t".to_owned(),
            Self::U32 => "uint32_t".to_owned(),
            Self::U64 | Self::UnitEnum(_) => "uint64_t".to_owned(),
            Self::I8 => "int8_t".to_owned(),
            Self::I16 => "int16_t".to_owned(),
            Self::I32 => "int32_t".to_owned(),
            Self::I64 => "int64_t".to_owned(),
            Self::Option(inner) => format!("srx_opt_{}_t", inner.mangle()),
            Self::Result(ok, err) => format!("srx_res_{}_{}_t", ok.mangle(), err.mangle()),
            Self::Array(inner, len) => format!("srx_arr_{}_{len}_t", inner.mangle()),
            Self::TaggedEnum(name) | Self::Struct(name) => format!("srx_{name}_t"),
        }
    }

    fn is_scalar(&self) -> bool {
        matches!(
            self,
            Self::Bool
                | Self::U8
                | Self::U16
                | Self::U32
                | Self::U64
                | Self::I8
                | Self::I16
                | Self::I32
                | Self::I64
                | Self::UnitEnum(_)
        )
    }
}

#[derive(Clone, Debug)]
struct StructDef {
    is_pub: bool,
    fields: Vec<(String, String)>,
}

#[derive(Clone, Debug)]
struct EnumDef {
    is_pub: bool,
    variants: Vec<(String, Option<String>)>,
    has_payloads: bool,
}

fn c_struct_field(def: &StructDef, fname: &str) -> String {
    if def.is_pub {
        fname.to_owned()
    } else {
        format!("sn_f_{fname}")
    }
}

fn c_enum_variant_field(def: &EnumDef, vname: &str) -> String {
    if def.is_pub {
        vname.to_owned()
    } else {
        format!("sn_f_{vname}")
    }
}

#[derive(Clone, Debug)]
struct FnHeader {
    handle: String,
    name: String,
    is_pub: bool,
    is_crypto_leaf: bool,
    has_type_params: bool,
    params: Vec<(String, String)>,
    ret_ty_raw: String,
    effects: Vec<String>,
    requires: Vec<String>,
    requires_else: Vec<String>,
}

#[derive(Clone, Debug)]
struct ParsedFile {
    structs: BTreeMap<String, StructDef>,
    enums: BTreeMap<String, EnumDef>,
    consts: BTreeMap<String, u64>,
    functions: Vec<FnHeader>,
}

#[derive(Clone, Debug)]
struct Verdict {
    handle: String,
    fn_name: String,
    status: &'static str,
    valid_samples: usize,
    total_samples: usize,
    verify_ms: u64,
    target_triple: String,
    compiler: String,
    cex: String,
}

fn host_target_triple() -> String {
    format!("{}-{}", env::consts::ARCH, env::consts::OS)
}

fn asan_options_value(
    use_san: bool,
    is_msvc: bool,
    existing: Option<&str>,
) -> Option<&'static str> {
    if use_san && !is_msvc && existing.is_none() {
        Some("detect_leaks=0")
    } else {
        None
    }
}

fn format_t1_shulni_reproducer(verdict: &Verdict, args: &DiffArgs) -> String {
    let safe_cex = scrub_k_inv_12(&verdict.cex, MAX_CEX_LEN);
    format!(
        "[T1:SHULNI] Differential check failed\n  fn: {}\n  verdict: {}\n  target: {}\n  compiler: {}\n  detail: {}\n  repro: cargo run --manifest-path crates/sn-xtask/Cargo.toml -- sn-diff --baseline {} --candidate {} --fn {} --seed {} --timeout-ms {}",
        verdict.fn_name,
        verdict.status,
        verdict.target_triple,
        verdict.compiler,
        safe_cex,
        args.baseline.display(),
        args.candidate.display(),
        verdict.fn_name,
        args.seed,
        args.timeout_ms,
    )
}

impl Verdict {
    fn to_jsonl(&self) -> String {
        let safe_cex = scrub_k_inv_12(&self.cex, MAX_CEX_LEN);
        format!(
            "{{\"h\":\"{}\",\"fn\":\"{}\",\"verdict\":\"{}\",\"valid_samples\":{},\"total_samples\":{},\"verify_ms\":{},\"target\":\"{}\",\"compiler\":\"{}\",\"cex\":\"{}\"}}",
            crate::json_escape(&self.handle),
            crate::json_escape(&self.fn_name),
            self.status,
            self.valid_samples,
            self.total_samples,
            self.verify_ms,
            crate::json_escape(&self.target_triple),
            crate::json_escape(&self.compiler),
            crate::json_escape(&safe_cex),
        )
    }
}

/// Runs `cargo xtask sn-diff`.
pub fn run(repo_root: &Path, args: &[String]) -> Result<(), String> {
    let parsed = parse_args(args)?;
    let start = Instant::now();
    let verdict = execute_diff(repo_root, &parsed, start);
    println!("{}", verdict.to_jsonl());
    if verdict.status == "equiv_sampled" {
        Ok(())
    } else {
        eprintln!("{}", format_t1_shulni_reproducer(&verdict, &parsed));
        Err(format!(
            "[T1:SHULNI] sn-diff verdict '{}' for '{}' ({})",
            verdict.status,
            verdict.fn_name,
            scrub_k_inv_12(&verdict.cex, MAX_CEX_LEN)
        ))
    }
}

fn next_arg_value(args: &[String], i: &mut usize, flag: &str) -> Result<String, String> {
    *i += 1;
    let raw = args
        .get(*i)
        .ok_or_else(|| format!("Missing value for {flag}."))?;
    if raw.is_empty() || raw.chars().any(crate::is_control_or_invisible) {
        return Err(format!(
            "Invalid value for {flag}: empty or contains forbidden control/invisible characters."
        ));
    }
    Ok(raw.clone())
}

fn sanitize_diff_err_token(raw: &str) -> String {
    crate::scrub_terminal_text(raw, 64, false)
}

fn parse_strict_u64(raw: &str, flag: &str) -> Result<u64, String> {
    if raw.is_empty() || !raw.bytes().all(|b| b.is_ascii_digit()) {
        let safe = sanitize_diff_err_token(raw);
        return Err(format!(
            "Invalid {flag} '{safe}': expected unsigned ASCII digits."
        ));
    }
    raw.parse::<u64>().map_err(|e| {
        let safe = sanitize_diff_err_token(raw);
        format!("Invalid {flag} '{safe}': {e}")
    })
}

fn parse_strict_usize(raw: &str, flag: &str) -> Result<usize, String> {
    if raw.is_empty() || !raw.bytes().all(|b| b.is_ascii_digit()) {
        let safe = sanitize_diff_err_token(raw);
        return Err(format!(
            "Invalid {flag} '{safe}': expected unsigned ASCII digits."
        ));
    }
    raw.parse::<usize>().map_err(|e| {
        let safe = sanitize_diff_err_token(raw);
        format!("Invalid {flag} '{safe}': {e}")
    })
}

fn is_valid_target_fn(raw: &str) -> bool {
    if let Some(id) = raw.strip_prefix("@fn:") {
        return (1..=16).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_digit());
    }
    let bytes = raw.as_bytes();
    (1..=128).contains(&bytes.len())
        && (bytes[0].is_ascii_alphabetic() || bytes[0] == b'_')
        && bytes[1..]
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || *b == b'_')
}

fn parse_args(args: &[String]) -> Result<DiffArgs, String> {
    let mut baseline: Option<PathBuf> = None;
    let mut candidate: Option<PathBuf> = None;
    let mut target_fn: Option<String> = None;
    let mut seed = DEFAULT_SEED;
    let mut samples = DEFAULT_SAMPLES;
    let mut timeout_ms = DEFAULT_TIMEOUT_MS;
    let mut srx_sn_bin: Option<PathBuf> = None;
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    let mut i = 0usize;
    while i < args.len() {
        let flag = args[i].as_str();
        match flag {
            "--baseline" => {
                if !seen.insert(flag) {
                    return Err("Duplicate sn-diff argument '--baseline'.".to_owned());
                }
                let val = next_arg_value(args, &mut i, "--baseline")?;
                crate::bench::validate_bench_input_path("--baseline", &val)?;
                baseline = Some(PathBuf::from(val));
            }
            "--candidate" => {
                if !seen.insert(flag) {
                    return Err("Duplicate sn-diff argument '--candidate'.".to_owned());
                }
                let val = next_arg_value(args, &mut i, "--candidate")?;
                crate::bench::validate_bench_input_path("--candidate", &val)?;
                candidate = Some(PathBuf::from(val));
            }
            "--fn" => {
                if !seen.insert(flag) {
                    return Err("Duplicate sn-diff argument '--fn'.".to_owned());
                }
                let val = next_arg_value(args, &mut i, "--fn")?;
                if !is_valid_target_fn(&val) {
                    return Err(format!(
                        "Invalid --fn target '{}'.",
                        sanitize_diff_err_token(&val)
                    ));
                }
                target_fn = Some(val);
            }
            "--seed" => {
                if !seen.insert(flag) {
                    return Err("Duplicate sn-diff argument '--seed'.".to_owned());
                }
                let raw = next_arg_value(args, &mut i, "--seed")?;
                seed = parse_strict_u64(&raw, "--seed")?;
            }
            "--samples" => {
                if !seen.insert(flag) {
                    return Err("Duplicate sn-diff argument '--samples'.".to_owned());
                }
                let raw = next_arg_value(args, &mut i, "--samples")?;
                samples = parse_strict_usize(&raw, "--samples")?;
                if !(1..=MAX_DIFF_SAMPLES).contains(&samples) {
                    return Err(format!("--samples must be in 1..={MAX_DIFF_SAMPLES}."));
                }
            }
            "--timeout-ms" => {
                if !seen.insert(flag) {
                    return Err("Duplicate sn-diff argument '--timeout-ms'.".to_owned());
                }
                let raw = next_arg_value(args, &mut i, "--timeout-ms")?;
                timeout_ms = parse_strict_u64(&raw, "--timeout-ms")?;
                if !(1..=MAX_DIFF_TIMEOUT_MS).contains(&timeout_ms) {
                    return Err(format!(
                        "--timeout-ms must be in 1..={MAX_DIFF_TIMEOUT_MS}."
                    ));
                }
            }
            "--srx-sn" => {
                if !seen.insert(flag) {
                    return Err("Duplicate sn-diff argument '--srx-sn'.".to_owned());
                }
                let val = next_arg_value(args, &mut i, "--srx-sn")?;
                crate::bench::validate_bench_input_path("--srx-sn", &val)?;
                srx_sn_bin = Some(PathBuf::from(val));
            }
            "--json" | "--require-sanitizers" => {
                if !seen.insert(flag) {
                    return Err(format!("Duplicate sn-diff argument '{flag}'."));
                }
            }
            other => {
                return Err(format!(
                    "Unknown sn-diff argument '{}'.",
                    sanitize_diff_err_token(other)
                ));
            }
        }
        i += 1;
    }
    Ok(DiffArgs {
        baseline: baseline.ok_or_else(|| "sn-diff requires --baseline <path>.".to_owned())?,
        candidate: candidate.ok_or_else(|| "sn-diff requires --candidate <path>.".to_owned())?,
        target_fn: target_fn.ok_or_else(|| "sn-diff requires --fn <@fn:k|name>.".to_owned())?,
        seed,
        samples,
        timeout_ms,
        srx_sn_bin,
        require_sanitizers: seen.contains("--require-sanitizers"),
    })
}

fn elapsed_ms(start: Instant) -> u64 {
    u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX)
}

fn detect_diff_tc() -> crate::cc_driver::CcToolchain {
    crate::cc_driver::CcToolchain::detect()
        .ok()
        .flatten()
        .unwrap_or_else(|| crate::cc_driver::CcToolchain {
            bin: if cfg!(windows) {
                "cl.exe".to_owned()
            } else {
                "cc".to_owned()
            },
            driver: if cfg!(windows) {
                crate::cc_driver::CcDriver::MsvcCl
            } else {
                crate::cc_driver::CcDriver::GnuClang
            },
            c_std: crate::cc_driver::CStd::C11,
        })
}

fn make_verdict(
    handle: &str,
    fn_name: &str,
    status: &'static str,
    valid_samples: usize,
    total_samples: usize,
    start: Instant,
    cex: impl Into<String>,
) -> Verdict {
    Verdict {
        handle: handle.to_owned(),
        fn_name: fn_name.to_owned(),
        status,
        valid_samples,
        total_samples,
        verify_ms: elapsed_ms(start),
        target_triple: host_target_triple(),
        compiler: detect_diff_tc().tag(),
        cex: cex.into(),
    }
}

fn execute_diff(repo_root: &Path, args: &DiffArgs, start: Instant) -> Verdict {
    let base_src = match read_regular_utf8_capped(&args.baseline, MAX_DIFF_SOURCE_BYTES) {
        Ok(s) => s,
        Err(e) => {
            return make_verdict(
                &args.target_fn,
                "",
                "inconclusive",
                0,
                0,
                start,
                format!("baseline read failed: {e}"),
            );
        }
    };
    let cand_src = match read_regular_utf8_capped(&args.candidate, MAX_DIFF_SOURCE_BYTES) {
        Ok(s) => s,
        Err(e) => {
            return make_verdict(
                &args.target_fn,
                "",
                "inconclusive",
                0,
                0,
                start,
                format!("candidate read failed: {e}"),
            );
        }
    };

    let base_parsed = parse_sn_file(&base_src);
    let cand_parsed = parse_sn_file(&cand_src);
    let Some(base_fn) = base_parsed
        .functions
        .iter()
        .find(|f| f.handle == args.target_fn || f.name == args.target_fn)
    else {
        return make_verdict(
            &args.target_fn,
            &args.target_fn,
            "unsupported",
            0,
            0,
            start,
            "target function not found in baseline",
        );
    };

    let handle = base_fn.handle.clone();
    let fn_name = base_fn.name.clone();

    if !base_fn.is_pub {
        return make_verdict(
            &handle,
            &fn_name,
            "unsupported",
            0,
            0,
            start,
            "private function",
        );
    }
    if base_fn.is_crypto_leaf {
        return make_verdict(
            &handle,
            &fn_name,
            "unsupported",
            0,
            0,
            start,
            "@crypto_leaf function",
        );
    }
    if base_fn.has_type_params {
        return make_verdict(
            &handle,
            &fn_name,
            "unsupported",
            0,
            0,
            start,
            "generic function",
        );
    }
    if !base_fn.effects.is_empty() {
        return make_verdict(
            &handle,
            &fn_name,
            "unsupported",
            0,
            0,
            start,
            format!("effectful function !{{{}}}", base_fn.effects.join(",")),
        );
    }

    let mut visited = BTreeSet::new();
    let mut param_tys: Vec<(String, DiffTy)> = Vec::with_capacity(base_fn.params.len());
    for (pname, pty_raw) in &base_fn.params {
        match resolve_diff_ty(
            pty_raw,
            &base_parsed.structs,
            &base_parsed.enums,
            &mut visited,
        ) {
            Ok(DiffTy::Unit) => {
                return make_verdict(
                    &handle,
                    &fn_name,
                    "unsupported",
                    0,
                    0,
                    start,
                    "direct Unit parameter is unsupported",
                );
            }
            Ok(ty) => param_tys.push((pname.clone(), ty)),
            Err(reason) => {
                return make_verdict(&handle, &fn_name, "unsupported", 0, 0, start, reason);
            }
        }
    }
    let ret_ty = match resolve_diff_ty(
        &base_fn.ret_ty_raw,
        &base_parsed.structs,
        &base_parsed.enums,
        &mut visited,
    ) {
        Ok(DiffTy::Unit) => {
            return make_verdict(
                &handle,
                &fn_name,
                "unsupported",
                0,
                0,
                start,
                "direct Unit return type is unsupported",
            );
        }
        Ok(ty) => ty,
        Err(reason) => {
            return make_verdict(&handle, &fn_name, "unsupported", 0, 0, start, reason);
        }
    };

    let srx_sn = match resolve_srx_sn_bin(repo_root, args.srx_sn_bin.as_deref()) {
        Ok(p) => p,
        Err(e) => {
            return make_verdict(&handle, &fn_name, "inconclusive", 0, 0, start, e);
        }
    };

    // Check baseline and candidate via srx-sn check.
    if let Err(e) = run_srx_check(&srx_sn, &args.baseline) {
        return make_verdict(
            &handle,
            &fn_name,
            "inconclusive",
            0,
            0,
            start,
            format!("baseline check failed: {e}"),
        );
    }
    if let Err(e) = run_srx_check(&srx_sn, &args.candidate) {
        return make_verdict(
            &handle,
            &fn_name,
            "refuted",
            0,
            0,
            start,
            format!("candidate check failed: {e}"),
        );
    }

    let Some(cand_fn) = cand_parsed
        .functions
        .iter()
        .find(|f| f.name == fn_name && f.is_pub)
    else {
        return make_verdict(
            &handle,
            &fn_name,
            "refuted",
            0,
            0,
            start,
            "candidate missing matching pub function",
        );
    };
    if cand_fn.params != base_fn.params
        || cand_fn.ret_ty_raw != base_fn.ret_ty_raw
        || cand_fn.effects != base_fn.effects
    {
        return make_verdict(
            &handle,
            &fn_name,
            "refuted",
            0,
            0,
            start,
            "candidate signature or effect row differs from baseline",
        );
    }

    let tmp = match TempDirGuard::create() {
        Ok(t) => t,
        Err(e) => return make_verdict(&handle, &fn_name, "inconclusive", 0, 0, start, e),
    };

    let v0_out = tmp.path.join("v0_out");
    let v0_abi = tmp.path.join("v0_abi");
    let v1_out = tmp.path.join("v1_out");
    let v1_abi = tmp.path.join("v1_abi");

    if let Err(e) = run_emit_c11(&srx_sn, &args.baseline, &v0_out, &v0_abi) {
        return make_verdict(
            &handle,
            &fn_name,
            "inconclusive",
            0,
            0,
            start,
            format!("baseline emit failed: {e}"),
        );
    }
    if let Err(e) = run_emit_c11(&srx_sn, &args.candidate, &v1_out, &v1_abi) {
        return make_verdict(
            &handle,
            &fn_name,
            "inconclusive",
            0,
            0,
            start,
            format!("candidate emit failed: {e}"),
        );
    }

    let base_stem = args
        .baseline
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("baseline");
    let cand_stem = args
        .candidate
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("candidate");
    let v0_c = v0_out.join(format!("{base_stem}.c"));
    let v1_c = v1_out.join(format!("{cand_stem}.c"));
    let v0_h = format!("{base_stem}.h");

    let driver_src = match generate_driver_c(
        &v0_h,
        &fn_name,
        &param_tys,
        &ret_ty,
        &base_parsed.structs,
        &base_parsed.enums,
        &base_parsed.consts,
        &base_fn.requires,
        &base_fn.requires_else,
        args.seed,
        args.samples,
    ) {
        Ok(s) => s,
        Err(reason) => {
            return make_verdict(&handle, &fn_name, "unsupported", 0, 0, start, reason);
        }
    };
    let driver_c = tmp.path.join("driver.c");
    if let Err(e) = crate::write_atomic_nofollow(&driver_c, driver_src.as_bytes()) {
        return make_verdict(
            &handle,
            &fn_name,
            "inconclusive",
            0,
            0,
            start,
            format!("failed writing driver.c: {e}"),
        );
    }

    let tc = detect_diff_tc();
    let v0_obj = tmp.path.join(format!("v0.{}", tc.obj_ext()));
    let v1_obj = tmp.path.join(format!("v1.{}", tc.obj_ext()));
    let drv_obj = tmp.path.join(format!("drv.{}", tc.obj_ext()));
    let bin_path = tmp
        .path
        .join(format!("diff_bin{}", std::env::consts::EXE_SUFFIX));

    let v0_defs: Vec<String> = base_parsed
        .functions
        .iter()
        .map(|f| format!("sn_{}=v0_sn_{}", f.name, f.name))
        .collect();
    let v1_defs: Vec<String> = cand_parsed
        .functions
        .iter()
        .map(|f| format!("sn_{}=v1_sn_{}", f.name, f.name))
        .collect();

    let use_san = probe_sanitizers(&tc, &tmp.path);
    if args.require_sanitizers && !use_san {
        return make_verdict(
            &handle,
            &fn_name,
            "inconclusive",
            0,
            0,
            start,
            "ASan+UBSan compiler support is required.".to_owned(),
        );
    }
    if let Err(e) = compile_diff_obj(&tc, &v0_abi, &v0_c, &v0_obj, &v0_defs, use_san) {
        return make_verdict(
            &handle,
            &fn_name,
            "inconclusive",
            0,
            0,
            start,
            format!("v0 compile failed: {e}"),
        );
    }
    if let Err(e) = compile_diff_obj(&tc, &v1_abi, &v1_c, &v1_obj, &v1_defs, use_san) {
        return make_verdict(
            &handle,
            &fn_name,
            "inconclusive",
            0,
            0,
            start,
            format!("v1 compile failed: {e}"),
        );
    }
    if let Err(e) = compile_diff_obj(&tc, &v0_abi, &driver_c, &drv_obj, &[], use_san) {
        return make_verdict(
            &handle,
            &fn_name,
            "inconclusive",
            0,
            0,
            start,
            format!("driver compile failed: {e}"),
        );
    }
    if let Err(e) = link_diff_bin(&tc, &[&v0_obj, &v1_obj, &drv_obj], &bin_path, use_san) {
        return make_verdict(
            &handle,
            &fn_name,
            "inconclusive",
            0,
            0,
            start,
            format!("link failed: {e}"),
        );
    }

    match run_with_timeout(
        &bin_path,
        &[],
        &tmp.path,
        args.timeout_ms,
        use_san,
        tc.is_msvc_like(),
    ) {
        RunOutcome::TimedOut => make_verdict(
            &handle,
            &fn_name,
            "inconclusive",
            0,
            0,
            start,
            format!("timeout after {} ms", args.timeout_ms),
        ),
        RunOutcome::Finished {
            code,
            stdout,
            stderr,
        } => {
            if code == Some(0) {
                let (valid, total) = parse_done_counts(&stdout);
                let min_valid = args.samples.min(100);
                if valid < min_valid {
                    make_verdict(
                        &handle,
                        &fn_name,
                        "inconclusive",
                        valid,
                        total,
                        start,
                        format!("only {valid} valid samples (need >= {min_valid})"),
                    )
                } else {
                    make_verdict(&handle, &fn_name, "equiv_sampled", valid, total, start, "")
                }
            } else if code == Some(10) {
                let line = stdout
                    .lines()
                    .find(|l| l.starts_with("REFUTED "))
                    .map(|l| l.trim_start_matches("REFUTED ").trim().to_owned())
                    .unwrap_or_else(|| "output mismatch".to_owned());
                make_verdict(&handle, &fn_name, "refuted", 0, 1, start, line)
            } else {
                // Re-run once with --trace to capture the concrete failing input.
                let trace_timeout = args.timeout_ms.min(2_000);
                let last_input = match run_with_timeout(
                    &bin_path,
                    &["--trace"],
                    &tmp.path,
                    trace_timeout,
                    use_san,
                    tc.is_msvc_like(),
                ) {
                    RunOutcome::Finished { stdout: tr_out, .. } => tr_out
                        .lines()
                        .rev()
                        .find(|l| l.starts_with("TRY "))
                        .map(|l| l.trim_start_matches("TRY ").trim().to_owned()),
                    RunOutcome::TimedOut => None,
                };
                let cause = if stderr.contains("runtime error:") {
                    "ubsan"
                } else if stderr.contains("AddressSanitizer") {
                    "asan"
                } else {
                    "trap"
                };
                let cex = match last_input {
                    Some(inp) => format!("{inp} trap={cause}"),
                    None => format!("trap={cause}"),
                };
                make_verdict(&handle, &fn_name, "refuted", 0, 1, start, cex)
            }
        }
    }
}

fn parse_done_counts(stdout: &str) -> (usize, usize) {
    for line in stdout.lines() {
        if let Some(rest) = line.strip_prefix("DONE ") {
            let mut valid = 0usize;
            let mut total = 0usize;
            for tok in rest.split_whitespace() {
                if let Some(v) = tok.strip_prefix("valid=") {
                    valid = v.parse::<usize>().unwrap_or(0);
                } else if let Some(t) = tok.strip_prefix("total=") {
                    total = t.parse::<usize>().unwrap_or(0);
                }
            }
            return (valid, total);
        }
    }
    (0, 0)
}

const MAX_DIFF_PATH_BYTES: usize = 4_096;

fn is_regular_non_symlink(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .is_ok_and(|m| !crate::is_symlink_or_reparse(&m) && m.file_type().is_file())
}

fn validate_srx_sn_bin(raw: &std::ffi::OsStr, label: &str) -> Result<PathBuf, String> {
    if raw.is_empty() {
        return Err(format!("{label} must not be empty."));
    }
    let Some(s) = raw.to_str() else {
        return Err(format!("{label} must be valid UTF-8."));
    };
    crate::bench::validate_bench_input_path(label, s)?;
    if s.len() > MAX_DIFF_PATH_BYTES {
        return Err(format!(
            "{label} is whitespace-only, oversized, or contains control/invisible characters."
        ));
    }
    let p = PathBuf::from(s);
    if let Some(parent) = p.parent().filter(|d| !d.as_os_str().is_empty()) {
        crate::reject_symlink_ancestors(parent)?;
    }
    if !is_regular_non_symlink(&p) {
        return Err(format!(
            "{label} path '{}' is not a regular non-symlink file.",
            sanitize_diff_err_token(&p.display().to_string())
        ));
    }
    Ok(p)
}

fn resolve_srx_sn_bin(repo_root: &Path, explicit: Option<&Path>) -> Result<PathBuf, String> {
    if let Some(p) = explicit {
        return validate_srx_sn_bin(p.as_os_str(), "srx-sn binary");
    }
    crate::verify::resolve_srx_sn_for_probe(repo_root)
}

fn run_srx_check(bin: &Path, file: &Path) -> Result<(), String> {
    let out = Command::new(bin)
        .arg("check")
        .arg(file)
        .output()
        .map_err(|e| format!("failed spawning srx-sn check: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        let clean = scrub_k_inv_12(&String::from_utf8_lossy(&out.stderr), 240);
        Err(if clean.is_empty() {
            "check error".to_owned()
        } else {
            clean
        })
    }
}

fn run_emit_c11(bin: &Path, file: &Path, out_dir: &Path, abi_dir: &Path) -> Result<(), String> {
    let out = Command::new(bin)
        // Every language trap calls `sn_platform_trap`, which the driver defines.
        .args([
            "emit-c11",
            "--contracts=trap",
            "--trap-sink=platform",
            "--out-dir",
        ])
        .arg(out_dir)
        .arg("--abi-dir")
        .arg(abi_dir)
        .arg(file)
        .output()
        .map_err(|e| format!("failed spawning srx-sn emit-c11: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        let clean = scrub_k_inv_12(&String::from_utf8_lossy(&out.stderr), 240);
        Err(if clean.is_empty() {
            "emit error".to_owned()
        } else {
            clean
        })
    }
}

// ---------------------------------------------------------------------------
// Host C11 compiler detection and wall-clock-bounded execution
// ---------------------------------------------------------------------------

fn probe_sanitizers(tc: &crate::cc_driver::CcToolchain, work_dir: &Path) -> bool {
    if tc.driver == crate::cc_driver::CcDriver::MsvcCl {
        return false;
    }
    let probe_c = work_dir.join("_san_probe.c");
    let probe_bin = work_dir.join(format!("_san_probe{}", std::env::consts::EXE_SUFFIX));
    if crate::write_atomic_nofollow(&probe_c, b"int main(void) { return 0; }\n").is_err() {
        return false;
    }
    let opts = crate::cc_driver::CompileOpts {
        san: crate::cc_driver::SanMode::AsanUbsan,
        ..crate::cc_driver::CompileOpts::default()
    };
    let ok = tc
        .build_command(&[], &[&probe_c], &probe_bin, &opts)
        .and_then(|mut c| c.output().map_err(|e| e.to_string()))
        .is_ok_and(|o| o.status.success());
    let _ = fs::remove_file(&probe_c);
    let _ = fs::remove_file(&probe_bin);
    ok
}

fn compile_diff_obj(
    tc: &crate::cc_driver::CcToolchain,
    include_dir: &Path,
    src: &Path,
    obj: &Path,
    defines: &[String],
    use_san: bool,
) -> Result<(), String> {
    let def_refs: Vec<&str> = defines.iter().map(String::as_str).collect();
    let opts = crate::cc_driver::CompileOpts {
        compile_only: true,
        san: if use_san {
            crate::cc_driver::SanMode::AsanUbsan
        } else {
            crate::cc_driver::SanMode::None
        },
        defines: &def_refs,
        ..crate::cc_driver::CompileOpts::default()
    };
    let out = tc
        .build_command(&[include_dir], &[src], obj, &opts)?
        .output()
        .map_err(|e| format!("failed spawning {}: {e}", tc.bin))?;
    if out.status.success() {
        Ok(())
    } else {
        let err = String::from_utf8_lossy(&out.stderr);
        let clean = scrub_k_inv_12(err.lines().next().unwrap_or("compile error"), 240);
        Err(if clean.is_empty() {
            "compile error".to_owned()
        } else {
            clean
        })
    }
}

fn link_diff_bin(
    tc: &crate::cc_driver::CcToolchain,
    objs: &[&Path],
    out_bin: &Path,
    use_san: bool,
) -> Result<(), String> {
    let mut cmd = Command::new(&tc.bin);
    if tc.is_msvc_like() {
        cmd.args(["/nologo"]);
        for obj in objs {
            cmd.arg(obj);
        }
        cmd.arg(format!("/Fe:{}", out_bin.display()));
    } else {
        if use_san {
            cmd.arg("-fsanitize=undefined,address");
        }
        for obj in objs {
            cmd.arg(obj);
        }
        cmd.arg("-o").arg(out_bin);
    }
    let out = cmd
        .output()
        .map_err(|e| format!("failed linking {}: {e}", tc.bin))?;
    if out.status.success() {
        Ok(())
    } else {
        let err = String::from_utf8_lossy(&out.stderr);
        let clean = scrub_k_inv_12(err.lines().next().unwrap_or("link error"), 240);
        Err(if clean.is_empty() {
            "link error".to_owned()
        } else {
            clean
        })
    }
}

enum RunOutcome {
    Finished {
        code: Option<i32>,
        stdout: String,
        stderr: String,
    },
    TimedOut,
}

fn create_private_output_file(path: &Path) -> std::io::Result<File> {
    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600)
            .custom_flags(crate::unix_o_nofollow() | crate::unix_o_nonblock());
    }
    opts.open(path)
}

fn run_with_timeout(
    bin: &Path,
    args: &[&str],
    work_dir: &Path,
    timeout_ms: u64,
    use_san: bool,
    is_msvc: bool,
) -> RunOutcome {
    static RUN_SEQ: AtomicU64 = AtomicU64::new(0);
    let seq = RUN_SEQ.fetch_add(1, Ordering::Relaxed);
    let out_path = work_dir.join(format!("run.{seq}.out"));
    let err_path = work_dir.join(format!("run.{seq}.err"));
    let Ok(out_file) = create_private_output_file(&out_path) else {
        return RunOutcome::Finished {
            code: None,
            stdout: String::new(),
            stderr: format!("failed creating run.{seq}.out"),
        };
    };
    let Ok(err_file) = create_private_output_file(&err_path) else {
        drop(out_file);
        let _ = fs::remove_file(&out_path);
        return RunOutcome::Finished {
            code: None,
            stdout: String::new(),
            stderr: format!("failed creating run.{seq}.err"),
        };
    };
    let mut cmd = Command::new(bin);
    cmd.args(args)
        .stdout(Stdio::from(out_file))
        .stderr(Stdio::from(err_file));
    let existing_asan = env::var("ASAN_OPTIONS").ok();
    if let Some(val) = asan_options_value(use_san, is_msvc, existing_asan.as_deref()) {
        cmd.env("ASAN_OPTIONS", val);
    }
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            let _ = fs::remove_file(&out_path);
            let _ = fs::remove_file(&err_path);
            return RunOutcome::Finished {
                code: None,
                stdout: String::new(),
                stderr: format!("spawn error: {e}"),
            };
        }
    };
    let deadline = Instant::now()
        .checked_add(Duration::from_millis(timeout_ms.min(MAX_DIFF_TIMEOUT_MS)))
        .unwrap_or_else(Instant::now);
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = fs::remove_file(&out_path);
                    let _ = fs::remove_file(&err_path);
                    return RunOutcome::TimedOut;
                }
                thread::sleep(Duration::from_millis(5));
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = fs::remove_file(&out_path);
                let _ = fs::remove_file(&err_path);
                return RunOutcome::TimedOut;
            }
        }
    };
    let stdout = read_regular_utf8_capped(&out_path, MAX_DIFF_OUTPUT_BYTES).unwrap_or_default();
    let stderr = read_regular_utf8_capped(&err_path, MAX_DIFF_OUTPUT_BYTES).unwrap_or_default();
    let _ = fs::remove_file(&out_path);
    let _ = fs::remove_file(&err_path);
    RunOutcome::Finished {
        code: status.code(),
        stdout,
        stderr,
    }
}

// ---------------------------------------------------------------------------
// Lightweight .sn header/struct parser
// ---------------------------------------------------------------------------

fn strip_comments(src: &str) -> String {
    let mut out = String::with_capacity(src.len());
    let mut chars = src.chars().peekable();
    let mut in_str = false;
    while let Some(c) = chars.next() {
        if in_str {
            out.push(c);
            if c == '\\'
                && let Some(esc) = chars.next()
            {
                out.push(esc);
            } else if c == '"' {
                in_str = false;
            }
            continue;
        }
        if c == '"' {
            in_str = true;
            out.push(c);
        } else if c == '/' && chars.peek() == Some(&'/') {
            for nc in chars.by_ref() {
                if nc == '\n' {
                    out.push('\n');
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn find_matching(bytes: &[u8], open_idx: usize, open_ch: u8, close_ch: u8) -> Option<usize> {
    let mut depth = 0usize;
    let mut i = open_idx;
    let mut in_str = false;
    while i < bytes.len() {
        let b = bytes[i];
        if in_str {
            if b == b'\\' {
                i += 2;
                continue;
            }
            if b == b'"' {
                in_str = false;
            }
            i += 1;
            continue;
        }
        if b == b'"' {
            in_str = true;
        } else if b == open_ch {
            depth += 1;
        } else if b == close_ch {
            depth = depth.saturating_sub(1);
            if depth == 0 {
                return Some(i);
            }
        }
        i += 1;
    }
    None
}

fn split_top_level_commas(raw: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0usize;
    let mut angle = 0usize;
    let mut bracket = 0usize;
    let mut paren = 0usize;
    for (i, b) in raw.bytes().enumerate() {
        match b {
            b'<' => angle += 1,
            b'>' => angle = angle.saturating_sub(1),
            b'[' => bracket += 1,
            b']' => bracket = bracket.saturating_sub(1),
            b'(' => paren += 1,
            b')' => paren = paren.saturating_sub(1),
            b',' if angle == 0 && bracket == 0 && paren == 0 => {
                let part = raw[start..i].trim();
                if !part.is_empty() {
                    out.push(part);
                }
                start = i + 1;
            }
            _ => {}
        }
    }
    let tail = raw[start..].trim();
    if !tail.is_empty() {
        out.push(tail);
    }
    out
}

fn parse_sn_file(raw: &str) -> ParsedFile {
    let clean = strip_comments(raw);
    let bytes = clean.as_bytes();
    let mut structs = BTreeMap::new();
    let mut enums = BTreeMap::new();
    let mut consts = BTreeMap::new();
    let mut functions = Vec::new();
    let mut pos = 0usize;
    let mut fn_idx = 0usize;

    while pos < bytes.len() {
        while pos < bytes.len() && bytes[pos].is_ascii_whitespace() {
            pos += 1;
        }
        if pos >= bytes.len() {
            break;
        }
        let mut is_crypto_leaf = false;
        let mut is_pub = false;
        loop {
            while pos < bytes.len() && bytes[pos].is_ascii_whitespace() {
                pos += 1;
            }
            if clean[pos..].starts_with("@crypto_leaf") {
                is_crypto_leaf = true;
                pos += "@crypto_leaf".len();
            } else if clean[pos..].starts_with("@allow_secret") {
                pos += "@allow_secret".len();
            } else if clean[pos..].starts_with("@no_trap") {
                pos += "@no_trap".len();
            } else if clean[pos..].starts_with("@trusted_extern") {
                pos += "@trusted_extern".len();
            } else if starts_with_kw(&clean[pos..], "pub") {
                is_pub = true;
                pos += "pub".len();
            } else {
                break;
            }
        }
        if starts_with_kw(&clean[pos..], "struct") {
            pos += "struct".len();
            let (name, next) = read_ident(&clean, pos);
            pos = next;
            while pos < bytes.len() && bytes[pos] != b'{' && bytes[pos] != b'\n' {
                pos += 1;
            }
            if let Some(brace) = clean[pos..].find('{').map(|o| pos + o)
                && let Some(end) = find_matching(bytes, brace, b'{', b'}')
            {
                let body = &clean[brace + 1..end];
                let mut fields = Vec::new();
                for part in split_top_level_commas(body) {
                    if let Some((fname, fty)) = part.split_once(':') {
                        fields.push((fname.trim().to_owned(), fty.trim().to_owned()));
                    }
                }
                if !name.is_empty() {
                    structs.insert(name, StructDef { is_pub, fields });
                }
                pos = end + 1;
                continue;
            }
        } else if starts_with_kw(&clean[pos..], "enum") {
            pos += "enum".len();
            let (name, next) = read_ident(&clean, pos);
            pos = next;
            while pos < bytes.len() && bytes[pos] != b'{' && bytes[pos] != b'\n' {
                pos += 1;
            }
            if let Some(brace) = clean[pos..].find('{').map(|o| pos + o)
                && let Some(end) = find_matching(bytes, brace, b'{', b'}')
            {
                let body = &clean[brace + 1..end];
                let mut variants = Vec::new();
                for part in split_top_level_commas(body) {
                    let trimmed = part.trim();
                    if trimmed.is_empty() {
                        continue;
                    }
                    if let Some(lp) = trimmed.find('(')
                        && let Some(rp) = trimmed.rfind(')')
                        && rp > lp
                    {
                        let vname = trimmed[..lp].trim().to_owned();
                        let pty = trimmed[lp + 1..rp].trim().to_owned();
                        variants.push((vname, Some(pty)));
                    } else {
                        variants.push((trimmed.to_owned(), None));
                    }
                }
                let has_payloads = variants
                    .iter()
                    .any(|(_, p)| p.as_ref().is_some_and(|t| t.trim() != "Unit"));
                if !name.is_empty() {
                    enums.insert(
                        name,
                        EnumDef {
                            is_pub,
                            variants,
                            has_payloads,
                        },
                    );
                }
                pos = end + 1;
                continue;
            }
        } else if starts_with_kw(&clean[pos..], "const") {
            pos += "const".len();
            let (name, next) = read_ident(&clean, pos);
            pos = next;
            let line_end = clean[pos..]
                .find('\n')
                .map(|o| pos + o)
                .unwrap_or(bytes.len());
            if let Some(eq_off) = clean[pos..line_end].find('=') {
                let raw_val = clean[pos + eq_off + 1..line_end]
                    .trim()
                    .trim_end_matches(';');
                if let Some(val) = parse_const_u64(raw_val)
                    && !name.is_empty()
                {
                    consts.insert(name, val);
                }
            }
            pos = if line_end < bytes.len() {
                line_end + 1
            } else {
                line_end
            };
            continue;
        } else if starts_with_kw(&clean[pos..], "fn") {
            pos += "fn".len();
            let (name, next) = read_ident(&clean, pos);
            pos = next;
            while pos < bytes.len() && bytes[pos].is_ascii_whitespace() {
                pos += 1;
            }
            let mut has_type_params = false;
            if pos < bytes.len() && bytes[pos] == b'<' {
                has_type_params = true;
                if let Some(gt) = find_matching(bytes, pos, b'<', b'>') {
                    pos = gt + 1;
                }
            }
            while pos < bytes.len() && bytes[pos].is_ascii_whitespace() {
                pos += 1;
            }
            let mut params = Vec::new();
            if pos < bytes.len()
                && bytes[pos] == b'('
                && let Some(rp) = find_matching(bytes, pos, b'(', b')')
            {
                let p_raw = &clean[pos + 1..rp];
                for part in split_top_level_commas(p_raw) {
                    if let Some((pn, pt)) = part.split_once(':') {
                        params.push((pn.trim().to_owned(), pt.trim().to_owned()));
                    }
                }
                pos = rp + 1;
            }
            // Find the body opening `{` that follows optional `-> Ret`, `! {eff}`, and contracts.
            let mut header_end = pos;
            let mut ret_ty_raw = "Unit".to_owned();
            let mut effects = Vec::new();
            let mut requires = Vec::new();
            let mut requires_else = Vec::new();

            while header_end < bytes.len() && bytes[header_end].is_ascii_whitespace() {
                header_end += 1;
            }
            if clean[header_end..].starts_with("->") {
                header_end += 2;
                let r_start = header_end;
                while header_end < bytes.len()
                    && bytes[header_end] != b'!'
                    && bytes[header_end] != b'{'
                    && !starts_with_kw(&clean[header_end..], "requires")
                    && !starts_with_kw(&clean[header_end..], "ensures")
                {
                    header_end += 1;
                }
                ret_ty_raw = clean[r_start..header_end].trim().to_owned();
            }
            while header_end < bytes.len() && bytes[header_end].is_ascii_whitespace() {
                header_end += 1;
            }
            if header_end < bytes.len() && bytes[header_end] == b'!' {
                header_end += 1;
                while header_end < bytes.len() && bytes[header_end].is_ascii_whitespace() {
                    header_end += 1;
                }
                if header_end < bytes.len()
                    && bytes[header_end] == b'{'
                    && let Some(eb) = find_matching(bytes, header_end, b'{', b'}')
                {
                    for eff in split_top_level_commas(&clean[header_end + 1..eb]) {
                        effects.push(eff.to_owned());
                    }
                    header_end = eb + 1;
                }
            }
            loop {
                while header_end < bytes.len() && bytes[header_end].is_ascii_whitespace() {
                    header_end += 1;
                }
                if starts_with_kw(&clean[header_end..], "requires") {
                    header_end += "requires".len();
                    let (expr, next_pos) = scan_contract_clause(&clean, header_end);
                    header_end = next_pos;
                    if !expr.is_empty() {
                        if has_top_level_kw(expr, "else") {
                            requires_else.push(expr.to_owned());
                        } else {
                            requires.push(expr.to_owned());
                        }
                    }
                } else if starts_with_kw(&clean[header_end..], "ensures") {
                    header_end += "ensures".len();
                    let (_expr, next_pos) = scan_contract_clause(&clean, header_end);
                    header_end = next_pos;
                } else {
                    break;
                }
            }
            if header_end < bytes.len()
                && bytes[header_end] == b'{'
                && let Some(end) = find_matching(bytes, header_end, b'{', b'}')
            {
                functions.push(FnHeader {
                    handle: format!("@fn:{fn_idx}"),
                    name,
                    is_pub,
                    is_crypto_leaf,
                    has_type_params,
                    params,
                    ret_ty_raw,
                    effects,
                    requires,
                    requires_else,
                });
                fn_idx += 1;
                pos = end + 1;
                continue;
            }
        }
        // Skip current top-level item safely to next line or matching brace.
        while pos < bytes.len() && bytes[pos] != b'{' && bytes[pos] != b'\n' {
            pos += 1;
        }
        if pos < bytes.len() && bytes[pos] == b'{' {
            if let Some(end) = find_matching(bytes, pos, b'{', b'}') {
                pos = end + 1;
            } else {
                break;
            }
        } else if pos < bytes.len() {
            pos += 1;
        }
    }

    ParsedFile {
        structs,
        enums,
        consts,
        functions,
    }
}

fn parse_const_u64(raw: &str) -> Option<u64> {
    let cleaned = raw.trim().replace('_', "");
    if let Some(hex) = cleaned
        .strip_prefix("0x")
        .or_else(|| cleaned.strip_prefix("0X"))
    {
        u64::from_str_radix(hex, 16).ok()
    } else if cleaned.chars().all(|c| c.is_ascii_digit()) && !cleaned.is_empty() {
        cleaned.parse::<u64>().ok()
    } else {
        None
    }
}

fn scan_contract_clause(src: &str, start: usize) -> (&str, usize) {
    let bytes = src.as_bytes();
    let mut i = start;
    let mut paren = 0usize;
    let mut bracket = 0usize;
    let mut brace = 0usize;
    let mut in_str = false;
    while i < bytes.len() {
        let b = bytes[i];
        if in_str {
            if b == b'\\' {
                i += 2;
                continue;
            }
            if b == b'"' {
                in_str = false;
            }
            i += 1;
            continue;
        }
        match b {
            b'"' => in_str = true,
            b'(' => paren += 1,
            b')' => paren = paren.saturating_sub(1),
            b'[' => bracket += 1,
            b']' => bracket = bracket.saturating_sub(1),
            b'{' if paren == 0 && bracket == 0 && brace == 0 => break,
            b'{' => brace += 1,
            b'}' => brace = brace.saturating_sub(1),
            _ if paren == 0
                && bracket == 0
                && brace == 0
                && (starts_with_kw(&src[i..], "requires")
                    || starts_with_kw(&src[i..], "ensures"))
                && (i == start || !is_ident_char(bytes[i - 1])) =>
            {
                break;
            }
            _ => {}
        }
        i += 1;
    }
    (src[start..i].trim(), i)
}

fn has_top_level_kw(src: &str, kw: &str) -> bool {
    let bytes = src.as_bytes();
    let mut i = 0usize;
    let mut paren = 0usize;
    let mut bracket = 0usize;
    let mut brace = 0usize;
    let mut in_str = false;
    while i < bytes.len() {
        let b = bytes[i];
        if in_str {
            if b == b'\\' {
                i += 2;
                continue;
            }
            if b == b'"' {
                in_str = false;
            }
            i += 1;
            continue;
        }
        match b {
            b'"' => in_str = true,
            b'(' => paren += 1,
            b')' => paren = paren.saturating_sub(1),
            b'[' => bracket += 1,
            b']' => bracket = bracket.saturating_sub(1),
            b'{' => brace += 1,
            b'}' => brace = brace.saturating_sub(1),
            _ if paren == 0
                && bracket == 0
                && brace == 0
                && starts_with_kw(&src[i..], kw)
                && (i == 0 || !is_ident_char(bytes[i - 1])) =>
            {
                return true;
            }
            _ => {}
        }
        i += 1;
    }
    false
}

fn is_ident_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn starts_with_kw(s: &str, kw: &str) -> bool {
    if !s.starts_with(kw) {
        return false;
    }
    match s.as_bytes().get(kw.len()) {
        None => true,
        Some(b) => !(b.is_ascii_alphanumeric() || *b == b'_'),
    }
}

fn read_ident(src: &str, mut pos: usize) -> (String, usize) {
    let bytes = src.as_bytes();
    while pos < bytes.len() && bytes[pos].is_ascii_whitespace() {
        pos += 1;
    }
    let start = pos;
    while pos < bytes.len() && (bytes[pos].is_ascii_alphanumeric() || bytes[pos] == b'_') {
        pos += 1;
    }
    (src[start..pos].to_owned(), pos)
}

fn resolve_diff_ty(
    raw: &str,
    structs: &BTreeMap<String, StructDef>,
    enums: &BTreeMap<String, EnumDef>,
    visiting: &mut BTreeSet<String>,
) -> Result<DiffTy, String> {
    let t = raw.trim();
    match t {
        "Unit" => return Ok(DiffTy::Unit),
        "Bool" => return Ok(DiffTy::Bool),
        "U8" => return Ok(DiffTy::U8),
        "U16" => return Ok(DiffTy::U16),
        "U32" => return Ok(DiffTy::U32),
        "U64" => return Ok(DiffTy::U64),
        "I8" => return Ok(DiffTy::I8),
        "I16" => return Ok(DiffTy::I16),
        "I32" => return Ok(DiffTy::I32),
        "I64" => return Ok(DiffTy::I64),
        "F32" | "F64" => return Err("floating-point types are unsupported".to_owned()),
        "Str" | "Bytes" | "LockGuard" => {
            return Err(format!("type '{t}' is unsupported"));
        }
        _ => {}
    }
    if t.starts_with('&') {
        return Err("reference types are unsupported".to_owned());
    }
    if t.starts_with("Secret") || t.contains("Secret<") {
        return Err("Secret<T> is unsupported (SN-INV-01)".to_owned());
    }
    if let Some(inner_opt) = t.strip_prefix("Option<").and_then(|s| s.strip_suffix('>')) {
        let inner = resolve_diff_ty(inner_opt, structs, enums, visiting)?;
        return Ok(DiffTy::Option(Box::new(inner)));
    }
    if let Some(inner_res) = t.strip_prefix("Result<").and_then(|s| s.strip_suffix('>')) {
        let parts = split_top_level_commas(inner_res);
        if parts.len() != 2 {
            return Err(format!("invalid Result type '{t}'"));
        }
        let ok_ty = resolve_diff_ty(parts[0], structs, enums, visiting)?;
        let err_ty = resolve_diff_ty(parts[1], structs, enums, visiting)?;
        return Ok(DiffTy::Result(Box::new(ok_ty), Box::new(err_ty)));
    }
    if let Some(inner_arr) = t.strip_prefix('[').and_then(|s| s.strip_suffix(']'))
        && let Some((elem_raw, len_raw)) = inner_arr.rsplit_once(';')
    {
        let len = len_raw
            .trim()
            .parse::<usize>()
            .map_err(|_| format!("invalid array length in '{t}'"))?;
        if len == 0 || len > MAX_ARRAY_LEN {
            return Err(format!(
                "array length {len} outside supported 1..={MAX_ARRAY_LEN}"
            ));
        }
        let elem = resolve_diff_ty(elem_raw, structs, enums, visiting)?;
        return Ok(DiffTy::Array(Box::new(elem), len));
    }
    if let Some(def) = enums.get(t) {
        if !visiting.insert(t.to_owned()) {
            return Err(format!("recursive enum '{t}' is unsupported"));
        }
        if def.has_payloads {
            for (_, pty) in &def.variants {
                if let Some(pty_raw) = pty {
                    resolve_diff_ty(pty_raw, structs, enums, visiting)?;
                }
            }
            visiting.remove(t);
            return Ok(DiffTy::TaggedEnum(t.to_owned()));
        }
        visiting.remove(t);
        return Ok(DiffTy::UnitEnum(t.to_owned()));
    }
    if let Some(def) = structs.get(t) {
        if !visiting.insert(t.to_owned()) {
            return Err(format!("recursive struct '{t}' is unsupported"));
        }
        for (_, fty) in &def.fields {
            resolve_diff_ty(fty, structs, enums, visiting)?;
        }
        visiting.remove(t);
        return Ok(DiffTy::Struct(t.to_owned()));
    }
    if t == "ArenaSlice" {
        return Err("type 'ArenaSlice' is unsupported".to_owned());
    }
    Err(format!("unsupported type '{t}'"))
}

// ---------------------------------------------------------------------------
// Safe C11 `requires` expression compiler (guards div/rem/shift/index)
// ---------------------------------------------------------------------------

struct ExprParser<'a> {
    bytes: &'a [u8],
    pos: usize,
    params: &'a BTreeMap<String, DiffTy>,
    structs: &'a BTreeMap<String, StructDef>,
    enums: &'a BTreeMap<String, EnumDef>,
    consts: &'a BTreeMap<String, u64>,
}

fn format_signed_safe_cmp(
    op: &str,
    lhs: &str,
    rhs: &str,
    params: &BTreeMap<String, DiffTy>,
) -> String {
    let is_signed_expr = |s: &str| -> bool {
        let trimmed = s.trim();
        if let Some(name) = trimmed.strip_prefix("p_") {
            return matches!(
                params.get(name),
                Some(DiffTy::I8 | DiffTy::I16 | DiffTy::I32 | DiffTy::I64)
            );
        }
        false
    };
    let is_fit_i64_lit = |s: &str| -> bool {
        s.trim()
            .strip_prefix("UINT64_C(")
            .and_then(|r| r.strip_suffix(')'))
            .and_then(|n| n.parse::<u64>().ok())
            .is_some_and(|v| v <= i64::MAX as u64)
    };
    if (is_signed_expr(lhs) && is_fit_i64_lit(rhs)) || (is_fit_i64_lit(lhs) && is_signed_expr(rhs))
    {
        format!("(((int64_t)({lhs})) {op} ((int64_t)({rhs})))")
    } else {
        format!("(({lhs}) {op} ({rhs}))")
    }
}

fn translate_requires_to_c(
    expr: &str,
    params: &[(String, DiffTy)],
    structs: &BTreeMap<String, StructDef>,
    enums: &BTreeMap<String, EnumDef>,
    consts: &BTreeMap<String, u64>,
) -> Result<String, String> {
    let pmap: BTreeMap<String, DiffTy> = params.iter().cloned().collect();
    let mut p = ExprParser {
        bytes: expr.as_bytes(),
        pos: 0,
        params: &pmap,
        structs,
        enums,
        consts,
    };
    let c = p.parse_logic_or()?;
    p.skip_ws();
    if p.pos != p.bytes.len() {
        return Err(format!("unsupported token in requires clause '{expr}'"));
    }
    Ok(c)
}

impl<'a> ExprParser<'a> {
    fn skip_ws(&mut self) {
        while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_whitespace() {
            self.pos += 1;
        }
    }

    fn eat(&mut self, s: &str) -> bool {
        self.skip_ws();
        if self.bytes[self.pos..].starts_with(s.as_bytes()) {
            self.pos += s.len();
            true
        } else {
            false
        }
    }

    fn parse_logic_or(&mut self) -> Result<String, String> {
        let mut lhs = self.parse_logic_and()?;
        while self.eat("||") {
            let rhs = self.parse_logic_and()?;
            lhs = format!("(({lhs}) || ({rhs}))");
        }
        Ok(lhs)
    }

    fn parse_logic_and(&mut self) -> Result<String, String> {
        let mut lhs = self.parse_equality()?;
        while self.eat("&&") {
            let rhs = self.parse_equality()?;
            lhs = format!("(({lhs}) && ({rhs}))");
        }
        Ok(lhs)
    }

    fn parse_equality(&mut self) -> Result<String, String> {
        let mut lhs = self.parse_cmp()?;
        loop {
            if self.eat("==") {
                let rhs = self.parse_cmp()?;
                lhs = format_signed_safe_cmp("==", &lhs, &rhs, self.params);
            } else if self.eat("!=") {
                let rhs = self.parse_cmp()?;
                lhs = format_signed_safe_cmp("!=", &lhs, &rhs, self.params);
            } else {
                break;
            }
        }
        Ok(lhs)
    }

    fn parse_cmp(&mut self) -> Result<String, String> {
        let mut lhs = self.parse_bit_or()?;
        loop {
            if self.eat("<=") {
                let rhs = self.parse_bit_or()?;
                lhs = format_signed_safe_cmp("<=", &lhs, &rhs, self.params);
            } else if self.eat(">=") {
                let rhs = self.parse_bit_or()?;
                lhs = format_signed_safe_cmp(">=", &lhs, &rhs, self.params);
            } else if self.eat("<") && !self.starts_with_char(b'<') {
                let rhs = self.parse_bit_or()?;
                lhs = format_signed_safe_cmp("<", &lhs, &rhs, self.params);
            } else if self.eat(">") && !self.starts_with_char(b'>') {
                let rhs = self.parse_bit_or()?;
                lhs = format_signed_safe_cmp(">", &lhs, &rhs, self.params);
            } else {
                break;
            }
        }
        Ok(lhs)
    }

    fn starts_with_char(&self, ch: u8) -> bool {
        self.bytes.get(self.pos) == Some(&ch)
    }

    fn parse_bit_or(&mut self) -> Result<String, String> {
        let mut lhs = self.parse_bit_xor()?;
        while self.peek_single_bar() {
            self.pos += 1;
            let rhs = self.parse_bit_xor()?;
            lhs = format!("((uint64_t)({lhs}) | (uint64_t)({rhs}))");
        }
        Ok(lhs)
    }

    fn peek_single_bar(&mut self) -> bool {
        self.skip_ws();
        self.bytes.get(self.pos) == Some(&b'|') && self.bytes.get(self.pos + 1) != Some(&b'|')
    }

    fn parse_bit_xor(&mut self) -> Result<String, String> {
        let mut lhs = self.parse_bit_and()?;
        while self.eat("^") {
            let rhs = self.parse_bit_and()?;
            lhs = format!("((uint64_t)({lhs}) ^ (uint64_t)({rhs}))");
        }
        Ok(lhs)
    }

    fn parse_bit_and(&mut self) -> Result<String, String> {
        let mut lhs = self.parse_shift()?;
        while self.peek_single_amp() {
            self.pos += 1;
            let rhs = self.parse_shift()?;
            lhs = format!("((uint64_t)({lhs}) & (uint64_t)({rhs}))");
        }
        Ok(lhs)
    }

    fn peek_single_amp(&mut self) -> bool {
        self.skip_ws();
        self.bytes.get(self.pos) == Some(&b'&') && self.bytes.get(self.pos + 1) != Some(&b'&')
    }

    fn parse_shift(&mut self) -> Result<String, String> {
        let mut lhs = self.parse_add()?;
        loop {
            if self.eat("<<") {
                let rhs = self.parse_add()?;
                lhs = format!("sn_diff_shl((uint64_t)({lhs}), (uint64_t)({rhs}), sn_ok)");
            } else if self.eat(">>") {
                let rhs = self.parse_add()?;
                lhs = format!("sn_diff_shr((uint64_t)({lhs}), (uint64_t)({rhs}), sn_ok)");
            } else {
                break;
            }
        }
        Ok(lhs)
    }

    fn parse_add(&mut self) -> Result<String, String> {
        let mut lhs = self.parse_mul()?;
        loop {
            if self.eat("+") {
                let rhs = self.parse_mul()?;
                lhs = format!("((uint64_t)({lhs}) + (uint64_t)({rhs}))");
            } else if self.eat("-") {
                let rhs = self.parse_mul()?;
                lhs = format!("((uint64_t)({lhs}) - (uint64_t)({rhs}))");
            } else {
                break;
            }
        }
        Ok(lhs)
    }

    fn parse_mul(&mut self) -> Result<String, String> {
        let mut lhs = self.parse_unary()?;
        loop {
            if self.eat("*") {
                let rhs = self.parse_unary()?;
                lhs = format!("((uint64_t)({lhs}) * (uint64_t)({rhs}))");
            } else if self.eat("/") {
                let rhs = self.parse_unary()?;
                lhs = format!("sn_diff_div((uint64_t)({lhs}), (uint64_t)({rhs}), sn_ok)");
            } else if self.eat("%") {
                let rhs = self.parse_unary()?;
                lhs = format!("sn_diff_rem((uint64_t)({lhs}), (uint64_t)({rhs}), sn_ok)");
            } else {
                break;
            }
        }
        Ok(lhs)
    }

    fn parse_unary(&mut self) -> Result<String, String> {
        if self.eat("!") {
            let e = self.parse_unary()?;
            Ok(format!("(!({e}))"))
        } else if self.eat("~") {
            let e = self.parse_unary()?;
            Ok(format!("(~((uint64_t)({e})))"))
        } else if self.eat("-") {
            let e = self.parse_unary()?;
            Ok(format!("((uint64_t)0u - (uint64_t)({e}))"))
        } else {
            self.parse_postfix()
        }
    }

    fn parse_postfix(&mut self) -> Result<String, String> {
        let (mut expr, mut ty) = self.parse_primary()?;
        loop {
            if self.eat(".") {
                let fname = self.read_ident()?;
                let next_ty = match ty {
                    Some(DiffTy::Struct(ref sn)) => self
                        .structs
                        .get(sn)
                        .and_then(|s| s.fields.iter().find(|(n, _)| n == &fname))
                        .and_then(|(_, ft)| {
                            resolve_diff_ty(ft, self.structs, self.enums, &mut BTreeSet::new()).ok()
                        }),
                    _ => None,
                };
                let c_fname = match ty {
                    Some(DiffTy::Struct(ref sn)) => self
                        .structs
                        .get(sn)
                        .map(|s| c_struct_field(s, &fname))
                        .unwrap_or_else(|| fname.clone()),
                    _ => fname.clone(),
                };
                expr = format!("{expr}.{c_fname}");
                ty = next_ty;
            } else if self.eat("[") {
                let idx = self.parse_logic_or()?;
                if !self.eat("]") {
                    return Err("unclosed '[' in requires clause".to_owned());
                }
                let Some(DiffTy::Array(inner, len)) = ty else {
                    return Err("index on non-array in requires clause".to_owned());
                };
                expr = format!("{expr}.data[sn_diff_idx((uint64_t)({idx}), {len}u, sn_ok)]");
                ty = Some(*inner);
            } else {
                break;
            }
        }
        Ok(expr)
    }

    fn parse_primary(&mut self) -> Result<(String, Option<DiffTy>), String> {
        self.skip_ws();
        if self.eat("(") {
            let inner = self.parse_logic_or()?;
            if !self.eat(")") {
                return Err("unclosed '(' in requires clause".to_owned());
            }
            return Ok((format!("({inner})"), None));
        }
        let Some(&b) = self.bytes.get(self.pos) else {
            return Err("unexpected end of requires clause".to_owned());
        };
        if b.is_ascii_digit() {
            let start = self.pos;
            while self.pos < self.bytes.len()
                && (self.bytes[self.pos].is_ascii_alphanumeric() || self.bytes[self.pos] == b'_')
            {
                self.pos += 1;
            }
            let lit = std::str::from_utf8(&self.bytes[start..self.pos])
                .map_err(|_| "invalid utf8 in literal".to_owned())?
                .replace('_', "");
            let val = if let Some(h) = lit.strip_prefix("0x") {
                u64::from_str_radix(h, 16)
            } else {
                lit.parse::<u64>()
            }
            .map_err(|_| format!("invalid integer literal '{lit}' in requires"))?;
            return Ok((format!("UINT64_C({val})"), Some(DiffTy::U64)));
        }
        let ident = self.read_ident()?;
        match ident.as_str() {
            "true" => Ok(("1".to_owned(), Some(DiffTy::Bool))),
            "false" => Ok(("0".to_owned(), Some(DiffTy::Bool))),
            _ => {
                if let Some(val) = self.consts.get(&ident) {
                    Ok((format!("UINT64_C({val})"), Some(DiffTy::U64)))
                } else {
                    let ty = self.params.get(&ident).cloned();
                    Ok((format!("p_{ident}"), ty))
                }
            }
        }
    }

    fn read_ident(&mut self) -> Result<String, String> {
        self.skip_ws();
        let start = self.pos;
        while self.pos < self.bytes.len()
            && (self.bytes[self.pos].is_ascii_alphanumeric() || self.bytes[self.pos] == b'_')
        {
            self.pos += 1;
        }
        if start == self.pos {
            return Err("expected identifier in requires clause".to_owned());
        }
        std::str::from_utf8(&self.bytes[start..self.pos])
            .map(str::to_owned)
            .map_err(|_| "invalid utf8 identifier".to_owned())
    }
}

// ---------------------------------------------------------------------------
// C11 differential driver generator
// ---------------------------------------------------------------------------

/// The driver side of `--trap-sink=platform`: a language trap returns to the
/// caller, so two traps compare as equal. A sanitizer report or a crash does
/// not come here and stays a failure.
const TRAP_HOOK_C: &str = "
static jmp_buf sn_diff_trap_env;
static int sn_diff_trap_armed;

void sn_platform_trap(uint32_t fault_kind_word, uint32_t site_id) {
    (void)fault_kind_word;
    (void)site_id;
    if (sn_diff_trap_armed != 0) {
        sn_diff_trap_armed = 0;
        longjmp(sn_diff_trap_env, 1);
    }
    abort();
}
";

/// Writes `sn_diff_call_<version>`, which returns 1 when the call traps.
fn write_trap_call(
    out: &mut String,
    version: &str,
    fn_name: &str,
    ret_c: &str,
    params_sig: &str,
    call_args: &str,
) {
    let _ = writeln!(
        out,
        "static int sn_diff_call_{version}({ret_c} *out{params_sig}) {{"
    );
    let _ = writeln!(
        out,
        "    if (setjmp(sn_diff_trap_env) != 0) {{ return 1; }}"
    );
    let _ = writeln!(out, "    sn_diff_trap_armed = 1;");
    let _ = writeln!(out, "    *out = {version}_sn_{fn_name}({call_args});");
    let _ = writeln!(out, "    sn_diff_trap_armed = 0;");
    let _ = writeln!(out, "    return 0;");
    let _ = writeln!(out, "}}");
    let _ = writeln!(out);
}

#[allow(clippy::too_many_arguments)]
fn generate_driver_c(
    baseline_h: &str,
    fn_name: &str,
    params: &[(String, DiffTy)],
    ret_ty: &DiffTy,
    structs: &BTreeMap<String, StructDef>,
    enums: &BTreeMap<String, EnumDef>,
    consts: &BTreeMap<String, u64>,
    requires: &[String],
    requires_else: &[String],
    seed: u64,
    samples: usize,
) -> Result<String, String> {
    let mut out = String::new();
    let _ = writeln!(out, "#include \"{baseline_h}\"");
    let _ = writeln!(out, "#include <inttypes.h>");
    let _ = writeln!(out, "#include <stdint.h>");
    let _ = writeln!(out, "#include <stdio.h>");
    let _ = writeln!(out, "#include <string.h>");
    let _ = writeln!(out, "#include <setjmp.h>");
    let _ = writeln!(out, "#include <stdlib.h>");
    out.push_str(TRAP_HOOK_C);
    let _ = writeln!(out);

    let proto_params = if params.is_empty() {
        "void".to_owned()
    } else {
        params
            .iter()
            .map(|(n, t)| format!("{} p_{n}", t.c_type()))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let ret_c = ret_ty.c_type();
    let _ = writeln!(out, "extern {ret_c} v0_sn_{fn_name}({proto_params});");
    let _ = writeln!(out, "extern {ret_c} v1_sn_{fn_name}({proto_params});");
    let _ = writeln!(out);

    // Safe arithmetic/index helpers for precondition evaluation (never trigger UBSan).
    out.push_str(
        "static uint64_t sn_diff_rng(uint64_t *s) {\n\
         \x20   uint64_t x = *s;\n\
         \x20   x ^= x >> 12u;\n\
         \x20   x ^= x << 25u;\n\
         \x20   x ^= x >> 27u;\n\
         \x20   *s = x;\n\
         \x20   return x * UINT64_C(2685821657736338717);\n\
         }\n\
         static uint64_t sn_diff_div(uint64_t a, uint64_t b, int *ok) {\n\
         \x20   if (b == 0u) { *ok = 0; return 0u; }\n\
         \x20   return a / b;\n\
         }\n\
         static uint64_t sn_diff_rem(uint64_t a, uint64_t b, int *ok) {\n\
         \x20   if (b == 0u) { *ok = 0; return 0u; }\n\
         \x20   return a % b;\n\
         }\n\
         static uint64_t sn_diff_shl(uint64_t a, uint64_t b, int *ok) {\n\
         \x20   if (b >= 64u) { *ok = 0; return 0u; }\n\
         \x20   return a << b;\n\
         }\n\
         static uint64_t sn_diff_shr(uint64_t a, uint64_t b, int *ok) {\n\
         \x20   if (b >= 64u) { *ok = 0; return 0u; }\n\
         \x20   return a >> b;\n\
         }\n\
         static uint64_t sn_diff_idx(uint64_t i, uint64_t len, int *ok) {\n\
         \x20   if (i >= len) { *ok = 0; return 0u; }\n\
         \x20   return i;\n\
         }\n",
    );

    // Emit recursive field-by-field equality and print helpers (never memcmp on structs).
    let mut emitted = BTreeSet::new();
    for (_, ty) in params {
        emit_type_helpers(ty, structs, enums, &mut emitted, &mut out)?;
    }
    emit_type_helpers(ret_ty, structs, enums, &mut emitted, &mut out)?;

    // Emit precondition checker.
    let precond_sig = if params.is_empty() {
        "void".to_owned()
    } else {
        proto_params.clone()
    };
    let _ = writeln!(out, "static int sn_diff_precond({precond_sig}) {{");
    let _ = writeln!(out, "    int ok_flag = 1;");
    let _ = writeln!(out, "    int *sn_ok = &ok_flag;");
    let _ = writeln!(out, "    (void)sn_ok;");
    let _ = writeln!(out, "    (void)sn_diff_rng;");
    let _ = writeln!(out, "    (void)sn_diff_div;");
    let _ = writeln!(out, "    (void)sn_diff_rem;");
    let _ = writeln!(out, "    (void)sn_diff_shl;");
    let _ = writeln!(out, "    (void)sn_diff_shr;");
    let _ = writeln!(out, "    (void)sn_diff_idx;");
    for m in &emitted {
        let _ = writeln!(out, "    (void)sn_eq_{m};");
        let _ = writeln!(out, "    (void)sn_print_{m};");
    }
    for (n, _) in params {
        let _ = writeln!(out, "    (void)p_{n};");
    }
    for req in requires {
        let c_expr = translate_requires_to_c(req, params, structs, enums, consts)?;
        let _ = writeln!(out, "    if (!({c_expr}) || !ok_flag) {{ return 0; }}");
    }
    let _ = writeln!(out, "    return ok_flag;");
    let _ = writeln!(out, "}}");
    let _ = writeln!(out);

    // Emit the trapping call wrappers and the single-case runner.
    let call_args = params
        .iter()
        .map(|(n, _)| format!("p_{n}"))
        .collect::<Vec<_>>()
        .join(", ");
    let params_sig = if params.is_empty() {
        String::new()
    } else {
        format!(", {proto_params}")
    };
    for version in ["v0", "v1"] {
        write_trap_call(&mut out, version, fn_name, &ret_c, &params_sig, &call_args);
    }
    let _ = writeln!(
        out,
        "static int sn_diff_run_one(int trace, int *valid_cnt{params_sig}) {{"
    );
    let _ = writeln!(
        out,
        "    if (!sn_diff_precond({call_args})) {{ return 0; }}"
    );
    let _ = writeln!(out, "    (*valid_cnt)++;");
    let _ = writeln!(out, "    if (trace) {{");
    let _ = writeln!(out, "        printf(\"TRY inputs=(\");");
    for (idx, (n, ty)) in params.iter().enumerate() {
        if idx > 0 {
            let _ = writeln!(out, "        printf(\", \");");
        }
        let _ = writeln!(out, "        sn_print_{}(p_{n});", ty.mangle());
    }
    let _ = writeln!(out, "        printf(\")\\n\");");
    let _ = writeln!(out, "        fflush(stdout);");
    let _ = writeln!(out, "    }}");
    let _ = writeln!(out, "    {ret_c} r0;");
    let _ = writeln!(out, "    {ret_c} r1;");
    let _ = writeln!(out, "    memset(&r0, 0, sizeof r0);");
    let _ = writeln!(out, "    memset(&r1, 0, sizeof r1);");
    let call_comma = if params.is_empty() { "" } else { ", " };
    let _ = writeln!(
        out,
        "    int t0 = sn_diff_call_v0(&r0{call_comma}{call_args});"
    );
    let _ = writeln!(
        out,
        "    int t1 = sn_diff_call_v1(&r1{call_comma}{call_args});"
    );
    // Two traps are equal behaviour. A trap on one side only is a difference.
    let _ = writeln!(out, "    if (t0 != 0 && t1 != 0) {{ return 0; }}");
    let _ = writeln!(
        out,
        "    if (t0 != t1 || !sn_eq_{}(r0, r1)) {{",
        ret_ty.mangle()
    );
    let _ = writeln!(out, "        printf(\"REFUTED inputs=(\");");
    for (idx, (n, ty)) in params.iter().enumerate() {
        if idx > 0 {
            let _ = writeln!(out, "        printf(\", \");");
        }
        let _ = writeln!(out, "        sn_print_{}(p_{n});", ty.mangle());
    }
    let _ = writeln!(out, "        printf(\")\");");
    for (label, trapped, result) in [("old", "t0", "r0"), ("new", "t1", "r1")] {
        let _ = writeln!(out, "        printf(\" {label}=\");");
        let _ = writeln!(
            out,
            "        if ({trapped} != 0) {{ printf(\"trap\"); }} else {{ sn_print_{}({result}); }}",
            ret_ty.mangle()
        );
    }
    let _ = writeln!(out, "        if (t0 != 0) {{ printf(\" trap=old\"); }}");
    let _ = writeln!(out, "        if (t1 != 0) {{ printf(\" trap=new\"); }}");
    let _ = writeln!(out, "        printf(\"\\n\");");
    let _ = writeln!(out, "        fflush(stdout);");
    let _ = writeln!(out, "        return 10;");
    let _ = writeln!(out, "    }}");
    let _ = writeln!(out, "    return 0;");
    let _ = writeln!(out, "}}");
    let _ = writeln!(out);

    // Emit main with deterministic boundary vectors + xorshift64* PRNG loop.
    let _ = writeln!(out, "int main(int argc, char **argv) {{");
    let _ = writeln!(
        out,
        "    int trace = (argc > 1 && strcmp(argv[1], \"--trace\") == 0);"
    );
    let _ = writeln!(out, "    uint64_t rng = UINT64_C({seed});");
    let _ = writeln!(out, "    if (rng == 0u) {{ rng = UINT64_C(1); }}");
    let _ = writeln!(out, "    int valid_cnt = 0;");
    let _ = writeln!(out, "    int total_cnt = 0;");
    let _ = writeln!(out, "    int rc = 0;");

    if params.is_empty() {
        let _ = writeln!(out, "    total_cnt++;");
        let _ = writeln!(out, "    rc = sn_diff_run_one(trace, &valid_cnt);");
        let _ = writeln!(out, "    if (rc != 0) {{ return rc; }}");
    } else {
        // Boundary vectors for scalar parameters (capped at MAX_BOUNDARY_VECTORS).
        if params.iter().all(|(_, t)| t.is_scalar()) && params.len() <= 3 {
            let mut all_clauses = Vec::with_capacity(requires.len() + requires_else.len());
            all_clauses.extend(requires.iter().cloned());
            all_clauses.extend(requires_else.iter().cloned());
            let hints = extract_contract_boundary_hints(&all_clauses, consts);
            let mut bvecs: Vec<Vec<String>> = vec![Vec::new()];
            for (_, ty) in params {
                let vals = boundary_literals_with_hints(ty, enums, &hints);
                let mut next = Vec::new();
                for prefix in &bvecs {
                    for v in &vals {
                        if next.len() >= MAX_BOUNDARY_VECTORS {
                            break;
                        }
                        let mut row = prefix.clone();
                        row.push(v.clone());
                        next.push(row);
                    }
                }
                bvecs = next;
            }
            for row in bvecs {
                let args_s = row.join(", ");
                let _ = writeln!(out, "    total_cnt++;");
                let _ = writeln!(
                    out,
                    "    rc = sn_diff_run_one(trace, &valid_cnt, {args_s});"
                );
                let _ = writeln!(out, "    if (rc != 0) {{ return rc; }}");
            }
        }
        let _ = writeln!(out, "    for (int i = 0; i < {samples}; ++i) {{");
        for (n, ty) in params {
            let _ = writeln!(out, "        {} p_{n};", ty.c_type());
            emit_random_init(&format!("p_{n}"), ty, structs, enums, &mut out, 2);
        }
        let _ = writeln!(out, "        total_cnt++;");
        let _ = writeln!(
            out,
            "        rc = sn_diff_run_one(trace, &valid_cnt, {call_args});"
        );
        let _ = writeln!(out, "        if (rc != 0) {{ return rc; }}");
        let _ = writeln!(out, "    }}");
    }

    let _ = writeln!(
        out,
        "    printf(\"DONE valid=%d total=%d\\n\", valid_cnt, total_cnt);"
    );
    let _ = writeln!(out, "    return 0;");
    let _ = writeln!(out, "}}");
    Ok(out)
}

fn push_hint(vals: &mut BTreeSet<i128>, v: i128, max_hints: usize) {
    for cand in [v.checked_sub(1), Some(v), v.checked_add(1)]
        .into_iter()
        .flatten()
    {
        if vals.len() >= max_hints {
            break;
        }
        vals.insert(cand);
    }
}

fn extract_contract_boundary_hints(
    clauses: &[String],
    consts: &BTreeMap<String, u64>,
) -> Vec<i128> {
    const MAX_HINTS: usize = 16;
    let mut vals = BTreeSet::new();

    for clause in clauses {
        let bytes = clause.as_bytes();
        let mut i = 0usize;
        while i < bytes.len() && vals.len() < MAX_HINTS {
            let b = bytes[i];
            if b.is_ascii_alphabetic() || b == b'_' {
                let start = i;
                while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                    i += 1;
                }
                let ident = &clause[start..i];
                if let Some(&cv) = consts.get(ident) {
                    push_hint(&mut vals, i128::from(cv), MAX_HINTS);
                }
                continue;
            }
            if b.is_ascii_digit() {
                let prev_is_ident =
                    i > 0 && (bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'_');
                if prev_is_ident {
                    i += 1;
                    continue;
                }
                let neg = i > 0 && bytes[i - 1] == b'-' && {
                    let before_minus = i.checked_sub(2).and_then(|k| bytes.get(k)).copied();
                    before_minus
                        .is_none_or(|c| !c.is_ascii_alphanumeric() && c != b'_' && c != b')')
                };
                let start = i;
                let parsed = if b == b'0' && matches!(bytes.get(i + 1), Some(b'x' | b'X')) {
                    i += 2;
                    let hex_start = i;
                    while i < bytes.len() && (bytes[i].is_ascii_hexdigit() || bytes[i] == b'_') {
                        i += 1;
                    }
                    let clean: String =
                        clause[hex_start..i].chars().filter(|c| *c != '_').collect();
                    u128::from_str_radix(&clean, 16).ok()
                } else {
                    while i < bytes.len() && (bytes[i].is_ascii_digit() || bytes[i] == b'_') {
                        i += 1;
                    }
                    let clean: String = clause[start..i].chars().filter(|c| *c != '_').collect();
                    clean.parse::<u128>().ok()
                };
                if let Some(mag) = parsed
                    && let Ok(pos) = i128::try_from(mag)
                {
                    let val = if neg { -pos } else { pos };
                    push_hint(&mut vals, val, MAX_HINTS);
                }
                continue;
            }
            i += 1;
        }
    }
    vals.into_iter().collect()
}

fn format_hint_literal(ty: &DiffTy, v: i128) -> Option<String> {
    match ty {
        DiffTy::Bool => match v {
            0 => Some("0u".to_owned()),
            1 => Some("1u".to_owned()),
            _ => None,
        },
        DiffTy::U8 => u8::try_from(v).ok().map(|n| format!("{n}u")),
        DiffTy::U16 => u16::try_from(v).ok().map(|n| format!("{n}u")),
        DiffTy::U32 => u32::try_from(v).ok().map(|n| format!("{n}u")),
        DiffTy::U64 => u64::try_from(v).ok().map(|n| format!("UINT64_C({n})")),
        DiffTy::I8 => i8::try_from(v).ok().map(|n| {
            if n == i8::MIN {
                "INT8_MIN".to_owned()
            } else {
                format!("{n}")
            }
        }),
        DiffTy::I16 => i16::try_from(v).ok().map(|n| {
            if n == i16::MIN {
                "INT16_MIN".to_owned()
            } else {
                format!("{n}")
            }
        }),
        DiffTy::I32 => i32::try_from(v).ok().map(|n| {
            if n == i32::MIN {
                "INT32_MIN".to_owned()
            } else {
                format!("INT32_C({n})")
            }
        }),
        DiffTy::I64 => i64::try_from(v).ok().map(|n| {
            if n == i64::MIN {
                "INT64_MIN".to_owned()
            } else {
                format!("INT64_C({n})")
            }
        }),
        DiffTy::Unit
        | DiffTy::UnitEnum(_)
        | DiffTy::Option(_)
        | DiffTy::Result(_, _)
        | DiffTy::Array(_, _)
        | DiffTy::TaggedEnum(_)
        | DiffTy::Struct(_) => None,
    }
}

fn boundary_literals_with_hints(
    ty: &DiffTy,
    enums: &BTreeMap<String, EnumDef>,
    hints: &[i128],
) -> Vec<String> {
    let mut out = boundary_literals(ty, enums);
    for &h in hints {
        if let Some(lit) = format_hint_literal(ty, h)
            && !out.contains(&lit)
        {
            out.push(lit);
        }
    }
    out
}

fn boundary_literals(ty: &DiffTy, enums: &BTreeMap<String, EnumDef>) -> Vec<String> {
    match ty {
        DiffTy::Bool => vec!["0u".to_owned(), "1u".to_owned()],
        DiffTy::U8 => vec!["0u", "1u", "2u", "254u", "255u"]
            .into_iter()
            .map(str::to_owned)
            .collect(),
        DiffTy::U16 => vec!["0u", "1u", "2u", "65534u", "65535u"]
            .into_iter()
            .map(str::to_owned)
            .collect(),
        DiffTy::U32 => vec!["0u", "1u", "2u", "UINT32_MAX - 1u", "UINT32_MAX"]
            .into_iter()
            .map(str::to_owned)
            .collect(),
        DiffTy::U64 => vec!["0u", "1u", "2u", "UINT64_MAX - 1u", "UINT64_MAX"]
            .into_iter()
            .map(str::to_owned)
            .collect(),
        DiffTy::I8 => vec!["INT8_MIN", "-1", "0", "1", "INT8_MAX"]
            .into_iter()
            .map(str::to_owned)
            .collect(),
        DiffTy::I16 => vec!["INT16_MIN", "-1", "0", "1", "INT16_MAX"]
            .into_iter()
            .map(str::to_owned)
            .collect(),
        DiffTy::I32 => vec!["INT32_MIN", "-1", "0", "1", "INT32_MAX"]
            .into_iter()
            .map(str::to_owned)
            .collect(),
        DiffTy::I64 => vec!["INT64_MIN", "-1", "0", "1", "INT64_MAX"]
            .into_iter()
            .map(str::to_owned)
            .collect(),
        DiffTy::UnitEnum(name) => {
            let count = enums.get(name).map_or(0, |d| d.variants.len()).min(16);
            (0..count).map(|i| format!("{i}u")).collect()
        }
        DiffTy::Unit
        | DiffTy::Option(_)
        | DiffTy::Result(_, _)
        | DiffTy::Array(_, _)
        | DiffTy::TaggedEnum(_)
        | DiffTy::Struct(_) => vec![],
    }
}

fn emit_random_init(
    lhs: &str,
    ty: &DiffTy,
    structs: &BTreeMap<String, StructDef>,
    enums: &BTreeMap<String, EnumDef>,
    out: &mut String,
    indent: usize,
) {
    let pad = "    ".repeat(indent);
    match ty {
        DiffTy::Unit => {}
        DiffTy::Bool => {
            let _ = writeln!(out, "{pad}{lhs} = (uint8_t)(sn_diff_rng(&rng) & 1u);");
        }
        DiffTy::U8 => {
            let _ = writeln!(out, "{pad}{lhs} = (uint8_t)(sn_diff_rng(&rng) & 0xffu);");
        }
        DiffTy::U16 => {
            let _ = writeln!(out, "{pad}{lhs} = (uint16_t)(sn_diff_rng(&rng) & 0xffffu);");
        }
        DiffTy::U32 => {
            let _ = writeln!(
                out,
                "{pad}{lhs} = (uint32_t)(sn_diff_rng(&rng) & 0xffffffffu);"
            );
        }
        DiffTy::U64 => {
            let _ = writeln!(out, "{pad}{lhs} = sn_diff_rng(&rng);");
        }
        DiffTy::I8 => {
            let _ = writeln!(
                out,
                "{pad}{{ uint8_t u = (uint8_t)(sn_diff_rng(&rng) & 0xffu); memcpy(&{lhs}, &u, sizeof({lhs})); }}"
            );
        }
        DiffTy::I16 => {
            let _ = writeln!(
                out,
                "{pad}{{ uint16_t u = (uint16_t)(sn_diff_rng(&rng) & 0xffffu); memcpy(&{lhs}, &u, sizeof({lhs})); }}"
            );
        }
        DiffTy::I32 => {
            let _ = writeln!(
                out,
                "{pad}{{ uint32_t u = (uint32_t)(sn_diff_rng(&rng) & 0xffffffffu); memcpy(&{lhs}, &u, sizeof({lhs})); }}"
            );
        }
        DiffTy::I64 => {
            let _ = writeln!(
                out,
                "{pad}{{ uint64_t u = sn_diff_rng(&rng); memcpy(&{lhs}, &u, sizeof({lhs})); }}"
            );
        }
        DiffTy::UnitEnum(name) => {
            let count = enums.get(name).map_or(0, |d| d.variants.len());
            if count == 0 {
                let _ = writeln!(out, "{pad}{lhs} = 0u;");
            } else {
                let _ = writeln!(
                    out,
                    "{pad}{lhs} = (uint64_t)(sn_diff_rng(&rng) % {count}u);"
                );
            }
        }
        DiffTy::Option(inner) => {
            let _ = writeln!(out, "{pad}memset(&{lhs}, 0, sizeof({lhs}));");
            let _ = writeln!(
                out,
                "{pad}{lhs}.is_some = (uint8_t)(sn_diff_rng(&rng) & 1u);"
            );
            if !matches!(inner.as_ref(), DiffTy::Unit) {
                let _ = writeln!(out, "{pad}if ({lhs}.is_some) {{");
                emit_random_init(
                    &format!("{lhs}.value"),
                    inner,
                    structs,
                    enums,
                    out,
                    indent + 1,
                );
                let _ = writeln!(out, "{pad}}}");
            }
        }
        DiffTy::Result(ok, err) => {
            let _ = writeln!(out, "{pad}memset(&{lhs}, 0, sizeof({lhs}));");
            let _ = writeln!(out, "{pad}{lhs}.is_ok = (uint8_t)(sn_diff_rng(&rng) & 1u);");
            let has_ok = !matches!(ok.as_ref(), DiffTy::Unit);
            let has_err = !matches!(err.as_ref(), DiffTy::Unit);
            if has_ok || has_err {
                let _ = writeln!(out, "{pad}if ({lhs}.is_ok) {{");
                if has_ok {
                    emit_random_init(
                        &format!("{lhs}.data.ok"),
                        ok,
                        structs,
                        enums,
                        out,
                        indent + 1,
                    );
                }
                let _ = writeln!(out, "{pad}}} else {{");
                if has_err {
                    emit_random_init(
                        &format!("{lhs}.data.err"),
                        err,
                        structs,
                        enums,
                        out,
                        indent + 1,
                    );
                }
                let _ = writeln!(out, "{pad}}}");
            }
        }
        DiffTy::TaggedEnum(name) => {
            let _ = writeln!(out, "{pad}memset(&{lhs}, 0, sizeof({lhs}));");
            if let Some(def) = enums.get(name)
                && !def.variants.is_empty()
            {
                let count = def.variants.len();
                let _ = writeln!(
                    out,
                    "{pad}{lhs}.tag = (uint32_t)(sn_diff_rng(&rng) % {count}u);"
                );
                let _ = writeln!(out, "{pad}switch ({lhs}.tag) {{");
                for (idx, (vname, pty)) in def.variants.iter().enumerate() {
                    if let Some(pty_raw) = pty
                        && let Ok(pty_ty) =
                            resolve_diff_ty(pty_raw, structs, enums, &mut BTreeSet::new())
                        && !matches!(pty_ty, DiffTy::Unit)
                    {
                        let c_vname = c_enum_variant_field(def, vname);
                        let _ = writeln!(out, "{pad}    case {idx}u:");
                        emit_random_init(
                            &format!("{lhs}.data.{c_vname}"),
                            &pty_ty,
                            structs,
                            enums,
                            out,
                            indent + 2,
                        );
                        let _ = writeln!(out, "{pad}        break;");
                    }
                }
                let _ = writeln!(out, "{pad}    default: break;");
                let _ = writeln!(out, "{pad}}}");
            }
        }
        DiffTy::Array(inner, len) => {
            let _ = writeln!(out, "{pad}memset(&{lhs}, 0, sizeof({lhs}));");
            let _ = writeln!(
                out,
                "{pad}for (size_t k_{indent} = 0u; k_{indent} < {len}u; ++k_{indent}) {{"
            );
            emit_random_init(
                &format!("{lhs}.data[k_{indent}]"),
                inner,
                structs,
                enums,
                out,
                indent + 1,
            );
            let _ = writeln!(out, "{pad}}}");
        }
        DiffTy::Struct(name) => {
            let _ = writeln!(out, "{pad}memset(&{lhs}, 0, sizeof({lhs}));");
            if let Some(def) = structs.get(name) {
                for (fname, fty_raw) in &def.fields {
                    if let Ok(fty) = resolve_diff_ty(fty_raw, structs, enums, &mut BTreeSet::new())
                    {
                        let c_fname = c_struct_field(def, fname);
                        emit_random_init(
                            &format!("{lhs}.{c_fname}"),
                            &fty,
                            structs,
                            enums,
                            out,
                            indent,
                        );
                    }
                }
            }
        }
    }
}

fn emit_type_helpers(
    ty: &DiffTy,
    structs: &BTreeMap<String, StructDef>,
    enums: &BTreeMap<String, EnumDef>,
    emitted: &mut BTreeSet<String>,
    out: &mut String,
) -> Result<(), String> {
    if matches!(ty, DiffTy::Unit) {
        return Ok(());
    }
    let m = ty.mangle();
    if !emitted.insert(m.clone()) {
        return Ok(());
    }
    let cty = ty.c_type();
    match ty {
        DiffTy::Unit => {}
        DiffTy::Bool | DiffTy::U8 | DiffTy::U16 | DiffTy::U32 | DiffTy::U64 => {
            let _ = writeln!(
                out,
                "static int sn_eq_{m}({cty} a, {cty} b) {{ return a == b; }}"
            );
            let _ = writeln!(
                out,
                "static void sn_print_{m}({cty} a) {{ printf(\"%\" PRIu64, (uint64_t)a); }}"
            );
        }
        DiffTy::I8 | DiffTy::I16 | DiffTy::I32 | DiffTy::I64 => {
            let _ = writeln!(
                out,
                "static int sn_eq_{m}({cty} a, {cty} b) {{ return a == b; }}"
            );
            let _ = writeln!(
                out,
                "static void sn_print_{m}({cty} a) {{ printf(\"%\" PRId64, (int64_t)a); }}"
            );
        }
        DiffTy::UnitEnum(name) => {
            let def = enums
                .get(name)
                .ok_or_else(|| format!("missing enum '{name}'"))?;
            let _ = writeln!(
                out,
                "static int sn_eq_{m}({cty} a, {cty} b) {{ return a == b; }}"
            );
            let _ = writeln!(out, "static void sn_print_{m}({cty} a) {{");
            let _ = writeln!(out, "    switch (a) {{");
            for (idx, (vname, _)) in def.variants.iter().enumerate() {
                let _ = writeln!(
                    out,
                    "        case {idx}u: printf(\"{name}::{vname}\"); break;"
                );
            }
            let _ = writeln!(
                out,
                "        default: printf(\"{name}(%\" PRIu64 \")\", (uint64_t)a); break;"
            );
            let _ = writeln!(out, "    }}");
            let _ = writeln!(out, "}}");
        }
        DiffTy::Option(inner) => {
            let has_inner = !matches!(inner.as_ref(), DiffTy::Unit);
            if has_inner {
                emit_type_helpers(inner, structs, enums, emitted, out)?;
            }
            let _ = writeln!(out, "static int sn_eq_{m}({cty} a, {cty} b) {{");
            let _ = writeln!(out, "    if (a.is_some != b.is_some) {{ return 0; }}");
            if has_inner {
                let _ = writeln!(
                    out,
                    "    if (a.is_some) {{ return sn_eq_{}(a.value, b.value); }}",
                    inner.mangle()
                );
            }
            let _ = writeln!(out, "    return 1;");
            let _ = writeln!(out, "}}");
            let _ = writeln!(out, "static void sn_print_{m}({cty} a) {{");
            let _ = writeln!(out, "    if (!a.is_some) {{ printf(\"None\"); return; }}");
            let _ = writeln!(out, "    printf(\"Some(\");");
            if has_inner {
                let _ = writeln!(out, "    sn_print_{}(a.value);", inner.mangle());
            }
            let _ = writeln!(out, "    printf(\")\");");
            let _ = writeln!(out, "}}");
        }
        DiffTy::Result(ok, err) => {
            let has_ok = !matches!(ok.as_ref(), DiffTy::Unit);
            let has_err = !matches!(err.as_ref(), DiffTy::Unit);
            if has_ok {
                emit_type_helpers(ok, structs, enums, emitted, out)?;
            }
            if has_err {
                emit_type_helpers(err, structs, enums, emitted, out)?;
            }
            let _ = writeln!(out, "static int sn_eq_{m}({cty} a, {cty} b) {{");
            let _ = writeln!(out, "    if (a.is_ok != b.is_ok) {{ return 0; }}");
            let _ = writeln!(out, "    if (a.is_ok) {{");
            if has_ok {
                let _ = writeln!(
                    out,
                    "        return sn_eq_{}(a.data.ok, b.data.ok);",
                    ok.mangle()
                );
            } else {
                let _ = writeln!(out, "        return 1;");
            }
            let _ = writeln!(out, "    }}");
            if has_err {
                let _ = writeln!(
                    out,
                    "    return sn_eq_{}(a.data.err, b.data.err);",
                    err.mangle()
                );
            } else {
                let _ = writeln!(out, "    return 1;");
            }
            let _ = writeln!(out, "}}");
            let _ = writeln!(out, "static void sn_print_{m}({cty} a) {{");
            let _ = writeln!(out, "    if (a.is_ok) {{");
            let _ = writeln!(out, "        printf(\"Ok(\");");
            if has_ok {
                let _ = writeln!(out, "        sn_print_{}(a.data.ok);", ok.mangle());
            }
            let _ = writeln!(out, "        printf(\")\");");
            let _ = writeln!(out, "    }} else {{");
            let _ = writeln!(out, "        printf(\"Err(\");");
            if has_err {
                let _ = writeln!(out, "        sn_print_{}(a.data.err);", err.mangle());
            }
            let _ = writeln!(out, "        printf(\")\");");
            let _ = writeln!(out, "    }}");
            let _ = writeln!(out, "}}");
        }
        DiffTy::TaggedEnum(name) => {
            let def = enums
                .get(name)
                .ok_or_else(|| format!("missing enum '{name}'"))?;
            let mut v_types = Vec::new();
            for (vname, pty_opt) in &def.variants {
                if let Some(pty_raw) = pty_opt {
                    let pty = resolve_diff_ty(pty_raw, structs, enums, &mut BTreeSet::new())?;
                    if !matches!(pty, DiffTy::Unit) {
                        emit_type_helpers(&pty, structs, enums, emitted, out)?;
                        v_types.push((vname.clone(), Some(pty)));
                        continue;
                    }
                }
                v_types.push((vname.clone(), None));
            }
            let _ = writeln!(out, "static int sn_eq_{m}({cty} a, {cty} b) {{");
            let _ = writeln!(out, "    if (a.tag != b.tag) {{ return 0; }}");
            let _ = writeln!(out, "    switch (a.tag) {{");
            for (idx, (vname, pty_opt)) in v_types.iter().enumerate() {
                if let Some(pty) = pty_opt {
                    let c_vname = c_enum_variant_field(def, vname);
                    let _ = writeln!(
                        out,
                        "        case {idx}u: return sn_eq_{}(a.data.{c_vname}, b.data.{c_vname});",
                        pty.mangle()
                    );
                } else {
                    let _ = writeln!(out, "        case {idx}u: return 1;");
                }
            }
            let _ = writeln!(out, "        default: return 0;");
            let _ = writeln!(out, "    }}");
            let _ = writeln!(out, "}}");
            let _ = writeln!(out, "static void sn_print_{m}({cty} a) {{");
            let _ = writeln!(out, "    switch (a.tag) {{");
            for (idx, (vname, pty_opt)) in v_types.iter().enumerate() {
                if let Some(pty) = pty_opt {
                    let c_vname = c_enum_variant_field(def, vname);
                    let _ = writeln!(out, "        case {idx}u:");
                    let _ = writeln!(out, "            printf(\"{name}::{vname}(\");");
                    let _ = writeln!(
                        out,
                        "            sn_print_{}(a.data.{c_vname});",
                        pty.mangle()
                    );
                    let _ = writeln!(out, "            printf(\")\");");
                    let _ = writeln!(out, "            break;");
                } else {
                    let _ = writeln!(
                        out,
                        "        case {idx}u: printf(\"{name}::{vname}\"); break;"
                    );
                }
            }
            let _ = writeln!(
                out,
                "        default: printf(\"{name}(%\" PRIu32 \")\", a.tag); break;"
            );
            let _ = writeln!(out, "    }}");
            let _ = writeln!(out, "}}");
        }
        DiffTy::Array(inner, len) => {
            emit_type_helpers(inner, structs, enums, emitted, out)?;
            let im = inner.mangle();
            let _ = writeln!(out, "static int sn_eq_{m}({cty} a, {cty} b) {{");
            let _ = writeln!(out, "    for (size_t i = 0u; i < {len}u; ++i) {{");
            let _ = writeln!(
                out,
                "        if (!sn_eq_{im}(a.data[i], b.data[i])) {{ return 0; }}"
            );
            let _ = writeln!(out, "    }}");
            let _ = writeln!(out, "    return 1;");
            let _ = writeln!(out, "}}");
            let _ = writeln!(out, "static void sn_print_{m}({cty} a) {{");
            let _ = writeln!(out, "    printf(\"[\");");
            let _ = writeln!(out, "    for (size_t i = 0u; i < {len}u; ++i) {{");
            let _ = writeln!(out, "        if (i > 0u) {{ printf(\",\"); }}");
            let _ = writeln!(out, "        sn_print_{im}(a.data[i]);");
            let _ = writeln!(out, "    }}");
            let _ = writeln!(out, "    printf(\"]\");");
            let _ = writeln!(out, "}}");
        }
        DiffTy::Struct(name) => {
            let def = structs
                .get(name)
                .ok_or_else(|| format!("missing struct '{name}'"))?;
            let mut f_types = Vec::new();
            for (fname, fty_raw) in &def.fields {
                let fty = resolve_diff_ty(fty_raw, structs, enums, &mut BTreeSet::new())?;
                emit_type_helpers(&fty, structs, enums, emitted, out)?;
                f_types.push((fname.clone(), fty));
            }
            let _ = writeln!(out, "static int sn_eq_{m}({cty} a, {cty} b) {{");
            for (fname, fty) in &f_types {
                let c_fname = c_struct_field(def, fname);
                let _ = writeln!(
                    out,
                    "    if (!sn_eq_{}(a.{c_fname}, b.{c_fname})) {{ return 0; }}",
                    fty.mangle()
                );
            }
            let _ = writeln!(out, "    return 1;");
            let _ = writeln!(out, "}}");
            let _ = writeln!(out, "static void sn_print_{m}({cty} a) {{");
            let _ = writeln!(out, "    printf(\"{{\");");
            for (idx, (fname, fty)) in f_types.iter().enumerate() {
                let c_fname = c_struct_field(def, fname);
                if idx > 0 {
                    let _ = writeln!(out, "    printf(\",\");");
                }
                let _ = writeln!(out, "    printf(\"{fname}:\");");
                let _ = writeln!(out, "    sn_print_{}(a.{c_fname});", fty.mangle());
            }
            let _ = writeln!(out, "    printf(\"}}\");");
            let _ = writeln!(out, "}}");
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// K-INV-12 scrubbing and JSON escaping
// ---------------------------------------------------------------------------

fn scrub_k_inv_12(raw: &str, max_len: usize) -> String {
    let max_scan = max_len.saturating_mul(16).max(65_536);
    let stripped = crate::scrub_terminal_text(raw, max_scan, false);
    let single_line: String = stripped
        .chars()
        .filter_map(|c| {
            if matches!(c, '\n' | '\t') {
                Some(' ')
            } else if c == '\r' || crate::is_control_or_invisible(c) {
                None
            } else {
                Some(c)
            }
        })
        .collect();
    let mut out = String::new();
    let mut toks = single_line.split_whitespace().peekable();
    while let Some(tok) = toks.next() {
        let lower = tok.to_ascii_lowercase();
        let is_hex64 = tok.len() == 64 && tok.bytes().all(|b| b.is_ascii_hexdigit());
        if lower == "bearer" {
            let _ = toks.next();
            if !out.is_empty() {
                out.push(' ');
            }
            out.push_str("<redacted>");
            continue;
        }
        let is_secret = [
            "srx-pqc-sk1:",
            "srx-pqc-wrap1:",
            "srx-secret:",
            "ghp_",
            "gho_",
            "ghs_",
            "ghu_",
            "ghr_",
            "github_pat_",
            "glpat-",
            "sk-",
            "sk_live_",
            "rk_live_",
            "akia",
            "asia",
            "xoxb-",
            "xoxp-",
            "xoxa-",
            "xoxs-",
            "-----begin",
            "[redacted:k-inv-12]",
        ]
        .iter()
        .any(|p| lower.contains(p));
        let is_abs_path = tok.starts_with("/Users/")
            || tok.starts_with("/home/")
            || tok.starts_with("/tmp/")
            || tok.starts_with("/var/folders/")
            || (tok.len() >= 3
                && tok.as_bytes()[1] == b':'
                && (tok.as_bytes()[2] == b'\\' || tok.as_bytes()[2] == b'/'));
        if !out.is_empty() {
            out.push(' ');
        }
        if is_hex64 {
            out.push_str("<hash>");
        } else if is_secret {
            out.push_str("<redacted>");
        } else if is_abs_path {
            out.push_str("<path>");
        } else {
            out.push_str(tok);
        }
    }
    if out.len() > max_len {
        let mut cut = max_len;
        while !out.is_char_boundary(cut) {
            cut -= 1;
        }
        out.truncate(cut);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{extract_contract_boundary_hints, parse_sn_file, read_regular_utf8_capped};
    use std::collections::BTreeMap;
    use std::env;
    use std::fs;

    #[test]
    fn parses_no_trap_trusted_extern_and_requires_else_separately() {
        let src = "\
@trusted_extern
@no_trap
extern fn ext_step(x: U64) -> U64 ! {}

pub struct Pair {
    a: U32,
    b: U32,
}

@no_trap
pub fn guarded_pair(x: U32) -> Pair ! {} requires x > 0 else (Pair { a: 0, b: 0 }) requires x < 100 {
    Pair { a: x, b: x }
}
";
        let parsed = parse_sn_file(src);
        assert_eq!(parsed.functions.len(), 1);
        let f = &parsed.functions[0];
        assert_eq!(f.name, "guarded_pair");
        assert!(f.is_pub);
        assert_eq!(f.requires, vec!["x < 100".to_owned()]);
        assert_eq!(
            f.requires_else,
            vec!["x > 0 else (Pair { a: 0, b: 0 })".to_owned()]
        );
    }

    #[test]
    fn extracts_contract_boundary_hints_from_literals_and_consts() {
        let mut consts = BTreeMap::new();
        consts.insert("LIMIT".to_owned(), 100u64);
        let clauses = vec![
            "x1 < 42 else Err(1)".to_owned(),
            "x1 <= LIMIT && y >= -5".to_owned(),
        ];
        let hints = extract_contract_boundary_hints(&clauses, &consts);
        for expected in [-6i128, -5, -4, 0, 1, 2, 41, 42, 43, 99, 100, 101] {
            assert!(
                hints.contains(&expected),
                "missing hint {expected} in {hints:?}"
            );
        }
    }

    #[test]
    fn diff_reader_enforces_cap_and_rejects_symlinks() {
        use std::sync::atomic::{AtomicU64, Ordering};
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let dir = env::temp_dir().join(format!(
            "sn-xtask-diff-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        assert!(fs::create_dir_all(&dir).is_ok());

        let file = dir.join("base.sn");
        assert!(fs::write(&file, "pub fn f() -> U64 ! {} { 1 }\n").is_ok());
        assert!(read_regular_utf8_capped(&file, 64).is_ok());
        assert!(read_regular_utf8_capped(&file, 4).is_err());

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let link = dir.join("link.sn");
            assert!(symlink(&file, &link).is_ok());
            assert!(read_regular_utf8_capped(&link, 64).is_err());
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn read_regular_utf8_capped_rejects_symlink_ancestor() -> Result<(), String> {
        use std::fs;
        use std::os::unix::fs::symlink;
        use std::sync::atomic::{AtomicU64, Ordering};

        static SEQ: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "sn-xtask-diff-anc-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        let real_dir = dir.join("real");
        let link_dir = dir.join("link");
        fs::create_dir_all(&real_dir).map_err(|e| e.to_string())?;
        fs::write(real_dir.join("a.sn"), "pub fn f() -> U64 ! {} { 1 }\n")
            .map_err(|e| e.to_string())?;
        symlink(&real_dir, &link_dir).map_err(|e| e.to_string())?;

        assert!(read_regular_utf8_capped(&link_dir.join("a.sn"), 64).is_err());
        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn timeout_tags_asan_and_t1_shulni_reproducer() {
        use super::{
            DEFAULT_TIMEOUT_MS, DiffArgs, Verdict, asan_options_value, format_t1_shulni_reproducer,
        };
        use std::path::PathBuf;

        assert_eq!(DEFAULT_TIMEOUT_MS, 10_000);
        assert_eq!(
            asan_options_value(true, false, None),
            Some("detect_leaks=0")
        );
        assert_eq!(
            asan_options_value(true, false, Some("halt_on_error=1")),
            None
        );
        assert_eq!(asan_options_value(true, true, None), None);
        assert_eq!(asan_options_value(false, false, None), None);

        let verdict = Verdict {
            handle: "@fn:1".to_owned(),
            fn_name: "add".to_owned(),
            status: "refuted",
            valid_samples: 0,
            total_samples: 1,
            verify_ms: 42,
            target_triple: "aarch64-macos".to_owned(),
            compiler: "c11:clang".to_owned(),
            cex: "x=1 got=2 exp=3".to_owned(),
        };
        let jsonl = verdict.to_jsonl();
        assert!(jsonl.contains("\"target\":\"aarch64-macos\""));
        assert!(jsonl.contains("\"compiler\":\"c11:clang\""));

        let args = DiffArgs {
            baseline: PathBuf::from("base.sn"),
            candidate: PathBuf::from("cand.sn"),
            target_fn: "add".to_owned(),
            seed: 7,
            samples: 100,
            timeout_ms: DEFAULT_TIMEOUT_MS,
            srx_sn_bin: None,
            require_sanitizers: false,
        };
        let repro = format_t1_shulni_reproducer(&verdict, &args);
        assert!(repro.starts_with("[T1:SHULNI]"));
        assert!(repro.contains("--seed 7"));
        assert!(repro.lines().count() < 20);
    }

    #[test]
    fn parse_args_validates_target_fn_duplicates_signed_ints_bounds_and_controls() {
        use super::parse_args;

        let ok_args = [
            "--baseline",
            "base.sn",
            "--candidate",
            "cand.sn",
            "--fn",
            "@fn:0",
            "--seed",
            "42",
            "--samples",
            "100",
            "--timeout-ms",
            "500",
            "--json",
            "--require-sanitizers",
        ]
        .map(str::to_owned);
        assert!(parse_args(&ok_args).is_ok_and(|args| args.require_sanitizers));

        let ok_ident = [
            "--baseline",
            "base.sn",
            "--candidate",
            "cand.sn",
            "--fn",
            "add_u64",
        ]
        .map(str::to_owned);
        assert!(parse_args(&ok_ident).is_ok_and(|args| !args.require_sanitizers));

        for bad in [
            vec![
                "--baseline",
                "a",
                "--candidate",
                "b",
                "--fn",
                "f",
                "--baseline",
                "c",
            ],
            vec![
                "--baseline",
                "a",
                "--candidate",
                "b",
                "--fn",
                "f",
                "--srx-sn",
            ],
            vec![
                "--baseline",
                "a",
                "--candidate",
                "b",
                "--fn",
                "f",
                "--seed",
                "+10",
            ],
            vec![
                "--baseline",
                "a",
                "--candidate",
                "b",
                "--fn",
                "f",
                "--samples",
                "+10",
            ],
            vec![
                "--baseline",
                "a",
                "--candidate",
                "b",
                "--fn",
                "f",
                "--timeout-ms",
                "+10",
            ],
            vec![
                "--baseline",
                "a",
                "--candidate",
                "b",
                "--fn",
                "f",
                "--samples",
                "0",
            ],
            vec![
                "--baseline",
                "a",
                "--candidate",
                "b",
                "--fn",
                "f",
                "--samples",
                "1000001",
            ],
            vec![
                "--baseline",
                "a",
                "--candidate",
                "b",
                "--fn",
                "f",
                "--timeout-ms",
                "0",
            ],
            vec![
                "--baseline",
                "a",
                "--candidate",
                "b",
                "--fn",
                "f",
                "--timeout-ms",
                "600001",
            ],
            vec!["--baseline", "a", "--candidate", "b", "--fn", "foo;rm"],
            vec!["--baseline", "a", "--candidate", "b", "--fn", "@fn:"],
            vec!["--baseline", "a", "--candidate", "b", "--fn", "foo bar"],
            vec![
                "--baseline",
                "a\u{202E}.sn",
                "--candidate",
                "b",
                "--fn",
                "f",
            ],
            vec!["--baseline", "a", "--candidate", "b\nc", "--fn", "f"],
        ] {
            let owned: Vec<String> = bad.into_iter().map(str::to_owned).collect();
            assert!(parse_args(&owned).is_err(), "expected error for {owned:?}");
        }

        let rel_ok = [
            "--baseline",
            "../base.sn",
            "--candidate",
            "b.sn",
            "--fn",
            "f",
        ]
        .map(str::to_owned);
        assert!(parse_args(&rel_ok).is_ok());

        for flag in ["--baseline", "--candidate", "--srx-sn"] {
            for bad_path in [
                " untrimmed ",
                "-bad",
                "a/CON.sn",
                "a\\NUL",
                "a/foo:ads",
                "a/bar.",
            ] {
                let mut argv = vec![
                    "--baseline".to_owned(),
                    "a.sn".to_owned(),
                    "--candidate".to_owned(),
                    "b.sn".to_owned(),
                    "--fn".to_owned(),
                    "f".to_owned(),
                ];
                match flag {
                    "--baseline" => argv[1] = bad_path.to_owned(),
                    "--candidate" => argv[3] = bad_path.to_owned(),
                    _ => {
                        argv.push("--srx-sn".to_owned());
                        argv.push(bad_path.to_owned());
                    }
                }
                assert!(
                    parse_args(&argv).is_err(),
                    "expected rejection for {flag} {bad_path:?}"
                );
            }
        }

        for (bad_args, canary) in [
            (vec!["\x1b[31m\u{202E}sk_live_diff_canary"], "diff_canary"),
            (
                vec![
                    "--baseline",
                    "a.sn",
                    "--candidate",
                    "b.sn",
                    "--fn",
                    "sk_live_fn_canary;x",
                ],
                "fn_canary",
            ),
            (
                vec![
                    "--baseline",
                    "a.sn",
                    "--candidate",
                    "b.sn",
                    "--fn",
                    "f",
                    "--seed",
                    "SRX-PQC-SK1:seed_canary",
                ],
                "seed_canary",
            ),
            (
                vec![
                    "--baseline",
                    "a.sn",
                    "--candidate",
                    "b.sn",
                    "--fn",
                    "f",
                    "--samples",
                    "sk_live_samples_canary",
                ],
                "samples_canary",
            ),
        ] {
            let owned: Vec<String> = bad_args.into_iter().map(str::to_owned).collect();
            let err = parse_args(&owned).err().unwrap_or_default();
            assert!(
                err.contains("[REDACTED:K-INV-12]"),
                "expected redaction in {err:?}"
            );
            assert!(!err.contains(canary), "leaked {canary:?} in {err:?}");
            assert!(
                !err.contains('\x1b') && !err.contains('\u{202E}'),
                "{err:?}"
            );
        }
    }

    #[test]
    fn scrub_k_inv_12_strips_ansi_bidi_and_redacts_secrets_and_paths() {
        use super::scrub_k_inv_12;

        let dirty = "\x1b[31merr\x1b[0m \x1b]0;title\x07ok\u{202E}x github_pat_abc glpat-xyz ghp_123 /Users/alice/x.sn";
        let scrubbed = scrub_k_inv_12(dirty, 200);
        assert_eq!(scrubbed, "err okx <redacted> <redacted> <redacted> <path>");
    }

    #[test]
    fn validate_srx_sn_bin_and_scrub_k_inv_12_block_symlinks_c1_and_split_secrets()
    -> Result<(), String> {
        use super::{MAX_DIFF_PATH_BYTES, scrub_k_inv_12, validate_srx_sn_bin};
        use std::ffi::OsStr;

        let dir = env::temp_dir().join(format!("sn-diff-bin-hard-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let regular = dir.join("srx-sn");
        fs::write(&regular, b"stub").map_err(|e| e.to_string())?;

        assert_eq!(validate_srx_sn_bin(regular.as_os_str(), "bin")?, regular);
        let oversized = "a".repeat(MAX_DIFF_PATH_BYTES + 1);
        for bad in [
            "",
            "   ",
            " untrimmed ",
            "-bad",
            "a/CON.exe",
            "a\\LPT0",
            "a/foo:ads",
            "a/bar.",
            "bad\u{3164}bin",
            oversized.as_str(),
        ] {
            assert!(
                validate_srx_sn_bin(OsStr::new(bad), "bin").is_err(),
                "expected rejection for {bad:?}"
            );
        }
        #[cfg(unix)]
        {
            use std::ffi::OsString;
            use std::os::unix::ffi::OsStringExt as _;
            use std::os::unix::fs::symlink;

            let link = dir.join("srx-sn-link");
            symlink(&regular, &link).map_err(|e| e.to_string())?;
            assert!(validate_srx_sn_bin(link.as_os_str(), "bin").is_err());

            let non_utf8 = OsString::from_vec(vec![0xFF, 0xFE]);
            assert!(validate_srx_sn_bin(non_utf8.as_os_str(), "bin").is_err());
        }
        let _ = fs::remove_dir_all(&dir);

        let raw = "\u{009B}31m\u{009D}0;t\u{009C}\x1bPdcs\x1b\\SRX-PQC-\x1b[31mSK1:diff_ansi SRX-PQC-\u{009B}31mSK1:diff_c1 SRX-PQC-\rSK1:diff_cr key=ghp_embed99 Bearer diff_jwt_secret";
        let scrubbed = scrub_k_inv_12(raw, 400);
        for forbidden in [
            "\x1b",
            "\u{009B}",
            "\u{009D}",
            "\u{009C}",
            "\r",
            "dcs",
            "diff_ansi",
            "diff_c1",
            "diff_cr",
            "ghp_embed99",
            "diff_jwt_secret",
        ] {
            assert!(
                !scrubbed.contains(forbidden),
                "leaked {forbidden:?} in {scrubbed:?}"
            );
        }
        assert_eq!(
            scrubbed,
            "<redacted> <redacted> <redacted> <redacted> <redacted>"
        );
        let vs_raw = "SRX-PQC-\u{FE0F}SK1:diff_vs Bea\u{E0100}rer diff_vs_jwt";
        let vs_scrubbed = scrub_k_inv_12(vs_raw, 400);
        for forbidden in ["\u{FE0F}", "\u{E0100}", "diff_vs", "diff_vs_jwt"] {
            assert!(
                !vs_scrubbed.contains(forbidden),
                "leaked {forbidden:?} in {vs_scrubbed:?}"
            );
        }
        assert_eq!(vs_scrubbed, "<redacted> <redacted>");

        let clip_raw = "\u{009B}SRX-PQC-SK1:csi_canary \x1b[AKIA1234567890ABCDEF \x1bSRX-PQC-SK1:esc_canary \x1b[31\nsk_live_csi_newline SRX-PQC-\x1b(BSK1:nf_secret \x1b\nsk_live_bare_esc";
        let clip_scrubbed = scrub_k_inv_12(clip_raw, 400);
        for forbidden in [
            "csi_canary",
            "1234567890ABCDEF",
            "esc_canary",
            "sk_live_csi_newline",
            "nf_secret",
            "sk_live_bare_esc",
        ] {
            assert!(
                !clip_scrubbed.contains(forbidden),
                "leaked {forbidden:?} in {clip_scrubbed:?}"
            );
        }
        assert_eq!(
            clip_scrubbed,
            "<redacted> <redacted> <redacted> <redacted> <redacted> <redacted>"
        );
        let chained = scrub_k_inv_12(
            "SRX-PQC-\rSK1:cr_cli_secret Bea\x1b[31mrer tok_cli_bearer Bearer  multi_cli_tok Bearer\ttab_cli_tok",
            400,
        );
        assert_eq!(chained, "<redacted> <redacted> <redacted> <redacted>");
        Ok(())
    }

    #[test]
    fn temp_dir_guard_creates_private_dir_and_cleans_up() -> Result<(), String> {
        use super::TempDirGuard;

        let path = {
            let guard = TempDirGuard::create()?;
            let meta = fs::symlink_metadata(&guard.path).map_err(|e| e.to_string())?;
            assert!(meta.file_type().is_dir() && !crate::is_symlink_or_reparse(&meta));
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                assert_eq!(meta.permissions().mode() & 0o777, 0o700);
            }
            guard.path.clone()
        };
        assert!(!path.exists());
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn validate_srx_sn_bin_rejects_symlink_and_symlink_ancestor() -> Result<(), String> {
        use std::os::unix::fs::symlink;

        let guard = super::TempDirGuard::create()?;
        let real_dir = guard.path.join("real");
        fs::create_dir_all(&real_dir).map_err(|e| e.to_string())?;
        let bin = real_dir.join("srx-sn");
        fs::write(&bin, b"#!/bin/sh\n").map_err(|e| e.to_string())?;
        let link_bin = guard.path.join("link-srx-sn");
        let link_dir = guard.path.join("link-dir");
        symlink(&bin, &link_bin).map_err(|e| e.to_string())?;
        symlink(&real_dir, &link_dir).map_err(|e| e.to_string())?;

        assert!(super::validate_srx_sn_bin(bin.as_os_str(), "srx-sn").is_ok());
        assert!(super::validate_srx_sn_bin(link_bin.as_os_str(), "srx-sn").is_err());
        assert!(super::validate_srx_sn_bin(link_dir.join("srx-sn").as_os_str(), "srx-sn").is_err());
        Ok(())
    }
}
