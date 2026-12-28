#ifndef SRX_ABI_PARSER_H
#define SRX_ABI_PARSER_H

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
_Static_assert(sizeof(srx_ParseStatePod_t) == 16u, "srx_ParseStatePod_t size");
_Static_assert(offsetof(srx_ParseStatePod_t, mode) == 0u, "srx_ParseStatePod_t.mode");
_Static_assert(offsetof(srx_ParseStatePod_t, brace_depth) == 4u, "srx_ParseStatePod_t.brace_depth");
_Static_assert(offsetof(srx_ParseStatePod_t, paren_depth) == 8u, "srx_ParseStatePod_t.paren_depth");
_Static_assert(offsetof(srx_ParseStatePod_t, error_code) == 12u, "srx_ParseStatePod_t.error_code");

typedef struct srx_ItemCountsPod {
    uint32_t structs;
    uint32_t enums;
    uint32_t extern_fns;
    uint32_t fns;
} srx_ItemCountsPod_t;
_Static_assert(sizeof(srx_ItemCountsPod_t) == 16u, "srx_ItemCountsPod_t size");
_Static_assert(offsetof(srx_ItemCountsPod_t, structs) == 0u, "srx_ItemCountsPod_t.structs");
_Static_assert(offsetof(srx_ItemCountsPod_t, enums) == 4u, "srx_ItemCountsPod_t.enums");
_Static_assert(offsetof(srx_ItemCountsPod_t, extern_fns) == 8u, "srx_ItemCountsPod_t.extern_fns");
_Static_assert(offsetof(srx_ItemCountsPod_t, fns) == 12u, "srx_ItemCountsPod_t.fns");

typedef struct srx_EffectMaskPod {
    uint16_t bits;
    uint8_t last_ord;
    uint8_t sorted_ok;
    uint8_t has_crypto;
    uint8_t has_yielding;
    uint16_t pad0;
} srx_EffectMaskPod_t;
_Static_assert(sizeof(srx_EffectMaskPod_t) == 8u, "srx_EffectMaskPod_t size");
_Static_assert(offsetof(srx_EffectMaskPod_t, bits) == 0u, "srx_EffectMaskPod_t.bits");
_Static_assert(offsetof(srx_EffectMaskPod_t, last_ord) == 2u, "srx_EffectMaskPod_t.last_ord");
_Static_assert(offsetof(srx_EffectMaskPod_t, sorted_ok) == 3u, "srx_EffectMaskPod_t.sorted_ok");
_Static_assert(offsetof(srx_EffectMaskPod_t, has_crypto) == 4u, "srx_EffectMaskPod_t.has_crypto");
_Static_assert(offsetof(srx_EffectMaskPod_t, has_yielding) == 5u, "srx_EffectMaskPod_t.has_yielding");
_Static_assert(offsetof(srx_EffectMaskPod_t, pad0) == 6u, "srx_EffectMaskPod_t.pad0");

srx_ParseStatePod_t sn_parse_state_init(void);
srx_ParseStatePod_t sn_parse_step_delim(srx_ParseStatePod_t sn_v_st, uint32_t sn_v_delim);
uint32_t sn_parse_finalize_delims(srx_ParseStatePod_t sn_v_st);
srx_EffectMaskPod_t sn_parse_effect_init(void);
uint16_t sn_parse_effect_bit(uint8_t sn_v_eff_ord);
srx_EffectMaskPod_t sn_parse_effect_push(srx_EffectMaskPod_t sn_v_m, uint8_t sn_v_eff_ord);
srx_ItemCountsPod_t sn_parse_counts_init(void);
srx_ItemCountsPod_t sn_parse_count_decl(srx_ItemCountsPod_t sn_v_c, uint32_t sn_v_kind);
uint32_t sn_parse_validate_secret_op(uint8_t sn_v_is_secret, uint32_t sn_v_op_kind);

#endif /* SRX_ABI_PARSER_H */
