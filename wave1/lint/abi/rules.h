#ifndef SRX_ABI_RULES_H
#define SRX_ABI_RULES_H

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

enum srx_LintRule {
    SRX_LINTRULE_CLEAN = 0u,
    SRX_LINTRULE_STE001CONTRACTION = 1u,
    SRX_LINTRULE_STE002FILLERVERB = 2u,
    SRX_LINTRULE_STE002GLOSSARYBANNED = 3u,
    SRX_LINTRULE_STE003PROGRESSIVEING = 4u,
    SRX_LINTRULE_STE004DESCRIPTIVELEN = 5u,
    SRX_LINTRULE_STE005PROCEDURALLEN = 6u
};

enum srx_LintSev {
    SRX_LINTSEV_SEVNONE = 0u,
    SRX_LINTSEV_SEVERROR = 1u,
    SRX_LINTSEV_SEVWARNING = 2u,
    SRX_LINTSEV_SEVNOTE = 3u
};

uint32_t sn_ste_sentence_limit(uint8_t sn_v_is_procedural);
uint8_t sn_ste_is_word_byte(uint8_t sn_v_b);
uint8_t sn_ste_is_sentence_end(uint8_t sn_v_b);
uint8_t sn_ste_should_skip_line(uint8_t sn_v_in_fence, uint8_t sn_v_first_non_ws);
uint8_t sn_ste_is_procedural_bullet(uint8_t sn_v_first_byte, uint8_t sn_v_second_byte);
uint64_t sn_ste_classify_word(uint8_t sn_v_is_tn, uint8_t sn_v_is_contraction, uint32_t sn_v_filler_idx, uint8_t sn_v_is_banned, uint8_t sn_v_is_ing_candidate);
uint64_t sn_ste_classify_sentence(uint32_t sn_v_word_count, uint8_t sn_v_is_procedural);
uint64_t sn_ste_rule_severity(uint64_t sn_v_rule_code);
uint8_t sn_ste_should_emit(uint64_t sn_v_rule_code, uint8_t sn_v_errors_only);
uint32_t sn_ste_exit_code(uint32_t sn_v_diag_count);

#ifdef __cplusplus
}
#endif

#endif /* SRX_ABI_RULES_H */
