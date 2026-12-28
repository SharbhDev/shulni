/*
 * Wave 1 G3 shadow canary runtime for srx-lint (strict ISO C11).
 * Links against generated rules.c / tracked abi/rules.h (SRX_ABI_VERSION == 1u).
 * Portable ISO C11: zero GNU extensions, zero POSIX-only calls, zero f64 math.
 */

#include "rules.h"

#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#ifdef _WIN32
#include <fcntl.h>
#include <io.h>
#endif

SRX_STATIC_ASSERT(SRX_ABI_VERSION == 1u, "SRX_ABI_VERSION mismatch");

#ifndef SRX_LINT_VERSION
#define SRX_LINT_VERSION "0.0.1"
#endif

#define MAX_EXTERNAL_DICT_BYTES (16u * 1024u * 1024u)

/* --- Embedded ASD-STE100 rule tables (mirrors crates/srx-lint/src/lib.rs) --- */

static const char *const CONTRACTIONS[] = {
    "don't",    "can't",     "won't",     "isn't",    "aren't",
    "wasn't",   "weren't",   "doesn't",   "didn't",   "haven't",
    "hasn't",   "hadn't",    "wouldn't",  "couldn't", "shouldn't",
    "it's",     "we're",     "they're",   "you're",   "i'm",
    "that's",   "there's",   "here's",    "what's",   "let's"
};
static const size_t CONTRACTIONS_LEN = sizeof(CONTRACTIONS) / sizeof(CONTRACTIONS[0]);

typedef struct filler_pair {
    const char *forbidden;
    const char *replacement;
} filler_pair_t;

static const filler_pair_t BUILTIN_FILLER_VERBS[] = {
    {"utilize", "use"},
    {"utilizes", "uses"},
    {"utilized", "used"},
    {"leverage", "use"},
    {"leverages", "uses"},
    {"leveraged", "used"},
    {"ensure", "verify"},
    {"ensures", "verifies"},
    {"facilitate", "help"},
    {"synergize", "combine"}
};
static const size_t FILLER_VERBS_LEN =
    sizeof(BUILTIN_FILLER_VERBS) / sizeof(BUILTIN_FILLER_VERBS[0]);

static const char *const ING_ALLOWLIST[] = {
    "thing",       "string",      "ring",        "king",       "wing",
    "sing",        "bring",       "spring",      "morning",    "evening",
    "setting",     "warning",     "heading",     "padding",    "binding",
    "routing",     "logging",     "testing",     "tooling",    "hosting",
    "pairing",     "staging",     "versioning",  "encoding",   "decoding",
    "signing",     "billing",     "missing",     "existing",   "remaining",
    "following",   "pending",     "running",     "nothing",    "something",
    "anything",    "everything",  "during",      "using",      "being",
    "having",      "going",       "ceiling",     "sibling",    "opening",
    "closing",     "mapping",     "listing",     "scaffolding","monitoring",
    "tracking",    "building",    "checking",    "parsing",    "pinning",
    "masking",     "framing",     "streaming",   "starting",   "stopping",
    "reading",     "writing",     "waiting",     "sending",    "working",
    "blocking"
};
static const size_t ING_ALLOWLIST_LEN = sizeof(ING_ALLOWLIST) / sizeof(ING_ALLOWLIST[0]);

/* --- Minimal portable allocation and string helpers --- */

static void *xmalloc(size_t n) {
    void *p = malloc(n > 0u ? n : 1u);
    if (p == NULL) {
        fprintf(stderr, "ERROR: out of memory\n");
        exit(1);
    }
    return p;
}

static void *xrealloc(void *ptr, size_t n) {
    void *p = realloc(ptr, n > 0u ? n : 1u);
    if (p == NULL) {
        fprintf(stderr, "ERROR: out of memory\n");
        exit(1);
    }
    return p;
}

static char *xstrndup(const char *s, size_t n) {
    char *out = (char *)xmalloc(n + 1u);
    if (n > 0u) {
        memcpy(out, s, n);
    }
    out[n] = '\0';
    return out;
}

static char *xstrdup(const char *s) {
    return xstrndup(s, strlen(s));
}

static unsigned char ascii_tolower(unsigned char c) {
    if (c >= (unsigned char)'A' && c <= (unsigned char)'Z') {
        return (unsigned char)(c + 32u);
    }
    return c;
}

static char *xstrndup_lower(const char *s, size_t n) {
    char *out = (char *)xmalloc(n + 1u);
    size_t i = 0u;
    for (i = 0u; i < n; ++i) {
        out[i] = (char)ascii_tolower((unsigned char)s[i]);
    }
    out[n] = '\0';
    return out;
}

static int ascii_eq_ci(const char *a, const char *b) {
    size_t i = 0u;
    for (;;) {
        unsigned char ca = ascii_tolower((unsigned char)a[i]);
        unsigned char cb = ascii_tolower((unsigned char)b[i]);
        if (ca != cb) {
            return 0;
        }
        if (ca == 0u) {
            return 1;
        }
        i += 1u;
    }
}

static int ascii_is_alnum(unsigned char c) {
    return (c >= (unsigned char)'0' && c <= (unsigned char)'9')
        || (c >= (unsigned char)'A' && c <= (unsigned char)'Z')
        || (c >= (unsigned char)'a' && c <= (unsigned char)'z');
}

/* Matches Rust char::is_whitespace() for ASCII and common UTF-8 spaces. */
static size_t ws_bytes_at(const char *s, size_t len, size_t pos) {
    unsigned char b0 = (unsigned char)s[pos];
    if (b0 == ' ' || b0 == '\t' || b0 == '\n' || b0 == '\r' || b0 == 0x0Bu || b0 == 0x0Cu) {
        return 1u;
    }
    if (b0 == 0xC2u && pos + 1u < len) {
        unsigned char b1 = (unsigned char)s[pos + 1u];
        if (b1 == 0x85u || b1 == 0xA0u) {
            return 2u;
        }
    }
    if (b0 == 0xE2u && pos + 2u < len) {
        unsigned char b1 = (unsigned char)s[pos + 1u];
        unsigned char b2 = (unsigned char)s[pos + 2u];
        if (b1 == 0x80u && ((b2 >= 0x80u && b2 <= 0x8Au) || b2 == 0xA8u || b2 == 0xA9u || b2 == 0xAFu)) {
            return 3u;
        }
        if (b1 == 0x81u && b2 == 0x9Fu) {
            return 3u;
        }
    }
    if (b0 == 0xE3u && pos + 2u < len) {
        if ((unsigned char)s[pos + 1u] == 0x80u && (unsigned char)s[pos + 2u] == 0x80u) {
            return 3u;
        }
    }
    return 0u;
}

static size_t utf8_char_len(unsigned char b0) {
    if (b0 < 0x80u) { return 1u; }
    if ((b0 & 0xE0u) == 0xC0u) { return 2u; }
    if ((b0 & 0xF0u) == 0xE0u) { return 3u; }
    if ((b0 & 0xF8u) == 0xF0u) { return 4u; }
    return 1u;
}

static char *xformat(const char *fmt, const char *arg) {
    size_t len = strlen(fmt) + strlen(arg) + 16u;
    char *buf = (char *)xmalloc(len);
    snprintf(buf, len, fmt, arg);
    return buf;
}

static char *xformat_u32_u32(const char *fmt, uint32_t a, uint32_t b) {
    char *buf = (char *)xmalloc(96u);
    snprintf(buf, 96u, fmt, (unsigned)a, (unsigned)b);
    return buf;
}

/* --- Dynamic string list and glossary --- */

typedef struct str_list {
    char **items;
    size_t len;
    size_t cap;
} str_list_t;

static void str_list_push(str_list_t *list, char *val) {
    if (list->len == list->cap) {
        size_t next = 0u;
        if (list->cap > (SIZE_MAX / sizeof(char *)) / 2u) {
            fprintf(stderr, "srx-lint: allocation overflow\n");
            exit(2);
        }
        next = list->cap == 0u ? 16u : list->cap * 2u;
        list->items = (char **)xrealloc(list->items, next * sizeof(char *));
        list->cap = next;
    }
    list->items[list->len] = val;
    list->len += 1u;
}

static int str_list_contains(const str_list_t *list, const char *needle) {
    size_t i = 0u;
    for (i = 0u; i < list->len; ++i) {
        if (strcmp(list->items[i], needle) == 0) {
            return 1;
        }
    }
    return 0;
}

static void str_list_free(str_list_t *list) {
    size_t i = 0u;
    for (i = 0u; i < list->len; ++i) {
        free(list->items[i]);
    }
    free(list->items);
    list->items = NULL;
    list->len = 0u;
    list->cap = 0u;
}

typedef struct term_repl {
    char *forbidden;
    char *replacement;
} term_repl_t;

typedef struct glossary {
    str_list_t technical_names_lower;
    str_list_t banned_terms_lower;
    term_repl_t *repls;
    size_t repls_len;
    size_t repls_cap;
} glossary_t;

static void glossary_push_repl(glossary_t *g, char *forbidden, char *replacement) {
    if (g->repls_len == g->repls_cap) {
        size_t next = 0u;
        if (g->repls_cap > (SIZE_MAX / sizeof(term_repl_t)) / 2u) {
            fprintf(stderr, "srx-lint: allocation overflow\n");
            exit(2);
        }
        next = g->repls_cap == 0u ? 16u : g->repls_cap * 2u;
        g->repls = (term_repl_t *)xrealloc(g->repls, next * sizeof(term_repl_t));
        g->repls_cap = next;
    }
    g->repls[g->repls_len].forbidden = forbidden;
    g->repls[g->repls_len].replacement = replacement;
    g->repls_len += 1u;
}

static const char *glossary_find_repl(const glossary_t *g, const char *word_lower) {
    size_t i = 0u;
    for (i = 0u; i < g->repls_len; ++i) {
        if (ascii_eq_ci(g->repls[i].forbidden, word_lower)) {
            return g->repls[i].replacement;
        }
    }
    return NULL;
}

static void glossary_free(glossary_t *g) {
    size_t i = 0u;
    str_list_free(&g->technical_names_lower);
    str_list_free(&g->banned_terms_lower);
    for (i = 0u; i < g->repls_len; ++i) {
        free(g->repls[i].forbidden);
        free(g->repls[i].replacement);
    }
    free(g->repls);
    g->repls = NULL;
    g->repls_len = 0u;
    g->repls_cap = 0u;
}

/* --- Diagnostics list --- */

typedef struct diag {
    char *rule_id;
    const char *severity;
    char *rel_path;
    uint64_t start;
    uint64_t end;
    char *excerpt;
    char *message;
    char *suggestion; /* NULL for JSON null */
} diag_t;

typedef struct diag_list {
    diag_t *items;
    size_t len;
    size_t cap;
} diag_list_t;

static void diag_push(diag_list_t *list, diag_t d) {
    if (list->len == list->cap) {
        size_t next = 0u;
        if (list->cap > (SIZE_MAX / sizeof(diag_t)) / 2u) {
            fprintf(stderr, "srx-lint: allocation overflow\n");
            exit(2);
        }
        next = list->cap == 0u ? 32u : list->cap * 2u;
        list->items = (diag_t *)xrealloc(list->items, next * sizeof(diag_t));
        list->cap = next;
    }
    list->items[list->len] = d;
    list->len += 1u;
}

static void diag_list_free(diag_list_t *list) {
    size_t i = 0u;
    for (i = 0u; i < list->len; ++i) {
        free(list->items[i].rule_id);
        free(list->items[i].rel_path);
        free(list->items[i].excerpt);
        free(list->items[i].message);
        free(list->items[i].suggestion);
    }
    free(list->items);
    list->items = NULL;
    list->len = 0u;
    list->cap = 0u;
}

/* --- Minimal portable SHA-256 (FIPS 180-4) for --asd-dict-sha256 --- */

static const uint32_t SHA256_K[64] = {
    0x428a2f98u, 0x71374491u, 0xb5c0fbcfu, 0xe9b5dba5u, 0x3956c25bu, 0x59f111f1u, 0x923f82a4u, 0xab1c5ed5u,
    0xd807aa98u, 0x12835b01u, 0x243185beu, 0x550c7dc3u, 0x72be5d74u, 0x80deb1feu, 0x9bdc06a7u, 0xc19bf174u,
    0xe49b69c1u, 0xefbe4786u, 0x0fc19dc6u, 0x240ca1ccu, 0x2de92c6fu, 0x4a7484aau, 0x5cb0a9dcu, 0x76f988dau,
    0x983e5152u, 0xa831c66du, 0xb00327c8u, 0xbf597fc7u, 0xc6e00bf3u, 0xd5a79147u, 0x06ca6351u, 0x14292967u,
    0x27b70a85u, 0x2e1b2138u, 0x4d2c6dfcu, 0x53380d13u, 0x650a7354u, 0x766a0abbu, 0x81c2c92eu, 0x92722c85u,
    0xa2bfe8a1u, 0xa81a664bu, 0xc24b8b70u, 0xc76c51a3u, 0xd192e819u, 0xd6990624u, 0xf40e3585u, 0x106aa070u,
    0x19a4c116u, 0x1e376c08u, 0x2748774cu, 0x34b0bcb5u, 0x391c0cb3u, 0x4ed8aa4au, 0x5b9cca4fu, 0x682e6ff3u,
    0x748f82eeu, 0x78a5636fu, 0x84c87814u, 0x8cc70208u, 0x90befffau, 0xa4506cebu, 0xbef9a3f7u, 0xc67178f2u
};

static uint32_t rotr32(uint32_t x, uint32_t n) {
    return (x >> n) | (x << (32u - n));
}

static void sha256_transform(uint32_t state[8], const unsigned char block[64]) {
    uint32_t w[64];
    uint32_t a = state[0], b = state[1], c = state[2], d = state[3];
    uint32_t e = state[4], f = state[5], g = state[6], h = state[7];
    size_t i = 0u;
    for (i = 0u; i < 16u; ++i) {
        w[i] = ((uint32_t)block[i * 4u] << 24u)
            | ((uint32_t)block[i * 4u + 1u] << 16u)
            | ((uint32_t)block[i * 4u + 2u] << 8u)
            | (uint32_t)block[i * 4u + 3u];
    }
    for (i = 16u; i < 64u; ++i) {
        uint32_t s0 = rotr32(w[i - 15u], 7u) ^ rotr32(w[i - 15u], 18u) ^ (w[i - 15u] >> 3u);
        uint32_t s1 = rotr32(w[i - 2u], 17u) ^ rotr32(w[i - 2u], 19u) ^ (w[i - 2u] >> 10u);
        w[i] = w[i - 16u] + s0 + w[i - 7u] + s1;
    }
    for (i = 0u; i < 64u; ++i) {
        uint32_t s1 = rotr32(e, 6u) ^ rotr32(e, 11u) ^ rotr32(e, 25u);
        uint32_t ch = (e & f) ^ ((~e) & g);
        uint32_t t1 = h + s1 + ch + SHA256_K[i] + w[i];
        uint32_t s0 = rotr32(a, 2u) ^ rotr32(a, 13u) ^ rotr32(a, 22u);
        uint32_t maj = (a & b) ^ (a & c) ^ (b & c);
        uint32_t t2 = s0 + maj;
        h = g; g = f; f = e; e = d + t1;
        d = c; c = b; b = a; a = t1 + t2;
    }
    state[0] += a; state[1] += b; state[2] += c; state[3] += d;
    state[4] += e; state[5] += f; state[6] += g; state[7] += h;
}

static void sha256_bytes(const unsigned char *data, size_t len, unsigned char out[32]) {
    uint32_t state[8] = {
        0x6a09e667u, 0xbb67ae85u, 0x3c6ef372u, 0xa54ff53au,
        0x510e527fu, 0x9b05688cu, 0x1f83d9abu, 0x5be0cd19u
    };
    unsigned char tail[128];
    size_t full = (len / 64u) * 64u;
    size_t rem = len - full;
    size_t i = 0u;
    uint64_t bit_len = (uint64_t)len * 8u;
    size_t total_tail = 0u;

    for (i = 0u; i < full; i += 64u) {
        sha256_transform(state, data + i);
    }
    memset(tail, 0, sizeof(tail));
    if (rem > 0u) {
        memcpy(tail, data + full, rem);
    }
    tail[rem] = 0x80u;
    total_tail = (rem < 56u) ? 64u : 128u;
    for (i = 0u; i < 8u; ++i) {
        tail[total_tail - 1u - i] = (unsigned char)((bit_len >> (i * 8u)) & 0xFFu);
    }
    sha256_transform(state, tail);
    if (total_tail == 128u) {
        sha256_transform(state, tail + 64u);
    }
    for (i = 0u; i < 8u; ++i) {
        out[i * 4u] = (unsigned char)((state[i] >> 24u) & 0xFFu);
        out[i * 4u + 1u] = (unsigned char)((state[i] >> 16u) & 0xFFu);
        out[i * 4u + 2u] = (unsigned char)((state[i] >> 8u) & 0xFFu);
        out[i * 4u + 3u] = (unsigned char)(state[i] & 0xFFu);
    }
}

static int hex_nibble(unsigned char c) {
    if (c >= (unsigned char)'0' && c <= (unsigned char)'9') { return (int)(c - (unsigned char)'0'); }
    if (c >= (unsigned char)'a' && c <= (unsigned char)'f') { return (int)(c - (unsigned char)'a' + 10); }
    if (c >= (unsigned char)'A' && c <= (unsigned char)'F') { return (int)(c - (unsigned char)'A' + 10); }
    return -1;
}

static int decode_hex_32(const char *hex, unsigned char out[32]) {
    size_t i = 0u;
    if (strlen(hex) != 64u) {
        return 0;
    }
    for (i = 0u; i < 32u; ++i) {
        int hi = hex_nibble((unsigned char)hex[i * 2u]);
        int lo = hex_nibble((unsigned char)hex[i * 2u + 1u]);
        if (hi < 0 || lo < 0) {
            return 0;
        }
        out[i] = (unsigned char)((hi << 4) | lo);
    }
    return 1;
}

/* --- File reading --- */

static char *read_file_all(const char *path, size_t max_bytes, size_t *out_len) {
    const size_t hard_cap = (max_bytes > 0u) ? max_bytes : (64u * 1024u * 1024u);
    FILE *fp = fopen(path, "rb");
    size_t cap = 4096u;
    size_t len = 0u;
    char *buf = NULL;
    if (fp == NULL) {
        return NULL;
    }
    buf = (char *)xmalloc(cap + 1u);
    for (;;) {
        size_t n = fread(buf + len, 1u, cap - len, fp);
        len += n;
        if (len > hard_cap) {
            fclose(fp);
            free(buf);
            *out_len = len;
            return NULL;
        }
        if (n == 0u) {
            if (ferror(fp)) {
                fclose(fp);
                free(buf);
                *out_len = 0u;
                return NULL;
            }
            break;
        }
        if (len == cap) {
            if (cap > (SIZE_MAX - 1u) / 2u || cap > hard_cap) {
                fclose(fp);
                free(buf);
                *out_len = len;
                return NULL;
            }
            cap *= 2u;
            if (cap > hard_cap + 1u) {
                cap = hard_cap + 1u;
            }
            buf = (char *)xrealloc(buf, cap + 1u);
        }
    }
    fclose(fp);
    buf[len] = '\0';
    *out_len = len;
    return buf;
}

/* --- Minimal TOML glossary parser for .srx/ste-glossary.toml --- */

static const char *skip_toml_ws_and_comments(const char *p, const char *end) {
    while (p < end) {
        if (*p == ' ' || *p == '\t' || *p == '\r' || *p == '\n') {
            p += 1;
        } else if (*p == '#') {
            while (p < end && *p != '\n') {
                p += 1;
            }
        } else {
            break;
        }
    }
    return p;
}

static char *parse_toml_string(const char **pp, const char *end) {
    const char *p = *pp;
    char *buf = NULL;
    size_t len = 0u;
    size_t cap = 64u;
    if (p >= end || *p != '"') {
        return NULL;
    }
    p += 1;
    buf = (char *)xmalloc(cap);
    while (p < end && *p != '"') {
        char ch = *p++;
        if (ch == '\\' && p < end) {
            char esc = *p++;
            if (esc == '"' || esc == '\\') { ch = esc; }
            else if (esc == 'n') { ch = '\n'; }
            else if (esc == 'r') { ch = '\r'; }
            else if (esc == 't') { ch = '\t'; }
            else { ch = esc; }
        }
        if (len + 1u >= cap) {
            if (cap > SIZE_MAX / 2u) {
                free(buf);
                return NULL;
            }
            cap *= 2u;
            buf = (char *)xrealloc(buf, cap);
        }
        buf[len++] = ch;
    }
    if (p >= end || *p != '"') {
        free(buf);
        return NULL;
    }
    p += 1;
    buf[len] = '\0';
    *pp = p;
    return buf;
}

static int parse_glossary_toml(const char *raw, size_t raw_len, glossary_t *g) {
    const char *p = raw;
    const char *end = raw + raw_len;
    int in_repl = 0;
    char *pending_forbidden = NULL;
    char *pending_replacement = NULL;

    while (p < end) {
        const char *kstart = NULL;
        const char *kend = NULL;
        size_t klen = 0u;

        p = skip_toml_ws_and_comments(p, end);
        if (p >= end) {
            break;
        }
        if (*p == '[') {
            if (in_repl && pending_forbidden != NULL && pending_replacement != NULL) {
                glossary_push_repl(g, pending_forbidden, pending_replacement);
                pending_forbidden = NULL;
                pending_replacement = NULL;
            } else {
                free(pending_forbidden);
                free(pending_replacement);
                pending_forbidden = NULL;
                pending_replacement = NULL;
            }
            p += 1;
            if (p < end && *p == '[') {
                const char *sstart = p + 1;
                const char *send = sstart;
                while (send < end && *send != ']') { send += 1; }
                in_repl = (send - sstart == 22 && memcmp(sstart, "preferred_replacements", 22u) == 0);
                p = send;
                while (p < end && *p != '\n') { p += 1; }
            } else {
                in_repl = 0;
                while (p < end && *p != '\n') { p += 1; }
            }
            continue;
        }

        kstart = p;
        while (p < end && *p != '=' && *p != ' ' && *p != '\t' && *p != '\n') {
            p += 1;
        }
        kend = p;
        klen = (size_t)(kend - kstart);
        while (p < end && (*p == ' ' || *p == '\t')) { p += 1; }
        if (p >= end || *p != '=') {
            while (p < end && *p != '\n') { p += 1; }
            continue;
        }
        p += 1;
        while (p < end && (*p == ' ' || *p == '\t')) { p += 1; }

        if (!in_repl && (klen == 15u && memcmp(kstart, "technical_names", 15u) == 0)) {
            if (p < end && *p == '[') {
                p += 1;
                while (p < end) {
                    p = skip_toml_ws_and_comments(p, end);
                    if (p >= end || *p == ']') { if (p < end) { p += 1; } break; }
                    if (*p == ',') { p += 1; continue; }
                    if (*p == '"') {
                        char *s = parse_toml_string(&p, end);
                        if (s == NULL) { free(pending_forbidden); free(pending_replacement); return 0; }
                        str_list_push(&g->technical_names_lower, xstrndup_lower(s, strlen(s)));
                        free(s);
                    } else {
                        free(pending_forbidden); free(pending_replacement); return 0;
                    }
                }
            }
        } else if (!in_repl && (klen == 12u && memcmp(kstart, "banned_terms", 12u) == 0)) {
            if (p < end && *p == '[') {
                p += 1;
                while (p < end) {
                    p = skip_toml_ws_and_comments(p, end);
                    if (p >= end || *p == ']') { if (p < end) { p += 1; } break; }
                    if (*p == ',') { p += 1; continue; }
                    if (*p == '"') {
                        char *s = parse_toml_string(&p, end);
                        if (s == NULL) { free(pending_forbidden); free(pending_replacement); return 0; }
                        str_list_push(&g->banned_terms_lower, xstrndup_lower(s, strlen(s)));
                        free(s);
                    } else {
                        free(pending_forbidden); free(pending_replacement); return 0;
                    }
                }
            }
        } else if (in_repl && (klen == 9u && memcmp(kstart, "forbidden", 9u) == 0)) {
            free(pending_forbidden);
            pending_forbidden = parse_toml_string(&p, end);
        } else if (in_repl && (klen == 11u && memcmp(kstart, "replacement", 11u) == 0)) {
            free(pending_replacement);
            pending_replacement = parse_toml_string(&p, end);
        } else {
            while (p < end && *p != '\n') { p += 1; }
        }
    }

    if (in_repl && pending_forbidden != NULL && pending_replacement != NULL) {
        glossary_push_repl(g, pending_forbidden, pending_replacement);
    } else {
        free(pending_forbidden);
        free(pending_replacement);
    }
    return 1;
}

/* --- Rule lookups --- */

static int is_contraction(const char *lower) {
    size_t i = 0u;
    for (i = 0u; i < CONTRACTIONS_LEN; ++i) {
        if (strcmp(CONTRACTIONS[i], lower) == 0) {
            return 1;
        }
    }
    return 0;
}

static uint32_t find_filler_idx(const char *lower) {
    size_t i = 0u;
    for (i = 0u; i < FILLER_VERBS_LEN; ++i) {
        if (strcmp(BUILTIN_FILLER_VERBS[i].forbidden, lower) == 0) {
            return (uint32_t)(i + 1u);
        }
    }
    return 0u;
}

static int is_ing_candidate(const char *lower, size_t len) {
    size_t i = 0u;
    if (len <= 5u) {
        return 0;
    }
    if (strcmp(lower + len - 3u, "ing") != 0) {
        return 0;
    }
    for (i = 0u; i < len; ++i) {
        unsigned char c = (unsigned char)lower[i];
        if (c < (unsigned char)'a' || c > (unsigned char)'z') {
            return 0;
        }
    }
    for (i = 0u; i < ING_ALLOWLIST_LEN; ++i) {
        if (strcmp(ING_ALLOWLIST[i], lower) == 0) {
            return 0;
        }
    }
    return 1;
}

static const char *severity_str(uint64_t sev) {
    if (sev == SRX_LINTSEV_SEVERROR) { return "Error"; }
    if (sev == SRX_LINTSEV_SEVWARNING) { return "Warning"; }
    return "Note";
}

/* --- Markdown masking preserving exact UTF-8 byte offsets --- */

static char *mask_markdown_syntax(const char *line, size_t len) {
    char *out = xstrndup(line, len);
    int in_tick = 0;
    size_t i = 0u;

    /* Step 1: mask inline code (exact byte length preserved). */
    for (i = 0u; i < len; ++i) {
        if (out[i] == '`') {
            in_tick = !in_tick;
            out[i] = ' ';
        } else if (in_tick) {
            out[i] = ' ';
        }
    }

    /* Step 2: mask markdown link targets ](...) with nested paren depth. */
    i = 0u;
    while (i + 1u < len) {
        if (out[i] == ']' && out[i + 1u] == '(') {
            size_t j = i + 2u;
            size_t depth = 1u;
            while (j < len && depth > 0u) {
                if (out[j] == '(') { depth += 1u; }
                else if (out[j] == ')') { depth -= 1u; }
                j += 1u;
            }
            if (depth == 0u) {
                size_t k = 0u;
                for (k = i + 1u; k < j; ++k) {
                    out[k] = ' ';
                }
                i = j;
                continue;
            }
        }
        i += 1u;
    }
    return out;
}

static void check_line_words(
    const char *rel_path,
    const char *orig_line,
    const char *masked,
    size_t line_len,
    size_t line_offset,
    const glossary_t *glossary,
    uint8_t errors_only,
    diag_list_t *out
) {
    size_t idx = 0u;
    while (idx < line_len) {
        size_t start = 0u;
        size_t wlen = 0u;
        char *word = NULL;
        char *lower = NULL;
        uint8_t is_tn = 0u;
        uint8_t is_ctr = 0u;
        uint32_t filler_idx = 0u;
        uint8_t is_ban = 0u;
        uint8_t is_ing = 0u;
        uint64_t rule = 0u;

        while (idx < line_len && sn_ste_is_word_byte((uint8_t)masked[idx]) == 0u) {
            idx += 1u;
        }
        start = idx;
        while (idx < line_len && sn_ste_is_word_byte((uint8_t)masked[idx]) != 0u) {
            idx += 1u;
        }
        if (start == idx) {
            continue;
        }
        wlen = idx - start;
        word = xstrndup(masked + start, wlen);
        lower = xstrndup_lower(masked + start, wlen);

        is_tn = (uint8_t)(str_list_contains(&glossary->technical_names_lower, lower) ? 1u : 0u);
        is_ctr = (uint8_t)(is_contraction(lower) ? 1u : 0u);
        filler_idx = find_filler_idx(lower);
        is_ban = (uint8_t)(str_list_contains(&glossary->banned_terms_lower, lower) ? 1u : 0u);
        is_ing = (uint8_t)(is_ing_candidate(lower, wlen) ? 1u : 0u);

        rule = sn_ste_classify_word(is_tn, is_ctr, filler_idx, is_ban, is_ing);
        if (sn_ste_should_emit(rule, errors_only) != 0u) {
            diag_t d;
            uint64_t sev = sn_ste_rule_severity(rule);
            d.rel_path = xstrdup(rel_path);
            d.severity = severity_str(sev);
            d.start = (uint64_t)(line_offset + start);
            d.end = (uint64_t)(line_offset + idx);
            d.excerpt = xstrndup(orig_line + start, wlen);
            d.suggestion = NULL;

            if (rule == SRX_LINTRULE_STE001CONTRACTION) {
                d.rule_id = xstrdup("STE-001");
                d.message = xformat("ASD-STE100 forbids contraction '%s'.", word);
                d.suggestion = xstrdup("Write the full uncontracted form.");
            } else if (rule == SRX_LINTRULE_STE002FILLERVERB) {
                const char *repl = glossary_find_repl(glossary, lower);
                if (repl == NULL) {
                    repl = BUILTIN_FILLER_VERBS[filler_idx - 1u].replacement;
                }
                d.rule_id = xstrdup("STE-002");
                d.message = xformat("Term '%s' violates controlled vocabulary.", word);
                d.suggestion = xformat("Use '%s'.", repl);
            } else if (rule == SRX_LINTRULE_STE002GLOSSARYBANNED) {
                const char *repl = glossary_find_repl(glossary, lower);
                if (repl == NULL && filler_idx > 0u) {
                    repl = BUILTIN_FILLER_VERBS[filler_idx - 1u].replacement;
                }
                d.rule_id = xstrdup("STE-002");
                d.message = xformat("Glossary bans term '%s'.", word);
                if (repl != NULL) {
                    d.suggestion = xformat("Use '%s'.", repl);
                }
            } else {
                d.rule_id = xstrdup("STE-003");
                d.message = xformat(
                    "Possible progressive -ing verb '%s' outside Technical Names.",
                    word
                );
                d.suggestion = xstrdup("Use simple tense or declare a Technical Name.");
            }
            diag_push(out, d);
        }

        free(word);
        free(lower);
    }
}

static uint32_t count_sentence_words(const char *s, size_t len) {
    size_t i = 0u;
    uint32_t count = 0u;
    while (i < len) {
        size_t ws = 0u;
        int has_alnum = 0;
        while (i < len && (ws = ws_bytes_at(s, len, i)) > 0u) {
            i += ws;
        }
        if (i >= len) {
            break;
        }
        while (i < len && ws_bytes_at(s, len, i) == 0u) {
            if (ascii_is_alnum((unsigned char)s[i])) {
                has_alnum = 1;
            }
            i += utf8_char_len((unsigned char)s[i]);
        }
        if (has_alnum) {
            count += 1u;
        }
    }
    return count;
}

static int is_ascii_ws(unsigned char c) {
    return c == ' ' || c == '\t' || c == '\r' || c == '\n';
}

static void check_sentence_lengths(
    const char *rel_path,
    const char *orig_line,
    const char *masked,
    size_t line_len,
    size_t line_offset,
    uint8_t is_procedural,
    uint8_t errors_only,
    diag_list_t *out
) {
    size_t start = 0u;
    size_t idx = 0u;
    while (idx < line_len) {
        size_t clen = utf8_char_len((unsigned char)masked[idx]);
        size_t end = idx + clen;
        uint8_t is_end = 0u;
        if (end > line_len) {
            end = line_len;
        }
        if (clen == 1u) {
            is_end = sn_ste_is_sentence_end((uint8_t)masked[idx]);
        }
        if (is_end != 0u || end == line_len) {
            size_t ts = start;
            size_t te = end;
            while (ts < te && is_ascii_ws((unsigned char)masked[ts])) {
                ts += 1u;
            }
            while (te > ts && is_ascii_ws((unsigned char)masked[te - 1u])) {
                te -= 1u;
            }
            if (ts < te) {
                uint32_t words = count_sentence_words(masked + ts, te - ts);
                uint64_t rule = sn_ste_classify_sentence(words, is_procedural);
                if (sn_ste_should_emit(rule, errors_only) != 0u) {
                    uint32_t limit = sn_ste_sentence_limit(is_procedural);
                    uint64_t sev = sn_ste_rule_severity(rule);
                    diag_t d;
                    d.rule_id = xstrdup(rule == SRX_LINTRULE_STE005PROCEDURALLEN ? "STE-005" : "STE-004");
                    d.severity = severity_str(sev);
                    d.rel_path = xstrdup(rel_path);
                    d.start = (uint64_t)(line_offset + ts);
                    d.end = (uint64_t)(line_offset + te);
                    d.excerpt = xstrndup(orig_line + ts, te - ts);
                    d.message = xformat_u32_u32("Sentence has %u words (limit: %u).", words, limit);
                    d.suggestion = xstrdup("Split into shorter active-voice sentences.");
                    diag_push(out, d);
                }
            }
            start = end;
        }
        idx = end;
    }
}

static void lint_buffer(
    const char *rel_path,
    const char *content,
    size_t content_len,
    const glossary_t *glossary,
    uint8_t errors_only,
    diag_list_t *out
) {
    uint8_t in_fence = 0u;
    size_t pos = 0u;
    for (;;) {
        const char *line = content + pos;
        const char *nl = (const char *)memchr(line, '\n', content_len - pos);
        size_t line_len = (nl != NULL) ? (size_t)(nl - line) : (content_len - pos);
        size_t trim_pos = 0u;
        size_t ws = 0u;
        uint8_t first_non_ws = 0u;

        while (trim_pos < line_len && (ws = ws_bytes_at(line, line_len, trim_pos)) > 0u) {
            trim_pos += ws;
        }
        if (trim_pos + 3u <= line_len
            && (memcmp(line + trim_pos, "```", 3u) == 0
                || memcmp(line + trim_pos, "~~~", 3u) == 0)) {
            in_fence = (uint8_t)(in_fence == 0u ? 1u : 0u);
        } else {
            first_non_ws = (trim_pos < line_len) ? (uint8_t)line[trim_pos] : 0u;
            if (sn_ste_should_skip_line(in_fence, first_non_ws) == 0u) {
                uint8_t second_non_ws =
                    (trim_pos + 1u < line_len) ? (uint8_t)line[trim_pos + 1u] : 0u;
                uint8_t is_proc = sn_ste_is_procedural_bullet(first_non_ws, second_non_ws);
                char *masked = mask_markdown_syntax(line, line_len);
                check_line_words(rel_path, line, masked, line_len, pos, glossary, errors_only, out);
                if (is_proc != 0u && trim_pos + 2u <= line_len) {
                    size_t skip = trim_pos + 2u;
                    check_sentence_lengths(
                        rel_path,
                        line + skip,
                        masked + skip,
                        line_len - skip,
                        pos + skip,
                        is_proc,
                        errors_only,
                        out
                    );
                } else {
                    check_sentence_lengths(
                        rel_path, line, masked, line_len, pos, is_proc, errors_only, out
                    );
                }
                free(masked);
            }
        }

        if (nl == NULL) {
            break;
        }
        pos += line_len + 1u;
    }
}

static int diag_cmp(const void *pa, const void *pb) {
    const diag_t *a = (const diag_t *)pa;
    const diag_t *b = (const diag_t *)pb;
    int c = strcmp(a->rel_path, b->rel_path);
    if (c != 0) { return c; }
    if (a->start < b->start) { return -1; }
    if (a->start > b->start) { return 1; }
    if (a->end < b->end) { return -1; }
    if (a->end > b->end) { return 1; }
    c = strcmp(a->rule_id, b->rule_id);
    if (c != 0) { return c; }
    return strcmp(a->message, b->message);
}

/* --- Output emitters (byte-identical to crates/srx-lint/src/main.rs) --- */

static void print_json_escaped(const char *s) {
    const unsigned char *p = (const unsigned char *)s;
    putchar('"');
    while (*p != 0u) {
        unsigned char c = *p++;
        if (c == '"') { fputs("\\\"", stdout); }
        else if (c == '\\') { fputs("\\\\", stdout); }
        else if (c == '\b') { fputs("\\b", stdout); }
        else if (c == '\f') { fputs("\\f", stdout); }
        else if (c == '\n') { fputs("\\n", stdout); }
        else if (c == '\r') { fputs("\\r", stdout); }
        else if (c == '\t') { fputs("\\t", stdout); }
        else if (c < 0x20u) { printf("\\u%04x", (unsigned)c); }
        else { putchar((int)c); }
    }
    putchar('"');
}

static void emit_json(const diag_list_t *diags) {
    size_t i = 0u;
    if (diags->len == 0u) {
        puts("[]");
        return;
    }
    puts("[");
    for (i = 0u; i < diags->len; ++i) {
        const diag_t *d = &diags->items[i];
        puts("  {");
        fputs("    \"rule_id\": ", stdout);
        print_json_escaped(d->rule_id);
        puts(",");
        fputs("    \"severity\": ", stdout);
        print_json_escaped(d->severity);
        puts(",");
        fputs("    \"rel_path\": ", stdout);
        print_json_escaped(d->rel_path);
        puts(",");
        printf("    \"start\": %llu,\n", (unsigned long long)d->start);
        printf("    \"end\": %llu,\n", (unsigned long long)d->end);
        fputs("    \"excerpt\": ", stdout);
        print_json_escaped(d->excerpt);
        puts(",");
        fputs("    \"message\": ", stdout);
        print_json_escaped(d->message);
        puts(",");
        fputs("    \"suggestion\": ", stdout);
        if (d->suggestion != NULL) {
            print_json_escaped(d->suggestion);
            putchar('\n');
        } else {
            puts("null");
        }
        if (i + 1u < diags->len) {
            puts("  },");
        } else {
            puts("  }");
        }
    }
    puts("]");
}

static void emit_plain(const diag_list_t *diags) {
    size_t i = 0u;
    for (i = 0u; i < diags->len; ++i) {
        const diag_t *d = &diags->items[i];
        printf(
            "%s:%llu:%llu [%s] %s\n",
            d->rel_path,
            (unsigned long long)d->start,
            (unsigned long long)d->end,
            d->rule_id,
            d->message
        );
    }
}

/* --- CLI entry point --- */

static const char *parse_flag(int argc, char **argv, const char *flag) {
    int i = 1;
    while (i < argc) {
        if (strcmp(argv[i], flag) == 0) {
            return (i + 1 < argc) ? argv[i + 1] : NULL;
        }
        i += 1;
    }
    return NULL;
}

int main(int argc, char **argv) {
    int i = 1;
    int json = 0;
    uint8_t errors_only = 0u;
    const char *glossary_path = NULL;
    const char *dict_path = NULL;
    const char *dict_sha_hex = NULL;
    unsigned char expected_sha[32];
    int has_expected_sha = 0;
    glossary_t glossary;
    diag_list_t diags;
    str_list_t seen_files;
    int end_of_flags = 0;

    memset(&glossary, 0, sizeof(glossary));
    memset(&diags, 0, sizeof(diags));
    memset(&seen_files, 0, sizeof(seen_files));

#ifdef _WIN32
    (void)_setmode(_fileno(stdout), _O_BINARY);
#endif

    for (i = 1; i < argc; ++i) {
        if (strcmp(argv[i], "--") == 0) { break; }
        if (strcmp(argv[i], "--help") == 0 || strcmp(argv[i], "-h") == 0) {
            puts("srx-lint - Pure-Rust ASD-STE100 Issue 9 prose linter");
            puts("");
            puts("USAGE:");
            puts("  srx-lint [--json | --sarif] [--errors-only] [--glossary <path>] [--asd-dict-path <path>] [--asd-dict-sha256 <hex>] [--dir <dir>]... [--] [<file>...]");
            puts("  srx-lint [--json | --sarif] [--errors-only] [--glossary <path>] [--asd-dict-path <path>] [--asd-dict-sha256 <hex>] --stdin [--stdin-name <name>]");
            puts("  srx-lint --self-test [--json]");
            puts("  srx-lint --help");
            puts("  srx-lint --version");
            return 0;
        }
    }
    for (i = 1; i < argc; ++i) {
        if (strcmp(argv[i], "--") == 0) { break; }
        if (strcmp(argv[i], "--version") == 0 || strcmp(argv[i], "-V") == 0) {
            printf("srx-lint %s\n", SRX_LINT_VERSION);
            return 0;
        }
    }
    for (i = 1; i < argc; ++i) {
        if (strcmp(argv[i], "--") == 0) { break; }
        if (strcmp(argv[i], "--json") == 0) { json = 1; }
        else if (strcmp(argv[i], "--errors-only") == 0) { errors_only = 1u; }
    }

    glossary_path = parse_flag(argc, argv, "--glossary");
    dict_path = parse_flag(argc, argv, "--asd-dict-path");
    dict_sha_hex = parse_flag(argc, argv, "--asd-dict-sha256");

    if (dict_sha_hex != NULL) {
        if (!decode_hex_32(dict_sha_hex, expected_sha)) {
            fprintf(stderr, "ERROR: --asd-dict-sha256 must be 64 hex characters.\n");
            return 1;
        }
        has_expected_sha = 1;
    }

    if (glossary_path != NULL) {
        size_t glen = 0u;
        char *raw = read_file_all(glossary_path, 0u, &glen);
        if (raw == NULL) {
            fprintf(stderr, "ERROR: failed to read glossary %s\n", glossary_path);
            return 1;
        }
        if (!parse_glossary_toml(raw, glen, &glossary)) {
            free(raw);
            glossary_free(&glossary);
            fprintf(stderr, "ERROR: glossary parse failure\n");
            return 1;
        }
        free(raw);
    }

    if (dict_path != NULL) {
        size_t dlen = 0u;
        char *dbytes = read_file_all(dict_path, MAX_EXTERNAL_DICT_BYTES, &dlen);
        if (dbytes == NULL) {
            glossary_free(&glossary);
            if (dlen > MAX_EXTERNAL_DICT_BYTES) {
                fprintf(stderr, "ERROR: untrusted dictionary path rejected: dictionary exceeds 16 MiB cap\n");
            } else {
                fprintf(stderr, "ERROR: untrusted dictionary path rejected: %s\n", dict_path);
            }
            return 1;
        }
        if (has_expected_sha) {
            unsigned char actual[32];
            sha256_bytes((const unsigned char *)dbytes, dlen, actual);
            if (memcmp(actual, expected_sha, 32u) != 0) {
                free(dbytes);
                glossary_free(&glossary);
                fprintf(stderr, "ERROR: dictionary SHA-256 digest mismatch\n");
                return 1;
            }
        }
        free(dbytes);
    }

    i = 1;
    while (i < argc) {
        if (!end_of_flags && strcmp(argv[i], "--") == 0) {
            end_of_flags = 1;
            i += 1;
            continue;
        }
        if (!end_of_flags
            && (strcmp(argv[i], "--glossary") == 0
                || strcmp(argv[i], "--asd-dict-path") == 0
                || strcmp(argv[i], "--asd-dict-sha256") == 0)) {
            i += 2;
            continue;
        }
        if (!end_of_flags
            && (strcmp(argv[i], "--json") == 0 || strcmp(argv[i], "--errors-only") == 0)) {
            i += 1;
            continue;
        }
        {
            const char *file = argv[i];
            size_t clen = 0u;
            char *content = NULL;
            if (str_list_contains(&seen_files, file)) {
                i += 1;
                continue;
            }
            str_list_push(&seen_files, xstrdup(file));
            content = read_file_all(file, 0u, &clen);
            if (content == NULL) {
                fprintf(stderr, "ERROR: failed to read %s\n", file);
                str_list_free(&seen_files);
                diag_list_free(&diags);
                glossary_free(&glossary);
                return 2;
            }
            lint_buffer(file, content, clen, &glossary, errors_only, &diags);
            free(content);
        }
        i += 1;
    }

    if (diags.len > 1u) {
        qsort(diags.items, diags.len, sizeof(diag_t), diag_cmp);
    }

    if (json) {
        emit_json(&diags);
    } else {
        emit_plain(&diags);
    }

    {
        uint32_t exit_code = sn_ste_exit_code((uint32_t)diags.len);
        str_list_free(&seen_files);
        diag_list_free(&diags);
        glossary_free(&glossary);
        return (int)exit_code;
    }
}
