//! Local `K-INV-12` secret detector and redactor decoupled from `srx-sn` (`ADR-0009`).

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
            while let Some(step) = skip_ansi_escape_prefix(&after_prefix[esc_lead..]) {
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
            let stop = find_secret_token_end(after_prefix);
            rel_start + prefix_len + stop
        };
        out.push_str("[REDACTED:K-INV-12]");
        cursor += span_end_rel;
    }
    out
}

fn skip_csi_sequence_inner(
    chars: &mut std::iter::Peekable<std::str::Chars<'_>>,
    preserve_prefix_chars: bool,
) {
    let mut had_params_or_interm = false;
    while chars.peek().is_some_and(|c| ('0'..='?').contains(c)) {
        had_params_or_interm = true;
        let _ = chars.next();
    }
    while chars.peek().is_some_and(|c| ('!'..='/').contains(c)) {
        had_params_or_interm = true;
        let _ = chars.next();
    }
    if (!preserve_prefix_chars || had_params_or_interm)
        && chars.peek().is_some_and(|c| ('@'..='~').contains(c))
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

fn redact_secret_spans(raw: &str) -> String {
    redact_secret_spans_impl(raw, false)
}

fn skip_ansi_escape_prefix(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    if bytes.first().copied() == Some(0xC2) {
        match bytes.get(1).copied() {
            Some(0x9B) => {
                let mut i = 2usize;
                while i < bytes.len() && (b'0'..=b'?').contains(&bytes[i]) {
                    i += 1;
                }
                while i < bytes.len() && (b'!'..=b'/').contains(&bytes[i]) {
                    i += 1;
                }
                if i < bytes.len() && (b'@'..=b'~').contains(&bytes[i]) {
                    i += 1;
                }
                return Some(i);
            }
            Some(0x9D) => {
                let mut i = 2usize;
                while i < bytes.len() {
                    if bytes[i] == 0x07 {
                        i += 1;
                        break;
                    }
                    if bytes[i] == 0xC2 && bytes.get(i + 1) == Some(&0x9C) {
                        i += 2;
                        break;
                    }
                    if bytes[i] == 0x1B && bytes.get(i + 1) == Some(&b'\\') {
                        i += 2;
                        break;
                    }
                    i += 1;
                }
                return Some(i);
            }
            Some(0x90 | 0x98 | 0x9E | 0x9F) => {
                let mut i = 2usize;
                while i < bytes.len() {
                    if bytes[i] == 0xC2 && bytes.get(i + 1) == Some(&0x9C) {
                        i += 2;
                        break;
                    }
                    if bytes[i] == 0x1B && bytes.get(i + 1) == Some(&b'\\') {
                        i += 2;
                        break;
                    }
                    i += 1;
                }
                return Some(i);
            }
            _ => return None,
        }
    }
    if bytes.first().copied() != Some(0x1B) {
        return None;
    }
    let mut i = 1usize;
    match bytes.get(i).copied() {
        Some(b'[') => {
            i += 1;
            while i < bytes.len() && (b'0'..=b'?').contains(&bytes[i]) {
                i += 1;
            }
            while i < bytes.len() && (b'!'..=b'/').contains(&bytes[i]) {
                i += 1;
            }
            if i < bytes.len() && (b'@'..=b'~').contains(&bytes[i]) {
                i += 1;
            }
        }
        Some(b']') => {
            i += 1;
            while i < bytes.len() {
                if bytes[i] == 0x07 {
                    i += 1;
                    break;
                }
                if bytes[i] == 0xC2 && bytes.get(i + 1) == Some(&0x9C) {
                    i += 2;
                    break;
                }
                if bytes[i] == 0x1B && bytes.get(i + 1) == Some(&b'\\') {
                    i += 2;
                    break;
                }
                i += 1;
            }
        }
        Some(b'P' | b'X' | b'^' | b'_') => {
            i += 1;
            while i < bytes.len() {
                if bytes[i] == 0xC2 && bytes.get(i + 1) == Some(&0x9C) {
                    i += 2;
                    break;
                }
                if bytes[i] == 0x1B && bytes.get(i + 1) == Some(&b'\\') {
                    i += 2;
                    break;
                }
                i += 1;
            }
        }
        Some(b'(' | b')' | b'*' | b'+' | b'#' | b'%') => {
            while i < bytes.len() && (b'!'..=b'/').contains(&bytes[i]) {
                i += 1;
            }
            if i < bytes.len() && (b'0'..=b'~').contains(&bytes[i]) {
                i += 1;
            }
        }
        Some(b'0'..=b'~') => {
            i += 1;
        }
        _ => {}
    }
    Some(i)
}

fn find_secret_token_end(after_prefix: &str) -> usize {
    let mut pos = 0usize;
    while pos < after_prefix.len() {
        let rest = &after_prefix[pos..];
        if let Some(esc_len) = skip_ansi_escape_prefix(rest) {
            pos += esc_len;
            continue;
        }
        let Some(ch) = rest.chars().next() else {
            break;
        };
        if ch.is_whitespace() || matches!(ch, '\'' | '"' | ',' | ';' | ')' | ']' | '}') {
            return pos;
        }
        pos += ch.len_utf8();
    }
    after_prefix.len()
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
            _ if (c.is_control() && !matches!(c, '\n' | '\t')) || is_disallowed_invisible(c) => {}
            _ => cleaned.push(c),
        }
    }
    cleaned
}

/// Strips 7-bit ANSI and 8-bit C1 terminal escape sequences, `\r`, non-whitespace controls,
/// and BiDi/invisible formatting characters while preserving `\n` and `\t`.
pub fn strip_terminal_escapes(raw: &str) -> String {
    strip_terminal_escapes_inner(raw, false)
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
            _ if (ch.is_control() && !matches!(ch, '\n' | '\t')) || is_disallowed_invisible(ch) => {
            }
            _ => cleaned.push(ch),
        }
    }
    cleaned
}

fn strip_escapes_preserve_body(raw: &str) -> String {
    strip_escapes_preserve_body_inner(raw, false)
}

fn strip_controls_and_invisibles(raw: &str) -> String {
    let mut cleaned = String::with_capacity(raw.len());
    for ch in raw.chars() {
        if ch == '\r'
            || (ch.is_control() && !matches!(ch, '\n' | '\t'))
            || is_disallowed_invisible(ch)
        {
            continue;
        }
        cleaned.push(ch);
    }
    cleaned
}

/// Scrubs direct and escape/invisible-char-split `K-INV-12` secret spans from diagnostic text.
pub fn scrub_secret_text(raw: &str) -> String {
    let direct = redact_secret_spans(raw);
    if direct
        .chars()
        .any(|c| (c.is_control() && !matches!(c, '\n' | '\t')) || is_disallowed_invisible(c))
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

/// Redacts direct and escape/invisible-split `K-INV-12` secrets while stripping terminal escapes.
pub fn scrub_and_strip_terminal_escapes(raw: &str) -> String {
    let normalized = strip_non_escape_invisibles(raw);
    let first = redact_secret_spans_impl(&normalized, true);
    redact_secret_spans_impl(&first, false)
}

#[cfg(test)]
mod tests {
    use super::{scrub_and_strip_terminal_escapes, scrub_secret_text};

    #[test]
    fn scrubs_direct_and_invisible_split_canaries() {
        assert_eq!(
            scrub_secret_text("err SRX-PQC-SK1:canary99 done"),
            "err [REDACTED:K-INV-12] done"
        );
        assert_eq!(
            scrub_secret_text("tok=ghp_\u{3164}1234567890abcdef"),
            "tok=[REDACTED:K-INV-12]"
        );
        assert_eq!(
            scrub_secret_text("tok=sk_\u{180E}live_secret"),
            "tok=[REDACTED:K-INV-12]"
        );
        assert_eq!(
            scrub_secret_text("tok=sk_\u{FE0F}live_vs16"),
            "tok=[REDACTED:K-INV-12]"
        );
        assert_eq!(
            scrub_secret_text("tok=ghp_\u{E0100}vs_supp"),
            "tok=[REDACTED:K-INV-12]"
        );
        assert_eq!(
            scrub_secret_text("hdr=Bearer abc.def.ghi"),
            "hdr=[REDACTED:K-INV-12]"
        );
        for sample in [
            "hdr=Bearer  ver_sp",
            "hdr=Bearer\tver_tab",
            "hdr=bearer \t ver_mix",
            "hdr=Bea\x1b[31mrer\tver_esc",
        ] {
            assert_eq!(
                scrub_secret_text(sample),
                "hdr=[REDACTED:K-INV-12]",
                "expected redaction for {sample:?}"
            );
        }
        assert_eq!(scrub_secret_text("plain safe text"), "plain safe text");
    }

    #[test]
    fn scrub_secret_text_blocks_ansi_c1_cr_and_filler_split_secrets_while_preserving_crlf() {
        let cases = [
            "SRX-PQC-\x1b[31mSK1:ansi_canary_1",
            "SRX-PQC-\u{009B}31mSK1:c1_canary_2",
            "SRX-PQC-\rSK1:cr_canary_3",
            "SRX-PQC-\u{3164}SK1:filler_canary_4",
            "Bea\x1b[31mrer tok_bearer_5",
            "SRX-SEC\u{009B}31mRET:sec_6",
        ];
        for sample in cases {
            let scrubbed = scrub_secret_text(sample);
            assert!(
                scrubbed.contains("[REDACTED:K-INV-12]"),
                "expected redaction for {sample:?}, got {scrubbed:?}"
            );
        }
        assert_eq!(scrub_secret_text("line1\r\nline2"), "line1\r\nline2");
        assert_eq!(
            scrub_secret_text("sk_live\0_nul_tok"),
            "[REDACTED:K-INV-12]"
        );
        assert_eq!(scrub_secret_text("gh\x08p_bs_tok"), "[REDACTED:K-INV-12]");
    }

    #[test]
    fn strip_terminal_escapes_handles_nf_escapes_and_malformed_csi_without_eating_secret_prefix() {
        for sample in [
            "SRX-PQC-\x1b(BSK1:nf_canary_1",
            "SRX-PQC-\x1b)0SK1:nf_canary_2",
            "SRX-PQC-\x1b%GSK1:nf_canary_3",
            "SRX-PQC-\x1b[31\0SK1:malformed_csi_1",
            "SRX-PQC-\u{009B}31\0SK1:malformed_c1_csi",
            "ok \x1b[31\nSRX-PQC-SK1:after_truncated_csi",
        ] {
            let scrubbed = scrub_secret_text(sample);
            assert!(
                scrubbed.contains("[REDACTED:K-INV-12]"),
                "expected redaction for {sample:?}, got {scrubbed:?}"
            );
            assert!(!scrubbed.contains("canary"), "leaked in {scrubbed:?}");
            assert!(!scrubbed.contains("malformed"), "leaked in {scrubbed:?}");
            assert!(
                !scrubbed.contains("after_truncated_csi"),
                "leaked in {scrubbed:?}"
            );
        }
    }

    #[test]
    fn scrub_handles_malformed_csi_nf_bare_esc_and_cf_split_secrets() {
        assert_eq!(
            scrub_secret_text(&super::strip_terminal_escapes(
                "\x1b[31\nsk_live_csi_newline"
            )),
            "\n[REDACTED:K-INV-12]"
        );
        assert_eq!(
            scrub_secret_text(&super::strip_terminal_escapes(
                "\u{009B}31 sk_live_c1_space"
            )),
            " [REDACTED:K-INV-12]"
        );
        assert_eq!(
            scrub_secret_text("SRX-PQC-\x1b(BSK1:nf_secret"),
            "[REDACTED:K-INV-12]"
        );
        assert_eq!(
            scrub_secret_text(&super::strip_terminal_escapes("\x1b\nsk_live_bare_esc")),
            "\n[REDACTED:K-INV-12]"
        );
        assert_eq!(
            scrub_secret_text("sk_\u{180B}live_mvs"),
            "[REDACTED:K-INV-12]"
        );
        assert_eq!(
            scrub_secret_text("ghp_\u{1BCA0}shorthand"),
            "[REDACTED:K-INV-12]"
        );
        assert_eq!(
            super::strip_terminal_escapes("\x1b(B\x1b#8\x1b%G\x1b\n\x1b ok\x1b\x1b[31m!"),
            "\n ok!"
        );
        assert_eq!(
            super::strip_terminal_escapes(
                "a\u{0600}b\u{06DD}c\u{070F}d\u{0890}e\u{08E2}f\u{180B}g\u{1BCA0}h\u{1D173}i"
            ),
            "abcdefghi"
        );
    }

    #[test]
    fn scrub_and_strip_blocks_csi_and_esc_prefixed_secrets() {
        assert_eq!(
            scrub_and_strip_terminal_escapes(
                "f\u{007F}\u{009B}\u{E0100} SRX-PQC-SK1:name_canary_99"
            ),
            "f [REDACTED:K-INV-12]"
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
        assert_eq!(
            scrub_and_strip_terminal_escapes("auth_bearer Bearer secret_jwt"),
            "auth_bearer [REDACTED:K-INV-12]"
        );
        assert_eq!(
            scrub_and_strip_terminal_escapes("tok_cli_bearer Bearer  multi_tok"),
            "tok_cli_bearer [REDACTED:K-INV-12]"
        );
        assert_eq!(
            scrub_and_strip_terminal_escapes("\x1b[Bearer tok_csi"),
            "[REDACTED:K-INV-12]"
        );
        assert_eq!(
            scrub_and_strip_terminal_escapes("\x1b[31mBearer tok_sgr"),
            "[REDACTED:K-INV-12]"
        );
        assert_eq!(
            scrub_and_strip_terminal_escapes("hdr=Bearer tok_eq"),
            "hdr=[REDACTED:K-INV-12]"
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
    }

    #[test]
    fn closes_bare_esc_csi_split_and_multi_secret_partial_redaction_bypasses() {
        for sample in [
            "sk\x1b[31m_\x1blive_bare_esc_canary",
            "sk\x1b[31m_\x1b[live_bare_csi_canary",
            "sk\x1b[31m_\u{009B}live_c1_csi_canary",
            "-----be\x1b[31mg\x1bin private key-----pem_canary",
            "sk_live_first_canary and sk\x1b[31m_\x1blive_second_canary",
            "sk_live_first_canary and \x1b]0;sk_\u{200B}live_osc_second_canary\x07",
        ] {
            let scrubbed = scrub_secret_text(sample);
            assert!(
                !scrubbed.contains("canary") && scrubbed.contains("[REDACTED:K-INV-12]"),
                "scrub_secret_text leaked for {sample:?}: {scrubbed:?}"
            );
            let stripped = scrub_and_strip_terminal_escapes(sample);
            assert!(
                !stripped.contains("canary") && stripped.contains("[REDACTED:K-INV-12]"),
                "scrub_and_strip_terminal_escapes leaked for {sample:?}: {stripped:?}"
            );
        }
        assert_eq!(
            super::strip_terminal_escapes("\x1b[31mclean\x1b[0m"),
            "clean"
        );
    }

    #[test]
    fn closes_csi_semicolon_token_truncation_bypasses() {
        for (raw, expected, tail) in [
            (
                "err: ghp_abc\x1b[31;1mdef999",
                "err: [REDACTED:K-INV-12]",
                "def999",
            ),
            (
                "err: ghp_abc\u{009B}31;1mdef999",
                "err: [REDACTED:K-INV-12]",
                "def999",
            ),
            (
                "err: Bearer \u{009B}31;1mtok_xyz888",
                "err: [REDACTED:K-INV-12]",
                "tok_xyz888",
            ),
            (
                "err: sk_live_abc\x1b]0;title\x07def777",
                "err: [REDACTED:K-INV-12]",
                "def777",
            ),
        ] {
            let s1 = scrub_secret_text(raw);
            assert!(
                !s1.contains(tail) && s1.contains("[REDACTED:K-INV-12]"),
                "scrub_secret_text leaked {tail:?} for {raw:?}: {s1:?}"
            );
            let s2 = scrub_and_strip_terminal_escapes(raw);
            assert_eq!(s2, expected, "unexpected output for {raw:?}");
        }
        assert_eq!(
            scrub_and_strip_terminal_escapes("err: ghp_abc\x1b[0m ok"),
            "err: [REDACTED:K-INV-12] ok"
        );
    }

    #[test]
    fn closes_case_insensitive_srx_and_escaped_chained_bearer_bypasses() {
        for sample in [
            "srx-pqc-sk1:lower_sk_canary",
            "SrX-pQc-WrAp1:mixed_wrap_canary",
            "srx-secret:lower_sec_canary",
        ] {
            let s1 = scrub_secret_text(sample);
            assert!(
                s1.contains("[REDACTED:K-INV-12]") && !s1.contains("canary"),
                "scrub_secret_text leaked for {sample:?}: {s1:?}"
            );
            let s2 = scrub_and_strip_terminal_escapes(sample);
            assert!(
                s2.contains("[REDACTED:K-INV-12]") && !s2.contains("canary"),
                "scrub_and_strip_terminal_escapes leaked for {sample:?}: {s2:?}"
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
