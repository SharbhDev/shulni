//! Embedded strict ISO `C11 ∩ C23` `fmt`, `fix`, and `fix-plan` CLI handlers (`ADR-0009`).

use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

/// Native `fmt [--check]`, `fix [--dry-run] [--json]`, and `fix-plan [--json]` CLI handlers
/// with `MECH_LET_MUT`, `MECH_UNIT_TYPE`, `FMT_DRIFT`, and `MECH_BUILTIN_USE` planning.
pub(crate) const FIX_AND_FMT_C_SRC: &str = concat!(
    "#define S0_FX_MAX_BYTES (1024u * 1024u)\n",
    "#define S0_FX_MAX_REPAIRS 512u\n",
    "\n",
    "typedef struct {\n",
    "    char *data;\n",
    "    size_t len;\n",
    "    size_t cap;\n",
    "} S0FxBuf;\n",
    "\n",
    "typedef struct {\n",
    "    const char *code;\n",
    "    const char *fix_kind;\n",
    "    const char *action;\n",
    "    const char *msg;\n",
    "    char handle[32];\n",
    "    uint32_t line;\n",
    "    uint32_t col;\n",
    "    int auto_fixable;\n",
    "    int requires_human;\n",
    "    int has_edit;\n",
    "    size_t start_byte;\n",
    "    size_t end_byte;\n",
    "    const char *rep_static;\n",
    "    char *rep_heap;\n",
    "} S0FxRepair;\n",
    "\n",
    "static void s0_fx_buf_free(S0FxBuf *b) { free(b->data); b->data = NULL; b->len = 0u; b->cap = 0u; }\n",
    "\n",
    "static int s0_fx_buf_reserve(S0FxBuf *b, size_t extra) {\n",
    "    if (extra > SIZE_MAX - b->len - 1u) return 0;\n",
    "    if (b->len + extra + 1u <= b->cap) return 1;\n",
    "    size_t nc = b->cap ? b->cap : 256u;\n",
    "    while (nc < b->len + extra + 1u) {\n",
    "        if (nc > SIZE_MAX / 2u) return 0;\n",
    "        nc *= 2u;\n",
    "    }\n",
    "    char *nd = (char *)realloc(b->data, nc);\n",
    "    if (!nd) return 0;\n",
    "    b->data = nd;\n",
    "    b->cap = nc;\n",
    "    return 1;\n",
    "}\n",
    "\n",
    "static int s0_fx_put_mem(S0FxBuf *b, const char *s, size_t n) {\n",
    "    if (!s0_fx_buf_reserve(b, n)) return 0;\n",
    "    if (n > 0u) memcpy(b->data + b->len, s, n);\n",
    "    b->len += n;\n",
    "    b->data[b->len] = '\\0';\n",
    "    return 1;\n",
    "}\n",
    "\n",
    "static int s0_fx_puts(S0FxBuf *b, const char *s) { return s0_fx_put_mem(b, s, strlen(s)); }\n",
    "\n",
    "static int s0_fx_put_u64(S0FxBuf *b, uint64_t v) {\n",
    "    char tmp[32];\n",
    "    size_t n = 0u;\n",
    "    if (v == 0u) return s0_fx_put_mem(b, \"0\", 1u);\n",
    "    while (v > 0u && n < sizeof(tmp)) { tmp[sizeof(tmp) - 1u - n] = (char)('0' + (v % 10u)); v /= 10u; ++n; }\n",
    "    return s0_fx_put_mem(b, tmp + sizeof(tmp) - n, n);\n",
    "}\n",
    "\n",
    "static int s0_fx_put_json_str(S0FxBuf *b, const char *s, size_t n) {\n",
    "    static const char hex[] = \"0123456789abcdef\";\n",
    "    size_t i = 0u;\n",
    "    if (!s0_fx_put_mem(b, \"\\\"\", 1u)) return 0;\n",
    "    for (i = 0u; i < n; ++i) {\n",
    "        unsigned char c = (unsigned char)s[i];\n",
    "        if (c == '\"') { if (!s0_fx_put_mem(b, \"\\\\\\\"\", 2u)) return 0; }\n",
    "        else if (c == '\\\\') { if (!s0_fx_put_mem(b, \"\\\\\\\\\", 2u)) return 0; }\n",
    "        else if (c == '\\n') { if (!s0_fx_put_mem(b, \"\\\\n\", 2u)) return 0; }\n",
    "        else if (c == '\\r') { if (!s0_fx_put_mem(b, \"\\\\r\", 2u)) return 0; }\n",
    "        else if (c == '\\t') { if (!s0_fx_put_mem(b, \"\\\\t\", 2u)) return 0; }\n",
    "        else if (c == '\\b') { if (!s0_fx_put_mem(b, \"\\\\b\", 2u)) return 0; }\n",
    "        else if (c == '\\f') { if (!s0_fx_put_mem(b, \"\\\\f\", 2u)) return 0; }\n",
    "        else if (c < 0x20u) {\n",
    "            char esc[6];\n",
    "            esc[0] = '\\\\'; esc[1] = 'u'; esc[2] = '0'; esc[3] = '0';\n",
    "            esc[4] = hex[(c >> 4) & 0xFu]; esc[5] = hex[c & 0xFu];\n",
    "            if (!s0_fx_put_mem(b, esc, 6u)) return 0;\n",
    "        } else {\n",
    "            char ch = (char)c;\n",
    "            if (!s0_fx_put_mem(b, &ch, 1u)) return 0;\n",
    "        }\n",
    "    }\n",
    "    return s0_fx_put_mem(b, \"\\\"\", 1u);\n",
    "}\n",
    "\n",
    "static int s0_fx_put_scrubbed_json(S0FxBuf *b, const char *s) {\n",
    "    size_t n = s ? strlen(s) : 0u;\n",
    "    if (!s) return s0_fx_put_mem(b, \"\\\"\\\"\", 2u);\n",
    "    if (!s0_scrub_k_inv_12(s, n)) return s0_fx_puts(b, \"\\\"[REDACTED:K-INV-12]\\\"\");\n",
    "    return s0_fx_put_json_str(b, s, n);\n",
    "}\n",
    "\n",
    "static void s0_fx_free_repairs(S0FxRepair *rs, size_t cnt) {\n",
    "    size_t i = 0u;\n",
    "    for (i = 0u; i < cnt; ++i) free(rs[i].rep_heap);\n",
    "}\n",
    "\n",
    "static void s0_fx_sanitize_err_token(const char *raw, char *out, size_t cap) {\n",
    "    size_t len = 0u, oi = 0u, i = 0u;\n",
    "    if (!out || cap == 0u) return;\n",
    "    if (!raw) { out[0] = '\\0'; return; }\n",
    "    len = strlen(raw);\n",
    "    if (!s0_scrub_k_inv_12(raw, len)) {\n",
    "        s0_copy_str(out, cap, \"[REDACTED:K-INV-12]\");\n",
    "        return;\n",
    "    }\n",
    "    oi = s0_strip_view((const unsigned char *)raw, len, out, cap, 0, 0, 1);\n",
    "    for (i = 0u; i < oi; ++i) {\n",
    "        if (out[i] == '\\n' || out[i] == '\\t') out[i] = ' ';\n",
    "    }\n",
    "}\n",
    "\n",
    "static int s0_fx_read_file(const char *path, char **out_buf, size_t *out_len) {\n",
    "    char *buf = NULL;\n",
    "    size_t n = 0u;\n",
    "    if (s0_path_has_bad_chars(path) || !s0_check_path_nofollow(path, 0)) return 3;\n",
    "    buf = (char *)malloc(S0_FX_MAX_BYTES + 1u);\n",
    "    if (!buf) return 3;\n",
    "    if (!s0_read_file_bytes(path, (uint8_t *)buf, S0_FX_MAX_BYTES + 1u, &n)) {\n",
    "        free(buf); return 3;\n",
    "    }\n",
    "    *out_buf = buf;\n",
    "    *out_len = n;\n",
    "    return 0;\n",
    "}\n",
    "\n",
    "static int s0_fx_check_buf(const char *buf, size_t len, int check_sema) {\n",
    "    srx_lex__SrcBuf_t *src = NULL;\n",
    "    srx_lex__TokBuf_t *toks = NULL;\n",
    "    srx_parse__AstBuf_t *ast = NULL;\n",
    "    uint32_t rc = 0u;\n",
    "    src = (srx_lex__SrcBuf_t *)calloc(1u, sizeof(*src));\n",
    "    toks = (srx_lex__TokBuf_t *)calloc(1u, sizeof(*toks));\n",
    "    ast = (srx_parse__AstBuf_t *)calloc(1u, sizeof(*ast));\n",
    "    if (!src || !toks || !ast) { free(src); free(toks); free(ast); return 1; }\n",
    "    if (len >= sizeof(src->bytes)) { free(src); free(toks); free(ast); return 1; }\n",
    "    if (len > 0u) memcpy(src->bytes, buf, len);\n",
    "    src->len = (uint32_t)len;\n",
    "    rc = sn_lex__lex_all(src, toks);\n",
    "    if (rc == 0u) rc = sn_parse__parse_module(toks, ast);\n",
    "    if (check_sema && rc == 0u) rc = sn_check__check_module(ast);\n",
    "    free(src); free(toks); free(ast);\n",
    "    return rc == 0u ? 0 : 1;\n",
    "}\n",
    "\n",
    "static int s0_fx_is_ident_start(unsigned char c) {\n",
    "    return (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z') || c == '_';\n",
    "}\n",
    "\n",
    "static int s0_fx_is_builtin_use_sym(const char *sym, size_t n) {\n",
    "    static const char *const syms[] = {\n",
    "        \"Io\", \"Timer\", \"Task\", \"Alloc\", \"BlockFfi\", \"PqcKem\", \"PqcSign\", \"Entropy\",\n",
    "        \"U8\", \"U16\", \"U32\", \"U64\", \"I8\", \"I16\", \"I32\", \"I64\", \"Bool\", \"Unit\",\n",
    "        \"Handle\", \"Option\", \"Result\", \"Secret\", \"SlabPool\", \"Arena\"\n",
    "    };\n",
    "    size_t i = 0u;\n",
    "    for (i = 0u; i < sizeof(syms) / sizeof(syms[0]); ++i) {\n",
    "        if (strlen(syms[i]) == n && memcmp(syms[i], sym, n) == 0) return 1;\n",
    "    }\n",
    "    return 0;\n",
    "}\n",
    "\n",
    "static void s0_fx_push_repair(S0FxRepair *rs, size_t *cnt, const char *code, const char *kind,\n",
    "    const char *action, const char *msg, const char *handle, uint32_t line, uint32_t col,\n",
    "    int auto_fix, int req_human, int has_edit, size_t st, size_t en, const char *rep_s, char *rep_h) {\n",
    "    if (*cnt >= S0_FX_MAX_REPAIRS) { free(rep_h); return; }\n",
    "    S0FxRepair *r = &rs[(*cnt)++];\n",
    "    memset(r, 0, sizeof(*r));\n",
    "    r->code = code; r->fix_kind = kind; r->action = action; r->msg = msg;\n",
    "    s0_copy_str(r->handle, sizeof(r->handle), handle);\n",
    "    r->line = line; r->col = col; r->auto_fixable = auto_fix; r->requires_human = req_human;\n",
    "    r->has_edit = has_edit; r->start_byte = st; r->end_byte = en;\n",
    "    r->rep_static = rep_s; r->rep_heap = rep_h;\n",
    "}\n",
    "\n",
    "static void s0_fx_scan_mech_repairs(const char *src, size_t len, S0FxRepair *rs, size_t *cnt) {\n",
    "    size_t i = 0u;\n",
    "    while (i < len && *cnt < S0_FX_MAX_REPAIRS) {\n",
    "        size_t next = s0_skip_comment_or_str(src, len, i);\n",
    "        if (next != i) { i = next; continue; }\n",
    "        if (i + 3u <= len && memcmp(src + i, \"let\", 3u) == 0 &&\n",
    "            (i == 0u || !s0_is_ident_char((unsigned char)src[i - 1u])) &&\n",
    "            i + 3u < len && (src[i + 3u] == ' ' || src[i + 3u] == '\\t')) {\n",
    "            size_t j = i + 3u;\n",
    "            while (j < len && (src[j] == ' ' || src[j] == '\\t')) ++j;\n",
    "            if (j + 3u < len && memcmp(src + j, \"mut\", 3u) == 0 &&\n",
    "                (src[j + 3u] == ' ' || src[j + 3u] == '\\t')) {\n",
    "                size_t k = j + 3u;\n",
    "                while (k < len && (src[k] == ' ' || src[k] == '\\t')) ++k;\n",
    "                if (k < len && s0_fx_is_ident_start((unsigned char)src[k])) {\n",
    "                    s0_fx_push_repair(rs, cnt, \"MECH_LET_MUT\", \"mechanical\", \"remove_mut_keyword\",\n",
    "                        \"Remove 'mut' from let binding (bindings are mutable by default).\",\n",
    "                        \"@file\", s0_count_lines_to(src, i), s0_w_col_at(src, i),\n",
    "                        1, 0, 1, i, k, \"let \", NULL);\n",
    "                    i = k; continue;\n",
    "                }\n",
    "            }\n",
    "        }\n",
    "        if (i + 2u <= len && src[i] == '-' && src[i + 1u] == '>') {\n",
    "            size_t j = i + 2u;\n",
    "            while (j < len && (src[j] == ' ' || src[j] == '\\t')) ++j;\n",
    "            if (j + 2u <= len && src[j] == '(' && src[j + 1u] == ')') {\n",
    "                s0_fx_push_repair(rs, cnt, \"MECH_UNIT_TYPE\", \"mechanical\", \"replace_unit_type\",\n",
    "                    \"Replace '-> ()' return type with '-> Unit'.\",\n",
    "                    \"@file\", s0_count_lines_to(src, i), s0_w_col_at(src, i),\n",
    "                    1, 0, 1, i, j + 2u, \"-> Unit\", NULL);\n",
    "                i = j + 2u; continue;\n",
    "            }\n",
    "        }\n",
    "        ++i;\n",
    "    }\n",
    "}\n",
    "\n",
    "static void s0_fx_scan_builtin_uses(const char *src, size_t len, S0FxRepair *rs, size_t *cnt) {\n",
    "    size_t pos = 0u;\n",
    "    while (pos < len && *cnt < S0_FX_MAX_REPAIRS) {\n",
    "        size_t ls = pos, le = pos, p = 0u, ps = 0u, pe = 0u, last = 0u;\n",
    "        while (le < len && src[le] != '\\n') ++le;\n",
    "        p = ls;\n",
    "        while (p < le && (src[p] == ' ' || src[p] == '\\t')) ++p;\n",
    "        if (s0_tok_eq_kw(src, le, p, \"use\", 3u)) {\n",
    "            p += 3u;\n",
    "            if (p < le && (src[p] == ' ' || src[p] == '\\t')) {\n",
    "                while (p < le && (src[p] == ' ' || src[p] == '\\t')) ++p;\n",
    "                ps = p;\n",
    "                while (p < le && (s0_is_ident_char((unsigned char)src[p]) || src[p] == ':')) ++p;\n",
    "                pe = p;\n",
    "                while (p < le && (src[p] == ' ' || src[p] == '\\t' || src[p] == ';' || src[p] == '\\r')) ++p;\n",
    "                if (p == le && ((pe - ps > 9u && memcmp(src + ps, \"sn_base::\", 9u) == 0) ||\n",
    "                    (pe - ps > 8u && memcmp(src + ps, \"sn_sys::\", 8u) == 0))) {\n",
    "                    size_t q = pe;\n",
    "                    while (q > ps && src[q - 1u] != ':') --q;\n",
    "                    last = q;\n",
    "                    if (pe > last && s0_fx_is_builtin_use_sym(src + last, pe - last)) {\n",
    "                        size_t del_end = (le < len && src[le] == '\\n') ? (le + 1u) : le;\n",
    "                        s0_fx_push_repair(rs, cnt, \"MECH_BUILTIN_USE\", \"mechanical\", \"remove_builtin_use\",\n",
    "                            \"Remove redundant 'use' import of built-in symbol.\",\n",
    "                            \"@file\", s0_count_lines_to(src, ls), s0_w_col_at(src, ps),\n",
    "                            1, 0, 1, ls, del_end, \"\", NULL);\n",
    "                    }\n",
    "                }\n",
    "            }\n",
    "        }\n",
    "        pos = (le < len) ? (le + 1u) : len;\n",
    "    }\n",
    "}\n",
    "\n",
    "static int s0_fx_build_plan(const char *src, size_t len, S0FxRepair *rs, size_t *out_cnt) {\n",
    "    size_t cnt = 0u;\n",
    "    *out_cnt = 0u;\n",
    "    if (s0_fx_check_buf(src, len, 0) != 0) {\n",
    "        s0_fx_scan_mech_repairs(src, len, rs, &cnt);\n",
    "        s0_fx_push_repair(rs, &cnt, \"PARSE_ERR\", \"manual_review\", \"manual_review\",\n",
    "            \"Parse failed; review syntax diagnostics.\",\n",
    "            \"@fn:0\", 1u, 1u, 0, 1, 0, 0u, 0u, NULL, NULL);\n",
    "        *out_cnt = cnt;\n",
    "        return 1;\n",
    "    }\n",
    "    {\n",
    "        char *fbuf = NULL;\n",
    "        size_t flen = 0u;\n",
    "        int changed = 0;\n",
    "        if (!s0_w_format_text_alloc(src, len, &fbuf, &flen, &changed)) { free(fbuf); return -1; }\n",
    "        (void)flen;\n",
    "        if (changed) {\n",
    "            s0_fx_push_repair(rs, &cnt, \"FMT_DRIFT\", \"mechanical\", \"run_fmt\",\n",
    "                \"Run srx-sn fmt to restore canonical formatting.\",\n",
    "                \"@file\", 1u, 1u, 1, 0, 1, 0u, len, NULL, fbuf);\n",
    "        } else {\n",
    "            free(fbuf);\n",
    "        }\n",
    "    }\n",
    "    s0_fx_scan_builtin_uses(src, len, rs, &cnt);\n",
    "    if (s0_fx_check_buf(src, len, 1) != 0) {\n",
    "        s0_fx_push_repair(rs, &cnt, \"CHECK_ERR\", \"manual_review\", \"manual_review\",\n",
    "            \"Semantic check failed; review diagnostics.\",\n",
    "            \"@file\", 1u, 1u, 0, 1, 0, 0u, 0u, NULL, NULL);\n",
    "    }\n",
    "    *out_cnt = cnt;\n",
    "    return 0;\n",
    "}\n",
    "\n",
    "static int s0_fx_apply_edits_rev(const char *src, size_t len, const S0FxRepair *rs, size_t cnt,\n",
    "    S0FxBuf *out, size_t *applied, size_t *skipped) {\n",
    "    size_t i = 0u, prev_end = 0u, app = 0u, sk = 0u;\n",
    "    S0FxBuf tmp;\n",
    "    memset(&tmp, 0, sizeof(tmp));\n",
    "    if (!s0_fx_put_mem(&tmp, src, len)) return 0;\n",
    "    for (i = 0u; i < cnt; ++i) {\n",
    "        if (!rs[i].auto_fixable || !rs[i].has_edit) { ++sk; continue; }\n",
    "        if (rs[i].start_byte < prev_end || rs[i].end_byte > len || rs[i].start_byte > rs[i].end_byte) {\n",
    "            s0_fx_buf_free(&tmp); return 0;\n",
    "        }\n",
    "        prev_end = rs[i].end_byte;\n",
    "    }\n",
    "    for (i = cnt; i > 0u; --i) {\n",
    "        const S0FxRepair *r = &rs[i - 1u];\n",
    "        const char *rep = r->rep_heap ? r->rep_heap : (r->rep_static ? r->rep_static : \"\");\n",
    "        size_t rlen = strlen(rep);\n",
    "        S0FxBuf next;\n",
    "        if (!r->auto_fixable || !r->has_edit) continue;\n",
    "        memset(&next, 0, sizeof(next));\n",
    "        if (!s0_fx_put_mem(&next, tmp.data, r->start_byte) ||\n",
    "            !s0_fx_put_mem(&next, rep, rlen) ||\n",
    "            !s0_fx_put_mem(&next, tmp.data + r->end_byte, tmp.len - r->end_byte)) {\n",
    "            s0_fx_buf_free(&next); s0_fx_buf_free(&tmp); return 0;\n",
    "        }\n",
    "        s0_fx_buf_free(&tmp);\n",
    "        tmp = next;\n",
    "        ++app;\n",
    "    }\n",
    "    *out = tmp; *applied = app; *skipped = sk;\n",
    "    return 1;\n",
    "}\n",
    "\n",
    "static int s0_cmd_fmt(int argc, char **argv) {\n",
    "    int check_only = 0, i = 0, n_paths = 0;\n",
    "    char safe_tok[128];\n",
    "    for (i = 2; i < argc; ++i) {\n",
    "        if (strcmp(argv[i], \"--check\") == 0) {\n",
    "            if (check_only) { fputs(\"error: duplicate fmt --check flag\\n\", stderr); return 3; }\n",
    "            check_only = 1;\n",
    "        } else if (argv[i][0] == '-') {\n",
    "            s0_fx_sanitize_err_token(argv[i], safe_tok, sizeof(safe_tok));\n",
    "            fprintf(stderr, \"error: unknown fmt argument '%s'\\n\", safe_tok); return 3;\n",
    "        } else {\n",
    "            ++n_paths;\n",
    "        }\n",
    "    }\n",
    "    if (n_paths == 0) { fputs(\"error: fmt requires at least one .sn path\\n\", stderr); return 3; }\n",
    "    for (i = 2; i < argc; ++i) {\n",
    "        char *src = NULL, *fbuf = NULL;\n",
    "        size_t len = 0u, flen = 0u;\n",
    "        int changed = 0, wrc = 0;\n",
    "        if (strcmp(argv[i], \"--check\") == 0) continue;\n",
    "        if (s0_fx_read_file(argv[i], &src, &len) != 0) {\n",
    "            s0_fx_sanitize_err_token(argv[i], safe_tok, sizeof(safe_tok));\n",
    "            fprintf(stderr, \"error: failed reading '%s'\\n\", safe_tok); return 3;\n",
    "        }\n",
    "        if (s0_fx_check_buf(src, len, 0) != 0) {\n",
    "            s0_fx_sanitize_err_token(argv[i], safe_tok, sizeof(safe_tok));\n",
    "            fprintf(stderr, \"%s:1:1: [PARSE_ERR] Parse failed.\\n\", safe_tok);\n",
    "            free(src); return 1;\n",
    "        }\n",
    "        if (!s0_w_format_text_alloc(src, len, &fbuf, &flen, &changed)) {\n",
    "            s0_fx_sanitize_err_token(argv[i], safe_tok, sizeof(safe_tok));\n",
    "            fprintf(stderr, \"error: failed formatting '%s'\\n\", safe_tok);\n",
    "            free(src); free(fbuf); return 3;\n",
    "        }\n",
    "        if (check_only) {\n",
    "            if (changed) {\n",
    "                s0_fx_sanitize_err_token(argv[i], safe_tok, sizeof(safe_tok));\n",
    "                fprintf(stderr, \"Unformatted file: %s\\n\", safe_tok);\n",
    "                free(src); free(fbuf); return 1;\n",
    "            }\n",
    "        } else if (changed) {\n",
    "            if (!s0_check_path_nofollow(argv[i], 0)) {\n",
    "                s0_fx_sanitize_err_token(argv[i], safe_tok, sizeof(safe_tok));\n",
    "                fprintf(stderr, \"error: failed writing '%s'\\n\", safe_tok);\n",
    "                free(src); free(fbuf); return 3;\n",
    "            }\n",
    "            wrc = s0_write_file(argv[i], (const uint8_t *)fbuf, flen);\n",
    "            if (wrc != 0) {\n",
    "                s0_fx_sanitize_err_token(argv[i], safe_tok, sizeof(safe_tok));\n",
    "                fprintf(stderr, \"error: failed writing '%s'\\n\", safe_tok);\n",
    "                free(src); free(fbuf); return 3;\n",
    "            }\n",
    "        }\n",
    "        free(src); free(fbuf);\n",
    "    }\n",
    "    return 0;\n",
    "}\n",
    "\n",
    "static int s0_cmd_fix_plan(int argc, char **argv) {\n",
    "    int json = 0, json_ok = 1, i = 0;\n",
    "    const char *path = NULL;\n",
    "    char *src = NULL;\n",
    "    char safe_tok[128];\n",
    "    size_t len = 0u, cnt = 0u, auto_cnt = 0u, human_cnt = 0u;\n",
    "    S0FxRepair *rs = NULL;\n",
    "    S0FxBuf out;\n",
    "    for (i = 2; i < argc; ++i) {\n",
    "        if (strcmp(argv[i], \"--json\") == 0) {\n",
    "            if (json) { fputs(\"error: duplicate fix-plan --json flag\\n\", stderr); return 3; }\n",
    "            json = 1;\n",
    "        } else if (argv[i][0] == '-') {\n",
    "            s0_fx_sanitize_err_token(argv[i], safe_tok, sizeof(safe_tok));\n",
    "            fprintf(stderr, \"error: unknown fix-plan argument '%s'\\n\", safe_tok); return 3;\n",
    "        } else if (path) {\n",
    "            fputs(\"error: fix-plan accepts exactly one .sn path\\n\", stderr); return 3;\n",
    "        } else {\n",
    "            path = argv[i];\n",
    "        }\n",
    "    }\n",
    "    if (!path) { fputs(\"error: fix-plan requires one .sn path\\n\", stderr); return 3; }\n",
    "    if (s0_fx_read_file(path, &src, &len) != 0) {\n",
    "        s0_fx_sanitize_err_token(path, safe_tok, sizeof(safe_tok));\n",
    "        fprintf(stderr, \"error: failed reading '%s'\\n\", safe_tok); return 3;\n",
    "    }\n",
    "    rs = (S0FxRepair *)calloc(S0_FX_MAX_REPAIRS, sizeof(*rs));\n",
    "    if (!rs) { free(src); return 3; }\n",
    "    if (s0_fx_build_plan(src, len, rs, &cnt) < 0) { free(rs); free(src); return 3; }\n",
    "    for (i = 0; (size_t)i < cnt; ++i) {\n",
    "        if (rs[i].auto_fixable) ++auto_cnt;\n",
    "        if (rs[i].requires_human) ++human_cnt;\n",
    "    }\n",
    "    memset(&out, 0, sizeof(out));\n",
    "    if (!s0_fx_puts(&out, \"{\\\"schema_version\\\":1,\\\"abi_version\\\":1,\\\"file\\\":\") ||\n",
    "        !s0_fx_put_scrubbed_json(&out, path) ||\n",
    "        !s0_fx_puts(&out, \",\\\"status\\\":\\\"\") ||\n",
    "        !s0_fx_puts(&out, cnt == 0u ? \"clean\" : \"needs_repair\") ||\n",
    "        !s0_fx_puts(&out, \"\\\",\\\"auto_fixable_count\\\":\") || !s0_fx_put_u64(&out, auto_cnt) ||\n",
    "        !s0_fx_puts(&out, \",\\\"human_approval_count\\\":\") || !s0_fx_put_u64(&out, human_cnt) ||\n",
    "        !s0_fx_puts(&out, \",\\\"repairs\\\":[\")) {\n",
    "        s0_fx_buf_free(&out); s0_fx_free_repairs(rs, cnt); free(rs); free(src); return 3;\n",
    "    }\n",
    "    for (i = 0; (size_t)i < cnt; ++i) {\n",
    "        const S0FxRepair *r = &rs[i];\n",
    "        if (i > 0 && !s0_fx_put_mem(&out, \",\", 1u)) { json_ok = 0; break; }\n",
    "        if (!s0_fx_puts(&out, \"{\\\"code\\\":\") || !s0_fx_put_scrubbed_json(&out, r->code) ||\n",
    "            !s0_fx_puts(&out, \",\\\"line\\\":\") || !s0_fx_put_u64(&out, r->line) ||\n",
    "            !s0_fx_puts(&out, \",\\\"col\\\":\") || !s0_fx_put_u64(&out, r->col) ||\n",
    "            !s0_fx_puts(&out, \",\\\"fn\\\":\\\"\\\",\\\"handle\\\":\") || !s0_fx_put_scrubbed_json(&out, r->handle) ||\n",
    "            !s0_fx_puts(&out, \",\\\"fix_kind\\\":\") || !s0_fx_put_scrubbed_json(&out, r->fix_kind) ||\n",
    "            !s0_fx_puts(&out, \",\\\"action\\\":\") || !s0_fx_put_scrubbed_json(&out, r->action) ||\n",
    "            !s0_fx_puts(&out, \",\\\"auto_fixable\\\":\") || !s0_fx_puts(&out, r->auto_fixable ? \"true\" : \"false\") ||\n",
    "            !s0_fx_puts(&out, \",\\\"requires_human_approval\\\":\") || !s0_fx_puts(&out, r->requires_human ? \"true\" : \"false\") ||\n",
    "            !s0_fx_puts(&out, \",\\\"msg\\\":\") || !s0_fx_put_scrubbed_json(&out, r->msg) ||\n",
    "            !s0_fx_puts(&out, \",\\\"edits\\\":[\")) { json_ok = 0; break; }\n",
    "        if (r->has_edit) {\n",
    "            const char *rep = r->rep_heap ? r->rep_heap : (r->rep_static ? r->rep_static : \"\");\n",
    "            if (!s0_fx_puts(&out, \"{\\\"start_byte\\\":\") || !s0_fx_put_u64(&out, r->start_byte) ||\n",
    "                !s0_fx_puts(&out, \",\\\"end_byte\\\":\") || !s0_fx_put_u64(&out, r->end_byte) ||\n",
    "                !s0_fx_puts(&out, \",\\\"replacement\\\":\") || !s0_fx_put_scrubbed_json(&out, rep) ||\n",
    "                !s0_fx_puts(&out, \",\\\"applicability\\\":\\\"machine_applicable\\\"}\")) { json_ok = 0; break; }\n",
    "        }\n",
    "        if (!s0_fx_puts(&out, \"]}\")) { json_ok = 0; break; }\n",
    "    }\n",
    "    if (!json_ok || !s0_fx_puts(&out, \"]}\\n\")) {\n",
    "        s0_fx_buf_free(&out); s0_fx_free_repairs(rs, cnt); free(rs); free(src); return 3;\n",
    "    }\n",
    "    fwrite(out.data, 1u, out.len, stdout);\n",
    "    fflush(stdout);\n",
    "    s0_fx_buf_free(&out); s0_fx_free_repairs(rs, cnt); free(rs); free(src);\n",
    "    return 0;\n",
    "}\n",
    "\n",
    "static int s0_cmd_fix(int argc, char **argv) {\n",
    "    int dry_run = 0, json = 0, i = 0, n_paths = 0;\n",
    "    char safe_tok[128];\n",
    "    for (i = 2; i < argc; ++i) {\n",
    "        if (strcmp(argv[i], \"--dry-run\") == 0) {\n",
    "            if (dry_run) { fputs(\"error: duplicate fix --dry-run flag\\n\", stderr); return 3; }\n",
    "            dry_run = 1;\n",
    "        } else if (strcmp(argv[i], \"--json\") == 0) {\n",
    "            if (json) { fputs(\"error: duplicate fix --json flag\\n\", stderr); return 3; }\n",
    "            json = 1;\n",
    "        } else if (argv[i][0] == '-') {\n",
    "            s0_fx_sanitize_err_token(argv[i], safe_tok, sizeof(safe_tok));\n",
    "            fprintf(stderr, \"error: unknown fix argument '%s'\\n\", safe_tok); return 3;\n",
    "        } else {\n",
    "            ++n_paths;\n",
    "        }\n",
    "    }\n",
    "    if (n_paths == 0) { fputs(\"error: fix requires at least one .sn path\\n\", stderr); return 3; }\n",
    "    for (i = 2; i < argc; ++i) {\n",
    "        char *src = NULL;\n",
    "        size_t len = 0u, cnt = 0u, app = 0u, sk = 0u;\n",
    "        S0FxRepair *rs = NULL;\n",
    "        S0FxBuf updated, line;\n",
    "        int changed = 0, has_fmt = 0;\n",
    "        size_t k = 0u;\n",
    "        if (strcmp(argv[i], \"--dry-run\") == 0 || strcmp(argv[i], \"--json\") == 0) continue;\n",
    "        if (s0_fx_read_file(argv[i], &src, &len) != 0) {\n",
    "            s0_fx_sanitize_err_token(argv[i], safe_tok, sizeof(safe_tok));\n",
    "            fprintf(stderr, \"error: failed reading '%s'\\n\", safe_tok); return 3;\n",
    "        }\n",
    "        rs = (S0FxRepair *)calloc(S0_FX_MAX_REPAIRS, sizeof(*rs));\n",
    "        if (!rs) { free(src); return 3; }\n",
    "        if (s0_fx_build_plan(src, len, rs, &cnt) < 0) { free(rs); free(src); return 3; }\n",
    "        memset(&updated, 0, sizeof(updated));\n",
    "        for (k = 0u; k < cnt; ++k) if (strcmp(rs[k].code, \"FMT_DRIFT\") == 0 && rs[k].rep_heap) { has_fmt = 1; break; }\n",
    "        if (has_fmt) {\n",
    "            S0FxRepair *rs2 = (S0FxRepair *)calloc(S0_FX_MAX_REPAIRS, sizeof(*rs2));\n",
    "            size_t cnt2 = 0u, app2 = 0u, sk2 = 0u;\n",
    "            const char *fmt_s = rs[k].rep_heap;\n",
    "            size_t fmt_l = strlen(fmt_s);\n",
    "            if (!rs2 || s0_fx_build_plan(fmt_s, fmt_l, rs2, &cnt2) < 0 ||\n",
    "                !s0_fx_apply_edits_rev(fmt_s, fmt_l, rs2, cnt2, &updated, &app2, &sk2)) {\n",
    "                if (rs2) { s0_fx_free_repairs(rs2, cnt2); free(rs2); }\n",
    "                s0_fx_free_repairs(rs, cnt); free(rs); free(src); return 1;\n",
    "            }\n",
    "            app = 1u + app2; sk = sk2;\n",
    "            s0_fx_free_repairs(rs2, cnt2); free(rs2);\n",
    "        } else if (!s0_fx_apply_edits_rev(src, len, rs, cnt, &updated, &app, &sk)) {\n",
    "            s0_fx_free_repairs(rs, cnt); free(rs); free(src); return 1;\n",
    "        }\n",
    "        changed = (updated.len != len || (len > 0u && memcmp(updated.data, src, len) != 0));\n",
    "        if (changed && !dry_run && (!s0_check_path_nofollow(argv[i], 0) ||\n",
    "            s0_write_file(argv[i], (const uint8_t *)updated.data, updated.len) != 0)) {\n",
    "            s0_fx_sanitize_err_token(argv[i], safe_tok, sizeof(safe_tok));\n",
    "            fprintf(stderr, \"error: failed writing '%s'\\n\", safe_tok);\n",
    "            s0_fx_buf_free(&updated); s0_fx_free_repairs(rs, cnt); free(rs); free(src); return 3;\n",
    "        }\n",
    "        if (json) {\n",
    "            memset(&line, 0, sizeof(line));\n",
    "            if (s0_fx_puts(&line, \"{\\\"file\\\":\") && s0_fx_put_scrubbed_json(&line, argv[i]) &&\n",
    "                s0_fx_puts(&line, \",\\\"applied\\\":\") && s0_fx_put_u64(&line, app) &&\n",
    "                s0_fx_puts(&line, \",\\\"skipped\\\":\") && s0_fx_put_u64(&line, sk) &&\n",
    "                s0_fx_puts(&line, \",\\\"changed\\\":\") && s0_fx_puts(&line, changed ? \"true\" : \"false\") &&\n",
    "                s0_fx_puts(&line, \",\\\"dry_run\\\":\") && s0_fx_puts(&line, dry_run ? \"true\" : \"false\") &&\n",
    "                s0_fx_puts(&line, \"}\\n\")) {\n",
    "                fwrite(line.data, 1u, line.len, stdout); fflush(stdout);\n",
    "            }\n",
    "            s0_fx_buf_free(&line);\n",
    "        } else if (changed) {\n",
    "            s0_fx_sanitize_err_token(argv[i], safe_tok, sizeof(safe_tok));\n",
    "            fprintf(stderr, \"%s %llu mechanical fix(es) to %s (%llu skipped).\\n\",\n",
    "                dry_run ? \"Would apply\" : \"Applied\", (unsigned long long)app, safe_tok, (unsigned long long)sk);\n",
    "        }\n",
    "        s0_fx_buf_free(&updated); s0_fx_free_repairs(rs, cnt); free(rs); free(src);\n",
    "    }\n",
    "    return 0;\n",
    "}\n",
    "\n",
);

pub(crate) fn smoke_test_native_fix(bin_path: &Path) -> Result<(), String> {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp = std::env::temp_dir().join(format!(
        "sn-xtask-native-fix-smoke-{}-{nanos}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&tmp);
    crate::ensure_safe_dir_nofollow(&tmp)?;
    let res = (|| -> Result<(), String> {
        let dirty = tmp.join("dirty.sn");
        crate::write_atomic_nofollow(&dirty, b"pub fn one() -> U32 ! {} { 1 }")?;
        let dirty_s = dirty.to_string_lossy().into_owned();

        let chk = Command::new(bin_path)
            .args(["fmt", "--check", &dirty_s])
            .output()
            .map_err(|e| format!("Failed spawning fmt --check: {e}"))?;
        if chk.status.code() != Some(1) {
            return Err(format!(
                "fmt --check exited {:?}, expected 1",
                chk.status.code()
            ));
        }
        let plan = Command::new(bin_path)
            .args(["fix-plan", "--json", &dirty_s])
            .output()
            .map_err(|e| format!("Failed spawning fix-plan: {e}"))?;
        let plan_s = String::from_utf8_lossy(&plan.stdout);
        if plan.status.code() != Some(0)
            || !plan_s.contains("\"schema_version\":1")
            || !plan_s.contains("\"code\":\"FMT_DRIFT\"")
            || !plan_s.contains("\"auto_fixable_count\":1")
        {
            return Err(format!(
                "fix-plan dirty unexpected ({:?}): {plan_s}",
                plan.status.code()
            ));
        }
        let dry = Command::new(bin_path)
            .args(["fix", "--dry-run", "--json", &dirty_s])
            .output()
            .map_err(|e| format!("Failed spawning fix --dry-run: {e}"))?;
        let dry_s = String::from_utf8_lossy(&dry.stdout);
        if dry.status.code() != Some(0)
            || !dry_s.contains("\"changed\":true")
            || !dry_s.contains("\"dry_run\":true")
        {
            return Err(format!("fix --dry-run unexpected: {dry_s}"));
        }
        let fx = Command::new(bin_path)
            .args(["fix", "--json", &dirty_s])
            .output()
            .map_err(|e| format!("Failed spawning fix: {e}"))?;
        let fx_s = String::from_utf8_lossy(&fx.stdout);
        if fx.status.code() != Some(0)
            || !fx_s.contains("\"applied\":1")
            || !fx_s.contains("\"dry_run\":false")
        {
            return Err(format!("fix unexpected: {fx_s}"));
        }
        let chk2 = Command::new(bin_path)
            .args(["fmt", "--check", &dirty_s])
            .output()
            .map_err(|e| format!("Failed spawning fmt --check after fix: {e}"))?;
        if chk2.status.code() != Some(0) {
            return Err(format!(
                "fmt --check after fix exited {:?}",
                chk2.status.code()
            ));
        }

        let mech = tmp.join("mech.sn");
        crate::write_atomic_nofollow(
            &mech,
            b"pub fn f() -> () ! {} {\n    let mut x: U32 = 1\n    x\n}\n",
        )?;
        let mech_s = mech.to_string_lossy().into_owned();
        let mplan = Command::new(bin_path)
            .args(["fix-plan", "--json", &mech_s])
            .output()
            .map_err(|e| format!("Failed spawning fix-plan mech: {e}"))?;
        let mplan_s = String::from_utf8_lossy(&mplan.stdout);
        if !mplan_s.contains("MECH_UNIT_TYPE") || !mplan_s.contains("MECH_LET_MUT") {
            return Err(format!("fix-plan mech missing codes: {mplan_s}"));
        }
        let mfix = Command::new(bin_path)
            .args(["fix", "--json", &mech_s])
            .output()
            .map_err(|e| format!("Failed spawning fix mech: {e}"))?;
        if mfix.status.code() != Some(0) {
            return Err(format!("fix mech exited {:?}", mfix.status.code()));
        }
        let after = fs::read_to_string(&mech).map_err(|e| e.to_string())?;
        if !after.contains("-> Unit") || after.contains("let mut") {
            return Err(format!("fix mech output unexpected: {after}"));
        }
        let bad = Command::new(bin_path)
            .args(["fix-plan", &dirty_s, &mech_s])
            .output()
            .map_err(|e| format!("Failed spawning fix-plan multi: {e}"))?;
        if bad.status.code() != Some(3) {
            return Err(format!(
                "fix-plan two paths exited {:?}, expected 3",
                bad.status.code()
            ));
        }
        let dirty_flag = "--\x1b[31m\u{202E}SRX-PQC-SK1:fix_canary";
        let bad_flag = Command::new(bin_path)
            .args(["fmt", dirty_flag, &dirty_s])
            .output()
            .map_err(|e| format!("Failed spawning fmt dirty flag: {e}"))?;
        let bad_err = String::from_utf8_lossy(&bad_flag.stderr);
        if bad_flag.status.code() != Some(3)
            || !bad_err.contains("[REDACTED:K-INV-12]")
            || bad_err.contains('\x1b')
            || bad_err.contains('\u{202E}')
            || bad_err.contains("fix_canary")
        {
            return Err(format!(
                "fmt dirty flag unexpected ({:?}): {bad_err:?}",
                bad_flag.status.code()
            ));
        }
        // #417: deeply nested indentation must expand dynamically without dropping trailing source.
        let nested_src = format!(
            "pub fn nested() -> U32 ! {{}} {{{} 1{} }}\npub fn tail() -> U32 ! {{}} {{ 5 }}\n",
            " if true {".repeat(8),
            " } else { 0 }".repeat(8)
        );
        let n_fmt = tmp.join("nested_fmt.sn");
        let n_fix = tmp.join("nested_fix.sn");
        crate::write_atomic_nofollow(&n_fmt, nested_src.as_bytes())?;
        crate::write_atomic_nofollow(&n_fix, nested_src.as_bytes())?;
        let n_fmt_s = n_fmt.to_string_lossy().into_owned();
        let n_fix_s = n_fix.to_string_lossy().into_owned();
        for (cmd_args, path, label) in [
            (vec!["fmt", &n_fmt_s], &n_fmt, "fmt"),
            (vec!["fix", "--json", &n_fix_s], &n_fix, "fix"),
        ] {
            let p_s = path.to_string_lossy().into_owned();
            let pre = Command::new(bin_path)
                .args(["check", &p_s])
                .output()
                .map_err(|e| format!("Failed spawning pre-check {label}: {e}"))?;
            if pre.status.code() != Some(0) {
                return Err(format!("nested pre-check {label} exited {:?}", pre.status.code()));
            }
            let run = Command::new(bin_path)
                .args(&cmd_args)
                .output()
                .map_err(|e| format!("Failed spawning nested {label}: {e}"))?;
            if run.status.code() != Some(0) {
                return Err(format!("nested {label} exited {:?}", run.status.code()));
            }
            let body = fs::read_to_string(path).map_err(|e| e.to_string())?;
            if !body.contains("pub fn tail") {
                return Err(format!("nested {label} dropped tail:\n{body}"));
            }
            let post = Command::new(bin_path)
                .args(["check", &p_s])
                .output()
                .map_err(|e| format!("Failed spawning post-check {label}: {e}"))?;
            if post.status.code() != Some(0) {
                return Err(format!("nested post-check {label} exited {:?}:\n{body}", post.status.code()));
            }
            let idem = Command::new(bin_path)
                .args(["fmt", "--check", &p_s])
                .output()
                .map_err(|e| format!("Failed spawning fmt --check {label}: {e}"))?;
            if idem.status.code() != Some(0) {
                return Err(format!("nested fmt --check {label} exited {:?}:\n{body}", idem.status.code()));
            }
        }
        // #418: closing/opening braces inside line comments must stay untouched.
        let cmt_src = "pub fn one() -> U32 ! {} {\n    // closing } is just a comment\n    1\n}\npub fn two() -> U32 ! {} { // open }\n    2\n}\n";
        let cmt = tmp.join("comment_brace.sn");
        crate::write_atomic_nofollow(&cmt, cmt_src.as_bytes())?;
        let cmt_s = cmt.to_string_lossy().into_owned();
        for args in [
            vec!["check", &cmt_s],
            vec!["fmt", &cmt_s],
            vec!["check", &cmt_s],
            vec!["fmt", "--check", &cmt_s],
        ] {
            let out = Command::new(bin_path)
                .args(&args)
                .output()
                .map_err(|e| format!("Failed spawning {args:?}: {e}"))?;
            if out.status.code() != Some(0) {
                return Err(format!(
                    "comment brace {args:?} exited {:?}",
                    out.status.code()
                ));
            }
        }
        let cmt_after = fs::read_to_string(&cmt).map_err(|e| e.to_string())?;
        if !cmt_after.contains("// closing } is just a comment\n")
            || !cmt_after.contains("// open }\n")
        {
            return Err(format!("comment brace altered comment:\n{cmt_after}"));
        }
        // #420: fmt and fix must replace via sibling temp + rename so hard links stay intact.
        let hl_fmt = tmp.join("hl_fmt.sn");
        let hl_fmt_copy = tmp.join("hl_fmt_copy.sn");
        let hl_fmt_orig = b"pub fn foo() -> U32 ! {} { 1 }";
        crate::write_atomic_nofollow(&hl_fmt, hl_fmt_orig)?;
        fs::hard_link(&hl_fmt, &hl_fmt_copy).map_err(|e| e.to_string())?;
        let hl_fmt_s = hl_fmt.to_string_lossy().into_owned();
        let hfo = Command::new(bin_path)
            .args(["fmt", &hl_fmt_s])
            .output()
            .map_err(|e| format!("Failed spawning fmt hardlink: {e}"))?;
        if hfo.status.code() != Some(0) {
            return Err(format!("fmt hardlink exited {:?}", hfo.status.code()));
        }
        let hl_fmt_after = fs::read(&hl_fmt).map_err(|e| e.to_string())?;
        let hl_fmt_copy_after = fs::read(&hl_fmt_copy).map_err(|e| e.to_string())?;
        if hl_fmt_after == hl_fmt_orig || hl_fmt_copy_after != hl_fmt_orig {
            return Err("fmt hardlink did not atomically replace only the target path".to_owned());
        }
        let hl_fix = tmp.join("hl_fix.sn");
        let hl_fix_copy = tmp.join("hl_fix_copy.sn");
        let hl_fix_orig = b"pub fn f() -> () ! {} {\n    let mut x: U32 = 1\n    x\n}\n";
        crate::write_atomic_nofollow(&hl_fix, hl_fix_orig)?;
        fs::hard_link(&hl_fix, &hl_fix_copy).map_err(|e| e.to_string())?;
        let hl_fix_s = hl_fix.to_string_lossy().into_owned();
        let hfx = Command::new(bin_path)
            .args(["fix", "--json", &hl_fix_s])
            .output()
            .map_err(|e| format!("Failed spawning fix hardlink: {e}"))?;
        if hfx.status.code() != Some(0) {
            return Err(format!("fix hardlink exited {:?}", hfx.status.code()));
        }
        let hl_fix_after = fs::read(&hl_fix).map_err(|e| e.to_string())?;
        let hl_fix_copy_after = fs::read(&hl_fix_copy).map_err(|e| e.to_string())?;
        if hl_fix_after == hl_fix_orig || hl_fix_copy_after != hl_fix_orig {
            return Err("fix hardlink did not atomically replace only the target path".to_owned());
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let ro_dir = tmp.join("ro_dir");
            fs::create_dir_all(&ro_dir).map_err(|e| e.to_string())?;
            let ro_fmt = ro_dir.join("ro_fmt.sn");
            let ro_fix = ro_dir.join("ro_fix.sn");
            crate::write_atomic_nofollow(&ro_fmt, hl_fmt_orig)?;
            crate::write_atomic_nofollow(&ro_fix, hl_fix_orig)?;
            let orig_mode = fs::metadata(&ro_dir).map_err(|e| e.to_string())?.permissions();
            let mut ro_mode = orig_mode.clone();
            ro_mode.set_mode(0o555);
            fs::set_permissions(&ro_dir, ro_mode).map_err(|e| e.to_string())?;
            let ro_res = (|| -> Result<(), String> {
                let ro_fmt_s = ro_fmt.to_string_lossy().into_owned();
                let ro_fix_s = ro_fix.to_string_lossy().into_owned();
                for (args, p, orig) in [
                    (vec!["fmt", &ro_fmt_s], &ro_fmt, hl_fmt_orig.as_slice()),
                    (
                        vec!["fix", "--json", &ro_fix_s],
                        &ro_fix,
                        hl_fix_orig.as_slice(),
                    ),
                ] {
                    let out = Command::new(bin_path)
                        .args(&args)
                        .output()
                        .map_err(|e| format!("Failed spawning {args:?}: {e}"))?;
                    if out.status.code() != Some(3) {
                        return Err(format!(
                            "read-only {args:?} exited {:?}, expected 3",
                            out.status.code()
                        ));
                    }
                    if fs::read(p).map_err(|e| e.to_string())? != orig {
                        return Err(format!("read-only {args:?} modified original file"));
                    }
                }
                for entry in fs::read_dir(&ro_dir).map_err(|e| e.to_string())? {
                    let name = entry.map_err(|e| e.to_string())?.file_name();
                    if name.to_string_lossy().contains(".s0tmp.") {
                        return Err(format!("leftover temp file {name:?}"));
                    }
                }
                Ok(())
            })();
            let mut rw_mode = orig_mode;
            rw_mode.set_mode(0o755);
            let _ = fs::set_permissions(&ro_dir, rw_mode);
            ro_res?;
        }
        #[cfg(unix)]
        {
            let real_dir = tmp.join("real");
            fs::create_dir_all(&real_dir).map_err(|e| e.to_string())?;
            let real_file = real_dir.join("target.sn");
            let orig = b"pub fn one() -> U32 ! {} { 1 }";
            crate::write_atomic_nofollow(&real_file, orig)?;
            let link_dir = tmp.join("linkdir");
            std::os::unix::fs::symlink(&real_dir, &link_dir).map_err(|e| e.to_string())?;
            let link_file = link_dir.join("target.sn");
            let link_s = link_file.to_string_lossy().into_owned();
            for args in [
                vec!["fmt", &link_s],
                vec!["fix-plan", "--json", &link_s],
                vec!["fix", "--json", &link_s],
            ] {
                let sym = Command::new(bin_path)
                    .args(&args)
                    .output()
                    .map_err(|e| format!("Failed spawning {args:?}: {e}"))?;
                if sym.status.code() != Some(3) {
                    return Err(format!(
                        "{args:?} on symlinked parent exited {:?}, expected 3",
                        sym.status.code()
                    ));
                }
            }
            let after_bytes = fs::read(&real_file).map_err(|e| e.to_string())?;
            if after_bytes != orig {
                return Err("symlinked parent probe modified target file".to_string());
            }
        }
        Ok(())
    })();
    let _ = fs::remove_dir_all(&tmp);
    res
}

#[cfg(test)]
mod tests {
    use super::FIX_AND_FMT_C_SRC;

    #[test]
    fn fix_and_fmt_c_source_covers_commands_and_stays_safe() {
        for needle in [
            "s0_cmd_fmt",
            "s0_cmd_fix_plan",
            "s0_cmd_fix",
            "MECH_LET_MUT",
            "MECH_UNIT_TYPE",
            "FMT_DRIFT",
            "MECH_BUILTIN_USE",
            "s0_scrub_k_inv_12",
            "s0_fx_sanitize_err_token",
            "s0_check_path_nofollow",
        ] {
            assert!(FIX_AND_FMT_C_SRC.contains(needle), "missing {needle}");
        }
        assert!(!FIX_AND_FMT_C_SRC.contains("strncpy"));
        assert!(!FIX_AND_FMT_C_SRC.contains("realpath"));
        assert!(!FIX_AND_FMT_C_SRC.contains("snprintf("));
    }
}
