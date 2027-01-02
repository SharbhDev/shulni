//! Embedded strict ISO `C11 ∩ C23` `cas-index` and `cas-patch` CLI handlers (`ADR-0009`).

use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

/// Native `cas-index` and `cas-patch` CLI handlers with `--lock-contracts` enforcement
/// (strict ISO `C11 ∩ C23`, no `realpath` or `strncpy`).
pub(crate) const CAS_C_SRC: &str = concat!(
    "static int s0_compile_buf(srx_lex__SrcBuf_t *src, srx_lex__TokBuf_t *toks, srx_parse__AstBuf_t *ast, srx_emit__OutBuf_t *out, int emit_c);\n",
    "\n",
    "static void s0_cas_emit_err(int json, uint64_t epoch, const char *code, const char *handle, const char *msg) {\n",
    "    char safe_h[128];\n",
    "    char safe_msg[512];\n",
    "    const char *h_in = handle ? handle : \"\";\n",
    "    const char *m_in = msg ? msg : \"\";\n",
    "    if (!s0_scrub_k_inv_12(h_in, strlen(h_in))) {\n",
    "        s0_copy_str(safe_h, sizeof(safe_h), \"[REDACTED:K-INV-12]\");\n",
    "    } else {\n",
    "        s0_sanitize_trap_field(h_in, safe_h, sizeof(safe_h));\n",
    "    }\n",
    "    if (!s0_scrub_k_inv_12(m_in, strlen(m_in))) {\n",
    "        s0_copy_str(safe_msg, sizeof(safe_msg), \"[REDACTED:K-INV-12]\");\n",
    "    } else {\n",
    "        s0_sanitize_trap_field(m_in, safe_msg, sizeof(safe_msg));\n",
    "    }\n",
    "    if (!json) { fprintf(stderr, \"[%s] %s\\n\", code, safe_msg); return; }\n",
    "    char jbuf[2048];\n",
    "    char ep[32];\n",
    "    S0StrBuf jb;\n",
    "    snprintf(ep, sizeof(ep), \"%llu\", (unsigned long long)epoch);\n",
    "    jb.data = jbuf; jb.len = 0u; jb.cap = sizeof(jbuf); jbuf[0] = '\\0';\n",
    "    if (s0_sb_puts(&jb, \"{\\\"ep\\\":\") && s0_sb_puts(&jb, ep) &&\n",
    "        s0_sb_puts(&jb, \",\\\"h\\\":\\\"\") && s0_sb_put_escaped(&jb, safe_h) &&\n",
    "        s0_sb_puts(&jb, \"\\\",\\\"op\\\":\\\"err\\\",\\\"code\\\":\\\"\") && s0_sb_puts(&jb, code) &&\n",
    "        s0_sb_puts(&jb, \"\\\",\\\"loc\\\":\\\":1:1\\\",\\\"fn\\\":\\\"\\\",\\\"msg\\\":\\\"\") && s0_sb_put_escaped(&jb, safe_msg) &&\n",
    "        s0_sb_puts(&jb, \"\\\",\\\"fix_kind\\\":\\\"stale_handle\\\",\\\"auto_fixable\\\":false,\\\"requires_human_approval\\\":true,\\\"delta\\\":\\\"\\\",\\\"check_ms\\\":0}\")) {\n",
    "        puts(jbuf);\n",
    "    }\n",
    "}\n",
    "\n",
    "static int s0_cmd_cas_index(int argc, char **argv) {\n",
    "    const char *cache_dir = \"target/sn-cache\";\n",
    "    const char *inputs[S0_CAS_MAX_INPUTS];\n",
    "    size_t n_in = 0u;\n",
    "    uint64_t epoch = 0u;\n",
    "    int cache_set = 0, epoch_set = 0, prof_set = 0, is_mcu = 0;\n",
    "    int i = 0, rc = 0;\n",
    "    srx_lex__SrcBuf_t *src = NULL;\n",
    "    srx_lex__TokBuf_t *toks = NULL;\n",
    "    srx_parse__AstBuf_t *ast = NULL;\n",
    "    srx_emit__OutBuf_t *out = NULL;\n",
    "    S0CasFnSpan *fns = NULL;\n",
    "    for (i = 2; i < argc; ++i) {\n",
    "        const char *a = argv[i];\n",
    "        if (strcmp(a, \"--cache-dir\") == 0) {\n",
    "            if (cache_set || i + 1 >= argc || !s0_valid_opt_val(argv[i + 1])) return 3;\n",
    "            cache_dir = argv[++i]; cache_set = 1;\n",
    "        } else if (strcmp(a, \"--epoch\") == 0) {\n",
    "            if (epoch_set || i + 1 >= argc || !s0_parse_strict_u64(argv[i + 1], &epoch)) return 3;\n",
    "            ++i; epoch_set = 1;\n",
    "        } else if (strcmp(a, \"--profile\") == 0) {\n",
    "            const char *pv = NULL;\n",
    "            if (prof_set || i + 1 >= argc || !s0_valid_opt_val(argv[i + 1])) return 3;\n",
    "            pv = argv[++i]; prof_set = 1;\n",
    "            if (strcmp(pv, \"mcu\") == 0 || strcmp(pv, \"rp2350\") == 0 || strcmp(pv, \"McuStaticVault\") == 0 || strcmp(pv, \"McuRp2350\") == 0) is_mcu = 1;\n",
    "            else if (strcmp(pv, \"host\") == 0) is_mcu = 0;\n",
    "            else return 3;\n",
    "        } else if (a[0] == '-') {\n",
    "            return 3;\n",
    "        } else {\n",
    "            if (n_in >= S0_CAS_MAX_INPUTS) return 3;\n",
    "            inputs[n_in++] = a;\n",
    "        }\n",
    "    }\n",
    "    if (n_in == 0u) return 3;\n",
    "    src = (srx_lex__SrcBuf_t *)calloc(1u, sizeof(*src));\n",
    "    toks = (srx_lex__TokBuf_t *)calloc(1u, sizeof(*toks));\n",
    "    ast = (srx_parse__AstBuf_t *)calloc(1u, sizeof(*ast));\n",
    "    out = (srx_emit__OutBuf_t *)calloc(1u, sizeof(*out));\n",
    "    fns = (S0CasFnSpan *)calloc(S0_CAS_MAX_FNS, sizeof(*fns));\n",
    "    if (!src || !toks || !ast || !out || !fns) { rc = 4; goto done; }\n",
    "    for (i = 0; i < (int)n_in; ++i) {\n",
    "        char fhash[65], ehash[65];\n",
    "        size_t fcnt = 0u;\n",
    "        memset(src, 0, sizeof(*src));\n",
    "        if (!s0_check_path_nofollow(inputs[i], 0) || !s0_append_file(src, inputs[i]) || src->len == 0u) { rc = 3; goto done; }\n",
    "        if ((size_t)src->len >= sizeof(src->bytes)) { rc = 3; goto done; }\n",
    "        src->bytes[src->len] = 0u;\n",
    "        if (is_mcu && !s0_check_caps_and_mcu((const char *)src->bytes, 0, 0xFFFFFFFFu, 1, 1)) { rc = 1; goto done; }\n",
    "        if (s0_compile_buf(src, toks, ast, out, 0) != 0) { rc = 1; goto done; }\n",
    "        if (!s0_scan_cas_fns((const char *)src->bytes, (size_t)src->len, fns, S0_CAS_MAX_FNS, &fcnt, ehash)) { rc = 3; goto done; }\n",
    "        s0_sha256_hex_buf(src->bytes, (size_t)src->len, fhash);\n",
    "        rc = s0_write_cas_sidecar(cache_dir, epoch, inputs[i], fhash, ehash, fns, fcnt);\n",
    "        if (rc != 0) goto done;\n",
    "    }\n",
    "done:\n",
    "    free(src); free(toks); free(ast); free(out); free(fns);\n",
    "    return rc;\n",
    "}\n",
    "\n",
    "static int s0_cmd_cas_patch(int argc, char **argv) {\n",
    "    const char *cache_dir = \"target/sn-cache\";\n",
    "    const char *target = NULL, *handle = NULL, *patch_file = NULL, *emit_cand = NULL;\n",
    "    const char *exp_body = NULL, *exp_sig = NULL, *exp_file = NULL;\n",
    "    uint64_t epoch = 0u, tmp_u = 0u, hidx = 0u;\n",
    "    int cache_set = 0, epoch_set = 0, prof_set = 0, lock_contracts = 0, json = 0, is_mcu = 0;\n",
    "    int i = 0, rc = 0;\n",
    "    char actual_fhash[65], cand_ehash[65];\n",
    "    srx_lex__SrcBuf_t *src = NULL, *patch = NULL, *cand = NULL;\n",
    "    srx_lex__TokBuf_t *toks = NULL;\n",
    "    srx_parse__AstBuf_t *ast = NULL;\n",
    "    srx_emit__OutBuf_t *out = NULL;\n",
    "    S0CasFnSpan *sc_fns = NULL, *cand_fns = NULL;\n",
    "    S0CasSidecar sc;\n",
    "    size_t cand_fcnt = 0u;\n",
    "    const S0CasFnSpan *lease = NULL;\n",
    "    memset(&sc, 0, sizeof(sc));\n",
    "    for (i = 2; i < argc; ++i) {\n",
    "        const char *a = argv[i];\n",
    "        if (strcmp(a, \"--cache-dir\") == 0) {\n",
    "            if (cache_set || i + 1 >= argc || !s0_valid_opt_val(argv[i + 1])) return 3;\n",
    "            cache_dir = argv[++i]; cache_set = 1;\n",
    "        } else if (strcmp(a, \"--epoch\") == 0) {\n",
    "            if (epoch_set || i + 1 >= argc || !s0_parse_strict_u64(argv[i + 1], &epoch)) return 3;\n",
    "            ++i; epoch_set = 1;\n",
    "        } else if (strcmp(a, \"--profile\") == 0) {\n",
    "            const char *pv = NULL;\n",
    "            if (prof_set || i + 1 >= argc || !s0_valid_opt_val(argv[i + 1])) return 3;\n",
    "            pv = argv[++i]; prof_set = 1;\n",
    "            if (strcmp(pv, \"mcu\") == 0 || strcmp(pv, \"rp2350\") == 0 || strcmp(pv, \"McuStaticVault\") == 0 || strcmp(pv, \"McuRp2350\") == 0) is_mcu = 1;\n",
    "            else if (strcmp(pv, \"host\") == 0) is_mcu = 0;\n",
    "            else return 3;\n",
    "        } else if (strcmp(a, \"--target\") == 0) {\n",
    "            if (target || i + 1 >= argc || !s0_valid_opt_val(argv[i + 1])) return 3;\n",
    "            target = argv[++i];\n",
    "        } else if (strcmp(a, \"--handle\") == 0) {\n",
    "            if (handle || i + 1 >= argc || !s0_valid_opt_val(argv[i + 1])) return 3;\n",
    "            handle = argv[++i];\n",
    "        } else if (strcmp(a, \"--patch-file\") == 0) {\n",
    "            if (patch_file || i + 1 >= argc || !s0_valid_opt_val(argv[i + 1])) return 3;\n",
    "            patch_file = argv[++i];\n",
    "        } else if (strcmp(a, \"--emit-candidate\") == 0) {\n",
    "            if (emit_cand || i + 1 >= argc || !s0_valid_opt_val(argv[i + 1])) return 3;\n",
    "            emit_cand = argv[++i];\n",
    "        } else if (strcmp(a, \"--expect-body-hash\") == 0) {\n",
    "            if (exp_body || i + 1 >= argc || !s0_valid_opt_val(argv[i + 1])) return 3;\n",
    "            exp_body = argv[++i];\n",
    "        } else if (strcmp(a, \"--expect-sig-hash\") == 0) {\n",
    "            if (exp_sig || i + 1 >= argc || !s0_valid_opt_val(argv[i + 1])) return 3;\n",
    "            exp_sig = argv[++i];\n",
    "        } else if (strcmp(a, \"--expect-file-hash\") == 0) {\n",
    "            if (exp_file || i + 1 >= argc || !s0_valid_opt_val(argv[i + 1])) return 3;\n",
    "            exp_file = argv[++i];\n",
    "        } else if (strcmp(a, \"--max-diagnostics\") == 0 || strcmp(a, \"--max-diag-bytes\") == 0) {\n",
    "            if (i + 1 >= argc || !s0_parse_strict_u64(argv[i + 1], &tmp_u)) return 3;\n",
    "            ++i;\n",
    "        } else if (strcmp(a, \"--lock-contracts\") == 0) {\n",
    "            if (lock_contracts) return 3;\n",
    "            lock_contracts = 1;\n",
    "        } else if (strcmp(a, \"--json\") == 0) {\n",
    "            if (json) return 3;\n",
    "            json = 1;\n",
    "        } else {\n",
    "            return 3;\n",
    "        }\n",
    "    }\n",
    "    if (!target || !handle || !patch_file) return 3;\n",
    "    if (strncmp(handle, \"@fn:\", 4u) != 0 || !s0_parse_strict_u64(handle + 4u, &hidx)) {\n",
    "        s0_cas_emit_err(json, epoch, \"CAS_STALE_HANDLE\", handle, \"Invalid handle format.\");\n",
    "        return 2;\n",
    "    }\n",
    "    src = (srx_lex__SrcBuf_t *)calloc(1u, sizeof(*src));\n",
    "    patch = (srx_lex__SrcBuf_t *)calloc(1u, sizeof(*patch));\n",
    "    cand = (srx_lex__SrcBuf_t *)calloc(1u, sizeof(*cand));\n",
    "    toks = (srx_lex__TokBuf_t *)calloc(1u, sizeof(*toks));\n",
    "    ast = (srx_parse__AstBuf_t *)calloc(1u, sizeof(*ast));\n",
    "    out = (srx_emit__OutBuf_t *)calloc(1u, sizeof(*out));\n",
    "    sc_fns = (S0CasFnSpan *)calloc(S0_CAS_MAX_FNS, sizeof(*sc_fns));\n",
    "    cand_fns = (S0CasFnSpan *)calloc(S0_CAS_MAX_FNS, sizeof(*cand_fns));\n",
    "    if (!src || !patch || !cand || !toks || !ast || !out || !sc_fns || !cand_fns) { rc = 4; goto done; }\n",
    "    sc.fns = sc_fns; sc.fn_cap = S0_CAS_MAX_FNS;\n",
    "    if (!s0_load_cas_lease(cache_dir, epoch, target, &sc) || (size_t)hidx >= sc.fn_count) {\n",
    "        s0_cas_emit_err(json, epoch, \"CAS_STALE_HANDLE\", handle, \"Missing or stale CAS lease. Run cas-index.\");\n",
    "        rc = 2; goto done;\n",
    "    }\n",
    "    lease = &sc.fns[(size_t)hidx];\n",
    "    if (!s0_check_path_nofollow(target, 0) || !s0_append_file(src, target) || src->len == 0u) { rc = 3; goto done; }\n",
    "    if (!s0_check_path_nofollow(patch_file, 0) || !s0_append_file(patch, patch_file)) { rc = 3; goto done; }\n",
    "    s0_sha256_hex_buf(src->bytes, (size_t)src->len, actual_fhash);\n",
    "    if (strcmp(actual_fhash, sc.file_hash) != 0 ||\n",
    "        (exp_file && strcmp(exp_file, sc.file_hash) != 0) ||\n",
    "        (exp_body && strcmp(exp_body, lease->body_hash) != 0) ||\n",
    "        (exp_sig && strcmp(exp_sig, lease->sig_hash) != 0) ||\n",
    "        lease->start_byte >= lease->end_byte || lease->end_byte > (size_t)src->len) {\n",
    "        s0_cas_emit_err(json, epoch, \"CAS_STALE_HANDLE\", handle, \"Stale edit-CAS lease hash or span.\");\n",
    "        rc = 2; goto done;\n",
    "    }\n",
    "    if (!s0_append_bytes(cand, (const char *)src->bytes, lease->start_byte) ||\n",
    "        !s0_append_bytes(cand, (const char *)patch->bytes, (size_t)patch->len) ||\n",
    "        !s0_append_bytes(cand, (const char *)(src->bytes + lease->end_byte), (size_t)src->len - lease->end_byte) ||\n",
    "        (size_t)cand->len >= sizeof(cand->bytes)) {\n",
    "        rc = 3; goto done;\n",
    "    }\n",
    "    cand->bytes[cand->len] = 0u;\n",
    "    if (is_mcu && !s0_check_caps_and_mcu((const char *)cand->bytes, 0, 0xFFFFFFFFu, 1, 1)) {\n",
    "        s0_cas_emit_err(json, epoch, \"PQC_PROFILE\", handle, \"Candidate rejected by MCU profile guard.\");\n",
    "        rc = 1; goto done;\n",
    "    }\n",
    "    if (s0_compile_buf(cand, toks, ast, out, 0) != 0) {\n",
    "        s0_cas_emit_err(json, epoch, \"SN_CHECK_FAILED\", handle, \"Candidate failed check.\");\n",
    "        rc = 1; goto done;\n",
    "    }\n",
    "    if (lock_contracts) {\n",
    "        if (!s0_scan_cas_fns((const char *)cand->bytes, (size_t)cand->len, cand_fns, S0_CAS_MAX_FNS, &cand_fcnt, cand_ehash)) {\n",
    "            rc = 2; goto done;\n",
    "        }\n",
    "        if (strcmp(cand_ehash, sc.extern_attrs_hash) != 0) {\n",
    "            s0_cas_emit_err(json, epoch, \"EXTERN_ATTRS_LOCKED\", \"@file\", \"Extern attributes modified under --lock-contracts.\");\n",
    "            rc = 2; goto done;\n",
    "        }\n",
    "        if ((size_t)hidx >= cand_fcnt ||\n",
    "            strcmp(cand_fns[(size_t)hidx].name, lease->name) != 0 ||\n",
    "            strcmp(cand_fns[(size_t)hidx].sig_hash, lease->sig_hash) != 0 ||\n",
    "            strcmp(cand_fns[(size_t)hidx].contract_hash, lease->contract_hash) != 0) {\n",
    "            s0_cas_emit_err(json, epoch, \"CONTRACT_LOCKED\", handle, \"Signature or contract modified under --lock-contracts.\");\n",
    "            rc = 2; goto done;\n",
    "        }\n",
    "    }\n",
    "    if (emit_cand) {\n",
    "        char pdir[S0_MAX_PATH];\n",
    "        s0_parent_dir(emit_cand, pdir, sizeof(pdir));\n",
    "        if (!s0_check_path_nofollow(pdir, 1) || s0_is_symlink_path(emit_cand) || s0_is_dir_nosymlink(emit_cand)) { rc = 3; goto done; }\n",
    "        rc = s0_write_file(emit_cand, cand->bytes, (size_t)cand->len);\n",
    "    } else {\n",
    "        if (!s0_check_path_nofollow(target, 0)) { rc = 3; goto done; }\n",
    "        rc = s0_write_file(target, cand->bytes, (size_t)cand->len);\n",
    "    }\n",
    "done:\n",
    "    free(src); free(patch); free(cand); free(toks); free(ast); free(out); free(sc_fns); free(cand_fns);\n",
    "    return rc;\n",
    "}\n",
    "\n",
);

pub(crate) fn smoke_test_native_cas(repo_root: &Path, bin_path: &Path) -> Result<(), String> {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp = std::env::temp_dir().join(format!(
        "sn-xtask-native-cas-smoke-{}-{nanos}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&tmp);
    crate::ensure_safe_dir_nofollow(&tmp)?;
    let target = tmp.join("sample.sn");
    let patch_ok = tmp.join("ok.sn");
    let patch_sig = tmp.join("sig.sn");
    let cand = tmp.join("cand.sn");
    let cache = tmp.join("cache");
    let orig = b"pub fn add_one(x: U64) -> U64 ! {} {\n    x + 1\n}\n";
    crate::write_atomic_nofollow(&target, orig)?;
    crate::write_atomic_nofollow(
        &patch_ok,
        b"pub fn add_one(x: U64) -> U64 ! {} {\n    x + 2\n}\n",
    )?;
    crate::write_atomic_nofollow(
        &patch_sig,
        b"pub fn add_one(x: U32) -> U32 ! {} {\n    x + 2\n}\n",
    )?;

    let res = (|| -> Result<(), String> {
        crate::compiler::run_checked_cmd(
            Command::new(bin_path)
                .args(["cas-index", "--cache-dir"])
                .arg(&cache)
                .args(["--epoch", "0"])
                .arg(&target),
            "native srx-sn cas-index smoke",
        )?;
        let sig_res = Command::new(bin_path)
            .args(["cas-patch", "--cache-dir"])
            .arg(&cache)
            .args(["--epoch", "0", "--target"])
            .arg(&target)
            .args(["--handle", "@fn:0", "--patch-file"])
            .arg(&patch_sig)
            .args(["--lock-contracts", "--json"])
            .output()
            .map_err(|e| format!("Failed spawning native cas-patch lock probe: {e}"))?;
        if sig_res.status.code() != Some(2)
            || !String::from_utf8_lossy(&sig_res.stdout).contains("CONTRACT_LOCKED")
        {
            return Err(format!(
                "native cas-patch --lock-contracts unexpected ({:?}).",
                sig_res.status.code()
            ));
        }
        crate::compiler::run_checked_cmd(
            Command::new(bin_path)
                .args(["cas-patch", "--cache-dir"])
                .arg(&cache)
                .args(["--epoch", "0", "--target"])
                .arg(&target)
                .args(["--handle", "@fn:0", "--patch-file"])
                .arg(&patch_ok)
                .args(["--lock-contracts", "--emit-candidate"])
                .arg(&cand),
            "native srx-sn cas-patch preview smoke",
        )?;
        if crate::read_regular_utf8_capped(&target, 4096)?
            != std::str::from_utf8(orig).unwrap_or("")
        {
            return Err("native cas-patch --emit-candidate mutated target.".to_owned());
        }
        crate::compiler::run_checked_cmd(
            Command::new(bin_path)
                .args(["cas-patch", "--cache-dir"])
                .arg(&cache)
                .args(["--epoch", "0", "--target"])
                .arg(&target)
                .args(["--handle", "@fn:0", "--patch-file"])
                .arg(&patch_ok)
                .arg("--lock-contracts"),
            "native srx-sn cas-patch commit smoke",
        )?;
        let stale = Command::new(bin_path)
            .args(["cas-patch", "--cache-dir"])
            .arg(&cache)
            .args(["--epoch", "0", "--target"])
            .arg(&target)
            .args(["--handle", "@fn:0", "--patch-file"])
            .arg(&patch_ok)
            .output()
            .map_err(|e| format!("Failed spawning native cas-patch stale probe: {e}"))?;
        if stale.status.code() != Some(2) {
            return Err(format!(
                "native cas-patch stale lease exited {:?}, expected 2.",
                stale.status.code()
            ));
        }
        let secret_h = Command::new(bin_path)
            .args(["cas-patch", "--cache-dir"])
            .arg(&cache)
            .args(["--epoch", "0", "--target"])
            .arg(&target)
            .args(["--handle", "SRX-PQC-SK1:canary", "--patch-file"])
            .arg(&patch_ok)
            .arg("--json")
            .output()
            .map_err(|e| format!("Failed spawning native cas-patch secret handle probe: {e}"))?;
        let secret_out = String::from_utf8_lossy(&secret_h.stdout);
        if secret_h.status.code() != Some(2)
            || secret_out.contains("SRX-PQC-SK1:canary")
            || !secret_out.contains("[REDACTED:K-INV-12]")
        {
            return Err(format!(
                "native cas-patch failed K-INV-12 handle redaction ({:?}): {secret_out}",
                secret_h.status.code()
            ));
        }
        #[cfg(unix)]
        {
            let link_dir = tmp.join("link_dir");
            let link_cache = tmp.join("link_cache");
            std::os::unix::fs::symlink(&tmp, &link_dir)
                .map_err(|e| format!("symlink link_dir failed: {e}"))?;
            std::os::unix::fs::symlink(&cache, &link_cache)
                .map_err(|e| format!("symlink link_cache failed: {e}"))?;
            let idx_sym = Command::new(bin_path)
                .args(["cas-index", "--cache-dir"])
                .arg(&cache)
                .args(["--epoch", "0"])
                .arg(link_dir.join("sample.sn"))
                .output()
                .map_err(|e| format!("Failed spawning native cas-index symlink probe: {e}"))?;
            if idx_sym.status.code() != Some(3) {
                return Err(format!(
                    "native cas-index accepted symlink ancestor ({:?}), expected 3.",
                    idx_sym.status.code()
                ));
            }
            let lease_sym = Command::new(bin_path)
                .args(["cas-patch", "--cache-dir"])
                .arg(&link_cache)
                .args(["--epoch", "0", "--target"])
                .arg(&target)
                .args(["--handle", "@fn:0", "--patch-file"])
                .arg(&patch_ok)
                .output()
                .map_err(|e| {
                    format!("Failed spawning native cas-patch symlink cache probe: {e}")
                })?;
            if lease_sym.status.code() != Some(2) {
                return Err(format!(
                    "native cas-patch accepted symlink cache_dir ({:?}), expected 2.",
                    lease_sym.status.code()
                ));
            }
            // Re-index after the commit smoke so emit-candidate reaches the write guard.
            crate::compiler::run_checked_cmd(
                Command::new(bin_path)
                    .args(["cas-index", "--cache-dir"])
                    .arg(&cache)
                    .args(["--epoch", "1"])
                    .arg(&target),
                "native srx-sn cas-index epoch 1 smoke",
            )?;
            let emit_sym = Command::new(bin_path)
                .args(["cas-patch", "--cache-dir"])
                .arg(&cache)
                .args(["--epoch", "1", "--target"])
                .arg(&target)
                .args(["--handle", "@fn:0", "--patch-file"])
                .arg(&patch_ok)
                .args(["--emit-candidate"])
                .arg(link_dir.join("out.sn"))
                .output()
                .map_err(|e| {
                    format!("Failed spawning native cas-patch symlink emit-candidate probe: {e}")
                })?;
            if emit_sym.status.code() != Some(3) {
                return Err(format!(
                    "native cas-patch accepted symlink emit-candidate ancestor ({:?}), expected 3.",
                    emit_sym.status.code()
                ));
            }
        }
        let _ = repo_root;
        Ok(())
    })();
    let _ = fs::remove_dir_all(&tmp);
    res
}

#[cfg(test)]
mod tests {
    use super::CAS_C_SRC;

    #[test]
    fn cas_c_source_is_strict_c11_and_safe() {
        assert!(CAS_C_SRC.contains("s0_cmd_cas_index"));
        assert!(CAS_C_SRC.contains("s0_cmd_cas_patch"));
        assert!(CAS_C_SRC.contains("s0_check_path_nofollow"));
        assert!(CAS_C_SRC.contains("s0_scrub_k_inv_12"));
        assert!(CAS_C_SRC.contains("CONTRACT_LOCKED"));
        assert!(CAS_C_SRC.contains("EXTERN_ATTRS_LOCKED"));
        assert!(!CAS_C_SRC.contains("strncpy"));
        assert!(!CAS_C_SRC.contains("realpath"));
        assert!(!CAS_C_SRC.contains("_fullpath"));
    }
}
