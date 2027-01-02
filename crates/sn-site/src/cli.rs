use crate::error::SiteError;
use crate::pages_deploy::DeployOptions;
use std::path::{Path, PathBuf};

pub const CANONICAL_ORIGIN: &str = "https://shulni.dev";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SiteTarget {
    Website,
    GhPages,
}

impl SiteTarget {
    pub fn parse(raw: &str) -> Result<Self, SiteError> {
        match raw.trim() {
            "website" => Ok(Self::Website),
            "gh-pages" => Ok(Self::GhPages),
            other => Err(SiteError::CliUsage(format!(
                "Unknown target '{}'. Expected 'website' or 'gh-pages'.",
                sanitize_terminal_text(other)
            ))),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Website => "website",
            Self::GhPages => "gh-pages",
        }
    }

    pub fn default_origin(self) -> &'static str {
        match self {
            Self::Website => "https://shulni.dev",
            Self::GhPages => "https://tantrh.github.io",
        }
    }

    pub fn default_base_path(self) -> &'static str {
        match self {
            Self::Website => "/",
            Self::GhPages => "/shulni",
        }
    }

    pub fn security_header_mode(self) -> &'static str {
        match self {
            Self::Website => "http_headers",
            Self::GhPages => "meta_csp_only",
        }
    }
}

#[derive(Debug, Clone)]
pub struct BuildOptions {
    pub target: SiteTarget,
    pub repo: PathBuf,
    pub out: PathBuf,
    pub origin: String,
    pub base_path: String,
    pub arcade_dir: Option<PathBuf>,
    pub island_dir: Option<PathBuf>,
    pub flagship_dir: Option<PathBuf>,
    pub fonts_dir: Option<PathBuf>,
}

#[derive(Debug, Clone)]
pub struct CheckOptions {
    pub repo: PathBuf,
    pub verify_targets: Vec<SiteTarget>,
    pub out: Option<PathBuf>,
    pub arcade_dir: Option<PathBuf>,
    pub island_dir: Option<PathBuf>,
    pub flagship_dir: Option<PathBuf>,
    pub fonts_dir: Option<PathBuf>,
}

#[derive(Debug, Clone)]
pub enum Command {
    Build(BuildOptions),
    Check(CheckOptions),
    Deploy(DeployOptions),
    Help,
    Version,
}

pub fn usage_text() -> &'static str {
    "Usage:
  sn-site build --target website|gh-pages --repo <dir> --out <dir> [--origin <url>] [--base-path <path>] [--arcade-dir <dir>] [--island-dir <dir>] [--flagship-dir <dir>] [--fonts-dir <dir>]
  sn-site check --repo <dir> [--verify-target website|gh-pages ...] [--out <dir>] [--arcade-dir <dir>] [--island-dir <dir>] [--flagship-dir <dir>] [--fonts-dir <dir>]
  sn-site deploy --dir <dir> --project <name> [--branch <name>] [--account-id <id>] [--commit-hash <sha>] [--dry-run]
  sn-site --help | --version"
}

pub const MAX_CLI_ARGS: usize = 64;
pub const MAX_CLI_ARG_BYTES: usize = 4_096;
pub const MAX_STDERR_SANITIZE_BYTES: usize = 8 * 1024;
const MAX_STDERR_SCAN_BYTES: usize = MAX_STDERR_SANITIZE_BYTES * 8;
const TELEMETRY_REDACTED_TAG: &str = "[REDACTED:K-INV-12]";
const SECRET_CANARY_PREFIXES: &[&str] = &[
    "SRX-PQC-SK1:",
    "SRX-PQC-WRAP1:",
    "SRX-SECRET:",
    "AKIA",
    "ASIA",
    "ghp_",
    "gho_",
    "ghs_",
    "ghu_",
    "ghr_",
    "github_pat_",
    "sk-ant-",
    "sk-proj-",
    "xoxb-",
    "xoxp-",
    "xoxa-",
    "xoxs-",
    "sk_live_",
    "rk_live_",
    "Bearer ",
    "-----BEGIN ",
];

fn starts_with_ignore_ascii_case(haystack: &str, needle: &str) -> bool {
    haystack
        .get(..needle.len())
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(needle))
}

fn find_ignore_ascii_case(haystack: &str, needle: &str) -> Option<usize> {
    if needle.is_empty() || needle.len() > haystack.len() {
        return None;
    }
    for (idx, _) in haystack.char_indices() {
        if starts_with_ignore_ascii_case(&haystack[idx..], needle) {
            return Some(idx);
        }
    }
    None
}

fn skip_csi_sequence_inner(
    chars: &mut std::iter::Peekable<std::str::Chars<'_>>,
    preserve_prefix_chars: bool,
) {
    let mut had_params_or_interm = false;
    while let Some(&c) = chars.peek() {
        if ('0'..='?').contains(&c) {
            had_params_or_interm = true;
            let _ = chars.next();
        } else {
            break;
        }
    }
    while let Some(&c) = chars.peek() {
        if ('!'..='/').contains(&c) {
            had_params_or_interm = true;
            let _ = chars.next();
        } else {
            break;
        }
    }
    if (!preserve_prefix_chars || had_params_or_interm)
        && let Some(&c) = chars.peek()
        && ('@'..='~').contains(&c)
    {
        let _ = chars.next();
    }
}

fn skip_st_sequence(chars: &mut std::iter::Peekable<std::str::Chars<'_>>, allow_bel: bool) {
    while let Some(next) = chars.next() {
        if (allow_bel && next == '\x07') || next == '\u{009C}' {
            break;
        }
        if next == '\x1b' && chars.peek().copied() == Some('\\') {
            let _ = chars.next();
            break;
        }
    }
}

fn strip_terminal_escapes_inner(input: &str, preserve_prefix_chars: bool) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\x1b' => match chars.peek().copied() {
                Some('[') => {
                    let _ = chars.next();
                    skip_csi_sequence_inner(&mut chars, preserve_prefix_chars);
                }
                Some(']') => {
                    let _ = chars.next();
                    skip_st_sequence(&mut chars, true);
                }
                Some('P' | 'X' | '^' | '_') => {
                    let _ = chars.next();
                    skip_st_sequence(&mut chars, false);
                }
                Some('(' | ')' | '*' | '+' | '#' | '%') => {
                    while let Some(&next) = chars.peek() {
                        if ('!'..='/').contains(&next) {
                            let _ = chars.next();
                        } else {
                            break;
                        }
                    }
                    if !preserve_prefix_chars
                        && let Some(&next) = chars.peek()
                        && ('0'..='~').contains(&next)
                    {
                        let _ = chars.next();
                    }
                }
                Some('0'..='~') if !preserve_prefix_chars => {
                    let _ = chars.next();
                }
                _ => {}
            },
            '\u{009B}' => {
                skip_csi_sequence_inner(&mut chars, preserve_prefix_chars);
            }
            '\u{009D}' => {
                skip_st_sequence(&mut chars, true);
            }
            '\u{0090}' | '\u{0098}' | '\u{009E}' | '\u{009F}' => {
                skip_st_sequence(&mut chars, false);
            }
            '\r' => {}
            _ if (c.is_control() && !matches!(c, '\n' | '\t'))
                || crate::is_bidi_or_invisible(c) => {}
            _ => out.push(c),
        }
    }
    out
}

fn strip_terminal_escapes(input: &str) -> String {
    strip_terminal_escapes_inner(input, false)
}

fn is_bearer_word_boundary(raw: &str, cursor: usize) -> bool {
    cursor == 0
        || !matches!(
            raw.as_bytes()[cursor - 1],
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'_'
        )
}

fn match_secret_prefix(rest: &str, allow_bearer: bool) -> Option<(&'static str, usize)> {
    if allow_bearer && starts_with_ignore_ascii_case(rest, "Bearer") {
        let after = &rest["Bearer".len()..];
        let ws_len = after
            .bytes()
            .take_while(|b| *b == b' ' || *b == b'\t')
            .count();
        if ws_len > 0 {
            return Some(("Bearer ", "Bearer".len() + ws_len));
        }
    }
    SECRET_CANARY_PREFIXES
        .iter()
        .copied()
        .filter(|prefix| *prefix != "Bearer ")
        .find(|prefix| starts_with_ignore_ascii_case(rest, prefix))
        .map(|prefix| (prefix, prefix.len()))
}

fn push_plain_stripped(out: &mut String, chunk: &str) {
    let strict = strip_terminal_escapes(chunk);
    if chunk.contains('\x1b') || chunk.contains('\u{009B}') {
        let soft = strip_terminal_escapes_inner(chunk, true);
        let strict_hits = redact_secrets_impl(&strict, false)
            .matches(TELEMETRY_REDACTED_TAG)
            .count();
        let soft_hits = redact_secrets_impl(&soft, false)
            .matches(TELEMETRY_REDACTED_TAG)
            .count();
        if soft_hits > strict_hits {
            out.push_str(&soft);
            return;
        }
    }
    out.push_str(&strict);
}

fn skip_csi_bytes(bytes: &[u8], mut i: usize) -> usize {
    while i < bytes.len() && (b'0'..=b'?').contains(&bytes[i]) {
        i += 1;
    }
    while i < bytes.len() && (b'!'..=b'/').contains(&bytes[i]) {
        i += 1;
    }
    if i < bytes.len() && (b'@'..=b'~').contains(&bytes[i]) {
        i += 1;
    }
    i
}

fn skip_st_bytes(bytes: &[u8], mut i: usize, allow_bel: bool) -> usize {
    while i < bytes.len() {
        if allow_bel && bytes[i] == 0x07 {
            return i + 1;
        }
        if bytes[i] == 0xC2 && bytes.get(i + 1) == Some(&0x9C) {
            return i + 2;
        }
        if bytes[i] == 0x1B && bytes.get(i + 1) == Some(&b'\\') {
            return i + 2;
        }
        i += 1;
    }
    i
}

fn skip_escape_in_secret_token(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    if bytes.first().copied() == Some(0xC2) {
        return match bytes.get(1).copied() {
            Some(0x9B) => Some(skip_csi_bytes(bytes, 2)),
            Some(0x9D) => Some(skip_st_bytes(bytes, 2, true)),
            Some(0x90 | 0x98 | 0x9E | 0x9F) => Some(skip_st_bytes(bytes, 2, false)),
            _ => None,
        };
    }
    if bytes.first().copied() != Some(0x1B) {
        return None;
    }
    let next = match bytes.get(1).copied() {
        Some(b'[') => skip_csi_bytes(bytes, 2),
        Some(b']') => skip_st_bytes(bytes, 2, true),
        Some(b'P' | b'X' | b'^' | b'_') => skip_st_bytes(bytes, 2, false),
        Some(b'(' | b')' | b'*' | b'+' | b'#' | b'%') => {
            let mut i = 2usize;
            while i < bytes.len() && (b'!'..=b'/').contains(&bytes[i]) {
                i += 1;
            }
            if i < bytes.len() && (b'0'..=b'~').contains(&bytes[i]) {
                i += 1;
            }
            i
        }
        Some(b'0'..=b'~') => 2,
        _ => 1,
    };
    Some(next)
}

fn find_secret_token_end(after_prefix: &str) -> usize {
    let mut i = 0usize;
    while i < after_prefix.len() {
        if let Some(esc_len) = skip_escape_in_secret_token(&after_prefix[i..]) {
            i += esc_len;
            continue;
        }
        let Some(ch) = after_prefix[i..].chars().next() else {
            break;
        };
        if ch.is_whitespace()
            || matches!(
                ch,
                ',' | ';' | ')' | ']' | '}' | '\'' | '"' | '\n' | '\r' | '\t'
            )
        {
            return i;
        }
        i += ch.len_utf8();
    }
    after_prefix.len()
}

fn redact_secrets_impl(input: &str, strip_plain: bool) -> String {
    let mut out = String::with_capacity(input.len());
    let mut cursor = 0usize;
    while cursor < input.len() {
        let rest = &input[cursor..];
        if let Some((prefix, prefix_len)) =
            match_secret_prefix(rest, is_bearer_word_boundary(input, cursor))
        {
            let after_prefix = &rest[prefix_len..];
            let skip = if prefix == "-----BEGIN " {
                if let Some(end_idx) = find_ignore_ascii_case(after_prefix, "-----END ") {
                    let tail = &after_prefix[end_idx + "-----END ".len()..];
                    if let Some(close_dashes) = tail.find("-----") {
                        prefix_len + end_idx + "-----END ".len() + close_dashes + 5
                    } else {
                        rest.len()
                    }
                } else {
                    rest.len()
                }
            } else if prefix == "Bearer " {
                let mut esc_lead = 0usize;
                while let Some(step) = skip_escape_in_secret_token(&after_prefix[esc_lead..]) {
                    esc_lead += step;
                }
                if matches!(
                    match_secret_prefix(&after_prefix[esc_lead..], true),
                    Some(("Bearer " | "-----BEGIN ", _))
                ) {
                    prefix_len + esc_lead
                } else {
                    prefix_len + find_secret_token_end(after_prefix)
                }
            } else {
                prefix_len + find_secret_token_end(after_prefix)
            };
            out.push_str(TELEMETRY_REDACTED_TAG);
            cursor += skip;
        } else if let Some(ch) = rest.chars().next() {
            if strip_plain {
                let mut next_secret = rest.len();
                let mut pos = ch.len_utf8();
                while pos < rest.len() {
                    if match_secret_prefix(
                        &rest[pos..],
                        is_bearer_word_boundary(input, cursor + pos),
                    )
                    .is_some()
                    {
                        next_secret = pos;
                        break;
                    }
                    let Some(c) = rest[pos..].chars().next() else {
                        break;
                    };
                    pos += c.len_utf8();
                }
                push_plain_stripped(&mut out, &rest[..next_secret]);
                cursor += next_secret;
            } else {
                out.push(ch);
                cursor += ch.len_utf8();
            }
        } else {
            break;
        }
    }
    out
}

fn strip_non_escape_invisibles(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        if crate::is_bidi_or_invisible(ch) {
            continue;
        }
        if ch.is_control()
            && !matches!(ch, '\n' | '\t' | '\x1b' | '\x07')
            && !('\u{0080}'..='\u{009F}').contains(&ch)
        {
            continue;
        }
        out.push(ch);
    }
    out
}

pub(crate) fn scrub_terminal_text(raw: &str) -> String {
    let normalized = strip_non_escape_invisibles(raw);
    let pass1 = redact_secrets_impl(&normalized, true);
    redact_secrets_impl(&pass1, false)
}

pub fn sanitize_terminal_text(raw: &str) -> String {
    let mut scan_end = raw.len().min(MAX_STDERR_SCAN_BYTES);
    while scan_end > 0 && !raw.is_char_boundary(scan_end) {
        scan_end -= 1;
    }
    let mut truncated = raw.len() > scan_end;
    let scrubbed = scrub_terminal_text(&raw[..scan_end]);
    let mut out = if scrubbed.len() > MAX_STDERR_SANITIZE_BYTES {
        truncated = true;
        let mut end = MAX_STDERR_SANITIZE_BYTES;
        while end > 0 && !scrubbed.is_char_boundary(end) {
            end -= 1;
        }
        scrubbed[..end].to_owned()
    } else {
        scrubbed
    };
    if truncated {
        out.push_str(" ... [truncated]");
    }
    out
}

fn is_windows_reserved_component(component: &str) -> bool {
    if component.ends_with(['.', ' ']) {
        return true;
    }
    let stem = component
        .split('.')
        .next()
        .unwrap_or(component)
        .trim_end_matches(' ');
    if stem.eq_ignore_ascii_case("CON")
        || stem.eq_ignore_ascii_case("PRN")
        || stem.eq_ignore_ascii_case("AUX")
        || stem.eq_ignore_ascii_case("NUL")
        || stem.eq_ignore_ascii_case("CONIN$")
        || stem.eq_ignore_ascii_case("CONOUT$")
    {
        return true;
    }
    let bytes = stem.as_bytes();
    bytes.len() == 4
        && (bytes[..3].eq_ignore_ascii_case(b"COM") || bytes[..3].eq_ignore_ascii_case(b"LPT"))
        && bytes[3].is_ascii_digit()
}

pub fn validate_cli_path(label: &str, path: &Path) -> Result<(), SiteError> {
    let Some(s) = path.to_str() else {
        return Err(SiteError::CliUsage(format!(
            "Path for '{label}' must be valid UTF-8."
        )));
    };
    if s.len() > MAX_CLI_ARG_BYTES {
        return Err(SiteError::CliUsage(format!(
            "Path for '{label}' exceeds maximum length of {MAX_CLI_ARG_BYTES} bytes."
        )));
    }
    if s.trim().is_empty()
        || s != s.trim()
        || (s.contains('/') && s.contains('\\'))
        || s.chars()
            .any(|c| c == '\0' || c.is_control() || crate::is_bidi_or_invisible(c))
    {
        return Err(SiteError::CliUsage(format!(
            "Invalid path for '{label}': must be non-empty without mixed separators, control, or invisible chars."
        )));
    }
    for comp in path.components() {
        if let std::path::Component::Normal(part) = comp
            && part.to_str().is_some_and(|seg| {
                seg.split(['/', '\\'])
                    .any(|sub| sub.contains(':') || is_windows_reserved_component(sub))
            })
        {
            return Err(SiteError::CliUsage(format!(
                "Invalid path for '{label}': contains reserved Windows device name, ADS colon, or trailing dot/space."
            )));
        }
    }
    Ok(())
}

fn validate_cli_token(label: &str, value: &str) -> Result<(), SiteError> {
    if value.len() > MAX_CLI_ARG_BYTES {
        return Err(SiteError::CliUsage(format!(
            "Value for '{label}' exceeds maximum length of {MAX_CLI_ARG_BYTES} bytes."
        )));
    }
    if value.is_empty()
        || value.chars().any(|c| {
            c == '\0' || c.is_control() || c.is_whitespace() || crate::is_bidi_or_invisible(c)
        })
    {
        return Err(SiteError::CliUsage(format!(
            "Invalid value for '{label}': must be non-empty without whitespace, control, or invisible chars."
        )));
    }
    Ok(())
}

pub fn validate_origin(origin: &str) -> Result<(), SiteError> {
    if origin.is_empty()
        || origin.len() > 256
        || origin.contains('\\')
        || origin.chars().any(|c| {
            c == '\0' || c.is_control() || c.is_whitespace() || crate::is_bidi_or_invisible(c)
        })
    {
        return Err(SiteError::CliUsage(
            "Invalid origin URL: empty, oversized, or contains disallowed characters.".to_owned(),
        ));
    }
    let rest = origin
        .strip_prefix("https://")
        .or_else(|| origin.strip_prefix("http://"))
        .ok_or_else(|| {
            SiteError::CliUsage(format!(
                "Origin must use http:// or https://: '{}'.",
                sanitize_terminal_text(origin)
            ))
        })?;
    if rest.is_empty() || rest.contains(['/', '?', '#', '@']) {
        return Err(SiteError::CliUsage(format!(
            "Origin must contain only scheme and host authority: '{}'.",
            sanitize_terminal_text(origin)
        )));
    }
    let (host, port_opt) = if let Some(after_open) = rest.strip_prefix('[') {
        let Some((ipv6, tail)) = after_open.split_once(']') else {
            return Err(SiteError::CliUsage(format!(
                "Origin has unclosed IPv6 literal: '{}'.",
                sanitize_terminal_text(origin)
            )));
        };
        if ipv6.is_empty() || ipv6.parse::<std::net::Ipv6Addr>().is_err() {
            return Err(SiteError::CliUsage(format!(
                "Origin has invalid IPv6 host: '{}'.",
                sanitize_terminal_text(origin)
            )));
        }
        let port = if tail.is_empty() {
            None
        } else if let Some(p) = tail.strip_prefix(':') {
            Some(p)
        } else {
            return Err(SiteError::CliUsage(format!(
                "Origin has invalid authority suffix: '{}'.",
                sanitize_terminal_text(origin)
            )));
        };
        (ipv6, port)
    } else if let Some((h, p)) = rest.split_once(':') {
        (h, Some(p))
    } else {
        (rest, None)
    };
    if !rest.starts_with('[')
        && (host.is_empty()
            || !host.split('.').all(|label| {
                !label.is_empty()
                    && label.len() <= 63
                    && !label.starts_with('-')
                    && !label.ends_with('-')
                    && label
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'-')
            }))
    {
        return Err(SiteError::CliUsage(format!(
            "Origin has invalid hostname: '{}'.",
            sanitize_terminal_text(origin)
        )));
    }
    if let Some(port_str) = port_opt {
        if port_str.is_empty()
            || (port_str.len() > 1 && port_str.starts_with('0'))
            || !port_str.bytes().all(|b| b.is_ascii_digit())
        {
            return Err(SiteError::CliUsage(format!(
                "Origin has invalid port '{}': '{}'.",
                sanitize_terminal_text(port_str),
                sanitize_terminal_text(origin)
            )));
        }
        let Ok(port) = port_str.parse::<u16>() else {
            return Err(SiteError::CliUsage(format!(
                "Origin has invalid port '{}': '{}'.",
                sanitize_terminal_text(port_str),
                sanitize_terminal_text(origin)
            )));
        };
        if port == 0 {
            return Err(SiteError::CliUsage(format!(
                "Origin port must be 1..=65535: '{}'.",
                sanitize_terminal_text(origin)
            )));
        }
    }
    Ok(())
}

pub fn validate_base_path(base_path: &str) -> Result<(), SiteError> {
    if base_path.is_empty()
        || base_path.len() > 128
        || !base_path.starts_with('/')
        || base_path.starts_with("//")
        || base_path.contains("..")
        || base_path.contains(['\\', '?', '#'])
        || base_path.chars().any(|c| {
            c == '\0' || c.is_control() || c.is_whitespace() || crate::is_bidi_or_invisible(c)
        })
    {
        return Err(SiteError::CliUsage(
            "Invalid base path: must start with '/' without traversal or disallowed characters."
                .to_owned(),
        ));
    }
    Ok(())
}

fn next_value(args: &[String], idx: &mut usize, flag: &str) -> Result<String, SiteError> {
    *idx += 1;
    args.get(*idx)
        .cloned()
        .ok_or_else(|| SiteError::CliUsage(format!("Missing value for flag '{flag}'.")))
}

pub fn parse_args(args: &[String]) -> Result<Command, SiteError> {
    if args.len() > MAX_CLI_ARGS {
        return Err(SiteError::CliUsage(format!(
            "Too many CLI arguments (max {MAX_CLI_ARGS})."
        )));
    }
    if args.iter().any(|arg| arg.len() > MAX_CLI_ARG_BYTES) {
        return Err(SiteError::CliUsage(format!(
            "CLI argument exceeds maximum length of {MAX_CLI_ARG_BYTES} bytes."
        )));
    }
    let Some(first) = args.first().map(String::as_str) else {
        return Err(SiteError::CliUsage(format!(
            "Missing subcommand.\n{}",
            usage_text()
        )));
    };
    match first {
        "-h" | "--help" | "help" => {
            if args.len() > 1 {
                return Err(SiteError::CliUsage(format!(
                    "Unexpected arguments after '{first}'."
                )));
            }
            Ok(Command::Help)
        }
        "-V" | "--version" | "version" => {
            if args.len() > 1 {
                return Err(SiteError::CliUsage(format!(
                    "Unexpected arguments after '{first}'."
                )));
            }
            Ok(Command::Version)
        }
        "build" => parse_build(&args[1..]),
        "check" => parse_check(&args[1..]),
        "deploy" => parse_deploy(&args[1..]),
        other => Err(SiteError::CliUsage(format!(
            "Unknown subcommand '{other}'.\n{}",
            usage_text()
        ))),
    }
}

fn set_once<T>(slot: &mut Option<T>, val: T, flag: &str) -> Result<(), SiteError> {
    if slot.is_some() {
        return Err(SiteError::CliUsage(format!("Duplicate flag '{flag}'.")));
    }
    *slot = Some(val);
    Ok(())
}

fn parse_build(args: &[String]) -> Result<Command, SiteError> {
    let mut target: Option<SiteTarget> = None;
    let mut repo: Option<PathBuf> = None;
    let mut out: Option<PathBuf> = None;
    let mut origin: Option<String> = None;
    let mut base_path: Option<String> = None;
    let mut arcade_dir: Option<PathBuf> = None;
    let mut island_dir: Option<PathBuf> = None;
    let mut flagship_dir: Option<PathBuf> = None;
    let mut fonts_dir: Option<PathBuf> = None;

    let mut i = 0;
    while i < args.len() {
        let flag = args[i].as_str();
        match flag {
            "-h" | "--help" => {
                if args.len() > 1 {
                    return Err(SiteError::CliUsage(format!(
                        "Unexpected arguments alongside '{flag}' for build."
                    )));
                }
                return Ok(Command::Help);
            }
            "--target" => {
                set_once(
                    &mut target,
                    SiteTarget::parse(&next_value(args, &mut i, flag)?)?,
                    flag,
                )?;
            }
            "--repo" => set_once(
                &mut repo,
                PathBuf::from(next_value(args, &mut i, flag)?),
                flag,
            )?,
            "--out" => set_once(
                &mut out,
                PathBuf::from(next_value(args, &mut i, flag)?),
                flag,
            )?,
            "--origin" => set_once(&mut origin, next_value(args, &mut i, flag)?, flag)?,
            "--base-path" => set_once(&mut base_path, next_value(args, &mut i, flag)?, flag)?,
            "--arcade-dir" => set_once(
                &mut arcade_dir,
                PathBuf::from(next_value(args, &mut i, flag)?),
                flag,
            )?,
            "--island-dir" => set_once(
                &mut island_dir,
                PathBuf::from(next_value(args, &mut i, flag)?),
                flag,
            )?,
            "--flagship-dir" => set_once(
                &mut flagship_dir,
                PathBuf::from(next_value(args, &mut i, flag)?),
                flag,
            )?,
            "--fonts-dir" => set_once(
                &mut fonts_dir,
                PathBuf::from(next_value(args, &mut i, flag)?),
                flag,
            )?,
            other => {
                return Err(SiteError::CliUsage(format!(
                    "Unknown flag '{other}' for build."
                )));
            }
        }
        i += 1;
    }

    let resolved_target = target.unwrap_or(SiteTarget::Website);
    let resolved_repo = repo.unwrap_or_else(|| PathBuf::from("."));
    let resolved_out =
        out.ok_or_else(|| SiteError::CliUsage("build requires '--out <dir>'.".to_owned()))?;
    let resolved_origin = origin.unwrap_or_else(|| resolved_target.default_origin().to_owned());
    let resolved_base_path =
        base_path.unwrap_or_else(|| resolved_target.default_base_path().to_owned());
    validate_origin(&resolved_origin)?;
    validate_base_path(&resolved_base_path)?;
    validate_cli_path("--repo", &resolved_repo)?;
    validate_cli_path("--out", &resolved_out)?;
    if let Some(ref p) = arcade_dir {
        validate_cli_path("--arcade-dir", p)?;
    }
    if let Some(ref p) = island_dir {
        validate_cli_path("--island-dir", p)?;
    }
    if let Some(ref p) = flagship_dir {
        validate_cli_path("--flagship-dir", p)?;
    }
    if let Some(ref p) = fonts_dir {
        validate_cli_path("--fonts-dir", p)?;
    }

    if resolved_target == SiteTarget::GhPages && flagship_dir.is_some() {
        return Err(SiteError::CliUsage(
            "gh-pages target is strictly 0 B JS / 0 B WASM and cannot use --flagship-dir."
                .to_owned(),
        ));
    }

    Ok(Command::Build(BuildOptions {
        target: resolved_target,
        repo: resolved_repo,
        out: resolved_out,
        origin: resolved_origin,
        base_path: resolved_base_path,
        arcade_dir,
        island_dir,
        flagship_dir,
        fonts_dir,
    }))
}

fn parse_check(args: &[String]) -> Result<Command, SiteError> {
    let mut repo: Option<PathBuf> = None;
    let mut verify_targets: Vec<SiteTarget> = Vec::new();
    let mut out: Option<PathBuf> = None;
    let mut arcade_dir: Option<PathBuf> = None;
    let mut island_dir: Option<PathBuf> = None;
    let mut flagship_dir: Option<PathBuf> = None;
    let mut fonts_dir: Option<PathBuf> = None;

    let mut i = 0;
    while i < args.len() {
        let flag = args[i].as_str();
        match flag {
            "-h" | "--help" => {
                if args.len() > 1 {
                    return Err(SiteError::CliUsage(format!(
                        "Unexpected arguments alongside '{flag}' for check."
                    )));
                }
                return Ok(Command::Help);
            }
            "--repo" => set_once(
                &mut repo,
                PathBuf::from(next_value(args, &mut i, flag)?),
                flag,
            )?,
            "--verify-target" => {
                let target = SiteTarget::parse(&next_value(args, &mut i, flag)?)?;
                if verify_targets.contains(&target) {
                    return Err(SiteError::CliUsage(format!(
                        "Duplicate '--verify-target' value '{}'.",
                        target.as_str()
                    )));
                }
                verify_targets.push(target);
            }
            "--out" => set_once(
                &mut out,
                PathBuf::from(next_value(args, &mut i, flag)?),
                flag,
            )?,
            "--arcade-dir" => set_once(
                &mut arcade_dir,
                PathBuf::from(next_value(args, &mut i, flag)?),
                flag,
            )?,
            "--island-dir" => set_once(
                &mut island_dir,
                PathBuf::from(next_value(args, &mut i, flag)?),
                flag,
            )?,
            "--flagship-dir" => set_once(
                &mut flagship_dir,
                PathBuf::from(next_value(args, &mut i, flag)?),
                flag,
            )?,
            "--fonts-dir" => set_once(
                &mut fonts_dir,
                PathBuf::from(next_value(args, &mut i, flag)?),
                flag,
            )?,
            other => {
                return Err(SiteError::CliUsage(format!(
                    "Unknown flag '{other}' for check."
                )));
            }
        }
        i += 1;
    }

    let resolved_repo = repo.unwrap_or_else(|| PathBuf::from("."));
    if verify_targets.is_empty() {
        verify_targets = vec![SiteTarget::Website, SiteTarget::GhPages];
    }
    validate_cli_path("--repo", &resolved_repo)?;
    if let Some(ref p) = out {
        validate_cli_path("--out", p)?;
    }
    if let Some(ref p) = arcade_dir {
        validate_cli_path("--arcade-dir", p)?;
    }
    if let Some(ref p) = island_dir {
        validate_cli_path("--island-dir", p)?;
    }
    if let Some(ref p) = flagship_dir {
        validate_cli_path("--flagship-dir", p)?;
    }
    if let Some(ref p) = fonts_dir {
        validate_cli_path("--fonts-dir", p)?;
    }

    Ok(Command::Check(CheckOptions {
        repo: resolved_repo,
        verify_targets,
        out,
        arcade_dir,
        island_dir,
        flagship_dir,
        fonts_dir,
    }))
}

fn parse_deploy(args: &[String]) -> Result<Command, SiteError> {
    let mut dir: Option<PathBuf> = None;
    let mut project: Option<String> = None;
    let mut branch: Option<String> = None;
    let mut account_id: Option<String> = None;
    let mut commit_hash: Option<String> = None;
    let mut dry_run = false;

    let mut i = 0;
    while i < args.len() {
        let flag = args[i].as_str();
        match flag {
            "-h" | "--help" => {
                if args.len() > 1 {
                    return Err(SiteError::CliUsage(format!(
                        "Unexpected arguments alongside '{flag}' for deploy."
                    )));
                }
                return Ok(Command::Help);
            }
            "--dir" => set_once(
                &mut dir,
                PathBuf::from(next_value(args, &mut i, flag)?),
                flag,
            )?,
            "--project" => set_once(&mut project, next_value(args, &mut i, flag)?, flag)?,
            "--branch" => set_once(&mut branch, next_value(args, &mut i, flag)?, flag)?,
            "--account-id" => set_once(&mut account_id, next_value(args, &mut i, flag)?, flag)?,
            "--commit-hash" => set_once(&mut commit_hash, next_value(args, &mut i, flag)?, flag)?,
            "--dry-run" => {
                if dry_run {
                    return Err(SiteError::CliUsage(
                        "Duplicate flag '--dry-run'.".to_owned(),
                    ));
                }
                dry_run = true;
            }
            other => {
                return Err(SiteError::CliUsage(format!(
                    "Unknown flag '{other}' for deploy."
                )));
            }
        }
        i += 1;
    }

    let resolved_dir =
        dir.ok_or_else(|| SiteError::CliUsage("deploy requires '--dir <dir>'.".to_owned()))?;
    validate_cli_path("--dir", &resolved_dir)?;
    let resolved_project = project
        .filter(|p| !p.trim().is_empty())
        .ok_or_else(|| SiteError::CliUsage("deploy requires '--project <name>'.".to_owned()))?;
    let resolved_branch = branch.unwrap_or_else(|| "main".to_owned());
    validate_cli_token("--project", &resolved_project)?;
    validate_cli_token("--branch", &resolved_branch)?;
    if let Some(ref acc) = account_id {
        validate_cli_token("--account-id", acc)?;
    }
    if let Some(ref sha) = commit_hash {
        validate_cli_token("--commit-hash", sha)?;
    }

    Ok(Command::Deploy(DeployOptions {
        dir: resolved_dir,
        project: resolved_project,
        branch: resolved_branch,
        account_id,
        commit_hash,
        dry_run,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_origin_and_base_path_block_injection() {
        assert!(validate_origin("https://shulni.dev").is_ok());
        assert!(validate_origin("https://tantrh.github.io").is_ok());
        assert!(validate_origin("https://shulni.dev:443").is_ok());
        assert!(validate_origin("http://[::1]:8080").is_ok());
        for bad in [
            "",
            "javascript:alert(1)",
            "https://",
            "https://shulni.dev/evil\n",
            "https://shulni.dev\u{202E}",
            "https://user@shulni.dev",
            "https://shulni.dev\\x",
            "https://shulni.dev/path",
            "https://shulni.dev:0",
            "https://shulni.dev:080",
            "https://shulni.dev:+80",
            "https://shulni.dev:99999",
            "https://-shulni.dev",
            "https://a.-b.dev",
            "https://shulni..dev",
            "https://shulni.dev\u{200B}",
            "https://shulni.dev\u{E0001}",
            "https://shulni.dev<script>",
        ] {
            assert!(validate_origin(bad).is_err(), "origin must reject: {bad:?}");
        }

        assert!(validate_base_path("/").is_ok());
        assert!(validate_base_path("/shulni").is_ok());
        for bad in [
            "",
            "no-leading-slash",
            "//evil.example",
            "/../escape",
            "/shulni\\x",
            "/shulni\u{202E}",
            "/a?b",
            "/a#b",
        ] {
            assert!(
                validate_base_path(bad).is_err(),
                "base_path must reject: {bad:?}"
            );
        }
    }

    #[test]
    fn parse_args_rejects_control_bidi_and_malformed_inputs() {
        assert!(validate_cli_path("--repo", Path::new("repo")).is_ok());
        assert!(validate_cli_path("--repo", Path::new("")).is_err());
        assert!(validate_cli_path("--repo", Path::new("repo\u{202E}x")).is_err());
        assert!(validate_cli_path("--repo", Path::new("repo\u{0085}x")).is_err());

        let bad_build = vec![
            "build".to_owned(),
            "--out".to_owned(),
            "dist".to_owned(),
            "--origin".to_owned(),
            "javascript:alert(1)".to_owned(),
        ];
        assert!(parse_args(&bad_build).is_err());

        let bad_deploy = vec![
            "deploy".to_owned(),
            "--dir".to_owned(),
            "dist".to_owned(),
            "--project".to_owned(),
            "shulni\r\nInjected: 1".to_owned(),
        ];
        assert!(parse_args(&bad_deploy).is_err());

        for bad_args in [
            vec![
                "build".to_owned(),
                "--out".to_owned(),
                "dist".to_owned(),
                "--fonts-dir".to_owned(),
                "fonts\u{200B}bad".to_owned(),
            ],
            vec![
                "check".to_owned(),
                "--flagship-dir".to_owned(),
                "flag\u{E0001}ship".to_owned(),
            ],
            vec![
                "build".to_owned(),
                "--out".to_owned(),
                "a".to_owned(),
                "--out".to_owned(),
                "b".to_owned(),
            ],
            vec![
                "deploy".to_owned(),
                "--dir".to_owned(),
                "dist".to_owned(),
                "--project".to_owned(),
                "p1".to_owned(),
                "--project".to_owned(),
                "p2".to_owned(),
            ],
        ] {
            assert!(
                parse_args(&bad_args).is_err(),
                "must reject invalid or duplicate flags: {bad_args:?}"
            );
        }
    }

    #[test]
    fn parse_args_enforces_count_length_whitespace_and_zero_arg_subcommands() {
        let too_many: Vec<String> = (0..=MAX_CLI_ARGS).map(|i| format!("arg{i}")).collect();
        assert!(parse_args(&too_many).is_err());

        let huge = "p".repeat(MAX_CLI_ARG_BYTES + 1);
        assert!(parse_args(&["build".to_owned(), "--out".to_owned(), huge.clone()]).is_err());
        assert!(
            parse_args(&[
                "deploy".to_owned(),
                "--dir".to_owned(),
                "dist".to_owned(),
                "--project".to_owned(),
                huge,
            ])
            .is_err()
        );
        assert!(
            parse_args(&[
                "build".to_owned(),
                "--out".to_owned(),
                "dist".to_owned(),
                "--repo".to_owned(),
                "   ".to_owned(),
            ])
            .is_err()
        );
        assert!(parse_args(&["--help".to_owned(), "extra".to_owned()]).is_err());
        assert!(parse_args(&["--version".to_owned(), "extra".to_owned()]).is_err());
    }

    #[test]
    fn sanitize_terminal_text_strips_escapes_redacts_split_canaries_bearer_and_truncates_utf8() {
        let raw = "x\x1b[31m\x1b]0;t\x07\u{009B}2J\rline\n\t\u{202E}SRX-PQC-\x1b[31mSK1:secret123 Bearer cf_token_secret_999 -----BEGIN PRIVATE KEY-----\nMIIE\n-----END PRIVATE KEY-----";
        let clean = sanitize_terminal_text(raw);
        assert!(!clean.contains('\x1b'));
        assert!(!clean.contains('\r'));
        assert!(!clean.contains('\u{202E}'));
        assert!(!clean.contains('\u{009B}'));
        assert!(!clean.contains("secret123"));
        assert!(!clean.contains("cf_token_secret_999"));
        assert!(!clean.contains("MIIE"));
        assert!(clean.contains('\n'));
        assert!(clean.contains('\t'));
        assert!(clean.contains("[REDACTED:K-INV-12]"));

        let long_utf8 = "é".repeat(MAX_STDERR_SANITIZE_BYTES);
        let trunc = sanitize_terminal_text(&long_utf8);
        assert!(trunc.ends_with(" ... [truncated]"));
        assert!(trunc.len() <= MAX_STDERR_SANITIZE_BYTES + " ... [truncated]".len());
    }

    #[test]
    fn hardens_bearer_ws_vs_redaction_sanitized_errors_dry_run_and_utf8_paths() -> Result<(), String>
    {
        for sample in [
            "Bearer  cf_two_spaces",
            "Bearer\tcf_tab_tok",
            "Bearer \t cf_mixed_tok",
            "SRX-PQC-\u{FE00}SK1:vs_tok",
            "ghp_\u{E0100}vs_supp",
        ] {
            let scrubbed = sanitize_terminal_text(sample);
            assert_eq!(scrubbed, "[REDACTED:K-INV-12]", "failed for {sample:?}");
        }

        let origin_err = validate_origin("https://shulni.dev\x1b[31m\u{202E}\u{FE00}")
            .err()
            .ok_or_else(|| "expected origin rejection".to_owned())?
            .to_string();
        assert!(!origin_err.contains('\x1b'));
        assert!(!origin_err.contains('\u{202E}'));
        assert!(!origin_err.contains('\u{FE00}'));

        let base_err = validate_base_path("/shulni\x1b[31m\u{202E}\u{FE00}")
            .err()
            .ok_or_else(|| "expected base_path rejection".to_owned())?
            .to_string();
        assert!(!base_err.contains('\x1b'));
        assert!(!base_err.contains('\u{202E}'));
        assert!(!base_err.contains('\u{FE00}'));

        assert!(
            parse_args(&[
                "deploy".to_owned(),
                "--dir".to_owned(),
                "dist".to_owned(),
                "--project".to_owned(),
                "proj".to_owned(),
                "--dry-run".to_owned(),
                "--dry-run".to_owned(),
            ])
            .is_err()
        );
        assert!(
            parse_args(&[
                "build".to_owned(),
                "--out".to_owned(),
                "dist\u{FE00}".to_owned(),
            ])
            .is_err()
        );
        assert!(
            parse_args(&[
                "deploy".to_owned(),
                "--dir".to_owned(),
                "dist".to_owned(),
                "--project".to_owned(),
                "proj\u{E0100}".to_owned(),
            ])
            .is_err()
        );

        #[cfg(unix)]
        {
            use std::ffi::OsString;
            use std::os::unix::ffi::OsStringExt;
            let non_utf8 = OsString::from_vec(vec![0xFF, 0xFE]);
            assert!(validate_cli_path("--dir", Path::new(&non_utf8)).is_err());
        }
        Ok(())
    }

    #[test]
    fn scrub_terminal_text_handles_malformed_csi_nf_bare_esc_and_prefix_clipping() {
        assert_eq!(
            strip_terminal_escapes("\x1b(B\x1b#8\x1b%G\x1b\n\x1b ok\x1b\x1b[31m!"),
            "\n ok!"
        );
        assert_eq!(
            scrub_terminal_text("\x1b[31\nsk_live_csi_newline"),
            "\n[REDACTED:K-INV-12]"
        );
        assert_eq!(
            scrub_terminal_text("\u{009B}31 sk_live_c1_space"),
            " [REDACTED:K-INV-12]"
        );
        assert_eq!(
            scrub_terminal_text("SRX-PQC-\x1b(BSK1:nf_secret"),
            "[REDACTED:K-INV-12]"
        );
        assert_eq!(
            scrub_terminal_text("\x1b\nsk_live_bare_esc"),
            "\n[REDACTED:K-INV-12]"
        );
        assert_eq!(
            scrub_terminal_text("\u{009B}SRX-PQC-SK1:csi_canary"),
            "[REDACTED:K-INV-12]"
        );
        assert_eq!(
            scrub_terminal_text("\x1b[AKIA1234567890ABCDEF"),
            "[REDACTED:K-INV-12]"
        );
        assert_eq!(
            scrub_terminal_text("\x1bSRX-PQC-SK1:esc_canary"),
            "[REDACTED:K-INV-12]"
        );
        assert_eq!(
            scrub_terminal_text("a\u{009B}SRX-PQC-SK1:tok1 ghp_\x1b[31mtok2"),
            "a[REDACTED:K-INV-12] [REDACTED:K-INV-12]"
        );
        assert_eq!(
            scrub_terminal_text("auth_bearer Bearer secret_jwt"),
            "auth_bearer [REDACTED:K-INV-12]"
        );
        assert_eq!(
            scrub_terminal_text("tok_cli_bearer Bearer  multi_tok"),
            "tok_cli_bearer [REDACTED:K-INV-12]"
        );
        assert_eq!(
            scrub_terminal_text("\x1b[Bearer tok_csi"),
            "[REDACTED:K-INV-12]"
        );
        assert_eq!(
            scrub_terminal_text("\x1b[31mBearer tok_sgr"),
            "[REDACTED:K-INV-12]"
        );
        assert_eq!(
            scrub_terminal_text("hdr=Bearer tok_eq"),
            "hdr=[REDACTED:K-INV-12]"
        );
        for (sample, leak) in [
            ("Authorization: Bearer Bearer real_secret", "real_secret"),
            (
                "Authorization: Bearer -----BEGIN PRIVATE KEY-----\nMIIE\n-----END PRIVATE KEY-----",
                "MIIE",
            ),
        ] {
            let out = scrub_terminal_text(sample);
            assert!(
                !out.contains(leak) && out.contains("[REDACTED:K-INV-12]"),
                "leaked {leak:?} in {out:?}"
            );
        }
    }

    #[test]
    fn validate_origin_rejects_malformed_ipv6_literals() {
        assert!(validate_origin("https://[2001:db8::1]:8443").is_ok());
        for bad_ipv6 in [
            "https://[::::]",
            "https://[1:2:3:4:5:6:7:8:9]",
            "https://[::1::2]",
        ] {
            assert!(
                validate_origin(bad_ipv6).is_err(),
                "must reject invalid IPv6 origin: {bad_ipv6}"
            );
        }
    }

    #[test]
    fn cli_rejects_reserved_paths_oversized_args_duplicate_targets_and_extra_help() {
        for bad in [
            "CON",
            "dist/NUL.html",
            "dist/COM1/index.html",
            "lpt9.txt",
            "CONIN$",
            "CONOUT$",
            "dist ",
            "dist.",
        ] {
            assert!(
                validate_cli_path("--out", Path::new(bad)).is_err(),
                "must reject reserved/trailing path: {bad:?}"
            );
        }
        assert!(validate_cli_path("--repo", Path::new(".")).is_ok());
        assert!(validate_cli_path("--repo", Path::new("../repo")).is_ok());

        let huge_cmd = "x".repeat(MAX_CLI_ARG_BYTES + 1);
        assert!(parse_args(&[huge_cmd]).is_err());

        assert!(matches!(
            parse_args(&["build".to_owned(), "--help".to_owned()]),
            Ok(Command::Help)
        ));
        assert!(
            parse_args(&[
                "build".to_owned(),
                "--help".to_owned(),
                "--extra".to_owned(),
            ])
            .is_err()
        );
        assert!(
            parse_args(&[
                "check".to_owned(),
                "--verify-target".to_owned(),
                "website".to_owned(),
                "--verify-target".to_owned(),
                "website".to_owned(),
            ])
            .is_err()
        );
        assert!(
            parse_args(&[
                "deploy".to_owned(),
                "--help".to_owned(),
                "--dry-run".to_owned(),
            ])
            .is_err()
        );
    }

    #[test]
    fn scrub_terminal_text_closes_esc_osc_dcs_apc_invisible_secret_bypasses() {
        assert_eq!(
            scrub_terminal_text("\x1b[31merr \x1bSRX-PQC-\u{200B}SK1:esc_inv_canary"),
            "err [REDACTED:K-INV-12]"
        );
        assert_eq!(
            scrub_terminal_text("\x1b[31merr \x1b(BSRX-PQC-\u{200B}SK1:nf_inv_canary"),
            "err [REDACTED:K-INV-12]"
        );
        for sample in [
            "SRX-PQC-\x1b]0;SK1:unterminated_osc_canary",
            "\x1b_SRX-PQC-\x1b[31mSK1:apc_canary\x1b\\",
            "gh\x1bPp_dcs_canary",
        ] {
            let out = scrub_terminal_text(sample);
            assert!(
                !out.contains("canary"),
                "leaked canary for {sample:?}: {out:?}"
            );
        }
        for sample in [
            "\x1b]0;sk_\u{200B}live_osc_canary\x07",
            "\u{009D}0;Bearer\u{200B} c1_osc_bearer_canary\u{009C}",
            "\u{009F}sk_\u{3164}live_c1_apc_canary\u{009C}",
        ] {
            let out = scrub_terminal_text(sample);
            assert!(
                !out.contains("canary") && out.contains("[REDACTED:K-INV-12]"),
                "failed to redact {sample:?}: {out:?}"
            );
        }
        for sample in [
            "sk\x1b[31m_\x1blive_bare_esc_canary",
            "sk\x1b[31m_\x1b[live_bare_csi_canary",
            "sk\x1b[31m_\u{009B}live_c1_csi_canary",
            "-----be\x1b[31mg\x1bin private key-----pem_canary",
            "SRX-PQC-\x1b[31m\x1bSK1:bare_esc_canary",
        ] {
            let out = scrub_terminal_text(sample);
            assert!(
                !out.contains("canary") && out.contains("[REDACTED:K-INV-12]"),
                "failed to redact bare ESC/CSI split {sample:?}: {out:?}"
            );
        }
        assert_eq!(strip_terminal_escapes("\x1b[31mclean\x1b[0m"), "clean");
        assert!(is_windows_reserved_component("COM0"));
        assert!(is_windows_reserved_component("lpt0.txt"));
    }

    #[test]
    fn closes_embedded_escape_and_escaped_chained_bearer_bypasses() {
        for (raw, expected) in [
            ("err: ghp_abc\x1b[31;1mdef999", "err: [REDACTED:K-INV-12]"),
            (
                "err: ghp_abc\u{009B}31;1mdef999",
                "err: [REDACTED:K-INV-12]",
            ),
            (
                "err: Bearer \x1b[31;1mtok_xyz888",
                "err: [REDACTED:K-INV-12]",
            ),
            (
                "err: Bearer \u{009B}31;1mtok_xyz888",
                "err: [REDACTED:K-INV-12]",
            ),
            (
                "err: ghp_abc\x1b]0;title\x07def999",
                "err: [REDACTED:K-INV-12]",
            ),
            (
                "err: ghp_abc\u{009D}0;title\u{009C}def999",
                "err: [REDACTED:K-INV-12]",
            ),
            ("err: ghp_abc\x1b)0def999", "err: [REDACTED:K-INV-12]"),
            (
                "err: ghp_abc\x1b[31;1mdef999; tail",
                "err: [REDACTED:K-INV-12]; tail",
            ),
            ("err: ghp_abc\x1b[31 next", "err: [REDACTED:K-INV-12] next"),
            ("\u{009B}31 sk_live_c1_space", " [REDACTED:K-INV-12]"),
        ] {
            assert_eq!(scrub_terminal_text(raw), expected, "mismatch for {raw:?}");
        }

        for (sample, leak) in [
            (
                "Authorization: Bearer \x1b[31;1mBearer real_secret",
                "real_secret",
            ),
            (
                "Authorization: Bearer \x1b[31;1m-----BEGIN PRIVATE KEY-----\nMIIE\n-----END PRIVATE KEY-----",
                "MIIE",
            ),
        ] {
            let out = scrub_terminal_text(sample);
            assert!(
                out.contains("[REDACTED:K-INV-12]") && !out.contains(leak),
                "leaked {leak:?} in {out:?}"
            );
        }
    }

    #[test]
    fn validate_cli_path_mixed_separators_and_validate_origin_secret_scrubbing() {
        for bad in [
            " repo",
            "repo ",
            "dir/out:ads",
            r"dir\CON",
            r"dir\COM0",
            r"dir\out.\leaf",
            r"dir\sub \leaf",
            r"dir\out:ads",
            r"dir/sub\out",
        ] {
            assert!(
                validate_cli_path("--repo", Path::new(bad)).is_err(),
                "expected rejection for {bad:?}"
            );
        }
        assert!(validate_cli_path("--out", Path::new(r"dir/sub\out")).is_err());
        assert!(validate_cli_path("--repo", Path::new(".")).is_ok());
        assert!(validate_cli_path("--repo", Path::new("../repo")).is_ok());

        let target_err = SiteTarget::parse("\x1b[31mSRX-SECRET:target_canary99")
            .err()
            .map(|e| e.to_string())
            .unwrap_or_default();
        assert!(
            target_err.contains("[REDACTED:K-INV-12]")
                && !target_err.contains("target_canary99")
                && !target_err.contains('\x1b'),
            "SiteTarget::parse leaked secret or escape in {target_err:?}"
        );

        for (bad_origin, leak) in [
            ("https://user:ghp_secret123@example.com", "ghp_secret123"),
            ("ftp://SRX-SECRET:leak999", "leak999"),
            ("https://example.com:ghp_port123", "ghp_port123"),
        ] {
            let err = validate_origin(bad_origin)
                .err()
                .map(|e| e.to_string())
                .unwrap_or_default();
            assert!(
                err.contains("[REDACTED:K-INV-12]") && !err.contains(leak),
                "validate_origin leaked {leak:?} in {err:?}"
            );
        }
    }

    #[test]
    fn closes_nf_escape_final_byte_swallowing_bypasses() {
        for sample in [
            "\x1b(sk_\x1b[31mlive_nf_secret",
            "\x1b(SRX-PQC-\x1b[31mSK1:nf_secret",
            "gh\x1b)0p_nf_mid",
        ] {
            assert_eq!(
                sanitize_terminal_text(sample),
                "[REDACTED:K-INV-12]",
                "mismatch for {sample:?}"
            );
        }
        assert!(
            !sanitize_terminal_text("\x1b]0;\x1b(sk_\x1b[31mlive_osc_nf_secret\x07")
                .contains("nf_")
        );
        assert_eq!(
            sanitize_terminal_text("plain \x1b(Btext\x1b[0m"),
            "plain text"
        );
    }
}
