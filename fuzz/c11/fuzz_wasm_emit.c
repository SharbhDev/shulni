/*
 * Strict ISO C11/C23 libFuzzer harness for emitted compiler/srx-sn (srx_sn_compiler.c).
 */

#include "srx_sn_compiler.h"

#include <stddef.h>
#include <stdint.h>
#include <stdlib.h>

static volatile uint64_t g_fuzz_sink = 0u;

static uint32_t read_u32_wrap(const uint8_t *data, size_t size, size_t off) {
    uint32_t v = 0u;
    size_t i = 0u;
    if (size == 0u) {
        return 0u;
    }
    for (i = 0u; i < 4u; ++i) {
        v |= (uint32_t)data[(off + i) % size] << (i * 8u);
    }
    return v;
}

int LLVMFuzzerTestOneInput(const uint8_t *data, size_t size) {
    uint64_t acc = 0u;
    size_t i = 0u;

    if (data == NULL && size > 0u) {
        return 0;
    }

    if (sn_srx_sn_compiler_abi_version() != SRX_ABI_VERSION) {
        abort();
    }

    for (i = 0u; i < size; ++i) {
        uint8_t b = data[i];
        uint32_t in_len = read_u32_wrap(data, size, i) & 0x7fffu;
        uint32_t mode = (uint32_t)(b % 8u);
        uint32_t want_ok = (in_len <= 16384u && mode <= 5u) ? 1u : 0u;
        uint32_t mask = (uint32_t)b;
        uint32_t cp = read_u32_wrap(data, size, i + 1u) & 0x10ffffu;
        srx_opt_guide__GuideTopic_t topic = sn_guide__guide_topic_from_id((uint32_t)(b % 12u));
        srx_studio_wasm__StudioRequestVerdict_t v = sn_studio_wasm__studio_classify_outcome(
            in_len,
            mode,
            (uint8_t)(b & 1u),
            (uint8_t)((b >> 1u) & 1u),
            (uint8_t)((b >> 2u) & 1u));

        if (sn_studio_wasm__studio_validate_request(in_len, mode) != want_ok) {
            abort();
        }
        if (sn_guide__effect_set_is_subset(mask, mask) != 1u) {
            abort();
        }

        acc ^= (uint64_t)sn_studio_wasm__studio_is_disallowed_scalar(cp);
        acc ^= (uint64_t)sn_studio_wasm__studio_mode_is_valid(mode);
        acc ^= (uint64_t)sn_studio_wasm__studio_mode_emits_artifact(mode);
        acc ^= (uint64_t)sn_studio_wasm__studio_wasm_within_budget(in_len * 16u);
        acc ^= (uint64_t)sn_studio_wasm__studio_boot_exports_complete((uint32_t)(b % 12u));
        acc ^= (uint64_t)v.rc + (uint64_t)v.emits_artifact;
        acc ^= (uint64_t)sn_guide__effect_set_is_valid(mask);
        acc ^= (uint64_t)topic.is_some;
        acc ^= sn_stage0_entry__stage0_validate_input_bytes(in_len * 1024u);
        acc ^= sn_stage0_entry__stage0_validate_c_std((b & 1u) ? 11u : 23u);
        acc ^= sn_stage0_entry__stage0_resolve_backend(
            (uint8_t)(b & 1u),
            (uint8_t)((b >> 1u) & 1u));
    }

    g_fuzz_sink ^= acc;
    return 0;
}
