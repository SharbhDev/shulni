//! Live `#![forbid(unsafe_code)]` handle-batched `FoundationBridge` host dispatch runtime,
//! `catch_unwind` boundary containment, `SRX_BACKEND_<CRATE>` rollback routing, and `N-1`
//! additive schema envelope decoding (`specs/abi.md` §1–3).

pub use crate::lease::{BufLease, LeaseError, LeaseState, SlabPool};
use crate::schema::{
    AdeCrate, BridgeCrate, SRX_ABI_VERSION, has_control_or_invisible, is_invisible_or_format,
};
use core::mem::{offset_of, size_of};
use std::collections::{BTreeMap, BTreeSet};
use std::panic::{UnwindSafe, catch_unwind};

/// Maximum operations accepted in one coarse-grained batch call.
pub const MAX_BATCH_OPS: usize = 64;

/// `StreamFrameMeta.flags` bit marking forbidden plaintext secrets in normal arenas.
pub const FLAG_SECRET_IN_ARENA: u32 = 1 << 0;

/// Typed `ModuleSeam` status codes returned across the host dispatch boundary.
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BridgeStatus {
    Ok = 0,
    AbiMismatch = 1,
    InvalidHandle = 2,
    StaleGeneration = 3,
    BatchTooLarge = 4,
    PoolExhausted = 5,
    SecretDenied = 6,
    SchemaUnsupported = 7,
    InvalidRoute = 8,
    PanicCaught = 0xFFFF_0001,
}

impl From<LeaseError> for BridgeStatus {
    fn from(err: LeaseError) -> Self {
        match err {
            LeaseError::SlabExhausted => Self::PoolExhausted,
            LeaseError::StaleGeneration => Self::StaleGeneration,
            LeaseError::InvalidSlot | LeaseError::NotLive | LeaseError::NotDraining => {
                Self::InvalidHandle
            }
        }
    }
}

/// Runs `f` behind a `SRX_ABI_VERSION` check and `std::panic::catch_unwind` boundary.
pub fn dispatch_checked<T, F>(caller_abi: u32, f: F) -> Result<T, BridgeStatus>
where
    F: FnOnce() -> Result<T, BridgeStatus> + UnwindSafe,
{
    if caller_abi != SRX_ABI_VERSION {
        return Err(BridgeStatus::AbiMismatch);
    }
    match catch_unwind(f) {
        Ok(res) => res,
        Err(_) => Err(BridgeStatus::PanicCaught),
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BufferEditOp {
    pub start_byte: u32,
    pub end_byte: u32,
    pub text_offset: u32,
    pub text_len: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ViewportSlice {
    pub first_line: u32,
    pub line_count: u32,
    pub byte_offset: u32,
    pub byte_len: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SyntaxSpan {
    pub start_byte: u32,
    pub end_byte: u32,
    pub kind_id: u32,
    pub flags: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ParseDelta {
    pub edit_start: u32,
    pub old_end: u32,
    pub new_end: u32,
    pub reserved: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PolicyRequest {
    pub principal_id: u32,
    pub action_id: u32,
    pub resource_id: u32,
    pub context_hash: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PolicyBatchResult {
    pub evaluated: u32,
    pub allow_mask_lo: u32,
    pub allow_mask_hi: u32,
    pub status: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TxBatchHeader {
    pub tx_id: u64,
    pub op_count: u32,
    pub schema_version: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TxCommitResult {
    pub revision: u64,
    pub applied_ops: u32,
    pub status: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StreamFrameMeta {
    pub lease_raw: u64,
    pub stream_id: u32,
    pub payload_len: u32,
    pub flags: u32,
    pub epoch: u32,
}

const _: () = {
    assert!(size_of::<BufferEditOp>() == 16);
    assert!(size_of::<ViewportSlice>() == 16);
    assert!(size_of::<SyntaxSpan>() == 16);
    assert!(size_of::<ParseDelta>() == 16);
    assert!(size_of::<PolicyRequest>() == 16);
    assert!(size_of::<PolicyBatchResult>() == 16);
    assert!(size_of::<TxBatchHeader>() == 16);
    assert!(offset_of!(TxBatchHeader, op_count) == 8);
    assert!(size_of::<TxCommitResult>() == 16);
    assert!(offset_of!(TxCommitResult, applied_ops) == 8);
    assert!(size_of::<StreamFrameMeta>() == 24);
    assert!(offset_of!(StreamFrameMeta, stream_id) == 8);
    assert!(offset_of!(StreamFrameMeta, epoch) == 20);
};

/// Handle-batched host dispatch runtime backed by ABA-safe [`SlabPool`] leases.
#[derive(Clone, Debug)]
pub struct FoundationHost<const SLOTS: usize = 16> {
    buffers: SlabPool<SLOTS>,
    buffer_lens: [u32; SLOTS],
    parsers: SlabPool<SLOTS>,
    docs: SlabPool<SLOTS>,
    doc_revs: [u64; SLOTS],
    streams: SlabPool<SLOTS>,
    stream_bytes: [u64; SLOTS],
}

impl<const SLOTS: usize> Default for FoundationHost<SLOTS> {
    fn default() -> Self {
        Self::new()
    }
}

impl<const SLOTS: usize> FoundationHost<SLOTS> {
    /// Creates an empty host runtime with `SLOTS` handles per seam and bounded `Draining` cap.
    pub const fn new() -> Self {
        let draining_cap = if SLOTS > 0 { SLOTS / 2 } else { 0 };
        let draining_cap = if SLOTS > 0 && draining_cap == 0 {
            1
        } else {
            draining_cap
        };
        Self {
            buffers: SlabPool::new(0),
            buffer_lens: [0; SLOTS],
            parsers: SlabPool::new(0),
            docs: SlabPool::new(0),
            doc_revs: [0; SLOTS],
            streams: SlabPool::new(draining_cap),
            stream_bytes: [0; SLOTS],
        }
    }

    pub fn open_buffer(&mut self) -> Result<BufLease, BridgeStatus> {
        let lease = self.buffers.acquire()?;
        if let Some(slot) = self.buffer_lens.get_mut(lease.index() as usize) {
            *slot = 0;
        }
        Ok(lease)
    }

    pub fn apply_edit_batch(
        &mut self,
        handle: BufLease,
        ops: &[BufferEditOp],
    ) -> Result<ViewportSlice, BridgeStatus> {
        if ops.len() > MAX_BATCH_OPS {
            return Err(BridgeStatus::BatchTooLarge);
        }
        if self.buffers.state_of(handle)? != LeaseState::Live {
            return Err(BridgeStatus::InvalidHandle);
        }
        let current_len = *self
            .buffer_lens
            .get(handle.index() as usize)
            .ok_or(BridgeStatus::InvalidHandle)?;
        let mut sim_len = current_len;
        for op in ops {
            if op.start_byte > op.end_byte || op.end_byte > sim_len {
                return Err(BridgeStatus::SchemaUnsupported);
            }
            let removed = op.end_byte - op.start_byte;
            sim_len = (sim_len - removed)
                .checked_add(op.text_len)
                .ok_or(BridgeStatus::SchemaUnsupported)?;
        }
        let slot = self
            .buffer_lens
            .get_mut(handle.index() as usize)
            .ok_or(BridgeStatus::InvalidHandle)?;
        *slot = sim_len;
        Ok(ViewportSlice {
            first_line: 0,
            line_count: u32::try_from(ops.len()).unwrap_or(0),
            byte_offset: 0,
            byte_len: *slot,
        })
    }

    pub fn close_buffer(&mut self, handle: BufLease) -> Result<(), BridgeStatus> {
        self.buffers
            .release_live(handle)
            .map_err(BridgeStatus::from)
    }

    pub fn open_parser(&mut self) -> Result<BufLease, BridgeStatus> {
        self.parsers.acquire().map_err(BridgeStatus::from)
    }

    pub fn parse_delta_batch(
        &self,
        handle: BufLease,
        deltas: &[ParseDelta],
        out_spans: &mut [SyntaxSpan],
    ) -> Result<usize, BridgeStatus> {
        if deltas.len() > MAX_BATCH_OPS {
            return Err(BridgeStatus::BatchTooLarge);
        }
        if self.parsers.state_of(handle)? != LeaseState::Live {
            return Err(BridgeStatus::InvalidHandle);
        }
        for d in deltas {
            if d.old_end < d.edit_start || d.new_end < d.edit_start || d.reserved != 0 {
                return Err(BridgeStatus::SchemaUnsupported);
            }
        }
        let count = deltas.len().min(out_spans.len());
        for (dst, d) in out_spans.iter_mut().zip(deltas.iter()).take(count) {
            *dst = SyntaxSpan {
                start_byte: d.edit_start,
                end_byte: d.new_end,
                kind_id: 1,
                flags: 0,
            };
        }
        Ok(count)
    }

    pub fn close_parser(&mut self, handle: BufLease) -> Result<(), BridgeStatus> {
        self.parsers
            .release_live(handle)
            .map_err(BridgeStatus::from)
    }

    /// Evaluates up to `64` Cedar-style requests into one 64-bit allow bitmask.
    pub fn eval_policy_batch(
        &self,
        requests: &[PolicyRequest],
    ) -> Result<PolicyBatchResult, BridgeStatus> {
        if requests.len() > MAX_BATCH_OPS {
            return Err(BridgeStatus::BatchTooLarge);
        }
        let mut mask = 0u64;
        for (idx, req) in requests.iter().enumerate() {
            // Deterministic deny-by-default baseline: principal 0 is denied.
            let allow = req.principal_id != 0 && req.action_id != 0 && req.resource_id != 0;
            if allow {
                mask |= 1u64 << idx;
            }
        }
        Ok(PolicyBatchResult {
            evaluated: u32::try_from(requests.len()).unwrap_or(0),
            allow_mask_lo: (mask & 0xFFFF_FFFF) as u32,
            allow_mask_hi: (mask >> 32) as u32,
            status: BridgeStatus::Ok as u32,
        })
    }

    pub fn open_doc(&mut self) -> Result<BufLease, BridgeStatus> {
        let lease = self.docs.acquire()?;
        if let Some(rev) = self.doc_revs.get_mut(lease.index() as usize) {
            *rev = 0;
        }
        Ok(lease)
    }

    pub fn commit_tx_batch(
        &mut self,
        handle: BufLease,
        hdr: TxBatchHeader,
    ) -> Result<TxCommitResult, BridgeStatus> {
        if hdr.op_count as usize > MAX_BATCH_OPS {
            return Err(BridgeStatus::BatchTooLarge);
        }
        if hdr.schema_version != SRX_ABI_VERSION {
            return Err(BridgeStatus::SchemaUnsupported);
        }
        if self.docs.state_of(handle)? != LeaseState::Live {
            return Err(BridgeStatus::InvalidHandle);
        }
        let rev = self
            .doc_revs
            .get_mut(handle.index() as usize)
            .ok_or(BridgeStatus::InvalidHandle)?;
        *rev = rev.checked_add(1).ok_or(BridgeStatus::SchemaUnsupported)?;
        Ok(TxCommitResult {
            revision: *rev,
            applied_ops: hdr.op_count,
            status: BridgeStatus::Ok as u32,
        })
    }

    pub fn close_doc(&mut self, handle: BufLease) -> Result<(), BridgeStatus> {
        self.docs.release_live(handle).map_err(BridgeStatus::from)
    }

    pub fn open_stream(&mut self) -> Result<BufLease, BridgeStatus> {
        let lease = self.streams.acquire()?;
        if let Some(bytes) = self.stream_bytes.get_mut(lease.index() as usize) {
            *bytes = 0;
        }
        Ok(lease)
    }

    pub fn submit_stream_frame(&mut self, meta: StreamFrameMeta) -> Result<u32, BridgeStatus> {
        if (meta.flags & FLAG_SECRET_IN_ARENA) != 0 {
            return Err(BridgeStatus::SecretDenied);
        }
        if meta.flags != 0 {
            return Err(BridgeStatus::SchemaUnsupported);
        }
        let lease = BufLease::from_raw(meta.lease_raw).ok_or(BridgeStatus::InvalidHandle)?;
        let state = self.streams.state_of(lease)?;
        if state != LeaseState::Live {
            return Err(BridgeStatus::InvalidHandle);
        }
        let total = self
            .stream_bytes
            .get_mut(lease.index() as usize)
            .ok_or(BridgeStatus::InvalidHandle)?;
        *total = total
            .checked_add(u64::from(meta.payload_len))
            .ok_or(BridgeStatus::SchemaUnsupported)?;
        Ok(meta.payload_len)
    }

    pub fn begin_stream_drain(&mut self, lease: BufLease) -> Result<(), BridgeStatus> {
        self.streams.begin_drain(lease).map_err(BridgeStatus::from)
    }

    pub fn complete_stream_drain(&mut self, lease: BufLease) -> Result<(), BridgeStatus> {
        self.streams
            .complete_drain(lease)
            .map_err(BridgeStatus::from)
    }
}

/// Target runtime selected by `SRX_BACKEND_<CRATE>=rust|sn` (`specs/abi.md` §3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BackendRoute {
    Rust,
    Sn,
}

/// Parses a `SRX_BACKEND_<CRATE>` value (`"rust"` or `"sn"`).
pub fn parse_backend_route(raw: &str) -> Result<BackendRoute, BridgeStatus> {
    match raw.trim_matches([' ', '\t']) {
        "rust" => Ok(BackendRoute::Rust),
        "sn" => Ok(BackendRoute::Sn),
        _ => Err(BridgeStatus::InvalidRoute),
    }
}

/// Resolves `SRX_BACKEND_<CRATE>` from the process environment (defaults to `Rust`).
pub fn resolve_backend_route(crate_kind: BridgeCrate) -> Result<BackendRoute, BridgeStatus> {
    match std::env::var(crate_kind.env_key()) {
        Ok(val) => parse_backend_route(&val),
        Err(std::env::VarError::NotPresent) => Ok(BackendRoute::Rust),
        Err(std::env::VarError::NotUnicode(_)) => Err(BridgeStatus::InvalidRoute),
    }
}

/// Resolves an ADE crate rollback route using a caller-supplied environment lookup.
pub fn resolve_ade_backend_route_with<F>(
    crate_kind: AdeCrate,
    lookup: F,
) -> Result<BackendRoute, BridgeStatus>
where
    F: FnOnce(&str) -> Option<String>,
{
    match lookup(crate_kind.env_key()) {
        Some(val) => parse_backend_route(&val),
        None => Ok(BackendRoute::Rust),
    }
}

/// Resolves `SRX_BACKEND_<CRATE>` for a Sharbh ADE crate from the process environment.
pub fn resolve_ade_backend_route(crate_kind: AdeCrate) -> Result<BackendRoute, BridgeStatus> {
    match std::env::var(crate_kind.env_key()) {
        Ok(val) => parse_backend_route(&val),
        Err(std::env::VarError::NotPresent) => Ok(BackendRoute::Rust),
        Err(std::env::VarError::NotUnicode(_)) => Err(BridgeStatus::InvalidRoute),
    }
}

/// Decoded additive-only `N-1` schema envelope (`specs/abi.md` §1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SchemaEnvelope {
    pub schema_version: u32,
    pub known_fields: BTreeMap<String, String>,
    pub unknown_additive_fields: BTreeMap<String, String>,
}

/// Maximum byte size accepted by [`decode_additive_envelope`] (`64 KiB`).
pub const MAX_ENVELOPE_BYTES: usize = 64 * 1024;

/// Maximum key-value fields accepted by [`decode_additive_envelope`].
pub const MAX_ENVELOPE_FIELDS: usize = 256;

fn has_forbidden_line_chars(s: &str) -> bool {
    s.chars()
        .any(|c| (c.is_control() && c != '\t') || is_invisible_or_format(c))
}

/// Decodes a `key = value` schema envelope, preserving unknown additive keys safely.
pub fn decode_additive_envelope(
    lines: &str,
    known_keys: &[&str],
    max_supported_version: u32,
) -> Result<SchemaEnvelope, BridgeStatus> {
    if lines.len() > MAX_ENVELOPE_BYTES {
        return Err(BridgeStatus::SchemaUnsupported);
    }
    let known: BTreeSet<&str> = known_keys.iter().copied().collect();
    let mut schema_version: Option<u32> = None;
    let mut known_fields = BTreeMap::new();
    let mut unknown_additive_fields = BTreeMap::new();
    let mut field_count = 0usize;

    for raw in lines.lines() {
        if has_forbidden_line_chars(raw) {
            return Err(BridgeStatus::SchemaUnsupported);
        }
        let line = raw.trim_matches([' ', '\t']);
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            return Err(BridgeStatus::SchemaUnsupported);
        };
        let key = k.trim_matches([' ', '\t']);
        let val = v.trim_matches([' ', '\t']);
        if key.is_empty()
            || key.chars().any(char::is_whitespace)
            || has_control_or_invisible(key)
            || has_control_or_invisible(val)
        {
            return Err(BridgeStatus::SchemaUnsupported);
        }
        if key == "schema_version" {
            if schema_version.is_some()
                || val.is_empty()
                || !val.bytes().all(|b| b.is_ascii_digit())
                || (val.len() > 1 && val.starts_with('0'))
            {
                return Err(BridgeStatus::SchemaUnsupported);
            }
            let parsed = val
                .parse::<u32>()
                .map_err(|_| BridgeStatus::SchemaUnsupported)?;
            if parsed == 0 || parsed > max_supported_version {
                return Err(BridgeStatus::SchemaUnsupported);
            }
            schema_version = Some(parsed);
        } else {
            field_count = field_count.saturating_add(1);
            if field_count > MAX_ENVELOPE_FIELDS {
                return Err(BridgeStatus::SchemaUnsupported);
            }
            if known.contains(key) {
                if known_fields
                    .insert(key.to_owned(), val.to_owned())
                    .is_some()
                {
                    return Err(BridgeStatus::SchemaUnsupported);
                }
            } else if unknown_additive_fields
                .insert(key.to_owned(), val.to_owned())
                .is_some()
            {
                return Err(BridgeStatus::SchemaUnsupported);
            }
        }
    }

    let version = schema_version.ok_or(BridgeStatus::SchemaUnsupported)?;
    Ok(SchemaEnvelope {
        schema_version: version,
        known_fields,
        unknown_additive_fields,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_additive_envelope_rejects_signed_duplicate_empty_control_and_oversized() {
        assert_eq!(
            decode_additive_envelope("schema_version = +1\n", &[], 1),
            Err(BridgeStatus::SchemaUnsupported)
        );
        assert_eq!(
            decode_additive_envelope("schema_version = 1\nschema_version = 1\n", &[], 2),
            Err(BridgeStatus::SchemaUnsupported)
        );
        assert_eq!(
            decode_additive_envelope("schema_version = 1\n=val\n", &[], 1),
            Err(BridgeStatus::SchemaUnsupported)
        );
        assert_eq!(
            decode_additive_envelope("schema_version = 1\nname = a\nname = b\n", &["name"], 1),
            Err(BridgeStatus::SchemaUnsupported)
        );
        assert_eq!(
            decode_additive_envelope("schema_version = 1\nname = hi\u{202E}there\n", &["name"], 1),
            Err(BridgeStatus::SchemaUnsupported)
        );
        assert_eq!(
            decode_additive_envelope("schema_version = 1\nname = bad\x1Bval\n", &["name"], 1),
            Err(BridgeStatus::SchemaUnsupported)
        );
        let mut too_many = String::from("schema_version = 1\n");
        for i in 0..=MAX_ENVELOPE_FIELDS {
            too_many.push_str(&format!("k{i} = v\n"));
        }
        assert_eq!(
            decode_additive_envelope(&too_many, &[], 1),
            Err(BridgeStatus::SchemaUnsupported)
        );
    }

    #[test]
    fn runtime_batches_are_transactional_and_envelope_blocks_zwsp_ws_leading_zero()
    -> Result<(), BridgeStatus> {
        let mut host = FoundationHost::<2>::new();
        let buf = host.open_buffer()?;
        let _ = host.apply_edit_batch(
            buf,
            &[BufferEditOp {
                start_byte: 0,
                end_byte: 0,
                text_offset: 0,
                text_len: 10,
            }],
        )?;
        assert_eq!(
            host.apply_edit_batch(
                buf,
                &[
                    BufferEditOp {
                        start_byte: 0,
                        end_byte: 0,
                        text_offset: 0,
                        text_len: 5,
                    },
                    BufferEditOp {
                        start_byte: 4,
                        end_byte: 2,
                        text_offset: 0,
                        text_len: 1,
                    },
                ],
            ),
            Err(BridgeStatus::SchemaUnsupported)
        );
        let vp = host.apply_edit_batch(buf, &[])?;
        assert_eq!(vp.byte_len, 10);

        // Out-of-bounds end_byte and u32 length overflow must fail transactionally.
        assert_eq!(
            host.apply_edit_batch(
                buf,
                &[
                    BufferEditOp {
                        start_byte: 0,
                        end_byte: 0,
                        text_offset: 0,
                        text_len: 4,
                    },
                    BufferEditOp {
                        start_byte: 0,
                        end_byte: 15,
                        text_offset: 0,
                        text_len: 1,
                    },
                ],
            ),
            Err(BridgeStatus::SchemaUnsupported)
        );
        assert_eq!(
            host.apply_edit_batch(
                buf,
                &[BufferEditOp {
                    start_byte: 0,
                    end_byte: 0,
                    text_offset: 0,
                    text_len: u32::MAX,
                }],
            ),
            Err(BridgeStatus::SchemaUnsupported)
        );
        assert_eq!(host.apply_edit_batch(buf, &[])?.byte_len, 10);

        // Unknown/reserved StreamFrameMeta flag bits must fail closed.
        let stream = host.open_stream()?;
        assert_eq!(
            host.submit_stream_frame(StreamFrameMeta {
                lease_raw: stream.raw(),
                stream_id: 1,
                payload_len: 16,
                flags: 1 << 1,
                epoch: 0,
            }),
            Err(BridgeStatus::SchemaUnsupported)
        );

        let parser = host.open_parser()?;
        let sentinel = SyntaxSpan {
            start_byte: 99,
            end_byte: 100,
            kind_id: 7,
            flags: 0,
        };
        let mut out_spans = [sentinel; 2];
        assert_eq!(
            host.parse_delta_batch(
                parser,
                &[
                    ParseDelta {
                        edit_start: 0,
                        old_end: 2,
                        new_end: 4,
                        reserved: 0,
                    },
                    ParseDelta {
                        edit_start: 5,
                        old_end: 3,
                        new_end: 6,
                        reserved: 0,
                    },
                ],
                &mut out_spans,
            ),
            Err(BridgeStatus::SchemaUnsupported)
        );
        assert_eq!(out_spans[0], sentinel);

        assert_eq!(
            decode_additive_envelope("schema_version = 1\nname\u{200B} = x\n", &["name"], 1),
            Err(BridgeStatus::SchemaUnsupported)
        );
        assert_eq!(
            decode_additive_envelope("schema_version = 1\na b = 1\n", &[], 1),
            Err(BridgeStatus::SchemaUnsupported)
        );
        assert_eq!(
            decode_additive_envelope("schema_version = 01\n", &[], 1),
            Err(BridgeStatus::SchemaUnsupported)
        );
        Ok(())
    }

    #[test]
    fn route_and_envelope_reject_pre_trim_control_comment_bidi_and_unicode_fillers() {
        assert_eq!(parse_backend_route(" rust "), Ok(BackendRoute::Rust));
        assert_eq!(parse_backend_route("\tsn\t"), Ok(BackendRoute::Sn));
        for bad_route in [
            "rust\n",
            "sn\r\n",
            "\x0Crust",
            "\u{2028}sn",
            "rust\u{200B}",
            "\u{FEFF}sn",
        ] {
            assert_eq!(
                parse_backend_route(bad_route),
                Err(BridgeStatus::InvalidRoute),
                "bad route accepted: {bad_route:?}"
            );
        }

        // Valid CRLF envelope still decodes cleanly.
        assert!(
            decode_additive_envelope("schema_version = 1\r\nname = ok\r\n", &["name"], 1).is_ok()
        );

        for bad_env in [
            "schema_version = 1\nname = ok\x0C\n",
            "schema_version = 1\n\u{2028}name = ok\n",
            "schema_version = 1\nname = ok\r",
            "schema_version = 1\n# evil\u{202E}comment\n",
            "schema_version = 1\nname = a\u{3164}b\n",
            "schema_version = 1\nname = a\u{FFF9}b\n",
            "\u{FEFF}schema_version = 1\n",
        ] {
            assert_eq!(
                decode_additive_envelope(bad_env, &["name"], 1),
                Err(BridgeStatus::SchemaUnsupported),
                "bad envelope accepted: {bad_env:?}"
            );
        }
    }

    #[test]
    fn runtime_rejects_nonzero_parse_delta_reserved_unsupported_tx_version_and_counter_overflow()
    -> Result<(), BridgeStatus> {
        let mut host = FoundationHost::<2>::new();
        let parser = host.open_parser()?;
        let sentinel = SyntaxSpan {
            start_byte: 42,
            end_byte: 43,
            kind_id: 9,
            flags: 0,
        };
        let mut out_spans = [sentinel; 2];
        assert_eq!(
            host.parse_delta_batch(
                parser,
                &[
                    ParseDelta {
                        edit_start: 0,
                        old_end: 1,
                        new_end: 2,
                        reserved: 0,
                    },
                    ParseDelta {
                        edit_start: 2,
                        old_end: 3,
                        new_end: 4,
                        reserved: 1,
                    },
                ],
                &mut out_spans,
            ),
            Err(BridgeStatus::SchemaUnsupported)
        );
        assert_eq!(out_spans[0], sentinel);

        let doc = host.open_doc()?;
        assert_eq!(
            host.commit_tx_batch(
                doc,
                TxBatchHeader {
                    tx_id: 1,
                    op_count: 1,
                    schema_version: SRX_ABI_VERSION + 1,
                },
            ),
            Err(BridgeStatus::SchemaUnsupported)
        );
        host.doc_revs[doc.index() as usize] = u64::MAX;
        assert_eq!(
            host.commit_tx_batch(
                doc,
                TxBatchHeader {
                    tx_id: 2,
                    op_count: 1,
                    schema_version: SRX_ABI_VERSION,
                },
            ),
            Err(BridgeStatus::SchemaUnsupported)
        );

        let stream = host.open_stream()?;
        host.stream_bytes[stream.index() as usize] = u64::MAX - 4;
        assert_eq!(
            host.submit_stream_frame(StreamFrameMeta {
                lease_raw: stream.raw(),
                stream_id: 1,
                payload_len: 8,
                flags: 0,
                epoch: 0,
            }),
            Err(BridgeStatus::SchemaUnsupported)
        );
        Ok(())
    }
}
