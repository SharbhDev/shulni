//! Host/SBC-only durable agent kit (`srx-agent` runtime primitives).
//!
//! Explicitly excluded from `#![no_std]` `RP2350` builds (`crates/sn-base`, `crates/sn-sys`).
//! Combines three pure-`std` zero-dependency components:
//! 1. `FASTRIC`-style explicit static FSM table (`AgentFsm`) with `O(1)` stack and fuel cap.
//! 2. `Absurd`-style append-only step journal (`StepJournal`) with `SHA-256` integrity
//!    and mandatory `SN-INV-01` / `K-INV-12` secret guards.
//! 3. `BAML`-style `SAP` error-tolerant structured output parser (`sap_parse_object`).

use crate::inspect;
use crate::sha256::sha256_hex;
use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::path::Path;

/// Maximum recursion depth for [`sap_parse_object`].
pub const MAX_SAP_DEPTH: usize = 32;
/// Maximum raw input length accepted by [`sap_parse_object`] (1 MiB).
pub const MAX_SAP_INPUT_BYTES: usize = 1024 * 1024;
/// Maximum parsed value nodes accepted by [`sap_parse_object`].
pub const MAX_SAP_NODES: usize = 65_536;
const MAX_JOURNAL_BYTES: u64 = 16 * 1024 * 1024;

const FORBIDDEN_SECRET_MARKERS: [&str; 7] = [
    "SRX-PQC-SK1:",
    "Secret<",
    "sk-",
    "ghp_",
    "BEGIN PRIVATE KEY",
    "XWING_SK",
    "Bearer ",
];

/// Explicit static FSM states for host/SBC agent orchestration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FsmState {
    Init,
    RetrieveContext,
    ProposePatch,
    VerifyTier0,
    AwaitHumanApproval,
    Committed,
    Failed,
}

/// Deterministic events accepted by [`AgentFsm`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FsmEvent {
    Start,
    ContextReady,
    PatchProposed,
    CheckPassed,
    ApprovalRequired,
    HumanApproved,
    HumanRejected,
    CheckFailed,
    Abort,
}

/// One static transition table entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TransitionRule {
    pub from: FsmState,
    pub event: FsmEvent,
    pub to: FsmState,
}

/// Static `O(1)` transition table enforcing the human-approval gate.
pub const AGENT_FSM_RULES: &[TransitionRule] = &[
    TransitionRule {
        from: FsmState::Init,
        event: FsmEvent::Start,
        to: FsmState::RetrieveContext,
    },
    TransitionRule {
        from: FsmState::RetrieveContext,
        event: FsmEvent::ContextReady,
        to: FsmState::ProposePatch,
    },
    TransitionRule {
        from: FsmState::ProposePatch,
        event: FsmEvent::PatchProposed,
        to: FsmState::VerifyTier0,
    },
    TransitionRule {
        from: FsmState::VerifyTier0,
        event: FsmEvent::CheckPassed,
        to: FsmState::Committed,
    },
    TransitionRule {
        from: FsmState::VerifyTier0,
        event: FsmEvent::ApprovalRequired,
        to: FsmState::AwaitHumanApproval,
    },
    TransitionRule {
        from: FsmState::VerifyTier0,
        event: FsmEvent::CheckFailed,
        to: FsmState::ProposePatch,
    },
    TransitionRule {
        from: FsmState::AwaitHumanApproval,
        event: FsmEvent::HumanApproved,
        to: FsmState::Committed,
    },
    TransitionRule {
        from: FsmState::AwaitHumanApproval,
        event: FsmEvent::HumanRejected,
        to: FsmState::Failed,
    },
    TransitionRule {
        from: FsmState::RetrieveContext,
        event: FsmEvent::Abort,
        to: FsmState::Failed,
    },
    TransitionRule {
        from: FsmState::ProposePatch,
        event: FsmEvent::Abort,
        to: FsmState::Failed,
    },
    TransitionRule {
        from: FsmState::VerifyTier0,
        event: FsmEvent::Abort,
        to: FsmState::Failed,
    },
    TransitionRule {
        from: FsmState::AwaitHumanApproval,
        event: FsmEvent::Abort,
        to: FsmState::Failed,
    },
];

/// Errors returned by [`AgentFsm::step`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FsmError {
    FuelExhausted,
    HumanApprovalRequired,
    InvalidTransition { from: FsmState, event: FsmEvent },
}

/// Bounded zero-recursion finite state machine for agent loops.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentFsm {
    state: FsmState,
    steps_taken: u32,
    max_steps: u32,
}

impl AgentFsm {
    pub fn new(max_steps: u32) -> Self {
        Self {
            state: FsmState::Init,
            steps_taken: 0,
            max_steps,
        }
    }

    pub fn state(&self) -> FsmState {
        self.state
    }

    pub fn steps_taken(&self) -> u32 {
        self.steps_taken
    }

    /// Advances the FSM using [`AGENT_FSM_RULES`].
    pub fn step(&mut self, event: FsmEvent) -> Result<FsmState, FsmError> {
        if self.steps_taken >= self.max_steps {
            return Err(FsmError::FuelExhausted);
        }
        if self.state == FsmState::AwaitHumanApproval && event == FsmEvent::CheckPassed {
            return Err(FsmError::HumanApprovalRequired);
        }
        let rule = AGENT_FSM_RULES
            .iter()
            .find(|r| r.from == self.state && r.event == event)
            .ok_or(FsmError::InvalidTransition {
                from: self.state,
                event,
            })?;
        self.state = rule.to;
        self.steps_taken = self.steps_taken.saturating_add(1);
        Ok(self.state)
    }
}

/// Errors returned by [`StepJournal`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum JournalError {
    SecretLeakBlocked(String),
    IntegrityMismatch { line: usize },
    MalformedRecord { line: usize, detail: String },
    Io(String),
}

/// One immutable append-only step record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JournalRecord {
    pub seq: u64,
    pub step_key: String,
    pub step_name: String,
    pub output: String,
    pub integrity_sha256: String,
}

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

fn find_bearer_prefix(haystack: &str) -> Option<(usize, usize)> {
    let bytes = haystack.as_bytes();
    if bytes.len() < 7 {
        return None;
    }
    for i in 0..=bytes.len() - 7 {
        if i > 0
            && matches!(
                bytes[i - 1],
                b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'_'
            )
        {
            continue;
        }
        if bytes[i..i + 6].eq_ignore_ascii_case(b"bearer") && matches!(bytes[i + 6], b' ' | b'\t') {
            let mut end = i + 7;
            while matches!(bytes.get(end), Some(b' ' | b'\t')) {
                end += 1;
            }
            return Some((i, end - i));
        }
    }
    None
}

fn is_bearer_word_boundary(raw: &str, cursor: usize) -> bool {
    cursor == 0
        || !matches!(
            raw.as_bytes()[cursor - 1],
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'_'
        )
}

fn match_forbidden_marker(rest: &str, allow_bearer: bool) -> Option<(&'static str, usize)> {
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
    FORBIDDEN_SECRET_MARKERS
        .iter()
        .copied()
        .filter(|marker| *marker != "Bearer ")
        .find(|marker| starts_with_ignore_ascii_case(rest, marker))
        .map(|marker| (marker, marker.len()))
}

fn redact_forbidden_marker_spans(input: &str) -> String {
    const TAG: &str = "[REDACTED:SN-INV-01]";
    let mut out = String::with_capacity(input.len());
    let mut cursor = 0usize;
    while cursor < input.len() {
        let rest = &input[cursor..];
        if let Some((marker, marker_len)) =
            match_forbidden_marker(rest, is_bearer_word_boundary(input, cursor))
        {
            let after = &rest[marker_len..];
            let skip = if marker == "BEGIN PRIVATE KEY" {
                if let Some(end_idx) = find_ignore_ascii_case(after, "END PRIVATE KEY") {
                    marker_len + end_idx + "END PRIVATE KEY".len()
                } else {
                    let nl = after.find('\n').unwrap_or(after.len());
                    marker_len + nl
                }
            } else if marker == "Secret<" {
                let end_rel = after
                    .find(['>', ',', ';', ')', ']', '}', '\'', '"', '\n', '\r', '\t'])
                    .map_or(after.len(), |idx| {
                        if after.as_bytes()[idx] == b'>' {
                            idx + 1
                        } else {
                            idx
                        }
                    });
                marker_len + end_rel
            } else if marker == "Bearer "
                && (find_bearer_prefix(after).is_some_and(|(p, _)| p == 0)
                    || starts_with_ignore_ascii_case(after, "BEGIN PRIVATE KEY")
                    || starts_with_ignore_ascii_case(after, "-----BEGIN "))
            {
                marker_len
            } else {
                let end_rel = after
                    .find(|c: char| {
                        c.is_whitespace()
                            || matches!(
                                c,
                                ',' | ';' | ')' | ']' | '}' | '\'' | '"' | '\n' | '\r' | '\t'
                            )
                    })
                    .unwrap_or(after.len());
                marker_len + end_rel
            };
            out.push_str(TAG);
            cursor += skip;
        } else if let Some(ch) = rest.chars().next() {
            out.push(ch);
            cursor += ch.len_utf8();
        } else {
            break;
        }
    }
    out
}

fn contains_secret_material_plain(text: &str) -> Option<&'static str> {
    if find_bearer_prefix(text).is_some() {
        return Some("Bearer ");
    }
    if let Some(marker) = FORBIDDEN_SECRET_MARKERS
        .iter()
        .copied()
        .filter(|m| *m != "Bearer ")
        .find(|marker| find_ignore_ascii_case(text, marker).is_some())
    {
        return Some(marker);
    }
    if inspect::scrub_secret_text(text) != text {
        return Some("K-INV-12");
    }
    None
}

fn contains_secret_material(text: &str) -> Option<&'static str> {
    if let Some(marker) = contains_secret_material_plain(text) {
        return Some(marker);
    }
    if text.chars().any(|c| {
        (c.is_control() && !matches!(c, '\n' | '\t'))
            || crate::backend_common::is_bidi_or_invisible(c)
    }) {
        for candidate in [
            crate::backend_common::strip_terminal_escapes(text),
            crate::backend_common::strip_terminal_escapes_inner(text, true),
            crate::backend_common::strip_escapes_preserve_body(text),
            crate::backend_common::strip_escapes_preserve_body_inner(text, true),
            crate::backend_common::strip_controls_and_invisibles(text),
        ] {
            if let Some(marker) = contains_secret_material_plain(&candidate) {
                return Some(marker);
            }
        }
    }
    None
}

fn scrub_all_secret_markers(input: &str) -> String {
    let direct = redact_forbidden_marker_spans(&inspect::scrub_secret_text(input));
    if !direct.chars().any(|c| {
        (c.is_control() && !matches!(c, '\n' | '\t'))
            || crate::backend_common::is_bidi_or_invisible(c)
    }) {
        return direct;
    }
    let base_hits = direct.matches("[REDACTED:").count();
    let mut best: Option<(usize, String)> = None;
    for candidate in [
        crate::backend_common::strip_terminal_escapes(&direct),
        crate::backend_common::strip_terminal_escapes_inner(&direct, true),
        crate::backend_common::strip_escapes_preserve_body(&direct),
        crate::backend_common::strip_escapes_preserve_body_inner(&direct, true),
        crate::backend_common::strip_controls_and_invisibles(&direct),
    ] {
        let scrubbed = redact_forbidden_marker_spans(&inspect::scrub_secret_text(&candidate));
        let hits = scrubbed.matches("[REDACTED:").count();
        if scrubbed != candidate
            && hits > base_hits
            && best.as_ref().is_none_or(|(best_hits, _)| hits > *best_hits)
        {
            best = Some((hits, scrubbed));
        }
    }
    best.map_or(direct, |(_, chosen)| chosen)
}

fn is_system_root_symlink(path: &Path) -> bool {
    #[cfg(target_os = "macos")]
    {
        matches!(path.to_str(), Some("/var" | "/tmp" | "/etc"))
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = path;
        false
    }
}

fn check_journal_path_not_symlink(path: &Path) -> Result<(), JournalError> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        for ancestor in parent.ancestors() {
            if ancestor.as_os_str().is_empty() || is_system_root_symlink(ancestor) {
                continue;
            }
            match fs::symlink_metadata(ancestor) {
                Ok(meta) => {
                    if crate::backend_common::is_symlink_or_reparse(&meta)
                        || !meta.file_type().is_dir()
                    {
                        return Err(JournalError::Io(format!(
                            "Journal directory '{}' must be a regular non-symlink directory",
                            ancestor.display()
                        )));
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(e) => {
                    return Err(JournalError::Io(format!(
                        "Failed inspecting journal directory '{}': {e}",
                        ancestor.display()
                    )));
                }
            }
        }
    }
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            if crate::backend_common::is_symlink_or_reparse(&meta) || !meta.file_type().is_file() {
                return Err(JournalError::Io(format!(
                    "Journal path '{}' must be a regular non-symlink file",
                    path.display()
                )));
            }
            Ok(())
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(JournalError::Io(format!(
            "Failed inspecting journal '{}': {e}",
            path.display()
        ))),
    }
}

fn read_regular_journal_capped(path: &Path, max_bytes: u64) -> Result<String, JournalError> {
    check_journal_path_not_symlink(path)?;
    let pre = fs::symlink_metadata(path)
        .map_err(|e| JournalError::Io(format!("Failed inspecting journal: {e}")))?;
    if crate::backend_common::is_symlink_or_reparse(&pre) || !pre.file_type().is_file() {
        return Err(JournalError::Io(
            "Journal path must be a regular non-symlink file".to_owned(),
        ));
    }
    if pre.len() > max_bytes {
        return Err(JournalError::Io(format!(
            "Journal exceeds {max_bytes} byte limit"
        )));
    }
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(crate::unix_open_custom_flags());
    }
    let file = opts
        .open(path)
        .map_err(|e| JournalError::Io(format!("Failed opening journal: {e}")))?;
    let post = file
        .metadata()
        .map_err(|e| JournalError::Io(format!("Failed stating journal: {e}")))?;
    if crate::backend_common::is_symlink_or_reparse(&post) || !post.file_type().is_file() {
        return Err(JournalError::Io(
            "Journal path must be a regular non-symlink file".to_owned(),
        ));
    }
    if post.len() > max_bytes {
        return Err(JournalError::Io(format!(
            "Journal exceeds {max_bytes} byte limit"
        )));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if pre.dev() != post.dev() || pre.ino() != post.ino() {
            return Err(JournalError::Io(
                "Journal changed identity while opening".to_owned(),
            ));
        }
    }
    let mut buf = Vec::new();
    file.take(max_bytes.saturating_add(1))
        .read_to_end(&mut buf)
        .map_err(|e| JournalError::Io(format!("Failed reading journal: {e}")))?;
    if (buf.len() as u64) > max_bytes {
        return Err(JournalError::Io(format!(
            "Journal exceeds {max_bytes} byte limit"
        )));
    }
    String::from_utf8(buf).map_err(|e| JournalError::Io(format!("Journal is not valid UTF-8: {e}")))
}

fn compute_record_hash(seq: u64, step_key: &str, step_name: &str, output: &str) -> String {
    let preimage = format!("{seq}|{step_key}|{step_name}|{output}");
    sha256_hex(preimage.as_bytes())
}

fn decode_hex_u16(bytes: &[u8], pos: &mut usize) -> Result<u16, String> {
    let slice = bytes
        .get(*pos..*pos + 4)
        .ok_or_else(|| "Truncated \\uXXXX escape sequence.".to_owned())?;
    let mut val = 0u16;
    for &b in slice {
        let digit = match b {
            b'0'..=b'9' => u16::from(b - b'0'),
            b'a'..=b'f' => u16::from(b - b'a' + 10),
            b'A'..=b'F' => u16::from(b - b'A' + 10),
            _ => return Err("Invalid hex digit in \\uXXXX escape sequence.".to_owned()),
        };
        val = (val << 4) | digit;
    }
    *pos += 4;
    Ok(val)
}

fn decode_unicode_escape(bytes: &[u8], pos: &mut usize) -> Result<char, String> {
    let first = decode_hex_u16(bytes, pos)?;
    if (0xD800..=0xDBFF).contains(&first) {
        if bytes.get(*pos..*pos + 2) != Some(b"\\u") {
            return Err("Missing low UTF-16 surrogate pair.".to_owned());
        }
        *pos += 2;
        let second = decode_hex_u16(bytes, pos)?;
        if !(0xDC00..=0xDFFF).contains(&second) {
            return Err("Invalid low UTF-16 surrogate.".to_owned());
        }
        char::decode_utf16([first, second])
            .next()
            .ok_or_else(|| "Failed decoding UTF-16 surrogate pair.".to_owned())?
            .map_err(|_| "Invalid UTF-16 surrogate pair.".to_owned())
    } else if (0xDC00..=0xDFFF).contains(&first) {
        Err("Unpaired low UTF-16 surrogate.".to_owned())
    } else {
        char::from_u32(u32::from(first))
            .ok_or_else(|| "Invalid Unicode scalar value in \\uXXXX escape.".to_owned())
    }
}

struct JournalJsonParser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> JournalJsonParser<'a> {
    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn bump(&mut self) -> Option<u8> {
        let b = self.peek()?;
        self.pos += 1;
        Some(b)
    }

    fn skip_ws(&mut self) {
        while let Some(b) = self.peek() {
            if matches!(b, b' ' | b'\t' | b'\r' | b'\n') {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn parse_string(&mut self) -> Result<String, String> {
        if self.bump() != Some(b'"') {
            return Err("expected '\"' to start JSON string".to_owned());
        }
        let mut out = Vec::new();
        while let Some(b) = self.bump() {
            match b {
                b'"' => {
                    return String::from_utf8(out)
                        .map_err(|_| "invalid UTF-8 in JSON string".to_owned());
                }
                b'\\' => {
                    let esc = self
                        .bump()
                        .ok_or_else(|| "truncated JSON escape sequence".to_owned())?;
                    match esc {
                        b'"' => out.push(b'"'),
                        b'\\' => out.push(b'\\'),
                        b'/' => out.push(b'/'),
                        b'b' => out.push(0x08),
                        b'f' => out.push(0x0C),
                        b'n' => out.push(b'\n'),
                        b'r' => out.push(b'\r'),
                        b't' => out.push(b'\t'),
                        b'u' => {
                            let ch = decode_unicode_escape(self.bytes, &mut self.pos)?;
                            let mut buf = [0u8; 4];
                            out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
                        }
                        _ => return Err("unknown JSON escape sequence".to_owned()),
                    }
                }
                0x00..=0x1F => {
                    return Err("unescaped control character in JSON string".to_owned());
                }
                _ => out.push(b),
            }
        }
        Err("unterminated JSON string".to_owned())
    }

    fn parse_u64(&mut self) -> Result<u64, String> {
        let start = self.pos;
        match self.bump() {
            Some(b'0') => {
                if matches!(self.peek(), Some(b'0'..=b'9')) {
                    return Err("leading zero in JSON integer".to_owned());
                }
            }
            Some(b'1'..=b'9') => {
                while matches!(self.peek(), Some(b'0'..=b'9')) {
                    self.pos += 1;
                }
            }
            _ => return Err("expected unsigned JSON integer".to_owned()),
        }
        let slice = self
            .bytes
            .get(start..self.pos)
            .ok_or_else(|| "invalid integer slice".to_owned())?;
        let text = std::str::from_utf8(slice).map_err(|_| "invalid integer encoding".to_owned())?;
        text.parse::<u64>()
            .map_err(|_| "JSON integer exceeds u64 range".to_owned())
    }
}

fn parse_journal_record_line(line: &str) -> Result<JournalRecord, String> {
    let mut parser = JournalJsonParser {
        bytes: line.as_bytes(),
        pos: 0,
    };
    parser.skip_ws();
    if parser.bump() != Some(b'{') {
        return Err("expected '{' at start of journal record".to_owned());
    }
    let mut seq: Option<u64> = None;
    let mut step_key: Option<String> = None;
    let mut step_name: Option<String> = None;
    let mut output: Option<String> = None;
    let mut integrity_sha256: Option<String> = None;

    parser.skip_ws();
    if parser.peek() == Some(b'}') {
        return Err("empty journal record".to_owned());
    }
    loop {
        parser.skip_ws();
        let key = parser.parse_string()?;
        parser.skip_ws();
        if parser.bump() != Some(b':') {
            return Err(format!("expected ':' after key '{key}'"));
        }
        parser.skip_ws();
        match key.as_str() {
            "seq" => {
                if seq.is_some() {
                    return Err("duplicate key 'seq'".to_owned());
                }
                seq = Some(parser.parse_u64()?);
            }
            "step_key" => {
                if step_key.is_some() {
                    return Err("duplicate key 'step_key'".to_owned());
                }
                step_key = Some(parser.parse_string()?);
            }
            "step_name" => {
                if step_name.is_some() {
                    return Err("duplicate key 'step_name'".to_owned());
                }
                step_name = Some(parser.parse_string()?);
            }
            "output" => {
                if output.is_some() {
                    return Err("duplicate key 'output'".to_owned());
                }
                output = Some(parser.parse_string()?);
            }
            "integrity_sha256" => {
                if integrity_sha256.is_some() {
                    return Err("duplicate key 'integrity_sha256'".to_owned());
                }
                integrity_sha256 = Some(parser.parse_string()?);
            }
            _ => return Err(format!("unknown key '{key}'")),
        }
        parser.skip_ws();
        match parser.bump() {
            Some(b',') => continue,
            Some(b'}') => break,
            _ => return Err("expected ',' or '}' in journal record".to_owned()),
        }
    }
    parser.skip_ws();
    if parser.pos != parser.bytes.len() {
        return Err("unexpected trailing data after journal record".to_owned());
    }
    Ok(JournalRecord {
        seq: seq.ok_or_else(|| "missing seq".to_owned())?,
        step_key: step_key.ok_or_else(|| "missing step_key".to_owned())?,
        step_name: step_name.ok_or_else(|| "missing step_name".to_owned())?,
        output: output.ok_or_else(|| "missing output".to_owned())?,
        integrity_sha256: integrity_sha256.ok_or_else(|| "missing integrity_sha256".to_owned())?,
    })
}

/// Append-only idempotent step journal with `SN-INV-01` leak guards.
#[derive(Clone, Debug)]
pub struct StepJournal {
    session_id: String,
    records: Vec<JournalRecord>,
    index: BTreeMap<String, usize>,
}

impl StepJournal {
    pub fn new(session_id: impl Into<String>) -> Self {
        Self {
            session_id: session_id.into(),
            records: Vec::new(),
            index: BTreeMap::new(),
        }
    }

    pub fn records(&self) -> &[JournalRecord] {
        &self.records
    }

    /// Computes the deterministic idempotency key for `(session_id, step_name, input)`.
    pub fn step_key(&self, step_name: &str, input_canonical: &str) -> String {
        let pre = format!("{}:{}:{}", self.session_id, step_name, input_canonical);
        sha256_hex(pre.as_bytes())
    }

    /// Returns a cached output payload for an already-committed step.
    pub fn lookup_cached(&self, step_name: &str, input_canonical: &str) -> Option<&str> {
        let key = self.step_key(step_name, input_canonical);
        let &idx = self.index.get(&key)?;
        self.records.get(idx).map(|r| r.output.as_str())
    }

    /// Records a step, failing closed if raw secret markers appear (`SN-INV-01`).
    pub fn record_step_strict(
        &mut self,
        step_name: &str,
        input_canonical: &str,
        output_payload: &str,
        file_path: Option<&Path>,
    ) -> Result<JournalRecord, JournalError> {
        if let Some(marker) = contains_secret_material(input_canonical)
            .or_else(|| contains_secret_material(output_payload))
            .or_else(|| contains_secret_material(step_name))
        {
            return Err(JournalError::SecretLeakBlocked(format!(
                "Blocked forbidden secret marker '{marker}' before journal write."
            )));
        }
        self.append_inner(step_name, input_canonical, output_payload, file_path)
    }

    /// Records a step after scrubbing all `K-INV-12` / `SN-INV-01` secret markers.
    pub fn record_step_redacted(
        &mut self,
        step_name: &str,
        input_canonical: &str,
        output_payload: &str,
        file_path: Option<&Path>,
    ) -> Result<JournalRecord, JournalError> {
        let safe_name = scrub_all_secret_markers(step_name);
        let safe_input = scrub_all_secret_markers(input_canonical);
        let safe_output = scrub_all_secret_markers(output_payload);
        self.append_inner(&safe_name, &safe_input, &safe_output, file_path)
    }

    fn append_inner(
        &mut self,
        step_name: &str,
        input_canonical: &str,
        output_payload: &str,
        file_path: Option<&Path>,
    ) -> Result<JournalRecord, JournalError> {
        let step_key = self.step_key(step_name, input_canonical);
        if let Some(&existing_idx) = self.index.get(&step_key) {
            return Ok(self.records[existing_idx].clone());
        }
        let seq = u64::try_from(self.records.len()).unwrap_or(u64::MAX);
        let integrity_sha256 = compute_record_hash(seq, &step_key, step_name, output_payload);
        let rec = JournalRecord {
            seq,
            step_key: step_key.clone(),
            step_name: step_name.to_owned(),
            output: output_payload.to_owned(),
            integrity_sha256,
        };
        if let Some(path) = file_path {
            let line = format!(
                "{{\"seq\":{},\"step_key\":\"{}\",\"step_name\":\"{}\",\"output\":\"{}\",\"integrity_sha256\":\"{}\"}}\n",
                rec.seq,
                inspect::json_escape(&rec.step_key),
                inspect::json_escape(&rec.step_name),
                inspect::json_escape(&rec.output),
                inspect::json_escape(&rec.integrity_sha256)
            );
            check_journal_path_not_symlink(path)?;
            let mut opts = OpenOptions::new();
            opts.create(true).append(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                opts.mode(0o600)
                    .custom_flags(crate::unix_open_custom_flags());
            }
            let mut file = opts
                .open(path)
                .map_err(|e| JournalError::Io(format!("Failed opening journal: {e}")))?;
            let meta = file
                .metadata()
                .map_err(|e| JournalError::Io(format!("Failed stating journal: {e}")))?;
            if crate::backend_common::is_symlink_or_reparse(&meta) || !meta.file_type().is_file() {
                return Err(JournalError::Io(
                    "Journal path must be a regular non-symlink file".to_owned(),
                ));
            }
            if meta.len().saturating_add(line.len() as u64) > MAX_JOURNAL_BYTES {
                return Err(JournalError::Io(format!(
                    "Journal exceeds {MAX_JOURNAL_BYTES} byte limit"
                )));
            }
            file.write_all(line.as_bytes())
                .and_then(|()| file.sync_all())
                .map_err(|e| JournalError::Io(format!("Failed writing journal: {e}")))?;
        }
        let idx = self.records.len();
        self.records.push(rec.clone());
        self.index.insert(step_key, idx);
        Ok(rec)
    }

    /// Loads and verifies every JSONL record's `SHA-256` integrity hash.
    pub fn load_journal(session_id: impl Into<String>, path: &Path) -> Result<Self, JournalError> {
        let raw = read_regular_journal_capped(path, MAX_JOURNAL_BYTES)?;
        let mut journal = Self::new(session_id);
        for (line_idx, line) in raw.lines().enumerate() {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let line_no = line_idx + 1;
            let rec = parse_journal_record_line(trimmed).map_err(|detail| {
                JournalError::MalformedRecord {
                    line: line_no,
                    detail,
                }
            })?;
            let expected_seq = u64::try_from(journal.records.len()).unwrap_or(u64::MAX);
            if rec.seq != expected_seq {
                return Err(JournalError::IntegrityMismatch { line: line_no });
            }
            if journal.index.contains_key(&rec.step_key) {
                return Err(JournalError::MalformedRecord {
                    line: line_no,
                    detail: "duplicate step_key".to_owned(),
                });
            }
            let expected = compute_record_hash(rec.seq, &rec.step_key, &rec.step_name, &rec.output);
            if rec.integrity_sha256 != expected {
                return Err(JournalError::IntegrityMismatch { line: line_no });
            }
            let idx = journal.records.len();
            journal.index.insert(rec.step_key.clone(), idx);
            journal.records.push(rec);
        }
        Ok(journal)
    }
}

/// Target field types for `SAP` error-tolerant coercion.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SapType {
    String,
    U64,
    I64,
    Bool,
    StringList,
}

/// Schema entry describing one expected object field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SapFieldSpec {
    pub name: &'static str,
    pub ty: SapType,
    pub required: bool,
}

/// Coerced value emitted by [`sap_parse_object`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SapValue {
    String(String),
    U64(u64),
    I64(i64),
    Bool(bool),
    StringList(Vec<String>),
}

/// Errors emitted by [`sap_parse_object`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SapError {
    NoObjectFound,
    Syntax(String),
    MissingField(&'static str),
    CoercionFailed { field: &'static str, value: String },
}

#[derive(Clone, Debug)]
enum RawSap {
    Null,
    Bool(bool),
    Str(String),
    List(Vec<RawSap>),
    Obj(BTreeMap<String, RawSap>),
}

struct SapParser<'a> {
    bytes: &'a [u8],
    pos: usize,
    nodes: usize,
    max_nodes: usize,
}

impl<'a> SapParser<'a> {
    fn bump_node(&mut self) -> Result<(), String> {
        self.nodes = self.nodes.saturating_add(1);
        if self.nodes > self.max_nodes {
            return Err(format!("SAP node count exceeds {} limit.", self.max_nodes));
        }
        Ok(())
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn bump(&mut self) -> Option<u8> {
        let b = self.peek()?;
        self.pos += 1;
        Some(b)
    }

    fn skip_ws(&mut self) {
        while let Some(b) = self.peek() {
            if matches!(b, b' ' | b'\t' | b'\r' | b'\n') {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn parse_quoted(&mut self, quote: u8) -> Result<String, String> {
        if self.bump() != Some(quote) {
            return Err("Expected quote.".to_owned());
        }
        let mut out = Vec::new();
        while let Some(b) = self.bump() {
            if b == quote {
                return String::from_utf8(out)
                    .map_err(|_| "Invalid UTF-8 in quoted string.".to_owned());
            }
            if b == b'\\' {
                let esc = self
                    .bump()
                    .ok_or_else(|| "Truncated escape sequence.".to_owned())?;
                match esc {
                    b'n' => out.push(b'\n'),
                    b'r' => out.push(b'\r'),
                    b't' => out.push(b'\t'),
                    b'b' => out.push(0x08),
                    b'f' => out.push(0x0C),
                    b'/' => out.push(b'/'),
                    b'"' => out.push(b'"'),
                    b'\'' => out.push(b'\''),
                    b'\\' => out.push(b'\\'),
                    b'u' => {
                        let ch = decode_unicode_escape(self.bytes, &mut self.pos)?;
                        let mut buf = [0u8; 4];
                        out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
                    }
                    other => out.push(other),
                }
            } else {
                out.push(b);
            }
        }
        Err("Unterminated quoted string.".to_owned())
    }

    fn parse_key(&mut self) -> Result<String, String> {
        self.skip_ws();
        match self.peek() {
            Some(b'"') => self.parse_quoted(b'"'),
            Some(b'\'') => self.parse_quoted(b'\''),
            Some(_) => {
                let start = self.pos;
                while let Some(b) = self.peek() {
                    if b.is_ascii_alphanumeric() || b == b'_' || b == b'-' {
                        self.pos += 1;
                    } else {
                        break;
                    }
                }
                if self.pos == start {
                    return Err("Expected object key.".to_owned());
                }
                let slice = self
                    .bytes
                    .get(start..self.pos)
                    .ok_or_else(|| "Invalid key slice.".to_owned())?;
                String::from_utf8(slice.to_vec()).map_err(|_| "Non-UTF-8 key.".to_owned())
            }
            None => Err("Unexpected EOF while parsing key.".to_owned()),
        }
    }

    fn parse_bare(&mut self) -> Result<RawSap, String> {
        self.bump_node()?;
        let start = self.pos;
        while let Some(b) = self.peek() {
            if matches!(b, b',' | b'}' | b']' | b'\r' | b'\n') {
                break;
            }
            self.pos += 1;
        }
        let slice = self
            .bytes
            .get(start..self.pos)
            .ok_or_else(|| "Invalid bare slice.".to_owned())?;
        let text = std::str::from_utf8(slice)
            .map_err(|_| "Invalid UTF-8 in bare value.")?
            .trim();
        if text.is_empty() {
            return Err("Expected bare value.".to_owned());
        }
        match text.to_ascii_lowercase().as_str() {
            "null" | "none" => Ok(RawSap::Null),
            "true" | "yes" => Ok(RawSap::Bool(true)),
            "false" | "no" => Ok(RawSap::Bool(false)),
            _ => Ok(RawSap::Str(text.to_owned())),
        }
    }

    fn parse_value(&mut self, depth: usize) -> Result<RawSap, String> {
        if depth > MAX_SAP_DEPTH {
            return Err("SAP nesting depth exceeded.".to_owned());
        }
        self.skip_ws();
        match self.peek() {
            Some(b'"') => {
                self.bump_node()?;
                Ok(RawSap::Str(self.parse_quoted(b'"')?))
            }
            Some(b'\'') => {
                self.bump_node()?;
                Ok(RawSap::Str(self.parse_quoted(b'\'')?))
            }
            Some(b'[') => self.parse_list(depth + 1),
            Some(b'{') => self.parse_obj(depth + 1),
            Some(_) => self.parse_bare(),
            None => Err("Unexpected EOF while parsing value.".to_owned()),
        }
    }

    fn parse_list(&mut self, depth: usize) -> Result<RawSap, String> {
        self.bump_node()?;
        self.pos += 1;
        let mut items = Vec::new();
        loop {
            self.skip_ws();
            if self.peek() == Some(b']') {
                self.pos += 1;
                return Ok(RawSap::List(items));
            }
            items.push(self.parse_value(depth)?);
            self.skip_ws();
            match self.peek() {
                Some(b',') => {
                    self.pos += 1;
                }
                Some(b']') => {
                    self.pos += 1;
                    return Ok(RawSap::List(items));
                }
                _ => return Err("Expected ',' or ']' in list.".to_owned()),
            }
        }
    }

    fn parse_obj(&mut self, depth: usize) -> Result<RawSap, String> {
        self.bump_node()?;
        self.pos += 1;
        let mut map = BTreeMap::new();
        loop {
            self.skip_ws();
            if self.peek() == Some(b'}') {
                self.pos += 1;
                return Ok(RawSap::Obj(map));
            }
            let key = self.parse_key()?;
            self.skip_ws();
            if self.bump() != Some(b':') {
                return Err(format!("Expected ':' after key '{key}'."));
            }
            let val = self.parse_value(depth)?;
            map.insert(key, val);
            self.skip_ws();
            match self.peek() {
                Some(b',') => {
                    self.pos += 1;
                }
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(RawSap::Obj(map));
                }
                _ => return Err("Expected ',' or '}' in object.".to_owned()),
            }
        }
    }
}

fn extract_object_slice(raw: &str) -> Option<&str> {
    let body = if let Some(fence_start) = raw.find("```") {
        let after = &raw[fence_start + 3..];
        let after_lang = after.find('\n').map_or(after, |nl| &after[nl + 1..]);
        if let Some(fence_end) = after_lang.find("```") {
            &after_lang[..fence_end]
        } else {
            after_lang
        }
    } else {
        raw
    };
    let start = body.find('{')?;
    let end = body.rfind('}')?;
    if end <= start {
        return None;
    }
    body.get(start..=end)
}

fn coerce_value(field: &'static str, ty: SapType, raw: &RawSap) -> Result<SapValue, SapError> {
    match ty {
        SapType::String => match raw {
            RawSap::Str(s) => Ok(SapValue::String(s.clone())),
            RawSap::Bool(b) => Ok(SapValue::String(b.to_string())),
            _ => Err(SapError::CoercionFailed {
                field,
                value: format!("{raw:?}"),
            }),
        },
        SapType::U64 => match raw {
            RawSap::Str(s) => {
                let t = s.trim();
                if t.is_empty() || !t.bytes().all(|b| b.is_ascii_digit()) {
                    return Err(SapError::CoercionFailed {
                        field,
                        value: s.clone(),
                    });
                }
                t.parse::<u64>()
                    .map(SapValue::U64)
                    .map_err(|_| SapError::CoercionFailed {
                        field,
                        value: s.clone(),
                    })
            }
            _ => Err(SapError::CoercionFailed {
                field,
                value: format!("{raw:?}"),
            }),
        },
        SapType::I64 => {
            match raw {
                RawSap::Str(s) => s.trim().parse::<i64>().map(SapValue::I64).map_err(|_| {
                    SapError::CoercionFailed {
                        field,
                        value: s.clone(),
                    }
                }),
                _ => Err(SapError::CoercionFailed {
                    field,
                    value: format!("{raw:?}"),
                }),
            }
        }
        SapType::Bool => match raw {
            RawSap::Bool(b) => Ok(SapValue::Bool(*b)),
            RawSap::Str(s) => match s.trim().to_ascii_lowercase().as_str() {
                "true" | "yes" | "1" => Ok(SapValue::Bool(true)),
                "false" | "no" | "0" => Ok(SapValue::Bool(false)),
                _ => Err(SapError::CoercionFailed {
                    field,
                    value: s.clone(),
                }),
            },
            _ => Err(SapError::CoercionFailed {
                field,
                value: format!("{raw:?}"),
            }),
        },
        SapType::StringList => match raw {
            RawSap::List(items) => {
                let mut out = Vec::with_capacity(items.len());
                for item in items {
                    match item {
                        RawSap::Str(s) => out.push(s.clone()),
                        RawSap::Bool(b) => out.push(b.to_string()),
                        _ => {
                            return Err(SapError::CoercionFailed {
                                field,
                                value: format!("{item:?}"),
                            });
                        }
                    }
                }
                Ok(SapValue::StringList(out))
            }
            RawSap::Str(s) => Ok(SapValue::StringList(vec![s.clone()])),
            _ => Err(SapError::CoercionFailed {
                field,
                value: format!("{raw:?}"),
            }),
        },
    }
}

/// Extracts and coerces a JSON-like object from noisy or markdown-fenced LLM output.
pub fn sap_parse_object(
    raw_llm_output: &str,
    schema: &[SapFieldSpec],
) -> Result<BTreeMap<String, SapValue>, SapError> {
    sap_parse_object_with_max_nodes(raw_llm_output, schema, MAX_SAP_NODES)
}

fn sap_parse_object_with_max_nodes(
    raw_llm_output: &str,
    schema: &[SapFieldSpec],
    max_nodes: usize,
) -> Result<BTreeMap<String, SapValue>, SapError> {
    if raw_llm_output.len() > MAX_SAP_INPUT_BYTES {
        return Err(SapError::Syntax(format!(
            "SAP input exceeds {MAX_SAP_INPUT_BYTES} byte limit."
        )));
    }
    let slice = extract_object_slice(raw_llm_output).ok_or(SapError::NoObjectFound)?;
    let mut parser = SapParser {
        bytes: slice.as_bytes(),
        pos: 0,
        nodes: 0,
        max_nodes,
    };
    let parsed = parser.parse_obj(0).map_err(SapError::Syntax)?;
    let RawSap::Obj(map) = parsed else {
        return Err(SapError::NoObjectFound);
    };

    let mut out = BTreeMap::new();
    for spec in schema {
        match map.get(spec.name) {
            Some(raw_val) if !matches!(raw_val, RawSap::Null) => {
                out.insert(
                    spec.name.to_owned(),
                    coerce_value(spec.name, spec.ty, raw_val)?,
                );
            }
            _ => {
                if spec.required {
                    return Err(SapError::MissingField(spec.name));
                }
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn unique_path(label: &str) -> std::path::PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        std::env::temp_dir().join(format!(
            "srx-sn-agent-kit-{label}-{}-{nanos}.jsonl",
            std::process::id()
        ))
    }

    #[test]
    fn fsm_enforces_transitions_approval_gate_and_fuel() -> Result<(), String> {
        let mut fsm = AgentFsm::new(5);
        assert_eq!(fsm.state(), FsmState::Init);
        assert!(matches!(
            fsm.step(FsmEvent::PatchProposed),
            Err(FsmError::InvalidTransition { .. })
        ));
        assert_eq!(fsm.step(FsmEvent::Start), Ok(FsmState::RetrieveContext));
        assert_eq!(fsm.step(FsmEvent::ContextReady), Ok(FsmState::ProposePatch));
        assert_eq!(fsm.step(FsmEvent::PatchProposed), Ok(FsmState::VerifyTier0));
        assert_eq!(
            fsm.step(FsmEvent::ApprovalRequired),
            Ok(FsmState::AwaitHumanApproval)
        );
        assert_eq!(
            fsm.step(FsmEvent::CheckPassed),
            Err(FsmError::HumanApprovalRequired)
        );
        assert_eq!(fsm.step(FsmEvent::HumanApproved), Ok(FsmState::Committed));
        assert_eq!(fsm.step(FsmEvent::Abort), Err(FsmError::FuelExhausted));
        Ok(())
    }

    #[test]
    fn journal_replays_idempotently_and_blocks_secret_leaks() -> Result<(), String> {
        let path = unique_path("journal");
        let _ = fs::remove_file(&path);
        let mut j = StepJournal::new("sess-1");

        // Strict mode blocks raw secret prefixes before touching disk.
        let blocked =
            j.record_step_strict("emit", "input", "token=SRX-PQC-SK1:deadbeef", Some(&path));
        assert!(matches!(blocked, Err(JournalError::SecretLeakBlocked(_))));
        assert!(!path.exists());

        // Redacted mode scrubs secrets cleanly.
        let r1 = j
            .record_step_redacted("emit", "input", "token=sk-live12345", Some(&path))
            .map_err(|e| format!("{e:?}"))?;
        assert!(!r1.output.contains("sk-"));
        let r2 = j
            .record_step_redacted("emit", "input", "ignored-dup", Some(&path))
            .map_err(|e| format!("{e:?}"))?;
        assert_eq!(r1.integrity_sha256, r2.integrity_sha256);

        let loaded = StepJournal::load_journal("sess-1", &path).map_err(|e| format!("{e:?}"))?;
        assert_eq!(loaded.records().len(), 1);
        assert!(loaded.lookup_cached("emit", "input").is_some());

        let disk_text = fs::read_to_string(&path).map_err(|e| e.to_string())?;
        assert!(!disk_text.contains("SRX-PQC-SK1:"));
        assert!(!disk_text.contains("sk-"));

        let _ = fs::remove_file(&path);
        Ok(())
    }

    #[test]
    fn sap_parses_noisy_fenced_output_and_coerces_types() -> Result<(), String> {
        let schema = [
            SapFieldSpec {
                name: "action",
                ty: SapType::String,
                required: true,
            },
            SapFieldSpec {
                name: "epoch",
                ty: SapType::U64,
                required: true,
            },
            SapFieldSpec {
                name: "approve",
                ty: SapType::Bool,
                required: true,
            },
            SapFieldSpec {
                name: "files",
                ty: SapType::StringList,
                required: true,
            },
        ];
        let noisy = "Sure! Here is the plan:\n```json\n{ action: 'patch', epoch: \"7\", approve: yes, files: 'src/lib.sn', }\n```\nHope this helps.";
        let parsed = sap_parse_object(noisy, &schema).map_err(|e| format!("{e:?}"))?;
        assert_eq!(
            parsed.get("action"),
            Some(&SapValue::String("patch".to_owned()))
        );
        assert_eq!(parsed.get("epoch"), Some(&SapValue::U64(7)));
        assert_eq!(parsed.get("approve"), Some(&SapValue::Bool(true)));
        assert_eq!(
            parsed.get("files"),
            Some(&SapValue::StringList(vec!["src/lib.sn".to_owned()]))
        );

        assert_eq!(
            sap_parse_object("no braces here", &schema),
            Err(SapError::NoObjectFound)
        );
        assert!(matches!(
            sap_parse_object("{ action: 'only_one' }", &schema),
            Err(SapError::MissingField("epoch"))
        ));
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn journal_rejects_symlink_append_and_load() -> Result<(), String> {
        use std::os::unix::fs::symlink;

        let root = std::env::temp_dir().join(format!("srx-sn-journal-sym-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let real_dir = root.join("real");
        let nested_dir = real_dir.join("nested");
        fs::create_dir_all(&nested_dir).map_err(|e| e.to_string())?;
        let target = real_dir.join("target.jsonl");
        let nested_target = nested_dir.join("nested.jsonl");
        let mut seed = StepJournal::new("sess-sym");
        seed.record_step_redacted("seed", "k0", "ok", Some(&target))
            .map_err(|e| format!("{e:?}"))?;
        seed.record_step_redacted("seed-nested", "kn", "ok", Some(&nested_target))
            .map_err(|e| format!("{e:?}"))?;
        let original_target = fs::read_to_string(&target).map_err(|e| e.to_string())?;
        let link_file = real_dir.join("link.jsonl");
        symlink(&target, &link_file).map_err(|e| e.to_string())?;
        let link_dir = root.join("link_dir");
        symlink(&real_dir, &link_dir).map_err(|e| e.to_string())?;

        let mut j = StepJournal::new("sess-sym");
        assert!(matches!(
            j.record_step_redacted("emit", "k1", "ok", Some(&link_file)),
            Err(JournalError::Io(_))
        ));
        assert!(matches!(
            StepJournal::load_journal("sess-sym", &link_file),
            Err(JournalError::Io(_))
        ));
        assert!(matches!(
            j.record_step_redacted("emit", "k2", "ok", Some(&link_dir.join("new.jsonl"))),
            Err(JournalError::Io(_))
        ));
        assert!(matches!(
            StepJournal::load_journal("sess-sym", &link_dir.join("target.jsonl")),
            Err(JournalError::Io(_))
        ));
        assert!(matches!(
            j.record_step_redacted("emit", "k3", "ok", Some(&link_dir.join("nested/new.jsonl"))),
            Err(JournalError::Io(_))
        ));
        assert!(matches!(
            StepJournal::load_journal("sess-sym", &link_dir.join("nested/nested.jsonl")),
            Err(JournalError::Io(_))
        ));
        assert_eq!(
            fs::read_to_string(&target).map_err(|e| e.to_string())?,
            original_target
        );

        let _ = fs::remove_dir_all(&root);
        Ok(())
    }

    #[test]
    fn journal_roundtrips_control_bidi_utf8_and_tag_characters() -> Result<(), String> {
        let path = unique_path("roundtrip-unicode");
        let _ = fs::remove_file(&path);
        let tricky_name = "Sarvex ☠ Jatasra \u{202E}tag";
        let tricky_output =
            "line\x00\x08\x0c\x1b\u{007F}\u{0085}\u{202E}\u{E0001} \"output\":\"spoofed\" शूलिनी";
        let mut j = StepJournal::new("sess-unicode");
        let rec = j
            .record_step_strict(tricky_name, "k-uni", tricky_output, Some(&path))
            .map_err(|e| format!("{e:?}"))?;

        let disk_text = fs::read_to_string(&path).map_err(|e| e.to_string())?;
        assert!(disk_text.contains("\\u001b"));
        assert!(disk_text.contains("\\u007f"));
        assert!(disk_text.contains("\\u202e"));
        assert!(disk_text.contains("\\udb40\\udc01"));
        assert!(!disk_text.contains('\x1b'));
        assert!(!disk_text.contains('\u{202E}'));
        assert!(!disk_text.contains('\u{E0001}'));

        let loaded =
            StepJournal::load_journal("sess-unicode", &path).map_err(|e| format!("{e:?}"))?;
        assert_eq!(loaded.records(), &[rec]);
        let _ = fs::remove_file(&path);
        Ok(())
    }

    #[test]
    fn journal_rejects_malformed_duplicate_key_and_trailing_garbage() {
        let dup = r#"{"seq":0,"step_key":"a","step_name":"b","output":"c","output":"d","integrity_sha256":"e"}"#;
        assert!(parse_journal_record_line(dup).is_err());

        let unknown = r#"{"seq":0,"step_key":"a","step_name":"b","output":"c","extra":"x","integrity_sha256":"e"}"#;
        assert!(parse_journal_record_line(unknown).is_err());

        let trailing =
            r#"{"seq":0,"step_key":"a","step_name":"b","output":"c","integrity_sha256":"e"} junk"#;
        assert!(parse_journal_record_line(trailing).is_err());

        let leading_zero =
            r#"{"seq":01,"step_key":"a","step_name":"b","output":"c","integrity_sha256":"e"}"#;
        assert!(parse_journal_record_line(leading_zero).is_err());

        let unescaped_ctrl = "{\"seq\":0,\"step_key\":\"a\",\"step_name\":\"b\",\"output\":\"x\x1by\",\"integrity_sha256\":\"e\"}";
        assert!(parse_journal_record_line(unescaped_ctrl).is_err());

        let lone_surrogate =
            r#"{"seq":0,"step_key":"a","step_name":"b","output":"\uD800","integrity_sha256":"e"}"#;
        assert!(parse_journal_record_line(lone_surrogate).is_err());
    }

    #[test]
    fn sap_preserves_utf8_unicode_escapes_and_enforces_bounds() -> Result<(), String> {
        let schema = [
            SapFieldSpec {
                name: "author",
                ty: SapType::String,
                required: true,
            },
            SapFieldSpec {
                name: "escaped",
                ty: SapType::String,
                required: true,
            },
        ];
        let raw = r#"{ "author": "Sarvex ☠ Jatasra — शूलिनी", "escaped": "a\u2620b\ud83d\ude80c\bd\fe\/g" }"#;
        let parsed = sap_parse_object(raw, &schema).map_err(|e| format!("{e:?}"))?;
        assert_eq!(
            parsed.get("author"),
            Some(&SapValue::String("Sarvex ☠ Jatasra — शूलिनी".to_owned()))
        );
        assert_eq!(
            parsed.get("escaped"),
            Some(&SapValue::String("a☠b🚀c\u{0008}d\u{000C}e/g".to_owned()))
        );

        let oversized = format!("{{\"author\":\"{}\"}}", "x".repeat(MAX_SAP_INPUT_BYTES));
        assert!(matches!(
            sap_parse_object(&oversized, &schema),
            Err(SapError::Syntax(_))
        ));

        #[cfg(miri)]
        let node_limit = 16usize;
        #[cfg(not(miri))]
        let node_limit = MAX_SAP_NODES;
        let mut many_items = String::from("{\"author\":\"ok\",\"escaped\":\"ok\",\"items\":[");
        for i in 0..=node_limit {
            if i > 0 {
                many_items.push(',');
            }
            many_items.push('0');
        }
        many_items.push_str("]}");
        #[cfg(miri)]
        let many_res = sap_parse_object_with_max_nodes(&many_items, &schema, node_limit);
        #[cfg(not(miri))]
        let many_res = sap_parse_object(&many_items, &schema);
        assert!(matches!(many_res, Err(SapError::Syntax(_))));
        Ok(())
    }

    #[test]
    fn journal_read_enforces_byte_cap() -> Result<(), String> {
        let path =
            std::env::temp_dir().join(format!("srx-sn-journal-cap-{}.jsonl", std::process::id()));
        let _ = fs::remove_file(&path);
        fs::write(&path, "0123456789abcdef").map_err(|e| e.to_string())?;
        assert!(read_regular_journal_capped(&path, 16).is_ok());
        fs::write(&path, "0123456789abcdef0123456789abcdef").map_err(|e| e.to_string())?;
        assert!(read_regular_journal_capped(&path, 16).is_err());
        let _ = fs::remove_file(&path);
        Ok(())
    }

    #[test]
    fn journal_blocks_case_k_inv_and_split_secrets_and_redacts_full_spans() -> Result<(), String> {
        let mut j = StepJournal::new("sess-sec");
        for secret in [
            "srx-pqc-sk1:deadbeef",
            "AKIA1234567890ABCDEF",
            "sk_live_canary42",
            "Bearer eyJhbGciOi",
            "Bearer  tok_a",
            "Bearer\ttok_b",
            "bearer \t tok_c",
            "gh\x1b[31mp_splitsecret99",
            "SRX-\u{200B}PQC-SK1:deadbeef",
        ] {
            assert!(
                matches!(
                    j.record_step_strict("emit", "k", secret, None),
                    Err(JournalError::SecretLeakBlocked(_))
                ),
                "strict journal must block: {secret:?}"
            );
        }

        for sample in ["Bearer  tok_a", "Bearer\ttok_b", "bearer \t tok_c"] {
            let scrubbed = scrub_all_secret_markers(sample);
            assert!(
                scrubbed == "[REDACTED:SN-INV-01]" || scrubbed == "[REDACTED:K-INV-12]",
                "unexpected scrubbed output for {sample:?}: {scrubbed:?}"
            );
        }
        assert_eq!(
            scrub_all_secret_markers("auth_bearer Bearer secret_jwt"),
            "auth_bearer [REDACTED:K-INV-12]"
        );
        assert_eq!(
            scrub_all_secret_markers("tok_cli_bearer Bearer  multi_tok"),
            "tok_cli_bearer [REDACTED:K-INV-12]"
        );
        for (sample, leak) in [
            ("Authorization: Bearer Bearer real_secret", "real_secret"),
            (
                "Authorization: Bearer -----BEGIN PRIVATE KEY-----\nMIIE\n-----END PRIVATE KEY-----",
                "MIIE",
            ),
        ] {
            let s1 = scrub_all_secret_markers(sample);
            assert!(
                !s1.contains(leak) && s1.contains("[REDACTED:"),
                "scrub_all_secret_markers leaked {leak:?} in {s1:?}"
            );
            let s2 = redact_forbidden_marker_spans(sample);
            assert!(
                !s2.contains(leak) && s2.contains("[REDACTED:"),
                "redact_forbidden_marker_spans leaked {leak:?} in {s2:?}"
            );
        }

        let r1 = j
            .record_step_redacted("emit", "k1", "tok=sk-live12345 ok", None)
            .map_err(|e| format!("{e:?}"))?;
        assert!(!r1.output.contains("live12345"));
        assert!(r1.output.contains("[REDACTED:SN-INV-01]"));

        let r2 = j
            .record_step_redacted("emit", "k2", "xwing_sk_deadbeef ok", None)
            .map_err(|e| format!("{e:?}"))?;
        assert!(!r2.output.contains("deadbeef"));

        let r3 = j
            .record_step_redacted("emit", "k3", "SRX-\u{200B}PQC-SK1:hidden99", None)
            .map_err(|e| format!("{e:?}"))?;
        assert!(!r3.output.contains("hidden99"));
        Ok(())
    }

    #[test]
    fn journal_load_rejects_gapped_seq_and_duplicate_step_key() -> Result<(), String> {
        let path_seq = unique_path("bad-seq");
        let k1 = "k1".to_owned();
        let h1 = compute_record_hash(1, &k1, "s", "o");
        let line_seq = format!(
            "{{\"seq\":1,\"step_key\":\"{k1}\",\"step_name\":\"s\",\"output\":\"o\",\"integrity_sha256\":\"{h1}\"}}\n"
        );
        fs::write(&path_seq, line_seq).map_err(|e| e.to_string())?;
        assert!(matches!(
            StepJournal::load_journal("sess", &path_seq),
            Err(JournalError::IntegrityMismatch { line: 1 })
        ));
        let _ = fs::remove_file(&path_seq);

        let path_dup = unique_path("dup-key");
        let h0 = compute_record_hash(0, &k1, "s", "o");
        let h1_dup = compute_record_hash(1, &k1, "s", "o");
        let content = format!(
            "{{\"seq\":0,\"step_key\":\"{k1}\",\"step_name\":\"s\",\"output\":\"o\",\"integrity_sha256\":\"{h0}\"}}\n\
             {{\"seq\":1,\"step_key\":\"{k1}\",\"step_name\":\"s\",\"output\":\"o\",\"integrity_sha256\":\"{h1_dup}\"}}\n"
        );
        fs::write(&path_dup, content).map_err(|e| e.to_string())?;
        assert!(matches!(
            StepJournal::load_journal("sess", &path_dup),
            Err(JournalError::MalformedRecord { line: 2, .. })
        ));
        let _ = fs::remove_file(&path_dup);
        Ok(())
    }

    #[test]
    fn sap_rejects_signed_u64_and_empty_bare_value() {
        let schema = [
            SapFieldSpec {
                name: "action",
                ty: SapType::String,
                required: true,
            },
            SapFieldSpec {
                name: "epoch",
                ty: SapType::U64,
                required: true,
            },
            SapFieldSpec {
                name: "approve",
                ty: SapType::Bool,
                required: true,
            },
            SapFieldSpec {
                name: "files",
                ty: SapType::StringList,
                required: true,
            },
        ];
        assert!(matches!(
            sap_parse_object(
                "{ action: 'ok', epoch: '+7', approve: true, files: 'a.sn' }",
                &schema
            ),
            Err(SapError::CoercionFailed { field: "epoch", .. })
        ));
        assert!(matches!(
            sap_parse_object(
                "{ action: 'ok', epoch: , approve: true, files: 'a.sn' }",
                &schema
            ),
            Err(SapError::Syntax(_))
        ));
    }

    #[test]
    fn secret_markers_catch_malformed_csi_nf_bare_esc_and_cf_splits() {
        for sample in [
            "\x1b[31\nsk_live_csi_newline",
            "SRX-PQC-\x1b(BSK1:nf_secret",
            "\x1b\nsk_live_bare_esc",
            "sk_\u{180B}live_mvs_secret",
            "-----BEGIN \u{1BCA0}PRIVATE KEY-----\nMIIE\n-----END PRIVATE KEY-----",
            "sk\x1b[31m_\x1blive_bare_esc_split",
            "sk\x1b[31m_\x1b[live_bare_csi_split",
            "\x1b]0;Bearer\u{200B} osc_bearer_split\x07",
            "\u{009F}SRX-PQC-\x1b[31mSK1:c1_apc_split\u{009C}",
            "-----be\x1b[31mg\x1bin private key-----MIIE",
        ] {
            assert!(
                contains_secret_material(sample).is_some(),
                "expected secret detection for {sample:?}"
            );
            let scrubbed = scrub_all_secret_markers(sample);
            assert!(
                scrubbed.contains("[REDACTED:"),
                "expected redaction for {sample:?}, got {scrubbed:?}"
            );
            assert!(
                !scrubbed.contains("nf_secret")
                    && !scrubbed.contains("csi_newline")
                    && !scrubbed.contains("bare_esc")
                    && !scrubbed.contains("bare_csi")
                    && !scrubbed.contains("osc_bearer_split")
                    && !scrubbed.contains("c1_apc_split")
                    && !scrubbed.contains("mvs_secret")
                    && !scrubbed.contains("MIIE"),
                "leaked secret in {scrubbed:?} from {sample:?}"
            );
        }
    }
}
