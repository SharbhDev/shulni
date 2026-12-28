use sn_xtask::changelog::{is_valid_fragment_name, parse_fragment_sections};
use sn_xtask::docs::{validate_dossier_frameworks, validate_markdown_doc};
use sn_xtask::plan::{PlanItem, PlanModel, validate_model};
use std::path::Path;

#[test]
fn ste_filler_and_contraction_detection() {
    let mut errors = Vec::new();
    let doc = "# Demo\n\n* **Author:** A\n* **Version:** `0.0.1`\n* **Status:** Active\n* **Standard:** ASD-STE100 Issue 9\n\nWe leverage this and don't fail.\n";
    validate_markdown_doc(
        Path::new("."),
        Path::new("doc.md"),
        "doc.md",
        doc,
        "0.0.1",
        &mut errors,
    );
    assert!(errors.iter().any(|e| e.contains("leverage")));
    assert!(errors.iter().any(|e| e.contains("don't")));
}

#[test]
fn bare_arxiv_and_mermaid_html_detection() {
    let mut errors = Vec::new();
    let doc = "# Demo\n\n* **Author:** A\n* **Version:** `0.0.1`\n* **Status:** Active\n* **Standard:** ASD-STE100 Issue 9\n\nSee arXiv:2303.05491 for details.\n\n```mermaid\nflowchart LR\n  A[\"Line 1<br>Line 2\"] --> B\n```\n";
    validate_markdown_doc(
        Path::new("."),
        Path::new("doc.md"),
        "doc.md",
        doc,
        "0.0.1",
        &mut errors,
    );
    assert!(errors.iter().any(|e| e.contains("bare 'arXiv:2303.05491'")));
    assert!(errors.iter().any(|e| e.contains("HTML tag '<br>'")));
}

#[test]
fn dossier_framework_validation_requires_all_six_frameworks() {
    let base = "\
## How Shulni Surpasses or Uses This
### SWOT Analysis
### STRIDE Threat Model
### Competitive Positioning and TCO
### Jobs-to-be-Done, Personas, and Switching Costs
### Failure-Mode and Effects Analysis (FMEA)
";
    let mut errors_missing = Vec::new();
    validate_dossier_frameworks("dossiers/demo/README.md", base, false, &mut errors_missing);
    assert!(errors_missing.iter().any(|e| e.contains("Go-to-Market")));

    let full = format!("{base}### Go-to-Market (GTM) Strategy\n");
    let mut errors_full = Vec::new();
    validate_dossier_frameworks("dossiers/demo/README.md", &full, true, &mut errors_full);
    assert!(errors_full.is_empty());
}

#[test]
fn changelog_fragment_validation() {
    assert!(is_valid_fragment_name("20261223-add-fuzz.md"));
    assert!(!is_valid_fragment_name("bad-name.md"));
    assert!(!is_valid_fragment_name("20261223-Upper.md"));
    assert!(!is_valid_fragment_name("20261223-.md"));

    let ok = parse_fragment_sections("### Added\n\n* Add fuzz targets.\n");
    assert!(ok.is_ok());

    let bad_sec = parse_fragment_sections("### Misc\n\n* Oops.\n");
    assert!(bad_sec.is_err());

    let orphan_bullet = parse_fragment_sections("* No section.\n");
    assert!(orphan_bullet.is_err());
}

#[test]
fn plan_cycle_detection_rejects_cycles() {
    let model = PlanModel {
        epics: vec![PlanItem {
            key: "e-a".to_owned(),
            kind: "epic".to_owned(),
            title: "Epic A".to_owned(),
            status: "todo".to_owned(),
            priority: "p1".to_owned(),
            epic: String::new(),
            milestone: "v0.1.0".to_owned(),
            depends_on: Vec::new(),
            satisfies_gates: Vec::new(),
            rel_path: "./epics/e-a.md".to_owned(),
        }],
        tasks: vec![
            PlanItem {
                key: "t-1".to_owned(),
                kind: "task".to_owned(),
                title: "Task 1".to_owned(),
                status: "todo".to_owned(),
                priority: "p1".to_owned(),
                epic: "e-a".to_owned(),
                milestone: "v0.1.0".to_owned(),
                depends_on: vec!["t-2".to_owned()],
                satisfies_gates: Vec::new(),
                rel_path: "./tasks/t-1.md".to_owned(),
            },
            PlanItem {
                key: "t-2".to_owned(),
                kind: "task".to_owned(),
                title: "Task 2".to_owned(),
                status: "todo".to_owned(),
                priority: "p1".to_owned(),
                epic: "e-a".to_owned(),
                milestone: "v0.1.0".to_owned(),
                depends_on: vec!["t-1".to_owned()],
                satisfies_gates: Vec::new(),
                rel_path: "./tasks/t-2.md".to_owned(),
            },
        ],
    };
    let err = validate_model(&model);
    assert!(err.is_err());
}

#[test]
fn xtask_verify_cli_check_and_pkg_check() -> Result<(), String> {
    let bin = env!("CARGO_BIN_EXE_sn-xtask");
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or(std::time::Duration::ZERO)
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "shulni-xtask-verify-{}-{nanos}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let sample = dir.join("sample.sn");
    std::fs::write(
        &sample,
        "@no_trap\npub fn safe_div(a: U64, b: U64) -> Option<U64> ! {} requires b != 0 else None {\n    Some(a / b)\n}\n",
    )
    .map_err(|e| e.to_string())?;

    let out = std::process::Command::new(bin)
        .args(["verify", "check"])
        .arg(&sample)
        .arg("--json")
        .arg("--strict-no-trap")
        .output()
        .map_err(|e| format!("failed spawning sn-xtask verify check: {e}"))?;
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        out.status.success(),
        "expected exit 0 from verify check: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("\"no_trap\":true"), "got: {stdout}");
    assert!(stdout.contains("\"verdict\":\"proved\""), "got: {stdout}");

    let manifest = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../stdlib/sn-base/sn.toml");
    let pkg_out = std::process::Command::new(bin)
        .args(["verify", "pkg-check"])
        .arg(&manifest)
        .arg("--json")
        .output()
        .map_err(|e| format!("failed spawning sn-xtask verify pkg-check: {e}"))?;
    assert!(
        pkg_out.status.success(),
        "expected exit 0 from verify pkg-check: {}",
        String::from_utf8_lossy(&pkg_out.stderr)
    );
    let pkg_stdout = String::from_utf8_lossy(&pkg_out.stdout);
    assert!(
        pkg_stdout.contains("\"verdict\":\"proved\""),
        "got: {pkg_stdout}"
    );
    assert!(pkg_stdout.contains("\"no_trap\":"), "got: {pkg_stdout}");

    let smt_dir =
        std::env::temp_dir().join(format!("shulni-xtask-smt2-{}-{nanos}", std::process::id()));
    let _ = std::fs::create_dir_all(&smt_dir);
    let smt_in = smt_dir.join("q.sn");
    let smt_out_dir = smt_dir.join("out");
    std::fs::write(
        &smt_in,
        "pub struct Buf4 {\n    len: U32,\n    data: [U64; 4],\n}\npub fn idx_u32(b: &Buf4, i: U32) -> U64 ! {} requires i < b.len {\n    b.data[i]\n}\n",
    )
    .map_err(|e| e.to_string())?;
    let smt_res = std::process::Command::new(bin)
        .args(["verify", "emit-smt2"])
        .arg(&smt_in)
        .arg("--out-dir")
        .arg(&smt_out_dir)
        .args(["--all", "--json"])
        .output()
        .map_err(|e| format!("failed spawning sn-xtask verify emit-smt2: {e}"))?;
    assert!(
        smt_res.status.success(),
        "expected exit 0 from verify emit-smt2: {}",
        String::from_utf8_lossy(&smt_res.stderr)
    );
    let smt_stdout = String::from_utf8_lossy(&smt_res.stdout);
    assert!(
        smt_stdout.contains("\"kind\":\"OBL_BOUNDS\""),
        "got: {smt_stdout}"
    );
    let entries: Vec<_> = std::fs::read_dir(&smt_out_dir)
        .map_err(|e| e.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;
    assert!(!entries.is_empty(), "expected at least one .smt2 file");
    let content = std::fs::read_to_string(entries[0].path()).map_err(|e| e.to_string())?;
    assert!(content.contains("(set-logic QF_BV)"), "got:\n{content}");

    let v2_res = std::process::Command::new(bin)
        .args(["verify", "check"])
        .arg(&smt_in)
        .args(["--lane=v2", "--cvc5", "/nonexistent/cvc5", "--json"])
        .output()
        .map_err(|e| format!("failed spawning sn-xtask verify v2: {e}"))?;
    assert!(
        v2_res.status.success(),
        "expected graceful exit 0 when cvc5 is missing: {}",
        String::from_utf8_lossy(&v2_res.stderr)
    );
    let v2_stdout = String::from_utf8_lossy(&v2_res.stdout);
    assert!(v2_stdout.contains("\"lane\":\"v2\""), "got: {v2_stdout}");
    assert!(
        v2_stdout.contains("\"verdict\":\"unavailable\""),
        "got: {v2_stdout}"
    );

    let sarif_res = std::process::Command::new(bin)
        .args(["verify", "check"])
        .arg(&smt_in)
        .arg("--sarif")
        .output()
        .map_err(|e| format!("failed spawning sn-xtask verify sarif: {e}"))?;
    assert!(
        sarif_res.status.success(),
        "expected exit 0 from verify sarif: {}",
        String::from_utf8_lossy(&sarif_res.stderr)
    );
    let sarif_stdout = String::from_utf8_lossy(&sarif_res.stdout);
    assert!(
        sarif_stdout.contains("\"version\":\"2.1.0\""),
        "got: {sarif_stdout}"
    );

    let sum_res = std::process::Command::new(bin)
        .args(["verify", "pkg-check"])
        .arg(&manifest)
        .args(["--summary", "--json"])
        .output()
        .map_err(|e| format!("failed spawning sn-xtask verify summary: {e}"))?;
    assert!(
        sum_res.status.success(),
        "expected exit 0 from verify summary: {}",
        String::from_utf8_lossy(&sum_res.stderr)
    );
    let sum_stdout = String::from_utf8_lossy(&sum_res.stdout);
    assert!(sum_stdout.contains("\"total_fns\":"), "got: {sum_stdout}");

    let std_sarif = std::process::Command::new(bin)
        .args(["verify", "stdlib", "--sarif", "--strict-no-trap"])
        .output()
        .map_err(|e| format!("failed spawning sn-xtask verify stdlib --sarif: {e}"))?;
    assert!(
        std_sarif.status.success(),
        "expected exit 0 from verify stdlib --sarif: {}",
        String::from_utf8_lossy(&std_sarif.stderr)
    );
    let std_sarif_out = String::from_utf8_lossy(&std_sarif.stdout);
    assert!(
        std_sarif_out.contains("\"version\":\"2.1.0\"") && std_sarif_out.contains("\"results\":[]"),
        "expected empty SARIF results for 100%-proved stdlib: {std_sarif_out}"
    );
    assert!(
        !std_sarif_out.contains("/Users/") && !std_sarif_out.contains("/home/"),
        "host path leaked in stdlib SARIF: {std_sarif_out}"
    );
    assert!(
        !std_sarif_out.contains("==="),
        "unexpected human separator in SARIF output: {std_sarif_out}"
    );
    let _ = std::fs::remove_dir_all(&smt_dir);
    Ok(())
}

#[test]
fn xtask_binary_sanitizes_stderr_enforces_arg_bounds_and_rejects_non_utf8() -> Result<(), String> {
    let bin = env!("CARGO_BIN_EXE_sn-xtask");

    let bad = std::process::Command::new(bin)
        .arg("bad\x1b[31m\r\u{202E}SRX-PQC-SK1:xtask_canary_444")
        .output()
        .map_err(|e| e.to_string())?;
    assert!(!bad.status.success());
    let stderr = String::from_utf8_lossy(&bad.stderr);
    assert!(
        stderr.contains("[REDACTED:K-INV-12]"),
        "expected redacted tag in stderr: {stderr:?}"
    );
    assert!(!stderr.contains("xtask_canary_444"));
    assert!(!stderr.contains('\x1b'));
    assert!(!stderr.contains('\r'));
    assert!(!stderr.contains('\u{202E}'));

    let many: Vec<String> = (0..257).map(|i| format!("arg{i}")).collect();
    let too_many = std::process::Command::new(bin)
        .args(&many)
        .output()
        .map_err(|e| e.to_string())?;
    assert!(!too_many.status.success());
    assert!(String::from_utf8_lossy(&too_many.stderr).contains("Too many CLI arguments"));

    #[cfg(unix)]
    {
        use std::ffi::OsString;
        use std::os::unix::ffi::OsStringExt as _;

        let non_utf8 = OsString::from_vec(vec![0xFF, 0xFE]);
        let res = std::process::Command::new(bin)
            .arg(non_utf8)
            .output()
            .map_err(|e| e.to_string())?;
        assert_eq!(res.status.code(), Some(1));
        assert!(
            String::from_utf8_lossy(&res.stderr).contains("CLI arguments must be valid UTF-8.")
        );
    }
    Ok(())
}
