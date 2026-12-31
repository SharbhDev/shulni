//! Native pure-`.sn` `sn-verify-worker` builder and ISO `C11 ∩ C23` stdio JSON framing driver (`ADR-0009`).

use crate::cc_driver::{CcDriver, CompileOpts};
use crate::compiler_seed_scale::{
    HOST_STAGE2_LIB_SN, read_live_selfhost_sources, scale_wave4_selfhost_to_host,
};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const WORKER_BUILD_REL: &str = "target/sn-verify-worker-build";
const WORKER_STAMP_NAME: &str = "worker.stamp";
const MAX_WORKER_SOURCE_BYTES: u64 = 4 * 1024 * 1024;

const STAGE_SN_BASE_TOML: &str = "\
[package]
name = \"sn_base\"
version = \"0.2.0\"
entry = \"src/lib.sn\"
license = \"Apache-2.0 WITH LLVM-exception\"
";

const STAGE_SN_BASE_LIB: &str = "\
pub use math::SRX_ABI_VERSION
pub use math::saturating_add_u32
";

const STAGE_SN_VERIFY_TOML: &str = "\
[package]
name = \"sn_verify\"
version = \"0.4.0\"
entry = \"src/lib.sn\"
license = \"Apache-2.0\"

[dependencies]
sn_base = { path = \"../sn_base\" }
";

const STAGE_STAGE2_CORE_TOML: &str = "\
[package]
name = \"stage2_core\"
version = \"0.4.0\"
entry = \"src/lib.sn\"
license = \"Apache-2.0\"
";

const STAGE_WORKER_TOML: &str = "\
[package]
name = \"sn_verify_worker\"
version = \"0.4.0\"
entry = \"src/main.sn\"
license = \"Apache-2.0\"

[dependencies]
sn_base = { path = \"../sn_base\" }
sn_verify = { path = \"../sn_verify\" }
stage2_core = { path = \"../stage2_core\" }
";

const VERIFY_SRC_FILES: &[&str] = &[
    "domain.sn",
    "analyzer.sn",
    "falsify.sn",
    "smt2.sn",
    "report.sn",
    "lib.sn",
];

/// Returns the hardened strict ISO `C11 ∩ C23` stdio JSON framing driver linked with
/// `sn_verify_worker.c` to produce `target/bootstrap/sn-verify-worker[.exe]`.
pub fn verify_worker_driver_c_source() -> &'static str {
    concat!(
        "#define _CRT_SECURE_NO_WARNINGS 1\n",
        "#define _POSIX_C_SOURCE 200809L\n",
        "#include \"sn_verify_worker.h\"\n",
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
        "#define VW_MAX_HEADER_BYTES 8192u\n",
        "#define VW_MAX_HEADERS 64u\n",
        "#define VW_MAX_FRAME_BYTES (8u * 1024u * 1024u)\n",
        "#define VW_MAX_REQUESTS 1024u\n",
        "#define VW_MAX_PATH 4096u\n",
        "#define VW_MAX_MODS 64u\n",
        "#define VW_MAX_DEPS 32u\n",
        "#define VW_MAX_STEM 128u\n",
        "#define VW_MAX_VISITED 64u\n",
        "\n",
        "static void vw_write_err(const char *msg) {\n",
        "    char body[1024];\n",
        "    size_t pos = 0u;\n",
        "    const char *pfx = \"{\\\"schema_version\\\":1,\\\"ok\\\":false,\\\"error\\\":\\\"\";\n",
        "    size_t plen = strlen(pfx);\n",
        "    size_t i = 0u;\n",
        "    memcpy(body + pos, pfx, plen);\n",
        "    pos += plen;\n",
        "    for (i = 0u; msg && msg[i] != '\\0' && pos + 8u < sizeof(body); ++i) {\n",
        "        unsigned char c = (unsigned char)msg[i];\n",
        "        if (c == '\"' || c == '\\\\') {\n",
        "            body[pos++] = '\\\\';\n",
        "            body[pos++] = (char)c;\n",
        "        } else if (c < 0x20u || c == 0x7fu) {\n",
        "            body[pos++] = ' ';\n",
        "        } else {\n",
        "            body[pos++] = (char)c;\n",
        "        }\n",
        "    }\n",
        "    body[pos++] = '\"';\n",
        "    body[pos++] = '}';\n",
        "    fprintf(stdout, \"Content-Length: %lu\\r\\n\\r\\n\", (unsigned long)pos);\n",
        "    (void)fwrite(body, 1u, pos, stdout);\n",
        "    (void)fflush(stdout);\n",
        "}\n",
        "\n",
        "static int vw_eq_ci_prefix(const char *s, const char *p) {\n",
        "    while (*p != '\\0') {\n",
        "        if (tolower((unsigned char)*s) != tolower((unsigned char)*p)) return 0;\n",
        "        ++s; ++p;\n",
        "    }\n",
        "    return 1;\n",
        "}\n",
        "\n",
        "static int vw_read_frame(char **out_buf, size_t *out_len) {\n",
        "    char line[VW_MAX_HEADER_BYTES];\n",
        "    size_t budget = VW_MAX_HEADER_BYTES;\n",
        "    unsigned headers = 0u;\n",
        "    size_t content_len = 0u;\n",
        "    int saw_cl = 0;\n",
        "    char *buf = NULL;\n",
        "    size_t got = 0u;\n",
        "    *out_buf = NULL;\n",
        "    *out_len = 0u;\n",
        "    for (;;) {\n",
        "        size_t llen = 0u;\n",
        "        int ch = 0;\n",
        "        for (;;) {\n",
        "            if (budget == 0u) return -1;\n",
        "            ch = fgetc(stdin);\n",
        "            if (ch == EOF) {\n",
        "                if (llen == 0u && headers == 0u) return 0;\n",
        "                return -1;\n",
        "            }\n",
        "            budget -= 1u;\n",
        "            if (ch == '\\n') break;\n",
        "            if (llen + 1u >= sizeof(line)) return -1;\n",
        "            line[llen++] = (char)ch;\n",
        "        }\n",
        "        if (llen > 0u && line[llen - 1u] == '\\r') llen -= 1u;\n",
        "        line[llen] = '\\0';\n",
        "        if (llen == 0u) break;\n",
        "        headers += 1u;\n",
        "        if (headers > VW_MAX_HEADERS) return -1;\n",
        "        for (size_t k = 0u; k < llen; ++k) {\n",
        "            unsigned char c = (unsigned char)line[k];\n",
        "            if (c < 0x20u || c == 0x7fu) return -1;\n",
        "        }\n",
        "        if (vw_eq_ci_prefix(line, \"content-length:\")) {\n",
        "            const char *p = line + 15;\n",
        "            size_t val = 0u;\n",
        "            size_t digits = 0u;\n",
        "            if (saw_cl) return -1;\n",
        "            while (*p == ' ' || *p == '\\t') ++p;\n",
        "            if (*p == '0' && p[1] >= '0' && p[1] <= '9') return -1;\n",
        "            while (*p >= '0' && *p <= '9') {\n",
        "                size_t d = (size_t)(*p - '0');\n",
        "                if (val > (VW_MAX_FRAME_BYTES - d) / 10u) return -1;\n",
        "                val = val * 10u + d;\n",
        "                digits += 1u;\n",
        "                ++p;\n",
        "            }\n",
        "            while (*p == ' ' || *p == '\\t') ++p;\n",
        "            if (digits == 0u || *p != '\\0' || val == 0u) return -1;\n",
        "            content_len = val;\n",
        "            saw_cl = 1;\n",
        "        }\n",
        "    }\n",
        "    if (!saw_cl || content_len == 0u || content_len > VW_MAX_FRAME_BYTES) return -1;\n",
        "    buf = (char *)malloc(content_len + 1u);\n",
        "    if (!buf) return -1;\n",
        "    got = fread(buf, 1u, content_len, stdin);\n",
        "    if (got != content_len) { free(buf); return -1; }\n",
        "    buf[content_len] = '\\0';\n",
        "    *out_buf = buf;\n",
        "    *out_len = content_len;\n",
        "    return 1;\n",
        "}\n",
        "\n",
        "static const char *vw_skip_ws(const char *p) {\n",
        "    while (*p == ' ' || *p == '\\t' || *p == '\\r' || *p == '\\n') ++p;\n",
        "    return p;\n",
        "}\n",
        "\n",
        "static int vw_parse_json_str(const char **pp, char *dst, size_t cap) {\n",
        "    const char *p = vw_skip_ws(*pp);\n",
        "    size_t n = 0u;\n",
        "    if (*p != '\"') return 0;\n",
        "    ++p;\n",
        "    while (*p != '\\0' && *p != '\"') {\n",
        "        unsigned char c = (unsigned char)*p++;\n",
        "        if (c == '\\\\') {\n",
        "            char e = *p++;\n",
        "            if (e == '\"' || e == '\\\\' || e == '/') c = (unsigned char)e;\n",
        "            else if (e == 'n') c = '\\n';\n",
        "            else if (e == 'r') c = '\\r';\n",
        "            else if (e == 't') c = '\\t';\n",
        "            else if (e == 'b') c = '\\b';\n",
        "            else if (e == 'f') c = '\\f';\n",
        "            else if (e == 'u') {\n",
        "                unsigned int cp = 0u;\n",
        "                for (int i = 0; i < 4; ++i) {\n",
        "                    char h = *p++;\n",
        "                    cp <<= 4;\n",
        "                    if (h >= '0' && h <= '9') cp |= (unsigned int)(h - '0');\n",
        "                    else if (h >= 'a' && h <= 'f') cp |= (unsigned int)(h - 'a' + 10);\n",
        "                    else if (h >= 'A' && h <= 'F') cp |= (unsigned int)(h - 'A' + 10);\n",
        "                    else return 0;\n",
        "                }\n",
        "                if (cp == 0u || cp > 0x7fu) return 0;\n",
        "                c = (unsigned char)cp;\n",
        "            } else {\n",
        "                return 0;\n",
        "            }\n",
        "        } else if (c < 0x20u) {\n",
        "            return 0;\n",
        "        }\n",
        "        if (n + 1u >= cap) return 0;\n",
        "        dst[n++] = (char)c;\n",
        "    }\n",
        "    if (*p != '\"') return 0;\n",
        "    dst[n] = '\\0';\n",
        "    *pp = p + 1;\n",
        "    return 1;\n",
        "}\n",
        "\n",
        "static int vw_parse_req(const char *json, char *op, size_t op_cap, char *path, size_t path_cap, uint8_t *strict_no_trap) {\n",
        "    const char *p = vw_skip_ws(json);\n",
        "    int saw_ver = 0;\n",
        "    int saw_op = 0;\n",
        "    int saw_path = 0;\n",
        "    *strict_no_trap = 0u;\n",
        "    op[0] = '\\0';\n",
        "    path[0] = '\\0';\n",
        "    if (*p != '{') return 0;\n",
        "    ++p;\n",
        "    p = vw_skip_ws(p);\n",
        "    if (*p == '}') return 0;\n",
        "    for (;;) {\n",
        "        char key[64];\n",
        "        if (!vw_parse_json_str(&p, key, sizeof(key))) return 0;\n",
        "        p = vw_skip_ws(p);\n",
        "        if (*p != ':') return 0;\n",
        "        p = vw_skip_ws(p + 1);\n",
        "        if (strcmp(key, \"schema_version\") == 0) {\n",
        "            uint64_t v = 0u;\n",
        "            if (*p < '0' || *p > '9') return 0;\n",
        "            while (*p >= '0' && *p <= '9') { v = v * 10u + (uint64_t)(*p - '0'); ++p; }\n",
        "            if (v != 1u) return 0;\n",
        "            saw_ver = 1;\n",
        "        } else if (strcmp(key, \"op\") == 0) {\n",
        "            if (!vw_parse_json_str(&p, op, op_cap)) return 0;\n",
        "            saw_op = 1;\n",
        "        } else if (strcmp(key, \"path\") == 0) {\n",
        "            if (!vw_parse_json_str(&p, path, path_cap)) return 0;\n",
        "            saw_path = 1;\n",
        "        } else if (strcmp(key, \"lane\") == 0) {\n",
        "            char lane[16];\n",
        "            if (!vw_parse_json_str(&p, lane, sizeof(lane))) return 0;\n",
        "            if (strcmp(lane, \"v1\") != 0 && strcmp(lane, \"v2\") != 0) return 0;\n",
        "        } else if (strcmp(key, \"strict_no_trap\") == 0) {\n",
        "            if (strncmp(p, \"true\", 4u) == 0) { *strict_no_trap = 1u; p += 4; }\n",
        "            else if (strncmp(p, \"false\", 5u) == 0) { *strict_no_trap = 0u; p += 5; }\n",
        "            else return 0;\n",
        "        } else if (strcmp(key, \"rlimit\") == 0 || strcmp(key, \"timeout_ms\") == 0) {\n",
        "            if (*p < '0' || *p > '9') return 0;\n",
        "            while (*p >= '0' && *p <= '9') ++p;\n",
        "        } else if (strcmp(key, \"cache_dir\") == 0 || strcmp(key, \"cvc5_path\") == 0) {\n",
        "            if (strncmp(p, \"null\", 4u) == 0) { p += 4; }\n",
        "            else {\n",
        "                char tmp[VW_MAX_PATH];\n",
        "                if (!vw_parse_json_str(&p, tmp, sizeof(tmp))) return 0;\n",
        "            }\n",
        "        } else {\n",
        "            return 0;\n",
        "        }\n",
        "        p = vw_skip_ws(p);\n",
        "        if (*p == ',') { p = vw_skip_ws(p + 1); continue; }\n",
        "        if (*p == '}') { p = vw_skip_ws(p + 1); break; }\n",
        "        return 0;\n",
        "    }\n",
        "    if (*p != '\\0') return 0;\n",
        "    return saw_ver && saw_op && saw_path && path[0] != '\\0';\n",
        "}\n",
        "\n",
        "static int vw_append_bytes(srx_stage2_core__lex__SrcBuf_t *src, const char *data, size_t n) {\n",
        "    if ((size_t)src->len + n > sizeof(src->bytes.data)) return 0;\n",
        "    if (n > 0u) memcpy(src->bytes.data + src->len, data, n);\n",
        "    src->len += (uint32_t)n;\n",
        "    return 1;\n",
        "}\n",
        "\n",
        "static int vw_append_str(srx_stage2_core__lex__SrcBuf_t *src, const char *s) {\n",
        "    return vw_append_bytes(src, s, strlen(s));\n",
        "}\n",
        "\n",
        "static int vw_is_regular_file(const char *path) {\n",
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
        "static int vw_append_file(srx_stage2_core__lex__SrcBuf_t *src, const char *path) {\n",
        "    FILE *f = NULL;\n",
        "    unsigned char chunk[4096];\n",
        "    size_t n = 0u;\n",
        "    if (!vw_is_regular_file(path)) return 0;\n",
        "    f = fopen(path, \"rb\");\n",
        "    if (!f) return 0;\n",
        "    while ((n = fread(chunk, 1u, sizeof(chunk), f)) > 0u) {\n",
        "        if (!vw_append_bytes(src, (const char *)chunk, n)) { fclose(f); return 0; }\n",
        "    }\n",
        "    if (ferror(f)) { fclose(f); return 0; }\n",
        "    fclose(f);\n",
        "    return 1;\n",
        "}\n",
        "\n",
        "static int vw_read_file_text(const char *path, char *buf, size_t cap) {\n",
        "    FILE *f = NULL;\n",
        "    size_t n = 0u;\n",
        "    if (!vw_is_regular_file(path)) return 0;\n",
        "    f = fopen(path, \"rb\");\n",
        "    if (!f) return 0;\n",
        "    n = fread(buf, 1u, cap - 1u, f);\n",
        "    if (ferror(f) || !feof(f)) { fclose(f); return 0; }\n",
        "    fclose(f);\n",
        "    buf[n] = '\\0';\n",
        "    return 1;\n",
        "}\n",
        "\n",
        "static void vw_parent_dir(const char *path, char *out, size_t cap) {\n",
        "    const char *last = NULL;\n",
        "    const char *p = path;\n",
        "    while (*p != '\\0') {\n",
        "        if (*p == '/' || *p == '\\\\') last = p;\n",
        "        ++p;\n",
        "    }\n",
        "    if (!last) {\n",
        "        out[0] = '.';\n",
        "        out[1] = '\\0';\n",
        "        return;\n",
        "    }\n",
        "    size_t len = (size_t)(last - path);\n",
        "    if (len == 0u) len = 1u;\n",
        "    if (len >= cap) len = cap - 1u;\n",
        "    memcpy(out, path, len);\n",
        "    out[len] = '\\0';\n",
        "}\n",
        "\n",
        "static const char *vw_basename(const char *path) {\n",
        "    const char *last = path;\n",
        "    while (*path != '\\0') {\n",
        "        if (*path == '/' || *path == '\\\\') last = path + 1;\n",
        "        ++path;\n",
        "    }\n",
        "    return last;\n",
        "}\n",
        "\n",
        "static int vw_join_path(char *out, size_t cap, const char *a, const char *b) {\n",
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
        "static int vw_cmp_stem(const void *a, const void *b) {\n",
        "    return strcmp((const char *)a, (const char *)b);\n",
        "}\n",
        "\n",
        "static int vw_has_stem(char stems[VW_MAX_MODS][VW_MAX_STEM], size_t cnt, const char *s) {\n",
        "    for (size_t i = 0u; i < cnt; ++i) {\n",
        "        if (strcmp(stems[i], s) == 0) return 1;\n",
        "    }\n",
        "    return 0;\n",
        "}\n",
        "\n",
        "static int vw_list_sn_stems(const char *src_dir, char stems[VW_MAX_MODS][VW_MAX_STEM], size_t *out_cnt) {\n",
        "    size_t cnt = 0u;\n",
        "#ifdef _WIN32\n",
        "    char pat[VW_MAX_PATH];\n",
        "    WIN32_FIND_DATAA fd;\n",
        "    HANDLE h = INVALID_HANDLE_VALUE;\n",
        "    if (!vw_join_path(pat, sizeof(pat), src_dir, \"*.sn\")) return 0;\n",
        "    h = FindFirstFileA(pat, &fd);\n",
        "    if (h == INVALID_HANDLE_VALUE) { *out_cnt = 0u; return 1; }\n",
        "    do {\n",
        "        if ((fd.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY) != 0u) continue;\n",
        "        if ((fd.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT) != 0u) continue;\n",
        "        size_t flen = strlen(fd.cFileName);\n",
        "        if (flen > 3u && strcmp(fd.cFileName + flen - 3u, \".sn\") == 0 && flen - 3u < VW_MAX_STEM && cnt < VW_MAX_MODS) {\n",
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
        "        if (flen > 3u && strcmp(ent->d_name + flen - 3u, \".sn\") == 0 && flen - 3u < VW_MAX_STEM && cnt < VW_MAX_MODS) {\n",
        "            memcpy(stems[cnt], ent->d_name, flen - 3u);\n",
        "            stems[cnt][flen - 3u] = '\\0';\n",
        "            cnt += 1u;\n",
        "        }\n",
        "    }\n",
        "    closedir(d);\n",
        "#endif\n",
        "    if (cnt > 1u) qsort(stems, cnt, VW_MAX_STEM, vw_cmp_stem);\n",
        "    *out_cnt = cnt;\n",
        "    return 1;\n",
        "}\n",
        "\n",
        "static int vw_extract_quoted(const char *s, char *out, size_t cap) {\n",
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
        "static int vw_parse_manifest(const char *text, char *entry, size_t entry_cap, char deps[VW_MAX_DEPS][VW_MAX_PATH], size_t *dep_cnt) {\n",
        "    const char *p = text;\n",
        "    int in_pkg = 0;\n",
        "    int in_deps = 0;\n",
        "    *dep_cnt = 0u;\n",
        "    entry[0] = '\\0';\n",
        "    while (*p != '\\0') {\n",
        "        char line[1024];\n",
        "        size_t n = 0u;\n",
        "        while (*p != '\\0' && *p != '\\n') {\n",
        "            if (n + 1u < sizeof(line) && *p != '\\r') line[n++] = *p;\n",
        "            ++p;\n",
        "        }\n",
        "        if (*p == '\\n') ++p;\n",
        "        line[n] = '\\0';\n",
        "        const char *s = vw_skip_ws(line);\n",
        "        if (*s == '\\0' || *s == '#') continue;\n",
        "        if (*s == '[') {\n",
        "            in_pkg = (strncmp(s, \"[package]\", 9u) == 0);\n",
        "            in_deps = (strncmp(s, \"[dependencies]\", 14u) == 0);\n",
        "            continue;\n",
        "        }\n",
        "        if (in_pkg && strncmp(s, \"entry\", 5u) == 0) {\n",
        "            const char *eq = strchr(s, '=');\n",
        "            if (eq) (void)vw_extract_quoted(eq + 1, entry, entry_cap);\n",
        "        } else if (in_deps) {\n",
        "            const char *pp = strstr(s, \"path\");\n",
        "            if (pp && *dep_cnt < VW_MAX_DEPS) {\n",
        "                const char *eq = strchr(pp, '=');\n",
        "                if (eq && vw_extract_quoted(eq + 1, deps[*dep_cnt], VW_MAX_PATH)) {\n",
        "                    *dep_cnt += 1u;\n",
        "                }\n",
        "            }\n",
        "        }\n",
        "    }\n",
        "    return entry[0] != '\\0';\n",
        "}\n",
        "\n",
        "static int vw_load_pkg_rec(\n",
        "    const char *manifest_path,\n",
        "    int is_root,\n",
        "    int depth,\n",
        "    srx_stage2_core__lex__SrcBuf_t *src,\n",
        "    uint32_t *root_start_off,\n",
        "    char emitted[VW_MAX_MODS][VW_MAX_STEM],\n",
        "    size_t *emitted_cnt,\n",
        "    char visited[VW_MAX_VISITED][VW_MAX_PATH],\n",
        "    size_t *visited_cnt\n",
        ") {\n",
        "    char pkg_dir[VW_MAX_PATH];\n",
        "    char src_dir[VW_MAX_PATH];\n",
        "    char entry[VW_MAX_PATH];\n",
        "    char entry_path[VW_MAX_PATH];\n",
        "    char toml_text[65536];\n",
        "    char deps[VW_MAX_DEPS][VW_MAX_PATH];\n",
        "    size_t dep_cnt = 0u;\n",
        "    char stems[VW_MAX_MODS][VW_MAX_STEM];\n",
        "    size_t stem_cnt = 0u;\n",
        "    if (depth > 4) return 0;\n",
        "    if (!vw_read_file_text(manifest_path, toml_text, sizeof(toml_text))) return 0;\n",
        "    if (!vw_parse_manifest(toml_text, entry, sizeof(entry), deps, &dep_cnt)) return 0;\n",
        "    if (strstr(entry, \"..\") != NULL || entry[0] == '/' || entry[0] == '\\\\') return 0;\n",
        "    vw_parent_dir(manifest_path, pkg_dir, sizeof(pkg_dir));\n",
        "    if (!is_root) {\n",
        "        for (size_t v = 0u; v < *visited_cnt; ++v) {\n",
        "            if (strcmp(visited[v], pkg_dir) == 0) return 1;\n",
        "        }\n",
        "        if (*visited_cnt < VW_MAX_VISITED) {\n",
        "            strncpy(visited[*visited_cnt], pkg_dir, VW_MAX_PATH - 1u);\n",
        "            visited[*visited_cnt][VW_MAX_PATH - 1u] = '\\0';\n",
        "            *visited_cnt += 1u;\n",
        "        }\n",
        "    }\n",
        "    for (size_t d = 0u; d < dep_cnt; ++d) {\n",
        "        char dep_dir[VW_MAX_PATH];\n",
        "        char dep_manifest[VW_MAX_PATH];\n",
        "        if (!vw_join_path(dep_dir, sizeof(dep_dir), pkg_dir, deps[d])) return 0;\n",
        "        if (!vw_join_path(dep_manifest, sizeof(dep_manifest), dep_dir, \"sn.toml\")) return 0;\n",
        "        if (!vw_load_pkg_rec(dep_manifest, 0, depth + 1, src, root_start_off, emitted, emitted_cnt, visited, visited_cnt)) return 0;\n",
        "    }\n",
        "    if (is_root) {\n",
        "        *root_start_off = src->len;\n",
        "    }\n",
        "    if (!vw_join_path(src_dir, sizeof(src_dir), pkg_dir, \"src\")) return 0;\n",
        "    if (!vw_list_sn_stems(src_dir, stems, &stem_cnt)) return 0;\n",
        "    const char *entry_base = vw_basename(entry);\n",
        "    for (size_t i = 0u; i < stem_cnt; ++i) {\n",
        "        char fname[VW_MAX_STEM + 8u];\n",
        "        char fpath[VW_MAX_PATH];\n",
        "        snprintf(fname, sizeof(fname), \"%s.sn\", stems[i]);\n",
        "        if (is_root && strcmp(fname, entry_base) == 0) continue;\n",
        "        if (!is_root && (strcmp(fname, \"lib.sn\") == 0 || strcmp(fname, \"main.sn\") == 0)) continue;\n",
        "        if (vw_has_stem(emitted, *emitted_cnt, stems[i])) continue;\n",
        "        if (*emitted_cnt < VW_MAX_MODS) {\n",
        "            strncpy(emitted[*emitted_cnt], stems[i], VW_MAX_STEM - 1u);\n",
        "            emitted[*emitted_cnt][VW_MAX_STEM - 1u] = '\\0';\n",
        "            *emitted_cnt += 1u;\n",
        "        }\n",
        "        if (!vw_join_path(fpath, sizeof(fpath), src_dir, fname)) return 0;\n",
        "        if (!vw_append_str(src, \"mod \")) return 0;\n",
        "        if (!vw_append_str(src, stems[i])) return 0;\n",
        "        if (!vw_append_str(src, \" {\\n\")) return 0;\n",
        "        if (!vw_append_file(src, fpath)) return 0;\n",
        "        if (!vw_append_str(src, \"\\n}\\n\\n\")) return 0;\n",
        "    }\n",
        "    if (is_root) {\n",
        "        if (!vw_join_path(entry_path, sizeof(entry_path), pkg_dir, entry)) return 0;\n",
        "        if (!vw_append_file(src, entry_path)) return 0;\n",
        "        if (!vw_append_str(src, \"\\n\")) return 0;\n",
        "    }\n",
        "    return 1;\n",
        "}\n",
        "\n",
        "int main(int argc, char **argv) {\n",
        "    srx_stage2_core__lex__SrcBuf_t *src = NULL;\n",
        "    srx_stage2_core__lex__TokBuf_t *toks = NULL;\n",
        "    srx_stage2_core__parse__AstBuf_t *ast = NULL;\n",
        "    srx_stage2_core__emit__OutBuf_t *out = NULL;\n",
        "    unsigned req_idx = 0u;\n",
        "#ifdef _WIN32\n",
        "    (void)_setmode(_fileno(stdin), _O_BINARY);\n",
        "    (void)_setmode(_fileno(stdout), _O_BINARY);\n",
        "#endif\n",
        "    if (argc == 2 && strcmp(argv[1], \"--version\") == 0) {\n",
        "        puts(\"sn-verify-worker (ADR-0009)\");\n",
        "        return 0;\n",
        "    }\n",
        "    if (argc != 3 || strcmp(argv[1], \"worker\") != 0 || strcmp(argv[2], \"--stdio\") != 0) {\n",
        "        return 2;\n",
        "    }\n",
        "    src = (srx_stage2_core__lex__SrcBuf_t *)calloc(1u, sizeof(*src));\n",
        "    toks = (srx_stage2_core__lex__TokBuf_t *)calloc(1u, sizeof(*toks));\n",
        "    ast = (srx_stage2_core__parse__AstBuf_t *)calloc(1u, sizeof(*ast));\n",
        "    out = (srx_stage2_core__emit__OutBuf_t *)calloc(1u, sizeof(*out));\n",
        "    if (!src || !toks || !ast || !out) {\n",
        "        free(src); free(toks); free(ast); free(out);\n",
        "        vw_write_err(\"worker allocation failed\");\n",
        "        return 2;\n",
        "    }\n",
        "    for (req_idx = 0u; req_idx < VW_MAX_REQUESTS; ++req_idx) {\n",
        "        char *frame = NULL;\n",
        "        size_t frame_len = 0u;\n",
        "        char op[32];\n",
        "        char path[VW_MAX_PATH];\n",
        "        uint8_t strict_no_trap = 0u;\n",
        "        uint32_t root_start_off = 0u;\n",
        "        uint32_t rc = 0u;\n",
        "        int fr = vw_read_frame(&frame, &frame_len);\n",
        "        if (fr == 0) break;\n",
        "        if (fr < 0) {\n",
        "            vw_write_err(\"malformed Content-Length frame\");\n",
        "            free(src); free(toks); free(ast); free(out);\n",
        "            return 2;\n",
        "        }\n",
        "        (void)frame_len;\n",
        "        if (!vw_parse_req(frame, op, sizeof(op), path, sizeof(path), &strict_no_trap)) {\n",
        "            free(frame);\n",
        "            vw_write_err(\"invalid verify worker JSON request\");\n",
        "            continue;\n",
        "        }\n",
        "        free(frame);\n",
        "        memset(src, 0, sizeof(*src));\n",
        "        memset(toks, 0, sizeof(*toks));\n",
        "        memset(ast, 0, sizeof(*ast));\n",
        "        memset(out, 0, sizeof(*out));\n",
        "        if (strcmp(op, \"check\") == 0) {\n",
        "            if (!vw_append_file(src, path) || src->len == 0u) {\n",
        "                vw_write_err(\"failed reading target .sn file\");\n",
        "                continue;\n",
        "            }\n",
        "            root_start_off = 0u;\n",
        "        } else if (strcmp(op, \"pkg-check\") == 0) {\n",
        "            char (*emitted)[VW_MAX_STEM] = (char (*)[VW_MAX_STEM])calloc(VW_MAX_MODS, VW_MAX_STEM);\n",
        "            char (*visited)[VW_MAX_PATH] = (char (*)[VW_MAX_PATH])calloc(VW_MAX_VISITED, VW_MAX_PATH);\n",
        "            size_t emitted_cnt = 0u;\n",
        "            size_t visited_cnt = 0u;\n",
        "            int ok = 0;\n",
        "            if (emitted && visited) {\n",
        "                ok = vw_load_pkg_rec(path, 1, 0, src, &root_start_off, emitted, &emitted_cnt, visited, &visited_cnt);\n",
        "            }\n",
        "            free(emitted);\n",
        "            free(visited);\n",
        "            if (!ok || src->len == 0u) {\n",
        "                vw_write_err(\"failed loading target sn.toml package\");\n",
        "                continue;\n",
        "            }\n",
        "        } else {\n",
        "            vw_write_err(\"unsupported verify worker op\");\n",
        "            continue;\n",
        "        }\n",
        "        rc = sn_verify_source_to_json(src, toks, ast, out, strict_no_trap, root_start_off);\n",
        "        if (rc != 0u || out->overflow || out->len == 0u) {\n",
        "            vw_write_err(\"sn_verify_source_to_json failed or overflowed output buffer\");\n",
        "            continue;\n",
        "        }\n",
        "        fprintf(stdout, \"Content-Length: %lu\\r\\n\\r\\n\", (unsigned long)out->len);\n",
        "        if (fwrite(out->bytes.data, 1u, (size_t)out->len, stdout) != (size_t)out->len) {\n",
        "            free(src); free(toks); free(ast); free(out);\n",
        "            return 2;\n",
        "        }\n",
        "        (void)fflush(stdout);\n",
        "    }\n",
        "    free(src); free(toks); free(ast); free(out);\n",
        "    return 0;\n",
        "}\n",
    )
}

fn read_checked_utf8(repo_root: &Path, rel: &str) -> Result<String, String> {
    let path = repo_root.join(rel);
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        crate::reject_symlink_ancestors(parent)?;
    }
    crate::read_regular_utf8_capped(&path, MAX_WORKER_SOURCE_BYTES)
        .map_err(|e| format!("Failed reading '{rel}': {e}"))
}

fn default_worker_bin_path(repo_root: &Path) -> PathBuf {
    repo_root
        .join("target/bootstrap")
        .join(crate::compiler::exe_name("sn-verify-worker"))
}

fn compute_worker_stamp(repo_root: &Path, cc_bin: &str) -> Result<String, String> {
    let mut preimage = String::new();
    preimage.push_str("cc=");
    preimage.push_str(cc_bin);
    preimage.push('\n');
    for rel in [
        "wave4/selfhost/src/lex.sn",
        "wave4/selfhost/src/parse.sn",
        "wave4/selfhost/src/check.sn",
        "wave4/selfhost/src/emit.sn",
        "stdlib/sn-base/src/math.sn",
        "tools/sn-verify/src/domain.sn",
        "tools/sn-verify/src/analyzer.sn",
        "tools/sn-verify/src/falsify.sn",
        "tools/sn-verify/src/smt2.sn",
        "tools/sn-verify/src/report.sn",
        "tools/sn-verify/src/lib.sn",
        "tools/sn-verify-worker/sn.toml",
        "tools/sn-verify-worker/sn.lock",
        "tools/sn-verify-worker/src/main.sn",
    ] {
        let body = read_checked_utf8(repo_root, rel)?;
        preimage.push_str(rel);
        preimage.push(':');
        preimage.push_str(&crate::sha256::sha256_hex(body.as_bytes()));
        preimage.push('\n');
    }
    preimage.push_str("driver:");
    preimage.push_str(&crate::sha256::sha256_hex(
        verify_worker_driver_c_source().as_bytes(),
    ));
    preimage.push('\n');
    preimage.push_str("stage_lib:");
    preimage.push_str(&crate::sha256::sha256_hex(HOST_STAGE2_LIB_SN.as_bytes()));
    preimage.push('\n');
    Ok(crate::sha256::sha256_hex(preimage.as_bytes()))
}

fn stage_sibling_packages(repo_root: &Path, stage_dir: &Path) -> Result<PathBuf, String> {
    let sn_base_src = stage_dir.join("sn_base/src");
    let sn_verify_src = stage_dir.join("sn_verify/src");
    let stage2_src = stage_dir.join("stage2_core/src");
    let worker_src = stage_dir.join("worker/src");
    for dir in [&sn_base_src, &sn_verify_src, &stage2_src, &worker_src] {
        crate::ensure_safe_dir_nofollow(dir)?;
    }

    let math_sn = read_checked_utf8(repo_root, "stdlib/sn-base/src/math.sn")?;
    crate::write_atomic_nofollow(
        &stage_dir.join("sn_base/sn.toml"),
        STAGE_SN_BASE_TOML.as_bytes(),
    )?;
    crate::write_atomic_nofollow(&sn_base_src.join("math.sn"), math_sn.as_bytes())?;
    crate::write_atomic_nofollow(&sn_base_src.join("lib.sn"), STAGE_SN_BASE_LIB.as_bytes())?;

    crate::write_atomic_nofollow(
        &stage_dir.join("sn_verify/sn.toml"),
        STAGE_SN_VERIFY_TOML.as_bytes(),
    )?;
    for name in VERIFY_SRC_FILES {
        let rel = format!("tools/sn-verify/src/{name}");
        let body = read_checked_utf8(repo_root, &rel)?;
        crate::write_atomic_nofollow(&sn_verify_src.join(name), body.as_bytes())?;
    }

    let (lex, parse, check, emit) = read_live_selfhost_sources(repo_root)?;
    let scaled = scale_wave4_selfhost_to_host(&lex, &parse, &check, &emit)?;
    crate::write_atomic_nofollow(
        &stage_dir.join("stage2_core/sn.toml"),
        STAGE_STAGE2_CORE_TOML.as_bytes(),
    )?;
    crate::write_atomic_nofollow(&stage2_src.join("lex.sn"), scaled.lex.as_bytes())?;
    crate::write_atomic_nofollow(&stage2_src.join("parse.sn"), scaled.parse.as_bytes())?;
    crate::write_atomic_nofollow(&stage2_src.join("check.sn"), scaled.check.as_bytes())?;
    crate::write_atomic_nofollow(&stage2_src.join("emit.sn"), scaled.emit.as_bytes())?;
    crate::write_atomic_nofollow(&stage2_src.join("lib.sn"), HOST_STAGE2_LIB_SN.as_bytes())?;

    let worker_main = read_checked_utf8(repo_root, "tools/sn-verify-worker/src/main.sn")?;
    let worker_manifest = stage_dir.join("worker/sn.toml");
    crate::write_atomic_nofollow(&worker_manifest, STAGE_WORKER_TOML.as_bytes())?;
    crate::write_atomic_nofollow(&worker_src.join("main.sn"), worker_main.as_bytes())?;
    Ok(worker_manifest)
}

/// Builds (or reuses via SHA-256 stamp) the native pure-`.sn` `sn-verify-worker` binary.
pub fn build_verify_worker(
    repo_root: &Path,
    out_override: Option<&Path>,
) -> Result<PathBuf, String> {
    let out_path = match out_override {
        Some(p) if p.is_absolute() => p.to_path_buf(),
        Some(p) => repo_root.join(p),
        None => default_worker_bin_path(repo_root),
    };
    if let Some(parent) = out_path.parent().filter(|p| !p.as_os_str().is_empty()) {
        crate::ensure_safe_dir_nofollow(parent)?;
    }
    crate::compiler::reject_symlink_output_target(&out_path)?;

    let toolchain = crate::verify::detect_c11_cc_for_probe()?;
    let build_dir = repo_root.join(WORKER_BUILD_REL);
    let stamp_path = build_dir.join(WORKER_STAMP_NAME);
    let stamp = compute_worker_stamp(repo_root, &toolchain.bin)?;

    let bin_ready = fs::symlink_metadata(&out_path)
        .is_ok_and(|m| !crate::is_symlink_or_reparse(&m) && m.file_type().is_file());
    let stamp_match = fs::symlink_metadata(&stamp_path)
        .is_ok_and(|m| !crate::is_symlink_or_reparse(&m) && m.file_type().is_file())
        && crate::read_regular_utf8_capped(&stamp_path, 4096).is_ok_and(|s| s == stamp);
    if bin_ready && stamp_match {
        return Ok(out_path);
    }

    let stage_dir = build_dir.join("stage");
    let emit_dir = build_dir.join("emit");
    let abi_dir = emit_dir.join("abi");
    crate::ensure_safe_dir_nofollow(&stage_dir)?;
    crate::ensure_safe_dir_nofollow(&abi_dir)?;

    let worker_manifest = stage_sibling_packages(repo_root, &stage_dir)?;
    let srx_sn = crate::verify::resolve_srx_sn_for_probe(repo_root)?;
    let emit_out = Command::new(&srx_sn)
        .args([
            "pkg-emit-c11",
            "--profile",
            "host",
            "--trap-sink",
            "inline",
            "--out-dir",
        ])
        .arg(&emit_dir)
        .arg("--abi-dir")
        .arg(&abi_dir)
        .arg(&worker_manifest)
        .output()
        .map_err(|e| format!("Failed spawning srx-sn pkg-emit-c11 for worker: {e}"))?;
    if !emit_out.status.success() {
        return Err(format!(
            "sn-verify-worker pkg-emit-c11 failed ({:?}): {}",
            emit_out.status.code(),
            crate::verify::sanitize_stderr_snippet(&emit_out.stderr)
        ));
    }

    let driver_c = emit_dir.join("verify_worker_driver.c");
    crate::compiler::reject_symlink_output_target(&driver_c)?;
    crate::write_atomic_nofollow(&driver_c, verify_worker_driver_c_source().as_bytes())?;

    let worker_c = emit_dir.join("sn_verify_worker.c");
    let extra_flags: &[&str] = if toolchain.driver == CcDriver::MsvcCl {
        &["/wd4244"]
    } else {
        &[]
    };
    let mut cmd = toolchain.build_command(
        &[abi_dir.as_path()],
        &[worker_c.as_path(), driver_c.as_path()],
        &out_path,
        &CompileOpts {
            extra_flags,
            ..CompileOpts::default()
        },
    )?;
    let cc_out = cmd.output().map_err(|e| {
        format!(
            "Failed compiling sn-verify-worker with '{}': {e}",
            toolchain.bin
        )
    })?;
    if !cc_out.status.success() {
        return Err(format!(
            "sn-verify-worker C11 compile failed ({:?}): {}",
            cc_out.status.code(),
            crate::verify::sanitize_stderr_snippet(&cc_out.stderr)
        ));
    }

    let ver_out = Command::new(&out_path)
        .arg("--version")
        .output()
        .map_err(|e| format!("Failed smoke-testing sn-verify-worker --version: {e}"))?;
    if !ver_out.status.success() {
        return Err(format!(
            "sn-verify-worker --version failed with exit {:?}.",
            ver_out.status.code()
        ));
    }
    crate::write_atomic_nofollow(&stamp_path, stamp.as_bytes())?;
    Ok(out_path)
}

#[cfg(test)]
mod tests {
    use super::verify_worker_driver_c_source;

    #[test]
    fn driver_source_enforces_binary_stdio_framing_and_entry_symbol() {
        let src = verify_worker_driver_c_source();
        assert!(src.contains("_O_BINARY"));
        assert!(src.contains("_setmode(_fileno(stdin), _O_BINARY)"));
        assert!(src.contains("_setmode(_fileno(stdout), _O_BINARY)"));
        assert!(src.contains("Content-Length:"));
        assert!(src.contains("VW_MAX_FRAME_BYTES"));
        assert!(src.contains("VW_MAX_HEADER_BYTES"));
        assert!(src.contains("VW_MAX_HEADERS"));
        assert!(src.contains("sn_verify_source_to_json"));
        assert!(src.contains("S_ISREG"));
        assert!(src.contains("FindFirstFileA"));
        assert!(src.contains("calloc(1u, sizeof(*src))"));
    }
}
