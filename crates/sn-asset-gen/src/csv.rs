//! RFC-4180 UTF-8 CSV lowerer into standalone plain `.sn` struct tables.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use crate::diagnostics::Diagnostic;
use crate::manifest::{AssetSpec, validate_ident};

pub const MAX_CSV_FILE_BYTES: usize = 1_048_576;
pub const MAX_CSV_COLS: usize = 32;
pub const MAX_CSV_ROWS: usize = 4_096;
pub const MAX_CSV_FIELD_BYTES: usize = 256;
pub const MAX_CSV_BYTE_ARRAY_LEN: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ColType {
    U32,
    I64,
    Bool,
    ByteArray(usize),
}

impl ColType {
    fn layout(self) -> (usize, usize) {
        match self {
            Self::U32 => (4, 4),
            Self::I64 => (8, 8),
            Self::Bool => (1, 1),
            Self::ByteArray(k) => (k, 1),
        }
    }

    fn format_sn(self) -> String {
        match self {
            Self::U32 => "U32".to_owned(),
            Self::I64 => "I64".to_owned(),
            Self::Bool => "Bool".to_owned(),
            Self::ByteArray(k) => format!("[U8; {k}]"),
        }
    }
}

#[derive(Debug, Clone)]
struct CsvCol {
    name: String,
    ty: ColType,
}

#[derive(Debug, Clone)]
struct CsvField {
    value: String,
    quoted: bool,
}

fn parse_rfc4180(src: &str, path: &str) -> Result<Vec<Vec<CsvField>>, Diagnostic> {
    let bytes = src.as_bytes();
    let mut rows = Vec::new();
    let mut i = 0usize;
    while i < bytes.len() {
        let mut row = Vec::new();
        loop {
            if row.len() >= MAX_CSV_COLS {
                return Err(Diagnostic::invalid_spec(
                    path,
                    format!("CSV row exceeds {MAX_CSV_COLS} column limit."),
                ));
            }
            let (field, next_i) = if i < bytes.len() && bytes[i] == b'"' {
                parse_quoted_field(src, i, path)?
            } else {
                parse_unquoted_field(src, i, path)?
            };
            i = next_i;
            row.push(field);
            if i < bytes.len() && bytes[i] == b',' {
                i += 1;
                continue;
            }
            break;
        }
        if i < bytes.len() {
            if bytes[i] == b'\r' {
                if i + 1 < bytes.len() && bytes[i + 1] == b'\n' {
                    i += 2;
                } else {
                    return Err(Diagnostic::invalid_spec(
                        path,
                        "Bare CR line terminator rejected in CSV.",
                    ));
                }
            } else if bytes[i] == b'\n' {
                i += 1;
            } else {
                return Err(Diagnostic::invalid_spec(
                    path,
                    "Unexpected trailing character after CSV field.",
                ));
            }
        }
        rows.push(row);
        if rows.len() > MAX_CSV_ROWS + 1 {
            return Err(Diagnostic::rodata_cap(
                path,
                format!("CSV exceeds {MAX_CSV_ROWS} data row limit."),
            ));
        }
    }
    Ok(rows)
}

fn parse_quoted_field(
    src: &str,
    start: usize,
    path: &str,
) -> Result<(CsvField, usize), Diagnostic> {
    let bytes = src.as_bytes();
    let mut i = start + 1;
    let mut out = Vec::new();
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'"' {
            if i + 1 < bytes.len() && bytes[i + 1] == b'"' {
                out.push(b'"');
                i += 2;
                if out.len() > MAX_CSV_FIELD_BYTES {
                    return Err(Diagnostic::invalid_spec(
                        path,
                        format!("CSV field exceeds {MAX_CSV_FIELD_BYTES} byte limit."),
                    ));
                }
            } else {
                let s = String::from_utf8(out).map_err(|_| {
                    Diagnostic::invalid_spec(path, "Invalid UTF-8 in quoted CSV field.")
                })?;
                if s.len() > MAX_CSV_FIELD_BYTES {
                    return Err(Diagnostic::invalid_spec(
                        path,
                        format!("CSV field exceeds {MAX_CSV_FIELD_BYTES} byte limit."),
                    ));
                }
                return Ok((
                    CsvField {
                        value: s,
                        quoted: true,
                    },
                    i + 1,
                ));
            }
        } else {
            out.push(b);
            i += 1;
            if out.len() > MAX_CSV_FIELD_BYTES {
                return Err(Diagnostic::invalid_spec(
                    path,
                    format!("CSV field exceeds {MAX_CSV_FIELD_BYTES} byte limit."),
                ));
            }
        }
    }
    Err(Diagnostic::invalid_spec(
        path,
        "Unterminated quoted field in CSV.",
    ))
}

fn parse_unquoted_field(
    src: &str,
    start: usize,
    path: &str,
) -> Result<(CsvField, usize), Diagnostic> {
    let bytes = src.as_bytes();
    let mut i = start;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b',' || b == b'\r' || b == b'\n' {
            break;
        }
        if b == b'"' {
            return Err(Diagnostic::invalid_spec(
                path,
                "Unquoted double quote rejected in CSV field.",
            ));
        }
        i += 1;
        if i - start > MAX_CSV_FIELD_BYTES {
            return Err(Diagnostic::invalid_spec(
                path,
                format!("CSV field exceeds {MAX_CSV_FIELD_BYTES} byte limit."),
            ));
        }
    }
    Ok((
        CsvField {
            value: src[start..i].to_owned(),
            quoted: false,
        },
        i,
    ))
}

fn parse_col_type(raw: &str, path: &str) -> Result<ColType, Diagnostic> {
    if crate::security::contains_secret_type_token(raw) {
        return Err(Diagnostic::secret_leak(
            path,
            "Secret<T> columns are forbidden in static CSV assets (SN-INV-01).",
        ));
    }
    match raw {
        "U32" => Ok(ColType::U32),
        "I64" => Ok(ColType::I64),
        "Bool" => Ok(ColType::Bool),
        other => {
            if let Some(inner) = other.strip_prefix("[U8;").and_then(|s| s.strip_suffix(']')) {
                let k_str = inner.trim();
                if !k_str.is_empty()
                    && k_str.bytes().all(|b| b.is_ascii_digit())
                    && !(k_str.len() > 1 && k_str.starts_with('0'))
                {
                    let k = k_str.parse::<usize>().map_err(|_| {
                        Diagnostic::invalid_spec(path, format!("Invalid [U8; K] length '{k_str}'."))
                    })?;
                    if (1..=MAX_CSV_BYTE_ARRAY_LEN).contains(&k) {
                        return Ok(ColType::ByteArray(k));
                    }
                    return Err(Diagnostic::invalid_spec(
                        path,
                        format!("[U8; K] length must be in 1..={MAX_CSV_BYTE_ARRAY_LEN}."),
                    ));
                }
            }
            Err(Diagnostic::invalid_spec(
                path,
                format!("Unsupported CSV column type '{other}'."),
            ))
        }
    }
}

fn parse_header_row(row: &[CsvField], path: &str) -> Result<Vec<CsvCol>, Diagnostic> {
    if row.is_empty() {
        return Err(Diagnostic::invalid_spec(path, "CSV header row is empty."));
    }
    let mut seen = BTreeSet::new();
    let mut cols = Vec::with_capacity(row.len());
    for field in row {
        if crate::security::contains_secret_type_token(&field.value) {
            return Err(Diagnostic::secret_leak(
                path,
                "Secret<T> columns are forbidden in static CSV assets (SN-INV-01).",
            ));
        }
        let Some((name_raw, ty_raw)) = field.value.split_once(':') else {
            return Err(Diagnostic::invalid_spec(
                path,
                format!("CSV header '{}' must use '<col_name>:<Type>'.", field.value),
            ));
        };
        let name = name_raw.trim();
        validate_ident(name, "CSV column name", path)?;
        if !seen.insert(name.to_owned()) {
            return Err(Diagnostic::invalid_spec(
                path,
                format!("Duplicate CSV column name '{name}'."),
            ));
        }
        let ty = parse_col_type(ty_raw.trim(), path)?;
        cols.push(CsvCol {
            name: name.to_owned(),
            ty,
        });
    }
    Ok(cols)
}

fn aligned_struct_size(cols: &[CsvCol]) -> usize {
    let mut offset = 0usize;
    let mut max_align = 1usize;
    for col in cols {
        let (size, align) = col.ty.layout();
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

fn format_cell(field: &CsvField, ty: ColType, path: &str) -> Result<String, Diagnostic> {
    if !field.quoted && field.value.is_empty() {
        return Err(Diagnostic::invalid_spec(
            path,
            "Unquoted empty CSV cell is forbidden.",
        ));
    }
    match ty {
        ColType::U32 => {
            if field.value.is_empty()
                || !field.value.bytes().all(|b| b.is_ascii_digit())
                || (field.value.len() > 1 && field.value.starts_with('0'))
            {
                return Err(Diagnostic::invalid_spec(
                    path,
                    format!("Invalid U32 CSV cell '{}'.", field.value),
                ));
            }
            let val = field.value.parse::<u32>().map_err(|_| {
                Diagnostic::invalid_spec(
                    path,
                    format!("U32 overflow in CSV cell '{}'.", field.value),
                )
            })?;
            Ok(val.to_string())
        }
        ColType::I64 => {
            let digits = field.value.strip_prefix('-').unwrap_or(&field.value);
            if digits.is_empty()
                || !digits.bytes().all(|b| b.is_ascii_digit())
                || (digits.len() > 1 && digits.starts_with('0'))
                || field.value == "-0"
            {
                return Err(Diagnostic::invalid_spec(
                    path,
                    format!("Invalid I64 CSV cell '{}'.", field.value),
                ));
            }
            let val = field.value.parse::<i64>().map_err(|_| {
                Diagnostic::invalid_spec(
                    path,
                    format!("I64 overflow in CSV cell '{}'.", field.value),
                )
            })?;
            if val == i64::MIN {
                Ok("-9223372036854775807 - 1".to_owned())
            } else {
                Ok(val.to_string())
            }
        }
        ColType::Bool => match field.value.as_str() {
            "true" | "false" => Ok(field.value.clone()),
            other => Err(Diagnostic::invalid_spec(
                path,
                format!("Invalid Bool CSV cell '{other}' (expected 'true' or 'false')."),
            )),
        },
        ColType::ByteArray(k) => {
            let raw = field.value.as_bytes();
            if raw.len() > k {
                return Err(Diagnostic::invalid_spec(
                    path,
                    format!(
                        "CSV string cell ({} bytes) exceeds [U8; {k}] limit.",
                        raw.len()
                    ),
                ));
            }
            let mut out = String::with_capacity(k * 6 + 2);
            out.push('[');
            for i in 0..k {
                if i > 0 {
                    out.push_str(", ");
                }
                let b = raw.get(i).copied().unwrap_or(0);
                let _ = write!(out, "0x{b:02x}");
            }
            out.push(']');
            Ok(out)
        }
    }
}

pub fn lower_csv(spec: &AssetSpec, bytes: &[u8]) -> Result<(String, usize), Diagnostic> {
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return Err(Diagnostic::invalid_spec(
            &spec.src,
            "UTF-8 BOM is forbidden in CSV assets.",
        ));
    }
    if bytes.len() > MAX_CSV_FILE_BYTES {
        return Err(Diagnostic::rodata_cap(
            &spec.src,
            format!("CSV file exceeds {MAX_CSV_FILE_BYTES} byte limit."),
        ));
    }
    let src = std::str::from_utf8(bytes)
        .map_err(|_| Diagnostic::invalid_spec(&spec.src, "CSV asset must be valid UTF-8."))?;
    if src.chars().any(|c| {
        (c.is_control() && c != '\n' && c != '\r' && c != '\t')
            || crate::security::is_bidi_or_invisible(c)
    }) {
        return Err(Diagnostic::invalid_spec(
            &spec.src,
            "Control or invisible character rejected in CSV asset.",
        ));
    }
    let rows = parse_rfc4180(src, &spec.src)?;
    if rows.len() < 2 {
        return Err(Diagnostic::invalid_spec(
            &spec.src,
            "CSV asset must contain a header row and at least 1 data row.",
        ));
    }
    let cols = parse_header_row(&rows[0], &spec.src)?;
    let data_rows = &rows[1..];
    if data_rows.len() > MAX_CSV_ROWS {
        return Err(Diagnostic::rodata_cap(
            &spec.src,
            format!("CSV exceeds {MAX_CSV_ROWS} data row limit."),
        ));
    }
    let row_size = aligned_struct_size(&cols);
    let total_rodata = row_size.saturating_mul(data_rows.len());
    if total_rodata > spec.max_rodata_bytes {
        return Err(Diagnostic::rodata_cap(
            &spec.src,
            format!(
                "CSV aligned rodata ({total_rodata} B) exceeds max_rodata_bytes ({}).",
                spec.max_rodata_bytes
            ),
        ));
    }

    let upper = spec.name.to_ascii_uppercase();
    let struct_name = format!("{}Row", spec.pascal_name);
    let mut out = String::with_capacity(total_rodata.saturating_mul(4).saturating_add(512));
    let _ = writeln!(out, "pub struct {struct_name} {{");
    for col in &cols {
        let _ = writeln!(out, "    {}: {},", col.name, col.ty.format_sn());
    }
    let _ = writeln!(out, "}}");
    let _ = writeln!(out);
    let _ = writeln!(
        out,
        "pub const {upper}_ROW_COUNT: U32 = {}",
        data_rows.len()
    );
    let _ = writeln!(out);
    let _ = writeln!(
        out,
        "pub const {upper}_ROWS: [{struct_name}; {}] = [",
        data_rows.len()
    );
    for (row_idx, row) in data_rows.iter().enumerate() {
        if row.len() != cols.len() {
            return Err(Diagnostic::invalid_spec(
                &spec.src,
                format!(
                    "CSV row {} has {} column(s), expected {}.",
                    row_idx + 2,
                    row.len(),
                    cols.len()
                ),
            ));
        }
        let _ = write!(out, "    {struct_name} {{ ");
        for (ci, (col, field)) in cols.iter().zip(row.iter()).enumerate() {
            if ci > 0 {
                let _ = write!(out, ", ");
            }
            let rendered = format_cell(field, col.ty, &spec.src)?;
            let _ = write!(out, "{}: {rendered}", col.name);
        }
        let _ = writeln!(out, " }},");
    }
    let _ = writeln!(out, "]");
    let _ = writeln!(out);
    let _ = writeln!(out, "@no_trap");
    let _ = writeln!(
        out,
        "pub fn {}_row(idx: U32) -> {struct_name} ! {{}} requires idx < {upper}_ROW_COUNT else {upper}_ROWS[0] {{",
        spec.name
    );
    let _ = writeln!(out, "    {upper}_ROWS[idx]");
    let _ = writeln!(out, "}}");
    Ok((out, total_rodata))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diagnostics::DiagCode;
    use crate::manifest::AssetKind;

    fn spec(max: usize) -> AssetSpec {
        AssetSpec {
            name: "routes".to_owned(),
            pascal_name: "Routes".to_owned(),
            kind: AssetKind::Csv,
            src: "assets/routes.csv".to_owned(),
            out: "src/gen/routes.sn".to_owned(),
            max_rodata_bytes: max,
        }
    }

    #[test]
    fn lowers_csv_types_quotes_and_i64_min() -> Result<(), String> {
        let csv = "id:U32,delta:I64,active:Bool,tag:[U8; 4]\r\n1,-42,true,\"ab\"\r\n2,-9223372036854775808,false,\"\"\r\n";
        let (sn, rodata) = lower_csv(&spec(256), csv.as_bytes()).map_err(|e| e.to_string())?;
        // U32(4)+pad(4)+I64(8)+Bool(1)+[U8;4](4)+pad(3) = 24 bytes/row * 2 = 48 bytes
        assert_eq!(rodata, 48);
        assert!(sn.contains("pub struct RoutesRow {"));
        assert!(sn.contains("delta: -9223372036854775807 - 1"));
        assert!(sn.contains("tag: [0x61, 0x62, 0x00, 0x00]"));
        assert!(sn.contains("tag: [0x00, 0x00, 0x00, 0x00]"));
        assert!(sn.contains("pub fn routes_row(idx: U32) -> RoutesRow ! {} requires idx < ROUTES_ROW_COUNT else ROUTES_ROWS[0] {"));
        Ok(())
    }

    #[test]
    fn rejects_bom_secret_col_bad_bool_and_unquoted_empty() {
        assert_eq!(
            lower_csv(&spec(256), b"\xEF\xBB\xBFid:U32\n1\n")
                .err()
                .map(|d| d.code),
            Some(DiagCode::AssetInvalidSpec)
        );
        assert_eq!(
            lower_csv(&spec(256), b"key:Secret<U64>\n1\n")
                .err()
                .map(|d| d.code),
            Some(DiagCode::AssetSecretLeak)
        );
        assert_eq!(
            lower_csv(&spec(256), b"ok:Bool\nTrue\n")
                .err()
                .map(|d| d.code),
            Some(DiagCode::AssetInvalidSpec)
        );
        assert_eq!(
            lower_csv(&spec(256), b"id:U32\n\n").err().map(|d| d.code),
            Some(DiagCode::AssetInvalidSpec)
        );
        assert_eq!(
            lower_csv(&spec(15), b"id:U32,delta:I64\n1,2\n")
                .err()
                .map(|d| d.code),
            Some(DiagCode::AssetRodataCap)
        );
        assert_eq!(
            lower_csv(&spec(256), b"tok:secret<U32>\n1\n")
                .err()
                .map(|d| d.code),
            Some(DiagCode::AssetSecretLeak)
        );
        let empty_u32 = lower_csv(&spec(256), b"id:U32\n\"\"\n").err();
        assert_eq!(
            empty_u32.as_ref().map(|d| d.code),
            Some(DiagCode::AssetInvalidSpec)
        );
        assert!(
            empty_u32
                .as_ref()
                .is_some_and(|d| d.message.contains("Invalid U32 CSV cell")),
            "unexpected diagnostic: {empty_u32:?}"
        );
        assert_eq!(
            lower_csv(&spec(256), "id:U32\n1\u{202E}\n".as_bytes())
                .err()
                .map(|d| d.code),
            Some(DiagCode::AssetInvalidSpec)
        );
        assert_eq!(
            lower_csv(&spec(256), b"id:U32\n\x071\n")
                .err()
                .map(|d| d.code),
            Some(DiagCode::AssetInvalidSpec)
        );
        assert_eq!(
            lower_csv(&spec(256), b"key:wrap<secret<U64>>\n1\n")
                .err()
                .map(|d| d.code),
            Some(DiagCode::AssetSecretLeak)
        );
        assert_eq!(
            parse_col_type("wrap<s\x1b[31mecret<U64>>", "assets/routes.csv")
                .err()
                .map(|d| d.code),
            Some(DiagCode::AssetSecretLeak)
        );
        let too_many_quotes = format!(
            "tag:[U8; 4]\n\"{}\"\n",
            "\"\"".repeat(MAX_CSV_FIELD_BYTES + 1)
        );
        assert_eq!(
            lower_csv(&spec(256), too_many_quotes.as_bytes())
                .err()
                .map(|d| d.code),
            Some(DiagCode::AssetInvalidSpec)
        );
    }

    #[test]
    fn rejects_leading_zeros_and_negative_zero_in_csv_ints() {
        for bad in [
            b"tag:[U8; 04]\n\"a\"\n".as_slice(),
            b"id:U32\n01\n".as_slice(),
            b"id:U32\n00\n".as_slice(),
            b"delta:I64\n01\n".as_slice(),
            b"delta:I64\n-01\n".as_slice(),
            b"delta:I64\n-0\n".as_slice(),
        ] {
            assert_eq!(
                lower_csv(&spec(256), bad).err().map(|d| d.code),
                Some(DiagCode::AssetInvalidSpec),
                "expected AssetInvalidSpec for {:?}",
                String::from_utf8_lossy(bad)
            );
        }
        assert!(lower_csv(&spec(256), b"id:U32,delta:I64\n0,0\n").is_ok());
    }

    #[test]
    fn rejects_bare_esc_csi_split_and_lowercase_secret_columns_as_secret_leak() {
        for raw_ty in [
            "Sec\x1bret<U32>",
            "Sec\x1b[ret<U32>",
            "Sec\u{009B}ret<U32>",
            "secret<U32>",
        ] {
            assert_eq!(
                parse_col_type(raw_ty, "assets/routes.csv")
                    .err()
                    .map(|d| d.code),
                Some(DiagCode::AssetSecretLeak),
                "expected AssetSecretLeak for {raw_ty:?}"
            );
        }
    }
}
