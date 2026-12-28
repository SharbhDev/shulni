#ifndef SRX_ABI_PRANGRI_CORE_H
#define SRX_ABI_PRANGRI_CORE_H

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

enum srx_core__RenderBand {
    SRX_CORE__RENDERBAND_CORE__CHROME = 0u,
    SRX_CORE__RENDERBAND_CORE__GLYPHGRID = 1u,
    SRX_CORE__RENDERBAND_CORE__OVERLAY = 2u
};

enum srx_core__OverlayLayer {
    SRX_CORE__OVERLAYLAYER_CORE__EMBEDDEDWEBVIEW = 0u,
    SRX_CORE__OVERLAYLAYER_CORE__TOOLTIP = 1u,
    SRX_CORE__OVERLAYLAYER_CORE__CONTEXTMENU = 2u,
    SRX_CORE__OVERLAYLAYER_CORE__COMMANDPALETTE = 3u,
    SRX_CORE__OVERLAYLAYER_CORE__SAFETYMODAL = 4u
};

enum srx_core__CoreError {
    SRX_CORE__COREERROR_CORE__STACKFULL = 0u,
    SRX_CORE__COREERROR_CORE__DUPLICATEID = 1u,
    SRX_CORE__COREERROR_CORE__CLIPDEPTHEXCEEDED = 2u,
    SRX_CORE__COREERROR_CORE__DISPLAYOPSEXCEEDED = 3u,
    SRX_CORE__COREERROR_CORE__A11YLABELEMPTY = 4u
};

enum srx_diff__DiffError {
    SRX_DIFF__DIFFERROR_DIFF__DIMENSIONMISMATCH = 0u,
    SRX_DIFF__DIFFERROR_DIFF__CHANNELOVERFLOW = 1u,
    SRX_DIFF__DIFFERROR_DIFF__BUDGETEXCEEDED = 2u
};

enum srx_layout__FlexDirection {
    SRX_LAYOUT__FLEXDIRECTION_LAYOUT__ROW = 0u,
    SRX_LAYOUT__FLEXDIRECTION_LAYOUT__COLUMN = 1u
};

enum srx_layout__LayoutError {
    SRX_LAYOUT__LAYOUTERROR_LAYOUT__CAPACITYEXCEEDED = 0u,
    SRX_LAYOUT__LAYOUTERROR_LAYOUT__INVALIDNODE = 1u,
    SRX_LAYOUT__LAYOUTERROR_LAYOUT__CYCLEDETECTED = 2u,
    SRX_LAYOUT__LAYOUTERROR_LAYOUT__STEPSEXCEEDED = 3u
};

enum srx_platform__GpuBackend {
    SRX_PLATFORM__GPUBACKEND_PLATFORM__HARDWARE = 0u,
    SRX_PLATFORM__GPUBACKEND_PLATFORM__SOFTWARE = 1u,
    SRX_PLATFORM__GPUBACKEND_PLATFORM__TUIFALLBACK = 2u
};

enum srx_platform__RecoveryOutcome {
    SRX_PLATFORM__RECOVERYOUTCOME_PLATFORM__CONTINUEHARDWARE = 0u,
    SRX_PLATFORM__RECOVERYOUTCOME_PLATFORM__SWITCHSOFTWARE = 1u,
    SRX_PLATFORM__RECOVERYOUTCOME_PLATFORM__LAUNCHTUI = 2u,
    SRX_PLATFORM__RECOVERYOUTCOME_PLATFORM__CRASHSAFEDIALOG = 3u
};

enum srx_platform__PlatformError {
    SRX_PLATFORM__PLATFORMERROR_PLATFORM__INVALIDMAGIC = 0u,
    SRX_PLATFORM__PLATFORMERROR_PLATFORM__UNSUPPORTEDVERSION = 1u,
    SRX_PLATFORM__PLATFORMERROR_PLATFORM__SIZEMISMATCH = 2u,
    SRX_PLATFORM__PLATFORMERROR_PLATFORM__SEQLOCKEXHAUSTED = 3u
};

enum srx_render__PacingMode {
    SRX_RENDER__PACINGMODE_RENDER__INTERACTIVE120HZ = 0u,
    SRX_RENDER__PACINGMODE_RENDER__STREAM15HZ = 1u,
    SRX_RENDER__PACINGMODE_RENDER__TVWALLBOARD2HZ = 2u,
    SRX_RENDER__PACINGMODE_RENDER__DORMANT0HZ = 3u
};

enum srx_render__WebRenderBackend {
    SRX_RENDER__WEBRENDERBACKEND_RENDER__WEBGPU = 0u,
    SRX_RENDER__WEBRENDERBACKEND_RENDER__CANVAS2D = 1u
};

enum srx_sn_base__math__TrapKind {
    SRX_SN_BASE__MATH__TRAPKIND_SN_BASE__MATH__ADDOVERFLOW = 0u,
    SRX_SN_BASE__MATH__TRAPKIND_SN_BASE__MATH__SUBUNDERFLOW = 1u,
    SRX_SN_BASE__MATH__TRAPKIND_SN_BASE__MATH__MULOVERFLOW = 2u,
    SRX_SN_BASE__MATH__TRAPKIND_SN_BASE__MATH__DIVBYZERO = 3u,
    SRX_SN_BASE__MATH__TRAPKIND_SN_BASE__MATH__DIVOVERFLOW = 4u
};

enum srx_sbc__SbcFormat {
    SRX_SBC__SBCFORMAT_SBC__C8 = 0u,
    SRX_SBC__SBCFORMAT_SBC__RGB565 = 1u,
    SRX_SBC__SBCFORMAT_SBC__RGB888 = 2u,
    SRX_SBC__SBCFORMAT_SBC__XRGB8888 = 3u
};

enum srx_sbc__SbcError {
    SRX_SBC__SBCERROR_SBC__EXCEEDS1080PCAP = 0u,
    SRX_SBC__SBCERROR_SBC__ZERODIMENSIONS = 1u,
    SRX_SBC__SBCERROR_SBC__NOFREEBACKSLOT = 2u,
    SRX_SBC__SBCERROR_SBC__NOINFLIGHTFRAME = 3u
};

enum srx_seam__IntentKind {
    SRX_SEAM__INTENTKIND_SEAM__FOCUSPANE = 0u,
    SRX_SEAM__INTENTKIND_SEAM__INSERTCHAR = 1u,
    SRX_SEAM__INTENTKIND_SEAM__SCROLLUP = 2u,
    SRX_SEAM__INTENTKIND_SEAM__MORPHWORKSPACE = 3u,
    SRX_SEAM__INTENTKIND_SEAM__SETSAFETYTIER = 4u,
    SRX_SEAM__INTENTKIND_SEAM__INVALIDATEPANE = 5u
};

enum srx_seam__SeamError {
    SRX_SEAM__SEAMERROR_SEAM__QUEUEFULL = 0u,
    SRX_SEAM__SEAMERROR_SEAM__QUEUEEMPTY = 1u,
    SRX_SEAM__SEAMERROR_SEAM__REENTRANTDRAIN = 2u
};

enum srx_shell__ShellError {
    SRX_SHELL__SHELLERROR_SHELL__INVALIDGATEINDEX = 0u,
    SRX_SHELL__SHELLERROR_SHELL__HARDFAILBREACHED = 1u
};

enum srx_web__WebErrorCode {
    SRX_WEB__WEBERRORCODE_WEB__ORIGINISOLATIONMISSING = 0u,
    SRX_WEB__WEBERRORCODE_WEB__PAIRINGTICKETREJECTED = 1u,
    SRX_WEB__WEBERRORCODE_WEB__RELAYCONNECTBLOCKED = 2u,
    SRX_WEB__WEBERRORCODE_WEB__INNERE2EEHANDSHAKEFAILED = 3u,
    SRX_WEB__WEBERRORCODE_WEB__CAMERAACCESSABORTED = 4u
};

enum srx_widgets__RiskTier {
    SRX_WIDGETS__RISKTIER_WIDGETS__LOW = 0u,
    SRX_WIDGETS__RISKTIER_WIDGETS__MEDIUM = 1u,
    SRX_WIDGETS__RISKTIER_WIDGETS__HIGH = 2u,
    SRX_WIDGETS__RISKTIER_WIDGETS__BLOCKED = 3u
};

typedef struct srx_core__Rect {
    uint32_t x;
    uint32_t y;
    uint32_t width;
    uint32_t height;
} srx_core__Rect_t;
SRX_STATIC_ASSERT(sizeof(srx_core__Rect_t) == 16u, "srx_core__Rect_t size");
SRX_STATIC_ASSERT(offsetof(srx_core__Rect_t, x) == 0u, "srx_core__Rect_t.x");
SRX_STATIC_ASSERT(offsetof(srx_core__Rect_t, y) == 4u, "srx_core__Rect_t.y");
SRX_STATIC_ASSERT(offsetof(srx_core__Rect_t, width) == 8u, "srx_core__Rect_t.width");
SRX_STATIC_ASSERT(offsetof(srx_core__Rect_t, height) == 12u, "srx_core__Rect_t.height");

typedef struct srx_arr_u64_16 {
    uint64_t data[16u];
} srx_arr_u64_16_t;
SRX_STATIC_ASSERT(sizeof(srx_arr_u64_16_t) == 128u, "srx_arr_u64_16_t size");

typedef struct srx_arr_u32_16 {
    uint32_t data[16u];
} srx_arr_u32_16_t;
SRX_STATIC_ASSERT(sizeof(srx_arr_u32_16_t) == 64u, "srx_arr_u32_16_t size");

typedef struct srx_core__OverlayStack16 {
    srx_arr_u64_16_t ids;
    srx_arr_u32_16_t layers;
    uint32_t count;
    uint32_t safety_modal_count;
} srx_core__OverlayStack16_t;
SRX_STATIC_ASSERT(sizeof(srx_core__OverlayStack16_t) == 200u, "srx_core__OverlayStack16_t size");
SRX_STATIC_ASSERT(offsetof(srx_core__OverlayStack16_t, ids) == 0u, "srx_core__OverlayStack16_t.ids");
SRX_STATIC_ASSERT(offsetof(srx_core__OverlayStack16_t, layers) == 128u, "srx_core__OverlayStack16_t.layers");
SRX_STATIC_ASSERT(offsetof(srx_core__OverlayStack16_t, count) == 192u, "srx_core__OverlayStack16_t.count");
SRX_STATIC_ASSERT(offsetof(srx_core__OverlayStack16_t, safety_modal_count) == 196u, "srx_core__OverlayStack16_t.safety_modal_count");

typedef struct srx_core__A11yCoalescer {
    uint64_t last_stream_ms;
    uint8_t has_flushed;
    uint64_t coalesced_drops;
} srx_core__A11yCoalescer_t;
SRX_STATIC_ASSERT(sizeof(srx_core__A11yCoalescer_t) == 24u, "srx_core__A11yCoalescer_t size");
SRX_STATIC_ASSERT(offsetof(srx_core__A11yCoalescer_t, last_stream_ms) == 0u, "srx_core__A11yCoalescer_t.last_stream_ms");
SRX_STATIC_ASSERT(offsetof(srx_core__A11yCoalescer_t, has_flushed) == 8u, "srx_core__A11yCoalescer_t.has_flushed");
SRX_STATIC_ASSERT(offsetof(srx_core__A11yCoalescer_t, coalesced_drops) == 16u, "srx_core__A11yCoalescer_t.coalesced_drops");

typedef struct srx_diff__PixelDiffConfig {
    uint32_t max_channel_delta;
    uint64_t max_diff_ratio_ppm;
} srx_diff__PixelDiffConfig_t;
SRX_STATIC_ASSERT(sizeof(srx_diff__PixelDiffConfig_t) == 16u, "srx_diff__PixelDiffConfig_t size");
SRX_STATIC_ASSERT(offsetof(srx_diff__PixelDiffConfig_t, max_channel_delta) == 0u, "srx_diff__PixelDiffConfig_t.max_channel_delta");
SRX_STATIC_ASSERT(offsetof(srx_diff__PixelDiffConfig_t, max_diff_ratio_ppm) == 8u, "srx_diff__PixelDiffConfig_t.max_diff_ratio_ppm");

typedef struct srx_diff__RgbPixel {
    uint32_t r;
    uint32_t g;
    uint32_t b;
} srx_diff__RgbPixel_t;
SRX_STATIC_ASSERT(sizeof(srx_diff__RgbPixel_t) == 12u, "srx_diff__RgbPixel_t size");
SRX_STATIC_ASSERT(offsetof(srx_diff__RgbPixel_t, r) == 0u, "srx_diff__RgbPixel_t.r");
SRX_STATIC_ASSERT(offsetof(srx_diff__RgbPixel_t, g) == 4u, "srx_diff__RgbPixel_t.g");
SRX_STATIC_ASSERT(offsetof(srx_diff__RgbPixel_t, b) == 8u, "srx_diff__RgbPixel_t.b");

typedef struct srx_diff__DiffSummary {
    uint64_t total_pixels;
    uint64_t diff_pixels;
    uint32_t max_delta;
    uint64_t diff_ratio_ppm;
    uint8_t passed;
} srx_diff__DiffSummary_t;
SRX_STATIC_ASSERT(sizeof(srx_diff__DiffSummary_t) == 40u, "srx_diff__DiffSummary_t size");
SRX_STATIC_ASSERT(offsetof(srx_diff__DiffSummary_t, total_pixels) == 0u, "srx_diff__DiffSummary_t.total_pixels");
SRX_STATIC_ASSERT(offsetof(srx_diff__DiffSummary_t, diff_pixels) == 8u, "srx_diff__DiffSummary_t.diff_pixels");
SRX_STATIC_ASSERT(offsetof(srx_diff__DiffSummary_t, max_delta) == 16u, "srx_diff__DiffSummary_t.max_delta");
SRX_STATIC_ASSERT(offsetof(srx_diff__DiffSummary_t, diff_ratio_ppm) == 24u, "srx_diff__DiffSummary_t.diff_ratio_ppm");
SRX_STATIC_ASSERT(offsetof(srx_diff__DiffSummary_t, passed) == 32u, "srx_diff__DiffSummary_t.passed");

typedef struct srx_layout__SplitResult {
    uint32_t first_extent;
    uint32_t second_extent;
} srx_layout__SplitResult_t;
SRX_STATIC_ASSERT(sizeof(srx_layout__SplitResult_t) == 8u, "srx_layout__SplitResult_t size");
SRX_STATIC_ASSERT(offsetof(srx_layout__SplitResult_t, first_extent) == 0u, "srx_layout__SplitResult_t.first_extent");
SRX_STATIC_ASSERT(offsetof(srx_layout__SplitResult_t, second_extent) == 4u, "srx_layout__SplitResult_t.second_extent");

typedef struct srx_layout__SignalGraph16 {
    uint32_t node_count;
    srx_arr_u32_16_t parents;
    srx_arr_u64_16_t values;
    srx_arr_u32_16_t versions;
} srx_layout__SignalGraph16_t;
SRX_STATIC_ASSERT(sizeof(srx_layout__SignalGraph16_t) == 264u, "srx_layout__SignalGraph16_t size");
SRX_STATIC_ASSERT(offsetof(srx_layout__SignalGraph16_t, node_count) == 0u, "srx_layout__SignalGraph16_t.node_count");
SRX_STATIC_ASSERT(offsetof(srx_layout__SignalGraph16_t, parents) == 4u, "srx_layout__SignalGraph16_t.parents");
SRX_STATIC_ASSERT(offsetof(srx_layout__SignalGraph16_t, values) == 72u, "srx_layout__SignalGraph16_t.values");
SRX_STATIC_ASSERT(offsetof(srx_layout__SignalGraph16_t, versions) == 200u, "srx_layout__SignalGraph16_t.versions");

typedef struct srx_arr_u64_3 {
    uint64_t data[3u];
} srx_arr_u64_3_t;
SRX_STATIC_ASSERT(sizeof(srx_arr_u64_3_t) == 24u, "srx_arr_u64_3_t size");

typedef struct srx_platform__GpuRecoveryState {
    srx_arr_u64_3_t timestamps_ms;
    uint32_t ring_idx;
    uint32_t count;
    uint64_t wal_flushes;
    uint64_t active_backend;
} srx_platform__GpuRecoveryState_t;
SRX_STATIC_ASSERT(sizeof(srx_platform__GpuRecoveryState_t) == 48u, "srx_platform__GpuRecoveryState_t size");
SRX_STATIC_ASSERT(offsetof(srx_platform__GpuRecoveryState_t, timestamps_ms) == 0u, "srx_platform__GpuRecoveryState_t.timestamps_ms");
SRX_STATIC_ASSERT(offsetof(srx_platform__GpuRecoveryState_t, ring_idx) == 24u, "srx_platform__GpuRecoveryState_t.ring_idx");
SRX_STATIC_ASSERT(offsetof(srx_platform__GpuRecoveryState_t, count) == 28u, "srx_platform__GpuRecoveryState_t.count");
SRX_STATIC_ASSERT(offsetof(srx_platform__GpuRecoveryState_t, wal_flushes) == 32u, "srx_platform__GpuRecoveryState_t.wal_flushes");
SRX_STATIC_ASSERT(offsetof(srx_platform__GpuRecoveryState_t, active_backend) == 40u, "srx_platform__GpuRecoveryState_t.active_backend");

typedef struct srx_render__FramePacer {
    uint64_t mode;
    uint64_t last_present_us;
    uint8_t has_presented;
} srx_render__FramePacer_t;
SRX_STATIC_ASSERT(sizeof(srx_render__FramePacer_t) == 24u, "srx_render__FramePacer_t size");
SRX_STATIC_ASSERT(offsetof(srx_render__FramePacer_t, mode) == 0u, "srx_render__FramePacer_t.mode");
SRX_STATIC_ASSERT(offsetof(srx_render__FramePacer_t, last_present_us) == 8u, "srx_render__FramePacer_t.last_present_us");
SRX_STATIC_ASSERT(offsetof(srx_render__FramePacer_t, has_presented) == 16u, "srx_render__FramePacer_t.has_presented");

typedef struct srx_render__FailoverMachine {
    uint64_t backend;
    uint32_t losses;
    uint32_t atlas_rebuilds;
    uint8_t session_intact;
} srx_render__FailoverMachine_t;
SRX_STATIC_ASSERT(sizeof(srx_render__FailoverMachine_t) == 24u, "srx_render__FailoverMachine_t size");
SRX_STATIC_ASSERT(offsetof(srx_render__FailoverMachine_t, backend) == 0u, "srx_render__FailoverMachine_t.backend");
SRX_STATIC_ASSERT(offsetof(srx_render__FailoverMachine_t, losses) == 8u, "srx_render__FailoverMachine_t.losses");
SRX_STATIC_ASSERT(offsetof(srx_render__FailoverMachine_t, atlas_rebuilds) == 12u, "srx_render__FailoverMachine_t.atlas_rebuilds");
SRX_STATIC_ASSERT(offsetof(srx_render__FailoverMachine_t, session_intact) == 16u, "srx_render__FailoverMachine_t.session_intact");

typedef struct srx_sbc__SwapchainSpec {
    uint32_t width;
    uint32_t height;
    uint32_t bytes_per_px;
    uint32_t stride_bytes;
    uint32_t buffer_bytes;
    uint32_t double_buffer_bytes;
} srx_sbc__SwapchainSpec_t;
SRX_STATIC_ASSERT(sizeof(srx_sbc__SwapchainSpec_t) == 24u, "srx_sbc__SwapchainSpec_t size");
SRX_STATIC_ASSERT(offsetof(srx_sbc__SwapchainSpec_t, width) == 0u, "srx_sbc__SwapchainSpec_t.width");
SRX_STATIC_ASSERT(offsetof(srx_sbc__SwapchainSpec_t, height) == 4u, "srx_sbc__SwapchainSpec_t.height");
SRX_STATIC_ASSERT(offsetof(srx_sbc__SwapchainSpec_t, bytes_per_px) == 8u, "srx_sbc__SwapchainSpec_t.bytes_per_px");
SRX_STATIC_ASSERT(offsetof(srx_sbc__SwapchainSpec_t, stride_bytes) == 12u, "srx_sbc__SwapchainSpec_t.stride_bytes");
SRX_STATIC_ASSERT(offsetof(srx_sbc__SwapchainSpec_t, buffer_bytes) == 16u, "srx_sbc__SwapchainSpec_t.buffer_bytes");
SRX_STATIC_ASSERT(offsetof(srx_sbc__SwapchainSpec_t, double_buffer_bytes) == 20u, "srx_sbc__SwapchainSpec_t.double_buffer_bytes");

typedef struct srx_sbc__DirtyRowSpan {
    uint32_t x0;
    uint32_t x1;
    uint8_t dirty;
} srx_sbc__DirtyRowSpan_t;
SRX_STATIC_ASSERT(sizeof(srx_sbc__DirtyRowSpan_t) == 12u, "srx_sbc__DirtyRowSpan_t size");
SRX_STATIC_ASSERT(offsetof(srx_sbc__DirtyRowSpan_t, x0) == 0u, "srx_sbc__DirtyRowSpan_t.x0");
SRX_STATIC_ASSERT(offsetof(srx_sbc__DirtyRowSpan_t, x1) == 4u, "srx_sbc__DirtyRowSpan_t.x1");
SRX_STATIC_ASSERT(offsetof(srx_sbc__DirtyRowSpan_t, dirty) == 8u, "srx_sbc__DirtyRowSpan_t.dirty");

typedef struct srx_sbc__FrameSwapState {
    uint32_t front_slot;
    uint32_t back_slot;
    uint8_t in_flight;
    uint64_t presents;
} srx_sbc__FrameSwapState_t;
SRX_STATIC_ASSERT(sizeof(srx_sbc__FrameSwapState_t) == 24u, "srx_sbc__FrameSwapState_t size");
SRX_STATIC_ASSERT(offsetof(srx_sbc__FrameSwapState_t, front_slot) == 0u, "srx_sbc__FrameSwapState_t.front_slot");
SRX_STATIC_ASSERT(offsetof(srx_sbc__FrameSwapState_t, back_slot) == 4u, "srx_sbc__FrameSwapState_t.back_slot");
SRX_STATIC_ASSERT(offsetof(srx_sbc__FrameSwapState_t, in_flight) == 8u, "srx_sbc__FrameSwapState_t.in_flight");
SRX_STATIC_ASSERT(offsetof(srx_sbc__FrameSwapState_t, presents) == 16u, "srx_sbc__FrameSwapState_t.presents");

typedef struct srx_seam__IntentQueue16 {
    srx_arr_u32_16_t kinds;
    srx_arr_u32_16_t payloads;
    uint32_t head;
    uint32_t tail;
    uint32_t len;
    uint8_t draining;
} srx_seam__IntentQueue16_t;
SRX_STATIC_ASSERT(sizeof(srx_seam__IntentQueue16_t) == 144u, "srx_seam__IntentQueue16_t size");
SRX_STATIC_ASSERT(offsetof(srx_seam__IntentQueue16_t, kinds) == 0u, "srx_seam__IntentQueue16_t.kinds");
SRX_STATIC_ASSERT(offsetof(srx_seam__IntentQueue16_t, payloads) == 64u, "srx_seam__IntentQueue16_t.payloads");
SRX_STATIC_ASSERT(offsetof(srx_seam__IntentQueue16_t, head) == 128u, "srx_seam__IntentQueue16_t.head");
SRX_STATIC_ASSERT(offsetof(srx_seam__IntentQueue16_t, tail) == 132u, "srx_seam__IntentQueue16_t.tail");
SRX_STATIC_ASSERT(offsetof(srx_seam__IntentQueue16_t, len) == 136u, "srx_seam__IntentQueue16_t.len");
SRX_STATIC_ASSERT(offsetof(srx_seam__IntentQueue16_t, draining) == 140u, "srx_seam__IntentQueue16_t.draining");

typedef struct srx_shell__GateTracker {
    uint32_t pass_mask;
    uint32_t recorded_count;
    uint32_t failed_count;
    uint8_t hard_fail;
} srx_shell__GateTracker_t;
SRX_STATIC_ASSERT(sizeof(srx_shell__GateTracker_t) == 16u, "srx_shell__GateTracker_t size");
SRX_STATIC_ASSERT(offsetof(srx_shell__GateTracker_t, pass_mask) == 0u, "srx_shell__GateTracker_t.pass_mask");
SRX_STATIC_ASSERT(offsetof(srx_shell__GateTracker_t, recorded_count) == 4u, "srx_shell__GateTracker_t.recorded_count");
SRX_STATIC_ASSERT(offsetof(srx_shell__GateTracker_t, failed_count) == 8u, "srx_shell__GateTracker_t.failed_count");
SRX_STATIC_ASSERT(offsetof(srx_shell__GateTracker_t, hard_fail) == 12u, "srx_shell__GateTracker_t.hard_fail");

typedef struct srx_widgets__SafetyCapsuleState {
    uint64_t tier;
    uint8_t cvd_safe;
    uint8_t minimized;
    uint8_t esc_hint_visible;
    uint8_t pending_approval;
} srx_widgets__SafetyCapsuleState_t;
SRX_STATIC_ASSERT(sizeof(srx_widgets__SafetyCapsuleState_t) == 16u, "srx_widgets__SafetyCapsuleState_t size");
SRX_STATIC_ASSERT(offsetof(srx_widgets__SafetyCapsuleState_t, tier) == 0u, "srx_widgets__SafetyCapsuleState_t.tier");
SRX_STATIC_ASSERT(offsetof(srx_widgets__SafetyCapsuleState_t, cvd_safe) == 8u, "srx_widgets__SafetyCapsuleState_t.cvd_safe");
SRX_STATIC_ASSERT(offsetof(srx_widgets__SafetyCapsuleState_t, minimized) == 9u, "srx_widgets__SafetyCapsuleState_t.minimized");
SRX_STATIC_ASSERT(offsetof(srx_widgets__SafetyCapsuleState_t, esc_hint_visible) == 10u, "srx_widgets__SafetyCapsuleState_t.esc_hint_visible");
SRX_STATIC_ASSERT(offsetof(srx_widgets__SafetyCapsuleState_t, pending_approval) == 11u, "srx_widgets__SafetyCapsuleState_t.pending_approval");

uint32_t sn_core__layer_rank(uint64_t sn_v_layer);
srx_core__OverlayStack16_t sn_core__overlay_stack_new(void);
typedef struct srx_res_u32_core__CoreError {
    uint8_t is_ok;
    union {
        uint32_t ok;
        uint64_t err;
    } data;
} srx_res_u32_core__CoreError_t;
SRX_STATIC_ASSERT(sizeof(srx_res_u32_core__CoreError_t) == 16u, "srx_res_u32_core__CoreError_t size");

srx_res_u32_core__CoreError_t sn_core__overlay_push(srx_core__OverlayStack16_t * sn_v_s, uint64_t sn_v_id, uint64_t sn_v_layer);
uint8_t sn_core__overlay_webview_occluded(const srx_core__OverlayStack16_t * sn_v_s);
typedef struct srx_res_u64_core__CoreError {
    uint8_t is_ok;
    union {
        uint64_t ok;
        uint64_t err;
    } data;
} srx_res_u64_core__CoreError_t;
SRX_STATIC_ASSERT(sizeof(srx_res_u64_core__CoreError_t) == 16u, "srx_res_u64_core__CoreError_t size");

srx_res_u64_core__CoreError_t sn_core__overlay_pop_top(srx_core__OverlayStack16_t * sn_v_s);
srx_res_u32_core__CoreError_t sn_core__display_validate_limits(uint32_t sn_v_op_count, uint32_t sn_v_clip_depth);
srx_core__A11yCoalescer_t sn_core__a11y_new(void);
uint8_t sn_core__a11y_should_flush_stream(srx_core__A11yCoalescer_t * sn_v_c, uint64_t sn_v_now_ms);
uint32_t sn_core__tv_oled_shift_mag(uint32_t sn_v_tick);
uint8_t sn_core__tv_is_stale(uint64_t sn_v_offline_secs);
typedef struct srx_res_u32_diff__DiffError {
    uint8_t is_ok;
    union {
        uint32_t ok;
        uint64_t err;
    } data;
} srx_res_u32_diff__DiffError_t;
SRX_STATIC_ASSERT(sizeof(srx_res_u32_diff__DiffError_t) == 16u, "srx_res_u32_diff__DiffError_t size");

srx_res_u32_diff__DiffError_t sn_diff__pixel_max_delta(const srx_diff__RgbPixel_t * sn_v_left, const srx_diff__RgbPixel_t * sn_v_right);
typedef struct srx_res_diff__DiffSummary_diff__DiffError {
    uint8_t is_ok;
    union {
        srx_diff__DiffSummary_t ok;
        uint64_t err;
    } data;
} srx_res_diff__DiffSummary_diff__DiffError_t;
SRX_STATIC_ASSERT(sizeof(srx_res_diff__DiffSummary_diff__DiffError_t) == 48u, "srx_res_diff__DiffSummary_diff__DiffError_t size");

srx_res_diff__DiffSummary_diff__DiffError_t sn_diff__diff_evaluate(uint64_t sn_v_left_w, uint64_t sn_v_left_h, uint64_t sn_v_right_w, uint64_t sn_v_right_h, uint64_t sn_v_diff_pixels, uint32_t sn_v_max_delta, const srx_diff__PixelDiffConfig_t * sn_v_cfg);
srx_res_u32_diff__DiffError_t sn_diff__swatch_audit_complete(uint32_t sn_v_states_audited);
srx_layout__SplitResult_t sn_layout__split_pane_extent(uint32_t sn_v_total, uint32_t sn_v_first_fixed, uint32_t sn_v_gap);
typedef struct srx_res_u32_layout__LayoutError {
    uint8_t is_ok;
    union {
        uint32_t ok;
        uint64_t err;
    } data;
} srx_res_u32_layout__LayoutError_t;
SRX_STATIC_ASSERT(sizeof(srx_res_u32_layout__LayoutError_t) == 16u, "srx_res_u32_layout__LayoutError_t size");

srx_res_u32_layout__LayoutError_t sn_layout__layout_check_budget(uint32_t sn_v_node_count, uint32_t sn_v_steps);
srx_layout__SignalGraph16_t sn_layout__signal_graph_new(void);
srx_res_u32_layout__LayoutError_t sn_layout__signal_add_node(srx_layout__SignalGraph16_t * sn_v_g, uint64_t sn_v_init_val);
srx_res_u32_layout__LayoutError_t sn_layout__signal_set_parent(srx_layout__SignalGraph16_t * sn_v_g, uint32_t sn_v_child, uint32_t sn_v_parent);
srx_res_u32_layout__LayoutError_t sn_layout__signal_update_value(srx_layout__SignalGraph16_t * sn_v_g, uint32_t sn_v_node, uint64_t sn_v_next_val);
srx_platform__GpuRecoveryState_t sn_platform__recovery_new(void);
uint64_t sn_platform__recovery_record_reset(srx_platform__GpuRecoveryState_t * sn_v_r, uint64_t sn_v_now_ms, uint8_t sn_v_has_display, uint8_t sn_v_has_tty, uint8_t sn_v_sw_ok);
typedef struct srx_res_u32_platform__PlatformError {
    uint8_t is_ok;
    union {
        uint32_t ok;
        uint64_t err;
    } data;
} srx_res_u32_platform__PlatformError_t;
SRX_STATIC_ASSERT(sizeof(srx_res_u32_platform__PlatformError_t) == 16u, "srx_res_u32_platform__PlatformError_t size");

srx_res_u32_platform__PlatformError_t sn_platform__shm_validate_header(uint32_t sn_v_magic, uint32_t sn_v_version, uint32_t sn_v_payload_bytes, uint64_t sn_v_seq_before, uint64_t sn_v_seq_after, uint32_t sn_v_retries);
srx_render__FramePacer_t sn_render__pacer_new(uint64_t sn_v_mode);
uint64_t sn_render__pacer_interval_us(uint64_t sn_v_mode);
typedef struct srx_opt_u64 {
    uint8_t is_some;
    uint64_t value;
} srx_opt_u64_t;
SRX_STATIC_ASSERT(sizeof(srx_opt_u64_t) == 16u, "srx_opt_u64_t size");

srx_opt_u64_t sn_render__pacer_next_deadline(const srx_render__FramePacer_t * sn_v_p, uint64_t sn_v_now_us, uint8_t sn_v_dirty);
void sn_render__pacer_mark_presented(srx_render__FramePacer_t * sn_v_p, uint64_t sn_v_now_us);
srx_render__FailoverMachine_t sn_render__failover_new(void);
uint64_t sn_render__failover_on_device_lost(srx_render__FailoverMachine_t * sn_v_m, uint64_t sn_v_elapsed_ms);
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
uint8_t sn_sbc__sbc_blitter_within_1080p(uint32_t sn_v_width, uint32_t sn_v_height);
uint32_t sn_sbc__sbc_format_bpp(uint64_t sn_v_fmt);
typedef struct srx_res_sbc__SwapchainSpec_sbc__SbcError {
    uint8_t is_ok;
    union {
        srx_sbc__SwapchainSpec_t ok;
        uint64_t err;
    } data;
} srx_res_sbc__SwapchainSpec_sbc__SbcError_t;
SRX_STATIC_ASSERT(sizeof(srx_res_sbc__SwapchainSpec_sbc__SbcError_t) == 32u, "srx_res_sbc__SwapchainSpec_sbc__SbcError_t size");

srx_res_sbc__SwapchainSpec_sbc__SbcError_t sn_sbc__sbc_compute_swapchain(uint32_t sn_v_width, uint32_t sn_v_height, uint64_t sn_v_fmt);
uint32_t sn_sbc__sbc_pack_rgb565(uint32_t sn_v_r, uint32_t sn_v_g, uint32_t sn_v_b);
srx_sbc__DirtyRowSpan_t sn_sbc__sbc_coalesce_span(srx_sbc__DirtyRowSpan_t sn_v_cur, uint32_t sn_v_x0, uint32_t sn_v_x1);
srx_sbc__FrameSwapState_t sn_sbc__sbc_swap_init(void);
typedef struct srx_res_u32_sbc__SbcError {
    uint8_t is_ok;
    union {
        uint32_t ok;
        uint64_t err;
    } data;
} srx_res_u32_sbc__SbcError_t;
SRX_STATIC_ASSERT(sizeof(srx_res_u32_sbc__SbcError_t) == 16u, "srx_res_u32_sbc__SbcError_t size");

srx_res_u32_sbc__SbcError_t sn_sbc__sbc_swap_acquire_back(srx_sbc__FrameSwapState_t * sn_v_s);
srx_res_u32_sbc__SbcError_t sn_sbc__sbc_swap_present(srx_sbc__FrameSwapState_t * sn_v_s);
srx_seam__IntentQueue16_t sn_seam__seam_queue_new(void);
typedef struct srx_res_u32_seam__SeamError {
    uint8_t is_ok;
    union {
        uint32_t ok;
        uint64_t err;
    } data;
} srx_res_u32_seam__SeamError_t;
SRX_STATIC_ASSERT(sizeof(srx_res_u32_seam__SeamError_t) == 16u, "srx_res_u32_seam__SeamError_t size");

srx_res_u32_seam__SeamError_t sn_seam__seam_enqueue(srx_seam__IntentQueue16_t * sn_v_q, uint64_t sn_v_kind, uint32_t sn_v_payload);
srx_res_u32_seam__SeamError_t sn_seam__seam_begin_drain(srx_seam__IntentQueue16_t * sn_v_q);
srx_res_u32_seam__SeamError_t sn_seam__seam_pop_next(srx_seam__IntentQueue16_t * sn_v_q);
void sn_seam__seam_end_drain(srx_seam__IntentQueue16_t * sn_v_q);
srx_shell__GateTracker_t sn_shell__shell_tracker_new(void);
typedef struct srx_res_u32_shell__ShellError {
    uint8_t is_ok;
    union {
        uint32_t ok;
        uint64_t err;
    } data;
} srx_res_u32_shell__ShellError_t;
SRX_STATIC_ASSERT(sizeof(srx_res_u32_shell__ShellError_t) == 16u, "srx_res_u32_shell__ShellError_t size");

srx_res_u32_shell__ShellError_t sn_shell__shell_record_gate(srx_shell__GateTracker_t * sn_v_t, uint32_t sn_v_gate_idx, uint8_t sn_v_passed);
uint8_t sn_shell__shell_all_gates_passed(const srx_shell__GateTracker_t * sn_v_t);
typedef struct srx_res_u32_web__WebErrorCode {
    uint8_t is_ok;
    union {
        uint32_t ok;
        uint64_t err;
    } data;
} srx_res_u32_web__WebErrorCode_t;
SRX_STATIC_ASSERT(sizeof(srx_res_u32_web__WebErrorCode_t) == 16u, "srx_res_u32_web__WebErrorCode_t size");

srx_res_u32_web__WebErrorCode_t sn_web__web_validate_origin(uint8_t sn_v_cross_origin_isolated, uint8_t sn_v_has_webcrypto);
srx_res_u32_web__WebErrorCode_t sn_web__web_validate_pairing_ticket(uint64_t sn_v_ttl_secs, uint8_t sn_v_already_used);
srx_res_u32_web__WebErrorCode_t sn_web__web_validate_relay_dial(uint8_t sn_v_airgap_local, uint8_t sn_v_allowlisted);
uint8_t sn_web__web_check_bundle_budget(uint32_t sn_v_gzip_bytes, uint32_t sn_v_wgsl_bytes);
uint8_t sn_web__web_check_tv_soak(uint32_t sn_v_duration_hours, uint64_t sn_v_rss_slope_bytes);
uint64_t sn_widgets__viewport_thumb_height(uint64_t sn_v_viewport_h, uint64_t sn_v_total_h);
uint32_t sn_widgets__tv_overscan_margin_px(uint32_t sn_v_extent_px);
srx_widgets__SafetyCapsuleState_t sn_widgets__safety_capsule_new(uint64_t sn_v_tier, uint8_t sn_v_cvd_safe, uint8_t sn_v_pending_approval);
uint8_t sn_widgets__safety_handle_esc(srx_widgets__SafetyCapsuleState_t * sn_v_c);
void sn_widgets__safety_minimize_explicit(srx_widgets__SafetyCapsuleState_t * sn_v_c);
uint32_t sn_widgets__safety_risk_code(uint64_t sn_v_tier);
uint32_t sn_prangri_core_parity_suite(void);

#ifdef __cplusplus
}
#endif

#endif /* SRX_ABI_PRANGRI_CORE_H */
