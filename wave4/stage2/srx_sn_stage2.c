/*
 * Wave 4 G8 Stage 2 unified 5-module CLI driver (strict ISO C11).
 * Links lexer.o + parser.o + checker.o + emitter.o + cas.o into one binary
 * and exposes --self-test, --lex, --parse, --check, --verify-header,
 * --cas-check, and --all (plus bare positional file lease checks).
 */

#include "cas.h"

#include <ctype.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

/* Cross-module Stage 2 POD types and enums (avoid duplicate srx_slice_t includes). */
enum srx_TokKindCode {
    SRX_TOKKINDCODE_TOKIDENT = 0u,
    SRX_TOKKINDCODE_TOKINT = 1u,
    SRX_TOKKINDCODE_TOKSTR = 2u,
    SRX_TOKKINDCODE_TOKEOF = 32u,
    SRX_TOKKINDCODE_TOKINVALID = 33u
};

typedef struct srx_LexStepPod {
    uint32_t kind;
    uint32_t advance;
    uint8_t is_forbidden;
    uint8_t is_effect;
    uint16_t pad0;
} srx_LexStepPod_t;

enum srx_ParseErrCode {
    SRX_PARSEERRCODE_PARSEOK = 0u,
    SRX_PARSEERRCODE_PARSEUNBALANCEDBRACE = 1u,
    SRX_PARSEERRCODE_PARSEUNBALANCEDPAREN = 2u,
    SRX_PARSEERRCODE_PARSESECRETOPFORBIDDEN = 6u
};

enum srx_DeclKind {
    SRX_DECLKIND_DECLSTRUCT = 0u,
    SRX_DECLKIND_DECLENUM = 1u,
    SRX_DECLKIND_DECLEXTERNFN = 2u,
    SRX_DECLKIND_DECLFN = 3u
};

enum srx_DelimTok {
    SRX_DELIMTOK_DELIMLBRACE = 1u,
    SRX_DELIMTOK_DELIMRBRACE = 2u,
    SRX_DELIMTOK_DELIMLPAREN = 3u,
    SRX_DELIMTOK_DELIMRPAREN = 4u
};

enum srx_SecretOpKind {
    SRX_SECRETOPKIND_SECRETOPCTEQ = 0u,
    SRX_SECRETOPKIND_SECRETOPEQ = 1u,
    SRX_SECRETOPKIND_SECRETOPCLONE = 2u,
    SRX_SECRETOPKIND_SECRETOPINDEX = 3u
};

typedef struct srx_ParseStatePod {
    uint32_t mode;
    uint32_t brace_depth;
    uint32_t paren_depth;
    uint32_t error_code;
} srx_ParseStatePod_t;

typedef struct srx_ItemCountsPod {
    uint32_t structs;
    uint32_t enums;
    uint32_t extern_fns;
    uint32_t fns;
} srx_ItemCountsPod_t;

typedef struct srx_EffectMaskPod {
    uint16_t bits;
    uint8_t last_ord;
    uint8_t sorted_ok;
    uint8_t has_crypto;
    uint8_t has_yielding;
    uint16_t pad0;
} srx_EffectMaskPod_t;

enum srx_CheckCode {
    SRX_CHECKCODE_CHECKOK = 0u,
    SRX_CHECKCODE_ERRFORBIDDENKW = 1u,
    SRX_CHECKCODE_ERRPUBSEAMINCOMPLETE = 2u,
    SRX_CHECKCODE_ERRUNKNOWNEFFECT = 3u,
    SRX_CHECKCODE_ERREFFECTLEAK = 4u,
    SRX_CHECKCODE_ERREFFECTRECURSION = 5u,
    SRX_CHECKCODE_ERRSECRETOPACITY = 6u,
    SRX_CHECKCODE_ERRCRYPTOINC11 = 7u
};

enum srx_EmitErrCode {
    SRX_EMITERRCODE_EMITOK = 0u,
    SRX_EMITERRCODE_EMITCRYPTOLEAFBANNED = 1u,
    SRX_EMITERRCODE_EMITSWITCHLIMITEXCEEDED = 2u,
    SRX_EMITERRCODE_EMITNESTINGLIMITEXCEEDED = 3u,
    SRX_EMITERRCODE_EMITABIVERSIONMISMATCH = 4u,
    SRX_EMITERRCODE_EMITSECRETPLAINTEXTFIELD = 5u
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

typedef struct srx_EmitFramePod {
    uint32_t frame_bytes;
    uint32_t union_max_bytes;
    uint8_t has_yield;
    uint8_t is_crypto_leaf;
    uint16_t pad0;
    uint32_t switch_cases;
} srx_EmitFramePod_t;

/* Cross-module Stage 2 function prototypes. */
#ifdef __cplusplus
extern "C" {
#endif
extern uint8_t sn_lex_is_ws_inline(uint8_t sn_v_b);
extern uint8_t sn_lex_is_newline(uint8_t sn_v_b);
extern uint8_t sn_lex_is_digit(uint8_t sn_v_b);
extern uint8_t sn_lex_is_hex_digit(uint8_t sn_v_b);
extern uint8_t sn_lex_is_radix_prefix(uint8_t sn_v_b);
extern uint8_t sn_lex_is_radix_digit(uint8_t sn_v_b, uint8_t sn_v_radix);
extern uint8_t sn_lex_is_ident_start(uint8_t sn_v_b);
extern uint8_t sn_lex_is_ident_cont(uint8_t sn_v_b);
extern uint64_t sn_lex_poly131_step(uint64_t sn_v_acc, uint8_t sn_v_byte);
extern uint8_t sn_lex_is_forbidden_kw(uint32_t sn_v_len, uint64_t sn_v_poly);
extern uint8_t sn_lex_is_effect_ident(uint32_t sn_v_len, uint64_t sn_v_poly);
extern srx_LexStepPod_t sn_lex_punct_step(uint8_t sn_v_b0, uint8_t sn_v_b1);
extern srx_LexStepPod_t sn_lex_punct_step3(uint8_t sn_v_b0, uint8_t sn_v_b1, uint8_t sn_v_b2);
extern uint64_t sn_lex_stream_mix(uint64_t sn_v_acc, uint32_t sn_v_kind, uint32_t sn_v_len, uint64_t sn_v_tok_poly);

extern srx_ParseStatePod_t sn_parse_state_init(void);
extern srx_ParseStatePod_t sn_parse_step_delim(srx_ParseStatePod_t sn_v_st, uint32_t sn_v_delim);
extern uint32_t sn_parse_finalize_delims(srx_ParseStatePod_t sn_v_st);
extern srx_EffectMaskPod_t sn_parse_effect_init(void);
extern uint16_t sn_parse_effect_bit(uint8_t sn_v_eff_ord);
extern srx_EffectMaskPod_t sn_parse_effect_push(srx_EffectMaskPod_t sn_v_m, uint8_t sn_v_eff_ord);
extern srx_ItemCountsPod_t sn_parse_counts_init(void);
extern srx_ItemCountsPod_t sn_parse_count_decl(srx_ItemCountsPod_t sn_v_c, uint32_t sn_v_kind);
extern uint32_t sn_parse_validate_secret_op(uint8_t sn_v_is_secret, uint32_t sn_v_op_kind);

extern uint64_t sn_chk_poly131_step(uint64_t sn_v_acc, uint8_t sn_v_byte);
extern uint32_t sn_chk_effect_bit(uint32_t sn_v_len, uint64_t sn_v_poly);
extern uint8_t sn_chk_is_forbidden_kw(uint32_t sn_v_len, uint64_t sn_v_poly);
extern uint8_t sn_chk_is_secret_forbidden_op(uint32_t sn_v_len, uint64_t sn_v_poly);
extern uint8_t sn_chk_is_c11_banned_crypto_ident(uint32_t sn_v_len, uint64_t sn_v_poly);
extern uint32_t sn_chk_validate_pub_fn(uint8_t sn_v_is_pub, uint8_t sn_v_has_ret, uint8_t sn_v_has_effect_row, uint8_t sn_v_has_unknown_effect);
extern uint32_t sn_chk_validate_call(uint32_t sn_v_caller_effects, uint32_t sn_v_callee_effects, uint8_t sn_v_in_cycle);
extern uint32_t sn_chk_validate_secret_op(uint8_t sn_v_is_secret_var, uint8_t sn_v_op_disallowed);
extern uint8_t sn_chk_diag_auto_fixable(uint32_t sn_v_code);

extern uint32_t sn_emit_ty_size(uint32_t sn_v_ty_kind);
extern uint32_t sn_emit_ty_align(uint32_t sn_v_ty_kind);
extern uint32_t sn_emit_align_up(uint32_t sn_v_offset, uint32_t sn_v_align);
extern srx_EmitLayoutPod_t sn_emit_layout_init(void);
extern uint32_t sn_emit_field_offset(uint32_t sn_v_current_size, uint32_t sn_v_ty_kind);
extern srx_EmitLayoutPod_t sn_emit_layout_push_field(srx_EmitLayoutPod_t sn_v_layout, uint32_t sn_v_ty_kind);
extern srx_EmitLayoutPod_t sn_emit_layout_finish(srx_EmitLayoutPod_t sn_v_layout);
extern srx_EmitFramePod_t sn_emit_frame_init(uint8_t sn_v_has_yield, uint8_t sn_v_is_crypto_leaf);
extern srx_EmitFramePod_t sn_emit_frame_push_local(srx_EmitFramePod_t sn_v_frame, uint32_t sn_v_bytes);
extern srx_EmitFramePod_t sn_emit_frame_overlap_subframe(srx_EmitFramePod_t sn_v_frame, uint32_t sn_v_callee_bytes);
extern uint32_t sn_emit_frame_total_bytes(srx_EmitFramePod_t sn_v_frame);
extern uint32_t sn_emit_validate_fn_lowering(uint8_t sn_v_is_crypto_leaf, uint32_t sn_v_switch_cases, uint32_t sn_v_block_depth, uint32_t sn_v_abi_version, uint8_t sn_v_has_secret_field);
extern uint8_t sn_emit_c_guard_char(uint8_t sn_v_b);
#ifdef __cplusplus
}
#endif

SRX_STATIC_ASSERT(SRX_ABI_VERSION == 1u, "SRX_ABI_VERSION mismatch");
SRX_STATIC_ASSERT(sizeof(srx_LexStepPod_t) == 12u, "LexStepPod size");
SRX_STATIC_ASSERT(sizeof(srx_ParseStatePod_t) == 16u, "ParseStatePod size");
SRX_STATIC_ASSERT(sizeof(srx_ItemCountsPod_t) == 16u, "ItemCountsPod size");
SRX_STATIC_ASSERT(sizeof(srx_EffectMaskPod_t) == 8u, "EffectMaskPod size");
SRX_STATIC_ASSERT(sizeof(srx_EmitLayoutPod_t) == 16u, "EmitLayoutPod size");
SRX_STATIC_ASSERT(sizeof(srx_EmitFramePod_t) == 16u, "EmitFramePod size");
SRX_STATIC_ASSERT(sizeof(srx_CasLeasePod_t) == 40u, "CasLeasePod size");
SRX_STATIC_ASSERT(sizeof(srx_CasBatchPod_t) == 24u, "CasBatchPod size");
SRX_STATIC_ASSERT(sizeof(srx_CasDiagPolicyPod_t) == 8u, "CasDiagPolicyPod size");

static const uint64_t SRX_MERSENNE_61 = 2305843009213693951ULL;

#define MAX_FNS 256u
#define MAX_SECRETS 64u

typedef struct LexStats {
    uint64_t token_count;
    uint64_t effect_count;
    uint64_t stream_digest;
} LexStats_t;

typedef struct StrBuf {
    char *data;
    size_t len;
    size_t cap;
} StrBuf;

typedef enum TokKind {
    TK_IDENT = 0,
    TK_LBRACE,
    TK_RBRACE,
    TK_LPAREN,
    TK_RPAREN,
    TK_LBRACKET,
    TK_RBRACKET,
    TK_LT,
    TK_GT,
    TK_DOT,
    TK_COLON,
    TK_COMMA,
    TK_BANG,
    TK_AT,
    TK_ARROW,
    TK_FATARROW,
    TK_EQ,
    TK_EQEQ,
    TK_NE,
    TK_OTHER
} TokKind;

typedef struct Tok {
    TokKind kind;
    size_t start;
    size_t len;
    uint32_t line;
    uint64_t poly;
} Tok;

typedef struct TokVec {
    Tok *items;
    size_t len;
    size_t cap;
} TokVec;

typedef struct SecretName {
    size_t len;
    uint64_t poly;
} SecretName;

typedef struct FnRec {
    size_t name_start;
    size_t name_len;
    uint64_t name_poly;
    uint32_t line;
    uint8_t is_pub;
    uint8_t is_extern;
    uint8_t has_ret;
    uint8_t has_effect_row;
    uint8_t has_unknown_effect;
    uint32_t effect_mask;
    size_t body_start;
    size_t body_end;
    SecretName secrets[MAX_SECRETS];
    size_t secret_count;
} FnRec;

static uint64_t poly131_bytes(const uint8_t *bytes, size_t len) {
    uint64_t acc = 0u;
    size_t i = 0u;
    for (i = 0u; i < len; ++i) {
        acc = sn_lex_poly131_step(acc, bytes[i]);
    }
    return acc;
}

static uint64_t chk_poly131_str(const char *s, size_t len) {
    uint64_t acc = 0u;
    size_t i = 0u;
    for (i = 0u; i < len; ++i) {
        acc = sn_chk_poly131_step(acc, (uint8_t)s[i]);
    }
    return acc;
}

static uint64_t poly_ascii(const char *s, uint32_t *out_len) {
    uint64_t acc = 0u;
    uint32_t len = 0u;
    while (s[len] != '\0') {
        acc = sn_lex_poly131_step(acc, (uint8_t)s[len]);
        len += 1u;
    }
    *out_len = len;
    return acc;
}

static const size_t MAX_STAGE2_CLI_FILE_BYTES = 16u * 1024u * 1024u;

static uint8_t *read_file_bytes(const char *path, size_t *out_len) {
    FILE *fp = fopen(path, "rb");
    uint8_t *buf = NULL;
    size_t cap = 4096u;
    size_t len = 0u;
    if (fp == NULL) {
        return NULL;
    }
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
            if (cap >= MAX_STAGE2_CLI_FILE_BYTES || cap > (SIZE_MAX - 1u) / 2u) {
                free(buf);
                fclose(fp);
                return NULL;
            }
            cap *= 2u;
            if (cap > MAX_STAGE2_CLI_FILE_BYTES) {
                cap = MAX_STAGE2_CLI_FILE_BYTES;
            }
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
        if (len == MAX_STAGE2_CLI_FILE_BYTES) {
            int extra = fgetc(fp);
            if (extra != EOF || ferror(fp)) {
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

static int sb_reserve(StrBuf *sb, size_t extra) {
    size_t need = 0u;
    size_t next = 0u;
    char *grown = NULL;
    if (extra >= SIZE_MAX - sb->len) {
        return 1;
    }
    need = sb->len + extra + 1u;
    if (need <= sb->cap) {
        return 0;
    }
    next = (sb->cap == 0u) ? 512u : sb->cap;
    while (next < need) {
        if (next > SIZE_MAX / 2u) {
            next = need;
            break;
        }
        next *= 2u;
    }
    grown = (char *)realloc(sb->data, next);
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
    if (n < 0) {
        return 1;
    }
    return sb_append_mem(sb, tmp, (size_t)n);
}

static int sb_append_upper(StrBuf *sb, const char *s, size_t n) {
    size_t i = 0u;
    if (sb_reserve(sb, n) != 0) {
        return 1;
    }
    for (i = 0u; i < n; ++i) {
        sb->data[sb->len++] = (char)sn_emit_c_guard_char((uint8_t)s[i]);
    }
    sb->data[sb->len] = '\0';
    return 0;
}

static int tok_push(TokVec *v, Tok t) {
    if (v->len == v->cap) {
        size_t next_cap = 0u;
        Tok *grown = NULL;
        if (v->cap > (SIZE_MAX / sizeof(Tok)) / 2u) {
            return 1;
        }
        next_cap = (v->cap == 0u) ? 256u : (v->cap * 2u);
        grown = (Tok *)realloc(v->items, next_cap * sizeof(Tok));
        if (grown == NULL) {
            return 1;
        }
        v->items = grown;
        v->cap = next_cap;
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
        t.poly = 0u;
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
                if (bytes[i] == (uint8_t)'\n') {
                    line += 1u;
                }
                if (bytes[i] == (uint8_t)'\\' && i + 1u < len) {
                    if (bytes[i + 1u] == (uint8_t)'\n') {
                        line += 1u;
                    }
                    i += 2u;
                } else {
                    i += 1u;
                }
            }
            if (i < len) {
                i += 1u;
            }
            t.kind = TK_OTHER;
            t.len = i - t.start;
            if (tok_push(out, t) != 0) {
                return 1;
            }
            continue;
        }
        if (ch == (uint8_t)'-' && next == (uint8_t)'>') {
            t.kind = TK_ARROW;
            t.len = 2u;
            i += 2u;
            if (tok_push(out, t) != 0) {
                return 1;
            }
            continue;
        }
        if (ch == (uint8_t)'=' && next == (uint8_t)'>') {
            t.kind = TK_FATARROW;
            t.len = 2u;
            i += 2u;
            if (tok_push(out, t) != 0) {
                return 1;
            }
            continue;
        }
        if (ch == (uint8_t)'=' && next == (uint8_t)'=') {
            t.kind = TK_EQEQ;
            t.len = 2u;
            i += 2u;
            if (tok_push(out, t) != 0) {
                return 1;
            }
            continue;
        }
        if (ch == (uint8_t)'!' && next == (uint8_t)'=') {
            t.kind = TK_NE;
            t.len = 2u;
            i += 2u;
            if (tok_push(out, t) != 0) {
                return 1;
            }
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
            t.poly = chk_poly131_str((const char *)(bytes + start), t.len);
            if (tok_push(out, t) != 0) {
                return 1;
            }
            continue;
        }
        if (ch == (uint8_t)'{') t.kind = TK_LBRACE;
        else if (ch == (uint8_t)'}') t.kind = TK_RBRACE;
        else if (ch == (uint8_t)'(') t.kind = TK_LPAREN;
        else if (ch == (uint8_t)')') t.kind = TK_RPAREN;
        else if (ch == (uint8_t)'[') t.kind = TK_LBRACKET;
        else if (ch == (uint8_t)']') t.kind = TK_RBRACKET;
        else if (ch == (uint8_t)'<') t.kind = TK_LT;
        else if (ch == (uint8_t)'>') t.kind = TK_GT;
        else if (ch == (uint8_t)'.') t.kind = TK_DOT;
        else if (ch == (uint8_t)':') t.kind = TK_COLON;
        else if (ch == (uint8_t)',') t.kind = TK_COMMA;
        else if (ch == (uint8_t)'!') t.kind = TK_BANG;
        else if (ch == (uint8_t)'@') t.kind = TK_AT;
        else if (ch == (uint8_t)'=') t.kind = TK_EQ;
        else t.kind = TK_OTHER;
        i += 1u;
        if (tok_push(out, t) != 0) {
            return 1;
        }
    }
    return 0;
}

static int tok_is_kw(const Tok *t, const uint8_t *bytes, const char *kw) {
    size_t klen = strlen(kw);
    return t->kind == TK_IDENT && t->len == klen && memcmp(bytes + t->start, kw, klen) == 0;
}

static int is_secret_name(const SecretName *list, size_t count, size_t len, uint64_t poly) {
    size_t i = 0u;
    for (i = 0u; i < count; ++i) {
        if (list[i].len == len && list[i].poly == poly) {
            return 1;
        }
    }
    return 0;
}

static int find_fn(const FnRec *fns, size_t count, size_t len, uint64_t poly) {
    size_t i = 0u;
    for (i = 0u; i < count; ++i) {
        if (fns[i].name_len == len && fns[i].name_poly == poly) {
            return (int)i;
        }
    }
    return -1;
}

static int effect_ord_from_name(const char *name, size_t len) {
    if (len == 5u && memcmp(name, "Alloc", 5u) == 0) return 0;
    if (len == 8u && memcmp(name, "BlockFfi", 8u) == 0) return 1;
    if (len == 7u && memcmp(name, "Entropy", 7u) == 0) return 2;
    if (len == 2u && memcmp(name, "Io", 2u) == 0) return 3;
    if (len == 6u && memcmp(name, "PqcKem", 6u) == 0) return 4;
    if (len == 7u && memcmp(name, "PqcSign", 7u) == 0) return 5;
    if (len == 4u && memcmp(name, "Task", 4u) == 0) return 6;
    if (len == 5u && memcmp(name, "Timer", 5u) == 0) return 7;
    return -1;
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

static int lex_buffer(const uint8_t *bytes, size_t len, const char *path, LexStats_t *stats) {
    size_t i = 0u;
    uint32_t line = 1u;
    uint32_t col = 1u;

    stats->token_count = 0u;
    stats->effect_count = 0u;
    stats->stream_digest = 0u;

    while (i < len) {
        uint8_t b0 = bytes[i];
        uint8_t b1 = (i + 1u < len) ? bytes[i + 1u] : 0u;
        uint8_t b2 = (i + 2u < len) ? bytes[i + 2u] : 0u;
        srx_LexStepPod_t step;

        if (sn_lex_is_ws_inline(b0)) {
            i += 1u;
            col += 1u;
            continue;
        }
        if (sn_lex_is_newline(b0)) {
            i += 1u;
            line += 1u;
            col = 1u;
            continue;
        }
        if (b0 == (uint8_t)'/' && b1 == (uint8_t)'/') {
            while (i < len && !sn_lex_is_newline(bytes[i])) {
                i += 1u;
            }
            continue;
        }

        step = sn_lex_punct_step3(b0, b1, b2);
        if (step.advance > 0u) {
            stats->token_count += 1u;
            stats->stream_digest = sn_lex_stream_mix(stats->stream_digest, step.kind, step.advance, b0);
            i += (size_t)step.advance;
            col += step.advance;
            continue;
        }

        if (b0 == (uint8_t)'"') {
            size_t start = i;
            int closed = 0;
            uint64_t poly = 0u;
            i += 1u;
            col += 1u;
            while (i < len) {
                uint8_t c = bytes[i];
                if (c == (uint8_t)'"') {
                    i += 1u;
                    col += 1u;
                    closed = 1;
                    break;
                }
                if (c == (uint8_t)'\\' && i + 1u < len) {
                    poly = sn_lex_poly131_step(poly % (SRX_MERSENNE_61 / 131u), bytes[i + 1u]);
                    i += 2u;
                    col += 2u;
                } else {
                    if (sn_lex_is_newline(c)) {
                        line += 1u;
                        col = 1u;
                    } else {
                        col += 1u;
                    }
                    poly = sn_lex_poly131_step(poly % (SRX_MERSENNE_61 / 131u), c);
                    i += 1u;
                }
            }
            if (!closed) {
                fprintf(stderr, "%s:%u:%u: [LEX_UNTERM_STR] Unterminated string literal.\n", path, line, col);
                return 1;
            }
            stats->token_count += 1u;
            stats->stream_digest = sn_lex_stream_mix(
                stats->stream_digest,
                SRX_TOKKINDCODE_TOKSTR,
                (uint32_t)(i - start),
                poly
            );
            continue;
        }

        if (sn_lex_is_digit(b0)) {
            size_t start = i;
            uint64_t poly = 0u;
            if (b0 == (uint8_t)'0' && i + 1u < len && sn_lex_is_radix_prefix(bytes[i + 1u])) {
                uint8_t p = bytes[i + 1u];
                uint8_t radix = (p == (uint8_t)'x' || p == (uint8_t)'X')
                    ? 16u
                    : ((p == (uint8_t)'b' || p == (uint8_t)'B') ? 2u : 8u);
                uint32_t digits = 0u;
                poly = sn_lex_poly131_step(poly % (SRX_MERSENNE_61 / 131u), bytes[i]);
                poly = sn_lex_poly131_step(poly % (SRX_MERSENNE_61 / 131u), bytes[i + 1u]);
                i += 2u;
                col += 2u;
                while (i < len && sn_lex_is_ident_cont(bytes[i])) {
                    uint8_t c = bytes[i];
                    if (c != (uint8_t)'_') {
                        if (!sn_lex_is_radix_digit(c, radix)) {
                            fprintf(
                                stderr,
                                "%s:%u:%u: [LEX_INT_LITERAL] Invalid radix integer literal.\n",
                                path,
                                line,
                                col
                            );
                            return 1;
                        }
                        digits += 1u;
                    }
                    poly = sn_lex_poly131_step(poly % (SRX_MERSENNE_61 / 131u), c);
                    i += 1u;
                    col += 1u;
                }
                if (digits == 0u) {
                    fprintf(
                        stderr,
                        "%s:%u:%u: [LEX_INT_LITERAL] Invalid radix integer literal.\n",
                        path,
                        line,
                        col
                    );
                    return 1;
                }
            } else {
                while (i < len && (sn_lex_is_digit(bytes[i]) || bytes[i] == (uint8_t)'_')) {
                    poly = sn_lex_poly131_step(poly % (SRX_MERSENNE_61 / 131u), bytes[i]);
                    i += 1u;
                    col += 1u;
                }
            }
            stats->token_count += 1u;
            stats->stream_digest = sn_lex_stream_mix(
                stats->stream_digest,
                SRX_TOKKINDCODE_TOKINT,
                (uint32_t)(i - start),
                poly
            );
            continue;
        }

        if (sn_lex_is_ident_start(b0)) {
            size_t start = i;
            uint32_t tok_len = 0u;
            uint64_t exact_poly = 0u;
            uint64_t mix_poly = 0u;
            while (i < len && sn_lex_is_ident_cont(bytes[i])) {
                uint8_t c = bytes[i];
                if (tok_len < 8u) {
                    exact_poly = sn_lex_poly131_step(exact_poly, c);
                }
                mix_poly = sn_lex_poly131_step(mix_poly % (SRX_MERSENNE_61 / 131u), c);
                tok_len += 1u;
                i += 1u;
                col += 1u;
            }
            if (tok_len <= 8u && sn_lex_is_forbidden_kw(tok_len, exact_poly)) {
                fprintf(
                    stderr,
                    "%s:%u:%u: [SYN_FORBIDDEN_KW] Forbidden Wave 0 keyword '%.*s'.\n",
                    path,
                    line,
                    col,
                    (int)tok_len,
                    (const char *)(bytes + start)
                );
                return 1;
            }
            if (tok_len <= 8u && sn_lex_is_effect_ident(tok_len, exact_poly)) {
                stats->effect_count += 1u;
            }
            stats->token_count += 1u;
            stats->stream_digest = sn_lex_stream_mix(
                stats->stream_digest,
                SRX_TOKKINDCODE_TOKIDENT,
                tok_len,
                mix_poly
            );
            continue;
        }

        fprintf(stderr, "%s:%u:%u: [LEX_BAD_CHAR] Unexpected byte 0x%02x.\n", path, line, col, (unsigned)b0);
        return 1;
    }

    stats->token_count += 1u;
    stats->stream_digest = sn_lex_stream_mix(stats->stream_digest, SRX_TOKKINDCODE_TOKEOF, 0u, 0u);
    return 0;
}

static int parse_buffer(const uint8_t *bytes, size_t len, const char *path, srx_ItemCountsPod_t *counts_out) {
    srx_ParseStatePod_t st = sn_parse_state_init();
    srx_ItemCountsPod_t counts = sn_parse_counts_init();
    size_t i = 0u;
    int pending_extern = 0;

    while (i < len) {
        uint8_t ch = bytes[i];
        uint8_t next = (i + 1u < len) ? bytes[i + 1u] : 0u;

        if (ch == (uint8_t)'/' && next == (uint8_t)'/') {
            while (i < len && bytes[i] != (uint8_t)'\n') {
                i += 1u;
            }
            continue;
        }
        if (ch == (uint8_t)'"') {
            i += 1u;
            while (i < len && bytes[i] != (uint8_t)'"') {
                if (bytes[i] == (uint8_t)'\\' && i + 1u < len) {
                    i += 2u;
                } else {
                    i += 1u;
                }
            }
            if (i < len) {
                i += 1u;
            }
            continue;
        }
        if (ch == (uint8_t)'!' && i + 1u < len) {
            size_t j = i + 1u;
            while (j < len && (bytes[j] == (uint8_t)' ' || bytes[j] == (uint8_t)'\t')) {
                j += 1u;
            }
            if (j < len && bytes[j] == (uint8_t)'{') {
                srx_EffectMaskPod_t eff = sn_parse_effect_init();
                j += 1u;
                while (j < len && bytes[j] != (uint8_t)'}') {
                    while (j < len && (bytes[j] == (uint8_t)' ' || bytes[j] == (uint8_t)',' || bytes[j] == (uint8_t)'\t')) {
                        j += 1u;
                    }
                    if (j < len && bytes[j] != (uint8_t)'}') {
                        size_t start = j;
                        int ord = -1;
                        while (j < len && isalpha((unsigned char)bytes[j])) {
                            j += 1u;
                        }
                        ord = effect_ord_from_name((const char *)(bytes + start), j - start);
                        if (ord >= 0) {
                            eff = sn_parse_effect_push(eff, (uint8_t)ord);
                        }
                    }
                }
                if (!eff.sorted_ok) {
                    fprintf(stderr, "unsorted or invalid effect row in %s\n", path);
                    return 1;
                }
                i = (j < len) ? (j + 1u) : j;
                continue;
            }
        }
        if (ch == (uint8_t)'{') {
            st = sn_parse_step_delim(st, SRX_DELIMTOK_DELIMLBRACE);
            i += 1u;
            continue;
        }
        if (ch == (uint8_t)'}') {
            st = sn_parse_step_delim(st, SRX_DELIMTOK_DELIMRBRACE);
            i += 1u;
            continue;
        }
        if (ch == (uint8_t)'(') {
            st = sn_parse_step_delim(st, SRX_DELIMTOK_DELIMLPAREN);
            i += 1u;
            continue;
        }
        if (ch == (uint8_t)')') {
            st = sn_parse_step_delim(st, SRX_DELIMTOK_DELIMRPAREN);
            i += 1u;
            continue;
        }
        if (isalpha((unsigned char)ch) || ch == (uint8_t)'_') {
            size_t start = i;
            size_t wlen = 0u;
            while (i < len && (isalnum((unsigned char)bytes[i]) || bytes[i] == (uint8_t)'_')) {
                i += 1u;
            }
            wlen = i - start;
            if (st.brace_depth == 0u) {
                if (wlen == 6u && memcmp(bytes + start, "struct", 6u) == 0) {
                    counts = sn_parse_count_decl(counts, SRX_DECLKIND_DECLSTRUCT);
                    pending_extern = 0;
                } else if (wlen == 4u && memcmp(bytes + start, "enum", 4u) == 0) {
                    counts = sn_parse_count_decl(counts, SRX_DECLKIND_DECLENUM);
                    pending_extern = 0;
                } else if (wlen == 6u && memcmp(bytes + start, "extern", 6u) == 0) {
                    pending_extern = 1;
                } else if (wlen == 2u && memcmp(bytes + start, "fn", 2u) == 0) {
                    if (pending_extern) {
                        counts = sn_parse_count_decl(counts, SRX_DECLKIND_DECLEXTERNFN);
                        pending_extern = 0;
                    } else {
                        counts = sn_parse_count_decl(counts, SRX_DECLKIND_DECLFN);
                    }
                }
            }
            continue;
        }
        i += 1u;
    }

    if (sn_parse_finalize_delims(st) != SRX_PARSEERRCODE_PARSEOK) {
        fprintf(stderr, "unbalanced delimiters in %s\n", path);
        return 1;
    }
    *counts_out = counts;
    return 0;
}

static int check_buffer(const uint8_t *bytes, size_t raw_len, const char *path, uint32_t *fns_out, uint32_t *edges_out) {
    TokVec toks = { NULL, 0u, 0u };
    FnRec *fns = NULL;
    size_t fn_count = 0u;
    uint8_t *adj = NULL;
    uint8_t *reach = NULL;
    size_t i = 0u;
    size_t j = 0u;
    size_t k = 0u;
    int brace_depth = 0;
    uint8_t pending_pub = 0u;
    uint8_t pending_extern = 0u;
    uint32_t edge_count = 0u;
    int rc = 0;

    if (tokenize_file(bytes, raw_len, &toks) != 0) {
        fprintf(stderr, "checker: out of memory tokenizing %s\n", path);
        free(toks.items);
        return 1;
    }
    fns = (FnRec *)calloc(MAX_FNS, sizeof(FnRec));
    adj = (uint8_t *)calloc(MAX_FNS * MAX_FNS, 1u);
    reach = (uint8_t *)calloc(MAX_FNS * MAX_FNS, 1u);
    if (fns == NULL || adj == NULL || reach == NULL) {
        fprintf(stderr, "checker: out of memory allocating tables\n");
        rc = 1;
        goto cleanup;
    }

    /* Global lexical gate: forbidden keywords and Stage 1 C11 banned crypto idents. */
    for (i = 0u; i < toks.len; ++i) {
        const Tok *t = &toks.items[i];
        if (t->kind == TK_IDENT) {
            if (sn_chk_is_forbidden_kw((uint32_t)t->len, t->poly)) {
                fprintf(stderr, "%s:%u: ErrForbiddenKw '%.*s'\n",
                        path, t->line, (int)t->len, (const char *)(bytes + t->start));
                rc = 1;
                goto cleanup;
            }
            if (sn_chk_is_c11_banned_crypto_ident((uint32_t)t->len, t->poly)) {
                fprintf(stderr, "%s:%u: ErrCryptoInC11 '%.*s'\n",
                        path, t->line, (int)t->len, (const char *)(bytes + t->start));
                rc = 1;
                goto cleanup;
            }
        }
    }

    /* Pass 1: collect top-level extern fn and fn declarations. */
    i = 0u;
    while (i < toks.len) {
        const Tok *t = &toks.items[i];
        if (t->kind == TK_LBRACE) {
            brace_depth += 1;
            pending_pub = 0u;
            pending_extern = 0u;
            i += 1u;
            continue;
        }
        if (t->kind == TK_RBRACE) {
            if (brace_depth > 0) {
                brace_depth -= 1;
            }
            i += 1u;
            continue;
        }
        if (brace_depth == 0 && tok_is_kw(t, bytes, "pub")) {
            pending_pub = 1u;
            i += 1u;
            continue;
        }
        if (brace_depth == 0 && tok_is_kw(t, bytes, "extern")) {
            pending_extern = 1u;
            i += 1u;
            continue;
        }
        if (brace_depth == 0 && tok_is_kw(t, bytes, "fn")) {
            FnRec *rec = NULL;
            size_t p_depth = 0u;
            size_t name_idx = i + 1u;
            size_t cur = 0u;
            size_t param_name_idx = 0u;
            int has_param_name = 0;
            uint32_t pub_rc = 0u;

            if (fn_count >= MAX_FNS || name_idx >= toks.len || toks.items[name_idx].kind != TK_IDENT) {
                fprintf(stderr, "%s:%u: invalid fn declaration or MAX_FNS exceeded\n", path, t->line);
                rc = 1;
                goto cleanup;
            }
            rec = &fns[fn_count++];
            rec->name_start = toks.items[name_idx].start;
            rec->name_len = toks.items[name_idx].len;
            rec->name_poly = toks.items[name_idx].poly;
            rec->line = toks.items[name_idx].line;
            rec->is_pub = pending_pub;
            rec->is_extern = pending_extern;
            pending_pub = 0u;
            pending_extern = 0u;

            cur = name_idx + 1u;
            if (cur < toks.len && toks.items[cur].kind == TK_LPAREN) {
                p_depth = 1u;
                cur += 1u;
                while (cur < toks.len && p_depth > 0u) {
                    const Tok *pt = &toks.items[cur];
                    if (pt->kind == TK_LPAREN) {
                        p_depth += 1u;
                    } else if (pt->kind == TK_RPAREN) {
                        p_depth -= 1u;
                    } else if (p_depth == 1u && pt->kind == TK_IDENT && cur + 1u < toks.len
                               && toks.items[cur + 1u].kind == TK_COLON) {
                        param_name_idx = cur;
                        has_param_name = 1;
                    } else if (p_depth == 1u && pt->kind == TK_COMMA) {
                        has_param_name = 0;
                    } else if (p_depth == 1u && has_param_name && tok_is_kw(pt, bytes, "Secret")) {
                        if (rec->secret_count < MAX_SECRETS) {
                            rec->secrets[rec->secret_count].len = toks.items[param_name_idx].len;
                            rec->secrets[rec->secret_count].poly = toks.items[param_name_idx].poly;
                            rec->secret_count += 1u;
                        }
                    }
                    cur += 1u;
                }
            }

            while (cur < toks.len) {
                const Tok *ht = &toks.items[cur];
                if (rec->is_extern) {
                    if (tok_is_kw(ht, bytes, "pub") || tok_is_kw(ht, bytes, "extern")
                        || tok_is_kw(ht, bytes, "fn") || tok_is_kw(ht, bytes, "struct")
                        || tok_is_kw(ht, bytes, "enum") || tok_is_kw(ht, bytes, "const")) {
                        break;
                    }
                }
                if (ht->kind == TK_ARROW) {
                    rec->has_ret = 1u;
                    cur += 1u;
                    continue;
                }
                if (ht->kind == TK_BANG && cur + 1u < toks.len && toks.items[cur + 1u].kind == TK_LBRACE) {
                    rec->has_effect_row = 1u;
                    cur += 2u;
                    while (cur < toks.len && toks.items[cur].kind != TK_RBRACE) {
                        if (toks.items[cur].kind == TK_IDENT) {
                            uint32_t bit = sn_chk_effect_bit(
                                (uint32_t)toks.items[cur].len, toks.items[cur].poly);
                            if (bit == 0u) {
                                rec->has_unknown_effect = 1u;
                            } else {
                                rec->effect_mask |= bit;
                            }
                        }
                        cur += 1u;
                    }
                    if (cur < toks.len) {
                        cur += 1u;
                    }
                    continue;
                }
                if (!rec->is_extern && ht->kind == TK_LBRACE) {
                    size_t depth = 1u;
                    rec->body_start = cur + 1u;
                    cur += 1u;
                    while (cur < toks.len && depth > 0u) {
                        if (toks.items[cur].kind == TK_LBRACE) {
                            depth += 1u;
                        } else if (toks.items[cur].kind == TK_RBRACE) {
                            depth -= 1u;
                        }
                        cur += 1u;
                    }
                    rec->body_end = (cur > 0u) ? (cur - 1u) : 0u;
                    break;
                }
                cur += 1u;
            }

            pub_rc = sn_chk_validate_pub_fn(
                (rec->is_pub && !rec->is_extern) ? 1u : 0u,
                rec->has_ret,
                rec->has_effect_row,
                rec->has_unknown_effect);
            if (pub_rc != SRX_CHECKCODE_CHECKOK) {
                fprintf(stderr, "%s:%u: check error %u on fn '%.*s'\n",
                        path, rec->line, pub_rc, (int)rec->name_len,
                        (const char *)(bytes + rec->name_start));
                rc = 1;
                goto cleanup;
            }
            i = cur;
            continue;
        }
        i += 1u;
    }

    /* Pass 2: collect callee edges and enforce SN-IR-04 Secret<T> opacity inside bodies. */
    for (i = 0u; i < fn_count; ++i) {
        FnRec *rec = &fns[i];
        SecretName locals[MAX_SECRETS];
        size_t local_count = rec->secret_count;
        if (rec->is_extern) {
            continue;
        }
        if (local_count > 0u) {
            memcpy(locals, rec->secrets, local_count * sizeof(SecretName));
        }
        for (k = rec->body_start; k < rec->body_end; ++k) {
            const Tok *t = &toks.items[k];
            if (tok_is_kw(t, bytes, "let") && k + 2u < rec->body_end
                && toks.items[k + 1u].kind == TK_IDENT) {
                const Tok *lname = &toks.items[k + 1u];
                int is_sec_local = 0;
                if (toks.items[k + 2u].kind == TK_COLON) {
                    size_t m = k + 3u;
                    while (m < rec->body_end && toks.items[m].kind != TK_EQ) {
                        if (tok_is_kw(&toks.items[m], bytes, "Secret")) {
                            is_sec_local = 1;
                        }
                        m += 1u;
                    }
                } else if (toks.items[k + 2u].kind == TK_EQ && k + 3u < rec->body_end
                           && toks.items[k + 3u].kind == TK_IDENT
                           && is_secret_name(locals, local_count,
                                             toks.items[k + 3u].len, toks.items[k + 3u].poly)) {
                    is_sec_local = 1;
                }
                if (is_sec_local && local_count < MAX_SECRETS) {
                    locals[local_count].len = lname->len;
                    locals[local_count].poly = lname->poly;
                    local_count += 1u;
                }
            }

            if (t->kind == TK_IDENT) {
                int is_sec = is_secret_name(locals, local_count, t->len, t->poly);
                if (is_sec) {
                    int bad_op = 0;
                    if (k + 2u < rec->body_end && toks.items[k + 1u].kind == TK_DOT
                        && toks.items[k + 2u].kind == TK_IDENT) {
                        const Tok *op = &toks.items[k + 2u];
                        if (sn_chk_is_secret_forbidden_op((uint32_t)op->len, op->poly)) {
                            bad_op = 1;
                        }
                    }
                    if (k + 1u < rec->body_end
                        && (toks.items[k + 1u].kind == TK_EQEQ
                            || toks.items[k + 1u].kind == TK_NE
                            || toks.items[k + 1u].kind == TK_LBRACKET)) {
                        bad_op = 1;
                    }
                    if (k > rec->body_start
                        && (toks.items[k - 1u].kind == TK_EQEQ
                            || toks.items[k - 1u].kind == TK_NE)) {
                        bad_op = 1;
                    }
                    if (sn_chk_validate_secret_op(1u, (uint8_t)bad_op) != SRX_CHECKCODE_CHECKOK) {
                        fprintf(stderr, "%s:%u: ErrSecretOpacity on '%.*s' in fn '%.*s'\n",
                                path, t->line, (int)t->len, (const char *)(bytes + t->start),
                                (int)rec->name_len, (const char *)(bytes + rec->name_start));
                        rc = 1;
                        goto cleanup;
                    }
                }

                if (k + 1u < rec->body_end && toks.items[k + 1u].kind == TK_LPAREN
                    && (k == rec->body_start || toks.items[k - 1u].kind != TK_DOT)) {
                    int callee = find_fn(fns, fn_count, t->len, t->poly);
                    if (callee >= 0) {
                        size_t ci = (size_t)callee;
                        if (adj[i * MAX_FNS + ci] == 0u) {
                            adj[i * MAX_FNS + ci] = 1u;
                            reach[i * MAX_FNS + ci] = 1u;
                            edge_count += 1u;
                        }
                    }
                }
            }
        }
    }

    /* Pass 3: Floyd-Warshall transitive closure for direct and mutual recursion cycles. */
    for (k = 0u; k < fn_count; ++k) {
        for (i = 0u; i < fn_count; ++i) {
            if (reach[i * MAX_FNS + k] == 0u) {
                continue;
            }
            for (j = 0u; j < fn_count; ++j) {
                if (reach[k * MAX_FNS + j] != 0u) {
                    reach[i * MAX_FNS + j] = 1u;
                }
            }
        }
    }

    for (i = 0u; i < fn_count; ++i) {
        for (j = 0u; j < fn_count; ++j) {
            if (adj[i * MAX_FNS + j] != 0u) {
                uint8_t in_cycle = (reach[i * MAX_FNS + j] != 0u && reach[j * MAX_FNS + i] != 0u)
                    ? 1u
                    : 0u;
                uint32_t call_rc = sn_chk_validate_call(
                    fns[i].effect_mask, fns[j].effect_mask, in_cycle);
                if (call_rc != SRX_CHECKCODE_CHECKOK) {
                    fprintf(stderr, "%s:%u: check error %u on call '%.*s' -> '%.*s'\n",
                            path, fns[i].line, call_rc,
                            (int)fns[i].name_len, (const char *)(bytes + fns[i].name_start),
                            (int)fns[j].name_len, (const char *)(bytes + fns[j].name_start));
                    rc = 1;
                    goto cleanup;
                }
            }
        }
    }

    *fns_out += (uint32_t)fn_count;
    *edges_out += edge_count;

cleanup:
    free(reach);
    free(adj);
    free(fns);
    free(toks.items);
    return rc;
}

static int verify_header_prefix(const char *sn_path, const char *crate_name, const char *h_path, size_t *bytes_out) {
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
    } else if (bytes_out != NULL) {
        *bytes_out = sb.len;
    }

cleanup:
    free(sb.data);
    free(toks.items);
    free(sn_bytes);
    free(h_bytes);
    return rc;
}

static int run_self_tests(void) {
    /* 1. lexer.sn */
    const char *forbidden[8] = {"async", "await", "unsafe", "macro", "dyn", "yield", "goto", "setjmp"};
    const char *effects[8] = {"Alloc", "BlockFfi", "Entropy", "Io", "PqcKem", "PqcSign", "Task", "Timer"};
    const char *allowed[6] = {"fn", "pub", "let", "srx_sn", "async_x", "Iox"};
    const char *three_ops[2] = {"<<=", ">>="};
    const char *two_ops[19] = {
        "->", "=>", "==", "!=", "<=", ">=", "&&", "||",
        "<<", ">>", "+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=", ".."
    };
    const char one_ops[] = "{}()[],:;,.!?=<>+-*/%@&|^~";
    const char *valid_kws[5] = {"fn", "pub", "let", "match", "loop"};
    const char *secret_ops[7] = {"clone", "debug", "display", "serialize", "eq", "as_bytes", "as_slice"};
    const char *banned_crypto[4] = {"subtle", "zeroize", "HostOsSlab", "McuStaticVault"};
    uint32_t expected_sizes[16] = {0u, 1u, 1u, 2u, 4u, 8u, 1u, 2u, 4u, 8u, 4u, 8u, 16u, 16u, 8u, 8u};
    uint32_t expected_aligns[16] = {1u, 1u, 1u, 2u, 4u, 8u, 1u, 2u, 4u, 8u, 4u, 8u, 8u, 8u, 8u, 8u};
    size_t i = 0u;
    uint32_t ui = 0u;
    uint32_t combined = 0u;
    srx_ParseStatePod_t st;
    srx_EffectMaskPod_t eff;
    srx_ItemCountsPod_t counts;
    srx_EmitLayoutPod_t lay;
    srx_EmitFramePod_t fr;
    srx_CasLeasePod_t lease;
    srx_CasDiagPolicyPod_t pol;
    const char *raw_guard = "wave4-emit";
    char guard_buf[16];
    uint64_t io_poly = 0u;
    uint64_t async_poly = 0u;
    uint32_t chk_io = 0u;
    uint16_t parse_io = 0u;

    for (i = 0u; i < 8u; ++i) {
        uint32_t len = 0u;
        uint64_t poly = poly_ascii(forbidden[i], &len);
        if (!sn_lex_is_forbidden_kw(len, poly)) {
            fprintf(stderr, "lexer forbidden keyword missed: %s\n", forbidden[i]);
            return 1;
        }
    }
    for (i = 0u; i < 8u; ++i) {
        uint32_t len = 0u;
        uint64_t poly = poly_ascii(effects[i], &len);
        if (!sn_lex_is_effect_ident(len, poly)) {
            fprintf(stderr, "lexer effect missed: %s\n", effects[i]);
            return 1;
        }
    }
    for (i = 0u; i < 6u; ++i) {
        uint32_t len = 0u;
        uint64_t poly = poly_ascii(allowed[i], &len);
        if (sn_lex_is_forbidden_kw(len, poly)) {
            fprintf(stderr, "lexer allowed ident rejected: %s\n", allowed[i]);
            return 1;
        }
    }
    for (i = 0u; i < 2u; ++i) {
        srx_LexStepPod_t s = sn_lex_punct_step3(
            (uint8_t)three_ops[i][0],
            (uint8_t)three_ops[i][1],
            (uint8_t)three_ops[i][2]
        );
        if (s.advance != 3u || s.kind == SRX_TOKKINDCODE_TOKINVALID) {
            fprintf(stderr, "lexer 3-char op failed: %s\n", three_ops[i]);
            return 1;
        }
    }
    for (i = 0u; i < 19u; ++i) {
        srx_LexStepPod_t s = sn_lex_punct_step((uint8_t)two_ops[i][0], (uint8_t)two_ops[i][1]);
        if (s.advance != 2u || s.kind == SRX_TOKKINDCODE_TOKINVALID) {
            fprintf(stderr, "lexer 2-char op failed: %s\n", two_ops[i]);
            return 1;
        }
    }
    for (i = 0u; one_ops[i] != '\0'; ++i) {
        srx_LexStepPod_t s = sn_lex_punct_step((uint8_t)one_ops[i], 0u);
        if (s.advance != 1u || s.kind == SRX_TOKKINDCODE_TOKINVALID) {
            fprintf(stderr, "lexer 1-char op failed: %c\n", one_ops[i]);
            return 1;
        }
    }
    if (!sn_lex_is_radix_prefix((uint8_t)'x')
        || !sn_lex_is_radix_prefix((uint8_t)'X')
        || !sn_lex_is_radix_prefix((uint8_t)'b')
        || !sn_lex_is_radix_prefix((uint8_t)'B')
        || !sn_lex_is_radix_prefix((uint8_t)'o')
        || !sn_lex_is_radix_prefix((uint8_t)'O')
        || sn_lex_is_radix_prefix((uint8_t)'a')
        || sn_lex_is_radix_prefix((uint8_t)'0')) {
        fprintf(stderr, "lexer radix prefix classification failed\n");
        return 1;
    }
    if (!sn_lex_is_radix_digit((uint8_t)'f', 16u)
        || !sn_lex_is_radix_digit((uint8_t)'F', 16u)
        || sn_lex_is_radix_digit((uint8_t)'g', 16u)
        || !sn_lex_is_radix_digit((uint8_t)'7', 8u)
        || sn_lex_is_radix_digit((uint8_t)'8', 8u)
        || !sn_lex_is_radix_digit((uint8_t)'1', 2u)
        || sn_lex_is_radix_digit((uint8_t)'2', 2u)) {
        fprintf(stderr, "lexer radix digit classification failed\n");
        return 1;
    }

    /* 2. parser.sn */
    st = sn_parse_state_init();
    st = sn_parse_step_delim(st, SRX_DELIMTOK_DELIMLBRACE);
    st = sn_parse_step_delim(st, SRX_DELIMTOK_DELIMLPAREN);
    st = sn_parse_step_delim(st, SRX_DELIMTOK_DELIMRPAREN);
    st = sn_parse_step_delim(st, SRX_DELIMTOK_DELIMRBRACE);
    if (sn_parse_finalize_delims(st) != SRX_PARSEERRCODE_PARSEOK) {
        fprintf(stderr, "parser balanced delimiters failed\n");
        return 1;
    }
    if (sn_parse_finalize_delims(sn_parse_step_delim(sn_parse_state_init(), SRX_DELIMTOK_DELIMRBRACE)) != SRX_PARSEERRCODE_PARSEUNBALANCEDBRACE
        || sn_parse_finalize_delims(sn_parse_step_delim(sn_parse_state_init(), SRX_DELIMTOK_DELIMRPAREN)) != SRX_PARSEERRCODE_PARSEUNBALANCEDPAREN
        || sn_parse_finalize_delims(sn_parse_step_delim(sn_parse_state_init(), SRX_DELIMTOK_DELIMLBRACE)) != SRX_PARSEERRCODE_PARSEUNBALANCEDBRACE
        || sn_parse_finalize_delims(sn_parse_step_delim(sn_parse_state_init(), SRX_DELIMTOK_DELIMLPAREN)) != SRX_PARSEERRCODE_PARSEUNBALANCEDPAREN) {
        fprintf(stderr, "parser unbalanced delimiter check failed\n");
        return 1;
    }
    eff = sn_parse_effect_init();
    for (ui = 0u; ui < 8u; ++ui) {
        eff = sn_parse_effect_push(eff, (uint8_t)ui);
    }
    if (!eff.sorted_ok || !eff.has_crypto || !eff.has_yielding || eff.bits != 255u) {
        fprintf(stderr, "parser sorted full effect row mismatch\n");
        return 1;
    }
    eff = sn_parse_effect_push(sn_parse_effect_push(sn_parse_effect_init(), 3u), 1u);
    if (eff.sorted_ok) {
        fprintf(stderr, "parser unsorted effect not rejected\n");
        return 1;
    }
    eff = sn_parse_effect_push(sn_parse_effect_push(sn_parse_effect_init(), 4u), 4u);
    if (eff.sorted_ok) {
        fprintf(stderr, "parser duplicate effect not rejected\n");
        return 1;
    }
    if (sn_parse_validate_secret_op(1u, SRX_SECRETOPKIND_SECRETOPCTEQ) != SRX_PARSEERRCODE_PARSEOK
        || sn_parse_validate_secret_op(0u, SRX_SECRETOPKIND_SECRETOPEQ) != SRX_PARSEERRCODE_PARSEOK
        || sn_parse_validate_secret_op(1u, SRX_SECRETOPKIND_SECRETOPEQ) != SRX_PARSEERRCODE_PARSESECRETOPFORBIDDEN
        || sn_parse_validate_secret_op(1u, SRX_SECRETOPKIND_SECRETOPCLONE) != SRX_PARSEERRCODE_PARSESECRETOPFORBIDDEN
        || sn_parse_validate_secret_op(1u, SRX_SECRETOPKIND_SECRETOPINDEX) != SRX_PARSEERRCODE_PARSESECRETOPFORBIDDEN) {
        fprintf(stderr, "parser SN-INV-01 secret op validation failed\n");
        return 1;
    }
    counts = sn_parse_counts_init();
    counts = sn_parse_count_decl(counts, SRX_DECLKIND_DECLSTRUCT);
    counts = sn_parse_count_decl(counts, SRX_DECLKIND_DECLENUM);
    counts = sn_parse_count_decl(counts, SRX_DECLKIND_DECLEXTERNFN);
    counts = sn_parse_count_decl(counts, SRX_DECLKIND_DECLFN);
    if (counts.structs != 1u || counts.enums != 1u || counts.extern_fns != 1u || counts.fns != 1u) {
        fprintf(stderr, "parser decl count mismatch\n");
        return 1;
    }

    /* 3. checker.sn */
    for (i = 0u; i < 8u; ++i) {
        size_t len = strlen(effects[i]);
        uint32_t bit = sn_chk_effect_bit((uint32_t)len, chk_poly131_str(effects[i], len));
        if (bit != (uint32_t)(1u << i)) {
            fprintf(stderr, "checker effect bit mismatch: %s\n", effects[i]);
            return 1;
        }
        combined |= bit;
    }
    if (combined != 255u || sn_chk_effect_bit(7u, chk_poly131_str("Network", 7u)) != 0u) {
        fprintf(stderr, "checker effect bit unknown check failed\n");
        return 1;
    }
    for (i = 0u; i < 8u; ++i) {
        size_t len = strlen(forbidden[i]);
        if (!sn_chk_is_forbidden_kw((uint32_t)len, chk_poly131_str(forbidden[i], len))) {
            fprintf(stderr, "checker forbidden kw missed: %s\n", forbidden[i]);
            return 1;
        }
    }
    for (i = 0u; i < 5u; ++i) {
        size_t len = strlen(valid_kws[i]);
        if (sn_chk_is_forbidden_kw((uint32_t)len, chk_poly131_str(valid_kws[i], len))) {
            fprintf(stderr, "checker valid kw rejected: %s\n", valid_kws[i]);
            return 1;
        }
    }
    if (sn_chk_validate_pub_fn(1u, 1u, 1u, 0u) != SRX_CHECKCODE_CHECKOK
        || sn_chk_validate_pub_fn(1u, 0u, 1u, 0u) != SRX_CHECKCODE_ERRPUBSEAMINCOMPLETE
        || sn_chk_validate_pub_fn(1u, 1u, 0u, 0u) != SRX_CHECKCODE_ERRPUBSEAMINCOMPLETE
        || sn_chk_validate_pub_fn(0u, 1u, 1u, 1u) != SRX_CHECKCODE_ERRUNKNOWNEFFECT) {
        fprintf(stderr, "checker SN-IR-01 pub fn check failed\n");
        return 1;
    }
    if (sn_chk_validate_call(0u, 0u, 1u) != SRX_CHECKCODE_CHECKOK
        || sn_chk_validate_call(8u, 8u, 1u) != SRX_CHECKCODE_ERREFFECTRECURSION
        || sn_chk_validate_call(8u, 16u, 0u) != SRX_CHECKCODE_ERREFFECTLEAK
        || sn_chk_validate_call(8u | 128u, 8u, 0u) != SRX_CHECKCODE_CHECKOK) {
        fprintf(stderr, "checker SN-IR-02 / EFF_LEAK check failed\n");
        return 1;
    }
    for (i = 0u; i < 7u; ++i) {
        size_t len = strlen(secret_ops[i]);
        if (!sn_chk_is_secret_forbidden_op((uint32_t)len, chk_poly131_str(secret_ops[i], len))) {
            fprintf(stderr, "checker secret op missed: %s\n", secret_ops[i]);
            return 1;
        }
    }
    if (sn_chk_is_secret_forbidden_op(5u, chk_poly131_str("ct_eq", 5u))
        || sn_chk_validate_secret_op(1u, 1u) != SRX_CHECKCODE_ERRSECRETOPACITY
        || sn_chk_validate_secret_op(1u, 0u) != SRX_CHECKCODE_CHECKOK) {
        fprintf(stderr, "checker SN-IR-04 secret op guard failed\n");
        return 1;
    }
    for (i = 0u; i < 4u; ++i) {
        size_t len = strlen(banned_crypto[i]);
        if (!sn_chk_is_c11_banned_crypto_ident((uint32_t)len, chk_poly131_str(banned_crypto[i], len))) {
            fprintf(stderr, "checker banned C11 crypto ident missed: %s\n", banned_crypto[i]);
            return 1;
        }
    }
    if (!sn_chk_diag_auto_fixable(SRX_CHECKCODE_CHECKOK)
        || sn_chk_diag_auto_fixable(SRX_CHECKCODE_ERRFORBIDDENKW)
        || sn_chk_diag_auto_fixable(SRX_CHECKCODE_ERREFFECTLEAK)
        || sn_chk_diag_auto_fixable(SRX_CHECKCODE_ERRSECRETOPACITY)) {
        fprintf(stderr, "checker diag auto_fixable policy failed\n");
        return 1;
    }

    /* 4. emitter.sn */
    for (ui = 0u; ui < 16u; ++ui) {
        if (sn_emit_ty_size(ui) != expected_sizes[ui] || sn_emit_ty_align(ui) != expected_aligns[ui]) {
            fprintf(stderr, "emitter type size/align mismatch for kind=%u\n", ui);
            return 1;
        }
    }
    lay = sn_emit_layout_init();
    lay = sn_emit_layout_push_field(lay, SRX_SNTYPEKIND_TYU32);
    lay = sn_emit_layout_push_field(lay, SRX_SNTYPEKIND_TYU32);
    lay = sn_emit_layout_push_field(lay, SRX_SNTYPEKIND_TYU32);
    lay = sn_emit_layout_push_field(lay, SRX_SNTYPEKIND_TYU32);
    lay = sn_emit_layout_finish(lay);
    if (lay.size != 16u || lay.align != 4u || lay.field_count != 4u) {
        fprintf(stderr, "emitter srx_slice_t layout mismatch\n");
        return 1;
    }
    fr = sn_emit_frame_init(1u, 0u);
    fr = sn_emit_frame_push_local(fr, 16u);
    fr = sn_emit_frame_overlap_subframe(fr, 32u);
    fr = sn_emit_frame_overlap_subframe(fr, 96u);
    fr = sn_emit_frame_overlap_subframe(fr, 48u);
    if (fr.frame_bytes != 16u || fr.union_max_bytes != 96u || sn_emit_frame_total_bytes(fr) != 112u) {
        fprintf(stderr, "emitter frame union overlap mismatch\n");
        return 1;
    }
    if (sn_emit_validate_fn_lowering(0u, 1023u, 127u, 1u, 0u) != SRX_EMITERRCODE_EMITOK
        || sn_emit_validate_fn_lowering(0u, 0u, 0u, 2u, 0u) != SRX_EMITERRCODE_EMITABIVERSIONMISMATCH
        || sn_emit_validate_fn_lowering(1u, 0u, 0u, 1u, 0u) != SRX_EMITERRCODE_EMITCRYPTOLEAFBANNED
        || sn_emit_validate_fn_lowering(0u, 0u, 0u, 1u, 1u) != SRX_EMITERRCODE_EMITSECRETPLAINTEXTFIELD
        || sn_emit_validate_fn_lowering(0u, 1024u, 0u, 1u, 0u) != SRX_EMITERRCODE_EMITSWITCHLIMITEXCEEDED
        || sn_emit_validate_fn_lowering(0u, 0u, 128u, 1u, 0u) != SRX_EMITERRCODE_EMITNESTINGLIMITEXCEEDED) {
        fprintf(stderr, "emitter fn lowering guard failed\n");
        return 1;
    }
    for (ui = 0u; raw_guard[ui] != '\0'; ++ui) {
        guard_buf[ui] = (char)sn_emit_c_guard_char((uint8_t)raw_guard[ui]);
    }
    guard_buf[ui] = '\0';
    if (strcmp(guard_buf, "WAVE4_EMIT") != 0) {
        fprintf(stderr, "emitter guard char mismatch: got '%s'\n", guard_buf);
        return 1;
    }

    /* 5. cas.sn */
    if (sn_cas_max_batch_fns() != 4u || sn_cas_max_cache_bytes() != 52428800ull) {
        fprintf(stderr, "cas cap constants mismatch\n");
        return 1;
    }
    if (sn_cas_validate_batch_len(4u) != SRX_CASSTATUS_CASOK
        || sn_cas_validate_batch_len(5u) != SRX_CASSTATUS_CASSPLITREQUIRED
        || sn_cas_exit_code_for_status(SRX_CASSTATUS_CASSPLITREQUIRED) != 2u) {
        fprintf(stderr, "cas batch length guard mismatch\n");
        return 1;
    }
    if (!sn_cas_needs_eviction(52428801ull, 52428800ull)
        || sn_cas_needs_eviction(52428800ull, 52428800ull)
        || sn_cas_evict_bytes(100u, 30u) != 70u
        || sn_cas_evict_bytes(30u, 100u) != 0u) {
        fprintf(stderr, "cas eviction arithmetic mismatch\n");
        return 1;
    }
    lease.prompt_epoch = 7u;
    lease.fn_index = 3u;
    lease.pad0 = 0u;
    lease.body_hash64 = 111u;
    lease.sig_hash64 = 222u;
    lease.file_hash64 = 333u;
    if (sn_cas_check_lease(lease, 7u, 111u, 222u, 333u) != SRX_CASSTATUS_CASOK
        || sn_cas_exit_code_for_status(SRX_CASSTATUS_CASOK) != 0u
        || sn_cas_check_lease(lease, 8u, 111u, 222u, 333u) != SRX_CASSTATUS_CASSTALEEPOCH
        || sn_cas_exit_code_for_status(SRX_CASSTATUS_CASSTALEEPOCH) != 2u
        || sn_cas_check_lease(lease, 7u, 999u, 222u, 333u) != SRX_CASSTATUS_CASSTALEBODYHASH
        || sn_cas_exit_code_for_status(SRX_CASSTATUS_CASSTALEBODYHASH) != 2u
        || sn_cas_check_lease(lease, 7u, 111u, 999u, 333u) != SRX_CASSTATUS_CASSTALESIGHASH
        || sn_cas_exit_code_for_status(SRX_CASSTATUS_CASSTALESIGHASH) != 2u
        || sn_cas_check_lease(lease, 7u, 111u, 222u, 999u) != SRX_CASSTATUS_CASSTALEFILEHASH
        || sn_cas_exit_code_for_status(SRX_CASSTATUS_CASSTALEFILEHASH) != 2u
        || sn_cas_exit_code_for_status(SRX_CASSTATUS_CASCACHEEVICTNEEDED) != 1u) {
        fprintf(stderr, "cas lease check mismatch\n");
        return 1;
    }
    pol = sn_cas_fix_policy(SRX_CASFIXKIND_FIXMECHANICAL);
    if (!pol.auto_fixable || pol.requires_human_approval) return 1;
    pol = sn_cas_fix_policy(SRX_CASFIXKIND_FIXSIGNATUREWIDENING);
    if (pol.auto_fixable || !pol.requires_human_approval) return 1;
    pol = sn_cas_fix_policy(SRX_CASFIXKIND_FIXCAPABILITYCHANGE);
    if (pol.auto_fixable || !pol.requires_human_approval) return 1;
    pol = sn_cas_fix_policy(SRX_CASFIXKIND_FIXPQCUNSAFE);
    if (pol.auto_fixable || !pol.requires_human_approval) return 1;
    pol = sn_cas_fix_policy(SRX_CASFIXKIND_FIXSTALEHANDLE);
    if (pol.auto_fixable || pol.requires_human_approval) return 1;
    pol = sn_cas_fix_policy(SRX_CASFIXKIND_FIXSPLITREQUIRED);
    if (pol.auto_fixable || pol.requires_human_approval) return 1;
    pol = sn_cas_fix_policy(99u);
    if (pol.auto_fixable || !pol.requires_human_approval) return 1;

    /* 6. Cross-module 5-object ABI integration. */
    async_poly = poly131_bytes((const uint8_t *)"async", 5u);
    if (!sn_lex_is_forbidden_kw(5u, async_poly)) {
        fprintf(stderr, "cross-module lexer check failed\n");
        return 1;
    }
    io_poly = poly131_bytes((const uint8_t *)"Io", 2u);
    parse_io = sn_parse_effect_bit(3u);
    chk_io = sn_chk_effect_bit(2u, io_poly);
    if ((uint32_t)parse_io != chk_io || chk_io != 8u) {
        fprintf(stderr, "cross-module parser/checker Io bit mismatch: parse=%u chk=%u\n",
                (unsigned)parse_io, chk_io);
        return 1;
    }
    if (sn_chk_validate_call(0u, chk_io, 0u) == 0u || sn_chk_validate_call(chk_io, chk_io, 0u) != 0u) {
        fprintf(stderr, "cross-module checker call check failed\n");
        return 1;
    }
    if (sn_emit_align_up(10u, 8u) != 16u
        || sn_emit_validate_fn_lowering(0u, 16u, 8u, SRX_ABI_VERSION, 0u) != 0u) {
        fprintf(stderr, "cross-module emitter check failed\n");
        return 1;
    }
    return 0;
}

static int verify_cas_lease_for_buffer(const uint8_t *bytes, size_t len, uint32_t idx, const char *path) {
    uint64_t h = poly131_bytes(bytes, len);
    srx_CasLeasePod_t lease;
    lease.prompt_epoch = 1u;
    lease.fn_index = idx;
    lease.pad0 = 0u;
    lease.body_hash64 = h;
    lease.sig_hash64 = h;
    lease.file_hash64 = h;
    if (sn_cas_check_lease(lease, 1u, h, h, h) != SRX_CASSTATUS_CASOK
        || sn_cas_check_lease(lease, 1u, h, h, h ^ 1u) != SRX_CASSTATUS_CASSTALEFILEHASH
        || sn_cas_exit_code_for_status(SRX_CASSTATUS_CASSTALEFILEHASH) != 2u
        || sn_emit_validate_fn_lowering(0u, 0u, 1u, SRX_ABI_VERSION, 0u) != 0u) {
        fprintf(stderr, "srx-sn-stage2: lease verification failed on %s\n", path);
        return 1;
    }
    return 0;
}

static void print_usage(FILE *stream) {
    fprintf(
        stream,
        "Usage: srx-sn-stage2 <command> [args...]\n"
        "  --self-test                                   Run 5-module ABI and policy self-tests\n"
        "  --lex <file.sn>                               Lex file via lexer.o and print digest\n"
        "  --parse <file.sn>                             Validate delimiters, effects, and decls\n"
        "  --check <file.sn>                             Check seams, recursion, effects, and secrets\n"
        "  --verify-header <file.sn> <crate> <tracked.h> Verify tracked ABI header prefix\n"
        "  --cas-check <file.sn...>                      Verify G15 CAS leases and lowering guards\n"
        "  --all <file.sn...>                            Run lex, parse, check, and cas-check\n"
        "  --help                                        Print this usage text\n"
    );
}

static int run_cas_files(int argc, char **argv, int start_idx) {
    int argi = start_idx;
    uint32_t leases = 0u;
    if (run_self_tests() != 0) {
        return 1;
    }
    for (argi = start_idx; argi < argc; ++argi) {
        size_t len = 0u;
        uint8_t *bytes = read_file_bytes(argv[argi], &len);
        if (bytes == NULL) {
            fprintf(stderr, "srx-sn-stage2: failed reading %s\n", argv[argi]);
            return 1;
        }
        if (verify_cas_lease_for_buffer(bytes, len, leases, argv[argi]) != 0) {
            free(bytes);
            return 1;
        }
        free(bytes);
        leases += 1u;
    }
    printf("srx-sn-stage2 linked ok: modules=5 files=%d leases=%u\n", argc - start_idx, leases);
    return 0;
}

int main(int argc, char **argv) {
    const char *cmd = NULL;

    if (argc == 1) {
        return run_cas_files(argc, argv, 1);
    }
    cmd = argv[1];

    if (strcmp(cmd, "--help") == 0 || strcmp(cmd, "-h") == 0) {
        print_usage(stdout);
        return 0;
    }
    if (strcmp(cmd, "--self-test") == 0 && argc == 2) {
        if (run_self_tests() != 0) {
            return 1;
        }
        printf("srx-sn-stage2 self-test ok: modules=5\n");
        return 0;
    }
    if (strcmp(cmd, "--lex") == 0 && argc == 3) {
        size_t len = 0u;
        uint8_t *bytes = read_file_bytes(argv[2], &len);
        LexStats_t stats;
        if (bytes == NULL) {
            fprintf(stderr, "srx-sn-stage2: failed reading %s\n", argv[2]);
            return 1;
        }
        if (lex_buffer(bytes, len, argv[2], &stats) != 0) {
            free(bytes);
            return 1;
        }
        free(bytes);
        printf(
            "token_count: %llu\neffect_count: %llu\nstream_digest: \"%016llx\"\n",
            (unsigned long long)stats.token_count,
            (unsigned long long)stats.effect_count,
            (unsigned long long)stats.stream_digest
        );
        return 0;
    }
    if (strcmp(cmd, "--parse") == 0 && argc >= 3) {
        int argi = 2;
        uint32_t total_items = 0u;
        for (argi = 2; argi < argc; ++argi) {
            size_t len = 0u;
            uint8_t *bytes = read_file_bytes(argv[argi], &len);
            srx_ItemCountsPod_t counts;
            if (bytes == NULL) {
                fprintf(stderr, "srx-sn-stage2: failed reading %s\n", argv[argi]);
                return 1;
            }
            if (parse_buffer(bytes, len, argv[argi], &counts) != 0) {
                free(bytes);
                return 1;
            }
            free(bytes);
            total_items += counts.structs + counts.enums + counts.extern_fns + counts.fns;
        }
        printf("stage2 parser ok: files=%d items=%u\n", argc - 2, total_items);
        return 0;
    }
    if (strcmp(cmd, "--check") == 0 && argc >= 3) {
        int argi = 2;
        uint32_t total_fns = 0u;
        uint32_t total_edges = 0u;
        for (argi = 2; argi < argc; ++argi) {
            size_t len = 0u;
            uint8_t *bytes = read_file_bytes(argv[argi], &len);
            if (bytes == NULL) {
                fprintf(stderr, "srx-sn-stage2: failed reading %s\n", argv[argi]);
                return 1;
            }
            if (check_buffer(bytes, len, argv[argi], &total_fns, &total_edges) != 0) {
                free(bytes);
                return 1;
            }
            free(bytes);
        }
        printf("stage2 checker ok: files=%d fns=%u edges=%u\n", argc - 2, total_fns, total_edges);
        return 0;
    }
    if (strcmp(cmd, "--verify-header") == 0 && argc >= 5 && ((argc - 2) % 3 == 0)) {
        int argi = 2;
        uint32_t headers = 0u;
        size_t total_bytes = 0u;
        for (argi = 2; argi < argc; argi += 3) {
            size_t verified_bytes = 0u;
            if (verify_header_prefix(argv[argi], argv[argi + 1], argv[argi + 2], &verified_bytes) != 0) {
                return 1;
            }
            headers += 1u;
            total_bytes += verified_bytes;
        }
        printf("srx-sn-stage2 verify-header ok: headers=%u bytes=%zu\n", headers, total_bytes);
        return 0;
    }
    if (strcmp(cmd, "--cas-check") == 0) {
        return run_cas_files(argc, argv, 2);
    }
    if (strcmp(cmd, "--all") == 0 && argc >= 3) {
        int argi = 2;
        uint32_t total_items = 0u;
        uint32_t total_fns = 0u;
        uint32_t total_edges = 0u;
        uint32_t leases = 0u;
        if (run_self_tests() != 0) {
            return 1;
        }
        for (argi = 2; argi < argc; ++argi) {
            size_t len = 0u;
            uint8_t *bytes = read_file_bytes(argv[argi], &len);
            LexStats_t lstats;
            srx_ItemCountsPod_t counts;
            if (bytes == NULL) {
                fprintf(stderr, "srx-sn-stage2: failed reading %s\n", argv[argi]);
                return 1;
            }
            if (lex_buffer(bytes, len, argv[argi], &lstats) != 0
                || parse_buffer(bytes, len, argv[argi], &counts) != 0
                || check_buffer(bytes, len, argv[argi], &total_fns, &total_edges) != 0
                || verify_cas_lease_for_buffer(bytes, len, leases, argv[argi]) != 0) {
                free(bytes);
                return 1;
            }
            free(bytes);
            total_items += counts.structs + counts.enums + counts.extern_fns + counts.fns;
            leases += 1u;
        }
        printf(
            "srx-sn-stage2 all ok: modules=5 files=%d items=%u fns=%u edges=%u leases=%u\n",
            argc - 2,
            total_items,
            total_fns,
            total_edges,
            leases
        );
        return 0;
    }
    if (cmd[0] == '-') {
        print_usage(stderr);
        return 2;
    }
    return run_cas_files(argc, argv, 1);
}
