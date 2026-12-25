//! Tests for SARIF 2.1.0 and compact `--summary` output in `crates/sn-verify`.

use sn_verify::{VerifyConfig, verify_source};
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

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
            "shulni-sn-verify-sarif-{tag}-{}-{nanos}",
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

fn assert_balanced_json(raw: &str) {
    let mut braces = 0i64;
    let mut brackets = 0i64;
    let mut in_str = false;
    let mut escaped = false;
    for ch in raw.chars() {
        if in_str {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_str = false;
            }
            continue;
        }
        match ch {
            '"' => in_str = true,
            '{' => braces += 1,
            '}' => {
                braces -= 1;
                assert!(braces >= 0, "unbalanced '}}' in:\n{raw}");
            }
            '[' => brackets += 1,
            ']' => {
                brackets -= 1;
                assert!(brackets >= 0, "unbalanced ']' in:\n{raw}");
            }
            _ => {}
        }
    }
    assert!(!in_str, "unclosed string in:\n{raw}");
    assert_eq!(braces, 0, "unbalanced '{{' in:\n{raw}");
    assert_eq!(brackets, 0, "unbalanced '[' in:\n{raw}");
}

#[test]
fn sarif_output_is_valid_2_1_0_with_k_inv_12_hygiene() -> Result<(), String> {
    let src = "\
@no_trap
@trusted_extern
extern fn ext_opaque(x: U64) -> U64 ! {}

pub fn ok_fn(a: [U64; 4], i: U32) -> U64 ! {} requires i < 4 {
    a[i]
}

pub fn bad_fn(a: [U64; 4], i: U32) -> U64 ! {} requires i <= 4 {
    a[i]
}

@no_trap
pub fn nt_unk(x: U64) -> U64 ! {} ensures result < 10 {
    ext_opaque(x)
}

pub struct Buf4 {
    len: U32,
    data: [U64; 4],
}

pub fn reg_unk(b: &Buf4, i: U32) -> U64 ! {} requires i < b.len {
    b.data[i]
}
";
    let report = verify_source("demo.sn", src, &VerifyConfig::default())
        .map_err(|d| format!("check failed: {d:?}"))?;
    let sarif = report.to_sarif("/Users/alice/secret/demo.sn");
    assert_balanced_json(&sarif);
    assert!(sarif.contains("\"version\":\"2.1.0\""), "got:\n{sarif}");
    assert!(
        sarif.contains("\"$schema\":\"https://json.schemastore.org/sarif-2.1.0.json\""),
        "got:\n{sarif}"
    );
    assert!(sarif.contains("\"uri\":\"demo.sn\""), "got:\n{sarif}");
    assert!(
        !sarif.contains("/Users/") && !sarif.contains("alice"),
        "host path leaked in SARIF:\n{sarif}"
    );
    assert!(sarif.contains("\"ruleId\":\"OBL_BOUNDS\""), "got:\n{sarif}");
    assert!(sarif.contains("\"level\":\"error\""), "got:\n{sarif}");
    assert!(sarif.contains("\"level\":\"warning\""), "got:\n{sarif}");
    assert!(sarif.contains("\"level\":\"note\""), "got:\n{sarif}");

    let sum = report.summary();
    assert_eq!(sum.total_fns, 4);
    assert_eq!(sum.proved_fns, 1);
    assert_eq!(sum.refuted_fns, 1);
    assert_eq!(sum.unknown_fns, 2);
    assert_eq!(sum.no_trap_fns, 1);
    assert_eq!(sum.no_trap_proved_fns, 0);
    let txt = sum.to_text("/Users/alice/secret/demo.sn");
    assert!(txt.contains("summary[demo.sn]:"), "got: {txt}");
    assert!(!txt.contains("/Users/"), "host path leaked: {txt}");
    Ok(())
}

#[test]
fn cli_sarif_and_summary_modes_on_file_and_stdlib() -> Result<(), String> {
    let bin = env!("CARGO_BIN_EXE_sn-verify");
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../stdlib/sn-base/sn.toml");
    let sum_out = Command::new(bin)
        .args(["pkg-check"])
        .arg(&manifest)
        .args(["--summary", "--json"])
        .output()
        .map_err(|e| format!("failed running summary: {e}"))?;
    assert!(
        sum_out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&sum_out.stderr)
    );
    let sum_stdout = String::from_utf8_lossy(&sum_out.stdout);
    assert_balanced_json(&sum_stdout);
    assert!(
        sum_stdout.contains("\"refuted_fns\":0"),
        "got: {sum_stdout}"
    );
    assert!(sum_stdout.contains("\"no_trap_fns\":"), "got: {sum_stdout}");

    let tmp = TempDir::new("cli")?;
    let bad = tmp.path.join("bad.sn");
    fs::write(
        &bad,
        "pub fn boom(a: U64, b: U64) -> U64 ! {} {\n    a / b\n}\n",
    )
    .map_err(|e| e.to_string())?;
    let bad_out = Command::new(bin)
        .args(["check"])
        .arg(&bad)
        .arg("--sarif")
        .output()
        .map_err(|e| format!("failed running sarif bad: {e}"))?;
    assert_eq!(bad_out.status.code(), Some(1));
    let bad_stdout = String::from_utf8_lossy(&bad_out.stdout);
    assert_balanced_json(&bad_stdout);
    assert!(
        bad_stdout.contains("\"level\":\"error\""),
        "got: {bad_stdout}"
    );
    assert!(
        !bad_stdout.contains("/var/folders/"),
        "path leaked: {bad_stdout}"
    );

    let unk = tmp.path.join("unk.sn");
    fs::write(
        &unk,
        "pub struct B { n: U32, d: [U64; 4] }\npub fn get(b: &B, i: U32) -> U64 ! {} requires i < b.n { b.d[i] }\n",
    )
    .map_err(|e| e.to_string())?;
    let v2_out = Command::new(bin)
        .args(["check"])
        .arg(&unk)
        .args(["--lane=v2", "--cvc5"])
        .arg(tmp.path.join("no-cvc5"))
        .arg("--sarif")
        .output()
        .map_err(|e| format!("failed running v2 sarif: {e}"))?;
    assert!(
        v2_out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&v2_out.stderr)
    );
    let v2_stdout = String::from_utf8_lossy(&v2_out.stdout);
    assert_balanced_json(&v2_stdout);
    assert!(
        v2_stdout.contains("\"ruleId\":\"SN_VERIFY_UNAVAILABLE\""),
        "got: {v2_stdout}"
    );
    Ok(())
}

#[test]
fn sarif_multi_merges_multiple_packages_with_repo_relative_uris() -> Result<(), String> {
    let bin = env!("CARGO_BIN_EXE_sn-verify");
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let m1 = root.join("stdlib/sn-base/sn.toml");
    let m2 = root.join("stdlib/sn-sys/sn.toml");
    let out = Command::new(bin)
        .args(["pkg-check"])
        .arg(&m1)
        .arg(&m2)
        .args(["--sarif", "--strict-no-trap"])
        .output()
        .map_err(|e| format!("failed running multi-pkg sarif: {e}"))?;
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_balanced_json(&stdout);
    assert!(stdout.contains("\"version\":\"2.1.0\""), "got:\n{stdout}");
    assert!(
        stdout.contains("\"results\":[]"),
        "expected empty SARIF results for 100%-proved stdlib packages, got:\n{stdout}"
    );
    assert!(
        !stdout.contains("/Users/") && !stdout.contains("/home/"),
        "host path leaked in multi-pkg SARIF:\n{stdout}"
    );

    // Also verify multi-package SARIF emits sanitized relative URIs when findings exist.
    let tmp = TempDir::new("sarif-multi")?;
    let src_dir = tmp.path.join("src");
    fs::create_dir_all(&src_dir).map_err(|e| e.to_string())?;
    let manifest = tmp.path.join("sn.toml");
    fs::write(
        &manifest,
        "[package]\nname = \"unk_pkg\"\nversion = \"0.1.0\"\nentry = \"src/lib.sn\"\n",
    )
    .map_err(|e| e.to_string())?;
    fs::write(
        src_dir.join("lib.sn"),
        "pub struct B {\n    n: U32,\n    d: [U64; 4],\n}\npub fn get(b: &B, i: U32) -> U64 ! {} requires i < b.n {\n    b.d[i]\n}\n",
    )
    .map_err(|e| e.to_string())?;
    let out2 = Command::new(bin)
        .args(["pkg-check"])
        .arg(&m1)
        .arg(&manifest)
        .args(["--sarif", "--strict-no-trap"])
        .output()
        .map_err(|e| format!("failed running multi-pkg sarif with finding: {e}"))?;
    assert!(
        out2.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out2.stderr)
    );
    let stdout2 = String::from_utf8_lossy(&out2.stdout);
    assert_balanced_json(&stdout2);
    assert!(
        stdout2.contains("\"ruleId\":\"OBL_BOUNDS\""),
        "expected OBL_BOUNDS finding in:\n{stdout2}"
    );
    assert!(
        stdout2.contains("\"uri\":\"sn.toml\""),
        "expected sanitized relative URI in:\n{stdout2}"
    );
    assert!(
        !stdout2.contains("/Users/") && !stdout2.contains("/home/"),
        "host path leaked in multi-pkg SARIF:\n{stdout2}"
    );
    Ok(())
}

#[test]
fn rfc_p3_sarif_and_summary_expose_vacuous_and_trust_counts() -> Result<(), String> {
    let src = "\
@trusted_extern
extern fn ext_u(x: U64) -> U64 ! {}

@crypto_leaf
pub fn sec_leaf(x: U64) -> U64 ! {} { x }

pub fn vac(x: U64) -> U64 ! {} requires x > 10 requires x < 2 {
    ext_u(x)
}
";
    let rep = verify_source("vac_sarif.sn", src, &VerifyConfig::default())
        .map_err(|e| format!("{e:?}"))?;
    let summary = rep.summary();
    assert_eq!(summary.vacuous_fns, 1);
    assert_eq!(summary.trusted_extern_fns, 1);
    assert_eq!(summary.crypto_leaf_fns, 1);
    assert_eq!(summary.assumed_requires_fns, 1);

    let text = summary.to_text("vac_sarif.sn");
    assert!(text.contains("vacuous=1"), "got: {text}");
    assert!(text.contains("trusted_extern=1"), "got: {text}");
    assert!(text.contains("crypto_leaf=1"), "got: {text}");
    assert!(text.contains("assumed_requires=1"), "got: {text}");

    let json = summary.to_json("vac_sarif.sn");
    assert!(json.contains("\"vacuous_fns\":1"), "got: {json}");
    assert!(json.contains("\"trusted_extern_fns\":1"), "got: {json}");
    assert!(json.contains("\"crypto_leaf_fns\":1"), "got: {json}");
    assert!(json.contains("\"assumed_requires_fns\":1"), "got: {json}");

    let sarif = rep.to_sarif("vac_sarif.sn");
    assert_balanced_json(&sarif);
    assert!(
        sarif.contains("\"id\":\"SN_VERIFY_VACUOUS_REQUIRES\""),
        "missing rule def: {sarif}"
    );
    assert!(
        sarif.contains("\"ruleId\":\"SN_VERIFY_VACUOUS_REQUIRES\"")
            && sarif.contains("\"level\":\"warning\""),
        "missing warning finding: {sarif}"
    );
    Ok(())
}

#[test]
fn sarif_reports_unsupported_no_trap_and_strips_arbitrary_abs_paths() -> Result<(), String> {
    assert_eq!(
        sn_verify::report::sanitize_sarif_uri("/github/workspace/stdlib/sn-base/sn.toml"),
        "stdlib/sn-base/sn.toml"
    );
    assert_eq!(
        sn_verify::report::sanitize_sarif_uri("/Volumes/Build/project/app.sn"),
        "app.sn"
    );
    assert_eq!(
        sn_verify::report::sanitize_sarif_uri("/opt/ci/crates/sn-verify/test.sn"),
        "crates/sn-verify/test.sn"
    );
    assert_eq!(
        sn_verify::report::sanitize_sarif_uri("/nix/store/abc-src/main.sn"),
        "main.sn"
    );
    assert_eq!(
        sn_verify::report::sanitize_sarif_uri("D:\\work\\secret\\file.sn"),
        "file.sn"
    );

    let src = "\
@no_trap
pub fn nt_sec(k: Option<Secret<Bytes>>) -> U64 ! {} {
    1
}

@crypto_leaf
pub fn sec_leaf(x: U64) -> U64 ! {} {
    x
}
";
    let rep = verify_source("opaque_nt.sn", src, &VerifyConfig::default())
        .map_err(|e| format!("{e:?}"))?;
    let sarif = rep.to_sarif("/github/workspace/crates/sn-verify/opaque_nt.sn");
    assert_balanced_json(&sarif);
    assert!(
        sarif.contains("\"uri\":\"crates/sn-verify/opaque_nt.sn\""),
        "unexpected uri in:\n{sarif}"
    );
    assert!(
        !sarif.contains("/github/workspace"),
        "host path leaked in:\n{sarif}"
    );
    assert!(
        sarif.contains("\"id\":\"SN_VERIFY_UNSUPPORTED_NO_TRAP\""),
        "missing rule def in:\n{sarif}"
    );
    assert!(
        sarif.contains("\"ruleId\":\"SN_VERIFY_UNSUPPORTED_NO_TRAP\"")
            && sarif.contains("\"level\":\"warning\"")
            && sarif.contains("nt_sec"),
        "missing @no_trap unsupported warning in:\n{sarif}"
    );
    assert!(
        !sarif.contains("sec_leaf"),
        "non-@no_trap @crypto_leaf must stay silent in:\n{sarif}"
    );
    Ok(())
}
