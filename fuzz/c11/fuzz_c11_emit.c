/*
 * Strict ISO C11/C23 libFuzzer harness for emitted wave4/stage2/emitter.c.
 */

#include "emitter.h"

#include <stddef.h>
#include <stdint.h>
#include <stdlib.h>

static volatile uint64_t g_fuzz_sink = 0u;

int LLVMFuzzerTestOneInput(const uint8_t *data, size_t size) {
    static const uint32_t k_aligns[] = { 1u, 2u, 4u, 8u, 16u };
    srx_EmitLayoutPod_t layout = sn_emit_layout_init();
    srx_EmitFramePod_t frame = sn_emit_frame_init(
        (size > 0u) ? (uint8_t)(data[0] & 1u) : 0u,
        (size > 1u) ? (uint8_t)(data[1] & 1u) : 0u);
    uint64_t acc = 0u;
    size_t i = 0u;

    if (data == NULL && size > 0u) {
        return 0;
    }

    for (i = 0u; i < size; ++i) {
        uint8_t b = data[i];
        uint32_t ty_kind = (uint32_t)(b % 16u);
        uint32_t off = ((uint32_t)b * 131u) & 0x7fffu;
        uint32_t al = k_aligns[b % 5u];
        uint8_t guarded = sn_emit_c_guard_char(b);

        if (guarded < 32u || guarded > 126u) {
            abort();
        }
        if (sn_emit_align_up(off, al) < off) {
            abort();
        }

        acc ^= (uint64_t)sn_emit_ty_size(ty_kind);
        acc ^= (uint64_t)sn_emit_ty_align(ty_kind);
        acc ^= (uint64_t)sn_emit_field_offset(layout.size, ty_kind);
        layout = sn_emit_layout_push_field(layout, ty_kind);
        frame = sn_emit_frame_push_local(frame, (uint32_t)(b % 64u));
        frame = sn_emit_frame_overlap_subframe(frame, (uint32_t)(b % 128u));
        acc ^= (uint64_t)sn_emit_validate_fn_lowering(
            (uint8_t)(b & 1u),
            (uint32_t)b * 8u,
            (uint32_t)(b & 0x7fu),
            SRX_ABI_VERSION,
            (uint8_t)((b >> 1u) & 1u));
    }

    layout = sn_emit_layout_finish(layout);
    acc ^= (uint64_t)layout.size + (uint64_t)sn_emit_frame_total_bytes(frame);
    g_fuzz_sink ^= acc;
    return 0;
}
