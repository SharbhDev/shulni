//! Contract tests for pure `#![no_std]`, zero-alloc `sn-sys`.

mod slhdsa_vec;

use sn_base::{
    Aad, COMPOSITE_PREFIX, COMPSIG_MLDSA65_ED25519_LABEL, COMPSIG_RAND_BYTES, CryptoError,
    CryptoSuite, DomainTag, LeaseError, OID_MLDSA65_ED25519_SHA512, PQC_ENVELOPE_HEADER_BYTES,
    PQC_ENVELOPE_VERSION_V1, PQC_ENVELOPE_VERSION_V2, PqcEngine, PqcVersionFloor, Secret,
    TargetProfile, XCHACHA20_NONCE_BYTES, XCHACHA20_TAG_BYTES, XWING_CT_X_BYTES, XWING_LABEL,
    XWING_PK_X_BYTES, XWING_SS_M_BYTES, XWING_SS_X_BYTES,
};
use sn_sys::{
    APT_WINDOW_SIZE, AdaptiveProportionTest, BlockFfiPools, BlockPoolKind,
    COMPSIG_KEYGEN_SEED_BYTES, COMPSIG_SIG_BYTES, COMPSIG_SIGN_RAND_BYTES, COMPSIG_SK_BYTES,
    COMPSIG_VK_BYTES, ConditionedEntropy, CoreReactor, ED25519_PUBLIC_KEY_BYTES,
    ED25519_SEED_BYTES, ED25519_SIGNATURE_BYTES, ENTROPY_COMPLIANCE_LABEL,
    HKDF_SHA256_MAX_OUTPUT_BYTES, IdleWaitMode, MAX_BYTES_PER_RESEED, MLDSA65_RND_BYTES,
    MLDSA65_SEED_BYTES, MLDSA65_SIG_BYTES, MLKEM768_EK_BYTES, MLKEM768_ENCAP_SEED_BYTES,
    MLKEM768_SEED_BYTES, MLKEM768_SS_BYTES, McuStaticVault, OID_SLHDSA_SHAKE_192S,
    PERIODIC_IDLE_TIMERS, ReactorError, RepetitionCountTest, RingFull, SHA3_256_DIGEST_BYTES,
    SHA3_512_DIGEST_BYTES, SHA512_DIGEST_BYTES, SLHDSA_SHAKE_192S_PK_BYTES,
    SLHDSA_SHAKE_192S_SIG_BYTES, SQPOLL_ENABLED, STARTUP_HEALTH_SAMPLES, Sha3_256, Shake128,
    Shake256, SiliconStepping, SpscRing, X25519_BASEPOINT, X25519_KEY_BYTES,
    X25519MLKEM768_CLIENT_SHARE_BYTES, X25519MLKEM768_SERVER_SHARE_BYTES, X25519MLKEM768_SS_BYTES,
    XWING_CT_BYTES, XWING_PK_BYTES, chacha20_poly1305_open, chacha20_poly1305_seal,
    compsig_keypair_from_seed64, compsig_prehash_m_prime, compsig_sign_deterministic,
    compsig_verify, compsig_verify_with_oid, ed25519_public_key, ed25519_sign, ed25519_verify,
    ed25519_verify_compsig_leg, hchacha20, hkdf_sha256_expand, hkdf_sha256_extract, hmac_sha256,
    mldsa65_keygen_deterministic, mldsa65_sign_deterministic, mldsa65_verify, mlkem768_decapsulate,
    mlkem768_encapsulate_deterministic, mlkem768_keygen_deterministic, mlkem768_validate_ek,
    poly1305_mac, sha3_256_digest, sha3_512_digest, sha256_digest, sha512_digest, shake128_xof,
    shake256_xof, slhdsa_shake_192s_verify, slhdsa_shake_192s_verify_internal,
    slhdsa_shake_192s_verify_with_oid, x25519, x25519_basepoint, x25519_checked,
    x25519_mlkem768_client_decap, x25519_mlkem768_client_keygen_deterministic,
    x25519_mlkem768_server_encap_deterministic, xchacha20_poly1305_open, xchacha20_poly1305_seal,
    xwing_combine,
};

#[test]
fn sha256_matches_nist_abc_vector() {
    let expected: [u8; 32] = [
        0xba, 0x78, 0x16, 0xbf, 0x8f, 0x01, 0xcf, 0xea, 0x41, 0x41, 0x40, 0xde, 0x5d, 0xae, 0x22,
        0x23, 0xb0, 0x03, 0x61, 0xa3, 0x96, 0x17, 0x7a, 0x9c, 0xb4, 0x10, 0xff, 0x61, 0xf2, 0x00,
        0x15, 0xad,
    ];
    assert_eq!(sha256_digest(b"abc"), expected);
}

#[test]
fn entropy_rct_apt_pcn28_power_loss_and_forward_secrecy() -> Result<(), CryptoError> {
    assert_eq!(RepetitionCountTest::new(1), Err(CryptoError::EntropyFault));
    let mut rct = RepetitionCountTest::new(4)?;
    rct.observe(0x55)?;
    rct.observe(0x55)?;
    rct.observe(0x55)?;
    assert_eq!(rct.observe(0x55), Err(CryptoError::EntropyFault));

    assert_eq!(
        AdaptiveProportionTest::new(1),
        Err(CryptoError::EntropyFault)
    );
    assert_eq!(
        AdaptiveProportionTest::new((APT_WINDOW_SIZE as u32) + 1),
        Err(CryptoError::EntropyFault)
    );
    let mut apt = AdaptiveProportionTest::new(3)?;
    apt.observe(0xAA)?;
    apt.observe(0x01)?;
    apt.observe(0xAA)?;
    assert_eq!(apt.observe(0xAA), Err(CryptoError::EntropyFault));

    // PCN 28 stepping: A2 requires 2x warm-up vs A4.
    let mut a2 = ConditionedEntropy::new(SiliconStepping::Rp2350A2);
    let mut a4 = ConditionedEntropy::new(SiliconStepping::Rp2350A4);
    assert_eq!(a2.compliance_label(), ENTROPY_COMPLIANCE_LABEL);
    assert!(!a2.is_ready());
    assert!(a2.power_loss_reseed_required());

    let mut samples = [0u8; STARTUP_HEALTH_SAMPLES];
    for (i, slot) in samples.iter_mut().enumerate() {
        *slot = (i as u8).wrapping_mul(37).wrapping_add(11);
    }
    a2.feed_raw_slice(&samples)?;
    a4.feed_raw_slice(&samples)?;
    assert!(!a2.is_ready());
    assert!(a4.is_ready());

    a2.feed_raw_slice(&samples)?;
    assert!(a2.is_ready());

    // Forward-secret output ratcheting yields distinct blocks.
    let mut out1 = [0u8; 32];
    let mut out2 = [0u8; 32];
    a4.fill_conditioned_bytes(&mut out1)?;
    a4.fill_conditioned_bytes(&mut out2)?;
    assert_ne!(out1, out2);

    // Reseed cap enforces fail-closed EntropyFault.
    let mut huge = [0u8; 16];
    let mut drain = ConditionedEntropy::new(SiliconStepping::HostOs);
    drain.feed_raw_slice(&samples)?;
    for _ in 0..(MAX_BYTES_PER_RESEED / 16) {
        drain.fill_conditioned_bytes(&mut huge)?;
    }
    assert_eq!(
        drain.fill_conditioned_bytes(&mut huge),
        Err(CryptoError::EntropyFault)
    );

    // Power loss requires full startup reseed before emitting bytes.
    a4.notify_power_loss();
    assert!(!a4.is_ready());
    assert!(a4.power_loss_reseed_required());
    assert_eq!(
        a4.fill_conditioned_bytes(&mut out1),
        Err(CryptoError::EntropyFault)
    );

    // Stuck sample latches fault permanently until explicit reset_and_reseed.
    let mut stuck = ConditionedEntropy::with_cutoffs(SiliconStepping::HostOs, 3, 10)?;
    stuck.feed_raw_sample(0x77)?;
    stuck.feed_raw_sample(0x77)?;
    assert_eq!(stuck.feed_raw_sample(0x77), Err(CryptoError::EntropyFault));
    assert!(stuck.is_faulted());
    assert_eq!(stuck.feed_raw_sample(0x12), Err(CryptoError::EntropyFault));
    stuck.reset_and_reseed();
    assert!(!stuck.is_faulted());
    stuck.feed_raw_slice(&samples)?;
    assert!(stuck.is_ready());

    Ok(())
}

#[test]
fn reactor_10000_cancels_draining_backpressure_and_stuck_fd_escalation() -> Result<(), ReactorError>
{
    let mut reactor = CoreReactor::<4>::new(2, IdleWaitMode::WfiWfeTickless);
    assert_eq!(reactor.periodic_idle_timers(), PERIODIC_IDLE_TIMERS);
    assert_eq!(reactor.periodic_idle_timers(), 0);
    assert_eq!(reactor.sqpoll_enabled(), SQPOLL_ENABLED);
    assert!(!reactor.sqpoll_enabled());
    assert_eq!(reactor.idle_wait_mode(), IdleWaitMode::WfiWfeTickless);
    assert_eq!(reactor.post_free_writes(), 0);

    // 10,000 submit -> cancel -> complete cycles with zero leaks.
    for round in 0u32..10_000 {
        let lease = reactor.submit_io(round)?;
        reactor.cancel_io(lease, 100, 50)?;
        reactor.complete_io(lease)?;
        assert_eq!(
            reactor.complete_io(lease),
            Err(ReactorError::Lease(LeaseError::StaleGeneration))
        );
    }
    assert_eq!(reactor.live_count(), 0);
    assert_eq!(reactor.draining_count(), 0);

    // Draining cap exhaustion records SlabExhausted backpressure.
    let l0 = reactor.submit_io(10)?;
    let l1 = reactor.submit_io(20)?;
    let l2 = reactor.submit_io(30)?;
    reactor.cancel_io(l0, 1_000, 100)?;
    reactor.cancel_io(l1, 1_000, 200)?;
    assert_eq!(
        reactor.cancel_io(l2, 1_000, 100),
        Err(ReactorError::Lease(LeaseError::SlabExhausted))
    );
    assert_eq!(reactor.slab_exhausted_events(), 1);

    // Sweep escalates expired draining slots into two-phase quarantine until complete_escalated_fd.
    let mut escalated = [0u32; 4];
    let count1 = reactor.sweep_stuck_drains(1_100, &mut escalated);
    assert_eq!(count1, 1);
    assert_eq!(escalated[0], 10);
    assert_eq!(reactor.stuck_fd_escalations(), 1);
    assert_eq!(reactor.escalated_count(), 1);
    assert!(!reactor.has_unreported_escalations());
    assert_eq!(reactor.draining_count(), 2);
    assert_eq!(
        reactor.complete_io(l0),
        Err(ReactorError::Lease(LeaseError::NotLive))
    );
    assert_eq!(reactor.complete_escalated_fd(10), 1);
    assert_eq!(reactor.escalated_count(), 0);
    assert_eq!(
        reactor.complete_io(l0),
        Err(ReactorError::Lease(LeaseError::StaleGeneration))
    );

    let count2 = reactor.sweep_stuck_drains(1_250, &mut escalated);
    assert_eq!(count2, 1);
    assert_eq!(escalated[0], 20);
    assert_eq!(reactor.stuck_fd_escalations(), 2);
    assert_eq!(reactor.complete_escalated_fd(20), 1);

    reactor.complete_io(l2)?;
    assert_eq!(reactor.live_count(), 0);
    assert_eq!(reactor.draining_count(), 0);
    assert_eq!(reactor.escalated_count(), 0);
    Ok(())
}

#[test]
fn reactor_two_phase_escalation_edge_cases() -> Result<(), ReactorError> {
    let mut reactor = CoreReactor::<6>::new(4, IdleWaitMode::WfiWfeTickless);

    // 1. (0, 0) deadline escalates at now_ns = 0.
    let l_zero = reactor.submit_io(7)?;
    reactor.cancel_io(l_zero, 0, 0)?;
    // Duplicate cancel_io returns NotLive.
    assert_eq!(
        reactor.cancel_io(l_zero, 0, 100),
        Err(ReactorError::Lease(LeaseError::NotLive))
    );
    // Empty output slice leaves escalation pending.
    assert_eq!(reactor.sweep_stuck_drains(0, &mut []), 0);
    assert!(reactor.has_unreported_escalations());
    assert_eq!(reactor.escalated_count(), 1);
    assert_eq!(
        reactor.complete_io(l_zero),
        Err(ReactorError::Lease(LeaseError::NotLive))
    );
    let mut one = [0u32; 1];
    assert_eq!(reactor.sweep_stuck_drains(0, &mut one), 1);
    assert_eq!(one[0], 7);
    assert!(!reactor.has_unreported_escalations());
    assert_eq!(reactor.complete_escalated_fd(7), 1);
    assert_eq!(reactor.complete_escalated_fd(7), 0);

    // 2. u64::MAX saturating deadline escalates only at u64::MAX.
    let l_max = reactor.submit_io(99)?;
    reactor.cancel_io(l_max, u64::MAX - 5, 100)?;
    assert_eq!(reactor.sweep_stuck_drains(u64::MAX - 1, &mut one), 0);
    assert_eq!(reactor.sweep_stuck_drains(u64::MAX, &mut one), 1);
    assert_eq!(one[0], 99);
    assert_eq!(reactor.complete_escalated_fd(99), 1);

    // 3. Deduplicated shared fd_id and truncated replay across sweeps.
    let s0 = reactor.submit_io(42)?;
    let s1 = reactor.submit_io(43)?;
    let s2 = reactor.submit_io(42)?;
    reactor.cancel_io(s0, 10, 5)?;
    reactor.cancel_io(s1, 10, 5)?;
    reactor.cancel_io(s2, 10, 5)?;
    assert_eq!(reactor.sweep_stuck_drains(20, &mut one), 1);
    assert_eq!(one[0], 42);
    assert!(reactor.has_unreported_escalations());
    assert_eq!(reactor.escalated_count(), 3);
    // Second sweep reports the remaining distinct fd_id (43).
    assert_eq!(reactor.sweep_stuck_drains(20, &mut one), 1);
    assert_eq!(one[0], 43);
    assert!(!reactor.has_unreported_escalations());
    // Closing fd 42 releases both quarantined slots.
    assert_eq!(reactor.complete_escalated_fd(42), 2);
    assert_eq!(reactor.complete_escalated_fd(43), 1);
    assert_eq!(reactor.draining_count(), 0);
    assert_eq!(reactor.escalated_count(), 0);
    Ok(())
}

#[test]
fn block_ffi_pools_isolate_slow_dns_from_db_and_fs() -> Result<(), ReactorError> {
    let mut pools = BlockFfiPools::new(2, 2, 1);
    pools.acquire(BlockPoolKind::Net)?;
    pools.acquire(BlockPoolKind::Net)?;
    assert_eq!(
        pools.acquire(BlockPoolKind::Net),
        Err(ReactorError::PoolExhausted(BlockPoolKind::Net))
    );

    // Saturated Net pool never blocks Fs or Db slots.
    pools.acquire(BlockPoolKind::Fs)?;
    pools.acquire(BlockPoolKind::Db)?;
    assert_eq!(pools.active(BlockPoolKind::Net), 2);
    assert_eq!(pools.capacity(BlockPoolKind::Db), 1);
    assert_eq!(
        pools.acquire(BlockPoolKind::Db),
        Err(ReactorError::PoolExhausted(BlockPoolKind::Db))
    );

    pools.release(BlockPoolKind::Db)?;
    assert_eq!(
        pools.release(BlockPoolKind::Db),
        Err(ReactorError::PoolUnderflow(BlockPoolKind::Db))
    );
    Ok(())
}

#[test]
fn spsc_ring_bounded_fifo_and_backpressure() -> Result<(), RingFull> {
    let mut ring = SpscRing::<u32, 3>::new();
    assert_eq!(ring.capacity(), 3);
    assert!(ring.is_empty());
    assert_eq!(ring.pop(), None);

    ring.push(11)?;
    ring.push(22)?;
    ring.push(33)?;
    assert!(ring.is_full());
    assert_eq!(ring.push(44), Err(RingFull));

    assert_eq!(ring.pop(), Some(11));
    ring.push(44)?;
    assert_eq!(ring.pop(), Some(22));
    assert_eq!(ring.pop(), Some(33));
    assert_eq!(ring.pop(), Some(44));
    assert!(ring.is_empty());
    assert_eq!(ring.pop(), None);

    let mut zero = SpscRing::<u8, 0>::new();
    assert_eq!(zero.push(1), Err(RingFull));
    assert_eq!(zero.pop(), None);
    Ok(())
}

#[test]
fn g11_atomic_spsc_ten_million_dual_thread_zero_loss() -> Result<(), RingFull> {
    use sn_sys::AtomicSpscRing;

    let ring_small = AtomicSpscRing::<4>::new();
    assert_eq!(ring_small.capacity(), 4);
    assert!(ring_small.is_empty());
    assert_eq!(ring_small.try_pop(), None);
    ring_small.try_push(1)?;
    ring_small.try_push(2)?;
    ring_small.try_push(3)?;
    ring_small.try_push(4)?;
    assert!(ring_small.is_full());
    assert_eq!(ring_small.try_push(5), Err(RingFull));
    assert_eq!(ring_small.try_pop(), Some(1));
    ring_small.try_push(5)?;
    assert_eq!(ring_small.try_pop(), Some(2));
    assert_eq!(ring_small.try_pop(), Some(3));
    assert_eq!(ring_small.try_pop(), Some(4));
    assert_eq!(ring_small.try_pop(), Some(5));
    assert!(ring_small.is_empty());
    assert_eq!(ring_small.try_pop(), None);

    const TOTAL_OPS: u32 = 10_000_000;
    let ring = AtomicSpscRing::<256>::new();
    std::thread::scope(|scope| {
        let ring_ref = &ring;
        let producer = scope.spawn(move || {
            for val in 0..TOTAL_OPS {
                while ring_ref.try_push(val).is_err() {
                    core::hint::spin_loop();
                }
            }
        });
        let consumer = scope.spawn(move || {
            for expected in 0..TOTAL_OPS {
                let got = loop {
                    if let Some(v) = ring_ref.try_pop() {
                        break v;
                    }
                    core::hint::spin_loop();
                };
                assert_eq!(got, expected, "G11 SPSC ordering/loss mismatch");
            }
        });
        assert!(producer.join().is_ok(), "producer panicked");
        assert!(consumer.join().is_ok(), "consumer panicked");
    });
    assert!(ring.is_empty());
    Ok(())
}

fn hex_decode<const N: usize>(hex: &str) -> [u8; N] {
    let bytes = hex.as_bytes();
    assert_eq!(bytes.len(), N * 2);
    let mut out = [0u8; N];
    for (i, slot) in out.iter_mut().enumerate() {
        let hi = match bytes[i * 2] {
            b'0'..=b'9' => bytes[i * 2] - b'0',
            b'a'..=b'f' => bytes[i * 2] - b'a' + 10,
            b'A'..=b'F' => bytes[i * 2] - b'A' + 10,
            _ => panic!("invalid hex digit"),
        };
        let lo = match bytes[i * 2 + 1] {
            b'0'..=b'9' => bytes[i * 2 + 1] - b'0',
            b'a'..=b'f' => bytes[i * 2 + 1] - b'a' + 10,
            b'A'..=b'F' => bytes[i * 2 + 1] - b'A' + 10,
            _ => panic!("invalid hex digit"),
        };
        *slot = (hi << 4) | lo;
    }
    out
}

#[test]
fn sha512_matches_nist_fips_180_4_vectors() {
    let empty_expected = hex_decode::<SHA512_DIGEST_BYTES>(
        "cf83e1357eefb8bdf1542850d66d8007d620e4050b5715dc83f4a921d36ce9ce\
         47d0d13c5d85f2b0ff8318d2877eec2f63b931bd47417a81a538327af927da3e",
    );
    assert_eq!(sha512_digest(b""), empty_expected);

    let abc_expected = hex_decode::<SHA512_DIGEST_BYTES>(
        "ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a\
         2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f",
    );
    assert_eq!(sha512_digest(b"abc"), abc_expected);

    let long_msg = b"abcdefghbcdefghicdefghijdefghijkefghijklfghijklmghijklmnhijklmno\
                     ijklmnopjklmnopqklmnopqrlmnopqrsmnopqrstnopqrstu";
    let long_expected = hex_decode::<SHA512_DIGEST_BYTES>(
        "8e959b75dae313da8cf4f72814fc143f8f7779c6eb9f7fa17299aeadb6889018\
         501d289e4900f7e4331b99dec4b5433ac7d329eeb6dd26545e96e55b874be909",
    );
    assert_eq!(sha512_digest(long_msg), long_expected);
}

#[test]
fn hmac_and_hkdf_sha256_match_rfc4231_and_rfc5869_vectors() -> Result<(), CryptoError> {
    // RFC 4231 Test Case 1
    let key1 = [0x0bu8; 20];
    let expected1 =
        hex_decode::<32>("b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7");
    assert_eq!(hmac_sha256(&key1, b"Hi There"), expected1);

    // RFC 4231 Test Case 2 (Jefe)
    let expected2 =
        hex_decode::<32>("5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843");
    assert_eq!(
        hmac_sha256(b"Jefe", b"what do ya want for nothing?"),
        expected2
    );

    // RFC 5869 Test Case 1
    let ikm = [0x0bu8; 22];
    let salt = hex_decode::<13>("000102030405060708090a0b0c");
    let info = hex_decode::<10>("f0f1f2f3f4f5f6f7f8f9");
    let prk_expected =
        hex_decode::<32>("077709362c2e32df0ddc3f0dc47bba6390b6c73bb50f9c3122ec844ad7c2b3e5");
    let okm_expected = hex_decode::<42>(
        "3cb25f25faacd57a90434f64d0362f2a2d2d0a90cf1a5a4c5db02d56ecc4c5bf34007208d5b887185865",
    );
    let prk = hkdf_sha256_extract(&salt, &ikm);
    assert_eq!(prk, prk_expected);
    let mut okm = [0u8; 42];
    hkdf_sha256_expand(&prk, &info, &mut okm)?;
    assert_eq!(okm, okm_expected);

    // RFC 5869 Test Case 3 (empty salt, empty info)
    let prk3_expected =
        hex_decode::<32>("19ef24a32c717b167f33a91d6f648bdf96596776afdb6377ac434c1c293ccb04");
    let okm3_expected = hex_decode::<42>(
        "8da4e775a563c18f715f802a063c5a31b8a11f5c5ee1879ec3454e5f3c738d2d9d201395faa4b61a96c8",
    );
    let prk3 = hkdf_sha256_extract(&[], &ikm);
    assert_eq!(prk3, prk3_expected);
    let mut okm3 = [0u8; 42];
    hkdf_sha256_expand(&prk3, &[], &mut okm3)?;
    assert_eq!(okm3, okm3_expected);

    let mut oversized = vec![0u8; HKDF_SHA256_MAX_OUTPUT_BYTES + 1];
    assert_eq!(
        hkdf_sha256_expand(&prk, &info, &mut oversized),
        Err(CryptoError::BufferTooSmall)
    );
    Ok(())
}

#[test]
fn compsig_prehash_m_prime_matches_adr_0010_wire_framing() -> Result<(), CryptoError> {
    let msg = b"sharbh-pqc-vector";
    let ctx = b"srx-test-ctx";
    let r = [0x42u8; COMPSIG_RAND_BYTES];

    let mut expected_ph_input = Vec::with_capacity(r.len() + msg.len());
    expected_ph_input.extend_from_slice(&r);
    expected_ph_input.extend_from_slice(msg);
    let expected_ph = sha512_digest(&expected_ph_input);

    let mut out = [0u8; 256];
    let len = compsig_prehash_m_prime(msg, ctx, &r, &mut out)?;
    assert_eq!(len, 171);
    assert_eq!(&out[..32], &COMPOSITE_PREFIX);
    assert_eq!(&out[32..62], COMPSIG_MLDSA65_ED25519_LABEL.as_bytes());
    assert_eq!(out[62], ctx.len() as u8);
    assert_eq!(&out[63..75], ctx);
    assert_eq!(&out[75..107], &r);
    assert_eq!(&out[107..171], &expected_ph);

    assert_eq!(
        compsig_prehash_m_prime(msg, &[0u8; 256], &r, &mut [0u8; 512]),
        Err(CryptoError::InvalidDomainTag)
    );
    assert_eq!(
        compsig_prehash_m_prime(msg, ctx, &r, &mut [0u8; 170]),
        Err(CryptoError::BufferTooSmall)
    );
    Ok(())
}

#[test]
fn sha3_256_and_sha3_512_match_nist_fips_202_vectors() {
    let sha3_256_empty = hex_decode::<SHA3_256_DIGEST_BYTES>(
        "a7ffc6f8bf1ed76651c14756a061d662f580ff4de43b49fa82d80a4b80f8434a",
    );
    let sha3_256_abc = hex_decode::<SHA3_256_DIGEST_BYTES>(
        "3a985da74fe225b2045c172d6bd390bd855f086e3e9d525b46bfe24511431532",
    );
    let sha3_256_56 = hex_decode::<SHA3_256_DIGEST_BYTES>(
        "41c0dba2a9d6240849100376a8235e2c82e1b9998a999e21db32dd97496d3376",
    );
    assert_eq!(sha3_256_digest(b""), sha3_256_empty);
    assert_eq!(sha3_256_digest(b"abc"), sha3_256_abc);
    assert_eq!(
        sha3_256_digest(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
        sha3_256_56
    );

    // Streaming chunking matches one-shot across rate-1 (135), rate (136), and multi-block (200).
    for len in [135usize, 136usize, 200usize] {
        let mut msg = vec![0u8; len];
        for (i, slot) in msg.iter_mut().enumerate() {
            *slot = (i as u8).wrapping_mul(13).wrapping_add(5);
        }
        let expected = sha3_256_digest(&msg);
        let mut h = Sha3_256::new();
        h.update(&msg[..17]);
        h.update(&msg[17..65]);
        h.update(&msg[65..]);
        assert_eq!(h.finalize(), expected, "streaming mismatch for len={len}");
    }

    let sha3_512_empty = hex_decode::<SHA3_512_DIGEST_BYTES>(
        "a69f73cca23a9ac5c8b567dc185a756e97c982164fe25859e0d1dcc1475c80a6\
         15b2123af1f5f94c11e3e9402c3ac558f500199d95b6d3e301758586281dcd26",
    );
    let sha3_512_abc = hex_decode::<SHA3_512_DIGEST_BYTES>(
        "b751850b1a57168a5693cd924b6b096e08f621827444f70d884f5d0240d2712e\
         10e116e9192af3c91a7ec57647e3934057340b4cf408d5a56592f8274eec53f0",
    );
    assert_eq!(sha3_512_digest(b""), sha3_512_empty);
    assert_eq!(sha3_512_digest(b"abc"), sha3_512_abc);
}

#[test]
fn shake256_xof_and_xwing_combiner_match_fips_202_and_adr_0010() {
    let shake_empty_expected = hex_decode::<64>(
        "46b9dd2b0ba88d13233b3feb743eeb243fcd52ea62b81b82b50c27646ed5762f\
         d75dc4ddd8c0f200cb05019d67b592f6fc821c49479ab48640292eacb3b7c4be",
    );
    let shake_abc_expected = hex_decode::<64>(
        "483366601360a8771c6863080cc4114d8db44530f8f1e1ee4f94ea37e78b5739\
         d5a15bef186a5386c75744c0527e1faa9f8726e462a12a4feb06bd8801e751e4",
    );
    let mut out64 = [0u8; 64];
    shake256_xof(b"", &mut out64);
    assert_eq!(out64, shake_empty_expected);
    shake256_xof(b"abc", &mut out64);
    assert_eq!(out64, shake_abc_expected);

    // Multi-block streaming squeeze (200 B > 136 B rate) matches one-shot.
    let mut one_shot = [0u8; 200];
    shake256_xof(b"shulni-shake256-stream", &mut one_shot);
    let mut xof = Shake256::new();
    xof.update(b"shulni-");
    xof.update(b"shake256-stream");
    let mut reader = xof.finalize_xof();
    let mut streamed = [0u8; 200];
    reader.squeeze(&mut streamed[..7]);
    reader.squeeze(&mut streamed[7..137]);
    reader.squeeze(&mut streamed[137..200]);
    assert_eq!(streamed, one_shot);

    let ss_m = [0x11u8; XWING_SS_M_BYTES];
    let ss_x = [0x22u8; XWING_SS_X_BYTES];
    let ct_x = [0x33u8; XWING_CT_X_BYTES];
    let pk_x = [0x44u8; XWING_PK_X_BYTES];
    let mut raw = Vec::with_capacity(134);
    raw.extend_from_slice(&ss_m);
    raw.extend_from_slice(&ss_x);
    raw.extend_from_slice(&ct_x);
    raw.extend_from_slice(&pk_x);
    raw.extend_from_slice(&XWING_LABEL);
    let expected_combined = sha3_256_digest(&raw);
    let got = xwing_combine(&ss_m, &ss_x, &ct_x, &pk_x);
    assert_eq!(got, expected_combined);

    let mut flip_m = ss_m;
    flip_m[0] ^= 1;
    assert_ne!(xwing_combine(&flip_m, &ss_x, &ct_x, &pk_x), got);
    let mut flip_x = ss_x;
    flip_x[31] ^= 0x80;
    assert_ne!(xwing_combine(&ss_m, &flip_x, &ct_x, &pk_x), got);
    let mut flip_c = ct_x;
    flip_c[15] ^= 4;
    assert_ne!(xwing_combine(&ss_m, &ss_x, &flip_c, &pk_x), got);
    let mut flip_p = pk_x;
    flip_p[8] ^= 2;
    assert_ne!(xwing_combine(&ss_m, &ss_x, &ct_x, &flip_p), got);
}

#[test]
fn chacha20_poly1305_and_xchacha20_match_rfc8439_and_xchacha_draft_vectors()
-> Result<(), CryptoError> {
    // RFC 8439 §2.5.2 Poly1305 vector
    let poly_key =
        hex_decode::<32>("85d6be7857556d337f4452fe42d506a80103808afb0db2fd4abff6af4149f51b");
    let poly_expected = hex_decode::<16>("a8061dc1305136c6c22b8baf0c0127a9");
    assert_eq!(
        poly1305_mac(&poly_key, b"Cryptographic Forum Research Group"),
        poly_expected
    );

    // draft-irtf-cfrg-xchacha §2.2.1 HChaCha20 vector
    let h_key =
        hex_decode::<32>("000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f");
    let h_nonce = hex_decode::<16>("000000090000004a0000000031415927");
    let h_expected =
        hex_decode::<32>("82413b4227b27bfed30e42508a877d73a0f9e4d58a74a853c12ec41326d3ecdc");
    assert_eq!(hchacha20(&h_key, &h_nonce), h_expected);

    // RFC 8439 §2.8.2 ChaCha20-Poly1305 AEAD vector (114-byte Sunscreen plaintext)
    let plaintext = b"Ladies and Gentlemen of the class of '99: If I could offer you only one tip for the future, sunscreen would be it.";
    assert_eq!(plaintext.len(), 114);
    let rfc_key =
        hex_decode::<32>("808182838485868788898a8b8c8d8e8f909192939495969798999a9b9c9d9e9f");
    let rfc_nonce = hex_decode::<12>("070000004041424344454647");
    let aad = hex_decode::<12>("50515253c0c1c2c3c4c5c6c7");
    let mut sealed = [0u8; 114 + 16];
    let n = chacha20_poly1305_seal(&rfc_key, &rfc_nonce, &aad, plaintext, &mut sealed)?;
    assert_eq!(n, 130);
    assert_eq!(
        &sealed[..16],
        &hex_decode::<16>("d31a8d34648e60db7b86afbc53ef7ec2")
    );
    assert_eq!(
        &sealed[114..130],
        &hex_decode::<16>("1ae10b594f09e26a7e902ecbd0600691")
    );

    let mut opened = [0u8; 114];
    assert_eq!(
        chacha20_poly1305_open(&rfc_key, &rfc_nonce, &aad, &sealed, &mut opened)?,
        114
    );
    assert_eq!(&opened, plaintext);

    // Tamper checks verify constant-time rejection and zeroized output buffer.
    let mut bad_ct = sealed;
    bad_ct[10] ^= 0x01;
    assert_eq!(
        chacha20_poly1305_open(&rfc_key, &rfc_nonce, &aad, &bad_ct, &mut opened),
        Err(CryptoError::VerificationFailed)
    );
    assert_eq!(opened, [0u8; 114]);

    let mut bad_tag = sealed;
    bad_tag[129] ^= 0x80;
    opened.fill(0xEE);
    assert_eq!(
        chacha20_poly1305_open(&rfc_key, &rfc_nonce, &aad, &bad_tag, &mut opened),
        Err(CryptoError::VerificationFailed)
    );
    assert_eq!(opened, [0u8; 114]);

    let mut bad_aad = aad;
    bad_aad[0] ^= 0x01;
    assert_eq!(
        chacha20_poly1305_open(&rfc_key, &rfc_nonce, &bad_aad, &sealed, &mut opened),
        Err(CryptoError::VerificationFailed)
    );

    // draft-irtf-cfrg-xchacha §A.3.1 XChaCha20-Poly1305 vector
    let x_nonce =
        hex_decode::<XCHACHA20_NONCE_BYTES>("404142434445464748494a4b4c4d4e4f5051525354555657");
    let mut x_sealed = [0u8; 114 + XCHACHA20_TAG_BYTES];
    let xn = xchacha20_poly1305_seal(&rfc_key, &x_nonce, &aad, plaintext, &mut x_sealed)?;
    assert_eq!(xn, 130);
    assert_eq!(
        &x_sealed[..16],
        &hex_decode::<16>("bd6d179d3e83d43b9576579493c0e939")
    );
    assert_eq!(
        &x_sealed[114..130],
        &hex_decode::<16>("c0875924c1c7987947deafd8780acf49")
    );
    assert_eq!(
        xchacha20_poly1305_open(&rfc_key, &x_nonce, &aad, &x_sealed, &mut opened)?,
        114
    );
    assert_eq!(&opened, plaintext);
    Ok(())
}

#[test]
fn mcu_static_vault_enforces_sn_inv_01_envelopes_wrap_and_revocation() -> Result<(), CryptoError> {
    let mut vault = McuStaticVault::<8>::new(TargetProfile::McuRp2350, SiliconStepping::Rp2350A4);
    assert_eq!(vault.capacity(), 8);
    assert_eq!(vault.active_slots(), 0);
    assert_eq!(
        vault.generate_aead_key().err(),
        Some(CryptoError::EntropyFault)
    );

    let mut samples = [0u8; STARTUP_HEALTH_SAMPLES];
    for (i, slot) in samples.iter_mut().enumerate() {
        *slot = (i as u8).wrapping_mul(41).wrapping_add(7);
    }
    vault.entropy_mut().feed_raw_slice(&samples)?;

    let key = vault.generate_aead_key()?;
    let seed = vault.generate_seed32()?;
    let aad = Aad::new(b"srx-vault-aad");
    let msg = b"rp2350-secret-payload";

    // Consecutive seals draw distinct internal nonces and reject MCU-banned suites.
    let mut ct1 = [0u8; 256];
    let mut ct2 = [0u8; 256];
    let n1 = vault.seal(CryptoSuite::XChaCha20Poly1305, &key, aad, msg, &mut ct1)?;
    let n2 = vault.seal(CryptoSuite::XChaCha20Poly1305, &key, aad, msg, &mut ct2)?;
    assert_eq!(n1, n2);
    assert_eq!(n1, XCHACHA20_NONCE_BYTES + msg.len() + XCHACHA20_TAG_BYTES);
    assert_ne!(&ct1[..XCHACHA20_NONCE_BYTES], &ct2[..XCHACHA20_NONCE_BYTES]);
    assert_eq!(
        vault.seal(CryptoSuite::Aes256GcmSivHostOnly, &key, aad, msg, &mut ct1),
        Err(CryptoError::McuSuiteForbidden)
    );
    let mut pt = [0u8; 64];
    assert_eq!(
        vault.open(
            CryptoSuite::XChaCha20Poly1305,
            &key,
            aad,
            &ct1[..n1],
            &mut pt
        )?,
        msg.len()
    );
    assert_eq!(&pt[..msg.len()], msg);

    // Envelope v1 binds header + AAD under Poly1305.
    let mut env = [0u8; 256];
    let en = vault.seal_envelope(CryptoSuite::XChaCha20Poly1305, 77, &key, aad, msg, &mut env)?;
    assert_eq!(en, PQC_ENVELOPE_HEADER_BYTES + n1);
    let (hdr, plen) = vault.open_envelope(&key, aad, &env[..en], &mut pt)?;
    assert_eq!(hdr.key_id, 77);
    assert_eq!(plen, msg.len());
    assert_eq!(&pt[..plen], msg);

    let mut bad_hdr = env;
    bad_hdr[8] ^= 1;
    assert_eq!(
        vault.open_envelope(&key, aad, &bad_hdr[..en], &mut pt),
        Err(CryptoError::VerificationFailed)
    );

    // Wrap/unwrap round-trips a Seed32 strictly inside vault slots.
    let mut wrapped = [0u8; XCHACHA20_NONCE_BYTES + 32 + XCHACHA20_TAG_BYTES];
    let wn = vault.wrap_seed(
        CryptoSuite::XChaCha20Poly1305,
        &key,
        aad,
        &seed,
        &mut wrapped,
    )?;
    assert_eq!(wn, 72);
    let seed2 = vault.unwrap_seed(CryptoSuite::XChaCha20Poly1305, &key, aad, &wrapped)?;
    assert_eq!(
        vault
            .unwrap_seed(
                CryptoSuite::XChaCha20Poly1305,
                &key,
                Aad::new(b"wrong-aad"),
                &wrapped
            )
            .err(),
        Some(CryptoError::VerificationFailed)
    );

    // Constant-time equality over X-Wing shared secrets.
    let ss1 = xwing_combine(&[1; 32], &[2; 32], &[3; 32], &[4; 32]);
    let ss2 = xwing_combine(&[9; 32], &[2; 32], &[3; 32], &[4; 32]);
    let h1 = vault.import_shared_secret(&ss1)?;
    let h1b = vault.import_shared_secret(&ss1)?;
    let h2 = vault.import_shared_secret(&ss2)?;
    assert!(vault.ct_eq_shared(&h1, &h1b)?);
    assert!(!vault.ct_eq_shared(&h1, &h2)?);

    // Fill vault to cap and verify VaultExhausted.
    let _f1 = vault.generate_seed32()?;
    let _f2 = vault.generate_seed32()?;
    assert_eq!(vault.active_slots(), 8);
    assert_eq!(
        vault.generate_seed32().err(),
        Some(CryptoError::VaultExhausted)
    );

    // Revoking advances generation so stale handles fail closed after slot reuse.
    let old_idx = key.index();
    let old_gen = key.generation();
    vault.revoke_aead_key(key)?;
    let stale: Secret<_> =
        Secret::from_slab_handle(old_idx, old_gen).ok_or(CryptoError::InvalidHandle)?;
    let _reused = vault.generate_aead_key()?;
    assert_eq!(
        vault.seal(CryptoSuite::XChaCha20Poly1305, &stale, aad, msg, &mut ct1),
        Err(CryptoError::InvalidHandle)
    );
    vault.revoke_seed32(seed)?;
    vault.revoke_seed32(seed2)?;
    vault.revoke_shared_secret(h1)?;
    vault.revoke_shared_secret(h1b)?;
    vault.revoke_shared_secret(h2)?;
    Ok(())
}

#[test]
fn x25519_matches_rfc7748_vectors_and_rejects_low_order_points() -> Result<(), CryptoError> {
    // RFC 7748 §5.2 test vector 1
    let s1 = hex_decode::<32>("a546e36bf0527c9d3b16154b82465edd62144c0ac1fc5a18506a2244ba449ac4");
    let u1 = hex_decode::<32>("e6db6867583030db3594c1a424b15f7c726624ec26b3353b10a903a6d0ab1c4c");
    let e1 = hex_decode::<32>("c3da55379de9c6908e94ea4df28d084f32eccf03491c71f754b4075577a28552");
    assert_eq!(x25519(&s1, &u1), e1);

    // RFC 7748 §5.2 test vector 2
    let s2 = hex_decode::<32>("4b66e9d4d1b4673c5ad22691957d6af5c11b6421e0ea01d42ca4169e7918ba0d");
    let u2 = hex_decode::<32>("e5210f12786811d3f4b7959d0538ae2c31dbe7106fc03c3efc4cd549c715a493");
    let e2 = hex_decode::<32>("95cbde9476e8907d7aade45cb4b873f88b595a68799fa152e6f8f7647aac7957");
    assert_eq!(x25519(&s2, &u2), e2);

    // RFC 7748 §5.2 iterated test (1 and 1,000 iterations)
    let mut k = X25519_BASEPOINT;
    let mut u = X25519_BASEPOINT;
    for iter in 1..=1000usize {
        let next = x25519(&k, &u);
        u = k;
        k = next;
        if iter == 1 {
            assert_eq!(
                k,
                hex_decode::<32>(
                    "422c8e7a6227d7bca1350b3e2bb7279f7897b87bb6854b783c60e80311ae3079"
                )
            );
        }
    }
    assert_eq!(
        k,
        hex_decode::<32>("684cf59ba83309552800ef566f2f4d3c1c3887c49360e3875f2eb94d99532c51")
    );

    // RFC 7748 §6.1 Alice and Bob DH
    let a = hex_decode::<32>("77076d0a7318a57d3c16c17251b26645df4c2f87ebc0992ab177fba51db92c2a");
    let b = hex_decode::<32>("5dab087e624a8a4b79e17f8b83800ee66f3bb1292618b6fd1c2f8b27ff88e0eb");
    let pk_a = x25519_basepoint(&a);
    let pk_b = x25519_basepoint(&b);
    assert_eq!(
        pk_a,
        hex_decode::<32>("8520f0098930a754748b7ddcb43ef75a0dbf3a0d26381af4eba4a98eaa9b4e6a")
    );
    assert_eq!(
        pk_b,
        hex_decode::<32>("de9edb7d7b7dc1b4d35b61c2ece435373f8343c85b78674dadfc7e146f882b4f")
    );
    let shared_ab = x25519_checked(&a, &pk_b)?;
    let shared_ba = x25519_checked(&b, &pk_a)?;
    let expected_k =
        hex_decode::<32>("4a5d9d5ba4ce2de1728e3bf480350f25e07e21c947d19e3376f09b3c1e161742");
    assert_eq!(shared_ab, expected_k);
    assert_eq!(shared_ba, expected_k);

    // Low-order points rejected in constant time.
    let low_zero = [0u8; 32];
    let mut low_one = [0u8; 32];
    low_one[0] = 1;
    assert_eq!(
        x25519_checked(&a, &low_zero),
        Err(CryptoError::VerificationFailed)
    );
    assert_eq!(
        x25519_checked(&a, &low_one),
        Err(CryptoError::VerificationFailed)
    );
    Ok(())
}

#[test]
fn vault_xwing_kem_hkdf_to_xchacha_envelope_end_to_end() -> Result<(), CryptoError> {
    let mut alice = McuStaticVault::<16>::new(TargetProfile::McuRp2350, SiliconStepping::Rp2350A4);
    let mut bob = McuStaticVault::<16>::new(TargetProfile::McuRp2350, SiliconStepping::Rp2350A4);

    let mut samples_a = [0u8; STARTUP_HEALTH_SAMPLES];
    let mut samples_b = [0u8; STARTUP_HEALTH_SAMPLES];
    for i in 0..STARTUP_HEALTH_SAMPLES {
        samples_a[i] = (i as u8).wrapping_mul(29).wrapping_add(3);
        samples_b[i] = (i as u8).wrapping_mul(53).wrapping_add(17);
    }
    alice.entropy_mut().feed_raw_slice(&samples_a)?;
    bob.entropy_mut().feed_raw_slice(&samples_b)?;

    let (bob_pk, bob_sk) = bob.generate_x25519_keypair()?;
    let mlkem_ss = [0xA7u8; 32];
    let (ct_x, alice_ss) = alice.xwing_encap_x25519_combine(&mlkem_ss, &bob_pk)?;
    let bob_ss = bob.xwing_decap_x25519_combine(&mlkem_ss, &bob_sk, &ct_x, &bob_pk)?;

    let salt = b"srx-xwing-salt-v1";
    let info = b"srx-aead-key-v1";
    let alice_key = alice.derive_aead_key_from_shared(&alice_ss, salt, info)?;
    let bob_key = bob.derive_aead_key_from_shared(&bob_ss, salt, info)?;

    let aad = Aad::new(b"xwing-session-42");
    let msg = b"shulni-hybrid-pqc-envelope-payload";
    let mut envelope = [0u8; 256];
    let elen = alice.seal_envelope(
        CryptoSuite::XChaCha20Poly1305,
        42,
        &alice_key,
        aad,
        msg,
        &mut envelope,
    )?;

    let mut plain = [0u8; 128];
    let (hdr, plen) = bob.open_envelope(&bob_key, aad, &envelope[..elen], &mut plain)?;
    assert_eq!(hdr.key_id, 42);
    assert_eq!(plen, msg.len());
    assert_eq!(&plain[..plen], msg);

    // Mismatched ML-KEM shared secret fails closed.
    let wrong_ss = bob.xwing_decap_x25519_combine(&[0x55u8; 32], &bob_sk, &ct_x, &bob_pk)?;
    let wrong_key = bob.derive_aead_key_from_shared(&wrong_ss, salt, info)?;
    assert_eq!(
        bob.open_envelope(&wrong_key, aad, &envelope[..elen], &mut plain),
        Err(CryptoError::VerificationFailed)
    );

    // Low-order peer point fails closed in encap and decap.
    assert_eq!(
        alice
            .xwing_encap_x25519_combine(&mlkem_ss, &[0u8; 32])
            .err(),
        Some(CryptoError::VerificationFailed)
    );
    assert_eq!(
        bob.xwing_decap_x25519_combine(&mlkem_ss, &bob_sk, &[0u8; 32], &bob_pk)
            .err(),
        Some(CryptoError::VerificationFailed)
    );

    // Revoking bob_sk invalidates stale handle.
    let old_idx = bob_sk.index();
    let old_gen = bob_sk.generation();
    bob.revoke_kem_decap_key(bob_sk)?;
    let stale_sk: Secret<_> =
        Secret::from_slab_handle(old_idx, old_gen).ok_or(CryptoError::InvalidHandle)?;
    assert_eq!(
        bob.x25519_dh(&stale_sk, &bob_pk).err(),
        Some(CryptoError::InvalidHandle)
    );
    Ok(())
}

#[test]
fn ed25519_matches_rfc8032_vectors_and_rejects_malleability() -> Result<(), CryptoError> {
    let sha_abc = sha512_digest(b"abc");
    let cases: [(&str, &[u8], &str, &str); 4] = [
        (
            "9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60",
            b"",
            "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a",
            "e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e06522490155\
             5fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b",
        ),
        (
            "4ccd089b28ff96da9db6c346ec114e0f5b8a319f35aba624da8cf6ed4fb8a6fb",
            &[0x72],
            "3d4017c3e843895a92b70aa74d1b7ebc9c982ccf2ec4968cc0cd55f12af4660c",
            "92a009a9f0d4cab8720e820b5f642540a2b27b5416503f8fb3762223ebdb69da\
             085ac1e43e15996e458f3613d0f11d8c387b2eaeb4302aeeb00d291612bb0c00",
        ),
        (
            "c5aa8df43f9f837bedb7442f31dcb7b166d38535076f094b85ce3a2e0b4458f7",
            &[0xaf, 0x82],
            "fc51cd8e6218a1a38da47ed00230f0580816ed13ba3303ac5deb911548908025",
            "6291d657deec24024827e69c3abe01a30ce548a284743a445e3680d7db5ac3ac\
             18ff9b538d16f290ae67f760984dc6594a7c15e9716ed28dc027beceea1ec40a",
        ),
        (
            "833fe62409237b9d62ec77587520911e9a759cec1d19755b7da901b96dca3d42",
            &sha_abc,
            "ec172b93ad5e563bf4932c70e1245034c35467ef2efd4d64ebf819683467e2bf",
            "dc2a4459e7369633a52b1bf277839a00201009a3efbf3ecb69bea2186c26b58\
             909351fc9ac90b3ecfdfbc7c66431e0303dca179c138ac17ad9bef1177331a704",
        ),
    ];

    for (seed_hex, msg, pk_hex, sig_hex) in cases {
        let seed = hex_decode::<ED25519_SEED_BYTES>(seed_hex);
        let expected_pk = hex_decode::<ED25519_PUBLIC_KEY_BYTES>(pk_hex);
        let expected_sig = hex_decode::<ED25519_SIGNATURE_BYTES>(sig_hex);
        assert_eq!(ed25519_public_key(&seed), expected_pk);
        assert_eq!(ed25519_sign(&seed, msg), expected_sig);
        ed25519_verify(&expected_pk, msg, &expected_sig)?;
    }

    // Tampered message, R, S, and wrong public key must fail closed.
    let pk1 = hex_decode::<ED25519_PUBLIC_KEY_BYTES>(cases[0].2);
    let pk2 = hex_decode::<ED25519_PUBLIC_KEY_BYTES>(cases[1].2);
    let sig1 = hex_decode::<ED25519_SIGNATURE_BYTES>(cases[0].3);
    assert_eq!(
        ed25519_verify(&pk1, b"x", &sig1),
        Err(CryptoError::VerificationFailed)
    );
    let mut bad_r = sig1;
    bad_r[0] ^= 0x01;
    assert_eq!(
        ed25519_verify(&pk1, b"", &bad_r),
        Err(CryptoError::VerificationFailed)
    );
    let mut bad_s = sig1;
    bad_s[32] ^= 0x01;
    assert_eq!(
        ed25519_verify(&pk1, b"", &bad_s),
        Err(CryptoError::VerificationFailed)
    );
    assert_eq!(
        ed25519_verify(&pk2, b"", &sig1),
        Err(CryptoError::VerificationFailed)
    );

    // Malleable signature (S + L) must be rejected.
    let scalar_l: [u64; 4] = [
        0x5812_631a_5cf5_d3ed,
        0x14de_f9de_a2f7_9cd6,
        0x0000_0000_0000_0000,
        0x1000_0000_0000_0000,
    ];
    let mut malleable = sig1;
    let mut carry = 0u128;
    for (i, l_limb) in scalar_l.iter().enumerate() {
        let off = 32 + i * 8;
        let s_limb = u64::from_le_bytes([
            malleable[off],
            malleable[off + 1],
            malleable[off + 2],
            malleable[off + 3],
            malleable[off + 4],
            malleable[off + 5],
            malleable[off + 6],
            malleable[off + 7],
        ]);
        let sum = u128::from(s_limb) + u128::from(*l_limb) + carry;
        malleable[off..off + 8].copy_from_slice(&(sum as u64).to_le_bytes());
        carry = sum >> 64;
    }
    assert_eq!(
        ed25519_verify(&pk1, b"", &malleable),
        Err(CryptoError::VerificationFailed)
    );

    // Non-canonical public key y = p must be rejected.
    let mut non_canon_y = [0xFFu8; 32];
    non_canon_y[0] = 0xED;
    non_canon_y[31] = 0x7F;
    assert_eq!(
        ed25519_verify(&non_canon_y, b"", &sig1),
        Err(CryptoError::VerificationFailed)
    );

    // Non-canonical x = 0 with x_sign = 1 (y = 1 | 2^255) must be rejected.
    let mut neg_zero_x = [0u8; 32];
    neg_zero_x[0] = 0x01;
    neg_zero_x[31] = 0x80;
    assert_eq!(
        ed25519_verify(&neg_zero_x, b"", &sig1),
        Err(CryptoError::VerificationFailed)
    );
    Ok(())
}

#[test]
fn vault_ed25519_and_compsig_prehash_signing_end_to_end() -> Result<(), CryptoError> {
    let mut vault = McuStaticVault::<8>::new(TargetProfile::McuRp2350, SiliconStepping::Rp2350A4);
    let mut samples = [0u8; STARTUP_HEALTH_SAMPLES];
    for (i, slot) in samples.iter_mut().enumerate() {
        *slot = (i as u8).wrapping_mul(31).wrapping_add(13);
    }
    vault.entropy_mut().feed_raw_slice(&samples)?;

    let (vk, sk) = vault.generate_ed25519_keypair()?;
    let msg = b"shulni-compsig-ed25519-payload";

    // Plain Ed25519 vault signing round-trip.
    let plain_sig = vault.sign_ed25519(&sk, msg)?;
    ed25519_verify(&vk, msg, &plain_sig)?;

    // Hybrid COMPSIG classical leg draws distinct conditioned randomizers.
    let ctx = DomainTag::new("srx-compsig-v1")?;
    let (r1, sig1) =
        vault.sign_compsig_ed25519_leg(CryptoSuite::MlDsa65Ed25519Sha512, &sk, ctx, msg)?;
    let (r2, sig2) =
        vault.sign_compsig_ed25519_leg(CryptoSuite::MlDsa65Ed25519Sha512, &sk, ctx, msg)?;
    assert_ne!(r1, r2);
    assert_ne!(sig1, sig2);

    vault.verify_compsig_ed25519_leg(
        CryptoSuite::MlDsa65Ed25519Sha512,
        &vk,
        ctx,
        &r1,
        msg,
        &sig1,
    )?;
    vault.verify_compsig_ed25519_leg(
        CryptoSuite::MlDsa65Ed25519Sha512,
        &vk,
        ctx,
        &r2,
        msg,
        &sig2,
    )?;
    ed25519_verify_compsig_leg(&vk, ctx, &r1, msg, &sig1)?;

    // Wrong context, wrong randomizer, tampered message, and tampered signature fail closed.
    let wrong_ctx = DomainTag::new("srx-compsig-v2")?;
    assert_eq!(
        vault.verify_compsig_ed25519_leg(
            CryptoSuite::MlDsa65Ed25519Sha512,
            &vk,
            wrong_ctx,
            &r1,
            msg,
            &sig1
        ),
        Err(CryptoError::VerificationFailed)
    );
    assert_eq!(
        vault.verify_compsig_ed25519_leg(
            CryptoSuite::MlDsa65Ed25519Sha512,
            &vk,
            ctx,
            &r2,
            msg,
            &sig1
        ),
        Err(CryptoError::VerificationFailed)
    );
    assert_eq!(
        vault.verify_compsig_ed25519_leg(
            CryptoSuite::MlDsa65Ed25519Sha512,
            &vk,
            ctx,
            &r1,
            b"tampered",
            &sig1
        ),
        Err(CryptoError::VerificationFailed)
    );
    let mut bad_sig = sig1;
    bad_sig[63] ^= 0x01;
    assert_eq!(
        vault.verify_compsig_ed25519_leg(
            CryptoSuite::MlDsa65Ed25519Sha512,
            &vk,
            ctx,
            &r1,
            msg,
            &bad_sig
        ),
        Err(CryptoError::VerificationFailed)
    );

    // Suite enforcement: verify-only and wrong suites rejected.
    assert_eq!(
        vault
            .sign_compsig_ed25519_leg(CryptoSuite::SlhDsaVerifyOnly, &sk, ctx, msg)
            .err(),
        Some(CryptoError::McuSuiteForbidden)
    );
    assert_eq!(
        vault
            .sign_compsig_ed25519_leg(CryptoSuite::XChaCha20Poly1305, &sk, ctx, msg)
            .err(),
        Some(CryptoError::DowngradeRejected)
    );

    // Revoking advances generation so stale SignKey handles fail closed.
    let old_idx = sk.index();
    let old_gen = sk.generation();
    vault.revoke_sign_key(sk)?;
    let stale_sk: Secret<_> =
        Secret::from_slab_handle(old_idx, old_gen).ok_or(CryptoError::InvalidHandle)?;
    assert_eq!(
        vault.sign_ed25519(&stale_sk, msg).err(),
        Some(CryptoError::InvalidHandle)
    );
    assert_eq!(
        vault
            .sign_compsig_ed25519_leg(CryptoSuite::MlDsa65Ed25519Sha512, &stale_sk, ctx, msg)
            .err(),
        Some(CryptoError::InvalidHandle)
    );
    Ok(())
}

#[test]
fn shake128_and_mlkem768_match_nist_fips202_and_acvp_fips203_vectors() -> Result<(), CryptoError> {
    // FIPS 202 SHAKE128 vectors (64-byte output)
    let shake128_empty = hex_decode::<64>(
        "7f9c2ba4e88f827d616045507605853ed73b8093f6efbc88eb1a6eacfa66ef26\
         3cb1eea988004b93103cfb0aeefd2a686e01fa4a58e8a3639ca8a1e3f9ae57e2",
    );
    let shake128_abc = hex_decode::<64>(
        "5881092dd818bf5cf8a3ddb793fbcba74097d5c526a6d35f97b83351940f2cc8\
         44c50af32acd3f2cdd066568706f509bc1bdde58295dae3f891a9a0fca578378",
    );
    let mut out64 = [0u8; 64];
    shake128_xof(b"", &mut out64);
    assert_eq!(out64, shake128_empty);
    shake128_xof(b"abc", &mut out64);
    assert_eq!(out64, shake128_abc);

    // Multi-block streaming squeeze (200 B > 168 B rate) matches one-shot.
    let mut one_shot = [0u8; 200];
    shake128_xof(b"shulni-shake128-stream", &mut one_shot);
    let mut xof = Shake128::new();
    xof.update(b"shulni-");
    xof.update(b"shake128-stream");
    let mut reader = xof.finalize_xof();
    let mut streamed = [0u8; 200];
    reader.squeeze(&mut streamed[..13]);
    reader.squeeze(&mut streamed[13..170]);
    reader.squeeze(&mut streamed[170..200]);
    assert_eq!(streamed, one_shot);

    // Official NIST ACVP FIPS 203 ML-KEM-768 KeyGen vectors (tc_id 26 and 27).
    let d26 = hex_decode::<32>("662f991d44c84d2580dd89393968ec2ddd33b905195c3596ec5293cd714f78cb");
    let z26 = hex_decode::<32>("c843f5583d31b7593c28859da3a127764d124352b6a7cc5b87d74ffc22894e05");
    let mut seed26 = [0u8; MLKEM768_SEED_BYTES];
    seed26[..32].copy_from_slice(&d26);
    seed26[32..].copy_from_slice(&z26);
    let (ek26, dk26) = mlkem768_keygen_deterministic(&seed26);
    assert_eq!(
        sha3_256_digest(&ek26),
        hex_decode::<32>("fc9cb40f71a8c3d42287012fa224bba234ce4ca619b72a9a5641e610ebb871e5")
    );
    assert_eq!(
        sha3_256_digest(&dk26),
        hex_decode::<32>("9a9ad7b1d349aebd64272a4a9a7deca30d83b4be65ce0468f87295025bfb4def")
    );

    let d27 = hex_decode::<32>("114f6e375c8201cc037e3ce2d216cf42f6a7735c4658375fe5ac3c697d487073");
    let z27 = hex_decode::<32>("2c8bf6441a8488118b48fe0c8ec4bd4cd0d10f69642d41089488bbe5948d1402");
    let mut seed27 = [0u8; MLKEM768_SEED_BYTES];
    seed27[..32].copy_from_slice(&d27);
    seed27[32..].copy_from_slice(&z27);
    let (ek27, dk27) = mlkem768_keygen_deterministic(&seed27);
    assert_eq!(
        sha3_256_digest(&ek27),
        hex_decode::<32>("6bc5f350636641e895ddf9f34702762571dd6800d1020560b2a27eebce3d7c86")
    );
    assert_eq!(
        sha3_256_digest(&dk27),
        hex_decode::<32>("94b3cdf50be7f0ad62b8ab57cc9b821f622ecd187c0799f3f4e8acb29f934cac")
    );

    // Deterministic smoke round-trip + implicit rejection check.
    let mut seed = [0u8; MLKEM768_SEED_BYTES];
    for (i, slot) in seed.iter_mut().enumerate() {
        *slot = i as u8;
    }
    let mut m = [0u8; MLKEM768_ENCAP_SEED_BYTES];
    for (i, slot) in m.iter_mut().enumerate() {
        *slot = (0x40 + i) as u8;
    }
    let (ek, dk) = mlkem768_keygen_deterministic(&seed);
    assert!(mlkem768_validate_ek(&ek));
    let (ct, ss_enc) = mlkem768_encapsulate_deterministic(&ek, &m)?;
    let ss_dec = mlkem768_decapsulate(&dk, &ct);
    let expected_ss = hex_decode::<MLKEM768_SS_BYTES>(
        "9cddd089ffe70e3996e76f7c8d06746df34d07e8657bc0fcf2bb0e1c3084aea1",
    );
    assert_eq!(ss_enc, expected_ss);
    assert_eq!(ss_dec, expected_ss);

    let mut bad_ct = ct;
    bad_ct[0] ^= 0x01;
    let ss_rej = mlkem768_decapsulate(&dk, &bad_ct);
    let expected_rej = hex_decode::<MLKEM768_SS_BYTES>(
        "dcfc80c6db46ff7028e3a4398651c063ae7a42c107a6dc8cb07141861698ab92",
    );
    assert_eq!(ss_rej, expected_rej);

    // Non-canonical encapsulation key (coefficient 0x0FFF >= 3329) fails closed.
    let mut bad_ek: [u8; MLKEM768_EK_BYTES] = ek;
    bad_ek[0] = 0xFF;
    bad_ek[1] = 0x0F;
    assert!(!mlkem768_validate_ek(&bad_ek));
    assert_eq!(
        mlkem768_encapsulate_deterministic(&bad_ek, &m),
        Err(CryptoError::VerificationFailed)
    );
    Ok(())
}

#[test]
fn full_xwing_mlkem768_x25519_vault_to_xchacha_envelope_end_to_end() -> Result<(), CryptoError> {
    let mut alice = McuStaticVault::<16>::new(TargetProfile::McuRp2350, SiliconStepping::Rp2350A4);
    let mut bob = McuStaticVault::<16>::new(TargetProfile::McuRp2350, SiliconStepping::Rp2350A4);

    let mut samples_a = [0u8; STARTUP_HEALTH_SAMPLES];
    let mut samples_b = [0u8; STARTUP_HEALTH_SAMPLES];
    for i in 0..STARTUP_HEALTH_SAMPLES {
        samples_a[i] = (i as u8).wrapping_mul(19).wrapping_add(5);
        samples_b[i] = (i as u8).wrapping_mul(43).wrapping_add(23);
    }
    alice.entropy_mut().feed_raw_slice(&samples_a)?;
    bob.entropy_mut().feed_raw_slice(&samples_b)?;

    let (bob_pk, bob_sk) = bob.generate_xwing_keypair()?;
    assert_eq!(bob_pk.len(), XWING_PK_BYTES);
    let (ct, alice_ss) = alice.xwing_encapsulate(&bob_pk)?;
    assert_eq!(ct.len(), XWING_CT_BYTES);
    let bob_ss = bob.xwing_decapsulate(&bob_sk, &ct)?;

    let salt = b"srx-full-xwing-salt-v1";
    let info = b"srx-full-xwing-aead-v1";
    let alice_key = alice.derive_aead_key_from_shared(&alice_ss, salt, info)?;
    let bob_key = bob.derive_aead_key_from_shared(&bob_ss, salt, info)?;

    let aad = Aad::new(b"xwing-full-99");
    let msg = b"pure-no-std-mlkem768-plus-x25519-xwing-envelope";
    let mut env = [0u8; 256];
    let elen = alice.seal_envelope(
        CryptoSuite::XChaCha20Poly1305,
        99,
        &alice_key,
        aad,
        msg,
        &mut env,
    )?;

    let mut plain = [0u8; 128];
    let (hdr, plen) = bob.open_envelope(&bob_key, aad, &env[..elen], &mut plain)?;
    assert_eq!(hdr.key_id, 99);
    assert_eq!(plen, msg.len());
    assert_eq!(&plain[..plen], msg);

    // Tampering either the ML-KEM-768 leg or the X25519 leg fails closed.
    let mut bad_mlkem = ct;
    bad_mlkem[0] ^= 0x01;
    let bad_ss_m = bob.xwing_decapsulate(&bob_sk, &bad_mlkem)?;
    let bad_key_m = bob.derive_aead_key_from_shared(&bad_ss_m, salt, info)?;
    assert_eq!(
        bob.open_envelope(&bad_key_m, aad, &env[..elen], &mut plain),
        Err(CryptoError::VerificationFailed)
    );

    let mut bad_x = ct;
    bad_x[1088] ^= 0x01;
    let bad_ss_x = bob.xwing_decapsulate(&bob_sk, &bad_x)?;
    let bad_key_x = bob.derive_aead_key_from_shared(&bad_ss_x, salt, info)?;
    assert_eq!(
        bob.open_envelope(&bad_key_x, aad, &env[..elen], &mut plain),
        Err(CryptoError::VerificationFailed)
    );

    // Domain separation: XWingSeed handle cannot be used as X25519 KemDecapKey.
    assert_eq!(
        bob.x25519_dh(&bob_sk, &X25519_BASEPOINT).err(),
        Some(CryptoError::InvalidHandle)
    );

    // Revocation invalidates stale handle.
    let old_idx = bob_sk.index();
    let old_gen = bob_sk.generation();
    bob.revoke_xwing_key(bob_sk)?;
    let stale: Secret<_> =
        Secret::from_slab_handle(old_idx, old_gen).ok_or(CryptoError::InvalidHandle)?;
    assert_eq!(
        bob.xwing_decapsulate(&stale, &ct).err(),
        Some(CryptoError::InvalidHandle)
    );
    Ok(())
}

#[test]
fn mldsa65_matches_nist_acvp_keygen_and_sign_verify() -> Result<(), CryptoError> {
    // Official NIST ACVP FIPS 204 ML-DSA-65 KeyGen tc_id 26 & 27.
    let seed26 = hex_decode::<MLDSA65_SEED_BYTES>(
        "89fa68c4fb91ef4b99881feec9c101b9b58387d20ac49067fcd0948ee63abdf7",
    );
    let (vk26, sk26) = mldsa65_keygen_deterministic(&seed26);
    assert_eq!(
        sha3_256_digest(&vk26),
        hex_decode::<SHA3_256_DIGEST_BYTES>(
            "d353e49a2d72452586aa17f6fb6d1679ba77baf1d8dd7664f619725674f97bb2"
        )
    );
    assert_eq!(
        sha3_256_digest(&sk26),
        hex_decode::<SHA3_256_DIGEST_BYTES>(
            "01b0c5a73f46a76a7e0a606647804ed74d7a89c2f75b50c328a5b45a5c5136a1"
        )
    );

    let seed27 = hex_decode::<MLDSA65_SEED_BYTES>(
        "27ccee12fe2bd8bb77367ecd5c81f479c095a190508fb17df51d0b1cb5454772",
    );
    let (vk27, sk27) = mldsa65_keygen_deterministic(&seed27);
    assert_eq!(
        sha3_256_digest(&vk27),
        hex_decode::<SHA3_256_DIGEST_BYTES>(
            "cf1bc0af78b394dac4856d026e824e7fb72dfb0464073b858b66456e34edd5c5"
        )
    );
    assert_eq!(
        sha3_256_digest(&sk27),
        hex_decode::<SHA3_256_DIGEST_BYTES>(
            "e0b47c3f90d4c4d99c9073412923e26a630ba09fa1b8a1b48c9eea3a91544b13"
        )
    );

    // Deterministic (rnd = 0, kappa = 20) and hedged (rnd = 0..32, kappa = 10) FIPS 204 signing.
    let msg = b"shulni-fips204";
    let ctx = b"srx-acvp";
    let rnd_zero = [0u8; MLDSA65_RND_BYTES];
    let sig_det = mldsa65_sign_deterministic(&sk26, msg, ctx, &rnd_zero)?;
    assert_eq!(sig_det.len(), MLDSA65_SIG_BYTES);
    assert_eq!(
        sha3_256_digest(&sig_det),
        hex_decode::<SHA3_256_DIGEST_BYTES>(
            "1a8acbed5508ba7865e2a98def72c781e202199466077628c9a4ecb12f9e6cd4"
        )
    );
    mldsa65_verify(&vk26, msg, ctx, &sig_det)?;

    let mut rnd_hedged = [0u8; MLDSA65_RND_BYTES];
    for (i, b) in rnd_hedged.iter_mut().enumerate() {
        *b = i as u8;
    }
    let sig_hdg = mldsa65_sign_deterministic(&sk26, msg, ctx, &rnd_hedged)?;
    assert_eq!(
        sha3_256_digest(&sig_hdg),
        hex_decode::<SHA3_256_DIGEST_BYTES>(
            "1e8c1edb9ab870603eeb13cc45bc0f7f6b78f04801a5b54ba4247cb8ddf7d515"
        )
    );
    mldsa65_verify(&vk26, msg, ctx, &sig_hdg)?;

    // Reject wrong message, wrong context, oversized context, and tampered signature parts.
    assert_eq!(
        mldsa65_verify(&vk26, b"tampered", ctx, &sig_det),
        Err(CryptoError::VerificationFailed)
    );
    assert_eq!(
        mldsa65_verify(&vk26, msg, b"other", &sig_det),
        Err(CryptoError::VerificationFailed)
    );
    assert_eq!(
        mldsa65_sign_deterministic(&sk26, msg, &[0u8; 256], &rnd_zero),
        Err(CryptoError::InvalidDomainTag)
    );
    assert_eq!(
        mldsa65_verify(&vk26, msg, &[0u8; 256], &sig_det),
        Err(CryptoError::InvalidDomainTag)
    );

    let mut bad_c = sig_det;
    bad_c[0] ^= 0x01;
    assert_eq!(
        mldsa65_verify(&vk26, msg, ctx, &bad_c),
        Err(CryptoError::VerificationFailed)
    );

    let mut bad_z = sig_det;
    bad_z[48] ^= 0x01;
    assert_eq!(
        mldsa65_verify(&vk26, msg, ctx, &bad_z),
        Err(CryptoError::VerificationFailed)
    );

    // Non-canonical hint encoding: trailing nonzero byte after last used index.
    let hint_off = 48 + 5 * 640;
    let mut bad_hint_pad = sig_det;
    bad_hint_pad[hint_off + 54] = 1;
    assert_eq!(
        mldsa65_verify(&vk26, msg, ctx, &bad_hint_pad),
        Err(CryptoError::VerificationFailed)
    );

    // Non-canonical hint encoding: non-monotonic indices in row 0.
    let mut bad_hint_order = sig_det;
    bad_hint_order[hint_off] = 10;
    bad_hint_order[hint_off + 1] = 5;
    bad_hint_order[hint_off + 55] = 2;
    for r in 1..6 {
        bad_hint_order[hint_off + 55 + r] = 2;
    }
    for j in 2..55 {
        bad_hint_order[hint_off + j] = 0;
    }
    assert_eq!(
        mldsa65_verify(&vk26, msg, ctx, &bad_hint_order),
        Err(CryptoError::VerificationFailed)
    );
    Ok(())
}

#[test]
fn full_compsig_mldsa65_ed25519_and_vault_end_to_end() -> Result<(), CryptoError> {
    let mut seed64 = [0u8; COMPSIG_KEYGEN_SEED_BYTES];
    for (i, b) in seed64.iter_mut().enumerate() {
        *b = (i as u8).wrapping_mul(11).wrapping_add(3);
    }
    let mut rand64 = [0u8; COMPSIG_SIGN_RAND_BYTES];
    for (i, b) in rand64.iter_mut().enumerate() {
        *b = (i as u8).wrapping_mul(7).wrapping_add(19);
    }
    let (vk, sk) = compsig_keypair_from_seed64(&seed64);
    assert_eq!(vk.len(), COMPSIG_VK_BYTES);
    assert_eq!(sk.len(), COMPSIG_SK_BYTES);

    let msg = b"hybrid-compsig-mldsa65-ed25519-sha512";
    let ctx = b"srx-compsig-v1";
    let sig = compsig_sign_deterministic(&sk, msg, ctx, &rand64)?;
    assert_eq!(sig.len(), COMPSIG_SIG_BYTES);
    compsig_verify(&vk, msg, ctx, &sig)?;

    // Tampering r, the ML-DSA-65 leg, or the Ed25519 leg fails closed.
    let mut bad_r = sig;
    bad_r[0] ^= 0x01;
    assert_eq!(
        compsig_verify(&vk, msg, ctx, &bad_r),
        Err(CryptoError::VerificationFailed)
    );

    let mut bad_mldsa = sig;
    bad_mldsa[COMPSIG_RAND_BYTES + 10] ^= 0x01;
    assert_eq!(
        compsig_verify(&vk, msg, ctx, &bad_mldsa),
        Err(CryptoError::VerificationFailed)
    );

    let mut bad_ed = sig;
    bad_ed[COMPSIG_SIG_BYTES - 1] ^= 0x01;
    assert_eq!(
        compsig_verify(&vk, msg, ctx, &bad_ed),
        Err(CryptoError::VerificationFailed)
    );

    assert_eq!(
        compsig_verify(&vk, msg, b"wrong-ctx", &sig),
        Err(CryptoError::VerificationFailed)
    );

    // All-zero keys and signatures fail closed.
    let zero_sk = [0u8; COMPSIG_SK_BYTES];
    let zero_vk = [0u8; COMPSIG_VK_BYTES];
    let zero_sig = [0u8; COMPSIG_SIG_BYTES];
    assert_eq!(
        compsig_sign_deterministic(&zero_sk, msg, ctx, &rand64),
        Err(CryptoError::VerificationFailed)
    );
    assert_eq!(
        compsig_verify(&zero_vk, msg, ctx, &sig),
        Err(CryptoError::VerificationFailed)
    );
    assert_eq!(
        compsig_verify(&vk, msg, ctx, &zero_sig),
        Err(CryptoError::VerificationFailed)
    );

    // End-to-end McuStaticVault full hybrid COMPSIG lifecycle.
    let mut vault = McuStaticVault::<8>::new(TargetProfile::McuRp2350, SiliconStepping::Rp2350A4);
    let mut samples = [0u8; STARTUP_HEALTH_SAMPLES];
    for (i, b) in samples.iter_mut().enumerate() {
        *b = (i as u8).wrapping_mul(31).wrapping_add(13);
    }
    vault.entropy_mut().feed_raw_slice(&samples)?;

    let (v_vk, v_sk) = vault.generate_compsig_keypair()?;
    let (_ed_vk, ed_sk) = vault.generate_ed25519_keypair()?;
    let tag = DomainTag::new("srx.release")?;
    let v_sig = vault.sign_compsig(CryptoSuite::MlDsa65Ed25519Sha512, &v_sk, tag, msg)?;
    vault.verify_compsig(CryptoSuite::MlDsa65Ed25519Sha512, &v_vk, tag, msg, &v_sig)?;

    // SLH-DSA verify-only policy rejects signing.
    assert_eq!(
        vault.sign_compsig(CryptoSuite::SlhDsaVerifyOnly, &v_sk, tag, msg),
        Err(CryptoError::McuSuiteForbidden)
    );

    // Cross-handle isolation: CompsigSeed vs pure Ed25519 SignKey.
    assert_eq!(
        vault.sign_compsig(CryptoSuite::MlDsa65Ed25519Sha512, &ed_sk, tag, msg),
        Err(CryptoError::InvalidHandle)
    );
    assert_eq!(
        vault.sign_ed25519(&v_sk, msg),
        Err(CryptoError::InvalidHandle)
    );

    // Revocation bumps generation and invalidates stale handle.
    let old_idx = v_sk.index();
    let old_gen = v_sk.generation();
    vault.revoke_compsig_key(v_sk)?;
    let stale: Secret<_> =
        Secret::from_slab_handle(old_idx, old_gen).ok_or(CryptoError::InvalidHandle)?;
    assert_eq!(
        vault.sign_compsig(CryptoSuite::MlDsa65Ed25519Sha512, &stale, tag, msg),
        Err(CryptoError::InvalidHandle)
    );
    Ok(())
}

fn exercise_pqc_engine<E: PqcEngine>(
    engine: &mut E,
    xwing_pk: &[u8],
    xwing_sk: &Secret<sn_base::KemDecapKey>,
    aead_key: &Secret<sn_base::AeadKey>,
    seed32: &Secret<sn_base::Seed32>,
    sign_vk_export: impl FnOnce(
        &E,
        &Secret<sn_base::SignKey>,
    ) -> Result<[u8; COMPSIG_VK_BYTES], CryptoError>,
) -> Result<(), CryptoError> {
    // 1. keygen policy guards and metadata.
    assert_eq!(
        engine
            .keygen(CryptoSuite::SlhDsaVerifyOnly, TargetProfile::McuRp2350)
            .err(),
        Some(CryptoError::McuSuiteForbidden)
    );
    assert_eq!(
        engine
            .keygen(CryptoSuite::XWing, TargetProfile::McuRp2350)
            .err(),
        Some(CryptoError::DowngradeRejected)
    );
    let (handle, sk) =
        engine.keygen(CryptoSuite::MlDsa65Ed25519Sha512, TargetProfile::McuRp2350)?;
    assert_eq!(handle.meta.suite, CryptoSuite::MlDsa65Ed25519Sha512);
    assert_eq!(handle.meta.epoch, 1);
    assert_ne!(handle.meta.digest_prefix, [0u8; 8]);
    let vk = sign_vk_export(engine, &sk)?;

    // 2. sign / verify (plus buffer/length/tamper guards and OID check).
    let domain = DomainTag::new("srx.pqc.engine")?;
    let msg = b"nine-verb-pqc-engine-payload";
    let mut short_sig = [0u8; COMPSIG_SIG_BYTES - 1];
    assert_eq!(
        engine.sign(
            CryptoSuite::MlDsa65Ed25519Sha512,
            &sk,
            domain,
            msg,
            &mut short_sig
        ),
        Err(CryptoError::BufferTooSmall)
    );
    let mut sig = [0u8; COMPSIG_SIG_BYTES];
    let sig_len = engine.sign(
        CryptoSuite::MlDsa65Ed25519Sha512,
        &sk,
        domain,
        msg,
        &mut sig,
    )?;
    assert_eq!(sig_len, COMPSIG_SIG_BYTES);
    engine.verify(
        CryptoSuite::MlDsa65Ed25519Sha512,
        &vk,
        domain,
        msg,
        &sig[..sig_len],
    )?;
    assert_eq!(
        engine.verify(
            CryptoSuite::MlDsa65Ed25519Sha512,
            &vk[..COMPSIG_VK_BYTES - 1],
            domain,
            msg,
            &sig,
        ),
        Err(CryptoError::VerificationFailed)
    );
    assert_eq!(
        engine.verify(
            CryptoSuite::MlDsa65Ed25519Sha512,
            &vk,
            domain,
            msg,
            &sig[..COMPSIG_SIG_BYTES - 1],
        ),
        Err(CryptoError::VerificationFailed)
    );
    let mut tampered_sig = sig;
    tampered_sig[COMPSIG_SIG_BYTES - 1] ^= 0x01;
    assert_eq!(
        engine.verify(
            CryptoSuite::MlDsa65Ed25519Sha512,
            &vk,
            domain,
            msg,
            &tampered_sig,
        ),
        Err(CryptoError::VerificationFailed)
    );
    compsig_verify_with_oid(
        OID_MLDSA65_ED25519_SHA512,
        &vk,
        msg,
        domain.as_str().as_bytes(),
        &sig,
    )?;
    for bad_oid in ["1.3.101.112", "2.16.840.1.101.3.4.3.18", ""] {
        assert_eq!(
            compsig_verify_with_oid(bad_oid, &vk, msg, domain.as_str().as_bytes(), &sig),
            Err(CryptoError::DowngradeRejected)
        );
    }

    // 3. kem_encap / kem_decap / ct_eq (plus implicit rejection and suite/length guards).
    let mut short_ct = [0u8; XWING_CT_BYTES - 1];
    assert_eq!(
        engine
            .kem_encap(CryptoSuite::XWing, xwing_pk, &mut short_ct)
            .err(),
        Some(CryptoError::BufferTooSmall)
    );
    let mut ct = [0u8; XWING_CT_BYTES];
    assert_eq!(
        engine
            .kem_encap(CryptoSuite::X25519MlKem768, xwing_pk, &mut ct)
            .err(),
        Some(CryptoError::DowngradeRejected)
    );
    assert_eq!(
        engine
            .kem_encap(CryptoSuite::XWing, &xwing_pk[..XWING_PK_BYTES - 1], &mut ct)
            .err(),
        Some(CryptoError::VerificationFailed)
    );
    let (ct_len, ss_enc) = engine.kem_encap(CryptoSuite::XWing, xwing_pk, &mut ct)?;
    assert_eq!(ct_len, XWING_CT_BYTES);
    assert_eq!(
        engine
            .kem_decap(CryptoSuite::XWing, xwing_sk, &ct[..XWING_CT_BYTES - 1])
            .err(),
        Some(CryptoError::VerificationFailed)
    );
    let ss_dec = engine.kem_decap(CryptoSuite::XWing, xwing_sk, &ct)?;
    assert!(engine.ct_eq(&ss_enc, &ss_dec)?);
    let mut bad_ct = ct;
    bad_ct[0] ^= 0x01;
    let ss_rej = engine.kem_decap(CryptoSuite::XWing, xwing_sk, &bad_ct)?;
    assert!(!engine.ct_eq(&ss_enc, &ss_rej)?);

    // 4. seal / open (plus MCU suite ban and tamper check).
    let aad = Aad::new(b"pqc-engine-aad");
    let plain_in = b"sealed-via-pqc-engine-trait";
    let mut sealed = [0u8; 128];
    assert_eq!(
        engine.seal(
            CryptoSuite::Aes256GcmSivHostOnly,
            aead_key,
            aad,
            plain_in,
            &mut sealed
        ),
        Err(CryptoError::McuSuiteForbidden)
    );
    let sealed_len = engine.seal(
        CryptoSuite::XChaCha20Poly1305,
        aead_key,
        aad,
        plain_in,
        &mut sealed,
    )?;
    let mut plain_out = [0u8; 128];
    let plain_len = engine.open(
        CryptoSuite::XChaCha20Poly1305,
        aead_key,
        aad,
        &sealed[..sealed_len],
        &mut plain_out,
    )?;
    assert_eq!(&plain_out[..plain_len], plain_in);
    let mut bad_sealed = sealed;
    bad_sealed[sealed_len - 1] ^= 0x01;
    assert_eq!(
        engine.open(
            CryptoSuite::XChaCha20Poly1305,
            aead_key,
            aad,
            &bad_sealed[..sealed_len],
            &mut plain_out,
        ),
        Err(CryptoError::VerificationFailed)
    );

    // 5. wrap / unwrap (72 B round-trip and wrong-AAD rejection).
    let mut wrapped = [0u8; 72];
    let wrap_len = engine.wrap(
        CryptoSuite::XChaCha20Poly1305,
        aead_key,
        aad,
        seed32,
        &mut wrapped,
    )?;
    assert_eq!(wrap_len, 72);
    let _unwrapped = engine.unwrap(
        CryptoSuite::XChaCha20Poly1305,
        aead_key,
        aad,
        &wrapped[..wrap_len],
    )?;
    assert_eq!(
        engine
            .unwrap(
                CryptoSuite::XChaCha20Poly1305,
                aead_key,
                Aad::new(b"wrong-aad"),
                &wrapped[..wrap_len],
            )
            .err(),
        Some(CryptoError::VerificationFailed)
    );
    Ok(())
}

#[test]
fn pqc_engine_trait_nine_verbs_and_ct_eq_on_mcu_static_vault() -> Result<(), CryptoError> {
    let mut vault = McuStaticVault::<16>::new(TargetProfile::McuRp2350, SiliconStepping::Rp2350A4);
    let mut samples = [0u8; STARTUP_HEALTH_SAMPLES];
    for (i, b) in samples.iter_mut().enumerate() {
        *b = (i as u8).wrapping_mul(37).wrapping_add(17);
    }
    vault.entropy_mut().feed_raw_slice(&samples)?;

    let (xwing_pk, xwing_sk) = vault.generate_xwing_keypair()?;
    let exported_pk = vault.export_xwing_pk(&xwing_sk)?;
    assert_eq!(exported_pk, xwing_pk);
    let aead_key = vault.generate_aead_key()?;
    let seed32 = vault.generate_seed32()?;

    exercise_pqc_engine(
        &mut vault,
        &exported_pk,
        &xwing_sk,
        &aead_key,
        &seed32,
        McuStaticVault::export_compsig_vk,
    )
}

#[test]
fn slhdsa_shake_192s_matches_openssl_fips205_oracle_and_pqc_engine_verify()
-> Result<(), CryptoError> {
    let pk = hex_decode::<SLHDSA_SHAKE_192S_PK_BYTES>(slhdsa_vec::SLHDSA_PK_HEX);
    let sig = hex_decode::<SLHDSA_SHAKE_192S_SIG_BYTES>(slhdsa_vec::SLHDSA_SIG_CTX_HEX);
    let msg = b"shulni-fips205-release-manifest";
    let ctx = b"srx.firmware";
    let domain = DomainTag::new("srx.firmware")?;

    // Pure verify, OID-pinned verify, and internal M'-framed verify.
    slhdsa_shake_192s_verify(&pk, msg, ctx, &sig)?;
    slhdsa_shake_192s_verify_with_oid(OID_SLHDSA_SHAKE_192S, &pk, msg, ctx, &sig)?;

    let mut m_prime = [0u8; 2 + 12 + 31];
    m_prime[0] = 0x00;
    m_prime[1] = ctx.len() as u8;
    m_prime[2..14].copy_from_slice(ctx);
    m_prime[14..].copy_from_slice(msg);
    slhdsa_shake_192s_verify_internal(&pk, &m_prime, &sig)?;

    // McuStaticVault helper and PqcEngine::verify dispatch.
    let mut vault = McuStaticVault::<8>::new(TargetProfile::McuRp2350, SiliconStepping::Rp2350A4);
    vault.verify_slhdsa_192s(CryptoSuite::SlhDsaVerifyOnly, &pk, domain, msg, &sig)?;
    vault.verify(CryptoSuite::SlhDsaVerifyOnly, &pk, domain, msg, &sig)?;

    // Verify-only policy: keygen and sign remain forbidden.
    assert_eq!(
        vault
            .keygen(CryptoSuite::SlhDsaVerifyOnly, TargetProfile::McuRp2350)
            .err(),
        Some(CryptoError::McuSuiteForbidden)
    );
    let (_, compsig_sk) = {
        let mut samples = [0u8; STARTUP_HEALTH_SAMPLES];
        for (i, b) in samples.iter_mut().enumerate() {
            *b = (i as u8).wrapping_mul(41).wrapping_add(9);
        }
        vault.entropy_mut().feed_raw_slice(&samples)?;
        vault.keygen(CryptoSuite::MlDsa65Ed25519Sha512, TargetProfile::McuRp2350)?
    };
    let mut sig_out = [0u8; COMPSIG_SIG_BYTES];
    assert_eq!(
        vault.sign(
            CryptoSuite::SlhDsaVerifyOnly,
            &compsig_sk,
            domain,
            msg,
            &mut sig_out
        ),
        Err(CryptoError::McuSuiteForbidden)
    );

    // Reject wrong context, wrong message, oversized context, and downgraded OIDs.
    assert_eq!(
        slhdsa_shake_192s_verify(&pk, msg, b"other", &sig),
        Err(CryptoError::VerificationFailed)
    );
    assert_eq!(
        slhdsa_shake_192s_verify(&pk, b"tampered", ctx, &sig),
        Err(CryptoError::VerificationFailed)
    );
    assert_eq!(
        slhdsa_shake_192s_verify(&pk, msg, &[0u8; 256], &sig),
        Err(CryptoError::InvalidDomainTag)
    );
    for bad_oid in ["1.3.101.112", "2.16.840.1.101.3.4.3.26", ""] {
        assert_eq!(
            slhdsa_shake_192s_verify_with_oid(bad_oid, &pk, msg, ctx, &sig),
            Err(CryptoError::DowngradeRejected)
        );
    }

    // Reject wrong lengths, all-zero keys/signatures, and tampered R/FORS/HT bytes.
    assert_eq!(
        vault.verify(
            CryptoSuite::SlhDsaVerifyOnly,
            &pk[..SLHDSA_SHAKE_192S_PK_BYTES - 1],
            domain,
            msg,
            &sig,
        ),
        Err(CryptoError::VerificationFailed)
    );
    assert_eq!(
        vault.verify(
            CryptoSuite::SlhDsaVerifyOnly,
            &pk,
            domain,
            msg,
            &sig[..SLHDSA_SHAKE_192S_SIG_BYTES - 1],
        ),
        Err(CryptoError::VerificationFailed)
    );
    let zero_pk = [0u8; SLHDSA_SHAKE_192S_PK_BYTES];
    let zero_sig = [0u8; SLHDSA_SHAKE_192S_SIG_BYTES];
    assert_eq!(
        slhdsa_shake_192s_verify(&zero_pk, msg, ctx, &sig),
        Err(CryptoError::VerificationFailed)
    );
    assert_eq!(
        slhdsa_shake_192s_verify(&pk, msg, ctx, &zero_sig),
        Err(CryptoError::VerificationFailed)
    );

    let mut bad_r = sig;
    bad_r[0] ^= 0x01;
    assert_eq!(
        slhdsa_shake_192s_verify(&pk, msg, ctx, &bad_r),
        Err(CryptoError::VerificationFailed)
    );

    let mut bad_fors = sig;
    bad_fors[24] ^= 0x01;
    assert_eq!(
        slhdsa_shake_192s_verify(&pk, msg, ctx, &bad_fors),
        Err(CryptoError::VerificationFailed)
    );

    let mut bad_ht = sig;
    bad_ht[SLHDSA_SHAKE_192S_SIG_BYTES - 1] ^= 0x01;
    assert_eq!(
        slhdsa_shake_192s_verify(&pk, msg, ctx, &bad_ht),
        Err(CryptoError::VerificationFailed)
    );
    Ok(())
}

#[test]
fn x25519_mlkem768_tls13_handshake_and_envelope_v2_downgrade_ratchet_end_to_end()
-> Result<(), CryptoError> {
    // 1. Direct RFC 10024 X25519MLKEM768 key exchange and negative guards.
    let ml_seed = [0x11u8; MLKEM768_SEED_BYTES];
    let c_x_sk = [0x22u8; X25519_KEY_BYTES];
    let s_x_sk = [0x33u8; X25519_KEY_BYTES];
    let eseed = [0x44u8; MLKEM768_ENCAP_SEED_BYTES];

    let (client_share, dk) = x25519_mlkem768_client_keygen_deterministic(&ml_seed, &c_x_sk);
    assert_eq!(client_share.len(), X25519MLKEM768_CLIENT_SHARE_BYTES);
    let (server_share, ss_srv) =
        x25519_mlkem768_server_encap_deterministic(&client_share, &eseed, &s_x_sk)?;
    assert_eq!(server_share.len(), X25519MLKEM768_SERVER_SHARE_BYTES);
    assert_eq!(ss_srv.len(), X25519MLKEM768_SS_BYTES);
    let ss_cli = x25519_mlkem768_client_decap(&dk, &c_x_sk, &server_share)?;
    assert_eq!(ss_cli, ss_srv);

    // Tampered ML-KEM ciphertext triggers FIPS 203 implicit rejection (pq_ss differs, x_ss matches).
    let mut bad_ct_share = server_share;
    bad_ct_share[0] ^= 0x01;
    let ss_rej = x25519_mlkem768_client_decap(&dk, &c_x_sk, &bad_ct_share)?;
    assert_ne!(&ss_rej[..32], &ss_srv[..32]);
    assert_eq!(&ss_rej[32..], &ss_srv[32..]);

    // Low-order peer X25519 share and non-canonical ML-KEM ek fail closed.
    let mut low_order_client = client_share;
    low_order_client[MLKEM768_EK_BYTES..].fill(0);
    assert_eq!(
        x25519_mlkem768_server_encap_deterministic(&low_order_client, &eseed, &s_x_sk),
        Err(CryptoError::VerificationFailed)
    );
    let mut bad_ek_client = client_share;
    bad_ek_client[0] = 0xFF;
    bad_ek_client[1] = 0x0F;
    assert_eq!(
        x25519_mlkem768_server_encap_deterministic(&bad_ek_client, &eseed, &s_x_sk),
        Err(CryptoError::VerificationFailed)
    );
    let mut low_order_server = server_share;
    low_order_server[1088..].fill(0);
    assert_eq!(
        x25519_mlkem768_client_decap(&dk, &c_x_sk, &low_order_server),
        Err(CryptoError::VerificationFailed)
    );

    // 2. Two-vault handshake deriving matching AEAD keys and enforcing slot isolation.
    let mut client = McuStaticVault::<8>::new(TargetProfile::McuRp2350, SiliconStepping::Rp2350A4);
    let mut server = McuStaticVault::<8>::new(TargetProfile::McuRp2350, SiliconStepping::Rp2350A4);
    let mut samples_c = [0u8; STARTUP_HEALTH_SAMPLES];
    let mut samples_s = [0u8; STARTUP_HEALTH_SAMPLES];
    for i in 0..STARTUP_HEALTH_SAMPLES {
        samples_c[i] = (i as u8).wrapping_mul(17).wrapping_add(3);
        samples_s[i] = (i as u8).wrapping_mul(29).wrapping_add(11);
    }
    client.entropy_mut().feed_raw_slice(&samples_c)?;
    server.entropy_mut().feed_raw_slice(&samples_s)?;

    let (c_share, c_sk) = client.generate_x25519_mlkem768_client_share()?;
    let salt = b"srx-rfc10024-salt";
    let info = b"srx-rfc10024-aead";
    let (s_share, s_key) = server.x25519_mlkem768_server_encap_to_aead_key(&c_share, salt, info)?;
    let c_key = client.x25519_mlkem768_client_decap_to_aead_key(&c_sk, &s_share, salt, info)?;

    // Cross-handle isolation: X25519MlKem768Seed cannot be used as XWing or X25519 handle.
    assert_eq!(
        client
            .xwing_decapsulate(&c_sk, &[0u8; XWING_CT_BYTES])
            .err(),
        Some(CryptoError::InvalidHandle)
    );
    assert_eq!(
        client.x25519_dh(&c_sk, &X25519_BASEPOINT).err(),
        Some(CryptoError::InvalidHandle)
    );

    // 3. Monotonic V2 envelope floor ratchet (G17.5).
    let aad = Aad::new(b"g17-5-ratchet");
    let msg = b"rfc10024-envelope-v2-payload";
    let mut env_v1 = [0u8; 160];
    let v1_len = server.seal_envelope(
        CryptoSuite::XChaCha20Poly1305,
        42,
        &s_key,
        aad,
        msg,
        &mut env_v1,
    )?;
    let mut env_v2 = [0u8; 160];
    let v2_len = server.seal_envelope_v2(
        CryptoSuite::XChaCha20Poly1305,
        42,
        &s_key,
        aad,
        msg,
        &mut env_v2,
    )?;

    let mut floor = PqcVersionFloor::new_v1();
    let mut plain = [0u8; 128];

    // Before latch, valid v1 opens cleanly and leaves floor at 1.
    let (hdr1, len1) =
        client.open_envelope_with_floor(&mut floor, &c_key, aad, &env_v1[..v1_len], &mut plain)?;
    assert_eq!(hdr1.version, PQC_ENVELOPE_VERSION_V1);
    assert_eq!(&plain[..len1], msg);
    assert_eq!(floor.min_envelope_version(), 1);

    // Forged/tampered v2 must fail authentication WITHOUT ratcheting floor to 2.
    let mut forged_v2 = env_v2;
    forged_v2[v2_len - 1] ^= 0x01;
    assert_eq!(
        client.open_envelope_with_floor(&mut floor, &c_key, aad, &forged_v2[..v2_len], &mut plain),
        Err(CryptoError::VerificationFailed)
    );
    assert_eq!(floor.min_envelope_version(), 1);

    // Authentic v2 opens cleanly and monotonically ratchets floor to 2.
    let (hdr2, len2) =
        client.open_envelope_with_floor(&mut floor, &c_key, aad, &env_v2[..v2_len], &mut plain)?;
    assert_eq!(hdr2.version, PQC_ENVELOPE_VERSION_V2);
    assert_eq!(&plain[..len2], msg);
    assert_eq!(floor.min_envelope_version(), 2);

    // Replay of previously valid v1 envelope now fails closed with DowngradeRejected.
    assert_eq!(
        client.open_envelope_with_floor(&mut floor, &c_key, aad, &env_v1[..v1_len], &mut plain),
        Err(CryptoError::DowngradeRejected)
    );

    // Tampered v2 header version (2 -> 1 downgrade, 2 -> 3 invalid).
    let mut downgraded_hdr = env_v2;
    downgraded_hdr[4] = 1;
    assert_eq!(
        client.open_envelope_with_floor(
            &mut floor,
            &c_key,
            aad,
            &downgraded_hdr[..v2_len],
            &mut plain
        ),
        Err(CryptoError::DowngradeRejected)
    );
    let mut invalid_hdr = env_v2;
    invalid_hdr[4] = 3;
    assert_eq!(
        client.open_envelope_with_floor(
            &mut floor,
            &c_key,
            aad,
            &invalid_hdr[..v2_len],
            &mut plain
        ),
        Err(CryptoError::InvalidEnvelopeVersion)
    );

    // Revocation bumps generation and invalidates stale handle.
    let old_idx = c_sk.index();
    let old_gen = c_sk.generation();
    client.revoke_x25519_mlkem768_key(c_sk)?;
    let stale: Secret<_> =
        Secret::from_slab_handle(old_idx, old_gen).ok_or(CryptoError::InvalidHandle)?;
    assert_eq!(
        client
            .x25519_mlkem768_client_decap_to_aead_key(&stale, &s_share, salt, info)
            .err(),
        Some(CryptoError::InvalidHandle)
    );
    Ok(())
}
