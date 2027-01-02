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
        "#include <fcntl.h>\n",
        "#include <sys/stat.h>\n",
        "#include <unistd.h>\n",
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
        "        if (strchr(line, ':') == NULL) return -1;\n",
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
        "    if (got != content_len || memchr(buf, '\\0', content_len) != NULL) { free(buf); return -1; }\n",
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
        "static int vw_copy_checked(char *dst, size_t cap, const char *src) {\n",
        "    size_t len = src ? strlen(src) : 0u;\n",
        "    if (!dst || !src || cap == 0u || len + 1u > cap) return 0;\n",
        "    memcpy(dst, src, len + 1u);\n",
        "    return 1;\n",
        "}\n",
        "\n",
        "static int vw_str_eq_ci(const char *a, const char *b) {\n",
        "    while (*a != '\\0' && *b != '\\0') {\n",
        "        if (tolower((unsigned char)*a) != tolower((unsigned char)*b)) return 0;\n",
        "        ++a; ++b;\n",
        "    }\n",
        "    return *a == '\\0' && *b == '\\0';\n",
        "}\n",
        "\n",
        "static int vw_eq_ci_n(const char *a, size_t n, const char *lit) {\n",
        "    size_t i = 0u;\n",
        "    if (strlen(lit) != n) return 0;\n",
        "    for (i = 0u; i < n; ++i) {\n",
        "        if (tolower((unsigned char)a[i]) != tolower((unsigned char)lit[i])) return 0;\n",
        "    }\n",
        "    return 1;\n",
        "}\n",
        "\n",
        "static int vw_is_windows_reserved_stem(const char *s, size_t len) {\n",
        "    size_t stem = 0u;\n",
        "    while (stem < len && s[stem] != '.') ++stem;\n",
        "    if (stem == 3u) {\n",
        "        return vw_eq_ci_n(s, 3u, \"CON\") || vw_eq_ci_n(s, 3u, \"PRN\")\n",
        "            || vw_eq_ci_n(s, 3u, \"AUX\") || vw_eq_ci_n(s, 3u, \"NUL\");\n",
        "    }\n",
        "    if (stem == 4u && (vw_eq_ci_n(s, 3u, \"COM\") || vw_eq_ci_n(s, 3u, \"LPT\"))) {\n",
        "        return s[3] >= '1' && s[3] <= '9';\n",
        "    }\n",
        "    return 0;\n",
        "}\n",
        "\n",
        "static int vw_is_ident(const char *s, size_t len) {\n",
        "    size_t i = 0u;\n",
        "    if (!s || len == 0u) return 0;\n",
        "    if (!(isalpha((unsigned char)s[0]) || s[0] == '_')) return 0;\n",
        "    for (i = 1u; i < len; ++i) {\n",
        "        if (!(isalnum((unsigned char)s[i]) || s[i] == '_')) return 0;\n",
        "    }\n",
        "    return !vw_is_windows_reserved_stem(s, len);\n",
        "}\n",
        "\n",
        "static int vw_is_forbidden_utf8(const unsigned char *s, size_t len) {\n",
        "    size_t i = 0u;\n",
        "    while (i < len) {\n",
        "        unsigned char b0 = s[i];\n",
        "        uint32_t cp = 0u;\n",
        "        if (b0 < 0x80u) {\n",
        "            cp = b0; i += 1u;\n",
        "        } else if ((b0 & 0xE0u) == 0xC0u) {\n",
        "            if (i + 1u >= len || (s[i + 1u] & 0xC0u) != 0x80u) return 1;\n",
        "            cp = ((uint32_t)(b0 & 0x1Fu) << 6) | (uint32_t)(s[i + 1u] & 0x3Fu);\n",
        "            if (cp < 0x80u) return 1;\n",
        "            i += 2u;\n",
        "        } else if ((b0 & 0xF0u) == 0xE0u) {\n",
        "            if (i + 2u >= len || (s[i + 1u] & 0xC0u) != 0x80u\n",
        "                || (s[i + 2u] & 0xC0u) != 0x80u) return 1;\n",
        "            cp = ((uint32_t)(b0 & 0x0Fu) << 12) | ((uint32_t)(s[i + 1u] & 0x3Fu) << 6)\n",
        "                | (uint32_t)(s[i + 2u] & 0x3Fu);\n",
        "            if (cp < 0x800u || (cp >= 0xD800u && cp <= 0xDFFFu)) return 1;\n",
        "            i += 3u;\n",
        "        } else if ((b0 & 0xF8u) == 0xF0u) {\n",
        "            if (i + 3u >= len || (s[i + 1u] & 0xC0u) != 0x80u\n",
        "                || (s[i + 2u] & 0xC0u) != 0x80u || (s[i + 3u] & 0xC0u) != 0x80u) return 1;\n",
        "            cp = ((uint32_t)(b0 & 0x07u) << 18) | ((uint32_t)(s[i + 1u] & 0x3Fu) << 12)\n",
        "                | ((uint32_t)(s[i + 2u] & 0x3Fu) << 6) | (uint32_t)(s[i + 3u] & 0x3Fu);\n",
        "            if (cp < 0x10000u || cp > 0x10FFFFu) return 1;\n",
        "            i += 4u;\n",
        "        } else {\n",
        "            return 1;\n",
        "        }\n",
        "        if (cp < 0x20u || (cp >= 0x7Fu && cp <= 0x9Fu) || cp == 0x00ADu || cp == 0xFEFFu) return 1;\n",
        "        if ((cp >= 0x200Bu && cp <= 0x200Fu) || (cp >= 0x2028u && cp <= 0x202Eu)) return 1;\n",
        "        if ((cp >= 0x2060u && cp <= 0x206Fu) || cp == 0x061Cu) return 1;\n",
        "    }\n",
        "    return 0;\n",
        "}\n",
        "\n",
        "static int vw_valid_path_str(const char *p) {\n",
        "    size_t len = 0u, i = 0u, seg_st = 0u;\n",
        "    int has_fwd = 0, has_back = 0;\n",
        "    if (!p || p[0] == '\\0') return 0;\n",
        "    len = strlen(p);\n",
        "    if (len >= VW_MAX_PATH) return 0;\n",
        "    if (p[0] == ' ' || p[0] == '\\t' || p[len - 1u] == ' ' || p[len - 1u] == '\\t') return 0;\n",
        "    if (vw_is_forbidden_utf8((const unsigned char *)p, len)) return 0;\n",
        "    for (i = 0u; i < len; ++i) {\n",
        "        if (p[i] == '/') has_fwd = 1;\n",
        "        else if (p[i] == '\\\\') has_back = 1;\n",
        "        else if (p[i] == ':') {\n",
        "            if (!(i == 1u && isalpha((unsigned char)p[0]) && (len == 2u || p[2] == '/' || p[2] == '\\\\'))) return 0;\n",
        "        }\n",
        "    }\n",
        "    if (has_fwd && has_back) return 0;\n",
        "    for (i = 0u; i <= len; ++i) {\n",
        "        if (i == len || p[i] == '/' || p[i] == '\\\\') {\n",
        "            size_t slen = i - seg_st;\n",
        "            const char *seg = p + seg_st;\n",
        "            if (slen > 0u) {\n",
        "                int is_drv = (seg_st == 0u && slen == 2u && isalpha((unsigned char)seg[0]) && seg[1] == ':');\n",
        "                if (!is_drv) {\n",
        "                    size_t k = 0u; int ws_only = 1;\n",
        "                    for (k = 0u; k < slen; ++k) if (seg[k] != ' ' && seg[k] != '\\t') { ws_only = 0; break; }\n",
        "                    if (ws_only) return 0;\n",
        "                    if (seg[slen - 1u] == ' ' || seg[slen - 1u] == '\\t') return 0;\n",
        "                    if (!(slen == 2u && seg[0] == '.' && seg[1] == '.') && slen > 1u && seg[slen - 1u] == '.') return 0;\n",
        "                    if (vw_is_windows_reserved_stem(seg, slen)) return 0;\n",
        "                }\n",
        "            }\n",
        "            seg_st = i + 1u;\n",
        "        }\n",
        "    }\n",
        "    return 1;\n",
        "}\n",
        "\n",
        "static int vw_parse_u64(const char **pp, uint64_t *out) {\n",
        "    const char *p = *pp;\n",
        "    uint64_t v = 0u;\n",
        "    size_t digits = 0u;\n",
        "    if (*p < '0' || *p > '9') return 0;\n",
        "    if (*p == '0' && p[1] >= '0' && p[1] <= '9') return 0;\n",
        "    while (*p >= '0' && *p <= '9') {\n",
        "        uint64_t d = (uint64_t)(*p - '0');\n",
        "        if (v > (UINT64_MAX - d) / 10u) return 0;\n",
        "        v = v * 10u + d;\n",
        "        digits += 1u;\n",
        "        ++p;\n",
        "    }\n",
        "    if (digits == 0u) return 0;\n",
        "    *out = v;\n",
        "    *pp = p;\n",
        "    return 1;\n",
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
        "        } else if (c < 0x20u || c == 0x7fu) {\n",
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
        "    int saw_ver = 0, saw_op = 0, saw_path = 0, saw_lane = 0;\n",
        "    int saw_strict = 0, saw_rlimit = 0, saw_timeout = 0, saw_cache = 0, saw_cvc5 = 0;\n",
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
        "            if (saw_ver || !vw_parse_u64(&p, &v) || v != 1u) return 0;\n",
        "            saw_ver = 1;\n",
        "        } else if (strcmp(key, \"op\") == 0) {\n",
        "            if (saw_op || !vw_parse_json_str(&p, op, op_cap)) return 0;\n",
        "            saw_op = 1;\n",
        "        } else if (strcmp(key, \"path\") == 0) {\n",
        "            if (saw_path || !vw_parse_json_str(&p, path, path_cap)) return 0;\n",
        "            if (!vw_valid_path_str(path)) return 0;\n",
        "            saw_path = 1;\n",
        "        } else if (strcmp(key, \"lane\") == 0) {\n",
        "            char lane[16];\n",
        "            if (saw_lane || !vw_parse_json_str(&p, lane, sizeof(lane))) return 0;\n",
        "            if (strcmp(lane, \"v1\") != 0 && strcmp(lane, \"v2\") != 0) return 0;\n",
        "            saw_lane = 1;\n",
        "        } else if (strcmp(key, \"strict_no_trap\") == 0) {\n",
        "            if (saw_strict) return 0;\n",
        "            if (strncmp(p, \"true\", 4u) == 0) { *strict_no_trap = 1u; p += 4; }\n",
        "            else if (strncmp(p, \"false\", 5u) == 0) { *strict_no_trap = 0u; p += 5; }\n",
        "            else return 0;\n",
        "            saw_strict = 1;\n",
        "        } else if (strcmp(key, \"rlimit\") == 0) {\n",
        "            uint64_t v = 0u;\n",
        "            if (saw_rlimit || !vw_parse_u64(&p, &v)) return 0;\n",
        "            saw_rlimit = 1;\n",
        "        } else if (strcmp(key, \"timeout_ms\") == 0) {\n",
        "            uint64_t v = 0u;\n",
        "            if (saw_timeout || !vw_parse_u64(&p, &v)) return 0;\n",
        "            saw_timeout = 1;\n",
        "        } else if (strcmp(key, \"cache_dir\") == 0 || strcmp(key, \"cvc5_path\") == 0) {\n",
        "            int *seen = (strcmp(key, \"cache_dir\") == 0) ? &saw_cache : &saw_cvc5;\n",
        "            if (*seen) return 0;\n",
        "            if (strncmp(p, \"null\", 4u) == 0) { p += 4; }\n",
        "            else {\n",
        "                char tmp[VW_MAX_PATH];\n",
        "                if (!vw_parse_json_str(&p, tmp, sizeof(tmp))) return 0;\n",
        "                if (tmp[0] == '\\0' || !vw_valid_path_str(tmp)) return 0;\n",
        "            }\n",
        "            *seen = 1;\n",
        "        } else {\n",
        "            return 0;\n",
        "        }\n",
        "        p = vw_skip_ws(p);\n",
        "        if (*p == ',') { p = vw_skip_ws(p + 1); continue; }\n",
        "        if (*p == '}') { p = vw_skip_ws(p + 1); break; }\n",
        "        return 0;\n",
        "    }\n",
        "    if (*p != '\\0') return 0;\n",
        "    return saw_ver && saw_op && saw_path && vw_valid_path_str(path);\n",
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
        "static int vw_is_symlink_path(const char *path) {\n",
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
        "static int vw_is_regular_dir(const char *path) {\n",
        "#ifdef _WIN32\n",
        "    DWORD attrs = GetFileAttributesA(path);\n",
        "    if (attrs == INVALID_FILE_ATTRIBUTES) return 0;\n",
        "    if ((attrs & FILE_ATTRIBUTE_REPARSE_POINT) != 0u) return 0;\n",
        "    return (attrs & FILE_ATTRIBUTE_DIRECTORY) != 0u;\n",
        "#else\n",
        "    struct stat st;\n",
        "    if (lstat(path, &st) != 0) return 0;\n",
        "    return S_ISDIR(st.st_mode);\n",
        "#endif\n",
        "}\n",
        "\n",
        "static int vw_is_system_root_symlink(const char *path) {\n",
        "#ifdef __APPLE__\n",
        "    const char *exp = NULL;\n",
        "    char target[64];\n",
        "    ssize_t n = 0;\n",
        "    if (!path) return 0;\n",
        "    if (strcmp(path, \"/tmp\") == 0) exp = \"private/tmp\";\n",
        "    else if (strcmp(path, \"/var\") == 0) exp = \"private/var\";\n",
        "    else if (strcmp(path, \"/etc\") == 0) exp = \"private/etc\";\n",
        "    else return 0;\n",
        "    n = readlink(path, target, sizeof(target) - 1u);\n",
        "    if (n <= 0 || (size_t)n >= sizeof(target)) return 0;\n",
        "    target[(size_t)n] = '\\0';\n",
        "    return strcmp(target, exp) == 0 || (target[0] == '/' && strcmp(target + 1, exp) == 0);\n",
        "#else\n",
        "    (void)path;\n",
        "    return 0;\n",
        "#endif\n",
        "}\n",
        "\n",
        "static int vw_check_ancestors_nofollow(const char *path) {\n",
        "    char prefix[VW_MAX_PATH];\n",
        "    size_t len = 0u, i = 0u;\n",
        "    if (!vw_valid_path_str(path)) return 0;\n",
        "    len = strlen(path);\n",
        "    for (i = 0u; i < len; ++i) {\n",
        "        if (path[i] == '/' || path[i] == '\\\\') {\n",
        "            if (i == 0u) continue;\n",
        "            if (i == 2u && isalpha((unsigned char)path[0]) && path[1] == ':') continue;\n",
        "            if (i == 1u && path[0] == '.') continue;\n",
        "            memcpy(prefix, path, i);\n",
        "            prefix[i] = '\\0';\n",
        "            if (vw_is_system_root_symlink(prefix)) continue;\n",
        "            if (vw_is_symlink_path(prefix)) return 0;\n",
        "        }\n",
        "    }\n",
        "    return 1;\n",
        "}\n",
        "\n",
        "static int vw_check_path_nofollow(const char *path, int want_dir) {\n",
        "    if (!vw_check_ancestors_nofollow(path)) return 0;\n",
        "    if (vw_is_symlink_path(path)) return 0;\n",
        "    return want_dir ? vw_is_regular_dir(path) : vw_is_regular_file(path);\n",
        "}\n",
        "\n",
        "static FILE *vw_open_regular_read(const char *path) {\n",
        "    if (!vw_check_path_nofollow(path, 0)) return NULL;\n",
        "#ifdef _WIN32\n",
        "    return fopen(path, \"rb\");\n",
        "#else\n",
        "    struct stat st;\n",
        "    int flags = O_RDONLY;\n",
        "    int fd = -1;\n",
        "    FILE *f = NULL;\n",
        "#ifdef O_NOFOLLOW\n",
        "    flags |= O_NOFOLLOW;\n",
        "#endif\n",
        "#ifdef O_NONBLOCK\n",
        "    flags |= O_NONBLOCK;\n",
        "#endif\n",
        "    fd = open(path, flags);\n",
        "    if (fd < 0) return NULL;\n",
        "    if (fstat(fd, &st) != 0 || !S_ISREG(st.st_mode)) { close(fd); return NULL; }\n",
        "    f = fdopen(fd, \"rb\");\n",
        "    if (!f) { close(fd); return NULL; }\n",
        "    return f;\n",
        "#endif\n",
        "}\n",
        "\n",
        "static int vw_append_file(srx_stage2_core__lex__SrcBuf_t *src, const char *path) {\n",
        "    FILE *f = NULL;\n",
        "    unsigned char chunk[4096];\n",
        "    size_t n = 0u;\n",
        "    f = vw_open_regular_read(path);\n",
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
        "    if (cap == 0u) return 0;\n",
        "    f = vw_open_regular_read(path);\n",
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
        "    if (!vw_check_ancestors_nofollow(src_dir)) return 0;\n",
        "    if (vw_is_symlink_path(src_dir)) return 0;\n",
        "#ifdef _WIN32\n",
        "    {\n",
        "        DWORD dattrs = GetFileAttributesA(src_dir);\n",
        "        if (dattrs == INVALID_FILE_ATTRIBUTES) { *out_cnt = 0u; return 1; }\n",
        "        if ((dattrs & FILE_ATTRIBUTE_REPARSE_POINT) != 0u || (dattrs & FILE_ATTRIBUTE_DIRECTORY) == 0u) return 0;\n",
        "    }\n",
        "    char pat[VW_MAX_PATH];\n",
        "    WIN32_FIND_DATAA fd;\n",
        "    HANDLE h = INVALID_HANDLE_VALUE;\n",
        "    if (!vw_join_path(pat, sizeof(pat), src_dir, \"*.sn\")) return 0;\n",
        "    h = FindFirstFileA(pat, &fd);\n",
        "    if (h == INVALID_HANDLE_VALUE) { *out_cnt = 0u; return 1; }\n",
        "    do {\n",
        "        size_t flen = strlen(fd.cFileName);\n",
        "        if ((fd.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT) != 0u) { FindClose(h); return 0; }\n",
        "        if ((fd.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY) != 0u) continue;\n",
        "        if (flen > 3u && strcmp(fd.cFileName + flen - 3u, \".sn\") == 0) {\n",
        "            size_t slen = flen - 3u;\n",
        "            if (slen >= VW_MAX_STEM || cnt >= VW_MAX_MODS || !vw_is_ident(fd.cFileName, slen)) { FindClose(h); return 0; }\n",
        "            memcpy(stems[cnt], fd.cFileName, slen);\n",
        "            stems[cnt][slen] = '\\0';\n",
        "            cnt += 1u;\n",
        "        }\n",
        "    } while (FindNextFileA(h, &fd));\n",
        "    FindClose(h);\n",
        "#else\n",
        "    struct stat dst;\n",
        "    DIR *d = NULL;\n",
        "    struct dirent *ent = NULL;\n",
        "    if (lstat(src_dir, &dst) != 0) { *out_cnt = 0u; return 1; }\n",
        "    if (S_ISLNK(dst.st_mode) || !S_ISDIR(dst.st_mode)) return 0;\n",
        "    d = opendir(src_dir);\n",
        "    if (!d) return 0;\n",
        "    while ((ent = readdir(d)) != NULL) {\n",
        "        size_t flen = strlen(ent->d_name);\n",
        "        if (flen > 3u && strcmp(ent->d_name + flen - 3u, \".sn\") == 0) {\n",
        "            char epath[VW_MAX_PATH];\n",
        "            size_t slen = flen - 3u;\n",
        "            if (!vw_join_path(epath, sizeof(epath), src_dir, ent->d_name)) { closedir(d); return 0; }\n",
        "            if (vw_is_symlink_path(epath)) { closedir(d); return 0; }\n",
        "            if (!vw_is_regular_file(epath)) continue;\n",
        "            if (slen >= VW_MAX_STEM || cnt >= VW_MAX_MODS || !vw_is_ident(ent->d_name, slen)) { closedir(d); return 0; }\n",
        "            memcpy(stems[cnt], ent->d_name, slen);\n",
        "            stems[cnt][slen] = '\\0';\n",
        "            cnt += 1u;\n",
        "        }\n",
        "    }\n",
        "    closedir(d);\n",
        "#endif\n",
        "    if (cnt > 1u) {\n",
        "        size_t i = 0u, j = 0u;\n",
        "        qsort(stems, cnt, VW_MAX_STEM, vw_cmp_stem);\n",
        "        for (i = 0u; i < cnt; ++i) {\n",
        "            for (j = i + 1u; j < cnt; ++j) {\n",
        "                if (vw_str_eq_ci(stems[i], stems[j])) return 0;\n",
        "            }\n",
        "        }\n",
        "    }\n",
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
        "static int vw_is_section(const char *s, const char *hdr) {\n",
        "    size_t hl = strlen(hdr);\n",
        "    if (strncmp(s, hdr, hl) != 0) return 0;\n",
        "    s += hl;\n",
        "    while (*s == ' ' || *s == '\\t') ++s;\n",
        "    return *s == '\\0' || *s == '#';\n",
        "}\n",
        "\n",
        "static void vw_strip_comment(char *line) {\n",
        "    int in_q = 0, esc = 0;\n",
        "    char *p = line;\n",
        "    while (*p != '\\0') {\n",
        "        if (in_q) {\n",
        "            if (esc) esc = 0;\n",
        "            else if (*p == '\\\\') esc = 1;\n",
        "            else if (*p == '\"') in_q = 0;\n",
        "        } else if (*p == '\"') {\n",
        "            in_q = 1;\n",
        "        } else if (*p == '#') {\n",
        "            *p = '\\0';\n",
        "            return;\n",
        "        }\n",
        "        ++p;\n",
        "    }\n",
        "}\n",
        "\n",
        "static const char *vw_find_key_eq(const char *s, const char *key) {\n",
        "    size_t kl = strlen(key);\n",
        "    int in_q = 0, esc = 0;\n",
        "    const char *p = s;\n",
        "    while (*p != '\\0') {\n",
        "        if (in_q) {\n",
        "            if (esc) esc = 0;\n",
        "            else if (*p == '\\\\') esc = 1;\n",
        "            else if (*p == '\"') in_q = 0;\n",
        "            ++p; continue;\n",
        "        }\n",
        "        if (*p == '\"') { in_q = 1; ++p; continue; }\n",
        "        if (strncmp(p, key, kl) == 0 && (p == s || (!isalnum((unsigned char)p[-1]) && p[-1] != '_'))) {\n",
        "            const char *q = p + kl;\n",
        "            while (*q == ' ' || *q == '\\t') ++q;\n",
        "            if (*q == '=') return q;\n",
        "        }\n",
        "        ++p;\n",
        "    }\n",
        "    return NULL;\n",
        "}\n",
        "\n",
        "static int vw_parse_manifest(const char *text, char *entry, size_t entry_cap, char deps[VW_MAX_DEPS][VW_MAX_PATH], size_t *dep_cnt) {\n",
        "    const char *p = text;\n",
        "    int in_pkg = 0, in_deps = 0, saw_entry = 0;\n",
        "    *dep_cnt = 0u;\n",
        "    entry[0] = '\\0';\n",
        "    while (*p != '\\0') {\n",
        "        char line[1024];\n",
        "        size_t n = 0u;\n",
        "        const char *s = NULL;\n",
        "        while (*p != '\\0' && *p != '\\n') {\n",
        "            if (*p != '\\r') {\n",
        "                if (n + 1u >= sizeof(line)) return 0;\n",
        "                line[n++] = *p;\n",
        "            }\n",
        "            ++p;\n",
        "        }\n",
        "        if (*p == '\\n') ++p;\n",
        "        line[n] = '\\0';\n",
        "        s = vw_skip_ws(line);\n",
        "        if (*s == '\\0' || *s == '#') continue;\n",
        "        if (*s == '[') {\n",
        "            in_pkg = vw_is_section(s, \"[package]\");\n",
        "            in_deps = vw_is_section(s, \"[dependencies]\");\n",
        "            continue;\n",
        "        }\n",
        "        vw_strip_comment(line);\n",
        "        s = vw_skip_ws(line);\n",
        "        if (*s == '\\0') continue;\n",
        "        if (in_pkg && strncmp(s, \"entry\", 5u) == 0 && (s[5] == ' ' || s[5] == '\\t' || s[5] == '=')) {\n",
        "            const char *eq = strchr(s + 5, '=');\n",
        "            if (saw_entry || !eq || !vw_extract_quoted(eq + 1, entry, entry_cap)) return 0;\n",
        "            if (vw_is_forbidden_utf8((const unsigned char *)entry, strlen(entry))) return 0;\n",
        "            saw_entry = 1;\n",
        "        } else if (in_deps) {\n",
        "            const char *eq = vw_find_key_eq(s, \"path\");\n",
        "            if (eq) {\n",
        "                if (*dep_cnt >= VW_MAX_DEPS) return 0;\n",
        "                if (!vw_extract_quoted(eq + 1, deps[*dep_cnt], VW_MAX_PATH)) return 0;\n",
        "                if (vw_is_forbidden_utf8((const unsigned char *)deps[*dep_cnt], strlen(deps[*dep_cnt]))) return 0;\n",
        "                *dep_cnt += 1u;\n",
        "            }\n",
        "        }\n",
        "    }\n",
        "    return saw_entry && entry[0] != '\\0';\n",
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
        "    if (!vw_valid_path_str(manifest_path) || !vw_check_path_nofollow(manifest_path, 0)) return 0;\n",
        "    if (!vw_read_file_text(manifest_path, toml_text, sizeof(toml_text))) return 0;\n",
        "    if (!vw_parse_manifest(toml_text, entry, sizeof(entry), deps, &dep_cnt)) return 0;\n",
        "    if (entry[0] == '\\0' || entry[0] == '/' || entry[0] == '\\\\' || strchr(entry, ':') != NULL) return 0;\n",
        "    if (strstr(entry, \"..\") != NULL || !vw_valid_path_str(entry)) return 0;\n",
        "    vw_parent_dir(manifest_path, pkg_dir, sizeof(pkg_dir));\n",
        "    if (!is_root) {\n",
        "        for (size_t v = 0u; v < *visited_cnt; ++v) {\n",
        "            if (strcmp(visited[v], pkg_dir) == 0) return 1;\n",
        "        }\n",
        "        if (*visited_cnt >= VW_MAX_VISITED || !vw_copy_checked(visited[*visited_cnt], VW_MAX_PATH, pkg_dir)) return 0;\n",
        "        *visited_cnt += 1u;\n",
        "    }\n",
        "    for (size_t d = 0u; d < dep_cnt; ++d) {\n",
        "        char dep_dir[VW_MAX_PATH];\n",
        "        char dep_manifest[VW_MAX_PATH];\n",
        "        if (deps[d][0] == '\\0' || deps[d][0] == '/' || deps[d][0] == '\\\\' || strchr(deps[d], ':') != NULL) return 0;\n",
        "        if (!vw_valid_path_str(deps[d])) return 0;\n",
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
        "        int fnl = snprintf(fname, sizeof(fname), \"%s.sn\", stems[i]);\n",
        "        if (fnl < 0 || (size_t)fnl >= sizeof(fname)) return 0;\n",
        "        if (is_root && strcmp(fname, entry_base) == 0) continue;\n",
        "        if (!is_root && (strcmp(fname, \"lib.sn\") == 0 || strcmp(fname, \"main.sn\") == 0)) continue;\n",
        "        if (vw_has_stem(emitted, *emitted_cnt, stems[i])) continue;\n",
        "        if (*emitted_cnt >= VW_MAX_MODS || !vw_copy_checked(emitted[*emitted_cnt], VW_MAX_STEM, stems[i])) return 0;\n",
        "        *emitted_cnt += 1u;\n",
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

fn compute_worker_stamp(repo_root: &Path, cc_bin: &str, out_path: &Path) -> Result<String, String> {
    let mut preimage = String::new();
    preimage.push_str("cc=");
    preimage.push_str(cc_bin);
    preimage.push('\n');
    preimage.push_str("out=");
    preimage.push_str(&out_path.to_string_lossy());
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
    crate::reject_symlink_ancestors(&build_dir)?;
    let stamp_path = build_dir.join(WORKER_STAMP_NAME);
    let stamp = compute_worker_stamp(repo_root, &toolchain.bin, &out_path)?;

    let bin_ready = fs::symlink_metadata(&out_path)
        .is_ok_and(|m| !crate::is_symlink_or_reparse(&m) && m.file_type().is_file());
    let stamp_match = fs::symlink_metadata(&stamp_path)
        .is_ok_and(|m| !crate::is_symlink_or_reparse(&m) && m.file_type().is_file())
        && crate::read_regular_utf8_capped(&stamp_path, 4096).is_ok_and(|s| s == stamp);
    if out_override.is_none() && bin_ready && stamp_match {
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
    smoke_test_verify_worker(&out_path)?;
    crate::write_atomic_nofollow(&stamp_path, stamp.as_bytes())?;
    Ok(out_path)
}

fn json_escape_str(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c => out.push(c),
        }
    }
    out
}

fn run_worker_frame(bin_path: &Path, body: &[u8]) -> Result<(Option<i32>, String), String> {
    use std::io::Write;
    use std::process::Stdio;
    let mut child = Command::new(bin_path)
        .args(["worker", "--stdio"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("Failed spawning sn-verify-worker smoke test: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        let header = format!("Content-Length: {}\r\n\r\n", body.len());
        stdin
            .write_all(header.as_bytes())
            .and_then(|()| stdin.write_all(body))
            .map_err(|e| format!("Failed writing smoke frame to sn-verify-worker: {e}"))?;
    }
    let output = child
        .wait_with_output()
        .map_err(|e| format!("Failed waiting for sn-verify-worker smoke test: {e}"))?;
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    Ok((output.status.code(), stdout))
}

fn smoke_test_verify_worker(bin_path: &Path) -> Result<(), String> {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp = std::env::temp_dir().join(format!(
        "sn-xtask-verify-worker-smoke-{}-{nanos}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&tmp);
    crate::ensure_safe_dir_nofollow(&tmp)?;
    let res = (|| -> Result<(), String> {
        let ok_sn = tmp.join("ok.sn");
        crate::write_atomic_nofollow(&ok_sn, b"pub fn ok(x: U32) -> U32 ! {} { x }\n")?;
        let ok_esc = json_escape_str(&ok_sn.to_string_lossy());

        let valid_req = format!("{{\"schema_version\":1,\"op\":\"check\",\"path\":\"{ok_esc}\"}}");
        let (code, resp) = run_worker_frame(bin_path, valid_req.as_bytes())?;
        if code != Some(0) || !resp.contains("Content-Length:") || !resp.contains("\"ok\":true") {
            return Err(format!(
                "verify-worker valid check failed ({code:?}): {resp}"
            ));
        }

        let mut nul_req = valid_req.into_bytes();
        nul_req.extend_from_slice(b"\0tail");
        let (code, resp) = run_worker_frame(bin_path, &nul_req)?;
        if code != Some(2) || !resp.contains("\"ok\":false") {
            return Err(format!(
                "verify-worker NUL frame unexpected ({code:?}): {resp}"
            ));
        }

        for (label, bad_json) in [
            (
                "dup schema_version",
                format!(
                    "{{\"schema_version\":1,\"schema_version\":1,\"op\":\"check\",\"path\":\"{ok_esc}\"}}"
                ),
            ),
            (
                "dup path",
                format!(
                    "{{\"schema_version\":1,\"op\":\"check\",\"path\":\"{ok_esc}\",\"path\":\"{ok_esc}\"}}"
                ),
            ),
            (
                "leading-zero schema_version",
                format!("{{\"schema_version\":01,\"op\":\"check\",\"path\":\"{ok_esc}\"}}"),
            ),
            (
                "overflow schema_version",
                format!(
                    "{{\"schema_version\":18446744073709551617,\"op\":\"check\",\"path\":\"{ok_esc}\"}}"
                ),
            ),
            (
                "padded whitespace path",
                "{\"schema_version\":1,\"op\":\"check\",\"path\":\" a.sn\"}".to_owned(),
            ),
            (
                "mixed separator path",
                "{\"schema_version\":1,\"op\":\"check\",\"path\":\"a/b\\\\c.sn\"}".to_owned(),
            ),
        ] {
            let (code, resp) = run_worker_frame(bin_path, bad_json.as_bytes())?;
            if code != Some(0) || !resp.contains("\"ok\":false") {
                return Err(format!(
                    "verify-worker {label} unexpected ({code:?}): {resp}"
                ));
            }
        }

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let real_dir = tmp.join("real");
            crate::ensure_safe_dir_nofollow(&real_dir)?;
            let real_sn = real_dir.join("mod.sn");
            crate::write_atomic_nofollow(&real_sn, b"pub fn ok(x: U32) -> U32 ! {} { x }\n")?;
            let real_toml = real_dir.join("sn.toml");
            crate::write_atomic_nofollow(&real_toml, STAGE_STAGE2_CORE_TOML.as_bytes())?;
            let link_dir = tmp.join("link_dir");
            symlink(&real_dir, &link_dir).map_err(|e| e.to_string())?;
            for (label, op, target) in [
                ("symlink check", "check", link_dir.join("mod.sn")),
                ("symlink pkg-check", "pkg-check", link_dir.join("sn.toml")),
            ] {
                let esc = json_escape_str(&target.to_string_lossy());
                let req = format!("{{\"schema_version\":1,\"op\":\"{op}\",\"path\":\"{esc}\"}}");
                let (code, resp) = run_worker_frame(bin_path, req.as_bytes())?;
                if !resp.contains("\"ok\":false") {
                    return Err(format!(
                        "verify-worker {label} unexpected ({code:?}): {resp}"
                    ));
                }
            }

            let pkg_dir = tmp.join("sym_pkg");
            let ext_src = tmp.join("ext_src");
            crate::ensure_safe_dir_nofollow(&pkg_dir)?;
            crate::ensure_safe_dir_nofollow(&ext_src)?;
            crate::write_atomic_nofollow(
                &ext_src.join("helper.sn"),
                b"pub fn h() -> U32 ! {} { 1 }\n",
            )?;
            crate::write_atomic_nofollow(
                &ext_src.join("lib.sn"),
                b"pub fn main_ok() -> U32 ! {} { 1 }\n",
            )?;
            let pkg_toml = pkg_dir.join("sn.toml");
            crate::write_atomic_nofollow(&pkg_toml, STAGE_STAGE2_CORE_TOML.as_bytes())?;
            symlink(&ext_src, pkg_dir.join("src")).map_err(|e| e.to_string())?;
            let esc = json_escape_str(&pkg_toml.to_string_lossy());
            let req = format!("{{\"schema_version\":1,\"op\":\"pkg-check\",\"path\":\"{esc}\"}}");
            let (code, resp) = run_worker_frame(bin_path, req.as_bytes())?;
            if !resp.contains("\"ok\":false") {
                return Err(format!(
                    "verify-worker symlink src pkg-check unexpected ({code:?}): {resp}"
                ));
            }
        }
        Ok(())
    })();
    let _ = fs::remove_dir_all(&tmp);
    res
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
        assert!(src.contains("O_NOFOLLOW"));
        assert!(src.contains("O_NONBLOCK"));
        assert!(src.contains("vw_check_path_nofollow"));
        assert!(src.contains("vw_is_system_root_symlink"));
        assert!(src.contains("vw_valid_path_str"));
        assert!(src.contains("vw_parse_u64"));
        assert!(src.contains("memchr"));
        assert!(!src.contains("strncpy"));
    }
}
