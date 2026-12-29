//! Pure `#![no_std]`, zero-alloc hybrid `X-Wing` (`ML-KEM-768` + `X25519`) +
//! RFC 8439 `ChaCha20-Poly1305` proximity DTN envelope sealing and telemetry contract.

use crate::crypto::{CryptoError, ct_eq_bytes};

use crate::aead::{
    CHACHA20_KEY_BYTES, CHACHA20_NONCE_BYTES, POLY1305_TAG_BYTES, chacha20_poly1305_open_parts,
    chacha20_poly1305_seal_parts,
};
use crate::digest::{hkdf_sha256_expand, hkdf_sha256_extract, hmac_sha256};
use crate::ed25519::{
    ED25519_PUBLIC_KEY_BYTES, ED25519_SEED_BYTES, ED25519_SIGNATURE_BYTES, ed25519_public_key,
    ed25519_sign, ed25519_verify,
};
use crate::mlkem768::{
    XWING_CT_BYTES, XWING_ENCAP_SEED_BYTES, XWING_PK_BYTES, XWING_SEED_BYTES, XWING_SS_BYTES,
    xwing_decapsulate, xwing_encapsulate_deterministic,
};

/// Wire format version for `#![no_std]` `X-Wing` DTN envelopes.
pub const DTN_XWING_ENVELOPE_VERSION: u8 = 1;
/// Header length: `version(1) + envelope_id(16) + nonce(12) + xwing_ct(1120)`.
pub const DTN_XWING_HEADER_BYTES: usize = 1 + 16 + CHACHA20_NONCE_BYTES + XWING_CT_BYTES;
/// Total envelope overhead: `DTN_XWING_HEADER_BYTES + POLY1305_TAG_BYTES`.
pub const DTN_XWING_OVERHEAD_BYTES: usize = DTN_XWING_HEADER_BYTES + POLY1305_TAG_BYTES;
/// Fixed wire size for [`SnDtnSpoolTelemetry`] (`mode: u8` + four `u32` LE counters).
pub const SN_DTN_TELEMETRY_WIRE_BYTES: usize = 1 + 4 * 4;
/// Wire format version for [`SnDtnHaveSummary`] frames.
pub const SN_DTN_HAVE_WIRE_VERSION: u8 = 1;
/// Wire header size for [`SnDtnHaveSummary`] (`version: u8` + `count: u16` LE).
pub const SN_DTN_HAVE_HEADER_BYTES: usize = 3;
/// Domain prefix for signed DTN delivery tombstones (identical to `srx-collab`).
pub const SN_DTN_TOMBSTONE_DOMAIN: &[u8] = b"SRX-DTN-TOMBSTONE-V1\0";
/// Wire format version for [`SnDtnDeliveryTombstone`].
pub const SN_DTN_TOMBSTONE_WIRE_VERSION: u8 = 1;
/// Fixed wire size for [`SnDtnDeliveryTombstone`] (`1 + 32 + 8 + 32 + 64 = 137` bytes).
pub const SN_DTN_TOMBSTONE_WIRE_BYTES: usize =
    1 + 32 + 8 + ED25519_PUBLIC_KEY_BYTES + ED25519_SIGNATURE_BYTES;
/// Truncated HMAC tag width for rotating `K_disc` discovery beacons.
pub const SN_DTN_BEACON_TAG_BYTES: usize = 16;
/// Wire format version for [`SnDtnBeaconFrame`].
pub const SN_DTN_BEACON_WIRE_VERSION: u8 = 1;
/// Fixed wire size for [`SnDtnBeaconFrame`] (`1 + 8 + 8 + 16 = 33` bytes).
pub const SN_DTN_BEACON_WIRE_BYTES: usize = 1 + 8 + 8 + SN_DTN_BEACON_TAG_BYTES;
const SN_DTN_KDISC_BEACON_INFO: &[u8] = b"srx.sn.dtn.kdisc.beacon.v1";
const SN_DTN_KDISC_ROTATE_INFO: &[u8] = b"srx.sn.dtn.kdisc.rotate.v1";
/// Disabled proximity transport mode (`AirgapLocal` or radio off).
pub const DTN_TRANSPORT_DISABLED: u8 = 0;
/// BLE GATT fallback transport mode (`<= 256 KiB`).
pub const DTN_TRANSPORT_GATT: u8 = 1;
/// BLE L2CAP CoC fast-path transport mode (`<= 1 MiB`).
pub const DTN_TRANSPORT_L2CAP_COC: u8 = 2;
/// Maximum UTF-8 byte length of a formatted DTN spool HUD summary badge.
pub const SN_DTN_TELEMETRY_BADGE_MAX_BYTES: usize = 72;

const DTN_HKDF_INFO_PREFIX: &[u8] = b"srx.sn.dtn.xwing.chacha20poly1305.v1";

fn is_all_zero(slice: &[u8]) -> bool {
    let mut acc = 0u8;
    for &b in slice {
        acc |= b;
    }
    core::hint::black_box(acc) == 0
}

fn zeroize(buf: &mut [u8]) {
    crate::wipe::zeroize_bytes(buf);
}

fn derive_dtn_aead_key(
    xwing_ss: &[u8; XWING_SS_BYTES],
    envelope_id: &[u8; 16],
    nonce: &[u8; CHACHA20_NONCE_BYTES],
) -> Result<[u8; CHACHA20_KEY_BYTES], CryptoError> {
    let mut prk = hkdf_sha256_extract(nonce, xwing_ss);
    let mut info = [0u8; DTN_HKDF_INFO_PREFIX.len() + 16];
    info[..DTN_HKDF_INFO_PREFIX.len()].copy_from_slice(DTN_HKDF_INFO_PREFIX);
    info[DTN_HKDF_INFO_PREFIX.len()..].copy_from_slice(envelope_id);

    let mut key = [0u8; CHACHA20_KEY_BYTES];
    let res = hkdf_sha256_expand(&prk, &info, &mut key);
    zeroize(&mut prk);
    if let Err(err) = res {
        zeroize(&mut key);
        return Err(err);
    }
    Ok(key)
}

/// Fail-closed DTN carrier spool telemetry contract for `#![no_std]` and host shells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SnDtnSpoolTelemetry {
    pub transport_mode: u8,
    pub queued_bundles: u32,
    pub control_bundles: u32,
    pub bulk_bundles: u32,
    pub tombstones: u32,
}

impl SnDtnSpoolTelemetry {
    /// Returns a zeroed disabled telemetry snapshot.
    #[must_use]
    pub const fn disabled() -> Self {
        Self {
            transport_mode: DTN_TRANSPORT_DISABLED,
            queued_bundles: 0,
            control_bundles: 0,
            bulk_bundles: 0,
            tombstones: 0,
        }
    }

    /// Validates fail-closed transport mode and bundle counter invariants.
    pub fn validate(&self) -> Result<(), CryptoError> {
        if self.transport_mode > DTN_TRANSPORT_L2CAP_COC {
            return Err(CryptoError::InvalidDomainTag);
        }
        if self.transport_mode == DTN_TRANSPORT_DISABLED {
            if self.queued_bundles != 0
                || self.control_bundles != 0
                || self.bulk_bundles != 0
                || self.tombstones != 0
            {
                return Err(CryptoError::VerificationFailed);
            }
            return Ok(());
        }
        let Some(sum) = self.control_bundles.checked_add(self.bulk_bundles) else {
            return Err(CryptoError::VerificationFailed);
        };
        if self.queued_bundles < sum {
            return Err(CryptoError::VerificationFailed);
        }
        Ok(())
    }

    /// Encodes a validated telemetry snapshot into 17 little-endian bytes.
    pub fn encode_into(&self, out: &mut [u8]) -> Result<usize, CryptoError> {
        self.validate()?;
        if out.len() < SN_DTN_TELEMETRY_WIRE_BYTES {
            return Err(CryptoError::BufferTooSmall);
        }
        out[0] = self.transport_mode;
        out[1..5].copy_from_slice(&self.queued_bundles.to_le_bytes());
        out[5..9].copy_from_slice(&self.control_bundles.to_le_bytes());
        out[9..13].copy_from_slice(&self.bulk_bundles.to_le_bytes());
        out[13..17].copy_from_slice(&self.tombstones.to_le_bytes());
        Ok(SN_DTN_TELEMETRY_WIRE_BYTES)
    }

    /// Decodes and validates a 17-byte little-endian telemetry snapshot.
    pub fn decode_from(raw: &[u8]) -> Result<Self, CryptoError> {
        if raw.len() != SN_DTN_TELEMETRY_WIRE_BYTES {
            return Err(CryptoError::VerificationFailed);
        }
        let val = Self {
            transport_mode: raw[0],
            queued_bundles: u32::from_le_bytes([raw[1], raw[2], raw[3], raw[4]]),
            control_bundles: u32::from_le_bytes([raw[5], raw[6], raw[7], raw[8]]),
            bulk_bundles: u32::from_le_bytes([raw[9], raw[10], raw[11], raw[12]]),
            tombstones: u32::from_le_bytes([raw[13], raw[14], raw[15], raw[16]]),
        };
        val.validate()?;
        Ok(val)
    }

    fn write_u32_decimal(mut value: u32, out: &mut [u8]) -> Result<usize, CryptoError> {
        let mut rev = [0u8; 10];
        let mut len = 0usize;
        loop {
            rev[len] = b'0' + (value % 10) as u8;
            len += 1;
            value /= 10;
            if value == 0 {
                break;
            }
        }
        if out.len() < len {
            return Err(CryptoError::BufferTooSmall);
        }
        for i in 0..len {
            out[i] = rev[len - 1 - i];
        }
        Ok(len)
    }

    /// Formats a fail-closed cross-Trinity DTN HUD summary badge into `out` without heap allocation.
    ///
    /// Returns `Err(CryptoError::VerificationFailed)` when disabled or invalid, and
    /// `Err(CryptoError::BufferTooSmall)` if `out` cannot hold the formatted UTF-8 bytes.
    pub fn write_summary_badge_into(&self, out: &mut [u8]) -> Result<usize, CryptoError> {
        self.validate()?;
        let prefix: &[u8] = match self.transport_mode {
            DTN_TRANSPORT_GATT => b"[BLE:GATT] q=",
            DTN_TRANSPORT_L2CAP_COC => b"[BLE:L2CAP] q=",
            _ => return Err(CryptoError::VerificationFailed),
        };
        let mut scratch = [0u8; SN_DTN_TELEMETRY_BADGE_MAX_BYTES];
        let mut pos = 0usize;
        scratch[pos..pos + prefix.len()].copy_from_slice(prefix);
        pos += prefix.len();
        pos += Self::write_u32_decimal(self.queued_bundles, &mut scratch[pos..])?;
        let ctrl_tag = b" ctrl=";
        scratch[pos..pos + ctrl_tag.len()].copy_from_slice(ctrl_tag);
        pos += ctrl_tag.len();
        pos += Self::write_u32_decimal(self.control_bundles, &mut scratch[pos..])?;
        let bulk_tag = b" bulk=";
        scratch[pos..pos + bulk_tag.len()].copy_from_slice(bulk_tag);
        pos += bulk_tag.len();
        pos += Self::write_u32_decimal(self.bulk_bundles, &mut scratch[pos..])?;
        let tomb_tag = b" tomb=";
        scratch[pos..pos + tomb_tag.len()].copy_from_slice(tomb_tag);
        pos += tomb_tag.len();
        pos += Self::write_u32_decimal(self.tombstones, &mut scratch[pos..])?;
        if out.len() < pos {
            return Err(CryptoError::BufferTooSmall);
        }
        out[..pos].copy_from_slice(&scratch[..pos]);
        Ok(pos)
    }
}

/// Seals `plaintext` into `out` using hybrid `X-Wing` + `ChaCha20-Poly1305` with zero heap allocation.
///
/// The full `DTN_XWING_HEADER_BYTES` prefix and caller `aad` are authenticated by Poly1305.
pub fn dtn_xwing_seal_into(
    recipient_pk: &[u8; XWING_PK_BYTES],
    encap_seed: &[u8; XWING_ENCAP_SEED_BYTES],
    envelope_id: &[u8; 16],
    nonce: &[u8; CHACHA20_NONCE_BYTES],
    aad: &[u8],
    plaintext: &[u8],
    out: &mut [u8],
) -> Result<usize, CryptoError> {
    if plaintext.is_empty()
        || is_all_zero(envelope_id)
        || is_all_zero(nonce)
        || is_all_zero(encap_seed)
    {
        return Err(CryptoError::VerificationFailed);
    }
    let need = plaintext
        .len()
        .checked_add(DTN_XWING_OVERHEAD_BYTES)
        .ok_or(CryptoError::BufferTooSmall)?;
    if out.len() < need {
        return Err(CryptoError::BufferTooSmall);
    }

    let (ct, mut ss) = xwing_encapsulate_deterministic(recipient_pk, encap_seed)?;
    let key_res = derive_dtn_aead_key(&ss, envelope_id, nonce);
    zeroize(&mut ss);
    let mut key = key_res?;

    let (header, body) = out.split_at_mut(DTN_XWING_HEADER_BYTES);
    header[0] = DTN_XWING_ENVELOPE_VERSION;
    header[1..17].copy_from_slice(envelope_id);
    header[17..29].copy_from_slice(nonce);
    header[29..DTN_XWING_HEADER_BYTES].copy_from_slice(&ct);

    let seal_res = chacha20_poly1305_seal_parts(&key, nonce, header, aad, plaintext, body);
    zeroize(&mut key);
    let sealed_len = match seal_res {
        Ok(n) => n,
        Err(err) => {
            zeroize(&mut out[..need]);
            return Err(err);
        }
    };
    Ok(DTN_XWING_HEADER_BYTES + sealed_len)
}

/// Opens an `X-Wing` DTN envelope from `packet` into `out`, returning `(envelope_id, plaintext_len)`.
pub fn dtn_xwing_open_into(
    recipient_seed: &[u8; XWING_SEED_BYTES],
    aad: &[u8],
    packet: &[u8],
    out: &mut [u8],
) -> Result<([u8; 16], usize), CryptoError> {
    if packet.len() <= DTN_XWING_OVERHEAD_BYTES {
        zeroize(out);
        return Err(CryptoError::BufferTooSmall);
    }
    if is_all_zero(recipient_seed) {
        zeroize(out);
        return Err(CryptoError::VerificationFailed);
    }
    let (header, ct_and_tag) = packet.split_at(DTN_XWING_HEADER_BYTES);
    if header[0] != DTN_XWING_ENVELOPE_VERSION {
        zeroize(out);
        return Err(CryptoError::InvalidEnvelopeVersion);
    }
    let pt_need = ct_and_tag.len() - POLY1305_TAG_BYTES;
    if out.len() < pt_need {
        zeroize(out);
        return Err(CryptoError::BufferTooSmall);
    }

    let mut envelope_id = [0u8; 16];
    envelope_id.copy_from_slice(&header[1..17]);
    let mut nonce = [0u8; CHACHA20_NONCE_BYTES];
    nonce.copy_from_slice(&header[17..29]);
    if is_all_zero(&envelope_id) || is_all_zero(&nonce) {
        zeroize(out);
        return Err(CryptoError::VerificationFailed);
    }
    let mut ct = [0u8; XWING_CT_BYTES];
    ct.copy_from_slice(&header[29..DTN_XWING_HEADER_BYTES]);
    if is_all_zero(&ct) {
        zeroize(out);
        return Err(CryptoError::VerificationFailed);
    }

    let mut ss = xwing_decapsulate(recipient_seed, &ct);
    let key_res = derive_dtn_aead_key(&ss, &envelope_id, &nonce);
    zeroize(&mut ss);
    let mut key = match key_res {
        Ok(k) => k,
        Err(err) => {
            zeroize(out);
            return Err(err);
        }
    };

    let open_res = chacha20_poly1305_open_parts(&key, &nonce, header, aad, ct_and_tag, out);
    zeroize(&mut key);
    let pt_len = match open_res {
        Ok(n) => n,
        Err(err) => {
            zeroize(out);
            return Err(err);
        }
    };
    Ok((envelope_id, pt_len))
}

/// Maximum payload length routed into the high-priority `Control` pool (`4 KiB`).
pub const SN_DTN_CONTROL_MAX_BYTES: u32 = 4_096;
/// Maximum payload length accepted for one queued DTN slot (`1 MiB` L2CAP CoC ceiling).
pub const SN_DTN_MAX_PAYLOAD_BYTES: u32 = 1_048_576;
/// Fixed history length for replay/tombstone tracking inside [`SnDtnSpoolRing`].
pub const SN_DTN_RING_MAX_SEEN: usize = 64;
/// Maximum allowed hop count for multi-hop blind DTN forwarding.
pub const SN_DTN_MAX_HOPS: u8 = 4;
/// Maximum DTN spool bundle TTL permitted (`7 days`, matching `srx-collab::DTN_MAX_TTL_NS`).
pub const SN_DTN_MAX_TTL_NS: i64 = 7 * 86_400 * 1_000_000_000;

/// Fixed-size metadata slot held inside [`SnDtnSpoolRing`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SnDtnSpoolSlot {
    pub bundle_id: [u8; 32],
    pub payload_len: u32,
    pub hop_count: u8,
    pub max_hops: u8,
    pub expires_ns: i64,
    pub local_origin: bool,
}

impl SnDtnSpoolSlot {
    /// Returns `true` when this slot belongs to the preemptive `Control` pool (`<= 4 KiB`).
    #[must_use]
    pub const fn is_control(&self) -> bool {
        self.payload_len <= SN_DTN_CONTROL_MAX_BYTES
    }
}

/// Fixed-capacity zero-alloc `#![no_std]` DTN spool ring with control preemption,
/// replay suppression, tombstone purge, and local-origin DoS eviction protection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SnDtnSpoolRing<const CAP: usize> {
    slots: [Option<SnDtnSpoolSlot>; CAP],
    seen_ids: [[u8; 32]; SN_DTN_RING_MAX_SEEN],
    seen_len: usize,
    seen_head: usize,
    tombstoned_ids: [[u8; 32]; SN_DTN_RING_MAX_SEEN],
    tomb_len: usize,
    tomb_head: usize,
}

impl<const CAP: usize> Default for SnDtnSpoolRing<CAP> {
    fn default() -> Self {
        Self::new()
    }
}

impl<const CAP: usize> SnDtnSpoolRing<CAP> {
    /// Creates an empty fixed-capacity DTN spool ring.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            slots: [None; CAP],
            seen_ids: [[0u8; 32]; SN_DTN_RING_MAX_SEEN],
            seen_len: 0,
            seen_head: 0,
            tombstoned_ids: [[0u8; 32]; SN_DTN_RING_MAX_SEEN],
            tomb_len: 0,
            tomb_head: 0,
        }
    }

    /// Returns the number of currently active queued slots.
    #[must_use]
    pub fn len(&self) -> usize {
        self.slots.iter().filter(|s| s.is_some()).count()
    }

    /// Returns `true` when zero slots are active.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Returns `true` when `id` appears in the bounded replay-suppression ring.
    #[must_use]
    pub fn has_seen(&self, id: &[u8; 32]) -> bool {
        self.seen_ids[..self.seen_len].iter().any(|seen| seen == id)
    }

    /// Returns `true` when `id` appears in the bounded delivery-tombstone ring.
    #[must_use]
    pub fn is_tombstoned(&self, id: &[u8; 32]) -> bool {
        self.tombstoned_ids[..self.tomb_len]
            .iter()
            .any(|tomb| tomb == id)
    }

    fn record_seen(&mut self, id: [u8; 32]) {
        if self.has_seen(&id) {
            return;
        }
        self.seen_ids[self.seen_head] = id;
        self.seen_head = (self.seen_head + 1) % SN_DTN_RING_MAX_SEEN;
        if self.seen_len < SN_DTN_RING_MAX_SEEN {
            self.seen_len += 1;
        }
    }

    fn record_tombstone(&mut self, id: [u8; 32]) {
        if self.is_tombstoned(&id) {
            return;
        }
        self.tombstoned_ids[self.tomb_head] = id;
        self.tomb_head = (self.tomb_head + 1) % SN_DTN_RING_MAX_SEEN;
        if self.tomb_len < SN_DTN_RING_MAX_SEEN {
            self.tomb_len += 1;
        }
    }

    /// Clears expired slots (`expires_ns <= now_ns`) and returns how many were removed.
    pub fn evict_expired(&mut self, now_ns: i64) -> usize {
        if now_ns <= 0 {
            return 0;
        }
        let mut removed = 0usize;
        for slot in &mut self.slots {
            if let Some(entry) = *slot
                && entry.expires_ns <= now_ns
            {
                *slot = None;
                removed += 1;
            }
        }
        removed
    }

    /// Inserts a validated slot, suppressing replays/tombstones and protecting local-origin slots.
    pub fn insert(&mut self, slot: SnDtnSpoolSlot, now_ns: i64) -> Result<bool, CryptoError> {
        if now_ns <= 0
            || slot.bundle_id == [0u8; 32]
            || slot.payload_len == 0
            || slot.payload_len > SN_DTN_MAX_PAYLOAD_BYTES
            || slot.max_hops == 0
            || slot.max_hops > SN_DTN_MAX_HOPS
            || slot.hop_count > slot.max_hops
            || slot.expires_ns <= now_ns
            || slot.expires_ns.saturating_sub(now_ns) > SN_DTN_MAX_TTL_NS
        {
            return Err(CryptoError::VerificationFailed);
        }
        let _ = self.evict_expired(now_ns);
        if self.is_tombstoned(&slot.bundle_id)
            || self.has_seen(&slot.bundle_id)
            || self
                .slots
                .iter()
                .flatten()
                .any(|entry| entry.bundle_id == slot.bundle_id)
        {
            return Ok(false);
        }
        if CAP == 0 {
            return Err(CryptoError::BufferTooSmall);
        }

        if let Some(empty) = self.slots.iter_mut().find(|s| s.is_none()) {
            *empty = Some(slot);
            self.record_seen(slot.bundle_id);
            return Ok(true);
        }

        // Prefer evicting the non-local slot with highest hop_count, then earliest expiry.
        let mut victim_idx: Option<usize> = None;
        for (idx, entry_opt) in self.slots.iter().enumerate() {
            let Some(entry) = *entry_opt else {
                continue;
            };
            if entry.local_origin {
                continue;
            }
            victim_idx = match victim_idx {
                None => Some(idx),
                Some(best_i) => {
                    if let Some(best) = self.slots[best_i] {
                        if (entry.hop_count, core::cmp::Reverse(entry.expires_ns))
                            > (best.hop_count, core::cmp::Reverse(best.expires_ns))
                        {
                            Some(idx)
                        } else {
                            Some(best_i)
                        }
                    } else {
                        Some(idx)
                    }
                }
            };
        }

        if victim_idx.is_none() {
            if !slot.local_origin {
                // Do not let relayed bundles evict local-origin entries.
                return Ok(false);
            }
            for (idx, entry_opt) in self.slots.iter().enumerate() {
                let Some(entry) = *entry_opt else {
                    continue;
                };
                victim_idx = match victim_idx {
                    None => Some(idx),
                    Some(best_i) => {
                        if let Some(best) = self.slots[best_i] {
                            if entry.expires_ns < best.expires_ns {
                                Some(idx)
                            } else {
                                Some(best_i)
                            }
                        } else {
                            Some(idx)
                        }
                    }
                };
            }
        }

        if let Some(idx) = victim_idx {
            self.slots[idx] = Some(slot);
            self.record_seen(slot.bundle_id);
            Ok(true)
        } else {
            Ok(false)
        }
    }

    /// Purges any queued slot matching `bundle_id` and records a tombstone to block re-insertion.
    pub fn mark_tombstoned(&mut self, bundle_id: [u8; 32]) -> bool {
        if bundle_id == [0u8; 32] {
            return false;
        }
        for slot in &mut self.slots {
            if let Some(entry) = *slot
                && entry.bundle_id == bundle_id
            {
                *slot = None;
            }
        }
        self.record_tombstone(bundle_id);
        self.record_seen(bundle_id);
        true
    }

    /// Returns the next forwarding copy (`hop_count + 1`, `local_origin = false`),
    /// preempting `Bulk` bundles whenever any `Control` bundle is ready.
    #[must_use]
    pub fn next_prioritized_for_forward(&self, now_ns: i64) -> Option<SnDtnSpoolSlot> {
        if now_ns <= 0 {
            return None;
        }
        let mut best_ctrl: Option<SnDtnSpoolSlot> = None;
        let mut best_bulk: Option<SnDtnSpoolSlot> = None;
        for entry_opt in &self.slots {
            let Some(entry) = *entry_opt else {
                continue;
            };
            if entry.expires_ns <= now_ns || entry.hop_count >= entry.max_hops {
                continue;
            }
            let target = if entry.is_control() {
                &mut best_ctrl
            } else {
                &mut best_bulk
            };
            *target = match *target {
                None => Some(entry),
                Some(cur) if entry.expires_ns < cur.expires_ns => Some(entry),
                Some(cur) => Some(cur),
            };
        }
        best_ctrl.or(best_bulk).map(|mut entry| {
            entry.hop_count = entry.hop_count.saturating_add(1);
            entry.local_origin = false;
            entry
        })
    }

    /// Builds a fail-closed [`SnDtnSpoolTelemetry`] snapshot for `transport_mode`.
    #[must_use]
    pub fn telemetry(&self, transport_mode: u8) -> SnDtnSpoolTelemetry {
        if transport_mode == DTN_TRANSPORT_DISABLED || transport_mode > DTN_TRANSPORT_L2CAP_COC {
            return SnDtnSpoolTelemetry::disabled();
        }
        let mut control_bundles = 0u32;
        let mut bulk_bundles = 0u32;
        for entry in self.slots.iter().flatten() {
            if entry.is_control() {
                control_bundles = control_bundles.saturating_add(1);
            } else {
                bulk_bundles = bulk_bundles.saturating_add(1);
            }
        }
        SnDtnSpoolTelemetry {
            transport_mode,
            queued_bundles: control_bundles.saturating_add(bulk_bundles),
            control_bundles,
            bulk_bundles,
            tombstones: self.tomb_len as u32,
        }
    }

    /// Builds a bounded zero-alloc anti-entropy summary of active and tombstoned bundle prefixes.
    #[must_use]
    pub fn have_summary<const MAX: usize>(&self) -> SnDtnHaveSummary<MAX> {
        let mut summary = SnDtnHaveSummary::new();
        for entry in self.slots.iter().flatten() {
            let _ = summary.push_prefix(SnDtnHaveSummary::<MAX>::prefix_of(&entry.bundle_id));
        }
        for tomb_id in &self.tombstoned_ids[..self.tomb_len] {
            let _ = summary.push_prefix(SnDtnHaveSummary::<MAX>::prefix_of(tomb_id));
        }
        summary
    }

    /// Encodes this ring's 17-byte binary DTN spool telemetry snapshot into `out`.
    pub fn encode_telemetry_into(
        &self,
        transport_mode: u8,
        out: &mut [u8],
    ) -> Result<usize, CryptoError> {
        if transport_mode > DTN_TRANSPORT_L2CAP_COC {
            return Err(CryptoError::InvalidDomainTag);
        }
        self.telemetry(transport_mode).encode_into(out)
    }

    /// Encodes this ring's bounded anti-entropy prefix summary directly into `out`.
    pub fn encode_have_summary_into<const MAX: usize>(
        &self,
        out: &mut [u8],
    ) -> Result<usize, CryptoError> {
        self.have_summary::<MAX>().encode_into(out)
    }

    /// Returns the next forwarding copy absent from `peer_have`, preempting `Control` ahead of `Bulk`.
    #[must_use]
    pub fn next_missing_for_peer<const MAX: usize>(
        &self,
        peer_have: &SnDtnHaveSummary<MAX>,
        now_ns: i64,
    ) -> Option<SnDtnSpoolSlot> {
        if now_ns <= 0 {
            return None;
        }
        let mut best_ctrl: Option<SnDtnSpoolSlot> = None;
        let mut best_bulk: Option<SnDtnSpoolSlot> = None;
        for entry_opt in &self.slots {
            let Some(entry) = *entry_opt else {
                continue;
            };
            if entry.expires_ns <= now_ns || entry.hop_count >= entry.max_hops {
                continue;
            }
            if peer_have.contains_bundle(&entry.bundle_id) {
                continue;
            }
            let target = if entry.is_control() {
                &mut best_ctrl
            } else {
                &mut best_bulk
            };
            *target = match *target {
                None => Some(entry),
                Some(cur) if entry.expires_ns < cur.expires_ns => Some(entry),
                Some(cur) => Some(cur),
            };
        }
        best_ctrl.or(best_bulk).map(|mut entry| {
            entry.hop_count = entry.hop_count.saturating_add(1);
            entry.local_origin = false;
            entry
        })
    }

    /// Formats this ring's fail-closed DTN HUD summary badge directly into `out` without heap allocation.
    pub fn write_summary_badge_into(
        &self,
        transport_mode: u8,
        out: &mut [u8],
    ) -> Result<usize, CryptoError> {
        if transport_mode > DTN_TRANSPORT_L2CAP_COC {
            return Err(CryptoError::InvalidDomainTag);
        }
        self.telemetry(transport_mode).write_summary_badge_into(out)
    }

    /// Decodes a `v1` binary `HaveSummary` wire frame fail-closed and returns the next prioritized missing bundle.
    pub fn next_missing_for_peer_from_wire<const MAX: usize>(
        &self,
        peer_have_wire: &[u8],
        now_ns: i64,
    ) -> Result<Option<SnDtnSpoolSlot>, CryptoError> {
        let peer_have = SnDtnHaveSummary::<MAX>::decode_from(peer_have_wire)?;
        Ok(self.next_missing_for_peer(&peer_have, now_ns))
    }
}

/// Prefix width in bytes for zero-alloc anti-entropy summaries.
pub const SN_DTN_HAVE_PREFIX_BYTES: usize = 8;

/// Fixed-capacity zero-alloc anti-entropy summary of bundle ID prefixes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SnDtnHaveSummary<const MAX: usize> {
    prefixes: [[u8; SN_DTN_HAVE_PREFIX_BYTES]; MAX],
    len: usize,
}

impl<const MAX: usize> Default for SnDtnHaveSummary<MAX> {
    fn default() -> Self {
        Self::new()
    }
}

impl<const MAX: usize> SnDtnHaveSummary<MAX> {
    /// Creates an empty prefix summary.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            prefixes: [[0u8; SN_DTN_HAVE_PREFIX_BYTES]; MAX],
            len: 0,
        }
    }

    /// Returns the number of stored prefixes.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.len
    }

    /// Returns `true` when zero prefixes are stored.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Returns the populated slice of prefixes.
    #[must_use]
    pub fn as_slice(&self) -> &[[u8; SN_DTN_HAVE_PREFIX_BYTES]] {
        &self.prefixes[..self.len]
    }

    /// Extracts the leading [`SN_DTN_HAVE_PREFIX_BYTES`] bytes of `bundle_id`.
    #[must_use]
    pub fn prefix_of(bundle_id: &[u8; 32]) -> [u8; SN_DTN_HAVE_PREFIX_BYTES] {
        let mut p = [0u8; SN_DTN_HAVE_PREFIX_BYTES];
        p.copy_from_slice(&bundle_id[..SN_DTN_HAVE_PREFIX_BYTES]);
        p
    }

    /// Returns `true` when the prefix of `bundle_id` is present in this summary.
    #[must_use]
    pub fn contains_bundle(&self, bundle_id: &[u8; 32]) -> bool {
        let needle = Self::prefix_of(bundle_id);
        self.as_slice().contains(&needle)
    }

    /// Inserts `prefix` if not already present, returning `false` when full.
    pub fn push_prefix(&mut self, prefix: [u8; SN_DTN_HAVE_PREFIX_BYTES]) -> bool {
        if self.as_slice().contains(&prefix) {
            return true;
        }
        if self.len >= MAX {
            return false;
        }
        self.prefixes[self.len] = prefix;
        self.len += 1;
        true
    }

    /// Returns the exact encoded wire length of this summary in bytes.
    #[must_use]
    pub const fn encoded_len(&self) -> usize {
        SN_DTN_HAVE_HEADER_BYTES + self.len * SN_DTN_HAVE_PREFIX_BYTES
    }

    /// Encodes this summary into `out` with zero heap allocation.
    pub fn encode_into(&self, out: &mut [u8]) -> Result<usize, CryptoError> {
        if self.len > u16::MAX as usize {
            return Err(CryptoError::BufferTooSmall);
        }
        let needed = self.encoded_len();
        if out.len() < needed {
            return Err(CryptoError::BufferTooSmall);
        }
        out[0] = SN_DTN_HAVE_WIRE_VERSION;
        out[1..3].copy_from_slice(&(self.len as u16).to_le_bytes());
        for (idx, prefix) in self.as_slice().iter().enumerate() {
            let start = SN_DTN_HAVE_HEADER_BYTES + idx * SN_DTN_HAVE_PREFIX_BYTES;
            out[start..start + SN_DTN_HAVE_PREFIX_BYTES].copy_from_slice(prefix);
        }
        Ok(needed)
    }

    /// Decodes a summary from `raw`, rejecting bad versions, overflows, trailing bytes, or duplicates.
    pub fn decode_from(raw: &[u8]) -> Result<Self, CryptoError> {
        if raw.len() < SN_DTN_HAVE_HEADER_BYTES || raw[0] != SN_DTN_HAVE_WIRE_VERSION {
            return Err(CryptoError::InvalidDomainTag);
        }
        let count = u16::from_le_bytes([raw[1], raw[2]]) as usize;
        if count > MAX {
            return Err(CryptoError::BufferTooSmall);
        }
        let expected_len = SN_DTN_HAVE_HEADER_BYTES + count * SN_DTN_HAVE_PREFIX_BYTES;
        if raw.len() != expected_len {
            return Err(CryptoError::VerificationFailed);
        }
        let mut summary = Self::new();
        for idx in 0..count {
            let start = SN_DTN_HAVE_HEADER_BYTES + idx * SN_DTN_HAVE_PREFIX_BYTES;
            let mut prefix = [0u8; SN_DTN_HAVE_PREFIX_BYTES];
            prefix.copy_from_slice(&raw[start..start + SN_DTN_HAVE_PREFIX_BYTES]);
            if summary.as_slice().contains(&prefix) {
                return Err(CryptoError::VerificationFailed);
            }
            if !summary.push_prefix(prefix) {
                return Err(CryptoError::BufferTooSmall);
            }
        }
        Ok(summary)
    }
}

fn tombstone_signing_bytes(bundle_id: &[u8; 32], delivered_ns: i64) -> [u8; 61] {
    let mut out = [0u8; 61];
    out[..21].copy_from_slice(SN_DTN_TOMBSTONE_DOMAIN);
    out[21..53].copy_from_slice(bundle_id);
    out[53..61].copy_from_slice(&delivered_ns.to_le_bytes());
    out
}

/// Zero-alloc Ed25519-signed DTN delivery tombstone matching `srx-collab`'s wire contract.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SnDtnDeliveryTombstone {
    pub bundle_id: [u8; 32],
    pub delivered_ns: i64,
    pub tombstone_vk: [u8; ED25519_PUBLIC_KEY_BYTES],
    pub signature: [u8; ED25519_SIGNATURE_BYTES],
}

impl SnDtnDeliveryTombstone {
    /// Signs a delivery tombstone for `bundle_id` at `delivered_ns`.
    pub fn sign(
        bundle_id: [u8; 32],
        delivered_ns: i64,
        seed: &[u8; ED25519_SEED_BYTES],
    ) -> Result<Self, CryptoError> {
        if is_all_zero(&bundle_id) || delivered_ns <= 0 || is_all_zero(seed) {
            return Err(CryptoError::VerificationFailed);
        }
        let tombstone_vk = ed25519_public_key(seed);
        let msg = tombstone_signing_bytes(&bundle_id, delivered_ns);
        let signature = ed25519_sign(seed, &msg);
        Ok(Self {
            bundle_id,
            delivered_ns,
            tombstone_vk,
            signature,
        })
    }

    /// Verifies this tombstone against `expected_vk` using constant-time key comparison.
    pub fn verify(&self, expected_vk: &[u8; ED25519_PUBLIC_KEY_BYTES]) -> Result<(), CryptoError> {
        if is_all_zero(&self.bundle_id)
            || self.delivered_ns <= 0
            || is_all_zero(expected_vk)
            || is_all_zero(&self.signature)
            || !ct_eq_bytes(&self.tombstone_vk, expected_vk)
        {
            return Err(CryptoError::VerificationFailed);
        }
        let msg = tombstone_signing_bytes(&self.bundle_id, self.delivered_ns);
        ed25519_verify(expected_vk, &msg, &self.signature)
    }

    /// Encodes this tombstone into 137 bytes (`version || bundle_id || delivered_ns || vk || sig`).
    pub fn encode_into(&self, out: &mut [u8]) -> Result<usize, CryptoError> {
        if is_all_zero(&self.bundle_id)
            || self.delivered_ns <= 0
            || is_all_zero(&self.tombstone_vk)
            || is_all_zero(&self.signature)
        {
            return Err(CryptoError::VerificationFailed);
        }
        if out.len() < SN_DTN_TOMBSTONE_WIRE_BYTES {
            return Err(CryptoError::BufferTooSmall);
        }
        out[0] = SN_DTN_TOMBSTONE_WIRE_VERSION;
        out[1..33].copy_from_slice(&self.bundle_id);
        out[33..41].copy_from_slice(&self.delivered_ns.to_le_bytes());
        out[41..73].copy_from_slice(&self.tombstone_vk);
        out[73..137].copy_from_slice(&self.signature);
        Ok(SN_DTN_TOMBSTONE_WIRE_BYTES)
    }

    /// Decodes a 137-byte tombstone frame, rejecting bad versions or zero/invalid fields.
    pub fn decode_from(raw: &[u8]) -> Result<Self, CryptoError> {
        if raw.len() != SN_DTN_TOMBSTONE_WIRE_BYTES {
            return Err(CryptoError::VerificationFailed);
        }
        if raw[0] != SN_DTN_TOMBSTONE_WIRE_VERSION {
            return Err(CryptoError::InvalidDomainTag);
        }
        let mut bundle_id = [0u8; 32];
        bundle_id.copy_from_slice(&raw[1..33]);
        let delivered_ns = i64::from_le_bytes([
            raw[33], raw[34], raw[35], raw[36], raw[37], raw[38], raw[39], raw[40],
        ]);
        let mut tombstone_vk = [0u8; ED25519_PUBLIC_KEY_BYTES];
        tombstone_vk.copy_from_slice(&raw[41..73]);
        let mut signature = [0u8; ED25519_SIGNATURE_BYTES];
        signature.copy_from_slice(&raw[73..137]);
        if is_all_zero(&bundle_id)
            || delivered_ns <= 0
            || is_all_zero(&tombstone_vk)
            || is_all_zero(&signature)
        {
            return Err(CryptoError::VerificationFailed);
        }
        Ok(Self {
            bundle_id,
            delivered_ns,
            tombstone_vk,
            signature,
        })
    }
}

impl<const CAP: usize> SnDtnSpoolRing<CAP> {
    /// Verifies a signed tombstone against `expected_vk` before purging and recording it.
    pub fn apply_signed_tombstone(
        &mut self,
        tombstone: &SnDtnDeliveryTombstone,
        expected_vk: &[u8; ED25519_PUBLIC_KEY_BYTES],
    ) -> Result<bool, CryptoError> {
        tombstone.verify(expected_vk)?;
        Ok(self.mark_tombstoned(tombstone.bundle_id))
    }

    /// Decodes and verifies a 137-byte `v1` signed tombstone wire frame before purging and recording it.
    pub fn apply_signed_tombstone_wire(
        &mut self,
        raw: &[u8],
        expected_vk: &[u8; ED25519_PUBLIC_KEY_BYTES],
    ) -> Result<bool, CryptoError> {
        let tombstone = SnDtnDeliveryTombstone::decode_from(raw)?;
        self.apply_signed_tombstone(&tombstone, expected_vk)
    }
}

/// Fixed 33-byte rotating `K_disc` discovery beacon matching `srx-collab`'s wire layout.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SnDtnBeaconFrame {
    pub epoch: u64,
    pub time_slot: u64,
    pub tag: [u8; SN_DTN_BEACON_TAG_BYTES],
}

impl SnDtnBeaconFrame {
    /// Encodes this beacon into 33 little-endian bytes (`version || epoch || slot || tag`).
    pub fn encode_into(&self, out: &mut [u8]) -> Result<usize, CryptoError> {
        if self.epoch == 0 || is_all_zero(&self.tag) {
            return Err(CryptoError::VerificationFailed);
        }
        if out.len() < SN_DTN_BEACON_WIRE_BYTES {
            return Err(CryptoError::BufferTooSmall);
        }
        out[0] = SN_DTN_BEACON_WIRE_VERSION;
        out[1..9].copy_from_slice(&self.epoch.to_le_bytes());
        out[9..17].copy_from_slice(&self.time_slot.to_le_bytes());
        out[17..33].copy_from_slice(&self.tag);
        Ok(SN_DTN_BEACON_WIRE_BYTES)
    }

    /// Decodes a 33-byte beacon frame, rejecting bad versions or zero epoch/tag fields.
    pub fn decode_from(raw: &[u8]) -> Result<Self, CryptoError> {
        if raw.len() != SN_DTN_BEACON_WIRE_BYTES {
            return Err(CryptoError::VerificationFailed);
        }
        if raw[0] != SN_DTN_BEACON_WIRE_VERSION {
            return Err(CryptoError::InvalidDomainTag);
        }
        let epoch = u64::from_le_bytes([
            raw[1], raw[2], raw[3], raw[4], raw[5], raw[6], raw[7], raw[8],
        ]);
        let time_slot = u64::from_le_bytes([
            raw[9], raw[10], raw[11], raw[12], raw[13], raw[14], raw[15], raw[16],
        ]);
        let mut tag = [0u8; SN_DTN_BEACON_TAG_BYTES];
        tag.copy_from_slice(&raw[17..33]);
        if epoch == 0 || is_all_zero(&tag) {
            return Err(CryptoError::VerificationFailed);
        }
        Ok(Self {
            epoch,
            time_slot,
            tag,
        })
    }
}

/// Zero-alloc revocation-driven rotating discovery key (`K_disc`) epoch state.
pub struct SnDtnDiscoveryEpoch<const MAX_REVOKED: usize> {
    epoch: u64,
    k_disc: [u8; 32],
    revoked_peers: [[u8; 32]; MAX_REVOKED],
    revoked_len: usize,
    revoked_head: usize,
}

impl<const MAX_REVOKED: usize> core::fmt::Debug for SnDtnDiscoveryEpoch<MAX_REVOKED> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("SnDtnDiscoveryEpoch")
            .field("epoch", &self.epoch)
            .field("revoked_count", &self.revoked_len)
            .finish_non_exhaustive()
    }
}

impl<const MAX_REVOKED: usize> Drop for SnDtnDiscoveryEpoch<MAX_REVOKED> {
    fn drop(&mut self) {
        zeroize(&mut self.k_disc);
    }
}

impl<const MAX_REVOKED: usize> SnDtnDiscoveryEpoch<MAX_REVOKED> {
    /// Initializes epoch `1`, rejecting an all-zero `initial_seed`.
    pub fn try_new(initial_seed: [u8; 32]) -> Result<Self, CryptoError> {
        if is_all_zero(&initial_seed) {
            return Err(CryptoError::VerificationFailed);
        }
        Ok(Self {
            epoch: 1,
            k_disc: initial_seed,
            revoked_peers: [[0u8; 32]; MAX_REVOKED],
            revoked_len: 0,
            revoked_head: 0,
        })
    }

    /// Returns the active discovery epoch.
    #[must_use]
    pub const fn epoch(&self) -> u64 {
        self.epoch
    }

    /// Returns `true` when `peer_id` is in the bounded revoked peer ring.
    #[must_use]
    pub fn is_peer_revoked(&self, peer_id: &[u8; 32]) -> bool {
        self.revoked_peers[..self.revoked_len]
            .iter()
            .any(|p| p == peer_id)
    }

    /// Derives a truncated 16-byte beacon tag for `time_slot` under the current `K_disc`.
    #[must_use]
    pub fn beacon_tag(&self, time_slot: u64) -> [u8; SN_DTN_BEACON_TAG_BYTES] {
        let mut msg = [0u8; SN_DTN_KDISC_BEACON_INFO.len() + 16];
        msg[..SN_DTN_KDISC_BEACON_INFO.len()].copy_from_slice(SN_DTN_KDISC_BEACON_INFO);
        msg[SN_DTN_KDISC_BEACON_INFO.len()..SN_DTN_KDISC_BEACON_INFO.len() + 8]
            .copy_from_slice(&self.epoch.to_le_bytes());
        msg[SN_DTN_KDISC_BEACON_INFO.len() + 8..].copy_from_slice(&time_slot.to_le_bytes());
        let mut digest = hmac_sha256(&self.k_disc, &msg);
        zeroize(&mut msg);
        let mut tag = [0u8; SN_DTN_BEACON_TAG_BYTES];
        tag.copy_from_slice(&digest[..SN_DTN_BEACON_TAG_BYTES]);
        zeroize(&mut digest);
        tag
    }

    /// Emits a signed-epoch discovery beacon frame for `time_slot`.
    #[must_use]
    pub fn emit_beacon(&self, time_slot: u64) -> SnDtnBeaconFrame {
        SnDtnBeaconFrame {
            epoch: self.epoch,
            time_slot,
            tag: self.beacon_tag(time_slot),
        }
    }

    /// Verifies a beacon frame in constant time against the active epoch and `K_disc`.
    #[must_use]
    pub fn verify_beacon(&self, frame: &SnDtnBeaconFrame) -> bool {
        if frame.epoch == 0 || frame.epoch != self.epoch || is_all_zero(&frame.tag) {
            return false;
        }
        if is_all_zero(&self.k_disc) {
            return false;
        }
        let expected = self.beacon_tag(frame.time_slot);
        ct_eq_bytes(&expected, &frame.tag)
    }

    /// Emits and encodes a 33-byte `v1` rotating discovery beacon directly into `out`.
    pub fn emit_beacon_wire_into(
        &self,
        time_slot: u64,
        out: &mut [u8],
    ) -> Result<usize, CryptoError> {
        self.emit_beacon(time_slot).encode_into(out)
    }

    /// Decodes a 33-byte `v1` beacon wire frame and verifies it in constant time against the active epoch.
    #[must_use]
    pub fn verify_beacon_wire(&self, raw: &[u8]) -> bool {
        match SnDtnBeaconFrame::decode_from(raw) {
            Ok(frame) => self.verify_beacon(&frame),
            Err(_) => false,
        }
    }

    /// Rotates `K_disc` forward on revocation so prior-epoch beacons fail immediately.
    pub fn rotate_on_revocation(
        &mut self,
        revoked_peer_id: [u8; 32],
        mut fresh_entropy: [u8; 32],
    ) -> Result<u64, CryptoError> {
        if is_all_zero(&revoked_peer_id) || is_all_zero(&fresh_entropy) || is_all_zero(&self.k_disc)
        {
            zeroize(&mut fresh_entropy);
            return Err(CryptoError::VerificationFailed);
        }
        let Some(next_epoch) = self.epoch.checked_add(1) else {
            zeroize(&mut fresh_entropy);
            return Err(CryptoError::VerificationFailed);
        };
        let mut material = [0u8; SN_DTN_KDISC_ROTATE_INFO.len() + 32 + 32 + 8];
        let mut off = 0;
        material[off..off + SN_DTN_KDISC_ROTATE_INFO.len()]
            .copy_from_slice(SN_DTN_KDISC_ROTATE_INFO);
        off += SN_DTN_KDISC_ROTATE_INFO.len();
        material[off..off + 32].copy_from_slice(&revoked_peer_id);
        off += 32;
        material[off..off + 32].copy_from_slice(&fresh_entropy);
        zeroize(&mut fresh_entropy);
        off += 32;
        material[off..off + 8].copy_from_slice(&next_epoch.to_le_bytes());

        let mut next_key = hmac_sha256(&self.k_disc, &material);
        zeroize(&mut material);
        if is_all_zero(&next_key) {
            zeroize(&mut next_key);
            return Err(CryptoError::VerificationFailed);
        }
        if MAX_REVOKED > 0 && !self.is_peer_revoked(&revoked_peer_id) {
            self.revoked_peers[self.revoked_head] = revoked_peer_id;
            self.revoked_head = (self.revoked_head + 1) % MAX_REVOKED;
            if self.revoked_len < MAX_REVOKED {
                self.revoked_len += 1;
            }
        }
        zeroize(&mut self.k_disc);
        self.k_disc.copy_from_slice(&next_key);
        zeroize(&mut next_key);
        self.epoch = next_epoch;
        Ok(next_epoch)
    }
}

/// Canonical RFC 9285 Base45 alphabet (45 ASCII bytes).
pub const SN_BASE45_ALPHABET: &[u8; 45] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ $%*+-./:";

/// Returns the exact Base45 encoded length for `input_len` raw bytes.
#[must_use]
pub const fn sn_base45_encoded_len(input_len: usize) -> usize {
    (input_len / 2)
        .saturating_mul(3)
        .saturating_add((input_len % 2) * 2)
}

fn sn_base45_digit(byte: u8) -> Option<u32> {
    let mut i = 0usize;
    while i < SN_BASE45_ALPHABET.len() {
        if SN_BASE45_ALPHABET[i] == byte {
            return Some(i as u32);
        }
        i += 1;
    }
    None
}

/// Encodes `input` into canonical RFC 9285 Base45 ASCII bytes inside `out`.
pub fn sn_base45_encode_into(input: &[u8], out: &mut [u8]) -> Result<usize, CryptoError> {
    let needed = (input.len() / 2)
        .checked_mul(3)
        .and_then(|n| n.checked_add((input.len() % 2) * 2))
        .ok_or(CryptoError::BufferTooSmall)?;
    if out.len() < needed {
        return Err(CryptoError::BufferTooSmall);
    }
    let mut in_idx = 0usize;
    let mut out_idx = 0usize;
    while in_idx + 2 <= input.len() {
        let val = u32::from(input[in_idx]) * 256 + u32::from(input[in_idx + 1]);
        let c = val % 45;
        let d = (val / 45) % 45;
        let e = val / 2025;
        out[out_idx] = SN_BASE45_ALPHABET[c as usize];
        out[out_idx + 1] = SN_BASE45_ALPHABET[d as usize];
        out[out_idx + 2] = SN_BASE45_ALPHABET[e as usize];
        in_idx += 2;
        out_idx += 3;
    }
    if in_idx < input.len() {
        let val = u32::from(input[in_idx]);
        let c = val % 45;
        let d = val / 45;
        out[out_idx] = SN_BASE45_ALPHABET[c as usize];
        out[out_idx + 1] = SN_BASE45_ALPHABET[d as usize];
        out_idx += 2;
    }
    Ok(out_idx)
}

/// Decodes canonical RFC 9285 Base45 ASCII bytes from `input` into `out`.
pub fn sn_base45_decode_into(input: &[u8], out: &mut [u8]) -> Result<usize, CryptoError> {
    let rem_len = input.len() % 3;
    if rem_len == 1 {
        return Err(CryptoError::VerificationFailed);
    }
    let needed = (input.len() / 3) * 2 + usize::from(rem_len == 2);
    if out.len() < needed {
        return Err(CryptoError::BufferTooSmall);
    }
    let mut in_idx = 0usize;
    let mut out_idx = 0usize;
    while in_idx + 3 <= input.len() {
        let Some(c) = sn_base45_digit(input[in_idx]) else {
            zeroize(&mut out[..out_idx]);
            return Err(CryptoError::InvalidDomainTag);
        };
        let Some(d) = sn_base45_digit(input[in_idx + 1]) else {
            zeroize(&mut out[..out_idx]);
            return Err(CryptoError::InvalidDomainTag);
        };
        let Some(e) = sn_base45_digit(input[in_idx + 2]) else {
            zeroize(&mut out[..out_idx]);
            return Err(CryptoError::InvalidDomainTag);
        };
        let val = c + d * 45 + e * 2025;
        if val > 65_535 {
            zeroize(&mut out[..out_idx]);
            return Err(CryptoError::VerificationFailed);
        }
        out[out_idx] = (val >> 8) as u8;
        out[out_idx + 1] = (val & 0xff) as u8;
        in_idx += 3;
        out_idx += 2;
    }
    if rem_len == 2 {
        let Some(c) = sn_base45_digit(input[in_idx]) else {
            zeroize(&mut out[..out_idx]);
            return Err(CryptoError::InvalidDomainTag);
        };
        let Some(d) = sn_base45_digit(input[in_idx + 1]) else {
            zeroize(&mut out[..out_idx]);
            return Err(CryptoError::InvalidDomainTag);
        };
        let val = c + d * 45;
        if val > 255 {
            zeroize(&mut out[..out_idx]);
            return Err(CryptoError::VerificationFailed);
        }
        out[out_idx] = val as u8;
        out_idx += 1;
    }
    Ok(out_idx)
}

/// Header prefix for optical Base45 QR `SyncFrontier` frames.
pub const SN_FRONTIER_QR_PREFIX: &[u8] = b"SRX-FRONTIER-V1:";
/// Maximum numbered optical frames permitted for one `SyncFrontier` waterline.
pub const SN_FRONTIER_QR_MAX_FRAMES: u8 = 8;
/// Maximum RFC 9285 Base45 ASCII characters permitted per optical QR frame.
pub const SN_FRONTIER_QR_MAX_BASE45_CHARS: usize = 4_296;
/// Maximum byte length of the `SRX-FRONTIER-V1:<idx>/<total>:` optical frame header.
pub const SN_FRONTIER_QR_HEADER_BYTES: usize = 20;
/// Maximum Base45 payload characters per QR frame after subtracting the optical header.
pub const SN_FRONTIER_QR_MAX_PAYLOAD_BASE45_CHARS: usize =
    SN_FRONTIER_QR_MAX_BASE45_CHARS - SN_FRONTIER_QR_HEADER_BYTES;
/// Maximum raw binary chunk bytes encoded into one QR V40-L Base45 optical frame (`2_850`).
pub const SN_FRONTIER_QR_MAX_CHUNK_BYTES: usize = (SN_FRONTIER_QR_MAX_PAYLOAD_BASE45_CHARS / 3) * 2;
/// Maximum total raw binary bytes split across `1..=8` QR V40-L optical frames (`22_800`).
pub const SN_FRONTIER_QR_MAX_TOTAL_BYTES: usize =
    SN_FRONTIER_QR_MAX_CHUNK_BYTES * (SN_FRONTIER_QR_MAX_FRAMES as usize);
/// Maximum binary payload bytes per QR version-40 frame.
pub const SN_FRONTIER_QR_MAX_BINARY_BYTES: usize = 2_953;
/// Maximum total wire bytes for one optical QR frame (`prefix + "8/8:" + base45`).
pub const SN_FRONTIER_QR_MAX_FRAME_BYTES: usize =
    SN_FRONTIER_QR_PREFIX.len() + 4 + SN_FRONTIER_QR_MAX_PAYLOAD_BASE45_CHARS;

/// Returns the number of `2_850`-byte QR V40-L optical frames required for `payload_len` bytes.
pub const fn sn_optical_qr_frame_count(payload_len: usize) -> Result<u8, CryptoError> {
    if payload_len == 0 || payload_len > SN_FRONTIER_QR_MAX_TOTAL_BYTES {
        return Err(CryptoError::VerificationFailed);
    }
    let count = payload_len.div_ceil(SN_FRONTIER_QR_MAX_CHUNK_BYTES);
    Ok(count as u8)
}

/// Encodes one 1-indexed chunk of a multi-frame payload into `SRX-FRONTIER-V1:<idx>/<total>:<base45>`.
///
/// Returns `(total_frames, bytes_written)`.
pub fn sn_optical_qr_encode_chunk_into(
    payload: &[u8],
    frame_idx: u8,
    out: &mut [u8],
) -> Result<(u8, usize), CryptoError> {
    let total = sn_optical_qr_frame_count(payload.len())?;
    if frame_idx == 0 || frame_idx > total {
        return Err(CryptoError::VerificationFailed);
    }
    let start = (frame_idx as usize - 1) * SN_FRONTIER_QR_MAX_CHUNK_BYTES;
    let end = (start + SN_FRONTIER_QR_MAX_CHUNK_BYTES).min(payload.len());
    let written = sn_optical_qr_encode_frame_into(frame_idx, total, &payload[start..end], out)?;
    Ok((total, written))
}

/// Encodes one binary payload into `SRX-FRONTIER-V1:<idx>/<total>:<base45>` inside `out`.
pub fn sn_optical_qr_encode_frame_into(
    idx: u8,
    total: u8,
    payload: &[u8],
    out: &mut [u8],
) -> Result<usize, CryptoError> {
    if idx == 0
        || total == 0
        || idx > total
        || total > SN_FRONTIER_QR_MAX_FRAMES
        || payload.is_empty()
        || payload.len() > SN_FRONTIER_QR_MAX_CHUNK_BYTES
    {
        return Err(CryptoError::VerificationFailed);
    }
    let b45_len = sn_base45_encoded_len(payload.len());
    if b45_len > SN_FRONTIER_QR_MAX_PAYLOAD_BASE45_CHARS {
        return Err(CryptoError::VerificationFailed);
    }
    let header_len = SN_FRONTIER_QR_PREFIX.len() + 4;
    let needed = header_len + b45_len;
    if out.len() < needed {
        return Err(CryptoError::BufferTooSmall);
    }
    let prefix_len = SN_FRONTIER_QR_PREFIX.len();
    out[..prefix_len].copy_from_slice(SN_FRONTIER_QR_PREFIX);
    out[prefix_len] = b'0' + idx;
    out[prefix_len + 1] = b'/';
    out[prefix_len + 2] = b'0' + total;
    out[prefix_len + 3] = b':';
    let written = sn_base45_encode_into(payload, &mut out[header_len..needed])?;
    Ok(header_len + written)
}

fn parse_optical_qr_header(frame: &[u8]) -> Result<(u8, u8, &[u8]), CryptoError> {
    let prefix_len = SN_FRONTIER_QR_PREFIX.len();
    let header_len = prefix_len + 4;
    if frame.len() > SN_FRONTIER_QR_MAX_FRAME_BYTES || frame.len() <= header_len {
        return Err(CryptoError::VerificationFailed);
    }
    if &frame[..prefix_len] != SN_FRONTIER_QR_PREFIX {
        return Err(CryptoError::InvalidDomainTag);
    }
    if !matches!(frame[prefix_len], b'1'..=b'8')
        || frame[prefix_len + 1] != b'/'
        || !matches!(frame[prefix_len + 2], b'1'..=b'8')
        || frame[prefix_len + 3] != b':'
    {
        return Err(CryptoError::VerificationFailed);
    }
    let idx = frame[prefix_len] - b'0';
    let total = frame[prefix_len + 2] - b'0';
    if idx > total || total > SN_FRONTIER_QR_MAX_FRAMES {
        return Err(CryptoError::VerificationFailed);
    }
    let b45 = &frame[header_len..];
    if b45.is_empty() || b45.len() > SN_FRONTIER_QR_MAX_PAYLOAD_BASE45_CHARS {
        return Err(CryptoError::VerificationFailed);
    }
    Ok((idx, total, b45))
}

/// Validates and decodes one `SRX-FRONTIER-V1:<idx>/<total>:<base45>` frame into `out`.
///
/// Returns `(frame_index, frame_total, decoded_len)`.
pub fn sn_optical_qr_decode_frame_into(
    frame: &[u8],
    out: &mut [u8],
) -> Result<(u8, u8, usize), CryptoError> {
    let (idx, total, b45) = parse_optical_qr_header(frame)?;
    let decoded_len = sn_base45_decode_into(b45, out)?;
    if decoded_len == 0 || decoded_len > SN_FRONTIER_QR_MAX_CHUNK_BYTES {
        let wipe_len = decoded_len.min(out.len());
        zeroize(&mut out[..wipe_len]);
        return Err(CryptoError::VerificationFailed);
    }
    Ok((idx, total, decoded_len))
}

/// Zero-alloc, `#![no_std]` out-of-order assembler for `1..=8` optical Base45 QR frames.
///
/// Zeroizes internal payload storage on `reset()` and `Drop`.
#[derive(Clone)]
pub struct SnOpticalQrAssembler<const MAX_BYTES: usize> {
    expected_total: u8,
    received_mask: u8,
    frame_starts: [usize; SN_FRONTIER_QR_MAX_FRAMES as usize],
    frame_lens: [usize; SN_FRONTIER_QR_MAX_FRAMES as usize],
    used: usize,
    storage: [u8; MAX_BYTES],
}

impl<const MAX_BYTES: usize> core::fmt::Debug for SnOpticalQrAssembler<MAX_BYTES> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("SnOpticalQrAssembler")
            .field("expected_total", &self.expected_total)
            .field("received_count", &self.received_count())
            .field("buffered_bytes", &self.used)
            .finish_non_exhaustive()
    }
}

impl<const MAX_BYTES: usize> Drop for SnOpticalQrAssembler<MAX_BYTES> {
    fn drop(&mut self) {
        zeroize(&mut self.storage);
    }
}

impl<const MAX_BYTES: usize> Default for SnOpticalQrAssembler<MAX_BYTES> {
    fn default() -> Self {
        Self::new()
    }
}

impl<const MAX_BYTES: usize> SnOpticalQrAssembler<MAX_BYTES> {
    /// Creates an empty zero-alloc optical QR frame assembler.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            expected_total: 0,
            received_mask: 0,
            frame_starts: [0; SN_FRONTIER_QR_MAX_FRAMES as usize],
            frame_lens: [0; SN_FRONTIER_QR_MAX_FRAMES as usize],
            used: 0,
            storage: [0; MAX_BYTES],
        }
    }

    /// Returns the expected frame total (`0` until the first valid frame arrives).
    #[must_use]
    pub const fn expected_total(&self) -> u8 {
        self.expected_total
    }

    /// Returns the count of unique frames buffered so far.
    #[must_use]
    pub const fn received_count(&self) -> u8 {
        self.received_mask.count_ones() as u8
    }

    /// Returns `true` when every expected frame (`1..=expected_total`) has arrived.
    #[must_use]
    pub const fn is_complete(&self) -> bool {
        self.expected_total > 0 && self.received_count() == self.expected_total
    }

    /// Returns total decoded bytes currently stored in the internal ringless arena.
    #[must_use]
    pub const fn buffered_bytes(&self) -> usize {
        self.used
    }

    /// Zeroizes all buffered bytes and clears frame state for immediate reuse.
    pub fn reset(&mut self) {
        zeroize(&mut self.storage);
        self.expected_total = 0;
        self.received_mask = 0;
        self.frame_starts = [0; SN_FRONTIER_QR_MAX_FRAMES as usize];
        self.frame_lens = [0; SN_FRONTIER_QR_MAX_FRAMES as usize];
        self.used = 0;
    }

    /// Decodes and buffers one optical QR frame directly into `storage`.
    ///
    /// Returns `(received_count, total_frames, is_complete)`.
    pub fn ingest_frame(&mut self, frame: &[u8]) -> Result<(u8, u8, bool), CryptoError> {
        let (idx, total, b45) = parse_optical_qr_header(frame)?;
        if self.expected_total != 0 && self.expected_total != total {
            return Err(CryptoError::VerificationFailed);
        }
        let slot = usize::from(idx - 1);
        let bit = 1u8 << slot;
        if self.received_mask & bit != 0 {
            return Err(CryptoError::VerificationFailed);
        }
        let decoded_len = sn_base45_decode_into(b45, &mut self.storage[self.used..])?;
        if decoded_len == 0 || decoded_len > SN_FRONTIER_QR_MAX_CHUNK_BYTES {
            let wipe_len = decoded_len.min(self.storage.len() - self.used);
            zeroize(&mut self.storage[self.used..self.used + wipe_len]);
            return Err(CryptoError::VerificationFailed);
        }
        self.expected_total = total;
        self.frame_starts[slot] = self.used;
        self.frame_lens[slot] = decoded_len;
        self.used += decoded_len;
        self.received_mask |= bit;
        Ok((
            self.received_count(),
            self.expected_total,
            self.is_complete(),
        ))
    }

    /// Copies all collected frame payloads in canonical `1..=total` order into `out`.
    pub fn reassemble_into(&self, out: &mut [u8]) -> Result<usize, CryptoError> {
        if !self.is_complete() {
            return Err(CryptoError::VerificationFailed);
        }
        if out.len() < self.used {
            return Err(CryptoError::BufferTooSmall);
        }
        let mut written = 0usize;
        let mut slot = 0usize;
        while slot < usize::from(self.expected_total) {
            let start = self.frame_starts[slot];
            let len = self.frame_lens[slot];
            out[written..written + len].copy_from_slice(&self.storage[start..start + len]);
            written += len;
            slot += 1;
        }
        Ok(written)
    }
}

/// Canonical padding buckets shared with `srx-collab` (`ADR-0018`).
pub const SN_DTN_PAD_BUCKETS: &[usize] = &[512, 1_024, 2_048, 4_096, 16_384, 65_536, 262_144];
/// Length prefix (`u32` LE) prepended inside padded DTN envelopes.
pub const SN_DTN_PAD_LEN_PREFIX_BYTES: usize = 4;

/// Returns the smallest canonical bucket in [`SN_DTN_PAD_BUCKETS`] for `plain_len` bytes.
#[must_use]
pub const fn sn_dtn_select_pad_bucket(plain_len: usize) -> Option<usize> {
    if plain_len == 0 {
        return None;
    }
    let Some(framed) = plain_len.checked_add(SN_DTN_PAD_LEN_PREFIX_BYTES) else {
        return None;
    };
    let mut i = 0usize;
    while i < SN_DTN_PAD_BUCKETS.len() {
        let bucket = SN_DTN_PAD_BUCKETS[i];
        if framed <= bucket {
            return Some(bucket);
        }
        i += 1;
    }
    None
}

/// Prefixes `plain` with its `u32` LE length and zero-pads to the smallest canonical bucket in `out`.
pub fn sn_dtn_pad_into(plain: &[u8], out: &mut [u8]) -> Result<usize, CryptoError> {
    let bucket = sn_dtn_select_pad_bucket(plain.len()).ok_or(CryptoError::VerificationFailed)?;
    if out.len() < bucket {
        return Err(CryptoError::BufferTooSmall);
    }
    let len_u32 = u32::try_from(plain.len()).map_err(|_| CryptoError::VerificationFailed)?;
    out[..SN_DTN_PAD_LEN_PREFIX_BYTES].copy_from_slice(&len_u32.to_le_bytes());
    let end = SN_DTN_PAD_LEN_PREFIX_BYTES + plain.len();
    out[SN_DTN_PAD_LEN_PREFIX_BYTES..end].copy_from_slice(plain);
    out[end..bucket].fill(0);
    Ok(bucket)
}

/// Validates canonical minimal bucket sizing and zero tail padding, returning the inner payload slice.
pub fn sn_dtn_unpad(padded: &[u8]) -> Result<&[u8], CryptoError> {
    let mut is_canonical = false;
    let mut i = 0usize;
    while i < SN_DTN_PAD_BUCKETS.len() {
        if SN_DTN_PAD_BUCKETS[i] == padded.len() {
            is_canonical = true;
            break;
        }
        i += 1;
    }
    if !is_canonical {
        return Err(CryptoError::VerificationFailed);
    }
    let inner_len = u32::from_le_bytes([padded[0], padded[1], padded[2], padded[3]]) as usize;
    let end = inner_len
        .checked_add(SN_DTN_PAD_LEN_PREFIX_BYTES)
        .ok_or(CryptoError::VerificationFailed)?;
    if inner_len == 0 || end > padded.len() {
        return Err(CryptoError::VerificationFailed);
    }
    if sn_dtn_select_pad_bucket(inner_len) != Some(padded.len()) {
        return Err(CryptoError::VerificationFailed);
    }
    if !is_all_zero(&padded[end..]) {
        return Err(CryptoError::VerificationFailed);
    }
    Ok(&padded[SN_DTN_PAD_LEN_PREFIX_BYTES..end])
}

#[cfg(test)]
mod dtn_hardening_tests {
    use super::*;
    use crate::mlkem768::xwing_keygen_deterministic;

    #[test]
    fn seal_and_spool_reject_all_zero_ids_nonces_seeds_and_negative_clocks() {
        let pk = xwing_keygen_deterministic(&[0x17u8; XWING_SEED_BYTES]);
        let encap = [0x42u8; XWING_ENCAP_SEED_BYTES];
        let env_id = [0xA5u8; 16];
        let nonce = [0x33u8; CHACHA20_NONCE_BYTES];
        let mut out = [0u8; 2_048];

        assert_eq!(
            dtn_xwing_seal_into(&pk, &encap, &[0u8; 16], &nonce, b"a", b"hi", &mut out),
            Err(CryptoError::VerificationFailed)
        );
        assert_eq!(
            dtn_xwing_seal_into(
                &pk,
                &encap,
                &env_id,
                &[0u8; CHACHA20_NONCE_BYTES],
                b"a",
                b"hi",
                &mut out
            ),
            Err(CryptoError::VerificationFailed)
        );
        assert_eq!(
            dtn_xwing_seal_into(
                &pk,
                &[0u8; XWING_ENCAP_SEED_BYTES],
                &env_id,
                &nonce,
                b"a",
                b"hi",
                &mut out
            ),
            Err(CryptoError::VerificationFailed)
        );

        let mut ring: SnDtnSpoolRing<4> = SnDtnSpoolRing::new();
        let slot = SnDtnSpoolSlot {
            bundle_id: [0x11u8; 32],
            payload_len: 16,
            hop_count: 0,
            max_hops: 2,
            expires_ns: 100,
            local_origin: true,
        };
        assert_eq!(ring.insert(slot, -1), Err(CryptoError::VerificationFailed));
    }

    #[test]
    fn dtn_open_rejects_all_zero_recipient_seed_and_ciphertext() -> Result<(), CryptoError> {
        let seed = [0x17u8; XWING_SEED_BYTES];
        let pk = xwing_keygen_deterministic(&seed);
        let encap = [0x42u8; XWING_ENCAP_SEED_BYTES];
        let env_id = [0xA5u8; 16];
        let nonce = [0x33u8; CHACHA20_NONCE_BYTES];
        let mut packet = [0u8; 2_048];
        let total = dtn_xwing_seal_into(&pk, &encap, &env_id, &nonce, b"a", b"hi", &mut packet)?;
        let mut plain = [0u8; 64];

        assert_eq!(
            dtn_xwing_open_into(&[0u8; XWING_SEED_BYTES], b"a", &packet[..total], &mut plain),
            Err(CryptoError::VerificationFailed)
        );
        packet[29..DTN_XWING_HEADER_BYTES].fill(0);
        assert_eq!(
            dtn_xwing_open_into(&seed, b"a", &packet[..total], &mut plain),
            Err(CryptoError::VerificationFailed)
        );
        Ok(())
    }

    struct StackFmtBuf {
        buf: [u8; 256],
        len: usize,
    }

    impl StackFmtBuf {
        const fn new() -> Self {
            Self {
                buf: [0u8; 256],
                len: 0,
            }
        }

        fn as_str(&self) -> Result<&str, core::str::Utf8Error> {
            core::str::from_utf8(&self.buf[..self.len])
        }
    }

    impl core::fmt::Write for StackFmtBuf {
        fn write_str(&mut self, s: &str) -> core::fmt::Result {
            let bytes = s.as_bytes();
            let avail = self.buf.len().saturating_sub(self.len);
            if bytes.len() > avail {
                return Err(core::fmt::Error);
            }
            self.buf[self.len..self.len + bytes.len()].copy_from_slice(bytes);
            self.len += bytes.len();
            Ok(())
        }
    }

    #[test]
    fn qr_assembler_debug_redacts_storage_and_epoch_rotation_rejects_prior_beacons()
    -> Result<(), CryptoError> {
        let mut frame = [0u8; SN_FRONTIER_QR_MAX_FRAME_BYTES];
        let payload = b"SECRET_PAYLOAD_123";
        let frame_len = sn_optical_qr_encode_frame_into(1, 2, payload, &mut frame)?;

        let mut asm: SnOpticalQrAssembler<64> = SnOpticalQrAssembler::new();
        let (rx, total, complete) = asm.ingest_frame(&frame[..frame_len])?;
        assert_eq!((rx, total, complete), (1, 2, false));

        let mut dbg = StackFmtBuf::new();
        assert!(core::fmt::write(&mut dbg, format_args!("{asm:?}")).is_ok());
        let text = dbg.as_str().map_err(|_| CryptoError::VerificationFailed)?;
        assert!(text.contains("SnOpticalQrAssembler"));
        assert!(!text.contains("storage"));
        assert!(!text.contains("SECRET_PAYLOAD_123"));
        assert!(!text.contains("83"));

        let mut epoch: SnDtnDiscoveryEpoch<4> = SnDtnDiscoveryEpoch::try_new([0x55u8; 32])?;
        let old_beacon = epoch.emit_beacon(7);
        assert!(epoch.verify_beacon(&old_beacon));
        assert_eq!(
            epoch.rotate_on_revocation([0u8; 32], [0x99u8; 32]),
            Err(CryptoError::VerificationFailed)
        );
        assert_eq!(
            epoch.rotate_on_revocation([0x11u8; 32], [0u8; 32]),
            Err(CryptoError::VerificationFailed)
        );
        let next = epoch.rotate_on_revocation([0x11u8; 32], [0x99u8; 32])?;
        assert_eq!(next, 2);
        assert!(!epoch.verify_beacon(&old_beacon));
        let new_beacon = epoch.emit_beacon(7);
        assert!(epoch.verify_beacon(&new_beacon));
        Ok(())
    }

    #[test]
    fn tombstone_rejects_all_zero_seed_and_signature() -> Result<(), CryptoError> {
        assert_eq!(
            SnDtnDeliveryTombstone::sign([0x11u8; 32], 1_000, &[0u8; ED25519_SEED_BYTES]),
            Err(CryptoError::VerificationFailed)
        );

        let mut tomb =
            SnDtnDeliveryTombstone::sign([0x11u8; 32], 1_000, &[0x22u8; ED25519_SEED_BYTES])?;
        let mut wire = [0u8; SN_DTN_TOMBSTONE_WIRE_BYTES];
        assert_eq!(tomb.encode_into(&mut wire)?, SN_DTN_TOMBSTONE_WIRE_BYTES);
        let decoded = SnDtnDeliveryTombstone::decode_from(&wire)?;
        assert_eq!(decoded.verify(&tomb.tombstone_vk), Ok(()));

        tomb.signature = [0u8; ED25519_SIGNATURE_BYTES];
        assert_eq!(
            tomb.verify(&tomb.tombstone_vk),
            Err(CryptoError::VerificationFailed)
        );
        assert_eq!(
            tomb.encode_into(&mut wire),
            Err(CryptoError::VerificationFailed)
        );

        let valid =
            SnDtnDeliveryTombstone::sign([0x11u8; 32], 1_000, &[0x22u8; ED25519_SEED_BYTES])?;
        assert_eq!(valid.encode_into(&mut wire)?, SN_DTN_TOMBSTONE_WIRE_BYTES);
        wire[73..137].fill(0);
        assert_eq!(
            SnDtnDeliveryTombstone::decode_from(&wire),
            Err(CryptoError::VerificationFailed)
        );
        Ok(())
    }

    #[test]
    fn dtn_xwing_open_into_wipes_output_on_every_error_path() -> Result<(), CryptoError> {
        let seed = [0x17u8; XWING_SEED_BYTES];
        let pk = xwing_keygen_deterministic(&seed);
        let encap = [0x42u8; XWING_ENCAP_SEED_BYTES];
        let env_id = [0xA5u8; 16];
        let nonce = [0x33u8; CHACHA20_NONCE_BYTES];
        let mut packet = [0u8; DTN_XWING_OVERHEAD_BYTES + 32];
        let total =
            dtn_xwing_seal_into(&pk, &encap, &env_id, &nonce, b"aad", b"secret", &mut packet)?;

        // Short packet.
        let mut out = [0xA5u8; 32];
        assert_eq!(
            dtn_xwing_open_into(&seed, b"aad", &packet[..8], &mut out),
            Err(CryptoError::BufferTooSmall)
        );
        assert!(out.iter().all(|&b| b == 0));

        // All-zero recipient seed.
        out.fill(0xA5);
        assert_eq!(
            dtn_xwing_open_into(&[0u8; XWING_SEED_BYTES], b"aad", &packet[..total], &mut out),
            Err(CryptoError::VerificationFailed)
        );
        assert!(out.iter().all(|&b| b == 0));

        // Bad version.
        let mut bad_ver = packet;
        bad_ver[0] = DTN_XWING_ENVELOPE_VERSION.wrapping_add(1);
        out.fill(0xA5);
        assert_eq!(
            dtn_xwing_open_into(&seed, b"aad", &bad_ver[..total], &mut out),
            Err(CryptoError::InvalidEnvelopeVersion)
        );
        assert!(out.iter().all(|&b| b == 0));

        // Short output buffer.
        let mut tiny = [0xA5u8; 2];
        assert_eq!(
            dtn_xwing_open_into(&seed, b"aad", &packet[..total], &mut tiny),
            Err(CryptoError::BufferTooSmall)
        );
        assert!(tiny.iter().all(|&b| b == 0));

        // All-zero envelope_id, nonce, and ciphertext.
        for range in [1..17, 17..29, 29..DTN_XWING_HEADER_BYTES] {
            let mut zeroed = packet;
            zeroed[range].fill(0);
            out.fill(0xA5);
            assert_eq!(
                dtn_xwing_open_into(&seed, b"aad", &zeroed[..total], &mut out),
                Err(CryptoError::VerificationFailed)
            );
            assert!(out.iter().all(|&b| b == 0));
        }

        // Wrong AAD fails closed and wipes out.
        out.fill(0xA5);
        assert_eq!(
            dtn_xwing_open_into(&seed, b"bad", &packet[..total], &mut out),
            Err(CryptoError::VerificationFailed)
        );
        assert!(out.iter().all(|&b| b == 0));
        Ok(())
    }

    #[test]
    fn base45_and_optical_qr_wipe_partial_output_on_midstream_decode_error() {
        let mut out = [0u8; 16];
        // First triplet "BB8" decodes cleanly, second triplet "0!0" has invalid char '!'.
        assert_eq!(
            sn_base45_decode_into(b"BB80!0", &mut out),
            Err(CryptoError::InvalidDomainTag)
        );
        assert!(out.iter().all(|&b| b == 0));

        // First triplet "BB8" decodes cleanly, second triplet "ZZZ" is non-canonical.
        assert_eq!(
            sn_base45_decode_into(b"BB8ZZZ", &mut out),
            Err(CryptoError::VerificationFailed)
        );
        assert!(out.iter().all(|&b| b == 0));

        // Assembler leaves storage completely zeroed on mid-frame decode error and reset.
        let mut asm: SnOpticalQrAssembler<32> = SnOpticalQrAssembler::new();
        assert_eq!(
            asm.ingest_frame(b"SRX-FRONTIER-V1:1/1:BB8ZZZ"),
            Err(CryptoError::VerificationFailed)
        );
        assert!(asm.storage.iter().all(|&b| b == 0));
        asm.storage[10] = 0xCC;
        asm.reset();
        assert!(asm.storage.iter().all(|&b| b == 0));
    }

    #[test]
    fn discovery_epoch_rejects_zero_tag_and_preserves_state_on_failed_rotation()
    -> Result<(), CryptoError> {
        let mut epoch: SnDtnDiscoveryEpoch<4> = SnDtnDiscoveryEpoch::try_new([0x55u8; 32])?;
        let zero_beacon = SnDtnBeaconFrame {
            epoch: 1,
            time_slot: 1,
            tag: [0u8; SN_DTN_BEACON_TAG_BYTES],
        };
        assert!(!epoch.verify_beacon(&zero_beacon));

        // Epoch overflow must not record the revoked peer.
        epoch.epoch = u64::MAX;
        assert_eq!(
            epoch.rotate_on_revocation([0x11u8; 32], [0x99u8; 32]),
            Err(CryptoError::VerificationFailed)
        );
        assert_eq!(epoch.epoch(), u64::MAX);
        assert_eq!(epoch.revoked_len, 0);
        assert!(!epoch.is_peer_revoked(&[0x11u8; 32]));

        // Zeroed k_disc rejects rotation without mutating revoked peers.
        epoch.epoch = 1;
        epoch.k_disc = [0u8; 32];
        assert_eq!(
            epoch.rotate_on_revocation([0x22u8; 32], [0x99u8; 32]),
            Err(CryptoError::VerificationFailed)
        );
        assert_eq!(epoch.epoch(), 1);
        assert_eq!(epoch.revoked_len, 0);
        Ok(())
    }

    #[test]
    fn qr_assembler_prechecks_headers_when_full_and_base45_len_saturates() -> Result<(), CryptoError>
    {
        assert_eq!(sn_base45_encoded_len(usize::MAX), usize::MAX);

        let mut f1 = [0u8; 64];
        let mut f2 = [0u8; 64];
        let mut f_wrong_total = [0u8; 64];
        let n1 = sn_optical_qr_encode_frame_into(1, 2, b"ABCD", &mut f1)?;
        let n2 = sn_optical_qr_encode_frame_into(2, 2, b"EFGH", &mut f2)?;
        let nw = sn_optical_qr_encode_frame_into(1, 3, b"IJKL", &mut f_wrong_total)?;

        let mut full_asm: SnOpticalQrAssembler<8> = SnOpticalQrAssembler::new();
        assert_eq!(full_asm.ingest_frame(&f1[..n1]), Ok((1, 2, false)));
        assert_eq!(full_asm.ingest_frame(&f2[..n2]), Ok((2, 2, true)));
        assert_eq!(full_asm.buffered_bytes(), 8);
        assert_eq!(
            full_asm.ingest_frame(&f1[..n1]),
            Err(CryptoError::VerificationFailed)
        );
        assert_eq!(
            full_asm.ingest_frame(&f_wrong_total[..nw]),
            Err(CryptoError::VerificationFailed)
        );
        Ok(())
    }

    #[test]
    fn spool_forward_rejects_negative_clock() {
        let mut ring: SnDtnSpoolRing<4> = SnDtnSpoolRing::new();
        let slot = SnDtnSpoolSlot {
            bundle_id: [0x11u8; 32],
            payload_len: 16,
            hop_count: 0,
            max_hops: 2,
            expires_ns: 100,
            local_origin: true,
        };
        assert_eq!(ring.insert(slot, 5), Ok(true));
        let empty_have: SnDtnHaveSummary<4> = SnDtnHaveSummary::new();
        assert_eq!(ring.next_prioritized_for_forward(-1), None);
        assert_eq!(ring.next_missing_for_peer(&empty_have, -1), None);
        assert!(ring.next_prioritized_for_forward(10).is_some());
        assert!(ring.next_missing_for_peer(&empty_have, 10).is_some());
    }

    #[test]
    fn spool_ring_rejects_duplicate_active_bundle_after_seen_ring_wrap() {
        let mut ring: SnDtnSpoolRing<4> = SnDtnSpoolRing::new();
        let pinned_id = [0x99u8; 32];
        let pinned = SnDtnSpoolSlot {
            bundle_id: pinned_id,
            payload_len: 128,
            hop_count: 0,
            max_hops: SN_DTN_MAX_HOPS,
            expires_ns: 1_000_000,
            local_origin: true,
        };
        assert_eq!(ring.insert(pinned, 10), Ok(true));
        assert!(ring.has_seen(&pinned_id));

        // Rotate seen_ids past SN_DTN_RING_MAX_SEEN using short-lived relayed bundles.
        for i in 0..(SN_DTN_RING_MAX_SEEN + 8) {
            let now = 20 + (i as i64) * 10;
            let mut relay_id = [0u8; 32];
            relay_id[0] = ((i + 1) & 0xFF) as u8;
            relay_id[1] = (((i + 1) >> 8) & 0xFF) as u8;
            relay_id[31] = 0x55;
            let relay = SnDtnSpoolSlot {
                bundle_id: relay_id,
                payload_len: 256,
                hop_count: 1,
                max_hops: SN_DTN_MAX_HOPS,
                expires_ns: now + 5,
                local_origin: false,
            };
            assert_eq!(ring.insert(relay, now), Ok(true));
        }
        assert!(!ring.has_seen(&pinned_id));

        // Evict expired relays; pinned remains active and duplicate insert must be suppressed.
        let after_now = 20 + ((SN_DTN_RING_MAX_SEEN + 8) as i64) * 10 + 100;
        let _ = ring.evict_expired(after_now);
        assert_eq!(ring.len(), 1);
        assert_eq!(ring.insert(pinned, after_now), Ok(false));
        assert_eq!(ring.len(), 1);
    }
}
