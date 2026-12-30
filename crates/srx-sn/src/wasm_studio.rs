//! Zero-import `studio_v1` linear-memory WASM ABI synthesis (`ADR-0009`).
//!
//! Wraps a pure-`.sn` `pub fn studio_run_compile(...) -> U32` kernel inside the
//! exact 9-export (`memory` + 8 `studio_*` functions) contract expected by
//! `crates/sn-island/src/boot.rs` (`STUDIO_BOOT_JS`).

use crate::catalog::DIAG_WASM_EVAL_V1;
use crate::frontend::{Diagnostic, FixKind, Span};
use crate::ir::{FnIr, IrTy, StructIr};
use std::collections::BTreeMap;

/// Number of synthesized `studio_*` shim functions appended after module functions.
pub(crate) const STUDIO_SHIM_FN_COUNT: usize = 8;

/// Exact ordered export names synthesized for `--studio-v1`.
pub(crate) const STUDIO_EXPORT_NAMES: [&str; STUDIO_SHIM_FN_COUNT] = [
    "studio_init",
    "studio_in_ptr",
    "studio_in_cap",
    "studio_compile",
    "studio_out_ptr",
    "studio_out_len",
    "studio_status_ptr",
    "studio_status_len",
];

const WASM_I32: u8 = 0x7F;

/// Verified static linear-memory layout for one `studio_v1` module.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct StudioV1Layout {
    pub(crate) kernel_fn_idx: u32,
    pub(crate) in_ptr: u32,
    pub(crate) in_cap: u32,
    pub(crate) src_len_off: u32,
    pub(crate) out_ptr: u32,
    pub(crate) out_cap: u32,
    pub(crate) out_len_off: u32,
    pub(crate) status_ptr: u32,
    pub(crate) status_cap: u32,
    pub(crate) status_len_off: u32,
    pub(crate) toks_ptr: u32,
    pub(crate) ast_ptr: u32,
    pub(crate) end_bytes: usize,
}

fn studio_diag(file: &str, span: Span, fn_name: &str, message: String) -> Vec<Diagnostic> {
    vec![Diagnostic {
        code: DIAG_WASM_EVAL_V1.to_owned(),
        file: file.to_owned(),
        span,
        fn_name: fn_name.to_owned(),
        message,
        fix_kind: FixKind::Mechanical,
        delta: String::new(),
    }]
}

fn effective_export_name<'a>(raw: &'a str, strip_prefix: Option<&str>) -> &'a str {
    strip_prefix
        .and_then(|p| raw.strip_prefix(p))
        .unwrap_or(raw)
}

fn align_up_usize(val: usize, align: usize) -> Option<usize> {
    if align <= 1 {
        return Some(val);
    }
    let mask = align.checked_sub(1)?;
    let bumped = val.checked_add(mask)?;
    Some(bumped & !mask)
}

fn write_uleb128(out: &mut Vec<u8>, mut val: u64) {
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

fn write_sleb128_i32(out: &mut Vec<u8>, mut val: i32) {
    loop {
        let byte = (val & 0x7F) as u8;
        val >>= 7;
        let done = (val == 0 && (byte & 0x40) == 0) || (val == -1 && (byte & 0x40) != 0);
        out.push(if done { byte } else { byte | 0x80 });
        if done {
            break;
        }
    }
}

fn push_i32_const(out: &mut Vec<u8>, val: u32) {
    out.push(0x41);
    write_sleb128_i32(out, val as i32);
}

fn inspect_byte_buf_struct(
    file: &str,
    fn_name: &str,
    role: &str,
    st: &StructIr,
) -> Result<(u32, u32), Vec<Diagnostic>> {
    let Some(bytes_field) = st.fields.iter().find(|f| f.name == "bytes") else {
        return Err(studio_diag(
            file,
            Span::single(1, 1),
            fn_name,
            format!(
                "studio_v1 {role} struct '{}' is missing field 'bytes'.",
                st.name
            ),
        ));
    };
    if bytes_field.offset != 0 {
        return Err(studio_diag(
            file,
            Span::single(1, 1),
            fn_name,
            format!(
                "studio_v1 {role} struct '{}' field 'bytes' must be at offset 0 (got {}).",
                st.name, bytes_field.offset
            ),
        ));
    }
    let cap_usize = match &bytes_field.ty {
        IrTy::Array(inner, cap) if matches!(inner.as_ref(), IrTy::U8) && *cap > 0 => *cap,
        other => {
            return Err(studio_diag(
                file,
                Span::single(1, 1),
                fn_name,
                format!(
                    "studio_v1 {role} struct '{}' field 'bytes' must be [U8; N] with N > 0 (got {other:?}).",
                    st.name
                ),
            ));
        }
    };
    let cap = u32::try_from(cap_usize).map_err(|_| {
        studio_diag(
            file,
            Span::single(1, 1),
            fn_name,
            format!("studio_v1 {role} buffer cap overflows u32."),
        )
    })?;
    let Some(len_field) = st.fields.iter().find(|f| f.name == "len") else {
        return Err(studio_diag(
            file,
            Span::single(1, 1),
            fn_name,
            format!(
                "studio_v1 {role} struct '{}' is missing field 'len'.",
                st.name
            ),
        ));
    };
    if !matches!(len_field.ty, IrTy::U32) {
        return Err(studio_diag(
            file,
            Span::single(1, 1),
            fn_name,
            format!(
                "studio_v1 {role} struct '{}' field 'len' must have type U32 (got {:?}).",
                st.name, len_field.ty
            ),
        ));
    }
    if len_field.offset.saturating_add(4) > st.size {
        return Err(studio_diag(
            file,
            Span::single(1, 1),
            fn_name,
            format!(
                "studio_v1 {role} struct '{}' field 'len' exceeds struct size.",
                st.name
            ),
        ));
    }
    let len_off = u32::try_from(len_field.offset).map_err(|_| {
        studio_diag(
            file,
            Span::single(1, 1),
            fn_name,
            format!("studio_v1 {role} field 'len' offset overflows u32."),
        )
    })?;
    Ok((cap, len_off))
}

fn ref_struct<'a>(
    file: &str,
    fn_name: &str,
    role: &str,
    ty: &IrTy,
    expect_mut: bool,
    structs: &BTreeMap<&'a str, &'a StructIr>,
) -> Result<&'a StructIr, Vec<Diagnostic>> {
    match ty {
        IrTy::Ref { is_mut, inner } if *is_mut == expect_mut => match inner.as_ref() {
            IrTy::Named(name) => structs.get(name.as_str()).copied().ok_or_else(|| {
                studio_diag(
                    file,
                    Span::single(1, 1),
                    fn_name,
                    format!("studio_v1 {role} parameter struct '{name}' was not found."),
                )
            }),
            other => Err(studio_diag(
                file,
                Span::single(1, 1),
                fn_name,
                format!("studio_v1 {role} parameter must reference a struct (got {other:?})."),
            )),
        },
        other => Err(studio_diag(
            file,
            Span::single(1, 1),
            fn_name,
            format!(
                "studio_v1 {role} parameter must be {}struct (got {other:?}).",
                if expect_mut { "&mut " } else { "&" }
            ),
        )),
    }
}

/// Validates `--studio-v1` preconditions before lowering function bodies.
pub(crate) fn validate_studio_v1_header(
    file: &str,
    functions: &[FnIr],
    imports_empty: bool,
    emit_eval_v1: bool,
    strip_export_prefix: Option<&str>,
) -> Result<usize, Vec<Diagnostic>> {
    if emit_eval_v1 {
        return Err(studio_diag(
            file,
            Span::single(1, 1),
            "studio_run_compile",
            "studio_v1 and eval_v1 cannot be enabled at the same time.".to_owned(),
        ));
    }
    if !imports_empty {
        return Err(studio_diag(
            file,
            Span::single(1, 1),
            "studio_run_compile",
            "studio_v1 modules must declare zero host or WASI imports.".to_owned(),
        ));
    }
    let matches: Vec<usize> = functions
        .iter()
        .enumerate()
        .filter(|(_, f)| {
            f.is_pub && effective_export_name(&f.name, strip_export_prefix) == "studio_run_compile"
        })
        .map(|(idx, _)| idx)
        .collect();
    let [pos] = matches.as_slice() else {
        let msg = if matches.is_empty() {
            "studio_v1 requires exported pub fn studio_run_compile(src, in_len, out_mode, toks, ast, out, status) -> U32."
        } else {
            "studio_v1 found multiple pub functions resolving to 'studio_run_compile'."
        };
        return Err(studio_diag(
            file,
            Span::single(1, 1),
            "studio_run_compile",
            msg.to_owned(),
        ));
    };
    let kernel = &functions[*pos];
    if kernel.params.len() != 7 || !matches!(kernel.ret_ty, IrTy::U32) {
        return Err(studio_diag(
            file,
            kernel.span,
            &kernel.name,
            "studio_v1 'studio_run_compile' must take 7 parameters and return U32.".to_owned(),
        ));
    }
    if !matches!(kernel.params[1].1, IrTy::U32) || !matches!(kernel.params[2].1, IrTy::U32) {
        return Err(studio_diag(
            file,
            kernel.span,
            &kernel.name,
            "studio_v1 'studio_run_compile' params 1 (in_len) and 2 (out_mode) must be U32."
                .to_owned(),
        ));
    }
    Ok(*pos)
}

/// Computes static linear-memory addresses for all 5 `studio_v1` scratch buffers.
pub(crate) fn plan_studio_v1_layout(
    file: &str,
    kernel: &FnIr,
    kernel_fn_idx: u32,
    structs: &BTreeMap<&str, &StructIr>,
    data_segment_base: u32,
    rodata_len: usize,
    max_pages: u32,
) -> Result<StudioV1Layout, Vec<Diagnostic>> {
    let src_st = ref_struct(
        file,
        &kernel.name,
        "src",
        &kernel.params[0].1,
        false,
        structs,
    )?;
    let toks_st = ref_struct(
        file,
        &kernel.name,
        "toks",
        &kernel.params[3].1,
        true,
        structs,
    )?;
    let ast_st = ref_struct(
        file,
        &kernel.name,
        "ast",
        &kernel.params[4].1,
        true,
        structs,
    )?;
    let out_st = ref_struct(
        file,
        &kernel.name,
        "out",
        &kernel.params[5].1,
        true,
        structs,
    )?;
    let status_st = ref_struct(
        file,
        &kernel.name,
        "status",
        &kernel.params[6].1,
        true,
        structs,
    )?;

    let (in_cap, src_len_off) = inspect_byte_buf_struct(file, &kernel.name, "src", src_st)?;
    let (out_cap, out_len_off) = inspect_byte_buf_struct(file, &kernel.name, "out", out_st)?;
    let (status_cap, status_len_off) =
        inspect_byte_buf_struct(file, &kernel.name, "status", status_st)?;

    let mut cursor = (data_segment_base as usize)
        .checked_add(rodata_len)
        .and_then(|v| align_up_usize(v, 16))
        .ok_or_else(|| {
            studio_diag(
                file,
                kernel.span,
                &kernel.name,
                "studio_v1 linear-memory cursor overflow.".to_owned(),
            )
        })?;

    let mut alloc = |size: usize| -> Result<u32, Vec<Diagnostic>> {
        let ptr = u32::try_from(cursor).map_err(|_| {
            studio_diag(
                file,
                kernel.span,
                &kernel.name,
                "studio_v1 buffer address overflows u32.".to_owned(),
            )
        })?;
        cursor = cursor
            .checked_add(size)
            .and_then(|v| align_up_usize(v, 16))
            .ok_or_else(|| {
                studio_diag(
                    file,
                    kernel.span,
                    &kernel.name,
                    "studio_v1 buffer layout overflows usize.".to_owned(),
                )
            })?;
        Ok(ptr)
    };

    let in_ptr = alloc(src_st.size)?;
    let out_ptr = alloc(out_st.size)?;
    let status_ptr = alloc(status_st.size)?;
    let toks_ptr = alloc(toks_st.size)?;
    let ast_ptr = alloc(ast_st.size)?;

    let max_bytes = usize::try_from(max_pages)
        .unwrap_or(usize::MAX)
        .saturating_mul(65_536);
    if cursor > i32::MAX as usize || cursor > max_bytes {
        return Err(studio_diag(
            file,
            kernel.span,
            &kernel.name,
            format!(
                "studio_v1 static buffers require {cursor} bytes, exceeding host preset max {max_bytes} bytes."
            ),
        ));
    }

    Ok(StudioV1Layout {
        kernel_fn_idx,
        in_ptr,
        in_cap,
        src_len_off,
        out_ptr,
        out_cap,
        out_len_off,
        status_ptr,
        status_cap,
        status_len_off,
        toks_ptr,
        ast_ptr,
        end_bytes: cursor,
    })
}

fn body_const_i32(val: u32) -> Vec<u8> {
    let mut b = Vec::with_capacity(8);
    b.push(0x00); // 0 local declarations
    push_i32_const(&mut b, val);
    b.push(0x0B);
    b
}

fn body_get_global(global_idx: u8) -> Vec<u8> {
    vec![0x00, 0x23, global_idx, 0x0B]
}

fn body_studio_init() -> Vec<u8> {
    let mut b = Vec::with_capacity(16);
    b.push(0x00); // 0 local declarations
    push_i32_const(&mut b, 0);
    b.extend_from_slice(&[0x24, 1]); // global.set __studio_out_len
    push_i32_const(&mut b, 0);
    b.extend_from_slice(&[0x24, 2]); // global.set __studio_status_len
    push_i32_const(&mut b, 1);
    b.push(0x0B);
    b
}

fn body_studio_compile(layout: &StudioV1Layout) -> Vec<u8> {
    let mut b = Vec::with_capacity(128);
    // 1 local declaration group: 2 x i32 locals (2=rc, 3=tmp).
    b.extend_from_slice(&[0x01, 0x02, WASM_I32]);

    // src.len = (in_len <=_u in_cap) ? in_len : 0
    push_i32_const(&mut b, layout.in_ptr.wrapping_add(layout.src_len_off));
    b.extend_from_slice(&[0x20, 0]); // local.get in_len
    push_i32_const(&mut b, layout.in_cap);
    b.extend_from_slice(&[0x4D, 0x04, WASM_I32, 0x20, 0, 0x05]); // i32.le_u; if i32
    push_i32_const(&mut b, 0);
    b.extend_from_slice(&[0x0B, 0x36, 0x02, 0x00]); // end; i32.store align=2 offset=0

    // out.len = 0; status.len = 0
    push_i32_const(&mut b, layout.out_ptr.wrapping_add(layout.out_len_off));
    push_i32_const(&mut b, 0);
    b.extend_from_slice(&[0x36, 0x02, 0x00]);
    push_i32_const(
        &mut b,
        layout.status_ptr.wrapping_add(layout.status_len_off),
    );
    push_i32_const(&mut b, 0);
    b.extend_from_slice(&[0x36, 0x02, 0x00]);

    // rc = studio_run_compile(in_ptr, in_len, out_mode, toks_ptr, ast_ptr, out_ptr, status_ptr)
    push_i32_const(&mut b, layout.in_ptr);
    b.extend_from_slice(&[0x20, 0, 0x20, 1]);
    push_i32_const(&mut b, layout.toks_ptr);
    push_i32_const(&mut b, layout.ast_ptr);
    push_i32_const(&mut b, layout.out_ptr);
    push_i32_const(&mut b, layout.status_ptr);
    b.push(0x10); // call
    write_uleb128(&mut b, u64::from(layout.kernel_fn_idx));
    b.extend_from_slice(&[0x21, 2]); // local.set rc

    // global 1 (__studio_out_len) = (out.len <=_u out_cap) ? out.len : 0
    push_i32_const(&mut b, layout.out_ptr.wrapping_add(layout.out_len_off));
    b.extend_from_slice(&[0x28, 0x02, 0x00, 0x22, 3]); // i32.load; local.tee tmp
    push_i32_const(&mut b, layout.out_cap);
    b.extend_from_slice(&[0x4D, 0x04, WASM_I32, 0x20, 3, 0x05]);
    push_i32_const(&mut b, 0);
    b.extend_from_slice(&[0x0B, 0x24, 1]);

    // global 2 (__studio_status_len) = (status.len <=_u status_cap) ? status.len : 0
    push_i32_const(
        &mut b,
        layout.status_ptr.wrapping_add(layout.status_len_off),
    );
    b.extend_from_slice(&[0x28, 0x02, 0x00, 0x22, 3]); // i32.load; local.tee tmp
    push_i32_const(&mut b, layout.status_cap);
    b.extend_from_slice(&[0x4D, 0x04, WASM_I32, 0x20, 3, 0x05]);
    push_i32_const(&mut b, 0);
    b.extend_from_slice(&[0x0B, 0x24, 2]);

    b.extend_from_slice(&[0x20, 2, 0x0B]); // return rc
    b
}

/// Synthesizes the 8 `STUDIO_EXPORT_NAMES` function bodies in exact export order.
pub(crate) fn synthesize_studio_v1_bodies(
    layout: &StudioV1Layout,
) -> Vec<(&'static str, bool, Vec<u8>)> {
    vec![
        (STUDIO_EXPORT_NAMES[0], false, body_studio_init()),
        (STUDIO_EXPORT_NAMES[1], false, body_const_i32(layout.in_ptr)),
        (STUDIO_EXPORT_NAMES[2], false, body_const_i32(layout.in_cap)),
        (STUDIO_EXPORT_NAMES[3], true, body_studio_compile(layout)),
        (
            STUDIO_EXPORT_NAMES[4],
            false,
            body_const_i32(layout.out_ptr),
        ),
        (STUDIO_EXPORT_NAMES[5], false, body_get_global(1)),
        (
            STUDIO_EXPORT_NAMES[6],
            false,
            body_const_i32(layout.status_ptr),
        ),
        (STUDIO_EXPORT_NAMES[7], false, body_get_global(2)),
    ]
}
