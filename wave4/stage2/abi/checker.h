#ifndef SRX_ABI_CHECKER_H
#define SRX_ABI_CHECKER_H

#include <stddef.h>
#include <stdint.h>

#define SRX_ABI_VERSION 1u

typedef struct srx_slice {
    uint32_t arena_id;
    uint32_t offset;
    uint32_t len;
    uint32_t reserved;
} srx_slice_t;
_Static_assert(sizeof(srx_slice_t) == 16u, "srx_slice_t size");
_Static_assert(offsetof(srx_slice_t, offset) == 4u, "srx_slice_t offset");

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
_Static_assert(sizeof(srx_CheckSummaryPod_t) == 16u, "srx_CheckSummaryPod_t size");
_Static_assert(offsetof(srx_CheckSummaryPod_t, files) == 0u, "srx_CheckSummaryPod_t.files");
_Static_assert(offsetof(srx_CheckSummaryPod_t, fns) == 4u, "srx_CheckSummaryPod_t.fns");
_Static_assert(offsetof(srx_CheckSummaryPod_t, edges) == 8u, "srx_CheckSummaryPod_t.edges");
_Static_assert(offsetof(srx_CheckSummaryPod_t, errors) == 12u, "srx_CheckSummaryPod_t.errors");

typedef struct srx_CheckDiagPod {
    uint32_t code;
    uint32_t line;
    uint8_t auto_fixable;
    uint8_t requires_human_approval;
    uint16_t pad0;
    uint32_t pad1;
} srx_CheckDiagPod_t;
_Static_assert(sizeof(srx_CheckDiagPod_t) == 16u, "srx_CheckDiagPod_t size");
_Static_assert(offsetof(srx_CheckDiagPod_t, code) == 0u, "srx_CheckDiagPod_t.code");
_Static_assert(offsetof(srx_CheckDiagPod_t, line) == 4u, "srx_CheckDiagPod_t.line");
_Static_assert(offsetof(srx_CheckDiagPod_t, auto_fixable) == 8u, "srx_CheckDiagPod_t.auto_fixable");
_Static_assert(offsetof(srx_CheckDiagPod_t, requires_human_approval) == 9u, "srx_CheckDiagPod_t.requires_human_approval");
_Static_assert(offsetof(srx_CheckDiagPod_t, pad0) == 10u, "srx_CheckDiagPod_t.pad0");
_Static_assert(offsetof(srx_CheckDiagPod_t, pad1) == 12u, "srx_CheckDiagPod_t.pad1");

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

#endif /* SRX_ABI_CHECKER_H */
