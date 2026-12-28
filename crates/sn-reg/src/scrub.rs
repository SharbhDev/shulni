//! Local `K-INV-12` secret detector and redactor matching `srx-sn` (`ADR-0009`).

const SECRET_DIAGNOSTIC_PREFIXES: &[&str] = &[
    "SRX-PQC-SK1:",
    "SRX-PQC-WRAP1:",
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
];

const fn is_bidi_or_invisible(ch: char) -> bool {
    matches!(
        ch,
        '\u{00AD}'
            | '\u{034F}'
            | '\u{061C}'
            | '\u{200B}'..='\u{200F}'
            | '\u{2028}'..='\u{202E}'
            | '\u{2060}'..='\u{2069}'
            | '\u{FEFF}'
            | '\u{E0000}'..='\u{E007F}'
    )
}

/// Rejects text containing any `K-INV-12` secret prefix (including invisible-char splits).
pub fn check_no_secret_patterns(text: &str) -> Result<(), String> {
    for prefix in SECRET_DIAGNOSTIC_PREFIXES {
        if text.contains(prefix) {
            return Err(format!(
                "K-INV-12 scrub rejected diagnostic containing secret prefix '{prefix}'."
            ));
        }
    }
    if text.chars().any(is_bidi_or_invisible) {
        let stripped: String = text.chars().filter(|&c| !is_bidi_or_invisible(c)).collect();
        for prefix in SECRET_DIAGNOSTIC_PREFIXES {
            if stripped.contains(prefix) {
                return Err(format!(
                    "K-INV-12 scrub rejected diagnostic containing secret prefix '{prefix}'."
                ));
            }
        }
    }
    Ok(())
}

/// Replaces `K-INV-12` secret spans in `raw` with `"[REDACTED:K-INV-12]"` in linear time.
pub fn redact_secret_spans(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut next_match: Vec<Option<usize>> = SECRET_DIAGNOSTIC_PREFIXES
        .iter()
        .map(|prefix| raw.find(prefix))
        .collect();
    let mut cursor = 0usize;
    while cursor < raw.len() {
        let rest = &raw[cursor..];
        let mut earliest: Option<(usize, &str)> = None;
        for (slot, prefix) in next_match.iter_mut().zip(SECRET_DIAGNOSTIC_PREFIXES) {
            if let Some(pos) = *slot
                && pos < cursor
            {
                *slot = rest.find(prefix).map(|rel| cursor + rel);
            }
            if let Some(pos) = *slot {
                match earliest {
                    None => earliest = Some((pos, prefix)),
                    Some((best, _)) if pos < best => earliest = Some((pos, prefix)),
                    _ => {}
                }
            }
        }
        let Some((abs_start, prefix)) = earliest else {
            out.push_str(rest);
            break;
        };
        let rel_start = abs_start - cursor;
        out.push_str(&rest[..rel_start]);
        let after_prefix = &rest[rel_start + prefix.len()..];
        let span_end_rel = if prefix == "-----BEGIN " {
            if let Some(end_marker) = after_prefix.find("-----END ") {
                let tail = &after_prefix[end_marker + "-----END ".len()..];
                if let Some(close_dashes) = tail.find("-----") {
                    rel_start
                        + prefix.len()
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
            rel_start + prefix.len() + stop
        };
        out.push_str("[REDACTED:K-INV-12]");
        cursor += span_end_rel;
    }
    out
}

/// Scrubs direct and invisible-char-split `K-INV-12` secret spans from diagnostic text.
pub fn scrub_secret_text(raw: &str) -> String {
    let direct = redact_secret_spans(raw);
    if direct.chars().any(is_bidi_or_invisible) {
        let stripped: String = direct
            .chars()
            .filter(|&c| !is_bidi_or_invisible(c))
            .collect();
        let redacted_stripped = redact_secret_spans(&stripped);
        if redacted_stripped != stripped {
            return redacted_stripped;
        }
    }
    direct
}
