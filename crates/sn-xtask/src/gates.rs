//! Validates `.srx/gates.yaml`, `.srx/c11-toolchains.yaml`, and `bench/llm/tasks.yaml`.

use crate::{is_real_dir, read_regular_utf8_capped, reject_symlink_ancestors};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

const EXPECTED_PRIMARY_GATES: usize = 18;
const EXPECTED_PQC_SUBGATES: usize = 7;
const EXPECTED_TOOLCHAINS: usize = 6;
const EXPECTED_G2_TASKS: usize = 30;
const VALID_STATUSES: &[&str] = &["planned", "scaffold", "harness_ready", "passed", "blocked"];
const MAX_GATE_FILE_BYTES: u64 = 4 * 1024 * 1024;
const MAX_GATE_SCAN_ENTRIES: usize = 16_384;

fn is_real_file(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .is_ok_and(|m| !crate::is_symlink_or_reparse(&m) && m.file_type().is_file())
}

fn is_forbidden_text_char(ch: char) -> bool {
    (ch.is_control() && !matches!(ch, '\n' | '\r' | '\t')) || crate::is_invisible_or_bidi(ch)
}

fn is_safe_receipt_token(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 32
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'-'))
}

fn is_safe_repo_evidence_path(repo_root: &Path, rel: &str) -> bool {
    use std::path::Component;

    if rel.is_empty()
        || rel.contains('\\')
        || rel.contains(':')
        || rel.chars().any(is_forbidden_text_char)
        || reject_symlink_ancestors(repo_root).is_err()
    {
        return false;
    }
    let rel_path = Path::new(rel);
    if rel_path.is_absolute() {
        return false;
    }
    let mut parts = Vec::new();
    for comp in rel_path.components() {
        match comp {
            Component::Normal(seg) => parts.push(seg),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return false,
        }
    }
    if parts.is_empty() {
        return false;
    }
    let mut cur = repo_root.to_path_buf();
    let last_idx = parts.len() - 1;
    for (idx, seg) in parts.into_iter().enumerate() {
        cur.push(seg);
        let Ok(meta) = fs::symlink_metadata(&cur) else {
            return false;
        };
        if crate::is_symlink_or_reparse(&meta) {
            return false;
        }
        if idx < last_idx && !meta.file_type().is_dir() {
            return false;
        }
    }
    true
}

fn read_gate_ledger(repo_root: &Path) -> Result<String, String> {
    read_regular_utf8_capped(&repo_root.join(".srx/gates.yaml"), MAX_GATE_FILE_BYTES)
        .map_err(|e| format!("Failed reading .srx/gates.yaml: {e}"))
}

pub fn passed_gate_ids(repo_root: &Path) -> Result<BTreeSet<String>, String> {
    let raw = read_gate_ledger(repo_root)?;
    Ok(parse_gate_rows(&raw)?
        .into_iter()
        .filter(|row| row.field("status") == "passed")
        .map(|row| row.id.to_owned())
        .collect())
}

pub fn check(repo_root: &Path) -> Result<(), String> {
    let gates_raw = read_gate_ledger(repo_root)?;
    let (primary, pqc) = inspect_gates(&gates_raw, repo_root)?;
    if primary != EXPECTED_PRIMARY_GATES || pqc != EXPECTED_PQC_SUBGATES {
        return Err(format!(
            ".srx/gates.yaml expected {EXPECTED_PRIMARY_GATES} primary + {EXPECTED_PQC_SUBGATES} PQC sub-gates, got {primary} + {pqc}."
        ));
    }
    let tc_raw = read_regular_utf8_capped(
        &repo_root.join(".srx/c11-toolchains.yaml"),
        MAX_GATE_FILE_BYTES,
    )
    .map_err(|e| format!("Failed reading .srx/c11-toolchains.yaml: {e}"))?;
    let tc_count =
        inspect_toolchains(&tc_raw).map_err(|e| format!(".srx/c11-toolchains.yaml: {e}"))?;
    if tc_count != EXPECTED_TOOLCHAINS {
        return Err(format!(
            ".srx/c11-toolchains.yaml expected {EXPECTED_TOOLCHAINS} targets, got {tc_count}."
        ));
    }

    let tasks_raw =
        read_regular_utf8_capped(&repo_root.join("bench/llm/tasks.yaml"), MAX_GATE_FILE_BYTES)
            .map_err(|e| format!("Failed reading bench/llm/tasks.yaml: {e}"))?;
    let task_count = tasks_raw
        .lines()
        .filter(|l| {
            l.trim_start().starts_with("- id: \"T") || l.trim_start().starts_with("- id: T")
        })
        .count();
    if task_count != EXPECTED_G2_TASKS {
        return Err(format!(
            "bench/llm/tasks.yaml expected {EXPECTED_G2_TASKS} G2 tasks, got {task_count}."
        ));
    }

    check_zero_entitlement_boundary(repo_root)?;
    check_assurance_liveness_wiring(repo_root)?;

    println!(
        "OK: gates check passed ({primary} primary + {pqc} PQC gates, {tc_count} toolchains, {task_count} G2 tasks, zero-entitlement boundary, SN-ASSURE-06 liveness wiring)."
    );
    Ok(())
}

/// Verifies `SN-ASSURE-06` verifier liveness fixtures and `SN-ASSURE-04` SARIF symbols remain wired.
pub fn check_assurance_liveness_wiring(repo_root: &Path) -> Result<(), String> {
    const REQUIREMENTS: &[(&str, &[&str])] = &[
        (
            "crates/sn-verify/src/liveness.rs",
            &["EXIT_DETECTOR_INERT", "DetectorInert", "run_liveness_suite"],
        ),
        (
            "crates/sn-verify/src/main.rs",
            &["\"self-test\"", "run_liveness_suite"],
        ),
        (
            "crates/sn-verify/src/report.rs",
            &["SHARBH_SARIF_PREDICATE_V1", "to_attested_sarif"],
        ),
    ];

    for (rel, needles) in REQUIREMENTS {
        let path = repo_root.join(rel);
        if !is_real_file(&path) {
            return Err(format!(
                "DetectorInert: SN-ASSURE-06 required file missing at {rel}."
            ));
        }
        let text = read_regular_utf8_capped(&path, MAX_GATE_FILE_BYTES)
            .map_err(|e| format!("DetectorInert: SN-ASSURE-06 failed reading {rel}: {e}"))?;
        for needle in *needles {
            if !text.contains(needle) {
                return Err(format!(
                    "DetectorInert: SN-ASSURE-06 {rel} missing required symbol {needle}."
                ));
            }
        }
    }
    Ok(())
}

const MAX_WALK_DEPTH: usize = 64;

const PROHIBITED_ENTITLEMENT_TOKENS: &[&str] = &[
    "sharbh-enterprise",
    "check_entitlement",
    "license_expiry",
    "license_key_expired",
    "LicenseEnforcer",
    "MeterUsage",
    "RegisterUsage",
];

pub fn check_zero_entitlement_boundary(repo_root: &Path) -> Result<(), String> {
    let mut errors = Vec::new();
    let root_manifest = repo_root.join("Cargo.toml");
    if is_real_file(&root_manifest) {
        match read_regular_utf8_capped(&root_manifest, MAX_GATE_FILE_BYTES) {
            Ok(text) => {
                if text.contains("sharbh-enterprise") {
                    errors.push(
                        "Prohibited reference to 'sharbh-enterprise' in Cargo.toml.".to_owned(),
                    );
                }
            }
            Err(e) => {
                errors.push(format!("Failed scanning Cargo.toml: {e}"));
            }
        }
    }

    let crates_dir = repo_root.join("crates");
    if is_real_dir(&crates_dir) {
        for manifest in read_crate_manifests(&crates_dir) {
            let rel = manifest
                .strip_prefix(repo_root)
                .unwrap_or(&manifest)
                .display();
            match read_regular_utf8_capped(&manifest, MAX_GATE_FILE_BYTES) {
                Ok(text) => {
                    if text.contains("sharbh-enterprise") {
                        errors.push(format!(
                            "Prohibited reference to 'sharbh-enterprise' in {rel}."
                        ));
                    }
                }
                Err(e) => {
                    errors.push(format!("Failed scanning {rel}: {e}"));
                }
            }
        }
        let mut visited = 0usize;
        walk_zero_entitlement_rs(repo_root, &crates_dir, 0, &mut visited, &mut errors);
    }

    if !errors.is_empty() {
        return Err(errors.join("\n"));
    }
    Ok(())
}

fn read_crate_manifests(crates_dir: &Path) -> Vec<std::path::PathBuf> {
    let mut manifests = Vec::new();
    let Ok(entries) = fs::read_dir(crates_dir) else {
        return manifests;
    };
    for entry in entries.take(MAX_GATE_SCAN_ENTRIES).flatten() {
        let path = entry.path();
        if is_real_dir(&path) {
            let manifest = path.join("Cargo.toml");
            if is_real_file(&manifest) {
                manifests.push(manifest);
            }
        }
    }
    manifests.sort();
    manifests
}

fn walk_zero_entitlement_rs(
    repo_root: &Path,
    dir: &Path,
    depth: usize,
    visited: &mut usize,
    errors: &mut Vec<String>,
) {
    if depth > MAX_WALK_DEPTH || *visited >= MAX_GATE_SCAN_ENTRIES {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut paths = Vec::new();
    for entry in entries.flatten() {
        if *visited >= MAX_GATE_SCAN_ENTRIES {
            break;
        }
        *visited += 1;
        paths.push(entry.path());
    }
    paths.sort();

    let self_validator = repo_root.join("crates/sn-xtask/src/gates.rs");
    let crates_dir = repo_root.join("crates");

    for path in paths {
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if crate::is_symlink_or_reparse(&meta) {
            if let Ok(rel) = path.strip_prefix(&crates_dir)
                && rel.components().any(|c| c.as_os_str() == "src")
                && path.extension().and_then(|e| e.to_str()) == Some("rs")
            {
                let display = path.strip_prefix(repo_root).unwrap_or(&path).display();
                errors.push(format!(
                    "Refusing symlinked Rust source file '{display}' during zero-entitlement check."
                ));
            }
            continue;
        }
        if meta.is_dir() {
            if path.file_name().and_then(|n| n.to_str()) == Some("target") {
                continue;
            }
            walk_zero_entitlement_rs(repo_root, &path, depth + 1, visited, errors);
            continue;
        }
        if !meta.is_file() || path.extension().and_then(|e| e.to_str()) != Some("rs") {
            continue;
        }
        if path == self_validator {
            continue;
        }
        let Ok(rel) = path.strip_prefix(&crates_dir) else {
            continue;
        };
        if !rel.components().any(|c| c.as_os_str() == "src") {
            continue;
        }
        let display = path.strip_prefix(repo_root).unwrap_or(&path).display();
        let text = match read_regular_utf8_capped(&path, MAX_GATE_FILE_BYTES) {
            Ok(t) => t,
            Err(e) => {
                errors.push(format!(
                    "Failed scanning {display} for entitlement tokens: {e}"
                ));
                continue;
            }
        };
        for token in PROHIBITED_ENTITLEMENT_TOKENS {
            if text.contains(token) {
                errors.push(format!(
                    "Prohibited commercial entitlement token '{token}' in {display}."
                ));
            }
        }
    }
}

struct GateRow<'a> {
    id: &'a str,
    pqc: bool,
    fields: BTreeMap<&'a str, &'a str>,
}

impl<'a> GateRow<'a> {
    fn field(&self, key: &str) -> &'a str {
        self.fields.get(key).copied().unwrap_or_default()
    }
}

fn gate_scalar(raw: &str) -> &str {
    let value = raw.trim();
    if value.starts_with('#') {
        return "";
    }
    value
        .strip_prefix('"')
        .and_then(|v| v.strip_suffix('"'))
        .or_else(|| value.strip_prefix('\'').and_then(|v| v.strip_suffix('\'')))
        .unwrap_or(value)
        .trim()
}

fn parse_gate_rows(raw: &str) -> Result<Vec<GateRow<'_>>, String> {
    if raw.chars().any(is_forbidden_text_char) {
        return Err(
            ".srx/gates.yaml contains forbidden control or invisible/BiDi character.".to_owned(),
        );
    }
    let mut pqc = None;
    let mut rows: Vec<GateRow<'_>> = Vec::new();
    let mut ids = BTreeSet::new();

    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if line == trimmed {
            pqc = match trimmed {
                "gates:" => Some(false),
                "pqc_subgates:" => Some(true),
                _ => None,
            };
            continue;
        }
        if let Some(id) = line.strip_prefix("  - id:") {
            let id = gate_scalar(id);
            let pqc = pqc.ok_or("Gate row outside a ledger section.")?;
            if id.is_empty() || !ids.insert(id) {
                return Err(format!(
                    ".srx/gates.yaml has an empty or duplicate gate ID: {id:?}."
                ));
            }
            rows.push(GateRow {
                id,
                pqc,
                fields: BTreeMap::new(),
            });
            continue;
        }
        let row = rows.last_mut().filter(|row| Some(row.pqc) == pqc);
        let field = line
            .strip_prefix("    ")
            .filter(|s| !s.starts_with(char::is_whitespace))
            .and_then(|s| s.split_once(':'));
        let (Some(row), Some((key, value))) = (row, field) else {
            return Err(".srx/gates.yaml must use flat gate records.".to_owned());
        };
        if row.fields.insert(key.trim(), gate_scalar(value)).is_some() {
            return Err(format!(
                "{}: duplicate gate field '{}'.",
                row.id,
                key.trim()
            ));
        }
    }
    Ok(rows)
}

fn inspect_gates(raw: &str, repo_root: &Path) -> Result<(usize, usize), String> {
    let rows = parse_gate_rows(raw)?;
    for row in &rows {
        let status = row.field("status");
        if !VALID_STATUSES.contains(&status) {
            return Err(format!("{}: invalid gate status {status:?}.", row.id));
        }
        let evidence = row.field("evidence");
        if !evidence.is_empty()
            && !evidence.starts_with("https://")
            && !evidence.starts_with("http://")
        {
            let rel = evidence.split(" (").next().unwrap_or(evidence).trim();
            if !is_safe_repo_evidence_path(repo_root, rel) {
                return Err(format!("{}: missing local evidence path {rel:?}.", row.id));
            }
        }
        if status == "passed" {
            check_passed_receipt(row, repo_root)?;
        }
    }
    let pqc = rows.iter().filter(|row| row.pqc).count();
    Ok((rows.len() - pqc, pqc))
}

fn check_passed_receipt(row: &GateRow<'_>, repo_root: &Path) -> Result<(), String> {
    for key in ["receipt", "commit", "date", "measured"] {
        let value = row.field(key);
        if value.is_empty() || value.chars().any(crate::is_control_or_invisible) {
            return Err(format!(
                "{}: passed gate requires a nonempty {key} field.",
                row.id
            ));
        }
    }
    let receipt = row.field("receipt");
    if !is_safe_repo_evidence_path(repo_root, receipt) || !is_real_file(&repo_root.join(receipt)) {
        return Err(format!(
            "{}: missing local receipt file {receipt:?}.",
            row.id
        ));
    }
    let output = std::process::Command::new("git")
        .args([
            "--literal-pathspecs",
            "ls-tree",
            "--full-tree",
            "HEAD",
            "--",
            receipt,
        ])
        .current_dir(repo_root)
        .output()
        .map_err(|err| format!("{}: failed to check receipt in Git: {err}.", row.id))?;
    if !output.status.success()
        || !(output.stdout.starts_with(b"100644 blob ")
            || output.stdout.starts_with(b"100755 blob "))
    {
        return Err(format!(
            "{}: receipt {receipt:?} must be committed in HEAD.",
            row.id
        ));
    }
    Ok(())
}

const MAX_BOOTSTRAP_RECEIPT_BYTES: u64 = 65_536;
const REQUIRED_BOOTSTRAP_OSES: &[&str] = &["linux", "macos", "windows"];

#[derive(Debug, PartialEq, Eq)]
struct BootstrapReceipt {
    schema_version: u32,
    os: String,
    arch: String,
    compiler: Option<String>,
    stage1_sha256: Option<String>,
    stage2b_sha256: String,
    stage2c_sha256: String,
    unscaled_2a_sha256: String,
    unscaled_2b_sha256: String,
}

fn is_safe_compiler_token(s: &str) -> bool {
    !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

fn is_lower_sha256_hex(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        && !s.bytes().all(|b| b == b'0')
}

fn inspect_toolchains(raw: &str) -> Result<usize, String> {
    if raw.chars().any(is_forbidden_text_char) {
        return Err(
            ".srx/c11-toolchains.yaml contains forbidden control or invisible/BiDi character."
                .to_owned(),
        );
    }
    if raw.contains("unpinned-host-dev") {
        return Err("Replace unpinned-host-dev with a SHA-256 pin or a reason.".to_owned());
    }
    let mut targets = std::collections::BTreeMap::<&str, ToolchainPin<'_>>::new();
    let mut entry = None;
    for line in raw.lines().map(str::trim) {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(target) = line.strip_prefix("- target:") {
            let target = toolchain_scalar(target);
            if target.is_empty() || targets.contains_key(target) {
                return Err("Empty or duplicate toolchain target.".to_owned());
            }
            entry = Some(targets.entry(target).or_default());
        } else if let (Some(pin), Some((key, value))) = (entry.as_deref_mut(), line.split_once(':'))
        {
            pin.record(key, toolchain_scalar(value))?;
        }
    }
    for (target, pin) in &targets {
        if !pin.valid() {
            return Err(format!(
                "{target} needs a SHA-256 pin, or an explicit status and reason."
            ));
        }
    }
    Ok(targets.len())
}

fn toolchain_scalar(value: &str) -> &str {
    let value = value.trim();
    value
        .strip_prefix('"')
        .and_then(|inner| inner.strip_suffix('"'))
        .unwrap_or(value)
        .trim()
}

#[derive(Default)]
struct ToolchainPin<'a> {
    sha256: Option<&'a str>,
    pinned: Option<&'a str>,
    receipt: Option<&'a str>,
    reason: Option<&'a str>,
}

impl<'a> ToolchainPin<'a> {
    fn record(&mut self, key: &str, value: &'a str) -> Result<(), String> {
        let slot = match key {
            "sha256" => &mut self.sha256,
            "pinned" => &mut self.pinned,
            "ci_receipt" => &mut self.receipt,
            "reason" => &mut self.reason,
            key if key.ends_with("_sha256") => {
                return if is_lower_sha256_hex(value) {
                    Ok(())
                } else {
                    Err(format!("Invalid SHA-256 value for {key}."))
                };
            }
            _ => return Ok(()),
        };
        if slot.replace(value).is_some() {
            return Err(format!("Duplicate toolchain field {key}."));
        }
        Ok(())
    }

    fn valid(&self) -> bool {
        match (self.sha256, self.pinned, self.receipt) {
            (Some(digest), None | Some("true"), None) => is_lower_sha256_hex(digest),
            (None, Some("false"), None) | (None, None, Some("pending")) => {
                self.reason.is_some_and(|reason| !reason.is_empty())
            }
            _ => false,
        }
    }
}

fn is_bootstrap_receipt_name(path: &Path) -> bool {
    path.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|name| name.starts_with("bootstrap-") && name.ends_with(".txt"))
}

fn parse_bootstrap_receipt(path: &Path, raw: &str) -> Result<BootstrapReceipt, String> {
    if raw.chars().any(is_forbidden_text_char) {
        return Err(format!(
            "Bootstrap receipt {} contains forbidden control or invisible/BiDi character.",
            path.display()
        ));
    }
    let mut schema_version: Option<String> = None;
    let mut os: Option<String> = None;
    let mut arch: Option<String> = None;
    let mut compiler: Option<String> = None;
    let mut stage1_sha256: Option<String> = None;
    let mut stage2b_sha256: Option<String> = None;
    let mut stage2c_sha256: Option<String> = None;
    let mut unscaled_2a_sha256: Option<String> = None;
    let mut unscaled_2b_sha256: Option<String> = None;

    for (idx, line) in raw.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Some((key, val)) = trimmed.split_once('=') else {
            return Err(format!(
                "Invalid receipt line {} in {} (expected key=value).",
                idx + 1,
                path.display()
            ));
        };
        let key = key.trim();
        let val = val.trim();
        if val.is_empty() {
            return Err(format!(
                "Empty value for '{}' in {}.",
                crate::scrub_terminal_text(key, 64, false),
                path.display()
            ));
        }
        let slot = match key {
            "schema_version" => &mut schema_version,
            "os" => &mut os,
            "arch" => &mut arch,
            "compiler" => &mut compiler,
            "stage1_sha256" => &mut stage1_sha256,
            "stage2b_sha256" => &mut stage2b_sha256,
            "stage2c_sha256" => &mut stage2c_sha256,
            "unscaled_2a_sha256" => &mut unscaled_2a_sha256,
            "unscaled_2b_sha256" => &mut unscaled_2b_sha256,
            other => {
                return Err(format!(
                    "Unknown key '{}' in bootstrap receipt {}.",
                    crate::scrub_terminal_text(other, 64, false),
                    path.display()
                ));
            }
        };
        if slot.is_some() {
            return Err(format!(
                "Duplicate key '{}' in bootstrap receipt {}.",
                crate::scrub_terminal_text(key, 64, false),
                path.display()
            ));
        }
        *slot = Some(val.to_owned());
    }

    let sv =
        schema_version.ok_or_else(|| format!("Missing 'schema_version' in {}.", path.display()))?;
    let schema_ver: u32 = match sv.as_str() {
        "1" => 1,
        "2" => 2,
        other => {
            return Err(format!(
                "Unsupported bootstrap receipt schema_version '{}' in {}.",
                crate::scrub_terminal_text(other, 64, false),
                path.display()
            ));
        }
    };
    if schema_ver == 1 {
        if compiler.is_some() {
            return Err(format!(
                "Key 'compiler' is not allowed in schema_version=1 receipt {}.",
                path.display()
            ));
        }
        if stage1_sha256.is_some() {
            return Err(format!(
                "Key 'stage1_sha256' is not allowed in schema_version=1 receipt {}.",
                path.display()
            ));
        }
    } else {
        let comp = compiler.as_deref().ok_or_else(|| {
            format!(
                "Missing 'compiler' in schema_version=2 receipt {}.",
                path.display()
            )
        })?;
        if !is_safe_compiler_token(comp) {
            return Err(format!(
                "Invalid 'compiler' token '{}' in {}.",
                crate::scrub_terminal_text(comp, 64, false),
                path.display()
            ));
        }
        if let Some(ref s1) = stage1_sha256
            && !is_lower_sha256_hex(s1)
        {
            return Err(format!(
                "Invalid SHA-256 hex for 'stage1_sha256' in {}.",
                path.display()
            ));
        }
    }
    let os = os.ok_or_else(|| format!("Missing 'os' in {}.", path.display()))?;
    let arch = arch.ok_or_else(|| format!("Missing 'arch' in {}.", path.display()))?;
    if !is_safe_receipt_token(&os) {
        return Err(format!(
            "Invalid 'os' token '{}' in {}.",
            crate::scrub_terminal_text(&os, 64, false),
            path.display()
        ));
    }
    if !is_safe_receipt_token(&arch) {
        return Err(format!(
            "Invalid 'arch' token '{}' in {}.",
            crate::scrub_terminal_text(&arch, 64, false),
            path.display()
        ));
    }
    let stage2b_sha256 =
        stage2b_sha256.ok_or_else(|| format!("Missing 'stage2b_sha256' in {}.", path.display()))?;
    let stage2c_sha256 =
        stage2c_sha256.ok_or_else(|| format!("Missing 'stage2c_sha256' in {}.", path.display()))?;
    let unscaled_2a_sha256 = unscaled_2a_sha256
        .ok_or_else(|| format!("Missing 'unscaled_2a_sha256' in {}.", path.display()))?;
    let unscaled_2b_sha256 = unscaled_2b_sha256
        .ok_or_else(|| format!("Missing 'unscaled_2b_sha256' in {}.", path.display()))?;

    for (label, digest) in [
        ("stage2b_sha256", &stage2b_sha256),
        ("stage2c_sha256", &stage2c_sha256),
        ("unscaled_2a_sha256", &unscaled_2a_sha256),
        ("unscaled_2b_sha256", &unscaled_2b_sha256),
    ] {
        if !is_lower_sha256_hex(digest) {
            return Err(format!(
                "Invalid SHA-256 hex for '{label}' in {}.",
                path.display()
            ));
        }
    }

    Ok(BootstrapReceipt {
        schema_version: schema_ver,
        os,
        arch,
        compiler,
        stage1_sha256,
        stage2b_sha256,
        stage2c_sha256,
        unscaled_2a_sha256,
        unscaled_2b_sha256,
    })
}

fn collect_bootstrap_receipt_paths(dir: &Path) -> Result<Vec<std::path::PathBuf>, String> {
    reject_symlink_ancestors(dir)?;
    if !is_real_dir(dir) {
        return Err(format!(
            "Bootstrap receipts directory does not exist or is a symlink: {}.",
            dir.display()
        ));
    }
    let mut visited = 0usize;
    let mut top = Vec::new();
    let entries = fs::read_dir(dir)
        .map_err(|e| format!("Failed to read receipts dir {}: {e}", dir.display()))?;
    for entry in entries {
        if visited >= MAX_GATE_SCAN_ENTRIES {
            return Err(format!(
                "Exceeded scan limit ({MAX_GATE_SCAN_ENTRIES}) in {}.",
                dir.display()
            ));
        }
        visited += 1;
        let entry = entry.map_err(|e| format!("Failed to read dir entry: {e}"))?;
        top.push(entry.path());
    }
    top.sort();

    let mut found = Vec::new();
    for path in top {
        let meta = fs::symlink_metadata(&path)
            .map_err(|e| format!("Failed to stat {}: {e}", path.display()))?;
        if crate::is_symlink_or_reparse(&meta) {
            let is_bootstrap_entry = path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|name| name.starts_with("bootstrap-"));
            if is_bootstrap_entry {
                return Err(format!(
                    "Refusing symlink bootstrap entry: {}.",
                    path.display()
                ));
            }
            continue;
        }
        if meta.is_file() {
            if is_bootstrap_receipt_name(&path) {
                found.push(path);
            }
            continue;
        }
        if meta.is_dir() {
            let sub_entries = fs::read_dir(&path)
                .map_err(|e| format!("Failed to read subdir {}: {e}", path.display()))?;
            let mut sub_paths = Vec::new();
            for sub in sub_entries {
                if visited >= MAX_GATE_SCAN_ENTRIES {
                    return Err(format!(
                        "Exceeded scan limit ({MAX_GATE_SCAN_ENTRIES}) in {}.",
                        dir.display()
                    ));
                }
                visited += 1;
                let sub = sub.map_err(|e| format!("Failed to read subdir entry: {e}"))?;
                sub_paths.push(sub.path());
            }
            sub_paths.sort();
            for sub_path in sub_paths {
                let sub_meta = fs::symlink_metadata(&sub_path)
                    .map_err(|e| format!("Failed to stat {}: {e}", sub_path.display()))?;
                if crate::is_symlink_or_reparse(&sub_meta) {
                    if is_bootstrap_receipt_name(&sub_path) {
                        return Err(format!(
                            "Refusing symlink bootstrap receipt: {}.",
                            sub_path.display()
                        ));
                    }
                    continue;
                }
                if sub_meta.is_file() && is_bootstrap_receipt_name(&sub_path) {
                    found.push(sub_path);
                }
            }
        }
    }
    found.sort();
    Ok(found)
}

pub fn check_bootstrap_receipts(dir: &Path, min_os: usize) -> Result<String, String> {
    if min_os == 0 {
        return Err("--min-os must be at least 1.".to_owned());
    }
    let paths = collect_bootstrap_receipt_paths(dir)?;
    if paths.is_empty() {
        return Err(format!(
            "No bootstrap-*.txt receipts found in {}.",
            dir.display()
        ));
    }

    let mut receipts = Vec::new();
    let mut seen_os = std::collections::BTreeSet::new();
    let mut seen_keys = std::collections::BTreeSet::new();
    let mut expected_schema: Option<u32> = None;
    for path in &paths {
        let raw = read_regular_utf8_capped(path, MAX_BOOTSTRAP_RECEIPT_BYTES)?;
        let r = parse_bootstrap_receipt(path, &raw)?;
        if let Some(exp_sv) = expected_schema {
            if r.schema_version != exp_sv {
                return Err(format!(
                    "Mixed bootstrap receipt schema_version values in {}: expected {exp_sv}, found {}.",
                    dir.display(),
                    r.schema_version
                ));
            }
        } else {
            expected_schema = Some(r.schema_version);
        }
        if r.stage2b_sha256 != r.stage2c_sha256 {
            return Err(format!(
                "Within-OS fixed-point mismatch for {} ({}): stage2b={} != stage2c={}.",
                r.os, r.arch, r.stage2b_sha256, r.stage2c_sha256
            ));
        }
        if r.unscaled_2a_sha256 != r.unscaled_2b_sha256 {
            return Err(format!(
                "Within-OS unscaled parity mismatch for {} ({}): stage2a={} != stage2b={}.",
                r.os, r.arch, r.unscaled_2a_sha256, r.unscaled_2b_sha256
            ));
        }
        if let Some(ref s1) = r.stage1_sha256
            && *s1 != r.stage2b_sha256
        {
            return Err(format!(
                "Stage 1 mismatch for {} ({}, compiler={}): stage1={} != stage2b={}.",
                r.os,
                r.arch,
                r.compiler.as_deref().unwrap_or("none"),
                s1,
                r.stage2b_sha256
            ));
        }
        let key = (r.os.clone(), r.compiler.clone().unwrap_or_default());
        if !seen_keys.insert(key) {
            return Err(format!(
                "Duplicate bootstrap receipt for OS '{}' and compiler '{}'.",
                r.os,
                r.compiler.as_deref().unwrap_or("none")
            ));
        }
        seen_os.insert(r.os.clone());
        receipts.push(r);
    }

    if seen_os.len() < min_os {
        return Err(format!(
            "Expected at least {min_os} distinct OS bootstrap receipts, found {}.",
            seen_os.len()
        ));
    }
    if min_os == 3 {
        for req in REQUIRED_BOOTSTRAP_OSES {
            if !seen_os.contains(*req) {
                return Err(format!(
                    "Missing required bootstrap receipt for OS '{req}'."
                ));
            }
        }
    }

    let expected_stage2b = &receipts[0].stage2b_sha256;
    let expected_unscaled = &receipts[0].unscaled_2a_sha256;
    for r in &receipts[1..] {
        if r.stage2b_sha256 != *expected_stage2b {
            return Err(format!(
                "Cross-OS stage2b_sha256 mismatch: {} has {}, {} has {}.",
                receipts[0].os, expected_stage2b, r.os, r.stage2b_sha256
            ));
        }
        if r.unscaled_2a_sha256 != *expected_unscaled {
            return Err(format!(
                "Cross-OS unscaled_2a_sha256 mismatch: {} has {}, {} has {}.",
                receipts[0].os, expected_unscaled, r.os, r.unscaled_2a_sha256
            ));
        }
    }

    let os_list: Vec<&str> = seen_os.iter().map(String::as_str).collect();
    let msg = format!(
        "OK: bootstrap parity check passed ({} OS(es): {}, stage2b={}, unscaled={}).",
        receipts.len(),
        os_list.join(","),
        expected_stage2b,
        expected_unscaled
    );
    Ok(msg)
}

const MAX_GIT_REF_BYTES: usize = 256;
const MAX_SEED_GUARD_PATHS: usize = 16_384;

fn normalize_repo_rel_path(raw: &str) -> Result<String, String> {
    if raw.chars().any(crate::is_control_or_invisible) {
        return Err(
            "Invalid path containing control or invisible characters in seed guard.".to_owned(),
        );
    }
    let replaced = raw.trim().replace('\\', "/");
    let mut parts: Vec<&str> = Vec::new();
    for seg in replaced.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                if parts.pop().is_none() {
                    return Err(
                        "Invalid relative path with parent escape in seed guard.".to_owned()
                    );
                }
            }
            other => parts.push(other),
        }
    }
    Ok(parts.join("/"))
}

/// Rejects any change set editing both `bootstrap/stage0/stage0_min.c` and `compiler/srx-sn/` (`ADR-0009`).
pub fn check_seed_guard_paths(paths: &[String]) -> Result<(), String> {
    if paths.len() > MAX_SEED_GUARD_PATHS {
        return Err(format!(
            "Seed-poisoning guard path list exceeds limit ({MAX_SEED_GUARD_PATHS})."
        ));
    }
    let mut touches_seed = false;
    let mut touches_compiler = false;
    for raw in paths {
        let norm = normalize_repo_rel_path(raw)?;
        if norm.is_empty() {
            continue;
        }
        let lower = norm.to_ascii_lowercase();
        if lower == "bootstrap/stage0/stage0_min.c" {
            touches_seed = true;
        } else if lower == "compiler/srx-sn" || lower.starts_with("compiler/srx-sn/") {
            touches_compiler = true;
        }
    }
    if touches_seed && touches_compiler {
        return Err(
            "ADR-0009 seed-poisoning guard: a single PR must not modify both 'bootstrap/stage0/stage0_min.c' and 'compiler/srx-sn/'."
                .to_owned(),
        );
    }
    Ok(())
}

fn validate_git_ref(flag: &str, raw: &str) -> Result<String, String> {
    if raw.is_empty()
        || raw.len() > MAX_GIT_REF_BYTES
        || raw.starts_with('-')
        || raw.contains("..")
        || raw
            .chars()
            .any(|c| c.is_whitespace() || crate::is_control_or_invisible(c))
    {
        return Err(format!("Invalid {flag} git ref."));
    }
    Ok(raw.to_owned())
}

/// CLI entrypoint for `cargo xtask gates check-seed-guard`.
pub fn run_seed_guard(repo_root: &Path, args: &[String]) -> Result<String, String> {
    let mut paths_arg: Option<String> = None;
    let mut base_ref: Option<String> = None;
    let mut head_ref: Option<String> = None;
    let mut i = 0usize;
    while i < args.len() {
        let arg = args[i].as_str();
        if let Some(val) = arg.strip_prefix("--paths=") {
            if paths_arg.is_some() {
                return Err("Duplicate --paths flag for `gates check-seed-guard`.".to_owned());
            }
            if val.chars().any(crate::is_control_or_invisible) {
                return Err("Invalid --paths value for `gates check-seed-guard`.".to_owned());
            }
            paths_arg = Some(val.to_owned());
            i += 1;
            continue;
        }
        if let Some(val) = arg.strip_prefix("--base=") {
            if base_ref.is_some() {
                return Err("Duplicate --base flag for `gates check-seed-guard`.".to_owned());
            }
            base_ref = Some(validate_git_ref("--base", val)?);
            i += 1;
            continue;
        }
        if let Some(val) = arg.strip_prefix("--head=") {
            if head_ref.is_some() {
                return Err("Duplicate --head flag for `gates check-seed-guard`.".to_owned());
            }
            head_ref = Some(validate_git_ref("--head", val)?);
            i += 1;
            continue;
        }
        match arg {
            "--paths" => {
                if paths_arg.is_some() {
                    return Err("Duplicate --paths flag for `gates check-seed-guard`.".to_owned());
                }
                let Some(val) = args.get(i + 1) else {
                    return Err("Missing value for --paths.".to_owned());
                };
                if val.chars().any(crate::is_control_or_invisible) {
                    return Err("Invalid --paths value for `gates check-seed-guard`.".to_owned());
                }
                paths_arg = Some(val.clone());
                i += 2;
            }
            "--base" => {
                if base_ref.is_some() {
                    return Err("Duplicate --base flag for `gates check-seed-guard`.".to_owned());
                }
                let Some(val) = args.get(i + 1) else {
                    return Err("Missing value for --base.".to_owned());
                };
                base_ref = Some(validate_git_ref("--base", val)?);
                i += 2;
            }
            "--head" => {
                if head_ref.is_some() {
                    return Err("Duplicate --head flag for `gates check-seed-guard`.".to_owned());
                }
                let Some(val) = args.get(i + 1) else {
                    return Err("Missing value for --head.".to_owned());
                };
                head_ref = Some(validate_git_ref("--head", val)?);
                i += 2;
            }
            other => {
                return Err(format!(
                    "Unknown argument '{}' for `gates check-seed-guard`.",
                    crate::verify::sanitize_stderr_snippet(other.as_bytes())
                ));
            }
        }
    }

    let paths: Vec<String> = if let Some(csv) = paths_arg {
        if base_ref.is_some() || head_ref.is_some() {
            return Err("Cannot combine --paths with --base/--head.".to_owned());
        }
        csv.split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect()
    } else {
        let base = base_ref.unwrap_or_else(|| "HEAD~1".to_owned());
        let head = head_ref.unwrap_or_else(|| "HEAD".to_owned());
        let range = format!("{base}..{head}");
        let output = std::process::Command::new("git")
            .args([
                "-c",
                "core.quotePath=false",
                "diff",
                "--name-only",
                &range,
                "--",
            ])
            .current_dir(repo_root)
            .output()
            .map_err(|e| format!("Failed running git diff for seed guard: {e}"))?;
        if !output.status.success() {
            return Err(format!(
                "git diff --name-only {range} failed: {}",
                crate::verify::sanitize_stderr_snippet(&output.stderr)
            ));
        }
        String::from_utf8_lossy(&output.stdout)
            .lines()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect()
    };

    check_seed_guard_paths(&paths)?;
    Ok(format!(
        "Seed-poisoning guard OK ({} changed path(s)).",
        paths.len()
    ))
}

#[cfg(test)]
mod toolchain_tests {
    use super::inspect_toolchains;

    #[test]
    fn toolchain_digest_needs_sha256_or_an_explicit_reason() {
        let entry = |metadata| format!("targets:\n  - target: linux\n{metadata}\n");
        let digest = "0123456789abcdef".repeat(4);
        assert_eq!(
            inspect_toolchains(&entry(format!("    sha256: \"{digest}\""))),
            Ok(1)
        );
        for metadata in [
            "",
            "    sha256: unpinned-host-dev",
            "    sha256: no-valid-digest",
            "    pinned: false",
            "    pinned: false\n    reason: \"\"",
        ] {
            assert!(inspect_toolchains(&entry(metadata.to_owned())).is_err());
        }
        assert_eq!(
            inspect_toolchains(&entry(
                "    pinned: false\n    reason: \"CI does not use this compiler.\"".to_owned()
            )),
            Ok(1)
        );
        assert_eq!(
            inspect_toolchains(&entry(format!(
                "    ci_receipt: pending\n    reason: \"No runner receipt.\"\n    clang_candidate_sha256: \"{digest}\""
            ))),
            Ok(1)
        );
    }
}

#[cfg(test)]
mod zero_entitlement_tests {
    use super::check_zero_entitlement_boundary;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn passed_gate_requires_a_committed_receipt_and_all_metadata() -> Result<(), String> {
        let repo = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let raw = "\
gates:
  - id: G0
    status: passed
    receipt: bench/blood/RESULTS.md
    commit: 314bb16
    date: 2026-12-25
    measured: +0.00% vs C11 switch (limit 10%)
  - id: G1
    status: harness_ready
";
        assert!(super::inspect_gates(raw, &repo).is_ok());
        for (original, invalid) in [
            ("bench/blood/RESULTS.md", "bench/blood/missing.md"),
            ("bench/blood/RESULTS.md", "bench/blood"),
            ("bench/blood/RESULTS.md", "../bench/blood/RESULTS.md"),
            ("commit: 314bb16", "commit: \"\""),
            ("date: 2026-12-25", "# date: 2026-12-25"),
            ("measured: +0.00% vs C11 switch (limit 10%)", "measured: ''"),
            (
                "status: passed",
                "status: passed\n    status: harness_ready",
            ),
        ] {
            assert!(
                super::inspect_gates(&raw.replace(original, invalid), &repo).is_err(),
                "{invalid}"
            );
        }

        let dir = std::env::temp_dir().join(format!(
            "sn-uncommitted-receipt-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_err(|e| e.to_string())?
                .as_nanos(),
        ));
        let git = |args: &[&str]| {
            std::process::Command::new("git")
                .args(args)
                .current_dir(&dir)
                .output()
                .map(|out| out.status.success())
                .map_err(|e| e.to_string())
        };
        fs::create_dir(&dir).map_err(|e| e.to_string())?;
        assert!(git(&["init", "-q"])?);
        assert!(git(&[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            "Fixture",
        ])?);
        fs::write(dir.join("untracked.md"), "measurement").map_err(|e| e.to_string())?;
        let untracked = raw.replace("bench/blood/RESULTS.md", "untracked.md");
        assert!(super::inspect_gates(&untracked, &dir).is_err());
        assert!(git(&["add", "--", "untracked.md"])?);
        assert!(super::inspect_gates(&untracked, &dir).is_err());
        fs::remove_dir_all(dir).map_err(|e| e.to_string())?;
        Ok(())
    }

    #[test]
    fn enforces_zero_entitlement_boundary() -> Result<(), Box<dyn std::error::Error>> {
        let dir = std::env::temp_dir().join(format!(
            "sn-ze-test-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos()
        ));
        let clean_src = dir.join("crates/sn-clean/src");
        let self_src = dir.join("crates/sn-xtask/src");
        fs::create_dir_all(&clean_src)?;
        fs::create_dir_all(&self_src)?;
        fs::write(dir.join("Cargo.toml"), "[workspace]\nmembers = []\n")?;
        fs::write(
            dir.join("crates/sn-clean/Cargo.toml"),
            "[package]\nname = \"sn-clean\"\n",
        )?;
        fs::write(clean_src.join("lib.rs"), "pub fn ok() -> bool { true }\n")?;
        fs::write(
            self_src.join("gates.rs"),
            "const X: &str = \"sharbh-enterprise check_entitlement MeterUsage\";\n",
        )?;

        assert!(check_zero_entitlement_boundary(&dir).is_ok());

        let foo_src = dir.join("crates/sn-foo/src");
        fs::create_dir_all(&foo_src)?;
        fs::write(
            dir.join("crates/sn-foo/Cargo.toml"),
            "[dependencies]\nsharbh-enterprise = \"0.1\"\n",
        )?;
        fs::write(
            foo_src.join("lib.rs"),
            "pub fn check_entitlement() {}\npub struct MeterUsage;\n",
        )?;

        let err = match check_zero_entitlement_boundary(&dir) {
            Ok(()) => return Err("expected zero-entitlement check to fail".into()),
            Err(e) => e,
        };
        assert_eq!(err.lines().count(), 3, "unexpected errors:\n{err}");

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn read_regular_utf8_capped_enforces_limit_and_rejects_symlinks()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = std::env::temp_dir().join(format!(
            "sn-gates-cap-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos()
        ));
        fs::create_dir_all(&dir)?;
        let f = dir.join("gates.yaml");
        fs::write(&f, "gates: []\n")?;
        assert!(super::read_regular_utf8_capped(&f, 64).is_ok());
        assert!(super::read_regular_utf8_capped(&f, 4).is_err());

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let link = dir.join("link.yaml");
            symlink(&f, &link)?;
            assert!(super::read_regular_utf8_capped(&link, 64).is_err());
        }

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn check_bootstrap_receipts_enforces_fixpoint_and_3os_parity()
    -> Result<(), Box<dyn std::error::Error>> {
        use super::check_bootstrap_receipts;

        let dir = std::env::temp_dir().join(format!(
            "sn-bootstrap-receipts-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos()
        ));
        fs::create_dir_all(&dir)?;

        let sha_a = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        let sha_b = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
        let sha_c = "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc";
        let mk = |os: &str, arch: &str, s2b: &str, s2c: &str, u2a: &str, u2b: &str| {
            format!(
                "schema_version=1\nos={os}\narch={arch}\nstage2b_sha256={s2b}\nstage2c_sha256={s2c}\nunscaled_2a_sha256={u2a}\nunscaled_2b_sha256={u2b}\n"
            )
        };

        // 1. 3-OS matching receipts pass (including 1-level nested artifact directory).
        let nested = dir.join("bootstrap-receipt-Windows");
        fs::create_dir_all(&nested)?;
        fs::write(
            dir.join("bootstrap-Linux.txt"),
            mk("linux", "x86_64", sha_a, sha_a, sha_b, sha_b),
        )?;
        fs::write(
            dir.join("bootstrap-macOS.txt"),
            mk("macos", "aarch64", sha_a, sha_a, sha_b, sha_b),
        )?;
        let win_file = nested.join("bootstrap-Windows.txt");
        fs::write(
            &win_file,
            mk("windows", "x86_64", sha_a, sha_a, sha_b, sha_b),
        )?;
        let ok_msg = check_bootstrap_receipts(&dir, 3)?;
        assert!(ok_msg.contains("3 OS(es): linux,macos,windows"));

        // 2. Single-OS --min-os 1 passes.
        let one_dir = dir.join("one");
        fs::create_dir_all(&one_dir)?;
        fs::write(
            one_dir.join("bootstrap-macOS.txt"),
            mk("macos", "aarch64", sha_a, sha_a, sha_b, sha_b),
        )?;
        assert!(check_bootstrap_receipts(&one_dir, 1).is_ok());

        // 3. Cross-OS stage2b_sha256 mismatch fails.
        let xos_dir = dir.join("xos");
        fs::create_dir_all(&xos_dir)?;
        fs::write(
            xos_dir.join("bootstrap-Linux.txt"),
            mk("linux", "x86_64", sha_a, sha_a, sha_b, sha_b),
        )?;
        fs::write(
            xos_dir.join("bootstrap-macOS.txt"),
            mk("macos", "aarch64", sha_c, sha_c, sha_b, sha_b),
        )?;
        fs::write(
            xos_dir.join("bootstrap-Windows.txt"),
            mk("windows", "x86_64", sha_a, sha_a, sha_b, sha_b),
        )?;
        assert!(check_bootstrap_receipts(&xos_dir, 3).is_err());

        // 4. Within-OS stage2b_sha256 != stage2c_sha256 fails.
        let fp_dir = dir.join("fp");
        fs::create_dir_all(&fp_dir)?;
        fs::write(
            fp_dir.join("bootstrap-Linux.txt"),
            mk("linux", "x86_64", sha_a, sha_c, sha_b, sha_b),
        )?;
        assert!(check_bootstrap_receipts(&fp_dir, 1).is_err());

        // 5. Missing required OS when min_os == 3 fails.
        let two_dir = dir.join("two");
        fs::create_dir_all(&two_dir)?;
        fs::write(
            two_dir.join("bootstrap-Linux.txt"),
            mk("linux", "x86_64", sha_a, sha_a, sha_b, sha_b),
        )?;
        fs::write(
            two_dir.join("bootstrap-macOS.txt"),
            mk("macos", "aarch64", sha_a, sha_a, sha_b, sha_b),
        )?;
        assert!(check_bootstrap_receipts(&two_dir, 3).is_err());

        // 6. Duplicate OS and invalid hex fail.
        let dup_dir = dir.join("dup");
        fs::create_dir_all(&dup_dir)?;
        fs::write(
            dup_dir.join("bootstrap-a.txt"),
            mk("linux", "x86_64", sha_a, sha_a, sha_b, sha_b),
        )?;
        fs::write(
            dup_dir.join("bootstrap-b.txt"),
            mk("linux", "aarch64", sha_a, sha_a, sha_b, sha_b),
        )?;
        assert!(check_bootstrap_receipts(&dup_dir, 1).is_err());

        let bad_dir = dir.join("bad");
        fs::create_dir_all(&bad_dir)?;
        fs::write(
            bad_dir.join("bootstrap-Linux.txt"),
            mk("linux", "x86_64", "NOTHEX", "NOTHEX", sha_b, sha_b),
        )?;
        assert!(check_bootstrap_receipts(&bad_dir, 1).is_err());

        // 7. Symlink receipt fails closed.
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let sym_dir = dir.join("sym");
            fs::create_dir_all(&sym_dir)?;
            let target = dir.join("bootstrap-Linux.txt");
            symlink(&target, sym_dir.join("bootstrap-Linux.txt"))?;
            assert!(check_bootstrap_receipts(&sym_dir, 1).is_err());
        }

        // 8. Receipt error tokens scrub K-INV-12 secrets and terminal escapes.
        let scrub_cases = [
            (
                "unknown_key",
                "sk_live_gate_key_canary=1\n".to_owned(),
                "gate_key_canary",
            ),
            (
                "schema_ver",
                "schema_version=SRX-PQC-SK1:gate_ver_canary\n".to_owned(),
                "gate_ver_canary",
            ),
            (
                "compiler",
                format!(
                    "schema_version=2\nos=linux\narch=x86_64\ncompiler=sk_live_gate_cc_canary;bad\nstage2b_sha256={sha_a}\nstage2c_sha256={sha_a}\nunscaled_2a_sha256={sha_b}\nunscaled_2b_sha256={sha_b}\n"
                ),
                "gate_cc_canary",
            ),
            (
                "os",
                format!(
                    "schema_version=1\nos=SRX-PQC-SK1:gate_os_canary\narch=x86_64\nstage2b_sha256={sha_a}\nstage2c_sha256={sha_a}\nunscaled_2a_sha256={sha_b}\nunscaled_2b_sha256={sha_b}\n"
                ),
                "gate_os_canary",
            ),
            (
                "arch",
                format!(
                    "schema_version=1\nos=linux\narch=sk_live_gate_arch_canary;bad\nstage2b_sha256={sha_a}\nstage2c_sha256={sha_a}\nunscaled_2a_sha256={sha_b}\nunscaled_2b_sha256={sha_b}\n"
                ),
                "gate_arch_canary",
            ),
        ];
        for (name, body, canary) in scrub_cases {
            let case_dir = dir.join(format!("scrub_{name}"));
            fs::create_dir_all(&case_dir)?;
            fs::write(case_dir.join("bootstrap-Linux.txt"), body)?;
            let err = check_bootstrap_receipts(&case_dir, 1)
                .err()
                .unwrap_or_default();
            assert!(
                err.contains("[REDACTED:K-INV-12]"),
                "{name}: expected redaction in {err:?}"
            );
            assert!(
                !err.contains(canary),
                "{name}: leaked {canary:?} in {err:?}"
            );
        }

        let bidi_dir = dir.join("scrub_bidi");
        fs::create_dir_all(&bidi_dir)?;
        fs::write(
            bidi_dir.join("bootstrap-Linux.txt"),
            "\x1b[31m\u{202E}sk_live_gate_bidi_canary=1\n",
        )?;
        let bidi_err = check_bootstrap_receipts(&bidi_dir, 1)
            .err()
            .unwrap_or_default();
        assert!(!bidi_err.contains("gate_bidi_canary"), "{bidi_err:?}");
        assert!(
            !bidi_err.contains('\x1b') && !bidi_err.contains('\u{202E}'),
            "{bidi_err:?}"
        );

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn inspect_gates_rejects_absolute_traversal_and_symlink_evidence()
    -> Result<(), Box<dyn std::error::Error>> {
        use super::inspect_gates;

        let dir = std::env::temp_dir().join(format!(
            "sn-gates-ev-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos()
        ));
        fs::create_dir_all(dir.join("ok_dir"))?;
        fs::write(dir.join("ok_dir/file.txt"), "ok\n")?;

        let raw_abs =
            "gates:\n  - id: G0\n    status: harness_ready\n    evidence: \"/etc/passwd\"\n";
        assert!(inspect_gates(raw_abs, &dir).is_err());

        let raw_trav = "gates:\n  - id: G0\n    status: harness_ready\n    evidence: \"ok_dir/../ok_dir/file.txt\"\n";
        assert!(inspect_gates(raw_trav, &dir).is_err());

        let raw_ok =
            "gates:\n  - id: G0\n    status: harness_ready\n    evidence: \"ok_dir/file.txt\"\n";
        assert_eq!(inspect_gates(raw_ok, &dir)?, (1, 0));

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            symlink(dir.join("ok_dir/file.txt"), dir.join("ev_link.txt"))?;
            let raw_sym =
                "gates:\n  - id: G0\n    status: harness_ready\n    evidence: \"ev_link.txt\"\n";
            assert!(inspect_gates(raw_sym, &dir).is_err());
        }

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn check_bootstrap_receipts_rejects_bad_os_arch_tokens_and_symlink_dirs()
    -> Result<(), Box<dyn std::error::Error>> {
        use super::check_bootstrap_receipts;

        let dir = std::env::temp_dir().join(format!(
            "sn-bootstrap-hard-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos()
        ));
        fs::create_dir_all(&dir)?;

        let sha_a = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        let sha_b = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

        let bad_os_dir = dir.join("bad_os");
        fs::create_dir_all(&bad_os_dir)?;
        fs::write(
            bad_os_dir.join("bootstrap-Linux.txt"),
            format!(
                "schema_version=1\nos=Linux\narch=x86_64\nstage2b_sha256={sha_a}\nstage2c_sha256={sha_a}\nunscaled_2a_sha256={sha_b}\nunscaled_2b_sha256={sha_b}\n"
            ),
        )?;
        assert!(check_bootstrap_receipts(&bad_os_dir, 1).is_err());

        let bidi_dir = dir.join("bidi");
        fs::create_dir_all(&bidi_dir)?;
        fs::write(
            bidi_dir.join("bootstrap-Linux.txt"),
            format!(
                "schema_version=1\nos=linux\narch=x86_64\u{202E}\nstage2b_sha256={sha_a}\nstage2c_sha256={sha_a}\nunscaled_2a_sha256={sha_b}\nunscaled_2b_sha256={sha_b}\n"
            ),
        )?;
        assert!(check_bootstrap_receipts(&bidi_dir, 1).is_err());

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let outside = dir.join("outside");
            fs::create_dir_all(&outside)?;
            fs::write(
                outside.join("bootstrap-Linux.txt"),
                format!(
                    "schema_version=1\nos=linux\narch=x86_64\nstage2b_sha256={sha_a}\nstage2c_sha256={sha_a}\nunscaled_2a_sha256={sha_b}\nunscaled_2b_sha256={sha_b}\n"
                ),
            )?;
            let sym_root = dir.join("sym_root");
            fs::create_dir_all(&sym_root)?;
            symlink(&outside, sym_root.join("bootstrap-Linux"))?;
            assert!(check_bootstrap_receipts(&sym_root, 1).is_err());
        }

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn check_bootstrap_receipts_v2_enforces_multi_compiler_ddc_parity()
    -> Result<(), Box<dyn std::error::Error>> {
        use super::check_bootstrap_receipts;

        let dir = std::env::temp_dir().join(format!(
            "sn-bootstrap-v2-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos()
        ));
        fs::create_dir_all(&dir)?;

        let sha_a = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        let sha_b = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
        let sha_c = "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc";
        let mk_v2 = |os: &str, arch: &str, cc: &str, s1: &str, s2b: &str, s2c: &str| {
            format!(
                "schema_version=2\nos={os}\narch={arch}\ncompiler={cc}\nstage1_sha256={s1}\nstage2b_sha256={s2b}\nstage2c_sha256={s2c}\nunscaled_2a_sha256={sha_b}\nunscaled_2b_sha256={sha_b}\n"
            )
        };

        // 1. 2 compilers x 3 OSes (6 receipts) passes.
        let ok_dir = dir.join("ok6");
        fs::create_dir_all(&ok_dir)?;
        for (os, arch, c1, c2) in [
            ("linux", "x86_64", "gcc-15", "clang-20"),
            ("macos", "aarch64", "clang-21", "gcc-15"),
            ("windows", "x86_64", "clang-cl-19", "gcc-15"),
        ] {
            fs::write(
                ok_dir.join(format!("bootstrap-{os}-{c1}.txt")),
                mk_v2(os, arch, c1, sha_a, sha_a, sha_a),
            )?;
            fs::write(
                ok_dir.join(format!("bootstrap-{os}-{c2}.txt")),
                mk_v2(os, arch, c2, sha_a, sha_a, sha_a),
            )?;
        }
        assert!(check_bootstrap_receipts(&ok_dir, 3).is_ok());

        // 2. Duplicate (os, compiler) fails.
        let dup_dir = dir.join("dup");
        fs::create_dir_all(&dup_dir)?;
        fs::write(
            dup_dir.join("bootstrap-linux-a.txt"),
            mk_v2("linux", "x86_64", "gcc-15", sha_a, sha_a, sha_a),
        )?;
        fs::write(
            dup_dir.join("bootstrap-linux-b.txt"),
            mk_v2("linux", "x86_64", "gcc-15", sha_a, sha_a, sha_a),
        )?;
        assert!(check_bootstrap_receipts(&dup_dir, 1).is_err());

        // 3. Missing compiler in v2 fails.
        let miss_cc_dir = dir.join("miss_cc");
        fs::create_dir_all(&miss_cc_dir)?;
        fs::write(
            miss_cc_dir.join("bootstrap-linux.txt"),
            format!(
                "schema_version=2\nos=linux\narch=x86_64\nstage2b_sha256={sha_a}\nstage2c_sha256={sha_a}\nunscaled_2a_sha256={sha_b}\nunscaled_2b_sha256={sha_b}\n"
            ),
        )?;
        assert!(check_bootstrap_receipts(&miss_cc_dir, 1).is_err());

        // 4. Cross-compiler stage2b_sha256 mismatch on same OS fails.
        let xcc_dir = dir.join("xcc");
        fs::create_dir_all(&xcc_dir)?;
        fs::write(
            xcc_dir.join("bootstrap-linux-gcc.txt"),
            mk_v2("linux", "x86_64", "gcc-15", sha_a, sha_a, sha_a),
        )?;
        fs::write(
            xcc_dir.join("bootstrap-linux-clang.txt"),
            mk_v2("linux", "x86_64", "clang-20", sha_c, sha_c, sha_c),
        )?;
        assert!(check_bootstrap_receipts(&xcc_dir, 1).is_err());

        // 5. stage1_sha256 != stage2b_sha256 fails.
        let s1_dir = dir.join("bad_s1");
        fs::create_dir_all(&s1_dir)?;
        fs::write(
            s1_dir.join("bootstrap-linux-gcc.txt"),
            mk_v2("linux", "x86_64", "gcc-15", sha_c, sha_a, sha_a),
        )?;
        assert!(check_bootstrap_receipts(&s1_dir, 1).is_err());

        // 6. Mixed v1 and v2 fails.
        let mix_dir = dir.join("mix");
        fs::create_dir_all(&mix_dir)?;
        fs::write(
            mix_dir.join("bootstrap-linux.txt"),
            format!(
                "schema_version=1\nos=linux\narch=x86_64\nstage2b_sha256={sha_a}\nstage2c_sha256={sha_a}\nunscaled_2a_sha256={sha_b}\nunscaled_2b_sha256={sha_b}\n"
            ),
        )?;
        fs::write(
            mix_dir.join("bootstrap-macos-clang.txt"),
            mk_v2("macos", "aarch64", "clang-21", sha_a, sha_a, sha_a),
        )?;
        assert!(check_bootstrap_receipts(&mix_dir, 1).is_err());

        // 7. 2 compilers on 1 OS fails min_os=3.
        let one_os_dir = dir.join("one_os");
        fs::create_dir_all(&one_os_dir)?;
        fs::write(
            one_os_dir.join("bootstrap-linux-gcc.txt"),
            mk_v2("linux", "x86_64", "gcc-15", sha_a, sha_a, sha_a),
        )?;
        fs::write(
            one_os_dir.join("bootstrap-linux-clang.txt"),
            mk_v2("linux", "x86_64", "clang-20", sha_a, sha_a, sha_a),
        )?;
        assert!(check_bootstrap_receipts(&one_os_dir, 3).is_err());

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn seed_guard_rejects_only_dual_edit_of_seed_and_compiler_sources() {
        use super::check_seed_guard_paths;
        assert!(check_seed_guard_paths(&[]).is_ok());
        assert!(check_seed_guard_paths(&["bootstrap/stage0/stage0_min.c".to_owned()]).is_ok());
        assert!(check_seed_guard_paths(&["compiler/srx-sn/src/main.sn".to_owned()]).is_ok());
        assert!(check_seed_guard_paths(&["README.md".to_owned()]).is_ok());
        assert!(
            check_seed_guard_paths(&[
                "bootstrap/stage0/stage0_min.c".to_owned(),
                "compiler/srx-sn/src/main.sn".to_owned(),
            ])
            .is_err()
        );
        assert!(
            check_seed_guard_paths(&[
                "./bootstrap\\stage0\\stage0_min.c".to_owned(),
                "./compiler/srx-sn/src/lex.sn".to_owned(),
            ])
            .is_err()
        );
    }

    #[test]
    fn seed_guard_blocks_normalization_case_dotdot_and_bad_refs() {
        use super::{check_seed_guard_paths, run_seed_guard};
        use std::path::Path;

        for bad_set in [
            vec![
                "bootstrap//stage0/stage0_min.c".to_owned(),
                "compiler/srx-sn/src/main.sn".to_owned(),
            ],
            vec![
                "bootstrap/foo/../stage0/stage0_min.c".to_owned(),
                "compiler/./srx-sn/src/main.sn".to_owned(),
            ],
            vec![
                "/Bootstrap/Stage0/Stage0_Min.c".to_owned(),
                "COMPILER/srx-sn/sn.toml".to_owned(),
            ],
            vec!["../bootstrap/stage0/stage0_min.c".to_owned()],
            vec!["bootstrap/stage0/stage0_min.c\u{202E}".to_owned()],
        ] {
            assert!(
                check_seed_guard_paths(&bad_set).is_err(),
                "expected error for {bad_set:?}"
            );
        }

        let root = Path::new(".");
        let overlong = "a".repeat(super::MAX_GIT_REF_BYTES + 1);
        for args in [
            vec!["--base".to_owned(), "HEAD..HEAD".to_owned()],
            vec!["--head".to_owned(), "HEAD main".to_owned()],
            vec!["--base".to_owned(), overlong],
            vec!["--paths".to_owned(), "a.rs\u{202E}".to_owned()],
            vec!["--paths=\x1b[31ma.rs".to_owned()],
        ] {
            assert!(
                run_seed_guard(root, &args).is_err(),
                "expected err for {args:?}"
            );
        }

        let bad_flag = "\x1b[31m\u{202E}--bogus".to_owned();
        let err = match run_seed_guard(root, &[bad_flag]) {
            Ok(_) => panic!("expected unknown flag error"),
            Err(e) => e,
        };
        assert!(!err.contains('\x1b'), "ESC leaked in {err:?}");
        assert!(!err.contains('\u{202E}'), "RLO leaked in {err:?}");
    }

    #[test]
    fn assurance_liveness_wiring_passes_repo_and_flags_missing_fixture()
    -> Result<(), Box<dyn std::error::Error>> {
        let repo_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(std::path::Path::parent)
            .ok_or("missing repo root")?;
        assert!(super::check_assurance_liveness_wiring(repo_root).is_ok());

        let dir = std::env::temp_dir().join(format!(
            "sn-assure-06-wire-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir)?;
        let err = match super::check_assurance_liveness_wiring(&dir) {
            Ok(()) => return Err("expected DetectorInert error".into()),
            Err(e) => e,
        };
        assert!(err.starts_with("DetectorInert: SN-ASSURE-06"), "{err}");
        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn gates_toolchains_receipts_and_entitlement_fail_closed_hardening()
    -> Result<(), Box<dyn std::error::Error>> {
        use super::{
            check_bootstrap_receipts, check_zero_entitlement_boundary, inspect_gates,
            inspect_toolchains,
        };
        use std::fs;
        use std::time::{SystemTime, UNIX_EPOCH};

        let dir = std::env::temp_dir().join(format!(
            "sn-gates-hard-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos()
        ));
        fs::create_dir_all(dir.join("ok_dir"))?;
        fs::write(dir.join("ok_dir/file.txt"), "ok\n")?;

        // BiDi/control chars and backslash/drive evidence paths rejected.
        assert!(inspect_gates("gates:\n  - id: G\u{202E}0\n    status: planned\n", &dir).is_err());
        assert!(
            inspect_gates(
                "gates:\n  - id: G0\n    status: harness_ready\n    evidence: \"ok_dir\\\\file.txt\"\n",
                &dir
            )
            .is_err()
        );
        assert!(
            inspect_gates(
                "gates:\n  - id: G0\n    status: harness_ready\n    evidence: \"C:file.txt\"\n",
                &dir
            )
            .is_err()
        );

        // Toolchains: reject BiDi, all-zero SHA-256, and ignore commented lines.
        let zeros = "0".repeat(64);
        let valid_sha = "a".repeat(64);
        assert!(
            inspect_toolchains(&format!(
                "- target: t1\n  sha256: \"{valid_sha}\"\n# \u{202E}bidi\n"
            ))
            .is_err()
        );
        assert!(inspect_toolchains(&format!("- target: t1\n  sha256: \"{zeros}\"\n")).is_err());
        assert_eq!(
            inspect_toolchains(&format!(
                "- target: t1\n  # sha256: invalid\n  sha256: \"{valid_sha}\"\n"
            ))?,
            1
        );

        // Bootstrap receipts: reject all-zero SHA-256 and symlinked ancestor.
        let rcpt_dir = dir.join("receipts");
        fs::create_dir_all(&rcpt_dir)?;
        fs::write(
            rcpt_dir.join("bootstrap-linux.txt"),
            format!(
                "schema_version=1\nos=linux\narch=x86_64\nstage2b_sha256={zeros}\nstage2c_sha256={zeros}\nunscaled_2a_sha256={valid_sha}\nunscaled_2b_sha256={valid_sha}\n"
            ),
        )?;
        assert!(check_bootstrap_receipts(&rcpt_dir, 1).is_err());

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let real_parent = dir.join("real_parent");
            let sub = real_parent.join("sub");
            fs::create_dir_all(&sub)?;
            fs::write(
                sub.join("bootstrap-linux.txt"),
                format!(
                    "schema_version=1\nos=linux\narch=x86_64\nstage2b_sha256={valid_sha}\nstage2c_sha256={valid_sha}\nunscaled_2a_sha256={valid_sha}\nunscaled_2b_sha256={valid_sha}\n"
                ),
            )?;
            let link_parent = dir.join("link_parent");
            symlink(&real_parent, &link_parent)?;
            assert!(check_bootstrap_receipts(&link_parent.join("sub"), 1).is_err());
        }

        // Zero-entitlement boundary fails on invalid UTF-8 .rs and symlinked .rs under crates/*/src/.
        let ent_dir = dir.join("ent");
        let src_dir = ent_dir.join("crates/foo/src");
        fs::create_dir_all(&src_dir)?;
        fs::write(src_dir.join("bad.rs"), [0xFF, 0xFE])?;
        assert!(check_zero_entitlement_boundary(&ent_dir).is_err());

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            fs::remove_file(src_dir.join("bad.rs"))?;
            let ext = ent_dir.join("ext.rs");
            fs::write(&ext, "pub fn ok() {}\n")?;
            symlink(&ext, src_dir.join("sym.rs"))?;
            assert!(check_zero_entitlement_boundary(&ent_dir).is_err());
        }

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }
}
