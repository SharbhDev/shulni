#ifndef SRX_ABI_SN_BASE_H
#define SRX_ABI_SN_BASE_H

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

enum srx_crypto__CryptoSuite {
    SRX_CRYPTO__CRYPTOSUITE_CRYPTO__X25519MLKEM768 = 0u,
    SRX_CRYPTO__CRYPTOSUITE_CRYPTO__XWING = 1u,
    SRX_CRYPTO__CRYPTOSUITE_CRYPTO__MLDSA65ED25519SHA512 = 2u,
    SRX_CRYPTO__CRYPTOSUITE_CRYPTO__SLHDSAVERIFYONLY = 3u,
    SRX_CRYPTO__CRYPTOSUITE_CRYPTO__XCHACHA20POLY1305 = 4u,
    SRX_CRYPTO__CRYPTOSUITE_CRYPTO__AES256GCMSIVHOSTONLY = 5u
};

enum srx_crypto__TargetProfile {
    SRX_CRYPTO__TARGETPROFILE_CRYPTO__HOST = 0u,
    SRX_CRYPTO__TARGETPROFILE_CRYPTO__MCURP2350 = 1u
};

enum srx_crypto__CryptoError {
    SRX_CRYPTO__CRYPTOERROR_CRYPTO__INVALIDDOMAINTAG = 0u,
    SRX_CRYPTO__CRYPTOERROR_CRYPTO__BUFFERTOOSMALL = 1u,
    SRX_CRYPTO__CRYPTOERROR_CRYPTO__VERIFICATIONFAILED = 2u,
    SRX_CRYPTO__CRYPTOERROR_CRYPTO__ENTROPYFAULT = 3u,
    SRX_CRYPTO__CRYPTOERROR_CRYPTO__VAULTEXHAUSTED = 4u,
    SRX_CRYPTO__CRYPTOERROR_CRYPTO__MCUSUITEFORBIDDEN = 5u,
    SRX_CRYPTO__CRYPTOERROR_CRYPTO__DOWNGRADEREJECTED = 6u,
    SRX_CRYPTO__CRYPTOERROR_CRYPTO__INVALIDHANDLE = 7u,
    SRX_CRYPTO__CRYPTOERROR_CRYPTO__INVALIDENVELOPEVERSION = 8u
};

enum srx_slice__SliceError {
    SRX_SLICE__SLICEERROR_SLICE__OUTOFMEMORY = 0u,
    SRX_SLICE__SLICEERROR_SLICE__WRONGARENA = 1u,
    SRX_SLICE__SLICEERROR_SLICE__OUTOFBOUNDS = 2u,
    SRX_SLICE__SLICEERROR_SLICE__SIZEOVERFLOW = 3u
};

enum srx_inline_buf__CapacityError {
    SRX_INLINE_BUF__CAPACITYERROR_INLINE_BUF__FULL = 0u,
    SRX_INLINE_BUF__CAPACITYERROR_INLINE_BUF__OUTOFBOUNDS = 1u,
    SRX_INLINE_BUF__CAPACITYERROR_INLINE_BUF__INVALIDUTF8 = 2u
};

enum srx_lease__LeaseState {
    SRX_LEASE__LEASESTATE_LEASE__FREE = 0u,
    SRX_LEASE__LEASESTATE_LEASE__LIVE = 1u,
    SRX_LEASE__LEASESTATE_LEASE__DRAINING = 2u
};

enum srx_lease__LeaseError {
    SRX_LEASE__LEASEERROR_LEASE__SLABEXHAUSTED = 0u,
    SRX_LEASE__LEASEERROR_LEASE__STALEGENERATION = 1u,
    SRX_LEASE__LEASEERROR_LEASE__INVALIDSLOT = 2u,
    SRX_LEASE__LEASEERROR_LEASE__NOTLIVE = 3u,
    SRX_LEASE__LEASEERROR_LEASE__NOTDRAINING = 4u
};

enum srx_math__TrapKind {
    SRX_MATH__TRAPKIND_MATH__ADDOVERFLOW = 0u,
    SRX_MATH__TRAPKIND_MATH__SUBUNDERFLOW = 1u,
    SRX_MATH__TRAPKIND_MATH__MULOVERFLOW = 2u,
    SRX_MATH__TRAPKIND_MATH__DIVBYZERO = 3u,
    SRX_MATH__TRAPKIND_MATH__DIVOVERFLOW = 4u
};

typedef struct srx_arr_u8_4 {
    uint8_t data[4u];
} srx_arr_u8_4_t;
SRX_STATIC_ASSERT(sizeof(srx_arr_u8_4_t) == 4u, "srx_arr_u8_4_t size");

typedef struct srx_crypto__PqcEnvelopeHeader {
    srx_arr_u8_4_t magic;
    uint16_t version;
    uint16_t suite_id;
    uint64_t key_id;
    uint32_t aad_len;
    uint32_t ct_len;
} srx_crypto__PqcEnvelopeHeader_t;
SRX_STATIC_ASSERT(sizeof(srx_crypto__PqcEnvelopeHeader_t) == 24u, "srx_crypto__PqcEnvelopeHeader_t size");
SRX_STATIC_ASSERT(offsetof(srx_crypto__PqcEnvelopeHeader_t, magic) == 0u, "srx_crypto__PqcEnvelopeHeader_t.magic");
SRX_STATIC_ASSERT(offsetof(srx_crypto__PqcEnvelopeHeader_t, version) == 4u, "srx_crypto__PqcEnvelopeHeader_t.version");
SRX_STATIC_ASSERT(offsetof(srx_crypto__PqcEnvelopeHeader_t, suite_id) == 6u, "srx_crypto__PqcEnvelopeHeader_t.suite_id");
SRX_STATIC_ASSERT(offsetof(srx_crypto__PqcEnvelopeHeader_t, key_id) == 8u, "srx_crypto__PqcEnvelopeHeader_t.key_id");
SRX_STATIC_ASSERT(offsetof(srx_crypto__PqcEnvelopeHeader_t, aad_len) == 16u, "srx_crypto__PqcEnvelopeHeader_t.aad_len");
SRX_STATIC_ASSERT(offsetof(srx_crypto__PqcEnvelopeHeader_t, ct_len) == 20u, "srx_crypto__PqcEnvelopeHeader_t.ct_len");

typedef struct srx_arr_u8_6 {
    uint8_t data[6u];
} srx_arr_u8_6_t;
SRX_STATIC_ASSERT(sizeof(srx_arr_u8_6_t) == 6u, "srx_arr_u8_6_t size");

typedef struct srx_arr_u8_2 {
    uint8_t data[2u];
} srx_arr_u8_2_t;
SRX_STATIC_ASSERT(sizeof(srx_arr_u8_2_t) == 2u, "srx_arr_u8_2_t size");

typedef struct srx_crypto__PqcSuiteMeta {
    uint32_t abi_version;
    uint32_t client_share_bytes;
    uint32_t server_share_bytes;
    uint32_t xwing_label_len;
    srx_arr_u8_6_t xwing_label;
    srx_arr_u8_2_t reserved;
} srx_crypto__PqcSuiteMeta_t;
SRX_STATIC_ASSERT(sizeof(srx_crypto__PqcSuiteMeta_t) == 24u, "srx_crypto__PqcSuiteMeta_t size");
SRX_STATIC_ASSERT(offsetof(srx_crypto__PqcSuiteMeta_t, abi_version) == 0u, "srx_crypto__PqcSuiteMeta_t.abi_version");
SRX_STATIC_ASSERT(offsetof(srx_crypto__PqcSuiteMeta_t, client_share_bytes) == 4u, "srx_crypto__PqcSuiteMeta_t.client_share_bytes");
SRX_STATIC_ASSERT(offsetof(srx_crypto__PqcSuiteMeta_t, server_share_bytes) == 8u, "srx_crypto__PqcSuiteMeta_t.server_share_bytes");
SRX_STATIC_ASSERT(offsetof(srx_crypto__PqcSuiteMeta_t, xwing_label_len) == 12u, "srx_crypto__PqcSuiteMeta_t.xwing_label_len");
SRX_STATIC_ASSERT(offsetof(srx_crypto__PqcSuiteMeta_t, xwing_label) == 16u, "srx_crypto__PqcSuiteMeta_t.xwing_label");
SRX_STATIC_ASSERT(offsetof(srx_crypto__PqcSuiteMeta_t, reserved) == 22u, "srx_crypto__PqcSuiteMeta_t.reserved");

typedef struct srx_crypto__PqcVersionFloor {
    uint16_t min_version;
} srx_crypto__PqcVersionFloor_t;
SRX_STATIC_ASSERT(sizeof(srx_crypto__PqcVersionFloor_t) == 2u, "srx_crypto__PqcVersionFloor_t size");
SRX_STATIC_ASSERT(offsetof(srx_crypto__PqcVersionFloor_t, min_version) == 0u, "srx_crypto__PqcVersionFloor_t.min_version");

typedef struct srx_arr_u32_4 {
    uint32_t data[4u];
} srx_arr_u32_4_t;
SRX_STATIC_ASSERT(sizeof(srx_arr_u32_4_t) == 16u, "srx_arr_u32_4_t size");

typedef struct srx_inline_buf__InlineBuf__u32__4 {
    uint32_t len;
    srx_arr_u32_4_t data;
} srx_inline_buf__InlineBuf__u32__4_t;
SRX_STATIC_ASSERT(sizeof(srx_inline_buf__InlineBuf__u32__4_t) == 20u, "srx_inline_buf__InlineBuf__u32__4_t size");
SRX_STATIC_ASSERT(offsetof(srx_inline_buf__InlineBuf__u32__4_t, len) == 0u, "srx_inline_buf__InlineBuf__u32__4_t.len");
SRX_STATIC_ASSERT(offsetof(srx_inline_buf__InlineBuf__u32__4_t, data) == 4u, "srx_inline_buf__InlineBuf__u32__4_t.data");

typedef struct srx_arr_u8_16 {
    uint8_t data[16u];
} srx_arr_u8_16_t;
SRX_STATIC_ASSERT(sizeof(srx_arr_u8_16_t) == 16u, "srx_arr_u8_16_t size");

typedef struct srx_inline_str__InlineStr__16 {
    uint32_t len;
    srx_arr_u8_16_t data;
} srx_inline_str__InlineStr__16_t;
SRX_STATIC_ASSERT(sizeof(srx_inline_str__InlineStr__16_t) == 20u, "srx_inline_str__InlineStr__16_t size");
SRX_STATIC_ASSERT(offsetof(srx_inline_str__InlineStr__16_t, len) == 0u, "srx_inline_str__InlineStr__16_t.len");
SRX_STATIC_ASSERT(offsetof(srx_inline_str__InlineStr__16_t, data) == 4u, "srx_inline_str__InlineStr__16_t.data");

typedef struct srx_arr_u32_16 {
    uint32_t data[16u];
} srx_arr_u32_16_t;
SRX_STATIC_ASSERT(sizeof(srx_arr_u32_16_t) == 64u, "srx_arr_u32_16_t size");

typedef struct srx_lease__SlabPool16 {
    srx_arr_u32_16_t states;
    srx_arr_u32_16_t gens;
    uint32_t draining_cap;
    uint32_t live_count;
    uint32_t draining_count;
} srx_lease__SlabPool16_t;
SRX_STATIC_ASSERT(sizeof(srx_lease__SlabPool16_t) == 140u, "srx_lease__SlabPool16_t size");
SRX_STATIC_ASSERT(offsetof(srx_lease__SlabPool16_t, states) == 0u, "srx_lease__SlabPool16_t.states");
SRX_STATIC_ASSERT(offsetof(srx_lease__SlabPool16_t, gens) == 64u, "srx_lease__SlabPool16_t.gens");
SRX_STATIC_ASSERT(offsetof(srx_lease__SlabPool16_t, draining_cap) == 128u, "srx_lease__SlabPool16_t.draining_cap");
SRX_STATIC_ASSERT(offsetof(srx_lease__SlabPool16_t, live_count) == 132u, "srx_lease__SlabPool16_t.live_count");
SRX_STATIC_ASSERT(offsetof(srx_lease__SlabPool16_t, draining_count) == 136u, "srx_lease__SlabPool16_t.draining_count");

typedef struct srx_slice__ArenaSlice {
    uint32_t arena_id;
    uint32_t offset;
    uint32_t len;
    uint32_t reserved;
} srx_slice__ArenaSlice_t;
SRX_STATIC_ASSERT(sizeof(srx_slice__ArenaSlice_t) == 16u, "srx_slice__ArenaSlice_t size");
SRX_STATIC_ASSERT(offsetof(srx_slice__ArenaSlice_t, arena_id) == 0u, "srx_slice__ArenaSlice_t.arena_id");
SRX_STATIC_ASSERT(offsetof(srx_slice__ArenaSlice_t, offset) == 4u, "srx_slice__ArenaSlice_t.offset");
SRX_STATIC_ASSERT(offsetof(srx_slice__ArenaSlice_t, len) == 8u, "srx_slice__ArenaSlice_t.len");
SRX_STATIC_ASSERT(offsetof(srx_slice__ArenaSlice_t, reserved) == 12u, "srx_slice__ArenaSlice_t.reserved");

typedef struct srx_arr_u8_256 {
    uint8_t data[256u];
} srx_arr_u8_256_t;
SRX_STATIC_ASSERT(sizeof(srx_arr_u8_256_t) == 256u, "srx_arr_u8_256_t size");

typedef struct srx_slice__FrameArena256 {
    uint32_t arena_id;
    uint32_t cursor;
    srx_arr_u8_256_t buf;
} srx_slice__FrameArena256_t;
SRX_STATIC_ASSERT(sizeof(srx_slice__FrameArena256_t) == 264u, "srx_slice__FrameArena256_t size");
SRX_STATIC_ASSERT(offsetof(srx_slice__FrameArena256_t, arena_id) == 0u, "srx_slice__FrameArena256_t.arena_id");
SRX_STATIC_ASSERT(offsetof(srx_slice__FrameArena256_t, cursor) == 4u, "srx_slice__FrameArena256_t.cursor");
SRX_STATIC_ASSERT(offsetof(srx_slice__FrameArena256_t, buf) == 8u, "srx_slice__FrameArena256_t.buf");

srx_crypto__PqcSuiteMeta_t sn_crypto__suite_metadata(void);
uint16_t sn_crypto__suite_wire_id(uint64_t sn_v_suite);
typedef struct srx_res_crypto__CryptoSuite_crypto__CryptoError {
    uint8_t is_ok;
    union {
        uint64_t ok;
        uint64_t err;
    } data;
} srx_res_crypto__CryptoSuite_crypto__CryptoError_t;
SRX_STATIC_ASSERT(sizeof(srx_res_crypto__CryptoSuite_crypto__CryptoError_t) == 16u, "srx_res_crypto__CryptoSuite_crypto__CryptoError_t size");

srx_res_crypto__CryptoSuite_crypto__CryptoError_t sn_crypto__suite_from_wire_id(uint16_t sn_v_id);
typedef struct srx_res_u32_crypto__CryptoError {
    uint8_t is_ok;
    union {
        uint32_t ok;
        uint64_t err;
    } data;
} srx_res_u32_crypto__CryptoError_t;
SRX_STATIC_ASSERT(sizeof(srx_res_u32_crypto__CryptoError_t) == 16u, "srx_res_u32_crypto__CryptoError_t size");

srx_res_u32_crypto__CryptoError_t sn_crypto__validate_suite_for_profile(uint64_t sn_v_suite, uint64_t sn_v_profile);
srx_res_u32_crypto__CryptoError_t sn_crypto__validate_sign_suite(uint64_t sn_v_suite, uint64_t sn_v_profile);
srx_res_u32_crypto__CryptoError_t sn_crypto__validate_x25519_mlkem768_shares(uint32_t sn_v_client_len, uint32_t sn_v_server_len);
srx_crypto__PqcEnvelopeHeader_t sn_crypto__envelope_header_new(uint64_t sn_v_suite, uint64_t sn_v_key_id, uint32_t sn_v_aad_len, uint32_t sn_v_ct_len);
srx_res_crypto__CryptoSuite_crypto__CryptoError_t sn_crypto__envelope_header_validate(const srx_crypto__PqcEnvelopeHeader_t * sn_v_hdr, uint64_t sn_v_profile);
srx_crypto__PqcVersionFloor_t sn_crypto__version_floor_new_v1(void);
typedef struct srx_res_crypto__PqcVersionFloor_crypto__CryptoError {
    uint8_t is_ok;
    union {
        srx_crypto__PqcVersionFloor_t ok;
        uint64_t err;
    } data;
} srx_res_crypto__PqcVersionFloor_crypto__CryptoError_t;
SRX_STATIC_ASSERT(sizeof(srx_res_crypto__PqcVersionFloor_crypto__CryptoError_t) == 16u, "srx_res_crypto__PqcVersionFloor_crypto__CryptoError_t size");

srx_res_crypto__PqcVersionFloor_crypto__CryptoError_t sn_crypto__version_floor_from_persisted(uint16_t sn_v_min_version);
uint16_t sn_crypto__version_floor_min(const srx_crypto__PqcVersionFloor_t * sn_v_floor);
uint16_t sn_crypto__version_floor_latch_v2(srx_crypto__PqcVersionFloor_t * sn_v_floor);
uint16_t sn_crypto__version_floor_observe_caps(srx_crypto__PqcVersionFloor_t * sn_v_floor, uint64_t sn_v_cap_flags);
typedef struct srx_res_u16_crypto__CryptoError {
    uint8_t is_ok;
    union {
        uint16_t ok;
        uint64_t err;
    } data;
} srx_res_u16_crypto__CryptoError_t;
SRX_STATIC_ASSERT(sizeof(srx_res_u16_crypto__CryptoError_t) == 16u, "srx_res_u16_crypto__CryptoError_t size");

srx_res_u16_crypto__CryptoError_t sn_crypto__version_floor_check(const srx_crypto__PqcVersionFloor_t * sn_v_floor, uint16_t sn_v_version);
srx_crypto__PqcEnvelopeHeader_t sn_crypto__envelope_header_new_v2(uint64_t sn_v_suite, uint64_t sn_v_key_id, uint32_t sn_v_aad_len, uint32_t sn_v_ct_len);
srx_res_crypto__CryptoSuite_crypto__CryptoError_t sn_crypto__envelope_header_validate_with_floor(const srx_crypto__PqcEnvelopeHeader_t * sn_v_hdr, uint64_t sn_v_profile, const srx_crypto__PqcVersionFloor_t * sn_v_floor);
srx_res_u32_crypto__CryptoError_t sn_crypto__validate_slhdsa_192s_wire(uint32_t sn_v_pk_len, uint32_t sn_v_sig_len, uint32_t sn_v_ctx_len);
srx_res_u32_crypto__CryptoError_t sn_crypto__validate_compsig_wire(uint32_t sn_v_vk_len, uint32_t sn_v_sig_len, uint32_t sn_v_ctx_len);
srx_slice__FrameArena256_t sn_slice__arena_new(uint32_t sn_v_arena_id);
uint32_t sn_slice__arena_remaining(const srx_slice__FrameArena256_t * sn_v_a);
void sn_slice__arena_reset(srx_slice__FrameArena256_t * sn_v_a);
typedef struct srx_res_slice__ArenaSlice_slice__SliceError {
    uint8_t is_ok;
    union {
        srx_slice__ArenaSlice_t ok;
        uint64_t err;
    } data;
} srx_res_slice__ArenaSlice_slice__SliceError_t;
SRX_STATIC_ASSERT(sizeof(srx_res_slice__ArenaSlice_slice__SliceError_t) == 24u, "srx_res_slice__ArenaSlice_slice__SliceError_t size");

srx_res_slice__ArenaSlice_slice__SliceError_t sn_slice__arena_alloc_zeroed(srx_slice__FrameArena256_t * sn_v_a, uint32_t sn_v_len);
typedef struct srx_res_u32_slice__SliceError {
    uint8_t is_ok;
    union {
        uint32_t ok;
        uint64_t err;
    } data;
} srx_res_u32_slice__SliceError_t;
SRX_STATIC_ASSERT(sizeof(srx_res_u32_slice__SliceError_t) == 16u, "srx_res_u32_slice__SliceError_t size");

srx_res_u32_slice__SliceError_t sn_slice__arena_validate_slice(const srx_slice__FrameArena256_t * sn_v_a, srx_slice__ArenaSlice_t sn_v_s);
srx_res_u32_slice__SliceError_t sn_slice__arena_write_byte(srx_slice__FrameArena256_t * sn_v_a, srx_slice__ArenaSlice_t sn_v_s, uint32_t sn_v_idx, uint8_t sn_v_val);
typedef struct srx_res_u8_slice__SliceError {
    uint8_t is_ok;
    union {
        uint8_t ok;
        uint64_t err;
    } data;
} srx_res_u8_slice__SliceError_t;
SRX_STATIC_ASSERT(sizeof(srx_res_u8_slice__SliceError_t) == 16u, "srx_res_u8_slice__SliceError_t size");

srx_res_u8_slice__SliceError_t sn_slice__arena_read_byte(const srx_slice__FrameArena256_t * sn_v_a, srx_slice__ArenaSlice_t sn_v_s, uint32_t sn_v_idx);
srx_lease__SlabPool16_t sn_lease__slab_new(uint32_t sn_v_draining_cap);
typedef struct srx_res_handle_u64_lease__LeaseError {
    uint8_t is_ok;
    union {
        uint64_t ok;
        uint64_t err;
    } data;
} srx_res_handle_u64_lease__LeaseError_t;
SRX_STATIC_ASSERT(sizeof(srx_res_handle_u64_lease__LeaseError_t) == 16u, "srx_res_handle_u64_lease__LeaseError_t size");

srx_res_handle_u64_lease__LeaseError_t sn_lease__slab_acquire(srx_lease__SlabPool16_t * sn_v_pool);
typedef struct srx_res_lease__LeaseState_lease__LeaseError {
    uint8_t is_ok;
    union {
        uint64_t ok;
        uint64_t err;
    } data;
} srx_res_lease__LeaseState_lease__LeaseError_t;
SRX_STATIC_ASSERT(sizeof(srx_res_lease__LeaseState_lease__LeaseError_t) == 16u, "srx_res_lease__LeaseState_lease__LeaseError_t size");

srx_res_lease__LeaseState_lease__LeaseError_t sn_lease__slab_state_of(const srx_lease__SlabPool16_t * sn_v_pool, uint64_t sn_v_lease);
typedef struct srx_res_u32_lease__LeaseError {
    uint8_t is_ok;
    union {
        uint32_t ok;
        uint64_t err;
    } data;
} srx_res_u32_lease__LeaseError_t;
SRX_STATIC_ASSERT(sizeof(srx_res_u32_lease__LeaseError_t) == 16u, "srx_res_u32_lease__LeaseError_t size");

srx_res_u32_lease__LeaseError_t sn_lease__slab_begin_drain(srx_lease__SlabPool16_t * sn_v_pool, uint64_t sn_v_lease);
srx_res_u32_lease__LeaseError_t sn_lease__slab_complete_drain(srx_lease__SlabPool16_t * sn_v_pool, uint64_t sn_v_lease);
srx_res_u32_lease__LeaseError_t sn_lease__slab_release_live(srx_lease__SlabPool16_t * sn_v_pool, uint64_t sn_v_lease);
typedef struct srx_res_u64_math__TrapKind {
    uint8_t is_ok;
    union {
        uint64_t ok;
        uint64_t err;
    } data;
} srx_res_u64_math__TrapKind_t;
SRX_STATIC_ASSERT(sizeof(srx_res_u64_math__TrapKind_t) == 16u, "srx_res_u64_math__TrapKind_t size");

srx_res_u64_math__TrapKind_t sn_math__trap_add_u64(uint64_t sn_v_a, uint64_t sn_v_b);
srx_res_u64_math__TrapKind_t sn_math__trap_sub_u64(uint64_t sn_v_a, uint64_t sn_v_b);
srx_res_u64_math__TrapKind_t sn_math__trap_mul_u64(uint64_t sn_v_a, uint64_t sn_v_b);
srx_res_u64_math__TrapKind_t sn_math__trap_div_u64(uint64_t sn_v_a, uint64_t sn_v_b);
srx_res_u64_math__TrapKind_t sn_math__trap_rem_u64(uint64_t sn_v_a, uint64_t sn_v_b);
uint64_t sn_math__wrap_add_u64(uint64_t sn_v_a, uint64_t sn_v_b);
uint64_t sn_math__wrap_sub_u64(uint64_t sn_v_a, uint64_t sn_v_b);
uint64_t sn_math__wrap_mul_u64(uint64_t sn_v_a, uint64_t sn_v_b);
uint32_t sn_math__saturating_add_u32(uint32_t sn_v_a, uint32_t sn_v_b);
uint32_t sn_math__saturating_sub_u32(uint32_t sn_v_a, uint32_t sn_v_b);
uint32_t sn_sn_base_self_test(void);

#ifdef __cplusplus
}
#endif

#endif /* SRX_ABI_SN_BASE_H */
