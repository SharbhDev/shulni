/*
 * Strict ISO C11/C23 libFuzzer harness for emitted wave4/stage2/parser.c.
 */

#include "parser.h"

#include <stddef.h>
#include <stdint.h>
#include <stdlib.h>

static volatile uint64_t g_fuzz_sink = 0u;

int LLVMFuzzerTestOneInput(const uint8_t *data, size_t size) {
    srx_ParseStatePod_t st = sn_parse_state_init();
    srx_EffectMaskPod_t eff = sn_parse_effect_init();
    srx_ItemCountsPod_t counts = sn_parse_counts_init();
    uint64_t acc = 0u;
    size_t i = 0u;

    if (data == NULL && size > 0u) {
        return 0;
    }

    for (i = 0u; i < size; ++i) {
        uint8_t b = data[i];
        uint8_t ord = (uint8_t)(b % 16u);
        uint16_t prev_bits = eff.bits;
        uint32_t op = (uint32_t)(b % 12u);

        st = sn_parse_step_delim(st, (uint32_t)b);
        eff = sn_parse_effect_push(eff, ord);
        if ((uint16_t)(eff.bits & prev_bits) != prev_bits) {
            abort();
        }
        acc ^= (uint64_t)sn_parse_effect_bit(ord);
        counts = sn_parse_count_decl(counts, (uint32_t)(b % 8u));

        if (sn_parse_validate_secret_op(0u, op) != 0u) {
            abort();
        }
        acc ^= (uint64_t)sn_parse_validate_secret_op((uint8_t)(b & 1u), op);
    }

    acc ^= (uint64_t)sn_parse_finalize_delims(st);
    acc ^= (uint64_t)counts.structs + (uint64_t)counts.enums +
           (uint64_t)counts.extern_fns + (uint64_t)counts.fns;
    g_fuzz_sink ^= acc;
    return 0;
}
