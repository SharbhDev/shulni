#ifndef SRX_ABI_EMITTER_H
#define SRX_ABI_EMITTER_H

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

enum srx_EmitErrCode {
    SRX_EMITERRCODE_EMITOK = 0u,
    SRX_EMITERRCODE_EMITCRYPTOLEAFBANNED = 1u,
    SRX_EMITERRCODE_EMITSWITCHLIMITEXCEEDED = 2u,
    SRX_EMITERRCODE_EMITNESTINGLIMITEXCEEDED = 3u,
    SRX_EMITERRCODE_EMITABIVERSIONMISMATCH = 4u,
    SRX_EMITERRCODE_EMITSECRETPLAINTEXTFIELD = 5u,
    SRX_EMITERRCODE_EMITINVALIDTYPE = 6u
};

enum srx_SnTypeKind {
    SRX_SNTYPEKIND_TYUNIT = 0u,
    SRX_SNTYPEKIND_TYBOOL = 1u,
    SRX_SNTYPEKIND_TYU8 = 2u,
    SRX_SNTYPEKIND_TYU16 = 3u,
    SRX_SNTYPEKIND_TYU32 = 4u,
    SRX_SNTYPEKIND_TYU64 = 5u,
    SRX_SNTYPEKIND_TYI8 = 6u,
    SRX_SNTYPEKIND_TYI16 = 7u,
    SRX_SNTYPEKIND_TYI32 = 8u,
    SRX_SNTYPEKIND_TYI64 = 9u,
    SRX_SNTYPEKIND_TYF32 = 10u,
    SRX_SNTYPEKIND_TYF64 = 11u,
    SRX_SNTYPEKIND_TYSTR = 12u,
    SRX_SNTYPEKIND_TYBYTES = 13u,
    SRX_SNTYPEKIND_TYSECRETHANDLE = 14u,
    SRX_SNTYPEKIND_TYNAMED = 15u
};

typedef struct srx_EmitLayoutPod {
    uint32_t size;
    uint32_t align;
    uint32_t field_count;
    uint32_t pad0;
} srx_EmitLayoutPod_t;
_Static_assert(sizeof(srx_EmitLayoutPod_t) == 16u, "srx_EmitLayoutPod_t size");
_Static_assert(offsetof(srx_EmitLayoutPod_t, size) == 0u, "srx_EmitLayoutPod_t.size");
_Static_assert(offsetof(srx_EmitLayoutPod_t, align) == 4u, "srx_EmitLayoutPod_t.align");
_Static_assert(offsetof(srx_EmitLayoutPod_t, field_count) == 8u, "srx_EmitLayoutPod_t.field_count");
_Static_assert(offsetof(srx_EmitLayoutPod_t, pad0) == 12u, "srx_EmitLayoutPod_t.pad0");

typedef struct srx_EmitFramePod {
    uint32_t frame_bytes;
    uint32_t union_max_bytes;
    uint8_t has_yield;
    uint8_t is_crypto_leaf;
    uint16_t pad0;
    uint32_t switch_cases;
} srx_EmitFramePod_t;
_Static_assert(sizeof(srx_EmitFramePod_t) == 16u, "srx_EmitFramePod_t size");
_Static_assert(offsetof(srx_EmitFramePod_t, frame_bytes) == 0u, "srx_EmitFramePod_t.frame_bytes");
_Static_assert(offsetof(srx_EmitFramePod_t, union_max_bytes) == 4u, "srx_EmitFramePod_t.union_max_bytes");
_Static_assert(offsetof(srx_EmitFramePod_t, has_yield) == 8u, "srx_EmitFramePod_t.has_yield");
_Static_assert(offsetof(srx_EmitFramePod_t, is_crypto_leaf) == 9u, "srx_EmitFramePod_t.is_crypto_leaf");
_Static_assert(offsetof(srx_EmitFramePod_t, pad0) == 10u, "srx_EmitFramePod_t.pad0");
_Static_assert(offsetof(srx_EmitFramePod_t, switch_cases) == 12u, "srx_EmitFramePod_t.switch_cases");

typedef struct srx_EmitStatusPod {
    uint32_t code;
    uint32_t c_lines;
    uint32_t header_lines;
    uint32_t map_entries;
} srx_EmitStatusPod_t;
_Static_assert(sizeof(srx_EmitStatusPod_t) == 16u, "srx_EmitStatusPod_t size");
_Static_assert(offsetof(srx_EmitStatusPod_t, code) == 0u, "srx_EmitStatusPod_t.code");
_Static_assert(offsetof(srx_EmitStatusPod_t, c_lines) == 4u, "srx_EmitStatusPod_t.c_lines");
_Static_assert(offsetof(srx_EmitStatusPod_t, header_lines) == 8u, "srx_EmitStatusPod_t.header_lines");
_Static_assert(offsetof(srx_EmitStatusPod_t, map_entries) == 12u, "srx_EmitStatusPod_t.map_entries");

uint32_t sn_emit_ty_size(uint32_t sn_v_ty_kind);
uint32_t sn_emit_ty_align(uint32_t sn_v_ty_kind);
uint32_t sn_emit_align_up(uint32_t sn_v_offset, uint32_t sn_v_align);
srx_EmitLayoutPod_t sn_emit_layout_init(void);
uint32_t sn_emit_field_offset(uint32_t sn_v_current_size, uint32_t sn_v_ty_kind);
srx_EmitLayoutPod_t sn_emit_layout_push_field(srx_EmitLayoutPod_t sn_v_layout, uint32_t sn_v_ty_kind);
srx_EmitLayoutPod_t sn_emit_layout_finish(srx_EmitLayoutPod_t sn_v_layout);
srx_EmitFramePod_t sn_emit_frame_init(uint8_t sn_v_has_yield, uint8_t sn_v_is_crypto_leaf);
srx_EmitFramePod_t sn_emit_frame_push_local(srx_EmitFramePod_t sn_v_frame, uint32_t sn_v_bytes);
srx_EmitFramePod_t sn_emit_frame_overlap_subframe(srx_EmitFramePod_t sn_v_frame, uint32_t sn_v_callee_bytes);
uint32_t sn_emit_frame_total_bytes(srx_EmitFramePod_t sn_v_frame);
uint32_t sn_emit_validate_fn_lowering(uint8_t sn_v_is_crypto_leaf, uint32_t sn_v_switch_cases, uint32_t sn_v_block_depth, uint32_t sn_v_abi_version, uint8_t sn_v_has_secret_field);
uint8_t sn_emit_c_guard_char(uint8_t sn_v_b);

#endif /* SRX_ABI_EMITTER_H */
