//! Full 5-module `wave4/selfhost` (`stage2_core`) dual-CC DDC helper (`ADR-0009`).

use crate::cc_driver::{CcDriver, CcToolchain, CompileOpts};
use crate::compiler_seed_scale::{
    bundle_compiler_srx_sn_package, bundle_host_lpce_sources, bundle_stdlib_sn_bridge_package,
    bundle_tools_sn_verify_package, read_live_selfhost_sources, scale_wave4_selfhost_to_host,
};
use std::path::{Path, PathBuf};
use std::process::Command;

const SELFHOST_REQUIRED_SYMBOLS: &[&str] = &[
    "sn_lex__lex_all",
    "sn_parse__parse_module",
    "sn_check__check_module",
    "sn_emit__emit_c11_buf",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SelfhostStage2bDdcReport {
    pub selfhost_seed_loc: usize,
    pub selfhost_seed_sha256: String,
    pub stage2b_fixed_point_c_sha256: String,
    pub tools_sn_verify_c_sha256: String,
    pub stdlib_sn_bridge_c_sha256: String,
}

/// Returns the standalone strict ISO `C11 ∩ C23` CLI driver appended to `stage0_selfhost.c`.
pub fn stage0_selfhost_cli_driver_c_source() -> &'static str {
    concat!(
        "#include <stdio.h>\n",
        "#include <stdlib.h>\n",
        "#include <string.h>\n",
        "\n",
        "int main(int argc, char **argv) {\n",
        "    srx_lex__SrcBuf_t *src = NULL;\n",
        "    srx_lex__TokBuf_t *toks = NULL;\n",
        "    srx_parse__AstBuf_t *ast = NULL;\n",
        "    srx_emit__OutBuf_t *out = NULL;\n",
        "    FILE *fin = NULL;\n",
        "    FILE *fout = NULL;\n",
        "    int ch = 0;\n",
        "    uint32_t rc = 0u;\n",
        "    if (argc == 2 && strcmp(argv[1], \"--version\") == 0) {\n",
        "        puts(\"shulni stage0_min selfhost (ADR-0009)\");\n",
        "        return 0;\n",
        "    }\n",
        "    if (argc != 5) return 2;\n",
        "    if (strcmp(argv[1], \"emit-c11\") != 0 && strcmp(argv[1], \"emit-c23\") != 0) return 2;\n",
        "    if (strcmp(argv[3], \"-o\") != 0) return 2;\n",
        "    src = (srx_lex__SrcBuf_t *)calloc(1u, sizeof(*src));\n",
        "    toks = (srx_lex__TokBuf_t *)calloc(1u, sizeof(*toks));\n",
        "    ast = (srx_parse__AstBuf_t *)calloc(1u, sizeof(*ast));\n",
        "    out = (srx_emit__OutBuf_t *)calloc(1u, sizeof(*out));\n",
        "    if (!src || !toks || !ast || !out) {\n",
        "        free(src); free(toks); free(ast); free(out);\n",
        "        return 4;\n",
        "    }\n",
        "    fin = fopen(argv[2], \"rb\");\n",
        "    if (!fin) {\n",
        "        free(src); free(toks); free(ast); free(out);\n",
        "        return 5;\n",
        "    }\n",
        "    while ((ch = fgetc(fin)) != EOF) {\n",
        "        if ((size_t)src->len >= sizeof(src->bytes)) {\n",
        "            fclose(fin); free(src); free(toks); free(ast); free(out);\n",
        "            return 6;\n",
        "        }\n",
        "        src->bytes[src->len] = (uint8_t)ch;\n",
        "        src->len += 1u;\n",
        "    }\n",
        "    fclose(fin);\n",
        "    if (src->len == 0u) {\n",
        "        free(src); free(toks); free(ast); free(out);\n",
        "        return 6;\n",
        "    }\n",
        "    rc = sn_lex__lex_all(src, toks);\n",
        "    if (rc == 0u) rc = sn_parse__parse_module(toks, ast);\n",
        "    if (rc == 0u) rc = sn_check__check_module(ast);\n",
        "    if (rc == 0u) rc = sn_emit__emit_c11_buf(src, ast, out);\n",
        "    if (rc != 0u || out->overflow || out->len == 0u) {\n",
        "        free(src); free(toks); free(ast); free(out);\n",
        "        return 7;\n",
        "    }\n",
        "    fout = fopen(argv[4], \"wb\");\n",
        "    if (!fout) {\n",
        "        free(src); free(toks); free(ast); free(out);\n",
        "        return 8;\n",
        "    }\n",
        "    if (fwrite(out->bytes, 1u, (size_t)out->len, fout) != (size_t)out->len) {\n",
        "        fclose(fout); free(src); free(toks); free(ast); free(out);\n",
        "        return 9;\n",
        "    }\n",
        "    fclose(fout);\n",
        "    free(src); free(toks); free(ast); free(out);\n",
        "    return 0;\n",
        "}\n",
    )
}

/// Validates a Stage 2b self-emitted C source and appends the standalone CLI driver.
pub fn assemble_selfhost_stage0_seed_c(stage2b_c: &str) -> Result<String, String> {
    for sym in SELFHOST_REQUIRED_SYMBOLS {
        if !stage2b_c.contains(sym) {
            return Err(format!(
                "Self-hosted stage2b C source is missing required symbol '{sym}'."
            ));
        }
    }
    if stage2b_c.contains("int main(") {
        return Err("Self-hosted stage2b C source already contains 'int main('.".to_owned());
    }
    let driver = stage0_selfhost_cli_driver_c_source();
    let mut out = String::with_capacity(stage2b_c.len() + driver.len() + 192);
    out.push_str(
        "/* Shulni Stage 0 self-hosted single-file bootstrap seed (ISO C11/C23, ADR-0009). Do not edit. */\n",
    );
    out.push_str("#define _CRT_SECURE_NO_WARNINGS 1\n");
    out.push_str(stage2b_c);
    if !stage2b_c.ends_with('\n') {
        out.push('\n');
    }
    out.push('\n');
    out.push_str(driver);
    Ok(out)
}

fn stage2_core_driver_c_source() -> &'static str {
    concat!(
        "#define _CRT_SECURE_NO_WARNINGS 1\n",
        "#include \"stage2_core.h\"\n",
        "#include <stdio.h>\n",
        "#include <stdlib.h>\n",
        "int main(int argc, char **argv) {\n",
        "    srx_lex__SrcBuf_t *src = NULL;\n",
        "    srx_lex__TokBuf_t *toks = NULL;\n",
        "    srx_parse__AstBuf_t *ast = NULL;\n",
        "    srx_emit__OutBuf_t *out = NULL;\n",
        "    FILE *fin = NULL;\n",
        "    FILE *fout = NULL;\n",
        "    int ch = 0;\n",
        "    uint32_t rc = 0u;\n",
        "    if (argc != 3) return 2;\n",
        "    if (sn_selfhost_parity_suite() != 0u) return 3;\n",
        "    src = (srx_lex__SrcBuf_t *)calloc(1u, sizeof(*src));\n",
        "    toks = (srx_lex__TokBuf_t *)calloc(1u, sizeof(*toks));\n",
        "    ast = (srx_parse__AstBuf_t *)calloc(1u, sizeof(*ast));\n",
        "    out = (srx_emit__OutBuf_t *)calloc(1u, sizeof(*out));\n",
        "    if (!src || !toks || !ast || !out) { free(src); free(toks); free(ast); free(out); return 4; }\n",
        "    fin = fopen(argv[1], \"rb\");\n",
        "    if (!fin) { free(src); free(toks); free(ast); free(out); return 5; }\n",
        "    while ((ch = fgetc(fin)) != EOF) {\n",
        "        if (src->len >= 4096u) { fclose(fin); free(src); free(toks); free(ast); free(out); return 6; }\n",
        "        src->bytes.data[src->len] = (uint8_t)ch;\n",
        "        src->len += 1u;\n",
        "    }\n",
        "    fclose(fin);\n",
        "    rc = sn_stage2_compile(src, toks, ast, out);\n",
        "    if (rc != 0u || out->overflow || out->len == 0u) {\n",
        "        free(src); free(toks); free(ast); free(out);\n",
        "        return 7;\n",
        "    }\n",
        "    fout = fopen(argv[2], \"wb\");\n",
        "    if (!fout) { free(src); free(toks); free(ast); free(out); return 8; }\n",
        "    if (fwrite(out->bytes.data, 1u, (size_t)out->len, fout) != (size_t)out->len) {\n",
        "        fclose(fout); free(src); free(toks); free(ast); free(out); return 9;\n",
        "    }\n",
        "    fclose(fout);\n",
        "    free(src); free(toks); free(ast); free(out);\n",
        "    return 0;\n",
        "}\n",
    )
}

pub(crate) fn validate_stage2_core_inputs(repo_root: &Path) -> Result<(PathBuf, PathBuf), String> {
    let manifest = repo_root.join("wave4/selfhost/sn.toml");
    let math_sn = repo_root.join("stdlib/sn-base/src/math.sn");
    for (label, path) in [
        ("wave4/selfhost/sn.toml", &manifest),
        ("stdlib/sn-base/src/math.sn", &math_sn),
    ] {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            crate::compiler::reject_symlink_ancestors(parent)?;
        }
        if !crate::compiler::is_regular_non_symlink(path) {
            return Err(format!(
                "Missing or non-regular stage2_core DDC input '{label}' at '{}'.",
                path.display()
            ));
        }
    }
    Ok((manifest, math_sn))
}

/// Emits `wave4/selfhost` (`stage2_core`) to C, compiles and runs the 108-sample parity
/// suite plus `stdlib/sn-base/src/math.sn` on both toolchains, and verifies SHA-256 parity.
pub(crate) fn run_stage2_core_ddc(
    repo_root: &Path,
    srx_sn: &Path,
    tc_a: &CcToolchain,
    tc_b: &CcToolchain,
    out_abs: &Path,
) -> Result<String, String> {
    let (manifest, math_sn) = validate_stage2_core_inputs(repo_root)?;
    let core_dir = out_abs.join("stage2_core");
    let core_abi = core_dir.join("abi");
    crate::ensure_safe_dir_nofollow(&core_abi)?;

    let core_c = core_dir.join("stage2_core.c");
    let core_h = core_abi.join("stage2_core.h");
    crate::compiler::reject_symlink_output_target(&core_c)?;
    crate::compiler::reject_symlink_output_target(&core_h)?;

    crate::compiler::run_checked_cmd(
        Command::new(srx_sn)
            .args(["pkg-emit-c11", "--profile", "host", "--locked", "--out-dir"])
            .arg(&core_dir)
            .arg("--abi-dir")
            .arg(&core_abi)
            .arg(&manifest),
        "srx-sn pkg-emit-c11 stage2_core",
    )?;

    let driver_c = core_dir.join("stage2_core_driver.c");
    crate::compiler::reject_symlink_output_target(&driver_c)?;
    crate::write_atomic_nofollow(&driver_c, stage2_core_driver_c_source().as_bytes())?;

    let bin_a = core_dir.join(crate::compiler::exe_name("stage2_core_a"));
    let bin_b = core_dir.join(crate::compiler::exe_name("stage2_core_b"));
    crate::compiler::compile_with_tc(
        tc_a,
        &core_abi,
        &[&core_c, &driver_c],
        &bin_a,
        "compile stage2_core (cc_a)",
    )?;
    crate::compiler::compile_with_tc(
        tc_b,
        &core_abi,
        &[&core_c, &driver_c],
        &bin_b,
        "compile stage2_core (cc_b)",
    )?;

    let math_a_c = core_dir.join("math_a.c");
    let math_b_c = core_dir.join("math_b.c");
    crate::compiler::reject_symlink_output_target(&math_a_c)?;
    crate::compiler::reject_symlink_output_target(&math_b_c)?;
    crate::compiler::run_checked_cmd(
        Command::new(&bin_a).arg(&math_sn).arg(&math_a_c),
        "run stage2_core (cc_a)",
    )?;
    crate::compiler::run_checked_cmd(
        Command::new(&bin_b).arg(&math_sn).arg(&math_b_c),
        "run stage2_core (cc_b)",
    )?;

    let bytes_a =
        crate::read_regular_bytes_capped(&math_a_c, crate::compiler::MAX_DDC_ARTIFACT_BYTES)
            .map_err(|e| format!("Failed reading '{}': {e}", math_a_c.display()))?;
    let bytes_b =
        crate::read_regular_bytes_capped(&math_b_c, crate::compiler::MAX_DDC_ARTIFACT_BYTES)
            .map_err(|e| format!("Failed reading '{}': {e}", math_b_c.display()))?;
    let hash_a = crate::sha256::sha256_hex(&bytes_a);
    let hash_b = crate::sha256::sha256_hex(&bytes_b);
    if hash_a != hash_b {
        return Err(format!(
            "stage2_core multi-CC DDC mismatch on math.sn: cc_a={hash_a} cc_b={hash_b}"
        ));
    }
    Ok(hash_a)
}

fn opt_for_tc(tc: &CcToolchain) -> &'static str {
    if tc.driver == CcDriver::GnuClang {
        "-O1"
    } else {
        "/O2"
    }
}

fn read_checked_pair_sha256(
    path_a: &Path,
    path_b: &Path,
    label: &str,
) -> Result<(Vec<u8>, String), String> {
    let bytes_a = crate::read_regular_bytes_capped(path_a, crate::compiler::MAX_DDC_ARTIFACT_BYTES)
        .map_err(|e| format!("Failed reading '{}': {e}", path_a.display()))?;
    let bytes_b = crate::read_regular_bytes_capped(path_b, crate::compiler::MAX_DDC_ARTIFACT_BYTES)
        .map_err(|e| format!("Failed reading '{}': {e}", path_b.display()))?;
    if bytes_a.is_empty() || bytes_b.is_empty() {
        return Err(format!("Empty output emitted for '{label}'."));
    }
    let hash_a = crate::sha256::sha256_hex(&bytes_a);
    let hash_b = crate::sha256::sha256_hex(&bytes_b);
    if hash_a != hash_b {
        return Err(format!(
            "Dual-CC mismatch on '{label}': cc_a={hash_a} cc_b={hash_b}"
        ));
    }
    Ok((bytes_a, hash_a))
}

fn run_emit_pair(
    bin_a: &Path,
    bin_b: &Path,
    input: &Path,
    out_a: &Path,
    out_b: &Path,
    label: &str,
) -> Result<(Vec<u8>, String), String> {
    crate::compiler::reject_symlink_output_target(out_a)?;
    crate::compiler::reject_symlink_output_target(out_b)?;
    crate::compiler::run_checked_cmd(
        Command::new(bin_a)
            .arg("emit-c11")
            .arg(input)
            .arg("-o")
            .arg(out_a),
        &format!("{label} (cc_a)"),
    )?;
    crate::compiler::run_checked_cmd(
        Command::new(bin_b)
            .arg("emit-c11")
            .arg(input)
            .arg("-o")
            .arg(out_b),
        &format!("{label} (cc_b)"),
    )?;
    read_checked_pair_sha256(out_a, out_b, label)
}

fn verify_selfhost_crate_pair(
    tc_a: &CcToolchain,
    seed_dir: &Path,
    stage2b_bin_a: &Path,
    stage2b_bin_b: &Path,
    label: &str,
    source: &str,
    entry_fn: &str,
) -> Result<String, String> {
    let in_sn = seed_dir.join(format!("{label}.sn"));
    let out_a_c = seed_dir.join(format!("{label}_a.c"));
    let out_b_c = seed_dir.join(format!("{label}_b.c"));
    let harness_c = seed_dir.join(format!("{label}_harness.c"));
    let exec_bin = seed_dir.join(crate::compiler::exe_name(&format!("{label}_exec")));
    for p in [&in_sn, &out_a_c, &out_b_c, &harness_c, &exec_bin] {
        crate::compiler::reject_symlink_output_target(p)?;
    }
    crate::write_atomic_nofollow(&in_sn, source.as_bytes())?;
    let (_, hash) = run_emit_pair(
        stage2b_bin_a,
        stage2b_bin_b,
        &in_sn,
        &out_a_c,
        &out_b_c,
        &format!("stage2b emit-c11 {label}.sn"),
    )?;
    let harness_src = format!(
        "#include <stdint.h>\nuint32_t {entry_fn}(void);\nint main(void) {{\n    return {entry_fn}() == 0u ? 0 : 1;\n}}\n"
    );
    crate::write_atomic_nofollow(&harness_c, harness_src.as_bytes())?;
    let extra_flags: &[&str] = if tc_a.driver == CcDriver::MsvcCl {
        &["/wd4244"]
    } else {
        &[]
    };
    let mut exec_cc = tc_a.build_command(
        &[],
        &[out_a_c.as_path(), harness_c.as_path()],
        &exec_bin,
        &CompileOpts {
            extra_flags,
            ..CompileOpts::default()
        },
    )?;
    crate::compiler::run_checked_cmd(&mut exec_cc, &format!("compile self-compiled {label}.c"))?;
    crate::compiler::run_checked_cmd(
        &mut Command::new(&exec_bin),
        &format!("run self-compiled {label}_exec"),
    )?;
    Ok(hash)
}

/// Proves the 3-stage `stage1_min -> stage2b == stage2c` self-hosted fixed point on both
/// toolchains, checks cross-stage parity on `math.sn`, `compiler_pkg.sn`, and `lpce_modules.sn`,
/// and self-compiles + executes `tools/sn-verify` and `stdlib/sn-bridge`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn verify_selfhost_stage2b_ddc(
    repo_root: &Path,
    tc_a: &CcToolchain,
    tc_b: &CcToolchain,
    seed_dir: &Path,
    stage1_bin_a: &Path,
    stage1_bin_b: &Path,
    expected_math_sha256: &str,
    expected_compiler_pkg_sha256: &str,
    expected_lpce_sha256: &str,
) -> Result<SelfhostStage2bDdcReport, String> {
    let (_, math_sn) = validate_stage2_core_inputs(repo_root)?;
    let (lex_src, parse_src, check_src, emit_src) = read_live_selfhost_sources(repo_root)?;
    let scaled = scale_wave4_selfhost_to_host(&lex_src, &parse_src, &check_src, &emit_src)?;
    let lpce_host_src = bundle_host_lpce_sources(&scaled);
    let lpce_host_in = seed_dir.join("lpce_host.sn");
    let stage2b_a_c = seed_dir.join("stage2b_a.c");
    let stage2b_b_c = seed_dir.join("stage2b_b.c");
    crate::compiler::reject_symlink_output_target(&lpce_host_in)?;
    crate::write_atomic_nofollow(&lpce_host_in, lpce_host_src.as_bytes())?;

    let (stage2b_bytes_a, stage2b_sha) = run_emit_pair(
        stage1_bin_a,
        stage1_bin_b,
        &lpce_host_in,
        &stage2b_a_c,
        &stage2b_b_c,
        "stage1_min emit-c11 lpce_host.sn",
    )?;
    let stage2b_text = String::from_utf8(stage2b_bytes_a)
        .map_err(|e| format!("stage2b_a.c is not valid UTF-8: {e}"))?;
    let selfhost_seed_c = assemble_selfhost_stage0_seed_c(&stage2b_text)?;
    let selfhost_seed_path = seed_dir.join("stage0_selfhost.c");
    crate::compiler::reject_symlink_output_target(&selfhost_seed_path)?;
    crate::write_atomic_nofollow(&selfhost_seed_path, selfhost_seed_c.as_bytes())?;
    let selfhost_seed_loc = selfhost_seed_c.lines().count();
    let selfhost_seed_sha256 = crate::sha256::sha256_hex(selfhost_seed_c.as_bytes());

    let stage2b_bin_a = seed_dir.join(crate::compiler::exe_name("stage2b_bin_a"));
    let stage2b_bin_b = seed_dir.join(crate::compiler::exe_name("stage2b_bin_b"));
    crate::compiler::compile_standalone_with_tc(
        tc_a,
        &selfhost_seed_path,
        &stage2b_bin_a,
        opt_for_tc(tc_a),
        "compile stage0_selfhost.c (cc_a)",
    )?;
    crate::compiler::compile_standalone_with_tc(
        tc_b,
        &selfhost_seed_path,
        &stage2b_bin_b,
        opt_for_tc(tc_b),
        "compile stage0_selfhost.c (cc_b)",
    )?;
    crate::compiler::run_checked_cmd(
        Command::new(&stage2b_bin_a).arg("--version"),
        "stage2b_bin_a --version",
    )?;
    crate::compiler::run_checked_cmd(
        Command::new(&stage2b_bin_b).arg("--version"),
        "stage2b_bin_b --version",
    )?;

    let stage2c_a_c = seed_dir.join("stage2c_a.c");
    let stage2c_b_c = seed_dir.join("stage2c_b.c");
    let (_, stage2c_sha) = run_emit_pair(
        &stage2b_bin_a,
        &stage2b_bin_b,
        &lpce_host_in,
        &stage2c_a_c,
        &stage2c_b_c,
        "stage2b emit-c11 lpce_host.sn (stage2c)",
    )?;
    if stage2c_sha != stage2b_sha {
        return Err(format!(
            "Stage 2b==2c fixed-point mismatch: stage2b={stage2b_sha} stage2c={stage2c_sha}"
        ));
    }

    let (_, math_2b_sha) = run_emit_pair(
        &stage2b_bin_a,
        &stage2b_bin_b,
        &math_sn,
        &seed_dir.join("math_2b_a.c"),
        &seed_dir.join("math_2b_b.c"),
        "stage2b emit-c11 math.sn",
    )?;
    if math_2b_sha != expected_math_sha256 {
        return Err(format!(
            "stage2b math.sn parity mismatch: got={math_2b_sha} expected={expected_math_sha256}"
        ));
    }

    let compiler_pkg_src = bundle_compiler_srx_sn_package(repo_root)?;
    let compiler_pkg_in = seed_dir.join("compiler_pkg_2b.sn");
    crate::compiler::reject_symlink_output_target(&compiler_pkg_in)?;
    crate::write_atomic_nofollow(&compiler_pkg_in, compiler_pkg_src.as_bytes())?;
    let (_, pkg_2b_sha) = run_emit_pair(
        &stage2b_bin_a,
        &stage2b_bin_b,
        &compiler_pkg_in,
        &seed_dir.join("compiler_pkg_2b_a.c"),
        &seed_dir.join("compiler_pkg_2b_b.c"),
        "stage2b emit-c11 compiler_pkg.sn",
    )?;
    if pkg_2b_sha != expected_compiler_pkg_sha256 {
        return Err(format!(
            "stage2b compiler_pkg.sn parity mismatch: got={pkg_2b_sha} expected={expected_compiler_pkg_sha256}"
        ));
    }

    let lpce_in = seed_dir.join("lpce_modules.sn");
    let (_, lpce_2b_sha) = run_emit_pair(
        &stage2b_bin_a,
        &stage2b_bin_b,
        &lpce_in,
        &seed_dir.join("lpce_2b_a.c"),
        &seed_dir.join("lpce_2b_b.c"),
        "stage2b emit-c11 lpce_modules.sn",
    )?;
    if lpce_2b_sha != expected_lpce_sha256 {
        return Err(format!(
            "stage2b lpce_modules.sn parity mismatch: got={lpce_2b_sha} expected={expected_lpce_sha256}"
        ));
    }

    let verify_src = bundle_tools_sn_verify_package(repo_root)?;
    let tools_sn_verify_c_sha256 = verify_selfhost_crate_pair(
        tc_a,
        seed_dir,
        &stage2b_bin_a,
        &stage2b_bin_b,
        "tools_sn_verify",
        &verify_src,
        "sn_verify_tools_sn_verify_self_check",
    )?;
    let bridge_src = bundle_stdlib_sn_bridge_package(repo_root)?;
    let stdlib_sn_bridge_c_sha256 = verify_selfhost_crate_pair(
        tc_a,
        seed_dir,
        &stage2b_bin_a,
        &stage2b_bin_b,
        "stdlib_sn_bridge",
        &bridge_src,
        "sn_sn_bridge_parity_suite",
    )?;

    Ok(SelfhostStage2bDdcReport {
        selfhost_seed_loc,
        selfhost_seed_sha256,
        stage2b_fixed_point_c_sha256: stage2b_sha,
        tools_sn_verify_c_sha256,
        stdlib_sn_bridge_c_sha256,
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn assemble_selfhost_stage0_seed_c_validates_symbols_and_rejects_dup_main() -> Result<(), String>
    {
        let valid = "uint32_t sn_lex__lex_all(void) { return 0; }\n\
uint32_t sn_parse__parse_module(void) { return 0; }\n\
uint32_t sn_check__check_module(void) { return 0; }\n\
uint32_t sn_emit__emit_c11_buf(void) { return 0; }\n";
        let out = super::assemble_selfhost_stage0_seed_c(valid)?;
        assert!(out.contains("shulni stage0_min selfhost (ADR-0009)"));
        assert!(out.contains("int main(int argc, char **argv)"));
        assert!(out.contains("sizeof(src->bytes)"));
        assert!(out.contains("out->bytes"));

        let missing = "uint32_t sn_lex__lex_all(void) { return 0; }\n";
        assert!(super::assemble_selfhost_stage0_seed_c(missing).is_err());

        let with_main = format!("{valid}\nint main(void) {{ return 0; }}\n");
        assert!(super::assemble_selfhost_stage0_seed_c(&with_main).is_err());
        Ok(())
    }
    #[cfg(unix)]
    #[test]
    fn validate_stage2_core_inputs_rejects_symlinks() -> Result<(), String> {
        use std::fs;
        use std::os::unix::fs::symlink;

        let dir = std::env::temp_dir().join(format!(
            "sn-xtask-stage2-core-inputs-sym-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        let manifest_dir = dir.join("wave4/selfhost");
        let math_dir = dir.join("stdlib/sn-base/src");
        fs::create_dir_all(&manifest_dir).map_err(|e| e.to_string())?;
        fs::create_dir_all(&math_dir).map_err(|e| e.to_string())?;
        let manifest = manifest_dir.join("sn.toml");
        let math_sn = math_dir.join("math.sn");
        fs::write(&manifest, b"").map_err(|e| e.to_string())?;
        fs::write(&math_sn, b"").map_err(|e| e.to_string())?;
        assert!(super::validate_stage2_core_inputs(&dir).is_ok());

        let target = dir.join("target.txt");
        fs::write(&target, b"").map_err(|e| e.to_string())?;
        fs::remove_file(&manifest).map_err(|e| e.to_string())?;
        symlink(&target, &manifest).map_err(|e| e.to_string())?;
        assert!(super::validate_stage2_core_inputs(&dir).is_err());

        fs::remove_file(&manifest).map_err(|e| e.to_string())?;
        fs::write(&manifest, b"").map_err(|e| e.to_string())?;
        fs::remove_file(&math_sn).map_err(|e| e.to_string())?;
        symlink(&target, &math_sn).map_err(|e| e.to_string())?;
        assert!(super::validate_stage2_core_inputs(&dir).is_err());

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }
}
