//! Shared zero-dependency front-door and agent-runtime projection core.
//!
//! Mirrored byte-identically between `pn-xtask` (`Tantrh/prangri`) and
//! `sn-xtask` (`Tantrh/shulni`). Keep SHA-256 parity locked across both
//! repositories.

use std::collections::BTreeSet;
use std::fs::{self, OpenOptions};
use std::io::Read;
use std::path::{Path, PathBuf};

/// Maximum allowed byte size for one canonical front-door source file.
pub const MAX_DOOR_BYTES: usize = 3_500;

/// Marker embedded in generated command and skill files.
pub const GENERATED_DOOR_MARKER: &str = "<!-- srx:door:generated -->";

const MAX_RULE_BYTES: u64 = 256 * 1024;
const MAX_SKILL_BYTES: u64 = 256 * 1024;

const BANNED_CONTRACTIONS: &[&str] = &[
    "don't", "doesn't", "can't", "won't", "isn't", "aren't", "it's", "you're", "we're",
];

const BANNED_FILLERS: &[&str] = &["utilize", "leverage", "ensure"];

/// Repository-specific names for rule projection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RepoConfig {
    /// Stem of `.agents/rules/<rule_stem>.md`, `.claude/rules/<rule_stem>.md`,
    /// and `.cursor/rules/<rule_stem>.mdc`.
    pub rule_stem: &'static str,
    /// Front-matter description written to `.cursor/rules/<rule_stem>.mdc`.
    pub cursor_desc: &'static str,
}

/// Parsed canonical front-door command from `.agents/doors/<slug>.md`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Door {
    pub slug: String,
    pub description: String,
    pub manual: bool,
    pub body: String,
}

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

fn read_regular_utf8_capped(path: &Path, max_bytes: u64) -> Result<String, String> {
    let meta = fs::symlink_metadata(path)
        .map_err(|e| format!("Failed inspecting '{}': {e}", path.display()))?;
    if meta.file_type().is_symlink() || !meta.file_type().is_file() {
        return Err(format!(
            "Path '{}' must be a regular non-symlink file.",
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
    let file = opts
        .open(path)
        .map_err(|e| format!("Failed opening '{}': {e}", path.display()))?;
    let fmeta = file
        .metadata()
        .map_err(|e| format!("Failed reading metadata '{}': {e}", path.display()))?;
    if !fmeta.file_type().is_file() {
        return Err(format!("Path '{}' is not a regular file.", path.display()));
    }
    if fmeta.len() > max_bytes {
        return Err(format!(
            "File '{}' exceeds {max_bytes} byte limit.",
            path.display()
        ));
    }
    let mut buf = Vec::new();
    file.take(max_bytes.saturating_add(1))
        .read_to_end(&mut buf)
        .map_err(|e| format!("Failed reading '{}': {e}", path.display()))?;
    if buf.len() as u64 > max_bytes {
        return Err(format!(
            "File '{}' exceeds {max_bytes} byte limit.",
            path.display()
        ));
    }
    String::from_utf8(buf).map_err(|e| format!("File '{}' is not valid UTF-8: {e}", path.display()))
}

fn write_regular_file(path: &Path, content: &str) -> Result<(), String> {
    if let Ok(meta) = fs::symlink_metadata(path)
        && (meta.file_type().is_symlink() || !meta.file_type().is_file())
    {
        return Err(format!(
            "Refusing to overwrite non-regular path '{}'.",
            path.display()
        ));
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Failed creating '{}': {e}", parent.display()))?;
    }
    fs::write(path, content.as_bytes())
        .map_err(|e| format!("Failed writing '{}': {e}", path.display()))
}

fn normalize_newlines(raw: &str) -> String {
    raw.replace("\r\n", "\n")
}

fn unquote_yaml_scalar(value: &str) -> String {
    let trimmed = value.trim();
    if trimmed.len() >= 2 && trimmed.starts_with('"') && trimmed.ends_with('"') {
        let inner = &trimmed[1..trimmed.len() - 1];
        let mut out = String::with_capacity(inner.len());
        let mut chars = inner.chars();
        while let Some(ch) = chars.next() {
            if ch == '\\'
                && let Some(next) = chars.next()
            {
                match next {
                    '"' => out.push('"'),
                    '\\' => out.push('\\'),
                    'n' => out.push('\n'),
                    other => {
                        out.push('\\');
                        out.push(other);
                    }
                }
            } else {
                out.push(ch);
            }
        }
        out
    } else if trimmed.len() >= 2 && trimmed.starts_with('\'') && trimmed.ends_with('\'') {
        trimmed[1..trimmed.len() - 1].replace("''", "'")
    } else {
        trimmed.to_owned()
    }
}

fn escape_double_quoted(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', " ")
}

fn escape_toml_multiline_body(body: &str) -> String {
    body.replace('\\', "\\\\").replace("\"\"\"", "\\\"\"\"")
}

fn is_valid_slug(slug: &str) -> bool {
    !slug.is_empty()
        && slug
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}

/// Strip fenced code blocks and inline code spans so prose checks inspect text only.
fn strip_code_regions(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_fence = false;
    let mut fence_len = 0usize;

    for line in text.lines() {
        let trimmed = line.trim_start();
        let leading_ticks = trimmed.bytes().take_while(|&b| b == b'`').count();
        if leading_ticks >= 3 {
            if !in_fence {
                in_fence = true;
                fence_len = leading_ticks;
                out.push('\n');
                continue;
            }
            if leading_ticks >= fence_len
                && trimmed[leading_ticks..]
                    .trim_matches(|c: char| c.is_whitespace())
                    .is_empty()
            {
                in_fence = false;
                fence_len = 0;
                out.push('\n');
                continue;
            }
        }
        if in_fence {
            out.push('\n');
            continue;
        }
        let bytes = line.as_bytes();
        let mut i = 0usize;
        while i < bytes.len() {
            if bytes[i] == b'`' {
                let start = i;
                while i < bytes.len() && bytes[i] == b'`' {
                    i += 1;
                }
                let tick_count = i - start;
                let mut closed = false;
                while i < bytes.len() {
                    if bytes[i] == b'`' {
                        let c_start = i;
                        while i < bytes.len() && bytes[i] == b'`' {
                            i += 1;
                        }
                        if i - c_start == tick_count {
                            closed = true;
                            break;
                        }
                    } else {
                        i += 1;
                    }
                }
                if !closed {
                    i = start + tick_count;
                }
                out.push(' ');
            } else if let Some(ch) = line[i..].chars().next() {
                out.push(ch);
                i += ch.len_utf8();
            } else {
                break;
            }
        }
        out.push('\n');
    }
    out
}

fn is_word_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ch == '_' || ch == '\''
}

fn contains_word_ci(haystack: &str, needle: &str) -> bool {
    let lower = haystack.to_ascii_lowercase();
    let needle_lower = needle.to_ascii_lowercase();
    let mut start = 0usize;
    while let Some(rel) = lower[start..].find(&needle_lower) {
        let idx = start + rel;
        let end = idx + needle_lower.len();
        let prev_ok = lower[..idx]
            .chars()
            .next_back()
            .is_none_or(|c| !is_word_char(c));
        let next_ok = lower[end..].chars().next().is_none_or(|c| !is_word_char(c));
        if prev_ok && next_ok {
            return true;
        }
        start = idx + 1;
    }
    false
}

/// Validate that a door body avoids banned contractions and filler verbs outside code.
pub fn validate_door_prose(slug: &str, body: &str) -> Result<(), String> {
    let prose = strip_code_regions(body);
    for word in BANNED_CONTRACTIONS {
        if contains_word_ci(&prose, word) {
            return Err(format!(
                "Door '{slug}' contains banned contraction '{word}'. Expand it per ASD-STE100."
            ));
        }
    }
    for word in BANNED_FILLERS {
        if contains_word_ci(&prose, word) {
            return Err(format!(
                "Door '{slug}' contains banned filler verb '{word}'. Replace it per ASD-STE100."
            ));
        }
    }
    Ok(())
}

/// Parse one canonical front-door Markdown document and enforce size and style rules.
pub fn parse_door(slug: &str, raw: &str) -> Result<Door, String> {
    if !is_valid_slug(slug) {
        return Err(format!("Invalid door slug '{slug}'."));
    }
    if raw.len() > MAX_DOOR_BYTES {
        return Err(format!(
            "Door '{slug}' is {} bytes (max {MAX_DOOR_BYTES}).",
            raw.len()
        ));
    }
    let normalized = normalize_newlines(raw);
    let Some(rest) = normalized.strip_prefix("---\n") else {
        return Err(format!(
            "Door '{slug}' is missing leading '---' front matter."
        ));
    };
    let Some((front, body_raw)) = rest.split_once("\n---\n") else {
        return Err(format!(
            "Door '{slug}' is missing closing '---' front matter."
        ));
    };

    let mut description: Option<String> = None;
    let mut manual = false;
    for line in front.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let Some((key, val)) = trimmed.split_once(':') else {
            return Err(format!(
                "Door '{slug}' has invalid front matter line '{trimmed}'."
            ));
        };
        match key.trim() {
            "description" => {
                let parsed = unquote_yaml_scalar(val);
                if parsed.is_empty() {
                    return Err(format!("Door '{slug}' has an empty 'description'."));
                }
                description = Some(parsed);
            }
            "manual" => match val.trim() {
                "true" => manual = true,
                "false" => manual = false,
                other => {
                    return Err(format!(
                        "Door '{slug}' has invalid 'manual' value '{other}' (expected true or false)."
                    ));
                }
            },
            other => {
                return Err(format!(
                    "Door '{slug}' has unsupported front matter key '{other}'."
                ));
            }
        }
    }

    let Some(description) = description else {
        return Err(format!("Door '{slug}' is missing required 'description'."));
    };
    let body = body_raw.trim_matches('\n').to_owned();
    if body.is_empty() {
        return Err(format!("Door '{slug}' has an empty body."));
    }
    validate_door_prose(slug, &description)?;
    validate_door_prose(slug, &body)?;

    Ok(Door {
        slug: slug.to_owned(),
        description,
        manual,
        body,
    })
}

fn load_doors(repo_root: &Path) -> Result<Vec<Door>, String> {
    let doors_dir = repo_root.join(".agents/doors");
    let meta = fs::symlink_metadata(&doors_dir)
        .map_err(|e| format!("Failed inspecting '{}': {e}", doors_dir.display()))?;
    if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
        return Err(format!(
            "Directory '{}' must be a regular directory.",
            doors_dir.display()
        ));
    }
    let mut entries = Vec::new();
    for entry in fs::read_dir(&doors_dir)
        .map_err(|e| format!("Failed reading '{}': {e}", doors_dir.display()))?
    {
        entries
            .push(entry.map_err(|e| format!("Failed iterating '{}': {e}", doors_dir.display()))?);
    }
    entries.sort_by_key(|e| e.file_name());

    let mut doors = Vec::new();
    for entry in entries {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("md") {
            continue;
        }
        let Some(slug) = path.file_stem().and_then(|s| s.to_str()) else {
            return Err(format!("Invalid door filename '{}'.", path.display()));
        };
        let raw = read_regular_utf8_capped(&path, MAX_DOOR_BYTES as u64)?;
        doors.push(parse_door(slug, &raw)?);
    }
    if doors.is_empty() {
        return Err("No canonical doors found in '.agents/doors/'.".to_owned());
    }
    Ok(doors)
}

fn load_hand_authored_skills(
    repo_root: &Path,
    door_slugs: &BTreeSet<String>,
) -> Result<Vec<(String, String)>, String> {
    let skills_dir = repo_root.join(".agents/skills");
    let Ok(meta) = fs::symlink_metadata(&skills_dir) else {
        return Ok(Vec::new());
    };
    if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
        return Ok(Vec::new());
    }
    let mut entries = Vec::new();
    for entry in fs::read_dir(&skills_dir)
        .map_err(|e| format!("Failed reading '{}': {e}", skills_dir.display()))?
    {
        entries
            .push(entry.map_err(|e| format!("Failed iterating '{}': {e}", skills_dir.display()))?);
    }
    entries.sort_by_key(|e| e.file_name());

    let mut skills = Vec::new();
    for entry in entries {
        let name = entry.file_name().to_string_lossy().into_owned();
        if door_slugs.contains(&name) {
            continue;
        }
        let skill_dir = entry.path();
        let Ok(dmeta) = fs::symlink_metadata(&skill_dir) else {
            continue;
        };
        if dmeta.file_type().is_symlink() || !dmeta.file_type().is_dir() {
            continue;
        }
        let skill_file = skill_dir.join("SKILL.md");
        if fs::symlink_metadata(&skill_file).is_err() {
            continue;
        }
        let raw = read_regular_utf8_capped(&skill_file, MAX_SKILL_BYTES)?;
        if raw.contains(GENERATED_DOOR_MARKER) {
            continue;
        }
        skills.push((name, raw));
    }
    Ok(skills)
}

fn claude_settings_json() -> &'static str {
    "{\n  \"hooks\": {\n    \"PreToolUse\": [\n      {\n        \"matcher\": \"Bash|Write|Edit\",\n        \"hooks\": [{\"type\": \"command\", \"command\": \"if [ -x \\\"$HOME/.local/bin/srx-flow\\\" ]; then exec \\\"$HOME/.local/bin/srx-flow\\\" hook-guard --runtime claude; fi; CARGO_TARGET_DIR=\\\"${CARGO_TARGET_DIR:-${SRX_STATE_ROOT:-$HOME/.local/state/srx}/tools-target/shulni}\\\" exec cargo xtask hook pre-tool\"}]\n      }\n    ]\n  }\n}\n"
}

fn gemini_settings_json() -> &'static str {
    "{\n  \"hooks\": {\n    \"PreToolUse\": [\n      {\n        \"matcher\": \"run_command|write_file|edit_file\",\n        \"hooks\": [{\"type\": \"command\", \"command\": \"if [ -x \\\"$HOME/.local/bin/srx-flow\\\" ]; then exec \\\"$HOME/.local/bin/srx-flow\\\" hook-guard --runtime gemini; fi; CARGO_TARGET_DIR=\\\"${CARGO_TARGET_DIR:-${SRX_STATE_ROOT:-$HOME/.local/state/srx}/tools-target/shulni}\\\" exec cargo xtask hook pre-tool\"}]\n      }\n    ]\n  }\n}\n"
}

fn codex_hooks_json() -> &'static str {
    "{\n  \"hooks\": {\n    \"PreToolUse\": [{\"command\": \"if [ -x \\\"$HOME/.local/bin/srx-flow\\\" ]; then exec \\\"$HOME/.local/bin/srx-flow\\\" hook-guard --runtime codex; fi; CARGO_TARGET_DIR=\\\"${CARGO_TARGET_DIR:-${SRX_STATE_ROOT:-$HOME/.local/state/srx}/tools-target/shulni}\\\" exec cargo xtask hook pre-tool\"}]\n  }\n}\n"
}

fn cursor_hooks_json() -> &'static str {
    "{\n  \"version\": 1,\n  \"hooks\": {\n    \"preToolUse\": [{\"command\": \"if [ -x \\\"$HOME/.local/bin/srx-flow\\\" ]; then exec \\\"$HOME/.local/bin/srx-flow\\\" hook-guard --runtime cursor; fi; CARGO_TARGET_DIR=\\\"${CARGO_TARGET_DIR:-${SRX_STATE_ROOT:-$HOME/.local/state/srx}/tools-target/shulni}\\\" exec cargo xtask hook pre-tool\"}]\n  }\n}\n"
}

fn grok_hooks_json() -> &'static str {
    "{\n  \"hooks\": {\n    \"PreToolUse\": [\n      {\n        \"hooks\": [{\"type\": \"command\", \"command\": \"if [ -x \\\"$HOME/.local/bin/srx-flow\\\" ]; then exec \\\"$HOME/.local/bin/srx-flow\\\" hook-guard --runtime grok; fi; CARGO_TARGET_DIR=\\\"${CARGO_TARGET_DIR:-${SRX_STATE_ROOT:-$HOME/.local/state/srx}/tools-target/shulni}\\\" exec cargo xtask hook pre-tool\", \"timeout\": 30}]\n      }\n    ]\n  }\n}\n"
}

/// Build the complete deterministic projection map `(relative_path, expected_content)`.
pub fn build_projections(
    repo_root: &Path,
    cfg: RepoConfig,
) -> Result<Vec<(PathBuf, String)>, String> {
    let rule_rel = format!(".agents/rules/{}.md", cfg.rule_stem);
    let rule_raw = normalize_newlines(&read_regular_utf8_capped(
        &repo_root.join(&rule_rel),
        MAX_RULE_BYTES,
    )?);
    let rule_body = if rule_raw.ends_with('\n') {
        rule_raw.clone()
    } else {
        format!("{rule_raw}\n")
    };
    let cursor_rule = format!(
        "---\ndescription: {}\nalwaysApply: true\n---\n\n{rule_body}",
        cfg.cursor_desc
    );

    let doors = load_doors(repo_root)?;
    let door_slugs: BTreeSet<String> = doors.iter().map(|d| d.slug.clone()).collect();
    let skills = load_hand_authored_skills(repo_root, &door_slugs)?;

    let mut out = Vec::new();
    out.push((PathBuf::from("AGENTS.md"), rule_body.clone()));
    out.push((PathBuf::from("GEMINI.md"), rule_body.clone()));
    out.push((
        PathBuf::from(format!(".claude/rules/{}.md", cfg.rule_stem)),
        rule_body.clone(),
    ));
    out.push((
        PathBuf::from(format!(".cursor/rules/{}.mdc", cfg.rule_stem)),
        cursor_rule,
    ));
    out.push((
        PathBuf::from(format!(".grok/rules/{}.md", cfg.rule_stem)),
        rule_body,
    ));

    for door in &doors {
        let desc = escape_double_quoted(&door.description);
        let md_args = format!(
            "---\ndescription: \"{desc}\"\n---\n\n{}\n\n{GENERATED_DOOR_MARKER}\n",
            door.body
        );
        let cursor_body = door.body.replace("$ARGUMENTS", "<argument>");
        let md_cursor = format!(
            "---\ndescription: \"{desc}\"\n---\n\n{cursor_body}\n\n{GENERATED_DOOR_MARKER}\n"
        );
        let gemini_body = escape_toml_multiline_body(&door.body.replace("$ARGUMENTS", "{{args}}"));
        let gemini_toml =
            format!("description = \"{desc}\"\nprompt = \"\"\"\n{gemini_body}\n\"\"\"\n");
        let disable_line = if door.manual {
            "disable-model-invocation: true\n"
        } else {
            ""
        };
        let skill_md = format!(
            "---\nname: {}\ndescription: \"{desc}\"\n{disable_line}---\n\n{cursor_body}\n\n{GENERATED_DOOR_MARKER}\n",
            door.slug
        );

        out.push((
            PathBuf::from(format!(".claude/commands/{}.md", door.slug)),
            md_args.clone(),
        ));
        out.push((
            PathBuf::from(format!(".grok/commands/{}.md", door.slug)),
            md_args.clone(),
        ));
        out.push((
            PathBuf::from(format!(".cursor/commands/{}.md", door.slug)),
            md_cursor,
        ));
        out.push((
            PathBuf::from(format!(".opencode/commands/{}.md", door.slug)),
            md_args,
        ));
        out.push((
            PathBuf::from(format!(".gemini/commands/{}.toml", door.slug)),
            gemini_toml,
        ));
        out.push((
            PathBuf::from(format!(".agents/skills/{}/SKILL.md", door.slug)),
            skill_md,
        ));
    }

    for (name, content) in skills {
        out.push((
            PathBuf::from(format!(".claude/skills/{name}/SKILL.md")),
            content.clone(),
        ));
        out.push((
            PathBuf::from(format!(".grok/skills/{name}/SKILL.md")),
            content,
        ));
    }

    out.push((
        PathBuf::from(".claude/settings.json"),
        claude_settings_json().to_owned(),
    ));
    out.push((
        PathBuf::from(".gemini/settings.json"),
        gemini_settings_json().to_owned(),
    ));
    out.push((
        PathBuf::from(".codex/hooks.json"),
        codex_hooks_json().to_owned(),
    ));
    out.push((
        PathBuf::from(".cursor/hooks.json"),
        cursor_hooks_json().to_owned(),
    ));
    out.push((
        PathBuf::from(".grok/hooks/pre-tool.json"),
        grok_hooks_json().to_owned(),
    ));

    out.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(out)
}

/// Render all canonical agent rules, doors, mirrored skills, and hook configs.
pub fn render(repo_root: &Path, cfg: RepoConfig) -> Result<(), String> {
    let projections = build_projections(repo_root, cfg)?;
    let count = projections.len();
    for (rel, content) in projections {
        write_regular_file(&repo_root.join(rel), &content)?;
    }
    println!("OK: rendered {count} agent projection files.");
    Ok(())
}

/// Verify all projected agent files match canonical sources with zero drift.
pub fn check(repo_root: &Path, cfg: RepoConfig) -> Result<(), String> {
    let projections = build_projections(repo_root, cfg)?;
    let mut drift = Vec::new();
    let expected_set: BTreeSet<PathBuf> = projections.iter().map(|(p, _)| p.clone()).collect();

    for (rel, expected) in &projections {
        let abs = repo_root.join(rel);
        match read_regular_utf8_capped(&abs, MAX_RULE_BYTES.max(MAX_SKILL_BYTES)) {
            Ok(actual) if actual == *expected => {}
            Ok(_) => drift.push(format!("{} (content drift)", rel.display())),
            Err(_) => drift.push(format!("{} (missing or unreadable)", rel.display())),
        }
    }

    for dir_rel in [
        ".claude/commands",
        ".cursor/commands",
        ".grok/commands",
        ".opencode/commands",
    ] {
        let dir = repo_root.join(dir_rel);
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let rel = PathBuf::from(dir_rel).join(entry.file_name());
            if expected_set.contains(&rel) {
                continue;
            }
            if let Ok(content) = read_regular_utf8_capped(&entry.path(), MAX_DOOR_BYTES as u64)
                && content.contains(GENERATED_DOOR_MARKER)
            {
                drift.push(format!("{} (stale generated door)", rel.display()));
            }
        }
    }

    if !drift.is_empty() {
        return Err(format!(
            "Agent projection drift detected ({}): {}. Run `cargo xtask agents render`.",
            drift.len(),
            drift.join(", ")
        ));
    }
    println!(
        "OK: {} agent projection files match canonical sources.",
        projections.len()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    fn unique_temp_dir(tag: &str) -> PathBuf {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let seq = SEQ.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!(
            "agents-core-{tag}-{}-{nanos}-{seq}",
            std::process::id()
        ))
    }

    const TEST_CFG: RepoConfig = RepoConfig {
        rule_stem: "demo",
        cursor_desc: "Canonical Demo workspace rules",
    };

    #[test]
    fn parse_front_matter_handles_manual_and_quotes() {
        let raw = "---\ndescription: \"Start work cleanly.\"\nmanual: true\n---\n\nRun checks.\n";
        let door = parse_door("start", raw);
        assert_eq!(
            door,
            Ok(Door {
                slug: "start".to_owned(),
                description: "Start work cleanly.".to_owned(),
                manual: true,
                body: "Run checks.".to_owned(),
            })
        );

        let plain = "---\ndescription: Inspect status.\n---\n\nShow diff.\n";
        let parsed = parse_door("status", plain);
        assert!(parsed.is_ok_and(|d| !d.manual && d.description == "Inspect status."));

        assert!(parse_door("bad", "No front matter.\n").is_err());
        assert!(parse_door("bad", "---\nmanual: true\n---\n\nBody.\n").is_err());
        assert!(parse_door("bad", "---\ndescription: Ok.\nmanual: yes\n---\n\nBody.\n").is_err());
    }

    #[test]
    fn rejects_oversized_doors() {
        let pad = "a".repeat(MAX_DOOR_BYTES);
        let raw = format!("---\ndescription: Big.\n---\n\n{pad}\n");
        assert!(parse_door("big", &raw).is_err());
    }

    #[test]
    fn rejects_contractions_and_fillers_outside_code() {
        assert!(validate_door_prose("a", "Do not skip checks.").is_ok());
        assert!(validate_door_prose("a", "Avoid `don't` inside code.").is_ok());
        assert!(validate_door_prose("a", "```\nensure leverage utilize\n```\n").is_ok());
        assert!(validate_door_prose("a", "Please don't skip checks.").is_err());
        assert!(validate_door_prose("a", "We're running tests.").is_err());
        assert!(validate_door_prose("a", "Use this to ensure safety.").is_err());
        assert!(validate_door_prose("a", "Leverage the tool.").is_err());
        assert!(validate_door_prose("a", "Utilize the crate.").is_err());
    }

    #[test]
    fn render_and_check_emit_expected_projections_and_detect_drift() {
        let dir = unique_temp_dir("proj");
        let _ = fs::create_dir_all(dir.join(".agents/rules"));
        let _ = fs::create_dir_all(dir.join(".agents/doors"));
        let _ = fs::create_dir_all(dir.join(".agents/skills/helper"));
        let _ = fs::write(dir.join(".agents/rules/demo.md"), "# Demo Rules\n");
        let _ = fs::write(
            dir.join(".agents/doors/start.md"),
            "---\ndescription: Start work.\nmanual: true\n---\n\nArgs: `$ARGUMENTS`.\n",
        );
        let _ = fs::write(
            dir.join(".agents/doors/map.md"),
            "---\ndescription: Map modules.\n---\n\nList crates.\n",
        );
        let _ = fs::write(
            dir.join(".agents/skills/helper/SKILL.md"),
            "---\nname: helper\ndescription: Helper skill.\n---\n\nBody.\n",
        );

        assert!(render(&dir, TEST_CFG).is_ok());
        assert!(check(&dir, TEST_CFG).is_ok());

        let start_skill = fs::read_to_string(dir.join(".agents/skills/start/SKILL.md"));
        assert!(start_skill.is_ok_and(|s| {
            s.contains("disable-model-invocation: true")
                && s.contains("<argument>")
                && s.contains(GENERATED_DOOR_MARKER)
        }));
        let map_skill = fs::read_to_string(dir.join(".agents/skills/map/SKILL.md"));
        assert!(map_skill.is_ok_and(|s| !s.contains("disable-model-invocation")));

        let gemini_cmd = fs::read_to_string(dir.join(".gemini/commands/start.toml"));
        assert!(gemini_cmd.is_ok_and(|s| s.contains("{{args}}")));

        let grok_rule = fs::read_to_string(dir.join(".grok/rules/demo.md"));
        assert!(grok_rule.is_ok_and(|s| s.contains("# Demo Rules")));
        let grok_cmd = fs::read_to_string(dir.join(".grok/commands/start.md"));
        assert!(
            grok_cmd.is_ok_and(|s| s.contains("$ARGUMENTS") && s.contains(GENERATED_DOOR_MARKER))
        );
        let grok_skill = fs::read_to_string(dir.join(".grok/skills/helper/SKILL.md"));
        assert!(grok_skill.is_ok_and(|s| s.contains("Helper skill.")));

        for cfg_rel in [
            ".claude/settings.json",
            ".gemini/settings.json",
            ".codex/hooks.json",
            ".cursor/hooks.json",
            ".grok/hooks/pre-tool.json",
        ] {
            let content = fs::read_to_string(dir.join(cfg_rel));
            assert!(
                content.is_ok_and(
                    |s| s.contains("srx-flow") && s.contains("cargo xtask hook pre-tool")
                ),
                "unexpected hook config in {cfg_rel}"
            );
        }

        let helper_mirror = fs::read_to_string(dir.join(".claude/skills/helper/SKILL.md"));
        assert!(helper_mirror.is_ok_and(|s| s.contains("Helper skill.")));

        let _ = fs::write(dir.join("AGENTS.md"), "# Drifted\n");
        assert!(check(&dir, TEST_CFG).is_err());

        let _ = fs::remove_dir_all(&dir);
    }
}
