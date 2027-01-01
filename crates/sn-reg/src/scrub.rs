//! Local `K-INV-12` secret detector and redactor matching `srx-sn` (`ADR-0009`).

const SECRET_DIAGNOSTIC_PREFIXES: &[&str] = &[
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

fn find_bearer_prefix(haystack: &str) -> Option<(usize, usize)> {
    let bytes = haystack.as_bytes();
    if bytes.len() < 7 {
        return None;
    }
    for i in 0..=bytes.len() - 7 {
        if i > 0
            && matches!(
                bytes[i - 1],
                b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'_'
            )
        {
            continue;
        }
        if bytes[i..i + 6].eq_ignore_ascii_case(b"bearer") && matches!(bytes[i + 6], b' ' | b'\t') {
            let mut end = i + 7;
            while matches!(bytes.get(end), Some(b' ' | b'\t')) {
                end += 1;
            }
            return Some((i, end - i));
        }
    }
    None
}

fn check_plain_no_secret_patterns(text: &str) -> Result<(), String> {
    if find_bearer_prefix(text).is_some() {
        return Err(
            "K-INV-12 scrub rejected diagnostic containing secret prefix 'Bearer '.".to_owned(),
        );
    }
    for prefix in SECRET_DIAGNOSTIC_PREFIXES {
        if *prefix != "Bearer " && find_prefix_match(text, prefix).is_some() {
            return Err(format!(
                "K-INV-12 scrub rejected diagnostic containing secret prefix '{prefix}'."
            ));
        }
    }
    Ok(())
}

/// Rejects text containing any `K-INV-12` secret prefix (including escape-split,
/// OSC/DCS/APC-wrapped, and invisible-char-split sequences).
pub fn check_no_secret_patterns(text: &str) -> Result<(), String> {
    check_plain_no_secret_patterns(text)?;
    if text
        .chars()
        .any(|c| (c.is_control() && !matches!(c, '\n' | '\t')) || crate::is_disallowed_invisible(c))
    {
        let stripped = strip_terminal_escapes(text);
        check_plain_no_secret_patterns(&stripped)?;
        let soft_stripped = strip_terminal_escapes_inner(text, true);
        check_plain_no_secret_patterns(&soft_stripped)?;
        let preserved = strip_escapes_preserve_body(text);
        check_plain_no_secret_patterns(&preserved)?;
        let soft_preserved = strip_escapes_preserve_body_inner(text, true);
        check_plain_no_secret_patterns(&soft_preserved)?;
        let controls_stripped = strip_controls_and_invisibles(text);
        check_plain_no_secret_patterns(&controls_stripped)?;
    }
    Ok(())
}

fn push_plain(out: &mut String, chunk: &str, strip_plain: bool) {
    if strip_plain {
        let strict = strip_terminal_escapes(chunk);
        if chunk.contains('\x1b') || chunk.contains('\u{009B}') {
            let soft = strip_terminal_escapes_inner(chunk, true);
            let strict_hits = redact_secret_spans(&strict)
                .matches("[REDACTED:K-INV-12]")
                .count();
            let soft_hits = redact_secret_spans(&soft)
                .matches("[REDACTED:K-INV-12]")
                .count();
            if soft_hits > strict_hits {
                out.push_str(&soft);
                return;
            }
        }
        out.push_str(&strict);
    } else {
        out.push_str(chunk);
    }
}

fn find_ascii_case_insensitive(haystack: &str, needle: &str) -> Option<usize> {
    let n = needle.as_bytes();
    if n.is_empty() {
        return Some(0);
    }
    haystack
        .as_bytes()
        .windows(n.len())
        .position(|w| w.eq_ignore_ascii_case(n))
}

fn find_prefix_match(haystack: &str, prefix: &str) -> Option<usize> {
    if matches!(
        prefix,
        "-----BEGIN " | "SRX-PQC-SK1:" | "SRX-PQC-WRAP1:" | "SRX-SECRET:"
    ) {
        find_ascii_case_insensitive(haystack, prefix)
    } else {
        haystack.find(prefix)
    }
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
        if ch.is_whitespace() || matches!(ch, '\'' | '"' | ',' | ';' | ')' | ']' | '}') {
            return i;
        }
        i += ch.len_utf8();
    }
    after_prefix.len()
}

fn redact_secret_spans_impl(raw: &str, strip_plain: bool) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut next_match: Vec<Option<usize>> = SECRET_DIAGNOSTIC_PREFIXES
        .iter()
        .map(|prefix| {
            if *prefix == "Bearer " {
                None
            } else {
                find_prefix_match(raw, prefix)
            }
        })
        .collect();
    let mut next_bearer: Option<(usize, usize)> = find_bearer_prefix(raw);
    let mut cursor = 0usize;
    while cursor < raw.len() {
        let rest = &raw[cursor..];
        let mut earliest: Option<(usize, &str, usize)> = None;
        for (slot, prefix) in next_match.iter_mut().zip(SECRET_DIAGNOSTIC_PREFIXES) {
            if *prefix == "Bearer " {
                continue;
            }
            if let Some(pos) = *slot
                && pos < cursor
            {
                *slot = find_prefix_match(rest, prefix).map(|rel| cursor + rel);
            }
            if let Some(pos) = *slot {
                match earliest {
                    None => earliest = Some((pos, prefix, prefix.len())),
                    Some((best, _, _)) if pos < best => {
                        earliest = Some((pos, prefix, prefix.len()))
                    }
                    _ => {}
                }
            }
        }
        if let Some((pos, _)) = next_bearer
            && pos < cursor
        {
            next_bearer = find_bearer_prefix(rest).map(|(rel, len)| (cursor + rel, len));
        }
        if let Some((pos, len)) = next_bearer {
            match earliest {
                None => earliest = Some((pos, "Bearer ", len)),
                Some((best, _, _)) if pos < best => earliest = Some((pos, "Bearer ", len)),
                _ => {}
            }
        }
        let Some((abs_start, prefix, prefix_len)) = earliest else {
            push_plain(&mut out, rest, strip_plain);
            break;
        };
        let rel_start = abs_start - cursor;
        push_plain(&mut out, &rest[..rel_start], strip_plain);
        let after_prefix = &rest[rel_start + prefix_len..];
        let span_end_rel = if prefix == "-----BEGIN " {
            if let Some(end_marker) = find_ascii_case_insensitive(after_prefix, "-----END ") {
                let tail = &after_prefix[end_marker + "-----END ".len()..];
                if let Some(close_dashes) = tail.find("-----") {
                    rel_start
                        + prefix_len
                        + end_marker
                        + "-----END ".len()
                        + close_dashes
                        + "-----".len()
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
            let after_lead = &after_prefix[esc_lead..];
            if find_bearer_prefix(after_lead).is_some_and(|(p, _)| p == 0)
                || find_ascii_case_insensitive(after_lead, "-----BEGIN ") == Some(0)
            {
                rel_start + prefix_len + esc_lead
            } else {
                rel_start + prefix_len + find_secret_token_end(after_prefix)
            }
        } else {
            rel_start + prefix_len + find_secret_token_end(after_prefix)
        };
        out.push_str("[REDACTED:K-INV-12]");
        cursor += span_end_rel;
    }
    out
}

/// Replaces `K-INV-12` secret spans in `raw` with `"[REDACTED:K-INV-12]"` in linear time.
pub fn redact_secret_spans(raw: &str) -> String {
    redact_secret_spans_impl(raw, false)
}

/// Strips invisible format characters and non-escape C0 controls (preserving `\x1b`,
/// `\x07`, C1 controls, `\n`, and `\t`) so secrets split by invisibles or `\0`/`\r` are
/// matched before terminal escape sequences are stripped.
fn strip_non_escape_invisibles(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        if crate::is_disallowed_invisible(ch) {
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

/// Redacts direct and escape/invisible-split `K-INV-12` secrets while stripping terminal escapes.
pub fn scrub_and_strip_terminal_escapes(raw: &str) -> String {
    let normalized = strip_non_escape_invisibles(raw);
    let first = redact_secret_spans_impl(&normalized, true);
    redact_secret_spans_impl(&first, false)
}

/// Scrubs direct and escape/invisible-char-split `K-INV-12` secret spans from diagnostic text.
pub fn scrub_secret_text(raw: &str) -> String {
    let direct = redact_secret_spans(raw);
    if direct
        .chars()
        .any(|c| (c.is_control() && !matches!(c, '\n' | '\t')) || crate::is_disallowed_invisible(c))
    {
        let base_hits = direct.matches("[REDACTED:K-INV-12]").count();
        let mut best: Option<(usize, String)> = None;
        for candidate in [
            strip_terminal_escapes(&direct),
            strip_terminal_escapes_inner(&direct, true),
            strip_escapes_preserve_body(&direct),
            strip_escapes_preserve_body_inner(&direct, true),
            strip_controls_and_invisibles(&direct),
        ] {
            let redacted = redact_secret_spans(&candidate);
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

/// Strips escape introducers, CSI/`nF` sequences, OSC parameter prefixes, ST terminators,
/// disallowed controls, and invisible scalars without swallowing OSC/DCS/APC/PM/SOS bodies.
fn strip_escapes_preserve_body_inner(raw: &str, preserve_prefix_chars: bool) -> String {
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
            _ if (ch.is_control() && !matches!(ch, '\n' | '\t'))
                || crate::is_disallowed_invisible(ch) => {}
            _ => cleaned.push(ch),
        }
    }
    cleaned
}

fn strip_escapes_preserve_body(raw: &str) -> String {
    strip_escapes_preserve_body_inner(raw, false)
}

/// Strips only `\r`, disallowed controls, and invisible characters without consuming
/// any printable character following an escape introducer.
fn strip_controls_and_invisibles(raw: &str) -> String {
    let mut cleaned = String::with_capacity(raw.len());
    for ch in raw.chars() {
        if ch == '\r'
            || (ch.is_control() && !matches!(ch, '\n' | '\t'))
            || crate::is_disallowed_invisible(ch)
        {
            continue;
        }
        cleaned.push(ch);
    }
    cleaned
}

fn strip_terminal_escapes_inner(raw: &str, preserve_prefix_chars: bool) -> String {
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
                    skip_st_sequence(&mut chars, true);
                }
                Some('P' | 'X' | '^' | '_') => {
                    let _ = chars.next();
                    skip_st_sequence(&mut chars, false);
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
                skip_st_sequence(&mut chars, true);
            }
            '\u{0090}' | '\u{0098}' | '\u{009E}' | '\u{009F}' => {
                skip_st_sequence(&mut chars, false);
            }
            '\r' => {}
            _ if (ch.is_control() && !matches!(ch, '\n' | '\t'))
                || crate::is_disallowed_invisible(ch) => {}
            _ => cleaned.push(ch),
        }
    }
    cleaned
}

/// Strips 7-bit ANSI and 8-bit C1 terminal escape sequences, `\r`, disallowed controls,
/// and invisible/BiDi/format characters while preserving `\n` and `\t`.
pub fn strip_terminal_escapes(raw: &str) -> String {
    strip_terminal_escapes_inner(raw, false)
}

/// Strips ANSI/C1 escapes, disallowed controls/invisible chars, scrubs secrets, and caps UTF-8 length.
pub(crate) fn sanitize_error_output(raw: &str, max_bytes: usize) -> String {
    let scrubbed = scrub_and_strip_terminal_escapes(raw);
    let trimmed = scrubbed.trim();
    if trimmed.len() <= max_bytes {
        return trimmed.to_owned();
    }
    let mut end = 0usize;
    for (idx, ch) in trimmed.char_indices() {
        let next = idx + ch.len_utf8();
        if next > max_bytes {
            break;
        }
        end = next;
    }
    let mut out = trimmed[..end].to_owned();
    out.push_str("...");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catches_hangul_filler_and_mongolian_vowel_separator_secrets() {
        assert!(check_no_secret_patterns("ghp_\u{3164}1234567890abcdef").is_err());
        assert!(check_no_secret_patterns("sk_\u{180E}live_secret").is_err());
        assert_eq!(
            scrub_secret_text("k=ghp_\u{3164}1234567890abcdef"),
            "k=[REDACTED:K-INV-12]"
        );
        assert_eq!(
            scrub_secret_text("k=sk_\u{180E}live_secret"),
            "k=[REDACTED:K-INV-12]"
        );
    }

    #[test]
    fn sanitize_error_output_strips_ansi_scrubs_and_truncates_utf8_safely() {
        let raw = " \x1b[31merr\x1b]0;title\x07\x1bPignored\x1b\\ \u{3164}\u{202E}SRX-PQC-SK1:canary99 \u{00E9}\u{00E9}\u{00E9} ";
        let out = sanitize_error_output(raw, 4096);
        assert!(!out.contains('\x1b'));
        assert!(!out.contains('\u{3164}'));
        assert!(!out.contains('\u{202E}'));
        assert!(!out.contains("canary99"));
        assert!(out.contains("err"));
        assert!(out.contains("[REDACTED:K-INV-12]"));

        let multi = "a\u{00E9}\u{00E9}\u{00E9}";
        let trunc = sanitize_error_output(multi, 4);
        assert_eq!(trunc, "a\u{00E9}...");
    }

    #[test]
    fn sanitize_error_output_blocks_c1_escapes_and_escape_split_secrets() {
        let raw = "\u{009B}31m\u{009D}0;title\u{009C}SRX-PQC-\x1b[31mSK1:secretA SRX-PQC-\u{009B}31mSK1:secretB";
        let out = sanitize_error_output(raw, 4096);
        assert!(!out.contains('\u{009B}'));
        assert!(!out.contains('\u{009D}'));
        assert!(!out.contains('\u{009C}'));
        assert!(!out.contains("title"));
        assert!(!out.contains("secretA"));
        assert!(!out.contains("secretB"));
        assert!(out.contains("[REDACTED:K-INV-12]"));
    }

    #[test]
    fn check_no_secret_patterns_rejects_escape_split_srx_secret_and_bearer() {
        for sample in [
            "SRX-PQC-\x1b[31mSK1:ansi_split",
            "SRX-PQC-\u{009B}31mSK1:c1_split",
            "SRX-PQC-\rSK1:cr_split",
            "SRX-SEC\x1b]0;t\x07RET:osc_split",
            "Authorization: Bea\x1b[31mrer reg_bearer_tok",
        ] {
            assert!(
                check_no_secret_patterns(sample).is_err(),
                "expected rejection for {sample:?}"
            );
        }

        let out = sanitize_error_output(
            "err SRX-SECRET:reg_secret_val hdr=Bearer reg_bearer_val",
            4096,
        );
        assert!(!out.contains("reg_secret_val"));
        assert!(!out.contains("reg_bearer_val"));
        assert_eq!(out, "err [REDACTED:K-INV-12] hdr=[REDACTED:K-INV-12]");
    }

    #[test]
    fn scrub_secret_text_redacts_ansi_c1_cr_and_nul_split_secrets() {
        for sample in [
            "SRX-PQC-\x1b[31mSK1:ansi_tok",
            "SRX-PQC-\u{009B}31mSK1:c1_tok",
            "gh\rp_cr_tok",
            "sk_live\0_nul_tok",
        ] {
            let scrubbed = scrub_secret_text(sample);
            assert_eq!(
                scrubbed, "[REDACTED:K-INV-12]",
                "expected redaction for {sample:?}"
            );
        }
        assert_eq!(
            scrub_secret_text("auth_bearer Bearer secret_jwt"),
            "auth_bearer [REDACTED:K-INV-12]"
        );
        assert_eq!(
            scrub_secret_text("tok_cli_bearer Bearer  multi_tok"),
            "tok_cli_bearer [REDACTED:K-INV-12]"
        );
        assert_eq!(
            scrub_secret_text("hdr=Bearer tok_eq"),
            "hdr=[REDACTED:K-INV-12]"
        );
        for sample in [
            "Bearer  reg_sp",
            "Bearer\treg_tab",
            "bearer \t reg_mix",
            "Bea\x1b[31mrer\treg_esc_tab",
        ] {
            assert!(
                check_no_secret_patterns(sample).is_err(),
                "expected rejection for {sample:?}"
            );
            assert_eq!(
                scrub_secret_text(sample),
                "[REDACTED:K-INV-12]",
                "expected redaction for {sample:?}"
            );
        }
    }

    #[test]
    fn scrub_handles_malformed_csi_nf_bare_esc_and_cf_split_secrets() {
        assert_eq!(
            strip_terminal_escapes("\x1b(B\x1b#8\x1b%G\x1b\n\x1b ok\x1b\x1b[31m!"),
            "\n ok!"
        );
        assert_eq!(
            strip_terminal_escapes(
                "a\u{0600}b\u{06DD}c\u{070F}d\u{0890}e\u{08E2}f\u{180B}g\u{1BCA0}h\u{1D173}i"
            ),
            "abcdefghi"
        );
        assert_eq!(
            sanitize_error_output("\x1b[31\nsk_live_csi_newline", 4096),
            "[REDACTED:K-INV-12]"
        );
        assert_eq!(
            sanitize_error_output("\u{009B}31 sk_live_c1_space", 4096),
            "[REDACTED:K-INV-12]"
        );
        assert_eq!(
            sanitize_error_output("\x1b\nsk_live_bare_esc", 4096),
            "[REDACTED:K-INV-12]"
        );
        for sample in [
            "SRX-PQC-\x1b(BSK1:nf_secret",
            "sk_\u{180B}live_mvs",
            "ghp_\u{1BCA0}shorthand",
        ] {
            assert!(
                check_no_secret_patterns(sample).is_err(),
                "expected rejection for {sample:?}"
            );
            assert_eq!(
                scrub_secret_text(sample),
                "[REDACTED:K-INV-12]",
                "expected redaction for {sample:?}"
            );
        }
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
            scrub_and_strip_terminal_escapes("a\u{009B}SRX-PQC-SK1:tok1 ghp_\x1b[31mtok2"),
            "a[REDACTED:K-INV-12] [REDACTED:K-INV-12]"
        );
        for sample in [
            "\u{009B}SRX-PQC-SK1:csi_canary",
            "\x1b[AKIA1234567890ABCDEF",
            "\x1bSRX-PQC-SK1:esc_canary",
            "\x1b[31\nsk_live_csi_newline",
        ] {
            assert_eq!(
                sanitize_error_output(sample, 4096),
                "[REDACTED:K-INV-12]",
                "expected redaction for {sample:?}"
            );
        }
        assert_eq!(
            sanitize_error_output("a\u{009B}SRX-PQC-SK1:tok1 ghp_\x1b[31mtok2", 4096),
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
        for (sample, leak) in [
            ("Authorization: Bearer Bearer real_secret", "real_secret"),
            (
                "Authorization: Bearer -----BEGIN PRIVATE KEY-----\nMIIE\n-----END PRIVATE KEY-----",
                "MIIE",
            ),
            (
                "-----begin private key-----\nLOWER_CANARY\n-----end private key----- tail",
                "LOWER_CANARY",
            ),
            (
                "Authorization: Bearer -----BeGiN OPENSSH PRIVATE KEY-----\nCHAIN_CANARY\n-----EnD OPENSSH PRIVATE KEY-----",
                "CHAIN_CANARY",
            ),
        ] {
            let s1 = scrub_secret_text(sample);
            assert!(
                !s1.contains(leak) && s1.contains("[REDACTED:K-INV-12]"),
                "scrub_secret_text leaked {leak:?} in {s1:?}"
            );
            let s2 = scrub_and_strip_terminal_escapes(sample);
            assert!(
                !s2.contains(leak) && s2.contains("[REDACTED:K-INV-12]"),
                "scrub_and_strip_terminal_escapes leaked {leak:?} in {s2:?}"
            );
        }
        assert_eq!(
            scrub_secret_text(
                "pre -----begin private key-----\nSECRET\n-----end private key----- post"
            ),
            "pre [REDACTED:K-INV-12] post"
        );
        assert!(check_no_secret_patterns("-----begin private key-----").is_err());
        assert!(check_no_secret_patterns("-----be\x1b[31mgin private key-----").is_err());
    }

    #[test]
    fn closes_osc_dcs_apc_escape_swallow_and_esc_invisible_secret_bypasses() {
        for sample in [
            "SRX-PQC-\x1b]0;SK1:unterminated_osc_canary",
            "\x1b]0;sk_\u{200B}live_osc_canary\x07",
            "\x1b_SRX-PQC-\x1b[31mSK1:apc_canary\x1b\\",
            "gh\x1bPp_dcs_canary",
            "\u{009D}0;Bearer\u{200B} c1_osc_bearer_canary\u{009C}",
            "\u{009F}sk_\u{3164}live_c1_apc_canary\u{009C}",
            "\x1bSRX-PQC-\u{200B}SK1:esc_inv_canary",
        ] {
            assert!(
                check_no_secret_patterns(sample).is_err(),
                "check_no_secret_patterns missed {sample:?}"
            );
            let scrubbed = scrub_secret_text(sample);
            assert!(
                !scrubbed.contains("canary") && scrubbed.contains("[REDACTED:K-INV-12]"),
                "scrub_secret_text leaked for {sample:?}: {scrubbed:?}"
            );
            let stripped = scrub_and_strip_terminal_escapes(sample);
            assert!(
                !stripped.contains("canary"),
                "scrub_and_strip_terminal_escapes leaked for {sample:?}: {stripped:?}"
            );
        }
        assert_eq!(
            scrub_and_strip_terminal_escapes("\x1b[31merr \x1bSRX-PQC-\u{200B}SK1:esc_inv_canary"),
            "err [REDACTED:K-INV-12]"
        );

        for sample in [
            "srx-pqc-sk1:lower_sk_canary",
            "SrX-pQc-WrAp1:mixed_wrap_canary",
            "srx-secret:lower_sec_canary",
            "err \x1bSRX-\x1b[31mSECRET:esc_csi_canary",
            "err \x1b[SRX-PQC-\x1b[31mSK1:csi_split_canary",
            "err \u{009B}SRX-PQC-\x1b[31mSK1:c1_split_canary",
            "err \x1bghp_\x1b[31m123456_canary",
            "err \x1bBearer \x1b[31mjwt_esc_csi_canary",
            "err \x1b[Bearer \x1b[31mjwt_csi_split_canary",
        ] {
            assert!(
                check_no_secret_patterns(sample).is_err(),
                "check_no_secret_patterns missed {sample:?}"
            );
            let s1 = scrub_secret_text(sample);
            assert!(
                !s1.contains("canary") && s1.contains("[REDACTED:K-INV-12]"),
                "scrub_secret_text leaked for {sample:?}: {s1:?}"
            );
            let s2 = scrub_and_strip_terminal_escapes(sample);
            assert!(
                !s2.contains("canary") && s2.contains("[REDACTED:K-INV-12]"),
                "scrub_and_strip_terminal_escapes leaked for {sample:?}: {s2:?}"
            );
        }

        let multi = "ghp_\x1b[31mfirst_canary \x1bSRX-\x1b[31mSECRET:second_canary";
        assert_eq!(
            scrub_secret_text(multi),
            "[REDACTED:K-INV-12] [REDACTED:K-INV-12]"
        );
        assert_eq!(
            scrub_and_strip_terminal_escapes(multi),
            "[REDACTED:K-INV-12] [REDACTED:K-INV-12]"
        );
        assert_eq!(
            scrub_and_strip_terminal_escapes("err \x1b7ok ghp_\x1b[31mbenign_esc_canary"),
            "err ok [REDACTED:K-INV-12]"
        );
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
        ] {
            assert_eq!(
                scrub_secret_text(raw),
                expected,
                "scrub_secret_text mismatch for {raw:?}"
            );
            assert_eq!(
                scrub_and_strip_terminal_escapes(raw),
                expected,
                "scrub_and_strip_terminal_escapes mismatch for {raw:?}"
            );
        }

        assert_eq!(
            scrub_and_strip_terminal_escapes("\u{009B}31 sk_live_c1_space"),
            " [REDACTED:K-INV-12]"
        );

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
            let s1 = scrub_secret_text(sample);
            assert!(
                !s1.contains(leak) && s1.contains("[REDACTED:K-INV-12]"),
                "scrub_secret_text leaked {leak:?} in {s1:?}"
            );
            let s2 = scrub_and_strip_terminal_escapes(sample);
            assert!(
                !s2.contains(leak) && s2.contains("[REDACTED:K-INV-12]"),
                "scrub_and_strip_terminal_escapes leaked {leak:?} in {s2:?}"
            );
        }
    }

    #[test]
    fn closes_nf_escape_final_byte_swallowing_bypasses() {
        for sample in [
            "\x1b(sk_\x1b[31mlive_nf_secret",
            "\x1b(SRX-PQC-\x1b[31mSK1:nf_secret",
            "\x1b]0;\x1b(sk_\x1b[31mlive_osc_nf_secret\x07",
            "gh\x1b)0p_nf_mid",
        ] {
            let s1 = scrub_secret_text(sample);
            assert!(
                s1.contains("[REDACTED:K-INV-12]") && !s1.contains("nf_"),
                "scrub_secret_text leaked for {sample:?}: {s1:?}"
            );
            let s2 = scrub_and_strip_terminal_escapes(sample);
            assert!(
                !s2.contains("nf_")
                    && (sample.starts_with("\x1b]0;") || s2.contains("[REDACTED:K-INV-12]")),
                "scrub_and_strip_terminal_escapes leaked for {sample:?}: {s2:?}"
            );
        }
        assert_eq!(
            scrub_and_strip_terminal_escapes("plain \x1b(Btext\x1b[0m"),
            "plain text"
        );
    }
}
