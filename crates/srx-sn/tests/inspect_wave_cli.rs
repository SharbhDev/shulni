//! CLI integration tests for `srx-sn guide --json` and `srx-sn inspect-wave --json`.

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

fn srx_sn_bin() -> &'static str {
    env!("CARGO_BIN_EXE_srx-sn")
}

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn run_with_stdin(args: &[&str], stdin_src: &str) -> Result<Output, String> {
    let mut child = Command::new(srx_sn_bin())
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("spawn srx-sn: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(stdin_src.as_bytes())
            .map_err(|e| format!("write stdin: {e}"))?;
    }
    child
        .wait_with_output()
        .map_err(|e| format!("wait srx-sn: {e}"))
}

#[test]
fn guide_json_and_topic_json_emit_schema_v1() -> Result<(), String> {
    let out = Command::new(srx_sn_bin())
        .args(["guide", "--json"])
        .output()
        .map_err(|e| format!("spawn srx-sn guide --json: {e}"))?;
    assert_eq!(out.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("\"schema_version\":1"));
    assert!(stdout.contains("\"stdlib_index_yaml\":\""));
    assert!(stdout.contains("\"stdlib_index_tokens\":"));
    assert!(stdout.contains("\"ebnf_grammar\":\""));
    assert!(stdout.contains("\"ebnf_rule_count\":"));
    assert!(stdout.contains("\"topics\":["));

    let topic_out = Command::new(srx_sn_bin())
        .args(["guide", "base", "--json"])
        .output()
        .map_err(|e| format!("spawn srx-sn guide base --json: {e}"))?;
    assert_eq!(topic_out.status.code(), Some(0));
    let topic_stdout = String::from_utf8_lossy(&topic_out.stdout);
    assert!(topic_stdout.contains("\"schema_version\":1"));
    assert!(topic_stdout.contains("\"topic\":\"base\""));
    assert!(topic_stdout.contains("\"tokens\":"));
    assert!(topic_stdout.contains("\"card\":\""));
    Ok(())
}

#[test]
fn inspect_wave_file_and_stdin_emit_expected_json() -> Result<(), String> {
    let ok_out = Command::new(srx_sn_bin())
        .current_dir(repo_root())
        .args([
            "inspect-wave",
            "--json",
            "--stem",
            "blood",
            "probes/blood/main.sn",
        ])
        .output()
        .map_err(|e| format!("spawn inspect-wave file: {e}"))?;
    assert_eq!(ok_out.status.code(), Some(0));
    let ok_stdout = String::from_utf8_lossy(&ok_out.stdout);
    assert!(ok_stdout.contains("\"schema_version\":1,\"ok\":true"));
    assert!(ok_stdout.contains("\"source_sha256\":\""));
    assert!(ok_stdout.contains("\"c11_sha256\":\""));
    assert!(ok_stdout.contains("\"effects_used\":["));

    let eff_src = "extern fn io_write(code: U32) -> Unit ! {Io}\npub fn f(c: U32) -> Unit ! {} { io_write(c) }\n";
    let eff_out = run_with_stdin(
        &[
            "inspect-wave",
            "--json",
            "--stem",
            "eff_leak",
            "--stdin-name",
            "eff_leak.sn",
        ],
        eff_src,
    )?;
    assert_eq!(eff_out.status.code(), Some(1));
    let eff_stdout = String::from_utf8_lossy(&eff_out.stdout);
    assert!(eff_stdout.contains("\"phase\":\"check\""));
    assert!(eff_stdout.contains("\"code\":\"EFF_LEAK\""));

    let cry_src = "@crypto_leaf\npub fn kem_step() -> U64 ! {} { 0 }\n";
    let cry_out = run_with_stdin(
        &[
            "inspect-wave",
            "--json",
            "--stem",
            "crypto_leaf",
            "--stdin-name",
            "crypto_leaf.sn",
        ],
        cry_src,
    )?;
    assert_eq!(cry_out.status.code(), Some(1));
    let cry_stdout = String::from_utf8_lossy(&cry_out.stdout);
    assert!(cry_stdout.contains("\"phase\":\"emit_c11\""));
    assert!(cry_stdout.contains("\"code\":\"C11_NO_CRYPTO\""));
    Ok(())
}
