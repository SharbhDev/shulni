//! Out-of-band FTLC Track 1 C11/C23/C++23 dev-loop benchmark (`design/rfc-ftlc-lessons.md`).
//!
//! Pure-Rust `std`-only runner comparing `clang -std=c11 -O0/-O1/-O2`, `clang -std=c23 -O0/-O2`,
//! `clang++ -std=c++23 -O0/-O2`, `gcc -O2`, and optional explicit `--ftlc-bin` /
//! `SRX_BENCH_FTLC_BIN` (`-std=c11`, `-std=c23`, `-std=c++23`) across pure-`.sn`,
//! non-crypto `TrapSink::Inline` units. Verifies every run's exit status and stdout SHA-256
//! against a `clang -std=c11 -O0` sanitizer oracle (ASan+UBSan, falling back to UBSan).
//!
//! Zero changes to `.srx/c11-toolchains.yaml`, CI gates, or `crates/srx-sn/src/c11.rs`.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

use crate::bench::{
    TempDirGuard, ensure_real_parent_dir, generate_corpus, json_str, locate_or_build_srx_sn,
    next_flag_value, parse_u64_flag, parse_usize_flag, percentile_ns, reject_symlink_or_nonfile,
    resolve_input_path, run_cmd_first_line, validate_bench_input_path, validate_bench_output_path,
    write_atomic_nofollow,
};

const MAX_DEVLOOP_ITERS: usize = 200;
const MAX_DEVLOOP_WARMUP: usize = 50;
const MIN_DEVLOOP_LOC: usize = 100;
const MAX_DEVLOOP_LOC: usize = 100_000;
const DEFAULT_DEVLOOP_ITERS: usize = 5;
const DEFAULT_DEVLOOP_WARMUP: usize = 1;
const DEFAULT_DEVLOOP_LOC: usize = 10_000;
const DEFAULT_DEVLOOP_SEED: u64 = 42;
const FTLC_SPEEDUP_KILL_FLOOR: f64 = 2.0;
const OQ5_MIN_HEADROOM_RATIO: f64 = 0.50;
const OQ5_PHASE2_DIRECT_EXEC_RATIO: f64 = 0.25;
const MAX_STDERR_CHARS: usize = 400;
const MAX_DEVLOOP_ARG_BYTES: usize = 4_096;

const SN_BASE_PKG_DRIVER_C: &str = r#"
#include <inttypes.h>
#include <stdint.h>
#include <stdio.h>
#include "sn_base.h"

static uint64_t fnv_step(uint64_t h, uint64_t v) {
    h ^= v;
    h *= 1099511628211ULL;
    return h;
}

int main(void) {
    uint64_t h = 14695981039346656037ULL;
    uint32_t self_rc = sn_sn_base_self_test();
    h = fnv_step(h, (uint64_t)self_rc);
    for (uint64_t i = 0ULL; i < 64ULL; i++) {
        uint64_t a = i * 97ULL + 13ULL;
        uint64_t b = (i % 7ULL) + 1ULL;
        srx_res_u64_math__TrapKind_t add_r = sn_math__trap_add_u64(a, b);
        srx_res_u64_math__TrapKind_t sub_r = sn_math__trap_sub_u64(a + 10ULL, i);
        srx_res_u64_math__TrapKind_t mul_r = sn_math__trap_mul_u64(a, b);
        srx_res_u64_math__TrapKind_t div_r = sn_math__trap_div_u64(a, b);
        srx_res_u64_math__TrapKind_t rem_r = sn_math__trap_rem_u64(a, b);
        h = fnv_step(h, (uint64_t)add_r.is_ok);
        h = fnv_step(h, add_r.is_ok ? add_r.data.ok : add_r.data.err);
        h = fnv_step(h, (uint64_t)sub_r.is_ok);
        h = fnv_step(h, sub_r.is_ok ? sub_r.data.ok : sub_r.data.err);
        h = fnv_step(h, (uint64_t)mul_r.is_ok);
        h = fnv_step(h, mul_r.is_ok ? mul_r.data.ok : mul_r.data.err);
        h = fnv_step(h, (uint64_t)div_r.is_ok);
        h = fnv_step(h, div_r.is_ok ? div_r.data.ok : div_r.data.err);
        h = fnv_step(h, (uint64_t)rem_r.is_ok);
        h = fnv_step(h, rem_r.is_ok ? rem_r.data.ok : rem_r.data.err);
        h = fnv_step(h, sn_math__wrap_add_u64(a, b));
        h = fnv_step(h, sn_math__wrap_sub_u64(a, b));
        h = fnv_step(h, sn_math__wrap_mul_u64(a, b));
        h = fnv_step(h, (uint64_t)sn_math__saturating_add_u32((uint32_t)a, (uint32_t)b));
        h = fnv_step(h, (uint64_t)sn_math__saturating_sub_u32((uint32_t)a, (uint32_t)b));
    }
    srx_res_u64_math__TrapKind_t ov_add = sn_math__trap_add_u64(UINT64_MAX, 1ULL);
    srx_res_u64_math__TrapKind_t ov_sub = sn_math__trap_sub_u64(0ULL, 1ULL);
    srx_res_u64_math__TrapKind_t ov_div = sn_math__trap_div_u64(42ULL, 0ULL);
    h = fnv_step(h, (uint64_t)ov_add.is_ok + 10ULL * (uint64_t)ov_sub.is_ok + 100ULL * (uint64_t)ov_div.is_ok);
    printf("unit=sn_base_pkg checksum=0x%016" PRIx64 "\n", h);
    return (self_rc == 0u && ov_add.is_ok == 0u && ov_sub.is_ok == 0u && ov_div.is_ok == 0u) ? 0 : 1;
}
"#;

const SLICE_DRIVER_C: &str = r#"
#include <inttypes.h>
#include <stdint.h>
#include <stdio.h>
#include "slice.h"

static uint64_t fnv_step(uint64_t h, uint64_t v) {
    h ^= v;
    h *= 1099511628211ULL;
    return h;
}

int main(void) {
    uint64_t h = 14695981039346656037ULL;
    srx_FrameArena256_t arena = sn_arena_new(7u);
    h = fnv_step(h, (uint64_t)sn_arena_remaining(&arena));
    srx_res_ArenaSlice_SliceError_t alloc_r = sn_arena_alloc_zeroed(&arena, 32u);
    if (alloc_r.is_ok == 0u) {
        return 1;
    }
    srx_ArenaSlice_t sl = alloc_r.data.ok;
    for (uint32_t i = 0u; i < 32u; i++) {
        srx_res_u32_SliceError_t wr = sn_arena_write_byte(&arena, sl, i, (uint8_t)(i * 3u + 5u));
        h = fnv_step(h, (uint64_t)wr.is_ok);
        srx_res_u8_SliceError_t rd = sn_arena_read_byte(&arena, sl, i);
        h = fnv_step(h, rd.is_ok ? (uint64_t)rd.data.ok : rd.data.err);
    }
    srx_res_u8_SliceError_t oob = sn_arena_read_byte(&arena, sl, 32u);
    h = fnv_step(h, (uint64_t)oob.is_ok);
    h = fnv_step(h, (uint64_t)sn_arena_remaining(&arena));
    sn_arena_reset(&arena);
    h = fnv_step(h, (uint64_t)sn_arena_remaining(&arena));
    printf("unit=sn_base_slice checksum=0x%016" PRIx64 "\n", h);
    return (oob.is_ok == 0u && sn_arena_remaining(&arena) == 256u) ? 0 : 2;
}
"#;

const LEASE_DRIVER_C: &str = r#"
#include <inttypes.h>
#include <stdint.h>
#include <stdio.h>
#include "lease.h"

static uint64_t fnv_step(uint64_t h, uint64_t v) {
    h ^= v;
    h *= 1099511628211ULL;
    return h;
}

int main(void) {
    uint64_t h = 14695981039346656037ULL;
    srx_SlabPool16_t pool = sn_slab_new(8u);
    srx_res_handle_u64_LeaseError_t a1 = sn_slab_acquire(&pool);
    srx_res_handle_u64_LeaseError_t a2 = sn_slab_acquire(&pool);
    if (a1.is_ok == 0u || a2.is_ok == 0u) {
        return 1;
    }
    uint64_t h1 = a1.data.ok;
    uint64_t h2 = a2.data.ok;
    srx_res_LeaseState_LeaseError_t s1 = sn_slab_state_of(&pool, h1);
    srx_res_u32_LeaseError_t dr = sn_slab_begin_drain(&pool, h1);
    srx_res_LeaseState_LeaseError_t s2 = sn_slab_state_of(&pool, h1);
    srx_res_u32_LeaseError_t done = sn_slab_complete_drain(&pool, h1);
    srx_res_LeaseState_LeaseError_t stale = sn_slab_state_of(&pool, h1);
    srx_res_u32_LeaseError_t rel = sn_slab_release_live(&pool, h2);
    h = fnv_step(h, s1.is_ok ? s1.data.ok : s1.data.err);
    h = fnv_step(h, (uint64_t)dr.is_ok);
    h = fnv_step(h, s2.is_ok ? s2.data.ok : s2.data.err);
    h = fnv_step(h, (uint64_t)done.is_ok);
    h = fnv_step(h, (uint64_t)stale.is_ok);
    h = fnv_step(h, (uint64_t)rel.is_ok);
    printf("unit=sn_base_lease checksum=0x%016" PRIx64 "\n", h);
    return (stale.is_ok == 0u && rel.is_ok != 0u) ? 0 : 2;
}
"#;

const FIXTURE_DRIVER_C: &str = r#"
#include <inttypes.h>
#include <stdint.h>
#include <stdio.h>
#include "fixture_10k.h"

static uint64_t fnv_step(uint64_t h, uint64_t v) {
    h ^= v;
    h *= 1099511628211ULL;
    return h;
}

int main(void) {
    uint64_t h = 14695981039346656037ULL;
    for (uint64_t i = 0ULL; i < 64ULL; i++) {
        uint64_t a = i * 131ULL + 7ULL;
        uint64_t b = i * 17ULL + 3ULL;
        h = fnv_step(h, sn_synth_0(a, b));
        h = fnv_step(h, sn_synth_1(a, b));
        h = fnv_step(h, sn_synth_2(a, b));
        h = fnv_step(h, sn_synth_3(a, b));
        h = fnv_step(h, sn_synth_4(a, b));
        h = fnv_step(h, sn_synth_5(a, b));
        h = fnv_step(h, sn_synth_6(a, b));
        h = fnv_step(h, sn_synth_7(a, b));
    }
    printf("unit=fixture_10k checksum=0x%016" PRIx64 "\n", h);
    return 0;
}
"#;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DevloopArgs {
    pub(crate) help: bool,
    pub(crate) self_test: bool,
    pub(crate) measure_link: bool,
    pub(crate) iters: usize,
    pub(crate) warmup: usize,
    pub(crate) loc: usize,
    pub(crate) seed: u64,
    pub(crate) ftlc_bin: Option<PathBuf>,
    pub(crate) srx_sn: Option<PathBuf>,
    pub(crate) json_out: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct KillGateVerdict {
    pub(crate) verdict: &'static str,
    pub(crate) speedup_vs_clang_o0: Option<f64>,
    pub(crate) reason: &'static str,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Oq5Phase0Verdict {
    pub(crate) verdict: &'static str,
    pub(crate) reason: &'static str,
    pub(crate) emit_plus_cc_p50_ms: Option<f64>,
    pub(crate) link_p50_ms: Option<f64>,
    pub(crate) total_p50_ms: Option<f64>,
    pub(crate) headroom_ratio: Option<f64>,
    pub(crate) link_ratio: Option<f64>,
    pub(crate) phase2_direct_exec_eligible: bool,
}

#[derive(Debug, Clone, Copy)]
struct PercentileTriplet {
    p50_ms: f64,
    p95_ms: f64,
    p99_ms: f64,
}

impl PercentileTriplet {
    fn from_ns(samples: &[u128]) -> Self {
        Self {
            p50_ms: percentile_ns(samples, 50),
            p95_ms: percentile_ns(samples, 95),
            p99_ms: percentile_ns(samples, 99),
        }
    }
}

#[derive(Debug, Clone)]
struct DecomposedPhase0Inputs<'a> {
    srx_sn_bin: &'a Path,
    clang_bin: &'a str,
    fixture_sn: &'a Path,
    driver_c: &'a Path,
    work_dir: &'a Path,
    oracle_sha256: &'a str,
    warmup: usize,
    iters: usize,
}

#[derive(Debug, Clone)]
struct DecomposedPhase0Outcome {
    emit_c11: PercentileTriplet,
    cc_o0: PercentileTriplet,
    emit_plus_cc: PercentileTriplet,
    link_t1: PercentileTriplet,
    exec_first: PercentileTriplet,
    exec_warm: PercentileTriplet,
    total_first: PercentileTriplet,
    total_warm: PercentileTriplet,
}

#[derive(Debug, Clone, Copy)]
struct Phase0RefLanes {
    clang_c11_o1_total_p50_ms: Option<f64>,
    clang_c11_o1_run_p50_ms: Option<f64>,
    clang_c11_o2_total_p50_ms: Option<f64>,
    clang_c11_o2_run_p50_ms: Option<f64>,
}

#[derive(Debug, Clone)]
struct LinkFloorInputs<'a> {
    clang_bin: &'a str,
    abi_dir: &'a Path,
    unit_c: &'a Path,
    driver_c: &'a Path,
    unit_o: &'a Path,
    driver_o: &'a Path,
    bin_path: &'a Path,
    oracle_sha256: &'a str,
    warmup: usize,
    iters: usize,
}

#[derive(Debug, Clone)]
struct LaneSpec {
    id: &'static str,
    bin: String,
    args: Vec<String>,
    use_cpp_ext: bool,
    optional_ftlc: bool,
}

#[derive(Debug, Clone)]
struct LaneOutcome {
    status: &'static str,
    compile_p50_ms: Option<f64>,
    compile_p95_ms: Option<f64>,
    compile_p99_ms: Option<f64>,
    run_p50_ms: Option<f64>,
    run_p95_ms: Option<f64>,
    run_p99_ms: Option<f64>,
    total_p50_ms: Option<f64>,
    total_p95_ms: Option<f64>,
    total_p99_ms: Option<f64>,
    checksum_ok: bool,
    detail: Option<String>,
}

fn truncate_and_sanitize(raw: &str) -> String {
    let max_bytes = MAX_STDERR_CHARS.saturating_mul(4).saturating_add(64);
    let scrubbed = crate::scrub_terminal_text(raw, max_bytes, false);
    let mut out = String::new();
    let mut char_truncated = false;
    for (idx, ch) in scrubbed.trim().chars().enumerate() {
        if idx >= MAX_STDERR_CHARS {
            char_truncated = true;
            break;
        }
        if crate::is_control_or_invisible(ch) {
            out.push(' ');
        } else {
            out.push(ch);
        }
    }
    if char_truncated || scrubbed.len() >= max_bytes {
        out.push_str("...");
    }
    out
}

fn is_system_root_symlink(path: &Path) -> bool {
    #[cfg(target_os = "macos")]
    {
        matches!(path.to_str(), Some("/var" | "/tmp" | "/etc"))
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = path;
        false
    }
}

fn validate_ftlc_bin(path: &Path) -> Result<PathBuf, String> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        for ancestor in parent.ancestors() {
            if ancestor.as_os_str().is_empty()
                || ancestor.parent().is_none()
                || is_system_root_symlink(ancestor)
            {
                continue;
            }
            if let Ok(meta) = fs::symlink_metadata(ancestor)
                && (crate::is_symlink_or_reparse(&meta) || !meta.file_type().is_dir())
            {
                return Err(format!(
                    "ftlc binary ancestor '{}' must be a regular non-symlink directory",
                    ancestor.display()
                ));
            }
        }
    }
    reject_symlink_or_nonfile(path)?;
    if !path.is_file() {
        return Err(format!(
            "ftlc binary '{}' does not exist or is not a regular file",
            path.display()
        ));
    }
    Ok(path.to_path_buf())
}

pub(crate) fn parse_devloop_args(
    repo_root: &Path,
    args: &[String],
    env_ftlc: Option<&str>,
) -> Result<DevloopArgs, String> {
    let mut parsed = DevloopArgs {
        help: false,
        self_test: false,
        measure_link: false,
        iters: DEFAULT_DEVLOOP_ITERS,
        warmup: DEFAULT_DEVLOOP_WARMUP,
        loc: DEFAULT_DEVLOOP_LOC,
        seed: DEFAULT_DEVLOOP_SEED,
        ftlc_bin: None,
        srx_sn: None,
        json_out: None,
    };
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    let mut i = 0;
    while i < args.len() {
        let flag = args[i].as_str();
        match flag {
            "-h" | "--help" => {
                parsed.help = true;
                return Ok(parsed);
            }
            "--self-test" => {
                if !seen.insert(flag) {
                    return Err("Duplicate c11-devloop flag: '--self-test'".to_owned());
                }
                parsed.self_test = true;
            }
            "--measure-link" => {
                if !seen.insert(flag) {
                    return Err("Duplicate c11-devloop flag: '--measure-link'".to_owned());
                }
                parsed.measure_link = true;
            }
            "--iters" => {
                if !seen.insert(flag) {
                    return Err("Duplicate c11-devloop flag: '--iters'".to_owned());
                }
                let raw = next_flag_value(args, &mut i, "--iters")?;
                let val = parse_usize_flag(&raw, "--iters")?;
                if val == 0 || val > MAX_DEVLOOP_ITERS {
                    return Err(format!("--iters must be in 1..={MAX_DEVLOOP_ITERS}"));
                }
                parsed.iters = val;
            }
            "--warmup" => {
                if !seen.insert(flag) {
                    return Err("Duplicate c11-devloop flag: '--warmup'".to_owned());
                }
                let raw = next_flag_value(args, &mut i, "--warmup")?;
                let val = parse_usize_flag(&raw, "--warmup")?;
                if val > MAX_DEVLOOP_WARMUP {
                    return Err(format!("--warmup must be <= {MAX_DEVLOOP_WARMUP}"));
                }
                parsed.warmup = val;
            }
            "--loc" => {
                if !seen.insert(flag) {
                    return Err("Duplicate c11-devloop flag: '--loc'".to_owned());
                }
                let raw = next_flag_value(args, &mut i, "--loc")?;
                let val = parse_usize_flag(&raw, "--loc")?;
                if !(MIN_DEVLOOP_LOC..=MAX_DEVLOOP_LOC).contains(&val) {
                    return Err(format!(
                        "--loc must be in {MIN_DEVLOOP_LOC}..={MAX_DEVLOOP_LOC}"
                    ));
                }
                parsed.loc = val;
            }
            "--seed" => {
                if !seen.insert(flag) {
                    return Err("Duplicate c11-devloop flag: '--seed'".to_owned());
                }
                let raw = next_flag_value(args, &mut i, "--seed")?;
                parsed.seed = parse_u64_flag(&raw, "--seed")?;
            }
            "--ftlc-bin" => {
                if !seen.insert(flag) {
                    return Err("Duplicate c11-devloop flag: '--ftlc-bin'".to_owned());
                }
                let raw = next_flag_value(args, &mut i, "--ftlc-bin")?;
                validate_bench_input_path(flag, &raw)?;
                parsed.ftlc_bin = Some(PathBuf::from(raw));
            }
            "--srx-sn" => {
                if !seen.insert(flag) {
                    return Err("Duplicate c11-devloop flag: '--srx-sn'".to_owned());
                }
                let raw = next_flag_value(args, &mut i, "--srx-sn")?;
                validate_bench_input_path(flag, &raw)?;
                parsed.srx_sn = Some(resolve_input_path(repo_root, &raw));
            }
            "--json-out" => {
                if !seen.insert(flag) {
                    return Err("Duplicate c11-devloop flag: '--json-out'".to_owned());
                }
                let raw = next_flag_value(args, &mut i, "--json-out")?;
                validate_bench_output_path("--json-out", &raw)?;
                parsed.json_out = Some(PathBuf::from(raw));
            }
            other => {
                let safe = crate::scrub_terminal_text(other, 64, false);
                return Err(format!("Unknown c11-devloop flag: '{safe}'"));
            }
        }
        i += 1;
    }

    if parsed.ftlc_bin.is_none()
        && let Some(raw_env) = env_ftlc
    {
        if raw_env.len() > MAX_DEVLOOP_ARG_BYTES
            || raw_env.chars().any(crate::is_control_or_invisible)
        {
            return Err(
                "invalid SRX_BENCH_FTLC_BIN: oversized or contains forbidden control/invisible characters"
                    .to_owned(),
            );
        }
        let trimmed = raw_env.trim();
        if trimmed.starts_with('-') {
            return Err("invalid SRX_BENCH_FTLC_BIN: must not start with '-'".to_owned());
        }
        if !trimmed.is_empty() {
            parsed.ftlc_bin = Some(PathBuf::from(trimmed));
        }
    }

    Ok(parsed)
}

/// Evaluates the explicit Track 1 kill gate (`design/rfc-ftlc-lessons.md`).
pub(crate) fn evaluate_ftlc_kill_gate(
    clang_o0_fixture_p50_ms: f64,
    ftlc_fixture_p50_ms: Option<f64>,
    ftlc_all_units_parity_ok: bool,
) -> KillGateVerdict {
    let Some(ftlc_p50) = ftlc_fixture_p50_ms else {
        return KillGateVerdict {
            verdict: "unmeasured",
            speedup_vs_clang_o0: None,
            reason: "ftlc_bin_not_supplied",
        };
    };
    if !ftlc_all_units_parity_ok {
        return KillGateVerdict {
            verdict: "kill",
            speedup_vs_clang_o0: None,
            reason: "compile_error_or_oracle_checksum_mismatch",
        };
    }
    if !clang_o0_fixture_p50_ms.is_finite()
        || clang_o0_fixture_p50_ms <= 0.0
        || !ftlc_p50.is_finite()
        || ftlc_p50 < 0.0
    {
        return KillGateVerdict {
            verdict: "kill",
            speedup_vs_clang_o0: None,
            reason: "invalid_non_finite_timing",
        };
    }
    let speedup = clang_o0_fixture_p50_ms / ftlc_p50.max(0.001);
    if speedup >= FTLC_SPEEDUP_KILL_FLOOR {
        KillGateVerdict {
            verdict: "pass",
            speedup_vs_clang_o0: Some(speedup),
            reason: "meets_2x_floor_with_oracle_parity",
        }
    } else {
        KillGateVerdict {
            verdict: "kill",
            speedup_vs_clang_o0: Some(speedup),
            reason: "speedup_below_2x_floor",
        }
    }
}

/// Evaluates the `OQ-5` Phase 0 pre-codegen headroom gate (`design/rfc-oq5-backend-tier3.md`).
pub(crate) fn evaluate_oq5_phase0_gate(
    emit_plus_cc_p50_ms: f64,
    link_p50_ms: f64,
    total_p50_ms: f64,
) -> Oq5Phase0Verdict {
    if !emit_plus_cc_p50_ms.is_finite()
        || !link_p50_ms.is_finite()
        || !total_p50_ms.is_finite()
        || emit_plus_cc_p50_ms < 0.0
        || link_p50_ms < 0.0
        || total_p50_ms <= 0.0
        || emit_plus_cc_p50_ms > total_p50_ms
        || link_p50_ms > total_p50_ms
    {
        return Oq5Phase0Verdict {
            verdict: "no_go",
            reason: "invalid_non_finite_timing",
            emit_plus_cc_p50_ms: None,
            link_p50_ms: None,
            total_p50_ms: None,
            headroom_ratio: None,
            link_ratio: None,
            phase2_direct_exec_eligible: false,
        };
    }
    let headroom_ratio = emit_plus_cc_p50_ms / total_p50_ms;
    let link_ratio = link_p50_ms / total_p50_ms;
    let phase2_direct_exec_eligible = link_ratio >= OQ5_PHASE2_DIRECT_EXEC_RATIO;
    if headroom_ratio <= OQ5_MIN_HEADROOM_RATIO {
        return Oq5Phase0Verdict {
            verdict: "no_go",
            reason: "headroom_le_50pct_blocks_2x",
            emit_plus_cc_p50_ms: Some(emit_plus_cc_p50_ms),
            link_p50_ms: Some(link_p50_ms),
            total_p50_ms: Some(total_p50_ms),
            headroom_ratio: Some(headroom_ratio),
            link_ratio: Some(link_ratio),
            phase2_direct_exec_eligible,
        };
    }
    Oq5Phase0Verdict {
        verdict: "go",
        reason: "meets_oq5_phase0_headroom",
        emit_plus_cc_p50_ms: Some(emit_plus_cc_p50_ms),
        link_p50_ms: Some(link_p50_ms),
        total_p50_ms: Some(total_p50_ms),
        headroom_ratio: Some(headroom_ratio),
        link_ratio: Some(link_ratio),
        phase2_direct_exec_eligible,
    }
}

fn format_opt_f64_json(val: Option<f64>) -> String {
    match val {
        Some(v) if v.is_finite() => format!("{v:.3}"),
        _ => "null".to_owned(),
    }
}

fn format_opt_ratio_json(val: Option<f64>) -> String {
    match val {
        Some(v) if v.is_finite() => format!("{v:.4}"),
        _ => "null".to_owned(),
    }
}

fn format_triplet_fields_json(prefix: &str, t: PercentileTriplet) -> String {
    format!(
        "\"{prefix}_p50_ms\": {:.3}, \"{prefix}_p95_ms\": {:.3}, \"{prefix}_p99_ms\": {:.3}",
        t.p50_ms, t.p95_ms, t.p99_ms
    )
}

fn format_oq5_verdict_json(v: &Oq5Phase0Verdict) -> String {
    format!(
        "{{\"verdict\": {}, \"reason\": {}, \
         \"emit_plus_cc_p50_ms\": {}, \"link_p50_ms\": {}, \"total_p50_ms\": {}, \
         \"headroom_ratio\": {}, \"link_ratio\": {}, \
         \"min_headroom_ratio\": {:.2}, \
         \"phase2_direct_exec_ratio\": {:.2}, \"phase2_direct_exec_eligible\": {}}}",
        json_str(v.verdict),
        json_str(v.reason),
        format_opt_f64_json(v.emit_plus_cc_p50_ms),
        format_opt_f64_json(v.link_p50_ms),
        format_opt_f64_json(v.total_p50_ms),
        format_opt_ratio_json(v.headroom_ratio),
        format_opt_ratio_json(v.link_ratio),
        OQ5_MIN_HEADROOM_RATIO,
        OQ5_PHASE2_DIRECT_EXEC_RATIO,
        v.phase2_direct_exec_eligible
    )
}

fn probe_oracle_sanitizer(clang_bin: &str, tmp_dir: &Path) -> &'static [&'static str] {
    let probe_c = tmp_dir.join("san_probe.c");
    let probe_bin = tmp_dir.join(format!("san_probe{}", std::env::consts::EXE_SUFFIX));
    if write_atomic_nofollow(&probe_c, b"int main(void) { return 0; }\n").is_err() {
        return &["-fsanitize=undefined", "-fno-sanitize-recover=all"];
    }
    let asan_ubsan = [
        "-std=c11",
        "-O0",
        "-fsanitize=address,undefined",
        "-fno-sanitize-recover=all",
    ];
    let ok = Command::new(clang_bin)
        .args(asan_ubsan)
        .arg(&probe_c)
        .arg("-o")
        .arg(&probe_bin)
        .output()
        .is_ok_and(|o| o.status.success());
    let _ = fs::remove_file(&probe_c);
    let _ = fs::remove_file(&probe_bin);
    if ok {
        &["-fsanitize=address,undefined", "-fno-sanitize-recover=all"]
    } else {
        &["-fsanitize=undefined", "-fno-sanitize-recover=all"]
    }
}

fn emit_unit(
    srx_sn_bin: &Path,
    src_path: &Path,
    out_dir: &Path,
    abi_dir: &Path,
    is_pkg: bool,
) -> Result<(), String> {
    crate::ensure_safe_dir_nofollow(out_dir)?;
    crate::ensure_safe_dir_nofollow(abi_dir)?;
    let mut cmd = Command::new(srx_sn_bin);
    if is_pkg {
        cmd.args([
            "pkg-emit-c11",
            "--trap-sink",
            "inline",
            "--locked",
            "--out-dir",
        ]);
    } else {
        cmd.args(["emit-c11", "--trap-sink", "inline", "--out-dir"]);
    }
    let out = cmd
        .arg(out_dir)
        .arg("--abi-dir")
        .arg(abi_dir)
        .arg(src_path)
        .output()
        .map_err(|e| format!("spawn srx-sn emit: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "srx-sn emit failed on '{}': {}",
            src_path.display(),
            truncate_and_sanitize(&String::from_utf8_lossy(&out.stderr))
        ));
    }
    Ok(())
}

fn compile_and_run_once(
    spec: &LaneSpec,
    abi_dir: &Path,
    unit_c: &Path,
    driver_c: &Path,
    bin_path: &Path,
) -> Result<(u128, u128, Vec<u8>), (bool, String)> {
    let mut cmd = Command::new(&spec.bin);
    cmd.args(&spec.args)
        .arg("-I")
        .arg(abi_dir)
        .arg(unit_c)
        .arg(driver_c)
        .arg("-o")
        .arg(bin_path);
    let t0 = Instant::now();
    let cc_out = cmd
        .output()
        .map_err(|e| (true, format!("spawn '{}': {e}", spec.bin)))?;
    let compile_ns = t0.elapsed().as_nanos();
    if !cc_out.status.success() {
        return Err((
            true,
            truncate_and_sanitize(&String::from_utf8_lossy(&cc_out.stderr)),
        ));
    }
    let t1 = Instant::now();
    let run_out = Command::new(bin_path)
        .output()
        .map_err(|e| (false, format!("spawn '{}': {e}", bin_path.display())))?;
    let run_ns = t1.elapsed().as_nanos();
    if !run_out.status.success() {
        return Err((
            false,
            format!(
                "exit {:?}: {}",
                run_out.status.code(),
                truncate_and_sanitize(&String::from_utf8_lossy(&run_out.stderr))
            ),
        ));
    }
    Ok((compile_ns, run_ns, run_out.stdout))
}

fn compile_to_object(
    clang_bin: &str,
    abi_dir: &Path,
    src_c: &Path,
    obj_path: &Path,
) -> Result<(), String> {
    let cc_out = Command::new(clang_bin)
        .args([
            "-std=c11",
            "-O0",
            "-Wall",
            "-Wextra",
            "-pedantic-errors",
            "-Werror",
            "-ffp-contract=off",
            "-I",
        ])
        .arg(abi_dir)
        .arg("-c")
        .arg(src_c)
        .arg("-o")
        .arg(obj_path)
        .output()
        .map_err(|e| format!("spawn '{clang_bin}' -c: {e}"))?;
    if !cc_out.status.success() {
        return Err(truncate_and_sanitize(&String::from_utf8_lossy(
            &cc_out.stderr,
        )));
    }
    Ok(())
}

fn link_and_run_once(
    clang_bin: &str,
    unit_o: &Path,
    driver_o: &Path,
    bin_path: &Path,
) -> Result<(u128, u128, Vec<u8>), String> {
    let t0 = Instant::now();
    let ld_out = Command::new(clang_bin)
        .arg(unit_o)
        .arg(driver_o)
        .arg("-o")
        .arg(bin_path)
        .output()
        .map_err(|e| format!("spawn '{clang_bin}' link: {e}"))?;
    let link_ns = t0.elapsed().as_nanos();
    if !ld_out.status.success() {
        return Err(format!(
            "link failed: {}",
            truncate_and_sanitize(&String::from_utf8_lossy(&ld_out.stderr))
        ));
    }
    let t1 = Instant::now();
    let run_out = Command::new(bin_path)
        .output()
        .map_err(|e| format!("spawn '{}': {e}", bin_path.display()))?;
    let run_ns = t1.elapsed().as_nanos();
    if !run_out.status.success() {
        return Err(format!(
            "exit {:?}: {}",
            run_out.status.code(),
            truncate_and_sanitize(&String::from_utf8_lossy(&run_out.stderr))
        ));
    }
    Ok((link_ns, run_ns, run_out.stdout))
}

fn measure_link_floor_lane(inputs: &LinkFloorInputs<'_>) -> Result<LaneOutcome, String> {
    compile_to_object(
        inputs.clang_bin,
        inputs.abi_dir,
        inputs.unit_c,
        inputs.unit_o,
    )?;
    compile_to_object(
        inputs.clang_bin,
        inputs.abi_dir,
        inputs.driver_c,
        inputs.driver_o,
    )?;

    for _ in 0..inputs.warmup {
        let (_l_ns, _r_ns, stdout) = link_and_run_once(
            inputs.clang_bin,
            inputs.unit_o,
            inputs.driver_o,
            inputs.bin_path,
        )?;
        let got = crate::sha256::sha256_hex(&stdout);
        if got != inputs.oracle_sha256 {
            return Err(format!(
                "lane 'os_link_c11_o0' checksum mismatch: expected {}, got {got}",
                inputs.oracle_sha256
            ));
        }
    }

    let mut link_ns = Vec::with_capacity(inputs.iters);
    let mut run_ns = Vec::with_capacity(inputs.iters);
    let mut total_ns = Vec::with_capacity(inputs.iters);
    for _ in 0..inputs.iters {
        let (l_ns, r_ns, stdout) = link_and_run_once(
            inputs.clang_bin,
            inputs.unit_o,
            inputs.driver_o,
            inputs.bin_path,
        )?;
        let got = crate::sha256::sha256_hex(&stdout);
        if got != inputs.oracle_sha256 {
            return Err(format!(
                "lane 'os_link_c11_o0' checksum mismatch: expected {}, got {got}",
                inputs.oracle_sha256
            ));
        }
        link_ns.push(l_ns);
        run_ns.push(r_ns);
        total_ns.push(l_ns.saturating_add(r_ns));
    }

    Ok(LaneOutcome {
        status: "ok",
        compile_p50_ms: Some(percentile_ns(&link_ns, 50)),
        compile_p95_ms: Some(percentile_ns(&link_ns, 95)),
        compile_p99_ms: Some(percentile_ns(&link_ns, 99)),
        run_p50_ms: Some(percentile_ns(&run_ns, 50)),
        run_p95_ms: Some(percentile_ns(&run_ns, 95)),
        run_p99_ms: Some(percentile_ns(&run_ns, 99)),
        total_p50_ms: Some(percentile_ns(&total_ns, 50)),
        total_p95_ms: Some(percentile_ns(&total_ns, 95)),
        total_p99_ms: Some(percentile_ns(&total_ns, 99)),
        checksum_ok: true,
        detail: None,
    })
}

fn run_binary_timed(bin_path: &Path, oracle_sha256: &str, label: &str) -> Result<u128, String> {
    let t0 = Instant::now();
    let run_out = Command::new(bin_path)
        .output()
        .map_err(|e| format!("spawn '{}': {e}", bin_path.display()))?;
    let run_ns = t0.elapsed().as_nanos();
    if !run_out.status.success() {
        return Err(format!(
            "{label} exit {:?}: {}",
            run_out.status.code(),
            truncate_and_sanitize(&String::from_utf8_lossy(&run_out.stderr))
        ));
    }
    let got = crate::sha256::sha256_hex(&run_out.stdout);
    if got != oracle_sha256 {
        return Err(format!(
            "{label} checksum mismatch: expected {oracle_sha256}, got {got}"
        ));
    }
    Ok(run_ns)
}

fn measure_oq5_decomposed_c11_o0(
    inputs: &DecomposedPhase0Inputs<'_>,
) -> Result<DecomposedPhase0Outcome, String> {
    let prep_out = inputs.work_dir.join("prep_out");
    let prep_abi = inputs.work_dir.join("prep_abi");
    let iter_out = inputs.work_dir.join("iter_out");
    let iter_abi = inputs.work_dir.join("iter_abi");
    let unit_c = iter_out.join("fixture_10k.c");
    let unit_o = inputs.work_dir.join("fixture_10k.o");
    let driver_o = inputs.work_dir.join("driver.o");
    let bin_path = inputs
        .work_dir
        .join(format!("decomposed_bin{}", std::env::consts::EXE_SUFFIX));

    // Pre-emit fixture_10k.h and pre-compile driver.c once before timed iterations.
    emit_unit(
        inputs.srx_sn_bin,
        inputs.fixture_sn,
        &prep_out,
        &prep_abi,
        false,
    )?;
    compile_to_object(inputs.clang_bin, &prep_abi, inputs.driver_c, &driver_o)?;

    let mut emit_ns = Vec::with_capacity(inputs.iters);
    let mut cc_o0_ns = Vec::with_capacity(inputs.iters);
    let mut emit_plus_cc_ns = Vec::with_capacity(inputs.iters);
    let mut link_ns = Vec::with_capacity(inputs.iters);
    let mut exec_first_ns = Vec::with_capacity(inputs.iters);
    let mut exec_warm_ns = Vec::with_capacity(inputs.iters);
    let mut total_first_ns = Vec::with_capacity(inputs.iters);
    let mut total_warm_ns = Vec::with_capacity(inputs.iters);

    let total_passes = inputs.warmup.saturating_add(inputs.iters);
    for idx in 0..total_passes {
        let _ = fs::remove_file(&unit_c);
        let _ = fs::remove_file(&unit_o);
        let _ = fs::remove_file(&bin_path);

        let t_emit = Instant::now();
        emit_unit(
            inputs.srx_sn_bin,
            inputs.fixture_sn,
            &iter_out,
            &iter_abi,
            false,
        )?;
        let e_ns = t_emit.elapsed().as_nanos();

        let t_cc = Instant::now();
        compile_to_object(inputs.clang_bin, &iter_abi, &unit_c, &unit_o)?;
        let c_ns = t_cc.elapsed().as_nanos();

        let t_link = Instant::now();
        let ld_out = Command::new(inputs.clang_bin)
            .arg(&unit_o)
            .arg(&driver_o)
            .arg("-o")
            .arg(&bin_path)
            .output()
            .map_err(|e| format!("spawn '{}' link: {e}", inputs.clang_bin))?;
        let l_ns = t_link.elapsed().as_nanos();
        if !ld_out.status.success() {
            return Err(format!(
                "oq5 decomposed link failed: {}",
                truncate_and_sanitize(&String::from_utf8_lossy(&ld_out.stderr))
            ));
        }

        let r_first_ns = run_binary_timed(&bin_path, inputs.oracle_sha256, "oq5 exec_first")?;
        let r_warm_ns = run_binary_timed(&bin_path, inputs.oracle_sha256, "oq5 exec_warm")?;

        if idx >= inputs.warmup {
            let ec_ns = e_ns.saturating_add(c_ns);
            emit_ns.push(e_ns);
            cc_o0_ns.push(c_ns);
            emit_plus_cc_ns.push(ec_ns);
            link_ns.push(l_ns);
            exec_first_ns.push(r_first_ns);
            exec_warm_ns.push(r_warm_ns);
            total_first_ns.push(ec_ns.saturating_add(l_ns).saturating_add(r_first_ns));
            total_warm_ns.push(ec_ns.saturating_add(l_ns).saturating_add(r_warm_ns));
        }
    }

    Ok(DecomposedPhase0Outcome {
        emit_c11: PercentileTriplet::from_ns(&emit_ns),
        cc_o0: PercentileTriplet::from_ns(&cc_o0_ns),
        emit_plus_cc: PercentileTriplet::from_ns(&emit_plus_cc_ns),
        link_t1: PercentileTriplet::from_ns(&link_ns),
        exec_first: PercentileTriplet::from_ns(&exec_first_ns),
        exec_warm: PercentileTriplet::from_ns(&exec_warm_ns),
        total_first: PercentileTriplet::from_ns(&total_first_ns),
        total_warm: PercentileTriplet::from_ns(&total_warm_ns),
    })
}

fn format_oq5_phase0_json(
    decomposed: Option<&DecomposedPhase0Outcome>,
    refs: Phase0RefLanes,
    measure_link: bool,
) -> String {
    if !measure_link {
        return "{\"verdict\": \"unmeasured\", \"reason\": \"measure_link_not_enabled\"}"
            .to_owned();
    }
    let Some(d) = decomposed else {
        return "{\"verdict\": \"unmeasured\", \"reason\": \"fixture_10k_missing\"}".to_owned();
    };
    let checkpoint0_first_exec = evaluate_oq5_phase0_gate(
        d.emit_plus_cc.p50_ms,
        d.link_t1.p50_ms,
        d.total_first.p50_ms,
    );
    let warm_exec_ref =
        evaluate_oq5_phase0_gate(d.emit_plus_cc.p50_ms, d.link_t1.p50_ms, d.total_warm.p50_ms);
    let governs_v1 = cfg!(all(target_os = "linux", target_arch = "aarch64"));
    format!(
        "{{\n    \"fixture_unit\": \"fixture_10k\",\n    \
         \"driver_c_precompiled\": true,\n    \
         \"platform_governs_v1\": {governs_v1},\n    \
         {},\n    {},\n    {},\n    {},\n    {},\n    {},\n    {},\n    {},\n    \
         \"clang_c11_o1_total_p50_ms\": {}, \"clang_c11_o1_run_p50_ms\": {},\n    \
         \"clang_c11_o2_total_p50_ms\": {}, \"clang_c11_o2_run_p50_ms\": {},\n    \
         \"checkpoint0_first_exec_gate\": {},\n    \
         \"warm_exec_reference_gate\": {}\n  }}",
        format_triplet_fields_json("t_emit_c11", d.emit_c11),
        format_triplet_fields_json("t_cc_o0", d.cc_o0),
        format_triplet_fields_json("t_emit_plus_cc", d.emit_plus_cc),
        format_triplet_fields_json("t_link_t1", d.link_t1),
        format_triplet_fields_json("t_exec_first", d.exec_first),
        format_triplet_fields_json("t_exec_warm", d.exec_warm),
        format_triplet_fields_json("t_total_first", d.total_first),
        format_triplet_fields_json("t_total_warm", d.total_warm),
        format_opt_f64_json(refs.clang_c11_o1_total_p50_ms),
        format_opt_f64_json(refs.clang_c11_o1_run_p50_ms),
        format_opt_f64_json(refs.clang_c11_o2_total_p50_ms),
        format_opt_f64_json(refs.clang_c11_o2_run_p50_ms),
        format_oq5_verdict_json(&checkpoint0_first_exec),
        format_oq5_verdict_json(&warm_exec_ref)
    )
}

#[allow(clippy::too_many_arguments)]
fn measure_lane(
    spec: &LaneSpec,
    abi_dir: &Path,
    unit_c: &Path,
    driver_c: &Path,
    bin_path: &Path,
    oracle_sha256: &str,
    warmup: usize,
    iters: usize,
) -> Result<LaneOutcome, String> {
    for _ in 0..warmup {
        match compile_and_run_once(spec, abi_dir, unit_c, driver_c, bin_path) {
            Ok((_c, _r, stdout)) => {
                let got = crate::sha256::sha256_hex(&stdout);
                if got != oracle_sha256 {
                    if spec.optional_ftlc {
                        return Ok(LaneOutcome {
                            status: "checksum_mismatch",
                            compile_p50_ms: None,
                            compile_p95_ms: None,
                            compile_p99_ms: None,
                            run_p50_ms: None,
                            run_p95_ms: None,
                            run_p99_ms: None,
                            total_p50_ms: None,
                            total_p95_ms: None,
                            total_p99_ms: None,
                            checksum_ok: false,
                            detail: Some(format!("expected {oracle_sha256}, got {got}")),
                        });
                    }
                    return Err(format!(
                        "lane '{}' checksum mismatch: expected {oracle_sha256}, got {got}",
                        spec.id
                    ));
                }
            }
            Err((is_compile, msg)) => {
                if spec.optional_ftlc {
                    return Ok(LaneOutcome {
                        status: if is_compile {
                            "compile_error"
                        } else {
                            "runtime_error"
                        },
                        compile_p50_ms: None,
                        compile_p95_ms: None,
                        compile_p99_ms: None,
                        run_p50_ms: None,
                        run_p95_ms: None,
                        run_p99_ms: None,
                        total_p50_ms: None,
                        total_p95_ms: None,
                        total_p99_ms: None,
                        checksum_ok: false,
                        detail: Some(msg),
                    });
                }
                return Err(format!("lane '{}' failed: {msg}", spec.id));
            }
        }
    }

    let mut compile_ns = Vec::with_capacity(iters);
    let mut run_ns = Vec::with_capacity(iters);
    let mut total_ns = Vec::with_capacity(iters);
    for _ in 0..iters {
        match compile_and_run_once(spec, abi_dir, unit_c, driver_c, bin_path) {
            Ok((c_ns, r_ns, stdout)) => {
                let got = crate::sha256::sha256_hex(&stdout);
                if got != oracle_sha256 {
                    if spec.optional_ftlc {
                        return Ok(LaneOutcome {
                            status: "checksum_mismatch",
                            compile_p50_ms: None,
                            compile_p95_ms: None,
                            compile_p99_ms: None,
                            run_p50_ms: None,
                            run_p95_ms: None,
                            run_p99_ms: None,
                            total_p50_ms: None,
                            total_p95_ms: None,
                            total_p99_ms: None,
                            checksum_ok: false,
                            detail: Some(format!("expected {oracle_sha256}, got {got}")),
                        });
                    }
                    return Err(format!(
                        "lane '{}' checksum mismatch: expected {oracle_sha256}, got {got}",
                        spec.id
                    ));
                }
                compile_ns.push(c_ns);
                run_ns.push(r_ns);
                total_ns.push(c_ns.saturating_add(r_ns));
            }
            Err((is_compile, msg)) => {
                if spec.optional_ftlc {
                    return Ok(LaneOutcome {
                        status: if is_compile {
                            "compile_error"
                        } else {
                            "runtime_error"
                        },
                        compile_p50_ms: None,
                        compile_p95_ms: None,
                        compile_p99_ms: None,
                        run_p50_ms: None,
                        run_p95_ms: None,
                        run_p99_ms: None,
                        total_p50_ms: None,
                        total_p95_ms: None,
                        total_p99_ms: None,
                        checksum_ok: false,
                        detail: Some(msg),
                    });
                }
                return Err(format!("lane '{}' failed: {msg}", spec.id));
            }
        }
    }

    Ok(LaneOutcome {
        status: "ok",
        compile_p50_ms: Some(percentile_ns(&compile_ns, 50)),
        compile_p95_ms: Some(percentile_ns(&compile_ns, 95)),
        compile_p99_ms: Some(percentile_ns(&compile_ns, 99)),
        run_p50_ms: Some(percentile_ns(&run_ns, 50)),
        run_p95_ms: Some(percentile_ns(&run_ns, 95)),
        run_p99_ms: Some(percentile_ns(&run_ns, 99)),
        total_p50_ms: Some(percentile_ns(&total_ns, 50)),
        total_p95_ms: Some(percentile_ns(&total_ns, 95)),
        total_p99_ms: Some(percentile_ns(&total_ns, 99)),
        checksum_ok: true,
        detail: None,
    })
}

fn format_lane_json(outcome: &LaneOutcome) -> String {
    if outcome.status != "ok" {
        let detail = outcome.detail.as_deref().unwrap_or("");
        return format!(
            "{{\"status\": {}, \"checksum_ok\": {}, \"detail\": {}}}",
            json_str(outcome.status),
            outcome.checksum_ok,
            json_str(detail)
        );
    }
    format!(
        "{{\"status\": \"ok\", \"checksum_ok\": true, \
         \"compile_p50_ms\": {:.3}, \"compile_p95_ms\": {:.3}, \"compile_p99_ms\": {:.3}, \
         \"run_p50_ms\": {:.3}, \"run_p95_ms\": {:.3}, \"run_p99_ms\": {:.3}, \
         \"total_p50_ms\": {:.3}, \"total_p95_ms\": {:.3}, \"total_p99_ms\": {:.3}}}",
        outcome.compile_p50_ms.unwrap_or(0.0),
        outcome.compile_p95_ms.unwrap_or(0.0),
        outcome.compile_p99_ms.unwrap_or(0.0),
        outcome.run_p50_ms.unwrap_or(0.0),
        outcome.run_p95_ms.unwrap_or(0.0),
        outcome.run_p99_ms.unwrap_or(0.0),
        outcome.total_p50_ms.unwrap_or(0.0),
        outcome.total_p95_ms.unwrap_or(0.0),
        outcome.total_p99_ms.unwrap_or(0.0)
    )
}

fn format_verdict_json(v: &KillGateVerdict) -> String {
    let speedup_json = match v.speedup_vs_clang_o0 {
        Some(s) if s.is_finite() => format!("{s:.3}"),
        _ => "null".to_owned(),
    };
    format!(
        "{{\"verdict\": {}, \"speedup_vs_clang_o0\": {}, \"kill_floor\": {:.1}, \"reason\": {}}}",
        json_str(v.verdict),
        speedup_json,
        FTLC_SPEEDUP_KILL_FLOOR,
        json_str(v.reason)
    )
}

fn run_devloop_self_test() -> Result<(), String> {
    let pass = evaluate_ftlc_kill_gate(100.0, Some(40.0), true);
    if pass.verdict != "pass" || pass.speedup_vs_clang_o0.is_none() {
        return Err(format!("self-test failed: expected pass, got {pass:?}"));
    }
    let slow = evaluate_ftlc_kill_gate(100.0, Some(60.0), true);
    if slow.verdict != "kill" || slow.reason != "speedup_below_2x_floor" {
        return Err(format!(
            "self-test failed: expected slow kill, got {slow:?}"
        ));
    }
    let bad = evaluate_ftlc_kill_gate(100.0, Some(10.0), false);
    if bad.verdict != "kill" || bad.reason != "compile_error_or_oracle_checksum_mismatch" {
        return Err(format!(
            "self-test failed: expected parity kill, got {bad:?}"
        ));
    }
    let unm = evaluate_ftlc_kill_gate(100.0, None, true);
    if unm.verdict != "unmeasured" || unm.speedup_vs_clang_o0.is_some() {
        return Err(format!(
            "self-test failed: expected unmeasured, got {unm:?}"
        ));
    }
    let oq5_go = evaluate_oq5_phase0_gate(200.0, 40.0, 300.0);
    if oq5_go.verdict != "go" || oq5_go.phase2_direct_exec_eligible {
        return Err(format!("self-test failed: expected oq5 go, got {oq5_go:?}"));
    }
    let oq5_direct = evaluate_oq5_phase0_gate(180.0, 90.0, 300.0);
    if oq5_direct.verdict != "go" || !oq5_direct.phase2_direct_exec_eligible {
        return Err(format!(
            "self-test failed: expected oq5 go+direct, got {oq5_direct:?}"
        ));
    }
    let oq5_exact = evaluate_oq5_phase0_gate(150.0, 50.0, 300.0);
    if oq5_exact.verdict != "no_go" || oq5_exact.reason != "headroom_le_50pct_blocks_2x" {
        return Err(format!(
            "self-test failed: expected oq5 exact 50pct no_go, got {oq5_exact:?}"
        ));
    }
    let oq5_low = evaluate_oq5_phase0_gate(120.0, 40.0, 300.0);
    if oq5_low.verdict != "no_go" || oq5_low.reason != "headroom_le_50pct_blocks_2x" {
        return Err(format!(
            "self-test failed: expected oq5 low headroom no_go, got {oq5_low:?}"
        ));
    }
    Ok(())
}

/// Entry point for `cargo xtask bench c11-devloop`.
pub fn run_c11_devloop(repo_root: &Path, args: &[String]) -> Result<(), String> {
    let env_ftlc = match std::env::var("SRX_BENCH_FTLC_BIN") {
        Ok(v) => Some(v),
        Err(std::env::VarError::NotPresent) => None,
        Err(std::env::VarError::NotUnicode(_)) => {
            return Err("invalid non-UTF-8 SRX_BENCH_FTLC_BIN".to_owned());
        }
    };
    let cfg = parse_devloop_args(repo_root, args, env_ftlc.as_deref())?;
    if cfg.help {
        println!(
            "Usage: cargo xtask bench c11-devloop [--self-test] [--measure-link] [--iters <n>] [--warmup <n>] [--loc <n>] [--seed <n>] [--ftlc-bin <path>] [--srx-sn <bin>] [--json-out <path>]"
        );
        return Ok(());
    }
    if cfg.self_test {
        run_devloop_self_test()?;
        println!("{{\"status\": \"ok\", \"self_test\": \"passed\"}}");
        return Ok(());
    }

    let ftlc_path = match cfg.ftlc_bin.as_deref() {
        Some(p) => Some(validate_ftlc_bin(p)?),
        None => None,
    };

    let Some(clang_path) = crate::g2::find_in_path("clang") else {
        println!(
            "{{\"status\": \"unmeasured\", \"reason\": \"clang not found\", \
             \"kill_gate\": {{\"ftlc_c11\": {{\"verdict\": \"unmeasured\"}}, \"ftlc_c23\": {{\"verdict\": \"unmeasured\"}}, \"ftlc_cpp23\": {{\"verdict\": \"unmeasured\"}}}}, \
             \"oq5_phase0\": {{\"verdict\": \"unmeasured\"}}}}"
        );
        return Ok(());
    };
    let clangxx_path = crate::g2::find_in_path("clang++");
    let gcc_path = crate::g2::find_in_path("gcc");
    let clang_bin = clang_path.to_string_lossy().into_owned();
    let clang_ver = run_cmd_first_line(&clang_bin, &["--version"]);
    let clangxx_ver = clangxx_path
        .as_deref()
        .map(|p| run_cmd_first_line(&p.to_string_lossy(), &["--version"]))
        .unwrap_or_else(|| "unmeasured".to_owned());
    let gcc_ver = gcc_path
        .as_deref()
        .map(|p| run_cmd_first_line(&p.to_string_lossy(), &["--version"]))
        .unwrap_or_else(|| "unmeasured".to_owned());
    let ftlc_ver = ftlc_path
        .as_deref()
        .map(|p| run_cmd_first_line(&p.to_string_lossy(), &["--version"]))
        .unwrap_or_else(|| "unmeasured".to_owned());

    let srx_sn_bin = locate_or_build_srx_sn(repo_root, cfg.srx_sn.as_deref())?;
    let tmp = TempDirGuard::create("shulni-c11-devloop")?;
    let san_flags = probe_oracle_sanitizer(&clang_bin, tmp.path());
    let san_label = san_flags.join(" ");

    let fixture_sn = tmp.path().join("fixture_10k.sn");
    write_atomic_nofollow(&fixture_sn, generate_corpus(cfg.loc, cfg.seed).as_bytes())?;

    let units: [(&str, &str, PathBuf, &str, bool); 4] = [
        (
            "sn_base_pkg",
            "sn_base",
            repo_root.join("stdlib/sn-base/sn.toml"),
            SN_BASE_PKG_DRIVER_C,
            true,
        ),
        (
            "sn_base_slice",
            "slice",
            repo_root.join("stdlib/sn-base/src/slice.sn"),
            SLICE_DRIVER_C,
            false,
        ),
        (
            "sn_base_lease",
            "lease",
            repo_root.join("stdlib/sn-base/src/lease.sn"),
            LEASE_DRIVER_C,
            false,
        ),
        (
            "fixture_10k",
            "fixture_10k",
            fixture_sn,
            FIXTURE_DRIVER_C,
            false,
        ),
    ];

    let mut lanes = vec![
        LaneSpec {
            id: "clang_c11_o0",
            bin: clang_bin.clone(),
            args: vec![
                "-std=c11".to_owned(),
                "-O0".to_owned(),
                "-Wall".to_owned(),
                "-Wextra".to_owned(),
                "-pedantic-errors".to_owned(),
                "-Werror".to_owned(),
                "-ffp-contract=off".to_owned(),
            ],
            use_cpp_ext: false,
            optional_ftlc: false,
        },
        LaneSpec {
            id: "clang_c11_o1",
            bin: clang_bin.clone(),
            args: vec![
                "-std=c11".to_owned(),
                "-O1".to_owned(),
                "-Wall".to_owned(),
                "-Wextra".to_owned(),
                "-pedantic-errors".to_owned(),
                "-Werror".to_owned(),
                "-ffp-contract=off".to_owned(),
            ],
            use_cpp_ext: false,
            optional_ftlc: false,
        },
        LaneSpec {
            id: "clang_c11_o2",
            bin: clang_bin.clone(),
            args: vec![
                "-std=c11".to_owned(),
                "-O2".to_owned(),
                "-Wall".to_owned(),
                "-Wextra".to_owned(),
                "-pedantic-errors".to_owned(),
                "-Werror".to_owned(),
                "-ffp-contract=off".to_owned(),
            ],
            use_cpp_ext: false,
            optional_ftlc: false,
        },
        LaneSpec {
            id: "clang_c23_o0",
            bin: clang_bin.clone(),
            args: vec![
                "-std=c23".to_owned(),
                "-O0".to_owned(),
                "-Wall".to_owned(),
                "-Wextra".to_owned(),
                "-pedantic-errors".to_owned(),
                "-Werror".to_owned(),
                "-ffp-contract=off".to_owned(),
            ],
            use_cpp_ext: false,
            optional_ftlc: false,
        },
        LaneSpec {
            id: "clang_c23_o2",
            bin: clang_bin.clone(),
            args: vec![
                "-std=c23".to_owned(),
                "-O2".to_owned(),
                "-Wall".to_owned(),
                "-Wextra".to_owned(),
                "-pedantic-errors".to_owned(),
                "-Werror".to_owned(),
                "-ffp-contract=off".to_owned(),
            ],
            use_cpp_ext: false,
            optional_ftlc: false,
        },
    ];
    if let Some(ref cxp) = clangxx_path {
        let cxb = cxp.to_string_lossy().into_owned();
        lanes.push(LaneSpec {
            id: "clangxx_cpp23_o0",
            bin: cxb.clone(),
            args: vec![
                "-std=c++23".to_owned(),
                "-fno-exceptions".to_owned(),
                "-fno-rtti".to_owned(),
                "-O0".to_owned(),
                "-Wall".to_owned(),
                "-Wextra".to_owned(),
                "-pedantic-errors".to_owned(),
                "-Werror".to_owned(),
                "-ffp-contract=off".to_owned(),
            ],
            use_cpp_ext: true,
            optional_ftlc: false,
        });
        lanes.push(LaneSpec {
            id: "clangxx_cpp23_o2",
            bin: cxb,
            args: vec![
                "-std=c++23".to_owned(),
                "-fno-exceptions".to_owned(),
                "-fno-rtti".to_owned(),
                "-O2".to_owned(),
                "-Wall".to_owned(),
                "-Wextra".to_owned(),
                "-pedantic-errors".to_owned(),
                "-Werror".to_owned(),
                "-ffp-contract=off".to_owned(),
            ],
            use_cpp_ext: true,
            optional_ftlc: false,
        });
    }
    if let Some(ref gp) = gcc_path {
        lanes.push(LaneSpec {
            id: "gcc_c11_o2",
            bin: gp.to_string_lossy().into_owned(),
            args: vec![
                "-std=c11".to_owned(),
                "-O2".to_owned(),
                "-Wall".to_owned(),
                "-Wextra".to_owned(),
                "-pedantic-errors".to_owned(),
                "-Werror".to_owned(),
                "-ffp-contract=off".to_owned(),
            ],
            use_cpp_ext: false,
            optional_ftlc: false,
        });
    }
    if let Some(ref fp) = ftlc_path {
        let fb = fp.to_string_lossy().into_owned();
        lanes.push(LaneSpec {
            id: "ftlc_c11",
            bin: fb.clone(),
            args: vec!["-std=c11".to_owned()],
            use_cpp_ext: false,
            optional_ftlc: true,
        });
        lanes.push(LaneSpec {
            id: "ftlc_c23",
            bin: fb.clone(),
            args: vec!["-std=c23".to_owned()],
            use_cpp_ext: false,
            optional_ftlc: true,
        });
        lanes.push(LaneSpec {
            id: "ftlc_cpp23",
            bin: fb,
            args: vec!["-std=c++23".to_owned()],
            use_cpp_ext: true,
            optional_ftlc: true,
        });
    }

    let mut oracle_args: Vec<String> = vec![
        "-std=c11".to_owned(),
        "-O0".to_owned(),
        "-Wall".to_owned(),
        "-Wextra".to_owned(),
        "-pedantic-errors".to_owned(),
        "-Werror".to_owned(),
    ];
    for fl in san_flags {
        oracle_args.push((*fl).to_owned());
    }
    let oracle_spec = LaneSpec {
        id: "oracle",
        bin: clang_bin.clone(),
        args: oracle_args,
        use_cpp_ext: false,
        optional_ftlc: false,
    };

    let mut unit_reports = Vec::with_capacity(units.len());
    let mut clang_o0_fixture_p50_ms: f64 = 0.0;
    let mut oq5_decomposed_outcome: Option<DecomposedPhase0Outcome> = None;
    let mut oq5_ref_lanes = Phase0RefLanes {
        clang_c11_o1_total_p50_ms: None,
        clang_c11_o1_run_p50_ms: None,
        clang_c11_o2_total_p50_ms: None,
        clang_c11_o2_run_p50_ms: None,
    };
    let mut ftlc_c11_fixture_p50_ms: Option<f64> = None;
    let mut ftlc_c23_fixture_p50_ms: Option<f64> = None;
    let mut ftlc_cpp23_fixture_p50_ms: Option<f64> = None;
    let mut ftlc_c11_all_ok = ftlc_path.is_some();
    let mut ftlc_c23_all_ok = ftlc_path.is_some();
    let mut ftlc_cpp23_all_ok = ftlc_path.is_some();

    for (name, stem, src_path, driver_src, is_pkg) in &units {
        let unit_dir = tmp.path().join(name);
        let out_dir = unit_dir.join("out");
        let abi_dir = unit_dir.join("abi");
        emit_unit(&srx_sn_bin, src_path, &out_dir, &abi_dir, *is_pkg)?;
        let unit_c = out_dir.join(format!("{stem}.c"));
        const MAX_EMITTED_C_BYTES: u64 = 64 * 1024 * 1024;
        let unit_cc = out_dir.join(format!("{stem}.cc"));
        let unit_src = crate::read_regular_utf8_capped(&unit_c, MAX_EMITTED_C_BYTES)
            .map_err(|e| format!("read '{}': {e}", unit_c.display()))?;
        write_atomic_nofollow(&unit_cc, unit_src.as_bytes())?;
        let driver_c = unit_dir.join("driver.c");
        let driver_cc = unit_dir.join("driver.cc");
        write_atomic_nofollow(&driver_c, driver_src.as_bytes())?;
        write_atomic_nofollow(&driver_cc, driver_src.as_bytes())?;

        let oracle_bin = unit_dir.join(format!("oracle_bin{}", std::env::consts::EXE_SUFFIX));
        let (_oc, _or, oracle_stdout) =
            compile_and_run_once(&oracle_spec, &abi_dir, &unit_c, &driver_c, &oracle_bin)
                .map_err(|(_, msg)| format!("oracle failed for '{name}': {msg}"))?;
        let oracle_sha256 = crate::sha256::sha256_hex(&oracle_stdout);
        let oracle_line = String::from_utf8_lossy(&oracle_stdout).trim().to_owned();

        let mut lane_entries = Vec::new();
        for spec in &lanes {
            let bin = unit_dir.join(format!("{}{}", spec.id, std::env::consts::EXE_SUFFIX));
            let (src_u, src_d) = if spec.use_cpp_ext {
                (&unit_cc, &driver_cc)
            } else {
                (&unit_c, &driver_c)
            };
            let outcome = measure_lane(
                spec,
                &abi_dir,
                src_u,
                src_d,
                &bin,
                &oracle_sha256,
                cfg.warmup,
                cfg.iters,
            )?;
            if *name == "fixture_10k" {
                match spec.id {
                    "clang_c11_o0" => {
                        clang_o0_fixture_p50_ms = outcome.total_p50_ms.unwrap_or(0.0);
                    }
                    "clang_c11_o1" => {
                        oq5_ref_lanes.clang_c11_o1_total_p50_ms = outcome.total_p50_ms;
                        oq5_ref_lanes.clang_c11_o1_run_p50_ms = outcome.run_p50_ms;
                    }
                    "clang_c11_o2" => {
                        oq5_ref_lanes.clang_c11_o2_total_p50_ms = outcome.total_p50_ms;
                        oq5_ref_lanes.clang_c11_o2_run_p50_ms = outcome.run_p50_ms;
                    }
                    "ftlc_c11" => ftlc_c11_fixture_p50_ms = outcome.total_p50_ms,
                    "ftlc_c23" => ftlc_c23_fixture_p50_ms = outcome.total_p50_ms,
                    "ftlc_cpp23" => ftlc_cpp23_fixture_p50_ms = outcome.total_p50_ms,
                    _ => {}
                }
            }
            if spec.id == "ftlc_c11" && !outcome.checksum_ok {
                ftlc_c11_all_ok = false;
            }
            if spec.id == "ftlc_c23" && !outcome.checksum_ok {
                ftlc_c23_all_ok = false;
            }
            if spec.id == "ftlc_cpp23" && !outcome.checksum_ok {
                ftlc_cpp23_all_ok = false;
            }
            lane_entries.push(format!(
                "      {}: {}",
                json_str(spec.id),
                format_lane_json(&outcome)
            ));
        }
        if clangxx_path.is_none() {
            lane_entries
                .push("      \"clangxx_cpp23_o0\": {\"status\": \"unmeasured\"}".to_owned());
            lane_entries
                .push("      \"clangxx_cpp23_o2\": {\"status\": \"unmeasured\"}".to_owned());
        }
        if gcc_path.is_none() {
            lane_entries.push("      \"gcc_c11_o2\": {\"status\": \"unmeasured\"}".to_owned());
        }
        if ftlc_path.is_none() {
            lane_entries.push("      \"ftlc_c11\": {\"status\": \"unmeasured\"}".to_owned());
            lane_entries.push("      \"ftlc_c23\": {\"status\": \"unmeasured\"}".to_owned());
            lane_entries.push("      \"ftlc_cpp23\": {\"status\": \"unmeasured\"}".to_owned());
        }

        if cfg.measure_link {
            let link_inputs = LinkFloorInputs {
                clang_bin: &clang_bin,
                abi_dir: &abi_dir,
                unit_c: &unit_c,
                driver_c: &driver_c,
                unit_o: &unit_dir.join(format!("{stem}.o")),
                driver_o: &unit_dir.join("driver.o"),
                bin_path: &unit_dir.join(format!("os_link_c11_o0{}", std::env::consts::EXE_SUFFIX)),
                oracle_sha256: &oracle_sha256,
                warmup: cfg.warmup,
                iters: cfg.iters,
            };
            let link_outcome = measure_link_floor_lane(&link_inputs)?;
            lane_entries.push(format!(
                "      \"os_link_c11_o0\": {}",
                format_lane_json(&link_outcome)
            ));
            if *name == "fixture_10k" {
                let decomp_dir = unit_dir.join("oq5_decomposed");
                crate::ensure_safe_dir_nofollow(&decomp_dir)?;
                let decomp_inputs = DecomposedPhase0Inputs {
                    srx_sn_bin: &srx_sn_bin,
                    clang_bin: &clang_bin,
                    fixture_sn: src_path,
                    driver_c: &driver_c,
                    work_dir: &decomp_dir,
                    oracle_sha256: &oracle_sha256,
                    warmup: cfg.warmup,
                    iters: cfg.iters,
                };
                oq5_decomposed_outcome = Some(measure_oq5_decomposed_c11_o0(&decomp_inputs)?);
            }
        } else {
            lane_entries.push("      \"os_link_c11_o0\": {\"status\": \"unmeasured\"}".to_owned());
        }

        unit_reports.push(format!(
            "    {}: {{\n      \"oracle_sha256\": {},\n      \"oracle_line\": {},\n      \"lanes\": {{\n{}\n      }}\n    }}",
            json_str(name),
            json_str(&oracle_sha256),
            json_str(&oracle_line),
            lane_entries.join(",\n")
        ));
    }

    let c11_verdict = evaluate_ftlc_kill_gate(
        clang_o0_fixture_p50_ms,
        ftlc_c11_fixture_p50_ms,
        ftlc_c11_all_ok,
    );
    let c23_verdict = evaluate_ftlc_kill_gate(
        clang_o0_fixture_p50_ms,
        ftlc_c23_fixture_p50_ms,
        ftlc_c23_all_ok,
    );
    let cpp23_verdict = evaluate_ftlc_kill_gate(
        clang_o0_fixture_p50_ms,
        ftlc_cpp23_fixture_p50_ms,
        ftlc_cpp23_all_ok,
    );

    let mut report = String::new();
    let _ = writeln!(report, "{{");
    let _ = writeln!(report, "  \"status\": \"ok\",");
    let _ = writeln!(report, "  \"metadata\": {{");
    let _ = writeln!(
        report,
        "    \"platform\": {},",
        json_str(&format!(
            "{}-{}",
            std::env::consts::OS,
            std::env::consts::ARCH
        ))
    );
    let _ = writeln!(
        report,
        "    \"arch\": {},",
        json_str(std::env::consts::ARCH)
    );
    let _ = writeln!(report, "    \"clang_version\": {},", json_str(&clang_ver));
    let _ = writeln!(
        report,
        "    \"clangxx_version\": {},",
        json_str(&clangxx_ver)
    );
    let _ = writeln!(report, "    \"gcc_version\": {},", json_str(&gcc_ver));
    let _ = writeln!(report, "    \"ftlc_version\": {},", json_str(&ftlc_ver));
    let _ = writeln!(
        report,
        "    \"oracle_sanitizer\": {},",
        json_str(&san_label)
    );
    let _ = writeln!(report, "    \"loc\": {},", cfg.loc);
    let _ = writeln!(report, "    \"seed\": {},", cfg.seed);
    let _ = writeln!(report, "    \"warmup\": {},", cfg.warmup);
    let _ = writeln!(report, "    \"iters\": {}", cfg.iters);
    let _ = writeln!(report, "  }},");
    let _ = writeln!(
        report,
        "  \"units\": {{\n{}\n  }},",
        unit_reports.join(",\n")
    );
    let _ = writeln!(report, "  \"kill_gate\": {{");
    let _ = writeln!(
        report,
        "    \"ftlc_c11\": {},",
        format_verdict_json(&c11_verdict)
    );
    let _ = writeln!(
        report,
        "    \"ftlc_c23\": {},",
        format_verdict_json(&c23_verdict)
    );
    let _ = writeln!(
        report,
        "    \"ftlc_cpp23\": {}",
        format_verdict_json(&cpp23_verdict)
    );
    let _ = writeln!(report, "  }},");
    let _ = writeln!(
        report,
        "  \"oq5_phase0\": {}",
        format_oq5_phase0_json(
            oq5_decomposed_outcome.as_ref(),
            oq5_ref_lanes,
            cfg.measure_link
        )
    );
    let _ = write!(report, "}}");

    if let Some(path) = cfg.json_out {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            ensure_real_parent_dir(parent)?;
        }
        write_atomic_nofollow(&path, format!("{report}\n").as_bytes())
            .map_err(|e| format!("failed writing '{}': {e}", path.display()))?;
    }
    println!("{report}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn devloop_kill_gate_pass_kill_and_unmeasured() {
        let pass = evaluate_ftlc_kill_gate(120.0, Some(50.0), true);
        assert_eq!(pass.verdict, "pass");
        assert!(pass.speedup_vs_clang_o0.is_some_and(|s| s >= 2.0));

        let slow = evaluate_ftlc_kill_gate(100.0, Some(55.0), true);
        assert_eq!(slow.verdict, "kill");
        assert_eq!(slow.reason, "speedup_below_2x_floor");

        let parity_fail = evaluate_ftlc_kill_gate(100.0, Some(10.0), false);
        assert_eq!(parity_fail.verdict, "kill");
        assert_eq!(
            parity_fail.reason,
            "compile_error_or_oracle_checksum_mismatch"
        );

        let unmeasured = evaluate_ftlc_kill_gate(100.0, None, true);
        assert_eq!(unmeasured.verdict, "unmeasured");
        assert!(unmeasured.speedup_vs_clang_o0.is_none());
    }

    #[test]
    fn devloop_cli_parser_rejects_duplicates_bounds_signed_and_controls() {
        let root = Path::new(".");
        assert!(parse_devloop_args(root, &["--iters".to_owned(), "0".to_owned()], None).is_err());
        assert!(parse_devloop_args(root, &["--iters".to_owned(), "201".to_owned()], None).is_err());
        assert!(parse_devloop_args(root, &["--iters".to_owned(), "+3".to_owned()], None).is_err());
        assert!(parse_devloop_args(root, &["--warmup".to_owned(), "51".to_owned()], None).is_err());
        assert!(parse_devloop_args(root, &["--loc".to_owned(), "99".to_owned()], None).is_err());
        assert!(
            parse_devloop_args(root, &["--loc".to_owned(), "100001".to_owned()], None).is_err()
        );
        assert!(
            parse_devloop_args(
                root,
                &[
                    "--seed".to_owned(),
                    "1".to_owned(),
                    "--seed".to_owned(),
                    "2".to_owned()
                ],
                None
            )
            .is_err()
        );
        assert!(
            parse_devloop_args(
                root,
                &["--ftlc-bin".to_owned(), "a\u{202E}ftlc".to_owned()],
                None
            )
            .is_err()
        );
        assert!(parse_devloop_args(root, &[], Some("ftlc\n")).is_err());
        assert!(parse_devloop_args(root, &["--bogus".to_owned()], None).is_err());
        for bad_out in ["../escape.json", "CON.json", "dir/COM0.json"] {
            assert!(
                parse_devloop_args(root, &["--json-out".to_owned(), bad_out.to_owned()], None)
                    .is_err(),
                "expected rejection for --json-out {bad_out:?}"
            );
        }
        let flag_err = parse_devloop_args(root, &["--\x1b[31mSRX-SECRET:dl_tok".to_owned()], None)
            .err()
            .unwrap_or_default();
        assert!(!flag_err.contains('\x1b'), "raw ESC leaked: {flag_err}");
        assert!(!flag_err.contains("dl_tok"), "secret leaked: {flag_err}");
        assert!(
            flag_err.contains("[REDACTED:K-INV-12]"),
            "expected redaction: {flag_err}"
        );

        let env_ok = parse_devloop_args(root, &[], Some("/opt/bin/ftlc")).ok();
        assert_eq!(
            env_ok.and_then(|c| c.ftlc_bin),
            Some(PathBuf::from("/opt/bin/ftlc"))
        );

        let ml_default = parse_devloop_args(root, &[], None).ok();
        assert_eq!(ml_default.map(|c| c.measure_link), Some(false));
        let ml_ok = parse_devloop_args(root, &["--measure-link".to_owned()], None).ok();
        assert_eq!(ml_ok.map(|c| c.measure_link), Some(true));
        assert!(
            parse_devloop_args(
                root,
                &["--measure-link".to_owned(), "--measure-link".to_owned()],
                None
            )
            .is_err()
        );
    }

    #[test]
    fn devloop_rejects_symlink_and_missing_ftlc_bin() -> Result<(), String> {
        let dir = TempDirGuard::create("sn-devloop-ftlc")?;
        let missing = dir.path().join("no_such_ftlc");
        assert!(validate_ftlc_bin(&missing).is_err());

        let real = dir.path().join("ftlc_real");
        write_atomic_nofollow(&real, b"stub")?;
        assert!(validate_ftlc_bin(&real).is_ok());

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let link = dir.path().join("ftlc_link");
            symlink(&real, &link).map_err(|e| e.to_string())?;
            assert!(validate_ftlc_bin(&link).is_err());
        }
        Ok(())
    }

    #[test]
    fn devloop_self_test_passes() -> Result<(), String> {
        run_devloop_self_test()
    }

    #[test]
    fn devloop_sanitizes_ansi_secrets_non_finite_json_and_path_bounds() -> Result<(), String> {
        let clean = truncate_and_sanitize(
            "err \x1b[31mred\x1b[0m \u{009B}2J SRX-PQC-SK1:secret99 Bearer tok123 ghp_deadbeef",
        );
        assert!(!clean.contains('\x1b'));
        assert!(!clean.contains('\u{009B}'));
        assert!(!clean.contains("secret99"));
        assert!(!clean.contains("tok123"));
        assert!(!clean.contains("deadbeef"));
        assert!(clean.contains("[REDACTED:K-INV-12]"));

        for (base, ftlc) in [
            (f64::NAN, Some(10.0)),
            (f64::INFINITY, Some(10.0)),
            (0.0, Some(10.0)),
            (100.0, Some(f64::NAN)),
            (100.0, Some(f64::INFINITY)),
        ] {
            let v = evaluate_ftlc_kill_gate(base, ftlc, true);
            assert_eq!(v.verdict, "kill");
            assert_eq!(v.reason, "invalid_non_finite_timing");
            let j = format_verdict_json(&v);
            assert!(j.contains("\"speedup_vs_clang_o0\": null"));
        }

        let root = Path::new(".");
        let huge = "a".repeat(MAX_DEVLOOP_ARG_BYTES + 1);
        assert!(
            parse_devloop_args(root, &["--ftlc-bin".to_owned(), "-bad".to_owned()], None).is_err()
        );
        assert!(parse_devloop_args(root, &["--ftlc-bin".to_owned(), huge.clone()], None).is_err());
        assert!(parse_devloop_args(root, &["--json-out".to_owned(), huge.clone()], None).is_err());
        assert!(parse_devloop_args(root, &[], Some(&huge)).is_err());

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let dir = TempDirGuard::create("sn-devloop-symparent")?;
            let real_dir = dir.path().join("real");
            let link_dir = dir.path().join("link");
            fs::create_dir_all(&real_dir).map_err(|e| e.to_string())?;
            let real_bin = real_dir.join("ftlc");
            write_atomic_nofollow(&real_bin, b"stub")?;
            symlink(&real_dir, &link_dir).map_err(|e| e.to_string())?;
            assert!(validate_ftlc_bin(&link_dir.join("ftlc")).is_err());
        }
        Ok(())
    }

    #[test]
    fn oq5_phase0_gate_covers_go_direct_exec_no_go_and_non_finite() {
        let go_no_direct = evaluate_oq5_phase0_gate(200.0, 40.0, 300.0);
        assert_eq!(go_no_direct.verdict, "go");
        assert_eq!(go_no_direct.reason, "meets_oq5_phase0_headroom");
        assert!(!go_no_direct.phase2_direct_exec_eligible);
        assert!(
            go_no_direct
                .headroom_ratio
                .is_some_and(|r| (r - (200.0 / 300.0)).abs() < 1e-9)
        );
        assert!(
            go_no_direct
                .link_ratio
                .is_some_and(|r| (r - (40.0 / 300.0)).abs() < 1e-9)
        );

        let go_direct = evaluate_oq5_phase0_gate(180.0, 90.0, 300.0);
        assert_eq!(go_direct.verdict, "go");
        assert_eq!(go_direct.reason, "meets_oq5_phase0_headroom");
        assert!(go_direct.phase2_direct_exec_eligible);

        let exact_half = evaluate_oq5_phase0_gate(150.0, 50.0, 300.0);
        assert_eq!(exact_half.verdict, "no_go");
        assert_eq!(exact_half.reason, "headroom_le_50pct_blocks_2x");
        assert!(!exact_half.phase2_direct_exec_eligible);

        let low_headroom = evaluate_oq5_phase0_gate(120.0, 80.0, 300.0);
        assert_eq!(low_headroom.verdict, "no_go");
        assert_eq!(low_headroom.reason, "headroom_le_50pct_blocks_2x");
        assert!(low_headroom.phase2_direct_exec_eligible);

        for (emit_cc, link, total) in [
            (f64::NAN, 20.0, 300.0),
            (f64::INFINITY, 20.0, 300.0),
            (-1.0, 20.0, 300.0),
            (200.0, f64::NAN, 300.0),
            (200.0, f64::INFINITY, 300.0),
            (200.0, -1.0, 300.0),
            (200.0, 20.0, 0.0),
            (200.0, 20.0, -10.0),
            (200.0, 20.0, f64::NAN),
            (301.0, 20.0, 300.0),
            (200.0, 301.0, 300.0),
        ] {
            let v = evaluate_oq5_phase0_gate(emit_cc, link, total);
            assert_eq!(v.verdict, "no_go");
            assert_eq!(v.reason, "invalid_non_finite_timing");
            assert!(!v.phase2_direct_exec_eligible);
            let j = format_oq5_verdict_json(&v);
            assert!(j.contains("\"emit_plus_cc_p50_ms\": null"));
            assert!(j.contains("\"link_p50_ms\": null"));
            assert!(j.contains("\"total_p50_ms\": null"));
            assert!(j.contains("\"headroom_ratio\": null"));
            assert!(j.contains("\"link_ratio\": null"));
            assert!(!j.contains("NaN"));
            assert!(!j.contains("inf"));
        }
    }

    #[test]
    fn devloop_truncate_and_sanitize_blocks_cr_zwsp_vs_split_secrets() {
        let clean = truncate_and_sanitize(
            "SRX-PQC-\rSK1:cr_devloop SRX-PQC-\u{200B}SK1:zwsp_devloop Bea\u{FE0F}rer vs_devloop",
        );
        for forbidden in [
            "\r",
            "\u{200B}",
            "\u{FE0F}",
            "cr_devloop",
            "zwsp_devloop",
            "vs_devloop",
        ] {
            assert!(
                !clean.contains(forbidden),
                "unexpected {forbidden:?} in {clean:?}"
            );
        }
        assert_eq!(clean.matches("[REDACTED:K-INV-12]").count(), 3);
    }
}
