//! Embedded strict ISO `C11 ∩ C23` `stdlib-index`, `grammar-ebnf`, and `guide` CLI handlers (`ADR-0009`).

use std::fmt::Write as _;

const ASSET_STDLIB_INDEX: &str = include_str!("../../../compiler/srx-sn/assets/stdlib_index.yaml");
const ASSET_SN_LARK: &str = include_str!("../../../compiler/srx-sn/assets/sn.lark");
const ASSET_SN_GBNF: &str = include_str!("../../../compiler/srx-sn/assets/sn.gbnf");

const GUIDE_TOPICS: [(&str, &str, &str); 9] = [
    (
        "base",
        "s0_asset_guide_base",
        include_str!("../../../compiler/srx-sn/assets/guide_base.yaml"),
    ),
    (
        "slice",
        "s0_asset_guide_slice",
        include_str!("../../../compiler/srx-sn/assets/guide_slice.yaml"),
    ),
    (
        "lease",
        "s0_asset_guide_lease",
        include_str!("../../../compiler/srx-sn/assets/guide_lease.yaml"),
    ),
    (
        "math",
        "s0_asset_guide_math",
        include_str!("../../../compiler/srx-sn/assets/guide_math.yaml"),
    ),
    (
        "crypto",
        "s0_asset_guide_crypto",
        include_str!("../../../compiler/srx-sn/assets/guide_crypto.yaml"),
    ),
    (
        "sys",
        "s0_asset_guide_sys",
        include_str!("../../../compiler/srx-sn/assets/guide_sys.yaml"),
    ),
    (
        "entropy",
        "s0_asset_guide_entropy",
        include_str!("../../../compiler/srx-sn/assets/guide_entropy.yaml"),
    ),
    (
        "reactor",
        "s0_asset_guide_reactor",
        include_str!("../../../compiler/srx-sn/assets/guide_reactor.yaml"),
    ),
    (
        "spsc",
        "s0_asset_guide_spsc",
        include_str!("../../../compiler/srx-sn/assets/guide_spsc.yaml"),
    ),
];

/// Conservative BPE-safe token estimator matching `srx_sn::guide::estimate_token_count`.
fn estimate_token_count(text: &str) -> usize {
    let mut subwords = 0usize;
    let mut in_word = false;
    for ch in text.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            if !in_word {
                subwords += 1;
                in_word = true;
            }
        } else {
            in_word = false;
            if !ch.is_whitespace() {
                subwords += 1;
            }
        }
    }
    subwords.max(text.len().div_ceil(4))
}

/// Counts grammar rule definitions matching `srx_sn::guide::validate_ebnf_grammar`.
fn count_ebnf_rules(ebnf: &str) -> usize {
    let mut rule_count = 0usize;
    for raw_line in ebnf.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with("//") || line.starts_with('%') {
            continue;
        }
        if let Some((lhs, _)) = line.split_once(':') {
            let name = lhs.trim();
            if !name.is_empty()
                && !name.starts_with('|')
                && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            {
                rule_count += 1;
            }
        }
    }
    rule_count
}

/// Emits a strict ISO `C11 ∩ C23` byte array (avoiding MSVC `C2026` string-literal limits).
fn format_c_byte_array(buf: &mut String, sym: &str, bytes: &[u8]) {
    if bytes.is_empty() {
        let _ = writeln!(buf, "static const unsigned char {sym}[1] = {{ 0u }};");
        return;
    }
    let _ = writeln!(
        buf,
        "static const unsigned char {sym}[{}] = {{",
        bytes.len()
    );
    for chunk in bytes.chunks(16) {
        buf.push_str("    ");
        for (idx, b) in chunk.iter().enumerate() {
            if idx > 0 {
                buf.push_str(", ");
            }
            let _ = write!(buf, "{b}u");
        }
        buf.push_str(",\n");
    }
    buf.push_str("};\n\n");
}

const GUIDE_HELPERS_AND_CMDS_C: &str = concat!(
    "typedef struct {\n",
    "    const char *name;\n",
    "    const unsigned char *data;\n",
    "    size_t len;\n",
    "    size_t tokens;\n",
    "} S0GuideEntry;\n",
    "\n",
    "static int s0_fputs_json_escaped(const unsigned char *buf, size_t len, FILE *out) {\n",
    "    size_t i = 0u;\n",
    "    for (i = 0u; i < len; ++i) {\n",
    "        unsigned char c = buf[i];\n",
    "        if (c == '\"') { if (fputs(\"\\\\\\\"\", out) == EOF) return 0; }\n",
    "        else if (c == '\\\\') { if (fputs(\"\\\\\\\\\", out) == EOF) return 0; }\n",
    "        else if (c == '\\n') { if (fputs(\"\\\\n\", out) == EOF) return 0; }\n",
    "        else if (c == '\\r') { if (fputs(\"\\\\r\", out) == EOF) return 0; }\n",
    "        else if (c == '\\t') { if (fputs(\"\\\\t\", out) == EOF) return 0; }\n",
    "        else if (c < 0x20u || c == 0x7fu) {\n",
    "            if (fprintf(out, \"\\\\u%04x\", (unsigned int)c) < 0) return 0;\n",
    "        } else {\n",
    "            if (fputc((int)c, out) == EOF) return 0;\n",
    "        }\n",
    "    }\n",
    "    return 1;\n",
    "}\n",
    "\n",
    "static int s0_parse_strict_u64(const char *s, uint64_t *out) {\n",
    "    uint64_t val = 0u;\n",
    "    size_t i = 0u;\n",
    "    if (!s || s[0] == '\\0') return 0;\n",
    "    if (s[0] == '0' && s[1] != '\\0') return 0;\n",
    "    for (i = 0u; s[i] != '\\0'; ++i) {\n",
    "        unsigned char c = (unsigned char)s[i];\n",
    "        uint64_t d = 0u;\n",
    "        if (c < '0' || c > '9') return 0;\n",
    "        d = (uint64_t)(c - '0');\n",
    "        if (val > (UINT64_MAX - d) / 10u) return 0;\n",
    "        val = val * 10u + d;\n",
    "    }\n",
    "    *out = val;\n",
    "    return 1;\n",
    "}\n",
    "\n",
    "static int s0_write_stdout_bytes(const unsigned char *buf, size_t len) {\n",
    "    if (len > 0u && fwrite(buf, 1u, len, stdout) != len) return 1;\n",
    "    if (fflush(stdout) != 0) return 1;\n",
    "    return 0;\n",
    "}\n",
    "\n",
    "static void s0_fputs_sanitized_token(const char *s, FILE *out) {\n",
    "    size_t i = 0u;\n",
    "    if (!s) return;\n",
    "    for (i = 0u; i < 64u && s[i] != '\\0'; ++i) {\n",
    "        unsigned char c = (unsigned char)s[i];\n",
    "        if (c >= 0x20u && c <= 0x7eu) {\n",
    "            fputc((int)c, out);\n",
    "        } else {\n",
    "            fputc('?', out);\n",
    "        }\n",
    "    }\n",
    "}\n",
    "\n",
    "static int s0_is_ascii_ws(unsigned char c) {\n",
    "    return c == ' ' || c == '\\t' || c == '\\r' || c == '\\n';\n",
    "}\n",
    "\n",
    "static const S0GuideEntry *s0_find_guide_entry(const char *raw_topic) {\n",
    "    const char *start = raw_topic;\n",
    "    size_t len = 0u;\n",
    "    size_t i = 0u;\n",
    "    if (!raw_topic) return NULL;\n",
    "    while (*start != '\\0' && s0_is_ascii_ws((unsigned char)*start)) ++start;\n",
    "    len = strlen(start);\n",
    "    while (len > 0u && s0_is_ascii_ws((unsigned char)start[len - 1u])) --len;\n",
    "    for (i = 0u; i < sizeof(S0_GUIDE_ENTRIES) / sizeof(S0_GUIDE_ENTRIES[0]); ++i) {\n",
    "        const char *name = S0_GUIDE_ENTRIES[i].name;\n",
    "        if (strlen(name) == len && memcmp(name, start, len) == 0) {\n",
    "            return &S0_GUIDE_ENTRIES[i];\n",
    "        }\n",
    "    }\n",
    "    return NULL;\n",
    "}\n",
    "\n",
    "static void s0_print_valid_topics(FILE *out) {\n",
    "    size_t i = 0u;\n",
    "    for (i = 0u; i < sizeof(S0_GUIDE_ENTRIES) / sizeof(S0_GUIDE_ENTRIES[0]); ++i) {\n",
    "        if (i > 0u) fputs(\", \", out);\n",
    "        fputs(S0_GUIDE_ENTRIES[i].name, out);\n",
    "    }\n",
    "}\n",
    "\n",
    "static int s0_cmd_stdlib_index(int argc, char **argv) {\n",
    "    uint64_t max_tokens = 2000u;\n",
    "    int max_tokens_set = 0;\n",
    "    int i = 0;\n",
    "    for (i = 2; i < argc; ++i) {\n",
    "        if (strcmp(argv[i], \"--max-tokens\") == 0) {\n",
    "            if (max_tokens_set) {\n",
    "                fputs(\"Duplicate stdlib-index --max-tokens flag.\\n\", stderr);\n",
    "                return 3;\n",
    "            }\n",
    "            if (i + 1 >= argc) {\n",
    "                fputs(\"stdlib-index --max-tokens requires an integer.\\n\", stderr);\n",
    "                return 3;\n",
    "            }\n",
    "            if (!s0_parse_strict_u64(argv[++i], &max_tokens)) {\n",
    "                fputs(\"Invalid stdlib-index --max-tokens integer.\\n\", stderr);\n",
    "                return 3;\n",
    "            }\n",
    "            max_tokens_set = 1;\n",
    "        } else {\n",
    "            fputs(\"Unknown stdlib-index argument '\", stderr);\n",
    "            s0_fputs_sanitized_token(argv[i], stderr);\n",
    "            fputs(\"'.\\n\", stderr);\n",
    "            return 3;\n",
    "        }\n",
    "    }\n",
    "    if ((uint64_t)S0_STDLIB_INDEX_TOKENS > max_tokens) {\n",
    "        fprintf(stderr, \"Stdlib index exceeds token budget: estimated %lu > max %lu.\\n\",\n",
    "                (unsigned long)S0_STDLIB_INDEX_TOKENS, (unsigned long)max_tokens);\n",
    "        return 1;\n",
    "    }\n",
    "    return s0_write_stdout_bytes(s0_asset_stdlib_index, sizeof(s0_asset_stdlib_index));\n",
    "}\n",
    "\n",
    "static int s0_cmd_grammar_ebnf(int argc, char **argv) {\n",
    "    int use_gbnf = 0;\n",
    "    int i = 0;\n",
    "    for (i = 2; i < argc; ++i) {\n",
    "        if (strcmp(argv[i], \"--gbnf\") == 0) {\n",
    "            if (use_gbnf) {\n",
    "                fputs(\"Duplicate grammar-ebnf --gbnf flag.\\n\", stderr);\n",
    "                return 3;\n",
    "            }\n",
    "            use_gbnf = 1;\n",
    "        } else {\n",
    "            fputs(\"Unknown grammar-ebnf argument '\", stderr);\n",
    "            s0_fputs_sanitized_token(argv[i], stderr);\n",
    "            fputs(\"'.\\n\", stderr);\n",
    "            return 3;\n",
    "        }\n",
    "    }\n",
    "    if (use_gbnf) {\n",
    "        return s0_write_stdout_bytes(s0_asset_sn_gbnf, sizeof(s0_asset_sn_gbnf));\n",
    "    }\n",
    "    return s0_write_stdout_bytes(s0_asset_sn_lark, sizeof(s0_asset_sn_lark));\n",
    "}\n",
    "\n",
    "static int s0_cmd_guide(int argc, char **argv) {\n",
    "    if (argc == 3 && strcmp(argv[2], \"--json\") == 0) {\n",
    "        size_t i = 0u;\n",
    "        fputs(\"{\\\"schema_version\\\":1,\\\"stdlib_index_yaml\\\":\\\"\", stdout);\n",
    "        if (!s0_fputs_json_escaped(s0_asset_stdlib_index, sizeof(s0_asset_stdlib_index), stdout)) return 1;\n",
    "        fprintf(stdout, \"\\\",\\\"stdlib_index_tokens\\\":%lu,\\\"ebnf_grammar\\\":\\\"\", (unsigned long)S0_STDLIB_INDEX_TOKENS);\n",
    "        if (!s0_fputs_json_escaped(s0_asset_sn_lark, sizeof(s0_asset_sn_lark), stdout)) return 1;\n",
    "        fprintf(stdout, \"\\\",\\\"ebnf_rule_count\\\":%lu,\\\"topics\\\":[\", (unsigned long)S0_EBNF_RULE_COUNT);\n",
    "        for (i = 0u; i < sizeof(S0_GUIDE_ENTRIES) / sizeof(S0_GUIDE_ENTRIES[0]); ++i) {\n",
    "            if (i > 0u) fputc(',', stdout);\n",
    "            fprintf(stdout, \"\\\"%s\\\"\", S0_GUIDE_ENTRIES[i].name);\n",
    "        }\n",
    "        if (fputs(\"]}\\n\", stdout) == EOF || fflush(stdout) != 0) return 1;\n",
    "        return 0;\n",
    "    }\n",
    "    if (argc == 4 && (strcmp(argv[2], \"--json\") == 0 || strcmp(argv[3], \"--json\") == 0)) {\n",
    "        const char *topic = (strcmp(argv[2], \"--json\") == 0) ? argv[3] : argv[2];\n",
    "        const S0GuideEntry *entry = NULL;\n",
    "        if (topic[0] == '-') {\n",
    "            fputs(\"guide accepts exactly one topic argument. Valid topics: \", stderr);\n",
    "            s0_print_valid_topics(stderr);\n",
    "            fputs(\".\\n\", stderr);\n",
    "            return 3;\n",
    "        }\n",
    "        entry = s0_find_guide_entry(topic);\n",
    "        if (!entry) {\n",
    "            fputs(\"Unknown guide topic '\", stderr);\n",
    "            s0_fputs_sanitized_token(topic, stderr);\n",
    "            fputs(\"'. Valid topics: \", stderr);\n",
    "            s0_print_valid_topics(stderr);\n",
    "            fputs(\".\\n\", stderr);\n",
    "            return 3;\n",
    "        }\n",
    "        fputs(\"{\\\"schema_version\\\":1,\\\"topic\\\":\\\"\", stdout);\n",
    "        if (!s0_fputs_json_escaped((const unsigned char *)topic, strlen(topic), stdout)) return 1;\n",
    "        fprintf(stdout, \"\\\",\\\"tokens\\\":%lu,\\\"card\\\":\\\"\", (unsigned long)entry->tokens);\n",
    "        if (!s0_fputs_json_escaped(entry->data, entry->len, stdout)) return 1;\n",
    "        if (fputs(\"\\\"}\\n\", stdout) == EOF || fflush(stdout) != 0) return 1;\n",
    "        return 0;\n",
    "    }\n",
    "    if (argc == 3 && argv[2][0] != '-') {\n",
    "        const S0GuideEntry *entry = s0_find_guide_entry(argv[2]);\n",
    "        if (!entry) {\n",
    "            fputs(\"Unknown guide topic '\", stderr);\n",
    "            s0_fputs_sanitized_token(argv[2], stderr);\n",
    "            fputs(\"'. Valid topics: \", stderr);\n",
    "            s0_print_valid_topics(stderr);\n",
    "            fputs(\".\\n\", stderr);\n",
    "            return 3;\n",
    "        }\n",
    "        return s0_write_stdout_bytes(entry->data, entry->len);\n",
    "    }\n",
    "    fputs(\"guide requires one topic or --json. Valid topics: \", stderr);\n",
    "    s0_print_valid_topics(stderr);\n",
    "    fputs(\".\\n\", stderr);\n",
    "    return 3;\n",
    "}\n\n",
);

/// Builds strict ISO `C11 ∩ C23` definitions and CLI handlers for `stdlib-index`,
/// `grammar-ebnf`, and `guide` backed by `compiler/srx-sn/assets/`.
pub(crate) fn guide_c_source() -> String {
    let mut out = String::with_capacity(200_000);
    format_c_byte_array(
        &mut out,
        "s0_asset_stdlib_index",
        ASSET_STDLIB_INDEX.as_bytes(),
    );
    format_c_byte_array(&mut out, "s0_asset_sn_lark", ASSET_SN_LARK.as_bytes());
    format_c_byte_array(&mut out, "s0_asset_sn_gbnf", ASSET_SN_GBNF.as_bytes());
    for (_, sym, body) in GUIDE_TOPICS {
        format_c_byte_array(&mut out, sym, body.as_bytes());
    }
    let stdlib_tokens = estimate_token_count(ASSET_STDLIB_INDEX);
    let ebnf_rules = count_ebnf_rules(ASSET_SN_LARK);
    let _ = writeln!(out, "#define S0_STDLIB_INDEX_TOKENS {stdlib_tokens}u");
    let _ = writeln!(out, "#define S0_EBNF_RULE_COUNT {ebnf_rules}u\n");
    out.push_str(
        "typedef struct {\n\
         \x20   const char *name;\n\
         \x20   const unsigned char *data;\n\
         \x20   size_t len;\n\
         \x20   size_t tokens;\n\
         } S0GuideEntry;\n\n",
    );
    out.push_str("static const S0GuideEntry S0_GUIDE_ENTRIES[9] = {\n");
    for (name, sym, body) in GUIDE_TOPICS {
        let tokens = estimate_token_count(body);
        let _ = writeln!(
            out,
            "    {{ \"{name}\", {sym}, sizeof({sym}), {tokens}u }},"
        );
    }
    out.push_str("};\n\n");
    // Skip the duplicated typedef at the top of GUIDE_HELPERS_AND_CMDS_C.
    let marker = "static int s0_fputs_json_escaped";
    let helpers = GUIDE_HELPERS_AND_CMDS_C
        .find(marker)
        .map_or(GUIDE_HELPERS_AND_CMDS_C, |idx| {
            &GUIDE_HELPERS_AND_CMDS_C[idx..]
        });
    out.push_str(helpers);
    out
}

#[cfg(test)]
mod tests {
    use super::{
        ASSET_SN_GBNF, ASSET_SN_LARK, ASSET_STDLIB_INDEX, GUIDE_TOPICS, count_ebnf_rules,
        estimate_token_count, guide_c_source,
    };

    #[test]
    fn embedded_guide_assets_satisfy_budgets_and_invariants() {
        assert!(!ASSET_STDLIB_INDEX.is_empty());
        assert!(ASSET_STDLIB_INDEX.contains("schema_version: 1"));
        assert!(ASSET_STDLIB_INDEX.contains("SN-INV-01"));
        assert!(estimate_token_count(ASSET_STDLIB_INDEX) <= 2000);
        assert!(ASSET_SN_LARK.contains("start:"));
        assert!(count_ebnf_rules(ASSET_SN_LARK) > 30);
        assert!(!ASSET_SN_GBNF.is_empty());
        assert!(ASSET_SN_GBNF.contains("root ::="));
        for (name, _sym, body) in GUIDE_TOPICS {
            assert!(!body.is_empty(), "guide card '{name}' is empty");
            assert!(
                body.contains("schema_version: 1"),
                "guide card '{name}' missing schema_version: 1"
            );
            assert!(
                estimate_token_count(body) <= 400,
                "guide card '{name}' exceeds 400 token budget"
            );
        }
    }

    #[test]
    fn guide_c_source_emits_required_handlers_without_long_literals() {
        let src = guide_c_source();
        assert!(src.contains("s0_cmd_stdlib_index"));
        assert!(src.contains("s0_cmd_grammar_ebnf"));
        assert!(src.contains("s0_cmd_guide"));
        assert!(src.contains("s0_fputs_json_escaped"));
        assert!(src.contains("s0_parse_strict_u64"));
        assert!(!src.contains("strncpy"));
        assert_eq!(src.matches("typedef struct").count(), 1);
        for line in src.lines() {
            if line.contains('"') {
                assert!(
                    line.len() <= 256,
                    "C line with string literal exceeds 256 bytes: {}",
                    line.len()
                );
            }
        }
    }
}
