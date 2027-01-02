//! Batched differential soundness runner comparing `Verify Lane V1` (`Proved`) against
//! `Backend Tier 1` strict ISO C11 + UBSan execution and optional stratified live `cvc5`/`z3`
//! `QF_BV` cross-checking (`Verify Lane V2` Phase 3).

use crate::cvc5::{DEFAULT_RLIMIT, DEFAULT_TIMEOUT_MS, SolverAnswer, run_smt2_query};
use crate::smt2::emit_source_smt2;
use crate::{VerifyConfig, VerifyLane, VerifyVerdict, verify_source};
use srx_sn::c11::{C11Options, ContractMode, emit_c11_with_options};
use srx_sn::ir::TargetProfile;
use std::collections::BTreeMap;
use std::fs::{self, DirBuilder};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const BATCH_SIZE: usize = 500;
const CASE_KIND_COUNT: usize = 185;

const PRELUDE_FN_COUNT: usize = 31;
const PRELUDE: &str = "\
const CONST_M8: U8 = ~0
const CONST_S5: I64 = 5
const CONST_U8_ONE: U8 = 1
const CONST_K1: U64 = 1
const CONST_FWD_ZERO: U64 = CONST_BIN_ZERO
const CONST_BIN_ZERO: U64 = 1 - 1
const CONST_U8_MAX: U8 = 255
const CONST_U8_WRAP_ZERO: U8 = wrap_add(CONST_U8_MAX, 1)
const CONST_BOOM_DIV: U64 = 1 / 0
const CONST_BOOM_SHL: U64 = CONST_K1 << 64
const CONST_BOOM_ADD: U8 = CONST_U8_MAX + 1
const CONST_BOOM_ARR: [U8; 2] = [1 / 0, 2]

pub struct BoxVal {
    val: U32,
}

pub struct BoxU8 {
    x: U8,
}

pub struct PairB {
    b: U64,
}

pub enum Msg {
    Byte(U8),
    Neg(I8),
    Empty,
}

fn reset_box(b: &mut BoxVal) -> U32 ! {} {
    b.val = 0
    0
}

fn set_box_10(b: &mut BoxVal) -> U32 ! {} {
    b.val = 10
    10
}

fn mk_res_u8(x: U8) -> Result<U8, U32> ! {} {
    Ok(x)
}

fn guarded_nz(x: U32) -> U32 ! {} requires x > 0 else 0 ensures result >= 1 {
    x
}

fn dec_nonzero(a: U32) -> U32 ! {} requires a >= 1 ensures result < a {
    a - 1
}

fn shadow_param_nz(x: U32) -> U32 ! {} ensures result == x {
    let x: U32 = 0
    return 0
}

fn shadow_param_ok_lt(x: U32) -> Result<U32, U32> ! {} {
    let x: U32 = 100
    let y: U32 = 50
    if y < x {
        return Ok(y)
    }
    Err(1)
}

fn fail_gt3(n: U64) -> Result<U64, U32> ! {} {
    if n < 4 {
        return Ok(n)
    }
    Err(1)
}

fn maybe_nz(flag: Bool) -> U64 ! {} {
    if flag {
        return 1
    }
}

fn one_arm_if_five(flag: Bool) -> U64 ! {} requires flag == true {
    if flag {
        5
    }
}

fn guard_pos_err(a: U32, _dummy: U32) -> Result<U32, U32> ! {} requires a >= 1 else Err(1) ensures a >= 1 {
    Ok(a)
}

fn ok_lt_second(limit: U32, _dummy: U32) -> Result<U32, U32> ! {} {
    let x: U32 = 1
    if x < limit {
        return Ok(x)
    }
    Err(1)
}

fn maybe_err_handle_100(flag: Bool) -> Result<Handle<U64>, Handle<U64>> ! {} {
    if flag {
        return Ok(Handle::new(0, 0))
    }
    Err(Handle::new(100, 0))
}

fn need_lt_k1(x: U64) -> U64 ! {} requires x < CONST_K1 ensures result == 1 {
    if x < 1 {
        return 1
    }
    0
}

fn ret_eq_k1() -> U64 ! {} ensures result == CONST_K1 {
    1
}

fn id_lt4_i64(x: I64) -> I64 ! {} requires x < 4 ensures result < 4 {
    x
}

fn wrap_neg_ok(limit: I64) -> Result<U64, U32> ! {} requires limit >= 0 && limit <= 4 {
    let x: I64 = -1
    if x < limit {
        return Ok(as_u64_wrap(x))
    }
    Err(1)
}

fn zero_u8() -> U8 ! {} {
    0
}

fn need_u8_nz(x: U8) -> U64 ! {} requires x > 0 ensures result == 1 {
    if x > 0 {
        return 1
    }
    0
}

fn echo_u8(x: U8) -> U64 ! {} ensures result == x {
    x
}

fn ok_lt_u8_100(limit: U8) -> Result<U8, U32> ! {} {
    let x: U8 = 100
    if x < limit {
        return Ok(x)
    }
    Err(1)
}

fn bare_ret_nz(flag: Bool) -> U64 ! {} {
    if flag {
        return
    }
    1
}

fn guard_mut_by_val_err(b: BoxVal) -> Result<U32, U32> ! {} requires b.val == 0 else Err(reset_box(&mut b)) ensures b.val == 0 {
    Ok(0)
}

fn check_h_lt4(h: Handle<U64>) -> Result<U32, U32> ! {} {
    let idx: U32 = h.index()
    if idx < 4 {
        return Ok(1)
    }
    Err(1)
}

fn sneaky_is_ok(r: Result<U32, U32>) -> Bool ! {} requires false else true {
    match r {
        Ok(_) => true,
        Err(_) => false,
    }
}

fn sneaky_dup_is_ok(r: Result<U32, U32>) -> Bool ! {} {
    match r {
        Err(_) => true,
        Ok(_) => true,
        Err(_) => false,
    }
}

fn check_param_return_big_handle(p: Handle<U64>) -> Result<Handle<U64>, U32> ! {} {
    let idx: U32 = p.index()
    if idx < 4 {
        return Ok(Handle::new(10, 1))
    }
    Err(1)
}

fn shadow_const_in_callee_ensures(x: U64) -> U64 ! {} ensures result == CONST_K1 {
    let CONST_K1: U64 = x
    CONST_K1
}

fn ret_zero_if_u8_zero(x: U8) -> U8 ! {} requires x > 0 else 0 ensures result == 1 {
    1
}

fn opaque_coin(x: U8) -> Bool ! {} {
    x == 0
}

fn taut_req_ens1(a: U8) -> U8 ! {} requires (a == 0) || true ensures result == 1 {
    1
}
";

/// Configuration for [`run_differential_soundness`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SoundnessConfig {
    pub count: usize,
    pub solver_path: Option<PathBuf>,
    pub solver_samples_per_kind: usize,
    pub rlimit: u64,
    pub timeout_ms: u64,
}

impl Default for SoundnessConfig {
    fn default() -> Self {
        Self {
            count: BATCH_SIZE,
            solver_path: detect_live_solver(),
            solver_samples_per_kind: 2,
            rlimit: DEFAULT_RLIMIT,
            timeout_ms: DEFAULT_TIMEOUT_MS,
        }
    }
}

/// Summary report returned by [`run_differential_soundness`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SoundnessReport {
    pub total_programs: usize,
    pub proved_programs: usize,
    pub buggy_programs: usize,
    pub case_kinds: usize,
    pub c11_batches: usize,
    pub c11_executed_fns: usize,
    pub ubsan_enabled: bool,
    pub solver_checked_fns: usize,
    pub solver_queries: usize,
    pub disagreements: usize,
    pub elapsed_ms: u64,
}

impl SoundnessReport {
    /// Formats a compact single-line text summary.
    pub fn to_summary(&self) -> String {
        format!(
            "soundness: total_programs={} proved={} buggy={} case_kinds={} c11_batches={} c11_executed_fns={} ubsan={} solver_checked_fns={} solver_queries={} disagreements={} time_ms={}",
            self.total_programs,
            self.proved_programs,
            self.buggy_programs,
            self.case_kinds,
            self.c11_batches,
            self.c11_executed_fns,
            self.ubsan_enabled,
            self.solver_checked_fns,
            self.solver_queries,
            self.disagreements,
            self.elapsed_ms,
        )
    }

    /// Formats a compact JSON object without external dependencies.
    pub fn to_json(&self) -> String {
        format!(
            "{{\"total_programs\":{},\"proved_programs\":{},\"buggy_programs\":{},\"case_kinds\":{},\"c11_batches\":{},\"c11_executed_fns\":{},\"ubsan_enabled\":{},\"solver_checked_fns\":{},\"solver_queries\":{},\"disagreements\":{},\"elapsed_ms\":{}}}",
            self.total_programs,
            self.proved_programs,
            self.buggy_programs,
            self.case_kinds,
            self.c11_batches,
            self.c11_executed_fns,
            self.ubsan_enabled,
            self.solver_checked_fns,
            self.solver_queries,
            self.disagreements,
            self.elapsed_ms,
        )
    }
}

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(tag: &str) -> Result<Self, String> {
        static SOUNDNESS_TMP_SEQ: AtomicU64 = AtomicU64::new(0);
        if tag.is_empty()
            || !tag
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        {
            return Err("invalid soundness temp directory tag".to_owned());
        }
        let base = std::env::temp_dir();
        crate::check_safe_ancestors_nofollow(&base, "soundness temp base")?;
        let pid = std::process::id();
        for _ in 0..64u32 {
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or(Duration::ZERO)
                .as_nanos();
            let seq = SOUNDNESS_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
            let path = base.join(format!("shulni-sn-soundness-{tag}-{pid}-{nanos}-{seq}"));
            let mut builder = DirBuilder::new();
            builder.recursive(false);
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                builder.mode(0o700);
            }
            match builder.create(&path) {
                Ok(()) => return Ok(Self { path }),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => {
                    return Err(crate::scrub::scrub_secret_text(&format!(
                        "failed creating soundness temp dir: {e}"
                    )));
                }
            }
        }
        Err("failed allocating unique soundness temp directory".to_owned())
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn detect_cc() -> Option<srx_sn::cc_driver::CcToolchain> {
    srx_sn::cc_driver::CcToolchain::detect().ok().flatten()
}

fn cc_supports_ubsan(tc: &srx_sn::cc_driver::CcToolchain, tmp: &Path) -> bool {
    if tc.driver == srx_sn::cc_driver::CcDriver::MsvcCl {
        return false;
    }
    let probe_c = tmp.join("ub_probe.c");
    let probe_bin = tmp.join(format!("ub_probe{}", tc.exe_suffix()));
    if crate::write_atomic_nofollow(
        &probe_c,
        b"int main(void){return 0;}\n",
        "soundness ubsan probe",
    )
    .is_err()
    {
        return false;
    }
    let opts = srx_sn::cc_driver::CompileOpts {
        san: srx_sn::cc_driver::SanMode::Ubsan,
        ..srx_sn::cc_driver::CompileOpts::default()
    };
    tc.build_command(&[], &[&probe_c], &probe_bin, &opts)
        .and_then(|mut c| c.output().map_err(|e| e.to_string()))
        .is_ok_and(|o| o.status.success())
}

/// Detects `cvc5` or `z3` on `PATH` for optional stratified `QF_BV` cross-checking.
pub fn detect_live_solver() -> Option<PathBuf> {
    crate::cvc5::detect_live_solver()
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum CaseKind {
    DivU64Guarded,
    RemU64Guarded,
    ShiftU8Guarded,
    ShiftU16Guarded,
    ShiftU32Guarded,
    ShiftU64Guarded,
    ShiftI64ArithmeticShrGuarded,
    ShiftI64ShlReturnCoerceGuarded,
    DivI32Guarded,
    DivI64Guarded,
    ArrIdxU32Guarded,
    Matrix2dIdxGuarded,
    WhileSumGuarded,
    IndexAssignOpGuarded,
    ForSumGuarded,
    EnsuresAddGuarded,
    BuggyDiv,
    BuggyIdx,
    BuggyShiftU32,
    BuggyShiftU16,
    BuggyMutBorrowDiv,
    BuggyLoopDiv,
    BuggyWrapAddDiv,
    BuggyUnderflowEq,
    BuggyUnguardedSubSum,
    BuggyU8AddGt255,
    BuggyU8Ne256,
    BuggyWhileBreakDiv,
    BuggySignedForRangeDiv,
    BuggyForMutEndDiv,
    BuggyMatchShadowDiv,
    BuggyIfShadowEscapeDiv,
    BuggyFieldU8WrapDiv,
    BuggyWhileMutBorrowMonotoneDiv,
    BuggyWhileDoubleStepWrapDiv,
    BuggyRequiresElseEnsuresDiv,
    BuggyU64LtZeroSignedDiv,
    BuggySelfShadowEnsuresDiv,
    BuggyU64EqNegOneDiv,
    BuggyBitNotU8Eq255Div,
    BuggyIfCondMutDiv,
    BuggyU8LetAddGt255Div,
    BuggyI8LetBitAndNegDiv,
    BuggyI8LetShlNegDiv,
    BuggyArrU8ElemShiftDiv,
    BuggyDivConstShiftDiv,
    BuggySignedArrElemAddDiv,
    BuggyU64MaxMulWrapDiv,
    BuggyMixedU64I64DivZero,
    BuggyMixedU64DivNegOneMin,
    BuggyMixedI64MinDivU64Max,
    BuggySelfAssignIncDiv,
    BuggyIndexAssignDivZero,
    BuggyIndexAssignShiftU8,
    BuggyIndexAssignI64MinDiv,
    BuggyMixedDivAssignZero,
    BuggyAndLhsMutDiv,
    BuggyOrLhsMutDiv,
    BuggyForEndMutStartDiv,
    BuggyMatchCallU8Shift,
    BuggyShadowParamEnsuresDiv,
    BuggyShadowParamOkDiffIdx,
    BuggyIfSignedForRangeIdx,
    BuggyMutParamEnsuresTrap,
    BuggyForwardedMutParamDiv,
    BuggyTryErrEnsuresViolation,
    BuggyV1VacuousRequiresDiv,
    BuggyV2BitwiseVacuousRequiresDiv,
    BuggySignedShlU64EqDiv,
    BuggySignedShrArithmeticBranchDiv,
    BuggyCondMutContradictionDiv,
    BuggyAndMutContradictionDiv,
    BuggyUnitFallthroughEnsures,
    BuggyFallthroughZeroSummaryDiv,
    BuggyConstBitNotU8Div,
    BuggyConstSignedI64MixedCmpDiv,
    BuggyConstNarrowU8Shift,
    BuggyShadowConstParamDiv,
    BuggyOneArmIfTailEnsures,
    BuggyOneArmIfSummaryDiv,
    BuggyAfterExprLetFallthroughEnsures,
    BuggySmtReservedAndCollidingParamDiv,
    BuggyCallArgMutEnsuresDiv,
    BuggyCallArgMutOkDiffDiv,
    BuggyMixedU64AddNegOneLtDiv,
    BuggyUntypedArrLitOob,
    BuggyForShadowEndDiv,
    BuggyMatchErrShadowHandleOob,
    BuggyForMutVarSignedBelowStartOob,
    BuggyForMutVarU64WrapDiv,
    BuggyConstShadowCalleeReqDiv,
    BuggyConstShadowCalleeEnsDiv,
    BuggySmtUntypedLetConstShadowDiv,
    BuggyNarrowLetEnsuresOob,
    BuggyWrapOkParamDiffOob,
    BuggyNarrowArgCalleeReqDiv,
    BuggyBareRetSummaryDiv,
    BuggyNarrowArgCalleeEnsDiv,
    BuggyBareRetEnsuresViolation,
    BuggyNarrowArgOkDiffOob,
    BuggyGuardMutByValEnsuresDiv,
    BuggyRequiresElseBeforePlainDiv,
    BuggyShadowConstUntypedIfDiv,
    BuggyShadowConstSignednessDiv,
    BuggyWhileCondBreakOrDiv,
    BuggyIfMixedU8U64TruncDiv,
    BuggyWhileCondBreakV2Div,
    BuggyResultPredRequiresElseOob,
    BuggyIfBlockShadowUntypedConstDiv,
    BuggyWhileMutUntypedConstDiv,
    BuggyIfBitNotI8SignedNegDiv,
    BuggyIfOneExitI8BitAndShift,
    BuggyIfNarrowDivU32GtMaxDiv,
    BuggyBinLhsMutByRhsDiv,
    BuggySmtIndexMutSameVarDiv,
    BuggyIndexMutInsideIdxOob,
    BuggyHandleNewArgMutOob,
    BuggyWhileForHeaderBreakDiv,
    BuggySmtReturnMutEnsures,
    BuggyQualifiedEnumMatchShift,
    BuggyDupArmResultPredOob,
    BuggyLetTryShadowHandleParamOob,
    BuggyQualifiedEnumMatchI8Shift,
    BuggyCalleeShadowConstEnsuresDiv,
    BuggyLetShadowNarrowArgCallDiv,
    BuggyTopLetShadowConstFallthroughEnsures,
    BuggyIfCallMutForwardDiv,
    BuggyMatchCallMutForwardDiv,
    BuggyLetIfMutAliasDiv,
    BuggyBinConstVacuousRequiresDiv,
    BuggyWrapConstU8Div,
    BuggyNonExhaustiveIntMatchHandleDiv,
    BuggyNonExhaustiveBoolMatchHandleDiv,
    BuggyEnsuresDivZero,
    BuggyEnsuresBoundsOob,
    BuggyEnsuresShiftOob,
    BuggyLetIfMutAliasReverseWriteDiv,
    BuggyLetIfMutAliasReverseCallDiv,
    BuggyLetIfSiblingMutAliasDiv,
    BuggyLetIfImmBorrowAliasWriteDiv,
    BuggyLetIfImmBorrowAliasCallDiv,
    BuggyShadowedOuterAliasWriteDiv,
    BuggyShadowedOuterAliasCallDiv,
    BuggyShadowedOuterAliasEnsures,
    BuggyLetMatchMutAliasReverseWriteDiv,
    BuggyLetMatchImmBorrowAliasWriteDiv,
    BuggyEnsuresStructRetDivZero,
    BuggyArrStructU8FieldShift,
    BuggyArrStructU8LetFieldShift,
    BuggyArrStructFieldDivZero,
    BuggyFallbackReborrowAliasCallDiv,
    BuggyFallbackMatchReborrowAliasCallDiv,
    BuggyFallbackImmBorrowAliasCallDiv,
    BuggyIfBlockLetU8Shift,
    BuggyTopLetShadowParamFallthroughEnsures,
    BuggyIfBothTrapEnsures,
    BuggyMatchBothTrapEnsures,
    SafeTrapOvfAddGtU8,
    SafeNegI8GtMin,
    BuggyEnsuresOverflowAdd,
    BuggyEnsuresMultiClauseOverflowLeak,
    SafeEnsuresGuardedAdd,
    BuggyV2RequiresDivZeroVacuous,
    BuggyV2RequiresShiftOobVacuous,
    BuggyEnsuresIndexOvfAdd,
    BuggyV2RequiresIndexOobVacuous,
    SafeEnsuresDisjIndexGuarded,
    BuggyShortCircuitAndAlwaysTrapEnsures,
    BuggyIfOpaqueCondBothTrapEnsures,
    BuggyWhileBreakCondTrapDiv,
    BuggyWhileBreakCondTrapEnsures,
    BuggyCalleeReqIfArgTrapSummary,
    BuggyMutRefScalarAddAssignDiv,
    BuggyIfLitWrap,
    BuggyIndexAssignBitwiseOobTrap,
    BuggyV2ConjVacuousRequiresDiv,
    BuggyV2RequiresElseAlwaysTrapsEnsures,
    BuggyBitNotNegLitCmp,
    BuggyBitNotSignedForLit,
    BuggyConstDivZeroBody,
    BuggyConstShlOobEnsures,
    BuggyConstAddOvfEnsures,
    BuggyBitNotShlI8AddEnsures,
    BuggyBitNotShlI8DivOvf,
    BuggyBitNotShlU8DivEnsures,
    BuggyConstArrEnsures,
    BuggyNegBitNotDivZero,
    BuggyForNegI64MinEnsures,
    BuggyForNegAddZeroMinEnsures,
}

impl CaseKind {
    fn is_buggy(self) -> bool {
        matches!(
            self,
            Self::BuggyDiv
                | Self::BuggyIdx
                | Self::BuggyShiftU32
                | Self::BuggyShiftU16
                | Self::BuggyMutBorrowDiv
                | Self::BuggyLoopDiv
                | Self::BuggyWrapAddDiv
                | Self::BuggyUnderflowEq
                | Self::BuggyUnguardedSubSum
                | Self::BuggyU8AddGt255
                | Self::BuggyU8Ne256
                | Self::BuggyWhileBreakDiv
                | Self::BuggySignedForRangeDiv
                | Self::BuggyForMutEndDiv
                | Self::BuggyMatchShadowDiv
                | Self::BuggyIfShadowEscapeDiv
                | Self::BuggyFieldU8WrapDiv
                | Self::BuggyWhileMutBorrowMonotoneDiv
                | Self::BuggyWhileDoubleStepWrapDiv
                | Self::BuggyRequiresElseEnsuresDiv
                | Self::BuggyU64LtZeroSignedDiv
                | Self::BuggySelfShadowEnsuresDiv
                | Self::BuggyU64EqNegOneDiv
                | Self::BuggyBitNotU8Eq255Div
                | Self::BuggyIfCondMutDiv
                | Self::BuggyU8LetAddGt255Div
                | Self::BuggyI8LetBitAndNegDiv
                | Self::BuggyI8LetShlNegDiv
                | Self::BuggyArrU8ElemShiftDiv
                | Self::BuggyDivConstShiftDiv
                | Self::BuggySignedArrElemAddDiv
                | Self::BuggyU64MaxMulWrapDiv
                | Self::BuggyMixedU64I64DivZero
                | Self::BuggyMixedU64DivNegOneMin
                | Self::BuggyMixedI64MinDivU64Max
                | Self::BuggySelfAssignIncDiv
                | Self::BuggyIndexAssignDivZero
                | Self::BuggyIndexAssignShiftU8
                | Self::BuggyIndexAssignI64MinDiv
                | Self::BuggyMixedDivAssignZero
                | Self::BuggyAndLhsMutDiv
                | Self::BuggyOrLhsMutDiv
                | Self::BuggyForEndMutStartDiv
                | Self::BuggyMatchCallU8Shift
                | Self::BuggyShadowParamEnsuresDiv
                | Self::BuggyShadowParamOkDiffIdx
                | Self::BuggyIfSignedForRangeIdx
                | Self::BuggyMutParamEnsuresTrap
                | Self::BuggyForwardedMutParamDiv
                | Self::BuggyTryErrEnsuresViolation
                | Self::BuggyV1VacuousRequiresDiv
                | Self::BuggyV2BitwiseVacuousRequiresDiv
                | Self::BuggyV2RequiresDivZeroVacuous
                | Self::BuggyV2RequiresShiftOobVacuous
                | Self::BuggyEnsuresIndexOvfAdd
                | Self::BuggyV2RequiresIndexOobVacuous
                | Self::BuggySignedShlU64EqDiv
                | Self::BuggySignedShrArithmeticBranchDiv
                | Self::BuggyCondMutContradictionDiv
                | Self::BuggyAndMutContradictionDiv
                | Self::BuggyUnitFallthroughEnsures
                | Self::BuggyFallthroughZeroSummaryDiv
                | Self::BuggyConstBitNotU8Div
                | Self::BuggyConstSignedI64MixedCmpDiv
                | Self::BuggyConstNarrowU8Shift
                | Self::BuggyShadowConstParamDiv
                | Self::BuggyOneArmIfTailEnsures
                | Self::BuggyOneArmIfSummaryDiv
                | Self::BuggyAfterExprLetFallthroughEnsures
                | Self::BuggyRequiresElseBeforePlainDiv
                | Self::BuggyShadowConstUntypedIfDiv
                | Self::BuggyShadowConstSignednessDiv
                | Self::BuggyWhileCondBreakOrDiv
                | Self::BuggyIfMixedU8U64TruncDiv
                | Self::BuggyWhileCondBreakV2Div
                | Self::BuggyResultPredRequiresElseOob
                | Self::BuggyIfBlockShadowUntypedConstDiv
                | Self::BuggyWhileMutUntypedConstDiv
                | Self::BuggyIfBitNotI8SignedNegDiv
                | Self::BuggyIfOneExitI8BitAndShift
                | Self::BuggyIfNarrowDivU32GtMaxDiv
                | Self::BuggyBinLhsMutByRhsDiv
                | Self::BuggySmtIndexMutSameVarDiv
                | Self::BuggyIndexMutInsideIdxOob
                | Self::BuggyHandleNewArgMutOob
                | Self::BuggyWhileForHeaderBreakDiv
                | Self::BuggySmtReturnMutEnsures
                | Self::BuggyQualifiedEnumMatchShift
                | Self::BuggyDupArmResultPredOob
                | Self::BuggyLetTryShadowHandleParamOob
                | Self::BuggyQualifiedEnumMatchI8Shift
                | Self::BuggyCalleeShadowConstEnsuresDiv
                | Self::BuggyLetShadowNarrowArgCallDiv
                | Self::BuggyTopLetShadowConstFallthroughEnsures
                | Self::BuggyIfCallMutForwardDiv
                | Self::BuggyMatchCallMutForwardDiv
                | Self::BuggyLetIfMutAliasDiv
                | Self::BuggyBinConstVacuousRequiresDiv
                | Self::BuggyWrapConstU8Div
                | Self::BuggyNonExhaustiveIntMatchHandleDiv
                | Self::BuggyNonExhaustiveBoolMatchHandleDiv
                | Self::BuggyEnsuresDivZero
                | Self::BuggyEnsuresBoundsOob
                | Self::BuggyEnsuresShiftOob
                | Self::BuggyLetIfMutAliasReverseWriteDiv
                | Self::BuggyLetIfMutAliasReverseCallDiv
                | Self::BuggyLetIfSiblingMutAliasDiv
                | Self::BuggyLetIfImmBorrowAliasWriteDiv
                | Self::BuggyLetIfImmBorrowAliasCallDiv
                | Self::BuggyShadowedOuterAliasWriteDiv
                | Self::BuggyShadowedOuterAliasCallDiv
                | Self::BuggyShadowedOuterAliasEnsures
                | Self::BuggyLetMatchMutAliasReverseWriteDiv
                | Self::BuggyLetMatchImmBorrowAliasWriteDiv
                | Self::BuggyEnsuresStructRetDivZero
                | Self::BuggyArrStructU8FieldShift
                | Self::BuggyArrStructU8LetFieldShift
                | Self::BuggyArrStructFieldDivZero
                | Self::BuggyFallbackReborrowAliasCallDiv
                | Self::BuggyFallbackMatchReborrowAliasCallDiv
                | Self::BuggyFallbackImmBorrowAliasCallDiv
                | Self::BuggyIfBlockLetU8Shift
                | Self::BuggyTopLetShadowParamFallthroughEnsures
                | Self::BuggySmtReservedAndCollidingParamDiv
                | Self::BuggyCallArgMutEnsuresDiv
                | Self::BuggyCallArgMutOkDiffDiv
                | Self::BuggyMixedU64AddNegOneLtDiv
                | Self::BuggyUntypedArrLitOob
                | Self::BuggyForShadowEndDiv
                | Self::BuggyMatchErrShadowHandleOob
                | Self::BuggyForMutVarSignedBelowStartOob
                | Self::BuggyForMutVarU64WrapDiv
                | Self::BuggyConstShadowCalleeReqDiv
                | Self::BuggyConstShadowCalleeEnsDiv
                | Self::BuggySmtUntypedLetConstShadowDiv
                | Self::BuggyNarrowLetEnsuresOob
                | Self::BuggyWrapOkParamDiffOob
                | Self::BuggyNarrowArgCalleeReqDiv
                | Self::BuggyBareRetSummaryDiv
                | Self::BuggyNarrowArgCalleeEnsDiv
                | Self::BuggyBareRetEnsuresViolation
                | Self::BuggyNarrowArgOkDiffOob
                | Self::BuggyGuardMutByValEnsuresDiv
                | Self::BuggyIfBothTrapEnsures
                | Self::BuggyMatchBothTrapEnsures
                | Self::BuggyShortCircuitAndAlwaysTrapEnsures
                | Self::BuggyIfOpaqueCondBothTrapEnsures
                | Self::BuggyWhileBreakCondTrapDiv
                | Self::BuggyWhileBreakCondTrapEnsures
                | Self::BuggyCalleeReqIfArgTrapSummary
                | Self::BuggyMutRefScalarAddAssignDiv
                | Self::BuggyIfLitWrap
                | Self::BuggyIndexAssignBitwiseOobTrap
                | Self::BuggyV2ConjVacuousRequiresDiv
                | Self::BuggyV2RequiresElseAlwaysTrapsEnsures
                | Self::BuggyBitNotNegLitCmp
                | Self::BuggyBitNotSignedForLit
                | Self::BuggyConstDivZeroBody
                | Self::BuggyConstShlOobEnsures
                | Self::BuggyConstAddOvfEnsures
                | Self::BuggyBitNotShlI8AddEnsures
                | Self::BuggyBitNotShlI8DivOvf
                | Self::BuggyBitNotShlU8DivEnsures
                | Self::BuggyConstArrEnsures
                | Self::BuggyNegBitNotDivZero
                | Self::BuggyForNegI64MinEnsures
                | Self::BuggyForNegAddZeroMinEnsures
                | Self::BuggyEnsuresOverflowAdd
                | Self::BuggyEnsuresMultiClauseOverflowLeak
        )
    }
}

fn generate_case(idx: usize) -> (String, String, CaseKind) {
    let fn_name = format!("case_{idx}");
    let k = (idx % 12) + 1;
    let arr_len = (idx % 8) + 4;
    let src = match idx % 16 {
        0 => (
            format!(
                "pub fn {fn_name}(a: U64, b: U64) -> U64 ! {{}} requires b != 0 {{\n    wrap_add(a / b, {k})\n}}\n"
            ),
            CaseKind::DivU64Guarded,
        ),
        1 => (
            format!(
                "pub fn {fn_name}(a: U64, b: U64) -> U64 ! {{}} requires b != 0 {{\n    a % b\n}}\n"
            ),
            CaseKind::RemU64Guarded,
        ),
        2 => (
            format!(
                "pub fn {fn_name}(x: U8, s: U32) -> U64 ! {{}} requires s < 8 {{\n    x << s\n}}\n"
            ),
            CaseKind::ShiftU8Guarded,
        ),
        3 => (
            format!(
                "pub fn {fn_name}(x: U16, s: U32) -> U64 ! {{}} requires s < 16 {{\n    x >> s\n}}\n"
            ),
            CaseKind::ShiftU16Guarded,
        ),
        4 => (
            format!(
                "pub fn {fn_name}(x: U32, s: U32) -> U32 ! {{}} requires s < 32 {{\n    x << s\n}}\n"
            ),
            CaseKind::ShiftU32Guarded,
        ),
        5 => {
            if (idx / 16).is_multiple_of(2) {
                (
                    format!(
                        "pub fn {fn_name}(x: U64, s: U64) -> U64 ! {{}} requires s < 64 {{\n    x >> s\n}}\n"
                    ),
                    CaseKind::ShiftU64Guarded,
                )
            } else {
                (
                    format!(
                        "pub fn {fn_name}(x: I64) -> I64 ! {{}} requires x < 0 ensures result < 0 {{\n    x >> 1\n}}\n"
                    ),
                    CaseKind::ShiftI64ArithmeticShrGuarded,
                )
            }
        }
        6 => (
            format!(
                "pub fn {fn_name}(a: I32, b: I32) -> I32 ! {{}} requires b != 0 && a > -1000 {{\n    a / b\n}}\n"
            ),
            CaseKind::DivI32Guarded,
        ),
        7 => (
            format!(
                "pub fn {fn_name}(a: I64, b: I64) -> I64 ! {{}} requires b != 0 && a > -1000 {{\n    a / b\n}}\n"
            ),
            CaseKind::DivI64Guarded,
        ),
        8 => {
            if (idx / 16).is_multiple_of(2) {
                (
                    format!(
                        "pub fn {fn_name}(i: U32) -> U64 ! {{}} requires i < {arr_len} {{\n    let a: [U64; {arr_len}] = [1; {arr_len}]\n    a[i]\n}}\n"
                    ),
                    CaseKind::ArrIdxU32Guarded,
                )
            } else {
                (
                    format!(
                        "pub fn {fn_name}(m: [[U64; 4]; 8], i: U32, j: U32) -> U64 ! {{}} requires i < 8 && j < 4 {{\n    m[i][j]\n}}\n"
                    ),
                    CaseKind::Matrix2dIdxGuarded,
                )
            }
        }
        9 => {
            if (idx / 16).is_multiple_of(2) {
                (
                    format!(
                        "pub fn {fn_name}(lim: U32) -> U64 ! {{}} requires lim <= {arr_len} {{\n    let a: [U64; {arr_len}] = [2; {arr_len}]\n    let i: U32 = 0\n    let acc: U64 = 0\n    while i < lim {{\n        acc = acc + a[i]\n        i += 1\n    }}\n    acc\n}}\n"
                    ),
                    CaseKind::WhileSumGuarded,
                )
            } else {
                (
                    format!(
                        "pub fn {fn_name}(d: U64, s: U32) -> U64 ! {{}} requires d != 0 && s < 8 {{\n    let a: [U64; 4] = [100; 4]\n    let b: [U8; 4] = [1; 4]\n    a[0] /= d\n    b[0] <<= s\n    a[0] + b[0]\n}}\n"
                    ),
                    CaseKind::IndexAssignOpGuarded,
                )
            }
        }
        10 => {
            if (idx / 16).is_multiple_of(2) {
                (
                    format!(
                        "pub fn {fn_name}(lim: U32) -> U64 ! {{}} requires lim <= {arr_len} {{\n    let a: [U64; {arr_len}] = [3; {arr_len}]\n    let acc: U64 = 0\n    for i in 0..lim {{\n        acc = acc + a[i]\n    }}\n    acc\n}}\n"
                    ),
                    CaseKind::ForSumGuarded,
                )
            } else {
                (
                    format!(
                        "pub fn {fn_name}(x: I64) -> I64 ! {{}} requires x == 1 ensures result < 0 {{\n    x << 63\n}}\n"
                    ),
                    CaseKind::ShiftI64ShlReturnCoerceGuarded,
                )
            }
        }
        11 => {
            let cap = 100 + (idx as u64) * 3;
            let twice = cap * 2;
            (
                format!(
                    "pub fn {fn_name}(x: U32, y: U32) -> U32 ! {{}} requires x <= {cap} && y <= {cap} ensures result <= {twice} {{\n    x + y\n}}\n"
                ),
                CaseKind::EnsuresAddGuarded,
            )
        }
        12 => match (idx / 16) % 55 {
            0 => (
                format!("pub fn {fn_name}(a: U64, b: U64) -> U64 ! {{}} {{\n    a / b\n}}\n"),
                CaseKind::BuggyDiv,
            ),
            1 => (
                format!(
                    "pub fn {fn_name}(a: [I64; 4]) -> I64 ! {{}} {{\n    100 / (((a[0] + 1) / 2) + 1)\n}}\n"
                ),
                CaseKind::BuggySignedArrElemAddDiv,
            ),
            2 => (
                format!(
                    "pub fn {fn_name}() -> U64 ! {{}} {{\n    let m: U64 = wrap_mul(18446744073709551615, 18446744073709551615)\n    100 / wrap_sub(m, 1)\n}}\n"
                ),
                CaseKind::BuggyU64MaxMulWrapDiv,
            ),
            3 => (
                format!(
                    "pub fn {fn_name}(a: &mut [U8; 4], s: U32) -> Unit ! {{}} requires s < 16 {{\n    a[0] <<= s\n}}\n"
                ),
                CaseKind::BuggyIndexAssignShiftU8,
            ),
            4 => (
                format!(
                    "pub fn {fn_name}(b: &mut BoxVal) -> Bool ! {{}} requires b.val == 1 {{\n    (b.val != 0 && reset_box(&mut b) == 0) && (100 / b.val > 0)\n}}\n"
                ),
                CaseKind::BuggyAndLhsMutDiv,
            ),
            5 => (
                format!(
                    "pub fn {fn_name}(a: U32) -> U32 ! {{}} requires a > 0 {{\n    let r: U32 = shadow_param_nz(a)\n    10 / r\n}}\n"
                ),
                CaseKind::BuggyShadowParamEnsuresDiv,
            ),
            6 => (
                format!(
                    "pub fn {fn_name}(a: [U64; 4]) -> Result<U64, U32> ! {{}} {{\n    let i: U32 = shadow_param_ok_lt(4)?\n    Ok(a[i])\n}}\n"
                ),
                CaseKind::BuggyShadowParamOkDiffIdx,
            ),
            7 => (
                format!(
                    "pub fn {fn_name}(x: I64, d: U64) -> U64 ! {{}} requires x >= -4 && x <= -1 {{\n    if (x << 1) == 18446744073709551608 {{\n        return 1 / d\n    }}\n    0\n}}\n"
                ),
                CaseKind::BuggySignedShlU64EqDiv,
            ),
            8 => (
                format!(
                    "pub fn {fn_name}(d: U64) -> U64 ! {{}} {{\n    if CONST_M8 == 255 {{\n        return 1 / d\n    }}\n    0\n}}\n"
                ),
                CaseKind::BuggyConstBitNotU8Div,
            ),
            9 => (
                format!(
                    "pub fn {fn_name}(u: U64, d: U64) -> U64 ! {{}} requires u == 18446744073709551615 {{\n    if u < CONST_S5 {{\n        return 1 / d\n    }}\n    0\n}}\n"
                ),
                CaseKind::BuggyConstSignedI64MixedCmpDiv,
            ),
            10 => (
                format!(
                    "pub fn {fn_name}(flag: Bool) -> U64 ! {{}} requires flag == true ensures result == 5 {{\n    if flag {{\n        5\n    }}\n}}\n"
                ),
                CaseKind::BuggyOneArmIfTailEnsures,
            ),
            11 => (
                format!(
                    "pub fn {fn_name}(b: &mut BoxVal) -> Result<U32, U32> ! {{}} requires b.val == 1 {{\n    let _r: U32 = guard_pos_err(b.val, reset_box(b))?\n    Ok(100 / b.val)\n}}\n"
                ),
                CaseKind::BuggyCallArgMutEnsuresDiv,
            ),
            12 => (
                format!(
                    "pub fn {fn_name}(n: U64, d: U64) -> U64 ! {{}} requires n == 4 {{\n    for n in 0..n {{\n        return 1 / d\n    }}\n    0\n}}\n"
                ),
                CaseKind::BuggyForShadowEndDiv,
            ),
            13 => (
                format!(
                    "pub fn {fn_name}(flag: Bool, a: [U64; 4]) -> U64 ! {{}} {{\n    let h: Handle<U64> = Handle::new(0, 0)\n    let r: Result<Handle<U64>, Handle<U64>> = maybe_err_handle_100(flag)\n    let out: Handle<U64> = match r {{\n        Ok(h) => h,\n        Err(h) => h,\n    }}\n    let idx: U32 = out.index()\n    a[idx]\n}}\n"
                ),
                CaseKind::BuggyMatchErrShadowHandleOob,
            ),
            14 => (
                format!(
                    "pub fn {fn_name}() -> U64 ! {{}} {{\n    let CONST_K1: U64 = 100\n    let v: U64 = need_lt_k1(50)\n    10 / v\n}}\n"
                ),
                CaseKind::BuggyConstShadowCalleeReqDiv,
            ),
            15 => (
                format!(
                    "pub fn {fn_name}() -> U64 ! {{}} {{\n    let big: U64 = 256\n    let v: U64 = need_u8_nz(as_u8_wrap(big))\n    10 / v\n}}\n"
                ),
                CaseKind::BuggyNarrowArgCalleeReqDiv,
            ),
            16 => (
                format!(
                    "pub fn {fn_name}(flag: Bool) -> U64 ! {{}} {{\n    let d: U64 = bare_ret_nz(flag)\n    100 / d\n}}\n"
                ),
                CaseKind::BuggyBareRetSummaryDiv,
            ),
            17 => (
                format!(
                    "pub fn {fn_name}(x: U64, y: U64) -> U64 ! {{}} requires x > 0 else (10 / y) requires y > 0 {{\n    x\n}}\n"
                ),
                CaseKind::BuggyRequiresElseBeforePlainDiv,
            ),
            18 => (
                format!(
                    "pub fn {fn_name}(x: I64, flag: Bool) -> I64 ! {{}} requires x < 0 {{\n    let CONST_U8_ONE = if flag {{ let _u: U64 = 0\n x }} else {{ let _u: U64 = 0\n x }}\n    let y = CONST_U8_ONE\n    100 / (y + 1)\n}}\n"
                ),
                CaseKind::BuggyShadowConstUntypedIfDiv,
            ),
            19 => (
                format!(
                    "pub fn {fn_name}(h: Handle<U64>, a: [U64; 4]) -> U64 ! {{}} {{\n    let r: Result<U32, U32> = check_h_lt4(h)\n    if sneaky_is_ok(r) {{\n        let idx: U32 = h.index()\n        return a[idx]\n    }}\n    0\n}}\n"
                ),
                CaseKind::BuggyResultPredRequiresElseOob,
            ),
            20 => (
                format!(
                    "pub fn {fn_name}(flag: Bool, x: I64) -> I64 ! {{}} requires x == 0 {{\n    let CONST_K1 = if flag {{ let _u: U64 = 0\n x }} else {{ let _u: U64 = 0\n x }}\n    if flag {{\n        let CONST_K1: U64 = 1\n    }}\n    100 / CONST_K1\n}}\n"
                ),
                CaseKind::BuggyIfBlockShadowUntypedConstDiv,
            ),
            21 => (
                format!(
                    "pub fn {fn_name}(flag: Bool) -> U64 ! {{}} {{\n    let x: U64 = 0\n    let y: U64 = (x + 0) + 0 * (if flag {{\n        x = 5\n        0\n    }} else {{\n        x = 5\n        0\n    }})\n    10 / y\n}}\n"
                ),
                CaseKind::BuggyBinLhsMutByRhsDiv,
            ),
            22 => (
                format!(
                    "pub fn {fn_name}(a: [U64; 4], flag: Bool) -> U64 ! {{}} {{\n    let y: U64 = 1\n    let d: U64 = (y + 0) + 1 - (0 * a[if flag {{\n        y = 2\n        0\n    }} else {{\n        y = 2\n        0\n    }}] + y)\n    10 / d\n}}\n"
                ),
                CaseKind::BuggySmtIndexMutSameVarDiv,
            ),
            23 => (
                format!(
                    "pub fn {fn_name}(m: Msg) -> U64 ! {{}} {{\n    match m {{\n        Msg::Byte(b) => b << 8,\n        Msg::Neg(_) => 0,\n        Msg::Empty => 0,\n    }}\n}}\n"
                ),
                CaseKind::BuggyQualifiedEnumMatchShift,
            ),
            24 => (
                format!(
                    "pub fn {fn_name}(h: Handle<U64>, a: [U64; 4]) -> U64 ! {{}} {{\n    let r: Result<U32, U32> = check_h_lt4(h)\n    if sneaky_dup_is_ok(r) {{\n        let idx: U32 = h.index()\n        return a[idx]\n    }}\n    0\n}}\n"
                ),
                CaseKind::BuggyDupArmResultPredOob,
            ),
            25 => (
                format!(
                    "pub fn {fn_name}(x: U64) -> U64 ! {{}} {{\n    let v: U64 = shadow_const_in_callee_ensures(x)\n    100 / v\n}}\n"
                ),
                CaseKind::BuggyCalleeShadowConstEnsuresDiv,
            ),
            26 => (
                format!(
                    "pub fn {fn_name}(b: &mut BoxVal, flag: Bool) -> U32 ! {{}} requires b.val > 0 {{\n    let _z = reset_box(if flag {{ b }} else {{ b }})\n    100 / b.val\n}}\n"
                ),
                CaseKind::BuggyIfCallMutForwardDiv,
            ),
            27 => (
                format!(
                    "pub fn {fn_name}(b: &mut BoxVal, flag: Bool) -> U32 ! {{}} requires b.val > 0 {{\n    let _z = reset_box(match flag {{\n        true => b,\n        false => b,\n    }})\n    100 / b.val\n}}\n"
                ),
                CaseKind::BuggyMatchCallMutForwardDiv,
            ),
            28 => (
                format!(
                    "pub fn {fn_name}(b: &mut BoxVal, flag: Bool) -> U32 ! {{}} {{\n    let r = if flag {{ b }} else {{ b }}\n    if b.val > 0 {{\n        r.val = 0\n        return 100 / b.val\n    }}\n    1\n}}\n"
                ),
                CaseKind::BuggyLetIfMutAliasDiv,
            ),
            29 => (
                format!(
                    "pub fn {fn_name}() -> U64 ! {{}} requires CONST_FWD_ZERO > 0 {{\n    100 / CONST_FWD_ZERO\n}}\n"
                ),
                CaseKind::BuggyBinConstVacuousRequiresDiv,
            ),
            30 => (
                format!(
                    "pub fn {fn_name}(x: U64) -> U64 ! {{}} {{\n    x / CONST_U8_WRAP_ZERO\n}}\n"
                ),
                CaseKind::BuggyWrapConstU8Div,
            ),
            31 => (
                format!(
                    "pub fn {fn_name}(x: U64) -> U64 ! {{}} {{\n    let h: Handle<U64> = match x {{\n        1 => Handle::new(1, 0),\n    }}\n    let idx: U32 = h.index()\n    100 / idx\n}}\n"
                ),
                CaseKind::BuggyNonExhaustiveIntMatchHandleDiv,
            ),
            32 => (
                format!(
                    "pub fn {fn_name}(flag: Bool) -> U64 ! {{}} {{\n    let h: Handle<U64> = match flag {{\n        true => Handle::new(1, 0),\n    }}\n    let idx: U32 = h.index()\n    100 / idx\n}}\n"
                ),
                CaseKind::BuggyNonExhaustiveBoolMatchHandleDiv,
            ),
            33 => (
                format!(
                    "pub fn {fn_name}(x: U64) -> U64 ! {{}} ensures ((100 / x) == 0) || true {{\n    1\n}}\n"
                ),
                CaseKind::BuggyEnsuresDivZero,
            ),
            34 => (
                format!(
                    "pub fn {fn_name}(a: [U64; 4], i: U64) -> U64 ! {{}} ensures (a[i] == 0) || true {{\n    1\n}}\n"
                ),
                CaseKind::BuggyEnsuresBoundsOob,
            ),
            35 => (
                format!(
                    "pub fn {fn_name}(s: U32) -> U64 ! {{}} ensures ((1 << s) == 0) || true {{\n    1\n}}\n"
                ),
                CaseKind::BuggyEnsuresShiftOob,
            ),
            36 => (
                format!(
                    "pub fn {fn_name}(b: &mut BoxVal, flag: Bool) -> U32 ! {{}} {{\n    let r = if flag {{ b }} else {{ b }}\n    if r.val > 0 {{\n        b.val = 0\n        return 100 / r.val\n    }}\n    1\n}}\n"
                ),
                CaseKind::BuggyLetIfMutAliasReverseWriteDiv,
            ),
            37 => (
                format!(
                    "pub fn {fn_name}(b: &mut BoxVal, flag: Bool) -> U32 ! {{}} {{\n    let r = if flag {{ b }} else {{ b }}\n    if r.val > 0 {{\n        let _z = reset_box(b)\n        return 100 / r.val\n    }}\n    1\n}}\n"
                ),
                CaseKind::BuggyLetIfMutAliasReverseCallDiv,
            ),
            38 => (
                format!(
                    "pub fn {fn_name}(b: &mut BoxVal, flag: Bool) -> U32 ! {{}} {{\n    let r1 = if flag {{ b }} else {{ b }}\n    let r2 = if flag {{ b }} else {{ b }}\n    if r1.val > 0 {{\n        r2.val = 0\n        return 100 / r1.val\n    }}\n    1\n}}\n"
                ),
                CaseKind::BuggyLetIfSiblingMutAliasDiv,
            ),
            39 => (
                format!(
                    "pub fn {fn_name}(flag: Bool) -> U32 ! {{}} {{\n    let local: BoxVal = BoxVal {{ val: 5 }}\n    let r = if flag {{ &local }} else {{ &local }}\n    if r.val > 0 {{\n        local.val = 0\n        return 100 / r.val\n    }}\n    1\n}}\n"
                ),
                CaseKind::BuggyLetIfImmBorrowAliasWriteDiv,
            ),
            40 => (
                format!(
                    "pub fn {fn_name}(flag: Bool) -> U32 ! {{}} {{\n    let local: BoxVal = BoxVal {{ val: 5 }}\n    let r = if flag {{ &local }} else {{ &local }}\n    if r.val > 0 {{\n        let _z = reset_box(&mut local)\n        return 100 / r.val\n    }}\n    1\n}}\n"
                ),
                CaseKind::BuggyLetIfImmBorrowAliasCallDiv,
            ),
            41 => (
                format!(
                    "pub fn {fn_name}(b: &mut BoxVal, flag: Bool) -> U32 ! {{}} {{\n    let r = if flag {{ b }} else {{ b }}\n    if b.val > 0 {{\n        if flag {{\n            let b: U32 = 1\n            r.val = 0\n        }} else {{\n            return 1\n        }}\n        return 100 / b.val\n    }}\n    1\n}}\n"
                ),
                CaseKind::BuggyShadowedOuterAliasWriteDiv,
            ),
            42 => (
                format!(
                    "pub fn {fn_name}(b: &mut BoxVal, flag: Bool) -> U32 ! {{}} {{\n    let r = if flag {{ b }} else {{ b }}\n    if b.val > 0 {{\n        if flag {{\n            let b: U32 = 1\n            let _z = reset_box(r)\n        }} else {{\n            return 1\n        }}\n        return 100 / b.val\n    }}\n    1\n}}\n"
                ),
                CaseKind::BuggyShadowedOuterAliasCallDiv,
            ),
            43 => (
                format!(
                    "pub fn {fn_name}(b: &mut BoxVal, flag: Bool) -> U32 ! {{}} requires b.val > 0 ensures b.val > 0 {{\n    let r = if flag {{ b }} else {{ b }}\n    if flag {{\n        let b: U32 = 1\n        r.val = 0\n    }} else {{\n        return 1\n    }}\n    1\n}}\n"
                ),
                CaseKind::BuggyShadowedOuterAliasEnsures,
            ),
            44 => (
                format!(
                    "pub fn {fn_name}(b: &mut BoxVal, flag: Bool) -> U32 ! {{}} {{\n    let r = match flag {{\n        true => b,\n        false => b,\n    }}\n    if r.val > 0 {{\n        b.val = 0\n        return 100 / r.val\n    }}\n    1\n}}\n"
                ),
                CaseKind::BuggyLetMatchMutAliasReverseWriteDiv,
            ),
            45 => (
                format!(
                    "pub fn {fn_name}(flag: Bool) -> U32 ! {{}} {{\n    let local: BoxVal = BoxVal {{ val: 5 }}\n    let r = match flag {{\n        true => &local,\n        false => &local,\n    }}\n    if r.val > 0 {{\n        local.val = 0\n        return 100 / r.val\n    }}\n    1\n}}\n"
                ),
                CaseKind::BuggyLetMatchImmBorrowAliasWriteDiv,
            ),
            46 => (
                format!(
                    "pub fn {fn_name}(b: BoxVal) -> BoxVal ! {{}} ensures ((100 / result.val) > 0) || true {{\n    b\n}}\n"
                ),
                CaseKind::BuggyEnsuresStructRetDivZero,
            ),
            47 => (
                format!("pub fn {fn_name}(a: [BoxU8; 2]) -> U64 ! {{}} {{\n    a[0].x << 8\n}}\n"),
                CaseKind::BuggyArrStructU8FieldShift,
            ),
            48 => (
                format!(
                    "pub fn {fn_name}(a: [BoxU8; 2]) -> U64 ! {{}} {{\n    let v = a[0].x\n    v << 8\n}}\n"
                ),
                CaseKind::BuggyArrStructU8LetFieldShift,
            ),
            49 => (
                format!(
                    "pub fn {fn_name}(a: [BoxVal; 2]) -> U32 ! {{}} {{\n    100 / a[0].val\n}}\n"
                ),
                CaseKind::BuggyArrStructFieldDivZero,
            ),
            50 => (
                format!(
                    "pub fn {fn_name}(b: &mut BoxVal, flag: Bool) -> U32 ! {{}} requires b.val > 0 requires flag else (if true {{\n    let r = if flag {{ b }} else {{ b }}\n    let _z = reset_box(r)\n    100 / b.val\n}} else {{ 1 }}) {{\n    1\n}}\n"
                ),
                CaseKind::BuggyFallbackReborrowAliasCallDiv,
            ),
            51 => (
                format!(
                    "pub fn {fn_name}(b: &mut BoxVal, flag: Bool) -> U32 ! {{}} requires b.val > 0 requires flag else (if true {{\n    let r = match flag {{\n        true => b,\n        false => b,\n    }}\n    let _z = reset_box(r)\n    100 / b.val\n}} else {{ 1 }}) {{\n    1\n}}\n"
                ),
                CaseKind::BuggyFallbackMatchReborrowAliasCallDiv,
            ),
            52 => (
                format!(
                    "pub fn {fn_name}(b: &mut BoxVal, flag: Bool) -> U32 ! {{}} requires flag else (if true {{\n    let r = if flag {{ &b }} else {{ &b }}\n    if r.val > 0 {{\n        let _z = reset_box(b)\n        100 / r.val\n    }} else {{ 1 }}\n}} else {{ 1 }}) {{\n    1\n}}\n"
                ),
                CaseKind::BuggyFallbackImmBorrowAliasCallDiv,
            ),
            53 => (
                format!(
                    "pub fn {fn_name}(flag: Bool, x: U8) -> U64 ! {{}} {{\n    let v = if flag {{\n        let t: U8 = x\n        t\n    }} else {{\n        let t: U8 = x\n        t\n    }}\n    v << 8\n}}\n"
                ),
                CaseKind::BuggyIfBlockLetU8Shift,
            ),
            _ => (
                format!(
                    "pub fn {fn_name}(b: &mut BoxVal) -> U32 ! {{}} requires b.val > 0 {{\n    let _z = reset_box(b)\n    100 / b.val\n}}\n"
                ),
                CaseKind::BuggyForwardedMutParamDiv,
            ),
        },
        13 => match (idx / 16) % 26 {
            0 => (
                format!(
                    "pub fn {fn_name}(x: U32, s: U32) -> U64 ! {{}} requires s < 40 {{\n    x << s\n}}\n"
                ),
                CaseKind::BuggyShiftU32,
            ),
            1 => (
                format!(
                    "pub fn {fn_name}(u: U64, s: I64) -> I64 ! {{}} {{\n    if u >= 10 && s == 2 {{\n        return 100 / (as_i64_wrap(u) / s)\n    }}\n    0\n}}\n"
                ),
                CaseKind::BuggyMixedU64I64DivZero,
            ),
            2 => (
                format!(
                    "pub fn {fn_name}(u: U64, s: I64) -> I64 ! {{}} {{\n    if s == -1 {{\n        return as_i64_wrap(u) / s\n    }}\n    0\n}}\n"
                ),
                CaseKind::BuggyMixedU64DivNegOneMin,
            ),
            3 => (
                format!(
                    "pub fn {fn_name}(a: &mut [I64; 4]) -> Unit ! {{}} {{\n    a[0] /= -1\n}}\n"
                ),
                CaseKind::BuggyIndexAssignI64MinDiv,
            ),
            4 => (
                format!(
                    "pub fn {fn_name}(u: U64, s: I64) -> I64 ! {{}} {{\n    if u >= 10 && s == 2 {{\n        let q: I64 = as_i64_wrap(u)\n        q /= s\n        return 100 / q\n    }}\n    0\n}}\n"
                ),
                CaseKind::BuggyMixedDivAssignZero,
            ),
            5 => (
                format!(
                    "pub fn {fn_name}(b: &mut BoxVal) -> Bool ! {{}} requires b.val == 1 {{\n    (b.val == 0 || reset_box(&mut b) != 0) || (100 / b.val > 0)\n}}\n"
                ),
                CaseKind::BuggyOrLhsMutDiv,
            ),
            6 => (
                format!(
                    "pub fn {fn_name}(flag: Bool, a: [U64; 5]) -> U64 ! {{}} {{\n    for i in (if flag {{ 0 }} else {{ -5 }})..5 {{\n        return a[i]\n    }}\n    0\n}}\n"
                ),
                CaseKind::BuggyIfSignedForRangeIdx,
            ),
            7 => (
                format!(
                    "pub fn {fn_name}(x: I64, d: U64) -> U64 ! {{}} requires x < 0 {{\n    if (x >> 1) < 0 {{\n        return 1 / d\n    }}\n    0\n}}\n"
                ),
                CaseKind::BuggySignedShrArithmeticBranchDiv,
            ),
            8 => (
                format!("pub fn {fn_name}() -> U64 ! {{}} {{\n    CONST_U8_ONE << 8\n}}\n"),
                CaseKind::BuggyConstNarrowU8Shift,
            ),
            9 => (
                format!(
                    "pub fn {fn_name}(CONST_K1: U64) -> U64 ! {{}} {{\n    100 / CONST_K1\n}}\n"
                ),
                CaseKind::BuggyShadowConstParamDiv,
            ),
            10 => (
                format!(
                    "pub fn {fn_name}(flag: Bool) -> U64 ! {{}} requires flag == true {{\n    let d: U64 = one_arm_if_five(flag)\n    100 / d\n}}\n"
                ),
                CaseKind::BuggyOneArmIfSummaryDiv,
            ),
            11 => (
                format!(
                    "pub fn {fn_name}(b: &mut BoxVal) -> Result<U32, U32> ! {{}} requires b.val == 5 {{\n    let _r: U32 = ok_lt_second(b.val, reset_box(b))?\n    Ok(100 / b.val)\n}}\n"
                ),
                CaseKind::BuggyCallArgMutOkDiffDiv,
            ),
            12 => (
                format!(
                    "pub fn {fn_name}(a: [U64; 4], lo: I64) -> U64 ! {{}} requires lo == 0 {{\n    for i in lo..4 {{\n        let _v: U64 = a[i]\n        i = -5\n    }}\n    0\n}}\n"
                ),
                CaseKind::BuggyForMutVarSignedBelowStartOob,
            ),
            13 => (
                format!(
                    "pub fn {fn_name}() -> U64 ! {{}} {{\n    let CONST_K1: U64 = 5\n    let v: U64 = ret_eq_k1()\n    10 / (v - 1)\n}}\n"
                ),
                CaseKind::BuggyConstShadowCalleeEnsDiv,
            ),
            14 => (
                format!(
                    "pub fn {fn_name}() -> U64 ! {{}} {{\n    let CONST_K1 = zero_u8()\n    100 / CONST_K1\n}}\n"
                ),
                CaseKind::BuggySmtUntypedLetConstShadowDiv,
            ),
            15 => (
                format!(
                    "pub fn {fn_name}() -> U64 ! {{}} {{\n    let big: U64 = 256\n    let v: U64 = echo_u8(as_u8_wrap(big))\n    10 / v\n}}\n"
                ),
                CaseKind::BuggyNarrowArgCalleeEnsDiv,
            ),
            16 => (
                format!(
                    "pub fn {fn_name}(flag: Bool) -> U64 ! {{}} requires flag == true ensures result > 0 {{\n    if flag {{\n        return\n    }}\n    1\n}}\n"
                ),
                CaseKind::BuggyBareRetEnsuresViolation,
            ),
            17 => (
                format!(
                    "pub fn {fn_name}(x: I64, flag: Bool) -> I64 ! {{}} requires x < 0 {{\n    let CONST_U8_ONE = if flag {{ let _u: U64 = 0\n x }} else {{ let _u: U64 = 0\n x }}\n    100 / (CONST_U8_ONE + 1)\n}}\n"
                ),
                CaseKind::BuggyShadowConstSignednessDiv,
            ),
            18 => (
                format!(
                    "pub fn {fn_name}(x: U64, flag: Bool) -> U64 ! {{}} {{\n    let v: U64 = x\n    for _k in 0..1 {{\n        while (if flag {{ break }} else {{ false }}) || (v == 0) {{\n            v = 1\n        }}\n        return 10 / v\n    }}\n    0\n}}\n"
                ),
                CaseKind::BuggyWhileCondBreakOrDiv,
            ),
            19 => (
                format!(
                    "pub fn {fn_name}(flag: Bool, x: I64) -> I64 ! {{}} requires x == 0 {{\n    let CONST_K1 = if flag {{ let _u: U64 = 0\n x }} else {{ let _u: U64 = 0\n x }}\n    while flag {{\n        CONST_K1 = 0\n        break\n    }}\n    100 / CONST_K1\n}}\n"
                ),
                CaseKind::BuggyWhileMutUntypedConstDiv,
            ),
            20 => (
                format!(
                    "pub fn {fn_name}(flag: Bool, x: I8) -> U64 ! {{}} {{\n    let v = if flag {{ ~x }} else {{ ~x }}\n    if v < 0 {{\n        return 10 / 0\n    }}\n    0\n}}\n"
                ),
                CaseKind::BuggyIfBitNotI8SignedNegDiv,
            ),
            21 => (
                format!(
                    "pub fn {fn_name}(a: [U64; 4], flag: Bool) -> U64 ! {{}} {{\n    let i: U64 = 10\n    a[(i + 0) + 0 * (if flag {{\n        i = 0\n        0\n    }} else {{\n        i = 0\n        0\n    }})]\n}}\n"
                ),
                CaseKind::BuggyIndexMutInsideIdxOob,
            ),
            22 => (
                format!(
                    "pub fn {fn_name}(a: [U64; 4], flag: Bool) -> U64 ! {{}} {{\n    let i: U32 = 10\n    let h: Handle<U64> = Handle::new(i + 0, if flag {{\n        i = 0\n        1\n    }} else {{\n        i = 0\n        1\n    }})\n    let idx: U32 = h.index()\n    a[idx]\n}}\n"
                ),
                CaseKind::BuggyHandleNewArgMutOob,
            ),
            23 => (
                format!(
                    "pub fn {fn_name}(h: Handle<U64>, a: [U64; 4]) -> Result<U64, U32> ! {{}} {{\n    let h: Handle<U64> = check_param_return_big_handle(h)?\n    let idx: U32 = h.index()\n    Ok(a[idx])\n}}\n"
                ),
                CaseKind::BuggyLetTryShadowHandleParamOob,
            ),
            24 => (
                format!(
                    "pub fn {fn_name}(x: U64) -> U64 ! {{}} requires x > 0 {{\n    let x: U8 = ret_zero_if_u8_zero(as_u8_wrap(x))\n    100 / x\n}}\n"
                ),
                CaseKind::BuggyLetShadowNarrowArgCallDiv,
            ),
            _ => (
                format!(
                    "pub fn {fn_name}(n: U64) -> Result<U64, U32> ! {{}} ensures n < 4 {{\n    let v = fail_gt3(n)?\n    Ok(v)\n}}\n"
                ),
                CaseKind::BuggyTryErrEnsuresViolation,
            ),
        },
        14 => match (idx / 16) % 27 {
            0 => (
                format!(
                    "pub fn {fn_name}(x: U16, s: U32) -> U64 ! {{}} requires s < 20 {{\n    x << s\n}}\n"
                ),
                CaseKind::BuggyShiftU16,
            ),
            1 => (
                format!(
                    "pub fn {fn_name}(s: I64, u: U64) -> I64 ! {{}} {{\n    if u > 0 {{\n        return s / as_i64_wrap(u)\n    }}\n    0\n}}\n"
                ),
                CaseKind::BuggyMixedI64MinDivU64Max,
            ),
            2 => (
                format!(
                    "pub fn {fn_name}(x: U32) -> U32 ! {{}} requires x < 10 {{\n    x = x + 1\n    10 / 0\n}}\n"
                ),
                CaseKind::BuggySelfAssignIncDiv,
            ),
            3 => (
                format!(
                    "pub fn {fn_name}(a: &mut [U64; 4], d: U64) -> Unit ! {{}} {{\n    a[0] /= d\n}}\n"
                ),
                CaseKind::BuggyIndexAssignDivZero,
            ),
            4 => (
                format!(
                    "pub fn {fn_name}(b: &mut BoxVal) -> U32 ! {{}} requires b.val == 1 {{\n    for i in b.val..set_box_10(&mut b) {{\n        if b.val >= 10 {{\n            return 10 / 0\n        }}\n    }}\n    0\n}}\n"
                ),
                CaseKind::BuggyForEndMutStartDiv,
            ),
            5 => (
                format!(
                    "pub fn {fn_name}(x: U8) -> U64 ! {{}} {{\n    match mk_res_u8(x) {{\n        Ok(v) => v << 8,\n        Err(_) => 0,\n    }}\n}}\n"
                ),
                CaseKind::BuggyMatchCallU8Shift,
            ),
            6 => (
                format!(
                    "pub fn {fn_name}(x: U64) -> U64 ! {{}} requires x == 1 ensures result == x {{\n    let x: U64 = 0\n    return 1\n}}\n"
                ),
                CaseKind::BuggyMutParamEnsuresTrap,
            ),
            7 => (
                format!(
                    "pub fn {fn_name}(x: U64) -> U64 ! {{}} requires x > 10 requires x < 5 {{\n    10 / 0\n}}\n"
                ),
                CaseKind::BuggyV1VacuousRequiresDiv,
            ),
            8 => (
                format!(
                    "pub fn {fn_name}(b: &mut BoxVal, d: U64) -> U64 ! {{}} requires b.val == 1 {{\n    if b.val == 1 && reset_box(b) == 0 && b.val == 0 {{\n        return 1 / d\n    }}\n    0\n}}\n"
                ),
                CaseKind::BuggyCondMutContradictionDiv,
            ),
            9 => (
                format!(
                    "pub fn {fn_name}(b: &mut BoxVal, d: U64) -> Bool ! {{}} requires b.val == 1 {{\n    (b.val == 1 && reset_box(b) == 0 && b.val == 0) && (1 / d > 0)\n}}\n"
                ),
                CaseKind::BuggyAndMutContradictionDiv,
            ),
            10 => (
                format!(
                    "pub fn {fn_name}(x: U64) -> U64 ! {{}} ensures result == 5 {{\n    5\n    let _y: U64 = x\n}}\n"
                ),
                CaseKind::BuggyAfterExprLetFallthroughEnsures,
            ),
            11 => (
                format!(
                    "pub fn {fn_name}(x: U64, y: I64, d: U64) -> U64 ! {{}} requires x == 18446744073709551615 && y == 0 {{\n    if wrap_add(as_i64_wrap(x), -1) < y {{\n        return 1 / d\n    }}\n    0\n}}\n"
                ),
                CaseKind::BuggyMixedU64AddNegOneLtDiv,
            ),
            12 => (
                format!(
                    "pub fn {fn_name}() -> U64 ! {{}} {{\n    for i in 1..4 {{\n        let _q: U64 = 10 / i\n        i = 18446744073709551615\n    }}\n    0\n}}\n"
                ),
                CaseKind::BuggyForMutVarU64WrapDiv,
            ),
            13 => (
                format!(
                    "pub fn {fn_name}(a: [U64; 4], x: I64) -> U64 ! {{}} requires x < 4 {{\n    let idx: U8 = as_u8_wrap(id_lt4_i64(x))\n    a[idx]\n}}\n"
                ),
                CaseKind::BuggyNarrowLetEnsuresOob,
            ),
            14 => (
                format!(
                    "pub fn {fn_name}(a: [U64; 4], limit: I64) -> Result<U64, U32> ! {{}} requires limit >= 0 && limit <= 4 {{\n    let idx: U64 = wrap_neg_ok(limit)?\n    Ok(a[idx])\n}}\n"
                ),
                CaseKind::BuggyWrapOkParamDiffOob,
            ),
            15 => (
                format!(
                    "pub fn {fn_name}(a: [U64; 4]) -> Result<U64, U32> ! {{}} {{\n    let lim: I64 = -1\n    let idx: U8 = ok_lt_u8_100(as_u8_wrap(lim))?\n    Ok(a[idx])\n}}\n"
                ),
                CaseKind::BuggyNarrowArgOkDiffOob,
            ),
            16 => (
                format!(
                    "pub fn {fn_name}(b: BoxVal) -> Result<U32, U32> ! {{}} requires b.val == 1 {{\n    let _r: U32 = guard_mut_by_val_err(b)?\n    Ok(10 / 0)\n}}\n"
                ),
                CaseKind::BuggyGuardMutByValEnsuresDiv,
            ),
            17 => (
                format!(
                    "pub fn {fn_name}(flag: Bool, a: U8, b: U64) -> U64 ! {{}} requires a > 0 requires b == 256 {{\n    let v = if flag {{ a }} else {{ as_u8_wrap(b) }}\n    100 / v\n}}\n"
                ),
                CaseKind::BuggyIfMixedU8U64TruncDiv,
            ),
            18 => (
                format!(
                    "pub fn {fn_name}(x: U64, flag: Bool) -> U64 ! {{}} {{\n    let v: U64 = x\n    for _k in 0..1 {{\n        while (if flag {{ break }} else {{ false }}) || ((v & 1) == 0) {{\n            v = 1\n        }}\n        return 10 / (v & 1)\n    }}\n    0\n}}\n"
                ),
                CaseKind::BuggyWhileCondBreakV2Div,
            ),
            19 => (
                format!(
                    "pub fn {fn_name}(flag: Bool, x: I8, y: I8) -> I64 ! {{}} {{\n    (if flag {{ x & y }} else {{ return 0 }}) << 8\n}}\n"
                ),
                CaseKind::BuggyIfOneExitI8BitAndShift,
            ),
            20 => (
                format!(
                    "pub fn {fn_name}(flag: Bool, a: U8, b: U64) -> U64 ! {{}} requires b == 4294967296 {{\n    let a64: U64 = a\n    let v = if flag {{ a64 / 2 }} else {{ b }}\n    if v > 4294967295 {{\n        return 10 / 0\n    }}\n    0\n}}\n"
                ),
                CaseKind::BuggyIfNarrowDivU32GtMaxDiv,
            ),
            21 => (
                format!(
                    "pub fn {fn_name}(flag: Bool, x: U64) -> U64 ! {{}} {{\n    while flag {{\n        for _j in (if x == 0 {{\n            break\n        }} else {{\n            0\n        }})..1 {{\n        }}\n    }}\n    if flag {{\n        return 10 / 0\n    }}\n    0\n}}\n"
                ),
                CaseKind::BuggyWhileForHeaderBreakDiv,
            ),
            22 => (
                format!(
                    "pub fn {fn_name}(a: [U64; 4], flag: Bool) -> U64 ! {{}} ensures result == 1 {{\n    let y: U64 = 1\n    return (y + 0) + 1 - (0 * a[if flag {{\n        y = 2\n        0\n    }} else {{\n        y = 2\n        0\n    }}] + y)\n}}\n"
                ),
                CaseKind::BuggySmtReturnMutEnsures,
            ),
            23 => (
                format!(
                    "pub fn {fn_name}(m: Msg) -> I64 ! {{}} {{\n    match m {{\n        Msg::Neg(b) => b << 8,\n        Msg::Byte(_) => 0,\n        Msg::Empty => 0,\n    }}\n}}\n"
                ),
                CaseKind::BuggyQualifiedEnumMatchI8Shift,
            ),
            24 => (
                format!(
                    "pub fn {fn_name}() -> Unit ! {{}} ensures CONST_K1 == 1 {{\n    let CONST_K1: U64 = 0\n    let _y: U64 = CONST_K1\n}}\n"
                ),
                CaseKind::BuggyTopLetShadowConstFallthroughEnsures,
            ),
            25 => (
                format!(
                    "pub fn {fn_name}(x: U64) -> Unit ! {{}} requires (x & 1) == 1 ensures (x & 1) == 1 {{\n    let x: U64 = 0\n    let _y: U64 = x\n}}\n"
                ),
                CaseKind::BuggyTopLetShadowParamFallthroughEnsures,
            ),
            _ => (
                format!(
                    "pub fn {fn_name}(x: U64) -> U64 ! {{}} requires (x ^ 1) == x {{\n    10 / 0\n}}\n"
                ),
                CaseKind::BuggyV2BitwiseVacuousRequiresDiv,
            ),
        },
        _ => match (idx / 16) % 65 {
            0 => (
                format!(
                    "pub fn {fn_name}(i: U32) -> U64 ! {{}} requires i <= {arr_len} {{\n    let a: [U64; {arr_len}] = [0; {arr_len}]\n    a[i]\n}}\n"
                ),
                CaseKind::BuggyIdx,
            ),
            1 => (
                format!(
                    "pub fn {fn_name}(b: &mut BoxVal) -> U32 ! {{}} requires b.val > 0 {{\n    let _z = reset_box(&mut b)\n    100 / b.val\n}}\n"
                ),
                CaseKind::BuggyMutBorrowDiv,
            ),
            2 => (
                format!(
                    "pub fn {fn_name}() -> U32 ! {{}} {{\n    let d: U32 = 1\n    loop {{\n        d = 0\n        break\n    }}\n    100 / d\n}}\n"
                ),
                CaseKind::BuggyLoopDiv,
            ),
            3 => (
                format!(
                    "pub fn {fn_name}(x: U64) -> U64 ! {{}} requires x >= 1 {{\n    10 / wrap_add(x, 1)\n}}\n"
                ),
                CaseKind::BuggyWrapAddDiv,
            ),
            4 => (
                format!(
                    "pub fn {fn_name}(x: U64) -> U64 ! {{}} requires x == 0 {{\n    if wrap_sub(x, 1) == 18446744073709551615 {{\n        return 1 / 0\n    }}\n    0\n}}\n"
                ),
                CaseKind::BuggyUnderflowEq,
            ),
            5 => (
                format!(
                    "pub fn {fn_name}(a: [U64; 11], x: U32, y: U32) -> U64 ! {{}} {{\n    if x <= wrap_sub(10, y) {{\n        return a[x + y]\n    }}\n    0\n}}\n"
                ),
                CaseKind::BuggyUnguardedSubSum,
            ),
            6 => (
                format!(
                    "pub fn {fn_name}(x: U8) -> U64 ! {{}} requires x == 255 {{\n    let x64: U64 = x\n    if x64 + 1 > 255 {{\n        return 10 / 0\n    }}\n    0\n}}\n"
                ),
                CaseKind::BuggyU8AddGt255,
            ),
            7 => (
                format!(
                    "pub fn {fn_name}(x: U8) -> U64 ! {{}} {{\n    if x != 256 {{\n        return 10 / 0\n    }}\n    0\n}}\n"
                ),
                CaseKind::BuggyU8Ne256,
            ),
            8 => (
                format!(
                    "pub fn {fn_name}() -> U32 ! {{}} {{\n    let i: U32 = 0\n    while i < 10 {{\n        break\n    }}\n    if i < 10 {{\n        return 10 / 0\n    }}\n    0\n}}\n"
                ),
                CaseKind::BuggyWhileBreakDiv,
            ),
            9 => (
                format!(
                    "pub fn {fn_name}() -> I64 ! {{}} {{\n    for i in -3..3 {{\n        let _q: I64 = 10 / i\n    }}\n    0\n}}\n"
                ),
                CaseKind::BuggySignedForRangeDiv,
            ),
            10 => (
                format!(
                    "pub fn {fn_name}() -> U64 ! {{}} {{\n    let n: U64 = 4\n    for i in 0..n {{\n        let q: U64 = 10 / (n - i)\n        n = 1\n    }}\n    0\n}}\n"
                ),
                CaseKind::BuggyForMutEndDiv,
            ),
            11 => (
                format!(
                    "pub fn {fn_name}(a: U32) -> U32 ! {{}} {{\n    let x: U32 = 1\n    let r: Result<U32, U32> = Ok(a)\n    match r {{\n        Ok(x) => 10 / x,\n        Err(_) => 0,\n    }}\n}}\n"
                ),
                CaseKind::BuggyMatchShadowDiv,
            ),
            12 => (
                format!(
                    "pub fn {fn_name}(flag: Bool, a: U32) -> U32 ! {{}} {{\n    let x: U32 = a\n    if flag {{\n        let x: U32 = 1\n    }} else {{\n        return 0\n    }}\n    10 / x\n}}\n"
                ),
                CaseKind::BuggyIfShadowEscapeDiv,
            ),
            13 => (
                format!(
                    "pub fn {fn_name}(b: &mut BoxU8) -> U32 ! {{}} {{\n    b.x = 255\n    b.x = wrap_add(b.x, 1)\n    10 / b.x\n}}\n"
                ),
                CaseKind::BuggyFieldU8WrapDiv,
            ),
            14 => (
                format!(
                    "pub fn {fn_name}(b: &mut BoxVal) -> U32 ! {{}} requires b.val == 1 {{\n    while b.val < 10 {{\n        let _z = reset_box(&mut b)\n        let _q: U32 = 100 / b.val\n        b.val += 1\n    }}\n    0\n}}\n"
                ),
                CaseKind::BuggyWhileMutBorrowMonotoneDiv,
            ),
            15 => (
                format!(
                    "pub fn {fn_name}() -> U64 ! {{}} {{\n    let i: U8 = 16\n    while i < 200 {{\n        i = wrap_add(i, 60)\n        i = wrap_add(i, 60)\n        let _q: U64 = 10 / i\n    }}\n    0\n}}\n"
                ),
                CaseKind::BuggyWhileDoubleStepWrapDiv,
            ),
            16 => (
                format!(
                    "pub fn {fn_name}(x: U32) -> U32 ! {{}} {{\n    let r: U32 = guarded_nz(x)\n    10 / r\n}}\n"
                ),
                CaseKind::BuggyRequiresElseEnsuresDiv,
            ),
            17 => (
                format!(
                    "pub fn {fn_name}(x: U64, y: I64) -> U64 ! {{}} requires y == 0 {{\n    if x < y {{\n        return 10 / 0\n    }}\n    0\n}}\n"
                ),
                CaseKind::BuggyU64LtZeroSignedDiv,
            ),
            18 => (
                format!(
                    "pub fn {fn_name}() -> U32 ! {{}} {{\n    let x: U32 = 1\n    let x: U32 = dec_nonzero(x)\n    10 / x\n}}\n"
                ),
                CaseKind::BuggySelfShadowEnsuresDiv,
            ),
            19 => (
                format!(
                    "pub fn {fn_name}(x: U64) -> U64 ! {{}} {{\n    if x == -1 {{\n        return 10 / 0\n    }}\n    0\n}}\n"
                ),
                CaseKind::BuggyU64EqNegOneDiv,
            ),
            20 => (
                format!(
                    "pub fn {fn_name}(x: U8) -> U64 ! {{}} {{\n    if ~x == 255 {{\n        return 10 / 0\n    }}\n    0\n}}\n"
                ),
                CaseKind::BuggyBitNotU8Eq255Div,
            ),
            21 => (
                format!(
                    "pub fn {fn_name}(b: &mut BoxVal) -> U32 ! {{}} requires b.val == 1 {{\n    if b.val != 0 && reset_box(&mut b) == 0 {{\n        return 100 / b.val\n    }}\n    0\n}}\n"
                ),
                CaseKind::BuggyIfCondMutDiv,
            ),
            22 => (
                format!(
                    "pub fn {fn_name}(a: U8, b: U16) -> U64 ! {{}} requires a == 200 && b == 200 {{\n    let m = a + b\n    if m > 255 {{\n        return 10 / 0\n    }}\n    0\n}}\n"
                ),
                CaseKind::BuggyU8LetAddGt255Div,
            ),
            23 => (
                format!(
                    "pub fn {fn_name}(a: I8, b: I8) -> U64 ! {{}} requires a == -1 && b == -1 {{\n    let m = a & b\n    if m < 0 {{\n        return 10 / 0\n    }}\n    0\n}}\n"
                ),
                CaseKind::BuggyI8LetBitAndNegDiv,
            ),
            24 => (
                format!(
                    "pub fn {fn_name}(a: I8, s: I8) -> U64 ! {{}} requires a == 1 && s == 7 {{\n    let m = a << s\n    if m < 0 {{\n        return 10 / 0\n    }}\n    0\n}}\n"
                ),
                CaseKind::BuggyI8LetShlNegDiv,
            ),
            25 => (
                format!(
                    "pub fn {fn_name}(a: [U8; 4], i: U32) -> U64 ! {{}} requires i < 4 {{\n    a[i] << 8\n}}\n"
                ),
                CaseKind::BuggyArrU8ElemShiftDiv,
            ),
            26 => (
                format!(
                    "pub fn {fn_name}(x: U64) -> Unit ! {{}} ensures x == 0 {{\n    let _y: U64 = x\n}}\n"
                ),
                CaseKind::BuggyUnitFallthroughEnsures,
            ),
            27 => (
                format!(
                    "pub fn {fn_name}(flag: Bool) -> U64 ! {{}} {{\n    let d: U64 = maybe_nz(flag)\n    100 / d\n}}\n"
                ),
                CaseKind::BuggyFallthroughZeroSummaryDiv,
            ),
            28 => (
                format!(
                    "pub fn {fn_name}(xor: U64, a_b: U64, a: PairB) -> U64 ! {{}} requires xor > 0 && a_b > 0 {{\n    let d: U64 = a.b\n    (xor + a_b) / d\n}}\n"
                ),
                CaseKind::BuggySmtReservedAndCollidingParamDiv,
            ),
            29 => (
                format!(
                    "pub fn {fn_name}(i: U32) -> U64 ! {{}} requires i <= 4 {{\n    let a = [1, 2, 3, 4]\n    a[i]\n}}\n"
                ),
                CaseKind::BuggyUntypedArrLitOob,
            ),
            30 => (
                format!(
                    "pub fn {fn_name}(c: Bool, x: U8) -> U8 ! {{}} requires x == 255 ensures result == 1 {{\n    if c {{\n        let _a: U8 = x + 1\n    }} else {{\n        let _b: U8 = x + 1\n    }}\n    1\n}}\n"
                ),
                CaseKind::BuggyIfBothTrapEnsures,
            ),
            31 => (
                format!(
                    "pub fn {fn_name}(o: Option<U8>, x: U8) -> U8 ! {{}} requires x == 255 ensures result == 1 {{\n    let _y: U8 = match o {{\n        Some(_) => x + 1,\n        None => x + 1,\n    }}\n    1\n}}\n"
                ),
                CaseKind::BuggyMatchBothTrapEnsures,
            ),
            32 => (
                format!(
                    "pub fn {fn_name}(x: U8) -> U8 ! {{}} requires x < 255 ensures result > x {{\n    x + 1\n}}\n"
                ),
                CaseKind::SafeTrapOvfAddGtU8,
            ),
            33 => (
                format!(
                    "pub fn {fn_name}(x: I8) -> I8 ! {{}} requires x > -128 ensures result > -128 {{\n    -x\n}}\n"
                ),
                CaseKind::SafeNegI8GtMin,
            ),
            34 => (
                format!(
                    "pub fn {fn_name}(x: U8) -> U8 ! {{}} ensures (x + 1) <= 255 {{\n    0\n}}\n"
                ),
                CaseKind::BuggyEnsuresOverflowAdd,
            ),
            35 => (
                format!(
                    "pub fn {fn_name}(x: U8) -> U8 ! {{}} ensures (x + 1) >= 1 ensures (x & 255) < 255 {{\n    x\n}}\n"
                ),
                CaseKind::BuggyEnsuresMultiClauseOverflowLeak,
            ),
            36 => (
                format!(
                    "pub fn {fn_name}(x: U8) -> U8 ! {{}} requires x < 255 ensures (x + 1) <= 255 {{\n    x\n}}\n"
                ),
                CaseKind::SafeEnsuresGuardedAdd,
            ),
            37 => (
                format!(
                    "pub fn {fn_name}(x: U8, y: U8) -> U8 ! {{}} requires (x & 255) == 1 requires (x / y) == 255 ensures result == 1 {{\n    if y == 0 {{\n        return 1\n    }}\n    0\n}}\n"
                ),
                CaseKind::BuggyV2RequiresDivZeroVacuous,
            ),
            38 => (
                format!(
                    "pub fn {fn_name}(x: U8, s: U8) -> U8 ! {{}} requires (s & 255) == 8 requires (x << s) == 0 ensures result == 0 {{\n    0\n}}\n"
                ),
                CaseKind::BuggyV2RequiresShiftOobVacuous,
            ),
            39 => (
                format!(
                    "pub fn {fn_name}(a: [U8; 4], x: U8) -> U8 ! {{}} requires (x == 0) || (x == 255) ensures (a[x + 1] == 0) || true {{\n    0\n}}\n"
                ),
                CaseKind::BuggyEnsuresIndexOvfAdd,
            ),
            40 => (
                format!(
                    "pub fn {fn_name}(a: [U8; 4], i: U8) -> U8 ! {{}} requires (i & 255) == 4 requires a[i] == 0 ensures result == 0 {{\n    0\n}}\n"
                ),
                CaseKind::BuggyV2RequiresIndexOobVacuous,
            ),
            41 => (
                format!(
                    "pub fn {fn_name}(a: [U8; 4], i: U8) -> U8 ! {{}} requires i < 4 ensures (a[i] == 0) || true {{\n    0\n}}\n"
                ),
                CaseKind::SafeEnsuresDisjIndexGuarded,
            ),
            42 => (
                format!(
                    "pub fn {fn_name}(a: U8) -> U64 ! {{}} {{\n    let m = a / 2\n    m << 8\n}}\n"
                ),
                CaseKind::BuggyDivConstShiftDiv,
            ),
            43 => (
                format!(
                    "pub fn {fn_name}(x: U8) -> U8 ! {{}} requires x == 255 ensures result == 1 {{\n    (x == 255) && ((x + 1) > 0)\n    1\n}}\n"
                ),
                CaseKind::BuggyShortCircuitAndAlwaysTrapEnsures,
            ),
            44 => (
                format!(
                    "pub fn {fn_name}(x: U8) -> U8 ! {{}} requires x == 255 ensures result == 1 {{\n    if opaque_coin(x) {{\n        let _a: U8 = x + 1\n    }} else {{\n        let _b: U8 = x + 1\n    }}\n    1\n}}\n"
                ),
                CaseKind::BuggyIfOpaqueCondBothTrapEnsures,
            ),
            45 => (
                format!(
                    "pub fn {fn_name}(x: U8) -> U8 ! {{}} requires x == 0 {{\n    let y: U8 = x\n    while (y + 1) < 5 {{\n        y = 255\n        break\n    }}\n    100 / (255 - y)\n}}\n"
                ),
                CaseKind::BuggyWhileBreakCondTrapDiv,
            ),
            46 => (
                format!(
                    "pub fn {fn_name}(x: U8) -> U8 ! {{}} requires x == 0 ensures result < 255 {{\n    let y: U8 = x\n    while (y + 1) < 5 {{\n        y = 255\n        break\n    }}\n    y\n}}\n"
                ),
                CaseKind::BuggyWhileBreakCondTrapEnsures,
            ),
            47 => (
                format!(
                    "pub fn {fn_name}(c: Bool, x: U8) -> U8 ! {{}} requires x == 255 ensures result == 1 {{\n    let r: U8 = taut_req_ens1(if c {{ x + 1 }} else {{ 0 }})\n    r\n}}\n"
                ),
                CaseKind::BuggyCalleeReqIfArgTrapSummary,
            ),
            48 => (
                format!(
                    "pub fn {fn_name}(x: &mut U8) -> U64 ! {{}} requires x < 10 {{\n    x += 1\n    100 / (x - 1)\n}}\n"
                ),
                CaseKind::BuggyMutRefScalarAddAssignDiv,
            ),
            49 => (
                format!(
                    "pub fn {fn_name}(c: Bool, x: U8) -> U64 ! {{}} requires x == 255 ensures result == 256 {{\n    wrap_add(x, if c {{ 1 }} else {{ 1 }})\n}}\n"
                ),
                CaseKind::BuggyIfLitWrap,
            ),
            50 => (
                format!(
                    "pub fn {fn_name}(a: &mut [U8; 4], i: U32) -> U8 ! {{}} requires (i & 7) == 4 ensures (result & 1) == 1 {{\n    a[i] = 1\n    1\n}}\n"
                ),
                CaseKind::BuggyIndexAssignBitwiseOobTrap,
            ),
            51 => (
                format!(
                    "pub fn {fn_name}(x: U64, h: Handle<U64>) -> U64 ! {{}} requires ((x ^ 1) == x) && (h == h) {{\n    10 / 0\n}}\n"
                ),
                CaseKind::BuggyV2ConjVacuousRequiresDiv,
            ),
            52 => (
                format!(
                    "pub fn {fn_name}(x: U8) -> U64 ! {{}} requires ((x | 255) + 1) > 0 else 0 {{\n    10 / 0\n}}\n"
                ),
                CaseKind::BuggyV2RequiresElseAlwaysTrapsEnsures,
            ),
            53 => (
                format!(
                    "pub fn {fn_name}() -> Bool ! {{}} ensures result == false {{\n    (~(-0)) < 0\n}}\n"
                ),
                CaseKind::BuggyBitNotNegLitCmp,
            ),
            54 => (
                format!(
                    "pub fn {fn_name}() -> U64 ! {{}} ensures result == 0 {{\n    for i in (-1)..2 {{\n        if (~i) < 0 {{\n            return 1\n        }}\n    }}\n    0\n}}\n"
                ),
                CaseKind::BuggyBitNotSignedForLit,
            ),
            55 => (
                format!("pub fn {fn_name}() -> U64 ! {{}} {{\n    CONST_BOOM_DIV\n}}\n"),
                CaseKind::BuggyConstDivZeroBody,
            ),
            56 => (
                format!(
                    "pub fn {fn_name}() -> U64 ! {{}} ensures (CONST_BOOM_SHL == 0) || true {{\n    0\n}}\n"
                ),
                CaseKind::BuggyConstShlOobEnsures,
            ),
            57 => (
                format!(
                    "pub fn {fn_name}() -> U8 ! {{}} ensures result == 1 {{\n    let _x: U8 = CONST_BOOM_ADD\n    1\n}}\n"
                ),
                CaseKind::BuggyConstAddOvfEnsures,
            ),
            58 => (
                format!(
                    "pub fn {fn_name}(y: I8) -> I8 ! {{}} requires y == 0 ensures result == 0 {{\n    ((~0) << 8) + y\n}}\n"
                ),
                CaseKind::BuggyBitNotShlI8AddEnsures,
            ),
            59 => (
                format!(
                    "pub fn {fn_name}(y: I8) -> I8 ! {{}} requires y == -1 {{\n    ((~0) << 8) / y\n}}\n"
                ),
                CaseKind::BuggyBitNotShlI8DivOvf,
            ),
            60 => (
                format!(
                    "pub fn {fn_name}(y: U8) -> Bool ! {{}} requires y == 2 ensures result {{\n    if (((~0) << 8) / y) > 255 {{\n        return true\n    }}\n    false\n}}\n"
                ),
                CaseKind::BuggyBitNotShlU8DivEnsures,
            ),
            61 => (
                format!(
                    "pub fn {fn_name}() -> U8 ! {{}} ensures (CONST_BOOM_ARR[0] == 0) || true {{\n    0\n}}\n"
                ),
                CaseKind::BuggyConstArrEnsures,
            ),
            62 => (
                format!(
                    "pub fn {fn_name}() -> I64 ! {{}} {{\n    if (-(~0)) < 0 {{\n        return 0\n    }}\n    10 / 0\n}}\n"
                ),
                CaseKind::BuggyNegBitNotDivZero,
            ),
            63 => (
                format!(
                    "pub fn {fn_name}() -> I64 ! {{}} ensures result == 0 {{\n    for i in (-9223372036854775808)..(-9223372036854775807) {{\n        if (-i) < 0 {{\n            return 0\n        }}\n    }}\n    1\n}}\n"
                ),
                CaseKind::BuggyForNegI64MinEnsures,
            ),
            _ => (
                format!(
                    "pub fn {fn_name}() -> I64 ! {{}} ensures result == 0 {{\n    for i in (-9223372036854775808)..(-9223372036854775807) {{\n        if (-(i + 0)) < 0 {{\n            return 0\n        }}\n    }}\n    1\n}}\n"
                ),
                CaseKind::BuggyForNegAddZeroMinEnsures,
            ),
        },
    };
    (fn_name, src.0, src.1)
}

fn append_driver_call(drv: &mut String, idx: usize, name: &str, kind: CaseKind) {
    let arr_len = (idx % 8) + 4;
    let cap = 100 + (idx as u64) * 3;
    match kind {
        CaseKind::DivU64Guarded | CaseKind::RemU64Guarded => {
            drv.push_str(&format!(
                "    sink ^= sn_{name}(0u, 1u);\n    sink ^= sn_{name}(UINT64_MAX, 1u);\n    sink ^= sn_{name}(UINT64_MAX, UINT64_MAX);\n    sink ^= sn_{name}(123456u, 7u);\n"
            ));
        }
        CaseKind::ShiftU8Guarded => {
            drv.push_str(&format!(
                "    sink ^= sn_{name}(255u, 0u);\n    sink ^= sn_{name}(1u, 7u);\n"
            ));
        }
        CaseKind::ShiftU16Guarded => {
            drv.push_str(&format!(
                "    sink ^= sn_{name}(65535u, 0u);\n    sink ^= sn_{name}(65535u, 15u);\n"
            ));
        }
        CaseKind::ShiftU32Guarded => {
            drv.push_str(&format!(
                "    sink ^= (uint64_t)sn_{name}(UINT32_MAX, 0u);\n    sink ^= (uint64_t)sn_{name}(1u, 31u);\n    sink ^= (uint64_t)sn_{name}(42u, 17u);\n"
            ));
        }
        CaseKind::ShiftU64Guarded => {
            drv.push_str(&format!(
                "    sink ^= sn_{name}(UINT64_MAX, 0u);\n    sink ^= sn_{name}(UINT64_MAX, 63u);\n    sink ^= sn_{name}(42u, 17u);\n"
            ));
        }
        CaseKind::ShiftI64ArithmeticShrGuarded => {
            drv.push_str(&format!(
                "    sink ^= (uint64_t)sn_{name}(-1);\n    sink ^= (uint64_t)sn_{name}(-4);\n    sink ^= (uint64_t)sn_{name}(INT64_MIN);\n"
            ));
        }
        CaseKind::ShiftI64ShlReturnCoerceGuarded => {
            drv.push_str(&format!("    sink ^= (uint64_t)sn_{name}(1);\n"));
        }
        CaseKind::DivI32Guarded => {
            drv.push_str(&format!(
                "    sink ^= (uint64_t)sn_{name}(-999, -1);\n    sink ^= (uint64_t)sn_{name}(12345, 7);\n"
            ));
        }
        CaseKind::DivI64Guarded => {
            drv.push_str(&format!(
                "    sink ^= (uint64_t)sn_{name}(-999, -1);\n    sink ^= (uint64_t)sn_{name}(12345, 7);\n"
            ));
        }
        CaseKind::ArrIdxU32Guarded => {
            let last = arr_len - 1;
            drv.push_str(&format!(
                "    sink ^= sn_{name}(0u);\n    sink ^= sn_{name}({last}u);\n"
            ));
        }
        CaseKind::Matrix2dIdxGuarded => {
            drv.push_str(&format!(
                "    {{\n        srx_arr_arr_u64_4_8_t mat_{idx} = {{0}};\n        mat_{idx}.data[0].data[0] = 11u;\n        mat_{idx}.data[7].data[3] = 99u;\n        sink ^= sn_{name}(mat_{idx}, 0u, 0u);\n        sink ^= sn_{name}(mat_{idx}, 7u, 3u);\n    }}\n"
            ));
        }
        CaseKind::WhileSumGuarded | CaseKind::ForSumGuarded => {
            drv.push_str(&format!(
                "    sink ^= sn_{name}(0u);\n    sink ^= sn_{name}({arr_len}u);\n"
            ));
        }
        CaseKind::IndexAssignOpGuarded => {
            drv.push_str(&format!(
                "    sink ^= sn_{name}(1u, 0u);\n    sink ^= sn_{name}(7u, 7u);\n"
            ));
        }
        CaseKind::EnsuresAddGuarded => {
            drv.push_str(&format!(
                "    sink ^= (uint64_t)sn_{name}(0u, 0u);\n    sink ^= (uint64_t)sn_{name}({cap}u, {cap}u);\n"
            ));
        }
        CaseKind::SafeTrapOvfAddGtU8 => {
            drv.push_str(&format!(
                "    sink ^= (uint64_t)sn_{name}(0u);\n    sink ^= (uint64_t)sn_{name}(254u);\n"
            ));
        }
        CaseKind::SafeNegI8GtMin => {
            drv.push_str(&format!(
                "    sink ^= (uint64_t)sn_{name}(-127);\n    sink ^= (uint64_t)sn_{name}(127);\n"
            ));
        }
        CaseKind::SafeEnsuresGuardedAdd => {
            drv.push_str(&format!(
                "    sink ^= (uint64_t)sn_{name}(0u);\n    sink ^= (uint64_t)sn_{name}(254u);\n"
            ));
        }
        CaseKind::SafeEnsuresDisjIndexGuarded => {
            drv.push_str(&format!(
                "    {{\n        srx_arr_u8_4_t arr_{idx} = {{{{0u, 1u, 2u, 3u}}}};\n        sink ^= (uint64_t)sn_{name}(arr_{idx}, 0u);\n        sink ^= (uint64_t)sn_{name}(arr_{idx}, 3u);\n    }}\n"
            ));
        }
        _ => {}
    }
}

/// Runs batched differential soundness checks across `config.count` generated programs.
pub fn run_differential_soundness(config: &SoundnessConfig) -> Result<SoundnessReport, String> {
    if config.count == 0 {
        return Err("soundness --count must be >= 1".to_owned());
    }
    let start = Instant::now();
    let cc = detect_cc();
    let ubsan_enabled = if let Some(ref compiler) = cc {
        let probe_dir = TempDir::new("ubprobe")?;
        cc_supports_ubsan(compiler, &probe_dir.path)
    } else {
        false
    };

    let mut total_proved = 0usize;
    let mut total_buggy = 0usize;
    let mut c11_batches = 0usize;
    let mut c11_executed_fns = 0usize;
    let mut solver_checked_fns = 0usize;
    let mut solver_queries = 0usize;
    let mut seen_by_kind: BTreeMap<CaseKind, usize> = BTreeMap::new();

    let mut batch_start = 0usize;
    let mut batch_idx = 0usize;
    while batch_start < config.count {
        let batch_end = batch_start.saturating_add(BATCH_SIZE).min(config.count);
        let batch_len = batch_end - batch_start;
        let batch_label = format!("soundness_batch_{batch_idx}.sn");

        let mut combined_sn = String::from(PRELUDE);
        combined_sn.push('\n');
        let mut cases = Vec::with_capacity(batch_len);
        for idx in batch_start..batch_end {
            let (name, src, kind) = generate_case(idx);
            combined_sn.push_str(&src);
            combined_sn.push('\n');
            cases.push((idx, name, src, kind));
        }

        let v1_report = verify_source(&batch_label, &combined_sn, &VerifyConfig::default())
            .map_err(|d| format!("batch {batch_idx} check failed: {d:?}"))?;
        if v1_report.functions.len() != batch_len + PRELUDE_FN_COUNT {
            return Err(format!(
                "batch {batch_idx}: expected {} functions, got {}",
                batch_len + PRELUDE_FN_COUNT,
                v1_report.functions.len()
            ));
        }

        let smt_report =
            emit_source_smt2(&batch_label, &combined_sn, TargetProfile::default(), false)
                .map_err(|d| format!("batch {batch_idx} smt2 emit failed: {d:?}"))?;
        if smt_report.obligations.is_empty() {
            return Err(format!("batch {batch_idx}: empty SMT2 obligation set"));
        }
        for obl in &smt_report.obligations {
            if !obl.script.contains("(set-logic QF_BV)") {
                return Err(format!(
                    "batch {batch_idx}: missing QF_BV logic in {}",
                    obl.fn_name
                ));
            }
        }

        let mut proved_cases = Vec::new();
        for (idx, name, _src, kind) in &cases {
            let rep = v1_report
                .find_fn(name)
                .ok_or_else(|| format!("batch {batch_idx}: missing {name} in report"))?;
            if kind.is_buggy() {
                if rep.verdict == VerifyVerdict::Proved {
                    return Err(format!(
                        "SOUNDNESS BUG: V1 proved buggy function {name} (idx={idx}): {rep:#?}"
                    ));
                }
                if matches!(
                    *kind,
                    CaseKind::BuggyV1VacuousRequiresDiv
                        | CaseKind::BuggyBinConstVacuousRequiresDiv
                        | CaseKind::BuggyV2RequiresShiftOobVacuous
                        | CaseKind::BuggyV2RequiresIndexOobVacuous
                ) && (!rep.vacuous || rep.verdict != VerifyVerdict::Unknown)
                {
                    return Err(format!(
                        "expected V1 vacuous requires on {name} (idx={idx}), got {rep:#?}"
                    ));
                }
                total_buggy = total_buggy.saturating_add(1);
            } else {
                if rep.verdict != VerifyVerdict::Proved {
                    return Err(format!(
                        "expected guarded function {name} (idx={idx}) proved, got {rep:#?}"
                    ));
                }
                total_proved = total_proved.saturating_add(1);
                proved_cases.push((*idx, name.clone(), *kind));
            }
        }

        if let Some(ref solver) = config.solver_path
            && config.solver_samples_per_kind > 0
        {
            let mut kind_by_fn: BTreeMap<String, (CaseKind, &str)> = BTreeMap::new();
            for (_idx, name, src, kind) in &cases {
                let count = seen_by_kind.entry(*kind).or_insert(0);
                if *count < config.solver_samples_per_kind {
                    kind_by_fn.insert(name.clone(), (*kind, src.as_str()));
                    *count = count.saturating_add(1);
                }
            }
            if !kind_by_fn.is_empty() {
                let mut queries_by_fn: BTreeMap<String, Vec<SolverAnswer>> = BTreeMap::new();
                for obl in &smt_report.obligations {
                    if let Some((kind, _)) = kind_by_fn.get(&obl.fn_name)
                        && !matches!(
                            *kind,
                            CaseKind::BuggyV2BitwiseVacuousRequiresDiv
                                | CaseKind::BuggyV2RequiresDivZeroVacuous
                                | CaseKind::BuggyV2RequiresShiftOobVacuous
                                | CaseKind::BuggyV2RequiresIndexOobVacuous
                                | CaseKind::BuggyV2ConjVacuousRequiresDiv
                                | CaseKind::BuggyV2RequiresElseAlwaysTrapsEnsures
                                | CaseKind::BuggyIfBothTrapEnsures
                                | CaseKind::BuggyMatchBothTrapEnsures
                                | CaseKind::BuggyShortCircuitAndAlwaysTrapEnsures
                                | CaseKind::BuggyIfOpaqueCondBothTrapEnsures
                                | CaseKind::BuggyConstAddOvfEnsures
                                | CaseKind::BuggyBitNotShlI8AddEnsures
                                | CaseKind::BuggyConstArrEnsures
                        )
                    {
                        let ans =
                            run_smt2_query(solver, &obl.script, config.rlimit, config.timeout_ms);
                        solver_queries = solver_queries.saturating_add(1);
                        queries_by_fn
                            .entry(obl.fn_name.clone())
                            .or_default()
                            .push(ans);
                    }
                }
                for (fn_name, (kind, fn_src)) in &kind_by_fn {
                    if matches!(
                        *kind,
                        CaseKind::BuggyV1VacuousRequiresDiv
                            | CaseKind::BuggyBinConstVacuousRequiresDiv
                    ) {
                        if queries_by_fn.contains_key(fn_name) {
                            return Err(format!(
                                "batch {batch_idx}: emit_source_smt2 must skip V1 vacuous {fn_name}"
                            ));
                        }
                        solver_checked_fns = solver_checked_fns.saturating_add(1);
                        continue;
                    }
                    if matches!(
                        *kind,
                        CaseKind::BuggyIfBothTrapEnsures
                            | CaseKind::BuggyMatchBothTrapEnsures
                            | CaseKind::BuggyShortCircuitAndAlwaysTrapEnsures
                            | CaseKind::BuggyIfOpaqueCondBothTrapEnsures
                            | CaseKind::BuggyConstAddOvfEnsures
                            | CaseKind::BuggyBitNotShlI8AddEnsures
                            | CaseKind::BuggyConstArrEnsures
                    ) {
                        let v2_cfg = VerifyConfig {
                            lane: VerifyLane::V2,
                            cvc5_path: Some(solver.clone()),
                            rlimit: config.rlimit,
                            timeout_ms: config.timeout_ms,
                            ..VerifyConfig::default()
                        };
                        let check_src = if matches!(
                            *kind,
                            CaseKind::BuggyIfOpaqueCondBothTrapEnsures
                                | CaseKind::BuggyConstAddOvfEnsures
                                | CaseKind::BuggyConstArrEnsures
                        ) {
                            format!("{PRELUDE}\n{fn_src}")
                        } else {
                            (*fn_src).to_owned()
                        };
                        let v2_rep = verify_source(&format!("{fn_name}.sn"), &check_src, &v2_cfg)
                            .map_err(|d| format!("batch {batch_idx} v2 failed: {d:?}"))?;
                        let v2_fn = v2_rep
                            .find_fn(fn_name)
                            .ok_or_else(|| format!("batch {batch_idx}: missing v2 {fn_name}"))?;
                        if v2_fn.verdict != VerifyVerdict::Unknown {
                            return Err(format!(
                                "SOUNDNESS BUG: V2 failed to keep always-trapping branch case Unknown for {fn_name}: {v2_fn:#?}"
                            ));
                        }
                        solver_checked_fns = solver_checked_fns.saturating_add(1);
                        solver_queries = solver_queries.saturating_add(1);
                        continue;
                    }
                    if matches!(
                        *kind,
                        CaseKind::BuggyV2BitwiseVacuousRequiresDiv
                            | CaseKind::BuggyV2RequiresDivZeroVacuous
                            | CaseKind::BuggyV2RequiresShiftOobVacuous
                            | CaseKind::BuggyV2RequiresIndexOobVacuous
                            | CaseKind::BuggyV2ConjVacuousRequiresDiv
                            | CaseKind::BuggyV2RequiresElseAlwaysTrapsEnsures
                    ) {
                        let v2_cfg = VerifyConfig {
                            lane: VerifyLane::V2,
                            cvc5_path: Some(solver.clone()),
                            rlimit: config.rlimit,
                            timeout_ms: config.timeout_ms,
                            ..VerifyConfig::default()
                        };
                        let v2_rep = verify_source(&format!("{fn_name}.sn"), fn_src, &v2_cfg)
                            .map_err(|d| format!("batch {batch_idx} v2 failed: {d:?}"))?;
                        let v2_fn = v2_rep
                            .find_fn(fn_name)
                            .ok_or_else(|| format!("batch {batch_idx}: missing v2 {fn_name}"))?;
                        if !v2_fn.vacuous || v2_fn.verdict != VerifyVerdict::Unknown {
                            return Err(format!(
                                "SOUNDNESS BUG: V2 failed to mark bitwise vacuous {fn_name}: {v2_fn:#?}"
                            ));
                        }
                        solver_checked_fns = solver_checked_fns.saturating_add(1);
                        solver_queries = solver_queries.saturating_add(1);
                        continue;
                    }
                    if matches!(
                        *kind,
                        CaseKind::BuggyShadowConstUntypedIfDiv
                            | CaseKind::BuggyShadowConstSignednessDiv
                            | CaseKind::BuggyIfMixedU8U64TruncDiv
                            | CaseKind::BuggyIfBlockShadowUntypedConstDiv
                            | CaseKind::BuggyWhileMutUntypedConstDiv
                            | CaseKind::BuggyIndexMutInsideIdxOob
                            | CaseKind::BuggySmtReturnMutEnsures
                            | CaseKind::BuggyLetTryShadowHandleParamOob
                            | CaseKind::BuggyConstDivZeroBody
                            | CaseKind::BuggyConstShlOobEnsures
                    ) {
                        if let Some(answers) = queries_by_fn.get(fn_name)
                            && !answers.is_empty()
                            && answers.iter().all(|a| *a == SolverAnswer::Unsat)
                        {
                            return Err(format!(
                                "SOUNDNESS BUG: live solver returned Unsat on all queries for buggy {fn_name}: {answers:?}"
                            ));
                        }
                        if !queries_by_fn.contains_key(fn_name)
                            && smt_report.skipped_unsupported_obligations == 0
                        {
                            return Err(format!(
                                "batch {batch_idx}: expected skipped unsupported obligation for {fn_name}"
                            ));
                        }
                        solver_checked_fns = solver_checked_fns.saturating_add(1);
                        continue;
                    }
                    let answers = queries_by_fn.get(fn_name).ok_or_else(|| {
                        format!("batch {batch_idx}: missing SMT queries for sampled {fn_name}")
                    })?;
                    if answers.is_empty() {
                        return Err(format!(
                            "batch {batch_idx}: empty SMT query set for {fn_name}"
                        ));
                    }
                    solver_checked_fns = solver_checked_fns.saturating_add(1);
                    if kind.is_buggy() {
                        if answers.iter().all(|a| *a == SolverAnswer::Unsat) {
                            return Err(format!(
                                "SOUNDNESS BUG: live solver returned Unsat on all queries for buggy {fn_name}: {answers:?}"
                            ));
                        }
                    } else if *kind != CaseKind::WhileSumGuarded
                        && !answers.iter().all(|a| *a == SolverAnswer::Unsat)
                    {
                        return Err(format!(
                            "expected live solver Unsat for guarded loop-free {fn_name}, got {answers:?}"
                        ));
                    }
                }
            }
        } else {
            for (_idx, _name, _src, kind) in &cases {
                seen_by_kind.entry(*kind).or_insert(0);
            }
        }

        if let Some(ref compiler) = cc
            && !proved_cases.is_empty()
        {
            let mut proved_sn = String::new();
            for (_idx, _name, src, kind) in &cases {
                if !kind.is_buggy() {
                    proved_sn.push_str(src);
                    proved_sn.push('\n');
                }
            }
            let module = srx_sn::check_source_with_profile(
                "proved_batch.sn",
                &proved_sn,
                TargetProfile::default(),
            )
            .map_err(|d| format!("batch {batch_idx} proved check failed: {d:?}"))?;
            let c11_opts = C11Options {
                contract_mode: ContractMode::Trap,
                emit_trap_shim: true,
                ..C11Options::default()
            };
            let c11_out = emit_c11_with_options(&module, "proved_batch", c11_opts)
                .map_err(|d| format!("batch {batch_idx} emit_c11 failed: {d:?}"))?;

            let tmp = TempDir::new(&format!("batch-{batch_idx}"))?;
            let c_path = tmp.path.join("proved_batch.c");
            let h_path = tmp.path.join("proved_batch.h");
            crate::write_atomic_nofollow(
                &c_path,
                c11_out.c_source.as_bytes(),
                "soundness C source",
            )?;
            crate::write_atomic_nofollow(
                &h_path,
                c11_out.header_source.as_bytes(),
                "soundness C header",
            )?;
            let shim_path = match c11_out.trap_shim_c.as_ref() {
                Some(shim) => {
                    let p = tmp.path.join("sn_trap_shim.c");
                    crate::write_atomic_nofollow(&p, shim.as_bytes(), "soundness trap shim")?;
                    Some(p)
                }
                None => None,
            };

            let mut drv = String::new();
            drv.push_str(
                "#include \"proved_batch.h\"\n#include <stdint.h>\n#include <stdio.h>\n\n",
            );
            drv.push_str("int main(void) {\n");
            drv.push_str("    volatile uint64_t sink = 0u;\n");
            for (idx, name, kind) in &proved_cases {
                append_driver_call(&mut drv, *idx, name, *kind);
            }
            drv.push_str("    (void)sink;\n    printf(\"SOUNDNESS_OK\\n\");\n    return 0;\n}\n");
            let drv_path = tmp.path.join("driver.c");
            crate::write_atomic_nofollow(&drv_path, drv.as_bytes(), "soundness C driver")?;

            let bin_path = tmp
                .path
                .join(format!("soundness_bin{}", compiler.exe_suffix()));
            let mut sources: Vec<&Path> = vec![c_path.as_path(), drv_path.as_path()];
            if let Some(ref sp) = shim_path {
                sources.push(sp.as_path());
            }
            let opts = srx_sn::cc_driver::CompileOpts {
                san: if ubsan_enabled {
                    srx_sn::cc_driver::SanMode::Ubsan
                } else {
                    srx_sn::cc_driver::SanMode::None
                },
                ..srx_sn::cc_driver::CompileOpts::default()
            };
            let mut cmd =
                compiler.build_command(&[tmp.path.as_path()], &sources, &bin_path, &opts)?;
            let compile = cmd
                .output()
                .map_err(|e| format!("batch {batch_idx} cc spawn failed: {e}"))?;
            if !compile.status.success() {
                return Err(format!(
                    "batch {batch_idx} C11 compile failed:\n{}",
                    String::from_utf8_lossy(&compile.stderr)
                ));
            }
            let run = Command::new(&bin_path)
                .output()
                .map_err(|e| format!("batch {batch_idx} soundness_bin run failed: {e}"))?;
            if !run.status.success() {
                return Err(format!(
                    "batch {batch_idx} C11 soundness run trapped (ubsan={ubsan_enabled}):\nstdout: {}\nstderr: {}",
                    String::from_utf8_lossy(&run.stdout),
                    String::from_utf8_lossy(&run.stderr)
                ));
            }
            if !String::from_utf8_lossy(&run.stdout).contains("SOUNDNESS_OK") {
                return Err(format!("batch {batch_idx}: missing SOUNDNESS_OK marker"));
            }
            c11_batches = c11_batches.saturating_add(1);
            c11_executed_fns = c11_executed_fns.saturating_add(proved_cases.len());
        }

        batch_start = batch_end;
        batch_idx = batch_idx.saturating_add(1);
    }

    let elapsed_ms = u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX);
    debug_assert_eq!(CASE_KIND_COUNT, 185);
    Ok(SoundnessReport {
        total_programs: config.count,
        proved_programs: total_proved,
        buggy_programs: total_buggy,
        case_kinds: seen_by_kind.len(),
        c11_batches,
        c11_executed_fns,
        ubsan_enabled,
        solver_checked_fns,
        solver_queries,
        disagreements: 0,
        elapsed_ms,
    })
}

#[cfg(test)]
mod tests {
    use super::TempDir;
    use std::fs;

    #[test]
    fn temp_dir_creates_private_0o700_dir_and_rejects_bad_tag() -> Result<(), String> {
        assert!(TempDir::new("../escape").is_err());
        assert!(TempDir::new("").is_err());
        let tmp = TempDir::new("unit-test")?;
        let path = tmp.path.clone();
        let meta = fs::symlink_metadata(&path).map_err(|e| e.to_string())?;
        assert!(!meta.file_type().is_symlink() && meta.file_type().is_dir());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(meta.permissions().mode() & 0o777, 0o700);
        }
        drop(tmp);
        assert!(!path.exists());
        Ok(())
    }
}
