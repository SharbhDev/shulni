#ifndef SRX_ABI_SN_VERIFY_H
#define SRX_ABI_SN_VERIFY_H

#include <stddef.h>
#include <stdint.h>

#define SRX_ABI_VERSION 1u

#ifndef SRX_STATIC_ASSERT
#if defined(__cplusplus) || (defined(__STDC_VERSION__) && __STDC_VERSION__ >= 202311L)
#define SRX_STATIC_ASSERT(cond, msg) static_assert(cond, msg)
#else
#define SRX_STATIC_ASSERT(cond, msg) _Static_assert(cond, msg)
#endif
#endif

#ifndef SRX_ZERO_INIT
#if defined(__cplusplus) || (defined(__STDC_VERSION__) && __STDC_VERSION__ >= 202311L)
#define SRX_ZERO_INIT {}
#else
#define SRX_ZERO_INIT {0}
#endif
#endif

#ifndef SRX_SLICE_LIT
#ifdef __cplusplus
#define SRX_SLICE_LIT(len_u) srx_slice_t{0u, 0u, (len_u), 0u}
#else
#define SRX_SLICE_LIT(len_u) (srx_slice_t){0u, 0u, (len_u), 0u}
#endif
#endif

#ifdef __cplusplus
extern "C" {
#endif

#ifndef SRX_SLICE_T_DEFINED
#define SRX_SLICE_T_DEFINED
typedef struct srx_slice {
    uint32_t arena_id;
    uint32_t offset;
    uint32_t len;
    uint32_t reserved;
} srx_slice_t;
SRX_STATIC_ASSERT(sizeof(srx_slice_t) == 16u, "srx_slice_t size");
SRX_STATIC_ASSERT(offsetof(srx_slice_t, offset) == 4u, "srx_slice_t offset");
#endif

enum srx_domain__IntWidth {
    SRX_DOMAIN__INTWIDTH_DOMAIN__BOOL = 0u,
    SRX_DOMAIN__INTWIDTH_DOMAIN__U8 = 1u,
    SRX_DOMAIN__INTWIDTH_DOMAIN__U16 = 2u,
    SRX_DOMAIN__INTWIDTH_DOMAIN__U32 = 3u,
    SRX_DOMAIN__INTWIDTH_DOMAIN__U64 = 4u,
    SRX_DOMAIN__INTWIDTH_DOMAIN__I8 = 5u,
    SRX_DOMAIN__INTWIDTH_DOMAIN__I16 = 6u,
    SRX_DOMAIN__INTWIDTH_DOMAIN__I32 = 7u,
    SRX_DOMAIN__INTWIDTH_DOMAIN__I64 = 8u
};

enum srx_analyzer__ObligationKind {
    SRX_ANALYZER__OBLIGATIONKIND_ANALYZER__DIVZERO = 0u,
    SRX_ANALYZER__OBLIGATIONKIND_ANALYZER__REMZERO = 1u,
    SRX_ANALYZER__OBLIGATIONKIND_ANALYZER__SHIFTOOB = 2u,
    SRX_ANALYZER__OBLIGATIONKIND_ANALYZER__INDEXOOB = 3u,
    SRX_ANALYZER__OBLIGATIONKIND_ANALYZER__INTBOUNDS = 4u,
    SRX_ANALYZER__OBLIGATIONKIND_ANALYZER__CONTRACTVACUITY = 5u
};

enum srx_analyzer__ObligationStatus {
    SRX_ANALYZER__OBLIGATIONSTATUS_ANALYZER__PROVED = 0u,
    SRX_ANALYZER__OBLIGATIONSTATUS_ANALYZER__REFUTED = 1u,
    SRX_ANALYZER__OBLIGATIONSTATUS_ANALYZER__UNKNOWN = 2u
};

enum srx_analyzer__VerifyVerdict {
    SRX_ANALYZER__VERIFYVERDICT_ANALYZER__PROVED = 0u,
    SRX_ANALYZER__VERIFYVERDICT_ANALYZER__REFUTED = 1u,
    SRX_ANALYZER__VERIFYVERDICT_ANALYZER__UNKNOWN = 2u,
    SRX_ANALYZER__VERIFYVERDICT_ANALYZER__UNSUPPORTED = 3u,
    SRX_ANALYZER__VERIFYVERDICT_ANALYZER__UNAVAILABLE = 4u
};

enum srx_analyzer__VerifyLane {
    SRX_ANALYZER__VERIFYLANE_ANALYZER__V1INTERVAL = 0u,
    SRX_ANALYZER__VERIFYLANE_ANALYZER__V2SMT = 1u
};

enum srx_falsify__BoundaryKind {
    SRX_FALSIFY__BOUNDARYKIND_FALSIFY__LO = 0u,
    SRX_FALSIFY__BOUNDARYKIND_FALSIFY__HI = 1u,
    SRX_FALSIFY__BOUNDARYKIND_FALSIFY__ZERO = 2u,
    SRX_FALSIFY__BOUNDARYKIND_FALSIFY__ONE = 3u,
    SRX_FALSIFY__BOUNDARYKIND_FALSIFY__NEGONE = 4u
};

enum srx_sn_base__math__TrapKind {
    SRX_SN_BASE__MATH__TRAPKIND_SN_BASE__MATH__ADDOVERFLOW = 0u,
    SRX_SN_BASE__MATH__TRAPKIND_SN_BASE__MATH__SUBUNDERFLOW = 1u,
    SRX_SN_BASE__MATH__TRAPKIND_SN_BASE__MATH__MULOVERFLOW = 2u,
    SRX_SN_BASE__MATH__TRAPKIND_SN_BASE__MATH__DIVBYZERO = 3u,
    SRX_SN_BASE__MATH__TRAPKIND_SN_BASE__MATH__DIVOVERFLOW = 4u
};

enum srx_report__SarifLevel {
    SRX_REPORT__SARIFLEVEL_REPORT__NONE = 0u,
    SRX_REPORT__SARIFLEVEL_REPORT__NOTE = 1u,
    SRX_REPORT__SARIFLEVEL_REPORT__WARNING = 2u,
    SRX_REPORT__SARIFLEVEL_REPORT__ERROR = 3u
};

enum srx_report__VerifyExitCode {
    SRX_REPORT__VERIFYEXITCODE_REPORT__PASS = 0u,
    SRX_REPORT__VERIFYEXITCODE_REPORT__VIOLATION = 1u,
    SRX_REPORT__VERIFYEXITCODE_REPORT__USAGEORIO = 2u
};

enum srx_smt2__SmtLogic {
    SRX_SMT2__SMTLOGIC_SMT2__QFBV = 0u,
    SRX_SMT2__SMTLOGIC_SMT2__QFLIA = 1u
};

enum srx_smt2__SmtSolverStatus {
    SRX_SMT2__SMTSOLVERSTATUS_SMT2__UNSAT = 0u,
    SRX_SMT2__SMTSOLVERSTATUS_SMT2__SAT = 1u,
    SRX_SMT2__SMTSOLVERSTATUS_SMT2__UNKNOWN = 2u,
    SRX_SMT2__SMTSOLVERSTATUS_SMT2__TIMEOUT = 3u,
    SRX_SMT2__SMTSOLVERSTATUS_SMT2__UNAVAILABLE = 4u
};

typedef struct srx_domain__Interval {
    int64_t lo;
    int64_t hi;
} srx_domain__Interval_t;
SRX_STATIC_ASSERT(sizeof(srx_domain__Interval_t) == 16u, "srx_domain__Interval_t size");
SRX_STATIC_ASSERT(offsetof(srx_domain__Interval_t, lo) == 0u, "srx_domain__Interval_t.lo");
SRX_STATIC_ASSERT(offsetof(srx_domain__Interval_t, hi) == 8u, "srx_domain__Interval_t.hi");

typedef struct srx_domain__DbmEdge {
    uint32_t lhs_id;
    uint32_t rhs_id;
    int64_t diff_hi;
    uint8_t active;
} srx_domain__DbmEdge_t;
SRX_STATIC_ASSERT(sizeof(srx_domain__DbmEdge_t) == 24u, "srx_domain__DbmEdge_t size");
SRX_STATIC_ASSERT(offsetof(srx_domain__DbmEdge_t, lhs_id) == 0u, "srx_domain__DbmEdge_t.lhs_id");
SRX_STATIC_ASSERT(offsetof(srx_domain__DbmEdge_t, rhs_id) == 4u, "srx_domain__DbmEdge_t.rhs_id");
SRX_STATIC_ASSERT(offsetof(srx_domain__DbmEdge_t, diff_hi) == 8u, "srx_domain__DbmEdge_t.diff_hi");
SRX_STATIC_ASSERT(offsetof(srx_domain__DbmEdge_t, active) == 16u, "srx_domain__DbmEdge_t.active");

typedef struct srx_falsify__FalsifyProbe {
    int64_t val_a;
    int64_t val_b;
    uint8_t triggered;
    uint64_t kind;
} srx_falsify__FalsifyProbe_t;
SRX_STATIC_ASSERT(sizeof(srx_falsify__FalsifyProbe_t) == 32u, "srx_falsify__FalsifyProbe_t size");
SRX_STATIC_ASSERT(offsetof(srx_falsify__FalsifyProbe_t, val_a) == 0u, "srx_falsify__FalsifyProbe_t.val_a");
SRX_STATIC_ASSERT(offsetof(srx_falsify__FalsifyProbe_t, val_b) == 8u, "srx_falsify__FalsifyProbe_t.val_b");
SRX_STATIC_ASSERT(offsetof(srx_falsify__FalsifyProbe_t, triggered) == 16u, "srx_falsify__FalsifyProbe_t.triggered");
SRX_STATIC_ASSERT(offsetof(srx_falsify__FalsifyProbe_t, kind) == 24u, "srx_falsify__FalsifyProbe_t.kind");

typedef struct srx_report__VerifySummary {
    uint32_t total_fns;
    uint32_t proved_fns;
    uint32_t refuted_fns;
    uint32_t unknown_fns;
    uint32_t unsupported_fns;
    uint32_t unavailable_fns;
    uint32_t vacuous_fns;
    uint32_t trusted_extern_fns;
    uint32_t crypto_leaf_fns;
    uint32_t assumed_requires_fns;
    uint32_t no_trap_fns;
    uint32_t no_trap_proved_fns;
    uint32_t obligations_proved;
    uint32_t obligations_refuted;
    uint32_t obligations_unknown;
    uint32_t cache_hits;
} srx_report__VerifySummary_t;
SRX_STATIC_ASSERT(sizeof(srx_report__VerifySummary_t) == 64u, "srx_report__VerifySummary_t size");
SRX_STATIC_ASSERT(offsetof(srx_report__VerifySummary_t, total_fns) == 0u, "srx_report__VerifySummary_t.total_fns");
SRX_STATIC_ASSERT(offsetof(srx_report__VerifySummary_t, proved_fns) == 4u, "srx_report__VerifySummary_t.proved_fns");
SRX_STATIC_ASSERT(offsetof(srx_report__VerifySummary_t, refuted_fns) == 8u, "srx_report__VerifySummary_t.refuted_fns");
SRX_STATIC_ASSERT(offsetof(srx_report__VerifySummary_t, unknown_fns) == 12u, "srx_report__VerifySummary_t.unknown_fns");
SRX_STATIC_ASSERT(offsetof(srx_report__VerifySummary_t, unsupported_fns) == 16u, "srx_report__VerifySummary_t.unsupported_fns");
SRX_STATIC_ASSERT(offsetof(srx_report__VerifySummary_t, unavailable_fns) == 20u, "srx_report__VerifySummary_t.unavailable_fns");
SRX_STATIC_ASSERT(offsetof(srx_report__VerifySummary_t, vacuous_fns) == 24u, "srx_report__VerifySummary_t.vacuous_fns");
SRX_STATIC_ASSERT(offsetof(srx_report__VerifySummary_t, trusted_extern_fns) == 28u, "srx_report__VerifySummary_t.trusted_extern_fns");
SRX_STATIC_ASSERT(offsetof(srx_report__VerifySummary_t, crypto_leaf_fns) == 32u, "srx_report__VerifySummary_t.crypto_leaf_fns");
SRX_STATIC_ASSERT(offsetof(srx_report__VerifySummary_t, assumed_requires_fns) == 36u, "srx_report__VerifySummary_t.assumed_requires_fns");
SRX_STATIC_ASSERT(offsetof(srx_report__VerifySummary_t, no_trap_fns) == 40u, "srx_report__VerifySummary_t.no_trap_fns");
SRX_STATIC_ASSERT(offsetof(srx_report__VerifySummary_t, no_trap_proved_fns) == 44u, "srx_report__VerifySummary_t.no_trap_proved_fns");
SRX_STATIC_ASSERT(offsetof(srx_report__VerifySummary_t, obligations_proved) == 48u, "srx_report__VerifySummary_t.obligations_proved");
SRX_STATIC_ASSERT(offsetof(srx_report__VerifySummary_t, obligations_refuted) == 52u, "srx_report__VerifySummary_t.obligations_refuted");
SRX_STATIC_ASSERT(offsetof(srx_report__VerifySummary_t, obligations_unknown) == 56u, "srx_report__VerifySummary_t.obligations_unknown");
SRX_STATIC_ASSERT(offsetof(srx_report__VerifySummary_t, cache_hits) == 60u, "srx_report__VerifySummary_t.cache_hits");

typedef struct srx_smt2__SmtQueryPlan {
    uint64_t logic;
    uint32_t bv_width;
    uint64_t rlimit;
    uint64_t timeout_ms;
    uint8_t produce_models;
} srx_smt2__SmtQueryPlan_t;
SRX_STATIC_ASSERT(sizeof(srx_smt2__SmtQueryPlan_t) == 40u, "srx_smt2__SmtQueryPlan_t size");
SRX_STATIC_ASSERT(offsetof(srx_smt2__SmtQueryPlan_t, logic) == 0u, "srx_smt2__SmtQueryPlan_t.logic");
SRX_STATIC_ASSERT(offsetof(srx_smt2__SmtQueryPlan_t, bv_width) == 8u, "srx_smt2__SmtQueryPlan_t.bv_width");
SRX_STATIC_ASSERT(offsetof(srx_smt2__SmtQueryPlan_t, rlimit) == 16u, "srx_smt2__SmtQueryPlan_t.rlimit");
SRX_STATIC_ASSERT(offsetof(srx_smt2__SmtQueryPlan_t, timeout_ms) == 24u, "srx_smt2__SmtQueryPlan_t.timeout_ms");
SRX_STATIC_ASSERT(offsetof(srx_smt2__SmtQueryPlan_t, produce_models) == 32u, "srx_smt2__SmtQueryPlan_t.produce_models");

int64_t sn_domain__iv_clamp_scalar(int64_t sn_v_v);
int64_t sn_domain__iv_min_i64(int64_t sn_v_a, int64_t sn_v_b);
int64_t sn_domain__iv_max_i64(int64_t sn_v_a, int64_t sn_v_b);
srx_domain__Interval_t sn_domain__iv_new(int64_t sn_v_lo, int64_t sn_v_hi);
srx_domain__Interval_t sn_domain__iv_bottom(void);
srx_domain__Interval_t sn_domain__iv_top(void);
srx_domain__Interval_t sn_domain__iv_singleton(int64_t sn_v_v);
uint8_t sn_domain__iv_is_empty(srx_domain__Interval_t sn_v_iv);
uint8_t sn_domain__iv_is_singleton(srx_domain__Interval_t sn_v_iv);
uint8_t sn_domain__iv_contains(srx_domain__Interval_t sn_v_iv, int64_t sn_v_v);
uint8_t sn_domain__iv_contains_zero(srx_domain__Interval_t sn_v_iv);
uint8_t sn_domain__iv_is_subset(srx_domain__Interval_t sn_v_sub, srx_domain__Interval_t sn_v_sup);
uint8_t sn_domain__iv_is_disjoint(srx_domain__Interval_t sn_v_a, srx_domain__Interval_t sn_v_b);
srx_domain__Interval_t sn_domain__iv_from_width(uint64_t sn_v_w);
srx_domain__Interval_t sn_domain__iv_intersect(srx_domain__Interval_t sn_v_a, srx_domain__Interval_t sn_v_b);
srx_domain__Interval_t sn_domain__iv_join(srx_domain__Interval_t sn_v_a, srx_domain__Interval_t sn_v_b);
srx_domain__Interval_t sn_domain__iv_widen(srx_domain__Interval_t sn_v_old, srx_domain__Interval_t sn_v_new_iv);
srx_domain__Interval_t sn_domain__iv_add(srx_domain__Interval_t sn_v_a, srx_domain__Interval_t sn_v_b);
srx_domain__Interval_t sn_domain__iv_sub(srx_domain__Interval_t sn_v_a, srx_domain__Interval_t sn_v_b);
srx_domain__Interval_t sn_domain__iv_neg(srx_domain__Interval_t sn_v_a);
srx_domain__Interval_t sn_domain__iv_mul(srx_domain__Interval_t sn_v_a, srx_domain__Interval_t sn_v_b);
srx_domain__Interval_t sn_domain__iv_refine_lt(srx_domain__Interval_t sn_v_a, int64_t sn_v_bound);
srx_domain__Interval_t sn_domain__iv_refine_le(srx_domain__Interval_t sn_v_a, int64_t sn_v_bound);
srx_domain__Interval_t sn_domain__iv_refine_gt(srx_domain__Interval_t sn_v_a, int64_t sn_v_bound);
srx_domain__Interval_t sn_domain__iv_refine_ge(srx_domain__Interval_t sn_v_a, int64_t sn_v_bound);
srx_domain__Interval_t sn_domain__iv_refine_eq(srx_domain__Interval_t sn_v_a, int64_t sn_v_v);
srx_domain__Interval_t sn_domain__iv_refine_ne(srx_domain__Interval_t sn_v_a, int64_t sn_v_v);
srx_domain__DbmEdge_t sn_domain__dbm_empty(void);
srx_domain__DbmEdge_t sn_domain__dbm_edge(uint32_t sn_v_lhs_id, uint32_t sn_v_rhs_id, int64_t sn_v_diff_hi);
srx_domain__DbmEdge_t sn_domain__dbm_compose(srx_domain__DbmEdge_t sn_v_e1, srx_domain__DbmEdge_t sn_v_e2);
uint8_t sn_domain__dbm_implies_lt(srx_domain__DbmEdge_t sn_v_e, uint32_t sn_v_lhs_id, uint32_t sn_v_rhs_id);
uint8_t sn_domain__dbm_implies_le(srx_domain__DbmEdge_t sn_v_e, uint32_t sn_v_lhs_id, uint32_t sn_v_rhs_id);
uint8_t sn_domain__dbm_implies_ne(srx_domain__DbmEdge_t sn_v_e, uint32_t sn_v_lhs_id, uint32_t sn_v_rhs_id);
uint32_t sn_analyzer__obligation_status_code(uint64_t sn_v_s);
uint32_t sn_analyzer__verdict_code(uint64_t sn_v_v);
uint64_t sn_analyzer__check_div_obligation(srx_domain__Interval_t sn_v_divisor);
uint64_t sn_analyzer__check_rem_obligation(srx_domain__Interval_t sn_v_divisor);
uint64_t sn_analyzer__check_shift_obligation(srx_domain__Interval_t sn_v_shift, int64_t sn_v_bit_width);
uint64_t sn_analyzer__check_index_obligation(srx_domain__Interval_t sn_v_idx, int64_t sn_v_len);
uint64_t sn_analyzer__check_bounds_obligation(srx_domain__Interval_t sn_v_val, srx_domain__Interval_t sn_v_target);
uint8_t sn_analyzer__check_contract_vacuity(srx_domain__Interval_t sn_v_pre, uint8_t sn_v_has_requires);
uint64_t sn_analyzer__combine_fn_verdict(uint32_t sn_v_proved_cnt, uint32_t sn_v_refuted_cnt, uint32_t sn_v_unknown_cnt);
uint8_t sn_analyzer__strict_no_trap_passes(uint8_t sn_v_is_no_trap, uint64_t sn_v_v);
uint8_t sn_analyzer__interval_contains_witness(srx_domain__Interval_t sn_v_iv, int64_t sn_v_witness);
int64_t sn_falsify__select_boundary_sample(srx_domain__Interval_t sn_v_iv, uint64_t sn_v_bk);
srx_falsify__FalsifyProbe_t sn_falsify__falsify_div_zero(srx_domain__Interval_t sn_v_divisor);
srx_falsify__FalsifyProbe_t sn_falsify__falsify_shift_oob(srx_domain__Interval_t sn_v_shift, int64_t sn_v_bit_width);
srx_falsify__FalsifyProbe_t sn_falsify__falsify_index_oob(srx_domain__Interval_t sn_v_idx, int64_t sn_v_len);
srx_falsify__FalsifyProbe_t sn_falsify__falsify_add_overflow(srx_domain__Interval_t sn_v_a, srx_domain__Interval_t sn_v_b, int64_t sn_v_bound_lo, int64_t sn_v_bound_hi);
typedef struct srx_res_u64_sn_base__math__TrapKind {
    uint8_t is_ok;
    union {
        uint64_t ok;
        uint64_t err;
    } data;
} srx_res_u64_sn_base__math__TrapKind_t;
SRX_STATIC_ASSERT(sizeof(srx_res_u64_sn_base__math__TrapKind_t) == 16u, "srx_res_u64_sn_base__math__TrapKind_t size");

srx_res_u64_sn_base__math__TrapKind_t sn_sn_base__math__trap_add_u64(uint64_t sn_v_a, uint64_t sn_v_b);
srx_res_u64_sn_base__math__TrapKind_t sn_sn_base__math__trap_sub_u64(uint64_t sn_v_a, uint64_t sn_v_b);
srx_res_u64_sn_base__math__TrapKind_t sn_sn_base__math__trap_mul_u64(uint64_t sn_v_a, uint64_t sn_v_b);
srx_res_u64_sn_base__math__TrapKind_t sn_sn_base__math__trap_div_u64(uint64_t sn_v_a, uint64_t sn_v_b);
srx_res_u64_sn_base__math__TrapKind_t sn_sn_base__math__trap_rem_u64(uint64_t sn_v_a, uint64_t sn_v_b);
uint64_t sn_sn_base__math__wrap_add_u64(uint64_t sn_v_a, uint64_t sn_v_b);
uint64_t sn_sn_base__math__wrap_sub_u64(uint64_t sn_v_a, uint64_t sn_v_b);
uint64_t sn_sn_base__math__wrap_mul_u64(uint64_t sn_v_a, uint64_t sn_v_b);
uint32_t sn_sn_base__math__saturating_add_u32(uint32_t sn_v_a, uint32_t sn_v_b);
uint32_t sn_sn_base__math__saturating_sub_u32(uint32_t sn_v_a, uint32_t sn_v_b);
srx_report__VerifySummary_t sn_report__summary_new(void);
srx_report__VerifySummary_t sn_report__summary_record_fn(srx_report__VerifySummary_t sn_v_s, uint64_t sn_v_v, uint8_t sn_v_is_no_trap, uint8_t sn_v_is_vacuous, uint8_t sn_v_is_cache_hit, uint32_t sn_v_ob_proved, uint32_t sn_v_ob_refuted, uint32_t sn_v_ob_unknown);
uint64_t sn_report__verdict_sarif_level(uint64_t sn_v_v);
uint32_t sn_report__sarif_level_code(uint64_t sn_v_lvl);
uint8_t sn_report__summary_all_no_trap_proved(srx_report__VerifySummary_t sn_v_s);
uint64_t sn_report__summary_exit_code(srx_report__VerifySummary_t sn_v_s, uint8_t sn_v_strict_no_trap);
uint32_t sn_report__exit_code_u32(uint64_t sn_v_c);
uint8_t sn_smt2__smt_bv_width_valid(uint32_t sn_v_width);
uint64_t sn_smt2__clamp_rlimit(uint64_t sn_v_rlimit);
uint64_t sn_smt2__clamp_timeout_ms(uint64_t sn_v_timeout_ms);
srx_smt2__SmtQueryPlan_t sn_smt2__plan_v2_query(uint64_t sn_v_logic, uint32_t sn_v_bv_width, uint64_t sn_v_rlimit, uint64_t sn_v_timeout_ms, uint8_t sn_v_produce_models);
uint64_t sn_smt2__map_solver_status(uint64_t sn_v_s);
uint64_t sn_smt2__merge_v1_v2_status(uint64_t sn_v_v1, uint64_t sn_v_v2);
uint32_t sn_verify_tools_sn_verify_self_check(void);

#ifdef __cplusplus
}
#endif

#endif /* SRX_ABI_SN_VERIFY_H */
