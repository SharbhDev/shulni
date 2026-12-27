//! Shared pure-`std` Phase 1B onboarding kata manifest parser and scratch runner.
//!
//! Keep this file byte-identical across `sn-xtask`, `pn-xtask`, and `srx-xtask`.
//! Note: `.srx/learn-scratch/` is a gitignored local scratch workspace that keeps
//! `git status` clean. It is NOT an OS security sandbox.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs::{self, OpenOptions};
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const MAX_MANIFEST_BYTES: u64 = 256 * 1024;
const MAX_KATA_FILE_BYTES: u64 = 256 * 1024;
const MAX_CAPTURE_BYTES: usize = 256 * 1024;
const CMD_TIMEOUT: Duration = Duration::from_secs(60);

const VALID_VERIFIERS: &[&str] = &["sn_check", "rustc_test"];
const VALID_TRACKS: &[&str] = &["intern", "developer", "architect", "manager"];

/// One parsed kata entry from `learn/katas.yaml`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KataSpec {
    pub id: String,
    pub track: String,
    pub difficulty: String,
    pub verifier: String,
    pub entry_file: String,
    pub expected_fail_signature: String,
    pub title: String,
    pub summary: String,
    pub hint: String,
}

/// Parsed `learn/katas.yaml` manifest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KataManifest {
    pub schema: u32,
    pub repo: String,
    pub katas: Vec<KataSpec>,
}

/// Local learner progress state derived from `.srx/learn-scratch/`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KataStatus {
    NotStarted,
    InProgress,
    Passed,
}

impl KataStatus {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NotStarted => "not_started",
            Self::InProgress => "in_progress",
            Self::Passed => "passed",
        }
    }
}

/// Structured result of checking one kata directory or starter/solution pair.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckOutcome {
    pub id: String,
    pub passed: bool,
    pub exit_code: i32,
    pub signature_matched: bool,
    pub output_excerpt: String,
}

#[cfg(unix)]
pub const fn unix_o_nofollow() -> i32 {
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
pub const fn unix_o_nonblock() -> i32 {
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

const fn is_invisible_or_bidi(c: char) -> bool {
    matches!(
        c,
        '\u{00AD}'
            | '\u{034F}'
            | '\u{061C}'
            | '\u{180E}'
            | '\u{200B}'..='\u{200F}'
            | '\u{2028}'..='\u{202E}'
            | '\u{2060}'..='\u{206F}'
            | '\u{3164}'
            | '\u{FEFF}'
            | '\u{E0000}'..='\u{E007F}'
    )
}

fn has_forbidden_char(s: &str) -> bool {
    s.chars().any(|c| c.is_control() || is_invisible_or_bidi(c))
}

fn json_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 || c == '\u{007F}' || ('\u{0080}'..='\u{009F}').contains(&c) => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c if is_invisible_or_bidi(c) => {
                let mut buf = [0u16; 2];
                for unit in c.encode_utf16(&mut buf) {
                    let _ = write!(out, "\\u{unit:04x}");
                }
            }
            c => out.push(c),
        }
    }
    out
}

fn is_safe_slug(slug: &str) -> bool {
    !slug.is_empty()
        && slug.len() <= 64
        && !slug.contains("..")
        && slug
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn is_safe_rel_entry(entry: &str) -> bool {
    if entry.is_empty() || entry.contains('\\') || entry.contains(':') || entry.starts_with('/') {
        return false;
    }
    let path = Path::new(entry);
    let mut has_normal = false;
    for comp in path.components() {
        match comp {
            Component::Normal(part) => {
                if part.to_str().is_none_or(|s| s.is_empty()) {
                    return false;
                }
                has_normal = true;
            }
            _ => return false,
        }
    }
    has_normal
}

fn read_regular_bytes_capped(path: &Path, max_bytes: u64) -> Result<Vec<u8>, String> {
    let meta = fs::symlink_metadata(path)
        .map_err(|e| format!("Failed inspecting '{}': {e}", path.display()))?;
    if meta.file_type().is_symlink() || !meta.file_type().is_file() {
        return Err(format!("Path '{}' must be a regular file.", path.display()));
    }
    if meta.len() > max_bytes {
        return Err(format!(
            "File '{}' exceeds size cap ({max_bytes} bytes).",
            path.display()
        ));
    }
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(unix_o_nofollow() | unix_o_nonblock());
    }
    let mut file = opts
        .open(path)
        .map_err(|e| format!("Failed opening '{}': {e}", path.display()))?;
    let opened_meta = file
        .metadata()
        .map_err(|e| format!("Failed reading metadata for '{}': {e}", path.display()))?;
    if !opened_meta.file_type().is_file() || opened_meta.len() > max_bytes {
        return Err(format!(
            "File '{}' failed regular-file or size check.",
            path.display()
        ));
    }
    let mut buf = Vec::with_capacity(opened_meta.len() as usize);
    let mut limited = (&mut file).take(max_bytes.saturating_add(1));
    limited
        .read_to_end(&mut buf)
        .map_err(|e| format!("Failed reading '{}': {e}", path.display()))?;
    if buf.len() as u64 > max_bytes {
        return Err(format!(
            "File '{}' exceeded size cap during read.",
            path.display()
        ));
    }
    Ok(buf)
}

fn read_regular_utf8_capped(path: &Path, max_bytes: u64) -> Result<String, String> {
    let bytes = read_regular_bytes_capped(path, max_bytes)?;
    String::from_utf8(bytes).map_err(|e| format!("Invalid UTF-8 in '{}': {e}", path.display()))
}

fn ensure_non_symlink_dir(path: &Path) -> Result<(), String> {
    if let Ok(meta) = fs::symlink_metadata(path) {
        if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
            return Err(format!(
                "Path '{}' must be a regular directory (symlinks rejected).",
                path.display()
            ));
        }
        return Ok(());
    }
    fs::create_dir_all(path)
        .map_err(|e| format!("Failed creating directory '{}': {e}", path.display()))
}

/// Parse flat pipe-delimited `learn/katas.yaml`.
pub fn parse_katas_yaml(raw: &str) -> Result<KataManifest, String> {
    let mut schema: Option<u32> = None;
    let mut repo: Option<String> = None;
    let mut katas: Vec<KataSpec> = Vec::new();
    let mut hints: BTreeMap<String, String> = BTreeMap::new();

    for (idx, raw_line) in raw.lines().enumerate() {
        let lineno = idx + 1;
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if has_forbidden_char(line) {
            return Err(format!(
                "learn/katas.yaml:{lineno}: forbidden control or BiDi character."
            ));
        }
        if let Some(val) = line.strip_prefix("schema:") {
            let parsed = val
                .trim()
                .parse::<u32>()
                .map_err(|_| format!("learn/katas.yaml:{lineno}: invalid schema integer."))?;
            if parsed != 1 {
                return Err(format!(
                    "learn/katas.yaml:{lineno}: unsupported schema '{parsed}' (expected 1)."
                ));
            }
            schema = Some(parsed);
        } else if let Some(val) = line.strip_prefix("repo:") {
            let name = val.trim().trim_matches('"');
            if !is_safe_slug(name) {
                return Err(format!(
                    "learn/katas.yaml:{lineno}: invalid repo slug '{name}'."
                ));
            }
            repo = Some(name.to_owned());
        } else if let Some(val) = line.strip_prefix("kata:") {
            let parts: Vec<&str> = val.trim().split('|').collect();
            if parts.len() != 8 {
                return Err(format!(
                    "learn/katas.yaml:{lineno}: kata row must have 8 pipe-delimited fields."
                ));
            }
            let id = parts[0].trim();
            let track = parts[1].trim();
            let difficulty = parts[2].trim();
            let verifier = parts[3].trim();
            let entry_file = parts[4].trim();
            let expected_fail_signature = parts[5].trim();
            let title = parts[6].trim();
            let summary = parts[7].trim();

            if !is_safe_slug(id) {
                return Err(format!(
                    "learn/katas.yaml:{lineno}: invalid kata id '{id}'."
                ));
            }
            if !VALID_TRACKS.contains(&track) {
                return Err(format!(
                    "learn/katas.yaml:{lineno}: invalid track '{track}' for '{id}'."
                ));
            }
            if difficulty.is_empty() {
                return Err(format!(
                    "learn/katas.yaml:{lineno}: empty difficulty for '{id}'."
                ));
            }
            if !VALID_VERIFIERS.contains(&verifier) {
                return Err(format!(
                    "learn/katas.yaml:{lineno}: invalid verifier '{verifier}' for '{id}'."
                ));
            }
            if !is_safe_rel_entry(entry_file) {
                return Err(format!(
                    "learn/katas.yaml:{lineno}: unsafe entry_file '{entry_file}' for '{id}'."
                ));
            }
            if expected_fail_signature.is_empty() || title.is_empty() || summary.is_empty() {
                return Err(format!(
                    "learn/katas.yaml:{lineno}: empty signature, title, or summary for '{id}'."
                ));
            }
            if let Some(prev) = katas.last() {
                if prev.id.as_str() == id {
                    return Err(format!(
                        "learn/katas.yaml:{lineno}: duplicate kata id '{id}'."
                    ));
                }
                if prev.id.as_str() > id {
                    return Err(format!(
                        "learn/katas.yaml:{lineno}: kata id '{id}' is out of sorted order after '{}'.",
                        prev.id
                    ));
                }
            }
            katas.push(KataSpec {
                id: id.to_owned(),
                track: track.to_owned(),
                difficulty: difficulty.to_owned(),
                verifier: verifier.to_owned(),
                entry_file: entry_file.to_owned(),
                expected_fail_signature: expected_fail_signature.to_owned(),
                title: title.to_owned(),
                summary: summary.to_owned(),
                hint: String::new(),
            });
        } else if let Some(val) = line.strip_prefix("hint:") {
            let Some((id_raw, hint_raw)) = val.trim().split_once('|') else {
                return Err(format!(
                    "learn/katas.yaml:{lineno}: hint row must have 2 pipe-delimited fields."
                ));
            };
            let id = id_raw.trim();
            let hint = hint_raw.trim();
            if !is_safe_slug(id) || hint.is_empty() {
                return Err(format!(
                    "learn/katas.yaml:{lineno}: invalid hint id or empty hint."
                ));
            }
            if hints.insert(id.to_owned(), hint.to_owned()).is_some() {
                return Err(format!(
                    "learn/katas.yaml:{lineno}: duplicate hint for '{id}'."
                ));
            }
        } else {
            return Err(format!("learn/katas.yaml:{lineno}: unrecognized key."));
        }
    }

    let schema = schema.ok_or_else(|| "learn/katas.yaml: missing 'schema: 1'.".to_owned())?;
    let repo = repo.ok_or_else(|| "learn/katas.yaml: missing 'repo:'.".to_owned())?;
    if katas.is_empty() {
        return Err("learn/katas.yaml: must define at least one kata.".to_owned());
    }
    for kata in &mut katas {
        if let Some(h) = hints.remove(&kata.id) {
            kata.hint = h;
        }
    }
    if let Some(orphan) = hints.keys().next() {
        return Err(format!(
            "learn/katas.yaml: hint references unknown kata '{orphan}'."
        ));
    }

    Ok(KataManifest {
        schema,
        repo,
        katas,
    })
}

/// Load and validate `learn/katas.yaml` from `repo_root`.
pub fn load_katas_manifest(repo_root: &Path) -> Result<KataManifest, String> {
    let path = repo_root.join("learn/katas.yaml");
    let raw = read_regular_utf8_capped(&path, MAX_MANIFEST_BYTES)?;
    parse_katas_yaml(&raw)
}

fn copy_regular_dir(src: &Path, dst: &Path) -> Result<(), String> {
    let src_meta = fs::symlink_metadata(src)
        .map_err(|e| format!("Failed inspecting '{}': {e}", src.display()))?;
    if src_meta.file_type().is_symlink() || !src_meta.file_type().is_dir() {
        return Err(format!(
            "Kata source '{}' must be a regular directory.",
            src.display()
        ));
    }
    ensure_non_symlink_dir(dst)?;
    let mut entries: Vec<_> = fs::read_dir(src)
        .map_err(|e| format!("Failed reading '{}': {e}", src.display()))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("Failed iterating '{}': {e}", src.display()))?;
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let name = entry.file_name();
        let src_path = entry.path();
        let dst_path = dst.join(&name);
        let ft = entry
            .file_type()
            .map_err(|e| format!("Failed inspecting '{}': {e}", src_path.display()))?;
        if ft.is_symlink() {
            return Err(format!(
                "Symlink rejected in kata directory: '{}'.",
                src_path.display()
            ));
        }
        if ft.is_dir() {
            copy_regular_dir(&src_path, &dst_path)?;
        } else if ft.is_file() {
            let bytes = read_regular_bytes_capped(&src_path, MAX_KATA_FILE_BYTES)?;
            fs::write(&dst_path, &bytes)
                .map_err(|e| format!("Failed writing '{}': {e}", dst_path.display()))?;
        } else {
            return Err(format!(
                "Unsupported special file in kata directory: '{}'.",
                src_path.display()
            ));
        }
    }
    Ok(())
}

fn scratch_dir_for(repo_root: &Path, id: &str) -> Result<PathBuf, String> {
    if !is_safe_slug(id) {
        return Err(format!("Invalid kata id '{id}'."));
    }
    let srx_dir = repo_root.join(".srx");
    ensure_non_symlink_dir(&srx_dir)?;
    let scratch_root = srx_dir.join("learn-scratch");
    ensure_non_symlink_dir(&scratch_root)?;
    let target = scratch_root.join(id);
    let canon_root = repo_root
        .canonicalize()
        .map_err(|e| format!("Failed canonicalizing repo root: {e}"))?;
    let canon_scratch = scratch_root
        .canonicalize()
        .map_err(|e| format!("Failed canonicalizing scratch root: {e}"))?;
    if !canon_scratch.starts_with(&canon_root) {
        return Err("Scratch directory escapes repository root.".to_owned());
    }
    if let Ok(meta) = fs::symlink_metadata(&target)
        && (meta.file_type().is_symlink() || !meta.file_type().is_dir())
    {
        return Err(format!(
            "Scratch path '{}' must be a regular directory.",
            target.display()
        ));
    }
    Ok(target)
}

fn kata_status(repo_root: &Path, id: &str) -> KataStatus {
    let target = repo_root.join(".srx/learn-scratch").join(id);
    if !target.is_dir() {
        return KataStatus::NotStarted;
    }
    if target.join(".passed").is_file() {
        return KataStatus::Passed;
    }
    KataStatus::InProgress
}

fn drain_capped(mut reader: impl Read) -> Vec<u8> {
    let mut out = Vec::new();
    let mut chunk = [0u8; 4096];
    while let Ok(n) = reader.read(&mut chunk) {
        if n == 0 {
            break;
        }
        if out.len() < MAX_CAPTURE_BYTES {
            let room = MAX_CAPTURE_BYTES - out.len();
            out.extend_from_slice(&chunk[..n.min(room)]);
        }
    }
    out
}

fn apply_minimal_env(cmd: &mut Command) {
    cmd.env_clear();
    for key in [
        "PATH",
        "HOME",
        "CARGO_HOME",
        "RUSTUP_HOME",
        "TMPDIR",
        "TERM",
    ] {
        if let Some(val) = std::env::var_os(key) {
            cmd.env(key, val);
        }
    }
}

fn run_command_bounded(mut cmd: Command, timeout: Duration) -> Result<(i32, String), String> {
    apply_minimal_env(&mut cmd);
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child: Child = cmd
        .spawn()
        .map_err(|e| format!("Failed spawning verifier command: {e}"))?;
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let h_out = stdout.map(|r| thread::spawn(move || drain_capped(r)));
    let h_err = stderr.map(|r| thread::spawn(move || drain_capped(r)));

    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) => {
                if start.elapsed() >= timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(format!("Verifier timed out after {}s.", timeout.as_secs()));
                }
                thread::sleep(Duration::from_millis(20));
            }
            Err(e) => return Err(format!("Failed waiting on verifier: {e}")),
        }
    };

    let out_bytes = h_out.and_then(|h| h.join().ok()).unwrap_or_default();
    let err_bytes = h_err.and_then(|h| h.join().ok()).unwrap_or_default();
    let mut combined = String::from_utf8_lossy(&out_bytes).into_owned();
    let err_str = String::from_utf8_lossy(&err_bytes);
    if !err_str.is_empty() {
        if !combined.is_empty() && !combined.ends_with('\n') {
            combined.push('\n');
        }
        combined.push_str(&err_str);
    }
    Ok((status.code().unwrap_or(1), combined))
}

fn excerpt(raw: &str) -> String {
    const MAX_CHARS: usize = 600;
    let trimmed = raw.trim();
    if trimmed.chars().count() <= MAX_CHARS {
        return trimmed.to_owned();
    }
    let mut out: String = trimmed.chars().take(MAX_CHARS).collect();
    out.push_str("...");
    out
}

fn find_or_build_srx_sn(repo_root: &Path) -> Result<PathBuf, String> {
    let ext = std::env::consts::EXE_EXTENSION;
    let bin_name = if ext.is_empty() {
        "srx-sn".to_owned()
    } else {
        format!("srx-sn.{ext}")
    };
    let bin_path = repo_root.join("target/debug").join(&bin_name);
    if bin_path.is_file() {
        return Ok(bin_path);
    }
    let mut offline = Command::new("cargo");
    offline
        .current_dir(repo_root)
        .args(["build", "-p", "srx-sn", "--offline"]);
    if let Ok((0, _)) = run_command_bounded(offline, Duration::from_secs(120))
        && bin_path.is_file()
    {
        return Ok(bin_path);
    }
    let mut online = Command::new("cargo");
    online
        .current_dir(repo_root)
        .args(["build", "-p", "srx-sn"]);
    let (code, out) = run_command_bounded(online, Duration::from_secs(120))?;
    if code != 0 || !bin_path.is_file() {
        return Err(format!(
            "Failed building srx-sn (exit {code}): {}",
            excerpt(&out)
        ));
    }
    Ok(bin_path)
}

fn verify_dir(
    repo_root: &Path,
    kata: &KataSpec,
    target_dir: &Path,
) -> Result<CheckOutcome, String> {
    let entry_path = target_dir.join(&kata.entry_file);
    let meta = fs::symlink_metadata(&entry_path)
        .map_err(|e| format!("Failed inspecting '{}': {e}", entry_path.display()))?;
    if meta.file_type().is_symlink() || !meta.file_type().is_file() {
        return Err(format!(
            "Kata entry file '{}' must be a regular file.",
            entry_path.display()
        ));
    }
    let (code, out) = match kata.verifier.as_str() {
        "sn_check" => {
            let bin = find_or_build_srx_sn(repo_root)?;
            let mut cmd = Command::new(bin);
            cmd.arg("check").arg(&entry_path);
            run_command_bounded(cmd, CMD_TIMEOUT)?
        }
        "rustc_test" => {
            let ext = std::env::consts::EXE_EXTENSION;
            let bin_name = if ext.is_empty() {
                "kata_test".to_owned()
            } else {
                format!("kata_test.{ext}")
            };
            let bin_out = target_dir.join(bin_name);
            let mut compile = Command::new("rustc");
            compile
                .arg("--edition")
                .arg("2024")
                .arg("--test")
                .arg(&entry_path)
                .arg("-o")
                .arg(&bin_out);
            let (c_code, c_out) = run_command_bounded(compile, CMD_TIMEOUT)?;
            if c_code != 0 {
                (c_code, c_out)
            } else {
                let mut run = Command::new(&bin_out);
                run.current_dir(target_dir);
                let res = run_command_bounded(run, CMD_TIMEOUT);
                let _ = fs::remove_file(&bin_out);
                res?
            }
        }
        other => return Err(format!("Unsupported verifier '{other}'.")),
    };
    let sig_matched = out.contains(&kata.expected_fail_signature);
    Ok(CheckOutcome {
        id: kata.id.clone(),
        passed: code == 0,
        exit_code: code,
        signature_matched: sig_matched,
        output_excerpt: excerpt(&out),
    })
}

fn temp_verify_dir(label: &str) -> Result<PathBuf, String> {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let pid = std::process::id();
    let dir = std::env::temp_dir().join(format!("srx-learn-{label}-{pid}-{nanos}"));
    fs::create_dir_all(&dir)
        .map_err(|e| format!("Failed creating temp dir '{}': {e}", dir.display()))?;
    Ok(dir)
}

fn print_help() {
    println!("Usage: cargo xtask learn <subcommand>");
    println!("  list [--json]          List katas and local scratch status");
    println!("  next                   Show the next incomplete kata");
    println!("  start <id>             Copy starter files into .srx/learn-scratch/<id>/");
    println!("  check <id> [--json]    Check your edits in .srx/learn-scratch/<id>/");
    println!(
        "  check --all [--json]   Verify every starter fails with signature and solution passes"
    );
    println!("  reset <id>             Restore starter files in .srx/learn-scratch/<id>/");
    println!();
    println!("Note: .srx/learn-scratch/ is a gitignored local scratch workspace that keeps");
    println!("git status clean. It is NOT an OS security sandbox.");
}

fn find_kata<'a>(manifest: &'a KataManifest, id: &str) -> Result<&'a KataSpec, String> {
    manifest
        .katas
        .iter()
        .find(|k| k.id == id)
        .ok_or_else(|| format!("Unknown kata id '{id}'. Run `cargo xtask learn list`."))
}

fn run_check_all(repo_root: &Path, manifest: &KataManifest, json: bool) -> Result<i32, String> {
    let tmp_root = temp_verify_dir("all")?;
    let mut all_ok = true;
    let mut results = Vec::new();
    for kata in &manifest.katas {
        let starter_src = repo_root.join("learn/katas").join(&kata.id).join("starter");
        let solution_src = repo_root
            .join("learn/katas")
            .join(&kata.id)
            .join("solution");
        let starter_dst = tmp_root.join(&kata.id).join("starter");
        let solution_dst = tmp_root.join(&kata.id).join("solution");
        copy_regular_dir(&starter_src, &starter_dst)?;
        copy_regular_dir(&solution_src, &solution_dst)?;

        let s_res = verify_dir(repo_root, kata, &starter_dst)?;
        let sol_res = verify_dir(repo_root, kata, &solution_dst)?;
        let ok = !s_res.passed && s_res.signature_matched && sol_res.passed;
        if !ok {
            all_ok = false;
        }
        results.push((kata, s_res, sol_res, ok));
    }
    let _ = fs::remove_dir_all(&tmp_root);

    if json {
        print!(
            "{{\"repo\":\"{}\",\"passed\":{all_ok},\"katas\":[",
            json_escape(&manifest.repo)
        );
        for (idx, (kata, s_res, sol_res, ok)) in results.iter().enumerate() {
            if idx > 0 {
                print!(",");
            }
            print!(
                "{{\"id\":\"{}\",\"ok\":{ok},\"starter_failed\":{},\"signature_matched\":{},\"solution_passed\":{},\"expected_fail_signature\":\"{}\"}}",
                json_escape(&kata.id),
                !s_res.passed,
                s_res.signature_matched,
                sol_res.passed,
                json_escape(&kata.expected_fail_signature),
            );
        }
        println!("]}}");
    } else {
        for (kata, s_res, sol_res, ok) in &results {
            let tag = if *ok { "OK" } else { "FAIL" };
            println!(
                "{tag}: {} starter_failed={} sig_matched={} solution_passed={} ({})",
                kata.id,
                !s_res.passed,
                s_res.signature_matched,
                sol_res.passed,
                kata.expected_fail_signature
            );
            if !*ok {
                if s_res.passed || !s_res.signature_matched {
                    println!("  starter output: {}", s_res.output_excerpt);
                }
                if !sol_res.passed {
                    println!("  solution output: {}", sol_res.output_excerpt);
                }
            }
        }
    }
    Ok(if all_ok { 0 } else { 1 })
}

/// CLI entrypoint for `cargo xtask learn`.
pub fn run_learn_cli(repo_root: &Path, args: &[String]) -> Result<i32, String> {
    let Some(first) = args.first().map(String::as_str) else {
        print_help();
        return Ok(0);
    };
    if first == "--help" || first == "-h" || first == "help" {
        print_help();
        return Ok(0);
    }
    let manifest = load_katas_manifest(repo_root)?;
    match first {
        "list" => {
            let json = args.get(1).is_some_and(|a| a == "--json");
            if args.len() > if json { 2 } else { 1 } {
                return Err("Unexpected arguments for `learn list`.".to_owned());
            }
            if json {
                print!("{{\"repo\":\"{}\",\"katas\":[", json_escape(&manifest.repo));
                for (i, k) in manifest.katas.iter().enumerate() {
                    if i > 0 {
                        print!(",");
                    }
                    let status = kata_status(repo_root, &k.id);
                    print!(
                        "{{\"id\":\"{}\",\"track\":\"{}\",\"difficulty\":\"{}\",\"verifier\":\"{}\",\"status\":\"{}\",\"title\":\"{}\",\"expected_fail_signature\":\"{}\"}}",
                        json_escape(&k.id),
                        json_escape(&k.track),
                        json_escape(&k.difficulty),
                        json_escape(&k.verifier),
                        status.as_str(),
                        json_escape(&k.title),
                        json_escape(&k.expected_fail_signature),
                    );
                }
                println!("]}}");
            } else {
                for k in &manifest.katas {
                    let status = kata_status(repo_root, &k.id);
                    println!(
                        "{:<18} {:<11} {:<12} [{}] {}",
                        k.id,
                        k.track,
                        k.difficulty,
                        status.as_str(),
                        k.title
                    );
                }
            }
            Ok(0)
        }
        "next" => {
            if args.len() > 1 {
                return Err("Unexpected arguments for `learn next`.".to_owned());
            }
            if let Some(k) = manifest
                .katas
                .iter()
                .find(|k| kata_status(repo_root, &k.id) != KataStatus::Passed)
            {
                println!("Next kata: {} — {}", k.id, k.title);
                println!("  Track: {} ({})", k.track, k.difficulty);
                println!("  Goal: {}", k.summary);
                println!("  Start: cargo xtask learn start {}", k.id);
                println!("  Check: cargo xtask learn check {}", k.id);
            } else {
                println!("All {} katas passed.", manifest.katas.len());
            }
            Ok(0)
        }
        "start" | "reset" => {
            let Some(id) = args.get(1) else {
                return Err(format!("Missing kata id for `learn {first}`."));
            };
            if args.len() > 2 {
                return Err(format!("Unexpected arguments for `learn {first}`."));
            }
            let kata = find_kata(&manifest, id)?;
            let src = repo_root.join("learn/katas").join(&kata.id).join("starter");
            let dst = scratch_dir_for(repo_root, &kata.id)?;
            if dst.exists() {
                fs::remove_dir_all(&dst)
                    .map_err(|e| format!("Failed clearing '{}': {e}", dst.display()))?;
            }
            copy_regular_dir(&src, &dst)?;
            println!(
                "Prepared kata '{}' in .srx/learn-scratch/{}/ (gitignored scratch workspace, not an OS sandbox).",
                kata.id, kata.id
            );
            println!("Edit: .srx/learn-scratch/{}/{}", kata.id, kata.entry_file);
            println!("Check: cargo xtask learn check {}", kata.id);
            Ok(0)
        }
        "check" => {
            let rest = &args[1..];
            let json = rest.iter().any(|a| a == "--json");
            let all = rest.iter().any(|a| a == "--all");
            if all {
                return run_check_all(repo_root, &manifest, json);
            }
            let Some(id) = rest.iter().find(|a| !a.starts_with('-')) else {
                return Err("Usage: cargo xtask learn check <id|--all> [--json]".to_owned());
            };
            let kata = find_kata(&manifest, id)?;
            let target = scratch_dir_for(repo_root, &kata.id)?;
            if !target.is_dir() {
                return Err(format!(
                    "Kata '{}' not started. Run `cargo xtask learn start {}` first.",
                    kata.id, kata.id
                ));
            }
            let outcome = verify_dir(repo_root, kata, &target)?;
            let marker = target.join(".passed");
            if outcome.passed {
                let _ = fs::write(&marker, "ok\n");
            } else {
                let _ = fs::remove_file(&marker);
            }
            if json {
                println!(
                    "{{\"id\":\"{}\",\"passed\":{},\"exit_code\":{},\"signature_matched\":{},\"output\":\"{}\"}}",
                    json_escape(&outcome.id),
                    outcome.passed,
                    outcome.exit_code,
                    outcome.signature_matched,
                    json_escape(&outcome.output_excerpt),
                );
            } else if outcome.passed {
                println!("PASS: {} ({})", kata.id, kata.title);
            } else {
                println!("FAIL: {} (exit {})", kata.id, outcome.exit_code);
                if !outcome.output_excerpt.is_empty() {
                    println!("{}", outcome.output_excerpt);
                }
                if !kata.hint.is_empty() {
                    println!("Hint: {}", kata.hint);
                }
            }
            Ok(if outcome.passed { 0 } else { 1 })
        }
        other => Err(format!(
            "Unknown learn subcommand '{other}'. Run `cargo xtask learn --help`."
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "\
schema: 1
repo: demo
kata: 01-alpha|intern|beginner|rustc_test|main.rs|assertion `left == right` failed|Alpha Title|Fix alpha check.
hint: 01-alpha|Return 2 from answer.
kata: 02-beta|developer|beginner|sn_check|main.sn|EFF_LEAK|Beta Title|Add Io effect.
";

    #[test]
    fn parses_valid_katas_manifest() -> Result<(), String> {
        let m = parse_katas_yaml(SAMPLE)?;
        assert_eq!(m.schema, 1);
        assert_eq!(m.repo, "demo");
        assert_eq!(m.katas.len(), 2);
        assert_eq!(m.katas[0].hint, "Return 2 from answer.");
        assert_eq!(m.katas[1].hint, "");
        Ok(())
    }

    #[test]
    fn rejects_unsorted_duplicate_bidi_and_traversal() {
        let unsorted = "schema: 1\nrepo: demo\nkata: 02-b|intern|beginner|sn_check|main.sn|E|B|S\nkata: 01-a|intern|beginner|sn_check|main.sn|E|A|S\n";
        assert!(parse_katas_yaml(unsorted).is_err());

        let dup = "schema: 1\nrepo: demo\nkata: 01-a|intern|beginner|sn_check|main.sn|E|A|S\nkata: 01-a|intern|beginner|sn_check|main.sn|E|A|S\n";
        assert!(parse_katas_yaml(dup).is_err());

        let bidi =
            "schema: 1\nrepo: demo\nkata: 01-a|intern|beginner|sn_check|main.sn|E|A\u{202E}|S\n";
        assert!(parse_katas_yaml(bidi).is_err());

        let esc = "schema: 1\nrepo: demo\nkata: 01-a|intern|beginner|rustc_test|../evil.rs|E|A|S\n";
        assert!(parse_katas_yaml(esc).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symlink_in_starter_copy() -> Result<(), String> {
        use std::os::unix::fs::symlink;
        let root = temp_verify_dir("sym")?;
        let src = root.join("src");
        let dst = root.join("dst");
        fs::create_dir_all(&src).map_err(|e| e.to_string())?;
        let real = root.join("real.rs");
        fs::write(&real, "fn main() {}\n").map_err(|e| e.to_string())?;
        symlink(&real, src.join("main.rs")).map_err(|e| e.to_string())?;
        let res = copy_regular_dir(&src, &dst);
        let _ = fs::remove_dir_all(&root);
        assert!(res.is_err());
        Ok(())
    }

    #[test]
    fn check_all_passes_for_rustc_test_starter_fail_and_solution_pass() -> Result<(), String> {
        let root = temp_verify_dir("rustc-all")?;
        let starter = root.join("learn/katas/01-add/starter");
        let solution = root.join("learn/katas/01-add/solution");
        fs::create_dir_all(&starter).map_err(|e| e.to_string())?;
        fs::create_dir_all(&solution).map_err(|e| e.to_string())?;
        fs::write(
            root.join("learn/katas.yaml"),
            "schema: 1\nrepo: demo\nkata: 01-add|intern|beginner|rustc_test|main.rs|assertion `left == right` failed|Add|Return 4.\n",
        )
        .map_err(|e| e.to_string())?;
        fs::write(
            starter.join("main.rs"),
            "fn add(a: i32, b: i32) -> i32 { a - b }\n#[test] fn checks_sum() { assert_eq!(add(2, 2), 4); }\n",
        )
        .map_err(|e| e.to_string())?;
        fs::write(
            solution.join("main.rs"),
            "fn add(a: i32, b: i32) -> i32 { a + b }\n#[test] fn checks_sum() { assert_eq!(add(2, 2), 4); }\n",
        )
        .map_err(|e| e.to_string())?;

        let args = vec!["check".to_owned(), "--all".to_owned(), "--json".to_owned()];
        let code = run_learn_cli(&root, &args)?;
        let _ = fs::remove_dir_all(&root);
        assert_eq!(code, 0);
        Ok(())
    }
}
