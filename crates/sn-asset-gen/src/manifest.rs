//! Zero-dependency TOML subset parser and validator for `sn.assets.toml`.

use std::collections::{BTreeMap, BTreeSet};

use crate::diagnostics::Diagnostic;
use crate::security::{is_bidi_or_invisible, sanitize_err_token, validate_safe_rel_path};
use crate::tables::{find_forbidden_crypto_token, is_iso_c_keyword};

pub const MAX_MANIFEST_BYTES: usize = 1_048_576;
pub const MAX_STATIC_ASSETS: usize = 64;
pub const MAX_ASSET_NAME_LEN: usize = 20;
pub const MCU_MAX_RODATA_BYTES: usize = 65_536;
pub const HOST_MAX_RODATA_BYTES: usize = 262_144;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Profile {
    McuStaticVault,
    HostOsSlab,
}

impl Profile {
    pub const fn max_rodata_cap(self) -> usize {
        match self {
            Self::McuStaticVault => MCU_MAX_RODATA_BYTES,
            Self::HostOsSlab => HOST_MAX_RODATA_BYTES,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssetKind {
    RawBytes,
    Csv,
}

impl AssetKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::RawBytes => "raw_bytes",
            Self::Csv => "csv",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssetSpec {
    pub name: String,
    pub pascal_name: String,
    pub kind: AssetKind,
    pub src: String,
    pub out: String,
    pub max_rodata_bytes: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssetsManifest {
    pub profile: Profile,
    pub max_total_rodata_bytes: usize,
    pub assets: Vec<AssetSpec>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum TomlVal {
    Str(String),
    Uint(u64),
}

enum Section {
    None,
    Limits,
    Asset(usize),
}

pub fn to_pascal_case(snake: &str) -> String {
    let mut out = String::with_capacity(snake.len());
    for part in snake.split('_') {
        let mut chars = part.chars();
        if let Some(first) = chars.next() {
            out.push(first.to_ascii_uppercase());
            out.extend(chars);
        }
    }
    out
}

/// Validates a snake_case identifier shared by asset names and CSV column names.
pub fn validate_ident(ident: &str, label: &str, path: &str) -> Result<(), Diagnostic> {
    if ident.is_empty() {
        return Err(Diagnostic::invalid_spec(
            path,
            format!("{label} must not be empty."),
        ));
    }
    if ident.len() > MAX_ASSET_NAME_LEN {
        return Err(Diagnostic::invalid_spec(
            path,
            format!(
                "{label} '{}' exceeds {MAX_ASSET_NAME_LEN} character limit.",
                sanitize_err_token(ident)
            ),
        ));
    }
    if ident.starts_with("sn_") || ident.starts_with("srx_") || ident.starts_with('_') {
        return Err(Diagnostic::invalid_spec(
            path,
            format!(
                "{label} '{}' uses reserved prefix ('sn_', 'srx_', or '_').",
                sanitize_err_token(ident)
            ),
        ));
    }
    let mut chars = ident.chars();
    let Some(first) = chars.next() else {
        return Err(Diagnostic::invalid_spec(
            path,
            format!("{label} must not be empty."),
        ));
    };
    if !first.is_ascii_lowercase()
        || !chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
    {
        return Err(Diagnostic::invalid_spec(
            path,
            format!(
                "{label} '{}' must match [a-z][a-z0-9_]*. ",
                sanitize_err_token(ident)
            ),
        ));
    }
    let pascal = to_pascal_case(ident);
    if let Some(tok) =
        find_forbidden_crypto_token(ident).or_else(|| find_forbidden_crypto_token(&pascal))
    {
        return Err(Diagnostic::secret_leak(
            path,
            format!(
                "{label} '{}' matches forbidden crypto token '{tok}'.",
                sanitize_err_token(ident)
            ),
        ));
    }
    if is_iso_c_keyword(ident) {
        return Err(Diagnostic::invalid_spec(
            path,
            format!(
                "{label} '{}' is a reserved ISO C11/C23/C++23 keyword.",
                sanitize_err_token(ident)
            ),
        ));
    }
    Ok(())
}

fn strip_comment(line: &str) -> Result<&str, String> {
    let mut in_str = false;
    let mut escaped = false;
    for (idx, ch) in line.char_indices() {
        if in_str {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_str = false;
            }
        } else if ch == '"' {
            in_str = true;
        } else if ch == '#' {
            return Ok(&line[..idx]);
        }
    }
    if in_str {
        return Err("Unterminated string literal.".to_owned());
    }
    Ok(line)
}

fn parse_toml_string(raw: &str) -> Result<String, String> {
    let inner = raw
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .ok_or_else(|| "Expected double-quoted basic string.".to_owned())?;
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next() {
                Some('"') => out.push('"'),
                Some('\\') => out.push('\\'),
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some('t') => out.push('\t'),
                Some(other) => {
                    let mut buf = [0u8; 4];
                    let safe = sanitize_err_token(other.encode_utf8(&mut buf));
                    return Err(format!("Unsupported string escape '\\{safe}'."));
                }
                None => return Err("Trailing backslash in string literal.".to_owned()),
            }
        } else if ch == '"' {
            return Err("Unescaped quote inside basic string literal.".to_owned());
        } else if (ch.is_control() && ch != '\t') || is_bidi_or_invisible(ch) {
            return Err(
                "Raw control or invisible character forbidden in basic string literal.".to_owned(),
            );
        } else {
            out.push(ch);
        }
    }
    Ok(out)
}

fn parse_toml_value(raw: &str) -> Result<TomlVal, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Missing value after '='.".to_owned());
    }
    if trimmed.starts_with('"') {
        return parse_toml_string(trimmed).map(TomlVal::Str);
    }
    if trimmed.bytes().all(|b| b.is_ascii_digit()) {
        if trimmed.len() > 1 && trimmed.starts_with('0') {
            return Err("Leading zeros are not allowed in integer literals.".to_owned());
        }
        let val = trimmed.parse::<u64>().map_err(|_| {
            format!(
                "Unsigned integer overflow: '{}'.",
                sanitize_err_token(trimmed)
            )
        })?;
        return Ok(TomlVal::Uint(val));
    }
    Err(format!(
        "Unsupported TOML value '{}'.",
        sanitize_err_token(trimmed)
    ))
}

fn insert_unique(
    table: &mut BTreeMap<String, TomlVal>,
    key: String,
    val: TomlVal,
    path: &str,
    line_no: usize,
) -> Result<(), Diagnostic> {
    if table.insert(key.clone(), val).is_some() {
        return Err(Diagnostic::invalid_spec(
            path,
            format!(
                "Line {line_no}: duplicate key '{}'.",
                sanitize_err_token(&key)
            ),
        ));
    }
    Ok(())
}

fn expect_str(
    table: &BTreeMap<String, TomlVal>,
    key: &str,
    path: &str,
) -> Result<String, Diagnostic> {
    match table.get(key) {
        Some(TomlVal::Str(s)) => Ok(s.clone()),
        Some(_) => Err(Diagnostic::invalid_spec(
            path,
            format!("Key '{key}' must be a string."),
        )),
        None => Err(Diagnostic::invalid_spec(
            path,
            format!("Missing required key '{key}'."),
        )),
    }
}

fn expect_uint(
    table: &BTreeMap<String, TomlVal>,
    key: &str,
    path: &str,
) -> Result<u64, Diagnostic> {
    match table.get(key) {
        Some(TomlVal::Uint(v)) => Ok(*v),
        Some(_) => Err(Diagnostic::invalid_spec(
            path,
            format!("Key '{key}' must be an unsigned decimal integer."),
        )),
        None => Err(Diagnostic::invalid_spec(
            path,
            format!("Missing required key '{key}'."),
        )),
    }
}

fn is_under_src_gen(rel: &str) -> bool {
    let lower = rel.to_ascii_lowercase();
    lower == "src/gen" || lower.starts_with("src/gen/")
}

pub fn parse_manifest(src: &str, path_label: &str) -> Result<AssetsManifest, Diagnostic> {
    if src.len() > MAX_MANIFEST_BYTES {
        return Err(Diagnostic::rodata_cap(
            path_label,
            format!("Manifest exceeds {MAX_MANIFEST_BYTES} byte limit."),
        ));
    }
    let text = src.strip_prefix('\u{FEFF}').map_or(src, |_| "");
    if text.is_empty() && src.starts_with('\u{FEFF}') {
        return Err(Diagnostic::invalid_spec(
            path_label,
            "UTF-8 BOM is forbidden in sn.assets.toml.",
        ));
    }
    let mut section = Section::None;
    let mut saw_limits = false;
    let mut limits: BTreeMap<String, TomlVal> = BTreeMap::new();
    let mut raw_assets: Vec<BTreeMap<String, TomlVal>> = Vec::new();

    for (idx, raw_line) in src.lines().enumerate() {
        let line_no = idx + 1;
        if raw_line
            .chars()
            .any(|c| (c.is_control() && c != '\t') || is_bidi_or_invisible(c))
        {
            return Err(Diagnostic::invalid_spec(
                path_label,
                format!(
                    "Line {line_no}: control or invisible character rejected in sn.assets.toml."
                ),
            ));
        }
        let stripped = strip_comment(raw_line)
            .map_err(|e| Diagnostic::invalid_spec(path_label, format!("Line {line_no}: {e}")))?;
        let line = stripped.trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') {
            if line == "[limits]" {
                if saw_limits {
                    return Err(Diagnostic::invalid_spec(
                        path_label,
                        format!("Line {line_no}: duplicate [limits] section."),
                    ));
                }
                saw_limits = true;
                section = Section::Limits;
            } else if line == "[[asset]]" {
                if raw_assets.len() >= MAX_STATIC_ASSETS {
                    return Err(Diagnostic::rodata_cap(
                        path_label,
                        format!("Exceeded MAX_STATIC_ASSETS ({MAX_STATIC_ASSETS})."),
                    ));
                }
                raw_assets.push(BTreeMap::new());
                section = Section::Asset(raw_assets.len() - 1);
            } else {
                return Err(Diagnostic::invalid_spec(
                    path_label,
                    format!(
                        "Line {line_no}: unknown section '{}'.",
                        sanitize_err_token(line)
                    ),
                ));
            }
            continue;
        }
        let Some((raw_key, raw_val)) = line.split_once('=') else {
            return Err(Diagnostic::invalid_spec(
                path_label,
                format!("Line {line_no}: expected key = value."),
            ));
        };
        let key = raw_key.trim();
        if key.is_empty() || !key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
            return Err(Diagnostic::invalid_spec(
                path_label,
                format!("Line {line_no}: invalid key '{}'.", sanitize_err_token(key)),
            ));
        }
        let val = parse_toml_value(raw_val)
            .map_err(|e| Diagnostic::invalid_spec(path_label, format!("Line {line_no}: {e}")))?;
        match section {
            Section::None => {
                return Err(Diagnostic::invalid_spec(
                    path_label,
                    format!(
                        "Line {line_no}: key '{}' outside [limits] or [[asset]].",
                        sanitize_err_token(key)
                    ),
                ));
            }
            Section::Limits => {
                insert_unique(&mut limits, key.to_owned(), val, path_label, line_no)?
            }
            Section::Asset(i) => {
                insert_unique(&mut raw_assets[i], key.to_owned(), val, path_label, line_no)?;
            }
        }
    }

    for k in limits.keys() {
        if k != "profile" && k != "max_total_rodata_bytes" {
            return Err(Diagnostic::invalid_spec(
                path_label,
                format!("Unknown [limits] key '{}'.", sanitize_err_token(k)),
            ));
        }
    }
    let profile = match limits.get("profile") {
        None => Profile::HostOsSlab,
        Some(TomlVal::Str(s)) if s == "host-os-slab" => Profile::HostOsSlab,
        Some(TomlVal::Str(s)) if s == "mcu-static-vault" => Profile::McuStaticVault,
        Some(TomlVal::Str(s)) => {
            return Err(Diagnostic::invalid_spec(
                path_label,
                format!("Unknown [limits].profile '{}'.", sanitize_err_token(s)),
            ));
        }
        Some(_) => {
            return Err(Diagnostic::invalid_spec(
                path_label,
                "[limits].profile must be a string.",
            ));
        }
    };
    let cap = profile.max_rodata_cap();
    let max_total_rodata_bytes = match limits.get("max_total_rodata_bytes") {
        None => cap,
        Some(TomlVal::Uint(v)) => {
            let n = usize::try_from(*v).map_err(|_| {
                Diagnostic::rodata_cap(path_label, "max_total_rodata_bytes overflows usize.")
            })?;
            if n == 0 {
                return Err(Diagnostic::invalid_spec(
                    path_label,
                    "max_total_rodata_bytes must be >= 1.",
                ));
            }
            if n > cap {
                return Err(Diagnostic::rodata_cap(
                    path_label,
                    format!("max_total_rodata_bytes ({n}) exceeds profile ceiling ({cap})."),
                ));
            }
            n
        }
        Some(_) => {
            return Err(Diagnostic::invalid_spec(
                path_label,
                "max_total_rodata_bytes must be an unsigned decimal integer.",
            ));
        }
    };

    if raw_assets.is_empty() {
        return Err(Diagnostic::invalid_spec(
            path_label,
            "sn.assets.toml must declare at least one [[asset]].",
        ));
    }

    let mut seen_names = BTreeSet::new();
    let mut seen_pascals = BTreeSet::new();
    let mut seen_outs = BTreeSet::new();
    let mut assets = Vec::with_capacity(raw_assets.len());

    for table in raw_assets {
        for k in table.keys() {
            if !matches!(
                k.as_str(),
                "name" | "kind" | "src" | "out" | "max_rodata_bytes"
            ) {
                return Err(Diagnostic::invalid_spec(
                    path_label,
                    format!("Unknown [[asset]] key '{}'.", sanitize_err_token(k)),
                ));
            }
        }
        let name = expect_str(&table, "name", path_label)?;
        validate_ident(&name, "Asset name", path_label)?;
        if !seen_names.insert(name.clone()) {
            return Err(Diagnostic::invalid_spec(
                path_label,
                format!("Duplicate asset name '{name}'."),
            ));
        }
        let pascal_name = to_pascal_case(&name);
        if !seen_pascals.insert(pascal_name.clone()) {
            return Err(Diagnostic::invalid_spec(
                path_label,
                format!("Asset name '{name}' collides on PascalCase '{pascal_name}'."),
            ));
        }
        let kind_str = expect_str(&table, "kind", path_label)?;
        let kind = match kind_str.as_str() {
            "raw_bytes" => AssetKind::RawBytes,
            "csv" => AssetKind::Csv,
            other => {
                return Err(Diagnostic::unsupported_kind(
                    path_label,
                    format!(
                        "Unsupported asset kind '{}' (expected 'raw_bytes' or 'csv').",
                        sanitize_err_token(other)
                    ),
                ));
            }
        };
        let src = expect_str(&table, "src", path_label)?;
        validate_safe_rel_path(&src).map_err(|e| Diagnostic::path_unsafe(path_label, e))?;
        if is_under_src_gen(&src) {
            return Err(Diagnostic::invalid_spec(
                path_label,
                format!(
                    "Asset src '{}' must stay outside src/gen/.",
                    sanitize_err_token(&src)
                ),
            ));
        }
        let out = expect_str(&table, "out", path_label)?;
        validate_safe_rel_path(&out).map_err(|e| Diagnostic::path_unsafe(path_label, e))?;
        let out_file = out.rsplit('/').next().unwrap_or("");
        if !out.starts_with("src/gen/") || !out.ends_with(".sn") || out_file.starts_with('.') {
            return Err(Diagnostic::invalid_spec(
                path_label,
                format!(
                    "Asset out '{}' must reside under src/gen/ with a non-hidden '.sn' filename.",
                    sanitize_err_token(&out)
                ),
            ));
        }
        if src == out {
            return Err(Diagnostic::invalid_spec(
                path_label,
                "Asset src and out must differ.",
            ));
        }
        if !seen_outs.insert(out.to_ascii_lowercase()) {
            return Err(Diagnostic::invalid_spec(
                path_label,
                format!(
                    "Duplicate or case-colliding asset out path '{}'.",
                    sanitize_err_token(&out)
                ),
            ));
        }
        let max_u64 = expect_uint(&table, "max_rodata_bytes", path_label)?;
        let max_rodata_bytes = usize::try_from(max_u64)
            .map_err(|_| Diagnostic::rodata_cap(path_label, "max_rodata_bytes overflows usize."))?;
        if max_rodata_bytes == 0 {
            return Err(Diagnostic::invalid_spec(
                path_label,
                format!("Asset '{name}' max_rodata_bytes must be >= 1."),
            ));
        }
        if max_rodata_bytes > cap {
            return Err(Diagnostic::rodata_cap(
                path_label,
                format!(
                    "Asset '{name}' max_rodata_bytes ({max_rodata_bytes}) exceeds profile ceiling ({cap})."
                ),
            ));
        }
        assets.push(AssetSpec {
            name,
            pascal_name,
            kind,
            src,
            out,
            max_rodata_bytes,
        });
    }

    for a in &seen_outs {
        for b in &seen_outs {
            if b.len() > a.len()
                && b.starts_with(a.as_str())
                && b.as_bytes().get(a.len()) == Some(&b'/')
            {
                return Err(Diagnostic::invalid_spec(
                    path_label,
                    format!("Asset out path '{a}' collides with directory prefix of '{b}'."),
                ));
            }
        }
    }

    assets.sort_by(|a, b| a.name.cmp(&b.name));

    Ok(AssetsManifest {
        profile,
        max_total_rodata_bytes,
        assets,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diagnostics::DiagCode;

    const SAMPLE: &str = r#"
[limits]
profile = "mcu-static-vault"
max_total_rodata_bytes = 65536

[[asset]]
name = "routes"
kind = "csv"
src = "assets/routes.csv"
out = "src/gen/routes.sn"
max_rodata_bytes = 4096

[[asset]]
name = "boot_lut"
kind = "raw_bytes"
src = "assets/boot_lut.bin"
out = "src/gen/boot_lut.sn"
max_rodata_bytes = 1024
"#;

    #[test]
    fn parses_valid_manifest_and_sorts_by_name() -> Result<(), String> {
        let m = parse_manifest(SAMPLE, "sn.assets.toml").map_err(|e| e.to_string())?;
        assert_eq!(m.profile, Profile::McuStaticVault);
        assert_eq!(m.max_total_rodata_bytes, 65_536);
        assert_eq!(m.assets.len(), 2);
        assert_eq!(m.assets[0].name, "boot_lut");
        assert_eq!(m.assets[0].pascal_name, "BootLut");
        assert_eq!(m.assets[1].name, "routes");
        assert_eq!(m.assets[1].pascal_name, "Routes");
        Ok(())
    }

    #[test]
    fn rejects_invalid_specs_keywords_prefixes_and_kinds() {
        let bad_kind = SAMPLE.replace("\"csv\"", "\"dfa\"");
        assert_eq!(
            parse_manifest(&bad_kind, "m").err().map(|d| d.code),
            Some(DiagCode::AssetUnsupportedKind)
        );
        let kw = SAMPLE.replace("\"boot_lut\"", "\"concept\"");
        assert_eq!(
            parse_manifest(&kw, "m").err().map(|d| d.code),
            Some(DiagCode::AssetInvalidSpec)
        );
        let long_name = SAMPLE.replace("\"boot_lut\"", "\"abcdefghijklmnopqrstu\"");
        assert_eq!(
            parse_manifest(&long_name, "m").err().map(|d| d.code),
            Some(DiagCode::AssetInvalidSpec)
        );
        let reserved_prefix = SAMPLE.replace("\"boot_lut\"", "\"sn_lut\"");
        assert_eq!(
            parse_manifest(&reserved_prefix, "m").err().map(|d| d.code),
            Some(DiagCode::AssetInvalidSpec)
        );
        let crypto = SAMPLE.replace("\"boot_lut\"", "\"zeroize_tbl\"");
        assert_eq!(
            parse_manifest(&crypto, "m").err().map(|d| d.code),
            Some(DiagCode::AssetSecretLeak)
        );
        let src_gen = SAMPLE.replace("assets/boot_lut.bin", "src/gen/boot_lut.bin");
        assert_eq!(
            parse_manifest(&src_gen, "m").err().map(|d| d.code),
            Some(DiagCode::AssetInvalidSpec)
        );
        let out_outside = SAMPLE.replace("src/gen/boot_lut.sn", "src/boot_lut.sn");
        assert_eq!(
            parse_manifest(&out_outside, "m").err().map(|d| d.code),
            Some(DiagCode::AssetInvalidSpec)
        );
        let over_cap = SAMPLE.replace("65536", "65537");
        assert_eq!(
            parse_manifest(&over_cap, "m").err().map(|d| d.code),
            Some(DiagCode::AssetRodataCap)
        );
        let pascal_dup = "[[asset]]\nname = \"a_1\"\nkind = \"raw_bytes\"\nsrc = \"a\"\nout = \"src/gen/a.sn\"\nmax_rodata_bytes = 8\n[[asset]]\nname = \"a1\"\nkind = \"raw_bytes\"\nsrc = \"b\"\nout = \"src/gen/b.sn\"\nmax_rodata_bytes = 8\n";
        assert_eq!(
            parse_manifest(pascal_dup, "m").err().map(|d| d.code),
            Some(DiagCode::AssetInvalidSpec)
        );
        let unknown_key = format!("{SAMPLE}\nextra = \"nope\"\n");
        assert_eq!(
            parse_manifest(&unknown_key, "m").err().map(|d| d.code),
            Some(DiagCode::AssetInvalidSpec)
        );
        let dup_out = SAMPLE.replace("src/gen/routes.sn", "src/gen/boot_lut.sn");
        assert_eq!(
            parse_manifest(&dup_out, "m").err().map(|d| d.code),
            Some(DiagCode::AssetInvalidSpec)
        );
    }

    #[test]
    fn rejects_unescaped_quotes_controls_pascal_crypto_tokens_dot_sn_and_case_out_collisions() {
        let multi_quote = SAMPLE.replace("\"boot_lut\"", "\"boot\" \"lut\"");
        assert_eq!(
            parse_manifest(&multi_quote, "m").err().map(|d| d.code),
            Some(DiagCode::AssetInvalidSpec)
        );
        let raw_ctrl = SAMPLE.replace("\"boot_lut\"", "\"boot\x07lut\"");
        assert_eq!(
            parse_manifest(&raw_ctrl, "m").err().map(|d| d.code),
            Some(DiagCode::AssetInvalidSpec)
        );
        for name in ["host_os_slab", "mcu_static_vault"] {
            let m = SAMPLE.replace("\"boot_lut\"", &format!("\"{name}\""));
            assert_eq!(
                parse_manifest(&m, "m").err().map(|d| d.code),
                Some(DiagCode::AssetSecretLeak),
                "expected secret leak for {name}"
            );
        }
        let dot_sn = SAMPLE.replace("src/gen/boot_lut.sn", "src/gen/.sn");
        assert_eq!(
            parse_manifest(&dot_sn, "m").err().map(|d| d.code),
            Some(DiagCode::AssetInvalidSpec)
        );
        let case_dup = SAMPLE.replace("src/gen/routes.sn", "src/gen/Boot_Lut.sn");
        assert_eq!(
            parse_manifest(&case_dup, "m").err().map(|d| d.code),
            Some(DiagCode::AssetInvalidSpec)
        );
        let bidi_str = SAMPLE.replace("boot_lut", "boot\u{202E}lut");
        assert_eq!(
            parse_manifest(&bidi_str, "m").err().map(|d| d.code),
            Some(DiagCode::AssetInvalidSpec)
        );
        let ctrl_comment = format!("{SAMPLE}\n# bad \x07 comment\n");
        assert_eq!(
            parse_manifest(&ctrl_comment, "m").err().map(|d| d.code),
            Some(DiagCode::AssetInvalidSpec)
        );
        let leading_zero = SAMPLE.replace("1024", "01024");
        assert_eq!(
            parse_manifest(&leading_zero, "m").err().map(|d| d.code),
            Some(DiagCode::AssetInvalidSpec)
        );
        let prefix_dup = SAMPLE.replace("src/gen/routes.sn", "src/gen/boot_lut.sn/child.sn");
        assert_eq!(
            parse_manifest(&prefix_dup, "m").err().map(|d| d.code),
            Some(DiagCode::AssetInvalidSpec)
        );
        for case_src in ["SRC/GEN/boot_lut.bin", "Src/Gen/boot_lut.sn", "SRC/GEN"] {
            let m = SAMPLE.replace("assets/boot_lut.bin", case_src);
            assert_eq!(
                parse_manifest(&m, "m").err().map(|d| d.code),
                Some(DiagCode::AssetInvalidSpec),
                "expected rejection for case-aliased src {case_src:?}"
            );
        }
        let oversized = "#".repeat(MAX_MANIFEST_BYTES + 1);
        assert_eq!(
            parse_manifest(&oversized, "m").err().map(|d| d.code),
            Some(DiagCode::AssetRodataCap)
        );
    }

    #[test]
    fn parse_manifest_and_validate_ident_scrub_and_bound_error_tokens() {
        let ident_err = validate_ident("Bearer tok_ident_1", "Asset name", "m")
            .err()
            .map(|d| d.message)
            .unwrap_or_default();
        assert!(!ident_err.contains("tok_ident_1"));
        assert!(ident_err.contains("[REDACTED:K-INV-12]"));

        let long_ident_err = validate_ident(&"a".repeat(400), "Asset name", "m")
            .err()
            .map(|d| d.message)
            .unwrap_or_default();
        assert!(
            long_ident_err.len() < 240,
            "unbounded ident err: {}",
            long_ident_err.len()
        );

        for (src, secret) in [
            ("[Bearer tok_sec_2]\n", "tok_sec_2"),
            ("[limits]\nprofile = Bearer tok_val_3\n", "tok_val_3"),
            ("[limits]\nprofile = \"Bearer tok_prof_4\"\n", "tok_prof_4"),
            (
                "[[asset]]\nname = \"a\"\nkind = \"SRX-PQC-SK1:tok_kind_5\"\n",
                "tok_kind_5",
            ),
        ] {
            let msg = parse_manifest(src, "m")
                .err()
                .map(|d| d.message)
                .unwrap_or_default();
            assert!(!msg.contains(secret), "leaked {secret} in {msg:?}");
            assert!(
                msg.contains("[REDACTED:K-INV-12]"),
                "missing redaction in {msg:?}"
            );
        }

        let big_sec = format!("[{}]\n", "s".repeat(400));
        let big_msg = parse_manifest(&big_sec, "m")
            .err()
            .map(|d| d.message)
            .unwrap_or_default();
        assert!(
            big_msg.len() < 240,
            "unbounded manifest err: {}",
            big_msg.len()
        );
    }
}
