/*
 * Wave 4 G8 Stage 2 self-hosted layout, frame-union, ISO C11 §5.2.4.1 guard,
 * and ModuleSeam header parity driver (strict ISO C11).
 */

#include "emitter.h"

#include <ctype.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

SRX_STATIC_ASSERT(SRX_ABI_VERSION == 1u, "SRX_ABI_VERSION mismatch");
SRX_STATIC_ASSERT(sizeof(srx_EmitLayoutPod_t) == 16u, "EmitLayoutPod size");
SRX_STATIC_ASSERT(sizeof(srx_EmitFramePod_t) == 16u, "EmitFramePod size");
SRX_STATIC_ASSERT(sizeof(srx_EmitStatusPod_t) == 16u, "EmitStatusPod size");

static int run_self_tests(void) {
    uint32_t expected_sizes[16] = { 0u, 1u, 1u, 2u, 4u, 8u, 1u, 2u, 4u, 8u, 4u, 8u, 16u, 16u, 8u, 8u };
    uint32_t expected_aligns[16] = { 1u, 1u, 1u, 2u, 4u, 8u, 1u, 2u, 4u, 8u, 4u, 8u, 8u, 8u, 8u, 8u };
    uint32_t i = 0u;
    srx_EmitLayoutPod_t lay;
    srx_EmitFramePod_t fr;
    const char *raw_guard = "wave4-emit";
    char guard_buf[16];

    /* 1. All 16 SnTypeKind sizes and alignments. */
    for (i = 0u; i < 16u; ++i) {
        if (sn_emit_ty_size(i) != expected_sizes[i] || sn_emit_ty_align(i) != expected_aligns[i]) {
            fprintf(stderr, "type size/align mismatch for kind=%u\n", i);
            return 1;
        }
    }

    /* 2. Struct layout parity: srx_slice_t (16 B), CheckDiagPod (16 B), EffectMaskPod (8 B), empty (1 B). */
    lay = sn_emit_layout_init();
    lay = sn_emit_layout_push_field(lay, SRX_SNTYPEKIND_TYU32);
    lay = sn_emit_layout_push_field(lay, SRX_SNTYPEKIND_TYU32);
    lay = sn_emit_layout_push_field(lay, SRX_SNTYPEKIND_TYU32);
    lay = sn_emit_layout_push_field(lay, SRX_SNTYPEKIND_TYU32);
    lay = sn_emit_layout_finish(lay);
    if (lay.size != 16u || lay.align != 4u || lay.field_count != 4u) {
        fprintf(stderr, "srx_slice_t layout mismatch\n");
        return 1;
    }

    lay = sn_emit_layout_init();
    if (sn_emit_field_offset(lay.size, SRX_SNTYPEKIND_TYU32) != 0u) return 1;
    lay = sn_emit_layout_push_field(lay, SRX_SNTYPEKIND_TYU32);
    if (sn_emit_field_offset(lay.size, SRX_SNTYPEKIND_TYU32) != 4u) return 1;
    lay = sn_emit_layout_push_field(lay, SRX_SNTYPEKIND_TYU32);
    if (sn_emit_field_offset(lay.size, SRX_SNTYPEKIND_TYBOOL) != 8u) return 1;
    lay = sn_emit_layout_push_field(lay, SRX_SNTYPEKIND_TYBOOL);
    if (sn_emit_field_offset(lay.size, SRX_SNTYPEKIND_TYBOOL) != 9u) return 1;
    lay = sn_emit_layout_push_field(lay, SRX_SNTYPEKIND_TYBOOL);
    if (sn_emit_field_offset(lay.size, SRX_SNTYPEKIND_TYU16) != 10u) return 1;
    lay = sn_emit_layout_push_field(lay, SRX_SNTYPEKIND_TYU16);
    if (sn_emit_field_offset(lay.size, SRX_SNTYPEKIND_TYU32) != 12u) return 1;
    lay = sn_emit_layout_push_field(lay, SRX_SNTYPEKIND_TYU32);
    lay = sn_emit_layout_finish(lay);
    if (lay.size != 16u || lay.align != 4u) {
        fprintf(stderr, "CheckDiagPod layout mismatch\n");
        return 1;
    }

    lay = sn_emit_layout_init();
    if (sn_emit_field_offset(lay.size, SRX_SNTYPEKIND_TYU16) != 0u) return 1;
    lay = sn_emit_layout_push_field(lay, SRX_SNTYPEKIND_TYU16);
    if (sn_emit_field_offset(lay.size, SRX_SNTYPEKIND_TYU8) != 2u) return 1;
    lay = sn_emit_layout_push_field(lay, SRX_SNTYPEKIND_TYU8);
    if (sn_emit_field_offset(lay.size, SRX_SNTYPEKIND_TYBOOL) != 3u) return 1;
    lay = sn_emit_layout_push_field(lay, SRX_SNTYPEKIND_TYBOOL);
    if (sn_emit_field_offset(lay.size, SRX_SNTYPEKIND_TYBOOL) != 4u) return 1;
    lay = sn_emit_layout_push_field(lay, SRX_SNTYPEKIND_TYBOOL);
    if (sn_emit_field_offset(lay.size, SRX_SNTYPEKIND_TYBOOL) != 5u) return 1;
    lay = sn_emit_layout_push_field(lay, SRX_SNTYPEKIND_TYBOOL);
    if (sn_emit_field_offset(lay.size, SRX_SNTYPEKIND_TYU16) != 6u) return 1;
    lay = sn_emit_layout_push_field(lay, SRX_SNTYPEKIND_TYU16);
    lay = sn_emit_layout_finish(lay);
    if (lay.size != 8u || lay.align != 2u) {
        fprintf(stderr, "EffectMaskPod layout mismatch\n");
        return 1;
    }

    lay = sn_emit_layout_finish(sn_emit_layout_init());
    if (lay.size != 1u || lay.align != 1u) {
        fprintf(stderr, "empty struct layout mismatch\n");
        return 1;
    }

    /* 3. Frame union overlapping. */
    fr = sn_emit_frame_init(1u, 0u);
    fr = sn_emit_frame_push_local(fr, 16u);
    fr = sn_emit_frame_overlap_subframe(fr, 32u);
    fr = sn_emit_frame_overlap_subframe(fr, 96u);
    fr = sn_emit_frame_overlap_subframe(fr, 48u);
    if (fr.frame_bytes != 16u || fr.union_max_bytes != 96u || sn_emit_frame_total_bytes(fr) != 112u) {
        fprintf(stderr, "frame union overlap mismatch\n");
        return 1;
    }

    /* Overflow saturation in alignment, layout push, and frame byte totals. */
    if (sn_emit_align_up(UINT32_MAX - 1u, 8u) != UINT32_MAX) {
        fprintf(stderr, "emit_align_up overflow wrapped\n");
        return 1;
    }
    srx_EmitLayoutPod_t max_lay = { UINT32_MAX - 2u, 4u, UINT32_MAX, 0u };
    max_lay = sn_emit_layout_push_field(max_lay, SRX_SNTYPEKIND_TYU64);
    if (max_lay.size != UINT32_MAX || max_lay.field_count != UINT32_MAX) {
        fprintf(stderr, "emit_layout_push_field overflow wrapped\n");
        return 1;
    }
    srx_EmitFramePod_t max_fr = sn_emit_frame_init(1u, 0u);
    max_fr = sn_emit_frame_push_local(max_fr, UINT32_MAX - 8u);
    max_fr = sn_emit_frame_push_local(max_fr, 64u);
    max_fr = sn_emit_frame_overlap_subframe(max_fr, 128u);
    if (max_fr.frame_bytes != UINT32_MAX || sn_emit_frame_total_bytes(max_fr) != UINT32_MAX) {
        fprintf(stderr, "emit_frame overflow wrapped\n");
        return 1;
    }

    /* 4. Negative and boundary lowering guards. */
    if (sn_emit_validate_fn_lowering(0u, 1023u, 127u, 1u, 0u) != SRX_EMITERRCODE_EMITOK
        || sn_emit_validate_fn_lowering(0u, 0u, 0u, 2u, 0u) != SRX_EMITERRCODE_EMITABIVERSIONMISMATCH
        || sn_emit_validate_fn_lowering(1u, 0u, 0u, 1u, 0u) != SRX_EMITERRCODE_EMITCRYPTOLEAFBANNED
        || sn_emit_validate_fn_lowering(0u, 0u, 0u, 1u, 1u) != SRX_EMITERRCODE_EMITSECRETPLAINTEXTFIELD
        || sn_emit_validate_fn_lowering(0u, 1024u, 0u, 1u, 0u) != SRX_EMITERRCODE_EMITSWITCHLIMITEXCEEDED
        || sn_emit_validate_fn_lowering(0u, 0u, 128u, 1u, 0u) != SRX_EMITERRCODE_EMITNESTINGLIMITEXCEEDED) {
        fprintf(stderr, "fn lowering guard check failed\n");
        return 1;
    }

    /* 5. Header guard upper-casing. */
    for (i = 0u; raw_guard[i] != '\0'; ++i) {
        guard_buf[i] = (char)sn_emit_c_guard_char((uint8_t)raw_guard[i]);
    }
    guard_buf[i] = '\0';
    if (strcmp(guard_buf, "WAVE4_EMIT") != 0) {
        fprintf(stderr, "guard char mismatch: got '%s'\n", guard_buf);
        return 1;
    }
    return 0;
}

typedef struct StrBuf {
    char *data;
    size_t len;
    size_t cap;
} StrBuf;

static int sb_reserve(StrBuf *sb, size_t extra) {
    size_t need = sb->len + extra + 1u;
    if (need <= sb->cap) {
        return 0;
    }
    size_t next = (sb->cap == 0u) ? 512u : sb->cap;
    while (next < need) {
        next *= 2u;
    }
    char *grown = (char *)realloc(sb->data, next);
    if (grown == NULL) {
        return 1;
    }
    sb->data = grown;
    sb->cap = next;
    return 0;
}

static int sb_append_mem(StrBuf *sb, const char *s, size_t n) {
    if (sb_reserve(sb, n) != 0) {
        return 1;
    }
    memcpy(sb->data + sb->len, s, n);
    sb->len += n;
    sb->data[sb->len] = '\0';
    return 0;
}

static int sb_append(StrBuf *sb, const char *s) {
    return sb_append_mem(sb, s, strlen(s));
}

static int sb_append_u32(StrBuf *sb, uint32_t v) {
    char tmp[32];
    int n = snprintf(tmp, sizeof(tmp), "%u", v);
    if (n < 0) return 1;
    return sb_append_mem(sb, tmp, (size_t)n);
}

static int sb_append_upper(StrBuf *sb, const char *s, size_t n) {
    size_t i = 0u;
    if (sb_reserve(sb, n) != 0) return 1;
    for (i = 0u; i < n; ++i) {
        sb->data[sb->len++] = (char)sn_emit_c_guard_char((uint8_t)s[i]);
    }
    sb->data[sb->len] = '\0';
    return 0;
}

static uint8_t *read_file_bytes(const char *path, size_t *out_len) {
    FILE *fp = fopen(path, "rb");
    uint8_t *buf = NULL;
    size_t cap = 4096u;
    size_t len = 0u;
    if (fp == NULL) return NULL;
    buf = (uint8_t *)malloc(cap + 1u);
    if (buf == NULL) {
        fclose(fp);
        return NULL;
    }
    for (;;) {
        size_t avail = cap - len;
        size_t got = 0u;
        if (avail == 0u) {
            uint8_t *grown = NULL;
            cap *= 2u;
            grown = (uint8_t *)realloc(buf, cap + 1u);
            if (grown == NULL) {
                free(buf);
                fclose(fp);
                return NULL;
            }
            buf = grown;
            avail = cap - len;
        }
        got = fread(buf + len, 1u, avail, fp);
        len += got;
        if (got < avail) {
            if (ferror(fp)) {
                free(buf);
                fclose(fp);
                return NULL;
            }
            break;
        }
    }
    fclose(fp);
    buf[len] = 0u;
    *out_len = len;
    return buf;
}

typedef enum TokKind {
    TK_IDENT = 0,
    TK_LBRACE,
    TK_RBRACE,
    TK_COLON,
    TK_COMMA,
    TK_AT,
    TK_FATARROW,
    TK_OTHER
} TokKind;

typedef struct Tok {
    TokKind kind;
    size_t start;
    size_t len;
    uint32_t line;
} Tok;

typedef struct TokVec {
    Tok *items;
    size_t len;
    size_t cap;
} TokVec;

static int tok_push(TokVec *v, Tok t) {
    if (v->len == v->cap) {
        size_t next = (v->cap == 0u) ? 256u : (v->cap * 2u);
        Tok *grown = (Tok *)realloc(v->items, next * sizeof(Tok));
        if (grown == NULL) return 1;
        v->items = grown;
        v->cap = next;
    }
    v->items[v->len++] = t;
    return 0;
}

static int tokenize_file(const uint8_t *bytes, size_t len, TokVec *out) {
    size_t i = 0u;
    uint32_t line = 1u;
    while (i < len) {
        uint8_t ch = bytes[i];
        uint8_t next = (i + 1u < len) ? bytes[i + 1u] : 0u;
        Tok t;
        t.start = i;
        t.len = 1u;
        t.line = line;
        if (ch == (uint8_t)' ' || ch == (uint8_t)'\t' || ch == (uint8_t)'\r') {
            i += 1u;
            continue;
        }
        if (ch == (uint8_t)'\n') {
            line += 1u;
            i += 1u;
            continue;
        }
        if (ch == (uint8_t)'/' && next == (uint8_t)'/') {
            while (i < len && bytes[i] != (uint8_t)'\n') {
                i += 1u;
            }
            continue;
        }
        if (ch == (uint8_t)'"') {
            i += 1u;
            while (i < len && bytes[i] != (uint8_t)'"') {
                if (bytes[i] == (uint8_t)'\n') line += 1u;
                if (bytes[i] == (uint8_t)'\\' && i + 1u < len) {
                    if (bytes[i + 1u] == (uint8_t)'\n') line += 1u;
                    i += 2u;
                } else {
                    i += 1u;
                }
            }
            if (i < len) i += 1u;
            t.kind = TK_OTHER;
            t.len = i - t.start;
            if (tok_push(out, t) != 0) return 1;
            continue;
        }
        if (ch == (uint8_t)'=' && next == (uint8_t)'>') {
            t.kind = TK_FATARROW;
            t.len = 2u;
            i += 2u;
            if (tok_push(out, t) != 0) return 1;
            continue;
        }
        if (isalpha((unsigned char)ch) || ch == (uint8_t)'_') {
            size_t start = i;
            while (i < len && (isalnum((unsigned char)bytes[i]) || bytes[i] == (uint8_t)'_')) {
                i += 1u;
            }
            t.kind = TK_IDENT;
            t.start = start;
            t.len = i - start;
            if (tok_push(out, t) != 0) return 1;
            continue;
        }
        if (ch == (uint8_t)'{') t.kind = TK_LBRACE;
        else if (ch == (uint8_t)'}') t.kind = TK_RBRACE;
        else if (ch == (uint8_t)':') t.kind = TK_COLON;
        else if (ch == (uint8_t)',') t.kind = TK_COMMA;
        else if (ch == (uint8_t)'@') t.kind = TK_AT;
        else t.kind = TK_OTHER;
        i += 1u;
        if (tok_push(out, t) != 0) return 1;
    }
    return 0;
}

static int tok_is_kw(const Tok *t, const uint8_t *bytes, const char *kw) {
    size_t klen = strlen(kw);
    return t->kind == TK_IDENT && t->len == klen && memcmp(bytes + t->start, kw, klen) == 0;
}

static uint32_t ty_kind_from_name(const char *name, size_t len, const char **c_name_out) {
    if (len == 4u && memcmp(name, "Unit", 4u) == 0) { *c_name_out = "void"; return SRX_SNTYPEKIND_TYUNIT; }
    if (len == 4u && memcmp(name, "Bool", 4u) == 0) { *c_name_out = "uint8_t"; return SRX_SNTYPEKIND_TYBOOL; }
    if (len == 2u && memcmp(name, "U8", 2u) == 0) { *c_name_out = "uint8_t"; return SRX_SNTYPEKIND_TYU8; }
    if (len == 3u && memcmp(name, "U16", 3u) == 0) { *c_name_out = "uint16_t"; return SRX_SNTYPEKIND_TYU16; }
    if (len == 3u && memcmp(name, "U32", 3u) == 0) { *c_name_out = "uint32_t"; return SRX_SNTYPEKIND_TYU32; }
    if (len == 3u && memcmp(name, "U64", 3u) == 0) { *c_name_out = "uint64_t"; return SRX_SNTYPEKIND_TYU64; }
    if (len == 2u && memcmp(name, "I8", 2u) == 0) { *c_name_out = "int8_t"; return SRX_SNTYPEKIND_TYI8; }
    if (len == 3u && memcmp(name, "I16", 3u) == 0) { *c_name_out = "int16_t"; return SRX_SNTYPEKIND_TYI16; }
    if (len == 3u && memcmp(name, "I32", 3u) == 0) { *c_name_out = "int32_t"; return SRX_SNTYPEKIND_TYI32; }
    if (len == 3u && memcmp(name, "I64", 3u) == 0) { *c_name_out = "int64_t"; return SRX_SNTYPEKIND_TYI64; }
    if (len == 3u && memcmp(name, "F32", 3u) == 0) { *c_name_out = "float"; return SRX_SNTYPEKIND_TYF32; }
    if (len == 3u && memcmp(name, "F64", 3u) == 0) { *c_name_out = "double"; return SRX_SNTYPEKIND_TYF64; }
    if (len == 3u && memcmp(name, "Str", 3u) == 0) { *c_name_out = "srx_slice_t"; return SRX_SNTYPEKIND_TYSTR; }
    if (len == 5u && memcmp(name, "Bytes", 5u) == 0) { *c_name_out = "srx_slice_t"; return SRX_SNTYPEKIND_TYBYTES; }
    if (len == 6u && memcmp(name, "Secret", 6u) == 0) { *c_name_out = "uint64_t"; return SRX_SNTYPEKIND_TYSECRETHANDLE; }
    *c_name_out = "uint64_t";
    return SRX_SNTYPEKIND_TYNAMED;
}

static int verify_header_prefix(const char *sn_path, const char *crate_name, const char *h_path) {
    size_t sn_len = 0u;
    size_t h_len = 0u;
    uint8_t *sn_bytes = read_file_bytes(sn_path, &sn_len);
    uint8_t *h_bytes = read_file_bytes(h_path, &h_len);
    TokVec toks = { NULL, 0u, 0u };
    StrBuf sb = { NULL, 0u, 0u };
    size_t i = 0u;
    int brace_depth = 0;
    int pending_pub = 0;
    int rc = 0;

    if (sn_bytes == NULL || h_bytes == NULL) {
        fprintf(stderr, "emitter: failed reading %s or %s\n", sn_path, h_path);
        rc = 1;
        goto cleanup;
    }
    if (tokenize_file(sn_bytes, sn_len, &toks) != 0) {
        fprintf(stderr, "emitter: out of memory tokenizing %s\n", sn_path);
        rc = 1;
        goto cleanup;
    }

    if (sb_append(&sb, "#ifndef SRX_ABI_") != 0
        || sb_append_upper(&sb, crate_name, strlen(crate_name)) != 0
        || sb_append(&sb, "_H\n#define SRX_ABI_") != 0
        || sb_append_upper(&sb, crate_name, strlen(crate_name)) != 0
        || sb_append(&sb, "_H\n\n#include <stddef.h>\n#include <stdint.h>\n\n") != 0
        || sb_append(&sb, "#define SRX_ABI_VERSION 1u\n\n") != 0
        || sb_append(&sb, "#ifndef SRX_STATIC_ASSERT\n") != 0
        || sb_append(&sb, "#if defined(__cplusplus) || (defined(__STDC_VERSION__) && __STDC_VERSION__ >= 202311L)\n") != 0
        || sb_append(&sb, "#define SRX_STATIC_ASSERT(cond, msg) static_assert(cond, msg)\n") != 0
        || sb_append(&sb, "#else\n") != 0
        || sb_append(&sb, "#define SRX_STATIC_ASSERT(cond, msg) _Static_assert(cond, msg)\n") != 0
        || sb_append(&sb, "#endif\n#endif\n\n") != 0
        || sb_append(&sb, "#ifndef SRX_ZERO_INIT\n") != 0
        || sb_append(&sb, "#if defined(__cplusplus) || (defined(__STDC_VERSION__) && __STDC_VERSION__ >= 202311L)\n") != 0
        || sb_append(&sb, "#define SRX_ZERO_INIT {}\n") != 0
        || sb_append(&sb, "#else\n") != 0
        || sb_append(&sb, "#define SRX_ZERO_INIT {0}\n") != 0
        || sb_append(&sb, "#endif\n#endif\n\n") != 0
        || sb_append(&sb, "#ifndef SRX_SLICE_LIT\n") != 0
        || sb_append(&sb, "#ifdef __cplusplus\n") != 0
        || sb_append(&sb, "#define SRX_SLICE_LIT(len_u) srx_slice_t{0u, 0u, (len_u), 0u}\n") != 0
        || sb_append(&sb, "#else\n") != 0
        || sb_append(&sb, "#define SRX_SLICE_LIT(len_u) (srx_slice_t){0u, 0u, (len_u), 0u}\n") != 0
        || sb_append(&sb, "#endif\n#endif\n\n") != 0
        || sb_append(&sb, "#ifdef __cplusplus\nextern \"C\" {\n#endif\n\n") != 0
        || sb_append(&sb, "#ifndef SRX_SLICE_T_DEFINED\n#define SRX_SLICE_T_DEFINED\n") != 0
        || sb_append(&sb, "typedef struct srx_slice {\n") != 0
        || sb_append(&sb, "    uint32_t arena_id;\n") != 0
        || sb_append(&sb, "    uint32_t offset;\n") != 0
        || sb_append(&sb, "    uint32_t len;\n") != 0
        || sb_append(&sb, "    uint32_t reserved;\n") != 0
        || sb_append(&sb, "} srx_slice_t;\n") != 0
        || sb_append(&sb, "SRX_STATIC_ASSERT(sizeof(srx_slice_t) == 16u, \"srx_slice_t size\");\n") != 0
        || sb_append(&sb, "SRX_STATIC_ASSERT(offsetof(srx_slice_t, offset) == 4u, \"srx_slice_t offset\");\n#endif\n\n") != 0) {
        rc = 1;
        goto cleanup;
    }

    /* Emit all pub enum definitions first (matches c11.rs). */
    brace_depth = 0;
    pending_pub = 0;
    i = 0u;
    while (i < toks.len) {
        const Tok *t = &toks.items[i];
        if (t->kind == TK_LBRACE) {
            brace_depth += 1;
            pending_pub = 0;
            i += 1u;
            continue;
        }
        if (t->kind == TK_RBRACE) {
            if (brace_depth > 0) brace_depth -= 1;
            i += 1u;
            continue;
        }
        if (brace_depth == 0 && tok_is_kw(t, sn_bytes, "pub")) {
            pending_pub = 1;
            i += 1u;
            continue;
        }
        if (brace_depth == 0 && pending_pub && tok_is_kw(t, sn_bytes, "enum")
            && i + 2u < toks.len && toks.items[i + 1u].kind == TK_IDENT
            && toks.items[i + 2u].kind == TK_LBRACE) {
            const Tok *ename = &toks.items[i + 1u];
            size_t cur = i + 3u;
            uint32_t v_idx = 0u;
            size_t v_total = 0u;
            size_t scan = cur;
            pending_pub = 0;
            while (scan < toks.len && toks.items[scan].kind != TK_RBRACE) {
                if (toks.items[scan].kind == TK_IDENT) v_total += 1u;
                scan += 1u;
            }
            if (sb_append(&sb, "enum srx_") != 0
                || sb_append_mem(&sb, (const char *)(sn_bytes + ename->start), ename->len) != 0
                || sb_append(&sb, " {\n") != 0) {
                rc = 1;
                goto cleanup;
            }
            if (v_total == 0u) {
                if (sb_append(&sb, "    SRX_") != 0
                    || sb_append_upper(&sb, (const char *)(sn_bytes + ename->start), ename->len) != 0
                    || sb_append(&sb, "_NONE = 0u\n") != 0) {
                    rc = 1;
                    goto cleanup;
                }
            } else {
                while (cur < toks.len && toks.items[cur].kind != TK_RBRACE) {
                    if (toks.items[cur].kind == TK_IDENT) {
                        const Tok *vt = &toks.items[cur];
                        if (sb_append(&sb, "    SRX_") != 0
                            || sb_append_upper(&sb, (const char *)(sn_bytes + ename->start), ename->len) != 0
                            || sb_append(&sb, "_") != 0
                            || sb_append_upper(&sb, (const char *)(sn_bytes + vt->start), vt->len) != 0
                            || sb_append(&sb, " = ") != 0
                            || sb_append_u32(&sb, v_idx) != 0
                            || sb_append(&sb, (v_idx + 1u < v_total) ? "u,\n" : "u\n") != 0) {
                            rc = 1;
                            goto cleanup;
                        }
                        v_idx += 1u;
                    }
                    cur += 1u;
                }
            }
            if (sb_append(&sb, "};\n\n") != 0) {
                rc = 1;
                goto cleanup;
            }
            i = (cur < toks.len) ? (cur + 1u) : cur;
            continue;
        }
        if (brace_depth == 0 && !tok_is_kw(t, sn_bytes, "pub")) {
            pending_pub = 0;
        }
        i += 1u;
    }

    /* Emit all struct definitions using emitter.sn layout functions. */
    brace_depth = 0;
    i = 0u;
    while (i < toks.len) {
        const Tok *t = &toks.items[i];
        if (t->kind == TK_LBRACE) {
            brace_depth += 1;
            i += 1u;
            continue;
        }
        if (t->kind == TK_RBRACE) {
            if (brace_depth > 0) brace_depth -= 1;
            i += 1u;
            continue;
        }
        if (brace_depth == 0 && tok_is_kw(t, sn_bytes, "struct")
            && i + 2u < toks.len && toks.items[i + 1u].kind == TK_IDENT
            && toks.items[i + 2u].kind == TK_LBRACE) {
            const Tok *sname = &toks.items[i + 1u];
            size_t cur = i + 3u;
            size_t start_fields = cur;
            srx_EmitLayoutPod_t lay = sn_emit_layout_init();
            uint32_t field_offsets[64];
            size_t f_idx = 0u;
            size_t f_count = 0u;

            if (sb_append(&sb, "typedef struct srx_") != 0
                || sb_append_mem(&sb, (const char *)(sn_bytes + sname->start), sname->len) != 0
                || sb_append(&sb, " {\n") != 0) {
                rc = 1;
                goto cleanup;
            }
            while (cur < toks.len && toks.items[cur].kind != TK_RBRACE) {
                if (toks.items[cur].kind == TK_IDENT && cur + 2u < toks.len
                    && toks.items[cur + 1u].kind == TK_COLON
                    && toks.items[cur + 2u].kind == TK_IDENT) {
                    const Tok *fname = &toks.items[cur];
                    const Tok *ftype = &toks.items[cur + 2u];
                    const char *cname = NULL;
                    uint32_t tk = ty_kind_from_name(
                        (const char *)(sn_bytes + ftype->start), ftype->len, &cname);
                    if (f_count >= 64u) {
                        fprintf(stderr, "emitter: too many struct fields in %s\n", sn_path);
                        rc = 1;
                        goto cleanup;
                    }
                    field_offsets[f_count++] = sn_emit_field_offset(lay.size, tk);
                    lay = sn_emit_layout_push_field(lay, tk);
                    if (sb_append(&sb, "    ") != 0
                        || sb_append(&sb, cname) != 0
                        || sb_append(&sb, " ") != 0
                        || sb_append_mem(&sb, (const char *)(sn_bytes + fname->start), fname->len) != 0
                        || sb_append(&sb, ";\n") != 0) {
                        rc = 1;
                        goto cleanup;
                    }
                    cur += 3u;
                    continue;
                }
                cur += 1u;
            }
            if (f_count == 0u) {
                if (sb_append(&sb, "    uint8_t sn_pad;\n") != 0) {
                    rc = 1;
                    goto cleanup;
                }
            }
            lay = sn_emit_layout_finish(lay);
            if (sb_append(&sb, "} srx_") != 0
                || sb_append_mem(&sb, (const char *)(sn_bytes + sname->start), sname->len) != 0
                || sb_append(&sb, "_t;\nSRX_STATIC_ASSERT(sizeof(srx_") != 0
                || sb_append_mem(&sb, (const char *)(sn_bytes + sname->start), sname->len) != 0
                || sb_append(&sb, "_t) == ") != 0
                || sb_append_u32(&sb, lay.size) != 0
                || sb_append(&sb, "u, \"srx_") != 0
                || sb_append_mem(&sb, (const char *)(sn_bytes + sname->start), sname->len) != 0
                || sb_append(&sb, "_t size\");\n") != 0) {
                rc = 1;
                goto cleanup;
            }
            cur = start_fields;
            while (cur < toks.len && toks.items[cur].kind != TK_RBRACE) {
                if (toks.items[cur].kind == TK_IDENT && cur + 2u < toks.len
                    && toks.items[cur + 1u].kind == TK_COLON
                    && toks.items[cur + 2u].kind == TK_IDENT) {
                    const Tok *fname = &toks.items[cur];
                    if (sb_append(&sb, "SRX_STATIC_ASSERT(offsetof(srx_") != 0
                        || sb_append_mem(&sb, (const char *)(sn_bytes + sname->start), sname->len) != 0
                        || sb_append(&sb, "_t, ") != 0
                        || sb_append_mem(&sb, (const char *)(sn_bytes + fname->start), fname->len) != 0
                        || sb_append(&sb, ") == ") != 0
                        || sb_append_u32(&sb, field_offsets[f_idx++]) != 0
                        || sb_append(&sb, "u, \"srx_") != 0
                        || sb_append_mem(&sb, (const char *)(sn_bytes + sname->start), sname->len) != 0
                        || sb_append(&sb, "_t.") != 0
                        || sb_append_mem(&sb, (const char *)(sn_bytes + fname->start), fname->len) != 0
                        || sb_append(&sb, "\");\n") != 0) {
                        rc = 1;
                        goto cleanup;
                    }
                    cur += 3u;
                    continue;
                }
                cur += 1u;
            }
            if (sb_append(&sb, "\n") != 0) {
                rc = 1;
                goto cleanup;
            }
            i = (cur < toks.len) ? (cur + 1u) : cur;
            continue;
        }
        i += 1u;
    }

    if (sb.len > h_len || memcmp(sb.data, h_bytes, sb.len) != 0) {
        fprintf(stderr, "emitter: header prefix mismatch for %s vs %s (emitted=%zu tracked=%zu)\n",
                sn_path, h_path, sb.len, h_len);
        fprintf(stderr, "--- emitted ---\n%s\n", sb.data);
        rc = 1;
    }

cleanup:
    free(sb.data);
    free(toks.items);
    free(sn_bytes);
    free(h_bytes);
    return rc;
}

static int scan_sn_file(const char *path, uint32_t *fns_out) {
    size_t raw_len = 0u;
    uint8_t *bytes = read_file_bytes(path, &raw_len);
    TokVec toks = { NULL, 0u, 0u };
    size_t i = 0u;
    uint32_t brace_depth = 0u;
    int pending_crypto_leaf = 0;
    uint32_t fn_count = 0u;
    int rc = 0;

    if (bytes == NULL) {
        fprintf(stderr, "emitter: failed reading %s\n", path);
        return 1;
    }
    if (tokenize_file(bytes, raw_len, &toks) != 0) {
        fprintf(stderr, "emitter: out of memory tokenizing %s\n", path);
        free(bytes);
        free(toks.items);
        return 1;
    }

    while (i < toks.len) {
        const Tok *t = &toks.items[i];
        if (brace_depth == 0u && t->kind == TK_AT && i + 1u < toks.len
            && tok_is_kw(&toks.items[i + 1u], bytes, "crypto_leaf")) {
            pending_crypto_leaf = 1;
            i += 2u;
            continue;
        }
        if (brace_depth == 0u && tok_is_kw(t, bytes, "struct")
            && i + 2u < toks.len && toks.items[i + 1u].kind == TK_IDENT
            && toks.items[i + 2u].kind == TK_LBRACE) {
            size_t cur = i + 3u;
            uint8_t has_secret = 0u;
            while (cur < toks.len && toks.items[cur].kind != TK_RBRACE) {
                if (tok_is_kw(&toks.items[cur], bytes, "Secret")) {
                    has_secret = 1u;
                }
                cur += 1u;
            }
            if (sn_emit_validate_fn_lowering(0u, 0u, 0u, SRX_ABI_VERSION, has_secret) != SRX_EMITERRCODE_EMITOK) {
                fprintf(stderr, "%s:%u: EmitSecretPlaintextField in struct '%.*s'\n",
                        path, t->line, (int)toks.items[i + 1u].len,
                        (const char *)(bytes + toks.items[i + 1u].start));
                rc = 1;
                goto cleanup;
            }
            i = (cur < toks.len) ? (cur + 1u) : cur;
            continue;
        }
        if (brace_depth == 0u && tok_is_kw(t, bytes, "fn")) {
            size_t cur = i + 1u;
            uint32_t max_depth = 0u;
            uint32_t cur_depth = 0u;
            uint32_t match_arms = 0u;
            uint32_t chk = 0u;
            int is_extern = (i > 0u && tok_is_kw(&toks.items[i - 1u], bytes, "extern"));
            fn_count += 1u;
            if (!is_extern) {
                while (cur < toks.len && toks.items[cur].kind != TK_LBRACE) {
                    cur += 1u;
                }
                if (cur < toks.len && toks.items[cur].kind == TK_LBRACE) {
                    cur_depth = 1u;
                    max_depth = 1u;
                    cur += 1u;
                    while (cur < toks.len && cur_depth > 0u) {
                        if (toks.items[cur].kind == TK_LBRACE) {
                            cur_depth += 1u;
                            if (cur_depth > max_depth) max_depth = cur_depth;
                        } else if (toks.items[cur].kind == TK_RBRACE) {
                            cur_depth -= 1u;
                        } else if (toks.items[cur].kind == TK_FATARROW) {
                            match_arms += 1u;
                        }
                        cur += 1u;
                    }
                }
            }
            chk = sn_emit_validate_fn_lowering(
                (uint8_t)pending_crypto_leaf, match_arms, max_depth, SRX_ABI_VERSION, 0u);
            if (chk != SRX_EMITERRCODE_EMITOK) {
                fprintf(stderr, "%s:%u: emitter guard error %u\n", path, t->line, chk);
                rc = 1;
                goto cleanup;
            }
            pending_crypto_leaf = 0;
            i = cur;
            continue;
        }
        if (t->kind == TK_LBRACE) {
            brace_depth += 1u;
        } else if (t->kind == TK_RBRACE && brace_depth > 0u) {
            brace_depth -= 1u;
        }
        i += 1u;
    }

    *fns_out += fn_count;

cleanup:
    free(toks.items);
    free(bytes);
    return rc;
}

int main(int argc, char **argv) {
    int argi = 1;
    uint32_t headers = 0u;
    uint32_t files = 0u;
    uint32_t total_fns = 0u;

    if (run_self_tests() != 0) {
        return 1;
    }
    while (argi < argc) {
        if (strcmp(argv[argi], "--verify-header") == 0) {
            if (argi + 3 >= argc) {
                fprintf(stderr, "usage: --verify-header <file.sn> <crate_name> <tracked.h>\n");
                return 1;
            }
            if (verify_header_prefix(argv[argi + 1], argv[argi + 2], argv[argi + 3]) != 0) {
                return 1;
            }
            headers += 1u;
            argi += 4;
            continue;
        }
        if (scan_sn_file(argv[argi], &total_fns) != 0) {
            return 1;
        }
        files += 1u;
        argi += 1;
    }
    printf("stage2 emitter ok: headers=%u files=%u fns=%u\n", headers, files, total_fns);
    return 0;
}
