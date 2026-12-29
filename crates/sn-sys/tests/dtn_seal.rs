#![forbid(unsafe_code)]

//! Integration tests for `#![no_std]` zero-alloc `X-Wing` DTN sealing and telemetry validation.

use sn_sys::{
    CHACHA20_NONCE_BYTES, CryptoError, DTN_TRANSPORT_DISABLED, DTN_TRANSPORT_GATT,
    DTN_TRANSPORT_L2CAP_COC, DTN_XWING_ENVELOPE_VERSION, DTN_XWING_HEADER_BYTES,
    DTN_XWING_OVERHEAD_BYTES, SnDtnSpoolTelemetry, XWING_ENCAP_SEED_BYTES, XWING_SEED_BYTES,
    dtn_xwing_open_into, dtn_xwing_seal_into, xwing_keygen_deterministic,
};

#[test]
fn dtn_xwing_envelope_roundtrips_and_rejects_tampering() {
    let seed = [0x17u8; XWING_SEED_BYTES];
    let other_seed = [0x29u8; XWING_SEED_BYTES];
    let encap_seed = [0x42u8; XWING_ENCAP_SEED_BYTES];
    let pk = xwing_keygen_deterministic(&seed);
    let envelope_id = [0xA5u8; 16];
    let nonce = [0x33u8; CHACHA20_NONCE_BYTES];
    let aad = b"srx-dtn-epoch-1";
    let plaintext = b"offline-proximity-delta-payload";

    let mut packet = [0u8; 2_048];
    let sealed_len = dtn_xwing_seal_into(
        &pk,
        &encap_seed,
        &envelope_id,
        &nonce,
        aad,
        plaintext,
        &mut packet,
    );
    assert_eq!(sealed_len, Ok(plaintext.len() + DTN_XWING_OVERHEAD_BYTES));
    let total = sealed_len.unwrap_or(0);
    assert_eq!(packet[0], DTN_XWING_ENVELOPE_VERSION);

    // Valid open recovers exact envelope ID and plaintext.
    let mut out = [0u8; 128];
    let opened = dtn_xwing_open_into(&seed, aad, &packet[..total], &mut out);
    assert_eq!(opened, Ok((envelope_id, plaintext.len())));
    assert_eq!(&out[..plaintext.len()], plaintext);

    // Wrong recipient seed fails closed.
    assert!(matches!(
        dtn_xwing_open_into(&other_seed, aad, &packet[..total], &mut out),
        Err(CryptoError::VerificationFailed)
    ));

    // Wrong AAD fails closed.
    assert!(matches!(
        dtn_xwing_open_into(&seed, b"wrong-aad", &packet[..total], &mut out),
        Err(CryptoError::VerificationFailed)
    ));

    // Empty plaintext and short output buffer fail closed.
    let mut tiny = [0u8; 8];
    assert!(
        dtn_xwing_seal_into(
            &pk,
            &encap_seed,
            &envelope_id,
            &nonce,
            aad,
            b"",
            &mut packet
        )
        .is_err()
    );
    assert!(matches!(
        dtn_xwing_seal_into(
            &pk,
            &encap_seed,
            &envelope_id,
            &nonce,
            aad,
            plaintext,
            &mut tiny
        ),
        Err(CryptoError::BufferTooSmall)
    ));
    assert!(matches!(
        dtn_xwing_open_into(&seed, aad, &packet[..total], &mut tiny),
        Err(CryptoError::BufferTooSmall)
    ));

    // Flip 1 byte in version, envelope_id, nonce, X-Wing ciphertext, body, and tag.
    for (idx, expect_ver_err) in [
        (0usize, true),
        (5, false),
        (20, false),
        (40, false),
        (DTN_XWING_HEADER_BYTES + 1, false),
        (total - 1, false),
    ] {
        let mut tampered = packet;
        tampered[idx] ^= 0x01;
        let res = dtn_xwing_open_into(&seed, aad, &tampered[..total], &mut out);
        if expect_ver_err {
            assert_eq!(res, Err(CryptoError::InvalidEnvelopeVersion));
        } else {
            assert_eq!(res, Err(CryptoError::VerificationFailed));
        }
    }
}

#[test]
fn dtn_spool_telemetry_contract_fails_closed() {
    assert_eq!(SnDtnSpoolTelemetry::disabled().validate(), Ok(()));
    assert_eq!(
        SnDtnSpoolTelemetry {
            transport_mode: DTN_TRANSPORT_GATT,
            queued_bundles: 5,
            control_bundles: 2,
            bulk_bundles: 3,
            tombstones: 1,
        }
        .validate(),
        Ok(())
    );
    assert_eq!(
        SnDtnSpoolTelemetry {
            transport_mode: DTN_TRANSPORT_L2CAP_COC,
            queued_bundles: 4,
            control_bundles: 1,
            bulk_bundles: 2,
            tombstones: 7,
        }
        .validate(),
        Ok(())
    );

    assert_eq!(
        SnDtnSpoolTelemetry {
            transport_mode: 3,
            ..SnDtnSpoolTelemetry::disabled()
        }
        .validate(),
        Err(CryptoError::InvalidDomainTag)
    );
    assert_eq!(
        SnDtnSpoolTelemetry {
            transport_mode: DTN_TRANSPORT_DISABLED,
            queued_bundles: 1,
            control_bundles: 1,
            bulk_bundles: 0,
            tombstones: 0,
        }
        .validate(),
        Err(CryptoError::VerificationFailed)
    );
    assert_eq!(
        SnDtnSpoolTelemetry {
            transport_mode: DTN_TRANSPORT_L2CAP_COC,
            queued_bundles: 2,
            control_bundles: 2,
            bulk_bundles: 1,
            tombstones: 0,
        }
        .validate(),
        Err(CryptoError::VerificationFailed)
    );
}

#[test]
fn dtn_spool_ring_preempts_control_protects_local_and_enforces_tombstones() {
    use sn_sys::{SN_DTN_CONTROL_MAX_BYTES, SN_DTN_MAX_HOPS, SnDtnSpoolRing, SnDtnSpoolSlot};

    let now = 1_000i64;
    let mut ring: SnDtnSpoolRing<2> = SnDtnSpoolRing::new();
    let bulk_id = [0x11u8; 32];
    let ctrl_id = [0x22u8; 32];
    let relay_id = [0x33u8; 32];

    let bulk = SnDtnSpoolSlot {
        bundle_id: bulk_id,
        payload_len: SN_DTN_CONTROL_MAX_BYTES + 1,
        hop_count: 0,
        max_hops: SN_DTN_MAX_HOPS,
        expires_ns: now + 100,
        local_origin: true,
    };
    let ctrl = SnDtnSpoolSlot {
        bundle_id: ctrl_id,
        payload_len: 512,
        hop_count: 0,
        max_hops: SN_DTN_MAX_HOPS,
        expires_ns: now + 500,
        local_origin: true,
    };
    assert_eq!(ring.insert(bulk, now), Ok(true));
    assert_eq!(ring.insert(ctrl, now), Ok(true));
    // Replay rejected.
    assert_eq!(ring.insert(ctrl, now), Ok(false));

    // Control preempts bulk even though bulk expires earlier.
    let next = ring.next_prioritized_for_forward(now);
    assert_eq!(next.map(|s| s.bundle_id), Some(ctrl_id));
    assert_eq!(next.map(|s| s.hop_count), Some(1));
    assert_eq!(next.map(|s| s.local_origin), Some(false));

    // Relayed bundle cannot evict local-origin slots when ring is full.
    let relay = SnDtnSpoolSlot {
        bundle_id: relay_id,
        payload_len: 256,
        hop_count: 1,
        max_hops: SN_DTN_MAX_HOPS,
        expires_ns: now + 1_000,
        local_origin: false,
    };
    assert_eq!(ring.insert(relay, now), Ok(false));
    assert_eq!(ring.len(), 2);

    // Tombstone purges ctrl and suppresses re-insert.
    assert!(!ring.mark_tombstoned([0u8; 32]));
    assert!(ring.mark_tombstoned(ctrl_id));
    assert_eq!(ring.len(), 1);
    assert!(ring.is_tombstoned(&ctrl_id));
    assert_eq!(ring.insert(ctrl, now), Ok(false));

    // Telemetry disabled is zeroed; active reports exact counts and validates cleanly.
    assert_eq!(
        ring.telemetry(DTN_TRANSPORT_DISABLED),
        SnDtnSpoolTelemetry::disabled()
    );
    let active_tel = ring.telemetry(DTN_TRANSPORT_L2CAP_COC);
    assert_eq!(active_tel.queued_bundles, 1);
    assert_eq!(active_tel.control_bundles, 0);
    assert_eq!(active_tel.bulk_bundles, 1);
    assert_eq!(active_tel.tombstones, 1);
    assert_eq!(active_tel.validate(), Ok(()));

    // Relayed bundle now fits into freed slot; expiry clears both.
    assert_eq!(ring.insert(relay, now), Ok(true));
    assert_eq!(ring.evict_expired(now + 200), 1);
    assert_eq!(ring.len(), 1);
    assert_eq!(ring.evict_expired(now + 1_000), 1);
    assert!(ring.is_empty());
}

#[test]
fn dtn_anti_entropy_three_node_relay_preempts_control_and_respects_tombstones_and_hops() {
    use sn_sys::{SN_DTN_CONTROL_MAX_BYTES, SnDtnSpoolRing, SnDtnSpoolSlot};

    let now = 5_000i64;
    let mut node_a: SnDtnSpoolRing<4> = SnDtnSpoolRing::new();
    let mut carrier_b: SnDtnSpoolRing<4> = SnDtnSpoolRing::new();
    let mut node_c: SnDtnSpoolRing<4> = SnDtnSpoolRing::new();

    let bulk_id = [0xA1u8; 32];
    let ctrl_id = [0xB2u8; 32];
    let dead_id = [0xC3u8; 32];

    let bulk = SnDtnSpoolSlot {
        bundle_id: bulk_id,
        payload_len: SN_DTN_CONTROL_MAX_BYTES + 100,
        hop_count: 0,
        max_hops: 2,
        expires_ns: now + 500,
        local_origin: true,
    };
    let ctrl = SnDtnSpoolSlot {
        bundle_id: ctrl_id,
        payload_len: 128,
        hop_count: 0,
        max_hops: 2,
        expires_ns: now + 900,
        local_origin: true,
    };
    let expired_hops = SnDtnSpoolSlot {
        bundle_id: dead_id,
        payload_len: 64,
        hop_count: 2,
        max_hops: 2,
        expires_ns: now + 900,
        local_origin: true,
    };

    assert_eq!(node_a.insert(bulk, now), Ok(true));
    assert_eq!(node_a.insert(ctrl, now), Ok(true));
    assert_eq!(node_a.insert(expired_hops, now), Ok(true));

    // Encounter 1: A -> B transfers Control first and skips hop-exhausted dead_id.
    let have_b0 = carrier_b.have_summary::<8>();
    let first = node_a.next_missing_for_peer(&have_b0, now);
    assert_eq!(first.map(|s| s.bundle_id), Some(ctrl_id));
    if let Some(slot) = first {
        assert_eq!(slot.hop_count, 1);
        assert_eq!(carrier_b.insert(slot, now), Ok(true));
    }

    // Encounter 2: A -> B skips ctrl_id (already held) and sends bulk_id.
    let have_b1 = carrier_b.have_summary::<8>();
    let second = node_a.next_missing_for_peer(&have_b1, now);
    assert_eq!(second.map(|s| s.bundle_id), Some(bulk_id));
    if let Some(slot) = second {
        assert_eq!(carrier_b.insert(slot, now), Ok(true));
    }
    let have_b2 = carrier_b.have_summary::<8>();
    assert_eq!(node_a.next_missing_for_peer(&have_b2, now), None);

    // Tombstoning ctrl_id on node_c suppresses it from carrier_b -> node_c sync.
    assert!(node_c.mark_tombstoned(ctrl_id));
    let have_c = node_c.have_summary::<8>();
    let to_c = carrier_b.next_missing_for_peer(&have_c, now);
    assert_eq!(to_c.map(|s| s.bundle_id), Some(bulk_id));
    if let Some(slot) = to_c {
        assert_eq!(slot.hop_count, 2);
        assert_eq!(node_c.insert(slot, now), Ok(true));
    }
    let have_c2 = node_c.have_summary::<8>();
    assert_eq!(carrier_b.next_missing_for_peer(&have_c2, now), None);
}

#[test]
fn sn_dtn_telemetry_and_have_summary_wire_codec_roundtrip_and_fail_closed() {
    use sn_sys::{
        SN_DTN_HAVE_HEADER_BYTES, SN_DTN_HAVE_PREFIX_BYTES, SN_DTN_HAVE_WIRE_VERSION,
        SN_DTN_TELEMETRY_WIRE_BYTES, SnDtnHaveSummary,
    };

    // Telemetry wire round-trip: disabled and active L2CAP CoC.
    let mut tel_buf = [0u8; SN_DTN_TELEMETRY_WIRE_BYTES];
    let disabled = SnDtnSpoolTelemetry::disabled();
    assert_eq!(
        disabled.encode_into(&mut tel_buf),
        Ok(SN_DTN_TELEMETRY_WIRE_BYTES)
    );
    assert_eq!(SnDtnSpoolTelemetry::decode_from(&tel_buf), Ok(disabled));

    let active = SnDtnSpoolTelemetry {
        transport_mode: DTN_TRANSPORT_L2CAP_COC,
        queued_bundles: 7,
        control_bundles: 2,
        bulk_bundles: 4,
        tombstones: 3,
    };
    assert_eq!(
        active.encode_into(&mut tel_buf),
        Ok(SN_DTN_TELEMETRY_WIRE_BYTES)
    );
    assert_eq!(SnDtnSpoolTelemetry::decode_from(&tel_buf), Ok(active));

    // Telemetry fail-closed checks.
    let mut short_buf = [0u8; SN_DTN_TELEMETRY_WIRE_BYTES - 1];
    assert_eq!(
        active.encode_into(&mut short_buf),
        Err(CryptoError::BufferTooSmall)
    );
    assert_eq!(
        SnDtnSpoolTelemetry::decode_from(&tel_buf[..SN_DTN_TELEMETRY_WIRE_BYTES - 1]),
        Err(CryptoError::VerificationFailed)
    );
    let mut trailing = [0u8; SN_DTN_TELEMETRY_WIRE_BYTES + 1];
    trailing[..SN_DTN_TELEMETRY_WIRE_BYTES].copy_from_slice(&tel_buf);
    assert_eq!(
        SnDtnSpoolTelemetry::decode_from(&trailing),
        Err(CryptoError::VerificationFailed)
    );
    let mut bad_mode = tel_buf;
    bad_mode[0] = 9;
    assert_eq!(
        SnDtnSpoolTelemetry::decode_from(&bad_mode),
        Err(CryptoError::InvalidDomainTag)
    );
    let mut bad_disabled = [0u8; SN_DTN_TELEMETRY_WIRE_BYTES];
    bad_disabled[0] = DTN_TRANSPORT_DISABLED;
    bad_disabled[1..5].copy_from_slice(&1u32.to_le_bytes());
    assert_eq!(
        SnDtnSpoolTelemetry::decode_from(&bad_disabled),
        Err(CryptoError::VerificationFailed)
    );
    let mut bad_queued = tel_buf;
    bad_queued[1..5].copy_from_slice(&3u32.to_le_bytes());
    assert_eq!(
        SnDtnSpoolTelemetry::decode_from(&bad_queued),
        Err(CryptoError::VerificationFailed)
    );

    // Have summary wire round-trip: empty (3 bytes) and 3 prefixes (27 bytes).
    let empty: SnDtnHaveSummary<4> = SnDtnHaveSummary::new();
    let mut have_buf = [0u8; SN_DTN_HAVE_HEADER_BYTES + 4 * SN_DTN_HAVE_PREFIX_BYTES];
    assert_eq!(empty.encoded_len(), SN_DTN_HAVE_HEADER_BYTES);
    assert_eq!(empty.encode_into(&mut have_buf), Ok(3));
    assert_eq!(
        SnDtnHaveSummary::<4>::decode_from(&have_buf[..3]),
        Ok(empty)
    );

    let mut summary: SnDtnHaveSummary<4> = SnDtnHaveSummary::new();
    let p1 = [0x01u8; SN_DTN_HAVE_PREFIX_BYTES];
    let p2 = [0x02u8; SN_DTN_HAVE_PREFIX_BYTES];
    let p3 = [0x03u8; SN_DTN_HAVE_PREFIX_BYTES];
    assert!(summary.push_prefix(p1));
    assert!(summary.push_prefix(p2));
    assert!(summary.push_prefix(p3));
    assert_eq!(summary.encoded_len(), 27);
    assert_eq!(summary.encode_into(&mut have_buf), Ok(27));
    assert_eq!(have_buf[0], SN_DTN_HAVE_WIRE_VERSION);
    assert_eq!(
        SnDtnHaveSummary::<4>::decode_from(&have_buf[..27]),
        Ok(summary)
    );

    // Have summary fail-closed checks.
    assert_eq!(
        summary.encode_into(&mut have_buf[..26]),
        Err(CryptoError::BufferTooSmall)
    );
    let mut bad_ver = have_buf;
    bad_ver[0] = SN_DTN_HAVE_WIRE_VERSION + 1;
    assert_eq!(
        SnDtnHaveSummary::<4>::decode_from(&bad_ver[..27]),
        Err(CryptoError::InvalidDomainTag)
    );
    assert_eq!(
        SnDtnHaveSummary::<4>::decode_from(&have_buf[..2]),
        Err(CryptoError::InvalidDomainTag)
    );
    let mut over_cap = have_buf;
    over_cap[1..3].copy_from_slice(&5u16.to_le_bytes());
    assert_eq!(
        SnDtnHaveSummary::<4>::decode_from(&over_cap[..27]),
        Err(CryptoError::BufferTooSmall)
    );
    assert_eq!(
        SnDtnHaveSummary::<4>::decode_from(&have_buf[..28]),
        Err(CryptoError::VerificationFailed)
    );
    let mut dup = have_buf;
    dup[SN_DTN_HAVE_HEADER_BYTES + SN_DTN_HAVE_PREFIX_BYTES
        ..SN_DTN_HAVE_HEADER_BYTES + 2 * SN_DTN_HAVE_PREFIX_BYTES]
        .copy_from_slice(&p1);
    assert_eq!(
        SnDtnHaveSummary::<4>::decode_from(&dup[..27]),
        Err(CryptoError::VerificationFailed)
    );
}

#[test]
fn sn_dtn_signed_tombstone_wire_codec_and_spool_purge_fail_closed() {
    use sn_sys::{
        SN_DTN_MAX_HOPS, SN_DTN_TOMBSTONE_DOMAIN, SN_DTN_TOMBSTONE_WIRE_BYTES,
        SN_DTN_TOMBSTONE_WIRE_VERSION, SnDtnDeliveryTombstone, SnDtnSpoolRing, SnDtnSpoolSlot,
        ed25519_public_key,
    };

    assert_eq!(SN_DTN_TOMBSTONE_DOMAIN, b"SRX-DTN-TOMBSTONE-V1\0");
    assert_eq!(SN_DTN_TOMBSTONE_WIRE_BYTES, 137);

    let seed = [0x42u8; 32];
    let other_seed = [0x99u8; 32];
    let vk = ed25519_public_key(&seed);
    let other_vk = ed25519_public_key(&other_seed);
    let bundle_id = [0xABu8; 32];
    let delivered_ns = 1_700_000_000_000i64;

    assert_eq!(
        SnDtnDeliveryTombstone::sign([0u8; 32], delivered_ns, &seed),
        Err(CryptoError::VerificationFailed)
    );
    assert_eq!(
        SnDtnDeliveryTombstone::sign(bundle_id, 0, &seed),
        Err(CryptoError::VerificationFailed)
    );

    let tomb = SnDtnDeliveryTombstone::sign(bundle_id, delivered_ns, &seed)
        .unwrap_or_else(|e| panic!("sign tombstone failed: {e:?}"));
    assert_eq!(tomb.verify(&vk), Ok(()));
    assert_eq!(tomb.verify(&other_vk), Err(CryptoError::VerificationFailed));

    // Round-trip 137-byte wire format.
    let mut wire = [0u8; SN_DTN_TOMBSTONE_WIRE_BYTES];
    assert_eq!(tomb.encode_into(&mut wire), Ok(SN_DTN_TOMBSTONE_WIRE_BYTES));
    assert_eq!(wire[0], SN_DTN_TOMBSTONE_WIRE_VERSION);
    let decoded = SnDtnDeliveryTombstone::decode_from(&wire)
        .unwrap_or_else(|e| panic!("decode tombstone failed: {e:?}"));
    assert_eq!(decoded, tomb);
    assert_eq!(decoded.verify(&vk), Ok(()));

    // Tampered fields and bad framing fail closed.
    let mut short_out = [0u8; SN_DTN_TOMBSTONE_WIRE_BYTES - 1];
    assert_eq!(
        tomb.encode_into(&mut short_out),
        Err(CryptoError::BufferTooSmall)
    );
    assert_eq!(
        SnDtnDeliveryTombstone::decode_from(&wire[..SN_DTN_TOMBSTONE_WIRE_BYTES - 1]),
        Err(CryptoError::VerificationFailed)
    );
    let mut trailing = [0u8; SN_DTN_TOMBSTONE_WIRE_BYTES + 1];
    trailing[..SN_DTN_TOMBSTONE_WIRE_BYTES].copy_from_slice(&wire);
    assert_eq!(
        SnDtnDeliveryTombstone::decode_from(&trailing),
        Err(CryptoError::VerificationFailed)
    );
    let mut bad_ver = wire;
    bad_ver[0] = SN_DTN_TOMBSTONE_WIRE_VERSION + 1;
    assert_eq!(
        SnDtnDeliveryTombstone::decode_from(&bad_ver),
        Err(CryptoError::InvalidDomainTag)
    );
    let mut bad_ns = tomb;
    bad_ns.delivered_ns += 1;
    assert_eq!(bad_ns.verify(&vk), Err(CryptoError::VerificationFailed));
    let mut bad_sig = tomb;
    bad_sig.signature[0] ^= 0x01;
    assert_eq!(bad_sig.verify(&vk), Err(CryptoError::VerificationFailed));

    // Spool purge rejects wrong key and accepts valid signed tombstone, blocking replay.
    let now = 1_000i64;
    let mut ring: SnDtnSpoolRing<2> = SnDtnSpoolRing::new();
    let slot = SnDtnSpoolSlot {
        bundle_id,
        payload_len: 128,
        hop_count: 0,
        max_hops: SN_DTN_MAX_HOPS,
        expires_ns: now + 5_000,
        local_origin: true,
    };
    assert_eq!(ring.insert(slot, now), Ok(true));
    assert_eq!(
        ring.apply_signed_tombstone(&decoded, &other_vk),
        Err(CryptoError::VerificationFailed)
    );
    assert_eq!(ring.len(), 1);
    assert_eq!(ring.apply_signed_tombstone(&decoded, &vk), Ok(true));
    assert!(ring.is_empty());
    assert!(ring.is_tombstoned(&bundle_id));
    assert_eq!(ring.insert(slot, now), Ok(false));
}

#[test]
fn sn_dtn_kdisc_discovery_epoch_beacon_codec_and_revocation_rotation() {
    use sn_sys::{
        SN_DTN_BEACON_WIRE_BYTES, SN_DTN_BEACON_WIRE_VERSION, SnDtnBeaconFrame, SnDtnDiscoveryEpoch,
    };

    assert_eq!(SN_DTN_BEACON_WIRE_BYTES, 33);
    assert!(matches!(
        SnDtnDiscoveryEpoch::<4>::try_new([0u8; 32]),
        Err(CryptoError::VerificationFailed)
    ));

    let mut state: SnDtnDiscoveryEpoch<4> = SnDtnDiscoveryEpoch::try_new([0x55u8; 32])
        .unwrap_or_else(|e| panic!("init kdisc failed: {e:?}"));
    assert_eq!(state.epoch(), 1);

    let beacon_e1 = state.emit_beacon(42);
    assert!(state.verify_beacon(&beacon_e1));

    let mut buf = [0u8; SN_DTN_BEACON_WIRE_BYTES];
    assert_eq!(
        beacon_e1.encode_into(&mut buf),
        Ok(SN_DTN_BEACON_WIRE_BYTES)
    );
    assert_eq!(buf[0], SN_DTN_BEACON_WIRE_VERSION);
    let decoded = SnDtnBeaconFrame::decode_from(&buf)
        .unwrap_or_else(|e| panic!("decode beacon failed: {e:?}"));
    assert_eq!(decoded, beacon_e1);
    assert!(state.verify_beacon(&decoded));

    // Tampered tag, wrong slot, bad version, wrong length, and short output fail closed.
    let mut bad_tag = beacon_e1;
    bad_tag.tag[0] ^= 0x80;
    assert!(!state.verify_beacon(&bad_tag));
    let mut bad_slot = beacon_e1;
    bad_slot.time_slot = 43;
    assert!(!state.verify_beacon(&bad_slot));
    assert_eq!(
        beacon_e1.encode_into(&mut buf[..SN_DTN_BEACON_WIRE_BYTES - 1]),
        Err(CryptoError::BufferTooSmall)
    );
    assert_eq!(
        SnDtnBeaconFrame::decode_from(&buf[..SN_DTN_BEACON_WIRE_BYTES - 1]),
        Err(CryptoError::VerificationFailed)
    );
    let mut trailing = [0u8; SN_DTN_BEACON_WIRE_BYTES + 1];
    trailing[..SN_DTN_BEACON_WIRE_BYTES].copy_from_slice(&buf);
    assert_eq!(
        SnDtnBeaconFrame::decode_from(&trailing),
        Err(CryptoError::VerificationFailed)
    );
    let mut bad_ver = buf;
    bad_ver[0] = SN_DTN_BEACON_WIRE_VERSION + 1;
    assert_eq!(
        SnDtnBeaconFrame::decode_from(&bad_ver),
        Err(CryptoError::InvalidDomainTag)
    );

    // Revocation rotation rejects zero inputs, advances epoch, and invalidates epoch 1 beacons.
    let revoked_peer = [0xAAu8; 32];
    let entropy = [0x77u8; 32];
    assert_eq!(
        state.rotate_on_revocation([0u8; 32], entropy),
        Err(CryptoError::VerificationFailed)
    );
    assert_eq!(
        state.rotate_on_revocation(revoked_peer, [0u8; 32]),
        Err(CryptoError::VerificationFailed)
    );
    assert_eq!(state.rotate_on_revocation(revoked_peer, entropy), Ok(2));
    assert_eq!(state.epoch(), 2);
    assert!(state.is_peer_revoked(&revoked_peer));
    assert!(!state.verify_beacon(&beacon_e1));
    let beacon_e2 = state.emit_beacon(42);
    assert_eq!(beacon_e2.epoch, 2);
    assert!(state.verify_beacon(&beacon_e2));
}

#[test]
fn sn_base45_rfc9285_vectors_dtn_frames_and_fail_closed() {
    use sn_sys::{
        SN_BASE45_ALPHABET, SN_DTN_BEACON_WIRE_BYTES, SN_DTN_TOMBSTONE_WIRE_BYTES,
        SnDtnDeliveryTombstone, SnDtnDiscoveryEpoch, sn_base45_decode_into, sn_base45_encode_into,
        sn_base45_encoded_len,
    };

    assert_eq!(SN_BASE45_ALPHABET.len(), 45);
    assert_eq!(sn_base45_encoded_len(0), 0);

    let mut enc = [0u8; 256];
    let mut dec = [0u8; 256];

    // Empty input round-trip.
    assert_eq!(sn_base45_encode_into(b"", &mut enc[..0]), Ok(0));
    assert_eq!(sn_base45_decode_into(b"", &mut dec[..0]), Ok(0));

    // Canonical RFC 9285 vectors.
    let vectors: &[(&[u8], &[u8])] = &[
        (b"AB", b"BB8"),
        (b"Hello!!", b"%69 VD92EX0"),
        (b"base-45", b"UJCLQE7W581"),
        (b"ietf!", b"QED8WEX0"),
    ];
    for &(plain, expected) in vectors {
        let needed = sn_base45_encoded_len(plain.len());
        assert_eq!(needed, expected.len());
        assert_eq!(sn_base45_encode_into(plain, &mut enc), Ok(expected.len()));
        assert_eq!(&enc[..expected.len()], expected);
        assert_eq!(sn_base45_decode_into(expected, &mut dec), Ok(plain.len()));
        assert_eq!(&dec[..plain.len()], plain);
    }

    // Round-trip a 33-byte SnDtnBeaconFrame on the stack.
    let disc: SnDtnDiscoveryEpoch<2> = SnDtnDiscoveryEpoch::try_new([0x42u8; 32])
        .unwrap_or_else(|e| panic!("init kdisc failed: {e:?}"));
    let beacon = disc.emit_beacon(99);
    let mut beacon_wire = [0u8; SN_DTN_BEACON_WIRE_BYTES];
    assert_eq!(
        beacon.encode_into(&mut beacon_wire),
        Ok(SN_DTN_BEACON_WIRE_BYTES)
    );
    let beacon_b45_len = sn_base45_encoded_len(SN_DTN_BEACON_WIRE_BYTES);
    assert_eq!(
        sn_base45_encode_into(&beacon_wire, &mut enc),
        Ok(beacon_b45_len)
    );
    assert_eq!(
        sn_base45_decode_into(&enc[..beacon_b45_len], &mut dec),
        Ok(SN_DTN_BEACON_WIRE_BYTES)
    );
    assert_eq!(&dec[..SN_DTN_BEACON_WIRE_BYTES], &beacon_wire);

    // Round-trip a 137-byte SnDtnDeliveryTombstone on the stack.
    let tomb = SnDtnDeliveryTombstone::sign([0x33u8; 32], 1_700_000_000, &[0x19u8; 32])
        .unwrap_or_else(|e| panic!("sign tombstone failed: {e:?}"));
    let mut tomb_wire = [0u8; SN_DTN_TOMBSTONE_WIRE_BYTES];
    assert_eq!(
        tomb.encode_into(&mut tomb_wire),
        Ok(SN_DTN_TOMBSTONE_WIRE_BYTES)
    );
    let tomb_b45_len = sn_base45_encoded_len(SN_DTN_TOMBSTONE_WIRE_BYTES);
    assert_eq!(
        sn_base45_encode_into(&tomb_wire, &mut enc),
        Ok(tomb_b45_len)
    );
    assert_eq!(
        sn_base45_decode_into(&enc[..tomb_b45_len], &mut dec),
        Ok(SN_DTN_TOMBSTONE_WIRE_BYTES)
    );
    assert_eq!(&dec[..SN_DTN_TOMBSTONE_WIRE_BYTES], &tomb_wire);

    // Fail-closed error cases.
    assert_eq!(
        sn_base45_decode_into(b"A", &mut dec),
        Err(CryptoError::VerificationFailed)
    );
    assert_eq!(
        sn_base45_decode_into(b"ZZZ", &mut dec),
        Err(CryptoError::VerificationFailed)
    );
    assert_eq!(
        sn_base45_decode_into(b"::", &mut dec),
        Err(CryptoError::VerificationFailed)
    );
    assert_eq!(
        sn_base45_decode_into(b"a0", &mut dec),
        Err(CryptoError::InvalidDomainTag)
    );
    assert_eq!(
        sn_base45_encode_into(b"AB", &mut enc[..2]),
        Err(CryptoError::BufferTooSmall)
    );
    assert_eq!(
        sn_base45_decode_into(b"BB8", &mut dec[..1]),
        Err(CryptoError::BufferTooSmall)
    );
}

#[test]
fn sn_optical_qr_frame_encode_decode_roundtrip_and_fail_closed() {
    use sn_sys::{
        SN_DTN_BEACON_WIRE_BYTES, SN_DTN_TOMBSTONE_WIRE_BYTES, SN_FRONTIER_QR_MAX_BASE45_CHARS,
        SN_FRONTIER_QR_MAX_FRAME_BYTES, SN_FRONTIER_QR_MAX_PAYLOAD_BASE45_CHARS,
        SN_FRONTIER_QR_PREFIX, SnDtnDeliveryTombstone, SnDtnDiscoveryEpoch,
        sn_optical_qr_decode_frame_into, sn_optical_qr_encode_frame_into,
    };

    let mut frame = [0u8; 512];
    let mut out = [0u8; 256];

    let n = sn_optical_qr_encode_frame_into(1, 2, b"AB", &mut frame)
        .unwrap_or_else(|e| panic!("encode frame failed: {e:?}"));
    assert_eq!(&frame[..n], b"SRX-FRONTIER-V1:1/2:BB8");
    assert_eq!(
        sn_optical_qr_decode_frame_into(&frame[..n], &mut out),
        Ok((1, 2, 2))
    );
    assert_eq!(&out[..2], b"AB");

    // Round-trip 33-byte SnDtnBeaconFrame.
    let disc: SnDtnDiscoveryEpoch<2> = SnDtnDiscoveryEpoch::try_new([0x44u8; 32])
        .unwrap_or_else(|e| panic!("init kdisc failed: {e:?}"));
    let beacon = disc.emit_beacon(101);
    let mut beacon_wire = [0u8; SN_DTN_BEACON_WIRE_BYTES];
    assert_eq!(
        beacon.encode_into(&mut beacon_wire),
        Ok(SN_DTN_BEACON_WIRE_BYTES)
    );
    let bn = sn_optical_qr_encode_frame_into(2, 3, &beacon_wire, &mut frame)
        .unwrap_or_else(|e| panic!("encode beacon frame failed: {e:?}"));
    assert_eq!(
        sn_optical_qr_decode_frame_into(&frame[..bn], &mut out),
        Ok((2, 3, SN_DTN_BEACON_WIRE_BYTES))
    );
    assert_eq!(&out[..SN_DTN_BEACON_WIRE_BYTES], &beacon_wire);

    // Round-trip 137-byte SnDtnDeliveryTombstone.
    let tomb = SnDtnDeliveryTombstone::sign([0x77u8; 32], 1_700_000_001, &[0x29u8; 32])
        .unwrap_or_else(|e| panic!("sign tombstone failed: {e:?}"));
    let mut tomb_wire = [0u8; SN_DTN_TOMBSTONE_WIRE_BYTES];
    assert_eq!(
        tomb.encode_into(&mut tomb_wire),
        Ok(SN_DTN_TOMBSTONE_WIRE_BYTES)
    );
    let tn = sn_optical_qr_encode_frame_into(1, 1, &tomb_wire, &mut frame)
        .unwrap_or_else(|e| panic!("encode tombstone frame failed: {e:?}"));
    assert_eq!(
        sn_optical_qr_decode_frame_into(&frame[..tn], &mut out),
        Ok((1, 1, SN_DTN_TOMBSTONE_WIRE_BYTES))
    );
    assert_eq!(&out[..SN_DTN_TOMBSTONE_WIRE_BYTES], &tomb_wire);

    // Fail-closed encode errors.
    assert_eq!(
        sn_optical_qr_encode_frame_into(0, 1, b"AB", &mut frame),
        Err(CryptoError::VerificationFailed)
    );
    assert_eq!(
        sn_optical_qr_encode_frame_into(3, 2, b"AB", &mut frame),
        Err(CryptoError::VerificationFailed)
    );
    assert_eq!(
        sn_optical_qr_encode_frame_into(1, 9, b"AB", &mut frame),
        Err(CryptoError::VerificationFailed)
    );
    assert_eq!(
        sn_optical_qr_encode_frame_into(1, 1, b"", &mut frame),
        Err(CryptoError::VerificationFailed)
    );
    assert_eq!(
        sn_optical_qr_encode_frame_into(1, 1, b"AB", &mut frame[..10]),
        Err(CryptoError::BufferTooSmall)
    );

    // Fail-closed decode errors.
    assert_eq!(
        sn_optical_qr_decode_frame_into(b"WRONG-PREFIX-V1:1/1:BB8", &mut out),
        Err(CryptoError::InvalidDomainTag)
    );
    assert_eq!(
        sn_optical_qr_decode_frame_into(b"SRX-FRONTIER-V1:01/2:BB8", &mut out),
        Err(CryptoError::VerificationFailed)
    );
    assert_eq!(
        sn_optical_qr_decode_frame_into(b"SRX-FRONTIER-V1:+1/2:BB8", &mut out),
        Err(CryptoError::VerificationFailed)
    );
    assert_eq!(
        sn_optical_qr_decode_frame_into(b"SRX-FRONTIER-V1:1/1:ZZZ", &mut out),
        Err(CryptoError::VerificationFailed)
    );
    assert_eq!(
        sn_optical_qr_decode_frame_into(b"SRX-FRONTIER-V1:1/1:", &mut out),
        Err(CryptoError::VerificationFailed)
    );
    assert_eq!(
        sn_optical_qr_decode_frame_into(b"SRX-FRONTIER-V1:1/2:BB8", &mut out[..1]),
        Err(CryptoError::BufferTooSmall)
    );
    let mut oversize = [b'0'; SN_FRONTIER_QR_MAX_FRAME_BYTES + 1];
    oversize[..SN_FRONTIER_QR_PREFIX.len()].copy_from_slice(SN_FRONTIER_QR_PREFIX);
    oversize[SN_FRONTIER_QR_PREFIX.len()..SN_FRONTIER_QR_PREFIX.len() + 4].copy_from_slice(b"1/1:");
    assert_eq!(oversize.len(), SN_FRONTIER_QR_MAX_BASE45_CHARS + 1);
    assert_eq!(
        oversize.len() - 20,
        SN_FRONTIER_QR_MAX_PAYLOAD_BASE45_CHARS + 1
    );
    assert_eq!(
        sn_optical_qr_decode_frame_into(&oversize, &mut out),
        Err(CryptoError::VerificationFailed)
    );
}

#[test]
fn sn_optical_qr_assembler_out_of_order_zero_alloc_and_fail_closed() {
    use sn_sys::{
        SN_DTN_TOMBSTONE_WIRE_BYTES, SnDtnDeliveryTombstone, SnOpticalQrAssembler,
        ed25519_public_key, sn_optical_qr_encode_frame_into,
    };

    let seed = [0x29u8; 32];
    let vk = ed25519_public_key(&seed);
    let tomb = SnDtnDeliveryTombstone::sign([0x77u8; 32], 1_700_000_001, &seed)
        .unwrap_or_else(|e| panic!("sign tombstone failed: {e:?}"));
    let mut tomb_wire = [0u8; SN_DTN_TOMBSTONE_WIRE_BYTES];
    assert_eq!(
        tomb.encode_into(&mut tomb_wire),
        Ok(SN_DTN_TOMBSTONE_WIRE_BYTES)
    );

    let mut f1 = [0u8; 160];
    let mut f2 = [0u8; 160];
    let mut f3 = [0u8; 160];
    let mut f_bad_total = [0u8; 160];
    let n1 = sn_optical_qr_encode_frame_into(1, 3, &tomb_wire[..46], &mut f1)
        .unwrap_or_else(|e| panic!("encode f1 failed: {e:?}"));
    let n2 = sn_optical_qr_encode_frame_into(2, 3, &tomb_wire[46..92], &mut f2)
        .unwrap_or_else(|e| panic!("encode f2 failed: {e:?}"));
    let n3 = sn_optical_qr_encode_frame_into(3, 3, &tomb_wire[92..], &mut f3)
        .unwrap_or_else(|e| panic!("encode f3 failed: {e:?}"));
    let nb = sn_optical_qr_encode_frame_into(1, 4, &tomb_wire[..46], &mut f_bad_total)
        .unwrap_or_else(|e| panic!("encode bad total failed: {e:?}"));

    let mut asm: SnOpticalQrAssembler<256> = SnOpticalQrAssembler::new();
    let mut out = [0u8; 256];
    assert_eq!(
        asm.reassemble_into(&mut out),
        Err(CryptoError::VerificationFailed)
    );

    // Ingest out of order: 3/3, then reject dup & wrong total, then 1/3, then 2/3.
    assert_eq!(asm.ingest_frame(&f3[..n3]), Ok((1, 3, false)));
    assert_eq!(asm.expected_total(), 3);
    assert_eq!(asm.buffered_bytes(), 45);
    assert_eq!(
        asm.ingest_frame(&f3[..n3]),
        Err(CryptoError::VerificationFailed)
    );
    assert_eq!(
        asm.ingest_frame(&f_bad_total[..nb]),
        Err(CryptoError::VerificationFailed)
    );
    assert_eq!(asm.received_count(), 1);
    assert_eq!(asm.buffered_bytes(), 45);
    assert_eq!(asm.ingest_frame(&f1[..n1]), Ok((2, 3, false)));
    assert_eq!(
        asm.reassemble_into(&mut out),
        Err(CryptoError::VerificationFailed)
    );
    assert_eq!(asm.ingest_frame(&f2[..n2]), Ok((3, 3, true)));
    assert_eq!(asm.buffered_bytes(), SN_DTN_TOMBSTONE_WIRE_BYTES);

    // Undersized output buffer fails closed.
    assert_eq!(
        asm.reassemble_into(&mut out[..SN_DTN_TOMBSTONE_WIRE_BYTES - 1]),
        Err(CryptoError::BufferTooSmall)
    );
    // Reassembled bytes match original wire payload and verify cryptographically.
    assert_eq!(
        asm.reassemble_into(&mut out),
        Ok(SN_DTN_TOMBSTONE_WIRE_BYTES)
    );
    assert_eq!(&out[..SN_DTN_TOMBSTONE_WIRE_BYTES], &tomb_wire);
    let decoded = SnDtnDeliveryTombstone::decode_from(&out[..SN_DTN_TOMBSTONE_WIRE_BYTES])
        .unwrap_or_else(|e| panic!("decode tombstone failed: {e:?}"));
    assert_eq!(decoded.verify(&vk), Ok(()));

    // Reset allows immediate reuse.
    asm.reset();
    assert_eq!(asm.expected_total(), 0);
    assert_eq!(asm.received_count(), 0);
    assert_eq!(asm.buffered_bytes(), 0);
    assert!(!asm.is_complete());
    assert_eq!(asm.ingest_frame(&f1[..n1]), Ok((1, 3, false)));

    // Undersized internal arena fails closed with BufferTooSmall.
    let mut tiny: SnOpticalQrAssembler<8> = SnOpticalQrAssembler::new();
    assert_eq!(
        tiny.ingest_frame(&f1[..n1]),
        Err(CryptoError::BufferTooSmall)
    );
    assert_eq!(tiny.received_count(), 0);
    assert_eq!(tiny.buffered_bytes(), 0);
}

#[test]
fn sn_dtn_envelope_padding_buckets_and_fail_closed() {
    use sn_sys::{
        SN_DTN_PAD_BUCKETS, SN_DTN_PAD_LEN_PREFIX_BYTES, SN_DTN_TOMBSTONE_WIRE_BYTES,
        SnDtnDeliveryTombstone, sn_dtn_pad_into, sn_dtn_select_pad_bucket, sn_dtn_unpad,
    };

    assert_eq!(SN_DTN_PAD_LEN_PREFIX_BYTES, 4);
    assert_eq!(SN_DTN_PAD_BUCKETS[0], 512);
    assert_eq!(sn_dtn_select_pad_bucket(0), None);
    assert_eq!(sn_dtn_select_pad_bucket(1), Some(512));
    assert_eq!(sn_dtn_select_pad_bucket(508), Some(512));
    assert_eq!(sn_dtn_select_pad_bucket(509), Some(1_024));
    assert_eq!(sn_dtn_select_pad_bucket(4_092), Some(4_096));
    assert_eq!(sn_dtn_select_pad_bucket(4_093), Some(16_384));
    assert_eq!(sn_dtn_select_pad_bucket(262_140), Some(262_144));
    assert_eq!(sn_dtn_select_pad_bucket(262_141), None);

    // Round-trip 137-byte tombstone into 512-byte bucket.
    let tomb = SnDtnDeliveryTombstone::sign([0x55u8; 32], 1_700_000_005, &[0x31u8; 32])
        .unwrap_or_else(|e| panic!("sign tombstone failed: {e:?}"));
    let mut tomb_wire = [0u8; SN_DTN_TOMBSTONE_WIRE_BYTES];
    assert_eq!(
        tomb.encode_into(&mut tomb_wire),
        Ok(SN_DTN_TOMBSTONE_WIRE_BYTES)
    );
    let mut buf = [0xAAu8; 1_024];
    assert_eq!(sn_dtn_pad_into(&tomb_wire, &mut buf), Ok(512));
    assert_eq!(sn_dtn_unpad(&buf[..512]), Ok(&tomb_wire[..]));

    // Round-trip 510-byte payload into 1024-byte bucket.
    let med = [0x42u8; 510];
    assert_eq!(sn_dtn_pad_into(&med, &mut buf), Ok(1_024));
    assert_eq!(sn_dtn_unpad(&buf[..1_024]), Ok(&med[..]));

    // Fail-closed checks: empty input, short out, non-canonical bucket, non-minimal bucket,
    // zero inner len, oversized inner len, and non-zero padding tail byte.
    assert_eq!(
        sn_dtn_pad_into(b"", &mut buf),
        Err(CryptoError::VerificationFailed)
    );
    assert_eq!(
        sn_dtn_pad_into(&tomb_wire, &mut buf[..511]),
        Err(CryptoError::BufferTooSmall)
    );
    assert_eq!(
        sn_dtn_unpad(&buf[..513]),
        Err(CryptoError::VerificationFailed)
    );
    let mut non_minimal = [0u8; 1_024];
    non_minimal[..4].copy_from_slice(&10u32.to_le_bytes());
    assert_eq!(
        sn_dtn_unpad(&non_minimal),
        Err(CryptoError::VerificationFailed)
    );
    let mut zero_len = [0u8; 512];
    assert_eq!(
        sn_dtn_unpad(&zero_len),
        Err(CryptoError::VerificationFailed)
    );
    zero_len[..4].copy_from_slice(&509u32.to_le_bytes());
    assert_eq!(
        sn_dtn_unpad(&zero_len),
        Err(CryptoError::VerificationFailed)
    );
    let mut dirty_tail = [0u8; 512];
    assert_eq!(sn_dtn_pad_into(&tomb_wire, &mut dirty_tail), Ok(512));
    dirty_tail[511] = 1;
    assert_eq!(
        sn_dtn_unpad(&dirty_tail),
        Err(CryptoError::VerificationFailed)
    );
}

#[test]
fn sn_optical_qr_v40l_multiframe_g17_5_chunk_parity_and_cap() {
    use sn_sys::{
        SN_FRONTIER_QR_HEADER_BYTES, SN_FRONTIER_QR_MAX_BASE45_CHARS,
        SN_FRONTIER_QR_MAX_CHUNK_BYTES, SN_FRONTIER_QR_MAX_FRAME_BYTES,
        SN_FRONTIER_QR_MAX_PAYLOAD_BASE45_CHARS, SN_FRONTIER_QR_PREFIX, SnOpticalQrAssembler,
        sn_optical_qr_decode_frame_into, sn_optical_qr_encode_frame_into,
    };

    assert_eq!(SN_FRONTIER_QR_MAX_PAYLOAD_BASE45_CHARS, 4_276);
    assert_eq!(SN_FRONTIER_QR_MAX_CHUNK_BYTES, 2_850);
    assert_eq!(
        SN_FRONTIER_QR_MAX_FRAME_BYTES,
        SN_FRONTIER_QR_MAX_BASE45_CHARS
    );
    assert_eq!(SN_FRONTIER_QR_MAX_FRAME_BYTES, 4_296);
    assert_eq!(
        SN_FRONTIER_QR_HEADER_BYTES + SN_FRONTIER_QR_MAX_PAYLOAD_BASE45_CHARS,
        SN_FRONTIER_QR_MAX_FRAME_BYTES
    );

    let mut payload = [0u8; 7_000];
    for (i, b) in payload.iter_mut().enumerate() {
        *b = (i % 251) as u8;
    }
    let mut frames = [[0u8; SN_FRONTIER_QR_MAX_FRAME_BYTES]; 3];
    let mut lens = [0usize; 3];
    for idx in 0..3usize {
        let start = idx * SN_FRONTIER_QR_MAX_CHUNK_BYTES;
        let end = (start + SN_FRONTIER_QR_MAX_CHUNK_BYTES).min(payload.len());
        let n = sn_optical_qr_encode_frame_into(
            (idx + 1) as u8,
            3,
            &payload[start..end],
            &mut frames[idx],
        )
        .unwrap_or_else(|e| panic!("encode frame {} failed: {e:?}", idx + 1));
        assert!(n <= SN_FRONTIER_QR_MAX_BASE45_CHARS);
        lens[idx] = n;
    }

    let mut asm: SnOpticalQrAssembler<8_192> = SnOpticalQrAssembler::new();
    assert_eq!(asm.ingest_frame(&frames[2][..lens[2]]), Ok((1, 3, false)));
    assert_eq!(asm.ingest_frame(&frames[1][..lens[1]]), Ok((2, 3, false)));
    assert_eq!(asm.ingest_frame(&frames[0][..lens[0]]), Ok((3, 3, true)));
    let mut reassembled = [0u8; 8_192];
    let got = asm
        .reassemble_into(&mut reassembled)
        .unwrap_or_else(|e| panic!("reassemble failed: {e:?}"));
    assert_eq!(got, payload.len());
    assert_eq!(&reassembled[..got], &payload[..]);

    let too_big_chunk = [0x55u8; SN_FRONTIER_QR_MAX_CHUNK_BYTES + 1];
    let mut big_frame = [0u8; SN_FRONTIER_QR_MAX_FRAME_BYTES + 64];
    assert_eq!(
        sn_optical_qr_encode_frame_into(1, 1, &too_big_chunk, &mut big_frame),
        Err(CryptoError::VerificationFailed)
    );

    let prefix_len = SN_FRONTIER_QR_PREFIX.len();
    let header_len = prefix_len + 4;
    let over_payload_len = SN_FRONTIER_QR_MAX_PAYLOAD_BASE45_CHARS + 2; // 4_278 (divisible by 3)
    assert_eq!(over_payload_len % 3, 0);
    let mut over_frame = [b'0'; SN_FRONTIER_QR_MAX_FRAME_BYTES + 2];
    over_frame[..prefix_len].copy_from_slice(SN_FRONTIER_QR_PREFIX);
    over_frame[prefix_len..header_len].copy_from_slice(b"1/1:");
    let mut scratch = [0u8; 4_096];
    assert_eq!(
        sn_optical_qr_decode_frame_into(&over_frame[..header_len + over_payload_len], &mut scratch),
        Err(CryptoError::VerificationFailed)
    );
}

#[test]
fn sn_optical_qr_zero_alloc_multiframe_slicer_roundtrips_with_assembler() {
    use sn_sys::{
        SN_FRONTIER_QR_MAX_BASE45_CHARS, SN_FRONTIER_QR_MAX_FRAME_BYTES,
        SN_FRONTIER_QR_MAX_TOTAL_BYTES, SnOpticalQrAssembler, sn_optical_qr_encode_chunk_into,
        sn_optical_qr_frame_count,
    };

    assert_eq!(
        sn_optical_qr_frame_count(0),
        Err(CryptoError::VerificationFailed)
    );
    assert_eq!(sn_optical_qr_frame_count(1), Ok(1));
    assert_eq!(sn_optical_qr_frame_count(2_850), Ok(1));
    assert_eq!(sn_optical_qr_frame_count(2_851), Ok(2));
    assert_eq!(sn_optical_qr_frame_count(7_000), Ok(3));
    assert_eq!(
        sn_optical_qr_frame_count(SN_FRONTIER_QR_MAX_TOTAL_BYTES),
        Ok(8)
    );
    assert_eq!(
        sn_optical_qr_frame_count(SN_FRONTIER_QR_MAX_TOTAL_BYTES + 1),
        Err(CryptoError::VerificationFailed)
    );

    let mut payload = [0u8; 7_000];
    for (i, b) in payload.iter_mut().enumerate() {
        *b = (i % 241) as u8;
    }
    let mut buf = [0u8; SN_FRONTIER_QR_MAX_FRAME_BYTES];
    let mut asm: SnOpticalQrAssembler<8_192> = SnOpticalQrAssembler::new();
    for (step, frame_idx) in [3u8, 2u8, 1u8].into_iter().enumerate() {
        let (total, n) = sn_optical_qr_encode_chunk_into(&payload, frame_idx, &mut buf)
            .unwrap_or_else(|e| panic!("encode chunk {frame_idx} failed: {e:?}"));
        assert_eq!(total, 3);
        assert!(n <= SN_FRONTIER_QR_MAX_BASE45_CHARS);
        let done = step == 2;
        assert_eq!(asm.ingest_frame(&buf[..n]), Ok(((step + 1) as u8, 3, done)));
    }
    let mut out = [0u8; 8_192];
    let got = asm
        .reassemble_into(&mut out)
        .unwrap_or_else(|e| panic!("reassemble failed: {e:?}"));
    assert_eq!(got, payload.len());
    assert_eq!(&out[..got], &payload[..]);

    assert_eq!(
        sn_optical_qr_encode_chunk_into(&payload, 0, &mut buf),
        Err(CryptoError::VerificationFailed)
    );
    assert_eq!(
        sn_optical_qr_encode_chunk_into(&payload, 4, &mut buf),
        Err(CryptoError::VerificationFailed)
    );
    assert_eq!(
        sn_optical_qr_encode_chunk_into(b"", 1, &mut buf),
        Err(CryptoError::VerificationFailed)
    );
    assert_eq!(
        sn_optical_qr_encode_chunk_into(&payload, 1, &mut buf[..32]),
        Err(CryptoError::BufferTooSmall)
    );
}

#[test]
fn sn_dtn_spool_ring_direct_wire_emitters_roundtrip_and_fail_closed() -> Result<(), CryptoError> {
    use sn_sys::{
        DTN_TRANSPORT_L2CAP_COC, SN_DTN_HAVE_HEADER_BYTES, SN_DTN_HAVE_PREFIX_BYTES,
        SN_DTN_TELEMETRY_WIRE_BYTES, SnDtnHaveSummary, SnDtnSpoolRing, SnDtnSpoolSlot,
        SnDtnSpoolTelemetry,
    };

    let mut ring: SnDtnSpoolRing<4> = SnDtnSpoolRing::new();
    let ctrl_id = [0x11u8; 32];
    let bulk_id = [0x22u8; 32];
    let tomb_id = [0x33u8; 32];
    let _ = ring.insert(
        SnDtnSpoolSlot {
            bundle_id: ctrl_id,
            payload_len: 512,
            hop_count: 0,
            max_hops: 4,
            expires_ns: 500,
            local_origin: true,
        },
        100,
    )?;
    let _ = ring.insert(
        SnDtnSpoolSlot {
            bundle_id: bulk_id,
            payload_len: 8_192,
            hop_count: 0,
            max_hops: 4,
            expires_ns: 900,
            local_origin: true,
        },
        100,
    )?;
    assert!(ring.mark_tombstoned(tomb_id));

    let mut tel_wire = [0u8; SN_DTN_TELEMETRY_WIRE_BYTES];
    assert_eq!(
        ring.encode_telemetry_into(DTN_TRANSPORT_L2CAP_COC, &mut tel_wire)?,
        SN_DTN_TELEMETRY_WIRE_BYTES
    );
    let tel = SnDtnSpoolTelemetry::decode_from(&tel_wire)?;
    assert_eq!(tel, ring.telemetry(DTN_TRANSPORT_L2CAP_COC));
    assert_eq!(tel.queued_bundles, 2);
    assert_eq!(tel.control_bundles, 1);
    assert_eq!(tel.bulk_bundles, 1);
    assert_eq!(tel.tombstones, 1);

    assert_eq!(
        ring.encode_telemetry_into(DTN_TRANSPORT_L2CAP_COC, &mut tel_wire[..16]),
        Err(CryptoError::BufferTooSmall)
    );
    assert_eq!(
        ring.encode_telemetry_into(9, &mut tel_wire),
        Err(CryptoError::InvalidDomainTag)
    );

    let mut have_wire = [0u8; SN_DTN_HAVE_HEADER_BYTES + 4 * SN_DTN_HAVE_PREFIX_BYTES];
    let n = ring.encode_have_summary_into::<4>(&mut have_wire)?;
    assert_eq!(n, SN_DTN_HAVE_HEADER_BYTES + 3 * SN_DTN_HAVE_PREFIX_BYTES);
    let decoded_have = SnDtnHaveSummary::<4>::decode_from(&have_wire[..n])?;
    assert_eq!(decoded_have, ring.have_summary::<4>());
    assert!(decoded_have.contains_bundle(&ctrl_id));
    assert!(decoded_have.contains_bundle(&bulk_id));
    assert!(decoded_have.contains_bundle(&tomb_id));

    assert_eq!(
        ring.encode_have_summary_into::<4>(&mut have_wire[..n - 1]),
        Err(CryptoError::BufferTooSmall)
    );
    Ok(())
}

#[test]
fn sn_dtn_evict_expired_negative_clock_and_signed_tombstone_wire_fail_closed()
-> Result<(), CryptoError> {
    use sn_sys::{
        SN_DTN_MAX_HOPS, SN_DTN_TOMBSTONE_WIRE_BYTES, SnDtnDeliveryTombstone, SnDtnSpoolRing,
        SnDtnSpoolSlot, ed25519_public_key,
    };

    let seed = [0x31u8; 32];
    let other_seed = [0x73u8; 32];
    let vk = ed25519_public_key(&seed);
    let other_vk = ed25519_public_key(&other_seed);
    let bundle_id = [0xCDu8; 32];
    let now = 1_000i64;
    let mut ring: SnDtnSpoolRing<2> = SnDtnSpoolRing::new();
    let slot = SnDtnSpoolSlot {
        bundle_id,
        payload_len: 128,
        hop_count: 0,
        max_hops: SN_DTN_MAX_HOPS,
        expires_ns: now + 5_000,
        local_origin: true,
    };
    assert_eq!(ring.insert(slot, now), Ok(true));
    assert_eq!(ring.evict_expired(-1), 0);
    assert_eq!(ring.len(), 1);

    let tomb = SnDtnDeliveryTombstone::sign(bundle_id, 1_700_000_000_000i64, &seed)?;
    let mut wire = [0u8; SN_DTN_TOMBSTONE_WIRE_BYTES];
    assert_eq!(tomb.encode_into(&mut wire), Ok(SN_DTN_TOMBSTONE_WIRE_BYTES));

    // Truncated wire, wrong verifying key, and tampered signature all fail closed.
    assert_eq!(
        ring.apply_signed_tombstone_wire(&wire[..SN_DTN_TOMBSTONE_WIRE_BYTES - 1], &vk),
        Err(CryptoError::VerificationFailed)
    );
    assert_eq!(
        ring.apply_signed_tombstone_wire(&wire, &other_vk),
        Err(CryptoError::VerificationFailed)
    );
    let mut bad_sig = wire;
    bad_sig[SN_DTN_TOMBSTONE_WIRE_BYTES - 1] ^= 0x01;
    assert_eq!(
        ring.apply_signed_tombstone_wire(&bad_sig, &vk),
        Err(CryptoError::VerificationFailed)
    );
    assert_eq!(ring.len(), 1);
    assert!(!ring.is_tombstoned(&bundle_id));

    // Valid wire purges queued slot and blocks re-insertion.
    assert_eq!(ring.apply_signed_tombstone_wire(&wire, &vk), Ok(true));
    assert!(ring.is_empty());
    assert!(ring.is_tombstoned(&bundle_id));
    assert_eq!(ring.insert(slot, now), Ok(false));
    Ok(())
}

#[test]
fn sn_dtn_beacon_wire_emit_verify_and_epoch_rotation() -> Result<(), CryptoError> {
    use sn_sys::{SN_DTN_BEACON_WIRE_BYTES, SnDtnDiscoveryEpoch};

    let mut state: SnDtnDiscoveryEpoch<4> = SnDtnDiscoveryEpoch::try_new([0x61u8; 32])?;
    let mut wire = [0u8; SN_DTN_BEACON_WIRE_BYTES];
    assert_eq!(
        state.emit_beacon_wire_into(77, &mut wire[..SN_DTN_BEACON_WIRE_BYTES - 1]),
        Err(CryptoError::BufferTooSmall)
    );
    assert_eq!(
        state.emit_beacon_wire_into(77, &mut wire),
        Ok(SN_DTN_BEACON_WIRE_BYTES)
    );
    assert!(state.verify_beacon_wire(&wire));

    assert!(!state.verify_beacon_wire(&wire[..SN_DTN_BEACON_WIRE_BYTES - 1]));
    let mut trailing = [0u8; SN_DTN_BEACON_WIRE_BYTES + 1];
    trailing[..SN_DTN_BEACON_WIRE_BYTES].copy_from_slice(&wire);
    assert!(!state.verify_beacon_wire(&trailing));
    let mut bad_ver = wire;
    bad_ver[0] = bad_ver[0].wrapping_add(1);
    assert!(!state.verify_beacon_wire(&bad_ver));
    let mut bad_tag = wire;
    bad_tag[SN_DTN_BEACON_WIRE_BYTES - 1] ^= 0x01;
    assert!(!state.verify_beacon_wire(&bad_tag));

    assert_eq!(
        state.rotate_on_revocation([0xBBu8; 32], [0x88u8; 32]),
        Ok(2)
    );
    assert!(!state.verify_beacon_wire(&wire));
    let mut wire_e2 = [0u8; SN_DTN_BEACON_WIRE_BYTES];
    assert_eq!(
        state.emit_beacon_wire_into(77, &mut wire_e2),
        Ok(SN_DTN_BEACON_WIRE_BYTES)
    );
    assert!(state.verify_beacon_wire(&wire_e2));
    Ok(())
}

#[test]
fn sn_dtn_telemetry_write_summary_badge_into_matches_trinity_and_fails_closed()
-> Result<(), CryptoError> {
    use sn_sys::{
        DTN_TRANSPORT_DISABLED, DTN_TRANSPORT_GATT, DTN_TRANSPORT_L2CAP_COC,
        SN_DTN_TELEMETRY_BADGE_MAX_BYTES, SnDtnSpoolTelemetry,
    };

    let mut buf = [0xAAu8; SN_DTN_TELEMETRY_BADGE_MAX_BYTES];
    assert_eq!(
        SnDtnSpoolTelemetry::disabled().write_summary_badge_into(&mut buf),
        Err(CryptoError::VerificationFailed)
    );
    assert_eq!(
        SnDtnSpoolTelemetry {
            transport_mode: DTN_TRANSPORT_DISABLED,
            queued_bundles: 1,
            control_bundles: 0,
            bulk_bundles: 0,
            tombstones: 0,
        }
        .write_summary_badge_into(&mut buf),
        Err(CryptoError::VerificationFailed)
    );

    let gatt = SnDtnSpoolTelemetry {
        transport_mode: DTN_TRANSPORT_GATT,
        queued_bundles: 4,
        control_bundles: 1,
        bulk_bundles: 2,
        tombstones: 3,
    };
    let gatt_expected = b"[BLE:GATT] q=4 ctrl=1 bulk=2 tomb=3";
    assert_eq!(
        gatt.write_summary_badge_into(&mut buf[..gatt_expected.len() - 1]),
        Err(CryptoError::BufferTooSmall)
    );
    assert!(buf.iter().all(|&b| b == 0xAA));
    let n_gatt = gatt.write_summary_badge_into(&mut buf)?;
    assert_eq!(&buf[..n_gatt], gatt_expected);

    let l2cap = SnDtnSpoolTelemetry {
        transport_mode: DTN_TRANSPORT_L2CAP_COC,
        queued_bundles: 5,
        control_bundles: 2,
        bulk_bundles: 3,
        tombstones: 1,
    };
    let n_l2cap = l2cap.write_summary_badge_into(&mut buf)?;
    assert_eq!(&buf[..n_l2cap], b"[BLE:L2CAP] q=5 ctrl=2 bulk=3 tomb=1");

    let max_valid = SnDtnSpoolTelemetry {
        transport_mode: DTN_TRANSPORT_L2CAP_COC,
        queued_bundles: u32::MAX,
        control_bundles: 2_000_000_000,
        bulk_bundles: 2_000_000_000,
        tombstones: u32::MAX,
    };
    let n_max = max_valid.write_summary_badge_into(&mut buf)?;
    assert_eq!(n_max, SN_DTN_TELEMETRY_BADGE_MAX_BYTES);
    assert_eq!(
        &buf[..n_max],
        b"[BLE:L2CAP] q=4294967295 ctrl=2000000000 bulk=2000000000 tomb=4294967295"
    );

    assert_eq!(
        SnDtnSpoolTelemetry {
            transport_mode: DTN_TRANSPORT_GATT,
            queued_bundles: 2,
            control_bundles: 2,
            bulk_bundles: 1,
            tombstones: 0,
        }
        .write_summary_badge_into(&mut buf),
        Err(CryptoError::VerificationFailed)
    );
    assert_eq!(
        SnDtnSpoolTelemetry {
            transport_mode: DTN_TRANSPORT_L2CAP_COC,
            queued_bundles: u32::MAX,
            control_bundles: u32::MAX,
            bulk_bundles: 1,
            tombstones: 0,
        }
        .write_summary_badge_into(&mut buf),
        Err(CryptoError::VerificationFailed)
    );
    Ok(())
}

#[test]
fn sn_dtn_spool_ring_badge_writer_and_wire_anti_entropy_fail_closed() -> Result<(), CryptoError> {
    use sn_sys::{
        DTN_TRANSPORT_DISABLED, DTN_TRANSPORT_GATT, DTN_TRANSPORT_L2CAP_COC,
        SN_DTN_HAVE_HEADER_BYTES, SN_DTN_HAVE_PREFIX_BYTES, SN_DTN_HAVE_WIRE_VERSION,
        SN_DTN_TELEMETRY_BADGE_MAX_BYTES, SnDtnHaveSummary, SnDtnSpoolRing, SnDtnSpoolSlot,
    };

    let mut ring: SnDtnSpoolRing<4> = SnDtnSpoolRing::new();
    let ctrl_id = [0x11u8; 32];
    let bulk_id = [0x22u8; 32];
    let tomb_id = [0x33u8; 32];
    let now_ns = 100i64;
    assert_eq!(
        ring.insert(
            SnDtnSpoolSlot {
                bundle_id: bulk_id,
                payload_len: 16_384,
                hop_count: 0,
                max_hops: 4,
                expires_ns: 900,
                local_origin: true,
            },
            now_ns,
        ),
        Ok(true)
    );
    assert_eq!(
        ring.insert(
            SnDtnSpoolSlot {
                bundle_id: ctrl_id,
                payload_len: 512,
                hop_count: 0,
                max_hops: 4,
                expires_ns: 950,
                local_origin: true,
            },
            now_ns,
        ),
        Ok(true)
    );
    assert!(ring.mark_tombstoned(tomb_id));

    let mut buf = [0u8; SN_DTN_TELEMETRY_BADGE_MAX_BYTES];
    assert_eq!(
        ring.write_summary_badge_into(DTN_TRANSPORT_DISABLED, &mut buf),
        Err(CryptoError::VerificationFailed)
    );
    assert_eq!(
        ring.write_summary_badge_into(9, &mut buf),
        Err(CryptoError::InvalidDomainTag)
    );
    assert_eq!(
        ring.write_summary_badge_into(DTN_TRANSPORT_L2CAP_COC, &mut buf[..10]),
        Err(CryptoError::BufferTooSmall)
    );
    let n = ring.write_summary_badge_into(DTN_TRANSPORT_GATT, &mut buf)?;
    assert_eq!(&buf[..n], b"[BLE:GATT] q=2 ctrl=1 bulk=1 tomb=1");

    // Reject truncated, bad-version, and duplicate-prefix HaveSummary wire frames.
    assert!(
        ring.next_missing_for_peer_from_wire::<4>(&[1, 0], now_ns)
            .is_err()
    );
    assert!(
        ring.next_missing_for_peer_from_wire::<4>(&[9, 0, 0], now_ns)
            .is_err()
    );
    let mut dup_wire = [0u8; SN_DTN_HAVE_HEADER_BYTES + 2 * SN_DTN_HAVE_PREFIX_BYTES];
    dup_wire[0] = SN_DTN_HAVE_WIRE_VERSION;
    dup_wire[1..3].copy_from_slice(&2u16.to_le_bytes());
    let p = SnDtnHaveSummary::<4>::prefix_of(&ctrl_id);
    dup_wire[3..11].copy_from_slice(&p);
    dup_wire[11..19].copy_from_slice(&p);
    assert!(
        ring.next_missing_for_peer_from_wire::<4>(&dup_wire, now_ns)
            .is_err()
    );

    let empty_wire = [SN_DTN_HAVE_WIRE_VERSION, 0, 0];
    assert_eq!(
        ring.next_missing_for_peer_from_wire::<4>(&empty_wire, -1),
        Ok(None)
    );
    let first = ring
        .next_missing_for_peer_from_wire::<4>(&empty_wire, now_ns)?
        .unwrap_or_else(|| panic!("expected control bundle"));
    assert_eq!(first.bundle_id, ctrl_id);
    assert_eq!(first.hop_count, 1);
    assert!(!first.local_origin);

    let mut peer_have: SnDtnHaveSummary<4> = SnDtnHaveSummary::new();
    assert!(peer_have.push_prefix(p));
    let mut have_buf = [0u8; 64];
    let have_len = peer_have.encode_into(&mut have_buf)?;
    let second = ring
        .next_missing_for_peer_from_wire::<4>(&have_buf[..have_len], now_ns)?
        .unwrap_or_else(|| panic!("expected bulk bundle"));
    assert_eq!(second.bundle_id, bulk_id);
    assert_eq!(second.hop_count, 1);
    assert!(!second.local_origin);
    Ok(())
}

#[test]
fn sn_dtn_spool_ring_enforces_max_payload_bytes_cap() {
    use sn_sys::{SN_DTN_MAX_PAYLOAD_BYTES, SnDtnSpoolRing, SnDtnSpoolSlot};

    let mut ring: SnDtnSpoolRing<2> = SnDtnSpoolRing::new();
    let ok_slot = SnDtnSpoolSlot {
        bundle_id: [0x41u8; 32],
        payload_len: SN_DTN_MAX_PAYLOAD_BYTES,
        hop_count: 0,
        max_hops: 2,
        expires_ns: 500,
        local_origin: true,
    };
    assert!(!ok_slot.is_control());
    assert_eq!(ring.insert(ok_slot, 10), Ok(true));
    assert_eq!(ring.len(), 1);

    for bad_len in [SN_DTN_MAX_PAYLOAD_BYTES + 1, u32::MAX] {
        let too_large = SnDtnSpoolSlot {
            bundle_id: [0x42u8; 32],
            payload_len: bad_len,
            hop_count: 0,
            max_hops: 2,
            expires_ns: 500,
            local_origin: true,
        };
        assert_eq!(
            ring.insert(too_large, 10),
            Err(CryptoError::VerificationFailed)
        );
    }
    assert_eq!(ring.len(), 1);
}

#[test]
fn sn_dtn_spool_ring_enforces_positive_clock_and_max_ttl_cap() {
    use sn_sys::{SN_DTN_MAX_TTL_NS, SnDtnHaveSummary, SnDtnSpoolRing, SnDtnSpoolSlot};

    let mut ring: SnDtnSpoolRing<2> = SnDtnSpoolRing::new();
    let now = 1_000i64;
    let slot = SnDtnSpoolSlot {
        bundle_id: [0x51u8; 32],
        payload_len: 512,
        hop_count: 0,
        max_hops: 2,
        expires_ns: now + SN_DTN_MAX_TTL_NS,
        local_origin: true,
    };
    assert_eq!(ring.insert(slot, 0), Err(CryptoError::VerificationFailed));
    assert_eq!(ring.insert(slot, -1), Err(CryptoError::VerificationFailed));
    let over_ttl = SnDtnSpoolSlot {
        bundle_id: [0x52u8; 32],
        expires_ns: now + SN_DTN_MAX_TTL_NS + 1,
        ..slot
    };
    assert_eq!(
        ring.insert(over_ttl, now),
        Err(CryptoError::VerificationFailed)
    );
    assert_eq!(ring.insert(slot, now), Ok(true));
    assert_eq!(ring.evict_expired(0), 0);
    assert_eq!(ring.next_prioritized_for_forward(0), None);
    let empty_have: SnDtnHaveSummary<4> = SnDtnHaveSummary::new();
    assert_eq!(ring.next_missing_for_peer(&empty_have, 0), None);
    assert_eq!(ring.len(), 1);
}
