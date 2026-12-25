//! Pure `#![no_std]`, zero-alloc `SN-INV-01` PQC trait surface (`sn-base::crypto`).
//!
//! Secret bytes never live in `sn-base`; opaque `Secret<T>` handles forward into
//! external `-fno-lto` archives (`HostOsSlab` or `McuStaticVault`).

use core::fmt;
use core::marker::PhantomData;
use core::mem::size_of;

pub const MLKEM768_EK_BYTES: usize = 1184;
pub const MLKEM768_CT_BYTES: usize = 1088;
pub const MLKEM768_SS_BYTES: usize = 32;
pub const MLDSA65_VK_BYTES: usize = 1952;
pub const MLDSA65_SIG_BYTES: usize = 3309;
pub const XWING_PK_BYTES: usize = 1216;
pub const XWING_CT_BYTES: usize = 1120;
pub const XWING_SS_M_BYTES: usize = 32;
pub const XWING_SS_X_BYTES: usize = 32;
pub const XWING_CT_X_BYTES: usize = 32;
pub const XWING_PK_X_BYTES: usize = 32;
pub const XWING_COMBINER_INPUT_BYTES: usize =
    XWING_SS_M_BYTES + XWING_SS_X_BYTES + XWING_CT_X_BYTES + XWING_PK_X_BYTES + XWING_LABEL.len();
pub const COMPSIG_VK_BYTES: usize = 1984;
pub const COMPSIG_SIG_BYTES: usize = 3405;
pub const XCHACHA20_NONCE_BYTES: usize = 24;
pub const XCHACHA20_TAG_BYTES: usize = 16;
pub const MCU_CRYPTO_ARENA_MAX_BYTES: usize = 24 * 1024;
pub const SRX_PQC_ABI_VERSION: u32 = 1;
pub const OID_MLDSA65_ED25519_SHA512: &str = "1.3.6.1.5.5.7.6.48";
pub const COMPSIG_MLDSA65_ED25519_LABEL: &str = "COMPSIG-MLDSA65-Ed25519-SHA512";
pub const COMPOSITE_PREFIX: [u8; 32] = *b"CompositeAlgorithmSignatures2025";
pub const XWING_LABEL: [u8; 6] = [0x5c, 0x2e, 0x2f, 0x2f, 0x5e, 0x5c];
pub const X25519MLKEM768_CLIENT_SHARE_BYTES: usize = 1216;
pub const X25519MLKEM768_SERVER_SHARE_BYTES: usize = 1120;
pub const X25519MLKEM768_SS_BYTES: usize = 64;
pub const MLDSA65_MAX_CTX_BYTES: usize = 255;
pub const COMPSIG_RAND_BYTES: usize = 32;
pub const COMPSIG_PH_SHA512_BYTES: usize = 64;
pub const COMPSIG_M_PRIME_FIXED_BYTES: usize = COMPOSITE_PREFIX.len()
    + COMPSIG_MLDSA65_ED25519_LABEL.len()
    + 1
    + COMPSIG_RAND_BYTES
    + COMPSIG_PH_SHA512_BYTES;

/// C-ABI suite metadata descriptor matching `srx_pqc_suite_meta_t` in `srx-pqc-sys`.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PqcSuiteMeta {
    pub abi_version: u32,
    pub client_share_bytes: u32,
    pub server_share_bytes: u32,
    pub xwing_label_len: u32,
    pub xwing_label: [u8; 6],
    pub reserved: [u8; 2],
}

const _: () = {
    assert!(size_of::<PqcSuiteMeta>() == 24);
    assert!(core::mem::offset_of!(PqcSuiteMeta, xwing_label) == 16);
    assert!(COMPSIG_M_PRIME_FIXED_BYTES == 159);
    assert!(XWING_COMBINER_INPUT_BYTES == 134);
};

/// Returns pinned `ADR-0010` suite metadata matching `srx_pqc_suite_metadata`.
#[must_use]
pub const fn suite_metadata() -> PqcSuiteMeta {
    PqcSuiteMeta {
        abi_version: SRX_PQC_ABI_VERSION,
        client_share_bytes: X25519MLKEM768_CLIENT_SHARE_BYTES as u32,
        server_share_bytes: X25519MLKEM768_SERVER_SHARE_BYTES as u32,
        xwing_label_len: XWING_LABEL.len() as u32,
        xwing_label: XWING_LABEL,
        reserved: [0; 2],
    }
}

const fn const_bytes_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut i = 0usize;
    while i < a.len() {
        if a[i] != b[i] {
            return false;
        }
        i += 1;
    }
    true
}

/// Validates exact composite signature OID matching `ADR-0010`.
pub const fn validate_compsig_oid(oid: &str) -> Result<(), CryptoError> {
    if const_bytes_eq(oid.as_bytes(), OID_MLDSA65_ED25519_SHA512.as_bytes()) {
        Ok(())
    } else {
        Err(CryptoError::DowngradeRejected)
    }
}

/// Validates exact 6-byte `X-Wing` combiner label `\.//^\`.
pub const fn validate_xwing_label(label: &[u8]) -> Result<(), CryptoError> {
    if const_bytes_eq(label, &XWING_LABEL) {
        Ok(())
    } else {
        Err(CryptoError::DowngradeRejected)
    }
}

/// Validates pinned `RFC 10024` `X25519MLKEM768` share lengths (`1216`, `1120`).
pub const fn validate_x25519_mlkem768_shares(
    client_len: usize,
    server_len: usize,
) -> Result<(), CryptoError> {
    if client_len == X25519MLKEM768_CLIENT_SHARE_BYTES
        && server_len == X25519MLKEM768_SERVER_SHARE_BYTES
    {
        Ok(())
    } else {
        Err(CryptoError::DowngradeRejected)
    }
}

/// Encodes composite `id-MLDSA65-Ed25519-SHA512` `M'` pre-hash framing without allocation.
pub fn encode_compsig_m_prime(
    ctx: &[u8],
    r: &[u8; COMPSIG_RAND_BYTES],
    ph_sha512: &[u8; COMPSIG_PH_SHA512_BYTES],
    out: &mut [u8],
) -> Result<usize, CryptoError> {
    if ctx.len() > MLDSA65_MAX_CTX_BYTES {
        return Err(CryptoError::InvalidDomainTag);
    }
    let total = COMPSIG_M_PRIME_FIXED_BYTES + ctx.len();
    if out.len() < total {
        return Err(CryptoError::BufferTooSmall);
    }
    let label = COMPSIG_MLDSA65_ED25519_LABEL.as_bytes();
    let mut pos = 0usize;
    out[pos..pos + COMPOSITE_PREFIX.len()].copy_from_slice(&COMPOSITE_PREFIX);
    pos += COMPOSITE_PREFIX.len();
    out[pos..pos + label.len()].copy_from_slice(label);
    pos += label.len();
    out[pos] = u8::try_from(ctx.len()).map_err(|_| CryptoError::InvalidDomainTag)?;
    pos += 1;
    out[pos..pos + ctx.len()].copy_from_slice(ctx);
    pos += ctx.len();
    out[pos..pos + COMPSIG_RAND_BYTES].copy_from_slice(r);
    pos += COMPSIG_RAND_BYTES;
    out[pos..pos + COMPSIG_PH_SHA512_BYTES].copy_from_slice(ph_sha512);
    pos += COMPSIG_PH_SHA512_BYTES;
    Ok(pos)
}

/// Encodes `X-Wing` combiner input (`ss_m || ss_x || ct_x || pk_x || XWING_LABEL`, `134 B`).
pub fn encode_xwing_combiner_input(
    ss_m: &[u8; XWING_SS_M_BYTES],
    ss_x: &[u8; XWING_SS_X_BYTES],
    ct_x: &[u8; XWING_CT_X_BYTES],
    pk_x: &[u8; XWING_PK_X_BYTES],
    out: &mut [u8],
) -> Result<usize, CryptoError> {
    if out.len() < XWING_COMBINER_INPUT_BYTES {
        return Err(CryptoError::BufferTooSmall);
    }
    let mut pos = 0usize;
    out[pos..pos + XWING_SS_M_BYTES].copy_from_slice(ss_m);
    pos += XWING_SS_M_BYTES;
    out[pos..pos + XWING_SS_X_BYTES].copy_from_slice(ss_x);
    pos += XWING_SS_X_BYTES;
    out[pos..pos + XWING_CT_X_BYTES].copy_from_slice(ct_x);
    pos += XWING_CT_X_BYTES;
    out[pos..pos + XWING_PK_X_BYTES].copy_from_slice(pk_x);
    pos += XWING_PK_X_BYTES;
    out[pos..pos + XWING_LABEL.len()].copy_from_slice(&XWING_LABEL);
    pos += XWING_LABEL.len();
    Ok(pos)
}

/// Constant-time byte-slice equality (returns `false` on length mismatch).
#[must_use]
#[inline(never)]
pub fn ct_eq_bytes(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    let mut i = 0usize;
    while i < a.len() {
        diff |= a[i] ^ b[i];
        i += 1;
    }
    core::hint::black_box(diff) == 0
}

pub const PQC_ENVELOPE_MAGIC: [u8; 4] = *b"SRXP";
pub const PQC_ENVELOPE_VERSION_V1: u16 = 1;
pub const PQC_ENVELOPE_VERSION_V2: u16 = 2;
pub const PQC_ENVELOPE_HEADER_BYTES: usize = 24;
pub const CAP_FLAG_PQC_ENVELOPE_V2_BIT: u32 = 17;
pub const CAP_FLAG_PQC_ENVELOPE_V2: u64 = 1u64 << CAP_FLAG_PQC_ENVELOPE_V2_BIT;

/// Monotonic `TOFU` envelope version floor (`ADR-0010` §5, `G17.5`).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PqcVersionFloor {
    min_envelope_version: u16,
}

impl PqcVersionFloor {
    /// Starts at v1 before any authenticated v2 exchange is observed.
    #[must_use]
    pub const fn new_v1() -> Self {
        Self {
            min_envelope_version: PQC_ENVELOPE_VERSION_V1,
        }
    }

    /// Restores a persisted minimum envelope version (`1` or `2`).
    pub const fn from_persisted(min_version: u16) -> Result<Self, CryptoError> {
        if min_version == PQC_ENVELOPE_VERSION_V1 || min_version == PQC_ENVELOPE_VERSION_V2 {
            Ok(Self {
                min_envelope_version: min_version,
            })
        } else {
            Err(CryptoError::InvalidEnvelopeVersion)
        }
    }

    /// Returns the persisted minimum accepted envelope version.
    #[must_use]
    pub const fn min_envelope_version(&self) -> u16 {
        self.min_envelope_version
    }

    /// Ratchets the floor to v2 when peer `CapFlags` advertises bit `17`.
    pub fn observe_cap_flags(&mut self, cap_flags: u64) {
        if (cap_flags & CAP_FLAG_PQC_ENVELOPE_V2) != 0 {
            self.latch_v2();
        }
    }

    /// Latches the monotonic floor to `PQC_ENVELOPE_VERSION_V2`.
    pub fn latch_v2(&mut self) {
        self.min_envelope_version = PQC_ENVELOPE_VERSION_V2;
    }

    /// Checks `version` against the current floor, rejecting unknown or downgraded values.
    pub const fn check_version(&self, version: u16) -> Result<(), CryptoError> {
        if version != PQC_ENVELOPE_VERSION_V1 && version != PQC_ENVELOPE_VERSION_V2 {
            return Err(CryptoError::InvalidEnvelopeVersion);
        }
        if version < self.min_envelope_version {
            return Err(CryptoError::DowngradeRejected);
        }
        Ok(())
    }
}

/// Deterministic little-endian `ADR-0010` envelope v1/v2 header (`24 B`).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PqcEnvelopeHeader {
    pub magic: [u8; 4],
    pub version: u16,
    pub suite_id: u16,
    pub key_id: u64,
    pub aad_len: u32,
    pub ct_len: u32,
}

const _: () = {
    assert!(size_of::<PqcEnvelopeHeader>() == PQC_ENVELOPE_HEADER_BYTES);
    assert!(core::mem::offset_of!(PqcEnvelopeHeader, key_id) == 8);
};

impl PqcEnvelopeHeader {
    /// Constructs a v1 header for `suite`.
    #[must_use]
    pub const fn new(suite: CryptoSuite, key_id: u64, aad_len: u32, ct_len: u32) -> Self {
        Self {
            magic: PQC_ENVELOPE_MAGIC,
            version: PQC_ENVELOPE_VERSION_V1,
            suite_id: suite.wire_id(),
            key_id,
            aad_len,
            ct_len,
        }
    }

    /// Constructs a v2 header for `suite` (`ADR-0010` §5, `G17.5`).
    #[must_use]
    pub const fn new_v2(suite: CryptoSuite, key_id: u64, aad_len: u32, ct_len: u32) -> Self {
        Self {
            magic: PQC_ENVELOPE_MAGIC,
            version: PQC_ENVELOPE_VERSION_V2,
            suite_id: suite.wire_id(),
            key_id,
            aad_len,
            ct_len,
        }
    }

    /// Encodes a validated header into 24 deterministic little-endian bytes.
    pub fn encode(&self, out: &mut [u8]) -> Result<usize, CryptoError> {
        if self.magic != PQC_ENVELOPE_MAGIC
            || (self.version != PQC_ENVELOPE_VERSION_V1 && self.version != PQC_ENVELOPE_VERSION_V2)
        {
            return Err(CryptoError::InvalidEnvelopeVersion);
        }
        let _ = CryptoSuite::from_wire_id(self.suite_id)?;
        if out.len() < PQC_ENVELOPE_HEADER_BYTES {
            return Err(CryptoError::BufferTooSmall);
        }
        out[0..4].copy_from_slice(&self.magic);
        out[4..6].copy_from_slice(&self.version.to_le_bytes());
        out[6..8].copy_from_slice(&self.suite_id.to_le_bytes());
        out[8..16].copy_from_slice(&self.key_id.to_le_bytes());
        out[16..20].copy_from_slice(&self.aad_len.to_le_bytes());
        out[20..24].copy_from_slice(&self.ct_len.to_le_bytes());
        Ok(PQC_ENVELOPE_HEADER_BYTES)
    }

    /// Decodes and validates a v1 header against `profile`.
    pub fn decode(bytes: &[u8], profile: TargetProfile) -> Result<Self, CryptoError> {
        if bytes.len() < PQC_ENVELOPE_HEADER_BYTES {
            return Err(CryptoError::BufferTooSmall);
        }
        let magic = [bytes[0], bytes[1], bytes[2], bytes[3]];
        if magic != PQC_ENVELOPE_MAGIC {
            return Err(CryptoError::InvalidEnvelopeVersion);
        }
        let version = u16::from_le_bytes([bytes[4], bytes[5]]);
        if version != PQC_ENVELOPE_VERSION_V1 {
            return Err(CryptoError::InvalidEnvelopeVersion);
        }
        let suite_id = u16::from_le_bytes([bytes[6], bytes[7]]);
        let suite = CryptoSuite::from_wire_id(suite_id)?;
        validate_suite_for_profile(suite, profile)?;
        let key_id = u64::from_le_bytes([
            bytes[8], bytes[9], bytes[10], bytes[11], bytes[12], bytes[13], bytes[14], bytes[15],
        ]);
        let aad_len = u32::from_le_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
        let ct_len = u32::from_le_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
        Ok(Self {
            magic,
            version,
            suite_id,
            key_id,
            aad_len,
            ct_len,
        })
    }

    /// Decodes and validates a v1/v2 header enforcing `floor` against downgrade replay.
    pub fn decode_with_floor(
        bytes: &[u8],
        profile: TargetProfile,
        floor: PqcVersionFloor,
    ) -> Result<Self, CryptoError> {
        if bytes.len() < PQC_ENVELOPE_HEADER_BYTES {
            return Err(CryptoError::BufferTooSmall);
        }
        let magic = [bytes[0], bytes[1], bytes[2], bytes[3]];
        if magic != PQC_ENVELOPE_MAGIC {
            return Err(CryptoError::InvalidEnvelopeVersion);
        }
        let version = u16::from_le_bytes([bytes[4], bytes[5]]);
        floor.check_version(version)?;
        let suite_id = u16::from_le_bytes([bytes[6], bytes[7]]);
        let suite = CryptoSuite::from_wire_id(suite_id)?;
        validate_suite_for_profile(suite, profile)?;
        let key_id = u64::from_le_bytes([
            bytes[8], bytes[9], bytes[10], bytes[11], bytes[12], bytes[13], bytes[14], bytes[15],
        ]);
        let aad_len = u32::from_le_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
        let ct_len = u32::from_le_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
        Ok(Self {
            magic,
            version,
            suite_id,
            key_id,
            aad_len,
            ct_len,
        })
    }
}

/// Zero-sized key class marker for KEM decapsulation keys.
pub struct KemDecapKey;

/// Zero-sized key class marker for signing keys.
pub struct SignKey;

/// Zero-sized key class marker for shared secrets.
pub struct SharedSecret;

/// Zero-sized key class marker for AEAD symmetric keys.
pub struct AeadKey;

/// Zero-sized key class marker for `32`-byte wrapped seeds.
pub struct Seed32;

/// Affine opaque `u64` `(index, generation)` handle enforcing `SN-INV-01`.
///
/// Deliberately omits `Clone`, `Copy`, `Debug`, `Display`, `PartialEq`, `Eq`,
/// `Hash`, `Default`, `Deref`, and `Index`.
pub struct Secret<T> {
    handle: u64,
    _marker: PhantomData<T>,
}

const _: () = {
    assert!(size_of::<Secret<SharedSecret>>() == 8);
};

impl<T> Secret<T> {
    /// Builds an affine handle from `index` and non-zero `generation`.
    #[must_use]
    pub const fn from_slab_handle(index: u32, generation: u32) -> Option<Self> {
        if generation == 0 {
            return None;
        }
        let handle = ((generation as u64) << 32) | (index as u64);
        Some(Self {
            handle,
            _marker: PhantomData,
        })
    }

    /// Consumes the affine handle and returns its packed `u64` descriptor for FFI forwarding.
    #[must_use]
    pub const fn into_raw_handle(self) -> u64 {
        self.handle
    }

    /// Returns the slab slot index in the low 32 bits.
    #[must_use]
    pub const fn index(&self) -> u32 {
        (self.handle & 0xFFFF_FFFF) as u32
    }

    /// Returns the non-zero generation counter in the high 32 bits.
    #[must_use]
    pub const fn generation(&self) -> u32 {
        (self.handle >> 32) as u32
    }
}

/// Supported hybrid and PQC cryptographic suites (`ADR-0010`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CryptoSuite {
    X25519MlKem768,
    XWing,
    MlDsa65Ed25519Sha512,
    SlhDsaVerifyOnly,
    XChaCha20Poly1305,
    Aes256GcmSivHostOnly,
}

impl CryptoSuite {
    /// Returns the pinned `ADR-0010` wire identifier (`1..=6`).
    #[must_use]
    pub const fn wire_id(self) -> u16 {
        match self {
            Self::X25519MlKem768 => 1,
            Self::XWing => 2,
            Self::MlDsa65Ed25519Sha512 => 3,
            Self::SlhDsaVerifyOnly => 4,
            Self::XChaCha20Poly1305 => 5,
            Self::Aes256GcmSivHostOnly => 6,
        }
    }

    /// Parses a pinned `ADR-0010` wire identifier, rejecting unknown values.
    pub const fn from_wire_id(id: u16) -> Result<Self, CryptoError> {
        match id {
            1 => Ok(Self::X25519MlKem768),
            2 => Ok(Self::XWing),
            3 => Ok(Self::MlDsa65Ed25519Sha512),
            4 => Ok(Self::SlhDsaVerifyOnly),
            5 => Ok(Self::XChaCha20Poly1305),
            6 => Ok(Self::Aes256GcmSivHostOnly),
            _ => Err(CryptoError::DowngradeRejected),
        }
    }
}

/// Execution target profile controlling suite eligibility.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TargetProfile {
    Host,
    McuRp2350,
}

/// Public, non-secret metadata safe for logs and `.srxcap` records.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyMeta {
    pub suite: CryptoSuite,
    pub key_id: u64,
    pub epoch: u32,
    pub digest_prefix: [u8; 8],
}

/// Public handle pairing an opaque slot reference with loggable metadata.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyHandle {
    pub raw: u64,
    pub meta: KeyMeta,
}

/// Validated ASCII domain-separation tag (`1..=64` printable ASCII bytes).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DomainTag<'a>(&'a str);

impl<'a> DomainTag<'a> {
    /// Validates and wraps a printable ASCII domain tag (`1..=64` bytes).
    pub const fn new(tag: &'a str) -> Result<Self, CryptoError> {
        let bytes = tag.as_bytes();
        if bytes.is_empty()
            || bytes.len() > 64
            || bytes[0] == b' '
            || bytes[bytes.len() - 1] == b' '
        {
            return Err(CryptoError::InvalidDomainTag);
        }
        let mut i = 0usize;
        while i < bytes.len() {
            let b = bytes[i];
            if b < 0x20 || b > 0x7E {
                return Err(CryptoError::InvalidDomainTag);
            }
            i += 1;
        }
        Ok(Self(tag))
    }

    /// Returns the validated domain tag slice.
    #[must_use]
    pub const fn as_str(&self) -> &'a str {
        self.0
    }
}

/// Associated authenticated data slice bound into AEAD and wrap operations.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Aad<'a>(&'a [u8]);

impl<'a> Aad<'a> {
    /// Wraps an associated-data byte slice.
    #[must_use]
    pub const fn new(bytes: &'a [u8]) -> Self {
        Self(bytes)
    }

    /// Returns the underlying associated-data bytes.
    #[must_use]
    pub const fn as_bytes(&self) -> &'a [u8] {
        self.0
    }
}

/// Errors returned by `sn-base::crypto` validators and [`PqcEngine`] implementations.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CryptoError {
    InvalidDomainTag,
    BufferTooSmall,
    VerificationFailed,
    EntropyFault,
    VaultExhausted,
    McuSuiteForbidden,
    DowngradeRejected,
    InvalidHandle,
    InvalidEnvelopeVersion,
}

impl fmt::Display for CryptoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidDomainTag => f.write_str("invalid domain separation tag"),
            Self::BufferTooSmall => f.write_str("output buffer is too small"),
            Self::VerificationFailed => f.write_str("cryptographic verification failed"),
            Self::EntropyFault => f.write_str("entropy health test failed"),
            Self::VaultExhausted => f.write_str("secret vault has no free slots"),
            Self::McuSuiteForbidden => f.write_str("suite is forbidden on RP2350 MCU"),
            Self::DowngradeRejected => f.write_str("protocol or suite downgrade rejected"),
            Self::InvalidHandle => f.write_str("secret handle is invalid or revoked"),
            Self::InvalidEnvelopeVersion => f.write_str("unsupported PQC envelope version"),
        }
    }
}

impl core::error::Error for CryptoError {}

/// Rejects host-only suites (such as `AES-256-GCM-SIV`) on `RP2350`.
pub const fn validate_suite_for_profile(
    suite: CryptoSuite,
    profile: TargetProfile,
) -> Result<(), CryptoError> {
    if matches!(profile, TargetProfile::McuRp2350)
        && matches!(suite, CryptoSuite::Aes256GcmSivHostOnly)
    {
        return Err(CryptoError::McuSuiteForbidden);
    }
    Ok(())
}

/// Rejects signing attempts with verify-only suites (`SLH-DSA`).
pub const fn validate_sign_suite(
    suite: CryptoSuite,
    profile: TargetProfile,
) -> Result<(), CryptoError> {
    if let Err(err) = validate_suite_for_profile(suite, profile) {
        return Err(err);
    }
    if matches!(suite, CryptoSuite::SlhDsaVerifyOnly) {
        return Err(CryptoError::McuSuiteForbidden);
    }
    Ok(())
}

/// Nine-verb PQC engine seam plus constant-time handle equality (`ct_eq`).
///
/// `seal` omits caller-supplied nonces so engines generate nonces internally.
pub trait PqcEngine {
    fn keygen(
        &mut self,
        suite: CryptoSuite,
        profile: TargetProfile,
    ) -> Result<(KeyHandle, Secret<SignKey>), CryptoError>;

    fn kem_encap(
        &mut self,
        suite: CryptoSuite,
        peer_pk: &[u8],
        ct_out: &mut [u8],
    ) -> Result<(usize, Secret<SharedSecret>), CryptoError>;

    fn kem_decap(
        &mut self,
        suite: CryptoSuite,
        sk: &Secret<KemDecapKey>,
        ct: &[u8],
    ) -> Result<Secret<SharedSecret>, CryptoError>;

    fn sign(
        &mut self,
        suite: CryptoSuite,
        sk: &Secret<SignKey>,
        domain: DomainTag<'_>,
        msg: &[u8],
        sig_out: &mut [u8],
    ) -> Result<usize, CryptoError>;

    fn verify(
        &self,
        suite: CryptoSuite,
        vk: &[u8],
        domain: DomainTag<'_>,
        msg: &[u8],
        sig: &[u8],
    ) -> Result<(), CryptoError>;

    fn seal(
        &mut self,
        suite: CryptoSuite,
        key: &Secret<AeadKey>,
        aad: Aad<'_>,
        plaintext: &[u8],
        out: &mut [u8],
    ) -> Result<usize, CryptoError>;

    fn open(
        &self,
        suite: CryptoSuite,
        key: &Secret<AeadKey>,
        aad: Aad<'_>,
        ciphertext: &[u8],
        out: &mut [u8],
    ) -> Result<usize, CryptoError>;

    fn wrap(
        &mut self,
        suite: CryptoSuite,
        kek: &Secret<AeadKey>,
        aad: Aad<'_>,
        target: &Secret<Seed32>,
        out: &mut [u8],
    ) -> Result<usize, CryptoError>;

    fn unwrap(
        &mut self,
        suite: CryptoSuite,
        kek: &Secret<AeadKey>,
        aad: Aad<'_>,
        wrapped: &[u8],
    ) -> Result<Secret<Seed32>, CryptoError>;

    fn ct_eq(
        &self,
        a: &Secret<SharedSecret>,
        b: &Secret<SharedSecret>,
    ) -> Result<bool, CryptoError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn envelope_header_encode_rejects_invalid_magic_version_or_suite() {
        let mut out = [0u8; PQC_ENVELOPE_HEADER_BYTES];
        let mut bad_magic = PqcEnvelopeHeader::new(CryptoSuite::XWing, 1, 0, 16);
        bad_magic.magic = *b"BAD!";
        assert_eq!(
            bad_magic.encode(&mut out),
            Err(CryptoError::InvalidEnvelopeVersion)
        );

        let mut bad_ver = PqcEnvelopeHeader::new(CryptoSuite::XWing, 1, 0, 16);
        bad_ver.version = 99;
        assert_eq!(
            bad_ver.encode(&mut out),
            Err(CryptoError::InvalidEnvelopeVersion)
        );

        let mut bad_suite = PqcEnvelopeHeader::new(CryptoSuite::XWing, 1, 0, 16);
        bad_suite.suite_id = 0;
        assert_eq!(
            bad_suite.encode(&mut out),
            Err(CryptoError::DowngradeRejected)
        );
    }

    #[test]
    fn domain_tag_rejects_leading_and_trailing_spaces() {
        assert_eq!(
            DomainTag::new(" leading"),
            Err(CryptoError::InvalidDomainTag)
        );
        assert_eq!(
            DomainTag::new("trailing "),
            Err(CryptoError::InvalidDomainTag)
        );
        assert_eq!(DomainTag::new("   "), Err(CryptoError::InvalidDomainTag));
        assert!(DomainTag::new("srx.domain.v1").is_ok());
    }
}
