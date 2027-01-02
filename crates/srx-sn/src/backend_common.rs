//! Shared backend helpers for `Backend Tier 1` (ISO C11) and `Backend Tier 2` (`wasm32` / `WASI 0.3`).
//!
//! Pure stable Rust, zero external crates, `#![forbid(unsafe_code)]`.

use crate::frontend::{Expr, Stmt};
use crate::ir::{FnIr, IrTy};
use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// Secondary `G17.3` crypto-exclusion token scan shared by `Backend Tier 1` and `Backend Tier 2`.
pub(crate) const FORBIDDEN_BACKEND_CRYPTO_TOKENS: &[&str] =
    &["subtle", "zeroize", "HostOsSlab", "McuStaticVault"];

pub(crate) fn scan_name_for_crypto_token(name: &str) -> Option<&'static str> {
    FORBIDDEN_BACKEND_CRYPTO_TOKENS
        .iter()
        .copied()
        .find(|tok| name.contains(tok))
}

pub(crate) fn scan_expr_for_crypto_token(expr: &Expr) -> Option<&'static str> {
    match expr {
        Expr::Int(_, _) | Expr::Bool(_, _) | Expr::Str(_, _) => None,
        Expr::Ident(n, _) => scan_name_for_crypto_token(n),
        Expr::Call { callee, args, .. } => scan_name_for_crypto_token(callee)
            .or_else(|| args.iter().find_map(scan_expr_for_crypto_token)),
        Expr::MethodCall {
            receiver,
            method,
            args,
            ..
        } => scan_expr_for_crypto_token(receiver)
            .or_else(|| scan_name_for_crypto_token(method))
            .or_else(|| args.iter().find_map(scan_expr_for_crypto_token)),
        Expr::Field { target, name, .. } => {
            scan_expr_for_crypto_token(target).or_else(|| scan_name_for_crypto_token(name))
        }
        Expr::Index { target, index, .. } => {
            scan_expr_for_crypto_token(target).or_else(|| scan_expr_for_crypto_token(index))
        }
        Expr::ArrayLit(elems, _) => elems.iter().find_map(scan_expr_for_crypto_token),
        Expr::ArrayRepeat { value, .. } => scan_expr_for_crypto_token(value),
        Expr::StructLit { name, fields, .. } => scan_name_for_crypto_token(name).or_else(|| {
            fields.iter().find_map(|(k, v)| {
                scan_name_for_crypto_token(k).or_else(|| scan_expr_for_crypto_token(v))
            })
        }),
        Expr::Bin { lhs, rhs, .. } => {
            scan_expr_for_crypto_token(lhs).or_else(|| scan_expr_for_crypto_token(rhs))
        }
        Expr::Unary { expr, .. } | Expr::Borrow { target: expr, .. } | Expr::Try(expr, _) => {
            scan_expr_for_crypto_token(expr)
        }
        Expr::If {
            cond,
            then_body,
            else_body,
            ..
        } => scan_expr_for_crypto_token(cond)
            .or_else(|| scan_stmts_for_crypto_token(then_body))
            .or_else(|| scan_stmts_for_crypto_token(else_body)),
        Expr::Loop { body, .. } => scan_stmts_for_crypto_token(body),
        Expr::Match {
            scrutinee, arms, ..
        } => scan_expr_for_crypto_token(scrutinee).or_else(|| {
            arms.iter().find_map(|a| {
                scan_name_for_crypto_token(&a.pat).or_else(|| scan_expr_for_crypto_token(&a.expr))
            })
        }),
    }
}

pub(crate) fn scan_stmts_for_crypto_token(stmts: &[Stmt]) -> Option<&'static str> {
    for st in stmts {
        let hit = match st {
            Stmt::Let { name, value, .. } => {
                scan_name_for_crypto_token(name).or_else(|| scan_expr_for_crypto_token(value))
            }
            Stmt::Assign { name, value, .. } => {
                scan_name_for_crypto_token(name).or_else(|| scan_expr_for_crypto_token(value))
            }
            Stmt::IndexAssign {
                name, index, value, ..
            } => scan_name_for_crypto_token(name)
                .or_else(|| scan_expr_for_crypto_token(index))
                .or_else(|| scan_expr_for_crypto_token(value)),
            Stmt::While { cond, body, .. } => {
                scan_expr_for_crypto_token(cond).or_else(|| scan_stmts_for_crypto_token(body))
            }
            Stmt::ForRange {
                var,
                start,
                end,
                body,
                ..
            } => scan_name_for_crypto_token(var)
                .or_else(|| scan_expr_for_crypto_token(start))
                .or_else(|| scan_expr_for_crypto_token(end))
                .or_else(|| scan_stmts_for_crypto_token(body)),
            Stmt::Return { value, .. } => value.as_ref().and_then(scan_expr_for_crypto_token),
            Stmt::Break(_) | Stmt::Continue(_) => None,
            Stmt::Expr(e) => scan_expr_for_crypto_token(e),
        };
        if hit.is_some() {
            return hit;
        }
    }
    None
}

pub(crate) fn scan_fn_for_crypto_token(f: &FnIr) -> Option<&'static str> {
    scan_name_for_crypto_token(&f.name)
        .or_else(|| {
            f.params
                .iter()
                .find_map(|(n, _, _)| scan_name_for_crypto_token(n))
        })
        .or_else(|| scan_stmts_for_crypto_token(&f.body))
        .or_else(|| {
            f.contracts.iter().find_map(|c| {
                scan_expr_for_crypto_token(&c.expr)
                    .or_else(|| c.fallback.as_ref().and_then(scan_expr_for_crypto_token))
            })
        })
}

pub(crate) fn is_signed_int_ty(ty: &IrTy) -> bool {
    matches!(ty, IrTy::I8 | IrTy::I16 | IrTy::I32 | IrTy::I64)
}

pub(crate) fn is_int_ty(ty: &IrTy) -> bool {
    matches!(
        ty,
        IrTy::U8 | IrTy::U16 | IrTy::U32 | IrTy::U64 | IrTy::I8 | IrTy::I16 | IrTy::I32 | IrTy::I64
    )
}

pub(crate) fn is_float_ty(ty: &IrTy) -> bool {
    matches!(ty, IrTy::F32 | IrTy::F64)
}

pub(crate) fn shift_bit_width(ty: &IrTy) -> u8 {
    match ty {
        IrTy::U8 | IrTy::I8 => 8,
        IrTy::U16 | IrTy::I16 => 16,
        IrTy::U32 | IrTy::I32 => 32,
        _ => 64,
    }
}

/// Type of an `if` or `match` value from two arm types.
/// A float arm makes the value a float, and a signed integer arm makes an integer value `I64`.
pub(crate) fn unify_expr_tys(a: IrTy, b: IrTy) -> IrTy {
    if matches!(a, IrTy::Unit) {
        return b;
    }
    if matches!(b, IrTy::Unit) {
        return a;
    }
    if matches!(a, IrTy::F64) || matches!(b, IrTy::F64) {
        return IrTy::F64;
    }
    if matches!(a, IrTy::F32) || matches!(b, IrTy::F32) {
        return IrTy::F32;
    }
    if (is_signed_int_ty(&a) || is_signed_int_ty(&b)) && is_int_ty(&a) && is_int_ty(&b) {
        return IrTy::I64;
    }
    a
}

/// The result type of an `if` or `match` from its arm values `(type, literal)`.
/// Typed integer arms compute in their lossless join type, as arithmetic
/// operands do. Literal-only arms take that type. When all arms are literal-only,
/// the type is `U64`, or `I64` when one arm is signed.
pub(crate) fn arms_result_ty(arms: impl IntoIterator<Item = (IrTy, bool)>) -> IrTy {
    let (mut typed, mut literal) = (IrTy::Unit, IrTy::Unit);
    for (ty, is_literal) in arms {
        if is_literal && is_int_ty(&ty) {
            literal = unify_expr_tys(literal, ty);
        } else if is_int_ty(&typed) && is_int_ty(&ty) {
            typed = int_join_ty(&typed, &ty);
        } else {
            typed = unify_expr_tys(typed, ty);
        }
    }
    match typed {
        IrTy::Unit => literal,
        t if is_int_ty(&t) => t,
        t => unify_expr_tys(t, literal),
    }
}

pub(crate) const MAX_SOURCE_MAP_YAML_BYTES: usize = 16 * 1024 * 1024;
pub(crate) const MAX_SOURCE_MAP_ENTRIES: usize = 65_536;

pub(crate) const fn is_bidi_or_invisible(ch: char) -> bool {
    matches!(
        ch,
        '\u{00AD}'
            | '\u{034F}'
            | '\u{0600}'..='\u{0605}'
            | '\u{061C}'
            | '\u{06DD}'
            | '\u{070F}'
            | '\u{0890}'..='\u{0891}'
            | '\u{08E2}'
            | '\u{115F}'..='\u{1160}'
            | '\u{17B4}'..='\u{17B5}'
            | '\u{180B}'..='\u{180E}'
            | '\u{200B}'..='\u{200F}'
            | '\u{2028}'..='\u{202E}'
            | '\u{2060}'..='\u{206F}'
            | '\u{3164}'
            | '\u{FE00}'..='\u{FE0F}'
            | '\u{FEFF}'
            | '\u{FFA0}'
            | '\u{FFF9}'..='\u{FFFB}'
            | '\u{1BCA0}'..='\u{1BCA3}'
            | '\u{1D173}'..='\u{1D17A}'
            | '\u{E0000}'..='\u{E007F}'
            | '\u{E0100}'..='\u{E01EF}'
    )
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

fn skip_string_control_sequence(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) {
    while let Some(c) = chars.next() {
        if c == '\x07' || c == '\u{009C}' {
            break;
        }
        if c == '\x1b' && chars.peek().copied() == Some('\\') {
            let _ = chars.next();
            break;
        }
    }
}

pub(crate) fn strip_terminal_escapes_inner(raw: &str, preserve_prefix_chars: bool) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\x1b' {
            match chars.peek().copied() {
                Some('[') => {
                    let _ = chars.next();
                    skip_csi_sequence_inner(&mut chars, preserve_prefix_chars);
                }
                Some(']' | 'P' | 'X' | '^' | '_') => {
                    let _ = chars.next();
                    skip_string_control_sequence(&mut chars);
                }
                Some('(' | ')' | '*' | '+' | '#' | '%') => {
                    while let Some(&c) = chars.peek() {
                        if ('!'..='/').contains(&c) {
                            let _ = chars.next();
                        } else {
                            break;
                        }
                    }
                    if !preserve_prefix_chars
                        && let Some(&c) = chars.peek()
                        && ('0'..='~').contains(&c)
                    {
                        let _ = chars.next();
                    }
                }
                Some('0'..='~') if !preserve_prefix_chars => {
                    let _ = chars.next();
                }
                _ => {}
            }
            continue;
        }
        if ch == '\u{009B}' {
            skip_csi_sequence_inner(&mut chars, preserve_prefix_chars);
            continue;
        }
        if matches!(
            ch,
            '\u{0090}' | '\u{0098}' | '\u{009D}' | '\u{009E}' | '\u{009F}'
        ) {
            skip_string_control_sequence(&mut chars);
            continue;
        }
        if ch == '\r' || (ch.is_control() && ch != '\n' && ch != '\t') || is_bidi_or_invisible(ch) {
            continue;
        }
        out.push(ch);
    }
    out
}

/// Strips 7-bit ANSI and 8-bit C1 terminal escape sequences, `\r`, non-whitespace controls,
/// and BiDi/invisible formatting characters while preserving `\n` and `\t`.
pub(crate) fn strip_terminal_escapes(raw: &str) -> String {
    strip_terminal_escapes_inner(raw, false)
}

pub(crate) fn strip_non_escape_invisibles(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        if is_bidi_or_invisible(ch) {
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

fn skip_optional_osc_param_header(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) {
    let mut probe = chars.clone();
    let mut count = 0usize;
    while let Some(&c) = probe.peek() {
        if c.is_ascii_digit() {
            let _ = probe.next();
            count += 1;
        } else if c == ';' {
            for _ in 0..=count {
                let _ = chars.next();
            }
            return;
        } else {
            return;
        }
    }
}

pub(crate) fn strip_escapes_preserve_body_inner(raw: &str, preserve_prefix_chars: bool) -> String {
    let mut cleaned = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '\x1b' => match chars.peek().copied() {
                Some('[') => {
                    let _ = chars.next();
                    skip_csi_sequence_inner(&mut chars, preserve_prefix_chars);
                }
                Some(']') => {
                    let _ = chars.next();
                    skip_optional_osc_param_header(&mut chars);
                }
                Some('P' | 'X' | '^' | '_' | '\\') => {
                    let _ = chars.next();
                }
                Some('(' | ')' | '*' | '+' | '#' | '%') => {
                    while let Some(&c) = chars.peek() {
                        if ('!'..='/').contains(&c) {
                            let _ = chars.next();
                        } else {
                            break;
                        }
                    }
                    if !preserve_prefix_chars
                        && let Some(&c) = chars.peek()
                        && ('0'..='~').contains(&c)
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
                skip_optional_osc_param_header(&mut chars);
            }
            '\u{0090}' | '\u{0098}' | '\u{009C}' | '\u{009E}' | '\u{009F}' => {}
            '\r' => {}
            _ if (ch.is_control() && !matches!(ch, '\n' | '\t')) || is_bidi_or_invisible(ch) => {}
            _ => cleaned.push(ch),
        }
    }
    cleaned
}

pub(crate) fn strip_escapes_preserve_body(raw: &str) -> String {
    strip_escapes_preserve_body_inner(raw, false)
}

pub(crate) fn strip_controls_and_invisibles(raw: &str) -> String {
    let mut cleaned = String::with_capacity(raw.len());
    for ch in raw.chars() {
        if ch == '\r' || (ch.is_control() && !matches!(ch, '\n' | '\t')) || is_bidi_or_invisible(ch)
        {
            continue;
        }
        cleaned.push(ch);
    }
    cleaned
}

pub(crate) fn sanitize_trap_field(raw: &str) -> String {
    strip_terminal_escapes(raw)
        .chars()
        .filter(|&ch| ch != '\n' && ch != '\t')
        .collect()
}

fn parse_yaml_hex4(bytes: &[u8], pos: &mut usize) -> Result<u16, String> {
    let end = pos
        .checked_add(4)
        .filter(|&e| e <= bytes.len())
        .ok_or_else(|| "Truncated \\u escape in YAML scalar.".to_owned())?;
    let slice = &bytes[*pos..end];
    let hex_str = std::str::from_utf8(slice)
        .map_err(|_| "Invalid UTF-8 in \\u escape in YAML scalar.".to_owned())?;
    let val = u16::from_str_radix(hex_str, 16)
        .map_err(|e| format!("Invalid \\u escape '\\u{hex_str}' in YAML scalar: {e}"))?;
    *pos = end;
    Ok(val)
}

pub(crate) fn unquote_yaml_scalar(raw: &str) -> Result<String, String> {
    let t = raw.trim();
    if !t.starts_with('"') {
        if t.bytes().any(|b| b < 0x20 || b == 0x7F) {
            return Err(format!("Unescaped control byte in YAML scalar '{t}'."));
        }
        return Ok(t.to_owned());
    }
    let bytes = t.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut pos = 1usize;
    let mut closed = false;
    while pos < bytes.len() {
        let b = bytes[pos];
        pos += 1;
        match b {
            b'"' => {
                closed = true;
                break;
            }
            b'\\' => {
                if pos >= bytes.len() {
                    return Err(format!("Truncated escape in YAML scalar '{t}'."));
                }
                let esc = bytes[pos];
                pos += 1;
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
                        let unit = parse_yaml_hex4(bytes, &mut pos)?;
                        let ch = if (0xD800..=0xDBFF).contains(&unit) {
                            if bytes.get(pos) != Some(&b'\\') || bytes.get(pos + 1) != Some(&b'u') {
                                return Err(
                                    "Expected low surrogate \\u escape in YAML scalar.".to_owned()
                                );
                            }
                            pos += 2;
                            let lo = parse_yaml_hex4(bytes, &mut pos)?;
                            if !(0xDC00..=0xDFFF).contains(&lo) {
                                return Err(format!(
                                    "Invalid low surrogate '\\u{lo:04x}' in YAML scalar."
                                ));
                            }
                            char::decode_utf16([unit, lo])
                                .next()
                                .ok_or_else(|| "Missing decoded UTF-16 scalar.".to_owned())?
                                .map_err(|_| "Invalid UTF-16 surrogate pair.".to_owned())?
                        } else if (0xDC00..=0xDFFF).contains(&unit) {
                            return Err(format!(
                                "Unexpected lone low surrogate '\\u{unit:04x}' in YAML scalar."
                            ));
                        } else {
                            char::from_u32(u32::from(unit)).ok_or_else(|| {
                                format!("Invalid Unicode scalar '\\u{unit:04x}' in YAML scalar.")
                            })?
                        };
                        let mut buf = [0u8; 4];
                        out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
                    }
                    _ => {
                        return Err(format!(
                            "Unknown escape '\\{}' in YAML scalar.",
                            esc as char
                        ));
                    }
                }
            }
            0x00..=0x1F => {
                return Err(format!(
                    "Unescaped control byte in YAML scalar '{}'.",
                    sanitize_backend_err_token(t)
                ));
            }
            _ => out.push(b),
        }
    }
    if !closed {
        return Err(format!(
            "Unterminated quoted YAML scalar '{}'.",
            sanitize_backend_err_token(t)
        ));
    }
    let trailing = t[pos..].trim_start();
    if !trailing.is_empty() && !trailing.starts_with('#') {
        return Err(format!(
            "Unexpected trailing content in YAML scalar '{}'.",
            sanitize_backend_err_token(t)
        ));
    }
    String::from_utf8(out).map_err(|e| format!("Invalid UTF-8 in YAML scalar: {e}"))
}

fn sanitize_backend_err_token(raw: &str) -> String {
    const MAX_SCAN_BYTES: usize = 4_096;
    const MAX_ERR_TOKEN_BYTES: usize = 128;
    let mut scan_end = raw.len().min(MAX_SCAN_BYTES);
    while scan_end > 0 && !raw.is_char_boundary(scan_end) {
        scan_end -= 1;
    }
    let scrubbed = crate::inspect::scrub_and_strip_terminal_escapes(&raw[..scan_end]);
    let cleaned: String = scrubbed
        .chars()
        .map(|c| {
            if c.is_control() || is_bidi_or_invisible(c) {
                ' '
            } else {
                c
            }
        })
        .collect();
    let mut end = cleaned.len().min(MAX_ERR_TOKEN_BYTES);
    while end > 0 && !cleaned.is_char_boundary(end) {
        end -= 1;
    }
    cleaned[..end].to_owned()
}

pub(crate) fn validate_artifact_stem(kind: &str, crate_name: &str) -> Result<(), String> {
    if crate_name.is_empty()
        || crate_name.len() > 128
        || crate_name == "."
        || crate_name == ".."
        || crate_name.starts_with('-')
        || crate_name.ends_with('.')
        || crate_name.ends_with(' ')
        || crate::depot::is_windows_reserved_stem(crate_name)
        || crate_name.chars().any(|c| {
            c == '/'
                || c == '\\'
                || c == ':'
                || c == '\0'
                || c.is_control()
                || is_bidi_or_invisible(c)
        })
    {
        return Err(format!(
            "Invalid {kind} artifact crate_name '{}': must be a safe single filename stem",
            sanitize_backend_err_token(crate_name)
        ));
    }
    Ok(())
}

pub(crate) fn is_system_root_symlink(path: &Path) -> bool {
    #[cfg(target_os = "macos")]
    {
        let expected = match path.as_os_str().to_str() {
            Some("/tmp") => "private/tmp",
            Some("/var") => "private/var",
            Some("/etc") => "private/etc",
            _ => return false,
        };
        matches!(
            fs::read_link(path).ok().and_then(|t| t.to_str().map(str::to_owned)),
            Some(target) if target == expected || target == format!("/{expected}")
        )
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = path;
        false
    }
}

pub(crate) fn is_symlink_or_reparse(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt as _;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
        meta.file_type().is_symlink()
            || (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0
    }
    #[cfg(not(windows))]
    {
        meta.file_type().is_symlink()
    }
}

fn is_real_dir(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| !is_symlink_or_reparse(&m) && m.file_type().is_dir())
}

pub(crate) fn reject_symlink_dir(dir: &Path) -> Result<(), String> {
    for ancestor in dir.ancestors() {
        if ancestor.as_os_str().is_empty() || is_system_root_symlink(ancestor) {
            continue;
        }
        match fs::symlink_metadata(ancestor) {
            Ok(meta) => {
                if is_symlink_or_reparse(&meta) || !meta.file_type().is_dir() {
                    return Err(format!(
                        "Output directory '{}' must be a regular non-symlink directory",
                        ancestor.display()
                    ));
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(format!("Failed inspecting '{}': {e}", ancestor.display())),
        }
    }
    Ok(())
}

pub(crate) fn ensure_safe_dir_nofollow(dir: &Path) -> Result<(), String> {
    if dir.as_os_str().is_empty() {
        return Ok(());
    }
    let mut to_create: Vec<PathBuf> = Vec::new();
    let mut cur = dir;
    loop {
        match fs::symlink_metadata(cur) {
            Ok(_) => {
                reject_symlink_dir(cur)?;
                let dir_ok = if is_system_root_symlink(cur) {
                    fs::metadata(cur)
                        .map_err(|e| format!("Failed inspecting '{}': {e}", cur.display()))?
                        .file_type()
                        .is_dir()
                } else {
                    is_real_dir(cur)
                };
                if !dir_ok {
                    return Err(format!(
                        "Output directory '{}' must be a regular non-symlink directory",
                        cur.display()
                    ));
                }
                break;
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                to_create.push(cur.to_path_buf());
                match cur.parent() {
                    Some(parent) if !parent.as_os_str().is_empty() && parent != cur => {
                        cur = parent;
                    }
                    _ => break,
                }
            }
            Err(err) => {
                return Err(format!("Failed inspecting '{}': {err}", cur.display()));
            }
        }
    }
    for sub in to_create.into_iter().rev() {
        match fs::create_dir(&sub) {
            Ok(()) => {}
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(err) => {
                return Err(format!(
                    "Failed creating out_dir '{}': {err}",
                    sub.display()
                ));
            }
        }
        reject_symlink_dir(&sub)?;
        if !is_real_dir(&sub) {
            return Err(format!(
                "Output directory '{}' must be a regular non-symlink directory",
                sub.display()
            ));
        }
    }
    reject_symlink_dir(dir)?;
    let final_ok = if is_system_root_symlink(dir) {
        fs::metadata(dir)
            .map_err(|e| format!("Failed inspecting '{}': {e}", dir.display()))?
            .file_type()
            .is_dir()
    } else {
        is_real_dir(dir)
    };
    if !final_ok {
        return Err(format!(
            "Output directory '{}' must be a regular non-symlink directory",
            dir.display()
        ));
    }
    Ok(())
}

pub(crate) fn reject_symlink_or_nonfile(path: &Path) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            if is_symlink_or_reparse(&meta) || !meta.file_type().is_file() {
                return Err(format!(
                    "Artifact path '{}' must be a regular non-symlink file",
                    path.display()
                ));
            }
            Ok(())
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("Failed inspecting '{}': {e}", path.display())),
    }
}

fn verify_regular_parent_dir(parent: &Path) -> Result<(), String> {
    reject_symlink_dir(parent)?;
    let parent_ok = if is_system_root_symlink(parent) {
        fs::metadata(parent).is_ok_and(|m| m.file_type().is_dir())
    } else {
        is_real_dir(parent)
    };
    if !parent_ok {
        return Err(format!(
            "Output directory '{}' must be a regular non-symlink directory",
            parent.display()
        ));
    }
    Ok(())
}

pub(crate) fn write_regular_atomic(
    path: &Path,
    bytes: &[u8],
    fallback_stem: &str,
) -> Result<(), String> {
    static TMP_SEQ: AtomicU64 = AtomicU64::new(0);
    reject_symlink_or_nonfile(path)?;
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    verify_regular_parent_dir(parent)?;
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(fallback_stem);
    let pid = std::process::id();
    let mut opened = None;
    for _ in 0..64u32 {
        let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp = parent.join(format!(".{name}.{pid}.{seq}.tmp"));
        let mut opts = OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600)
                .custom_flags(crate::unix_open_custom_flags());
        }
        match opts.open(&tmp) {
            Ok(file) => {
                opened = Some((tmp, file));
                break;
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => {
                return Err(format!(
                    "Failed creating temp file '{}': {e}",
                    tmp.display()
                ));
            }
        }
    }
    let Some((tmp, mut file)) = opened else {
        return Err(format!(
            "Failed allocating unique temp file for '{}'",
            path.display()
        ));
    };
    let fmeta = file.metadata().map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("Failed stating temp file '{}': {e}", tmp.display())
    })?;
    if !fmeta.file_type().is_file() {
        drop(file);
        let _ = fs::remove_file(&tmp);
        return Err(format!(
            "Temp file '{}' is not a regular file",
            tmp.display()
        ));
    }
    if let Err(e) = file.write_all(bytes).and_then(|()| file.sync_all()) {
        drop(file);
        let _ = fs::remove_file(&tmp);
        return Err(format!("Failed writing '{}': {e}", path.display()));
    }
    drop(file);
    if let Err(e) = verify_regular_parent_dir(parent) {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    if let Err(e) = reject_symlink_or_nonfile(path) {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    fs::rename(&tmp, path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("Failed replacing '{}': {e}", path.display())
    })
}

/// Inclusive bounds of an integer type as `i128`, or `None` for a non-integer type.
pub(crate) fn int_ty_bounds(ty: &IrTy) -> Option<(i128, i128)> {
    Some(match ty {
        IrTy::U8 => (0, u8::MAX.into()),
        IrTy::U16 => (0, u16::MAX.into()),
        IrTy::U32 => (0, u32::MAX.into()),
        IrTy::U64 => (0, u64::MAX.into()),
        IrTy::I8 => (i8::MIN.into(), i8::MAX.into()),
        IrTy::I16 => (i16::MIN.into(), i16::MAX.into()),
        IrTy::I32 => (i32::MIN.into(), i32::MAX.into()),
        IrTy::I64 => (i64::MIN.into(), i64::MAX.into()),
        _ => return None,
    })
}

/// Returns `true` when every value of the integer type `from` fits in the integer type `to`.
pub(crate) fn int_lossless(from: &IrTy, to: &IrTy) -> bool {
    match (int_ty_bounds(from), int_ty_bounds(to)) {
        (Some((flo, fhi)), Some((tlo, thi))) => flo >= tlo && fhi <= thi,
        _ => false,
    }
}

/// Returns `true` when an integer value of `from` converts to the float type `to` exactly.
/// `F32` holds every integer of at most 24 bits; `F64` holds every integer of at most 53 bits.
pub(crate) fn int_range_fits_float(lo: i128, hi: i128, to: &IrTy) -> bool {
    let limit: i128 = match to {
        IrTy::F32 => 1 << 24,
        IrTy::F64 => 1 << 53,
        _ => return false,
    };
    lo >= -limit && hi <= limit
}

/// Returns `true` when `e` holds only integer literals and integer operators,
/// also through an `if` or `match` whose values are all literal-only.
/// Such a value has no declared type, so it takes the type of the other operand.
pub(crate) fn is_int_literal_expr(e: &Expr) -> bool {
    literal_expr_with(e, &|_| false)
}

/// `is_int_literal_expr` in `scopes`: the variable of a `for` loop with literal
/// bounds is also a literal (`bind_for_var`).
pub(crate) fn scoped_literal_expr<V>(e: &Expr, scopes: &[BTreeMap<String, V>]) -> bool {
    literal_expr_with(e, &|name| {
        scopes
            .iter()
            .rev()
            .find(|s| s.contains_key(name))
            .is_some_and(|s| s.contains_key(&literal_var_key(name)))
    })
}

/// The scope key that marks `name` as a literal. No source name holds `#`.
fn literal_var_key(name: &str) -> String {
    format!("{name}#literal")
}

/// Adds the variable of a `for` loop to its scope, and marks a literal one.
pub(crate) fn bind_for_var<V: Clone>(
    scope: &mut BTreeMap<String, V>,
    var: &str,
    value: V,
    literal: bool,
) {
    if literal {
        scope.insert(literal_var_key(var), value.clone());
    }
    scope.insert(var.to_owned(), value);
}

/// The type of the variable of `for _ in start..end`, and whether the variable
/// is a literal (`specs/sn.md`, Integer Semantics). Each bound is its type and
/// whether it is a literal. A literal bound takes the type of the other bound.
/// A variable that the body changes is never a literal.
pub(crate) fn for_var_ty(start: (IrTy, bool), end: (IrTy, bool), changed: bool) -> (IrTy, bool) {
    let value_ty = |t: IrTy| match t {
        IrTy::Ref { inner, .. } => *inner,
        t => t,
    };
    let ((s, s_lit), (e, e_lit)) = ((value_ty(start.0), start.1), (value_ty(end.0), end.1));
    match (s_lit, e_lit) {
        (true, false) if is_int_ty(&e) => (e, false),
        (false, true) if is_int_ty(&s) => (s, false),
        (false, false) if is_int_ty(&s) && is_int_ty(&e) => (int_join_ty(&s, &e), false),
        _ => {
            let signed = is_signed_int_ty(&s) || is_signed_int_ty(&e);
            let ty = if signed { IrTy::I64 } else { IrTy::U64 };
            (ty, s_lit && e_lit && !changed)
        }
    }
}

pub(crate) fn literal_expr_with(e: &Expr, literal_name: &dyn Fn(&str) -> bool) -> bool {
    use crate::frontend::{BinOp, UnOp};
    let lit = |x: &Expr| literal_expr_with(x, literal_name);
    let tail = |b: &[Stmt]| matches!(b.last(), Some(Stmt::Expr(t)) if lit(t));
    match e {
        Expr::Int(..) => true,
        Expr::Ident(name, _) => literal_name(name),
        Expr::Unary {
            op: UnOp::Neg | UnOp::BitNot,
            expr,
            ..
        } => lit(expr),
        Expr::Bin { op, lhs, rhs, .. } => {
            matches!(
                op,
                BinOp::Add
                    | BinOp::Sub
                    | BinOp::Mul
                    | BinOp::Div
                    | BinOp::Rem
                    | BinOp::BitAnd
                    | BinOp::BitOr
                    | BinOp::BitXor
                    | BinOp::Shl
                    | BinOp::Shr
            ) && lit(lhs)
                && lit(rhs)
        }
        Expr::If {
            then_body,
            else_body,
            ..
        } => tail(then_body) && tail(else_body),
        Expr::Match { arms, .. } => !arms.is_empty() && arms.iter().all(|a| lit(&a.expr)),
        _ => false,
    }
}

/// The smallest integer type that holds every value of `a` and of `b`.
/// `U64` with a signed type has no such type; the result is `I64` and the
/// `U64` operand fails the lossless conversion check.
pub(crate) fn int_join_ty(a: &IrTy, b: &IrTy) -> IrTy {
    if int_lossless(a, b) {
        return b.clone();
    }
    if int_lossless(b, a) {
        return a.clone();
    }
    // Mixed signedness: pick the first signed type that holds both.
    for cand in [IrTy::I16, IrTy::I32, IrTy::I64] {
        if int_lossless(a, &cand) && int_lossless(b, &cand) {
            return cand;
        }
    }
    IrTy::I64
}

/// The integer type in which `lhs op rhs` computes for `+`, `-`, `*`, `/`, and `%`.
/// A literal-only operand takes the type of the other operand. Two typed operands
/// compute in their lossless join type. Two literal-only operands compute in `U64`,
/// or in `I64` when one operand is signed.
pub(crate) fn arith_int_ty(lhs: &IrTy, lhs_lit: bool, rhs: &IrTy, rhs_lit: bool) -> IrTy {
    let (li, ri) = (is_int_ty(lhs), is_int_ty(rhs));
    match (li, ri) {
        (true, true) => match (lhs_lit, rhs_lit) {
            (true, true) => {
                if is_signed_int_ty(lhs) || is_signed_int_ty(rhs) {
                    IrTy::I64
                } else {
                    IrTy::U64
                }
            }
            (true, false) => rhs.clone(),
            (false, true) => lhs.clone(),
            (false, false) => int_join_ty(lhs, rhs),
        },
        (true, false) if lhs_lit => rhs.clone(),
        (false, true) if rhs_lit => lhs.clone(),
        (true, false) => lhs.clone(),
        (false, true) => rhs.clone(),
        (false, false) => lhs.clone(),
    }
}

/// The type of `lhs op rhs` for `&`, `|`, or `^` on two typed integer operands.
/// An unsigned `&` only clears bits, so the left type holds its result.
pub(crate) fn bit_join_ty(op: crate::frontend::BinOp, lhs: &IrTy, rhs: &IrTy) -> IrTy {
    if op == crate::frontend::BinOp::BitAnd && !is_signed_int_ty(lhs) && !is_signed_int_ty(rhs) {
        lhs.clone()
    } else {
        int_join_ty(lhs, rhs)
    }
}

/// The integer type in which `&`, `|`, `^`, `<<`, or `>>` computes. `check` and
/// both backends use it, so the result has the same width everywhere.
/// Returns `None` for other operators and for non-integer operands. `check`
/// rejects a literal operand that this type does not hold. A literal operand is an
/// integer literal or a literal `for` variable (`scoped_literal_expr`).
pub fn bit_op_ty_lit(
    op: crate::frontend::BinOp,
    lhs_ty: &IrTy,
    lit_l: bool,
    rhs_ty: &IrTy,
    lit_r: bool,
) -> Option<IrTy> {
    use crate::frontend::BinOp;
    match op {
        BinOp::Shl | BinOp::Shr => return is_int_ty(lhs_ty).then(|| lhs_ty.clone()),
        BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor => {}
        _ => return None,
    }
    if !is_int_ty(lhs_ty) || !is_int_ty(rhs_ty) {
        return None;
    }
    if !lit_l && !lit_r {
        return Some(bit_join_ty(op, lhs_ty, rhs_ty));
    }
    Some(arith_int_ty(lhs_ty, lit_l, rhs_ty, lit_r))
}

/// The signed value of a literal-only integer expression, or `None` when a
/// step does not fit `i64`.
pub(crate) fn literal_value(e: &Expr) -> Option<i64> {
    use crate::frontend::{BinOp, UnOp};
    match e {
        Expr::Int(n, _) => i64::try_from(*n).ok(),
        Expr::Unary { op, expr, .. } => {
            let v = literal_value(expr)?;
            match op {
                UnOp::Neg => v.checked_neg(),
                UnOp::BitNot => Some(!v),
                UnOp::Not => None,
            }
        }
        Expr::Bin { op, lhs, rhs, .. } => {
            let (a, b) = (literal_value(lhs)?, literal_value(rhs)?);
            match op {
                BinOp::Add => a.checked_add(b),
                BinOp::Sub => a.checked_sub(b),
                BinOp::Mul => a.checked_mul(b),
                BinOp::Div => a.checked_div(b),
                BinOp::Rem => a.checked_rem(b),
                BinOp::BitAnd => Some(a & b),
                BinOp::BitOr => Some(a | b),
                BinOp::BitXor => Some(a ^ b),
                BinOp::Shl => a.checked_shl(u32::try_from(b).ok()?),
                BinOp::Shr => a.checked_shr(u32::try_from(b).ok()?),
                _ => None,
            }
        }
        _ => None,
    }
}

/// Integer builtins for explicit modular arithmetic and explicit conversion.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum IntBuiltin {
    /// `wrap_add`, `wrap_sub`, `wrap_mul`: modular arithmetic at the operand type.
    Wrap(crate::frontend::BinOp),
    /// `as_<int>_wrap(x)`: modular conversion to the integer type.
    AsWrap(IrTy),
    /// `try_<int>(x) -> Option<T>`: checked conversion to the integer type.
    Try(IrTy),
    /// `as_f32(x)`, `as_f64(x)`: explicit rounding integer-to-float conversion.
    AsFloat(IrTy),
}

impl IntBuiltin {
    /// Number of arguments of the builtin.
    pub(crate) const fn arity(&self) -> usize {
        match self {
            Self::Wrap(_) => 2,
            Self::AsWrap(_) | Self::Try(_) | Self::AsFloat(_) => 1,
        }
    }
}

fn int_ty_from_suffix(s: &str) -> Option<IrTy> {
    Some(match s {
        "u8" => IrTy::U8,
        "u16" => IrTy::U16,
        "u32" => IrTy::U32,
        "u64" => IrTy::U64,
        "i8" => IrTy::I8,
        "i16" => IrTy::I16,
        "i32" => IrTy::I32,
        "i64" => IrTy::I64,
        _ => return None,
    })
}

/// Every integer builtin name, for name resolution and the guide.
pub(crate) const INT_BUILTIN_NAMES: &[&str] = &[
    "wrap_add",
    "wrap_sub",
    "wrap_mul",
    "as_u8_wrap",
    "as_u16_wrap",
    "as_u32_wrap",
    "as_u64_wrap",
    "as_i8_wrap",
    "as_i16_wrap",
    "as_i32_wrap",
    "as_i64_wrap",
    "try_u8",
    "try_u16",
    "try_u32",
    "try_u64",
    "try_i8",
    "try_i16",
    "try_i32",
    "try_i64",
    "as_f32",
    "as_f64",
];

/// Decodes an integer builtin callee name.
pub(crate) fn int_builtin(callee: &str) -> Option<IntBuiltin> {
    use crate::frontend::BinOp;
    match callee {
        "wrap_add" => return Some(IntBuiltin::Wrap(BinOp::Add)),
        "wrap_sub" => return Some(IntBuiltin::Wrap(BinOp::Sub)),
        "wrap_mul" => return Some(IntBuiltin::Wrap(BinOp::Mul)),
        "as_f32" => return Some(IntBuiltin::AsFloat(IrTy::F32)),
        "as_f64" => return Some(IntBuiltin::AsFloat(IrTy::F64)),
        _ => {}
    }
    if let Some(rest) = callee.strip_prefix("as_")
        && let Some(sfx) = rest.strip_suffix("_wrap")
    {
        return int_ty_from_suffix(sfx).map(IntBuiltin::AsWrap);
    }
    callee
        .strip_prefix("try_")
        .and_then(int_ty_from_suffix)
        .map(IntBuiltin::Try)
}

/// The result type of an integer builtin call with argument types `args`.
pub(crate) fn int_builtin_ret_ty(b: &IntBuiltin, args: &[IrTy]) -> IrTy {
    match b {
        IntBuiltin::Wrap(_) => {
            let l = args.first().cloned().unwrap_or(IrTy::U64);
            let r = args.get(1).cloned().unwrap_or(IrTy::U64);
            arith_int_ty(&l, false, &r, false)
        }
        IntBuiltin::AsWrap(t) | IntBuiltin::AsFloat(t) => t.clone(),
        IntBuiltin::Try(t) => IrTy::Option(Box::new(t.clone())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frontend::Span;
    use crate::ir::{ContractIr, ContractKind};
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn unique_temp_dir(tag: &str) -> PathBuf {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let seq = SEQ.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!(
            "srx-sn-backend-common-{tag}-{}-{nanos}-{seq}",
            std::process::id()
        ))
    }

    #[test]
    fn validate_artifact_stem_checks_bounds_and_kind_label() {
        assert!(validate_artifact_stem("C11", "sn_sys").is_ok());
        assert!(validate_artifact_stem("wasm", "a".repeat(128).as_str()).is_ok());
        let too_long = "a".repeat(129);
        for bad in [
            "",
            ".",
            "..",
            "../escape",
            "-flag",
            "trail.",
            "trail ",
            "CON",
            "NUL",
            "COM0",
            "LPT0",
            "CONIN$",
            "a/b",
            "a\\b",
            "a:b",
            "bad\0name",
            "bad\nname",
            "bad\u{202E}name",
            "bad\u{E0001}name",
            too_long.as_str(),
        ] {
            let safe = sanitize_backend_err_token(bad);
            let err_c11 = match validate_artifact_stem("C11", bad) {
                Err(e) => e,
                Ok(()) => panic!("expected C11 stem rejection for {bad:?}"),
            };
            assert_eq!(
                err_c11,
                format!(
                    "Invalid C11 artifact crate_name '{safe}': must be a safe single filename stem"
                )
            );
            let err_wasm = match validate_artifact_stem("wasm", bad) {
                Err(e) => e,
                Ok(()) => panic!("expected wasm stem rejection for {bad:?}"),
            };
            assert_eq!(
                err_wasm,
                format!(
                    "Invalid wasm artifact crate_name '{safe}': must be a safe single filename stem"
                )
            );
        }
        let secret_err = validate_artifact_stem("C11", "\x1b[31mSRX-SECRET:stem_canary99")
            .err()
            .unwrap_or_default();
        assert!(secret_err.contains("[REDACTED:K-INV-12]"));
        assert!(!secret_err.contains("stem_canary99"));
        assert!(!secret_err.contains('\x1b'));
    }

    #[test]
    fn write_regular_atomic_creates_and_replaces_regular_files() -> Result<(), String> {
        let dir = unique_temp_dir("atomic");
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let path = dir.join("out.bin");
        write_regular_atomic(&path, b"first", "c11")?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let meta = fs::symlink_metadata(&path).map_err(|e| e.to_string())?;
            assert_eq!(meta.permissions().mode() & 0o777, 0o600);
        }
        assert_eq!(fs::read(&path).map_err(|e| e.to_string())?, b"first");
        write_regular_atomic(&path, b"second", "wasm")?;
        assert_eq!(fs::read(&path).map_err(|e| e.to_string())?, b"second");
        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn ensure_safe_dir_nofollow_creates_nested_and_rejects_symlinks() -> Result<(), String> {
        let dir = unique_temp_dir("ensure-dir");
        let nested = dir.join("a/b/c");
        ensure_safe_dir_nofollow(&nested)?;
        assert!(is_real_dir(&nested));
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let link_dir = dir.join("link_dir");
            symlink(&nested, &link_dir).map_err(|e| e.to_string())?;
            assert!(ensure_safe_dir_nofollow(&link_dir).is_err());
            assert!(ensure_safe_dir_nofollow(&link_dir.join("sub/leaf")).is_err());
        }
        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn write_regular_atomic_rejects_symlinks() -> Result<(), String> {
        use std::os::unix::fs::symlink;

        let dir = unique_temp_dir("symlink");
        let real_dir = dir.join("real");
        fs::create_dir_all(&real_dir).map_err(|e| e.to_string())?;

        let real_file = real_dir.join("target.bin");
        fs::write(&real_file, b"keep").map_err(|e| e.to_string())?;
        let link_file = real_dir.join("link.bin");
        symlink(&real_file, &link_file).map_err(|e| e.to_string())?;
        let err = match write_regular_atomic(&link_file, b"overwrite", "c11") {
            Err(e) => e,
            Ok(()) => panic!("expected symlink file rejection"),
        };
        assert!(err.contains("Artifact path"), "unexpected error: {err}");
        assert_eq!(fs::read(&real_file).map_err(|e| e.to_string())?, b"keep");

        let link_dir = dir.join("link_dir");
        symlink(&real_dir, &link_dir).map_err(|e| e.to_string())?;
        let err = match write_regular_atomic(&link_dir.join("new.bin"), b"data", "wasm") {
            Err(e) => e,
            Ok(()) => panic!("expected symlink dir rejection"),
        };
        assert!(err.contains("Output directory"), "unexpected error: {err}");
        let err = match write_regular_atomic(&link_dir.join("nested/new.bin"), b"data", "c11") {
            Err(e) => e,
            Ok(()) => panic!("expected symlink ancestor dir rejection"),
        };
        assert!(err.contains("Output directory"), "unexpected error: {err}");
        #[cfg(unix)]
        {
            assert!(!is_symlink_or_reparse(
                &fs::symlink_metadata(&dir).map_err(|e| e.to_string())?
            ));
            let reg = dir.join("reg.bin");
            fs::write(&reg, b"ok").map_err(|e| e.to_string())?;
            assert!(!is_symlink_or_reparse(
                &fs::symlink_metadata(&reg).map_err(|e| e.to_string())?
            ));
            assert!(is_symlink_or_reparse(
                &fs::symlink_metadata(&link_dir).map_err(|e| e.to_string())?
            ));
        }

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn crypto_scanner_checks_idents_struct_keys_and_contract_fallbacks() {
        let span = Span::single(1, 1);
        assert_eq!(
            scan_expr_for_crypto_token(&Expr::Ident("my_subtle_fn".to_owned(), span)),
            Some("subtle")
        );
        let struct_lit = Expr::StructLit {
            name: "Plain".to_owned(),
            type_args: Vec::new(),
            fields: vec![("HostOsSlab_ptr".to_owned(), Expr::Int(0, span))],
            span,
        };
        assert_eq!(scan_expr_for_crypto_token(&struct_lit), Some("HostOsSlab"));

        let mut module = match crate::check_source("test.sn", "fn ok(x: U64) -> U64 { x }") {
            Ok(m) => m,
            Err(errs) => panic!("check_source failed: {errs:?}"),
        };
        let f = &mut module.functions[0];
        assert_eq!(scan_fn_for_crypto_token(f), None);
        f.contracts.push(ContractIr {
            kind: ContractKind::Requires,
            expr: Expr::Bool(true, span),
            fallback: Some(Expr::Ident("zeroize_buf".to_owned(), span)),
            span,
        });
        assert_eq!(scan_fn_for_crypto_token(f), Some("zeroize"));
    }

    #[test]
    fn type_predicates_shift_widths_and_unification() {
        for ty in [IrTy::I8, IrTy::I16, IrTy::I32, IrTy::I64] {
            assert!(is_signed_int_ty(&ty));
            assert!(is_int_ty(&ty));
            assert!(!is_float_ty(&ty));
        }
        for ty in [IrTy::U8, IrTy::U16, IrTy::U32, IrTy::U64] {
            assert!(!is_signed_int_ty(&ty));
            assert!(is_int_ty(&ty));
            assert!(!is_float_ty(&ty));
        }
        for ty in [IrTy::F32, IrTy::F64] {
            assert!(!is_signed_int_ty(&ty));
            assert!(!is_int_ty(&ty));
            assert!(is_float_ty(&ty));
        }
        assert!(!is_int_ty(&IrTy::Bool));
        assert_eq!(shift_bit_width(&IrTy::U8), 8);
        assert_eq!(shift_bit_width(&IrTy::I8), 8);
        assert_eq!(shift_bit_width(&IrTy::U16), 16);
        assert_eq!(shift_bit_width(&IrTy::I16), 16);
        assert_eq!(shift_bit_width(&IrTy::U32), 32);
        assert_eq!(shift_bit_width(&IrTy::I32), 32);
        assert_eq!(shift_bit_width(&IrTy::U64), 64);
        assert_eq!(shift_bit_width(&IrTy::I64), 64);
        assert_eq!(shift_bit_width(&IrTy::Bool), 64);

        assert_eq!(unify_expr_tys(IrTy::Unit, IrTy::U32), IrTy::U32);
        assert_eq!(unify_expr_tys(IrTy::U32, IrTy::Unit), IrTy::U32);
        assert_eq!(unify_expr_tys(IrTy::F32, IrTy::F64), IrTy::F64);
        assert_eq!(unify_expr_tys(IrTy::U64, IrTy::F32), IrTy::F32);
        assert_eq!(unify_expr_tys(IrTy::U32, IrTy::I32), IrTy::I64);
        assert_eq!(unify_expr_tys(IrTy::I16, IrTy::U8), IrTy::I64);
        assert_eq!(unify_expr_tys(IrTy::U32, IrTy::U16), IrTy::U32);
    }

    #[test]
    fn sanitize_trap_field_strips_ansi_sequences_controls_and_bidi() {
        let raw = "a\x1b[31m\x1b[1;32mb\x1b]0;title\x07c\x1bPignored\x1b\\d\x1bXsos\x1b\\e\x1b^pm\x07f\x1b_apc\x1b\\g\x1b=h\n\r\t\u{00AD}\u{034F}\u{202E}\u{E0001}i";
        assert_eq!(sanitize_trap_field(raw), "abcdefghi");
    }

    #[test]
    fn strip_terminal_escapes_handles_malformed_csi_nf_bare_esc_and_cf_parity() {
        assert_eq!(strip_terminal_escapes("\x1b[31\n+added"), "\n+added");
        assert_eq!(strip_terminal_escapes("\x1b[31 sk_live"), " sk_live");
        assert_eq!(strip_terminal_escapes("\u{009B}31\n+added"), "\n+added");
        assert_eq!(strip_terminal_escapes("\x1b(B\x1b#8\x1b%Gclean"), "clean");
        assert_eq!(strip_terminal_escapes("\x1b\n+ok"), "\n+ok");
        assert_eq!(strip_terminal_escapes("\x1b ok"), " ok");
        assert_eq!(strip_terminal_escapes("\x1b\x1b[31mok"), "ok");
        assert_eq!(
            strip_terminal_escapes(
                "a\u{0600}b\u{06DD}c\u{070F}d\u{0890}e\u{08E2}f\u{180B}g\u{1BCA0}h\u{1D173}i"
            ),
            "abcdefghi"
        );
    }

    #[test]
    fn unquote_yaml_scalar_round_trips_escapes_and_rejects_invalid_inputs() -> Result<(), String> {
        assert_eq!(unquote_yaml_scalar("plain_val")?, "plain_val");
        assert_eq!(
            unquote_yaml_scalar(r#""a\"b\\c\nd\te\u0041\udb40\udc01""#)?,
            "a\"b\\c\nd\teA\u{E0001}"
        );
        assert_eq!(unquote_yaml_scalar(r#""ok" # inline comment"#)?, "ok");
        assert_eq!(unquote_yaml_scalar(r#""\/""#)?, "/");
        assert_eq!(unquote_yaml_scalar(r#""\b\f\r""#)?, "\u{0008}\u{000C}\r");

        for bad in [
            "\"unterminated",
            "\"bad\\q\"",
            "\"ctrl\nchar\"",
            "plain\x7fctrl",
            "plain\nctrl",
            "\"ok\" trailing",
            "\"\\uD800\"",
            "\"\\uDC00\"",
            "\"\\uD800\\u0041\"",
            "\"\\u12\"",
            "\"\\uZZZZ\"",
            "\"\\\"",
        ] {
            assert!(
                unquote_yaml_scalar(bad).is_err(),
                "expected rejection for {bad:?}"
            );
        }
        Ok(())
    }

    #[test]
    fn unquote_yaml_scalar_scrubs_and_bounds_errors() {
        for bad in [
            "\"\x1b[31mctrl\nSRX-SECRET:yaml_ctrl_canary99\"",
            "\"\x1b[31mSRX-SECRET:yaml_unterm_canary99",
            "\"ok\" \x1b[31mSRX-SECRET:yaml_trail_canary99",
        ] {
            let err = unquote_yaml_scalar(bad).err().unwrap_or_default();
            assert!(err.contains("[REDACTED:K-INV-12]"), "err={err:?}");
            assert!(!err.contains("canary99"), "err={err:?}");
            assert!(!err.contains('\x1b'), "err={err:?}");
            assert!(!err.contains('\n'), "err={err:?}");
        }
        let long_err = unquote_yaml_scalar(&format!("\"{}", "é".repeat(400)))
            .err()
            .unwrap_or_default();
        assert!(long_err.len() < 200, "unbounded err len {}", long_err.len());
    }

    #[test]
    fn system_root_symlink_verifies_target() {
        #[cfg(target_os = "macos")]
        {
            assert!(is_system_root_symlink(Path::new("/tmp")));
            assert!(!is_system_root_symlink(Path::new("/private/tmp")));
        }
        #[cfg(not(target_os = "macos"))]
        assert!(!is_system_root_symlink(Path::new("/tmp")));
    }
}
