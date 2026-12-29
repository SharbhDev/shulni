//! Full 5-module `wave4/selfhost` (`stage2_core`) dual-CC DDC helper (`ADR-0009`).

use crate::cc_driver::CcToolchain;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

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
    crate::compiler::reject_symlink_ancestors(&core_abi)?;
    fs::create_dir_all(&core_abi)
        .map_err(|e| format!("Failed creating '{}': {e}", core_abi.display()))?;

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
    crate::bench::write_atomic_nofollow(&driver_c, stage2_core_driver_c_source().as_bytes())?;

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

#[cfg(test)]
mod tests {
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
