/*
 * Wave 1 non-crypto srx-proto parity runner (strict ISO C11).
 * Exhaustively verifies proto.sn generated C11 against reference srx-proto semantics.
 */

#include "proto.h"

#include <stdint.h>
#include <stdio.h>

SRX_STATIC_ASSERT(SRX_ABI_VERSION == 1u, "SRX_ABI_VERSION mismatch");
SRX_STATIC_ASSERT(sizeof(srx_ProtoVersion_t) == 4u, "ProtoVersion size");
SRX_STATIC_ASSERT(sizeof(srx_NegotiateResult_t) == 8u, "NegotiateResult size");
SRX_STATIC_ASSERT(sizeof(srx_FrameCheckInput_t) == 32u, "FrameCheckInput size");
SRX_STATIC_ASSERT(sizeof(srx_ByteSpanPod_t) == 24u, "ByteSpanPod size");
SRX_STATIC_ASSERT(sizeof(srx_TofuCheckResult_t) == 8u, "TofuCheckResult size");

static int ref_negotiate(
    uint16_t local_maj,
    uint16_t local_min,
    uint16_t pmin_maj,
    uint16_t pmin_min,
    uint16_t pmax_maj,
    uint16_t pmax_min,
    uint16_t skew,
    uint16_t *out_min
) {
    uint16_t lower = (local_min > skew) ? (uint16_t)(local_min - skew) : 0u;
    uint16_t upper = ((uint16_t)(65535u - local_min) < skew) ? 65535u : (uint16_t)(local_min + skew);
    uint16_t high = 0u;
    uint16_t low = 0u;
    uint16_t chosen = 0u;
    if (pmin_maj > pmax_maj || (pmin_maj == pmax_maj && pmin_min > pmax_min)) {
        return 0;
    }
    if (pmin_maj != local_maj || pmax_maj != local_maj) {
        return 0;
    }
    high = (pmax_min < upper) ? pmax_min : upper;
    low = (pmin_min > lower) ? pmin_min : lower;
    if (low > high || high > upper) {
        return 0;
    }
    chosen = (high < local_min) ? high : local_min;
    if (chosen < pmin_min) {
        return 0;
    }
    *out_min = chosen;
    return 1;
}

static int check_constants(void) {
    if (sn_proto_major() != 1u || sn_proto_minor() != 0u) {
        fprintf(stderr, "proto version constant mismatch\n");
        return 1;
    }
    if (sn_proto_inline_cap() != 65536u
        || sn_proto_handshake_cap() != 4096u
        || sn_proto_max_frame_bytes() != 16777216u
        || sn_proto_max_push_box_bytes() != 2600u
        || sn_proto_header_len() != 28u) {
        fprintf(stderr, "proto size constant mismatch\n");
        return 1;
    }
    return 0;
}

static int check_planes_and_flags(void) {
    uint32_t f = 0u;
    uint32_t p = 0u;
    for (p = 0u; p < 256u; ++p) {
        uint8_t expect = (p == 1u || p == 2u || p == 3u) ? 1u : 0u;
        if (sn_proto_is_valid_plane((uint8_t)p) != expect) {
            fprintf(stderr, "plane mismatch at %u\n", p);
            return 1;
        }
    }
    for (f = 0u; f < 65536u; ++f) {
        uint16_t flags = (uint16_t)f;
        uint8_t exp_res = ((flags & (uint16_t)(~0x008Fu & 0xFFFFu)) != 0u) ? 1u : 0u;
        uint8_t exp_shm = ((flags & 0x0008u) != 0u) ? 1u : 0u;
        uint8_t exp_wlg = ((flags & 0x0080u) != 0u) ? 1u : 0u;
        if (sn_proto_has_reserved_flags(flags) != exp_res) {
            fprintf(stderr, "reserved flags mismatch at 0x%04x\n", flags);
            return 1;
        }
        if (sn_proto_has_shm_ref(flags) != exp_shm) {
            fprintf(stderr, "shm_ref flag mismatch at 0x%04x\n", flags);
            return 1;
        }
        if (sn_proto_has_worker_large(flags) != exp_wlg) {
            fprintf(stderr, "worker_large flag mismatch at 0x%04x\n", flags);
            return 1;
        }
    }
    return 0;
}

static int check_negotiate(void) {
    const struct {
        uint16_t lmaj, lmin, pmin_maj, pmin_min, pmax_maj, pmax_min;
    } cases[] = {
        {1u, 0u, 1u, 0u, 1u, 0u},
        {1u, 5u, 1u, 4u, 1u, 6u},
        {1u, 5u, 1u, 1u, 1u, 9u},
        {1u, 5u, 1u, 0u, 1u, 0u},
        {1u, 5u, 1u, 7u, 1u, 9u},
        {1u, 5u, 1u, 10u, 1u, 12u},
        {1u, 5u, 1u, 6u, 1u, 4u},
        {1u, 5u, 2u, 5u, 2u, 5u},
        {1u, 5u, 1u, 5u, 2u, 5u},
        {1u, 0u, 1u, 0u, 1u, 5u},
        {1u, 65535u, 1u, 65530u, 1u, 65535u},
        {1u, 65534u, 1u, 65535u, 1u, 65535u},
        {1u, 65530u, 1u, 65535u, 1u, 65535u},
        {1u, 2u, 1u, 0u, 1u, 1u}
    };
    size_t i = 0u;
    size_t n = sizeof(cases) / sizeof(cases[0]);
    for (i = 0u; i < n; ++i) {
        uint16_t exp1 = 0u;
        uint16_t exp4 = 0u;
        int ok1 = ref_negotiate(
            cases[i].lmaj, cases[i].lmin,
            cases[i].pmin_maj, cases[i].pmin_min,
            cases[i].pmax_maj, cases[i].pmax_min,
            1u, &exp1
        );
        int ok4 = ref_negotiate(
            cases[i].lmaj, cases[i].lmin,
            cases[i].pmin_maj, cases[i].pmin_min,
            cases[i].pmax_maj, cases[i].pmax_min,
            4u, &exp4
        );
        srx_NegotiateResult_t got1 = sn_proto_negotiate_local_n1(
            cases[i].lmaj, cases[i].lmin,
            cases[i].pmin_maj, cases[i].pmin_min,
            cases[i].pmax_maj, cases[i].pmax_min
        );
        srx_NegotiateResult_t got4 = sn_proto_negotiate_compat_n4(
            cases[i].lmaj, cases[i].lmin,
            cases[i].pmin_maj, cases[i].pmin_min,
            cases[i].pmax_maj, cases[i].pmax_min
        );
        if ((int)got1.ok != ok1 || (ok1 && (got1.minor != exp1 || got1.err_code != SRX_PROTOSTATUS_PROTOOK))
            || (!ok1 && got1.err_code != SRX_PROTOSTATUS_ERRVERSIONMISMATCH)) {
            fprintf(stderr, "negotiate_n1 mismatch at case %lu\n", (unsigned long)i);
            return 1;
        }
        if ((int)got4.ok != ok4 || (ok4 && (got4.minor != exp4 || got4.err_code != SRX_PROTOSTATUS_PROTOOK))
            || (!ok4 && got4.err_code != SRX_PROTOSTATUS_ERRVERSIONMISMATCH)) {
            fprintf(stderr, "negotiate_n4 mismatch at case %lu\n", (unsigned long)i);
            return 1;
        }
    }
    return 0;
}

static int check_frame_headers(void) {
    srx_FrameCheckInput_t in = {0u, 0u, 128u, 0u, 1u, SRX_WIREPLANE_PLANECLIENT, 0u, 0u, 0u, 0u};

    if (sn_proto_validate_frame_header(in) != SRX_PROTOSTATUS_PROTOOK) {
        fprintf(stderr, "valid frame rejected\n"); return 1;
    }

    in.header_ver = 2u;
    if (sn_proto_validate_frame_header(in) != SRX_PROTOSTATUS_ERRUNSUPPORTEDHEADERVERSION) {
        fprintf(stderr, "bad header_ver missed\n"); return 1;
    }
    in.header_ver = 1u;

    in.plane = 9u;
    if (sn_proto_validate_frame_header(in) != SRX_PROTOSTATUS_ERRINVALIDPLANE) {
        fprintf(stderr, "bad plane missed\n"); return 1;
    }
    in.plane = SRX_WIREPLANE_PLANECLIENT;

    in.flags = 0x0010u;
    if (sn_proto_validate_frame_header(in) != SRX_PROTOSTATUS_ERRRESERVEDFLAGSSET) {
        fprintf(stderr, "reserved flag missed\n"); return 1;
    }

    in.flags = 0x0080u;
    in.handshake = 1u;
    if (sn_proto_validate_frame_header(in) != SRX_PROTOSTATUS_ERRRESERVEDFLAGSSET) {
        fprintf(stderr, "worker_large on handshake missed\n"); return 1;
    }

    in.handshake = 0u;
    in.plane = SRX_WIREPLANE_PLANECLIENT;
    if (sn_proto_validate_frame_header(in) != SRX_PROTOSTATUS_ERRPLANEMISMATCH) {
        fprintf(stderr, "worker_large plane mismatch missed\n"); return 1;
    }

    in.plane = SRX_WIREPLANE_PLANEWORKER;
    in.payload_len = 131072u;
    if (sn_proto_validate_frame_header(in) != SRX_PROTOSTATUS_PROTOOK) {
        fprintf(stderr, "worker_large valid bypassed failed\n"); return 1;
    }

    in.flags = 0u;
    if (sn_proto_validate_frame_header(in) != SRX_PROTOSTATUS_ERRINLINECAPEXCEEDED) {
        fprintf(stderr, "inline cap exceeded missed\n"); return 1;
    }

    in.flags = 0x0008u; /* SHM_REF */
    if (sn_proto_validate_frame_header(in) != SRX_PROTOSTATUS_PROTOOK) {
        fprintf(stderr, "shm_ref valid bypass failed\n"); return 1;
    }

    in.payload_len = 16777217u;
    if (sn_proto_validate_frame_header(in) != SRX_PROTOSTATUS_ERRFRAMETOOLARGE) {
        fprintf(stderr, "max frame cap missed\n"); return 1;
    }

    in.flags = 0u;
    in.handshake = 1u;
    in.payload_len = 4097u;
    if (sn_proto_validate_frame_header(in) != SRX_PROTOSTATUS_ERRFRAMETOOLARGE) {
        fprintf(stderr, "handshake frame cap missed\n"); return 1;
    }

    in.payload_len = 128u;
    in.seq_id = 3u;
    in.expected_seq = 2u;
    if (sn_proto_validate_frame_header(in) != SRX_PROTOSTATUS_ERRSEQUENCEVIOLATION) {
        fprintf(stderr, "seq violation missed\n"); return 1;
    }
    return 0;
}

static int check_tofu_tlv_and_spans(void) {
    const uint64_t cap_v2 = UINT64_C(1) << 17u;
    srx_TofuCheckResult_t r;
    uint32_t f = 0u;
    srx_ByteSpanPod_t sp;

    /* V1 -> V1 stays V1. */
    r = sn_proto_verify_and_ratchet_tofu(1u, 1u, 0u);
    if (!r.ok || r.next_pinned_min != 1u || r.upgraded) {
        fprintf(stderr, "tofu v1->v1 failed\n"); return 1;
    }

    /* V1 -> V2 without cap fails closed. */
    r = sn_proto_verify_and_ratchet_tofu(1u, 2u, 0u);
    if (r.ok || r.err_code != SRX_PROTOSTATUS_ERRPEERAUTHFAILED) {
        fprintf(stderr, "tofu v2 without cap failed\n"); return 1;
    }

    /* V1 -> V2 with cap ratchets to 2 (also with high bits set in session_caps). */
    r = sn_proto_verify_and_ratchet_tofu(1u, 2u, UINT64_C(0xFFFFFFFF00000000) | cap_v2);
    if (!r.ok || r.next_pinned_min != 2u || !r.upgraded) {
        fprintf(stderr, "tofu v1->v2 ratchet failed\n"); return 1;
    }

    /* V2 -> V1 downgrade replay rejected (G17.5). */
    r = sn_proto_verify_and_ratchet_tofu(2u, 1u, cap_v2);
    if (r.ok || r.err_code != SRX_PROTOSTATUS_ERRENVELOPEDOWNGRADE || r.next_pinned_min != 2u) {
        fprintf(stderr, "tofu v2->v1 downgrade missed\n"); return 1;
    }

    /* Offered version 0 rejected. */
    r = sn_proto_verify_and_ratchet_tofu(1u, 0u, cap_v2);
    if (r.ok || r.err_code != SRX_PROTOSTATUS_ERRENVELOPEDOWNGRADE) {
        fprintf(stderr, "tofu v0 missed\n"); return 1;
    }

    /* Operator reset requires explicit confirmation. */
    r = sn_proto_operator_reset_tofu(2u, 0u);
    if (r.ok || r.err_code != SRX_PROTOSTATUS_ERRENVELOPEDOWNGRADE || r.next_pinned_min != 2u) {
        fprintf(stderr, "tofu unconfirmed reset missed\n"); return 1;
    }
    r = sn_proto_operator_reset_tofu(2u, 1u);
    if (!r.ok || r.next_pinned_min != 1u) {
        fprintf(stderr, "tofu confirmed reset failed\n"); return 1;
    }

    /* Exhaustive EXT_TLV_MUST_UNDERSTAND check (256 * 2). */
    for (f = 0u; f < 256u; ++f) {
        uint8_t exp_unknown = ((f & 1u) != 0u) ? 1u : 0u;
        if (sn_proto_ext_tlv_is_rejected(1u, (uint8_t)f) != 0u
            || sn_proto_ext_tlv_is_rejected(0u, (uint8_t)f) != exp_unknown) {
            fprintf(stderr, "ext_tlv mismatch at %u\n", f); return 1;
        }
    }

    /* ByteSpanPod boundary checks. */
    sp.start = 0u; sp.end = 0u; sp.rev = 1u;
    if (!sn_proto_byte_span_is_valid(sp)) { fprintf(stderr, "span 0..0 failed\n"); return 1; }
    sp.start = 10u; sp.end = 20u;
    if (!sn_proto_byte_span_is_valid(sp)) { fprintf(stderr, "span 10..20 failed\n"); return 1; }
    sp.start = 20u; sp.end = 10u;
    if (sn_proto_byte_span_is_valid(sp)) { fprintf(stderr, "span 20..10 should fail\n"); return 1; }
    sp.start = UINT64_MAX; sp.end = UINT64_MAX;
    if (!sn_proto_byte_span_is_valid(sp)) { fprintf(stderr, "span max..max failed\n"); return 1; }
    return 0;
}

int main(void) {
    if (check_constants() != 0
        || check_planes_and_flags() != 0
        || check_negotiate() != 0
        || check_frame_headers() != 0
        || check_tofu_tlv_and_spans() != 0) {
        return 1;
    }
    printf("wave1 proto parity ok: flags=65536 planes=256 tlv=512 negotiate+frame+tofu+span verified\n");
    return 0;
}
