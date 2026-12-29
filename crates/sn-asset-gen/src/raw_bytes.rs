//! Lowerer for `raw_bytes` assets into standalone plain `.sn` byte arrays.

use std::fmt::Write as _;

use crate::diagnostics::Diagnostic;
use crate::manifest::AssetSpec;

const BYTES_PER_LINE: usize = 16;

pub fn lower_raw_bytes(spec: &AssetSpec, bytes: &[u8]) -> Result<(String, usize), Diagnostic> {
    if bytes.is_empty() {
        return Err(Diagnostic::invalid_spec(
            &spec.src,
            "raw_bytes asset must contain at least 1 byte.",
        ));
    }
    if bytes.len() > spec.max_rodata_bytes {
        return Err(Diagnostic::rodata_cap(
            &spec.src,
            format!(
                "raw_bytes length ({}) exceeds max_rodata_bytes ({}).",
                bytes.len(),
                spec.max_rodata_bytes
            ),
        ));
    }
    let upper = spec.name.to_ascii_uppercase();
    let len = bytes.len();
    let mut out = String::with_capacity(len.saturating_mul(6).saturating_add(256));
    let _ = writeln!(out, "pub const {upper}_LEN: U32 = {len}");
    let _ = writeln!(out);
    let _ = writeln!(out, "pub const {upper}_BYTES: [U8; {len}] = [");
    for (chunk_idx, chunk) in bytes.chunks(BYTES_PER_LINE).enumerate() {
        let _ = write!(out, "    ");
        for (i, b) in chunk.iter().enumerate() {
            if i > 0 {
                let _ = write!(out, ", ");
            }
            let _ = write!(out, "0x{b:02x}");
        }
        let is_last = (chunk_idx + 1) * BYTES_PER_LINE >= len;
        if is_last {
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
        "pub fn {}_byte(idx: U32) -> U8 ! {{}} requires idx < {upper}_LEN else 0 {{",
        spec.name
    );
    let _ = writeln!(out, "    {upper}_BYTES[idx]");
    let _ = writeln!(out, "}}");
    Ok((out, len))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diagnostics::DiagCode;
    use crate::manifest::AssetKind;

    fn spec(max: usize) -> AssetSpec {
        AssetSpec {
            name: "boot_lut".to_owned(),
            pascal_name: "BootLut".to_owned(),
            kind: AssetKind::RawBytes,
            src: "assets/boot_lut.bin".to_owned(),
            out: "src/gen/boot_lut.sn".to_owned(),
            max_rodata_bytes: max,
        }
    }

    #[test]
    fn lowers_raw_bytes_with_16_byte_wrapping() -> Result<(), String> {
        let data: Vec<u8> = (0u8..18).collect();
        let (sn, rodata) = lower_raw_bytes(&spec(64), &data).map_err(|e| e.to_string())?;
        assert_eq!(rodata, 18);
        assert!(sn.contains("pub const BOOT_LUT_LEN: U32 = 18"));
        assert!(sn.contains("0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0a, 0x0b, 0x0c, 0x0d, 0x0e, 0x0f,"));
        assert!(sn.contains("    0x10, 0x11\n]"));
        assert!(sn.contains(
            "pub fn boot_lut_byte(idx: U32) -> U8 ! {} requires idx < BOOT_LUT_LEN else 0 {"
        ));
        Ok(())
    }

    #[test]
    fn rejects_empty_and_oversized_raw_bytes() {
        assert_eq!(
            lower_raw_bytes(&spec(16), b"").err().map(|d| d.code),
            Some(DiagCode::AssetInvalidSpec)
        );
        assert_eq!(
            lower_raw_bytes(&spec(4), b"12345").err().map(|d| d.code),
            Some(DiagCode::AssetRodataCap)
        );
    }
}
