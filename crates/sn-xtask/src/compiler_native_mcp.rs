//! Embedded strict ISO `C11 ∩ C23` `mcp` stdio JSON-RPC 2.0 server (`ADR-0009`).

use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

/// Native `mcp [--cache-dir <dir>]` JSON-RPC 2.0 stdio server (`protocolVersion: "2024-11-05"`).
pub(crate) const MCP_C_SRC: &str = concat!(
    "#define S0_MCP_MAX_MSG_BYTES (16u * 1024u * 1024u)\n",
    "#define S0_MCP_MAX_ID_BYTES 256u\n",
    "#define S0_MCP_PROTO_VER \"2024-11-05\"\n",
    "#define S0_MCP_SERVER_VER \"0.0.1\"\n",
    "\n",
    "static int s0_mcp_tools_list_json(S0FxBuf *out) {\n",
    "    return s0_fx_puts(out, \"{\\\"tools\\\":[\")\n",
    "        && s0_fx_puts(out, \"{\\\"name\\\":\\\"shulni_stdlib_index\\\",\\\"description\\\":\\\"Return the compact G15 Shulni stdlib index (<= 2,000 tokens).\\\",\\\"inputSchema\\\":{\\\"type\\\":\\\"object\\\",\\\"properties\\\":{\\\"max_tokens\\\":{\\\"type\\\":\\\"integer\\\"}},\\\"required\\\":[]}},\")\n",
    "        && s0_fx_puts(out, \"{\\\"name\\\":\\\"shulni_repo_map\\\",\\\"description\\\":\\\"Return a deterministic integer-ranked project repo map.\\\",\\\"inputSchema\\\":{\\\"type\\\":\\\"object\\\",\\\"properties\\\":{\\\"path\\\":{\\\"type\\\":\\\"string\\\"},\\\"seeds\\\":{\\\"type\\\":\\\"array\\\",\\\"items\\\":{\\\"type\\\":\\\"string\\\"}},\\\"max_tokens\\\":{\\\"type\\\":\\\"integer\\\"}},\\\"required\\\":[\\\"path\\\"]}},\")\n",
    "        && s0_fx_puts(out, \"{\\\"name\\\":\\\"shulni_cas_index\\\",\\\"description\\\":\\\"Index a .sn file into edit-CAS v3 @fn:k leases.\\\",\\\"inputSchema\\\":{\\\"type\\\":\\\"object\\\",\\\"properties\\\":{\\\"file\\\":{\\\"type\\\":\\\"string\\\"},\\\"cache_dir\\\":{\\\"type\\\":\\\"string\\\"},\\\"epoch\\\":{\\\"type\\\":\\\"integer\\\"}},\\\"required\\\":[\\\"file\\\"]}},\")\n",
    "        && s0_fx_puts(out, \"{\\\"name\\\":\\\"shulni_cas_patch\\\",\\\"description\\\":\\\"Preview a locked @fn:k edit-CAS patch by default; pass commit:true and matching reviewed_digest to write.\\\",\\\"inputSchema\\\":{\\\"type\\\":\\\"object\\\",\\\"properties\\\":{\\\"file\\\":{\\\"type\\\":\\\"string\\\"},\\\"handle\\\":{\\\"type\\\":\\\"string\\\"},\\\"new_content\\\":{\\\"type\\\":\\\"string\\\"},\\\"cache_dir\\\":{\\\"type\\\":\\\"string\\\"},\\\"epoch\\\":{\\\"type\\\":\\\"integer\\\"},\\\"lock_contracts\\\":{\\\"type\\\":\\\"boolean\\\"},\\\"expect_body_hash\\\":{\\\"type\\\":\\\"string\\\"},\\\"expect_sig_hash\\\":{\\\"type\\\":\\\"string\\\"},\\\"expect_file_hash\\\":{\\\"type\\\":\\\"string\\\"},\\\"commit\\\":{\\\"type\\\":\\\"boolean\\\"},\\\"reviewed_digest\\\":{\\\"type\\\":\\\"string\\\"}},\\\"required\\\":[\\\"file\\\",\\\"handle\\\",\\\"new_content\\\"]}},\")\n",
    "        && s0_fx_puts(out, \"{\\\"name\\\":\\\"shulni_check\\\",\\\"description\\\":\\\"Run Tier 0 Check with capped JSONL diagnostics and approval summaries.\\\",\\\"inputSchema\\\":{\\\"type\\\":\\\"object\\\",\\\"properties\\\":{\\\"file\\\":{\\\"type\\\":\\\"string\\\"},\\\"profile\\\":{\\\"type\\\":\\\"string\\\"},\\\"max_diagnostics\\\":{\\\"type\\\":\\\"integer\\\"}},\\\"required\\\":[\\\"file\\\"]}},\")\n",
    "        && s0_fx_puts(out, \"{\\\"name\\\":\\\"shulni_fix\\\",\\\"description\\\":\\\"Preview FixKind::Mechanical edits by default; pass commit:true and matching reviewed_digest to write.\\\",\\\"inputSchema\\\":{\\\"type\\\":\\\"object\\\",\\\"properties\\\":{\\\"file\\\":{\\\"type\\\":\\\"string\\\"},\\\"dry_run\\\":{\\\"type\\\":\\\"boolean\\\"},\\\"commit\\\":{\\\"type\\\":\\\"boolean\\\"},\\\"reviewed_digest\\\":{\\\"type\\\":\\\"string\\\"}},\\\"required\\\":[\\\"file\\\"]}},\")\n",
    "        && s0_fx_puts(out, \"{\\\"name\\\":\\\"shulni_frontier_encode\\\",\\\"description\\\":\\\"Encode a SyncFrontierWaterline TOML payload into Base45 QR frames.\\\",\\\"inputSchema\\\":{\\\"type\\\":\\\"object\\\",\\\"properties\\\":{\\\"waterline_toml\\\":{\\\"type\\\":\\\"string\\\"}},\\\"required\\\":[\\\"waterline_toml\\\"]}},\")\n",
    "        && s0_fx_puts(out, \"{\\\"name\\\":\\\"shulni_frontier_decode\\\",\\\"description\\\":\\\"Decode Base45 QR frames into a validated canonical SyncFrontierWaterline TOML payload.\\\",\\\"inputSchema\\\":{\\\"type\\\":\\\"object\\\",\\\"properties\\\":{\\\"frames\\\":{\\\"type\\\":\\\"array\\\",\\\"items\\\":{\\\"type\\\":\\\"string\\\"}}},\\\"required\\\":[\\\"frames\\\"]}},\")\n",
    "        && s0_fx_puts(out, \"{\\\"name\\\":\\\"search\\\",\\\"description\\\":\\\"Discover the eight live Shulni MCP tools by query and category (all, read, write).\\\",\\\"inputSchema\\\":{\\\"type\\\":\\\"object\\\",\\\"properties\\\":{\\\"query\\\":{\\\"type\\\":\\\"string\\\"},\\\"category\\\":{\\\"type\\\":\\\"string\\\"}},\\\"required\\\":[]}},\")\n",
    "        && s0_fx_puts(out, \"{\\\"name\\\":\\\"execute\\\",\\\"description\\\":\\\"Execute one of the eight live Shulni MCP tools through the unified facade.\\\",\\\"inputSchema\\\":{\\\"type\\\":\\\"object\\\",\\\"properties\\\":{\\\"tool\\\":{\\\"type\\\":\\\"string\\\"},\\\"arguments\\\":{\\\"type\\\":\\\"object\\\"}},\\\"required\\\":[\\\"tool\\\"]}}]}\");\n",
    "}\n",
    "\n",
    "static int s0_mcp_jsonrpc_ok(S0FxBuf *out, const char *id_raw, size_t id_len, const char *res_raw, size_t res_len) {\n",
    "    return s0_fx_puts(out, \"{\\\"jsonrpc\\\":\\\"2.0\\\",\\\"id\\\":\")\n",
    "        && s0_fx_put_mem(out, id_raw, id_len)\n",
    "        && s0_fx_puts(out, \",\\\"result\\\":\")\n",
    "        && s0_fx_put_mem(out, res_raw, res_len)\n",
    "        && s0_fx_puts(out, \"}\");\n",
    "}\n",
    "\n",
    "static int s0_mcp_jsonrpc_err(S0FxBuf *out, const char *id_raw, size_t id_len, int code, const char *msg) {\n",
    "    const char *neg = \"-\";\n",
    "    uint64_t ac = (code < 0) ? (uint64_t)(-(int64_t)code) : (uint64_t)code;\n",
    "    return s0_fx_puts(out, \"{\\\"jsonrpc\\\":\\\"2.0\\\",\\\"id\\\":\")\n",
    "        && s0_fx_put_mem(out, id_raw, id_len)\n",
    "        && s0_fx_puts(out, \",\\\"error\\\":{\\\"code\\\":\")\n",
    "        && ((code < 0) ? s0_fx_put_mem(out, neg, 1u) : 1)\n",
    "        && s0_fx_put_u64(out, ac)\n",
    "        && s0_fx_puts(out, \",\\\"message\\\":\")\n",
    "        && s0_mcp_put_scrubbed_text(out, msg, strlen(msg))\n",
    "        && s0_fx_puts(out, \"}}\");\n",
    "}\n",
    "\n",
    "static int s0_mcp_valid_json_id(const char *s, size_t st, size_t en) {\n",
    "    size_t i = st;\n",
    "    if (en <= st || en - st > S0_MCP_MAX_ID_BYTES) return 0;\n",
    "    if (en - st == 4u && memcmp(s + st, \"null\", 4u) == 0) return 1;\n",
    "    if (s[st] == '\"') {\n",
    "        char unesc[S0_MCP_MAX_ID_BYTES + 1u];\n",
    "        size_t ulen = 0u;\n",
    "        if (en < st + 2u || s[en - 1u] != '\"') return 0;\n",
    "        if (!s0_w_jstr_unescape(s, st, en, unesc, sizeof(unesc), &ulen)) return 0;\n",
    "        if (s0_mcp_has_bad_text(unesc, ulen) || !s0_scrub_k_inv_12(unesc, ulen)) return 0;\n",
    "        return 1;\n",
    "    }\n",
    "    if (s[i] == '-') ++i;\n",
    "    if (i >= en || en - i > 20u || s[i] < '0' || s[i] > '9') return 0;\n",
    "    if (en - i > 1u && s[i] == '0') return 0;\n",
    "    for (; i < en; ++i) if (s[i] < '0' || s[i] > '9') return 0;\n",
    "    return 1;\n",
    "}\n",
    "\n",
    "static int s0_mcp_validate_obj_syntax(const char *s, size_t len) {\n",
    "    size_t p = s0_w_skip_ws(s, len, 0u), end = 0u;\n",
    "    if (p >= len) return 0;\n",
    "    end = s0_w_jval_end(s, len, p, 0);\n",
    "    if (!end) return 0;\n",
    "    end = s0_w_skip_ws(s, len, end);\n",
    "    return end == len;\n",
    "}\n",
    "\n",
    "static int s0_mcp_handle_request(const char *req, size_t rlen, const char *def_cache, S0FxBuf *out, int *has_reply) {\n",
    "    size_t ps = s0_w_skip_ws(req, rlen, 0u), pe = rlen;\n",
    "    size_t ivs = 0u, ive = 0u, jvs = 0u, jve = 0u, mvs = 0u, mve = 0u;\n",
    "    char jrpc[16], *method = NULL;\n",
    "    size_t mlen = 0u;\n",
    "    const char *id_ptr = \"null\";\n",
    "    size_t id_len = 4u;\n",
    "    int has_id = 0, ok = 1;\n",
    "    S0FxBuf res;\n",
    "    *has_reply = 0;\n",
    "    memset(&res, 0, sizeof(res));\n",
    "    if (!s0_mcp_validate_obj_syntax(req, rlen)) {\n",
    "        *has_reply = 1;\n",
    "        return s0_mcp_jsonrpc_err(out, \"null\", 4u, -32700, \"Parse error: invalid JSON payload.\");\n",
    "    }\n",
    "    if (ps >= pe || req[ps] != '{') {\n",
    "        *has_reply = 1;\n",
    "        return s0_mcp_jsonrpc_err(out, \"null\", 4u, -32600, \"Invalid Request: expected JSON object.\");\n",
    "    }\n",
    "    if (s0_w_jobj_find(req, ps, pe, \"id\", &ivs, &ive)) {\n",
    "        if (!s0_mcp_valid_json_id(req, ivs, ive)) {\n",
    "            *has_reply = 1;\n",
    "            return s0_mcp_jsonrpc_err(out, \"null\", 4u, -32600, \"Invalid Request: 'id' must be a string, number, or null.\");\n",
    "        }\n",
    "        has_id = 1; id_ptr = req + ivs; id_len = ive - ivs;\n",
    "    }\n",
    "    if (!s0_w_jobj_find(req, ps, pe, \"jsonrpc\", &jvs, &jve) || !s0_w_jstr_unescape(req, jvs, jve, jrpc, sizeof(jrpc), NULL) || strcmp(jrpc, \"2.0\") != 0) {\n",
    "        *has_reply = 1;\n",
    "        return s0_mcp_jsonrpc_err(out, id_ptr, id_len, -32600, \"Invalid Request: 'jsonrpc' must be \\\"2.0\\\".\");\n",
    "    }\n",
    "    if (!s0_w_jobj_find(req, ps, pe, \"method\", &mvs, &mve) || mve <= mvs || req[mvs] != '\"') {\n",
    "        *has_reply = 1;\n",
    "        return s0_mcp_jsonrpc_err(out, id_ptr, id_len, -32600, \"Invalid Request: missing string 'method'.\");\n",
    "    }\n",
    "    method = (char *)calloc(1u, (mve - mvs) + 1u);\n",
    "    if (!method || !s0_w_jstr_unescape(req, mvs, mve, method, (mve - mvs) + 1u, &mlen) || mlen == 0u) {\n",
    "        free(method); *has_reply = 1;\n",
    "        return s0_mcp_jsonrpc_err(out, id_ptr, id_len, -32600, \"Invalid Request: missing string 'method'.\");\n",
    "    }\n",
    "    if (!has_id) { free(method); return 1; }\n",
    "    *has_reply = 1;\n",
    "    if (strcmp(method, \"initialize\") == 0) {\n",
    "        ok = s0_fx_puts(&res, \"{\\\"protocolVersion\\\":\\\"\" S0_MCP_PROTO_VER \"\\\",\\\"capabilities\\\":{\\\"tools\\\":{}},\\\"serverInfo\\\":{\\\"name\\\":\\\"srx-sn\\\",\\\"version\\\":\\\"\" S0_MCP_SERVER_VER \"\\\"}}\")\n",
    "            && s0_mcp_jsonrpc_ok(out, id_ptr, id_len, res.data, res.len);\n",
    "    } else if (strcmp(method, \"ping\") == 0) {\n",
    "        ok = s0_mcp_jsonrpc_ok(out, id_ptr, id_len, \"{}\", 2u);\n",
    "    } else if (strcmp(method, \"tools/list\") == 0) {\n",
    "        ok = s0_mcp_tools_list_json(&res) && s0_mcp_jsonrpc_ok(out, id_ptr, id_len, res.data, res.len);\n",
    "    } else if (strcmp(method, \"tools/call\") == 0) {\n",
    "        size_t prs = 0u, pre = 0u, nvs = 0u, nve = 0u, ars = 0u, are = 0u;\n",
    "        char *tname = NULL; size_t tlen = 0u;\n",
    "        static const char *empty_obj = \"{}\";\n",
    "        if (!s0_w_jobj_find(req, ps, pe, \"params\", &prs, &pre) || prs >= pre || req[prs] != '{') {\n",
    "            ok = s0_mcp_jsonrpc_err(out, id_ptr, id_len, -32602, \"Invalid params: expected JSON object.\");\n",
    "        } else if (!s0_w_jobj_find(req, prs, pre, \"name\", &nvs, &nve) || nve <= nvs || req[nvs] != '\"') {\n",
    "            ok = s0_mcp_jsonrpc_err(out, id_ptr, id_len, -32602, \"Invalid params: missing non-empty string 'name'.\");\n",
    "        } else {\n",
    "            tname = (char *)calloc(1u, (nve - nvs) + 1u);\n",
    "            if (!tname || !s0_w_jstr_unescape(req, nvs, nve, tname, (nve - nvs) + 1u, &tlen) || tlen == 0u) {\n",
    "                ok = s0_mcp_jsonrpc_err(out, id_ptr, id_len, -32602, \"Invalid params: missing non-empty string 'name'.\");\n",
    "            } else if (s0_w_jobj_find(req, prs, pre, \"arguments\", &ars, &are)) {\n",
    "                if (ars >= are || req[ars] != '{') {\n",
    "                    ok = s0_mcp_jsonrpc_err(out, id_ptr, id_len, -32602, \"Invalid params: 'arguments' must be a JSON object.\");\n",
    "                } else {\n",
    "                    ok = s0_mcp_call_tool(tname, req, ars, are, def_cache, &res)\n",
    "                        && s0_mcp_jsonrpc_ok(out, id_ptr, id_len, res.data, res.len);\n",
    "                }\n",
    "            } else {\n",
    "                ok = s0_mcp_call_tool(tname, empty_obj, 0u, 2u, def_cache, &res)\n",
    "                    && s0_mcp_jsonrpc_ok(out, id_ptr, id_len, res.data, res.len);\n",
    "            }\n",
    "            free(tname);\n",
    "        }\n",
    "    } else {\n",
    "        S0FxBuf msg; char safe_tok[128]; memset(&msg, 0, sizeof(msg));\n",
    "        s0_fx_sanitize_err_token(method, safe_tok, sizeof(safe_tok));\n",
    "        if (s0_fx_puts(&msg, \"Method not found: '\") && s0_fx_puts(&msg, safe_tok) && s0_fx_puts(&msg, \"'.\"))\n",
    "            ok = s0_mcp_jsonrpc_err(out, id_ptr, id_len, -32601, msg.data);\n",
    "        s0_fx_buf_free(&msg);\n",
    "    }\n",
    "    if (ok && out->len > S0_MCP_MAX_MSG_BYTES) {\n",
    "        s0_fx_buf_free(out);\n",
    "        ok = s0_mcp_jsonrpc_err(out, id_ptr, id_len, -32603, \"Response exceeds 16 MiB MCP message limit.\");\n",
    "    }\n",
    "    s0_fx_buf_free(&res); free(method);\n",
    "    return ok;\n",
    "}\n",
    "\n",
    "static int s0_cmd_mcp(int argc, char **argv) {\n",
    "    const char *cache_dir = \"target/sn-cache\";\n",
    "    int cache_set = 0, i = 0, ndjson = 0, r = 0;\n",
    "    char *body = NULL;\n",
    "    size_t blen = 0u;\n",
    "    for (i = 2; i < argc; ++i) {\n",
    "        const char *a = argv[i];\n",
    "        if (s0_mcp_has_bad_text(a, strlen(a))) {\n",
    "            fputs(\"error: mcp argument contains disallowed control or BiDi characters\\n\", stderr);\n",
    "            return 3;\n",
    "        }\n",
    "        if (strcmp(a, \"--cache-dir\") == 0) {\n",
    "            if (cache_set || i + 1 >= argc || !s0_mcp_is_valid_path(argv[i + 1])) return 3;\n",
    "            cache_dir = argv[++i]; cache_set = 1;\n",
    "        } else if (strncmp(a, \"--cache-dir=\", 12u) == 0) {\n",
    "            if (cache_set || !s0_mcp_is_valid_path(a + 12u)) return 3;\n",
    "            cache_dir = a + 12u; cache_set = 1;\n",
    "        } else {\n",
    "            return 3;\n",
    "        }\n",
    "    }\n",
    "    if (!s0_mcp_check_cache_dir_nofollow(cache_dir)) return 3;\n",
    "    while ((r = s0_w_read_frame(stdin, &body, &blen, &ndjson)) > 0) {\n",
    "        S0FxBuf resp; int has_reply = 0;\n",
    "        memset(&resp, 0, sizeof(resp));\n",
    "        if (s0_mcp_handle_request(body, blen, cache_dir, &resp, &has_reply) && has_reply) {\n",
    "            s0_w_write_frame(stdout, ndjson, resp.data, resp.len);\n",
    "        }\n",
    "        s0_fx_buf_free(&resp); free(body); body = NULL;\n",
    "    }\n",
    "    free(body);\n",
    "    return (r < 0) ? 3 : 0;\n",
    "}\n",
    "\n",
);

fn extract_json_str(s: &str, key: &str) -> Option<String> {
    let needle = format!("\"{key}\":\"");
    let start = s.find(&needle)? + needle.len();
    let rest = &s[start..];
    let end = rest.find('"')?;
    Some(rest[..end].to_owned())
}

fn json_quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

pub(crate) fn smoke_test_native_mcp(bin_path: &Path) -> Result<(), String> {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp = std::env::temp_dir().join(format!(
        "sn-xtask-native-mcp-smoke-{}-{nanos}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&tmp);
    crate::ensure_safe_dir_nofollow(&tmp)?;
    let res = (|| -> Result<(), String> {
        let fx = tmp.join("sample.sn");
        let cache = tmp.join("cache");
        crate::write_atomic_nofollow(&fx, b"pub fn add_one(x: U64) -> U64 ! {} { x + 1 }")?;
        let fx_j = json_quote(&fx.to_string_lossy());
        let cache_j = json_quote(&cache.to_string_lossy());

        let bad_cli = Command::new(bin_path)
            .args(["mcp", "--bogus"])
            .output()
            .map_err(|e| format!("Failed spawning mcp --bogus: {e}"))?;
        if bad_cli.status.code() != Some(3) {
            return Err(format!(
                "mcp --bogus exited {:?}, expected 3",
                bad_cli.status.code()
            ));
        }

        let mut child = Command::new(bin_path)
            .args(["mcp", "--cache-dir"])
            .arg(&cache)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("Failed spawning native mcp: {e}"))?;
        let mut stdin = child
            .stdin
            .take()
            .ok_or_else(|| "missing stdin".to_owned())?;
        let mut stdout = BufReader::new(
            child
                .stdout
                .take()
                .ok_or_else(|| "missing stdout".to_owned())?,
        );
        let mut send = |line: &str| -> Result<String, String> {
            writeln!(stdin, "{line}").map_err(|e| e.to_string())?;
            stdin.flush().map_err(|e| e.to_string())?;
            let mut resp = String::new();
            stdout.read_line(&mut resp).map_err(|e| e.to_string())?;
            Ok(resp)
        };

        let init = send(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#)?;
        if !init.contains("\"protocolVersion\":\"2024-11-05\"")
            || !init.contains("\"name\":\"srx-sn\"")
        {
            return Err(format!("mcp initialize unexpected: {init}"));
        }
        let ping = send(r#"{"jsonrpc":"2.0","id":2,"method":"ping"}"#)?;
        if !ping.contains("\"result\":{}") {
            return Err(format!("mcp ping unexpected: {ping}"));
        }
        let list = send(r#"{"jsonrpc":"2.0","id":3,"method":"tools/list"}"#)?;
        for t in [
            "shulni_stdlib_index",
            "shulni_repo_map",
            "shulni_cas_index",
            "shulni_cas_patch",
            "shulni_check",
            "shulni_fix",
            "shulni_frontier_encode",
            "shulni_frontier_decode",
            "search",
            "execute",
        ] {
            if !list.contains(t) {
                return Err(format!("mcp tools/list missing {t}: {list}"));
            }
        }
        let idx = send(
            r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"shulni_stdlib_index","arguments":{}}}"#,
        )?;
        if !idx.contains("\"isError\":false") {
            return Err(format!("mcp shulni_stdlib_index failed: {idx}"));
        }
        let chk = send(&format!(
            r#"{{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{{"name":"shulni_check","arguments":{{"file":{fx_j}}}}}}}"#
        ))?;
        if !chk.contains("\\\"status\\\":\\\"ok\\\"") {
            return Err(format!("mcp shulni_check failed: {chk}"));
        }
        let fprev = send(&format!(
            r#"{{"jsonrpc":"2.0","id":6,"method":"tools/call","params":{{"name":"shulni_fix","arguments":{{"file":{fx_j},"dry_run":true}}}}}}"#
        ))?;
        let unesc_prev = fprev.replace("\\\"", "\"");
        let fdig = extract_json_str(&unesc_prev, "reviewed_digest")
            .ok_or_else(|| format!("mcp shulni_fix preview missing reviewed_digest: {fprev}"))?;
        let fbad = send(&format!(
            r#"{{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{{"name":"shulni_fix","arguments":{{"file":{fx_j},"commit":true,"reviewed_digest":"deadbeef"}}}}}}"#
        ))?;
        if !fbad.contains("\"isError\":true") {
            return Err(format!("mcp shulni_fix bad digest did not fail: {fbad}"));
        }
        let fcom = send(&format!(
            r#"{{"jsonrpc":"2.0","id":8,"method":"tools/call","params":{{"name":"shulni_fix","arguments":{{"file":{fx_j},"commit":true,"reviewed_digest":"{fdig}"}}}}}}"#
        ))?;
        if !fcom.contains("\"isError\":false") || !fcom.contains("committed") {
            return Err(format!("mcp shulni_fix commit failed: {fcom}"));
        }
        let cidx = send(&format!(
            r#"{{"jsonrpc":"2.0","id":9,"method":"tools/call","params":{{"name":"execute","arguments":{{"tool":"shulni_cas_index","arguments":{{"file":{fx_j},"cache_dir":{cache_j},"epoch":1}}}}}}}}"#
        ))?;
        if !cidx.contains("\"isError\":false") || !cidx.contains("schema_version: 3") {
            return Err(format!("mcp execute shulni_cas_index failed: {cidx}"));
        }
        let new_fn = json_quote("pub fn add_one(x: U64) -> U64 ! {} {\n    x + 2\n}");
        let pprev = send(&format!(
            r#"{{"jsonrpc":"2.0","id":10,"method":"tools/call","params":{{"name":"execute","arguments":{{"tool":"shulni_cas_patch","arguments":{{"file":{fx_j},"cache_dir":{cache_j},"epoch":1,"handle":"@fn:0","new_content":{new_fn}}}}}}}}}"#
        ))?;
        let unesc_pprev = pprev.replace("\\\"", "\"");
        let pdig = extract_json_str(&unesc_pprev, "reviewed_digest").ok_or_else(|| {
            format!("mcp shulni_cas_patch preview missing reviewed_digest: {pprev}")
        })?;
        let pbad = send(&format!(
            r#"{{"jsonrpc":"2.0","id":11,"method":"tools/call","params":{{"name":"execute","arguments":{{"tool":"shulni_cas_patch","arguments":{{"file":{fx_j},"cache_dir":{cache_j},"epoch":1,"handle":"@fn:0","new_content":{new_fn},"commit":true,"reviewed_digest":"0000"}}}}}}}}"#
        ))?;
        if !pbad.contains("\"isError\":true") {
            return Err(format!(
                "mcp shulni_cas_patch bad digest did not fail: {pbad}"
            ));
        }
        let pcom = send(&format!(
            r#"{{"jsonrpc":"2.0","id":12,"method":"tools/call","params":{{"name":"execute","arguments":{{"tool":"shulni_cas_patch","arguments":{{"file":{fx_j},"cache_dir":{cache_j},"epoch":1,"handle":"@fn:0","new_content":{new_fn},"commit":true,"reviewed_digest":"{pdig}"}}}}}}}}"#
        ))?;
        if !pcom.contains("\"isError\":false") || !pcom.contains("patched") {
            return Err(format!("mcp shulni_cas_patch commit failed: {pcom}"));
        }
        let rmap = send(&format!(
            r#"{{"jsonrpc":"2.0","id":13,"method":"tools/call","params":{{"name":"shulni_repo_map","arguments":{{"path":{fx_j}}}}}}}"#
        ))?;
        if !rmap.contains("\"isError\":false") || !rmap.contains("add_one") {
            return Err(format!("mcp shulni_repo_map failed: {rmap}"));
        }
        let srch = send(
            r#"{"jsonrpc":"2.0","id":14,"method":"tools/call","params":{"name":"search","arguments":{"category":"write"}}}"#,
        )?;
        if !srch.contains("shulni_cas_patch") || !srch.contains("shulni_fix") {
            return Err(format!("mcp search failed: {srch}"));
        }
        let dis = send(
            r#"{"jsonrpc":"2.0","id":15,"method":"tools/call","params":{"name":"execute","arguments":{"tool":"search"}}}"#,
        )?;
        if !dis.contains("\"isError\":true") {
            return Err(format!("mcp disallowed execute(search) succeeded: {dis}"));
        }
        let red = send(
            r#"{"jsonrpc":"2.0","id":16,"method":"tools/call","params":{"name":"SRX-PQC-SK1:canary","arguments":{}}}"#,
        )?;
        if red.contains("SRX-PQC-SK1:canary") || !red.contains("[REDACTED:K-INV-12]") {
            return Err(format!("mcp K-INV-12 redaction failed: {red}"));
        }
        let wl = "version = 1\nworkspace_id = \"ws_mcp\"\nrepo_head_oid_hex = \"1111111111111111111111111111111111111111\"\ncrdt_frontier_blake3_hex = \"2222222222222222222222222222222222222222222222222222222222222222\"\ncreated_unix_secs = 1700000000\n";
        let fenc = send(&format!(
            r#"{{"jsonrpc":"2.0","id":17,"method":"tools/call","params":{{"name":"shulni_frontier_encode","arguments":{{"waterline_toml":{}}}}}}}"#,
            json_quote(wl)
        ))?;
        let unesc_fe = fenc.replace("\\\"", "\"");
        let fstart = unesc_fe
            .find("SRX-FRONTIER-V1:")
            .ok_or_else(|| format!("mcp frontier_encode missing frame: {fenc}"))?;
        let fend = unesc_fe[fstart..]
            .find('"')
            .ok_or_else(|| "unterminated frame".to_owned())?
            + fstart;
        let frame_s = &unesc_fe[fstart..fend];
        let fdec = send(&format!(
            r#"{{"jsonrpc":"2.0","id":18,"method":"tools/call","params":{{"name":"shulni_frontier_decode","arguments":{{"frames":[{}]}}}}}}"#,
            json_quote(frame_s)
        ))?;
        if !fdec.contains("\"isError\":false") || !fdec.contains("ws_mcp") {
            return Err(format!("mcp frontier_decode failed: {fdec}"));
        }
        let parse_err = send("{not valid json")?;
        if !parse_err.contains("-32700") {
            return Err(format!("mcp parse error unexpected: {parse_err}"));
        }
        let dash_cache = Command::new(bin_path)
            .args(["mcp", "--cache-dir", "-evil"])
            .output()
            .map_err(|e| format!("Failed spawning mcp --cache-dir -evil: {e}"))?;
        if dash_cache.status.code() != Some(3) {
            return Err(format!(
                "mcp --cache-dir -evil exited {:?}, expected 3",
                dash_cache.status.code()
            ));
        }
        #[cfg(unix)]
        {
            let real_dir = tmp.join("real_parent");
            let sym_dir = tmp.join("sym_parent");
            crate::ensure_safe_dir_nofollow(&real_dir)?;
            std::os::unix::fs::symlink(&real_dir, &sym_dir).map_err(|e| e.to_string())?;
            let sym_cache = Command::new(bin_path)
                .args(["mcp", "--cache-dir"])
                .arg(sym_dir.join("sub"))
                .output()
                .map_err(|e| format!("Failed spawning mcp symlink cache: {e}"))?;
            if sym_cache.status.code() != Some(3) {
                return Err(format!(
                    "mcp symlink ancestor cache exited {:?}, expected 3",
                    sym_cache.status.code()
                ));
            }
        }
        let big_id = format!("\"{}\"", "a".repeat(260));
        for bad_id in [big_id.as_str(), "\"SRX-PQC-SK1:id_secret\""] {
            let r = send(&format!(
                r#"{{"jsonrpc":"2.0","id":{bad_id},"method":"ping"}}"#
            ))?;
            if !r.contains("-32600") || r.contains("id_secret") {
                return Err(format!("mcp bad id not rejected cleanly: {r}"));
            }
        }
        let lz_id = send(r#"{"jsonrpc":"2.0","id":01,"method":"ping"}"#)?;
        if !lz_id.contains("-32700") {
            return Err(format!(
                "mcp leading-zero id not rejected as -32700: {lz_id}"
            ));
        }
        let bad_meth = format!("\\u001b[31mSRX-PQC-SK1:meth_secret_{}", "x".repeat(220));
        let meth_err = send(&format!(
            r#"{{"jsonrpc":"2.0","id":19,"method":"{bad_meth}"}}"#
        ))?;
        if !meth_err.contains("-32601")
            || !meth_err.contains("[REDACTED:K-INV-12]")
            || meth_err.contains("meth_secret")
            || meth_err.contains('\x1b')
            || meth_err.len() >= 350
        {
            return Err(format!("mcp bad method scrubbing failed: {meth_err}"));
        }
        let bad_tool = format!("SRX-PQC-SK1:exec_secret_{}", "y".repeat(220));
        let exec_err = send(&format!(
            r#"{{"jsonrpc":"2.0","id":20,"method":"tools/call","params":{{"name":"execute","arguments":{{"tool":"{bad_tool}"}}}}}}"#
        ))?;
        if !exec_err.contains("\"isError\":true")
            || !exec_err.contains("[REDACTED:K-INV-12]")
            || exec_err.contains("exec_secret")
            || exec_err.len() >= 350
        {
            return Err(format!("mcp bad execute tool scrubbing failed: {exec_err}"));
        }
        let bad_seeds = send(&format!(
            r#"{{"jsonrpc":"2.0","id":21,"method":"tools/call","params":{{"name":"shulni_repo_map","arguments":{{"path":{fx_j},"seeds":["a.sn",]}}}}}}"#
        ))?;
        if !bad_seeds.contains("-32700") {
            return Err(format!("mcp trailing comma seeds accepted: {bad_seeds}"));
        }
        for bad_frames in [r#"["x",]"#, r#"["x",,"y"]"#] {
            let fr = send(&format!(
                r#"{{"jsonrpc":"2.0","id":22,"method":"tools/call","params":{{"name":"shulni_frontier_decode","arguments":{{"frames":{bad_frames}}}}}}}"#
            ))?;
            if !fr.contains("-32700") {
                return Err(format!(
                    "mcp malformed frames accepted ({bad_frames}): {fr}"
                ));
            }
        }
        drop(stdin);
        let st = child.wait().map_err(|e| e.to_string())?;
        if !st.success() {
            return Err(format!("native mcp exited {:?}", st.code()));
        }
        Ok(())
    })();
    let _ = std::fs::remove_dir_all(&tmp);
    res
}

#[cfg(test)]
mod tests {
    use super::MCP_C_SRC;

    #[test]
    fn mcp_server_covers_protocol_and_stays_safe() {
        for needle in [
            "2024-11-05",
            "S0_MCP_MAX_ID_BYTES",
            "s0_fx_sanitize_err_token",
            "s0_mcp_check_cache_dir_nofollow",
            "s0_cmd_mcp",
            "s0_mcp_handle_request",
            "tools/list",
            "tools/call",
            "-32700",
            "-32600",
            "-32601",
            "-32602",
            "-32603",
        ] {
            assert!(MCP_C_SRC.contains(needle), "missing {needle}");
        }
        assert!(!MCP_C_SRC.contains("snprintf("));
        assert!(!MCP_C_SRC.contains("strncpy"));
        assert!(!MCP_C_SRC.contains("realpath"));
        assert!(!MCP_C_SRC.contains("FindFirstFileA"));
        assert!(!MCP_C_SRC.contains("__uint128_t"));
    }
}
