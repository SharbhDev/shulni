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
            | '\u{061C}'
            | '\u{115F}'..='\u{1160}'
            | '\u{17B4}'..='\u{17B5}'
            | '\u{180E}'
            | '\u{200B}'..='\u{200F}'
            | '\u{2028}'..='\u{202E}'
            | '\u{2060}'..='\u{206F}'
            | '\u{3164}'
            | '\u{FE00}'..='\u{FE0F}'
            | '\u{FEFF}'
            | '\u{FFA0}'
            | '\u{FFF9}'..='\u{FFFB}'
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

fn redact_secret_spans(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut next_match: Vec<Option<usize>> = SECRET_DIAGNOSTIC_PREFIXES
        .iter()
        .map(|prefix| {
            if *prefix == "Bearer " {
                None
            } else {
                raw.find(prefix)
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
                *slot = rest.find(prefix).map(|rel| cursor + rel);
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
            out.push_str(rest);
            break;
        };
        let rel_start = abs_start - cursor;
        out.push_str(&rest[..rel_start]);
        let after_prefix = &rest[rel_start + prefix_len..];
        let span_end_rel = if prefix == "-----BEGIN " {
            if let Some(end_marker) = after_prefix.find("-----END ") {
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
        } else {
            let stop = after_prefix
                .find(|c: char| {
                    c.is_whitespace() || matches!(c, '\'' | '"' | ',' | ';' | ')' | ']' | '}')
                })
                .unwrap_or(after_prefix.len());
            rel_start + prefix_len + stop
        };
        out.push_str("[REDACTED:K-INV-12]");
        cursor += span_end_rel;
    }
    out
}

fn skip_csi_sequence(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) {
    while chars.peek().is_some_and(|c| ('0'..='?').contains(c)) {
        let _ = chars.next();
    }
    while chars.peek().is_some_and(|c| (' '..='/').contains(c)) {
        let _ = chars.next();
    }
    if chars.peek().is_some_and(|c| ('@'..='~').contains(c)) {
        let _ = chars.next();
    }
}

/// Strips 7-bit ANSI and 8-bit C1 terminal escape sequences, `\r`, non-whitespace controls,
/// and BiDi/invisible formatting characters while preserving `\n` and `\t`.
pub fn strip_terminal_escapes(raw: &str) -> String {
    let mut cleaned = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\x1b' => match chars.peek().copied() {
                Some('[') => {
                    let _ = chars.next();
                    skip_csi_sequence(&mut chars);
                }
                Some(']' | 'P' | 'X' | '^' | '_') => {
                    let _ = chars.next();
                    while let Some(next) = chars.next() {
                        if next == '\x07' || next == '\u{009C}' {
                            break;
                        }
                        if next == '\x1b' && chars.peek() == Some(&'\\') {
                            let _ = chars.next();
                            break;
                        }
                    }
                }
                Some(ch) if (' '..='/').contains(&ch) => {
                    while chars.peek().is_some_and(|n| (' '..='/').contains(n)) {
                        let _ = chars.next();
                    }
                    if chars.peek().is_some_and(|n| ('0'..='~').contains(n)) {
                        let _ = chars.next();
                    }
                }
                Some(_) => {
                    let _ = chars.next();
                }
                None => {}
            },
            '\u{009B}' => {
                skip_csi_sequence(&mut chars);
            }
            '\u{0090}' | '\u{0098}' | '\u{009D}' | '\u{009E}' | '\u{009F}' => {
                while let Some(next) = chars.next() {
                    if next == '\x07' || next == '\u{009C}' {
                        break;
                    }
                    if next == '\x1b' && chars.peek() == Some(&'\\') {
                        let _ = chars.next();
                        break;
                    }
                }
            }
            '\r' => {}
            _ if (c.is_control() && !matches!(c, '\n' | '\t')) || is_disallowed_invisible(c) => {}
            _ => cleaned.push(c),
        }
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
        let stripped = strip_terminal_escapes(&direct);
        let redacted_stripped = redact_secret_spans(&stripped);
        if redacted_stripped != stripped {
            return redacted_stripped;
        }
    }
    direct
}

#[cfg(test)]
mod tests {
    use super::scrub_secret_text;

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
}
