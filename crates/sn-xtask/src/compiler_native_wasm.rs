//! Embedded strict ISO `C11 ∩ C23` `emit-wasm` and `pkg-emit-wasm` CLI handlers (`ADR-0009`).

use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

/// Native `emit-wasm` and `pkg-emit-wasm` CLI handlers emitting `.wasm`, WASI 0.3 `.wit`,
/// and `.wasm.map.yaml` artifacts (strict ISO `C11 ∩ C23`, zero `snprintf`/`strncpy`/`realpath`).
pub(crate) const WASM_CLI_C_SRC: &str = concat!(
    "static int s0_wasm_has_traversal(const char *p) {\n",
    "    size_t i = 0u, n = strlen(p);\n",
    "    while (i < n) {\n",
    "        size_t st = i;\n",
    "        while (i < n && p[i] != '/' && p[i] != '\\\\') ++i;\n",
    "        if (i - st == 2u && p[st] == '.' && p[st + 1u] == '.') return 1;\n",
    "        if (i < n) ++i;\n",
    "    }\n",
    "    return 0;\n",
    "}\n",
    "\n",
    "static int s0_wasm_check_ancestors_nofollow(const char *path) {\n",
    "    char prefix[S0_MAX_PATH];\n",
    "    size_t len = 0u, i = 0u;\n",
    "    if (!path || path[0] == '\\0') return 0;\n",
    "    len = strlen(path);\n",
    "    if (len >= S0_MAX_PATH) return 0;\n",
    "    for (i = 0u; i < len; ++i) {\n",
    "        if (path[i] == '/' || path[i] == '\\\\') {\n",
    "            if (i == 0u) continue;\n",
    "            if (i == 2u && isalpha((unsigned char)path[0]) && path[1] == ':') continue;\n",
    "            if (i == 1u && path[0] == '.') continue;\n",
    "            memcpy(prefix, path, i); prefix[i] = '\\0';\n",
    "            if (s0_is_system_root_symlink(prefix)) continue;\n",
    "            if (s0_is_symlink_path(prefix)) return 0;\n",
    "        }\n",
    "    }\n",
    "    return 1;\n",
    "}\n",
    "\n",
    "static int s0_wasm_is_ws(char c) {\n",
    "    return c == ' ' || c == '\\t' || c == '\\r' || c == '\\n';\n",
    "}\n",
    "\n",
    "static int s0_wasm_valid_ident(const char *s, size_t len) {\n",
    "    size_t i = 0u;\n",
    "    if (!s || len == 0u || len >= S0_MAX_STEM) return 0;\n",
    "    for (i = 0u; i < len; ++i) {\n",
    "        unsigned char c = (unsigned char)s[i];\n",
    "        if (!isalnum(c) && c != '_') return 0;\n",
    "    }\n",
    "    return 1;\n",
    "}\n",
    "\n",
    "static int s0_wasm_valid_path_arg(const char *p, int reject_dash) {\n",
    "    size_t i = 0u, n = 0u, seg_st = 0u;\n",
    "    int has_slash = 0, has_bslash = 0;\n",
    "    if (!p || p[0] == '\\0' || s0_path_has_bad_chars(p)) return 0;\n",
    "    n = strlen(p);\n",
    "    if (s0_wasm_is_ws(p[0]) || s0_wasm_is_ws(p[n - 1u])) return 0;\n",
    "    if (reject_dash && p[0] == '-') return 0;\n",
    "    if (s0_wasm_has_traversal(p)) return 0;\n",
    "    for (i = 0u; i <= n; ++i) {\n",
    "        if (i < n && p[i] == '/') has_slash = 1;\n",
    "        if (i < n && p[i] == '\\\\') has_bslash = 1;\n",
    "        if (i == n || p[i] == '/' || p[i] == '\\\\') {\n",
    "            size_t slen = i - seg_st;\n",
    "            if (slen > 0u) {\n",
    "                size_t k = 0u;\n",
    "                int all_ws = 1;\n",
    "                for (k = 0u; k < slen; ++k) if (!s0_wasm_is_ws(p[seg_st + k])) { all_ws = 0; break; }\n",
    "                if (all_ws || s0_is_windows_reserved_stem(p + seg_st, slen)) return 0;\n",
    "            }\n",
    "            seg_st = i + 1u;\n",
    "        }\n",
    "    }\n",
    "    if (has_slash && has_bslash) return 0;\n",
    "    return 1;\n",
    "}\n",
    "\n",
    "static void s0_wasm_kebab(const char *in, char *out, size_t cap) {\n",
    "    size_t i = 0u;\n",
    "    if (!out || cap == 0u) return;\n",
    "    while (in[i] != '\\0' && i + 1u < cap) {\n",
    "        char c = in[i];\n",
    "        if (c == '_') out[i] = '-';\n",
    "        else out[i] = (char)tolower((unsigned char)c);\n",
    "        ++i;\n",
    "    }\n",
    "    out[i] = '\\0';\n",
    "}\n",
    "\n",
    "static void s0_wasm_stem_from_path(const char *path, char *out, size_t cap) {\n",
    "    const char *base = path, *p = path;\n",
    "    size_t n = 0u;\n",
    "    while (*p != '\\0') { if (*p == '/' || *p == '\\\\') base = p + 1; ++p; }\n",
    "    n = strlen(base);\n",
    "    if (n > 3u && strcmp(base + n - 3u, \".sn\") == 0) n -= 3u;\n",
    "    if (n >= cap) n = cap - 1u;\n",
    "    if (n > 0u) memcpy(out, base, n);\n",
    "    out[n] = '\\0';\n",
    "}\n",
    "\n",
    "static const char *s0_wasm_wit_ty(const srx_lex__SrcBuf_t *src, uint32_t st, uint32_t ln) {\n",
    "    char t[32];\n",
    "    s0_wasm_slice_str(src, st, ln, t, sizeof(t));\n",
    "    if (strcmp(t, \"Bool\") == 0) return \"bool\";\n",
    "    if (strcmp(t, \"U8\") == 0) return \"u8\";\n",
    "    if (strcmp(t, \"U16\") == 0) return \"u16\";\n",
    "    if (strcmp(t, \"U32\") == 0) return \"u32\";\n",
    "    if (strcmp(t, \"U64\") == 0) return \"u64\";\n",
    "    if (strcmp(t, \"I8\") == 0) return \"s8\";\n",
    "    if (strcmp(t, \"I16\") == 0) return \"s16\";\n",
    "    if (strcmp(t, \"I32\") == 0) return \"s32\";\n",
    "    if (strcmp(t, \"I64\") == 0) return \"s64\";\n",
    "    return \"u32\";\n",
    "}\n",
    "\n",
    "static int s0_wasm_render_wit(\n",
    "    const srx_lex__SrcBuf_t *src, const srx_parse__AstBuf_t *ast,\n",
    "    const char *crate_name, const S0WasmOpts *opts, S0FxBuf *out\n",
    ") {\n",
    "    char pkg[S0_MAX_STEM]; uint32_t fi = 0u, j = 0u;\n",
    "    s0_wasm_kebab(crate_name, pkg, sizeof(pkg));\n",
    "    if (!s0_fx_puts(out, \"// Generated by srx-sn Backend Tier 2 (WASI 0.3).\\n\")\n",
    "        || !s0_fx_puts(out, \"// sharbh-core: sharbh:core@2.0.0\\npackage shulni:\")\n",
    "        || !s0_fx_puts(out, pkg) || !s0_fx_puts(out, \"@0.3.0;\\n\\nworld \")\n",
    "        || !s0_fx_puts(out, pkg) || !s0_fx_puts(out, \" {\\n\")) return 0;\n",
    "    for (fi = 0u; fi < ast->fn_count && fi < S0_WASM_MAX_FNS; ++fi) {\n",
    "        if (ast->fn_gen_ord[fi] != 0u || !ast->fn_is_extern[fi]) continue;\n",
    "        { char fn_n[S0_MAX_STEM]; const char *ns = s0_wasm_eff_ns(ast->fn_eff_mask[fi]);\n",
    "          s0_wasm_slice_str(src, ast->fn_name_st[fi], ast->fn_name_ln[fi], fn_n, sizeof(fn_n));\n",
    "          if (!s0_fx_puts(out, \"  import \") || !s0_fx_puts(out, ns) || !s0_fx_puts(out, \"; // \") || !s0_fx_puts(out, fn_n) || !s0_fx_puts(out, \"\\n\")) return 0; }\n",
    "    }\n",
    "    for (fi = 0u; fi < ast->fn_count && fi < S0_WASM_MAX_FNS; ++fi) {\n",
    "        char fn_n[S0_MAX_STEM], kn[S0_MAX_STEM]; const char *en = fn_n; size_t pl = strlen(opts->strip_prefix);\n",
    "        if (ast->fn_gen_ord[fi] != 0u || ast->fn_is_extern[fi] || !ast->fn_is_pub[fi]) continue;\n",
    "        s0_wasm_slice_str(src, ast->fn_name_st[fi], ast->fn_name_ln[fi], fn_n, sizeof(fn_n));\n",
    "        if (!s0_wasm_is_root_selected(opts, fn_n)) continue;\n",
    "        if (pl > 0u && strncmp(fn_n, opts->strip_prefix, pl) == 0 && fn_n[pl] != '\\0') en = fn_n + pl;\n",
    "        s0_wasm_kebab(en, kn, sizeof(kn));\n",
    "        if (!s0_fx_puts(out, \"  export \") || !s0_fx_puts(out, kn) || !s0_fx_puts(out, \": func(\")) return 0;\n",
    "        for (j = 0u; j < ast->fn_p_cnt[fi]; ++j) {\n",
    "            uint32_t gp = ast->fn_p_st[fi] + j; char pn[S0_MAX_STEM], pk[S0_MAX_STEM];\n",
    "            if (j > 0u && !s0_fx_puts(out, \", \")) return 0;\n",
    "            s0_wasm_slice_str(src, ast->p_name_st[gp], ast->p_name_ln[gp], pn, sizeof(pn));\n",
    "            s0_wasm_kebab(pn, pk, sizeof(pk));\n",
    "            if (!s0_fx_puts(out, pk) || !s0_fx_puts(out, \": \") || !s0_fx_puts(out, s0_wasm_wit_ty(src, ast->p_ty_st[gp], ast->p_ty_ln[gp]))) return 0;\n",
    "        }\n",
    "        if (!s0_fx_puts(out, \")\")) return 0;\n",
    "        if (!ast->fn_ret_is_unit[fi] && ast->fn_ret_ty_ln[fi] > 0u\n",
    "            && s0_wasm_valtype(src, ast->fn_ret_ty_st[fi], ast->fn_ret_ty_ln[fi], 0) != 0u) {\n",
    "            if (!s0_fx_puts(out, \" -> \") || !s0_fx_puts(out, s0_wasm_wit_ty(src, ast->fn_ret_ty_st[fi], ast->fn_ret_ty_ln[fi]))) return 0;\n",
    "        }\n",
    "        if (!s0_fx_puts(out, \";\\n\")) return 0;\n",
    "    }\n",
    "    return s0_fx_puts(out, \"}\\n\");\n",
    "}\n",
    "\n",
    "static int s0_wasm_render_map(\n",
    "    const char *file_path, const char *src_hash, const S0WasmOpts *opts,\n",
    "    const S0WasmEntry *entries, size_t cnt, S0FxBuf *out\n",
    ") {\n",
    "    size_t i = 0u;\n",
    "    const char *safe_fp = s0_scrub_k_inv_12(file_path, strlen(file_path)) ? file_path : \"[REDACTED:K-INV-12]\";\n",
    "    if (!s0_fx_puts(out, \"schema_version: 1\\ntarget: \\\"wasm32-wasi-0.3\\\"\\nhost_preset: \\\"\")\n",
    "        || !s0_fx_puts(out, opts->preset_name)\n",
    "        || !s0_fx_puts(out, \"\\\"\\nmax_mem_pages: \") || !s0_fx_put_u64(out, (uint64_t)opts->max_mem_pages)\n",
    "        || !s0_fx_puts(out, \"\\nfile: \") || !s0_fx_put_json_str(out, safe_fp, strlen(safe_fp))\n",
    "        || !s0_fx_puts(out, \"\\nsource_hash: \\\"\") || !s0_fx_puts(out, src_hash)\n",
    "        || !s0_fx_puts(out, \"\\\"\\nentries:\\n\")) return 0;\n",
    "    for (i = 0u; i < cnt; ++i) {\n",
    "        const S0WasmEntry *e = &entries[i];\n",
    "        if (!s0_fx_puts(out, \"  - fn_path: \") || !s0_fx_put_json_str(out, e->fn_path, strlen(e->fn_path))\n",
    "            || !s0_fx_puts(out, \"\\n    wasm_export: \") || !s0_fx_put_json_str(out, e->wasm_export, strlen(e->wasm_export))\n",
    "            || !s0_fx_puts(out, \"\\n    wasm_func_index: \") || !s0_fx_put_u64(out, (uint64_t)e->wasm_func_index)\n",
    "            || !s0_fx_puts(out, \"\\n    wasm_code_offset: \") || !s0_fx_put_u64(out, (uint64_t)e->wasm_code_offset)\n",
    "            || !s0_fx_puts(out, \"\\n    wasm_code_len: \") || !s0_fx_put_u64(out, (uint64_t)e->wasm_code_len)\n",
    "            || !s0_fx_puts(out, \"\\n    line: \") || !s0_fx_put_u64(out, (uint64_t)e->line)\n",
    "            || !s0_fx_puts(out, \"\\n    col: \") || !s0_fx_put_u64(out, (uint64_t)e->col)\n",
    "            || !s0_fx_puts(out, \"\\n    body_hash: \\\"\") || !s0_fx_puts(out, e->body_hash) || !s0_fx_puts(out, \"\\\"\\n\")) return 0;\n",
    "    }\n",
    "    return 1;\n",
    "}\n",
    "\n",
    "static int s0_wasm_parse_roots(const char *csv, S0WasmOpts *opts) {\n",
    "    size_t i = 0u, n = csv ? strlen(csv) : 0u;\n",
    "    if (n == 0u) return 0;\n",
    "    while (i <= n) {\n",
    "        size_t st = i, ln = 0u;\n",
    "        while (i < n && csv[i] != ',') ++i;\n",
    "        ln = i - st;\n",
    "        if (!s0_wasm_valid_ident(csv + st, ln) || opts->export_root_cnt >= 16u) return 0;\n",
    "        memcpy(opts->export_roots[opts->export_root_cnt], csv + st, ln);\n",
    "        opts->export_roots[opts->export_root_cnt][ln] = '\\0';\n",
    "        opts->export_root_cnt++;\n",
    "        if (i == n) break;\n",
    "        ++i;\n",
    "    }\n",
    "    return opts->export_root_cnt > 0u;\n",
    "}\n",
    "\n",
    "static int s0_wasm_write_artifacts(\n",
    "    const char *out_dir, const char *stem, const S0WasmBuf *wasm,\n",
    "    const S0FxBuf *wit, const S0FxBuf *map\n",
    ") {\n",
    "    char p[S0_MAX_PATH], fn[S0_MAX_STEM + 20u];\n",
    "    size_t sl = strlen(stem), k = 0u;\n",
    "    if (sl == 0u || sl + 16u >= sizeof(fn) || s0_path_has_bad_chars(stem)) return 3;\n",
    "    if (s0_is_windows_reserved_stem(stem, sl) || stem[0] == ' ' || stem[0] == '.'\n",
    "        || stem[sl - 1u] == ' ' || stem[sl - 1u] == '.') return 3;\n",
    "    for (k = 0u; k < sl; ++k) if (stem[k] == '/' || stem[k] == '\\\\' || stem[k] == ':') return 3;\n",
    "    if (!s0_wasm_check_ancestors_nofollow(out_dir) || s0_is_symlink_path(out_dir)\n",
    "        || !s0_mkdir_p_nosymlink(out_dir) || !s0_check_path_nofollow(out_dir, 1)) return 3;\n",
    "    memcpy(fn, stem, sl); memcpy(fn + sl, \".wasm\", 6u);\n",
    "    if (!s0_join_path(p, sizeof(p), out_dir, fn) || s0_is_symlink_path(p) || s0_is_dir_nosymlink(p)\n",
    "        || s0_write_file(p, wasm->data, wasm->len) != 0) return 3;\n",
    "    memcpy(fn + sl, \".wit\", 5u);\n",
    "    if (!s0_join_path(p, sizeof(p), out_dir, fn) || s0_is_symlink_path(p) || s0_is_dir_nosymlink(p)\n",
    "        || s0_write_file(p, (const uint8_t *)wit->data, wit->len) != 0) return 3;\n",
    "    memcpy(fn + sl, \".wasm.map.yaml\", 15u);\n",
    "    if (!s0_join_path(p, sizeof(p), out_dir, fn) || s0_is_symlink_path(p) || s0_is_dir_nosymlink(p)\n",
    "        || s0_write_file(p, (const uint8_t *)map->data, map->len) != 0) return 3;\n",
    "    return 0;\n",
    "}\n",
    "\n",
    "static int s0_wasm_cli_common(int argc, char **argv, int is_pkg) {\n",
    "    const char *out_dir = NULL, *depot_dir = NULL, *inputs[32];\n",
    "    size_t in_cnt = 0u, i = 0u;\n",
    "    int locked = 0, is_mcu = 0, prof_set = 0, ctr_set = 0, pre_set = 0, strip_set = 0, lock_err = 0, rc = 0;\n",
    "    S0WasmOpts opts; memset(&opts, 0, sizeof(opts));\n",
    "    opts.max_mem_pages = 256u; s0_copy_str(opts.preset_name, sizeof(opts.preset_name), \"desktop-cli\");\n",
    "    for (i = 2u; i < (size_t)argc; ++i) {\n",
    "        const char *a = argv[i];\n",
    "        if (strcmp(a, \"--out-dir\") == 0) {\n",
    "            if (out_dir || i + 1u >= (size_t)argc || !s0_wasm_valid_path_arg(argv[i + 1u], 1)) return 3;\n",
    "            out_dir = argv[++i];\n",
    "        } else if (is_pkg && strcmp(a, \"--locked\") == 0) {\n",
    "            if (locked) return 3;\n",
    "            locked = 1;\n",
    "        } else if (is_pkg && strcmp(a, \"--depot\") == 0) {\n",
    "            if (depot_dir || i + 1u >= (size_t)argc || !s0_wasm_valid_path_arg(argv[i + 1u], 1)) return 3;\n",
    "            depot_dir = argv[++i];\n",
    "        } else if (is_pkg && strncmp(a, \"--depot=\", 8u) == 0) {\n",
    "            if (depot_dir || !s0_wasm_valid_path_arg(a + 8u, 1)) return 3;\n",
    "            depot_dir = a + 8u;\n",
    "        } else if (strcmp(a, \"--profile\") == 0) {\n",
    "            const char *pv = NULL;\n",
    "            if (prof_set || i + 1u >= (size_t)argc || s0_path_has_bad_chars(argv[i + 1u])) return 3;\n",
    "            pv = argv[++i]; prof_set = 1;\n",
    "            if (strcmp(pv, \"host\") == 0 || strcmp(pv, \"HostOsSlab\") == 0) is_mcu = 0;\n",
    "            else if (strcmp(pv, \"mcu\") == 0 || strcmp(pv, \"rp2350\") == 0 || strcmp(pv, \"McuStaticVault\") == 0 || strcmp(pv, \"McuRp2350\") == 0) is_mcu = 1;\n",
    "            else return 3;\n",
    "        } else if (strcmp(a, \"--contracts\") == 0 || strncmp(a, \"--contracts=\", 12u) == 0) {\n",
    "            const char *cv = (a[11] == '=') ? (a + 12u) : ((i + 1u < (size_t)argc) ? argv[++i] : NULL);\n",
    "            if (ctr_set || !cv || s0_path_has_bad_chars(cv)) return 3;\n",
    "            ctr_set = 1;\n",
    "            if (strcmp(cv, \"trap\") == 0) opts.trap_contracts = 1;\n",
    "            else if (strcmp(cv, \"erase\") == 0) opts.trap_contracts = 0;\n",
    "            else return 3;\n",
    "        } else if (strcmp(a, \"--preset\") == 0 || strncmp(a, \"--preset=\", 9u) == 0) {\n",
    "            const char *pv = (a[8] == '=') ? (a + 9u) : ((i + 1u < (size_t)argc) ? argv[++i] : NULL);\n",
    "            if (pre_set || !pv || s0_path_has_bad_chars(pv)) return 3;\n",
    "            pre_set = 1;\n",
    "            if (strcmp(pv, \"sbc-tight\") == 0) { opts.max_mem_pages = 128u; s0_copy_str(opts.preset_name, sizeof(opts.preset_name), \"sbc-tight\"); }\n",
    "            else if (strcmp(pv, \"desktop-cli\") == 0) { opts.max_mem_pages = 256u; s0_copy_str(opts.preset_name, sizeof(opts.preset_name), \"desktop-cli\"); }\n",
    "            else return 3;\n",
    "        } else if (strcmp(a, \"--debug-info\") == 0) {\n",
    "            if (opts.debug_info) return 3;\n",
    "            opts.debug_info = 1;\n",
    "        } else if (strcmp(a, \"--eval-v1\") == 0) {\n",
    "            if (opts.eval_v1) return 3;\n",
    "            opts.eval_v1 = 1;\n",
    "        } else if (strcmp(a, \"--studio-v1\") == 0) {\n",
    "            if (opts.studio_v1) return 3;\n",
    "            opts.studio_v1 = 1;\n",
    "        } else if (strcmp(a, \"--export-roots\") == 0 || strncmp(a, \"--export-roots=\", 15u) == 0) {\n",
    "            const char *rv = (a[14] == '=') ? (a + 15u) : ((i + 1u < (size_t)argc) ? argv[++i] : NULL);\n",
    "            if (!rv || s0_path_has_bad_chars(rv) || !s0_wasm_parse_roots(rv, &opts)) return 3;\n",
    "        } else if (strcmp(a, \"--strip-export-prefix\") == 0 || strncmp(a, \"--strip-export-prefix=\", 22u) == 0) {\n",
    "            const char *sv = (a[21] == '=') ? (a + 22u) : ((i + 1u < (size_t)argc) ? argv[++i] : NULL);\n",
    "            if (strip_set || !sv || s0_path_has_bad_chars(sv) || !s0_wasm_valid_ident(sv, strlen(sv))) return 3;\n",
    "            strip_set = 1; s0_copy_str(opts.strip_prefix, sizeof(opts.strip_prefix), sv);\n",
    "        } else if (a[0] == '-') {\n",
    "            return 3;\n",
    "        } else {\n",
    "            if (!s0_wasm_valid_path_arg(a, 0) || in_cnt >= 32u) return 3;\n",
    "            if (is_pkg && in_cnt > 0u) return 3;\n",
    "            inputs[in_cnt++] = a;\n",
    "        }\n",
    "    }\n",
    "    if (!out_dir || in_cnt == 0u) return 3;\n",
    "    if (depot_dir && (!s0_wasm_check_ancestors_nofollow(depot_dir) || s0_is_symlink_path(depot_dir) || s0_is_regular_file(depot_dir))) return 3;\n",
    "    for (i = 0u; i < in_cnt; ++i) {\n",
    "        srx_lex__SrcBuf_t *src = (srx_lex__SrcBuf_t *)calloc(1u, sizeof(*src));\n",
    "        srx_lex__TokBuf_t *toks = (srx_lex__TokBuf_t *)calloc(1u, sizeof(*toks));\n",
    "        srx_parse__AstBuf_t *ast = (srx_parse__AstBuf_t *)calloc(1u, sizeof(*ast));\n",
    "        srx_emit__OutBuf_t *out = (srx_emit__OutBuf_t *)calloc(1u, sizeof(*out));\n",
    "        S0WasmEntry *entries = (S0WasmEntry *)calloc(S0_WASM_MAX_FNS, sizeof(*entries));\n",
    "        S0WasmBuf wb; S0FxBuf wit, map; size_t ecnt = 0u; char stem[S0_MAX_STEM], src_hash[65];\n",
    "        memset(&wb, 0, sizeof(wb)); memset(&wit, 0, sizeof(wit)); memset(&map, 0, sizeof(map)); stem[0] = '\\0';\n",
    "        if (!src || !toks || !ast || !out || !entries) { rc = 4; goto iter_done; }\n",
    "        if (!is_pkg) {\n",
    "            if (!s0_check_path_nofollow(inputs[i], 0) || !s0_append_file(src, inputs[i]) || src->len == 0u) { rc = 3; goto iter_done; }\n",
    "            s0_wasm_stem_from_path(inputs[i], stem, sizeof(stem));\n",
    "        } else {\n",
    "            if (!s0_wasm_check_ancestors_nofollow(inputs[i]) || s0_is_symlink_path(inputs[i])\n",
    "                || !s0_load_pkg_bundle(inputs[i], depot_dir, locked, 0, 1, is_mcu, &lock_err, stem, sizeof(stem), src) || src->len == 0u) {\n",
    "                rc = lock_err ? 7 : 3; goto iter_done;\n",
    "            }\n",
    "        }\n",
    "        if (is_mcu && (size_t)src->len < sizeof(src->bytes)) {\n",
    "            src->bytes[src->len] = 0u;\n",
    "            if (!s0_check_caps_and_mcu((const char *)src->bytes, 0, 0xFFFFFFFFu, 1, 1)) { rc = 1; goto iter_done; }\n",
    "        }\n",
    "        if (s0_compile_buf(src, toks, ast, out, 0) != 0) { rc = 1; goto iter_done; }\n",
    "        s0_sha256_hex_buf(src->bytes, (size_t)src->len, src_hash);\n",
    "        rc = s0_wasm_emit_module(src, ast, &opts, &wb, entries, &ecnt);\n",
    "        if (rc != 0) goto iter_done;\n",
    "        if (!s0_wasm_render_wit(src, ast, stem, &opts, &wit) || !s0_wasm_render_map(inputs[i], src_hash, &opts, entries, ecnt, &map)) { rc = 3; goto iter_done; }\n",
    "        rc = s0_wasm_write_artifacts(out_dir, stem, &wb, &wit, &map);\n",
    "iter_done:\n",
    "        s0_wb_free(&wb); s0_fx_buf_free(&wit); s0_fx_buf_free(&map);\n",
    "        free(src); free(toks); free(ast); free(out); free(entries);\n",
    "        if (rc != 0) return rc;\n",
    "    }\n",
    "    return 0;\n",
    "}\n",
    "\n",
    "static int s0_cmd_emit_wasm(int argc, char **argv) { return s0_wasm_cli_common(argc, argv, 0); }\n",
    "static int s0_cmd_pkg_emit_wasm(int argc, char **argv) { return s0_wasm_cli_common(argc, argv, 1); }\n",
    "\n",
);

pub(crate) fn smoke_test_native_wasm(repo_root: &Path, bin_path: &Path) -> Result<(), String> {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp = std::env::temp_dir().join(format!(
        "sn-xtask-native-wasm-smoke-{}-{nanos}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&tmp);
    crate::ensure_safe_dir_nofollow(&tmp)?;
    let res = (|| -> Result<(), String> {
        let out_dir = tmp.join("out");
        let rules = repo_root.join("wave1/lint/rules.sn");
        let st = Command::new(bin_path)
            .args(["emit-wasm", "--out-dir"])
            .arg(&out_dir)
            .arg(&rules)
            .output()
            .map_err(|e| format!("Failed spawning emit-wasm rules: {e}"))?;
        if st.status.code() != Some(0) {
            return Err(format!(
                "emit-wasm rules exited {:?}: {}",
                st.status.code(),
                crate::verify::sanitize_stderr_snippet(&st.stderr)
            ));
        }
        let wasm_bytes = fs::read(out_dir.join("rules.wasm")).map_err(|e| e.to_string())?;
        let exps = crate::studio_wasm::parse_wasm_exports(&wasm_bytes)?;
        if !exps.iter().any(|(n, k)| n == "memory" && *k == 0x02)
            || !exps.iter().any(|(_, k)| *k == 0x00)
        {
            return Err(format!("rules.wasm missing expected exports: {exps:?}"));
        }
        let wit = fs::read_to_string(out_dir.join("rules.wit")).map_err(|e| e.to_string())?;
        if !wit.contains("sharbh:core@2.0.0") || !wit.contains("package shulni:rules@0.3.0;") {
            return Err(format!("rules.wit unexpected: {wit}"));
        }
        let map_p = out_dir.join("rules.wasm.map.yaml");
        let map = fs::read_to_string(&map_p).map_err(|e| e.to_string())?;
        if !map.contains("schema_version: 1") || !map.contains("target: \"wasm32-wasi-0.3\"") {
            return Err(format!("rules.wasm.map.yaml unexpected: {map}"));
        }
        let mt = Command::new(bin_path)
            .args(["map-trap", "--map"])
            .arg(&map_p)
            .args(["--func-index", "0"])
            .output()
            .map_err(|e| format!("Failed spawning map-trap on wasm map: {e}"))?;
        if mt.status.code() != Some(0) {
            return Err(format!(
                "map-trap wasm map exited {:?}: {}",
                mt.status.code(),
                crate::verify::sanitize_stderr_snippet(&mt.stderr)
            ));
        }

        // Preset + contracts + debug-info.
        let sample = tmp.join("sample.sn");
        crate::write_atomic_nofollow(
            &sample,
            b"pub fn add_checked(a: U32, b: U32) -> U32 ! {} requires a < 100 else 0 { a + b }\n",
        )?;
        let dbg_dir = tmp.join("dbg");
        let st2 = Command::new(bin_path)
            .args([
                "emit-wasm",
                "--preset",
                "sbc-tight",
                "--contracts",
                "trap",
                "--debug-info",
                "--out-dir",
            ])
            .arg(&dbg_dir)
            .arg(&sample)
            .output()
            .map_err(|e| format!("Failed spawning emit-wasm sbc-tight: {e}"))?;
        if st2.status.code() != Some(0) {
            return Err(format!(
                "emit-wasm sbc-tight exited {:?}",
                st2.status.code()
            ));
        }
        let s_wasm = fs::read(dbg_dir.join("sample.wasm")).map_err(|e| e.to_string())?;
        let _ = crate::studio_wasm::parse_wasm_exports(&s_wasm)?;
        if !s_wasm.windows(11).any(|w| w == b".debug_info") {
            return Err("sample.wasm missing .debug_info section".to_owned());
        }
        let s_map =
            fs::read_to_string(dbg_dir.join("sample.wasm.map.yaml")).map_err(|e| e.to_string())?;
        if !s_map.contains("host_preset: \"sbc-tight\"") || !s_map.contains("max_mem_pages: 128") {
            return Err(format!("sample.wasm.map.yaml preset unexpected: {s_map}"));
        }

        // Package emit-wasm.
        let pkg_dir = tmp.join("pkg");
        let sharbh = repo_root.join("stdlib/sharbh-core/sn.toml");
        let st3 = Command::new(bin_path)
            .args([
                "pkg-emit-wasm",
                "--profile",
                "host",
                "--locked",
                "--out-dir",
            ])
            .arg(&pkg_dir)
            .arg(&sharbh)
            .output()
            .map_err(|e| format!("Failed spawning pkg-emit-wasm sharbh-core: {e}"))?;
        if st3.status.code() != Some(0) {
            return Err(format!(
                "pkg-emit-wasm sharbh-core exited {:?}: {}",
                st3.status.code(),
                crate::verify::sanitize_stderr_snippet(&st3.stderr)
            ));
        }
        let p_wasm = fs::read(pkg_dir.join("sharbh_core.wasm")).map_err(|e| e.to_string())?;
        let _ = crate::studio_wasm::parse_wasm_exports(&p_wasm)?;

        // Studio v1 exact 9 exports (memory + 8 studio_* functions).
        let st_dir = tmp.join("studio");
        let st4 = Command::new(bin_path)
            .args(["emit-wasm", "--studio-v1", "--out-dir"])
            .arg(&st_dir)
            .arg(&sample)
            .output()
            .map_err(|e| format!("Failed spawning emit-wasm --studio-v1: {e}"))?;
        if st4.status.code() != Some(0) {
            return Err(format!(
                "emit-wasm --studio-v1 exited {:?}",
                st4.status.code()
            ));
        }
        let stu_wasm = fs::read(st_dir.join("sample.wasm")).map_err(|e| e.to_string())?;
        let stu_exp = crate::studio_wasm::parse_wasm_exports(&stu_wasm)?;
        if stu_exp.len() != 9
            || !stu_exp.iter().any(|(n, _)| n == "studio_init")
            || !stu_exp.iter().any(|(n, _)| n == "studio_status_len")
        {
            return Err(format!("studio-v1 exports unexpected: {stu_exp:?}"));
        }

        // Fail-closed guards.
        let crypto = tmp.join("crypto.sn");
        crate::write_atomic_nofollow(&crypto, b"@crypto_leaf\npub fn c() -> U32 ! {} { 0 }\n")?;
        for (args, exp_code, label) in [
            (
                vec![
                    "emit-wasm",
                    "--out-dir",
                    "a",
                    "--out-dir",
                    "b",
                    "wave1/lint/rules.sn",
                ],
                3,
                "dup out-dir",
            ),
            (
                vec![
                    "emit-wasm",
                    "--preset",
                    "invalid",
                    "--out-dir",
                    "a",
                    "wave1/lint/rules.sn",
                ],
                3,
                "bad preset",
            ),
            (
                vec!["emit-wasm", "wave1/lint/rules.sn"],
                3,
                "missing out-dir",
            ),
            (
                vec!["emit-wasm", "--out-dir", "../escape", "wave1/lint/rules.sn"],
                3,
                "traversal out-dir",
            ),
            (
                vec!["emit-wasm", "--out-dir", " -evil", "wave1/lint/rules.sn"],
                3,
                "padded dash out-dir",
            ),
            (
                vec![
                    "emit-wasm",
                    "--out-dir",
                    r"dir/sub\out",
                    "wave1/lint/rules.sn",
                ],
                3,
                "mixed sep out-dir",
            ),
            (
                vec!["emit-wasm", "--out-dir", "CON", "wave1/lint/rules.sn"],
                3,
                "reserved out-dir",
            ),
            (
                vec![
                    "emit-wasm",
                    "--export-roots",
                    "a,,b",
                    "--out-dir",
                    "a",
                    "wave1/lint/rules.sn",
                ],
                3,
                "empty export root",
            ),
            (
                vec![
                    "emit-wasm",
                    "--export-roots",
                    "bad;root",
                    "--out-dir",
                    "a",
                    "wave1/lint/rules.sn",
                ],
                3,
                "invalid export root",
            ),
            (
                vec![
                    "emit-wasm",
                    "--strip-export-prefix",
                    "bad;pfx",
                    "--out-dir",
                    "a",
                    "wave1/lint/rules.sn",
                ],
                3,
                "invalid strip prefix",
            ),
        ] {
            let out = Command::new(bin_path)
                .args(&args)
                .output()
                .map_err(|e| format!("Failed spawning {label}: {e}"))?;
            if out.status.code() != Some(exp_code) {
                return Err(format!(
                    "{label} exited {:?}, expected {exp_code}",
                    out.status.code()
                ));
            }
        }
        let sec_dir = tmp.join("ghp_canary123456");
        crate::ensure_safe_dir_nofollow(&sec_dir)?;
        let sec_in = sec_dir.join("secret_in.sn");
        crate::write_atomic_nofollow(&sec_in, b"pub fn ok() -> U32 ! {} { 1 }\n")?;
        let sec_out = tmp.join("sec_out");
        let sec_st = Command::new(bin_path)
            .args(["emit-wasm", "--out-dir"])
            .arg(&sec_out)
            .arg(&sec_in)
            .output()
            .map_err(|e| format!("Failed spawning K-INV-12 emit-wasm: {e}"))?;
        if sec_st.status.code() != Some(0) {
            return Err(format!(
                "K-INV-12 emit-wasm exited {:?}",
                sec_st.status.code()
            ));
        }
        let sec_map = fs::read_to_string(sec_out.join("secret_in.wasm.map.yaml"))
            .map_err(|e| e.to_string())?;
        if sec_map.contains("ghp_canary123456") || !sec_map.contains("[REDACTED:K-INV-12]") {
            return Err(format!("K-INV-12 map redaction failed: {sec_map}"));
        }
        #[cfg(unix)]
        {
            let sym_dir = tmp.join("sym_dir");
            std::os::unix::fs::symlink(&tmp, &sym_dir).map_err(|e| e.to_string())?;
            for (label, args) in [
                (
                    "symlink input ancestor",
                    vec![
                        "emit-wasm".to_owned(),
                        "--out-dir".to_owned(),
                        tmp.join("sym_ok").to_string_lossy().into_owned(),
                        sym_dir.join("sample.sn").to_string_lossy().into_owned(),
                    ],
                ),
                (
                    "symlink out-dir ancestor",
                    vec![
                        "emit-wasm".to_owned(),
                        "--out-dir".to_owned(),
                        sym_dir.join("out").to_string_lossy().into_owned(),
                        sample.to_string_lossy().into_owned(),
                    ],
                ),
            ] {
                let so = Command::new(bin_path)
                    .args(&args)
                    .output()
                    .map_err(|e| format!("Failed spawning {label}: {e}"))?;
                if so.status.code() != Some(3) {
                    return Err(format!("{label} exited {:?}, expected 3", so.status.code()));
                }
            }
        }
        let cry_out = Command::new(bin_path)
            .args(["emit-wasm", "--out-dir"])
            .arg(&dbg_dir)
            .arg(&crypto)
            .output()
            .map_err(|e| format!("Failed spawning crypto_leaf emit-wasm: {e}"))?;
        if cry_out.status.code() != Some(1) {
            return Err(format!(
                "crypto_leaf emit-wasm exited {:?}, expected 1",
                cry_out.status.code()
            ));
        }
        Ok(())
    })();
    let _ = fs::remove_dir_all(&tmp);
    res
}

#[cfg(test)]
mod tests {
    use super::WASM_CLI_C_SRC;

    #[test]
    fn wasm_cli_covers_commands_wit_map_and_stays_safe() {
        for needle in [
            "s0_cmd_emit_wasm",
            "s0_cmd_pkg_emit_wasm",
            "s0_wasm_check_ancestors_nofollow",
            "s0_wasm_valid_ident",
            "s0_scrub_k_inv_12",
            "sharbh:core@2.0.0",
            "wasm32-wasi-0.3",
            "sbc-tight",
            "desktop-cli",
        ] {
            assert!(WASM_CLI_C_SRC.contains(needle), "missing {needle}");
        }
        assert!(!WASM_CLI_C_SRC.contains("snprintf("));
        assert!(!WASM_CLI_C_SRC.contains("strncpy"));
        assert!(!WASM_CLI_C_SRC.contains("realpath"));
        assert!(!WASM_CLI_C_SRC.contains("FindFirstFileA"));
    }
}
