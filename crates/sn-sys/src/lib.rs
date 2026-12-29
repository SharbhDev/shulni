//! Pure `#![no_std]`, zero-alloc system runtime primitives for **Shulni (`.sn`)**.

#![no_std]
#![forbid(unsafe_code)]

pub mod aead;
pub mod crypto;
pub mod digest;
pub mod dtn;
pub mod ed25519;
pub mod entropy;
pub mod lease;
pub mod mldsa65;
pub mod mlkem768;
pub mod reactor;
pub mod sha3;
pub mod slhdsa;
pub mod spsc;
pub mod vault;
pub(crate) mod wipe;
pub mod x25519;

pub use aead::{
    CHACHA20_KEY_BYTES, CHACHA20_NONCE_BYTES, HCHACHA20_NONCE_BYTES, POLY1305_KEY_BYTES,
    POLY1305_TAG_BYTES, chacha20_block, chacha20_poly1305_open, chacha20_poly1305_seal, hchacha20,
    poly1305_mac, xchacha20_poly1305_open, xchacha20_poly1305_open_parts, xchacha20_poly1305_seal,
    xchacha20_poly1305_seal_parts,
};
pub use crypto::{
    Aad, AeadKey, CAP_FLAG_PQC_ENVELOPE_V2, CAP_FLAG_PQC_ENVELOPE_V2_BIT, COMPOSITE_PREFIX,
    COMPSIG_M_PRIME_FIXED_BYTES, COMPSIG_MLDSA65_ED25519_LABEL, COMPSIG_PH_SHA512_BYTES,
    COMPSIG_RAND_BYTES, COMPSIG_SIG_BYTES, COMPSIG_VK_BYTES, CryptoError, CryptoSuite, DomainTag,
    KemDecapKey, KeyHandle, KeyMeta, MCU_CRYPTO_ARENA_MAX_BYTES, MLDSA65_MAX_CTX_BYTES,
    MLDSA65_SIG_BYTES, MLDSA65_VK_BYTES, MLKEM768_CT_BYTES, MLKEM768_EK_BYTES, MLKEM768_SS_BYTES,
    OID_MLDSA65_ED25519_SHA512, PQC_ENVELOPE_HEADER_BYTES, PQC_ENVELOPE_MAGIC,
    PQC_ENVELOPE_VERSION_V1, PQC_ENVELOPE_VERSION_V2, PqcEngine, PqcEnvelopeHeader, PqcSuiteMeta,
    PqcVersionFloor, SRX_PQC_ABI_VERSION, Secret, Seed32, SharedSecret, SignKey, TargetProfile,
    X25519MLKEM768_CLIENT_SHARE_BYTES, X25519MLKEM768_SERVER_SHARE_BYTES, X25519MLKEM768_SS_BYTES,
    XCHACHA20_NONCE_BYTES, XCHACHA20_TAG_BYTES, XWING_COMBINER_INPUT_BYTES, XWING_CT_BYTES,
    XWING_CT_X_BYTES, XWING_LABEL, XWING_PK_BYTES, XWING_PK_X_BYTES, XWING_SS_M_BYTES,
    XWING_SS_X_BYTES, ct_eq_bytes, encode_compsig_m_prime, encode_xwing_combiner_input,
    suite_metadata, validate_compsig_oid, validate_sign_suite, validate_suite_for_profile,
    validate_x25519_mlkem768_shares, validate_xwing_label,
};
pub use digest::{
    HKDF_SHA256_MAX_OUTPUT_BYTES, SHA512_BLOCK_BYTES, SHA512_DIGEST_BYTES, Sha512,
    compsig_prehash_m_prime, hkdf_sha256_expand, hkdf_sha256_extract, hmac_sha256, sha512_digest,
};
pub use dtn::{
    DTN_TRANSPORT_DISABLED, DTN_TRANSPORT_GATT, DTN_TRANSPORT_L2CAP_COC,
    DTN_XWING_ENVELOPE_VERSION, DTN_XWING_HEADER_BYTES, DTN_XWING_OVERHEAD_BYTES,
    SN_BASE45_ALPHABET, SN_DTN_BEACON_TAG_BYTES, SN_DTN_BEACON_WIRE_BYTES,
    SN_DTN_BEACON_WIRE_VERSION, SN_DTN_CONTROL_MAX_BYTES, SN_DTN_HAVE_HEADER_BYTES,
    SN_DTN_HAVE_PREFIX_BYTES, SN_DTN_HAVE_WIRE_VERSION, SN_DTN_MAX_HOPS, SN_DTN_MAX_PAYLOAD_BYTES,
    SN_DTN_MAX_TTL_NS, SN_DTN_PAD_BUCKETS, SN_DTN_PAD_LEN_PREFIX_BYTES, SN_DTN_RING_MAX_SEEN,
    SN_DTN_TELEMETRY_BADGE_MAX_BYTES, SN_DTN_TELEMETRY_WIRE_BYTES, SN_DTN_TOMBSTONE_DOMAIN,
    SN_DTN_TOMBSTONE_WIRE_BYTES, SN_DTN_TOMBSTONE_WIRE_VERSION, SN_FRONTIER_QR_HEADER_BYTES,
    SN_FRONTIER_QR_MAX_BASE45_CHARS, SN_FRONTIER_QR_MAX_BINARY_BYTES,
    SN_FRONTIER_QR_MAX_CHUNK_BYTES, SN_FRONTIER_QR_MAX_FRAME_BYTES, SN_FRONTIER_QR_MAX_FRAMES,
    SN_FRONTIER_QR_MAX_PAYLOAD_BASE45_CHARS, SN_FRONTIER_QR_MAX_TOTAL_BYTES, SN_FRONTIER_QR_PREFIX,
    SnDtnBeaconFrame, SnDtnDeliveryTombstone, SnDtnDiscoveryEpoch, SnDtnHaveSummary,
    SnDtnSpoolRing, SnDtnSpoolSlot, SnDtnSpoolTelemetry, SnOpticalQrAssembler, dtn_xwing_open_into,
    dtn_xwing_seal_into, sn_base45_decode_into, sn_base45_encode_into, sn_base45_encoded_len,
    sn_dtn_pad_into, sn_dtn_select_pad_bucket, sn_dtn_unpad, sn_optical_qr_decode_frame_into,
    sn_optical_qr_encode_chunk_into, sn_optical_qr_encode_frame_into, sn_optical_qr_frame_count,
};
pub use ed25519::{
    ED25519_PUBLIC_KEY_BYTES, ED25519_SEED_BYTES, ED25519_SIGNATURE_BYTES, ed25519_public_key,
    ed25519_sign, ed25519_verify, ed25519_verify_compsig_leg,
};
pub use entropy::{
    APT_WINDOW_SIZE, AdaptiveProportionTest, ConditionedEntropy, DEFAULT_APT_CUTOFF,
    DEFAULT_RCT_CUTOFF, ENTROPY_COMPLIANCE_LABEL, MAX_BYTES_PER_RESEED, RepetitionCountTest,
    STARTUP_HEALTH_SAMPLES, Sha256, SiliconStepping, sha256_digest,
};
pub use lease::{BufLease, LeaseError, LeaseState, SlabPool};
pub use mldsa65::{
    COMPSIG_KEYGEN_SEED_BYTES, COMPSIG_SEED32_BYTES, COMPSIG_SIGN_RAND_BYTES, COMPSIG_SK_BYTES,
    MLDSA65_RND_BYTES, MLDSA65_SEED_BYTES, MLDSA65_SK_BYTES, compsig_keypair_from_seed32,
    compsig_keypair_from_seed64, compsig_sign_deterministic, compsig_verify,
    compsig_verify_with_oid, mldsa65_keygen_deterministic, mldsa65_sign_deterministic,
    mldsa65_verify,
};
pub use mlkem768::{
    MLKEM768_DK_BYTES, MLKEM768_ENCAP_SEED_BYTES, MLKEM768_SEED_BYTES, XWING_ENCAP_SEED_BYTES,
    XWING_SEED_BYTES, XWING_SS_BYTES, mlkem768_decapsulate, mlkem768_encapsulate_deterministic,
    mlkem768_keygen_deterministic, mlkem768_validate_ek, x25519_mlkem768_client_decap,
    x25519_mlkem768_client_keygen_deterministic, x25519_mlkem768_server_encap_deterministic,
    xwing_decapsulate, xwing_encapsulate_deterministic, xwing_keygen_deterministic,
};
pub use reactor::{
    BlockFfiPools, BlockPoolKind, CoreReactor, IdleWaitMode, PERIODIC_IDLE_TIMERS, ReactorError,
    SQPOLL_ENABLED,
};
pub use sha3::{
    SHA3_256_DIGEST_BYTES, SHA3_256_RATE_BYTES, SHA3_512_DIGEST_BYTES, SHA3_512_RATE_BYTES,
    SHAKE128_RATE_BYTES, SHAKE256_RATE_BYTES, Sha3_256, Sha3_512, Shake128, Shake128Reader,
    Shake256, Shake256Reader, sha3_256_digest, sha3_512_digest, shake128_xof, shake256_xof,
    xwing_combine,
};
pub use slhdsa::{
    OID_SLHDSA_SHAKE_192S, SLHDSA_MAX_CTX_BYTES, SLHDSA_SHAKE_192S_PK_BYTES,
    SLHDSA_SHAKE_192S_SIG_BYTES, slhdsa_shake_192s_verify, slhdsa_shake_192s_verify_internal,
    slhdsa_shake_192s_verify_with_oid,
};
pub use spsc::{AtomicSpscRing, RingFull, SpscRing};
pub use vault::McuStaticVault;
pub use x25519::{X25519_BASEPOINT, X25519_KEY_BYTES, x25519, x25519_basepoint, x25519_checked};
