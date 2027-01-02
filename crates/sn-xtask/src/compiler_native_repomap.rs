//! Embedded strict ISO `C11 ∩ C23` `repo-map` CLI handler (`ADR-0009`).

use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

/// Native `repo-map [--json] [--seed <path>]... [--max-tokens <u64>] <paths>...` CLI handler
/// with zero-float integer PageRank and token-budgeted binary-search packing.
pub(crate) const REPOMAP_C_SRC: &str = concat!(
    "#define S0_RM_RANK_SCALE 1000000ULL\n",
    "#define S0_RM_DAMPING_NUM 85ULL\n",
    "#define S0_RM_DAMPING_DEN 100ULL\n",
    "#define S0_RM_RANK_ITERS 16u\n",
    "#define S0_RM_DEF_MAX_TOKENS 2000ULL\n",
    "#define S0_RM_MAX_FILES 1024u\n",
    "#define S0_RM_MAX_DEPTH 32u\n",
    "#define S0_RM_MAX_WALK 65536u\n",
    "#define S0_RM_MAX_SYMS 4096u\n",
    "#define S0_RM_MAX_CALLEES 64u\n",
    "\n",
    "typedef struct {\n",
    "    char file[S0_MAX_PATH];\n",
    "    size_t fn_index;\n",
    "    char handle[32];\n",
    "    char name[S0_MAX_STEM];\n",
    "    int is_pub;\n",
    "    uint64_t score;\n",
    "    char dep_env_hash[16];\n",
    "    char sig[512];\n",
    "    char callees[S0_RM_MAX_CALLEES][S0_MAX_STEM];\n",
    "    size_t callee_cnt;\n",
    "} S0RmSym;\n",
    "\n",
    "typedef struct {\n",
    "    char **files;\n",
    "    size_t file_cnt;\n",
    "    size_t file_cap;\n",
    "    char **degraded;\n",
    "    size_t deg_cnt;\n",
    "    size_t deg_cap;\n",
    "    S0RmSym *syms;\n",
    "    size_t sym_cnt;\n",
    "    size_t sym_cap;\n",
    "} S0RmState;\n",
    "\n",
    "static int s0_rm_cmp_cstr(const void *a, const void *b) {\n",
    "    const char *const *sa = (const char *const *)a;\n",
    "    const char *const *sb = (const char *const *)b;\n",
    "    return strcmp(*sa, *sb);\n",
    "}\n",
    "\n",
    "static int s0_rm_cmp_sym(const void *a, const void *b) {\n",
    "    const S0RmSym *sa = (const S0RmSym *)a;\n",
    "    const S0RmSym *sb = (const S0RmSym *)b;\n",
    "    int fc = 0;\n",
    "    if (sa->score > sb->score) return -1;\n",
    "    if (sa->score < sb->score) return 1;\n",
    "    fc = strcmp(sa->file, sb->file);\n",
    "    if (fc != 0) return fc;\n",
    "    if (sa->fn_index < sb->fn_index) return -1;\n",
    "    if (sa->fn_index > sb->fn_index) return 1;\n",
    "    return 0;\n",
    "}\n",
    "\n",
    "static int s0_rm_ends_with_sn(const char *p) {\n",
    "    size_t n = strlen(p);\n",
    "    return n > 3u && strcmp(p + n - 3u, \".sn\") == 0;\n",
    "}\n",
    "\n",
    "static int s0_rm_push_str(char ***arr, size_t *cnt, size_t *cap, const char *s) {\n",
    "    char *dup = NULL;\n",
    "    size_t n = strlen(s);\n",
    "    if (*cnt >= *cap) {\n",
    "        size_t nc = *cap ? *cap * 2u : 16u;\n",
    "        char **na = (char **)realloc(*arr, nc * sizeof(char *));\n",
    "        if (!na) return 0;\n",
    "        *arr = na; *cap = nc;\n",
    "    }\n",
    "    dup = (char *)malloc(n + 1u);\n",
    "    if (!dup) return 0;\n",
    "    memcpy(dup, s, n + 1u);\n",
    "    (*arr)[(*cnt)++] = dup;\n",
    "    return 1;\n",
    "}\n",
    "\n",
    "static void s0_rm_free_strs(char **arr, size_t cnt) {\n",
    "    size_t i = 0u;\n",
    "    for (i = 0u; i < cnt; ++i) free(arr[i]);\n",
    "    free(arr);\n",
    "}\n",
    "\n",
    "static void s0_rm_to_posix(const char *src, char *dst, size_t cap) {\n",
    "    size_t i = 0u;\n",
    "    if (!dst || cap == 0u) return;\n",
    "    while (src[i] != '\\0' && i + 1u < cap) {\n",
    "        dst[i] = (src[i] == '\\\\') ? '/' : src[i];\n",
    "        ++i;\n",
    "    }\n",
    "    dst[i] = '\\0';\n",
    "}\n",
    "\n",
    "static void s0_rm_rel_path(const char *root, const char *path, char *out, size_t cap) {\n",
    "    char rpos[S0_MAX_PATH], ppos[S0_MAX_PATH];\n",
    "    size_t rl = 0u;\n",
    "    s0_rm_to_posix(root, rpos, sizeof(rpos));\n",
    "    s0_rm_to_posix(path, ppos, sizeof(ppos));\n",
    "    rl = strlen(rpos);\n",
    "    while (rl > 1u && rpos[rl - 1u] == '/') rpos[--rl] = '\\0';\n",
    "    if (rl > 0u && strncmp(ppos, rpos, rl) == 0 && (ppos[rl] == '/' || (rl == 1u && rpos[0] == '/'))) {\n",
    "        const char *sub = (ppos[rl] == '/') ? (ppos + rl + 1u) : (ppos + rl);\n",
    "        s0_copy_str(out, cap, sub[0] ? sub : ppos);\n",
    "        return;\n",
    "    }\n",
    "    s0_copy_str(out, cap, ppos);\n",
    "}\n",
    "\n",
    "static int s0_rm_walk_dir(const char *dir, size_t depth, size_t *visited, S0RmState *st) {\n",
    "    char **entries = NULL;\n",
    "    size_t ecnt = 0u, ecap = 0u, i = 0u;\n",
    "    char full[S0_MAX_PATH];\n",
    "    if (depth >= S0_RM_MAX_DEPTH || !s0_is_dir_nosymlink(dir)) return 1;\n",
    "#ifdef _WIN32\n",
    "    {\n",
    "        char pat[S0_MAX_PATH];\n",
    "        struct _finddata_t fd;\n",
    "        intptr_t h = -1;\n",
    "        if (!s0_join_path(pat, sizeof(pat), dir, \"*\")) return 1;\n",
    "        h = _findfirst(pat, &fd);\n",
    "        if (h == -1) return 1;\n",
    "        do {\n",
    "            if (++(*visited) > S0_RM_MAX_WALK) { _findclose(h); s0_rm_free_strs(entries, ecnt); return 1; }\n",
    "            if (strcmp(fd.name, \".\") == 0 || strcmp(fd.name, \"..\") == 0) continue;\n",
    "            if (!s0_rm_push_str(&entries, &ecnt, &ecap, fd.name)) { _findclose(h); s0_rm_free_strs(entries, ecnt); return 1; }\n",
    "        } while (_findnext(h, &fd) == 0);\n",
    "        _findclose(h);\n",
    "    }\n",
    "#else\n",
    "    {\n",
    "        DIR *dp = opendir(dir);\n",
    "        struct dirent *de = NULL;\n",
    "        if (!dp) return 1;\n",
    "        while ((de = readdir(dp)) != NULL) {\n",
    "            if (++(*visited) > S0_RM_MAX_WALK) { closedir(dp); s0_rm_free_strs(entries, ecnt); return 1; }\n",
    "            if (strcmp(de->d_name, \".\") == 0 || strcmp(de->d_name, \"..\") == 0) continue;\n",
    "            if (!s0_rm_push_str(&entries, &ecnt, &ecap, de->d_name)) { closedir(dp); s0_rm_free_strs(entries, ecnt); return 1; }\n",
    "        }\n",
    "        closedir(dp);\n",
    "    }\n",
    "#endif\n",
    "    if (ecnt > 1u) qsort(entries, ecnt, sizeof(char *), s0_rm_cmp_cstr);\n",
    "    for (i = 0u; i < ecnt; ++i) {\n",
    "        const char *name = entries[i];\n",
    "        if (!s0_join_path(full, sizeof(full), dir, name)) continue;\n",
    "        if (s0_is_symlink_path(full)) continue;\n",
    "        if (s0_is_dir_nosymlink(full)) {\n",
    "            if (strcmp(name, \"target\") == 0 || strcmp(name, \".git\") == 0 || name[0] == '.') continue;\n",
    "            if (s0_rm_walk_dir(full, depth + 1u, visited, st) != 0) { s0_rm_free_strs(entries, ecnt); return 1; }\n",
    "        } else if (s0_is_regular_file(full) && s0_rm_ends_with_sn(name)) {\n",
    "            if (st->file_cnt >= S0_RM_MAX_FILES || !s0_rm_push_str(&st->files, &st->file_cnt, &st->file_cap, full)) {\n",
    "                s0_rm_free_strs(entries, ecnt); return 1;\n",
    "            }\n",
    "        }\n",
    "    }\n",
    "    s0_rm_free_strs(entries, ecnt);\n",
    "    return 0;\n",
    "}\n",
    "\n",
    "static void s0_rm_sort_effs(const char *eff_str, char *out, size_t cap) {\n",
    "    char parts[8][24];\n",
    "    size_t pc = 0u, i = 0u, j = 0u, n = strlen(eff_str);\n",
    "    out[0] = '\\0';\n",
    "    while (i < n && pc < 8u) {\n",
    "        size_t st = 0u, en = 0u;\n",
    "        while (i < n && (eff_str[i] == ' ' || eff_str[i] == '\\t' || eff_str[i] == ',')) ++i;\n",
    "        st = i;\n",
    "        while (i < n && eff_str[i] != ',' && eff_str[i] != ' ' && eff_str[i] != '\\t') ++i;\n",
    "        en = i;\n",
    "        if (en > st) { s0_w_copy_slice(parts[pc], sizeof(parts[0]), eff_str, st, en); ++pc; }\n",
    "    }\n",
    "    for (i = 0u; i < pc; ++i) {\n",
    "        for (j = i + 1u; j < pc; ++j) {\n",
    "            if (strcmp(parts[j], parts[i]) < 0) {\n",
    "                char tmp[24];\n",
    "                s0_copy_str(tmp, sizeof(tmp), parts[i]);\n",
    "                s0_copy_str(parts[i], sizeof(parts[0]), parts[j]);\n",
    "                s0_copy_str(parts[j], sizeof(parts[0]), tmp);\n",
    "            }\n",
    "        }\n",
    "    }\n",
    "    for (i = 0u; i < pc; ++i) {\n",
    "        if (i > 0u && strlen(out) + 2u < cap) { size_t ol = strlen(out); out[ol] = ','; out[ol + 1u] = ' '; out[ol + 2u] = '\\0'; }\n",
    "        size_t ol = strlen(out), pl = strlen(parts[i]);\n",
    "        if (ol + pl + 1u < cap) { memcpy(out + ol, parts[i], pl + 1u); }\n",
    "    }\n",
    "}\n",
    "\n",
    "static void s0_rm_format_sig(const S0WItem *it, char *out, size_t cap) {\n",
    "    S0StrBuf sb;\n",
    "    char eff_sorted[128];\n",
    "    size_t i = 0u;\n",
    "    sb.data = out; sb.len = 0u; sb.cap = cap; out[0] = '\\0';\n",
    "    if (it->is_pub) (void)s0_sb_puts(&sb, \"pub \");\n",
    "    (void)s0_sb_puts(&sb, \"fn \");\n",
    "    (void)s0_sb_puts(&sb, it->name);\n",
    "    (void)s0_sb_puts(&sb, \"(\");\n",
    "    for (i = 0u; i < it->param_base_cnt && i < 8u; ++i) {\n",
    "        if (i > 0u) (void)s0_sb_puts(&sb, \", \");\n",
    "        (void)s0_sb_puts(&sb, it->param_specs[i]);\n",
    "    }\n",
    "    (void)s0_sb_puts(&sb, \") -> \");\n",
    "    (void)s0_sb_puts(&sb, it->ret_raw[0] ? it->ret_raw : \"Unit\");\n",
    "    (void)s0_sb_puts(&sb, \" ! {\");\n",
    "    s0_rm_sort_effs(it->eff_str, eff_sorted, sizeof(eff_sorted));\n",
    "    (void)s0_sb_puts(&sb, eff_sorted);\n",
    "    (void)s0_sb_puts(&sb, \"}\");\n",
    "}\n",
    "\n",
    "static void s0_rm_collect_callees(const char *text, const S0WItem *fn, S0RmSym *sym) {\n",
    "    size_t p = fn->body_start;\n",
    "    if (!fn->has_body) return;\n",
    "    while (p < fn->body_end && sym->callee_cnt < S0_RM_MAX_CALLEES) {\n",
    "        size_t sn = s0_skip_comment_or_str(text, fn->body_end, p);\n",
    "        if (sn != p) { p = sn; continue; }\n",
    "        if (s0_is_ident_char((unsigned char)text[p]) && !(text[p] >= '0' && text[p] <= '9')) {\n",
    "            size_t st = p, en = p, q = 0u, k = 0u;\n",
    "            char id[S0_MAX_STEM];\n",
    "            int dup = 0;\n",
    "            while (en < fn->body_end && s0_is_ident_char((unsigned char)text[en])) ++en;\n",
    "            q = en;\n",
    "            while (q < fn->body_end && (text[q] == ' ' || text[q] == '\\t')) ++q;\n",
    "            if (q < fn->body_end && text[q] == '(') {\n",
    "                s0_w_copy_slice(id, sizeof(id), text, st, en);\n",
    "                for (k = 0u; k < sym->callee_cnt; ++k) {\n",
    "                    if (strcmp(sym->callees[k], id) == 0) { dup = 1; break; }\n",
    "                }\n",
    "                if (!dup && id[0] != '\\0') {\n",
    "                    s0_copy_str(sym->callees[sym->callee_cnt++], S0_MAX_STEM, id);\n",
    "                }\n",
    "            }\n",
    "            p = en;\n",
    "            continue;\n",
    "        }\n",
    "        ++p;\n",
    "    }\n",
    "}\n",
    "\n",
    "static void s0_rm_compute_ranks(S0RmState *st, char **seed_rels, size_t seed_cnt) {\n",
    "    size_t n = st->sym_cnt, i = 0u, j = 0u, iter = 0u;\n",
    "    uint64_t *sw = NULL, *base = NULL, *ranks = NULL, *next = NULL, seed_sum = 0u;\n",
    "    size_t **adj = NULL, *adj_cnt = NULL;\n",
    "    if (n == 0u) return;\n",
    "    sw = (uint64_t *)calloc(n, sizeof(uint64_t));\n",
    "    base = (uint64_t *)calloc(n, sizeof(uint64_t));\n",
    "    ranks = (uint64_t *)calloc(n, sizeof(uint64_t));\n",
    "    next = (uint64_t *)calloc(n, sizeof(uint64_t));\n",
    "    adj = (size_t **)calloc(n, sizeof(size_t *));\n",
    "    adj_cnt = (size_t *)calloc(n, sizeof(size_t));\n",
    "    if (!sw || !base || !ranks || !next || !adj || !adj_cnt) goto done;\n",
    "    for (i = 0u; i < n; ++i) {\n",
    "        uint64_t w = 1ULL + (st->syms[i].is_pub ? 1ULL : 0ULL);\n",
    "        for (j = 0u; j < seed_cnt; ++j) {\n",
    "            if (strcmp(st->syms[i].file, seed_rels[j]) == 0) { w += 3ULL; break; }\n",
    "        }\n",
    "        sw[i] = w; seed_sum += w;\n",
    "    }\n",
    "    if (seed_sum == 0u) seed_sum = 1u;\n",
    "    for (i = 0u; i < n; ++i) { base[i] = (sw[i] * S0_RM_RANK_SCALE) / seed_sum; ranks[i] = base[i]; }\n",
    "    for (i = 0u; i < n; ++i) {\n",
    "        size_t *targets = NULL, tc = 0u, tcap = 0u, c = 0u, t = 0u;\n",
    "        for (c = 0u; c < st->syms[i].callee_cnt; ++c) {\n",
    "            for (t = 0u; t < n; ++t) {\n",
    "                if (t == i || strcmp(st->syms[t].name, st->syms[i].callees[c]) != 0) continue;\n",
    "                size_t k = 0u; int dup = 0;\n",
    "                for (k = 0u; k < tc; ++k) if (targets[k] == t) { dup = 1; break; }\n",
    "                if (!dup) {\n",
    "                    if (tc == tcap) {\n",
    "                        size_t ncap = tcap ? tcap * 2u : 8u;\n",
    "                        size_t *nt = (size_t *)realloc(targets, ncap * sizeof(size_t));\n",
    "                        if (!nt) break;\n",
    "                        targets = nt; tcap = ncap;\n",
    "                    }\n",
    "                    targets[tc++] = t;\n",
    "                }\n",
    "            }\n",
    "        }\n",
    "        adj[i] = targets; adj_cnt[i] = tc;\n",
    "    }\n",
    "    for (iter = 0u; iter < S0_RM_RANK_ITERS; ++iter) {\n",
    "        uint64_t tp_coeff = S0_RM_DAMPING_DEN - S0_RM_DAMPING_NUM, dang = 0u;\n",
    "        for (i = 0u; i < n; ++i) next[i] = (base[i] * tp_coeff) / S0_RM_DAMPING_DEN;\n",
    "        for (i = 0u; i < n; ++i) {\n",
    "            uint64_t share = (ranks[i] * S0_RM_DAMPING_NUM) / S0_RM_DAMPING_DEN;\n",
    "            if (adj_cnt[i] == 0u) dang += share;\n",
    "            else {\n",
    "                uint64_t per = share / (uint64_t)adj_cnt[i];\n",
    "                for (j = 0u; j < adj_cnt[i]; ++j) next[adj[i][j]] += per;\n",
    "            }\n",
    "        }\n",
    "        if (dang > 0u) {\n",
    "            for (i = 0u; i < n; ++i) next[i] += (dang * sw[i]) / seed_sum;\n",
    "        }\n",
    "        memcpy(ranks, next, n * sizeof(uint64_t));\n",
    "    }\n",
    "    for (i = 0u; i < n; ++i) st->syms[i].score = ranks[i];\n",
    "done:\n",
    "    if (adj) for (i = 0u; i < n; ++i) free(adj[i]);\n",
    "    free(adj); free(adj_cnt); free(sw); free(base); free(ranks); free(next);\n",
    "}\n",
    "\n",
    "static int s0_rm_sanitize_put(S0FxBuf *b, const char *raw, int as_json) {\n",
    "    size_t len = raw ? strlen(raw) : 0u, i = 0u, oi = 0u;\n",
    "    char *tmp = (char *)malloc(len + 32u);\n",
    "    int ok = 0;\n",
    "    if (!tmp) return 0;\n",
    "    if (!raw) { free(tmp); return as_json ? s0_fx_put_mem(b, \"\\\"\\\"\", 2u) : 1; }\n",
    "    if (!s0_scrub_k_inv_12(raw, len)) {\n",
    "        free(tmp);\n",
    "        return as_json ? s0_fx_puts(b, \"\\\"[REDACTED:K-INV-12]\\\"\") : s0_fx_puts(b, \"[REDACTED:K-INV-12]\");\n",
    "    }\n",
    "    oi = s0_strip_view((const unsigned char *)raw, len, tmp, len + 32u, 0, 0, 1);\n",
    "    for (i = 0u; i < oi; ++i) if (tmp[i] == '\\n' || tmp[i] == '\\t') tmp[i] = ' ';\n",
    "    ok = as_json ? s0_fx_put_json_str(b, tmp, oi) : s0_fx_put_mem(b, tmp, oi);\n",
    "    free(tmp);\n",
    "    return ok;\n",
    "}\n",
    "\n",
    "static int s0_rm_render_text(const S0RmState *st, size_t inc, size_t omit, S0FxBuf *out) {\n",
    "    size_t i = 0u;\n",
    "    const char *cur = \"\";\n",
    "    memset(out, 0, sizeof(*out));\n",
    "    if (!s0_fx_puts(out, \"# shulni repo-map (files=\") || !s0_fx_put_u64(out, st->file_cnt) ||\n",
    "        !s0_fx_puts(out, \" symbols=\") || !s0_fx_put_u64(out, inc) ||\n",
    "        !s0_fx_puts(out, \"/\") || !s0_fx_put_u64(out, st->sym_cnt) || !s0_fx_puts(out, \")\\n\")) return 0;\n",
    "    for (i = 0u; i < inc; ++i) {\n",
    "        const S0RmSym *s = &st->syms[i];\n",
    "        if (strcmp(s->file, cur) != 0) {\n",
    "            cur = s->file;\n",
    "            if (!s0_rm_sanitize_put(out, cur, 0) || !s0_fx_puts(out, \":\\n\")) return 0;\n",
    "        }\n",
    "        if (!s0_fx_puts(out, \"  \") || !s0_rm_sanitize_put(out, s->handle, 0) ||\n",
    "            !s0_fx_puts(out, \" \") || !s0_rm_sanitize_put(out, s->sig, 0) ||\n",
    "            !s0_fx_puts(out, \" [rank=\") || !s0_fx_put_u64(out, s->score) || !s0_fx_puts(out, \"]\\n\")) return 0;\n",
    "    }\n",
    "    if (omit > 0u) {\n",
    "        if (!s0_fx_puts(out, \"# omitted_symbols: \") || !s0_fx_put_u64(out, omit) || !s0_fx_puts(out, \"\\n\")) return 0;\n",
    "    }\n",
    "    return 1;\n",
    "}\n",
    "\n",
    "static int s0_rm_render_json(const S0RmState *st, size_t inc, size_t omit, uint64_t max_tok, S0FxBuf *out) {\n",
    "    size_t i = 0u;\n",
    "    memset(out, 0, sizeof(*out));\n",
    "    if (!s0_fx_puts(out, \"{\\\"schema_version\\\":1,\\\"files_scanned\\\":\") || !s0_fx_put_u64(out, st->file_cnt) ||\n",
    "        !s0_fx_puts(out, \",\\\"degraded_files\\\":[\")) return 0;\n",
    "    for (i = 0u; i < st->deg_cnt; ++i) {\n",
    "        if (i > 0u && !s0_fx_put_mem(out, \",\", 1u)) return 0;\n",
    "        if (!s0_rm_sanitize_put(out, st->degraded[i], 1)) return 0;\n",
    "    }\n",
    "    if (!s0_fx_puts(out, \"],\\\"max_tokens\\\":\") || !s0_fx_put_u64(out, max_tok) ||\n",
    "        !s0_fx_puts(out, \",\\\"total_symbols\\\":\") || !s0_fx_put_u64(out, st->sym_cnt) ||\n",
    "        !s0_fx_puts(out, \",\\\"included_symbols\\\":\") || !s0_fx_put_u64(out, inc) ||\n",
    "        !s0_fx_puts(out, \",\\\"omitted_symbols\\\":\") || !s0_fx_put_u64(out, omit) ||\n",
    "        !s0_fx_puts(out, \",\\\"symbols\\\":[\")) return 0;\n",
    "    for (i = 0u; i < inc; ++i) {\n",
    "        const S0RmSym *s = &st->syms[i];\n",
    "        if (i > 0u && !s0_fx_put_mem(out, \",\", 1u)) return 0;\n",
    "        if (!s0_fx_puts(out, \"{\\\"file\\\":\") || !s0_rm_sanitize_put(out, s->file, 1) ||\n",
    "            !s0_fx_puts(out, \",\\\"handle\\\":\") || !s0_rm_sanitize_put(out, s->handle, 1) ||\n",
    "            !s0_fx_puts(out, \",\\\"name\\\":\") || !s0_rm_sanitize_put(out, s->name, 1) ||\n",
    "            !s0_fx_puts(out, \",\\\"is_pub\\\":\") || !s0_fx_puts(out, s->is_pub ? \"true\" : \"false\") ||\n",
    "            !s0_fx_puts(out, \",\\\"score\\\":\") || !s0_fx_put_u64(out, s->score) ||\n",
    "            !s0_fx_puts(out, \",\\\"dep_env_hash\\\":\") || !s0_rm_sanitize_put(out, s->dep_env_hash, 1) ||\n",
    "            !s0_fx_puts(out, \",\\\"sig\\\":\") || !s0_rm_sanitize_put(out, s->sig, 1) ||\n",
    "            !s0_fx_puts(out, \"}\")) return 0;\n",
    "    }\n",
    "    return s0_fx_puts(out, \"]}\\n\");\n",
    "}\n",
    "\n",
    "static int s0_cmd_repo_map(int argc, char **argv) {\n",
    "    int json = 0, mt_set = 0, i = 0, rc = 0;\n",
    "    uint64_t max_tokens = S0_RM_DEF_MAX_TOKENS;\n",
    "    char *seeds[64]; size_t seed_cnt = 0u;\n",
    "    char *seed_rels[64]; size_t seed_rel_cnt = 0u;\n",
    "    const char *inputs[64]; size_t in_cnt = 0u;\n",
    "    char root[S0_MAX_PATH];\n",
    "    size_t visited = 0u;\n",
    "    S0RmState st;\n",
    "    S0FxBuf out;\n",
    "    memset(&st, 0, sizeof(st)); memset(&out, 0, sizeof(out)); root[0] = '\\0';\n",
    "    for (i = 2; i < argc; ++i) {\n",
    "        const char *a = argv[i];\n",
    "        if (strcmp(a, \"--json\") == 0) {\n",
    "            if (json) return 3;\n",
    "            json = 1;\n",
    "        } else if (strcmp(a, \"--seed\") == 0) {\n",
    "            if (i + 1 >= argc || seed_cnt >= 64u || argv[i + 1][0] == '-' || s0_path_has_bad_chars(argv[i + 1])) return 3;\n",
    "            seeds[seed_cnt++] = argv[++i];\n",
    "        } else if (strcmp(a, \"--max-tokens\") == 0) {\n",
    "            if (mt_set || i + 1 >= argc || !s0_parse_strict_u64(argv[i + 1], &max_tokens)) return 3;\n",
    "            ++i; mt_set = 1;\n",
    "        } else if (a[0] == '-') {\n",
    "            return 3;\n",
    "        } else {\n",
    "            if (in_cnt >= 64u || s0_path_has_bad_chars(a)) return 3;\n",
    "            inputs[in_cnt++] = a;\n",
    "        }\n",
    "    }\n",
    "    if (in_cnt == 0u) return 3;\n",
    "    if (s0_check_path_nofollow(inputs[0], 1)) s0_copy_str(root, sizeof(root), inputs[0]);\n",
    "    else if (s0_check_path_nofollow(inputs[0], 0)) s0_parent_dir(inputs[0], root, sizeof(root));\n",
    "    else return 3;\n",
    "    for (i = 0; (size_t)i < in_cnt; ++i) {\n",
    "        const char *p = inputs[i];\n",
    "        if (s0_check_path_nofollow(p, 1)) {\n",
    "            if (s0_rm_walk_dir(p, 0u, &visited, &st) != 0) { rc = 3; goto cleanup; }\n",
    "        } else if (s0_check_path_nofollow(p, 0)) {\n",
    "            if (s0_ends_with_sn_toml(p)) {\n",
    "                char pd[S0_MAX_PATH]; s0_parent_dir(p, pd, sizeof(pd));\n",
    "                if (!s0_check_path_nofollow(pd, 1) || s0_rm_walk_dir(pd, 0u, &visited, &st) != 0) { rc = 3; goto cleanup; }\n",
    "            } else if (!s0_rm_push_str(&st.files, &st.file_cnt, &st.file_cap, p)) { rc = 3; goto cleanup; }\n",
    "        } else { rc = 3; goto cleanup; }\n",
    "    }\n",
    "    if (st.file_cnt > 1u) {\n",
    "        size_t w = 0u;\n",
    "        qsort(st.files, st.file_cnt, sizeof(char *), s0_rm_cmp_cstr);\n",
    "        for (i = 0; (size_t)i < st.file_cnt; ++i) {\n",
    "            if (w == 0u || strcmp(st.files[i], st.files[w - 1u]) != 0) st.files[w++] = st.files[i];\n",
    "            else free(st.files[i]);\n",
    "        }\n",
    "        st.file_cnt = w;\n",
    "    }\n",
    "    for (i = 0; (size_t)i < seed_cnt; ++i) {\n",
    "        char *buf = (char *)malloc(S0_MAX_PATH);\n",
    "        if (!buf) { rc = 3; goto cleanup; }\n",
    "        s0_rm_rel_path(root, seeds[i], buf, S0_MAX_PATH);\n",
    "        seed_rels[seed_rel_cnt++] = buf;\n",
    "    }\n",
    "    for (i = 0; (size_t)i < st.file_cnt; ++i) {\n",
    "        char rel[S0_MAX_PATH]; char *src = NULL; size_t slen = 0u, k = 0u, fn_idx = 0u;\n",
    "        S0WMod mod;\n",
    "        memset(&mod, 0, sizeof(mod));\n",
    "        s0_rm_rel_path(root, st.files[i], rel, sizeof(rel));\n",
    "        if (s0_fx_read_file(st.files[i], &src, &slen) != 0) {\n",
    "            (void)s0_rm_push_str(&st.degraded, &st.deg_cnt, &st.deg_cap, rel); continue;\n",
    "        }\n",
    "        mod.items = (S0WItem *)calloc(S0_W_MAX_ITEMS, sizeof(S0WItem));\n",
    "        mod.impls = (S0WImpl *)calloc(S0_W_MAX_IMPLS, sizeof(S0WImpl));\n",
    "        if (!mod.items || !mod.impls) { free(mod.items); free(mod.impls); free(src); rc = 3; goto cleanup; }\n",
    "        s0_w_scan_module(src, slen, &mod);\n",
    "        for (k = 0u; k < mod.item_cnt && st.sym_cnt < S0_RM_MAX_SYMS; ++k) {\n",
    "            const S0WItem *it = &mod.items[k];\n",
    "            S0RmSym *sym = NULL;\n",
    "            char hex[65];\n",
    "            if (it->kind != S0_WK_FN) continue;\n",
    "            if (st.sym_cnt >= st.sym_cap) {\n",
    "                size_t nc = st.sym_cap ? st.sym_cap * 2u : 32u;\n",
    "                S0RmSym *ns = (S0RmSym *)realloc(st.syms, nc * sizeof(S0RmSym));\n",
    "                if (!ns) { free(mod.items); free(mod.impls); free(src); rc = 3; goto cleanup; }\n",
    "                st.syms = ns; st.sym_cap = nc;\n",
    "            }\n",
    "            sym = &st.syms[st.sym_cnt++]; memset(sym, 0, sizeof(*sym));\n",
    "            s0_copy_str(sym->file, sizeof(sym->file), rel);\n",
    "            sym->fn_index = fn_idx;\n",
    "            { S0StrBuf hb; hb.data = sym->handle; hb.len = 0u; hb.cap = sizeof(sym->handle); sym->handle[0] = '\\0'; (void)s0_sb_puts(&hb, \"@fn:\"); (void)s0_sb_put_u32(&hb, (uint32_t)fn_idx); }\n",
    "            ++fn_idx;\n",
    "            s0_copy_str(sym->name, sizeof(sym->name), it->name);\n",
    "            sym->is_pub = it->is_pub;\n",
    "            s0_rm_format_sig(it, sym->sig, sizeof(sym->sig));\n",
    "            if (it->decl_end < it->decl_start || it->decl_end > slen) {\n",
    "                free(mod.items); free(mod.impls); free(src); rc = 3; goto cleanup;\n",
    "            }\n",
    "            s0_sha256_hex_buf((const uint8_t *)(src + it->decl_start), it->decl_end - it->decl_start, hex);\n",
    "            memcpy(sym->dep_env_hash, hex, 12u); sym->dep_env_hash[12] = '\\0';\n",
    "            s0_rm_collect_callees(src, it, sym);\n",
    "        }\n",
    "        free(mod.items); free(mod.impls); free(src);\n",
    "    }\n",
    "    s0_rm_compute_ranks(&st, seed_rels, seed_rel_cnt);\n",
    "    if (st.sym_cnt > 1u) qsort(st.syms, st.sym_cnt, sizeof(S0RmSym), s0_rm_cmp_sym);\n",
    "    {\n",
    "        size_t best = st.sym_cnt;\n",
    "        if (max_tokens > 0u && st.sym_cnt > 0u) {\n",
    "            size_t lo = 0u, hi = st.sym_cnt;\n",
    "            best = 0u;\n",
    "            while (lo <= hi) {\n",
    "                size_t mid = lo + (hi - lo) / 2u;\n",
    "                int ok = json ? s0_rm_render_json(&st, mid, st.sym_cnt - mid, max_tokens, &out)\n",
    "                              : s0_rm_render_text(&st, mid, st.sym_cnt - mid, &out);\n",
    "                if (!ok) { rc = 3; goto cleanup; }\n",
    "                if ((uint64_t)s0_estimate_tokens((const unsigned char *)out.data, out.len) <= max_tokens) {\n",
    "                    best = mid; lo = mid + 1u;\n",
    "                } else if (mid == 0u) { s0_fx_buf_free(&out); break; }\n",
    "                else hi = mid - 1u;\n",
    "                s0_fx_buf_free(&out);\n",
    "            }\n",
    "        }\n",
    "        if (!(json ? s0_rm_render_json(&st, best, st.sym_cnt - best, max_tokens, &out)\n",
    "                   : s0_rm_render_text(&st, best, st.sym_cnt - best, &out))) { rc = 3; goto cleanup; }\n",
    "        fwrite(out.data, 1u, out.len, stdout); fflush(stdout);\n",
    "    }\n",
    "cleanup:\n",
    "    s0_fx_buf_free(&out);\n",
    "    for (i = 0; (size_t)i < seed_rel_cnt; ++i) free(seed_rels[i]);\n",
    "    s0_rm_free_strs(st.files, st.file_cnt);\n",
    "    s0_rm_free_strs(st.degraded, st.deg_cnt);\n",
    "    free(st.syms);\n",
    "    return rc;\n",
    "}\n",
    "\n",
);

pub(crate) fn smoke_test_native_repomap(repo_root: &Path, bin_path: &Path) -> Result<(), String> {
    let rules = repo_root.join("wave1/lint/rules.sn");
    let rules_s = rules.to_string_lossy().into_owned();
    let txt = Command::new(bin_path)
        .args(["repo-map", &rules_s])
        .output()
        .map_err(|e| format!("Failed spawning repo-map text: {e}"))?;
    let txt_s = String::from_utf8_lossy(&txt.stdout);
    if txt.status.code() != Some(0) || !txt_s.contains("# shulni repo-map (files=1 symbols=") {
        return Err(format!(
            "repo-map text unexpected ({:?}): {txt_s}",
            txt.status.code()
        ));
    }
    let jsn = Command::new(bin_path)
        .args(["repo-map", "--json", &rules_s])
        .output()
        .map_err(|e| format!("Failed spawning repo-map --json: {e}"))?;
    let jsn_s = String::from_utf8_lossy(&jsn.stdout);
    for needle in [
        "\"schema_version\":1",
        "\"files_scanned\":1",
        "\"dep_env_hash\":",
        "\"symbols\":[",
    ] {
        if jsn.status.code() != Some(0) || !jsn_s.contains(needle) {
            return Err(format!("repo-map --json missing {needle}: {jsn_s}"));
        }
    }
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp = std::env::temp_dir().join(format!(
        "sn-xtask-native-repomap-smoke-{}-{nanos}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&tmp);
    crate::ensure_safe_dir_nofollow(&tmp)?;
    let res = (|| -> Result<(), String> {
        let a_sn = tmp.join("a.sn");
        let b_sn = tmp.join("b.sn");
        crate::write_atomic_nofollow(&a_sn, b"pub fn alpha(x: U32) -> U32 ! {} { beta(x) }\n")?;
        crate::write_atomic_nofollow(&b_sn, b"pub fn beta(x: U32) -> U32 ! {} { x }\n")?;
        let tmp_s = tmp.to_string_lossy().into_owned();
        let a_s = a_sn.to_string_lossy().into_owned();
        let seeded = Command::new(bin_path)
            .args([
                "repo-map",
                "--json",
                "--seed",
                &a_s,
                "--max-tokens",
                "0",
                &tmp_s,
            ])
            .output()
            .map_err(|e| format!("Failed spawning repo-map --seed: {e}"))?;
        let ss = String::from_utf8_lossy(&seeded.stdout);
        if seeded.status.code() != Some(0)
            || !ss.contains("\"files_scanned\":2")
            || !ss.contains("\"total_symbols\":2")
        {
            return Err(format!("repo-map --seed unexpected: {ss}"));
        }
        let capped = Command::new(bin_path)
            .args(["repo-map", "--json", "--max-tokens", "45", &tmp_s])
            .output()
            .map_err(|e| format!("Failed spawning repo-map capped: {e}"))?;
        let cs = String::from_utf8_lossy(&capped.stdout);
        if capped.status.code() != Some(0) || !cs.contains("\"omitted_symbols\":") {
            return Err(format!("repo-map capped unexpected: {cs}"));
        }
        let bad = Command::new(bin_path)
            .args(["repo-map", "--max-tokens", "01", &tmp_s])
            .output()
            .map_err(|e| format!("Failed spawning repo-map bad tokens: {e}"))?;
        if bad.status.code() != Some(3) {
            return Err(format!(
                "repo-map bad max-tokens exited {:?}, expected 3",
                bad.status.code()
            ));
        }
        let seed_flag = Command::new(bin_path)
            .args(["repo-map", "--seed", "--json", &tmp_s])
            .output()
            .map_err(|e| format!("Failed spawning repo-map --seed --json: {e}"))?;
        if seed_flag.status.code() != Some(3) {
            return Err(format!(
                "repo-map --seed --json exited {:?}, expected 3",
                seed_flag.status.code()
            ));
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let real_dir = tmp.join("real_dir");
            let sym_dir = tmp.join("sym_dir");
            crate::ensure_safe_dir_nofollow(&real_dir)?;
            let target_sn = real_dir.join("a.sn");
            crate::write_atomic_nofollow(&target_sn, b"pub fn alpha() -> U32 ! {} { 1 }\n")?;
            symlink(&real_dir, &sym_dir).map_err(|e| e.to_string())?;
            for p in [
                sym_dir.to_string_lossy().into_owned(),
                sym_dir.join("a.sn").to_string_lossy().into_owned(),
            ] {
                let res = Command::new(bin_path)
                    .args(["repo-map", &p])
                    .output()
                    .map_err(|e| format!("Failed spawning repo-map symlink probe: {e}"))?;
                if res.status.code() != Some(3) {
                    return Err(format!(
                        "repo-map exited {:?}, expected 3 on symlink path {p}",
                        res.status.code()
                    ));
                }
            }
        }
        Ok(())
    })();
    let _ = fs::remove_dir_all(&tmp);
    res
}

#[cfg(test)]
mod tests {
    use super::REPOMAP_C_SRC;

    #[test]
    fn repomap_c_source_covers_pagerank_and_stays_safe() {
        for needle in [
            "s0_cmd_repo_map",
            "s0_rm_compute_ranks",
            "S0_RM_RANK_SCALE",
            "s0_estimate_tokens",
            "s0_check_path_nofollow",
            "_findfirst",
        ] {
            assert!(REPOMAP_C_SRC.contains(needle), "missing {needle}");
        }
        assert!(!REPOMAP_C_SRC.contains("FindFirstFileA"));
        assert!(!REPOMAP_C_SRC.contains("strncpy"));
        assert!(!REPOMAP_C_SRC.contains("realpath"));
        assert!(!REPOMAP_C_SRC.contains("snprintf("));
        assert!(!REPOMAP_C_SRC.contains("__uint128_t"));
    }
}
