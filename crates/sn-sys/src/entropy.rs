//! SP 800-90B-aligned (non-validated) entropy health monitor and SHA-256 conditioner.

use crate::crypto::CryptoError;
use crate::wipe::{zeroize_bytes, zeroize_u32s};

/// Explicit compliance label required by `design/shulni.md` §4 (`RP2350` TRNG).
pub const ENTROPY_COMPLIANCE_LABEL: &str = "SP 800-90B-aligned, non-validated";

/// Minimum healthy startup samples for `HostOs` and `RP2350` `A4` stepping.
pub const STARTUP_HEALTH_SAMPLES: usize = 64;

/// Window length for the Adaptive Proportion Test (`APT`).
pub const APT_WINDOW_SIZE: usize = 512;

/// Default cutoff for the Repetition Count Test (`RCT`).
pub const DEFAULT_RCT_CUTOFF: u32 = 31;

/// Default cutoff for the Adaptive Proportion Test (`APT`).
pub const DEFAULT_APT_CUTOFF: u32 = 325;

/// Maximum conditioned output bytes permitted before mandatory reseed.
pub const MAX_BYTES_PER_RESEED: u64 = 65_536;

/// Target silicon stepping awareness (`PCN 28` for `RP2350` A2/A4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SiliconStepping {
    HostOs,
    Rp2350A2,
    Rp2350A4,
}

impl SiliconStepping {
    /// Returns the required healthy startup sample count for this stepping.
    #[must_use]
    pub const fn startup_target(self) -> usize {
        match self {
            Self::Rp2350A2 => STARTUP_HEALTH_SAMPLES * 2,
            Self::HostOs | Self::Rp2350A4 => STARTUP_HEALTH_SAMPLES,
        }
    }
}

/// SP 800-90B-aligned Repetition Count Test (`RCT`) detector for stuck generators.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RepetitionCountTest {
    cutoff: u32,
    last_sample: Option<u8>,
    run_len: u32,
}

impl RepetitionCountTest {
    /// Creates an `RCT` monitor with `cutoff >= 2`.
    pub const fn new(cutoff: u32) -> Result<Self, CryptoError> {
        if cutoff < 2 {
            return Err(CryptoError::EntropyFault);
        }
        Ok(Self {
            cutoff,
            last_sample: None,
            run_len: 0,
        })
    }

    /// Evaluates one raw byte sample, returning [`CryptoError::EntropyFault`] at cutoff.
    pub const fn observe(&mut self, sample: u8) -> Result<(), CryptoError> {
        match self.last_sample {
            Some(prev) if prev == sample => {
                self.run_len = self.run_len.saturating_add(1);
            }
            _ => {
                self.last_sample = Some(sample);
                self.run_len = 1;
            }
        }
        if self.run_len >= self.cutoff {
            return Err(CryptoError::EntropyFault);
        }
        Ok(())
    }

    /// Clears internal `RCT` state.
    pub const fn reset(&mut self) {
        self.last_sample = None;
        self.run_len = 0;
    }
}

/// SP 800-90B-aligned Adaptive Proportion Test (`APT`) over `512`-sample windows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AdaptiveProportionTest {
    cutoff: u32,
    window_ref: Option<u8>,
    window_count: usize,
    matches: u32,
}

impl AdaptiveProportionTest {
    /// Creates an `APT` monitor with `2 <= cutoff <= APT_WINDOW_SIZE`.
    pub const fn new(cutoff: u32) -> Result<Self, CryptoError> {
        if cutoff < 2 || cutoff > APT_WINDOW_SIZE as u32 {
            return Err(CryptoError::EntropyFault);
        }
        Ok(Self {
            cutoff,
            window_ref: None,
            window_count: 0,
            matches: 0,
        })
    }

    /// Evaluates one raw byte sample, returning [`CryptoError::EntropyFault`] at cutoff.
    pub const fn observe(&mut self, sample: u8) -> Result<(), CryptoError> {
        match self.window_ref {
            None => {
                self.window_ref = Some(sample);
                self.window_count = 1;
                self.matches = 1;
            }
            Some(reference) => {
                self.window_count += 1;
                if sample == reference {
                    self.matches = self.matches.saturating_add(1);
                }
            }
        }
        if self.matches >= self.cutoff {
            return Err(CryptoError::EntropyFault);
        }
        if self.window_count >= APT_WINDOW_SIZE {
            self.reset();
        }
        Ok(())
    }

    /// Clears internal `APT` window state.
    pub const fn reset(&mut self) {
        self.window_ref = None;
        self.window_count = 0;
        self.matches = 0;
    }
}

/// Conditioned entropy pool with continuous `RCT`/`APT` checks and forward-secret ratcheting.
#[derive(Clone)]
pub struct ConditionedEntropy {
    stepping: SiliconStepping,
    rct: RepetitionCountTest,
    apt: AdaptiveProportionTest,
    state: [u8; 32],
    counter: u64,
    startup_samples: usize,
    startup_target: usize,
    reseed_samples: usize,
    bytes_since_reseed: u64,
    power_loss_reseed_required: bool,
    faulted: bool,
}

impl ConditionedEntropy {
    /// Creates a new unseeded entropy pool using default `RCT`/`APT` cutoffs.
    #[must_use]
    pub const fn new(stepping: SiliconStepping) -> Self {
        Self {
            stepping,
            rct: RepetitionCountTest {
                cutoff: DEFAULT_RCT_CUTOFF,
                last_sample: None,
                run_len: 0,
            },
            apt: AdaptiveProportionTest {
                cutoff: DEFAULT_APT_CUTOFF,
                window_ref: None,
                window_count: 0,
                matches: 0,
            },
            state: [0u8; 32],
            counter: 0,
            startup_samples: 0,
            startup_target: stepping.startup_target(),
            reseed_samples: 0,
            bytes_since_reseed: 0,
            power_loss_reseed_required: true,
            faulted: false,
        }
    }

    /// Creates a new unseeded entropy pool with validated custom `RCT`/`APT` cutoffs.
    pub const fn with_cutoffs(
        stepping: SiliconStepping,
        rct_cutoff: u32,
        apt_cutoff: u32,
    ) -> Result<Self, CryptoError> {
        let rct = match RepetitionCountTest::new(rct_cutoff) {
            Ok(v) => v,
            Err(e) => return Err(e),
        };
        let apt = match AdaptiveProportionTest::new(apt_cutoff) {
            Ok(v) => v,
            Err(e) => return Err(e),
        };
        Ok(Self {
            stepping,
            rct,
            apt,
            state: [0u8; 32],
            counter: 0,
            startup_samples: 0,
            startup_target: stepping.startup_target(),
            reseed_samples: 0,
            bytes_since_reseed: 0,
            power_loss_reseed_required: true,
            faulted: false,
        })
    }

    /// Returns the required compliance label string.
    #[must_use]
    pub const fn compliance_label(&self) -> &'static str {
        ENTROPY_COMPLIANCE_LABEL
    }

    /// Returns the configured silicon stepping profile.
    #[must_use]
    pub const fn stepping(&self) -> SiliconStepping {
        self.stepping
    }

    /// Reports whether the pool passed startup warm-up and is healthy.
    #[must_use]
    pub const fn is_ready(&self) -> bool {
        !self.faulted
            && !self.power_loss_reseed_required
            && self.startup_samples >= self.startup_target
    }

    /// Reports whether a health test latched a fault.
    #[must_use]
    pub const fn is_faulted(&self) -> bool {
        self.faulted
    }

    /// Reports whether power loss or initial boot requires full reseeding.
    #[must_use]
    pub const fn power_loss_reseed_required(&self) -> bool {
        self.power_loss_reseed_required
    }

    /// Returns the count of healthy samples ingested since boot or last reset.
    #[must_use]
    pub const fn startup_samples(&self) -> usize {
        self.startup_samples
    }

    fn latch_fault(&mut self) {
        self.faulted = true;
        zeroize_bytes(&mut self.state);
        self.startup_samples = 0;
        self.reseed_samples = 0;
        self.bytes_since_reseed = 0;
        self.power_loss_reseed_required = true;
    }

    /// Runs `RCT` and `APT`, latches faults fail-closed, and mixes `sample` into state.
    pub fn feed_raw_sample(&mut self, sample: u8) -> Result<(), CryptoError> {
        if self.faulted {
            return Err(CryptoError::EntropyFault);
        }
        if let Err(err) = self.rct.observe(sample) {
            self.latch_fault();
            return Err(err);
        }
        if let Err(err) = self.apt.observe(sample) {
            self.latch_fault();
            return Err(err);
        }

        let mut hasher = Sha256::new();
        hasher.update(&self.state);
        hasher.update(&self.counter.to_le_bytes());
        hasher.update(&[sample]);
        self.state = hasher.finalize();
        self.counter = self.counter.wrapping_add(1);
        self.startup_samples = self.startup_samples.saturating_add(1);
        if self.power_loss_reseed_required {
            if self.startup_samples >= self.startup_target {
                self.power_loss_reseed_required = false;
                self.bytes_since_reseed = 0;
                self.reseed_samples = 0;
            }
        } else if self.bytes_since_reseed > 0 {
            self.reseed_samples = self.reseed_samples.saturating_add(1);
            if self.reseed_samples >= self.startup_target {
                self.bytes_since_reseed = 0;
                self.reseed_samples = 0;
            }
        }
        Ok(())
    }

    /// Feeds a slice of raw hardware entropy samples sequentially.
    pub fn feed_raw_slice(&mut self, samples: &[u8]) -> Result<(), CryptoError> {
        for &sample in samples {
            self.feed_raw_sample(sample)?;
        }
        Ok(())
    }

    /// Clears state after a power-loss event and mandates a fresh startup reseed.
    pub fn notify_power_loss(&mut self) {
        self.rct.reset();
        self.apt.reset();
        zeroize_bytes(&mut self.state);
        self.startup_samples = 0;
        self.reseed_samples = 0;
        self.bytes_since_reseed = 0;
        self.power_loss_reseed_required = true;
    }

    /// Clears a latched fault and restarts health checks and conditioning from scratch.
    pub fn reset_and_reseed(&mut self) {
        self.faulted = false;
        self.rct.reset();
        self.apt.reset();
        zeroize_bytes(&mut self.state);
        self.startup_samples = 0;
        self.reseed_samples = 0;
        self.bytes_since_reseed = 0;
        self.power_loss_reseed_required = true;
    }

    /// Emits conditioned output bytes and ratchets internal state for forward secrecy.
    pub fn fill_conditioned_bytes(&mut self, out: &mut [u8]) -> Result<(), CryptoError> {
        if !self.is_ready() {
            zeroize_bytes(out);
            return Err(CryptoError::EntropyFault);
        }
        let next_total = self.bytes_since_reseed.saturating_add(out.len() as u64);
        if next_total > MAX_BYTES_PER_RESEED {
            zeroize_bytes(out);
            return Err(CryptoError::EntropyFault);
        }

        let mut offset = 0usize;
        while offset < out.len() {
            let mut hasher = Sha256::new();
            hasher.update(&self.state);
            hasher.update(&self.counter.to_le_bytes());
            hasher.update(b"sn-sys-entropy-out");
            let mut block = hasher.finalize();
            self.counter = self.counter.wrapping_add(1);

            let take = (out.len() - offset).min(block.len());
            out[offset..offset + take].copy_from_slice(&block[..take]);
            zeroize_bytes(&mut block);
            offset += take;
        }

        let mut ratchet = Sha256::new();
        ratchet.update(&self.state);
        ratchet.update(&self.counter.to_le_bytes());
        ratchet.update(b"sn-sys-entropy-ratchet");
        self.state = ratchet.finalize();
        self.counter = self.counter.wrapping_add(1);
        self.bytes_since_reseed = next_total;
        Ok(())
    }
}

/// Computes a pure-Rust `#![no_std]` FIPS 180-4 SHA-256 digest.
#[must_use]
pub fn sha256_digest(data: &[u8]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(data);
    hasher.finalize()
}

const SHA256_INIT: [u32; 8] = [
    0x6a09_e667,
    0xbb67_ae85,
    0x3c6e_f372,
    0xa54f_f53a,
    0x510e_527f,
    0x9b05_688c,
    0x1f83_d9ab,
    0x5be0_cd19,
];

const SHA256_K: [u32; 64] = [
    0x428a_2f98,
    0x7137_4491,
    0xb5c0_fbcf,
    0xe9b5_dba5,
    0x3956_c25b,
    0x59f1_11f1,
    0x923f_82a4,
    0xab1c_5ed5,
    0xd807_aa98,
    0x1283_5b01,
    0x2431_85be,
    0x550c_7dc3,
    0x72be_5d74,
    0x80de_b1fe,
    0x9bdc_06a7,
    0xc19b_f174,
    0xe49b_69c1,
    0xefbe_4786,
    0x0fc1_9dc6,
    0x240c_a1cc,
    0x2de9_2c6f,
    0x4a74_84aa,
    0x5cb0_a9dc,
    0x76f9_88da,
    0x983e_5152,
    0xa831_c66d,
    0xb003_27c8,
    0xbf59_7fc7,
    0xc6e0_0bf3,
    0xd5a7_9147,
    0x06ca_6351,
    0x1429_2967,
    0x27b7_0a85,
    0x2e1b_2138,
    0x4d2c_6dfc,
    0x5338_0d13,
    0x650a_7354,
    0x766a_0abb,
    0x81c2_c92e,
    0x9272_2c85,
    0xa2bf_e8a1,
    0xa81a_664b,
    0xc24b_8b70,
    0xc76c_51a3,
    0xd192_e819,
    0xd699_0624,
    0xf40e_3585,
    0x106a_a070,
    0x19a4_c116,
    0x1e37_6c08,
    0x2748_774c,
    0x34b0_bcb5,
    0x391c_0cb3,
    0x4ed8_aa4a,
    0x5b9c_ca4f,
    0x682e_6ff3,
    0x748f_82ee,
    0x78a5_636f,
    0x84c8_7814,
    0x8cc7_0208,
    0x90be_fffa,
    0xa450_6ceb,
    0xbef9_a3f7,
    0xc671_78f2,
];

/// Incremental FIPS 180-4 SHA-256 digest state.
pub struct Sha256 {
    h: [u32; 8],
    buf: [u8; 64],
    buf_len: usize,
    total_bits: u64,
}

impl Default for Sha256 {
    fn default() -> Self {
        Self::new()
    }
}

impl Sha256 {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            h: SHA256_INIT,
            buf: [0u8; 64],
            buf_len: 0,
            total_bits: 0,
        }
    }

    pub fn update(&mut self, data: &[u8]) {
        self.total_bits = self.total_bits.wrapping_add((data.len() as u64) * 8);
        let mut idx = 0usize;
        while idx < data.len() {
            let take = (64 - self.buf_len).min(data.len() - idx);
            self.buf[self.buf_len..self.buf_len + take].copy_from_slice(&data[idx..idx + take]);
            self.buf_len += take;
            idx += take;
            if self.buf_len == 64 {
                compress(&mut self.h, &self.buf);
                self.buf_len = 0;
            }
        }
    }

    #[must_use]
    pub fn finalize(mut self) -> [u8; 32] {
        self.buf[self.buf_len] = 0x80;
        self.buf_len += 1;
        if self.buf_len > 56 {
            self.buf[self.buf_len..].fill(0);
            compress(&mut self.h, &self.buf);
            self.buf_len = 0;
        }
        self.buf[self.buf_len..56].fill(0);
        self.buf[56..64].copy_from_slice(&self.total_bits.to_be_bytes());
        compress(&mut self.h, &self.buf);

        let mut out = [0u8; 32];
        for (i, word) in self.h.iter().enumerate() {
            out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
        }
        out
    }
}

fn compress(h: &mut [u32; 8], block: &[u8; 64]) {
    let mut w = [0u32; 64];
    for (i, slot) in w.iter_mut().take(16).enumerate() {
        let base = i * 4;
        *slot = u32::from_be_bytes([
            block[base],
            block[base + 1],
            block[base + 2],
            block[base + 3],
        ]);
    }
    for i in 16..64 {
        let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
        let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
        w[i] = w[i - 16]
            .wrapping_add(s0)
            .wrapping_add(w[i - 7])
            .wrapping_add(s1);
    }

    let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = *h;
    for i in 0..64 {
        let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
        let ch = (e & f) ^ ((!e) & g);
        let temp1 = hh
            .wrapping_add(s1)
            .wrapping_add(ch)
            .wrapping_add(SHA256_K[i])
            .wrapping_add(w[i]);
        let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
        let maj = (a & b) ^ (a & c) ^ (b & c);
        let temp2 = s0.wrapping_add(maj);

        hh = g;
        g = f;
        f = e;
        e = d.wrapping_add(temp1);
        d = c;
        c = b;
        b = a;
        a = temp1.wrapping_add(temp2);
    }

    h[0] = h[0].wrapping_add(a);
    h[1] = h[1].wrapping_add(b);
    h[2] = h[2].wrapping_add(c);
    h[3] = h[3].wrapping_add(d);
    h[4] = h[4].wrapping_add(e);
    h[5] = h[5].wrapping_add(f);
    h[6] = h[6].wrapping_add(g);
    h[7] = h[7].wrapping_add(hh);
    zeroize_u32s(&mut w);
}

impl Sha256 {
    fn wipe(&mut self) {
        zeroize_u32s(&mut self.h);
        zeroize_bytes(&mut self.buf);
        self.buf_len = 0;
        self.total_bits = 0;
    }
}

impl Drop for Sha256 {
    fn drop(&mut self) {
        self.wipe();
    }
}

impl core::fmt::Debug for ConditionedEntropy {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("ConditionedEntropy")
            .field("stepping", &self.stepping)
            .field("startup_samples", &self.startup_samples)
            .field("startup_target", &self.startup_target)
            .field("reseed_samples", &self.reseed_samples)
            .field("bytes_since_reseed", &self.bytes_since_reseed)
            .field(
                "power_loss_reseed_required",
                &self.power_loss_reseed_required,
            )
            .field("faulted", &self.faulted)
            .finish_non_exhaustive()
    }
}

impl Drop for ConditionedEntropy {
    fn drop(&mut self) {
        zeroize_bytes(&mut self.state);
        self.counter = 0;
        self.startup_samples = 0;
        self.reseed_samples = 0;
        self.bytes_since_reseed = 0;
        self.power_loss_reseed_required = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entropy_zeroizes_state_on_power_loss_and_reset() -> Result<(), CryptoError> {
        let mut pool = ConditionedEntropy::new(SiliconStepping::Rp2350A4);
        let mut samples = [0u8; STARTUP_HEALTH_SAMPLES];
        for (i, b) in samples.iter_mut().enumerate() {
            *b = (i as u8).wrapping_mul(31).wrapping_add(7);
        }
        pool.feed_raw_slice(&samples)?;
        assert!(pool.is_ready());
        assert!(pool.state.iter().any(|&b| b != 0));

        pool.notify_power_loss();
        assert!(pool.state.iter().all(|&b| b == 0));
        assert!(!pool.is_ready());

        pool.feed_raw_slice(&samples)?;
        assert!(pool.state.iter().any(|&b| b != 0));
        pool.reset_and_reseed();
        assert!(pool.state.iter().all(|&b| b == 0));
        assert!(!pool.is_ready());
        Ok(())
    }

    #[test]
    fn sha256_drop_clears_state_and_buffer() {
        let mut h = Sha256::new();
        h.update(b"sensitive-key-material");
        assert!(h.buf.iter().any(|&b| b != 0));
        drop(h);

        let mut h2 = Sha256::new();
        h2.update(b"secret");
        h2.buf_len = 6;
        h2.wipe();
        assert!(h2.h.iter().all(|&w| w == 0));
        assert!(h2.buf.iter().all(|&b| b == 0));
        assert_eq!(h2.buf_len, 0);
        assert_eq!(h2.total_bits, 0);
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
    fn conditioned_entropy_debug_redacts_state_and_fills_deterministically()
    -> Result<(), CryptoError> {
        let mut pool_a = ConditionedEntropy::new(SiliconStepping::HostOs);
        let mut pool_b = ConditionedEntropy::new(SiliconStepping::HostOs);
        let mut samples = [0u8; STARTUP_HEALTH_SAMPLES];
        for (i, b) in samples.iter_mut().enumerate() {
            *b = (i as u8).wrapping_mul(29).wrapping_add(11);
        }
        pool_a.feed_raw_slice(&samples)?;
        pool_b.feed_raw_slice(&samples)?;

        let mut dbg = StackFmtBuf::new();
        assert!(core::fmt::write(&mut dbg, format_args!("{pool_a:?}")).is_ok());
        let text = dbg.as_str().map_err(|_| CryptoError::VerificationFailed)?;
        assert!(text.contains("ConditionedEntropy"));
        assert!(!text.contains("state"));

        let mut out_a = [0u8; 48];
        let mut out_b = [0u8; 48];
        pool_a.fill_conditioned_bytes(&mut out_a)?;
        pool_b.fill_conditioned_bytes(&mut out_b)?;
        assert_eq!(out_a, out_b);
        assert_eq!(pool_a.bytes_since_reseed, 48);
        assert_eq!(pool_b.bytes_since_reseed, 48);
        Ok(())
    }

    #[test]
    fn entropy_fault_wipes_state_and_error_output_and_power_loss_resets_health_windows()
    -> Result<(), CryptoError> {
        let mut pool = ConditionedEntropy::with_cutoffs(SiliconStepping::HostOs, 4, 16)?;
        let mut samples = [0u8; STARTUP_HEALTH_SAMPLES];
        for (i, b) in samples.iter_mut().enumerate() {
            *b = (i as u8).wrapping_mul(37).wrapping_add(5);
        }
        pool.feed_raw_slice(&samples)?;
        assert!(pool.is_ready());
        assert!(pool.state.iter().any(|&b| b != 0));

        pool.feed_raw_sample(0xAA)?;
        pool.feed_raw_sample(0xAA)?;
        pool.feed_raw_sample(0xAA)?;
        assert_eq!(pool.rct.run_len, 3);

        pool.notify_power_loss();
        assert!(pool.rct.last_sample.is_none());
        assert_eq!(pool.rct.run_len, 0);
        assert!(pool.apt.window_ref.is_none());
        assert_eq!(pool.apt.window_count, 0);
        assert_eq!(pool.apt.matches, 0);
        assert_eq!(pool.feed_raw_sample(0xAA), Ok(()));

        pool.feed_raw_slice(&samples)?;
        assert!(pool.is_ready());

        pool.feed_raw_sample(0xBB)?;
        pool.feed_raw_sample(0xBB)?;
        pool.feed_raw_sample(0xBB)?;
        assert_eq!(pool.feed_raw_sample(0xBB), Err(CryptoError::EntropyFault));
        assert!(pool.is_faulted());
        assert!(!pool.is_ready());
        assert!(pool.state.iter().all(|&b| b == 0));

        let mut dirty = [0xA5u8; 32];
        assert_eq!(
            pool.fill_conditioned_bytes(&mut dirty),
            Err(CryptoError::EntropyFault)
        );
        assert_eq!(dirty, [0u8; 32]);
        Ok(())
    }

    #[test]
    fn reseed_after_budget_exhaustion_requires_full_startup_target_samples()
    -> Result<(), CryptoError> {
        // HostOs requires STARTUP_HEALTH_SAMPLES (64) fresh samples to clear MAX_BYTES_PER_RESEED.
        let mut host = ConditionedEntropy::new(SiliconStepping::HostOs);
        let mut seq = 0u8;
        let mut next_sample = || {
            let v = seq.wrapping_mul(37).wrapping_add(11);
            seq = seq.wrapping_add(1);
            v
        };
        for _ in 0..STARTUP_HEALTH_SAMPLES {
            host.feed_raw_sample(next_sample())?;
        }
        assert!(host.is_ready());

        let mut chunk = [0u8; 64];
        for _ in 0..(MAX_BYTES_PER_RESEED / 64) {
            host.fill_conditioned_bytes(&mut chunk)?;
        }
        assert_eq!(
            host.fill_conditioned_bytes(&mut chunk),
            Err(CryptoError::EntropyFault)
        );

        // Feeding 1..(STARTUP_HEALTH_SAMPLES - 1) samples must NOT clear the reseed cap.
        for _ in 0..(STARTUP_HEALTH_SAMPLES - 1) {
            host.feed_raw_sample(next_sample())?;
            let mut probe = [0xCCu8; 16];
            assert_eq!(
                host.fill_conditioned_bytes(&mut probe),
                Err(CryptoError::EntropyFault)
            );
            assert_eq!(probe, [0u8; 16]);
        }

        // The startup_target-th healthy sample completes reseed and restores output.
        host.feed_raw_sample(next_sample())?;
        assert_eq!(host.bytes_since_reseed, 0);
        assert_eq!(host.reseed_samples, 0);
        host.fill_conditioned_bytes(&mut chunk)?;
        assert_eq!(host.bytes_since_reseed, 64);

        // RP2350 A2 stepping (PCN 28) requires 2x (128) healthy samples for reseed.
        let mut a2 = ConditionedEntropy::new(SiliconStepping::Rp2350A2);
        let a2_target = SiliconStepping::Rp2350A2.startup_target();
        assert_eq!(a2_target, STARTUP_HEALTH_SAMPLES * 2);
        for _ in 0..a2_target {
            a2.feed_raw_sample(next_sample())?;
        }
        assert!(a2.is_ready());
        for _ in 0..(MAX_BYTES_PER_RESEED / 64) {
            a2.fill_conditioned_bytes(&mut chunk)?;
        }
        for _ in 0..STARTUP_HEALTH_SAMPLES {
            a2.feed_raw_sample(next_sample())?;
        }
        assert_eq!(
            a2.fill_conditioned_bytes(&mut chunk),
            Err(CryptoError::EntropyFault)
        );
        for _ in 0..(STARTUP_HEALTH_SAMPLES - 1) {
            a2.feed_raw_sample(next_sample())?;
        }
        assert_eq!(
            a2.fill_conditioned_bytes(&mut chunk),
            Err(CryptoError::EntropyFault)
        );
        a2.feed_raw_sample(next_sample())?;
        a2.fill_conditioned_bytes(&mut chunk)?;
        assert_eq!(a2.bytes_since_reseed, 64);
        Ok(())
    }
}
