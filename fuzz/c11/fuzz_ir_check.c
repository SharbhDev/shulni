/*
 * Strict ISO C11/C23 libFuzzer harness for emitted wave4/stage2/checker.c.
 */

#include "checker.h"

#include <stddef.h>
#include <stdint.h>
#include <stdlib.h>

static volatile uint64_t g_fuzz_sink = 0u;

int LLVMFuzzerTestOneInput(const uint8_t *data, size_t size) {
    uint64_t poly = 0u;
    uint64_t acc = 0u;
    size_t i = 0u;

    if (data == NULL && size > 0u) {
        return 0;
    }

    if (sn_chk_validate_secret_op(0u, 1u) != 0u) {
        abort();
    }

    for (i = 0u; i < size; ++i) {
        uint8_t b0 = data[i];
        uint8_t b1 = (i + 1u < size) ? data[i + 1u] : 0u;
        uint32_t mask = (uint32_t)b0 | ((uint32_t)(b1 & 0x0fu) << 8u);
        uint32_t bit = 1u << (uint32_t)(b0 & 7u);

        if (sn_chk_effect_subset(mask, mask) != 1u) {
            abort();
        }

        poly = sn_chk_poly131_step(poly, b0);
        acc ^= sn_chk_u64_hi_lo((uint64_t)b1, poly);
        acc ^= (uint64_t)sn_chk_effect_bit((uint32_t)(i + 1u), poly);
        acc ^= (uint64_t)sn_chk_is_forbidden_kw((uint32_t)(i + 1u), poly);
        acc ^= (uint64_t)sn_chk_is_secret_forbidden_op((uint32_t)(i + 1u), poly);
        acc ^= (uint64_t)sn_chk_is_c11_banned_crypto_ident((uint32_t)(i + 1u), poly);
        acc ^= (uint64_t)sn_chk_mask_has_bit(mask, bit);
        acc ^= (uint64_t)sn_chk_bit_subset(mask, (uint32_t)b1, bit);
        acc ^= (uint64_t)sn_chk_validate_pub_fn(
            (uint8_t)(b0 & 1u),
            (uint8_t)((b0 >> 1u) & 1u),
            (uint8_t)((b0 >> 2u) & 1u),
            (uint8_t)((b0 >> 3u) & 1u));
        acc ^= (uint64_t)sn_chk_validate_call(mask, (uint32_t)b1, (uint8_t)(b0 & 1u));
        acc ^= (uint64_t)sn_chk_validate_secret_op((uint8_t)(b0 & 1u), (uint8_t)(b1 & 1u));
        acc ^= (uint64_t)sn_chk_diag_auto_fixable((uint32_t)b0);
    }

    g_fuzz_sink ^= acc ^ poly;
    return 0;
}
