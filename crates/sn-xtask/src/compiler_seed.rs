//! Single-file ISO `C11`/`C23` Stage 0 bootstrap seed generator and DDC verifier (`ADR-0009`).

use crate::cc_driver::{CcDriver, CcToolchain};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

const STAGE0_SEED_EXPORT_ROOT: &str = "stage2_compile";
const STAGE2_CORE_INCLUDE_LINE: &str = "#include \"stage2_core.h\"";

const HOST_STAGE2_LIB_SN: &str = "\
use check::check_module
use emit::OutBuf
use emit::emit_c11_buf
use lex::SrcBuf
use lex::TokBuf
use lex::lex_all
use parse::AstBuf
use parse::parse_module

pub fn stage2_compile(src: &SrcBuf, toks: &mut TokBuf, ast: &mut AstBuf, out: &mut OutBuf) -> U32 ! {} {
    let le = lex_all(src, toks)
    if le != 0 {
        return le
    }
    let pe = parse_module(toks, ast)
    if pe != 0 {
        return pe
    }
    let ce = check_module(ast)
    if ce != 0 {
        return ce
    }
    emit_c11_buf(src, ast, out)
}
";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SeedScale {
    Core,
    Host,
}

impl SeedScale {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Core => "core",
            Self::Host => "host",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SeedArtifact {
    pub scale: SeedScale,
    pub path: PathBuf,
    pub loc: usize,
    pub bytes: usize,
    pub sha256: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostScaledSources {
    pub lex: String,
    pub parse: String,
    pub check: String,
    pub emit: String,
}

fn replace_exact_once(src: &mut String, from: &str, to: &str, label: &str) -> Result<(), String> {
    let count = src.matches(from).count();
    if count != 1 {
        return Err(format!(
            "Expected exactly 1 match for host-scale '{label}' ('{from}'), found {count}."
        ));
    }
    *src = src.replacen(from, to, 1);
    Ok(())
}

fn scale_ast_group(
    src: &mut String,
    cap_name: &str,
    fields: &[(&str, &str, &str)],
    old_n: usize,
    new_n: usize,
) -> Result<(), String> {
    replace_exact_once(
        src,
        &format!("pub const {cap_name}: U32 = {old_n}"),
        &format!("pub const {cap_name}: U32 = {new_n}"),
        cap_name,
    )?;
    for &(name, ty, init) in fields {
        replace_exact_once(
            src,
            &format!("{name}: [{ty}; {old_n}]"),
            &format!("{name}: [{ty}; {new_n}]"),
            name,
        )?;
        replace_exact_once(
            src,
            &format!("{name}: [{init}; {old_n}]"),
            &format!("{name}: [{init}; {new_n}]"),
            name,
        )?;
    }
    Ok(())
}

type AstFieldSpec = (&'static str, &'static str, &'static str);
type AstGroupSpec = (&'static str, &'static [AstFieldSpec], usize, usize);

const HOST_AST_GROUPS: &[AstGroupSpec] = &[
    (
        "IMP_CAP",
        &[
            ("imp_from_mod", "U32", "0"),
            ("imp_mod_ln", "U32", "0"),
            ("imp_mod_h", "U64", "0"),
            ("imp_item_ln", "U32", "0"),
            ("imp_item_h", "U64", "0"),
            ("imp_alias_ln", "U32", "0"),
            ("imp_alias_h", "U64", "0"),
            ("imp_is_pub", "Bool", "false"),
        ],
        32,
        320,
    ),
    (
        "CONST_CAP",
        &[
            ("cn_name_st", "U32", "0"),
            ("cn_name_ln", "U32", "0"),
            ("cn_name_h", "U64", "0"),
            ("cn_mod", "U32", "0"),
            ("cn_is_pub", "Bool", "false"),
            ("cn_is_secret", "Bool", "false"),
            ("cn_val", "U64", "0"),
            ("cn_signed", "U32", "0"),
        ],
        32,
        256,
    ),
    (
        "FIELD_CAP",
        &[
            ("sf_name_st", "U32", "0"),
            ("sf_name_ln", "U32", "0"),
            ("sf_name_h", "U64", "0"),
            ("sf_ty_ln", "U32", "0"),
            ("sf_ty_h", "U64", "0"),
            ("sf_arr_len", "U32", "0"),
            ("sf_is_secret", "Bool", "false"),
        ],
        32,
        256,
    ),
    (
        "INIT_CAP",
        &[
            ("si_name_st", "U32", "0"),
            ("si_name_ln", "U32", "0"),
            ("si_name_h", "U64", "0"),
            ("si_expr", "U32", "0"),
        ],
        64,
        256,
    ),
    (
        "FN_CAP",
        &[
            ("fn_name_st", "U32", "0"),
            ("fn_name_ln", "U32", "0"),
            ("fn_name_h", "U64", "0"),
            ("fn_mod", "U32", "0"),
            ("fn_is_pub", "Bool", "false"),
            ("fn_is_no_trap", "Bool", "false"),
            ("fn_is_extern", "Bool", "false"),
            ("fn_is_trusted_extern", "Bool", "false"),
            ("fn_is_crypto_leaf", "Bool", "false"),
            ("fn_is_allow_secret", "Bool", "false"),
            ("fn_has_ret", "Bool", "false"),
            ("fn_ret_is_unit", "Bool", "false"),
            ("fn_ret_ty_st", "U32", "0"),
            ("fn_ret_ty_ln", "U32", "0"),
            ("fn_ret_ty_h", "U64", "0"),
            ("fn_ret_wrap", "U32", "0"),
            ("fn_has_eff", "Bool", "false"),
            ("fn_eff_mask", "U32", "0"),
            ("fn_p_st", "U32", "0"),
            ("fn_p_cnt", "U32", "0"),
            ("fn_req_st", "U32", "0"),
            ("fn_req_cnt", "U32", "0"),
            ("fn_s_st", "U32", "0"),
            ("fn_s_cnt", "U32", "0"),
            ("fn_tp_ln", "U32", "0"),
            ("fn_tp_h", "U64", "0"),
            ("fn_tp_bnd_ln", "U32", "0"),
            ("fn_tp_bnd_h", "U64", "0"),
            ("fn_cp_ln", "U32", "0"),
            ("fn_cp_h", "U64", "0"),
            ("fn_gen_ord", "U32", "0"),
            ("fn_impl_if", "U32", "255"),
            ("fn_impl_ty_st", "U32", "0"),
            ("fn_impl_ty_ln", "U32", "0"),
            ("fn_impl_ty_h", "U64", "0"),
        ],
        32,
        256,
    ),
    (
        "PARAM_CAP",
        &[
            ("p_name_st", "U32", "0"),
            ("p_name_ln", "U32", "0"),
            ("p_name_h", "U64", "0"),
            ("p_ty_st", "U32", "0"),
            ("p_ty_ln", "U32", "0"),
            ("p_ty_h", "U64", "0"),
            ("p_ref_kind", "U32", "0"),
            ("p_wrap", "U32", "0"),
            ("p_arr_len", "U32", "0"),
            ("p_gty_st", "U32", "0"),
            ("p_gty_ln", "U32", "0"),
            ("p_gty_h", "U64", "0"),
            ("p_gn", "U32", "0"),
        ],
        64,
        768,
    ),
    (
        "MATCH_ARM_CAP",
        &[
            ("ma_pat_kind", "U32", "0"),
            ("ma_pat_val", "U64", "0"),
            ("ma_en_st", "U32", "0"),
            ("ma_en_ln", "U32", "0"),
            ("ma_en_h", "U64", "0"),
            ("ma_va_st", "U32", "0"),
            ("ma_va_ln", "U32", "0"),
            ("ma_bind_st", "U32", "0"),
            ("ma_bind_ln", "U32", "0"),
            ("ma_bind_h", "U64", "0"),
            ("ma_expr", "U32", "0"),
        ],
        32,
        64,
    ),
    (
        "STMT_CAP",
        &[
            ("st_kind", "U32", "0"),
            ("st_name_st", "U32", "0"),
            ("st_name_ln", "U32", "0"),
            ("st_name_h", "U64", "0"),
            ("st_ty_st", "U32", "0"),
            ("st_ty_ln", "U32", "0"),
            ("st_ty_h", "U64", "0"),
            ("st_wrap", "U32", "0"),
            ("st_arr_len", "U32", "0"),
            ("st_expr", "U32", "0"),
            ("st_expr2", "U32", "0"),
        ],
        256,
        12288,
    ),
    (
        "EXPR_CAP",
        &[
            ("ex_kind", "U32", "0"),
            ("ex_op", "U32", "0"),
            ("ex_lhs", "U32", "0"),
            ("ex_rhs", "U32", "0"),
            ("ex_name_st", "U32", "0"),
            ("ex_name_ln", "U32", "0"),
            ("ex_name_h", "U64", "0"),
            ("ex_val", "U64", "0"),
            ("ex_argc", "U32", "0"),
        ],
        512,
        49152,
    ),
    ("CALL_ARG_CAP", &[("ca_expr", "U32", "0")], 256, 12288),
    (
        "TC_CAP",
        &[
            ("tc_ex", "U32", "0"),
            ("tc_ord", "U32", "0"),
            ("tc_ty_st", "U32", "0"),
            ("tc_ty_ln", "U32", "0"),
            ("tc_ty_h", "U64", "0"),
            ("tc_n", "U32", "0"),
            ("tc_gfi", "U32", "255"),
        ],
        32,
        128,
    ),
    (
        "GEN_STRUCT_CAP",
        &[
            ("gs_sd", "U32", "0"),
            ("gs_ty_st", "U32", "0"),
            ("gs_ty_ln", "U32", "0"),
            ("gs_ty_h", "U64", "0"),
            ("gs_n", "U32", "0"),
        ],
        16,
        64,
    ),
    (
        "GEN_FN_CAP",
        &[
            ("gf_fn", "U32", "0"),
            ("gf_ty_st", "U32", "0"),
            ("gf_ty_ln", "U32", "0"),
            ("gf_ty_h", "U64", "0"),
            ("gf_n", "U32", "0"),
        ],
        32,
        128,
    ),
];

/// Scales live `wave4/selfhost` sources deterministically to host compiler capacities
/// (`SRC_CAP=589824`, `TOK_CAP=98304`, `OUT_CAP=1048576`).
pub fn scale_wave4_selfhost_to_host(
    lex_src: &str,
    parse_src: &str,
    check_src: &str,
    emit_src: &str,
) -> Result<HostScaledSources, String> {
    let mut host_lex = lex_src.to_owned();
    replace_exact_once(
        &mut host_lex,
        "pub const SRC_CAP: U32 = 4096",
        "pub const SRC_CAP: U32 = 589824",
        "SRC_CAP",
    )?;
    replace_exact_once(
        &mut host_lex,
        "bytes: [U8; 4096]",
        "bytes: [U8; 589824]",
        "SrcBuf.bytes",
    )?;
    replace_exact_once(
        &mut host_lex,
        "bytes: [0; 4096]",
        "bytes: [0; 589824]",
        "src_new",
    )?;
    replace_exact_once(
        &mut host_lex,
        "pub const TOK_CAP: U32 = 1024",
        "pub const TOK_CAP: U32 = 98304",
        "TOK_CAP",
    )?;
    for &(name, ty) in &[
        ("kinds", "U32"),
        ("starts", "U32"),
        ("lens", "U32"),
        ("hashes", "U64"),
        ("vals", "U64"),
    ] {
        replace_exact_once(
            &mut host_lex,
            &format!("{name}: [{ty}; 1024]"),
            &format!("{name}: [{ty}; 98304]"),
            name,
        )?;
        replace_exact_once(
            &mut host_lex,
            &format!("{name}: [0; 1024]"),
            &format!("{name}: [0; 98304]"),
            name,
        )?;
    }

    let mut host_parse = parse_src.to_owned();
    for &(cap_name, fields, old_n, new_n) in HOST_AST_GROUPS {
        scale_ast_group(&mut host_parse, cap_name, fields, old_n, new_n)?;
    }

    let mut host_emit = emit_src.to_owned();
    replace_exact_once(
        &mut host_emit,
        "pub const OUT_CAP: U32 = 16384",
        "pub const OUT_CAP: U32 = 1048576",
        "OUT_CAP",
    )?;
    replace_exact_once(
        &mut host_emit,
        "bytes: [U8; 16384]",
        "bytes: [U8; 1048576]",
        "OutBuf.bytes",
    )?;
    replace_exact_once(
        &mut host_emit,
        "bytes: [0; 16384]",
        "bytes: [0; 1048576]",
        "out_new",
    )?;

    Ok(HostScaledSources {
        lex: host_lex,
        parse: host_parse,
        check: check_src.to_owned(),
        emit: host_emit,
    })
}

fn read_live_selfhost_sources(
    repo_root: &Path,
) -> Result<(String, String, String, String), String> {
    let src_dir = repo_root.join("wave4/selfhost/src");
    crate::compiler::reject_symlink_ancestors(&src_dir)?;
    let read_mod = |name: &str| -> Result<String, String> {
        let path = src_dir.join(name);
        if !crate::compiler::is_regular_non_symlink(&path) {
            return Err(format!(
                "Missing or non-regular selfhost source '{}'.",
                path.display()
            ));
        }
        let bytes =
            crate::read_regular_bytes_capped(&path, crate::compiler::MAX_DDC_ARTIFACT_BYTES)
                .map_err(|e| format!("Failed reading '{}': {e}", path.display()))?;
        String::from_utf8(bytes).map_err(|e| format!("{name} is not valid UTF-8: {e}"))
    };
    Ok((
        read_mod("lex.sn")?,
        read_mod("parse.sn")?,
        read_mod("check.sn")?,
        read_mod("emit.sn")?,
    ))
}

/// Returns the standalone strict ISO `C11 ∩ C23` CLI driver appended to `stage0_min.c`.
pub fn stage0_cli_driver_c_source() -> &'static str {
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
        "        puts(\"shulni stage0_min (ADR-0009)\");\n",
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
        "        if ((size_t)src->len >= sizeof(src->bytes.data)) {\n",
        "            fclose(fin); free(src); free(toks); free(ast); free(out);\n",
        "            return 6;\n",
        "        }\n",
        "        src->bytes.data[src->len] = (uint8_t)ch;\n",
        "        src->len += 1u;\n",
        "    }\n",
        "    fclose(fin);\n",
        "    if (src->len == 0u) {\n",
        "        free(src); free(toks); free(ast); free(out);\n",
        "        return 6;\n",
        "    }\n",
        "    rc = sn_stage2_compile(src, toks, ast, out);\n",
        "    if (rc != 0u || out->overflow || out->len == 0u) {\n",
        "        free(src); free(toks); free(ast); free(out);\n",
        "        return 7;\n",
        "    }\n",
        "    fout = fopen(argv[4], \"wb\");\n",
        "    if (!fout) {\n",
        "        free(src); free(toks); free(ast); free(out);\n",
        "        return 8;\n",
        "    }\n",
        "    if (fwrite(out->bytes.data, 1u, (size_t)out->len, fout) != (size_t)out->len) {\n",
        "        fclose(fout); free(src); free(toks); free(ast); free(out);\n",
        "        return 9;\n",
        "    }\n",
        "    fclose(fout);\n",
        "    free(src); free(toks); free(ast); free(out);\n",
        "    return 0;\n",
        "}\n",
    )
}

/// Inlines `stage2_core.h` once into `stage2_core.c` and appends the standalone CLI driver.
pub fn assemble_stage0_seed_c(header_h: &str, body_c: &str) -> Result<String, String> {
    let mut include_count = 0usize;
    let mut filtered_body = String::with_capacity(body_c.len());
    for line in body_c.lines() {
        if line.trim() == STAGE2_CORE_INCLUDE_LINE {
            include_count += 1;
            continue;
        }
        filtered_body.push_str(line);
        filtered_body.push('\n');
    }
    if include_count != 1 {
        return Err(format!(
            "Expected exactly 1 '{STAGE2_CORE_INCLUDE_LINE}' line in stage2_core.c, found {include_count}."
        ));
    }

    let driver = stage0_cli_driver_c_source();
    let mut out = String::with_capacity(header_h.len() + filtered_body.len() + driver.len() + 192);
    out.push_str(
        "/* Shulni Stage 0 single-file bootstrap seed (ISO C11/C23, ADR-0009). Do not edit. */\n",
    );
    out.push_str("#define _CRT_SECURE_NO_WARNINGS 1\n");
    out.push_str(header_h);
    if !header_h.ends_with('\n') {
        out.push('\n');
    }
    out.push_str(&filtered_body);
    out.push('\n');
    out.push_str(driver);
    Ok(out)
}

fn temp_stage_dir() -> PathBuf {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    std::env::temp_dir().join(format!(
        "sn-xtask-stage0-seed-{}-{}",
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    ))
}

pub(crate) fn emit_seed_with_bin(
    repo_root: &Path,
    srx_sn: &Path,
    out_path: &Path,
    scale: SeedScale,
) -> Result<SeedArtifact, String> {
    let out_abs = if out_path.is_absolute() {
        out_path.to_path_buf()
    } else {
        repo_root.join(out_path)
    };
    if let Some(parent) = out_abs.parent().filter(|p| !p.as_os_str().is_empty()) {
        crate::compiler::reject_symlink_ancestors(parent)?;
    }
    crate::compiler::reject_symlink_output_target(&out_abs)?;

    let (manifest, _) = crate::compiler_ddc::validate_stage2_core_inputs(repo_root)?;
    if let Some(parent) = out_abs.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Failed creating '{}': {e}", parent.display()))?;
    }

    let stage_dir = temp_stage_dir();
    let emit_out = stage_dir.join("out");
    let stage_abi = emit_out.join("abi");
    let emit_res = (|| -> Result<String, String> {
        crate::compiler::reject_symlink_ancestors(&stage_abi)?;
        fs::create_dir_all(&stage_abi)
            .map_err(|e| format!("Failed creating '{}': {e}", stage_abi.display()))?;

        let core_c = emit_out.join("stage2_core.c");
        let core_h = stage_abi.join("stage2_core.h");
        crate::compiler::reject_symlink_output_target(&core_c)?;
        crate::compiler::reject_symlink_output_target(&core_h)?;

        match scale {
            SeedScale::Core => {
                crate::compiler::run_checked_cmd(
                    Command::new(srx_sn)
                        .args([
                            "pkg-emit-c11",
                            "--profile",
                            "host",
                            "--trap-sink",
                            "inline",
                            "--locked",
                            "--export-roots",
                            STAGE0_SEED_EXPORT_ROOT,
                            "--out-dir",
                        ])
                        .arg(&emit_out)
                        .arg("--abi-dir")
                        .arg(&stage_abi)
                        .arg(&manifest),
                    "srx-sn pkg-emit-c11 stage0_min core seed",
                )?;
            }
            SeedScale::Host => {
                crate::compiler::run_checked_cmd(
                    Command::new(srx_sn)
                        .args(["pkg-check", "--profile", "host", "--locked"])
                        .arg(&manifest),
                    "srx-sn pkg-check wave4/selfhost",
                )?;
                let (lex_src, parse_src, check_src, emit_src) =
                    read_live_selfhost_sources(repo_root)?;
                let scaled =
                    scale_wave4_selfhost_to_host(&lex_src, &parse_src, &check_src, &emit_src)?;
                let pkg_dir = stage_dir.join("pkg");
                let pkg_src_dir = pkg_dir.join("src");
                fs::create_dir_all(&pkg_src_dir)
                    .map_err(|e| format!("Failed creating '{}': {e}", pkg_src_dir.display()))?;
                let host_manifest = pkg_dir.join("sn.toml");
                crate::bench::write_atomic_nofollow(
                    &host_manifest,
                    b"[package]\nname = \"stage2_core\"\nversion = \"0.4.0\"\nentry = \"src/lib.sn\"\n\n[dependencies]\n",
                )?;
                crate::bench::write_atomic_nofollow(
                    &pkg_src_dir.join("lex.sn"),
                    scaled.lex.as_bytes(),
                )?;
                crate::bench::write_atomic_nofollow(
                    &pkg_src_dir.join("parse.sn"),
                    scaled.parse.as_bytes(),
                )?;
                crate::bench::write_atomic_nofollow(
                    &pkg_src_dir.join("check.sn"),
                    scaled.check.as_bytes(),
                )?;
                crate::bench::write_atomic_nofollow(
                    &pkg_src_dir.join("emit.sn"),
                    scaled.emit.as_bytes(),
                )?;
                crate::bench::write_atomic_nofollow(
                    &pkg_src_dir.join("lib.sn"),
                    HOST_STAGE2_LIB_SN.as_bytes(),
                )?;
                crate::compiler::run_checked_cmd(
                    Command::new(srx_sn)
                        .args([
                            "pkg-emit-c11",
                            "--profile",
                            "host",
                            "--trap-sink",
                            "inline",
                            "--export-roots",
                            STAGE0_SEED_EXPORT_ROOT,
                            "--out-dir",
                        ])
                        .arg(&emit_out)
                        .arg("--abi-dir")
                        .arg(&stage_abi)
                        .arg(&host_manifest),
                    "srx-sn pkg-emit-c11 stage0_min host seed",
                )?;
            }
        }

        let h_bytes =
            crate::read_regular_bytes_capped(&core_h, crate::compiler::MAX_DDC_ARTIFACT_BYTES)
                .map_err(|e| format!("Failed reading '{}': {e}", core_h.display()))?;
        let c_bytes =
            crate::read_regular_bytes_capped(&core_c, crate::compiler::MAX_DDC_ARTIFACT_BYTES)
                .map_err(|e| format!("Failed reading '{}': {e}", core_c.display()))?;
        let h_text = String::from_utf8(h_bytes)
            .map_err(|e| format!("stage2_core.h is not valid UTF-8: {e}"))?;
        let c_text = String::from_utf8(c_bytes)
            .map_err(|e| format!("stage2_core.c is not valid UTF-8: {e}"))?;
        assemble_stage0_seed_c(&h_text, &c_text)
    })();
    let _ = fs::remove_dir_all(&stage_dir);

    let seed_c = emit_res?;
    crate::bench::write_atomic_nofollow(&out_abs, seed_c.as_bytes())?;
    let loc = seed_c.lines().count();
    let bytes = seed_c.len();
    let sha256 = crate::sha256::sha256_hex(seed_c.as_bytes());
    Ok(SeedArtifact {
        scale,
        path: out_abs,
        loc,
        bytes,
        sha256,
    })
}

/// Emits a standalone single-file `stage0_min.c` bootstrap seed using `srx-sn`.
pub fn run_emit_seed(repo_root: &Path, out_path: &Path, scale: SeedScale) -> Result<(), String> {
    let srx_sn = crate::verify::resolve_srx_sn_for_probe(repo_root)?;
    let artifact = emit_seed_with_bin(repo_root, &srx_sn, out_path, scale)?;
    println!("seed_scale={}", artifact.scale.as_str());
    println!("seed_path={}", artifact.path.display());
    println!("seed_loc={}", artifact.loc);
    println!("seed_bytes={}", artifact.bytes);
    println!("seed_sha256={}", artifact.sha256);
    println!("status=PASS");
    Ok(())
}

/// Compiles the host-scale single-file `stage0_min.c` seed standalone (zero `-I` flags) on both
/// toolchains and asserts SHA-256 parity on `stdlib/sn-base/src/math.sn` and the full 4-module
/// `wave4/selfhost` compiler bundle (`lex + parse + check + emit`).
pub(crate) fn verify_single_file_seed_ddc(
    repo_root: &Path,
    srx_sn: &Path,
    tc_a: &CcToolchain,
    tc_b: &CcToolchain,
    out_abs: &Path,
    expected_math_sha256: &str,
) -> Result<(SeedArtifact, String), String> {
    let (_, math_sn) = crate::compiler_ddc::validate_stage2_core_inputs(repo_root)?;
    let seed_dir = out_abs.join("single_file_seed");
    crate::compiler::reject_symlink_ancestors(&seed_dir)?;
    fs::create_dir_all(&seed_dir)
        .map_err(|e| format!("Failed creating '{}': {e}", seed_dir.display()))?;

    let seed_c = seed_dir.join("stage0_min.c");
    let artifact = emit_seed_with_bin(repo_root, srx_sn, &seed_c, SeedScale::Host)?;

    let opt_for = |tc: &CcToolchain| -> &'static str {
        if tc.driver == CcDriver::GnuClang {
            "-O1"
        } else {
            "/O2"
        }
    };
    let bin_a = seed_dir.join(crate::compiler::exe_name("stage1_min_a"));
    let bin_b = seed_dir.join(crate::compiler::exe_name("stage1_min_b"));
    crate::compiler::compile_standalone_with_tc(
        tc_a,
        &artifact.path,
        &bin_a,
        opt_for(tc_a),
        "compile single-file host stage0_min.c (cc_a)",
    )?;
    crate::compiler::compile_standalone_with_tc(
        tc_b,
        &artifact.path,
        &bin_b,
        opt_for(tc_b),
        "compile single-file host stage0_min.c (cc_b)",
    )?;
    crate::compiler::run_checked_cmd(
        Command::new(&bin_a).arg("--version"),
        "stage1_min_a --version",
    )?;
    crate::compiler::run_checked_cmd(
        Command::new(&bin_b).arg("--version"),
        "stage1_min_b --version",
    )?;

    let math_a_c = seed_dir.join("math_a.c");
    let math_b_c = seed_dir.join("math_b.c");
    crate::compiler::reject_symlink_output_target(&math_a_c)?;
    crate::compiler::reject_symlink_output_target(&math_b_c)?;
    crate::compiler::run_checked_cmd(
        Command::new(&bin_a)
            .arg("emit-c11")
            .arg(&math_sn)
            .arg("-o")
            .arg(&math_a_c),
        "stage1_min_a emit-c11 math.sn",
    )?;
    crate::compiler::run_checked_cmd(
        Command::new(&bin_b)
            .arg("emit-c11")
            .arg(&math_sn)
            .arg("-o")
            .arg(&math_b_c),
        "stage1_min_b emit-c11 math.sn",
    )?;

    let bytes_a =
        crate::read_regular_bytes_capped(&math_a_c, crate::compiler::MAX_DDC_ARTIFACT_BYTES)
            .map_err(|e| format!("Failed reading '{}': {e}", math_a_c.display()))?;
    let bytes_b =
        crate::read_regular_bytes_capped(&math_b_c, crate::compiler::MAX_DDC_ARTIFACT_BYTES)
            .map_err(|e| format!("Failed reading '{}': {e}", math_b_c.display()))?;
    let hash_a = crate::sha256::sha256_hex(&bytes_a);
    let hash_b = crate::sha256::sha256_hex(&bytes_b);
    if hash_a != hash_b || hash_a != expected_math_sha256 {
        return Err(format!(
            "Single-file host stage0_min.c DDC mismatch on math.sn: cc_a={hash_a} cc_b={hash_b} expected={expected_math_sha256}"
        ));
    }

    let (lex_src, parse_src, check_src, emit_src) = read_live_selfhost_sources(repo_root)?;
    let lpce_src = format!(
        "mod lex {{\n{lex_src}\n}}\nmod parse {{\n{parse_src}\n}}\nmod check {{\n{check_src}\n}}\nmod emit {{\n{emit_src}\n}}\n"
    );
    let lpce_in = seed_dir.join("lpce_modules.sn");
    let lpce_a_c = seed_dir.join("lpce_a.c");
    let lpce_b_c = seed_dir.join("lpce_b.c");
    crate::compiler::reject_symlink_output_target(&lpce_in)?;
    crate::compiler::reject_symlink_output_target(&lpce_a_c)?;
    crate::compiler::reject_symlink_output_target(&lpce_b_c)?;
    crate::bench::write_atomic_nofollow(&lpce_in, lpce_src.as_bytes())?;
    crate::compiler::run_checked_cmd(
        Command::new(&bin_a)
            .arg("emit-c11")
            .arg(&lpce_in)
            .arg("-o")
            .arg(&lpce_a_c),
        "stage1_min_a emit-c11 lpce_modules.sn",
    )?;
    crate::compiler::run_checked_cmd(
        Command::new(&bin_b)
            .arg("emit-c11")
            .arg(&lpce_in)
            .arg("-o")
            .arg(&lpce_b_c),
        "stage1_min_b emit-c11 lpce_modules.sn",
    )?;

    let lpce_bytes_a =
        crate::read_regular_bytes_capped(&lpce_a_c, crate::compiler::MAX_DDC_ARTIFACT_BYTES)
            .map_err(|e| format!("Failed reading '{}': {e}", lpce_a_c.display()))?;
    let lpce_bytes_b =
        crate::read_regular_bytes_capped(&lpce_b_c, crate::compiler::MAX_DDC_ARTIFACT_BYTES)
            .map_err(|e| format!("Failed reading '{}': {e}", lpce_b_c.display()))?;
    if lpce_bytes_a.is_empty() || lpce_bytes_b.is_empty() {
        return Err("Single-file host stage0_min.c emitted empty lpce_modules.c.".to_owned());
    }
    let lpce_hash_a = crate::sha256::sha256_hex(&lpce_bytes_a);
    let lpce_hash_b = crate::sha256::sha256_hex(&lpce_bytes_b);
    if lpce_hash_a != lpce_hash_b {
        return Err(format!(
            "Single-file host stage0_min.c DDC mismatch on lpce_modules.sn: cc_a={lpce_hash_a} cc_b={lpce_hash_b}"
        ));
    }
    Ok((artifact, lpce_hash_a))
}

#[cfg(test)]
mod tests {
    use super::assemble_stage0_seed_c;

    #[test]
    fn assemble_stage0_seed_c_inlines_header_once_and_rejects_bad_include() -> Result<(), String> {
        let header = "#ifndef H\n#define H\n#include <stdint.h>\n#endif";
        let body = "#include \"stage2_core.h\"\nint helper(void) { return 0; }\n";
        let out = assemble_stage0_seed_c(header, body)?;
        assert!(!out.contains("#include \"stage2_core.h\""));
        assert_eq!(out.matches("#ifndef H").count(), 1);
        assert!(out.contains("int helper(void) { return 0; }"));
        assert!(out.contains("int main(int argc, char **argv)"));

        let missing = "int helper(void) { return 0; }\n";
        assert!(assemble_stage0_seed_c(header, missing).is_err());

        let dup = "#include \"stage2_core.h\"\n#include \"stage2_core.h\"\n";
        assert!(assemble_stage0_seed_c(header, dup).is_err());
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn emit_seed_rejects_symlink_output_target() -> Result<(), String> {
        use std::fs;
        use std::os::unix::fs::symlink;
        use std::path::Path;
        use std::sync::atomic::{AtomicU64, Ordering};

        static SEQ: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "sn-xtask-seed-sym-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let target = dir.join("real.c");
        let link = dir.join("stage0_min.c");
        fs::write(&target, b"").map_err(|e| e.to_string())?;
        symlink(&target, &link).map_err(|e| e.to_string())?;

        assert!(
            super::emit_seed_with_bin(
                &dir,
                Path::new("/nonexistent/srx-sn"),
                &link,
                super::SeedScale::Core
            )
            .is_err()
        );
        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn replace_exact_once_rejects_missing_and_duplicate() {
        let mut s = "alpha beta".to_owned();
        assert!(super::replace_exact_once(&mut s, "gamma", "delta", "missing").is_err());
        let mut dup = "alpha alpha".to_owned();
        assert!(super::replace_exact_once(&mut dup, "alpha", "beta", "dup").is_err());
        assert!(super::replace_exact_once(&mut s, "alpha", "omega", "ok").is_ok());
        assert_eq!(s, "omega beta");
    }

    #[test]
    fn scale_wave4_selfhost_to_host_transforms_live_sources_cleanly() -> Result<(), String> {
        use std::path::Path;
        let repo_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let (lex, parse, check, emit) = super::read_live_selfhost_sources(&repo_root)?;
        let scaled = super::scale_wave4_selfhost_to_host(&lex, &parse, &check, &emit)?;
        assert!(scaled.lex.contains("pub const SRC_CAP: U32 = 589824"));
        assert!(scaled.lex.contains("pub const TOK_CAP: U32 = 98304"));
        assert!(scaled.parse.contains("pub const FN_CAP: U32 = 256"));
        assert!(scaled.parse.contains("pub const EXPR_CAP: U32 = 49152"));
        assert!(scaled.emit.contains("pub const OUT_CAP: U32 = 1048576"));
        assert_eq!(scaled.check, check);
        Ok(())
    }
}
