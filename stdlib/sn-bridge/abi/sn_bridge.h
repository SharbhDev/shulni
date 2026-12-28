#ifndef SRX_ABI_SN_BRIDGE_H
#define SRX_ABI_SN_BRIDGE_H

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

enum srx_sn_base__math__TrapKind {
    SRX_SN_BASE__MATH__TRAPKIND_SN_BASE__MATH__ADDOVERFLOW = 0u,
    SRX_SN_BASE__MATH__TRAPKIND_SN_BASE__MATH__SUBUNDERFLOW = 1u,
    SRX_SN_BASE__MATH__TRAPKIND_SN_BASE__MATH__MULOVERFLOW = 2u,
    SRX_SN_BASE__MATH__TRAPKIND_SN_BASE__MATH__DIVBYZERO = 3u,
    SRX_SN_BASE__MATH__TRAPKIND_SN_BASE__MATH__DIVOVERFLOW = 4u
};

enum srx_schema__BridgeCrate {
    SRX_SCHEMA__BRIDGECRATE_SCHEMA__ROPEY = 0u,
    SRX_SCHEMA__BRIDGECRATE_SCHEMA__TREESITTER = 1u,
    SRX_SCHEMA__BRIDGECRATE_SCHEMA__CEDARPOLICY = 2u,
    SRX_SCHEMA__BRIDGECRATE_SCHEMA__STORAGEDOC = 3u,
    SRX_SCHEMA__BRIDGECRATE_SCHEMA__TRANSPORTSTREAM = 4u
};

enum srx_schema__AdeTrack {
    SRX_SCHEMA__ADETRACK_SCHEMA__TRACKA = 0u,
    SRX_SCHEMA__ADETRACK_SCHEMA__TRACKB = 1u
};

enum srx_schema__AdeCrate {
    SRX_SCHEMA__ADECRATE_SCHEMA__SRXD = 0u,
    SRX_SCHEMA__ADECRATE_SCHEMA__SRXPTY = 1u,
    SRX_SCHEMA__ADECRATE_SCHEMA__SRXEDITOR = 2u,
    SRX_SCHEMA__ADECRATE_SCHEMA__SRXKIT = 3u,
    SRX_SCHEMA__ADECRATE_SCHEMA__SRXAGENT = 4u,
    SRX_SCHEMA__ADECRATE_SCHEMA__SRXVCS = 5u,
    SRX_SCHEMA__ADECRATE_SCHEMA__SRXLINT = 6u
};

enum srx_schema__BackendRoute {
    SRX_SCHEMA__BACKENDROUTE_SCHEMA__RUST = 0u,
    SRX_SCHEMA__BACKENDROUTE_SCHEMA__SHULNI = 1u
};

enum srx_schema__RouteError {
    SRX_SCHEMA__ROUTEERROR_SCHEMA__TRACKAFROZEN = 0u,
    SRX_SCHEMA__ROUTEERROR_SCHEMA__INVALIDROUTE = 1u
};

enum srx_schema__PodTy {
    SRX_SCHEMA__PODTY_SCHEMA__U8 = 0u,
    SRX_SCHEMA__PODTY_SCHEMA__U16 = 1u,
    SRX_SCHEMA__PODTY_SCHEMA__U32 = 2u,
    SRX_SCHEMA__PODTY_SCHEMA__U64 = 3u,
    SRX_SCHEMA__PODTY_SCHEMA__I32 = 4u,
    SRX_SCHEMA__PODTY_SCHEMA__I64 = 5u,
    SRX_SCHEMA__PODTY_SCHEMA__BOOL = 6u,
    SRX_SCHEMA__PODTY_SCHEMA__HANDLEU64 = 7u,
    SRX_SCHEMA__PODTY_SCHEMA__ARENASLICE = 8u
};

enum srx_schema__SchemaError {
    SRX_SCHEMA__SCHEMAERROR_SCHEMA__INVALIDALIGN = 0u,
    SRX_SCHEMA__SCHEMAERROR_SCHEMA__OVERFLOW = 1u,
    SRX_SCHEMA__SCHEMAERROR_SCHEMA__TOOMANYFIELDS = 2u
};

enum srx_schema__BridgeStatus {
    SRX_SCHEMA__BRIDGESTATUS_SCHEMA__STATUSOK = 0u,
    SRX_SCHEMA__BRIDGESTATUS_SCHEMA__ABIMISMATCH = 1u,
    SRX_SCHEMA__BRIDGESTATUS_SCHEMA__INVALIDHANDLE = 2u,
    SRX_SCHEMA__BRIDGESTATUS_SCHEMA__STALEGENERATION = 3u,
    SRX_SCHEMA__BRIDGESTATUS_SCHEMA__BATCHTOOLARGE = 4u,
    SRX_SCHEMA__BRIDGESTATUS_SCHEMA__POOLEXHAUSTED = 5u,
    SRX_SCHEMA__BRIDGESTATUS_SCHEMA__SECRETDENIED = 6u,
    SRX_SCHEMA__BRIDGESTATUS_SCHEMA__SCHEMAUNSUPPORTED = 7u,
    SRX_SCHEMA__BRIDGESTATUS_SCHEMA__INVALIDROUTE = 8u,
    SRX_SCHEMA__BRIDGESTATUS_SCHEMA__PANICCAUGHT = 9u
};

enum srx_schema__SeamLintViolation {
    SRX_SCHEMA__SEAMLINTVIOLATION_SCHEMA__LINTOK = 0u,
    SRX_SCHEMA__SEAMLINTVIOLATION_SCHEMA__ABIVERSIONMISMATCH = 1u,
    SRX_SCHEMA__SEAMLINTVIOLATION_SCHEMA__UNBATCHEDOP = 2u,
    SRX_SCHEMA__SEAMLINTVIOLATION_SCHEMA__UNKNOWNEFFECT = 3u,
    SRX_SCHEMA__SEAMLINTVIOLATION_SCHEMA__PROHIBITEDOPPATTERN = 4u,
    SRX_SCHEMA__SEAMLINTVIOLATION_SCHEMA__FORBIDDENSECRETCOPY = 5u,
    SRX_SCHEMA__SEAMLINTVIOLATION_SCHEMA__RAWPOINTERACROSSSEAM = 6u
};

enum srx_sn_base__slice__SliceError {
    SRX_SN_BASE__SLICE__SLICEERROR_SN_BASE__SLICE__OUTOFMEMORY = 0u,
    SRX_SN_BASE__SLICE__SLICEERROR_SN_BASE__SLICE__WRONGARENA = 1u,
    SRX_SN_BASE__SLICE__SLICEERROR_SN_BASE__SLICE__OUTOFBOUNDS = 2u,
    SRX_SN_BASE__SLICE__SLICEERROR_SN_BASE__SLICE__SIZEOVERFLOW = 3u
};

enum srx_sn_base__inline_buf__CapacityError {
    SRX_SN_BASE__INLINE_BUF__CAPACITYERROR_SN_BASE__INLINE_BUF__FULL = 0u,
    SRX_SN_BASE__INLINE_BUF__CAPACITYERROR_SN_BASE__INLINE_BUF__OUTOFBOUNDS = 1u,
    SRX_SN_BASE__INLINE_BUF__CAPACITYERROR_SN_BASE__INLINE_BUF__INVALIDUTF8 = 2u
};

enum srx_codegen__SeamId {
    SRX_CODEGEN__SEAMID_CODEGEN__ROPEYBUF = 0u,
    SRX_CODEGEN__SEAMID_CODEGEN__TREESITTERPARSE = 1u,
    SRX_CODEGEN__SEAMID_CODEGEN__CEDARAUTHZ = 2u,
    SRX_CODEGEN__SEAMID_CODEGEN__STORAGETX = 3u,
    SRX_CODEGEN__SEAMID_CODEGEN__TRANSPORTSTREAM = 4u
};

enum srx_codegen__CodegenError {
    SRX_CODEGEN__CODEGENERROR_CODEGEN__EMPTYIDENT = 0u,
    SRX_CODEGEN__CODEGENERROR_CODEGEN__INVALIDCHAR = 1u,
    SRX_CODEGEN__CODEGENERROR_CODEGEN__ABIMISMATCH = 2u,
    SRX_CODEGEN__CODEGENERROR_CODEGEN__BUFFERFULL = 3u
};

enum srx_sn_base__crypto__CryptoSuite {
    SRX_SN_BASE__CRYPTO__CRYPTOSUITE_SN_BASE__CRYPTO__X25519MLKEM768 = 0u,
    SRX_SN_BASE__CRYPTO__CRYPTOSUITE_SN_BASE__CRYPTO__XWING = 1u,
    SRX_SN_BASE__CRYPTO__CRYPTOSUITE_SN_BASE__CRYPTO__MLDSA65ED25519SHA512 = 2u,
    SRX_SN_BASE__CRYPTO__CRYPTOSUITE_SN_BASE__CRYPTO__SLHDSAVERIFYONLY = 3u,
    SRX_SN_BASE__CRYPTO__CRYPTOSUITE_SN_BASE__CRYPTO__XCHACHA20POLY1305 = 4u,
    SRX_SN_BASE__CRYPTO__CRYPTOSUITE_SN_BASE__CRYPTO__AES256GCMSIVHOSTONLY = 5u
};

enum srx_sn_base__crypto__TargetProfile {
    SRX_SN_BASE__CRYPTO__TARGETPROFILE_SN_BASE__CRYPTO__HOST = 0u,
    SRX_SN_BASE__CRYPTO__TARGETPROFILE_SN_BASE__CRYPTO__MCURP2350 = 1u
};

enum srx_sn_base__crypto__CryptoError {
    SRX_SN_BASE__CRYPTO__CRYPTOERROR_SN_BASE__CRYPTO__INVALIDDOMAINTAG = 0u,
    SRX_SN_BASE__CRYPTO__CRYPTOERROR_SN_BASE__CRYPTO__BUFFERTOOSMALL = 1u,
    SRX_SN_BASE__CRYPTO__CRYPTOERROR_SN_BASE__CRYPTO__VERIFICATIONFAILED = 2u,
    SRX_SN_BASE__CRYPTO__CRYPTOERROR_SN_BASE__CRYPTO__ENTROPYFAULT = 3u,
    SRX_SN_BASE__CRYPTO__CRYPTOERROR_SN_BASE__CRYPTO__VAULTEXHAUSTED = 4u,
    SRX_SN_BASE__CRYPTO__CRYPTOERROR_SN_BASE__CRYPTO__MCUSUITEFORBIDDEN = 5u,
    SRX_SN_BASE__CRYPTO__CRYPTOERROR_SN_BASE__CRYPTO__DOWNGRADEREJECTED = 6u,
    SRX_SN_BASE__CRYPTO__CRYPTOERROR_SN_BASE__CRYPTO__INVALIDHANDLE = 7u,
    SRX_SN_BASE__CRYPTO__CRYPTOERROR_SN_BASE__CRYPTO__INVALIDENVELOPEVERSION = 8u
};

enum srx_pqc_mtu__MtuError {
    SRX_PQC_MTU__MTUERROR_PQC_MTU__MTUTOOSMALL = 0u,
    SRX_PQC_MTU__MTUERROR_PQC_MTU__EMPTYRECORD = 1u,
    SRX_PQC_MTU__MTUERROR_PQC_MTU__RECORDTOOLARGE = 2u,
    SRX_PQC_MTU__MTUERROR_PQC_MTU__TOOMANYSEGMENTS = 3u,
    SRX_PQC_MTU__MTUERROR_PQC_MTU__SEGMENTOVERFLOW = 4u,
    SRX_PQC_MTU__MTUERROR_PQC_MTU__INVALIDSHARELENGTH = 5u,
    SRX_PQC_MTU__MTUERROR_PQC_MTU__ALLZEROSHARE = 6u
};

typedef struct srx_codegen__SeamDescriptor {
    uint64_t crate_kind;
    uint32_t struct_count;
    uint32_t op_count;
    uint32_t primary_struct_size;
    uint32_t primary_struct_align;
    uint32_t abi_version;
} srx_codegen__SeamDescriptor_t;
SRX_STATIC_ASSERT(sizeof(srx_codegen__SeamDescriptor_t) == 32u, "srx_codegen__SeamDescriptor_t size");
SRX_STATIC_ASSERT(offsetof(srx_codegen__SeamDescriptor_t, crate_kind) == 0u, "srx_codegen__SeamDescriptor_t.crate_kind");
SRX_STATIC_ASSERT(offsetof(srx_codegen__SeamDescriptor_t, struct_count) == 8u, "srx_codegen__SeamDescriptor_t.struct_count");
SRX_STATIC_ASSERT(offsetof(srx_codegen__SeamDescriptor_t, op_count) == 12u, "srx_codegen__SeamDescriptor_t.op_count");
SRX_STATIC_ASSERT(offsetof(srx_codegen__SeamDescriptor_t, primary_struct_size) == 16u, "srx_codegen__SeamDescriptor_t.primary_struct_size");
SRX_STATIC_ASSERT(offsetof(srx_codegen__SeamDescriptor_t, primary_struct_align) == 20u, "srx_codegen__SeamDescriptor_t.primary_struct_align");
SRX_STATIC_ASSERT(offsetof(srx_codegen__SeamDescriptor_t, abi_version) == 24u, "srx_codegen__SeamDescriptor_t.abi_version");

typedef struct srx_pqc_mtu__MtuReassembler {
    uint32_t expected_total;
    uint32_t received_bytes;
    uint32_t segment_count;
    uint32_t max_payload;
} srx_pqc_mtu__MtuReassembler_t;
SRX_STATIC_ASSERT(sizeof(srx_pqc_mtu__MtuReassembler_t) == 16u, "srx_pqc_mtu__MtuReassembler_t size");
SRX_STATIC_ASSERT(offsetof(srx_pqc_mtu__MtuReassembler_t, expected_total) == 0u, "srx_pqc_mtu__MtuReassembler_t.expected_total");
SRX_STATIC_ASSERT(offsetof(srx_pqc_mtu__MtuReassembler_t, received_bytes) == 4u, "srx_pqc_mtu__MtuReassembler_t.received_bytes");
SRX_STATIC_ASSERT(offsetof(srx_pqc_mtu__MtuReassembler_t, segment_count) == 8u, "srx_pqc_mtu__MtuReassembler_t.segment_count");
SRX_STATIC_ASSERT(offsetof(srx_pqc_mtu__MtuReassembler_t, max_payload) == 12u, "srx_pqc_mtu__MtuReassembler_t.max_payload");

typedef struct srx_schema__LayoutBuilder {
    uint32_t offset;
    uint32_t max_align;
    uint32_t field_count;
} srx_schema__LayoutBuilder_t;
SRX_STATIC_ASSERT(sizeof(srx_schema__LayoutBuilder_t) == 12u, "srx_schema__LayoutBuilder_t size");
SRX_STATIC_ASSERT(offsetof(srx_schema__LayoutBuilder_t, offset) == 0u, "srx_schema__LayoutBuilder_t.offset");
SRX_STATIC_ASSERT(offsetof(srx_schema__LayoutBuilder_t, max_align) == 4u, "srx_schema__LayoutBuilder_t.max_align");
SRX_STATIC_ASSERT(offsetof(srx_schema__LayoutBuilder_t, field_count) == 8u, "srx_schema__LayoutBuilder_t.field_count");

typedef struct srx_schema__SeamOpMetrics {
    uint32_t abi_version;
    uint8_t is_batched;
    uint32_t effect_count;
    uint8_t has_unknown_effect;
    uint8_t has_prohibited_name;
    uint8_t copies_secret;
    uint8_t uses_raw_ptr;
} srx_schema__SeamOpMetrics_t;
SRX_STATIC_ASSERT(sizeof(srx_schema__SeamOpMetrics_t) == 16u, "srx_schema__SeamOpMetrics_t size");
SRX_STATIC_ASSERT(offsetof(srx_schema__SeamOpMetrics_t, abi_version) == 0u, "srx_schema__SeamOpMetrics_t.abi_version");
SRX_STATIC_ASSERT(offsetof(srx_schema__SeamOpMetrics_t, is_batched) == 4u, "srx_schema__SeamOpMetrics_t.is_batched");
SRX_STATIC_ASSERT(offsetof(srx_schema__SeamOpMetrics_t, effect_count) == 8u, "srx_schema__SeamOpMetrics_t.effect_count");
SRX_STATIC_ASSERT(offsetof(srx_schema__SeamOpMetrics_t, has_unknown_effect) == 12u, "srx_schema__SeamOpMetrics_t.has_unknown_effect");
SRX_STATIC_ASSERT(offsetof(srx_schema__SeamOpMetrics_t, has_prohibited_name) == 13u, "srx_schema__SeamOpMetrics_t.has_prohibited_name");
SRX_STATIC_ASSERT(offsetof(srx_schema__SeamOpMetrics_t, copies_secret) == 14u, "srx_schema__SeamOpMetrics_t.copies_secret");
SRX_STATIC_ASSERT(offsetof(srx_schema__SeamOpMetrics_t, uses_raw_ptr) == 15u, "srx_schema__SeamOpMetrics_t.uses_raw_ptr");

typedef struct srx_schema__StructLayout {
    uint32_t size;
    uint32_t align;
    uint32_t field_count;
} srx_schema__StructLayout_t;
SRX_STATIC_ASSERT(sizeof(srx_schema__StructLayout_t) == 12u, "srx_schema__StructLayout_t size");
SRX_STATIC_ASSERT(offsetof(srx_schema__StructLayout_t, size) == 0u, "srx_schema__StructLayout_t.size");
SRX_STATIC_ASSERT(offsetof(srx_schema__StructLayout_t, align) == 4u, "srx_schema__StructLayout_t.align");
SRX_STATIC_ASSERT(offsetof(srx_schema__StructLayout_t, field_count) == 8u, "srx_schema__StructLayout_t.field_count");

typedef struct srx_arr_u8_4 {
    uint8_t data[4u];
} srx_arr_u8_4_t;
SRX_STATIC_ASSERT(sizeof(srx_arr_u8_4_t) == 4u, "srx_arr_u8_4_t size");

typedef struct srx_sn_base__crypto__PqcEnvelopeHeader {
    srx_arr_u8_4_t magic;
    uint16_t version;
    uint16_t suite_id;
    uint64_t key_id;
    uint32_t aad_len;
    uint32_t ct_len;
} srx_sn_base__crypto__PqcEnvelopeHeader_t;
SRX_STATIC_ASSERT(sizeof(srx_sn_base__crypto__PqcEnvelopeHeader_t) == 24u, "srx_sn_base__crypto__PqcEnvelopeHeader_t size");
SRX_STATIC_ASSERT(offsetof(srx_sn_base__crypto__PqcEnvelopeHeader_t, magic) == 0u, "srx_sn_base__crypto__PqcEnvelopeHeader_t.magic");
SRX_STATIC_ASSERT(offsetof(srx_sn_base__crypto__PqcEnvelopeHeader_t, version) == 4u, "srx_sn_base__crypto__PqcEnvelopeHeader_t.version");
SRX_STATIC_ASSERT(offsetof(srx_sn_base__crypto__PqcEnvelopeHeader_t, suite_id) == 6u, "srx_sn_base__crypto__PqcEnvelopeHeader_t.suite_id");
SRX_STATIC_ASSERT(offsetof(srx_sn_base__crypto__PqcEnvelopeHeader_t, key_id) == 8u, "srx_sn_base__crypto__PqcEnvelopeHeader_t.key_id");
SRX_STATIC_ASSERT(offsetof(srx_sn_base__crypto__PqcEnvelopeHeader_t, aad_len) == 16u, "srx_sn_base__crypto__PqcEnvelopeHeader_t.aad_len");
SRX_STATIC_ASSERT(offsetof(srx_sn_base__crypto__PqcEnvelopeHeader_t, ct_len) == 20u, "srx_sn_base__crypto__PqcEnvelopeHeader_t.ct_len");

typedef struct srx_arr_u8_6 {
    uint8_t data[6u];
} srx_arr_u8_6_t;
SRX_STATIC_ASSERT(sizeof(srx_arr_u8_6_t) == 6u, "srx_arr_u8_6_t size");

typedef struct srx_arr_u8_2 {
    uint8_t data[2u];
} srx_arr_u8_2_t;
SRX_STATIC_ASSERT(sizeof(srx_arr_u8_2_t) == 2u, "srx_arr_u8_2_t size");

typedef struct srx_sn_base__crypto__PqcSuiteMeta {
    uint32_t abi_version;
    uint32_t client_share_bytes;
    uint32_t server_share_bytes;
    uint32_t xwing_label_len;
    srx_arr_u8_6_t xwing_label;
    srx_arr_u8_2_t reserved;
} srx_sn_base__crypto__PqcSuiteMeta_t;
SRX_STATIC_ASSERT(sizeof(srx_sn_base__crypto__PqcSuiteMeta_t) == 24u, "srx_sn_base__crypto__PqcSuiteMeta_t size");
SRX_STATIC_ASSERT(offsetof(srx_sn_base__crypto__PqcSuiteMeta_t, abi_version) == 0u, "srx_sn_base__crypto__PqcSuiteMeta_t.abi_version");
SRX_STATIC_ASSERT(offsetof(srx_sn_base__crypto__PqcSuiteMeta_t, client_share_bytes) == 4u, "srx_sn_base__crypto__PqcSuiteMeta_t.client_share_bytes");
SRX_STATIC_ASSERT(offsetof(srx_sn_base__crypto__PqcSuiteMeta_t, server_share_bytes) == 8u, "srx_sn_base__crypto__PqcSuiteMeta_t.server_share_bytes");
SRX_STATIC_ASSERT(offsetof(srx_sn_base__crypto__PqcSuiteMeta_t, xwing_label_len) == 12u, "srx_sn_base__crypto__PqcSuiteMeta_t.xwing_label_len");
SRX_STATIC_ASSERT(offsetof(srx_sn_base__crypto__PqcSuiteMeta_t, xwing_label) == 16u, "srx_sn_base__crypto__PqcSuiteMeta_t.xwing_label");
SRX_STATIC_ASSERT(offsetof(srx_sn_base__crypto__PqcSuiteMeta_t, reserved) == 22u, "srx_sn_base__crypto__PqcSuiteMeta_t.reserved");

typedef struct srx_sn_base__crypto__PqcVersionFloor {
    uint16_t min_version;
} srx_sn_base__crypto__PqcVersionFloor_t;
SRX_STATIC_ASSERT(sizeof(srx_sn_base__crypto__PqcVersionFloor_t) == 2u, "srx_sn_base__crypto__PqcVersionFloor_t size");
SRX_STATIC_ASSERT(offsetof(srx_sn_base__crypto__PqcVersionFloor_t, min_version) == 0u, "srx_sn_base__crypto__PqcVersionFloor_t.min_version");

typedef struct srx_arr_u8_64 {
    uint8_t data[64u];
} srx_arr_u8_64_t;
SRX_STATIC_ASSERT(sizeof(srx_arr_u8_64_t) == 64u, "srx_arr_u8_64_t size");

typedef struct srx_sn_base__inline_buf__InlineBuf__u8__64 {
    uint32_t len;
    srx_arr_u8_64_t data;
} srx_sn_base__inline_buf__InlineBuf__u8__64_t;
SRX_STATIC_ASSERT(sizeof(srx_sn_base__inline_buf__InlineBuf__u8__64_t) == 68u, "srx_sn_base__inline_buf__InlineBuf__u8__64_t size");
SRX_STATIC_ASSERT(offsetof(srx_sn_base__inline_buf__InlineBuf__u8__64_t, len) == 0u, "srx_sn_base__inline_buf__InlineBuf__u8__64_t.len");
SRX_STATIC_ASSERT(offsetof(srx_sn_base__inline_buf__InlineBuf__u8__64_t, data) == 4u, "srx_sn_base__inline_buf__InlineBuf__u8__64_t.data");

typedef struct srx_sn_base__slice__ArenaSlice {
    uint32_t arena_id;
    uint32_t offset;
    uint32_t len;
    uint32_t reserved;
} srx_sn_base__slice__ArenaSlice_t;
SRX_STATIC_ASSERT(sizeof(srx_sn_base__slice__ArenaSlice_t) == 16u, "srx_sn_base__slice__ArenaSlice_t size");
SRX_STATIC_ASSERT(offsetof(srx_sn_base__slice__ArenaSlice_t, arena_id) == 0u, "srx_sn_base__slice__ArenaSlice_t.arena_id");
SRX_STATIC_ASSERT(offsetof(srx_sn_base__slice__ArenaSlice_t, offset) == 4u, "srx_sn_base__slice__ArenaSlice_t.offset");
SRX_STATIC_ASSERT(offsetof(srx_sn_base__slice__ArenaSlice_t, len) == 8u, "srx_sn_base__slice__ArenaSlice_t.len");
SRX_STATIC_ASSERT(offsetof(srx_sn_base__slice__ArenaSlice_t, reserved) == 12u, "srx_sn_base__slice__ArenaSlice_t.reserved");

typedef struct srx_arr_u8_256 {
    uint8_t data[256u];
} srx_arr_u8_256_t;
SRX_STATIC_ASSERT(sizeof(srx_arr_u8_256_t) == 256u, "srx_arr_u8_256_t size");

typedef struct srx_sn_base__slice__FrameArena256 {
    uint32_t arena_id;
    uint32_t cursor;
    srx_arr_u8_256_t buf;
} srx_sn_base__slice__FrameArena256_t;
SRX_STATIC_ASSERT(sizeof(srx_sn_base__slice__FrameArena256_t) == 264u, "srx_sn_base__slice__FrameArena256_t size");
SRX_STATIC_ASSERT(offsetof(srx_sn_base__slice__FrameArena256_t, arena_id) == 0u, "srx_sn_base__slice__FrameArena256_t.arena_id");
SRX_STATIC_ASSERT(offsetof(srx_sn_base__slice__FrameArena256_t, cursor) == 4u, "srx_sn_base__slice__FrameArena256_t.cursor");
SRX_STATIC_ASSERT(offsetof(srx_sn_base__slice__FrameArena256_t, buf) == 8u, "srx_sn_base__slice__FrameArena256_t.buf");

typedef struct srx_res_u64_sn_base__math__TrapKind {
    uint8_t is_ok;
    union {
        uint64_t ok;
        uint64_t err;
    } data;
} srx_res_u64_sn_base__math__TrapKind_t;
SRX_STATIC_ASSERT(sizeof(srx_res_u64_sn_base__math__TrapKind_t) == 16u, "srx_res_u64_sn_base__math__TrapKind_t size");

srx_res_u64_sn_base__math__TrapKind_t sn_sn_base__math__trap_add_u64(uint64_t sn_v_a, uint64_t sn_v_b);
srx_res_u64_sn_base__math__TrapKind_t sn_sn_base__math__trap_sub_u64(uint64_t sn_v_a, uint64_t sn_v_b);
srx_res_u64_sn_base__math__TrapKind_t sn_sn_base__math__trap_mul_u64(uint64_t sn_v_a, uint64_t sn_v_b);
srx_res_u64_sn_base__math__TrapKind_t sn_sn_base__math__trap_div_u64(uint64_t sn_v_a, uint64_t sn_v_b);
srx_res_u64_sn_base__math__TrapKind_t sn_sn_base__math__trap_rem_u64(uint64_t sn_v_a, uint64_t sn_v_b);
uint64_t sn_sn_base__math__wrap_add_u64(uint64_t sn_v_a, uint64_t sn_v_b);
uint64_t sn_sn_base__math__wrap_sub_u64(uint64_t sn_v_a, uint64_t sn_v_b);
uint64_t sn_sn_base__math__wrap_mul_u64(uint64_t sn_v_a, uint64_t sn_v_b);
uint32_t sn_sn_base__math__saturating_add_u32(uint32_t sn_v_a, uint32_t sn_v_b);
uint32_t sn_sn_base__math__saturating_sub_u32(uint32_t sn_v_a, uint32_t sn_v_b);
uint32_t sn_schema__bridge_crate_id(uint64_t sn_v_c);
uint64_t sn_schema__ade_crate_track(uint64_t sn_v_c);
typedef struct srx_res_schema__BackendRoute_schema__RouteError {
    uint8_t is_ok;
    union {
        uint64_t ok;
        uint64_t err;
    } data;
} srx_res_schema__BackendRoute_schema__RouteError_t;
SRX_STATIC_ASSERT(sizeof(srx_res_schema__BackendRoute_schema__RouteError_t) == 16u, "srx_res_schema__BackendRoute_schema__RouteError_t size");

srx_res_schema__BackendRoute_schema__RouteError_t sn_schema__resolve_ade_route(uint64_t sn_v_c, uint64_t sn_v_requested);
uint32_t sn_schema__pod_ty_size(uint64_t sn_v_ty);
uint32_t sn_schema__pod_ty_align(uint64_t sn_v_ty);
typedef struct srx_res_u32_schema__SchemaError {
    uint8_t is_ok;
    union {
        uint32_t ok;
        uint64_t err;
    } data;
} srx_res_u32_schema__SchemaError_t;
SRX_STATIC_ASSERT(sizeof(srx_res_u32_schema__SchemaError_t) == 16u, "srx_res_u32_schema__SchemaError_t size");

srx_res_u32_schema__SchemaError_t sn_schema__align_up_u32(uint32_t sn_v_val, uint32_t sn_v_align);
srx_schema__LayoutBuilder_t sn_schema__layout_new(void);
srx_res_u32_schema__SchemaError_t sn_schema__layout_push_field(srx_schema__LayoutBuilder_t * sn_v_b, uint64_t sn_v_ty);
typedef struct srx_res_schema__StructLayout_schema__SchemaError {
    uint8_t is_ok;
    union {
        srx_schema__StructLayout_t ok;
        uint64_t err;
    } data;
} srx_res_schema__StructLayout_schema__SchemaError_t;
SRX_STATIC_ASSERT(sizeof(srx_res_schema__StructLayout_schema__SchemaError_t) == 24u, "srx_res_schema__StructLayout_schema__SchemaError_t size");

srx_res_schema__StructLayout_schema__SchemaError_t sn_schema__layout_finish(const srx_schema__LayoutBuilder_t * sn_v_b);
uint32_t sn_schema__bridge_status_code(uint64_t sn_v_s);
typedef struct srx_res_u32_schema__BridgeStatus {
    uint8_t is_ok;
    union {
        uint32_t ok;
        uint64_t err;
    } data;
} srx_res_u32_schema__BridgeStatus_t;
SRX_STATIC_ASSERT(sizeof(srx_res_u32_schema__BridgeStatus_t) == 16u, "srx_res_u32_schema__BridgeStatus_t size");

srx_res_u32_schema__BridgeStatus_t sn_schema__verify_abi_version(uint32_t sn_v_caller_abi);
srx_res_u32_schema__BridgeStatus_t sn_schema__validate_batch_op_count(uint32_t sn_v_count);
srx_res_u32_schema__BridgeStatus_t sn_schema__validate_stream_flags(uint32_t sn_v_flags);
uint64_t sn_schema__lint_seam_op(const srx_schema__SeamOpMetrics_t * sn_v_m);
srx_sn_base__slice__FrameArena256_t sn_sn_base__slice__arena_new(uint32_t sn_v_arena_id);
uint32_t sn_sn_base__slice__arena_remaining(const srx_sn_base__slice__FrameArena256_t * sn_v_a);
void sn_sn_base__slice__arena_reset(srx_sn_base__slice__FrameArena256_t * sn_v_a);
typedef struct srx_res_sn_base__slice__ArenaSlice_sn_base__slice__SliceError {
    uint8_t is_ok;
    union {
        srx_sn_base__slice__ArenaSlice_t ok;
        uint64_t err;
    } data;
} srx_res_sn_base__slice__ArenaSlice_sn_base__slice__SliceError_t;
SRX_STATIC_ASSERT(sizeof(srx_res_sn_base__slice__ArenaSlice_sn_base__slice__SliceError_t) == 24u, "srx_res_sn_base__slice__ArenaSlice_sn_base__slice__SliceError_t size");

srx_res_sn_base__slice__ArenaSlice_sn_base__slice__SliceError_t sn_sn_base__slice__arena_alloc_zeroed(srx_sn_base__slice__FrameArena256_t * sn_v_a, uint32_t sn_v_len);
typedef struct srx_res_u32_sn_base__slice__SliceError {
    uint8_t is_ok;
    union {
        uint32_t ok;
        uint64_t err;
    } data;
} srx_res_u32_sn_base__slice__SliceError_t;
SRX_STATIC_ASSERT(sizeof(srx_res_u32_sn_base__slice__SliceError_t) == 16u, "srx_res_u32_sn_base__slice__SliceError_t size");

srx_res_u32_sn_base__slice__SliceError_t sn_sn_base__slice__arena_validate_slice(const srx_sn_base__slice__FrameArena256_t * sn_v_a, srx_sn_base__slice__ArenaSlice_t sn_v_s);
srx_res_u32_sn_base__slice__SliceError_t sn_sn_base__slice__arena_write_byte(srx_sn_base__slice__FrameArena256_t * sn_v_a, srx_sn_base__slice__ArenaSlice_t sn_v_s, uint32_t sn_v_idx, uint8_t sn_v_val);
typedef struct srx_res_u8_sn_base__slice__SliceError {
    uint8_t is_ok;
    union {
        uint8_t ok;
        uint64_t err;
    } data;
} srx_res_u8_sn_base__slice__SliceError_t;
SRX_STATIC_ASSERT(sizeof(srx_res_u8_sn_base__slice__SliceError_t) == 16u, "srx_res_u8_sn_base__slice__SliceError_t size");

srx_res_u8_sn_base__slice__SliceError_t sn_sn_base__slice__arena_read_byte(const srx_sn_base__slice__FrameArena256_t * sn_v_a, srx_sn_base__slice__ArenaSlice_t sn_v_s, uint32_t sn_v_idx);
srx_codegen__SeamDescriptor_t sn_codegen__canonical_seam_descriptor(uint64_t sn_v_seam);
uint8_t sn_codegen__is_ascii_lower(uint8_t sn_v_b);
uint8_t sn_codegen__is_ascii_upper(uint8_t sn_v_b);
uint8_t sn_codegen__is_ascii_digit(uint8_t sn_v_b);
uint8_t sn_codegen__is_ident_start(uint8_t sn_v_b);
uint8_t sn_codegen__is_ident_continue(uint8_t sn_v_b);
typedef struct srx_arr_u8_16 {
    uint8_t data[16u];
} srx_arr_u8_16_t;
SRX_STATIC_ASSERT(sizeof(srx_arr_u8_16_t) == 16u, "srx_arr_u8_16_t size");

typedef struct srx_res_u32_codegen__CodegenError {
    uint8_t is_ok;
    union {
        uint32_t ok;
        uint64_t err;
    } data;
} srx_res_u32_codegen__CodegenError_t;
SRX_STATIC_ASSERT(sizeof(srx_res_u32_codegen__CodegenError_t) == 16u, "srx_res_u32_codegen__CodegenError_t size");

srx_res_u32_codegen__CodegenError_t sn_codegen__validate_seam_name_16(const srx_arr_u8_16_t * sn_v_buf, uint32_t sn_v_len);
srx_res_u32_codegen__CodegenError_t sn_codegen__validate_ascii_ident_16(const srx_arr_u8_16_t * sn_v_buf, uint32_t sn_v_len);
srx_res_u32_codegen__CodegenError_t sn_codegen__emit_abi_guard_line(uint32_t sn_v_abi, srx_sn_base__inline_buf__InlineBuf__u8__64_t * sn_v_out);
srx_sn_base__crypto__PqcSuiteMeta_t sn_sn_base__crypto__suite_metadata(void);
uint16_t sn_sn_base__crypto__suite_wire_id(uint64_t sn_v_suite);
typedef struct srx_res_sn_base__crypto__CryptoSuite_sn_base__crypto__CryptoError {
    uint8_t is_ok;
    union {
        uint64_t ok;
        uint64_t err;
    } data;
} srx_res_sn_base__crypto__CryptoSuite_sn_base__crypto__CryptoError_t;
SRX_STATIC_ASSERT(sizeof(srx_res_sn_base__crypto__CryptoSuite_sn_base__crypto__CryptoError_t) == 16u, "srx_res_sn_base__crypto__CryptoSuite_sn_base__crypto__CryptoError_t size");

srx_res_sn_base__crypto__CryptoSuite_sn_base__crypto__CryptoError_t sn_sn_base__crypto__suite_from_wire_id(uint16_t sn_v_id);
typedef struct srx_res_u32_sn_base__crypto__CryptoError {
    uint8_t is_ok;
    union {
        uint32_t ok;
        uint64_t err;
    } data;
} srx_res_u32_sn_base__crypto__CryptoError_t;
SRX_STATIC_ASSERT(sizeof(srx_res_u32_sn_base__crypto__CryptoError_t) == 16u, "srx_res_u32_sn_base__crypto__CryptoError_t size");

srx_res_u32_sn_base__crypto__CryptoError_t sn_sn_base__crypto__validate_suite_for_profile(uint64_t sn_v_suite, uint64_t sn_v_profile);
srx_res_u32_sn_base__crypto__CryptoError_t sn_sn_base__crypto__validate_sign_suite(uint64_t sn_v_suite, uint64_t sn_v_profile);
srx_res_u32_sn_base__crypto__CryptoError_t sn_sn_base__crypto__validate_x25519_mlkem768_shares(uint32_t sn_v_client_len, uint32_t sn_v_server_len);
srx_sn_base__crypto__PqcEnvelopeHeader_t sn_sn_base__crypto__envelope_header_new(uint64_t sn_v_suite, uint64_t sn_v_key_id, uint32_t sn_v_aad_len, uint32_t sn_v_ct_len);
srx_res_sn_base__crypto__CryptoSuite_sn_base__crypto__CryptoError_t sn_sn_base__crypto__envelope_header_validate(const srx_sn_base__crypto__PqcEnvelopeHeader_t * sn_v_hdr, uint64_t sn_v_profile);
srx_sn_base__crypto__PqcVersionFloor_t sn_sn_base__crypto__version_floor_new_v1(void);
typedef struct srx_res_sn_base__crypto__PqcVersionFloor_sn_base__crypto__CryptoError {
    uint8_t is_ok;
    union {
        srx_sn_base__crypto__PqcVersionFloor_t ok;
        uint64_t err;
    } data;
} srx_res_sn_base__crypto__PqcVersionFloor_sn_base__crypto__CryptoError_t;
SRX_STATIC_ASSERT(sizeof(srx_res_sn_base__crypto__PqcVersionFloor_sn_base__crypto__CryptoError_t) == 16u, "srx_res_sn_base__crypto__PqcVersionFloor_sn_base__crypto__CryptoError_t size");

srx_res_sn_base__crypto__PqcVersionFloor_sn_base__crypto__CryptoError_t sn_sn_base__crypto__version_floor_from_persisted(uint16_t sn_v_min_version);
uint16_t sn_sn_base__crypto__version_floor_min(const srx_sn_base__crypto__PqcVersionFloor_t * sn_v_floor);
uint16_t sn_sn_base__crypto__version_floor_latch_v2(srx_sn_base__crypto__PqcVersionFloor_t * sn_v_floor);
uint16_t sn_sn_base__crypto__version_floor_observe_caps(srx_sn_base__crypto__PqcVersionFloor_t * sn_v_floor, uint64_t sn_v_cap_flags);
typedef struct srx_res_u16_sn_base__crypto__CryptoError {
    uint8_t is_ok;
    union {
        uint16_t ok;
        uint64_t err;
    } data;
} srx_res_u16_sn_base__crypto__CryptoError_t;
SRX_STATIC_ASSERT(sizeof(srx_res_u16_sn_base__crypto__CryptoError_t) == 16u, "srx_res_u16_sn_base__crypto__CryptoError_t size");

srx_res_u16_sn_base__crypto__CryptoError_t sn_sn_base__crypto__version_floor_check(const srx_sn_base__crypto__PqcVersionFloor_t * sn_v_floor, uint16_t sn_v_version);
srx_sn_base__crypto__PqcEnvelopeHeader_t sn_sn_base__crypto__envelope_header_new_v2(uint64_t sn_v_suite, uint64_t sn_v_key_id, uint32_t sn_v_aad_len, uint32_t sn_v_ct_len);
srx_res_sn_base__crypto__CryptoSuite_sn_base__crypto__CryptoError_t sn_sn_base__crypto__envelope_header_validate_with_floor(const srx_sn_base__crypto__PqcEnvelopeHeader_t * sn_v_hdr, uint64_t sn_v_profile, const srx_sn_base__crypto__PqcVersionFloor_t * sn_v_floor);
srx_res_u32_sn_base__crypto__CryptoError_t sn_sn_base__crypto__validate_slhdsa_192s_wire(uint32_t sn_v_pk_len, uint32_t sn_v_sig_len, uint32_t sn_v_ctx_len);
srx_res_u32_sn_base__crypto__CryptoError_t sn_sn_base__crypto__validate_compsig_wire(uint32_t sn_v_vk_len, uint32_t sn_v_sig_len, uint32_t sn_v_ctx_len);
typedef struct srx_res_u32_pqc_mtu__MtuError {
    uint8_t is_ok;
    union {
        uint32_t ok;
        uint64_t err;
    } data;
} srx_res_u32_pqc_mtu__MtuError_t;
SRX_STATIC_ASSERT(sizeof(srx_res_u32_pqc_mtu__MtuError_t) == 16u, "srx_res_u32_pqc_mtu__MtuError_t size");

srx_res_u32_pqc_mtu__MtuError_t sn_pqc_mtu__max_segment_payload(uint32_t sn_v_link_mtu);
srx_res_u32_pqc_mtu__MtuError_t sn_pqc_mtu__segment_count_for_record(uint32_t sn_v_record_len, uint32_t sn_v_link_mtu);
typedef struct srx_res_pqc_mtu__MtuReassembler_pqc_mtu__MtuError {
    uint8_t is_ok;
    union {
        srx_pqc_mtu__MtuReassembler_t ok;
        uint64_t err;
    } data;
} srx_res_pqc_mtu__MtuReassembler_pqc_mtu__MtuError_t;
SRX_STATIC_ASSERT(sizeof(srx_res_pqc_mtu__MtuReassembler_pqc_mtu__MtuError_t) == 24u, "srx_res_pqc_mtu__MtuReassembler_pqc_mtu__MtuError_t size");

srx_res_pqc_mtu__MtuReassembler_pqc_mtu__MtuError_t sn_pqc_mtu__reassembler_new(uint32_t sn_v_expected_total, uint32_t sn_v_link_mtu);
srx_res_u32_pqc_mtu__MtuError_t sn_pqc_mtu__reassembler_push_segment(srx_pqc_mtu__MtuReassembler_t * sn_v_r, uint32_t sn_v_seg_len);
uint8_t sn_pqc_mtu__reassembler_is_complete(const srx_pqc_mtu__MtuReassembler_t * sn_v_r);
srx_res_u32_pqc_mtu__MtuError_t sn_pqc_mtu__validate_client_hello_shares(uint32_t sn_v_client_share_len, uint32_t sn_v_server_share_len, uint8_t sn_v_non_zero_acc);
uint8_t sn_pqc_mtu__has_secret_canary_prefix_16(const srx_arr_u8_16_t * sn_v_buf, uint32_t sn_v_len);
uint32_t sn_sn_bridge_parity_suite(void);

#ifdef __cplusplus
}
#endif

#endif /* SRX_ABI_SN_BRIDGE_H */
