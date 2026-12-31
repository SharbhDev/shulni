//! Machine-readable `graph`, `budget`, and `fix-plan` JSON introspection (`specs/sn.md` §11).
//!
//! Emits deterministic, hash-free JSON scrubbed against `K-INV-12` secret prefixes.

use crate::c11;
use crate::frontend::{self, FixKind};
use crate::guide;
use crate::ir::{self, EffectSet, ModuleIr};
use std::fmt::Write as _;

/// `G5` `RP2350` static SRAM ceiling (`256 KiB`).
pub const RP2350_STATIC_SRAM_BYTES: usize = 256 * 1024;

/// `G17.4` reserved `RP2350` post-quantum cryptography arena (`24 KiB`, `crates/sn-sys/src/crypto.rs`).
pub const MCU_CRYPTO_ARENA_MAX_BYTES: usize = 24 * 1024;

/// Default dual-core ISR stack reserve (`4096 B`).
pub const DEFAULT_DUAL_ISR_BYTES: usize = 4096;

/// Optional `RP2350` dual-core SRAM accounting inputs for advisory `budget` reporting.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rp2350BudgetParams {
    pub core0_entry: Option<String>,
    pub core1_entry: Option<String>,
    pub dual_isr_bytes: usize,
    pub spsc_ring_bytes: usize,
    pub static_data_bss_bytes: usize,
    pub crypto_arena_bytes: usize,
}

impl Default for Rp2350BudgetParams {
    fn default() -> Self {
        Self {
            core0_entry: None,
            core1_entry: None,
            dual_isr_bytes: DEFAULT_DUAL_ISR_BYTES,
            spsc_ring_bytes: 0,
            static_data_bss_bytes: 0,
            crypto_arena_bytes: MCU_CRYPTO_ARENA_MAX_BYTES,
        }
    }
}

/// Static footprint and token estimate for one `.sn` source module.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileBudget {
    pub file: String,
    pub loc: usize,
    pub bytes: usize,
    pub estimated_tokens: usize,
    pub fn_count: usize,
    pub struct_bytes: usize,
    pub total_frame_bytes: usize,
    pub max_fn_frame_bytes: usize,
    pub max_fn_name: String,
    pub no_trap_fns: usize,
    pub requires_guard_fns: usize,
    pub trap_sites_checked: usize,
    /// Worst-case stack depth along one call path (`frame + call overhead` per function).
    pub max_stack_path_bytes: usize,
    /// Function names on the worst-case call path, root first.
    pub max_stack_path: Vec<String>,
    /// Recursive SCCs; any entry makes the stack depth unbounded.
    pub recursive_sccs: Vec<Vec<String>>,
    /// `true` when the call graph has no recursive SCC.
    pub stack_bounded: bool,
}

/// Aggregated footprint and token budget across one or more `.sn` modules.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CorpusBudget {
    pub files: Vec<FileBudget>,
    pub total_loc: usize,
    pub total_bytes: usize,
    pub total_estimated_tokens: usize,
    pub total_struct_bytes: usize,
    pub total_frame_bytes: usize,
    pub max_fn_frame_bytes: usize,
    pub max_fn_name: String,
    pub no_trap_fns: usize,
    pub requires_guard_fns: usize,
    pub trap_sites_checked: usize,
    pub rp2350_sram_limit_bytes: usize,
    pub within_rp2350_sram: bool,
    pub advisory: bool,
    pub core0_frame_bytes: usize,
    pub core1_frame_bytes: usize,
    pub dual_isr_bytes: usize,
    pub spsc_ring_bytes: usize,
    pub static_data_bss_bytes: usize,
    pub crypto_arena_bytes: usize,
    pub rp2350_estimated_sram_bytes: usize,
    /// Largest per-file worst-case call-path stack depth.
    pub max_stack_path_bytes: usize,
    /// Worst-case call path of the file with the largest stack depth.
    pub max_stack_path: Vec<String>,
    /// Recursive SCCs of all files, sorted.
    pub recursive_sccs: Vec<Vec<String>>,
    /// `true` when no file has a recursive SCC.
    pub stack_bounded: bool,
}

/// Structured byte-span text replacement attached to a [`RepairItem`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextEdit {
    pub start_byte: usize,
    pub end_byte: usize,
    pub replacement: String,
    pub applicability: &'static str,
}

/// Typed repair recommendation produced by `srx-sn fix-plan --json`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepairItem {
    pub code: String,
    pub line: usize,
    pub col: usize,
    pub fn_name: String,
    pub handle: String,
    pub fix_kind: FixKind,
    pub action: String,
    pub message: String,
    pub edits: Vec<TextEdit>,
}

/// Escapes a string for JSON output, including C0, DEL, C1, BiDi, line separators, and Unicode Tag characters.
pub fn json_escape(input: &str) -> String {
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
            c if crate::backend_common::is_bidi_or_invisible(c) => {
                let mut units = [0u16; 2];
                for unit in c.encode_utf16(&mut units) {
                    let _ = write!(out, "\\u{unit:04x}");
                }
            }
            c => out.push(c),
        }
    }
    out
}

fn json_scrub_escape(input: &str) -> String {
    json_escape(&scrub_secret_text(input))
}

pub fn scrub_secret_text(raw: &str) -> String {
    let direct = c11::redact_secret_spans(raw);
    if direct.chars().any(|c| {
        (c.is_control() && !matches!(c, '\n' | '\t'))
            || crate::backend_common::is_bidi_or_invisible(c)
    }) {
        let base_hits = direct.matches("[REDACTED:K-INV-12]").count();
        let mut best: Option<(usize, String)> = None;
        for candidate in [
            crate::backend_common::strip_terminal_escapes(&direct),
            crate::backend_common::strip_terminal_escapes_inner(&direct, true),
            crate::backend_common::strip_escapes_preserve_body(&direct),
            crate::backend_common::strip_escapes_preserve_body_inner(&direct, true),
            crate::backend_common::strip_controls_and_invisibles(&direct),
        ] {
            let redacted = c11::redact_secret_spans(&candidate);
            let hits = redacted.matches("[REDACTED:K-INV-12]").count();
            if redacted != candidate
                && hits > base_hits
                && best.as_ref().is_none_or(|(best_hits, _)| hits > *best_hits)
            {
                best = Some((hits, redacted));
            }
        }
        if let Some((_, chosen)) = best {
            return chosen;
        }
    }
    direct
}

/// Redacts direct and escape/invisible-split `K-INV-12` secrets while stripping terminal escapes.
pub fn scrub_and_strip_terminal_escapes(raw: &str) -> String {
    let normalized = crate::backend_common::strip_non_escape_invisibles(raw);
    let first = c11::redact_secret_spans_impl(&normalized, true);
    c11::redact_secret_spans_impl(&first, false)
}

fn write_str_array(out: &mut String, items: &[String]) {
    out.push('[');
    for (idx, item) in items.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        out.push('"');
        out.push_str(&json_scrub_escape(item));
        out.push('"');
    }
    out.push(']');
}

fn effect_names(effects: EffectSet) -> Vec<String> {
    effects
        .to_vec()
        .into_iter()
        .map(|e| e.as_str().to_owned())
        .collect()
}

/// Renders one checked module's types, effects, frames, and call graph as hash-free JSON.
pub fn render_graph_json(module: &ModuleIr) -> String {
    let mut out = String::new();
    let _ = write!(
        out,
        "{{\"schema_version\":1,\"abi_version\":1,\"file\":\"{}\",\"no_trap_fns\":{},\"requires_guard_fns\":{},\"trap_sites_checked\":{},\"structs\":[",
        json_scrub_escape(&module.module_path),
        module.no_trap_fns,
        module.requires_guard_fns,
        module.trap_sites_checked
    );
    for (idx, s) in module.structs.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        let _ = write!(
            out,
            "{{\"name\":\"{}\",\"is_pub\":{},\"size_bytes\":{},\"align_bytes\":{},\"field_count\":{}}}",
            json_scrub_escape(&s.name),
            s.is_pub,
            s.size,
            s.align,
            s.fields.len()
        );
    }
    out.push_str("],\"enums\":[");
    for (idx, en) in module.enums.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        let _ = write!(
            out,
            "{{\"name\":\"{}\",\"is_pub\":{},\"variant_count\":{}}}",
            json_scrub_escape(&en.name),
            en.is_pub,
            en.variants.len()
        );
    }
    out.push_str("],\"externs\":[");
    for (idx, ex) in module.externs.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        let _ = write!(
            out,
            "{{\"name\":\"{}\",\"effects\":",
            json_scrub_escape(&ex.name)
        );
        write_str_array(&mut out, &effect_names(ex.effects));
        out.push('}');
    }
    out.push_str("],\"functions\":[");
    for (idx, f) in module.functions.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        let _ = write!(
            out,
            "{{\"handle\":\"@fn:{}\",\"name\":\"{}\",\"is_pub\":{},\"is_crypto_leaf\":{},\"is_no_trap\":{},\"effects\":",
            f.id,
            json_scrub_escape(&f.name),
            f.is_pub,
            f.attrs.is_crypto_leaf,
            f.attrs.is_no_trap
        );
        write_str_array(&mut out, &effect_names(f.declared_effects));
        let _ = write!(
            out,
            ",\"has_yield\":{},\"frame_bytes\":{},\"callees\":",
            f.has_yield, f.frame_layout.frame_bytes
        );
        write_str_array(&mut out, &f.body_callees);
        out.push('}');
    }
    out.push_str("],\"edges\":[");
    for (idx, (caller, callee)) in module.dep_edges.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        let _ = write!(
            out,
            "[\"{}\",\"{}\"]",
            json_scrub_escape(caller),
            json_scrub_escape(callee)
        );
    }
    out.push_str("]}");
    out
}

/// Computes static SRAM and token metrics for one checked `.sn` module.
pub fn compute_file_budget(module: &ModuleIr, src: &str) -> FileBudget {
    let mut struct_bytes = 0usize;
    for s in &module.structs {
        struct_bytes = struct_bytes.saturating_add(s.size);
    }
    let mut total_frame_bytes = 0usize;
    let mut max_fn_frame_bytes = 0usize;
    let mut max_fn_name = String::new();
    for f in &module.functions {
        total_frame_bytes = total_frame_bytes.saturating_add(f.frame_layout.frame_bytes);
        if f.frame_layout.frame_bytes >= max_fn_frame_bytes && !f.name.is_empty() {
            max_fn_frame_bytes = f.frame_layout.frame_bytes;
            max_fn_name = f.name.clone();
        }
    }
    let closure = ir::recursion::analyze_module(module);
    FileBudget {
        file: module.module_path.clone(),
        loc: src.lines().count(),
        bytes: src.len(),
        estimated_tokens: guide::estimate_token_count(src),
        fn_count: module.functions.len(),
        struct_bytes,
        total_frame_bytes,
        max_fn_frame_bytes,
        max_fn_name,
        no_trap_fns: module.no_trap_fns,
        requires_guard_fns: module.requires_guard_fns,
        trap_sites_checked: module.trap_sites_checked,
        max_stack_path_bytes: closure.max_stack_path_bytes,
        max_stack_path: closure.max_stack_path,
        recursive_sccs: closure.recursive_sccs,
        stack_bounded: closure.stack_bounded,
    }
}

/// Aggregates static SRAM and token metrics across a slice of checked modules.
pub fn compute_corpus_budget(entries: &[(&ModuleIr, &str)]) -> CorpusBudget {
    compute_corpus_budget_with_params(entries, &Rp2350BudgetParams::default())
}

/// Aggregates static SRAM and token metrics including dual-core `RP2350` advisory reserves.
pub fn compute_corpus_budget_with_params(
    entries: &[(&ModuleIr, &str)],
    params: &Rp2350BudgetParams,
) -> CorpusBudget {
    let mut files = Vec::with_capacity(entries.len());
    let mut total_loc = 0usize;
    let mut total_bytes = 0usize;
    let mut total_estimated_tokens = 0usize;
    let mut total_struct_bytes = 0usize;
    let mut total_frame_bytes = 0usize;
    let mut max_fn_frame_bytes = 0usize;
    let mut max_fn_name = String::new();
    let mut no_trap_fns = 0usize;
    let mut requires_guard_fns = 0usize;
    let mut trap_sites_checked = 0usize;
    let mut core0_frame_bytes = 0usize;
    let mut core1_frame_bytes = 0usize;
    let mut max_stack_path_bytes = 0usize;
    let mut max_stack_path: Vec<String> = Vec::new();
    let mut recursive_sccs: Vec<Vec<String>> = Vec::new();

    for (module, src) in entries {
        let fb = compute_file_budget(module, src);
        for f in &module.functions {
            if params.core0_entry.as_deref() == Some(f.name.as_str()) {
                core0_frame_bytes = core0_frame_bytes.max(f.frame_layout.frame_bytes);
            }
            if params.core1_entry.as_deref() == Some(f.name.as_str()) {
                core1_frame_bytes = core1_frame_bytes.max(f.frame_layout.frame_bytes);
            }
        }
        total_loc = total_loc.saturating_add(fb.loc);
        total_bytes = total_bytes.saturating_add(fb.bytes);
        total_estimated_tokens = total_estimated_tokens.saturating_add(fb.estimated_tokens);
        total_struct_bytes = total_struct_bytes.saturating_add(fb.struct_bytes);
        total_frame_bytes = total_frame_bytes.saturating_add(fb.total_frame_bytes);
        no_trap_fns = no_trap_fns.saturating_add(fb.no_trap_fns);
        requires_guard_fns = requires_guard_fns.saturating_add(fb.requires_guard_fns);
        trap_sites_checked = trap_sites_checked.saturating_add(fb.trap_sites_checked);
        if fb.max_fn_frame_bytes >= max_fn_frame_bytes && !fb.max_fn_name.is_empty() {
            max_fn_frame_bytes = fb.max_fn_frame_bytes;
            max_fn_name = fb.max_fn_name.clone();
        }
        if fb.max_stack_path_bytes > max_stack_path_bytes {
            max_stack_path_bytes = fb.max_stack_path_bytes;
            max_stack_path = fb.max_stack_path.clone();
        }
        recursive_sccs.extend(fb.recursive_sccs.iter().cloned());
        files.push(fb);
    }
    recursive_sccs.sort();
    recursive_sccs.dedup();
    let stack_bounded = recursive_sccs.is_empty();
    let combined_sram = total_struct_bytes.saturating_add(total_frame_bytes);
    let rp2350_estimated_sram_bytes = combined_sram
        .saturating_add(core0_frame_bytes)
        .saturating_add(core1_frame_bytes)
        .saturating_add(params.dual_isr_bytes)
        .saturating_add(params.spsc_ring_bytes)
        .saturating_add(params.static_data_bss_bytes)
        .saturating_add(params.crypto_arena_bytes);
    CorpusBudget {
        files,
        total_loc,
        total_bytes,
        total_estimated_tokens,
        total_struct_bytes,
        total_frame_bytes,
        max_fn_frame_bytes,
        max_fn_name,
        no_trap_fns,
        requires_guard_fns,
        trap_sites_checked,
        rp2350_sram_limit_bytes: RP2350_STATIC_SRAM_BYTES,
        within_rp2350_sram: stack_bounded
            && rp2350_estimated_sram_bytes <= RP2350_STATIC_SRAM_BYTES,
        advisory: true,
        core0_frame_bytes,
        core1_frame_bytes,
        dual_isr_bytes: params.dual_isr_bytes,
        spsc_ring_bytes: params.spsc_ring_bytes,
        static_data_bss_bytes: params.static_data_bss_bytes,
        crypto_arena_bytes: params.crypto_arena_bytes,
        rp2350_estimated_sram_bytes,
        max_stack_path_bytes,
        max_stack_path,
        recursive_sccs,
        stack_bounded,
    }
}

fn write_scc_array(out: &mut String, sccs: &[Vec<String>]) {
    out.push('[');
    for (idx, scc) in sccs.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        write_scrubbed_str_array(out, scc);
    }
    out.push(']');
}

fn write_scrubbed_str_array(out: &mut String, items: &[String]) {
    out.push('[');
    for (idx, item) in items.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        let _ = write!(out, "\"{}\"", json_scrub_escape(item));
    }
    out.push(']');
}

fn write_stack_fields(
    out: &mut String,
    bytes: usize,
    path: &[String],
    sccs: &[Vec<String>],
    bounded: bool,
) {
    let _ = write!(out, ",\"max_stack_path_bytes\":{bytes},\"max_stack_path\":");
    write_scrubbed_str_array(out, path);
    out.push_str(",\"recursive_sccs\":");
    write_scc_array(out, sccs);
    let _ = write!(out, ",\"stack_bounded\":{bounded}");
}

/// Renders aggregated budget metrics as JSON and returns whether optional limits passed.
pub fn render_budget_json(
    budget: &CorpusBudget,
    max_frame_limit: Option<usize>,
    max_sram_limit: Option<usize>,
) -> (String, bool) {
    let combined_sram = budget
        .total_struct_bytes
        .saturating_add(budget.total_frame_bytes);
    let frame_ok = max_frame_limit.is_none_or(|lim| budget.max_fn_frame_bytes <= lim);
    let sram_ok = max_sram_limit.is_none_or(|lim| combined_sram <= lim);
    // An unbounded (recursive) stack cannot satisfy any explicit limit.
    let limits_set = max_frame_limit.is_some() || max_sram_limit.is_some();
    let within_budget = frame_ok && sram_ok && (!limits_set || budget.stack_bounded);

    let mut out = String::new();
    let _ = write!(
        out,
        "{{\"schema_version\":1,\"abi_version\":1,\"advisory\":{},\"file_count\":{},\"total_loc\":{},\"total_bytes\":{},\"total_estimated_tokens\":{},\"total_struct_bytes\":{},\"total_frame_bytes\":{},\"combined_sram_bytes\":{},\"core0_frame_bytes\":{},\"core1_frame_bytes\":{},\"dual_isr_bytes\":{},\"spsc_ring_bytes\":{},\"static_data_bss_bytes\":{},\"crypto_arena_bytes\":{},\"rp2350_estimated_sram_bytes\":{},\"max_fn_frame_bytes\":{},\"max_fn_name\":\"{}\",\"no_trap_fns\":{},\"requires_guard_fns\":{},\"trap_sites_checked\":{},\"rp2350_sram_limit_bytes\":{},\"within_rp2350_sram\":{},\"within_budget\":{}",
        budget.advisory,
        budget.files.len(),
        budget.total_loc,
        budget.total_bytes,
        budget.total_estimated_tokens,
        budget.total_struct_bytes,
        budget.total_frame_bytes,
        combined_sram,
        budget.core0_frame_bytes,
        budget.core1_frame_bytes,
        budget.dual_isr_bytes,
        budget.spsc_ring_bytes,
        budget.static_data_bss_bytes,
        budget.crypto_arena_bytes,
        budget.rp2350_estimated_sram_bytes,
        budget.max_fn_frame_bytes,
        json_scrub_escape(&budget.max_fn_name),
        budget.no_trap_fns,
        budget.requires_guard_fns,
        budget.trap_sites_checked,
        budget.rp2350_sram_limit_bytes,
        budget.within_rp2350_sram,
        within_budget
    );
    write_stack_fields(
        &mut out,
        budget.max_stack_path_bytes,
        &budget.max_stack_path,
        &budget.recursive_sccs,
        budget.stack_bounded,
    );
    out.push_str(",\"files\":[");
    for (idx, f) in budget.files.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        let _ = write!(
            out,
            "{{\"file\":\"{}\",\"loc\":{},\"bytes\":{},\"estimated_tokens\":{},\"fn_count\":{},\"struct_bytes\":{},\"total_frame_bytes\":{},\"max_fn_frame_bytes\":{},\"max_fn_name\":\"{}\",\"no_trap_fns\":{},\"requires_guard_fns\":{},\"trap_sites_checked\":{}",
            json_scrub_escape(&f.file),
            f.loc,
            f.bytes,
            f.estimated_tokens,
            f.fn_count,
            f.struct_bytes,
            f.total_frame_bytes,
            f.max_fn_frame_bytes,
            json_scrub_escape(&f.max_fn_name),
            f.no_trap_fns,
            f.requires_guard_fns,
            f.trap_sites_checked
        );
        write_stack_fields(
            &mut out,
            f.max_stack_path_bytes,
            &f.max_stack_path,
            &f.recursive_sccs,
            f.stack_bounded,
        );
        out.push('}');
    }
    out.push_str("]}");
    (out, within_budget)
}

fn action_for_fix_kind(kind: FixKind) -> &'static str {
    match kind {
        FixKind::Mechanical => "apply_mechanical_fix",
        FixKind::SignatureWidening => "review_signature_change",
        FixKind::CapabilityChange => "review_effect_grant",
        FixKind::ContractChange => "review_contract_change",
        FixKind::StaleHandle => "refresh_cas_handle",
        FixKind::SplitRequired => "split_edit_batch",
        FixKind::PqcUnsafe => "reject_pqc_unsafe_op",
    }
}

fn mechanical_edits_for_diagnostic(d: &frontend::Diagnostic, src: &str) -> Vec<TextEdit> {
    if !matches!(d.fix_kind, FixKind::Mechanical) {
        return Vec::new();
    }
    let Some(replacement) = d.delta.strip_prefix("replace:") else {
        return Vec::new();
    };
    let sb = d.span.start_byte;
    let eb = d.span.end_byte;
    if sb >= eb || eb > src.len() || !src.is_char_boundary(sb) || !src.is_char_boundary(eb) {
        return Vec::new();
    }
    vec![TextEdit {
        start_byte: sb,
        end_byte: eb,
        replacement: replacement.to_owned(),
        applicability: "machine_applicable",
    }]
}

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn is_ident_start_byte(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_'
}

fn byte_to_line_col(src: &str, byte_offset: usize) -> (usize, usize) {
    let mut line = 1usize;
    let mut col = 1usize;
    for b in src.as_bytes().iter().take(byte_offset.min(src.len())) {
        if *b == b'\n' {
            line += 1;
            col = 1;
        } else {
            col += 1;
        }
    }
    (line, col)
}

/// Scanner-aware pre-parse mechanical repairs for high-frequency Rust-transfer syntax traps.
///
/// Skips `//` line comments and `"..."` string literals so prose and literals stay unchanged.
pub fn build_preparse_mechanical_repairs(src: &str) -> Vec<RepairItem> {
    let bytes = src.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    let mut repairs = Vec::new();

    while i < len {
        // Skip // line comments.
        if bytes[i] == b'/' && i + 1 < len && bytes[i + 1] == b'/' {
            i += 2;
            while i < len && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        // Skip double-quoted string literals (respecting backslash escapes).
        if bytes[i] == b'"' {
            i += 1;
            while i < len {
                if bytes[i] == b'\\' {
                    let next_len = src[i + 1..].chars().next().map_or(0, char::len_utf8);
                    i += 1 + next_len;
                    continue;
                }
                if bytes[i] == b'"' {
                    i += 1;
                    break;
                }
                i += 1;
            }
            continue;
        }

        // 1. `let mut <ident>` -> `let <ident>`
        if bytes[i..].starts_with(b"let") {
            let left_ok = i == 0 || !is_ident_byte(bytes[i - 1]);
            let after_let = i + 3;
            let right_let_ok = after_let < len && bytes[after_let].is_ascii_whitespace();
            if left_ok && right_let_ok {
                let mut j = after_let;
                while j < len && matches!(bytes[j], b' ' | b'\t') {
                    j += 1;
                }
                if bytes[j..].starts_with(b"mut") {
                    let after_mut = j + 3;
                    if after_mut < len && matches!(bytes[after_mut], b' ' | b'\t') {
                        let mut k = after_mut;
                        while k < len && matches!(bytes[k], b' ' | b'\t') {
                            k += 1;
                        }
                        if k < len && is_ident_start_byte(bytes[k]) {
                            let (line, col) = byte_to_line_col(src, i);
                            repairs.push(RepairItem {
                                code: crate::catalog::DIAG_MECH_LET_MUT.to_owned(),
                                line,
                                col,
                                fn_name: String::new(),
                                handle: "@file".to_owned(),
                                fix_kind: FixKind::Mechanical,
                                action: "remove_mut_keyword".to_owned(),
                                message: "Remove 'mut' from let binding (bindings are mutable by default)."
                                    .to_owned(),
                                edits: vec![TextEdit {
                                    start_byte: i,
                                    end_byte: k,
                                    replacement: "let ".to_owned(),
                                    applicability: "machine_applicable",
                                }],
                            });
                            i = k;
                            continue;
                        }
                    }
                }
            }
        }

        // 2. `-> ()` -> `-> Unit`
        if bytes[i..].starts_with(b"->") {
            let mut j = i + 2;
            while j < len && matches!(bytes[j], b' ' | b'\t') {
                j += 1;
            }
            if bytes[j..].starts_with(b"()") {
                let end = j + 2;
                let (line, col) = byte_to_line_col(src, i);
                repairs.push(RepairItem {
                    code: crate::catalog::DIAG_MECH_UNIT_TYPE.to_owned(),
                    line,
                    col,
                    fn_name: String::new(),
                    handle: "@file".to_owned(),
                    fix_kind: FixKind::Mechanical,
                    action: "replace_unit_type".to_owned(),
                    message: "Replace '-> ()' return type with '-> Unit'.".to_owned(),
                    edits: vec![TextEdit {
                        start_byte: i,
                        end_byte: end,
                        replacement: "-> Unit".to_owned(),
                        applicability: "machine_applicable",
                    }],
                });
                i = end;
                continue;
            }
        }

        i += 1;
    }

    repairs
}

/// Builds a non-destructive repair plan covering syntax, formatting, and IR invariants.
pub fn build_fix_plan(file: &str, src: &str) -> Vec<RepairItem> {
    let ast = match frontend::parse_module(file, src) {
        Ok(ast) => ast,
        Err(errs) => {
            let mut repairs = build_preparse_mechanical_repairs(src);
            for (idx, d) in errs.into_iter().enumerate() {
                let action = if matches!(d.fix_kind, FixKind::Mechanical) {
                    "syntax_repair"
                } else {
                    "manual_review"
                };
                let edits = mechanical_edits_for_diagnostic(&d, src);
                repairs.push(RepairItem {
                    code: d.code,
                    line: d.span.line,
                    col: d.span.col,
                    fn_name: d.fn_name,
                    handle: format!("@fn:{idx}"),
                    fix_kind: d.fix_kind,
                    action: action.to_owned(),
                    message: d.message,
                    edits,
                });
            }
            return repairs;
        }
    };

    let mut repairs = Vec::new();
    let formatted = frontend::format_module(&ast);
    if formatted != src {
        repairs.push(RepairItem {
            code: crate::catalog::DIAG_FMT_DRIFT.to_owned(),
            line: 1,
            col: 1,
            fn_name: String::new(),
            handle: "@file".to_owned(),
            fix_kind: FixKind::Mechanical,
            action: "run_fmt".to_owned(),
            message: "Run srx-sn fmt to restore canonical formatting.".to_owned(),
            edits: vec![TextEdit {
                start_byte: 0,
                end_byte: src.len(),
                replacement: formatted,
                applicability: "machine_applicable",
            }],
        });
    }

    let bytes = src.as_bytes();
    for u in &ast.uses {
        let Some(first) = u.path.first().map(String::as_str) else {
            continue;
        };
        if !matches!(first, "sn_base" | "sn_sys") {
            continue;
        }
        let Some(last) = u.path.last().map(String::as_str) else {
            continue;
        };
        if !((guide::is_builtin_symbol(last) && last != "ArenaSlice")
            || guide::is_effect_symbol(last))
        {
            continue;
        }
        if u.span.start_byte > u.span.end_byte
            || u.span.end_byte > bytes.len()
            || !src.is_char_boundary(u.span.start_byte)
            || !src.is_char_boundary(u.span.end_byte)
        {
            continue;
        }
        if u.is_pub || u.alias.is_some() {
            continue;
        }
        let expected_path = u.path.join("::");
        let mut line_start = u.span.start_byte;
        while line_start > 0 && bytes[line_start - 1] != b'\n' {
            line_start -= 1;
        }
        let prefix = &bytes[line_start..u.span.start_byte];
        let trimmed_prefix = prefix
            .iter()
            .skip_while(|b| matches!(b, b' ' | b'\t'))
            .copied()
            .collect::<Vec<_>>();
        let Some(after_use) = trimmed_prefix.strip_prefix(b"use") else {
            continue;
        };
        if after_use.is_empty() || !after_use.iter().all(|b| matches!(b, b' ' | b'\t')) {
            continue;
        }
        let path_end = u.span.start_byte + expected_path.len();
        if path_end > bytes.len() || &bytes[u.span.start_byte..path_end] != expected_path.as_bytes()
        {
            continue;
        }
        let mut line_end = path_end;
        let mut trailing_ok = true;
        while line_end < bytes.len() && bytes[line_end] != b'\n' {
            let b = bytes[line_end];
            if b == b'\r' {
                if bytes.get(line_end + 1) == Some(&b'\n') || line_end + 1 == bytes.len() {
                    line_end += 1;
                    break;
                }
                trailing_ok = false;
                break;
            }
            if !matches!(b, b' ' | b'\t' | b';') {
                trailing_ok = false;
                break;
            }
            line_end += 1;
        }
        if !trailing_ok {
            continue;
        }
        if line_end < bytes.len() && bytes[line_end] == b'\n' {
            line_end += 1;
        }
        repairs.push(RepairItem {
            code: crate::catalog::DIAG_MECH_BUILTIN_USE.to_owned(),
            line: u.span.line,
            col: u.span.col,
            fn_name: String::new(),
            handle: "@file".to_owned(),
            fix_kind: FixKind::Mechanical,
            action: "remove_builtin_use".to_owned(),
            message: format!("Remove redundant 'use' import of built-in '{last}'."),
            edits: vec![TextEdit {
                start_byte: line_start,
                end_byte: line_end,
                replacement: String::new(),
                applicability: "machine_applicable",
            }],
        });
    }

    if let Err(errs) = ir::lower_and_check(&ast, src) {
        for d in errs {
            let handle = ast
                .functions
                .iter()
                .position(|f| !d.fn_name.is_empty() && f.name == d.fn_name)
                .map_or_else(|| "@file".to_owned(), |idx| format!("@fn:{idx}"));
            let edits = mechanical_edits_for_diagnostic(&d, src);
            repairs.push(RepairItem {
                code: d.code,
                line: d.span.line,
                col: d.span.col,
                fn_name: d.fn_name,
                handle,
                action: action_for_fix_kind(d.fix_kind).to_owned(),
                fix_kind: d.fix_kind,
                message: d.message,
                edits,
            });
        }
    }
    repairs
}

/// Applies only `FixKind::Mechanical` edits marked `"machine_applicable"`.
///
/// Returns `(updated_source, applied_count, skipped_count)`.
pub fn apply_mechanical_fixes(file: &str, src: &str) -> Result<(String, usize, usize), String> {
    let items = build_fix_plan(file, src);
    if items.is_empty() {
        return Ok((src.to_owned(), 0, 0));
    }

    let mut applied = 0usize;
    let mut skipped = 0usize;
    let mut working = src.to_owned();

    // If full-file FMT_DRIFT exists alongside narrower edits, apply FMT_DRIFT first
    // and re-plan so byte offsets remain exact.
    if let Some(fmt_item) = items.iter().find(|item| {
        item.code == crate::catalog::DIAG_FMT_DRIFT
            && item.fix_kind == FixKind::Mechanical
            && item
                .edits
                .iter()
                .any(|e| e.applicability == "machine_applicable")
    }) {
        if let Some(edit) = fmt_item
            .edits
            .iter()
            .find(|e| e.applicability == "machine_applicable")
            && edit.end_byte <= working.len()
            && edit.start_byte <= edit.end_byte
            && working.is_char_boundary(edit.start_byte)
            && working.is_char_boundary(edit.end_byte)
        {
            working.replace_range(edit.start_byte..edit.end_byte, &edit.replacement);
            applied += 1;
        }
        let follow_up = build_fix_plan(file, &working);
        let (next, extra_applied, extra_skipped) = apply_non_fmt_mechanical(&working, &follow_up)?;
        return Ok((next, applied + extra_applied, skipped + extra_skipped));
    }

    let (next, extra_applied, extra_skipped) = apply_non_fmt_mechanical(&working, &items)?;
    applied += extra_applied;
    skipped += extra_skipped;
    Ok((next, applied, skipped))
}

fn apply_non_fmt_mechanical(
    src: &str,
    items: &[RepairItem],
) -> Result<(String, usize, usize), String> {
    let mut skipped = 0usize;
    let mut candidate_edits: Vec<&TextEdit> = Vec::new();
    for item in items {
        if item.fix_kind != FixKind::Mechanical {
            skipped += 1;
            continue;
        }
        let mut has_applicable = false;
        for edit in &item.edits {
            if edit.applicability == "machine_applicable" {
                has_applicable = true;
                candidate_edits.push(edit);
            }
        }
        if !has_applicable {
            skipped += 1;
        }
    }

    candidate_edits.sort_by_key(|e| (e.start_byte, e.end_byte));
    for pair in candidate_edits.windows(2) {
        if pair[1].start_byte < pair[0].end_byte {
            return Err("Overlapping mechanical text edits detected.".to_owned());
        }
    }

    let mut out = src.to_owned();
    let mut applied = 0usize;
    for edit in candidate_edits.into_iter().rev() {
        if edit.start_byte > edit.end_byte
            || edit.end_byte > out.len()
            || !out.is_char_boundary(edit.start_byte)
            || !out.is_char_boundary(edit.end_byte)
        {
            return Err(format!(
                "Invalid mechanical edit span {}..{} for length {}.",
                edit.start_byte,
                edit.end_byte,
                out.len()
            ));
        }
        out.replace_range(edit.start_byte..edit.end_byte, &edit.replacement);
        applied += 1;
    }
    Ok((out, applied, skipped))
}

/// Renders a typed repair plan as deterministic, secret-scrubbed JSON.
pub fn render_fix_plan_json(file: &str, items: &[RepairItem]) -> String {
    let mut auto_fixable_count = 0usize;
    let mut human_approval_count = 0usize;
    for item in items {
        if item.fix_kind.auto_fixable() {
            auto_fixable_count += 1;
        }
        if item.fix_kind.requires_human_approval() {
            human_approval_count += 1;
        }
    }
    let status = if items.is_empty() {
        "clean"
    } else {
        "needs_repair"
    };

    let mut out = String::new();
    let _ = write!(
        out,
        "{{\"schema_version\":1,\"abi_version\":1,\"file\":\"{}\",\"status\":\"{status}\",\"auto_fixable_count\":{auto_fixable_count},\"human_approval_count\":{human_approval_count},\"repairs\":[",
        json_scrub_escape(file)
    );
    for (idx, item) in items.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        let auto_fixable = item.fix_kind.auto_fixable();
        let requires_human_approval = item.fix_kind.requires_human_approval();
        let safe_msg = scrub_secret_text(&item.message);
        let _ = write!(
            out,
            "{{\"code\":\"{}\",\"line\":{},\"col\":{},\"fn\":\"{}\",\"handle\":\"{}\",\"fix_kind\":\"{}\",\"action\":\"{}\",\"auto_fixable\":{auto_fixable},\"requires_human_approval\":{requires_human_approval},\"msg\":\"{}\",\"edits\":[",
            json_scrub_escape(&item.code),
            item.line,
            item.col,
            json_scrub_escape(&item.fn_name),
            json_scrub_escape(&item.handle),
            item.fix_kind.as_str(),
            json_scrub_escape(&item.action),
            json_escape(&safe_msg)
        );
        for (eidx, edit) in item.edits.iter().enumerate() {
            if eidx > 0 {
                out.push(',');
            }
            let safe_rep = scrub_secret_text(&edit.replacement);
            let _ = write!(
                out,
                "{{\"start_byte\":{},\"end_byte\":{},\"replacement\":\"{}\",\"applicability\":\"{}\"}}",
                edit.start_byte,
                edit.end_byte,
                json_escape(&safe_rep),
                json_scrub_escape(edit.applicability)
            );
        }
        out.push_str("]}");
    }
    out.push_str("]}");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fix_plan_includes_machine_applicable_fmt_drift_edit() -> Result<(), String> {
        let messy = "pub fn add(a: U64, b: U64) -> U64 ! {} {   return a + b   }\n";
        let plan = build_fix_plan("sample.sn", messy);
        let fmt_item = plan
            .iter()
            .find(|r| r.code == "FMT_DRIFT")
            .ok_or_else(|| "expected FMT_DRIFT repair".to_owned())?;
        assert_eq!(fmt_item.fix_kind, FixKind::Mechanical);
        assert_eq!(fmt_item.edits.len(), 1);
        assert_eq!(fmt_item.edits[0].applicability, "machine_applicable");
        assert_eq!(fmt_item.edits[0].start_byte, 0);
        assert_eq!(fmt_item.edits[0].end_byte, messy.len());

        let json = render_fix_plan_json("sample.sn", &plan);
        assert!(json.contains("\"edits\":["));
        assert!(json.contains("\"applicability\":\"machine_applicable\""));

        let (fixed, applied, skipped) = apply_mechanical_fixes("sample.sn", messy)?;
        assert_eq!(applied, 1);
        assert_eq!(skipped, 0);
        assert_ne!(fixed, messy);
        let recheck = build_fix_plan("sample.sn", &fixed);
        assert!(recheck.is_empty());
        Ok(())
    }

    #[test]
    fn apply_mechanical_fixes_skips_human_approval_items() -> Result<(), String> {
        let items = vec![RepairItem {
            code: "CAP_WIDEN".to_owned(),
            line: 1,
            col: 1,
            fn_name: "f".to_owned(),
            handle: "@fn:0".to_owned(),
            fix_kind: FixKind::CapabilityChange,
            action: "review_effect_grant".to_owned(),
            message: "Effect widened".to_owned(),
            edits: vec![TextEdit {
                start_byte: 0,
                end_byte: 3,
                replacement: "bad".to_owned(),
                applicability: "machine_applicable",
            }],
        }];
        let (out, applied, skipped) = apply_non_fmt_mechanical("abcdef", &items)?;
        assert_eq!(out, "abcdef");
        assert_eq!(applied, 0);
        assert_eq!(skipped, 1);
        Ok(())
    }

    #[test]
    fn render_fix_plan_json_scrubs_secret_in_edit_replacement() {
        let items = vec![RepairItem {
            code: "FMT_DRIFT".to_owned(),
            line: 1,
            col: 1,
            fn_name: String::new(),
            handle: "@file".to_owned(),
            fix_kind: FixKind::Mechanical,
            action: "run_fmt".to_owned(),
            message: "fix".to_owned(),
            edits: vec![TextEdit {
                start_byte: 0,
                end_byte: 1,
                replacement: "SRX-PQC-SK1:canary123456".to_owned(),
                applicability: "machine_applicable",
            }],
        }];
        let json = render_fix_plan_json("secret.sn", &items);
        assert!(json.contains("[REDACTED:K-INV-12]"));
        assert!(!json.contains("canary123456"));
    }

    #[test]
    fn preparse_mechanical_fixes_repair_let_mut_and_unit_skipping_strings_and_comments()
    -> Result<(), String> {
        let broken = "\
// let mut ignored: U64 = 0 -> ()
pub fn noop(x: U64) -> () ! {} {
    let mut acc: U64 = x
    let note: Str = \"let mut kept -> ()\"
    acc += 1
}
";
        let (fixed, applied, _skipped) = apply_mechanical_fixes("trap.sn", broken)?;
        assert!(applied >= 2, "expected >= 2 edits, got {applied}");
        assert!(fixed.contains("// let mut ignored: U64 = 0 -> ()"));
        assert!(fixed.contains("\"let mut kept -> ()\""));
        assert!(fixed.contains("-> Unit"));
        assert!(!fixed.contains("let mut acc"));
        crate::check_source("trap.sn", &fixed).map_err(|e| format!("{e:?}"))?;
        Ok(())
    }
}

#[cfg(test)]
mod inspect_hardening_tests {
    use super::*;

    #[test]
    fn json_escape_escapes_del_c1_bidi_line_seps_and_tags() {
        let escaped = json_escape("a\u{007F}\u{0085}\u{2028}\u{202E}\u{E0001}b");
        assert!(!escaped.contains('\u{007F}'));
        assert!(!escaped.contains('\u{0085}'));
        assert!(!escaped.contains('\u{2028}'));
        assert!(!escaped.contains('\u{202E}'));
        assert!(!escaped.contains('\u{E0001}'));
        assert!(escaped.contains("\\u007f"));
        assert!(escaped.contains("\\u2028"));
        assert!(escaped.contains("\\u202e"));
        assert!(escaped.contains("\\udb40\\udc01"));
    }

    #[test]
    fn budget_reports_unbounded_stack_for_pure_recursion() -> Result<(), String> {
        let src = "pub fn r(n: U32) -> U32 ! {} {\n    if n == 0 { 0 } else { r(n - 1) }\n}\n";
        let module = crate::check_source("r.sn", src).map_err(|e| format!("{e:?}"))?;
        let budget = compute_corpus_budget(&[(&module, src)]);
        assert!(!budget.stack_bounded);
        assert_eq!(budget.recursive_sccs, vec![vec!["r".to_owned()]]);
        assert!(budget.max_stack_path_bytes > 0);
        assert!(!budget.within_rp2350_sram);
        let (json, ok_no_limits) = render_budget_json(&budget, None, None);
        assert!(ok_no_limits);
        assert!(json.contains("\"stack_bounded\":false"));
        assert!(json.contains("\"recursive_sccs\":[[\"r\"]]"));
        assert!(json.contains("\"max_stack_path_bytes\":"));
        let (_, ok_with_limit) = render_budget_json(&budget, None, Some(262_144));
        assert!(
            !ok_with_limit,
            "an unbounded stack must fail any SRAM limit"
        );
        Ok(())
    }

    #[test]
    fn budget_sums_frames_along_worst_call_path() -> Result<(), String> {
        let src = "\
fn leaf(x: U64) -> U64 ! {} {
    let a: [U64; 4] = [x, x, x, x]
    a[0]
}

pub fn top(x: U64) -> U64 ! {} {
    let b: [U64; 2] = [x, x]
    leaf(b[1])
}
";
        let module = crate::check_source("p.sn", src).map_err(|e| format!("{e:?}"))?;
        let budget = compute_corpus_budget(&[(&module, src)]);
        assert!(budget.stack_bounded);
        assert!(budget.recursive_sccs.is_empty());
        assert_eq!(
            budget.max_stack_path,
            vec!["top".to_owned(), "leaf".to_owned()]
        );
        let frames: usize = module
            .functions
            .iter()
            .map(|f| f.frame_layout.frame_bytes + crate::ir::recursion::CALL_OVERHEAD_BYTES)
            .sum();
        assert_eq!(budget.max_stack_path_bytes, frames);
        assert!(budget.within_rp2350_sram);
        Ok(())
    }

    #[test]
    fn fix_plan_and_budget_json_scrub_secret_tokens_in_file_paths() {
        let secret_path = "dir/ghp_1234567890abcdefghijklmnop/app.sn";
        let plan = render_fix_plan_json(secret_path, &[]);
        assert!(!plan.contains("ghp_1234567890abcdefghijklmnop"));
        assert!(plan.contains("[REDACTED"));

        let budget = CorpusBudget {
            files: vec![FileBudget {
                file: secret_path.to_owned(),
                loc: 1,
                bytes: 10,
                estimated_tokens: 3,
                fn_count: 0,
                struct_bytes: 0,
                total_frame_bytes: 0,
                max_fn_frame_bytes: 0,
                max_fn_name: String::new(),
                no_trap_fns: 0,
                requires_guard_fns: 0,
                trap_sites_checked: 0,
                max_stack_path_bytes: 0,
                max_stack_path: vec![secret_path.to_owned()],
                recursive_sccs: Vec::new(),
                stack_bounded: true,
            }],
            total_loc: 1,
            total_bytes: 10,
            total_estimated_tokens: 3,
            total_struct_bytes: 0,
            total_frame_bytes: 0,
            max_fn_frame_bytes: 0,
            max_fn_name: String::new(),
            no_trap_fns: 0,
            requires_guard_fns: 0,
            trap_sites_checked: 0,
            rp2350_sram_limit_bytes: RP2350_STATIC_SRAM_BYTES,
            within_rp2350_sram: true,
            advisory: true,
            core0_frame_bytes: 0,
            core1_frame_bytes: 0,
            dual_isr_bytes: DEFAULT_DUAL_ISR_BYTES,
            spsc_ring_bytes: 0,
            static_data_bss_bytes: 0,
            crypto_arena_bytes: MCU_CRYPTO_ARENA_MAX_BYTES,
            rp2350_estimated_sram_bytes: DEFAULT_DUAL_ISR_BYTES + MCU_CRYPTO_ARENA_MAX_BYTES,
            max_stack_path_bytes: 0,
            max_stack_path: Vec::new(),
            recursive_sccs: vec![vec![secret_path.to_owned()]],
            stack_bounded: false,
        };
        let (json, ok) = render_budget_json(&budget, None, None);
        assert!(ok);
        assert!(!json.contains("ghp_1234567890abcdefghijklmnop"));
        assert!(json.contains("[REDACTED"));
    }

    #[test]
    fn apply_mechanical_fixes_removes_builtin_and_effect_uses_preserving_stdlib_items()
    -> Result<(), String> {
        let src = "\
use sn_base::crypto::ct_eq
use sn_base::Handle
use sn_base::crypto::PqcKem
use sn_base::slice::Unit
use sn_base::slice::ArenaSlice
use sn_base::math::trap_add_u64

pub fn ok() -> U32 ! {} {
    0
}
";
        let (fixed, applied, _skipped) = apply_mechanical_fixes("uses.sn", src)?;
        assert!(applied >= 4, "expected >= 4 edits, got {applied}");
        assert!(!fixed.contains("use sn_base::crypto::ct_eq"));
        assert!(!fixed.contains("use sn_base::Handle"));
        assert!(!fixed.contains("use sn_base::crypto::PqcKem"));
        assert!(!fixed.contains("use sn_base::slice::Unit"));
        assert!(fixed.contains("use sn_base::slice::ArenaSlice"));
        assert!(fixed.contains("use sn_base::math::trap_add_u64"));
        assert!(fixed.contains("pub fn ok() -> U32 ! {} {"));
        Ok(())
    }

    #[test]
    fn json_escape_covers_soft_hyphen_cgj_and_utf16_surrogates() {
        let escaped = json_escape("x\u{00AD}\u{034F}\u{E0001}y");
        assert_eq!(escaped, "x\\u00ad\\u034f\\udb40\\udc01y");
    }

    #[test]
    fn scrub_secret_text_redacts_invisible_obfuscated_secrets() {
        let ghp = scrub_secret_text("tok=ghp_\u{200B}1234567890abcdef");
        assert_eq!(ghp, "tok=[REDACTED:K-INV-12]");
        let pqc = scrub_secret_text("SRX-PQC-\u{FEFF}SK1:canary123456");
        assert_eq!(pqc, "[REDACTED:K-INV-12]");
        assert_eq!(scrub_secret_text("plain\u{200B}note"), "plain\u{200B}note");
        assert_eq!(scrub_secret_text("plain text"), "plain text");
        let mixed = scrub_secret_text("a=ghp_123 b=sk_\u{200B}live_456");
        assert_eq!(mixed, "a=[REDACTED:K-INV-12] b=[REDACTED:K-INV-12]");
    }

    #[test]
    fn render_fix_plan_json_scrubs_code_handle_action_and_applicability() {
        let items = vec![RepairItem {
            code: "ghp_secretcode01".to_owned(),
            line: 1,
            col: 1,
            fn_name: String::new(),
            handle: "sk_live_handle01".to_owned(),
            fix_kind: FixKind::Mechanical,
            action: "rk_live_action01".to_owned(),
            message: "msg".to_owned(),
            edits: vec![TextEdit {
                start_byte: 0,
                end_byte: 1,
                replacement: "x".to_owned(),
                applicability: "machine_applicable",
            }],
        }];
        let json = render_fix_plan_json("a.sn", &items);
        assert!(!json.contains("ghp_secretcode01"));
        assert!(!json.contains("sk_live_handle01"));
        assert!(!json.contains("rk_live_action01"));
        assert!(json.matches("[REDACTED:K-INV-12]").count() >= 3);
    }

    #[test]
    fn preparse_mechanical_repairs_ignore_numeric_and_handle_utf8_escape() {
        let src = "let mut 123\nlet s: Str = \"\\\u{00E9} let mut x\"\nlet mut y: U64 = 1\n";
        let repairs = build_preparse_mechanical_repairs(src);
        assert_eq!(repairs.len(), 1);
        assert_eq!(repairs[0].line, 3);
        assert_eq!(repairs[0].code, crate::catalog::DIAG_MECH_LET_MUT);
    }

    #[test]
    fn fix_plan_keeps_builtin_use_with_lone_cr_and_strips_extra_spaces() {
        let lone_cr = "use sn_base::Handle\rpub fn keep() -> U32 ! {} { 0 }\n";
        let plan_cr = build_fix_plan("cr.sn", lone_cr);
        assert!(
            !plan_cr
                .iter()
                .any(|r| r.code == crate::catalog::DIAG_MECH_BUILTIN_USE)
        );

        let spaced = "use  sn_base::Handle\npub fn keep() -> U32 ! {} { 0 }\n";
        let plan_sp = build_fix_plan("sp.sn", spaced);
        assert!(
            plan_sp
                .iter()
                .any(|r| r.code == crate::catalog::DIAG_MECH_BUILTIN_USE)
        );
    }

    #[test]
    fn scrub_secret_text_and_source_map_block_split_secrets_and_keep_crlf() {
        let cases = [
            "SRX-SECRET:tok_direct_1",
            "Bearer jwt_direct_2",
            "SRX-PQC-\x1b[31mSK1:canary_ansi",
            "SRX-PQC-\u{009B}31mSK1:canary_c1",
            "SRX-PQC-\rSK1:canary_cr",
            "SRX-PQC-\u{3164}SK1:canary_filler",
        ];
        for sample in cases {
            let scrubbed = scrub_secret_text(sample);
            assert!(
                scrubbed.contains("[REDACTED:K-INV-12]"),
                "expected redaction for {sample:?}, got {scrubbed:?}"
            );
            assert!(
                c11::scrub_source_map_for_diagnostics(sample).is_err(),
                "expected source map rejection for {sample:?}"
            );
        }
        assert_eq!(scrub_secret_text("line1\r\nline2"), "line1\r\nline2");
        assert_eq!(
            scrub_secret_text("tok=sk_live\0_nul_tok"),
            "tok=[REDACTED:K-INV-12]"
        );
        assert_eq!(
            scrub_secret_text("tok=gh\x08p_bs_tok"),
            "tok=[REDACTED:K-INV-12]"
        );
        assert_eq!(
            scrub_secret_text("tok=SRX-PQC-\x07SK1:bel_tok"),
            "tok=[REDACTED:K-INV-12]"
        );
    }

    #[test]
    fn scrub_and_strip_blocks_csi_and_esc_prefixed_secrets() {
        assert_eq!(
            scrub_and_strip_terminal_escapes("\x1b[31\nsk_live_csi_newline"),
            "\n[REDACTED:K-INV-12]"
        );
        assert_eq!(
            scrub_and_strip_terminal_escapes("\u{009B}SRX-PQC-SK1:csi_canary"),
            "[REDACTED:K-INV-12]"
        );
        assert_eq!(
            scrub_and_strip_terminal_escapes("\x1b[AKIA1234567890ABCDEF"),
            "[REDACTED:K-INV-12]"
        );
        assert_eq!(
            scrub_and_strip_terminal_escapes("\x1bSRX-PQC-SK1:esc_canary"),
            "[REDACTED:K-INV-12]"
        );
        assert_eq!(
            scrub_and_strip_terminal_escapes("SRX-PQC-\x1b(BSK1:nf_secret"),
            "[REDACTED:K-INV-12]"
        );
        assert_eq!(
            scrub_and_strip_terminal_escapes("a\u{009B}SRX-PQC-SK1:tok1 ghp_\x1b[31mtok2"),
            "a[REDACTED:K-INV-12] [REDACTED:K-INV-12]"
        );
        assert_eq!(
            scrub_and_strip_terminal_escapes(
                "SRX-PQC-\rSK1:cr_cli_secret Bea\x1b[31mrer tok_cli_bearer Bearer  multi_cli_tok Bearer\ttab_cli_tok"
            ),
            "[REDACTED:K-INV-12] [REDACTED:K-INV-12] [REDACTED:K-INV-12] [REDACTED:K-INV-12]"
        );
        assert_eq!(
            scrub_and_strip_terminal_escapes("\u{009B}Bearer csi_bearer_tok"),
            "[REDACTED:K-INV-12]"
        );
    }
}
