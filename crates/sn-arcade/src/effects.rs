//! Shulni 6-title 3-lane, 4-wave procedural 3D WebGL2 arcade engine.

use crate::math::{Mat4, SplitMix64, Vec3, format_utc_day};
use crate::protocol::{
    AudioCue, CmdOp, GAME_ID_ARENA, GAME_ID_CAS, GAME_ID_EFFECTS, GAME_ID_FFI, GAME_ID_PQC,
    GAME_ID_SECRETS, HDR_FLAG_FOCUS, HDR_FLAG_GAME_OVER, HDR_FLAG_PRESET_ACTIVE,
    HDR_FLAG_REDUCED_MOTION, HDR_FLAG_VEIL_ACTIVE, HDR_FLAG_VICTORY, HDR_FLAG_XRAY, IN_ALLOW,
    IN_CAP, IN_DENY, IN_DISMISS, IN_FOCUS, IN_LEFT, IN_RIGHT, IN_XRAY, InputState, MeshId,
    OPT_CVD_SAFE, OPT_HIGH_CONTRAST, OPT_REDUCED_MOTION, OPT_RESTART, push_f32,
};

/// Selectable Shulni arcade title sharing the WebGL2 engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GameKind {
    Effects,
    Arena,
    Secrets,
    Cas,
    Ffi,
    Pqc,
}

/// Declarative per-title metadata, copy, and palette table.
pub struct TitleSpec {
    pub id: u32,
    pub tag: &'static str,
    pub url: &'static str,
    pub default_rule: &'static str,
    pub start_caption: &'static str,
    pub captions: [&'static str; 6],
    pub presets: [&'static str; 3],
    pub grades: [&'static str; 6],
    pub penalty_caption: &'static str,
    pub wrong_caption: &'static str,
    pub wave2_caption: &'static str,
    pub veil_caption: &'static str,
    pub veil_clear_caption: &'static str,
    pub wave4_caption: &'static str,
    pub mutate_caption: &'static str,
    pub win_caption: &'static str,
    pub lose_caption: &'static str,
    pub breach_caption: &'static str,
    pub bg_rgb: [f32; 3],
    pub bg_focus_rgb: [f32; 3],
    pub arch_rgba: [f32; 4],
    pub shield_rgba: [f32; 4],
    pub speed_mul: f32,
    pub drift_amp: f32,
    pub burst_chance: u8,
    pub rewind_on_hit: bool,
    pub gate_pulse_hz: f32,
}

pub const SPEC_EFFECTS: TitleSpec = TitleSpec {
    id: GAME_ID_EFFECTS,
    tag: "EFFECT:BREAKER",
    url: "https://shulni.dev/learn/effects/",
    default_rule: "fn eval_row(ev) ! {Io} => sn.check(ev)",
    start_caption: "Wave 1: Focus active. Press F/1 to DENY undeclared ! {Io} leak.",
    captions: [
        "ALLOW: pure ! {} call holds zero side effects.",
        "DENY (SN-IR-01): undeclared ! {Io, Task, BlockFfi} blocked.",
        "DENY (RP2350): unbounded heap ! {Alloc} blocked.",
        "DENY (SN-INV-01): affine Secret<T> double-use blocked.",
        "CAP: validated ! {PqcKem, PqcSign} lease capped.",
        "CAP (SP 800-90B): RCT/APT entropy drift quarantined.",
    ],
    presets: [
        "fn guard_alloc(sz: U32) ! {} => deny(sz > 262144)",
        "fn guard_secret(s: Secret) ! {} => deny(s.uses > 1)",
        "fn guard_pqc(ev) ! {Entropy} => cap(rct_ok && apt_ok)",
    ],
    grades: [
        "S+ EFFECT SOVEREIGN",
        "S ARENA WARDEN",
        "A ROW KEEPER",
        "B CONTAINED",
        "C WATCHLIST",
        "D BREACHED",
    ],
    penalty_caption: "Penalty: denied pure ! {} call (-100).",
    wrong_caption: "Wrong verdict! Check silhouette and effect row.",
    wave2_caption: "Wave 2: RP2350 lexical arena floor active (<= 256 KiB SRAM).",
    veil_caption: "Wave 3: RCT/APT entropy drift veil! Press X or Dismiss Veil.",
    veil_clear_caption: "SP 800-90B monitor cleared RCT/APT drift veil.",
    wave4_caption: "Wave 4: Choose a verified .sn edit-CAS lease preset.",
    mutate_caption: "RP2350 alert: heap ! {Alloc} spike approaching 256 KiB floor!",
    win_caption: "Forge sealed! Copy your daily Shulni Rank Summary.",
    lose_caption: "Arena breached. Press Ignite Forge to retry daily seed.",
    breach_caption: "Breach! Effect violation bypassed the Shulni gate.",
    bg_rgb: [0.031, 0.141, 0.102],
    bg_focus_rgb: [0.059, 0.184, 0.137],
    arch_rgba: [0.090, 0.239, 0.184, 1.0],
    shield_rgba: [0.063, 0.725, 0.506, 1.0],
    speed_mul: 1.00,
    drift_amp: 0.00,
    burst_chance: 1,
    rewind_on_hit: false,
    gate_pulse_hz: 2.0,
};

pub const SPEC_ARENA: TitleSpec = TitleSpec {
    id: GAME_ID_ARENA,
    tag: "ARENA:FLOOR",
    url: "https://shulni.dev/learn/arena/",
    default_rule: "arena.check(sz) ! {} => sram <= 256_KiB",
    start_caption: "Wave 1: Focus active. Press F/1 to REJECT heap alloc on RP2350.",
    captions: [
        "PACK: bounded ArenaSlice fit inside lexical FrameArena.",
        "REJECT: escaping ArenaSlice rejected at region exit.",
        "REJECT (RP2350): heap ! {Alloc} breached 256 KiB SRAM floor.",
        "REJECT (SN-IR-02): recursive stack growth blocked on no-MMU target.",
        "RECLAIM: O(1) frame bump-pointer reset cleared scratch slab.",
        "RECLAIM: high-watermark warning triggered region reclaim.",
    ],
    presets: [
        "arena.seal() ! {} => deny(slice.escape)",
        "arena.no_heap() ! {} => deny(global_malloc)",
        "arena.reclaim() ! {} => reset(frame_end)",
    ],
    grades: [
        "S+ ARENA ARCHITECT",
        "S SRAM WARDEN",
        "A REGION KEEPER",
        "B PACKED",
        "C FRAGMENTED",
        "D EXHAUSTED",
    ],
    penalty_caption: "Penalty: rejected valid FrameArena slice (-100).",
    wrong_caption: "Wrong action! Check silhouette and SRAM floor rule.",
    wave2_caption: "Wave 2: Mixed RP2350 FrameArena packing active.",
    veil_caption: "Wave 3: SRAM ceiling pressure veil! Press X or Dismiss Veil.",
    veil_clear_caption: "O(1) FrameArena reclaim restored SRAM headroom.",
    wave4_caption: "Wave 4: Choose a FrameArena floor preset to seal memory.",
    mutate_caption: "SRAM alert: slice request mutated toward 256 KiB ceiling!",
    win_caption: "Arena sealed! Copy your daily SRAM Rank Summary.",
    lose_caption: "SRAM exhausted. Press Ignite Arena to retry.",
    breach_caption: "Overflow! Unbounded allocation breached RP2350 floor.",
    bg_rgb: [0.024, 0.125, 0.086],
    bg_focus_rgb: [0.047, 0.165, 0.118],
    arch_rgba: [0.075, 0.220, 0.161, 1.0],
    shield_rgba: [0.204, 0.827, 0.600, 1.0],
    speed_mul: 0.92,
    drift_amp: 0.06,
    burst_chance: 4,
    rewind_on_hit: false,
    gate_pulse_hz: 1.5,
};

pub const SPEC_SECRETS: TitleSpec = TitleSpec {
    id: GAME_ID_SECRETS,
    tag: "SECRET:OPAQUE",
    url: "https://shulni.dev/learn/secrets/",
    default_rule: "sec.guard(s) ! {} => ct_eq && zeroize && !c11_crypto",
    start_caption: "Wave 1: Focus active. Press F/1 to block non-CT Secret compare.",
    captions: [
        "CT-EQ: constant-time compare preserved zero timing leak.",
        "ZEROIZE (SN-INV-01): affine Secret<T> cleared on drop.",
        "ZEROIZE (C11_NO_CRYPTO): raw C11 crypto leaf blocked.",
        "ZEROIZE (SN-INV-01): double-use Secret handle rejected.",
        "SEAL: PQC KEM handle rotated inside opaque vault.",
        "SEAL: entropy drift quarantined before key derivation.",
    ],
    presets: [
        "sec.ct_eq() ! {} => deny(raw_eq_branch)",
        "sec.no_c11() ! {} => deny(c11_crypto_leaf)",
        "sec.zeroize() ! {} => scrub(secret_on_drop)",
    ],
    grades: [
        "S+ CRYPTO WARDEN",
        "S OPAQUE SENTINEL",
        "A KEY KEEPER",
        "B SEALED",
        "C EXPOSED",
        "D LEAKED",
    ],
    penalty_caption: "Penalty: dropped valid constant-time compare (-100).",
    wrong_caption: "Wrong action! Check silhouette and SN-INV-01 rule.",
    wave2_caption: "Wave 2: Mixed affine Secret<T> triage active.",
    veil_caption: "Wave 3: Timing side-channel veil! Press X or Dismiss Veil.",
    veil_clear_caption: "Constant-time barrier cleared timing side-channel veil.",
    wave4_caption: "Wave 4: Choose a Secret<T> invariant preset.",
    mutate_caption: "C11_NO_CRYPTO alert: leaf attempted raw crypto in ISO C11!",
    win_caption: "Vault opaque! Copy your daily Crypto Rank Summary.",
    lose_caption: "Secret leaked. Press Ignite Vault to retry.",
    breach_caption: "Leak! Secret handle bypassed SN-INV-01 guard.",
    bg_rgb: [0.020, 0.118, 0.106],
    bg_focus_rgb: [0.039, 0.161, 0.145],
    arch_rgba: [0.071, 0.224, 0.204, 1.0],
    shield_rgba: [0.369, 0.918, 0.831, 1.0],
    speed_mul: 1.12,
    drift_amp: 0.22,
    burst_chance: 2,
    rewind_on_hit: false,
    gate_pulse_hz: 2.8,
};

pub const SPEC_CAS: TitleSpec = TitleSpec {
    id: GAME_ID_CAS,
    tag: "CAS:LEASE",
    url: "https://shulni.dev/learn/cas/",
    default_rule: "cas.lease(h) ! {} => epoch_match && k_inv_12",
    start_caption: "Wave 1: Focus active. Press F/1 to ROLLBACK stale @fn:k lease.",
    captions: [
        "APPLY: matching @fn:k epoch committed cleanly.",
        "ROLLBACK (exit 2): stale edit-CAS handle rejected fail-closed.",
        "ROLLBACK (K-INV-12): unsalted source map leak scrubbed.",
        "ROLLBACK: mismatched effect sig_hash blocked before emit.",
        "RELEASE: lease epoch incremented atomically on handoff.",
        "RELEASE: sorted effect signature hash pinned deterministically.",
    ],
    presets: [
        "cas.epoch() ! {} => deny(handle.stale)",
        "cas.scrub() ! {} => strip(source_map)",
        "cas.sort() ! {} => hash(sorted_effects)",
    ],
    grades: [
        "S+ SIDECAR KEEPER",
        "S LEASE WARDEN",
        "A EPOCH GUARD",
        "B SYNCHRONIZED",
        "C DRIFTED",
        "D STALE",
    ],
    penalty_caption: "Penalty: rolled back valid @fn:k lease (-100).",
    wrong_caption: "Wrong action! Check silhouette and edit-CAS rule.",
    wave2_caption: "Wave 2: Mixed edit-CAS sidecar lease triage active.",
    veil_caption: "Wave 3: Stale epoch drift veil (exit 2)! Press X or Dismiss Veil.",
    veil_clear_caption: "edit-CAS epoch check restored sidecar parity.",
    wave4_caption: "Wave 4: Choose an edit-CAS lease preset.",
    mutate_caption: "Exit 2 alert: @fn:k handle went stale mid-flight!",
    win_caption: "Sidecar locked! Copy your daily edit-CAS Rank Summary.",
    lose_caption: "Sidecar stale. Press Ignite Sidecar to retry.",
    breach_caption: "Stale write! Unchecked @fn:k bypassed edit-CAS guard.",
    bg_rgb: [0.027, 0.129, 0.114],
    bg_focus_rgb: [0.051, 0.173, 0.153],
    arch_rgba: [0.082, 0.231, 0.204, 1.0],
    shield_rgba: [0.431, 0.906, 0.718, 1.0],
    speed_mul: 1.04,
    drift_amp: 0.14,
    burst_chance: 2,
    rewind_on_hit: true,
    gate_pulse_hz: 2.2,
};

pub const SPEC_FFI: TitleSpec = TitleSpec {
    id: GAME_ID_FFI,
    tag: "C11:STRICT",
    url: "https://shulni.dev/learn/ffi/",
    default_rule: "emit.c11(ir) ! {} => pedantic && zero_ub",
    start_caption: "Wave 1: Focus active. Press F/1 to BLOCK signed overflow UB.",
    captions: [
        "EMIT: strict -std=c11 -pedantic-errors -Werror unit clean.",
        "DENY: signed integer overflow UB rejected before emit.",
        "DENY: implicit pointer-cast truncation blocked by ABI gate.",
        "CAP: unchecked C FFI leaf isolated behind explicit unsafe seam.",
        "ALLOW: -ffp-contract=off preserves deterministic float parity.",
        "DENY: setjmp/longjmp non-local jump forbidden in Track B.",
    ],
    presets: [
        "c11.strict() ! {} => flags(-pedantic-errors)",
        "c11.no_ub() ! {} => deny(signed_overflow)",
        "c11.abi() ! {} => diff(generated_h, golden_h)",
    ],
    grades: [
        "S+ C11 ARCHITECT",
        "S STRICT WARDEN",
        "A ABI KEEPER",
        "B CONFORMANT",
        "C DRIFTING",
        "D UNDEFINED",
    ],
    penalty_caption: "Penalty: blocked valid strict ISO C11 unit (-100).",
    wrong_caption: "Wrong action! Check silhouette and C11 rule.",
    wave2_caption: "Wave 2: Mixed ISO C11 and ABI parity triage active.",
    veil_caption: "Wave 3: ABI header drift veil! Press X or Dismiss Veil.",
    veil_clear_caption: "Golden C11 ABI header parity verified.",
    wave4_caption: "Wave 4: Choose a strict ISO C11 preset to seal emit.",
    mutate_caption: "UB alert: emit mutated with implicit FMA contraction!",
    win_caption: "C11 emit sealed! Copy your daily C11 Rank Summary.",
    lose_caption: "Undefined behavior leaked. Press Ignite C11 Gate to retry.",
    breach_caption: "UB leak! Unchecked C11 op bypassed pedantic gate.",
    bg_rgb: [0.06, 0.05, 0.04],
    bg_focus_rgb: [0.10, 0.08, 0.06],
    arch_rgba: [0.18, 0.13, 0.09, 1.0],
    shield_rgba: [0.96, 0.62, 0.04, 1.0],
    speed_mul: 1.14,
    drift_amp: 0.18,
    burst_chance: 3,
    rewind_on_hit: false,
    gate_pulse_hz: 2.5,
};

pub const SPEC_PQC: TitleSpec = TitleSpec {
    id: GAME_ID_PQC,
    tag: "PQC:XWING",
    url: "https://shulni.dev/learn/pqc/",
    default_rule: "pqc.xwing(k) ! {} => fips202 && ct_decap",
    start_caption: "Wave 1: Focus active. Press F/1 to BLOCK classical-only downgrade.",
    captions: [
        "ALLOW: no_std FIPS 202 SHA3-256 / SHAKE256 sponge verified.",
        "DENY: classical-only key exchange downgrade rejected.",
        "DENY: variable-time branch inside ML-KEM decap blocked.",
        "CAP: X-Wing hybrid combines ML-KEM-768 and X25519 cleanly.",
        "ALLOW: domain-separated combiner label pinned at compile time.",
        "DENY: heap allocation inside no_std PQC primitive blocked.",
    ],
    presets: [
        "pqc.hybrid() ! {} => require(mlkem && x25519)",
        "pqc.ct() ! {} => deny(branch_on_secret)",
        "pqc.nostd() ! {} => deny(heap_alloc)",
    ],
    grades: [
        "S+ QUANTUM WARDEN",
        "S XWING SENTINEL",
        "A SPONGE KEEPER",
        "B HYBRIDIZED",
        "C CLASSICAL",
        "D DOWNGRADED",
    ],
    penalty_caption: "Penalty: blocked valid FIPS 202 SHAKE256 call (-100).",
    wrong_caption: "Wrong action! Check silhouette and PQC rule.",
    wave2_caption: "Wave 2: Mixed FIPS 202 and X-Wing triage active.",
    veil_caption: "Wave 3: Ciphertext malleability veil! Press X or Dismiss Veil.",
    veil_clear_caption: "Implicit-rejection FO transform preserved constant time.",
    wave4_caption: "Wave 4: Choose a PQC X-Wing preset to lock the vault.",
    mutate_caption: "Downgrade alert: handshake dropped ML-KEM ciphertext!",
    win_caption: "X-Wing vault sealed! Copy your daily PQC Rank Summary.",
    lose_caption: "Handshake downgraded. Press Ignite X-Wing Vault to retry.",
    breach_caption: "Downgrade! Unprotected key bypassed X-Wing combiner.",
    bg_rgb: [0.03, 0.06, 0.12],
    bg_focus_rgb: [0.05, 0.09, 0.18],
    arch_rgba: [0.08, 0.14, 0.24, 1.0],
    shield_rgba: [0.22, 0.83, 0.60, 1.0],
    speed_mul: 1.06,
    drift_amp: 0.26,
    burst_chance: 2,
    rewind_on_hit: true,
    gate_pulse_hz: 1.9,
};

impl GameKind {
    pub fn spec(self) -> &'static TitleSpec {
        [
            &SPEC_EFFECTS,
            &SPEC_ARENA,
            &SPEC_SECRETS,
            &SPEC_CAS,
            &SPEC_FFI,
            &SPEC_PQC,
        ][self as usize]
    }

    pub fn id(self) -> u32 {
        self.spec().id
    }

    pub fn from_id(v: u32) -> Option<Self> {
        [
            Self::Effects,
            Self::Arena,
            Self::Secrets,
            Self::Cas,
            Self::Ffi,
            Self::Pqc,
        ]
        .get(v.checked_sub(1)? as usize)
        .copied()
    }
}

const LANE_X: [f32; 3] = [-2.3, 0.0, 2.3];
const GOLD: [f32; 4] = [1.0, 0.88, 0.25, 1.0];
const RED: [f32; 4] = [0.98, 0.24, 0.20, 1.0];
const CYAN: [f32; 4] = [0.22, 0.74, 0.97, 1.0];
const GREEN: [f32; 4] = [0.29, 0.87, 0.50, 1.0];
const SPAWN_Z: f32 = -32.0;
const INTERCEPT_Z: f32 = -2.2;
const BREACH_Z: f32 = 1.6;
const MAX_FLASH_HZ: f32 = 3.0;
const MIN_FLASH_INTERVAL_S: f32 = 1.0 / MAX_FLASH_HZ;

/// Six payload classes grounded in `design/arcade.md` and `crates/sn-site/drills/effects.yaml`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PayloadKind {
    PureCall,
    UndeclaredEffect,
    Rp2350HeapAlloc,
    AffineSecretReuse,
    PqcCapRequest,
    EntropyDrift,
}

/// Required gate action for each payload.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Allow,
    Deny,
    Cap,
}

impl PayloadKind {
    pub fn expected_action(self) -> Action {
        use Action as A;
        [A::Allow, A::Deny, A::Deny, A::Deny, A::Cap, A::Cap][self as usize]
    }

    pub fn mesh(self) -> MeshId {
        match self {
            Self::PureCall => MeshId::HexPrism,
            Self::UndeclaredEffect | Self::Rp2350HeapAlloc | Self::EntropyDrift => {
                MeshId::SpikedOctahedron
            }
            Self::AffineSecretReuse | Self::PqcCapRequest => MeshId::DoubleTorus,
        }
    }

    pub fn points(self) -> i32 {
        [100, 200, 300, 300, 250, 250][self as usize]
    }

    pub fn miss_damage(self) -> i32 {
        [0, 25, 30, 25, 20, 25][self as usize]
    }

    pub fn sram_delta_kib(self) -> i32 {
        [0, 12, 36, 8, 8, 8][self as usize]
    }

    pub fn caption(self) -> &'static str {
        self.caption_for(GameKind::Effects)
    }

    pub fn caption_for(self, kind: GameKind) -> &'static str {
        kind.spec().captions[self as usize]
    }

    pub fn color(self, cvd: bool, hc: bool) -> [f32; 4] {
        if hc || cvd {
            return match self {
                Self::PureCall => [0.22, 0.74, 0.97, 1.0],
                Self::UndeclaredEffect | Self::Rp2350HeapAlloc | Self::AffineSecretReuse => {
                    [0.97, 0.44, 0.44, 1.0]
                }
                Self::PqcCapRequest => [0.99, 0.90, 0.54, 1.0],
                Self::EntropyDrift => [0.77, 0.71, 0.99, 1.0],
            };
        }
        match self {
            Self::PureCall => [0.22, 0.74, 0.97, 1.0],
            Self::UndeclaredEffect | Self::Rp2350HeapAlloc | Self::AffineSecretReuse => {
                [0.96, 0.31, 0.22, 1.0]
            }
            Self::PqcCapRequest => [0.99, 0.90, 0.54, 1.0],
            Self::EntropyDrift => [0.58, 0.54, 0.98, 1.0],
        }
    }
}

/// Verified Wave-4 `.sn` effect-row lease presets mapped to live Rust gate rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SnPreset {
    DenyUnboundedAlloc = 0,
    EnforceAffineSecret = 1,
    GatePqcEntropy = 2,
}

impl SnPreset {
    pub fn from_u8(v: u8) -> Option<Self> {
        let all = [
            Self::DenyUnboundedAlloc,
            Self::EnforceAffineSecret,
            Self::GatePqcEntropy,
        ];
        all.get(v as usize).copied()
    }

    pub fn snippet(self) -> &'static str {
        self.snippet_for(GameKind::Effects)
    }

    pub fn snippet_for(self, kind: GameKind) -> &'static str {
        kind.spec().presets[self as usize]
    }

    pub fn matches(self, kind: PayloadKind) -> bool {
        match self {
            Self::DenyUnboundedAlloc => kind == PayloadKind::Rp2350HeapAlloc,
            Self::EnforceAffineSecret => kind == PayloadKind::AffineSecretReuse,
            Self::GatePqcEntropy => {
                matches!(kind, PayloadKind::PqcCapRequest | PayloadKind::EntropyDrift)
            }
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Payload {
    pub kind: PayloadKind,
    pub lane: u8,
    pub z: f32,
    pub speed: f32,
    pub mutated: bool,
    pub active: bool,
    pub boss_hp: u8,
}

impl Payload {
    fn new(kind: PayloadKind, lane: u8, z: f32, speed: f32, boss_hp: u8) -> Self {
        Self {
            kind,
            lane,
            z,
            speed,
            mutated: boss_hp > 0,
            active: true,
            boss_hp,
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Shard {
    x: f32,
    y: f32,
    z: f32,
    vx: f32,
    vy: f32,
    vz: f32,
    life: f32,
    color: [f32; 4],
}

/// Grade lookup matching `design/arcade.md` cutoffs.
pub fn score_grade(score: i32) -> &'static str {
    score_grade_for(GameKind::Effects, score)
}

pub fn score_grade_for(kind: GameKind, score: i32) -> &'static str {
    let idx = [9_500, 7_500, 5_500, 3_500, 1_500]
        .iter()
        .position(|&min| score >= min)
        .unwrap_or(5);
    kind.spec().grades[idx]
}

/// Playable 4-title Shulni WebGL2 arcade state machine.
pub struct EffectsGame {
    pub kind: GameKind,
    pub utc_day: u32,
    pub wave: u8,
    pub hp: i32,
    pub score: i32,
    pub focus: i32,
    pub sram_kib: i32,
    pub streak: u32,
    pub player_lane: u8,
    pub xray: bool,
    pub veil_active: bool,
    pub veil_shown: bool,
    pub preset_open: bool,
    pub active_preset: Option<SnPreset>,
    pub game_over: bool,
    pub victory: bool,
    pub cvd_safe: bool,
    pub high_contrast: bool,
    pub reduced_motion: bool,
    pub time_s: f32,
    pub focus_timer: f32,
    pub hitstop_timer: f32,
    pub flash_timer: f32,
    pub flash_cooldown: f32,
    pub ripple: f32,
    pub shield_flash: [f32; 3],
    pub spawn_timer: f32,
    pub wave_cleared_count: u32,
    pub fastest_ms: u32,
    pub perfect_hits: u32,
    pub caption: &'static str,
    rng: SplitMix64,
    pub(crate) shake_timer: f32,
    pub(crate) boss_spawned: bool,
    pub(crate) perfect_timer: f32,
    pub(crate) wave_flash: f32,
    last_hit_lane: u8,
    last_hit_z: f32,
    last_hit_color: [f32; 4],
    cam_x: f32,
    pub(crate) recoil: f32,
    pub(crate) payloads: Vec<Payload>,
    shards: Vec<Shard>,
    last_actions: u8,
}

impl EffectsGame {
    pub fn new(utc_day: u32, opts: u8) -> Self {
        Self::new_for(GameKind::Effects, utc_day, opts)
    }

    pub fn new_for(kind: GameKind, utc_day: u32, opts: u8) -> Self {
        let mut rng = SplitMix64::from_daily_seed(kind.id(), utc_day);
        let first = Payload::new(PayloadKind::UndeclaredEffect, 1, -16.0, 3.4, 0);
        let _ = rng.next_u64();
        Self {
            kind,
            utc_day,
            wave: 1,
            hp: 100,
            score: 0,
            focus: 50,
            sram_kib: 64,
            streak: 0,
            player_lane: 1,
            xray: false,
            veil_active: false,
            veil_shown: false,
            preset_open: false,
            active_preset: None,
            game_over: false,
            victory: false,
            cvd_safe: opts & OPT_CVD_SAFE != 0,
            high_contrast: opts & OPT_HIGH_CONTRAST != 0,
            reduced_motion: opts & OPT_REDUCED_MOTION != 0,
            time_s: 0.0,
            focus_timer: 1.5,
            hitstop_timer: 0.0,
            flash_timer: 0.0,
            flash_cooldown: 0.0,
            ripple: 0.0,
            shield_flash: [0.0; 3],
            spawn_timer: 1.6,
            wave_cleared_count: 0,
            fastest_ms: 999,
            perfect_hits: 0,
            caption: kind.spec().start_caption,
            rng,
            shake_timer: 0.0,
            boss_spawned: false,
            perfect_timer: 0.0,
            wave_flash: 0.0,
            last_hit_lane: 1,
            last_hit_z: INTERCEPT_Z,
            last_hit_color: [0.96, 0.62, 0.04, 1.0],
            cam_x: 0.0,
            recoil: 0.0,
            payloads: vec![first],
            shards: Vec::with_capacity(48),
            last_actions: 0,
        }
    }

    pub fn header_flags(&self) -> u32 {
        [
            (self.xray, HDR_FLAG_XRAY),
            (self.focus_timer > 0.0, HDR_FLAG_FOCUS),
            (self.game_over, HDR_FLAG_GAME_OVER),
            (self.reduced_motion, HDR_FLAG_REDUCED_MOTION),
            (self.veil_active, HDR_FLAG_VEIL_ACTIVE),
            (self.preset_open, HDR_FLAG_PRESET_ACTIVE),
            (self.victory, HDR_FLAG_VICTORY),
        ]
        .into_iter()
        .fold(0, |f, (on, bit)| if on { f | bit } else { f })
    }

    fn trigger_flash(&mut self, amt: f32) {
        if self.reduced_motion || self.flash_cooldown > 0.0 {
            return;
        }
        self.flash_timer = amt.min(0.18);
        self.flash_cooldown = MIN_FLASH_INTERVAL_S;
    }

    fn spawn_shards(&mut self, lane: u8, z: f32, color: [f32; 4]) {
        if self.reduced_motion {
            return;
        }
        let cx = LANE_X[usize::from(lane.min(2))];
        for _ in 0..8 {
            let rx = ((self.rng.next_u32_range(200) as f32) / 100.0) - 1.0;
            let ry = ((self.rng.next_u32_range(160) as f32) / 100.0) + 0.3;
            let rz = ((self.rng.next_u32_range(200) as f32) / 100.0) - 1.0;
            self.shards.push(Shard {
                x: cx,
                y: 0.9,
                z,
                vx: rx * 4.2,
                vy: ry * 3.8,
                vz: rz * 2.5,
                life: 0.55,
                color,
            });
        }
        if self.shards.len() > 48 {
            let extra = self.shards.len() - 48;
            self.shards.drain(0..extra);
        }
    }

    fn target_in_lane(&self, lane: u8) -> Option<usize> {
        self.payloads
            .iter()
            .enumerate()
            .filter(|(_, p)| p.active && p.lane == lane && p.z > INTERCEPT_Z - 14.0)
            .max_by(|(_, a), (_, b)| a.z.total_cmp(&b.z))
            .map(|(i, _)| i)
    }

    fn apply_damage(&mut self, k: PayloadKind, mode: u8, audio: &mut Vec<u8>) {
        let s = self.kind.spec();
        if mode == 2 {
            self.score = (self.score - 100).max(0);
        } else {
            self.hp = (self.hp - k.miss_damage()).max(0);
            self.sram_kib = (self.sram_kib + k.sram_delta_kib()).min(256);
        }
        self.streak = 0;
        if !self.reduced_motion {
            self.shake_timer = 0.14;
        }
        self.trigger_flash(0.18);
        audio.push(if mode == 0 {
            AudioCue::BreachWarn as u8
        } else {
            AudioCue::PenaltyBuzz as u8
        });
        self.caption = [s.breach_caption, s.wrong_caption, s.penalty_caption][mode as usize];
        if self.hp <= 0 {
            self.finish(false);
        }
    }

    pub fn apply_action(&mut self, action: Action, audio: &mut Vec<u8>) {
        if self.game_over || self.veil_active {
            return;
        }
        let lane = self.player_lane;
        self.shield_flash[usize::from(lane.min(2))] = 1.0;
        let Some(idx) = self.target_in_lane(lane) else {
            return;
        };
        let p = self.payloads[idx];
        let correct = p.kind.expected_action() == action;
        let color = p.kind.color(self.cvd_safe, self.high_contrast);
        if correct {
            self.streak = self.streak.saturating_add(1);
            let mult = self.streak.min(4) as i32;
            let focus_bonus = if self.focus_timer > 0.0 { 50 } else { 0 };
            let perfect = (INTERCEPT_Z - 2.2..=INTERCEPT_Z + 0.6).contains(&p.z);
            let clutch = !perfect && p.z > INTERCEPT_Z + 0.6 && p.kind.miss_damage() > 0;
            let pb = if self.perfect_hits >= 2 { 250 } else { 150 };
            let perf_bonus = if perfect { pb } else { 0 };
            self.score +=
                p.kind.points() * mult + focus_bonus + perf_bonus + if clutch { 100 } else { 0 };
            let fb = if perfect {
                10
            } else if clutch {
                15
            } else {
                0
            };
            self.focus = (self.focus + 25 + fb).min(100);
            if self.streak.is_multiple_of(10) {
                self.score += 300;
                self.focus = 100;
                for sl in 0..3u8 {
                    self.spawn_shards(sl, INTERCEPT_Z - 1.5, GOLD);
                }
            }
            self.sram_kib = (self.sram_kib - 4).max(48);
            let react_ms = ((BREACH_Z - p.z).max(0.1) * 45.0) as u32;
            self.fastest_ms = self.fastest_ms.min(react_ms.max(80));
            self.caption = p.kind.caption_for(self.kind);
            self.hitstop_timer = 0.04;
            self.ripple = 0.02;
            self.recoil = 1.0;
            (self.last_hit_lane, self.last_hit_z, self.last_hit_color) = (lane, p.z, color);
            if perfect {
                self.perfect_timer = 0.45;
                self.perfect_hits += 1;
                audio.push(AudioCue::PresetApply as u8);
                self.spawn_shards(lane, p.z, [1.0, 0.92, 0.45, 1.0]);
                if self.streak >= 6 {
                    if self.hp < 100 {
                        self.hp = (self.hp + 5).min(100);
                    }
                    for sf in &mut self.shield_flash {
                        *sf = sf.max(0.45);
                    }
                    for (oi, other) in self.payloads.iter_mut().enumerate() {
                        if oi != idx
                            && other.active
                            && other.boss_hp == 0
                            && other.z > SPAWN_Z + 3.0
                        {
                            other.z = (other.z - 1.4).max(SPAWN_Z);
                        }
                    }
                }
            } else if clutch {
                audio.push(AudioCue::PresetApply as u8);
                self.spawn_shards(lane, p.z, [0.85, 0.96, 1.0, 1.0]);
            }
            if p.boss_hp > 1 {
                self.payloads[idx].boss_hp -= 1;
                if self.payloads[idx].boss_hp == 1 {
                    self.payloads[idx].speed *= 1.25;
                    self.ripple = 0.02;
                    if !self.reduced_motion {
                        self.shake_timer = 0.14;
                    }
                    for bl in 0..3u8 {
                        self.spawn_shards(bl, p.z, GOLD);
                    }
                }
                self.payloads[idx].lane = (p.lane + 1) % 3;
                let nl = usize::from((p.lane + 1) % 3);
                self.shield_flash[nl] = self.shield_flash[nl].max(0.85);
                self.payloads[idx].z = (p.z - 6.5).max(SPAWN_Z);
                self.score += 400;
                self.spawn_shards(lane, p.z, color);
                audio.push(AudioCue::DenySlam as u8);
            } else if p.boss_hp == 1 {
                self.payloads[idx].active = false;
                self.payloads[idx].boss_hp = 0;
                self.score += 1_000;
                self.wave_cleared_count += 2;
                for bl in 0..3u8 {
                    self.spawn_shards(bl, p.z, color);
                }
                audio.push(AudioCue::WaveClear as u8);
                self.advance_wave_if_ready(audio);
            } else {
                self.payloads[idx].active = false;
                self.wave_cleared_count += 1;
                if self.kind.spec().rewind_on_hit {
                    for other in &mut self.payloads {
                        if other.active && other.z > SPAWN_Z + 4.0 {
                            other.z = (other.z - 2.4).max(SPAWN_Z);
                        }
                    }
                }
                self.spawn_shards(lane, p.z, color);
                audio.push(match action {
                    Action::Deny => AudioCue::DenySlam as u8,
                    Action::Allow => AudioCue::AllowLock as u8,
                    Action::Cap => AudioCue::CapStasis as u8,
                });
                self.advance_wave_if_ready(audio);
            }
            self.trigger_flash(0.16);
        } else {
            self.payloads[idx].active = false;
            let mode = if p.kind == PayloadKind::PureCall {
                2
            } else {
                1
            };
            self.apply_damage(p.kind, mode, audio);
        }
    }

    fn advance_wave_if_ready(&mut self, audio: &mut Vec<u8>) {
        let next = match (self.wave, self.wave_cleared_count) {
            (1, 2..) => Some(2),
            (2, 7..) => Some(3),
            (3, 13..) => Some(4),
            (4, 20..) => {
                self.finish(true);
                audio.push(AudioCue::WaveClear as u8);
                None
            }
            _ => None,
        };
        if let Some(w) = next {
            self.wave = w;
            self.focus = (self.focus + 25).min(100);
            if self.streak >= 4 && self.hp < 100 {
                self.hp = (self.hp + 10).min(100);
            }
            audio.push(AudioCue::WaveClear as u8);
            self.wave_flash = 1.0;
            self.ripple = 0.02;
            for wl in 0..3u8 {
                self.spawn_shards(wl, INTERCEPT_Z - 2.0, GOLD);
            }
            self.trigger_flash(0.14);
            if w == 3 && !self.veil_shown {
                self.veil_shown = true;
                self.veil_active = true;
                self.caption = self.kind.spec().veil_caption;
            } else if w == 4 {
                self.preset_open = true;
                self.caption = self.kind.spec().wave4_caption;
            } else {
                self.caption = self.kind.spec().wave2_caption;
            }
        }
    }

    pub fn apply_preset(&mut self, preset: SnPreset, audio: &mut Vec<u8>) {
        if self.game_over || self.active_preset.is_some() {
            return;
        }
        self.active_preset = Some(preset);
        self.preset_open = false;
        self.score += 350;
        self.caption = preset.snippet_for(self.kind);
        audio.push(AudioCue::PresetApply as u8);
        let mut cleared = 0u32;
        for p in &mut self.payloads {
            if p.active && p.boss_hp == 0 && preset.matches(p.kind) {
                p.active = false;
                cleared += 1;
            }
        }
        self.wave_cleared_count += cleared;
        self.advance_wave_if_ready(audio);
    }

    fn finish(&mut self, won: bool) {
        self.game_over = true;
        self.victory = won;
        if won {
            self.score += self.hp * 10 + if self.hp == 100 { 500 } else { 0 };
            self.ripple = 0.02;
            for lane in 0..3u8 {
                self.spawn_shards(lane, INTERCEPT_Z - 3.0, GOLD);
            }
            self.caption = self.kind.spec().win_caption;
        } else {
            self.caption = self.kind.spec().lose_caption;
        }
    }

    fn spawn_wave_payload(&mut self) {
        if self.wave == 4 && !self.boss_spawned {
            self.boss_spawned = true;
            let speed = 3.4 * self.kind.spec().speed_mul;
            self.payloads.push(Payload::new(
                PayloadKind::Rp2350HeapAlloc,
                1,
                SPAWN_Z,
                speed,
                3,
            ));
            return;
        }
        use PayloadKind as P;
        const K: [P; 6] = [
            P::PureCall,
            P::UndeclaredEffect,
            P::Rp2350HeapAlloc,
            P::PqcCapRequest,
            P::AffineSecretReuse,
            P::EntropyDrift,
        ];
        let lane = self.rng.next_u32_range(3) as u8;
        let roll = self.rng.next_u32_range(6) as usize;
        let kind = K[match self.wave {
            1 => 1,
            2 => [0, 1, 2][roll % 3],
            3 => [0, 1, 3, 4, 5, 2][roll],
            _ => [2, 1, 4, 0, 5, 3][roll],
        }];
        let speed = (4.2 + f32::from(self.wave) * 1.15) * self.kind.spec().speed_mul;
        self.payloads
            .push(Payload::new(kind, lane, SPAWN_Z, speed, 0));
        if self.wave >= 2
            && self.payloads.iter().filter(|p| p.active).count() < 4
            && self.rng.next_u32_range(8) < u32::from(self.kind.spec().burst_chance)
        {
            self.payloads
                .push(Payload::new(kind, (lane + 1) % 3, SPAWN_Z - 4.5, speed, 0));
        }
    }

    pub fn tick(&mut self, dt_s: f32, input: InputState, audio: &mut Vec<u8>) {
        let dt_s = if dt_s.is_finite() && dt_s > 0.0 {
            dt_s
        } else {
            0.0
        };
        self.cvd_safe = input.options & OPT_CVD_SAFE != 0;
        self.high_contrast = input.options & OPT_HIGH_CONTRAST != 0;
        self.reduced_motion = input.options & OPT_REDUCED_MOTION != 0;
        if input.options & OPT_RESTART != 0 {
            *self = Self::new_for(self.kind, self.utc_day, input.options);
            return;
        }
        let rising = input.actions & !self.last_actions;
        self.last_actions = input.actions;
        if rising & IN_XRAY != 0 {
            if self.veil_active {
                self.veil_active = false;
                self.caption = self.kind.spec().veil_clear_caption;
            } else {
                self.xray = !self.xray;
            }
        }
        if rising & IN_DISMISS != 0 {
            self.veil_active = false;
            self.xray = false;
        }
        if let Some(p) = SnPreset::from_u8(input.preset_choice) {
            self.apply_preset(p, audio);
        }
        if input.lane_click <= 2 {
            self.player_lane = input.lane_click;
        }
        if rising & IN_LEFT != 0 {
            self.player_lane = self.player_lane.saturating_sub(1);
        }
        if rising & IN_RIGHT != 0 {
            self.player_lane = (self.player_lane + 1).min(2);
        }
        if rising & IN_FOCUS != 0 && self.focus >= 50 && self.focus_timer <= 0.0 && !self.game_over
        {
            self.focus -= 50;
            self.focus_timer = 2.5;
            self.ripple = 0.02;
            self.shield_flash[usize::from(self.player_lane.min(2))] = 1.0;
            for p in &mut self.payloads {
                if p.active && p.boss_hp == 0 && p.lane == self.player_lane && p.z > SPAWN_Z + 2.0 {
                    p.z = (p.z - 1.5).max(SPAWN_Z);
                }
            }
            audio.push(AudioCue::FocusEnter as u8);
        }
        if rising & IN_DENY != 0 {
            self.apply_action(Action::Deny, audio);
        } else if rising & IN_ALLOW != 0 {
            self.apply_action(Action::Allow, audio);
        } else if rising & IN_CAP != 0 {
            self.apply_action(Action::Cap, audio);
        }

        if self.hitstop_timer > 0.0 {
            self.hitstop_timer = (self.hitstop_timer - dt_s).max(0.0);
            return;
        }
        let target_cx = LANE_X[usize::from(self.player_lane.min(2))] * 0.30;
        self.cam_x += (target_cx - self.cam_x) * (dt_s * 12.0).min(1.0);
        self.shake_timer = (self.shake_timer - dt_s).max(0.0);
        self.perfect_timer = (self.perfect_timer - dt_s).max(0.0);
        self.wave_flash = (self.wave_flash - dt_s * 1.6).max(0.0);
        self.recoil = (self.recoil - dt_s * 6.0).max(0.0);
        self.flash_timer = (self.flash_timer - dt_s).max(0.0);
        self.flash_cooldown = (self.flash_cooldown - dt_s).max(0.0);
        if self.ripple > 0.0 {
            let nr = self.ripple + dt_s * 1.9;
            self.ripple = if nr >= 1.0 { 0.0 } else { nr };
        }
        for sf in &mut self.shield_flash {
            *sf = (*sf - dt_s * 3.0).max(0.0);
        }
        let scale = if self.focus_timer > 0.0 {
            self.focus_timer = (self.focus_timer - dt_s).max(0.0);
            0.35
        } else {
            1.0
        };
        let eff_dt = dt_s * scale;
        self.time_s += eff_dt;
        for sh in &mut self.shards {
            sh.x += sh.vx * eff_dt;
            sh.y += sh.vy * eff_dt;
            sh.z += sh.vz * eff_dt;
            sh.vy -= 9.5 * eff_dt;
            sh.life -= dt_s;
        }
        self.shards.retain(|s| s.life > 0.0);
        if self.game_over || self.xray || self.veil_active {
            return;
        }

        self.spawn_timer -= eff_dt;
        if self.spawn_timer <= 0.0 && self.payloads.iter().filter(|p| p.active).count() < 5 {
            self.spawn_wave_payload();
            self.spawn_timer = (2.2 - f32::from(self.wave) * 0.3).max(0.85);
        }

        let preset = self.active_preset;
        for i in 0..self.payloads.len() {
            if !self.payloads[i].active {
                continue;
            }
            self.payloads[i].z += self.payloads[i].speed * eff_dt;
            if self.payloads[i].kind == PayloadKind::Rp2350HeapAlloc
                && !self.payloads[i].mutated
                && self.payloads[i].z > -15.0
            {
                self.payloads[i].mutated = true;
                self.caption = self.kind.spec().mutate_caption;
            }
            if let Some(pr) = preset
                && self.payloads[i].boss_hp == 0
                && pr.matches(self.payloads[i].kind)
                && self.payloads[i].z > INTERCEPT_Z - 4.0
            {
                let p = self.payloads[i];
                let col = p.kind.color(self.cvd_safe, self.high_contrast);
                self.payloads[i].active = false;
                self.score += p.kind.points();
                self.wave_cleared_count += 1;
                self.spawn_shards(p.lane, p.z, col);
                self.shield_flash[usize::from(p.lane.min(2))] = 0.85;
                self.recoil = 0.7;
                self.ripple = 0.02;
                (self.last_hit_lane, self.last_hit_z, self.last_hit_color) = (p.lane, p.z, col);
                audio.push(AudioCue::DenySlam as u8);
                continue;
            }
            if self.payloads[i].z >= BREACH_Z {
                let kind = self.payloads[i].kind;
                self.payloads[i].active = false;
                if kind == PayloadKind::PureCall {
                    self.score += 50;
                } else {
                    self.apply_damage(kind, 0, audio);
                }
            }
        }
        self.payloads.retain(|p| p.active);
        self.advance_wave_if_ready(audio);
    }

    pub fn emit_draw_commands(&self, out: &mut Vec<u8>, aspect: f32) -> u32 {
        let aspect = if aspect.is_finite() && aspect > 0.0 {
            aspect
        } else {
            1.0
        };
        let mut draws = 0u32;
        let spec = self.kind.spec();
        let bg = if self.xray {
            [0.06f32, 0.04, 0.14]
        } else if self.focus_timer > 0.0 {
            spec.bg_focus_rgb
        } else {
            spec.bg_rgb
        };
        out.push(CmdOp::Clear as u8);
        for c in bg {
            push_f32(out, c);
        }

        let t = self.time_s;
        let boss = self.payloads.iter().find(|p| p.active && p.boss_hp > 0);
        let (boss_on, boss_near) = (boss.is_some(), boss.is_some_and(|p| p.z > -10.0));
        let overdrive = self.streak >= 6;
        let (shx, roll, fov, z_kick, cam_y) = if self.reduced_motion {
            (0.0, 0.0, 0.92, 0.0, 3.6)
        } else {
            let (shx, shy) = if self.shake_timer > 0.0 {
                let amp = self.shake_timer / 0.14;
                ((t * 65.0).sin() * 0.16 * amp, (t * 52.0).cos() * 0.10 * amp)
            } else if boss_near {
                ((t * 48.0).sin() * 0.035, (t * 41.0).cos() * 0.025)
            } else {
                (0.0, 0.0)
            };
            let roll = (LANE_X[usize::from(self.player_lane.min(2))] * 0.30 - self.cam_x) * 0.08;
            let fov = if overdrive { 0.98 } else { 0.92 } + (self.perfect_timer / 0.45) * 0.04;
            let z_kick = -self.recoil * 0.35 - if self.focus_timer > 0.0 { 0.45 } else { 0.0 }
                + self.wave_flash * 0.35;
            let y = 3.6 + shy - if boss_on { 0.18 } else { 0.0 };
            (shx, roll, fov, z_kick, y)
        };
        let (rs, rc) = roll.sin_cos();
        let eye = Vec3::new(self.cam_x + shx, cam_y, 7.6 + z_kick);
        let vp = Mat4::perspective(fov, aspect, 0.2, 80.0).combine(Mat4::look_at(
            eye,
            Vec3::new(0.0, 0.8, -12.0),
            Vec3::new(rs, rc, 0.0),
        ));
        out.push(CmdOp::SetCamera as u8);
        for v in vp.0 {
            push_f32(out, v);
        }
        for v in [eye.x, eye.y, eye.z, self.time_s, self.ripple] {
            push_f32(out, v);
        }

        let mode = if self.xray { 1u8 } else { 0u8 };
        let mut draw = |mesh: MeshId, m: Mat4, col: [f32; 4], mat: [f32; 4]| {
            out.push(CmdOp::DrawMesh as u8);
            out.push(mesh as u8);
            out.push(mode);
            for v in m.0 {
                push_f32(out, v);
            }
            for v in col {
                push_f32(out, v);
            }
            for v in mat {
                push_f32(out, v);
            }
            draws += 1;
        };

        draw(
            MeshId::FloorGrid,
            Mat4::translation(0.0, 0.0, -14.0),
            [0.13, 0.08, 0.16, 1.0],
            [0.25, 0.65, 0.0, 0.0],
        );
        let danger = self.hp <= 30;
        let breached = self.game_over && !self.victory;
        let arch_col = if breached {
            [0.28, 0.06, 0.08, 1.0]
        } else if danger {
            [0.30, 0.09, 0.12, 1.0]
        } else {
            spec.arch_rgba
        };
        let arch_speed = if overdrive {
            2.8
        } else {
            1.4 + f32::from(self.wave.saturating_sub(1)) * 0.35
        };
        let arch_em = if self.xray {
            0.3
        } else {
            (if overdrive || danger { 0.12 } else { 0.05 })
                + (self.time_s * spec.gate_pulse_hz).sin().abs() * 0.08
                + self.wave_flash * 0.45
        };
        for i in 0..5 {
            let z = -34.0 + i as f32 * 8.5 + (self.time_s * arch_speed) % 8.5;
            draw(
                MeshId::ConduitArch,
                Mat4::translation(0.0, 0.0, z),
                arch_col,
                [0.65, 0.35, arch_em, 0.0],
            );
        }
        for rx in [-3.4f32, -1.15, 1.15, 3.4] {
            draw(
                MeshId::GuideRail,
                Mat4::translation(rx, 0.05, -14.0),
                [0.58, 0.54, 0.98, 1.0],
                [0.9, 0.2, 0.18, 0.0],
            );
        }
        let (sp_col, sp_em) = match (self.victory, danger || boss_on, overdrive) {
            (true, _, _) => (GREEN, 0.78),
            (_, true, _) => ([1.0, 0.22, 0.18, 1.0], 0.78),
            (_, _, true) => ([1.0, 0.86, 0.25, 1.0], 0.78),
            _ => (spec.shield_rgba, 0.32 + self.wave_flash * 0.5),
        };
        draw(
            MeshId::GuideRail,
            Mat4::trs([0.0, 4.28, -14.0], [2.4, 1.2, 1.0]),
            sp_col,
            [0.9, 0.15, sp_em, self.flash_timer * 3.0],
        );
        for wi in 0..4u8 {
            let wx = (f32::from(wi) - 1.5) * 0.72;
            let wnum = wi + 1;
            let (wcol, wem) = if wnum < self.wave || self.victory {
                (GREEN, 0.82)
            } else if wnum == self.wave {
                (if boss_on { RED } else { GOLD }, 0.88)
            } else {
                ([0.18, 0.24, 0.34, 1.0], 0.14)
            };
            draw(
                MeshId::HexPrism,
                Mat4::trs([wx, 4.48, INTERCEPT_Z], [0.22, 0.12, 0.22]),
                wcol,
                [0.88, 0.18, wem, self.flash_timer * 3.0],
            );
        }
        if overdrive || danger {
            let c_col = if danger { RED } else { GOLD };
            for cx in [-3.85f32, 3.85] {
                draw(
                    MeshId::GuideRail,
                    Mat4::trs([cx, 2.45, -14.0], [1.6, 1.4, 1.0]),
                    c_col,
                    [0.9, 0.15, 0.82, self.flash_timer * 3.0],
                );
            }
        }
        let hp_f = (self.hp.clamp(0, 100) as f32) / 100.0;
        let foc_f = (self.focus.clamp(0, 100) as f32) / 100.0;
        let hp_col = match (danger, hp_f > 0.6) {
            (true, _) => RED,
            (_, true) => GREEN,
            _ => [0.98, 0.75, 0.14, 1.0],
        };
        let foc_col = match (self.focus_timer > 0.0, self.focus >= 50) {
            (true, _) => CYAN,
            (_, true) => GOLD,
            _ => [0.28, 0.48, 0.68, 1.0],
        };
        let f_em = if self.focus >= 50 { 0.82 } else { 0.42 };
        let h_em = if danger { 0.88 } else { 0.52 };
        for (gx, frac, gcol, em) in [
            (-3.72f32, hp_f, hp_col, h_em),
            (3.72f32, foc_f, foc_col, f_em),
        ] {
            let h = (frac * 1.9).max(0.08);
            draw(
                MeshId::HexPrism,
                Mat4::trs([gx, 0.15 + h * 0.5, -5.5], [0.14, h, 0.14]),
                gcol,
                [0.85, 0.2, em, self.flash_timer * 3.0],
            );
        }
        if self.active_preset.is_some() {
            draw(
                MeshId::DoubleTorus,
                Mat4::trrs([0.0, 3.75, INTERCEPT_Z], t * 2.2, 1.57, [1.35, 1.35, 0.45]),
                GREEN,
                [0.9, 0.14, 0.82, self.flash_timer * 3.0],
            );
        }
        let lock_idx = self.target_in_lane(self.player_lane);
        let lock_perfect = lock_idx
            .is_some_and(|i| (INTERCEPT_Z - 2.2..=INTERCEPT_Z + 0.6).contains(&self.payloads[i].z));
        let mut lane_warn = [0.0f32; 3];
        for p in &self.payloads {
            if p.active && p.kind.miss_damage() > 0 && p.z > -8.5 {
                let li = usize::from(p.lane.min(2));
                lane_warn[li] = lane_warn[li].max(((p.z + 8.5) / 6.3).clamp(0.0, 1.0));
            }
        }
        for (i, &lx) in LANE_X.iter().enumerate() {
            let sel = i == usize::from(self.player_lane.min(2));
            let flash = self.shield_flash[i];
            let warn = lane_warn[i];
            let w_pulse = warn
                * if self.reduced_motion {
                    0.4
                } else {
                    0.45 + 0.45 * (t * 12.0).sin().abs()
                };
            let col = if sel && lock_perfect {
                GOLD
            } else if sel {
                spec.shield_rgba
            } else if warn > 0.25 {
                RED
            } else {
                [0.28, 0.20, 0.36, 1.0]
            };
            let z_off = if sel { self.recoil * 0.22 } else { 0.0 };
            let z = INTERCEPT_Z + z_off;
            let sh_y = match (breached, sel) {
                (true, _) => 0.15,
                (_, true) => 1.0,
                _ => 0.28 + warn * 0.42,
            };
            let sh_em = match (sel, lock_perfect, overdrive) {
                (true, true, _) => 0.85,
                (true, _, true) => 0.58,
                (true, _, _) => 0.38,
                _ => 0.06 + w_pulse * 0.60,
            };
            draw(
                MeshId::ShieldWall,
                Mat4::trs([lx, 0.0, z], [1.0, sh_y, 1.0]),
                col,
                [0.8, 0.25, sh_em, flash.max(w_pulse)],
            );
            if sel {
                draw(
                    MeshId::GuideRail,
                    Mat4::trs([lx, 0.03, -14.0], [2.6, 0.14, 1.0]),
                    col,
                    [0.85, 0.2, if lock_perfect { 0.78 } else { 0.36 }, flash],
                );
                for b in 0..self.streak.min(4) {
                    let bx = lx + (b as f32 - 1.5) * 0.42;
                    let by = 2.15 + (t * 3.2 + b as f32).sin() * 0.08;
                    draw(
                        MeshId::HexPrism,
                        Mat4::trs([bx, by, z], [0.18, 0.18, 0.18]),
                        spec.shield_rgba,
                        [0.8, 0.2, 0.65, flash],
                    );
                }
                if self.focus_timer > 0.0 {
                    draw(
                        MeshId::DoubleTorus,
                        Mat4::trrs([lx, 0.9, z], t * 1.4, 0.0, [1.65; 3]),
                        CYAN,
                        [0.85, 0.18, 0.72, 0.0],
                    );
                }
                for sx in [-1.06f32, 1.06] {
                    draw(
                        MeshId::HexPrism,
                        Mat4::trs([lx + sx, 0.72, z], [0.14, 1.35, 0.14]),
                        col,
                        [0.9, 0.18, if lock_perfect { 0.9 } else { 0.45 }, flash],
                    );
                }
                if self.perfect_hits >= 2 && !self.victory {
                    draw(
                        MeshId::DoubleTorus,
                        Mat4::trrs([lx, 2.38, z], t * 3.4, 0.35, [0.55; 3]),
                        GOLD,
                        [0.92, 0.14, 0.9, flash],
                    );
                }
            }
            if flash > 0.08 && !self.reduced_motion {
                let rs = 0.85 + (1.0 - flash) * 1.15;
                draw(
                    MeshId::DoubleTorus,
                    Mat4::trrs([lx, 0.85, z], 0.0, 1.57, [rs, rs, rs * 0.35]),
                    col,
                    [0.9, 0.15, flash * 0.9, flash],
                );
            }
            if self.victory {
                draw(
                    MeshId::DoubleTorus,
                    Mat4::trrs([lx, 2.6, INTERCEPT_Z], t * 2.0 + i as f32, 0.0, [0.85; 3]),
                    GOLD,
                    [0.92, 0.14, 0.9, 0.0],
                );
            }
        }
        if self.focus_timer > 0.0 && !self.reduced_motion {
            let fz = -6.0 - ((t * 9.0) % 20.0);
            draw(
                MeshId::DoubleTorus,
                Mat4::trrs([0.0, 1.9, fz], t * 1.6, 1.57, [3.2, 2.4, 0.35]),
                CYAN,
                [0.9, 0.14, 0.72, 0.0],
            );
        }
        if self.wave_flash > 0.05 && !self.reduced_motion {
            let wf = self.wave_flash;
            let wz = INTERCEPT_Z - (1.0 - wf) * 26.0;
            let ws = 2.6 + (1.0 - wf) * 1.4;
            draw(
                MeshId::DoubleTorus,
                Mat4::trrs([0.0, 1.85, wz], 0.0, 1.57, [ws, ws, 0.55]),
                GOLD,
                [0.92, 0.14, 0.92 * wf, wf],
            );
        }
        if self.recoil > 0.12 && !self.reduced_motion {
            let blen = ((INTERCEPT_Z - self.last_hit_z).abs() / 44.0).max(0.03);
            draw(
                MeshId::GuideRail,
                Mat4::trs(
                    [
                        LANE_X[usize::from(self.last_hit_lane.min(2))],
                        0.95,
                        (INTERCEPT_Z + self.last_hit_z) * 0.5,
                    ],
                    [1.8 * self.recoil, 1.4 * self.recoil, blen],
                ),
                self.last_hit_color,
                [0.9, 0.12, 0.95, 1.0],
            );
        }
        for (idx, p) in self.payloads.iter().enumerate() {
            if !p.active {
                continue;
            }
            let x = LANE_X[usize::from(p.lane.min(2))];
            let weave = if self.reduced_motion {
                0.0
            } else {
                (self.time_s * 2.4 + p.z * 0.28).sin() * spec.drift_amp
            };
            let bob = (self.time_s * 3.0 + p.z * 0.2).sin() * 0.14;
            let rot = match p.kind.mesh() {
                MeshId::SpikedOctahedron => Mat4::rotate_y(self.time_s * 3.4 + p.z * 0.2)
                    .combine(Mat4::rotate_x((self.time_s * 2.2).sin() * 0.35)),
                MeshId::DoubleTorus => Mat4::rotate_y(self.time_s * 1.9 + p.z * 0.15)
                    .combine(Mat4::rotate_x(self.time_s * 2.3)),
                _ => Mat4::rotate_y(self.time_s * 0.85 + p.z * 0.12).combine(Mat4::rotate_x(0.18)),
            };
            let col = p.kind.color(self.cvd_safe, self.high_contrast);
            let sc = if p.boss_hp > 0 { 1.65 } else { 1.0 };
            let pt = [x + weave, 0.95 + bob, p.z];
            let pos = Mat4::translation(pt[0], pt[1], pt[2]);
            draw(
                p.kind.mesh(),
                pos.combine(rot).combine(Mat4::scale(sc, sc, sc)),
                col,
                [0.55, 0.28, 0.24, self.flash_timer * 4.0],
            );
            if p.z < -27.5 && !self.reduced_motion {
                let e = ((p.z - SPAWN_Z) / 4.5).clamp(0.0, 1.0);
                let ps = 1.65 - e * 0.85;
                draw(
                    MeshId::DoubleTorus,
                    Mat4::trrs([x, 0.95, SPAWN_Z + 1.2], t * 5.0, 1.57, [ps, ps, 0.35]),
                    col,
                    [0.9, 0.14, (1.0 - e) * 0.9, 0.0],
                );
            }
            let in_perf = (INTERCEPT_Z - 2.2..=INTERCEPT_Z + 0.6).contains(&p.z);
            draw(
                MeshId::HexPrism,
                Mat4::trs([x + weave, 0.03, p.z], [sc * 0.92, 0.04, sc * 0.92]),
                if in_perf { [1.0, 0.88, 0.25, 1.0] } else { col },
                [0.75, 0.25, if in_perf { 0.85 } else { 0.35 }, 0.0],
            );
            if Some(idx) == lock_idx {
                let pulse = if self.reduced_motion {
                    0.0
                } else {
                    (t * 14.0).sin() * 0.08
                };
                let r_sc = (if p.boss_hp > 0 {
                    2.2
                } else if in_perf {
                    1.15
                } else {
                    1.38
                }) + pulse;
                let r_col = if in_perf { GOLD } else { CYAN };
                let lry = t * if in_perf { 4.2 } else { 1.8 };
                draw(
                    MeshId::DoubleTorus,
                    Mat4::trrs(pt, lry, 0.75, [r_sc; 3]),
                    r_col,
                    [0.9, 0.15, if in_perf { 0.95 } else { 0.55 }, 0.0],
                );
                let slen = ((INTERCEPT_Z - p.z).abs() / 44.0).max(0.02);
                draw(
                    MeshId::GuideRail,
                    Mat4::trs(
                        [x + weave * 0.5, 0.07, (INTERCEPT_Z + p.z) * 0.5],
                        [if in_perf { 1.35 } else { 0.75 }, 0.6, slen],
                    ),
                    r_col,
                    [0.9, 0.12, if in_perf { 0.92 } else { 0.55 }, 0.0],
                );
            }
            if p.mutated && p.boss_hp == 0 {
                draw(
                    MeshId::DoubleTorus,
                    Mat4::trrs(pt, -self.time_s * 5.2, self.time_s * 3.6, [1.12; 3]),
                    [0.98, 0.35, 0.22, 1.0],
                    [0.9, 0.16, 0.85, self.flash_timer * 4.0],
                );
            }
            if p.boss_hp > 0 {
                draw(
                    MeshId::DoubleTorus,
                    Mat4::trrs(pt, -self.time_s * 2.2, 0.0, [1.9; 3]),
                    [0.98, 0.78, 0.22, 1.0],
                    [0.9, 0.15, 0.65, 0.0],
                );
                for bp in 0..p.boss_hp {
                    let bx = (f32::from(bp) - (f32::from(p.boss_hp) - 1.0) * 0.5) * 0.62;
                    draw(
                        MeshId::HexPrism,
                        Mat4::trrs([pt[0] + bx, 2.55 + bob, p.z], t * 3.0, 0.0, [0.24; 3]),
                        [0.98, 0.35, 0.25, 1.0],
                        [0.85, 0.2, 0.75, self.flash_timer * 4.0],
                    );
                }
                draw(
                    MeshId::SpikedOctahedron,
                    Mat4::trrs([pt[0], 3.18 + bob, p.z], -self.time_s * 4.5, 0.0, [0.36; 3]),
                    [1.0, 0.28, 0.22, 1.0],
                    [0.92, 0.14, 0.9, self.flash_timer * 4.0],
                );
                if p.z > -16.0 && !self.reduced_motion {
                    let tlen = ((BREACH_Z - p.z).abs() / 44.0).max(0.02);
                    draw(
                        MeshId::GuideRail,
                        Mat4::trs(
                            [x + weave, 0.95 + bob, (p.z + BREACH_Z) * 0.5],
                            [1.25, 1.1, tlen],
                        ),
                        [1.0, 0.22, 0.18, 1.0],
                        [0.92, 0.12, 0.92, self.flash_timer * 4.0],
                    );
                }
                if p.boss_hp == 1 {
                    draw(
                        MeshId::DoubleTorus,
                        Mat4::trrs(pt, t * 5.0, 1.57, [2.35; 3]),
                        [1.0, 0.24, 0.18, 1.0],
                        [0.92, 0.12, 0.95, self.flash_timer * 4.0],
                    );
                    if !self.reduced_motion {
                        for s in [-1.0f32, 1.0] {
                            let a = t * 4.5 + if s > 0.0 { core::f32::consts::PI } else { 0.0 };
                            let (ox, oz) = (pt[0] + a.cos() * 1.45, p.z + a.sin() * 1.45);
                            draw(
                                MeshId::SpikedOctahedron,
                                Mat4::trrs(
                                    [ox, pt[1] + 0.35, oz],
                                    -t * 6.0 * s,
                                    t * 3.0,
                                    [0.32; 3],
                                ),
                                GOLD,
                                [0.92, 0.14, 0.92, self.flash_timer * 4.0],
                            );
                        }
                    }
                }
            }
        }
        for s in &self.shards {
            let rot = Mat4::rotate_y(s.life * 8.0).combine(Mat4::rotate_x(s.life * 6.0));
            draw(
                MeshId::Shard,
                Mat4::translation(s.x, s.y, s.z).combine(rot),
                s.color,
                [0.8, 0.2, 0.5, 0.0],
            );
        }
        if !self.reduced_motion {
            let m_col = match (danger, overdrive) {
                (true, _) => RED,
                (_, true) => GOLD,
                _ => CYAN,
            };
            for m in 0..6u32 {
                let mf = m as f32;
                let mx = if m % 2 == 0 { -3.15 } else { 3.15 } + (t * 1.4 + mf).sin() * 0.35;
                let my = 1.45 + (t * 1.9 + mf * 1.3).cos() * 0.65;
                let mz = -4.0 - ((mf * 4.8 + t * (2.2 + mf * 0.25)) % 28.0);
                draw(
                    MeshId::Shard,
                    Mat4::trrs([mx, my, mz], t * 2.5 + mf, 0.0, [0.38; 3]),
                    m_col,
                    [0.85, 0.2, 0.65, 0.0],
                );
            }
        }
        draws
    }

    pub fn hud_json(&self) -> String {
        let date = format_utc_day(self.utc_day);
        let spec = self.kind.spec();
        let grade = json_escape(score_grade_for(self.kind, self.score));
        let rule = json_escape(
            self.active_preset
                .map(|p| p.snippet_for(self.kind))
                .unwrap_or(spec.default_rule),
        );
        let summary_raw = format!(
            "SHULNI {} {date} | {} | Score {} | Streak {} | Perfect {} | SRAM {} KiB | Fastest {} ms | {}",
            spec.tag,
            score_grade_for(self.kind, self.score),
            self.score,
            self.streak,
            self.perfect_hits,
            self.sram_kib,
            self.fastest_ms,
            spec.url
        );
        let summary = json_escape(&summary_raw);
        let boss_hp = self
            .payloads
            .iter()
            .fold(0u8, |m, p| if p.active { m.max(p.boss_hp) } else { m });
        let focus_on = self.focus_timer > 0.0;
        let overdrive = self.streak >= 6;
        let perfect = self.perfect_timer > 0.0;
        let mult = self.streak.clamp(1, 4);
        let (w, hp, sc, fc) = (self.wave, self.hp, self.score, self.focus);
        let (sk, st, ph) = (self.sram_kib, self.streak, self.perfect_hits);
        let (vl, pr, xr) = (self.veil_active, self.preset_open, self.xray);
        let (ov, wn) = (self.game_over, self.victory);
        let cp = json_escape(self.caption);
        format!(
            "{{\"wave\":{w},\"hp\":{hp},\"score\":{sc},\"focus\":{fc},\"sram_kib\":{sk},\"streak\":{st},\"grade\":\"{grade}\",\"veil\":{vl},\"preset\":{pr},\"xray\":{xr},\"focus_on\":{focus_on},\"overdrive\":{overdrive},\"boss_hp\":{boss_hp},\"perfect\":{perfect},\"mult\":{mult},\"perf_hits\":{ph},\"over\":{ov},\"won\":{wn},\"caption\":\"{cp}\",\"rule_sn\":\"{rule}\",\"summary\":\"{summary}\"}}"
        )
    }
}

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let code = c as u32;
                let hi = char::from_digit((code >> 4) & 0xF, 16).unwrap_or('0');
                let lo = char::from_digit(code & 0xF, 16).unwrap_or('0');
                out.push_str("\\u00");
                out.push(hi);
                out.push(lo);
            }
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apply_preset_is_one_shot_and_blocked_after_game_over() {
        let mut g = EffectsGame::new(20_809, 0);
        let mut aud = Vec::new();
        g.apply_preset(SnPreset::DenyUnboundedAlloc, &mut aud);
        let after_first = g.score;
        assert_eq!(after_first, 350);
        g.apply_preset(SnPreset::EnforceAffineSecret, &mut aud);
        assert_eq!(g.score, after_first);
        assert_eq!(g.active_preset, Some(SnPreset::DenyUnboundedAlloc));

        let mut ended = EffectsGame::new(20_809, 0);
        ended.game_over = true;
        ended.apply_preset(SnPreset::DenyUnboundedAlloc, &mut aud);
        assert_eq!(ended.score, 0);
        assert_eq!(ended.active_preset, None);
    }

    #[test]
    fn tick_and_draw_sanitize_nonfinite_or_nonpositive_inputs() {
        let mut g = EffectsGame::new(20_809, 0);
        let mut aud = Vec::new();
        let idle = InputState::default();
        for bad_dt in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -1.0] {
            g.tick(bad_dt, idle, &mut aud);
        }
        assert!(g.time_s.is_finite() && g.time_s >= 0.0);
        assert!(g.cam_x.is_finite());
        assert!(g.payloads.iter().all(|p| p.z.is_finite()));

        for bad_aspect in [0.0, -1.5, f32::NAN, f32::INFINITY] {
            let mut out = Vec::new();
            let draws = g.emit_draw_commands(&mut out, bad_aspect);
            assert!(draws > 0);
            assert!(out.len() > 16);
        }
    }

    #[test]
    fn hud_json_escapes_quotes_backslashes_and_controls_per_rfc8259() {
        let mut g = EffectsGame::new(20_809, 0);
        g.caption = "bad\"quote\\slash\nline\x07";
        let json = g.hud_json();
        assert!(json.contains("\"caption\":\"bad\\\"quote\\\\slash\\nline\\u0007\""));
        assert!(!json.contains('\n'));
        assert!(!json.contains('\x07'));
    }
}
