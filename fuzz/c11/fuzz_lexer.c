/*
 * Strict ISO C11/C23 libFuzzer harness for emitted wave4/stage2/lexer.c.
 */

#include "lexer.h"

#include <stddef.h>
#include <stdint.h>
#include <stdlib.h>

static volatile uint64_t g_fuzz_sink = 0u;

int LLVMFuzzerTestOneInput(const uint8_t *data, size_t size) {
    uint64_t poly = 0u;
    uint64_t mix = 14695981039346656037ull;
    size_t i = 0u;

    if (data == NULL && size > 0u) {
        return 0;
    }

    for (i = 0u; i < size; ++i) {
        uint8_t b0 = data[i];
        uint8_t b1 = (i + 1u < size) ? data[i + 1u] : 0u;
        uint8_t b2 = (i + 2u < size) ? data[i + 2u] : 0u;
        uint8_t ws = sn_lex_is_ws_inline(b0);
        uint8_t nl = sn_lex_is_newline(b0);
        srx_LexStepPod_t s2 = sn_lex_punct_step(b0, b1);
        srx_LexStepPod_t s3 = sn_lex_punct_step3(b0, b1, b2);

        if (ws != 0u && nl != 0u) {
            abort();
        }
        if (s2.advance > 2u || s3.advance > 3u) {
            abort();
        }

        mix ^= (uint64_t)sn_lex_is_digit(b0);
        mix ^= (uint64_t)sn_lex_is_hex_digit(b0) << 1u;
        mix ^= (uint64_t)sn_lex_is_radix_prefix(b0) << 2u;
        mix ^= (uint64_t)sn_lex_is_radix_digit(b0, (uint8_t)(b1 % 20u)) << 3u;
        mix ^= (uint64_t)sn_lex_is_ident_start(b0) << 4u;
        mix ^= (uint64_t)sn_lex_is_ident_cont(b0) << 5u;

        poly = sn_lex_poly131_step(poly, b0);
        mix = sn_lex_stream_mix(mix, s3.kind, s3.advance, poly);
        mix ^= (uint64_t)sn_lex_is_forbidden_kw((uint32_t)(i + 1u), poly);
        mix ^= (uint64_t)sn_lex_is_effect_ident((uint32_t)(i + 1u), poly) << 1u;
    }

    g_fuzz_sink ^= mix ^ poly;
    return 0;
}
