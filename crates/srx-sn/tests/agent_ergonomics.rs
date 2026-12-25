//! Integration tests for `srx-sn fix`, `fix-plan` edits, and JSONL diagnostic capping.

use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

fn srx_sn_bin() -> &'static str {
    env!("CARGO_BIN_EXE_srx-sn")
}

fn unique_dir(label: &str) -> PathBuf {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!(
        "srx-sn-agent-erg-{label}-{}-{nanos}-{seq}",
        std::process::id()
    ))
}

#[test]
fn fix_plan_and_fix_cli_apply_mechanical_fmt_only() -> Result<(), String> {
    let dir = unique_dir("fix");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let file = dir.join("messy.sn");
    let messy = "pub fn add(a: U64, b: U64) -> U64 ! {} {   return a + b   }\n";
    fs::write(&file, messy).map_err(|e| e.to_string())?;

    let plan_out = Command::new(srx_sn_bin())
        .args(["fix-plan", "--json"])
        .arg(&file)
        .output()
        .map_err(|e| e.to_string())?;
    assert!(plan_out.status.success());
    let plan_str = String::from_utf8_lossy(&plan_out.stdout);
    assert!(plan_str.contains("\"edits\":["));
    assert!(plan_str.contains("\"applicability\":\"machine_applicable\""));

    let dry_out = Command::new(srx_sn_bin())
        .args(["fix", "--dry-run", "--json"])
        .arg(&file)
        .output()
        .map_err(|e| e.to_string())?;
    assert!(dry_out.status.success());
    let dry_str = String::from_utf8_lossy(&dry_out.stdout);
    assert!(dry_str.contains("\"applied\":1"));
    assert!(dry_str.contains("\"changed\":true"));
    assert!(dry_str.contains("\"dry_run\":true"));
    assert_eq!(fs::read_to_string(&file).map_err(|e| e.to_string())?, messy);

    let fix_out = Command::new(srx_sn_bin())
        .args(["fix", "--json"])
        .arg(&file)
        .output()
        .map_err(|e| e.to_string())?;
    assert!(fix_out.status.success());
    let fix_str = String::from_utf8_lossy(&fix_out.stdout);
    assert!(fix_str.contains("\"applied\":1"));
    assert!(fix_str.contains("\"dry_run\":false"));
    let updated = fs::read_to_string(&file).map_err(|e| e.to_string())?;
    assert_ne!(updated, messy);

    let second = Command::new(srx_sn_bin())
        .args(["fix", "--json"])
        .arg(&file)
        .output()
        .map_err(|e| e.to_string())?;
    assert!(second.status.success());
    let second_str = String::from_utf8_lossy(&second.stdout);
    assert!(second_str.contains("\"applied\":0"));
    assert!(second_str.contains("\"changed\":false"));

    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn check_json_caps_diagnostics_and_no_diag_cap_shows_all() -> Result<(), String> {
    let dir = unique_dir("cap");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let file = dir.join("multi_err.sn");
    let bad = "\
pub fn bad() -> U64 ! {} {
    let a: U64 = missing_one()
    let b: U64 = missing_two()
    let c: U64 = missing_three()
    a + b + c
}
";
    fs::write(&file, bad).map_err(|e| e.to_string())?;

    let capped = Command::new(srx_sn_bin())
        .args(["check", "--json", "--max-diagnostics", "1"])
        .arg(&file)
        .output()
        .map_err(|e| e.to_string())?;
    assert_eq!(capped.status.code(), Some(1));
    let capped_str = String::from_utf8_lossy(&capped.stdout);
    let capped_lines: Vec<&str> = capped_str.lines().collect();
    assert_eq!(capped_lines.len(), 2, "got: {capped_str}");
    assert!(capped_lines[1].contains("\"op\":\"truncated\""));
    assert!(capped_lines[1].contains("\"omitted\":2"));

    let full = Command::new(srx_sn_bin())
        .args(["check", "--json", "--no-diag-cap"])
        .arg(&file)
        .output()
        .map_err(|e| e.to_string())?;
    assert_eq!(full.status.code(), Some(1));
    let full_str = String::from_utf8_lossy(&full.stdout);
    assert!(!full_str.contains("\"op\":\"truncated\""));
    assert!(full_str.lines().count() >= 3);

    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn fix_cli_repairs_let_mut_and_unit_return_into_checkable_sn() -> Result<(), String> {
    let dir = unique_dir("preparse");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let file = dir.join("rusty.sn");
    let src = "\
// let mut comment: U64 = 0 -> ()
pub fn demo(x: U64) -> () ! {} {
    let mut y: U64 = x
    let s: Str = \"let mut str -> ()\"
    y += 1
}
";
    fs::write(&file, src).map_err(|e| e.to_string())?;

    let fix_out = Command::new(srx_sn_bin())
        .args(["fix", "--json"])
        .arg(&file)
        .output()
        .map_err(|e| e.to_string())?;
    assert!(fix_out.status.success());
    let fix_str = String::from_utf8_lossy(&fix_out.stdout);
    assert!(fix_str.contains("\"changed\":true"));

    let updated = fs::read_to_string(&file).map_err(|e| e.to_string())?;
    assert!(updated.contains("// let mut comment: U64 = 0 -> ()"));
    assert!(updated.contains("\"let mut str -> ()\""));
    assert!(updated.contains("-> Unit"));
    assert!(!updated.contains("let mut y"));

    let check_out = Command::new(srx_sn_bin())
        .args(["check"])
        .arg(&file)
        .output()
        .map_err(|e| e.to_string())?;
    assert!(
        check_out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&check_out.stderr)
    );

    let _ = fs::remove_dir_all(&dir);
    Ok(())
}
