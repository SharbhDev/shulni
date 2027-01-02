//! Integration tests for `Verify Lane V2` Phase 2 out-of-process `cvc5` driver.
//!
//! Compiles a tiny pure-Rust mock solver binary (zero `unsafe`, zero env-var races,
//! dispatches mode from executable stem) so tests run deterministically without `cvc5`.

use sn_verify::cvc5::parse_smt2_model;
use sn_verify::{VerifyConfig, VerifyLane, VerifyVerdict, verify_source};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const MOCK_CVC5_SRC: &str = r#"
use std::io::{self, Read, Write};
use std::thread;
use std::time::Duration;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--version") {
        println!("This is cvc5 version 1.2.0-mock");
        return;
    }
    let has_lang = args.iter().any(|a| a == "--lang=smt2");
    let has_seed = args.iter().any(|a| a == "--seed=0");
    let has_rlimit = args.iter().any(|a| a.starts_with("--rlimit="));
    if !has_lang || !has_seed || !has_rlimit {
        eprintln!("missing required deterministic cvc5 flags");
        std::process::exit(2);
    }

    let exe = std::env::current_exe().unwrap_or_default();
    let stem = exe.file_stem().and_then(|s| s.to_str()).unwrap_or("");
    let mut stdin_buf = String::new();
    let _ = io::stdin().read_to_string(&mut stdin_buf);

    match stem {
        "mock_cvc5_unsat" => {
            if stdin_buf.contains("SN_VERIFY_VACUOUS_REQUIRES") {
                println!("sat");
            } else {
                println!("unsat");
            }
        }
        "mock_cvc5_sat_valid" => {
            println!("sat");
            println!("(model");
            println!("  (define-fun i () (_ BitVec 32) (_ bv4 32))");
            println!(")");
        }
        "mock_cvc5_sat_bogus" => {
            println!("sat");
            println!("(model");
            println!("  (define-fun i () (_ BitVec 32) (_ bv0 32))");
            println!(")");
        }
        "mock_cvc5_timeout" => {
            thread::sleep(Duration::from_millis(600));
            println!("unsat");
        }
        "mock_cvc5_spam" => {
            let chunk = "x".repeat(4096);
            let mut out = io::stdout();
            for _ in 0..64 {
                if out.write_all(chunk.as_bytes()).is_err() {
                    break;
                }
            }
        }
        _ => {
            println!("unknown");
        }
    }
}
"#;

static MOCK_BASE_BIN: OnceLock<PathBuf> = OnceLock::new();
static MOCK_COPY_LOCK: Mutex<()> = Mutex::new(());

fn mock_bin_for(stem: &str) -> Result<PathBuf, String> {
    let base = MOCK_BASE_BIN.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!("shulni-mock-cvc5-{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        let src_path = dir.join("mock_cvc5.rs");
        let bin_path = dir.join(format!("mock_cvc5_base{}", std::env::consts::EXE_SUFFIX));
        let _ = fs::write(&src_path, MOCK_CVC5_SRC);
        let status = Command::new("rustc")
            .args(["--edition=2024", "-O"])
            .arg(&src_path)
            .arg("-o")
            .arg(&bin_path)
            .status();
        if status.is_ok_and(|s| s.success()) {
            bin_path
        } else {
            PathBuf::new()
        }
    });
    if base.as_os_str().is_empty() || !base.is_file() {
        return Err("failed compiling pure-Rust mock cvc5 binary".to_owned());
    }
    let dir = base.parent().ok_or_else(|| "missing mock dir".to_owned())?;
    let target = dir.join(format!("{stem}{}", std::env::consts::EXE_SUFFIX));
    let _guard = MOCK_COPY_LOCK
        .lock()
        .map_err(|_| "mock lock poisoned".to_owned())?;
    if !target.is_file() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or(Duration::ZERO)
            .as_nanos();
        let tmp = dir.join(format!("{stem}.{nanos}.tmp"));
        fs::copy(base, &tmp).map_err(|e| format!("failed copying mock binary: {e}"))?;
        fs::rename(&tmp, &target).map_err(|e| format!("failed renaming mock binary: {e}"))?;
    }
    Ok(target)
}

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(tag: &str) -> Result<Self, String> {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or(Duration::ZERO)
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "shulni-sn-verify-v2-cvc5-{tag}-{}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&path).map_err(|e| e.to_string())?;
        Ok(Self { path })
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

#[test]
fn parses_smt2_model_values() {
    let model = "\
sat
(model
  (define-fun a () (_ BitVec 32) (_ bv42 32))
  (define-fun b () (_ BitVec 8) #xfe)
  (define-fun c () (_ BitVec 4) #b1010)
  (define-fun d () Bool true)
  (define-fun e () Bool false)
  (define-fun f () (_ BitVec 32) (bvneg (_ bv1 32)))
)
";
    let parsed = parse_smt2_model(model);
    assert_eq!(parsed.get("a"), Some(&42));
    assert_eq!(parsed.get("b"), Some(&0xfe));
    assert_eq!(parsed.get("c"), Some(&0b1010));
    assert_eq!(parsed.get("d"), Some(&1));
    assert_eq!(parsed.get("e"), Some(&0));
    assert_eq!(parsed.get("f"), Some(&-1));
}

#[test]
fn v2_missing_cvc5_degrades_gracefully_to_unavailable_while_keeping_v1_proved() -> Result<(), String>
{
    let src = "\
pub fn ok_fn(a: [U64; 4], i: U32) -> U64 ! {} requires i < 4 {
    a[i]
}

fn mystery(x: U32) -> U32 {
    x + 1
}

pub fn unk_fn(x: U32) -> U32 ! {} ensures result > 0 {
    mystery(x)
}
";
    let tmp = TempDir::new("missing")?;
    let cfg = VerifyConfig {
        lane: VerifyLane::V2,
        cvc5_path: Some(tmp.path.join("does-not-exist-cvc5")),
        cache_dir: Some(tmp.path.join("cache")),
        ..VerifyConfig::default()
    };
    let report = verify_source("missing.sn", src, &cfg).map_err(|d| format!("{d:?}"))?;
    let ok_f = report.find_fn("ok_fn").ok_or("missing ok_fn")?;
    assert_eq!(ok_f.verdict, VerifyVerdict::Proved);
    let unk_f = report.find_fn("unk_fn").ok_or("missing unk_fn")?;
    assert_eq!(unk_f.verdict, VerifyVerdict::Unavailable);
    assert!(unk_f.to_jsonl().contains("\"lane\":\"v2\""));
    assert!(unk_f.to_jsonl().contains("\"verdict\":\"unavailable\""));
    Ok(())
}

#[test]
fn v2_unsat_upgrades_unknown_to_proved_and_isolates_v2_cache() -> Result<(), String> {
    let mock = mock_bin_for("mock_cvc5_unsat")?;
    let tmp = TempDir::new("unsat")?;
    let cache_dir = tmp.path.join("cache");
    let src = "\
pub struct Buf4 {
    len: U32,
    data: [U64; 4],
}

pub fn unk_fn(b: &Buf4, i: U32) -> U64 ! {} requires i < b.len {
    b.data[i]
}
";
    // First populate V1 cache.
    let v1_cfg = VerifyConfig {
        lane: VerifyLane::V1,
        cache_dir: Some(cache_dir.clone()),
        ..VerifyConfig::default()
    };
    let r_v1 = verify_source("c.sn", src, &v1_cfg).map_err(|d| format!("{d:?}"))?;
    let u_v1 = r_v1.find_fn("unk_fn").ok_or("missing unk_fn")?;
    assert_eq!(u_v1.verdict, VerifyVerdict::Unknown);

    // Run V2 with mock unsat solver (must miss V1 cache and write `.v2`).
    let v2_cfg = VerifyConfig {
        lane: VerifyLane::V2,
        cvc5_path: Some(mock.clone()),
        cache_dir: Some(cache_dir.clone()),
        rlimit: 50_000,
        timeout_ms: 5_000,
        ..VerifyConfig::default()
    };
    let r_v2a = verify_source("c.sn", src, &v2_cfg).map_err(|d| format!("{d:?}"))?;
    let u_v2a = r_v2a.find_fn("unk_fn").ok_or("missing unk_fn")?;
    assert!(!u_v2a.cache_hit);
    assert_eq!(u_v2a.verdict, VerifyVerdict::Proved, "got {u_v2a:#?}");
    assert_eq!(u_v2a.solver_rlimit, 50_000);

    // Second V2 run with same rlimit hits `.v2` cache.
    let r_v2b = verify_source("c.sn", src, &v2_cfg).map_err(|d| format!("{d:?}"))?;
    let u_v2b = r_v2b.find_fn("unk_fn").ok_or("missing unk_fn")?;
    assert!(u_v2b.cache_hit);
    assert_eq!(u_v2b.verdict, VerifyVerdict::Proved);

    // Changing rlimit invalidates `.v2` key.
    let v2_cfg_r2 = VerifyConfig {
        rlimit: 80_000,
        ..v2_cfg
    };
    let r_v2c = verify_source("c.sn", src, &v2_cfg_r2).map_err(|d| format!("{d:?}"))?;
    let u_v2c = r_v2c.find_fn("unk_fn").ok_or("missing unk_fn")?;
    assert!(!u_v2c.cache_hit);
    assert_eq!(u_v2c.verdict, VerifyVerdict::Proved);

    // Confirm both `.v1` and `.v2` cache files exist separately.
    let exts: Vec<String> = fs::read_dir(&cache_dir)
        .map_err(|e| e.to_string())?
        .filter_map(|e| {
            e.ok().and_then(|de| {
                de.path()
                    .extension()
                    .and_then(|x| x.to_str())
                    .map(str::to_owned)
            })
        })
        .collect();
    assert!(exts.iter().any(|e| e == "v1"), "missing .v1 in {exts:?}");
    assert!(exts.iter().any(|e| e == "v2"), "missing .v2 in {exts:?}");
    Ok(())
}

#[test]
fn v2_sat_replays_through_falsify_and_rejects_unreplayable_models() -> Result<(), String> {
    let mock_valid = mock_bin_for("mock_cvc5_sat_valid")?;
    let mock_bogus = mock_bin_for("mock_cvc5_sat_bogus")?;
    let src = "\
pub struct Buf4 {
    len: U32,
    data: [U64; 4],
}

pub fn check_arr(b: &Buf4, i: U32) -> U64 ! {} requires i < b.len {
    b.data[i]
}
";
    // Direct replay helper test on a plain-value function where V1 cannot prove due to loop/opaque.
    let replay_src = "\
fn passthrough(x: U32) -> U32 {
    x
}

pub fn idx_via_opaque(a: [U64; 4], i: U32) -> U64 ! {} {
    let k = passthrough(i)
    a[k]
}
";
    let cfg_valid = VerifyConfig {
        lane: VerifyLane::V2,
        cvc5_path: Some(mock_valid),
        ..VerifyConfig::default()
    };
    let rep_valid =
        verify_source("rep.sn", replay_src, &cfg_valid).map_err(|d| format!("{d:?}"))?;
    let fn_valid = rep_valid
        .find_fn("idx_via_opaque")
        .ok_or("missing idx_via_opaque")?;
    // `falsify.rs` itself cannot call `passthrough`, so even a sat model for an opaque callee
    // must NOT be falsely labeled `Refuted` unless concrete replay succeeds.
    assert_ne!(fn_valid.verdict, VerifyVerdict::Proved);

    // On a function with an unreplayable bogus model (`i=0`), verdict stays `Unknown`.
    let cfg_bogus = VerifyConfig {
        lane: VerifyLane::V2,
        cvc5_path: Some(mock_bogus),
        ..VerifyConfig::default()
    };
    let rep_bogus = verify_source("buf.sn", src, &cfg_bogus).map_err(|d| format!("{d:?}"))?;
    let fn_bogus = rep_bogus.find_fn("check_arr").ok_or("missing check_arr")?;
    assert_eq!(
        fn_bogus.verdict,
        VerifyVerdict::Unknown,
        "got {fn_bogus:#?}"
    );

    // Directly confirm `replay_smt_model` reproduces `index=4` when model has `i=4`.
    let direct_src = "pub fn direct_idx(a: [U64; 4], i: U32) -> U64 ! {} {\n    a[i]\n}\n";
    let module = srx_sn::check_source_with_profile("direct.sn", direct_src, Default::default())
        .map_err(|d| format!("{d:?}"))?;
    let func = &module.functions[0];
    let mut model = std::collections::BTreeMap::new();
    model.insert("i".to_owned(), 4);
    let hit = sn_verify::falsify::replay_smt_model(
        &module,
        func,
        &std::collections::BTreeMap::new(),
        &model,
    );
    assert!(hit.is_some(), "expected concrete replay hit for i=4");
    assert!(
        hit.is_some_and(|h| h.cex.contains("index=4")),
        "expected index=4 in replay counterexample"
    );

    let mut bogus_model = std::collections::BTreeMap::new();
    bogus_model.insert("i".to_owned(), 0);
    let no_hit = sn_verify::falsify::replay_smt_model(
        &module,
        func,
        &std::collections::BTreeMap::new(),
        &bogus_model,
    );
    assert!(no_hit.is_none(), "expected no fault for in-bounds i=0");
    Ok(())
}

#[test]
fn v2_timeout_and_stdout_cap_and_sn_inv_01_secret_skip() -> Result<(), String> {
    let mock_timeout = mock_bin_for("mock_cvc5_timeout")?;
    let mock_spam = mock_bin_for("mock_cvc5_spam")?;
    let src = "\
@crypto_leaf
pub fn leaf_fn(x: U64, y: U64) -> U64 ! {} {
    x / y
}

fn mystery(x: U32) -> U32 {
    x + 1
}

pub fn unk_fn(x: U32) -> U32 ! {} ensures result > 0 {
    mystery(x)
}
";
    let start = Instant::now();
    let cfg_timeout = VerifyConfig {
        lane: VerifyLane::V2,
        cvc5_path: Some(mock_timeout),
        timeout_ms: 80,
        ..VerifyConfig::default()
    };
    let rep_t = verify_source("t.sn", src, &cfg_timeout).map_err(|d| format!("{d:?}"))?;
    assert!(
        start.elapsed() < Duration::from_millis(500),
        "expected solver timeout kill well under 500ms, took {:?}",
        start.elapsed()
    );
    assert_eq!(
        rep_t.find_fn("leaf_fn").map(|f| f.verdict),
        Some(VerifyVerdict::Unsupported)
    );
    assert_eq!(
        rep_t.find_fn("unk_fn").map(|f| f.verdict),
        Some(VerifyVerdict::Unknown)
    );

    let cfg_spam = VerifyConfig {
        lane: VerifyLane::V2,
        cvc5_path: Some(mock_spam),
        timeout_ms: 1_000,
        ..VerifyConfig::default()
    };
    let rep_s = verify_source("s.sn", src, &cfg_spam).map_err(|d| format!("{d:?}"))?;
    assert_eq!(
        rep_s.find_fn("unk_fn").map(|f| f.verdict),
        Some(VerifyVerdict::Unknown)
    );
    Ok(())
}

#[test]
fn v2_cli_jsonl_emits_lane_and_solver_rlimit() -> Result<(), String> {
    let mock = mock_bin_for("mock_cvc5_unsat")?;
    let bin = env!("CARGO_BIN_EXE_sn-verify");
    let tmp = TempDir::new("cli")?;
    let sample = tmp.path.join("sample.sn");
    fs::write(
        &sample,
        "pub struct Buf4 {\n    len: U32,\n    data: [U64; 4],\n}\npub fn unk_fn(b: &Buf4, i: U32) -> U64 ! {} requires i < b.len {\n    b.data[i]\n}\n",
    )
    .map_err(|e| e.to_string())?;
    let out = Command::new(bin)
        .args(["check"])
        .arg(&sample)
        .args(["--lane=v2", "--cvc5"])
        .arg(&mock)
        .args(["--rlimit", "50000", "--json"])
        .output()
        .map_err(|e| format!("failed spawning sn-verify v2: {e}"))?;
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("\"lane\":\"v2\",\"solver_rlimit\":50000"),
        "got: {stdout}"
    );
    assert!(stdout.contains("\"verdict\":\"proved\""), "got: {stdout}");
    let _ = Path::new(&sample);
    Ok(())
}

#[test]
fn v2_does_not_prove_when_one_return_path_is_skipped() -> Result<(), String> {
    let mock = mock_bin_for("mock_cvc5_unsat")?;
    let src = "\
pub struct BoxVal {
    val: U32,
}

pub fn partial_ensures(flag: Bool, b: BoxVal) -> U32 ! {} ensures (b.val ^ b.val) == 0 {
    if flag {
        return 1
    } else {
        let b: U32 = 1
        return 1
    }
}
";
    let cfg = VerifyConfig {
        lane: VerifyLane::V2,
        cvc5_path: Some(mock),
        ..VerifyConfig::default()
    };
    let rep = verify_source("partial_path.sn", src, &cfg).map_err(|d| format!("{d:?}"))?;
    let fn_rep = rep
        .find_fn("partial_ensures")
        .ok_or("missing partial_ensures")?;
    assert_eq!(
        fn_rep.verdict,
        VerifyVerdict::Unknown,
        "must not prove ensures when one return path was skipped by SMT emitter: {fn_rep:#?}"
    );
    Ok(())
}

fn detect_live_solver() -> Option<PathBuf> {
    for bin in ["cvc5", "z3"] {
        if Command::new(bin)
            .arg("--version")
            .output()
            .is_ok_and(|o| o.status.success())
        {
            return Some(PathBuf::from(bin));
        }
    }
    None
}

#[test]
fn v2_live_solver_proves_bitwise_and_refutes_deep_xor_via_model_replay() -> Result<(), String> {
    let Some(solver) = detect_live_solver() else {
        return Ok(());
    };
    let src = "\
pub fn div_or_one(x: U64) -> U64 ! {} {
    10 / (x | 1)
}

pub fn xor_trap(x: U32) -> U32 ! {} {
    if (x ^ 4919) == 16962 {
        return 10 / 0
    }
    0
}

pub fn u8_add_gt_255(x: U8) -> U64 ! {} requires x == 255 {
    let x64: U64 = x
    if x64 + 1 > 255 {
        return 10 / 0
    }
    0
}
";
    let v1_rep = verify_source("live_v1.sn", src, &VerifyConfig::default())
        .map_err(|d| format!("v1 check failed: {d:?}"))?;
    assert_eq!(
        v1_rep.find_fn("div_or_one").map(|f| f.verdict),
        Some(VerifyVerdict::Unknown),
        "expected V1 to leave div_or_one unknown"
    );
    assert_eq!(
        v1_rep.find_fn("xor_trap").map(|f| f.verdict),
        Some(VerifyVerdict::Unknown),
        "expected V1 to leave xor_trap unknown"
    );

    let cfg_v2 = VerifyConfig {
        lane: VerifyLane::V2,
        cvc5_path: Some(solver),
        ..VerifyConfig::default()
    };
    let v2_rep =
        verify_source("live_v2.sn", src, &cfg_v2).map_err(|d| format!("v2 check failed: {d:?}"))?;

    let div_or = v2_rep.find_fn("div_or_one").ok_or("missing div_or_one")?;
    assert_eq!(
        div_or.verdict,
        VerifyVerdict::Proved,
        "expected live solver to prove div_or_one, got {div_or:#?}"
    );

    let xor_fn = v2_rep.find_fn("xor_trap").ok_or("missing xor_trap")?;
    assert_eq!(
        xor_fn.verdict,
        VerifyVerdict::Refuted,
        "expected live solver + replay to refute xor_trap, got {xor_fn:#?}"
    );
    assert!(
        xor_fn.cex.contains("OBL_DIV") && xor_fn.cex.contains("x=20853"),
        "expected OBL_DIV at x=20853 in cex, got {}",
        xor_fn.cex
    );

    let u8_add = v2_rep
        .find_fn("u8_add_gt_255")
        .ok_or("missing u8_add_gt_255")?;
    assert_eq!(
        u8_add.verdict,
        VerifyVerdict::Refuted,
        "expected u8_add_gt_255 refuted (64-bit promotion), got {u8_add:#?}"
    );
    Ok(())
}

#[test]
fn v2_live_solver_validates_all_four_stdlib_packages_unsat() -> Result<(), String> {
    let Some(solver) = detect_live_solver() else {
        return Ok(());
    };
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut total_obligations = 0usize;
    for rel in [
        "stdlib/sn-base/sn.toml",
        "stdlib/sn-sys/sn.toml",
        "stdlib/prangri-core/sn.toml",
        "stdlib/sharbh-core/sn.toml",
    ] {
        let manifest = root.join(rel);
        let report =
            sn_verify::emit_package_smt2(&manifest, srx_sn::ir::TargetProfile::default(), false)
                .map_err(|d| format!("emit_package_smt2 failed for {rel}: {d:?}"))?;
        assert_eq!(
            report.skipped_unsupported_obligations, 0,
            "unexpected skipped obligations in {rel}"
        );
        for obl in &report.obligations {
            total_obligations += 1;
            let ans = sn_verify::cvc5::run_smt2_query(
                &solver,
                &obl.script,
                sn_verify::DEFAULT_RLIMIT,
                sn_verify::DEFAULT_TIMEOUT_MS,
            );
            assert_eq!(
                ans,
                sn_verify::SolverAnswer::Unsat,
                "stdlib obligation {rel}:{} ({}) did not return Unsat: {ans:?}\n{}",
                obl.fn_name,
                obl.filename,
                obl.script
            );
        }
    }
    assert!(
        total_obligations >= 150,
        "expected >= 150 stdlib QF_BV obligations, got {total_obligations}"
    );
    Ok(())
}

#[test]
fn v2_strict_no_trap_fails_when_solver_unavailable_on_unproved_no_trap() -> Result<(), String> {
    let src = "\
@no_trap
@trusted_extern
extern fn ext_u64(x: U64) -> U64 ! {}

@no_trap
pub fn nt_unk(x: U64) -> U64 ! {} ensures result < 10 {
    ext_u64(x)
}
";
    let tmp = TempDir::new("strict-unavail")?;
    let sample = tmp.path.join("nt_unk.sn");
    fs::write(&sample, src).map_err(|e| e.to_string())?;
    let missing = tmp.path.join("no-cvc5-here");

    let cfg = VerifyConfig {
        lane: VerifyLane::V2,
        cvc5_path: Some(missing.clone()),
        strict_no_trap: true,
        ..VerifyConfig::default()
    };
    let rep = verify_source("nt_unk.sn", src, &cfg).map_err(|d| format!("{d:?}"))?;
    let fn_rep = rep.find_fn("nt_unk").ok_or("missing nt_unk")?;
    assert_eq!(fn_rep.verdict, VerifyVerdict::Unavailable);
    assert!(
        rep.has_strict_no_trap_failure(),
        "expected strict-no-trap failure when @no_trap function is unavailable"
    );

    let bin = env!("CARGO_BIN_EXE_sn-verify");
    let out = Command::new(bin)
        .args(["check"])
        .arg(&sample)
        .args(["--lane=v2", "--cvc5"])
        .arg(&missing)
        .arg("--strict-no-trap")
        .output()
        .map_err(|e| format!("failed spawning sn-verify: {e}"))?;
    assert_eq!(
        out.status.code(),
        Some(1),
        "expected exit 1 for unavailable @no_trap under --strict-no-trap: stdout={} stderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    Ok(())
}

#[test]
fn v2_live_solver_soundness_for_while_break_if_expr_and_let_shadow() -> Result<(), String> {
    let Some(solver) = detect_live_solver() else {
        return Ok(());
    };
    let src = "\
extern fn ext_opq(a: U32) -> U32 ! {}

pub fn while_break_trap() -> U32 ! {} {
    let i: U32 = 0
    while i < 10 {
        break
    }
    if i < 10 {
        return 10 / 0
    }
    0
}

pub fn if_expr_mutates_divisor(flag: Bool) -> U32 ! {} {
    let x: U32 = 1
    let _v = if flag {
        x = 0
        1
    } else {
        2
    }
    10 / x
}

pub fn let_shadow_opaque(flag: Bool, y: U32) -> U32 ! {} {
    let x: U32 = 1
    if flag {
        let x = ext_opq(y)
        return 10 / x
    }
    10 / x
}
";
    let cfg = VerifyConfig {
        lane: VerifyLane::V2,
        cvc5_path: Some(solver.clone()),
        ..VerifyConfig::default()
    };
    let rep = verify_source("cf_sound.sn", src, &cfg).map_err(|d| format!("{d:?}"))?;

    for name in [
        "while_break_trap",
        "if_expr_mutates_divisor",
        "let_shadow_opaque",
    ] {
        let fn_rep = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_ne!(
            fn_rep.verdict,
            VerifyVerdict::Proved,
            "SOUNDNESS BUG: V2 proved {name}: {fn_rep:#?}"
        );
    }

    let smt = sn_verify::emit_source_smt2(
        "cf_sound.sn",
        src,
        srx_sn::ir::TargetProfile::default(),
        false,
    )
    .map_err(|d| format!("smt2 emit failed: {d:?}"))?;
    for name in [
        "while_break_trap",
        "if_expr_mutates_divisor",
        "let_shadow_opaque",
    ] {
        let answers: Vec<_> = smt
            .obligations
            .iter()
            .filter(|o| o.fn_name == name)
            .map(|o| {
                sn_verify::cvc5::run_smt2_query(
                    &solver,
                    &o.script,
                    sn_verify::DEFAULT_RLIMIT,
                    sn_verify::DEFAULT_TIMEOUT_MS,
                )
            })
            .collect();
        assert!(!answers.is_empty(), "expected SMT queries for {name}");
        assert!(
            !answers.iter().all(|a| *a == sn_verify::SolverAnswer::Unsat),
            "SOUNDNESS BUG: live solver returned Unsat for all queries of {name}: {answers:?}"
        );
    }
    Ok(())
}

#[test]
fn v2_live_solver_signed_for_range_and_match_shadow_soundness() -> Result<(), String> {
    let Some(solver) = detect_live_solver() else {
        return Ok(());
    };
    let src = "\
pub fn signed_for_trap() -> I64 ! {} {
    for i in -5..5 {
        return 10 / 0
    }
    0
}

pub fn match_shadow(r: Result<U32, U32>) -> U32 ! {} {
    let x: U32 = 1
    match r {
        Ok(x) => 10 / x,
        Err(_) => 0,
    }
}
";
    let cfg = VerifyConfig {
        lane: VerifyLane::V2,
        cvc5_path: Some(solver.clone()),
        ..VerifyConfig::default()
    };
    let rep = verify_source("for_match_v2.sn", src, &cfg).map_err(|d| format!("{d:?}"))?;

    for name in ["signed_for_trap", "match_shadow"] {
        let fn_rep = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_ne!(
            fn_rep.verdict,
            VerifyVerdict::Proved,
            "SOUNDNESS BUG: V2 proved {name}: {fn_rep:#?}"
        );
    }

    let smt = sn_verify::emit_source_smt2(
        "for_match_v2.sn",
        src,
        srx_sn::ir::TargetProfile::default(),
        false,
    )
    .map_err(|d| format!("smt2 emit failed: {d:?}"))?;

    let for_obls: Vec<_> = smt
        .obligations
        .iter()
        .filter(|o| o.fn_name == "signed_for_trap")
        .collect();
    assert!(
        !for_obls.is_empty(),
        "expected SMT queries for signed_for_trap"
    );
    assert!(
        for_obls
            .iter()
            .all(|o| o.script.contains("bvsge") && o.script.contains("bvslt")),
        "expected signed bvsge/bvslt bounds in signed_for_trap SMT2: {for_obls:#?}"
    );

    let match_obls: Vec<_> = smt
        .obligations
        .iter()
        .filter(|o| o.fn_name == "match_shadow")
        .collect();
    assert!(
        !match_obls.is_empty(),
        "expected SMT queries for match_shadow"
    );
    assert!(
        match_obls.iter().all(|o| o.script.contains("x__v1")),
        "expected fresh symbol for shadowed match binding in match_shadow SMT2: {match_obls:#?}"
    );

    for (name, obls) in [("signed_for_trap", for_obls), ("match_shadow", match_obls)] {
        let answers: Vec<_> = obls
            .iter()
            .map(|o| {
                sn_verify::cvc5::run_smt2_query(
                    &solver,
                    &o.script,
                    sn_verify::DEFAULT_RLIMIT,
                    sn_verify::DEFAULT_TIMEOUT_MS,
                )
            })
            .collect();
        assert!(
            answers
                .iter()
                .any(|a| matches!(a, sn_verify::SolverAnswer::Sat(_))),
            "expected Sat from live solver for {name}, got {answers:?}"
        );
    }
    Ok(())
}

#[test]
fn v2_live_solver_if_block_let_shadow_soundness() -> Result<(), String> {
    let Some(solver) = detect_live_solver() else {
        return Ok(());
    };
    let src = "\
pub fn if_shadow_escape(flag: Bool, a: U32) -> U32 ! {} {
    let x: U32 = a
    if flag {
        let x: U32 = 1
    } else {
        return 0
    }
    10 / x
}

pub fn if_mutate_then_shadow(flag: Bool) -> U32 ! {} {
    let x: U32 = 5
    if flag {
        x = 0
        let x: U32 = 1
    } else {
        return 0
    }
    10 / x
}
";
    let cfg = VerifyConfig {
        lane: VerifyLane::V2,
        cvc5_path: Some(solver.clone()),
        ..VerifyConfig::default()
    };
    let rep = verify_source("if_shadow_v2.sn", src, &cfg).map_err(|d| format!("{d:?}"))?;

    for name in ["if_shadow_escape", "if_mutate_then_shadow"] {
        let fn_rep = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_ne!(
            fn_rep.verdict,
            VerifyVerdict::Proved,
            "SOUNDNESS BUG: V2 proved {name}: {fn_rep:#?}"
        );
    }

    let smt = sn_verify::emit_source_smt2(
        "if_shadow_v2.sn",
        src,
        srx_sn::ir::TargetProfile::default(),
        false,
    )
    .map_err(|d| format!("smt2 emit failed: {d:?}"))?;

    for name in ["if_shadow_escape", "if_mutate_then_shadow"] {
        let obls: Vec<_> = smt
            .obligations
            .iter()
            .filter(|o| o.fn_name == name)
            .collect();
        assert!(!obls.is_empty(), "expected SMT queries for {name}");
        let answers: Vec<_> = obls
            .iter()
            .map(|o| {
                sn_verify::cvc5::run_smt2_query(
                    &solver,
                    &o.script,
                    sn_verify::DEFAULT_RLIMIT,
                    sn_verify::DEFAULT_TIMEOUT_MS,
                )
            })
            .collect();
        assert!(
            answers
                .iter()
                .any(|a| matches!(a, sn_verify::SolverAnswer::Sat(_))),
            "expected Sat from live solver for {name}, got {answers:?}"
        );
    }
    Ok(())
}

#[test]
fn v2_live_solver_bitnot_u8_and_u64_soundness() -> Result<(), String> {
    let Some(solver) = detect_live_solver() else {
        return Ok(());
    };
    let src = "\
pub fn bitnot_u8_gt_255_trap(x: U8) -> U64 ! {} {
    if ~x > 255 {
        return 10 / 0
    }
    0
}

pub fn bitnot_u8_eq_255_trap(x: U8) -> U64 ! {} {
    if ~x == 255 {
        return 10 / 0
    }
    0
}

pub fn bitnot_u8_eq_zero_trap(x: U8) -> U64 ! {} requires x == 254 {
    if ~x == 0 {
        return 0
    }
    return 10 / 0
}

pub fn bitnot_u64_not_negative(x: U64) -> U64 ! {} {
    if (~x) < 0 {
        return 10 / 0
    }
    0
}
";
    let cfg = VerifyConfig {
        lane: VerifyLane::V2,
        cvc5_path: Some(solver.clone()),
        ..VerifyConfig::default()
    };
    let rep = verify_source("bitnot_v2.sn", src, &cfg).map_err(|d| format!("{d:?}"))?;

    let gt = rep
        .find_fn("bitnot_u8_gt_255_trap")
        .ok_or("missing bitnot_u8_gt_255_trap")?;
    assert_eq!(
        gt.verdict,
        VerifyVerdict::Proved,
        "`~x` is a `U8`, so it cannot exceed 255: {gt:#?}"
    );
    for name in ["bitnot_u8_eq_255_trap", "bitnot_u8_eq_zero_trap"] {
        let fn_rep = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            fn_rep.verdict,
            VerifyVerdict::Refuted,
            "expected V2 to refute {name}: {fn_rep:#?}"
        );
    }
    let u64_nn = rep
        .find_fn("bitnot_u64_not_negative")
        .ok_or("missing bitnot_u64_not_negative")?;
    assert_eq!(
        u64_nn.verdict,
        VerifyVerdict::Proved,
        "expected V2 to prove bitnot_u64_not_negative: {u64_nn:#?}"
    );

    let smt = sn_verify::emit_source_smt2(
        "bitnot_v2.sn",
        src,
        srx_sn::ir::TargetProfile::default(),
        false,
    )
    .map_err(|d| format!("smt2 emit failed: {d:?}"))?;

    let gt_obls: Vec<_> = smt
        .obligations
        .iter()
        .filter(|o| o.fn_name == "bitnot_u8_gt_255_trap")
        .collect();
    assert!(
        !gt_obls.is_empty(),
        "expected SMT queries for bitnot_u8_gt_255_trap"
    );
    assert!(
        gt_obls
            .iter()
            .all(|o| o.script.contains("zero_extend 56") && o.script.contains("bvnot")),
        "expected zero_extend 56 + bvnot in bitnot_u8_gt_255_trap SMT2: {gt_obls:#?}"
    );

    for name in ["bitnot_u8_eq_255_trap", "bitnot_u8_eq_zero_trap"] {
        let obls: Vec<_> = smt
            .obligations
            .iter()
            .filter(|o| o.fn_name == name)
            .collect();
        assert!(!obls.is_empty(), "expected SMT queries for {name}");
        let answers: Vec<_> = obls
            .iter()
            .map(|o| {
                sn_verify::cvc5::run_smt2_query(
                    &solver,
                    &o.script,
                    sn_verify::DEFAULT_RLIMIT,
                    sn_verify::DEFAULT_TIMEOUT_MS,
                )
            })
            .collect();
        assert!(
            answers
                .iter()
                .any(|a| matches!(a, sn_verify::SolverAnswer::Sat(_))),
            "expected Sat from live solver for {name}, got {answers:?}"
        );
    }

    let nn_obls: Vec<_> = smt
        .obligations
        .iter()
        .filter(|o| o.fn_name == "bitnot_u64_not_negative")
        .collect();
    assert!(
        !nn_obls.is_empty(),
        "expected SMT queries for bitnot_u64_not_negative"
    );
    assert!(
        nn_obls.iter().all(|o| {
            sn_verify::cvc5::run_smt2_query(
                &solver,
                &o.script,
                sn_verify::DEFAULT_RLIMIT,
                sn_verify::DEFAULT_TIMEOUT_MS,
            ) == sn_verify::SolverAnswer::Unsat
        }),
        "expected Unsat from live solver for bitnot_u64_not_negative"
    );
    Ok(())
}

#[test]
fn v2_live_solver_shift_width_and_result_shadow_soundness() -> Result<(), String> {
    let Some(solver) = detect_live_solver() else {
        return Ok(());
    };
    let src = "\
extern fn make_u8() -> U8 ! {}
extern fn ext_u32(a: U32) -> U32 ! {}

pub struct BoxU8 {
    x: U8,
}

pub fn ext_u8_shift_trap() -> U64 ! {} {
    make_u8() << 8
}

pub fn div_const_shift_trap(a: U8) -> U64 ! {} {
    let m = a / 2
    m << 32
}

pub fn local_struct_u8_shift_trap() -> U64 ! {} {
    let b: BoxU8 = BoxU8 { x: 1 }
    b.x << 8
}

pub fn local_result_shadow_ensures(x: U32) -> U32 ! {} ensures result >= 5 {
    let result: U32 = 10
    return ext_u32(x)
}
";
    let cfg = VerifyConfig {
        lane: VerifyLane::V2,
        cvc5_path: Some(solver.clone()),
        ..VerifyConfig::default()
    };
    let rep = verify_source("shift_result_v2.sn", src, &cfg).map_err(|d| format!("{d:?}"))?;

    for name in ["div_const_shift_trap", "local_struct_u8_shift_trap"] {
        let fn_rep = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            fn_rep.verdict,
            VerifyVerdict::Refuted,
            "expected V2 to refute {name}: {fn_rep:#?}"
        );
    }
    for name in ["ext_u8_shift_trap", "local_result_shadow_ensures"] {
        let fn_rep = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            fn_rep.verdict,
            VerifyVerdict::Unknown,
            "expected V2 to keep {name} unknown: {fn_rep:#?}"
        );
    }

    let smt = sn_verify::emit_source_smt2(
        "shift_result_v2.sn",
        src,
        srx_sn::ir::TargetProfile::default(),
        false,
    )
    .map_err(|d| format!("smt2 emit failed: {d:?}"))?;
    let res_obl = smt
        .obligations
        .iter()
        .find(|o| {
            o.fn_name == "local_result_shadow_ensures"
                && o.kind == sn_verify::ObligationKind::Ensures
        })
        .ok_or("expected Ensures obligation for local_result_shadow_ensures")?;
    assert!(
        res_obl
            .script
            .contains("(assert (= sn_result__v0 (_ bv10 32)))")
            && res_obl
                .script
                .contains("(assert (not (bvuge sn_result__v1 (_ bv5 32))))"),
        "ensures query must check fresh unconstrained sn_result__v1, not shadowed sn_result__v0=10:\n{}",
        res_obl.script
    );
    assert!(
        matches!(
            sn_verify::cvc5::run_smt2_query(&solver, &res_obl.script, 100_000, 5_000),
            sn_verify::cvc5::SolverAnswer::Sat(_)
        ),
        "expected SAT for unconstrained result in local_result_shadow_ensures:\n{}",
        res_obl.script
    );

    for name in [
        "ext_u8_shift_trap",
        "div_const_shift_trap",
        "local_struct_u8_shift_trap",
    ] {
        let obls: Vec<_> = smt
            .obligations
            .iter()
            .filter(|o| o.fn_name == name)
            .collect();
        assert!(!obls.is_empty(), "expected SMT queries for {name}");
        let answers: Vec<_> = obls
            .iter()
            .map(|o| {
                sn_verify::cvc5::run_smt2_query(
                    &solver,
                    &o.script,
                    sn_verify::DEFAULT_RLIMIT,
                    sn_verify::DEFAULT_TIMEOUT_MS,
                )
            })
            .collect();
        assert!(
            answers
                .iter()
                .any(|a| matches!(a, sn_verify::SolverAnswer::Sat(_))),
            "expected Sat from live solver for {name}, got {answers:?}"
        );
    }
    Ok(())
}

#[test]
fn v2_live_solver_signedness_mul_mixed_div_and_2d_matrix() -> Result<(), String> {
    let Some(solver) = detect_live_solver() else {
        return Ok(());
    };
    let src = "\
pub fn signed_array_elem_add_div(a: [I64; 4]) -> I64 ! {} {
    100 / (((a[0] + 1) / 2) + 1)
}

pub fn u64_max_mul_wrap_div() -> U64 ! {} {
    let m: U64 = wrap_mul(18446744073709551615, 18446744073709551615)
    100 / wrap_sub(m, 1)
}

pub fn mixed_u64_i64_div_zero(u: U64, s: I64) -> I64 ! {} {
    if u >= 10 && s == 2 {
        return 100 / (as_i64_wrap(u) / s)
    }
    0
}

pub fn mixed_u64_div_neg_one_min(u: U64, s: I64) -> I64 ! {} {
    if s == -1 {
        return as_i64_wrap(u) / s
    }
    0
}

pub fn mixed_i64_min_div_u64_max(s: I64, u: U64) -> I64 ! {} {
    if u > 0 {
        return s / as_i64_wrap(u)
    }
    0
}

pub fn matrix_2d_guarded(m: [[U64; 4]; 8], i: U32, j: U32) -> U64 ! {} requires i < 8 && j < 4 {
    m[i][j]
}

pub fn matrix_2d_unguarded_inner(m: [[U64; 4]; 8], i: U32, j: U32) -> U64 ! {} requires i < 8 {
    m[i][j]
}
";
    let smt = sn_verify::emit_source_smt2(
        "v2_9_soundness.sn",
        src,
        srx_sn::ir::TargetProfile::default(),
        false,
    )
    .map_err(|d| format!("smt2 emit failed: {d:?}"))?;
    assert_eq!(
        smt.skipped_unsupported_obligations, 0,
        "expected 0 skipped obligations, got {}",
        smt.skipped_unsupported_obligations
    );

    let mat_ok: Vec<_> = smt
        .obligations
        .iter()
        .filter(|o| o.fn_name == "matrix_2d_guarded")
        .collect();
    assert_eq!(
        mat_ok.len(),
        2,
        "expected 2 bounds queries for matrix_2d_guarded"
    );
    for o in &mat_ok {
        let ans = sn_verify::cvc5::run_smt2_query(
            &solver,
            &o.script,
            sn_verify::DEFAULT_RLIMIT,
            sn_verify::DEFAULT_TIMEOUT_MS,
        );
        assert_eq!(
            ans,
            sn_verify::SolverAnswer::Unsat,
            "expected Unsat for matrix_2d_guarded query, got {ans:?}\n{}",
            o.script
        );
    }

    for name in [
        "signed_array_elem_add_div",
        "u64_max_mul_wrap_div",
        "mixed_u64_i64_div_zero",
        "mixed_u64_div_neg_one_min",
        "mixed_i64_min_div_u64_max",
        "matrix_2d_unguarded_inner",
    ] {
        let obls: Vec<_> = smt
            .obligations
            .iter()
            .filter(|o| o.fn_name == name)
            .collect();
        assert!(!obls.is_empty(), "expected SMT queries for {name}");
        let answers: Vec<_> = obls
            .iter()
            .map(|o| {
                sn_verify::cvc5::run_smt2_query(
                    &solver,
                    &o.script,
                    sn_verify::DEFAULT_RLIMIT,
                    sn_verify::DEFAULT_TIMEOUT_MS,
                )
            })
            .collect();
        assert!(
            answers
                .iter()
                .any(|a| matches!(a, sn_verify::SolverAnswer::Sat(_))),
            "expected Sat from live solver for {name}, got {answers:?}"
        );
    }
    Ok(())
}

#[test]
fn v2_live_solver_self_assign_index_assign_ops_and_result_return() -> Result<(), String> {
    let Some(solver) = detect_live_solver() else {
        return Ok(());
    };
    let src = "\
pub fn assign_inc_self_trap(x: U32) -> U32 ! {} requires x < 10 {
    x = x + 1
    10 / 0
}

pub fn let_shadow_inc_self_trap(x: U32) -> U32 ! {} requires x < 10 {
    let x: U32 = x + 1
    10 / 0
}

pub fn index_assign_div_zero_trap(a: &mut [U64; 4], d: U64) -> Unit ! {} {
    a[0] /= d
}

pub fn index_assign_rem_zero_trap(a: &mut [U64; 4], d: U64) -> Unit ! {} {
    a[0] %= d
}

pub fn index_assign_shl_u8_trap(a: &mut [U8; 4], s: U32) -> Unit ! {} requires s < 16 {
    a[0] <<= s
}

pub fn index_assign_i64_div_neg_one_trap(a: &mut [I64; 4]) -> Unit ! {} {
    a[0] /= -1
}

pub fn mixed_div_assign_zero_trap(s: I64, u: U32) -> I64 ! {} {
    if s < 0 && u == 2 {
        s /= u
        return 100 / s
    }
    0
}

pub fn index_assign_ops_safe(a: &mut [U64; 4], b: &mut [U8; 4], d: U64, s: U32) -> Unit ! {} requires d != 0 && s < 8 {
    a[0] /= d
    b[0] <<= s
}

pub fn return_local_result_safe() -> U32 ! {} ensures result >= 5 {
    let result: U32 = 10
    return result
}

pub fn return_local_result_bad() -> U32 ! {} ensures result >= 5 {
    let result: U32 = 0
    return result
}
";
    let smt = sn_verify::emit_source_smt2(
        "v2_10_soundness.sn",
        src,
        srx_sn::ir::TargetProfile::default(),
        false,
    )
    .map_err(|d| format!("smt2 emit failed: {d:?}"))?;
    assert_eq!(
        smt.skipped_unsupported_obligations, 0,
        "expected 0 skipped obligations, got {}",
        smt.skipped_unsupported_obligations
    );

    for (name, expected_len) in [
        ("index_assign_ops_safe", 4),
        ("return_local_result_safe", 1),
    ] {
        let obls: Vec<_> = smt
            .obligations
            .iter()
            .filter(|o| o.fn_name == name)
            .collect();
        assert_eq!(
            obls.len(),
            expected_len,
            "expected {expected_len} queries for {name}, got {}",
            obls.len()
        );
        for o in &obls {
            let ans = sn_verify::cvc5::run_smt2_query(
                &solver,
                &o.script,
                sn_verify::DEFAULT_RLIMIT,
                sn_verify::DEFAULT_TIMEOUT_MS,
            );
            assert_eq!(
                ans,
                sn_verify::SolverAnswer::Unsat,
                "expected Unsat for {name} query, got {ans:?}\n{}",
                o.script
            );
        }
    }

    for name in [
        "assign_inc_self_trap",
        "let_shadow_inc_self_trap",
        "index_assign_div_zero_trap",
        "index_assign_rem_zero_trap",
        "index_assign_shl_u8_trap",
        "index_assign_i64_div_neg_one_trap",
        "mixed_div_assign_zero_trap",
        "return_local_result_bad",
    ] {
        let obls: Vec<_> = smt
            .obligations
            .iter()
            .filter(|o| o.fn_name == name)
            .collect();
        assert!(!obls.is_empty(), "expected SMT queries for {name}");
        let answers: Vec<_> = obls
            .iter()
            .map(|o| {
                sn_verify::cvc5::run_smt2_query(
                    &solver,
                    &o.script,
                    sn_verify::DEFAULT_RLIMIT,
                    sn_verify::DEFAULT_TIMEOUT_MS,
                )
            })
            .collect();
        assert!(
            answers
                .iter()
                .any(|a| matches!(a, sn_verify::SolverAnswer::Sat(_))),
            "expected Sat from live solver for {name}, got {answers:?}"
        );
    }
    Ok(())
}

#[test]
fn v2_live_solver_short_circuit_lhs_mut_for_end_mut_and_match_call() -> Result<(), String> {
    let Some(solver) = detect_live_solver() else {
        return Ok(());
    };
    let src = "\
pub struct BoxVal {
    val: U32,
}

fn reset_box(b: &mut BoxVal) -> U32 ! {} {
    b.val = 0
    0
}

fn set_box_10(b: &mut BoxVal) -> U32 ! {} {
    b.val = 10
    10
}

extern fn ext_res_u8(x: U8) -> Result<U8, U32> ! {}

pub fn and_lhs_mut_div_trap(b: &mut BoxVal) -> Bool ! {} requires b.val == 1 {
    (b.val != 0 && reset_box(&mut b) == 0) && (100 / b.val > 0)
}

pub fn or_lhs_mut_div_trap(b: &mut BoxVal) -> Bool ! {} requires b.val == 1 {
    (b.val == 0 || reset_box(&mut b) != 0) || (100 / b.val > 0)
}

pub fn for_end_mutates_start_trap(b: &mut BoxVal) -> U32 ! {} requires b.val == 1 {
    for i in b.val..set_box_10(&mut b) {
        if b.val >= 10 {
            return 10 / 0
        }
    }
    0
}

pub fn match_call_u8_shift_trap(x: U8) -> U64 ! {} {
    match ext_res_u8(x) {
        Ok(v) => v << 8,
        Err(_) => 0,
    }
}

pub fn match_call_u8_shift_safe(x: U8) -> U64 ! {} {
    match ext_res_u8(x) {
        Ok(v) => v << 7,
        Err(_) => 0,
    }
}
";
    let smt = sn_verify::emit_source_smt2(
        "v2_11_soundness.sn",
        src,
        srx_sn::ir::TargetProfile::default(),
        false,
    )
    .map_err(|d| format!("smt2 emit failed: {d:?}"))?;
    assert_eq!(
        smt.skipped_unsupported_obligations, 0,
        "expected 0 skipped obligations, got {}",
        smt.skipped_unsupported_obligations
    );

    let safe_obls: Vec<_> = smt
        .obligations
        .iter()
        .filter(|o| o.fn_name == "match_call_u8_shift_safe")
        .collect();
    assert_eq!(
        safe_obls.len(),
        1,
        "expected 1 query for match_call_u8_shift_safe, got {}",
        safe_obls.len()
    );
    let safe_ans = sn_verify::cvc5::run_smt2_query(
        &solver,
        &safe_obls[0].script,
        sn_verify::DEFAULT_RLIMIT,
        sn_verify::DEFAULT_TIMEOUT_MS,
    );
    assert_eq!(
        safe_ans,
        sn_verify::SolverAnswer::Unsat,
        "expected Unsat for match_call_u8_shift_safe, got {safe_ans:?}\n{}",
        safe_obls[0].script
    );

    for name in [
        "and_lhs_mut_div_trap",
        "or_lhs_mut_div_trap",
        "for_end_mutates_start_trap",
        "match_call_u8_shift_trap",
    ] {
        let obls: Vec<_> = smt
            .obligations
            .iter()
            .filter(|o| o.fn_name == name)
            .collect();
        assert!(!obls.is_empty(), "expected SMT queries for {name}");
        let answers: Vec<_> = obls
            .iter()
            .map(|o| {
                sn_verify::cvc5::run_smt2_query(
                    &solver,
                    &o.script,
                    sn_verify::DEFAULT_RLIMIT,
                    sn_verify::DEFAULT_TIMEOUT_MS,
                )
            })
            .collect();
        assert!(
            answers
                .iter()
                .any(|a| matches!(a, sn_verify::SolverAnswer::Sat(_))),
            "expected Sat from live solver for {name}, got {answers:?}"
        );
    }
    Ok(())
}

#[test]
fn parses_pipe_quoted_smt2_model_symbols() {
    let model = "\
sat
(model
  (define-fun |x| () (_ BitVec 64) #x000000000000002a)
  (define-fun |y| () Bool true)
)
";
    let parsed = parse_smt2_model(model);
    assert_eq!(parsed.get("x"), Some(&42));
    assert_eq!(parsed.get("y"), Some(&1));
}

#[cfg(unix)]
#[test]
fn v2_timeout_does_not_poison_v2_cache() -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;

    let tmp = TempDir::new("timeout-no-cache")?;
    let marker = tmp.path.join("ready.marker");
    let cache_dir = tmp.path.join("cache");
    let solver = tmp.path.join("fake-cvc5");
    let script = format!(
        "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then\n  echo \"fake-cvc5 1.0\"\n  exit 0\nfi\nif [ ! -f \"{}\" ]; then\n  exec sleep 2\nfi\nif grep -q \"SN_VERIFY_VACUOUS_REQUIRES\"; then\n  echo \"sat\"\nelse\n  echo \"unsat\"\nfi\n",
        marker.display()
    );
    fs::write(&solver, script).map_err(|e| e.to_string())?;
    let mut perms = fs::metadata(&solver)
        .map_err(|e| e.to_string())?
        .permissions();
    perms.set_mode(0o755);
    fs::set_permissions(&solver, perms).map_err(|e| e.to_string())?;

    let src = "\
pub struct Buf4 {
    len: U32,
    data: [U64; 4],
}

pub fn unk_fn(b: &Buf4, i: U32) -> U64 ! {} requires i < b.len {
    b.data[i]
}
";
    let cfg_timeout = VerifyConfig {
        lane: VerifyLane::V2,
        cvc5_path: Some(solver.clone()),
        cache_dir: Some(cache_dir.clone()),
        timeout_ms: 120,
        ..VerifyConfig::default()
    };
    let r1 = verify_source("t.sn", src, &cfg_timeout).map_err(|d| format!("{d:?}"))?;
    let f1 = r1.find_fn("unk_fn").ok_or("missing unk_fn")?;
    assert_eq!(f1.verdict, VerifyVerdict::Unknown, "got {f1:#?}");
    assert!(!f1.cache_hit);

    fs::write(&marker, "ok").map_err(|e| e.to_string())?;

    let cfg_ok = VerifyConfig {
        timeout_ms: 2_000,
        ..cfg_timeout
    };
    let r2 = verify_source("t.sn", src, &cfg_ok).map_err(|d| format!("{d:?}"))?;
    let f2 = r2.find_fn("unk_fn").ok_or("missing unk_fn")?;
    assert_eq!(f2.verdict, VerifyVerdict::Proved, "got {f2:#?}");
    assert!(
        !f2.cache_hit,
        "timeout verdict must not have been written to .v2 cache"
    );

    let r3 = verify_source("t.sn", src, &cfg_ok).map_err(|d| format!("{d:?}"))?;
    let f3 = r3.find_fn("unk_fn").ok_or("missing unk_fn")?;
    assert_eq!(f3.verdict, VerifyVerdict::Proved, "got {f3:#?}");
    assert!(f3.cache_hit, "proved verdict must hit .v2 cache on rerun");
    Ok(())
}

#[cfg(unix)]
#[test]
fn v2_nonblocking_stdin_respects_timeout_on_stalled_solver() -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;

    let tmp = TempDir::new("stalled-stdin")?;
    let solver = tmp.path.join("stalled-cvc5");
    fs::write(&solver, "#!/bin/sh\nexec sleep 5\n").map_err(|e| e.to_string())?;
    let mut perms = fs::metadata(&solver)
        .map_err(|e| e.to_string())?
        .permissions();
    perms.set_mode(0o755);
    fs::set_permissions(&solver, perms).map_err(|e| e.to_string())?;

    let payload = format!(
        "(set-logic QF_BV)\n{}\n(check-sat)\n",
        ";".repeat(192 * 1024)
    );
    let start = Instant::now();
    let ans = sn_verify::cvc5::run_smt2_query(&solver, &payload, sn_verify::DEFAULT_RLIMIT, 150);
    let elapsed = start.elapsed();
    assert_eq!(ans, sn_verify::SolverAnswer::Timeout, "got {ans:?}");
    assert!(
        elapsed < Duration::from_millis(3_000),
        "stalled stdin solver exceeded timeout bound: took {elapsed:?}"
    );
    Ok(())
}

#[test]
fn rfc_p3_v2_preserves_vacuous_without_degrading_to_unavailable() -> Result<(), String> {
    let src = "\
pub fn vac_v2(x: U64) -> U64 ! {} requires x > 10 requires x < 5 ensures result == 0 {
    x + 1
}
";
    let tmp = TempDir::new("vac-v2")?;
    let cfg = VerifyConfig {
        lane: VerifyLane::V2,
        cvc5_path: Some(tmp.path.join("no-cvc5")),
        ..VerifyConfig::default()
    };
    let rep = verify_source("vac_v2.sn", src, &cfg).map_err(|e| format!("{e:?}"))?;
    let f = rep.find_fn("vac_v2").ok_or("missing vac_v2")?;
    assert_eq!(f.verdict, VerifyVerdict::Unknown);
    assert!(f.vacuous);
    assert!(f.to_jsonl().contains("\"vacuous\":true"));
    Ok(())
}

#[test]
fn v2_live_solver_if_match_signed_for_and_mut_param_ensures_soundness() -> Result<(), String> {
    let Some(solver) = detect_live_solver() else {
        return Ok(());
    };
    let src = "\
pub fn if_else_signed_for_oob(flag: Bool, a: [U64; 5]) -> U64 ! {} {
    for i in (if flag { 0 } else { -5 })..5 {
        return a[i]
    }
    0
}

pub fn mut_param_ensures_bug(x: U64) -> U64 ! {} requires x == 1 ensures result == x {
    let x: U64 = 0
    return 1
}
";
    let cfg = VerifyConfig {
        lane: VerifyLane::V2,
        cvc5_path: Some(solver.clone()),
        ..VerifyConfig::default()
    };
    let rep = verify_source("v2_12_soundness.sn", src, &cfg).map_err(|d| format!("{d:?}"))?;
    for name in ["if_else_signed_for_oob", "mut_param_ensures_bug"] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_ne!(
            f.verdict,
            VerifyVerdict::Proved,
            "SOUNDNESS BUG: V2 proved {name}: {f:#?}"
        );
    }

    let smt = sn_verify::emit_source_smt2(
        "v2_12_soundness.sn",
        src,
        srx_sn::ir::TargetProfile::default(),
        false,
    )
    .map_err(|d| format!("smt2 emit failed: {d:?}"))?;
    for name in ["if_else_signed_for_oob", "mut_param_ensures_bug"] {
        let obls: Vec<_> = smt
            .obligations
            .iter()
            .filter(|o| o.fn_name == name)
            .collect();
        assert!(!obls.is_empty(), "expected SMT queries for {name}");
        let answers: Vec<_> = obls
            .iter()
            .map(|o| {
                sn_verify::cvc5::run_smt2_query(
                    &solver,
                    &o.script,
                    sn_verify::DEFAULT_RLIMIT,
                    sn_verify::DEFAULT_TIMEOUT_MS,
                )
            })
            .collect();
        assert!(
            answers
                .iter()
                .any(|a| matches!(a, sn_verify::SolverAnswer::Sat(_))),
            "expected Sat from live solver for {name}, got {answers:?}"
        );
    }

    let unk_src = "\
pub fn if_unknown_let_for_oob(flag: Bool, a: [U64; 5]) -> U64 ! {} {
    for i in (if flag { let _u: U64 = 0; -5 } else { 0 })..5 {
        return a[i]
    }
    0
}
";
    let unk_rep = verify_source("v2_12_unk_let.sn", unk_src, &cfg).map_err(|d| format!("{d:?}"))?;
    let unk_fn = unk_rep
        .find_fn("if_unknown_let_for_oob")
        .ok_or("missing if_unknown_let_for_oob")?;
    assert_ne!(
        unk_fn.verdict,
        VerifyVerdict::Proved,
        "SOUNDNESS BUG: V2 proved if_unknown_let_for_oob: {unk_fn:#?}"
    );
    let unk_smt = sn_verify::emit_source_smt2(
        "v2_12_unk_let.sn",
        unk_src,
        srx_sn::ir::TargetProfile::default(),
        false,
    )
    .map_err(|d| format!("smt2 emit failed: {d:?}"))?;
    assert!(
        !unk_smt.obligations.is_empty(),
        "expected signed QF_BV bounds obligation for let-branch for-range start"
    );
    let unk_answers: Vec<_> = unk_smt
        .obligations
        .iter()
        .map(|o| {
            sn_verify::cvc5::run_smt2_query(
                &solver,
                &o.script,
                sn_verify::DEFAULT_RLIMIT,
                sn_verify::DEFAULT_TIMEOUT_MS,
            )
        })
        .collect();
    assert!(
        unk_answers
            .iter()
            .any(|a| matches!(a, sn_verify::SolverAnswer::Sat(_))),
        "expected Sat from live solver for if_unknown_let_for_oob, got {unk_answers:?}"
    );
    Ok(())
}

#[test]
fn v2_live_solver_detects_bitwise_vacuous_requires_and_blocks_proof() -> Result<(), String> {
    let Some(solver) = detect_live_solver() else {
        return Ok(());
    };
    let tmp = TempDir::new("bitwise-vacuous")?;
    let src = "\
pub fn bitwise_vacuous_div(x: U64) -> U64 ! {} requires (x ^ 1) == x {
    10 / 0
}

pub fn bitwise_ok(x: U64) -> U64 ! {} requires (x | 1) != 0 {
    10 / (x | 1)
}
";
    let v1_rep = verify_source("bw_vac_v1.sn", src, &VerifyConfig::default())
        .map_err(|d| format!("v1 check failed: {d:?}"))?;
    let v1_vac = v1_rep
        .find_fn("bitwise_vacuous_div")
        .ok_or("missing bitwise_vacuous_div in v1")?;
    assert_eq!(v1_vac.verdict, VerifyVerdict::Unknown);
    assert!(!v1_vac.vacuous);

    let cfg = VerifyConfig {
        lane: VerifyLane::V2,
        cvc5_path: Some(solver),
        cache_dir: Some(tmp.path.join("cache")),
        ..VerifyConfig::default()
    };
    let r1 = verify_source("bw_vac.sn", src, &cfg).map_err(|d| format!("v2 r1 failed: {d:?}"))?;
    let vac1 = r1
        .find_fn("bitwise_vacuous_div")
        .ok_or("missing bitwise_vacuous_div in v2 r1")?;
    assert_eq!(
        vac1.verdict,
        VerifyVerdict::Unknown,
        "bitwise vacuous requires must NOT prove: {vac1:#?}"
    );
    assert!(vac1.vacuous, "expected vacuous=true, got {vac1:#?}");
    assert!(vac1.to_jsonl().contains("\"vacuous\":true"));
    assert!(!vac1.cache_hit);

    let ok1 = r1
        .find_fn("bitwise_ok")
        .ok_or("missing bitwise_ok in v2 r1")?;
    assert_eq!(ok1.verdict, VerifyVerdict::Proved, "got {ok1:#?}");
    assert!(!ok1.vacuous);

    let r2 = verify_source("bw_vac.sn", src, &cfg).map_err(|d| format!("v2 r2 failed: {d:?}"))?;
    let vac2 = r2
        .find_fn("bitwise_vacuous_div")
        .ok_or("missing bitwise_vacuous_div in v2 r2")?;
    assert_eq!(vac2.verdict, VerifyVerdict::Unknown);
    assert!(vac2.vacuous);
    assert!(vac2.cache_hit, "expected cached vacuous V2 verdict");
    Ok(())
}

#[test]
fn v2_live_solver_unit_and_zero_fallthrough_ensures_soundness() -> Result<(), String> {
    let Some(solver) = detect_live_solver() else {
        return Ok(());
    };
    let src = "\
pub fn bad_unit_ensures(x: U64) -> Unit ! {} ensures x == 0 {
    let _y: U64 = x
}

pub fn good_unit_ensures(x: U64) -> Unit ! {} ensures (x & 1) <= 1 {
    let _y: U64 = x
}

pub fn bad_zero_fallthrough_ensures(flag: Bool) -> U64 ! {} ensures result > 0 {
    if flag {
        return 1
    }
}
";
    let smt = sn_verify::emit_source_smt2(
        "v2_fallthrough.sn",
        src,
        srx_sn::ir::TargetProfile::default(),
        false,
    )
    .map_err(|d| format!("smt2 emit failed: {d:?}"))?;
    for name in [
        "bad_unit_ensures",
        "good_unit_ensures",
        "bad_zero_fallthrough_ensures",
    ] {
        let has_ens = smt
            .obligations
            .iter()
            .any(|o| o.fn_name == name && o.kind == sn_verify::ObligationKind::Ensures);
        assert!(
            has_ens,
            "expected OBL_ENSURES query for {name}, got {:?}",
            smt.obligations
        );
    }

    let cfg = VerifyConfig {
        lane: VerifyLane::V2,
        cvc5_path: Some(solver),
        ..VerifyConfig::default()
    };
    let rep = verify_source("v2_fallthrough.sn", src, &cfg).map_err(|d| format!("{d:?}"))?;
    let bad_u = rep
        .find_fn("bad_unit_ensures")
        .ok_or("missing bad_unit_ensures")?;
    assert_ne!(
        bad_u.verdict,
        VerifyVerdict::Proved,
        "SOUNDNESS BUG: V2 proved bad_unit_ensures: {bad_u:#?}"
    );
    let good_u = rep
        .find_fn("good_unit_ensures")
        .ok_or("missing good_unit_ensures")?;
    assert_eq!(
        good_u.verdict,
        VerifyVerdict::Proved,
        "expected good_unit_ensures Proved, got {good_u:#?}"
    );
    let bad_z = rep
        .find_fn("bad_zero_fallthrough_ensures")
        .ok_or("missing bad_zero_fallthrough_ensures")?;
    assert_eq!(
        bad_z.verdict,
        VerifyVerdict::Refuted,
        "expected bad_zero_fallthrough_ensures Refuted, got {bad_z:#?}"
    );
    Ok(())
}

#[test]
fn v2_live_solver_typed_const_bitnot_signed_width_and_shadowing_soundness() -> Result<(), String> {
    let Some(solver) = detect_live_solver() else {
        return Ok(());
    };
    let src = "\
const CONST_M8: U8 = ~0
const CONST_S5: I64 = 5
const CONST_U8_ONE: U8 = 1
const CONST_K1: U64 = 1

pub fn const_bitnot_u8_div(d: U64) -> U64 ! {} {
    if CONST_M8 == 255 {
        return 1 / d
    }
    0
}

pub fn const_signed_i64_mixed_cmp_div(u: U64, d: U64) -> U64 ! {} requires u == 18446744073709551615 {
    if u < CONST_S5 {
        return 1 / d
    }
    0
}

pub fn const_narrow_u8_shift() -> U64 ! {} {
    CONST_U8_ONE << 8
}

pub fn shadow_const_param_div(CONST_K1: U64) -> U64 ! {} {
    100 / CONST_K1
}

pub fn const_u8_shift_ok() -> U64 ! {} {
    CONST_U8_ONE << 7
}
";
    let smt = sn_verify::emit_source_smt2(
        "v2_typed_consts.sn",
        src,
        srx_sn::ir::TargetProfile::default(),
        false,
    )
    .map_err(|d| format!("smt2 emit failed: {d:?}"))?;
    for name in [
        "const_bitnot_u8_div",
        "const_signed_i64_mixed_cmp_div",
        "const_narrow_u8_shift",
        "shadow_const_param_div",
    ] {
        let obls: Vec<_> = smt
            .obligations
            .iter()
            .filter(|o| o.fn_name == name)
            .collect();
        assert!(!obls.is_empty(), "expected SMT queries for {name}");
        let answers: Vec<_> = obls
            .iter()
            .map(|o| {
                sn_verify::cvc5::run_smt2_query(
                    &solver,
                    &o.script,
                    sn_verify::DEFAULT_RLIMIT,
                    sn_verify::DEFAULT_TIMEOUT_MS,
                )
            })
            .collect();
        assert!(
            answers
                .iter()
                .any(|a| matches!(a, sn_verify::SolverAnswer::Sat(_))),
            "expected Sat from live solver for {name}, got {answers:?}"
        );
    }

    let cfg = VerifyConfig {
        lane: VerifyLane::V2,
        cvc5_path: Some(solver),
        ..VerifyConfig::default()
    };
    let rep = verify_source("v2_typed_consts.sn", src, &cfg).map_err(|d| format!("{d:?}"))?;
    for name in [
        "const_bitnot_u8_div",
        "const_signed_i64_mixed_cmp_div",
        "const_narrow_u8_shift",
        "shadow_const_param_div",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            f.verdict,
            VerifyVerdict::Refuted,
            "expected {name} Refuted in V2, got {f:#?}"
        );
    }
    let ok_f = rep
        .find_fn("const_u8_shift_ok")
        .ok_or("missing const_u8_shift_ok")?;
    assert_eq!(
        ok_f.verdict,
        VerifyVerdict::Proved,
        "expected const_u8_shift_ok Proved in V2, got {ok_f:#?}"
    );
    Ok(())
}

#[test]
fn v2_live_solver_one_arm_if_and_smt_symbol_collision_soundness() -> Result<(), String> {
    let Some(solver) = detect_live_solver() else {
        return Ok(());
    };
    let src = "\
pub struct PairB {
    b: U64,
}

pub fn one_arm_if_bad_ensures(flag: Bool) -> U64 ! {} requires flag == true ensures result == 5 {
    if flag {
        5
    }
}

pub fn safe_sym(xor: U64, rem: U64, a_b: U64, a: PairB, x__v0: U64) -> U64 ! {} requires (xor ^ rem) != 0 && a_b == 0 && a.b > 0 {
    let x: U64 = xor
    x = x ^ rem
    let d: U64 = x + a_b + (a.b - a.b) + (x__v0 - x__v0)
    100 / d
}

pub fn bad_sym(xor: U64, a_b: U64, a: PairB) -> U64 ! {} requires xor > 0 && a_b > 0 && (xor ^ a.b) == xor {
    100 / a.b
}
";
    let smt = sn_verify::emit_source_smt2(
        "v2_if_sym.sn",
        src,
        srx_sn::ir::TargetProfile::default(),
        false,
    )
    .map_err(|d| format!("smt2 emit failed: {d:?}"))?;

    let if_obls: Vec<_> = smt
        .obligations
        .iter()
        .filter(|o| o.fn_name == "one_arm_if_bad_ensures")
        .collect();
    assert!(
        !if_obls.is_empty(),
        "expected SMT queries for one_arm_if_bad_ensures"
    );
    let if_answers: Vec<_> = if_obls
        .iter()
        .map(|o| {
            sn_verify::cvc5::run_smt2_query(
                &solver,
                &o.script,
                sn_verify::DEFAULT_RLIMIT,
                sn_verify::DEFAULT_TIMEOUT_MS,
            )
        })
        .collect();
    assert!(
        if_answers
            .iter()
            .any(|a| matches!(a, sn_verify::SolverAnswer::Sat(_))),
        "expected Sat for one_arm_if_bad_ensures, got {if_answers:?}"
    );

    let cfg = VerifyConfig {
        lane: VerifyLane::V2,
        cvc5_path: Some(solver.clone()),
        ..VerifyConfig::default()
    };
    let rep = verify_source("v2_if_sym.sn", src, &cfg).map_err(|d| format!("{d:?}"))?;
    let safe_f = rep.find_fn("safe_sym").ok_or("missing safe_sym")?;
    assert_eq!(
        safe_f.verdict,
        VerifyVerdict::Proved,
        "expected safe_sym Proved in V2 despite reserved/colliding symbols, got {safe_f:#?}"
    );

    let module = srx_sn::check_source_with_profile(
        "v2_if_sym.sn",
        src,
        srx_sn::ir::TargetProfile::default(),
    )
    .map_err(|d| format!("check failed: {d:?}"))?;
    let bad_fn = module
        .functions
        .iter()
        .find(|f| f.name == "bad_sym")
        .ok_or("missing bad_sym IR")?;
    let bad_obl = smt
        .obligations
        .iter()
        .find(|o| o.fn_name == "bad_sym" && o.kind == sn_verify::ObligationKind::DivZero)
        .ok_or("missing bad_sym DivZero SMT obligation")?;
    let synth_unknown = sn_verify::FnAnalysis {
        verdict: VerifyVerdict::Unknown,
        proved: 0,
        refuted: 0,
        unknown: 1,
        vacuous: false,
        cex: String::new(),
        obligations: vec![sn_verify::ObligationReport {
            kind: sn_verify::ObligationKind::DivZero,
            line: bad_obl.line,
            col: bad_obl.col,
            status: sn_verify::ObligationStatus::Unknown,
            detail: "synthetic unknown for V2 replay test".to_owned(),
        }],
    };
    let refined = sn_verify::cvc5::refine_function_with_v2(
        &module,
        bad_fn,
        synth_unknown,
        &solver,
        sn_verify::DEFAULT_RLIMIT,
        sn_verify::DEFAULT_TIMEOUT_MS,
    );
    assert_eq!(
        refined.verdict,
        VerifyVerdict::Refuted,
        "expected bad_sym Refuted via V2 model replay with disambiguated syms, got {refined:#?}"
    );
    Ok(())
}

#[test]
fn v2_live_solver_mixed_offset_index_assign_order_and_untyped_arr_soundness() -> Result<(), String>
{
    let Some(solver) = detect_live_solver() else {
        return Ok(());
    };
    let src = "\
pub struct BoxVal {
    val: U32,
}

fn reset_box(b: &mut BoxVal) -> U32 ! {} {
    b.val = 0
    0
}

fn set_box_10(b: &mut BoxVal) -> U32 ! {} {
    b.val = 10
    10
}

pub fn mixed_u64_add_neg1_lt_div(x: U64, y: I64, d: U64) -> U64 ! {} requires x == 18446744073709551615 && y == 0 {
    if wrap_add(as_i64_wrap(x), -1) < y {
        return 1 / d
    }
    0
}

pub fn untyped_arr_lit_oob(i: U32) -> U64 ! {} requires i <= 4 {
    let a = [1, 2, 3, 4]
    a[i]
}

pub fn index_assign_bounds_before_mut_val_safe(a: &mut [U32; 4], b: &mut BoxVal) -> Unit ! {} requires b.val < 4 {
    a[b.val] = set_box_10(b)
}

pub fn index_assign_oob_before_mut_val_bug(a: &mut [U32; 4], b: &mut BoxVal) -> Unit ! {} requires b.val == 10 {
    a[b.val] = reset_box(b)
}
";
    let smt = sn_verify::emit_source_smt2(
        "v2_offset_idx.sn",
        src,
        srx_sn::ir::TargetProfile::default(),
        false,
    )
    .map_err(|d| format!("smt2 emit failed: {d:?}"))?;

    let safe_obls: Vec<_> = smt
        .obligations
        .iter()
        .filter(|o| o.fn_name == "index_assign_bounds_before_mut_val_safe")
        .collect();
    assert_eq!(safe_obls.len(), 1, "got {safe_obls:#?}");
    let safe_ans = sn_verify::cvc5::run_smt2_query(
        &solver,
        &safe_obls[0].script,
        sn_verify::DEFAULT_RLIMIT,
        sn_verify::DEFAULT_TIMEOUT_MS,
    );
    assert_eq!(
        safe_ans,
        sn_verify::SolverAnswer::Unsat,
        "expected Unsat for index_assign_bounds_before_mut_val_safe, got {safe_ans:?}\n{}",
        safe_obls[0].script
    );

    for name in [
        "mixed_u64_add_neg1_lt_div",
        "untyped_arr_lit_oob",
        "index_assign_oob_before_mut_val_bug",
    ] {
        let obls: Vec<_> = smt
            .obligations
            .iter()
            .filter(|o| o.fn_name == name)
            .collect();
        assert!(!obls.is_empty(), "expected SMT queries for {name}");
        let answers: Vec<_> = obls
            .iter()
            .map(|o| {
                sn_verify::cvc5::run_smt2_query(
                    &solver,
                    &o.script,
                    sn_verify::DEFAULT_RLIMIT,
                    sn_verify::DEFAULT_TIMEOUT_MS,
                )
            })
            .collect();
        assert!(
            answers
                .iter()
                .any(|a| matches!(a, sn_verify::SolverAnswer::Sat(_))),
            "expected Sat from live solver for {name}, got {answers:?}"
        );
    }

    let cfg = VerifyConfig {
        lane: VerifyLane::V2,
        cvc5_path: Some(solver),
        ..VerifyConfig::default()
    };
    let rep = verify_source("v2_offset_idx.sn", src, &cfg).map_err(|d| format!("{d:?}"))?;
    for name in ["mixed_u64_add_neg1_lt_div", "untyped_arr_lit_oob"] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            f.verdict,
            VerifyVerdict::Refuted,
            "expected {name} Refuted in V2, got {f:#?}"
        );
    }
    Ok(())
}

#[test]
fn v2_live_solver_for_mut_var_self_shadow_try_shift_and_exact_refute_coord() -> Result<(), String> {
    let Some(solver) = detect_live_solver() else {
        return Ok(());
    };
    let src = "\
fn mk_res_u8(x: U8) -> Result<U8, U32> ! {} {
    Ok(x)
}

pub fn for_shadow_end_div(n: U64, d: U64) -> U64 ! {} requires n == 4 {
    for n in 0..n {
        return 1 / d
    }
    0
}

pub fn for_mut_var_signed_oob(a: [U64; 4], lo: I64) -> U64 ! {} requires lo == 0 {
    for i in lo..4 {
        let _v: U64 = a[i]
        i = -5
    }
    0
}

pub fn for_mut_var_u64_wrap_div() -> U64 ! {} {
    for i in 1..4 {
        let _q: U64 = 10 / i
        i = 18446744073709551615
    }
    0
}

pub fn try_u8_shift_bad(x: U8) -> Result<U64, U32> ! {} {
    Ok(mk_res_u8(x)? << 8)
}

pub fn try_u8_shift_ok(x: U8) -> Result<U64, U32> ! {} {
    Ok(mk_res_u8(x)? << 7)
}
";
    let smt = sn_verify::emit_source_smt2(
        "v2_for_mut_try.sn",
        src,
        srx_sn::ir::TargetProfile::default(),
        false,
    )
    .map_err(|d| format!("smt2 emit failed: {d:?}"))?;

    for name in [
        "for_shadow_end_div",
        "for_mut_var_signed_oob",
        "for_mut_var_u64_wrap_div",
        "try_u8_shift_bad",
    ] {
        let obls: Vec<_> = smt
            .obligations
            .iter()
            .filter(|o| o.fn_name == name)
            .collect();
        assert!(!obls.is_empty(), "expected SMT queries for {name}");
        let answers: Vec<_> = obls
            .iter()
            .map(|o| {
                sn_verify::cvc5::run_smt2_query(
                    &solver,
                    &o.script,
                    sn_verify::DEFAULT_RLIMIT,
                    sn_verify::DEFAULT_TIMEOUT_MS,
                )
            })
            .collect();
        assert!(
            answers
                .iter()
                .any(|a| matches!(a, sn_verify::SolverAnswer::Sat(_))),
            "expected Sat from live solver for {name}, got {answers:?}"
        );
    }

    let ok_obls: Vec<_> = smt
        .obligations
        .iter()
        .filter(|o| o.fn_name == "try_u8_shift_ok")
        .collect();
    assert_eq!(ok_obls.len(), 1, "got {ok_obls:#?}");
    let ok_ans = sn_verify::cvc5::run_smt2_query(
        &solver,
        &ok_obls[0].script,
        sn_verify::DEFAULT_RLIMIT,
        sn_verify::DEFAULT_TIMEOUT_MS,
    );
    assert_eq!(
        ok_ans,
        sn_verify::SolverAnswer::Unsat,
        "expected Unsat for try_u8_shift_ok, got {ok_ans:?}\n{}",
        ok_obls[0].script
    );

    let cfg = VerifyConfig {
        lane: VerifyLane::V2,
        cvc5_path: Some(solver),
        ..VerifyConfig::default()
    };
    let rep = verify_source("v2_for_mut_try.sn", src, &cfg).map_err(|d| format!("{d:?}"))?;
    for name in [
        "for_shadow_end_div",
        "for_mut_var_signed_oob",
        "for_mut_var_u64_wrap_div",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            f.verdict,
            VerifyVerdict::Refuted,
            "expected {name} Refuted in V2, got {f:#?}"
        );
    }
    let try_bad_f = rep
        .find_fn("try_u8_shift_bad")
        .ok_or("missing try_u8_shift_bad")?;
    assert_ne!(
        try_bad_f.verdict,
        VerifyVerdict::Proved,
        "expected try_u8_shift_bad not Proved in V2, got {try_bad_f:#?}"
    );
    let ok_f = rep
        .find_fn("try_u8_shift_ok")
        .ok_or("missing try_u8_shift_ok")?;
    assert_eq!(
        ok_f.verdict,
        VerifyVerdict::Proved,
        "expected try_u8_shift_ok Proved in V2, got {ok_f:#?}"
    );
    Ok(())
}

#[test]
fn v2_live_solver_const_shadow_untyped_let_and_match_arm_soundness() -> Result<(), String> {
    let Some(solver) = detect_live_solver() else {
        return Ok(());
    };
    let src = "\
const CONST_K1: U64 = 1

fn zero_u8() -> U8 ! {} {
    0
}

fn unknown_pair() -> Result<U64, U64> ! {} {
    Err(0)
}

pub fn smt_untyped_let_const_shadow_div() -> U64 ! {} {
    let CONST_K1 = zero_u8()
    100 / CONST_K1
}

pub fn smt_match_arm_const_shadow_div() -> U64 ! {} {
    match unknown_pair() {
        Ok(CONST_K1) => 100 / CONST_K1,
        Err(CONST_K1) => 100 / CONST_K1,
    }
}
";
    let smt = sn_verify::emit_source_smt2(
        "v2_const_shadow.sn",
        src,
        srx_sn::ir::TargetProfile::default(),
        false,
    )
    .map_err(|d| format!("smt2 emit failed: {d:?}"))?;

    for name in [
        "smt_untyped_let_const_shadow_div",
        "smt_match_arm_const_shadow_div",
    ] {
        let obls: Vec<_> = smt
            .obligations
            .iter()
            .filter(|o| o.fn_name == name)
            .collect();
        assert!(!obls.is_empty(), "expected SMT queries for {name}");
        for obl in &obls {
            assert!(
                !obl.script.contains("(= (_ bv1 64) (_ bv0 64))"),
                "{name} must not substitute shadowed module const CONST_K1:\n{}",
                obl.script
            );
            let ans = sn_verify::cvc5::run_smt2_query(
                &solver,
                &obl.script,
                sn_verify::DEFAULT_RLIMIT,
                sn_verify::DEFAULT_TIMEOUT_MS,
            );
            assert!(
                matches!(ans, sn_verify::SolverAnswer::Sat(_)),
                "expected Sat for {name}, got {ans:?}\n{}",
                obl.script
            );
        }
    }

    let cfg = VerifyConfig {
        lane: VerifyLane::V2,
        cvc5_path: Some(solver),
        ..VerifyConfig::default()
    };
    let rep = verify_source("v2_const_shadow.sn", src, &cfg).map_err(|d| format!("{d:?}"))?;
    for name in [
        "smt_untyped_let_const_shadow_div",
        "smt_match_arm_const_shadow_div",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_ne!(
            f.verdict,
            VerifyVerdict::Proved,
            "{name} must not be Proved in V2, got {f:#?}"
        );
    }
    Ok(())
}

#[test]
fn v2_live_solver_bare_return_and_vacuous_requires_on_v1_proved_soundness() -> Result<(), String> {
    let Some(solver) = detect_live_solver() else {
        return Ok(());
    };
    let src = "\
pub fn bare_ret_ensures_bad(flag: Bool) -> U64 ! {} requires flag == true ensures result > 0 {
    if flag {
        return
    }
    1
}

pub fn bare_ret_ensures_zero_ok(flag: Bool) -> U64 ! {} ensures result == 0 {
    if flag {
        return
    }
    0
}

pub fn v2_vacuous_v1_proved(x: U64, y: U64) -> U64 ! {} requires (x ^ 1) == x requires y > 0 {
    10 / y
}

pub fn v2_vacuous_zero_obl(x: U64) -> U64 ! {} requires (x ^ 1) == x {
    x
}
";
    let smt = sn_verify::emit_source_smt2(
        "v2_bare_ret_vacuous.sn",
        src,
        srx_sn::ir::TargetProfile::default(),
        false,
    )
    .map_err(|d| format!("smt2 emit failed: {d:?}"))?;

    let bad_obls: Vec<_> = smt
        .obligations
        .iter()
        .filter(|o| o.fn_name == "bare_ret_ensures_bad")
        .collect();
    assert!(
        !bad_obls.is_empty(),
        "expected SMT queries for bare_ret_ensures_bad"
    );
    let bad_answers: Vec<_> = bad_obls
        .iter()
        .map(|o| {
            sn_verify::cvc5::run_smt2_query(
                &solver,
                &o.script,
                sn_verify::DEFAULT_RLIMIT,
                sn_verify::DEFAULT_TIMEOUT_MS,
            )
        })
        .collect();
    assert!(
        bad_answers
            .iter()
            .any(|a| matches!(a, sn_verify::SolverAnswer::Sat(_))),
        "expected Sat for bare_ret_ensures_bad, got {bad_answers:?}"
    );

    let cfg = VerifyConfig {
        lane: VerifyLane::V2,
        cvc5_path: Some(solver),
        ..VerifyConfig::default()
    };
    let rep = verify_source("v2_bare_ret_vacuous.sn", src, &cfg).map_err(|d| format!("{d:?}"))?;

    let bad_f = rep
        .find_fn("bare_ret_ensures_bad")
        .ok_or("missing bare_ret_ensures_bad")?;
    assert_eq!(bad_f.verdict, VerifyVerdict::Refuted, "got {bad_f:#?}");

    let ok_f = rep
        .find_fn("bare_ret_ensures_zero_ok")
        .ok_or("missing bare_ret_ensures_zero_ok")?;
    assert_eq!(ok_f.verdict, VerifyVerdict::Proved, "got {ok_f:#?}");

    for name in ["v2_vacuous_v1_proved", "v2_vacuous_zero_obl"] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert!(f.vacuous, "expected {name} vacuous in V2, got {f:#?}");
        assert_eq!(f.verdict, VerifyVerdict::Unknown, "got {f:#?}");
        assert!(
            f.obligations
                .iter()
                .any(|o| o.kind == sn_verify::ObligationKind::VacuousRequires),
            "expected VacuousRequires obligation on {name}, got {f:#?}"
        );
    }
    Ok(())
}

#[test]
fn v2_live_solver_const_result_opaque_ret_and_while_cond_break_soundness() -> Result<(), String> {
    let Some(solver) = detect_live_solver() else {
        return Ok(());
    };
    let cfg = VerifyConfig {
        lane: VerifyLane::V2,
        cvc5_path: Some(solver),
        ..VerifyConfig::default()
    };

    let const_res_src = "\
fn zero_fn(x: U64) -> U64 ! {} {
    0
}

fn fail_gt3(n: U64) -> Result<U64, U32> ! {} {
    if n < 4 {
        return Ok(n)
    }
    Err(1)
}

pub fn v2_opaque_ret_const_result(x: U64) -> U64 ! {} ensures result == 1 {
    zero_fn(x)
}

pub fn v2_try_err_const_result(n: U64) -> Result<U64, U32> ! {} ensures result == 1 {
    let v = fail_gt3(n)?
    Ok(v)
}
";
    let mut const_res_mod = srx_sn::check_source_with_profile(
        "v2_const_result.sn",
        const_res_src,
        srx_sn::ir::TargetProfile::default(),
    )
    .map_err(|d| format!("const_result check failed: {d:?}"))?;
    const_res_mod.consts.push(srx_sn::ir::ConstIr {
        is_pub: false,
        name: "result".to_owned(),
        ty: srx_sn::ir::IrTy::U64,
        value: srx_sn::frontend::Expr::Int(1, srx_sn::frontend::Span::single(1, 1)),
    });
    let res_rep = sn_verify::verify_module_ir(&const_res_mod, &cfg);
    for name in ["v2_opaque_ret_const_result", "v2_try_err_const_result"] {
        let f = res_rep
            .find_fn(name)
            .ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            f.verdict,
            VerifyVerdict::Unknown,
            "expected {name} Unknown in V2 (const result must not hijack), got {f:#?}"
        );
    }

    let misc_src = "\
pub fn while_cond_break_v2_bad(x: U64, flag: Bool) -> U64 ! {} {
    let v: U64 = x
    for _k in 0..1 {
        while (if flag { break } else { false }) || ((v & 1) == 0) {
            v = 1
        }
        return 10 / (v & 1)
    }
    0
}

pub fn req_else_before_plain_v2_bad(x: U64, y: U64) -> U64 ! {} requires x > 0 else (10 / y) requires y > 0 {
    x
}
";
    let misc_rep = verify_source("v2_while_req_order.sn", misc_src, &cfg)
        .map_err(|d| format!("misc check failed: {d:?}"))?;
    for name in ["while_cond_break_v2_bad", "req_else_before_plain_v2_bad"] {
        let f = misc_rep
            .find_fn(name)
            .ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            f.verdict,
            VerifyVerdict::Refuted,
            "expected {name} Refuted in V2, got {f:#?}"
        );
    }
    Ok(())
}

#[test]
fn v2_live_solver_c11_arm_ty_i8_shift_and_signed_bitnot_soundness() -> Result<(), String> {
    let Some(solver) = detect_live_solver() else {
        return Ok(());
    };
    let src = "\
pub fn if_one_exit_i8_bitand_shift_bad(flag: Bool, x: I8, y: I8) -> I64 ! {} {
    (if flag { x & y } else { return 0 }) << 8
}

pub fn if_one_exit_i8_bitand_shift_ok(flag: Bool, x: I8, y: I8) -> I64 ! {} {
    (if flag { x & y } else { return 0 }) << 7
}

pub fn match_single_arm_bitnot_i8_shift_bad(flag: Bool, x: I8) -> I64 ! {} {
    (match flag { _ => ~x }) << 8
}

pub fn if_bitnot_i8_signed_neg_div(flag: Bool, x: I8) -> U64 ! {} {
    let v = if flag { ~x } else { ~x }
    if v < 0 {
        return 10 / 0
    }
    0
}
";
    let smt = sn_verify::emit_source_smt2(
        "v2_c11_arm_ty.sn",
        src,
        srx_sn::ir::TargetProfile::default(),
        false,
    )
    .map_err(|d| format!("smt2 emit failed: {d:?}"))?;

    for name in [
        "if_one_exit_i8_bitand_shift_bad",
        "match_single_arm_bitnot_i8_shift_bad",
    ] {
        let obls: Vec<_> = smt
            .obligations
            .iter()
            .filter(|o| o.fn_name == name)
            .collect();
        assert!(!obls.is_empty(), "expected SMT queries for {name}");
        let answers: Vec<_> = obls
            .iter()
            .map(|o| {
                sn_verify::cvc5::run_smt2_query(
                    &solver,
                    &o.script,
                    sn_verify::DEFAULT_RLIMIT,
                    sn_verify::DEFAULT_TIMEOUT_MS,
                )
            })
            .collect();
        assert!(
            answers
                .iter()
                .any(|a| matches!(a, sn_verify::SolverAnswer::Sat(_))),
            "expected Sat from live solver for {name}, got {answers:?}"
        );
    }

    let ok_obls: Vec<_> = smt
        .obligations
        .iter()
        .filter(|o| o.fn_name == "if_one_exit_i8_bitand_shift_ok")
        .collect();
    assert_eq!(ok_obls.len(), 1, "got {ok_obls:#?}");
    let ok_ans = sn_verify::cvc5::run_smt2_query(
        &solver,
        &ok_obls[0].script,
        sn_verify::DEFAULT_RLIMIT,
        sn_verify::DEFAULT_TIMEOUT_MS,
    );
    assert_eq!(
        ok_ans,
        sn_verify::SolverAnswer::Unsat,
        "expected Unsat for if_one_exit_i8_bitand_shift_ok, got {ok_ans:?}\n{}",
        ok_obls[0].script
    );

    let cfg = VerifyConfig {
        lane: VerifyLane::V2,
        cvc5_path: Some(solver),
        ..VerifyConfig::default()
    };
    let rep = verify_source("v2_c11_arm_ty.sn", src, &cfg).map_err(|d| format!("{d:?}"))?;

    for name in [
        "if_one_exit_i8_bitand_shift_bad",
        "if_bitnot_i8_signed_neg_div",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            f.verdict,
            VerifyVerdict::Refuted,
            "expected {name} Refuted in V2, got {f:#?}"
        );
    }
    let m_bad = rep
        .find_fn("match_single_arm_bitnot_i8_shift_bad")
        .ok_or("missing match_single_arm_bitnot_i8_shift_bad")?;
    assert_ne!(
        m_bad.verdict,
        VerifyVerdict::Proved,
        "expected match_single_arm_bitnot_i8_shift_bad not Proved in V2, got {m_bad:#?}"
    );
    let ok_f = rep
        .find_fn("if_one_exit_i8_bitand_shift_ok")
        .ok_or("missing if_one_exit_i8_bitand_shift_ok")?;
    assert_eq!(
        ok_f.verdict,
        VerifyVerdict::Proved,
        "expected if_one_exit_i8_bitand_shift_ok Proved in V2, got {ok_f:#?}"
    );
    Ok(())
}

#[test]
fn v2_live_solver_mutating_index_and_match_ident_break_soundness() -> Result<(), String> {
    let Some(solver) = detect_live_solver() else {
        return Ok(());
    };
    let src = "\
pub fn smt_index_mut_same_var_div(a: [U64; 4], flag: Bool) -> U64 ! {} {
    let y: U64 = 1
    let d: U64 = (y + 0) + 1 - (0 * a[if flag {
        y = 2
        0
    } else {
        y = 2
        0
    }] + y)
    10 / d
}

pub fn smt_return_mut_ensures(a: [U64; 4], flag: Bool) -> U64 ! {} ensures result == 1 {
    let y: U64 = 1
    return (y + 0) + 1 - (0 * a[if flag {
        y = 2
        0
    } else {
        y = 2
        0
    }] + y)
}

pub fn while_for_header_break_div(flag: Bool, x: U64) -> U64 ! {} {
    while flag {
        for _j in (if x == 0 {
            break
        } else {
            0
        })..1 {
        }
    }
    if flag {
        return 10 / 0
    }
    0
}

pub fn safe_pure_index_and_while(a: [U64; 4], flag: Bool, x: U64) -> U64 ! {} {
    let y: U64 = 1
    let d: U64 = (y + 0) + 1 - (0 * a[0])
    while flag {
        match x {
            0 => 1,
            _ => 0,
        }
    }
    if flag {
        return 10 / 0
    }
    10 / d
}
";
    let cfg = VerifyConfig {
        lane: VerifyLane::V2,
        cvc5_path: Some(solver),
        ..VerifyConfig::default()
    };
    let rep = verify_source("v2_mut_expr_break.sn", src, &cfg).map_err(|d| format!("{d:?}"))?;

    for name in [
        "smt_index_mut_same_var_div",
        "smt_return_mut_ensures",
        "while_for_header_break_div",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_ne!(
            f.verdict,
            VerifyVerdict::Proved,
            "expected {name} not Proved in V2, got {f:#?}"
        );
    }

    let ok_f = rep
        .find_fn("safe_pure_index_and_while")
        .ok_or("missing safe_pure_index_and_while")?;
    assert_eq!(
        ok_f.verdict,
        VerifyVerdict::Proved,
        "expected safe_pure_index_and_while Proved in V2, got {ok_f:#?}"
    );
    Ok(())
}

#[test]
fn v2_live_solver_req_mut_before_plain_req_soundness() -> Result<(), String> {
    let Some(solver) = detect_live_solver() else {
        return Ok(());
    };
    let cfg = VerifyConfig {
        lane: VerifyLane::V2,
        cvc5_path: Some(solver),
        ..VerifyConfig::default()
    };

    let enum_src = "\
pub enum Msg {
    Byte(U8),
    Empty,
}

pub fn qualified_enum_match_shift_bad(m: Msg) -> U64 ! {} {
    match m {
        Msg::Byte(b) => b << 8,
        Msg::Empty => 0,
    }
}

pub fn qualified_enum_match_shift_ok(m: Msg) -> U64 ! {} {
    match m {
        Msg::Byte(b) => b << 7,
        Msg::Empty => 0,
    }
}
";
    let enum_rep = verify_source("v2_qualified_enum_match.sn", enum_src, &cfg)
        .map_err(|d| format!("{d:?}"))?;
    let enum_bad = enum_rep
        .find_fn("qualified_enum_match_shift_bad")
        .ok_or("missing qualified_enum_match_shift_bad")?;
    assert_ne!(
        enum_bad.verdict,
        VerifyVerdict::Proved,
        "expected qualified_enum_match_shift_bad not Proved in V2, got {enum_bad:#?}"
    );
    let enum_ok = enum_rep
        .find_fn("qualified_enum_match_shift_ok")
        .ok_or("missing qualified_enum_match_shift_ok")?;
    assert_eq!(
        enum_ok.verdict,
        VerifyVerdict::Proved,
        "expected qualified_enum_match_shift_ok Proved in V2, got {enum_ok:#?}"
    );

    // Defense-in-depth for prior_mut_roots in V2: synthetic mutating requires before plain requires.
    let src = "\
pub struct BoxVal {
    val: U32,
}

fn reset_box(b: &mut BoxVal) -> U32 ! {} {
    b.val = 0
    0
}

pub fn req_mut_before_plain_req_v2_div(b: &mut BoxVal) -> U32 ! {} requires (b.val & 1) == 1 {
    100 / (b.val & 1)
}

pub fn safe_plain_req_bitwise_div(b: &mut BoxVal) -> U32 ! {} requires b.val > 0 requires (b.val & 1) == 1 {
    100 / (b.val & 1)
}
";
    let mut req_mod = srx_sn::check_source_with_profile(
        "v2_req_mut_before_plain.sn",
        src,
        srx_sn::ir::TargetProfile::default(),
    )
    .map_err(|d| format!("{d:?}"))?;
    let sp = srx_sn::frontend::Span::single(1, 1);
    let mut_req = srx_sn::ir::ContractIr {
        kind: srx_sn::ir::ContractKind::Requires,
        expr: srx_sn::frontend::Expr::Bin {
            op: srx_sn::frontend::BinOp::Eq,
            lhs: Box::new(srx_sn::frontend::Expr::Call {
                callee: "reset_box".to_string(),
                type_args: Vec::new(),
                args: vec![srx_sn::frontend::Expr::Borrow {
                    is_mut: true,
                    target: Box::new(srx_sn::frontend::Expr::Ident("b".to_string(), sp)),
                    span: sp,
                }],
                span: sp,
            }),
            rhs: Box::new(srx_sn::frontend::Expr::Int(0, sp)),
            span: sp,
        },
        fallback: Some(srx_sn::frontend::Expr::Int(0, sp)),
        span: sp,
    };
    if let Some(fn_ir) = req_mod
        .functions
        .iter_mut()
        .find(|f| f.name == "req_mut_before_plain_req_v2_div")
    {
        fn_ir.contracts.insert(0, mut_req);
    }
    let rep = sn_verify::verify_module_ir(&req_mod, &cfg);

    let bad_f = rep
        .find_fn("req_mut_before_plain_req_v2_div")
        .ok_or("missing req_mut_before_plain_req_v2_div")?;
    assert_ne!(
        bad_f.verdict,
        VerifyVerdict::Proved,
        "expected req_mut_before_plain_req_v2_div not Proved in V2, got {bad_f:#?}"
    );

    let ok_f = rep
        .find_fn("safe_plain_req_bitwise_div")
        .ok_or("missing safe_plain_req_bitwise_div")?;
    assert_eq!(
        ok_f.verdict,
        VerifyVerdict::Proved,
        "expected safe_plain_req_bitwise_div Proved in V2, got {ok_f:#?}"
    );
    Ok(())
}

#[test]
fn v2_live_solver_top_let_fallthrough_and_callee_shadow_soundness() -> Result<(), String> {
    let Some(solver) = detect_live_solver() else {
        return Ok(());
    };
    let cfg = VerifyConfig {
        lane: VerifyLane::V2,
        cvc5_path: Some(solver),
        ..VerifyConfig::default()
    };
    let src = "\
const CONST_K1: U64 = 1

pub fn top_let_shadow_param_fallthrough_ensures(x: U64) -> Unit ! {} requires (x & 1) == 1 ensures (x & 1) == 1 {
    let x: U64 = 0
    let _y: U64 = x
}

pub fn top_let_shadow_const_fallthrough_ensures() -> Unit ! {} ensures CONST_K1 == 1 {
    let CONST_K1: U64 = 0
    let _y: U64 = CONST_K1
}

pub fn top_let_shadow_param_zero_fallthrough_ensures(x: U64) -> U64 ! {} requires (x & 1) == 1 ensures (x & 1) == 1 {
    let x: U64 = 0
    let _y: U64 = x
}

pub fn if_inner_let_shadow_param_fallthrough_v2_ok(flag: Bool, x: U64) -> Unit ! {} requires (x & 1) == 1 ensures (x & 1) == 1 {
    if flag {
        let x: U64 = 0
        let _y: U64 = x
    }
}
";
    let rep =
        verify_source("v2_top_let_fallthrough.sn", src, &cfg).map_err(|d| format!("{d:?}"))?;

    for name in [
        "top_let_shadow_param_fallthrough_ensures",
        "top_let_shadow_const_fallthrough_ensures",
        "top_let_shadow_param_zero_fallthrough_ensures",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_ne!(
            f.verdict,
            VerifyVerdict::Proved,
            "expected {name} not Proved in V2, got {f:#?}"
        );
    }

    let ok_f = rep
        .find_fn("if_inner_let_shadow_param_fallthrough_v2_ok")
        .ok_or("missing if_inner_let_shadow_param_fallthrough_v2_ok")?;
    assert_eq!(
        ok_f.verdict,
        VerifyVerdict::Proved,
        "expected if_inner_let_shadow_param_fallthrough_v2_ok Proved in V2, got {ok_f:#?}"
    );
    Ok(())
}

#[test]
fn v2_live_solver_if_match_mut_forward_alias_and_const_eval_soundness() -> Result<(), String> {
    let Some(solver) = detect_live_solver() else {
        return Ok(());
    };
    let cfg = VerifyConfig {
        lane: VerifyLane::V2,
        cvc5_path: Some(solver),
        ..VerifyConfig::default()
    };
    let src = "\
const FWD_Z: U64 = BIN_Z
const BIN_Z: U64 = 1 - 1
const U8_MAX: U8 = 255
const U8_WRAP: U8 = wrap_add(U8_MAX, 1)
const FWD_TWO: U64 = BIN_ONE + 1
const BIN_ONE: U64 = 3 - 2
const IF_NZ: U64 = if 2 > 1 { 4 } else { 0 }
const CALL_Z: U64 = zero_val()

pub struct BoxVal {
    val: U32,
}

fn reset_box(b: &mut BoxVal) -> U32 ! {} {
    b.val = 0
    0
}

fn zero_val() -> U64 ! {} {
    0
}

pub fn if_call_mut_forward_div(b: &mut BoxVal, flag: Bool) -> U32 ! {} requires b.val > 0 {
    let _z = reset_box(if flag { b } else { b })
    100 / b.val
}

pub fn match_call_mut_forward_div(b: &mut BoxVal, flag: Bool) -> U32 ! {} requires b.val > 0 {
    let _z = reset_box(match flag {
        true => b,
        false => b,
    })
    100 / b.val
}

pub fn let_if_mut_alias_write_div(b: &mut BoxVal, flag: Bool) -> U32 ! {} {
    let r = if flag { b } else { b }
    if b.val > 0 {
        r.val = 0
        return 100 / b.val
    }
    1
}

pub fn let_if_mut_alias_call_div(b: &mut BoxVal, flag: Bool) -> U32 ! {} requires b.val > 0 {
    let r = if flag { b } else { b }
    let _z = reset_box(r)
    100 / b.val
}

pub fn bin_fwd_const_vacuous_requires_div() -> U64 ! {} requires FWD_Z > 0 {
    100 / FWD_Z
}

pub fn u8_wrap_const_div(x: U64) -> U64 ! {} {
    x / U8_WRAP
}

pub fn call_const_not_tightened_div() -> U64 ! {} requires CALL_Z > 0 {
    100 / CALL_Z
}

pub fn safe_bin_fwd_const_div(x: U64) -> U64 ! {} {
    x / FWD_TWO
}

pub fn safe_if_const_div(x: U64) -> U64 ! {} {
    x / IF_NZ
}

pub fn safe_if_mut_unrelated_box(flag: Bool, a: &mut BoxVal, b: &mut BoxVal) -> U32 ! {} requires b.val > 0 {
    let _z = reset_box(if flag { a } else { a })
    100 / b.val
}
";
    let rep = verify_source("v2_mut_const.sn", src, &cfg).map_err(|d| format!("{d:?}"))?;

    for name in [
        "if_call_mut_forward_div",
        "match_call_mut_forward_div",
        "let_if_mut_alias_write_div",
        "let_if_mut_alias_call_div",
        "u8_wrap_const_div",
        "call_const_not_tightened_div",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_ne!(
            f.verdict,
            VerifyVerdict::Proved,
            "expected {name} not Proved in V2, got {f:#?}"
        );
    }

    let vac = rep
        .find_fn("bin_fwd_const_vacuous_requires_div")
        .ok_or("missing bin_fwd_const_vacuous_requires_div")?;
    assert!(
        vac.vacuous && vac.verdict == VerifyVerdict::Unknown,
        "expected bin_fwd_const_vacuous_requires_div vacuous Unknown in V2, got {vac:#?}"
    );

    for name in [
        "safe_bin_fwd_const_div",
        "safe_if_const_div",
        "safe_if_mut_unrelated_box",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            f.verdict,
            VerifyVerdict::Proved,
            "expected {name} Proved in V2, got {f:#?}"
        );
    }
    Ok(())
}

#[test]
fn v2_live_solver_non_exhaustive_match_handle_and_ensures_trap_soundness() -> Result<(), String> {
    let Some(solver) = detect_live_solver() else {
        return Ok(());
    };
    let cfg = VerifyConfig {
        lane: VerifyLane::V2,
        cvc5_path: Some(solver),
        ..VerifyConfig::default()
    };
    let src = "\
fn check_param_return_big_handle(p: Handle<U64>) -> Result<Handle<U64>, U32> ! {} {
    let idx: U32 = p.index()
    if idx < 4 {
        return Ok(Handle::new(10, 1))
    }
    Err(1)
}

pub fn non_exhaustive_int_match_handle_div(x: U64) -> U64 ! {} {
    let h: Handle<U64> = match x {
        1 => Handle::new(1, 0),
    }
    let idx: U32 = h.index()
    100 / idx
}

pub fn non_exhaustive_bool_match_handle_div(flag: Bool) -> U64 ! {} {
    let h: Handle<U64> = match flag {
        true => Handle::new(1, 0),
    }
    let idx: U32 = h.index()
    100 / idx
}

pub fn ensures_div_zero(x: U64) -> U64 ! {} ensures ((100 / x) == 0) || true {
    1
}

pub fn ensures_bounds_oob(a: [U64; 4], i: U64) -> U64 ! {} ensures (a[i] == 0) || true {
    1
}

pub fn ensures_shift_oob(s: U32) -> U64 ! {} ensures ((1 << s) == 0) || true {
    1
}

pub fn ensures_result_div_zero(x: U64) -> U64 ! {} ensures ((100 / result) == 0) || true {
    x
}

pub fn ensures_result_bounds_oob(a: [U64; 4], i: U64) -> [U64; 4] ! {} ensures (result[i] == 0) || true {
    a
}

pub fn safe_exhaustive_match_handle_div(p: Handle<U64>) -> U64 ! {} {
    let r: Result<Handle<U64>, U32> = check_param_return_big_handle(p)
    let h: Handle<U64> = match r {
        Ok(x) => x,
        Err(_) => Handle::new(1, 0),
    }
    let idx: U32 = h.index()
    100 / idx
}

pub fn safe_exhaustive_bool_match_handle_div(flag: Bool) -> U64 ! {} {
    let h: Handle<U64> = match flag {
        true => Handle::new(1, 0),
        false => Handle::new(2, 0),
    }
    let idx: U32 = h.index()
    100 / idx
}

pub fn safe_ensures_div_guarded(x: U64) -> U64 ! {} requires x >= 1 ensures ((100 / x) == 0) || true {
    1
}

pub fn safe_ensures_bounds_guarded(a: [U64; 4], i: U64) -> U64 ! {} requires i < 4 ensures (a[i] == 0) || true {
    1
}

pub fn safe_ensures_shift_guarded(s: U32) -> U64 ! {} requires s < 64 ensures ((1 << s) == 0) || true {
    1
}

pub fn safe_ensures_result_div_guarded(x: U64) -> U64 ! {} requires x >= 1 ensures ((100 / result) == 0) || true {
    x
}
";
    let rep = verify_source("v2_contracts_match.sn", src, &cfg).map_err(|d| format!("{d:?}"))?;

    for name in [
        "non_exhaustive_int_match_handle_div",
        "non_exhaustive_bool_match_handle_div",
        "ensures_div_zero",
        "ensures_bounds_oob",
        "ensures_shift_oob",
        "ensures_result_div_zero",
        "ensures_result_bounds_oob",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_ne!(
            f.verdict,
            VerifyVerdict::Proved,
            "SOUNDNESS BUG: V2 proved {name}: {f:#?}"
        );
    }

    for name in [
        "safe_exhaustive_match_handle_div",
        "safe_exhaustive_bool_match_handle_div",
        "safe_ensures_div_guarded",
        "safe_ensures_bounds_guarded",
        "safe_ensures_shift_guarded",
        "safe_ensures_result_div_guarded",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            f.verdict,
            VerifyVerdict::Proved,
            "expected {name} Proved in V2, got {f:#?}"
        );
    }
    Ok(())
}

#[test]
fn v2_live_solver_symmetric_mut_and_imm_borrow_alias_soundness() -> Result<(), String> {
    let Some(solver) = detect_live_solver() else {
        return Ok(());
    };
    let cfg = VerifyConfig {
        lane: VerifyLane::V2,
        cvc5_path: Some(solver),
        ..VerifyConfig::default()
    };
    let src = "\
pub struct BoxVal {
    val: U32,
}

fn reset_box(b: &mut BoxVal) -> U32 ! {} {
    b.val = 0
    0
}

fn peek_box(b: &BoxVal) -> U32 ! {} {
    b.val
}

pub fn let_if_mut_alias_reverse_write_div(b: &mut BoxVal, flag: Bool) -> U32 ! {} {
    let r = if flag { b } else { b }
    if r.val > 0 {
        b.val = 0
        return 100 / r.val
    }
    1
}

pub fn let_if_mut_alias_reverse_call_div(b: &mut BoxVal, flag: Bool) -> U32 ! {} {
    let r = if flag { b } else { b }
    if r.val > 0 {
        let _z = reset_box(b)
        return 100 / r.val
    }
    1
}

pub fn let_if_sibling_mut_alias_div(b: &mut BoxVal, flag: Bool) -> U32 ! {} {
    let r1 = if flag { b } else { b }
    let r2 = if flag { b } else { b }
    if r1.val > 0 {
        r2.val = 0
        return 100 / r1.val
    }
    1
}

pub fn let_if_imm_borrow_alias_write_div(flag: Bool) -> U32 ! {} {
    let local: BoxVal = BoxVal { val: 5 }
    let r = if flag { &local } else { &local }
    if r.val > 0 {
        local.val = 0
        return 100 / r.val
    }
    1
}

pub fn let_if_imm_borrow_alias_call_div(flag: Bool) -> U32 ! {} {
    let local: BoxVal = BoxVal { val: 5 }
    let r = if flag { &local } else { &local }
    if r.val > 0 {
        let _z = reset_box(&mut local)
        return 100 / r.val
    }
    1
}

pub fn let_if_local_mut_alias_reverse_write_div(flag: Bool) -> U32 ! {} {
    let local: BoxVal = BoxVal { val: 5 }
    let r = if flag { &mut local } else { &mut local }
    if r.val > 0 {
        local.val = 0
        return 100 / r.val
    }
    1
}

pub fn let_if_mut_and_imm_alias_div(flag: Bool) -> U32 ! {} {
    let local: BoxVal = BoxVal { val: 5 }
    let r_mut = if flag { &mut local } else { &mut local }
    let r_imm = if flag { &local } else { &local }
    if r_imm.val > 0 {
        r_mut.val = 0
        return 100 / r_imm.val
    }
    1
}

pub fn safe_imm_borrow_read_only_call(flag: Bool) -> U32 ! {} {
    let local: BoxVal = BoxVal { val: 5 }
    let r = if flag { &local } else { &local }
    if local.val > 0 {
        let _x = peek_box(r)
        return 100 / local.val
    }
    1
}

pub fn safe_unrelated_box_write_keeps_alias(a: &mut BoxVal, b: &mut BoxVal, flag: Bool) -> U32 ! {} {
    let r = if flag { b } else { b }
    if r.val > 0 {
        a.val = 0
        return 100 / r.val
    }
    1
}
";
    let rep = verify_source("v2_alias_closure.sn", src, &cfg).map_err(|d| format!("{d:?}"))?;

    for name in [
        "let_if_mut_alias_reverse_write_div",
        "let_if_mut_alias_reverse_call_div",
        "let_if_sibling_mut_alias_div",
        "let_if_imm_borrow_alias_write_div",
        "let_if_imm_borrow_alias_call_div",
        "let_if_local_mut_alias_reverse_write_div",
        "let_if_mut_and_imm_alias_div",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_ne!(
            f.verdict,
            VerifyVerdict::Proved,
            "SOUNDNESS BUG: V2 proved {name}: {f:#?}"
        );
    }

    for name in [
        "safe_imm_borrow_read_only_call",
        "safe_unrelated_box_write_keeps_alias",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            f.verdict,
            VerifyVerdict::Proved,
            "expected {name} Proved in V2, got {f:#?}"
        );
    }
    Ok(())
}

#[test]
fn v2_live_solver_shadowed_outer_alias_and_match_ref_and_struct_ensures_soundness()
-> Result<(), String> {
    let Some(solver) = detect_live_solver() else {
        return Ok(());
    };
    let cfg = VerifyConfig {
        lane: VerifyLane::V2,
        cvc5_path: Some(solver),
        ..VerifyConfig::default()
    };
    let src = "\
pub struct BoxVal {
    val: U32,
}

fn reset_box(b: &mut BoxVal) -> U32 ! {} {
    b.val = 0
    0
}

pub fn bug_shadowed_outer_alias_write_div(b: &mut BoxVal, flag: Bool) -> U32 ! {} {
    let r = if flag { b } else { b }
    if b.val > 0 {
        if flag {
            let b: U32 = 1
            r.val = 0
        } else {
            return 1
        }
        return 100 / b.val
    }
    1
}

pub fn bug_shadowed_outer_alias_call_div(b: &mut BoxVal, flag: Bool) -> U32 ! {} {
    let r = if flag { b } else { b }
    if b.val > 0 {
        if flag {
            let b: U32 = 1
            let _z = reset_box(r)
        } else {
            return 1
        }
        return 100 / b.val
    }
    1
}

pub fn bug_shadowed_outer_alias_ensures(b: &mut BoxVal, flag: Bool) -> U32 ! {} requires b.val > 0 ensures b.val > 0 {
    let r = if flag { b } else { b }
    if flag {
        let b: U32 = 1
        r.val = 0
    } else {
        return 1
    }
    1
}

pub fn bug_let_match_mut_alias_reverse_write_div(b: &mut BoxVal, flag: Bool) -> U32 ! {} {
    let r = match flag {
        true => b,
        false => b,
    }
    if r.val > 0 {
        b.val = 0
        return 100 / r.val
    }
    1
}

pub fn bug_let_match_imm_borrow_alias_write_div(flag: Bool) -> U32 ! {} {
    let local: BoxVal = BoxVal { val: 5 }
    let r = match flag {
        true => &local,
        false => &local,
    }
    if r.val > 0 {
        local.val = 0
        return 100 / r.val
    }
    1
}

pub fn bug_ensures_struct_ret_div_zero(b: BoxVal) -> BoxVal ! {} ensures ((100 / result.val) > 0) || true {
    b
}

pub fn safe_shadowed_outer_no_alias_mut_div(b: &mut BoxVal, flag: Bool) -> U32 ! {} {
    if b.val > 0 {
        if flag {
            let b: U32 = 1
        } else {
            return 1
        }
        return 100 / b.val
    }
    1
}
";
    let smt_report = sn_verify::emit_source_smt2(
        "v2_shadow_alias_match.sn",
        src,
        srx_sn::ir::TargetProfile::default(),
        false,
    )
    .map_err(|d| format!("emit_source_smt2 failed: {d:?}"))?;
    for name in [
        "bug_let_match_mut_alias_reverse_write_div",
        "bug_let_match_imm_borrow_alias_write_div",
        "bug_ensures_struct_ret_div_zero",
    ] {
        assert!(
            smt_report.obligations.iter().any(|o| o.fn_name == name),
            "expected at least one QF_BV obligation for {name}, got {:?}",
            smt_report.obligations
        );
    }

    let rep = verify_source("v2_shadow_alias_match.sn", src, &cfg).map_err(|d| format!("{d:?}"))?;
    for name in [
        "bug_shadowed_outer_alias_write_div",
        "bug_shadowed_outer_alias_call_div",
        "bug_shadowed_outer_alias_ensures",
        "bug_let_match_mut_alias_reverse_write_div",
        "bug_let_match_imm_borrow_alias_write_div",
        "bug_ensures_struct_ret_div_zero",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_ne!(
            f.verdict,
            VerifyVerdict::Proved,
            "SOUNDNESS BUG: V2 proved {name}: {f:#?}"
        );
    }

    let safe = rep
        .find_fn("safe_shadowed_outer_no_alias_mut_div")
        .ok_or("missing safe_shadowed_outer_no_alias_mut_div")?;
    assert_eq!(
        safe.verdict,
        VerifyVerdict::Proved,
        "expected safe_shadowed_outer_no_alias_mut_div Proved in V2, got {safe:#?}"
    );
    Ok(())
}

#[test]
fn v2_live_solver_falsify_ref_alias_no_false_refute_and_arr_struct_field_soundness()
-> Result<(), String> {
    let Some(solver) = detect_live_solver() else {
        return Ok(());
    };
    let cfg = VerifyConfig {
        lane: VerifyLane::V2,
        cvc5_path: Some(solver),
        ..VerifyConfig::default()
    };
    let src = "\
pub struct BoxVal {
    val: U32,
}

pub struct BoxU8 {
    x: U8,
}

pub struct SBox {
    x: I64,
}

pub fn safe_mut_arr_alias_write_makes_nonzero(a: &mut [U32; 4], flag: Bool) -> U32 ! {} {
    let r = if flag { a } else { a }
    a[0] = 1
    100 / r[0]
}

pub fn safe_mut_arr_write_through_alias_makes_nonzero(a: &mut [U32; 4], flag: Bool) -> U32 ! {} {
    let r = if flag { a } else { a }
    r[0] = 1
    100 / a[0]
}

pub fn safe_box_alias_write_makes_nonzero(b: &mut BoxVal, flag: Bool) -> U32 ! {} {
    let r = if flag { b } else { b }
    b.val = 1
    100 / r.val
}

pub fn safe_box_write_through_alias_makes_nonzero(b: &mut BoxVal, flag: Bool) -> U32 ! {} {
    let r = if flag { b } else { b }
    r.val = 1
    100 / b.val
}

pub fn safe_untyped_let_if_signed_cmp_u64(flag: Bool, u: U64) -> U64 ! {} {
    let x = if flag {
        let t: I64 = -1
        t
    } else {
        -1
    }
    if u == 18446744073709551615 {
        if x == u {
            return 1
        }
        return 100 / 0
    }
    1
}

pub fn safe_arr_struct_field_signed_cmp(a: [SBox; 2], u: U64) -> U64 ! {} {
    if a[0].x == -1 && u == 18446744073709551615 {
        if a[0].x == u {
            return 1
        }
        return 100 / 0
    }
    1
}

pub fn bug_arr_struct_u8_field_shift(a: [BoxU8; 2]) -> U64 ! {} {
    a[0].x << 8
}

pub fn bug_arr_struct_u8_let_field_shift(a: [BoxU8; 2]) -> U64 ! {} {
    let v = a[0].x
    v << 8
}

pub fn bug_arr_struct_field_div_zero(a: [BoxVal; 2]) -> U32 ! {} {
    100 / a[0].val
}
";
    let smt_report = sn_verify::emit_source_smt2(
        "v2_falsify_field.sn",
        src,
        srx_sn::ir::TargetProfile::default(),
        false,
    )
    .map_err(|d| format!("emit_source_smt2 failed: {d:?}"))?;
    for name in [
        "bug_arr_struct_u8_field_shift",
        "bug_arr_struct_u8_let_field_shift",
        "bug_arr_struct_field_div_zero",
    ] {
        assert!(
            smt_report.obligations.iter().any(|o| o.fn_name == name),
            "expected at least one QF_BV obligation for {name}, got {:?}",
            smt_report.obligations
        );
    }

    let rep = verify_source("v2_falsify_field.sn", src, &cfg).map_err(|d| format!("{d:?}"))?;
    for name in [
        "safe_mut_arr_alias_write_makes_nonzero",
        "safe_mut_arr_write_through_alias_makes_nonzero",
        "safe_box_alias_write_makes_nonzero",
        "safe_box_write_through_alias_makes_nonzero",
        "safe_untyped_let_if_signed_cmp_u64",
        "safe_arr_struct_field_signed_cmp",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_ne!(
            f.verdict,
            VerifyVerdict::Refuted,
            "FALSE REFUTATION: V2 refuted safe {name}: {f:#?}"
        );
    }

    for name in [
        "bug_arr_struct_u8_field_shift",
        "bug_arr_struct_u8_let_field_shift",
        "bug_arr_struct_field_div_zero",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            f.verdict,
            VerifyVerdict::Refuted,
            "expected V2 to refute {name}, got {f:#?}"
        );
    }
    Ok(())
}

#[test]
fn v2_live_solver_contract_reborrow_alias_and_if_block_let_soundness() -> Result<(), String> {
    let Some(solver) = detect_live_solver() else {
        return Ok(());
    };
    let cfg = VerifyConfig {
        lane: VerifyLane::V2,
        cvc5_path: Some(solver),
        ..VerifyConfig::default()
    };
    let src = "\
pub struct BoxVal {
    val: U32,
}

fn reset_box(b: &mut BoxVal) -> U32 ! {} {
    b.val = 0
    0
}

pub fn bug_fallback_reborrow_alias_call_div(b: &mut BoxVal, flag: Bool) -> U32 ! {}
    requires b.val > 0
    requires flag else (if true {
        let r = if flag { b } else { b }
        let _z = reset_box(r)
        100 / b.val
    } else { 1 })
{
    1
}

pub fn bug_fallback_match_reborrow_alias_call_div(b: &mut BoxVal, flag: Bool) -> U32 ! {}
    requires b.val > 0
    requires flag else (if true {
        let r = match flag {
            true => b,
            false => b,
        }
        let _z = reset_box(r)
        100 / b.val
    } else { 1 })
{
    1
}

pub fn bug_fallback_imm_borrow_alias_call_div(b: &mut BoxVal, flag: Bool) -> U32 ! {}
    requires flag else (if true {
        let r = if flag { &b } else { &b }
        if r.val > 0 {
            let _z = reset_box(b)
            100 / r.val
        } else { 1 }
    } else { 1 })
{
    1
}

pub fn bug_if_block_let_u8_shift(flag: Bool, x: U8) -> U64 ! {} {
    let v = if flag {
        let t: U8 = x
        t
    } else {
        let t: U8 = x
        t
    }
    v << 8
}

pub fn safe_if_block_let_u8_shift_v2(flag: Bool, x: U8, y: U8, k: U64) -> U64 ! {} {
    let v = if flag {
        let t: U8 = x
        t
    } else {
        let t: U8 = y
        t
    }
    v << (k & 7)
}
";
    let rep = verify_source("v2_contract_alias.sn", src, &cfg).map_err(|d| format!("{d:?}"))?;

    for name in [
        "bug_fallback_reborrow_alias_call_div",
        "bug_fallback_match_reborrow_alias_call_div",
        "bug_fallback_imm_borrow_alias_call_div",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_ne!(
            f.verdict,
            VerifyVerdict::Proved,
            "SOUNDNESS BUG: V2 proved {name}: {f:#?}"
        );
    }

    let bug_shift = rep
        .find_fn("bug_if_block_let_u8_shift")
        .ok_or_else(|| "missing bug_if_block_let_u8_shift".to_owned())?;
    assert_eq!(
        bug_shift.verdict,
        VerifyVerdict::Refuted,
        "expected V2 to refute bug_if_block_let_u8_shift, got {bug_shift:#?}"
    );

    let safe_shift = rep
        .find_fn("safe_if_block_let_u8_shift_v2")
        .ok_or_else(|| "missing safe_if_block_let_u8_shift_v2".to_owned())?;
    assert_eq!(
        safe_shift.verdict,
        VerifyVerdict::Proved,
        "expected V2 to prove safe_if_block_let_u8_shift_v2, got {safe_shift:#?}"
    );
    Ok(())
}

#[test]
fn v2_live_solver_if_let_unary_bin_and_nested_mixed_sort() -> Result<(), String> {
    let Some(solver) = detect_live_solver() else {
        return Ok(());
    };
    let cfg = VerifyConfig {
        lane: VerifyLane::V2,
        cvc5_path: Some(solver),
        ..VerifyConfig::default()
    };
    let src = "\
pub fn bug_if_let_neg_div(flag: Bool) -> I64 ! {} {
    let s = if flag {
        let t = -5
        t
    } else {
        1
    }
    100 / (s + 5)
}

pub fn safe_if_let_neg_div_v2(flag: Bool, d: I64) -> I64 ! {} requires d > 1 {
    let s = if flag {
        let t = -5
        t
    } else {
        1
    }
    s / d
}

pub fn bug_if_let_u8_div_shift(flag: Bool, a: U8) -> U64 ! {} {
    let s = if flag {
        let t = a / 2
        t
    } else {
        0
    }
    s << 32
}

pub fn safe_if_let_u8_div_shift_v2(flag: Bool, a: U8, k: U64) -> U64 ! {} {
    let s = if flag {
        let t = a / 2
        t
    } else {
        0
    }
    s << (k & 7)
}

pub fn safe_if_nested_let_mixed_shift_v2(c: Bool, d: Bool, a: U8, k: U64) -> U64 ! {} {
    let s = if c {
        let t = if d { a } else { 0 }
        t
    } else {
        0
    }
    s << (k & 7)
}

pub fn bug_if_nested_let_mixed_div(c: Bool, d: Bool, a: U8) -> U64 ! {} {
    let s = if c {
        let t = if d { a } else { 0 }
        t
    } else {
        1
    }
    100 / s
}
";
    let rep = verify_source("v2_if_let_unary_bin.sn", src, &cfg).map_err(|d| format!("{d:?}"))?;

    for name in [
        "bug_if_let_neg_div",
        "bug_if_let_u8_div_shift",
        "bug_if_nested_let_mixed_div",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            f.verdict,
            VerifyVerdict::Refuted,
            "expected V2 to refute {name}, got {f:#?}"
        );
    }

    for name in [
        "safe_if_let_neg_div_v2",
        "safe_if_let_u8_div_shift_v2",
        "safe_if_nested_let_mixed_shift_v2",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            f.verdict,
            VerifyVerdict::Proved,
            "expected V2 to prove {name}, got {f:#?}"
        );
    }
    Ok(())
}

#[test]
fn v2_live_solver_scalar_result_ensures_and_nonpath_handle_methods() -> Result<(), String> {
    let Some(solver) = detect_live_solver() else {
        return Ok(());
    };
    let cfg = VerifyConfig {
        lane: VerifyLane::V2,
        cvc5_path: Some(solver),
        ..VerifyConfig::default()
    };
    let src = "\
fn opaque_u64(x: U64) -> U64 ! {} {
    x
}

fn opaque_u8(x: U8) -> U8 ! {} {
    x
}

pub fn bug_ensures_call_scalar_ret_div_zero(x: U64) -> U64 ! {} ensures ((100 / result) == 0) || true {
    opaque_u64(x)
}

pub fn bug_arr_handle_index_div_zero(hs: [Handle<U64>; 2]) -> U64 ! {} {
    100 / hs[0].index()
}

pub fn safe_arr_handle_index_shift_v2(hs: [Handle<U64>; 2], k: U64) -> U64 ! {} {
    hs[0].index() << (k & 31)
}

pub fn safe_ensures_call_u8_ret_mask_eq(x: U8) -> U8 ! {} ensures (result & 255) == result {
    opaque_u8(x)
}
";
    let rep =
        verify_source("v2_scalar_result_handle.sn", src, &cfg).map_err(|d| format!("{d:?}"))?;

    for name in [
        "bug_ensures_call_scalar_ret_div_zero",
        "bug_arr_handle_index_div_zero",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_ne!(
            f.verdict,
            VerifyVerdict::Proved,
            "SOUNDNESS BUG: V2 proved {name}: {f:#?}"
        );
    }

    for name in [
        "safe_arr_handle_index_shift_v2",
        "safe_ensures_call_u8_ret_mask_eq",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            f.verdict,
            VerifyVerdict::Proved,
            "expected V2 to prove {name}, got {f:#?}"
        );
    }
    Ok(())
}

#[test]
fn v2_live_solver_const_if_arm_ty_and_pure_if_ite_soundness() -> Result<(), String> {
    let Some(solver) = detect_live_solver() else {
        return Ok(());
    };
    let cfg = VerifyConfig {
        lane: VerifyLane::V2,
        cvc5_path: Some(solver),
        ..VerifyConfig::default()
    };
    let src = "\
const C_I8: I8 = 1
const C_U64: U64 = 4
const C_BIG: U64 = 4294967296
const C_FLAG_ZERO: U64 = if (if true { ~C_I8 } else { ~C_I8 }) < 0 { 0 } else { 1 }
const C_VAL_ZERO: U64 = if (if false { C_U64 / 2 } else { C_BIG }) > 4294967295 { 0 } else { 1 }

pub fn bug_const_if_bitnot_i8_div(x: U64) -> U64 ! {} {
    x / C_FLAG_ZERO
}

pub fn bug_const_if_narrow_div_u32_gt_max_div(x: U64) -> U64 ! {} {
    x / C_VAL_ZERO
}

pub fn bug_if_ite_untyped_u8_trunc_div(flag: Bool, a: U8, b: U64) -> U64 ! {} requires a > 0 requires b == 256 {
    let v = if flag { a } else { as_u8_wrap(b) }
    100 / v
}

pub fn safe_if_ite_neg_ensures(flag: Bool) -> I64 ! {} ensures result < 0 {
    let s = if flag { -5 } else { -1 }
    s
}

pub fn safe_if_ite_nonzero_div(flag: Bool, x: U64) -> U64 ! {} {
    let d = if flag { 2 } else { 4 }
    x / d
}

pub fn safe_if_ite_expected_u64_no_trunc(flag: Bool, a: U8, b: U64) -> U64 ! {} requires a > 0 requires b == 256 {
    let v: U64 = if flag { a } else { b }
    100 / v
}

pub fn safe_return_if_ite_expected_u64_no_trunc(flag: Bool, a: U8, b: U64) -> U64 ! {} requires a > 0 requires b == 256 ensures result > 0 {
    if flag { a } else { b }
}
";
    let rep = verify_source("v2_const_if_ite.sn", src, &cfg).map_err(|d| format!("{d:?}"))?;

    for name in [
        "bug_const_if_bitnot_i8_div",
        "bug_const_if_narrow_div_u32_gt_max_div",
        "bug_if_ite_untyped_u8_trunc_div",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            f.verdict,
            VerifyVerdict::Refuted,
            "expected V2 to refute {name}, got {f:#?}"
        );
    }

    for name in [
        "safe_if_ite_neg_ensures",
        "safe_if_ite_nonzero_div",
        "safe_if_ite_expected_u64_no_trunc",
        "safe_return_if_ite_expected_u64_no_trunc",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            f.verdict,
            VerifyVerdict::Proved,
            "expected V2 to prove {name}, got {f:#?}"
        );
    }
    Ok(())
}

#[test]
fn v2_live_solver_arr_if_i8_add_and_mut_ref_wrap_soundness() -> Result<(), String> {
    let Some(solver) = detect_live_solver() else {
        return Ok(());
    };
    let cfg_v1 = VerifyConfig::default();
    let cfg_v2 = VerifyConfig {
        lane: VerifyLane::V2,
        cvc5_path: Some(solver),
        ..VerifyConfig::default()
    };
    let src = "\
pub fn buggy_arr_if_i8_add_div(flag: Bool, x: I8, y: U8) -> I64 ! {} {
    let arr = [if flag { x + y } else { x + y }]
    if arr[0] == 200 {
        return 100 / 0
    }
    1
}

pub fn buggy_arr_if_i8_shift(flag: Bool, x: I8, y: I8, s: U64) -> I64 ! {} requires s == 16 {
    let arr = [if flag { x } else { y }]
    arr[0] >> s
}

pub fn safe_arr_if_i8_shift(flag: Bool, x: I8, y: I8, s: U64) -> I64 ! {} requires s == 7 {
    let arr = [if flag { x } else { y }]
    arr[0] >> s
}

pub fn buggy_mut_ref_u8_assign_if_wrap_div(x: &mut U8, k: U64, flag: Bool) -> U64 ! {} requires k > 4096 && k < 10000 && (k & 255) == 0 && flag {
    x = if flag { as_u8_wrap(k) } else { 1 }
    100 / x
}
";
    let rep_v1 =
        verify_source("v2_arr_i8_mutref.sn", src, &cfg_v1).map_err(|d| format!("{d:?}"))?;
    let mut_ref_v1 = rep_v1
        .find_fn("buggy_mut_ref_u8_assign_if_wrap_div")
        .ok_or("missing buggy_mut_ref_u8_assign_if_wrap_div in v1")?;
    assert_eq!(
        mut_ref_v1.verdict,
        VerifyVerdict::Unknown,
        "expected V1 Unknown for buggy_mut_ref_u8_assign_if_wrap_div so V2 runs, got {mut_ref_v1:#?}"
    );

    let rep_v2 =
        verify_source("v2_arr_i8_mutref.sn", src, &cfg_v2).map_err(|d| format!("{d:?}"))?;

    let arr_bug = rep_v2
        .find_fn("buggy_arr_if_i8_add_div")
        .ok_or("missing buggy_arr_if_i8_add_div")?;
    assert_ne!(
        arr_bug.verdict,
        VerifyVerdict::Proved,
        "SOUNDNESS BUG: V2 must not prove buggy_arr_if_i8_add_div, got {arr_bug:#?}"
    );

    let arr_shift = rep_v2
        .find_fn("safe_arr_if_i8_shift")
        .ok_or("missing safe_arr_if_i8_shift")?;
    assert_eq!(
        arr_shift.verdict,
        VerifyVerdict::Proved,
        "expected V2 to prove safe_arr_if_i8_shift, got {arr_shift:#?}"
    );

    let arr_wide = rep_v2
        .find_fn("buggy_arr_if_i8_shift")
        .ok_or("missing buggy_arr_if_i8_shift")?;
    assert_eq!(
        arr_wide.verdict,
        VerifyVerdict::Refuted,
        "the array element is an `I8`, got {arr_wide:#?}"
    );

    let mut_ref_v2 = rep_v2
        .find_fn("buggy_mut_ref_u8_assign_if_wrap_div")
        .ok_or("missing buggy_mut_ref_u8_assign_if_wrap_div in v2")?;
    assert_eq!(
        mut_ref_v2.verdict,
        VerifyVerdict::Refuted,
        "expected V2 to refute buggy_mut_ref_u8_assign_if_wrap_div, got {mut_ref_v2:#?}"
    );
    Ok(())
}

#[test]
fn v2_live_solver_int_builtins_and_i8_div_overflow_soundness() -> Result<(), String> {
    let Some(solver) = detect_live_solver() else {
        return Ok(());
    };
    let cfg = VerifyConfig {
        lane: VerifyLane::V2,
        cvc5_path: Some(solver),
        ..VerifyConfig::default()
    };
    let src = "\
pub fn ppm_ratio_ok(diff: U64, total: U64) -> U64 ! {} requires total > 0 {
    wrap_mul(diff, 1000000) / total
}

pub fn i8_div_min_bad(a: I8, b: I8) -> I8 ! {} requires b != 0 {
    a / b
}

pub fn i8_rem_min_bad(a: I8, b: I8) -> I8 ! {} requires b != 0 {
    a % b
}

pub fn i8_rem_min_ok(a: I8, b: I8) -> I8 ! {} requires b != 0 && a > -128 {
    a % b
}

pub fn as_u8_wrap_zero_div(k: U64) -> U64 ! {} requires k > 4096 && k < 10000 && (k & 255) == 0 {
    100 / as_u8_wrap(k)
}
";
    let rep = verify_source("v2_int_builtins.sn", src, &cfg).map_err(|d| format!("{d:?}"))?;

    for name in ["ppm_ratio_ok", "i8_rem_min_ok"] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            f.verdict,
            VerifyVerdict::Proved,
            "expected V2 to prove {name}, got {f:#?}"
        );
    }

    for name in ["i8_div_min_bad", "i8_rem_min_bad", "as_u8_wrap_zero_div"] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            f.verdict,
            VerifyVerdict::Refuted,
            "expected V2 to refute {name}, got {f:#?}"
        );
    }
    Ok(())
}

#[test]
fn v2_live_solver_trap_on_overflow_soundness_and_precision() -> Result<(), String> {
    let Some(solver) = detect_live_solver() else {
        return Ok(());
    };
    let cfg = VerifyConfig {
        lane: VerifyLane::V2,
        cvc5_path: Some(solver),
        ..VerifyConfig::default()
    };
    let src = "\
pub fn u8_add_trap_wrap(x: U8) -> U8 ! {} requires x == 255 ensures result == 0 {
    x + 1
}

pub fn u8_add_assign_trap_wrap(x: U8) -> U8 ! {} requires x == 255 ensures result == 0 {
    let y: U8 = x
    y += 1
    y
}

pub fn u8_sub_trap_wrap(x: U8) -> U8 ! {} requires x == 0 ensures result == 255 {
    x - 1
}

pub fn u64_sub_trap_wrap(x: U64) -> U64 ! {} requires x == 0 ensures result == 18446744073709551615 {
    x - 1
}

pub fn i8_neg_trap_wrap(x: I8) -> I8 ! {} requires x == -128 ensures result == -128 {
    -x
}

pub fn u8_masked_add_trap_wrap(x: U8) -> U8 ! {} requires (x & 255) == 255 ensures result == 0 {
    x + 1
}

pub fn u8_trap_bounds(a: [U64; 2], x: U8) -> U64 ! {} requires x == 255 {
    a[x + 1]
}

pub fn u8_wrap_add_ok(x: U8) -> U8 ! {} requires x == 255 ensures result == 0 {
    wrap_add(x, 1)
}

pub fn as_u8_wrap_ok(x: U64) -> U8 ! {} requires x == 256 ensures result == 0 {
    as_u8_wrap(x)
}

pub fn u8_add_gt(x: U8) -> U8 ! {} ensures result > x {
    x + 1
}

pub fn u8_add_let_gt(x: U8) -> U8 ! {} ensures result > x {
    let y: U8 = x + 1
    y
}

pub fn i8_add_gt(x: I8) -> I8 ! {} ensures result > x {
    x + 1
}

pub fn u64_add_gt(x: U64) -> U64 ! {} ensures result > x {
    x + 1
}

pub fn i64_add_gt(x: I64) -> I64 ! {} ensures result > x {
    x + 1
}

pub fn u8_sub_lt(x: U8) -> U8 ! {} ensures result < x {
    x - 1
}

pub fn u8_add_ge_ops(x: U8, y: U8) -> U8 ! {} ensures result >= x && result >= y {
    x + y
}

pub fn dead_branch_trap_ok(x: U8) -> U8 ! {} requires x < 10 ensures result == 0 {
    if x == 255 {
        return x + 1
    }
    0
}

pub fn short_circuit_and_ok(x: U8) -> U8 ! {} requires x == 255 ensures result == 1 {
    if false && (x + 1) == 0 {
        return 0
    }
    1
}
";
    let rep = verify_source("v2_trap_ovf.sn", src, &cfg).map_err(|d| format!("{d:?}"))?;

    for name in [
        "u8_add_trap_wrap",
        "u8_add_assign_trap_wrap",
        "u8_sub_trap_wrap",
        "u64_sub_trap_wrap",
        "i8_neg_trap_wrap",
        "u8_masked_add_trap_wrap",
        "u8_trap_bounds",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            f.verdict,
            VerifyVerdict::Unknown,
            "expected V2 Unknown for {name}, got {f:#?}"
        );
    }

    for name in [
        "u8_wrap_add_ok",
        "as_u8_wrap_ok",
        "u8_add_gt",
        "u8_add_let_gt",
        "i8_add_gt",
        "u64_add_gt",
        "i64_add_gt",
        "u8_sub_lt",
        "u8_add_ge_ops",
        "dead_branch_trap_ok",
        "short_circuit_and_ok",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            f.verdict,
            VerifyVerdict::Proved,
            "expected V2 Proved for {name}, got {f:#?}"
        );
    }
    Ok(())
}

#[test]
fn v2_live_solver_signed_neg_branch_and_requires_trap_soundness() -> Result<(), String> {
    let Some(solver) = detect_live_solver() else {
        return Ok(());
    };
    let cfg = VerifyConfig {
        lane: VerifyLane::V2,
        cvc5_path: Some(solver),
        ..VerifyConfig::default()
    };
    let src = "\
pub fn neg_i64_gt_min(x: I64) -> I64 ! {} ensures result > -9223372036854775808 {
    -x
}

pub fn if_stmt_both_trap(c: Bool, x: U8) -> U8 ! {} requires x == 255 ensures result == 1 {
    if c {
        let _a: U8 = x + 1
    } else {
        let _b: U8 = x + 1
    }
    1
}

pub fn if_expr_multi_stmt_trap(x: U8) -> U8 ! {} requires x == 255 ensures result == 1 {
    let _y: U8 = if true {
        let t: U8 = x + 1
        t
    } else {
        0
    }
    1
}

pub fn if_single_branch_trap_ok(c: Bool, x: U8) -> U8 ! {} requires x == 255 ensures result == 1 {
    if c {
        let _a: U8 = x + 1
    }
    1
}

pub fn match_both_trap(o: Option<U8>, x: U8) -> U8 ! {} requires x == 255 ensures result == 1 {
    let _y: U8 = match o {
        Some(_) => x + 1,
        None => x + 1,
    }
    1
}

pub fn match_partial_trap_ok(o: Option<U8>, x: U8) -> U8 ! {} requires x == 255 ensures result == 1 {
    let _y: U8 = match o {
        Some(_) => x + 1,
        None => 0,
    }
    1
}

pub fn trapping_plain_requires(x: U8) -> U8 ! {} requires x == 255 requires (x + 1) > 0 ensures result == 1 {
    1
}
";
    let rep = verify_source("v2_neg_branch_traps.sn", src, &cfg).map_err(|d| format!("{d:?}"))?;

    for name in [
        "if_stmt_both_trap",
        "if_expr_multi_stmt_trap",
        "match_both_trap",
        "trapping_plain_requires",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            f.verdict,
            VerifyVerdict::Unknown,
            "expected V2 Unknown for {name}, got {f:#?}"
        );
    }
    assert!(
        rep.find_fn("trapping_plain_requires")
            .ok_or("missing trapping_plain_requires")?
            .vacuous
    );

    for name in [
        "neg_i64_gt_min",
        "if_single_branch_trap_ok",
        "match_partial_trap_ok",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            f.verdict,
            VerifyVerdict::Proved,
            "expected V2 Proved for {name}, got {f:#?}"
        );
    }
    Ok(())
}

#[test]
fn v2_live_ensures_overflow_and_clause_isolation() -> Result<(), String> {
    let Some(solver) = detect_live_solver() else {
        return Ok(());
    };
    let cfg = VerifyConfig {
        lane: VerifyLane::V2,
        cvc5_path: Some(solver),
        ..VerifyConfig::default()
    };
    let src = "\
pub fn bad_add(x: U8) -> U8 ! {} ensures (x + 1) <= 255 {
    0
}

pub fn multi_leak(x: U8) -> U8 ! {} ensures (x + 1) >= 1 ensures (x & 255) < 255 {
    x
}

pub fn ok_guarded_add(x: U8) -> U8 ! {} requires x < 255 ensures (x + 1) <= 255 {
    0
}

pub fn ok_disj_add(x: U8) -> U8 ! {} ensures (x == 255) || ((x + 1) <= 255) {
    0
}
";
    let rep = verify_source("v2_ensures_overflow.sn", src, &cfg).map_err(|d| format!("{d:?}"))?;

    for name in ["bad_add", "multi_leak"] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_ne!(
            f.verdict,
            VerifyVerdict::Proved,
            "expected V2 not Proved for {name}, got {f:#?}"
        );
    }
    for name in ["ok_guarded_add", "ok_disj_add"] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            f.verdict,
            VerifyVerdict::Proved,
            "expected V2 Proved for {name}, got {f:#?}"
        );
    }
    Ok(())
}

#[test]
fn v2_live_div_rem_shift_vacuous_requires_and_ensures_traps() -> Result<(), String> {
    let Some(solver) = detect_live_solver() else {
        return Ok(());
    };
    let cfg = VerifyConfig {
        lane: VerifyLane::V2,
        cvc5_path: Some(solver),
        ..VerifyConfig::default()
    };
    let src = "\
pub fn vac_div_zero_bw(x: U8, y: U8) -> U8 ! {} requires (x & 255) == 1 requires (x / y) == 255 ensures result == 1 {
    if y == 0 {
        return 1
    }
    0
}

pub fn vac_shl_bw(x: U8, s: U8) -> U8 ! {} requires (s & 255) == 8 requires (x << s) == 0 ensures result == 0 {
    0
}

pub fn vac_rem_min_bw(x: I8) -> I8 ! {} requires (x & 255) == 128 requires (x % -1) == 0 ensures result == 0 {
    0
}

pub fn bad_div_ens(x: U8, y: U8) -> U8 ! {} ensures ((x / y) == 255) || (y != 0) {
    0
}

pub fn bad_shl_ens(x: U8, s: U8) -> U8 ! {} ensures ((x << s) == 0) || (s < 8) {
    0
}

pub fn ok_disj_div_ens(x: U8, y: U8) -> U8 ! {} ensures (y == 0) || ((x / y) <= 255) {
    0
}

pub fn ok_disj_req_div(x: U8) -> U8 ! {} requires (x == 0) || ((1 / x) == 0) ensures result == 0 {
    0
}

pub fn ok_and_req_div(x: U8) -> U8 ! {} requires (x != 0) && ((10 / x) == 2) ensures result == 0 {
    0
}
";
    let rep = verify_source("v2_div_shift_traps.sn", src, &cfg).map_err(|d| format!("{d:?}"))?;

    for name in ["vac_div_zero_bw", "vac_shl_bw", "vac_rem_min_bw"] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(f.verdict, VerifyVerdict::Unknown, "{name}: {f:#?}");
        assert!(f.vacuous, "expected vacuous=true for {name}: {f:#?}");
    }

    for name in ["bad_div_ens", "bad_shl_ens"] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_ne!(
            f.verdict,
            VerifyVerdict::Proved,
            "expected V2 not Proved for {name}, got {f:#?}"
        );
    }

    for name in ["ok_disj_div_ens", "ok_disj_req_div", "ok_and_req_div"] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            f.verdict,
            VerifyVerdict::Proved,
            "expected V2 Proved for {name}, got {f:#?}"
        );
    }
    Ok(())
}

#[test]
fn v2_live_index_field_and_handle_trap_guards_soundness() -> Result<(), String> {
    let Some(solver) = detect_live_solver() else {
        return Ok(());
    };
    let cfg = VerifyConfig {
        lane: VerifyLane::V2,
        cvc5_path: Some(solver),
        ..VerifyConfig::default()
    };
    let src = "\
pub struct BoxU8 {
    x: U8,
}

pub fn vac_idx_oob_bw(a: [U8; 4], i: U8) -> U8 ! {} requires (i & 255) == 4 requires a[i] == 0 ensures result == 0 {
    0
}

pub fn vac_idx_ovf_bw(a: [U8; 4], x: U8) -> U8 ! {} requires (x & 255) == 255 requires a[x + 1] == 0 ensures result == 0 {
    0
}

pub fn vac_field_idx_oob_bw(s: [BoxU8; 4], i: U8) -> U8 ! {} requires (i & 255) == 4 requires s[i].x == 0 ensures result == 0 {
    0
}

pub fn bad_idx_ovf_ens(a: [U8; 4], x: U8) -> U8 ! {} requires (x == 0) || (x == 255) ensures (a[x + 1] == 0) || true {
    0
}

pub fn bad_field_idx_ovf_ens(s: [BoxU8; 4], x: U8) -> U8 ! {} requires (x == 0) || (x == 255) ensures (s[x + 1].x == 0) || true {
    0
}

pub fn body_handle_idx_ovf_if(hs: [Handle<U64>; 4], x: U8) -> U8 ! {} requires (x & 255) == 255 ensures result == 1 {
    if hs[x + 1].index() == 0 {
        return 1
    }
    1
}

pub fn ok_disj_idx_ens(a: [U8; 4], i: U8) -> U8 ! {} ensures (i >= 4) || ((a[i] == 0) || true) {
    0
}

pub fn ok_req_guarded_idx_ens(a: [U8; 4], i: U8) -> U8 ! {} requires i < 4 ensures (a[i] == 0) || true {
    0
}

pub fn ok_req_disj_idx(a: [U8; 4], i: U8) -> U8 ! {} requires (i == 4) || (a[i] == 0) ensures result == 0 {
    0
}
";
    let rep = verify_source("v2_index_traps.sn", src, &cfg).map_err(|d| format!("{d:?}"))?;

    for name in ["vac_idx_oob_bw", "vac_idx_ovf_bw", "vac_field_idx_oob_bw"] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(f.verdict, VerifyVerdict::Unknown, "{name}: {f:#?}");
        assert!(f.vacuous, "expected vacuous=true for {name}: {f:#?}");
    }

    for name in [
        "bad_idx_ovf_ens",
        "bad_field_idx_ovf_ens",
        "body_handle_idx_ovf_if",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_ne!(
            f.verdict,
            VerifyVerdict::Proved,
            "expected V2 not Proved for {name}, got {f:#?}"
        );
    }

    for name in [
        "ok_disj_idx_ens",
        "ok_req_guarded_idx_ens",
        "ok_req_disj_idx",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            f.verdict,
            VerifyVerdict::Proved,
            "expected V2 Proved for {name}, got {f:#?}"
        );
    }
    Ok(())
}

#[test]
fn v2_live_shortcircuit_and_opaque_if_trap_guards_soundness() -> Result<(), String> {
    let Some(solver) = detect_live_solver() else {
        return Ok(());
    };
    let cfg = VerifyConfig {
        lane: VerifyLane::V2,
        cvc5_path: Some(solver),
        ..VerifyConfig::default()
    };
    let src = "\
fn coin(x: U8) -> Bool ! {} {
    x == 0
}

pub fn expr_stmt_and_always_trap(x: U8) -> U8 ! {} requires (x & 255) == 255 ensures (result & 1) == 1 {
    (x == 255) && ((x + 1) > 0)
    1
}

pub fn expr_stmt_and_always_trap_plain(x: U8) -> U8 ! {} requires x == 255 ensures result == 1 {
    (x == 255) && ((x + 1) > 0)
    1
}

pub fn expr_stmt_or_always_trap(x: U8) -> U8 ! {} requires (x & 255) == 255 ensures (result & 1) == 1 {
    (x != 255) || ((x + 1) > 0)
    1
}

pub fn if_opaque_cond_both_trap(x: U8) -> U8 ! {} requires (x & 255) == 255 ensures (result & 1) == 1 {
    if coin(x) {
        let _a: U8 = x + 1
    } else {
        let _b: U8 = x + 1
    }
    1
}

pub fn let_if_opaque_cond_both_trap(x: U8) -> U8 ! {} requires (x & 255) == 255 ensures (result & 1) == 1 {
    let _v: U8 = if coin(x) {
        x + 1
    } else {
        x + 1
    }
    1
}

pub fn ok_expr_stmt_and_guarded(x: U8) -> U8 ! {} ensures result == 1 {
    (x < 255) && ((x + 1) > 0)
    1
}

pub fn ok_expr_stmt_or_guarded(x: U8) -> U8 ! {} ensures result == 1 {
    (x == 255) || ((x + 1) > 0)
    1
}

pub fn ok_if_opaque_one_branch_trap(x: U8) -> U8 ! {} requires (x & 255) == 255 ensures (result & 1) == 1 {
    if coin(x) {
        let _a: U8 = x + 1
    } else {
        let _b: U8 = 1
    }
    1
}

pub fn ok_mut_in_trapping_if(x: U8) -> U8 ! {} requires x < 255 ensures result <= 255 {
    let y: U8 = x
    if x < 255 {
        y = x + 1
    } else {
        y = 0
    }
    y
}
";
    let rep =
        verify_source("v2_shortcircuit_opaque_if.sn", src, &cfg).map_err(|d| format!("{d:?}"))?;

    for name in [
        "expr_stmt_and_always_trap",
        "expr_stmt_and_always_trap_plain",
        "expr_stmt_or_always_trap",
        "if_opaque_cond_both_trap",
        "let_if_opaque_cond_both_trap",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_ne!(
            f.verdict,
            VerifyVerdict::Proved,
            "expected V2 not Proved for {name}, got {f:#?}"
        );
    }

    for name in [
        "ok_expr_stmt_and_guarded",
        "ok_expr_stmt_or_guarded",
        "ok_if_opaque_one_branch_trap",
        "ok_mut_in_trapping_if",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            f.verdict,
            VerifyVerdict::Proved,
            "expected V2 Proved for {name}, got {f:#?}"
        );
    }
    Ok(())
}

#[test]
fn v2_live_while_break_and_proved_trap_reachability_soundness() -> Result<(), String> {
    let Some(solver) = detect_live_solver() else {
        return Ok(());
    };
    let cfg = VerifyConfig {
        lane: VerifyLane::V2,
        cvc5_path: Some(solver),
        ..VerifyConfig::default()
    };
    let src = "\
pub fn buggy_while_break_div_zero(x: U8) -> U8 ! {} requires x == 0 {
    let y: U8 = x
    while (y + 1) < 5 {
        y = 255
        break
    }
    100 / (255 - y)
}

pub fn buggy_while_break_ensures(x: U8) -> U8 ! {} requires x == 0 ensures result < 255 {
    let y: U8 = x
    while (y + 1) < 5 {
        y = 255
        break
    }
    y
}

pub fn ok_while_no_break_cond_guard(x: U8) -> U8 ! {} requires x < 5 ensures result < 255 {
    let y: U8 = x
    while (y + 1) < 5 {
        y = y + 1
    }
    y
}

pub fn buggy_v2_bitwise_req_body_trap(x: U8) -> U8 ! {} requires (x & 255) == 255 ensures result == 1 {
    let _y: U8 = x + 1
    1
}

pub fn buggy_v2_bitwise_let_trap(x: U8) -> U8 ! {} ensures result == 1 {
    let y: U8 = x | 255
    let _z: U8 = y + 1
    1
}

pub fn buggy_v2_expr_stmt_and_plain_ensures(x: U8) -> U8 ! {} requires (x & 255) == 255 ensures result == 1 {
    (x == 255) && ((x + 1) > 0)
    1
}

pub fn ok_v2_bitwise_req_safe_body(x: U8) -> U8 ! {} requires (x & 255) == 254 ensures result == 1 {
    let _y: U8 = x + 1
    1
}
";
    let rep =
        verify_source("v2_while_break_proved_traps.sn", src, &cfg).map_err(|d| format!("{d:?}"))?;

    for name in ["buggy_while_break_div_zero", "buggy_while_break_ensures"] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_ne!(
            f.verdict,
            VerifyVerdict::Proved,
            "expected V2 not Proved for {name}, got {f:#?}"
        );
    }

    for name in [
        "buggy_v2_bitwise_req_body_trap",
        "buggy_v2_bitwise_let_trap",
        "buggy_v2_expr_stmt_and_plain_ensures",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            f.verdict,
            VerifyVerdict::Unknown,
            "expected V2 Unknown for {name}, got {f:#?}"
        );
    }

    for name in [
        "ok_while_no_break_cond_guard",
        "ok_v2_bitwise_req_safe_body",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            f.verdict,
            VerifyVerdict::Proved,
            "expected V2 Proved for {name}, got {f:#?}"
        );
    }
    Ok(())
}

#[test]
fn v2_live_expr_may_trap_fail_closed_and_mut_ref_add_assign() -> Result<(), String> {
    let Some(solver) = detect_live_solver() else {
        return Ok(());
    };
    let cfg = VerifyConfig {
        lane: VerifyLane::V2,
        cvc5_path: Some(solver),
        ..VerifyConfig::default()
    };
    let src = "\
fn check_req(a: U8) -> U8 ! {} requires (a == 0) || true ensures result == 1 {
    1
}

fn boom(x: U8) -> U8 ! {} {
    x + 1
}

pub fn caller_if_arg_trap(c: Bool, x: U8) -> U8 ! {} requires x == 255 ensures result == 1 {
    let r: U8 = check_req(if c { x + 1 } else { 0 })
    r
}

pub fn caller_boom_arg_trap(x: U8) -> U8 ! {} requires x == 255 ensures result == 1 {
    let r: U8 = check_req(boom(x))
    r
}

pub fn ok_caller_safe_wrap_arg(x: U8) -> U8 ! {} ensures result == 1 {
    let r: U8 = check_req(wrap_add(x, 1))
    r
}

pub fn buggy_mut_ref_u8_add_assign_div(x: &mut U8) -> U64 ! {} requires x < 10 {
    x += 1
    100 / (x - 1)
}
";
    let rep =
        verify_source("v2_fail_closed_mut_ref.sn", src, &cfg).map_err(|d| format!("{d:?}"))?;

    for name in ["caller_if_arg_trap", "caller_boom_arg_trap"] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            f.verdict,
            VerifyVerdict::Unknown,
            "expected V2 Unknown for {name}, got {f:#?}"
        );
    }

    let ok = rep
        .find_fn("ok_caller_safe_wrap_arg")
        .ok_or("missing ok_caller_safe_wrap_arg")?;
    assert_eq!(ok.verdict, VerifyVerdict::Proved, "{ok:#?}");

    let buggy_mut = rep
        .find_fn("buggy_mut_ref_u8_add_assign_div")
        .ok_or("missing buggy_mut_ref_u8_add_assign_div")?;
    assert_eq!(buggy_mut.verdict, VerifyVerdict::Refuted, "{buggy_mut:#?}");
    Ok(())
}

#[test]
fn v2_live_lit_if_and_index_assign_trap_guards() -> Result<(), String> {
    let Some(solver) = detect_live_solver() else {
        return Ok(());
    };
    let cfg = VerifyConfig {
        lane: VerifyLane::V2,
        cvc5_path: Some(solver),
        ..VerifyConfig::default()
    };
    let src = "\
pub fn buggy_if_lit_wrap(c: Bool, x: U8) -> U64 ! {} requires x == 255 ensures result == 256 {
    wrap_add(x, if c { 1 } else { 1 })
}

pub fn buggy_if_lit_u8_trap(c: Bool, x: U8) -> U64 ! {} requires x == 255 ensures result >= 256 {
    x + (if c { 1 } else { 2 })
}

pub fn buggy_index_assign_bitwise_oob_trap(a: &mut [U8; 4], i: U32) -> U8 ! {} requires (i & 7) == 4 ensures (result & 1) == 1 {
    a[i] = 1
    1
}

pub fn buggy_index_assign_compound_div_zero_trap(a: &mut [U8; 4]) -> U8 ! {} ensures (result & 1) == 1 {
    a[0] /= 0
    1
}
";
    let rep = verify_source("v2_lit_if_idxassign.sn", src, &cfg).map_err(|d| format!("{d:?}"))?;

    let wrap_if = rep
        .find_fn("buggy_if_lit_wrap")
        .ok_or("missing buggy_if_lit_wrap")?;
    assert_eq!(wrap_if.verdict, VerifyVerdict::Refuted, "{wrap_if:#?}");

    let trap_if = rep
        .find_fn("buggy_if_lit_u8_trap")
        .ok_or("missing buggy_if_lit_u8_trap")?;
    assert_ne!(trap_if.verdict, VerifyVerdict::Proved, "{trap_if:#?}");

    for name in [
        "buggy_index_assign_bitwise_oob_trap",
        "buggy_index_assign_compound_div_zero_trap",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        let ens = f
            .obligations
            .iter()
            .find(|o| o.kind == sn_verify::ObligationKind::Ensures)
            .ok_or_else(|| format!("{name} missing Ensures obligation: {f:#?}"))?;
        assert_eq!(
            ens.status,
            sn_verify::ObligationStatus::Unknown,
            "{name} Ensures must be Unknown in V2, got {f:#?}"
        );
    }
    Ok(())
}

#[test]
fn v2_live_conj_requires_and_trapping_else_guard_vacuity() -> Result<(), String> {
    let Some(solver) = detect_live_solver() else {
        return Ok(());
    };
    let cfg = VerifyConfig {
        lane: VerifyLane::V2,
        cvc5_path: Some(solver),
        ..VerifyConfig::default()
    };
    let src = "\
pub fn buggy_v2_conj_vacuous_requires_div(x: U64, y: U64, h: Handle<U64>) -> U64 ! {} requires ((x ^ 1) == x) && (h == h) && (y > 0) {
    10 / y
}

pub fn buggy_v2_conj_trapping_requires_div(x: U8, y: U64, h: Handle<U64>) -> U64 ! {} requires ((x & 255) == 255) && ((x + 1) > 0) && (h == h) && (y > 0) {
    10 / y
}

pub fn buggy_v2_requires_else_always_traps(x: U8) -> U8 ! {} requires (x & 255) == 255 requires (x + 1) > 0 else 0 ensures result == 1 {
    1
}

pub fn buggy_v2_only_requires_else_always_traps(x: U8) -> U8 ! {} requires ((x | 255) + 1) > 0 else 0 ensures result == 1 {
    1
}

pub fn ok_v2_chained_requires_else_guarded_add(x: U8) -> U8 ! {} requires x < 255 else 0 requires (x + 1) > 0 else 0 ensures result == 1 {
    1
}

pub fn ok_v2_else_before_disjoint_plain_requires(x: U8) -> U8 ! {} requires x < 255 else 0 requires x == 255 ensures result == 0 {
    0
}

pub fn ok_v2_opaque_else_before_trapping_else(x: U8, h: Handle<U64>) -> U8 ! {} requires h == h else 0 requires (x + 1) > 0 else 0 ensures result == 1 {
    1
}
";
    let rep =
        verify_source("v2_conj_req_else_vacuous.sn", src, &cfg).map_err(|d| format!("{d:?}"))?;

    for name in [
        "buggy_v2_conj_vacuous_requires_div",
        "buggy_v2_conj_trapping_requires_div",
        "buggy_v2_requires_else_always_traps",
        "buggy_v2_only_requires_else_always_traps",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(f.verdict, VerifyVerdict::Unknown, "{name}: {f:#?}");
        assert!(f.vacuous, "expected {name} vacuous, got {f:#?}");
        assert!(
            f.obligations
                .iter()
                .any(|o| o.kind == sn_verify::ObligationKind::VacuousRequires),
            "expected VacuousRequires on {name}, got {f:#?}"
        );
    }

    for name in [
        "ok_v2_chained_requires_else_guarded_add",
        "ok_v2_else_before_disjoint_plain_requires",
        "ok_v2_opaque_else_before_trapping_else",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            f.verdict,
            VerifyVerdict::Proved,
            "expected {name} Proved, got {f:#?}"
        );
    }
    Ok(())
}

#[test]
fn v2_live_bitnot_signed_lit_and_narrow_for_range_soundness() -> Result<(), String> {
    let Some(solver) = detect_live_solver() else {
        return Ok(());
    };
    let cfg = VerifyConfig {
        lane: VerifyLane::V2,
        cvc5_path: Some(solver),
        ..VerifyConfig::default()
    };
    let src = "\
pub fn buggy_bitnot_neg_lit_cmp() -> Bool ! {} ensures result == false {
    (~(-0)) < 0
}

pub fn buggy_bitnot_signed_for_lit() -> U64 ! {} ensures result == 0 {
    for i in (-1)..2 {
        if (~i) < 0 {
            return 1
        }
    }
    0
}

pub fn buggy_for_u8_end_255_oob(a: [U64; 50], x: U8) -> U64 ! {} requires x == 0 {
    for i in x..255 {
        let _v: U64 = a[i]
    }
    0
}

pub fn buggy_u8_div_assign_neg_i8(x: U8, y: I8) -> U8 ! {} requires x == 10 requires y == -2 {
    let a: U8 = x
    a /= y
    a
}

pub fn ok_for_u8_end_255(a: [U64; 255], x: U8) -> U64 ! {} {
    for i in x..255 {
        return a[i]
    }
    0
}
";
    let rep = verify_source("v2_bitnot_forrange.sn", src, &cfg).map_err(|d| format!("{d:?}"))?;

    for name in [
        "buggy_bitnot_neg_lit_cmp",
        "buggy_bitnot_signed_for_lit",
        "buggy_for_u8_end_255_oob",
        "buggy_u8_div_assign_neg_i8",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            f.verdict,
            VerifyVerdict::Refuted,
            "expected {name} Refuted in V2, got {f:#?}"
        );
    }

    let ok_f = rep
        .find_fn("ok_for_u8_end_255")
        .ok_or("missing ok_for_u8_end_255")?;
    assert_eq!(
        ok_f.verdict,
        VerifyVerdict::Proved,
        "expected ok_for_u8_end_255 Proved in V2, got {ok_f:#?}"
    );
    Ok(())
}

#[test]
fn v2_live_module_const_initializer_trap_soundness() -> Result<(), String> {
    let Some(solver) = detect_live_solver() else {
        return Ok(());
    };
    let cfg = VerifyConfig {
        lane: VerifyLane::V2,
        cvc5_path: Some(solver),
        ..VerifyConfig::default()
    };
    let src = "\
const BOOM_DIV: U64 = 1 / 0
const ONE_U64: U64 = 1
const BOOM_SHL: U64 = ONE_U64 << 64
const A_200: U8 = 200
const BOOM_ADD: U8 = A_200 + 100
const BOOM_IDX: U64 = [0; 2][5]
const SAFE_ARR: [U8; 2] = [1, 2]

pub fn buggy_const_div_zero_body() -> U64 ! {} {
    BOOM_DIV
}

pub fn buggy_const_shl_oob_ensures() -> U64 ! {} ensures (BOOM_SHL == 0) || true {
    0
}

pub fn buggy_const_idx_oob_body() -> U64 ! {} {
    BOOM_IDX
}

pub fn buggy_const_add_ovf_ensures() -> U8 ! {} ensures result == 1 {
    let _x: U8 = BOOM_ADD
    1
}

pub fn buggy_const_div_zero_in_requires() -> U64 ! {} requires (BOOM_DIV == 0) || true {
    10 / 0
}

pub fn ok_shadowed_boom_const() -> U64 ! {} ensures result == 1 {
    let BOOM_DIV: U64 = 1
    BOOM_DIV
}

pub fn ok_safe_arr_const() -> U8 ! {} ensures result == 1 {
    let _a: [U8; 2] = SAFE_ARR
    1
}
";
    let rep = verify_source("v2_const_traps.sn", src, &cfg).map_err(|d| format!("{d:?}"))?;

    for name in [
        "buggy_const_div_zero_body",
        "buggy_const_shl_oob_ensures",
        "buggy_const_idx_oob_body",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            f.verdict,
            VerifyVerdict::Refuted,
            "expected {name} Refuted in V2, got {f:#?}"
        );
    }

    let add_f = rep
        .find_fn("buggy_const_add_ovf_ensures")
        .ok_or("missing buggy_const_add_ovf_ensures")?;
    assert_eq!(add_f.verdict, VerifyVerdict::Unknown, "{add_f:#?}");

    let vac_f = rep
        .find_fn("buggy_const_div_zero_in_requires")
        .ok_or("missing buggy_const_div_zero_in_requires")?;
    assert_eq!(vac_f.verdict, VerifyVerdict::Unknown, "{vac_f:#?}");
    assert!(vac_f.vacuous, "expected vacuous in V2, got {vac_f:#?}");

    for name in ["ok_shadowed_boom_const", "ok_safe_arr_const"] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            f.verdict,
            VerifyVerdict::Proved,
            "expected {name} Proved in V2, got {f:#?}"
        );
    }
    Ok(())
}

#[test]
fn v2_live_wide_operand_arith_div_and_const_arr_soundness() -> Result<(), String> {
    let Some(solver) = detect_live_solver() else {
        return Ok(());
    };
    let cfg = VerifyConfig {
        lane: VerifyLane::V2,
        cvc5_path: Some(solver),
        strict_no_trap: true,
        ..VerifyConfig::default()
    };
    let src = "\
const BOOM_DIV: U64 = 1 / 0
const BOOM_ARR: [U8; 2] = [1 / 0, 2]
const BOOM_MIXED: I64 = ((~0) << 63) + (-1)
const OK_BITNOT_I8: I8 = (~0) + (-1)

pub fn buggy_bitnot_shl_i64_add(y: I64) -> I64 ! {} requires y == -1 ensures result == 9223372036854775807 {
    ((~0) << 63) + y
}

pub fn buggy_bitnot_shl_i8_add(y: I8) -> I8 ! {} requires y == 0 ensures result == 0 {
    ((~0) << 8) + y
}

pub fn buggy_bitnot_shl_i8_div_ovf(y: I8) -> I8 ! {} requires y == -1 {
    ((~0) << 8) / y
}

pub fn buggy_bitnot_shl_u8_div_narrow(y: U8) -> Bool ! {} requires y == 2 ensures result {
    if (((~0) << 8) / y) > 255 {
        return true
    }
    false
}

pub fn buggy_const_arr_ensures() -> U8 ! {} ensures (BOOM_ARR[0] == 0) || true {
    0
}

pub fn buggy_const_mixed_add_body() -> I64 ! {} {
    BOOM_MIXED
}

pub fn buggy_req_shortcircuit_const_div_vacuous(x: U64) -> U64 ! {} requires (x != x) || (BOOM_DIV == 0) {
    10 / 0
}

pub fn ok_bitnot_shl_u8_div_exact(y: U8) -> U8 ! {} requires y == 2 ensures result == 128 {
    ((~0) << 8) / y
}

pub fn ok_const_bitnot_i8() -> I8 ! {} ensures result == -2 {
    OK_BITNOT_I8
}
";
    let rep = verify_source("v2_wide_arith_div.sn", src, &cfg).map_err(|d| format!("{d:?}"))?;

    for name in [
        "buggy_bitnot_shl_i64_add",
        "buggy_bitnot_shl_i8_add",
        "buggy_bitnot_shl_i8_div_ovf",
        "buggy_const_arr_ensures",
        "buggy_const_mixed_add_body",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_ne!(
            f.verdict,
            VerifyVerdict::Proved,
            "expected {name} NOT Proved in V2, got {f:#?}"
        );
    }

    let u8_div = rep
        .find_fn("buggy_bitnot_shl_u8_div_narrow")
        .ok_or("missing buggy_bitnot_shl_u8_div_narrow")?;
    assert_eq!(
        u8_div.verdict,
        VerifyVerdict::Refuted,
        "expected buggy_bitnot_shl_u8_div_narrow Refuted in V2, got {u8_div:#?}"
    );

    let vac_f = rep
        .find_fn("buggy_req_shortcircuit_const_div_vacuous")
        .ok_or("missing buggy_req_shortcircuit_const_div_vacuous")?;
    assert_eq!(vac_f.verdict, VerifyVerdict::Unknown, "{vac_f:#?}");
    assert!(vac_f.vacuous, "expected vacuous in V2, got {vac_f:#?}");

    for name in ["ok_bitnot_shl_u8_div_exact", "ok_const_bitnot_i8"] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            f.verdict,
            VerifyVerdict::Proved,
            "expected {name} Proved in V2, got {f:#?}"
        );
    }
    Ok(())
}

#[test]
fn v2_live_neg_literal_wrap_and_for_var_soundness() -> Result<(), String> {
    let Some(solver) = detect_live_solver() else {
        return Ok(());
    };
    let src = "\
pub fn buggy_neg_bitnot_div_zero() -> I64 ! {} {
    if (-(~0)) < 0 {
        return 0
    }
    10 / 0
}

pub fn buggy_for_neg_i64_min() -> I64 ! {} ensures result == 0 {
    for i in (-9223372036854775808)..(-9223372036854775807) {
        if (-i) < 0 {
            return 0
        }
    }
    1
}

pub fn safe_neg_bitnot_eq_one() -> Bool ! {} ensures result {
    (-( ~0 )) == 1
}
";
    let strict_cfg = VerifyConfig {
        lane: VerifyLane::V2,
        cvc5_path: Some(solver.clone()),
        strict_no_trap: true,
        ..VerifyConfig::default()
    };
    let rep = verify_source("v2_neg_lit.sn", src, &strict_cfg).map_err(|d| format!("{d:?}"))?;
    for name in ["buggy_neg_bitnot_div_zero", "buggy_for_neg_i64_min"] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_ne!(
            f.verdict,
            VerifyVerdict::Proved,
            "expected {name} NOT Proved in V2 (strict_no_trap=true), got {f:#?}"
        );
    }
    let ok = rep
        .find_fn("safe_neg_bitnot_eq_one")
        .ok_or("missing safe_neg_bitnot_eq_one")?;
    assert_eq!(
        ok.verdict,
        VerifyVerdict::Proved,
        "expected safe_neg_bitnot_eq_one Proved in V2, got {ok:#?}"
    );

    let non_strict_cfg = VerifyConfig {
        lane: VerifyLane::V2,
        cvc5_path: Some(solver),
        strict_no_trap: false,
        ..VerifyConfig::default()
    };
    let rep2 =
        verify_source("v2_neg_lit_ns.sn", src, &non_strict_cfg).map_err(|d| format!("{d:?}"))?;
    let f2 = rep2
        .find_fn("buggy_for_neg_i64_min")
        .ok_or("missing buggy_for_neg_i64_min")?;
    assert_ne!(
        f2.verdict,
        VerifyVerdict::Proved,
        "expected buggy_for_neg_i64_min NOT Proved in V2 (strict_no_trap=false), got {f2:#?}"
    );
    Ok(())
}
