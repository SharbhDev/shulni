//! Track 4 Phase 1.5 empirical benchmark runner for `sn-asset-gen` (`design/rfc-sn-asset-gen.md`).
//!
//! Subcommand:
//! `cargo xtask bench asset-gen [--self-test] [--iters <n>] [--warmup <n>] [--srx-sn <bin>] [--sn-asset-gen <bin>] [--fixtures <csv-list>] [--json-out <path>]`
//!
//! Measures:
//! - Offline generator latency (`sn-asset-gen` and `sn-asset-gen --check`) and emitted `.sn` size.
//! - `(a)` `Tier 0` `srx-sn check` latency vs. `G1` (`p99 <= 100.0 ms`).
//! - `(b)` `Backend Tier 1` C11/C23/C++23 emission, compile time, and `.o` size, plus
//!   `static_c11_o2` control and probed C23 `#embed` (`c23_embed_o2`).
//! - `(c)` `Backend Tier 2` `wasm32` raw/gzip size, Section 5 Memory and Section 11 Data headroom,
//!   and optional `node` `G10` parity check.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::bench::{
    TempDirGuard, ensure_real_parent_dir, json_str, locate_or_build_srx_sn, next_flag_value,
    parse_usize_flag, percentile_ns, resolve_input_path, run_cmd_first_line,
    validate_bench_input_path, validate_bench_output_path, write_atomic_nofollow,
};
use crate::sha256::sha256_hex;

pub const PROFILE_HOST_OS_SLAB: &str = "host-os-slab";
pub const MAX_TOTAL_RODATA_BYTES: usize = 262_144;
pub const G1_LIMIT_P99_MS: f64 = 100.0;
pub const EMBED_MIN_GAIN_PCT: f64 = 2.0;
pub const WASM_DATA_SEGMENT_BASE: u64 = 524_288;
pub const WASM_PAGE_BYTES: u64 = 65_536;
pub const CSV_MAX_ROWS: usize = 4_096;
pub const CSV_MAX_COLS: usize = 32;
pub const CSV_BOOL_ROW_BYTES: usize = 32;
pub const CSV_MIXED_ROW_BYTES: usize = 64;

const DEFAULT_ITERS: usize = 10;
const DEFAULT_WARMUP: usize = 2;
const MAX_ITERS: usize = 200;
const MAX_WARMUP: usize = 50;
const MAX_SUBPROCESS_STDERR_BYTES: usize = 1_024;
const MAX_ERR_TOKEN_BYTES: usize = 64;
const NODE_TIMEOUT: Duration = Duration::from_secs(10);
const CMD_TIMEOUT: Duration = Duration::from_secs(20);

const ALL_FIXTURES: [&str; 8] = [
    "raw_32k",
    "raw_64k",
    "raw_256k",
    "raw_32k_u64",
    "raw_64k_u64",
    "raw_256k_u64",
    "csv_4096x32_bool",
    "csv_4096x32_mixed",
];

const SECRET_PREFIXES: &[&str] = &[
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
    "-----BEGIN ",
    "Bearer ",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FixtureKind {
    RawBytes,
    RawBytesU64,
    CsvBool,
    CsvMixed,
}

impl FixtureKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::RawBytes => "raw_bytes",
            Self::RawBytesU64 => "raw_bytes_u64",
            Self::CsvBool | Self::CsvMixed => "csv",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FixtureSpec {
    pub id: &'static str,
    pub kind: FixtureKind,
    pub logical_bytes: usize,
    pub asset_name: &'static str,
}

pub const FIXTURE_SPECS: [FixtureSpec; 8] = [
    FixtureSpec {
        id: "raw_32k",
        kind: FixtureKind::RawBytes,
        logical_bytes: 32_768,
        asset_name: "raw_lut",
    },
    FixtureSpec {
        id: "raw_64k",
        kind: FixtureKind::RawBytes,
        logical_bytes: 65_536,
        asset_name: "raw_lut",
    },
    FixtureSpec {
        id: "raw_256k",
        kind: FixtureKind::RawBytes,
        logical_bytes: 262_144,
        asset_name: "raw_lut",
    },
    FixtureSpec {
        id: "raw_32k_u64",
        kind: FixtureKind::RawBytesU64,
        logical_bytes: 32_768,
        asset_name: "raw_lut",
    },
    FixtureSpec {
        id: "raw_64k_u64",
        kind: FixtureKind::RawBytesU64,
        logical_bytes: 65_536,
        asset_name: "raw_lut",
    },
    FixtureSpec {
        id: "raw_256k_u64",
        kind: FixtureKind::RawBytesU64,
        logical_bytes: 262_144,
        asset_name: "raw_lut",
    },
    FixtureSpec {
        id: "csv_4096x32_bool",
        kind: FixtureKind::CsvBool,
        logical_bytes: CSV_MAX_ROWS * CSV_BOOL_ROW_BYTES,
        asset_name: "tbl_bool",
    },
    FixtureSpec {
        id: "csv_4096x32_mixed",
        kind: FixtureKind::CsvMixed,
        logical_bytes: CSV_MAX_ROWS * CSV_MIXED_ROW_BYTES,
        asset_name: "tbl_mixed",
    },
];

#[derive(Debug, Clone, PartialEq, Eq)]
struct ParsedArgs {
    help: bool,
    self_test: bool,
    iters: usize,
    warmup: usize,
    srx_sn: Option<PathBuf>,
    sn_asset_gen: Option<PathBuf>,
    fixtures: Vec<FixtureSpec>,
    json_out: Option<PathBuf>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct TimingTriplet {
    p50_ms: f64,
    p95_ms: f64,
    p99_ms: f64,
}

impl TimingTriplet {
    fn from_ns(samples: &[u128]) -> Self {
        Self {
            p50_ms: percentile_ns(samples, 50),
            p95_ms: percentile_ns(samples, 95),
            p99_ms: percentile_ns(samples, 99),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WasmMemInfo {
    pub min_pages: u64,
    pub max_pages: Option<u64>,
    pub min_bytes: u64,
    pub max_bytes: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WasmDataInfo {
    pub segment_count: usize,
    pub active_segments: usize,
    pub passive_segments: usize,
    pub total_payload_bytes: u64,
    pub max_end_offset: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WasmSectionReport {
    pub memory: Option<WasmMemInfo>,
    pub data: WasmDataInfo,
    pub headroom_to_base_bytes: Option<u64>,
    pub headroom_initial_mem_bytes: Option<u64>,
}

#[derive(Debug, Clone)]
struct CompileLaneResult {
    status: &'static str,
    timing: Option<TimingTriplet>,
    obj_bytes: Option<u64>,
    embed_active: Option<bool>,
    reason: Option<String>,
}

impl CompileLaneResult {
    fn unmeasured(reason: impl Into<String>) -> Self {
        Self {
            status: "unmeasured",
            timing: None,
            obj_bytes: None,
            embed_active: None,
            reason: Some(reason.into()),
        }
    }

    fn error(detail: impl Into<String>, embed_active: Option<bool>) -> Self {
        Self {
            status: "error",
            timing: None,
            obj_bytes: None,
            embed_active,
            reason: Some(detail.into()),
        }
    }
}

#[derive(Debug, Clone)]
struct GeneratorResult {
    status: &'static str,
    gen_timing: Option<TimingTriplet>,
    check_timing: Option<TimingTriplet>,
    reason: Option<String>,
}

#[derive(Debug, Clone)]
struct Tier0Result {
    status: &'static str,
    timing: Option<TimingTriplet>,
    within_100ms: Option<bool>,
    detail: Option<String>,
}

#[derive(Debug, Clone)]
struct EmitC11Result {
    status: &'static str,
    timing: Option<TimingTriplet>,
    c_bytes: Option<u64>,
    h_bytes: Option<u64>,
    detail: Option<String>,
}

#[derive(Debug, Clone)]
struct Tier2Result {
    status: &'static str,
    timing: Option<TimingTriplet>,
    wasm_bytes: Option<u64>,
    wasm_gzip_bytes: Option<u64>,
    sections: Option<WasmSectionReport>,
    node_g10_parity: &'static str,
    node_detail: Option<String>,
    detail: Option<String>,
}

#[derive(Debug, Clone)]
struct FixtureReceipt {
    spec: FixtureSpec,
    source_bytes: Option<u64>,
    source_sha256: Option<String>,
    sn_bytes: u64,
    sn_lines: usize,
    generator: GeneratorResult,
    tier0: Tier0Result,
    emit_c11: EmitC11Result,
    sn_c11_o2: CompileLaneResult,
    sn_c23_o2: CompileLaneResult,
    sn_cpp23_o2: CompileLaneResult,
    gcc_c11_o2: CompileLaneResult,
    gcc_c23_o2: CompileLaneResult,
    gcc_static_c11_o2: CompileLaneResult,
    gcc_c23_embed_o2: CompileLaneResult,
    msvc_c11_o2: CompileLaneResult,
    msvc_cpp23_o2: CompileLaneResult,
    msvc_static_c11_o2: CompileLaneResult,
    msvc_embed_fallback_o2: CompileLaneResult,
    static_c11_o2: CompileLaneResult,
    c23_embed_o2: CompileLaneResult,
    tier2: Tier2Result,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GateDecision {
    pub gate_a_g1_breach: bool,
    pub gate_a_worst_fixture: Option<String>,
    pub gate_a_worst_p99_ms: Option<f64>,
    pub gate_b_embed_gain_ge_2pct: bool,
    pub gate_b_max_gain_vs_static_pct: Option<f64>,
    pub gate_b_max_gain_vs_sn_pct: Option<f64>,
    pub gate_c_wasm_ok: bool,
    pub gate_c_parity_ok: bool,
    pub phase2a_verdict: &'static str,
    pub phase2a_reason: &'static str,
}

#[derive(Debug, Clone)]
struct RawComparison {
    base_id: &'static str,
    u64_sn_bytes_pct: Option<f64>,
    u64_tier0_p50_pct: Option<f64>,
    u64_tier0_p99_pct: Option<f64>,
    u64_c11_compile_p50_pct: Option<f64>,
    u64_c11_obj_bytes_pct: Option<f64>,
    embed_vs_static_compile_p50_pct: Option<f64>,
    embed_vs_static_obj_bytes_pct: Option<f64>,
    gcc_embed_vs_static_compile_p50_pct: Option<f64>,
    gcc_embed_vs_static_obj_bytes_pct: Option<f64>,
    embed_vs_sn_compile_p50_pct: Option<f64>,
    embed_vs_sn_obj_bytes_pct: Option<f64>,
}

fn scrub_snippet(raw: &[u8]) -> String {
    let text = String::from_utf8_lossy(raw);
    crate::scrub_terminal_text(text.trim(), MAX_SUBPROCESS_STDERR_BYTES, true)
}

fn fmt_f64(val: Option<f64>) -> String {
    val.filter(|v| v.is_finite())
        .map_or_else(|| "null".to_owned(), |v| format!("{v:.3}"))
}

fn fmt_pct(val: Option<f64>) -> String {
    val.filter(|v| v.is_finite())
        .map_or_else(|| "null".to_owned(), |v| format!("{v:.2}"))
}

fn fmt_u64(val: Option<u64>) -> String {
    val.map_or_else(|| "null".to_owned(), |v| v.to_string())
}

fn fmt_bool(val: Option<bool>) -> String {
    val.map_or_else(|| "null".to_owned(), |v| v.to_string())
}

fn fmt_str(val: Option<&str>) -> String {
    val.map_or_else(|| "null".to_owned(), json_str)
}

/// Positive gain means `candidate` is smaller or faster than `baseline`.
pub fn gain_pct(baseline: f64, candidate: f64) -> Option<f64> {
    if !baseline.is_finite() || !candidate.is_finite() || baseline <= 0.0 {
        return None;
    }
    Some(((baseline - candidate) / baseline) * 100.0)
}

fn next_splitmix64(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

fn starts_with_ignore_ascii_case(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.len() >= needle.len()
        && haystack[..needle.len()]
            .iter()
            .zip(needle.iter())
            .all(|(a, b)| a.eq_ignore_ascii_case(b))
}

/// Returns `true` if any `K-INV-12` secret prefix occurs case-insensitively in `bytes`.
pub fn contains_secret_prefix(bytes: &[u8]) -> bool {
    (0..bytes.len()).any(|i| {
        SECRET_PREFIXES
            .iter()
            .any(|p| starts_with_ignore_ascii_case(&bytes[i..], p.as_bytes()))
    })
}

fn scrub_secret_prefixes_inplace(bytes: &mut [u8]) {
    for i in 0..bytes.len() {
        for prefix in SECRET_PREFIXES {
            let p = prefix.as_bytes();
            if bytes.len() - i >= p.len() && starts_with_ignore_ascii_case(&bytes[i..], p) {
                bytes[i] ^= 0x55;
            }
        }
    }
}

/// Generates deterministic `K-INV-12`-free pseudo-random raw payload bytes.
pub fn generate_raw_payload(len: usize, seed: u64) -> Vec<u8> {
    let mut state = seed ^ (len as u64).wrapping_mul(0x517c_c1b7_2722_0a95);
    let mut out = Vec::with_capacity(len);
    while out.len() < len {
        for b in next_splitmix64(&mut state).to_le_bytes() {
            if out.len() >= len {
                break;
            }
            out.push(b);
        }
    }
    for _ in 0..4 {
        if !contains_secret_prefix(&out) {
            break;
        }
        scrub_secret_prefixes_inplace(&mut out);
    }
    out
}

/// Generates compact `.sn` source storing `bytes` as little-endian `[U64; N/8]` words (4/line).
pub fn format_raw_u64_sn(name: &str, bytes: &[u8], source_sha256: &str) -> Result<String, String> {
    if bytes.is_empty() || !bytes.len().is_multiple_of(8) {
        return Err(format!(
            "raw_u64 payload length ({}) must be a positive multiple of 8",
            bytes.len()
        ));
    }
    let upper = name.to_ascii_uppercase();
    let len = bytes.len();
    let word_count = len / 8;
    let mut out = String::with_capacity(word_count.saturating_mul(22).saturating_add(512));
    let _ = writeln!(
        out,
        "// sn-asset-gen-bench-u64 v1 | name={name} | kind=raw_bytes_u64 | src_sha256={source_sha256} | rodata_bytes={len}"
    );
    let _ = writeln!(out, "pub const {upper}_LEN: U32 = {len}");
    let _ = writeln!(out, "pub const {upper}_WORD_COUNT: U32 = {word_count}");
    let _ = writeln!(out);
    let _ = writeln!(out, "pub const {upper}_WORDS: [U64; {word_count}] = [");
    let words: Vec<u64> = bytes
        .as_chunks::<8>()
        .0
        .iter()
        .map(|&c| u64::from_le_bytes(c))
        .collect();
    for (chunk_idx, chunk) in words.chunks(4).enumerate() {
        let _ = write!(out, "    ");
        for (i, w) in chunk.iter().enumerate() {
            if i > 0 {
                let _ = write!(out, ", ");
            }
            let _ = write!(out, "0x{w:016x}");
        }
        if (chunk_idx + 1) * 4 >= word_count {
            let _ = writeln!(out);
        } else {
            let _ = writeln!(out, ",");
        }
    }
    let _ = writeln!(out, "]");
    let _ = writeln!(out);
    let _ = writeln!(out, "@no_trap");
    let _ = writeln!(
        out,
        "pub fn {name}_byte(idx: U32) -> U8 ! {{}} requires idx < {upper}_LEN else 0 {{"
    );
    let _ = writeln!(out, "    let wi: U32 = idx >> 3");
    let _ = writeln!(out, "    let sh: U32 = (idx & 7) << 3");
    let _ = writeln!(out, "    let word: U64 = {upper}_WORDS[wi]");
    let _ = writeln!(out, "    as_u8_wrap((word >> sh) & 255)");
    let _ = writeln!(out, "}}");
    Ok(out)
}

/// Generates `csv_4096x32_bool` (`4,096` rows x `32` `Bool` cols = `131,072 B` exact).
pub fn generate_csv_bool(rows: usize) -> String {
    let mut out = String::with_capacity(rows.saturating_mul(180).saturating_add(512));
    for c in 0..CSV_MAX_COLS {
        if c > 0 {
            out.push(',');
        }
        let _ = write!(out, "c{c}:Bool");
    }
    out.push('\n');
    let mut state = 0x1357_9bdf_2468_ace0u64;
    for r in 0..rows {
        let mut bits = next_splitmix64(&mut state) ^ (r as u64);
        for c in 0..CSV_MAX_COLS {
            if c > 0 {
                out.push(',');
            }
            out.push_str(if (bits & 1) == 0 { "false" } else { "true" });
            bits >>= 1;
        }
        out.push('\n');
    }
    out
}

/// Generates `csv_4096x32_mixed` (`1 I64 + 8 U32 + 1 [U8; 2] + 22 Bool` = `64 B`/row, 0 pad,
/// `4,096` rows = `262,144 B` exact).
pub fn generate_csv_mixed(rows: usize) -> String {
    let mut out = String::with_capacity(rows.saturating_mul(180).saturating_add(512));
    out.push_str("id:I64");
    for u in 0..8 {
        let _ = write!(out, ",u{u}:U32");
    }
    out.push_str(",tag:[U8; 2]");
    for b in 0..22 {
        let _ = write!(out, ",b{b}:Bool");
    }
    out.push('\n');
    let mut state = 0xfedc_ba98_7654_3210u64;
    for r in 0..rows {
        let v = next_splitmix64(&mut state);
        let id = (r as i64).wrapping_sub(2_048);
        let _ = write!(out, "{id}");
        for u in 0..8u64 {
            let val = ((v >> (u * 4)) & 0xFFFF) as u32 + (r as u32);
            let _ = write!(out, ",{val}");
        }
        let t0 = b'a' + ((r % 26) as u8);
        let t1 = b'0' + (((r / 26) % 10) as u8);
        let _ = write!(out, ",\"{}{}\"", t0 as char, t1 as char);
        let mut bits = v ^ (r as u64).rotate_left(7);
        for _ in 0..22 {
            out.push_str(if (bits & 1) == 0 { ",false" } else { ",true" });
            bits >>= 1;
        }
        out.push('\n');
    }
    out
}

/// Computes natural C11 struct byte size for a sequence of `(size, align)` fields.
pub fn aligned_struct_bytes(fields: &[(usize, usize)]) -> usize {
    let mut offset = 0usize;
    let mut max_align = 1usize;
    for &(size, align) in fields {
        let rem = offset % align;
        if rem != 0 {
            offset = offset.saturating_add(align - rem);
        }
        offset = offset.saturating_add(size);
        if align > max_align {
            max_align = align;
        }
    }
    let rem = offset % max_align;
    if rem != 0 {
        offset = offset.saturating_add(max_align - rem);
    }
    offset
}

fn mixed_layout() -> Vec<(usize, usize)> {
    let mut fields = Vec::with_capacity(CSV_MAX_COLS);
    fields.push((8, 8));
    fields.extend(std::iter::repeat_n((4, 4), 8));
    fields.push((2, 1));
    fields.extend(std::iter::repeat_n((1, 1), 22));
    fields
}

fn read_leb_u64(bytes: &[u8], pos: &mut usize) -> Result<u64, String> {
    let mut result = 0u64;
    let mut shift = 0u32;
    loop {
        let &byte = bytes
            .get(*pos)
            .ok_or_else(|| "truncated LEB128 integer".to_owned())?;
        *pos += 1;
        if shift >= 64 || (shift == 63 && (byte & 0x7E) != 0) {
            return Err("LEB128 u64 overflow".to_owned());
        }
        result |= ((byte & 0x7F) as u64) << shift;
        if (byte & 0x80) == 0 {
            return Ok(result);
        }
        shift += 7;
    }
}

fn read_leb_u32(bytes: &[u8], pos: &mut usize) -> Result<u32, String> {
    u32::try_from(read_leb_u64(bytes, pos)?).map_err(|_| "LEB128 u32 overflow".to_owned())
}

fn read_leb_i32(bytes: &[u8], pos: &mut usize) -> Result<i32, String> {
    let mut result = 0i64;
    let mut shift = 0u32;
    let last = loop {
        let &byte = bytes
            .get(*pos)
            .ok_or_else(|| "truncated signed LEB128 integer".to_owned())?;
        *pos += 1;
        if shift >= 35 {
            return Err("signed LEB128 i32 overflow".to_owned());
        }
        result |= ((byte & 0x7F) as i64) << shift;
        shift += 7;
        if (byte & 0x80) == 0 {
            break byte;
        }
    };
    if shift < 64 && (last & 0x40) != 0 {
        result |= !0i64 << shift;
    }
    i32::try_from(result).map_err(|_| "signed LEB128 i32 out of range".to_owned())
}

fn parse_const_expr(bytes: &[u8], pos: &mut usize, end: usize) -> Result<Option<u64>, String> {
    let mut simple_i32: Option<u64> = None;
    let mut op_count = 0usize;
    while *pos < end {
        let op = bytes[*pos];
        *pos += 1;
        match op {
            0x0B => return Ok((op_count == 1).then_some(simple_i32).flatten()),
            0x41 => {
                simple_i32 = u64::try_from(read_leb_i32(bytes, pos)?).ok();
                op_count += 1;
            }
            0x42 => {
                let _ = read_leb_u64(bytes, pos)?;
                simple_i32 = None;
                op_count += 1;
            }
            0x43 => {
                if *pos + 4 > end {
                    return Err("truncated f32.const in WASM init expr".to_owned());
                }
                *pos += 4;
                simple_i32 = None;
                op_count += 1;
            }
            0x44 => {
                if *pos + 8 > end {
                    return Err("truncated f64.const in WASM init expr".to_owned());
                }
                *pos += 8;
                simple_i32 = None;
                op_count += 1;
            }
            0x23 => {
                let _ = read_leb_u32(bytes, pos)?;
                simple_i32 = None;
                op_count += 1;
            }
            other => return Err(format!("unsupported WASM init expr opcode 0x{other:02x}")),
        }
    }
    Err("unterminated WASM init expr".to_owned())
}

/// Pure-Rust LEB128 parser for WASM Section 5 (Memory) and Section 11 (Data).
pub fn parse_wasm_sections(bytes: &[u8]) -> Result<WasmSectionReport, String> {
    if bytes.len() < 8 || &bytes[0..4] != b"\0asm" || bytes[4..8] != [1, 0, 0, 0] {
        return Err("invalid WASM header (expected \\0asm version 1)".to_owned());
    }
    let mut pos = 8usize;
    let mut memory: Option<WasmMemInfo> = None;
    let mut data = WasmDataInfo {
        segment_count: 0,
        active_segments: 0,
        passive_segments: 0,
        total_payload_bytes: 0,
        max_end_offset: None,
    };

    while pos < bytes.len() {
        let sec_id = bytes[pos];
        pos += 1;
        let sec_len = read_leb_u32(bytes, &mut pos)? as usize;
        let sec_end = pos
            .checked_add(sec_len)
            .ok_or_else(|| "WASM section length overflow".to_owned())?;
        if sec_end > bytes.len() {
            return Err("truncated WASM section payload".to_owned());
        }
        let mut sp = pos;
        match sec_id {
            5 => {
                if read_leb_u32(bytes, &mut sp)? > 0 {
                    let &flags = bytes
                        .get(sp)
                        .ok_or_else(|| "truncated WASM memory limits".to_owned())?;
                    sp += 1;
                    let min_pages = read_leb_u64(bytes, &mut sp)?;
                    let max_pages = if (flags & 0x01) != 0 {
                        Some(read_leb_u64(bytes, &mut sp)?)
                    } else {
                        None
                    };
                    memory = Some(WasmMemInfo {
                        min_pages,
                        max_pages,
                        min_bytes: min_pages.saturating_mul(WASM_PAGE_BYTES),
                        max_bytes: max_pages.map(|p| p.saturating_mul(WASM_PAGE_BYTES)),
                    });
                }
            }
            11 => {
                let count = read_leb_u32(bytes, &mut sp)? as usize;
                data.segment_count = count;
                for _ in 0..count {
                    let mode = read_leb_u32(bytes, &mut sp)?;
                    let offset_opt = match mode {
                        0 => {
                            data.active_segments += 1;
                            parse_const_expr(bytes, &mut sp, sec_end)?
                        }
                        1 => {
                            data.passive_segments += 1;
                            None
                        }
                        2 => {
                            data.active_segments += 1;
                            let _ = read_leb_u32(bytes, &mut sp)?;
                            parse_const_expr(bytes, &mut sp, sec_end)?
                        }
                        other => return Err(format!("invalid WASM data segment mode {other}")),
                    };
                    let init_len = read_leb_u32(bytes, &mut sp)? as u64;
                    let next_sp = sp
                        .checked_add(init_len as usize)
                        .ok_or_else(|| "WASM data payload length overflow".to_owned())?;
                    if next_sp > sec_end {
                        return Err("truncated WASM data segment bytes".to_owned());
                    }
                    sp = next_sp;
                    data.total_payload_bytes = data.total_payload_bytes.saturating_add(init_len);
                    if let Some(off) = offset_opt {
                        let end_off = off.saturating_add(init_len);
                        data.max_end_offset =
                            Some(data.max_end_offset.map_or(end_off, |cur| cur.max(end_off)));
                    }
                }
            }
            _ => {}
        }
        pos = sec_end;
    }

    let headroom_to_base_bytes =
        Some(WASM_DATA_SEGMENT_BASE.saturating_sub(data.total_payload_bytes));
    let headroom_initial_mem_bytes = memory.as_ref().map(|m| match data.max_end_offset {
        Some(end_off) => m.min_bytes.saturating_sub(end_off),
        None => m
            .min_bytes
            .saturating_sub(WASM_DATA_SEGMENT_BASE.saturating_add(data.total_payload_bytes)),
    });

    Ok(WasmSectionReport {
        memory,
        data,
        headroom_to_base_bytes,
        headroom_initial_mem_bytes,
    })
}

/// Evaluates Phase 1.5 Gate A (`G1`), Gate B (`>= 2%` `#embed` gain), and Gate C (WASM).
pub fn evaluate_phase15_gates(
    tier0_p99s: &[(&str, f64)],
    embed_vs_static_gains: &[f64],
    embed_vs_sn_gains: &[f64],
    wasm_headroom_ok: bool,
    wasm_parity_ok: bool,
) -> GateDecision {
    let mut worst_fixture: Option<String> = None;
    let mut worst_p99: Option<f64> = None;
    for &(id, p99) in tier0_p99s {
        if p99.is_finite() && worst_p99.is_none_or(|cur| p99 > cur) {
            worst_p99 = Some(p99);
            worst_fixture = Some(id.to_owned());
        }
    }
    let gate_a_g1_breach = worst_p99.is_some_and(|p99| p99 > G1_LIMIT_P99_MS);
    let max_static = embed_vs_static_gains
        .iter()
        .copied()
        .filter(|v| v.is_finite())
        .reduce(f64::max);
    let max_sn = embed_vs_sn_gains
        .iter()
        .copied()
        .filter(|v| v.is_finite())
        .reduce(f64::max);
    let gate_b_embed_gain_ge_2pct = max_static.is_some_and(|g| g >= EMBED_MIN_GAIN_PCT)
        || max_sn.is_some_and(|g| g >= EMBED_MIN_GAIN_PCT);
    let (phase2a_verdict, phase2a_reason) = match (gate_a_g1_breach, gate_b_embed_gain_ge_2pct) {
        (true, true) => ("go", "g1_breached_and_embed_gain_ge_2pct"),
        (false, false) => ("no_go", "g1_within_100ms_and_embed_gain_lt_2pct"),
        (false, true) => ("no_go", "g1_within_100ms_phase2a_not_triggered"),
        (true, false) => ("no_go", "embed_gain_lt_2pct_phase2a_not_triggered"),
    };
    GateDecision {
        gate_a_g1_breach,
        gate_a_worst_fixture: worst_fixture,
        gate_a_worst_p99_ms: worst_p99,
        gate_b_embed_gain_ge_2pct,
        gate_b_max_gain_vs_static_pct: max_static,
        gate_b_max_gain_vs_sn_pct: max_sn,
        gate_c_wasm_ok: wasm_headroom_ok,
        gate_c_parity_ok: wasm_parity_ok,
        phase2a_verdict,
        phase2a_reason,
    }
}

fn parse_fixtures_list(raw: &str) -> Result<Vec<FixtureSpec>, String> {
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    for tok in raw.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        let Some(spec) = FIXTURE_SPECS.iter().copied().find(|f| f.id == tok) else {
            let safe = crate::scrub_terminal_text(tok, MAX_ERR_TOKEN_BYTES, false);
            return Err(format!(
                "unknown fixture '{safe}' (expected one of {})",
                ALL_FIXTURES.join(",")
            ));
        };
        if seen.insert(spec.id) {
            out.push(spec);
        }
    }
    if out.is_empty() {
        return Err("--fixtures must name at least one fixture".to_owned());
    }
    Ok(out)
}

fn parse_args(repo_root: &Path, args: &[String]) -> Result<ParsedArgs, String> {
    let mut p = ParsedArgs {
        help: false,
        self_test: false,
        iters: DEFAULT_ITERS,
        warmup: DEFAULT_WARMUP,
        srx_sn: None,
        sn_asset_gen: None,
        fixtures: FIXTURE_SPECS.to_vec(),
        json_out: None,
    };
    let mut seen = BTreeSet::new();
    let mut i = 0usize;
    while i < args.len() {
        let flag = args[i].as_str();
        match flag {
            "-h" | "--help" => p.help = true,
            "--self-test" => {
                if !seen.insert(flag) {
                    return Err("Duplicate asset-gen flag: '--self-test'".to_owned());
                }
                p.self_test = true;
            }
            "--iters" => {
                if !seen.insert(flag) {
                    return Err("Duplicate asset-gen flag: '--iters'".to_owned());
                }
                p.iters = parse_usize_flag(&next_flag_value(args, &mut i, flag)?, flag)?;
                if p.iters == 0 || p.iters > MAX_ITERS {
                    return Err(format!("--iters must be in 1..={MAX_ITERS}"));
                }
            }
            "--warmup" => {
                if !seen.insert(flag) {
                    return Err("Duplicate asset-gen flag: '--warmup'".to_owned());
                }
                p.warmup = parse_usize_flag(&next_flag_value(args, &mut i, flag)?, flag)?;
                if p.warmup > MAX_WARMUP {
                    return Err(format!("--warmup must be <= {MAX_WARMUP}"));
                }
            }
            "--srx-sn" => {
                if !seen.insert(flag) {
                    return Err("Duplicate asset-gen flag: '--srx-sn'".to_owned());
                }
                let val = next_flag_value(args, &mut i, flag)?;
                validate_bench_input_path(flag, &val)?;
                p.srx_sn = Some(resolve_input_path(repo_root, &val));
            }
            "--sn-asset-gen" => {
                if !seen.insert(flag) {
                    return Err("Duplicate asset-gen flag: '--sn-asset-gen'".to_owned());
                }
                let val = next_flag_value(args, &mut i, flag)?;
                validate_bench_input_path(flag, &val)?;
                p.sn_asset_gen = Some(resolve_input_path(repo_root, &val));
            }
            "--fixtures" => {
                if !seen.insert(flag) {
                    return Err("Duplicate asset-gen flag: '--fixtures'".to_owned());
                }
                p.fixtures = parse_fixtures_list(&next_flag_value(args, &mut i, flag)?)?;
            }
            "--json-out" => {
                if !seen.insert(flag) {
                    return Err("Duplicate asset-gen flag: '--json-out'".to_owned());
                }
                let val = next_flag_value(args, &mut i, flag)?;
                validate_bench_output_path(flag, &val)?;
                p.json_out = Some(PathBuf::from(val));
            }
            other => {
                let safe = crate::scrub_terminal_text(other, MAX_ERR_TOKEN_BYTES, false);
                return Err(format!("Unknown asset-gen flag: '{safe}'"));
            }
        }
        i += 1;
    }
    Ok(p)
}

fn locate_or_build_sn_asset_gen(
    repo_root: &Path,
    explicit: Option<&Path>,
) -> Result<PathBuf, String> {
    if let Some(p) = explicit {
        if let Some(parent) = p.parent().filter(|d| !d.as_os_str().is_empty()) {
            crate::reject_symlink_ancestors(parent)?;
        }
        crate::reject_symlink_or_nonfile(p)?;
        if !p.is_file() {
            return Err(format!("sn-asset-gen binary not found: '{}'", p.display()));
        }
        return Ok(p.to_path_buf());
    }
    let bin_name = format!("sn-asset-gen{}", std::env::consts::EXE_SUFFIX);
    let manifest = repo_root.join("crates/sn-asset-gen/Cargo.toml");
    let rel = repo_root
        .join("crates/sn-asset-gen/target/release")
        .join(&bin_name);
    if rel.is_file() {
        crate::reject_symlink_or_nonfile(&rel)?;
        return Ok(rel);
    }
    let status = Command::new("cargo")
        .args(["build", "--release", "--manifest-path"])
        .arg(&manifest)
        .status()
        .map_err(|e| format!("failed spawning cargo build for sn-asset-gen: {e}"))?;
    if !status.success() || !rel.is_file() {
        return Err("cargo build --release for sn-asset-gen failed".to_owned());
    }
    Ok(rel)
}

fn detect_real_gnu_gcc() -> Option<(String, String)> {
    for cand in ["gcc-15", "gcc-14", "gcc", "gcc-13"] {
        let Some(path) = crate::g2::find_in_path(cand) else {
            continue;
        };
        let Ok(out) = Command::new(&path).arg("--version").output() else {
            continue;
        };
        if !out.status.success() {
            continue;
        }
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        let combined = format!("{stdout}\n{stderr}").to_ascii_lowercase();
        if combined.contains("clang") || combined.contains("apple") {
            continue;
        }
        if combined.contains("free software foundation") || combined.contains("gcc") {
            let ver = stdout
                .lines()
                .next()
                .map(|l| crate::scrub_terminal_text(l.trim(), 160, false))
                .unwrap_or_else(|| "gnu-gcc".to_owned());
            return Some((cand.to_owned(), ver));
        }
    }
    None
}

fn detect_clang_pair() -> (Option<String>, Option<String>) {
    let clang_bin = ["clang-21", "clang-20", "clang-19", "clang"]
        .into_iter()
        .find(|cand| crate::g2::find_in_path(cand).is_some())
        .map(str::to_owned);
    let clangxx_bin = ["clang++-21", "clang++-20", "clang++-19", "clang++"]
        .into_iter()
        .find(|cand| crate::g2::find_in_path(cand).is_some())
        .map(str::to_owned);
    (clang_bin, clangxx_bin)
}

#[cfg(not(windows))]
fn detect_msvc_cl() -> Option<(String, String)> {
    None
}

#[cfg(windows)]
fn detect_msvc_cl() -> Option<(String, String)> {
    let path = crate::g2::find_in_path("cl")?;
    let out = Command::new(&path).output().ok()?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    let combined = format!("{stderr}\n{stdout}");
    if !combined.contains("Microsoft") && !combined.contains("Optimizing Compiler") {
        return None;
    }
    let ver = stderr
        .lines()
        .chain(stdout.lines())
        .map(str::trim)
        .find(|l| !l.is_empty())
        .map(|l| crate::scrub_terminal_text(l, 160, false))
        .unwrap_or_else(|| "msvc-cl".to_owned());
    Some(("cl.exe".to_owned(), ver))
}

fn write_hex_bytes_c(out: &mut String, bytes: &[u8]) {
    let len = bytes.len();
    for (idx, chunk) in bytes.chunks(16).enumerate() {
        let _ = write!(out, "    ");
        for (i, b) in chunk.iter().enumerate() {
            if i > 0 {
                let _ = write!(out, ", ");
            }
            let _ = write!(out, "0x{b:02x}");
        }
        if (idx + 1) * 16 >= len {
            let _ = writeln!(out);
        } else {
            let _ = writeln!(out, ",");
        }
    }
}

fn format_static_c11_control(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().saturating_mul(6).saturating_add(256));
    let _ = writeln!(
        out,
        "#include <stdint.h>\nstatic const uint8_t sn_bench_blob[{}] = {{",
        bytes.len()
    );
    write_hex_bytes_c(&mut out, bytes);
    let _ = writeln!(
        out,
        "}};\nuint8_t sn_bench_blob_byte(uint32_t idx) {{\n    return (uint8_t)(idx >= (uint32_t)sizeof(sn_bench_blob) ? 0u : sn_bench_blob[idx]);\n}}"
    );
    out
}

fn format_c23_embed_tu(embed_name: &str, fallback_bytes: &[u8]) -> String {
    let mut out = String::with_capacity(fallback_bytes.len().saturating_mul(6).saturating_add(512));
    let _ = writeln!(
        out,
        "#include <stdint.h>\n\
         #if defined(__STDC_VERSION__) && __STDC_VERSION__ >= 202311L && defined(__has_embed)\n\
         #if __has_embed(\"{embed_name}\") == __STDC_EMBED_FOUND__\n\
         #define SN_BENCH_USE_EMBED 1\n\
         #endif\n#endif\n\
         #if defined(SN_BENCH_USE_EMBED)\n\
         static const uint8_t sn_bench_blob[] = {{\n#embed \"{embed_name}\"\n}};\n\
         #else\n\
         static const uint8_t sn_bench_blob[{}] = {{",
        fallback_bytes.len()
    );
    write_hex_bytes_c(&mut out, fallback_bytes);
    let _ = writeln!(
        out,
        "}};\n#endif\nuint8_t sn_bench_blob_byte(uint32_t idx) {{\n    return (uint8_t)(idx >= (uint32_t)sizeof(sn_bench_blob) ? 0u : sn_bench_blob[idx]);\n}}"
    );
    out
}

fn run_cmd_bounded(mut cmd: Command, timeout: Duration) -> Result<(bool, Vec<u8>), String> {
    let tmp = TempDirGuard::create("shulni-cmd-err")?;
    let err_path = tmp.path().join("stderr.log");
    let mut err_opts = fs::OpenOptions::new();
    err_opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        err_opts
            .mode(0o600)
            .custom_flags(crate::unix_o_nofollow() | crate::unix_o_nonblock());
    }
    let err_file = err_opts
        .open(&err_path)
        .map_err(|e| format!("create stderr temp file: {e}"))?;
    let out_file = err_file
        .try_clone()
        .map_err(|e| format!("clone stdout temp file: {e}"))?;
    let mut child = cmd
        .stdout(Stdio::from(out_file))
        .stderr(Stdio::from(err_file))
        .spawn()
        .map_err(|e| format!("spawn failed: {e}"))?;
    let _child_pid = child.id().to_string();
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(25));
            }
            Ok(None) => {
                #[cfg(unix)]
                {
                    let _ = Command::new("pkill")
                        .args(["-KILL", "-P", &_child_pid])
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .status();
                }
                #[cfg(windows)]
                {
                    let _ = Command::new("taskkill")
                        .args(["/F", "/T", "/PID", &_child_pid])
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .status();
                }
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("timeout_after_{}s", timeout.as_secs()));
            }
            Err(e) => {
                #[cfg(unix)]
                {
                    let _ = Command::new("pkill")
                        .args(["-KILL", "-P", &_child_pid])
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .status();
                }
                #[cfg(windows)]
                {
                    let _ = Command::new("taskkill")
                        .args(["/F", "/T", "/PID", &_child_pid])
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .status();
                }
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("wait failed: {e}"));
            }
        }
    };
    let stderr = crate::read_regular_bytes_capped(&err_path, 4 * 1024 * 1024).unwrap_or_default();
    Ok((status.success(), stderr))
}

fn measure_cli_cmd(
    mut make_cmd: impl FnMut() -> Command,
    warmup: usize,
    iters: usize,
) -> Result<TimingTriplet, String> {
    let mut samples = Vec::with_capacity(iters);
    for idx in 0..warmup.saturating_add(iters) {
        let t0 = Instant::now();
        let (ok, stderr) = run_cmd_bounded(make_cmd(), CMD_TIMEOUT)?;
        let elapsed = t0.elapsed().as_nanos();
        if !ok {
            return Err(scrub_snippet(&stderr));
        }
        if idx >= warmup {
            samples.push(elapsed);
        }
    }
    Ok(TimingTriplet::from_ns(&samples))
}

#[allow(clippy::too_many_arguments)]
fn measure_compile_lane(
    bin: &str,
    base_args: &[&str],
    include_dir: Option<&Path>,
    src_path: &Path,
    obj_path: &Path,
    warmup: usize,
    iters: usize,
    embed_active: Option<bool>,
) -> CompileLaneResult {
    let res = measure_cli_cmd(
        || {
            let _ = fs::remove_file(obj_path);
            let mut cmd = Command::new(bin);
            cmd.args(base_args);
            if let Some(inc) = include_dir {
                cmd.arg("-I").arg(inc);
            }
            cmd.arg("-c").arg(src_path).arg("-o").arg(obj_path);
            cmd
        },
        warmup,
        iters,
    );
    match res {
        Ok(timing) => CompileLaneResult {
            status: "ok",
            timing: Some(timing),
            obj_bytes: fs::metadata(obj_path).ok().map(|m| m.len()),
            embed_active,
            reason: None,
        },
        Err(e) => CompileLaneResult::error(e, embed_active),
    }
}

#[allow(clippy::too_many_arguments)]
fn measure_msvc_lane(
    bin: &str,
    base_args: &[&str],
    include_dir: Option<&Path>,
    src_path: &Path,
    obj_path: &Path,
    cpp_mode: bool,
    warmup: usize,
    iters: usize,
    embed_active: Option<bool>,
) -> CompileLaneResult {
    let res = measure_cli_cmd(
        || {
            let _ = fs::remove_file(obj_path);
            let mut cmd = Command::new(bin);
            cmd.args(base_args);
            if let Some(inc) = include_dir {
                cmd.arg(format!("/I{}", inc.display()));
            }
            cmd.arg("/c").arg(format!("/Fo:{}", obj_path.display()));
            if cpp_mode {
                cmd.arg("/Tp");
            }
            cmd.arg(src_path);
            cmd
        },
        warmup,
        iters,
    );
    match res {
        Ok(timing) => CompileLaneResult {
            status: "ok",
            timing: Some(timing),
            obj_bytes: fs::metadata(obj_path).ok().map(|m| m.len()),
            embed_active,
            reason: None,
        },
        Err(e) => CompileLaneResult::error(e, embed_active),
    }
}

fn probe_c23_embed_active(cc_bin: &str, c_path: &Path, embed_dir: &Path) -> bool {
    let embed_flag = format!("--embed-dir={}", embed_dir.display());
    Command::new(cc_bin)
        .args(["-std=c23", &embed_flag, "-dM", "-E"])
        .arg(c_path)
        .output()
        .is_ok_and(|o| {
            o.status.success()
                && String::from_utf8_lossy(&o.stdout)
                    .lines()
                    .any(|ln| ln.contains("#define SN_BENCH_USE_EMBED 1"))
        })
}

fn measure_gzip_bytes(path: &Path) -> Option<u64> {
    let out = Command::new("gzip")
        .args(["-9", "-c"])
        .arg(path)
        .output()
        .ok()?;
    out.status.success().then_some(out.stdout.len() as u64)
}

fn run_node_script(js: &str) -> Result<String, String> {
    let mut child = Command::new("node")
        .args(["-e", js])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("failed spawning node: {e}"))?;
    let deadline = Instant::now() + NODE_TIMEOUT;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(20));
            }
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("node parity check timed out".to_owned());
            }
            Err(e) => return Err(format!("wait node: {e}")),
        }
    }
    let out = child
        .wait_with_output()
        .map_err(|e| format!("collect node output: {e}"))?;
    if !out.status.success() {
        return Err(scrub_snippet(&out.stderr));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

fn verify_wasm_node_parity(
    spec: FixtureSpec,
    wasm_path: &Path,
    raw_payload: Option<&[u8]>,
) -> (&'static str, Option<String>) {
    if crate::g2::find_in_path("node").is_none() {
        return ("unmeasured", Some("node not found".to_owned()));
    }
    let wp = wasm_path.to_string_lossy().replace('\\', "/");
    let js_path_lit = json_str(&wp);
    match (spec.kind, raw_payload) {
        (FixtureKind::RawBytes | FixtureKind::RawBytesU64, Some(payload)) => {
            let len = payload.len();
            let mut checks = String::new();
            for idx in [0usize, 1, 7, 8, 15, len / 2, len - 1, len] {
                let want = payload.get(idx).copied().unwrap_or(0);
                let _ = writeln!(
                    checks,
                    "  if (ex.{}_byte({idx}) !== {want}) {{ throw new Error('mismatch@{idx}'); }}",
                    spec.asset_name
                );
            }
            let js = format!(
                "const fs=require('fs');(async()=>{{const {{instance}}=await WebAssembly.instantiate(fs.readFileSync({js_path_lit}),{{}});const ex=instance.exports;\n{checks}console.log('ok');}})().catch(e=>{{console.error(e.message||String(e));process.exit(1);}});"
            );
            match run_node_script(&js) {
                Ok(out) if out == "ok" => ("ok", None),
                Ok(out) => ("error", Some(out)),
                Err(e) => ("error", Some(e)),
            }
        }
        (FixtureKind::CsvBool | FixtureKind::CsvMixed, _) => {
            let js = format!(
                "const fs=require('fs');(async()=>{{const {{instance}}=await WebAssembly.instantiate(fs.readFileSync({js_path_lit}),{{}});if(typeof instance.exports.{}_row!=='function')throw new Error('missing export');console.log('ok');}})().catch(e=>{{console.error(e.message||String(e));process.exit(1);}});",
                spec.asset_name
            );
            match run_node_script(&js) {
                Ok(out) if out == "ok" => {
                    ("ok", Some("instantiated_and_export_verified".to_owned()))
                }
                Ok(out) => ("error", Some(out)),
                Err(e) => ("error", Some(e)),
            }
        }
        _ => ("unmeasured", Some("no parity vector".to_owned())),
    }
}

fn measure_generator(
    sn_asset_gen: &Path,
    manifest: &Path,
    warmup: usize,
    iters: usize,
) -> GeneratorResult {
    let gen_res = measure_cli_cmd(
        || {
            let mut c = Command::new(sn_asset_gen);
            c.arg(manifest);
            c
        },
        warmup,
        iters,
    );
    let chk_res = if gen_res.is_ok() {
        measure_cli_cmd(
            || {
                let mut c = Command::new(sn_asset_gen);
                c.arg("--check").arg(manifest);
                c
            },
            warmup,
            iters,
        )
    } else {
        Err("skipped due to gen error".to_owned())
    };
    match (gen_res, chk_res) {
        (Ok(gt), Ok(ct)) => GeneratorResult {
            status: "ok",
            gen_timing: Some(gt),
            check_timing: Some(ct),
            reason: None,
        },
        (Err(e), _) | (_, Err(e)) => GeneratorResult {
            status: "error",
            gen_timing: None,
            check_timing: None,
            reason: Some(e),
        },
    }
}

#[allow(clippy::too_many_arguments)]
fn run_fixture(
    spec: FixtureSpec,
    srx_sn: &Path,
    sn_asset_gen: &Path,
    clang_bin: Option<&str>,
    clangxx_bin: Option<&str>,
    gnu_gcc: Option<&(String, String)>,
    msvc_cl: Option<&(String, String)>,
    warmup: usize,
    iters: usize,
) -> Result<FixtureReceipt, String> {
    let tmp = TempDirGuard::create(&format!("shulni-asset-{}", spec.id))?;
    let assets_dir = tmp.path().join("assets");
    let gen_dir = tmp.path().join("src/gen");
    let c_out_dir = tmp.path().join("c_out");
    let abi_dir = tmp.path().join("abi");
    let wasm_dir = tmp.path().join("wasm_out");
    let ctrl_dir = tmp.path().join("ctrl");
    let embed_dir = tmp.path().join("embed");
    for d in [
        &assets_dir,
        &gen_dir,
        &c_out_dir,
        &abi_dir,
        &wasm_dir,
        &ctrl_dir,
        &embed_dir,
    ] {
        crate::ensure_safe_dir_nofollow(d)?;
    }

    let sn_path = gen_dir.join(format!("{}.sn", spec.asset_name));
    let mut raw_payload: Option<Vec<u8>> = None;
    let (source_bytes, source_sha256, generator) = match spec.kind {
        FixtureKind::RawBytes => {
            let payload = generate_raw_payload(spec.logical_bytes, 0xA55E_7001);
            let src_file = assets_dir.join(format!("{}.bin", spec.asset_name));
            write_atomic_nofollow(&src_file, &payload)?;
            let sha = sha256_hex(&payload);
            let manifest = tmp.path().join("sn.assets.toml");
            let toml = format!(
                "[limits]\nprofile = \"{PROFILE_HOST_OS_SLAB}\"\nmax_total_rodata_bytes = {MAX_TOTAL_RODATA_BYTES}\n\n\
                 [[asset]]\nname = \"{}\"\nkind = \"raw_bytes\"\nsrc = \"assets/{}.bin\"\nout = \"src/gen/{}.sn\"\nmax_rodata_bytes = {}\n",
                spec.asset_name, spec.asset_name, spec.asset_name, spec.logical_bytes
            );
            write_atomic_nofollow(&manifest, toml.as_bytes())?;
            let g = measure_generator(sn_asset_gen, &manifest, warmup, iters);
            raw_payload = Some(payload);
            (Some(spec.logical_bytes as u64), Some(sha), g)
        }
        FixtureKind::RawBytesU64 => {
            let payload = generate_raw_payload(spec.logical_bytes, 0xA55E_7001);
            let sha = sha256_hex(&payload);
            let sn_src = format_raw_u64_sn(spec.asset_name, &payload, &sha)?;
            write_atomic_nofollow(&sn_path, sn_src.as_bytes())?;
            raw_payload = Some(payload);
            (
                None,
                Some(sha),
                GeneratorResult {
                    status: "unmeasured",
                    gen_timing: None,
                    check_timing: None,
                    reason: Some("synthetic_u64_control".to_owned()),
                },
            )
        }
        FixtureKind::CsvBool | FixtureKind::CsvMixed => {
            let csv_text = if spec.kind == FixtureKind::CsvBool {
                generate_csv_bool(CSV_MAX_ROWS)
            } else {
                generate_csv_mixed(CSV_MAX_ROWS)
            };
            let src_file = assets_dir.join(format!("{}.csv", spec.asset_name));
            write_atomic_nofollow(&src_file, csv_text.as_bytes())?;
            let sha = sha256_hex(csv_text.as_bytes());
            let manifest = tmp.path().join("sn.assets.toml");
            let toml = format!(
                "[limits]\nprofile = \"{PROFILE_HOST_OS_SLAB}\"\nmax_total_rodata_bytes = {MAX_TOTAL_RODATA_BYTES}\n\n\
                 [[asset]]\nname = \"{}\"\nkind = \"csv\"\nsrc = \"assets/{}.csv\"\nout = \"src/gen/{}.sn\"\nmax_rodata_bytes = {}\n",
                spec.asset_name, spec.asset_name, spec.asset_name, spec.logical_bytes
            );
            write_atomic_nofollow(&manifest, toml.as_bytes())?;
            let g = measure_generator(sn_asset_gen, &manifest, warmup, iters);
            (Some(csv_text.len() as u64), Some(sha), g)
        }
    };

    let sn_content =
        crate::read_regular_bytes_capped(&sn_path, 64 * 1024 * 1024).unwrap_or_default();
    let sn_bytes = sn_content.len() as u64;
    let sn_lines = sn_content.iter().filter(|&&b| b == b'\n').count();

    let tier0 = match measure_cli_cmd(
        || {
            let mut c = Command::new(srx_sn);
            c.arg("check").arg(&sn_path);
            c
        },
        warmup,
        iters,
    ) {
        Ok(t) => Tier0Result {
            status: "ok",
            timing: Some(t),
            within_100ms: Some(t.p99_ms <= G1_LIMIT_P99_MS),
            detail: None,
        },
        Err(e) => Tier0Result {
            status: "error",
            timing: None,
            within_100ms: None,
            detail: Some(e),
        },
    };

    let emitted_c = c_out_dir.join(format!("{}.c", spec.asset_name));
    let emitted_h = abi_dir.join(format!("{}.h", spec.asset_name));
    let emit_c11 = match measure_cli_cmd(
        || {
            let _ = fs::remove_file(&emitted_c);
            let _ = fs::remove_file(&emitted_h);
            let mut c = Command::new(srx_sn);
            c.args(["emit-c11", "--contracts", "trap", "--out-dir"])
                .arg(&c_out_dir)
                .arg("--abi-dir")
                .arg(&abi_dir)
                .arg(&sn_path);
            c
        },
        warmup,
        iters,
    ) {
        Ok(t) => EmitC11Result {
            status: "ok",
            timing: Some(t),
            c_bytes: fs::metadata(&emitted_c).ok().map(|m| m.len()),
            h_bytes: fs::metadata(&emitted_h).ok().map(|m| m.len()),
            detail: None,
        },
        Err(e) => EmitC11Result {
            status: "error",
            timing: None,
            c_bytes: None,
            h_bytes: None,
            detail: Some(e),
        },
    };

    let c11_flags = ["-std=c11", "-O2", "-Wall", "-Wextra", "-Werror"];
    let c23_flags = ["-std=c23", "-O2", "-Wall", "-Wextra", "-Werror"];
    let cpp23_flags = [
        "-std=c++23",
        "-O2",
        "-fno-exceptions",
        "-fno-rtti",
        "-Wall",
        "-Wextra",
        "-Werror",
        "-x",
        "c++",
    ];
    let msvc_c11_flags = [
        "/nologo",
        "/std:c11",
        "/O2",
        "/W4",
        "/WX",
        "/permissive-",
        "/fp:strict",
        "/D_CRT_SECURE_NO_WARNINGS",
    ];
    let msvc_cpp23_flags = [
        "/nologo",
        "/std:c++23",
        "/EHs-c-",
        "/GR-",
        "/O2",
        "/W4",
        "/WX",
        "/permissive-",
        "/fp:strict",
        "/D_CRT_SECURE_NO_WARNINGS",
        "/D_HAS_EXCEPTIONS=0",
    ];
    let (sn_c11_o2, sn_c23_o2, sn_cpp23_o2, gcc_c11_o2, gcc_c23_o2, msvc_c11_o2, msvc_cpp23_o2) =
        if emit_c11.status == "ok" && emitted_c.is_file() {
            let c11 = clang_bin.map_or_else(
                || CompileLaneResult::unmeasured("clang not found"),
                |b| {
                    measure_compile_lane(
                        b,
                        &c11_flags,
                        Some(&abi_dir),
                        &emitted_c,
                        &ctrl_dir.join("sn_c11.o"),
                        warmup,
                        iters,
                        None,
                    )
                },
            );
            let c23 = clang_bin.map_or_else(
                || CompileLaneResult::unmeasured("clang not found"),
                |b| {
                    measure_compile_lane(
                        b,
                        &c23_flags,
                        Some(&abi_dir),
                        &emitted_c,
                        &ctrl_dir.join("sn_c23.o"),
                        warmup,
                        iters,
                        None,
                    )
                },
            );
            let cpp23 = clangxx_bin.map_or_else(
                || CompileLaneResult::unmeasured("clang++ not found"),
                |b| {
                    measure_compile_lane(
                        b,
                        &cpp23_flags,
                        Some(&abi_dir),
                        &emitted_c,
                        &ctrl_dir.join("sn_cpp23.o"),
                        warmup,
                        iters,
                        None,
                    )
                },
            );
            let (gc11, gc23) = gnu_gcc.map_or_else(
                || {
                    (
                        CompileLaneResult::unmeasured("distinct GNU gcc not installed"),
                        CompileLaneResult::unmeasured("distinct GNU gcc not installed"),
                    )
                },
                |(b, _)| {
                    (
                        measure_compile_lane(
                            b,
                            &c11_flags,
                            Some(&abi_dir),
                            &emitted_c,
                            &ctrl_dir.join("gcc_c11.o"),
                            warmup,
                            iters,
                            None,
                        ),
                        measure_compile_lane(
                            b,
                            &c23_flags,
                            Some(&abi_dir),
                            &emitted_c,
                            &ctrl_dir.join("gcc_c23.o"),
                            warmup,
                            iters,
                            None,
                        ),
                    )
                },
            );
            let (mc11, mcpp23) = msvc_cl.map_or_else(
                || {
                    (
                        CompileLaneResult::unmeasured("msvc cl.exe not installed"),
                        CompileLaneResult::unmeasured("msvc cl.exe not installed"),
                    )
                },
                |(b, _)| {
                    (
                        measure_msvc_lane(
                            b,
                            &msvc_c11_flags,
                            Some(&abi_dir),
                            &emitted_c,
                            &ctrl_dir.join("msvc_c11.obj"),
                            false,
                            warmup,
                            iters,
                            None,
                        ),
                        measure_msvc_lane(
                            b,
                            &msvc_cpp23_flags,
                            Some(&abi_dir),
                            &emitted_c,
                            &ctrl_dir.join("msvc_cpp23.obj"),
                            true,
                            warmup,
                            iters,
                            None,
                        ),
                    )
                },
            );
            (c11, c23, cpp23, gc11, gc23, mc11, mcpp23)
        } else {
            let m = "emit-c11 failed";
            (
                CompileLaneResult::unmeasured(m),
                CompileLaneResult::unmeasured(m),
                CompileLaneResult::unmeasured(m),
                CompileLaneResult::unmeasured(m),
                CompileLaneResult::unmeasured(m),
                CompileLaneResult::unmeasured(m),
                CompileLaneResult::unmeasured(m),
            )
        };

    let (
        static_c11_o2,
        c23_embed_o2,
        gcc_static_c11_o2,
        gcc_c23_embed_o2,
        msvc_static_c11_o2,
        msvc_embed_fallback_o2,
    ) = if spec.kind == FixtureKind::RawBytes
        && let Some(ref payload) = raw_payload
        && (clang_bin.is_some() || gnu_gcc.is_some() || msvc_cl.is_some())
    {
        let static_c = ctrl_dir.join("static_ctrl.c");
        let embed_c = ctrl_dir.join("embed_ctrl.c");
        write_atomic_nofollow(&embed_dir.join("asset.bin"), payload)?;
        write_atomic_nofollow(&static_c, format_static_c11_control(payload).as_bytes())?;
        write_atomic_nofollow(
            &embed_c,
            format_c23_embed_tu("asset.bin", payload).as_bytes(),
        )?;
        let embed_flag = format!("--embed-dir={}", embed_dir.display());
        let (s_res, e_res) = clang_bin.map_or_else(
            || {
                (
                    CompileLaneResult::unmeasured("clang not found"),
                    CompileLaneResult::unmeasured("clang not found"),
                )
            },
            |bin| {
                let s = measure_compile_lane(
                    bin,
                    &c11_flags,
                    None,
                    &static_c,
                    &ctrl_dir.join("static_ctrl.o"),
                    warmup,
                    iters,
                    Some(false),
                );
                let embed_active = probe_c23_embed_active(bin, &embed_c, &embed_dir);
                let e = if embed_active {
                    let e_flags = [
                        "-std=c23",
                        "-O2",
                        "-Wall",
                        "-Wextra",
                        "-Werror",
                        &embed_flag,
                    ];
                    measure_compile_lane(
                        bin,
                        &e_flags,
                        None,
                        &embed_c,
                        &ctrl_dir.join("embed_ctrl.o"),
                        warmup,
                        iters,
                        Some(true),
                    )
                } else {
                    measure_compile_lane(
                        bin,
                        &c23_flags,
                        None,
                        &embed_c,
                        &ctrl_dir.join("embed_ctrl.o"),
                        warmup,
                        iters,
                        Some(false),
                    )
                };
                (s, e)
            },
        );
        let (gs_res, ge_res) = gnu_gcc.map_or_else(
            || {
                (
                    CompileLaneResult::unmeasured("distinct GNU gcc not installed"),
                    CompileLaneResult::unmeasured("distinct GNU gcc not installed"),
                )
            },
            |(bin, _)| {
                let s = measure_compile_lane(
                    bin,
                    &c11_flags,
                    None,
                    &static_c,
                    &ctrl_dir.join("gcc_static_ctrl.o"),
                    warmup,
                    iters,
                    Some(false),
                );
                let embed_active = probe_c23_embed_active(bin, &embed_c, &embed_dir);
                let e = if embed_active {
                    let e_flags = [
                        "-std=c23",
                        "-O2",
                        "-Wall",
                        "-Wextra",
                        "-Werror",
                        &embed_flag,
                    ];
                    measure_compile_lane(
                        bin,
                        &e_flags,
                        None,
                        &embed_c,
                        &ctrl_dir.join("gcc_embed_ctrl.o"),
                        warmup,
                        iters,
                        Some(true),
                    )
                } else {
                    measure_compile_lane(
                        bin,
                        &c23_flags,
                        None,
                        &embed_c,
                        &ctrl_dir.join("gcc_embed_ctrl.o"),
                        warmup,
                        iters,
                        Some(false),
                    )
                };
                (s, e)
            },
        );
        let (ms_res, me_res) = msvc_cl.map_or_else(
            || {
                (
                    CompileLaneResult::unmeasured("msvc cl.exe not installed"),
                    CompileLaneResult::unmeasured("msvc cl.exe not installed"),
                )
            },
            |(bin, _)| {
                let s = measure_msvc_lane(
                    bin,
                    &msvc_c11_flags,
                    None,
                    &static_c,
                    &ctrl_dir.join("msvc_static_ctrl.obj"),
                    false,
                    warmup,
                    iters,
                    Some(false),
                );
                let e = measure_msvc_lane(
                    bin,
                    &msvc_c11_flags,
                    None,
                    &embed_c,
                    &ctrl_dir.join("msvc_embed_ctrl.obj"),
                    false,
                    warmup,
                    iters,
                    Some(false),
                );
                (s, e)
            },
        );
        (s_res, e_res, gs_res, ge_res, ms_res, me_res)
    } else {
        let reason = if spec.kind != FixtureKind::RawBytes {
            "applicable_to_raw_bytes_only"
        } else {
            "no C compiler found"
        };
        (
            CompileLaneResult::unmeasured(reason),
            CompileLaneResult::unmeasured(reason),
            CompileLaneResult::unmeasured(reason),
            CompileLaneResult::unmeasured(reason),
            CompileLaneResult::unmeasured(reason),
            CompileLaneResult::unmeasured(reason),
        )
    };

    let wasm_path = wasm_dir.join(format!("{}.wasm", spec.asset_name));
    let tier2 = match measure_cli_cmd(
        || {
            let _ = fs::remove_file(&wasm_path);
            let mut c = Command::new(srx_sn);
            c.args(["emit-wasm", "--contracts", "trap", "--out-dir"])
                .arg(&wasm_dir)
                .arg(&sn_path);
            c
        },
        warmup,
        iters,
    ) {
        Ok(t) => {
            let wasm_raw = crate::read_regular_bytes_capped(&wasm_path, 64 * 1024 * 1024).ok();
            let wasm_bytes = wasm_raw.as_ref().map(|b| b.len() as u64);
            let wasm_gzip_bytes = measure_gzip_bytes(&wasm_path);
            let sections = wasm_raw
                .as_deref()
                .and_then(|b| parse_wasm_sections(b).ok());
            let (node_g10_parity, node_detail) =
                verify_wasm_node_parity(spec, &wasm_path, raw_payload.as_deref());
            Tier2Result {
                status: "ok",
                timing: Some(t),
                wasm_bytes,
                wasm_gzip_bytes,
                sections,
                node_g10_parity,
                node_detail,
                detail: None,
            }
        }
        Err(e) => Tier2Result {
            status: "error",
            timing: None,
            wasm_bytes: None,
            wasm_gzip_bytes: None,
            sections: None,
            node_g10_parity: "unmeasured",
            node_detail: None,
            detail: Some(e),
        },
    };

    Ok(FixtureReceipt {
        spec,
        source_bytes,
        source_sha256,
        sn_bytes,
        sn_lines,
        generator,
        tier0,
        emit_c11,
        sn_c11_o2,
        sn_c23_o2,
        sn_cpp23_o2,
        gcc_c11_o2,
        gcc_c23_o2,
        gcc_static_c11_o2,
        gcc_c23_embed_o2,
        msvc_c11_o2,
        msvc_cpp23_o2,
        msvc_static_c11_o2,
        msvc_embed_fallback_o2,
        static_c11_o2,
        c23_embed_o2,
        tier2,
    })
}

fn build_raw_comparisons(receipts: &[FixtureReceipt]) -> Vec<RawComparison> {
    let mut out = Vec::new();
    for (base_id, u64_id) in [
        ("raw_32k", "raw_32k_u64"),
        ("raw_64k", "raw_64k_u64"),
        ("raw_256k", "raw_256k_u64"),
    ] {
        let Some(base) = receipts.iter().find(|r| r.spec.id == base_id) else {
            continue;
        };
        let u64r = receipts.iter().find(|r| r.spec.id == u64_id);
        out.push(RawComparison {
            base_id,
            u64_sn_bytes_pct: u64r.and_then(|c| gain_pct(base.sn_bytes as f64, c.sn_bytes as f64)),
            u64_tier0_p50_pct: u64r
                .and_then(|c| base.tier0.timing.zip(c.tier0.timing))
                .and_then(|(b, t)| gain_pct(b.p50_ms, t.p50_ms)),
            u64_tier0_p99_pct: u64r
                .and_then(|c| base.tier0.timing.zip(c.tier0.timing))
                .and_then(|(b, t)| gain_pct(b.p99_ms, t.p99_ms)),
            u64_c11_compile_p50_pct: u64r
                .and_then(|c| base.sn_c11_o2.timing.zip(c.sn_c11_o2.timing))
                .and_then(|(b, t)| gain_pct(b.p50_ms, t.p50_ms)),
            u64_c11_obj_bytes_pct: u64r
                .and_then(|c| base.sn_c11_o2.obj_bytes.zip(c.sn_c11_o2.obj_bytes))
                .and_then(|(b, t)| gain_pct(b as f64, t as f64)),
            embed_vs_static_compile_p50_pct: base
                .static_c11_o2
                .timing
                .zip(base.c23_embed_o2.timing)
                .and_then(|(s, e)| gain_pct(s.p50_ms, e.p50_ms)),
            embed_vs_static_obj_bytes_pct: base
                .static_c11_o2
                .obj_bytes
                .zip(base.c23_embed_o2.obj_bytes)
                .and_then(|(s, e)| gain_pct(s as f64, e as f64)),
            gcc_embed_vs_static_compile_p50_pct: base
                .gcc_static_c11_o2
                .timing
                .zip(base.gcc_c23_embed_o2.timing)
                .and_then(|(s, e)| gain_pct(s.p50_ms, e.p50_ms)),
            gcc_embed_vs_static_obj_bytes_pct: base
                .gcc_static_c11_o2
                .obj_bytes
                .zip(base.gcc_c23_embed_o2.obj_bytes)
                .and_then(|(s, e)| gain_pct(s as f64, e as f64)),
            embed_vs_sn_compile_p50_pct: base
                .sn_c11_o2
                .timing
                .zip(base.c23_embed_o2.timing)
                .and_then(|(s, e)| gain_pct(s.p50_ms, e.p50_ms)),
            embed_vs_sn_obj_bytes_pct: base
                .sn_c11_o2
                .obj_bytes
                .zip(base.c23_embed_o2.obj_bytes)
                .and_then(|(s, e)| gain_pct(s as f64, e as f64)),
        });
    }
    out
}

fn format_lane_json(lane: &CompileLaneResult) -> String {
    format!(
        "{{\"status\": {}, \"compile_p50_ms\": {}, \"compile_p95_ms\": {}, \"compile_p99_ms\": {}, \"obj_bytes\": {}, \"embed_active\": {}, \"reason\": {}}}",
        json_str(lane.status),
        fmt_f64(lane.timing.map(|t| t.p50_ms)),
        fmt_f64(lane.timing.map(|t| t.p95_ms)),
        fmt_f64(lane.timing.map(|t| t.p99_ms)),
        fmt_u64(lane.obj_bytes),
        fmt_bool(lane.embed_active),
        fmt_str(lane.reason.as_deref())
    )
}

fn format_sections_json(sec: Option<&WasmSectionReport>) -> String {
    let Some(s) = sec else {
        return "null".to_owned();
    };
    let mem_json = s.memory.as_ref().map_or_else(
        || "null".to_owned(),
        |m| {
            format!(
                "{{\"min_pages\": {}, \"max_pages\": {}, \"min_bytes\": {}, \"max_bytes\": {}}}",
                m.min_pages,
                fmt_u64(m.max_pages),
                m.min_bytes,
                fmt_u64(m.max_bytes)
            )
        },
    );
    format!(
        "{{\"memory\": {mem_json}, \"data\": {{\"segment_count\": {}, \"active_segments\": {}, \"passive_segments\": {}, \"total_payload_bytes\": {}, \"max_end_offset\": {}}}, \"headroom_to_base_bytes\": {}, \"headroom_initial_mem_bytes\": {}}}",
        s.data.segment_count,
        s.data.active_segments,
        s.data.passive_segments,
        s.data.total_payload_bytes,
        fmt_u64(s.data.max_end_offset),
        fmt_u64(s.headroom_to_base_bytes),
        fmt_u64(s.headroom_initial_mem_bytes)
    )
}

fn detect_cpu_label() -> String {
    if cfg!(target_os = "macos") {
        run_cmd_first_line("sysctl", &["-n", "machdep.cpu.brand_string"])
    } else if cfg!(target_os = "windows") {
        std::env::var("PROCESSOR_IDENTIFIER")
            .ok()
            .map(|s| crate::scrub_terminal_text(s.trim(), 160, false))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "windows-x86_64".to_owned())
    } else {
        fs::read_to_string("/proc/cpuinfo")
            .ok()
            .and_then(|txt| {
                txt.lines().find_map(|ln| {
                    ln.strip_prefix("model name")
                        .and_then(|rest| rest.split_once(':').map(|(_, v)| v.trim()))
                        .filter(|v| !v.is_empty())
                        .map(|v| crate::scrub_terminal_text(v, 160, false))
                })
            })
            .unwrap_or_else(|| run_cmd_first_line("uname", &["-m"]))
    }
}

#[allow(clippy::too_many_arguments)]
fn format_report_json(
    repo_root: &Path,
    warmup: usize,
    iters: usize,
    clang_ver: &str,
    clangxx_ver: &str,
    gnu_gcc_ver: &str,
    msvc_ver: &str,
    node_ver: &str,
    receipts: &[FixtureReceipt],
    comparisons: &[RawComparison],
    decision: &GateDecision,
) -> String {
    let platform = format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH);
    let cpu = detect_cpu_label();
    let rustc_ver = run_cmd_first_line("rustc", &["--version"]);
    let root_str = repo_root.to_string_lossy();
    let shulni_sha = run_cmd_first_line("git", &["-C", &root_str, "rev-parse", "--short", "HEAD"]);

    let mut out = String::new();
    let _ = writeln!(
        out,
        "{{\n  \"status\": \"ok\",\n  \"schema\": \"sn-asset-gen-phase15-v1\",\n  \
         \"gain_formula\": \"((baseline - candidate) / baseline) * 100\",\n  \
         \"metadata\": {{\n    \"platform\": {},\n    \"cpu\": {},\n    \
         \"profile\": \"{PROFILE_HOST_OS_SLAB}\",\n    \"max_total_rodata_bytes\": {MAX_TOTAL_RODATA_BYTES},\n    \
         \"warmup\": {warmup},\n    \"iters\": {iters},\n    \"clang\": {},\n    \
         \"clangxx\": {},\n    \"gcc_gnu\": {},\n    \"msvc\": {},\n    \
         \"node\": {},\n    \"rustc\": {},\n    \"shulni_sha\": {}\n  }},\n  \"fixtures\": [",
        json_str(&platform),
        json_str(&cpu),
        json_str(clang_ver),
        json_str(clangxx_ver),
        json_str(gnu_gcc_ver),
        json_str(msvc_ver),
        json_str(node_ver),
        json_str(&rustc_ver),
        json_str(&shulni_sha)
    );
    for (idx, r) in receipts.iter().enumerate() {
        let comma = if idx + 1 < receipts.len() { "," } else { "" };
        let _ = writeln!(
            out,
            "    {{\n      \"id\": {},\n      \"kind\": {},\n      \"logical_bytes\": {},\n      \
             \"source_bytes\": {},\n      \"source_sha256\": {},\n      \"sn_bytes\": {},\n      \"sn_lines\": {},\n      \
             \"generator\": {{\"status\": {}, \"gen_p50_ms\": {}, \"gen_p95_ms\": {}, \"gen_p99_ms\": {}, \"check_p50_ms\": {}, \"check_p95_ms\": {}, \"check_p99_ms\": {}, \"reason\": {}}},\n      \
             \"tier0_check\": {{\"status\": {}, \"p50_ms\": {}, \"p95_ms\": {}, \"p99_ms\": {}, \"limit_p99_ms\": {G1_LIMIT_P99_MS:.1}, \"within_100ms\": {}, \"detail\": {}}},\n      \
             \"tier1_c\": {{\n        \"emit_c11\": {{\"status\": {}, \"p50_ms\": {}, \"p95_ms\": {}, \"p99_ms\": {}, \"c_bytes\": {}, \"h_bytes\": {}, \"detail\": {}}},\n        \
             \"lanes\": {{\n          \"sn_c11_o2\": {},\n          \"sn_c23_o2\": {},\n          \"sn_cpp23_o2\": {},\n          \"gcc_c11_o2\": {},\n          \"gcc_c23_o2\": {},\n          \"gcc_static_c11_o2\": {},\n          \"gcc_c23_embed_o2\": {},\n          \"msvc_c11_o2\": {},\n          \"msvc_cpp23_o2\": {},\n          \"msvc_static_c11_o2\": {},\n          \"msvc_embed_fallback_o2\": {},\n          \"static_c11_o2\": {},\n          \"c23_embed_o2\": {}\n        }}\n      }},\n      \
             \"tier2_wasm\": {{\"status\": {}, \"p50_ms\": {}, \"p95_ms\": {}, \"p99_ms\": {}, \"wasm_bytes\": {}, \"wasm_gzip_bytes\": {}, \"sections\": {}, \"node_g10_parity\": {}, \"node_detail\": {}, \"detail\": {}}}\n    }}{comma}",
            json_str(r.spec.id),
            json_str(r.spec.kind.as_str()),
            r.spec.logical_bytes,
            fmt_u64(r.source_bytes),
            fmt_str(r.source_sha256.as_deref()),
            r.sn_bytes,
            r.sn_lines,
            json_str(r.generator.status),
            fmt_f64(r.generator.gen_timing.map(|t| t.p50_ms)),
            fmt_f64(r.generator.gen_timing.map(|t| t.p95_ms)),
            fmt_f64(r.generator.gen_timing.map(|t| t.p99_ms)),
            fmt_f64(r.generator.check_timing.map(|t| t.p50_ms)),
            fmt_f64(r.generator.check_timing.map(|t| t.p95_ms)),
            fmt_f64(r.generator.check_timing.map(|t| t.p99_ms)),
            fmt_str(r.generator.reason.as_deref()),
            json_str(r.tier0.status),
            fmt_f64(r.tier0.timing.map(|t| t.p50_ms)),
            fmt_f64(r.tier0.timing.map(|t| t.p95_ms)),
            fmt_f64(r.tier0.timing.map(|t| t.p99_ms)),
            fmt_bool(r.tier0.within_100ms),
            fmt_str(r.tier0.detail.as_deref()),
            json_str(r.emit_c11.status),
            fmt_f64(r.emit_c11.timing.map(|t| t.p50_ms)),
            fmt_f64(r.emit_c11.timing.map(|t| t.p95_ms)),
            fmt_f64(r.emit_c11.timing.map(|t| t.p99_ms)),
            fmt_u64(r.emit_c11.c_bytes),
            fmt_u64(r.emit_c11.h_bytes),
            fmt_str(r.emit_c11.detail.as_deref()),
            format_lane_json(&r.sn_c11_o2),
            format_lane_json(&r.sn_c23_o2),
            format_lane_json(&r.sn_cpp23_o2),
            format_lane_json(&r.gcc_c11_o2),
            format_lane_json(&r.gcc_c23_o2),
            format_lane_json(&r.gcc_static_c11_o2),
            format_lane_json(&r.gcc_c23_embed_o2),
            format_lane_json(&r.msvc_c11_o2),
            format_lane_json(&r.msvc_cpp23_o2),
            format_lane_json(&r.msvc_static_c11_o2),
            format_lane_json(&r.msvc_embed_fallback_o2),
            format_lane_json(&r.static_c11_o2),
            format_lane_json(&r.c23_embed_o2),
            json_str(r.tier2.status),
            fmt_f64(r.tier2.timing.map(|t| t.p50_ms)),
            fmt_f64(r.tier2.timing.map(|t| t.p95_ms)),
            fmt_f64(r.tier2.timing.map(|t| t.p99_ms)),
            fmt_u64(r.tier2.wasm_bytes),
            fmt_u64(r.tier2.wasm_gzip_bytes),
            format_sections_json(r.tier2.sections.as_ref()),
            json_str(r.tier2.node_g10_parity),
            fmt_str(r.tier2.node_detail.as_deref()),
            fmt_str(r.tier2.detail.as_deref()),
        );
    }
    let _ = writeln!(out, "  ],\n  \"comparisons\": [");
    for (idx, c) in comparisons.iter().enumerate() {
        let comma = if idx + 1 < comparisons.len() { "," } else { "" };
        let _ = writeln!(
            out,
            "    {{\n      \"fixture\": {},\n      \
             \"u64_vs_u8_gain_pct\": {{\"sn_bytes\": {}, \"tier0_p50_ms\": {}, \"tier0_p99_ms\": {}, \"c11_compile_p50_ms\": {}, \"c11_obj_bytes\": {}}},\n      \
             \"embed_vs_static_c11_gain_pct\": {{\"compile_p50_ms\": {}, \"obj_bytes\": {}}},\n      \
             \"gcc_embed_vs_static_c11_gain_pct\": {{\"compile_p50_ms\": {}, \"obj_bytes\": {}}},\n      \
             \"embed_vs_sn_c11_gain_pct\": {{\"compile_p50_ms\": {}, \"obj_bytes\": {}}}\n    }}{comma}",
            json_str(c.base_id),
            fmt_pct(c.u64_sn_bytes_pct),
            fmt_pct(c.u64_tier0_p50_pct),
            fmt_pct(c.u64_tier0_p99_pct),
            fmt_pct(c.u64_c11_compile_p50_pct),
            fmt_pct(c.u64_c11_obj_bytes_pct),
            fmt_pct(c.embed_vs_static_compile_p50_pct),
            fmt_pct(c.embed_vs_static_obj_bytes_pct),
            fmt_pct(c.gcc_embed_vs_static_compile_p50_pct),
            fmt_pct(c.gcc_embed_vs_static_obj_bytes_pct),
            fmt_pct(c.embed_vs_sn_compile_p50_pct),
            fmt_pct(c.embed_vs_sn_obj_bytes_pct),
        );
    }
    let _ = write!(
        out,
        "  ],\n  \"gates\": {{\n    \"gate_a_g1_breach\": {},\n    \
         \"gate_a_worst_fixture\": {},\n    \"gate_a_worst_p99_ms\": {},\n    \
         \"gate_b_embed_gain_ge_2pct\": {},\n    \"gate_b_max_gain_vs_static_pct\": {},\n    \
         \"gate_b_max_gain_vs_sn_pct\": {},\n    \"gate_c_wasm_ok\": {},\n    \
         \"gate_c_parity_ok\": {},\n    \"phase2a_verdict\": {},\n    \
         \"phase2a_reason\": {}\n  }}\n}}",
        decision.gate_a_g1_breach,
        fmt_str(decision.gate_a_worst_fixture.as_deref()),
        fmt_f64(decision.gate_a_worst_p99_ms),
        decision.gate_b_embed_gain_ge_2pct,
        fmt_pct(decision.gate_b_max_gain_vs_static_pct),
        fmt_pct(decision.gate_b_max_gain_vs_sn_pct),
        decision.gate_c_wasm_ok,
        decision.gate_c_parity_ok,
        json_str(decision.phase2a_verdict),
        json_str(decision.phase2a_reason)
    );
    out
}

fn run_self_test() -> Result<(), String> {
    if generate_csv_bool(16).lines().count() != 17 {
        return Err("self-test: bool CSV row count mismatch".to_owned());
    }
    let mixed_bytes = aligned_struct_bytes(&mixed_layout());
    if mixed_bytes != CSV_MIXED_ROW_BYTES || CSV_MAX_ROWS * mixed_bytes != 262_144 {
        return Err(format!(
            "self-test: mixed row size mismatch ({mixed_bytes})"
        ));
    }
    let sample = generate_raw_payload(64, 7);
    if contains_secret_prefix(&sample) {
        return Err("self-test: secret prefix leaked in payload".to_owned());
    }
    let sn = format_raw_u64_sn("raw_lut", &sample, &sha256_hex(&sample))?;
    if !sn.contains("[U64; 8]") || !sn.contains("as_u8_wrap((word >> sh) & 255)") {
        return Err("self-test: U64 .sn format mismatch".to_owned());
    }
    let dec = evaluate_phase15_gates(&[("raw_256k", 50.0)], &[5.0], &[10.0], true, true);
    if dec.phase2a_verdict != "no_go" {
        return Err(format!("self-test: expected no_go, got {dec:?}"));
    }
    Ok(())
}

pub fn run(repo_root: &Path, args: &[String]) -> Result<(), String> {
    let parsed = parse_args(repo_root, args)?;
    if parsed.help {
        println!(
            "Usage: cargo xtask bench asset-gen [--self-test] [--iters <n>] [--warmup <n>] [--srx-sn <bin>] [--sn-asset-gen <bin>] [--fixtures <csv-list>] [--json-out <path>]"
        );
        return Ok(());
    }
    if parsed.self_test {
        run_self_test()?;
        println!(
            "{{\"status\": \"ok\", \"self_test\": \"passed\", \"fixtures\": {}}}",
            FIXTURE_SPECS.len()
        );
        return Ok(());
    }

    let srx_sn = locate_or_build_srx_sn(repo_root, parsed.srx_sn.as_deref())?;
    let sn_asset_gen = locate_or_build_sn_asset_gen(repo_root, parsed.sn_asset_gen.as_deref())?;
    let (clang_bin, clangxx_bin) = detect_clang_pair();
    let gnu_gcc = detect_real_gnu_gcc();
    let msvc_cl = detect_msvc_cl();
    let clang_ver = clang_bin.as_deref().map_or_else(
        || "unmeasured".to_owned(),
        |b| run_cmd_first_line(b, &["--version"]),
    );
    let clangxx_ver = clangxx_bin.as_deref().map_or_else(
        || "unmeasured".to_owned(),
        |b| run_cmd_first_line(b, &["--version"]),
    );
    let gnu_gcc_ver = gnu_gcc
        .as_ref()
        .map_or_else(|| "unmeasured".to_owned(), |(_, v)| v.clone());
    let msvc_ver = msvc_cl
        .as_ref()
        .map_or_else(|| "unmeasured".to_owned(), |(_, v)| v.clone());
    let node_ver = if crate::g2::find_in_path("node").is_some() {
        run_cmd_first_line("node", &["--version"])
    } else {
        "unmeasured".to_owned()
    };

    let mut receipts = Vec::with_capacity(parsed.fixtures.len());
    for spec in parsed.fixtures {
        eprintln!("[bench asset-gen] fixture={}", spec.id);
        receipts.push(run_fixture(
            spec,
            &srx_sn,
            &sn_asset_gen,
            clang_bin.as_deref(),
            clangxx_bin.as_deref(),
            gnu_gcc.as_ref(),
            msvc_cl.as_ref(),
            parsed.warmup,
            parsed.iters,
        )?);
    }
    let comparisons = build_raw_comparisons(&receipts);
    let tier0_p99s: Vec<(&str, f64)> = receipts
        .iter()
        .filter_map(|r| r.tier0.timing.map(|t| (r.spec.id, t.p99_ms)))
        .collect();
    let mut static_gains = Vec::new();
    let mut sn_gains = Vec::new();
    for c in &comparisons {
        let base = receipts.iter().find(|r| r.spec.id == c.base_id);
        if base.is_some_and(|r| r.c23_embed_o2.embed_active == Some(true)) {
            static_gains.extend(c.embed_vs_static_compile_p50_pct);
            static_gains.extend(c.embed_vs_static_obj_bytes_pct);
            sn_gains.extend(c.embed_vs_sn_compile_p50_pct);
            sn_gains.extend(c.embed_vs_sn_obj_bytes_pct);
        }
        if base.is_some_and(|r| r.gcc_c23_embed_o2.embed_active == Some(true)) {
            static_gains.extend(c.gcc_embed_vs_static_compile_p50_pct);
            static_gains.extend(c.gcc_embed_vs_static_obj_bytes_pct);
        }
    }
    let wasm_headroom_ok = receipts.iter().filter(|r| r.tier2.status == "ok").all(|r| {
        r.tier2
            .sections
            .as_ref()
            .and_then(|s| s.headroom_initial_mem_bytes)
            .is_some_and(|h| h > 0)
    });
    let wasm_parity_ok = receipts
        .iter()
        .all(|r| matches!(r.tier2.node_g10_parity, "ok" | "unmeasured"));
    let decision = evaluate_phase15_gates(
        &tier0_p99s,
        &static_gains,
        &sn_gains,
        wasm_headroom_ok,
        wasm_parity_ok,
    );

    let report = format_report_json(
        repo_root,
        parsed.warmup,
        parsed.iters,
        &clang_ver,
        &clangxx_ver,
        &gnu_gcc_ver,
        &msvc_ver,
        &node_ver,
        &receipts,
        &comparisons,
        &decision,
    );
    if let Some(path) = parsed.json_out {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            ensure_real_parent_dir(parent)?;
        }
        write_atomic_nofollow(&path, format!("{report}\n").as_bytes())
            .map_err(|e| format!("failed writing '{}': {e}", path.display()))?;
    }
    println!("{report}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn push_leb_u32(out: &mut Vec<u8>, mut val: u32) {
        loop {
            let mut byte = (val & 0x7F) as u8;
            val >>= 7;
            if val != 0 {
                byte |= 0x80;
            }
            out.push(byte);
            if val == 0 {
                break;
            }
        }
    }

    fn build_synthetic_wasm(
        min_pages: u32,
        max_pages: Option<u32>,
        data_offset: u32,
        data_len: u32,
    ) -> Vec<u8> {
        let mut wasm = vec![0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00];
        let mut mem = Vec::new();
        push_leb_u32(&mut mem, 1);
        mem.push(u8::from(max_pages.is_some()));
        push_leb_u32(&mut mem, min_pages);
        if let Some(mp) = max_pages {
            push_leb_u32(&mut mem, mp);
        }
        wasm.push(5);
        push_leb_u32(&mut wasm, mem.len() as u32);
        wasm.extend_from_slice(&mem);
        let mut data = Vec::new();
        push_leb_u32(&mut data, 1);
        push_leb_u32(&mut data, 0);
        data.push(0x41);
        let mut off = data_offset as i32;
        loop {
            let mut byte = (off & 0x7F) as u8;
            off >>= 7;
            let done = (off == 0 && (byte & 0x40) == 0) || (off == -1 && (byte & 0x40) != 0);
            if !done {
                byte |= 0x80;
            }
            data.push(byte);
            if done {
                break;
            }
        }
        data.push(0x0B);
        push_leb_u32(&mut data, data_len);
        data.extend(std::iter::repeat_n(0xAAu8, data_len as usize));
        wasm.push(11);
        push_leb_u32(&mut wasm, data.len() as u32);
        wasm.extend_from_slice(&data);
        wasm
    }

    #[test]
    fn csv_sizing_matches_exact_4096x32_limits() {
        let bool_fields = vec![(1usize, 1usize); CSV_MAX_COLS];
        assert_eq!(aligned_struct_bytes(&bool_fields), CSV_BOOL_ROW_BYTES);
        assert_eq!(CSV_MAX_ROWS * aligned_struct_bytes(&bool_fields), 131_072);

        let mixed_fields = mixed_layout();
        assert_eq!(mixed_fields.len(), CSV_MAX_COLS);
        assert_eq!(aligned_struct_bytes(&mixed_fields), CSV_MIXED_ROW_BYTES);
        assert_eq!(CSV_MAX_ROWS * aligned_struct_bytes(&mixed_fields), 262_144);

        let sb = generate_csv_bool(4);
        assert_eq!(sb.lines().count(), 5);
        assert_eq!(sb.lines().next().map(|h| h.split(',').count()), Some(32));
        let sm = generate_csv_mixed(4);
        assert_eq!(sm.lines().count(), 5);
        assert_eq!(sm.lines().next().map(|h| h.split(',').count()), Some(32));
        assert!(!contains_secret_prefix(sb.as_bytes()));
        assert!(!contains_secret_prefix(sm.as_bytes()));
    }

    #[test]
    fn wasm_section_parser_decodes_memory_and_data_headroom() -> Result<(), String> {
        let bytes = build_synthetic_wasm(16, Some(256), 524_288, 65_536);
        let parsed = parse_wasm_sections(&bytes)?;
        let mem = parsed.memory.ok_or_else(|| "missing memory".to_owned())?;
        assert_eq!(mem.min_pages, 16);
        assert_eq!(mem.max_pages, Some(256));
        assert_eq!(mem.min_bytes, 1_048_576);
        assert_eq!(mem.max_bytes, Some(16_777_216));
        assert_eq!(parsed.data.segment_count, 1);
        assert_eq!(parsed.data.active_segments, 1);
        assert_eq!(parsed.data.passive_segments, 0);
        assert_eq!(parsed.data.total_payload_bytes, 65_536);
        assert_eq!(parsed.data.max_end_offset, Some(589_824));
        assert_eq!(parsed.headroom_to_base_bytes, Some(458_752));
        assert_eq!(parsed.headroom_initial_mem_bytes, Some(458_752));
        assert!(parse_wasm_sections(b"bad!").is_err());
        Ok(())
    }

    #[test]
    fn u64_sn_formatter_wraps_4_words_per_line_and_is_notrap() -> Result<(), String> {
        let payload = generate_raw_payload(40, 99);
        assert!(!contains_secret_prefix(&payload));
        let sha = sha256_hex(&payload);
        let sn = format_raw_u64_sn("raw_lut", &payload, &sha)?;
        assert!(sn.contains("pub const RAW_LUT_LEN: U32 = 40"));
        assert!(sn.contains("pub const RAW_LUT_WORD_COUNT: U32 = 5"));
        assert!(sn.contains("pub const RAW_LUT_WORDS: [U64; 5] = ["));
        let word_lines: Vec<&str> = sn.lines().filter(|l| l.starts_with("    0x")).collect();
        assert_eq!(word_lines.len(), 2);
        assert_eq!(word_lines[0].split(", ").count(), 4);
        assert_eq!(word_lines[1].split(", ").count(), 1);
        assert!(sn.contains("@no_trap"));
        assert!(sn.contains("as_u8_wrap((word >> sh) & 255)"));
        assert!(format_raw_u64_sn("raw_lut", &[1, 2, 3], &sha).is_err());
        Ok(())
    }

    #[test]
    fn gate_logic_requires_both_g1_breach_and_2pct_embed_gain() {
        let neither = evaluate_phase15_gates(&[("raw_256k", 42.0)], &[1.5], &[1.9], true, true);
        assert!(!neither.gate_a_g1_breach && !neither.gate_b_embed_gain_ge_2pct);
        assert_eq!(neither.phase2a_verdict, "no_go");

        let only_g1 = evaluate_phase15_gates(&[("raw_256k", 150.0)], &[1.2], &[0.5], true, true);
        assert!(only_g1.gate_a_g1_breach && !only_g1.gate_b_embed_gain_ge_2pct);
        assert_eq!(only_g1.phase2a_verdict, "no_go");

        let only_gain = evaluate_phase15_gates(&[("raw_256k", 80.0)], &[5.0], &[8.0], true, true);
        assert!(!only_gain.gate_a_g1_breach && only_gain.gate_b_embed_gain_ge_2pct);
        assert_eq!(only_gain.phase2a_verdict, "no_go");

        let both = evaluate_phase15_gates(&[("raw_256k", 125.0)], &[1.0], &[2.0], true, true);
        assert!(both.gate_a_g1_breach && both.gate_b_embed_gain_ge_2pct);
        assert_eq!(both.phase2a_verdict, "go");
    }

    #[test]
    fn raw_payload_generator_blocks_secret_prefixes() {
        let mut bad = b"xxAKIA1234567890xxbearer tokxx".to_vec();
        assert!(contains_secret_prefix(&bad));
        scrub_secret_prefixes_inplace(&mut bad);
        assert!(!contains_secret_prefix(&bad));

        let big = generate_raw_payload(262_144, 0xA55E_7001);
        assert_eq!(big.len(), 262_144);
        assert!(!contains_secret_prefix(&big));
    }

    #[test]
    fn parse_args_validates_paths_and_scrubs_unknown_tokens() {
        let s = |xs: &[&str]| xs.iter().map(|v| (*v).to_owned()).collect::<Vec<_>>();
        let root = Path::new(".");
        for bad in [
            s(&["--srx-sn", "--self-test"]),
            s(&["--sn-asset-gen", "--self-test"]),
            s(&["--json-out", "../escape.json"]),
            s(&["--json-out", "CON.json"]),
            s(&["--json-out", "dir/COM0.json"]),
        ] {
            assert!(
                parse_args(root, &bad).is_err(),
                "expected rejection for {bad:?}"
            );
        }

        let flag_err = parse_args(root, &s(&["--\x1b[31mSRX-SECRET:tok"]))
            .err()
            .unwrap_or_default();
        assert!(!flag_err.contains('\x1b'), "raw ESC leaked: {flag_err}");
        assert!(!flag_err.contains("tok"), "secret leaked: {flag_err}");
        assert!(
            flag_err.contains("[REDACTED:K-INV-12]"),
            "expected redaction: {flag_err}"
        );

        let fix_err = parse_fixtures_list("\x1b[31mSRX-SECRET:fix_tok")
            .err()
            .unwrap_or_default();
        assert!(!fix_err.contains('\x1b'), "raw ESC leaked: {fix_err}");
        assert!(!fix_err.contains("fix_tok"), "secret leaked: {fix_err}");
        assert!(
            fix_err.contains("[REDACTED:K-INV-12]"),
            "expected redaction: {fix_err}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn locate_or_build_sn_asset_gen_rejects_symlink_binary() -> Result<(), String> {
        let tmp = TempDirGuard::create("sn-asset-gen-sym")?;
        let real = tmp.path().join("sn-asset-gen-real");
        let link = tmp.path().join("sn-asset-gen-link");
        fs::write(&real, b"#!/bin/sh\n").map_err(|e| e.to_string())?;
        std::os::unix::fs::symlink(&real, &link).map_err(|e| e.to_string())?;
        assert!(locate_or_build_sn_asset_gen(tmp.path(), Some(&real)).is_ok());
        assert!(locate_or_build_sn_asset_gen(tmp.path(), Some(&link)).is_err());
        Ok(())
    }

    #[test]
    fn synthetic_c_controls_cast_return_to_uint8_and_guard_embed() {
        let payload = [0x01u8, 0x02, 0x03, 0x04];
        let static_tu = format_static_c11_control(&payload);
        assert!(static_tu.contains(
            "return (uint8_t)(idx >= (uint32_t)sizeof(sn_bench_blob) ? 0u : sn_bench_blob[idx]);"
        ));
        let embed_tu = format_c23_embed_tu("asset.bin", &payload);
        assert!(embed_tu.contains("__has_embed(\"asset.bin\") == __STDC_EMBED_FOUND__"));
        assert!(embed_tu.contains("#embed \"asset.bin\""));
        assert!(embed_tu.contains(
            "return (uint8_t)(idx >= (uint32_t)sizeof(sn_bench_blob) ? 0u : sn_bench_blob[idx]);"
        ));
    }

    #[test]
    fn raw_comparisons_compute_gcc_embed_gain_pct() {
        let ok_lane = |p50: f64, obj: u64, active: Option<bool>| CompileLaneResult {
            status: "ok",
            timing: Some(TimingTriplet {
                p50_ms: p50,
                p95_ms: p50,
                p99_ms: p50,
            }),
            obj_bytes: Some(obj),
            embed_active: active,
            reason: None,
        };
        let unm = || CompileLaneResult::unmeasured("n/a");
        let receipt = FixtureReceipt {
            spec: FIXTURE_SPECS[0],
            source_bytes: Some(32_768),
            source_sha256: Some("0".repeat(64)),
            sn_bytes: 1_000,
            sn_lines: 10,
            generator: GeneratorResult {
                status: "ok",
                gen_timing: None,
                check_timing: None,
                reason: None,
            },
            tier0: Tier0Result {
                status: "ok",
                timing: None,
                within_100ms: None,
                detail: None,
            },
            emit_c11: EmitC11Result {
                status: "ok",
                timing: None,
                c_bytes: None,
                h_bytes: None,
                detail: None,
            },
            sn_c11_o2: unm(),
            sn_c23_o2: unm(),
            sn_cpp23_o2: unm(),
            gcc_c11_o2: unm(),
            gcc_c23_o2: unm(),
            gcc_static_c11_o2: ok_lane(200.0, 33_488, Some(false)),
            gcc_c23_embed_o2: ok_lane(100.0, 33_488, Some(true)),
            msvc_c11_o2: unm(),
            msvc_cpp23_o2: unm(),
            msvc_static_c11_o2: unm(),
            msvc_embed_fallback_o2: unm(),
            static_c11_o2: ok_lane(150.0, 33_488, Some(false)),
            c23_embed_o2: ok_lane(75.0, 33_488, Some(true)),
            tier2: Tier2Result {
                status: "ok",
                timing: None,
                wasm_bytes: None,
                wasm_gzip_bytes: None,
                sections: None,
                node_g10_parity: "ok",
                node_detail: None,
                detail: None,
            },
        };
        let comps = build_raw_comparisons(&[receipt]);
        assert_eq!(comps.len(), 1);
        assert_eq!(comps[0].gcc_embed_vs_static_compile_p50_pct, Some(50.0));
        assert_eq!(comps[0].gcc_embed_vs_static_obj_bytes_pct, Some(0.0));
        assert_eq!(comps[0].embed_vs_static_compile_p50_pct, Some(50.0));
    }
}
