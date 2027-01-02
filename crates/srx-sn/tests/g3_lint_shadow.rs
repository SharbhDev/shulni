//! `G3` shadow parity and rollback harness for `srx-lint` (`wave1/lint/rules.sn` + `runtime.c`).

use srx_sn::c11;
use srx_sn::check_source;
use srx_sn::frontend::{format_module, parse_module};
use srx_sn::wasm;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const RULE_CLEAN: u64 = 0;
const RULE_STE001: u64 = 1;
const RULE_STE002_FILLER: u64 = 2;
const RULE_STE002_BANNED: u64 = 3;
const RULE_STE003_ING: u64 = 4;
const RULE_STE004_DESC: u64 = 5;
const RULE_STE005_PROC: u64 = 6;

const SEV_NONE: u64 = 0;
const SEV_ERROR: u64 = 1;
const SEV_WARNING: u64 = 2;

const CONTRACTIONS: &[&str] = &[
    "don't",
    "can't",
    "won't",
    "isn't",
    "aren't",
    "wasn't",
    "weren't",
    "doesn't",
    "didn't",
    "haven't",
    "hasn't",
    "hadn't",
    "wouldn't",
    "couldn't",
    "shouldn't",
    "it's",
    "we're",
    "they're",
    "you're",
    "i'm",
    "that's",
    "there's",
    "here's",
    "what's",
    "let's",
];

const BUILTIN_FILLER_VERBS: &[(&str, &str)] = &[
    ("utilize", "use"),
    ("utilizes", "uses"),
    ("utilized", "used"),
    ("leverage", "use"),
    ("leverages", "uses"),
    ("leveraged", "used"),
    ("ensure", "verify"),
    ("ensures", "verifies"),
    ("facilitate", "help"),
    ("synergize", "combine"),
];

const ING_ALLOWLIST: &[&str] = &[
    "thing",
    "string",
    "ring",
    "king",
    "wing",
    "sing",
    "bring",
    "spring",
    "morning",
    "evening",
    "setting",
    "warning",
    "heading",
    "padding",
    "binding",
    "routing",
    "logging",
    "testing",
    "tooling",
    "hosting",
    "pairing",
    "staging",
    "versioning",
    "encoding",
    "decoding",
    "signing",
    "billing",
    "missing",
    "existing",
    "remaining",
    "following",
    "pending",
    "running",
    "nothing",
    "something",
    "anything",
    "everything",
    "during",
    "using",
    "being",
    "having",
    "going",
    "ceiling",
    "sibling",
    "opening",
    "closing",
    "mapping",
    "listing",
    "scaffolding",
    "monitoring",
    "tracking",
    "building",
    "checking",
    "parsing",
    "pinning",
    "masking",
    "framing",
    "streaming",
    "starting",
    "stopping",
    "reading",
    "writing",
    "waiting",
    "sending",
    "working",
    "blocking",
];

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(tag: &str) -> Result<Self, String> {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or(Duration::ZERO)
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "shulni-g3-lint-{tag}-{}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&path).map_err(|e| e.to_string())?;
        Ok(Self { path })
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn find_c11_cc() -> srx_sn::cc_driver::CcToolchain {
    srx_sn::cc_driver::CcToolchain::detect()
        .ok()
        .flatten()
        .unwrap_or_else(|| srx_sn::cc_driver::CcToolchain {
            bin: if cfg!(windows) {
                "cl.exe".to_owned()
            } else {
                "cc".to_owned()
            },
            driver: if cfg!(windows) {
                srx_sn::cc_driver::CcDriver::MsvcCl
            } else {
                srx_sn::cc_driver::CcDriver::GnuClang
            },
            c_std: srx_sn::cc_driver::CStd::C11,
        })
}

fn has_node() -> bool {
    Command::new("node")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success())
}

fn js_path(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

fn compile_c11(
    dir: &Path,
    include_dir: &Path,
    sources: &[&Path],
    bin_name: &str,
    ubsan: bool,
) -> Result<PathBuf, String> {
    let tc = find_c11_cc();
    let bin = dir.join(format!("{bin_name}{}", tc.exe_suffix()));
    let opts = srx_sn::cc_driver::CompileOpts {
        san: if ubsan && tc.driver != srx_sn::cc_driver::CcDriver::MsvcCl {
            srx_sn::cc_driver::SanMode::Ubsan
        } else {
            srx_sn::cc_driver::SanMode::None
        },
        ..srx_sn::cc_driver::CompileOpts::default()
    };
    let mut cmd = tc.build_command(&[include_dir], sources, &bin, &opts)?;
    cmd.current_dir(dir);
    let build = cmd
        .output()
        .map_err(|e| format!("failed spawning C compiler '{}': {e}", tc.bin))?;
    if !build.status.success() {
        return Err(format!(
            "C11 compile failed:\n{}\n{}",
            String::from_utf8_lossy(&build.stdout),
            String::from_utf8_lossy(&build.stderr)
        ));
    }
    Ok(bin)
}

fn load_and_verify_rules() -> Result<(String, srx_sn::ir::ModuleIr), String> {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let rules_path = manifest_dir.join("../../wave1/lint/rules.sn");
    let tracked_h_path = manifest_dir.join("../../wave1/lint/abi/rules.h");

    let src = fs::read_to_string(&rules_path).map_err(|e| format!("read rules.sn: {e}"))?;
    let ast1 = parse_module("rules.sn", &src).map_err(|e| format!("parse rules.sn: {e:?}"))?;
    let fmt1 = format_module(&ast1);
    assert_eq!(
        fmt1, src,
        "wave1/lint/rules.sn is not canonically formatted"
    );
    let ast2 = parse_module("rules.sn", &fmt1).map_err(|e| format!("reparse rules.sn: {e:?}"))?;
    assert_eq!(fmt1, format_module(&ast2), "formatter not idempotent");

    let ir = check_source("rules.sn", &src).map_err(|e| format!("check rules.sn: {e:?}"))?;
    assert_eq!(ir.functions.len(), 10, "expected 10 wave1 lint functions");
    assert_eq!(
        ir.no_trap_fns,
        ir.functions.len(),
        "all wave1 lint functions must carry @no_trap"
    );

    let c_art = c11::emit_c11(&ir, "rules").map_err(|e| format!("emit_c11 rules: {e:?}"))?;
    assert!(c_art.header_source.contains("#define SRX_ABI_VERSION 1u"));
    let tracked_h =
        fs::read_to_string(&tracked_h_path).map_err(|e| format!("read rules.h: {e}"))?;
    assert_eq!(
        c_art.header_source, tracked_h,
        "tracked wave1/lint/abi/rules.h drifted from emit_c11 output"
    );
    Ok((src, ir))
}

fn ref_sentence_limit(is_procedural: bool) -> u32 {
    if is_procedural { 20 } else { 25 }
}

fn ref_is_word_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'\'' || b == b'-' || b == b'_'
}

fn ref_is_sentence_end(b: u8) -> bool {
    b == b'.' || b == b'!' || b == b'?'
}

fn ref_should_skip_line(in_fence: bool, first_non_ws: u8) -> bool {
    in_fence || first_non_ws == b'#' || first_non_ws == b'|'
}

fn ref_is_procedural_bullet(first_byte: u8, second_byte: u8) -> bool {
    (first_byte == b'-' || first_byte == b'*') && second_byte == b' '
}

fn ref_classify_word(
    is_tn: bool,
    is_contraction: bool,
    filler_idx: u32,
    is_banned: bool,
    is_ing_candidate: bool,
) -> u64 {
    if is_contraction {
        RULE_STE001
    } else if is_banned {
        RULE_STE002_BANNED
    } else if filler_idx > 0 {
        RULE_STE002_FILLER
    } else if is_tn {
        RULE_CLEAN
    } else if is_ing_candidate {
        RULE_STE003_ING
    } else {
        RULE_CLEAN
    }
}

fn ref_classify_sentence(word_count: u32, is_procedural: bool) -> u64 {
    if word_count > ref_sentence_limit(is_procedural) {
        if is_procedural {
            RULE_STE005_PROC
        } else {
            RULE_STE004_DESC
        }
    } else {
        RULE_CLEAN
    }
}

fn ref_rule_severity(rule_code: u64) -> u64 {
    match rule_code {
        RULE_STE001 | RULE_STE002_FILLER | RULE_STE002_BANNED => SEV_ERROR,
        RULE_STE003_ING | RULE_STE004_DESC | RULE_STE005_PROC => SEV_WARNING,
        _ => SEV_NONE,
    }
}

fn ref_should_emit(rule_code: u64, errors_only: bool) -> bool {
    let sev = ref_rule_severity(rule_code);
    if errors_only {
        sev == SEV_ERROR
    } else {
        sev != SEV_NONE
    }
}

fn ref_exit_code(diag_count: u32) -> u32 {
    if diag_count == 0 { 0 } else { 1 }
}

fn ws_bytes_at(s: &[u8], pos: usize) -> usize {
    let b0 = s[pos];
    if matches!(b0, b' ' | b'\t' | b'\n' | b'\r' | 0x0B | 0x0C) {
        return 1;
    }
    if b0 == 0xC2 && pos + 1 < s.len() {
        let b1 = s[pos + 1];
        if b1 == 0x85 || b1 == 0xA0 {
            return 2;
        }
    }
    if b0 == 0xE2 && pos + 2 < s.len() {
        let b1 = s[pos + 1];
        let b2 = s[pos + 2];
        if b1 == 0x80 && ((0x80..=0x8A).contains(&b2) || matches!(b2, 0xA8 | 0xA9 | 0xAF)) {
            return 3;
        }
        if b1 == 0x81 && b2 == 0x9F {
            return 3;
        }
    }
    if b0 == 0xE3 && pos + 2 < s.len() && s[pos + 1] == 0x80 && s[pos + 2] == 0x80 {
        return 3;
    }
    0
}

fn utf8_char_len(b0: u8) -> usize {
    if b0 < 0x80 {
        1
    } else if (b0 & 0xE0) == 0xC0 {
        2
    } else if (b0 & 0xF0) == 0xE0 {
        3
    } else if (b0 & 0xF8) == 0xF0 {
        4
    } else {
        1
    }
}

#[derive(Default)]
struct Glossary {
    technical_names_lower: Vec<String>,
    banned_terms_lower: Vec<String>,
    repls: Vec<(String, String)>,
}

impl Glossary {
    fn find_repl(&self, lower: &str) -> Option<&str> {
        self.repls
            .iter()
            .find(|(f, _)| f.eq_ignore_ascii_case(lower))
            .map(|(_, r)| r.as_str())
    }
}

fn skip_toml_ws_and_comments(bytes: &[u8], mut p: usize) -> usize {
    while p < bytes.len() {
        match bytes[p] {
            b' ' | b'\t' | b'\r' | b'\n' => p += 1,
            b'#' => {
                while p < bytes.len() && bytes[p] != b'\n' {
                    p += 1;
                }
            }
            _ => break,
        }
    }
    p
}

fn parse_toml_string(bytes: &[u8], p: &mut usize) -> Option<String> {
    if *p >= bytes.len() || bytes[*p] != b'"' {
        return None;
    }
    *p += 1;
    let mut out = Vec::new();
    while *p < bytes.len() && bytes[*p] != b'"' {
        let mut ch = bytes[*p];
        *p += 1;
        if ch == b'\\' && *p < bytes.len() {
            let esc = bytes[*p];
            *p += 1;
            ch = match esc {
                b'"' | b'\\' => esc,
                b'n' => b'\n',
                b'r' => b'\r',
                b't' => b'\t',
                other => other,
            };
        }
        out.push(ch);
    }
    if *p >= bytes.len() || bytes[*p] != b'"' {
        return None;
    }
    *p += 1;
    String::from_utf8(out).ok()
}

fn parse_glossary_toml(raw: &str) -> Result<Glossary, String> {
    let bytes = raw.as_bytes();
    let mut p = 0usize;
    let mut g = Glossary::default();
    let mut in_repl = false;
    let mut pending_forbidden: Option<String> = None;
    let mut pending_replacement: Option<String> = None;

    while p < bytes.len() {
        p = skip_toml_ws_and_comments(bytes, p);
        if p >= bytes.len() {
            break;
        }
        if bytes[p] == b'[' {
            if in_repl
                && let (Some(f), Some(r)) = (pending_forbidden.take(), pending_replacement.take())
            {
                g.repls.push((f, r));
            } else {
                pending_forbidden = None;
                pending_replacement = None;
            }
            p += 1;
            if p < bytes.len() && bytes[p] == b'[' {
                let sstart = p + 1;
                let mut send = sstart;
                while send < bytes.len() && bytes[send] != b']' {
                    send += 1;
                }
                in_repl = &bytes[sstart..send] == b"preferred_replacements";
                p = send;
            } else {
                in_repl = false;
            }
            while p < bytes.len() && bytes[p] != b'\n' {
                p += 1;
            }
            continue;
        }
        let kstart = p;
        while p < bytes.len() && !matches!(bytes[p], b'=' | b' ' | b'\t' | b'\n') {
            p += 1;
        }
        let key = &bytes[kstart..p];
        while p < bytes.len() && matches!(bytes[p], b' ' | b'\t') {
            p += 1;
        }
        if p >= bytes.len() || bytes[p] != b'=' {
            while p < bytes.len() && bytes[p] != b'\n' {
                p += 1;
            }
            continue;
        }
        p += 1;
        while p < bytes.len() && matches!(bytes[p], b' ' | b'\t') {
            p += 1;
        }
        if !in_repl && (key == b"technical_names" || key == b"banned_terms") {
            let target = if key == b"technical_names" {
                &mut g.technical_names_lower
            } else {
                &mut g.banned_terms_lower
            };
            if p < bytes.len() && bytes[p] == b'[' {
                p += 1;
                while p < bytes.len() {
                    p = skip_toml_ws_and_comments(bytes, p);
                    if p >= bytes.len() || bytes[p] == b']' {
                        if p < bytes.len() {
                            p += 1;
                        }
                        break;
                    }
                    if bytes[p] == b',' {
                        p += 1;
                        continue;
                    }
                    if bytes[p] == b'"' {
                        let s = parse_toml_string(bytes, &mut p)
                            .ok_or_else(|| "invalid glossary string".to_owned())?;
                        target.push(s.to_ascii_lowercase());
                    } else {
                        return Err("invalid glossary array item".to_owned());
                    }
                }
            }
        } else if in_repl && key == b"forbidden" {
            pending_forbidden = parse_toml_string(bytes, &mut p);
        } else if in_repl && key == b"replacement" {
            pending_replacement = parse_toml_string(bytes, &mut p);
        } else {
            while p < bytes.len() && bytes[p] != b'\n' {
                p += 1;
            }
        }
    }
    if in_repl && let (Some(f), Some(r)) = (pending_forbidden, pending_replacement) {
        g.repls.push((f, r));
    }
    Ok(g)
}

#[derive(Clone)]
struct Diag {
    rule_id: String,
    severity: &'static str,
    rel_path: String,
    start: u64,
    end: u64,
    excerpt: Vec<u8>,
    message: String,
    suggestion: Option<String>,
}

fn severity_str(sev: u64) -> &'static str {
    if sev == SEV_ERROR {
        "Error"
    } else if sev == SEV_WARNING {
        "Warning"
    } else {
        "Note"
    }
}

fn mask_markdown_syntax(line: &[u8]) -> Vec<u8> {
    let mut out = line.to_vec();
    let mut in_tick = false;
    for b in &mut out {
        if *b == b'`' {
            in_tick = !in_tick;
            *b = b' ';
        } else if in_tick {
            *b = b' ';
        }
    }
    let mut i = 0usize;
    while i + 1 < out.len() {
        if out[i] == b']' && out[i + 1] == b'(' {
            let mut j = i + 2;
            let mut depth = 1usize;
            while j < out.len() && depth > 0 {
                if out[j] == b'(' {
                    depth += 1;
                } else if out[j] == b')' {
                    depth -= 1;
                }
                j += 1;
            }
            if depth == 0 {
                for b in &mut out[i + 1..j] {
                    *b = b' ';
                }
                i = j;
                continue;
            }
        }
        i += 1;
    }
    out
}

fn is_ing_candidate(lower: &str) -> bool {
    lower.len() > 5
        && lower.ends_with("ing")
        && lower.bytes().all(|b| b.is_ascii_lowercase())
        && !ING_ALLOWLIST.contains(&lower)
}

fn ref_check_line_words(
    rel_path: &str,
    orig_line: &[u8],
    masked: &[u8],
    line_offset: usize,
    glossary: &Glossary,
    errors_only: bool,
    out: &mut Vec<Diag>,
) {
    let mut idx = 0usize;
    while idx < masked.len() {
        while idx < masked.len() && !ref_is_word_byte(masked[idx]) {
            idx += 1;
        }
        let start = idx;
        while idx < masked.len() && ref_is_word_byte(masked[idx]) {
            idx += 1;
        }
        if start == idx {
            continue;
        }
        let word = String::from_utf8_lossy(&masked[start..idx]).into_owned();
        let lower = word.to_ascii_lowercase();
        let is_tn = glossary.technical_names_lower.iter().any(|t| t == &lower);
        let is_ctr = CONTRACTIONS.contains(&lower.as_str());
        let filler_idx = BUILTIN_FILLER_VERBS
            .iter()
            .position(|(f, _)| *f == lower.as_str())
            .map_or(0u32, |i| (i + 1) as u32);
        let is_ban = glossary.banned_terms_lower.iter().any(|t| t == &lower);
        let is_ing = is_ing_candidate(&lower);
        let rule = ref_classify_word(is_tn, is_ctr, filler_idx, is_ban, is_ing);
        if ref_should_emit(rule, errors_only) {
            let sev = ref_rule_severity(rule);
            let (rule_id, message, suggestion) = if rule == RULE_STE001 {
                (
                    "STE-001",
                    format!("ASD-STE100 forbids contraction '{word}'."),
                    Some("Write the full uncontracted form.".to_owned()),
                )
            } else if rule == RULE_STE002_FILLER {
                let repl = glossary
                    .find_repl(&lower)
                    .unwrap_or(BUILTIN_FILLER_VERBS[(filler_idx - 1) as usize].1);
                (
                    "STE-002",
                    format!("Term '{word}' violates controlled vocabulary."),
                    Some(format!("Use '{repl}'.")),
                )
            } else if rule == RULE_STE002_BANNED {
                let repl = glossary.find_repl(&lower).or_else(|| {
                    (filler_idx > 0).then(|| BUILTIN_FILLER_VERBS[(filler_idx - 1) as usize].1)
                });
                (
                    "STE-002",
                    format!("Glossary bans term '{word}'."),
                    repl.map(|r| format!("Use '{r}'.")),
                )
            } else {
                (
                    "STE-003",
                    format!("Possible progressive -ing verb '{word}' outside Technical Names."),
                    Some("Use simple tense or declare a Technical Name.".to_owned()),
                )
            };
            out.push(Diag {
                rule_id: rule_id.to_owned(),
                severity: severity_str(sev),
                rel_path: rel_path.to_owned(),
                start: (line_offset + start) as u64,
                end: (line_offset + idx) as u64,
                excerpt: orig_line[start..idx].to_vec(),
                message,
                suggestion,
            });
        }
    }
}

fn count_sentence_words(s: &[u8]) -> u32 {
    let mut i = 0usize;
    let mut count = 0u32;
    while i < s.len() {
        let mut ws = ws_bytes_at(s, i);
        while i < s.len() && ws > 0 {
            i += ws;
            ws = if i < s.len() { ws_bytes_at(s, i) } else { 0 };
        }
        if i >= s.len() {
            break;
        }
        let mut has_alnum = false;
        while i < s.len() && ws_bytes_at(s, i) == 0 {
            if s[i].is_ascii_alphanumeric() {
                has_alnum = true;
            }
            i += utf8_char_len(s[i]);
        }
        if has_alnum {
            count += 1;
        }
    }
    count
}

fn ref_check_sentence_lengths(
    rel_path: &str,
    orig_line: &[u8],
    masked: &[u8],
    line_offset: usize,
    is_procedural: bool,
    errors_only: bool,
    out: &mut Vec<Diag>,
) {
    let mut start = 0usize;
    let mut idx = 0usize;
    while idx < masked.len() {
        let clen = utf8_char_len(masked[idx]);
        let end = (idx + clen).min(masked.len());
        let is_end = clen == 1 && ref_is_sentence_end(masked[idx]);
        if is_end || end == masked.len() {
            let mut ts = start;
            let mut te = end;
            while ts < te && matches!(masked[ts], b' ' | b'\t' | b'\r' | b'\n') {
                ts += 1;
            }
            while te > ts && matches!(masked[te - 1], b' ' | b'\t' | b'\r' | b'\n') {
                te -= 1;
            }
            if ts < te {
                let words = count_sentence_words(&masked[ts..te]);
                let rule = ref_classify_sentence(words, is_procedural);
                if ref_should_emit(rule, errors_only) {
                    let limit = ref_sentence_limit(is_procedural);
                    let sev = ref_rule_severity(rule);
                    out.push(Diag {
                        rule_id: if rule == RULE_STE005_PROC {
                            "STE-005"
                        } else {
                            "STE-004"
                        }
                        .to_owned(),
                        severity: severity_str(sev),
                        rel_path: rel_path.to_owned(),
                        start: (line_offset + ts) as u64,
                        end: (line_offset + te) as u64,
                        excerpt: orig_line[ts..te].to_vec(),
                        message: format!("Sentence has {words} words (limit: {limit})."),
                        suggestion: Some("Split into shorter active-voice sentences.".to_owned()),
                    });
                }
            }
            start = end;
        }
        idx = end;
    }
}

fn ref_lint_buffer(
    rel_path: &str,
    content: &[u8],
    glossary: &Glossary,
    errors_only: bool,
    out: &mut Vec<Diag>,
) {
    let mut in_fence = false;
    let mut pos = 0usize;
    loop {
        let rest = &content[pos..];
        let nl = rest.iter().position(|&b| b == b'\n');
        let line_len = nl.unwrap_or(rest.len());
        let line = &rest[..line_len];
        let mut trim_pos = 0usize;
        while trim_pos < line_len {
            let ws = ws_bytes_at(line, trim_pos);
            if ws == 0 {
                break;
            }
            trim_pos += ws;
        }
        if trim_pos + 3 <= line_len
            && (&line[trim_pos..trim_pos + 3] == b"```" || &line[trim_pos..trim_pos + 3] == b"~~~")
        {
            in_fence = !in_fence;
        } else {
            let first = line.get(trim_pos).copied().unwrap_or(0);
            if !ref_should_skip_line(in_fence, first) {
                let second = line.get(trim_pos + 1).copied().unwrap_or(0);
                let is_proc = ref_is_procedural_bullet(first, second);
                let masked = mask_markdown_syntax(line);
                ref_check_line_words(rel_path, line, &masked, pos, glossary, errors_only, out);
                if is_proc && trim_pos + 2 <= line_len {
                    let skip = trim_pos + 2;
                    ref_check_sentence_lengths(
                        rel_path,
                        &line[skip..],
                        &masked[skip..],
                        pos + skip,
                        is_proc,
                        errors_only,
                        out,
                    );
                } else {
                    ref_check_sentence_lengths(
                        rel_path,
                        line,
                        &masked,
                        pos,
                        is_proc,
                        errors_only,
                        out,
                    );
                }
            }
        }
        match nl {
            Some(_) => pos += line_len + 1,
            None => break,
        }
    }
}

fn push_json_escaped(out: &mut Vec<u8>, s: &[u8]) {
    out.push(b'"');
    for &c in s {
        match c {
            b'"' => out.extend_from_slice(b"\\\""),
            b'\\' => out.extend_from_slice(b"\\\\"),
            0x08 => out.extend_from_slice(b"\\b"),
            0x0C => out.extend_from_slice(b"\\f"),
            b'\n' => out.extend_from_slice(b"\\n"),
            b'\r' => out.extend_from_slice(b"\\r"),
            b'\t' => out.extend_from_slice(b"\\t"),
            0x00..=0x1F => out.extend_from_slice(format!("\\u{c:04x}").as_bytes()),
            other => out.push(other),
        }
    }
    out.push(b'"');
}

fn ref_run_lint(
    files: &[String],
    glossary: &Glossary,
    json: bool,
    errors_only: bool,
) -> Result<(Vec<u8>, i32), String> {
    let mut seen: Vec<String> = Vec::new();
    let mut diags: Vec<Diag> = Vec::new();
    for file in files {
        if seen.contains(file) {
            continue;
        }
        seen.push(file.clone());
        let bytes = fs::read(file).map_err(|e| format!("read {file}: {e}"))?;
        ref_lint_buffer(file, &bytes, glossary, errors_only, &mut diags);
    }
    if diags.len() > 1 {
        diags.sort_by(|a, b| {
            a.rel_path
                .as_bytes()
                .cmp(b.rel_path.as_bytes())
                .then_with(|| a.start.cmp(&b.start))
                .then_with(|| a.end.cmp(&b.end))
                .then_with(|| a.rule_id.as_bytes().cmp(b.rule_id.as_bytes()))
                .then_with(|| a.message.as_bytes().cmp(b.message.as_bytes()))
        });
    }
    let mut out = Vec::new();
    if json {
        if diags.is_empty() {
            out.extend_from_slice(b"[]\n");
        } else {
            out.extend_from_slice(b"[\n");
            for (i, d) in diags.iter().enumerate() {
                out.extend_from_slice(b"  {\n    \"rule_id\": ");
                push_json_escaped(&mut out, d.rule_id.as_bytes());
                out.extend_from_slice(b",\n    \"severity\": ");
                push_json_escaped(&mut out, d.severity.as_bytes());
                out.extend_from_slice(b",\n    \"rel_path\": ");
                push_json_escaped(&mut out, d.rel_path.as_bytes());
                out.extend_from_slice(format!(",\n    \"start\": {},\n", d.start).as_bytes());
                out.extend_from_slice(format!("    \"end\": {},\n", d.end).as_bytes());
                out.extend_from_slice(b"    \"excerpt\": ");
                push_json_escaped(&mut out, &d.excerpt);
                out.extend_from_slice(b",\n    \"message\": ");
                push_json_escaped(&mut out, d.message.as_bytes());
                out.extend_from_slice(b",\n    \"suggestion\": ");
                if let Some(s) = &d.suggestion {
                    push_json_escaped(&mut out, s.as_bytes());
                    out.push(b'\n');
                } else {
                    out.extend_from_slice(b"null\n");
                }
                if i + 1 < diags.len() {
                    out.extend_from_slice(b"  },\n");
                } else {
                    out.extend_from_slice(b"  }\n");
                }
            }
            out.extend_from_slice(b"]\n");
        }
    } else {
        for d in &diags {
            out.extend_from_slice(
                format!(
                    "{}:{}:{} [{}] {}\n",
                    d.rel_path, d.start, d.end, d.rule_id, d.message
                )
                .as_bytes(),
            );
        }
    }
    Ok((out, ref_exit_code(diags.len() as u32) as i32))
}

fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a_2f98,
        0x7137_4491,
        0xb5c0_fbcf,
        0xe9b5_dba5,
        0x3956_c25b,
        0x59f1_11f1,
        0x923f_82a4,
        0xab1c_5ed5,
        0xd807_aa98,
        0x1283_5b01,
        0x2431_85be,
        0x550c_7dc3,
        0x72be_5d74,
        0x80de_b1fe,
        0x9bdc_06a7,
        0xc19b_f174,
        0xe49b_69c1,
        0xefbe_4786,
        0x0fc1_9dc6,
        0x240c_a1cc,
        0x2de9_2c6f,
        0x4a74_84aa,
        0x5cb0_a9dc,
        0x76f9_88da,
        0x983e_5152,
        0xa831_c66d,
        0xb003_27c8,
        0xbf59_7fc7,
        0xc6e0_0bf3,
        0xd5a7_9147,
        0x06ca_6351,
        0x1429_2967,
        0x27b7_0a85,
        0x2e1b_2138,
        0x4d2c_6dfc,
        0x5338_0d13,
        0x650a_7354,
        0x766a_0abb,
        0x81c2_c92e,
        0x9272_2c85,
        0xa2bf_e8a1,
        0xa81a_664b,
        0xc24b_8b70,
        0xc76c_51a3,
        0xd192_e819,
        0xd699_0624,
        0xf40e_3585,
        0x106a_a070,
        0x19a4_c116,
        0x1e37_6c08,
        0x2748_774c,
        0x34b0_bcb5,
        0x391c_0cb3,
        0x4ed8_aa4a,
        0x5b9c_ca4f,
        0x682e_6ff3,
        0x748f_82ee,
        0x78a5_636f,
        0x84c8_7814,
        0x8cc7_0208,
        0x90be_fffa,
        0xa450_6ceb,
        0xbef9_a3f7,
        0xc671_78f2,
    ];
    let mut state: [u32; 8] = [
        0x6a09_e667,
        0xbb67_ae85,
        0x3c6e_f372,
        0xa54f_f53a,
        0x510e_527f,
        0x9b05_688c,
        0x1f83_d9ab,
        0x5be0_cd19,
    ];
    let mut padded = data.to_vec();
    let bit_len = (data.len() as u64) * 8;
    padded.push(0x80);
    while (padded.len() % 64) != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in padded.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = state;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        state[0] = state[0].wrapping_add(a);
        state[1] = state[1].wrapping_add(b);
        state[2] = state[2].wrapping_add(c);
        state[3] = state[3].wrapping_add(d);
        state[4] = state[4].wrapping_add(e);
        state[5] = state[5].wrapping_add(f);
        state[6] = state[6].wrapping_add(g);
        state[7] = state[7].wrapping_add(h);
    }
    let mut hex = String::with_capacity(64);
    for word in state {
        hex.push_str(&format!("{word:08x}"));
    }
    hex
}

fn collect_markdown_files(root: &Path, out: &mut Vec<String>) -> Result<(), String> {
    let entries = fs::read_dir(root).map_err(|e| format!("read_dir {}: {e}", root.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| e.to_string())?;
        let path = entry.path();
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if path.is_dir() {
            if matches!(name_str.as_ref(), "target" | ".git" | "node_modules") {
                continue;
            }
            collect_markdown_files(&path, out)?;
        } else if path.extension().is_some_and(|e| e == "md") {
            out.push(path.to_string_lossy().into_owned());
        }
    }
    Ok(())
}

fn build_lint_canary(tmp: &TempDir) -> Result<(PathBuf, srx_sn::ir::ModuleIr), String> {
    let (_src, ir) = load_and_verify_rules()?;
    let c_art = c11::emit_c11(&ir, "rules").map_err(|e| format!("emit_c11 rules: {e:?}"))?;
    let out_dir = tmp.path.join("out");
    let abi_dir = tmp.path.join("abi");
    c11::write_artifacts(&c_art, &out_dir, &abi_dir, "rules")?;
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let runtime_c = manifest_dir.join("../../wave1/lint/runtime.c");
    let rules_c = out_dir.join("rules.c");
    let bin = compile_c11(
        &out_dir,
        &abi_dir,
        &[&rules_c, &runtime_c],
        "srx-lint-sn",
        true,
    )?;
    Ok((bin, ir))
}

fn assert_byte_identical(label: &str, got: &[u8], want: &[u8]) {
    if got != want {
        let g = String::from_utf8_lossy(got);
        let w = String::from_utf8_lossy(want);
        let first_diff = got
            .iter()
            .zip(want.iter())
            .position(|(a, b)| a != b)
            .unwrap_or_else(|| got.len().min(want.len()));
        panic!(
            "{label}: stdout mismatch at byte {first_diff} (got len={}, want len={})\n--- GOT (around diff) ---\n{}\n--- WANT (around diff) ---\n{}",
            got.len(),
            want.len(),
            g.get(first_diff.saturating_sub(80)..(first_diff + 160).min(g.len()))
                .unwrap_or(&g),
            w.get(first_diff.saturating_sub(80)..(first_diff + 160).min(w.len()))
                .unwrap_or(&w),
        );
    }
}

#[test]
fn g3_wave1_rules_c11_vs_wasm_exhaustive_parity() -> Result<(), String> {
    let (_src, ir) = load_and_verify_rules()?;
    let tmp = TempDir::new("rules-parity")?;
    let out_dir = tmp.path.join("out");
    let abi_dir = tmp.path.join("abi");
    let c_art = c11::emit_c11(&ir, "rules").map_err(|e| format!("emit_c11: {e:?}"))?;
    let w_art = wasm::emit_wasm(&ir, "rules").map_err(|e| format!("emit_wasm: {e:?}"))?;
    c11::write_artifacts(&c_art, &out_dir, &abi_dir, "rules")?;
    wasm::write_wasm_artifacts(&w_art, &out_dir, "rules")?;

    let mut expected = Vec::<String>::new();
    let mut c_body = String::from(
        "#include <stdio.h>\n#include <stdint.h>\n#include \"rules.h\"\nint main(void) {\n",
    );
    let mut js_body = format!(
        "const fs = require('fs');\n\
         const bytes = fs.readFileSync('{}');\n\
         if (!WebAssembly.validate(bytes)) throw new Error('invalid rules.wasm');\n\
         const e = new WebAssembly.Instance(new WebAssembly.Module(bytes)).exports;\n\
         const out = [];\n",
        js_path(&out_dir.join("rules.wasm"))
    );

    // Explicit regression assertions on ste_is_procedural_bullet precedence.
    assert!(!ref_is_procedural_bullet(b'-', b'-'));
    assert!(ref_is_procedural_bullet(b'-', b' '));
    assert!(!ref_is_procedural_bullet(b'*', b'*'));
    assert!(ref_is_procedural_bullet(b'*', b' '));

    for proc_flag in [false, true] {
        let p = u8::from(proc_flag);
        expected.push(ref_sentence_limit(proc_flag).to_string());
        c_body.push_str(&format!(
            "    printf(\"%llu\\n\", (unsigned long long)sn_ste_sentence_limit({p}u));\n"
        ));
        js_body.push_str(&format!(
            "out.push(BigInt(e.ste_sentence_limit({p})).toString());\n"
        ));
    }
    for b in 0u8..=255 {
        expected.push(u64::from(ref_is_word_byte(b)).to_string());
        c_body.push_str(&format!(
            "    printf(\"%llu\\n\", (unsigned long long)sn_ste_is_word_byte({b}u));\n"
        ));
        js_body.push_str(&format!(
            "out.push(BigInt(e.ste_is_word_byte({b})).toString());\n"
        ));
    }
    for b in 0u8..=255 {
        expected.push(u64::from(ref_is_sentence_end(b)).to_string());
        c_body.push_str(&format!(
            "    printf(\"%llu\\n\", (unsigned long long)sn_ste_is_sentence_end({b}u));\n"
        ));
        js_body.push_str(&format!(
            "out.push(BigInt(e.ste_is_sentence_end({b})).toString());\n"
        ));
    }
    for in_fence in [false, true] {
        let f = u8::from(in_fence);
        for b in [0u8, b'#', b'|', b'-', b'a'] {
            expected.push(u64::from(ref_should_skip_line(in_fence, b)).to_string());
            c_body.push_str(&format!("    printf(\"%llu\\n\", (unsigned long long)sn_ste_should_skip_line({f}u, {b}u));\n"));
            js_body.push_str(&format!(
                "out.push(BigInt(e.ste_should_skip_line({f}, {b})).toString());\n"
            ));
        }
    }
    for first in *b"-*+a" {
        for second in [b' ', b'-', b'*', b'a', 0u8] {
            expected.push(u64::from(ref_is_procedural_bullet(first, second)).to_string());
            c_body.push_str(&format!("    printf(\"%llu\\n\", (unsigned long long)sn_ste_is_procedural_bullet({first}u, {second}u));\n"));
            js_body.push_str(&format!(
                "out.push(BigInt(e.ste_is_procedural_bullet({first}, {second})).toString());\n"
            ));
        }
    }
    for is_tn in [false, true] {
        for is_ctr in [false, true] {
            for filler_idx in [0u32, 1, 2] {
                for is_ban in [false, true] {
                    for is_ing in [false, true] {
                        let (tn, ctr, ban, ing) = (
                            u8::from(is_tn),
                            u8::from(is_ctr),
                            u8::from(is_ban),
                            u8::from(is_ing),
                        );
                        expected.push(
                            ref_classify_word(is_tn, is_ctr, filler_idx, is_ban, is_ing)
                                .to_string(),
                        );
                        c_body.push_str(&format!(
                            "    printf(\"%llu\\n\", (unsigned long long)sn_ste_classify_word({tn}u, {ctr}u, {filler_idx}u, {ban}u, {ing}u));\n"
                        ));
                        js_body.push_str(&format!(
                            "out.push(BigInt(e.ste_classify_word({tn}, {ctr}, {filler_idx}, {ban}, {ing})).toString());\n"
                        ));
                    }
                }
            }
        }
    }
    for words in 0u32..=30 {
        for proc_flag in [false, true] {
            let p = u8::from(proc_flag);
            expected.push(ref_classify_sentence(words, proc_flag).to_string());
            c_body.push_str(&format!("    printf(\"%llu\\n\", (unsigned long long)sn_ste_classify_sentence({words}u, {p}u));\n"));
            js_body.push_str(&format!(
                "out.push(BigInt(e.ste_classify_sentence({words}, {p})).toString());\n"
            ));
        }
    }
    for code in 0u64..=8 {
        expected.push(ref_rule_severity(code).to_string());
        c_body.push_str(&format!(
            "    printf(\"%llu\\n\", (unsigned long long)sn_ste_rule_severity({code}ull));\n"
        ));
        js_body.push_str(&format!(
            "out.push(BigInt(e.ste_rule_severity({code}n)).toString());\n"
        ));
    }
    for code in 0u64..=8 {
        for errors_only in [false, true] {
            let eo = u8::from(errors_only);
            expected.push(u64::from(ref_should_emit(code, errors_only)).to_string());
            c_body.push_str(&format!("    printf(\"%llu\\n\", (unsigned long long)sn_ste_should_emit({code}ull, {eo}u));\n"));
            js_body.push_str(&format!(
                "out.push(BigInt(e.ste_should_emit({code}n, {eo})).toString());\n"
            ));
        }
    }
    for count in [0u32, 1, 2, 100] {
        expected.push(ref_exit_code(count).to_string());
        c_body.push_str(&format!(
            "    printf(\"%llu\\n\", (unsigned long long)sn_ste_exit_code({count}u));\n"
        ));
        js_body.push_str(&format!(
            "out.push(BigInt(e.ste_exit_code({count})).toString());\n"
        ));
    }

    c_body.push_str("    return 0;\n}\n");
    js_body.push_str("process.stdout.write(out.join('\\n') + '\\n');\n");

    let drv_c = out_dir.join("drv_rules.c");
    let rules_c = out_dir.join("rules.c");
    fs::write(&drv_c, c_body).map_err(|e| e.to_string())?;
    let bin = compile_c11(
        &out_dir,
        &abi_dir,
        &[&rules_c, &drv_c],
        "rules_parity",
        true,
    )?;
    let c_res = Command::new(&bin).output().map_err(|e| e.to_string())?;
    assert!(
        c_res.status.success(),
        "C11 rules parity failed: {}",
        String::from_utf8_lossy(&c_res.stderr)
    );
    let c_lines: Vec<String> = String::from_utf8_lossy(&c_res.stdout)
        .lines()
        .map(str::to_owned)
        .collect();
    assert_eq!(c_lines, expected, "C11 vs Rust reference rules mismatch");

    if has_node() {
        let drv_js = out_dir.join("drv_rules.js");
        fs::write(&drv_js, js_body).map_err(|e| e.to_string())?;
        let w_res = Command::new("node")
            .arg(&drv_js)
            .output()
            .map_err(|e| e.to_string())?;
        assert!(
            w_res.status.success(),
            "WASM rules parity failed: {}",
            String::from_utf8_lossy(&w_res.stderr)
        );
        let w_lines: Vec<String> = String::from_utf8_lossy(&w_res.stdout)
            .lines()
            .map(str::to_owned)
            .collect();
        assert_eq!(w_lines, expected, "WASM vs Rust reference rules mismatch");
    }
    Ok(())
}

#[test]
fn g3_srx_lint_shadow_byte_identical_across_repo_corpus_and_edge_cases() -> Result<(), String> {
    let tmp = TempDir::new("shadow-corpus")?;
    let (bin, _ir) = build_lint_canary(&tmp)?;

    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let repo_root = manifest_dir
        .parent()
        .and_then(|p| p.parent())
        .ok_or("failed locating repo root")?;
    let mut md_files = Vec::new();
    collect_markdown_files(repo_root, &mut md_files)?;
    md_files.sort();
    assert!(
        md_files.len() >= 100,
        "expected >= 100 repo markdown files, got {}",
        md_files.len()
    );

    let empty_glossary = Glossary::default();
    // Partition the repo corpus into argv-safe batches so Windows CreateProcessW
    // (32,767-char command-line cap) never fails with os error 206 as docs grow.
    const MAX_CORPUS_ARGV_BYTES: usize = 16_000;
    let mut batches: Vec<Vec<String>> = Vec::new();
    let mut current: Vec<String> = Vec::new();
    let mut current_bytes = 0usize;
    for path in &md_files {
        let arg_cost = path.len() + 3;
        if !current.is_empty() && current_bytes + arg_cost > MAX_CORPUS_ARGV_BYTES {
            batches.push(std::mem::take(&mut current));
            current_bytes = 0;
        }
        current_bytes += arg_cost;
        current.push(path.clone());
    }
    if !current.is_empty() {
        batches.push(current);
    }
    // Test duplicate file path deduplication inside the first batch.
    if let Some(first_batch) = batches.first_mut()
        && let Some(first_file) = first_batch.first().cloned()
    {
        first_batch.push(first_file);
    }

    for (label, extra_flags, json, errors_only) in [
        ("corpus-plain", &[][..], false, false),
        ("corpus-json", &["--json"][..], true, false),
        ("corpus-errors-only", &["--errors-only"][..], false, true),
    ] {
        for (batch_idx, batch) in batches.iter().enumerate() {
            let batch_label = format!("{label}[{batch_idx}]");
            let mut cmd = Command::new(&bin);
            cmd.args(extra_flags).arg("--").args(batch);
            let got = cmd
                .output()
                .map_err(|e| format!("{batch_label} run: {e}"))?;
            let (want_out, want_code) = ref_run_lint(batch, &empty_glossary, json, errors_only)?;
            assert_eq!(
                got.status.code(),
                Some(want_code),
                "{batch_label}: exit code mismatch (stderr={})",
                String::from_utf8_lossy(&got.stderr)
            );
            assert_byte_identical(&batch_label, &got.stdout, &want_out);
        }
    }

    // Adversarial edge-case suite.
    let edge_md = tmp.path.join("edge.md");
    let edge_content = "\
# Heading with don't utilize compiling
| Table | with don't |
---
--flag stays intact with twenty one two three four five six seven eight nine ten eleven twelve thirteen fourteen fifteen sixteen seventeen eighteen nineteen twenty.
* One two three four five six seven eight nine ten eleven twelve thirteen fourteen fifteen sixteen seventeen eighteen nineteen twenty.
* One two three four five six seven eight nine ten eleven twelve thirteen fourteen fifteen sixteen seventeen eighteen nineteen twenty twentyone.
- First step uses valid prose.
**Bold** line stays descriptive.
One two three four five six seven eight nine ten eleven twelve thirteen fourteen fifteen sixteen seventeen eighteen nineteen twenty twentyone twentytwo twentythree twentyfour twentyfive.
One two three four five six seven eight nine ten eleven twelve thirteen fourteen fifteen sixteen seventeen eighteen nineteen twenty twentyone twentytwo twentythree twentyfour twentyfive twentysix.
```md
don't utilize compiling
```
~~~md
can't leverage rendering
~~~
Inline `don't utilize` and [label](https://a.example/x(y)) stay masked, while don't and compiling and ShulniWidget and forbidme trigger checks.
Quoted \"text\" and slash \\ stay escaped\there.
";
    fs::write(&edge_md, edge_content).map_err(|e| e.to_string())?;
    let glossary_toml = "\
# Test glossary
technical_names = [\"ShulniWidget\", \"compiling\"]
banned_terms = [\"forbidme\"]

[[preferred_replacements]]
forbidden = \"forbidme\"
replacement = \"allowme\"
";
    let glossary_path = tmp.path.join("glossary.toml");
    fs::write(&glossary_path, glossary_toml).map_err(|e| e.to_string())?;
    let parsed_glossary = parse_glossary_toml(glossary_toml)?;

    let edge_files = vec![edge_md.to_string_lossy().into_owned()];
    for (label, json, errors_only) in [
        ("edge-plain", false, false),
        ("edge-json", true, false),
        ("edge-errors-only", false, true),
    ] {
        let mut cmd = Command::new(&bin);
        if json {
            cmd.arg("--json");
        }
        if errors_only {
            cmd.arg("--errors-only");
        }
        cmd.arg("--glossary")
            .arg(&glossary_path)
            .arg("--")
            .args(&edge_files);
        let got = cmd.output().map_err(|e| format!("{label}: {e}"))?;
        let (want_out, want_code) = ref_run_lint(&edge_files, &parsed_glossary, json, errors_only)?;
        assert_eq!(got.status.code(), Some(want_code), "{label}: exit code");
        assert_byte_identical(label, &got.stdout, &want_out);
        let text = String::from_utf8_lossy(&got.stdout);
        if !errors_only {
            // Confirm `---` and `--flag` are NOT truncated as procedural bullets,
            // and 20-word `*` bullet does NOT trigger STE-005 while 21-word `*` bullet does.
            assert!(
                text.contains("STE-005"),
                "{label}: expected STE-005 on 21-word bullet"
            );
            assert!(
                text.contains("STE-004"),
                "{label}: expected STE-004 on 26-word sentence"
            );
            assert!(
                text.contains("STE-001"),
                "{label}: expected STE-001 on don't"
            );
            assert!(
                text.contains("STE-002"),
                "{label}: expected STE-002 on forbidme"
            );
            assert!(
                !text.contains("'compiling'"),
                "{label}: compiling exempt as Technical Name"
            );
            assert!(
                text.contains("allowme") || !json,
                "{label}: expected glossary replacement"
            );
            // Assert `--flag` line (starts with "--", 24 words) is NOT classified as procedural bullet.
            assert!(
                !text.contains("Sentence has 24 words (limit: 20)."),
                "{label}: --flag line must not be classified as procedural bullet"
            );
            assert!(
                text.contains("Sentence has 21 words (limit: 20)."),
                "{label}: 21-word '*' bullet must trigger STE-005"
            );
            let proc_hits = text.matches("limit: 20").count();
            assert_eq!(
                proc_hits, 1,
                "{label}: expected exactly one 21-word procedural violation"
            );
        }
    }

    // --asd-dict-path + --asd-dict-sha256 acceptance and fail-closed rejection.
    let clean_md = tmp.path.join("clean.md");
    fs::write(&clean_md, "This file stays clean.\n").map_err(|e| e.to_string())?;
    let dict_path = tmp.path.join("dict.txt");
    let dict_bytes = b"sample-dictionary-payload";
    fs::write(&dict_path, dict_bytes).map_err(|e| e.to_string())?;
    let good_sha = sha256_hex(dict_bytes);
    let bad_sha = "0".repeat(64);

    let ok_dict = Command::new(&bin)
        .args(["--asd-dict-path"])
        .arg(&dict_path)
        .args(["--asd-dict-sha256", &good_sha])
        .arg(&clean_md)
        .output()
        .map_err(|e| e.to_string())?;
    assert!(ok_dict.status.success(), "valid dict SHA-256 rejected");

    let bad_dict = Command::new(&bin)
        .args(["--asd-dict-path"])
        .arg(&dict_path)
        .args(["--asd-dict-sha256", &bad_sha])
        .arg(&clean_md)
        .output()
        .map_err(|e| e.to_string())?;
    assert_eq!(bad_dict.status.code(), Some(1));

    let bad_hex = Command::new(&bin)
        .args(["--asd-dict-sha256", "not-hex"])
        .arg(&clean_md)
        .output()
        .map_err(|e| e.to_string())?;
    assert_eq!(bad_hex.status.code(), Some(1));

    let missing = Command::new(&bin)
        .arg(tmp.path.join("missing.md"))
        .output()
        .map_err(|e| e.to_string())?;
    assert_eq!(missing.status.code(), Some(2));

    let help = Command::new(&bin)
        .arg("--help")
        .output()
        .map_err(|e| e.to_string())?;
    assert!(help.status.success());
    assert!(String::from_utf8_lossy(&help.stdout).contains("srx-lint"));

    let version = Command::new(&bin)
        .arg("--version")
        .output()
        .map_err(|e| e.to_string())?;
    assert!(version.status.success());
    assert!(String::from_utf8_lossy(&version.stdout).starts_with("srx-lint "));

    // Confirm JSON escaping output for quote, backslash, and tab.
    let esc_md = tmp.path.join("esc.md");
    fs::write(
        &esc_md,
        "Quoted \"val\" and slash \\ and tab\there with don't.\n",
    )
    .map_err(|e| e.to_string())?;
    let esc_files = vec![esc_md.to_string_lossy().into_owned()];
    let esc_got = Command::new(&bin)
        .args(["--json", "--"])
        .args(&esc_files)
        .output()
        .map_err(|e| e.to_string())?;
    let (esc_want, esc_code) = ref_run_lint(&esc_files, &empty_glossary, true, false)?;
    assert_eq!(esc_got.status.code(), Some(esc_code));
    assert_byte_identical("edge-json-escape", &esc_got.stdout, &esc_want);
    Ok(())
}

#[derive(Debug, PartialEq, Eq)]
enum LintBackend {
    Rust,
    Sn,
}

fn resolve_lint_backend(raw: Option<&str>) -> Result<LintBackend, &'static str> {
    match raw {
        None | Some("rust") => Ok(LintBackend::Rust),
        Some("sn") => Ok(LintBackend::Sn),
        Some(_) => Err("invalid SRX_BACKEND_SRX_LINT"),
    }
}

#[test]
fn g3_rollback_env_switch_rust_vs_sn_contract() -> Result<(), String> {
    assert_eq!(resolve_lint_backend(None), Ok(LintBackend::Rust));
    assert_eq!(resolve_lint_backend(Some("rust")), Ok(LintBackend::Rust));
    assert_eq!(resolve_lint_backend(Some("sn")), Ok(LintBackend::Sn));
    assert!(resolve_lint_backend(Some("invalid")).is_err());

    let tmp = TempDir::new("rollback")?;
    let (bin, _ir) = build_lint_canary(&tmp)?;
    let fixture = tmp.path.join("rollback.md");
    fs::write(
        &fixture,
        "We don't utilize compiling helpers.\n- Step one stays short.\n",
    )
    .map_err(|e| e.to_string())?;
    let files = vec![fixture.to_string_lossy().into_owned()];
    let glossary = Glossary::default();

    for (mode_label, json) in [("plain", false), ("json", true)] {
        let rust_backend = resolve_lint_backend(Some("rust")).map_err(str::to_owned)?;
        let sn_backend = resolve_lint_backend(Some("sn")).map_err(str::to_owned)?;
        assert_eq!(rust_backend, LintBackend::Rust);
        assert_eq!(sn_backend, LintBackend::Sn);

        let (rust_out, rust_code) = ref_run_lint(&files, &glossary, json, false)?;
        let mut cmd = Command::new(&bin);
        if json {
            cmd.arg("--json");
        }
        let sn_res = cmd
            .arg("--")
            .args(&files)
            .output()
            .map_err(|e| e.to_string())?;
        assert_eq!(
            sn_res.status.code(),
            Some(rust_code),
            "rollback-{mode_label}: exit code mismatch"
        );
        assert_byte_identical(&format!("rollback-{mode_label}"), &sn_res.stdout, &rust_out);
    }
    Ok(())
}
