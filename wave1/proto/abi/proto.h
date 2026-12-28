#ifndef SRX_ABI_PROTO_H
#define SRX_ABI_PROTO_H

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

enum srx_ProtoStatus {
    SRX_PROTOSTATUS_PROTOOK = 0u,
    SRX_PROTOSTATUS_ERRINVALIDMAGIC = 1u,
    SRX_PROTOSTATUS_ERRUNSUPPORTEDHEADERVERSION = 2u,
    SRX_PROTOSTATUS_ERRINVALIDPLANE = 3u,
    SRX_PROTOSTATUS_ERRRESERVEDFLAGSSET = 4u,
    SRX_PROTOSTATUS_ERRPLANEMISMATCH = 5u,
    SRX_PROTOSTATUS_ERRFRAMETOOLARGE = 6u,
    SRX_PROTOSTATUS_ERRINLINECAPEXCEEDED = 7u,
    SRX_PROTOSTATUS_ERRSEQUENCEVIOLATION = 8u,
    SRX_PROTOSTATUS_ERRVERSIONMISMATCH = 9u,
    SRX_PROTOSTATUS_ERRENVELOPEDOWNGRADE = 10u,
    SRX_PROTOSTATUS_ERRPEERAUTHFAILED = 11u,
    SRX_PROTOSTATUS_ERRUNSUPPORTEDEXTENSION = 12u
};

enum srx_WirePlane {
    SRX_WIREPLANE_PLANEINVALID = 0u,
    SRX_WIREPLANE_PLANECLIENT = 1u,
    SRX_WIREPLANE_PLANEWORKER = 2u,
    SRX_WIREPLANE_PLANEADMIN = 3u
};

typedef struct srx_ProtoVersion {
    uint16_t major;
    uint16_t minor;
} srx_ProtoVersion_t;
_Static_assert(sizeof(srx_ProtoVersion_t) == 4u, "srx_ProtoVersion_t size");
_Static_assert(offsetof(srx_ProtoVersion_t, major) == 0u, "srx_ProtoVersion_t.major");
_Static_assert(offsetof(srx_ProtoVersion_t, minor) == 2u, "srx_ProtoVersion_t.minor");

typedef struct srx_NegotiateResult {
    uint8_t ok;
    uint8_t pad;
    uint16_t major;
    uint16_t minor;
    uint16_t err_code;
} srx_NegotiateResult_t;
_Static_assert(sizeof(srx_NegotiateResult_t) == 8u, "srx_NegotiateResult_t size");
_Static_assert(offsetof(srx_NegotiateResult_t, ok) == 0u, "srx_NegotiateResult_t.ok");
_Static_assert(offsetof(srx_NegotiateResult_t, pad) == 1u, "srx_NegotiateResult_t.pad");
_Static_assert(offsetof(srx_NegotiateResult_t, major) == 2u, "srx_NegotiateResult_t.major");
_Static_assert(offsetof(srx_NegotiateResult_t, minor) == 4u, "srx_NegotiateResult_t.minor");
_Static_assert(offsetof(srx_NegotiateResult_t, err_code) == 6u, "srx_NegotiateResult_t.err_code");

typedef struct srx_FrameCheckInput {
    uint64_t seq_id;
    uint64_t expected_seq;
    uint32_t payload_len;
    uint16_t flags;
    uint8_t header_ver;
    uint8_t plane;
    uint8_t handshake;
    uint8_t pad0;
    uint16_t pad1;
    uint32_t pad2;
} srx_FrameCheckInput_t;
_Static_assert(sizeof(srx_FrameCheckInput_t) == 32u, "srx_FrameCheckInput_t size");
_Static_assert(offsetof(srx_FrameCheckInput_t, seq_id) == 0u, "srx_FrameCheckInput_t.seq_id");
_Static_assert(offsetof(srx_FrameCheckInput_t, expected_seq) == 8u, "srx_FrameCheckInput_t.expected_seq");
_Static_assert(offsetof(srx_FrameCheckInput_t, payload_len) == 16u, "srx_FrameCheckInput_t.payload_len");
_Static_assert(offsetof(srx_FrameCheckInput_t, flags) == 20u, "srx_FrameCheckInput_t.flags");
_Static_assert(offsetof(srx_FrameCheckInput_t, header_ver) == 22u, "srx_FrameCheckInput_t.header_ver");
_Static_assert(offsetof(srx_FrameCheckInput_t, plane) == 23u, "srx_FrameCheckInput_t.plane");
_Static_assert(offsetof(srx_FrameCheckInput_t, handshake) == 24u, "srx_FrameCheckInput_t.handshake");
_Static_assert(offsetof(srx_FrameCheckInput_t, pad0) == 25u, "srx_FrameCheckInput_t.pad0");
_Static_assert(offsetof(srx_FrameCheckInput_t, pad1) == 26u, "srx_FrameCheckInput_t.pad1");
_Static_assert(offsetof(srx_FrameCheckInput_t, pad2) == 28u, "srx_FrameCheckInput_t.pad2");

typedef struct srx_ByteSpanPod {
    uint64_t start;
    uint64_t end;
    uint64_t rev;
} srx_ByteSpanPod_t;
_Static_assert(sizeof(srx_ByteSpanPod_t) == 24u, "srx_ByteSpanPod_t size");
_Static_assert(offsetof(srx_ByteSpanPod_t, start) == 0u, "srx_ByteSpanPod_t.start");
_Static_assert(offsetof(srx_ByteSpanPod_t, end) == 8u, "srx_ByteSpanPod_t.end");
_Static_assert(offsetof(srx_ByteSpanPod_t, rev) == 16u, "srx_ByteSpanPod_t.rev");

typedef struct srx_TofuCheckResult {
    uint32_t err_code;
    uint16_t next_pinned_min;
    uint8_t ok;
    uint8_t upgraded;
} srx_TofuCheckResult_t;
_Static_assert(sizeof(srx_TofuCheckResult_t) == 8u, "srx_TofuCheckResult_t size");
_Static_assert(offsetof(srx_TofuCheckResult_t, err_code) == 0u, "srx_TofuCheckResult_t.err_code");
_Static_assert(offsetof(srx_TofuCheckResult_t, next_pinned_min) == 4u, "srx_TofuCheckResult_t.next_pinned_min");
_Static_assert(offsetof(srx_TofuCheckResult_t, ok) == 6u, "srx_TofuCheckResult_t.ok");
_Static_assert(offsetof(srx_TofuCheckResult_t, upgraded) == 7u, "srx_TofuCheckResult_t.upgraded");

uint16_t sn_proto_major(void);
uint16_t sn_proto_minor(void);
uint32_t sn_proto_inline_cap(void);
uint32_t sn_proto_handshake_cap(void);
uint32_t sn_proto_max_frame_bytes(void);
uint32_t sn_proto_max_push_box_bytes(void);
uint32_t sn_proto_header_len(void);
uint8_t sn_proto_is_valid_plane(uint8_t sn_v_plane);
uint8_t sn_proto_has_reserved_flags(uint16_t sn_v_flags);
uint8_t sn_proto_has_shm_ref(uint16_t sn_v_flags);
uint8_t sn_proto_has_worker_large(uint16_t sn_v_flags);
srx_NegotiateResult_t sn_proto_negotiate_with_skew(uint16_t sn_v_local_major, uint16_t sn_v_local_minor, uint16_t sn_v_peer_min_major, uint16_t sn_v_peer_min_minor, uint16_t sn_v_peer_max_major, uint16_t sn_v_peer_max_minor, uint16_t sn_v_max_skew);
srx_NegotiateResult_t sn_proto_negotiate_local_n1(uint16_t sn_v_local_major, uint16_t sn_v_local_minor, uint16_t sn_v_peer_min_major, uint16_t sn_v_peer_min_minor, uint16_t sn_v_peer_max_major, uint16_t sn_v_peer_max_minor);
srx_NegotiateResult_t sn_proto_negotiate_compat_n4(uint16_t sn_v_local_major, uint16_t sn_v_local_minor, uint16_t sn_v_peer_min_major, uint16_t sn_v_peer_min_minor, uint16_t sn_v_peer_max_major, uint16_t sn_v_peer_max_minor);
uint64_t sn_proto_validate_frame_header(srx_FrameCheckInput_t sn_v_input);
srx_TofuCheckResult_t sn_proto_verify_and_ratchet_tofu(uint16_t sn_v_pinned_min, uint16_t sn_v_offered, uint64_t sn_v_session_caps);
srx_TofuCheckResult_t sn_proto_operator_reset_tofu(uint16_t sn_v_pinned_min, uint8_t sn_v_operator_confirmed);
uint8_t sn_proto_ext_tlv_is_rejected(uint8_t sn_v_is_known, uint8_t sn_v_flags);
uint8_t sn_proto_byte_span_is_valid(srx_ByteSpanPod_t sn_v_span);

#endif /* SRX_ABI_PROTO_H */
