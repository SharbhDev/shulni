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
use std::fmt::Write as _;
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::path::Path;

/// Maximum recursion depth for [`sap_parse_object`].
pub const MAX_SAP_DEPTH: usize = 32;
const MAX_JOURNAL_BYTES: u64 = 16 * 1024 * 1024;

const FORBIDDEN_SECRET_MARKERS: [&str; 6] = [
    "SRX-PQC-SK1:",
    "Secret<",
    "sk-",
    "ghp_",
    "BEGIN PRIVATE KEY",
    "XWING_SK",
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

fn contains_secret_material(text: &str) -> Option<&'static str> {
    FORBIDDEN_SECRET_MARKERS
        .iter()
        .copied()
        .find(|marker| text.contains(marker))
}

fn scrub_all_secret_markers(input: &str) -> String {
    let mut out = inspect::scrub_secret_text(input);
    for marker in FORBIDDEN_SECRET_MARKERS {
        if out.contains(marker) {
            out = out.replace(marker, "[REDACTED:SN-INV-01]");
        }
    }
    out
}

fn check_journal_path_not_symlink(path: &Path) -> Result<(), JournalError> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        match fs::symlink_metadata(parent) {
            Ok(meta) => {
                if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
                    return Err(JournalError::Io(format!(
                        "Journal directory '{}' must be a regular non-symlink directory",
                        parent.display()
                    )));
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => {
                return Err(JournalError::Io(format!(
                    "Failed inspecting journal directory '{}': {e}",
                    parent.display()
                )));
            }
        }
    }
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            if meta.file_type().is_symlink() || !meta.file_type().is_file() {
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
    let pre = fs::symlink_metadata(path)
        .map_err(|e| JournalError::Io(format!("Failed inspecting journal: {e}")))?;
    if pre.file_type().is_symlink() || !pre.file_type().is_file() {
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
        opts.custom_flags(crate::unix_o_nofollow() | crate::unix_o_nonblock());
    }
    let file = opts
        .open(path)
        .map_err(|e| JournalError::Io(format!("Failed opening journal: {e}")))?;
    let post = file
        .metadata()
        .map_err(|e| JournalError::Io(format!("Failed stating journal: {e}")))?;
    if !post.file_type().is_file() {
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

fn json_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out
}

fn extract_json_str(line: &str, key: &str) -> Option<String> {
    let needle = format!("\"{key}\":\"");
    let start = line.find(&needle)? + needle.len();
    let mut out = String::new();
    let mut chars = line[start..].chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next()? {
                '"' => out.push('"'),
                '\\' => out.push('\\'),
                'n' => out.push('\n'),
                'r' => out.push('\r'),
                't' => out.push('\t'),
                other => out.push(other),
            }
        } else if ch == '"' {
            return Some(out);
        } else {
            out.push(ch);
        }
    }
    None
}

fn extract_json_u64(line: &str, key: &str) -> Option<u64> {
    let needle = format!("\"{key}\":");
    let start = line.find(&needle)? + needle.len();
    let digits: String = line[start..]
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    if digits.is_empty() {
        None
    } else {
        digits.parse::<u64>().ok()
    }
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
                json_escape(&rec.step_key),
                json_escape(&rec.step_name),
                json_escape(&rec.output),
                json_escape(&rec.integrity_sha256)
            );
            check_journal_path_not_symlink(path)?;
            let mut opts = OpenOptions::new();
            opts.create(true).append(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                opts.mode(0o600)
                    .custom_flags(crate::unix_o_nofollow() | crate::unix_o_nonblock());
            }
            let mut file = opts
                .open(path)
                .map_err(|e| JournalError::Io(format!("Failed opening journal: {e}")))?;
            let meta = file
                .metadata()
                .map_err(|e| JournalError::Io(format!("Failed stating journal: {e}")))?;
            if !meta.file_type().is_file() {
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
            let seq =
                extract_json_u64(trimmed, "seq").ok_or_else(|| JournalError::MalformedRecord {
                    line: line_no,
                    detail: "missing seq".to_owned(),
                })?;
            let step_key = extract_json_str(trimmed, "step_key").ok_or_else(|| {
                JournalError::MalformedRecord {
                    line: line_no,
                    detail: "missing step_key".to_owned(),
                }
            })?;
            let step_name = extract_json_str(trimmed, "step_name").ok_or_else(|| {
                JournalError::MalformedRecord {
                    line: line_no,
                    detail: "missing step_name".to_owned(),
                }
            })?;
            let output = extract_json_str(trimmed, "output").ok_or_else(|| {
                JournalError::MalformedRecord {
                    line: line_no,
                    detail: "missing output".to_owned(),
                }
            })?;
            let hash = extract_json_str(trimmed, "integrity_sha256").ok_or_else(|| {
                JournalError::MalformedRecord {
                    line: line_no,
                    detail: "missing integrity_sha256".to_owned(),
                }
            })?;
            let expected = compute_record_hash(seq, &step_key, &step_name, &output);
            if hash != expected {
                return Err(JournalError::IntegrityMismatch { line: line_no });
            }
            let idx = journal.records.len();
            journal.index.insert(step_key.clone(), idx);
            journal.records.push(JournalRecord {
                seq,
                step_key,
                step_name,
                output,
                integrity_sha256: hash,
            });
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
}

impl<'a> SapParser<'a> {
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
        let mut out = String::new();
        while let Some(b) = self.bump() {
            if b == quote {
                return Ok(out);
            }
            if b == b'\\' {
                let esc = self
                    .bump()
                    .ok_or_else(|| "Truncated escape sequence.".to_owned())?;
                match esc {
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    b'"' => out.push('"'),
                    b'\'' => out.push('\''),
                    b'\\' => out.push('\\'),
                    other => out.push(other as char),
                }
            } else {
                out.push(b as char);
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
            Some(b'"') => Ok(RawSap::Str(self.parse_quoted(b'"')?)),
            Some(b'\'') => Ok(RawSap::Str(self.parse_quoted(b'\'')?)),
            Some(b'[') => self.parse_list(depth + 1),
            Some(b'{') => self.parse_obj(depth + 1),
            Some(_) => self.parse_bare(),
            None => Err("Unexpected EOF while parsing value.".to_owned()),
        }
    }

    fn parse_list(&mut self, depth: usize) -> Result<RawSap, String> {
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
        SapType::U64 => {
            match raw {
                RawSap::Str(s) => s.trim().parse::<u64>().map(SapValue::U64).map_err(|_| {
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
    let slice = extract_object_slice(raw_llm_output).ok_or(SapError::NoObjectFound)?;
    let mut parser = SapParser {
        bytes: slice.as_bytes(),
        pos: 0,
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
        fs::create_dir_all(&real_dir).map_err(|e| e.to_string())?;
        let target = real_dir.join("target.jsonl");
        fs::write(&target, "keep\n").map_err(|e| e.to_string())?;
        let link_file = real_dir.join("link.jsonl");
        symlink(&target, &link_file).map_err(|e| e.to_string())?;
        let link_dir = root.join("link_dir");
        symlink(&real_dir, &link_dir).map_err(|e| e.to_string())?;

        let mut j = StepJournal::new("sess-sym");
        assert!(
            j.record_step_redacted("emit", "k1", "ok", Some(&link_file))
                .is_err()
        );
        assert!(StepJournal::load_journal("sess-sym", &link_file).is_err());
        assert!(
            j.record_step_redacted("emit", "k2", "ok", Some(&link_dir.join("new.jsonl")))
                .is_err()
        );
        assert!(StepJournal::load_journal("sess-sym", &link_dir.join("target.jsonl")).is_err());
        assert_eq!(
            fs::read_to_string(&target).map_err(|e| e.to_string())?,
            "keep\n"
        );

        let _ = fs::remove_dir_all(&root);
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
}
