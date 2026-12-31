//! Pure-`std` `ADR-0009` oracle-soak and decoupling guard (`cargo xtask gates check-oracle-soak`).

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

const MAX_SOAK_FILE_BYTES: u64 = 2 * 1024 * 1024;
const MAX_WORKFLOW_FILES: usize = 128;
const ROLLBACK_ALLOW_MARKER: &str = "adr-0009-rollback-test";
const LEGACY_BACKEND_KEYS: &[&str] = &["SRX_SN_BACKEND", "SRX_BACKEND_SN_VERIFY"];
const DECOUPLED_CRATES: &[&str] = &[
    "crates/sn-site",
    "crates/sn-reg",
    "crates/sn-sys",
    "crates/sn-bridge",
];
const OPTIONAL_ORACLE_CRATES: &[&str] = &[
    "crates/sn-lsp",
    "crates/sn-verify",
    "crates/sn-island",
    "fuzz",
];

fn strip_hash_comment(line: &str) -> &str {
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;
    for (idx, ch) in line.char_indices() {
        if in_double && escaped {
            escaped = false;
            continue;
        }
        match ch {
            '\\' if in_double => escaped = true,
            '\'' if !in_double => in_single = !in_single,
            '"' if !in_single => in_double = !in_double,
            '#' if !in_single && !in_double => return &line[..idx],
            _ => {}
        }
    }
    line
}

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn parse_rust_value_prefix(raw: &str) -> bool {
    let trimmed = raw.trim_start();
    let (quote, rest) = if let Some(after) = trimmed.strip_prefix('"') {
        (Some('"'), after)
    } else if let Some(after) = trimmed.strip_prefix('\'') {
        (Some('\''), after)
    } else {
        (None, trimmed)
    };
    let val = if let Some(q) = quote {
        let Some(end) = rest.find(q) else {
            return false;
        };
        &rest[..end]
    } else {
        let end = rest
            .find(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '-')
            .unwrap_or(rest.len());
        &rest[..end]
    };
    val.eq_ignore_ascii_case("rust")
}

fn line_sets_legacy_rust_backend(code: &str) -> Option<&'static str> {
    let bytes = code.as_bytes();
    for key in LEGACY_BACKEND_KEYS {
        let kb = key.as_bytes();
        let mut search_from = 0usize;
        while let Some(rel_idx) = code[search_from..].find(key) {
            let start = search_from + rel_idx;
            let end = start + kb.len();
            search_from = end;
            let left_ok = start == 0 || !is_ident_byte(bytes[start - 1]);
            let right_ok = end == bytes.len() || !is_ident_byte(bytes[end]);
            if !left_ok || !right_ok {
                continue;
            }
            let after = code[end..].trim_start();
            let rhs = after.strip_prefix('=').or_else(|| after.strip_prefix(':'));
            if let Some(rhs) = rhs
                && parse_rust_value_prefix(rhs)
            {
                return Some(key);
            }
        }
    }
    None
}

fn is_forbidden_soak_char(ch: char) -> bool {
    (ch.is_control() && !matches!(ch, '\n' | '\r' | '\t')) || crate::is_invisible_or_bidi(ch)
}

pub fn scan_workflow_text(rel_path: &str, content: &str, errors: &mut Vec<String>) {
    if content.chars().any(is_forbidden_soak_char) {
        errors.push(format!(
            "{rel_path}: contains forbidden control or invisible/BiDi character."
        ));
    }
    for (idx, line) in content.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if line.contains(ROLLBACK_ALLOW_MARKER) {
            continue;
        }
        let code = strip_hash_comment(line);
        if let Some(key) = line_sets_legacy_rust_backend(code) {
            errors.push(format!(
                "{rel_path}:{}: non-rollback '{key}=rust' override forbidden during ADR-0009 soak (mark rollback tests with '# {ROLLBACK_ALLOW_MARKER}').",
                idx + 1
            ));
        }
    }
}

fn is_dep_kind(s: &str) -> bool {
    matches!(
        s,
        "dependencies" | "dev-dependencies" | "build-dependencies"
    )
}

fn unquote_toml_str(raw: &str) -> Option<String> {
    let trimmed = raw.trim_matches([' ', '\t']);
    if let Some(rest) = trimmed.strip_prefix('\'') {
        let inner = rest.strip_suffix('\'')?;
        if inner.contains('\'') {
            return None;
        }
        return Some(inner.to_owned());
    }
    if let Some(rest) = trimmed.strip_prefix('"') {
        let inner = rest.strip_suffix('"')?;
        let mut out = String::with_capacity(inner.len());
        let mut chars = inner.chars();
        while let Some(ch) = chars.next() {
            if ch == '\\' {
                match chars.next()? {
                    '"' => out.push('"'),
                    '\\' => out.push('\\'),
                    'n' => out.push('\n'),
                    'r' => out.push('\r'),
                    't' => out.push('\t'),
                    other => {
                        out.push('\\');
                        out.push(other);
                    }
                }
            } else {
                out.push(ch);
            }
        }
        return Some(out);
    }
    None
}

fn unquote_toml_key_segment(raw: &str) -> String {
    let trimmed = raw.trim_matches([' ', '\t']);
    unquote_toml_str(trimmed).unwrap_or_else(|| trimmed.to_owned())
}

fn parse_toml_dotted_keys(raw: &str) -> Vec<String> {
    let mut segs = Vec::new();
    let mut start = 0usize;
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;
    for (idx, ch) in raw.char_indices() {
        if in_double && escaped {
            escaped = false;
            continue;
        }
        match ch {
            '\\' if in_double => escaped = true,
            '\'' if !in_double => in_single = !in_single,
            '"' if !in_single => in_double = !in_double,
            '.' if !in_single && !in_double => {
                segs.push(unquote_toml_key_segment(&raw[start..idx]));
                start = idx + 1;
            }
            _ => {}
        }
    }
    segs.push(unquote_toml_key_segment(&raw[start..]));
    segs
}

fn split_toml_kv(line: &str) -> Option<(&str, &str)> {
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;
    for (idx, ch) in line.char_indices() {
        if in_double && escaped {
            escaped = false;
            continue;
        }
        match ch {
            '\\' if in_double => escaped = true,
            '\'' if !in_double => in_single = !in_single,
            '"' if !in_single => in_double = !in_double,
            '=' if !in_single && !in_double => {
                return Some((&line[..idx], &line[idx + 1..]));
            }
            _ => {}
        }
    }
    None
}

fn split_toml_inline_items(inner: &str) -> Vec<&str> {
    let mut items = Vec::new();
    let mut start = 0usize;
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;
    let mut depth = 0usize;
    for (idx, ch) in inner.char_indices() {
        if in_double && escaped {
            escaped = false;
            continue;
        }
        match ch {
            '\\' if in_double => escaped = true,
            '\'' if !in_double => in_single = !in_single,
            '"' if !in_single => in_double = !in_double,
            '[' | '{' if !in_single && !in_double => depth = depth.saturating_add(1),
            ']' | '}' if !in_single && !in_double => depth = depth.saturating_sub(1),
            ',' if !in_single && !in_double && depth == 0 => {
                items.push(&inner[start..idx]);
                start = idx + 1;
            }
            _ => {}
        }
    }
    items.push(&inner[start..]);
    items
}

fn is_dependency_section_segs(segs: &[String]) -> bool {
    (segs.len() == 1 && is_dep_kind(&segs[0]))
        || (segs.len() == 3 && segs[0] == "target" && is_dep_kind(&segs[2]))
}

fn dep_table_name(segs: &[String]) -> Option<&str> {
    if segs.len() == 2 && is_dep_kind(&segs[0]) {
        Some(segs[1].as_str())
    } else if segs.len() == 4 && segs[0] == "target" && is_dep_kind(&segs[2]) {
        Some(segs[3].as_str())
    } else {
        None
    }
}

fn inline_table_has_optional_true(rhs: &str) -> bool {
    let trimmed = rhs.trim();
    let Some(inner) = trimmed.strip_prefix('{').and_then(|s| s.strip_suffix('}')) else {
        return false;
    };
    for item in split_toml_inline_items(inner) {
        let Some((k, v)) = split_toml_kv(item) else {
            continue;
        };
        let key_segs = parse_toml_dotted_keys(k.trim());
        if key_segs.len() == 1 && key_segs[0] == "optional" && v.trim() == "true" {
            return true;
        }
    }
    false
}

fn value_aliases_srx_sn(rhs: &str) -> bool {
    let trimmed = rhs.trim();
    let Some(inner) = trimmed.strip_prefix('{').and_then(|s| s.strip_suffix('}')) else {
        return false;
    };
    for item in split_toml_inline_items(inner) {
        let Some((k, v)) = split_toml_kv(item) else {
            continue;
        };
        let key_segs = parse_toml_dotted_keys(k.trim());
        if key_segs.len() == 1
            && key_segs[0] == "package"
            && unquote_toml_str(v).as_deref() == Some("srx-sn")
        {
            return true;
        }
    }
    false
}

fn push_dep_violation(
    rel_path: &str,
    line_no: usize,
    allow_optional: bool,
    errors: &mut Vec<String>,
) {
    if !allow_optional {
        errors.push(format!(
            "{rel_path}:{line_no}: decoupled crate must not depend on 'srx-sn'."
        ));
    } else {
        errors.push(format!(
            "{rel_path}:{line_no}: srx-sn dependency must set 'optional = true'."
        ));
    }
}

pub fn check_cargo_srx_sn_dep(
    manifest_text: &str,
    rel_path: &str,
    allow_optional: bool,
    errors: &mut Vec<String>,
) {
    if manifest_text.chars().any(is_forbidden_soak_char) {
        errors.push(format!(
            "{rel_path}: contains forbidden control or invisible/BiDi character."
        ));
    }
    let mut in_dep_section = false;
    let mut active_dep_table: Option<(usize, bool, bool)> = None;
    let mut dotted_deps: BTreeMap<String, (usize, bool, bool)> = BTreeMap::new();

    let flush_state = |tbl: &mut Option<(usize, bool, bool)>,
                       dotted: &mut BTreeMap<String, (usize, bool, bool)>,
                       errs: &mut Vec<String>| {
        if let Some((line_no, is_srx_sn, is_optional)) = tbl.take()
            && is_srx_sn
            && (!allow_optional || !is_optional)
        {
            push_dep_violation(rel_path, line_no, allow_optional, errs);
        }
        for (_, (line_no, is_srx_sn, is_optional)) in std::mem::take(dotted) {
            if is_srx_sn && (!allow_optional || !is_optional) {
                push_dep_violation(rel_path, line_no, allow_optional, errs);
            }
        }
    };

    for (idx, raw_line) in manifest_text.lines().enumerate() {
        let line_no = idx + 1;
        let trimmed = strip_hash_comment(raw_line).trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(sec) = trimmed.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            flush_state(&mut active_dep_table, &mut dotted_deps, errors);
            let segs = parse_toml_dotted_keys(sec.trim());
            in_dep_section = is_dependency_section_segs(&segs);
            active_dep_table = dep_table_name(&segs).map(|dep| (line_no, dep == "srx-sn", false));
            continue;
        }
        let Some((raw_key, raw_val)) = split_toml_kv(trimmed) else {
            continue;
        };
        let key_segs = parse_toml_dotted_keys(raw_key.trim());
        let val = raw_val.trim();
        if let Some((_, is_srx_sn, is_optional)) = active_dep_table.as_mut() {
            if key_segs.len() == 1 {
                if key_segs[0] == "package" && unquote_toml_str(val).as_deref() == Some("srx-sn") {
                    *is_srx_sn = true;
                } else if key_segs[0] == "optional" && val == "true" {
                    *is_optional = true;
                }
            }
            continue;
        }
        if !in_dep_section {
            continue;
        }
        if key_segs.len() == 1 {
            let dep = &key_segs[0];
            if (dep == "srx-sn" || value_aliases_srx_sn(val))
                && (!allow_optional || !inline_table_has_optional_true(val))
            {
                push_dep_violation(rel_path, line_no, allow_optional, errors);
            }
        } else if key_segs.len() == 2 {
            let entry = dotted_deps
                .entry(key_segs[0].clone())
                .or_insert_with(|| (line_no, key_segs[0] == "srx-sn", false));
            if key_segs[1] == "package" && unquote_toml_str(val).as_deref() == Some("srx-sn") {
                entry.1 = true;
            } else if key_segs[1] == "optional" && val == "true" {
                entry.2 = true;
            }
        }
    }
    flush_state(&mut active_dep_table, &mut dotted_deps, errors);
}

fn read_regular_utf8_soak(path: &Path, label: &str) -> Result<String, String> {
    let bytes = crate::read_regular_bytes_capped(path, MAX_SOAK_FILE_BYTES)
        .map_err(|e| format!("Failed reading {label}: {e}"))?;
    String::from_utf8(bytes).map_err(|e| format!("Invalid UTF-8 in {label}: {e}"))
}

/// Validates zero non-rollback legacy backend overrides in CI and decoupled `srx-sn` Cargo deps.
pub fn check_oracle_soak(repo_root: &Path) -> Result<String, String> {
    let mut errors = Vec::new();
    let mut workflow_count = 0usize;

    let github_dir = repo_root.join(".github");
    if let Ok(meta) = fs::symlink_metadata(&github_dir)
        && crate::is_symlink_or_reparse(&meta)
    {
        return Err(".github must not be a symlink.".to_owned());
    }
    let wf_dir = github_dir.join("workflows");
    if let Ok(meta) = fs::symlink_metadata(&wf_dir) {
        crate::compiler::reject_symlink_ancestors(&wf_dir)?;
        if crate::is_symlink_or_reparse(&meta) || !meta.file_type().is_dir() {
            return Err(".github/workflows must be a regular non-symlink directory.".to_owned());
        }
        let mut wf_paths = Vec::new();
        for entry in
            fs::read_dir(&wf_dir).map_err(|e| format!("Failed reading .github/workflows: {e}"))?
        {
            if wf_paths.len() >= MAX_WORKFLOW_FILES {
                return Err(format!(
                    ".github/workflows exceeds {MAX_WORKFLOW_FILES} file limit."
                ));
            }
            let entry = entry.map_err(|e| format!("Failed iterating .github/workflows: {e}"))?;
            let path = entry.path();
            let ext = path.extension().and_then(|s| s.to_str()).unwrap_or("");
            if ext.eq_ignore_ascii_case("yml") || ext.eq_ignore_ascii_case("yaml") {
                wf_paths.push(path);
            }
        }
        wf_paths.sort();
        for path in wf_paths {
            let name = path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("workflow.yml");
            let rel = format!(".github/workflows/{name}");
            let content = read_regular_utf8_soak(&path, &rel)?;
            scan_workflow_text(&rel, &content, &mut errors);
            workflow_count += 1;
        }
    }

    let crates_root = repo_root.join("crates");
    if let Ok(meta) = fs::symlink_metadata(&crates_root) {
        if crate::is_symlink_or_reparse(&meta) || !meta.file_type().is_dir() {
            return Err("crates must be a regular non-symlink directory.".to_owned());
        }
        crate::reject_symlink_ancestors(&crates_root)?;
    }

    let mut checked_crates = 0usize;
    for (crates, allow_optional) in [(DECOUPLED_CRATES, false), (OPTIONAL_ORACLE_CRATES, true)] {
        for crate_dir in crates {
            let crate_path = repo_root.join(crate_dir);
            if let Ok(meta) = fs::symlink_metadata(&crate_path) {
                if crate::is_symlink_or_reparse(&meta) {
                    return Err(format!("{crate_dir} must not be a symlink."));
                }
                crate::compiler::reject_symlink_ancestors(&crate_path)?;
            }
            let rel = format!("{crate_dir}/Cargo.toml");
            let path = repo_root.join(&rel);
            if fs::symlink_metadata(&path).is_err() {
                continue;
            }
            let content = read_regular_utf8_soak(&path, &rel)?;
            check_cargo_srx_sn_dep(&content, &rel, allow_optional, &mut errors);
            checked_crates += 1;
        }
    }

    if !errors.is_empty() {
        return Err(errors.join("\n"));
    }
    Ok(format!(
        "Oracle soak guard OK ({workflow_count} workflow(s), {checked_crates} crate manifest(s))."
    ))
}

#[cfg(test)]
mod tests {
    use super::{check_cargo_srx_sn_dep, check_oracle_soak, scan_workflow_text};
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn workflow_scanner_rejects_rust_overrides_and_allows_sn_and_marked_rollback() {
        let content = "\
# SRX_SN_BACKEND=rust
env:
  SRX_SN_BACKEND: rust
  SRX_BACKEND_SN_VERIFY: \"rust\"
  SRX_SN_BACKEND: 'RUST'
  SRX_SN_BACKEND: sn
steps:
  - run: SRX_BACKEND_SN_VERIFY=rust cargo test
  - run: SRX_SN_BACKEND = rust cargo test # trailing
  - run: SRX_SN_BACKEND=rust cargo test # adr-0009-rollback-test
  - run: SRX_BACKEND_SN_VERIFY=sn cargo xtask verify stdlib
";
        let mut errs = Vec::new();
        scan_workflow_text(".github/workflows/ci.yml", content, &mut errs);
        assert_eq!(errs.len(), 5, "unexpected errors:\n{}", errs.join("\n"));
        assert!(errs.iter().all(|e| !e.contains(":1:")));
        assert!(errs.iter().all(|e| !e.contains(":6:")));
        assert!(errs.iter().all(|e| !e.contains(":10:")));
        assert!(errs.iter().all(|e| !e.contains(":11:")));
    }

    #[test]
    fn cargo_dep_checker_enforces_decoupled_and_optional_contracts() {
        let clean = "[dependencies]\n";
        let req_inline = "[dependencies]\nsrx-sn = { path = \"../srx-sn\" }\n";
        let opt_inline = "[dependencies]\nsrx-sn = { path = \"../srx-sn\", optional = true }\n";
        let alias_req = "[dependencies]\noracle = { path = \"../srx-sn\", package = \"srx-sn\" }\n";
        let tbl_req = "[dependencies.srx-sn]\npath = \"../srx-sn\"\n";
        let tbl_opt = "[dependencies.srx-sn]\npath = \"../srx-sn\"\noptional = true\n";

        let mut errs = Vec::new();
        check_cargo_srx_sn_dep(clean, "a/Cargo.toml", false, &mut errs);
        check_cargo_srx_sn_dep(clean, "a/Cargo.toml", true, &mut errs);
        check_cargo_srx_sn_dep(opt_inline, "a/Cargo.toml", true, &mut errs);
        check_cargo_srx_sn_dep(tbl_opt, "a/Cargo.toml", true, &mut errs);
        assert!(errs.is_empty(), "expected no errors, got {errs:?}");

        let mut bad_decoupled = Vec::new();
        check_cargo_srx_sn_dep(req_inline, "d/Cargo.toml", false, &mut bad_decoupled);
        check_cargo_srx_sn_dep(opt_inline, "d/Cargo.toml", false, &mut bad_decoupled);
        check_cargo_srx_sn_dep(alias_req, "d/Cargo.toml", false, &mut bad_decoupled);
        check_cargo_srx_sn_dep(tbl_opt, "d/Cargo.toml", false, &mut bad_decoupled);
        assert_eq!(bad_decoupled.len(), 4, "got {bad_decoupled:?}");

        let mut bad_opt = Vec::new();
        check_cargo_srx_sn_dep(req_inline, "o/Cargo.toml", true, &mut bad_opt);
        check_cargo_srx_sn_dep(alias_req, "o/Cargo.toml", true, &mut bad_opt);
        check_cargo_srx_sn_dep(tbl_req, "o/Cargo.toml", true, &mut bad_opt);
        assert_eq!(bad_opt.len(), 3, "got {bad_opt:?}");
    }

    #[test]
    fn check_oracle_soak_rejects_symlink_workflow_and_passes_clean_fixture() -> Result<(), String> {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "sn-xtask-oracle-soak-{}-{nanos}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        let wf = dir.join(".github/workflows");
        fs::create_dir_all(&wf).map_err(|e| e.to_string())?;
        fs::create_dir_all(dir.join("crates/sn-site")).map_err(|e| e.to_string())?;
        fs::create_dir_all(dir.join("crates/sn-lsp")).map_err(|e| e.to_string())?;
        fs::create_dir_all(dir.join("fuzz")).map_err(|e| e.to_string())?;
        fs::write(wf.join("ci.yml"), "env:\n  SRX_SN_BACKEND: sn\n").map_err(|e| e.to_string())?;
        fs::write(dir.join("crates/sn-site/Cargo.toml"), "[dependencies]\n")
            .map_err(|e| e.to_string())?;
        fs::write(
            dir.join("crates/sn-lsp/Cargo.toml"),
            "[dependencies]\nsrx-sn = { path = \"../srx-sn\", optional = true }\n",
        )
        .map_err(|e| e.to_string())?;
        fs::write(
            dir.join("fuzz/Cargo.toml"),
            "[dependencies]\nsrx-sn = { path = \"../crates/srx-sn\", optional = true }\n",
        )
        .map_err(|e| e.to_string())?;

        let msg = check_oracle_soak(&dir)?;
        assert!(msg.contains("1 workflow(s), 3 crate manifest(s)"), "{msg}");

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let target = dir.join("outside.yml");
            fs::write(&target, "env:\n  SRX_SN_BACKEND: sn\n").map_err(|e| e.to_string())?;
            symlink(&target, wf.join("link.yml")).map_err(|e| e.to_string())?;
            assert!(check_oracle_soak(&dir).is_err());
            fs::remove_file(wf.join("link.yml")).map_err(|e| e.to_string())?;

            // Uppercase workflow extension must still be scanned.
            fs::write(wf.join("CI.YML"), "env:\n  SRX_SN_BACKEND: rust\n")
                .map_err(|e| e.to_string())?;
            assert!(check_oracle_soak(&dir).is_err());
            fs::remove_file(wf.join("CI.YML")).map_err(|e| e.to_string())?;

            // Symlinked crate directory must be rejected.
            let outside_crate = dir.join("outside_crate");
            fs::create_dir_all(&outside_crate).map_err(|e| e.to_string())?;
            fs::write(outside_crate.join("Cargo.toml"), "[dependencies]\n")
                .map_err(|e| e.to_string())?;
            let sn_site = dir.join("crates/sn-site");
            fs::remove_dir_all(&sn_site).map_err(|e| e.to_string())?;
            symlink(&outside_crate, &sn_site).map_err(|e| e.to_string())?;
            assert!(check_oracle_soak(&dir).is_err());
        }

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn cargo_dep_checker_catches_table_aliases_quoted_dotted_keys_and_spoofed_strings() {
        let cases_bad_both = [
            "[dependencies.oracle]\npackage = \"srx-sn\"\npath = \"../srx-sn\"\n",
            "[target.'cfg(unix)'.dependencies.oracle]\npackage = \"srx-sn\"\n",
            "[dependencies.\"srx-sn\"]\npath = \"../srx-sn\"\n",
            "[dependencies]\n\"srx-sn\" = { path = \"../srx-sn\" }\n",
            "[dependencies]\nsrx-sn.path = \"../srx-sn\"\n",
            "[dependencies]\noracle.package = \"srx-sn\"\n",
            "[dependencies]\nsrx-sn = { path = \"../srx-sn, optional = true, x\" }\n",
        ];
        for manifest in cases_bad_both {
            let mut errs_decoupled = Vec::new();
            check_cargo_srx_sn_dep(manifest, "d/Cargo.toml", false, &mut errs_decoupled);
            assert!(
                !errs_decoupled.is_empty(),
                "decoupled must reject:\n{manifest}"
            );
            let mut errs_opt = Vec::new();
            check_cargo_srx_sn_dep(manifest, "o/Cargo.toml", true, &mut errs_opt);
            assert!(
                !errs_opt.is_empty(),
                "optional-only must reject:\n{manifest}"
            );
        }

        let cases_ok_opt_bad_decoupled = [
            "[dependencies.oracle]\npackage = \"srx-sn\"\noptional = true\npath = \"../srx-sn\"\n",
            "[target.'cfg(unix)'.dependencies.oracle]\npackage = \"srx-sn\"\noptional = true\n",
            "[dependencies]\nsrx-sn.path = \"../srx-sn\"\nsrx-sn.optional = true\n",
            "[dependencies]\noracle = { \"package\" = \"srx-sn\", \"optional\" = true }\n",
        ];
        for manifest in cases_ok_opt_bad_decoupled {
            let mut errs_decoupled = Vec::new();
            check_cargo_srx_sn_dep(manifest, "d/Cargo.toml", false, &mut errs_decoupled);
            assert!(
                !errs_decoupled.is_empty(),
                "decoupled must reject optional:\n{manifest}"
            );
            let mut errs_opt = Vec::new();
            check_cargo_srx_sn_dep(manifest, "o/Cargo.toml", true, &mut errs_opt);
            assert!(
                errs_opt.is_empty(),
                "optional-only must accept:\n{manifest}\ngot: {errs_opt:?}"
            );
        }
    }

    #[test]
    fn rejects_invisible_control_chars_and_symlinked_crates_root() -> Result<(), String> {
        let mut wf_errs = Vec::new();
        scan_workflow_text(
            ".github/workflows/ci.yml",
            "env:\n  SRX_SN_\u{200B}BACKEND: rust\n",
            &mut wf_errs,
        );
        assert!(!wf_errs.is_empty());

        let mut wf_bidi = Vec::new();
        scan_workflow_text(".github/workflows/ci.yml", "# ok\u{202E}\n", &mut wf_bidi);
        assert!(!wf_bidi.is_empty());

        let mut dep_errs = Vec::new();
        check_cargo_srx_sn_dep(
            "[dependencies]\nsrx-\u{200B}sn = { path = \"../srx-sn\" }\n",
            "d/Cargo.toml",
            false,
            &mut dep_errs,
        );
        assert!(!dep_errs.is_empty());

        let mut dep_nul = Vec::new();
        check_cargo_srx_sn_dep(
            "[dependencies]\n# x\0y\n",
            "d/Cargo.toml",
            false,
            &mut dep_nul,
        );
        assert!(!dep_nul.is_empty());

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            let dir = std::env::temp_dir().join(format!(
                "sn-xtask-soak-crates-sym-{}-{nanos}",
                std::process::id()
            ));
            let _ = fs::remove_dir_all(&dir);
            let real_crates = dir.join("real_crates");
            fs::create_dir_all(&real_crates).map_err(|e| e.to_string())?;
            symlink(&real_crates, dir.join("crates")).map_err(|e| e.to_string())?;
            assert!(check_oracle_soak(&dir).is_err());
            let _ = fs::remove_dir_all(&dir);
        }

        Ok(())
    }
}
