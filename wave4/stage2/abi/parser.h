#ifndef SRX_ABI_PARSER_H
#define SRX_ABI_PARSER_H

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

enum srx_ParseErrCode {
    SRX_PARSEERRCODE_PARSEOK = 0u,
    SRX_PARSEERRCODE_PARSEUNBALANCEDBRACE = 1u,
    SRX_PARSEERRCODE_PARSEUNBALANCEDPAREN = 2u,
    SRX_PARSEERRCODE_PARSEUNSORTEDEFFECT = 3u,
    SRX_PARSEERRCODE_PARSEDUPLICATEEFFECT = 4u,
    SRX_PARSEERRCODE_PARSEFORBIDDENKW = 5u,
    SRX_PARSEERRCODE_PARSESECRETOPFORBIDDEN = 6u
};

enum srx_DeclKind {
    SRX_DECLKIND_DECLSTRUCT = 0u,
    SRX_DECLKIND_DECLENUM = 1u,
    SRX_DECLKIND_DECLEXTERNFN = 2u,
    SRX_DECLKIND_DECLFN = 3u
};

enum srx_DelimTok {
    SRX_DELIMTOK_DELIMOTHER = 0u,
    SRX_DELIMTOK_DELIMLBRACE = 1u,
    SRX_DELIMTOK_DELIMRBRACE = 2u,
    SRX_DELIMTOK_DELIMLPAREN = 3u,
    SRX_DELIMTOK_DELIMRPAREN = 4u
};

enum srx_SecretOpKind {
    SRX_SECRETOPKIND_SECRETOPCTEQ = 0u,
    SRX_SECRETOPKIND_SECRETOPEQ = 1u,
    SRX_SECRETOPKIND_SECRETOPCLONE = 2u,
    SRX_SECRETOPKIND_SECRETOPINDEX = 3u
};

typedef struct srx_ParseStatePod {
    uint32_t mode;
    uint32_t brace_depth;
    uint32_t paren_depth;
    uint32_t error_code;
} srx_ParseStatePod_t;
SRX_STATIC_ASSERT(sizeof(srx_ParseStatePod_t) == 16u, "srx_ParseStatePod_t size");
SRX_STATIC_ASSERT(offsetof(srx_ParseStatePod_t, mode) == 0u, "srx_ParseStatePod_t.mode");
SRX_STATIC_ASSERT(offsetof(srx_ParseStatePod_t, brace_depth) == 4u, "srx_ParseStatePod_t.brace_depth");
SRX_STATIC_ASSERT(offsetof(srx_ParseStatePod_t, paren_depth) == 8u, "srx_ParseStatePod_t.paren_depth");
SRX_STATIC_ASSERT(offsetof(srx_ParseStatePod_t, error_code) == 12u, "srx_ParseStatePod_t.error_code");

typedef struct srx_ItemCountsPod {
    uint32_t structs;
    uint32_t enums;
    uint32_t extern_fns;
    uint32_t fns;
} srx_ItemCountsPod_t;
SRX_STATIC_ASSERT(sizeof(srx_ItemCountsPod_t) == 16u, "srx_ItemCountsPod_t size");
SRX_STATIC_ASSERT(offsetof(srx_ItemCountsPod_t, structs) == 0u, "srx_ItemCountsPod_t.structs");
SRX_STATIC_ASSERT(offsetof(srx_ItemCountsPod_t, enums) == 4u, "srx_ItemCountsPod_t.enums");
SRX_STATIC_ASSERT(offsetof(srx_ItemCountsPod_t, extern_fns) == 8u, "srx_ItemCountsPod_t.extern_fns");
SRX_STATIC_ASSERT(offsetof(srx_ItemCountsPod_t, fns) == 12u, "srx_ItemCountsPod_t.fns");

typedef struct srx_EffectMaskPod {
    uint16_t bits;
    uint8_t last_ord;
    uint8_t sorted_ok;
    uint8_t has_crypto;
    uint8_t has_yielding;
    uint16_t pad0;
} srx_EffectMaskPod_t;
SRX_STATIC_ASSERT(sizeof(srx_EffectMaskPod_t) == 8u, "srx_EffectMaskPod_t size");
SRX_STATIC_ASSERT(offsetof(srx_EffectMaskPod_t, bits) == 0u, "srx_EffectMaskPod_t.bits");
SRX_STATIC_ASSERT(offsetof(srx_EffectMaskPod_t, last_ord) == 2u, "srx_EffectMaskPod_t.last_ord");
SRX_STATIC_ASSERT(offsetof(srx_EffectMaskPod_t, sorted_ok) == 3u, "srx_EffectMaskPod_t.sorted_ok");
SRX_STATIC_ASSERT(offsetof(srx_EffectMaskPod_t, has_crypto) == 4u, "srx_EffectMaskPod_t.has_crypto");
SRX_STATIC_ASSERT(offsetof(srx_EffectMaskPod_t, has_yielding) == 5u, "srx_EffectMaskPod_t.has_yielding");
SRX_STATIC_ASSERT(offsetof(srx_EffectMaskPod_t, pad0) == 6u, "srx_EffectMaskPod_t.pad0");

srx_ParseStatePod_t sn_parse_state_init(void);
srx_ParseStatePod_t sn_parse_step_delim(srx_ParseStatePod_t sn_v_st, uint32_t sn_v_delim);
uint32_t sn_parse_finalize_delims(srx_ParseStatePod_t sn_v_st);
srx_EffectMaskPod_t sn_parse_effect_init(void);
uint16_t sn_parse_effect_bit(uint8_t sn_v_eff_ord);
srx_EffectMaskPod_t sn_parse_effect_push(srx_EffectMaskPod_t sn_v_m, uint8_t sn_v_eff_ord);
srx_ItemCountsPod_t sn_parse_counts_init(void);
srx_ItemCountsPod_t sn_parse_count_decl(srx_ItemCountsPod_t sn_v_c, uint32_t sn_v_kind);
uint32_t sn_parse_validate_secret_op(uint8_t sn_v_is_secret, uint32_t sn_v_op_kind);

#ifdef __cplusplus
}
#endif

#endif /* SRX_ABI_PARSER_H */
