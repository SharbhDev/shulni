/*
 * Wave 4 G8 Stage 2 self-hosted parser/validator driver (strict ISO C11).
 * Exercises parser.sn delimiter balance, sorted effect-row validation,
 * SN-INV-01 secret-op guards, and optional .sn file structural scans.
 */

#include "parser.h"

#include <ctype.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

SRX_STATIC_ASSERT(SRX_ABI_VERSION == 1u, "SRX_ABI_VERSION mismatch");
SRX_STATIC_ASSERT(sizeof(srx_ParseStatePod_t) == 16u, "ParseStatePod size");
SRX_STATIC_ASSERT(sizeof(srx_ItemCountsPod_t) == 16u, "ItemCountsPod size");
SRX_STATIC_ASSERT(sizeof(srx_EffectMaskPod_t) == 8u, "EffectMaskPod size");

static int run_self_tests(void) {
    srx_ParseStatePod_t st = sn_parse_state_init();
    srx_EffectMaskPod_t eff = sn_parse_effect_init();
    srx_ItemCountsPod_t counts = sn_parse_counts_init();

    /* Balanced delimiters pass. */
    st = sn_parse_step_delim(st, SRX_DELIMTOK_DELIMLBRACE);
    st = sn_parse_step_delim(st, SRX_DELIMTOK_DELIMLPAREN);
    st = sn_parse_step_delim(st, SRX_DELIMTOK_DELIMRPAREN);
    st = sn_parse_step_delim(st, SRX_DELIMTOK_DELIMRBRACE);
    if (sn_parse_finalize_delims(st) != SRX_PARSEERRCODE_PARSEOK) {
        fprintf(stderr, "balanced delimiters failed\n");
        return 1;
    }

    /* Negative: underflow and unclosed delimiters fail closed. */
    st = sn_parse_step_delim(sn_parse_state_init(), SRX_DELIMTOK_DELIMRBRACE);
    if (sn_parse_finalize_delims(st) != SRX_PARSEERRCODE_PARSEUNBALANCEDBRACE) {
        fprintf(stderr, "brace underflow not rejected\n");
        return 1;
    }
    st = sn_parse_step_delim(sn_parse_state_init(), SRX_DELIMTOK_DELIMRPAREN);
    if (sn_parse_finalize_delims(st) != SRX_PARSEERRCODE_PARSEUNBALANCEDPAREN) {
        fprintf(stderr, "paren underflow not rejected\n");
        return 1;
    }
    st = sn_parse_step_delim(sn_parse_state_init(), SRX_DELIMTOK_DELIMLBRACE);
    if (sn_parse_finalize_delims(st) != SRX_PARSEERRCODE_PARSEUNBALANCEDBRACE) {
        fprintf(stderr, "unclosed brace not rejected\n");
        return 1;
    }
    st = sn_parse_step_delim(sn_parse_state_init(), SRX_DELIMTOK_DELIMLPAREN);
    if (sn_parse_finalize_delims(st) != SRX_PARSEERRCODE_PARSEUNBALANCEDPAREN) {
        fprintf(stderr, "unclosed paren not rejected\n");
        return 1;
    }

    /* Sorted effect row: Alloc(0) < BlockFfi(1) < Entropy(2) < Io(3) < PqcKem(4) < PqcSign(5) < Task(6) < Timer(7). */
    eff = sn_parse_effect_push(eff, 0u);
    eff = sn_parse_effect_push(eff, 1u);
    eff = sn_parse_effect_push(eff, 2u);
    eff = sn_parse_effect_push(eff, 3u);
    eff = sn_parse_effect_push(eff, 4u);
    eff = sn_parse_effect_push(eff, 5u);
    eff = sn_parse_effect_push(eff, 6u);
    eff = sn_parse_effect_push(eff, 7u);
    if (!eff.sorted_ok || !eff.has_crypto || !eff.has_yielding || eff.bits != 255u) {
        fprintf(stderr, "sorted full effect row mismatch\n");
        return 1;
    }

    /* Negative: unsorted and duplicate effects clear sorted_ok. */
    eff = sn_parse_effect_init();
    eff = sn_parse_effect_push(eff, 3u);
    eff = sn_parse_effect_push(eff, 1u);
    if (eff.sorted_ok) {
        fprintf(stderr, "unsorted effect not rejected\n");
        return 1;
    }
    eff = sn_parse_effect_init();
    eff = sn_parse_effect_push(eff, 4u);
    eff = sn_parse_effect_push(eff, 4u);
    if (eff.sorted_ok || eff.bits != 16u) {
        fprintf(stderr, "duplicate effect not rejected or corrupted bits=%u\n", eff.bits);
        return 1;
    }

    /* Negative: delimiter depth overflow fails closed instead of wrapping to 0. */
    srx_ParseStatePod_t deep_b = { 0u, UINT32_MAX, 0u, SRX_PARSEERRCODE_PARSEOK };
    deep_b = sn_parse_step_delim(deep_b, SRX_DELIMTOK_DELIMLBRACE);
    if (sn_parse_finalize_delims(deep_b) != SRX_PARSEERRCODE_PARSEUNBALANCEDBRACE) {
        fprintf(stderr, "brace depth overflow not rejected\n");
        return 1;
    }
    srx_ParseStatePod_t deep_p = { 0u, 0u, UINT32_MAX, SRX_PARSEERRCODE_PARSEOK };
    deep_p = sn_parse_step_delim(deep_p, SRX_DELIMTOK_DELIMLPAREN);
    if (sn_parse_finalize_delims(deep_p) != SRX_PARSEERRCODE_PARSEUNBALANCEDPAREN) {
        fprintf(stderr, "paren depth overflow not rejected\n");
        return 1;
    }

    /* SN-INV-01 secret op guard. */
    if (sn_parse_validate_secret_op(1u, SRX_SECRETOPKIND_SECRETOPCTEQ) != SRX_PARSEERRCODE_PARSEOK
        || sn_parse_validate_secret_op(0u, SRX_SECRETOPKIND_SECRETOPEQ) != SRX_PARSEERRCODE_PARSEOK
        || sn_parse_validate_secret_op(1u, SRX_SECRETOPKIND_SECRETOPEQ) != SRX_PARSEERRCODE_PARSESECRETOPFORBIDDEN
        || sn_parse_validate_secret_op(1u, SRX_SECRETOPKIND_SECRETOPCLONE) != SRX_PARSEERRCODE_PARSESECRETOPFORBIDDEN
        || sn_parse_validate_secret_op(1u, SRX_SECRETOPKIND_SECRETOPINDEX) != SRX_PARSEERRCODE_PARSESECRETOPFORBIDDEN) {
        fprintf(stderr, "SN-INV-01 secret op validation failed\n");
        return 1;
    }

    counts = sn_parse_count_decl(counts, SRX_DECLKIND_DECLSTRUCT);
    counts = sn_parse_count_decl(counts, SRX_DECLKIND_DECLENUM);
    counts = sn_parse_count_decl(counts, SRX_DECLKIND_DECLEXTERNFN);
    counts = sn_parse_count_decl(counts, SRX_DECLKIND_DECLFN);
    if (counts.structs != 1u || counts.enums != 1u || counts.extern_fns != 1u || counts.fns != 1u) {
        fprintf(stderr, "decl count mismatch\n");
        return 1;
    }
    srx_ItemCountsPod_t max_c = { UINT32_MAX, UINT32_MAX, UINT32_MAX, UINT32_MAX };
    max_c = sn_parse_count_decl(max_c, SRX_DECLKIND_DECLFN);
    if (max_c.fns != UINT32_MAX) {
        fprintf(stderr, "decl count overflow wrapped\n");
        return 1;
    }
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

static int scan_sn_file(const char *path, srx_ItemCountsPod_t *counts_out) {
    size_t len = 0u;
    uint8_t *bytes = read_file_bytes(path, &len);
    srx_ParseStatePod_t st = sn_parse_state_init();
    srx_ItemCountsPod_t counts = sn_parse_counts_init();
    size_t i = 0u;
    int pending_extern = 0;

    if (bytes == NULL) {
        fprintf(stderr, "failed reading %s\n", path);
        return 1;
    }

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
                    free(bytes);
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

    free(bytes);
    if (sn_parse_finalize_delims(st) != SRX_PARSEERRCODE_PARSEOK) {
        fprintf(stderr, "unbalanced delimiters in %s\n", path);
        return 1;
    }
    *counts_out = counts;
    return 0;
}

int main(int argc, char **argv) {
    int argi = 1;
    uint32_t total_items = 0u;
    if (run_self_tests() != 0) {
        return 1;
    }
    for (argi = 1; argi < argc; ++argi) {
        srx_ItemCountsPod_t counts;
        if (scan_sn_file(argv[argi], &counts) != 0) {
            return 1;
        }
        total_items += counts.structs + counts.enums + counts.extern_fns + counts.fns;
    }
    printf("stage2 parser ok: files=%d items=%u\n", argc - 1, total_items);
    return 0;
}
