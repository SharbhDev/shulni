//! Multi-segment `1,280 B` / `1,500 B` MTU `X25519MLKEM768` `ClientHello` framing and
//! `K-INV-12` telemetry canary redaction helpers (`G17.7`).

use crate::runtime::{BridgeStatus, FoundationHost, MAX_BATCH_OPS, StreamFrameMeta};
use crate::schema::is_invisible_or_format;
use std::collections::BTreeSet;

/// `RFC 10024` `X25519MLKEM768` client key share length in bytes.
pub const X25519MLKEM768_CLIENT_SHARE_BYTES: usize = 1216;

/// `RFC 10024` `X25519MLKEM768` server key share length in bytes.
pub const X25519MLKEM768_SERVER_SHARE_BYTES: usize = 1120;

const fn validate_x25519_mlkem768_shares(
    client_len: usize,
    server_len: usize,
) -> Result<(), BridgeStatus> {
    if client_len == X25519MLKEM768_CLIENT_SHARE_BYTES
        && server_len == X25519MLKEM768_SERVER_SHARE_BYTES
    {
        Ok(())
    } else {
        Err(BridgeStatus::SchemaUnsupported)
    }
}

/// Minimum IPv6 link MTU (`RFC 8200`).
pub const IPV6_MIN_MTU: usize = 1280;

/// Standard Ethernet link MTU.
pub const ETH_STD_MTU: usize = 1500;

/// IPv6 (`40 B`) + TCP (`20 B`) transport header overhead per segment.
pub const TRANSPORT_HEADER_OVERHEAD: usize = 60;

/// IANA TLS `NamedGroup` codepoint for hybrid `X25519MLKEM768`.
pub const TLS_GROUP_X25519_MLKEM768: u16 = 0x11ec;

/// Maximum `TLSPlaintext.length` permitted per `RFC 8446 §5.1`.
pub const MAX_TLS_PLAINTEXT_LEN: usize = 16_384;

/// Fail-closed ceiling for reassembled `ClientHello` handshake bytes across fragmented records.
pub const MAX_TLS_CLIENT_HELLO_BYTES: usize = 65_536;

/// Replacement token emitted when a telemetry canary is redacted (`K-INV-12`).
pub const TELEMETRY_REDACTED_TAG: &str = "[REDACTED:K-INV-12]";

/// Secret canary prefixes forbidden in OTLP spans, `.srxcap`, and `srx doctor` output (`G17.7`).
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

fn push_u16_be(out: &mut Vec<u8>, val: usize) {
    let v = u16::try_from(val).unwrap_or(u16::MAX);
    out.extend_from_slice(&v.to_be_bytes());
}

fn push_u24_be(out: &mut Vec<u8>, val: usize) {
    let v = u32::try_from(val).unwrap_or(0x00FF_FFFF);
    let bytes = v.to_be_bytes();
    out.extend_from_slice(&bytes[1..4]);
}

fn read_u16_be(buf: &[u8], offset: usize) -> Option<usize> {
    let end = offset.checked_add(2)?;
    let slice = buf.get(offset..end)?;
    Some(usize::from(u16::from_be_bytes([slice[0], slice[1]])))
}

fn read_u24_be(buf: &[u8], offset: usize) -> Option<usize> {
    let end = offset.checked_add(3)?;
    let slice = buf.get(offset..end)?;
    usize::try_from(u32::from_be_bytes([0, slice[0], slice[1], slice[2]])).ok()
}

/// Builds a TLS 1.3 `ClientHello` record carrying an `X25519MLKEM768` (`1,216 B`) key share.
pub fn build_x25519_mlkem768_client_hello(
    sni: &str,
    client_share: &[u8; X25519MLKEM768_CLIENT_SHARE_BYTES],
    padding_bytes: usize,
) -> Vec<u8> {
    let mut sni_end = sni.len().min(255);
    while sni_end > 0 && !sni.is_char_boundary(sni_end) {
        sni_end -= 1;
    }
    let sni_bytes = &sni.as_bytes()[..sni_end];
    let sni_ext_len = if sni_bytes.is_empty() {
        0
    } else {
        4 + sni_bytes.len() + 5
    };
    let key_share_ext_len = 4 + 2 + 2 + 2 + client_share.len();
    let base_body_len = 2 + 32 + 1 + 4 + 2 + 2 + sni_ext_len + key_share_ext_len;
    let base_rec_len = 4 + base_body_len;
    let max_pad = MAX_TLS_PLAINTEXT_LEN.saturating_sub(base_rec_len.saturating_add(4));
    let pad_len = padding_bytes.min(max_pad);

    let mut exts = Vec::with_capacity(sni_bytes.len() + client_share.len() + pad_len + 32);

    // Extension 0x0000: server_name (SNI); RFC 6066 §3 forbids zero-length HostName.
    if !sni_bytes.is_empty() {
        push_u16_be(&mut exts, 0x0000);
        push_u16_be(&mut exts, sni_bytes.len() + 5);
        push_u16_be(&mut exts, sni_bytes.len() + 3);
        exts.push(0x00); // host_name
        push_u16_be(&mut exts, sni_bytes.len());
        exts.extend_from_slice(sni_bytes);
    }

    // Extension 0x0033: key_share (X25519MLKEM768).
    let entry_len = 2 + 2 + client_share.len();
    push_u16_be(&mut exts, 0x0033);
    push_u16_be(&mut exts, 2 + entry_len);
    push_u16_be(&mut exts, entry_len);
    push_u16_be(&mut exts, usize::from(TLS_GROUP_X25519_MLKEM768));
    push_u16_be(&mut exts, client_share.len());
    exts.extend_from_slice(client_share);

    // Optional Extension 0x0015: padding.
    if pad_len > 0 {
        push_u16_be(&mut exts, 0x0015);
        push_u16_be(&mut exts, pad_len);
        exts.resize(exts.len() + pad_len, 0u8);
    }

    let mut body = Vec::with_capacity(2 + 32 + 1 + 4 + 2 + 2 + exts.len());
    body.extend_from_slice(&[0x03, 0x03]); // legacy_version TLS 1.2
    for i in 0u8..32 {
        body.push(i.wrapping_mul(7).wrapping_add(0x41)); // deterministic random
    }
    body.push(0x00); // legacy_session_id len = 0
    push_u16_be(&mut body, 2); // cipher_suites len = 2
    body.extend_from_slice(&[0x13, 0x01]); // TLS_AES_128_GCM_SHA256
    body.extend_from_slice(&[0x01, 0x00]); // legacy_compression_methods
    push_u16_be(&mut body, exts.len());
    body.extend_from_slice(&exts);

    let hs_len = body.len();
    let rec_len = 4 + hs_len;
    let mut record = Vec::with_capacity(5 + rec_len);
    record.extend_from_slice(&[0x16, 0x03, 0x01]); // handshake record, TLS 1.0 legacy
    push_u16_be(&mut record, rec_len);
    record.push(0x01); // HandshakeType::client_hello
    push_u24_be(&mut record, hs_len);
    record.extend_from_slice(&body);
    record
}

fn is_all_zero(bytes: &[u8]) -> bool {
    let mut acc = 0u8;
    for &b in bytes {
        acc |= b;
    }
    core::hint::black_box(acc) == 0
}

fn skip_csi_sequence_inner(
    chars: &mut std::iter::Peekable<std::str::Chars<'_>>,
    preserve_bare_tail: bool,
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
    let inter_range = if preserve_bare_tail {
        '!'..='/'
    } else {
        ' '..='/'
    };
    while let Some(&c) = chars.peek() {
        if inter_range.contains(&c) {
            saw_param_or_inter = true;
            let _ = chars.next();
        } else {
            break;
        }
    }
    if (!preserve_bare_tail || saw_param_or_inter)
        && let Some(&c) = chars.peek()
        && ('@'..='~').contains(&c)
    {
        let _ = chars.next();
    }
}

fn skip_st_sequence(chars: &mut std::iter::Peekable<std::str::Chars<'_>>, allow_bel: bool) {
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

fn normalize_for_canary_scan_inner(input: &str, preserve_bare_esc_tail: bool) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\x1b' {
            match chars.peek().copied() {
                Some('[') => {
                    let _ = chars.next();
                    skip_csi_sequence_inner(&mut chars, preserve_bare_esc_tail);
                }
                Some(']') => {
                    let _ = chars.next();
                    skip_st_sequence(&mut chars, true);
                }
                Some('P' | 'X' | '^' | '_') => {
                    let _ = chars.next();
                    skip_st_sequence(&mut chars, false);
                }
                Some(c)
                    if (if preserve_bare_esc_tail {
                        '!'..='/'
                    } else {
                        ' '..='/'
                    })
                    .contains(&c) =>
                {
                    let inter_range = if preserve_bare_esc_tail {
                        '!'..='/'
                    } else {
                        ' '..='/'
                    };
                    while let Some(&next) = chars.peek() {
                        if inter_range.contains(&next) {
                            let _ = chars.next();
                        } else {
                            break;
                        }
                    }
                    if !preserve_bare_esc_tail
                        && let Some(&next) = chars.peek()
                        && ('0'..='~').contains(&next)
                    {
                        let _ = chars.next();
                    }
                }
                Some('0'..='~') if !preserve_bare_esc_tail => {
                    let _ = chars.next();
                }
                _ => {}
            }
            continue;
        }
        if ch == '\u{009B}' {
            skip_csi_sequence_inner(&mut chars, preserve_bare_esc_tail);
            continue;
        }
        if ch == '\u{009D}' {
            skip_st_sequence(&mut chars, true);
            continue;
        }
        if matches!(ch, '\u{0090}' | '\u{0098}' | '\u{009E}' | '\u{009F}') {
            skip_st_sequence(&mut chars, false);
            continue;
        }
        if is_invisible_or_format(ch) || (ch.is_control() && !matches!(ch, '\n' | '\t')) {
            continue;
        }
        out.push(ch);
    }
    out
}

fn normalize_for_canary_scan(input: &str) -> String {
    normalize_for_canary_scan_inner(input, false)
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

fn strip_escapes_preserve_body_inner(input: &str, preserve_bare_esc_tail: bool) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\x1b' {
            match chars.peek().copied() {
                Some('[') => {
                    let _ = chars.next();
                    skip_csi_sequence_inner(&mut chars, preserve_bare_esc_tail);
                }
                Some(']') => {
                    let _ = chars.next();
                    skip_optional_osc_param_header(&mut chars);
                }
                Some('P' | 'X' | '^' | '_' | '\\') => {
                    let _ = chars.next();
                }
                Some(c)
                    if (if preserve_bare_esc_tail {
                        '!'..='/'
                    } else {
                        ' '..='/'
                    })
                    .contains(&c) =>
                {
                    let inter_range = if preserve_bare_esc_tail {
                        '!'..='/'
                    } else {
                        ' '..='/'
                    };
                    while let Some(&next) = chars.peek() {
                        if inter_range.contains(&next) {
                            let _ = chars.next();
                        } else {
                            break;
                        }
                    }
                    if !preserve_bare_esc_tail
                        && let Some(&next) = chars.peek()
                        && ('0'..='~').contains(&next)
                    {
                        let _ = chars.next();
                    }
                }
                Some('0'..='~') if !preserve_bare_esc_tail => {
                    let _ = chars.next();
                }
                _ => {}
            }
            continue;
        }
        if ch == '\u{009B}' {
            skip_csi_sequence_inner(&mut chars, preserve_bare_esc_tail);
            continue;
        }
        if ch == '\u{009D}' {
            skip_optional_osc_param_header(&mut chars);
            continue;
        }
        if matches!(
            ch,
            '\u{0090}' | '\u{0098}' | '\u{009C}' | '\u{009E}' | '\u{009F}'
        ) {
            continue;
        }
        if ch == '\r'
            || is_invisible_or_format(ch)
            || (ch.is_control() && !matches!(ch, '\n' | '\t'))
        {
            continue;
        }
        out.push(ch);
    }
    out
}

fn strip_controls_and_invisibles(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        if ch == '\r'
            || (ch.is_control() && !matches!(ch, '\n' | '\t'))
            || is_invisible_or_format(ch)
        {
            continue;
        }
        out.push(ch);
    }
    out
}

fn parse_client_hello_handshake_key_share(handshake: &[u8]) -> Result<&[u8], BridgeStatus> {
    if handshake.len() < 4 || handshake[0] != 0x01 {
        return Err(BridgeStatus::SchemaUnsupported);
    }
    let hs_len = read_u24_be(handshake, 1).ok_or(BridgeStatus::SchemaUnsupported)?;
    if handshake.len() != 4usize.saturating_add(hs_len) {
        return Err(BridgeStatus::SchemaUnsupported);
    }

    let body_end = handshake.len();
    let mut pos = 4usize;

    // legacy_version (2) must be TLS 1.2 (0x0303) per RFC 8446 §4.1.2.
    if handshake.get(4..6) != Some(&[0x03, 0x03]) {
        return Err(BridgeStatus::SchemaUnsupported);
    }
    // legacy_version (2) + random (32)
    pos = pos.checked_add(34).ok_or(BridgeStatus::SchemaUnsupported)?;
    let sid_len = usize::from(*handshake.get(pos).ok_or(BridgeStatus::SchemaUnsupported)?);
    if sid_len > 32 {
        return Err(BridgeStatus::SchemaUnsupported);
    }
    pos = pos
        .checked_add(1 + sid_len)
        .ok_or(BridgeStatus::SchemaUnsupported)?;

    let cs_len = read_u16_be(handshake, pos).ok_or(BridgeStatus::SchemaUnsupported)?;
    if cs_len < 2 || cs_len % 2 != 0 {
        return Err(BridgeStatus::SchemaUnsupported);
    }
    pos = pos
        .checked_add(2 + cs_len)
        .ok_or(BridgeStatus::SchemaUnsupported)?;

    // RFC 8446 §4.1.2: legacy_compression_methods MUST be exactly [0x01, 0x00].
    let cm_end = pos.checked_add(2).ok_or(BridgeStatus::SchemaUnsupported)?;
    if handshake.get(pos..cm_end) != Some(&[0x01, 0x00]) {
        return Err(BridgeStatus::SchemaUnsupported);
    }
    pos = cm_end;

    let ext_total = read_u16_be(handshake, pos).ok_or(BridgeStatus::SchemaUnsupported)?;
    pos = pos.checked_add(2).ok_or(BridgeStatus::SchemaUnsupported)?;
    let ext_end = pos
        .checked_add(ext_total)
        .ok_or(BridgeStatus::SchemaUnsupported)?;
    if ext_end != body_end {
        return Err(BridgeStatus::SchemaUnsupported);
    }

    let mut seen_ext_types = BTreeSet::new();
    let mut seen_key_share_ext = false;
    let mut matched_share: Option<&[u8]> = None;

    while pos < ext_end {
        let ext_type = read_u16_be(handshake, pos).ok_or(BridgeStatus::SchemaUnsupported)?;
        let ext_len = read_u16_be(handshake, pos + 2).ok_or(BridgeStatus::SchemaUnsupported)?;
        if !seen_ext_types.insert(ext_type) {
            return Err(BridgeStatus::SchemaUnsupported);
        }
        pos = pos.checked_add(4).ok_or(BridgeStatus::SchemaUnsupported)?;
        let data_end = pos
            .checked_add(ext_len)
            .ok_or(BridgeStatus::SchemaUnsupported)?;
        if data_end > ext_end {
            return Err(BridgeStatus::SchemaUnsupported);
        }

        if ext_type == 0x0000 {
            // RFC 6066 §3: validate server_name list and reject empty/duplicate host_name entries.
            if ext_len < 5 {
                return Err(BridgeStatus::SchemaUnsupported);
            }
            let list_len = read_u16_be(handshake, pos).ok_or(BridgeStatus::SchemaUnsupported)?;
            if list_len < 3 || list_len.saturating_add(2) != ext_len {
                return Err(BridgeStatus::SchemaUnsupported);
            }
            let mut spos = pos + 2;
            let send = spos
                .checked_add(list_len)
                .ok_or(BridgeStatus::SchemaUnsupported)?;
            let mut seen_host_name = false;
            while spos < send {
                let name_type = *handshake.get(spos).ok_or(BridgeStatus::SchemaUnsupported)?;
                let host_len =
                    read_u16_be(handshake, spos + 1).ok_or(BridgeStatus::SchemaUnsupported)?;
                if name_type == 0x00 {
                    if seen_host_name || host_len == 0 {
                        return Err(BridgeStatus::SchemaUnsupported);
                    }
                    let host_end = spos
                        .checked_add(3)
                        .and_then(|n| n.checked_add(host_len))
                        .ok_or(BridgeStatus::SchemaUnsupported)?;
                    let host_bytes = handshake
                        .get(spos + 3..host_end)
                        .ok_or(BridgeStatus::SchemaUnsupported)?;
                    if !host_bytes.iter().all(|&b| (0x21..=0x7E).contains(&b)) {
                        return Err(BridgeStatus::SchemaUnsupported);
                    }
                    seen_host_name = true;
                }
                spos = spos
                    .checked_add(3)
                    .and_then(|n| n.checked_add(host_len))
                    .ok_or(BridgeStatus::SchemaUnsupported)?;
                if spos > send {
                    return Err(BridgeStatus::SchemaUnsupported);
                }
            }
            if spos != send || !seen_host_name {
                return Err(BridgeStatus::SchemaUnsupported);
            }
        } else if ext_type == 0x0015 {
            // RFC 7685 §3: every byte in the TLS padding extension must be 0x00.
            if !handshake[pos..data_end].iter().all(|&b| b == 0) {
                return Err(BridgeStatus::SchemaUnsupported);
            }
        } else if ext_type == 0x0033 {
            if seen_key_share_ext || ext_len < 2 {
                return Err(BridgeStatus::SchemaUnsupported);
            }
            seen_key_share_ext = true;
            let list_len = read_u16_be(handshake, pos).ok_or(BridgeStatus::SchemaUnsupported)?;
            if list_len.saturating_add(2) != ext_len {
                return Err(BridgeStatus::SchemaUnsupported);
            }
            let mut spos = pos + 2;
            let send = spos
                .checked_add(list_len)
                .ok_or(BridgeStatus::SchemaUnsupported)?;
            let mut seen_groups = BTreeSet::new();
            while spos < send {
                let group = read_u16_be(handshake, spos).ok_or(BridgeStatus::SchemaUnsupported)?;
                let key_len =
                    read_u16_be(handshake, spos + 2).ok_or(BridgeStatus::SchemaUnsupported)?;
                if key_len == 0 || !seen_groups.insert(group) {
                    return Err(BridgeStatus::SchemaUnsupported);
                }
                spos = spos.checked_add(4).ok_or(BridgeStatus::SchemaUnsupported)?;
                let key_end = spos
                    .checked_add(key_len)
                    .ok_or(BridgeStatus::SchemaUnsupported)?;
                if key_end > send {
                    return Err(BridgeStatus::SchemaUnsupported);
                }
                if group == usize::from(TLS_GROUP_X25519_MLKEM768) {
                    let share = handshake
                        .get(spos..key_end)
                        .ok_or(BridgeStatus::SchemaUnsupported)?;
                    validate_x25519_mlkem768_shares(share.len(), X25519MLKEM768_SERVER_SHARE_BYTES)
                        .map_err(|_| BridgeStatus::SchemaUnsupported)?;
                    if is_all_zero(&share[..1184]) || is_all_zero(&share[1184..]) {
                        return Err(BridgeStatus::SchemaUnsupported);
                    }
                    matched_share = Some(share);
                }
                spos = key_end;
            }
        }
        pos = data_end;
    }

    matched_share.ok_or(BridgeStatus::SchemaUnsupported)
}

/// Parses and validates the `X25519MLKEM768` (`1,216 B`) `key_share` from a `ClientHello` record.
pub fn parse_x25519_mlkem768_key_share(record: &[u8]) -> Result<&[u8], BridgeStatus> {
    if record.len() < 9
        || record[0] != 0x16
        || record[1] != 0x03
        || !matches!(record[2], 0x01 | 0x03)
    {
        return Err(BridgeStatus::SchemaUnsupported);
    }
    let rec_len = read_u16_be(record, 3).ok_or(BridgeStatus::SchemaUnsupported)?;
    if !(4..=MAX_TLS_PLAINTEXT_LEN).contains(&rec_len)
        || record.len() != 5usize.saturating_add(rec_len)
    {
        return Err(BridgeStatus::SchemaUnsupported);
    }
    parse_client_hello_handshake_key_share(&record[5..])
}

/// Splits a single TLS 1.3 handshake record into consecutive `0x16` `TLSPlaintext` fragments.
pub fn fragment_tls_handshake_records(
    record: &[u8],
    max_fragment_len: usize,
) -> Result<Vec<u8>, BridgeStatus> {
    if !(1..=MAX_TLS_PLAINTEXT_LEN).contains(&max_fragment_len) {
        return Err(BridgeStatus::SchemaUnsupported);
    }
    if record.len() < 9
        || record[0] != 0x16
        || record[1] != 0x03
        || !matches!(record[2], 0x01 | 0x03)
    {
        return Err(BridgeStatus::SchemaUnsupported);
    }
    let rec_len = read_u16_be(record, 3).ok_or(BridgeStatus::SchemaUnsupported)?;
    if !(4..=MAX_TLS_PLAINTEXT_LEN).contains(&rec_len)
        || record.len() != 5usize.saturating_add(rec_len)
    {
        return Err(BridgeStatus::SchemaUnsupported);
    }
    let payload = &record[5..];
    let chunk_count = payload.len().div_ceil(max_fragment_len);
    if chunk_count > MAX_BATCH_OPS {
        return Err(BridgeStatus::BatchTooLarge);
    }
    let mut out = Vec::with_capacity(payload.len().saturating_add(chunk_count * 5));
    for (idx, chunk) in payload.chunks(max_fragment_len).enumerate() {
        let minor = if idx == 0 { 0x01 } else { 0x03 };
        out.extend_from_slice(&[0x16, 0x03, minor]);
        push_u16_be(&mut out, chunk.len());
        out.extend_from_slice(chunk);
    }
    Ok(out)
}

/// Reassembles one or more consecutive TLS 1.3 `0x16` handshake records and extracts the
/// validated `X25519MLKEM768` (`1,216 B`) `key_share`.
pub fn parse_x25519_mlkem768_key_share_records(
    records: &[u8],
) -> Result<[u8; X25519MLKEM768_CLIENT_SHARE_BYTES], BridgeStatus> {
    if records.is_empty() {
        return Err(BridgeStatus::SchemaUnsupported);
    }
    let mut handshake = Vec::new();
    let mut offset = 0usize;
    let mut record_count = 0usize;

    while offset < records.len() {
        if record_count >= MAX_BATCH_OPS {
            return Err(BridgeStatus::BatchTooLarge);
        }
        let header_end = offset
            .checked_add(5)
            .ok_or(BridgeStatus::SchemaUnsupported)?;
        let header = records
            .get(offset..header_end)
            .ok_or(BridgeStatus::SchemaUnsupported)?;
        let minor_ok = if record_count == 0 {
            matches!(header[2], 0x01 | 0x03)
        } else {
            header[2] == 0x03
        };
        if header[0] != 0x16 || header[1] != 0x03 || !minor_ok {
            return Err(BridgeStatus::SchemaUnsupported);
        }
        let rec_len = read_u16_be(records, offset + 3).ok_or(BridgeStatus::SchemaUnsupported)?;
        if !(1..=MAX_TLS_PLAINTEXT_LEN).contains(&rec_len) {
            return Err(BridgeStatus::SchemaUnsupported);
        }
        let frag_end = header_end
            .checked_add(rec_len)
            .ok_or(BridgeStatus::SchemaUnsupported)?;
        if frag_end > records.len() {
            return Err(BridgeStatus::SchemaUnsupported);
        }
        let next_len = handshake
            .len()
            .checked_add(rec_len)
            .ok_or(BridgeStatus::SchemaUnsupported)?;
        if next_len > MAX_TLS_CLIENT_HELLO_BYTES {
            return Err(BridgeStatus::SchemaUnsupported);
        }
        handshake.extend_from_slice(&records[header_end..frag_end]);
        offset = frag_end;
        record_count += 1;
    }

    let share = parse_client_hello_handshake_key_share(&handshake)?;
    share
        .try_into()
        .map_err(|_| BridgeStatus::SchemaUnsupported)
}

/// Splits a `ClientHello` payload into MTU-sized segments respecting transport overhead.
pub fn segment_client_hello(payload: &[u8], mtu: usize) -> Result<Vec<Vec<u8>>, BridgeStatus> {
    if payload.is_empty() || mtu < IPV6_MIN_MTU {
        return Err(BridgeStatus::SchemaUnsupported);
    }
    let max_seg = mtu - TRANSPORT_HEADER_OVERHEAD;
    if payload.len().div_ceil(max_seg) > MAX_BATCH_OPS {
        return Err(BridgeStatus::BatchTooLarge);
    }
    let segments: Vec<Vec<u8>> = payload.chunks(max_seg).map(|c| c.to_vec()).collect();
    Ok(segments)
}

/// Transfers a multi-segment `ClientHello` through [`FoundationHost`] and validates reassembly.
pub fn transfer_client_hello_over_host<const SLOTS: usize>(
    host: &mut FoundationHost<SLOTS>,
    payload: &[u8],
    mtu: usize,
    flags: u32,
) -> Result<(usize, Vec<u8>), BridgeStatus> {
    let segments = segment_client_hello(payload, mtu)?;
    if (flags & crate::runtime::FLAG_SECRET_IN_ARENA) != 0 {
        return Err(BridgeStatus::SecretDenied);
    }
    let lease = host.open_stream()?;
    let mut reassembled = Vec::with_capacity(payload.len());

    for (idx, seg) in segments.iter().enumerate() {
        let len_u32 = u32::try_from(seg.len()).map_err(|_| BridgeStatus::BatchTooLarge)?;
        let epoch = u32::try_from(idx).unwrap_or(u32::MAX);
        if let Err(err) = host.submit_stream_frame(StreamFrameMeta {
            lease_raw: lease.raw(),
            stream_id: 1,
            payload_len: len_u32,
            flags,
            epoch,
        }) {
            let _ = host.begin_stream_drain(lease);
            let _ = host.complete_stream_drain(lease);
            return Err(err);
        }
        reassembled.extend_from_slice(seg);
    }

    host.begin_stream_drain(lease)?;
    host.complete_stream_drain(lease)?;
    let _share = parse_x25519_mlkem768_key_share_records(&reassembled)?;
    Ok((segments.len(), reassembled))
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

fn match_bearer_prefix(rest: &str) -> Option<usize> {
    if !starts_with_ignore_ascii_case(rest, "bearer") {
        return None;
    }
    let bytes = rest.as_bytes();
    if !matches!(bytes.get(6), Some(b' ' | b'\t')) {
        return None;
    }
    let mut prefix_len = 6usize;
    while matches!(bytes.get(prefix_len), Some(b' ' | b'\t')) {
        prefix_len += 1;
    }
    Some(prefix_len)
}

fn is_bearer_word_boundary(raw: &str, cursor: usize) -> bool {
    cursor == 0
        || !matches!(
            raw.as_bytes()[cursor - 1],
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'_'
        )
}

fn contains_secret_canary_plain(text: &str) -> bool {
    if SECRET_CANARY_PREFIXES
        .iter()
        .filter(|p| **p != "Bearer ")
        .any(|p| find_ignore_ascii_case(text, p).is_some())
    {
        return true;
    }
    text.char_indices().any(|(idx, _)| {
        is_bearer_word_boundary(text, idx) && match_bearer_prefix(&text[idx..]).is_some()
    })
}

/// Returns `true` when `text` contains any unredacted `K-INV-12` canary prefix.
pub fn contains_secret_canary(text: &str) -> bool {
    if contains_secret_canary_plain(text) {
        return true;
    }
    let normalized = normalize_for_canary_scan(text);
    if contains_secret_canary_plain(&normalized) {
        return true;
    }
    let soft_normalized = normalize_for_canary_scan_inner(text, true);
    if contains_secret_canary_plain(&soft_normalized) {
        return true;
    }
    let body_preserved = strip_escapes_preserve_body_inner(text, false);
    if contains_secret_canary_plain(&body_preserved) {
        return true;
    }
    let soft_body_preserved = strip_escapes_preserve_body_inner(text, true);
    if contains_secret_canary_plain(&soft_body_preserved) {
        return true;
    }
    let controls_stripped = strip_controls_and_invisibles(text);
    contains_secret_canary_plain(&controls_stripped)
}

fn push_plain(out: &mut String, chunk: &str, strip_plain: bool, preserve_bare_esc_tail: bool) {
    if strip_plain {
        out.push_str(&normalize_for_canary_scan_inner(
            chunk,
            preserve_bare_esc_tail,
        ));
    } else {
        out.push_str(chunk);
    }
}

fn is_token_delimiter(c: char) -> bool {
    c.is_whitespace()
        || matches!(
            c,
            ',' | ';' | ')' | ']' | '}' | '\'' | '"' | '\n' | '\r' | '\t'
        )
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
                while i < bytes.len() && (b' '..=b'/').contains(&bytes[i]) {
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
            while i < bytes.len() && (b' '..=b'/').contains(&bytes[i]) {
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
        Some(b' '..=b'/') => {
            while i < bytes.len() && (b' '..=b'/').contains(&bytes[i]) {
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
        if is_token_delimiter(ch) {
            return pos;
        }
        pos += ch.len_utf8();
    }
    after_prefix.len()
}

fn scrub_telemetry_pass(raw: &str, strip_plain: bool, preserve_bare_esc_tail: bool) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut plain_start = 0usize;
    let mut cursor = 0usize;
    while cursor < raw.len() {
        let rest = &raw[cursor..];
        if (cursor == plain_start || is_bearer_word_boundary(raw, cursor))
            && let Some(bearer_prefix_len) = match_bearer_prefix(rest)
        {
            push_plain(
                &mut out,
                &raw[plain_start..cursor],
                strip_plain,
                preserve_bare_esc_tail,
            );
            let after_prefix = &rest[bearer_prefix_len..];
            let mut esc_lead = 0usize;
            while let Some(step) = skip_ansi_escape_prefix(&after_prefix[esc_lead..]) {
                esc_lead += step;
            }
            let after_lead = &after_prefix[esc_lead..];
            let end_rel = if match_bearer_prefix(after_lead).is_some()
                || starts_with_ignore_ascii_case(after_lead, "-----BEGIN ")
            {
                esc_lead
            } else {
                find_secret_token_end(after_prefix)
            };
            out.push_str(TELEMETRY_REDACTED_TAG);
            cursor += bearer_prefix_len + end_rel;
            plain_start = cursor;
            continue;
        }
        let mut matched: Option<&str> = None;
        for prefix in SECRET_CANARY_PREFIXES {
            if *prefix != "Bearer " && starts_with_ignore_ascii_case(rest, prefix) {
                matched = Some(prefix);
                break;
            }
        }
        if let Some(prefix) = matched {
            push_plain(
                &mut out,
                &raw[plain_start..cursor],
                strip_plain,
                preserve_bare_esc_tail,
            );
            let after_prefix = &rest[prefix.len()..];
            let skip = if prefix == "-----BEGIN " {
                if let Some(end_idx) = find_ignore_ascii_case(after_prefix, "-----END ") {
                    let tail = &after_prefix[end_idx + "-----END ".len()..];
                    if let Some(close_dashes) = tail.find("-----") {
                        prefix.len() + end_idx + "-----END ".len() + close_dashes + 5
                    } else {
                        rest.len()
                    }
                } else {
                    rest.len()
                }
            } else {
                prefix.len() + find_secret_token_end(after_prefix)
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
        &raw[plain_start..],
        strip_plain,
        preserve_bare_esc_tail,
    );
    out
}

/// Scrubs `K-INV-12` canary prefixes and PEM blocks from telemetry strings.
pub fn scrub_telemetry_record(raw: &str) -> String {
    let normalized = strip_non_escape_invisibles(raw);
    let std_first = scrub_telemetry_pass(&normalized, true, false);
    let std_scrubbed = scrub_telemetry_pass(&std_first, false, false);

    let soft_first = scrub_telemetry_pass(&normalized, true, true);
    let soft_scrubbed = scrub_telemetry_pass(&soft_first, false, true);

    if soft_scrubbed.matches(TELEMETRY_REDACTED_TAG).count()
        > std_scrubbed.matches(TELEMETRY_REDACTED_TAG).count()
    {
        soft_scrubbed
    } else {
        std_scrubbed
    }
}

#[cfg(test)]
mod pqc_mtu_hardening_tests {
    use super::*;

    #[test]
    fn rejects_all_zero_key_share_components() {
        let mut zero_x25519 = [0x42u8; X25519MLKEM768_CLIENT_SHARE_BYTES];
        zero_x25519[1184..].fill(0);
        let rec1 = build_x25519_mlkem768_client_hello("api.sharbh.dev", &zero_x25519, 0);
        assert_eq!(
            parse_x25519_mlkem768_key_share(&rec1),
            Err(BridgeStatus::SchemaUnsupported)
        );

        let mut zero_mlkem = [0x42u8; X25519MLKEM768_CLIENT_SHARE_BYTES];
        zero_mlkem[..1184].fill(0);
        let rec2 = build_x25519_mlkem768_client_hello("api.sharbh.dev", &zero_mlkem, 0);
        assert_eq!(
            parse_x25519_mlkem768_key_share(&rec2),
            Err(BridgeStatus::SchemaUnsupported)
        );

        let good = [0x42u8; X25519MLKEM768_CLIENT_SHARE_BYTES];
        let rec_ok = build_x25519_mlkem768_client_hello("api.sharbh.dev", &good, 0);
        assert_eq!(
            parse_x25519_mlkem768_key_share(&rec_ok),
            Ok(good.as_slice())
        );
    }

    #[test]
    fn scrubs_ansi_invisible_and_lowercase_canaries() {
        let obf = "leak=srx-pqc-sk1:\u{200b}deadbeef and \x1b[31mghp_\x1b[0msecret123";
        assert!(contains_secret_canary(obf));
        let scrubbed = scrub_telemetry_record(obf);
        assert!(!contains_secret_canary(&scrubbed));
        assert!(!scrubbed.contains("deadbeef"));
        assert!(!scrubbed.contains("secret123"));

        let pem = "-----begin private key-----\nSECRET\n-----end private key-----";
        assert!(contains_secret_canary(pem));
        let scrubbed_pem = scrub_telemetry_record(pem);
        assert!(!scrubbed_pem.contains("SECRET"));
    }

    #[test]
    fn client_hello_rejects_bad_version_oversized_sid_empty_cm_and_duplicate_ext() {
        let good = [0x42u8; X25519MLKEM768_CLIENT_SHARE_BYTES];
        let mut bad_ver = build_x25519_mlkem768_client_hello("api.sharbh.dev", &good, 0);
        bad_ver[10] = 0x01;
        assert_eq!(
            parse_x25519_mlkem768_key_share(&bad_ver),
            Err(BridgeStatus::SchemaUnsupported)
        );

        let mut body = vec![0x03, 0x03];
        body.extend_from_slice(&[0u8; 32]);
        body.push(33); // sid_len > 32
        body.extend_from_slice(&[0u8; 33]);
        body.extend_from_slice(&[0x00, 0x02, 0x13, 0x01, 0x01, 0x00, 0x00, 0x00]);
        let hs_len = body.len() as u32;
        let rec_len = (hs_len + 4) as u16;
        let mut bad_sid = vec![0x16, 0x03, 0x01];
        bad_sid.extend_from_slice(&rec_len.to_be_bytes());
        bad_sid.push(0x01);
        bad_sid.extend_from_slice(&hs_len.to_be_bytes()[1..4]);
        bad_sid.extend_from_slice(&body);
        assert_eq!(
            parse_x25519_mlkem768_key_share(&bad_sid),
            Err(BridgeStatus::SchemaUnsupported)
        );

        let mut bad_cm_body = vec![0x03, 0x03];
        bad_cm_body.extend_from_slice(&[0u8; 32]);
        bad_cm_body.push(0); // sid_len = 0
        bad_cm_body.extend_from_slice(&[0x00, 0x02, 0x13, 0x01, 0x00, 0x00, 0x00]); // cm_len = 0
        let cm_hs_len = bad_cm_body.len() as u32;
        let cm_rec_len = (cm_hs_len + 4) as u16;
        let mut bad_cm = vec![0x16, 0x03, 0x01];
        bad_cm.extend_from_slice(&cm_rec_len.to_be_bytes());
        bad_cm.push(0x01);
        bad_cm.extend_from_slice(&cm_hs_len.to_be_bytes()[1..4]);
        bad_cm.extend_from_slice(&bad_cm_body);
        assert_eq!(
            parse_x25519_mlkem768_key_share(&bad_cm),
            Err(BridgeStatus::SchemaUnsupported)
        );

        // Append a duplicate padding extension (0x0015) and update header lengths.
        let mut dup_ext = build_x25519_mlkem768_client_hello("api.sharbh.dev", &good, 4);
        dup_ext.extend_from_slice(&[0x00, 0x15, 0x00, 0x00]);
        let new_rec_len = (dup_ext.len() - 5) as u16;
        let new_hs_len = (dup_ext.len() - 9) as u32;
        dup_ext[3..5].copy_from_slice(&new_rec_len.to_be_bytes());
        dup_ext[6..9].copy_from_slice(&new_hs_len.to_be_bytes()[1..4]);
        let ext_total_off = 9 + 34 + 1 + 2 + 2 + 2;
        let old_ext_total =
            u16::from_be_bytes([dup_ext[ext_total_off], dup_ext[ext_total_off + 1]]);
        dup_ext[ext_total_off..ext_total_off + 2]
            .copy_from_slice(&(old_ext_total + 4).to_be_bytes());
        assert_eq!(
            parse_x25519_mlkem768_key_share(&dup_ext),
            Err(BridgeStatus::SchemaUnsupported)
        );
    }

    #[test]
    fn scrubs_nul_backspace_and_osc_split_canaries() {
        let nul_split = "tok=SRX-PQC\0-SK1:secret_nul_val";
        let bs_split = "tok=ghp_\x08deadbeef1234";
        let osc_bel = "tok=sk\x1b]0;title\x07_live_osc_bel_secret";
        let osc_st = "tok=SRX-SEC\x1b]8;;https://ex.com\x1b\\RET:osc_st_secret";

        for raw in [nul_split, bs_split, osc_bel, osc_st] {
            assert!(contains_secret_canary(raw), "missed canary: {raw:?}");
            let scrubbed = scrub_telemetry_record(raw);
            assert!(
                !contains_secret_canary(&scrubbed),
                "canary leaked after scrub: {scrubbed:?}"
            );
            assert!(scrubbed.contains(TELEMETRY_REDACTED_TAG));
        }
    }

    #[test]
    fn scrubs_multi_space_and_tab_bearer_and_enforces_tls_padding_and_sni_chars() {
        let multi = "auth=Bearer  secret_two_spaces, next=Bearer\tsecret_tab_val";
        assert!(contains_secret_canary(multi));
        assert!(contains_secret_canary("Bearer\tjust_tab_secret"));
        let scrubbed = scrub_telemetry_record(multi);
        assert!(!scrubbed.contains("secret_two_spaces"));
        assert!(!scrubbed.contains("secret_tab_val"));
        assert!(!contains_secret_canary(&scrubbed));
        assert!(scrubbed.contains(TELEMETRY_REDACTED_TAG));

        // Non-zero byte in TLS padding extension 0x0015 violates RFC 7685 §3.
        let good = [0x42u8; X25519MLKEM768_CLIENT_SHARE_BYTES];
        let mut bad_pad = build_x25519_mlkem768_client_hello("api.sharbh.dev", &good, 8);
        let last_idx = bad_pad.len() - 1;
        bad_pad[last_idx] = 0x01;
        assert_eq!(
            parse_x25519_mlkem768_key_share(&bad_pad),
            Err(BridgeStatus::SchemaUnsupported)
        );

        // Control/whitespace byte inside SNI host_name violates RFC 6066 §3.
        let bad_sni = build_x25519_mlkem768_client_hello("bad host\0.dev", &good, 0);
        assert_eq!(
            parse_x25519_mlkem768_key_share(&bad_sni),
            Err(BridgeStatus::SchemaUnsupported)
        );

        // Pre-reject FLAG_SECRET_IN_ARENA without consuming stream slots when pool is empty.
        let mut host = FoundationHost::<1>::new();
        let occupied = host.open_stream();
        assert!(occupied.is_ok());
        let ok_rec = build_x25519_mlkem768_client_hello("api.sharbh.dev", &good, 0);
        assert_eq!(
            transfer_client_hello_over_host(
                &mut host,
                &ok_rec,
                IPV6_MIN_MTU,
                crate::runtime::FLAG_SECRET_IN_ARENA,
            ),
            Err(BridgeStatus::SecretDenied)
        );
    }

    #[test]
    fn client_hello_enforces_rfc8446_compression_unique_groups_and_empty_sni() {
        let good = [0x42u8; X25519MLKEM768_CLIENT_SHARE_BYTES];

        // Non-null legacy_compression_methods [0x01, 0x01] rejected (RFC 8446 §4.1.2).
        let mut non_null_cm = build_x25519_mlkem768_client_hello("api.sharbh.dev", &good, 0);
        let cm_off = 9 + 34 + 1 + 2 + 2;
        assert_eq!(&non_null_cm[cm_off..cm_off + 2], &[0x01, 0x00]);
        non_null_cm[cm_off + 1] = 0x01;
        assert_eq!(
            parse_x25519_mlkem768_key_share(&non_null_cm),
            Err(BridgeStatus::SchemaUnsupported)
        );

        // Multi-byte legacy_compression_methods [0x02, 0x00, 0x01] rejected.
        let mut multi_cm = build_x25519_mlkem768_client_hello("api.sharbh.dev", &good, 0);
        multi_cm[cm_off] = 0x02;
        multi_cm.insert(cm_off + 2, 0x01);
        let new_rec_len = (multi_cm.len() - 5) as u16;
        let new_hs_len = (multi_cm.len() - 9) as u32;
        multi_cm[3..5].copy_from_slice(&new_rec_len.to_be_bytes());
        multi_cm[6..9].copy_from_slice(&new_hs_len.to_be_bytes()[1..4]);
        assert_eq!(
            parse_x25519_mlkem768_key_share(&multi_cm),
            Err(BridgeStatus::SchemaUnsupported)
        );

        // Duplicate non-PQC NamedGroup (0x001d twice) and zero-length key_exchange rejected.
        let mut ks_entries = Vec::new();
        // Entry 1: X25519 (0x001d), 32 bytes.
        ks_entries.extend_from_slice(&[0x00, 0x1d, 0x00, 0x20]);
        ks_entries.extend_from_slice(&[0x11u8; 32]);
        // Entry 2: duplicate X25519 (0x001d), 32 bytes.
        ks_entries.extend_from_slice(&[0x00, 0x1d, 0x00, 0x20]);
        ks_entries.extend_from_slice(&[0x22u8; 32]);
        // Entry 3: valid X25519MLKEM768.
        ks_entries.extend_from_slice(&TLS_GROUP_X25519_MLKEM768.to_be_bytes());
        ks_entries.extend_from_slice(&(good.len() as u16).to_be_bytes());
        ks_entries.extend_from_slice(&good);
        let dup_group_rec = wrap_single_key_share_client_hello(&ks_entries);
        assert_eq!(
            parse_x25519_mlkem768_key_share(&dup_group_rec),
            Err(BridgeStatus::SchemaUnsupported)
        );

        let mut empty_entry = Vec::new();
        empty_entry.extend_from_slice(&[0x00, 0x1d, 0x00, 0x00]); // empty key_exchange
        empty_entry.extend_from_slice(&TLS_GROUP_X25519_MLKEM768.to_be_bytes());
        empty_entry.extend_from_slice(&(good.len() as u16).to_be_bytes());
        empty_entry.extend_from_slice(&good);
        let empty_key_rec = wrap_single_key_share_client_hello(&empty_entry);
        assert_eq!(
            parse_x25519_mlkem768_key_share(&empty_key_rec),
            Err(BridgeStatus::SchemaUnsupported)
        );

        // Empty SNI omits RFC 6066-invalid zero-length server_name extension and parses cleanly.
        let empty_sni = build_x25519_mlkem768_client_hello("", &good, 0);
        assert_eq!(
            parse_x25519_mlkem768_key_share(&empty_sni),
            Ok(good.as_slice())
        );
        // First extension type right after ext_total must be key_share (0x0033), not 0x0000.
        let first_ext_off = 9 + 34 + 1 + 2 + 2 + 2 + 2;
        assert_eq!(&empty_sni[first_ext_off..first_ext_off + 2], &[0x00, 0x33]);
    }

    fn wrap_single_key_share_client_hello(ks_entries: &[u8]) -> Vec<u8> {
        let mut exts = Vec::new();
        push_u16_be(&mut exts, 0x0033);
        push_u16_be(&mut exts, 2 + ks_entries.len());
        push_u16_be(&mut exts, ks_entries.len());
        exts.extend_from_slice(ks_entries);
        let mut body = vec![0x03, 0x03];
        body.extend_from_slice(&[0x55u8; 32]);
        body.push(0x00);
        body.extend_from_slice(&[0x00, 0x02, 0x13, 0x01, 0x01, 0x00]);
        push_u16_be(&mut body, exts.len());
        body.extend_from_slice(&exts);
        let mut rec = vec![0x16, 0x03, 0x01];
        push_u16_be(&mut rec, 4 + body.len());
        rec.push(0x01);
        push_u24_be(&mut rec, body.len());
        rec.extend_from_slice(&body);
        rec
    }

    #[test]
    fn scrubs_c1_ansi_and_unicode_filler_split_canaries() {
        let c1_csi = "tok=ghp\u{009B}31m_c1_csi_secret";
        let c1_osc = "tok=SRX-PQC-\u{009D}0;title\u{009C}SK1:c1_osc_secret";
        let hangul_filler = "tok=sk_live\u{3164}_filler_secret";
        let mongolian_sep = "tok=SRX-SEC\u{180E}RET:mvs_secret";
        let line_sep = "tok=AK\u{2028}IAIOSFODNN7EXAMPLE";

        for raw in [c1_csi, c1_osc, hangul_filler, mongolian_sep, line_sep] {
            assert!(contains_secret_canary(raw), "missed canary: {raw:?}");
            let scrubbed = scrub_telemetry_record(raw);
            assert!(
                !contains_secret_canary(&scrubbed),
                "canary leaked after scrub: {scrubbed:?}"
            );
            assert!(scrubbed.contains(TELEMETRY_REDACTED_TAG));
        }
    }

    #[test]
    fn scrubs_cr_split_and_bearer_canaries() {
        let cr_split = "tok=SRX-PQC-\rSK1:cr_secret_val";
        let bearer = "hdr=Bearer eyJ_bridge_secret_123";
        let ansi_bearer = "hdr=Bea\x1b[31mrer eyJ_ansi_bearer_456";
        let cr_bearer = "hdr=Bea\rrer eyJ_cr_bearer_789";

        for (raw, leak) in [
            (cr_split, "cr_secret_val"),
            (bearer, "eyJ_bridge_secret_123"),
            (ansi_bearer, "eyJ_ansi_bearer_456"),
            (cr_bearer, "eyJ_cr_bearer_789"),
        ] {
            assert!(contains_secret_canary(raw), "missed canary: {raw:?}");
            let scrubbed = scrub_telemetry_record(raw);
            assert!(
                !contains_secret_canary(&scrubbed),
                "canary leaked after scrub: {scrubbed:?}"
            );
            assert!(!scrubbed.contains(leak), "tail leaked: {scrubbed:?}");
            assert!(!scrubbed.contains('\r'));
            assert!(!scrubbed.contains('\x1b'));
            assert!(scrubbed.contains(TELEMETRY_REDACTED_TAG));
        }
    }

    #[test]
    fn scrub_and_canary_block_csi_esc_clipping_and_bearer_word_boundary() {
        for sample in [
            "\x1b[AKIA1234567890ABCDEF",
            "\u{009B}SRX-PQC-SK1:csi_canary",
            "\x1bSRX-PQC-SK1:esc_canary",
            "auth_bearer Bearer secret_jwt",
        ] {
            assert!(
                contains_secret_canary(sample),
                "expected canary match for {sample:?}"
            );
        }
        for sample in [
            "\x1b[AKIA1234567890ABCDEF",
            "\u{009B}SRX-PQC-SK1:csi_canary",
            "\x1bSRX-PQC-SK1:esc_canary",
            "\x1b[Bearer tok_csi",
            "\x1b[31mBearer tok_sgr",
        ] {
            assert_eq!(
                scrub_telemetry_record(sample),
                TELEMETRY_REDACTED_TAG,
                "failed scrubbing {sample:?}"
            );
        }
        assert_eq!(
            scrub_telemetry_record("a\u{009B}SRX-PQC-SK1:tok1 ghp_\x1b[31mtok2"),
            "a[REDACTED:K-INV-12] [REDACTED:K-INV-12]"
        );
        assert_eq!(
            scrub_telemetry_record("tok_cli_bearer Bearer  multi_cli_tok"),
            "tok_cli_bearer [REDACTED:K-INV-12]"
        );
        assert_eq!(
            scrub_telemetry_record("auth_bearer Bearer secret_jwt"),
            "auth_bearer [REDACTED:K-INV-12]"
        );
        assert_eq!(
            scrub_telemetry_record("hdr=Bearer tok_eq"),
            "hdr=[REDACTED:K-INV-12]"
        );
    }

    fn wrap_client_hello_with_exts(exts: &[u8]) -> Vec<u8> {
        let mut body = vec![0x03, 0x03];
        body.extend_from_slice(&[0x55u8; 32]);
        body.push(0x00);
        body.extend_from_slice(&[0x00, 0x02, 0x13, 0x01, 0x01, 0x00]);
        push_u16_be(&mut body, exts.len());
        body.extend_from_slice(exts);
        let mut rec = vec![0x16, 0x03, 0x01];
        push_u16_be(&mut rec, 4 + body.len());
        rec.push(0x01);
        push_u24_be(&mut rec, body.len());
        rec.extend_from_slice(&body);
        rec
    }

    #[test]
    fn build_caps_padding_within_tls_plaintext_limit() {
        let good = [0x42u8; X25519MLKEM768_CLIENT_SHARE_BYTES];
        let max_rec = build_x25519_mlkem768_client_hello("api.sharbh.dev", &good, usize::MAX);
        let rec_len = max_rec.len().saturating_sub(5);
        assert!(rec_len <= MAX_TLS_PLAINTEXT_LEN);
        assert_eq!(rec_len, MAX_TLS_PLAINTEXT_LEN);
        assert_eq!(
            parse_x25519_mlkem768_key_share(&max_rec),
            Ok(good.as_slice())
        );

        let oversized_len = MAX_TLS_PLAINTEXT_LEN + 1;
        let mut oversized = vec![0x16, 0x03, 0x01];
        push_u16_be(&mut oversized, oversized_len);
        oversized.push(0x01);
        push_u24_be(&mut oversized, oversized_len - 4);
        oversized.resize(5 + oversized_len, 0u8);
        assert_eq!(
            parse_x25519_mlkem768_key_share(&oversized),
            Err(BridgeStatus::SchemaUnsupported)
        );
    }

    #[test]
    fn multi_record_tls_fragmented_client_hello_roundtrips_and_rejects_malformed()
    -> Result<(), BridgeStatus> {
        let good = [0x42u8; X25519MLKEM768_CLIENT_SHARE_BYTES];
        let hello = build_x25519_mlkem768_client_hello("relay.sharbh.local", &good, 256);

        let frag = fragment_tls_handshake_records(&hello, 512)?;
        assert!(frag.len() > hello.len());
        assert_eq!(parse_x25519_mlkem768_key_share_records(&frag), Ok(good));

        let mut host = FoundationHost::<4>::new();
        let (segs, reassembled) =
            transfer_client_hello_over_host(&mut host, &frag, IPV6_MIN_MTU, 0)?;
        assert!(segs >= 2);
        assert_eq!(reassembled, frag);

        // Single-record legacy_record_version 0x0303 parses; 0x0302 and 0x0304 fail closed.
        let mut v0303 = hello.clone();
        v0303[2] = 0x03;
        assert_eq!(parse_x25519_mlkem768_key_share(&v0303), Ok(good.as_slice()));
        for bad_minor in [0x02u8, 0x04u8] {
            let mut bad = hello.clone();
            bad[2] = bad_minor;
            assert_eq!(
                parse_x25519_mlkem768_key_share(&bad),
                Err(BridgeStatus::SchemaUnsupported)
            );
        }

        // Empty slice fails closed.
        assert_eq!(
            parse_x25519_mlkem768_key_share_records(&[]),
            Err(BridgeStatus::SchemaUnsupported)
        );

        // Zero-length 0x16 fragment inserted between valid fragments fails closed.
        let first_len = read_u16_be(&frag, 3).ok_or(BridgeStatus::SchemaUnsupported)?;
        let split_at = 5 + first_len;
        let mut with_empty = Vec::with_capacity(frag.len() + 5);
        with_empty.extend_from_slice(&frag[..split_at]);
        with_empty.extend_from_slice(&[0x16, 0x03, 0x03, 0x00, 0x00]);
        with_empty.extend_from_slice(&frag[split_at..]);
        assert_eq!(
            parse_x25519_mlkem768_key_share_records(&with_empty),
            Err(BridgeStatus::SchemaUnsupported)
        );

        // Interleaved 0x17 application_data record fails closed.
        let mut with_app = Vec::with_capacity(frag.len() + 6);
        with_app.extend_from_slice(&frag[..split_at]);
        with_app.extend_from_slice(&[0x17, 0x03, 0x03, 0x00, 0x01, 0xAA]);
        with_app.extend_from_slice(&frag[split_at..]);
        assert_eq!(
            parse_x25519_mlkem768_key_share_records(&with_app),
            Err(BridgeStatus::SchemaUnsupported)
        );

        // Truncated trailing record fails closed.
        assert_eq!(
            parse_x25519_mlkem768_key_share_records(&frag[..frag.len() - 1]),
            Err(BridgeStatus::SchemaUnsupported)
        );

        // Exceeding MAX_BATCH_OPS fragments fails closed with BatchTooLarge.
        let mut too_many = Vec::with_capacity((MAX_BATCH_OPS + 1) * 6);
        for idx in 0..=MAX_BATCH_OPS {
            let minor = if idx == 0 { 0x01 } else { 0x03 };
            too_many.extend_from_slice(&[0x16, 0x03, minor, 0x00, 0x01, 0x00]);
        }
        assert_eq!(
            parse_x25519_mlkem768_key_share_records(&too_many),
            Err(BridgeStatus::BatchTooLarge)
        );

        // Oversized fragment (> MAX_TLS_PLAINTEXT_LEN) fails closed.
        let oversized_len = MAX_TLS_PLAINTEXT_LEN + 1;
        let mut oversized = vec![0x16, 0x03, 0x01];
        push_u16_be(&mut oversized, oversized_len);
        oversized.resize(5 + oversized_len, 0u8);
        assert_eq!(
            parse_x25519_mlkem768_key_share_records(&oversized),
            Err(BridgeStatus::SchemaUnsupported)
        );

        // fragment_tls_handshake_records bounds checks.
        assert_eq!(
            fragment_tls_handshake_records(&hello, 0),
            Err(BridgeStatus::SchemaUnsupported)
        );
        assert_eq!(
            fragment_tls_handshake_records(&hello, MAX_TLS_PLAINTEXT_LEN + 1),
            Err(BridgeStatus::SchemaUnsupported)
        );
        assert_eq!(
            fragment_tls_handshake_records(&hello, 1),
            Err(BridgeStatus::BatchTooLarge)
        );
        Ok(())
    }

    #[test]
    fn client_hello_rejects_malformed_sni_extension() {
        let good = [0x42u8; X25519MLKEM768_CLIENT_SHARE_BYTES];
        let mut key_share = Vec::new();
        let entry_len = 2 + 2 + good.len();
        push_u16_be(&mut key_share, 0x0033);
        push_u16_be(&mut key_share, 2 + entry_len);
        push_u16_be(&mut key_share, entry_len);
        push_u16_be(&mut key_share, usize::from(TLS_GROUP_X25519_MLKEM768));
        push_u16_be(&mut key_share, good.len());
        key_share.extend_from_slice(&good);

        // Zero-length host_name inside server_name extension.
        let mut empty_host_exts = vec![0x00, 0x00, 0x00, 0x05, 0x00, 0x03, 0x00, 0x00, 0x00];
        empty_host_exts.extend_from_slice(&key_share);
        let empty_host_rec = wrap_client_hello_with_exts(&empty_host_exts);
        assert_eq!(
            parse_x25519_mlkem768_key_share(&empty_host_rec),
            Err(BridgeStatus::SchemaUnsupported)
        );

        // Duplicate host_name entries inside server_name list.
        let host_a = b"a.example";
        let host_b = b"b.example";
        let list_len = (1 + 2 + host_a.len()) + (1 + 2 + host_b.len());
        let mut dup_sni_exts = Vec::new();
        push_u16_be(&mut dup_sni_exts, 0x0000);
        push_u16_be(&mut dup_sni_exts, 2 + list_len);
        push_u16_be(&mut dup_sni_exts, list_len);
        dup_sni_exts.push(0x00);
        push_u16_be(&mut dup_sni_exts, host_a.len());
        dup_sni_exts.extend_from_slice(host_a);
        dup_sni_exts.push(0x00);
        push_u16_be(&mut dup_sni_exts, host_b.len());
        dup_sni_exts.extend_from_slice(host_b);
        dup_sni_exts.extend_from_slice(&key_share);
        let dup_sni_rec = wrap_client_hello_with_exts(&dup_sni_exts);
        assert_eq!(
            parse_x25519_mlkem768_key_share(&dup_sni_rec),
            Err(BridgeStatus::SchemaUnsupported)
        );

        // Truncated server_name_list (host_len exceeds list_len).
        let mut trunc_sni_exts = vec![
            0x00, 0x00, 0x00, 0x06, // ext_len = 6
            0x00, 0x04, // list_len = 4
            0x00, // host_name
            0x00, 0x05, // host_len = 5 (overflows list_len)
            b'a',
        ];
        trunc_sni_exts.extend_from_slice(&key_share);
        let trunc_sni_rec = wrap_client_hello_with_exts(&trunc_sni_exts);
        assert_eq!(
            parse_x25519_mlkem768_key_share(&trunc_sni_rec),
            Err(BridgeStatus::SchemaUnsupported)
        );
    }

    #[test]
    fn interlinear_annotation_chars_cannot_bypass_canary_or_scrub() {
        let raw = "SRX-PQC-\u{FFF9}SK1:ia_secret Bea\u{FFFB}rer ia_jwt";
        assert!(contains_secret_canary(raw));
        let scrubbed = scrub_telemetry_record(raw);
        for forbidden in ["\u{FFF9}", "\u{FFFB}", "ia_secret", "ia_jwt"] {
            assert!(
                !scrubbed.contains(forbidden),
                "unexpected {forbidden:?} in {scrubbed:?}"
            );
        }
        assert_eq!(scrubbed.matches(TELEMETRY_REDACTED_TAG).count(), 2);
    }

    #[test]
    fn malformed_csi_nf_bare_esc_and_cf_cannot_bypass_canary_or_scrub() {
        for (raw, leak) in [
            ("\x1b[31\nsk_live_csi_nl", "sk_live_csi_nl"),
            ("\u{009B}31 sk_live_c1_sp", "sk_live_c1_sp"),
            ("SRX-PQC-\x1b(BSK1:nf_secret", "nf_secret"),
            ("\x1b\nsk_live_bare_esc", "sk_live_bare_esc"),
            ("\x1b\x1b[31mghp_double_esc", "ghp_double_esc"),
            ("sk_\u{180B}live_mvs_secret", "mvs_secret"),
            ("ghp_\u{1BCA0}shorthand_secret", "shorthand_secret"),
            ("AK\u{1D173}IAIOSFODNN7EXAMPLE", "IOSFODNN7EXAMPLE"),
        ] {
            assert!(contains_secret_canary(raw), "missed canary: {raw:?}");
            let scrubbed = scrub_telemetry_record(raw);
            assert!(
                !contains_secret_canary(&scrubbed) && !scrubbed.contains(leak),
                "canary leaked in {scrubbed:?} from {raw:?}"
            );
            assert!(scrubbed.contains(TELEMETRY_REDACTED_TAG));
        }
    }

    #[test]
    fn csi_and_esc_prefixed_canaries_are_detected_and_redacted_without_clipping() {
        for (raw, leak) in [
            ("\u{009B}SRX-PQC-SK1:csi_canary", "csi_canary"),
            ("\x1b[AKIA1234567890ABCDEF", "1234567890ABCDEF"),
            ("\x1bSRX-PQC-SK1:esc_canary", "esc_canary"),
            ("\x1b[31\nsk_live_csi_newline", "sk_live_csi_newline"),
            ("SRX-PQC-\x1b(BSK1:nf_secret", "nf_secret"),
        ] {
            assert!(contains_secret_canary(raw), "missed canary: {raw:?}");
            let scrubbed = scrub_telemetry_record(raw);
            assert!(
                !contains_secret_canary(&scrubbed) && !scrubbed.contains(leak),
                "canary leaked in {scrubbed:?} from {raw:?}"
            );
            assert!(scrubbed.contains(TELEMETRY_REDACTED_TAG));
        }
        assert_eq!(
            scrub_telemetry_record("a\u{009B}SRX-PQC-SK1:tok1 ghp_\x1b[31mtok2"),
            "a[REDACTED:K-INV-12] [REDACTED:K-INV-12]"
        );
        assert_eq!(
            scrub_telemetry_record(
                "SRX-PQC-\rSK1:cr_cli_secret Bea\x1b[31mrer tok_cli_bearer Bearer  multi_cli_tok Bearer\ttab_cli_tok"
            ),
            "[REDACTED:K-INV-12] [REDACTED:K-INV-12] [REDACTED:K-INV-12] [REDACTED:K-INV-12]"
        );
        let chained = scrub_telemetry_record("Authorization: Bearer Bearer real_secret");
        assert!(!chained.contains("real_secret"), "leaked: {chained:?}");
        assert_eq!(
            scrub_telemetry_record("\u{009B}Bearer csi_bearer_tok"),
            "[REDACTED:K-INV-12]"
        );
    }

    #[test]
    fn ecma48_space_intermediates_and_subsequent_fragment_version_enforced()
    -> Result<(), BridgeStatus> {
        for (raw, leak) in [
            ("SRX-PQC-\x1b[1 qSK1:decscusr_secret", "decscusr_secret"),
            ("SRX-PQC-\x1b FSK1:s7c1t_secret", "s7c1t_secret"),
            ("ghp_\x1b Gnf_space_secret", "nf_space_secret"),
            ("sk_\x1b\"plive_nf_quote_secret", "nf_quote_secret"),
        ] {
            assert!(contains_secret_canary(raw), "missed canary: {raw:?}");
            let scrubbed = scrub_telemetry_record(raw);
            assert!(
                !contains_secret_canary(&scrubbed) && !scrubbed.contains(leak),
                "canary leaked in {scrubbed:?} from {raw:?}"
            );
            assert!(scrubbed.contains(TELEMETRY_REDACTED_TAG));
        }

        // Subsequent TLS 1.3 ClientHello fragments must use legacy_record_version 0x0303.
        let good = [0x42u8; X25519MLKEM768_CLIENT_SHARE_BYTES];
        let rec = build_x25519_mlkem768_client_hello("api.sharbh.dev", &good, 0);
        let mut frag = fragment_tls_handshake_records(&rec, 256)?;
        assert_eq!(parse_x25519_mlkem768_key_share_records(&frag), Ok(good));
        // Second fragment begins right after header (5) + 256 payload bytes = offset 261.
        assert_eq!(frag[261..264], [0x16, 0x03, 0x03]);
        frag[263] = 0x01;
        assert_eq!(
            parse_x25519_mlkem768_key_share_records(&frag),
            Err(BridgeStatus::SchemaUnsupported)
        );
        Ok(())
    }

    #[test]
    fn canary_and_scrub_block_osc_dcs_apc_swallow_and_esc_invisible_bypasses() {
        let exact_redacted = [
            "\x1b]0;sk_\u{200B}live_osc_canary\x07",
            "\u{009D}0;Bearer\u{200B} c1_osc_bearer_canary\u{009C}",
            "\u{009F}sk_\u{3164}live_c1_apc_canary\u{009C}",
            "\x1bSRX-PQC-\u{200B}SK1:esc_inv_canary",
            "\x1b[SRX-PQC-\u{200B}SK1:csi_inv_canary",
            "\u{009B}Bearer\u{200B} c1_csi_inv_bearer",
        ];
        let swallowed = [
            "SRX-PQC-\x1b]0;SK1:unterminated_osc_canary",
            "\x1b_SRX-PQC-\x1b[31mSK1:apc_canary\x1b\\",
            "gh\x1bPp_dcs_canary",
        ];

        for raw in exact_redacted.into_iter().chain(swallowed) {
            assert!(contains_secret_canary(raw), "missed canary: {raw:?}");
            let scrubbed = scrub_telemetry_record(raw);
            assert!(
                !contains_secret_canary(&scrubbed)
                    && !scrubbed.contains("canary")
                    && !scrubbed.contains("inv_bearer")
                    && !scrubbed.contains('\x1b')
                    && !scrubbed.contains('\x07')
                    && !scrubbed.contains('\u{009C}'),
                "canary or escape leaked in {scrubbed:?} from {raw:?}"
            );
        }
        for raw in exact_redacted {
            assert_eq!(
                scrub_telemetry_record(raw),
                TELEMETRY_REDACTED_TAG,
                "expected exact redaction for {raw:?}"
            );
        }
        assert!(!contains_secret_canary("\x1b]0;Window Title\x07ok"));
        assert_eq!(scrub_telemetry_record("\x1b]0;Window Title\x07ok"), "ok");
    }

    #[test]
    fn closes_bare_esc_csi_split_and_c1_csi_semicolon_k_inv_12_bypasses() {
        let cases = [
            (
                "bare ESC split ghp",
                "err: gh\x1bp_topsecret123",
                "topsecret123",
            ),
            (
                "bare CSI split ghp",
                "err: gh\x1b[p_barecsi456",
                "barecsi456",
            ),
            (
                "C1 CSI split ghp",
                "err: gh\u{009B}p_c1split789",
                "c1split789",
            ),
            (
                "bare ESC split SRX",
                "err: SRX-SEC\x1bRET:srxleak001",
                "srxleak001",
            ),
            (
                "C1 CSI semicolon inside secret",
                "err: ghp_abc\u{009B}31;1mdef999",
                "def999",
            ),
            (
                "C1 CSI semicolon inside Bearer",
                "err: Bearer \u{009B}31;1mtok_xyz888",
                "tok_xyz888",
            ),
        ];
        for (label, raw, tail) in cases {
            assert!(
                contains_secret_canary(raw),
                "{label}: missed canary for {raw:?}"
            );
            let scrubbed = scrub_telemetry_record(raw);
            assert!(
                !contains_secret_canary(&scrubbed)
                    && !scrubbed.contains(tail)
                    && !scrubbed.contains('\x1b')
                    && !scrubbed.contains('\u{009B}'),
                "{label}: leaked secret or escape in {scrubbed:?}"
            );
            assert_eq!(
                scrubbed,
                format!("err: {TELEMETRY_REDACTED_TAG}"),
                "{label}: unexpected scrubbed output"
            );
        }

        let mixed = "\x1b[31merr: ghp_plain111 and gh\x1bp_split222\x1b[0m";
        assert_eq!(
            scrub_telemetry_record(mixed),
            format!("err: {TELEMETRY_REDACTED_TAG} and {TELEMETRY_REDACTED_TAG}")
        );
        assert_eq!(
            scrub_telemetry_record("plain \x1b(Btext\x1b[31m ok\x1b[0m"),
            "plain text ok"
        );
    }

    #[test]
    fn closes_space_eating_csi_esc_split_and_escaped_chained_bearer_bypasses() {
        for (raw, leak) in [
            ("\u{009B}31 sk_\x1b[31mlive_c1_space", "live_c1_space"),
            ("\x1b sk_\x1b[31mlive_esc_space", "live_esc_space"),
        ] {
            assert!(contains_secret_canary(raw), "missed canary: {raw:?}");
            let scrubbed = scrub_telemetry_record(raw);
            assert_eq!(scrubbed, " [REDACTED:K-INV-12]", "mismatch for {raw:?}");
            assert!(!scrubbed.contains(leak), "leaked {leak:?} in {scrubbed:?}");
        }

        for (raw, leak) in [
            (
                "Authorization: Bearer \x1b[31;1mBearer real_secret",
                "real_secret",
            ),
            (
                "Authorization: Bearer \x1b[31;1m-----BEGIN PRIVATE KEY-----\nMIIE\n-----END PRIVATE KEY-----",
                "MIIE",
            ),
        ] {
            assert!(contains_secret_canary(raw), "missed canary: {raw:?}");
            let scrubbed = scrub_telemetry_record(raw);
            assert!(
                scrubbed.contains(TELEMETRY_REDACTED_TAG) && !scrubbed.contains(leak),
                "leaked {leak:?} in {scrubbed:?}"
            );
        }
    }

    #[test]
    fn closes_nf_escape_final_byte_swallowing_k_inv_12_bypasses() {
        for raw in [
            "\x1b(sk_\x1b[31mlive_nf_secret",
            "\x1b(SRX-PQC-\x1b[31mSK1:nf_secret",
            "gh\x1b)0p_nf_mid",
        ] {
            assert!(contains_secret_canary(raw), "missed canary: {raw:?}");
            assert_eq!(
                scrub_telemetry_record(raw),
                TELEMETRY_REDACTED_TAG,
                "unexpected scrubbed output for {raw:?}"
            );
        }

        let benign = "plain \x1b(Btext\x1b[1 q\x1b F ok\x1b[0m";
        assert!(!contains_secret_canary(benign));
        assert_eq!(scrub_telemetry_record(benign), "plain text ok");
    }
}
