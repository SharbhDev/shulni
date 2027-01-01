//! Host-scale `wave4/selfhost` AST cap tables and multi-module `.sn` package bundling (`ADR-0009`).

use std::path::Path;

pub(crate) const HOST_STAGE2_LIB_SN: &str = "\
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

const COMPILER_PKG_MODULES: &[(&str, &str)] = &[
    ("math", "stdlib/sn-base/src/math.sn"),
    ("guide", "compiler/srx-sn/src/guide.sn"),
    ("stage0_entry", "compiler/srx-sn/src/stage0_entry.sn"),
    ("studio_wasm", "compiler/srx-sn/src/studio_wasm.sn"),
];
const COMPILER_PKG_ROOT: &str = "compiler/srx-sn/src/main.sn";

const TOOLS_SN_VERIFY_MODULES: &[(&str, &str)] = &[
    ("math", "stdlib/sn-base/src/math.sn"),
    ("domain", "tools/sn-verify/src/domain.sn"),
    ("analyzer", "tools/sn-verify/src/analyzer.sn"),
    ("falsify", "tools/sn-verify/src/falsify.sn"),
    ("smt2", "tools/sn-verify/src/smt2.sn"),
    ("report", "tools/sn-verify/src/report.sn"),
];
const TOOLS_SN_VERIFY_ROOT: &str = "tools/sn-verify/src/lib.sn";

const STDLIB_SN_BRIDGE_MODULES: &[(&str, &str)] = &[
    ("math", "stdlib/sn-base/src/math.sn"),
    ("slice", "stdlib/sn-base/src/slice.sn"),
    ("crypto", "stdlib/sn-base/src/crypto.sn"),
    ("inline_buf", "stdlib/sn-base/src/inline_buf.sn"),
    ("schema", "stdlib/sn-bridge/src/schema.sn"),
    ("codegen", "stdlib/sn-bridge/src/codegen.sn"),
    ("pqc_mtu", "stdlib/sn-bridge/src/pqc_mtu.sn"),
];
const STDLIB_SN_BRIDGE_ROOT: &str = "stdlib/sn-bridge/src/lib.sn";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SeedScale {
    Core,
    Host,
    Selfhost,
}

impl SeedScale {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Core => "core",
            Self::Host => "host",
            Self::Selfhost => "selfhost",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostScaledSources {
    pub lex: String,
    pub parse: String,
    pub check: String,
    pub emit: String,
}

type AstFieldSpec = (&'static str, &'static str, &'static str);
type AstGroupSpec = (&'static str, &'static [AstFieldSpec], usize, usize);

const HOST_AST_GROUPS: &[AstGroupSpec] = &[
    (
        "MOD_CAP",
        &[
            ("mod_name_st", "U32", "0"),
            ("mod_name_ln", "U32", "0"),
            ("mod_name_h", "U64", "0"),
        ],
        8,
        32,
    ),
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
        512,
    ),
    (
        "ENUM_CAP",
        &[
            ("en_name_st", "U32", "0"),
            ("en_name_ln", "U32", "0"),
            ("en_name_h", "U64", "0"),
            ("en_mod", "U32", "0"),
            ("en_is_pub", "Bool", "false"),
            ("en_v_st", "U32", "0"),
            ("en_v_cnt", "U32", "0"),
            ("en_is_tagged", "Bool", "false"),
            ("en_is_iface", "Bool", "false"),
        ],
        8,
        64,
    ),
    (
        "VARIANT_CAP",
        &[
            ("ev_name_st", "U32", "0"),
            ("ev_name_ln", "U32", "0"),
            ("ev_name_h", "U64", "0"),
            ("ev_has_payload", "Bool", "false"),
            ("ev_pty_ln", "U32", "0"),
            ("ev_pty_h", "U64", "0"),
            ("ev_pty_is_secret", "Bool", "false"),
        ],
        32,
        256,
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
            ("cn_ty", "U32", "0"),
        ],
        32,
        512,
    ),
    (
        "STRUCT_CAP",
        &[
            ("sd_name_st", "U32", "0"),
            ("sd_name_ln", "U32", "0"),
            ("sd_name_h", "U64", "0"),
            ("sd_mod", "U32", "0"),
            ("sd_is_pub", "Bool", "false"),
            ("sd_f_st", "U32", "0"),
            ("sd_f_cnt", "U32", "0"),
            ("sd_tp_ln", "U32", "0"),
            ("sd_tp_h", "U64", "0"),
            ("sd_cp_ln", "U32", "0"),
            ("sd_cp_h", "U64", "0"),
            ("sd_gen_ord", "U32", "0"),
        ],
        8,
        64,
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
        512,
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
        1024,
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
            ("fn_ret_err", "U32", "0"),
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
            ("fn_tp2_ln", "U32", "0"),
            ("fn_tp2_h", "U64", "0"),
            ("fn_tp2_bnd_ln", "U32", "0"),
            ("fn_tp2_bnd_h", "U64", "0"),
            ("fn_cp_ln", "U32", "0"),
            ("fn_cp_h", "U64", "0"),
            ("fn_gen_ord", "U32", "0"),
            ("fn_impl_if", "U32", "255"),
            ("fn_impl_ty_st", "U32", "0"),
            ("fn_impl_ty_ln", "U32", "0"),
            ("fn_impl_ty_h", "U64", "0"),
        ],
        32,
        512,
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
            ("p_err", "U32", "0"),
            ("p_arr_len", "U32", "0"),
            ("p_gty_st", "U32", "0"),
            ("p_gty_ln", "U32", "0"),
            ("p_gty_h", "U64", "0"),
            ("p_gn", "U32", "0"),
        ],
        64,
        2048,
    ),
    (
        "REQ_CAP",
        &[
            ("req_cond", "U32", "0"),
            ("req_else", "U32", "0"),
            ("req_has_else", "Bool", "false"),
            ("req_is_ensures", "Bool", "false"),
        ],
        32,
        256,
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
        512,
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
            ("st_err", "U32", "0"),
            ("st_arr_len", "U32", "0"),
            ("st_expr", "U32", "0"),
            ("st_expr2", "U32", "0"),
        ],
        256,
        32768,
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
        163840,
    ),
    ("CALL_ARG_CAP", &[("ca_expr", "U32", "0")], 256, 65536),
    (
        "TC_CAP",
        &[
            ("tc_ex", "U32", "0"),
            ("tc_ord", "U32", "0"),
            ("tc_ty_st", "U32", "0"),
            ("tc_ty_ln", "U32", "0"),
            ("tc_ty_h", "U64", "0"),
            ("tc_ty2_st", "U32", "0"),
            ("tc_ty2_ln", "U32", "0"),
            ("tc_ty2_h", "U64", "0"),
            ("tc_n", "U32", "0"),
            ("tc_gfi", "U32", "255"),
        ],
        32,
        256,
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
        128,
    ),
    (
        "GEN_FN_CAP",
        &[
            ("gf_fn", "U32", "0"),
            ("gf_ty_st", "U32", "0"),
            ("gf_ty_ln", "U32", "0"),
            ("gf_ty_h", "U64", "0"),
            ("gf_ty2_st", "U32", "0"),
            ("gf_ty2_ln", "U32", "0"),
            ("gf_ty2_h", "U64", "0"),
            ("gf_n", "U32", "0"),
        ],
        32,
        256,
    ),
];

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
    fields: &[AstFieldSpec],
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

/// Scales live `wave4/selfhost` sources deterministically to host compiler capacities
/// (`SRC_CAP=1048576`, `TOK_CAP=262144`, `OUT_CAP=3145728`).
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
        "pub const SRC_CAP: U32 = 1048576",
        "SRC_CAP",
    )?;
    replace_exact_once(
        &mut host_lex,
        "bytes: [U8; 4096]",
        "bytes: [U8; 1048576]",
        "SrcBuf.bytes",
    )?;
    replace_exact_once(
        &mut host_lex,
        "bytes: [0; 4096]",
        "bytes: [0; 1048576]",
        "src_new",
    )?;
    replace_exact_once(
        &mut host_lex,
        "pub const TOK_CAP: U32 = 1024",
        "pub const TOK_CAP: U32 = 262144",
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
            &format!("{name}: [{ty}; 262144]"),
            name,
        )?;
        replace_exact_once(
            &mut host_lex,
            &format!("{name}: [0; 1024]"),
            &format!("{name}: [0; 262144]"),
            name,
        )?;
    }

    let mut host_parse = parse_src.to_owned();
    for &(cap_name, fields, old_n, new_n) in HOST_AST_GROUPS {
        scale_ast_group(&mut host_parse, cap_name, fields, old_n, new_n)?;
    }
    for &(from, to, label) in &[
        (
            "let arr_elems: [U32; 256] = [0; 256]",
            "let arr_elems: [U32; 4096] = [0; 4096]",
            "arr_elems_decl",
        ),
        ("if ec >= 64 {", "if ec >= 1024 {", "arr_elems_ec_cap"),
        (
            "arr_elems[asp * 64 + ec]",
            "arr_elems[asp * 1024 + ec]",
            "arr_elems_ec_set",
        ),
        (
            "arr_elems[asp * 64 + ei]",
            "arr_elems[asp * 1024 + ei]",
            "arr_elems_ec_get",
        ),
        ("if acnt >= 64 {", "if acnt >= 1024 {", "arr_elems_acnt_cap"),
        (
            "arr_elems[aidx * 64 + acnt]",
            "arr_elems[aidx * 1024 + acnt]",
            "arr_elems_acnt_set",
        ),
        (
            "arr_elems[aidx * 64 + ei]",
            "arr_elems[aidx * 1024 + ei]",
            "arr_elems_acnt_get",
        ),
    ] {
        replace_exact_once(&mut host_parse, from, to, label)?;
    }

    let mut host_emit = emit_src.to_owned();
    replace_exact_once(
        &mut host_emit,
        "pub const OUT_CAP: U32 = 16384",
        "pub const OUT_CAP: U32 = 3145728",
        "OUT_CAP",
    )?;
    replace_exact_once(
        &mut host_emit,
        "bytes: [U8; 16384]",
        "bytes: [U8; 3145728]",
        "OutBuf.bytes",
    )?;
    replace_exact_once(
        &mut host_emit,
        "bytes: [0; 16384]",
        "bytes: [0; 3145728]",
        "out_new",
    )?;

    Ok(HostScaledSources {
        lex: host_lex,
        parse: host_parse,
        check: check_src.to_owned(),
        emit: host_emit,
    })
}

fn read_repo_sn_regular(repo_root: &Path, rel_path: &str) -> Result<String, String> {
    let path = repo_root.join(rel_path);
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        crate::compiler::reject_symlink_ancestors(parent)?;
    }
    if !crate::compiler::is_regular_non_symlink(&path) {
        return Err(format!(
            "Missing or non-regular Shulni source '{rel_path}' at '{}'.",
            path.display()
        ));
    }
    let bytes = crate::read_regular_bytes_capped(&path, crate::compiler::MAX_DDC_ARTIFACT_BYTES)
        .map_err(|e| format!("Failed reading '{}': {e}", path.display()))?;
    String::from_utf8(bytes).map_err(|e| format!("{rel_path} is not valid UTF-8: {e}"))
}

pub(crate) fn read_live_selfhost_sources(
    repo_root: &Path,
) -> Result<(String, String, String, String), String> {
    Ok((
        read_repo_sn_regular(repo_root, "wave4/selfhost/src/lex.sn")?,
        read_repo_sn_regular(repo_root, "wave4/selfhost/src/parse.sn")?,
        read_repo_sn_regular(repo_root, "wave4/selfhost/src/check.sn")?,
        read_repo_sn_regular(repo_root, "wave4/selfhost/src/emit.sn")?,
    ))
}

/// Returns `true` when all `compiler/srx-sn` module sources exist as regular non-symlink files.
pub(crate) fn can_bundle_compiler_pkg(repo_root: &Path) -> bool {
    let is_safe = |rel: &str| -> bool {
        let path = repo_root.join(rel);
        let parent_ok = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .is_none_or(|p| crate::compiler::reject_symlink_ancestors(p).is_ok());
        parent_ok && crate::compiler::is_regular_non_symlink(&path)
    };
    COMPILER_PKG_MODULES.iter().all(|(_, rel)| is_safe(rel)) && is_safe(COMPILER_PKG_ROOT)
}

fn bundle_package_modules(
    repo_root: &Path,
    modules: &[(&str, &str)],
    root_rel: &str,
) -> Result<String, String> {
    let mut combined = String::new();
    for &(mod_name, rel_path) in modules {
        let src = read_repo_sn_regular(repo_root, rel_path)?;
        combined.push_str(&format!("mod {mod_name} {{\n{src}\n}}\n\n"));
    }
    let root_src = read_repo_sn_regular(repo_root, root_rel)?;
    combined.push_str(&root_src);
    combined.push('\n');
    Ok(combined)
}

/// Bundles host-scaled 4-module `wave4/selfhost` sources into one `.sn` input file.
pub fn bundle_host_lpce_sources(scaled: &HostScaledSources) -> String {
    format!(
        "mod lex {{\n{}\n}}\nmod parse {{\n{}\n}}\nmod check {{\n{}\n}}\nmod emit {{\n{}\n}}\n",
        scaled.lex, scaled.parse, scaled.check, scaled.emit
    )
}

/// Bundles `compiler/srx-sn` and its `sn_base::math` dependency into one `.sn` input file
/// for standalone single-file `stage1_min` / `stage2b` compilation.
pub fn bundle_compiler_srx_sn_package(repo_root: &Path) -> Result<String, String> {
    bundle_package_modules(repo_root, COMPILER_PKG_MODULES, COMPILER_PKG_ROOT)
}

/// Bundles `tools/sn-verify` and its `sn_base::math` dependency into one `.sn` input file
/// for standalone single-file `stage2b` compilation.
pub fn bundle_tools_sn_verify_package(repo_root: &Path) -> Result<String, String> {
    bundle_package_modules(repo_root, TOOLS_SN_VERIFY_MODULES, TOOLS_SN_VERIFY_ROOT)
}

/// Bundles `stdlib/sn-bridge` and its `sn_base` dependencies into one `.sn` input file
/// for standalone single-file `stage2b` compilation.
pub fn bundle_stdlib_sn_bridge_package(repo_root: &Path) -> Result<String, String> {
    bundle_package_modules(repo_root, STDLIB_SN_BRIDGE_MODULES, STDLIB_SN_BRIDGE_ROOT)
}

#[cfg(test)]
mod tests {
    use super::{
        bundle_compiler_srx_sn_package, bundle_host_lpce_sources, bundle_stdlib_sn_bridge_package,
        bundle_tools_sn_verify_package, can_bundle_compiler_pkg, read_live_selfhost_sources,
        replace_exact_once, scale_wave4_selfhost_to_host,
    };
    use std::path::Path;

    #[test]
    fn replace_exact_once_rejects_missing_and_duplicate() {
        let mut s = "alpha beta".to_owned();
        assert!(replace_exact_once(&mut s, "gamma", "delta", "missing").is_err());
        let mut dup = "alpha alpha".to_owned();
        assert!(replace_exact_once(&mut dup, "alpha", "beta", "dup").is_err());
        assert!(replace_exact_once(&mut s, "alpha", "omega", "ok").is_ok());
        assert_eq!(s, "omega beta");
    }

    #[test]
    fn scale_wave4_selfhost_to_host_transforms_live_sources_cleanly() -> Result<(), String> {
        let repo_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let (lex, parse, check, emit) = read_live_selfhost_sources(&repo_root)?;
        let scaled = scale_wave4_selfhost_to_host(&lex, &parse, &check, &emit)?;
        assert!(scaled.lex.contains("pub const SRC_CAP: U32 = 1048576"));
        assert!(scaled.lex.contains("pub const TOK_CAP: U32 = 262144"));
        assert!(scaled.parse.contains("pub const INIT_CAP: U32 = 1024"));
        assert!(scaled.parse.contains("pub const FN_CAP: U32 = 512"));
        assert!(scaled.parse.contains("pub const EXPR_CAP: U32 = 163840"));
        assert!(scaled.parse.contains("pub const CALL_ARG_CAP: U32 = 65536"));
        assert!(
            scaled
                .parse
                .contains("let arr_elems: [U32; 4096] = [0; 4096]")
        );
        assert!(scaled.emit.contains("pub const OUT_CAP: U32 = 3145728"));
        assert_eq!(scaled.check, check);
        let lpce = bundle_host_lpce_sources(&scaled);
        for expected in ["mod lex {", "mod parse {", "mod check {", "mod emit {"] {
            assert!(lpce.contains(expected), "missing {expected}");
        }
        Ok(())
    }

    #[test]
    fn bundle_compiler_srx_sn_package_bundles_live_repo_modules() -> Result<(), String> {
        let repo_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        assert!(can_bundle_compiler_pkg(&repo_root));
        let bundled = bundle_compiler_srx_sn_package(&repo_root)?;
        for expected in [
            "mod math {",
            "mod guide {",
            "mod stage0_entry {",
            "mod studio_wasm {",
            "pub fn srx_sn_compiler_self_check",
        ] {
            assert!(bundled.contains(expected), "missing {expected}");
        }
        Ok(())
    }

    #[test]
    fn bundle_tools_sn_verify_package_bundles_live_repo_modules() -> Result<(), String> {
        let repo_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let bundled = bundle_tools_sn_verify_package(&repo_root)?;
        for expected in [
            "mod math {",
            "mod domain {",
            "mod analyzer {",
            "mod smt2 {",
            "pub fn verify_tools_sn_verify_self_check",
        ] {
            assert!(bundled.contains(expected), "missing {expected}");
        }
        Ok(())
    }

    #[test]
    fn bundle_stdlib_sn_bridge_package_bundles_live_repo_modules() -> Result<(), String> {
        let repo_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let bundled = bundle_stdlib_sn_bridge_package(&repo_root)?;
        for expected in [
            "mod math {",
            "mod schema {",
            "mod codegen {",
            "mod pqc_mtu {",
            "pub fn sn_bridge_parity_suite",
        ] {
            assert!(bundled.contains(expected), "missing {expected}");
        }
        Ok(())
    }
}
