//! Pure-`std` `K-INV-12` secret-redaction and terminal-escape scrubber for `sn-shader`.

/// Replacement token emitted when a secret canary is redacted (`K-INV-12`).
pub const TELEMETRY_REDACTED_TAG: &str = "[REDACTED:K-INV-12]";

/// Secret canary prefixes forbidden in `sn-shader` diagnostics and stderr output (`K-INV-12`).
pub const SECRET_CANARY_PREFIXES: &[&str] = &[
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

/// Returns `true` for invisible, BiDi, variation-selector, filler, or tag scalars.
#[must_use]
pub const fn is_disallowed_invisible(ch: char) -> bool {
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
            | '\u{2028}'..='\u{202F}'
            | '\u{2060}'..='\u{206F}'
            | '\u{3164}'
            | '\u{FE00}'..='\u{FE0F}'
            | '\u{FEFF}'
            | '\u{FFA0}'
            | '\u{FFF9}'..='\u{FFFB}'
            | '\u{1BCA0}'..='\u{1BCA3}'
            | '\u{1D173}'..='\u{1D17A}'
            | '\u{E0000}'..='\u{E01EF}'
    )
}

/// Returns `true` when `s` contains any control or disallowed invisible scalar.
#[must_use]
pub fn has_control_or_invisible(s: &str) -> bool {
    s.chars()
        .any(|c| c.is_control() || is_disallowed_invisible(c))
}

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
            .take_while(|b| *b == b' ' || *b == b'\t')
            .count();
        if ws_len > 0 {
            return Some(("Bearer ", "Bearer".len() + ws_len));
        }
    }
    for &prefix in SECRET_CANARY_PREFIXES {
        if prefix == "Bearer " {
            continue;
        }
        let matches = if prefix == "-----BEGIN " || prefix.starts_with("SRX-") {
            starts_with_ignore_ascii_case(rest, prefix)
        } else {
            rest.starts_with(prefix)
        };
        if matches {
            return Some((prefix, prefix.len()));
        }
    }
    None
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

fn skip_ansi_escape_prefix(s: &str) -> Option<usize> {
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
        Some(b'!'..=b'/') => {
            let mut i = 1usize;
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

fn is_token_delimiter(ch: char) -> bool {
    ch.is_whitespace()
        || matches!(
            ch,
            ',' | ';' | ')' | ']' | '}' | '\'' | '"' | '\n' | '\r' | '\t'
        )
}

fn find_secret_token_end(after_prefix: &str) -> usize {
    let mut i = 0usize;
    while i < after_prefix.len() {
        if let Some(esc_len) = skip_ansi_escape_prefix(&after_prefix[i..]) {
            i += esc_len;
            continue;
        }
        let Some(ch) = after_prefix[i..].chars().next() else {
            break;
        };
        if is_token_delimiter(ch) {
            return i;
        }
        i += ch.len_utf8();
    }
    after_prefix.len()
}

fn strip_non_escape_invisibles(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        if is_disallowed_invisible(ch) {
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

fn skip_csi_sequence_inner(
    chars: &mut std::iter::Peekable<std::str::Chars<'_>>,
    preserve_prefix_chars: bool,
) {
    let mut saw_param_or_inter = false;
    while let Some(&c) = chars.peek() {
        if ('0'..='?').contains(&c) {
            saw_param_or_inter = true;
            let _ = chars.next();
        } else {
            break;
        }
    }
    while let Some(&c) = chars.peek() {
        if ('!'..='/').contains(&c) {
            saw_param_or_inter = true;
            let _ = chars.next();
        } else {
            break;
        }
    }
    if (!preserve_prefix_chars || saw_param_or_inter)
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
    let mut out = String::with_capacity(raw.len());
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
                Some('!'..='/') => {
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
            '\u{009B}' => skip_csi_sequence_inner(&mut chars, preserve_prefix_chars),
            '\u{009D}' => skip_st_sequence(&mut chars, true),
            '\u{0090}' | '\u{0098}' | '\u{009E}' | '\u{009F}' => {
                skip_st_sequence(&mut chars, false);
            }
            '\r' => {}
            _ if (ch.is_control() && !matches!(ch, '\n' | '\t')) || is_disallowed_invisible(ch) => {
            }
            _ => out.push(ch),
        }
    }
    out
}

fn push_plain(out: &mut String, chunk: &str, strip_plain: bool, preserve_prefix_chars: bool) {
    if strip_plain {
        out.push_str(&strip_terminal_escapes_inner(chunk, preserve_prefix_chars));
    } else {
        out.push_str(chunk);
    }
}

fn redact_secrets_pass(input: &str, strip_plain: bool, preserve_prefix_chars: bool) -> String {
    let mut out = String::with_capacity(input.len());
    let mut plain_start = 0usize;
    let mut cursor = 0usize;
    while cursor < input.len() {
        let rest = &input[cursor..];
        let allow_bearer = cursor == plain_start || is_bearer_word_boundary(input, cursor);
        if let Some((prefix, prefix_len)) = match_secret_prefix(rest, allow_bearer) {
            push_plain(
                &mut out,
                &input[plain_start..cursor],
                strip_plain,
                preserve_prefix_chars,
            );
            let after_prefix = &rest[prefix_len..];
            let skip = if prefix == "-----BEGIN " {
                if let Some(end_idx) = find_ignore_ascii_case(after_prefix, "-----END ") {
                    let tail = &after_prefix[end_idx + "-----END ".len()..];
                    if let Some(close_idx) = tail.find("-----") {
                        prefix_len + end_idx + "-----END ".len() + close_idx + 5
                    } else {
                        rest.len()
                    }
                } else {
                    rest.len()
                }
            } else if prefix == "Bearer " {
                let mut esc_lead = 0usize;
                while let Some(step) = skip_ansi_escape_prefix(&after_prefix[esc_lead..]) {
                    esc_lead += step;
                }
                if matches!(
                    match_secret_prefix(&after_prefix[esc_lead..], true),
                    Some(("Bearer " | "-----BEGIN ", _))
                ) {
                    prefix_len + esc_lead
                } else {
                    prefix_len + find_secret_token_end(after_prefix)
                }
            } else {
                prefix_len + find_secret_token_end(after_prefix)
            };
            out.push_str(TELEMETRY_REDACTED_TAG);
            cursor += skip;
            plain_start = cursor;
        } else if let Some(ch) = rest.chars().next() {
            cursor += ch.len_utf8();
        } else {
            break;
        }
    }
    push_plain(
        &mut out,
        &input[plain_start..],
        strip_plain,
        preserve_prefix_chars,
    );
    out
}

fn truncate_utf8(input: &str, max_bytes: usize) -> (&str, bool) {
    if input.len() <= max_bytes {
        return (input, false);
    }
    let mut end = max_bytes;
    while end > 0 && !input.is_char_boundary(end) {
        end -= 1;
    }
    (&input[..end], true)
}

/// Strips ANSI/C1 escapes and invisible characters, redacts `K-INV-12` secrets, and bounds output.
#[must_use]
pub fn scrub_terminal_text(raw: &str, max_bytes: usize) -> String {
    let scan_limit = max_bytes.saturating_mul(8);
    let (bounded, mut truncated) = truncate_utf8(raw, scan_limit);
    let normalized = strip_non_escape_invisibles(bounded);

    let std_first = redact_secrets_pass(&normalized, true, false);
    let std_scrubbed = redact_secrets_pass(&std_first, false, false);

    let soft_first = redact_secrets_pass(&normalized, true, true);
    let soft_scrubbed = redact_secrets_pass(&soft_first, false, true);

    let chosen = if soft_scrubbed.matches(TELEMETRY_REDACTED_TAG).count()
        > std_scrubbed.matches(TELEMETRY_REDACTED_TAG).count()
    {
        soft_scrubbed
    } else {
        std_scrubbed
    };

    let (final_slice, over_out_cap) = truncate_utf8(&chosen, max_bytes);
    truncated |= over_out_cap;
    let mut out = final_slice.to_owned();
    if truncated {
        out.push_str(" ... [truncated]");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_case_insensitive_srx_and_pem_prefixes() {
        for sample in [
            "srx-pqc-sk1:lower_pqc_canary",
            "Srx-Pqc-Wrap1:mixed_wrap_canary",
            "srx-secret:lower_srx_canary",
            "srx-\x1bsecret:esc_lower_canary",
            "srx-\x1b[secret:csi_lower_canary",
            "-----begin private key-----\nSECRET_BODY\n-----end private key-----",
        ] {
            let out = scrub_terminal_text(sample, 512);
            assert_eq!(out, TELEMETRY_REDACTED_TAG, "sample={sample:?}");
        }
    }

    #[test]
    fn closes_csi_osc_bare_esc_nf_and_chained_bearer_bypasses() {
        for (raw, expected) in [
            ("err: ghp_abc\x1b[31;1mdef999", "err: [REDACTED:K-INV-12]"),
            (
                "err: ghp_abc\u{009B}31;1mdef999",
                "err: [REDACTED:K-INV-12]",
            ),
            (
                "err: ghp_abc\x1b]0;title\x07def999",
                "err: [REDACTED:K-INV-12]",
            ),
            (
                "err: ghp_abc\x1b[31;1mdef999; tail",
                "err: [REDACTED:K-INV-12]; tail",
            ),
            ("err: ghp_abc\x1b[31 next", "err: [REDACTED:K-INV-12] next"),
            ("\u{009B}31 sk_live_c1_space", " [REDACTED:K-INV-12]"),
            ("gh\x1bp_bare_esc", TELEMETRY_REDACTED_TAG),
            ("gh\x1b[p_bare_csi", TELEMETRY_REDACTED_TAG),
            ("\x1b(sk_\x1b[31mlive_nf_secret", TELEMETRY_REDACTED_TAG),
            ("\x1b(SRX-PQC-\x1b[31mSK1:nf_secret", TELEMETRY_REDACTED_TAG),
            ("gh\x1b)0p_nf_mid", TELEMETRY_REDACTED_TAG),
            ("plain \x1b(Btext\x1b[31m ok\x1b[0m", "plain text ok"),
        ] {
            assert_eq!(
                scrub_terminal_text(raw, 512),
                expected,
                "mismatch for {raw:?}"
            );
        }

        for (raw, leak) in [
            (
                "Authorization: Bearer \x1b[31;1mBearer real_secret",
                "real_secret",
            ),
            (
                "Authorization: Bearer \u{009B}31;1mBearer real_secret",
                "real_secret",
            ),
            (
                "Authorization: Bearer \x1b[31;1m-----BEGIN PRIVATE KEY-----\nMIIE\n-----END PRIVATE KEY-----",
                "MIIE",
            ),
        ] {
            let out = scrub_terminal_text(raw, 512);
            assert!(
                out.contains(TELEMETRY_REDACTED_TAG)
                    && !out.contains(leak)
                    && !out.contains('\x1b')
                    && !out.contains('\u{009B}'),
                "leaked {leak:?} in {out:?}"
            );
        }
    }

    #[test]
    fn strips_invisibles_and_bounds_utf8_output() {
        let noisy = "a\u{200B}\u{202E}\u{3164}\u{E0001}b\x1b[31m\r\n\tok";
        assert_eq!(scrub_terminal_text(noisy, 512), "ab\n\tok");

        let long_utf8 = "é".repeat(128);
        let trunc = scrub_terminal_text(&long_utf8, 32);
        assert!(trunc.ends_with(" ... [truncated]"));
        assert!(trunc.len() <= 32 + " ... [truncated]".len());
    }
}
