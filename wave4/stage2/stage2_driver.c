/*
 * Wave 4 G8 Stage 2 self-hosting lexer driver (strict ISO C11).
 * Calls Stage 1/2 compiled lexer.sn functions for classification, forbidden-keyword
 * enforcement, effect detection, punctuation dispatch, and stream digest mixing.
 */

#include "lexer.h"

#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

SRX_STATIC_ASSERT(SRX_ABI_VERSION == 1u, "SRX_ABI_VERSION mismatch");
SRX_STATIC_ASSERT(sizeof(srx_LexTokenPod_t) == 32u, "LexTokenPod size");
SRX_STATIC_ASSERT(sizeof(srx_LexStepPod_t) == 12u, "LexStepPod size");

static const uint64_t SRX_MERSENNE_61 = 2305843009213693951ULL;
static const char SRX_TRAILER_PREFIX[] = "/* SRX-STAGE2-BOOTSTRAP-DIGEST ";

typedef struct LexStats {
    uint64_t token_count;
    uint64_t effect_count;
    uint64_t stream_digest;
} LexStats_t;

static const size_t MAX_STAGE2_FILE_BYTES = 16u * 1024u * 1024u;

static uint8_t *read_entire_file(const char *path, size_t *out_len) {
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
            if (cap >= MAX_STAGE2_FILE_BYTES || cap > (SIZE_MAX - 1u) / 2u) {
                free(buf);
                fclose(fp);
                return NULL;
            }
            cap *= 2u;
            if (cap > MAX_STAGE2_FILE_BYTES) {
                cap = MAX_STAGE2_FILE_BYTES;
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
        if (len == MAX_STAGE2_FILE_BYTES) {
            int extra = fgetc(fp);
            if (extra != EOF) {
                free(buf);
                fclose(fp);
                return NULL;
            }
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

    /* Trailing EOF token matching Rust frontend::lex_token_count. */
    stats->token_count += 1u;
    stats->stream_digest = sn_lex_stream_mix(stats->stream_digest, SRX_TOKKINDCODE_TOKEOF, 0u, 0u);
    return 0;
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

static int run_self_test(void) {
    const char *forbidden[] = {"async", "await", "unsafe", "macro", "dyn", "yield", "goto", "setjmp"};
    const char *effects[] = {"Alloc", "BlockFfi", "Entropy", "Io", "PqcKem", "PqcSign", "Task", "Timer"};
    const char *allowed[] = {"fn", "pub", "let", "srx_sn", "async_x", "Iox"};
    const char *three_ops[] = {"<<=", ">>="};
    const char *two_ops[] = {
        "->", "=>", "==", "!=", "<=", ">=", "&&", "||",
        "<<", ">>", "+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=", ".."
    };
    const char one_ops[] = "{}()[],:;,.!?=<>+-*/%@&|^~";
    size_t i = 0u;

    for (i = 0u; i < sizeof(forbidden) / sizeof(forbidden[0]); ++i) {
        uint32_t len = 0u;
        uint64_t poly = poly_ascii(forbidden[i], &len);
        if (!sn_lex_is_forbidden_kw(len, poly)) {
            fprintf(stderr, "self-test failed: forbidden keyword '%s'\n", forbidden[i]);
            return 1;
        }
    }
    for (i = 0u; i < sizeof(effects) / sizeof(effects[0]); ++i) {
        uint32_t len = 0u;
        uint64_t poly = poly_ascii(effects[i], &len);
        if (!sn_lex_is_effect_ident(len, poly)) {
            fprintf(stderr, "self-test failed: effect '%s'\n", effects[i]);
            return 1;
        }
    }
    for (i = 0u; i < sizeof(allowed) / sizeof(allowed[0]); ++i) {
        uint32_t len = 0u;
        uint64_t poly = poly_ascii(allowed[i], &len);
        if (sn_lex_is_forbidden_kw(len, poly)) {
            fprintf(stderr, "self-test failed: allowed ident rejected '%s'\n", allowed[i]);
            return 1;
        }
    }
    for (i = 0u; i < sizeof(three_ops) / sizeof(three_ops[0]); ++i) {
        srx_LexStepPod_t s = sn_lex_punct_step3(
            (uint8_t)three_ops[i][0],
            (uint8_t)three_ops[i][1],
            (uint8_t)three_ops[i][2]
        );
        if (s.advance != 3u || s.kind == SRX_TOKKINDCODE_TOKINVALID) {
            fprintf(stderr, "self-test failed: 3-char op '%s'\n", three_ops[i]);
            return 1;
        }
    }
    for (i = 0u; i < sizeof(two_ops) / sizeof(two_ops[0]); ++i) {
        srx_LexStepPod_t s = sn_lex_punct_step((uint8_t)two_ops[i][0], (uint8_t)two_ops[i][1]);
        if (s.advance != 2u || s.kind == SRX_TOKKINDCODE_TOKINVALID) {
            fprintf(stderr, "self-test failed: 2-char op '%s'\n", two_ops[i]);
            return 1;
        }
    }
    for (i = 0u; one_ops[i] != '\0'; ++i) {
        srx_LexStepPod_t s = sn_lex_punct_step((uint8_t)one_ops[i], 0u);
        if (s.advance != 1u || s.kind == SRX_TOKKINDCODE_TOKINVALID) {
            fprintf(stderr, "self-test failed: 1-char op '%c'\n", one_ops[i]);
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
        fprintf(stderr, "self-test failed: radix prefix classification\n");
        return 1;
    }
    if (!sn_lex_is_radix_digit((uint8_t)'f', 16u)
        || !sn_lex_is_radix_digit((uint8_t)'F', 16u)
        || sn_lex_is_radix_digit((uint8_t)'g', 16u)
        || !sn_lex_is_radix_digit((uint8_t)'7', 8u)
        || sn_lex_is_radix_digit((uint8_t)'8', 8u)
        || !sn_lex_is_radix_digit((uint8_t)'1', 2u)
        || sn_lex_is_radix_digit((uint8_t)'2', 2u)) {
        fprintf(stderr, "self-test failed: radix digit classification\n");
        return 1;
    }
    printf("stage2 lexer self-test ok: forbidden=8 effects=8 ops=46\n");
    return 0;
}

static size_t strip_bootstrap_trailer(const uint8_t *buf, size_t len) {
    const size_t prefix_len = sizeof(SRX_TRAILER_PREFIX) - 1u;
    size_t pos = len;
    if (pos == 0u) {
        return 0u;
    }
    if (buf[pos - 1u] == (uint8_t)'\n') {
        pos -= 1u;
    }
    while (pos > 0u && buf[pos - 1u] != (uint8_t)'\n') {
        pos -= 1u;
    }
    if (len - pos >= prefix_len && memcmp(buf + pos, SRX_TRAILER_PREFIX, prefix_len) == 0) {
        return pos;
    }
    return len;
}

static int run_lex_cmd(const char *sn_path, const char *out_path) {
    size_t len = 0u;
    uint8_t *bytes = read_entire_file(sn_path, &len);
    LexStats_t stats;
    FILE *out = stdout;

    if (bytes == NULL) {
        fprintf(stderr, "failed reading '%s'\n", sn_path);
        return 1;
    }
    if (lex_buffer(bytes, len, sn_path, &stats) != 0) {
        free(bytes);
        return 1;
    }
    free(bytes);

    if (out_path != NULL) {
        out = fopen(out_path, "wb");
        if (out == NULL) {
            fprintf(stderr, "failed opening '%s'\n", out_path);
            return 1;
        }
    }
    fprintf(
        out,
        "token_count: %llu\neffect_count: %llu\nstream_digest: \"%016llx\"\n",
        (unsigned long long)stats.token_count,
        (unsigned long long)stats.effect_count,
        (unsigned long long)stats.stream_digest
    );
    if (out_path != NULL) {
        fclose(out);
    }
    return 0;
}

static int run_bootstrap_emit(
    const char *sn_path,
    const char *in_c_path,
    const char *in_h_path,
    const char *out_c_path,
    const char *out_h_path
) {
    size_t sn_len = 0u;
    size_t c_len = 0u;
    size_t h_len = 0u;
    uint8_t *sn_bytes = read_entire_file(sn_path, &sn_len);
    uint8_t *c_bytes = NULL;
    uint8_t *h_bytes = NULL;
    LexStats_t stats;
    size_t clean_c_len = 0u;
    FILE *fc = NULL;
    FILE *fh = NULL;

    if (sn_bytes == NULL) {
        fprintf(stderr, "failed reading '%s'\n", sn_path);
        return 1;
    }
    if (lex_buffer(sn_bytes, sn_len, sn_path, &stats) != 0) {
        free(sn_bytes);
        return 1;
    }
    free(sn_bytes);

    c_bytes = read_entire_file(in_c_path, &c_len);
    h_bytes = read_entire_file(in_h_path, &h_len);
    if (c_bytes == NULL || h_bytes == NULL) {
        free(c_bytes);
        free(h_bytes);
        fprintf(stderr, "failed reading input C/H artifacts\n");
        return 1;
    }
    clean_c_len = strip_bootstrap_trailer(c_bytes, c_len);

    fc = fopen(out_c_path, "wb");
    fh = fopen(out_h_path, "wb");
    if (fc == NULL || fh == NULL) {
        if (fc != NULL) {
            fclose(fc);
        }
        if (fh != NULL) {
            fclose(fh);
        }
        free(c_bytes);
        free(h_bytes);
        fprintf(stderr, "failed opening output C/H artifacts\n");
        return 1;
    }

    if (fwrite(c_bytes, 1u, clean_c_len, fc) != clean_c_len) {
        fclose(fc);
        fclose(fh);
        free(c_bytes);
        free(h_bytes);
        return 1;
    }
    if (clean_c_len > 0u && c_bytes[clean_c_len - 1u] != (uint8_t)'\n') {
        fputc('\n', fc);
    }
    fprintf(
        fc,
        "%stokens=%llu effects=%llu digest=%016llx */\n",
        SRX_TRAILER_PREFIX,
        (unsigned long long)stats.token_count,
        (unsigned long long)stats.effect_count,
        (unsigned long long)stats.stream_digest
    );
    if (fwrite(h_bytes, 1u, h_len, fh) != h_len) {
        fclose(fc);
        fclose(fh);
        free(c_bytes);
        free(h_bytes);
        return 1;
    }

    fclose(fc);
    fclose(fh);
    free(c_bytes);
    free(h_bytes);
    return 0;
}

int main(int argc, char **argv) {
    if (argc >= 2 && strcmp(argv[1], "--self-test") == 0) {
        return run_self_test();
    }
    if (argc == 3 && strcmp(argv[1], "--lex") == 0) {
        return run_lex_cmd(argv[2], NULL);
    }
    if (argc == 5 && strcmp(argv[1], "--lex") == 0 && strcmp(argv[3], "--out") == 0) {
        return run_lex_cmd(argv[2], argv[4]);
    }
    if (argc == 7 && strcmp(argv[1], "--bootstrap-emit") == 0) {
        return run_bootstrap_emit(argv[2], argv[3], argv[4], argv[5], argv[6]);
    }
    fprintf(
        stderr,
        "Usage: stage2_driver <--self-test | --lex <file.sn> [--out <yaml>] | --bootstrap-emit <sn> <in.c> <in.h> <out.c> <out.h>>\n"
    );
    return 2;
}
