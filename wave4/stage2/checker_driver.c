/*
 * Wave 4 G8 Stage 2 self-hosted static effect and SN-INV-01 checker driver (strict ISO C11).
 * Exercises checker.sn rules for SN-IR-01, SN-IR-02 (G11), EFF_LEAK, SN-IR-04 (SN-INV-01),
 * forbidden keywords, and Stage 1 C11 crypto bans across .sn files.
 */

#include "checker.h"

#include <ctype.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

SRX_STATIC_ASSERT(SRX_ABI_VERSION == 1u, "SRX_ABI_VERSION mismatch");
SRX_STATIC_ASSERT(sizeof(srx_CheckSummaryPod_t) == 16u, "CheckSummaryPod size");
SRX_STATIC_ASSERT(sizeof(srx_CheckDiagPod_t) == 16u, "CheckDiagPod size");

#define MAX_FNS 256u
#define MAX_SECRETS 64u

static uint64_t poly131_str(const char *s, size_t len) {
    uint64_t acc = 0u;
    size_t i = 0u;
    for (i = 0u; i < len; ++i) {
        acc = sn_chk_poly131_step(acc, (uint8_t)s[i]);
    }
    return acc;
}

static uint32_t effect_bit_str(const char *s) {
    size_t len = strlen(s);
    return sn_chk_effect_bit((uint32_t)len, poly131_str(s, len));
}

static int run_self_tests(void) {
    const char *effects[8] = {
        "Alloc", "BlockFfi", "Entropy", "Io", "PqcKem", "PqcSign", "Task", "Timer"
    };
    const char *forbidden[8] = {
        "async", "await", "unsafe", "macro", "dyn", "yield", "goto", "setjmp"
    };
    const char *valid_kws[5] = { "fn", "pub", "let", "match", "loop" };
    const char *secret_ops[7] = {
        "clone", "debug", "display", "serialize", "eq", "as_bytes", "as_slice"
    };
    const char *banned_crypto[4] = { "subtle", "zeroize", "HostOsSlab", "McuStaticVault" };
    uint32_t combined = 0u;
    size_t i = 0u;

    /* 1. All 8 Wave 0 effects map to distinct powers of two (1..128). */
    for (i = 0u; i < 8u; ++i) {
        uint32_t bit = effect_bit_str(effects[i]);
        uint32_t expected = (uint32_t)(1u << i);
        if (bit != expected) {
            fprintf(stderr, "effect bit mismatch for %s: got %u expected %u\n",
                    effects[i], bit, expected);
            return 1;
        }
        combined |= bit;
    }
    if (combined != 255u || effect_bit_str("UnknownEff") != 0u || effect_bit_str("Network") != 0u) {
        fprintf(stderr, "effect bit unknown check failed\n");
        return 1;
    }

    /* 2. All 8 forbidden keywords rejected; valid keywords accepted. */
    for (i = 0u; i < 8u; ++i) {
        size_t len = strlen(forbidden[i]);
        if (!sn_chk_is_forbidden_kw((uint32_t)len, poly131_str(forbidden[i], len))) {
            fprintf(stderr, "forbidden keyword missed: %s\n", forbidden[i]);
            return 1;
        }
    }
    for (i = 0u; i < 5u; ++i) {
        size_t len = strlen(valid_kws[i]);
        if (sn_chk_is_forbidden_kw((uint32_t)len, poly131_str(valid_kws[i], len))) {
            fprintf(stderr, "valid keyword falsely rejected: %s\n", valid_kws[i]);
            return 1;
        }
    }

    /* 3. SN-IR-01 public seam completeness and unknown effect rejection. */
    if (sn_chk_validate_pub_fn(1u, 1u, 1u, 0u) != SRX_CHECKCODE_CHECKOK
        || sn_chk_validate_pub_fn(0u, 0u, 0u, 0u) != SRX_CHECKCODE_CHECKOK
        || sn_chk_validate_pub_fn(1u, 0u, 1u, 0u) != SRX_CHECKCODE_ERRPUBSEAMINCOMPLETE
        || sn_chk_validate_pub_fn(1u, 1u, 0u, 0u) != SRX_CHECKCODE_ERRPUBSEAMINCOMPLETE
        || sn_chk_validate_pub_fn(0u, 1u, 1u, 1u) != SRX_CHECKCODE_ERRUNKNOWNEFFECT) {
        fprintf(stderr, "SN-IR-01 pub fn check failed\n");
        return 1;
    }

    /* 4. SN-IR-02 (G11) effect recursion and EFF_LEAK subset check. */
    if (sn_chk_validate_call(0u, 0u, 1u) != SRX_CHECKCODE_CHECKOK
        || sn_chk_validate_call(8u, 8u, 1u) != SRX_CHECKCODE_ERREFFECTRECURSION
        || sn_chk_validate_call(0u, 8u, 1u) != SRX_CHECKCODE_ERREFFECTRECURSION
        || sn_chk_validate_call(8u, 0u, 1u) != SRX_CHECKCODE_ERREFFECTRECURSION
        || sn_chk_validate_call(8u, 16u, 0u) != SRX_CHECKCODE_ERREFFECTLEAK
        || sn_chk_validate_call(0u, 8u, 0u) != SRX_CHECKCODE_ERREFFECTLEAK
        || sn_chk_validate_call(8u | 128u, 8u, 0u) != SRX_CHECKCODE_CHECKOK
        || sn_chk_validate_call(255u, 255u, 0u) != SRX_CHECKCODE_CHECKOK) {
        fprintf(stderr, "SN-IR-02 / EFF_LEAK call check failed\n");
        return 1;
    }

    /* 5. SN-IR-04 (SN-INV-01 / G17.6) secret opacity ops and banned C11 crypto idents. */
    for (i = 0u; i < 7u; ++i) {
        size_t len = strlen(secret_ops[i]);
        if (!sn_chk_is_secret_forbidden_op((uint32_t)len, poly131_str(secret_ops[i], len))) {
            fprintf(stderr, "secret forbidden op missed: %s\n", secret_ops[i]);
            return 1;
        }
    }
    if (sn_chk_is_secret_forbidden_op(5u, poly131_str("ct_eq", 5u))
        || sn_chk_validate_secret_op(1u, 1u) != SRX_CHECKCODE_ERRSECRETOPACITY
        || sn_chk_validate_secret_op(1u, 0u) != SRX_CHECKCODE_CHECKOK
        || sn_chk_validate_secret_op(0u, 1u) != SRX_CHECKCODE_CHECKOK) {
        fprintf(stderr, "SN-IR-04 secret op guard failed\n");
        return 1;
    }
    for (i = 0u; i < 4u; ++i) {
        size_t len = strlen(banned_crypto[i]);
        if (!sn_chk_is_c11_banned_crypto_ident((uint32_t)len, poly131_str(banned_crypto[i], len))) {
            fprintf(stderr, "banned C11 crypto ident missed: %s\n", banned_crypto[i]);
            return 1;
        }
    }

    /* 6. Safety rule: all error codes require human approval (auto_fixable == false). */
    if (!sn_chk_diag_auto_fixable(SRX_CHECKCODE_CHECKOK)
        || sn_chk_diag_auto_fixable(SRX_CHECKCODE_ERRFORBIDDENKW)
        || sn_chk_diag_auto_fixable(SRX_CHECKCODE_ERRPUBSEAMINCOMPLETE)
        || sn_chk_diag_auto_fixable(SRX_CHECKCODE_ERRUNKNOWNEFFECT)
        || sn_chk_diag_auto_fixable(SRX_CHECKCODE_ERREFFECTLEAK)
        || sn_chk_diag_auto_fixable(SRX_CHECKCODE_ERREFFECTRECURSION)
        || sn_chk_diag_auto_fixable(SRX_CHECKCODE_ERRSECRETOPACITY)
        || sn_chk_diag_auto_fixable(SRX_CHECKCODE_ERRCRYPTOINC11)) {
        fprintf(stderr, "diag auto_fixable policy check failed\n");
        return 1;
    }
    return 0;
}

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
    TK_ARROW,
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

static const size_t MAX_STAGE2_CHECKER_FILE_BYTES = 16u * 1024u * 1024u;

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
            if (cap >= MAX_STAGE2_CHECKER_FILE_BYTES || cap > (SIZE_MAX - 1u) / 2u) {
                free(buf);
                fclose(fp);
                return NULL;
            }
            cap *= 2u;
            if (cap > MAX_STAGE2_CHECKER_FILE_BYTES) {
                cap = MAX_STAGE2_CHECKER_FILE_BYTES;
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
        if (len == MAX_STAGE2_CHECKER_FILE_BYTES) {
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
            if (tok_push(out, t) != 0) return 1;
            continue;
        }
        if (ch == (uint8_t)'-' && next == (uint8_t)'>') {
            t.kind = TK_ARROW;
            t.len = 2u;
            i += 2u;
            if (tok_push(out, t) != 0) return 1;
            continue;
        }
        if (ch == (uint8_t)'=' && next == (uint8_t)'=') {
            t.kind = TK_EQEQ;
            t.len = 2u;
            i += 2u;
            if (tok_push(out, t) != 0) return 1;
            continue;
        }
        if (ch == (uint8_t)'!' && next == (uint8_t)'=') {
            t.kind = TK_NE;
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
            t.poly = poly131_str((const char *)(bytes + start), t.len);
            if (tok_push(out, t) != 0) return 1;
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
        else if (ch == (uint8_t)'=') t.kind = TK_EQ;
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

static int check_sn_file(const char *path, uint32_t *fns_out, uint32_t *edges_out) {
    size_t raw_len = 0u;
    uint8_t *bytes = read_file_bytes(path, &raw_len);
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

    if (bytes == NULL) {
        fprintf(stderr, "checker: failed reading %s\n", path);
        return 1;
    }
    if (tokenize_file(bytes, raw_len, &toks) != 0) {
        fprintf(stderr, "checker: out of memory tokenizing %s\n", path);
        free(bytes);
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

            /* Scan return type and optional ! { ... } effect row until body '{' (or next decl for extern). */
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

    /* Pass 2: collect callee edges and enforce SN-IR-04 Secret<T> opacity inside function bodies. */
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
            /* Track local Secret bindings: `let x: Secret<...> = ...` or `let x = secret_var`. */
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
    free(bytes);
    return rc;
}

int main(int argc, char **argv) {
    int argi = 1;
    uint32_t total_fns = 0u;
    uint32_t total_edges = 0u;
    if (run_self_tests() != 0) {
        return 1;
    }
    for (argi = 1; argi < argc; ++argi) {
        if (check_sn_file(argv[argi], &total_fns, &total_edges) != 0) {
            return 1;
        }
    }
    printf("stage2 checker ok: files=%d fns=%u edges=%u\n", argc - 1, total_fns, total_edges);
    return 0;
}
