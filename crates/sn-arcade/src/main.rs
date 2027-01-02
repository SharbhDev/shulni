//! Emits build-time `boot.js` from `sn-arcade` layout constants.

use std::env;
use std::fs::{self, OpenOptions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicU64, Ordering};

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

#[cfg(unix)]
const fn unix_o_nofollow() -> i32 {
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
const fn unix_o_nonblock() -> i32 {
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
        // Linux include/uapi/asm-generic/fcntl.h: O_NONBLOCK = 04000 (0x0800).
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

fn is_symlink_or_reparse(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
        meta.file_type().is_symlink()
            || (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0
    }
    #[cfg(not(windows))]
    {
        meta.file_type().is_symlink()
    }
}

fn check_regular_target_or_missing(path: &Path) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            if is_symlink_or_reparse(&meta) || !meta.file_type().is_file() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!(
                        "refusing to overwrite symlink or non-regular {}",
                        path.display()
                    ),
                ));
            }
            Ok(())
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err),
    }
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

fn reject_symlink_dir(dir: &Path) -> io::Result<()> {
    if is_system_root_symlink(dir) {
        let meta = fs::metadata(dir)?;
        if !meta.file_type().is_dir() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("refusing to write under non-directory {}", dir.display()),
            ));
        }
    } else {
        let meta = fs::symlink_metadata(dir)?;
        if is_symlink_or_reparse(&meta) || !meta.file_type().is_dir() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "refusing to write under symlink or non-directory {}",
                    dir.display()
                ),
            ));
        }
    }
    for ancestor in dir.ancestors().skip(1) {
        if ancestor.as_os_str().is_empty() || is_system_root_symlink(ancestor) {
            continue;
        }
        match fs::symlink_metadata(ancestor) {
            Ok(ameta) => {
                if is_symlink_or_reparse(&ameta) || !ameta.file_type().is_dir() {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        format!(
                            "refusing to write under symlink or non-directory ancestor {}",
                            ancestor.display()
                        ),
                    ));
                }
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound => continue,
            Err(err) => return Err(err),
        }
    }
    Ok(())
}

fn ensure_safe_dir_nofollow(dir: &Path) -> io::Result<()> {
    if dir.as_os_str().is_empty() {
        return Ok(());
    }
    let mut to_create: Vec<PathBuf> = Vec::new();
    let mut cur = dir;
    loop {
        match fs::symlink_metadata(cur) {
            Ok(_) => {
                reject_symlink_dir(cur)?;
                break;
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                to_create.push(cur.to_path_buf());
                match cur.parent() {
                    Some(parent) if !parent.as_os_str().is_empty() && parent != cur => {
                        cur = parent;
                    }
                    _ => break,
                }
            }
            Err(err) => return Err(err),
        }
    }
    for sub in to_create.into_iter().rev() {
        match fs::create_dir(&sub) {
            Ok(()) => {}
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {}
            Err(err) => return Err(err),
        }
        reject_symlink_dir(&sub)?;
    }
    reject_symlink_dir(dir)
}

fn write_atomic_nofollow(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if path.as_os_str().is_empty() || path.file_name().is_none() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "output path must name a file",
        ));
    }
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        ensure_safe_dir_nofollow(parent)?;
    }
    check_regular_target_or_missing(path)?;
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let base = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("boot.js");
    let pid = std::process::id();
    let mut opened = None;
    for _ in 0..64u32 {
        let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let tmp = parent.join(format!(".{base}.tmp.{pid}.{seq}"));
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
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(err),
        }
    }
    let Some((tmp, mut file)) = opened else {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!("failed allocating unique temp file for {}", path.display()),
        ));
    };
    let write_res = (|| -> io::Result<()> {
        let meta = file.metadata()?;
        if is_symlink_or_reparse(&meta) || !meta.file_type().is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("temp file {} is not regular", tmp.display()),
            ));
        }
        file.write_all(bytes)?;
        file.sync_all()
    })();
    drop(file);
    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    if let Err(err) = check_regular_target_or_missing(path) {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    if let Err(err) = reject_symlink_dir(parent) {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    if let Err(err) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    Ok(())
}

#[derive(Debug, PartialEq, Eq)]
enum BootCommand {
    Stdout,
    Out(PathBuf),
    Help,
    Version,
}

fn is_invisible_or_format(c: char) -> bool {
    matches!(
        c,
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

const MAX_CLI_ARGS: usize = 64;
const MAX_CLI_ARG_BYTES: usize = 4_096;
const MAX_STDERR_SANITIZE_BYTES: usize = 8 * 1024;
const MAX_STDERR_SCAN_BYTES: usize = MAX_STDERR_SANITIZE_BYTES * 8;
const REDACTED_TAG: &str = "[REDACTED:K-INV-12]";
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
    "Bearer ",
    "-----BEGIN ",
];

fn starts_with_ignore_ascii_case(haystack: &str, needle: &str) -> bool {
    haystack
        .get(..needle.len())
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(needle))
}

fn find_ignore_ascii_case(haystack: &str, needle: &str) -> Option<usize> {
    if needle.is_empty() || needle.len() > haystack.len() {
        return None;
    }
    for (idx, _) in haystack.char_indices() {
        if starts_with_ignore_ascii_case(&haystack[idx..], needle) {
            return Some(idx);
        }
    }
    None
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

fn skip_st_sequence(chars: &mut std::iter::Peekable<std::str::Chars<'_>>, allow_bel: bool) {
    while let Some(next) = chars.next() {
        if (allow_bel && next == '\x07') || next == '\u{009C}' {
            break;
        }
        if next == '\x1b' && chars.peek().copied() == Some('\\') {
            let _ = chars.next();
            break;
        }
    }
}

fn strip_terminal_escapes_inner(raw: &str, preserve_prefix_chars: bool) -> String {
    let mut cleaned = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\x1b' => match chars.peek().copied() {
                Some('[') => {
                    let _ = chars.next();
                    skip_csi_sequence_inner(&mut chars, preserve_prefix_chars);
                }
                Some(']') => {
                    let _ = chars.next();
                    skip_st_sequence(&mut chars, true);
                }
                Some('P' | 'X' | '^' | '_') => {
                    let _ = chars.next();
                    skip_st_sequence(&mut chars, false);
                }
                Some('(' | ')' | '*' | '+' | '#' | '%') => {
                    while let Some(&next) = chars.peek() {
                        if ('!'..='/').contains(&next) {
                            let _ = chars.next();
                        } else {
                            break;
                        }
                    }
                    if !preserve_prefix_chars
                        && let Some(&next) = chars.peek()
                        && ('0'..='~').contains(&next)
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
                skip_st_sequence(&mut chars, true);
            }
            '\u{0090}' | '\u{0098}' | '\u{009E}' | '\u{009F}' => {
                skip_st_sequence(&mut chars, false);
            }
            '\r' => {}
            _ if (c.is_control() && !matches!(c, '\n' | '\t')) || is_invisible_or_format(c) => {}
            _ => cleaned.push(c),
        }
    }
    cleaned
}

fn strip_terminal_escapes(raw: &str) -> String {
    strip_terminal_escapes_inner(raw, false)
}

fn is_bearer_word_boundary(raw: &str, cursor: usize) -> bool {
    cursor == 0
        || !matches!(
            raw.as_bytes()[cursor - 1],
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'_'
        )
}

fn match_secret_prefix(rest: &str, allow_bearer: bool) -> Option<(&'static str, usize)> {
    if allow_bearer && starts_with_ignore_ascii_case(rest, "Bearer") {
        let after = &rest["Bearer".len()..];
        let ws_len = after
            .bytes()
            .take_while(|b| matches!(*b, b' ' | b'\t'))
            .count();
        if ws_len > 0 {
            return Some(("Bearer ", "Bearer".len() + ws_len));
        }
    }
    SECRET_PREFIXES
        .iter()
        .copied()
        .filter(|prefix| *prefix != "Bearer ")
        .find(|prefix| starts_with_ignore_ascii_case(rest, prefix))
        .map(|prefix| (prefix, prefix.len()))
}

fn push_plain_stripped(out: &mut String, chunk: &str) {
    let strict = strip_terminal_escapes(chunk);
    if chunk.contains('\x1b') || chunk.contains('\u{009B}') {
        let soft = strip_terminal_escapes_inner(chunk, true);
        let strict_hits = redact_secrets_impl(&strict, false)
            .matches(REDACTED_TAG)
            .count();
        let soft_hits = redact_secrets_impl(&soft, false)
            .matches(REDACTED_TAG)
            .count();
        if soft_hits > strict_hits {
            out.push_str(&soft);
            return;
        }
    }
    out.push_str(&strict);
}

fn skip_csi_bytes(bytes: &[u8], mut i: usize) -> usize {
    while i < bytes.len() && (b'0'..=b'?').contains(&bytes[i]) {
        i += 1;
    }
    while i < bytes.len() && (b'!'..=b'/').contains(&bytes[i]) {
        i += 1;
    }
    if i < bytes.len() && (b'@'..=b'~').contains(&bytes[i]) {
        i += 1;
    }
    i
}

fn skip_st_bytes(bytes: &[u8], mut i: usize, allow_bel: bool) -> usize {
    while i < bytes.len() {
        if allow_bel && bytes[i] == 0x07 {
            return i + 1;
        }
        if bytes[i] == 0xC2 && bytes.get(i + 1) == Some(&0x9C) {
            return i + 2;
        }
        if bytes[i] == 0x1B && bytes.get(i + 1) == Some(&b'\\') {
            return i + 2;
        }
        i += 1;
    }
    i
}

fn skip_escape_in_secret_token(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    if bytes.first().copied() == Some(0xC2) {
        return match bytes.get(1).copied() {
            Some(0x9B) => Some(skip_csi_bytes(bytes, 2)),
            Some(0x9D) => Some(skip_st_bytes(bytes, 2, true)),
            Some(0x90 | 0x98 | 0x9E | 0x9F) => Some(skip_st_bytes(bytes, 2, false)),
            _ => None,
        };
    }
    if bytes.first().copied() != Some(0x1B) {
        return None;
    }
    let next = match bytes.get(1).copied() {
        Some(b'[') => skip_csi_bytes(bytes, 2),
        Some(b']') => skip_st_bytes(bytes, 2, true),
        Some(b'P' | b'X' | b'^' | b'_') => skip_st_bytes(bytes, 2, false),
        Some(b'(' | b')' | b'*' | b'+' | b'#' | b'%') => {
            let mut i = 2usize;
            while i < bytes.len() && (b'!'..=b'/').contains(&bytes[i]) {
                i += 1;
            }
            if i < bytes.len() && (b'0'..=b'~').contains(&bytes[i]) {
                i += 1;
            }
            i
        }
        Some(b'0'..=b'~') => 2,
        _ => 1,
    };
    Some(next)
}

fn find_secret_token_end(after_prefix: &str) -> usize {
    let mut i = 0usize;
    while i < after_prefix.len() {
        if let Some(esc_len) = skip_escape_in_secret_token(&after_prefix[i..]) {
            i += esc_len;
            continue;
        }
        let Some(ch) = after_prefix[i..].chars().next() else {
            break;
        };
        if ch.is_whitespace()
            || matches!(
                ch,
                ',' | ';' | ')' | ']' | '}' | '\'' | '"' | '\n' | '\r' | '\t'
            )
        {
            return i;
        }
        i += ch.len_utf8();
    }
    after_prefix.len()
}

fn redact_secrets_impl(input: &str, strip_plain: bool) -> String {
    let mut redacted = String::with_capacity(input.len());
    let mut cursor = 0usize;
    while cursor < input.len() {
        let rest = &input[cursor..];
        if let Some((prefix, matched_len)) =
            match_secret_prefix(rest, is_bearer_word_boundary(input, cursor))
        {
            let after_prefix = &rest[matched_len..];
            let skip = if prefix == "-----BEGIN " {
                if let Some(end_idx) = find_ignore_ascii_case(after_prefix, "-----END ") {
                    let tail = &after_prefix[end_idx + "-----END ".len()..];
                    if let Some(close_dashes) = tail.find("-----") {
                        matched_len + end_idx + "-----END ".len() + close_dashes + 5
                    } else {
                        rest.len()
                    }
                } else {
                    rest.len()
                }
            } else if prefix == "Bearer " {
                let mut esc_lead = 0usize;
                while let Some(step) = skip_escape_in_secret_token(&after_prefix[esc_lead..]) {
                    esc_lead += step;
                }
                if matches!(
                    match_secret_prefix(&after_prefix[esc_lead..], true),
                    Some(("Bearer " | "-----BEGIN ", _))
                ) {
                    matched_len + esc_lead
                } else {
                    matched_len + find_secret_token_end(after_prefix)
                }
            } else {
                matched_len + find_secret_token_end(after_prefix)
            };
            redacted.push_str(REDACTED_TAG);
            cursor += skip;
        } else if let Some(ch) = rest.chars().next() {
            if strip_plain {
                let mut next_secret = rest.len();
                let mut pos = ch.len_utf8();
                while pos < rest.len() {
                    if match_secret_prefix(
                        &rest[pos..],
                        is_bearer_word_boundary(input, cursor + pos),
                    )
                    .is_some()
                    {
                        next_secret = pos;
                        break;
                    }
                    let Some(c) = rest[pos..].chars().next() else {
                        break;
                    };
                    pos += c.len_utf8();
                }
                push_plain_stripped(&mut redacted, &rest[..next_secret]);
                cursor += next_secret;
            } else {
                redacted.push(ch);
                cursor += ch.len_utf8();
            }
        } else {
            break;
        }
    }
    redacted
}

fn strip_non_escape_invisibles(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        if is_invisible_or_format(ch) {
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

fn sanitize_terminal_text(raw: &str) -> String {
    let mut scan_end = raw.len().min(MAX_STDERR_SCAN_BYTES);
    while scan_end > 0 && !raw.is_char_boundary(scan_end) {
        scan_end -= 1;
    }
    let mut truncated = raw.len() > scan_end;
    let normalized = strip_non_escape_invisibles(&raw[..scan_end]);
    let pass1 = redact_secrets_impl(&normalized, true);
    let redacted = redact_secrets_impl(&pass1, false);
    let mut out = if redacted.len() > MAX_STDERR_SANITIZE_BYTES {
        truncated = true;
        let mut end = MAX_STDERR_SANITIZE_BYTES;
        while end > 0 && !redacted.is_char_boundary(end) {
            end -= 1;
        }
        redacted[..end].to_owned()
    } else {
        redacted
    };
    if truncated {
        out.push_str(" ... [truncated]");
    }
    out
}

fn collect_cli_args<I: IntoIterator<Item = std::ffi::OsString>>(
    raw: I,
) -> Result<Vec<String>, String> {
    let mut args = Vec::new();
    for item in raw {
        if args.len() >= MAX_CLI_ARGS {
            return Err(format!("Too many CLI arguments (max {MAX_CLI_ARGS})."));
        }
        if item.len() > MAX_CLI_ARG_BYTES {
            return Err(format!(
                "CLI argument exceeds {MAX_CLI_ARG_BYTES} byte limit."
            ));
        }
        let s = item
            .into_string()
            .map_err(|_| "CLI arguments must be valid UTF-8.".to_owned())?;
        args.push(s);
    }
    Ok(args)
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

fn validate_out_path(val: &str) -> Result<PathBuf, String> {
    if val.trim().is_empty()
        || val != val.trim()
        || val.len() > MAX_CLI_ARG_BYTES
        || val.starts_with('-')
        || val.ends_with('/')
        || val.ends_with('\\')
        || (val.contains('/') && val.contains('\\'))
        || val
            .chars()
            .any(|c| c.is_control() || is_invisible_or_format(c))
    {
        return Err("--out requires a valid non-empty file path.".to_owned());
    }
    let path = PathBuf::from(val);
    if path.file_name().is_none()
        || matches!(
            val.rsplit(['/', '\\']).next(),
            None | Some("") | Some(".") | Some("..")
        )
    {
        return Err("--out path must name a file.".to_owned());
    }
    for comp in path.components() {
        if let std::path::Component::Normal(os) = comp {
            let Some(seg) = os.to_str() else {
                return Err("--out path contains a non-UTF-8 path segment.".to_owned());
            };
            if seg.split(['/', '\\']).any(|sub| {
                sub.contains(':')
                    || sub.ends_with('.')
                    || sub.ends_with(' ')
                    || is_windows_reserved_device_name(sub)
            }) {
                return Err(
                    "--out path contains an unsafe Windows device name, ADS colon, or trailing dot/space."
                        .to_owned(),
                );
            }
        }
    }
    Ok(path)
}

fn parse_cli_args(args: &[String]) -> Result<BootCommand, String> {
    if args.len() > MAX_CLI_ARGS {
        return Err(format!("Too many CLI arguments (max {MAX_CLI_ARGS})."));
    }
    if args.is_empty() {
        return Ok(BootCommand::Stdout);
    }
    let mut out: Option<PathBuf> = None;
    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--help" | "-h" => {
                if args.len() > 1 {
                    return Err(format!("Unexpected arguments with '{}'.", args[i]));
                }
                return Ok(BootCommand::Help);
            }
            "--version" | "-V" => {
                if args.len() > 1 {
                    return Err(format!("Unexpected arguments with '{}'.", args[i]));
                }
                return Ok(BootCommand::Version);
            }
            "--out" => {
                if out.is_some() {
                    return Err("Duplicate --out argument.".to_owned());
                }
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err("--out requires a file path.".to_owned());
                };
                out = Some(validate_out_path(val)?);
            }
            other => {
                if let Some(val) = other.strip_prefix("--out=") {
                    if out.is_some() {
                        return Err("Duplicate --out argument.".to_owned());
                    }
                    out = Some(validate_out_path(val)?);
                } else {
                    return Err(format!("Unknown argument '{other}'."));
                }
            }
        }
        i += 1;
    }
    Ok(out.map_or(BootCommand::Stdout, BootCommand::Out))
}

fn main() -> ExitCode {
    let args = match collect_cli_args(env::args_os().skip(1)) {
        Ok(a) => a,
        Err(msg) => {
            eprintln!("ERROR: {}", sanitize_terminal_text(&msg));
            return ExitCode::from(2);
        }
    };
    let cmd = match parse_cli_args(&args) {
        Ok(c) => c,
        Err(msg) => {
            eprintln!("ERROR: {}", sanitize_terminal_text(&msg));
            return ExitCode::FAILURE;
        }
    };
    match cmd {
        BootCommand::Help => {
            println!("Usage: sn-arcade-boot [--out <path>]");
            ExitCode::SUCCESS
        }
        BootCommand::Version => {
            println!("sn-arcade-boot {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        BootCommand::Stdout => {
            print!("{}", sn_arcade::boot::render_boot_js());
            ExitCode::SUCCESS
        }
        BootCommand::Out(path) => {
            let js = sn_arcade::boot::render_boot_js();
            if let Err(err) = write_atomic_nofollow(&path, js.as_bytes()) {
                eprintln!(
                    "ERROR: {}",
                    sanitize_terminal_text(&format!("failed to write {}: {err}", path.display()))
                );
                return ExitCode::FAILURE;
            }
            ExitCode::SUCCESS
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn write_atomic_nofollow_writes_regular_file() -> io::Result<()> {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir =
            std::env::temp_dir().join(format!("sn-arcade-boot-{}-{nanos}", std::process::id()));
        fs::create_dir_all(&dir)?;
        let out = dir.join("boot.js");
        write_atomic_nofollow(&out, b"// ok\n")?;
        assert_eq!(fs::read(&out)?, b"// ok\n");
        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn write_atomic_nofollow_rejects_symlink_target() -> io::Result<()> {
        use std::os::unix::fs::symlink;

        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir =
            std::env::temp_dir().join(format!("sn-arcade-sym-{}-{nanos}", std::process::id()));
        fs::create_dir_all(&dir)?;
        let victim = dir.join("victim.js");
        fs::write(&victim, "keep")?;
        let link = dir.join("boot.js");
        symlink(&victim, &link)?;
        assert!(write_atomic_nofollow(&link, b"overwrite").is_err());
        assert_eq!(fs::read_to_string(&victim)?, "keep");
        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn write_atomic_nofollow_rejects_nested_symlink_ancestor() -> io::Result<()> {
        use std::os::unix::fs::symlink;

        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir =
            std::env::temp_dir().join(format!("sn-arcade-anc-{}-{nanos}", std::process::id()));
        let outside = dir.join("outside");
        let link = dir.join("out_link");
        fs::create_dir_all(&outside)?;
        symlink(&outside, &link)?;
        let nested = link.join("nested").join("boot.js");
        assert!(write_atomic_nofollow(&nested, b"escape").is_err());
        assert!(!outside.join("nested").exists());
        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn cli_rejects_unknown_duplicate_flag_and_invisible_args() {
        let mk = |xs: &[&str]| xs.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert_eq!(parse_cli_args(&mk(&[])), Ok(BootCommand::Stdout));
        assert_eq!(parse_cli_args(&mk(&["--help"])), Ok(BootCommand::Help));
        assert_eq!(
            parse_cli_args(&mk(&["--version"])),
            Ok(BootCommand::Version)
        );
        assert_eq!(
            parse_cli_args(&mk(&["--out", "target/boot.js"])),
            Ok(BootCommand::Out(PathBuf::from("target/boot.js")))
        );
        assert_eq!(
            parse_cli_args(&mk(&["--out=target/boot.js"])),
            Ok(BootCommand::Out(PathBuf::from("target/boot.js")))
        );
        for bad in [
            mk(&["--bogus"]),
            mk(&["--out"]),
            mk(&["--out", ""]),
            mk(&["--out", "   "]),
            mk(&["--out", "--other"]),
            mk(&["--out", "a.js", "--out", "b.js"]),
            mk(&["--out", "a.js", "--extra"]),
            mk(&["--help", "--out", "a.js"]),
            mk(&["--out", "a\0.js"]),
            mk(&["--out", "a\u{202E}.js"]),
            mk(&["--out", "a\u{3164}.js"]),
        ] {
            assert!(parse_cli_args(&bad).is_err(), "expected error for {bad:?}");
        }
    }

    #[test]
    fn cli_enforces_bounds_non_utf8_and_sanitizes_escape_split_stderr() {
        let too_many: Vec<std::ffi::OsString> = (0..=MAX_CLI_ARGS)
            .map(|i| std::ffi::OsString::from(format!("arg{i}")))
            .collect();
        assert!(collect_cli_args(too_many).is_err());

        #[cfg(unix)]
        {
            use std::ffi::OsString;
            use std::os::unix::ffi::OsStringExt as _;

            let non_utf8 = vec![OsString::from_vec(vec![0xFF, 0xFE])];
            assert!(collect_cli_args(non_utf8).is_err());
        }

        let oversized = "a".repeat(MAX_CLI_ARG_BYTES + 1);
        assert!(collect_cli_args(vec![std::ffi::OsString::from(&oversized)]).is_err());
        assert!(validate_out_path(&oversized).is_err());
        assert!(validate_out_path("dir/").is_err());
        assert!(validate_out_path("..").is_err());
        assert!(validate_out_path("a\u{FFF9}.js").is_err());
        for bad in [
            "CON",
            "CONIN$",
            "CONOUT$.js",
            "COM0",
            "LPT0",
            "con .js",
            "dir/aux.js",
            "out.js:stream",
            "dir/boot.js.",
            "dir/boot.js ",
        ] {
            assert!(
                validate_out_path(bad).is_err(),
                "expected validate_out_path to reject {bad:?}"
            );
        }

        let raw = "a\x1b[31m\x1b]0;t\x07\u{009B}2J\u{009D}0;c1\u{009C}\r\n\t\u{202E}SRX-PQC-\x1b[31mSK1:s1 SRX-PQC-\u{009B}31mSK1:s2 SRX-PQC-\rSK1:s3 Bea\rrer tok_jwt -----BEGIN PRIVATE KEY-----\nMIIE\n-----END PRIVATE KEY-----";
        let clean = sanitize_terminal_text(raw);
        assert!(clean.contains('\n'));
        assert!(clean.contains('\t'));
        assert!(clean.contains(REDACTED_TAG));
        for forbidden in [
            "\x1b", "\u{009B}", "\u{009D}", "\u{009C}", "\r", "\u{202E}", "s1", "s2", "s3",
            "tok_jwt", "MIIE",
        ] {
            assert!(
                !clean.contains(forbidden),
                "leaked {forbidden:?} in {clean:?}"
            );
        }

        let long_utf8 = "é".repeat(MAX_STDERR_SANITIZE_BYTES);
        let trunc = sanitize_terminal_text(&long_utf8);
        assert!(trunc.ends_with(" ... [truncated]"));
        assert!(trunc.len() <= MAX_STDERR_SANITIZE_BYTES + " ... [truncated]".len());
    }

    #[test]
    fn sanitize_terminal_text_redacts_multi_space_tab_and_lowercase_bearer() {
        for (sample, secret) in [
            ("Bearer  tok_two_spaces", "tok_two_spaces"),
            ("Bearer\ttok_tab", "tok_tab"),
            ("bearer \t tok_mixed", "tok_mixed"),
        ] {
            let clean = sanitize_terminal_text(sample);
            assert!(clean.contains(REDACTED_TAG), "missing tag in {clean:?}");
            assert!(!clean.contains(secret), "leaked {secret:?} in {clean:?}");
        }
    }

    #[test]
    fn write_atomic_nofollow_rejects_empty_and_dot_paths() {
        assert!(write_atomic_nofollow(Path::new(""), b"x").is_err());
        assert!(write_atomic_nofollow(Path::new("."), b"x").is_err());
    }

    #[cfg(unix)]
    #[test]
    fn write_atomic_nofollow_rejects_existing_dir_under_symlink_ancestor() -> io::Result<()> {
        use std::os::unix::fs::symlink;

        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir =
            std::env::temp_dir().join(format!("sn-arcade-exanc-{}-{nanos}", std::process::id()));
        let outside = dir.join("outside");
        let existing_sub = outside.join("existing_sub");
        let link = dir.join("out_link");
        fs::create_dir_all(&existing_sub)?;
        symlink(&outside, &link)?;

        let existing_target = link.join("existing_sub").join("boot.js");
        assert!(write_atomic_nofollow(&existing_target, b"escape").is_err());
        assert!(!existing_sub.join("boot.js").exists());

        let nested_target = link.join("existing_sub").join("new_sub").join("boot.js");
        assert!(write_atomic_nofollow(&nested_target, b"escape").is_err());
        assert!(!existing_sub.join("new_sub").exists());

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn sanitize_terminal_text_handles_malformed_csi_nf_bare_esc_and_prefix_clipping() {
        assert_eq!(
            strip_terminal_escapes("\x1b(B\x1b#8\x1b%G\x1b\n\x1b ok\x1b\x1b[31m!"),
            "\n ok!"
        );
        assert_eq!(
            sanitize_terminal_text("\x1b[31\nsk_live_csi_newline"),
            "\n[REDACTED:K-INV-12]"
        );
        assert_eq!(
            sanitize_terminal_text("\u{009B}31 sk_live_c1_space"),
            " [REDACTED:K-INV-12]"
        );
        assert_eq!(
            sanitize_terminal_text("SRX-PQC-\x1b(BSK1:nf_secret"),
            "[REDACTED:K-INV-12]"
        );
        assert_eq!(
            sanitize_terminal_text("\x1b\nsk_live_bare_esc"),
            "\n[REDACTED:K-INV-12]"
        );
        assert_eq!(
            sanitize_terminal_text("\u{009B}SRX-PQC-SK1:csi_canary"),
            "[REDACTED:K-INV-12]"
        );
        assert_eq!(
            sanitize_terminal_text("\x1b[AKIA1234567890ABCDEF"),
            "[REDACTED:K-INV-12]"
        );
        assert_eq!(
            sanitize_terminal_text("\x1bSRX-PQC-SK1:esc_canary"),
            "[REDACTED:K-INV-12]"
        );
        assert_eq!(
            sanitize_terminal_text("a\u{009B}SRX-PQC-SK1:tok1 ghp_\x1b[31mtok2"),
            "a[REDACTED:K-INV-12] [REDACTED:K-INV-12]"
        );
        assert_eq!(
            sanitize_terminal_text("auth_bearer Bearer secret_jwt"),
            "auth_bearer [REDACTED:K-INV-12]"
        );
        assert_eq!(
            sanitize_terminal_text("tok_cli_bearer Bearer  multi_tok"),
            "tok_cli_bearer [REDACTED:K-INV-12]"
        );
        assert_eq!(
            sanitize_terminal_text("\x1b[Bearer tok_csi"),
            "[REDACTED:K-INV-12]"
        );
        assert_eq!(
            sanitize_terminal_text("\x1b[31mBearer tok_sgr"),
            "[REDACTED:K-INV-12]"
        );
        assert_eq!(
            sanitize_terminal_text("hdr=Bearer tok_eq"),
            "hdr=[REDACTED:K-INV-12]"
        );
        for (sample, leak) in [
            ("Authorization: Bearer Bearer real_secret", "real_secret"),
            (
                "Authorization: Bearer -----BEGIN PRIVATE KEY-----\nMIIE\n-----END PRIVATE KEY-----",
                "MIIE",
            ),
        ] {
            let out = sanitize_terminal_text(sample);
            assert!(
                !out.contains(leak) && out.contains("[REDACTED:K-INV-12]"),
                "leaked {leak:?} in {out:?}"
            );
        }
    }

    #[test]
    fn sanitize_terminal_text_closes_esc_osc_dcs_apc_invisible_secret_bypasses() {
        assert_eq!(
            sanitize_terminal_text("\x1b[31merr \x1bSRX-PQC-\u{200B}SK1:esc_inv_canary"),
            "err [REDACTED:K-INV-12]"
        );
        assert_eq!(
            sanitize_terminal_text("\x1b[31merr \x1b(BSRX-PQC-\u{200B}SK1:nf_inv_canary"),
            "err [REDACTED:K-INV-12]"
        );
        for sample in [
            "SRX-PQC-\x1b]0;SK1:unterminated_osc_canary",
            "\x1b_SRX-PQC-\x1b[31mSK1:apc_canary\x1b\\",
            "gh\x1bPp_dcs_canary",
        ] {
            let out = sanitize_terminal_text(sample);
            assert!(
                !out.contains("canary"),
                "leaked canary for {sample:?}: {out:?}"
            );
        }
        for sample in [
            "\x1b]0;sk_\u{200B}live_osc_canary\x07",
            "\u{009D}0;Bearer\u{200B} c1_osc_bearer_canary\u{009C}",
            "\u{009F}sk_\u{3164}live_c1_apc_canary\u{009C}",
        ] {
            let out = sanitize_terminal_text(sample);
            assert!(
                !out.contains("canary") && out.contains("[REDACTED:K-INV-12]"),
                "failed to redact {sample:?}: {out:?}"
            );
        }
        for sample in [
            "sk\x1b[31m_\x1blive_bare_esc_canary",
            "sk\x1b[31m_\x1b[live_bare_csi_canary",
            "sk\x1b[31m_\u{009B}live_c1_csi_canary",
            "-----be\x1b[31mg\x1bin private key-----pem_canary",
            "SRX-PQC-\x1b[31m\x1bSK1:bare_esc_canary",
        ] {
            let out = sanitize_terminal_text(sample);
            assert!(
                !out.contains("canary") && out.contains("[REDACTED:K-INV-12]"),
                "failed to redact bare ESC/CSI split {sample:?}: {out:?}"
            );
        }
        assert_eq!(strip_terminal_escapes("\x1b[31mclean\x1b[0m"), "clean");
    }

    #[test]
    fn closes_embedded_escape_and_escaped_chained_bearer_bypasses() {
        for (raw, expected) in [
            ("err: ghp_abc\x1b[31;1mdef999", "err: [REDACTED:K-INV-12]"),
            (
                "err: ghp_abc\u{009B}31;1mdef999",
                "err: [REDACTED:K-INV-12]",
            ),
            (
                "err: Bearer \x1b[31;1mtok_xyz888",
                "err: [REDACTED:K-INV-12]",
            ),
            (
                "err: Bearer \u{009B}31;1mtok_xyz888",
                "err: [REDACTED:K-INV-12]",
            ),
            (
                "err: ghp_abc\x1b]0;title\x07def999",
                "err: [REDACTED:K-INV-12]",
            ),
            (
                "err: ghp_abc\u{009D}0;title\u{009C}def999",
                "err: [REDACTED:K-INV-12]",
            ),
            ("err: ghp_abc\x1b)0def999", "err: [REDACTED:K-INV-12]"),
            (
                "err: ghp_abc\x1b[31;1mdef999; tail",
                "err: [REDACTED:K-INV-12]; tail",
            ),
            ("err: ghp_abc\x1b[31 next", "err: [REDACTED:K-INV-12] next"),
            ("\u{009B}31 sk_live_c1_space", " [REDACTED:K-INV-12]"),
        ] {
            assert_eq!(
                sanitize_terminal_text(raw),
                expected,
                "mismatch for {raw:?}"
            );
        }

        for (sample, leak) in [
            (
                "Authorization: Bearer \x1b[31;1mBearer real_secret",
                "real_secret",
            ),
            (
                "Authorization: Bearer \x1b[31;1m-----BEGIN PRIVATE KEY-----\nMIIE\n-----END PRIVATE KEY-----",
                "MIIE",
            ),
        ] {
            let out = sanitize_terminal_text(sample);
            assert!(
                out.contains("[REDACTED:K-INV-12]") && !out.contains(leak),
                "leaked {leak:?} in {out:?}"
            );
        }
    }

    #[test]
    fn validate_out_path_rejects_untrimmed_mixed_separator_reserved_and_ads() {
        for bad in [
            " out.c",
            "out.c ",
            r"dir\CON",
            r"dir\COM0",
            r"dir\out.\leaf",
            r"dir\sub \leaf",
            r"dir\out:ads",
            r"dir/sub\boot.js",
            ".",
            "..",
            "dir/.",
            "dir/..",
            r"dir\.",
            r"dir\..",
        ] {
            assert!(
                validate_out_path(bad).is_err(),
                "expected rejection for {bad:?}"
            );
        }
    }

    #[test]
    fn closes_nf_escape_final_byte_swallowing_bypasses() {
        for sample in [
            "\x1b(sk_\x1b[31mlive_nf_secret",
            "\x1b(SRX-PQC-\x1b[31mSK1:nf_secret",
            "gh\x1b)0p_nf_mid",
        ] {
            assert_eq!(
                sanitize_terminal_text(sample),
                "[REDACTED:K-INV-12]",
                "mismatch for {sample:?}"
            );
        }
        assert!(
            !sanitize_terminal_text("\x1b]0;\x1b(sk_\x1b[31mlive_osc_nf_secret\x07")
                .contains("nf_")
        );
        assert_eq!(
            sanitize_terminal_text("plain \x1b(Btext\x1b[0m"),
            "plain text"
        );
    }
}
