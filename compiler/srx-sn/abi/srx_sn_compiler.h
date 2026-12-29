#ifndef SRX_ABI_SRX_SN_COMPILER_H
#define SRX_ABI_SRX_SN_COMPILER_H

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

enum srx_guide__GuideTopic {
    SRX_GUIDE__GUIDETOPIC_GUIDE__TOPICBASE = 0u,
    SRX_GUIDE__GUIDETOPIC_GUIDE__TOPICSLICE = 1u,
    SRX_GUIDE__GUIDETOPIC_GUIDE__TOPICLEASE = 2u,
    SRX_GUIDE__GUIDETOPIC_GUIDE__TOPICMATH = 3u,
    SRX_GUIDE__GUIDETOPIC_GUIDE__TOPICCRYPTO = 4u,
    SRX_GUIDE__GUIDETOPIC_GUIDE__TOPICSYS = 5u,
    SRX_GUIDE__GUIDETOPIC_GUIDE__TOPICENTROPY = 6u,
    SRX_GUIDE__GUIDETOPIC_GUIDE__TOPICREACTOR = 7u,
    SRX_GUIDE__GUIDETOPIC_GUIDE__TOPICSPSC = 8u
};

enum srx_guide__EffectKind {
    SRX_GUIDE__EFFECTKIND_GUIDE__EFFALLOC = 0u,
    SRX_GUIDE__EFFECTKIND_GUIDE__EFFBLOCKFFI = 1u,
    SRX_GUIDE__EFFECTKIND_GUIDE__EFFENTROPY = 2u,
    SRX_GUIDE__EFFECTKIND_GUIDE__EFFIO = 3u,
    SRX_GUIDE__EFFECTKIND_GUIDE__EFFPQCKEM = 4u,
    SRX_GUIDE__EFFECTKIND_GUIDE__EFFPQCSIGN = 5u,
    SRX_GUIDE__EFFECTKIND_GUIDE__EFFTASK = 6u,
    SRX_GUIDE__EFFECTKIND_GUIDE__EFFTIMER = 7u
};

enum srx_guide__ForbiddenKeyword {
    SRX_GUIDE__FORBIDDENKEYWORD_GUIDE__KWASYNC = 0u,
    SRX_GUIDE__FORBIDDENKEYWORD_GUIDE__KWAWAIT = 1u,
    SRX_GUIDE__FORBIDDENKEYWORD_GUIDE__KWUNSAFE = 2u,
    SRX_GUIDE__FORBIDDENKEYWORD_GUIDE__KWMACRO = 3u,
    SRX_GUIDE__FORBIDDENKEYWORD_GUIDE__KWDYN = 4u,
    SRX_GUIDE__FORBIDDENKEYWORD_GUIDE__KWYIELD = 5u,
    SRX_GUIDE__FORBIDDENKEYWORD_GUIDE__KWGOTO = 6u,
    SRX_GUIDE__FORBIDDENKEYWORD_GUIDE__KWSETJMP = 7u
};

enum srx_sn_base__math__TrapKind {
    SRX_SN_BASE__MATH__TRAPKIND_SN_BASE__MATH__ADDOVERFLOW = 0u,
    SRX_SN_BASE__MATH__TRAPKIND_SN_BASE__MATH__SUBUNDERFLOW = 1u,
    SRX_SN_BASE__MATH__TRAPKIND_SN_BASE__MATH__MULOVERFLOW = 2u,
    SRX_SN_BASE__MATH__TRAPKIND_SN_BASE__MATH__DIVBYZERO = 3u,
    SRX_SN_BASE__MATH__TRAPKIND_SN_BASE__MATH__DIVOVERFLOW = 4u
};

enum srx_stage0_entry__Stage0Subsystem {
    SRX_STAGE0_ENTRY__STAGE0SUBSYSTEM_STAGE0_ENTRY__SUBLEX = 0u,
    SRX_STAGE0_ENTRY__STAGE0SUBSYSTEM_STAGE0_ENTRY__SUBPARSE = 1u,
    SRX_STAGE0_ENTRY__STAGE0SUBSYSTEM_STAGE0_ENTRY__SUBCHECK = 2u,
    SRX_STAGE0_ENTRY__STAGE0SUBSYSTEM_STAGE0_ENTRY__SUBEMITC11 = 3u,
    SRX_STAGE0_ENTRY__STAGE0SUBSYSTEM_STAGE0_ENTRY__SUBEMITC23 = 4u,
    SRX_STAGE0_ENTRY__STAGE0SUBSYSTEM_STAGE0_ENTRY__SUBLSP = 5u,
    SRX_STAGE0_ENTRY__STAGE0SUBSYSTEM_STAGE0_ENTRY__SUBWASM = 6u,
    SRX_STAGE0_ENTRY__STAGE0SUBSYSTEM_STAGE0_ENTRY__SUBDWARF = 7u,
    SRX_STAGE0_ENTRY__STAGE0SUBSYSTEM_STAGE0_ENTRY__SUBMCP = 8u,
    SRX_STAGE0_ENTRY__STAGE0SUBSYSTEM_STAGE0_ENTRY__SUBGUIDE = 9u
};

enum srx_stage0_entry__Stage0Status {
    SRX_STAGE0_ENTRY__STAGE0STATUS_STAGE0_ENTRY__STAGE0OK = 0u,
    SRX_STAGE0_ENTRY__STAGE0STATUS_STAGE0_ENTRY__STAGE0EMPTYINPUT = 1u,
    SRX_STAGE0_ENTRY__STAGE0STATUS_STAGE0_ENTRY__STAGE0INPUTTOOLARGE = 2u,
    SRX_STAGE0_ENTRY__STAGE0STATUS_STAGE0_ENTRY__STAGE0BADCSTD = 3u,
    SRX_STAGE0_ENTRY__STAGE0STATUS_STAGE0_ENTRY__STAGE0EXCLUDEDSUB = 4u,
    SRX_STAGE0_ENTRY__STAGE0STATUS_STAGE0_ENTRY__STAGE0DDCMISMATCH = 5u
};

enum srx_stage0_entry__BackendChoice {
    SRX_STAGE0_ENTRY__BACKENDCHOICE_STAGE0_ENTRY__BACKENDSN = 0u,
    SRX_STAGE0_ENTRY__BACKENDCHOICE_STAGE0_ENTRY__BACKENDRUSTLEGACY = 1u,
    SRX_STAGE0_ENTRY__BACKENDCHOICE_STAGE0_ENTRY__BACKENDRUSTRETIRED = 2u,
    SRX_STAGE0_ENTRY__BACKENDCHOICE_STAGE0_ENTRY__BACKENDINVALID = 3u
};

typedef struct srx_studio_wasm__StudioRequestVerdict {
    uint32_t rc;
    uint32_t mode;
    uint32_t input_len;
    uint8_t emits_artifact;
} srx_studio_wasm__StudioRequestVerdict_t;
SRX_STATIC_ASSERT(sizeof(srx_studio_wasm__StudioRequestVerdict_t) == 16u, "srx_studio_wasm__StudioRequestVerdict_t size");
SRX_STATIC_ASSERT(offsetof(srx_studio_wasm__StudioRequestVerdict_t, rc) == 0u, "srx_studio_wasm__StudioRequestVerdict_t.rc");
SRX_STATIC_ASSERT(offsetof(srx_studio_wasm__StudioRequestVerdict_t, mode) == 4u, "srx_studio_wasm__StudioRequestVerdict_t.mode");
SRX_STATIC_ASSERT(offsetof(srx_studio_wasm__StudioRequestVerdict_t, input_len) == 8u, "srx_studio_wasm__StudioRequestVerdict_t.input_len");
SRX_STATIC_ASSERT(offsetof(srx_studio_wasm__StudioRequestVerdict_t, emits_artifact) == 12u, "srx_studio_wasm__StudioRequestVerdict_t.emits_artifact");

uint32_t sn_guide__guide_topic_id(uint64_t sn_v_t);
typedef struct srx_opt_guide__GuideTopic {
    uint8_t is_some;
    uint64_t value;
} srx_opt_guide__GuideTopic_t;
SRX_STATIC_ASSERT(sizeof(srx_opt_guide__GuideTopic_t) == 16u, "srx_opt_guide__GuideTopic_t size");

srx_opt_guide__GuideTopic_t sn_guide__guide_topic_from_id(uint32_t sn_v_id);
uint8_t sn_guide__guide_topic_is_sys(uint64_t sn_v_t);
uint8_t sn_guide__guide_stdlib_within_budget(uint32_t sn_v_tokens);
uint8_t sn_guide__guide_crypto_within_budget(uint32_t sn_v_tokens);
uint8_t sn_guide__guide_card_within_budget(uint32_t sn_v_tokens);
uint32_t sn_guide__effect_kind_bit(uint64_t sn_v_e);
uint8_t sn_guide__effect_is_yielding(uint64_t sn_v_e);
uint8_t sn_guide__effect_set_is_valid(uint32_t sn_v_mask);
uint8_t sn_guide__effect_set_has_yielding(uint32_t sn_v_mask);
uint8_t sn_guide__effect_set_is_subset(uint32_t sn_v_sub, uint32_t sn_v_sup);
uint32_t sn_guide__forbidden_keyword_id(uint64_t sn_v_kw);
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
uint8_t sn_stage0_entry__stage0_includes_subsystem(uint64_t sn_v_sub);
uint64_t sn_stage0_entry__stage0_validate_input_bytes(uint32_t sn_v_len);
uint64_t sn_stage0_entry__stage0_validate_c_std(uint32_t sn_v_std_ver);
uint32_t sn_stage0_entry__stage0_status_code(uint64_t sn_v_st);
uint8_t sn_stage0_entry__stage0_ddc_all_match(uint64_t sn_v_a_lo, uint64_t sn_v_a_hi, uint64_t sn_v_b_lo, uint64_t sn_v_b_hi, uint64_t sn_v_c_lo, uint64_t sn_v_c_hi);
uint8_t sn_stage0_entry__stage0_ddc_quorum_ok(uint64_t sn_v_a_lo, uint64_t sn_v_a_hi, uint64_t sn_v_b_lo, uint64_t sn_v_b_hi, uint64_t sn_v_c_lo, uint64_t sn_v_c_hi);
uint64_t sn_stage0_entry__stage0_resolve_backend(uint8_t sn_v_wants_rust, uint8_t sn_v_eol_reached);
uint32_t sn_stage0_entry__stage0_backend_exit_code(uint64_t sn_v_choice);
uint8_t sn_studio_wasm__studio_is_disallowed_scalar(uint32_t sn_v_cp);
uint8_t sn_studio_wasm__studio_mode_is_valid(uint32_t sn_v_mode);
uint8_t sn_studio_wasm__studio_mode_emits_artifact(uint32_t sn_v_mode);
uint32_t sn_studio_wasm__studio_validate_request(uint32_t sn_v_in_len, uint32_t sn_v_out_mode);
srx_studio_wasm__StudioRequestVerdict_t sn_studio_wasm__studio_classify_outcome(uint32_t sn_v_in_len, uint32_t sn_v_out_mode, uint8_t sn_v_has_disallowed, uint8_t sn_v_has_diag, uint8_t sn_v_has_manual_fix);
uint8_t sn_studio_wasm__studio_wasm_within_budget(uint32_t sn_v_gzip_bytes);
uint8_t sn_studio_wasm__studio_boot_exports_complete(uint32_t sn_v_export_count);
uint32_t sn_studio_wasm__studio_init(void);
uint32_t sn_studio_wasm__studio_in_ptr(void);
uint32_t sn_studio_wasm__studio_in_cap(void);
uint32_t sn_studio_wasm__studio_compile(uint32_t sn_v_in_len, uint32_t sn_v_out_mode);
uint32_t sn_studio_wasm__studio_out_ptr(void);
uint32_t sn_studio_wasm__studio_out_len(void);
uint32_t sn_studio_wasm__studio_status_ptr(void);
uint32_t sn_studio_wasm__studio_status_len(void);
uint32_t sn_srx_sn_compiler_abi_version(void);
uint32_t sn_srx_sn_compiler_self_check(void);

#ifdef __cplusplus
}
#endif

#endif /* SRX_ABI_SRX_SN_COMPILER_H */
