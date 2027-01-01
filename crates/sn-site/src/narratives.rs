//! Declarative engineering narratives and verified references for all 47 Shulni games.

use crate::error::SiteError;
use crate::markdown::html_escape;
use std::collections::BTreeSet;
use std::path::Path;

const MAX_CATALOG_BYTES: u64 = 4 * 1024 * 1024;
const GITHUB_BLOB_BASE: &str = "https://github.com/Tantrh/shulni/blob/main/";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GameKind {
    Flagship,
    Arcade,
}

#[derive(Debug, Clone, Copy)]
pub struct GameNarrativeRecord {
    pub slug: &'static str,
    pub kind: GameKind,
    pub domain_title: &'static str,
    pub subsystem: &'static str,
    pub summary: &'static str,
    pub principle_id: &'static str,
    pub principle_ref: &'static str,
    pub spec_ref: &'static str,
    pub adr_ref: &'static str,
    pub crate_anchor: &'static str,
    pub research_domain: &'static str,
    pub paper_url: &'static str,
    pub paper_label: &'static str,
    pub mechanic_map: [(&'static str, &'static str); 3],
    pub studio_cta_href: &'static str,
    pub studio_cta_label: &'static str,
    pub cli_proof_cmd: &'static str,
}

macro_rules! rec {
    (
        $slug:literal, $kind:ident, $title:literal, $sub:literal, $sum:literal,
        $pid:literal, $pref:literal, $sref:literal, $aref:literal, $canchor:literal,
        $rdom:literal, $url:literal, $plbl:literal,
        [($m1:literal, $i1:literal), ($m2:literal, $i2:literal), ($m3:literal, $i3:literal)],
        $chref:literal, $clbl:literal, $cmd:literal $(,)?
    ) => {
        GameNarrativeRecord {
            slug: $slug,
            kind: GameKind::$kind,
            domain_title: $title,
            subsystem: $sub,
            summary: $sum,
            principle_id: $pid,
            principle_ref: $pref,
            spec_ref: $sref,
            adr_ref: $aref,
            crate_anchor: $canchor,
            research_domain: $rdom,
            paper_url: $url,
            paper_label: $plbl,
            mechanic_map: [($m1, $i1), ($m2, $i2), ($m3, $i3)],
            studio_cta_href: $chref,
            studio_cta_label: $clbl,
            cli_proof_cmd: $cmd,
        }
    };
}

pub const EXPECTED_FLAGSHIP_COUNT: usize = 45;
pub const EXPECTED_ARCADE_COUNT: usize = 6;

pub const GAME_NARRATIVES: &[GameNarrativeRecord] = &[
    // 6 Arcade scenario drills (live pure-CSS + scoped WebGL2)
    rec!(
        "effects",
        Arcade,
        "Algebraic Effect Gate",
        "Effects and Dispatch",
        "Models row-polymorphic effect checks across pure and capability-bearing functions.",
        "SN-P09",
        "principles/effects.md",
        "specs/sn.md",
        "adr/0003-effects-dispatch.md",
        "crates/srx-sn/src/lib.rs",
        "effects",
        "https://doi.org/10.4204/EPTCS.153.8",
        "Koka Row Effects (2014)",
        [
            ("Deny action", "Reject undeclared effect leak"),
            ("Allow action", "Pass declared row set"),
            ("Cap action", "Bound single-shot handler")
        ],
        "/learn/studio/",
        "Test effect rows in Compiler Studio",
        "cargo xtask learn start 01-effect-leak"
    ),
    rec!(
        "arena",
        Arcade,
        "Three-Stratum Arena Floor",
        "Memory and Regions",
        "Models static arena ceilings that eliminate heap allocation on constrained targets.",
        "SN-P08",
        "principles/regions.md",
        "specs/memory.md",
        "adr/0002-memory-model.md",
        "crates/sn-base/src/lib.rs",
        "memory",
        "https://doi.org/10.1006/inco.1996.2613",
        "Tofte & Talpin (1997)",
        [
            ("Frame seal", "Reclaim region at scope exit"),
            ("SRAM gauge", "Hold usage under 256 KiB"),
            ("Heap ban", "Deny unbounded dynamic alloc")
        ],
        "/learn/studio/",
        "Inspect arenas in Compiler Studio",
        "cargo xtask learn start 04-arena-budget"
    ),
    rec!(
        "secrets",
        Arcade,
        "Secret Opacity Vault",
        "Security and Secrecy",
        "Models compile-time taint rules that block secret branches and timing leaks.",
        "SN-P02",
        "principles/secrecy.md",
        "specs/sn.md",
        "adr/0005-trinity-authority.md",
        "crates/sn-verify/src/lib.rs",
        "security",
        "https://doi.org/10.1145/362375.362389",
        "Lampson (1973)",
        [
            ("ct_eq gate", "Require constant-time compare"),
            ("Leaf ban", "Reject secret branch in C11"),
            ("Zeroize drop", "Clear secret bytes on exit")
        ],
        "/learn/studio/",
        "Audit secrecy in Compiler Studio",
        "cargo xtask learn start 02-secret-opacity"
    ),
    rec!(
        "cas",
        Arcade,
        "Hash-Free Edit-CAS Lease",
        "Agentic Workflows",
        "Models epoch-checked function leases that prevent stale automated code edits.",
        "SN-P11",
        "principles/agentic.md",
        "specs/sn.md",
        "adr/0006-airgap-proximity.md",
        "crates/sn-lsp/src/lib.rs",
        "agents",
        "https://arxiv.org/abs/2510.12487",
        "Diff-XYZ (2025)",
        [
            ("Epoch check", "Reject stale digest with exit 2"),
            ("Scrub pass", "Remove leaked source markers"),
            ("Sorted hash", "Canonicalize effect signatures")
        ],
        "/learn/studio/",
        "Preview CAS edits in Compiler Studio",
        "cargo xtask learn start 05-edit-cas-lease"
    ),
    rec!(
        "ffi",
        Arcade,
        "Strict ISO C11 Seam",
        "ABI and Codegen",
        "Models pedantic C11 emission checks that block undefined behavior across ABI seams.",
        "SN-P10",
        "principles/seams.md",
        "specs/abi.md",
        "adr/0001-stage1-c11.md",
        "crates/srx-sn/src/lib.rs",
        "verification",
        "https://doi.org/10.1145/1538788.1538814",
        "CompCert (2009)",
        [
            ("Pedantic gate", "Pass -std=c11 -Werror"),
            ("Overflow ban", "Reject signed wraparound"),
            ("Golden header", "Match emitted ABI declarations")
        ],
        "/learn/studio/",
        "Emit C11 in Compiler Studio",
        "cargo xtask learn start 11-c11-ident-guard"
    ),
    rec!(
        "pqc",
        Arcade,
        "Post-Quantum Boundary Gate",
        "Security and Cryptography",
        "Models fail-closed validation rules for Ed25519 and hybrid post-quantum keys.",
        "SN-P03",
        "principles/authority.md",
        "specs/abi.md",
        "adr/0005-trinity-authority.md",
        "crates/sn-bridge/src/lib.rs",
        "security",
        "https://doi.org/10.1109/PROC.1975.9939",
        "Saltzer & Schroeder (1975)",
        [
            ("Torsion reject", "Block degenerate curve points"),
            ("Profile lock", "Enforce hybrid key policy"),
            ("Entropy gate", "Require verified CSPRNG source")
        ],
        "/learn/studio/",
        "Inspect key gates in Compiler Studio",
        "cargo xtask learn start 12-pqc-torsion-reject"
    ),
    // 41 Flagship WebGL2 PBR games (forge .. slagdive)
    rec!(
        "forge",
        Flagship,
        "Effect Leak Lane Switcher",
        "Effects and Dispatch",
        "Maps lane selection and hoverboard timing to declared Shulni effect rows.",
        "SN-P09",
        "principles/effects.md",
        "specs/sn.md",
        "adr/0003-effects-dispatch.md",
        "crates/srx-sn/src/lib.rs",
        "effects",
        "https://doi.org/10.4204/EPTCS.153.8",
        "Koka Row Effects (2014)",
        [
            ("Lane switch", "Select declared effect row"),
            ("Overhead crane", "Avoid undeclared IO leak"),
            ("Thermal updraft", "Reuse scoped handler frame")
        ],
        "/learn/studio/",
        "Check kata 01 in Compiler Studio",
        "cargo xtask learn start 01-effect-leak"
    ),
    rec!(
        "crucible",
        Flagship,
        "Constant-Time Alloy Matcher",
        "Security and Secrecy",
        "Connects match-3 seal clears to opaque Secret<T> comparison rules.",
        "SN-P02",
        "principles/secrecy.md",
        "specs/sn.md",
        "adr/0005-trinity-authority.md",
        "crates/sn-verify/src/lib.rs",
        "security",
        "https://doi.org/10.1145/362375.362389",
        "Lampson (1973)",
        [
            ("Seal clear", "Compare opaque token safely"),
            ("Conveyor swap", "Block early-exit branches"),
            ("Chain reaction", "Zeroize temporary alloy slots")
        ],
        "/learn/studio/",
        "Check kata 02 in Compiler Studio",
        "cargo xtask learn start 02-secret-opacity"
    ),
    rec!(
        "anvil",
        Flagship,
        "Yield-Lock Brick Breaker",
        "Effects and Concurrency",
        "Relates paddle rebounds and brick clears to lock discipline across yield points.",
        "SN-P09",
        "principles/effects.md",
        "specs/sn.md",
        "adr/0003-effects-dispatch.md",
        "crates/srx-sn/src/lib.rs",
        "effects",
        "https://arxiv.org/abs/2507.22048",
        "Di Wang LLM Effects (2025)",
        [
            ("Slag armor", "Guard critical section boundary"),
            ("Paddle bounce", "Release lock before yield"),
            ("Laser volley", "Bound re-entrant handler depth")
        ],
        "/learn/studio/",
        "Check kata 03 in Compiler Studio",
        "cargo xtask learn start 03-yield-lock"
    ),
    rec!(
        "citadel",
        Flagship,
        "RP2350 Arena Citadel",
        "Memory and Regions",
        "Maps tower placement and wave budgets to strict SRAM arena ceilings.",
        "SN-P07",
        "principles/floor.md",
        "specs/memory.md",
        "adr/0002-memory-model.md",
        "crates/sn-base/src/lib.rs",
        "memory",
        "https://doi.org/10.1006/inco.1996.2613",
        "Tofte & Talpin (1997)",
        [
            ("Credit cap", "Track fixed SRAM byte budget"),
            ("Slag moat", "Reclaim expired wave objects"),
            ("Relay beacon", "Enforce zero-allocation tick")
        ],
        "/learn/studio/",
        "Check kata 04 in Compiler Studio",
        "cargo xtask learn start 04-arena-budget"
    ),
    rec!(
        "piston",
        Flagship,
        "Edit-CAS Pinball Table",
        "Agentic Workflows",
        "Connects plunger shots and bumper multipliers to CAS lease verification.",
        "SN-P11",
        "principles/agentic.md",
        "specs/sn.md",
        "adr/0006-airgap-proximity.md",
        "crates/sn-lsp/src/lib.rs",
        "agents",
        "https://arxiv.org/abs/2510.12487",
        "Diff-XYZ (2025)",
        [
            ("Drop target", "Match function lease digest"),
            ("Plunger launch", "Submit atomic patch preview"),
            ("Slingshot bounce", "Retry safely on stale epoch")
        ],
        "/learn/studio/",
        "Check kata 05 in Compiler Studio",
        "cargo xtask learn start 05-edit-cas-lease"
    ),
    rec!(
        "turbo",
        Flagship,
        "Zeroize Drift Circuit",
        "Security and Secrecy",
        "Pairs drift recovery and nitro cooldown with explicit secret buffer wiping.",
        "SN-P02",
        "principles/secrecy.md",
        "specs/memory.md",
        "adr/0002-memory-model.md",
        "crates/sn-verify/src/lib.rs",
        "security",
        "https://doi.org/10.1145/362375.362389",
        "Lampson (1973)",
        [
            ("Drift apex", "Clear key state on turn exit"),
            ("Nitro burn", "Prevent dead-store elision"),
            ("Ghost pace", "Verify zero residue per lap")
        ],
        "/learn/studio/",
        "Check kata 06 in Compiler Studio",
        "cargo xtask learn start 06-ct-zeroize"
    ),
    rec!(
        "starforge",
        Flagship,
        "WASM Scratch Pool Rail",
        "WASM Backend",
        "Maps piercing bolts and asteroid pools to bounded WASM local reuse.",
        "SN-P10",
        "principles/seams.md",
        "specs/wasm.md",
        "adr/0004-wasm-backend.md",
        "crates/srx-sn/src/lib.rs",
        "memory",
        "https://doi.org/10.1145/3453483.3454032",
        "Perceus (2021)",
        [
            ("Bolt pool", "Reuse fixed WASM scratch slot"),
            ("Core target", "Eliminate per-frame growth"),
            ("Hull shield", "Cap linear memory pages")
        ],
        "/learn/studio/",
        "Check kata 07 in Compiler Studio",
        "cargo xtask learn start 07-wasm-pool"
    ),
    rec!(
        "slagputt",
        Flagship,
        "Exhaustive Match Course",
        "Type Soundness",
        "Maps multi-stage putting lanes to exhaustive enum variant handling.",
        "SN-P05",
        "principles/soundness.md",
        "specs/sn.md",
        "adr/0001-stage1-c11.md",
        "crates/srx-sn/src/lib.rs",
        "verification",
        "https://doi.org/10.1145/1538788.1538814",
        "CompCert (2009)",
        [
            ("Course bank", "Cover every enum arm explicitly"),
            ("Magma bumper", "Reject wildcard catch-all gap"),
            ("Hole cup", "Prove total branch return")
        ],
        "/learn/studio/",
        "Check kata 08 in Compiler Studio",
        "cargo xtask learn start 08-enum-exhaust"
    ),
    rec!(
        "slagcue",
        Flagship,
        "Borrow-Yield Billiards",
        "Memory and Aliasing",
        "Connects cue breaks and ball collisions to mutable borrow rules across yield.",
        "SN-P08",
        "principles/regions.md",
        "specs/memory.md",
        "adr/0002-memory-model.md",
        "crates/srx-sn/src/lib.rs",
        "memory",
        "https://doi.org/10.1145/3371109",
        "Stacked Borrows (2020)",
        [
            ("Power break", "End exclusive borrow before call"),
            ("Rail bank", "Prevent aliased mutable state"),
            ("Rack reset", "Release region handle cleanly")
        ],
        "/learn/studio/",
        "Check kata 09 in Compiler Studio",
        "cargo xtask learn start 09-borrow-yield"
    ),
    rec!(
        "slagbowl",
        Flagship,
        "SMT Timeout Lanes",
        "Formal Verification",
        "Maps pin scatter and lane strikes to fail-closed solver timeout clamping.",
        "SN-P06",
        "principles/empiricism.md",
        "specs/sn.md",
        "adr/0008-testing.md",
        "crates/sn-verify/src/lib.rs",
        "verification",
        "https://doi.org/10.1007/978-3-030-99524-9_24",
        "cvc5 (2022)",
        [
            ("Lane timer", "Clamp SMT query duration"),
            ("Strike bonus", "Accept proven UNSAT result only"),
            ("Gutter rule", "Fail closed on timeout")
        ],
        "/learn/studio/",
        "Check kata 10 in Compiler Studio",
        "cargo xtask learn start 10-smt-timeout"
    ),
    rec!(
        "slaghockey",
        Flagship,
        "C11 Identifier Guard Rink",
        "ABI and Codegen",
        "Relates goal defense and slapshots to safe emitted ISO C11 identifier names.",
        "SN-P10",
        "principles/seams.md",
        "specs/abi.md",
        "adr/0001-stage1-c11.md",
        "crates/srx-sn/src/lib.rs",
        "verification",
        "https://doi.org/10.1145/1538788.1538814",
        "CompCert (2009)",
        [
            ("Crease block", "Reject reserved C11 keywords"),
            ("Slapshot pass", "Mangle double-underscore names"),
            ("Scoreboard cap", "Enforce 31-char portability")
        ],
        "/learn/studio/",
        "Check kata 11 in Compiler Studio",
        "cargo xtask learn start 11-c11-ident-guard"
    ),
    rec!(
        "slagstack",
        Flagship,
        "Ed25519 Torsion Stacker",
        "Security and Cryptography",
        "Pairs row clears and melt purges with strict Ed25519 low-order point rejection.",
        "SN-P02",
        "principles/secrecy.md",
        "specs/abi.md",
        "adr/0005-trinity-authority.md",
        "crates/sn-bridge/src/lib.rs",
        "security",
        "https://doi.org/10.1109/PROC.1975.9939",
        "Saltzer & Schroeder (1975)",
        [
            ("Molten purge", "Reject degenerate key points"),
            ("Row lock", "Validate canonical encoding"),
            ("Piece fit", "Enforce exact byte length")
        ],
        "/learn/studio/",
        "Check kata 12 in Compiler Studio",
        "cargo xtask learn start 12-pqc-torsion-reject"
    ),
    rec!(
        "slagmaze",
        Flagship,
        "WASM Table Cap Maze",
        "WASM Backend",
        "Maps corridor navigation and Sentinel evasion to bounded WASM table growth.",
        "SN-P05",
        "principles/soundness.md",
        "specs/wasm.md",
        "adr/0004-wasm-backend.md",
        "crates/srx-sn/src/lib.rs",
        "security",
        "https://doi.org/10.1145/365230.365252",
        "Dennis & Van Horn (1966)",
        [
            ("Power core", "Gate indirect call slots"),
            ("Wall turn", "Reject table growth past cap"),
            ("Sentinel chase", "Trap out-of-bounds index")
        ],
        "/learn/studio/",
        "Check kata 13 in Compiler Studio",
        "cargo xtask learn start 13-wasm-table-cap"
    ),
    rec!(
        "slagcycle",
        Flagship,
        "Ring Buffer Light-Cycles",
        "Memory and Regions",
        "Relates solid trail ribbons to fixed-capacity arena ring buffer invariants.",
        "SN-P08",
        "principles/regions.md",
        "specs/memory.md",
        "adr/0002-memory-model.md",
        "crates/sn-base/src/lib.rs",
        "memory",
        "https://doi.org/10.1006/inco.1996.2613",
        "Tofte & Talpin (1997)",
        [
            ("Trail length", "Bound ring head and tail"),
            ("Slag burn", "Overwrite only retired slots"),
            ("Wall collision", "Prevent wraparound overwrite")
        ],
        "/learn/studio/",
        "Check kata 14 in Compiler Studio",
        "cargo xtask learn start 14-arena-ring-cap"
    ),
    rec!(
        "slagroll",
        Flagship,
        "Fixed-Point Slope Runner",
        "Determinism",
        "Maps marble momentum and sky bridges to deterministic fixed-point slope clamps.",
        "SN-P04",
        "principles/determinism.md",
        "specs/sn.md",
        "adr/0001-stage1-c11.md",
        "crates/srx-sn/src/lib.rs",
        "verification",
        "https://arxiv.org/abs/2303.05491v2",
        "Verus (2023)",
        [
            ("Slope clamp", "Bound Q16.16 incline range"),
            ("Gem pickup", "Avoid float rounding drift"),
            ("Slag anchor", "Hold exact cross-host state")
        ],
        "/learn/studio/",
        "Check kata 15 in Compiler Studio",
        "cargo xtask learn start 15-fixed-slope-clamp"
    ),
    rec!(
        "slagcross",
        Flagship,
        "Bridge TTL Lane Hopper",
        "Memory and Lifetimes",
        "Connects river rafts and temporary bridges to bounded time-to-live expiry.",
        "SN-P08",
        "principles/regions.md",
        "specs/memory.md",
        "adr/0002-memory-model.md",
        "crates/sn-base/src/lib.rs",
        "memory",
        "https://doi.org/10.1145/3735592",
        "Tree Borrows (2025)",
        [
            ("Bridge timer", "Expire lease at max TTL"),
            ("Raft hop", "Check validity before access"),
            ("Traffic gap", "Reject stale span reference")
        ],
        "/learn/studio/",
        "Check kata 16 in Compiler Studio",
        "cargo xtask learn start 16-bridge-ttl-cap"
    ),
    rec!(
        "slagtank",
        Flagship,
        "Mortar Spread Clamp Arena",
        "Determinism",
        "Pairs ricochet shells and thermal heat with clamped integer spread bounds.",
        "SN-P04",
        "principles/determinism.md",
        "specs/sn.md",
        "adr/0008-testing.md",
        "crates/srx-sn/src/lib.rs",
        "verification",
        "https://doi.org/10.1145/351240.351266",
        "QuickCheck (2000)",
        [
            ("Spread clamp", "Constrain shot angle delta"),
            ("Heat bar", "Saturate thermal meter"),
            ("Monolith cover", "Bound shell bounce count")
        ],
        "/learn/studio/",
        "Check kata 17 in Compiler Studio",
        "cargo xtask learn start 17-mortar-spread-clamp"
    ),
    rec!(
        "slaghop",
        Flagship,
        "Saturating Pyramid Hopper",
        "Determinism",
        "Maps pyramid tile flips to saturating state transitions without integer wrap.",
        "SN-P04",
        "principles/determinism.md",
        "specs/sn.md",
        "adr/0001-stage1-c11.md",
        "crates/srx-sn/src/lib.rs",
        "verification",
        "https://arxiv.org/abs/2303.05491v2",
        "Verus (2023)",
        [
            ("Tile flip", "Clamp level at max color"),
            ("Warp disc", "Reset route deterministically"),
            ("Slag stamp", "Prevent counter wraparound")
        ],
        "/learn/studio/",
        "Check kata 18 in Compiler Studio",
        "cargo xtask learn start 18-tile-flip-saturation"
    ),
    rec!(
        "slaginvade",
        Flagship,
        "Bunker Erosion Formation",
        "Soundness and Bounds",
        "Connects bunker cell erosion and repair to saturating non-negative arithmetic.",
        "SN-P05",
        "principles/soundness.md",
        "specs/sn.md",
        "adr/0001-stage1-c11.md",
        "crates/sn-verify/src/lib.rs",
        "verification",
        "https://arxiv.org/abs/2601.05385",
        "DafnyPro (2026)",
        [
            ("Erosion hit", "Floor cell HP at zero"),
            ("Repair tick", "Cap cell HP at max"),
            ("Formation drop", "Bound wave loop count")
        ],
        "/learn/studio/",
        "Check kata 19 in Compiler Studio",
        "cargo xtask learn start 19-bunker-cell-erosion"
    ),
    rec!(
        "slagbomber",
        Flagship,
        "Chain Detonation BFS Grid",
        "Soundness and Termination",
        "Maps chain bomb blasts to bounded breadth-first traversal without recursion.",
        "SN-P05",
        "principles/soundness.md",
        "specs/memory.md",
        "adr/0002-memory-model.md",
        "crates/srx-sn/src/lib.rs",
        "verification",
        "https://arxiv.org/abs/2303.05491v2",
        "Verus (2023)",
        [
            ("BFS queue", "Process chain without recursion"),
            ("Blast radius", "Clamp grid coordinate index"),
            ("Visited flag", "Stop duplicate node expansion")
        ],
        "/learn/studio/",
        "Check kata 20 in Compiler Studio",
        "cargo xtask learn start 20-chain-detonation-bfs"
    ),
    rec!(
        "slagmeteor",
        Flagship,
        "Meteor Split Budget Field",
        "Memory and Regions",
        "Pairs splitting polyhedra with tier caps that guarantee bounded entity pools.",
        "SN-P07",
        "principles/floor.md",
        "specs/memory.md",
        "adr/0002-memory-model.md",
        "crates/sn-base/src/lib.rs",
        "memory",
        "https://doi.org/10.1006/inco.1996.2613",
        "Tofte & Talpin (1997)",
        [
            ("Tier split", "Stop subdivision at tier 0"),
            ("Pool cap", "Deny spawn beyond max slots"),
            ("Toroidal wrap", "Keep coordinates in fixed range")
        ],
        "/learn/studio/",
        "Check kata 21 in Compiler Studio",
        "cargo xtask learn start 21-meteor-split-budget"
    ),
    rec!(
        "slagmissile",
        Flagship,
        "Silo Ammo Dispatch Defense",
        "Effects and Authority",
        "Maps nearest loaded silo selection to deterministic resource dispatch.",
        "SN-P03",
        "principles/authority.md",
        "specs/sn.md",
        "adr/0003-effects-dispatch.md",
        "crates/srx-sn/src/lib.rs",
        "agents",
        "https://arxiv.org/abs/2506.12202",
        "Quasar (2025)",
        [
            ("Silo pick", "Select nearest non-empty base"),
            ("Ammo decrement", "Reject launch at zero count"),
            ("MIRV wave", "Bound interceptor allocation")
        ],
        "/learn/studio/",
        "Check kata 22 in Compiler Studio",
        "cargo xtask learn start 22-silo-ammo-dispatch"
    ),
    rec!(
        "slaglander",
        Flagship,
        "Saturating Fuel Descent",
        "Determinism",
        "Relates thruster burns and crosswind drift to exact saturating integer math.",
        "SN-P04",
        "principles/determinism.md",
        "specs/sn.md",
        "adr/0001-stage1-c11.md",
        "crates/srx-sn/src/lib.rs",
        "verification",
        "https://arxiv.org/abs/2502.11901",
        "F* Proof-Oriented Programmer (2025)",
        [
            ("Fuel burn", "Saturate remaining tank at zero"),
            ("Pad velocity", "Check integer landing threshold"),
            ("Crosswind tick", "Apply deterministic step delta")
        ],
        "/learn/studio/",
        "Check kata 23 in Compiler Studio",
        "cargo xtask learn start 23-fuel-burn-saturating"
    ),
    rec!(
        "slagviper",
        Flagship,
        "Crystal Node Decay Chain",
        "Memory and Lifetimes",
        "Maps splitting viper chains and crystal decay to safe slot retirement.",
        "SN-P08",
        "principles/regions.md",
        "specs/memory.md",
        "adr/0002-memory-model.md",
        "crates/sn-base/src/lib.rs",
        "memory",
        "https://doi.org/10.1145/3453483.3454032",
        "Perceus (2021)",
        [
            ("Crystal hit", "Decrement durability saturating"),
            ("Chain split", "Reassign segment without alias"),
            ("Node clear", "Free slot at zero health")
        ],
        "/learn/studio/",
        "Check kata 24 in Compiler Studio",
        "cargo xtask learn start 24-crystal-node-decay"
    ),
    rec!(
        "slagvortex",
        Flagship,
        "Tube Lane Split Modulo",
        "Soundness and Bounds",
        "Connects 12-lane web splitting to modular lane arithmetic without out-of-bounds.",
        "SN-P05",
        "principles/soundness.md",
        "specs/sn.md",
        "adr/0001-stage1-c11.md",
        "crates/srx-sn/src/lib.rs",
        "verification",
        "https://doi.org/10.1145/351240.351266",
        "QuickCheck (2000)",
        [
            ("Tanker split", "Wrap lane modulo 12 safely"),
            ("Flipper hop", "Constrain index to 0..12"),
            ("Slag beam", "Clamp ray length in bounds")
        ],
        "/learn/studio/",
        "Check kata 25 in Compiler Studio",
        "cargo xtask learn start 25-tanker-lane-split"
    ),
    rec!(
        "slagdig",
        Flagship,
        "Harpoon Inflate State Step",
        "State Machines",
        "Maps subterranean pump stages to explicit finite-state transition checks.",
        "SN-P05",
        "principles/soundness.md",
        "specs/sn.md",
        "adr/0008-testing.md",
        "crates/sn-verify/src/lib.rs",
        "agents",
        "https://arxiv.org/abs/2512.18940",
        "FASTRIC (2025)",
        [
            ("Pump stage", "Advance valid state only"),
            ("Deflate tick", "Decrement pressure to zero"),
            ("Pop award", "Emit transition once at max")
        ],
        "/learn/studio/",
        "Check kata 26 in Compiler Studio",
        "cargo xtask learn start 26-pump-inflate-pop"
    ),
    rec!(
        "slagdefend",
        Flagship,
        "Colonist Drop Bonus Check",
        "Determinism",
        "Pairs aerial rescues and ground drops with overflow-safe bonus calculation.",
        "SN-P04",
        "principles/determinism.md",
        "specs/sn.md",
        "adr/0001-stage1-c11.md",
        "crates/srx-sn/src/lib.rs",
        "verification",
        "https://doi.org/10.1145/1538788.1538814",
        "CompCert (2009)",
        [
            ("Mid-air catch", "Compute bounded rescue score"),
            ("Ground drop", "Verify safe height band"),
            ("Wave wrap", "Keep entity count fixed")
        ],
        "/learn/studio/",
        "Check kata 27 in Compiler Studio",
        "cargo xtask learn start 27-colonist-drop-bonus"
    ),
    rec!(
        "slagjoust",
        Flagship,
        "Egg Streak Multiplier Cap",
        "Determinism",
        "Maps consecutive lance egg pickups to clamped streak multiplier math.",
        "SN-P04",
        "principles/determinism.md",
        "specs/sn.md",
        "adr/0001-stage1-c11.md",
        "crates/srx-sn/src/lib.rs",
        "verification",
        "https://arxiv.org/abs/2303.05491v2",
        "Verus (2023)",
        [
            ("Streak bump", "Cap multiplier at upper bound"),
            ("Egg hatch", "Reset timer deterministically"),
            ("Thermal flap", "Clamp vertical speed")
        ],
        "/learn/studio/",
        "Check kata 28 in Compiler Studio",
        "cargo xtask learn start 28-egg-pickup-streak"
    ),
    rec!(
        "slagclimb",
        Flagship,
        "Barrel Jump Combo Guard",
        "Soundness and Bounds",
        "Connects girder climbs and barrel leaps to checked combo accumulator logic.",
        "SN-P05",
        "principles/soundness.md",
        "specs/sn.md",
        "adr/0008-testing.md",
        "crates/srx-sn/src/lib.rs",
        "verification",
        "https://doi.org/10.1145/351240.351266",
        "QuickCheck (2000)",
        [
            ("Jump arc", "Score once per passed barrel"),
            ("Ladder clip", "Clamp girder elevation"),
            ("Combo decay", "Reset cleanly on hit")
        ],
        "/learn/studio/",
        "Check kata 29 in Compiler Studio",
        "cargo xtask learn start 29-barrel-jump-bonus"
    ),
    rec!(
        "slagblitz",
        Flagship,
        "Hulk Knockback Clamp Arena",
        "Soundness and Bounds",
        "Maps arena survivor knockback physics to clamped position invariants.",
        "SN-P05",
        "principles/soundness.md",
        "specs/memory.md",
        "adr/0002-memory-model.md",
        "crates/srx-sn/src/lib.rs",
        "memory",
        "https://doi.org/10.1145/3798277",
        "Unsafe Rust Study (2026)",
        [
            ("Hulk impact", "Clamp impulse inside walls"),
            ("Pylon guard", "Prevent entity overlap bug"),
            ("Ally rescue", "Track finite active set")
        ],
        "/learn/studio/",
        "Check kata 30 in Compiler Studio",
        "cargo xtask learn start 30-hulk-knockback-clamp"
    ),
    rec!(
        "slagslice",
        Flagship,
        "Perimeter Wrap Index Slicer",
        "Soundness and Bounds",
        "Relates territory slicing and perimeter walks to safe cyclic array indexing.",
        "SN-P05",
        "principles/soundness.md",
        "specs/sn.md",
        "adr/0001-stage1-c11.md",
        "crates/srx-sn/src/lib.rs",
        "verification",
        "https://arxiv.org/abs/2605.03822",
        "KVerus (2026)",
        [
            ("Perimeter step", "Wrap index without underflow"),
            ("Flood claim", "Bound stack depth iteratively"),
            ("Sparx patrol", "Keep cursor inside ring")
        ],
        "/learn/studio/",
        "Check kata 31 in Compiler Studio",
        "cargo xtask learn start 31-perimeter-walk-step"
    ),
    rec!(
        "slagburst",
        Flagship,
        "Wall Bounce Reflection Math",
        "Determinism",
        "Maps bank-shot orb reflections to exact wall-clamped horizontal math.",
        "SN-P04",
        "principles/determinism.md",
        "specs/sn.md",
        "adr/0001-stage1-c11.md",
        "crates/srx-sn/src/lib.rs",
        "verification",
        "https://arxiv.org/abs/2303.05491v2",
        "Verus (2023)",
        [
            ("Wall bounce", "Reflect X inside corridor"),
            ("Hex snap", "Map odd-r coordinates cleanly"),
            ("Anchor drop", "Bound cluster BFS queue")
        ],
        "/learn/studio/",
        "Check kata 32 in Compiler Studio",
        "cargo xtask learn start 32-wall-bounce-x"
    ),
    rec!(
        "slagdash",
        Flagship,
        "Boulder Push Precondition",
        "Soundness and Bounds",
        "Pairs horizontal boulder pushes with explicit adjacency and empty-cell checks.",
        "SN-P05",
        "principles/soundness.md",
        "specs/sn.md",
        "adr/0008-testing.md",
        "crates/sn-verify/src/lib.rs",
        "verification",
        "https://arxiv.org/abs/2601.05385",
        "DafnyPro (2026)",
        [
            ("Push check", "Require empty target cell"),
            ("Grid bound", "Reject out-of-map move"),
            ("Roll step", "Update cell atomically")
        ],
        "/learn/studio/",
        "Check kata 33 in Compiler Studio",
        "cargo xtask learn start 33-push-boulder-rule"
    ),
    rec!(
        "slagslide",
        Flagship,
        "Diamond Triad Line Check",
        "Soundness and Bounds",
        "Maps kickable ice blocks to contiguous three-cell invariant checks.",
        "SN-P05",
        "principles/soundness.md",
        "specs/sn.md",
        "adr/0001-stage1-c11.md",
        "crates/srx-sn/src/lib.rs",
        "verification",
        "https://doi.org/10.1145/351240.351266",
        "QuickCheck (2000)",
        [
            ("Triad scan", "Check horizontal and vertical runs"),
            ("Block slide", "Stop at first solid cell"),
            ("Crush chain", "Keep board state consistent")
        ],
        "/learn/studio/",
        "Check kata 34 in Compiler Studio",
        "cargo xtask learn start 34-diamond-line-check"
    ),
    rec!(
        "slagvial",
        Flagship,
        "Capsule Rotate Fit Check",
        "Soundness and Bounds",
        "Connects twin-cell capsule rotation to occupancy and boundary preconditions.",
        "SN-P05",
        "principles/soundness.md",
        "specs/sn.md",
        "adr/0008-testing.md",
        "crates/srx-sn/src/lib.rs",
        "verification",
        "https://arxiv.org/abs/2502.09061",
        "CRANE (2025)",
        [
            ("Rotate fit", "Check second cell occupancy"),
            ("Wall kick", "Reject clip outside vial"),
            ("Match clear", "Settle free halves deterministically")
        ],
        "/learn/studio/",
        "Check kata 35 in Compiler Studio",
        "cargo xtask learn start 35-capsule-rotate-fit"
    ),
    rec!(
        "slagraid",
        Flagship,
        "Fuel Drain and Refill Step",
        "Determinism",
        "Maps canyon flight fuel burn and depot refills to bounded saturating steps.",
        "SN-P04",
        "principles/determinism.md",
        "specs/sn.md",
        "adr/0001-stage1-c11.md",
        "crates/srx-sn/src/lib.rs",
        "verification",
        "https://arxiv.org/abs/2303.05491v2",
        "Verus (2023)",
        [
            ("Fuel drain", "Floor tank cleanly at zero"),
            ("Depot refill", "Clamp tank at max capacity"),
            ("Bridge lock", "Track gate status explicitly")
        ],
        "/learn/studio/",
        "Check kata 36 in Compiler Studio",
        "cargo xtask learn start 36-fuel-burn-step"
    ),
    rec!(
        "slaglode",
        Flagship,
        "Pit Refill Timer Step",
        "Memory and Lifetimes",
        "Relates dug brick pits and guard traps to deterministic timer countdowns.",
        "SN-P08",
        "principles/regions.md",
        "specs/memory.md",
        "adr/0002-memory-model.md",
        "crates/sn-base/src/lib.rs",
        "memory",
        "https://doi.org/10.1145/3735592",
        "Tree Borrows (2025)",
        [
            ("Pit countdown", "Restore brick at zero ticks"),
            ("Trap check", "Prevent overlapping state bug"),
            ("Gold exit", "Gate exit on full collection")
        ],
        "/learn/studio/",
        "Check kata 37 in Compiler Studio",
        "cargo xtask learn start 37-pit-refill-timer"
    ),
    rec!(
        "slagrover",
        Flagship,
        "Clamped Crater Span Check",
        "Soundness and Bounds",
        "Maps lunar buggy crater jumps to clamped horizontal span bounds.",
        "SN-P05",
        "principles/soundness.md",
        "specs/sn.md",
        "adr/0001-stage1-c11.md",
        "crates/srx-sn/src/lib.rs",
        "verification",
        "https://doi.org/10.1145/351240.351266",
        "QuickCheck (2000)",
        [
            ("Crater span", "Clamp width to safe jump cap"),
            ("Twin cannon", "Bound active bolt array"),
            ("Turbo boost", "Cap scroll step delta")
        ],
        "/learn/studio/",
        "Check kata 38 in Compiler Studio",
        "cargo xtask learn start 38-crater-span-check"
    ),
    rec!(
        "slagheli",
        Flagship,
        "Safe Touchdown Speed Gate",
        "Effects and Authority",
        "Maps rescue helicopter landing limits to fail-closed velocity checks.",
        "SN-P03",
        "principles/authority.md",
        "specs/sn.md",
        "adr/0007-seam-contracts.md",
        "crates/sn-verify/src/lib.rs",
        "security",
        "https://doi.org/10.1145/54289.871709",
        "Hardy (1988)",
        [
            ("Touchdown speed", "Reject descent above threshold"),
            ("Cabin count", "Cap boarded hostage slots"),
            ("Bunker breach", "Guard damage transition")
        ],
        "/learn/studio/",
        "Check kata 39 in Compiler Studio",
        "cargo xtask learn start 39-landing-speed-check"
    ),
    rec!(
        "slaglift",
        Flagship,
        "Intel Door Quota Gate",
        "Security and Authority",
        "Maps skyscraper intel door sweeps to explicit extraction quota verification.",
        "SN-P03",
        "principles/authority.md",
        "specs/abi.md",
        "adr/0007-seam-contracts.md",
        "crates/sn-verify/src/lib.rs",
        "security",
        "https://doi.org/10.1145/361598.361623",
        "Parnas (1972)",
        [
            ("Intel door", "Record collected document once"),
            ("Exit lift", "Deny escape until quota met"),
            ("Shaft guard", "Clamp floor transition index")
        ],
        "/learn/studio/",
        "Check kata 40 in Compiler Studio",
        "cargo xtask learn start 40-intel-door-quota"
    ),
    rec!(
        "slagdive",
        Flagship,
        "Crew Manifest Cap Dive",
        "Memory and Bounds",
        "Maps submarine diver rescues and oxygen limits to fixed manifest capacity.",
        "SN-P08",
        "principles/regions.md",
        "specs/memory.md",
        "adr/0002-memory-model.md",
        "crates/sn-base/src/lib.rs",
        "memory",
        "https://doi.org/10.1006/inco.1996.2613",
        "Tofte & Talpin (1997)",
        [
            ("Crew cap", "Deny boarding above max seats"),
            ("O2 gauge", "Saturate air reserve at zero"),
            ("Surface drop", "Transfer crew atomically")
        ],
        "/learn/studio/",
        "Check kata 41 in Compiler Studio",
        "cargo xtask learn start 41-crew-manifest-cap"
    ),
    rec!(
        "slagdome",
        Flagship,
        "Defense Ring Regeneration Dome",
        "Memory and Bounds",
        "Models concentric shield rings and full-destroy regeneration checks with fixed sector bounds.",
        "SN-P08",
        "principles/regions.md",
        "specs/memory.md",
        "adr/0002-memory-model.md",
        "crates/sn-base/src/lib.rs",
        "memory",
        "https://doi.org/10.1006/inco.1996.2613",
        "Tofte & Talpin (1997)",
        [
            ("Ring sectors", "Fixed 12-slot shield array"),
            ("Zero regen", "Regenerate only when empty"),
            ("Slag Nova", "Bounded mine and ring purge")
        ],
        "/learn/studio/",
        "Check kata 42 in Compiler Studio",
        "cargo xtask learn start 42-ring-regen-check"
    ),
    rec!(
        "slagfort",
        Flagship,
        "Silo Fuel Refill Fortress",
        "Memory and Bounds",
        "Models isometric barrier gates and saturating fuel silo refills under fixed tank limits.",
        "SN-P08",
        "principles/regions.md",
        "specs/memory.md",
        "adr/0002-memory-model.md",
        "crates/sn-base/src/lib.rs",
        "memory",
        "https://doi.org/10.1006/inco.1996.2613",
        "Tofte & Talpin (1997)",
        [
            ("Silo refill", "Saturate fuel at tank cap"),
            ("Gate gap", "Check inclusive altitude band"),
            ("Slag Salvo", "Bounded near-trench purge")
        ],
        "/learn/studio/",
        "Check kata 43 in Compiler Studio",
        "cargo xtask learn start 43-silo-fuel-refill"
    ),
    rec!(
        "slagdisc",
        Flagship,
        "Parry Window Counter Boost",
        "Memory and Bounds",
        "Models dual-court light-disc parry windows and saturating speed boosts bounded by arena caps.",
        "SN-P08",
        "principles/regions.md",
        "specs/memory.md",
        "adr/0002-memory-model.md",
        "crates/sn-base/src/lib.rs",
        "memory",
        "https://doi.org/10.1006/inco.1996.2613",
        "Tofte & Talpin (1997)",
        [
            ("Parry window", "Fail-closed delta timing check"),
            ("Counter boost", "Bounded 1.5x velocity clamp"),
            ("Slag Split", "Twin piercing counter discs")
        ],
        "/learn/studio/",
        "Check kata 44 in Compiler Studio",
        "cargo xtask learn start 44-parry-window-boost"
    ),
    rec!(
        "slagchef",
        Flagship,
        "Pepper Charge Kitchen Cascade",
        "Memory and Bounds",
        "Models multi-floor slab cascades and non-underflowing pepper cloud charges.",
        "SN-P08",
        "principles/regions.md",
        "specs/memory.md",
        "adr/0002-memory-model.md",
        "crates/sn-base/src/lib.rs",
        "memory",
        "https://doi.org/10.1006/inco.1996.2613",
        "Tofte & Talpin (1997)",
        [
            ("Pepper charge", "Guard zero before decrementing"),
            ("Slab cascade", "Drop lower layers on contact"),
            ("Slag Drop", "Thermal cascade from top layer")
        ],
        "/learn/studio/",
        "Check kata 45 in Compiler Studio",
        "cargo xtask learn start 45-pepper-charge-use"
    ),
];

pub fn find_game_narrative(slug: &str) -> Option<&'static GameNarrativeRecord> {
    GAME_NARRATIVES.iter().find(|r| r.slug == slug)
}

fn doc_route(md_rel_path: &str) -> String {
    let stem = md_rel_path.strip_suffix(".md").unwrap_or(md_rel_path);
    format!("/docs/{stem}/")
}

pub fn render_game_brief(rec: &GameNarrativeRecord, href: &dyn Fn(&str) -> String) -> String {
    let mut rows = String::new();
    for (mech, inv) in rec.mechanic_map {
        rows.push_str(&format!(
            "<tr><td>{}</td><td>{}</td></tr>",
            html_escape(mech),
            html_escape(inv)
        ));
    }
    let principle_href = href(&doc_route(rec.principle_ref));
    let spec_href = href(&doc_route(rec.spec_ref));
    let adr_href = href(&doc_route(rec.adr_ref));
    let research_href = href(&format!("/docs/research/{}/", rec.research_domain));
    let crate_url = format!("{GITHUB_BLOB_BASE}{}", rec.crate_anchor);
    let cta_href = href(rec.studio_cta_href);
    format!(
        "<aside class=\"card game-brief\" aria-label=\"Engineering Brief\">\n\
<div class=\"eyebrow\">ENGINEERING BRIEF &middot; {}</div>\n\
<p><span class=\"status-pill status-pill--info\">Interactive Concept Trainer &middot; Not a Runtime Benchmark</span></p>\n\
<h2>{}</h2>\n\
<p>{}</p>\n\
<div class=\"table-scroll\"><table><thead><tr><th>Game Mechanic</th><th>Shulni Invariant</th></tr></thead><tbody>{rows}</tbody></table></div>\n\
<p class=\"muted\">Verified references: \
<a href=\"{}\">{}</a> &middot; \
<a href=\"{}\"><code>{}</code></a> &middot; \
<a href=\"{}\"><code>{}</code></a> &middot; \
<a href=\"{}\">Research: {}</a> &middot; \
<a href=\"{}\" rel=\"noopener noreferrer\">{}</a> &middot; \
<a href=\"{}\" rel=\"noopener noreferrer\"><code>{}</code></a>.</p>\n\
<div class=\"btn-row\"><a class=\"btn\" href=\"{}\">{}</a><span class=\"muted\">CLI check: <code>{}</code></span></div>\n\
</aside>\n",
        html_escape(rec.subsystem),
        html_escape(rec.domain_title),
        html_escape(rec.summary),
        html_escape(&principle_href),
        html_escape(rec.principle_id),
        html_escape(&spec_href),
        html_escape(rec.spec_ref),
        html_escape(&adr_href),
        html_escape(rec.adr_ref),
        html_escape(&research_href),
        html_escape(rec.research_domain),
        html_escape(rec.paper_url),
        html_escape(rec.paper_label),
        html_escape(&crate_url),
        html_escape(rec.crate_anchor),
        html_escape(&cta_href),
        html_escape(rec.studio_cta_label),
        html_escape(rec.cli_proof_cmd),
    )
}

pub fn validate_game_narratives(repo_root: &Path) -> Result<(), SiteError> {
    let catalog_path = repo_root.join("research/catalog.yaml");
    let catalog_bytes = crate::read_regular_capped(&catalog_path, MAX_CATALOG_BYTES)?;
    let catalog_lower = String::from_utf8(catalog_bytes)
        .map_err(|e| {
            SiteError::InvalidManifest(format!("research/catalog.yaml is not UTF-8: {e}"))
        })?
        .to_ascii_lowercase();

    let mut seen_slugs = BTreeSet::new();
    let mut flagship_count = 0usize;
    let mut arcade_count = 0usize;
    for rec in GAME_NARRATIVES {
        if rec.slug.is_empty() || !seen_slugs.insert(rec.slug) {
            return Err(SiteError::InvalidManifest(format!(
                "Duplicate or empty game narrative slug '{}'.",
                rec.slug
            )));
        }
        match rec.kind {
            GameKind::Flagship => flagship_count += 1,
            GameKind::Arcade => arcade_count += 1,
        }
        if rec.domain_title.trim().is_empty()
            || rec.subsystem.trim().is_empty()
            || rec.summary.trim().is_empty()
            || rec.principle_id.trim().is_empty()
            || rec.paper_label.trim().is_empty()
            || rec.studio_cta_label.trim().is_empty()
            || rec.cli_proof_cmd.trim().is_empty()
        {
            return Err(SiteError::InvalidManifest(format!(
                "Game narrative '{}' contains an empty required field.",
                rec.slug
            )));
        }
        if !rec.studio_cta_href.starts_with('/') || !rec.studio_cta_href.ends_with('/') {
            return Err(SiteError::InvalidManifest(format!(
                "Game narrative '{}' studio_cta_href '{}' must start and end with '/'.",
                rec.slug, rec.studio_cta_href
            )));
        }
        for rel in [
            rec.principle_ref,
            rec.spec_ref,
            rec.adr_ref,
            rec.crate_anchor,
        ] {
            if !repo_root.join(rel).is_file() {
                return Err(SiteError::InvalidManifest(format!(
                    "Game narrative '{}' references missing file '{rel}'.",
                    rec.slug
                )));
            }
        }
        let research_rel = format!("research/{}.md", rec.research_domain);
        if !repo_root.join(&research_rel).is_file() {
            return Err(SiteError::InvalidManifest(format!(
                "Game narrative '{}' references missing research domain '{research_rel}'.",
                rec.slug
            )));
        }
        let url_lower = rec.paper_url.to_ascii_lowercase();
        let valid_scheme = url_lower.starts_with("https://doi.org/")
            || url_lower.starts_with("https://arxiv.org/abs/");
        if !valid_scheme || !catalog_lower.contains(&url_lower) {
            return Err(SiteError::InvalidManifest(format!(
                "Game narrative '{}' paper_url '{}' is invalid or absent from research/catalog.yaml.",
                rec.slug, rec.paper_url
            )));
        }
    }

    if flagship_count != EXPECTED_FLAGSHIP_COUNT || arcade_count != EXPECTED_ARCADE_COUNT {
        return Err(SiteError::InvalidManifest(format!(
            "Expected {EXPECTED_FLAGSHIP_COUNT} flagship and {EXPECTED_ARCADE_COUNT} arcade narratives, found {flagship_count} and {arcade_count}."
        )));
    }
    for slug in crate::verify::flagship_slugs() {
        if find_game_narrative(slug).is_none_or(|r| r.kind != GameKind::Flagship) {
            return Err(SiteError::InvalidManifest(format!(
                "Flagship route '{slug}' is missing a GameKind::Flagship narrative record."
            )));
        }
    }
    for slug in crate::verify::arcade_slugs() {
        if find_game_narrative(slug).is_none_or(|r| r.kind != GameKind::Arcade) {
            return Err(SiteError::InvalidManifest(format!(
                "Arcade route '{slug}' is missing a GameKind::Arcade narrative record."
            )));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn repo_root() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .canonicalize()
            .unwrap_or_else(|_| PathBuf::from("../.."))
    }

    #[test]
    fn all_47_game_narratives_resolve_against_repo() -> Result<(), SiteError> {
        validate_game_narratives(&repo_root())
    }

    #[test]
    fn render_game_brief_escapes_and_emits_required_elements() -> Result<(), String> {
        for slug in ["forge", "slagdive", "effects"] {
            let rec = find_game_narrative(slug)
                .ok_or_else(|| format!("missing narrative for '{slug}'"))?;
            let html = render_game_brief(rec, &|p| format!("/shulni{p}"));
            assert!(html.contains("class=\"card game-brief\""));
            assert!(html.contains("Interactive Concept Trainer"));
            assert!(html.contains("Not a Runtime Benchmark"));
            for (mech, inv) in rec.mechanic_map {
                assert!(html.contains(mech));
                assert!(html.contains(inv));
            }
            assert!(html.contains("href=\"/shulni/docs/principles/"));
            assert!(html.contains("href=\"/shulni/docs/specs/"));
            assert!(html.contains("href=\"/shulni/docs/adr/"));
            assert!(html.contains("href=\"/shulni/docs/research/"));
            assert!(html.contains(rec.paper_url));
            assert!(html.contains(GITHUB_BLOB_BASE));
            assert!(html.contains("href=\"/shulni/learn/studio/\""));
        }
        Ok(())
    }
}
