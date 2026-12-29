//! Zero-dependency pure-Rust DWARF v5 debug-section and WebAssembly `name`-section emitter.
//!
//! Shared by `Backend Tier 1` (`sn-emit-core`, ISO C11) and `Backend Tier 2`
//! (`sn-emit-wasm`, `wasm32`/`WASI 0.3`). `#![forbid(unsafe_code)]`, zero external crates.

use crate::backend_common;
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

fn validate_safe_stem(stem: &str) -> Result<(), String> {
    if stem.is_empty()
        || stem.len() > 128
        || stem == "."
        || stem == ".."
        || !stem
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
    {
        return Err(format!("Unsafe DWARF output stem '{stem}'."));
    }
    Ok(())
}

/// One function debug entry feeding DWARF v5 `.debug_info` and `.debug_line`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DwarfFnEntry {
    pub name: String,
    pub line: u32,
    pub col: u32,
    pub code_offset: u32,
    pub code_len: u32,
    pub frame_bytes: u32,
    pub body_hash: String,
}

/// Compilation-unit input for [`emit_dwarf_v5`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DwarfUnit {
    pub producer: String,
    pub file_path: String,
    pub comp_dir: String,
    pub address_size: u8,
    pub functions: Vec<DwarfFnEntry>,
}

/// Encoded DWARF v5 binary sections (`version = 5`, `DW_UT_compile = 0x01`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DwarfSections {
    pub debug_str: Vec<u8>,
    pub debug_abbrev: Vec<u8>,
    pub debug_info: Vec<u8>,
    pub debug_line: Vec<u8>,
}

/// Verified structural summary returned by [`parse_dwarf_v5_summary`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DwarfSummary {
    pub version: u16,
    pub unit_type: u8,
    pub address_size: u8,
    pub subprogram_count: usize,
    pub line_sequences: usize,
    pub string_bytes: usize,
}

/// Parsed entry from a `.wasm.map.yaml` source map (`G7`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WasmSourceMapEntry {
    pub file: String,
    pub fn_path: String,
    pub wasm_export: String,
    pub wasm_func_index: u32,
    pub wasm_code_offset: u32,
    pub wasm_code_len: u32,
    pub line: u32,
    pub col: u32,
    pub body_hash: String,
}

// DWARF v5 constants (DWARF Debugging Information Format Version 5).
const DW_TAG_COMPILE_UNIT: u8 = 0x11;
const DW_TAG_SUBPROGRAM: u8 = 0x2E;
const DW_CHILDREN_NO: u8 = 0x00;
const DW_CHILDREN_YES: u8 = 0x01;
const DW_UT_COMPILE: u8 = 0x01;

const DW_AT_NAME: u8 = 0x03;
const DW_AT_STMT_LIST: u8 = 0x10;
const DW_AT_LOW_PC: u8 = 0x11;
const DW_AT_HIGH_PC: u8 = 0x12;
const DW_AT_LANGUAGE: u8 = 0x13;
const DW_AT_COMP_DIR: u8 = 0x1B;
const DW_AT_PRODUCER: u8 = 0x25;
const DW_AT_DECL_COLUMN: u8 = 0x39;
const DW_AT_DECL_FILE: u8 = 0x3A;
const DW_AT_DECL_LINE: u8 = 0x3B;

const DW_FORM_ADDR: u8 = 0x01;
const DW_FORM_DATA2: u8 = 0x05;
const DW_FORM_DATA4: u8 = 0x06;
const DW_FORM_STRP: u8 = 0x0E;
const DW_FORM_UDATA: u8 = 0x0F;
const DW_FORM_SEC_OFFSET: u8 = 0x17;

const DW_LANG_LO_USER: u16 = 0x8000;

const DW_LNCT_PATH: u8 = 0x01;
const DW_LNCT_DIRECTORY_INDEX: u8 = 0x02;

const DW_LNS_COPY: u8 = 0x01;
const DW_LNS_ADVANCE_PC: u8 = 0x02;
const DW_LNS_ADVANCE_LINE: u8 = 0x03;
const DW_LNS_SET_FILE: u8 = 0x04;
const DW_LNS_SET_COLUMN: u8 = 0x05;
const DW_LNE_END_SEQUENCE: u8 = 0x01;
const DW_LNE_SET_ADDRESS: u8 = 0x02;

fn write_uleb128(out: &mut Vec<u8>, mut val: u64) {
    loop {
        let mut byte = u8::try_from(val & 0x7F).unwrap_or(0);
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

fn write_sleb128(out: &mut Vec<u8>, mut val: i64) {
    loop {
        let mut byte = (val & 0x7F) as u8;
        val >>= 7;
        let done = (val == 0 && (byte & 0x40) == 0) || (val == -1 && (byte & 0x40) != 0);
        if !done {
            byte |= 0x80;
        }
        out.push(byte);
        if done {
            break;
        }
    }
}

fn write_addr(out: &mut Vec<u8>, addr: u32, address_size: u8) {
    if address_size == 8 {
        out.extend_from_slice(&u64::from(addr).to_le_bytes());
    } else {
        out.extend_from_slice(&addr.to_le_bytes());
    }
}

fn intern_str(table: &mut Vec<u8>, cache: &mut BTreeMap<String, u32>, s: &str) -> u32 {
    if let Some(&off) = cache.get(s) {
        return off;
    }
    let off = u32::try_from(table.len()).unwrap_or(0);
    table.extend_from_slice(s.as_bytes());
    table.push(0x00);
    cache.insert(s.to_owned(), off);
    off
}

/// Emits DWARF v5 `.debug_str`, `.debug_abbrev`, `.debug_info`, and `.debug_line` sections.
pub fn emit_dwarf_v5(unit: &DwarfUnit) -> DwarfSections {
    let addr_size = if unit.address_size == 8 { 8u8 } else { 4u8 };
    let mut debug_str = vec![0x00]; // offset 0 = empty sentinel
    let mut str_cache = BTreeMap::new();
    let producer_off = intern_str(&mut debug_str, &mut str_cache, &unit.producer);
    let file_off = intern_str(&mut debug_str, &mut str_cache, &unit.file_path);
    let comp_dir_off = intern_str(&mut debug_str, &mut str_cache, &unit.comp_dir);

    // .debug_abbrev
    let mut debug_abbrev = Vec::new();
    // Abbrev 1: DW_TAG_compile_unit
    write_uleb128(&mut debug_abbrev, 1);
    debug_abbrev.push(DW_TAG_COMPILE_UNIT);
    debug_abbrev.push(DW_CHILDREN_YES);
    for (attr, form) in [
        (DW_AT_PRODUCER, DW_FORM_STRP),
        (DW_AT_LANGUAGE, DW_FORM_DATA2),
        (DW_AT_NAME, DW_FORM_STRP),
        (DW_AT_COMP_DIR, DW_FORM_STRP),
        (DW_AT_STMT_LIST, DW_FORM_SEC_OFFSET),
    ] {
        debug_abbrev.push(attr);
        debug_abbrev.push(form);
    }
    debug_abbrev.push(0);
    debug_abbrev.push(0);
    // Abbrev 2: DW_TAG_subprogram
    write_uleb128(&mut debug_abbrev, 2);
    debug_abbrev.push(DW_TAG_SUBPROGRAM);
    debug_abbrev.push(DW_CHILDREN_NO);
    for (attr, form) in [
        (DW_AT_NAME, DW_FORM_STRP),
        (DW_AT_DECL_FILE, DW_FORM_UDATA),
        (DW_AT_DECL_LINE, DW_FORM_UDATA),
        (DW_AT_DECL_COLUMN, DW_FORM_UDATA),
        (DW_AT_LOW_PC, DW_FORM_ADDR),
        (DW_AT_HIGH_PC, DW_FORM_DATA4),
    ] {
        debug_abbrev.push(attr);
        debug_abbrev.push(form);
    }
    debug_abbrev.push(0);
    debug_abbrev.push(0);
    debug_abbrev.push(0); // end table

    // .debug_info body (everything after unit_length)
    let mut info_body = Vec::new();
    info_body.extend_from_slice(&5u16.to_le_bytes()); // DWARF v5
    info_body.push(DW_UT_COMPILE);
    info_body.push(addr_size);
    info_body.extend_from_slice(&0u32.to_le_bytes()); // debug_abbrev_offset

    // Compile unit DIE (abbrev 1)
    write_uleb128(&mut info_body, 1);
    info_body.extend_from_slice(&producer_off.to_le_bytes());
    info_body.extend_from_slice(&DW_LANG_LO_USER.to_le_bytes());
    info_body.extend_from_slice(&file_off.to_le_bytes());
    info_body.extend_from_slice(&comp_dir_off.to_le_bytes());
    info_body.extend_from_slice(&0u32.to_le_bytes()); // DW_AT_stmt_list

    // Subprogram DIEs (abbrev 2)
    let mut sorted_fns = unit.functions.clone();
    sorted_fns.sort_by_key(|f| (f.code_offset, f.line, f.col));
    for f in &sorted_fns {
        let fn_off = intern_str(&mut debug_str, &mut str_cache, &f.name);
        write_uleb128(&mut info_body, 2);
        info_body.extend_from_slice(&fn_off.to_le_bytes());
        write_uleb128(&mut info_body, 0); // file index 0 (DWARF v5)
        write_uleb128(&mut info_body, u64::from(f.line.max(1)));
        write_uleb128(&mut info_body, u64::from(f.col.max(1)));
        write_addr(&mut info_body, f.code_offset, addr_size);
        info_body.extend_from_slice(&f.code_len.to_le_bytes());
    }
    info_body.push(0x00); // end children of compile_unit

    let mut debug_info = Vec::with_capacity(4 + info_body.len());
    let info_len = u32::try_from(info_body.len()).unwrap_or(0);
    debug_info.extend_from_slice(&info_len.to_le_bytes());
    debug_info.extend_from_slice(&info_body);

    // .debug_line header body (everything after header_length)
    let mut line_hdr = vec![
        1,            // minimum_instruction_length
        1,            // maximum_operations_per_instruction
        1,            // default_is_stmt
        (-5i8) as u8, // line_base
        14,           // line_range
        13,           // opcode_base
    ];
    line_hdr.extend_from_slice(&[0, 1, 1, 1, 1, 0, 0, 0, 1, 0, 0, 1]); // std opcode lengths
    // Directories table (DWARF v5 format)
    line_hdr.push(1); // directory_entry_format_count
    write_uleb128(&mut line_hdr, u64::from(DW_LNCT_PATH));
    write_uleb128(&mut line_hdr, u64::from(DW_FORM_STRP));
    write_uleb128(&mut line_hdr, 1); // directories_count
    line_hdr.extend_from_slice(&comp_dir_off.to_le_bytes());
    // File names table (DWARF v5 format, 0-indexed)
    line_hdr.push(2); // file_name_entry_format_count
    write_uleb128(&mut line_hdr, u64::from(DW_LNCT_PATH));
    write_uleb128(&mut line_hdr, u64::from(DW_FORM_STRP));
    write_uleb128(&mut line_hdr, u64::from(DW_LNCT_DIRECTORY_INDEX));
    write_uleb128(&mut line_hdr, u64::from(DW_FORM_UDATA));
    write_uleb128(&mut line_hdr, 1); // file_names_count
    line_hdr.extend_from_slice(&file_off.to_le_bytes());
    write_uleb128(&mut line_hdr, 0); // directory index 0

    // .debug_line program
    let mut line_prog = Vec::new();
    for f in &sorted_fns {
        // DW_LNE_set_address
        line_prog.push(0x00);
        write_uleb128(&mut line_prog, u64::from(1 + addr_size));
        line_prog.push(DW_LNE_SET_ADDRESS);
        write_addr(&mut line_prog, f.code_offset, addr_size);
        // DW_LNS_set_file 0
        line_prog.push(DW_LNS_SET_FILE);
        write_uleb128(&mut line_prog, 0);
        // DW_LNS_advance_line (line resets to 1 at sequence start)
        let delta = i64::from(f.line.max(1)) - 1;
        line_prog.push(DW_LNS_ADVANCE_LINE);
        write_sleb128(&mut line_prog, delta);
        // DW_LNS_set_column
        line_prog.push(DW_LNS_SET_COLUMN);
        write_uleb128(&mut line_prog, u64::from(f.col.max(1)));
        // DW_LNS_copy
        line_prog.push(DW_LNS_COPY);
        // DW_LNS_advance_pc to end of function
        line_prog.push(DW_LNS_ADVANCE_PC);
        write_uleb128(&mut line_prog, u64::from(f.code_len.max(1)));
        // DW_LNE_end_sequence
        line_prog.push(0x00);
        write_uleb128(&mut line_prog, 1);
        line_prog.push(DW_LNE_END_SEQUENCE);
    }

    let mut line_body = Vec::new();
    line_body.extend_from_slice(&5u16.to_le_bytes()); // DWARF v5
    line_body.push(addr_size);
    line_body.push(0); // segment_selector_size
    let hdr_len = u32::try_from(line_hdr.len()).unwrap_or(0);
    line_body.extend_from_slice(&hdr_len.to_le_bytes());
    line_body.extend_from_slice(&line_hdr);
    line_body.extend_from_slice(&line_prog);

    let mut debug_line = Vec::with_capacity(4 + line_body.len());
    let line_len = u32::try_from(line_body.len()).unwrap_or(0);
    debug_line.extend_from_slice(&line_len.to_le_bytes());
    debug_line.extend_from_slice(&line_body);

    DwarfSections {
        debug_str,
        debug_abbrev,
        debug_info,
        debug_line,
    }
}

/// Writes DWARF v5 section sidecars (`<stem>.debug_str`, `.debug_abbrev`, `.debug_info`, `.debug_line`).
pub fn write_dwarf_v5_files(
    sections: &DwarfSections,
    out_dir: &Path,
    stem: &str,
) -> Result<(), String> {
    validate_safe_stem(stem)?;
    if !out_dir.as_os_str().is_empty() {
        backend_common::reject_symlink_dir(out_dir)?;
        fs::create_dir_all(out_dir)
            .map_err(|e| format!("Failed creating out_dir '{}': {e}", out_dir.display()))?;
        backend_common::reject_symlink_dir(out_dir)?;
    }
    for (suffix, bytes) in [
        ("debug_str", &sections.debug_str),
        ("debug_abbrev", &sections.debug_abbrev),
        ("debug_info", &sections.debug_info),
        ("debug_line", &sections.debug_line),
    ] {
        let path = out_dir.join(format!("{stem}.{suffix}"));
        backend_common::write_regular_atomic(&path, bytes, "dwarf")?;
    }
    Ok(())
}

/// Encodes the payload of a standard WebAssembly `name` custom section (subsection 1: function names).
pub fn emit_wasm_name_section(funcs: &[(u32, &str)]) -> Vec<u8> {
    let mut sorted = funcs.to_vec();
    sorted.sort_by_key(|(idx, _)| *idx);
    let mut sub = Vec::new();
    write_uleb128(&mut sub, u64::try_from(sorted.len()).unwrap_or(0));
    for (idx, name) in sorted {
        write_uleb128(&mut sub, u64::from(idx));
        write_uleb128(&mut sub, u64::try_from(name.len()).unwrap_or(0));
        sub.extend_from_slice(name.as_bytes());
    }
    let mut out = vec![0x01]; // subsection ID 1 = function names
    write_uleb128(&mut out, u64::try_from(sub.len()).unwrap_or(0));
    out.extend_from_slice(&sub);
    out
}

fn read_u16_le(bytes: &[u8], pos: usize) -> Result<u16, String> {
    let end = pos
        .checked_add(2)
        .ok_or_else(|| "Truncated DWARF u16.".to_owned())?;
    let slice = bytes
        .get(pos..end)
        .ok_or_else(|| "Truncated DWARF u16.".to_owned())?;
    Ok(u16::from_le_bytes([slice[0], slice[1]]))
}

fn read_u32_le(bytes: &[u8], pos: usize) -> Result<u32, String> {
    let end = pos
        .checked_add(4)
        .ok_or_else(|| "Truncated DWARF u32.".to_owned())?;
    let slice = bytes
        .get(pos..end)
        .ok_or_else(|| "Truncated DWARF u32.".to_owned())?;
    Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn skip_uleb128(bytes: &[u8], pos: &mut usize) -> Result<(), String> {
    for _ in 0..10 {
        let Some(&b) = bytes.get(*pos) else {
            return Err("Truncated ULEB128 in debug_info.".to_owned());
        };
        *pos += 1;
        if (b & 0x80) == 0 {
            return Ok(());
        }
    }
    Err("Overlong ULEB128 in debug_info.".to_owned())
}

/// Validates structural invariants of emitted DWARF v5 sections.
pub fn parse_dwarf_v5_summary(sections: &DwarfSections) -> Result<DwarfSummary, String> {
    let info = &sections.debug_info;
    let info_len = read_u32_le(info, 0)? as usize;
    if 4 + info_len != info.len() {
        return Err(format!(
            "debug_info length mismatch: header={info_len} actual={}",
            info.len().saturating_sub(4)
        ));
    }
    let version = read_u16_le(info, 4)?;
    if version != 5 {
        return Err(format!("Expected DWARF version 5, got {version}."));
    }
    let unit_type = *info.get(6).ok_or("Missing DWARF unit_type.")?;
    if unit_type != DW_UT_COMPILE {
        return Err(format!("Expected DW_UT_compile (1), got {unit_type}."));
    }
    let address_size = *info.get(7).ok_or("Missing DWARF address_size.")?;
    if address_size != 4 && address_size != 8 {
        return Err(format!("Unexpected DWARF address_size {address_size}."));
    }

    let line = &sections.debug_line;
    let line_len = read_u32_le(line, 0)? as usize;
    if 4 + line_len != line.len() {
        return Err(format!(
            "debug_line length mismatch: header={line_len} actual={}",
            line.len().saturating_sub(4)
        ));
    }
    let line_ver = read_u16_le(line, 4)?;
    if line_ver != 5 {
        return Err(format!("Expected debug_line version 5, got {line_ver}."));
    }
    if line.get(6) != Some(&address_size) || line.get(7) != Some(&0) {
        return Err("Unexpected debug_line address_size or segment_selector_size.".to_owned());
    }
    let line_hdr_len = read_u32_le(line, 8)? as usize;
    let prog_start = 12usize.saturating_add(line_hdr_len);
    if prog_start > line.len() {
        return Err("debug_line header_length exceeds section.".to_owned());
    }
    let line_sequences = line[prog_start..]
        .windows(3)
        .filter(|w| *w == [0x00, 0x01, DW_LNE_END_SEQUENCE])
        .count();

    // Walk info DIEs after compile_unit header (12 B header + 1 abbrev + 18 B attrs).
    let mut pos = 12usize;
    if info.get(pos) != Some(&1) {
        return Err("Expected compile_unit DIE abbrev 1.".to_owned());
    }
    pos = pos
        .checked_add(1 + 4 + 2 + 4 + 4 + 4)
        .ok_or_else(|| "Truncated compile_unit DIE in debug_info.".to_owned())?;
    if pos > info.len() {
        return Err("Truncated compile_unit DIE in debug_info.".to_owned());
    }
    let mut subprogram_count = 0usize;
    let mut saw_terminator = false;
    while pos < info.len() {
        let abbrev = info[pos];
        pos += 1;
        if abbrev == 0 {
            saw_terminator = true;
            break;
        }
        if abbrev != 2 {
            return Err(format!("Unexpected DIE abbrev code {abbrev}."));
        }
        let name_off = read_u32_le(info, pos)? as usize;
        if name_off >= sections.debug_str.len() {
            return Err("Subprogram DW_AT_name offset out of bounds.".to_owned());
        }
        pos = pos
            .checked_add(4)
            .ok_or_else(|| "Truncated subprogram DIE in debug_info.".to_owned())?;
        // Skip 3 uleb128 fields (decl_file, decl_line, decl_col).
        for _ in 0..3 {
            skip_uleb128(info, &mut pos)?;
        }
        pos = pos
            .checked_add(usize::from(address_size))
            .and_then(|p| p.checked_add(4))
            .ok_or_else(|| "Truncated subprogram DIE in debug_info.".to_owned())?;
        if pos > info.len() {
            return Err("Truncated subprogram DIE in debug_info.".to_owned());
        }
        subprogram_count += 1;
    }
    if !saw_terminator {
        return Err("Missing compile_unit terminator in debug_info.".to_owned());
    }

    Ok(DwarfSummary {
        version,
        unit_type,
        address_size,
        subprogram_count,
        line_sequences,
        string_bytes: sections.debug_str.len(),
    })
}

/// Parses a `.wasm.map.yaml` source map into structured entries (`G7`).
pub fn parse_wasm_source_map_yaml(yaml: &str) -> Result<Vec<WasmSourceMapEntry>, String> {
    if yaml.len() > backend_common::MAX_SOURCE_MAP_YAML_BYTES {
        return Err(format!(
            "WASM source map YAML exceeds maximum size ({} bytes).",
            backend_common::MAX_SOURCE_MAP_YAML_BYTES
        ));
    }
    let mut file = String::new();
    let mut entries = Vec::new();
    let mut current: Option<WasmSourceMapEntry> = None;

    for raw_line in yaml.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("file:")
            && current.is_none()
        {
            file = backend_common::unquote_yaml_scalar(rest)?;
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("- fn_path:") {
            if let Some(prev) = current.take() {
                if entries.len() >= backend_common::MAX_SOURCE_MAP_ENTRIES {
                    return Err(format!(
                        "WASM source map YAML exceeds maximum entry count ({}).",
                        backend_common::MAX_SOURCE_MAP_ENTRIES
                    ));
                }
                entries.push(prev);
            }
            current = Some(WasmSourceMapEntry {
                file: file.clone(),
                fn_path: backend_common::unquote_yaml_scalar(rest)?,
                wasm_export: String::new(),
                wasm_func_index: 0,
                wasm_code_offset: 0,
                wasm_code_len: 0,
                line: 0,
                col: 0,
                body_hash: String::new(),
            });
            continue;
        }
        let Some(entry) = current.as_mut() else {
            continue;
        };
        if let Some(rest) = trimmed.strip_prefix("wasm_export:") {
            entry.wasm_export = backend_common::unquote_yaml_scalar(rest)?;
        } else if let Some(rest) = trimmed.strip_prefix("wasm_func_index:") {
            entry.wasm_func_index = rest
                .trim()
                .parse::<u32>()
                .map_err(|e| format!("Invalid wasm_func_index '{rest}': {e}"))?;
        } else if let Some(rest) = trimmed.strip_prefix("wasm_code_offset:") {
            entry.wasm_code_offset = rest
                .trim()
                .parse::<u32>()
                .map_err(|e| format!("Invalid wasm_code_offset '{rest}': {e}"))?;
        } else if let Some(rest) = trimmed.strip_prefix("wasm_code_len:") {
            entry.wasm_code_len = rest
                .trim()
                .parse::<u32>()
                .map_err(|e| format!("Invalid wasm_code_len '{rest}': {e}"))?;
        } else if let Some(rest) = trimmed.strip_prefix("line:") {
            entry.line = rest
                .trim()
                .parse::<u32>()
                .map_err(|e| format!("Invalid wasm map line '{rest}': {e}"))?;
        } else if let Some(rest) = trimmed.strip_prefix("col:") {
            entry.col = rest
                .trim()
                .parse::<u32>()
                .map_err(|e| format!("Invalid wasm map col '{rest}': {e}"))?;
        } else if let Some(rest) = trimmed.strip_prefix("body_hash:") {
            entry.body_hash = backend_common::unquote_yaml_scalar(rest)?;
        }
    }
    if let Some(last) = current.take() {
        if entries.len() >= backend_common::MAX_SOURCE_MAP_ENTRIES {
            return Err(format!(
                "WASM source map YAML exceeds maximum entry count ({}).",
                backend_common::MAX_SOURCE_MAP_ENTRIES
            ));
        }
        entries.push(last);
    }
    Ok(entries)
}

/// Resolves a WebAssembly function index back to its `.sn` source entry.
pub fn lookup_wasm_trap_by_func_index(
    yaml: &str,
    func_index: u32,
) -> Result<WasmSourceMapEntry, String> {
    parse_wasm_source_map_yaml(yaml)?
        .into_iter()
        .find(|e| e.wasm_func_index == func_index)
        .ok_or_else(|| format!("WASM source map has no entry for func_index {func_index}."))
}

/// Resolves a byte offset inside WebAssembly Section 10 Code back to its `.sn` source entry.
pub fn lookup_wasm_trap_by_code_offset(
    yaml: &str,
    offset: u32,
) -> Result<WasmSourceMapEntry, String> {
    parse_wasm_source_map_yaml(yaml)?
        .into_iter()
        .find(|e| {
            e.wasm_code_len > 0
                && e.wasm_code_offset <= offset
                && offset < e.wasm_code_offset.saturating_add(e.wasm_code_len)
        })
        .ok_or_else(|| format!("WASM source map has no entry covering code offset {offset}."))
}

/// Resolves a WebAssembly export or function name back to its `.sn` source entry.
pub fn lookup_wasm_trap_by_symbol(yaml: &str, symbol: &str) -> Result<WasmSourceMapEntry, String> {
    parse_wasm_source_map_yaml(yaml)?
        .into_iter()
        .find(|e| e.wasm_export == symbol || e.fn_path == symbol)
        .ok_or_else(|| format!("WASM source map has no entry for symbol '{symbol}'."))
}

/// Formats a `K-INV-12`-checked WASM trap report.
pub fn format_wasm_trap_report(entry: &WasmSourceMapEntry) -> Result<String, String> {
    crate::c11::scrub_source_map_for_diagnostics(&entry.file)?;
    crate::c11::scrub_source_map_for_diagnostics(&entry.fn_path)?;
    crate::c11::scrub_source_map_for_diagnostics(&entry.body_hash)?;
    let report = format!(
        "file={} line={} col={} fn_path={} wasm_func_index={} body_hash={}",
        backend_common::sanitize_trap_field(&entry.file),
        entry.line,
        entry.col,
        backend_common::sanitize_trap_field(&entry.fn_path),
        entry.wasm_func_index,
        backend_common::sanitize_trap_field(&entry.body_hash)
    );
    crate::c11::scrub_source_map_for_diagnostics(&report)?;
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn write_dwarf_v5_files_rejects_traversal_and_symlinks() -> Result<(), String> {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!("srx-sn-dwarf-{}-{nanos}", std::process::id()));
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let sections = DwarfSections {
            debug_str: vec![0],
            debug_abbrev: vec![0],
            debug_info: vec![0],
            debug_line: vec![0],
        };
        assert!(write_dwarf_v5_files(&sections, &dir, "../escape").is_err());

        #[cfg(unix)]
        {
            let real_dir = dir.join("real");
            fs::create_dir_all(&real_dir).map_err(|e| e.to_string())?;
            let outside = dir.join("outside.bin");
            fs::write(&outside, b"keep").map_err(|e| e.to_string())?;
            std::os::unix::fs::symlink(&outside, dir.join("mod.debug_str"))
                .map_err(|e| e.to_string())?;
            assert!(write_dwarf_v5_files(&sections, &dir, "mod").is_err());
            assert_eq!(fs::read(&outside).map_err(|e| e.to_string())?, b"keep");

            let link_dir = dir.join("link_dir");
            std::os::unix::fs::symlink(&real_dir, &link_dir).map_err(|e| e.to_string())?;
            assert!(write_dwarf_v5_files(&sections, &link_dir, "mod").is_err());
            assert!(write_dwarf_v5_files(&sections, &link_dir.join("nested"), "mod").is_err());
            assert!(!real_dir.join("nested").exists());
        }

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn parse_dwarf_v5_summary_rejects_truncated_and_malformed_sections() -> Result<(), String> {
        let base = emit_dwarf_v5(&DwarfUnit {
            producer: "srx-sn".to_owned(),
            file_path: "a.sn".to_owned(),
            comp_dir: ".".to_owned(),
            address_size: 4,
            functions: vec![DwarfFnEntry {
                name: "f".to_owned(),
                line: 2,
                col: 1,
                code_offset: 0,
                code_len: 8,
                frame_bytes: 0,
                body_hash: "00".to_owned(),
            }],
        });
        assert!(parse_dwarf_v5_summary(&base).is_ok());

        // Truncate subprogram DIE before high_pc and patch length header.
        let mut trunc = base.clone();
        trunc.debug_info.truncate(trunc.debug_info.len() - 3);
        let trunc_len = u32::try_from(trunc.debug_info.len() - 4).map_err(|e| e.to_string())?;
        trunc.debug_info[..4].copy_from_slice(&trunc_len.to_le_bytes());
        assert!(parse_dwarf_v5_summary(&trunc).is_err());

        // Remove trailing compile_unit terminator (0x00) and patch length header.
        let mut no_term = base.clone();
        no_term.debug_info.pop();
        let no_term_len = u32::try_from(no_term.debug_info.len() - 4).map_err(|e| e.to_string())?;
        no_term.debug_info[..4].copy_from_slice(&no_term_len.to_le_bytes());
        assert!(parse_dwarf_v5_summary(&no_term).is_err());

        // Set ULEB128 continuation bit through end of debug_info.
        let mut bad_uleb = base.clone();
        let uleb_start = 12 + 1 + 18 + 1 + 4;
        for b in &mut bad_uleb.debug_info[uleb_start..] {
            *b = 0x80;
        }
        assert!(parse_dwarf_v5_summary(&bad_uleb).is_err());

        // Mismatch debug_line address_size byte.
        let mut bad_line = base;
        bad_line.debug_line[6] = 8;
        assert!(parse_dwarf_v5_summary(&bad_line).is_err());
        Ok(())
    }

    #[test]
    fn format_wasm_trap_report_strips_controls_and_catches_obfuscated_secrets() -> Result<(), String>
    {
        let dirty = WasmSourceMapEntry {
            file: "a\x1b[31m\x1b]0;title\x07.sn\n\u{202E}\u{E0001}".to_owned(),
            fn_path: "f\r\x07\x1bPignored\x1b\\n".to_owned(),
            wasm_export: "fn".to_owned(),
            wasm_func_index: 1,
            wasm_code_offset: 0,
            wasm_code_len: 4,
            line: 3,
            col: 2,
            body_hash: "ab\u{200B}cd".to_owned(),
        };
        let rendered = format_wasm_trap_report(&dirty)?;
        assert_eq!(
            rendered,
            "file=a.sn line=3 col=2 fn_path=fn wasm_func_index=1 body_hash=abcd"
        );

        assert!(parse_wasm_source_map_yaml("file: \"unterminated\n").is_err());

        let obfuscated = WasmSourceMapEntry {
            file: "sk_\u{200B}live_secret.sn".to_owned(),
            fn_path: "f".to_owned(),
            wasm_export: "f".to_owned(),
            wasm_func_index: 0,
            wasm_code_offset: 0,
            wasm_code_len: 4,
            line: 1,
            col: 1,
            body_hash: "00".to_owned(),
        };
        assert!(format_wasm_trap_report(&obfuscated).is_err());

        for bad in [
            "\u{009B}SRX-PQC-SK1:trap_secret",
            "\x1b[AKIA1234567890ABCDEF",
            "\x1bSRX-PQC-SK1:esc_secret",
        ] {
            assert!(
                format_wasm_trap_report(&WasmSourceMapEntry {
                    file: bad.to_owned(),
                    ..obfuscated.clone()
                })
                .is_err(),
                "expected rejection for file={bad:?}"
            );
            assert!(
                format_wasm_trap_report(&WasmSourceMapEntry {
                    file: "ok.sn".to_owned(),
                    fn_path: bad.to_owned(),
                    ..obfuscated.clone()
                })
                .is_err(),
                "expected rejection for fn_path={bad:?}"
            );
            assert!(
                format_wasm_trap_report(&WasmSourceMapEntry {
                    file: "ok.sn".to_owned(),
                    fn_path: "f".to_owned(),
                    body_hash: bad.to_owned(),
                    ..obfuscated.clone()
                })
                .is_err(),
                "expected rejection for body_hash={bad:?}"
            );
        }
        Ok(())
    }
}
