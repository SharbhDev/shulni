#ifndef SRX_ABI_LEXER_H
#define SRX_ABI_LEXER_H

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

enum srx_TokKindCode {
    SRX_TOKKINDCODE_TOKIDENT = 0u,
    SRX_TOKKINDCODE_TOKINT = 1u,
    SRX_TOKKINDCODE_TOKSTR = 2u,
    SRX_TOKKINDCODE_TOKLBRACE = 3u,
    SRX_TOKKINDCODE_TOKRBRACE = 4u,
    SRX_TOKKINDCODE_TOKLPAREN = 5u,
    SRX_TOKKINDCODE_TOKRPAREN = 6u,
    SRX_TOKKINDCODE_TOKLBRACKET = 7u,
    SRX_TOKKINDCODE_TOKRBRACKET = 8u,
    SRX_TOKKINDCODE_TOKCOMMA = 9u,
    SRX_TOKKINDCODE_TOKCOLON = 10u,
    SRX_TOKKINDCODE_TOKSEMI = 11u,
    SRX_TOKKINDCODE_TOKDOT = 12u,
    SRX_TOKKINDCODE_TOKBANG = 13u,
    SRX_TOKKINDCODE_TOKQUESTION = 14u,
    SRX_TOKKINDCODE_TOKARROW = 15u,
    SRX_TOKKINDCODE_TOKFATARROW = 16u,
    SRX_TOKKINDCODE_TOKEQ = 17u,
    SRX_TOKKINDCODE_TOKEQEQ = 18u,
    SRX_TOKKINDCODE_TOKNE = 19u,
    SRX_TOKKINDCODE_TOKLT = 20u,
    SRX_TOKKINDCODE_TOKLE = 21u,
    SRX_TOKKINDCODE_TOKGT = 22u,
    SRX_TOKKINDCODE_TOKGE = 23u,
    SRX_TOKKINDCODE_TOKPLUS = 24u,
    SRX_TOKKINDCODE_TOKMINUS = 25u,
    SRX_TOKKINDCODE_TOKSTAR = 26u,
    SRX_TOKKINDCODE_TOKSLASH = 27u,
    SRX_TOKKINDCODE_TOKPERCENT = 28u,
    SRX_TOKKINDCODE_TOKANDAND = 29u,
    SRX_TOKKINDCODE_TOKOROR = 30u,
    SRX_TOKKINDCODE_TOKAT = 31u,
    SRX_TOKKINDCODE_TOKEOF = 32u,
    SRX_TOKKINDCODE_TOKINVALID = 33u,
    SRX_TOKKINDCODE_TOKAMP = 34u,
    SRX_TOKKINDCODE_TOKPIPE = 35u,
    SRX_TOKKINDCODE_TOKCARET = 36u,
    SRX_TOKKINDCODE_TOKTILDE = 37u,
    SRX_TOKKINDCODE_TOKSHL = 38u,
    SRX_TOKKINDCODE_TOKSHR = 39u,
    SRX_TOKKINDCODE_TOKPLUSEQ = 40u,
    SRX_TOKKINDCODE_TOKMINUSEQ = 41u,
    SRX_TOKKINDCODE_TOKSTAREQ = 42u,
    SRX_TOKKINDCODE_TOKSLASHEQ = 43u,
    SRX_TOKKINDCODE_TOKPERCENTEQ = 44u,
    SRX_TOKKINDCODE_TOKAMPEQ = 45u,
    SRX_TOKKINDCODE_TOKPIPEEQ = 46u,
    SRX_TOKKINDCODE_TOKCARETEQ = 47u,
    SRX_TOKKINDCODE_TOKSHLEQ = 48u,
    SRX_TOKKINDCODE_TOKSHREQ = 49u,
    SRX_TOKKINDCODE_TOKDOTDOT = 50u
};

typedef struct srx_LexTokenPod {
    uint32_t kind;
    uint32_t start;
    uint32_t len;
    uint32_t line;
    uint32_t col;
    uint32_t pad0;
    uint64_t hash64;
} srx_LexTokenPod_t;
_Static_assert(sizeof(srx_LexTokenPod_t) == 32u, "srx_LexTokenPod_t size");
_Static_assert(offsetof(srx_LexTokenPod_t, kind) == 0u, "srx_LexTokenPod_t.kind");
_Static_assert(offsetof(srx_LexTokenPod_t, start) == 4u, "srx_LexTokenPod_t.start");
_Static_assert(offsetof(srx_LexTokenPod_t, len) == 8u, "srx_LexTokenPod_t.len");
_Static_assert(offsetof(srx_LexTokenPod_t, line) == 12u, "srx_LexTokenPod_t.line");
_Static_assert(offsetof(srx_LexTokenPod_t, col) == 16u, "srx_LexTokenPod_t.col");
_Static_assert(offsetof(srx_LexTokenPod_t, pad0) == 20u, "srx_LexTokenPod_t.pad0");
_Static_assert(offsetof(srx_LexTokenPod_t, hash64) == 24u, "srx_LexTokenPod_t.hash64");

typedef struct srx_LexStepPod {
    uint32_t kind;
    uint32_t advance;
    uint8_t is_forbidden;
    uint8_t is_effect;
    uint16_t pad0;
} srx_LexStepPod_t;
_Static_assert(sizeof(srx_LexStepPod_t) == 12u, "srx_LexStepPod_t size");
_Static_assert(offsetof(srx_LexStepPod_t, kind) == 0u, "srx_LexStepPod_t.kind");
_Static_assert(offsetof(srx_LexStepPod_t, advance) == 4u, "srx_LexStepPod_t.advance");
_Static_assert(offsetof(srx_LexStepPod_t, is_forbidden) == 8u, "srx_LexStepPod_t.is_forbidden");
_Static_assert(offsetof(srx_LexStepPod_t, is_effect) == 9u, "srx_LexStepPod_t.is_effect");
_Static_assert(offsetof(srx_LexStepPod_t, pad0) == 10u, "srx_LexStepPod_t.pad0");

uint8_t sn_lex_is_ws_inline(uint8_t sn_v_b);
uint8_t sn_lex_is_newline(uint8_t sn_v_b);
uint8_t sn_lex_is_digit(uint8_t sn_v_b);
uint8_t sn_lex_is_hex_digit(uint8_t sn_v_b);
uint8_t sn_lex_is_radix_prefix(uint8_t sn_v_b);
uint8_t sn_lex_is_radix_digit(uint8_t sn_v_b, uint8_t sn_v_radix);
uint8_t sn_lex_is_ident_start(uint8_t sn_v_b);
uint8_t sn_lex_is_ident_cont(uint8_t sn_v_b);
uint64_t sn_lex_poly131_step(uint64_t sn_v_acc, uint8_t sn_v_byte);
uint8_t sn_lex_is_forbidden_kw(uint32_t sn_v_len, uint64_t sn_v_poly);
uint8_t sn_lex_is_effect_ident(uint32_t sn_v_len, uint64_t sn_v_poly);
srx_LexStepPod_t sn_lex_punct_step3(uint8_t sn_v_b0, uint8_t sn_v_b1, uint8_t sn_v_b2);
srx_LexStepPod_t sn_lex_punct_step(uint8_t sn_v_b0, uint8_t sn_v_b1);
uint64_t sn_lex_stream_mix(uint64_t sn_v_acc, uint32_t sn_v_kind, uint32_t sn_v_len, uint64_t sn_v_tok_poly);

#endif /* SRX_ABI_LEXER_H */
