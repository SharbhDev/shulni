//! Pure-`std`, repo-agnostic verifier for `.srx/reference-facts.yaml` and flat `learn/` docs.
//!
//! Mirrored byte-identically across `sn-xtask` and `pn-xtask` with a locked SHA-256 parity test.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, OpenOptions};
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::time::Instant;

const MAX_FACTS_BYTES: u64 = 2 * 1024 * 1024;
const MAX_DOC_BYTES: u64 = 4 * 1024 * 1024;

#[cfg(unix)]
const fn unix_o_nofollow() -> i32 {
    #[cfg(any(
        target_os = "macos",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly",
        target_os = "ios"
    ))]
    {
        0x0100
    }
    #[cfg(all(
        target_os = "linux",
        any(
            target_arch = "aarch64",
            target_arch = "arm",
            target_arch = "powerpc",
            target_arch = "powerpc64"
        )
    ))]
    {
        // Linux arch/{arm,arm64,powerpc}/include/uapi/asm/fcntl.h: O_NOFOLLOW = 0100000 (0x8000).
        0o100000
    }
    #[cfg(all(
        target_os = "linux",
        not(any(
            target_arch = "aarch64",
            target_arch = "arm",
            target_arch = "powerpc",
            target_arch = "powerpc64"
        ))
    ))]
    {
        // Linux include/uapi/asm-generic/fcntl.h: O_NOFOLLOW = 0400000 (0x20000).
        0o400000
    }
    #[cfg(not(any(
        target_os = "macos",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly",
        target_os = "ios",
        target_os = "linux"
    )))]
    {
        0
    }
}

#[cfg(unix)]
const fn unix_o_nonblock() -> i32 {
    #[cfg(any(
        target_os = "macos",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly",
        target_os = "ios"
    ))]
    {
        0x0004
    }
    #[cfg(all(
        target_os = "linux",
        not(any(
            target_arch = "mips",
            target_arch = "mips64",
            target_arch = "sparc",
            target_arch = "sparc64"
        ))
    ))]
    {
        // Linux include/uapi/asm-generic/fcntl.h: O_NONBLOCK = 04000 (0x0800).
        0o4000
    }
    #[cfg(all(target_os = "linux", any(target_arch = "mips", target_arch = "mips64")))]
    {
        0x0080
    }
    #[cfg(all(
        target_os = "linux",
        any(target_arch = "sparc", target_arch = "sparc64")
    ))]
    {
        0x4000
    }
    #[cfg(not(any(
        target_os = "macos",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly",
        target_os = "ios",
        target_os = "linux"
    )))]
    {
        0
    }
}

/// Repository-specific configuration for `refcheck_core`.
#[derive(Clone, Copy, Debug)]
pub struct RefCheckConfig<'a> {
    pub expected_repo: &'a str,
    pub diag_prefixes: &'a [&'a str],
    pub trika_binaries: &'a [&'a str],
}

/// Parsed CLI command fact from `.srx/reference-facts.yaml`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CmdFact {
    pub binary: String,
    pub subcommand: String,
    pub anchor: String,
    pub maturity: String,
    pub flags: BTreeSet<String>,
    pub summary: String,
}

/// Parsed crate fact from `.srx/reference-facts.yaml`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CrateFact {
    pub name: String,
    pub zero_dep: bool,
    pub maturity: String,
    pub summary: String,
}

/// Parsed diagnostic fact from `.srx/reference-facts.yaml`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiagFact {
    pub code: String,
    pub category: String,
    pub fix_kind: String,
    pub auto_fix: bool,
    pub maturity: String,
    pub summary: String,
}

/// Parsed environment variable fact from `.srx/reference-facts.yaml`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EnvFact {
    pub name: String,
    pub maturity: String,
    pub summary: String,
}

/// Parsed `.srx/reference-facts.yaml` manifest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RefFacts {
    pub repo: String,
    pub version: String,
    pub cmds: BTreeMap<(String, String), CmdFact>,
    pub crates: BTreeMap<String, CrateFact>,
    pub diags: BTreeMap<String, DiagFact>,
    pub envs: BTreeMap<String, EnvFact>,
}

/// Summary returned when `check_repo` passes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RefCheckReport {
    pub files_checked: usize,
    pub cmds_checked: usize,
    pub elapsed_ms: u128,
}

const ALLOWED_REQUIRES: &[&str] = &["SRX_SN_BIN", "c11", "cvc5"];
const WRAPPER_BINARIES: &[&str] = &["env", "sh", "bash", "zsh", "xargs", "timeout", "eval"];

fn has_bad_control_or_bidi(s: &str) -> bool {
    s.chars().any(|c| {
        let code = c as u32;
        (c.is_control() && c != '\n' && c != '\t')
            || matches!(
                code,
                0x200E | 0x200F | 0x202A..=0x202E | 0x2066..=0x2069 | 0x061C
            )
    })
}

fn read_regular_utf8_capped(path: &Path, max_bytes: u64) -> Result<String, String> {
    let meta = fs::symlink_metadata(path).map_err(|e| format!("{e}"))?;
    if meta.file_type().is_symlink() || !meta.file_type().is_file() {
        return Err("path must be a regular non-symlink file".to_owned());
    }
    if meta.len() > max_bytes {
        return Err(format!("file exceeds {max_bytes} byte limit"));
    }
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(unix_o_nofollow() | unix_o_nonblock());
    }
    let file = opts.open(path).map_err(|e| format!("{e}"))?;
    let fmeta = file.metadata().map_err(|e| format!("{e}"))?;
    if !fmeta.file_type().is_file() {
        return Err("path is not a regular file".to_owned());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.dev() != fmeta.dev() || meta.ino() != fmeta.ino() {
            return Err("file changed identity while opening".to_owned());
        }
    }
    if fmeta.len() > max_bytes {
        return Err(format!("file exceeds {max_bytes} byte limit"));
    }
    let mut buf = Vec::new();
    file.take(max_bytes.saturating_add(1))
        .read_to_end(&mut buf)
        .map_err(|e| format!("{e}"))?;
    if (buf.len() as u64) > max_bytes {
        return Err(format!("file exceeds {max_bytes} byte limit"));
    }
    let text = String::from_utf8(buf).map_err(|e| format!("invalid UTF-8: {e}"))?;
    if has_bad_control_or_bidi(&text) {
        return Err("file contains disallowed control or BiDi override characters".to_owned());
    }
    Ok(text.replace("\r\n", "\n"))
}

fn validate_repo_path(repo_canon: &Path, rel: &str) -> Result<PathBuf, String> {
    if rel.is_empty() || rel.contains('\0') {
        return Err("empty or NUL path".to_owned());
    }
    let rel_path = Path::new(rel);
    if rel_path.is_absolute() {
        return Err(format!("path '{rel}' must be relative"));
    }
    let mut comps = Vec::new();
    for c in rel_path.components() {
        match c {
            Component::Normal(s) => comps.push(s),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(format!("path '{rel}' must not traverse outside repo root"));
            }
        }
    }
    if comps.is_empty() {
        return Err(format!("path '{rel}' resolves to empty component list"));
    }
    let mut joined = repo_canon.to_path_buf();
    for part in &comps {
        joined.push(part);
    }
    let Some(parent) = joined.parent() else {
        return Err(format!("path '{rel}' has no parent directory"));
    };
    let parent_canon =
        fs::canonicalize(parent).map_err(|e| format!("path '{rel}' parent missing: {e}"))?;
    if !parent_canon.starts_with(repo_canon) {
        return Err(format!("path '{rel}' escapes canonical repo root"));
    }
    // Check intermediate components for symlinks inside the repo root.
    let mut cursor = repo_canon.to_path_buf();
    for (idx, part) in comps.iter().enumerate() {
        cursor.push(part);
        let meta =
            fs::symlink_metadata(&cursor).map_err(|e| format!("path '{rel}' missing: {e}"))?;
        if meta.file_type().is_symlink() {
            return Err(format!("path '{rel}' traverses or ends at a symlink"));
        }
        let is_last = idx + 1 == comps.len();
        if !is_last && !meta.file_type().is_dir() {
            return Err(format!("path '{rel}' parent component is not a directory"));
        }
        if is_last && meta.file_type().is_file() {
            let mut opts = OpenOptions::new();
            opts.read(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                opts.custom_flags(unix_o_nofollow() | unix_o_nonblock());
            }
            let _ = opts
                .open(&cursor)
                .map_err(|e| format!("path '{rel}' failed O_NOFOLLOW open: {e}"))?;
        } else if is_last && !meta.file_type().is_dir() {
            return Err(format!("path '{rel}' is not a regular file or directory"));
        }
    }
    Ok(cursor)
}

/// Parse and validate `.srx/reference-facts.yaml` inside `repo_root`.
pub fn parse_reference_facts(
    repo_root: &Path,
    expected_repo: &str,
) -> Result<RefFacts, Vec<String>> {
    let rel = ".srx/reference-facts.yaml";
    let repo_canon = match fs::canonicalize(repo_root) {
        Ok(p) => p,
        Err(e) => {
            return Err(vec![format!(
                "{rel}:1 [REF_BROKEN_PATH] failed canonicalizing repo root: {e}"
            )]);
        }
    };
    let path = match validate_repo_path(&repo_canon, rel) {
        Ok(p) => p,
        Err(e) => return Err(vec![format!("{rel}:1 [REF_BROKEN_PATH] {e}")]),
    };
    let text = match read_regular_utf8_capped(&path, MAX_FACTS_BYTES) {
        Ok(t) => t,
        Err(e) => return Err(vec![format!("{rel}:1 [REF_BROKEN_PATH] {e}")]),
    };

    let mut errors = Vec::new();
    let mut schema_ok = false;
    let mut repo = String::new();
    let mut version = String::new();
    let mut cmds: BTreeMap<(String, String), CmdFact> = BTreeMap::new();
    let mut crates: BTreeMap<String, CrateFact> = BTreeMap::new();
    let mut diags: BTreeMap<String, DiagFact> = BTreeMap::new();
    let mut envs: BTreeMap<String, EnvFact> = BTreeMap::new();

    for (idx, raw_line) in text.lines().enumerate() {
        let line_no = idx + 1;
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.contains(" &")
            || line.starts_with('&')
            || line.contains(" *")
            || line.starts_with('*')
        {
            errors.push(format!(
                "{rel}:{line_no} [REF_UNSUPPORTED_SHELL] YAML anchors or aliases are forbidden in reference-facts.yaml"
            ));
            continue;
        }
        if line == "schema: 1" {
            schema_ok = true;
        } else if let Some(val) = line.strip_prefix("repo: ") {
            repo = val.trim().trim_matches('"').to_owned();
        } else if let Some(val) = line.strip_prefix("version: ") {
            version = val.trim().trim_matches('"').to_owned();
        } else if let Some(rest) = line.strip_prefix("cmd: ") {
            let parts: Vec<&str> = rest.split('|').collect();
            if parts.len() != 6 {
                errors.push(format!(
                    "{rel}:{line_no} [REF_UNSUPPORTED_SHELL] cmd record requires 6 pipe fields"
                ));
                continue;
            }
            let key = (parts[0].to_owned(), parts[1].to_owned());
            let flags: BTreeSet<String> = parts[4]
                .split(',')
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect();
            let fact = CmdFact {
                binary: parts[0].to_owned(),
                subcommand: parts[1].to_owned(),
                anchor: parts[2].to_owned(),
                maturity: parts[3].to_owned(),
                flags,
                summary: parts[5].to_owned(),
            };
            if cmds.insert(key.clone(), fact).is_some() {
                errors.push(format!(
                    "{rel}:{line_no} [REF_UNSUPPORTED_SHELL] duplicate cmd record '{} {}'",
                    key.0, key.1
                ));
            }
        } else if let Some(rest) = line.strip_prefix("crate: ") {
            let parts: Vec<&str> = rest.split('|').collect();
            if parts.len() != 4 {
                errors.push(format!(
                    "{rel}:{line_no} [REF_UNSUPPORTED_SHELL] crate record requires 4 pipe fields"
                ));
                continue;
            }
            let zero_dep = match parts[1] {
                "true" => true,
                "false" => false,
                other => {
                    errors.push(format!(
                        "{rel}:{line_no} [REF_UNSUPPORTED_SHELL] invalid zero_dep bool '{other}'"
                    ));
                    continue;
                }
            };
            let fact = CrateFact {
                name: parts[0].to_owned(),
                zero_dep,
                maturity: parts[2].to_owned(),
                summary: parts[3].to_owned(),
            };
            if crates.insert(fact.name.clone(), fact).is_some() {
                errors.push(format!(
                    "{rel}:{line_no} [REF_UNSUPPORTED_SHELL] duplicate crate record '{}'",
                    parts[0]
                ));
            }
        } else if let Some(rest) = line.strip_prefix("diag: ") {
            let parts: Vec<&str> = rest.split('|').collect();
            if parts.len() != 6 {
                errors.push(format!(
                    "{rel}:{line_no} [REF_UNSUPPORTED_SHELL] diag record requires 6 pipe fields"
                ));
                continue;
            }
            let auto_fix = match parts[3] {
                "true" => true,
                "false" => false,
                other => {
                    errors.push(format!(
                        "{rel}:{line_no} [REF_UNSUPPORTED_SHELL] invalid auto_fix bool '{other}'"
                    ));
                    continue;
                }
            };
            let fact = DiagFact {
                code: parts[0].to_owned(),
                category: parts[1].to_owned(),
                fix_kind: parts[2].to_owned(),
                auto_fix,
                maturity: parts[4].to_owned(),
                summary: parts[5].to_owned(),
            };
            if diags.insert(fact.code.clone(), fact).is_some() {
                errors.push(format!(
                    "{rel}:{line_no} [REF_UNSUPPORTED_SHELL] duplicate diag record '{}'",
                    parts[0]
                ));
            }
        } else if let Some(rest) = line.strip_prefix("env: ") {
            let parts: Vec<&str> = rest.split('|').collect();
            if parts.len() != 3 {
                errors.push(format!(
                    "{rel}:{line_no} [REF_UNSUPPORTED_SHELL] env record requires 3 pipe fields"
                ));
                continue;
            }
            let fact = EnvFact {
                name: parts[0].to_owned(),
                maturity: parts[1].to_owned(),
                summary: parts[2].to_owned(),
            };
            if envs.insert(fact.name.clone(), fact).is_some() {
                errors.push(format!(
                    "{rel}:{line_no} [REF_UNSUPPORTED_SHELL] duplicate env record '{}'",
                    parts[0]
                ));
            }
        } else {
            errors.push(format!(
                "{rel}:{line_no} [REF_UNSUPPORTED_SHELL] unknown manifest line '{line}'"
            ));
        }
    }

    if !schema_ok {
        errors.push(format!("{rel}:1 [REF_UNSUPPORTED_SHELL] missing schema: 1"));
    }
    if repo != expected_repo {
        errors.push(format!(
            "{rel}:1 [REF_UNSUPPORTED_SHELL] repo '{repo}' does not match expected '{expected_repo}'"
        ));
    }
    if version.is_empty() {
        errors.push(format!(
            "{rel}:1 [REF_UNSUPPORTED_SHELL] missing version field"
        ));
    }
    if cmds.is_empty() || crates.is_empty() || diags.is_empty() {
        errors.push(format!(
            "{rel}:1 [REF_UNSUPPORTED_SHELL] manifest must contain non-empty cmd, crate, and diag records"
        ));
    }

    if !errors.is_empty() {
        errors.sort();
        return Err(errors);
    }

    Ok(RefFacts {
        repo,
        version,
        cmds,
        crates,
        diags,
        envs,
    })
}

#[derive(Default)]
struct FrontMatter {
    diataxis: String,
    scope: String,
    paths: Vec<(usize, String)>,
    symbols: Vec<(usize, String)>,
    diagnostics: Vec<(usize, String)>,
}

fn parse_frontmatter<'a>(
    rel: &str,
    content: &'a str,
    errors: &mut Vec<String>,
) -> Option<(FrontMatter, usize, &'a str)> {
    let mut lines = content.lines().enumerate();
    let Some((_, first)) = lines.next() else {
        errors.push(format!(
            "{rel}:1 [REF_UNSUPPORTED_SHELL] empty document missing frontmatter"
        ));
        return None;
    };
    if first.trim() != "---" {
        errors.push(format!(
            "{rel}:1 [REF_UNSUPPORTED_SHELL] document must start with flat YAML frontmatter '---'"
        ));
        return None;
    }

    let mut fm = FrontMatter::default();
    let mut current_list: Option<&str> = None;
    let mut close_line: Option<usize> = None;
    let mut body_offset = first.len() + 1;

    for (idx, line) in lines {
        let line_no = idx + 1;
        body_offset = body_offset.saturating_add(line.len()).saturating_add(1);
        let trimmed = line.trim();
        if trimmed == "---" {
            close_line = Some(line_no);
            break;
        }
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if let Some(item) = trimmed.strip_prefix("- ") {
            let val = item.trim().trim_matches('"').trim_matches('\'').to_owned();
            match current_list {
                Some("paths") => fm.paths.push((line_no, val)),
                Some("symbols") => fm.symbols.push((line_no, val)),
                Some("diagnostics") => fm.diagnostics.push((line_no, val)),
                _ => errors.push(format!(
                    "{rel}:{line_no} [REF_UNSUPPORTED_SHELL] unexpected list item outside paths/symbols/diagnostics"
                )),
            }
            continue;
        }
        if line.starts_with(' ') || line.starts_with('\t') {
            errors.push(format!(
                "{rel}:{line_no} [REF_UNSUPPORTED_SHELL] nested frontmatter keys are forbidden"
            ));
            continue;
        }
        current_list = None;
        let Some((key, raw_val)) = trimmed.split_once(':') else {
            errors.push(format!(
                "{rel}:{line_no} [REF_UNSUPPORTED_SHELL] malformed frontmatter line"
            ));
            continue;
        };
        let key = key.trim();
        let val = raw_val.trim().trim_matches('"').trim_matches('\'');
        match key {
            "diataxis" => fm.diataxis = val.to_owned(),
            "scope" => fm.scope = val.to_owned(),
            "paths" => {
                if val.is_empty() {
                    current_list = Some("paths");
                } else {
                    errors.push(format!(
                        "{rel}:{line_no} [REF_UNSUPPORTED_SHELL] paths must use a YAML block list"
                    ));
                }
            }
            "symbols" => {
                if val.is_empty() {
                    current_list = Some("symbols");
                } else {
                    errors.push(format!(
                        "{rel}:{line_no} [REF_UNSUPPORTED_SHELL] symbols must use a YAML block list"
                    ));
                }
            }
            "diagnostics" => {
                if val.is_empty() {
                    current_list = Some("diagnostics");
                } else {
                    errors.push(format!(
                        "{rel}:{line_no} [REF_UNSUPPORTED_SHELL] diagnostics must use a YAML block list"
                    ));
                }
            }
            other => {
                errors.push(format!(
                    "{rel}:{line_no} [REF_UNSUPPORTED_SHELL] unsupported frontmatter key '{other}'"
                ));
            }
        }
    }

    let Some(end_line) = close_line else {
        errors.push(format!(
            "{rel}:1 [REF_UNSUPPORTED_SHELL] unclosed YAML frontmatter"
        ));
        return None;
    };
    if !matches!(
        fm.diataxis.as_str(),
        "tutorial" | "howto" | "troubleshooting"
    ) {
        errors.push(format!(
            "{rel}:1 [REF_UNSUPPORTED_SHELL] diataxis must be tutorial, howto, or troubleshooting"
        ));
    }
    if fm.scope != "shipped_001" {
        errors.push(format!(
            "{rel}:1 [REF_UNSUPPORTED_SHELL] scope must be shipped_001"
        ));
    }
    let body = content.get(body_offset..).unwrap_or("");
    Some((fm, end_line, body))
}

fn split_simple_shell(line: &str) -> Result<Vec<String>, String> {
    let mut tokens = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let chars: Vec<char> = line.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        let ch = chars[i];
        if let Some(q) = quote {
            if ch == q {
                quote = None;
            } else {
                cur.push(ch);
            }
            i += 1;
            continue;
        }
        match ch {
            '\'' | '"' => {
                quote = Some(ch);
                i += 1;
            }
            ' ' | '\t' => {
                if !cur.is_empty() {
                    tokens.push(std::mem::take(&mut cur));
                }
                i += 1;
            }
            '|' | ';' | '&' | '>' | '<' | '`' => {
                return Err(format!("disallowed shell operator '{ch}' in verify=cmd"));
            }
            '$' if chars.get(i + 1) == Some(&'(') => {
                return Err("disallowed subshell '$(' in verify=cmd".to_owned());
            }
            _ => {
                cur.push(ch);
                i += 1;
            }
        }
    }
    if quote.is_some() {
        return Err("unclosed quote in verify=cmd".to_owned());
    }
    if !cur.is_empty() {
        tokens.push(cur);
    }
    Ok(tokens)
}

fn extract_backtick_tokens(line: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = line;
    while let Some(start) = rest.find('`') {
        let after = &rest[start + 1..];
        let Some(end) = after.find('`') else {
            break;
        };
        out.push(&after[..end]);
        rest = &after[end + 1..];
    }
    out
}

fn looks_like_diag_code(tok: &str, cfg: RefCheckConfig<'_>) -> bool {
    if tok.len() < 4
        || !tok
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
    {
        return false;
    }
    cfg.diag_prefixes.iter().any(|p| tok.starts_with(p))
}

fn is_known_symbol(facts: &RefFacts, sym: &str) -> bool {
    if facts.crates.contains_key(sym)
        || facts.diags.contains_key(sym)
        || facts.envs.contains_key(sym)
    {
        return true;
    }
    facts
        .cmds
        .keys()
        .any(|(bin, sub)| bin == sym || format!("{bin} {sub}") == sym || sub == sym)
}

fn unwrap_cargo_run(tokens: &[String]) -> Option<(String, &[String])> {
    if tokens.first().map(String::as_str) != Some("cargo")
        || tokens.get(1).map(String::as_str) != Some("run")
    {
        return None;
    }
    let mut bin: Option<String> = None;
    let mut i = 2usize;
    while i < tokens.len() {
        let t = tokens[i].as_str();
        if t == "--" {
            let binary = bin?;
            return Some((binary, &tokens[i + 1..]));
        }
        if matches!(t, "-p" | "--package" | "--bin") {
            let val = tokens.get(i + 1)?;
            bin = Some(val.clone());
            i += 2;
        } else if let Some(val) = t.strip_prefix("--package=") {
            bin = Some(val.to_owned());
            i += 1;
        } else if let Some(val) = t.strip_prefix("--bin=") {
            bin = Some(val.to_owned());
            i += 1;
        } else if matches!(t, "--manifest-path" | "--features" | "--target") {
            i += 2;
        } else {
            i += 1;
        }
    }
    None
}

fn validate_verify_cmd(
    rel: &str,
    line_no: usize,
    raw_line: &str,
    facts: &RefFacts,
    errors: &mut Vec<String>,
) {
    let trimmed = raw_line.trim();
    if trimmed.is_empty() || trimmed.starts_with('#') {
        return;
    }
    let tokens = match split_simple_shell(trimmed) {
        Ok(t) => t,
        Err(msg) => {
            errors.push(format!("{rel}:{line_no} [REF_UNSUPPORTED_SHELL] {msg}"));
            return;
        }
    };
    if tokens.is_empty() {
        return;
    }
    if WRAPPER_BINARIES.contains(&tokens[0].as_str()) {
        errors.push(format!(
            "{rel}:{line_no} [REF_UNSUPPORTED_SHELL] wrapper command '{}' is forbidden in verify=cmd",
            tokens[0]
        ));
        return;
    }

    let (binary, rest): (String, &[String]) = if let Some((b, r)) = unwrap_cargo_run(&tokens) {
        (b, r)
    } else {
        (tokens[0].clone(), &tokens[1..])
    };

    // Find the longest matching subcommand prefix for `binary`.
    let mut best: Option<(&CmdFact, usize)> = None;
    for ((b, sub), fact) in &facts.cmds {
        if b != &binary {
            continue;
        }
        let sub_parts: Vec<&str> = sub.split_whitespace().collect();
        if sub_parts.len() <= rest.len()
            && sub_parts
                .iter()
                .zip(rest.iter())
                .all(|(expected, actual)| *expected == actual.as_str())
        {
            match best {
                Some((_, prev_len)) if sub_parts.len() <= prev_len => {}
                _ => best = Some((fact, sub_parts.len())),
            }
        }
    }

    let Some((fact, consumed)) = best else {
        let preview = rest.iter().take(2).cloned().collect::<Vec<_>>().join(" ");
        errors.push(format!(
            "{rel}:{line_no} [REF_BROKEN_CMD] unknown command '{binary} {preview}'"
        ));
        return;
    };
    if fact.maturity != "shipped" {
        errors.push(format!(
            "{rel}:{line_no} [REF_BROKEN_CMD] command '{} {}' has maturity '{}' (expected shipped)",
            fact.binary, fact.subcommand, fact.maturity
        ));
        return;
    }

    for tok in &rest[consumed..] {
        if tok == "--" {
            break;
        }
        if !tok.starts_with('-') || tok == "-" {
            continue;
        }
        let flag = tok.split('=').next().unwrap_or(tok.as_str());
        if !fact.flags.contains(flag) {
            errors.push(format!(
                "{rel}:{line_no} [REF_BROKEN_FLAG] unknown flag '{flag}' for '{} {}'",
                fact.binary, fact.subcommand
            ));
        }
    }
}

fn validate_verify_external(
    rel: &str,
    line_no: usize,
    raw_line: &str,
    cfg: RefCheckConfig<'_>,
    errors: &mut Vec<String>,
) {
    let trimmed = raw_line.trim();
    if trimmed.is_empty() || trimmed.starts_with('#') {
        return;
    }
    let first = trimmed.split_whitespace().next().unwrap_or("");
    if cfg.trika_binaries.contains(&first) {
        errors.push(format!(
            "{rel}:{line_no} [REF_BROKEN_CMD] Trika binary '{first}' is forbidden in verify=external"
        ));
        return;
    }
    if first == "cargo" {
        let parts: Vec<&str> = trimmed.split_whitespace().collect();
        if parts.get(1) == Some(&"xtask") {
            errors.push(format!(
                "{rel}:{line_no} [REF_BROKEN_CMD] 'cargo xtask' is forbidden in verify=external"
            ));
        } else if let Some(owned) = {
            let v: Vec<String> = parts.iter().map(|s| (*s).to_owned()).collect();
            unwrap_cargo_run(&v).map(|(b, _)| b)
        } && cfg.trika_binaries.contains(&owned.as_str())
        {
            errors.push(format!(
                "{rel}:{line_no} [REF_BROKEN_CMD] Trika package '{owned}' is forbidden in verify=external"
            ));
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FenceKind {
    None,
    Other,
    VerifyCmd,
    VerifyExternal,
    VerifyOutput,
}

fn parse_fence_info(rel: &str, line_no: usize, info: &str, errors: &mut Vec<String>) -> FenceKind {
    let mut parts = info.split_whitespace();
    let lang = parts.next().unwrap_or("");
    if !matches!(lang, "sh" | "bash" | "console") {
        return FenceKind::Other;
    }
    let mut kind: Option<FenceKind> = None;
    for part in parts {
        if let Some(val) = part.strip_prefix("verify=") {
            match val {
                "cmd" => kind = Some(FenceKind::VerifyCmd),
                "external" => kind = Some(FenceKind::VerifyExternal),
                "output" => kind = Some(FenceKind::VerifyOutput),
                other => {
                    errors.push(format!(
                        "{rel}:{line_no} [REF_UNSUPPORTED_SHELL] unknown verify tag '{other}'"
                    ));
                    return FenceKind::Other;
                }
            }
        } else if let Some(req) = part.strip_prefix("requires=") {
            if !ALLOWED_REQUIRES.contains(&req) {
                errors.push(format!(
                    "{rel}:{line_no} [REF_UNSUPPORTED_SHELL] unknown requires key '{req}'"
                ));
            }
        } else {
            errors.push(format!(
                "{rel}:{line_no} [REF_UNSUPPORTED_SHELL] unexpected fence attribute '{part}'"
            ));
        }
    }
    match kind {
        Some(k) => k,
        None => {
            errors.push(format!(
                "{rel}:{line_no} [REF_UNSUPPORTED_SHELL] shell fence '{lang}' requires verify=cmd, verify=external, or verify=output"
            ));
            FenceKind::Other
        }
    }
}

fn check_doc_file(
    repo_canon: &Path,
    rel: &str,
    facts: &RefFacts,
    cfg: RefCheckConfig<'_>,
    errors: &mut Vec<String>,
) -> usize {
    let full = match validate_repo_path(repo_canon, rel) {
        Ok(p) => p,
        Err(e) => {
            errors.push(format!("{rel}:1 [REF_BROKEN_PATH] {e}"));
            return 0;
        }
    };
    let content = match read_regular_utf8_capped(&full, MAX_DOC_BYTES) {
        Ok(c) => c,
        Err(e) => {
            errors.push(format!("{rel}:1 [REF_BROKEN_PATH] {e}"));
            return 0;
        }
    };
    let Some((fm, end_line, body)) = parse_frontmatter(rel, &content, errors) else {
        return 0;
    };

    for (line_no, p) in fm.paths {
        if let Err(msg) = validate_repo_path(repo_canon, &p) {
            errors.push(format!("{rel}:{line_no} [REF_BROKEN_PATH] {msg}"));
        }
    }
    for (line_no, sym) in fm.symbols {
        if !is_known_symbol(facts, &sym) {
            errors.push(format!(
                "{rel}:{line_no} [REF_BROKEN_CMD] unknown symbol '{sym}' in reference-facts.yaml"
            ));
        }
    }
    for (line_no, diag) in fm.diagnostics {
        if !facts.diags.contains_key(&diag) {
            errors.push(format!(
                "{rel}:{line_no} [REF_BROKEN_DIAG] unknown diagnostic '{diag}' in reference-facts.yaml"
            ));
        }
    }

    let mut fence = FenceKind::None;
    let mut cmds_checked = 0usize;
    for (idx, line) in body.lines().enumerate() {
        let line_no = end_line + idx + 1;
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") {
            if fence == FenceKind::None {
                let info = trimmed.trim_start_matches('`').trim();
                fence = parse_fence_info(rel, line_no, info, errors);
            } else {
                fence = FenceKind::None;
            }
            continue;
        }
        match fence {
            FenceKind::VerifyCmd => {
                if !trimmed.is_empty() && !trimmed.starts_with('#') {
                    cmds_checked += 1;
                }
                validate_verify_cmd(rel, line_no, line, facts, errors);
            }
            FenceKind::VerifyExternal => {
                validate_verify_external(rel, line_no, line, cfg, errors);
            }
            FenceKind::VerifyOutput | FenceKind::Other => {}
            FenceKind::None => {
                for tok in extract_backtick_tokens(line) {
                    if looks_like_diag_code(tok, cfg)
                        && !facts.envs.contains_key(tok)
                        && !facts.diags.contains_key(tok)
                    {
                        errors.push(format!(
                            "{rel}:{line_no} [REF_BROKEN_DIAG] unknown diagnostic '{tok}'"
                        ));
                    }
                }
            }
        }
    }
    if fence != FenceKind::None {
        errors.push(format!(
            "{rel}:{end_line} [REF_UNSUPPORTED_SHELL] unclosed code fence"
        ));
    }
    cmds_checked
}

fn collect_target_docs(repo_root: &Path) -> Result<Vec<String>, String> {
    let learn_dir = repo_root.join("learn");
    if !learn_dir.is_dir() {
        return Ok(Vec::new());
    }
    let mut rels = Vec::new();
    let entries = fs::read_dir(&learn_dir).map_err(|e| format!("failed reading learn/: {e}"))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("failed reading learn/ entry: {e}"))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if name == "troubleshooting.md" || (name.starts_with("cookbook-") && name.ends_with(".md"))
        {
            rels.push(format!("learn/{name}"));
        }
    }
    rels.sort();
    Ok(rels)
}

/// Validate `.srx/reference-facts.yaml` and all flat `learn/troubleshooting.md` / `learn/cookbook-*.md` files.
pub fn check_repo(
    repo_root: &Path,
    cfg: RefCheckConfig<'_>,
) -> Result<RefCheckReport, Vec<String>> {
    let start = Instant::now();
    let facts = parse_reference_facts(repo_root, cfg.expected_repo)?;
    let repo_canon = fs::canonicalize(repo_root)
        .map_err(|e| vec![format!(".srx/reference-facts.yaml:1 [REF_BROKEN_PATH] {e}")])?;
    let docs = collect_target_docs(repo_root)
        .map_err(|e| vec![format!("learn:1 [REF_BROKEN_PATH] {e}")])?;

    let mut errors = Vec::new();
    let mut cmds_checked = 0usize;
    for rel in &docs {
        cmds_checked += check_doc_file(&repo_canon, rel, &facts, cfg, &mut errors);
    }
    if !errors.is_empty() {
        errors.sort();
        return Err(errors);
    }
    Ok(RefCheckReport {
        files_checked: docs.len(),
        cmds_checked,
        elapsed_ms: start.elapsed().as_millis(),
    })
}
