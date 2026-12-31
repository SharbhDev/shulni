//! Native self-hosted `srx-sn` CLI driver and `cargo xtask compiler build-native` (`ADR-0009`).

use crate::cc_driver::{CStd, CcDriver, CcToolchain};
use crate::compiler_seed::SeedScale;
use crate::compiler_seed_scale::HOST_STAGE2_LIB_SN;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const NATIVE_BUILD_REL: &str = "target/srx-sn-native-build";
const NATIVE_STAMP_NAME: &str = "native.stamp";
const MAX_NATIVE_SOURCE_BYTES: u64 = 4 * 1024 * 1024;

/// Returns the standalone strict ISO `C11 ∩ C23` CLI driver appended to `stage0_selfhost.c`.
///
/// Supports `--version`/`-V`, `check`, `emit-c11`/`emit-c23`, `pkg-check`, and
/// `pkg-emit-c11`/`pkg-emit-c23`, and enforces `SRX_SN_BACKEND=rust` exit code `4`.
pub fn stage0_selfhost_cli_driver_c_source() -> &'static str {
    concat!(
        "#include <ctype.h>\n",
        "#include <stdint.h>\n",
        "#include <stdio.h>\n",
        "#include <stdlib.h>\n",
        "#include <string.h>\n",
        "#ifdef _WIN32\n",
        "#include <fcntl.h>\n",
        "#include <io.h>\n",
        "#include <windows.h>\n",
        "#else\n",
        "#include <dirent.h>\n",
        "#include <sys/stat.h>\n",
        "#endif\n",
        "\n",
        "#define S0_MAX_PATH 4096u\n",
        "#define S0_MAX_MODS 64u\n",
        "#define S0_MAX_DEPS 32u\n",
        "#define S0_MAX_STEM 128u\n",
        "#define S0_MAX_VISITED 64u\n",
        "#define S0_MAX_TOML 65536u\n",
        "\n",
        "static int s0_is_regular_file(const char *path) {\n",
        "#ifdef _WIN32\n",
        "    DWORD attrs = GetFileAttributesA(path);\n",
        "    if (attrs == INVALID_FILE_ATTRIBUTES) return 0;\n",
        "    if ((attrs & FILE_ATTRIBUTE_DIRECTORY) != 0u) return 0;\n",
        "    if ((attrs & FILE_ATTRIBUTE_REPARSE_POINT) != 0u) return 0;\n",
        "    return 1;\n",
        "#else\n",
        "    struct stat st;\n",
        "    if (lstat(path, &st) != 0) return 0;\n",
        "    return S_ISREG(st.st_mode);\n",
        "#endif\n",
        "}\n",
        "\n",
        "static int s0_is_symlink_path(const char *path) {\n",
        "#ifdef _WIN32\n",
        "    DWORD attrs = GetFileAttributesA(path);\n",
        "    if (attrs == INVALID_FILE_ATTRIBUTES) return 0;\n",
        "    return (attrs & FILE_ATTRIBUTE_REPARSE_POINT) != 0u;\n",
        "#else\n",
        "    struct stat st;\n",
        "    if (lstat(path, &st) != 0) return 0;\n",
        "    return S_ISLNK(st.st_mode);\n",
        "#endif\n",
        "}\n",
        "\n",
        "static const char *s0_skip_ws(const char *p) {\n",
        "    while (*p == ' ' || *p == '\\t' || *p == '\\r' || *p == '\\n') ++p;\n",
        "    return p;\n",
        "}\n",
        "\n",
        "static int s0_append_bytes(srx_lex__SrcBuf_t *src, const char *data, size_t n) {\n",
        "    if ((size_t)src->len > sizeof(src->bytes)) return 0;\n",
        "    if (n > sizeof(src->bytes) - (size_t)src->len) return 0;\n",
        "    if (n > 0u) memcpy(src->bytes + src->len, data, n);\n",
        "    src->len += (uint32_t)n;\n",
        "    return 1;\n",
        "}\n",
        "\n",
        "static int s0_append_str(srx_lex__SrcBuf_t *src, const char *s) {\n",
        "    return s0_append_bytes(src, s, strlen(s));\n",
        "}\n",
        "\n",
        "static int s0_append_file(srx_lex__SrcBuf_t *src, const char *path) {\n",
        "    FILE *f = NULL;\n",
        "    unsigned char chunk[4096];\n",
        "    size_t n = 0u;\n",
        "    if (!s0_is_regular_file(path)) return 0;\n",
        "    f = fopen(path, \"rb\");\n",
        "    if (!f) return 0;\n",
        "    while ((n = fread(chunk, 1u, sizeof(chunk), f)) > 0u) {\n",
        "        if (!s0_append_bytes(src, (const char *)chunk, n)) {\n",
        "            fclose(f);\n",
        "            return 0;\n",
        "        }\n",
        "    }\n",
        "    if (ferror(f)) {\n",
        "        fclose(f);\n",
        "        return 0;\n",
        "    }\n",
        "    fclose(f);\n",
        "    return 1;\n",
        "}\n",
        "\n",
        "static int s0_read_file_text(const char *path, char *buf, size_t cap) {\n",
        "    FILE *f = NULL;\n",
        "    size_t n = 0u;\n",
        "    if (!s0_is_regular_file(path)) return 0;\n",
        "    f = fopen(path, \"rb\");\n",
        "    if (!f) return 0;\n",
        "    n = fread(buf, 1u, cap - 1u, f);\n",
        "    if (ferror(f) || !feof(f)) {\n",
        "        fclose(f);\n",
        "        return 0;\n",
        "    }\n",
        "    fclose(f);\n",
        "    buf[n] = '\\0';\n",
        "    return 1;\n",
        "}\n",
        "\n",
        "static int s0_write_file(const char *path, const uint8_t *data, size_t len) {\n",
        "    FILE *fout = NULL;\n",
        "    if (s0_is_symlink_path(path)) return 8;\n",
        "    fout = fopen(path, \"wb\");\n",
        "    if (!fout) return 8;\n",
        "    if (fwrite(data, 1u, len, fout) != len) {\n",
        "        fclose(fout);\n",
        "        return 9;\n",
        "    }\n",
        "    if (fclose(fout) != 0) return 9;\n",
        "    return 0;\n",
        "}\n",
        "\n",
        "static void s0_parent_dir(const char *path, char *out, size_t cap) {\n",
        "    const char *last = NULL;\n",
        "    const char *p = path;\n",
        "    size_t len = 0u;\n",
        "    while (*p != '\\0') {\n",
        "        if (*p == '/' || *p == '\\\\') last = p;\n",
        "        ++p;\n",
        "    }\n",
        "    if (!last) {\n",
        "        out[0] = '.';\n",
        "        out[1] = '\\0';\n",
        "        return;\n",
        "    }\n",
        "    len = (size_t)(last - path);\n",
        "    if (len == 0u) len = 1u;\n",
        "    if (len >= cap) len = cap - 1u;\n",
        "    memcpy(out, path, len);\n",
        "    out[len] = '\\0';\n",
        "}\n",
        "\n",
        "static const char *s0_basename(const char *path) {\n",
        "    const char *last = path;\n",
        "    while (*path != '\\0') {\n",
        "        if (*path == '/' || *path == '\\\\') last = path + 1;\n",
        "        ++path;\n",
        "    }\n",
        "    return last;\n",
        "}\n",
        "\n",
        "static int s0_join_path(char *out, size_t cap, const char *a, const char *b) {\n",
        "    size_t la = strlen(a);\n",
        "    size_t lb = strlen(b);\n",
        "    int need_sep = (la > 0u && a[la - 1u] != '/' && a[la - 1u] != '\\\\');\n",
        "    if (la + (size_t)need_sep + lb + 1u > cap) return 0;\n",
        "    memcpy(out, a, la);\n",
        "    if (need_sep) out[la++] = '/';\n",
        "    memcpy(out + la, b, lb);\n",
        "    out[la + lb] = '\\0';\n",
        "    return 1;\n",
        "}\n",
        "\n",
        "static int s0_is_safe_name(const char *s) {\n",
        "    size_t i = 0u;\n",
        "    if (!s || s[0] == '\\0') return 0;\n",
        "    if (!(isalpha((unsigned char)s[0]) || s[0] == '_')) return 0;\n",
        "    for (i = 0u; s[i] != '\\0'; ++i) {\n",
        "        unsigned char c = (unsigned char)s[i];\n",
        "        if (!(isalnum(c) || c == '_')) return 0;\n",
        "        if (i + 1u >= S0_MAX_STEM) return 0;\n",
        "    }\n",
        "    return 1;\n",
        "}\n",
        "\n",
        "static int s0_is_safe_entry(const char *s) {\n",
        "    if (!s || s[0] == '\\0') return 0;\n",
        "    if (s[0] == '/' || s[0] == '\\\\') return 0;\n",
        "    if (strchr(s, ':') != NULL) return 0;\n",
        "    if (strstr(s, \"..\") != NULL) return 0;\n",
        "    return 1;\n",
        "}\n",
        "\n",
        "static int s0_cmp_stem(const void *a, const void *b) {\n",
        "    return strcmp((const char *)a, (const char *)b);\n",
        "}\n",
        "\n",
        "static int s0_has_stem(char stems[S0_MAX_MODS][S0_MAX_STEM], size_t cnt, const char *s) {\n",
        "    size_t i = 0u;\n",
        "    for (i = 0u; i < cnt; ++i) {\n",
        "        if (strcmp(stems[i], s) == 0) return 1;\n",
        "    }\n",
        "    return 0;\n",
        "}\n",
        "\n",
        "static int s0_list_sn_stems(const char *src_dir, char stems[S0_MAX_MODS][S0_MAX_STEM], size_t *out_cnt) {\n",
        "    size_t cnt = 0u;\n",
        "#ifdef _WIN32\n",
        "    char pat[S0_MAX_PATH];\n",
        "    WIN32_FIND_DATAA fd;\n",
        "    HANDLE h = INVALID_HANDLE_VALUE;\n",
        "    if (!s0_join_path(pat, sizeof(pat), src_dir, \"*.sn\")) return 0;\n",
        "    h = FindFirstFileA(pat, &fd);\n",
        "    if (h == INVALID_HANDLE_VALUE) { *out_cnt = 0u; return 1; }\n",
        "    do {\n",
        "        size_t flen = 0u;\n",
        "        if ((fd.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY) != 0u) continue;\n",
        "        if ((fd.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT) != 0u) continue;\n",
        "        flen = strlen(fd.cFileName);\n",
        "        if (flen > 3u && strcmp(fd.cFileName + flen - 3u, \".sn\") == 0 && flen - 3u < S0_MAX_STEM && cnt < S0_MAX_MODS) {\n",
        "            memcpy(stems[cnt], fd.cFileName, flen - 3u);\n",
        "            stems[cnt][flen - 3u] = '\\0';\n",
        "            cnt += 1u;\n",
        "        }\n",
        "    } while (FindNextFileA(h, &fd));\n",
        "    FindClose(h);\n",
        "#else\n",
        "    DIR *d = opendir(src_dir);\n",
        "    struct dirent *ent = NULL;\n",
        "    if (!d) { *out_cnt = 0u; return 1; }\n",
        "    while ((ent = readdir(d)) != NULL) {\n",
        "        size_t flen = strlen(ent->d_name);\n",
        "        if (flen > 3u && strcmp(ent->d_name + flen - 3u, \".sn\") == 0 && flen - 3u < S0_MAX_STEM && cnt < S0_MAX_MODS) {\n",
        "            memcpy(stems[cnt], ent->d_name, flen - 3u);\n",
        "            stems[cnt][flen - 3u] = '\\0';\n",
        "            cnt += 1u;\n",
        "        }\n",
        "    }\n",
        "    closedir(d);\n",
        "#endif\n",
        "    if (cnt > 1u) qsort(stems, cnt, S0_MAX_STEM, s0_cmp_stem);\n",
        "    *out_cnt = cnt;\n",
        "    return 1;\n",
        "}\n",
        "\n",
        "static int s0_extract_quoted(const char *s, char *out, size_t cap) {\n",
        "    const char *q = strchr(s, '\"');\n",
        "    size_t n = 0u;\n",
        "    if (!q) return 0;\n",
        "    ++q;\n",
        "    while (*q != '\\0' && *q != '\"') {\n",
        "        if (n + 1u >= cap) return 0;\n",
        "        out[n++] = *q++;\n",
        "    }\n",
        "    if (*q != '\"') return 0;\n",
        "    out[n] = '\\0';\n",
        "    return 1;\n",
        "}\n",
        "\n",
        "static int s0_parse_manifest(\n",
        "    const char *text,\n",
        "    char *name,\n",
        "    size_t name_cap,\n",
        "    char *entry,\n",
        "    size_t entry_cap,\n",
        "    char deps[S0_MAX_DEPS][S0_MAX_PATH],\n",
        "    size_t *dep_cnt\n",
        ") {\n",
        "    const char *p = text;\n",
        "    int in_pkg = 0;\n",
        "    int in_deps = 0;\n",
        "    *dep_cnt = 0u;\n",
        "    name[0] = '\\0';\n",
        "    entry[0] = '\\0';\n",
        "    while (*p != '\\0') {\n",
        "        char line[1024];\n",
        "        size_t n = 0u;\n",
        "        const char *s = NULL;\n",
        "        while (*p != '\\0' && *p != '\\n') {\n",
        "            if (n + 1u < sizeof(line) && *p != '\\r') line[n++] = *p;\n",
        "            ++p;\n",
        "        }\n",
        "        if (*p == '\\n') ++p;\n",
        "        line[n] = '\\0';\n",
        "        s = s0_skip_ws(line);\n",
        "        if (*s == '\\0' || *s == '#') continue;\n",
        "        if (*s == '[') {\n",
        "            in_pkg = (strncmp(s, \"[package]\", 9u) == 0);\n",
        "            in_deps = (strncmp(s, \"[dependencies]\", 14u) == 0);\n",
        "            continue;\n",
        "        }\n",
        "        if (in_pkg && strncmp(s, \"name\", 4u) == 0) {\n",
        "            const char *eq = strchr(s, '=');\n",
        "            if (eq) (void)s0_extract_quoted(eq + 1, name, name_cap);\n",
        "        } else if (in_pkg && strncmp(s, \"entry\", 5u) == 0) {\n",
        "            const char *eq = strchr(s, '=');\n",
        "            if (eq) (void)s0_extract_quoted(eq + 1, entry, entry_cap);\n",
        "        } else if (in_deps) {\n",
        "            const char *pp = strstr(s, \"path\");\n",
        "            if (pp && *dep_cnt < S0_MAX_DEPS) {\n",
        "                const char *eq = strchr(pp, '=');\n",
        "                if (eq && s0_extract_quoted(eq + 1, deps[*dep_cnt], S0_MAX_PATH)) {\n",
        "                    *dep_cnt += 1u;\n",
        "                }\n",
        "            }\n",
        "        }\n",
        "    }\n",
        "    return name[0] != '\\0' && entry[0] != '\\0';\n",
        "}\n",
        "\n",
        "static int s0_check_lock_file(const char *pkg_dir) {\n",
        "    char lock_path[S0_MAX_PATH];\n",
        "    char *lock_text = NULL;\n",
        "    const char *p = NULL;\n",
        "    int ok = 0;\n",
        "    if (!s0_join_path(lock_path, sizeof(lock_path), pkg_dir, \"sn.lock\")) return 0;\n",
        "    lock_text = (char *)malloc(S0_MAX_TOML);\n",
        "    if (!lock_text) return 0;\n",
        "    if (s0_read_file_text(lock_path, lock_text, S0_MAX_TOML)) {\n",
        "        p = lock_text;\n",
        "        while (*p != '\\0') {\n",
        "            const char *s = s0_skip_ws(p);\n",
        "            if (strncmp(s, \"schema_version\", 14u) == 0) {\n",
        "                const char *eq = strchr(s, '=');\n",
        "                if (eq) {\n",
        "                    const char *v = s0_skip_ws(eq + 1);\n",
        "                    if (*v == '1' && (v[1] == '\\0' || v[1] == '\\r' || v[1] == '\\n' || v[1] == ' ' || v[1] == '\\t')) {\n",
        "                        ok = 1;\n",
        "                        break;\n",
        "                    }\n",
        "                }\n",
        "            }\n",
        "            while (*p != '\\0' && *p != '\\n') ++p;\n",
        "            if (*p == '\\n') ++p;\n",
        "        }\n",
        "    }\n",
        "    free(lock_text);\n",
        "    return ok;\n",
        "}\n",
        "\n",
        "static int s0_load_pkg_rec(\n",
        "    const char *manifest_path,\n",
        "    int is_root,\n",
        "    int depth,\n",
        "    int locked,\n",
        "    char *out_pkg_name,\n",
        "    size_t pkg_name_cap,\n",
        "    srx_lex__SrcBuf_t *src,\n",
        "    char emitted[S0_MAX_MODS][S0_MAX_STEM],\n",
        "    size_t *emitted_cnt,\n",
        "    char visited[S0_MAX_VISITED][S0_MAX_PATH],\n",
        "    size_t *visited_cnt\n",
        ") {\n",
        "    char pkg_dir[S0_MAX_PATH];\n",
        "    char src_dir[S0_MAX_PATH];\n",
        "    char name[S0_MAX_STEM];\n",
        "    char entry[S0_MAX_PATH];\n",
        "    char entry_path[S0_MAX_PATH];\n",
        "    char *toml_text = NULL;\n",
        "    char (*deps)[S0_MAX_PATH] = NULL;\n",
        "    size_t dep_cnt = 0u;\n",
        "    char stems[S0_MAX_MODS][S0_MAX_STEM];\n",
        "    size_t stem_cnt = 0u;\n",
        "    size_t i = 0u;\n",
        "    const char *entry_base = NULL;\n",
        "    if (depth > 4) return 0;\n",
        "    toml_text = (char *)malloc(S0_MAX_TOML);\n",
        "    deps = (char (*)[S0_MAX_PATH])calloc(S0_MAX_DEPS, S0_MAX_PATH);\n",
        "    if (!toml_text || !deps) {\n",
        "        free(toml_text);\n",
        "        free(deps);\n",
        "        return 0;\n",
        "    }\n",
        "    if (!s0_read_file_text(manifest_path, toml_text, S0_MAX_TOML) ||\n",
        "        !s0_parse_manifest(toml_text, name, sizeof(name), entry, sizeof(entry), deps, &dep_cnt)) {\n",
        "        free(toml_text);\n",
        "        free(deps);\n",
        "        return 0;\n",
        "    }\n",
        "    free(toml_text);\n",
        "    if (!s0_is_safe_name(name) || !s0_is_safe_entry(entry)) {\n",
        "        free(deps);\n",
        "        return 0;\n",
        "    }\n",
        "    s0_parent_dir(manifest_path, pkg_dir, sizeof(pkg_dir));\n",
        "    if (is_root) {\n",
        "        if (locked && !s0_check_lock_file(pkg_dir)) {\n",
        "            free(deps);\n",
        "            return 0;\n",
        "        }\n",
        "        if (out_pkg_name && pkg_name_cap > 0u) {\n",
        "            strncpy(out_pkg_name, name, pkg_name_cap - 1u);\n",
        "            out_pkg_name[pkg_name_cap - 1u] = '\\0';\n",
        "        }\n",
        "    } else {\n",
        "        for (i = 0u; i < *visited_cnt; ++i) {\n",
        "            if (strcmp(visited[i], pkg_dir) == 0) {\n",
        "                free(deps);\n",
        "                return 1;\n",
        "            }\n",
        "        }\n",
        "        if (*visited_cnt < S0_MAX_VISITED) {\n",
        "            strncpy(visited[*visited_cnt], pkg_dir, S0_MAX_PATH - 1u);\n",
        "            visited[*visited_cnt][S0_MAX_PATH - 1u] = '\\0';\n",
        "            *visited_cnt += 1u;\n",
        "        }\n",
        "    }\n",
        "    for (i = 0u; i < dep_cnt; ++i) {\n",
        "        char dep_dir[S0_MAX_PATH];\n",
        "        char dep_manifest[S0_MAX_PATH];\n",
        "        if (!s0_join_path(dep_dir, sizeof(dep_dir), pkg_dir, deps[i]) ||\n",
        "            !s0_join_path(dep_manifest, sizeof(dep_manifest), dep_dir, \"sn.toml\") ||\n",
        "            !s0_load_pkg_rec(dep_manifest, 0, depth + 1, 0, NULL, 0u, src, emitted, emitted_cnt, visited, visited_cnt)) {\n",
        "            free(deps);\n",
        "            return 0;\n",
        "        }\n",
        "    }\n",
        "    free(deps);\n",
        "    if (!s0_join_path(src_dir, sizeof(src_dir), pkg_dir, \"src\")) return 0;\n",
        "    if (!s0_list_sn_stems(src_dir, stems, &stem_cnt)) return 0;\n",
        "    entry_base = s0_basename(entry);\n",
        "    for (i = 0u; i < stem_cnt; ++i) {\n",
        "        char fname[S0_MAX_STEM + 8u];\n",
        "        char fpath[S0_MAX_PATH];\n",
        "        snprintf(fname, sizeof(fname), \"%s.sn\", stems[i]);\n",
        "        if (is_root && strcmp(fname, entry_base) == 0) continue;\n",
        "        if (!is_root && (strcmp(fname, \"lib.sn\") == 0 || strcmp(fname, \"main.sn\") == 0)) continue;\n",
        "        if (s0_has_stem(emitted, *emitted_cnt, stems[i])) continue;\n",
        "        if (*emitted_cnt < S0_MAX_MODS) {\n",
        "            strncpy(emitted[*emitted_cnt], stems[i], S0_MAX_STEM - 1u);\n",
        "            emitted[*emitted_cnt][S0_MAX_STEM - 1u] = '\\0';\n",
        "            *emitted_cnt += 1u;\n",
        "        }\n",
        "        if (!s0_join_path(fpath, sizeof(fpath), src_dir, fname)) return 0;\n",
        "        if (!s0_append_str(src, \"mod \") || !s0_append_str(src, stems[i]) ||\n",
        "            !s0_append_str(src, \" {\\n\") || !s0_append_file(src, fpath) ||\n",
        "            !s0_append_str(src, \"\\n}\\n\\n\")) {\n",
        "            return 0;\n",
        "        }\n",
        "    }\n",
        "    if (is_root) {\n",
        "        if (!s0_join_path(entry_path, sizeof(entry_path), pkg_dir, entry)) return 0;\n",
        "        if (!s0_append_file(src, entry_path) || !s0_append_str(src, \"\\n\")) return 0;\n",
        "    }\n",
        "    return 1;\n",
        "}\n",
        "\n",
        "static int s0_compile_buf(srx_lex__SrcBuf_t *src, srx_lex__TokBuf_t *toks, srx_parse__AstBuf_t *ast, srx_emit__OutBuf_t *out, int emit_c) {\n",
        "    uint32_t rc = sn_lex__lex_all(src, toks);\n",
        "    if (rc == 0u) rc = sn_parse__parse_module(toks, ast);\n",
        "    if (rc == 0u) rc = sn_check__check_module(ast);\n",
        "    if (emit_c && rc == 0u) rc = sn_emit__emit_c11_buf(src, ast, out);\n",
        "    if (rc != 0u) return 7;\n",
        "    if (emit_c && (out->overflow || out->len == 0u)) return 7;\n",
        "    return 0;\n",
        "}\n",
        "\n",
        "static int s0_check_backend_env(void) {\n",
        "    const char *be = getenv(\"SRX_SN_BACKEND\");\n",
        "    if (!be || be[0] == '\\0') return 0;\n",
        "    if (strcmp(be, \"rust\") == 0) {\n",
        "        fputs(\"SRX_ERR_ORACLE_RETIRED: Rust oracle backend is retired (ADR-0009)\\n\", stderr);\n",
        "        return 4;\n",
        "    }\n",
        "    if (strcmp(be, \"sn\") != 0 && strcmp(be, \"auto\") != 0) {\n",
        "        fputs(\"error: invalid SRX_SN_BACKEND value\\n\", stderr);\n",
        "        return 2;\n",
        "    }\n",
        "    return 0;\n",
        "}\n",
        "\n",
        "static int s0_valid_opt_val(const char *val) {\n",
        "    return val && val[0] != '\\0' && val[0] != '-';\n",
        "}\n",
        "\n",
        "int main(int argc, char **argv) {\n",
        "    srx_lex__SrcBuf_t *src = NULL;\n",
        "    srx_lex__TokBuf_t *toks = NULL;\n",
        "    srx_parse__AstBuf_t *ast = NULL;\n",
        "    srx_emit__OutBuf_t *out = NULL;\n",
        "    const char *cmd = NULL;\n",
        "    const char *input = NULL;\n",
        "    const char *out_file = NULL;\n",
        "    const char *out_dir = NULL;\n",
        "    char pkg_name[S0_MAX_STEM];\n",
        "    int is_pkg = 0;\n",
        "    int is_emit = 0;\n",
        "    int locked = 0;\n",
        "    int rc = 0;\n",
        "    int i = 0;\n",
        "    pkg_name[0] = '\\0';\n",
        "    rc = s0_check_backend_env();\n",
        "    if (rc != 0) return rc;\n",
        "    if (argc < 2) return 2;\n",
        "    cmd = argv[1];\n",
        "    if (argc == 2 && (strcmp(cmd, \"--version\") == 0 || strcmp(cmd, \"-V\") == 0)) {\n",
        "        puts(\"shulni stage0_min selfhost (ADR-0009)\");\n",
        "        return 0;\n",
        "    }\n",
        "    if (strcmp(cmd, \"check\") == 0) {\n",
        "        is_pkg = 0; is_emit = 0;\n",
        "    } else if (strcmp(cmd, \"emit-c11\") == 0 || strcmp(cmd, \"emit-c23\") == 0) {\n",
        "        is_pkg = 0; is_emit = 1;\n",
        "    } else if (strcmp(cmd, \"pkg-check\") == 0) {\n",
        "        is_pkg = 1; is_emit = 0;\n",
        "    } else if (strcmp(cmd, \"pkg-emit-c11\") == 0 || strcmp(cmd, \"pkg-emit-c23\") == 0) {\n",
        "        is_pkg = 1; is_emit = 1;\n",
        "    } else {\n",
        "        return 2;\n",
        "    }\n",
        "    for (i = 2; i < argc; ++i) {\n",
        "        const char *a = argv[i];\n",
        "        if (strcmp(a, \"--profile\") == 0 || strcmp(a, \"--trap-sink\") == 0 || strcmp(a, \"--abi-dir\") == 0) {\n",
        "            if (i + 1 >= argc || !s0_valid_opt_val(argv[i + 1])) return 2;\n",
        "            ++i;\n",
        "        } else if (strcmp(a, \"--locked\") == 0 && is_pkg) {\n",
        "            locked = 1;\n",
        "        } else if (strcmp(a, \"--strict-caps\") == 0 && is_pkg && !is_emit) {\n",
        "        } else if (!is_pkg && is_emit && (strcmp(a, \"-o\") == 0 || strcmp(a, \"--out\") == 0)) {\n",
        "            if (out_file || i + 1 >= argc || !s0_valid_opt_val(argv[i + 1])) return 2;\n",
        "            out_file = argv[++i];\n",
        "        } else if (is_pkg && is_emit && strcmp(a, \"--out-dir\") == 0) {\n",
        "            if (out_dir || i + 1 >= argc || !s0_valid_opt_val(argv[i + 1])) return 2;\n",
        "            out_dir = argv[++i];\n",
        "        } else if (a[0] == '-') {\n",
        "            return 2;\n",
        "        } else {\n",
        "            if (input) return 2;\n",
        "            input = a;\n",
        "        }\n",
        "    }\n",
        "    if (!input) return 2;\n",
        "    if (!is_pkg && is_emit && !out_file) return 2;\n",
        "    if (is_pkg && is_emit && !out_dir) return 2;\n",
        "    src = (srx_lex__SrcBuf_t *)calloc(1u, sizeof(*src));\n",
        "    toks = (srx_lex__TokBuf_t *)calloc(1u, sizeof(*toks));\n",
        "    ast = (srx_parse__AstBuf_t *)calloc(1u, sizeof(*ast));\n",
        "    out = (srx_emit__OutBuf_t *)calloc(1u, sizeof(*out));\n",
        "    if (!src || !toks || !ast || !out) {\n",
        "        free(src); free(toks); free(ast); free(out);\n",
        "        return 4;\n",
        "    }\n",
        "    if (!is_pkg) {\n",
        "        if (!s0_append_file(src, input) || src->len == 0u) {\n",
        "            rc = s0_is_regular_file(input) ? 6 : 5;\n",
        "        }\n",
        "    } else {\n",
        "        char (*emitted)[S0_MAX_STEM] = (char (*)[S0_MAX_STEM])calloc(S0_MAX_MODS, S0_MAX_STEM);\n",
        "        char (*visited)[S0_MAX_PATH] = (char (*)[S0_MAX_PATH])calloc(S0_MAX_VISITED, S0_MAX_PATH);\n",
        "        size_t emitted_cnt = 0u;\n",
        "        size_t visited_cnt = 0u;\n",
        "        int ok = 0;\n",
        "        if (emitted && visited) {\n",
        "            ok = s0_load_pkg_rec(input, 1, 0, locked, pkg_name, sizeof(pkg_name), src, emitted, &emitted_cnt, visited, &visited_cnt);\n",
        "        }\n",
        "        free(emitted);\n",
        "        free(visited);\n",
        "        if (!ok || src->len == 0u) rc = 5;\n",
        "    }\n",
        "    if (rc == 0) rc = s0_compile_buf(src, toks, ast, out, is_emit);\n",
        "    if (rc == 0 && is_emit) {\n",
        "        if (!is_pkg) {\n",
        "            rc = s0_write_file(out_file, out->bytes, (size_t)out->len);\n",
        "        } else {\n",
        "            char pkg_out[S0_MAX_PATH];\n",
        "            char c_name[S0_MAX_STEM + 4u];\n",
        "            snprintf(c_name, sizeof(c_name), \"%s.c\", pkg_name);\n",
        "            if (!s0_join_path(pkg_out, sizeof(pkg_out), out_dir, c_name)) {\n",
        "                rc = 8;\n",
        "            } else {\n",
        "                rc = s0_write_file(pkg_out, out->bytes, (size_t)out->len);\n",
        "            }\n",
        "        }\n",
        "    }\n",
        "    free(src); free(toks); free(ast); free(out);\n",
        "    return rc;\n",
        "}\n",
    )
}

fn default_native_bin_path(repo_root: &Path) -> PathBuf {
    repo_root
        .join("target/bootstrap")
        .join(crate::compiler::exe_name("srx-sn"))
}

fn read_checked_utf8(repo_root: &Path, rel: &str) -> Result<String, String> {
    let path = repo_root.join(rel);
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        crate::reject_symlink_ancestors(parent)?;
    }
    crate::read_regular_utf8_capped(&path, MAX_NATIVE_SOURCE_BYTES)
        .map_err(|e| format!("Failed reading '{rel}': {e}"))
}

fn compute_native_stamp(repo_root: &Path, cc_bin: &str, c_std: CStd) -> Result<String, String> {
    let mut preimage = String::new();
    preimage.push_str("cc=");
    preimage.push_str(cc_bin);
    preimage.push_str("\nc_std=");
    preimage.push_str(c_std.as_str());
    preimage.push('\n');
    for rel in [
        "wave4/selfhost/src/lex.sn",
        "wave4/selfhost/src/parse.sn",
        "wave4/selfhost/src/check.sn",
        "wave4/selfhost/src/emit.sn",
    ] {
        let body = read_checked_utf8(repo_root, rel)?;
        preimage.push_str(rel);
        preimage.push(':');
        preimage.push_str(&crate::sha256::sha256_hex(body.as_bytes()));
        preimage.push('\n');
    }
    preimage.push_str("driver:");
    preimage.push_str(&crate::sha256::sha256_hex(
        stage0_selfhost_cli_driver_c_source().as_bytes(),
    ));
    preimage.push('\n');
    preimage.push_str("stage_lib:");
    preimage.push_str(&crate::sha256::sha256_hex(HOST_STAGE2_LIB_SN.as_bytes()));
    preimage.push('\n');
    Ok(crate::sha256::sha256_hex(preimage.as_bytes()))
}

fn smoke_test_native_compiler(repo_root: &Path, bin_path: &Path) -> Result<(), String> {
    crate::compiler::run_checked_cmd(
        Command::new(bin_path).arg("--version"),
        "native srx-sn --version",
    )?;
    let math_sn = repo_root.join("stdlib/sn-base/src/math.sn");
    crate::compiler::run_checked_cmd(
        Command::new(bin_path).arg("check").arg(&math_sn),
        "native srx-sn check math.sn",
    )?;
    let compiler_manifest = repo_root.join("compiler/srx-sn/sn.toml");
    crate::compiler::run_checked_cmd(
        Command::new(bin_path)
            .args(["pkg-check", "--locked"])
            .arg(&compiler_manifest),
        "native srx-sn pkg-check --locked compiler/srx-sn",
    )?;
    let retired = Command::new(bin_path)
        .env("SRX_SN_BACKEND", "rust")
        .arg("--version")
        .output()
        .map_err(|e| format!("Failed spawning native srx-sn rollback probe: {e}"))?;
    if retired.status.code() != Some(4) {
        return Err(format!(
            "native srx-sn SRX_SN_BACKEND=rust exited {:?}, expected 4.",
            retired.status.code()
        ));
    }
    let stderr = String::from_utf8_lossy(&retired.stderr);
    if !stderr.contains("SRX_ERR_ORACLE_RETIRED") {
        return Err(format!(
            "native srx-sn SRX_SN_BACKEND=rust stderr missing SRX_ERR_ORACLE_RETIRED: {}",
            crate::verify::sanitize_stderr_snippet(&retired.stderr)
        ));
    }
    Ok(())
}

/// Builds (or reuses via SHA-256 stamp) the native self-hosted `srx-sn` binary from
/// `SeedScale::Selfhost` and smoke-tests its CLI subcommands and `exit 4` retirement guard.
pub fn build_native_compiler(
    repo_root: &Path,
    cc: Option<&str>,
    c_std: CStd,
    out_override: Option<&Path>,
) -> Result<PathBuf, String> {
    let out_path = match out_override {
        Some(p) if p.is_absolute() => p.to_path_buf(),
        Some(p) => repo_root.join(p),
        None => default_native_bin_path(repo_root),
    };
    if let Some(parent) = out_path.parent().filter(|p| !p.as_os_str().is_empty()) {
        crate::ensure_safe_dir_nofollow(parent)?;
    }
    crate::compiler::reject_symlink_output_target(&out_path)?;

    let tc = match cc {
        Some(bin) => CcToolchain::from_parts(bin.to_owned(), c_std)?,
        None => {
            let detected = CcToolchain::detect()?
                .ok_or("No C compiler detected for compiler build-native.")?;
            CcToolchain::from_parts(detected.bin, c_std)?
        }
    };
    let build_dir = repo_root.join(NATIVE_BUILD_REL);
    let stamp_path = build_dir.join(NATIVE_STAMP_NAME);
    let stamp = compute_native_stamp(repo_root, &tc.bin, c_std)?;

    let bin_ready = fs::symlink_metadata(&out_path)
        .is_ok_and(|m| !m.file_type().is_symlink() && m.file_type().is_file());
    let stamp_match = fs::symlink_metadata(&stamp_path)
        .is_ok_and(|m| !m.file_type().is_symlink() && m.file_type().is_file())
        && crate::read_regular_utf8_capped(&stamp_path, 4096).is_ok_and(|s| s == stamp);
    if bin_ready && stamp_match {
        return Ok(out_path);
    }

    crate::ensure_safe_dir_nofollow(&build_dir)?;
    let srx_sn = crate::verify::resolve_srx_sn_for_probe(repo_root)?;
    let seed_path = build_dir.join("stage0_selfhost.c");
    crate::compiler::reject_symlink_output_target(&seed_path)?;
    let _artifact = crate::compiler_seed::emit_seed_with_bin(
        repo_root,
        &srx_sn,
        &seed_path,
        SeedScale::Selfhost,
    )?;

    let opt = if tc.driver == CcDriver::GnuClang {
        "-O2"
    } else {
        "/O2"
    };
    crate::compiler::compile_standalone_with_tc(
        &tc,
        &seed_path,
        &out_path,
        opt,
        "compile native self-hosted srx-sn",
    )?;
    smoke_test_native_compiler(repo_root, &out_path)?;
    crate::write_atomic_nofollow(&stamp_path, stamp.as_bytes())?;
    Ok(out_path)
}

#[cfg(test)]
mod tests {
    use super::stage0_selfhost_cli_driver_c_source;

    #[test]
    fn native_cli_driver_contains_required_invariants_and_subcommands() {
        let src = stage0_selfhost_cli_driver_c_source();
        assert!(src.contains("SRX_ERR_ORACLE_RETIRED"));
        assert!(src.contains("SRX_SN_BACKEND"));
        assert!(src.contains("pkg-check"));
        assert!(src.contains("pkg-emit-c11"));
        assert!(src.contains("pkg-emit-c23"));
        assert!(src.contains("emit-c11"));
        assert!(src.contains("emit-c23"));
        assert!(src.contains("S_ISREG"));
        assert!(src.contains("FindFirstFileA"));
        assert!(src.contains("FILE_ATTRIBUTE_REPARSE_POINT"));
        assert!(src.contains("sizeof(src->bytes)"));
        assert!(src.contains("out->bytes"));
        assert!(!src.contains("bytes.data"));
        assert!(src.contains("qsort("));
        assert!(src.contains("schema_version"));
    }

    #[test]
    fn assemble_selfhost_stage0_seed_c_prepends_posix_c_source_before_stage2b() -> Result<(), String>
    {
        let valid = "uint32_t sn_lex__lex_all(void) { return 0; }\n\
uint32_t sn_parse__parse_module(void) { return 0; }\n\
uint32_t sn_check__check_module(void) { return 0; }\n\
uint32_t sn_emit__emit_c11_buf(void) { return 0; }\n";
        let out = crate::compiler_ddc::assemble_selfhost_stage0_seed_c(valid)?;
        let posix_idx = out
            .find("#define _POSIX_C_SOURCE 200809L")
            .ok_or("missing _POSIX_C_SOURCE guard")?;
        let lex_idx = out
            .find("sn_lex__lex_all")
            .ok_or("missing sn_lex__lex_all")?;
        assert!(posix_idx < lex_idx);
        assert!(out.contains("SRX_ERR_ORACLE_RETIRED"));
        Ok(())
    }
}
