#ifndef SRX_ABI_CHECKER_H
#define SRX_ABI_CHECKER_H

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

enum srx_CheckCode {
    SRX_CHECKCODE_CHECKOK = 0u,
    SRX_CHECKCODE_ERRFORBIDDENKW = 1u,
    SRX_CHECKCODE_ERRPUBSEAMINCOMPLETE = 2u,
    SRX_CHECKCODE_ERRUNKNOWNEFFECT = 3u,
    SRX_CHECKCODE_ERREFFECTLEAK = 4u,
    SRX_CHECKCODE_ERREFFECTRECURSION = 5u,
    SRX_CHECKCODE_ERRSECRETOPACITY = 6u,
    SRX_CHECKCODE_ERRCRYPTOINC11 = 7u
};

typedef struct srx_CheckSummaryPod {
    uint32_t files;
    uint32_t fns;
    uint32_t edges;
    uint32_t errors;
} srx_CheckSummaryPod_t;
SRX_STATIC_ASSERT(sizeof(srx_CheckSummaryPod_t) == 16u, "srx_CheckSummaryPod_t size");
SRX_STATIC_ASSERT(offsetof(srx_CheckSummaryPod_t, files) == 0u, "srx_CheckSummaryPod_t.files");
SRX_STATIC_ASSERT(offsetof(srx_CheckSummaryPod_t, fns) == 4u, "srx_CheckSummaryPod_t.fns");
SRX_STATIC_ASSERT(offsetof(srx_CheckSummaryPod_t, edges) == 8u, "srx_CheckSummaryPod_t.edges");
SRX_STATIC_ASSERT(offsetof(srx_CheckSummaryPod_t, errors) == 12u, "srx_CheckSummaryPod_t.errors");

typedef struct srx_CheckDiagPod {
    uint32_t code;
    uint32_t line;
    uint8_t auto_fixable;
    uint8_t requires_human_approval;
    uint16_t pad0;
    uint32_t pad1;
} srx_CheckDiagPod_t;
SRX_STATIC_ASSERT(sizeof(srx_CheckDiagPod_t) == 16u, "srx_CheckDiagPod_t size");
SRX_STATIC_ASSERT(offsetof(srx_CheckDiagPod_t, code) == 0u, "srx_CheckDiagPod_t.code");
SRX_STATIC_ASSERT(offsetof(srx_CheckDiagPod_t, line) == 4u, "srx_CheckDiagPod_t.line");
SRX_STATIC_ASSERT(offsetof(srx_CheckDiagPod_t, auto_fixable) == 8u, "srx_CheckDiagPod_t.auto_fixable");
SRX_STATIC_ASSERT(offsetof(srx_CheckDiagPod_t, requires_human_approval) == 9u, "srx_CheckDiagPod_t.requires_human_approval");
SRX_STATIC_ASSERT(offsetof(srx_CheckDiagPod_t, pad0) == 10u, "srx_CheckDiagPod_t.pad0");
SRX_STATIC_ASSERT(offsetof(srx_CheckDiagPod_t, pad1) == 12u, "srx_CheckDiagPod_t.pad1");

uint64_t sn_chk_poly131_step(uint64_t sn_v_acc, uint8_t sn_v_byte);
uint64_t sn_chk_u64_hi_lo(uint64_t sn_v_hi, uint64_t sn_v_lo);
uint32_t sn_chk_effect_bit(uint32_t sn_v_len, uint64_t sn_v_poly);
uint8_t sn_chk_is_forbidden_kw(uint32_t sn_v_len, uint64_t sn_v_poly);
uint8_t sn_chk_is_secret_forbidden_op(uint32_t sn_v_len, uint64_t sn_v_poly);
uint8_t sn_chk_is_c11_banned_crypto_ident(uint32_t sn_v_len, uint64_t sn_v_poly);
uint8_t sn_chk_mask_has_bit(uint32_t sn_v_mask, uint32_t sn_v_bit);
uint8_t sn_chk_bit_subset(uint32_t sn_v_callee_mask, uint32_t sn_v_caller_mask, uint32_t sn_v_bit);
uint8_t sn_chk_effect_subset(uint32_t sn_v_callee_mask, uint32_t sn_v_caller_mask);
uint32_t sn_chk_validate_pub_fn(uint8_t sn_v_is_pub, uint8_t sn_v_has_ret, uint8_t sn_v_has_effect_row, uint8_t sn_v_has_unknown_effect);
uint32_t sn_chk_validate_call(uint32_t sn_v_caller_effects, uint32_t sn_v_callee_effects, uint8_t sn_v_in_cycle);
uint32_t sn_chk_validate_secret_op(uint8_t sn_v_is_secret_var, uint8_t sn_v_op_disallowed);
uint8_t sn_chk_diag_auto_fixable(uint32_t sn_v_code);

#ifdef __cplusplus
}
#endif

#endif /* SRX_ABI_CHECKER_H */
