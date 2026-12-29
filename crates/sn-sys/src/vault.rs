//! Bounded `#![no_std]`, zero-alloc `McuStaticVault` enforcing `SN-INV-01`.
//!
//! Secret key bytes live strictly inside fixed vault slots and never cross the API
//! boundary except sealed under `XChaCha20-Poly1305` with internal conditioned nonces.

use crate::wipe::zeroize_bytes;

use crate::crypto::{
    Aad, AeadKey, COMPSIG_M_PRIME_FIXED_BYTES, COMPSIG_RAND_BYTES, CryptoError, CryptoSuite,
    DomainTag, KemDecapKey, KeyHandle, KeyMeta, PQC_ENVELOPE_HEADER_BYTES, PQC_ENVELOPE_VERSION_V2,
    PqcEngine, PqcEnvelopeHeader, PqcVersionFloor, Secret, Seed32, SharedSecret, SignKey,
    TargetProfile, XCHACHA20_NONCE_BYTES, XCHACHA20_TAG_BYTES, XWING_CT_X_BYTES, XWING_PK_X_BYTES,
    XWING_SS_M_BYTES, ct_eq_bytes, validate_sign_suite, validate_suite_for_profile,
};

use crate::aead::{xchacha20_poly1305_open_parts, xchacha20_poly1305_seal_parts};
use crate::digest::{compsig_prehash_m_prime, hkdf_sha256_expand, hkdf_sha256_extract};
use crate::ed25519::{
    ED25519_PUBLIC_KEY_BYTES, ED25519_SEED_BYTES, ED25519_SIGNATURE_BYTES, ed25519_public_key,
    ed25519_sign, ed25519_verify_compsig_leg,
};
use crate::entropy::{ConditionedEntropy, SiliconStepping};
use crate::mldsa65::{
    COMPSIG_SEED32_BYTES, COMPSIG_SIG_BYTES, COMPSIG_SIGN_RAND_BYTES, COMPSIG_VK_BYTES,
    compsig_keypair_from_seed32, compsig_sign_deterministic, compsig_verify,
};
use crate::mlkem768::{
    MLKEM768_EK_BYTES, MLKEM768_ENCAP_SEED_BYTES, MLKEM768_SEED_BYTES,
    X25519MLKEM768_CLIENT_SHARE_BYTES, X25519MLKEM768_SERVER_SHARE_BYTES, XWING_CT_BYTES,
    XWING_ENCAP_SEED_BYTES, XWING_PK_BYTES, XWING_SEED_BYTES, mlkem768_validate_ek,
    x25519_mlkem768_client_decap, x25519_mlkem768_client_keygen_deterministic,
    x25519_mlkem768_server_encap_deterministic, xwing_decapsulate, xwing_encapsulate_deterministic,
    xwing_keygen_deterministic,
};
use crate::sha3::{sha3_256_digest, shake256_xof, xwing_combine};
use crate::slhdsa::{
    SLHDSA_SHAKE_192S_PK_BYTES, SLHDSA_SHAKE_192S_SIG_BYTES, slhdsa_shake_192s_verify,
};
use crate::x25519::{X25519_KEY_BYTES, x25519_basepoint, x25519_checked};

const SLOT_SECRET_BYTES: usize = 32;

#[derive(Clone, Copy, PartialEq, Eq)]
enum SlotKind {
    Empty,
    AeadKey,
    Seed32,
    SharedSecret,
    KemDecapKey,
    SignKey,
    XWingSeed,
    CompsigSeed,
    X25519MlKem768Seed,
}

#[derive(Clone, Copy)]
struct VaultSlot {
    bytes: [u8; SLOT_SECRET_BYTES],
    generation: u32,
    kind: SlotKind,
    active: bool,
}

impl VaultSlot {
    const EMPTY: Self = Self {
        bytes: [0u8; SLOT_SECRET_BYTES],
        generation: 1,
        kind: SlotKind::Empty,
        active: false,
    };
}

fn is_all_zero(slice: &[u8]) -> bool {
    let mut acc = 0u8;
    for &b in slice {
        acc |= b;
    }
    core::hint::black_box(acc) == 0
}

fn next_generation(current: u32) -> u32 {
    let next = current.wrapping_add(1);
    if next == 0 { 1 } else { next }
}

/// Fixed-capacity static secret vault for `RP2350` MCU and host testing (`ADR-0010`).
pub struct McuStaticVault<const SLOTS: usize> {
    slots: [VaultSlot; SLOTS],
    entropy: ConditionedEntropy,
    profile: TargetProfile,
}

impl<const SLOTS: usize> McuStaticVault<SLOTS> {
    /// Creates an empty vault with an unseeded [`ConditionedEntropy`] source (fail-closed).
    #[must_use]
    pub const fn new(profile: TargetProfile, stepping: SiliconStepping) -> Self {
        Self {
            slots: [VaultSlot::EMPTY; SLOTS],
            entropy: ConditionedEntropy::new(stepping),
            profile,
        }
    }

    /// Mutable access to the vault entropy monitor for TRNG seeding and power-loss resets.
    pub fn entropy_mut(&mut self) -> &mut ConditionedEntropy {
        &mut self.entropy
    }

    #[must_use]
    pub const fn capacity(&self) -> usize {
        SLOTS
    }

    #[must_use]
    pub const fn profile(&self) -> TargetProfile {
        self.profile
    }

    #[must_use]
    pub fn active_slots(&self) -> usize {
        let mut count = 0usize;
        for slot in &self.slots {
            if slot.active {
                count += 1;
            }
        }
        count
    }

    /// Zeroizes all secret slots, advances generations, and clears entropy state (`G17.3`).
    pub fn zeroize_all(&mut self) {
        for slot in &mut self.slots {
            zeroize_bytes(&mut slot.bytes);
            slot.kind = SlotKind::Empty;
            slot.active = false;
            slot.generation = next_generation(slot.generation);
        }
        self.entropy.notify_power_loss();
    }

    fn alloc_slot<T>(
        &mut self,
        kind: SlotKind,
        secret_bytes: &[u8; SLOT_SECRET_BYTES],
    ) -> Result<Secret<T>, CryptoError> {
        if is_all_zero(secret_bytes) {
            return Err(CryptoError::VerificationFailed);
        }
        for (idx, slot) in self.slots.iter_mut().enumerate() {
            if !slot.active {
                let idx_u32 = u32::try_from(idx).map_err(|_| CryptoError::VaultExhausted)?;
                let handle = Secret::from_slab_handle(idx_u32, slot.generation)
                    .ok_or(CryptoError::InvalidHandle)?;
                slot.bytes.copy_from_slice(secret_bytes);
                slot.kind = kind;
                slot.active = true;
                return Ok(handle);
            }
        }
        Err(CryptoError::VaultExhausted)
    }

    fn has_free_slot(&self) -> bool {
        self.slots.iter().any(|slot| !slot.active)
    }

    fn require_ready_free_slot(&self) -> Result<(), CryptoError> {
        if !self.entropy.is_ready() {
            return Err(CryptoError::EntropyFault);
        }
        if !self.has_free_slot() {
            return Err(CryptoError::VaultExhausted);
        }
        Ok(())
    }

    fn get_slot_bytes(
        &self,
        index: u32,
        generation: u32,
        expected_kind: SlotKind,
    ) -> Result<&[u8; SLOT_SECRET_BYTES], CryptoError> {
        let idx = usize::try_from(index).map_err(|_| CryptoError::InvalidHandle)?;
        let slot = self.slots.get(idx).ok_or(CryptoError::InvalidHandle)?;
        if !slot.active || slot.generation != generation || slot.kind != expected_kind {
            return Err(CryptoError::InvalidHandle);
        }
        Ok(&slot.bytes)
    }

    fn revoke_slot(
        &mut self,
        index: u32,
        generation: u32,
        expected_kind: SlotKind,
    ) -> Result<(), CryptoError> {
        let idx = usize::try_from(index).map_err(|_| CryptoError::InvalidHandle)?;
        let slot = self.slots.get_mut(idx).ok_or(CryptoError::InvalidHandle)?;
        if !slot.active || slot.generation != generation || slot.kind != expected_kind {
            return Err(CryptoError::InvalidHandle);
        }
        zeroize_bytes(&mut slot.bytes);
        slot.active = false;
        slot.kind = SlotKind::Empty;
        slot.generation = next_generation(slot.generation);
        Ok(())
    }

    fn check_aead_suite(&self, suite: CryptoSuite) -> Result<(), CryptoError> {
        validate_suite_for_profile(suite, self.profile)?;
        if !matches!(suite, CryptoSuite::XChaCha20Poly1305) {
            return Err(CryptoError::DowngradeRejected);
        }
        Ok(())
    }

    fn check_compsig_suite(&self, suite: CryptoSuite) -> Result<(), CryptoError> {
        validate_sign_suite(suite, self.profile)?;
        if !matches!(suite, CryptoSuite::MlDsa65Ed25519Sha512) {
            return Err(CryptoError::DowngradeRejected);
        }
        Ok(())
    }

    fn fill_conditioned_or_zeroize(&mut self, out: &mut [u8]) -> Result<(), CryptoError> {
        if let Err(err) = self.entropy.fill_conditioned_bytes(out) {
            zeroize_bytes(out);
            return Err(err);
        }
        Ok(())
    }

    /// Generates a fresh 32-byte AEAD key inside the vault.
    pub fn generate_aead_key(&mut self) -> Result<Secret<AeadKey>, CryptoError> {
        self.require_ready_free_slot()?;
        let mut raw = [0u8; SLOT_SECRET_BYTES];
        self.fill_conditioned_or_zeroize(&mut raw)?;
        let res = self.alloc_slot(SlotKind::AeadKey, &raw);
        zeroize_bytes(&mut raw);
        res
    }

    /// Generates a fresh 32-byte wrapped seed inside the vault.
    pub fn generate_seed32(&mut self) -> Result<Secret<Seed32>, CryptoError> {
        self.require_ready_free_slot()?;
        let mut raw = [0u8; SLOT_SECRET_BYTES];
        self.fill_conditioned_or_zeroize(&mut raw)?;
        let res = self.alloc_slot(SlotKind::Seed32, &raw);
        zeroize_bytes(&mut raw);
        res
    }

    /// Stores a combined shared secret (for example from `xwing_combine`) behind an opaque handle.
    pub fn import_shared_secret(
        &mut self,
        bytes: &[u8; SLOT_SECRET_BYTES],
    ) -> Result<Secret<SharedSecret>, CryptoError> {
        if is_all_zero(bytes) {
            return Err(CryptoError::VerificationFailed);
        }
        self.alloc_slot(SlotKind::SharedSecret, bytes)
    }

    /// Generates an `Ed25519` keypair storing the 32-byte seed inside the vault.
    pub fn generate_ed25519_keypair(
        &mut self,
    ) -> Result<([u8; ED25519_PUBLIC_KEY_BYTES], Secret<SignKey>), CryptoError> {
        self.require_ready_free_slot()?;
        let mut seed = [0u8; ED25519_SEED_BYTES];
        self.fill_conditioned_or_zeroize(&mut seed)?;
        let pk = ed25519_public_key(&seed);
        let res = self.alloc_slot(SlotKind::SignKey, &seed);
        zeroize_bytes(&mut seed);
        res.map(|handle| (pk, handle))
    }

    /// Signs `msg` using the vault-stored `Ed25519` seed without exposing key bytes.
    pub fn sign_ed25519(
        &self,
        sk: &Secret<SignKey>,
        msg: &[u8],
    ) -> Result<[u8; ED25519_SIGNATURE_BYTES], CryptoError> {
        let seed = self.get_slot_bytes(sk.index(), sk.generation(), SlotKind::SignKey)?;
        Ok(ed25519_sign(seed, msg))
    }

    /// Signs the classical `Ed25519` leg of `ADR-0010` `COMPSIG-MLDSA65-Ed25519-SHA512`.
    ///
    /// Draws a fresh 32-byte randomizer `r` from conditioned entropy after validating `suite` and `sk`.
    pub fn sign_compsig_ed25519_leg(
        &mut self,
        suite: CryptoSuite,
        sk: &Secret<SignKey>,
        ctx: DomainTag<'_>,
        msg: &[u8],
    ) -> Result<([u8; COMPSIG_RAND_BYTES], [u8; ED25519_SIGNATURE_BYTES]), CryptoError> {
        self.check_compsig_suite(suite)?;
        let mut seed = *self.get_slot_bytes(sk.index(), sk.generation(), SlotKind::SignKey)?;
        let mut r = [0u8; COMPSIG_RAND_BYTES];
        let mut m_prime_buf = [0u8; COMPSIG_M_PRIME_FIXED_BYTES + 64];
        let res = match self.fill_conditioned_or_zeroize(&mut r) {
            Ok(()) => {
                match compsig_prehash_m_prime(msg, ctx.as_str().as_bytes(), &r, &mut m_prime_buf) {
                    Ok(m_prime_len) => Ok((r, ed25519_sign(&seed, &m_prime_buf[..m_prime_len]))),
                    Err(err) => {
                        zeroize_bytes(&mut r);
                        Err(err)
                    }
                }
            }
            Err(err) => Err(err),
        };
        zeroize_bytes(&mut seed);
        zeroize_bytes(&mut m_prime_buf);
        res
    }

    /// Verifies the classical `Ed25519` leg of `ADR-0010` `COMPSIG-MLDSA65-Ed25519-SHA512`.
    pub fn verify_compsig_ed25519_leg(
        &self,
        suite: CryptoSuite,
        vk: &[u8; ED25519_PUBLIC_KEY_BYTES],
        ctx: DomainTag<'_>,
        r: &[u8; COMPSIG_RAND_BYTES],
        msg: &[u8],
        sig: &[u8; ED25519_SIGNATURE_BYTES],
    ) -> Result<(), CryptoError> {
        validate_suite_for_profile(suite, self.profile)?;
        if !matches!(suite, CryptoSuite::MlDsa65Ed25519Sha512) {
            return Err(CryptoError::DowngradeRejected);
        }
        ed25519_verify_compsig_leg(vk, ctx, r, msg, sig)
    }

    /// Generates a full hybrid `COMPSIG` (`ML-DSA-65` + `Ed25519`) keypair inside the vault.
    pub fn generate_compsig_keypair(
        &mut self,
    ) -> Result<([u8; COMPSIG_VK_BYTES], Secret<SignKey>), CryptoError> {
        self.require_ready_free_slot()?;
        let mut seed = [0u8; COMPSIG_SEED32_BYTES];
        self.fill_conditioned_or_zeroize(&mut seed)?;
        let (vk, mut sk) = compsig_keypair_from_seed32(&seed);
        zeroize_bytes(&mut sk);
        let res = self.alloc_slot(SlotKind::CompsigSeed, &seed);
        zeroize_bytes(&mut seed);
        res.map(|handle| (vk, handle))
    }

    /// Signs `msg` with context `ctx` using full hybrid `COMPSIG` stored in the vault.
    pub fn sign_compsig(
        &mut self,
        suite: CryptoSuite,
        sk: &Secret<SignKey>,
        ctx: DomainTag<'_>,
        msg: &[u8],
    ) -> Result<[u8; COMPSIG_SIG_BYTES], CryptoError> {
        self.check_compsig_suite(suite)?;
        let mut seed = *self.get_slot_bytes(sk.index(), sk.generation(), SlotKind::CompsigSeed)?;
        let mut rand64 = [0u8; COMPSIG_SIGN_RAND_BYTES];
        if let Err(err) = self.fill_conditioned_or_zeroize(&mut rand64) {
            zeroize_bytes(&mut seed);
            return Err(err);
        }
        let (_, mut full_sk) = compsig_keypair_from_seed32(&seed);
        zeroize_bytes(&mut seed);
        let res = compsig_sign_deterministic(&full_sk, msg, ctx.as_str().as_bytes(), &rand64);
        zeroize_bytes(&mut full_sk);
        zeroize_bytes(&mut rand64);
        res
    }

    /// Verifies a full hybrid `COMPSIG` signature (`r || mldsa_sig || ed_sig`).
    pub fn verify_compsig(
        &self,
        suite: CryptoSuite,
        vk: &[u8; COMPSIG_VK_BYTES],
        ctx: DomainTag<'_>,
        msg: &[u8],
        sig: &[u8; COMPSIG_SIG_BYTES],
    ) -> Result<(), CryptoError> {
        validate_suite_for_profile(suite, self.profile)?;
        if !matches!(suite, CryptoSuite::MlDsa65Ed25519Sha512) {
            return Err(CryptoError::DowngradeRejected);
        }
        compsig_verify(vk, msg, ctx.as_str().as_bytes(), sig)
    }

    /// Revokes and zeroizes a full hybrid `COMPSIG` seed handle, advancing the slot generation.
    pub fn revoke_compsig_key(&mut self, handle: Secret<SignKey>) -> Result<(), CryptoError> {
        self.revoke_slot(handle.index(), handle.generation(), SlotKind::CompsigSeed)
    }

    /// Generates a full hybrid `X-Wing` (`ML-KEM-768` + `X25519`) keypair inside the vault.
    pub fn generate_xwing_keypair(
        &mut self,
    ) -> Result<([u8; XWING_PK_BYTES], Secret<KemDecapKey>), CryptoError> {
        self.require_ready_free_slot()?;
        let mut seed = [0u8; XWING_SEED_BYTES];
        self.fill_conditioned_or_zeroize(&mut seed)?;
        let pk = xwing_keygen_deterministic(&seed);
        let res = self.alloc_slot(SlotKind::XWingSeed, &seed);
        zeroize_bytes(&mut seed);
        res.map(|handle| (pk, handle))
    }

    /// Encapsulates a full hybrid `X-Wing` ciphertext and stores the shared secret in the vault.
    pub fn xwing_encapsulate(
        &mut self,
        peer_pk: &[u8; XWING_PK_BYTES],
    ) -> Result<([u8; XWING_CT_BYTES], Secret<SharedSecret>), CryptoError> {
        self.require_ready_free_slot()?;
        let ek_m: &[u8; MLKEM768_EK_BYTES] = peer_pk[..MLKEM768_EK_BYTES]
            .try_into()
            .map_err(|_| CryptoError::VerificationFailed)?;
        let pk_x = &peer_pk[MLKEM768_EK_BYTES..];
        if is_all_zero(ek_m) || is_all_zero(pk_x) || !mlkem768_validate_ek(ek_m) {
            return Err(CryptoError::VerificationFailed);
        }
        let mut eseed = [0u8; XWING_ENCAP_SEED_BYTES];
        self.fill_conditioned_or_zeroize(&mut eseed)?;
        let enc_res = xwing_encapsulate_deterministic(peer_pk, &eseed);
        zeroize_bytes(&mut eseed);
        let (ct, mut ss) = enc_res?;
        let res = self.alloc_slot(SlotKind::SharedSecret, &ss);
        zeroize_bytes(&mut ss);
        res.map(|handle| (ct, handle))
    }

    /// Decapsulates a full hybrid `X-Wing` ciphertext using a vault-stored seed handle.
    pub fn xwing_decapsulate(
        &mut self,
        sk: &Secret<KemDecapKey>,
        ct: &[u8; XWING_CT_BYTES],
    ) -> Result<Secret<SharedSecret>, CryptoError> {
        let _ = self.get_slot_bytes(sk.index(), sk.generation(), SlotKind::XWingSeed)?;
        if !self.has_free_slot() {
            return Err(CryptoError::VaultExhausted);
        }
        let mut seed = *self.get_slot_bytes(sk.index(), sk.generation(), SlotKind::XWingSeed)?;
        let mut ss = xwing_decapsulate(&seed, ct);
        zeroize_bytes(&mut seed);
        let res = self.alloc_slot(SlotKind::SharedSecret, &ss);
        zeroize_bytes(&mut ss);
        res
    }

    /// Revokes and zeroizes an `X-Wing` seed handle, advancing the slot generation.
    pub fn revoke_xwing_key(&mut self, handle: Secret<KemDecapKey>) -> Result<(), CryptoError> {
        self.revoke_slot(handle.index(), handle.generation(), SlotKind::XWingSeed)
    }

    fn expand_x25519_mlkem768_seed(
        seed32: &[u8; SLOT_SECRET_BYTES],
    ) -> ([u8; MLKEM768_SEED_BYTES], [u8; X25519_KEY_BYTES]) {
        let mut expanded = [0u8; MLKEM768_SEED_BYTES + X25519_KEY_BYTES];
        shake256_xof(seed32, &mut expanded);
        let mut mlkem_seed = [0u8; MLKEM768_SEED_BYTES];
        let mut x_sk = [0u8; X25519_KEY_BYTES];
        mlkem_seed.copy_from_slice(&expanded[..MLKEM768_SEED_BYTES]);
        x_sk.copy_from_slice(&expanded[MLKEM768_SEED_BYTES..]);
        zeroize_bytes(&mut expanded);
        (mlkem_seed, x_sk)
    }

    /// Generates an `RFC 10024` `X25519MLKEM768` client share storing a 32-byte seed in the vault.
    pub fn generate_x25519_mlkem768_client_share(
        &mut self,
    ) -> Result<([u8; X25519MLKEM768_CLIENT_SHARE_BYTES], Secret<KemDecapKey>), CryptoError> {
        self.require_ready_free_slot()?;
        let mut seed = [0u8; SLOT_SECRET_BYTES];
        self.fill_conditioned_or_zeroize(&mut seed)?;
        let (mut mlkem_seed, mut x_sk) = Self::expand_x25519_mlkem768_seed(&seed);
        let (client_share, mut dk) =
            x25519_mlkem768_client_keygen_deterministic(&mlkem_seed, &x_sk);
        zeroize_bytes(&mut mlkem_seed);
        zeroize_bytes(&mut x_sk);
        zeroize_bytes(&mut dk);
        let res = self.alloc_slot(SlotKind::X25519MlKem768Seed, &seed);
        zeroize_bytes(&mut seed);
        res.map(|handle| (client_share, handle))
    }

    /// Encapsulates an `RFC 10024` `X25519MLKEM768` server share and derives an opaque `AeadKey`.
    pub fn x25519_mlkem768_server_encap_to_aead_key(
        &mut self,
        client_share: &[u8; X25519MLKEM768_CLIENT_SHARE_BYTES],
        salt: &[u8],
        info: &[u8],
    ) -> Result<([u8; X25519MLKEM768_SERVER_SHARE_BYTES], Secret<AeadKey>), CryptoError> {
        self.require_ready_free_slot()?;
        let ek: &[u8; MLKEM768_EK_BYTES] = client_share[..MLKEM768_EK_BYTES]
            .try_into()
            .map_err(|_| CryptoError::VerificationFailed)?;
        let client_x_pk = &client_share[MLKEM768_EK_BYTES..];
        if is_all_zero(ek) || is_all_zero(client_x_pk) || !mlkem768_validate_ek(ek) {
            return Err(CryptoError::VerificationFailed);
        }
        let mut encap_seed = [0u8; MLKEM768_ENCAP_SEED_BYTES];
        self.fill_conditioned_or_zeroize(&mut encap_seed)?;
        let mut server_x_sk = [0u8; X25519_KEY_BYTES];
        if let Err(err) = self.fill_conditioned_or_zeroize(&mut server_x_sk) {
            zeroize_bytes(&mut encap_seed);
            return Err(err);
        }
        let enc_res =
            x25519_mlkem768_server_encap_deterministic(client_share, &encap_seed, &server_x_sk);
        zeroize_bytes(&mut encap_seed);
        zeroize_bytes(&mut server_x_sk);
        let (server_share, mut ss64) = enc_res?;

        let mut prk = hkdf_sha256_extract(salt, &ss64);
        zeroize_bytes(&mut ss64);
        let mut key_out = [0u8; SLOT_SECRET_BYTES];
        let expand_res = hkdf_sha256_expand(&prk, info, &mut key_out);
        zeroize_bytes(&mut prk);
        let res = match expand_res {
            Ok(()) => self.alloc_slot(SlotKind::AeadKey, &key_out),
            Err(e) => Err(e),
        };
        zeroize_bytes(&mut key_out);
        res.map(|handle| (server_share, handle))
    }

    /// Decapsulates an `RFC 10024` `X25519MLKEM768` server share into an opaque `AeadKey`.
    pub fn x25519_mlkem768_client_decap_to_aead_key(
        &mut self,
        sk: &Secret<KemDecapKey>,
        server_share: &[u8; X25519MLKEM768_SERVER_SHARE_BYTES],
        salt: &[u8],
        info: &[u8],
    ) -> Result<Secret<AeadKey>, CryptoError> {
        let _ = self.get_slot_bytes(sk.index(), sk.generation(), SlotKind::X25519MlKem768Seed)?;
        if !self.has_free_slot() {
            return Err(CryptoError::VaultExhausted);
        }
        let mut seed =
            *self.get_slot_bytes(sk.index(), sk.generation(), SlotKind::X25519MlKem768Seed)?;
        let (mut mlkem_seed, mut x_sk) = Self::expand_x25519_mlkem768_seed(&seed);
        zeroize_bytes(&mut seed);
        let (_share, mut dk) = x25519_mlkem768_client_keygen_deterministic(&mlkem_seed, &x_sk);
        zeroize_bytes(&mut mlkem_seed);
        let ss_res = x25519_mlkem768_client_decap(&dk, &x_sk, server_share);
        zeroize_bytes(&mut dk);
        zeroize_bytes(&mut x_sk);
        let mut ss64 = ss_res?;

        let mut prk = hkdf_sha256_extract(salt, &ss64);
        zeroize_bytes(&mut ss64);
        let mut key_out = [0u8; SLOT_SECRET_BYTES];
        let expand_res = hkdf_sha256_expand(&prk, info, &mut key_out);
        zeroize_bytes(&mut prk);
        let res = match expand_res {
            Ok(()) => self.alloc_slot(SlotKind::AeadKey, &key_out),
            Err(e) => Err(e),
        };
        zeroize_bytes(&mut key_out);
        res
    }

    /// Revokes and zeroizes an `X25519MLKEM768` seed handle, advancing the slot generation.
    pub fn revoke_x25519_mlkem768_key(
        &mut self,
        handle: Secret<KemDecapKey>,
    ) -> Result<(), CryptoError> {
        self.revoke_slot(
            handle.index(),
            handle.generation(),
            SlotKind::X25519MlKem768Seed,
        )
    }

    /// Generates an `X25519` keypair storing the private scalar inside the vault.
    pub fn generate_x25519_keypair(
        &mut self,
    ) -> Result<([u8; X25519_KEY_BYTES], Secret<KemDecapKey>), CryptoError> {
        self.require_ready_free_slot()?;
        let mut sk = [0u8; X25519_KEY_BYTES];
        self.fill_conditioned_or_zeroize(&mut sk)?;
        let pk = x25519_basepoint(&sk);
        let res = self.alloc_slot(SlotKind::KemDecapKey, &sk);
        zeroize_bytes(&mut sk);
        res.map(|handle| (pk, handle))
    }

    /// Runs constant-time `X25519` DH, rejecting low-order peer points.
    pub fn x25519_dh(
        &mut self,
        sk: &Secret<KemDecapKey>,
        peer_pk: &[u8; X25519_KEY_BYTES],
    ) -> Result<Secret<SharedSecret>, CryptoError> {
        let _ = self.get_slot_bytes(sk.index(), sk.generation(), SlotKind::KemDecapKey)?;
        if !self.has_free_slot() {
            return Err(CryptoError::VaultExhausted);
        }
        let mut sk_bytes =
            *self.get_slot_bytes(sk.index(), sk.generation(), SlotKind::KemDecapKey)?;
        let ss_res = x25519_checked(&sk_bytes, peer_pk);
        zeroize_bytes(&mut sk_bytes);
        let mut ss = ss_res?;
        let res = self.alloc_slot(SlotKind::SharedSecret, &ss);
        zeroize_bytes(&mut ss);
        res
    }

    /// Encapsulates the `X25519` leg and combines with `mlkem_ss` per `X-Wing` (`ADR-0010`).
    pub fn xwing_encap_x25519_combine(
        &mut self,
        mlkem_ss: &[u8; XWING_SS_M_BYTES],
        peer_x_pk: &[u8; XWING_PK_X_BYTES],
    ) -> Result<([u8; XWING_CT_X_BYTES], Secret<SharedSecret>), CryptoError> {
        if is_all_zero(mlkem_ss) || is_all_zero(peer_x_pk) {
            return Err(CryptoError::VerificationFailed);
        }
        self.require_ready_free_slot()?;
        let mut eph_sk = [0u8; X25519_KEY_BYTES];
        self.fill_conditioned_or_zeroize(&mut eph_sk)?;
        let ct_x = x25519_basepoint(&eph_sk);
        let ss_x_res = x25519_checked(&eph_sk, peer_x_pk);
        zeroize_bytes(&mut eph_sk);
        let mut ss_x = ss_x_res?;
        let mut combined = xwing_combine(mlkem_ss, &ss_x, &ct_x, peer_x_pk);
        zeroize_bytes(&mut ss_x);
        if is_all_zero(&combined) {
            zeroize_bytes(&mut combined);
            return Err(CryptoError::VerificationFailed);
        }
        let res = self.alloc_slot(SlotKind::SharedSecret, &combined);
        zeroize_bytes(&mut combined);
        res.map(|handle| (ct_x, handle))
    }

    /// Decapsulates the `X25519` leg and combines with `mlkem_ss` per `X-Wing` (`ADR-0010`).
    pub fn xwing_decap_x25519_combine(
        &mut self,
        mlkem_ss: &[u8; XWING_SS_M_BYTES],
        x_sk: &Secret<KemDecapKey>,
        ct_x: &[u8; XWING_CT_X_BYTES],
        own_x_pk: &[u8; XWING_PK_X_BYTES],
    ) -> Result<Secret<SharedSecret>, CryptoError> {
        if is_all_zero(mlkem_ss) || is_all_zero(ct_x) || is_all_zero(own_x_pk) {
            return Err(CryptoError::VerificationFailed);
        }
        let _ = self.get_slot_bytes(x_sk.index(), x_sk.generation(), SlotKind::KemDecapKey)?;
        if !self.has_free_slot() {
            return Err(CryptoError::VaultExhausted);
        }
        let mut sk_bytes =
            *self.get_slot_bytes(x_sk.index(), x_sk.generation(), SlotKind::KemDecapKey)?;
        let ss_x_res = x25519_checked(&sk_bytes, ct_x);
        zeroize_bytes(&mut sk_bytes);
        let mut ss_x = ss_x_res?;
        let mut combined = xwing_combine(mlkem_ss, &ss_x, ct_x, own_x_pk);
        zeroize_bytes(&mut ss_x);
        if is_all_zero(&combined) {
            zeroize_bytes(&mut combined);
            return Err(CryptoError::VerificationFailed);
        }
        let res = self.alloc_slot(SlotKind::SharedSecret, &combined);
        zeroize_bytes(&mut combined);
        res
    }

    /// Derives an opaque `AeadKey` from a vault `SharedSecret` via `HKDF-SHA256`.
    pub fn derive_aead_key_from_shared(
        &mut self,
        shared: &Secret<SharedSecret>,
        salt: &[u8],
        info: &[u8],
    ) -> Result<Secret<AeadKey>, CryptoError> {
        let _ = self.get_slot_bytes(shared.index(), shared.generation(), SlotKind::SharedSecret)?;
        if !self.has_free_slot() {
            return Err(CryptoError::VaultExhausted);
        }
        let mut shared_bytes =
            *self.get_slot_bytes(shared.index(), shared.generation(), SlotKind::SharedSecret)?;
        let mut prk = hkdf_sha256_extract(salt, &shared_bytes);
        zeroize_bytes(&mut shared_bytes);
        let mut key_out = [0u8; SLOT_SECRET_BYTES];
        let expand_res = hkdf_sha256_expand(&prk, info, &mut key_out);
        zeroize_bytes(&mut prk);
        let res = match expand_res {
            Ok(()) => self.alloc_slot(SlotKind::AeadKey, &key_out),
            Err(e) => Err(e),
        };
        zeroize_bytes(&mut key_out);
        res
    }

    /// Seals `plaintext` with an internal conditioned 24-byte nonce (`out = nonce || ct || tag`).
    pub fn seal(
        &mut self,
        suite: CryptoSuite,
        key: &Secret<AeadKey>,
        aad: Aad<'_>,
        plaintext: &[u8],
        out: &mut [u8],
    ) -> Result<usize, CryptoError> {
        self.check_aead_suite(suite)?;
        let need = XCHACHA20_NONCE_BYTES
            .checked_add(plaintext.len())
            .and_then(|n| n.checked_add(XCHACHA20_TAG_BYTES))
            .ok_or(CryptoError::BufferTooSmall)?;
        if out.len() < need {
            return Err(CryptoError::BufferTooSmall);
        }
        let mut key_bytes =
            *self.get_slot_bytes(key.index(), key.generation(), SlotKind::AeadKey)?;
        let mut nonce = [0u8; XCHACHA20_NONCE_BYTES];
        let nonce_res = self.fill_conditioned_or_zeroize(&mut nonce);
        let res = match nonce_res {
            Ok(()) => {
                out[..XCHACHA20_NONCE_BYTES].copy_from_slice(&nonce);
                match xchacha20_poly1305_seal_parts(
                    &key_bytes,
                    &nonce,
                    b"",
                    aad.as_bytes(),
                    plaintext,
                    &mut out[XCHACHA20_NONCE_BYTES..],
                ) {
                    Ok(n) => Ok(n + XCHACHA20_NONCE_BYTES),
                    Err(e) => {
                        zeroize_bytes(&mut out[..need]);
                        Err(e)
                    }
                }
            }
            Err(e) => Err(e),
        };
        zeroize_bytes(&mut key_bytes);
        zeroize_bytes(&mut nonce);
        res
    }

    /// Opens `ciphertext = nonce || ct || tag` under `key`, verifying tag before decrypting.
    pub fn open(
        &self,
        suite: CryptoSuite,
        key: &Secret<AeadKey>,
        aad: Aad<'_>,
        ciphertext: &[u8],
        out: &mut [u8],
    ) -> Result<usize, CryptoError> {
        let res = (|| {
            self.check_aead_suite(suite)?;
            if ciphertext.len() < XCHACHA20_NONCE_BYTES + XCHACHA20_TAG_BYTES {
                return Err(CryptoError::VerificationFailed);
            }
            let key_bytes =
                self.get_slot_bytes(key.index(), key.generation(), SlotKind::AeadKey)?;
            let mut nonce = [0u8; XCHACHA20_NONCE_BYTES];
            nonce.copy_from_slice(&ciphertext[..XCHACHA20_NONCE_BYTES]);
            xchacha20_poly1305_open_parts(
                key_bytes,
                &nonce,
                b"",
                aad.as_bytes(),
                &ciphertext[XCHACHA20_NONCE_BYTES..],
                out,
            )
        })();
        if res.is_err() {
            zeroize_bytes(out);
        }
        res
    }

    /// Seals `plaintext` into a framed `ADR-0010` envelope v1 (`header || nonce || ct || tag`).
    pub fn seal_envelope(
        &mut self,
        suite: CryptoSuite,
        key_id: u64,
        key: &Secret<AeadKey>,
        aad: Aad<'_>,
        plaintext: &[u8],
        out: &mut [u8],
    ) -> Result<usize, CryptoError> {
        self.check_aead_suite(suite)?;
        let ct_total = XCHACHA20_NONCE_BYTES
            .checked_add(plaintext.len())
            .and_then(|n| n.checked_add(XCHACHA20_TAG_BYTES))
            .ok_or(CryptoError::BufferTooSmall)?;
        let total = PQC_ENVELOPE_HEADER_BYTES
            .checked_add(ct_total)
            .ok_or(CryptoError::BufferTooSmall)?;
        if out.len() < total {
            return Err(CryptoError::BufferTooSmall);
        }
        let aad_len_u32 =
            u32::try_from(aad.as_bytes().len()).map_err(|_| CryptoError::BufferTooSmall)?;
        let ct_len_u32 = u32::try_from(ct_total).map_err(|_| CryptoError::BufferTooSmall)?;
        let hdr = PqcEnvelopeHeader::new(suite, key_id, aad_len_u32, ct_len_u32);
        let mut hdr_wire = [0u8; PQC_ENVELOPE_HEADER_BYTES];
        hdr.encode(&mut hdr_wire)?;

        let mut key_bytes =
            *self.get_slot_bytes(key.index(), key.generation(), SlotKind::AeadKey)?;
        let mut nonce = [0u8; XCHACHA20_NONCE_BYTES];
        let nonce_res = self.fill_conditioned_or_zeroize(&mut nonce);
        let res = match nonce_res {
            Ok(()) => {
                out[..PQC_ENVELOPE_HEADER_BYTES].copy_from_slice(&hdr_wire);
                let body_start = PQC_ENVELOPE_HEADER_BYTES;
                out[body_start..body_start + XCHACHA20_NONCE_BYTES].copy_from_slice(&nonce);
                match xchacha20_poly1305_seal_parts(
                    &key_bytes,
                    &nonce,
                    &hdr_wire,
                    aad.as_bytes(),
                    plaintext,
                    &mut out[body_start + XCHACHA20_NONCE_BYTES..],
                ) {
                    Ok(n) => Ok(PQC_ENVELOPE_HEADER_BYTES + XCHACHA20_NONCE_BYTES + n),
                    Err(e) => {
                        zeroize_bytes(&mut out[..total]);
                        Err(e)
                    }
                }
            }
            Err(e) => Err(e),
        };
        zeroize_bytes(&mut key_bytes);
        zeroize_bytes(&mut nonce);
        res
    }

    /// Validates and opens an `ADR-0010` envelope v1 authenticating `header || aad`.
    pub fn open_envelope(
        &self,
        key: &Secret<AeadKey>,
        aad: Aad<'_>,
        envelope: &[u8],
        out: &mut [u8],
    ) -> Result<(PqcEnvelopeHeader, usize), CryptoError> {
        let res = (|| {
            let hdr = PqcEnvelopeHeader::decode(envelope, self.profile)?;
            let suite = CryptoSuite::from_wire_id(hdr.suite_id)?;
            self.check_aead_suite(suite)?;
            let ct_len =
                usize::try_from(hdr.ct_len).map_err(|_| CryptoError::VerificationFailed)?;
            let aad_len =
                usize::try_from(hdr.aad_len).map_err(|_| CryptoError::VerificationFailed)?;
            if envelope.len() != PQC_ENVELOPE_HEADER_BYTES.saturating_add(ct_len)
                || aad.as_bytes().len() != aad_len
                || ct_len < XCHACHA20_NONCE_BYTES + XCHACHA20_TAG_BYTES
            {
                return Err(CryptoError::VerificationFailed);
            }
            let key_bytes =
                self.get_slot_bytes(key.index(), key.generation(), SlotKind::AeadKey)?;
            let hdr_wire = &envelope[..PQC_ENVELOPE_HEADER_BYTES];
            let body = &envelope[PQC_ENVELOPE_HEADER_BYTES..];
            let mut nonce = [0u8; XCHACHA20_NONCE_BYTES];
            nonce.copy_from_slice(&body[..XCHACHA20_NONCE_BYTES]);
            let plain_len = xchacha20_poly1305_open_parts(
                key_bytes,
                &nonce,
                hdr_wire,
                aad.as_bytes(),
                &body[XCHACHA20_NONCE_BYTES..],
                out,
            )?;
            Ok((hdr, plain_len))
        })();
        if res.is_err() {
            zeroize_bytes(out);
        }
        res
    }

    /// Seals `plaintext` into a framed `ADR-0010` envelope v2 (`header_v2 || nonce || ct || tag`).
    pub fn seal_envelope_v2(
        &mut self,
        suite: CryptoSuite,
        key_id: u64,
        key: &Secret<AeadKey>,
        aad: Aad<'_>,
        plaintext: &[u8],
        out: &mut [u8],
    ) -> Result<usize, CryptoError> {
        self.check_aead_suite(suite)?;
        let ct_total = XCHACHA20_NONCE_BYTES
            .checked_add(plaintext.len())
            .and_then(|n| n.checked_add(XCHACHA20_TAG_BYTES))
            .ok_or(CryptoError::BufferTooSmall)?;
        let total = PQC_ENVELOPE_HEADER_BYTES
            .checked_add(ct_total)
            .ok_or(CryptoError::BufferTooSmall)?;
        if out.len() < total {
            return Err(CryptoError::BufferTooSmall);
        }
        let aad_len_u32 =
            u32::try_from(aad.as_bytes().len()).map_err(|_| CryptoError::BufferTooSmall)?;
        let ct_len_u32 = u32::try_from(ct_total).map_err(|_| CryptoError::BufferTooSmall)?;
        let hdr = PqcEnvelopeHeader::new_v2(suite, key_id, aad_len_u32, ct_len_u32);
        let mut hdr_wire = [0u8; PQC_ENVELOPE_HEADER_BYTES];
        hdr.encode(&mut hdr_wire)?;

        let mut key_bytes =
            *self.get_slot_bytes(key.index(), key.generation(), SlotKind::AeadKey)?;
        let mut nonce = [0u8; XCHACHA20_NONCE_BYTES];
        let nonce_res = self.fill_conditioned_or_zeroize(&mut nonce);
        let res = match nonce_res {
            Ok(()) => {
                out[..PQC_ENVELOPE_HEADER_BYTES].copy_from_slice(&hdr_wire);
                let body_start = PQC_ENVELOPE_HEADER_BYTES;
                out[body_start..body_start + XCHACHA20_NONCE_BYTES].copy_from_slice(&nonce);
                match xchacha20_poly1305_seal_parts(
                    &key_bytes,
                    &nonce,
                    &hdr_wire,
                    aad.as_bytes(),
                    plaintext,
                    &mut out[body_start + XCHACHA20_NONCE_BYTES..],
                ) {
                    Ok(n) => Ok(PQC_ENVELOPE_HEADER_BYTES + XCHACHA20_NONCE_BYTES + n),
                    Err(e) => {
                        zeroize_bytes(&mut out[..total]);
                        Err(e)
                    }
                }
            }
            Err(e) => Err(e),
        };
        zeroize_bytes(&mut key_bytes);
        zeroize_bytes(&mut nonce);
        res
    }

    /// Validates and opens a v1/v2 envelope, ratcheting `floor` only after AEAD authentication.
    pub fn open_envelope_with_floor(
        &self,
        floor: &mut PqcVersionFloor,
        key: &Secret<AeadKey>,
        aad: Aad<'_>,
        envelope: &[u8],
        out: &mut [u8],
    ) -> Result<(PqcEnvelopeHeader, usize), CryptoError> {
        let res = (|| {
            let hdr = PqcEnvelopeHeader::decode_with_floor(envelope, self.profile, *floor)?;
            let suite = CryptoSuite::from_wire_id(hdr.suite_id)?;
            self.check_aead_suite(suite)?;
            let ct_len =
                usize::try_from(hdr.ct_len).map_err(|_| CryptoError::VerificationFailed)?;
            let aad_len =
                usize::try_from(hdr.aad_len).map_err(|_| CryptoError::VerificationFailed)?;
            if envelope.len() != PQC_ENVELOPE_HEADER_BYTES.saturating_add(ct_len)
                || aad.as_bytes().len() != aad_len
                || ct_len < XCHACHA20_NONCE_BYTES + XCHACHA20_TAG_BYTES
            {
                return Err(CryptoError::VerificationFailed);
            }
            let key_bytes =
                self.get_slot_bytes(key.index(), key.generation(), SlotKind::AeadKey)?;
            let hdr_wire = &envelope[..PQC_ENVELOPE_HEADER_BYTES];
            let body = &envelope[PQC_ENVELOPE_HEADER_BYTES..];
            let mut nonce = [0u8; XCHACHA20_NONCE_BYTES];
            nonce.copy_from_slice(&body[..XCHACHA20_NONCE_BYTES]);
            let plain_len = xchacha20_poly1305_open_parts(
                key_bytes,
                &nonce,
                hdr_wire,
                aad.as_bytes(),
                &body[XCHACHA20_NONCE_BYTES..],
                out,
            )?;
            if hdr.version == PQC_ENVELOPE_VERSION_V2 {
                floor.latch_v2();
            }
            Ok((hdr, plain_len))
        })();
        if res.is_err() {
            zeroize_bytes(out);
        }
        res
    }

    /// Wraps a vault `Seed32` under `kek` with an internal nonce (`72 B`).
    pub fn wrap_seed(
        &mut self,
        suite: CryptoSuite,
        kek: &Secret<AeadKey>,
        aad: Aad<'_>,
        target: &Secret<Seed32>,
        out: &mut [u8],
    ) -> Result<usize, CryptoError> {
        let mut seed_copy =
            *self.get_slot_bytes(target.index(), target.generation(), SlotKind::Seed32)?;
        let res = self.seal(suite, kek, aad, &seed_copy, out);
        zeroize_bytes(&mut seed_copy);
        res
    }

    /// Unwraps a 72-byte wrapped seed directly into a fresh vault slot.
    pub fn unwrap_seed(
        &mut self,
        suite: CryptoSuite,
        kek: &Secret<AeadKey>,
        aad: Aad<'_>,
        wrapped: &[u8],
    ) -> Result<Secret<Seed32>, CryptoError> {
        if wrapped.len() != XCHACHA20_NONCE_BYTES + SLOT_SECRET_BYTES + XCHACHA20_TAG_BYTES {
            return Err(CryptoError::VerificationFailed);
        }
        let mut raw = [0u8; SLOT_SECRET_BYTES];
        let opened = match self.open(suite, kek, aad, wrapped, &mut raw) {
            Ok(n) => n,
            Err(err) => {
                zeroize_bytes(&mut raw);
                return Err(err);
            }
        };
        if opened != SLOT_SECRET_BYTES || is_all_zero(&raw) {
            zeroize_bytes(&mut raw);
            return Err(CryptoError::VerificationFailed);
        }
        let res = self.alloc_slot(SlotKind::Seed32, &raw);
        zeroize_bytes(&mut raw);
        res
    }

    /// Constant-time equality over two opaque `SharedSecret` handles.
    pub fn ct_eq_shared(
        &self,
        a: &Secret<SharedSecret>,
        b: &Secret<SharedSecret>,
    ) -> Result<bool, CryptoError> {
        let ab = self.get_slot_bytes(a.index(), a.generation(), SlotKind::SharedSecret)?;
        let bb = self.get_slot_bytes(b.index(), b.generation(), SlotKind::SharedSecret)?;
        Ok(ct_eq_bytes(ab, bb))
    }

    /// Revokes and zeroizes an `AeadKey` handle, advancing the slot generation.
    pub fn revoke_aead_key(&mut self, handle: Secret<AeadKey>) -> Result<(), CryptoError> {
        self.revoke_slot(handle.index(), handle.generation(), SlotKind::AeadKey)
    }

    /// Revokes and zeroizes a `Seed32` handle, advancing the slot generation.
    pub fn revoke_seed32(&mut self, handle: Secret<Seed32>) -> Result<(), CryptoError> {
        self.revoke_slot(handle.index(), handle.generation(), SlotKind::Seed32)
    }

    /// Revokes and zeroizes a `SharedSecret` handle, advancing the slot generation.
    pub fn revoke_shared_secret(
        &mut self,
        handle: Secret<SharedSecret>,
    ) -> Result<(), CryptoError> {
        self.revoke_slot(handle.index(), handle.generation(), SlotKind::SharedSecret)
    }

    /// Revokes and zeroizes a `KemDecapKey` handle, advancing the slot generation.
    pub fn revoke_kem_decap_key(&mut self, handle: Secret<KemDecapKey>) -> Result<(), CryptoError> {
        self.revoke_slot(handle.index(), handle.generation(), SlotKind::KemDecapKey)
    }

    /// Revokes and zeroizes a `SignKey` handle, advancing the slot generation.
    pub fn revoke_sign_key(&mut self, handle: Secret<SignKey>) -> Result<(), CryptoError> {
        self.revoke_slot(handle.index(), handle.generation(), SlotKind::SignKey)
    }

    /// Exports the non-secret hybrid `COMPSIG` verification key for a vault signing handle.
    pub fn export_compsig_vk(
        &self,
        sk: &Secret<SignKey>,
    ) -> Result<[u8; COMPSIG_VK_BYTES], CryptoError> {
        let seed = self.get_slot_bytes(sk.index(), sk.generation(), SlotKind::CompsigSeed)?;
        let (vk, mut full_sk) = compsig_keypair_from_seed32(seed);
        zeroize_bytes(&mut full_sk);
        Ok(vk)
    }

    /// Exports the non-secret hybrid `X-Wing` public key for a vault KEM handle.
    pub fn export_xwing_pk(
        &self,
        sk: &Secret<KemDecapKey>,
    ) -> Result<[u8; XWING_PK_BYTES], CryptoError> {
        let seed = self.get_slot_bytes(sk.index(), sk.generation(), SlotKind::XWingSeed)?;
        Ok(xwing_keygen_deterministic(seed))
    }

    /// Verifies a verify-only FIPS 205 `SLH-DSA-SHAKE-192s` signature (`ADR-0010`).
    pub fn verify_slhdsa_192s(
        &self,
        suite: CryptoSuite,
        vk: &[u8; SLHDSA_SHAKE_192S_PK_BYTES],
        ctx: DomainTag<'_>,
        msg: &[u8],
        sig: &[u8; SLHDSA_SHAKE_192S_SIG_BYTES],
    ) -> Result<(), CryptoError> {
        validate_suite_for_profile(suite, self.profile)?;
        if !matches!(suite, CryptoSuite::SlhDsaVerifyOnly) {
            return Err(CryptoError::DowngradeRejected);
        }
        slhdsa_shake_192s_verify(vk, msg, ctx.as_str().as_bytes(), sig)
    }
}

impl<const SLOTS: usize> PqcEngine for McuStaticVault<SLOTS> {
    fn keygen(
        &mut self,
        suite: CryptoSuite,
        profile: TargetProfile,
    ) -> Result<(KeyHandle, Secret<SignKey>), CryptoError> {
        validate_sign_suite(suite, profile)?;
        validate_sign_suite(suite, self.profile)?;
        if !matches!(suite, CryptoSuite::MlDsa65Ed25519Sha512) {
            return Err(CryptoError::DowngradeRejected);
        }
        let (vk, sk) = self.generate_compsig_keypair()?;
        let digest = sha3_256_digest(&vk);
        let digest_prefix = [
            digest[0], digest[1], digest[2], digest[3], digest[4], digest[5], digest[6], digest[7],
        ];
        let key_id = u64::from_le_bytes([
            digest[8], digest[9], digest[10], digest[11], digest[12], digest[13], digest[14],
            digest[15],
        ]);
        let epoch = sk.generation();
        let raw = (u64::from(epoch) << 32) | u64::from(sk.index());
        Ok((
            KeyHandle {
                raw,
                meta: KeyMeta {
                    suite,
                    key_id,
                    epoch,
                    digest_prefix,
                },
            },
            sk,
        ))
    }

    fn kem_encap(
        &mut self,
        suite: CryptoSuite,
        peer_pk: &[u8],
        ct_out: &mut [u8],
    ) -> Result<(usize, Secret<SharedSecret>), CryptoError> {
        validate_suite_for_profile(suite, self.profile)?;
        if !matches!(suite, CryptoSuite::XWing) {
            return Err(CryptoError::DowngradeRejected);
        }
        let pk_arr: &[u8; XWING_PK_BYTES] = peer_pk
            .try_into()
            .map_err(|_| CryptoError::VerificationFailed)?;
        if ct_out.len() < XWING_CT_BYTES {
            return Err(CryptoError::BufferTooSmall);
        }
        let (ct, ss) = self.xwing_encapsulate(pk_arr)?;
        ct_out[..XWING_CT_BYTES].copy_from_slice(&ct);
        Ok((XWING_CT_BYTES, ss))
    }

    fn kem_decap(
        &mut self,
        suite: CryptoSuite,
        sk: &Secret<KemDecapKey>,
        ct: &[u8],
    ) -> Result<Secret<SharedSecret>, CryptoError> {
        validate_suite_for_profile(suite, self.profile)?;
        if !matches!(suite, CryptoSuite::XWing) {
            return Err(CryptoError::DowngradeRejected);
        }
        let ct_arr: &[u8; XWING_CT_BYTES] =
            ct.try_into().map_err(|_| CryptoError::VerificationFailed)?;
        self.xwing_decapsulate(sk, ct_arr)
    }

    fn sign(
        &mut self,
        suite: CryptoSuite,
        sk: &Secret<SignKey>,
        domain: DomainTag<'_>,
        msg: &[u8],
        sig_out: &mut [u8],
    ) -> Result<usize, CryptoError> {
        self.check_compsig_suite(suite)?;
        if sig_out.len() < COMPSIG_SIG_BYTES {
            return Err(CryptoError::BufferTooSmall);
        }
        let sig = self.sign_compsig(suite, sk, domain, msg)?;
        sig_out[..COMPSIG_SIG_BYTES].copy_from_slice(&sig);
        Ok(COMPSIG_SIG_BYTES)
    }

    fn verify(
        &self,
        suite: CryptoSuite,
        vk: &[u8],
        domain: DomainTag<'_>,
        msg: &[u8],
        sig: &[u8],
    ) -> Result<(), CryptoError> {
        validate_suite_for_profile(suite, self.profile)?;
        match suite {
            CryptoSuite::MlDsa65Ed25519Sha512 => {
                let vk_arr: &[u8; COMPSIG_VK_BYTES] =
                    vk.try_into().map_err(|_| CryptoError::VerificationFailed)?;
                let sig_arr: &[u8; COMPSIG_SIG_BYTES] = sig
                    .try_into()
                    .map_err(|_| CryptoError::VerificationFailed)?;
                self.verify_compsig(suite, vk_arr, domain, msg, sig_arr)
            }
            CryptoSuite::SlhDsaVerifyOnly => {
                let vk_arr: &[u8; SLHDSA_SHAKE_192S_PK_BYTES] =
                    vk.try_into().map_err(|_| CryptoError::VerificationFailed)?;
                let sig_arr: &[u8; SLHDSA_SHAKE_192S_SIG_BYTES] = sig
                    .try_into()
                    .map_err(|_| CryptoError::VerificationFailed)?;
                self.verify_slhdsa_192s(suite, vk_arr, domain, msg, sig_arr)
            }
            _ => Err(CryptoError::DowngradeRejected),
        }
    }

    fn seal(
        &mut self,
        suite: CryptoSuite,
        key: &Secret<AeadKey>,
        aad: Aad<'_>,
        plaintext: &[u8],
        out: &mut [u8],
    ) -> Result<usize, CryptoError> {
        McuStaticVault::seal(self, suite, key, aad, plaintext, out)
    }

    fn open(
        &self,
        suite: CryptoSuite,
        key: &Secret<AeadKey>,
        aad: Aad<'_>,
        ciphertext: &[u8],
        out: &mut [u8],
    ) -> Result<usize, CryptoError> {
        McuStaticVault::open(self, suite, key, aad, ciphertext, out)
    }

    fn wrap(
        &mut self,
        suite: CryptoSuite,
        kek: &Secret<AeadKey>,
        aad: Aad<'_>,
        target: &Secret<Seed32>,
        out: &mut [u8],
    ) -> Result<usize, CryptoError> {
        McuStaticVault::wrap_seed(self, suite, kek, aad, target, out)
    }

    fn unwrap(
        &mut self,
        suite: CryptoSuite,
        kek: &Secret<AeadKey>,
        aad: Aad<'_>,
        wrapped: &[u8],
    ) -> Result<Secret<Seed32>, CryptoError> {
        McuStaticVault::unwrap_seed(self, suite, kek, aad, wrapped)
    }

    fn ct_eq(
        &self,
        a: &Secret<SharedSecret>,
        b: &Secret<SharedSecret>,
    ) -> Result<bool, CryptoError> {
        McuStaticVault::ct_eq_shared(self, a, b)
    }
}

impl<const SLOTS: usize> Drop for McuStaticVault<SLOTS> {
    fn drop(&mut self) {
        self.zeroize_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entropy::STARTUP_HEALTH_SAMPLES;

    #[test]
    fn vault_zeroize_all_leaves_zero_residual_bytes() -> Result<(), CryptoError> {
        let mut vault =
            McuStaticVault::<8>::new(TargetProfile::McuRp2350, SiliconStepping::Rp2350A4);
        let mut samples = [0u8; STARTUP_HEALTH_SAMPLES];
        for (i, b) in samples.iter_mut().enumerate() {
            *b = (i as u8).wrapping_mul(37).wrapping_add(13);
        }
        vault.entropy_mut().feed_raw_slice(&samples)?;
        let (_pk, _sk) = vault.generate_xwing_keypair()?;
        let (_vk, _csk) =
            vault.keygen(CryptoSuite::MlDsa65Ed25519Sha512, TargetProfile::McuRp2350)?;
        assert_eq!(vault.active_slots(), 2);
        assert!(vault.slots.iter().any(|s| s.bytes.iter().any(|&b| b != 0)));

        vault.zeroize_all();
        assert_eq!(vault.active_slots(), 0);
        for slot in &vault.slots {
            assert!(slot.bytes.iter().all(|&b| b == 0));
            assert!(!slot.active);
            assert!(slot.kind == SlotKind::Empty);
        }
        assert!(!vault.entropy.is_ready());
        Ok(())
    }

    #[test]
    fn vault_seal_envelope_derive_and_error_paths_preserve_slot_hygiene() -> Result<(), CryptoError>
    {
        let mut vault =
            McuStaticVault::<8>::new(TargetProfile::McuRp2350, SiliconStepping::Rp2350A4);
        let mut samples = [0u8; STARTUP_HEALTH_SAMPLES];
        for (i, b) in samples.iter_mut().enumerate() {
            *b = (i as u8).wrapping_mul(41).wrapping_add(7);
        }
        vault.entropy_mut().feed_raw_slice(&samples)?;

        let shared = vault.import_shared_secret(&[0x33u8; SLOT_SECRET_BYTES])?;
        let key = vault.derive_aead_key_from_shared(&shared, b"salt", b"info")?;
        let seed = vault.generate_seed32()?;
        let (ed_pk, ed_sk) = vault.generate_ed25519_keypair()?;
        let (_cs_vk, cs_sk) = vault.generate_compsig_keypair()?;
        let (xw_pk, xw_sk) = vault.generate_xwing_keypair()?;

        let sig = vault.sign_ed25519(&ed_sk, b"msg")?;
        assert_eq!(crate::ed25519::ed25519_verify(&ed_pk, b"msg", &sig), Ok(()));
        let exported_cs_vk = vault.export_compsig_vk(&cs_sk)?;
        assert_ne!(exported_cs_vk, [0u8; COMPSIG_VK_BYTES]);
        assert_eq!(vault.export_xwing_pk(&xw_sk)?, xw_pk);

        let aad = Aad::new(b"aad");
        let mut sealed = [0u8; XCHACHA20_NONCE_BYTES + 16 + XCHACHA20_TAG_BYTES];
        let n_seal = vault.seal(
            CryptoSuite::XChaCha20Poly1305,
            &key,
            aad,
            b"0123456789abcdef",
            &mut sealed,
        )?;
        let mut pt = [0u8; 16];
        assert_eq!(
            vault.open(
                CryptoSuite::XChaCha20Poly1305,
                &key,
                aad,
                &sealed[..n_seal],
                &mut pt
            )?,
            16
        );

        let mut env1 =
            [0u8; PQC_ENVELOPE_HEADER_BYTES + XCHACHA20_NONCE_BYTES + 16 + XCHACHA20_TAG_BYTES];
        let n1 = vault.seal_envelope(
            CryptoSuite::XChaCha20Poly1305,
            1,
            &key,
            aad,
            b"0123456789abcdef",
            &mut env1,
        )?;
        let (_, p1) = vault.open_envelope(&key, aad, &env1[..n1], &mut pt)?;
        assert_eq!(p1, 16);

        let mut env2 =
            [0u8; PQC_ENVELOPE_HEADER_BYTES + XCHACHA20_NONCE_BYTES + 16 + XCHACHA20_TAG_BYTES];
        let n2 = vault.seal_envelope_v2(
            CryptoSuite::XChaCha20Poly1305,
            2,
            &key,
            aad,
            b"0123456789abcdef",
            &mut env2,
        )?;
        let mut floor = PqcVersionFloor::new_v1();
        let (_, p2) =
            vault.open_envelope_with_floor(&mut floor, &key, aad, &env2[..n2], &mut pt)?;
        assert_eq!(p2, 16);

        let mut wrapped = [0u8; XCHACHA20_NONCE_BYTES + SLOT_SECRET_BYTES + XCHACHA20_TAG_BYTES];
        let nw = vault.wrap_seed(
            CryptoSuite::XChaCha20Poly1305,
            &key,
            aad,
            &seed,
            &mut wrapped,
        )?;
        let _unwrapped =
            vault.unwrap_seed(CryptoSuite::XChaCha20Poly1305, &key, aad, &wrapped[..nw])?;
        let active_before = vault.active_slots();

        // Tampered wrap must fail closed without allocating a vault slot.
        wrapped[nw - 1] ^= 0x01;
        assert_eq!(
            vault
                .unwrap_seed(CryptoSuite::XChaCha20Poly1305, &key, aad, &wrapped[..nw])
                .err(),
            Some(CryptoError::VerificationFailed)
        );
        assert_eq!(vault.active_slots(), active_before);

        // Power loss makes seal/seal_envelope/seal_envelope_v2 fail closed without changing slots.
        vault.entropy_mut().notify_power_loss();
        assert_eq!(
            vault.seal(
                CryptoSuite::XChaCha20Poly1305,
                &key,
                aad,
                b"0123456789abcdef",
                &mut sealed
            ),
            Err(CryptoError::EntropyFault)
        );
        assert_eq!(
            vault.seal_envelope(
                CryptoSuite::XChaCha20Poly1305,
                1,
                &key,
                aad,
                b"0123456789abcdef",
                &mut env1
            ),
            Err(CryptoError::EntropyFault)
        );
        assert_eq!(
            vault.seal_envelope_v2(
                CryptoSuite::XChaCha20Poly1305,
                2,
                &key,
                aad,
                b"0123456789abcdef",
                &mut env2
            ),
            Err(CryptoError::EntropyFault)
        );
        assert_eq!(vault.active_slots(), active_before);
        Ok(())
    }

    #[test]
    fn vault_rejects_all_zero_shared_secret_xwing_combine_and_wrapped_seed()
    -> Result<(), CryptoError> {
        let mut vault =
            McuStaticVault::<8>::new(TargetProfile::McuRp2350, SiliconStepping::Rp2350A4);
        let mut samples = [0u8; STARTUP_HEALTH_SAMPLES];
        for (i, b) in samples.iter_mut().enumerate() {
            *b = (i as u8).wrapping_mul(53).wrapping_add(19);
        }
        vault.entropy_mut().feed_raw_slice(&samples)?;

        assert_eq!(
            vault.import_shared_secret(&[0u8; SLOT_SECRET_BYTES]).err(),
            Some(CryptoError::VerificationFailed)
        );
        assert_eq!(vault.active_slots(), 0);

        let (own_pk, x_sk) = vault.generate_x25519_keypair()?;
        assert_eq!(vault.active_slots(), 1);
        let valid_mlkem_ss = [0x55u8; XWING_SS_M_BYTES];
        assert_eq!(
            vault
                .xwing_encap_x25519_combine(&[0u8; XWING_SS_M_BYTES], &own_pk)
                .err(),
            Some(CryptoError::VerificationFailed)
        );
        assert_eq!(
            vault
                .xwing_encap_x25519_combine(&valid_mlkem_ss, &[0u8; XWING_PK_X_BYTES])
                .err(),
            Some(CryptoError::VerificationFailed)
        );
        assert_eq!(vault.active_slots(), 1);

        let (ct_x, enc_ss) = vault.xwing_encap_x25519_combine(&valid_mlkem_ss, &own_pk)?;
        let active_after_enc = vault.active_slots();
        assert_eq!(
            vault
                .xwing_decap_x25519_combine(&[0u8; XWING_SS_M_BYTES], &x_sk, &ct_x, &own_pk)
                .err(),
            Some(CryptoError::VerificationFailed)
        );
        assert_eq!(
            vault
                .xwing_decap_x25519_combine(
                    &valid_mlkem_ss,
                    &x_sk,
                    &[0u8; XWING_CT_X_BYTES],
                    &own_pk
                )
                .err(),
            Some(CryptoError::VerificationFailed)
        );
        assert_eq!(
            vault
                .xwing_decap_x25519_combine(&valid_mlkem_ss, &x_sk, &ct_x, &[0u8; XWING_PK_X_BYTES])
                .err(),
            Some(CryptoError::VerificationFailed)
        );
        assert_eq!(vault.active_slots(), active_after_enc);

        let dec_ss = vault.xwing_decap_x25519_combine(&valid_mlkem_ss, &x_sk, &ct_x, &own_pk)?;
        assert!(vault.ct_eq_shared(&enc_ss, &dec_ss)?);

        let kek = vault.generate_aead_key()?;
        let active_before_unwrap = vault.active_slots();
        let mut wrapped = [0u8; XCHACHA20_NONCE_BYTES + SLOT_SECRET_BYTES + XCHACHA20_TAG_BYTES];
        let nw = vault.seal(
            CryptoSuite::XChaCha20Poly1305,
            &kek,
            Aad::new(b"wrap"),
            &[0u8; SLOT_SECRET_BYTES],
            &mut wrapped,
        )?;
        assert_eq!(
            vault
                .unwrap_seed(
                    CryptoSuite::XChaCha20Poly1305,
                    &kek,
                    Aad::new(b"wrap"),
                    &wrapped[..nw],
                )
                .err(),
            Some(CryptoError::VerificationFailed)
        );
        assert_eq!(vault.active_slots(), active_before_unwrap);
        Ok(())
    }

    #[test]
    fn vault_prechecks_capacity_without_draining_entropy_and_wipes_out_on_errors()
    -> Result<(), CryptoError> {
        let mut vault =
            McuStaticVault::<2>::new(TargetProfile::McuRp2350, SiliconStepping::Rp2350A4);
        let mut baseline =
            McuStaticVault::<2>::new(TargetProfile::McuRp2350, SiliconStepping::Rp2350A4);
        let mut samples = [0u8; STARTUP_HEALTH_SAMPLES];
        for (i, b) in samples.iter_mut().enumerate() {
            *b = (i as u8).wrapping_mul(61).wrapping_add(23);
        }
        vault.entropy_mut().feed_raw_slice(&samples)?;
        baseline.entropy_mut().feed_raw_slice(&samples)?;

        assert_eq!(
            vault
                .alloc_slot::<AeadKey>(SlotKind::AeadKey, &[0u8; SLOT_SECRET_BYTES])
                .err(),
            Some(CryptoError::VerificationFailed)
        );
        assert_eq!(vault.active_slots(), 0);

        let key = vault.generate_aead_key()?;
        let _seed = vault.generate_seed32()?;
        let _base_key = baseline.generate_aead_key()?;
        let _base_seed = baseline.generate_seed32()?;
        assert_eq!(vault.active_slots(), 2);

        // Exhausted vault must fail before consuming conditioned entropy.
        assert_eq!(
            vault.generate_aead_key().err(),
            Some(CryptoError::VaultExhausted)
        );
        assert_eq!(
            vault.generate_xwing_keypair().err(),
            Some(CryptoError::VaultExhausted)
        );
        assert_eq!(
            vault.generate_compsig_keypair().err(),
            Some(CryptoError::VaultExhausted)
        );
        assert_eq!(vault.active_slots(), 2);

        let mut e_vault = [0u8; 32];
        let mut e_base = [0u8; 32];
        vault.entropy_mut().fill_conditioned_bytes(&mut e_vault)?;
        baseline.entropy_mut().fill_conditioned_bytes(&mut e_base)?;
        assert_eq!(e_vault, e_base);

        let aad = Aad::new(b"aad");
        let msg = b"0123456789abcdef";
        let mut sealed = [0u8; XCHACHA20_NONCE_BYTES + 16 + XCHACHA20_TAG_BYTES];
        let n_seal = vault.seal(CryptoSuite::XChaCha20Poly1305, &key, aad, msg, &mut sealed)?;
        let mut env1 =
            [0u8; PQC_ENVELOPE_HEADER_BYTES + XCHACHA20_NONCE_BYTES + 16 + XCHACHA20_TAG_BYTES];
        let n1 =
            vault.seal_envelope(CryptoSuite::XChaCha20Poly1305, 1, &key, aad, msg, &mut env1)?;
        let mut env2 =
            [0u8; PQC_ENVELOPE_HEADER_BYTES + XCHACHA20_NONCE_BYTES + 16 + XCHACHA20_TAG_BYTES];
        let n2 =
            vault.seal_envelope_v2(CryptoSuite::XChaCha20Poly1305, 2, &key, aad, msg, &mut env2)?;

        let mut pt = [0xA5u8; 16];
        assert_eq!(
            vault.open(
                CryptoSuite::XChaCha20Poly1305,
                &key,
                aad,
                &sealed[..4],
                &mut pt
            ),
            Err(CryptoError::VerificationFailed)
        );
        assert_eq!(pt, [0u8; 16]);

        pt = [0xA5u8; 16];
        assert_eq!(
            vault.open_envelope(&key, Aad::new(b"bad"), &env1[..n1], &mut pt),
            Err(CryptoError::VerificationFailed)
        );
        assert_eq!(pt, [0u8; 16]);

        let mut floor = PqcVersionFloor::new_v1();
        let (_, plain_len) =
            vault.open_envelope_with_floor(&mut floor, &key, aad, &env2[..n2], &mut pt)?;
        assert_eq!(plain_len, 16);
        pt = [0xA5u8; 16];
        assert_eq!(
            vault.open_envelope_with_floor(&mut floor, &key, aad, &env1[..n1], &mut pt),
            Err(CryptoError::DowngradeRejected)
        );
        assert_eq!(pt, [0u8; 16]);

        vault.entropy_mut().notify_power_loss();
        sealed = [0x5Au8; XCHACHA20_NONCE_BYTES + 16 + XCHACHA20_TAG_BYTES];
        assert_eq!(
            vault.seal(CryptoSuite::XChaCha20Poly1305, &key, aad, msg, &mut sealed),
            Err(CryptoError::EntropyFault)
        );
        assert!(sealed.iter().all(|&b| b == 0x5A));

        env1 =
            [0x5Au8; PQC_ENVELOPE_HEADER_BYTES + XCHACHA20_NONCE_BYTES + 16 + XCHACHA20_TAG_BYTES];
        assert_eq!(
            vault.seal_envelope(CryptoSuite::XChaCha20Poly1305, 1, &key, aad, msg, &mut env1),
            Err(CryptoError::EntropyFault)
        );
        assert!(env1.iter().all(|&b| b == 0x5A));

        env2 =
            [0x5Au8; PQC_ENVELOPE_HEADER_BYTES + XCHACHA20_NONCE_BYTES + 16 + XCHACHA20_TAG_BYTES];
        assert_eq!(
            vault.seal_envelope_v2(CryptoSuite::XChaCha20Poly1305, 2, &key, aad, msg, &mut env2),
            Err(CryptoError::EntropyFault)
        );
        assert!(env2.iter().all(|&b| b == 0x5A));
        let _ = n_seal;
        Ok(())
    }

    #[test]
    fn vault_prevalidates_peer_kem_keys_without_draining_entropy_and_checks_decap_capacity()
    -> Result<(), CryptoError> {
        let mut vault =
            McuStaticVault::<4>::new(TargetProfile::McuRp2350, SiliconStepping::Rp2350A4);
        let mut baseline =
            McuStaticVault::<4>::new(TargetProfile::McuRp2350, SiliconStepping::Rp2350A4);
        let mut samples = [0u8; STARTUP_HEALTH_SAMPLES];
        for (i, b) in samples.iter_mut().enumerate() {
            *b = (i as u8).wrapping_mul(67).wrapping_add(29);
        }
        vault.entropy_mut().feed_raw_slice(&samples)?;
        baseline.entropy_mut().feed_raw_slice(&samples)?;

        let valid_pk = xwing_keygen_deterministic(&[0x31u8; XWING_SEED_BYTES]);
        let mut zero_ek_pk = valid_pk;
        zero_ek_pk[..MLKEM768_EK_BYTES].fill(0);
        let mut zero_x_pk = valid_pk;
        zero_x_pk[MLKEM768_EK_BYTES..].fill(0);
        let mut non_canonical_ek_pk = valid_pk;
        non_canonical_ek_pk[0] = 0xFF;
        non_canonical_ek_pk[1] = 0xFF;

        for bad_pk in [&zero_ek_pk, &zero_x_pk, &non_canonical_ek_pk] {
            assert_eq!(
                vault.xwing_encapsulate(bad_pk).err(),
                Some(CryptoError::VerificationFailed)
            );
            assert_eq!(
                vault
                    .x25519_mlkem768_server_encap_to_aead_key(bad_pk, b"s", b"i")
                    .err(),
                Some(CryptoError::VerificationFailed)
            );
        }
        assert_eq!(vault.active_slots(), 0);

        // Conditioned entropy stream must remain bit-for-bit identical to baseline.
        let mut e_vault = [0u8; 32];
        let mut e_base = [0u8; 32];
        vault.entropy_mut().fill_conditioned_bytes(&mut e_vault)?;
        baseline.entropy_mut().fill_conditioned_bytes(&mut e_base)?;
        assert_eq!(e_vault, e_base);

        // Fill all 4 slots and verify decap/DH/HKDF fail fast with VaultExhausted.
        let (_xw_pk, xw_sk) = vault.generate_xwing_keypair()?;
        let (_c_share, c_sk) = vault.generate_x25519_mlkem768_client_share()?;
        let (x_pk, x_sk) = vault.generate_x25519_keypair()?;
        let shared = vault.import_shared_secret(&[0x77u8; SLOT_SECRET_BYTES])?;
        assert_eq!(vault.active_slots(), 4);

        assert_eq!(
            vault
                .xwing_decapsulate(&xw_sk, &[0x11u8; XWING_CT_BYTES])
                .err(),
            Some(CryptoError::VaultExhausted)
        );
        assert_eq!(
            vault
                .x25519_mlkem768_client_decap_to_aead_key(
                    &c_sk,
                    &[0x11u8; X25519MLKEM768_SERVER_SHARE_BYTES],
                    b"s",
                    b"i",
                )
                .err(),
            Some(CryptoError::VaultExhausted)
        );
        assert_eq!(
            vault.x25519_dh(&x_sk, &x_pk).err(),
            Some(CryptoError::VaultExhausted)
        );
        assert_eq!(
            vault
                .xwing_decap_x25519_combine(&[0x55u8; XWING_SS_M_BYTES], &x_sk, &x_pk, &x_pk)
                .err(),
            Some(CryptoError::VaultExhausted)
        );
        assert_eq!(
            vault.derive_aead_key_from_shared(&shared, b"s", b"i").err(),
            Some(CryptoError::VaultExhausted)
        );
        Ok(())
    }
}
