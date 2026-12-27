//! Multi-segment `1,280 B` / `1,500 B` MTU `X25519MLKEM768` `ClientHello` framing and
//! `K-INV-12` telemetry canary redaction helpers (`G17.7`).

use crate::runtime::{BridgeStatus, FoundationHost, MAX_BATCH_OPS, StreamFrameMeta};
use crate::schema::is_invisible_or_format;
use sn_base::crypto::{
    X25519MLKEM768_CLIENT_SHARE_BYTES, X25519MLKEM768_SERVER_SHARE_BYTES,
    validate_x25519_mlkem768_shares,
};
use std::collections::BTreeSet;

/// Minimum IPv6 link MTU (`RFC 8200`).
pub const IPV6_MIN_MTU: usize = 1280;

/// Standard Ethernet link MTU.
pub const ETH_STD_MTU: usize = 1500;

/// IPv6 (`40 B`) + TCP (`20 B`) transport header overhead per segment.
pub const TRANSPORT_HEADER_OVERHEAD: usize = 60;

/// IANA TLS `NamedGroup` codepoint for hybrid `X25519MLKEM768`.
pub const TLS_GROUP_X25519_MLKEM768: u16 = 0x11ec;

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
    let pad_len = padding_bytes.min(16_384);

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

fn normalize_for_canary_scan(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\x1b' {
            match chars.peek().copied() {
                Some('[') => {
                    let _ = chars.next();
                    for c in chars.by_ref() {
                        if ('@'..='~').contains(&c) {
                            break;
                        }
                    }
                }
                Some(']') => {
                    let _ = chars.next();
                    let mut prev_esc = false;
                    for c in chars.by_ref() {
                        if c == '\x07' || c == '\u{009c}' || (prev_esc && c == '\\') {
                            break;
                        }
                        prev_esc = c == '\x1b';
                    }
                }
                Some('P' | 'X' | '^' | '_') => {
                    let _ = chars.next();
                    let mut prev_esc = false;
                    for c in chars.by_ref() {
                        if c == '\u{009c}' || (prev_esc && c == '\\') {
                            break;
                        }
                        prev_esc = c == '\x1b';
                    }
                }
                Some(_) => {
                    let _ = chars.next();
                }
                None => {}
            }
            continue;
        }
        if ch == '\u{009b}' {
            for c in chars.by_ref() {
                if ('@'..='~').contains(&c) {
                    break;
                }
            }
            continue;
        }
        if ch == '\u{009d}' {
            let mut prev_esc = false;
            for c in chars.by_ref() {
                if c == '\x07' || c == '\u{009c}' || (prev_esc && c == '\\') {
                    break;
                }
                prev_esc = c == '\x1b';
            }
            continue;
        }
        if matches!(ch, '\u{0090}' | '\u{0098}' | '\u{009e}' | '\u{009f}') {
            let mut prev_esc = false;
            for c in chars.by_ref() {
                if c == '\u{009c}' || (prev_esc && c == '\\') {
                    break;
                }
                prev_esc = c == '\x1b';
            }
            continue;
        }
        if is_invisible_or_format(ch) || (ch.is_control() && !matches!(ch, '\n' | '\r' | '\t')) {
            continue;
        }
        out.push(ch);
    }
    out
}

/// Parses and validates the `X25519MLKEM768` (`1,216 B`) `key_share` from a `ClientHello` record.
pub fn parse_x25519_mlkem768_key_share(record: &[u8]) -> Result<&[u8], BridgeStatus> {
    if record.len() < 9 || record[0] != 0x16 || record[1] != 0x03 || record[2] != 0x01 {
        return Err(BridgeStatus::SchemaUnsupported);
    }
    let rec_len = read_u16_be(record, 3).ok_or(BridgeStatus::SchemaUnsupported)?;
    if record.len() != 5usize.saturating_add(rec_len) {
        return Err(BridgeStatus::SchemaUnsupported);
    }
    if record[5] != 0x01 {
        return Err(BridgeStatus::SchemaUnsupported);
    }
    let hs_len = read_u24_be(record, 6).ok_or(BridgeStatus::SchemaUnsupported)?;
    if hs_len.saturating_add(4) != rec_len {
        return Err(BridgeStatus::SchemaUnsupported);
    }

    let body_end = 9usize.saturating_add(hs_len);
    let mut pos = 9usize;

    // legacy_version (2) must be TLS 1.2 (0x0303) per RFC 8446 §4.1.2.
    if record.get(9..11) != Some(&[0x03, 0x03]) {
        return Err(BridgeStatus::SchemaUnsupported);
    }
    // legacy_version (2) + random (32)
    pos = pos.checked_add(34).ok_or(BridgeStatus::SchemaUnsupported)?;
    let sid_len = usize::from(*record.get(pos).ok_or(BridgeStatus::SchemaUnsupported)?);
    if sid_len > 32 {
        return Err(BridgeStatus::SchemaUnsupported);
    }
    pos = pos
        .checked_add(1 + sid_len)
        .ok_or(BridgeStatus::SchemaUnsupported)?;

    let cs_len = read_u16_be(record, pos).ok_or(BridgeStatus::SchemaUnsupported)?;
    if cs_len < 2 || cs_len % 2 != 0 {
        return Err(BridgeStatus::SchemaUnsupported);
    }
    pos = pos
        .checked_add(2 + cs_len)
        .ok_or(BridgeStatus::SchemaUnsupported)?;

    // RFC 8446 §4.1.2: legacy_compression_methods MUST be exactly [0x01, 0x00].
    let cm_end = pos.checked_add(2).ok_or(BridgeStatus::SchemaUnsupported)?;
    if record.get(pos..cm_end) != Some(&[0x01, 0x00]) {
        return Err(BridgeStatus::SchemaUnsupported);
    }
    pos = cm_end;

    let ext_total = read_u16_be(record, pos).ok_or(BridgeStatus::SchemaUnsupported)?;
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
        let ext_type = read_u16_be(record, pos).ok_or(BridgeStatus::SchemaUnsupported)?;
        let ext_len = read_u16_be(record, pos + 2).ok_or(BridgeStatus::SchemaUnsupported)?;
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

        if ext_type == 0x0033 {
            if seen_key_share_ext || ext_len < 2 {
                return Err(BridgeStatus::SchemaUnsupported);
            }
            seen_key_share_ext = true;
            let list_len = read_u16_be(record, pos).ok_or(BridgeStatus::SchemaUnsupported)?;
            if list_len.saturating_add(2) != ext_len {
                return Err(BridgeStatus::SchemaUnsupported);
            }
            let mut spos = pos + 2;
            let send = spos
                .checked_add(list_len)
                .ok_or(BridgeStatus::SchemaUnsupported)?;
            let mut seen_groups = BTreeSet::new();
            while spos < send {
                let group = read_u16_be(record, spos).ok_or(BridgeStatus::SchemaUnsupported)?;
                let key_len =
                    read_u16_be(record, spos + 2).ok_or(BridgeStatus::SchemaUnsupported)?;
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
                    let share = record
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
    let _share = parse_x25519_mlkem768_key_share(&reassembled)?;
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

/// Returns `true` when `text` contains any unredacted `K-INV-12` canary prefix.
pub fn contains_secret_canary(text: &str) -> bool {
    let normalized = normalize_for_canary_scan(text);
    SECRET_CANARY_PREFIXES
        .iter()
        .any(|p| find_ignore_ascii_case(&normalized, p).is_some())
}

/// Scrubs `K-INV-12` canary prefixes and PEM blocks from telemetry strings.
pub fn scrub_telemetry_record(raw: &str) -> String {
    let normalized = normalize_for_canary_scan(raw);
    let mut out = String::with_capacity(normalized.len());
    let mut cursor = 0usize;
    while cursor < normalized.len() {
        let rest = &normalized[cursor..];
        let mut matched: Option<&str> = None;
        for prefix in SECRET_CANARY_PREFIXES {
            if starts_with_ignore_ascii_case(rest, prefix) {
                matched = Some(prefix);
                break;
            }
        }
        if let Some(prefix) = matched {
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
                let end_rel = after_prefix
                    .find(|c: char| {
                        c.is_whitespace()
                            || matches!(
                                c,
                                ',' | ';' | ')' | ']' | '}' | '\'' | '"' | '\n' | '\r' | '\t'
                            )
                    })
                    .unwrap_or(after_prefix.len());
                prefix.len() + end_rel
            };
            out.push_str(TELEMETRY_REDACTED_TAG);
            cursor += skip;
        } else if let Some(ch) = rest.chars().next() {
            out.push(ch);
            cursor += ch.len_utf8();
        } else {
            break;
        }
    }
    out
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
}
