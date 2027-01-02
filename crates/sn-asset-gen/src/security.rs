//! Pure-`std` path confinement, safe file I/O, `K-INV-12` scrubbing, and FIPS 180-4 SHA-256.

use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::diagnostics::Diagnostic;
use crate::tables::SECRET_DIAGNOSTIC_PREFIXES;

pub const MAX_REL_PATH_BYTES: usize = 256;
pub const MAX_REL_PATH_DEPTH: usize = 16;

#[cfg(unix)]
pub(crate) const fn unix_o_nofollow() -> i32 {
    #[cfg(any(
        target_os = "macos",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly",
        target_os = "ios"
    ))]
    {
        0x0100
    }
    #[cfg(all(
        target_os = "linux",
        any(
            target_arch = "aarch64",
            target_arch = "arm",
            target_arch = "powerpc",
            target_arch = "powerpc64"
        )
    ))]
    {
        // Linux arch/{arm,arm64,powerpc}/include/uapi/asm/fcntl.h: O_NOFOLLOW = 0100000 (0x8000).
        0o100000
    }
    #[cfg(all(
        target_os = "linux",
        not(any(
            target_arch = "aarch64",
            target_arch = "arm",
            target_arch = "powerpc",
            target_arch = "powerpc64"
        ))
    ))]
    {
        // Linux include/uapi/asm-generic/fcntl.h: O_NOFOLLOW = 0400000 (0x20000).
        0o400000
    }
    #[cfg(not(any(
        target_os = "macos",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly",
        target_os = "ios",
        target_os = "linux"
    )))]
    {
        compile_error!("unsupported unix target: add the fcntl.h O_NOFOLLOW and O_NONBLOCK values")
    }
}

#[cfg(unix)]
pub(crate) const fn unix_o_nonblock() -> i32 {
    #[cfg(any(
        target_os = "macos",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly",
        target_os = "ios"
    ))]
    {
        0x0004
    }
    #[cfg(all(
        target_os = "linux",
        not(any(
            target_arch = "mips",
            target_arch = "mips64",
            target_arch = "sparc",
            target_arch = "sparc64"
        ))
    ))]
    {
        0o4000
    }
    #[cfg(all(target_os = "linux", any(target_arch = "mips", target_arch = "mips64")))]
    {
        0x0080
    }
    #[cfg(all(
        target_os = "linux",
        any(target_arch = "sparc", target_arch = "sparc64")
    ))]
    {
        0x4000
    }
    #[cfg(not(any(
        target_os = "macos",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly",
        target_os = "ios",
        target_os = "linux"
    )))]
    {
        compile_error!("unsupported unix target: add the fcntl.h O_NOFOLLOW and O_NONBLOCK values")
    }
}

pub const fn is_bidi_or_invisible(ch: char) -> bool {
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

pub fn has_control_or_invisible(s: &str) -> bool {
    s.chars().any(|c| c.is_control() || is_bidi_or_invisible(c))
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
    let inter_range = if preserve_prefix_chars {
        '!'..='/'
    } else {
        ' '..='/'
    };
    while let Some(&c) = chars.peek() {
        if inter_range.contains(&c) {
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

fn skip_string_control_sequence(
    chars: &mut std::iter::Peekable<std::str::Chars<'_>>,
    allow_bel: bool,
) {
    while let Some(c) = chars.next() {
        if (allow_bel && c == '\x07') || c == '\u{009C}' {
            break;
        }
        if c == '\x1b' && chars.peek().copied() == Some('\\') {
            let _ = chars.next();
            break;
        }
    }
}

fn strip_terminal_escapes_inner(raw: &str, preserve_prefix_chars: bool) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\x1b' {
            match chars.peek().copied() {
                Some('[') => {
                    let _ = chars.next();
                    skip_csi_sequence_inner(&mut chars, preserve_prefix_chars);
                }
                Some(']') => {
                    let _ = chars.next();
                    skip_string_control_sequence(&mut chars, true);
                }
                Some('P' | 'X' | '^' | '_') => {
                    let _ = chars.next();
                    skip_string_control_sequence(&mut chars, false);
                }
                Some(c)
                    if (if preserve_prefix_chars {
                        '!'..='/'
                    } else {
                        ' '..='/'
                    })
                    .contains(&c) =>
                {
                    let inter_range = if preserve_prefix_chars {
                        '!'..='/'
                    } else {
                        ' '..='/'
                    };
                    let _ = chars.next();
                    while let Some(&next) = chars.peek() {
                        if inter_range.contains(&next) {
                            let _ = chars.next();
                        } else {
                            break;
                        }
                    }
                    if !preserve_prefix_chars
                        && chars.peek().is_some_and(|next| ('0'..='~').contains(next))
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
        if ch == '\u{009D}' {
            skip_string_control_sequence(&mut chars, true);
            continue;
        }
        if matches!(ch, '\u{0090}' | '\u{0098}' | '\u{009E}' | '\u{009F}') {
            skip_string_control_sequence(&mut chars, false);
            continue;
        }
        if ch == '\r' || is_bidi_or_invisible(ch) {
            continue;
        }
        if ch.is_control() && ch != '\n' && ch != '\t' {
            continue;
        }
        out.push(ch);
    }
    out
}

/// Strips ANSI/C1 escape sequences, `\r`, non-whitespace controls, and BiDi/invisible chars.
pub fn strip_terminal_escapes(raw: &str) -> String {
    strip_terminal_escapes_inner(raw, false)
}

fn strip_escapes_preserve_body_inner(raw: &str, preserve_prefix_chars: bool) -> String {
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
                }
                Some(c)
                    if (if preserve_prefix_chars {
                        '!'..='/'
                    } else {
                        ' '..='/'
                    })
                    .contains(&c) =>
                {
                    let inter_range = if preserve_prefix_chars {
                        '!'..='/'
                    } else {
                        ' '..='/'
                    };
                    let _ = chars.next();
                    while let Some(&next) = chars.peek() {
                        if inter_range.contains(&next) {
                            let _ = chars.next();
                        } else {
                            break;
                        }
                    }
                    if !preserve_prefix_chars
                        && chars.peek().is_some_and(|next| ('0'..='~').contains(next))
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
            continue;
        }
        if ch == '\r' || is_bidi_or_invisible(ch) {
            continue;
        }
        if ch.is_control() && ch != '\n' && ch != '\t' {
            continue;
        }
        out.push(ch);
    }
    out
}

/// Strips CSI/ESC-nF sequences, `\r`, non-whitespace controls, and BiDi/invisible chars without
/// swallowing bodies of string-control sequences (`OSC`/`DCS`/`APC`/`PM`/`SOS`).
fn strip_escapes_preserve_body(raw: &str) -> String {
    strip_escapes_preserve_body_inner(raw, false)
}

/// Strips non-whitespace controls and BiDi/invisible characters without consuming adjacent ASCII.
fn strip_controls_and_invisibles(raw: &str) -> String {
    raw.chars()
        .filter(|&c| {
            c != '\r' && !is_bidi_or_invisible(c) && (!c.is_control() || c == '\n' || c == '\t')
        })
        .collect()
}

fn is_windows_reserved_device_name(seg: &str) -> bool {
    let stem = seg.split('.').next().unwrap_or(seg).trim_end_matches(' ');
    let upper = stem.to_ascii_uppercase();
    matches!(
        upper.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "CONIN$"
            | "CONOUT$"
            | "COM0"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT0"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

pub fn validate_safe_rel_path(rel: &str) -> Result<(), String> {
    if rel.is_empty() {
        return Err("Relative path must not be empty.".to_owned());
    }
    if rel.len() > MAX_REL_PATH_BYTES {
        return Err(format!(
            "Relative path exceeds {MAX_REL_PATH_BYTES} byte limit."
        ));
    }
    if has_control_or_invisible(rel) {
        return Err("Control or invisible character rejected in path.".to_owned());
    }
    if rel.starts_with('/') || rel.contains('\\') || rel.contains(':') {
        return Err(format!(
            "Unsafe path rejected: '{}'.",
            sanitize_err_token(rel)
        ));
    }
    let mut depth = 0usize;
    for seg in rel.split('/') {
        depth += 1;
        if depth > MAX_REL_PATH_DEPTH {
            return Err(format!("Path exceeds max depth {MAX_REL_PATH_DEPTH}."));
        }
        if seg.is_empty() || seg == "." || seg == ".." {
            return Err(format!(
                "Traversal or empty segment rejected: '{}'.",
                sanitize_err_token(rel)
            ));
        }
        if seg.ends_with(' ') || seg.ends_with('.') {
            return Err(format!(
                "Trailing dot or space rejected: '{}'.",
                sanitize_err_token(rel)
            ));
        }
        if is_windows_reserved_device_name(seg) {
            return Err(format!(
                "Reserved Windows device name rejected: '{}'.",
                sanitize_err_token(seg)
            ));
        }
    }
    Ok(())
}

pub(crate) fn validate_cli_path_components(path: &Path) -> Result<(), String> {
    for comp in path.components() {
        if let std::path::Component::Normal(raw_seg) = comp {
            let seg = raw_seg
                .to_str()
                .ok_or_else(|| "CLI path component must be valid UTF-8.".to_owned())?;
            for sub in seg.split(['/', '\\']) {
                if sub.contains(':') || sub.ends_with(' ') || sub.ends_with('.') {
                    return Err(format!(
                        "Unsafe colon, trailing dot, or space rejected: '{}'.",
                        sanitize_err_token(seg)
                    ));
                }
                if is_windows_reserved_device_name(sub) {
                    return Err(format!(
                        "Reserved Windows device name rejected: '{}'.",
                        sanitize_err_token(seg)
                    ));
                }
            }
        }
    }
    Ok(())
}

fn is_system_root_symlink(path: &Path) -> bool {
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
            || (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0)
    }
    #[cfg(not(windows))]
    {
        meta.file_type().is_symlink()
    }
}

fn is_real_dir(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| !is_symlink_or_reparse(&m) && m.file_type().is_dir())
}

pub fn check_safe_ancestors_nofollow(path: &Path) -> Result<(), String> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        for ancestor in parent.ancestors() {
            if ancestor.as_os_str().is_empty()
                || ancestor.parent().is_none()
                || is_system_root_symlink(ancestor)
            {
                continue;
            }
            match fs::symlink_metadata(ancestor) {
                Ok(meta) => {
                    if is_symlink_or_reparse(&meta) || !meta.file_type().is_dir() {
                        return Err(format!(
                            "Refusing to traverse symlink or non-directory '{}'.",
                            ancestor.display()
                        ));
                    }
                }
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
                Err(err) => {
                    return Err(format!(
                        "Failed inspecting ancestor '{}': {err}",
                        ancestor.display()
                    ));
                }
            }
        }
    }
    Ok(())
}

pub fn open_regular_confined(path: &Path, max_bytes: usize) -> Result<Vec<u8>, Diagnostic> {
    let label = sanitize_stderr_text(&path.display().to_string());
    check_safe_ancestors_nofollow(path).map_err(|e| Diagnostic::path_unsafe(&label, e))?;
    let pre = fs::symlink_metadata(path)
        .map_err(|e| Diagnostic::path_unsafe(&label, format!("Failed inspecting file: {e}")))?;
    if is_symlink_or_reparse(&pre) || !pre.file_type().is_file() {
        return Err(Diagnostic::path_unsafe(
            &label,
            "Refusing to read symlink or non-regular file.",
        ));
    }
    #[cfg(windows)]
    {
        let _ = fs::canonicalize(path).map_err(|e| {
            Diagnostic::path_unsafe(&label, format!("Failed canonicalizing path: {e}"))
        })?;
    }
    if pre.len() > max_bytes as u64 {
        return Err(Diagnostic::rodata_cap(
            &label,
            format!("File exceeds {max_bytes} byte limit ({} bytes).", pre.len()),
        ));
    }
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        opts.custom_flags(unix_o_nofollow() | unix_o_nonblock());
    }
    let file = opts
        .open(path)
        .map_err(|e| Diagnostic::path_unsafe(&label, format!("Failed opening file: {e}")))?;
    let post = file
        .metadata()
        .map_err(|e| Diagnostic::path_unsafe(&label, format!("Failed stating descriptor: {e}")))?;
    if is_symlink_or_reparse(&post) || !post.file_type().is_file() {
        return Err(Diagnostic::path_unsafe(
            &label,
            "Opened descriptor is not a regular file.",
        ));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        if pre.dev() != post.dev() || pre.ino() != post.ino() {
            return Err(Diagnostic::path_unsafe(
                &label,
                "File changed identity while opening.",
            ));
        }
    }
    if post.len() > max_bytes as u64 {
        return Err(Diagnostic::rodata_cap(
            &label,
            format!(
                "File exceeds {max_bytes} byte limit ({} bytes).",
                post.len()
            ),
        ));
    }
    let cap = (max_bytes as u64).saturating_add(1);
    let mut buf = Vec::with_capacity((post.len() as usize).min(max_bytes));
    file.take(cap)
        .read_to_end(&mut buf)
        .map_err(|e| Diagnostic::path_unsafe(&label, format!("Failed reading file: {e}")))?;
    if buf.len() > max_bytes {
        return Err(Diagnostic::rodata_cap(
            &label,
            format!("File exceeds {max_bytes} byte limit."),
        ));
    }
    Ok(buf)
}

fn contains_bearer_prefix(text: &str) -> bool {
    let bytes = text.as_bytes();
    let needle = b"bearer";
    if bytes.len() <= needle.len() {
        return false;
    }
    for i in 0..(bytes.len() - needle.len()) {
        if bytes[i..i + needle.len()].eq_ignore_ascii_case(needle)
            && matches!(bytes[i + needle.len()], b' ' | b'\t')
        {
            let prev_is_word =
                i > 0 && (bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'_');
            if !prev_is_word {
                return true;
            }
        }
    }
    false
}

fn contains_ascii_case_insensitive(haystack: &str, needle: &str) -> bool {
    let n = needle.as_bytes();
    if n.is_empty() {
        return false;
    }
    haystack
        .as_bytes()
        .windows(n.len())
        .any(|w| w.eq_ignore_ascii_case(n))
}

fn contains_secret_prefix(text: &str) -> Option<&'static str> {
    for &prefix in SECRET_DIAGNOSTIC_PREFIXES {
        if prefix == "Bearer " {
            if contains_bearer_prefix(text) {
                return Some(prefix);
            }
        } else if prefix == "-----BEGIN " || prefix.starts_with("SRX-") {
            if contains_ascii_case_insensitive(text, prefix) {
                return Some(prefix);
            }
        } else if text.contains(prefix) {
            return Some(prefix);
        }
    }
    None
}

/// Detects `Secret<T>` tokens case-insensitively even when split by ANSI/C1 escapes or invisibles.
pub(crate) fn contains_secret_type_token(raw: &str) -> bool {
    contains_ascii_case_insensitive(raw, "secret")
        || [
            strip_terminal_escapes(raw),
            strip_terminal_escapes_inner(raw, true),
            strip_escapes_preserve_body(raw),
            strip_escapes_preserve_body_inner(raw, true),
            strip_controls_and_invisibles(raw),
        ]
        .iter()
        .any(|s| contains_ascii_case_insensitive(s, "secret"))
}

/// Scans raw ASCII bytes and escape/bidi-stripped text against `K-INV-12` secret prefixes.
pub fn scan_k_inv_12(bytes: &[u8], path_label: &str) -> Result<(), Diagnostic> {
    let lossy = String::from_utf8_lossy(bytes);
    if contains_secret_prefix(&lossy).is_some()
        || contains_secret_prefix(&strip_terminal_escapes(&lossy)).is_some()
        || contains_secret_prefix(&strip_terminal_escapes_inner(&lossy, true)).is_some()
        || contains_secret_prefix(&strip_escapes_preserve_body(&lossy)).is_some()
        || contains_secret_prefix(&strip_escapes_preserve_body_inner(&lossy, true)).is_some()
        || contains_secret_prefix(&strip_controls_and_invisibles(&lossy)).is_some()
    {
        return Err(Diagnostic::secret_leak(
            path_label,
            "Forbidden K-INV-12 secret prefix detected ([REDACTED:K-INV-12]).",
        ));
    }
    Ok(())
}

/// Defense-in-depth scan rejecting `@crypto_leaf` after stripping bidi/invisible chars and casing.
pub fn scan_no_crypto_leaf(text: &str, path_label: &str) -> Result<(), Diagnostic> {
    let has_token = [
        strip_terminal_escapes(text),
        strip_terminal_escapes_inner(text, true),
        strip_escapes_preserve_body(text),
        strip_escapes_preserve_body_inner(text, true),
        strip_controls_and_invisibles(text),
    ]
    .iter()
    .any(|s| s.to_ascii_lowercase().contains("@crypto_leaf"));
    if has_token {
        return Err(Diagnostic::secret_leak(
            path_label,
            "Forbidden @crypto_leaf token rejected in generated output (SN-INV-01).",
        ));
    }
    Ok(())
}

const MAX_STDERR_SANITIZE_BYTES: usize = 8 * 1024;
const MAX_STDERR_SCAN_BYTES: usize = MAX_STDERR_SANITIZE_BYTES * 8;

pub fn sanitize_stderr_text(raw: &str) -> String {
    if contains_secret_prefix(raw).is_some() {
        return "[REDACTED:K-INV-12]".to_owned();
    }
    let mut scan_end = raw.len().min(MAX_STDERR_SCAN_BYTES);
    while scan_end > 0 && !raw.is_char_boundary(scan_end) {
        scan_end -= 1;
    }
    let slice = &raw[..scan_end];
    if contains_secret_prefix(&strip_terminal_escapes_inner(slice, true).replace('\n', " "))
        .is_some()
        || contains_secret_prefix(&strip_escapes_preserve_body(slice).replace('\n', " ")).is_some()
        || contains_secret_prefix(
            &strip_escapes_preserve_body_inner(slice, true).replace('\n', " "),
        )
        .is_some()
        || contains_secret_prefix(&strip_controls_and_invisibles(slice).replace('\n', " "))
            .is_some()
    {
        return "[REDACTED:K-INV-12]".to_owned();
    }
    let mut truncated = raw.len() > scan_end;
    let cleaned = strip_terminal_escapes(slice);
    let mut out = String::with_capacity(cleaned.len().min(MAX_STDERR_SANITIZE_BYTES));
    for ch in cleaned.chars() {
        if ch == '\n' {
            out.push(' ');
        } else {
            out.push(ch);
        }
    }
    if contains_secret_prefix(&out).is_some() {
        return "[REDACTED:K-INV-12]".to_owned();
    }
    if out.len() > MAX_STDERR_SANITIZE_BYTES {
        truncated = true;
        let mut end = MAX_STDERR_SANITIZE_BYTES;
        while end > 0 && !out.is_char_boundary(end) {
            end -= 1;
        }
        out.truncate(end);
    }
    if truncated {
        out.push_str(" ... [truncated]");
    }
    out
}

const MAX_ERROR_TOKEN_BYTES: usize = 128;

pub(crate) fn sanitize_err_token(raw: &str) -> String {
    let scrubbed = sanitize_stderr_text(raw);
    if scrubbed.len() <= MAX_ERROR_TOKEN_BYTES {
        return scrubbed;
    }
    let mut end = MAX_ERROR_TOKEN_BYTES;
    while end > 0 && !scrubbed.is_char_boundary(end) {
        end -= 1;
    }
    let mut out = scrubbed[..end].to_owned();
    out.push_str(" ... [truncated]");
    out
}

pub fn ensure_safe_dir_all(root: &Path, rel_dir: &str) -> Result<(), Diagnostic> {
    if rel_dir.is_empty() {
        return Ok(());
    }
    validate_safe_rel_path(rel_dir).map_err(|e| Diagnostic::path_unsafe(rel_dir, e))?;
    let mut cur = root.to_path_buf();
    check_safe_ancestors_nofollow(&cur)
        .map_err(|e| Diagnostic::path_unsafe(cur.display().to_string(), e))?;
    let root_ok = if is_system_root_symlink(&cur) {
        fs::metadata(&cur).is_ok_and(|m| m.file_type().is_dir())
    } else {
        is_real_dir(&cur)
    };
    if !root_ok {
        return Err(Diagnostic::path_unsafe(
            cur.display().to_string(),
            "Output root directory must be a regular non-symlink directory.",
        ));
    }
    for seg in rel_dir.split('/') {
        cur.push(seg);
        match fs::symlink_metadata(&cur) {
            Ok(meta) => {
                if is_symlink_or_reparse(&meta) || !meta.file_type().is_dir() {
                    return Err(Diagnostic::path_unsafe(
                        cur.display().to_string(),
                        "Output directory must be a regular non-symlink directory.",
                    ));
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                match fs::create_dir(&cur) {
                    Ok(()) => {}
                    Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {}
                    Err(err) => {
                        return Err(Diagnostic::path_unsafe(
                            cur.display().to_string(),
                            format!("Failed creating directory: {err}"),
                        ));
                    }
                }
                if !is_real_dir(&cur) {
                    return Err(Diagnostic::path_unsafe(
                        cur.display().to_string(),
                        "Output directory must be a regular non-symlink directory.",
                    ));
                }
            }
            Err(e) => {
                return Err(Diagnostic::path_unsafe(
                    cur.display().to_string(),
                    format!("Failed inspecting directory: {e}"),
                ));
            }
        }
    }
    Ok(())
}

/// Pre-validates existing directory ancestors and target path for `rel_out` without mutating disk.
pub(crate) fn preflight_output_path(root: &Path, rel_out: &str) -> Result<(), Diagnostic> {
    validate_safe_rel_path(rel_out).map_err(|e| Diagnostic::path_unsafe(rel_out, e))?;
    let mut cur = root.to_path_buf();
    check_safe_ancestors_nofollow(&cur)
        .map_err(|e| Diagnostic::path_unsafe(cur.display().to_string(), e))?;
    let root_ok = if is_system_root_symlink(&cur) {
        fs::metadata(&cur).is_ok_and(|m| m.file_type().is_dir())
    } else {
        is_real_dir(&cur)
    };
    if !root_ok {
        return Err(Diagnostic::path_unsafe(
            cur.display().to_string(),
            "Output root directory must be a regular non-symlink directory.",
        ));
    }
    if let Some(parent_rel) = rel_out.rsplit_once('/').map(|(p, _)| p) {
        for seg in parent_rel.split('/') {
            cur.push(seg);
            match fs::symlink_metadata(&cur) {
                Ok(meta) => {
                    if is_symlink_or_reparse(&meta) || !meta.file_type().is_dir() {
                        return Err(Diagnostic::path_unsafe(
                            rel_out,
                            "Output directory must be a regular non-symlink directory.",
                        ));
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
                Err(e) => {
                    return Err(Diagnostic::path_unsafe(
                        rel_out,
                        format!("Failed inspecting output directory: {e}"),
                    ));
                }
            }
        }
    }
    let out_path = root.join(rel_out);
    match fs::symlink_metadata(&out_path) {
        Ok(meta) => {
            if is_symlink_or_reparse(&meta) || !meta.file_type().is_file() {
                return Err(Diagnostic::path_unsafe(
                    rel_out,
                    "Target path must be a regular non-symlink file.",
                ));
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => {
            return Err(Diagnostic::path_unsafe(
                rel_out,
                format!("Failed inspecting target path: {e}"),
            ));
        }
    }
    Ok(())
}

pub fn write_regular_atomic(
    path: &Path,
    bytes: &[u8],
    fallback_stem: &str,
) -> Result<(), Diagnostic> {
    static TMP_SEQ: AtomicU64 = AtomicU64::new(0);
    let label = sanitize_stderr_text(&path.display().to_string());
    check_safe_ancestors_nofollow(path).map_err(|e| Diagnostic::path_unsafe(&label, e))?;
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            if is_symlink_or_reparse(&meta) || !meta.file_type().is_file() {
                return Err(Diagnostic::path_unsafe(
                    &label,
                    "Target path must be a regular non-symlink file.",
                ));
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => {
            return Err(Diagnostic::path_unsafe(
                &label,
                format!("Failed inspecting target path: {e}"),
            ));
        }
    }
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let parent_ok = if is_system_root_symlink(parent) {
        fs::metadata(parent).is_ok_and(|m| m.file_type().is_dir())
    } else {
        is_real_dir(parent)
    };
    if !parent_ok {
        return Err(Diagnostic::path_unsafe(
            &label,
            "Parent directory must be a regular non-symlink directory.",
        ));
    }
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
            use std::os::unix::fs::OpenOptionsExt as _;
            opts.mode(0o600)
                .custom_flags(unix_o_nofollow() | unix_o_nonblock());
        }
        match opts.open(&tmp) {
            Ok(file) => {
                opened = Some((tmp, file));
                break;
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => {
                return Err(Diagnostic::path_unsafe(
                    &label,
                    format!("Failed creating temp file: {e}"),
                ));
            }
        }
    }
    let Some((tmp, mut file)) = opened else {
        return Err(Diagnostic::path_unsafe(
            &label,
            "Failed allocating unique temp file.",
        ));
    };
    let fmeta = file.metadata().map_err(|e| {
        let _ = fs::remove_file(&tmp);
        Diagnostic::path_unsafe(&label, format!("Failed stating temp file: {e}"))
    })?;
    if is_symlink_or_reparse(&fmeta) || !fmeta.file_type().is_file() {
        drop(file);
        let _ = fs::remove_file(&tmp);
        return Err(Diagnostic::path_unsafe(
            &label,
            "Temp file is not a regular file.",
        ));
    }
    if let Err(e) = file.write_all(bytes).and_then(|()| file.sync_all()) {
        drop(file);
        let _ = fs::remove_file(&tmp);
        return Err(Diagnostic::path_unsafe(
            &label,
            format!("Failed writing temp file: {e}"),
        ));
    }
    drop(file);
    if let Err(e) = check_safe_ancestors_nofollow(path) {
        let _ = fs::remove_file(&tmp);
        return Err(Diagnostic::path_unsafe(&label, e));
    }
    let parent_still_ok = if is_system_root_symlink(parent) {
        fs::metadata(parent).is_ok_and(|m| m.file_type().is_dir())
    } else {
        is_real_dir(parent)
    };
    if !parent_still_ok {
        let _ = fs::remove_file(&tmp);
        return Err(Diagnostic::path_unsafe(
            &label,
            "Parent directory must be a regular non-symlink directory.",
        ));
    }
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            if is_symlink_or_reparse(&meta) || !meta.file_type().is_file() {
                let _ = fs::remove_file(&tmp);
                return Err(Diagnostic::path_unsafe(
                    &label,
                    "Target path must be a regular non-symlink file.",
                ));
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => {
            let _ = fs::remove_file(&tmp);
            return Err(Diagnostic::path_unsafe(
                &label,
                format!("Failed inspecting target path: {e}"),
            ));
        }
    }
    if let Err(e) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(Diagnostic::path_unsafe(
            &label,
            format!("Failed renaming temp file into place: {e}"),
        ));
    }
    Ok(())
}

const SHA256_K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

const SHA256_H0: [u32; 8] = [
    0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
];

fn sha256_compress(state: &mut [u32; 8], block: &[u8; 64]) {
    let mut w = [0u32; 64];
    for (i, slot) in w.iter_mut().take(16).enumerate() {
        let j = i * 4;
        *slot = u32::from_be_bytes([block[j], block[j + 1], block[j + 2], block[j + 3]]);
    }
    for i in 16..64 {
        let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
        let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
        w[i] = w[i - 16]
            .wrapping_add(s0)
            .wrapping_add(w[i - 7])
            .wrapping_add(s1);
    }
    let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = *state;
    for i in 0..64 {
        let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
        let ch = (e & f) ^ ((!e) & g);
        let temp1 = h
            .wrapping_add(s1)
            .wrapping_add(ch)
            .wrapping_add(SHA256_K[i])
            .wrapping_add(w[i]);
        let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
        let maj = (a & b) ^ (a & c) ^ (b & c);
        let temp2 = s0.wrapping_add(maj);
        h = g;
        g = f;
        f = e;
        e = d.wrapping_add(temp1);
        d = c;
        c = b;
        b = a;
        a = temp1.wrapping_add(temp2);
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

/// Pure-`std` FIPS 180-4 SHA-256 returning 64 lowercase hex characters.
pub fn sha256_lower_hex(input: &[u8]) -> String {
    let mut state = SHA256_H0;
    let mut block = [0u8; 64];
    let mut idx = 0usize;
    for &byte in input {
        block[idx] = byte;
        idx += 1;
        if idx == 64 {
            sha256_compress(&mut state, &block);
            idx = 0;
        }
    }
    let bit_len = (input.len() as u64).wrapping_mul(8);
    block[idx] = 0x80;
    idx += 1;
    if idx > 56 {
        for slot in &mut block[idx..64] {
            *slot = 0;
        }
        sha256_compress(&mut state, &block);
        idx = 0;
    }
    for slot in &mut block[idx..56] {
        *slot = 0;
    }
    block[56..64].copy_from_slice(&bit_len.to_be_bytes());
    sha256_compress(&mut state, &block);

    let mut out = String::with_capacity(64);
    for word in state {
        for b in word.to_be_bytes() {
            const HEX: &[u8; 16] = b"0123456789abcdef";
            out.push(HEX[(b >> 4) as usize] as char);
            out.push(HEX[(b & 0x0F) as usize] as char);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diagnostics::DiagCode;

    #[test]
    fn sha256_matches_fips_180_4_vectors() {
        assert_eq!(
            sha256_lower_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_lower_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn rel_path_validation_blocks_traversal_reserved_and_controls() {
        assert!(validate_safe_rel_path("assets/boot_lut.bin").is_ok());
        assert!(validate_safe_rel_path("src/gen/routes.sn").is_ok());
        for bad in [
            "",
            "/etc/passwd",
            "assets/../secret.bin",
            "assets\\boot.bin",
            "C:boot.bin",
            "assets/CON",
            "assets/nul.txt",
            "assets/COM1.bin",
            "assets/bad.",
            "assets/bad ",
            "assets/a\u{202E}b.bin",
            "assets/a\x00b.bin",
        ] {
            assert!(
                validate_safe_rel_path(bad).is_err(),
                "expected err for {bad:?}"
            );
        }
    }

    #[test]
    fn k_inv_12_catches_raw_and_escape_split_secrets() {
        assert!(scan_k_inv_12(b"ordinary bearer_token value", "ok.csv").is_ok());
        let raw = scan_k_inv_12(b"SRX-PQC-SK1:deadbeef", "bad.bin");
        assert_eq!(raw.err().map(|d| d.code), Some(DiagCode::AssetSecretLeak));

        let split = scan_k_inv_12("gh\u{200B}p_\x1b[31msecret99".as_bytes(), "split.csv");
        assert_eq!(split.err().map(|d| d.code), Some(DiagCode::AssetSecretLeak));

        let bearer = scan_k_inv_12(b"Authorization: Bearer topsecret123", "hdr.csv");
        assert_eq!(
            bearer.err().map(|d| d.code),
            Some(DiagCode::AssetSecretLeak)
        );

        let bearer_tab = scan_k_inv_12(b"Authorization: Bearer\ttab_tok", "hdr.csv");
        assert_eq!(
            bearer_tab.err().map(|d| d.code),
            Some(DiagCode::AssetSecretLeak)
        );

        let red = sanitize_stderr_text("oops SRX-SECRET:hunter2");
        assert!(!red.contains("hunter2"));
        assert!(red.contains("[REDACTED:K-INV-12]"));
    }

    #[test]
    fn crypto_leaf_scan_blocks_bidi_and_mixed_case() {
        assert!(scan_no_crypto_leaf("pub const X: U32 = 1", "a.sn").is_ok());
        assert!(scan_no_crypto_leaf("@CrYp\u{200B}To_LeAf", "b.sn").is_err());
    }

    #[test]
    fn open_confined_and_atomic_write_reject_symlinks() -> Result<(), String> {
        let base = std::env::temp_dir().join(format!("sn-asset-gen-sec-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).map_err(|e| e.to_string())?;
        let target = base.join("ok.bin");
        write_regular_atomic(&target, b"hello", "ok").map_err(|e| e.to_string())?;
        let read = open_regular_confined(&target, 16).map_err(|e| e.to_string())?;
        assert_eq!(read, b"hello");

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let link = base.join("link.bin");
            symlink(&target, &link).map_err(|e| e.to_string())?;
            let err = open_regular_confined(&link, 16);
            assert_eq!(err.err().map(|d| d.code), Some(DiagCode::AssetPathUnsafe));
            assert!(write_regular_atomic(&link, b"x", "link").is_err());
        }
        let _ = fs::remove_dir_all(&base);
        Ok(())
    }

    #[test]
    fn sanitize_stderr_text_blocks_csi_esc_nf_and_bare_esc_prefix_clipping() {
        for (raw, leaked) in [
            ("\u{009B}SRX-PQC-SK1:csi_secret", "csi_secret"),
            ("\x1b[AKIA1234567890ABCDEF", "1234567890ABCDEF"),
            ("\x1bSRX-PQC-SK1:esc_secret", "esc_secret"),
            ("\x1b[31\nsk_live_csi_nl", "sk_live_csi_nl"),
            ("SRX-PQC-\x1b(BSK1:nf_secret", "nf_secret"),
            ("\x1b\nsk_live_bare_esc", "sk_live_bare_esc"),
        ] {
            let clean = sanitize_stderr_text(raw);
            assert_eq!(clean, "[REDACTED:K-INV-12]", "raw={raw:?}");
            assert!(!clean.contains(leaked));
        }
        assert_eq!(strip_terminal_escapes("a\x1b\nb\x1b(\nc"), "a\nb\nc");
    }

    #[test]
    fn space_intermediate_escapes_pem_case_and_extended_windows_devices_are_blocked() {
        assert_eq!(strip_terminal_escapes("\x1b[2 qok\x1b G"), "ok");
        for split in [
            "SRX-PQC-\x1b[2 qSK1:secret_payload",
            "gh\x1b Gp_secret_payload",
            "-----begin private key-----\nabc",
            "-----BeGiN OPENSSH PRIVATE KEY-----",
        ] {
            assert_eq!(
                scan_k_inv_12(split.as_bytes(), "bad.bin")
                    .err()
                    .map(|d| d.code),
                Some(DiagCode::AssetSecretLeak),
                "expected secret leak for {split:?}"
            );
            assert_eq!(sanitize_stderr_text(split), "[REDACTED:K-INV-12]");
        }
        for bad in [
            "assets/CONIN$.bin",
            "assets/CONOUT$.txt",
            "assets/COM0.bin",
            "assets/LPT0.sn",
            "assets/CON .bin",
            "assets/nul  .txt",
        ] {
            assert!(
                validate_safe_rel_path(bad).is_err(),
                "expected reserved device rejection for {bad:?}"
            );
        }
    }

    #[test]
    fn ensure_safe_dir_all_rejects_symlink_root_and_write_atomic_enforces_0o600()
    -> Result<(), String> {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let base = std::env::temp_dir().join(format!(
            "sn-asset-gen-root-hard-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&base);
        let real = base.join("real");
        fs::create_dir_all(&real).map_err(|e| e.to_string())?;
        let out = real.join("out.bin");
        write_regular_atomic(&out, b"data", "out").map_err(|e| e.to_string())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::{PermissionsExt, symlink};
            let meta = fs::symlink_metadata(&out).map_err(|e| e.to_string())?;
            assert_eq!(meta.permissions().mode() & 0o777, 0o600);
            let link_root = base.join("link_root");
            symlink(&real, &link_root).map_err(|e| e.to_string())?;
            assert!(ensure_safe_dir_all(&link_root, "src/gen").is_err());
            assert!(write_regular_atomic(&link_root.join("x.bin"), b"bad", "x").is_err());
        }
        let _ = fs::remove_dir_all(&base);
        Ok(())
    }

    #[test]
    fn sanitize_stderr_text_truncates_oversized_output_at_char_boundary() {
        let long_msg = "a".repeat(MAX_STDERR_SANITIZE_BYTES + 128);
        let clean = sanitize_stderr_text(&long_msg);
        assert!(clean.ends_with(" ... [truncated]"), "{clean}");
        assert_eq!(
            clean.len(),
            MAX_STDERR_SANITIZE_BYTES + " ... [truncated]".len()
        );
        let huge_secret = format!("{} SRX-SECRET:tail", "b".repeat(MAX_STDERR_SCAN_BYTES + 32));
        assert_eq!(sanitize_stderr_text(&huge_secret), "[REDACTED:K-INV-12]");
    }

    #[test]
    fn string_control_sequences_cannot_blind_k_inv_12_or_crypto_leaf_scans() {
        for payload in [
            "\x1b]0;benign\nSRX-PQC-\u{200B}SK1:osc_bidi_secret",
            "\x1b]0;gh\x00p_osc_nul_secret\x07",
            "\x1bP0;title\nSRX-PQC-\x1b[31mSK1:dcs_csi_secret",
            "\u{009D}0;hi\n\x1bSRX-PQC-\u{200B}SK1:c1_osc_bare_esc",
            "\x1b]0;Bearer\nsecret_tok",
        ] {
            if !payload.contains("Bearer\n") {
                assert_eq!(
                    scan_k_inv_12(payload.as_bytes(), "blob.bin")
                        .err()
                        .map(|d| d.code),
                    Some(DiagCode::AssetSecretLeak),
                    "scan_k_inv_12 missed {payload:?}"
                );
            }
            assert_eq!(
                sanitize_stderr_text(payload),
                "[REDACTED:K-INV-12]",
                "sanitize_stderr_text missed {payload:?}"
            );
        }

        for leaf in [
            "\x1b]0;title\n@crypto_leaf",
            "\x1bP0;\n@CrYp\x1b[31mTo_LeAf",
            "\u{009D}0;\n\x1b@CrYp\u{200B}To_LeAf",
        ] {
            assert_eq!(
                scan_no_crypto_leaf(leaf, "out.sn").err().map(|d| d.code),
                Some(DiagCode::AssetSecretLeak),
                "scan_no_crypto_leaf missed {leaf:?}"
            );
        }
    }

    #[test]
    fn closes_bare_esc_csi_split_secret_and_crypto_leaf_bypasses() {
        for payload in [
            "\x1bSRX-\x1b[31mSECRET:esc_csi_canary",
            "\x1b[SRX-PQC-\x1b[31mSK1:csi_split_canary",
            "gh\x1bp_topsecret123",
            "gh\u{009B}p_c1split789",
            "\x1bBearer \x1b[31mjwt_esc_csi_canary",
        ] {
            assert_eq!(
                scan_k_inv_12(payload.as_bytes(), "blob.bin")
                    .err()
                    .map(|d| d.code),
                Some(DiagCode::AssetSecretLeak),
                "scan_k_inv_12 missed {payload:?}"
            );
            assert_eq!(
                sanitize_stderr_text(payload),
                "[REDACTED:K-INV-12]",
                "sanitize_stderr_text missed {payload:?}"
            );
        }
        assert_eq!(sanitize_stderr_text("\x1b[31mok\x1b[0m"), "ok");
        for leaf in [
            "\x1b@crypto_\x1b[31mleaf",
            "\x1b[@crypto_\x1b[31mleaf",
            "\u{009B}@crypto_\x1b[31mleaf",
        ] {
            assert_eq!(
                scan_no_crypto_leaf(leaf, "out.sn").err().map(|d| d.code),
                Some(DiagCode::AssetSecretLeak),
                "scan_no_crypto_leaf missed {leaf:?}"
            );
        }
    }

    #[test]
    fn closes_case_insensitive_srx_secret_type_and_mixed_separator_cli_paths() {
        for payload in [
            "srx-pqc-sk1:lower_pqc_canary",
            "Srx-Pqc-Wrap1:mixed_wrap_canary",
            "srx-secret:lower_srx_canary",
            "srx-\x1bsecret:esc_lower_canary",
            "srx-\x1b[secret:csi_lower_canary",
        ] {
            assert_eq!(
                scan_k_inv_12(payload.as_bytes(), "blob.bin")
                    .err()
                    .map(|d| d.code),
                Some(DiagCode::AssetSecretLeak),
                "scan_k_inv_12 missed {payload:?}"
            );
            assert_eq!(
                sanitize_stderr_text(payload),
                "[REDACTED:K-INV-12]",
                "sanitize_stderr_text missed {payload:?}"
            );
        }

        for token in [
            "Secret<U32>",
            "secret<U64>",
            "Sec\x1bret<U32>",
            "Sec\x1b[ret<U32>",
            "Sec\u{009B}ret<U32>",
            "Sec\u{200B}ret<U32>",
        ] {
            assert!(
                contains_secret_type_token(token),
                "contains_secret_type_token missed {token:?}"
            );
        }
        assert!(!contains_secret_type_token("U32"));

        for bad in [
            r"dir\CON.toml",
            r"dir\out.\sn.assets.toml",
            r"dir\sub \sn.assets.toml",
            r"dir\sn.assets.toml:ads",
        ] {
            assert!(
                validate_cli_path_components(Path::new(bad)).is_err(),
                "expected mixed-separator rejection for {bad:?}"
            );
        }
    }

    #[test]
    fn closes_nf_escape_final_byte_and_space_eating_bypasses() {
        for payload in [
            "\x1b(sk_\x1b[31mlive_nf_secret",
            "\x1b(SRX-PQC-\x1b[31mSK1:nf_secret",
            "\x1b]0;\x1b(sk_\x1b[31mlive_osc_nf_secret\x07",
            "gh\x1b)0p_nf_mid",
            "\u{009B}31 sk_\x1b[31mlive_c1_space",
            "\x1b sk_\x1b[31mlive_esc_space",
        ] {
            assert_eq!(
                scan_k_inv_12(payload.as_bytes(), "blob.bin")
                    .err()
                    .map(|d| d.code),
                Some(DiagCode::AssetSecretLeak),
                "scan_k_inv_12 missed {payload:?}"
            );
            assert_eq!(
                sanitize_stderr_text(payload),
                "[REDACTED:K-INV-12]",
                "sanitize_stderr_text missed {payload:?}"
            );
        }

        for leaf in [
            "\x1b(@crypto_\x1b[31mleaf",
            "\u{009B}31 @crypto_\x1b[31mleaf",
            "\x1b @crypto_\x1b[31mleaf",
        ] {
            assert_eq!(
                scan_no_crypto_leaf(leaf, "out.sn").err().map(|d| d.code),
                Some(DiagCode::AssetSecretLeak),
                "scan_no_crypto_leaf missed {leaf:?}"
            );
        }

        for token in [
            "\x1b(Sec\x1b[31mret<U32>",
            "\u{009B}31 Sec\x1b[31mret<U32>",
            "\x1b Sec\x1b[31mret<U32>",
        ] {
            assert!(
                contains_secret_type_token(token),
                "contains_secret_type_token missed {token:?}"
            );
        }

        assert_eq!(
            sanitize_stderr_text("plain \x1b(Btext\x1b[2 q\x1b G ok\x1b[0m"),
            "plain text ok"
        );
    }

    #[test]
    fn sanitize_err_token_and_path_validators_scrub_and_bound() {
        let secret = sanitize_err_token("\x1b[31mBearer tok_sec_1");
        assert!(!secret.contains('\x1b'));
        assert!(!secret.contains("tok_sec_1"));
        assert!(secret.contains("[REDACTED:K-INV-12]"));

        let long = sanitize_err_token(&"x".repeat(400));
        assert!(long.len() < 180, "unbounded token: {}", long.len());
        assert!(long.ends_with(" ... [truncated]"));

        let rel_err = validate_safe_rel_path("/\x1b[31mBearer tok_rel_2")
            .err()
            .unwrap_or_default();
        assert!(!rel_err.contains('\x1b'));
        assert!(!rel_err.contains("tok_rel_2"));

        let cli_err = validate_cli_path_components(Path::new("dir/Bearer tok_cli_3:ads"))
            .err()
            .unwrap_or_default();
        assert!(!cli_err.contains("tok_cli_3"));
        assert!(cli_err.contains("[REDACTED:K-INV-12]"));
    }
}
