//! Offline `.srx-depot/` artifact mapping, `OQ-1`/`G8` pin checks, `Backend Tier 1`
//! crypto-exclusion wall, and `RP2350` offline image budgets (`Shulni ADR-0006`).

use core::fmt;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs::{self, OpenOptions};
use std::io::Read as _;
use std::path::Path;

const MAX_DEPOT_FILE_BYTES: usize = 16 * 1024 * 1024;

pub(crate) fn check_safe_ancestors_nofollow(path: &Path) -> Result<(), String> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        for ancestor in parent.ancestors() {
            if ancestor.as_os_str().is_empty()
                || crate::backend_common::is_system_root_symlink(ancestor)
            {
                continue;
            }
            match fs::symlink_metadata(ancestor) {
                Ok(meta) => {
                    if crate::backend_common::is_symlink_or_reparse(&meta)
                        || !meta.file_type().is_dir()
                    {
                        return Err(format!(
                            "Refusing to traverse symlink or non-directory ancestor '{}'.",
                            ancestor.display()
                        ));
                    }
                }
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
                Err(err) => {
                    return Err(format!(
                        "Failed inspecting ancestor '{}': {err}",
                        ancestor.display()
                    ));
                }
            }
        }
    }
    Ok(())
}

fn check_safe_dir_nofollow(dir: &Path) -> Result<(), String> {
    check_safe_ancestors_nofollow(dir)?;
    let dir_meta = fs::symlink_metadata(dir)
        .map_err(|e| format!("Failed inspecting '{}': {e}", dir.display()))?;
    if crate::backend_common::is_symlink_or_reparse(&dir_meta) || !dir_meta.file_type().is_dir() {
        return Err(format!(
            "Refusing to load symlink or non-directory depot '{}'.",
            dir.display()
        ));
    }
    Ok(())
}

fn read_regular_file_capped(path: &Path, max_bytes: usize) -> Result<Vec<u8>, String> {
    check_safe_ancestors_nofollow(path)?;
    let pre = fs::symlink_metadata(path)
        .map_err(|e| format!("Failed inspecting '{}': {e}", path.display()))?;
    if crate::backend_common::is_symlink_or_reparse(&pre) || !pre.file_type().is_file() {
        return Err(format!(
            "Refusing to read symlink or non-regular file '{}'.",
            path.display()
        ));
    }
    if pre.len() > max_bytes as u64 {
        return Err(format!(
            "File '{}' exceeds {max_bytes} byte cap ({} bytes).",
            path.display(),
            pre.len()
        ));
    }
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        opts.custom_flags(crate::unix_open_custom_flags());
    }
    let file = opts
        .open(path)
        .map_err(|e| format!("Failed opening '{}': {e}", path.display()))?;
    let post = file
        .metadata()
        .map_err(|e| format!("Failed stating '{}': {e}", path.display()))?;
    if crate::backend_common::is_symlink_or_reparse(&post) || !post.file_type().is_file() {
        return Err(format!(
            "Opened descriptor '{}' is not a regular file.",
            path.display()
        ));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        if pre.dev() != post.dev() || pre.ino() != post.ino() {
            return Err(format!(
                "File '{}' changed identity while opening.",
                path.display()
            ));
        }
    }
    if post.len() > max_bytes as u64 {
        return Err(format!(
            "File '{}' exceeds {max_bytes} byte cap ({} bytes).",
            path.display(),
            post.len()
        ));
    }
    let cap = (max_bytes as u64).saturating_add(1);
    let mut buf = Vec::with_capacity((post.len() as usize).min(max_bytes));
    file.take(cap)
        .read_to_end(&mut buf)
        .map_err(|e| format!("Failed reading '{}': {e}", path.display()))?;
    if buf.len() > max_bytes {
        return Err(format!(
            "File '{}' exceeded {max_bytes} byte cap while reading.",
            path.display()
        ));
    }
    Ok(buf)
}

/// Sentinel stored in `.srx/c11-toolchains.yaml` before CI pins a binary SHA-256.
pub const UNPINNED_DIGEST_SENTINEL: &str = "unpinned-host-dev";
/// Maximum `RP2350` static SRAM budget (`256 KiB`, `G5`).
pub const RP2350_MAX_STATIC_SRAM_BYTES: usize = 256 * 1024;
/// Maximum `RP2350` PQC SRAM budget (`24 KiB`, `G17`).
pub const RP2350_MAX_PQC_SRAM_BYTES: usize = 24 * 1024;
/// Maximum `RP2350` Flash budget (`64 KiB`, `G5`/`G17`).
pub const RP2350_MAX_FLASH_BYTES: usize = 64 * 1024;
/// Sharbh proximity BLE GATT service UUID mirrored for future `sn-sys` bindings (`Shulni ADR-0006`).
pub const SN_PROXIMITY_SERVICE_UUID: &str = "6E400001-B5A3-F393-E0A9-E50E24DCCA9E";
/// Maximum BLE GATT ATT payload length in bytes (`ADR-0018`).
pub const SN_PROXIMITY_MAX_ATT_BYTES: usize = 512;
/// Soft payload cap for proximity sync before falling back to `.srx-depot/` (`64 KiB`).
pub const SN_PROXIMITY_SOFT_BYTES: usize = 64 * 1024;
/// Hard payload cap for proximity sync (`256 KiB`).
pub const SN_PROXIMITY_HARD_BYTES: usize = 256 * 1024;
/// Minimum `bao-tree` leaf size in bytes (`1 KiB`).
pub const SN_PROXIMITY_MIN_LEAF_BYTES: usize = 1_024;
/// Maximum `bao-tree` leaf size in bytes (`4 KiB`).
pub const SN_PROXIMITY_MAX_LEAF_BYTES: usize = 4_096;
/// Fixed traffic-analysis-resistant envelope padding buckets (`ADR-0018`).
pub const SN_PROXIMITY_PAD_BUCKETS: &[usize] = &[512, 1_024, 2_048, 4_096, 16_384, 65_536, 262_144];
/// Length prefix inside padded proximity envelopes (`u32` LE byte count).
pub const SN_PROXIMITY_LEN_PREFIX_BYTES: usize = 4;
/// FIPS 203 `ML-KEM-768` encapsulation key length in bytes (`X-Wing` hybrid contract).
pub const SN_MLKEM768_EK_BYTES: usize = 1_184;
/// FIPS 203 `ML-KEM-768` decapsulation key length in bytes (`X-Wing` hybrid contract).
pub const SN_MLKEM768_DK_BYTES: usize = 2_400;
/// FIPS 203 `ML-KEM-768` ciphertext length in bytes (`X-Wing` hybrid contract).
pub const SN_MLKEM768_CT_BYTES: usize = 1_088;
/// `X-Wing` combined shared secret length in bytes.
pub const SN_XWING_SS_BYTES: usize = 32;
/// Trailing 6-byte `X-Wing` combiner label `\.//^\`.
pub const SN_XWING_LABEL: [u8; 6] = [0x5c, 0x2e, 0x2f, 0x2f, 0x5e, 0x5c];
/// Header prefix for optical Base45 QR `SyncFrontier` frames.
pub const SN_FRONTIER_QR_PREFIX: &str = "SRX-FRONTIER-V1:";
/// Maximum binary payload per QR version-40 byte frame.
pub const SN_FRONTIER_QR_MAX_BINARY_BYTES: usize = 2_953;
/// Maximum RFC 9285 Base45 alphanumeric characters per QR frame.
pub const SN_FRONTIER_QR_MAX_BASE45_CHARS: usize = 4_296;
/// Maximum byte length of the `SRX-FRONTIER-V1:<idx>/<total>:` optical frame header.
pub const SN_FRONTIER_QR_HEADER_BYTES: usize = 20;
/// Maximum Base45 payload characters per QR frame after subtracting the optical header.
pub const SN_FRONTIER_QR_MAX_PAYLOAD_BASE45_CHARS: usize =
    SN_FRONTIER_QR_MAX_BASE45_CHARS - SN_FRONTIER_QR_HEADER_BYTES;
/// Maximum numbered optical frames permitted for one `SyncFrontier` waterline.
pub const SN_FRONTIER_QR_MAX_FRAMES: u8 = 8;
/// Maximum total wire bytes for one optical QR frame (`prefix + "8/8:" + base45`).
pub const SN_FRONTIER_QR_MAX_FRAME_BYTES: usize =
    SN_FRONTIER_QR_PREFIX.len() + 4 + SN_FRONTIER_QR_MAX_PAYLOAD_BASE45_CHARS;
/// Detached `G17.5` composite signature length (`ML-DSA-65 + Ed25519`) in bytes.
pub const SN_DEPOT_COMPSIG_BYTES: usize = 3_405;
/// Maximum accepted byte length for a serialized `SyncFrontierWaterline` TOML document (`16 KiB`).
pub const SN_FRONTIER_WATERLINE_MAX_TOML_BYTES: usize = 16 * 1024;
/// Maximum payload bytes for high-priority DTN control preemption pool (`4 KiB`).
pub const SN_DTN_CONTROL_MAX_BYTES: usize = 4_096;
/// Discovery-key (`K_disc`) epoch rotation interval in seconds (`15 min`).
pub const SN_DTN_KDISC_ROTATION_SECS: u64 = 900;
/// Maximum allowed decompression expansion ratio for DTN payloads.
pub const SN_DTN_MAX_COMPRESSION_RATIO: usize = 8;
/// Maximum payload bytes for the optional BLE L2CAP CoC fast path (`1 MiB`).
pub const SN_L2CAP_COC_MAX_BYTES: usize = 1_048_576;
/// Minimum dynamic LE PSM permitted for L2CAP CoC (`0x0080`).
pub const SN_L2CAP_PSM_MIN: u16 = 0x0080;
/// Maximum dynamic LE PSM permitted for L2CAP CoC (`0x00FF`).
pub const SN_L2CAP_PSM_MAX: u16 = 0x00FF;
/// Minimum L2CAP CoC MTU in bytes.
pub const SN_L2CAP_MIN_MTU: u16 = 512;
/// Maximum L2CAP CoC MTU in bytes.
pub const SN_L2CAP_MAX_MTU: u16 = 4_096;
/// Maximum ASCII length of an offline `srx bundle export --change <id>` identifier.
pub const SN_CHANGE_BUNDLE_ID_MAX_LEN: usize = 64;

/// Optional BLE L2CAP CoC fast-path contract mirrored from Sharbh `ADR-0018`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SnL2capCocContract {
    pub psm: u16,
    pub mtu: u16,
    pub max_payload_bytes: usize,
    pub fallback_to_gatt: bool,
}

impl Default for SnL2capCocContract {
    fn default() -> Self {
        Self {
            psm: SN_L2CAP_PSM_MIN,
            mtu: 2_048,
            max_payload_bytes: SN_L2CAP_COC_MAX_BYTES,
            fallback_to_gatt: true,
        }
    }
}

impl SnL2capCocContract {
    /// Validates fail-closed L2CAP CoC fast-path bounds and mandatory GATT fallback.
    pub fn validate(&self) -> Result<(), DepotPolicyError> {
        if !(SN_L2CAP_PSM_MIN..=SN_L2CAP_PSM_MAX).contains(&self.psm) {
            return Err(DepotPolicyError::InvalidGattContract(format!(
                "l2cap psm 0x{:04x} outside 0x{SN_L2CAP_PSM_MIN:04x}..=0x{SN_L2CAP_PSM_MAX:04x}",
                self.psm
            )));
        }
        if !(SN_L2CAP_MIN_MTU..=SN_L2CAP_MAX_MTU).contains(&self.mtu) {
            return Err(DepotPolicyError::InvalidGattContract(format!(
                "l2cap mtu {} outside {SN_L2CAP_MIN_MTU}..={SN_L2CAP_MAX_MTU}",
                self.mtu
            )));
        }
        if self.max_payload_bytes == 0 || self.max_payload_bytes > SN_L2CAP_COC_MAX_BYTES {
            return Err(DepotPolicyError::InvalidGattContract(format!(
                "l2cap max_payload_bytes {} outside 1..={SN_L2CAP_COC_MAX_BYTES}",
                self.max_payload_bytes
            )));
        }
        if !self.fallback_to_gatt {
            return Err(DepotPolicyError::InvalidGattContract(
                "l2cap fallback_to_gatt must remain true".to_owned(),
            ));
        }
        Ok(())
    }
}

/// Priority pool assignment for split DTN control/bulk scheduling (`ADR-0018`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SnDtnPriorityPool {
    Control,
    Bulk,
}

/// Wire contract for a one-time signed delivery tombstone (`ADR-0018`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SnDeliveryTombstoneContract {
    pub bundle_id: [u8; 32],
    pub tombstone_vk: [u8; 32],
    pub tombstone_sig_len: usize,
    pub k_disc_epoch: u64,
}

const TIER1_CRYPTO_WALL_MARKERS: &[&str] = &[
    "@crypto_leaf",
    "HostOsSlab",
    "McuStaticVault",
    "srx_pqc_",
    "mlkem768",
    "xwing_",
    "chacha20_poly1305",
    "ed25519_sign",
];

/// Classification of an offline artifact delivered inside `.srx-depot/` (`Shulni ADR-0006`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DepotArtifactKind {
    C11Toolchain,
    G8Bootstrap,
    StdlibSnapshot,
    G17PqcArchive,
    SourceDiff,
    EditCas,
    UnpinnedC11Emit,
}

/// Three-lane quarantine destination mirrored from Sharbh `ADR-0017`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum QuarantineLane {
    AutoPinned = 1,
    HumanReview = 2,
    Hardened = 3,
}

/// Typed policy error returned by Shulni offline depot checks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DepotPolicyError {
    Stage2ReproducibilityMismatch {
        stage2a: String,
        stage2b: String,
    },
    CryptoExclusionViolation(String),
    Rp2350BudgetExceeded {
        metric: &'static str,
        actual: usize,
        limit: usize,
    },
    InvalidGattContract(String),
    InvalidPayloadSize(usize),
    UnpinnedOrUnknownDigest(String),
}

impl fmt::Display for DepotPolicyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Stage2ReproducibilityMismatch { stage2a, stage2b } => {
                write!(f, "G8 Stage 2 mismatch: 2a={stage2a} 2b={stage2b}")
            }
            Self::CryptoExclusionViolation(marker) => {
                write!(f, "Backend Tier 1 crypto exclusion violated by `{marker}`")
            }
            Self::Rp2350BudgetExceeded {
                metric,
                actual,
                limit,
            } => {
                write!(f, "RP2350 budget exceeded for {metric}: {actual} > {limit}")
            }
            Self::InvalidGattContract(reason) => {
                write!(f, "invalid sn-sys BLE GATT contract: {reason}")
            }
            Self::InvalidPayloadSize(bytes) => {
                write!(
                    f,
                    "proximity payload size {bytes} outside 1..={}",
                    SN_PROXIMITY_HARD_BYTES - SN_PROXIMITY_LEN_PREFIX_BYTES
                )
            }
            Self::UnpinnedOrUnknownDigest(digest) => {
                write!(f, "unpinned or unknown depot sha256_hex: `{digest}`")
            }
        }
    }
}

impl std::error::Error for DepotPolicyError {}

/// Returns `true` only for a 64-char non-zero ASCII hex SHA-256 pin.
pub fn is_valid_pinned_sha256(raw: &str) -> bool {
    if raw == UNPINNED_DIGEST_SENTINEL || raw.len() != 64 {
        return false;
    }
    raw.bytes().all(|b| b.is_ascii_hexdigit()) && raw.bytes().any(|b| b != b'0')
}

/// Routes an offline `.srx-depot/` artifact into the fail-closed Sharbh quarantine lane.
pub fn classify_offline_artifact(
    kind: DepotArtifactKind,
    artifact_bytes: &[u8],
    local_pinned_sha256: Option<&str>,
) -> QuarantineLane {
    match kind {
        DepotArtifactKind::C11Toolchain
        | DepotArtifactKind::G8Bootstrap
        | DepotArtifactKind::StdlibSnapshot
        | DepotArtifactKind::G17PqcArchive => {
            let Some(pin) = local_pinned_sha256 else {
                return QuarantineLane::Hardened;
            };
            if !is_valid_pinned_sha256(pin) {
                return QuarantineLane::Hardened;
            }
            let actual = crate::sha256::sha256_hex(artifact_bytes);
            if actual.eq_ignore_ascii_case(pin) {
                QuarantineLane::AutoPinned
            } else {
                QuarantineLane::Hardened
            }
        }
        DepotArtifactKind::SourceDiff | DepotArtifactKind::EditCas => QuarantineLane::HumanReview,
        DepotArtifactKind::UnpinnedC11Emit => QuarantineLane::Hardened,
    }
}

/// Verifies `G8` bit-identical reproducibility (`Stage 2a == Stage 2b`) via SHA-256.
pub fn verify_g8_reproducible_pair(
    stage2a_bytes: &[u8],
    stage2b_bytes: &[u8],
) -> Result<String, DepotPolicyError> {
    let stage2a = crate::sha256::sha256_hex(stage2a_bytes);
    let stage2b = crate::sha256::sha256_hex(stage2b_bytes);
    if stage2a == stage2b {
        Ok(stage2a)
    } else {
        Err(DepotPolicyError::Stage2ReproducibilityMismatch { stage2a, stage2b })
    }
}

fn parse_quoted_yaml_value(line: &str, prefix: &str) -> Option<String> {
    let rest = line.trim().strip_prefix(prefix)?.trim();
    let inner = rest.strip_prefix('"')?.strip_suffix('"')?;
    if inner.contains('"') || inner.contains('\\') || has_control_or_invisible(inner) {
        return None;
    }
    Some(inner.to_owned())
}

/// Parses `(target, sha256)` pin entries from `.srx/c11-toolchains.yaml` without external crates.
pub fn parse_c11_toolchain_pins(yaml_text: &str) -> Vec<(String, String)> {
    let mut pins = Vec::new();
    let mut current_target: Option<String> = None;
    for line in yaml_text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if trimmed.starts_with("- target:") || trimmed.starts_with("target:") {
            let prefix = if trimmed.starts_with("- target:") {
                "- target:"
            } else {
                "target:"
            };
            current_target = parse_quoted_yaml_value(trimmed, prefix).filter(|target| {
                target == target.trim() && !target.is_empty() && !target.starts_with('-')
            });
        } else if trimmed.starts_with("- ") || trimmed == "-" {
            current_target = None;
        } else if trimmed.starts_with("sha256:") {
            let target = current_target.take();
            if let (Some(target), Some(sha)) = (
                target,
                parse_quoted_yaml_value(trimmed, "sha256:")
                    .filter(|s| s == s.trim() && !s.is_empty()),
            ) {
                pins.push((target, sha));
            }
        }
    }
    pins
}

fn strip_c11_line_splices_once(input: &str) -> (String, bool) {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0usize;
    let mut changed = false;
    while i < bytes.len() {
        let prefix_len = if bytes[i] == b'\\' {
            1
        } else if bytes[i..].starts_with(b"??/") {
            3
        } else {
            0
        };
        if prefix_len > 0 {
            let mut j = i + prefix_len;
            while j < bytes.len() && matches!(bytes[j], b' ' | b'\t') {
                j += 1;
            }
            if j < bytes.len() && bytes[j] == b'\n' {
                i = j + 1;
                changed = true;
                continue;
            }
        }
        let Some(ch) = input[i..].chars().next() else {
            break;
        };
        out.push(ch);
        i += ch.len_utf8();
    }
    (out, changed)
}

fn strip_c11_token_paste_ops(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0usize;
    while i < bytes.len() {
        let op_len = if bytes[i..].starts_with(b"##") {
            2
        } else if bytes[i..].starts_with(b"%:%:") {
            4
        } else {
            0
        };
        if op_len > 0 {
            while out.ends_with([' ', '\t']) {
                let _ = out.pop();
            }
            i += op_len;
            while i < bytes.len() && matches!(bytes[i], b' ' | b'\t') {
                i += 1;
            }
            continue;
        }
        let Some(ch) = input[i..].chars().next() else {
            break;
        };
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn collapse_c11_line_splices(input: &str) -> String {
    let mut cur = input.to_owned();
    loop {
        let (next, changed) = strip_c11_line_splices_once(&cur);
        if !changed {
            return strip_c11_token_paste_ops(&next);
        }
        cur = next;
    }
}

/// Enforces the `Backend Tier 1` ISO C11 crypto-exclusion wall (`Shulni ADR-0006`).
pub fn verify_tier1_c11_crypto_exclusion(source: &str) -> Result<(), DepotPolicyError> {
    let lower = source.to_ascii_lowercase();
    let stripped_lower: String = source
        .chars()
        .filter(|&c| !is_bidi_or_invisible(c))
        .collect::<String>()
        .to_ascii_lowercase();
    let sanitized_lower = sanitize_lane_b_diff(source).to_ascii_lowercase();
    let spliced_lower = collapse_c11_line_splices(&sanitized_lower);
    for marker in TIER1_CRYPTO_WALL_MARKERS {
        let marker_lower = marker.to_ascii_lowercase();
        if lower.contains(&marker_lower)
            || stripped_lower.contains(&marker_lower)
            || sanitized_lower.contains(&marker_lower)
            || spliced_lower.contains(&marker_lower)
        {
            return Err(DepotPolicyError::CryptoExclusionViolation(
                (*marker).to_owned(),
            ));
        }
    }
    Ok(())
}

/// Enforces `RP2350` offline firmware image memory budgets (`G5`/`G17`).
pub fn validate_rp2350_offline_image(
    static_sram_bytes: usize,
    pqc_sram_bytes: usize,
    flash_bytes: usize,
) -> Result<(), DepotPolicyError> {
    if static_sram_bytes > RP2350_MAX_STATIC_SRAM_BYTES {
        return Err(DepotPolicyError::Rp2350BudgetExceeded {
            metric: "static_sram_bytes",
            actual: static_sram_bytes,
            limit: RP2350_MAX_STATIC_SRAM_BYTES,
        });
    }
    if pqc_sram_bytes > RP2350_MAX_PQC_SRAM_BYTES {
        return Err(DepotPolicyError::Rp2350BudgetExceeded {
            metric: "pqc_sram_bytes",
            actual: pqc_sram_bytes,
            limit: RP2350_MAX_PQC_SRAM_BYTES,
        });
    }
    if flash_bytes > RP2350_MAX_FLASH_BYTES {
        return Err(DepotPolicyError::Rp2350BudgetExceeded {
            metric: "flash_bytes",
            actual: flash_bytes,
            limit: RP2350_MAX_FLASH_BYTES,
        });
    }
    Ok(())
}

const fn is_bidi_or_invisible(ch: char) -> bool {
    crate::backend_common::is_bidi_or_invisible(ch)
}

fn skip_csi_sequence(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) {
    while let Some(&c) = chars.peek() {
        if ('0'..='?').contains(&c) {
            let _ = chars.next();
        } else {
            break;
        }
    }
    while let Some(&c) = chars.peek() {
        if (' '..='/').contains(&c) {
            let _ = chars.next();
        } else {
            break;
        }
    }
    if let Some(&c) = chars.peek()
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

/// Strips ANSI/C1 CSI/OSC/DCS/PM/APC/SOS escapes, C0/C1 control chars (except `\n` and `\t`), and BiDi/invisible/Tag chars.
pub fn sanitize_lane_b_diff(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '\x1b' => match chars.peek().copied() {
                Some('[') => {
                    let _ = chars.next();
                    skip_csi_sequence(&mut chars);
                }
                Some(']') => {
                    let _ = chars.next();
                    skip_st_sequence(&mut chars, true);
                }
                Some('P' | '^' | '_' | 'X') => {
                    let _ = chars.next();
                    skip_st_sequence(&mut chars, false);
                }
                Some('(' | ')' | '*' | '+' | '#' | '%') => {
                    while let Some(&c) = chars.peek() {
                        if ('!'..='/').contains(&c) {
                            let _ = chars.next();
                        } else {
                            break;
                        }
                    }
                    if let Some(&c) = chars.peek()
                        && ('0'..='~').contains(&c)
                    {
                        let _ = chars.next();
                    }
                }
                Some('0'..='~') => {
                    let _ = chars.next();
                }
                _ => {}
            },
            '\u{009B}' => {
                skip_csi_sequence(&mut chars);
            }
            '\u{009D}' => {
                skip_st_sequence(&mut chars, true);
            }
            '\u{0090}' | '\u{0098}' | '\u{009E}' | '\u{009F}' => {
                skip_st_sequence(&mut chars, false);
            }
            _ => {
                let code = ch as u32;
                if (code <= 0x1F && ch != '\n' && ch != '\t') || (0x7F..=0x9F).contains(&code) {
                    continue;
                }
                if is_bidi_or_invisible(ch) {
                    continue;
                }
                out.push(ch);
            }
        }
    }
    out
}

/// Future `sn-sys` BLE GATT transport contract mirrored from Sharbh `ADR-0018`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SnBleGattContract {
    pub service_uuid: String,
    pub max_att_bytes: usize,
    pub soft_payload_bytes: usize,
    pub hard_payload_bytes: usize,
    pub min_leaf_bytes: usize,
    pub max_leaf_bytes: usize,
    pub require_foreground_manual: bool,
}

impl Default for SnBleGattContract {
    fn default() -> Self {
        Self {
            service_uuid: SN_PROXIMITY_SERVICE_UUID.to_owned(),
            max_att_bytes: SN_PROXIMITY_MAX_ATT_BYTES,
            soft_payload_bytes: SN_PROXIMITY_SOFT_BYTES,
            hard_payload_bytes: SN_PROXIMITY_HARD_BYTES,
            min_leaf_bytes: SN_PROXIMITY_MIN_LEAF_BYTES,
            max_leaf_bytes: SN_PROXIMITY_MAX_LEAF_BYTES,
            require_foreground_manual: true,
        }
    }
}

impl SnBleGattContract {
    /// Validates fail-closed `sn-sys` BLE GATT invariants (`Shulni ADR-0006`).
    pub fn validate(&self) -> Result<(), DepotPolicyError> {
        if self.service_uuid != SN_PROXIMITY_SERVICE_UUID {
            return Err(DepotPolicyError::InvalidGattContract(format!(
                "service_uuid `{}` != {SN_PROXIMITY_SERVICE_UUID}",
                self.service_uuid
            )));
        }
        if self.max_att_bytes != SN_PROXIMITY_MAX_ATT_BYTES {
            return Err(DepotPolicyError::InvalidGattContract(format!(
                "max_att_bytes {} != {SN_PROXIMITY_MAX_ATT_BYTES}",
                self.max_att_bytes
            )));
        }
        if self.soft_payload_bytes == 0 || self.soft_payload_bytes > self.hard_payload_bytes {
            return Err(DepotPolicyError::InvalidGattContract(
                "soft_payload_bytes must be within 1..=hard_payload_bytes".to_owned(),
            ));
        }
        if self.hard_payload_bytes > SN_PROXIMITY_HARD_BYTES {
            return Err(DepotPolicyError::InvalidGattContract(format!(
                "hard_payload_bytes {} > {SN_PROXIMITY_HARD_BYTES}",
                self.hard_payload_bytes
            )));
        }
        if self.min_leaf_bytes < SN_PROXIMITY_MIN_LEAF_BYTES
            || self.max_leaf_bytes > SN_PROXIMITY_MAX_LEAF_BYTES
            || self.min_leaf_bytes > self.max_leaf_bytes
        {
            return Err(DepotPolicyError::InvalidGattContract(
                "leaf size bounds must lie within 1024..=4096".to_owned(),
            ));
        }
        if !self.require_foreground_manual {
            return Err(DepotPolicyError::InvalidGattContract(
                "require_foreground_manual must remain true".to_owned(),
            ));
        }
        Ok(())
    }
}

/// Selects the smallest fixed padding bucket fitting `4 + payload_len` bytes.
pub fn select_padding_bucket(payload_len: usize) -> Result<usize, DepotPolicyError> {
    if payload_len == 0 {
        return Err(DepotPolicyError::InvalidPayloadSize(0));
    }
    let framed = payload_len
        .checked_add(SN_PROXIMITY_LEN_PREFIX_BYTES)
        .ok_or(DepotPolicyError::InvalidPayloadSize(payload_len))?;
    if framed > SN_PROXIMITY_HARD_BYTES {
        return Err(DepotPolicyError::InvalidPayloadSize(payload_len));
    }
    for &bucket in SN_PROXIMITY_PAD_BUCKETS {
        if framed <= bucket {
            return Ok(bucket);
        }
    }
    Err(DepotPolicyError::InvalidPayloadSize(payload_len))
}

/// Prefixes `plain` with its `u32` LE length and zero-pads to the smallest canonical bucket.
pub fn pad_proximity_envelope(plain: &[u8]) -> Result<Vec<u8>, DepotPolicyError> {
    let bucket = select_padding_bucket(plain.len())?;
    let len_u32 = u32::try_from(plain.len())
        .map_err(|_| DepotPolicyError::InvalidPayloadSize(plain.len()))?;
    let mut out = vec![0u8; bucket];
    out[0..SN_PROXIMITY_LEN_PREFIX_BYTES].copy_from_slice(&len_u32.to_le_bytes());
    out[SN_PROXIMITY_LEN_PREFIX_BYTES..SN_PROXIMITY_LEN_PREFIX_BYTES + plain.len()]
        .copy_from_slice(plain);
    Ok(out)
}

/// Validates canonical minimal bucket sizing and zero tail padding, returning the inner bytes.
pub fn unpad_proximity_envelope(padded: &[u8]) -> Result<Vec<u8>, DepotPolicyError> {
    if !SN_PROXIMITY_PAD_BUCKETS.contains(&padded.len()) {
        return Err(DepotPolicyError::InvalidPayloadSize(padded.len()));
    }
    let inner_len = u32::from_le_bytes([padded[0], padded[1], padded[2], padded[3]]) as usize;
    let end = inner_len
        .checked_add(SN_PROXIMITY_LEN_PREFIX_BYTES)
        .ok_or(DepotPolicyError::InvalidPayloadSize(inner_len))?;
    if inner_len == 0 || end > padded.len() {
        return Err(DepotPolicyError::InvalidPayloadSize(inner_len));
    }
    if select_padding_bucket(inner_len)? != padded.len() {
        return Err(DepotPolicyError::InvalidGattContract(
            "non-minimal proximity padding bucket".to_owned(),
        ));
    }
    if padded[end..].iter().fold(0u8, |acc, &b| acc | b) != 0 {
        return Err(DepotPolicyError::InvalidGattContract(
            "non-zero trailing proximity padding byte".to_owned(),
        ));
    }
    Ok(padded[SN_PROXIMITY_LEN_PREFIX_BYTES..end].to_vec())
}

fn parse_manifest_sha256_line(line: &str) -> Option<Result<String, DepotPolicyError>> {
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed.starts_with('#') {
        return None;
    }
    let after_key = trimmed.strip_prefix("sha256_hex")?;
    if !after_key.starts_with(|c: char| c.is_ascii_whitespace() || c == '=') {
        return None;
    }
    let Some(after_eq) = after_key.trim_start().strip_prefix('=') else {
        return Some(Err(DepotPolicyError::UnpinnedOrUnknownDigest(
            trimmed.to_owned(),
        )));
    };
    let val = after_eq.trim();
    let Some(inner) = val.strip_prefix('"').and_then(|s| s.strip_suffix('"')) else {
        return Some(Err(DepotPolicyError::UnpinnedOrUnknownDigest(
            trimmed.to_owned(),
        )));
    };
    if inner.contains('"') {
        return Some(Err(DepotPolicyError::UnpinnedOrUnknownDigest(
            trimmed.to_owned(),
        )));
    }
    Some(Ok(inner.to_owned()))
}

/// Verifies every `sha256_hex` entry in an offline `.srx-depot/manifest.toml` against
/// pinned `OQ-1` C11 digests and a verified `G8` `Stage 2a == Stage 2b` bootstrap digest.
pub fn verify_shulni_depot_manifest_pins(
    manifest_toml: &str,
    pinned_c11_digests: &[String],
    g8_stage2a_sha256: &str,
    g8_stage2b_sha256: &str,
) -> Result<Vec<String>, DepotPolicyError> {
    if manifest_toml
        .chars()
        .any(|c| !matches!(c, '\n' | '\r' | '\t') && (c.is_control() || is_bidi_or_invisible(c)))
    {
        return Err(DepotPolicyError::UnpinnedOrUnknownDigest(
            "manifest contains disallowed control or invisible characters".to_owned(),
        ));
    }
    if !is_valid_pinned_sha256(g8_stage2a_sha256) || !is_valid_pinned_sha256(g8_stage2b_sha256) {
        return Err(DepotPolicyError::UnpinnedOrUnknownDigest(
            g8_stage2a_sha256.to_owned(),
        ));
    }
    if !g8_stage2a_sha256.eq_ignore_ascii_case(g8_stage2b_sha256) {
        return Err(DepotPolicyError::Stage2ReproducibilityMismatch {
            stage2a: g8_stage2a_sha256.to_owned(),
            stage2b: g8_stage2b_sha256.to_owned(),
        });
    }
    for pin in pinned_c11_digests {
        if !is_valid_pinned_sha256(pin) {
            return Err(DepotPolicyError::UnpinnedOrUnknownDigest(pin.clone()));
        }
    }

    let mut verified = Vec::new();
    for line in manifest_toml.lines() {
        let Some(hex_res) = parse_manifest_sha256_line(line) else {
            continue;
        };
        let hex = hex_res?;
        if !is_valid_pinned_sha256(&hex) {
            return Err(DepotPolicyError::UnpinnedOrUnknownDigest(hex));
        }
        let matches_g8 = hex.eq_ignore_ascii_case(g8_stage2a_sha256);
        let matches_c11 = pinned_c11_digests
            .iter()
            .any(|p| hex.eq_ignore_ascii_case(p));
        if !matches_g8 && !matches_c11 {
            return Err(DepotPolicyError::UnpinnedOrUnknownDigest(hex));
        }
        verified.push(hex.to_ascii_lowercase());
    }
    if verified.is_empty() {
        return Err(DepotPolicyError::UnpinnedOrUnknownDigest(
            "manifest contains no sha256_hex entries".to_owned(),
        ));
    }
    Ok(verified)
}

const BUNDLE_MAGIC: &str = "SN-BUNDLE-V1";
const DEPOT_INDEX_FILE: &str = "sn.depot.yaml";
const MAX_DEPOT_PACKAGES: usize = 4_096;

fn parse_strict_u32(raw: &str) -> Option<u32> {
    let t = raw.trim();
    if t.is_empty() || !t.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    if t.len() > 1 && t.starts_with('0') {
        return None;
    }
    t.parse::<u32>().ok()
}

/// Character policy for Shulni source Unicode screening (`SN-ASSURE-01`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnicodeScanMode {
    /// Code, comments, identifiers, and manifest syntax: rejects controls, BiDi, Tags, and VS.
    StrictIdentifier,
    /// Quoted string literals: permits `ZWJ` (`U+200D`), `VS16` (`U+FE0F`), `\n`, `\r`, and `\t`.
    ContentLiteral,
}

/// Reports whether `ch` is forbidden under `mode`.
pub fn is_forbidden_unicode(ch: char, mode: UnicodeScanMode) -> bool {
    if matches!(mode, UnicodeScanMode::ContentLiteral)
        && matches!(ch, '\n' | '\r' | '\t' | '\u{200D}' | '\u{FE0F}')
    {
        return false;
    }
    ch.is_control() || is_bidi_or_invisible(ch)
}

/// Scans Shulni source text for forbidden control, BiDi, Tag, or Variation Selector codepoints.
/// Returns `(byte_offset, line, col, ch)` for the first violation.
pub fn find_forbidden_source_unicode(src: &str) -> Option<(usize, usize, usize, char)> {
    let bytes = src.as_bytes();
    let bad_idx = bytes
        .iter()
        .position(|&b| b >= 0x7F || (b < 0x20 && b != b'\n' && b != b'\t' && b != b'\r'))?;
    if bytes[bad_idx] < 0x80 && bytes[bad_idx..].is_ascii() {
        let mut line = 1usize;
        let mut col = 1usize;
        for &b in &bytes[..bad_idx] {
            if b == b'\n' {
                line += 1;
                col = 1;
            } else {
                col += 1;
            }
        }
        return Some((bad_idx, line, col, bytes[bad_idx] as char));
    }

    let mut line = 1usize;
    let mut col = 1usize;
    let mut in_string = false;
    let mut escaped = false;
    let mut in_line_comment = false;
    let mut prev_slash = false;

    for (idx, ch) in src.char_indices() {
        if in_line_comment {
            if ch == '\n' {
                in_line_comment = false;
                line += 1;
                col = 1;
                continue;
            }
            if ch != '\r'
                && ch != '\t'
                && is_forbidden_unicode(ch, UnicodeScanMode::StrictIdentifier)
            {
                return Some((idx, line, col, ch));
            }
            col += ch.len_utf8();
            continue;
        }
        if in_string {
            if is_forbidden_unicode(ch, UnicodeScanMode::ContentLiteral) {
                return Some((idx, line, col, ch));
            }
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            if ch == '\n' {
                line += 1;
                col = 1;
            } else {
                col += ch.len_utf8();
            }
            continue;
        }
        if ch == '\n' {
            prev_slash = false;
            line += 1;
            col = 1;
            continue;
        }
        if ch != '\r' && ch != '\t' && is_forbidden_unicode(ch, UnicodeScanMode::StrictIdentifier) {
            return Some((idx, line, col, ch));
        }
        if ch == '"' {
            prev_slash = false;
            in_string = true;
        } else if ch == '/' && prev_slash {
            prev_slash = false;
            in_line_comment = true;
        } else {
            prev_slash = ch == '/';
        }
        col += ch.len_utf8();
    }
    None
}

pub(crate) fn has_control_or_invisible(raw: &str) -> bool {
    raw.chars()
        .any(|c| c.is_control() || is_bidi_or_invisible(c))
}

/// One pinned package entry parsed from `sn.depot.yaml`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DepotPkgEntry {
    pub name: String,
    pub version: String,
    pub dir_name: String,
    pub sha256: String,
    pub mcu_ready: bool,
}

/// Verified offline package index parsed from `sn.depot.yaml`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DepotIndex {
    pub schema_version: u32,
    pub root_name: String,
    pub root_version: String,
    pub packages: BTreeMap<String, DepotPkgEntry>,
}

fn parse_depot_yaml_str(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.starts_with('"') || trimmed.ends_with('"') {
        let Some(inner) = trimmed.strip_prefix('"').and_then(|s| s.strip_suffix('"')) else {
            return Err("Malformed quoted string in depot YAML.".to_owned());
        };
        if inner.contains('"') || inner.contains('\\') {
            return Err("Disallowed quote or escape in depot YAML string.".to_owned());
        }
        Ok(inner.to_owned())
    } else {
        if trimmed.contains('"') || trimmed.contains('\\') {
            return Err("Disallowed quote or escape in depot YAML value.".to_owned());
        }
        Ok(trimmed.to_owned())
    }
}

/// Rejects empty, backslash, control, BiDi, or Tag characters in manifest dependency paths.
/// Containment policy (absolute paths, `..`, symlinks) is enforced by `pkg.rs`.
pub fn validate_manifest_dep_path_syntax(rel: &str) -> Result<(), String> {
    if rel.trim().is_empty() {
        return Err("Path must not be empty.".to_owned());
    }
    if rel.contains('\\') || rel.contains('\0') {
        return Err(format!("Unsafe path rejected: '{rel}'."));
    }
    if rel
        .chars()
        .any(|c| c.is_control() || is_bidi_or_invisible(c))
    {
        return Err(format!("Control or invisible character in path: '{rel}'."));
    }
    for seg in rel.split('/') {
        if is_windows_reserved_stem(seg) {
            return Err(format!("Reserved device segment rejected: '{rel}'."));
        }
    }
    Ok(())
}

/// Rejects empty, absolute, backslash, drive-prefixed, control/invisible-char, or empty-segment paths.
/// Allows relative `..` segments syntactically; callers enforce canonical root containment.
pub fn validate_path_hygiene(rel: &str) -> Result<(), String> {
    if rel.trim().is_empty() {
        return Err("Path must not be empty.".to_owned());
    }
    if rel.starts_with('/') || rel.contains('\\') || rel.contains('\0') || rel.contains(':') {
        return Err(format!("Unsafe path rejected: '{rel}'."));
    }
    if rel
        .chars()
        .any(|c| c.is_control() || is_bidi_or_invisible(c))
    {
        return Err(format!("Control or invisible character in path: '{rel}'."));
    }
    for seg in rel.split('/') {
        if seg.trim().is_empty() {
            return Err(format!("Empty path segment rejected: '{rel}'."));
        }
        if is_windows_reserved_stem(seg) {
            return Err(format!("Reserved device segment rejected: '{rel}'."));
        }
    }
    Ok(())
}

pub(crate) fn validate_safe_rel_path(rel: &str) -> Result<(), String> {
    validate_path_hygiene(rel)?;
    for seg in rel.split('/') {
        if seg == "." || seg == ".." {
            return Err(format!(
                "Path traversal or empty segment rejected: '{rel}'."
            ));
        }
    }
    Ok(())
}

fn finalize_depot_entry(
    packages: &mut BTreeMap<String, DepotPkgEntry>,
    seen_dir_names: &mut BTreeSet<String>,
    entry: DepotPkgEntry,
) -> Result<(), String> {
    if entry.name.trim().is_empty()
        || entry.version.trim().is_empty()
        || entry.name != entry.name.trim()
        || entry.version != entry.version.trim()
        || entry.dir_name != entry.dir_name.trim()
        || entry.name.starts_with('-')
        || entry.version.starts_with('-')
    {
        return Err("sn.depot.yaml package entry missing name or version.".to_owned());
    }
    if has_control_or_invisible(&entry.name) || has_control_or_invisible(&entry.version) {
        return Err(
            "sn.depot.yaml package name or version contains control/invisible chars.".to_owned(),
        );
    }
    if packages.len() >= MAX_DEPOT_PACKAGES {
        return Err(format!(
            "sn.depot.yaml exceeds maximum package count ({MAX_DEPOT_PACKAGES})."
        ));
    }
    validate_safe_rel_path(&entry.dir_name)?;
    if entry.dir_name.contains('/') {
        return Err(format!(
            "Depot dir_name must be single segment: '{}'.",
            entry.dir_name
        ));
    }
    if entry.dir_name.eq_ignore_ascii_case(DEPOT_INDEX_FILE) {
        return Err(format!(
            "Depot dir_name collides with {DEPOT_INDEX_FILE}: '{}'.",
            entry.dir_name
        ));
    }
    if entry.dir_name.starts_with('-')
        || entry.dir_name.starts_with('.')
        || entry.dir_name.ends_with('.')
        || is_windows_reserved_stem(&entry.dir_name)
    {
        return Err(format!(
            "Unsafe depot dir_name rejected: '{}'.",
            entry.dir_name
        ));
    }
    if !seen_dir_names.insert(entry.dir_name.to_ascii_lowercase()) {
        return Err(format!(
            "Duplicate or case-colliding depot dir_name '{}' in sn.depot.yaml.",
            entry.dir_name
        ));
    }
    if !is_valid_pinned_sha256(&entry.sha256) {
        return Err(format!(
            "Invalid or unpinned sha256 for '{}@{}': '{}'.",
            entry.name, entry.version, entry.sha256
        ));
    }
    if packages.contains_key(&entry.name) {
        return Err(format!(
            "Duplicate package '{}' in sn.depot.yaml.",
            entry.name
        ));
    }
    packages.insert(entry.name.clone(), entry);
    Ok(())
}

/// Parses an air-gapped `sn.depot.yaml` index rendered by `sn-reg resolve`.
pub fn parse_depot_index(yaml: &str) -> Result<DepotIndex, String> {
    if yaml
        .chars()
        .any(|c| !matches!(c, '\n' | '\r' | '\t') && (c.is_control() || is_bidi_or_invisible(c)))
    {
        return Err(
            "sn.depot.yaml contains disallowed control or invisible characters.".to_owned(),
        );
    }
    let mut schema_version = 0u32;
    let mut seen_schema = false;
    let mut root_name = String::new();
    let mut seen_root_name = false;
    let mut root_version = String::new();
    let mut seen_root_version = false;
    let mut seen_packages = false;
    let mut packages = BTreeMap::new();
    let mut seen_dir_names = BTreeSet::new();
    let mut cur: Option<DepotPkgEntry> = None;
    let mut seen_version = false;
    let mut seen_dir_name = false;
    let mut seen_sha256 = false;
    let mut seen_mcu_ready = false;

    for raw_line in yaml.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if trimmed == "packages:" {
            if seen_packages || cur.is_some() {
                return Err("Duplicate or misplaced packages: header in sn.depot.yaml.".to_owned());
            }
            seen_packages = true;
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("schema_version:")
            && cur.is_none()
        {
            if seen_schema {
                return Err("Duplicate schema_version in sn.depot.yaml.".to_owned());
            }
            seen_schema = true;
            schema_version = parse_strict_u32(rest)
                .ok_or_else(|| format!("Invalid schema_version '{rest}'."))?;
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("root_name:")
            && cur.is_none()
        {
            if seen_root_name {
                return Err("Duplicate root_name in sn.depot.yaml.".to_owned());
            }
            seen_root_name = true;
            root_name = parse_depot_yaml_str(rest)?;
            if has_control_or_invisible(&root_name) {
                return Err("sn.depot.yaml root_name contains control/invisible chars.".to_owned());
            }
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("root_version:")
            && cur.is_none()
        {
            if seen_root_version {
                return Err("Duplicate root_version in sn.depot.yaml.".to_owned());
            }
            seen_root_version = true;
            root_version = parse_depot_yaml_str(rest)?;
            if has_control_or_invisible(&root_version) {
                return Err(
                    "sn.depot.yaml root_version contains control/invisible chars.".to_owned(),
                );
            }
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("- name:") {
            if !seen_packages {
                return Err("Package entry before packages: header in sn.depot.yaml.".to_owned());
            }
            if let Some(prev) = cur.take() {
                if !seen_mcu_ready {
                    return Err(format!(
                        "sn.depot.yaml package '{}' missing mcu_ready field.",
                        prev.name
                    ));
                }
                finalize_depot_entry(&mut packages, &mut seen_dir_names, prev)?;
            }
            seen_version = false;
            seen_dir_name = false;
            seen_sha256 = false;
            seen_mcu_ready = false;
            cur = Some(DepotPkgEntry {
                name: parse_depot_yaml_str(rest)?,
                version: String::new(),
                dir_name: String::new(),
                sha256: String::new(),
                mcu_ready: false,
            });
            continue;
        }
        if let Some(entry) = cur.as_mut() {
            if let Some(rest) = trimmed.strip_prefix("version:") {
                if seen_version {
                    return Err(format!(
                        "Duplicate version field for package '{}'.",
                        entry.name
                    ));
                }
                seen_version = true;
                entry.version = parse_depot_yaml_str(rest)?;
            } else if let Some(rest) = trimmed.strip_prefix("dir_name:") {
                if seen_dir_name {
                    return Err(format!(
                        "Duplicate dir_name field for package '{}'.",
                        entry.name
                    ));
                }
                seen_dir_name = true;
                entry.dir_name = parse_depot_yaml_str(rest)?;
            } else if let Some(rest) = trimmed.strip_prefix("sha256:") {
                if seen_sha256 {
                    return Err(format!(
                        "Duplicate sha256 field for package '{}'.",
                        entry.name
                    ));
                }
                seen_sha256 = true;
                entry.sha256 = parse_depot_yaml_str(rest)?;
            } else if let Some(rest) = trimmed.strip_prefix("mcu_ready:") {
                if seen_mcu_ready {
                    return Err(format!(
                        "Duplicate mcu_ready field for package '{}'.",
                        entry.name
                    ));
                }
                seen_mcu_ready = true;
                entry.mcu_ready = match rest.trim() {
                    "true" => true,
                    "false" => false,
                    other => {
                        return Err(format!("Invalid mcu_ready boolean '{other}'."));
                    }
                };
            } else {
                return Err(format!("Unexpected sn.depot.yaml line: '{trimmed}'."));
            }
        } else {
            return Err(format!("Unexpected sn.depot.yaml line: '{trimmed}'."));
        }
    }
    if let Some(prev) = cur.take() {
        if !seen_mcu_ready {
            return Err(format!(
                "sn.depot.yaml package '{}' missing mcu_ready field.",
                prev.name
            ));
        }
        finalize_depot_entry(&mut packages, &mut seen_dir_names, prev)?;
    }
    if schema_version != 1 {
        return Err(format!(
            "Unsupported sn.depot.yaml schema_version {schema_version}."
        ));
    }
    if !seen_root_name
        || root_name.trim().is_empty()
        || root_name != root_name.trim()
        || root_name.starts_with('-')
    {
        return Err("sn.depot.yaml missing root_name.".to_owned());
    }
    if !seen_root_version
        || root_version.trim().is_empty()
        || root_version != root_version.trim()
        || root_version.starts_with('-')
    {
        return Err("sn.depot.yaml missing root_version.".to_owned());
    }
    if packages.is_empty() {
        return Err("sn.depot.yaml contains zero packages.".to_owned());
    }
    Ok(DepotIndex {
        schema_version,
        root_name,
        root_version,
        packages,
    })
}

/// Loads and validates `<depot_dir>/sn.depot.yaml`.
pub fn load_depot_index(depot_dir: &Path) -> Result<DepotIndex, String> {
    check_safe_dir_nofollow(depot_dir)?;
    let depot_path = depot_dir.join(DEPOT_INDEX_FILE);
    let raw_bytes = read_regular_file_capped(&depot_path, MAX_DEPOT_FILE_BYTES)?;
    let raw = String::from_utf8(raw_bytes)
        .map_err(|e| format!("Invalid UTF-8 in '{}': {e}", depot_path.display()))?;
    parse_depot_index(&raw)
}

const MAX_LOCK_MODULES: usize = 4_096;

fn finalize_lock_module(
    records: &mut Vec<(String, String)>,
    path: Option<String>,
    sha: Option<String>,
) -> Result<(), String> {
    if records.len() >= MAX_LOCK_MODULES {
        return Err(format!(
            "sn.lock exceeds maximum module count ({MAX_LOCK_MODULES})."
        ));
    }
    let rel_path = path
        .filter(|p| !p.trim().is_empty())
        .ok_or_else(|| "sn.lock [[module]] block missing path field.".to_owned())?;
    validate_manifest_dep_path_syntax(&rel_path)?;
    if records.iter().any(|(existing, _)| existing == &rel_path) {
        return Err(format!("Duplicate module path '{rel_path}' in sn.lock."));
    }
    let expected_sha = sha.ok_or_else(|| {
        format!("sn.lock [[module]] block for '{rel_path}' missing sha256 field.")
    })?;
    if !is_valid_pinned_sha256(&expected_sha) {
        return Err(format!(
            "Invalid or unpinned sha256 in sn.lock for '{rel_path}': '{expected_sha}'."
        ));
    }
    records.push((rel_path, expected_sha));
    Ok(())
}

/// Computes the canonical `SN-BUNDLE-V1` `SHA-256` digest of a materialized depot package.
pub fn compute_materialized_bundle_sha256(
    pkg_dir: &Path,
    name: &str,
    version: &str,
    entry_rel: &str,
    mcu_ready: bool,
) -> Result<String, String> {
    if name.trim().is_empty()
        || version.trim().is_empty()
        || name != name.trim()
        || version != version.trim()
        || name.starts_with('-')
        || version.starts_with('-')
        || has_control_or_invisible(name)
        || has_control_or_invisible(version)
    {
        return Err("Invalid package name or version for bundle digest.".to_owned());
    }
    check_safe_dir_nofollow(pkg_dir)?;
    validate_safe_rel_path(entry_rel)?;
    let manifest_path = pkg_dir.join("sn.toml");
    let manifest_bytes = read_regular_file_capped(&manifest_path, MAX_DEPOT_FILE_BYTES)?;
    let manifest_sha256 = crate::sha256::sha256_hex(&manifest_bytes);

    let lock_path = pkg_dir.join("sn.lock");
    let lock_bytes = read_regular_file_capped(&lock_path, MAX_DEPOT_FILE_BYTES)?;
    let lock_sha256 = crate::sha256::sha256_hex(&lock_bytes);
    let lock_text =
        std::str::from_utf8(&lock_bytes).map_err(|e| format!("sn.lock is not valid UTF-8: {e}"))?;
    if lock_text
        .chars()
        .any(|c| !matches!(c, '\n' | '\r' | '\t') && (c.is_control() || is_bidi_or_invisible(c)))
    {
        return Err("sn.lock contains disallowed control or invisible characters.".to_owned());
    }

    let mut lock_schema = 0u32;
    let mut seen_schema = false;
    let mut lock_name = String::new();
    let mut seen_name = false;
    let mut lock_version = String::new();
    let mut seen_version = false;
    let mut lock_manifest_sha = String::new();
    let mut seen_manifest_sha = false;
    let mut mod_records: Vec<(String, String)> = Vec::new();
    let mut in_module = false;
    let mut cur_path: Option<String> = None;
    let mut cur_sha: Option<String> = None;
    let mut cur_name_seen = false;
    let mut cur_imports_seen = false;

    for raw_line in lock_text.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line == "[[module]]" {
            if in_module {
                finalize_lock_module(&mut mod_records, cur_path.take(), cur_sha.take())?;
            }
            in_module = true;
            cur_path = None;
            cur_sha = None;
            cur_name_seen = false;
            cur_imports_seen = false;
            continue;
        }
        if !in_module {
            if let Some(rest) = line.strip_prefix("schema_version =") {
                if seen_schema {
                    return Err("Duplicate schema_version in sn.lock.".to_owned());
                }
                seen_schema = true;
                lock_schema = parse_strict_u32(rest)
                    .ok_or_else(|| format!("Invalid sn.lock schema_version '{rest}'."))?;
            } else if let Some(rest) = line.strip_prefix("package_name =") {
                if seen_name {
                    return Err("Duplicate package_name in sn.lock.".to_owned());
                }
                seen_name = true;
                lock_name = parse_depot_yaml_str(rest)?;
            } else if let Some(rest) = line.strip_prefix("package_version =") {
                if seen_version {
                    return Err("Duplicate package_version in sn.lock.".to_owned());
                }
                seen_version = true;
                lock_version = parse_depot_yaml_str(rest)?;
            } else if let Some(rest) = line.strip_prefix("manifest_sha256 =") {
                if seen_manifest_sha {
                    return Err("Duplicate manifest_sha256 in sn.lock.".to_owned());
                }
                seen_manifest_sha = true;
                lock_manifest_sha = parse_depot_yaml_str(rest)?;
            } else {
                return Err(format!("Unexpected line in sn.lock header: '{line}'."));
            }
        } else if let Some(rest) = line.strip_prefix("path =") {
            if cur_path.is_some() {
                return Err("Duplicate path field in sn.lock [[module]] block.".to_owned());
            }
            cur_path = Some(parse_depot_yaml_str(rest)?);
        } else if let Some(rest) = line.strip_prefix("sha256 =") {
            if cur_sha.is_some() {
                return Err("Duplicate sha256 field in sn.lock [[module]] block.".to_owned());
            }
            cur_sha = Some(parse_depot_yaml_str(rest)?);
        } else if line.strip_prefix("name =").is_some() {
            if cur_name_seen {
                return Err("Duplicate name field in sn.lock [[module]] block.".to_owned());
            }
            cur_name_seen = true;
        } else if line.strip_prefix("imports =").is_some() {
            if cur_imports_seen {
                return Err("Duplicate imports field in sn.lock [[module]] block.".to_owned());
            }
            cur_imports_seen = true;
        } else {
            return Err(format!(
                "Unexpected line in sn.lock [[module]] block: '{line}'."
            ));
        }
    }
    if in_module {
        finalize_lock_module(&mut mod_records, cur_path.take(), cur_sha.take())?;
    }

    if lock_schema != 1 {
        return Err(format!("Unsupported sn.lock schema_version {lock_schema}."));
    }
    if lock_name != name || lock_version != version {
        return Err(format!(
            "sn.lock metadata mismatch: expected {name}@{version}, found {lock_name}@{lock_version}."
        ));
    }
    if !lock_manifest_sha.eq_ignore_ascii_case(&manifest_sha256) {
        return Err(format!(
            "sn.lock manifest_sha256 mismatch for {name}@{version}: expected {manifest_sha256}, lock has {lock_manifest_sha}."
        ));
    }

    let mut file_map: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    file_map.insert("sn.toml".to_owned(), manifest_bytes);
    file_map.insert("sn.lock".to_owned(), lock_bytes);

    let mut module_count = 0u32;
    for (rel_path, expected_sha) in mod_records {
        // External path dependency records live in their own depot package bundle.
        if rel_path != entry_rel && !rel_path.starts_with("src/") {
            continue;
        }
        validate_safe_rel_path(&rel_path)?;
        if file_map.contains_key(&rel_path) {
            return Err(format!("Duplicate module path '{rel_path}' in sn.lock."));
        }
        let mod_file = pkg_dir.join(&rel_path);
        let mod_bytes = read_regular_file_capped(&mod_file, MAX_DEPOT_FILE_BYTES)?;
        let actual_sha = crate::sha256::sha256_hex(&mod_bytes);
        if !actual_sha.eq_ignore_ascii_case(&expected_sha) {
            return Err(format!(
                "sn.lock module SHA-256 mismatch for '{rel_path}': expected {expected_sha}, got {actual_sha}."
            ));
        }
        file_map.insert(rel_path, mod_bytes);
        module_count = module_count.saturating_add(1);
    }
    if !file_map.contains_key(entry_rel) {
        return Err(format!(
            "sn.lock missing entry module '{entry_rel}' for {name}@{version}."
        ));
    }

    let mut header = String::new();
    let _ = writeln!(header, "{BUNDLE_MAGIC}");
    let _ = writeln!(header, "name={name}");
    let _ = writeln!(header, "version={version}");
    let _ = writeln!(header, "manifest_sha256={manifest_sha256}");
    let _ = writeln!(header, "lock_sha256={lock_sha256}");
    let _ = writeln!(header, "mcu_ready={mcu_ready}");
    let _ = writeln!(header, "module_count={module_count}");
    let _ = writeln!(header, "file_count={}", file_map.len());
    let _ = writeln!(header, "---");

    let mut out = header.into_bytes();
    for (rel_path, bytes) in file_map {
        let file_sha = crate::sha256::sha256_hex(&bytes);
        let mut rec = String::new();
        let _ = writeln!(rec, "path={rel_path}");
        let _ = writeln!(rec, "len={}", bytes.len());
        let _ = writeln!(rec, "sha256={file_sha}");
        out.extend_from_slice(rec.as_bytes());
        out.extend_from_slice(&bytes);
        out.push(b'\n');
    }
    Ok(crate::sha256::sha256_hex(&out))
}

/// Verifies a materialized depot package against its `sn.depot.yaml` entry and `sn.lock`.
pub fn verify_materialized_depot_package(
    depot_dir: &Path,
    entry: &DepotPkgEntry,
    entry_rel: &str,
) -> Result<(), String> {
    let actual = compute_materialized_bundle_sha256(
        &depot_dir.join(&entry.dir_name),
        &entry.name,
        &entry.version,
        entry_rel,
        entry.mcu_ready,
    )?;
    if !actual.eq_ignore_ascii_case(&entry.sha256) {
        return Err(format!(
            "SHA-256 mismatch for depot package '{}@{}': expected {}, got {actual}.",
            entry.name, entry.version, entry.sha256
        ));
    }
    Ok(())
}

/// Validates `RP2350` static SRAM budget for `X-Wing` (`ML-KEM-768` + `X25519`) vault slots.
pub fn validate_xwing_rp2350_vault_budget(
    mlkem_slots: usize,
    scratch_bytes: usize,
) -> Result<usize, DepotPolicyError> {
    if mlkem_slots == 0 {
        return Err(DepotPolicyError::InvalidGattContract(
            "mlkem_slots must be >= 1".to_owned(),
        ));
    }
    let per_slot = SN_MLKEM768_EK_BYTES + SN_MLKEM768_DK_BYTES + 64;
    let total = mlkem_slots
        .checked_mul(per_slot)
        .and_then(|v| v.checked_add(scratch_bytes))
        .unwrap_or(usize::MAX);
    if total > RP2350_MAX_PQC_SRAM_BYTES {
        return Err(DepotPolicyError::Rp2350BudgetExceeded {
            metric: "pqc_sram_xwing",
            actual: total,
            limit: RP2350_MAX_PQC_SRAM_BYTES,
        });
    }
    Ok(total)
}

const BASE45_ALPHABET: &[u8; 45] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ $%*+-./:";

fn base45_digit(byte: u8) -> Option<u32> {
    BASE45_ALPHABET
        .iter()
        .position(|&c| c == byte)
        .map(|i| i as u32)
}

/// Encodes `input` bytes into RFC 9285 Base45 uppercase alphanumeric text.
#[must_use]
pub fn encode_base45(input: &[u8]) -> String {
    let mut out = String::with_capacity(input.len().saturating_mul(3) / 2 + 2);
    let mut i = 0usize;
    while i + 2 <= input.len() {
        let mut val = (u32::from(input[i]) << 8) | u32::from(input[i + 1]);
        let c = val % 45;
        val /= 45;
        let d = val % 45;
        let e = val / 45;
        out.push(BASE45_ALPHABET[c as usize] as char);
        out.push(BASE45_ALPHABET[d as usize] as char);
        out.push(BASE45_ALPHABET[e as usize] as char);
        i += 2;
    }
    if i < input.len() {
        let val = u32::from(input[i]);
        let c = val % 45;
        let d = val / 45;
        out.push(BASE45_ALPHABET[c as usize] as char);
        out.push(BASE45_ALPHABET[d as usize] as char);
    }
    out
}

/// Decodes RFC 9285 Base45 text into binary bytes, rejecting non-canonical triplets or pairs.
pub fn decode_base45(input: &str) -> Result<Vec<u8>, DepotPolicyError> {
    let bytes = input.as_bytes();
    if bytes.is_empty() || bytes.len() % 3 == 1 {
        return Err(DepotPolicyError::InvalidGattContract(
            "invalid Base45 input length".to_owned(),
        ));
    }
    let mut out = Vec::with_capacity((bytes.len() / 3) * 2 + usize::from(bytes.len() % 3 == 2));
    let (chunks, rem) = bytes.as_chunks::<3>();
    for chunk in chunks {
        let c = base45_digit(chunk[0]).ok_or_else(|| {
            DepotPolicyError::InvalidGattContract("invalid Base45 character".to_owned())
        })?;
        let d = base45_digit(chunk[1]).ok_or_else(|| {
            DepotPolicyError::InvalidGattContract("invalid Base45 character".to_owned())
        })?;
        let e = base45_digit(chunk[2]).ok_or_else(|| {
            DepotPolicyError::InvalidGattContract("invalid Base45 character".to_owned())
        })?;
        let val = c + d * 45 + e * 2025;
        if val > 65_535 {
            return Err(DepotPolicyError::InvalidGattContract(
                "non-canonical Base45 triplet".to_owned(),
            ));
        }
        out.push((val >> 8) as u8);
        out.push((val & 0xFF) as u8);
    }
    if rem.len() == 2 {
        let c = base45_digit(rem[0]).ok_or_else(|| {
            DepotPolicyError::InvalidGattContract("invalid Base45 character".to_owned())
        })?;
        let d = base45_digit(rem[1]).ok_or_else(|| {
            DepotPolicyError::InvalidGattContract("invalid Base45 character".to_owned())
        })?;
        let val = c + d * 45;
        if val > 255 {
            return Err(DepotPolicyError::InvalidGattContract(
                "non-canonical Base45 pair".to_owned(),
            ));
        }
        out.push(val as u8);
    }
    Ok(out)
}

/// Validates one optical Base45 QR `SyncFrontier` frame (`SRX-FRONTIER-V1:<idx>/<total>:<base45>`).
///
/// Returns `(frame_index, frame_total, decoded_binary_len)`.
pub fn validate_optical_frontier_qr_frame(
    frame: &str,
) -> Result<(u8, u8, usize), DepotPolicyError> {
    if frame.len() > SN_FRONTIER_QR_MAX_FRAME_BYTES {
        return Err(DepotPolicyError::InvalidGattContract(
            "frontier QR frame exceeds maximum length".to_owned(),
        ));
    }
    let rest = frame.strip_prefix(SN_FRONTIER_QR_PREFIX).ok_or_else(|| {
        DepotPolicyError::InvalidGattContract("missing frontier QR prefix".to_owned())
    })?;
    let (header, b45) = rest.split_once(':').ok_or_else(|| {
        DepotPolicyError::InvalidGattContract("missing frontier QR payload separator".to_owned())
    })?;
    let (idx_s, total_s) = header.split_once('/').ok_or_else(|| {
        DepotPolicyError::InvalidGattContract("missing frontier QR frame fraction".to_owned())
    })?;
    if idx_s.len() != 1
        || total_s.len() != 1
        || !idx_s.as_bytes()[0].is_ascii_digit()
        || !total_s.as_bytes()[0].is_ascii_digit()
    {
        return Err(DepotPolicyError::InvalidGattContract(
            "invalid frontier QR frame header digits".to_owned(),
        ));
    }
    let idx = idx_s.as_bytes()[0] - b'0';
    let total = total_s.as_bytes()[0] - b'0';
    if idx == 0 || total == 0 || idx > total || total > SN_FRONTIER_QR_MAX_FRAMES {
        return Err(DepotPolicyError::InvalidGattContract(
            "frontier QR frame index/total out of range".to_owned(),
        ));
    }
    let bytes = b45.as_bytes();
    if bytes.is_empty()
        || bytes.len() > SN_FRONTIER_QR_MAX_PAYLOAD_BASE45_CHARS
        || bytes.len() % 3 == 1
    {
        return Err(DepotPolicyError::InvalidGattContract(
            "frontier QR Base45 payload length invalid".to_owned(),
        ));
    }
    let mut decoded_len = 0usize;
    let (chunks, rem) = bytes.as_chunks::<3>();
    for chunk in chunks {
        let c = base45_digit(chunk[0]).ok_or_else(|| {
            DepotPolicyError::InvalidGattContract("invalid Base45 character".to_owned())
        })?;
        let d = base45_digit(chunk[1]).ok_or_else(|| {
            DepotPolicyError::InvalidGattContract("invalid Base45 character".to_owned())
        })?;
        let e = base45_digit(chunk[2]).ok_or_else(|| {
            DepotPolicyError::InvalidGattContract("invalid Base45 character".to_owned())
        })?;
        let val = c + d * 45 + e * 45 * 45;
        if val > 65_535 {
            return Err(DepotPolicyError::InvalidGattContract(
                "non-canonical Base45 triplet".to_owned(),
            ));
        }
        decoded_len += 2;
    }
    if rem.len() == 2 {
        let c = base45_digit(rem[0]).ok_or_else(|| {
            DepotPolicyError::InvalidGattContract("invalid Base45 character".to_owned())
        })?;
        let d = base45_digit(rem[1]).ok_or_else(|| {
            DepotPolicyError::InvalidGattContract("invalid Base45 character".to_owned())
        })?;
        let val = c + d * 45;
        if val > 255 {
            return Err(DepotPolicyError::InvalidGattContract(
                "non-canonical Base45 pair".to_owned(),
            ));
        }
        decoded_len += 1;
    }
    if decoded_len == 0 || decoded_len > SN_FRONTIER_QR_MAX_BINARY_BYTES {
        return Err(DepotPolicyError::InvalidGattContract(
            "frontier QR decoded binary length out of bounds".to_owned(),
        ));
    }
    Ok((idx, total, decoded_len))
}

/// Splits `payload` into `1..=8` numbered RFC 9285 Base45 optical QR frames.
pub fn encode_optical_frontier_qr_frames(payload: &[u8]) -> Result<Vec<String>, DepotPolicyError> {
    let max_chunk = (SN_FRONTIER_QR_MAX_PAYLOAD_BASE45_CHARS / 3) * 2;
    let max_total = max_chunk * usize::from(SN_FRONTIER_QR_MAX_FRAMES);
    if payload.is_empty() || payload.len() > max_total {
        return Err(DepotPolicyError::InvalidPayloadSize(payload.len()));
    }
    let count = payload.len().div_ceil(max_chunk);
    let total = u8::try_from(count).map_err(|_| DepotPolicyError::InvalidPayloadSize(count))?;
    let mut frames = Vec::with_capacity(count);
    for (idx, chunk) in payload.chunks(max_chunk).enumerate() {
        let b45 = encode_base45(chunk);
        let frame = format!("{SN_FRONTIER_QR_PREFIX}{}/{total}:{b45}", idx + 1);
        if frame.len() > SN_FRONTIER_QR_MAX_BASE45_CHARS {
            return Err(DepotPolicyError::InvalidPayloadSize(frame.len()));
        }
        frames.push(frame);
    }
    Ok(frames)
}

/// Compact offline `SyncFrontier` waterline suitable for optical Base45 QR bootstrap (`ADR-0017`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SnSyncFrontierWaterline {
    pub version: u8,
    pub workspace_id: String,
    pub repo_head_oid_hex: String,
    pub crdt_frontier_blake3_hex: String,
    pub created_unix_secs: u64,
    pub signature_hex: Option<String>,
}

impl SnSyncFrontierWaterline {
    fn parse_quoted_toml_str(raw: &str) -> Result<&str, DepotPolicyError> {
        let inner = raw
            .strip_prefix('"')
            .and_then(|s| s.strip_suffix('"'))
            .ok_or_else(|| {
                DepotPolicyError::InvalidGattContract(
                    "expected double-quoted SyncFrontier TOML string".to_owned(),
                )
            })?;
        if inner.contains('"') || inner.contains('\\') {
            return Err(DepotPolicyError::InvalidGattContract(
                "escaped quotes or backslashes not permitted in SyncFrontier TOML".to_owned(),
            ));
        }
        Ok(inner)
    }

    /// Validates version, identifiers, timestamp, digest hex, and signature hex lengths.
    pub fn validate(&self) -> Result<(), DepotPolicyError> {
        if self.version != 1 {
            return Err(DepotPolicyError::InvalidGattContract(format!(
                "unsupported SyncFrontier version {}",
                self.version
            )));
        }
        if self.workspace_id.is_empty()
            || self.workspace_id.len() > 128
            || self.workspace_id == "."
            || self.workspace_id == ".."
            || self.workspace_id.starts_with('-')
            || self.workspace_id.starts_with('.')
            || self.workspace_id.ends_with('.')
            || self.workspace_id.contains("..")
            || is_windows_reserved_stem(&self.workspace_id)
            || !self
                .workspace_id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        {
            return Err(DepotPolicyError::InvalidGattContract(
                "invalid SyncFrontier workspace_id".to_owned(),
            ));
        }
        if (self.repo_head_oid_hex.len() != 40 && self.repo_head_oid_hex.len() != 64)
            || !self
                .repo_head_oid_hex
                .bytes()
                .all(|b| b.is_ascii_hexdigit())
            || !self.repo_head_oid_hex.bytes().any(|b| b != b'0')
        {
            return Err(DepotPolicyError::InvalidGattContract(
                "invalid SyncFrontier repo_head_oid_hex".to_owned(),
            ));
        }
        if self.crdt_frontier_blake3_hex.len() != 64
            || !self
                .crdt_frontier_blake3_hex
                .bytes()
                .all(|b| b.is_ascii_hexdigit())
            || !self.crdt_frontier_blake3_hex.bytes().any(|b| b != b'0')
        {
            return Err(DepotPolicyError::InvalidGattContract(
                "invalid SyncFrontier crdt_frontier_blake3_hex".to_owned(),
            ));
        }
        if self.created_unix_secs == 0 {
            return Err(DepotPolicyError::InvalidGattContract(
                "SyncFrontier created_unix_secs must be positive".to_owned(),
            ));
        }
        if let Some(ref sig_hex) = self.signature_hex
            && ((sig_hex.len() != 128 && sig_hex.len() != SN_DEPOT_COMPSIG_BYTES * 2)
                || !sig_hex.bytes().all(|b| b.is_ascii_hexdigit())
                || !sig_hex.bytes().any(|b| b != b'0'))
        {
            return Err(DepotPolicyError::InvalidGattContract(
                "invalid SyncFrontier signature_hex length or encoding".to_owned(),
            ));
        }
        Ok(())
    }

    /// Returns canonical unsigned bytes used for detached `G17.5` signing and verification.
    pub fn canonical_unsigned_bytes(&self) -> Result<Vec<u8>, DepotPolicyError> {
        self.validate()?;
        Ok(format!(
            "v={}\nws={}\nhead={}\ncrdt={}\nts={}\n",
            self.version,
            self.workspace_id,
            self.repo_head_oid_hex.to_ascii_lowercase(),
            self.crdt_frontier_blake3_hex.to_ascii_lowercase(),
            self.created_unix_secs
        )
        .into_bytes())
    }

    /// Serializes this validated waterline into canonical TOML matching `srx-sys`.
    pub fn to_waterline_toml(&self) -> Result<String, DepotPolicyError> {
        self.validate()?;
        let mut out = format!(
            "version = {}\nworkspace_id = \"{}\"\nrepo_head_oid_hex = \"{}\"\ncrdt_frontier_blake3_hex = \"{}\"\ncreated_unix_secs = {}\n",
            self.version,
            self.workspace_id,
            self.repo_head_oid_hex,
            self.crdt_frontier_blake3_hex,
            self.created_unix_secs
        );
        if let Some(ref sig_hex) = self.signature_hex {
            out.push_str("signature_hex = \"");
            out.push_str(sig_hex);
            out.push_str("\"\n");
        }
        Ok(out)
    }

    /// Parses and validates a bounded `SyncFrontierWaterline` TOML document fail-closed.
    pub fn from_waterline_toml(text: &str) -> Result<Self, DepotPolicyError> {
        if text.is_empty() || text.len() > SN_FRONTIER_WATERLINE_MAX_TOML_BYTES {
            return Err(DepotPolicyError::InvalidPayloadSize(text.len()));
        }
        if text.chars().any(|ch| {
            (ch.is_control() && !matches!(ch, '\n' | '\r' | '\t'))
                || crate::backend_common::is_bidi_or_invisible(ch)
        }) {
            return Err(DepotPolicyError::InvalidGattContract(
                "SyncFrontier waterline TOML contains forbidden control or invisible characters"
                    .to_owned(),
            ));
        }
        let mut version: Option<u8> = None;
        let mut workspace_id: Option<String> = None;
        let mut repo_head_oid_hex: Option<String> = None;
        let mut crdt_frontier_blake3_hex: Option<String> = None;
        let mut created_unix_secs: Option<u64> = None;
        let mut signature_hex: Option<String> = None;

        for line in text.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            let (key_raw, val_raw) = trimmed.split_once('=').ok_or_else(|| {
                DepotPolicyError::InvalidGattContract(
                    "malformed SyncFrontier waterline TOML line".to_owned(),
                )
            })?;
            let key = key_raw.trim();
            let val = val_raw.trim();
            match key {
                "version" => {
                    if version.is_some() {
                        return Err(DepotPolicyError::InvalidGattContract(
                            "duplicate version field".to_owned(),
                        ));
                    }
                    if val.is_empty()
                        || (val.len() > 1 && val.starts_with('0'))
                        || !val.bytes().all(|b| b.is_ascii_digit())
                    {
                        return Err(DepotPolicyError::InvalidGattContract(
                            "invalid SyncFrontier version".to_owned(),
                        ));
                    }
                    let v: u8 = val.parse().map_err(|_| {
                        DepotPolicyError::InvalidGattContract(
                            "invalid SyncFrontier version".to_owned(),
                        )
                    })?;
                    version = Some(v);
                }
                "workspace_id" => {
                    if workspace_id.is_some() {
                        return Err(DepotPolicyError::InvalidGattContract(
                            "duplicate workspace_id field".to_owned(),
                        ));
                    }
                    workspace_id = Some(Self::parse_quoted_toml_str(val)?.to_owned());
                }
                "repo_head_oid_hex" => {
                    if repo_head_oid_hex.is_some() {
                        return Err(DepotPolicyError::InvalidGattContract(
                            "duplicate repo_head_oid_hex field".to_owned(),
                        ));
                    }
                    repo_head_oid_hex = Some(Self::parse_quoted_toml_str(val)?.to_owned());
                }
                "crdt_frontier_blake3_hex" => {
                    if crdt_frontier_blake3_hex.is_some() {
                        return Err(DepotPolicyError::InvalidGattContract(
                            "duplicate crdt_frontier_blake3_hex field".to_owned(),
                        ));
                    }
                    crdt_frontier_blake3_hex = Some(Self::parse_quoted_toml_str(val)?.to_owned());
                }
                "created_unix_secs" => {
                    if created_unix_secs.is_some() {
                        return Err(DepotPolicyError::InvalidGattContract(
                            "duplicate created_unix_secs field".to_owned(),
                        ));
                    }
                    if val.is_empty()
                        || (val.len() > 1 && val.starts_with('0'))
                        || !val.bytes().all(|b| b.is_ascii_digit())
                    {
                        return Err(DepotPolicyError::InvalidGattContract(
                            "invalid SyncFrontier created_unix_secs".to_owned(),
                        ));
                    }
                    let ts: u64 = val.parse().map_err(|_| {
                        DepotPolicyError::InvalidGattContract(
                            "invalid SyncFrontier created_unix_secs".to_owned(),
                        )
                    })?;
                    created_unix_secs = Some(ts);
                }
                "signature_hex" => {
                    if signature_hex.is_some() {
                        return Err(DepotPolicyError::InvalidGattContract(
                            "duplicate signature_hex field".to_owned(),
                        ));
                    }
                    signature_hex = Some(Self::parse_quoted_toml_str(val)?.to_owned());
                }
                _ => {
                    return Err(DepotPolicyError::InvalidGattContract(
                        "unknown SyncFrontier waterline field".to_owned(),
                    ));
                }
            }
        }

        let waterline = Self {
            version: version.ok_or_else(|| {
                DepotPolicyError::InvalidGattContract(
                    "missing SyncFrontier version field".to_owned(),
                )
            })?,
            workspace_id: workspace_id.ok_or_else(|| {
                DepotPolicyError::InvalidGattContract(
                    "missing SyncFrontier workspace_id field".to_owned(),
                )
            })?,
            repo_head_oid_hex: repo_head_oid_hex.ok_or_else(|| {
                DepotPolicyError::InvalidGattContract(
                    "missing SyncFrontier repo_head_oid_hex field".to_owned(),
                )
            })?,
            crdt_frontier_blake3_hex: crdt_frontier_blake3_hex.ok_or_else(|| {
                DepotPolicyError::InvalidGattContract(
                    "missing SyncFrontier crdt_frontier_blake3_hex field".to_owned(),
                )
            })?,
            created_unix_secs: created_unix_secs.ok_or_else(|| {
                DepotPolicyError::InvalidGattContract(
                    "missing SyncFrontier created_unix_secs field".to_owned(),
                )
            })?,
            signature_hex,
        };
        waterline.validate()?;
        Ok(waterline)
    }

    /// Encodes this validated waterline into `1..=8` numbered RFC 9285 Base45 optical QR frames.
    pub fn encode_qr_frames(&self) -> Result<Vec<String>, DepotPolicyError> {
        let toml = self.to_waterline_toml()?;
        encode_optical_frontier_qr_frames(toml.as_bytes())
    }

    /// Decodes `1..=8` numbered optical QR frames (in any order) into a validated waterline.
    pub fn decode_qr_frames(frames: &[String]) -> Result<Self, DepotPolicyError> {
        let bytes = decode_optical_frontier_qr_frames(frames)?;
        let text = core::str::from_utf8(&bytes).map_err(|_| {
            DepotPolicyError::InvalidGattContract(
                "SyncFrontier QR payload is not valid UTF-8".to_owned(),
            )
        })?;
        Self::from_waterline_toml(text)
    }

    /// Formats a sanitized optical `SyncFrontier` summary line matching `srx-kit` and `pn-shell`.
    pub fn summary_line(
        &self,
        frame_count: u8,
        signature_verified: bool,
        airgap_enforced: bool,
    ) -> Result<String, DepotPolicyError> {
        self.validate()?;
        if frame_count == 0 || frame_count > SN_FRONTIER_QR_MAX_FRAMES {
            return Err(DepotPolicyError::InvalidGattContract(
                "optical QR frame_count must be within 1..=8".to_owned(),
            ));
        }
        if signature_verified && self.signature_hex.is_none() {
            return Err(DepotPolicyError::InvalidGattContract(
                "unsigned SyncFrontier waterline cannot be marked SIG:VERIFIED".to_owned(),
            ));
        }
        let head_short = &self.repo_head_oid_hex[..self.repo_head_oid_hex.len().min(12)];
        let sig = if signature_verified {
            "SIG:VERIFIED"
        } else {
            "SIG:UNVERIFIED"
        };
        let airgap = if airgap_enforced { " AIRGAP" } else { "" };
        Ok(format!(
            "[QR:{frame_count}/{frame_count} {sig}{airgap}] {} @ {head_short}",
            self.workspace_id
        ))
    }
}

/// Decodes `1..=8` numbered optical QR frames (in any order) into binary bytes fail-closed.
pub fn decode_optical_frontier_qr_frames(frames: &[String]) -> Result<Vec<u8>, DepotPolicyError> {
    if frames.is_empty() || frames.len() > usize::from(SN_FRONTIER_QR_MAX_FRAMES) {
        return Err(DepotPolicyError::InvalidPayloadSize(frames.len()));
    }
    let mut expected_total: Option<u8> = None;
    let mut slots: [Option<Vec<u8>>; SN_FRONTIER_QR_MAX_FRAMES as usize] = [const { None }; 8];
    for frame in frames {
        let (idx, total, _) = validate_optical_frontier_qr_frame(frame)?;
        match expected_total {
            None => expected_total = Some(total),
            Some(prev) if prev != total => {
                return Err(DepotPolicyError::InvalidGattContract(
                    "inconsistent optical QR frame total".to_owned(),
                ));
            }
            Some(_) => {}
        }
        let slot = usize::from(idx - 1);
        if slots[slot].is_some() {
            return Err(DepotPolicyError::InvalidGattContract(
                "duplicate optical QR frame index".to_owned(),
            ));
        }
        let rest = frame.strip_prefix(SN_FRONTIER_QR_PREFIX).ok_or_else(|| {
            DepotPolicyError::InvalidGattContract("missing frontier QR prefix".to_owned())
        })?;
        let (_, b45) = rest.split_once(':').ok_or_else(|| {
            DepotPolicyError::InvalidGattContract(
                "missing frontier QR payload separator".to_owned(),
            )
        })?;
        slots[slot] = Some(decode_base45(b45)?);
    }
    let total = usize::from(expected_total.ok_or_else(|| {
        DepotPolicyError::InvalidGattContract("missing optical QR frame total".to_owned())
    })?);
    let mut out = Vec::new();
    for slot in &slots[..total] {
        let chunk = slot.as_ref().ok_or_else(|| {
            DepotPolicyError::InvalidGattContract("missing optical QR frame".to_owned())
        })?;
        out.extend_from_slice(chunk);
    }
    Ok(out)
}

/// Classifies a DTN payload length into the `Control` (`<= 4 KiB`) or `Bulk` pool.
pub fn classify_dtn_priority_pool(
    payload_len: usize,
) -> Result<SnDtnPriorityPool, DepotPolicyError> {
    let max_payload = SN_PROXIMITY_HARD_BYTES - SN_PROXIMITY_LEN_PREFIX_BYTES;
    if payload_len == 0 || payload_len > max_payload {
        return Err(DepotPolicyError::InvalidPayloadSize(payload_len));
    }
    if payload_len <= SN_DTN_CONTROL_MAX_BYTES {
        Ok(SnDtnPriorityPool::Control)
    } else {
        Ok(SnDtnPriorityPool::Bulk)
    }
}

/// Validates a one-time signed DTN delivery tombstone contract (`ADR-0018`).
pub fn validate_delivery_tombstone_contract(
    contract: &SnDeliveryTombstoneContract,
) -> Result<(), DepotPolicyError> {
    if contract.bundle_id == [0u8; 32] {
        return Err(DepotPolicyError::InvalidGattContract(
            "tombstone bundle_id must be non-zero".to_owned(),
        ));
    }
    if contract.tombstone_vk == [0u8; 32] {
        return Err(DepotPolicyError::InvalidGattContract(
            "tombstone_vk must be non-zero".to_owned(),
        ));
    }
    if contract.tombstone_sig_len != 64 {
        return Err(DepotPolicyError::InvalidGattContract(
            "tombstone signature length must be 64 bytes".to_owned(),
        ));
    }
    if contract.k_disc_epoch == 0 {
        return Err(DepotPolicyError::InvalidGattContract(
            "k_disc_epoch must be >= 1".to_owned(),
        ));
    }
    Ok(())
}

pub(crate) fn is_windows_reserved_stem(id: &str) -> bool {
    let stem = id.split('.').next().unwrap_or(id).trim_end_matches(' ');
    let lower = stem.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "con"
            | "conin$"
            | "conout$"
            | "prn"
            | "aux"
            | "nul"
            | "com0"
            | "com1"
            | "com2"
            | "com3"
            | "com4"
            | "com5"
            | "com6"
            | "com7"
            | "com8"
            | "com9"
            | "lpt0"
            | "lpt1"
            | "lpt2"
            | "lpt3"
            | "lpt4"
            | "lpt5"
            | "lpt6"
            | "lpt7"
            | "lpt8"
            | "lpt9"
    )
}

/// Validates an offline change bundle identifier against option injection and path traversal.
pub fn validate_change_bundle_id(change_id: &str) -> Result<(), DepotPolicyError> {
    if change_id.is_empty() || change_id.len() > SN_CHANGE_BUNDLE_ID_MAX_LEN {
        return Err(DepotPolicyError::InvalidGattContract(format!(
            "change_id length must be within 1..={SN_CHANGE_BUNDLE_ID_MAX_LEN}"
        )));
    }
    if change_id.starts_with('-')
        || change_id == "."
        || change_id.starts_with('.')
        || change_id.ends_with('.')
    {
        return Err(DepotPolicyError::InvalidGattContract(
            "change_id must not start with '-' or start/end with '.'".to_owned(),
        ));
    }
    if change_id.contains("..") {
        return Err(DepotPolicyError::InvalidGattContract(
            "change_id must not contain '..'".to_owned(),
        ));
    }
    if is_windows_reserved_stem(change_id) {
        return Err(DepotPolicyError::InvalidGattContract(
            "change_id must not be a reserved device name".to_owned(),
        ));
    }
    if !change_id
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    {
        return Err(DepotPolicyError::InvalidGattContract(
            "change_id contains invalid ASCII characters".to_owned(),
        ));
    }
    Ok(())
}

/// Fixed binary wire length for DTN spool telemetry matching `sn-sys`, `pn-seam`, and `srx-collab`.
pub const SN_DTN_TELEMETRY_WIRE_BYTES: usize = 17;
/// Binary wire version for DTN `HaveSummary` anti-entropy frames.
pub const SN_DTN_HAVE_WIRE_VERSION: u8 = 1;
/// Binary wire header length for DTN `HaveSummary` (`version: u8` + `count: u16` LE).
pub const SN_DTN_HAVE_HEADER_BYTES: usize = 3;
/// Truncated bundle ID prefix width carried in DTN `HaveSummary` frames.
pub const SN_DTN_HAVE_PREFIX_BYTES: usize = 8;
/// Maximum prefixes permitted in one zero-dep [`SnDtnHaveSummaryWire`] frame.
pub const SN_DTN_HAVE_MAX_PREFIXES: usize = 256;

/// Canonical transport mode byte for 17-byte DTN telemetry wire frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SnDtnTransportMode {
    Disabled = 0,
    Gatt = 1,
    L2capCoc = 2,
}

impl SnDtnTransportMode {
    /// Encodes this transport mode into its canonical wire byte (`0..=2`).
    #[must_use]
    pub const fn to_wire_byte(self) -> u8 {
        self as u8
    }

    /// Parses a binary wire byte into [`SnDtnTransportMode`].
    #[must_use]
    pub const fn from_wire_byte(byte: u8) -> Option<Self> {
        match byte {
            0 => Some(Self::Disabled),
            1 => Some(Self::Gatt),
            2 => Some(Self::L2capCoc),
            _ => None,
        }
    }
}

/// Zero-dependency 17-byte LE DTN spool telemetry wire frame matching `sn-sys`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SnDtnTelemetryWire {
    pub transport: SnDtnTransportMode,
    pub queued_bundles: u32,
    pub control_bundles: u32,
    pub bulk_bundles: u32,
    pub tombstones: u32,
}

impl SnDtnTelemetryWire {
    /// Returns a zeroed disabled telemetry frame.
    #[must_use]
    pub const fn disabled() -> Self {
        Self {
            transport: SnDtnTransportMode::Disabled,
            queued_bundles: 0,
            control_bundles: 0,
            bulk_bundles: 0,
            tombstones: 0,
        }
    }

    fn validate(&self) -> Result<(), DepotPolicyError> {
        if self.transport == SnDtnTransportMode::Disabled {
            if (self.queued_bundles | self.control_bundles | self.bulk_bundles | self.tombstones)
                != 0
            {
                return Err(DepotPolicyError::InvalidGattContract(
                    "disabled DTN telemetry must have zero counters".to_owned(),
                ));
            }
            return Ok(());
        }
        let sum = self
            .control_bundles
            .checked_add(self.bulk_bundles)
            .ok_or_else(|| {
                DepotPolicyError::InvalidGattContract("DTN telemetry counter overflow".to_owned())
            })?;
        if self.queued_bundles < sum {
            return Err(DepotPolicyError::InvalidGattContract(
                "queued_bundles must be >= control + bulk".to_owned(),
            ));
        }
        Ok(())
    }

    /// Encodes a validated telemetry snapshot into 17 little-endian bytes.
    pub fn encode_wire(&self) -> Result<[u8; SN_DTN_TELEMETRY_WIRE_BYTES], DepotPolicyError> {
        self.validate()?;
        let mut out = [0u8; SN_DTN_TELEMETRY_WIRE_BYTES];
        out[0] = self.transport.to_wire_byte();
        out[1..5].copy_from_slice(&self.queued_bundles.to_le_bytes());
        out[5..9].copy_from_slice(&self.control_bundles.to_le_bytes());
        out[9..13].copy_from_slice(&self.bulk_bundles.to_le_bytes());
        out[13..17].copy_from_slice(&self.tombstones.to_le_bytes());
        Ok(out)
    }

    /// Decodes and validates a 17-byte little-endian telemetry snapshot.
    pub fn decode_wire(raw: &[u8]) -> Result<Self, DepotPolicyError> {
        if raw.len() != SN_DTN_TELEMETRY_WIRE_BYTES {
            return Err(DepotPolicyError::InvalidPayloadSize(raw.len()));
        }
        let transport = SnDtnTransportMode::from_wire_byte(raw[0]).ok_or_else(|| {
            DepotPolicyError::InvalidGattContract("unknown DTN transport wire byte".to_owned())
        })?;
        let val = Self {
            transport,
            queued_bundles: u32::from_le_bytes([raw[1], raw[2], raw[3], raw[4]]),
            control_bundles: u32::from_le_bytes([raw[5], raw[6], raw[7], raw[8]]),
            bulk_bundles: u32::from_le_bytes([raw[9], raw[10], raw[11], raw[12]]),
            tombstones: u32::from_le_bytes([raw[13], raw[14], raw[15], raw[16]]),
        };
        val.validate()?;
        Ok(val)
    }

    /// Formats a fail-closed cross-Trinity DTN HUD summary badge matching `srx-kit`, `pn-shell`, and `pn-web`.
    #[must_use]
    pub fn summary_badge(&self) -> Option<String> {
        if self.validate().is_err() {
            return None;
        }
        let label = match self.transport {
            SnDtnTransportMode::Disabled => return None,
            SnDtnTransportMode::Gatt => "BLE:GATT",
            SnDtnTransportMode::L2capCoc => "BLE:L2CAP",
        };
        Some(format!(
            "[{label}] q={} ctrl={} bulk={} tomb={}",
            self.queued_bundles, self.control_bundles, self.bulk_bundles, self.tombstones
        ))
    }
}

/// Zero-dependency binary wire codec for DTN `HaveSummary` anti-entropy frames (`v1`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SnDtnHaveSummaryWire {
    pub prefixes: Vec<[u8; SN_DTN_HAVE_PREFIX_BYTES]>,
}

impl SnDtnHaveSummaryWire {
    /// Encodes this summary as `version(1) || count(u16 LE) || prefixes`.
    pub fn encode_wire(&self) -> Result<Vec<u8>, DepotPolicyError> {
        if self.prefixes.len() > SN_DTN_HAVE_MAX_PREFIXES {
            return Err(DepotPolicyError::InvalidPayloadSize(self.prefixes.len()));
        }
        for (idx, p) in self.prefixes.iter().enumerate() {
            if self.prefixes[..idx].contains(p) {
                return Err(DepotPolicyError::InvalidGattContract(
                    "duplicate DTN HaveSummary prefix".to_owned(),
                ));
            }
        }
        let count_u16 = u16::try_from(self.prefixes.len())
            .map_err(|_| DepotPolicyError::InvalidPayloadSize(self.prefixes.len()))?;
        let mut out = Vec::with_capacity(
            SN_DTN_HAVE_HEADER_BYTES + self.prefixes.len() * SN_DTN_HAVE_PREFIX_BYTES,
        );
        out.push(SN_DTN_HAVE_WIRE_VERSION);
        out.extend_from_slice(&count_u16.to_le_bytes());
        for prefix in &self.prefixes {
            out.extend_from_slice(prefix);
        }
        Ok(out)
    }

    /// Decodes a `v1` `HaveSummary` frame, rejecting bad versions, counts, trailing bytes, or duplicates.
    pub fn decode_wire(raw: &[u8]) -> Result<Self, DepotPolicyError> {
        if raw.len() < SN_DTN_HAVE_HEADER_BYTES {
            return Err(DepotPolicyError::InvalidPayloadSize(raw.len()));
        }
        if raw[0] != SN_DTN_HAVE_WIRE_VERSION {
            return Err(DepotPolicyError::InvalidGattContract(
                "unsupported DTN HaveSummary wire version".to_owned(),
            ));
        }
        let count = usize::from(u16::from_le_bytes([raw[1], raw[2]]));
        if count > SN_DTN_HAVE_MAX_PREFIXES {
            return Err(DepotPolicyError::InvalidPayloadSize(count));
        }
        let expected_len = SN_DTN_HAVE_HEADER_BYTES + count * SN_DTN_HAVE_PREFIX_BYTES;
        if raw.len() != expected_len {
            return Err(DepotPolicyError::InvalidPayloadSize(raw.len()));
        }
        let mut prefixes = Vec::with_capacity(count);
        for idx in 0..count {
            let start = SN_DTN_HAVE_HEADER_BYTES + idx * SN_DTN_HAVE_PREFIX_BYTES;
            let mut prefix = [0u8; SN_DTN_HAVE_PREFIX_BYTES];
            prefix.copy_from_slice(&raw[start..start + SN_DTN_HAVE_PREFIX_BYTES]);
            if prefixes.contains(&prefix) {
                return Err(DepotPolicyError::InvalidGattContract(
                    "duplicate DTN HaveSummary prefix".to_owned(),
                ));
            }
            prefixes.push(prefix);
        }
        Ok(Self { prefixes })
    }
}

/// Binary wire version for rotating `K_disc` discovery beacon frames.
pub const SN_DTN_BEACON_WIRE_VERSION: u8 = 1;
/// Truncated HMAC tag width for rotating `K_disc` discovery beacons.
pub const SN_DTN_BEACON_TAG_BYTES: usize = 16;
/// Fixed wire size for [`SnDtnBeaconWire`] (`1 + 8 + 8 + 16 = 33` bytes).
pub const SN_DTN_BEACON_WIRE_BYTES: usize = 1 + 8 + 8 + SN_DTN_BEACON_TAG_BYTES;
/// Binary wire version for fixed-size signed delivery tombstones.
pub const SN_DTN_TOMBSTONE_WIRE_VERSION: u8 = 1;
/// Fixed wire size for [`SnDtnTombstoneWire`] (`1 + 32 + 8 + 32 + 64 = 137` bytes).
pub const SN_DTN_TOMBSTONE_WIRE_BYTES: usize = 1 + 32 + 8 + 32 + 64;

fn is_all_zero(bytes: &[u8]) -> bool {
    bytes.iter().fold(0u8, |acc, &b| acc | b) == 0
}

/// Zero-dependency 33-byte rotating `K_disc` beacon frame matching `sn-sys` and `srx-collab`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SnDtnBeaconWire {
    pub epoch: u64,
    pub time_slot: u64,
    pub tag: [u8; SN_DTN_BEACON_TAG_BYTES],
}

impl SnDtnBeaconWire {
    /// Encodes this beacon into 33 little-endian bytes (`version || epoch || slot || tag`).
    pub fn encode_wire(&self) -> Result<[u8; SN_DTN_BEACON_WIRE_BYTES], DepotPolicyError> {
        if self.epoch == 0 || is_all_zero(&self.tag) {
            return Err(DepotPolicyError::InvalidGattContract(
                "invalid DTN beacon fields".to_owned(),
            ));
        }
        let mut out = [0u8; SN_DTN_BEACON_WIRE_BYTES];
        out[0] = SN_DTN_BEACON_WIRE_VERSION;
        out[1..9].copy_from_slice(&self.epoch.to_le_bytes());
        out[9..17].copy_from_slice(&self.time_slot.to_le_bytes());
        out[17..33].copy_from_slice(&self.tag);
        Ok(out)
    }

    /// Decodes a 33-byte beacon frame, rejecting bad versions or zero epoch/tag fields.
    pub fn decode_wire(raw: &[u8]) -> Result<Self, DepotPolicyError> {
        if raw.len() != SN_DTN_BEACON_WIRE_BYTES {
            return Err(DepotPolicyError::InvalidPayloadSize(raw.len()));
        }
        if raw[0] != SN_DTN_BEACON_WIRE_VERSION {
            return Err(DepotPolicyError::InvalidGattContract(
                "unsupported DTN beacon wire version".to_owned(),
            ));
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
            return Err(DepotPolicyError::InvalidGattContract(
                "invalid DTN beacon fields in wire frame".to_owned(),
            ));
        }
        Ok(Self {
            epoch,
            time_slot,
            tag,
        })
    }
}

/// Zero-dependency 137-byte signed DTN delivery tombstone frame matching `sn-sys` and `srx-collab`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SnDtnTombstoneWire {
    pub bundle_id: [u8; 32],
    pub delivered_ns: i64,
    pub tombstone_vk: [u8; 32],
    pub signature: [u8; 64],
}

impl SnDtnTombstoneWire {
    fn validate(&self) -> Result<(), DepotPolicyError> {
        if is_all_zero(&self.bundle_id)
            || self.delivered_ns <= 0
            || is_all_zero(&self.tombstone_vk)
            || is_all_zero(&self.signature)
        {
            return Err(DepotPolicyError::InvalidGattContract(
                "invalid DTN tombstone fields".to_owned(),
            ));
        }
        Ok(())
    }

    /// Encodes this tombstone into 137 bytes (`version || bundle_id || delivered_ns || vk || sig`).
    pub fn encode_wire(&self) -> Result<[u8; SN_DTN_TOMBSTONE_WIRE_BYTES], DepotPolicyError> {
        self.validate()?;
        let mut out = [0u8; SN_DTN_TOMBSTONE_WIRE_BYTES];
        out[0] = SN_DTN_TOMBSTONE_WIRE_VERSION;
        out[1..33].copy_from_slice(&self.bundle_id);
        out[33..41].copy_from_slice(&self.delivered_ns.to_le_bytes());
        out[41..73].copy_from_slice(&self.tombstone_vk);
        out[73..137].copy_from_slice(&self.signature);
        Ok(out)
    }

    /// Decodes a 137-byte tombstone frame, rejecting bad versions or zero/invalid fields.
    pub fn decode_wire(raw: &[u8]) -> Result<Self, DepotPolicyError> {
        if raw.len() != SN_DTN_TOMBSTONE_WIRE_BYTES {
            return Err(DepotPolicyError::InvalidPayloadSize(raw.len()));
        }
        if raw[0] != SN_DTN_TOMBSTONE_WIRE_VERSION {
            return Err(DepotPolicyError::InvalidGattContract(
                "unsupported DTN tombstone wire version".to_owned(),
            ));
        }
        let mut bundle_id = [0u8; 32];
        bundle_id.copy_from_slice(&raw[1..33]);
        let delivered_ns = i64::from_le_bytes([
            raw[33], raw[34], raw[35], raw[36], raw[37], raw[38], raw[39], raw[40],
        ]);
        let mut tombstone_vk = [0u8; 32];
        tombstone_vk.copy_from_slice(&raw[41..73]);
        let mut signature = [0u8; 64];
        signature.copy_from_slice(&raw[73..137]);
        let val = Self {
            bundle_id,
            delivered_ns,
            tombstone_vk,
            signature,
        };
        val.validate()?;
        Ok(val)
    }
}

/// Current schema version for [`ProofCertificateV1`] (`RFC-H4`).
pub const PROOF_CERTIFICATE_SCHEMA_VER: u32 = 1;
/// Subdirectory inside `.srx-depot/` holding proof certificates (`RFC-H4`).
pub const PROOF_CERTIFICATES_DIR: &str = "proofs";
/// Maximum accepted byte size for one serialized `ProofCertificateV1` TOML file.
pub const MAX_PROOF_CERTIFICATE_BYTES: usize = 64 * 1024;
/// Mandatory `SN-ASSURE-01..06` assurance controls required on every certificate.
pub const SN_ASSURE_CONTROLS: &[&str; 6] = &[
    "SN-ASSURE-01",
    "SN-ASSURE-02",
    "SN-ASSURE-03",
    "SN-ASSURE-04",
    "SN-ASSURE-05",
    "SN-ASSURE-06",
];

const ALLOWED_PROOF_EFFECTS: &[&str; 8] = &[
    "Alloc", "BlockFfi", "Entropy", "Io", "PqcKem", "PqcSign", "Task", "Timer",
];
const MAX_PROOF_EFFECT_ENTRIES: usize = 64;

fn scrub_cert_err_token(raw: &str) -> String {
    const MAX_ERR_TOKEN_BYTES: usize = 64;
    let scrubbed = crate::inspect::scrub_and_strip_terminal_escapes(raw).replace(['\n', '\t'], " ");
    if scrubbed.len() <= MAX_ERR_TOKEN_BYTES {
        return scrubbed;
    }
    let mut end = MAX_ERR_TOKEN_BYTES;
    while !scrubbed.is_char_boundary(end) {
        end -= 1;
    }
    let mut out = scrubbed[..end].to_owned();
    out.push_str("...");
    out
}

fn is_nonzero_lower_hex_64(raw: &str) -> bool {
    raw.len() == 64
        && raw
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        && raw.bytes().any(|b| b != b'0')
}

fn has_bad_cert_text(raw: &str) -> bool {
    crate::graph::has_forbidden_invisible_or_bidi(raw)
        || raw.contains('\n')
        || raw.contains('\r')
        || raw.contains('"')
        || raw.contains('\\')
        || crate::inspect::scrub_secret_text(raw) != raw
}

/// Proof-carrying artifact certificate stored in `.srx-depot/proofs/<artifact_blake3>.toml`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProofCertificateV1 {
    pub schema_ver: u32,
    pub artifact_blake3_hex: String,
    pub graph_root_blake3_hex: String,
    pub check_tier0_passed: bool,
    pub effect_row: Vec<String>,
    pub sn_assure_receipts: BTreeMap<String, String>,
    pub cvc5_witness_blake3_hex: Option<String>,
    pub summary: String,
}

impl ProofCertificateV1 {
    /// Validates schema version, digests, `Check Tier 0`, `SN-ASSURE-01..06`, and text hygiene.
    pub fn validate(&self) -> Result<(), String> {
        if self.schema_ver != PROOF_CERTIFICATE_SCHEMA_VER {
            return Err(format!(
                "invalid ProofCertificateV1 schema_ver {} (expected {PROOF_CERTIFICATE_SCHEMA_VER})",
                self.schema_ver
            ));
        }
        if !self.check_tier0_passed {
            return Err("ProofCertificateV1 requires check_tier0_passed = true".to_owned());
        }
        if !is_nonzero_lower_hex_64(&self.artifact_blake3_hex) {
            return Err("invalid artifact_blake3_hex in ProofCertificateV1".to_owned());
        }
        if !is_nonzero_lower_hex_64(&self.graph_root_blake3_hex) {
            return Err("invalid graph_root_blake3_hex in ProofCertificateV1".to_owned());
        }
        if let Some(witness) = self.cvc5_witness_blake3_hex.as_deref()
            && !is_nonzero_lower_hex_64(witness)
        {
            return Err("invalid cvc5_witness_blake3_hex in ProofCertificateV1".to_owned());
        }
        for &ctrl in SN_ASSURE_CONTROLS {
            let Some(val) = self.sn_assure_receipts.get(ctrl) else {
                return Err(format!(
                    "ProofCertificateV1 missing mandatory assurance receipt '{ctrl}'"
                ));
            };
            if !is_nonzero_lower_hex_64(val) {
                return Err(format!(
                    "ProofCertificateV1 receipt '{ctrl}' must be 64 non-zero lowercase hex chars"
                ));
            }
        }
        for k in self.sn_assure_receipts.keys() {
            if !SN_ASSURE_CONTROLS.contains(&k.as_str()) {
                return Err(format!(
                    "unknown ProofCertificateV1 assurance receipt '{}'",
                    scrub_cert_err_token(k)
                ));
            }
        }
        if self.effect_row.len() > MAX_PROOF_EFFECT_ENTRIES {
            return Err("ProofCertificateV1 effect_row exceeds maximum entry count".to_owned());
        }
        for eff in &self.effect_row {
            if !ALLOWED_PROOF_EFFECTS.contains(&eff.as_str()) {
                return Err(format!(
                    "invalid effect_row entry '{}'",
                    scrub_cert_err_token(eff)
                ));
            }
        }
        if self.summary.trim().is_empty()
            || self.summary.len() > 256
            || has_bad_cert_text(&self.summary)
        {
            return Err(
                "ProofCertificateV1 summary must be 1..=256 clean bytes without secrets/BiDi"
                    .to_owned(),
            );
        }
        Ok(())
    }

    /// Encodes the certificate into deterministic canonical TOML.
    pub fn to_canonical_toml(&self) -> Result<String, String> {
        self.validate()?;
        let mut effects = self.effect_row.clone();
        effects.sort();
        effects.dedup();
        let mut out = String::with_capacity(1024);
        let _ = writeln!(out, "schema_ver = {}", self.schema_ver);
        let _ = writeln!(
            out,
            "artifact_blake3_hex = \"{}\"",
            self.artifact_blake3_hex
        );
        let _ = writeln!(
            out,
            "graph_root_blake3_hex = \"{}\"",
            self.graph_root_blake3_hex
        );
        let _ = writeln!(out, "check_tier0_passed = {}", self.check_tier0_passed);
        let _ = writeln!(out, "effect_row = \"{}\"", effects.join(","));
        if let Some(witness) = self.cvc5_witness_blake3_hex.as_deref() {
            let _ = writeln!(out, "cvc5_witness_blake3_hex = \"{witness}\"");
        }
        let _ = writeln!(out, "summary = \"{}\"", self.summary);
        for (k, v) in &self.sn_assure_receipts {
            if has_bad_cert_text(k) || !is_nonzero_lower_hex_64(v) {
                return Err(format!(
                    "invalid sn_assure_receipts entry '{}'",
                    scrub_cert_err_token(k)
                ));
            }
            let _ = writeln!(out, "receipt_{k} = \"{v}\"");
        }
        if out.len() > MAX_PROOF_CERTIFICATE_BYTES {
            return Err("serialized ProofCertificateV1 exceeds 64 KiB cap".to_owned());
        }
        Ok(out)
    }

    /// Parses and validates a canonical [`ProofCertificateV1`] TOML string fail-closed.
    pub fn parse_canonical_toml(raw: &str) -> Result<Self, String> {
        if raw.len() > MAX_PROOF_CERTIFICATE_BYTES {
            return Err("ProofCertificateV1 exceeds 64 KiB cap".to_owned());
        }
        if crate::graph::has_forbidden_invisible_or_bidi(raw) {
            return Err("ProofCertificateV1 contains forbidden control/BiDi chars".to_owned());
        }
        let mut schema_ver: Option<u32> = None;
        let mut artifact_blake3_hex: Option<String> = None;
        let mut graph_root_blake3_hex: Option<String> = None;
        let mut check_tier0_passed: Option<bool> = None;
        let mut effect_row: Option<Vec<String>> = None;
        let mut cvc5_witness_blake3_hex: Option<String> = None;
        let mut summary: Option<String> = None;
        let mut sn_assure_receipts: BTreeMap<String, String> = BTreeMap::new();

        let unquote = |v: &str| -> Result<String, String> {
            let Some(inner) = v.strip_prefix('"').and_then(|s| s.strip_suffix('"')) else {
                return Err(format!(
                    "expected quoted TOML string, got '{}'",
                    scrub_cert_err_token(v)
                ));
            };
            if inner.contains('"') || inner.contains('\\') {
                return Err("invalid escaped or interior quote in TOML string".to_owned());
            }
            Ok(inner.to_owned())
        };

        for line in raw.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let (k, v) = trimmed
                .split_once('=')
                .map(|(a, b)| (a.trim(), b.trim()))
                .ok_or_else(|| format!("invalid TOML line '{}'", scrub_cert_err_token(trimmed)))?;
            match k {
                "schema_ver" => {
                    if schema_ver.is_some() {
                        return Err("duplicate schema_ver".to_owned());
                    }
                    if v.is_empty() || !v.bytes().all(|b| b.is_ascii_digit()) {
                        return Err("invalid schema_ver".to_owned());
                    }
                    schema_ver = Some(
                        v.parse::<u32>()
                            .map_err(|_| "invalid schema_ver".to_owned())?,
                    );
                }
                "artifact_blake3_hex" => {
                    if artifact_blake3_hex.is_some() {
                        return Err("duplicate artifact_blake3_hex".to_owned());
                    }
                    artifact_blake3_hex = Some(unquote(v)?);
                }
                "graph_root_blake3_hex" => {
                    if graph_root_blake3_hex.is_some() {
                        return Err("duplicate graph_root_blake3_hex".to_owned());
                    }
                    graph_root_blake3_hex = Some(unquote(v)?);
                }
                "check_tier0_passed" => {
                    if check_tier0_passed.is_some() {
                        return Err("duplicate check_tier0_passed".to_owned());
                    }
                    check_tier0_passed = Some(match v {
                        "true" => true,
                        "false" => false,
                        _ => return Err("invalid check_tier0_passed boolean".to_owned()),
                    });
                }
                "effect_row" => {
                    if effect_row.is_some() {
                        return Err("duplicate effect_row".to_owned());
                    }
                    let csv = unquote(v)?;
                    effect_row = Some(if csv.is_empty() {
                        Vec::new()
                    } else {
                        csv.split(',').map(str::to_owned).collect()
                    });
                }
                "cvc5_witness_blake3_hex" => {
                    if cvc5_witness_blake3_hex.is_some() {
                        return Err("duplicate cvc5_witness_blake3_hex".to_owned());
                    }
                    cvc5_witness_blake3_hex = Some(unquote(v)?);
                }
                "summary" => {
                    if summary.is_some() {
                        return Err("duplicate summary".to_owned());
                    }
                    summary = Some(unquote(v)?);
                }
                other if other.starts_with("receipt_") => {
                    let ctrl = other
                        .strip_prefix("receipt_")
                        .ok_or_else(|| "invalid receipt key".to_owned())?;
                    if !SN_ASSURE_CONTROLS.contains(&ctrl) {
                        return Err(format!(
                            "unknown ProofCertificateV1 assurance receipt '{}'",
                            scrub_cert_err_token(ctrl)
                        ));
                    }
                    if sn_assure_receipts
                        .insert(ctrl.to_owned(), unquote(v)?)
                        .is_some()
                    {
                        return Err(format!(
                            "duplicate receipt '{}'",
                            scrub_cert_err_token(ctrl)
                        ));
                    }
                }
                other => {
                    return Err(format!(
                        "unknown ProofCertificateV1 key '{}'",
                        scrub_cert_err_token(other)
                    ));
                }
            }
        }
        let cert = Self {
            schema_ver: schema_ver.ok_or_else(|| "missing schema_ver".to_owned())?,
            artifact_blake3_hex: artifact_blake3_hex
                .ok_or_else(|| "missing artifact_blake3_hex".to_owned())?,
            graph_root_blake3_hex: graph_root_blake3_hex
                .ok_or_else(|| "missing graph_root_blake3_hex".to_owned())?,
            check_tier0_passed: check_tier0_passed
                .ok_or_else(|| "missing check_tier0_passed".to_owned())?,
            effect_row: effect_row.ok_or_else(|| "missing effect_row".to_owned())?,
            sn_assure_receipts,
            cvc5_witness_blake3_hex,
            summary: summary.ok_or_else(|| "missing summary".to_owned())?,
        };
        cert.validate()?;
        Ok(cert)
    }

    /// Computes the canonical `BLAKE3` digest over the serialized certificate TOML.
    pub fn certificate_blake3_hex(&self) -> Result<String, String> {
        Ok(crate::blake3::blake3_hex(
            self.to_canonical_toml()?.as_bytes(),
        ))
    }
}

/// Atomically writes `cert` to `<depot_dir>/proofs/<artifact_blake3>.toml` (`O_NOFOLLOW`, `0600`).
pub fn write_proof_certificate(
    depot_dir: &Path,
    cert: &ProofCertificateV1,
) -> Result<std::path::PathBuf, String> {
    use std::io::Write as _;
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(0);

    let toml = cert.to_canonical_toml()?;
    let proofs_dir = depot_dir.join(PROOF_CERTIFICATES_DIR);
    check_safe_ancestors_nofollow(&proofs_dir)?;
    match fs::symlink_metadata(&proofs_dir) {
        Ok(meta) => {
            if crate::backend_common::is_symlink_or_reparse(&meta) || !meta.file_type().is_dir() {
                return Err("refusing symlink or non-directory proofs dir".to_owned());
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            fs::create_dir_all(&proofs_dir).map_err(|err| format!("create proofs dir: {err}"))?;
            let post = fs::symlink_metadata(&proofs_dir)
                .map_err(|err| format!("stat proofs dir: {err}"))?;
            if crate::backend_common::is_symlink_or_reparse(&post) || !post.file_type().is_dir() {
                return Err("refusing symlink or non-directory proofs dir".to_owned());
            }
        }
        Err(e) => return Err(format!("stat proofs dir: {e}")),
    }
    let file_name = format!("{}.toml", cert.artifact_blake3_hex);
    let target = proofs_dir.join(&file_name);
    if let Ok(meta) = fs::symlink_metadata(&target)
        && (crate::backend_common::is_symlink_or_reparse(&meta) || !meta.file_type().is_file())
    {
        return Err("refusing symlink or non-regular proof certificate file".to_owned());
    }
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = proofs_dir.join(format!(".{file_name}.tmp.{}.{seq}", std::process::id()));
    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        opts.mode(0o600)
            .custom_flags(crate::unix_open_custom_flags());
    }
    let mut file = opts
        .open(&tmp)
        .map_err(|e| format!("create temp proof cert: {e}"))?;
    if let Err(e) = file
        .write_all(toml.as_bytes())
        .and_then(|()| file.sync_all())
    {
        let _ = fs::remove_file(&tmp);
        return Err(format!("write temp proof cert: {e}"));
    }
    drop(file);
    fs::rename(&tmp, &target).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("commit proof cert: {e}")
    })?;
    Ok(target)
}

/// Reads and validates `<depot_dir>/proofs/<artifact_blake3_hex>.toml` (`O_NOFOLLOW`, bounded).
pub fn read_proof_certificate(
    depot_dir: &Path,
    artifact_blake3_hex: &str,
) -> Result<ProofCertificateV1, String> {
    if !is_nonzero_lower_hex_64(artifact_blake3_hex) {
        return Err("invalid artifact_blake3_hex lookup key".to_owned());
    }
    let proofs_dir = depot_dir.join(PROOF_CERTIFICATES_DIR);
    check_safe_dir_nofollow(&proofs_dir)?;
    let target = proofs_dir.join(format!("{artifact_blake3_hex}.toml"));
    let bytes = read_regular_file_capped(&target, MAX_PROOF_CERTIFICATE_BYTES)?;
    let raw = String::from_utf8(bytes).map_err(|e| format!("proof cert not UTF-8: {e}"))?;
    let cert = ProofCertificateV1::parse_canonical_toml(&raw)?;
    if cert.artifact_blake3_hex != artifact_blake3_hex {
        return Err("proof certificate artifact_blake3_hex does not match filename".to_owned());
    }
    Ok(cert)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn load_depot_index_rejects_oversized_and_symlink_paths() -> Result<(), String> {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir =
            std::env::temp_dir().join(format!("srx-sn-depot-test-{}-{nanos}", std::process::id()));
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let big = dir.join(DEPOT_INDEX_FILE);
        fs::write(&big, vec![b' '; MAX_DEPOT_FILE_BYTES + 1]).map_err(|e| e.to_string())?;
        assert!(load_depot_index(&dir).is_err());

        #[cfg(unix)]
        {
            let _ = fs::remove_file(&big);
            let outside = dir.join("outside.yaml");
            fs::write(&outside, "schema_version: 1\n").map_err(|e| e.to_string())?;
            std::os::unix::fs::symlink(&outside, &big).map_err(|e| e.to_string())?;
            assert!(load_depot_index(&dir).is_err());

            // Reject symlinked ancestor directories on depot load.
            let real_parent = dir.join("real_parent");
            let real_depot = real_parent.join("depot");
            fs::create_dir_all(&real_depot).map_err(|e| e.to_string())?;
            let valid_sha = crate::sha256::sha256_hex(b"pkg");
            let valid_yaml = format!(
                "schema_version: 1\nroot_name: \"a\"\nroot_version: \"0.1.0\"\npackages:\n  - name: \"a\"\n    version: \"0.1.0\"\n    dir_name: \"a\"\n    sha256: \"{valid_sha}\"\n    mcu_ready: true\n"
            );
            fs::write(real_depot.join(DEPOT_INDEX_FILE), &valid_yaml).map_err(|e| e.to_string())?;
            assert!(load_depot_index(&real_depot).is_ok());
            let link_parent = dir.join("link_parent");
            std::os::unix::fs::symlink(&real_parent, &link_parent).map_err(|e| e.to_string())?;
            assert!(load_depot_index(&link_parent.join("depot")).is_err());

            // Reject symlinked src/ subdirectory inside a materialized package bundle.
            let pkg_dir = dir.join("pkg");
            let real_src = dir.join("real_src");
            fs::create_dir_all(&pkg_dir).map_err(|e| e.to_string())?;
            fs::create_dir_all(&real_src).map_err(|e| e.to_string())?;
            let manifest = "[package]\nname = \"a\"\nversion = \"0.1.0\"\nentry = \"src/lib.sn\"\n";
            let lib_src = "pub fn ok() -> U32 ! {} { 1 }\n";
            let m_sha = crate::sha256::sha256_hex(manifest.as_bytes());
            let l_sha = crate::sha256::sha256_hex(lib_src.as_bytes());
            let lock = format!(
                "schema_version = 1\npackage_name = \"a\"\npackage_version = \"0.1.0\"\nmanifest_sha256 = \"{m_sha}\"\n\n[[module]]\nname = \"a\"\npath = \"src/lib.sn\"\nsha256 = \"{l_sha}\"\nimports = []\n"
            );
            fs::write(pkg_dir.join("sn.toml"), manifest).map_err(|e| e.to_string())?;
            fs::write(pkg_dir.join("sn.lock"), lock).map_err(|e| e.to_string())?;
            fs::write(real_src.join("lib.sn"), lib_src).map_err(|e| e.to_string())?;
            std::os::unix::fs::symlink(&real_src, pkg_dir.join("src"))
                .map_err(|e| e.to_string())?;
            assert!(
                compute_materialized_bundle_sha256(&pkg_dir, "a", "0.1.0", "src/lib.sn", true)
                    .is_err()
            );
        }

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn sanitize_lane_b_diff_strips_tags_line_seps_and_dcs_apc_sequences() {
        let raw = "a\u{E0001}b\u{2028}c\u{2029}d\x1bPpayload\x1b\\e\x1b^pm\x1b\\f\x1b_apc\x1b\\g";
        assert_eq!(sanitize_lane_b_diff(raw), "abcdefg");
    }

    #[test]
    fn path_validators_reject_control_bidi_and_tag_characters() {
        for bad in [
            "a\x1bb",
            "a\tb",
            "a\u{007F}b",
            "a\u{0085}b",
            "a\u{202E}b",
            "a\u{2028}b",
            "a\u{E0001}b",
        ] {
            assert!(
                validate_manifest_dep_path_syntax(bad).is_err(),
                "expected syntax rejection for {bad:?}"
            );
            assert!(
                validate_path_hygiene(bad).is_err(),
                "expected hygiene rejection for {bad:?}"
            );
        }
    }

    #[test]
    fn manifest_pins_and_depot_index_reject_malformed_and_duplicate_fields() {
        let pin = crate::sha256::sha256_hex(b"valid-pin");
        for bad_manifest in [
            format!("sha256_hex = \"{pin}\"\nsha256_hex = {pin}\n"),
            format!("sha256_hex = \"{pin}\"\nsha256_hex = '{pin}'\n"),
            format!("sha256_hex = \"{pin}\" # trailing comment\n"),
        ] {
            assert!(
                verify_shulni_depot_manifest_pins(
                    &bad_manifest,
                    std::slice::from_ref(&pin),
                    &pin,
                    &pin
                )
                .is_err(),
                "expected rejection for manifest: {bad_manifest:?}"
            );
        }

        let dup_schema = format!(
            "schema_version: 1\nschema_version: 1\nroot_name: \"a\"\nroot_version: \"0.1.0\"\npackages:\n  - name: \"a\"\n    version: \"0.1.0\"\n    dir_name: \"a\"\n    sha256: \"{pin}\"\n    mcu_ready: true\n"
        );
        assert!(parse_depot_index(&dup_schema).is_err());

        let dup_pkg_sha = format!(
            "schema_version: 1\nroot_name: \"a\"\nroot_version: \"0.1.0\"\npackages:\n  - name: \"a\"\n    version: \"0.1.0\"\n    dir_name: \"a\"\n    sha256: \"{pin}\"\n    sha256: \"{pin}\"\n    mcu_ready: true\n"
        );
        assert!(parse_depot_index(&dup_pkg_sha).is_err());
    }

    #[test]
    fn bundle_sha256_rejects_duplicate_or_incomplete_lock_modules() -> Result<(), String> {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let pkg_dir =
            std::env::temp_dir().join(format!("srx-sn-depot-lock-{}-{nanos}", std::process::id()));
        fs::create_dir_all(pkg_dir.join("src")).map_err(|e| e.to_string())?;
        let manifest = "[package]\nname = \"a\"\nversion = \"0.1.0\"\nentry = \"src/lib.sn\"\n";
        let lib_src = "pub fn ok() -> U32 ! {} { 1 }\n";
        let m_sha = crate::sha256::sha256_hex(manifest.as_bytes());
        let l_sha = crate::sha256::sha256_hex(lib_src.as_bytes());
        fs::write(pkg_dir.join("sn.toml"), manifest).map_err(|e| e.to_string())?;
        fs::write(pkg_dir.join("src/lib.sn"), lib_src).map_err(|e| e.to_string())?;

        let dup_lock = format!(
            "schema_version = 1\npackage_name = \"a\"\npackage_version = \"0.1.0\"\nmanifest_sha256 = \"{m_sha}\"\n\n[[module]]\nname = \"a\"\npath = \"src/lib.sn\"\nsha256 = \"{l_sha}\"\nimports = []\n\n[[module]]\nname = \"a\"\npath = \"src/lib.sn\"\nsha256 = \"{l_sha}\"\nimports = []\n"
        );
        fs::write(pkg_dir.join("sn.lock"), dup_lock).map_err(|e| e.to_string())?;
        assert!(
            compute_materialized_bundle_sha256(&pkg_dir, "a", "0.1.0", "src/lib.sn", true).is_err()
        );

        let missing_sha_lock = format!(
            "schema_version = 1\npackage_name = \"a\"\npackage_version = \"0.1.0\"\nmanifest_sha256 = \"{m_sha}\"\n\n[[module]]\nname = \"a\"\npath = \"src/lib.sn\"\nimports = []\n"
        );
        fs::write(pkg_dir.join("sn.lock"), missing_sha_lock).map_err(|e| e.to_string())?;
        assert!(
            compute_materialized_bundle_sha256(&pkg_dir, "a", "0.1.0", "src/lib.sn", true).is_err()
        );

        let _ = fs::remove_dir_all(&pkg_dir);
        Ok(())
    }

    #[test]
    fn sanitize_lane_b_diff_strips_c1_sequences_and_fillers() {
        let raw = "a\u{009B}31mb\u{009D}52;c;ab\u{009C}c\x1b]0;title\u{009C}d\u{3164}e\x1bMf";
        assert_eq!(sanitize_lane_b_diff(raw), "abcdef");
    }

    #[test]
    fn sanitize_lane_b_diff_handles_malformed_csi_nf_bare_esc_and_invisible_parity() {
        assert_eq!(sanitize_lane_b_diff("\x1b[31\n+added"), "\n+added");
        assert_eq!(sanitize_lane_b_diff("\u{009B}31\n+added"), "\n+added");
        assert_eq!(sanitize_lane_b_diff("\x1b(B\x1b#8\x1b%Gclean"), "clean");
        assert_eq!(sanitize_lane_b_diff("\x1b\n+ok"), "\n+ok");
        assert_eq!(sanitize_lane_b_diff("\x1b ok"), " ok");
        assert_eq!(sanitize_lane_b_diff("\x1b[2 qok\u{009B}0 q!"), "ok!");
        assert_eq!(
            sanitize_lane_b_diff(
                "a\u{0600}b\u{06DD}c\u{070F}d\u{08E2}e\u{180B}f\u{1BCA0}g\u{1D173}h"
            ),
            "abcdefgh"
        );
    }

    #[test]
    fn frontier_waterline_rejects_all_eight_cf_invisible_format_ranges() {
        let head = "a".repeat(40);
        let crdt = "b".repeat(64);
        for bad in [
            '\u{0600}',
            '\u{06DD}',
            '\u{070F}',
            '\u{0890}',
            '\u{08E2}',
            '\u{180B}',
            '\u{1BCA0}',
            '\u{1D173}',
        ] {
            let toml = format!(
                "version = 1\nworkspace_id = \"ws{bad}1\"\nrepo_head_oid_hex = \"{head}\"\ncrdt_frontier_blake3_hex = \"{crdt}\"\ncreated_unix_secs = 1700000000\n"
            );
            assert!(
                SnSyncFrontierWaterline::from_waterline_toml(&toml).is_err(),
                "expected rejection for U+{:04X}",
                bad as u32
            );
        }
    }

    #[test]
    fn crypto_exclusion_catches_case_variants_and_invisible_splits() {
        for bad in [
            "@CRYPTO_LEAF fn k() {}",
            "MLKEM768_encaps()",
            "@crypto\u{200B}_leaf",
            "HostOs\u{202E}Slab",
            "mlkem\x00768",
            "xwing\x08_decap",
            "srx_pqc\x1b[0m_sign",
            "ed25519\x1b(B_sign",
            "chacha20\r_poly1305",
            "mlkem\\\n768",
            "xwing\\\r\n_decap",
            "srx_pqc_??/\nsign",
            "ed25519_\\\\\n\nsign",
        ] {
            assert!(
                matches!(
                    verify_tier1_c11_crypto_exclusion(bad),
                    Err(DepotPolicyError::CryptoExclusionViolation(_))
                ),
                "expected crypto exclusion for {bad:?}"
            );
        }
    }

    #[test]
    fn parse_c11_toolchain_pins_rejects_interior_quotes_escapes_and_invisible_chars() {
        let ok_sha = "a".repeat(64);
        let yaml = format!(
            "- target: \"aarch64-apple-darwin\"\n  sha256: \"{ok_sha}\"\n\
             - target: \"bad\" \"extra\"\n  sha256: \"{ok_sha}\"\n\
             - target: \"bad\\\\escape\"\n  sha256: \"{ok_sha}\"\n\
             - target: \"bad\u{202E}target\"\n  sha256: \"{ok_sha}\"\n\
             - target: \"x86_64-unknown-linux-gnu\"\n  sha256: \"bad\" \"sha\"\n"
        );
        let pins = parse_c11_toolchain_pins(&yaml);
        assert_eq!(pins, vec![("aarch64-apple-darwin".to_owned(), ok_sha)]);
    }

    #[test]
    fn depot_index_lock_and_change_id_reject_malformed_and_reserved_values() -> Result<(), String> {
        let pin = crate::sha256::sha256_hex(b"valid-pin");
        for bad_schema in ["+1", "01"] {
            let y = format!(
                "schema_version: {bad_schema}\nroot_name: \"a\"\nroot_version: \"0.1.0\"\npackages:\n  - name: \"a\"\n    version: \"0.1.0\"\n    dir_name: \"a\"\n    sha256: \"{pin}\"\n    mcu_ready: true\n"
            );
            assert!(parse_depot_index(&y).is_err());
        }
        let bad_name = format!(
            "schema_version: 1\nroot_name: \"a\u{202E}\"\nroot_version: \"0.1.0\"\npackages:\n  - name: \"a\"\n    version: \"0.1.0\"\n    dir_name: \"a\"\n    sha256: \"{pin}\"\n    mcu_ready: true\n"
        );
        assert!(parse_depot_index(&bad_name).is_err());

        for bad_id in [".", ".a", "a.", "nul", "CON", "com1.txt", "LPT9"] {
            assert!(validate_change_bundle_id(bad_id).is_err(), "id={bad_id}");
        }

        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let pkg_dir =
            std::env::temp_dir().join(format!("srx-sn-depot-entry-{}-{nanos}", std::process::id()));
        fs::create_dir_all(pkg_dir.join("src")).map_err(|e| e.to_string())?;
        let manifest = "[package]\nname = \"a\"\nversion = \"0.1.0\"\nentry = \"src/lib.sn\"\n";
        let m_sha = crate::sha256::sha256_hex(manifest.as_bytes());
        let signed_schema = format!(
            "schema_version = +1\npackage_name = \"a\"\npackage_version = \"0.1.0\"\nmanifest_sha256 = \"{m_sha}\"\n"
        );
        fs::write(pkg_dir.join("sn.toml"), manifest).map_err(|e| e.to_string())?;
        fs::write(pkg_dir.join("sn.lock"), signed_schema).map_err(|e| e.to_string())?;
        assert!(
            compute_materialized_bundle_sha256(&pkg_dir, "a", "0.1.0", "src/lib.sn", true).is_err()
        );
        let missing_entry = format!(
            "schema_version = 1\npackage_name = \"a\"\npackage_version = \"0.1.0\"\nmanifest_sha256 = \"{m_sha}\"\n"
        );
        fs::write(pkg_dir.join("sn.lock"), missing_entry).map_err(|e| e.to_string())?;
        assert!(
            compute_materialized_bundle_sha256(&pkg_dir, "a", "0.1.0", "src/lib.sn", true).is_err()
        );
        let _ = fs::remove_dir_all(&pkg_dir);
        Ok(())
    }

    #[test]
    fn parse_depot_index_rejects_index_reserved_and_duplicate_dir_names() {
        let pin = crate::sha256::sha256_hex(b"valid-pin");
        for bad_dir in ["sn.depot.yaml", "SN.DEPOT.YAML", "CON", "nul", "LPT1.pkg"] {
            let y = format!(
                "schema_version: 1\nroot_name: \"a\"\nroot_version: \"0.1.0\"\npackages:\n  - name: \"a\"\n    version: \"0.1.0\"\n    dir_name: \"{bad_dir}\"\n    sha256: \"{pin}\"\n    mcu_ready: true\n"
            );
            assert!(
                parse_depot_index(&y).is_err(),
                "expected rejection for dir_name={bad_dir:?}"
            );
        }
        let dup_dir = format!(
            "schema_version: 1\nroot_name: \"a\"\nroot_version: \"0.1.0\"\npackages:\n  - name: \"a\"\n    version: \"0.1.0\"\n    dir_name: \"shared\"\n    sha256: \"{pin}\"\n    mcu_ready: true\n  - name: \"b\"\n    version: \"0.1.0\"\n    dir_name: \"SHARED\"\n    sha256: \"{pin}\"\n    mcu_ready: true\n"
        );
        assert!(parse_depot_index(&dup_dir).is_err());
    }

    #[test]
    fn depot_index_rejects_unsafe_dir_names() {
        let pin = crate::sha256::sha256_hex(b"valid-pin");
        for bad_dir in [".hidden", "pkg.", "-rf", "CON", "NUL.pkg", "com1"] {
            let y = format!(
                "schema_version: 1\nroot_name: \"a\"\nroot_version: \"0.1.0\"\npackages:\n  - name: \"a\"\n    version: \"0.1.0\"\n    dir_name: \"{bad_dir}\"\n    sha256: \"{pin}\"\n    mcu_ready: true\n"
            );
            assert!(
                parse_depot_index(&y).is_err(),
                "expected rejection for dir_name={bad_dir:?}"
            );
        }
    }

    #[test]
    fn frontier_waterline_rejects_signed_ints_controls_and_unsafe_workspace_ids() {
        let head = "a".repeat(40);
        let crdt = "b".repeat(64);
        let base_ok = format!(
            "version = 1\nworkspace_id = \"ws-airgap-24\"\nrepo_head_oid_hex = \"{head}\"\ncrdt_frontier_blake3_hex = \"{crdt}\"\ncreated_unix_secs = 1735689600\n"
        );
        assert!(SnSyncFrontierWaterline::from_waterline_toml(&base_ok).is_ok());

        let dot_ok = format!(
            "version = 1\nworkspace_id = \"org.proj_1\"\nrepo_head_oid_hex = \"{head}\"\ncrdt_frontier_blake3_hex = \"{crdt}\"\ncreated_unix_secs = 1735689600\n"
        );
        assert!(SnSyncFrontierWaterline::from_waterline_toml(&dot_ok).is_ok());

        for bad_toml in [
            format!(
                "version = +1\nworkspace_id = \"ws\"\nrepo_head_oid_hex = \"{head}\"\ncrdt_frontier_blake3_hex = \"{crdt}\"\ncreated_unix_secs = 1735689600\n"
            ),
            format!(
                "version = 1\nworkspace_id = \"ws\"\nrepo_head_oid_hex = \"{head}\"\ncrdt_frontier_blake3_hex = \"{crdt}\"\ncreated_unix_secs = +1735689600\n"
            ),
            format!("{base_ok}# comment\0nul\n"),
            format!("{base_ok}# comment\x1b[31m\n"),
            format!("{base_ok}# comment\u{202E}bidi\n"),
        ] {
            assert!(
                SnSyncFrontierWaterline::from_waterline_toml(&bad_toml).is_err(),
                "expected rejection for {bad_toml:?}"
            );
        }

        for bad_ws in [
            ".",
            "..",
            "-ws",
            "a..b",
            ".hidden",
            "ws.",
            "CON",
            "CONIN$",
            "CONOUT$.pkg",
            "COM0",
            "LPT0",
            "con .pkg",
            "NUL.toml",
            "lpt1.sync",
        ] {
            let wl = SnSyncFrontierWaterline {
                version: 1,
                workspace_id: bad_ws.to_owned(),
                repo_head_oid_hex: head.clone(),
                crdt_frontier_blake3_hex: crdt.clone(),
                created_unix_secs: 1_735_689_600,
                signature_hex: None,
            };
            assert!(
                wl.validate().is_err(),
                "expected workspace_id rejection for {bad_ws:?}"
            );
        }

        let valid_wl = SnSyncFrontierWaterline {
            version: 1,
            workspace_id: "org.proj_1".to_owned(),
            repo_head_oid_hex: head.clone(),
            crdt_frontier_blake3_hex: crdt.clone(),
            created_unix_secs: 1_735_689_600,
            signature_hex: None,
        };
        assert!(valid_wl.validate().is_ok());

        for zero_head in ["0".repeat(40), "0".repeat(64)] {
            let wl = SnSyncFrontierWaterline {
                repo_head_oid_hex: zero_head,
                ..valid_wl.clone()
            };
            assert!(wl.validate().is_err());
        }
        assert!(
            SnSyncFrontierWaterline {
                crdt_frontier_blake3_hex: "0".repeat(64),
                ..valid_wl.clone()
            }
            .validate()
            .is_err()
        );
        for zero_sig in ["0".repeat(128), "0".repeat(SN_DEPOT_COMPSIG_BYTES * 2)] {
            let wl = SnSyncFrontierWaterline {
                signature_hex: Some(zero_sig),
                ..valid_wl.clone()
            };
            assert!(wl.validate().is_err());
        }
    }

    #[test]
    fn sn_assure_01_rejects_bidi_tags_vs_and_allows_zwj_vs16_in_strings() {
        assert_eq!(
            find_forbidden_source_unicode("pub fn ok() -> U32 { 42 }\n"),
            None
        );
        assert!(find_forbidden_source_unicode("pub fn bad() -> U32 {\x07 1 }").is_some());
        for bad in [
            "pub fn b() -> U32 { /* \u{202E} */ 1 }",
            "pub fn b() -> U32 { // \u{E0041} tag\n 1 }",
            "pub fn b() -> U32 { let s = \"hi\u{202E}\"; 1 }",
            "pub fn b() -> U32 { let s = \"hi\u{FE00}\"; 1 }",
            "pub fn b() -> U32 { let s = \"hi\u{E0100}\"; 1 }",
            "pub fn b\u{FE0F}() -> U32 { 1 }",
        ] {
            assert!(
                find_forbidden_source_unicode(bad).is_some(),
                "expected rejection for {bad:?}"
            );
            assert!(
                crate::check_source("test.sn", bad).is_err(),
                "expected lexer rejection for {bad:?}"
            );
        }
        let emoji_src = "pub fn greet() -> Str { \"ok\u{200D}\u{FE0F}\" }\n";
        assert_eq!(find_forbidden_source_unicode(emoji_src), None);
        assert!(crate::frontend::lex_token_count("emoji.sn", emoji_src).is_ok());
    }

    #[test]
    fn compute_materialized_bundle_sha256_rejects_unknown_lock_lines_and_invisibles()
    -> Result<(), String> {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let pkg_dir =
            std::env::temp_dir().join(format!("srx-sn-lock-strict-{}-{nanos}", std::process::id()));
        fs::create_dir_all(pkg_dir.join("src")).map_err(|e| e.to_string())?;
        let manifest = "[package]\nname = \"a\"\nversion = \"0.1.0\"\nentry = \"src/lib.sn\"\n";
        let lib_src = "pub fn id(x: U64) -> U64 { x }\n";
        let m_sha = crate::sha256::sha256_hex(manifest.as_bytes());
        let l_sha = crate::sha256::sha256_hex(lib_src.as_bytes());
        fs::write(pkg_dir.join("sn.toml"), manifest).map_err(|e| e.to_string())?;
        fs::write(pkg_dir.join("src/lib.sn"), lib_src).map_err(|e| e.to_string())?;

        let valid_lock = format!(
            "schema_version = 1\npackage_name = \"a\"\npackage_version = \"0.1.0\"\nmanifest_sha256 = \"{m_sha}\"\n\n[[module]]\nname = \"a\"\npath = \"src/lib.sn\"\nsha256 = \"{l_sha}\"\nimports = []\n"
        );
        fs::write(pkg_dir.join("sn.lock"), &valid_lock).map_err(|e| e.to_string())?;
        assert!(
            compute_materialized_bundle_sha256(&pkg_dir, "a", "0.1.0", "src/lib.sn", true).is_ok()
        );

        let bad_locks = [
            // Unknown top-level key
            format!(
                "schema_version = 1\npackage_name = \"a\"\npackage_version = \"0.1.0\"\nmanifest_sha256 = \"{m_sha}\"\ninjected = \"1\"\n\n[[module]]\nname = \"a\"\npath = \"src/lib.sn\"\nsha256 = \"{l_sha}\"\nimports = []\n"
            ),
            // Unknown [[module]] key
            format!("{valid_lock}extra = \"1\"\n"),
            // Duplicate name inside [[module]]
            format!("{valid_lock}name = \"dup\"\n"),
            // Duplicate imports inside [[module]]
            format!("{valid_lock}imports = []\n"),
            // Invisible/BiDi/Tag/control chars in comment
            format!("{valid_lock}# \u{202E}bidi\n"),
            format!("{valid_lock}# \u{E0041}tag\n"),
            format!("{valid_lock}# \x1b[31m\n"),
            // Duplicate external [[module]] path outside src/
            format!(
                "{valid_lock}\n[[module]]\nname = \"dep\"\npath = \"../dep/src/lib.sn\"\nsha256 = \"{l_sha}\"\nimports = []\n\n[[module]]\nname = \"dep2\"\npath = \"../dep/src/lib.sn\"\nsha256 = \"{l_sha}\"\nimports = []\n"
            ),
        ];
        for bad in &bad_locks {
            fs::write(pkg_dir.join("sn.lock"), bad).map_err(|e| e.to_string())?;
            assert!(
                compute_materialized_bundle_sha256(&pkg_dir, "a", "0.1.0", "src/lib.sn", true)
                    .is_err(),
                "expected rejection for lock:\n{bad}"
            );
        }
        let _ = fs::remove_dir_all(&pkg_dir);
        Ok(())
    }

    #[test]
    fn parse_depot_index_rejects_missing_headers_duplicate_packages_and_invisibles() {
        let pin = crate::sha256::sha256_hex(b"valid-pin");
        let valid = format!(
            "schema_version: 1\nroot_name: \"a\"\nroot_version: \"0.1.0\"\npackages:\n  - name: \"a\"\n    version: \"0.1.0\"\n    dir_name: \"a\"\n    sha256: \"{pin}\"\n    mcu_ready: true\n"
        );
        assert!(parse_depot_index(&valid).is_ok());

        let bad_cases = [
            // Missing root_name
            format!(
                "schema_version: 1\nroot_version: \"0.1.0\"\npackages:\n  - name: \"a\"\n    version: \"0.1.0\"\n    dir_name: \"a\"\n    sha256: \"{pin}\"\n    mcu_ready: true\n"
            ),
            // Empty root_name
            format!(
                "schema_version: 1\nroot_name: \"\"\nroot_version: \"0.1.0\"\npackages:\n  - name: \"a\"\n    version: \"0.1.0\"\n    dir_name: \"a\"\n    sha256: \"{pin}\"\n    mcu_ready: true\n"
            ),
            // Missing root_version
            format!(
                "schema_version: 1\nroot_name: \"a\"\npackages:\n  - name: \"a\"\n    version: \"0.1.0\"\n    dir_name: \"a\"\n    sha256: \"{pin}\"\n    mcu_ready: true\n"
            ),
            // Empty root_version
            format!(
                "schema_version: 1\nroot_name: \"a\"\nroot_version: \"\"\npackages:\n  - name: \"a\"\n    version: \"0.1.0\"\n    dir_name: \"a\"\n    sha256: \"{pin}\"\n    mcu_ready: true\n"
            ),
            // Duplicate packages: header
            format!(
                "schema_version: 1\nroot_name: \"a\"\nroot_version: \"0.1.0\"\npackages:\npackages:\n  - name: \"a\"\n    version: \"0.1.0\"\n    dir_name: \"a\"\n    sha256: \"{pin}\"\n    mcu_ready: true\n"
            ),
            // Package entry before packages:
            format!(
                "schema_version: 1\nroot_name: \"a\"\nroot_version: \"0.1.0\"\n  - name: \"a\"\n    version: \"0.1.0\"\n    dir_name: \"a\"\n    sha256: \"{pin}\"\n    mcu_ready: true\n"
            ),
            // Missing mcu_ready
            format!(
                "schema_version: 1\nroot_name: \"a\"\nroot_version: \"0.1.0\"\npackages:\n  - name: \"a\"\n    version: \"0.1.0\"\n    dir_name: \"a\"\n    sha256: \"{pin}\"\n"
            ),
            // Invisible/BiDi/Tag/control chars in comment
            format!("{valid}# \u{202E}bidi\n"),
            format!("{valid}# \u{E0041}tag\n"),
            format!("{valid}# \x1b[31m\n"),
        ];
        for bad in &bad_cases {
            assert!(
                parse_depot_index(bad).is_err(),
                "expected rejection for depot index:\n{bad}"
            );
        }
    }

    #[test]
    fn find_forbidden_source_unicode_handles_ascii_and_utf8() {
        assert_eq!(
            find_forbidden_source_unicode("fn ok() -> U32 ! {} {\n\t1\r\n}\n"),
            None
        );
        assert_eq!(
            find_forbidden_source_unicode("a\nb\x07c"),
            Some((3, 2, 2, '\x07'))
        );
        assert_eq!(
            find_forbidden_source_unicode("fn f() {\n    // café \u{202E}\n}\n"),
            Some((22, 2, 14, '\u{202E}'))
        );
    }

    #[test]
    fn path_validators_reject_blank_and_windows_reserved_segments() {
        for bad in [
            "   ",
            "CONIN$/mod.sn",
            "CONOUT$",
            "dir/NUL.sn",
            "com0/lib.sn",
            "dir/lpt0.sn",
            "dir/CON .sn",
        ] {
            assert!(
                validate_manifest_dep_path_syntax(bad).is_err(),
                "expected validate_manifest_dep_path_syntax rejection for {bad:?}"
            );
            assert!(
                validate_path_hygiene(bad).is_err(),
                "expected validate_path_hygiene rejection for {bad:?}"
            );
            assert!(
                validate_safe_rel_path(bad).is_err(),
                "expected validate_safe_rel_path rejection for {bad:?}"
            );
        }
        assert!(validate_manifest_dep_path_syntax("pkg/sub/lib.sn").is_ok());
        assert!(validate_path_hygiene("pkg/sub/lib.sn").is_ok());
        assert!(validate_safe_rel_path("pkg/sub/lib.sn").is_ok());
        assert!(validate_manifest_dep_path_syntax("../sibling/lib.sn").is_ok());
        assert!(validate_path_hygiene("../sibling/lib.sn").is_ok());
    }

    #[test]
    fn parse_depot_index_rejects_blank_or_dash_prefixed_names_and_versions() {
        let pin = "a".repeat(64);
        let valid = format!(
            "schema_version: 1\nroot_name: \"app\"\nroot_version: \"0.1.0\"\npackages:\n  - name: \"pkg\"\n    version: \"0.1.0\"\n    dir_name: \"pkg\"\n    sha256: \"{pin}\"\n    mcu_ready: true\n"
        );
        assert!(parse_depot_index(&valid).is_ok());

        for bad in [
            format!(
                "schema_version: 1\nroot_name: \"   \"\nroot_version: \"0.1.0\"\npackages:\n  - name: \"pkg\"\n    version: \"0.1.0\"\n    dir_name: \"pkg\"\n    sha256: \"{pin}\"\n    mcu_ready: true\n"
            ),
            format!(
                "schema_version: 1\nroot_name: \"-app\"\nroot_version: \"0.1.0\"\npackages:\n  - name: \"pkg\"\n    version: \"0.1.0\"\n    dir_name: \"pkg\"\n    sha256: \"{pin}\"\n    mcu_ready: true\n"
            ),
            format!(
                "schema_version: 1\nroot_name: \"app\"\nroot_version: \"   \"\npackages:\n  - name: \"pkg\"\n    version: \"0.1.0\"\n    dir_name: \"pkg\"\n    sha256: \"{pin}\"\n    mcu_ready: true\n"
            ),
            format!(
                "schema_version: 1\nroot_name: \"app\"\nroot_version: \"-0.1.0\"\npackages:\n  - name: \"pkg\"\n    version: \"0.1.0\"\n    dir_name: \"pkg\"\n    sha256: \"{pin}\"\n    mcu_ready: true\n"
            ),
            format!(
                "schema_version: 1\nroot_name: \"app\"\nroot_version: \"0.1.0\"\npackages:\n  - name: \"   \"\n    version: \"0.1.0\"\n    dir_name: \"pkg\"\n    sha256: \"{pin}\"\n    mcu_ready: true\n"
            ),
            format!(
                "schema_version: 1\nroot_name: \"app\"\nroot_version: \"0.1.0\"\npackages:\n  - name: \"-pkg\"\n    version: \"0.1.0\"\n    dir_name: \"pkg\"\n    sha256: \"{pin}\"\n    mcu_ready: true\n"
            ),
            format!(
                "schema_version: 1\nroot_name: \"app\"\nroot_version: \"0.1.0\"\npackages:\n  - name: \"pkg\"\n    version: \"   \"\n    dir_name: \"pkg\"\n    sha256: \"{pin}\"\n    mcu_ready: true\n"
            ),
            format!(
                "schema_version: 1\nroot_name: \"app\"\nroot_version: \"0.1.0\"\npackages:\n  - name: \"pkg\"\n    version: \"-0.1.0\"\n    dir_name: \"pkg\"\n    sha256: \"{pin}\"\n    mcu_ready: true\n"
            ),
        ] {
            assert!(
                parse_depot_index(&bad).is_err(),
                "expected rejection for depot index:\n{bad}"
            );
        }
    }

    #[test]
    fn compute_materialized_bundle_sha256_rejects_blank_dash_or_invisible_metadata() {
        let missing_dir = Path::new("/nonexistent-shulni-wave60-bundle-dir");
        for (name, version) in [
            ("   ", "0.1.0"),
            ("pkg", "   "),
            ("-pkg", "0.1.0"),
            ("pkg", "-0.1.0"),
            ("pkg\u{202E}", "0.1.0"),
            ("pkg", "0.1\u{E0001}"),
        ] {
            assert!(
                compute_materialized_bundle_sha256(missing_dir, name, version, "src/main.sn", true)
                    .is_err(),
                "expected rejection for name={name:?} version={version:?}"
            );
        }
    }

    #[test]
    fn verify_manifest_pins_and_c11_pins_reject_invisibles_blank_and_dash_targets() {
        let sha_ok = "a".repeat(64);
        let sha_bad = "b".repeat(64);
        let yaml = format!(
            "- target: \"   \"\n  sha256: \"{sha_bad}\"\n- target: \"aarch64-macos\"\n- target: \"-linux\"\n  sha256: \"{sha_bad}\"\n- target: \"x86_64-linux\"\n  sha256: \"{sha_ok}\"\n"
        );
        assert_eq!(
            parse_c11_toolchain_pins(&yaml),
            vec![("x86_64-linux".to_owned(), sha_ok.clone())]
        );

        for bad_char in ["\u{202E}", "\u{E0001}", "\x1b"] {
            let manifest = format!("# comment {bad_char}\nsha256_hex = \"{sha_ok}\"\n");
            assert!(
                verify_shulni_depot_manifest_pins(
                    &manifest,
                    std::slice::from_ref(&sha_ok),
                    &sha_ok,
                    &sha_ok
                )
                .is_err(),
                "expected rejection for manifest containing {bad_char:?}"
            );
        }
    }

    #[test]
    fn crypto_exclusion_catches_whitespace_line_splices_and_token_pasting() {
        for forbidden in [
            "int mlkem\\ \n768 = 1;",
            "int srx_??/\t \npqc_init = 1;",
            "#define F srx_ ## pqc_sign\n",
            "#define G ed25519_ %:%: sign\n",
        ] {
            assert!(
                verify_tier1_c11_crypto_exclusion(forbidden).is_err(),
                "expected crypto exclusion rejection for {forbidden:?}"
            );
        }
        assert!(
            verify_tier1_c11_crypto_exclusion("#define JOIN(a, b) a ## b\nint ok = JOIN(1, 2);\n")
                .is_ok()
        );
    }

    #[test]
    fn depot_parsers_and_bundle_digest_reject_untrimmed_or_padded_dash_values() {
        let sha_ok = "a".repeat(64);
        let sha_bad = "b".repeat(64);
        let yaml = format!(
            "- target: \" -linux \"\n  sha256: \"{sha_bad}\"\n- target: \" aarch64-macos \"\n  sha256: \"{sha_bad}\"\n- target: \"x86_64-linux\"\n  sha256: \"{sha_ok}\"\n"
        );
        assert_eq!(
            parse_c11_toolchain_pins(&yaml),
            vec![("x86_64-linux".to_owned(), sha_ok.clone())]
        );

        let base_ok = format!(
            "schema_version: 1\nroot_name: \"app\"\nroot_version: \"0.1.0\"\npackages:\n  - name: \"pkg\"\n    version: \"0.1.0\"\n    dir_name: \"pkg\"\n    sha256: \"{sha_ok}\"\n    mcu_ready: true\n"
        );
        assert!(parse_depot_index(&base_ok).is_ok());

        for bad in [
            format!(
                "schema_version: 1\nroot_name: \" -app \"\nroot_version: \"0.1.0\"\npackages:\n  - name: \"pkg\"\n    version: \"0.1.0\"\n    dir_name: \"pkg\"\n    sha256: \"{sha_ok}\"\n    mcu_ready: true\n"
            ),
            format!(
                "schema_version: 1\nroot_name: \"app\"\nroot_version: \" -0.1.0 \"\npackages:\n  - name: \"pkg\"\n    version: \"0.1.0\"\n    dir_name: \"pkg\"\n    sha256: \"{sha_ok}\"\n    mcu_ready: true\n"
            ),
            format!(
                "schema_version: 1\nroot_name: \"app\"\nroot_version: \"0.1.0\"\npackages:\n  - name: \" -pkg \"\n    version: \"0.1.0\"\n    dir_name: \"pkg\"\n    sha256: \"{sha_ok}\"\n    mcu_ready: true\n"
            ),
            format!(
                "schema_version: 1\nroot_name: \"app\"\nroot_version: \"0.1.0\"\npackages:\n  - name: \"pkg\"\n    version: \" -0.1.0 \"\n    dir_name: \"pkg\"\n    sha256: \"{sha_ok}\"\n    mcu_ready: true\n"
            ),
            format!(
                "schema_version: 1\nroot_name: \"app\"\nroot_version: \"0.1.0\"\npackages:\n  - name: \"pkg\"\n    version: \"0.1.0\"\n    dir_name: \" pkg \"\n    sha256: \"{sha_ok}\"\n    mcu_ready: true\n"
            ),
        ] {
            assert!(
                parse_depot_index(&bad).is_err(),
                "expected rejection for padded depot index:\n{bad}"
            );
        }

        let missing_dir = Path::new("/nonexistent-shulni-wave63-bundle-dir");
        for (name, version) in [(" -pkg ", "0.1.0"), ("pkg", " 0.1.0 ")] {
            assert!(
                compute_materialized_bundle_sha256(missing_dir, name, version, "src/main.sn", true)
                    .is_err(),
                "expected rejection for name={name:?} version={version:?}"
            );
        }
    }

    #[test]
    fn parse_c11_toolchain_pins_resets_target_on_rejected_entries_and_blank_sha() {
        let sha_ok = "a".repeat(64);
        let sha_bad = "b".repeat(64);
        let yaml = format!(
            "# comment\n\
             - target: \"aarch64-macos\"\n\
             - target: \"bad\u{202E}linux\"\n\
               sha256: \"{sha_bad}\"\n\
             - target: \"aarch64-macos\"\n\
             - name: \"other\"\n\
               sha256: \"{sha_bad}\"\n\
             - target: \"aarch64-macos\"\n\
               sha256: \"   \"\n\
             - target: \"aarch64-macos\"\n\
               sha256: \" {sha_ok} \"\n\
             - target: \"aarch64-macos\"\n\
               sha256: \"bad\" \"x\"\n\
               sha256: \"{sha_bad}\"\n\
             - target: \"x86_64-linux\"\n\
               sha256: \"{sha_ok}\"\n"
        );
        assert_eq!(
            parse_c11_toolchain_pins(&yaml),
            vec![("x86_64-linux".to_owned(), sha_ok)]
        );
    }

    #[test]
    fn depot_index_and_lock_reject_malformed_quotes_and_escapes() {
        let sha_ok = "a".repeat(64);
        let valid_quoted = format!(
            "schema_version: 1\nroot_name: \"app\"\nroot_version: \"0.1.0\"\npackages:\n  - name: \"pkg\"\n    version: \"0.1.0\"\n    dir_name: \"pkg\"\n    sha256: \"{sha_ok}\"\n    mcu_ready: true\n"
        );
        let valid_unquoted = format!(
            "schema_version: 1\nroot_name: app\nroot_version: 0.1.0\npackages:\n  - name: pkg\n    version: 0.1.0\n    dir_name: pkg\n    sha256: {sha_ok}\n    mcu_ready: true\n"
        );
        assert!(parse_depot_index(&valid_quoted).is_ok());
        assert!(parse_depot_index(&valid_unquoted).is_ok());

        for bad_val in ["\"app", "app\"", "\"app\" \"extra\"", "\"app\\\\x\""] {
            for bad_yaml in [
                format!(
                    "schema_version: 1\nroot_name: {bad_val}\nroot_version: \"0.1.0\"\npackages:\n  - name: \"pkg\"\n    version: \"0.1.0\"\n    dir_name: \"pkg\"\n    sha256: \"{sha_ok}\"\n    mcu_ready: true\n"
                ),
                format!(
                    "schema_version: 1\nroot_name: \"app\"\nroot_version: {bad_val}\npackages:\n  - name: \"pkg\"\n    version: \"0.1.0\"\n    dir_name: \"pkg\"\n    sha256: \"{sha_ok}\"\n    mcu_ready: true\n"
                ),
                format!(
                    "schema_version: 1\nroot_name: \"app\"\nroot_version: \"0.1.0\"\npackages:\n  - name: {bad_val}\n    version: \"0.1.0\"\n    dir_name: \"pkg\"\n    sha256: \"{sha_ok}\"\n    mcu_ready: true\n"
                ),
                format!(
                    "schema_version: 1\nroot_name: \"app\"\nroot_version: \"0.1.0\"\npackages:\n  - name: \"pkg\"\n    version: {bad_val}\n    dir_name: \"pkg\"\n    sha256: \"{sha_ok}\"\n    mcu_ready: true\n"
                ),
                format!(
                    "schema_version: 1\nroot_name: \"app\"\nroot_version: \"0.1.0\"\npackages:\n  - name: \"pkg\"\n    version: \"0.1.0\"\n    dir_name: {bad_val}\n    sha256: \"{sha_ok}\"\n    mcu_ready: true\n"
                ),
                format!(
                    "schema_version: 1\nroot_name: \"app\"\nroot_version: \"0.1.0\"\npackages:\n  - name: \"pkg\"\n    version: \"0.1.0\"\n    dir_name: \"pkg\"\n    sha256: {bad_val}\n    mcu_ready: true\n"
                ),
            ] {
                assert!(
                    parse_depot_index(&bad_yaml).is_err(),
                    "expected parse_depot_index rejection for {bad_val:?}:\n{bad_yaml}"
                );
            }
        }
    }
}
