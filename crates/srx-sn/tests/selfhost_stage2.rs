//! Real pure-Shulni Stage 2 self-hosting compiler pipeline verification (`SN-DEF-008` progress).
//!
//! Compiles `wave4/selfhost` (pure `.sn` lex -> iterative parse -> effect/recursion check ->
//! iterative ISO C11 emitter) through BOTH `Backend Tier 1` (strict ISO C11 + UBSan) and
//! `Backend Tier 2` (`wasm32` / `WASI 0.3`), asserts identical `(code, out_len, m61_digest)`
//! across all 66 samples, compiles & executes the
//! emitted ISO C11 output under strict `-std=c11 -pedantic-errors -Wall -Wextra -Werror`, and
//! self-compiles verbatim `lex.sn` core functions, 68/68 (100%) repository `.sn` files (including
//! 64 self-compiled and executed files: 100% of all 5 stdlib crates — `stdlib/sn-base/src/*.sn` (7/7),
//! `stdlib/sn-sys/src/*.sn` (5/5), `stdlib/sn-bridge/src/*.sn` (4/4),
//! `stdlib/sharbh-core/src/*.sn` (8/8), `stdlib/prangri-core/src/*.sn` (11/11) — plus
//! `tools/sn-verify/src/*.sn` (6/6), `compiler/srx-sn/src/*.sn` (4/4), `tools/sn-cli/src/main.sn` (1/1),
//! `probes/` and `wave1/`/`wave3/` (6/6), `wave4/stage2/*.sn` (5/5), `learn/katas/*/solution/main.sn` (3/3),
//! and the 4 compiler modules `wave4/selfhost/src/{lex,parse,check,emit}.sn`; 3/3
//! `learn/katas/*/starter/main.sn` deterministically rejected with exact `ERR_*` codes; and
//! `wave4/selfhost/src/lib.sn` verified via Tier 1 C11+UBSan & Tier 2 WASM parity), plus the full
//! 4-module `lex.sn + parse.sn + check.sn + emit.sn` compiler with deterministic SHA-256,
//! byte-exact Stage 1 vs Stage 2 `emit_c11_buf` parity, a `Stage 2a -> Stage 2b == Stage 2c`
//! bootstrap fixed point, and a repo-wide `.sn` coverage completeness guard.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

#[path = "sanitizer/profile.rs"]
mod sanitizer;

fn collect_repo_sn_files_inner(
    root: &Path,
    dir: &Path,
    out: &mut BTreeSet<String>,
) -> Result<(), String> {
    let entries = fs::read_dir(dir).map_err(|e| format!("read_dir {}: {e}", dir.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("dir entry in {}: {e}", dir.display()))?;
        let path = entry.path();
        let ft = entry
            .file_type()
            .map_err(|e| format!("file_type {}: {e}", path.display()))?;
        if ft.is_dir() {
            let name = entry.file_name();
            if name == ".git" || name == "target" || name == ".srx" {
                continue;
            }
            collect_repo_sn_files_inner(root, &path, out)?;
        } else if ft.is_file() && path.extension().and_then(|s| s.to_str()) == Some("sn") {
            let rel = path
                .strip_prefix(root)
                .map_err(|e| format!("strip_prefix {}: {e}", path.display()))?;
            out.insert(rel.to_string_lossy().replace('\\', "/"));
        }
    }
    Ok(())
}

fn collect_repo_sn_files(root: &Path) -> Result<BTreeSet<String>, String> {
    let mut out = BTreeSet::new();
    collect_repo_sn_files_inner(root, root, &mut out)?;
    Ok(out)
}

fn temp_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!(
        "srx-sn-selfhost-{label}-{}-{nanos}",
        std::process::id()
    ));
    let _ = fs::create_dir_all(&dir);
    dir
}

fn detect_c11_cc() -> Option<(String, bool)> {
    let tc = srx_sn::cc_driver::CcToolchain::detect().ok().flatten()?;
    Some((tc.bin, tc.driver == srx_sn::cc_driver::CcDriver::MsvcCl))
}

fn receipt_compiler_token(cc: &str, is_msvc: bool) -> String {
    if is_msvc {
        return "msvc".to_owned();
    }
    let name = std::path::Path::new(cc)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(cc);
    let stem = name
        .strip_suffix(".exe")
        .or_else(|| name.strip_suffix(".EXE"))
        .unwrap_or(name);
    let filtered: String = stem
        .to_ascii_lowercase()
        .bytes()
        .filter(|&b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        .map(char::from)
        .collect();
    if filtered.is_empty() {
        "cc".to_owned()
    } else {
        filtered
    }
}

fn compile_c11(
    cc: &str,
    is_msvc: bool,
    dir: &std::path::Path,
    abi_dir: &std::path::Path,
    sources: &[&str],
    out_bin: &std::path::Path,
    ubsan: bool,
) -> Result<(), String> {
    compile_c11_opt(cc, is_msvc, dir, abi_dir, sources, out_bin, ubsan, false)
}

#[allow(clippy::too_many_arguments)]
fn compile_c11_opt(
    cc: &str,
    _is_msvc: bool,
    dir: &std::path::Path,
    abi_dir: &std::path::Path,
    sources: &[&str],
    out_bin: &std::path::Path,
    ubsan: bool,
    opt: bool,
) -> Result<(), String> {
    let c_std = srx_sn::cc_driver::CStd::from_env()?;
    let tc = srx_sn::cc_driver::CcToolchain::from_parts(cc.to_owned(), c_std)?;
    let extra: &[&str] = if tc.driver == srx_sn::cc_driver::CcDriver::MsvcCl {
        // Stage 2's freestanding C11 emitter relies on ISO C11 §6.3.1.3 implicit integer
        // conversions matching GCC/Clang `-std=c11 -pedantic-errors -Wall -Wextra -Werror`
        // (which does not enable `-Wconversion`). Stage 1 `c11.rs` stays gated without
        // `/wd4244` in `conformance.rs`, `g3_lint_shadow.rs`, and `wasm_g10.rs`.
        &["/wd4244"]
    } else {
        &[]
    };
    let opt_flag = if opt {
        if tc.driver == srx_sn::cc_driver::CcDriver::GnuClang {
            "-O1"
        } else {
            "/O2"
        }
    } else {
        ""
    };
    let src_paths: Vec<&std::path::Path> = sources.iter().map(std::path::Path::new).collect();
    let opts = srx_sn::cc_driver::CompileOpts {
        opt: opt_flag,
        san: sanitizer::selected(
            &tc,
            if ubsan && tc.driver != srx_sn::cc_driver::CcDriver::MsvcCl {
                srx_sn::cc_driver::SanMode::Ubsan
            } else {
                srx_sn::cc_driver::SanMode::None
            },
        )?,
        extra_flags: extra,
        ..srx_sn::cc_driver::CompileOpts::default()
    };
    let mut cmd = tc.build_command(&[abi_dir], &src_paths, out_bin, &opts)?;
    cmd.current_dir(dir);
    let out = cmd.output().map_err(|e| format!("spawn {cc}: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "C11 compile failed ({}):\n{}\n{}",
            sources.join(", "),
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    Ok(())
}

fn extract_lex_core_verbatim(lex_src: &str) -> Result<String, String> {
    let want_structs = ["SrcBuf", "TokBuf"];
    let want_consts = ["SRC_CAP", "TOK_CAP", "ERR_OK", "ERR_LEX_OVERFLOW"];
    let want_fns = [
        "src_new",
        "src_push",
        "tok_buf_new",
        "m61_hash_step",
        "is_ws",
        "is_digit",
        "hex_digit_val",
        "is_alpha",
        "is_alnum",
        "is_forbidden_kw",
        "match_bytes2",
        "is_no_trap_ident",
        "is_trusted_extern_ident",
        "is_allow_secret_ident",
        "is_crypto_leaf_ident",
        "effect_bit_for_ident",
        "push_tok",
    ];
    let lines: Vec<&str> = lex_src.lines().collect();
    let mut out = String::new();
    let mut i = 0usize;
    let mut found_structs = 0usize;
    let mut found_consts = 0usize;
    let mut found_fns = 0usize;
    while i < lines.len() {
        let line = lines[i];
        if let Some(rest) = line.strip_prefix("pub struct ")
            && let Some(name) = rest.split_whitespace().next()
            && want_structs.contains(&name)
        {
            while i < lines.len() {
                out.push_str(lines[i]);
                out.push('\n');
                let end = lines[i] == "}";
                i += 1;
                if end {
                    break;
                }
            }
            out.push('\n');
            found_structs += 1;
            continue;
        }
        if let Some(rest) = line.strip_prefix("pub const ")
            && let Some(name) = rest.split(':').next().map(str::trim)
            && want_consts.contains(&name)
        {
            out.push_str(line);
            out.push('\n');
            out.push('\n');
            found_consts += 1;
            i += 1;
            continue;
        }
        let is_attr = line == "@no_trap";
        let fn_idx = if is_attr { i + 1 } else { i };
        let fn_name = lines.get(fn_idx).and_then(|l| {
            l.strip_prefix("pub fn ")
                .or_else(|| l.strip_prefix("fn "))
                .and_then(|r| r.split('(').next())
        });
        if let Some(name) = fn_name
            && want_fns.contains(&name)
        {
            if is_attr {
                out.push_str(lines[i]);
                out.push('\n');
                i += 1;
            }
            let mut depth = 0i32;
            let mut opened = false;
            while i < lines.len() {
                let cur = lines[i];
                out.push_str(cur);
                out.push('\n');
                for ch in cur.chars() {
                    if ch == '{' {
                        depth += 1;
                        opened = true;
                    } else if ch == '}' {
                        depth -= 1;
                    }
                }
                i += 1;
                if opened && depth == 0 {
                    break;
                }
            }
            out.push('\n');
            found_fns += 1;
            continue;
        }
        i += 1;
    }
    if found_structs != want_structs.len()
        || found_consts != want_consts.len()
        || found_fns != want_fns.len()
    {
        return Err(format!(
            "verbatim lex.sn extraction incomplete: structs={found_structs}/{} consts={found_consts}/{} fns={found_fns}/{}",
            want_structs.len(),
            want_consts.len(),
            want_fns.len()
        ));
    }
    Ok(out)
}

#[test]
fn selfhost_stage2_pure_sn_compiler_tier1_c11_exec_and_tier2_wasm_parity() -> Result<(), String> {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let pkg_dir = manifest_dir.join("../../wave4/selfhost");
    let src_dir = pkg_dir.join("src");

    // 1. Canonical formatting idempotence across all 5 .sn files.
    let mut sn_count = 0usize;
    for entry in fs::read_dir(&src_dir).map_err(|e| format!("read {src_dir:?}: {e}"))? {
        let path = entry.map_err(|e| e.to_string())?.path();
        if path.extension().and_then(|s| s.to_str()) != Some("sn") {
            continue;
        }
        let raw = fs::read_to_string(&path).map_err(|e| format!("read {path:?}: {e}"))?;
        let ast = srx_sn::frontend::parse_module(&path.display().to_string(), &raw)
            .map_err(|e| format!("parse {path:?}: {e:?}"))?;
        let formatted = srx_sn::frontend::format_module(&ast);
        assert_eq!(raw, formatted, "non-canonical formatting in {path:?}");
        sn_count += 1;
    }
    assert_eq!(sn_count, 5, "expected lex, parse, check, emit, and lib.sn");

    // 2. McuStaticVault (G5): zero Alloc, zero recursion, < 256 KiB SRAM, valid SHA-256 sn.lock.
    let manifest_path = pkg_dir.join("sn.toml");
    let (loaded, ir_mod) = srx_sn::pkg::check_package_with_profile(
        &manifest_path,
        srx_sn::ir::TargetProfile::McuStaticVault,
    )
    .map_err(|e| format!("check stage2_core mcu: {e:?}"))?;
    assert!(
        ir_mod.no_trap_fns >= 19,
        "stage2_core expected >= 19 @no_trap functions, got {}",
        ir_mod.no_trap_fns
    );
    for f in &ir_mod.functions {
        assert!(
            !f.inferred_effects.contains(srx_sn::frontend::Effect::Alloc),
            "stage2_core::{} unexpectedly requires Alloc",
            f.name
        );
    }
    let total_struct_bytes = ir_mod.structs.iter().map(|s| s.size).sum::<usize>();
    let max_frame_bytes = ir_mod
        .functions
        .iter()
        .map(|f| f.frame_layout.frame_bytes)
        .max()
        .unwrap_or(0);
    assert!(
        total_struct_bytes.saturating_add(max_frame_bytes) < 256 * 1024,
        "stage2_core exceeds 256 KiB SRAM budget: structs={total_struct_bytes} frame={max_frame_bytes}"
    );
    let lock_text =
        fs::read_to_string(pkg_dir.join("sn.lock")).map_err(|e| format!("read sn.lock: {e}"))?;
    srx_sn::pkg::verify_lockfile(&lock_text, &loaded.lock)?;

    let dir = temp_dir("stage2");
    let mut c11_digests: Vec<(u32, u32, u64)> = Vec::new();

    // 3. Backend Tier 1: compile stage2_core, run parity suite, dump & compile emitted ISO C11.
    if let Some((cc, is_msvc)) = detect_c11_cc() {
        let out_dir = dir.join("c11");
        let abi_dir = out_dir.join("abi");
        let c11_art = srx_sn::c11::emit_c11(&ir_mod, "stage2_core")
            .map_err(|e| format!("emit_c11 stage2_core: {e:?}"))?;
        srx_sn::c11::write_artifacts(&c11_art, &out_dir, &abi_dir, "stage2_core")?;

        let driver = out_dir.join("driver.c");
        let driver_src = r#"
#define _CRT_SECURE_NO_WARNINGS 1
#include "stage2_core.h"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static int compile_file(const char *in_path, const char *out_path) {
    srx_lex__SrcBuf_t *src = (srx_lex__SrcBuf_t *)calloc(1u, sizeof(*src));
    srx_lex__TokBuf_t *toks = (srx_lex__TokBuf_t *)calloc(1u, sizeof(*toks));
    srx_parse__AstBuf_t *ast = (srx_parse__AstBuf_t *)calloc(1u, sizeof(*ast));
    srx_emit__OutBuf_t *out = (srx_emit__OutBuf_t *)calloc(1u, sizeof(*out));
    FILE *fin = NULL;
    FILE *fout = NULL;
    int ch = 0;
    uint32_t rc = 0u;
    if (!src || !toks || !ast || !out) {
        free(src); free(toks); free(ast); free(out);
        return 1;
    }
    fin = fopen(in_path, "rb");
    if (!fin) {
        free(src); free(toks); free(ast); free(out);
        return 2;
    }
    while ((ch = fgetc(fin)) != EOF) {
        if (src->len >= 4096u) {
            fclose(fin);
            free(src); free(toks); free(ast); free(out);
            return 3;
        }
        src->bytes.data[src->len] = (uint8_t)ch;
        src->len += 1u;
    }
    fclose(fin);
    rc = sn_stage2_compile(src, toks, ast, out);
    if (rc != 0u) {
        fprintf(stderr, "compile_file(%s) failed: %u\n", in_path, rc);
        free(src); free(toks); free(ast); free(out);
        return 4;
    }
    if (out->overflow) {
        fprintf(stderr, "compile_file(%s) output overflow\n", in_path);
        free(src); free(toks); free(ast); free(out);
        return 5;
    }
    fout = fopen(out_path, "wb");
    if (!fout) {
        free(src); free(toks); free(ast); free(out);
        return 6;
    }
    if (fwrite(out->bytes.data, 1u, (size_t)out->len, fout) != (size_t)out->len) {
        fclose(fout);
        free(src); free(toks); free(ast); free(out);
        return 7;
    }
    fclose(fout);
    free(src); free(toks); free(ast); free(out);
    return 0;
}

static int dump_sample(uint32_t id, const char *path) {
    srx_lex__SrcBuf_t *src = (srx_lex__SrcBuf_t *)calloc(1u, sizeof(*src));
    srx_lex__TokBuf_t *toks = (srx_lex__TokBuf_t *)calloc(1u, sizeof(*toks));
    srx_parse__AstBuf_t *ast = (srx_parse__AstBuf_t *)calloc(1u, sizeof(*ast));
    srx_emit__OutBuf_t *out = (srx_emit__OutBuf_t *)calloc(1u, sizeof(*out));
    FILE *fp = NULL;
    uint32_t rc = 0u;
    if (!src || !toks || !ast || !out) {
        free(src); free(toks); free(ast); free(out);
        return 1;
    }
    sn_stage2_load_sample(id, src);
    rc = sn_stage2_compile(src, toks, ast, out);
    if (rc != 0u) {
        fprintf(stderr, "sample %u compile failed: %u\n", id, rc);
        free(src); free(toks); free(ast); free(out);
        return 2;
    }
    fp = fopen(path, "wb");
    if (!fp) {
        free(src); free(toks); free(ast); free(out);
        return 3;
    }
    if (fwrite(out->bytes.data, 1u, (size_t)out->len, fp) != (size_t)out->len) {
        fclose(fp);
        free(src); free(toks); free(ast); free(out);
        return 4;
    }
    fclose(fp);
    free(src); free(toks); free(ast); free(out);
    return 0;
}

int main(int argc, char **argv) {
    if (argc == 4 && strcmp(argv[1], "--compile-file") == 0) {
        return compile_file(argv[2], argv[3]);
    }
    uint32_t suite = sn_selfhost_parity_suite();
    if (suite != 0u) {
        fprintf(stderr, "selfhost_parity_suite failed: %u\n", suite);
        return 10;
    }
    if (argc == 43) {
        if (dump_sample(1u, argv[1]) != 0) return 11;
        if (dump_sample(2u, argv[2]) != 0) return 12;
        if (dump_sample(3u, argv[3]) != 0) return 13;
        if (dump_sample(8u, argv[4]) != 0) return 14;
        if (dump_sample(11u, argv[5]) != 0) return 15;
        if (dump_sample(14u, argv[6]) != 0) return 16;
        if (dump_sample(17u, argv[7]) != 0) return 17;
        if (dump_sample(21u, argv[8]) != 0) return 18;
        if (dump_sample(22u, argv[9]) != 0) return 19;
        if (dump_sample(26u, argv[10]) != 0) return 20;
        if (dump_sample(27u, argv[11]) != 0) return 21;
        if (dump_sample(31u, argv[12]) != 0) return 22;
        if (dump_sample(32u, argv[13]) != 0) return 23;
        if (dump_sample(33u, argv[14]) != 0) return 24;
        if (dump_sample(36u, argv[15]) != 0) return 25;
        if (dump_sample(37u, argv[16]) != 0) return 26;
        if (dump_sample(42u, argv[17]) != 0) return 27;
        if (dump_sample(43u, argv[18]) != 0) return 28;
        if (dump_sample(44u, argv[19]) != 0) return 29;
        if (dump_sample(47u, argv[20]) != 0) return 30;
        if (dump_sample(48u, argv[21]) != 0) return 31;
        if (dump_sample(49u, argv[22]) != 0) return 32;
        if (dump_sample(51u, argv[23]) != 0) return 33;
        if (dump_sample(53u, argv[24]) != 0) return 34;
        if (dump_sample(54u, argv[25]) != 0) return 35;
        if (dump_sample(55u, argv[26]) != 0) return 36;
        if (dump_sample(57u, argv[27]) != 0) return 37;
        if (dump_sample(58u, argv[28]) != 0) return 38;
        if (dump_sample(59u, argv[29]) != 0) return 39;
        if (dump_sample(61u, argv[30]) != 0) return 40;
        if (dump_sample(63u, argv[31]) != 0) return 41;
        if (dump_sample(65u, argv[32]) != 0) return 42;
        if (dump_sample(67u, argv[33]) != 0) return 43;
        if (dump_sample(68u, argv[34]) != 0) return 44;
        if (dump_sample(71u, argv[35]) != 0) return 45;
        if (dump_sample(75u, argv[36]) != 0) return 46;
        if (dump_sample(79u, argv[37]) != 0) return 47;
        if (dump_sample(84u, argv[38]) != 0) return 48;
        if (dump_sample(91u, argv[39]) != 0) return 49;
        if (dump_sample(92u, argv[40]) != 0) return 50;
        if (dump_sample(93u, argv[41]) != 0) return 51;
        if (dump_sample(101u, argv[42]) != 0) return 52;
    }
    for (uint32_t id = 1u; id <= 108u; id += 1u) {
        uint32_t code = sn_stage2_sample_compile_code(id);
        uint32_t len = sn_stage2_sample_out_len(id);
        uint64_t dig = sn_stage2_sample_out_digest(id);
        printf("%u,%u,%llu\n", code, len, (unsigned long long)dig);
    }
    return 0;
}
"#;
        fs::write(&driver, driver_src).map_err(|e| e.to_string())?;
        let bin = out_dir.join(if is_msvc { "stage2.exe" } else { "stage2" });
        compile_c11(
            &cc,
            is_msvc,
            &out_dir,
            &abi_dir,
            &["stage2_core.c", "driver.c"],
            &bin,
            true,
        )?;

        let s1 = out_dir.join("emitted_add2.c");
        let s2 = out_dir.join("emitted_sum_to.c");
        let s3 = out_dir.join("emitted_run.c");
        let s8 = out_dir.join("emitted_safe_inc.c");
        let s11 = out_dir.join("emitted_score.c");
        let s14 = out_dir.join("emitted_run_arr.c");
        let s17 = out_dir.join("emitted_tally_odds.c");
        let s21 = out_dir.join("emitted_bit_mix.c");
        let s22 = out_dir.join("emitted_eval_wrap.c");
        let s26 = out_dir.join("emitted_ring_total.c");
        let s27 = out_dir.join("emitted_mod_eval.c");
        let s31 = out_dir.join("emitted_multi_arr_eval.c");
        let s32 = out_dir.join("emitted_grade_opt.c");
        let s33 = out_dir.join("emitted_reexport_eval.c");
        let s36 = out_dir.join("emitted_tail_calc.c");
        let s37 = out_dir.join("emitted_ext_step.c");
        let s42 = out_dir.join("emitted_frame_score.c");
        let s43 = out_dir.join("emitted_pkt_eval.c");
        let s44 = out_dir.join("emitted_compound_eval.c");
        let s47 = out_dir.join("emitted_repeat_mod.c");
        let s48 = out_dir.join("emitted_ten_fn_chain.c");
        let s49 = out_dir.join("emitted_safe_div_req.c");
        let s51 = out_dir.join("emitted_if_expr_align.c");
        let s53 = out_dir.join("emitted_struct_result_try.c");
        let s54 = out_dir.join("emitted_struct_option_none.c");
        let s55 = out_dir.join("emitted_notrap_shift_const_fidx.c");
        let s57 = out_dir.join("emitted_signed_neg.c");
        let s58 = out_dir.join("emitted_multiseg_use_let_if.c");
        let s59 = out_dir.join("emitted_field_borrow_mut.c");
        let s61 = out_dir.join("emitted_handle_const_bool_nested_match.c");
        let s63 = out_dir.join("emitted_qual_call_struct_match.c");
        let s65 = out_dir.join("emitted_gen_mono.c");
        let s67 = out_dir.join("emitted_unqual_enum_match.c");
        let s68 = out_dir.join("emitted_ensures_fallback.c");
        let s71 = out_dir.join("emitted_tagged_enum_match.c");
        let s75 = out_dir.join("emitted_iface_impl_dispatch.c");
        let s79 = out_dir.join("emitted_bounded_gen_iface.c");
        let s84 = out_dir.join("emitted_str_float_lock_ok.c");
        let s91 = out_dir.join("emitted_yield_state_machine_ok.c");
        let s92 = out_dir.join("emitted_yield_req_ens_ok.c");
        let s93 = out_dir.join("emitted_ct_eq_secret_ok.c");
        let s101 = out_dir.join("emitted_requires_trap_ok.c");
        let run = Command::new(&bin)
            .arg(&s1)
            .arg(&s2)
            .arg(&s3)
            .arg(&s8)
            .arg(&s11)
            .arg(&s14)
            .arg(&s17)
            .arg(&s21)
            .arg(&s22)
            .arg(&s26)
            .arg(&s27)
            .arg(&s31)
            .arg(&s32)
            .arg(&s33)
            .arg(&s36)
            .arg(&s37)
            .arg(&s42)
            .arg(&s43)
            .arg(&s44)
            .arg(&s47)
            .arg(&s48)
            .arg(&s49)
            .arg(&s51)
            .arg(&s53)
            .arg(&s54)
            .arg(&s55)
            .arg(&s57)
            .arg(&s58)
            .arg(&s59)
            .arg(&s61)
            .arg(&s63)
            .arg(&s65)
            .arg(&s67)
            .arg(&s68)
            .arg(&s71)
            .arg(&s75)
            .arg(&s79)
            .arg(&s84)
            .arg(&s91)
            .arg(&s92)
            .arg(&s93)
            .arg(&s101)
            .output()
            .map_err(|e| format!("run stage2 c11: {e}"))?;
        assert!(
            run.status.success(),
            "stage2 C11 failed ({:?}): {}",
            run.status.code(),
            String::from_utf8_lossy(&run.stderr)
        );
        let stdout = String::from_utf8_lossy(&run.stdout);
        for line in stdout.lines() {
            let mut parts = line.split(',');
            let code = parts
                .next()
                .ok_or("missing code")?
                .parse::<u32>()
                .map_err(|e| e.to_string())?;
            let len = parts
                .next()
                .ok_or("missing len")?
                .parse::<u32>()
                .map_err(|e| e.to_string())?;
            let dig = parts
                .next()
                .ok_or("missing digest")?
                .parse::<u64>()
                .map_err(|e| e.to_string())?;
            c11_digests.push((code, len, dig));
        }
        assert_eq!(c11_digests.len(), 108);

        // Compile & execute the actual ISO C11 emitted BY the pure-.sn Stage 2 compiler!
        let check_dir = dir.join("emitted_check");
        fs::create_dir_all(&check_dir).map_err(|e| e.to_string())?;
        let harness = check_dir.join("harness.c");
        let emitted_s1 = fs::read_to_string(&s1).map_err(|e| e.to_string())?;
        let emitted_s2 = fs::read_to_string(&s2).map_err(|e| e.to_string())?;
        let emitted_s3 = fs::read_to_string(&s3).map_err(|e| e.to_string())?;
        let emitted_s8 = fs::read_to_string(&s8).map_err(|e| e.to_string())?;
        let emitted_s11 = fs::read_to_string(&s11).map_err(|e| e.to_string())?;
        let emitted_s14 = fs::read_to_string(&s14).map_err(|e| e.to_string())?;
        let emitted_s17 = fs::read_to_string(&s17).map_err(|e| e.to_string())?;
        let emitted_s21 = fs::read_to_string(&s21).map_err(|e| e.to_string())?;
        let emitted_s22 = fs::read_to_string(&s22).map_err(|e| e.to_string())?;
        let emitted_s26 = fs::read_to_string(&s26).map_err(|e| e.to_string())?;
        let emitted_s27 = fs::read_to_string(&s27).map_err(|e| e.to_string())?;
        let emitted_s31 = fs::read_to_string(&s31).map_err(|e| e.to_string())?;
        let emitted_s32 = fs::read_to_string(&s32).map_err(|e| e.to_string())?;
        let emitted_s33 = fs::read_to_string(&s33).map_err(|e| e.to_string())?;
        let emitted_s36 = fs::read_to_string(&s36).map_err(|e| e.to_string())?;
        let emitted_s37 = fs::read_to_string(&s37).map_err(|e| e.to_string())?;
        let emitted_s42 = fs::read_to_string(&s42).map_err(|e| e.to_string())?;
        let emitted_s43 = fs::read_to_string(&s43).map_err(|e| e.to_string())?;
        let emitted_s44 = fs::read_to_string(&s44).map_err(|e| e.to_string())?;
        let emitted_s47 = fs::read_to_string(&s47).map_err(|e| e.to_string())?;
        let emitted_s48 = fs::read_to_string(&s48).map_err(|e| e.to_string())?;
        let emitted_s49 = fs::read_to_string(&s49).map_err(|e| e.to_string())?;
        let emitted_s51 = fs::read_to_string(&s51).map_err(|e| e.to_string())?;
        let emitted_s53 = fs::read_to_string(&s53).map_err(|e| e.to_string())?;
        let emitted_s54 = fs::read_to_string(&s54).map_err(|e| e.to_string())?;
        let emitted_s55 = fs::read_to_string(&s55).map_err(|e| e.to_string())?;
        let emitted_s57 = fs::read_to_string(&s57).map_err(|e| e.to_string())?;
        let emitted_s58 = fs::read_to_string(&s58).map_err(|e| e.to_string())?;
        let emitted_s59 = fs::read_to_string(&s59).map_err(|e| e.to_string())?;
        let emitted_s61 = fs::read_to_string(&s61).map_err(|e| e.to_string())?;
        let emitted_s63 = fs::read_to_string(&s63).map_err(|e| e.to_string())?;
        let emitted_s65 = fs::read_to_string(&s65).map_err(|e| e.to_string())?;
        let emitted_s67 = fs::read_to_string(&s67).map_err(|e| e.to_string())?;
        let emitted_s68 = fs::read_to_string(&s68).map_err(|e| e.to_string())?;
        let emitted_s71 = fs::read_to_string(&s71).map_err(|e| e.to_string())?;
        let emitted_s75 = fs::read_to_string(&s75).map_err(|e| e.to_string())?;
        let emitted_s79 = fs::read_to_string(&s79).map_err(|e| e.to_string())?;
        let emitted_s84 = fs::read_to_string(&s84).map_err(|e| e.to_string())?;
        let emitted_s91 = fs::read_to_string(&s91).map_err(|e| e.to_string())?;
        let emitted_s92 = fs::read_to_string(&s92).map_err(|e| e.to_string())?;
        let emitted_s93 = fs::read_to_string(&s93).map_err(|e| e.to_string())?;
        let emitted_s101 = fs::read_to_string(&s101).map_err(|e| e.to_string())?;
        assert!(
            emitted_s101.contains("#include <stdlib.h>")
                && emitted_s101.contains("sn_req_trap_add")
                && emitted_s101.contains("srx_sn_tadd_u64")
                && emitted_s101.contains("0ULL")
                && emitted_s101.contains("100ULL")
                && emitted_s101
                    .contains("srx_sn_tchk_u(srx_sn_tadd_u64(sn_v_x, sn_v_y), 4294967295ULL)")
                && emitted_s101.matches("abort();").count() == 5,
            "missing expected s101 C11 requires-trap output:\n{emitted_s101}"
        );
        assert!(
            emitted_s93.contains("extern uint8_t srx_sn_ct_eq(uint64_t a, uint64_t b);")
                && emitted_s93.contains("srx_sn_ct_eq((uint64_t)(sn_v_a), (uint64_t)(sn_v_b))")
                && emitted_s93.contains("sn_cmp_secret")
                && emitted_s93.contains("sn_pass_secret"),
            "missing expected s93 C11 ct_eq output:\n{emitted_s93}"
        );
        assert!(
            emitted_s91.contains("Frame_yield_pipeline_t")
                && emitted_s91.contains("Frame_yield_branch_t")
                && emitted_s91.contains("switch (sn_frame.state)")
                && emitted_s91.contains("case 0u:")
                && emitted_s91.contains("case 1u:")
                && emitted_s91.contains("case 2u:")
                && emitted_s91.contains("sn_frame.state = 1u;")
                && emitted_s91.contains("sn_frame.state = 2u;")
                && emitted_s91.contains("sn_done = 1u;"),
            "missing expected s91 C11 state-machine output:\n{emitted_s91}"
        );
        assert!(
            emitted_s92.contains("Frame_yield_checked_t")
                && emitted_s92.contains("switch (sn_frame.state)")
                && emitted_s92.contains("case 0u:")
                && emitted_s92.contains("case 1u:")
                && emitted_s92.contains("sn_frame.state = 1u;")
                && emitted_s92.contains("abort()"),
            "missing expected s92 C11 state-machine output:\n{emitted_s92}"
        );
        assert!(
            emitted_s84.contains("srx_slice_t")
                && emitted_s84.contains("(srx_slice_t){0u, 0u, 5u, 0u}")
                && emitted_s84.contains("(srx_slice_t){0u, 0u, 3u, 0u}")
                && emitted_s84.contains("float sn_add_f32")
                && emitted_s84.contains("double sn_add_f64")
                && emitted_s84.contains("sn_safe_lock_io")
                && emitted_s84.contains("Frame_safe_lock_io_t"),
            "missing expected s84 C11 output:\n{emitted_s84}"
        );
        assert!(
            emitted_s79.contains("sn_twice__Rect")
                && emitted_s79.contains("sn_twice__Circle")
                && emitted_s79.contains("sn_boost__Rect")
                && emitted_s79.contains("sn_boost__Circle")
                && emitted_s79.contains("sn_Measurable__Rect__score")
                && emitted_s79.contains("sn_Measurable__Circle__score")
                && emitted_s79.contains("sn_eval_bounded"),
            "missing expected s79 C11 output:\n{emitted_s79}"
        );
        assert!(
            emitted_s75.contains("sn_Measurable__Rect__score")
                && emitted_s75.contains("sn_dispatch__Measurable__score")
                && emitted_s75.contains("srx_Measurable_t"),
            "missing expected s75 C11 output:\n{emitted_s75}"
        );
        assert!(
            emitted_s71.contains("union {")
                && emitted_s71.contains(".tag = SRX_Msg_Num")
                && emitted_s71.contains(".data.sn_f_Pair")
                && emitted_s71.contains(".sn_f_a")
                && emitted_s71.contains("sn_msg_eval"),
            "missing expected s71 C11 output:\n{emitted_s71}"
        );
        assert!(
            emitted_s67.contains("SRX_Code_Ste002")
                && emitted_s68.contains("#include <stdlib.h>")
                && emitted_s68.contains("srx_ret")
                && emitted_s68.contains("abort()"),
            "missing expected s67/s68 C11 output:\ns67:\n{emitted_s67}\ns68:\n{emitted_s68}"
        );
        assert!(
            emitted_s65.contains("sn_mk_buf__U32_4")
                && emitted_s65.contains("sn_mk_buf__U8_2")
                && emitted_s65.contains("sn_buf_get__U32_4")
                && emitted_s65.contains("sn_buf_get__U8_2")
                && emitted_s65.contains("sn_gen_eval"),
            "missing expected s65 C11 output:\ns65:\n{emitted_s65}"
        );
        assert!(
            emitted_s61.contains("sn_h_eval")
                && emitted_s63.contains("sn_inner__mk")
                && emitted_s63.contains("sn_qm_eval"),
            "missing expected s61/s63 C11 output:\ns61:\n{emitted_s61}\ns63:\n{emitted_s63}"
        );
        assert!(
            emitted_s58.contains("sn_lif_eval")
                && emitted_s58.contains("SRX_dep__K")
                && emitted_s59.contains("sn_fborrow_eval"),
            "missing expected s58/s59 C11 output:\ns58:\n{emitted_s58}\ns59:\n{emitted_s59}"
        );
        assert!(
            emitted_s55.contains("sn_shift_mod_bump"),
            "missing expected s55 C11 output:\ns55:\n{emitted_s55}"
        );
        assert!(
            emitted_s57.contains("int8_t")
                && emitted_s57.contains("int16_t")
                && emitted_s57.contains("int32_t")
                && emitted_s57.contains("int64_t")
                && emitted_s57.contains("sn_signed_eval")
                && emitted_s57.contains("(-(int64_t)("),
            "missing expected s57 C11 output:\ns57:\n{emitted_s57}"
        );
        assert!(
            emitted_s53.contains("srx_res_Pair_t")
                && emitted_s53.contains("(void)sn_v__chk;")
                && emitted_s54.contains("srx_opt_PairOpt_t"),
            "missing expected s53/s54 C11 output:\ns53:\n{emitted_s53}\ns54:\n{emitted_s54}"
        );
        assert!(
            emitted_s51.contains("sn_align_up_gt1")
                && emitted_s51.contains("sn_if_expr_eval")
                && emitted_s51.contains(" ? "),
            "missing expected s51 C11 output:\ns51:\n{emitted_s51}"
        );
        assert!(
            emitted_s49.contains("SRX_DivErr_Zero") && emitted_s49.contains("sn_safe_div_req"),
            "missing expected s49 C11 output:\ns49:\n{emitted_s49}"
        );
        assert!(
            emitted_s47.contains("uint8_t sn_v_f[20] = { 0 };")
                && emitted_s47.contains("uint32_t sn_v_a[20] = { 0 };")
                && !emitted_s47.contains("ULLULL")
                && emitted_s47.contains(
                    "for (uint64_t srx_ai = 0ULL; srx_ai < 20ULL; srx_ai += 1ULL) { sn_v_a[srx_ai] = 255ULL; }"
                )
                && emitted_s47.contains("sn_repeat_mod")
                && emitted_s48.contains("sn_f9"),
            "missing expected s47/s48 C11 output:\ns47:\n{emitted_s47}\ns48:\n{emitted_s48}"
        );
        assert!(
            emitted_s1.contains("sn_add2")
                && emitted_s2.contains("sn_sum_to")
                && emitted_s3.contains("sn_dbl")
                && emitted_s8.contains("sn_safe_inc")
                && emitted_s11.contains("BASE")
                && emitted_s11.contains("typedef struct srx_Pair")
                && emitted_s11.contains("for (uint64_t sn_v_i")
                && emitted_s11.contains("sn_score")
                && emitted_s14.contains("typedef uint32_t srx_Mode_t;")
                && emitted_s14.contains("#define SRX_Mode_Add 0u")
                && emitted_s14.contains("uint64_t sn_v_buf[4] = { 0 };")
                && emitted_s14.contains("sn_run_arr")
                && emitted_s17.contains("srx_Counter_t *sn_v_c")
                && emitted_s17.contains(
                    "sn_v_c->sn_f_total = srx_sn_tadd_u64((sn_v_c)->sn_f_total, sn_v_v);"
                )
                && emitted_s17.contains("continue;")
                && emitted_s17.contains("break;")
                && emitted_s17.contains("sn_tally_odds")
                && emitted_s21.contains("for (;;)")
                && emitted_s21.contains("<<")
                && emitted_s21.contains(">>")
                && emitted_s21.contains("^")
                && emitted_s21.contains("sn_bit_mix")
                && emitted_s22.contains("srx_res_t")
                && emitted_s22.contains("srx_opt_t")
                && emitted_s22.contains("srx_try_")
                && emitted_s22.contains("sn_eval_wrap")
                && emitted_s26.contains("uint64_t sn_f_data[4];")
                && emitted_s26.contains("void sn_push_val")
                && emitted_s26.contains("return;")
                && emitted_s26
                    .contains("sn_v_r->sn_f_data[srx_sn_idx_chk(sn_v_i, 4ULL)] = sn_v_v;")
                && emitted_s26.contains("const uint64_t *sn_v_a")
                && emitted_s26.contains("sn_ring_total")
                && emitted_s27.contains("#define SRX_math__K 3ULL")
                && emitted_s27.contains("sn_math__scale")
                && emitted_s27.contains("sn_mod_eval")
                && emitted_s31.contains("uint64_t sn_v_tbl[4] = { 16ULL, 10ULL, 100ULL, sn_v_x };")
                && emitted_s31.contains("void sn_patch_arr")
                && emitted_s31.contains("sn_mix4")
                && emitted_s31.contains("sn_multi_arr_eval")
                && emitted_s32.contains("sn_pick")
                && emitted_s32.contains("1000ULL")
                && emitted_s32.contains("sn_grade_opt")
                && emitted_s33.contains("#define SRX_inner__STEP 5ULL")
                && emitted_s33.contains("sn_inner__bump")
                && emitted_s33.contains("sn_reexport_eval")
                && emitted_s36.contains("sn_tail_calc")
                && emitted_s37.contains("extern uint64_t host_bump(")
                && emitted_s37.contains("sn_ext_step")
                && emitted_s42.contains("uint8_t sn_f_tag;")
                && emitted_s42.contains("uint32_t sn_f_len;")
                && emitted_s42.contains("uint8_t sn_f_buf[4];")
                && emitted_s42.contains("uint8_t sn_is_dig(uint8_t sn_v_b)")
                && emitted_s42
                    .contains("uint32_t sn_sum_u8(const uint8_t *sn_v_a, uint32_t sn_v_n)")
                && emitted_s42.contains("uint32_t sn_frame_score(uint8_t sn_v_b)")
                && emitted_s43.contains("uint16_t sn_f_ver;")
                && emitted_s43.contains("srx_Hdr_t sn_f_hdr;")
                && emitted_s43.contains("srx_Op_t sn_f_op;")
                && emitted_s43.contains("sn_pkt_eval")
                && emitted_s44.contains("sn_step_acc")
                && emitted_s44.contains("sn_compound_eval"),
            "missing expected emitted C11 functions; s42:\n{emitted_s42}\ns43:\n{emitted_s43}\ns44:\n{emitted_s44}"
        );
        fs::write(check_dir.join("s1.c"), &emitted_s1).map_err(|e| e.to_string())?;
        fs::write(check_dir.join("s2.c"), &emitted_s2).map_err(|e| e.to_string())?;
        fs::write(check_dir.join("s3.c"), &emitted_s3).map_err(|e| e.to_string())?;
        fs::write(check_dir.join("s8.c"), &emitted_s8).map_err(|e| e.to_string())?;
        fs::write(check_dir.join("s11.c"), &emitted_s11).map_err(|e| e.to_string())?;
        fs::write(check_dir.join("s14.c"), &emitted_s14).map_err(|e| e.to_string())?;
        fs::write(check_dir.join("s17.c"), &emitted_s17).map_err(|e| e.to_string())?;
        fs::write(check_dir.join("s21.c"), &emitted_s21).map_err(|e| e.to_string())?;
        fs::write(check_dir.join("s22.c"), &emitted_s22).map_err(|e| e.to_string())?;
        fs::write(check_dir.join("s26.c"), &emitted_s26).map_err(|e| e.to_string())?;
        fs::write(check_dir.join("s27.c"), &emitted_s27).map_err(|e| e.to_string())?;
        fs::write(check_dir.join("s31.c"), &emitted_s31).map_err(|e| e.to_string())?;
        fs::write(check_dir.join("s32.c"), &emitted_s32).map_err(|e| e.to_string())?;
        fs::write(check_dir.join("s33.c"), &emitted_s33).map_err(|e| e.to_string())?;
        fs::write(check_dir.join("s36.c"), &emitted_s36).map_err(|e| e.to_string())?;
        fs::write(check_dir.join("s37.c"), &emitted_s37).map_err(|e| e.to_string())?;
        fs::write(check_dir.join("s42.c"), &emitted_s42).map_err(|e| e.to_string())?;
        fs::write(check_dir.join("s43.c"), &emitted_s43).map_err(|e| e.to_string())?;
        fs::write(check_dir.join("s44.c"), &emitted_s44).map_err(|e| e.to_string())?;
        fs::write(check_dir.join("s47.c"), &emitted_s47).map_err(|e| e.to_string())?;
        fs::write(check_dir.join("s48.c"), &emitted_s48).map_err(|e| e.to_string())?;
        fs::write(check_dir.join("s49.c"), &emitted_s49).map_err(|e| e.to_string())?;
        fs::write(check_dir.join("s51.c"), &emitted_s51).map_err(|e| e.to_string())?;
        fs::write(check_dir.join("s53.c"), &emitted_s53).map_err(|e| e.to_string())?;
        fs::write(check_dir.join("s54.c"), &emitted_s54).map_err(|e| e.to_string())?;
        fs::write(check_dir.join("s55.c"), &emitted_s55).map_err(|e| e.to_string())?;
        fs::write(check_dir.join("s57.c"), &emitted_s57).map_err(|e| e.to_string())?;
        fs::write(check_dir.join("s58.c"), &emitted_s58).map_err(|e| e.to_string())?;
        fs::write(check_dir.join("s59.c"), &emitted_s59).map_err(|e| e.to_string())?;
        fs::write(check_dir.join("s61.c"), &emitted_s61).map_err(|e| e.to_string())?;
        fs::write(check_dir.join("s63.c"), &emitted_s63).map_err(|e| e.to_string())?;
        fs::write(check_dir.join("s65.c"), &emitted_s65).map_err(|e| e.to_string())?;
        fs::write(check_dir.join("s67.c"), &emitted_s67).map_err(|e| e.to_string())?;
        fs::write(check_dir.join("s68.c"), &emitted_s68).map_err(|e| e.to_string())?;
        fs::write(check_dir.join("s71.c"), &emitted_s71).map_err(|e| e.to_string())?;
        fs::write(check_dir.join("s75.c"), &emitted_s75).map_err(|e| e.to_string())?;
        fs::write(check_dir.join("s79.c"), &emitted_s79).map_err(|e| e.to_string())?;
        fs::write(check_dir.join("s84.c"), &emitted_s84).map_err(|e| e.to_string())?;
        fs::write(check_dir.join("s91.c"), &emitted_s91).map_err(|e| e.to_string())?;
        fs::write(check_dir.join("s92.c"), &emitted_s92).map_err(|e| e.to_string())?;
        fs::write(check_dir.join("s93.c"), &emitted_s93).map_err(|e| e.to_string())?;
        fs::write(check_dir.join("s101.c"), &emitted_s101).map_err(|e| e.to_string())?;
        fs::write(
            &harness,
            r#"
#include <stdint.h>
typedef struct { uint8_t is_ok; uint64_t val; } srx_res_t;
uint64_t host_bump(uint64_t x) { return x + 10ULL; }
uint64_t sn_add2(uint64_t a, uint64_t b);
uint64_t sn_sum_to(uint64_t n);
uint64_t sn_run(uint64_t a);
uint64_t sn_safe_inc(uint64_t x);
uint64_t sn_score(uint64_t n);
uint64_t sn_run_arr(uint32_t m, uint64_t k);
uint64_t sn_tally_odds(uint64_t n);
uint64_t sn_bit_mix(uint64_t n);
uint64_t sn_eval_wrap(uint64_t a, uint64_t b);
uint64_t sn_ring_total(uint64_t x);
uint64_t sn_mod_eval(uint64_t x);
uint64_t sn_multi_arr_eval(uint64_t x);
uint64_t sn_grade_opt(uint64_t x);
uint64_t sn_reexport_eval(uint64_t x);
uint64_t sn_tail_calc(uint64_t a);
uint64_t sn_ext_step(uint64_t x);
uint32_t sn_frame_score(uint8_t b);
uint64_t sn_pkt_eval(uint32_t op, uint64_t v);
uint64_t sn_compound_eval(uint64_t x);
uint64_t sn_repeat_mod(uint64_t x);
uint64_t sn_f9(uint64_t x);
srx_res_t sn_safe_div_req(uint64_t a, uint64_t b);
uint32_t sn_align_up_gt1(uint32_t off, uint32_t align);
uint32_t sn_if_expr_eval(uint32_t x, uint32_t y);
typedef struct { uint32_t x; uint32_t y; } srx_Pair_t;
typedef struct { uint8_t is_ok; srx_Pair_t val; uint64_t err; } srx_res_Pair_t;
typedef struct { uint32_t v; } srx_PairOpt_t;
typedef struct { uint8_t is_some; srx_PairOpt_t val; } srx_opt_PairOpt_t;
typedef struct { uint8_t is_some; uint64_t val; } srx_opt_t;
srx_res_Pair_t sn_make_pair(uint32_t a, uint32_t b);
srx_res_t sn_sum_pair_try(uint32_t a, uint32_t b);
srx_opt_PairOpt_t sn_opt_pair(uint32_t x);
srx_opt_t sn_opt_pair_val(uint32_t x);
uint32_t sn_shift_mod_bump(uint32_t x, uint32_t bit);
int64_t sn_signed_eval(int8_t a, int32_t b, int64_t c);
uint64_t sn_lif_eval(uint64_t x);
uint64_t sn_fborrow_eval(uint64_t x);
uint32_t sn_h_eval(uint32_t i, uint32_t g);
uint32_t sn_qm_eval(uint32_t x);
uint32_t sn_gen_eval(void);
uint32_t sn_unqual_match(uint32_t c);
uint64_t sn_dbl_pos(uint64_t a);
uint32_t sn_msg_eval(uint32_t k);
uint32_t sn_eval_iface(uint32_t k);
int main(void) {
    if (sn_add2(19ULL, 23ULL) != 42ULL) return 1;
    if (sn_sum_to(100ULL) != 5050ULL) return 2;
    if (sn_run(3ULL) != 6ULL) return 3;
    if (sn_run(7ULL) != 15ULL) return 4;
    if (sn_safe_inc(0ULL) != 7ULL) return 5;
    if (sn_safe_inc(5ULL) != 6ULL) return 6;
    if (sn_score(1ULL) != 10ULL) return 7;
    if (sn_score(5ULL) != 28ULL) return 8;
    if (sn_run_arr(0u, 10ULL) != 13ULL) return 9;
    if (sn_run_arr(1u, 10ULL) != 24ULL) return 10;
    if (sn_run_arr(9u, 10ULL) != 0ULL) return 11;
    if (sn_tally_odds(4ULL) != 42ULL) return 12;
    if (sn_tally_odds(10ULL) != 164ULL) return 13;
    if (sn_bit_mix(4ULL) != 15ULL) return 14;
    if (sn_bit_mix(6ULL) != 61ULL) return 15;
    if (sn_eval_wrap(20ULL, 4ULL) != 22ULL) return 16;
    if (sn_eval_wrap(20ULL, 0ULL) != 106ULL) return 17;
    if (sn_ring_total(10ULL) != 25ULL) return 18;
    if (sn_ring_total(7ULL) != 19ULL) return 19;
    if (sn_mod_eval(4ULL) != 18ULL) return 20;
    if (sn_mod_eval(9ULL) != 33ULL) return 21;
    if (sn_multi_arr_eval(5ULL) != 125ULL) return 22;
    if (sn_multi_arr_eval(30ULL) != 150ULL) return 23;
    if (sn_grade_opt(0ULL) != 7ULL) return 24;
    if (sn_grade_opt(3ULL) != 31ULL) return 25;
    if (sn_grade_opt(7ULL) != 108ULL) return 26;
    if (sn_grade_opt(12ULL) != 1001ULL) return 27;
    if (sn_reexport_eval(10ULL) != 22ULL) return 28;
    if (sn_reexport_eval(1ULL) != 13ULL) return 29;
    if (sn_tail_calc(5ULL) != 30ULL) return 30;
    if (sn_tail_calc(15ULL) != 26ULL) return 31;
    if (sn_ext_step(31ULL) != 42ULL) return 32;
    if (sn_frame_score(50u) != 156u) return 33;
    if (sn_frame_score(0u) != 0u) return 34;
    if (sn_frame_score(97u) != 6u) return 35;
    if (sn_pkt_eval(0u, 10ULL) != 12ULL) return 36;
    if (sn_pkt_eval(1u, 10ULL) != 22ULL) return 37;
    if (sn_compound_eval(4ULL) != 1ULL) return 38;
    if (sn_compound_eval(7ULL) != 6ULL) return 39;
    if (sn_repeat_mod(10ULL) != 258ULL) return 40;
    if (sn_repeat_mod(14ULL) != 255ULL) return 41;
    if (sn_f9(5ULL) != 15ULL) return 42;
    {
        srx_res_t ok_d = sn_safe_div_req(42ULL, 6ULL);
        srx_res_t err_d = sn_safe_div_req(42ULL, 0ULL);
        if (ok_d.is_ok != 1u || ok_d.val != 7ULL) return 43;
        if (err_d.is_ok != 0u || err_d.val != 0ULL) return 44;
    }
    if (sn_align_up_gt1(10u, 4u) != 12u) return 45;
    if (sn_align_up_gt1(10u, 1u) != 10u) return 46;
    if (sn_if_expr_eval(10u, 3u) != 12u) return 47;
    if (sn_if_expr_eval(5u, 5u) != 8u) return 48;
    if (sn_if_expr_eval(2u, 7u) != 8u) return 49;
    {
        srx_res_Pair_t mp_ok = sn_make_pair(3u, 4u);
        srx_res_Pair_t mp_err = sn_make_pair(100u, 4u);
        srx_res_t sp_ok = sn_sum_pair_try(3u, 4u);
        srx_res_t sp_e1 = sn_sum_pair_try(100u, 4u);
        srx_res_t sp_e2 = sn_sum_pair_try(3u, 100u);
        srx_opt_PairOpt_t op_n = sn_opt_pair(0u);
        srx_opt_PairOpt_t op_s = sn_opt_pair(7u);
        srx_opt_t ov_n = sn_opt_pair_val(0u);
        srx_opt_t ov_s = sn_opt_pair_val(7u);
        if (!mp_ok.is_ok || mp_ok.val.x != 3u || mp_ok.val.y != 4u) return 50;
        if (mp_err.is_ok || mp_err.err != 1ULL) return 51;
        if (!sp_ok.is_ok || sp_ok.val != 7ULL) return 52;
        if (sp_e1.is_ok || sp_e1.val != 1ULL) return 53;
        if (sp_e2.is_ok || sp_e2.val != 1ULL) return 54;
        if (op_n.is_some) return 55;
        if (!op_s.is_some || op_s.val.v != 12u) return 56;
        if (ov_n.is_some) return 57;
        if (!ov_s.is_some || ov_s.val != 12ULL) return 58;
    }
    if (sn_shift_mod_bump(5u, 3u) != 9u) return 59;
    if (sn_shift_mod_bump(5u, 20u) != 0u) return 60;
    if (sn_signed_eval(10, 4, 2) != 9) return 61;
    if (sn_signed_eval(-10, 4, 2) != 15) return 62;
    if (sn_signed_eval(1, -20, 5) != 27) return 63;
    if (sn_lif_eval(0ULL) != 0ULL) return 64;
    if (sn_lif_eval(3ULL) != 6ULL) return 65;
    if (sn_lif_eval(10ULL) != 17ULL) return 66;
    if (sn_fborrow_eval(41ULL) != 42ULL) return 67;
    if (sn_h_eval(7u, 3u) != 10u) return 68;
    if (sn_h_eval(7u, 0u) != 99u) return 69;
    if (sn_qm_eval(42u) != 42u) return 70;
    if (sn_gen_eval() != 16u) return 71;
    if (sn_unqual_match(0u) != 10u) return 72;
    if (sn_unqual_match(1u) != 20u) return 73;
    if (sn_unqual_match(2u) != 0u) return 74;
    if (sn_dbl_pos(5ULL) != 10ULL) return 75;
    if (sn_dbl_pos(0ULL) != 0ULL) return 76;
    if (sn_msg_eval(0u) != 1u) return 77;
    if (sn_msg_eval(1u) != 15u) return 78;
    if (sn_msg_eval(2u) != 12u) return 79;
    if (sn_eval_iface(0u) != 87u) return 80;
    if (sn_eval_iface(1u) != 78u) return 81;
    return 0;
}
"#,
        )
        .map_err(|e| e.to_string())?;
        let check_bin = check_dir.join(if is_msvc { "exec.exe" } else { "exec" });
        compile_c11(
            &cc,
            is_msvc,
            &check_dir,
            &check_dir,
            &[
                "s1.c",
                "s2.c",
                "s3.c",
                "s8.c",
                "s11.c",
                "s14.c",
                "s17.c",
                "s21.c",
                "s22.c",
                "s26.c",
                "s27.c",
                "s31.c",
                "s32.c",
                "s33.c",
                "s36.c",
                "s37.c",
                "s42.c",
                "s43.c",
                "s44.c",
                "s47.c",
                "s48.c",
                "s49.c",
                "s51.c",
                "s53.c",
                "s54.c",
                "s55.c",
                "s57.c",
                "s58.c",
                "s59.c",
                "s61.c",
                "s63.c",
                "s65.c",
                "s67.c",
                "s68.c",
                "s71.c",
                "s75.c",
                "harness.c",
            ],
            &check_bin,
            true,
        )?;
        let exec = Command::new(&check_bin)
            .output()
            .map_err(|e| format!("run emitted c11: {e}"))?;
        assert!(
            exec.status.success(),
            "emitted C11 execution failed ({:?}): {}",
            exec.status.code(),
            String::from_utf8_lossy(&exec.stderr)
        );
        let s79_harness = check_dir.join("s79_harness.c");
        fs::write(
            &s79_harness,
            r#"
#include <stdint.h>
uint32_t sn_eval_bounded(uint32_t s);
int main(void) {
    if (sn_eval_bounded(1u) != 58u) return 82;
    if (sn_eval_bounded(2u) != 112u) return 83;
    return 0;
}
"#,
        )
        .map_err(|e| e.to_string())?;
        let s79_bin = check_dir.join(if is_msvc { "exec_s79.exe" } else { "exec_s79" });
        compile_c11(
            &cc,
            is_msvc,
            &check_dir,
            &check_dir,
            &["s79.c", "s79_harness.c"],
            &s79_bin,
            true,
        )?;
        let exec_s79 = Command::new(&s79_bin)
            .output()
            .map_err(|e| format!("run emitted s79 c11: {e}"))?;
        assert!(
            exec_s79.status.success(),
            "emitted s79 C11 execution failed ({:?}): {}",
            exec_s79.status.code(),
            String::from_utf8_lossy(&exec_s79.stderr)
        );
        let s84_harness = check_dir.join("s84_harness.c");
        fs::write(
            &s84_harness,
            r#"
#include <stdint.h>
typedef struct { uint32_t handle; uint32_t offset; uint32_t len; uint32_t reserved; } srx_slice_t;
uint64_t lock_acq(void) { return 1ULL; }
void unlock(uint64_t g) { (void)g; }
uint32_t io_tick(void) { return 77u; }
uint32_t sn_str_len_sum(srx_slice_t s);
float sn_add_f32(float a, float b);
double sn_add_f64(double a, double b);
uint32_t sn_safe_lock_io(void);
int main(void) {
    if (sn_str_len_sum((srx_slice_t){0u, 0u, 4u, 0u}) != 12u) return 84;
    if (sn_add_f32(1.5f, 2.25f) != 3.75f) return 85;
    if (sn_add_f64(2.5, 4.5) != 7.0) return 86;
    if (sn_safe_lock_io() != 77u) return 87;
    return 0;
}
"#,
        )
        .map_err(|e| e.to_string())?;
        let s84_bin = check_dir.join(if is_msvc { "exec_s84.exe" } else { "exec_s84" });
        compile_c11(
            &cc,
            is_msvc,
            &check_dir,
            &check_dir,
            &["s84.c", "s84_harness.c"],
            &s84_bin,
            true,
        )?;
        let exec_s84 = Command::new(&s84_bin)
            .output()
            .map_err(|e| format!("run emitted s84 c11: {e}"))?;
        assert!(
            exec_s84.status.success(),
            "emitted s84 C11 execution failed ({:?}): {}",
            exec_s84.status.code(),
            String::from_utf8_lossy(&exec_s84.stderr)
        );
        let s91_harness = check_dir.join("s91_harness.c");
        fs::write(
            &s91_harness,
            r#"
#include <stdint.h>
uint32_t io_step(uint32_t v) { return v * 2u + 1u; }
uint32_t sn_yield_pipeline(uint32_t x);
uint32_t sn_yield_branch(uint32_t x);
int main(void) {
    if (sn_yield_pipeline(3u) != 26u) return 91;
    if (sn_yield_branch(2u) != 11u) return 92;
    if (sn_yield_branch(6u) != 37u) return 93;
    return 0;
}
"#,
        )
        .map_err(|e| e.to_string())?;
        let s91_bin = check_dir.join(if is_msvc { "exec_s91.exe" } else { "exec_s91" });
        compile_c11(
            &cc,
            is_msvc,
            &check_dir,
            &check_dir,
            &["s91.c", "s91_harness.c"],
            &s91_bin,
            true,
        )?;
        let exec_s91 = Command::new(&s91_bin)
            .output()
            .map_err(|e| format!("run emitted s91 c11: {e}"))?;
        assert!(
            exec_s91.status.success(),
            "emitted s91 C11 execution failed ({:?}): {}",
            exec_s91.status.code(),
            String::from_utf8_lossy(&exec_s91.stderr)
        );
        let s92_harness = check_dir.join("s92_harness.c");
        fs::write(
            &s92_harness,
            r#"
#include <stdint.h>
uint32_t io_bump(uint32_t v) { return v + 10u; }
uint32_t sn_yield_checked(uint32_t x);
int main(void) {
    if (sn_yield_checked(0u) != 0u) return 94;
    if (sn_yield_checked(5u) != 15u) return 95;
    return 0;
}
"#,
        )
        .map_err(|e| e.to_string())?;
        let s92_bin = check_dir.join(if is_msvc { "exec_s92.exe" } else { "exec_s92" });
        compile_c11(
            &cc,
            is_msvc,
            &check_dir,
            &check_dir,
            &["s92.c", "s92_harness.c"],
            &s92_bin,
            true,
        )?;
        let exec_s92 = Command::new(&s92_bin)
            .output()
            .map_err(|e| format!("run emitted s92 c11: {e}"))?;
        assert!(
            exec_s92.status.success(),
            "emitted s92 C11 execution failed ({:?}): {}",
            exec_s92.status.code(),
            String::from_utf8_lossy(&exec_s92.stderr)
        );
        let s93_harness = check_dir.join("s93_harness.c");
        fs::write(
            &s93_harness,
            r#"
#include <stdint.h>
uint8_t srx_sn_ct_eq(uint64_t a, uint64_t b) { return a == b ? 1u : 0u; }
uint8_t sn_cmp_secret(uint64_t a, uint64_t b);
uint64_t sn_pass_secret(uint64_t a);
int main(void) {
    if (sn_cmp_secret(42ULL, 42ULL) != 1u) return 96;
    if (sn_cmp_secret(42ULL, 99ULL) != 0u) return 97;
    if (sn_pass_secret(123ULL) != 123ULL) return 98;
    return 0;
}
"#,
        )
        .map_err(|e| e.to_string())?;
        let s93_bin = check_dir.join(if is_msvc { "exec_s93.exe" } else { "exec_s93" });
        compile_c11(
            &cc,
            is_msvc,
            &check_dir,
            &check_dir,
            &["s93.c", "s93_harness.c"],
            &s93_bin,
            true,
        )?;
        let exec_s93 = Command::new(&s93_bin)
            .output()
            .map_err(|e| format!("run emitted s93 c11: {e}"))?;
        assert!(
            exec_s93.status.success(),
            "emitted s93 C11 execution failed ({:?}): {}",
            exec_s93.status.code(),
            String::from_utf8_lossy(&exec_s93.stderr)
        );
        let s101_harness = check_dir.join("s101_harness.c");
        fs::write(
            &s101_harness,
            r#"
#include <stdint.h>
uint32_t sn_req_trap_add(uint32_t x, uint32_t y);
int main(void) {
    if (sn_req_trap_add(5u, 10u) != 15u) return 99;
    if (sn_req_trap_add(1u, 99u) != 100u) return 100;
    return 0;
}
"#,
        )
        .map_err(|e| e.to_string())?;
        let s101_bin = check_dir.join(if is_msvc {
            "exec_s101.exe"
        } else {
            "exec_s101"
        });
        compile_c11(
            &cc,
            is_msvc,
            &check_dir,
            &check_dir,
            &["s101.c", "s101_harness.c"],
            &s101_bin,
            true,
        )?;
        let exec_s101 = Command::new(&s101_bin)
            .output()
            .map_err(|e| format!("run emitted s101 c11: {e}"))?;
        assert!(
            exec_s101.status.success(),
            "emitted s101 C11 execution failed ({:?}): {}",
            exec_s101.status.code(),
            String::from_utf8_lossy(&exec_s101.stderr)
        );

        // 3b. Verbatim self-compilation of live wave4/selfhost/src/lex.sn core items.
        let lex_path = src_dir.join("lex.sn");
        let lex_src = fs::read_to_string(&lex_path).map_err(|e| format!("read lex.sn: {e}"))?;
        let lex_core = extract_lex_core_verbatim(&lex_src)?;
        assert!(
            lex_core.len() < 4096,
            "extracted lex_core.sn exceeds SRC_CAP=4096: {} B",
            lex_core.len()
        );
        let lex_core_in = check_dir.join("lex_core.sn");
        let lex_core_c1 = check_dir.join("stage2_lex_core_1.c");
        let lex_core_c2 = check_dir.join("stage2_lex_core_2.c");
        fs::write(&lex_core_in, &lex_core).map_err(|e| e.to_string())?;
        for out_c in [&lex_core_c1, &lex_core_c2] {
            let r = Command::new(&bin)
                .args(["--compile-file"])
                .arg(&lex_core_in)
                .arg(out_c)
                .output()
                .map_err(|e| format!("run stage2 --compile-file: {e}"))?;
            assert!(
                r.status.success(),
                "stage2 --compile-file lex_core.sn failed ({:?}): {}",
                r.status.code(),
                String::from_utf8_lossy(&r.stderr)
            );
        }
        let c1_bytes = fs::read(&lex_core_c1).map_err(|e| e.to_string())?;
        let c2_bytes = fs::read(&lex_core_c2).map_err(|e| e.to_string())?;
        assert_eq!(
            srx_sn::sha256::sha256_hex(&c1_bytes),
            srx_sn::sha256::sha256_hex(&c2_bytes),
            "non-deterministic SHA-256 on repeated stage2 compile of lex_core.sn"
        );
        let lex_harness = check_dir.join("lex_core_harness.c");
        fs::write(
            &lex_harness,
            r#"
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
typedef struct srx_SrcBuf {
    uint8_t bytes[4096];
    uint32_t len;
} srx_SrcBuf_t;
typedef struct srx_TokBuf {
    uint32_t kinds[1024];
    uint32_t starts[1024];
    uint32_t lens[1024];
    uint64_t hashes[1024];
    uint64_t vals[1024];
    uint32_t count;
} srx_TokBuf_t;
void sn_src_push(srx_SrcBuf_t *s, uint8_t b);
uint64_t sn_m61_hash_step(uint64_t acc, uint64_t byte);
uint8_t sn_is_ws(uint8_t b);
uint8_t sn_is_digit(uint8_t b);
uint32_t sn_hex_digit_val(uint8_t b);
uint8_t sn_is_alpha(uint8_t b);
uint8_t sn_is_alnum(uint8_t b);
uint8_t sn_is_forbidden_kw(uint32_t len, uint64_t h);
uint8_t sn_match_bytes2(const srx_SrcBuf_t *s, uint32_t st, uint32_t len, uint8_t c0, uint8_t c1);
uint8_t sn_is_no_trap_ident(uint32_t len, uint64_t h);
uint8_t sn_is_trusted_extern_ident(uint32_t len, uint64_t h);
uint8_t sn_is_allow_secret_ident(uint32_t len, uint64_t h);
uint8_t sn_is_crypto_leaf_ident(uint32_t len, uint64_t h);
uint32_t sn_effect_bit_for_ident(uint32_t len, uint64_t h);
uint32_t sn_push_tok(srx_TokBuf_t *t, uint32_t kind, uint32_t start, uint32_t len, uint64_t h, uint64_t val);
static uint64_t hash_str(const char *s) {
    uint64_t h = 0ULL;
    size_t i = 0u;
    size_t n = strlen(s);
    while (i < n) {
        h = sn_m61_hash_step(h, (uint64_t)(unsigned char)s[i]);
        i += 1u;
    }
    return h;
}
int main(void) {
    srx_SrcBuf_t *src = (srx_SrcBuf_t *)calloc(1u, sizeof(*src));
    srx_TokBuf_t *tok = (srx_TokBuf_t *)calloc(1u, sizeof(*tok));
    if (!src || !tok) { free(src); free(tok); return 1; }
    if (!sn_is_ws(' ') || !sn_is_ws('\t') || !sn_is_ws('\n') || sn_is_ws('x')) return 2;
    if (!sn_is_digit('0') || !sn_is_digit('9') || sn_is_digit('a')) return 3;
    if (sn_hex_digit_val('0') != 0ULL || sn_hex_digit_val('f') != 15ULL || sn_hex_digit_val('F') != 15ULL || sn_hex_digit_val('z') != 255ULL) return 4;
    if (!sn_is_alpha('a') || !sn_is_alpha('Z') || !sn_is_alpha('_') || sn_is_alpha('5')) return 5;
    if (!sn_is_alnum('5') || !sn_is_alnum('k') || sn_is_alnum('-')) return 6;
    if (!sn_is_no_trap_ident(7ULL, hash_str("no_trap"))) return 7;
    if (!sn_is_trusted_extern_ident(14ULL, hash_str("trusted_extern"))) return 8;
    if (!sn_is_allow_secret_ident(12ULL, hash_str("allow_secret"))) return 9;
    if (!sn_is_crypto_leaf_ident(11ULL, hash_str("crypto_leaf"))) return 10;
    if (!sn_is_forbidden_kw(5ULL, hash_str("async")) || sn_is_forbidden_kw(7ULL, hash_str("no_trap"))) return 11;
    if (sn_effect_bit_for_ident(5ULL, hash_str("Alloc")) != 1ULL) return 12;
    if (sn_effect_bit_for_ident(8ULL, hash_str("BlockFfi")) != 2ULL) return 13;
    if (sn_effect_bit_for_ident(7ULL, hash_str("Entropy")) != 4ULL) return 14;
    if (sn_effect_bit_for_ident(2ULL, hash_str("Io")) != 8ULL) return 15;
    if (sn_effect_bit_for_ident(6ULL, hash_str("PqcKem")) != 16ULL) return 16;
    if (sn_effect_bit_for_ident(7ULL, hash_str("PqcSign")) != 32ULL) return 17;
    if (sn_effect_bit_for_ident(4ULL, hash_str("Task")) != 64ULL) return 18;
    if (sn_effect_bit_for_ident(5ULL, hash_str("Timer")) != 128ULL) return 19;
    if (sn_effect_bit_for_ident(7ULL, hash_str("Unknown")) != 0ULL) return 20;
    sn_src_push(src, 'f');
    sn_src_push(src, 'n');
    if (src->len != 2ULL || !sn_match_bytes2(src, 0ULL, 2ULL, 'f', 'n')) return 21;
    if (sn_push_tok(tok, 4ULL, 0ULL, 2ULL, hash_str("fn"), 0ULL) != 0ULL) return 22;
    if (tok->count != 1ULL || tok->kinds[0] != 4ULL || tok->lens[0] != 2ULL) return 23;
    free(src);
    free(tok);
    return 0;
}
"#,
        )
        .map_err(|e| e.to_string())?;
        let lex_bin = check_dir.join(if is_msvc {
            "lex_core_exec.exe"
        } else {
            "lex_core_exec"
        });
        compile_c11(
            &cc,
            is_msvc,
            &check_dir,
            &check_dir,
            &["stage2_lex_core_1.c", "lex_core_harness.c"],
            &lex_bin,
            true,
        )?;
        let lex_exec = Command::new(&lex_bin)
            .output()
            .map_err(|e| format!("run lex_core exec: {e}"))?;
        assert!(
            lex_exec.status.success(),
            "self-compiled lex_core.sn C11 execution failed ({:?}): {}",
            lex_exec.status.code(),
            String::from_utf8_lossy(&lex_exec.stderr)
        );

        // 3c. 100% verbatim self-compilation of stdlib/sn-base/src/math.sn.
        let math_path = manifest_dir.join("../../stdlib/sn-base/src/math.sn");
        let math_c1 = check_dir.join("stage2_math_1.c");
        let math_c2 = check_dir.join("stage2_math_2.c");
        for out_c in [&math_c1, &math_c2] {
            let r = Command::new(&bin)
                .args(["--compile-file"])
                .arg(&math_path)
                .arg(out_c)
                .output()
                .map_err(|e| format!("run stage2 --compile-file math.sn: {e}"))?;
            assert!(
                r.status.success(),
                "stage2 --compile-file math.sn failed ({:?}): {}",
                r.status.code(),
                String::from_utf8_lossy(&r.stderr)
            );
        }
        let mc1 = fs::read(&math_c1).map_err(|e| e.to_string())?;
        let mc2 = fs::read(&math_c2).map_err(|e| e.to_string())?;
        assert_eq!(
            srx_sn::sha256::sha256_hex(&mc1),
            srx_sn::sha256::sha256_hex(&mc2),
            "non-deterministic SHA-256 on repeated stage2 compile of math.sn"
        );
        let math_harness = check_dir.join("math_harness.c");
        fs::write(
            &math_harness,
            r#"
#include <stdint.h>
typedef struct { uint8_t is_ok; uint64_t val; } srx_res_t;
srx_res_t sn_trap_add_u64(uint64_t a, uint64_t b);
srx_res_t sn_trap_sub_u64(uint64_t a, uint64_t b);
srx_res_t sn_trap_mul_u64(uint64_t a, uint64_t b);
srx_res_t sn_trap_div_u64(uint64_t a, uint64_t b);
srx_res_t sn_trap_rem_u64(uint64_t a, uint64_t b);
uint64_t sn_wrap_add_u64(uint64_t a, uint64_t b);
uint64_t sn_wrap_sub_u64(uint64_t a, uint64_t b);
uint64_t sn_wrap_mul_u64(uint64_t a, uint64_t b);
uint32_t sn_saturating_add_u32(uint32_t a, uint32_t b);
uint32_t sn_saturating_sub_u32(uint32_t a, uint32_t b);
int main(void) {
    uint64_t umax = 18446744073709551615ULL;
    uint32_t u32m = 4294967295u;
    srx_res_t r;
    r = sn_trap_add_u64(10ULL, 32ULL);
    if (!r.is_ok || r.val != 42ULL) return 1;
    r = sn_trap_add_u64(umax, 1ULL);
    if (r.is_ok || r.val != 0ULL) return 2;
    r = sn_trap_sub_u64(50ULL, 8ULL);
    if (!r.is_ok || r.val != 42ULL) return 3;
    r = sn_trap_sub_u64(7ULL, 8ULL);
    if (r.is_ok || r.val != 1ULL) return 4;
    r = sn_trap_mul_u64(6ULL, 7ULL);
    if (!r.is_ok || r.val != 42ULL) return 5;
    r = sn_trap_mul_u64(umax, 2ULL);
    if (r.is_ok || r.val != 2ULL) return 6;
    r = sn_trap_mul_u64(umax, 0ULL);
    if (!r.is_ok || r.val != 0ULL) return 7;
    r = sn_trap_div_u64(84ULL, 2ULL);
    if (!r.is_ok || r.val != 42ULL) return 8;
    r = sn_trap_div_u64(84ULL, 0ULL);
    if (r.is_ok || r.val != 3ULL) return 9;
    r = sn_trap_rem_u64(47ULL, 5ULL);
    if (!r.is_ok || r.val != 2ULL) return 10;
    r = sn_trap_rem_u64(47ULL, 0ULL);
    if (r.is_ok || r.val != 3ULL) return 11;
    if (sn_wrap_add_u64(umax, 2ULL) != 1ULL) return 12;
    if (sn_wrap_sub_u64(0ULL, 1ULL) != umax) return 13;
    if (sn_wrap_mul_u64(6ULL, 7ULL) != 42ULL) return 14;
    if (sn_saturating_add_u32(u32m, 5u) != u32m) return 15;
    if (sn_saturating_add_u32(10u, 32u) != 42u) return 16;
    if (sn_saturating_sub_u32(3u, 5u) != 0u) return 17;
    if (sn_saturating_sub_u32(50u, 8u) != 42u) return 18;
    return 0;
}
"#,
        )
        .map_err(|e| e.to_string())?;
        let math_bin = check_dir.join(if is_msvc {
            "math_exec.exe"
        } else {
            "math_exec"
        });
        compile_c11(
            &cc,
            is_msvc,
            &check_dir,
            &check_dir,
            &["stage2_math_1.c", "math_harness.c"],
            &math_bin,
            true,
        )?;
        let math_exec = Command::new(&math_bin)
            .output()
            .map_err(|e| format!("run math exec: {e}"))?;
        assert!(
            math_exec.status.success(),
            "self-compiled math.sn C11 execution failed ({:?}): {}",
            math_exec.status.code(),
            String::from_utf8_lossy(&math_exec.stderr)
        );

        // 3d. 100% verbatim self-compilation of crates/srx-sn/wave4/stage2/cas.sn.
        let cas_path = manifest_dir.join("../../wave4/stage2/cas.sn");
        let cas_c1 = check_dir.join("stage2_cas_1.c");
        let cas_c2 = check_dir.join("stage2_cas_2.c");
        for out_c in [&cas_c1, &cas_c2] {
            let r = Command::new(&bin)
                .args(["--compile-file"])
                .arg(&cas_path)
                .arg(out_c)
                .output()
                .map_err(|e| format!("run stage2 --compile-file cas.sn: {e}"))?;
            assert!(
                r.status.success(),
                "stage2 --compile-file cas.sn failed ({:?}): {}",
                r.status.code(),
                String::from_utf8_lossy(&r.stderr)
            );
        }
        let cc1 = fs::read(&cas_c1).map_err(|e| e.to_string())?;
        let cc2 = fs::read(&cas_c2).map_err(|e| e.to_string())?;
        assert_eq!(
            srx_sn::sha256::sha256_hex(&cc1),
            srx_sn::sha256::sha256_hex(&cc2),
            "non-deterministic SHA-256 on repeated stage2 compile of cas.sn"
        );
        let cas_harness = check_dir.join("cas_harness.c");
        fs::write(
            &cas_harness,
            r#"
#include <stdint.h>
typedef struct srx_CasLeasePod {
    uint64_t prompt_epoch;
    uint32_t fn_index;
    uint32_t pad0;
    uint64_t body_hash64;
    uint64_t sig_hash64;
    uint64_t file_hash64;
} srx_CasLeasePod_t;
typedef struct srx_CasDiagPolicyPod {
    uint32_t fix_kind;
    uint8_t auto_fixable;
    uint8_t requires_human_approval;
    uint16_t pad0;
} srx_CasDiagPolicyPod_t;
uint32_t sn_cas_max_batch_fns(void);
uint64_t sn_cas_max_cache_bytes(void);
uint32_t sn_cas_validate_batch_len(uint32_t batch_len);
uint32_t sn_cas_check_lease(srx_CasLeasePod_t lease, uint64_t expect_epoch, uint64_t expect_body, uint64_t expect_sig, uint64_t expect_file);
uint8_t sn_cas_needs_eviction(uint64_t total_bytes, uint64_t max_bytes);
uint64_t sn_cas_evict_bytes(uint64_t total_bytes, uint64_t entry_bytes);
srx_CasDiagPolicyPod_t sn_cas_fix_policy(uint32_t fix_kind);
uint32_t sn_cas_exit_code_for_status(uint32_t status);
int main(void) {
    srx_CasLeasePod_t lease = { 7ULL, 1u, 0u, 11ULL, 22ULL, 33ULL };
    srx_CasDiagPolicyPod_t pol;
    if (sn_cas_max_batch_fns() != 4u) return 1;
    if (sn_cas_max_cache_bytes() != 52428800ULL) return 2;
    if (sn_cas_validate_batch_len(4u) != 0u) return 3;
    if (sn_cas_validate_batch_len(5u) != 5u) return 4;
    if (sn_cas_check_lease(lease, 7ULL, 11ULL, 22ULL, 33ULL) != 0u) return 5;
    if (sn_cas_check_lease(lease, 8ULL, 11ULL, 22ULL, 33ULL) != 1u) return 6;
    if (sn_cas_check_lease(lease, 7ULL, 99ULL, 22ULL, 33ULL) != 2u) return 7;
    if (sn_cas_check_lease(lease, 7ULL, 11ULL, 99ULL, 33ULL) != 3u) return 8;
    if (sn_cas_check_lease(lease, 7ULL, 11ULL, 22ULL, 99ULL) != 4u) return 9;
    if (!sn_cas_needs_eviction(101ULL, 100ULL) || sn_cas_needs_eviction(100ULL, 100ULL)) return 10;
    if (sn_cas_evict_bytes(100ULL, 30ULL) != 70ULL || sn_cas_evict_bytes(20ULL, 30ULL) != 0ULL) return 11;
    pol = sn_cas_fix_policy(0u);
    if (!pol.auto_fixable || pol.requires_human_approval) return 12;
    pol = sn_cas_fix_policy(2u);
    if (pol.auto_fixable || !pol.requires_human_approval) return 13;
    pol = sn_cas_fix_policy(3u);
    if (pol.auto_fixable || pol.requires_human_approval) return 14;
    if (sn_cas_exit_code_for_status(0u) != 0u) return 15;
    if (sn_cas_exit_code_for_status(2u) != 2u) return 16;
    if (sn_cas_exit_code_for_status(6u) != 1u) return 17;
    return 0;
}
"#,
        )
        .map_err(|e| e.to_string())?;
        let cas_bin = check_dir.join(if is_msvc { "cas_exec.exe" } else { "cas_exec" });
        compile_c11(
            &cc,
            is_msvc,
            &check_dir,
            &check_dir,
            &["stage2_cas_1.c", "cas_harness.c"],
            &cas_bin,
            true,
        )?;
        let cas_exec = Command::new(&cas_bin)
            .output()
            .map_err(|e| format!("run cas exec: {e}"))?;
        assert!(
            cas_exec.status.success(),
            "self-compiled cas.sn C11 execution failed ({:?}): {}",
            cas_exec.status.code(),
            String::from_utf8_lossy(&cas_exec.stderr)
        );
    }

    // 4. Backend Tier 2: wasm32 / WASI 0.3 parity & exact (code, len, m61_digest) match vs Tier 1.
    let wasm_art = srx_sn::wasm::emit_wasm(&ir_mod, "stage2_core")
        .map_err(|e| format!("emit_wasm stage2_core: {e:?}"))?;
    assert!(wasm_art.wasm_bytes.starts_with(b"\0asm\x01\0\0\0"));
    assert!(
        wasm_art.wasm_bytes.len() <= 256 * 1024,
        "stage2_core.wasm exceeded 256 KiB budget: {} B",
        wasm_art.wasm_bytes.len()
    );

    if Command::new("node").arg("--version").output().is_ok() {
        let wasm_path = dir.join("stage2_core.wasm");
        fs::write(&wasm_path, &wasm_art.wasm_bytes).map_err(|e| e.to_string())?;
        let wasm_json_path = wasm_path
            .display()
            .to_string()
            .replace('\\', "\\\\")
            .replace('"', "\\\"");
        let js = format!(
            "const fs=require('fs');const b=fs.readFileSync(\"{wasm_json_path}\");if(!WebAssembly.validate(b))process.exit(2);const i=new WebAssembly.Instance(new WebAssembly.Module(b),{{}});const e=i.exports;if(e.selfhost_parity_suite()!==0)process.exit(3);for(let id=1;id<=108;id++){{console.log(e.stage2_sample_compile_code(id)+','+e.stage2_sample_out_len(id)+','+e.stage2_sample_out_digest(id).toString());}}"
        );
        let out = Command::new("node")
            .args(["-e", &js])
            .output()
            .map_err(|e| format!("spawn node: {e}"))?;
        assert!(
            out.status.success(),
            "WASM stage2_core failed ({:?}): {}",
            out.status.code(),
            String::from_utf8_lossy(&out.stderr)
        );
        if !c11_digests.is_empty() {
            let mut wasm_digests: Vec<(u32, u32, u64)> = Vec::new();
            for line in String::from_utf8_lossy(&out.stdout).lines() {
                let mut parts = line.split(',');
                let code = parts
                    .next()
                    .ok_or("missing wasm code")?
                    .parse::<u32>()
                    .map_err(|e| e.to_string())?;
                let len = parts
                    .next()
                    .ok_or("missing wasm len")?
                    .parse::<u32>()
                    .map_err(|e| e.to_string())?;
                let dig = parts
                    .next()
                    .ok_or("missing wasm digest")?
                    .parse::<u64>()
                    .map_err(|e| e.to_string())?;
                wasm_digests.push((code, len, dig));
            }
            assert_eq!(
                wasm_digests, c11_digests,
                "Stage 2a (C11) vs Stage 2b (WASM) emitted C11 parity mismatch"
            );
        }
    }

    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

fn replace_exact_once(src: &mut String, from: &str, to: &str, label: &str) -> Result<(), String> {
    let count = src.matches(from).count();
    if count != 1 {
        return Err(format!(
            "expected exactly 1 occurrence of '{from}' ({label}), found {count}"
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

#[test]
fn selfhost_stage2_host_compiles_entire_lex_sn_and_matches_stage1_tokens() -> Result<(), String> {
    let Some((cc, is_msvc)) = detect_c11_cc() else {
        return Ok(());
    };
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let live_pkg_dir = manifest_dir.join("../../wave4/selfhost");
    let live_src_dir = live_pkg_dir.join("src");
    let live_lex_src =
        fs::read_to_string(live_src_dir.join("lex.sn")).map_err(|e| format!("read lex.sn: {e}"))?;
    assert!(
        live_lex_src.len() < 32768,
        "live lex.sn exceeds host SRC_CAP=32768: {} B",
        live_lex_src.len()
    );

    let dir = temp_dir("full_lex");
    let host_pkg_dir = dir.join("stage2_host");
    let host_src_dir = host_pkg_dir.join("src");
    fs::create_dir_all(&host_src_dir).map_err(|e| e.to_string())?;
    fs::write(
        host_pkg_dir.join("sn.toml"),
        "[package]\nname = \"stage2_host\"\nversion = \"0.4.0\"\nentry = \"src/lib.sn\"\n\n[dependencies]\n",
    )
    .map_err(|e| e.to_string())?;

    // Derive Host-scale stage2_host directly from live wave4/selfhost sources (zero duplicated logic).
    let mut host_lex = live_lex_src.clone();
    replace_exact_once(
        &mut host_lex,
        "pub const SRC_CAP: U32 = 4096",
        "pub const SRC_CAP: U32 = 32768",
        "SRC_CAP",
    )?;
    replace_exact_once(
        &mut host_lex,
        "bytes: [U8; 4096]",
        "bytes: [U8; 32768]",
        "SrcBuf.bytes",
    )?;
    replace_exact_once(
        &mut host_lex,
        "bytes: [0; 4096]",
        "bytes: [0; 32768]",
        "src_new",
    )?;
    replace_exact_once(
        &mut host_lex,
        "pub const TOK_CAP: U32 = 1024",
        "pub const TOK_CAP: U32 = 12288",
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
            &format!("{name}: [{ty}; 12288]"),
            name,
        )?;
        replace_exact_once(
            &mut host_lex,
            &format!("{name}: [0; 1024]"),
            &format!("{name}: [0; 12288]"),
            name,
        )?;
    }

    let mut host_parse = fs::read_to_string(live_src_dir.join("parse.sn"))
        .map_err(|e| format!("read parse.sn: {e}"))?;
    scale_ast_group(
        &mut host_parse,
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
        64,
    )?;
    scale_ast_group(
        &mut host_parse,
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
        128,
    )?;
    scale_ast_group(
        &mut host_parse,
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
        128,
    )?;
    scale_ast_group(
        &mut host_parse,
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
        128,
    )?;
    scale_ast_group(
        &mut host_parse,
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
        96,
    )?;
    scale_ast_group(
        &mut host_parse,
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
        256,
    )?;
    scale_ast_group(
        &mut host_parse,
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
        128,
    )?;
    scale_ast_group(
        &mut host_parse,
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
        1536,
    )?;
    scale_ast_group(
        &mut host_parse,
        "INIT_CAP",
        &[
            ("si_name_st", "U32", "0"),
            ("si_name_ln", "U32", "0"),
            ("si_name_h", "U64", "0"),
            ("si_expr", "U32", "0"),
        ],
        64,
        512,
    )?;
    scale_ast_group(
        &mut host_parse,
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
        4096,
    )?;
    scale_ast_group(
        &mut host_parse,
        "CALL_ARG_CAP",
        &[("ca_expr", "U32", "0")],
        256,
        1024,
    )?;
    scale_ast_group(
        &mut host_parse,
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
        128,
    )?;
    scale_ast_group(
        &mut host_parse,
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
    )?;
    scale_ast_group(
        &mut host_parse,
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
        128,
    )?;

    let mut host_emit = fs::read_to_string(live_src_dir.join("emit.sn"))
        .map_err(|e| format!("read emit.sn: {e}"))?;
    replace_exact_once(
        &mut host_emit,
        "pub const OUT_CAP: U32 = 16384",
        "pub const OUT_CAP: U32 = 196608",
        "OUT_CAP",
    )?;
    replace_exact_once(
        &mut host_emit,
        "bytes: [U8; 16384]",
        "bytes: [U8; 196608]",
        "OutBuf.bytes",
    )?;
    replace_exact_once(
        &mut host_emit,
        "bytes: [0; 16384]",
        "bytes: [0; 196608]",
        "out_new",
    )?;

    let host_check = fs::read_to_string(live_src_dir.join("check.sn"))
        .map_err(|e| format!("read check.sn: {e}"))?;
    let host_lib = "\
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
    fs::write(host_src_dir.join("lex.sn"), &host_lex).map_err(|e| e.to_string())?;
    fs::write(host_src_dir.join("parse.sn"), &host_parse).map_err(|e| e.to_string())?;
    fs::write(host_src_dir.join("check.sn"), &host_check).map_err(|e| e.to_string())?;
    fs::write(host_src_dir.join("emit.sn"), &host_emit).map_err(|e| e.to_string())?;
    fs::write(host_src_dir.join("lib.sn"), host_lib).map_err(|e| e.to_string())?;

    let (_loaded, ir_mod) = srx_sn::pkg::check_package_with_profile(
        &host_pkg_dir.join("sn.toml"),
        srx_sn::ir::TargetProfile::HostOsSlab,
    )
    .map_err(|e| format!("check stage2_host: {e:?}"))?;

    let out_dir = dir.join("c11");
    let abi_dir = out_dir.join("abi");
    let c11_art = srx_sn::c11::emit_c11(&ir_mod, "stage2_host")
        .map_err(|e| format!("emit_c11 stage2_host: {e:?}"))?;
    srx_sn::c11::write_artifacts(&c11_art, &out_dir, &abi_dir, "stage2_host")?;

    let driver = out_dir.join("driver.c");
    fs::write(
        &driver,
        r#"
#define _CRT_SECURE_NO_WARNINGS 1
#include "stage2_host.h"
#include <stdio.h>
#include <stdlib.h>

int main(int argc, char **argv) {
    if (argc != 3) return 1;
    srx_lex__SrcBuf_t *src = (srx_lex__SrcBuf_t *)calloc(1u, sizeof(*src));
    srx_lex__TokBuf_t *toks = (srx_lex__TokBuf_t *)calloc(1u, sizeof(*toks));
    srx_parse__AstBuf_t *ast = (srx_parse__AstBuf_t *)calloc(1u, sizeof(*ast));
    srx_emit__OutBuf_t *out = (srx_emit__OutBuf_t *)calloc(1u, sizeof(*out));
    FILE *fin = NULL;
    FILE *fout = NULL;
    int ch = 0;
    uint32_t rc = 0u;
    if (!src || !toks || !ast || !out) {
        free(src); free(toks); free(ast); free(out);
        return 2;
    }
    fin = fopen(argv[1], "rb");
    if (!fin) {
        free(src); free(toks); free(ast); free(out);
        return 3;
    }
    while ((ch = fgetc(fin)) != EOF) {
        if (src->len >= 32768u) {
            fclose(fin);
            free(src); free(toks); free(ast); free(out);
            return 4;
        }
        src->bytes.data[src->len] = (uint8_t)ch;
        src->len += 1u;
    }
    fclose(fin);
    rc = sn_stage2_compile(src, toks, ast, out);
    if (rc != 0u) {
        fprintf(stderr, "stage2_host compile(%s) failed: %u (toks=%u ast_fn=%u st=%u ex=%u ca=%u out=%u)\n",
            argv[1], rc, toks->count, ast->fn_count, ast->st_count, ast->ex_count, ast->ca_count, out->len);
        free(src); free(toks); free(ast); free(out);
        return 5;
    }
    if (out->overflow) {
        fprintf(stderr, "stage2_host output overflow on %s\n", argv[1]);
        free(src); free(toks); free(ast); free(out);
        return 6;
    }
    fout = fopen(argv[2], "wb");
    if (!fout) {
        free(src); free(toks); free(ast); free(out);
        return 7;
    }
    if (fwrite(out->bytes.data, 1u, (size_t)out->len, fout) != (size_t)out->len) {
        fclose(fout);
        free(src); free(toks); free(ast); free(out);
        return 8;
    }
    fclose(fout);
    free(src); free(toks); free(ast); free(out);
    return 0;
}
"#,
    )
    .map_err(|e| e.to_string())?;

    let host_bin = out_dir.join(if is_msvc {
        "stage2_host.exe"
    } else {
        "stage2_host"
    });
    compile_c11(
        &cc,
        is_msvc,
        &out_dir,
        &abi_dir,
        &["stage2_host.c", "driver.c"],
        &host_bin,
        true,
    )?;

    // Self-compile the ENTIRE live unmodified crates/srx-sn/wave4/selfhost/src/lex.sn TWICE.
    let lex_in = live_src_dir.join("lex.sn");
    let full_c1 = out_dir.join("full_lex_1.c");
    let full_c2 = out_dir.join("full_lex_2.c");
    for out_c in [&full_c1, &full_c2] {
        let r = Command::new(&host_bin)
            .arg(&lex_in)
            .arg(out_c)
            .output()
            .map_err(|e| format!("run stage2_host on lex.sn: {e}"))?;
        assert!(
            r.status.success(),
            "stage2_host failed compiling full lex.sn ({:?}): {}",
            r.status.code(),
            String::from_utf8_lossy(&r.stderr)
        );
    }
    let c1_bytes = fs::read(&full_c1).map_err(|e| e.to_string())?;
    let c2_bytes = fs::read(&full_c2).map_err(|e| e.to_string())?;
    assert!(!c1_bytes.is_empty(), "empty full_lex_1.c");
    assert_eq!(
        srx_sn::sha256::sha256_hex(&c1_bytes),
        srx_sn::sha256::sha256_hex(&c2_bytes),
        "non-deterministic SHA-256 on repeated full lex.sn self-compilation"
    );
    let c1_text = String::from_utf8_lossy(&c1_bytes);
    for needle in [
        "sn_lex_all",
        "sn_classify_kw",
        "sn_match_bytes8",
        "sn_m61_hash_step",
        "sn_effect_bit_for_ident",
        "sn_push_tok",
        "typedef struct srx_TokBuf",
    ] {
        assert!(
            c1_text.contains(needle),
            "missing '{needle}' in self-compiled full_lex_1.c"
        );
    }

    // Extract a live < 4000 B prefix slice of lex.sn at a line boundary for token-stream parity.
    let mut lex_slice = String::new();
    for line in live_lex_src.lines() {
        if lex_slice.len() + line.len() + 1 > 3800 {
            break;
        }
        lex_slice.push_str(line);
        lex_slice.push('\n');
    }
    let slice_path = out_dir.join("lex_slice.sn");
    fs::write(&slice_path, &lex_slice).map_err(|e| e.to_string())?;

    // Link Stage 1 (sn_lex__lex_all) and Stage 2 (sn_lex_all) together under strict C11+UBSan.
    let harness = out_dir.join("lex_parity_harness.c");
    fs::write(
        &harness,
        r#"
#define _CRT_SECURE_NO_WARNINGS 1
#include "stage2_host.h"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

typedef struct srx_SrcBuf {
    uint8_t bytes[4096];
    uint32_t len;
} srx_SrcBuf_t;
typedef struct srx_TokBuf {
    uint32_t kinds[1024];
    uint32_t starts[1024];
    uint32_t lens[1024];
    uint64_t hashes[1024];
    uint64_t vals[1024];
    uint32_t count;
} srx_TokBuf_t;
uint32_t sn_lex_all(const srx_SrcBuf_t *s, srx_TokBuf_t *t);

static int check_parity(const char *label, const uint8_t *data, uint32_t len, uint32_t want_rc, uint32_t min_toks) {
    srx_lex__SrcBuf_t *s1_src = (srx_lex__SrcBuf_t *)calloc(1u, sizeof(*s1_src));
    srx_lex__TokBuf_t *s1_tok = (srx_lex__TokBuf_t *)calloc(1u, sizeof(*s1_tok));
    srx_SrcBuf_t *s2_src = (srx_SrcBuf_t *)calloc(1u, sizeof(*s2_src));
    srx_TokBuf_t *s2_tok = (srx_TokBuf_t *)calloc(1u, sizeof(*s2_tok));
    uint32_t rc1 = 0u;
    uint32_t rc2 = 0u;
    uint32_t i = 0u;
    int fail = 0;
    if (!s1_src || !s1_tok || !s2_src || !s2_tok || len > 4096u) {
        free(s1_src); free(s1_tok); free(s2_src); free(s2_tok);
        return 1;
    }
    memcpy(s1_src->bytes.data, data, (size_t)len);
    s1_src->len = len;
    memcpy(s2_src->bytes, data, (size_t)len);
    s2_src->len = len;
    rc1 = sn_lex__lex_all(s1_src, s1_tok);
    rc2 = sn_lex_all(s2_src, s2_tok);
    if (rc1 != want_rc || rc2 != want_rc) {
        fprintf(stderr, "%s: rc mismatch s1=%u s2=%u want=%u\n", label, rc1, rc2, want_rc);
        fail = 2;
    } else if (want_rc == 0u) {
        if (s1_tok->count != s2_tok->count || s1_tok->count < min_toks) {
            fprintf(stderr, "%s: count mismatch s1=%u s2=%u min=%u\n", label, s1_tok->count, s2_tok->count, min_toks);
            fail = 3;
        } else {
            for (i = 0u; i < s1_tok->count; i += 1u) {
                if (s1_tok->kinds.data[i] != s2_tok->kinds[i]
                    || s1_tok->starts.data[i] != s2_tok->starts[i]
                    || s1_tok->lens.data[i] != s2_tok->lens[i]
                    || s1_tok->hashes.data[i] != s2_tok->hashes[i]
                    || s1_tok->vals.data[i] != s2_tok->vals[i]) {
                    fprintf(stderr, "%s: token[%u] mismatch\n", label, i);
                    fail = 4;
                    break;
                }
            }
        }
    }
    free(s1_src); free(s1_tok); free(s2_src); free(s2_tok);
    return fail;
}

int main(int argc, char **argv) {
    const char *rich =
        "// line comment ignored\n"
        "@no_trap\n"
        "extern fn ext_step(x: U64) -> U64 ! {Io, Timer}\n"
        "pub fn demo(a: U64) -> U64 ! {} requires a < 1_000_000 {\n"
        "    let x = 0xCAFE_BABE\n"
        "    let y = 0b1010_0101\n"
        "    let z = x + y - 1 * 2 / 1 % 3\n"
        "    z <<= 1; z >>= 1; z += 1; z -= 1; z *= 1; z /= 1; z %= 9;\n"
        "    z &= 0xFF; z |= 1; z ^= 2;\n"
        "    let b = (x == y) || (x != y) && (x <= y) || (x >= y) || (x < y) || (x > y)\n"
        "    let _ = match m { Foo::Bar => 1, _ => 0 }\n"
        "    for i in 0..4 { continue; break; }\n"
        "    z\n"
        "}\n";
    const char *bad_kw = "pub fn f() -> U32 ! {} { async 0 }\n";
    const char *bad_ch = "pub fn f() -> U32 ! {} { $ }\n";
    uint8_t *buf = NULL;
    FILE *fp = NULL;
    long sz = 0;
    if (argc != 2) return 10;
    if (check_parity("rich", (const uint8_t *)rich, (uint32_t)strlen(rich), 0u, 80u) != 0) return 11;
    if (check_parity("forbidden_kw", (const uint8_t *)bad_kw, (uint32_t)strlen(bad_kw), 3u, 0u) != 0) return 12;
    if (check_parity("bad_char", (const uint8_t *)bad_ch, (uint32_t)strlen(bad_ch), 1u, 0u) != 0) return 13;
    fp = fopen(argv[1], "rb");
    if (!fp) return 14;
    buf = (uint8_t *)calloc(1u, 4096u);
    if (!buf) { fclose(fp); return 15; }
    sz = (long)fread(buf, 1u, 4096u, fp);
    fclose(fp);
    if (sz <= 0 || sz > 4096) { free(buf); return 16; }
    if (check_parity("lex_slice", buf, (uint32_t)sz, 0u, 100u) != 0) { free(buf); return 17; }
    free(buf);
    return 0;
}
"#,
    )
    .map_err(|e| e.to_string())?;

    let parity_bin = out_dir.join(if is_msvc {
        "lex_parity.exe"
    } else {
        "lex_parity"
    });
    compile_c11(
        &cc,
        is_msvc,
        &out_dir,
        &abi_dir,
        &["stage2_host.c", "full_lex_1.c", "lex_parity_harness.c"],
        &parity_bin,
        true,
    )?;
    let parity_exec = Command::new(&parity_bin)
        .arg(&slice_path)
        .output()
        .map_err(|e| format!("run lex_parity: {e}"))?;
    assert!(
        parity_exec.status.success(),
        "full lex.sn Stage 1 vs Stage 2 token parity failed ({:?}): {}",
        parity_exec.status.code(),
        String::from_utf8_lossy(&parity_exec.stderr)
    );

    // 100% verbatim Stage 2 self-compilation & strict C11+UBSan execution of
    // wave4/stage2/parser.sn, wave4/stage2/emitter.sn, and wave4/stage2/checker.sn.
    let stage2_dir = manifest_dir.join("../../wave4/stage2");
    let compile_twice = |name: &str| -> Result<std::path::PathBuf, String> {
        let in_path = stage2_dir.join(format!("{name}.sn"));
        let c1 = out_dir.join(format!("stage2_{name}_1.c"));
        let c2 = out_dir.join(format!("stage2_{name}_2.c"));
        for out_c in [&c1, &c2] {
            let r = Command::new(&host_bin)
                .arg(&in_path)
                .arg(out_c)
                .output()
                .map_err(|e| format!("run stage2_host on {name}.sn: {e}"))?;
            assert!(
                r.status.success(),
                "stage2_host failed compiling {name}.sn ({:?}): {}",
                r.status.code(),
                String::from_utf8_lossy(&r.stderr)
            );
        }
        let b1 = fs::read(&c1).map_err(|e| e.to_string())?;
        let b2 = fs::read(&c2).map_err(|e| e.to_string())?;
        assert!(!b1.is_empty(), "empty stage2_{name}_1.c");
        assert_eq!(
            srx_sn::sha256::sha256_hex(&b1),
            srx_sn::sha256::sha256_hex(&b2),
            "non-deterministic SHA-256 on repeated {name}.sn self-compilation"
        );
        Ok(c1)
    };

    let _parser_c = compile_twice("parser")?;
    let parser_harness = out_dir.join("parser_harness.c");
    fs::write(
        &parser_harness,
        r#"
#include <stdint.h>
typedef struct srx_ParseStatePod {
    uint32_t mode;
    uint32_t brace_depth;
    uint32_t paren_depth;
    uint32_t error_code;
} srx_ParseStatePod_t;
typedef struct srx_ItemCountsPod {
    uint32_t structs;
    uint32_t enums;
    uint32_t extern_fns;
    uint32_t fns;
} srx_ItemCountsPod_t;
typedef struct srx_EffectMaskPod {
    uint16_t bits;
    uint8_t last_ord;
    uint8_t sorted_ok;
    uint8_t has_crypto;
    uint8_t has_yielding;
    uint16_t pad0;
} srx_EffectMaskPod_t;
srx_ParseStatePod_t sn_parse_state_init(void);
srx_ParseStatePod_t sn_parse_step_delim(srx_ParseStatePod_t st, uint32_t delim);
uint32_t sn_parse_finalize_delims(srx_ParseStatePod_t st);
srx_EffectMaskPod_t sn_parse_effect_init(void);
uint16_t sn_parse_effect_bit(uint8_t eff_ord);
srx_EffectMaskPod_t sn_parse_effect_push(srx_EffectMaskPod_t m, uint8_t eff_ord);
srx_ItemCountsPod_t sn_parse_counts_init(void);
srx_ItemCountsPod_t sn_parse_count_decl(srx_ItemCountsPod_t c, uint32_t kind);
uint32_t sn_parse_validate_secret_op(uint8_t is_secret, uint32_t op_kind);
int main(void) {
    srx_ParseStatePod_t st = sn_parse_state_init();
    srx_EffectMaskPod_t em = sn_parse_effect_init();
    srx_ItemCountsPod_t cnt = sn_parse_counts_init();
    if (st.brace_depth != 0u || st.paren_depth != 0u || st.error_code != 0u) return 1;
    st = sn_parse_step_delim(st, 1u);
    st = sn_parse_step_delim(st, 3u);
    st = sn_parse_step_delim(st, 0u);
    if (sn_parse_finalize_delims(st) != 1u) return 2;
    st = sn_parse_step_delim(st, 4u);
    if (sn_parse_finalize_delims(st) != 1u) return 3;
    st = sn_parse_step_delim(st, 2u);
    if (sn_parse_finalize_delims(st) != 0u) return 4;
    if (sn_parse_finalize_delims(sn_parse_step_delim(st, 2u)) != 1u) return 5;
    if (sn_parse_finalize_delims(sn_parse_step_delim(st, 4u)) != 2u) return 6;
    if (sn_parse_finalize_delims(sn_parse_step_delim(sn_parse_state_init(), 3u)) != 2u) return 7;
    if (sn_parse_step_delim(sn_parse_step_delim(st, 2u), 1u).error_code != 1u) return 8;
    if (sn_parse_effect_bit(0u) != 1u || sn_parse_effect_bit(7u) != 128u || sn_parse_effect_bit(8u) != 0u) return 9;
    em = sn_parse_effect_push(em, 2u);
    if (em.bits != 4u || em.last_ord != 2u || !em.sorted_ok || !em.has_crypto || em.has_yielding) return 10;
    em = sn_parse_effect_push(em, 3u);
    if (em.bits != 12u || em.last_ord != 3u || !em.sorted_ok || !em.has_crypto || !em.has_yielding) return 11;
    em = sn_parse_effect_push(em, 1u);
    if (em.sorted_ok || em.last_ord != 3u) return 12;
    if (sn_parse_effect_push(sn_parse_effect_init(), 9u).sorted_ok) return 13;
    cnt = sn_parse_count_decl(cnt, 0u);
    cnt = sn_parse_count_decl(cnt, 1u);
    cnt = sn_parse_count_decl(cnt, 2u);
    cnt = sn_parse_count_decl(cnt, 3u);
    cnt = sn_parse_count_decl(cnt, 9u);
    if (cnt.structs != 1u || cnt.enums != 1u || cnt.extern_fns != 1u || cnt.fns != 1u) return 14;
    if (sn_parse_validate_secret_op(0u, 1u) != 0u) return 15;
    if (sn_parse_validate_secret_op(1u, 0u) != 0u) return 16;
    if (sn_parse_validate_secret_op(1u, 1u) != 6u) return 17;
    if (sn_parse_validate_secret_op(1u, 2u) != 6u) return 18;
    if (sn_parse_validate_secret_op(1u, 3u) != 6u) return 19;
    return 0;
}
"#,
    )
    .map_err(|e| e.to_string())?;
    let parser_bin = out_dir.join(if is_msvc {
        "parser_exec.exe"
    } else {
        "parser_exec"
    });
    compile_c11(
        &cc,
        is_msvc,
        &out_dir,
        &abi_dir,
        &["stage2_parser_1.c", "parser_harness.c"],
        &parser_bin,
        true,
    )?;
    let parser_exec = Command::new(&parser_bin)
        .output()
        .map_err(|e| format!("run parser_exec: {e}"))?;
    assert!(
        parser_exec.status.success(),
        "self-compiled parser.sn C11 execution failed ({:?}): {}",
        parser_exec.status.code(),
        String::from_utf8_lossy(&parser_exec.stderr)
    );

    let _emitter_c = compile_twice("emitter")?;
    let emitter_harness = out_dir.join("emitter_harness.c");
    fs::write(
        &emitter_harness,
        r#"
#include <stdint.h>
typedef struct srx_EmitLayoutPod {
    uint32_t size;
    uint32_t align;
    uint32_t field_count;
    uint32_t pad0;
} srx_EmitLayoutPod_t;
typedef struct srx_EmitFramePod {
    uint32_t frame_bytes;
    uint32_t union_max_bytes;
    uint8_t has_yield;
    uint8_t is_crypto_leaf;
    uint16_t pad0;
    uint32_t switch_cases;
} srx_EmitFramePod_t;
uint32_t sn_emit_ty_size(uint32_t ty_kind);
uint32_t sn_emit_ty_align(uint32_t ty_kind);
uint32_t sn_emit_align_up(uint32_t offset, uint32_t align);
srx_EmitLayoutPod_t sn_emit_layout_init(void);
uint32_t sn_emit_field_offset(uint32_t current_size, uint32_t ty_kind);
srx_EmitLayoutPod_t sn_emit_layout_push_field(srx_EmitLayoutPod_t layout, uint32_t ty_kind);
srx_EmitLayoutPod_t sn_emit_layout_finish(srx_EmitLayoutPod_t layout);
srx_EmitFramePod_t sn_emit_frame_init(uint8_t has_yield, uint8_t is_crypto_leaf);
srx_EmitFramePod_t sn_emit_frame_push_local(srx_EmitFramePod_t frame, uint32_t bytes);
srx_EmitFramePod_t sn_emit_frame_overlap_subframe(srx_EmitFramePod_t frame, uint32_t callee_bytes);
uint32_t sn_emit_frame_total_bytes(srx_EmitFramePod_t frame);
uint32_t sn_emit_validate_fn_lowering(uint8_t is_crypto_leaf, uint32_t switch_cases, uint32_t block_depth, uint32_t abi_version, uint8_t has_secret_field);
uint8_t sn_emit_c_guard_char(uint8_t b);
int main(void) {
    srx_EmitLayoutPod_t lo = sn_emit_layout_init();
    srx_EmitFramePod_t fr = sn_emit_frame_init(1u, 0u);
    if (sn_emit_ty_size(0u) != 0u || sn_emit_ty_size(4u) != 4u || sn_emit_ty_size(12u) != 16u || sn_emit_ty_size(99u) != 0u) return 1;
    if (sn_emit_ty_align(0u) != 1u || sn_emit_ty_align(4u) != 4u || sn_emit_ty_align(12u) != 8u) return 2;
    if (sn_emit_align_up(5u, 4u) != 8u || sn_emit_align_up(8u, 4u) != 8u || sn_emit_align_up(5u, 1u) != 5u) return 3;
    if (sn_emit_field_offset(1u, 4u) != 4u) return 4;
    if (sn_emit_layout_finish(lo).size != 1u) return 5;
    lo = sn_emit_layout_push_field(lo, 2u);
    lo = sn_emit_layout_push_field(lo, 4u);
    lo = sn_emit_layout_push_field(lo, 2u);
    lo = sn_emit_layout_finish(lo);
    if (lo.size != 12u || lo.align != 4u || lo.field_count != 3u) return 6;
    fr = sn_emit_frame_push_local(fr, 24u);
    fr = sn_emit_frame_overlap_subframe(fr, 16u);
    fr = sn_emit_frame_overlap_subframe(fr, 40u);
    fr = sn_emit_frame_overlap_subframe(fr, 8u);
    if (sn_emit_frame_total_bytes(fr) != 64u) return 7;
    if (sn_emit_validate_fn_lowering(0u, 10u, 4u, 2u, 0u) != 4u) return 8;
    if (sn_emit_validate_fn_lowering(1u, 10u, 4u, 1u, 0u) != 1u) return 9;
    if (sn_emit_validate_fn_lowering(0u, 10u, 4u, 1u, 1u) != 5u) return 10;
    if (sn_emit_validate_fn_lowering(0u, 1024u, 4u, 1u, 0u) != 2u) return 11;
    if (sn_emit_validate_fn_lowering(0u, 10u, 128u, 1u, 0u) != 3u) return 12;
    if (sn_emit_validate_fn_lowering(0u, 1023u, 127u, 1u, 0u) != 0u) return 13;
    if (sn_emit_c_guard_char('a') != 'A' || sn_emit_c_guard_char('Z') != 'Z' || sn_emit_c_guard_char('5') != '5' || sn_emit_c_guard_char('-') != '_') return 14;
    return 0;
}
"#,
    )
    .map_err(|e| e.to_string())?;
    let emitter_bin = out_dir.join(if is_msvc {
        "emitter_exec.exe"
    } else {
        "emitter_exec"
    });
    compile_c11(
        &cc,
        is_msvc,
        &out_dir,
        &abi_dir,
        &["stage2_emitter_1.c", "emitter_harness.c"],
        &emitter_bin,
        true,
    )?;
    let emitter_exec = Command::new(&emitter_bin)
        .output()
        .map_err(|e| format!("run emitter_exec: {e}"))?;
    assert!(
        emitter_exec.status.success(),
        "self-compiled emitter.sn C11 execution failed ({:?}): {}",
        emitter_exec.status.code(),
        String::from_utf8_lossy(&emitter_exec.stderr)
    );

    let _checker_c = compile_twice("checker")?;
    let checker_harness = out_dir.join("checker_harness.c");
    fs::write(
        &checker_harness,
        r#"
#include <stdint.h>
uint64_t sn_chk_poly131_step(uint64_t acc, uint8_t byte);
uint64_t sn_chk_u64_hi_lo(uint64_t hi, uint64_t lo);
uint32_t sn_chk_effect_bit(uint32_t len, uint64_t poly);
uint8_t sn_chk_is_forbidden_kw(uint32_t len, uint64_t poly);
uint8_t sn_chk_is_secret_forbidden_op(uint32_t len, uint64_t poly);
uint8_t sn_chk_is_c11_banned_crypto_ident(uint32_t len, uint64_t poly);
uint8_t sn_chk_mask_has_bit(uint32_t mask, uint32_t bit);
uint8_t sn_chk_bit_subset(uint32_t callee_mask, uint32_t caller_mask, uint32_t bit);
uint8_t sn_chk_effect_subset(uint32_t callee_mask, uint32_t caller_mask);
uint32_t sn_chk_validate_pub_fn(uint8_t is_pub, uint8_t has_ret, uint8_t has_effect_row, uint8_t has_unknown_effect);
uint32_t sn_chk_validate_call(uint32_t caller_effects, uint32_t callee_effects, uint8_t in_cycle);
uint32_t sn_chk_validate_secret_op(uint8_t is_secret_var, uint8_t op_disallowed);
uint8_t sn_chk_diag_auto_fixable(uint32_t code);
int main(void) {
    if (sn_chk_poly131_step(sn_chk_poly131_step(0ULL, 'I'), 'o') != 9674ULL) return 1;
    if (sn_chk_u64_hi_lo(2ULL, 3ULL) != ((2ULL << 32) | 3ULL)) return 2;
    if (sn_chk_effect_bit(5u, 19387156721ULL) != 1u) return 3;
    if (sn_chk_effect_bit(2u, 9674ULL) != 8u) return 4;
    if (sn_chk_effect_bit(5u, 24975926813ULL) != 128u) return 5;
    if (sn_chk_effect_bit(1u, 1ULL) != 0u) return 6;
    if (!sn_chk_is_forbidden_kw(5u, 28827113792ULL) || sn_chk_is_forbidden_kw(5u, 1ULL)) return 7;
    if (!sn_chk_is_secret_forbidden_op(9u, sn_chk_u64_hi_lo(2337950735ULL, 3019502608ULL)) || sn_chk_is_secret_forbidden_op(2u, 1ULL)) return 8;
    if (!sn_chk_is_c11_banned_crypto_ident(10u, sn_chk_u64_hi_lo(3745388006ULL, 2184595934ULL))) return 9;
    if (!sn_chk_is_c11_banned_crypto_ident(14u, sn_chk_u64_hi_lo(4259023565ULL, 3835695429ULL))) return 10;
    if (sn_chk_is_c11_banned_crypto_ident(6u, 1ULL)) return 11;
    if (!sn_chk_mask_has_bit(5u, 4u) || sn_chk_mask_has_bit(5u, 2u) || sn_chk_mask_has_bit(5u, 0u)) return 12;
    if (!sn_chk_bit_subset(4u, 5u, 4u) || sn_chk_bit_subset(2u, 5u, 2u)) return 13;
    if (!sn_chk_effect_subset(5u, 7u) || sn_chk_effect_subset(8u, 7u)) return 14;
    if (sn_chk_validate_pub_fn(1u, 1u, 1u, 1u) != 3u) return 15;
    if (sn_chk_validate_pub_fn(1u, 0u, 1u, 0u) != 2u) return 16;
    if (sn_chk_validate_pub_fn(1u, 1u, 0u, 0u) != 2u) return 17;
    if (sn_chk_validate_pub_fn(1u, 1u, 1u, 0u) != 0u) return 18;
    if (sn_chk_validate_call(0u, 8u, 1u) != 5u) return 19;
    if (sn_chk_validate_call(0u, 0u, 1u) != 0u) return 20;
    if (sn_chk_validate_call(1u, 8u, 0u) != 4u) return 21;
    if (sn_chk_validate_call(9u, 8u, 0u) != 0u) return 22;
    if (sn_chk_validate_secret_op(1u, 1u) != 6u || sn_chk_validate_secret_op(1u, 0u) != 0u) return 23;
    if (!sn_chk_diag_auto_fixable(0u) || sn_chk_diag_auto_fixable(1u)) return 24;
    return 0;
}
"#,
    )
    .map_err(|e| e.to_string())?;
    let checker_bin = out_dir.join(if is_msvc {
        "checker_exec.exe"
    } else {
        "checker_exec"
    });
    compile_c11(
        &cc,
        is_msvc,
        &out_dir,
        &abi_dir,
        &["stage2_checker_1.c", "checker_harness.c"],
        &checker_bin,
        true,
    )?;
    let checker_exec = Command::new(&checker_bin)
        .output()
        .map_err(|e| format!("run checker_exec: {e}"))?;
    assert!(
        checker_exec.status.success(),
        "self-compiled checker.sn C11 execution failed ({:?}): {}",
        checker_exec.status.code(),
        String::from_utf8_lossy(&checker_exec.stderr)
    );

    // 100% verbatim Stage 2 self-compilation & strict C11+UBSan execution of
    // wave4/stage2/lexer.sn (completing 5/5 wave4/stage2/*.sn).
    let _lexer_c = compile_twice("lexer")?;
    let lexer_harness = out_dir.join("lexer_harness.c");
    fs::write(
        &lexer_harness,
        r#"
#include <stdint.h>
typedef struct srx_LexStepPod {
    uint32_t kind;
    uint32_t advance;
    uint8_t is_forbidden;
    uint8_t is_effect;
    uint16_t pad0;
} srx_LexStepPod_t;
uint8_t sn_lex_is_ws_inline(uint8_t b);
uint8_t sn_lex_is_newline(uint8_t b);
uint8_t sn_lex_is_digit(uint8_t b);
uint8_t sn_lex_is_hex_digit(uint8_t b);
uint8_t sn_lex_is_radix_prefix(uint8_t b);
uint8_t sn_lex_is_radix_digit(uint8_t b, uint8_t radix);
uint8_t sn_lex_is_ident_start(uint8_t b);
uint8_t sn_lex_is_ident_cont(uint8_t b);
uint64_t sn_lex_poly131_step(uint64_t acc, uint8_t byte);
uint8_t sn_lex_is_forbidden_kw(uint32_t len, uint64_t poly);
uint8_t sn_lex_is_effect_ident(uint32_t len, uint64_t poly);
srx_LexStepPod_t sn_lex_punct_step3(uint8_t b0, uint8_t b1, uint8_t b2);
srx_LexStepPod_t sn_lex_punct_step(uint8_t b0, uint8_t b1);
uint64_t sn_lex_stream_mix(uint64_t acc, uint32_t kind, uint32_t len, uint64_t tok_poly);
int main(void) {
    srx_LexStepPod_t st;
    if (!sn_lex_is_ws_inline(' ') || !sn_lex_is_ws_inline('\t') || !sn_lex_is_ws_inline('\r') || sn_lex_is_ws_inline('\n')) return 1;
    if (!sn_lex_is_newline('\n') || sn_lex_is_newline(' ')) return 2;
    if (!sn_lex_is_digit('0') || !sn_lex_is_digit('9') || sn_lex_is_digit('a')) return 3;
    if (!sn_lex_is_hex_digit('f') || !sn_lex_is_hex_digit('F') || !sn_lex_is_hex_digit('5') || sn_lex_is_hex_digit('g')) return 4;
    if (!sn_lex_is_radix_prefix('x') || !sn_lex_is_radix_prefix('B') || !sn_lex_is_radix_prefix('o') || sn_lex_is_radix_prefix('d')) return 5;
    if (!sn_lex_is_radix_digit('a', 16u) || sn_lex_is_radix_digit('8', 8u) || !sn_lex_is_radix_digit('1', 2u) || sn_lex_is_radix_digit('2', 2u)) return 6;
    if (!sn_lex_is_ident_start('_') || !sn_lex_is_ident_start('Z') || sn_lex_is_ident_start('0')) return 7;
    if (!sn_lex_is_ident_cont('0') || !sn_lex_is_ident_cont('k') || sn_lex_is_ident_cont('-')) return 8;
    if (sn_lex_poly131_step(sn_lex_poly131_step(0ULL, 'I'), 'o') != 9674ULL) return 9;
    if (!sn_lex_is_forbidden_kw(5u, 28827113792ULL) || sn_lex_is_forbidden_kw(5u, 1ULL)) return 10;
    if (!sn_lex_is_effect_ident(2u, 9674ULL) || !sn_lex_is_effect_ident(5u, 24975926813ULL) || sn_lex_is_effect_ident(2u, 1ULL)) return 11;
    st = sn_lex_punct_step3('<', '<', '=');
    if (st.kind != 48u || st.advance != 3u) return 12;
    st = sn_lex_punct_step3('>', '>', '=');
    if (st.kind != 49u || st.advance != 3u) return 13;
    st = sn_lex_punct_step('-', '>');
    if (st.kind != 15u || st.advance != 2u) return 14;
    st = sn_lex_punct_step('.', '.');
    if (st.kind != 50u || st.advance != 2u) return 15;
    st = sn_lex_punct_step('{', ' ');
    if (st.kind != 3u || st.advance != 1u) return 16;
    st = sn_lex_punct_step('$', ' ');
    if (st.kind != 33u || st.advance != 0u) return 17;
    if (sn_lex_stream_mix(0ULL, 1u, 2u, 9674ULL) != 9693ULL) return 18;
    return 0;
}
"#,
    )
    .map_err(|e| e.to_string())?;
    let lexer_bin = out_dir.join(if is_msvc {
        "lexer_exec.exe"
    } else {
        "lexer_exec"
    });
    compile_c11(
        &cc,
        is_msvc,
        &out_dir,
        &abi_dir,
        &["stage2_lexer_1.c", "lexer_harness.c"],
        &lexer_bin,
        true,
    )?;
    let lexer_exec = Command::new(&lexer_bin)
        .output()
        .map_err(|e| format!("run lexer_exec: {e}"))?;
    assert!(
        lexer_exec.status.success(),
        "self-compiled lexer.sn C11 execution failed ({:?}): {}",
        lexer_exec.status.code(),
        String::from_utf8_lossy(&lexer_exec.stderr)
    );

    // 100% verbatim Stage 2 self-compilation & strict C11+UBSan execution of
    // stdlib/sn-base/src/slice.sn and stdlib/sn-base/src/crypto.sn.
    let sn_base_dir = manifest_dir
        .parent()
        .and_then(|p| p.parent())
        .ok_or("missing repo root")?
        .join("stdlib/sn-base/src");
    let compile_path_twice =
        |label: &str, in_path: &std::path::Path| -> Result<std::path::PathBuf, String> {
            let c1 = out_dir.join(format!("stage2_{label}_1.c"));
            let c2 = out_dir.join(format!("stage2_{label}_2.c"));
            for out_c in [&c1, &c2] {
                let r = Command::new(&host_bin)
                    .arg(in_path)
                    .arg(out_c)
                    .output()
                    .map_err(|e| format!("run stage2_host on {label}.sn: {e}"))?;
                assert!(
                    r.status.success(),
                    "stage2_host failed compiling {label}.sn ({:?}): {}",
                    r.status.code(),
                    String::from_utf8_lossy(&r.stderr)
                );
            }
            let b1 = fs::read(&c1).map_err(|e| e.to_string())?;
            let b2 = fs::read(&c2).map_err(|e| e.to_string())?;
            assert!(!b1.is_empty(), "empty stage2_{label}_1.c");
            assert_eq!(
                srx_sn::sha256::sha256_hex(&b1),
                srx_sn::sha256::sha256_hex(&b2),
                "non-deterministic SHA-256 on repeated {label}.sn self-compilation"
            );
            Ok(c1)
        };

    let _slice_c = compile_path_twice("slice", &sn_base_dir.join("slice.sn"))?;
    let slice_harness = out_dir.join("slice_harness.c");
    fs::write(
        &slice_harness,
        r#"
#include <stdint.h>
typedef struct srx_ArenaSlice {
    uint32_t arena_id;
    uint32_t offset;
    uint32_t len;
    uint32_t reserved;
} srx_ArenaSlice_t;
typedef struct srx_FrameArena256 {
    uint32_t arena_id;
    uint32_t cursor;
    uint8_t buf[256];
} srx_FrameArena256_t;
typedef struct { uint8_t is_ok; uint64_t val; } srx_res_t;
typedef struct { uint8_t is_ok; srx_ArenaSlice_t val; uint64_t err; } srx_res_ArenaSlice_t;
srx_FrameArena256_t sn_arena_new(uint32_t arena_id);
uint32_t sn_arena_remaining(const srx_FrameArena256_t *a);
void sn_arena_reset(srx_FrameArena256_t *a);
srx_res_ArenaSlice_t sn_arena_alloc_zeroed(srx_FrameArena256_t *a, uint32_t len);
srx_res_t sn_arena_validate_slice(const srx_FrameArena256_t *a, srx_ArenaSlice_t s);
srx_res_t sn_arena_write_byte(srx_FrameArena256_t *a, srx_ArenaSlice_t s, uint32_t idx, uint8_t val);
srx_res_t sn_arena_read_byte(const srx_FrameArena256_t *a, srx_ArenaSlice_t s, uint32_t idx);
int main(void) {
    srx_FrameArena256_t ar = sn_arena_new(7u);
    srx_res_ArenaSlice_t sl_r;
    srx_ArenaSlice_t sl;
    srx_res_ArenaSlice_t bad_r;
    srx_ArenaSlice_t wrong_id = { 9u, 0u, 4u, 0u };
    srx_ArenaSlice_t ovf = { 7u, 4294967294u, 8u, 0u };
    srx_ArenaSlice_t oob = { 7u, 8u, 16u, 0u };
    srx_res_t vr;
    if (sn_arena_remaining(&ar) != 256u) return 1;
    sl_r = sn_arena_alloc_zeroed(&ar, 16u);
    if (!sl_r.is_ok || sl_r.val.arena_id != 7u || sl_r.val.offset != 0u || sl_r.val.len != 16u) return 2;
    if (sn_arena_remaining(&ar) != 240u) return 3;
    sl = sl_r.val;
    bad_r = sn_arena_alloc_zeroed(&ar, 250u);
    if (bad_r.is_ok || bad_r.err != 0ULL) return 4;
    vr = sn_arena_validate_slice(&ar, sl);
    if (!vr.is_ok || vr.val != 16ULL) return 5;
    vr = sn_arena_validate_slice(&ar, wrong_id);
    if (vr.is_ok || vr.val != 1ULL) return 6;
    vr = sn_arena_validate_slice(&ar, ovf);
    if (vr.is_ok || vr.val != 3ULL) return 7;
    vr = sn_arena_validate_slice(&ar, oob);
    if (vr.is_ok || vr.val != 2ULL) return 8;
    vr = sn_arena_write_byte(&ar, sl, 5u, 0xABu);
    if (!vr.is_ok) return 9;
    vr = sn_arena_read_byte(&ar, sl, 5u);
    if (!vr.is_ok || vr.val != 0xABULL) return 10;
    vr = sn_arena_read_byte(&ar, sl, 16u);
    if (vr.is_ok || vr.val != 2ULL) return 11;
    sn_arena_reset(&ar);
    if (sn_arena_remaining(&ar) != 256u) return 12;
    return 0;
}
"#,
    )
    .map_err(|e| e.to_string())?;
    let slice_bin = out_dir.join(if is_msvc {
        "slice_exec.exe"
    } else {
        "slice_exec"
    });
    compile_c11(
        &cc,
        is_msvc,
        &out_dir,
        &abi_dir,
        &["stage2_slice_1.c", "slice_harness.c"],
        &slice_bin,
        true,
    )?;
    let slice_exec = Command::new(&slice_bin)
        .output()
        .map_err(|e| format!("run slice_exec: {e}"))?;
    assert!(
        slice_exec.status.success(),
        "self-compiled slice.sn C11 execution failed ({:?}): {}",
        slice_exec.status.code(),
        String::from_utf8_lossy(&slice_exec.stderr)
    );

    let _crypto_c = compile_path_twice("crypto", &sn_base_dir.join("crypto.sn"))?;
    let crypto_harness = out_dir.join("crypto_harness.c");
    fs::write(
        &crypto_harness,
        r#"
#include <stdint.h>
typedef struct srx_PqcSuiteMeta {
    uint32_t abi_version;
    uint32_t client_share_bytes;
    uint32_t server_share_bytes;
    uint32_t xwing_label_len;
    uint8_t xwing_label[6];
    uint8_t reserved[2];
} srx_PqcSuiteMeta_t;
typedef struct srx_PqcEnvelopeHeader {
    uint8_t magic[4];
    uint16_t version;
    uint16_t suite_id;
    uint64_t key_id;
    uint32_t aad_len;
    uint32_t ct_len;
} srx_PqcEnvelopeHeader_t;
typedef struct srx_PqcVersionFloor {
    uint16_t min_version;
} srx_PqcVersionFloor_t;
typedef struct { uint8_t is_ok; uint64_t val; } srx_res_t;
typedef struct { uint8_t is_ok; srx_PqcVersionFloor_t val; uint64_t err; } srx_res_PqcVersionFloor_t;
srx_PqcSuiteMeta_t sn_suite_metadata(void);
uint16_t sn_suite_wire_id(uint32_t suite);
srx_res_t sn_suite_from_wire_id(uint16_t id);
srx_res_t sn_validate_suite_for_profile(uint32_t suite, uint32_t profile);
srx_res_t sn_validate_sign_suite(uint32_t suite, uint32_t profile);
srx_res_t sn_validate_x25519_mlkem768_shares(uint32_t client_len, uint32_t server_len);
srx_PqcEnvelopeHeader_t sn_envelope_header_new(uint32_t suite, uint64_t key_id, uint32_t aad_len, uint32_t ct_len);
srx_res_t sn_envelope_header_validate(const srx_PqcEnvelopeHeader_t *hdr, uint32_t profile);
srx_PqcVersionFloor_t sn_version_floor_new_v1(void);
srx_res_PqcVersionFloor_t sn_version_floor_from_persisted(uint16_t min_version);
uint16_t sn_version_floor_min(const srx_PqcVersionFloor_t *floor);
uint16_t sn_version_floor_latch_v2(srx_PqcVersionFloor_t *floor);
uint16_t sn_version_floor_observe_caps(srx_PqcVersionFloor_t *floor, uint64_t cap_flags);
srx_res_t sn_version_floor_check(const srx_PqcVersionFloor_t *floor, uint16_t version);
srx_PqcEnvelopeHeader_t sn_envelope_header_new_v2(uint32_t suite, uint64_t key_id, uint32_t aad_len, uint32_t ct_len);
srx_res_t sn_envelope_header_validate_with_floor(const srx_PqcEnvelopeHeader_t *hdr, uint32_t profile, const srx_PqcVersionFloor_t *floor);
srx_res_t sn_validate_slhdsa_192s_wire(uint32_t pk_len, uint32_t sig_len, uint32_t ctx_len);
srx_res_t sn_validate_compsig_wire(uint32_t vk_len, uint32_t sig_len, uint32_t ctx_len);
int main(void) {
    srx_PqcSuiteMeta_t meta = sn_suite_metadata();
    srx_PqcEnvelopeHeader_t h1 = sn_envelope_header_new(0u, 99ULL, 8u, 64u);
    srx_PqcEnvelopeHeader_t h2 = sn_envelope_header_new_v2(1u, 100ULL, 8u, 64u);
    srx_PqcVersionFloor_t fl = sn_version_floor_new_v1();
    srx_res_PqcVersionFloor_t flr;
    srx_res_t r;
    if (meta.abi_version != 1u || meta.client_share_bytes != 1216u || meta.server_share_bytes != 1120u || meta.xwing_label_len != 6u) return 1;
    if (sn_suite_wire_id(0u) != 1u || sn_suite_wire_id(5u) != 6u) return 2;
    r = sn_suite_from_wire_id(2u);
    if (!r.is_ok || r.val != 1ULL) return 3;
    r = sn_suite_from_wire_id(99u);
    if (r.is_ok || r.val != 6ULL) return 4;
    if (!sn_validate_suite_for_profile(5u, 0u).is_ok) return 5;
    if (sn_validate_suite_for_profile(5u, 1u).is_ok) return 6;
    if (sn_validate_sign_suite(3u, 0u).is_ok) return 7;
    if (!sn_validate_sign_suite(2u, 0u).is_ok) return 8;
    if (!sn_validate_x25519_mlkem768_shares(1216u, 1120u).is_ok) return 9;
    if (sn_validate_x25519_mlkem768_shares(1215u, 1120u).is_ok) return 10;
    r = sn_envelope_header_validate(&h1, 1u);
    if (!r.is_ok || r.val != 0ULL) return 11;
    flr = sn_version_floor_from_persisted(2u);
    if (!flr.is_ok || flr.val.min_version != 2u) return 12;
    flr = sn_version_floor_from_persisted(9u);
    if (flr.is_ok || flr.err != 8ULL) return 13;
    if (sn_version_floor_min(&fl) != 1u) return 14;
    if (sn_version_floor_observe_caps(&fl, 0ULL) != 1u) return 15;
    if (sn_version_floor_observe_caps(&fl, 131072ULL) != 2u) return 16;
    if (sn_version_floor_check(&fl, 1u).is_ok) return 17;
    if (!sn_version_floor_check(&fl, 2u).is_ok) return 18;
    if (sn_envelope_header_validate_with_floor(&h1, 0u, &fl).is_ok) return 19;
    r = sn_envelope_header_validate_with_floor(&h2, 1u, &fl);
    if (!r.is_ok || r.val != 1ULL) return 20;
    if (sn_version_floor_latch_v2(&fl) != 2u) return 21;
    if (!sn_validate_slhdsa_192s_wire(48u, 16224u, 255u).is_ok) return 22;
    if (sn_validate_slhdsa_192s_wire(48u, 16224u, 256u).is_ok) return 23;
    if (!sn_validate_compsig_wire(1984u, 3405u, 16u).is_ok) return 24;
    if (sn_validate_compsig_wire(1984u, 3404u, 16u).is_ok) return 25;
    return 0;
}
"#,
    )
    .map_err(|e| e.to_string())?;
    let crypto_bin = out_dir.join(if is_msvc {
        "crypto_exec.exe"
    } else {
        "crypto_exec"
    });
    compile_c11(
        &cc,
        is_msvc,
        &out_dir,
        &abi_dir,
        &["stage2_crypto_1.c", "crypto_harness.c"],
        &crypto_bin,
        true,
    )?;
    let crypto_exec = Command::new(&crypto_bin)
        .output()
        .map_err(|e| format!("run crypto_exec: {e}"))?;
    assert!(
        crypto_exec.status.success(),
        "self-compiled crypto.sn C11 execution failed ({:?}): {}",
        crypto_exec.status.code(),
        String::from_utf8_lossy(&crypto_exec.stderr)
    );

    // 100% verbatim Stage 2 self-compilation & strict C11+UBSan execution of
    // 5 stdlib/sharbh-core and 8 stdlib/prangri-core production kernels.
    let repo_root = manifest_dir
        .parent()
        .and_then(|p| p.parent())
        .ok_or("missing repo root")?;
    let sharbh_core_dir = repo_root.join("stdlib/sharbh-core/src");
    let prangri_core_dir = repo_root.join("stdlib/prangri-core/src");
    let run_kernel = |label: &str, path: &std::path::Path, harness_c: &str| -> Result<(), String> {
        let _c = compile_path_twice(label, path)?;
        let h = out_dir.join(format!("{label}_harness.c"));
        fs::write(&h, harness_c).map_err(|e| e.to_string())?;
        let exe = out_dir.join(if is_msvc {
            format!("{label}_exec.exe")
        } else {
            format!("{label}_exec")
        });
        let c_name = format!("stage2_{label}_1.c");
        let h_name = format!("{label}_harness.c");
        compile_c11(
            &cc,
            is_msvc,
            &out_dir,
            &abi_dir,
            &[&c_name, &h_name],
            &exe,
            true,
        )?;
        let ex = Command::new(&exe)
            .output()
            .map_err(|e| format!("run {label}_exec: {e}"))?;
        assert!(
            ex.status.success(),
            "self-compiled {label}.sn C11 execution failed ({:?}): {}",
            ex.status.code(),
            String::from_utf8_lossy(&ex.stderr)
        );
        Ok(())
    };

    run_kernel(
        "agent",
        &sharbh_core_dir.join("agent.sn"),
        r#"
#include <stdint.h>
typedef struct srx_AgentSession {
    uint64_t session_id;
    uint32_t remaining_fuel;
    uint64_t policy_allow_mask;
    uint32_t committed_batches;
    uint32_t phase;
    uint32_t journal_seq;
} srx_AgentSession_t;
typedef struct { uint8_t is_ok; uint64_t val; } srx_res_t;
srx_AgentSession_t sn_agent_new(uint64_t session_id, uint32_t fuel, uint64_t policy_allow_mask);
uint32_t sn_agent_phase_code(uint32_t p);
srx_res_t sn_agent_authorize_tool(const srx_AgentSession_t *a, uint32_t tool_bit);
srx_res_t sn_agent_commit_cas_batch(srx_AgentSession_t *a, uint32_t batch_k, uint32_t fuel_cost);
srx_res_t sn_agent_transition_phase(srx_AgentSession_t *a, uint32_t next_phase);
srx_res_t sn_agent_record_journal_step(srx_AgentSession_t *a, uint32_t expected_seq);
int main(void) {
    srx_AgentSession_t s = sn_agent_new(10ULL, 100u, 5ULL);
    if (sn_agent_phase_code(0u) != 0u || sn_agent_phase_code(5u) != 5u) return 1;
    if (!sn_agent_authorize_tool(&s, 0u).is_ok || !sn_agent_authorize_tool(&s, 2u).is_ok) return 2;
    if (sn_agent_authorize_tool(&s, 1u).is_ok || sn_agent_authorize_tool(&s, 64u).is_ok) return 3;
    if (!sn_agent_commit_cas_batch(&s, 4u, 20u).is_ok || s.remaining_fuel != 80u) return 4;
    if (sn_agent_commit_cas_batch(&s, 5u, 1u).is_ok) return 5;
    if (sn_agent_commit_cas_batch(&s, 1u, 90u).is_ok) return 6;
    if (!sn_agent_transition_phase(&s, 1u).is_ok) return 7;
    if (!sn_agent_transition_phase(&s, 2u).is_ok) return 8;
    if (!sn_agent_transition_phase(&s, 3u).is_ok) return 9;
    if (!sn_agent_transition_phase(&s, 2u).is_ok) return 10;
    if (!sn_agent_transition_phase(&s, 4u).is_ok) return 11;
    if (sn_agent_transition_phase(&s, 1u).is_ok) return 12;
    if (!sn_agent_record_journal_step(&s, 0u).is_ok || s.journal_seq != 1u) return 13;
    if (sn_agent_record_journal_step(&s, 0u).is_ok) return 14;
    return 0;
}
"#,
    )?;

    run_kernel(
        "editor",
        &sharbh_core_dir.join("editor.sn"),
        r#"
#include <stdint.h>
typedef struct srx_EditorEditOp {
    uint32_t start_byte;
    uint32_t end_byte;
    uint32_t insert_len;
    uint32_t lines_delta;
} srx_EditorEditOp_t;
typedef struct srx_EditorViewport {
    uint32_t first_line;
    uint32_t line_count;
    uint32_t byte_len;
    uint64_t revision;
} srx_EditorViewport_t;
typedef struct srx_EditorBufferState {
    uint32_t byte_len;
    uint32_t line_count;
    uint64_t revision;
    uint8_t dirty;
} srx_EditorBufferState_t;
typedef struct { uint8_t is_ok; srx_EditorViewport_t val; uint64_t err; } srx_res_EditorViewport_t;
srx_EditorBufferState_t sn_editor_new(uint32_t initial_bytes, uint32_t initial_lines);
srx_res_EditorViewport_t sn_editor_apply_edit(srx_EditorBufferState_t *b, srx_EditorEditOp_t op);
void sn_editor_mark_saved(srx_EditorBufferState_t *b);
int main(void) {
    srx_EditorBufferState_t b = sn_editor_new(10u, 2u);
    srx_EditorEditOp_t ok = { 2u, 5u, 7u, 1u };
    srx_EditorEditOp_t bad = { 6u, 5u, 1u, 0u };
    srx_EditorEditOp_t ovf = { 0u, 0u, 4294967295u, 0u };
    srx_res_EditorViewport_t r = sn_editor_apply_edit(&b, ok);
    if (!r.is_ok || r.val.byte_len != 14u || r.val.line_count != 3u || !b.dirty) return 1;
    if (sn_editor_apply_edit(&b, bad).is_ok) return 2;
    if (sn_editor_apply_edit(&b, ovf).is_ok) return 3;
    sn_editor_mark_saved(&b);
    if (b.dirty) return 4;
    return 0;
}
"#,
    )?;

    run_kernel(
        "kit",
        &sharbh_core_dir.join("kit.sn"),
        r#"
#include <stdint.h>
typedef struct srx_KitBudget {
    uint32_t surface;
    uint32_t rss_kib;
    uint32_t frame_us;
    uint32_t theme_token_id;
} srx_KitBudget_t;
typedef struct { uint8_t is_ok; uint64_t val; } srx_res_t;
srx_res_t sn_kit_validate_budget(const srx_KitBudget_t *b);
int main(void) {
    srx_KitBudget_t ok = { 0u, 1024u, 8000u, 1u };
    srx_KitBudget_t rss = { 0u, 40000u, 8000u, 1u };
    srx_KitBudget_t fr = { 0u, 1024u, 20000u, 1u };
    srx_KitBudget_t tok = { 0u, 1024u, 8000u, 45u };
    if (!sn_kit_validate_budget(&ok).is_ok) return 1;
    if (sn_kit_validate_budget(&rss).is_ok) return 2;
    if (sn_kit_validate_budget(&fr).is_ok) return 3;
    if (sn_kit_validate_budget(&tok).is_ok) return 4;
    return 0;
}
"#,
    )?;

    run_kernel(
        "lint",
        &sharbh_core_dir.join("lint.sn"),
        r#"
#include <stdint.h>
typedef struct srx_SentenceMetrics {
    uint32_t kind;
    uint32_t word_count;
    uint32_t max_noun_cluster;
    uint8_t has_filler_verb;
    uint8_t has_contraction;
    uint8_t has_secret_prefix;
} srx_SentenceMetrics_t;
uint32_t sn_lint_check_sentence(const srx_SentenceMetrics_t *m);
int main(void) {
    srx_SentenceMetrics_t ok = { 0u, 18u, 3u, 0u, 0u, 0u };
    srx_SentenceMetrics_t lng = { 0u, 21u, 3u, 0u, 0u, 0u };
    srx_SentenceMetrics_t cl = { 1u, 10u, 4u, 0u, 0u, 0u };
    srx_SentenceMetrics_t fv = { 1u, 10u, 2u, 1u, 0u, 0u };
    srx_SentenceMetrics_t ct = { 1u, 10u, 2u, 0u, 1u, 0u };
    srx_SentenceMetrics_t sc = { 1u, 10u, 2u, 0u, 0u, 1u };
    if (sn_lint_check_sentence(&ok) != 0u) return 1;
    if (sn_lint_check_sentence(&lng) != 1u) return 2;
    if (sn_lint_check_sentence(&cl) != 2u) return 3;
    if (sn_lint_check_sentence(&fv) != 3u) return 4;
    if (sn_lint_check_sentence(&ct) != 4u) return 5;
    if (sn_lint_check_sentence(&sc) != 5u) return 6;
    return 0;
}
"#,
    )?;

    run_kernel(
        "vcs",
        &sharbh_core_dir.join("vcs.sn"),
        r#"
#include <stdint.h>
typedef struct srx_VcsGraph16 {
    uint32_t active_mask;
    uint32_t parent_idx[16];
    uint32_t commit_count;
    uint8_t require_ssh_sign;
} srx_VcsGraph16_t;
typedef struct { uint8_t is_ok; uint64_t val; } srx_res_t;
srx_VcsGraph16_t sn_vcs_new(void);
srx_res_t sn_vcs_open_worktree(srx_VcsGraph16_t *g, uint32_t slot, uint32_t parent);
srx_res_t sn_vcs_record_commit(srx_VcsGraph16_t *g, uint8_t signed_ok, uint8_t is_main, uint8_t force_push);
srx_res_t sn_vcs_close_worktree(srx_VcsGraph16_t *g, uint32_t slot);
int main(void) {
    srx_VcsGraph16_t g = sn_vcs_new();
    if (!sn_vcs_open_worktree(&g, 1u, 0u).is_ok) return 1;
    if (sn_vcs_open_worktree(&g, 1u, 0u).is_ok) return 2;
    if (sn_vcs_open_worktree(&g, 2u, 2u).is_ok) return 3;
    if (!sn_vcs_record_commit(&g, 1u, 1u, 0u).is_ok) return 4;
    if (sn_vcs_record_commit(&g, 0u, 0u, 0u).is_ok) return 5;
    if (sn_vcs_record_commit(&g, 1u, 1u, 1u).is_ok) return 6;
    if (!sn_vcs_close_worktree(&g, 1u).is_ok || g.active_mask != 0u) return 7;
    return 0;
}
"#,
    )?;

    run_kernel(
        "prangri_core",
        &prangri_core_dir.join("core.sn"),
        r#"
#include <stdint.h>
typedef struct srx_OverlayStack16 {
    uint64_t ids[16];
    uint32_t layers[16];
    uint32_t count;
    uint32_t safety_modal_count;
} srx_OverlayStack16_t;
typedef struct srx_A11yCoalescer {
    uint64_t last_stream_ms;
    uint8_t has_flushed;
    uint64_t coalesced_drops;
} srx_A11yCoalescer_t;
typedef struct { uint8_t is_ok; uint64_t val; } srx_res_t;
uint32_t sn_layer_rank(uint32_t layer);
srx_OverlayStack16_t sn_overlay_stack_new(void);
srx_res_t sn_overlay_push(srx_OverlayStack16_t *s, uint64_t id, uint32_t layer);
uint8_t sn_overlay_webview_occluded(const srx_OverlayStack16_t *s);
srx_res_t sn_overlay_pop_top(srx_OverlayStack16_t *s);
srx_res_t sn_display_validate_limits(uint32_t op_count, uint32_t clip_depth);
srx_A11yCoalescer_t sn_a11y_new(void);
uint8_t sn_a11y_should_flush_stream(srx_A11yCoalescer_t *c, uint64_t now_ms);
uint32_t sn_tv_oled_shift_mag(uint32_t tick);
uint8_t sn_tv_is_stale(uint64_t offline_secs);
int main(void) {
    srx_OverlayStack16_t s = sn_overlay_stack_new();
    srx_A11yCoalescer_t c = sn_a11y_new();
    if (sn_layer_rank(0u) != 0u || sn_layer_rank(4u) != 4u) return 1;
    if (!sn_overlay_push(&s, 11ULL, 1u).is_ok || sn_overlay_webview_occluded(&s)) return 2;
    if (!sn_overlay_push(&s, 22ULL, 4u).is_ok || !sn_overlay_webview_occluded(&s)) return 3;
    if (sn_overlay_pop_top(&s).val != 22ULL || sn_overlay_webview_occluded(&s)) return 4;
    if (!sn_display_validate_limits(100u, 8u).is_ok) return 5;
    if (sn_display_validate_limits(70000u, 8u).is_ok) return 6;
    if (!sn_a11y_should_flush_stream(&c, 100ULL)) return 7;
    if (sn_a11y_should_flush_stream(&c, 120ULL)) return 8;
    if (!sn_a11y_should_flush_stream(&c, 200ULL)) return 9;
    if (sn_tv_oled_shift_mag(10u) != 3u) return 10;
    if (!sn_tv_is_stale(60ULL) || sn_tv_is_stale(59ULL)) return 11;
    return 0;
}
"#,
    )?;

    run_kernel(
        "prangri_diff",
        &prangri_core_dir.join("diff.sn"),
        r#"
#include <stdint.h>
typedef struct srx_PixelDiffConfig {
    uint32_t max_channel_delta;
    uint64_t max_diff_ratio_ppm;
} srx_PixelDiffConfig_t;
typedef struct srx_RgbPixel {
    uint32_t r;
    uint32_t g;
    uint32_t b;
} srx_RgbPixel_t;
typedef struct srx_DiffSummary {
    uint64_t total_pixels;
    uint64_t diff_pixels;
    uint32_t max_delta;
    uint64_t diff_ratio_ppm;
    uint8_t passed;
} srx_DiffSummary_t;
typedef struct { uint8_t is_ok; uint64_t val; } srx_res_t;
typedef struct { uint8_t is_ok; srx_DiffSummary_t val; uint64_t err; } srx_res_DiffSummary_t;
srx_res_t sn_pixel_max_delta(const srx_RgbPixel_t *left, const srx_RgbPixel_t *right);
srx_res_DiffSummary_t sn_diff_evaluate(uint64_t lw, uint64_t lh, uint64_t rw, uint64_t rh, uint64_t diff_pixels, uint32_t max_delta, const srx_PixelDiffConfig_t *cfg);
srx_res_t sn_swatch_audit_complete(uint32_t states_audited);
int main(void) {
    srx_RgbPixel_t p1 = { 10u, 20u, 30u };
    srx_RgbPixel_t p2 = { 15u, 18u, 40u };
    srx_PixelDiffConfig_t cfg = { 5u, 10000ULL };
    srx_res_DiffSummary_t s;
    if (sn_pixel_max_delta(&p1, &p2).val != 10ULL) return 1;
    s = sn_diff_evaluate(100ULL, 100ULL, 100ULL, 100ULL, 50ULL, 2u, &cfg);
    if (!s.is_ok || !s.val.passed || s.val.diff_ratio_ppm != 5000ULL) return 2;
    if (sn_diff_evaluate(100ULL, 100ULL, 50ULL, 100ULL, 0ULL, 0u, &cfg).is_ok) return 3;
    if (!sn_swatch_audit_complete(44u).is_ok || sn_swatch_audit_complete(43u).is_ok) return 4;
    return 0;
}
"#,
    )?;

    run_kernel(
        "prangri_layout",
        &prangri_core_dir.join("layout.sn"),
        r#"
#include <stdint.h>
typedef struct srx_SplitResult {
    uint32_t first_extent;
    uint32_t second_extent;
} srx_SplitResult_t;
typedef struct srx_SignalGraph16 {
    uint32_t node_count;
    uint32_t parents[16];
    uint64_t values[16];
    uint32_t versions[16];
} srx_SignalGraph16_t;
typedef struct { uint8_t is_ok; uint64_t val; } srx_res_t;
srx_SplitResult_t sn_split_pane_extent(uint32_t total, uint32_t first_fixed, uint32_t gap);
srx_res_t sn_layout_check_budget(uint32_t node_count, uint32_t steps);
srx_SignalGraph16_t sn_signal_graph_new(void);
srx_res_t sn_signal_add_node(srx_SignalGraph16_t *g, uint64_t init_val);
srx_res_t sn_signal_set_parent(srx_SignalGraph16_t *g, uint32_t child, uint32_t parent);
srx_res_t sn_signal_update_value(srx_SignalGraph16_t *g, uint32_t node, uint64_t next_val);
int main(void) {
    srx_SplitResult_t sp = sn_split_pane_extent(100u, 30u, 5u);
    srx_SignalGraph16_t g = sn_signal_graph_new();
    if (sp.first_extent != 30u || sp.second_extent != 65u) return 1;
    if (!sn_layout_check_budget(100u, 1000u).is_ok) return 2;
    if (sn_layout_check_budget(10001u, 1000u).is_ok) return 3;
    if (sn_signal_add_node(&g, 1ULL).val != 0ULL) return 4;
    if (sn_signal_add_node(&g, 2ULL).val != 1ULL) return 5;
    if (!sn_signal_set_parent(&g, 1u, 0u).is_ok) return 6;
    if (sn_signal_set_parent(&g, 0u, 1u).is_ok) return 7;
    if (!sn_signal_update_value(&g, 0u, 99ULL).is_ok) return 8;
    if (g.versions[0] != 2u || g.versions[1] != 2u) return 9;
    return 0;
}
"#,
    )?;

    run_kernel(
        "prangri_platform",
        &prangri_core_dir.join("platform.sn"),
        r#"
#include <stdint.h>
typedef struct srx_GpuRecoveryState {
    uint64_t timestamps_ms[3];
    uint32_t ring_idx;
    uint32_t count;
    uint64_t wal_flushes;
    uint32_t active_backend;
} srx_GpuRecoveryState_t;
typedef struct { uint8_t is_ok; uint64_t val; } srx_res_t;
srx_GpuRecoveryState_t sn_recovery_new(void);
uint32_t sn_recovery_record_reset(srx_GpuRecoveryState_t *r, uint64_t now_ms, uint8_t has_display, uint8_t has_tty, uint8_t sw_ok);
srx_res_t sn_shm_validate_header(uint32_t magic, uint32_t version, uint32_t payload_bytes, uint64_t seq_before, uint64_t seq_after, uint32_t retries);
int main(void) {
    srx_GpuRecoveryState_t r = sn_recovery_new();
    if (sn_recovery_record_reset(&r, 1000ULL, 1u, 1u, 1u) != 0u) return 1;
    if (sn_recovery_record_reset(&r, 2000ULL, 1u, 1u, 1u) != 0u) return 2;
    if (sn_recovery_record_reset(&r, 3000ULL, 1u, 1u, 1u) != 1u) return 3;
    if (sn_recovery_record_reset(&r, 4000ULL, 0u, 1u, 0u) != 2u) return 4;
    if (sn_recovery_record_reset(&r, 5000ULL, 0u, 0u, 0u) != 3u) return 5;
    if (!sn_shm_validate_header(1397905494u, 1u, 256u, 4ULL, 4ULL, 1u).is_ok) return 6;
    if (sn_shm_validate_header(1397905494u, 1u, 256u, 3ULL, 3ULL, 1u).is_ok) return 7;
    return 0;
}
"#,
    )?;

    run_kernel(
        "prangri_render",
        &prangri_core_dir.join("render.sn"),
        r#"
#include <stdint.h>
typedef struct srx_FramePacer {
    uint32_t mode;
    uint64_t last_present_us;
    uint8_t has_presented;
} srx_FramePacer_t;
typedef struct srx_FailoverMachine {
    uint32_t backend;
    uint32_t losses;
    uint32_t atlas_rebuilds;
    uint8_t session_intact;
} srx_FailoverMachine_t;
typedef struct { uint8_t is_some; uint64_t val; } srx_opt_t;
srx_FramePacer_t sn_pacer_new(uint32_t mode);
uint64_t sn_pacer_interval_us(uint32_t mode);
srx_opt_t sn_pacer_next_deadline(const srx_FramePacer_t *p, uint64_t now_us, uint8_t dirty);
void sn_pacer_mark_presented(srx_FramePacer_t *p, uint64_t now_us);
srx_FailoverMachine_t sn_failover_new(void);
uint32_t sn_failover_on_device_lost(srx_FailoverMachine_t *m, uint64_t elapsed_ms);
int main(void) {
    srx_FramePacer_t p = sn_pacer_new(0u);
    srx_FramePacer_t d = sn_pacer_new(3u);
    srx_FailoverMachine_t fm = sn_failover_new();
    if (sn_pacer_interval_us(0u) != 8333ULL) return 1;
    if (sn_pacer_next_deadline(&p, 100ULL, 0u).is_some) return 2;
    if (sn_pacer_next_deadline(&d, 100ULL, 1u).is_some) return 3;
    if (sn_pacer_next_deadline(&p, 100ULL, 1u).val != 100ULL) return 4;
    sn_pacer_mark_presented(&p, 100ULL);
    if (sn_pacer_next_deadline(&p, 200ULL, 1u).val != 8433ULL) return 5;
    if (sn_failover_on_device_lost(&fm, 100ULL) != 0u) return 6;
    if (sn_failover_on_device_lost(&fm, 200ULL) != 1u) return 7;
    return 0;
}
"#,
    )?;

    run_kernel(
        "prangri_seam",
        &prangri_core_dir.join("seam.sn"),
        r#"
#include <stdint.h>
typedef struct srx_IntentQueue16 {
    uint32_t kinds[16];
    uint32_t payloads[16];
    uint32_t head;
    uint32_t tail;
    uint32_t len;
    uint8_t draining;
} srx_IntentQueue16_t;
typedef struct { uint8_t is_ok; uint64_t val; } srx_res_t;
srx_IntentQueue16_t sn_seam_queue_new(void);
srx_res_t sn_seam_enqueue(srx_IntentQueue16_t *q, uint32_t kind, uint32_t payload);
srx_res_t sn_seam_begin_drain(srx_IntentQueue16_t *q);
srx_res_t sn_seam_pop_next(srx_IntentQueue16_t *q);
void sn_seam_end_drain(srx_IntentQueue16_t *q);
int main(void) {
    srx_IntentQueue16_t q = sn_seam_queue_new();
    if (!sn_seam_enqueue(&q, 1u, 42u).is_ok) return 1;
    if (!sn_seam_begin_drain(&q).is_ok) return 2;
    if (sn_seam_begin_drain(&q).is_ok) return 3;
    if (sn_seam_pop_next(&q).val != 2ULL) return 4;
    if (sn_seam_pop_next(&q).is_ok) return 5;
    sn_seam_end_drain(&q);
    if (q.draining) return 6;
    return 0;
}
"#,
    )?;

    run_kernel(
        "prangri_shell",
        &prangri_core_dir.join("shell.sn"),
        r#"
#include <stdint.h>
typedef struct srx_GateTracker {
    uint32_t pass_mask;
    uint32_t recorded_count;
    uint32_t failed_count;
    uint8_t hard_fail;
} srx_GateTracker_t;
typedef struct { uint8_t is_ok; uint64_t val; } srx_res_t;
srx_GateTracker_t sn_shell_tracker_new(void);
srx_res_t sn_shell_record_gate(srx_GateTracker_t *t, uint32_t gate_idx, uint8_t passed);
uint8_t sn_shell_all_gates_passed(const srx_GateTracker_t *t);
int main(void) {
    srx_GateTracker_t t = sn_shell_tracker_new();
    for (uint32_t i = 0u; i < 20u; i += 1u) {
        if (!sn_shell_record_gate(&t, i, 1u).is_ok) return 1;
    }
    if (!sn_shell_all_gates_passed(&t)) return 2;
    if (sn_shell_record_gate(&t, 20u, 1u).is_ok) return 3;
    if (sn_shell_record_gate(&t, 3u, 0u).is_ok) return 4;
    if (sn_shell_all_gates_passed(&t)) return 5;
    return 0;
}
"#,
    )?;

    run_kernel(
        "prangri_web",
        &prangri_core_dir.join("web.sn"),
        r#"
#include <stdint.h>
typedef struct { uint8_t is_ok; uint64_t val; } srx_res_t;
srx_res_t sn_web_validate_origin(uint8_t cross_origin_isolated, uint8_t has_webcrypto);
srx_res_t sn_web_validate_pairing_ticket(uint64_t ttl_secs, uint8_t already_used);
srx_res_t sn_web_validate_relay_dial(uint8_t airgap_local, uint8_t allowlisted);
uint8_t sn_web_check_bundle_budget(uint32_t gzip_bytes, uint32_t wgsl_bytes);
uint8_t sn_web_check_tv_soak(uint32_t duration_hours, uint64_t rss_slope_bytes);
int main(void) {
    if (!sn_web_validate_origin(1u, 1u).is_ok || sn_web_validate_origin(0u, 1u).is_ok) return 1;
    if (!sn_web_validate_pairing_ticket(60ULL, 0u).is_ok || sn_web_validate_pairing_ticket(121ULL, 0u).is_ok) return 2;
    if (!sn_web_validate_relay_dial(0u, 1u).is_ok || sn_web_validate_relay_dial(1u, 1u).is_ok) return 3;
    if (!sn_web_check_bundle_budget(1024u, 512u) || sn_web_check_bundle_budget(3000000u, 512u)) return 4;
    if (!sn_web_check_tv_soak(72u, 1000ULL) || sn_web_check_tv_soak(71u, 1000ULL)) return 5;
    return 0;
}
"#,
    )?;

    // 5 additional verbatim production kernels (27 total, completing 10/10 prangri-core).
    let sn_sys_dir = repo_root.join("stdlib/sn-sys/src");
    let run_multi_kernel = |label: &str,
                            dep_mod: &str,
                            dep_path: &std::path::Path,
                            target_path: &std::path::Path,
                            harness_c: &str|
     -> Result<(), String> {
        let dep_src = fs::read_to_string(dep_path)
            .map_err(|e| format!("read {}: {e}", dep_path.display()))?;
        let target_src = fs::read_to_string(target_path)
            .map_err(|e| format!("read {}: {e}", target_path.display()))?;
        let combined = format!("mod {dep_mod} {{\n{dep_src}\n}}\n\n{target_src}\n");
        let combined_path = out_dir.join(format!("combined_{label}.sn"));
        fs::write(&combined_path, &combined).map_err(|e| e.to_string())?;
        run_kernel(label, &combined_path, harness_c)
    };

    run_kernel(
        "spsc",
        &sn_sys_dir.join("spsc.sn"),
        r#"
#include <stdint.h>
typedef struct srx_SpscRing16 {
    uint64_t buf[16];
    uint32_t head;
    uint32_t tail;
    uint32_t len;
} srx_SpscRing16_t;
typedef struct { uint8_t is_ok; uint64_t val; } srx_res_t;
typedef struct { uint8_t is_some; uint64_t val; } srx_opt_t;
srx_SpscRing16_t sn_spsc_new(void);
uint32_t sn_spsc_len(const srx_SpscRing16_t *r);
uint8_t sn_spsc_is_empty(const srx_SpscRing16_t *r);
uint8_t sn_spsc_is_full(const srx_SpscRing16_t *r);
srx_res_t sn_spsc_push(srx_SpscRing16_t *r, uint64_t value);
srx_opt_t sn_spsc_pop(srx_SpscRing16_t *r);
int main(void) {
    srx_SpscRing16_t r = sn_spsc_new();
    uint32_t i = 0u;
    if (!sn_spsc_is_empty(&r) || sn_spsc_is_full(&r) || sn_spsc_len(&r) != 0u) return 1;
    if (sn_spsc_pop(&r).is_some) return 2;
    for (i = 0u; i < 16u; i += 1u) {
        if (!sn_spsc_push(&r, (uint64_t)(100u + i)).is_ok) return 3;
    }
    if (!sn_spsc_is_full(&r) || sn_spsc_len(&r) != 16u) return 4;
    if (sn_spsc_push(&r, 999ULL).is_ok) return 5;
    for (i = 0u; i < 16u; i += 1u) {
        srx_opt_t v = sn_spsc_pop(&r);
        if (!v.is_some || v.val != (uint64_t)(100u + i)) return 6;
    }
    if (!sn_spsc_is_empty(&r) || sn_spsc_pop(&r).is_some) return 7;
    if (!sn_spsc_push(&r, 42ULL).is_ok) return 8;
    if (sn_spsc_pop(&r).val != 42ULL) return 9;
    return 0;
}
"#,
    )?;

    run_kernel(
        "widgets",
        &prangri_core_dir.join("widgets.sn"),
        r#"
#include <stdint.h>
typedef struct srx_SafetyCapsuleState {
    uint32_t tier;
    uint8_t cvd_safe;
    uint8_t minimized;
    uint8_t esc_hint_visible;
    uint8_t pending_approval;
} srx_SafetyCapsuleState_t;
uint64_t sn_viewport_thumb_height(uint64_t viewport_h, uint64_t total_h);
uint32_t sn_tv_overscan_margin_px(uint32_t extent_px);
srx_SafetyCapsuleState_t sn_safety_capsule_new(uint32_t tier, uint8_t cvd_safe, uint8_t pending_approval);
uint8_t sn_safety_handle_esc(srx_SafetyCapsuleState_t *c);
void sn_safety_minimize_explicit(srx_SafetyCapsuleState_t *c);
uint32_t sn_safety_risk_code(uint32_t tier);
int main(void) {
    srx_SafetyCapsuleState_t c = sn_safety_capsule_new(2u, 1u, 1u);
    if (sn_viewport_thumb_height(0ULL, 100ULL) != 0ULL) return 1;
    if (sn_viewport_thumb_height(100ULL, 1000ULL) != 16ULL) return 2;
    if (sn_viewport_thumb_height(200ULL, 400ULL) != 100ULL) return 3;
    if (sn_viewport_thumb_height(5000000000ULL, 10000000000ULL) != 2500000000ULL) return 4;
    if (sn_tv_overscan_margin_px(1920u) != 96u) return 5;
    if (sn_safety_handle_esc(&c) || !c.esc_hint_visible || c.minimized) return 6;
    c.pending_approval = 0u;
    if (!sn_safety_handle_esc(&c) || !c.minimized) return 7;
    c.minimized = 0u;
    c.esc_hint_visible = 1u;
    sn_safety_minimize_explicit(&c);
    if (!c.minimized || c.esc_hint_visible) return 8;
    if (sn_safety_risk_code(0u) != 0u || sn_safety_risk_code(3u) != 3u) return 9;
    return 0;
}
"#,
    )?;

    run_multi_kernel(
        "sbc",
        "math",
        &sn_base_dir.join("math.sn"),
        &prangri_core_dir.join("sbc.sn"),
        r#"
#include <stdint.h>
typedef struct srx_SwapchainSpec {
    uint32_t width;
    uint32_t height;
    uint32_t bytes_per_px;
    uint32_t stride_bytes;
    uint32_t buffer_bytes;
    uint32_t double_buffer_bytes;
} srx_SwapchainSpec_t;
typedef struct { uint8_t is_ok; srx_SwapchainSpec_t val; uint64_t err; } srx_res_SwapchainSpec_t;
typedef struct srx_DirtyRowSpan {
    uint32_t x0;
    uint32_t x1;
    uint8_t dirty;
} srx_DirtyRowSpan_t;
typedef struct srx_FrameSwapState {
    uint32_t front_slot;
    uint32_t back_slot;
    uint8_t in_flight;
    uint64_t presents;
} srx_FrameSwapState_t;
typedef struct { uint8_t is_ok; uint64_t val; } srx_res_t;
uint8_t sn_sbc_blitter_within_1080p(uint32_t width, uint32_t height);
uint32_t sn_sbc_format_bpp(uint32_t fmt);
srx_res_SwapchainSpec_t sn_sbc_compute_swapchain(uint32_t width, uint32_t height, uint32_t fmt);
uint32_t sn_sbc_pack_rgb565(uint32_t r, uint32_t g, uint32_t b);
srx_DirtyRowSpan_t sn_sbc_coalesce_span(srx_DirtyRowSpan_t cur, uint32_t x0, uint32_t x1);
srx_FrameSwapState_t sn_sbc_swap_init(void);
srx_res_t sn_sbc_swap_acquire_back(srx_FrameSwapState_t *s);
srx_res_t sn_sbc_swap_present(srx_FrameSwapState_t *s);
int main(void) {
    srx_res_SwapchainSpec_t sc;
    srx_DirtyRowSpan_t sp = { 0u, 0u, 0u };
    srx_FrameSwapState_t sw = sn_sbc_swap_init();
    srx_res_t r;
    if (!sn_sbc_blitter_within_1080p(1920u, 1080u) || sn_sbc_blitter_within_1080p(1921u, 1080u)) return 1;
    if (sn_sbc_format_bpp(0u) != 1u || sn_sbc_format_bpp(3u) != 4u) return 2;
    if (sn_sbc_compute_swapchain(0u, 100u, 1u).is_ok) return 3;
    if (sn_sbc_compute_swapchain(2000u, 100u, 1u).is_ok) return 4;
    sc = sn_sbc_compute_swapchain(320u, 240u, 1u);
    if (!sc.is_ok || sc.val.stride_bytes != 640u || sc.val.double_buffer_bytes != 307200u) return 5;
    if (sn_sbc_pack_rgb565(255u, 255u, 255u) != 65535u || sn_sbc_pack_rgb565(0u, 0u, 0u) != 0u) return 6;
    sp = sn_sbc_coalesce_span(sp, 10u, 20u);
    sp = sn_sbc_coalesce_span(sp, 5u, 30u);
    if (!sp.dirty || sp.x0 != 5u || sp.x1 != 30u) return 7;
    if (sn_sbc_swap_present(&sw).is_ok) return 8;
    r = sn_sbc_swap_acquire_back(&sw);
    if (!r.is_ok || r.val != 1ULL) return 9;
    if (sn_sbc_swap_acquire_back(&sw).is_ok) return 10;
    r = sn_sbc_swap_present(&sw);
    if (!r.is_ok || r.val != 1ULL || sw.presents != 1ULL) return 11;
    return 0;
}
"#,
    )?;

    run_multi_kernel(
        "entropy",
        "crypto",
        &sn_base_dir.join("crypto.sn"),
        &sn_sys_dir.join("entropy.sn"),
        r#"
#include <stdint.h>
typedef struct srx_EntropyHealth {
    uint32_t stepping;
    uint32_t rct_cutoff;
    uint8_t rct_has_last;
    uint8_t rct_last;
    uint32_t rct_run_len;
    uint32_t apt_cutoff;
    uint8_t apt_has_ref;
    uint8_t apt_ref;
    uint32_t apt_window_count;
    uint32_t apt_matches;
    uint32_t startup_samples;
    uint32_t startup_target;
    uint64_t bytes_since_reseed;
    uint8_t power_loss_reseed_required;
    uint8_t faulted;
} srx_EntropyHealth_t;
typedef struct { uint8_t is_ok; srx_EntropyHealth_t val; uint64_t err; } srx_res_EntropyHealth_t;
typedef struct { uint8_t is_ok; uint64_t val; } srx_res_t;
uint32_t sn_stepping_startup_target(uint32_t s);
srx_EntropyHealth_t sn_entropy_new(uint32_t stepping);
srx_res_EntropyHealth_t sn_entropy_with_cutoffs(uint32_t stepping, uint32_t rct_cutoff, uint32_t apt_cutoff);
uint8_t sn_entropy_is_ready(const srx_EntropyHealth_t *e);
srx_res_t sn_entropy_feed_raw_sample(srx_EntropyHealth_t *e, uint8_t sample);
void sn_entropy_notify_power_loss(srx_EntropyHealth_t *e);
void sn_entropy_reset_and_reseed(srx_EntropyHealth_t *e);
srx_res_t sn_entropy_consume_budget(srx_EntropyHealth_t *e, uint64_t out_len);
int main(void) {
    srx_EntropyHealth_t e = sn_entropy_new(0u);
    srx_res_EntropyHealth_t bad = sn_entropy_with_cutoffs(0u, 1u, 100u);
    uint32_t i = 0u;
    if (sn_stepping_startup_target(1u) != 128u || sn_stepping_startup_target(2u) != 64u) return 1;
    if (bad.is_ok || sn_entropy_with_cutoffs(0u, 10u, 999u).is_ok) return 2;
    if (sn_entropy_is_ready(&e) || sn_entropy_consume_budget(&e, 16ULL).is_ok) return 3;
    for (i = 0u; i < 64u; i += 1u) {
        if (!sn_entropy_feed_raw_sample(&e, (uint8_t)(i & 255u)).is_ok) return 4;
    }
    if (!sn_entropy_is_ready(&e)) return 5;
    if (!sn_entropy_consume_budget(&e, 64ULL).is_ok) return 6;
    if (sn_entropy_consume_budget(&e, 70000ULL).is_ok || sn_entropy_is_ready(&e)) return 7;
    sn_entropy_notify_power_loss(&e);
    if (sn_entropy_is_ready(&e)) return 8;
    for (i = 0u; i < 31u; i += 1u) {
        srx_res_t r = sn_entropy_feed_raw_sample(&e, 7u);
        if (i == 30u && r.is_ok) return 9;
    }
    if (!e.faulted || sn_entropy_feed_raw_sample(&e, 1u).is_ok) return 10;
    sn_entropy_reset_and_reseed(&e);
    if (e.faulted || sn_entropy_is_ready(&e)) return 11;
    return 0;
}
"#,
    )?;

    run_multi_kernel(
        "pty",
        "spsc",
        &sn_sys_dir.join("spsc.sn"),
        &sharbh_core_dir.join("pty.sn"),
        r#"
#include <stdint.h>
typedef struct srx_spsc__SpscRing16 {
    uint64_t buf[16];
    uint32_t head;
    uint32_t tail;
    uint32_t len;
} srx_spsc__SpscRing16_t;
typedef struct srx_PtyTerm16 {
    uint32_t cols;
    uint32_t rows;
    uint32_t cursor_col;
    uint32_t cursor_row;
    srx_spsc__SpscRing16_t tx_ring;
    uint32_t dropped_ctl;
} srx_PtyTerm16_t;
typedef struct { uint8_t is_ok; srx_PtyTerm16_t val; uint64_t err; } srx_res_PtyTerm16_t;
typedef struct { uint8_t is_ok; uint64_t val; } srx_res_t;
typedef struct { uint8_t is_some; uint64_t val; } srx_opt_t;
srx_res_PtyTerm16_t sn_pty_new(uint32_t cols, uint32_t rows);
srx_res_t sn_pty_resize(srx_PtyTerm16_t *p, uint32_t cols, uint32_t rows);
srx_res_t sn_pty_enqueue_byte(srx_PtyTerm16_t *p, uint8_t byte);
srx_opt_t sn_pty_drain_next(srx_PtyTerm16_t *p);
int main(void) {
    srx_res_PtyTerm16_t pr = sn_pty_new(80u, 24u);
    srx_PtyTerm16_t p;
    srx_opt_t d;
    if (sn_pty_new(0u, 24u).is_ok || sn_pty_new(80u, 300u).is_ok) return 1;
    if (!pr.is_ok) return 2;
    p = pr.val;
    if (!sn_pty_enqueue_byte(&p, 0u).is_ok || p.dropped_ctl != 1u) return 3;
    if (!sn_pty_enqueue_byte(&p, 'A').is_ok || p.cursor_col != 1u) return 4;
    if (!sn_pty_enqueue_byte(&p, '\n').is_ok || p.cursor_col != 0u || p.cursor_row != 1u) return 5;
    if (!sn_pty_enqueue_byte(&p, 'B').is_ok || p.cursor_col != 1u) return 6;
    if (!sn_pty_enqueue_byte(&p, '\r').is_ok || p.cursor_col != 0u) return 7;
    if (!sn_pty_resize(&p, 10u, 1u).is_ok || p.cursor_row != 0u) return 8;
    d = sn_pty_drain_next(&p);
    if (!d.is_some || d.val != (uint64_t)'A') return 9;
    d = sn_pty_drain_next(&p);
    if (!d.is_some || d.val != (uint64_t)'\n') return 10;
    return 0;
}
"#,
    )?;

    // 4 additional verbatim production kernels (31 total, completing 10/10 prangri-core,
    // 7/7 sharbh-core, 4/4 sn-sys, and 4/6 sn-base).
    let run_mods_kernel = |label: &str,
                           deps: &[(&str, &std::path::Path)],
                           target_path: &std::path::Path,
                           harness_c: &str|
     -> Result<(), String> {
        let mut combined = String::new();
        for &(mod_name, dep_path) in deps {
            let dep_src = fs::read_to_string(dep_path)
                .map_err(|e| format!("read {}: {e}", dep_path.display()))?;
            combined.push_str(&format!("mod {mod_name} {{\n{dep_src}\n}}\n\n"));
        }
        let target_src = fs::read_to_string(target_path)
            .map_err(|e| format!("read {}: {e}", target_path.display()))?;
        combined.push_str(&target_src);
        combined.push('\n');
        let combined_path = out_dir.join(format!("combined_{label}.sn"));
        fs::write(&combined_path, &combined).map_err(|e| e.to_string())?;
        run_kernel(label, &combined_path, harness_c)
    };

    run_kernel(
        "lease",
        &sn_base_dir.join("lease.sn"),
        r#"
#include <stdint.h>
typedef struct srx_SlabPool16 {
    uint32_t states[16];
    uint32_t gens[16];
    uint32_t draining_cap;
    uint32_t live_count;
    uint32_t draining_count;
} srx_SlabPool16_t;
typedef struct { uint8_t is_ok; uint64_t val; } srx_res_t;
srx_SlabPool16_t sn_slab_new(uint32_t draining_cap);
srx_res_t sn_slab_acquire(srx_SlabPool16_t *pool);
srx_res_t sn_slab_state_of(const srx_SlabPool16_t *pool, uint64_t lease);
srx_res_t sn_slab_begin_drain(srx_SlabPool16_t *pool, uint64_t lease);
srx_res_t sn_slab_complete_drain(srx_SlabPool16_t *pool, uint64_t lease);
srx_res_t sn_slab_release_live(srx_SlabPool16_t *pool, uint64_t lease);
int main(void) {
    srx_SlabPool16_t pool = sn_slab_new(2u);
    srx_res_t r0 = sn_slab_acquire(&pool);
    uint64_t h0;
    uint32_t i = 0u;
    if (!r0.is_ok) return 1;
    h0 = r0.val;
    if ((uint32_t)(h0 & 4294967295ULL) != 0u) return 2;
    if ((uint32_t)(h0 >> 32) != 1u) return 3;
    if (!sn_slab_state_of(&pool, h0).is_ok || sn_slab_state_of(&pool, h0).val != 1ULL) return 4;
    if (!sn_slab_begin_drain(&pool, h0).is_ok) return 5;
    if (sn_slab_state_of(&pool, h0).val != 2ULL) return 6;
    if (sn_slab_release_live(&pool, h0).is_ok) return 7;
    if (!sn_slab_complete_drain(&pool, h0).is_ok) return 8;
    if (sn_slab_state_of(&pool, h0).is_ok) return 9;
    if (sn_slab_complete_drain(&pool, 0ULL).is_ok) return 10;
    for (i = 0u; i < 16u; i += 1u) {
        if (!sn_slab_acquire(&pool).is_ok) return 11;
    }
    if (sn_slab_acquire(&pool).is_ok) return 12;
    return 0;
}
"#,
    )?;

    run_mods_kernel(
        "reactor",
        &[("lease", &sn_base_dir.join("lease.sn"))],
        &sn_sys_dir.join("reactor.sn"),
        r#"
#include <stdint.h>
typedef struct srx_lease__SlabPool16 {
    uint32_t states[16];
    uint32_t gens[16];
    uint32_t draining_cap;
    uint32_t live_count;
    uint32_t draining_count;
} srx_lease__SlabPool16_t;
typedef struct srx_BlockFfiPools {
    uint32_t net_active;
    uint32_t net_cap;
    uint32_t fs_active;
    uint32_t fs_cap;
    uint32_t db_active;
    uint32_t db_cap;
} srx_BlockFfiPools_t;
typedef struct srx_CoreReactor16 {
    srx_lease__SlabPool16_t pool;
    uint32_t fd_ids[16];
    uint64_t cancel_deadlines_ns[16];
    uint64_t lease_raws[16];
    uint8_t slot_states[16];
    uint32_t wait_mode;
    uint32_t escalated_count;
    uint32_t stuck_fd_escalations;
    uint32_t slab_exhausted_events;
    uint32_t post_free_writes;
} srx_CoreReactor16_t;
typedef struct { uint8_t is_ok; uint64_t val; } srx_res_t;
srx_BlockFfiPools_t sn_block_pools_new(uint32_t net_cap, uint32_t fs_cap, uint32_t db_cap);
srx_res_t sn_block_pools_acquire(srx_BlockFfiPools_t *p, uint32_t kind);
srx_res_t sn_block_pools_release(srx_BlockFfiPools_t *p, uint32_t kind);
uint32_t sn_block_pools_active(const srx_BlockFfiPools_t *p, uint32_t kind);
srx_CoreReactor16_t sn_reactor_new(uint32_t draining_cap, uint32_t wait_mode);
srx_res_t sn_reactor_submit_io(srx_CoreReactor16_t *r, uint32_t fd_id);
srx_res_t sn_reactor_cancel_io(srx_CoreReactor16_t *r, uint64_t lease, uint64_t now_ns, uint64_t drain_timeout_ns);
srx_res_t sn_reactor_complete_io(srx_CoreReactor16_t *r, uint64_t lease);
uint32_t sn_reactor_escalated_count(const srx_CoreReactor16_t *r);
uint8_t sn_reactor_has_unreported_escalations(const srx_CoreReactor16_t *r);
uint32_t sn_reactor_sweep_stuck_drains_capped(srx_CoreReactor16_t *r, uint64_t now_ns, uint32_t *out_fds, uint32_t max_out);
uint32_t sn_reactor_complete_escalated_fd(srx_CoreReactor16_t *r, uint32_t fd_id);
int main(void) {
    srx_BlockFfiPools_t bp = sn_block_pools_new(1u, 1u, 1u);
    srx_CoreReactor16_t r = sn_reactor_new(2u, 0u);
    srx_res_t h1;
    srx_res_t h2;
    uint32_t out_fds[16] = { 0 };
    if (!sn_block_pools_acquire(&bp, 0u).is_ok || sn_block_pools_active(&bp, 0u) != 1u) return 1;
    if (sn_block_pools_acquire(&bp, 0u).is_ok) return 2;
    if (!sn_block_pools_release(&bp, 0u).is_ok || sn_block_pools_active(&bp, 0u) != 0u) return 3;
    h1 = sn_reactor_submit_io(&r, 42u);
    if (!h1.is_ok) return 4;
    if (!sn_reactor_cancel_io(&r, h1.val, 100ULL, 50ULL).is_ok) return 5;
    if (sn_reactor_sweep_stuck_drains_capped(&r, 149ULL, out_fds, 4u) != 0u) return 6;
    if (sn_reactor_sweep_stuck_drains_capped(&r, 150ULL, out_fds, 4u) != 1u || out_fds[0] != 42u) return 7;
    if (sn_reactor_escalated_count(&r) != 1u || sn_reactor_has_unreported_escalations(&r)) return 8;
    if (sn_reactor_complete_io(&r, h1.val).is_ok) return 9;
    if (sn_reactor_complete_escalated_fd(&r, 42u) != 1u || sn_reactor_escalated_count(&r) != 0u) return 10;
    h2 = sn_reactor_submit_io(&r, 7u);
    if (!h2.is_ok || !sn_reactor_complete_io(&r, h2.val).is_ok) return 11;
    if (sn_reactor_complete_io(&r, h2.val).is_ok) return 12;
    return 0;
}
"#,
    )?;

    run_mods_kernel(
        "vault",
        &[
            ("crypto", &sn_base_dir.join("crypto.sn")),
            ("entropy", &sn_sys_dir.join("entropy.sn")),
            ("lease", &sn_base_dir.join("lease.sn")),
        ],
        &sn_sys_dir.join("vault.sn"),
        r#"
#include <stdint.h>
typedef struct srx_lease__SlabPool16 {
    uint32_t states[16];
    uint32_t gens[16];
    uint32_t draining_cap;
    uint32_t live_count;
    uint32_t draining_count;
} srx_lease__SlabPool16_t;
typedef struct srx_entropy__EntropyHealth {
    uint32_t stepping;
    uint32_t rct_cutoff;
    uint8_t rct_has_last;
    uint8_t rct_last;
    uint32_t rct_run_len;
    uint32_t apt_cutoff;
    uint8_t apt_has_ref;
    uint8_t apt_ref;
    uint32_t apt_window_count;
    uint32_t apt_matches;
    uint32_t startup_samples;
    uint32_t startup_target;
    uint64_t bytes_since_reseed;
    uint8_t power_loss_reseed_required;
    uint8_t faulted;
} srx_entropy__EntropyHealth_t;
typedef struct srx_crypto__PqcVersionFloor {
    uint16_t min_version;
} srx_crypto__PqcVersionFloor_t;
typedef struct srx_McuVault8 {
    srx_lease__SlabPool16_t pool;
    srx_entropy__EntropyHealth_t entropy;
    srx_crypto__PqcVersionFloor_t floor;
    uint32_t profile;
    uint16_t slot_suites[16];
    uint32_t slot_task_ids[16];
    uint64_t slot_handles[16];
    uint32_t active_keys;
    uint32_t revoked_count;
} srx_McuVault8_t;
typedef struct { uint8_t is_ok; uint64_t val; } srx_res_t;
srx_McuVault8_t sn_vault_new(uint32_t profile, uint32_t stepping);
srx_res_t sn_vault_feed_entropy(srx_McuVault8_t *v, uint8_t sample);
uint8_t sn_vault_is_ready(const srx_McuVault8_t *v);
uint16_t sn_vault_min_envelope_version(const srx_McuVault8_t *v);
uint16_t sn_vault_observe_caps(srx_McuVault8_t *v, uint64_t cap_flags);
srx_res_t sn_vault_keygen_handle(srx_McuVault8_t *v, uint32_t suite, uint32_t task_id);
srx_res_t sn_vault_authorize_sign(const srx_McuVault8_t *v, uint64_t handle, uint32_t suite);
srx_res_t sn_vault_revoke_slot(srx_McuVault8_t *v, uint64_t handle);
void sn_vault_notify_power_loss(srx_McuVault8_t *v);
int main(void) {
    srx_McuVault8_t v = sn_vault_new(1u, 0u);
    uint32_t i = 0u;
    srx_res_t h;
    if (sn_vault_is_ready(&v)) return 1;
    if (sn_vault_min_envelope_version(&v) != 1u) return 2;
    if (sn_vault_observe_caps(&v, 131072ULL) != 2u || sn_vault_min_envelope_version(&v) != 2u) return 3;
    for (i = 0u; i < 64u; i += 1u) {
        if (!sn_vault_feed_entropy(&v, (uint8_t)(i & 255u)).is_ok) return 4;
    }
    if (!sn_vault_is_ready(&v)) return 5;
    h = sn_vault_keygen_handle(&v, 2u, 9u);
    if (!h.is_ok) return 6;
    if (!sn_vault_authorize_sign(&v, h.val, 2u).is_ok) return 7;
    if (sn_vault_authorize_sign(&v, h.val, 0u).is_ok) return 8;
    if (!sn_vault_revoke_slot(&v, h.val).is_ok) return 9;
    if (sn_vault_authorize_sign(&v, h.val, 2u).is_ok) return 10;
    sn_vault_notify_power_loss(&v);
    if (sn_vault_is_ready(&v)) return 11;
    return 0;
}
"#,
    )?;

    run_mods_kernel(
        "srxd",
        &[
            ("math", &sn_base_dir.join("math.sn")),
            ("lease", &sn_base_dir.join("lease.sn")),
            ("reactor", &sn_sys_dir.join("reactor.sn")),
        ],
        &sharbh_core_dir.join("srxd.sn"),
        r#"
#include <stdint.h>
typedef struct srx_lease__SlabPool16 {
    uint32_t states[16];
    uint32_t gens[16];
    uint32_t draining_cap;
    uint32_t live_count;
    uint32_t draining_count;
} srx_lease__SlabPool16_t;
typedef struct srx_DaemonState16 {
    srx_lease__SlabPool16_t pool;
    uint32_t session_kinds[16];
    uint32_t abi_version;
    uint32_t active_sessions;
    uint64_t total_accepted;
} srx_DaemonState16_t;
typedef struct { uint8_t is_ok; uint64_t val; } srx_res_t;
srx_DaemonState16_t sn_daemon_new(void);
srx_res_t sn_daemon_verify_handshake(const srx_DaemonState16_t *d, uint32_t caller_abi);
srx_res_t sn_daemon_open_session(srx_DaemonState16_t *d, uint32_t caller_abi, uint32_t kind);
srx_res_t sn_daemon_drain_session(srx_DaemonState16_t *d, uint64_t h);
srx_res_t sn_daemon_finish_drain(srx_DaemonState16_t *d, uint64_t h);
srx_res_t sn_daemon_close_session(srx_DaemonState16_t *d, uint64_t h);
int main(void) {
    srx_DaemonState16_t d = sn_daemon_new();
    srx_res_t s1;
    srx_res_t s2;
    if (!sn_daemon_verify_handshake(&d, 1u).is_ok) return 1;
    if (sn_daemon_verify_handshake(&d, 99u).is_ok) return 2;
    if (sn_daemon_open_session(&d, 99u, 1u).is_ok) return 3;
    s1 = sn_daemon_open_session(&d, 1u, 3u);
    if (!s1.is_ok || d.active_sessions != 1u || d.total_accepted != 1ULL) return 4;
    if (!sn_daemon_drain_session(&d, s1.val).is_ok) return 5;
    if (sn_daemon_close_session(&d, s1.val).is_ok) return 6;
    if (!sn_daemon_finish_drain(&d, s1.val).is_ok || d.active_sessions != 0u) return 7;
    if (sn_daemon_finish_drain(&d, s1.val).is_ok) return 8;
    s2 = sn_daemon_open_session(&d, 1u, 4u);
    if (!s2.is_ok || !sn_daemon_close_session(&d, s2.val).is_ok || d.active_sessions != 0u) return 9;
    return 0;
}
"#,
    )?;

    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn selfhost_stage2_host_compiles_full_compiler_lpce_and_matches_stage1() -> Result<(), String> {
    let Some((cc, is_msvc)) = detect_c11_cc() else {
        return Ok(());
    };
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let live_pkg_dir = manifest_dir.join("../../wave4/selfhost");
    let live_src_dir = live_pkg_dir.join("src");
    let live_lex_src =
        fs::read_to_string(live_src_dir.join("lex.sn")).map_err(|e| format!("read lex.sn: {e}"))?;
    let live_parse_src = fs::read_to_string(live_src_dir.join("parse.sn"))
        .map_err(|e| format!("read parse.sn: {e}"))?;
    let live_check_src = fs::read_to_string(live_src_dir.join("check.sn"))
        .map_err(|e| format!("read check.sn: {e}"))?;
    let live_emit_src = fs::read_to_string(live_src_dir.join("emit.sn"))
        .map_err(|e| format!("read emit.sn: {e}"))?;

    let dir = temp_dir("lpce_selfhost");
    let host_pkg_dir = dir.join("stage2_host_lpce");
    let host_src_dir = host_pkg_dir.join("src");
    fs::create_dir_all(&host_src_dir).map_err(|e| e.to_string())?;
    fs::write(
        host_pkg_dir.join("sn.toml"),
        "[package]\nname = \"stage2_host_lpce\"\nversion = \"0.4.0\"\nentry = \"src/lib.sn\"\n\n[dependencies]\n",
    )
    .map_err(|e| e.to_string())?;

    let mut host_lex = live_lex_src.clone();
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
        "pub const TOK_CAP: U32 = 131072",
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
            &format!("{name}: [{ty}; 131072]"),
            name,
        )?;
        replace_exact_once(
            &mut host_lex,
            &format!("{name}: [0; 1024]"),
            &format!("{name}: [0; 131072]"),
            name,
        )?;
    }

    let mut host_parse = live_parse_src.clone();
    scale_ast_group(
        &mut host_parse,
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
    )?;
    scale_ast_group(
        &mut host_parse,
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
        256,
    )?;
    scale_ast_group(
        &mut host_parse,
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
    )?;
    scale_ast_group(
        &mut host_parse,
        "INIT_CAP",
        &[
            ("si_name_st", "U32", "0"),
            ("si_name_ln", "U32", "0"),
            ("si_name_h", "U64", "0"),
            ("si_expr", "U32", "0"),
        ],
        64,
        256,
    )?;
    scale_ast_group(
        &mut host_parse,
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
    )?;
    scale_ast_group(
        &mut host_parse,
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
    )?;
    scale_ast_group(
        &mut host_parse,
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
    )?;
    scale_ast_group(
        &mut host_parse,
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
        16384,
    )?;
    scale_ast_group(
        &mut host_parse,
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
        61440,
    )?;
    scale_ast_group(
        &mut host_parse,
        "CALL_ARG_CAP",
        &[("ca_expr", "U32", "0")],
        256,
        12288,
    )?;
    scale_ast_group(
        &mut host_parse,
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
        128,
    )?;
    scale_ast_group(
        &mut host_parse,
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
    )?;
    scale_ast_group(
        &mut host_parse,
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
        128,
    )?;

    let mut host_emit = live_emit_src.clone();
    replace_exact_once(
        &mut host_emit,
        "pub const OUT_CAP: U32 = 16384",
        "pub const OUT_CAP: U32 = 1572864",
        "OUT_CAP",
    )?;
    replace_exact_once(
        &mut host_emit,
        "bytes: [U8; 16384]",
        "bytes: [U8; 1572864]",
        "OutBuf.bytes",
    )?;
    replace_exact_once(
        &mut host_emit,
        "bytes: [0; 16384]",
        "bytes: [0; 1572864]",
        "out_new",
    )?;

    let host_lib = "\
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
    fs::write(host_src_dir.join("lex.sn"), &host_lex).map_err(|e| e.to_string())?;
    fs::write(host_src_dir.join("parse.sn"), &host_parse).map_err(|e| e.to_string())?;
    fs::write(host_src_dir.join("check.sn"), &live_check_src).map_err(|e| e.to_string())?;
    fs::write(host_src_dir.join("emit.sn"), &host_emit).map_err(|e| e.to_string())?;
    fs::write(host_src_dir.join("lib.sn"), host_lib).map_err(|e| e.to_string())?;

    let (_loaded, ir_host) = srx_sn::pkg::check_package_with_profile(
        &host_pkg_dir.join("sn.toml"),
        srx_sn::ir::TargetProfile::HostOsSlab,
    )
    .map_err(|e| format!("check stage2_host_lpce: {e:?}"))?;

    let out_dir = dir.join("c11");
    let abi_dir = out_dir.join("abi");
    let host_art = srx_sn::c11::emit_c11(&ir_host, "stage2_host_lpce")
        .map_err(|e| format!("emit_c11 stage2_host_lpce: {e:?}"))?;
    srx_sn::c11::write_artifacts(&host_art, &out_dir, &abi_dir, "stage2_host_lpce")?;

    let driver = out_dir.join("driver.c");
    fs::write(
        &driver,
        r#"
#define _CRT_SECURE_NO_WARNINGS 1
#include "stage2_host_lpce.h"
#include <stdio.h>
#include <stdlib.h>

int main(int argc, char **argv) {
    if (argc != 3) return 1;
    srx_lex__SrcBuf_t *src = (srx_lex__SrcBuf_t *)calloc(1u, sizeof(*src));
    srx_lex__TokBuf_t *toks = (srx_lex__TokBuf_t *)calloc(1u, sizeof(*toks));
    srx_parse__AstBuf_t *ast = (srx_parse__AstBuf_t *)calloc(1u, sizeof(*ast));
    srx_emit__OutBuf_t *out = (srx_emit__OutBuf_t *)calloc(1u, sizeof(*out));
    FILE *fin = NULL;
    FILE *fout = NULL;
    int ch = 0;
    uint32_t rc = 0u;
    if (!src || !toks || !ast || !out) {
        free(src); free(toks); free(ast); free(out);
        return 2;
    }
    fin = fopen(argv[1], "rb");
    if (!fin) {
        free(src); free(toks); free(ast); free(out);
        return 3;
    }
    while ((ch = fgetc(fin)) != EOF) {
        if (src->len >= 1048576u) {
            fclose(fin);
            free(src); free(toks); free(ast); free(out);
            return 4;
        }
        src->bytes.data[src->len] = (uint8_t)ch;
        src->len += 1u;
    }
    fclose(fin);
    rc = sn_stage2_compile(src, toks, ast, out);
    if (rc != 0u) {
        fprintf(stderr,
            "stage2_host_lpce compile(%s) failed: rc=%u (len=%u toks=%u mods=%u imps=%u consts=%u structs=%u fields=%u inits=%u fns=%u params=%u stmts=%u exprs=%u cargs=%u out=%u ovf=%u)\n",
            argv[1], rc, src->len, toks->count, ast->mod_count, ast->imp_count, ast->cn_count,
            ast->sd_count, ast->sf_count, ast->si_count, ast->fn_count, ast->p_count,
            ast->st_count, ast->ex_count, ast->ca_count, out->len, (unsigned)out->overflow);
        free(src); free(toks); free(ast); free(out);
        return 5;
    }
    if (out->overflow) {
        fprintf(stderr, "stage2_host_lpce output overflow on %s (len=%u)\n", argv[1], out->len);
        free(src); free(toks); free(ast); free(out);
        return 6;
    }
    fout = fopen(argv[2], "wb");
    if (!fout) {
        free(src); free(toks); free(ast); free(out);
        return 7;
    }
    if (fwrite(out->bytes.data, 1u, (size_t)out->len, fout) != (size_t)out->len) {
        fclose(fout);
        free(src); free(toks); free(ast); free(out);
        return 8;
    }
    fclose(fout);
    free(src); free(toks); free(ast); free(out);
    return 0;
}
"#,
    )
    .map_err(|e| e.to_string())?;

    let host_bin = out_dir.join(if is_msvc {
        "stage2_host_lpce.exe"
    } else {
        "stage2_host_lpce"
    });
    compile_c11_opt(
        &cc,
        is_msvc,
        &out_dir,
        &abi_dir,
        &["stage2_host_lpce.c", "driver.c"],
        &host_bin,
        true,
        true,
    )?;

    // Assemble the live 4-module compiler source (lex + parse + check + emit) in memory.
    let lpce_src = format!(
        "mod lex {{\n{live_lex_src}\n}}\nmod parse {{\n{live_parse_src}\n}}\nmod check {{\n{live_check_src}\n}}\nmod emit {{\n{live_emit_src}\n}}\n"
    );
    let lpce_in = out_dir.join("lpce_modules.sn");
    let lpce_c1 = out_dir.join("lpce_1.c");
    let lpce_c2 = out_dir.join("lpce_2.c");
    fs::write(&lpce_in, &lpce_src).map_err(|e| e.to_string())?;

    for out_c in [&lpce_c1, &lpce_c2] {
        let r = Command::new(&host_bin)
            .arg(&lpce_in)
            .arg(out_c)
            .output()
            .map_err(|e| format!("run stage2_host_lpce on lpce_modules.sn: {e}"))?;
        assert!(
            r.status.success(),
            "stage2_host_lpce failed compiling lex+parse+check+emit ({:?}): {}",
            r.status.code(),
            String::from_utf8_lossy(&r.stderr)
        );
    }
    let c1_bytes = fs::read(&lpce_c1).map_err(|e| e.to_string())?;
    let c2_bytes = fs::read(&lpce_c2).map_err(|e| e.to_string())?;
    assert!(!c1_bytes.is_empty(), "empty lpce_1.c");
    assert_eq!(
        srx_sn::sha256::sha256_hex(&c1_bytes),
        srx_sn::sha256::sha256_hex(&c2_bytes),
        "non-deterministic SHA-256 on repeated 4-module lex+parse+check+emit self-compilation"
    );
    let c1_text = String::from_utf8_lossy(&c1_bytes);
    for needle in [
        "sn_lex__lex_all",
        "sn_parse__parse_module",
        "sn_check__check_module",
        "sn_emit__emit_c11_buf",
        "typedef struct srx_parse__AstBuf",
        "typedef struct srx_emit__OutBuf",
    ] {
        assert!(
            c1_text.contains(needle),
            "missing '{needle}' in self-compiled lpce_1.c"
        );
    }

    // Prove the 3-stage self-hosting fixed point: Stage 1 -> Stage 2a -> Stage 2b == Stage 2c.
    let lpce_host_src = format!(
        "mod lex {{\n{host_lex}\n}}\nmod parse {{\n{host_parse}\n}}\nmod check {{\n{live_check_src}\n}}\nmod emit {{\n{host_emit}\n}}\n"
    );
    let lpce_host_in = out_dir.join("lpce_host.sn");
    let stage2b_c = out_dir.join("stage2b.c");
    let stage2c_c = out_dir.join("stage2c.c");
    let lpce_from_2b_c = out_dir.join("lpce_from_2b.c");
    fs::write(&lpce_host_in, &lpce_host_src).map_err(|e| e.to_string())?;

    let r2b = Command::new(&host_bin)
        .arg(&lpce_host_in)
        .arg(&stage2b_c)
        .output()
        .map_err(|e| format!("run stage2a on lpce_host.sn: {e}"))?;
    assert!(
        r2b.status.success(),
        "stage2a failed compiling host-scaled 4-module compiler ({:?}): {}",
        r2b.status.code(),
        String::from_utf8_lossy(&r2b.stderr)
    );

    let stage2b_driver = out_dir.join("stage2b_driver.c");
    fs::write(
        &stage2b_driver,
        r#"
#define _CRT_SECURE_NO_WARNINGS 1
#include "stage2b.c"
#include <stdio.h>
#include <stdlib.h>

int main(int argc, char **argv) {
    if (argc != 3) return 1;
    srx_lex__SrcBuf_t *src = (srx_lex__SrcBuf_t *)calloc(1u, sizeof(*src));
    srx_lex__TokBuf_t *toks = (srx_lex__TokBuf_t *)calloc(1u, sizeof(*toks));
    srx_parse__AstBuf_t *ast = (srx_parse__AstBuf_t *)calloc(1u, sizeof(*ast));
    srx_emit__OutBuf_t *out = (srx_emit__OutBuf_t *)calloc(1u, sizeof(*out));
    FILE *fin = NULL;
    FILE *fout = NULL;
    int ch = 0;
    uint32_t rc = 0u;
    if (!src || !toks || !ast || !out) {
        free(src); free(toks); free(ast); free(out);
        return 2;
    }
    fin = fopen(argv[1], "rb");
    if (!fin) {
        free(src); free(toks); free(ast); free(out);
        return 3;
    }
    while ((ch = fgetc(fin)) != EOF) {
        if (src->len >= 1048576u) {
            fclose(fin);
            free(src); free(toks); free(ast); free(out);
            return 4;
        }
        src->bytes[src->len] = (uint8_t)ch;
        src->len += 1u;
    }
    fclose(fin);
    rc = sn_lex__lex_all(src, toks);
    if (rc == 0u) rc = sn_parse__parse_module(toks, ast);
    if (rc == 0u) rc = sn_check__check_module(ast);
    if (rc == 0u) rc = sn_emit__emit_c11_buf(src, ast, out);
    if (rc != 0u || out->overflow) {
        fprintf(stderr, "stage2b compile(%s) failed: rc=%u ovf=%u (toks=%u fns=%u stmts=%u exprs=%u cargs=%u out=%u)\n",
            argv[1], rc, (unsigned)out->overflow, toks->count, ast->fn_count, ast->st_count, ast->ex_count, ast->ca_count, out->len);
        free(src); free(toks); free(ast); free(out);
        return 5;
    }
    fout = fopen(argv[2], "wb");
    if (!fout) {
        free(src); free(toks); free(ast); free(out);
        return 6;
    }
    if (fwrite(out->bytes, 1u, (size_t)out->len, fout) != (size_t)out->len) {
        fclose(fout);
        free(src); free(toks); free(ast); free(out);
        return 7;
    }
    fclose(fout);
    free(src); free(toks); free(ast); free(out);
    return 0;
}
"#,
    )
    .map_err(|e| e.to_string())?;
    let stage2b_bin = out_dir.join(if is_msvc { "stage2b.exe" } else { "stage2b" });
    compile_c11_opt(
        &cc,
        is_msvc,
        &out_dir,
        &out_dir,
        &["stage2b_driver.c"],
        &stage2b_bin,
        true,
        true,
    )?;

    let r2c = Command::new(&stage2b_bin)
        .arg(&lpce_host_in)
        .arg(&stage2c_c)
        .output()
        .map_err(|e| format!("run stage2b on lpce_host.sn: {e}"))?;
    assert!(
        r2c.status.success(),
        "stage2b failed compiling host-scaled 4-module compiler ({:?}): {}",
        r2c.status.code(),
        String::from_utf8_lossy(&r2c.stderr)
    );
    let stage2b_bytes = fs::read(&stage2b_c).map_err(|e| e.to_string())?;
    let stage2c_bytes = fs::read(&stage2c_c).map_err(|e| e.to_string())?;
    assert!(!stage2b_bytes.is_empty(), "empty stage2b.c");
    let stage2b_sha = srx_sn::sha256::sha256_hex(&stage2b_bytes);
    let stage2c_sha = srx_sn::sha256::sha256_hex(&stage2c_bytes);
    assert_eq!(
        stage2b_sha, stage2c_sha,
        "Stage 2a -> Stage 2b == Stage 2c SHA-256 bootstrap fixed-point mismatch!"
    );

    let r2b_unscaled = Command::new(&stage2b_bin)
        .arg(&lpce_in)
        .arg(&lpce_from_2b_c)
        .output()
        .map_err(|e| format!("run stage2b on lpce_modules.sn: {e}"))?;
    assert!(
        r2b_unscaled.status.success(),
        "stage2b failed compiling unscaled lpce_modules.sn ({:?}): {}",
        r2b_unscaled.status.code(),
        String::from_utf8_lossy(&r2b_unscaled.stderr)
    );
    let lpce_from_2b_bytes = fs::read(&lpce_from_2b_c).map_err(|e| e.to_string())?;
    let unscaled_2a_sha = srx_sn::sha256::sha256_hex(&c1_bytes);
    let unscaled_2b_sha = srx_sn::sha256::sha256_hex(&lpce_from_2b_bytes);
    assert_eq!(
        unscaled_2a_sha, unscaled_2b_sha,
        "Stage 2a vs Stage 2b SHA-256 mismatch on unscaled verbatim 4-module compiler!"
    );

    if let Ok(receipt_path) = std::env::var("SRX_SN_STAGE2_RECEIPT_PATH")
        && !receipt_path.trim().is_empty()
    {
        let rpath = PathBuf::from(receipt_path.trim());
        if let Some(parent) = rpath.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent).map_err(|e| format!("create receipt dir: {e}"))?;
        }
        let compiler_tok = receipt_compiler_token(&cc, is_msvc);
        let receipt = format!(
            "schema_version=2\nos={}\narch={}\ncompiler={compiler_tok}\nstage2b_sha256={stage2b_sha}\nstage2c_sha256={stage2c_sha}\nunscaled_2a_sha256={unscaled_2a_sha}\nunscaled_2b_sha256={unscaled_2b_sha}\n",
            std::env::consts::OS,
            std::env::consts::ARCH
        );
        fs::write(&rpath, receipt).map_err(|e| format!("write bootstrap receipt: {e}"))?;
    }

    // Compile and execute a real .sn program using the bootstrapped Stage 2b compiler.
    let s2b_prog_in = out_dir.join("s2b_prog.sn");
    let s2b_prog_c = out_dir.join("s2b_prog.c");
    let s2b_prog_harness = out_dir.join("s2b_prog_harness.c");
    fs::write(
        &s2b_prog_in,
        "struct Acc { val: U32, bonus: U32 }\n@no_trap pub fn compute(x: U32, hi: U32) -> U32 ! {} { let lim: U32 = if x > hi { hi } else { x } let acc = Acc { val: lim, bonus: 7 } let out: U32 = acc.val out += acc.bonus out }\n",
    )
    .map_err(|e| e.to_string())?;
    let r_prog = Command::new(&stage2b_bin)
        .arg(&s2b_prog_in)
        .arg(&s2b_prog_c)
        .output()
        .map_err(|e| format!("run stage2b on s2b_prog.sn: {e}"))?;
    assert!(
        r_prog.status.success(),
        "stage2b failed compiling s2b_prog.sn ({:?}): {}",
        r_prog.status.code(),
        String::from_utf8_lossy(&r_prog.stderr)
    );
    fs::write(
        &s2b_prog_harness,
        "#include <stdint.h>\nuint32_t sn_compute(uint32_t x, uint32_t hi);\nint main(void) {\n    if (sn_compute(10u, 32u) != 17u) return 1;\n    if (sn_compute(99u, 32u) != 39u) return 2;\n    return 0;\n}\n",
    )
    .map_err(|e| e.to_string())?;
    let s2b_prog_bin = out_dir.join(if is_msvc {
        "s2b_prog_exec.exe"
    } else {
        "s2b_prog_exec"
    });
    compile_c11(
        &cc,
        is_msvc,
        &out_dir,
        &out_dir,
        &["s2b_prog.c", "s2b_prog_harness.c"],
        &s2b_prog_bin,
        true,
    )?;
    let r_exec = Command::new(&s2b_prog_bin)
        .output()
        .map_err(|e| format!("run s2b_prog_exec: {e}"))?;
    assert!(
        r_exec.status.success(),
        "bootstrapped Stage 2b emitted C11 execution failed ({:?}): {}",
        r_exec.status.code(),
        String::from_utf8_lossy(&r_exec.stderr)
    );

    // Build Stage 1 (stage2_core.c) vs Stage 2 (lpc_1.c) pipeline runners under strict C11+UBSan.
    let (_loaded_core, ir_core) = srx_sn::pkg::check_package_with_profile(
        &live_pkg_dir.join("sn.toml"),
        srx_sn::ir::TargetProfile::McuStaticVault,
    )
    .map_err(|e| format!("check stage2_core: {e:?}"))?;
    let s1_dir = dir.join("s1_runner");
    let s1_abi = s1_dir.join("abi");
    let s1_art = srx_sn::c11::emit_c11(&ir_core, "stage2_core")
        .map_err(|e| format!("emit_c11 stage2_core: {e:?}"))?;
    srx_sn::c11::write_artifacts(&s1_art, &s1_dir, &s1_abi, "stage2_core")?;

    let mut lex_slice = String::new();
    for line in live_lex_src.lines() {
        if lex_slice.len() + line.len() + 1 > 3800 {
            break;
        }
        lex_slice.push_str(line);
        lex_slice.push('\n');
    }
    let slice_path = dir.join("lex_slice.sn");
    fs::write(&slice_path, &lex_slice).map_err(|e| e.to_string())?;

    let shared_main = r#"
static void run_case(const char *label, const uint8_t *data, uint32_t len) {
    LEX_SRC_T *src = (LEX_SRC_T *)calloc(1u, sizeof(*src));
    LEX_TOK_T *tok = (LEX_TOK_T *)calloc(1u, sizeof(*tok));
    PARSE_AST_T *ast = (PARSE_AST_T *)calloc(1u, sizeof(*ast));
    EMIT_OUT_T *out = (EMIT_OUT_T *)calloc(1u, sizeof(*out));
    uint32_t lrc = 0u;
    uint32_t prc = 0u;
    uint32_t crc = 0u;
    uint32_t erc = 0u;
    uint64_t dig = 0u;
    if (!src || !tok || !ast || !out || len > 4096u) {
        free(src); free(tok); free(ast); free(out);
        printf("%s:oom\n", label);
        return;
    }
    COPY_SRC(src, data, len);
    src->len = len;
    lrc = sn_lex__lex_all(src, tok);
    if (lrc == 0u) {
        prc = sn_parse__parse_module(tok, ast);
        if (prc == 0u) {
            crc = sn_check__check_module(ast);
            if (crc == 0u) {
                erc = sn_emit__emit_c11_buf(src, ast, out);
                if (erc == 0u) {
                    dig = sn_emit__out_digest_m61(out);
                }
            }
        }
    }
    printf("%s:%u,%u,%u,%u,%u,%u,%u,%u,%u,%llu\n", label, lrc, tok->count, prc, ast->fn_count, ast->st_count, ast->ex_count, crc, erc, out->len, (unsigned long long)dig);
    free(src); free(tok); free(ast); free(out);
}

int main(int argc, char **argv) {
    const char *cases[] = {
        "pub fn add2(a: U64, b: U64) -> U64 ! {} { a + b }",
        "@no_trap pub fn clamp(x: U32, hi: U32) -> U32 ! {} { let lim: U32 = if x > hi { hi } else { x } lim }",
        "struct Pair { x: U32, y: U32 } pub fn sum_p(p: Pair) -> U32 ! {} { let v: U32 = p.x v += p.y v }",
        "enum Mode { A, B } pub fn pick(m: Mode) -> U64 ! {} { match m { Mode::A => 1, Mode::B => 2 } }",
        "fn helper(x: U64) -> Result<U64, U64> ! {} { Ok(x + 1) } pub fn run(x: U64) -> Result<U64, U64> ! {} { let v = helper(x)? Ok(v) }",
        "pub fn f() -> U32 ! {} { async 0 }",
        "extern fn tick() -> U64 ! {Timer} pub fn bad_eff() -> U64 ! {} { tick() }",
        "fn rec(x: U64) -> U64 ! {Io} { rec(x) }",
        "@no_trap pub fn bad_nt(a: U64, b: U64) -> U64 ! {} { a / b }",
        "struct B { v: U64 } fn t2(a: &mut B, b: &B) -> U64 ! {} { a.v + b.v } pub fn bad_alias() -> U64 ! {} { let x = B { v: 1 } t2(&mut x, &x) }",
        "enum M { A, B } pub fn bad_match(m: M) -> U64 ! {} { match m { M::A => 1 } }",
        "@crypto_leaf pub fn bad_leaf() -> U64 ! {} { 1 }",
        "@no_trap extern fn bad_ext() -> U64 ! {}"
    };
    const char *names[] = {
        "add2", "clamp_if_expr", "struct_compound", "enum_match", "result_try",
        "err_forbidden_kw", "err_effect_leak", "err_effect_rec", "err_no_trap_div",
        "err_borrow_alias", "err_non_exhaustive", "err_crypto_leaf", "err_extern_untrusted"
    };
    uint32_t ci = 0u;
    uint8_t *buf = NULL;
    FILE *fp = NULL;
    long sz = 0;
    if (argc != 2) return 1;
    for (ci = 0u; ci < 13u; ci += 1u) {
        run_case(names[ci], (const uint8_t *)cases[ci], (uint32_t)strlen(cases[ci]));
    }
    fp = fopen(argv[1], "rb");
    if (!fp) return 2;
    buf = (uint8_t *)calloc(1u, 4096u);
    if (!buf) { fclose(fp); return 3; }
    sz = (long)fread(buf, 1u, 4096u, fp);
    fclose(fp);
    if (sz <= 0 || sz > 4096) { free(buf); return 4; }
    run_case("lex_slice", buf, (uint32_t)sz);
    free(buf);
    return 0;
}
"#;

    let s1_runner_c = s1_dir.join("runner.c");
    fs::write(
        &s1_runner_c,
        format!(
            "#define _CRT_SECURE_NO_WARNINGS 1\n#include \"stage2_core.h\"\n#include <stdio.h>\n#include <stdlib.h>\n#include <string.h>\n#define LEX_SRC_T srx_lex__SrcBuf_t\n#define LEX_TOK_T srx_lex__TokBuf_t\n#define PARSE_AST_T srx_parse__AstBuf_t\n#define EMIT_OUT_T srx_emit__OutBuf_t\n#define COPY_SRC(s, d, n) memcpy((s)->bytes.data, (d), (size_t)(n))\n{shared_main}"
        ),
    )
    .map_err(|e| e.to_string())?;
    let s1_bin = s1_dir.join(if is_msvc { "s1_lpce.exe" } else { "s1_lpce" });
    compile_c11(
        &cc,
        is_msvc,
        &s1_dir,
        &s1_abi,
        &["stage2_core.c", "runner.c"],
        &s1_bin,
        true,
    )?;

    let s2_runner_c = out_dir.join("s2_runner.c");
    fs::write(
        &s2_runner_c,
        format!(
            "#define _CRT_SECURE_NO_WARNINGS 1\n#include <stdint.h>\n#include <stdio.h>\n#include <stdlib.h>\n#include <string.h>\ntypedef struct srx_lex__SrcBuf {{ uint8_t bytes[4096]; uint32_t len; }} srx_lex__SrcBuf_t;\ntypedef struct srx_lex__TokBuf {{ uint32_t kinds[1024]; uint32_t starts[1024]; uint32_t lens[1024]; uint64_t hashes[1024]; uint64_t vals[1024]; uint32_t count; }} srx_lex__TokBuf_t;\ntypedef struct srx_parse__AstBuf {{ uint32_t mod_name_st[8]; uint32_t mod_name_ln[8]; uint64_t mod_name_h[8]; uint32_t mod_count; uint32_t imp_from_mod[32]; uint32_t imp_mod_ln[32]; uint64_t imp_mod_h[32]; uint32_t imp_item_ln[32]; uint64_t imp_item_h[32]; uint32_t imp_alias_ln[32]; uint64_t imp_alias_h[32]; uint8_t imp_is_pub[32]; uint32_t imp_count; uint32_t en_name_st[8]; uint32_t en_name_ln[8]; uint64_t en_name_h[8]; uint32_t en_mod[8]; uint8_t en_is_pub[8]; uint32_t en_v_st[8]; uint32_t en_v_cnt[8]; uint8_t en_is_tagged[8]; uint8_t en_is_iface[8]; uint32_t en_count; uint32_t ev_name_st[32]; uint32_t ev_name_ln[32]; uint64_t ev_name_h[32]; uint8_t ev_has_payload[32]; uint32_t ev_pty_ln[32]; uint64_t ev_pty_h[32]; uint8_t ev_pty_is_secret[32]; uint32_t ev_count; uint32_t ifm_iface[16]; uint32_t ifm_name_st[16]; uint32_t ifm_name_ln[16]; uint64_t ifm_name_h[16]; uint32_t ifm_p_cnt[16]; uint32_t ifm_ret_ty_ln[16]; uint64_t ifm_ret_ty_h[16]; uint8_t ifm_ret_is_unit[16]; uint32_t ifm_eff_mask[16]; uint32_t ifm_count; uint32_t im_iface[16]; uint32_t im_ty_st[16]; uint32_t im_ty_ln[16]; uint64_t im_ty_h[16]; uint32_t im_count; uint32_t ma_pat_kind[32]; uint64_t ma_pat_val[32]; uint32_t ma_en_st[32]; uint32_t ma_en_ln[32]; uint64_t ma_en_h[32]; uint32_t ma_va_st[32]; uint32_t ma_va_ln[32]; uint32_t ma_bind_st[32]; uint32_t ma_bind_ln[32]; uint64_t ma_bind_h[32]; uint32_t ma_expr[32]; uint32_t ma_count; uint32_t cn_name_st[32]; uint32_t cn_name_ln[32]; uint64_t cn_name_h[32]; uint32_t cn_mod[32]; uint8_t cn_is_pub[32]; uint8_t cn_is_secret[32]; uint64_t cn_val[32]; uint32_t cn_signed[32]; uint32_t cn_ty[32]; uint32_t cn_count; uint32_t sd_name_st[8]; uint32_t sd_name_ln[8]; uint64_t sd_name_h[8]; uint32_t sd_mod[8]; uint8_t sd_is_pub[8]; uint32_t sd_f_st[8]; uint32_t sd_f_cnt[8]; uint32_t sd_tp_ln[8]; uint64_t sd_tp_h[8]; uint32_t sd_cp_ln[8]; uint64_t sd_cp_h[8]; uint32_t sd_gen_ord[8]; uint32_t sd_count; uint32_t sf_name_st[32]; uint32_t sf_name_ln[32]; uint64_t sf_name_h[32]; uint32_t sf_ty_ln[32]; uint64_t sf_ty_h[32]; uint32_t sf_arr_len[32]; uint8_t sf_is_secret[32]; uint32_t sf_count; uint32_t si_name_st[64]; uint32_t si_name_ln[64]; uint64_t si_name_h[64]; uint32_t si_expr[64]; uint32_t si_count; uint32_t fn_name_st[32]; uint32_t fn_name_ln[32]; uint64_t fn_name_h[32]; uint32_t fn_mod[32]; uint8_t fn_is_pub[32]; uint8_t fn_is_no_trap[32]; uint8_t fn_is_extern[32]; uint8_t fn_is_trusted_extern[32]; uint8_t fn_is_crypto_leaf[32]; uint8_t fn_is_allow_secret[32]; uint8_t fn_has_ret[32]; uint8_t fn_ret_is_unit[32]; uint32_t fn_ret_ty_st[32]; uint32_t fn_ret_ty_ln[32]; uint64_t fn_ret_ty_h[32]; uint32_t fn_ret_wrap[32]; uint32_t fn_ret_err[32]; uint8_t fn_has_eff[32]; uint32_t fn_eff_mask[32]; uint32_t fn_p_st[32]; uint32_t fn_p_cnt[32]; uint32_t fn_req_st[32]; uint32_t fn_req_cnt[32]; uint32_t fn_s_st[32]; uint32_t fn_s_cnt[32]; uint32_t fn_tp_ln[32]; uint64_t fn_tp_h[32]; uint32_t fn_tp_bnd_ln[32]; uint64_t fn_tp_bnd_h[32]; uint32_t fn_tp2_ln[32]; uint64_t fn_tp2_h[32]; uint32_t fn_tp2_bnd_ln[32]; uint64_t fn_tp2_bnd_h[32]; uint32_t fn_cp_ln[32]; uint64_t fn_cp_h[32]; uint32_t fn_gen_ord[32]; uint32_t fn_impl_if[32]; uint32_t fn_impl_ty_st[32]; uint32_t fn_impl_ty_ln[32]; uint64_t fn_impl_ty_h[32]; uint32_t fn_count; uint32_t req_cond[32]; uint32_t req_else[32]; uint8_t req_has_else[32]; uint8_t req_is_ensures[32]; uint32_t req_count; uint32_t p_name_st[64]; uint32_t p_name_ln[64]; uint64_t p_name_h[64]; uint32_t p_ty_st[64]; uint32_t p_ty_ln[64]; uint64_t p_ty_h[64]; uint32_t p_ref_kind[64]; uint32_t p_wrap[64]; uint32_t p_err[64]; uint32_t p_arr_len[64]; uint32_t p_gty_st[64]; uint32_t p_gty_ln[64]; uint64_t p_gty_h[64]; uint32_t p_gn[64]; uint32_t p_count; uint32_t st_kind[256]; uint32_t st_name_st[256]; uint32_t st_name_ln[256]; uint64_t st_name_h[256]; uint32_t st_ty_st[256]; uint32_t st_ty_ln[256]; uint64_t st_ty_h[256]; uint32_t st_wrap[256]; uint32_t st_err[256]; uint32_t st_arr_len[256]; uint32_t st_expr[256]; uint32_t st_expr2[256]; uint32_t st_count; uint32_t ex_kind[512]; uint32_t ex_op[512]; uint32_t ex_lhs[512]; uint32_t ex_rhs[512]; uint32_t ex_name_st[512]; uint32_t ex_name_ln[512]; uint64_t ex_name_h[512]; uint64_t ex_val[512]; uint32_t ex_argc[512]; uint32_t ex_count; uint32_t ca_expr[256]; uint32_t ca_count; uint32_t tc_ex[32]; uint32_t tc_ord[32]; uint32_t tc_ty_st[32]; uint32_t tc_ty_ln[32]; uint64_t tc_ty_h[32]; uint32_t tc_ty2_st[32]; uint32_t tc_ty2_ln[32]; uint64_t tc_ty2_h[32]; uint32_t tc_n[32]; uint32_t tc_gfi[32]; uint32_t tc_count; uint32_t gs_sd[16]; uint32_t gs_ty_st[16]; uint32_t gs_ty_ln[16]; uint64_t gs_ty_h[16]; uint32_t gs_n[16]; uint32_t gs_count; uint32_t gf_fn[32]; uint32_t gf_ty_st[32]; uint32_t gf_ty_ln[32]; uint64_t gf_ty_h[32]; uint32_t gf_ty2_st[32]; uint32_t gf_ty2_ln[32]; uint64_t gf_ty2_h[32]; uint32_t gf_n[32]; uint32_t gf_count; uint8_t uses_result; uint8_t uses_option; uint8_t uses_slice; uint8_t has_stored_borrow; uint8_t has_secret_container; uint32_t pos; }} srx_parse__AstBuf_t;\ntypedef struct srx_emit__OutBuf {{ uint8_t bytes[16384]; uint32_t len; uint8_t overflow; }} srx_emit__OutBuf_t;\nuint32_t sn_lex__lex_all(const srx_lex__SrcBuf_t *s, srx_lex__TokBuf_t *t);\nuint32_t sn_parse__parse_module(const srx_lex__TokBuf_t *t, srx_parse__AstBuf_t *a);\nuint32_t sn_check__check_module(srx_parse__AstBuf_t *a);\nuint32_t sn_emit__emit_c11_buf(const srx_lex__SrcBuf_t *s, const srx_parse__AstBuf_t *a, srx_emit__OutBuf_t *o);\nuint64_t sn_emit__out_digest_m61(const srx_emit__OutBuf_t *o);\n#define LEX_SRC_T srx_lex__SrcBuf_t\n#define LEX_TOK_T srx_lex__TokBuf_t\n#define PARSE_AST_T srx_parse__AstBuf_t\n#define EMIT_OUT_T srx_emit__OutBuf_t\n#define COPY_SRC(s, d, n) memcpy((s)->bytes, (d), (size_t)(n))\n{shared_main}"
        ),
    )
    .map_err(|e| e.to_string())?;
    let s2_bin = out_dir.join(if is_msvc { "s2_lpce.exe" } else { "s2_lpce" });
    compile_c11(
        &cc,
        is_msvc,
        &out_dir,
        &out_dir,
        &["lpce_1.c", "s2_runner.c"],
        &s2_bin,
        true,
    )?;

    let s1_out = Command::new(&s1_bin)
        .arg(&slice_path)
        .output()
        .map_err(|e| format!("run s1_lpce: {e}"))?;
    let s2_out = Command::new(&s2_bin)
        .arg(&slice_path)
        .output()
        .map_err(|e| format!("run s2_lpce: {e}"))?;
    assert!(
        s1_out.status.success(),
        "s1_lpce failed ({:?}): {}",
        s1_out.status.code(),
        String::from_utf8_lossy(&s1_out.stderr)
    );
    assert!(
        s2_out.status.success(),
        "s2_lpce failed ({:?}): {}",
        s2_out.status.code(),
        String::from_utf8_lossy(&s2_out.stderr)
    );
    let s1_stdout = String::from_utf8_lossy(&s1_out.stdout);
    let s2_stdout = String::from_utf8_lossy(&s2_out.stdout);
    assert_eq!(
        s1_stdout, s2_stdout,
        "Stage 1 vs Stage 2 (lex+parse+check+emit) pipeline parity mismatch!\nStage 1:\n{s1_stdout}\nStage 2:\n{s2_stdout}"
    );
    for valid in [
        "add2",
        "clamp_if_expr",
        "struct_compound",
        "enum_match",
        "result_try",
    ] {
        let prefix = format!("{valid}:");
        let line = s1_stdout
            .lines()
            .find(|l| l.starts_with(&prefix))
            .ok_or_else(|| format!("missing output line for valid case {valid}"))?;
        let fields: Vec<&str> = line[prefix.len()..].split(',').collect();
        assert_eq!(
            fields.len(),
            10,
            "unexpected field count for valid case {valid}: {line}"
        );
        let out_len: u32 = fields[8].parse().map_err(|e| format!("out_len: {e}"))?;
        assert!(
            fields[0] == "0"
                && fields[2] == "0"
                && fields[6] == "0"
                && fields[7] == "0"
                && out_len > 0,
            "valid case {valid} did not pass lex+parse+check+emit cleanly: {line}"
        );
    }

    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

const WIDTH_TRAP_SN: &str = r#"
pub const BIG: U8 = 200

pub struct Cell8 {
    v: U8,
    w: I8,
}

pub enum Item {
    Small(U8),
    Empty,
}

pub fn u8_add(a: U8, b: U8) -> U8 ! {} { a + b }
pub fn u8_sub(a: U8, b: U8) -> U8 ! {} { a - b }
pub fn u8_mul(a: U8, b: U8) -> U8 ! {} { a * b }
pub fn u16_add(a: U16, b: U16) -> U16 ! {} { a + b }
pub fn u16_mul(a: U16, b: U16) -> U16 ! {} { a * b }
pub fn u32_add(a: U32, b: U32) -> U32 ! {} { a + b }
pub fn u32_mul(a: U32, b: U32) -> U32 ! {} { a * b }
pub fn u64_add(a: U64, b: U64) -> U64 ! {} { a + b }
pub fn i8_add(a: I8, b: I8) -> I8 ! {} { a + b }
pub fn i8_sub(a: I8, b: I8) -> I8 ! {} { a - b }
pub fn i8_mul(a: I8, b: I8) -> I8 ! {} { a * b }
pub fn i8_neg(a: I8) -> I8 ! {} { -a }
pub fn i8_neg_neg(a: I8) -> I8 ! {} { -(-a) }
pub fn i8_div(a: I8, b: I8) -> I8 ! {} { a / b }
pub fn i8_rem(a: I8, b: I8) -> I8 ! {} { a % b }
pub fn i16_add(a: I16, b: I16) -> I16 ! {} { a + b }
pub fn i16_mul(a: I16, b: I16) -> I16 ! {} { a * b }
pub fn i16_neg(a: I16) -> I16 ! {} { -a }
pub fn i32_sub(a: I32, b: I32) -> I32 ! {} { a - b }
pub fn i32_mul(a: I32, b: I32) -> I32 ! {} { a * b }
pub fn i32_neg(a: I32) -> I32 ! {} { -a }
pub fn i64_add(a: I64, b: I64) -> I64 ! {} { a + b }
pub fn mix_u8_i8(a: U8, b: I8) -> I16 ! {} { a + b }
pub fn mix_mul(a: U8, b: I8) -> I16 ! {} { a * b }
pub fn lit_add(a: U8) -> U8 ! {} { a + 1 }
pub fn lit_left(a: U8) -> U8 ! {} { 10 - a }
pub fn const_add(a: U8) -> U8 ! {} { BIG + a }
pub fn chain(a: U8, b: U8) -> U8 ! {} { a + b - 100 }
pub fn add_set(a: U8, b: U8) -> U8 ! {} {
    let x: U8 = a
    x += b
    x
}
pub fn sub_set(a: I8, b: I8) -> I8 ! {} {
    let x: I8 = a
    x -= b
    x
}
pub fn mul_set(a: U16, b: U16) -> U16 ! {} {
    let x: U16 = a
    x *= b
    x
}
pub fn div_set(a: I8, b: I8) -> I8 ! {} {
    let x: I8 = a
    x /= b
    x
}
pub fn inferred(a: U8, b: U8) -> U8 ! {} {
    let x = a
    let y = x + b
    y
}
pub fn field_read(a: U8, b: U8) -> U8 ! {} {
    let c = Cell8 { v: a, w: 0 }
    c.v + b
}
pub fn field_add_set(a: U8, b: U8) -> U8 ! {} {
    let c = Cell8 { v: a, w: 0 }
    c.v += b
    c.v
}
pub fn field_sub_set(a: I8, b: I8) -> I8 ! {} {
    let c = Cell8 { v: 0, w: a }
    c.w -= b
    c.w
}
pub fn field_mul_set(a: U8, b: U8) -> U8 ! {} {
    let c = Cell8 { v: a, w: 0 }
    c.v *= b
    c.v
}
pub fn elem_add_set(a: U8, b: U8) -> U8 ! {} {
    let xs: [U8; 2] = [0; 2]
    xs[0] = a
    xs[0] += b
    xs[0]
}
pub fn elem_i8_add(a: I8, b: I8) -> I8 ! {} {
    let xs: [I8; 2] = [0; 2]
    xs[1] = a
    xs[1] + b
}
pub fn elem_i64_add(a: I64, b: I64) -> I64 ! {} {
    let xs: [I64; 2] = [0; 2]
    xs[1] = a
    xs[1] + b
}
pub fn call_add(a: U8, b: U8) -> U8 ! {} { u8_sub(a, 0) + b }
fn some8(a: U8) -> Option<U8> ! {} { Some(a) }
pub fn match_call(a: U8, b: U8) -> U8 ! {} {
    match some8(a) {
        Some(v) => v + b,
        None => 0,
    }
}
pub fn match_var(a: U8, b: U8) -> U8 ! {} {
    let o: Option<U8> = some8(a)
    match o {
        Some(v) => v * b,
        None => 0,
    }
}
fn try_body(a: U8, b: U8) -> Option<U8> ! {} {
    let v = some8(a)?
    Some(v + b)
}
pub fn try_add(a: U8, b: U8) -> U8 ! {} {
    match try_body(a, b) {
        Some(v) => v,
        None => 0,
    }
}
pub fn enum_add(a: U8, b: U8) -> U8 ! {} {
    let it = Item::Small(a)
    match it {
        Item::Small(v) => v + b,
        Item::Empty => 0,
    }
}
pub fn if_add(a: U8, b: U8) -> U8 ! {} {
    (if a > b { a } else { b }) + b
}
pub fn loop_add(n: U64, b: U8) -> U8 ! {} {
    let acc: U8 = 0
    for i in 0..n {
        acc += b
    }
    acc
}
pub fn as_add(a: U64, b: U8) -> U8 ! {} { as_u8_wrap(a) + b }
pub fn not_add(a: U8) -> U8 ! {} { ~a + 1 }
pub fn shl_add(a: U8) -> U8 ! {} { (a << 4) + 1 }
pub fn wrap_u_add(a: U8, b: U8) -> U8 ! {} { wrap_add(a, b) + 1 }
pub fn wrap_i_add(a: I8, b: I8) -> I8 ! {} { wrap_add(a, b) + 1 }
pub fn wrap_i_sub(a: I8, b: I8) -> I8 ! {} { wrap_add(a, b) - 1 }
pub fn let_if_add(a: U8, b: U8) -> U8 ! {} {
    let x = if a > b { a } else { b }
    x + b
}
pub fn let_if_lit(a: U8, b: U8) -> U8 ! {} {
    let x = if a > b { 1 } else { b }
    x + a
}
fn some_param(o: Option<U8>, b: U8) -> U8 ! {} {
    match o {
        Some(v) => v + b,
        None => 0,
    }
}
pub fn opt_param(a: U8, b: U8) -> U8 ! {} { some_param(Some(a), b) }
fn res8(a: U8) -> Result<U8, U8> ! {} {
    if a > 100 { Err(a) } else { Ok(a) }
}
pub fn res_add(a: U8, b: U8) -> U8 ! {} {
    match res8(a) {
        Ok(v) => v + b,
        Err(e) => e + b,
    }
}
pub fn res_var(a: U8, b: U8) -> U8 ! {} {
    let r = res8(a)
    match r {
        Ok(v) => v + b,
        Err(e) => e + b,
    }
}
fn twice<T>(x: T, y: T) -> T ! {} { x + y }
pub fn generic_u8(a: U8, b: U8) -> U8 ! {} { twice::<U8>(a, b) }
pub fn or_not(a: U8, b: U8) -> U8 ! {} { (a | ~3) - b }
pub fn assign_expr(a: I16, b: I16) -> I16 ! {} {
    let x: I16 = 0
    x = a * b
    x
}
pub fn neg_field(a: I8) -> I8 ! {} {
    let c = Cell8 { v: 0, w: a }
    let z: I8 = -c.w
    z
}
fn some_cell(a: U8) -> Option<Cell8> ! {} { Some(Cell8 { v: a, w: 0 }) }
pub fn some_call(a: U8, b: U8) -> U8 ! {} {
    match some_cell(a) {
        Some(c) => c.v + b,
        None => 0,
    }
}
pub fn some_local(a: U8, b: U8) -> U8 ! {} {
    let p = some_cell(a)
    match p {
        Some(c) => c.v + b,
        None => 0,
    }
}
fn cell_param(p: Option<Cell8>, b: U8) -> U8 ! {} {
    match p {
        Some(c) => c.v + b,
        None => 0,
    }
}
pub fn some_cell_param(a: U8, b: U8) -> U8 ! {} { cell_param(some_cell(a), b) }
pub fn for_twice(a: U8, b: U8) -> U8 ! {} {
    let s: U8 = 0
    for i in a..b {
        s = i + i
    }
    s
}
pub fn for_plus(a: U8, b: U8) -> U8 ! {} {
    let s: U8 = 0
    for i in a..b {
        s = i + b
    }
    s
}
pub fn for_acc(a: U8, b: U8) -> U8 ! {} {
    let s: U8 = 0
    for i in a..b {
        s += 100
    }
    s
}
pub fn for_lit(a: U8) -> U8 ! {} {
    let r: U8 = 0
    for i in 0..200 {
        r = i + a
    }
    r
}
pub fn for_nested(a: U8) -> U8 ! {} {
    let r: U8 = 0
    for i in 0..3 {
        for j in i..200 {
            r = j + a
        }
    }
    r
}
pub fn for_wrap(a: U8) -> U8 ! {} {
    let r: U8 = 0
    for i in 0..200 {
        r = wrap_add(i, a)
    }
    r
}
pub fn for_signed(a: I8) -> I64 ! {} {
    let n: I64 = 0
    for i in a..2 {
        n += 1
    }
    n
}
pub fn for_negative(a: I8) -> I8 ! {} {
    let r: I8 = 0
    for i in -3..2 {
        r = i + a
    }
    r
}
pub fn for_signed_end(a: I8) -> I8 ! {} {
    let r: I8 = 0
    for i in a..127 {
        r = i + 1
    }
    r
}
fn ref_add(x: &mut U8, v: U8) -> Unit ! {} { x += v }
pub fn ref_add_set(a: U8, b: U8) -> U8 ! {} {
    let y: U8 = a
    ref_add(&mut y, b)
    y
}
fn ref_set(x: &mut U8, v: U8) -> Unit ! {} { x = v }
fn ref_reborrow(x: &mut U8, v: U8) -> Unit ! {} { ref_set(&mut x, v) }
pub fn ref_assign(a: U8, b: U8) -> U8 ! {} {
    let y: U8 = a
    ref_reborrow(&mut y, b)
    y
}
fn ref_read(x: &U8, v: U8) -> U8 ! {} { x + v }
pub fn ref_sum(a: U8, b: U8) -> U8 ! {} { ref_read(&a, b) }
fn ref_branch(x: &I16, out: &mut I16) -> Unit ! {} {
    if x > 3 {
        out = x * x
    } else {
        out = -x
    }
}
pub fn ref_square(a: I16) -> I16 ! {} {
    let r: I16 = 0
    ref_branch(&a, &mut r)
    r
}
fn ref_whole(c: &mut Cell8, v: U8) -> Unit ! {} { c = Cell8 { v: v, w: 0 } }
pub fn ref_struct(a: U8, b: U8) -> U8 ! {} {
    let c: Cell8 = Cell8 { v: a, w: 0 }
    ref_whole(&mut c, b)
    c.v
}
fn ref_inc(x: &mut U64) -> Unit ! {} { x += 1 }
pub fn ref_u64(a: U64) -> U64 ! {} {
    let y: U64 = a
    ref_inc(&mut y)
    y
}
"#;

/// C prototype, argument list, and whether `srx-sn` traps on it.
const WIDTH_TRAP_CASES: &[(&str, &str, bool)] = &[
    ("uint8_t sn_u8_add(uint8_t, uint8_t)", "254, 1", false),
    ("uint8_t sn_u8_add(uint8_t, uint8_t)", "255, 1", true),
    ("uint8_t sn_u8_sub(uint8_t, uint8_t)", "0, 1", true),
    ("uint8_t sn_u8_mul(uint8_t, uint8_t)", "51, 5", false),
    ("uint8_t sn_u8_mul(uint8_t, uint8_t)", "128, 2", true),
    ("uint16_t sn_u16_add(uint16_t, uint16_t)", "65534, 1", false),
    ("uint16_t sn_u16_add(uint16_t, uint16_t)", "65535, 1", true),
    ("uint16_t sn_u16_mul(uint16_t, uint16_t)", "256, 256", true),
    (
        "uint32_t sn_u32_add(uint32_t, uint32_t)",
        "4294967295u, 0",
        false,
    ),
    (
        "uint32_t sn_u32_add(uint32_t, uint32_t)",
        "4294967295u, 1",
        true,
    ),
    (
        "uint32_t sn_u32_mul(uint32_t, uint32_t)",
        "65536u, 65536u",
        true,
    ),
    (
        "uint64_t sn_u64_add(uint64_t, uint64_t)",
        "UINT64_MAX, 1",
        true,
    ),
    ("int8_t sn_i8_add(int8_t, int8_t)", "126, 1", false),
    ("int8_t sn_i8_add(int8_t, int8_t)", "127, 1", true),
    ("int8_t sn_i8_add(int8_t, int8_t)", "-128, -1", true),
    ("int8_t sn_i8_sub(int8_t, int8_t)", "-128, 1", true),
    ("int8_t sn_i8_mul(int8_t, int8_t)", "-64, 2", false),
    ("int8_t sn_i8_mul(int8_t, int8_t)", "64, 2", true),
    ("int8_t sn_i8_neg(int8_t)", "127", false),
    ("int8_t sn_i8_neg(int8_t)", "-128", true),
    ("int8_t sn_i8_neg_neg(int8_t)", "-128", true),
    ("int8_t sn_i8_div(int8_t, int8_t)", "-127, -1", false),
    ("int8_t sn_i8_div(int8_t, int8_t)", "-128, -1", true),
    ("int8_t sn_i8_rem(int8_t, int8_t)", "-128, 3", false),
    ("int8_t sn_i8_rem(int8_t, int8_t)", "-128, -1", true),
    ("int16_t sn_i16_add(int16_t, int16_t)", "32767, 1", true),
    ("int16_t sn_i16_mul(int16_t, int16_t)", "-16384, 2", false),
    ("int16_t sn_i16_mul(int16_t, int16_t)", "16384, 2", true),
    ("int16_t sn_i16_neg(int16_t)", "-32768", true),
    ("int32_t sn_i32_sub(int32_t, int32_t)", "INT32_MIN, 1", true),
    ("int32_t sn_i32_mul(int32_t, int32_t)", "65536, 32768", true),
    ("int32_t sn_i32_neg(int32_t)", "INT32_MIN", true),
    ("int64_t sn_i64_add(int64_t, int64_t)", "INT64_MAX, 1", true),
    ("int16_t sn_mix_u8_i8(uint8_t, int8_t)", "255, 127", false),
    ("int16_t sn_mix_u8_i8(uint8_t, int8_t)", "0, -128", false),
    ("int16_t sn_mix_mul(uint8_t, int8_t)", "255, -128", false),
    ("uint8_t sn_lit_add(uint8_t)", "255", true),
    ("uint8_t sn_lit_left(uint8_t)", "11", true),
    ("uint8_t sn_const_add(uint8_t)", "55", false),
    ("uint8_t sn_const_add(uint8_t)", "56", true),
    ("uint8_t sn_chain(uint8_t, uint8_t)", "200, 55", false),
    ("uint8_t sn_chain(uint8_t, uint8_t)", "200, 56", true),
    ("uint8_t sn_add_set(uint8_t, uint8_t)", "200, 55", false),
    ("uint8_t sn_add_set(uint8_t, uint8_t)", "200, 56", true),
    ("int8_t sn_sub_set(int8_t, int8_t)", "-128, 1", true),
    ("uint16_t sn_mul_set(uint16_t, uint16_t)", "256, 256", true),
    ("int8_t sn_div_set(int8_t, int8_t)", "-128, -1", true),
    ("uint8_t sn_inferred(uint8_t, uint8_t)", "255, 1", true),
    ("uint8_t sn_field_read(uint8_t, uint8_t)", "255, 1", true),
    (
        "uint8_t sn_field_add_set(uint8_t, uint8_t)",
        "254, 1",
        false,
    ),
    ("uint8_t sn_field_add_set(uint8_t, uint8_t)", "255, 1", true),
    ("int8_t sn_field_sub_set(int8_t, int8_t)", "-128, 1", true),
    ("uint8_t sn_field_mul_set(uint8_t, uint8_t)", "128, 2", true),
    ("uint8_t sn_elem_add_set(uint8_t, uint8_t)", "255, 1", true),
    ("int8_t sn_elem_i8_add(int8_t, int8_t)", "-100, 1", false),
    ("int8_t sn_elem_i8_add(int8_t, int8_t)", "-128, -1", true),
    ("int64_t sn_elem_i64_add(int64_t, int64_t)", "-5, 1", false),
    (
        "int64_t sn_elem_i64_add(int64_t, int64_t)",
        "INT64_MAX, 1",
        true,
    ),
    ("uint8_t sn_call_add(uint8_t, uint8_t)", "255, 1", true),
    ("uint8_t sn_match_call(uint8_t, uint8_t)", "255, 1", true),
    ("uint8_t sn_match_var(uint8_t, uint8_t)", "128, 2", true),
    ("uint8_t sn_try_add(uint8_t, uint8_t)", "255, 1", true),
    ("uint8_t sn_enum_add(uint8_t, uint8_t)", "255, 1", true),
    ("uint8_t sn_if_add(uint8_t, uint8_t)", "255, 1", true),
    ("uint8_t sn_loop_add(uint64_t, uint8_t)", "5, 51", false),
    ("uint8_t sn_loop_add(uint64_t, uint8_t)", "6, 51", true),
    ("uint8_t sn_as_add(uint64_t, uint8_t)", "511, 1", true),
    ("uint8_t sn_not_add(uint8_t)", "5", false),
    ("uint8_t sn_not_add(uint8_t)", "0", true),
    ("uint8_t sn_shl_add(uint8_t)", "31", false),
    ("uint8_t sn_wrap_u_add(uint8_t, uint8_t)", "200, 100", false),
    ("uint8_t sn_wrap_u_add(uint8_t, uint8_t)", "200, 55", true),
    ("int8_t sn_wrap_i_add(int8_t, int8_t)", "127, 1", false),
    ("int8_t sn_wrap_i_sub(int8_t, int8_t)", "127, 1", true),
    ("uint8_t sn_let_if_add(uint8_t, uint8_t)", "200, 56", true),
    ("uint8_t sn_let_if_add(uint8_t, uint8_t)", "100, 55", false),
    ("uint8_t sn_let_if_lit(uint8_t, uint8_t)", "254, 3", false),
    ("uint8_t sn_let_if_lit(uint8_t, uint8_t)", "255, 3", true),
    ("uint8_t sn_let_if_lit(uint8_t, uint8_t)", "200, 201", true),
    ("uint8_t sn_opt_param(uint8_t, uint8_t)", "255, 1", true),
    ("uint8_t sn_res_add(uint8_t, uint8_t)", "99, 156", false),
    ("uint8_t sn_res_add(uint8_t, uint8_t)", "99, 157", true),
    ("uint8_t sn_res_add(uint8_t, uint8_t)", "200, 56", true),
    ("uint8_t sn_res_var(uint8_t, uint8_t)", "200, 56", true),
    ("uint8_t sn_res_var(uint8_t, uint8_t)", "99, 157", true),
    ("uint8_t sn_generic_u8(uint8_t, uint8_t)", "255, 1", true),
    ("uint8_t sn_or_not(uint8_t, uint8_t)", "1, 2", false),
    ("uint8_t sn_or_not(uint8_t, uint8_t)", "0, 253", true),
    ("int16_t sn_assign_expr(int16_t, int16_t)", "16384, 2", true),
    ("int8_t sn_neg_field(int8_t)", "-128", true),
    ("uint8_t sn_some_call(uint8_t, uint8_t)", "254, 1", false),
    ("uint8_t sn_some_call(uint8_t, uint8_t)", "255, 1", true),
    ("uint8_t sn_some_local(uint8_t, uint8_t)", "255, 1", true),
    (
        "uint8_t sn_some_cell_param(uint8_t, uint8_t)",
        "255, 1",
        true,
    ),
    ("uint8_t sn_for_twice(uint8_t, uint8_t)", "1, 100", false),
    ("uint8_t sn_for_twice(uint8_t, uint8_t)", "100, 200", true),
    ("uint8_t sn_for_plus(uint8_t, uint8_t)", "1, 100", false),
    ("uint8_t sn_for_plus(uint8_t, uint8_t)", "200, 255", true),
    ("uint8_t sn_for_lit(uint8_t)", "56", false),
    ("uint8_t sn_for_lit(uint8_t)", "57", true),
    ("uint8_t sn_for_nested(uint8_t)", "56", false),
    ("uint8_t sn_for_nested(uint8_t)", "57", true),
    ("uint8_t sn_for_wrap(uint8_t)", "100", false),
    ("int64_t sn_for_signed(int8_t)", "-3", false),
    ("int8_t sn_for_negative(int8_t)", "126", false),
    ("int8_t sn_for_negative(int8_t)", "127", true),
    ("int8_t sn_for_negative(int8_t)", "-126", true),
    ("int8_t sn_for_signed_end(int8_t)", "120", false),
    ("uint8_t sn_for_acc(uint8_t, uint8_t)", "200, 202", false),
    ("uint8_t sn_for_acc(uint8_t, uint8_t)", "200, 255", true),
    ("uint8_t sn_ref_add_set(uint8_t, uint8_t)", "200, 55", false),
    ("uint8_t sn_ref_add_set(uint8_t, uint8_t)", "200, 56", true),
    ("uint8_t sn_ref_assign(uint8_t, uint8_t)", "1, 250", false),
    ("uint8_t sn_ref_sum(uint8_t, uint8_t)", "254, 1", false),
    ("uint8_t sn_ref_sum(uint8_t, uint8_t)", "255, 1", true),
    ("int16_t sn_ref_square(int16_t)", "-5", false),
    ("int16_t sn_ref_square(int16_t)", "181", false),
    ("int16_t sn_ref_square(int16_t)", "182", true),
    ("uint8_t sn_ref_struct(uint8_t, uint8_t)", "1, 2", false),
    ("uint64_t sn_ref_u64(uint64_t)", "41", false),
    ("uint64_t sn_ref_u64(uint64_t)", "UINT64_MAX", true),
];

const MUT_SELF_IFACE_SN: &str = "\
pub struct Cell { v: U32, }
pub struct Double { v: U32, }
pub interface Slot {
    fn get(self: &Self) -> U32 ! {}
    fn set(self: &mut Self, v: U32) -> Unit ! {}
    fn swap(self: &mut Self, v: U32) -> U32 ! {}
}
impl Slot for Cell {
    fn get(self: &Cell) -> U32 ! {} { self.v }
    fn set(self: &mut Cell, v: U32) -> Unit ! {} { self.v = v }
    fn swap(self: &mut Cell, v: U32) -> U32 ! {} {
        let old: U32 = self.v
        self.v = v
        old
    }
}
impl Slot for Double {
    fn get(self: &Double) -> U32 ! {} { self.v * 2 }
    fn set(self: &mut Double, v: U32) -> Unit ! {} { self.v = v }
    fn swap(self: &mut Double, v: U32) -> U32 ! {} {
        let old: U32 = self.v * 2
        self.v = v
        old
    }
}
fn bump(s: &mut Slot, x: U32) -> Unit ! {} {
    s.set(x)
}
pub fn mut_cell() -> U32 ! {} {
    let s: Slot = Slot::Cell(Cell { v: 7 })
    s.set(9)
    let p: U32 = s.swap(12)
    let g: U32 = s.get()
    bump(&mut s, 15)
    p * 10000 + g * 100 + s.get()
}
pub fn mut_double() -> U32 ! {} {
    let s: Slot = Slot::Double(Double { v: 3 })
    s.set(5)
    let p: U32 = s.swap(8)
    let g: U32 = s.get()
    bump(&mut s, 11)
    p * 10000 + g * 100 + s.get()
}
";

fn assert_mut_self_iface_matches_stage1(
    cc: &str,
    is_msvc: bool,
    host_bin: &Path,
    out_dir: &Path,
) -> Result<(), String> {
    let sn = out_dir.join("mut_self_iface.sn");
    fs::write(&sn, MUT_SELF_IFACE_SN).map_err(|e| e.to_string())?;
    let emitted = Command::new(host_bin)
        .arg(&sn)
        .arg(out_dir.join("mut_self_iface_self.c"))
        .output()
        .map_err(|e| format!("run host stage2 on mut_self_iface: {e}"))?;
    assert!(
        emitted.status.success(),
        "self-compile mut_self_iface failed: {}",
        String::from_utf8_lossy(&emitted.stderr)
    );

    let ir = srx_sn::check_source("mut_self_iface.sn", MUT_SELF_IFACE_SN)
        .map_err(|e| format!("check mut_self_iface: {e:?}"))?;
    let art = srx_sn::c11::emit_c11(&ir, "mut_self_iface")
        .map_err(|e| format!("emit_c11 mut_self_iface: {e:?}"))?;
    let ref_dir = out_dir.join("mut_self_iface_ref");
    let abi_dir = ref_dir.join("abi");
    srx_sn::c11::write_artifacts(&art, &ref_dir, &abi_dir, "mut_self_iface")?;

    let harness = "\
#include <stdint.h>
#include <stdio.h>
uint32_t sn_mut_cell(void);
uint32_t sn_mut_double(void);
int main(void) {
    printf(\"%u %u\\n\", (unsigned)sn_mut_cell(), (unsigned)sn_mut_double());
    return 0;
}
";
    fs::write(out_dir.join("mut_self_iface_harness.c"), harness).map_err(|e| e.to_string())?;
    fs::write(ref_dir.join("mut_self_iface_harness.c"), harness).map_err(|e| e.to_string())?;

    let exe = if cfg!(windows) { ".exe" } else { "" };
    let self_bin = out_dir.join(format!("mut_self_iface_self{exe}"));
    compile_c11(
        cc,
        is_msvc,
        out_dir,
        out_dir,
        &["mut_self_iface_self.c", "mut_self_iface_harness.c"],
        &self_bin,
        true,
    )?;
    let ref_bin = ref_dir.join(format!("mut_self_iface_ref{exe}"));
    compile_c11(
        cc,
        is_msvc,
        &ref_dir,
        &abi_dir,
        &["mut_self_iface.c", "mut_self_iface_harness.c"],
        &ref_bin,
        true,
    )?;
    let self_run = Command::new(&self_bin)
        .output()
        .map_err(|e| format!("run self mut_self_iface: {e}"))?;
    let ref_run = Command::new(&ref_bin)
        .output()
        .map_err(|e| format!("run ref mut_self_iface: {e}"))?;
    assert!(self_run.status.success(), "self mut_self_iface failed");
    assert!(ref_run.status.success(), "ref mut_self_iface failed");
    let self_out = String::from_utf8_lossy(&self_run.stdout).trim().to_owned();
    let ref_out = String::from_utf8_lossy(&ref_run.stdout).trim().to_owned();
    assert_eq!(self_out, "91215 101622");
    assert_eq!(self_out, ref_out);
    Ok(())
}

/// Checks runtime parity for #416 (`None` returns, two-param turbofish, and `Bool` match).
const ISSUE_416_SN: &str = "\
fn helper_none() -> Option<U64> ! {} { None }
pub fn opt_u64() -> Option<U64> ! {} { None }
pub fn opt_u8() -> Option<U8> ! {} { None }
pub fn opt_call() -> Option<U64> ! {} { helper_none() }
fn first<T, U>(a: T, b: U) -> T ! {} { if b > 0 { a } else { a } }
fn second<T, U>(a: T, b: U) -> U ! {} { if a > 0 { b } else { b } }
pub fn pick_first(x: U8, y: U64) -> U8 ! {} { first::<U8, U64>(x, y) }
pub fn pick_second(x: U8, y: U64) -> U64 ! {} { second::<U8, U64>(x, y) }
pub fn bool_match(c: Bool) -> U8 ! {} { match c { true => 7, false => 3 } }
";

fn assert_issue_416_matches_stage1(
    cc: &str,
    is_msvc: bool,
    host_bin: &Path,
    out_dir: &Path,
) -> Result<(), String> {
    let sn = out_dir.join("issue416.sn");
    fs::write(&sn, ISSUE_416_SN).map_err(|e| e.to_string())?;
    let emitted = Command::new(host_bin)
        .arg(&sn)
        .arg(out_dir.join("issue416_self.c"))
        .output()
        .map_err(|e| format!("run host stage2 on issue416: {e}"))?;
    assert!(
        emitted.status.success(),
        "self-compile issue416 failed: {}",
        String::from_utf8_lossy(&emitted.stderr)
    );

    let ir = srx_sn::check_source("issue416.sn", ISSUE_416_SN)
        .map_err(|e| format!("check issue416: {e:?}"))?;
    let art =
        srx_sn::c11::emit_c11(&ir, "issue416").map_err(|e| format!("emit_c11 issue416: {e:?}"))?;
    let ref_dir = out_dir.join("issue416_ref");
    let abi_dir = ref_dir.join("abi");
    srx_sn::c11::write_artifacts(&art, &ref_dir, &abi_dir, "issue416")?;

    let self_harness = "\
#include <stdint.h>
#include <stdio.h>
typedef struct { uint8_t is_some; uint64_t val; } srx_opt_t;
srx_opt_t sn_opt_u64(void);
srx_opt_t sn_opt_u8(void);
srx_opt_t sn_opt_call(void);
uint8_t sn_pick_first(uint8_t x, uint64_t y);
uint64_t sn_pick_second(uint8_t x, uint64_t y);
uint8_t sn_bool_match(uint8_t c);
int main(void) {
    srx_opt_t a = sn_opt_u64();
    srx_opt_t b = sn_opt_u8();
    srx_opt_t c = sn_opt_call();
    printf(\"%u %u %u %u %llu %u %u\\n\",
           (unsigned)a.is_some,
           (unsigned)b.is_some,
           (unsigned)c.is_some,
           (unsigned)sn_pick_first(9, 1234),
           (unsigned long long)sn_pick_second(9, 1234),
           (unsigned)sn_bool_match(1),
           (unsigned)sn_bool_match(0));
    return 0;
}
";
    let ref_harness = "\
#include \"issue416.h\"
#include <stdio.h>
int main(void) {
    srx_opt_u64_t a = sn_opt_u64();
    srx_opt_u8_t b = sn_opt_u8();
    srx_opt_u64_t c = sn_opt_call();
    printf(\"%u %u %u %u %llu %u %u\\n\",
           (unsigned)a.is_some,
           (unsigned)b.is_some,
           (unsigned)c.is_some,
           (unsigned)sn_pick_first(9, 1234),
           (unsigned long long)sn_pick_second(9, 1234),
           (unsigned)sn_bool_match(1),
           (unsigned)sn_bool_match(0));
    return 0;
}
";
    fs::write(out_dir.join("issue416_harness.c"), self_harness).map_err(|e| e.to_string())?;
    fs::write(ref_dir.join("issue416_harness.c"), ref_harness).map_err(|e| e.to_string())?;

    let exe = if cfg!(windows) { ".exe" } else { "" };
    let self_bin = out_dir.join(format!("issue416_self{exe}"));
    compile_c11(
        cc,
        is_msvc,
        out_dir,
        out_dir,
        &["issue416_self.c", "issue416_harness.c"],
        &self_bin,
        true,
    )?;
    let ref_bin = ref_dir.join(format!("issue416_ref{exe}"));
    compile_c11(
        cc,
        is_msvc,
        &ref_dir,
        &abi_dir,
        &["issue416.c", "issue416_harness.c"],
        &ref_bin,
        true,
    )?;
    let self_run = Command::new(&self_bin)
        .output()
        .map_err(|e| format!("run self issue416: {e}"))?;
    let ref_run = Command::new(&ref_bin)
        .output()
        .map_err(|e| format!("run ref issue416: {e}"))?;
    assert!(self_run.status.success(), "self issue416 failed");
    assert!(ref_run.status.success(), "ref issue416 failed");
    let self_out = String::from_utf8_lossy(&self_run.stdout).trim().to_owned();
    let ref_out = String::from_utf8_lossy(&ref_run.stdout).trim().to_owned();
    assert_eq!(self_out, "0 0 0 9 1234 7 3");
    assert_eq!(self_out, ref_out);
    Ok(())
}

/// `(label, source, rc)`: `rc` is the self-hosted `check` result, `0` when the
/// source is valid, `ERR_INT_RANGE` (52), `ERR_INT_NARROW` (53), or
/// `ERR_TYPE_MISMATCH` (54).
/// `srx-sn` gives the same verdict for each source.
const INT_SINK_CASES: &[(&str, &str, u32)] = &[
    // Literal values (#399).
    ("ret", "pub fn f() -> U8 ! {} { 300 }\n", 52),
    ("sum", "pub fn f() -> U8 ! {} { 200 + 100 }\n", 52),
    ("diff", "pub fn f() -> U8 ! {} { 5 - 6 }\n", 52),
    ("prod", "pub fn f() -> U16 ! {} { 256 * 256 }\n", 52),
    ("neg", "pub fn f() -> I8 ! {} { -129 }\n", 52),
    (
        "wide",
        "pub fn f() -> U32 ! {} { return 4294967295 + 1 }\n",
        52,
    ),
    ("huge", "pub fn f() -> U32 ! {} { 9999999999 - 1 }\n", 52),
    ("ann", "pub fn f() -> U8 ! {} { let x: U8 = 300  x }\n", 52),
    (
        "arg",
        "fn g(x: U8) -> U8 ! {} { x }\npub fn f() -> U8 ! {} { g(300) }\n",
        52,
    ),
    (
        "const",
        "pub const K: U8 = 300\npub fn f() -> U8 ! {} { K }\n",
        52,
    ),
    ("operand", "pub fn f(x: U8) -> U8 ! {} { x + 300 }\n", 52),
    ("bitop", "pub fn f(x: U8) -> U8 ! {} { x | 256 }\n", 52),
    ("cond", "pub fn f(x: U8) -> Bool ! {} { x + 300 > 0 }\n", 52),
    (
        "compound",
        "pub fn f(x: U8) -> U8 ! {} { let r: U8 = x  r += 300  r }\n",
        52,
    ),
    (
        "field",
        "pub struct S { v: U8 }\npub fn f() -> S ! {} { S { v: 300 } }\n",
        52,
    ),
    (
        "elem",
        "pub fn f() -> U8 ! {} { let a: [U8; 2] = [1, 300]  a[0] }\n",
        52,
    ),
    (
        "repeat",
        "pub fn f() -> U8 ! {} { let a: [U8; 2] = [300; 2]  a[0] }\n",
        52,
    ),
    (
        "if",
        "pub fn f(c: Bool) -> U8 ! {} { if c { 1 } else { 300 } }\n",
        52,
    ),
    (
        "match",
        "pub fn f(c: U8) -> U8 ! {} { let y: U8 = match c { 0 => 1, _ => 300 }  y }\n",
        52,
    ),
    (
        "long",
        "pub fn f() -> U8 ! {} { 4+4+4+4+4+4+4+4+4+4+4+4+4+4+4+4+4+4+4+4+4+4+4+4+4+4+4+4+4+4+4+4+4+4+4+4+4+4+4+4+4+4+4+4+4+4+4+4+4+4+4+4+4+4+4+4+4+4+4+4+4+4+4+4 }\n",
        52,
    ),
    (
        "forlit",
        "pub fn f() -> U8 ! {} { for i in 0..300 { let y: U8 = i }  0 }\n",
        52,
    ),
    (
        "fits",
        "fn g(x: I8) -> I8 ! {} { x }\npub fn f() -> U8 ! {} { let a: I8 = g(-128)  let b: U8 = 1000 - 800  b + 2 * 3 }\n",
        0,
    ),
    (
        "u64",
        "pub fn f(x: U64) -> U64 ! {} { let y: U8 = 255  x + 18446744073709551615 }\n",
        0,
    ),
    ("cmp", "pub fn f(x: U8) -> Bool ! {} { x < 300 }\n", 0),
    // Implicit narrowing (#400).
    ("param", "pub fn f(b: U64) -> U8 ! {} { b }\n", 53),
    ("sign", "pub fn f(b: I32) -> U32 ! {} { b }\n", 53),
    ("tosign", "pub fn f(b: U32) -> I32 ! {} { b }\n", 53),
    ("widen", "pub fn f(b: U32) -> I64 ! {} { b }\n", 0),
    (
        "letlit",
        "pub fn f() -> U8 ! {} { let x = 200  x + 100 }\n",
        53,
    ),
    ("letfit", "pub fn f() -> U8 ! {} { let x = 5  x }\n", 0),
    (
        "letsub",
        "pub fn f() -> U8 ! {} { let x = 200  x - 100 }\n",
        0,
    ),
    (
        "letmut",
        "pub fn f() -> U8 ! {} { let x = 5  x = 6  x }\n",
        53,
    ),
    (
        "lettype",
        "pub fn f(b: U64) -> U32 ! {} { let x = b & 255  x }\n",
        53,
    ),
    (
        "letann",
        "pub fn f(b: U64) -> Unit ! {} { let y: I64 = b }\n",
        53,
    ),
    ("mask", "pub fn f(b: U64) -> U8 ! {} { b & 255 }\n", 0),
    ("smask", "pub fn f(b: I64) -> U8 ! {} { b & 255 }\n", 0),
    ("wmask", "pub fn f(b: U64) -> U8 ! {} { b & 65535 }\n", 53),
    ("rem", "pub fn f(b: U64) -> U8 ! {} { b % 256 }\n", 0),
    ("srem", "pub fn f(b: I64) -> U8 ! {} { b % 10 }\n", 53),
    ("shr", "pub fn f(b: U64) -> U8 ! {} { b >> 56 }\n", 0),
    ("div", "pub fn f(b: U64) -> U8 ! {} { b / 2 }\n", 53),
    (
        "exact",
        "pub fn f(b: U64) -> U8 ! {} { (b % 16) * (b % 17) }\n",
        0,
    ),
    (
        "addfit",
        "pub fn f(b: U64) -> U8 ! {} { (b & 100) + (b & 100) }\n",
        0,
    ),
    (
        "addover",
        "pub fn f(b: U64) -> U8 ! {} { (b & 200) + (b & 100) }\n",
        53,
    ),
    ("typed", "pub fn f(b: U8) -> U8 ! {} { b * 200 }\n", 0),
    (
        "mixed",
        "pub fn f(a: U8, b: U64) -> U8 ! {} { a + b }\n",
        53,
    ),
    (
        "joinfit",
        "pub fn f(b: I8, c: U16) -> I32 ! {} { b + c }\n",
        0,
    ),
    (
        "joinwide",
        "pub fn f(b: I8, c: U32) -> I32 ! {} { b + c }\n",
        53,
    ),
    (
        "u64signed",
        "pub fn f(a: I64, b: U64) -> I64 ! {} { a + b }\n",
        53,
    ),
    ("negu", "pub fn f(b: U8) -> U8 ! {} { -b }\n", 53),
    ("bitnot", "pub fn f(b: U64) -> U8 ! {} { ~b }\n", 53),
    (
        "wrapadd",
        "pub fn f(a: U8, b: U64) -> U8 ! {} { wrap_add(a, b) }\n",
        53,
    ),
    (
        "aswrap",
        "pub fn f(a: U8, b: U64) -> U8 ! {} { as_u8_wrap(a + b) }\n",
        0,
    ),
    (
        "cconst",
        "pub const K: U64 = 5\npub fn f() -> U8 ! {} { K }\n",
        53,
    ),
    (
        "assign",
        "pub fn f(a: U8, b: U64) -> U8 ! {} { let r: U8 = a  r = b  r }\n",
        53,
    ),
    (
        "plus",
        "pub fn f(a: U8, b: U64) -> U8 ! {} { let r: U8 = a  r += b  r }\n",
        53,
    ),
    (
        "orset",
        "pub fn f(a: U8, b: U64) -> U8 ! {} { let r: U8 = a  r |= b  r }\n",
        53,
    ),
    (
        "divset",
        "pub fn f(a: U8, b: U64) -> U8 ! {} { let r: U8 = a  r /= b  r }\n",
        0,
    ),
    (
        "andset",
        "pub fn f(a: U8, b: U64) -> U8 ! {} { let r: U8 = a  r &= b  r }\n",
        0,
    ),
    (
        "mutref",
        "pub fn f(x: &mut U8, b: U64) -> Unit ! {} { x = b }\n",
        53,
    ),
    (
        "lit_field",
        "pub struct S { v: U8 }\npub fn f(b: U64) -> S ! {} { S { v: b } }\n",
        53,
    ),
    (
        "set_field",
        "pub struct S { v: U8 }\npub fn f(s: &mut S, b: U64) -> Unit ! {} { s.v = b }\n",
        53,
    ),
    (
        "get_field",
        "pub struct S { d: [U64; 2] }\npub fn f(s: S) -> U8 ! {} { s.d[0] }\n",
        53,
    ),
    (
        "set_elem",
        "pub fn f(b: U64) -> U8 ! {} { let a: [U8; 2] = [0; 2]  a[0] = b  a[1] }\n",
        53,
    ),
    (
        "new_elem",
        "pub fn f(b: U64) -> U8 ! {} { let a: [U8; 2] = [b, b]  a[1] }\n",
        53,
    ),
    (
        "get_elem",
        "pub fn f(a: [U64; 2]) -> U8 ! {} { a[0] }\n",
        53,
    ),
    (
        "call",
        "fn g(x: U8) -> U8 ! {} { x }\npub fn f(b: U64) -> U8 ! {} { g(b) }\n",
        53,
    ),
    (
        "branch",
        "pub fn f(b: U64, c: Bool) -> U8 ! {} { if c { b } else { 0 } }\n",
        53,
    ),
    (
        "some",
        "pub fn f(b: U64) -> Option<U8> ! {} { Some(b) }\n",
        53,
    ),
    (
        "ok",
        "pub fn f(b: U64) -> Result<U8, U32> ! {} { Ok(b) }\n",
        53,
    ),
    (
        "err",
        "pub fn f(b: U64) -> Result<U32, U8> ! {} { Err(b) }\n",
        53,
    ),
    (
        "variant",
        "pub enum E { V(U8), W }\npub fn f(b: U64) -> E ! {} { V(b) }\n",
        53,
    ),
    (
        "forvar",
        "pub fn f(b: U64) -> U8 ! {} { for i in 0..b { let y: U8 = i }  0 }\n",
        53,
    ),
    (
        "arm_err",
        "pub fn f(r: Result<U8, U64>) -> U8 ! {} { match r { Ok(v) => v, Err(e) => e } }\n",
        53,
    ),
    (
        "let_err",
        "pub fn f(b: U64) -> Unit ! {} { let r: Result<U8, U8> = Err(b) }\n",
        53,
    ),
    (
        "arg_err",
        "fn g(r: Result<U8, U8>) -> U8 ! {} { 0 }\npub fn f(b: U64) -> U8 ! {} { g(Err(b)) }\n",
        53,
    ),
    (
        "let_arm",
        "pub fn f(b: U64) -> U8 ! {} { let r: Result<U8, U64> = Err(b)  match r { Ok(v) => v, Err(e) => e } }\n",
        53,
    ),
    (
        "try_err",
        "pub fn f(r: Result<U8, U64>) -> Result<U8, U8> ! {} { let v = r?  Ok(v) }\n",
        53,
    ),
    (
        "method_ret",
        "pub struct V { x: U64 }\npub interface Show { fn show(self: &V) -> U64 ! {} }\nimpl Show for V { fn show(self: &V) -> U64 ! {} { self.x } }\npub fn f(v: V) -> U8 ! {} { v.show() }\n",
        53,
    ),
    (
        "method_arg",
        "pub struct V { x: U8 }\npub interface Show { fn show(self: &V, k: U8) -> U8 ! {} }\nimpl Show for V { fn show(self: &V, k: U8) -> U8 ! {} { k } }\npub fn f(v: V, b: U64) -> U8 ! {} { v.show(b) }\n",
        53,
    ),
    (
        "enum_method",
        "pub enum E { A, B }\npub interface Show { fn show(self: &E) -> U64 ! {} }\nimpl Show for E { fn show(self: &E) -> U64 ! {} { 1 } }\npub fn f(e: E) -> U8 ! {} { e.show() }\n",
        53,
    ),
    (
        "gen_field",
        "pub struct Box<T> { v: T }\npub fn f(b: Box<U64>) -> U8 ! {} { b.v }\n",
        53,
    ),
    (
        "gen_fits",
        "pub struct Box<T> { v: T }\npub fn f(b: Box<U8>) -> U8 ! {} { b.v }\n",
        0,
    ),
    (
        "gen_set",
        "pub struct Box<T> { v: T }\npub fn f(a: &mut Box<U8>, x: U64) -> Unit ! {} { a.v = x }\n",
        53,
    ),
    (
        "gen_let",
        "pub struct Box<T> { v: T }\npub fn f(a: U64) -> Unit ! {} { let b: Box<U8> = Box { v: a } }\n",
        53,
    ),
    (
        "gen_elem",
        "pub struct R<T, const N: U32> { a: [T; N] }\npub fn f(r: &mut R<U8, 4>, x: U64) -> Unit ! {} { r.a[0] = x }\n",
        53,
    ),
    (
        "try_widen",
        "pub fn f(r: Result<U8, U8>) -> Result<U8, U64> ! {} { let v = r?  Ok(v) }\n",
        0,
    ),
    (
        "shadow",
        "pub fn f(x: U64, r: Result<U8, U32>) -> U8 ! {} { match r { Ok(x) => x, Err(_) => 0 } }\n",
        0,
    ),
    (
        "scoped",
        "pub fn f(c: Bool) -> U8 ! {} { if c { let x: U64 = 1 }  let x: U8 = 2  x }\n",
        0,
    ),
    (
        "err_bind",
        "pub fn f(x: U64) -> U8 ! {} { let r = Err(x)  match r { Ok(v) => 0, Err(e) => e, } }\n",
        53,
    ),
    (
        "err_direct",
        "pub fn f(x: U64) -> U8 ! {} { match Err(x) { Ok(v) => 0, Err(e) => e, } }\n",
        53,
    ),
    (
        "err_if",
        "pub fn f(x: U64, c: Bool) -> U8 ! {} { let r = if c { Err(x) } else { Err(x) }  match r { Ok(v) => 0, Err(e) => e, } }\n",
        53,
    ),
    (
        "err_try",
        "pub fn f(x: U64) -> Result<U8, U8> ! {} { let r = Err(x)  let v: U8 = r?  Ok(v) }\n",
        53,
    ),
    (
        "if_some_none",
        "pub fn f(x: U64, c: Bool) -> U8 ! {} { let o = if c { Some(x) } else { None }  match o { Some(v) => v, None => 0, } }\n",
        53,
    ),
    (
        "if_lit_some",
        "pub fn f(b: U8, c: Bool) -> U8 ! {} { let o = if c { Some(b) } else { Some(0) }  match o { Some(v) => v, None => 0, } }\n",
        0,
    ),
    (
        "if_lit_chain",
        "pub fn f(b: U8, c: Bool) -> U8 ! {} { let o = if c { Some(b) } else if b > 0 { Some(0) } else { Some(1) }  match o { Some(v) => v, None => 0, } }\n",
        0,
    ),
    (
        "if_ok_err",
        "pub fn f(b: U8, c: Bool) -> U8 ! {} { let r = if c { Ok(b) } else { Err(b) }  match r { Ok(v) => v, Err(e) => e, } }\n",
        0,
    ),
    (
        "dead_err",
        "pub fn f(b: U8) -> U8 ! {} { let r = Err(b)  match r { Ok(v) => v, Err(e) => e, } }\n",
        0,
    ),
    // A `Bool` value is not an integer (#413).
    (
        "bool_let",
        "pub fn f(c: Bool) -> U8 ! {} { let x: U8 = c  x }\n",
        54,
    ),
    ("bool_ret", "pub fn f(a: U8) -> U8 ! {} { a > 1 }\n", 54),
    ("bool_lit", "pub fn f() -> U8 ! {} { true }\n", 54),
    ("bool_not", "pub fn f(c: Bool) -> U8 ! {} { !c }\n", 54),
    (
        "bool_arg",
        "fn g(x: U8) -> U8 ! {} { x }\npub fn f(c: Bool) -> U8 ! {} { g(c) }\n",
        54,
    ),
    (
        "bool_field",
        "pub struct P { x: U8 }\npub fn f(c: Bool) -> U8 ! {} { let p = P { x: c }  p.x }\n",
        54,
    ),
    (
        "bool_payload",
        "pub fn f(c: Bool) -> Option<U8> ! {} { Some(c) }\n",
        54,
    ),
    ("bool_arith", "pub fn f(c: Bool) -> U8 ! {} { c + 1 }\n", 54),
    ("bool_neg", "pub fn f(c: Bool) -> I8 ! {} { -c }\n", 54),
    (
        "bool_shift",
        "pub fn f(c: Bool) -> U8 ! {} { 1 << c }\n",
        54,
    ),
    (
        "bool_add_assign",
        "pub fn f(c: Bool) -> U8 ! {} { let x: U8 = 1  x += c  x }\n",
        54,
    ),
    (
        "bool_div_assign",
        "pub fn f(c: Bool) -> U8 ! {} { let x: U8 = 1  x /= c  x }\n",
        54,
    ),
    (
        "bool_shift_assign",
        "pub fn f(c: Bool) -> U8 ! {} { let x: U8 = 1  x <<= c  x }\n",
        54,
    ),
    (
        "bool_range",
        "pub fn f(c: Bool) -> U8 ! {} { for i in 0..c { }  0 }\n",
        54,
    ),
    (
        "bool_err",
        "pub fn f(c: Bool) -> Result<U8, U8> ! {} { Err(c) }\n",
        54,
    ),
    (
        "bool_try",
        "fn g() -> Result<U8, Bool> ! {} { Err(true) }\npub fn f() -> Result<U8, U8> ! {} { let v = g()?  Ok(v) }\n",
        54,
    ),
    (
        "bool_arm",
        "pub fn f(c: Bool, x: U8) -> U64 ! {} { let y = if c { x } else { c }  y }\n",
        54,
    ),
    (
        "bool_const",
        "pub const K: Bool = true\npub fn f() -> U8 ! {} { K }\n",
        54,
    ),
    (
        "bool_same",
        "pub struct P { x: Bool }\nfn g(x: Bool) -> Bool ! {} { !x }\npub fn f(a: U8) -> Bool ! {} { let y: Bool = a > 1 && a < 3  let p = P { x: g(y) }  p.x }\n",
        0,
    ),
    (
        "bool_or_assign",
        "pub fn f(c: Bool) -> U8 ! {} { let x: U8 = 1  x |= c  x }\n",
        0,
    ),
    (
        "bool_err_same",
        "pub fn f(c: Bool) -> Result<U8, Bool> ! {} { Err(c) }\n",
        0,
    ),
    (
        "bool_some_same",
        "pub fn f(c: Bool) -> Option<Bool> ! {} { let o: Option<Bool> = Some(c)  o }\n",
        0,
    ),
    (
        "bool_array_same",
        "pub fn f(c: Bool) -> Bool ! {} { let a: [Bool; 2] = [c, true]  a[0] }\n",
        0,
    ),
    // A turbofish argument gives a generic parameter its type (#413).
    (
        "turbofish_arg",
        "fn id<T>(x: T) -> T ! {} { x }\npub fn f(b: U64) -> U8 ! {} { id::<U8>(b) }\n",
        53,
    ),
    (
        "turbofish_ret",
        "fn id<T>(x: T) -> T ! {} { x }\npub fn f(b: U64) -> U8 ! {} { let y: U8 = id::<U64>(b)  y }\n",
        53,
    ),
    (
        "turbofish_fits",
        "fn id<T>(x: T) -> T ! {} { x }\npub fn f(b: U8) -> U64 ! {} { id::<U64>(b) }\n",
        0,
    ),
    (
        "turbofish_widens",
        "fn id<T>(x: T) -> T ! {} { x }\npub fn f(b: U8) -> U64 ! {} { id::<U8>(b) }\n",
        0,
    ),
    // Option None returns, two-param turbofish, type+const array params, and Bool match (#416).
    (
        "opt_none_u64",
        "pub fn f() -> Option<U64> ! {} { None }\n",
        0,
    ),
    ("opt_none_u8", "pub fn f() -> Option<U8> ! {} { None }\n", 0),
    (
        "opt_none_call_mismatch",
        "fn g() -> Option<U64> ! {} { None }\npub fn f() -> Option<U8> ! {} { g() }\n",
        54,
    ),
    (
        "opt_none_call_same",
        "fn g() -> Option<U8> ! {} { None }\npub fn f() -> Option<U8> ! {} { g() }\n",
        0,
    ),
    (
        "opt_call_mismatch",
        "fn g() -> Option<U64> ! {} { Some(1) }\npub fn f() -> Option<U8> ! {} { g() }\n",
        54,
    ),
    (
        "opt_call_try_u8_ok",
        "pub fn f(x: U64) -> Option<U8> ! {} { try_u8(x) }\n",
        0,
    ),
    (
        "opt_call_try_u8_mismatch",
        "pub fn f(x: U64) -> Option<U64> ! {} { try_u8(x) }\n",
        54,
    ),
    (
        "opt_req_else_none",
        "fn h() -> Option<U64> ! {} { None }\npub fn f(x: U64) -> Option<U64> ! {} requires x > 0 else None { Some(x) }\n",
        0,
    ),
    (
        "turbofish_two_first",
        "fn first<T, U>(a: T, b: U) -> T ! {} { a }\npub fn f(x: U8, y: U64) -> U8 ! {} { first::<U8, U64>(x, y) }\n",
        0,
    ),
    (
        "turbofish_two_second_ok",
        "fn second<T, U>(a: T, b: U) -> U ! {} { b }\npub fn f(x: U64, y: U8) -> U64 ! {} { second::<U64, U8>(x, y) }\n",
        0,
    ),
    (
        "turbofish_two_second_narrow_ret",
        "fn second<T, U>(a: T, b: U) -> U ! {} { b }\npub fn f(x: U8, y: U64) -> U8 ! {} { second::<U8, U64>(x, y) }\n",
        53,
    ),
    (
        "turbofish_two_second_narrow_arg",
        "fn second<T, U>(a: T, b: U) -> U ! {} { b }\npub fn f(x: U8, y: U64) -> U64 ! {} { second::<U8, U8>(x, y) }\n",
        53,
    ),
    (
        "turbofish_two_bool",
        "fn second<T, U>(a: T, b: U) -> U ! {} { b }\npub fn f(x: U8, c: Bool) -> U8 ! {} { second::<U8, Bool>(x, c) }\n",
        54,
    ),
    (
        "turbofish_type_const",
        "fn head<T, const N: U32>(a: [T; N]) -> T ! {} { a[0] }\npub fn f(a: [U8; 4]) -> U8 ! {} { head::<U8, 4>(a) }\n",
        0,
    ),
    (
        "turbofish_type_const_narrow",
        "fn head<T, const N: U32>(a: [T; N]) -> T ! {} { a[0] }\npub fn f(a: [U64; 4]) -> U8 ! {} { head::<U64, 4>(a) }\n",
        53,
    ),
    (
        "match_bool_exhaustive",
        "pub fn f(c: Bool) -> U8 ! {} { match c { true => 1, false => 0 } }\n",
        0,
    ),
    (
        "match_bool_wild",
        "pub fn f(c: Bool) -> U8 ! {} { match c { true => 1, _ => 0 } }\n",
        0,
    ),
    (
        "match_bool_narrow",
        "pub fn f(c: Bool, x: U64) -> U8 ! {} { match c { true => x, false => 0 } }\n",
        53,
    ),
    (
        "match_bool_arm_mismatch",
        "pub fn f(c: Bool, x: U8) -> U64 ! {} { match c { true => x, false => c } }\n",
        54,
    ),
];

/// The types that the aggregate cases use (#412).
const TYPE_PRELUDE: &str = "\
pub struct P { x: U8 }
pub struct Q { x: U64 }
pub struct H { a: [U8; 2] }
pub struct Box<T> { v: T }
pub enum E { A(U64), B }
pub enum C { R, G }
";

/// Each source mixes two types of different layout. Both compilers reject it:
/// `ERR_TYPE_MISMATCH` (54) and `IR_TYPE_MISMATCH`.
const TYPE_MISMATCH_CASES: &[(&str, &str)] = &[
    (
        "let_elem",
        "pub fn f(a: [U8; 2]) -> U64 ! {} { let x: [U64; 2] = a  x[0] }",
    ),
    (
        "let_len",
        "pub fn f(a: [U8; 2]) -> U8 ! {} { let x: [U8; 3] = a  x[0] }",
    ),
    (
        "let_struct",
        "pub fn f(a: P) -> U64 ! {} { let x: Q = a  x.x }",
    ),
    (
        "let_opt",
        "pub fn f(a: Option<U8>) -> U64 ! {} { let x: Option<U64> = a  0 }",
    ),
    (
        "let_res",
        "pub fn f(a: Result<U8, U8>) -> U64 ! {} { let x: Result<U64, U8> = a  0 }",
    ),
    ("let_enum", "pub fn f(a: P) -> U64 ! {} { let x: E = a  0 }"),
    (
        "let_generic",
        "pub fn f(a: Box<U8>) -> U64 ! {} { let x: Box<U64> = a  x.v }",
    ),
    (
        "opt_from_scalar",
        "pub fn f(a: U8) -> U64 ! {} { let x: Option<U8> = a  0 }",
    ),
    (
        "scalar_from_array",
        "pub fn f(a: [U8; 2]) -> U64 ! {} { let x: U64 = a  x }",
    ),
    (
        "array_from_scalar",
        "pub fn f(a: U8) -> U8 ! {} { let x: [U8; 2] = a  x[0] }",
    ),
    (
        "scalar_from_literal",
        "pub fn f() -> U64 ! {} { let x: U64 = [1, 2]  x }",
    ),
    (
        "int_to_tagged",
        "pub fn f() -> U64 ! {} { let x: E = 1  0 }",
    ),
    (
        "struct_literal",
        "pub fn f() -> U64 ! {} { let x: Q = P { x: 1 }  x.x }",
    ),
    (
        "some_to_scalar",
        "pub fn f(a: U8) -> U64 ! {} { let x: U64 = Some(a)  x }",
    ),
    (
        "some_to_result",
        "pub fn f(a: U8) -> Result<U8, U8> ! {} { Some(a) }",
    ),
    ("variant_to_struct", "pub fn f() -> P ! {} { E::A(1) }"),
    (
        "assign",
        "pub fn f(a: [U8; 2]) -> U64 ! {} { let x: [U64; 2] = [0, 0]  x = a  x[0] }",
    ),
    (
        "assign_inferred",
        "pub fn f(a: [U8; 2]) -> U64 ! {} { let x = [0, 0]  x = a  x[0] }",
    ),
    (
        "assign_struct",
        "pub fn f(a: P) -> U64 ! {} { let x = Q { x: 0 }  x = a  x.x }",
    ),
    (
        "assign_field",
        "pub fn f(a: [U64; 2]) -> U8 ! {} { let h = H { a: [0, 0] }  h.a = a  h.a[0] }",
    ),
    (
        "compound_scalar",
        "pub fn f(a: P) -> U64 ! {} { let x: U64 = 0  x += a  x }",
    ),
    (
        "struct_field",
        "pub fn f(a: [U64; 2]) -> U8 ! {} { let h = H { a: a }  h.a[0] }",
    ),
    (
        "call_argument",
        "fn g(a: [U8; 2]) -> U8 ! {} { a[0] }\npub fn f(a: [U64; 2]) -> U8 ! {} { g(a) }",
    ),
    (
        "tail_option",
        "pub fn f(a: Option<U8>) -> Option<U64> ! {} { a }",
    ),
    ("tail_enum", "pub fn f(a: P) -> E ! {} { a }"),
    (
        "if_arm",
        "pub fn f(a: [U8; 2], c: Bool) -> U64 ! {} { let x: [U64; 2] = if c { a } else { [0, 0] }  x[0] }",
    ),
    (
        "if_structs",
        "pub fn f(a: P, b: Q, c: Bool) -> U64 ! {} { let x = if c { b } else { a }  x.x }",
    ),
    (
        "if_options",
        "pub fn f(a: Option<U8>, b: Option<U64>, c: Bool) -> U64 ! {} { let x = if c { b } else { a }  0 }",
    ),
    (
        "if_int_option",
        "pub fn f(a: U8, c: Bool) -> U64 ! {} { let x = if c { 1 } else { Some(a) }  0 }",
    ),
];

/// Each source converts an aggregate to its own type. Both compilers accept it.
const TYPE_MATCH_CASES: &[(&str, &str)] = &[
    (
        "borrow",
        "fn g(a: &[U8; 2]) -> U8 ! {} { a[0] }\npub fn f(a: [U8; 2]) -> U8 ! {} { g(&a) }",
    ),
    (
        "literal_elements",
        "pub fn f(b: U8) -> U64 ! {} { let x: [U64; 2] = [b, b]  x[0] }",
    ),
    (
        "literal_let",
        "pub fn f() -> U64 ! {} { let x = [0, 0]  let y: [U64; 2] = x  y[0] }",
    ),
    (
        "field",
        "pub fn f(a: [U8; 2]) -> U8 ! {} { let h = H { a: a }  let x: [U8; 2] = h.a  x[0] }",
    ),
    (
        "some_widens",
        "pub fn f(b: U8) -> Option<U64> ! {} { Some(b) }",
    ),
    (
        "ok_err",
        "pub fn f(b: U8, c: Bool) -> U8 ! {} { let r = if c { Ok(b) } else { Err(b) }  match r { Ok(v) => v, Err(e) => e, } }",
    ),
    (
        "if_some_none",
        "pub fn f(p: P, c: Bool) -> U8 ! {} { let o = if c { Some(p) } else { None }  match o { Some(v) => v.x, None => 0, } }",
    ),
    (
        "if_struct",
        "pub fn f(c: Bool, p: P) -> U8 ! {} { let x = if c { P { x: 1 } } else { p }  x.x }",
    ),
    (
        "generic",
        "pub fn f(a: U8) -> U8 ! {} { let b: Box<U8> = Box { v: a }  let c = b  c.v }",
    ),
    (
        "generic_argument",
        "fn g(b: Box<U64>) -> U64 ! {} { b.v }\npub fn f() -> U64 ! {} { g(Box { v: 1 }) }",
    ),
    (
        "tagged_enum",
        "pub fn f(b: U64, c: Bool) -> U64 ! {} { let e: E = if c { E::A(b) } else { E::B }  let g = e  match g { E::A(v) => v, E::B => 0, } }",
    ),
    (
        "variant_argument",
        "fn g(e: E) -> U64 ! {} { match e { E::A(v) => v, E::B => 0, } }\npub fn f() -> U64 ! {} { g(E::A(1)) + g(E::B) }",
    ),
    (
        "unit_enum",
        "pub fn f() -> U32 ! {} { let x = C::R  let y: C = x  match y { C::R => 1, C::G => 2, } }",
    ),
];

/// Runs each sink and aggregate source through both compilers.
fn assert_int_sinks_match_stage1(host_bin: &Path, out_dir: &Path) -> Result<(), String> {
    let mut wrong = String::new();
    // The check holds one value for each arm of a `match`.
    let mut arms = String::new();
    for i in 0..200 {
        write!(arms, "{i} => {i}, ").map_err(|e| e.to_string())?;
    }
    let many_fit = format!("pub fn f(x: U32) -> U8 ! {{}} {{ match x {{ {arms}_ => 1 }} }}\n");
    let many_narrow =
        format!("pub fn f(x: U32, b: U64) -> U8 ! {{}} {{ match x {{ {arms}_ => b }} }}\n");
    let many_arms = [
        ("many_fit", many_fit.as_str(), 0),
        ("many_narrow", many_narrow.as_str(), 53),
    ];
    let typed: Vec<(&str, String, u32)> = TYPE_MISMATCH_CASES
        .iter()
        .map(|(label, items)| (label, items, 54))
        .chain(
            TYPE_MATCH_CASES
                .iter()
                .map(|(label, items)| (label, items, 0)),
        )
        .map(|(label, items, rc)| (*label, format!("{TYPE_PRELUDE}{items}\n"), rc))
        .collect();
    let typed = typed
        .iter()
        .map(|(label, src, rc)| (*label, src.as_str(), *rc));
    let sinks = INT_SINK_CASES.iter().chain(&many_arms).copied();
    for (label, src, rc) in sinks.chain(typed) {
        let sn = out_dir.join(format!("sink_{label}.sn"));
        fs::write(&sn, src).map_err(|e| e.to_string())?;
        assert_eq!(
            srx_sn::check_source("sink.sn", src).is_ok(),
            rc == 0,
            "srx-sn verdict for {label}"
        );
        let r = Command::new(host_bin)
            .arg(&sn)
            .arg(out_dir.join(format!("sink_{label}.c")))
            .output()
            .map_err(|e| format!("run host stage2 on sink_{label}: {e}"))?;
        let stderr = String::from_utf8_lossy(&r.stderr);
        let as_expected = if rc == 0 {
            r.status.success()
        } else {
            stderr.contains(&format!("rc={rc} ovf=0"))
        };
        if !as_expected {
            writeln!(
                wrong,
                "{label}: want rc={rc}, got {:?} {stderr}",
                r.status.code()
            )
            .map_err(|e| e.to_string())?;
        }
    }
    assert!(wrong.is_empty(), "self-hosted sink checks:\n{wrong}");
    Ok(())
}

/// Builds `WIDTH_TRAP_SN` with the self-hosted compiler and with `srx-sn`, then requires
/// the same exit status and output from both binaries for each case.
fn assert_width_traps_match_stage1(
    cc: &str,
    is_msvc: bool,
    host_bin: &Path,
    out_dir: &Path,
) -> Result<(), String> {
    let sn = out_dir.join("width_trap.sn");
    fs::write(&sn, WIDTH_TRAP_SN).map_err(|e| e.to_string())?;
    let emitted = Command::new(host_bin)
        .arg(&sn)
        .arg(out_dir.join("width_trap_self.c"))
        .output()
        .map_err(|e| format!("run host stage2 on width_trap: {e}"))?;
    assert!(
        emitted.status.success(),
        "self-compile width_trap failed: {}",
        String::from_utf8_lossy(&emitted.stderr)
    );

    let ir = srx_sn::check_source("width_trap.sn", WIDTH_TRAP_SN)
        .map_err(|e| format!("check width_trap: {e:?}"))?;
    let art = srx_sn::c11::emit_c11(&ir, "width_trap")
        .map_err(|e| format!("emit_c11 width_trap: {e:?}"))?;
    let ref_dir = out_dir.join("width_trap_ref");
    let abi_dir = ref_dir.join("abi");
    srx_sn::c11::write_artifacts(&art, &ref_dir, &abi_dir, "width_trap")?;

    let mut harness =
        String::from("#include <stdint.h>\n#include <stdio.h>\n#include <stdlib.h>\n");
    let protos: BTreeSet<&str> = WIDTH_TRAP_CASES.iter().map(|c| c.0).collect();
    for proto in protos {
        harness.push_str(&format!("{proto};\n"));
    }
    harness.push_str(
        "int main(int argc, char **argv) {\n    switch (argc > 1 ? atoi(argv[1]) : -1) {\n",
    );
    for (i, (proto, args, _)) in WIDTH_TRAP_CASES.iter().enumerate() {
        let name = proto
            .split_whitespace()
            .nth(1)
            .and_then(|s| s.split('(').next())
            .ok_or_else(|| format!("bad prototype {proto}"))?;
        harness.push_str(&format!(
            "    case {i}: printf(\"%llu\\n\", (unsigned long long){name}({args})); return 0;\n"
        ));
    }
    harness.push_str("    default: return 99;\n    }\n}\n");
    fs::write(out_dir.join("width_trap_harness.c"), &harness).map_err(|e| e.to_string())?;
    fs::write(ref_dir.join("width_trap_harness.c"), &harness).map_err(|e| e.to_string())?;

    let exe = if cfg!(windows) { ".exe" } else { "" };
    let self_bin = out_dir.join(format!("width_trap_self{exe}"));
    compile_c11(
        cc,
        is_msvc,
        out_dir,
        out_dir,
        &["width_trap_self.c", "width_trap_harness.c"],
        &self_bin,
        true,
    )?;
    let ref_bin = ref_dir.join(format!("width_trap_ref{exe}"));
    compile_c11(
        cc,
        is_msvc,
        &ref_dir,
        &abi_dir,
        &["width_trap.c", "width_trap_harness.c"],
        &ref_bin,
        true,
    )?;

    let mut diverged = Vec::new();
    for (i, (proto, args, traps)) in WIDTH_TRAP_CASES.iter().enumerate() {
        let run = |bin: &Path| {
            Command::new(bin)
                .arg(i.to_string())
                .output()
                .map_err(|e| format!("run {} case {i}: {e}", bin.display()))
        };
        let (own, reference) = (run(&self_bin)?, run(&ref_bin)?);
        let own_err = String::from_utf8_lossy(&own.stderr);
        if reference.status.success() == *traps
            || own.status != reference.status
            || own.stdout != reference.stdout
            || own_err.contains("runtime error:")
        {
            diverged.push(format!(
                "case {i} {proto} ({args}) traps={traps}: self {:?} {:?}, srx-sn {:?} {:?}",
                own.status.code(),
                String::from_utf8_lossy(&own.stdout),
                reference.status.code(),
                String::from_utf8_lossy(&reference.stdout)
            ));
        }
    }
    assert!(
        diverged.is_empty(),
        "self-hosted width traps diverge from srx-sn:\n{}",
        diverged.join("\n")
    );
    Ok(())
}

#[test]
fn selfhost_stage2_compiles_full_stdlib_crates_and_runs_parity_suites() -> Result<(), String> {
    let Some((cc, is_msvc)) = detect_c11_cc() else {
        return Ok(());
    };
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let repo_root = manifest_dir.join("../..");
    let live_src_dir = manifest_dir.join("../../wave4/selfhost/src");

    let dir = temp_dir("full_crates");
    let host_pkg_dir = dir.join("stage2_host_crates");
    let host_src_dir = host_pkg_dir.join("src");
    fs::create_dir_all(&host_src_dir).map_err(|e| e.to_string())?;
    fs::write(
        host_pkg_dir.join("sn.toml"),
        "[package]\nname = \"stage2_host_crates\"\nversion = \"0.4.0\"\nentry = \"src/lib.sn\"\n\n[dependencies]\n",
    )
    .map_err(|e| e.to_string())?;

    let mut host_lex =
        fs::read_to_string(live_src_dir.join("lex.sn")).map_err(|e| format!("read lex.sn: {e}"))?;
    replace_exact_once(
        &mut host_lex,
        "pub const SRC_CAP: U32 = 4096",
        "pub const SRC_CAP: U32 = 98304",
        "SRC_CAP",
    )?;
    replace_exact_once(
        &mut host_lex,
        "bytes: [U8; 4096]",
        "bytes: [U8; 98304]",
        "SrcBuf.bytes",
    )?;
    replace_exact_once(
        &mut host_lex,
        "bytes: [0; 4096]",
        "bytes: [0; 98304]",
        "src_new",
    )?;
    replace_exact_once(
        &mut host_lex,
        "pub const TOK_CAP: U32 = 1024",
        "pub const TOK_CAP: U32 = 32768",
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
            &format!("{name}: [{ty}; 32768]"),
            name,
        )?;
        replace_exact_once(
            &mut host_lex,
            &format!("{name}: [0; 1024]"),
            &format!("{name}: [0; 32768]"),
            name,
        )?;
    }

    let mut host_parse = fs::read_to_string(live_src_dir.join("parse.sn"))
        .map_err(|e| format!("read parse.sn: {e}"))?;
    scale_ast_group(
        &mut host_parse,
        "MOD_CAP",
        &[
            ("mod_name_st", "U32", "0"),
            ("mod_name_ln", "U32", "0"),
            ("mod_name_h", "U64", "0"),
        ],
        8,
        16,
    )?;
    scale_ast_group(
        &mut host_parse,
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
        256,
    )?;
    scale_ast_group(
        &mut host_parse,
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
        32,
    )?;
    scale_ast_group(
        &mut host_parse,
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
        160,
    )?;
    scale_ast_group(
        &mut host_parse,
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
        128,
    )?;
    scale_ast_group(
        &mut host_parse,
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
        32,
    )?;
    scale_ast_group(
        &mut host_parse,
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
        192,
    )?;
    scale_ast_group(
        &mut host_parse,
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
        256,
    )?;
    scale_ast_group(
        &mut host_parse,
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
        512,
    )?;
    scale_ast_group(
        &mut host_parse,
        "REQ_CAP",
        &[
            ("req_cond", "U32", "0"),
            ("req_else", "U32", "0"),
            ("req_has_else", "Bool", "false"),
            ("req_is_ensures", "Bool", "false"),
        ],
        32,
        128,
    )?;
    scale_ast_group(
        &mut host_parse,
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
        256,
    )?;
    scale_ast_group(
        &mut host_parse,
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
        4096,
    )?;
    scale_ast_group(
        &mut host_parse,
        "INIT_CAP",
        &[
            ("si_name_st", "U32", "0"),
            ("si_name_ln", "U32", "0"),
            ("si_name_h", "U64", "0"),
            ("si_expr", "U32", "0"),
        ],
        64,
        512,
    )?;
    scale_ast_group(
        &mut host_parse,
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
        12288,
    )?;
    scale_ast_group(
        &mut host_parse,
        "CALL_ARG_CAP",
        &[("ca_expr", "U32", "0")],
        256,
        2048,
    )?;
    scale_ast_group(
        &mut host_parse,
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
        128,
    )?;
    scale_ast_group(
        &mut host_parse,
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
    )?;
    scale_ast_group(
        &mut host_parse,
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
        128,
    )?;

    let mut host_emit = fs::read_to_string(live_src_dir.join("emit.sn"))
        .map_err(|e| format!("read emit.sn: {e}"))?;
    replace_exact_once(
        &mut host_emit,
        "pub const OUT_CAP: U32 = 16384",
        "pub const OUT_CAP: U32 = 393216",
        "OUT_CAP",
    )?;
    replace_exact_once(
        &mut host_emit,
        "bytes: [U8; 16384]",
        "bytes: [U8; 393216]",
        "OutBuf.bytes",
    )?;
    replace_exact_once(
        &mut host_emit,
        "bytes: [0; 16384]",
        "bytes: [0; 393216]",
        "out_new",
    )?;

    let host_check = fs::read_to_string(live_src_dir.join("check.sn"))
        .map_err(|e| format!("read check.sn: {e}"))?;
    let host_lib = "\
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
    fs::write(host_src_dir.join("lex.sn"), &host_lex).map_err(|e| e.to_string())?;
    fs::write(host_src_dir.join("parse.sn"), &host_parse).map_err(|e| e.to_string())?;
    fs::write(host_src_dir.join("check.sn"), &host_check).map_err(|e| e.to_string())?;
    fs::write(host_src_dir.join("emit.sn"), &host_emit).map_err(|e| e.to_string())?;
    fs::write(host_src_dir.join("lib.sn"), host_lib).map_err(|e| e.to_string())?;

    let (_loaded, ir_mod) = srx_sn::pkg::check_package_with_profile(
        &host_pkg_dir.join("sn.toml"),
        srx_sn::ir::TargetProfile::HostOsSlab,
    )
    .map_err(|e| format!("check stage2_host_crates: {e:?}"))?;

    let out_dir = dir.join("c11");
    let abi_dir = out_dir.join("abi");
    let c11_art = srx_sn::c11::emit_c11(&ir_mod, "stage2_host_crates")
        .map_err(|e| format!("emit_c11 stage2_host_crates: {e:?}"))?;
    srx_sn::c11::write_artifacts(&c11_art, &out_dir, &abi_dir, "stage2_host_crates")?;

    let driver = out_dir.join("driver.c");
    fs::write(
        &driver,
        r#"
#define _CRT_SECURE_NO_WARNINGS 1
#include "stage2_host_crates.h"
#include <stdio.h>
#include <stdlib.h>

int main(int argc, char **argv) {
    if (argc != 3) return 1;
    srx_lex__SrcBuf_t *src = (srx_lex__SrcBuf_t *)calloc(1u, sizeof(*src));
    srx_lex__TokBuf_t *toks = (srx_lex__TokBuf_t *)calloc(1u, sizeof(*toks));
    srx_parse__AstBuf_t *ast = (srx_parse__AstBuf_t *)calloc(1u, sizeof(*ast));
    srx_emit__OutBuf_t *out = (srx_emit__OutBuf_t *)calloc(1u, sizeof(*out));
    FILE *fin = NULL;
    FILE *fout = NULL;
    int ch = 0;
    uint32_t rc = 0u;
    if (!src || !toks || !ast || !out) {
        free(src); free(toks); free(ast); free(out);
        return 2;
    }
    fin = fopen(argv[1], "rb");
    if (!fin) {
        free(src); free(toks); free(ast); free(out);
        return 3;
    }
    while ((ch = fgetc(fin)) != EOF) {
        if (src->len >= 98304u) {
            fclose(fin);
            free(src); free(toks); free(ast); free(out);
            return 4;
        }
        src->bytes.data[src->len] = (uint8_t)ch;
        src->len += 1u;
    }
    fclose(fin);
    rc = sn_stage2_compile(src, toks, ast, out);
    if (rc != 0u || out->overflow) {
        fprintf(stderr,
            "stage2_host_crates compile(%s) failed: rc=%u ovf=%u (len=%u toks=%u mods=%u imps=%u ens=%u evs=%u cns=%u sds=%u sfs=%u fns=%u ps=%u reqs=%u mas=%u sts=%u sis=%u exs=%u cas=%u out=%u)\n",
            argv[1], rc, (unsigned)out->overflow, src->len, toks->count, ast->mod_count,
            ast->imp_count, ast->en_count, ast->ev_count, ast->cn_count, ast->sd_count,
            ast->sf_count, ast->fn_count, ast->p_count, ast->req_count, ast->ma_count,
            ast->st_count, ast->si_count, ast->ex_count, ast->ca_count, out->len);
        free(src); free(toks); free(ast); free(out);
        return 5;
    }
    fout = fopen(argv[2], "wb");
    if (!fout) {
        free(src); free(toks); free(ast); free(out);
        return 6;
    }
    if (fwrite(out->bytes.data, 1u, (size_t)out->len, fout) != (size_t)out->len) {
        fclose(fout);
        free(src); free(toks); free(ast); free(out);
        return 7;
    }
    fclose(fout);
    free(src); free(toks); free(ast); free(out);
    return 0;
}
"#,
    )
    .map_err(|e| e.to_string())?;

    let host_bin = out_dir.join(if is_msvc {
        "stage2_host_crates.exe"
    } else {
        "stage2_host_crates"
    });
    compile_c11_opt(
        &cc,
        is_msvc,
        &out_dir,
        &abi_dir,
        &["stage2_host_crates.c", "driver.c"],
        &host_bin,
        true,
        true,
    )?;

    let covered_sn_files: RefCell<BTreeSet<String>> = RefCell::new(BTreeSet::new());
    let record_covered = |path: &Path| -> Result<(), String> {
        let rel = path
            .strip_prefix(&repo_root)
            .map_err(|e| format!("strip_prefix {}: {e}", path.display()))?;
        covered_sn_files
            .borrow_mut()
            .insert(rel.to_string_lossy().replace('\\', "/"));
        Ok(())
    };

    let run_full_crate_with_harness = |label: &str,
                                       mods: &[(&str, PathBuf)],
                                       root_path: &std::path::Path,
                                       harness_src: &str|
     -> Result<(), String> {
        let mut combined = String::new();
        for (mod_name, path) in mods {
            record_covered(path)?;
            let src =
                fs::read_to_string(path).map_err(|e| format!("read {}: {e}", path.display()))?;
            combined.push_str(&format!("mod {mod_name} {{\n{src}\n}}\n\n"));
        }
        record_covered(root_path)?;
        let root_src = fs::read_to_string(root_path)
            .map_err(|e| format!("read {}: {e}", root_path.display()))?;
        combined.push_str(&root_src);
        combined.push('\n');

        let in_path = out_dir.join(format!("crate_{label}.sn"));
        let c1 = out_dir.join(format!("crate_{label}_1.c"));
        let c2 = out_dir.join(format!("crate_{label}_2.c"));
        fs::write(&in_path, &combined).map_err(|e| e.to_string())?;
        for out_c in [&c1, &c2] {
            let r = Command::new(&host_bin)
                .arg(&in_path)
                .arg(out_c)
                .output()
                .map_err(|e| format!("run stage2_host_crates on {label}: {e}"))?;
            assert!(
                r.status.success(),
                "stage2_host_crates failed compiling full crate {label} ({:?}): {}",
                r.status.code(),
                String::from_utf8_lossy(&r.stderr)
            );
        }
        let b1 = fs::read(&c1).map_err(|e| e.to_string())?;
        let b2 = fs::read(&c2).map_err(|e| e.to_string())?;
        assert!(!b1.is_empty(), "empty crate_{label}_1.c");
        assert_eq!(
            srx_sn::sha256::sha256_hex(&b1),
            srx_sn::sha256::sha256_hex(&b2),
            "non-deterministic SHA-256 on repeated full crate {label} self-compilation"
        );
        let harness = out_dir.join(format!("crate_{label}_harness.c"));
        fs::write(&harness, harness_src).map_err(|e| e.to_string())?;
        let exec_bin = out_dir.join(if is_msvc {
            format!("crate_{label}_exec.exe")
        } else {
            format!("crate_{label}_exec")
        });
        compile_c11(
            &cc,
            is_msvc,
            &out_dir,
            &out_dir,
            &[
                &format!("crate_{label}_1.c"),
                &format!("crate_{label}_harness.c"),
            ],
            &exec_bin,
            true,
        )?;
        let exec = Command::new(&exec_bin)
            .output()
            .map_err(|e| format!("run crate_{label}_exec: {e}"))?;
        assert!(
            exec.status.success(),
            "self-compiled full crate {label} parity suite failed ({:?}): {}",
            exec.status.code(),
            String::from_utf8_lossy(&exec.stderr)
        );
        Ok(())
    };

    let run_full_crate = |label: &str,
                          mods: &[(&str, PathBuf)],
                          root_path: &std::path::Path,
                          suite_fn: &str|
     -> Result<(), String> {
        let harness_src = format!(
            "#include <stdint.h>\nuint32_t {suite_fn}(void);\nint main(void) {{ return (int){suite_fn}(); }}\n"
        );
        run_full_crate_with_harness(label, mods, root_path, &harness_src)
    };

    let sn_base_dir = repo_root.join("stdlib/sn-base/src");
    let sn_sys_dir = repo_root.join("stdlib/sn-sys/src");
    let sn_bridge_dir = repo_root.join("stdlib/sn-bridge/src");
    let sharbh_core_dir = repo_root.join("stdlib/sharbh-core/src");
    let prangri_core_dir = repo_root.join("stdlib/prangri-core/src");
    let tools_verify_dir = repo_root.join("tools/sn-verify/src");
    let compiler_dir = repo_root.join("compiler/srx-sn/src");
    let tools_cli_dir = repo_root.join("tools/sn-cli/src");

    run_full_crate(
        "prangri_core",
        &[
            ("math", sn_base_dir.join("math.sn")),
            ("core", prangri_core_dir.join("core.sn")),
            ("diff", prangri_core_dir.join("diff.sn")),
            ("layout", prangri_core_dir.join("layout.sn")),
            ("platform", prangri_core_dir.join("platform.sn")),
            ("render", prangri_core_dir.join("render.sn")),
            ("sbc", prangri_core_dir.join("sbc.sn")),
            ("seam", prangri_core_dir.join("seam.sn")),
            ("shell", prangri_core_dir.join("shell.sn")),
            ("web", prangri_core_dir.join("web.sn")),
            ("widgets", prangri_core_dir.join("widgets.sn")),
        ],
        &prangri_core_dir.join("lib.sn"),
        "sn_prangri_core_parity_suite",
    )?;

    run_full_crate(
        "sharbh_core",
        &[
            ("math", sn_base_dir.join("math.sn")),
            ("lease", sn_base_dir.join("lease.sn")),
            ("spsc", sn_sys_dir.join("spsc.sn")),
            ("reactor", sn_sys_dir.join("reactor.sn")),
            ("agent", sharbh_core_dir.join("agent.sn")),
            ("editor", sharbh_core_dir.join("editor.sn")),
            ("kit", sharbh_core_dir.join("kit.sn")),
            ("lint", sharbh_core_dir.join("lint.sn")),
            ("pty", sharbh_core_dir.join("pty.sn")),
            ("srxd", sharbh_core_dir.join("srxd.sn")),
            ("vcs", sharbh_core_dir.join("vcs.sn")),
        ],
        &sharbh_core_dir.join("lib.sn"),
        "sn_sharbh_core_parity_suite",
    )?;

    run_full_crate(
        "sn_sys",
        &[
            ("math", sn_base_dir.join("math.sn")),
            ("crypto", sn_base_dir.join("crypto.sn")),
            ("lease", sn_base_dir.join("lease.sn")),
            ("spsc", sn_sys_dir.join("spsc.sn")),
            ("entropy", sn_sys_dir.join("entropy.sn")),
            ("reactor", sn_sys_dir.join("reactor.sn")),
            ("vault", sn_sys_dir.join("vault.sn")),
        ],
        &sn_sys_dir.join("lib.sn"),
        "sn_sn_sys_parity_suite",
    )?;

    run_full_crate(
        "sn_base",
        &[
            ("math", sn_base_dir.join("math.sn")),
            ("slice", sn_base_dir.join("slice.sn")),
            ("lease", sn_base_dir.join("lease.sn")),
            ("crypto", sn_base_dir.join("crypto.sn")),
            ("inline_buf", sn_base_dir.join("inline_buf.sn")),
            ("inline_str", sn_base_dir.join("inline_str.sn")),
        ],
        &sn_base_dir.join("lib.sn"),
        "sn_sn_base_self_test",
    )?;

    run_full_crate(
        "sn_bridge",
        &[
            ("math", sn_base_dir.join("math.sn")),
            ("slice", sn_base_dir.join("slice.sn")),
            ("crypto", sn_base_dir.join("crypto.sn")),
            ("inline_buf", sn_base_dir.join("inline_buf.sn")),
            ("schema", sn_bridge_dir.join("schema.sn")),
            ("codegen", sn_bridge_dir.join("codegen.sn")),
            ("pqc_mtu", sn_bridge_dir.join("pqc_mtu.sn")),
        ],
        &sn_bridge_dir.join("lib.sn"),
        "sn_sn_bridge_parity_suite",
    )?;

    run_full_crate(
        "tools_sn_verify",
        &[
            ("math", sn_base_dir.join("math.sn")),
            ("domain", tools_verify_dir.join("domain.sn")),
            ("analyzer", tools_verify_dir.join("analyzer.sn")),
            ("falsify", tools_verify_dir.join("falsify.sn")),
            ("smt2", tools_verify_dir.join("smt2.sn")),
            ("report", tools_verify_dir.join("report.sn")),
        ],
        &tools_verify_dir.join("lib.sn"),
        "sn_verify_tools_sn_verify_self_check",
    )?;

    run_full_crate(
        "compiler_srx_sn",
        &[
            ("math", sn_base_dir.join("math.sn")),
            ("guide", compiler_dir.join("guide.sn")),
            ("stage0_entry", compiler_dir.join("stage0_entry.sn")),
            ("studio_wasm", compiler_dir.join("studio_wasm.sn")),
        ],
        &compiler_dir.join("main.sn"),
        "sn_srx_sn_compiler_self_check",
    )?;

    run_full_crate_with_harness(
        "tools_sn_cli",
        &[
            ("math", sn_base_dir.join("math.sn")),
            ("crypto", sn_base_dir.join("crypto.sn")),
            ("lease", sn_base_dir.join("lease.sn")),
            ("slice", sn_base_dir.join("slice.sn")),
            ("spsc", sn_sys_dir.join("spsc.sn")),
            ("entropy", sn_sys_dir.join("entropy.sn")),
            ("reactor", sn_sys_dir.join("reactor.sn")),
            ("vault", sn_sys_dir.join("vault.sn")),
        ],
        &tools_cli_dir.join("main.sn"),
        r#"
#include <stdint.h>
static uint32_t g_kv_count = 0u;
static uint32_t g_last_rc = 99u;
void host_emit_kv(uint32_t key_id, uint64_t value) { (void)key_id; (void)value; g_kv_count += 1u; }
void host_emit_status(uint32_t cmd_id, uint32_t rc) { (void)cmd_id; g_last_rc = rc; }
uint32_t sn_sn_cli_abi_version(void);
uint32_t sn_sn_cli_self_check(void);
uint32_t sn_sn_cli_run(uint32_t cmd, uint64_t arg0, uint64_t arg1);
int main(void) {
    if (sn_sn_cli_abi_version() != 1u) return 1;
    if (sn_sn_cli_self_check() != 0u) return 2;
    if (sn_sn_cli_run(1u, 32u, 7ULL) != 0u) return 3;
    if (g_kv_count < 2u || g_last_rc != 0u) return 4;
    return 0;
}
"#,
    )?;

    let run_single_file =
        |label: &str, path: &std::path::Path, harness_src: &str| -> Result<(), String> {
            record_covered(path)?;
            let src_bytes = fs::read(path).map_err(|e| format!("read {}: {e}", path.display()))?;
            let in_path = out_dir.join(format!("single_{label}.sn"));
            let c1 = out_dir.join(format!("single_{label}_1.c"));
            let c2 = out_dir.join(format!("single_{label}_2.c"));
            fs::write(&in_path, &src_bytes).map_err(|e| e.to_string())?;
            for out_p in [&c1, &c2] {
                let run = Command::new(&host_bin)
                    .arg(&in_path)
                    .arg(out_p)
                    .output()
                    .map_err(|e| format!("run host stage2 on single {label}: {e}"))?;
                assert!(
                    run.status.success(),
                    "self-compile single {label} failed ({:?}): {}",
                    run.status.code(),
                    String::from_utf8_lossy(&run.stderr)
                );
            }
            let b1 = fs::read(&c1).map_err(|e| e.to_string())?;
            let b2 = fs::read(&c2).map_err(|e| e.to_string())?;
            assert!(!b1.is_empty(), "empty single_{label}_1.c");
            assert_eq!(
                srx_sn::sha256::sha256_hex(&b1),
                srx_sn::sha256::sha256_hex(&b2),
                "non-deterministic SHA-256 on repeated single {label} self-compilation"
            );
            let harness = out_dir.join(format!("single_{label}_harness.c"));
            fs::write(&harness, harness_src).map_err(|e| e.to_string())?;
            let exec_bin = out_dir.join(if is_msvc {
                format!("single_{label}_exec.exe")
            } else {
                format!("single_{label}_exec")
            });
            compile_c11(
                &cc,
                is_msvc,
                &out_dir,
                &out_dir,
                &[
                    &format!("single_{label}_1.c"),
                    &format!("single_{label}_harness.c"),
                ],
                &exec_bin,
                true,
            )?;
            let exec = Command::new(&exec_bin)
                .output()
                .map_err(|e| format!("run single_{label}_exec: {e}"))?;
            assert!(
                exec.status.success(),
                "self-compiled single {label} harness failed ({:?}): {}",
                exec.status.code(),
                String::from_utf8_lossy(&exec.stderr)
            );
            Ok(())
        };

    let run_single_file_expect_err =
        |label: &str, path: &std::path::Path, expected_rc: u32| -> Result<(), String> {
            record_covered(path)?;
            let src_bytes = fs::read(path).map_err(|e| format!("read {}: {e}", path.display()))?;
            let in_path = out_dir.join(format!("single_{label}.sn"));
            let c1 = out_dir.join(format!("single_{label}_1.c"));
            let c2 = out_dir.join(format!("single_{label}_2.c"));
            fs::write(&in_path, &src_bytes).map_err(|e| e.to_string())?;
            let needle = format!("rc={expected_rc} ovf=0");
            for out_p in [&c1, &c2] {
                let run = Command::new(&host_bin)
                    .arg(&in_path)
                    .arg(out_p)
                    .output()
                    .map_err(|e| format!("run host stage2 on single {label}: {e}"))?;
                let stderr = String::from_utf8_lossy(&run.stderr);
                assert!(
                    !run.status.success(),
                    "expected rejection ({needle}) for single {label}, got success"
                );
                assert!(
                    stderr.contains(&needle),
                    "single {label} expected stderr containing `{needle}`, got ({:?}): {stderr}",
                    run.status.code()
                );
            }
            Ok(())
        };

    run_single_file(
        "probe_blood",
        &repo_root.join("probes/blood/main.sn"),
        r#"
#include <stdint.h>
static uint32_t g_emits = 0u;
void io_emit(uint64_t value) { (void)value; g_emits += 1u; }
uint64_t timer_tick(void) { return 100ULL; }
uint64_t sn_dispatch_batch(uint32_t rounds, uint64_t seed);
int main(void) {
    if (sn_dispatch_batch(4u, 7ULL) == 0ULL) return 1;
    if (sn_dispatch_batch(0u, 7ULL) != 7ULL) return 2;
    return g_emits == 1u ? 0 : 3;
}
"#,
    )?;

    run_single_file(
        "probe_rp2350",
        &repo_root.join("probes/rp2350/main.sn"),
        r#"
#include <stdint.h>
static uint64_t g_slot = 0ULL;
uint64_t spsc_pop(void) { uint64_t v = g_slot; g_slot = 0ULL; return v; }
uint8_t spsc_push(uint32_t seq, uint64_t payload) { (void)seq; g_slot = payload; return 1u; }
void wfe_tick(void) {}
uint8_t sn_core0_step(uint32_t seq, uint64_t payload);
uint32_t sn_core1_drain(uint32_t limit);
int main(void) {
    if (sn_core0_step(1u, 99ULL) != 1u) return 1;
    if (sn_core1_drain(4u) != 1u) return 2;
    if (sn_core1_drain(0u) != 0u) return 3;
    return 0;
}
"#,
    )?;

    run_single_file(
        "probe_pizero",
        &repo_root.join("probes/pizero/echo.sn"),
        r#"
#include <stdint.h>
uint32_t sn_echo_sequence(uint32_t sequence);
int main(void) {
    if (sn_echo_sequence(0u) != 0u) return 1;
    return sn_echo_sequence(UINT32_MAX) == UINT32_MAX ? 0 : 2;
}
"#,
    )?;

    run_single_file(
        "wave1_lint_rules",
        &repo_root.join("wave1/lint/rules.sn"),
        r#"
#include <stdint.h>
uint64_t sn_ste_rule_severity(uint64_t rule_code);
uint8_t sn_ste_should_emit(uint64_t rule_code, uint8_t errors_only);
uint64_t sn_ste_classify_word(uint8_t is_tn, uint8_t is_contraction, uint32_t filler_idx, uint8_t is_banned, uint8_t is_ing_candidate);
int main(void) {
    if (sn_ste_rule_severity(1ULL) != 1ULL) return 1;
    if (sn_ste_should_emit(1ULL, 1u) != 1u) return 2;
    if (sn_ste_classify_word(0u, 1u, 0u, 0u, 0u) != 1ULL) return 3;
    return 0;
}
"#,
    )?;

    run_single_file(
        "wave1_proto",
        &repo_root.join("wave1/proto/proto.sn"),
        r#"
#include <stdint.h>
typedef struct srx_NegotiateResult { uint8_t ok; uint8_t pad; uint16_t major; uint16_t minor; uint16_t err_code; } srx_NegotiateResult_t;
uint16_t sn_proto_major(void);
uint32_t sn_proto_header_len(void);
uint8_t sn_proto_is_valid_plane(uint8_t plane);
srx_NegotiateResult_t sn_proto_negotiate_local_n1(uint16_t lmaj, uint16_t lmin, uint16_t pmin_maj, uint16_t pmin_min, uint16_t pmax_maj, uint16_t pmax_min);
int main(void) {
    if (sn_proto_major() != 1u) return 1;
    if (sn_proto_header_len() != 28u) return 2;
    if (sn_proto_is_valid_plane(1u) != 1u) return 3;
    if (sn_proto_is_valid_plane(9u) != 0u) return 4;
    srx_NegotiateResult_t r = sn_proto_negotiate_local_n1(1u, 0u, 1u, 0u, 1u, 0u);
    return (r.ok == 1u && r.major == 1u && r.minor == 0u && r.err_code == 0u) ? 0 : 5;
}
"#,
    )?;

    run_single_file(
        "wave3_runtime",
        &repo_root.join("wave3/runtime/runtime.sn"),
        r#"
#include <stdint.h>
typedef struct srx_PoolPartitionPod { uint32_t net_active; uint32_t net_cap; uint32_t fs_active; uint32_t fs_cap; uint32_t db_active; uint32_t db_cap; } srx_PoolPartitionPod_t;
uint32_t leaf_block_ffi_db_step(uint32_t stmt_id) { return stmt_id + 1u; }
uint32_t leaf_block_ffi_fs_sync(uint32_t fd_id) { return fd_id + 2u; }
uint32_t leaf_block_ffi_net_dns(uint32_t req_id) { return req_id + 3u; }
uint32_t leaf_cancel_io_cooperative(uint32_t fd_id, uint32_t generation) { (void)fd_id; (void)generation; return 1u; }
uint32_t leaf_escalate_close_fd(uint32_t fd_id) { (void)fd_id; return 1u; }
uint8_t sn_rt_pool_can_submit(srx_PoolPartitionPod_t pools, uint32_t kind);
uint32_t sn_rt_dispatch_block_ffi(uint32_t kind, uint32_t id);
int main(void) {
    srx_PoolPartitionPod_t p = { 1u, 4u, 2u, 2u, 0u, 1u };
    if (sn_rt_pool_can_submit(p, 0u) != 1u) return 1;
    if (sn_rt_pool_can_submit(p, 1u) != 0u) return 2;
    if (sn_rt_dispatch_block_ffi(0u, 10u) != 13u) return 3;
    return 0;
}
"#,
    )?;
    let wave3_c = fs::read_to_string(out_dir.join("single_wave3_runtime_1.c"))
        .map_err(|e| format!("read single_wave3_runtime_1.c: {e}"))?;
    let fn_start = wave3_c
        .find("uint32_t sn_rt_slot_cancel_step(srx_LeaseSlotPod_t sn_v_slot, srx_BufLeasePod_t sn_v_lease, uint64_t sn_v_now_ns) {")
        .ok_or("missing sn_rt_slot_cancel_step definition in single_wave3_runtime_1.c")?;
    let fn_body = &wave3_c[fn_start..];
    let default_idx = fn_body
        .find("default:")
        .ok_or("missing default case in sn_rt_slot_cancel_step")?;
    let fn_cases = &fn_body[..default_idx];
    assert!(
        fn_cases.contains("srx_ret = SRX_CancelOutcome_CancelOk;"),
        "expected lowered yield return for CancelOk:\n{fn_cases}"
    );
    assert!(
        fn_cases.contains("srx_ret = SRX_CancelOutcome_CancelStaleLease;"),
        "expected lowered yield return for CancelStaleLease:\n{fn_cases}"
    );
    assert!(
        !fn_cases.contains("return SRX_CancelOutcome_CancelOk;"),
        "unexpected raw return inside yield state machine:\n{fn_cases}"
    );
    assert!(
        !fn_cases.contains("            }\n            sn_done = 1u;"),
        "unexpected unreachable trailing sn_done after exhaustive if/else:\n{fn_cases}"
    );

    run_single_file(
        "kata_01_effect_leak_solution",
        &repo_root.join("learn/katas/01-effect-leak/solution/main.sn"),
        r#"
#include <stdint.h>
static uint32_t g_pings = 0u;
void emit_ping(void) { g_pings += 1u; }
void sn_run_probe(void);
int main(void) {
    sn_run_probe();
    return g_pings == 1u ? 0 : 1;
}
"#,
    )?;
    run_single_file_expect_err(
        "kata_01_effect_leak_starter",
        &repo_root.join("learn/katas/01-effect-leak/starter/main.sn"),
        24,
    )?;

    run_single_file(
        "kata_02_secret_opacity_solution",
        &repo_root.join("learn/katas/02-secret-opacity/solution/main.sn"),
        r#"
#include <stdint.h>
uint8_t srx_sn_ct_eq(uint64_t a, uint64_t b) { return a == b ? 1u : 0u; }
uint8_t sn_verify_tag(uint64_t a, uint64_t b);
int main(void) {
    if (sn_verify_tag(42ULL, 42ULL) != 1u) return 1;
    if (sn_verify_tag(42ULL, 43ULL) != 0u) return 2;
    return 0;
}
"#,
    )?;
    run_single_file_expect_err(
        "kata_02_secret_opacity_starter",
        &repo_root.join("learn/katas/02-secret-opacity/starter/main.sn"),
        42,
    )?;

    run_single_file(
        "kata_03_yield_lock_solution",
        &repo_root.join("learn/katas/03-yield-lock/solution/main.sn"),
        r#"
#include <stdint.h>
static uint32_t g_seq = 0u;
void io_flush(void) { g_seq = g_seq * 10u + 1u; }
uint64_t acquire_lock(void) { g_seq = g_seq * 10u + 2u; return 7ULL; }
void sn_flush_state(void);
int main(void) {
    sn_flush_state();
    return g_seq == 12u ? 0 : 1;
}
"#,
    )?;
    run_single_file_expect_err(
        "kata_03_yield_lock_starter",
        &repo_root.join("learn/katas/03-yield-lock/starter/main.sn"),
        46,
    )?;

    // Register files covered by the sibling selfhost_stage2 tests:
    // - wave4/stage2/*.sn (cas.sn in Test 1; lexer/parser/checker/emitter.sn in Test 2)
    // - wave4/selfhost/src/{lex,parse,check,emit}.sn (Tests 2 and 3)
    // - wave4/selfhost/src/lib.sn (Test 1 Tier 1 C11+UBSan & Tier 2 WASM parity)
    // - compiler/studio-wasm/src/main.sn (covered by wasm_studio_v1 and xtask compiler studio-wasm)
    // - tools/sn-verify-worker/src/main.sn (covered by xtask verify build-worker and zero-oracle tests)
    for rel in [
        "compiler/studio-wasm/src/main.sn",
        "tools/sn-verify-worker/src/main.sn",
        "wave4/stage2/cas.sn",
        "wave4/stage2/checker.sn",
        "wave4/stage2/emitter.sn",
        "wave4/stage2/lexer.sn",
        "wave4/stage2/parser.sn",
        "wave4/selfhost/src/check.sn",
        "wave4/selfhost/src/emit.sn",
        "wave4/selfhost/src/lex.sn",
        "wave4/selfhost/src/lib.sn",
        "wave4/selfhost/src/parse.sn",
    ] {
        covered_sn_files.borrow_mut().insert(rel.to_string());
    }

    let actual_sn_files = collect_repo_sn_files(&repo_root)?;
    let covered = covered_sn_files.into_inner();
    if actual_sn_files != covered {
        let missing: Vec<&str> = actual_sn_files
            .difference(&covered)
            .map(String::as_str)
            .collect();
        let extra: Vec<&str> = covered
            .difference(&actual_sn_files)
            .map(String::as_str)
            .collect();
        return Err(format!(
            "selfhost_stage2 .sn coverage mismatch: missing={missing:?} extra={extra:?}"
        ));
    }

    // Synthetic SN-SEM-01 runtime trap & @no_trap / float elision check (in temp dir, not repo).
    {
        let trap_sn = out_dir.join("sn_sem_01_traps.sn");
        let trap_c1 = out_dir.join("sn_sem_01_traps_1.c");
        let trap_c2 = out_dir.join("sn_sem_01_traps_2.c");
        let trap_harness = out_dir.join("sn_sem_01_traps_harness.c");
        let trap_bin = out_dir.join(if is_msvc {
            "sn_sem_01_traps_exec.exe"
        } else {
            "sn_sem_01_traps_exec"
        });
        fs::write(
            &trap_sn,
            r#"
pub fn div_u64_trap(a: U64, b: U64) -> U64 ! {} {
    a / b
}
pub fn rem_u64_trap(a: U64, b: U64) -> U64 ! {} {
    a % b
}
pub fn div_i64_trap(a: I64, b: I64) -> I64 ! {} {
    a / b
}
pub fn rem_i64_trap(a: I64, b: I64) -> I64 ! {} {
    a % b
}
pub fn shl_u64_trap(a: U64, b: U64) -> U64 ! {} {
    a << b
}
pub fn shr_u64_trap(a: U64, b: U64) -> U64 ! {} {
    a >> b
}
pub fn div_f64_ok(a: F64, b: F64) -> F64 ! {} {
    a / b
}
@no_trap
pub fn div_no_trap(a: U64, b: U64) -> U64 ! {} requires b > 0 else 0 {
    a / b
}
"#,
        )
        .map_err(|e| e.to_string())?;
        for out_c in [&trap_c1, &trap_c2] {
            let r = Command::new(&host_bin)
                .arg(&trap_sn)
                .arg(out_c)
                .output()
                .map_err(|e| format!("run host stage2 on sn_sem_01_traps: {e}"))?;
            assert!(
                r.status.success(),
                "self-compile sn_sem_01_traps failed ({:?}): {}",
                r.status.code(),
                String::from_utf8_lossy(&r.stderr)
            );
        }
        let b1 = fs::read(&trap_c1).map_err(|e| e.to_string())?;
        let b2 = fs::read(&trap_c2).map_err(|e| e.to_string())?;
        assert_eq!(
            srx_sn::sha256::sha256_hex(&b1),
            srx_sn::sha256::sha256_hex(&b2),
            "non-deterministic SHA-256 on sn_sem_01_traps"
        );
        let c_text = String::from_utf8_lossy(&b1);
        for (fn_sig, forbidden) in [
            (
                "double sn_div_f64_ok(double sn_v_a, double sn_v_b) {",
                "srx_sn_div_",
            ),
            (
                "uint64_t sn_div_no_trap(uint64_t sn_v_a, uint64_t sn_v_b) {",
                "srx_sn_div_",
            ),
        ] {
            let start = c_text
                .find(fn_sig)
                .ok_or_else(|| format!("missing `{fn_sig}` in sn_sem_01_traps_1.c:\n{c_text}"))?;
            let body = &c_text[start + fn_sig.len()..];
            let end = body
                .find("\n}")
                .ok_or_else(|| format!("unterminated `{fn_sig}` in sn_sem_01_traps_1.c"))?;
            assert!(
                !body[..end].contains(forbidden),
                "unexpected `{forbidden}` inside `{fn_sig}`:\n{}",
                &body[..end]
            );
        }
        fs::write(
            &trap_harness,
            r#"
#include <stdint.h>
#include <stdlib.h>
uint64_t sn_div_u64_trap(uint64_t a, uint64_t b);
uint64_t sn_rem_u64_trap(uint64_t a, uint64_t b);
int64_t sn_div_i64_trap(int64_t a, int64_t b);
int64_t sn_rem_i64_trap(int64_t a, int64_t b);
uint64_t sn_shl_u64_trap(uint64_t a, uint64_t b);
uint64_t sn_shr_u64_trap(uint64_t a, uint64_t b);
double sn_div_f64_ok(double a, double b);
uint64_t sn_div_no_trap(uint64_t a, uint64_t b);
int main(int argc, char **argv) {
    int mode = (argc > 1) ? atoi(argv[1]) : 0;
    int64_t imin = (-9223372036854775807LL - 1LL);
    if (mode == 0) {
        if (sn_div_u64_trap(20ULL, 4ULL) != 5ULL) return 1;
        if (sn_rem_u64_trap(20ULL, 6ULL) != 2ULL) return 2;
        if (sn_div_i64_trap(-20LL, 4LL) != -5LL) return 3;
        if (sn_rem_i64_trap(-20LL, 6LL) != -2LL) return 4;
        if (sn_shl_u64_trap(1ULL, 5ULL) != 32ULL) return 5;
        if (sn_shr_u64_trap(32ULL, 5ULL) != 1ULL) return 6;
        if (sn_div_f64_ok(9.0, 2.0) != 4.5) return 7;
        if (sn_div_no_trap(20ULL, 4ULL) != 5ULL) return 8;
        if (sn_div_no_trap(20ULL, 0ULL) != 0ULL) return 9;
        return 0;
    }
    if (mode == 1) return (int)sn_div_u64_trap(10ULL, 0ULL);
    if (mode == 2) return (int)sn_rem_u64_trap(10ULL, 0ULL);
    if (mode == 3) return (int)sn_div_i64_trap(10LL, 0LL);
    if (mode == 4) return (int)sn_div_i64_trap(imin, -1LL);
    if (mode == 5) return (int)sn_rem_i64_trap(10LL, 0LL);
    if (mode == 6) return (int)sn_rem_i64_trap(imin, -1LL);
    if (mode == 7) return (int)sn_shl_u64_trap(1ULL, 64ULL);
    if (mode == 8) return (int)sn_shr_u64_trap(1ULL, 64ULL);
    return 99;
}
"#,
        )
        .map_err(|e| e.to_string())?;
        compile_c11(
            &cc,
            is_msvc,
            &out_dir,
            &out_dir,
            &["sn_sem_01_traps_1.c", "sn_sem_01_traps_harness.c"],
            &trap_bin,
            true,
        )?;
        let ok_run = Command::new(&trap_bin)
            .arg("0")
            .output()
            .map_err(|e| format!("run sn_sem_01_traps mode 0: {e}"))?;
        assert!(
            ok_run.status.success(),
            "sn_sem_01_traps mode 0 failed ({:?}): {}",
            ok_run.status.code(),
            String::from_utf8_lossy(&ok_run.stderr)
        );
        for mode in 1..=8 {
            let trap_run = Command::new(&trap_bin)
                .arg(mode.to_string())
                .output()
                .map_err(|e| format!("run sn_sem_01_traps mode {mode}: {e}"))?;
            let stderr = String::from_utf8_lossy(&trap_run.stderr);
            assert!(
                !trap_run.status.success(),
                "expected SN-SEM-01 trap for mode {mode}, got exit 0"
            );
            assert!(
                !stderr.contains("runtime error:"),
                "UBSan runtime error on trap mode {mode}: {stderr}"
            );
        }
    }

    // Verify UB-free signed/unsigned wrap_* and all 18 explicit integer conversion builtins
    {
        let ib_sn = out_dir.join("int_builtins.sn");
        let ib_c1 = out_dir.join("int_builtins_1.c");
        let ib_c2 = out_dir.join("int_builtins_2.c");
        let ib_harness = out_dir.join("int_builtins_harness.c");
        let ib_bin = out_dir.join(if cfg!(windows) {
            "int_builtins_bin.exe"
        } else {
            "int_builtins_bin"
        });
        fs::write(
            &ib_sn,
            r#"
pub fn s_wadd(a: I64, b: I64) -> I64 ! {} {
    let z = wrap_add(a, b)
    z
}
pub fn s_wsub(a: I64, b: I64) -> I64 ! {} {
    wrap_sub(a, b)
}
pub fn s_wmul(a: I64, b: I64) -> I64 ! {} {
    wrap_mul(a, b)
}
pub fn u_wadd(a: U64, b: U64) -> U64 ! {} {
    wrap_add(a, b)
}
pub fn u_wsub(a: U64, b: U64) -> U64 ! {} {
    wrap_sub(a, b)
}
pub fn u_wmul(a: U64, b: U64) -> U64 ! {} {
    wrap_mul(a, b)
}
pub fn cw_u8_u(x: U64) -> U8 ! {} { as_u8_wrap(x) }
pub fn cw_u16_u(x: U64) -> U16 ! {} { as_u16_wrap(x) }
pub fn cw_u32_u(x: U64) -> U32 ! {} { as_u32_wrap(x) }
pub fn cw_u64_s(x: I64) -> U64 ! {} { as_u64_wrap(x) }
pub fn cw_i8_u(x: U64) -> I8 ! {} { as_i8_wrap(x) }
pub fn cw_i16_u(x: U64) -> I16 ! {} { as_i16_wrap(x) }
pub fn cw_i32_u(x: U64) -> I32 ! {} { as_i32_wrap(x) }
pub fn cw_i64_s(x: I64) -> I64 ! {} { as_i64_wrap(x) }
pub fn tu8_u(x: U64) -> Option<U8> ! {} { try_u8(x) }
pub fn tu16_u(x: U64) -> Option<U16> ! {} { try_u16(x) }
pub fn tu32_u(x: U64) -> Option<U32> ! {} { try_u32(x) }
pub fn tu64_u(x: U64) -> Option<U64> ! {} { try_u64(x) }
pub fn ti8_u(x: U64) -> Option<I8> ! {} { try_i8(x) }
pub fn ti16_u(x: U64) -> Option<I16> ! {} { try_i16(x) }
pub fn ti32_u(x: U64) -> Option<I32> ! {} { try_i32(x) }
pub fn ti64_u(x: U64) -> Option<I64> ! {} { try_i64(x) }
pub fn tu8_s(x: I64) -> Option<U8> ! {} { try_u8(x) }
pub fn tu16_s(x: I64) -> Option<U16> ! {} { try_u16(x) }
pub fn tu32_s(x: I64) -> Option<U32> ! {} { try_u32(x) }
pub fn tu64_s(x: I64) -> Option<U64> ! {} { try_u64(x) }
pub fn ti8_s(x: I64) -> Option<I8> ! {} { try_i8(x) }
pub fn ti16_s(x: I64) -> Option<I16> ! {} { try_i16(x) }
pub fn ti32_s(x: I64) -> Option<I32> ! {} { try_i32(x) }
pub fn ti64_s(x: I64) -> Option<I64> ! {} { try_i64(x) }
pub fn match_try(x: I64) -> U64 ! {} {
    let o = try_u8(x)
    match o {
        Some(v) => v,
        None => 999,
    }
}
pub fn f32_u(x: U64) -> F32 ! {} { as_f32(x) }
pub fn f32_s(x: I64) -> F32 ! {} { as_f32(x) }
pub fn f64_u(x: U64) -> F64 ! {} {
    let f = as_f64(x)
    f / as_f64(2)
}
pub fn f64_s(x: I64) -> F64 ! {} { as_f64(x) }
pub fn f32_let(x: I64) -> F32 ! {} {
    let f = as_f32(x)
    f
}
"#,
        )
        .map_err(|e| e.to_string())?;
        for out_c in [&ib_c1, &ib_c2] {
            let r = Command::new(&host_bin)
                .arg(&ib_sn)
                .arg(out_c)
                .output()
                .map_err(|e| format!("run host stage2 on int_builtins: {e}"))?;
            assert!(
                r.status.success(),
                "self-compile int_builtins failed ({:?}): {}",
                r.status.code(),
                String::from_utf8_lossy(&r.stderr)
            );
        }
        let b1 = fs::read(&ib_c1).map_err(|e| e.to_string())?;
        let b2 = fs::read(&ib_c2).map_err(|e| e.to_string())?;
        assert_eq!(
            srx_sn::sha256::sha256_hex(&b1),
            srx_sn::sha256::sha256_hex(&b2),
            "non-deterministic SHA-256 on int_builtins"
        );
        let c_text = String::from_utf8_lossy(&b1);
        let fn_sig = "double sn_f64_u(uint64_t sn_v_x) {";
        let start = c_text
            .find(fn_sig)
            .ok_or_else(|| format!("missing `{fn_sig}` in int_builtins_1.c:\n{c_text}"))?;
        let body = &c_text[start + fn_sig.len()..];
        let end = body
            .find("\n}")
            .ok_or_else(|| format!("unterminated `{fn_sig}` in int_builtins_1.c"))?;
        assert!(
            !body[..end].contains("srx_sn_div_"),
            "unexpected `srx_sn_div_` inside float `{fn_sig}`:\n{}",
            &body[..end]
        );
        fs::write(
            &ib_harness,
            r#"
#include <stdint.h>
typedef struct { uint8_t is_some; uint64_t val; } srx_opt_t;
int64_t sn_s_wadd(int64_t a, int64_t b);
int64_t sn_s_wsub(int64_t a, int64_t b);
int64_t sn_s_wmul(int64_t a, int64_t b);
uint64_t sn_u_wadd(uint64_t a, uint64_t b);
uint64_t sn_u_wsub(uint64_t a, uint64_t b);
uint64_t sn_u_wmul(uint64_t a, uint64_t b);
uint8_t sn_cw_u8_u(uint64_t x);
uint16_t sn_cw_u16_u(uint64_t x);
uint32_t sn_cw_u32_u(uint64_t x);
uint64_t sn_cw_u64_s(int64_t x);
int8_t sn_cw_i8_u(uint64_t x);
int16_t sn_cw_i16_u(uint64_t x);
int32_t sn_cw_i32_u(uint64_t x);
int64_t sn_cw_i64_s(int64_t x);
srx_opt_t sn_tu8_u(uint64_t x);
srx_opt_t sn_tu16_u(uint64_t x);
srx_opt_t sn_tu32_u(uint64_t x);
srx_opt_t sn_tu64_u(uint64_t x);
srx_opt_t sn_ti8_u(uint64_t x);
srx_opt_t sn_ti16_u(uint64_t x);
srx_opt_t sn_ti32_u(uint64_t x);
srx_opt_t sn_ti64_u(uint64_t x);
srx_opt_t sn_tu8_s(int64_t x);
srx_opt_t sn_tu16_s(int64_t x);
srx_opt_t sn_tu32_s(int64_t x);
srx_opt_t sn_tu64_s(int64_t x);
srx_opt_t sn_ti8_s(int64_t x);
srx_opt_t sn_ti16_s(int64_t x);
srx_opt_t sn_ti32_s(int64_t x);
srx_opt_t sn_ti64_s(int64_t x);
uint64_t sn_match_try(int64_t x);
float sn_f32_u(uint64_t x);
float sn_f32_s(int64_t x);
double sn_f64_u(uint64_t x);
double sn_f64_s(int64_t x);
float sn_f32_let(int64_t x);
int main(void) {
    int64_t imax = 9223372036854775807LL;
    int64_t imin = (-9223372036854775807LL - 1LL);
    uint64_t umax = 18446744073709551615ULL;
    if (sn_s_wadd(imax, 1LL) != imin) return 1;
    if (sn_s_wsub(imin, 1LL) != imax) return 2;
    if (sn_s_wmul(imin, 2LL) != 0LL) return 3;
    if (sn_u_wadd(umax, 1ULL) != 0ULL) return 4;
    if (sn_u_wsub(0ULL, 1ULL) != umax) return 5;
    if (sn_u_wmul(umax, 2ULL) != umax - 1ULL) return 6;
    if (sn_cw_u8_u(257ULL) != 1u) return 7;
    if (sn_cw_u16_u(70000ULL) != 4464u) return 8;
    if (sn_cw_u32_u(4294967297ULL) != 1u) return 9;
    if (sn_cw_u64_s(-1LL) != umax) return 10;
    if (sn_cw_i8_u(128ULL) != -128) return 11;
    if (sn_cw_i8_u(255ULL) != -1) return 12;
    if (sn_cw_i16_u(32768ULL) != -32768) return 13;
    if (sn_cw_i32_u(2147483648ULL) != -2147483647 - 1) return 14;
    if (sn_cw_i64_s(imin) != imin) return 15;
    if (!sn_tu8_u(255ULL).is_some || sn_tu8_u(255ULL).val != 255ULL) return 16;
    if (sn_tu8_u(256ULL).is_some) return 17;
    if (!sn_tu16_u(65535ULL).is_some || sn_tu16_u(65536ULL).is_some) return 18;
    if (!sn_tu32_u(4294967295ULL).is_some || sn_tu32_u(4294967296ULL).is_some) return 19;
    if (!sn_tu64_u(umax).is_some || sn_tu64_u(umax).val != umax) return 20;
    if (!sn_ti8_u(127ULL).is_some || sn_ti8_u(128ULL).is_some) return 21;
    if (!sn_ti16_u(32767ULL).is_some || sn_ti16_u(32768ULL).is_some) return 22;
    if (!sn_ti32_u(2147483647ULL).is_some || sn_ti32_u(2147483648ULL).is_some) return 23;
    if (!sn_ti64_u((uint64_t)imax).is_some || sn_ti64_u((uint64_t)imax + 1ULL).is_some) return 24;
    if (sn_tu8_s(-1LL).is_some || !sn_tu8_s(0LL).is_some || sn_tu8_s(256LL).is_some) return 25;
    if (sn_tu16_s(-1LL).is_some || !sn_tu16_s(65535LL).is_some) return 26;
    if (sn_tu32_s(-1LL).is_some || !sn_tu32_s(4294967295LL).is_some) return 27;
    if (sn_tu64_s(imin).is_some || !sn_tu64_s(imax).is_some) return 28;
    if (sn_ti8_s(-129LL).is_some || !sn_ti8_s(-128LL).is_some || (int64_t)sn_ti8_s(-128LL).val != -128LL || sn_ti8_s(128LL).is_some) return 29;
    if (sn_ti16_s(-32769LL).is_some || !sn_ti16_s(-32768LL).is_some) return 30;
    if (sn_ti32_s(-2147483649LL).is_some || !sn_ti32_s(-2147483648LL).is_some) return 31;
    if (!sn_ti64_s(imin).is_some || (int64_t)sn_ti64_s(imin).val != imin) return 32;
    if (sn_match_try(42LL) != 42ULL || sn_match_try(-1LL) != 999ULL) return 33;
    if (sn_f32_u(7ULL) != 7.0f || sn_f32_s(-3LL) != -3.0f) return 34;
    if (sn_f64_u(9ULL) != 4.5 || sn_f64_s(-5LL) != -5.0) return 35;
    if (sn_f32_let(-8LL) != -8.0f) return 36;
    return 0;
}
"#,
        )
        .map_err(|e| e.to_string())?;
        compile_c11(
            &cc,
            is_msvc,
            &out_dir,
            &out_dir,
            &["int_builtins_1.c", "int_builtins_harness.c"],
            &ib_bin,
            true,
        )?;
        let ib_run = Command::new(&ib_bin)
            .output()
            .map_err(|e| format!("run int_builtins_bin: {e}"))?;
        assert!(
            ib_run.status.success(),
            "int_builtins_bin failed ({:?}): {}",
            ib_run.status.code(),
            String::from_utf8_lossy(&ib_run.stderr)
        );
        // Synthetic negative checks: float condition (rc=49) and bad arity (rc=23)
        for (lbl, src, expected_rc) in [
            (
                "neg_float_cond",
                "pub fn bad(x: U64) -> U64 ! {} { if as_f64(x) { 1 } else { 0 } }\n",
                49u32,
            ),
            (
                "neg_arity",
                "pub fn bad(x: U64) -> U8 ! {} { as_u8_wrap(x, 1) }\n",
                23u32,
            ),
        ] {
            let neg_sn = out_dir.join(format!("{lbl}.sn"));
            let neg_c = out_dir.join(format!("{lbl}.c"));
            fs::write(&neg_sn, src).map_err(|e| e.to_string())?;
            let r = Command::new(&host_bin)
                .arg(&neg_sn)
                .arg(&neg_c)
                .output()
                .map_err(|e| format!("run host stage2 on {lbl}: {e}"))?;
            let stderr = String::from_utf8_lossy(&r.stderr);
            let needle = format!("rc={expected_rc} ovf=0");
            assert!(
                !r.status.success() && stderr.contains(&needle),
                "expected `{needle}` for {lbl}, got status={:?} stderr={stderr}",
                r.status.code()
            );
        }
    }

    // Verify srx_sn_* helper prefixing, arithmetic signed >> (srx_sn_sar_i64), and platform_trap reservation
    {
        let sar_sn = out_dir.join("srx_helpers_and_sar.sn");
        let sar_c1 = out_dir.join("srx_helpers_and_sar_1.c");
        let sar_c2 = out_dir.join("srx_helpers_and_sar_2.c");
        let sar_harness = out_dir.join("srx_helpers_and_sar_harness.c");
        let sar_bin = out_dir.join(if cfg!(windows) {
            "srx_helpers_and_sar_bin.exe"
        } else {
            "srx_helpers_and_sar_bin"
        });
        fs::write(
            &sar_sn,
            r#"
pub fn div_u64(a: U64, b: U64) -> U64 ! {} { a / b }
pub fn rem_u64(a: U64, b: U64) -> U64 ! {} { a % b }
pub fn shl_u64(a: U64, b: U64) -> U64 ! {} { a << b }
pub fn shr_u64(a: U64, b: U64) -> U64 ! {} { a >> b }
pub fn sar_i64(a: I64, b: U64) -> I64 ! {} { a >> b }
pub fn sar_lit(a: I64) -> I64 ! {} { a >> 1 }
pub fn sar_neg_cnt(a: I64) -> I64 ! {} { a >> -1 }
@no_trap
pub fn sar_no_trap(a: I64) -> I64 ! {} { a >> 1 }
pub fn wrap_s(a: I64, b: I64) -> I64 ! {} { wrap_add(a, b) }
pub fn try_u(x: U64) -> Option<U8> ! {} { try_u8(x) }
pub fn platform_traps() -> U32 ! {} { 1 }
"#,
        )
        .map_err(|e| e.to_string())?;
        for out_c in [&sar_c1, &sar_c2] {
            let r = Command::new(&host_bin)
                .arg(&sar_sn)
                .arg(out_c)
                .output()
                .map_err(|e| format!("run host stage2 on srx_helpers_and_sar: {e}"))?;
            assert!(
                r.status.success(),
                "self-compile srx_helpers_and_sar failed ({:?}): {}",
                r.status.code(),
                String::from_utf8_lossy(&r.stderr)
            );
        }
        let b1 = fs::read(&sar_c1).map_err(|e| e.to_string())?;
        let b2 = fs::read(&sar_c2).map_err(|e| e.to_string())?;
        assert_eq!(
            srx_sn::sha256::sha256_hex(&b1),
            srx_sn::sha256::sha256_hex(&b2),
            "non-deterministic SHA-256 on srx_helpers_and_sar"
        );
        fs::write(
            &sar_harness,
            r#"
#include <stdint.h>
#include <stdlib.h>
typedef struct { uint8_t is_some; uint64_t val; } srx_opt_t;
uint64_t sn_div_u64(uint64_t a, uint64_t b);
uint64_t sn_rem_u64(uint64_t a, uint64_t b);
uint64_t sn_shl_u64(uint64_t a, uint64_t b);
uint64_t sn_shr_u64(uint64_t a, uint64_t b);
int64_t sn_sar_i64(int64_t a, uint64_t b);
int64_t sn_sar_lit(int64_t a);
int64_t sn_sar_neg_cnt(int64_t a);
int64_t sn_sar_no_trap(int64_t a);
int64_t sn_wrap_s(int64_t a, int64_t b);
srx_opt_t sn_try_u(uint64_t x);
uint32_t sn_platform_traps(void);
int main(int argc, char **argv) {
    int mode = (argc > 1) ? atoi(argv[1]) : 0;
    int64_t imin = (-9223372036854775807LL - 1LL);
    int64_t imax = 9223372036854775807LL;
    if (mode == 0) {
        if (sn_div_u64(20ULL, 4ULL) != 5ULL) return 1;
        if (sn_rem_u64(20ULL, 6ULL) != 2ULL) return 2;
        if (sn_shl_u64(1ULL, 5ULL) != 32ULL) return 3;
        if (sn_shr_u64(32ULL, 5ULL) != 1ULL) return 4;
        if (sn_sar_i64(-8LL, 1ULL) != -4LL) return 5;
        if (sn_sar_i64(-1LL, 1ULL) != -1LL) return 6;
        if (sn_sar_i64(imin, 1ULL) != -4611686018427387904LL) return 7;
        if (sn_sar_i64(imin, 63ULL) != -1LL) return 8;
        if (sn_sar_i64(16LL, 2ULL) != 4LL) return 9;
        if (sn_sar_i64(-5LL, 0ULL) != -5LL) return 10;
        if (sn_sar_lit(-8LL) != -4LL) return 11;
        if (sn_sar_no_trap(-8LL) != -4LL) return 12;
        if (sn_wrap_s(imax, 1LL) != imin) return 13;
        if (!sn_try_u(255ULL).is_some || sn_try_u(256ULL).is_some) return 14;
        if (sn_platform_traps() != 1u) return 15;
        return 0;
    }
    if (mode == 1) return (int)sn_sar_i64(-8LL, 64ULL);
    if (mode == 2) return (int)sn_sar_neg_cnt(-8LL);
    return 99;
}
"#,
        )
        .map_err(|e| e.to_string())?;
        compile_c11(
            &cc,
            is_msvc,
            &out_dir,
            &out_dir,
            &["srx_helpers_and_sar_1.c", "srx_helpers_and_sar_harness.c"],
            &sar_bin,
            true,
        )?;
        let ok_run = Command::new(&sar_bin)
            .arg("0")
            .output()
            .map_err(|e| format!("run srx_helpers_and_sar mode 0: {e}"))?;
        assert!(
            ok_run.status.success(),
            "srx_helpers_and_sar mode 0 failed ({:?}): {}",
            ok_run.status.code(),
            String::from_utf8_lossy(&ok_run.stderr)
        );
        for mode in 1..=2 {
            let trap_run = Command::new(&sar_bin)
                .arg(mode.to_string())
                .output()
                .map_err(|e| format!("run srx_helpers_and_sar mode {mode}: {e}"))?;
            let stderr = String::from_utf8_lossy(&trap_run.stderr);
            assert!(
                !trap_run.status.success(),
                "expected signed >> trap for mode {mode}, got exit 0"
            );
            assert!(
                !stderr.contains("runtime error:"),
                "UBSan runtime error on signed >> trap mode {mode}: {stderr}"
            );
        }
        for (lbl, src) in [
            (
                "neg_platform_trap_pub",
                "pub fn platform_trap(x: U32) -> U32 ! {} { x }\n",
            ),
            (
                "neg_platform_trap_priv",
                "fn platform_trap() -> U32 ! {} { 1 }\n",
            ),
        ] {
            let neg_sn = out_dir.join(format!("{lbl}.sn"));
            let neg_c = out_dir.join(format!("{lbl}.c"));
            fs::write(&neg_sn, src).map_err(|e| e.to_string())?;
            let r = Command::new(&host_bin)
                .arg(&neg_sn)
                .arg(&neg_c)
                .output()
                .map_err(|e| format!("run host stage2 on {lbl}: {e}"))?;
            let stderr = String::from_utf8_lossy(&r.stderr);
            assert!(
                !r.status.success() && stderr.contains("rc=51 ovf=0"),
                "expected `rc=51 ovf=0` for {lbl}, got status={:?} stderr={stderr}",
                r.status.code()
            );
        }
    }

    // Verify trapping integer +, -, *, compound +=/-=/*=, non-literal unary -, @no_trap/float elision, and I64_MIN literal
    {
        let ta_sn = out_dir.join("trap_arith.sn");
        let ta_c1 = out_dir.join("trap_arith_1.c");
        let ta_c2 = out_dir.join("trap_arith_2.c");
        let ta_harness = out_dir.join("trap_arith_harness.c");
        let ta_bin = out_dir.join(if cfg!(windows) {
            "trap_arith_bin.exe"
        } else {
            "trap_arith_bin"
        });
        fs::write(
            &ta_sn,
            r#"
pub fn uadd(a: U64, b: U64) -> U64 ! {} { a + b }
pub fn usub(a: U64, b: U64) -> U64 ! {} { a - b }
pub fn umul(a: U64, b: U64) -> U64 ! {} { a * b }
pub fn uadd_assign(a: U64, b: U64) -> U64 ! {} {
    let x: U64 = a
    x += b
    x
}
pub fn usub_assign(a: U64, b: U64) -> U64 ! {} {
    let x: U64 = a
    x -= b
    x
}
pub fn umul_assign(a: U64, b: U64) -> U64 ! {} {
    let x: U64 = a
    x *= b
    x
}
pub fn iadd(a: I64, b: I64) -> I64 ! {} { a + b }
pub fn isub(a: I64, b: I64) -> I64 ! {} { a - b }
pub fn imul(a: I64, b: I64) -> I64 ! {} { a * b }
pub fn ineg(a: I64) -> I64 ! {} { -a }
pub fn imin_lit() -> I64 ! {} { -9223372036854775808 }
@no_trap
pub fn nt_u(a: U64, b: U64) -> U64 ! {} { a + b - b * 1 }
@no_trap
pub fn nt_neg(a: I64) -> I64 ! {} { -a }
pub fn flt_ops(a: F64, b: F64) -> F64 ! {} { -a + b * as_f64(2) - as_f64(1) }
pub fn flt_neg(x: F64) -> F64 ! {} { -x }
"#,
        )
        .map_err(|e| e.to_string())?;
        for out_c in [&ta_c1, &ta_c2] {
            let r = Command::new(&host_bin)
                .arg(&ta_sn)
                .arg(out_c)
                .output()
                .map_err(|e| format!("run host stage2 on trap_arith: {e}"))?;
            assert!(
                r.status.success(),
                "self-compile trap_arith failed ({:?}): {}",
                r.status.code(),
                String::from_utf8_lossy(&r.stderr)
            );
        }
        let b1 = fs::read(&ta_c1).map_err(|e| e.to_string())?;
        let b2 = fs::read(&ta_c2).map_err(|e| e.to_string())?;
        assert_eq!(
            srx_sn::sha256::sha256_hex(&b1),
            srx_sn::sha256::sha256_hex(&b2),
            "non-deterministic SHA-256 on trap_arith"
        );
        let c_text = String::from_utf8_lossy(&b1);
        assert!(
            c_text.contains("#include <stdlib.h>"),
            "missing <stdlib.h> in trap_arith C11:\n{c_text}"
        );
        for helper in [
            "srx_sn_tadd_u64",
            "srx_sn_tsub_u64",
            "srx_sn_tmul_u64",
            "srx_sn_tadd_i64",
            "srx_sn_tsub_i64",
            "srx_sn_tmul_i64",
            "srx_sn_tneg_i64",
        ] {
            assert!(
                c_text.contains(helper),
                "missing helper {helper} in trap_arith C11:\n{c_text}"
            );
        }
        for (fn_sig, banned) in [
            ("uint64_t sn_nt_u(", "srx_sn_t"),
            ("int64_t sn_nt_neg(", "srx_sn_t"),
            ("int64_t sn_imin_lit(", "srx_sn_tneg_i64"),
            ("double sn_flt_ops(", "srx_sn_t"),
            ("double sn_flt_neg(", "srx_sn_t"),
            ("double sn_flt_neg(", "(int64_t)"),
        ] {
            let start = c_text
                .find(fn_sig)
                .and_then(|p| c_text[p..].find('{').map(|q| p + q))
                .ok_or_else(|| format!("missing body for {fn_sig} in trap_arith C11"))?;
            let end = c_text[start..]
                .find('}')
                .map(|q| start + q)
                .ok_or_else(|| format!("unclosed body for {fn_sig} in trap_arith C11"))?;
            let body = &c_text[start..=end];
            assert!(
                !body.contains(banned),
                "unexpected `{banned}` in {fn_sig} body: {body}"
            );
        }
        fs::write(
            &ta_harness,
            r#"
#include <stdint.h>
#include <stdlib.h>
uint64_t sn_uadd(uint64_t a, uint64_t b);
uint64_t sn_usub(uint64_t a, uint64_t b);
uint64_t sn_umul(uint64_t a, uint64_t b);
uint64_t sn_uadd_assign(uint64_t a, uint64_t b);
uint64_t sn_usub_assign(uint64_t a, uint64_t b);
uint64_t sn_umul_assign(uint64_t a, uint64_t b);
int64_t sn_iadd(int64_t a, int64_t b);
int64_t sn_isub(int64_t a, int64_t b);
int64_t sn_imul(int64_t a, int64_t b);
int64_t sn_ineg(int64_t a);
int64_t sn_imin_lit(void);
uint64_t sn_nt_u(uint64_t a, uint64_t b);
int64_t sn_nt_neg(int64_t a);
double sn_flt_ops(double a, double b);
double sn_flt_neg(double x);
int main(int argc, char **argv) {
    int mode = (argc > 1) ? atoi(argv[1]) : 0;
    uint64_t umax = UINT64_MAX;
    int64_t imin = (-9223372036854775807LL - 1LL);
    int64_t imax = 9223372036854775807LL;
    if (mode == 0) {
        if (sn_uadd(umax - 1ULL, 1ULL) != umax) return 1;
        if (sn_usub(umax, umax) != 0ULL) return 2;
        if (sn_umul(0ULL, umax) != 0ULL) return 3;
        if (sn_uadd_assign(20ULL, 22ULL) != 42ULL) return 4;
        if (sn_usub_assign(50ULL, 8ULL) != 42ULL) return 5;
        if (sn_umul_assign(6ULL, 7ULL) != 42ULL) return 6;
        if (sn_iadd(imin, 1LL) != imin + 1LL) return 7;
        if (sn_iadd(imin, imax) != -1LL) return 8;
        if (sn_iadd(imax, imin) != -1LL) return 9;
        if (sn_isub(imax, imax) != 0LL) return 10;
        if (sn_imul(imin, 0LL) != 0LL) return 11;
        if (sn_imul(imin, 1LL) != imin) return 12;
        if (sn_imul(-3LL, -3074457345618258602LL) != 9223372036854775806LL) return 13;
        if (sn_ineg(-42LL) != 42LL) return 14;
        if (sn_ineg(imax) != imin + 1LL) return 15;
        if (sn_imin_lit() != imin) return 16;
        if (sn_nt_u(10ULL, 3ULL) != 10ULL) return 17;
        if (sn_nt_neg(7LL) != -7LL) return 18;
        if (sn_flt_neg(3.0) != -3.0) return 19;
        if (sn_flt_ops(3.0, 5.0) != 6.0) return 20;
        return 0;
    }
    if (mode == 1) return (int)sn_uadd(umax, 1ULL);
    if (mode == 2) return (int)sn_usub(0ULL, 1ULL);
    if (mode == 3) return (int)sn_umul(umax, 2ULL);
    if (mode == 4) return (int)sn_iadd(imax, 1LL);
    if (mode == 5) return (int)sn_iadd(imin, -1LL);
    if (mode == 6) return (int)sn_isub(imin, 1LL);
    if (mode == 7) return (int)sn_isub(0LL, imin);
    if (mode == 8) return (int)sn_imul(imin, -1LL);
    if (mode == 9) return (int)sn_ineg(imin);
    if (mode == 10) return (int)sn_uadd_assign(umax, 1ULL);
    return 99;
}
"#,
        )
        .map_err(|e| e.to_string())?;
        compile_c11(
            &cc,
            is_msvc,
            &out_dir,
            &out_dir,
            &["trap_arith_1.c", "trap_arith_harness.c"],
            &ta_bin,
            true,
        )?;
        let ok_run = Command::new(&ta_bin)
            .arg("0")
            .output()
            .map_err(|e| format!("run trap_arith mode 0: {e}"))?;
        let ok_err = String::from_utf8_lossy(&ok_run.stderr);
        assert!(
            ok_run.status.success() && !ok_err.contains("runtime error:"),
            "trap_arith mode 0 failed ({:?}): {ok_err}",
            ok_run.status.code()
        );
        for mode in 1..=10 {
            let trap_run = Command::new(&ta_bin)
                .arg(mode.to_string())
                .output()
                .map_err(|e| format!("run trap_arith mode {mode}: {e}"))?;
            let stderr = String::from_utf8_lossy(&trap_run.stderr);
            assert!(
                !trap_run.status.success(),
                "expected trapping arithmetic abort for mode {mode}, got exit 0"
            );
            assert!(
                !stderr.contains("runtime error:"),
                "UBSan runtime error on trapping arithmetic mode {mode}: {stderr}"
            );
        }
    }

    // Verify UB-free signed << (srx_sn_shl_i64), signed-count unsigned shifts, and checked fixed-array indexing (srx_sn_idx_chk)
    {
        let si_sn = out_dir.join("shl_and_idx_chk.sn");
        let si_c1 = out_dir.join("shl_and_idx_chk_1.c");
        let si_c2 = out_dir.join("shl_and_idx_chk_2.c");
        let si_harness = out_dir.join("shl_and_idx_chk_harness.c");
        let si_bin = out_dir.join(if cfg!(windows) {
            "shl_and_idx_chk_bin.exe"
        } else {
            "shl_and_idx_chk_bin"
        });
        fs::write(
            &si_sn,
            r#"
pub struct Box4 {
    data: [U64; 4],
}
pub fn shl_i64(a: I64, b: U64) -> I64 ! {} { a << b }
pub fn shl_lit(a: I64) -> I64 ! {} { a << 1 }
pub fn shl_neg_cnt(a: I64) -> I64 ! {} { a << -1 }
@no_trap
pub fn shl_no_trap(a: I64) -> I64 ! {} { a << 1 }
pub fn ushl_s(a: U64, b: I64) -> U64 ! {} { a << b }
pub fn ushr_s(a: U64, b: I64) -> U64 ! {} { a >> b }
pub fn arr_read(i: U64) -> U64 ! {} {
    let a: [U64; 4] = [10, 20, 30, 40]
    a[i]
}
pub fn arr_read_neg(i: I64) -> U64 ! {} {
    let a: [U64; 4] = [10, 20, 30, 40]
    a[i]
}
pub fn arr_write(i: U64, v: U64) -> U64 ! {} {
    let a: [U64; 4] = [10, 20, 30, 40]
    a[i] = v
    a[0]
}
pub fn arr_in_bounds_amp(i: U64) -> U64 ! {} {
    let a: [U64; 4] = [10, 20, 30, 40]
    a[i & 3]
}
pub fn arr_in_bounds_mod(i: U64) -> U64 ! {} {
    let a: [U64; 4] = [10, 20, 30, 40]
    a[i % 4]
}
pub fn arr_in_bounds_lit() -> U64 ! {} {
    let a: [U64; 4] = [10, 20, 30, 40]
    a[2]
}
@no_trap
pub fn arr_no_trap(i: U64) -> U64 ! {} {
    let a: [U64; 4] = [10, 20, 30, 40]
    a[i]
}
pub fn field_read(b: &Box4, i: U64) -> U64 ! {} { b.data[i] }
pub fn field_write(b: &mut Box4, i: U64, v: U64) -> U64 ! {} {
    b.data[i] = v
    b.data[0]
}
"#,
        )
        .map_err(|e| e.to_string())?;
        for out_c in [&si_c1, &si_c2] {
            let r = Command::new(&host_bin)
                .arg(&si_sn)
                .arg(out_c)
                .output()
                .map_err(|e| format!("run host stage2 on shl_and_idx_chk: {e}"))?;
            assert!(
                r.status.success(),
                "self-compile shl_and_idx_chk failed ({:?}): {}",
                r.status.code(),
                String::from_utf8_lossy(&r.stderr)
            );
        }
        let b1 = fs::read(&si_c1).map_err(|e| e.to_string())?;
        let b2 = fs::read(&si_c2).map_err(|e| e.to_string())?;
        assert_eq!(
            srx_sn::sha256::sha256_hex(&b1),
            srx_sn::sha256::sha256_hex(&b2),
            "non-deterministic SHA-256 on shl_and_idx_chk"
        );
        let c_text = String::from_utf8_lossy(&b1);
        for required in [
            "#include <stdlib.h>",
            "srx_sn_wrap_s",
            "srx_sn_shl_i64",
            "srx_sn_shl_u64",
            "srx_sn_shr_u64",
            "srx_sn_idx_chk",
        ] {
            assert!(
                c_text.contains(required),
                "missing `{required}` in shl_and_idx_chk C11:\n{c_text}"
            );
        }
        let extract_body = |fn_sig: &str| -> Result<String, String> {
            let start = c_text
                .rfind(fn_sig)
                .and_then(|p| c_text[p..].find('{').map(|q| p + q))
                .ok_or_else(|| format!("missing body for {fn_sig} in shl_and_idx_chk C11"))?;
            let mut depth = 0usize;
            for (off, ch) in c_text[start..].char_indices() {
                if ch == '{' {
                    depth += 1;
                } else if ch == '}' {
                    depth -= 1;
                    if depth == 0 {
                        return Ok(c_text[start..=start + off].to_owned());
                    }
                }
            }
            Err(format!("unclosed body for {fn_sig} in shl_and_idx_chk C11"))
        };
        let shl_nt_body = extract_body("int64_t sn_shl_no_trap(")?;
        assert!(
            shl_nt_body.contains("srx_sn_shl_i64("),
            "expected UB-free srx_sn_shl_i64 even inside @no_trap: {shl_nt_body}"
        );
        for fn_sig in [
            "uint64_t sn_arr_in_bounds_amp(",
            "uint64_t sn_arr_in_bounds_mod(",
            "uint64_t sn_arr_in_bounds_lit(",
            "uint64_t sn_arr_no_trap(",
        ] {
            let body = extract_body(fn_sig)?;
            assert!(
                !body.contains("srx_sn_idx_chk("),
                "expected srx_sn_idx_chk elision in {fn_sig}: {body}"
            );
        }
        fs::write(
            &si_harness,
            r#"
#include <stdint.h>
#include <stdlib.h>
typedef struct srx_Box4 { uint64_t sn_f_data[4]; } srx_Box4_t;
int64_t sn_shl_i64(int64_t a, uint64_t b);
int64_t sn_shl_lit(int64_t a);
int64_t sn_shl_neg_cnt(int64_t a);
int64_t sn_shl_no_trap(int64_t a);
uint64_t sn_ushl_s(uint64_t a, int64_t b);
uint64_t sn_ushr_s(uint64_t a, int64_t b);
uint64_t sn_arr_read(uint64_t i);
uint64_t sn_arr_read_neg(int64_t i);
uint64_t sn_arr_write(uint64_t i, uint64_t v);
uint64_t sn_arr_in_bounds_amp(uint64_t i);
uint64_t sn_arr_in_bounds_mod(uint64_t i);
uint64_t sn_arr_in_bounds_lit(void);
uint64_t sn_arr_no_trap(uint64_t i);
uint64_t sn_field_read(const srx_Box4_t *b, uint64_t i);
uint64_t sn_field_write(srx_Box4_t *b, uint64_t i, uint64_t v);
int main(int argc, char **argv) {
    int mode = (argc > 1) ? atoi(argv[1]) : 0;
    int64_t imin = (-9223372036854775807LL - 1LL);
    srx_Box4_t b = { .sn_f_data = { 100ULL, 200ULL, 300ULL, 400ULL } };
    if (mode == 0) {
        if (sn_shl_i64(-1LL, 1ULL) != -2LL) return 1;
        if (sn_shl_i64(1LL, 63ULL) != imin) return 2;
        if (sn_shl_i64(-1LL, 63ULL) != imin) return 3;
        if (sn_shl_i64(imin, 1ULL) != 0LL) return 4;
        if (sn_shl_i64(-5LL, 0ULL) != -5LL) return 5;
        if (sn_shl_lit(-1LL) != -2LL) return 6;
        if (sn_shl_no_trap(-1LL) != -2LL) return 7;
        if (sn_ushl_s(1ULL, 5LL) != 32ULL) return 8;
        if (sn_ushr_s(32ULL, 5LL) != 1ULL) return 9;
        if (sn_arr_read(2ULL) != 30ULL) return 10;
        if (sn_arr_write(0ULL, 77ULL) != 77ULL) return 11;
        if (sn_arr_in_bounds_amp(7ULL) != 40ULL) return 12;
        if (sn_arr_in_bounds_mod(5ULL) != 20ULL) return 13;
        if (sn_arr_in_bounds_lit() != 30ULL) return 14;
        if (sn_arr_no_trap(1ULL) != 20ULL) return 15;
        if (sn_field_read(&b, 3ULL) != 400ULL) return 16;
        if (sn_field_write(&b, 0ULL, 999ULL) != 999ULL) return 17;
        return 0;
    }
    if (mode == 1) return (int)sn_shl_i64(-1LL, 64ULL);
    if (mode == 2) return (int)sn_shl_neg_cnt(1LL);
    if (mode == 3) return (int)sn_ushl_s(1ULL, -1LL);
    if (mode == 4) return (int)sn_ushl_s(1ULL, 64LL);
    if (mode == 5) return (int)sn_ushr_s(1ULL, -1LL);
    if (mode == 6) return (int)sn_arr_read(4ULL);
    if (mode == 7) return (int)sn_arr_read_neg(-1LL);
    if (mode == 8) return (int)sn_arr_write(4ULL, 99ULL);
    if (mode == 9) return (int)sn_field_read(&b, 4ULL);
    if (mode == 10) return (int)sn_field_write(&b, 4ULL, 99ULL);
    return 99;
}
"#,
        )
        .map_err(|e| e.to_string())?;
        compile_c11(
            &cc,
            is_msvc,
            &out_dir,
            &out_dir,
            &["shl_and_idx_chk_1.c", "shl_and_idx_chk_harness.c"],
            &si_bin,
            true,
        )?;
        let ok_run = Command::new(&si_bin)
            .arg("0")
            .output()
            .map_err(|e| format!("run shl_and_idx_chk mode 0: {e}"))?;
        let ok_err = String::from_utf8_lossy(&ok_run.stderr);
        assert!(
            ok_run.status.success() && !ok_err.contains("runtime error:"),
            "shl_and_idx_chk mode 0 failed ({:?}): {ok_err}",
            ok_run.status.code()
        );
        for mode in 1..=10 {
            let trap_run = Command::new(&si_bin)
                .arg(mode.to_string())
                .output()
                .map_err(|e| format!("run shl_and_idx_chk mode {mode}: {e}"))?;
            let stderr = String::from_utf8_lossy(&trap_run.stderr);
            assert!(
                !trap_run.status.success(),
                "expected shift/bounds trap abort for mode {mode}, got exit 0"
            );
            assert!(
                !stderr.contains("runtime error:"),
                "UBSan runtime error on shift/bounds trap mode {mode}: {stderr}"
            );
        }
    }

    // Verify octal literals, strict radix/u64 overflow rejection, and C11 local/yield name-collision guards (#387)
    {
        let lc_sn = out_dir.join("lex_and_collide.sn");
        let lc_c1 = out_dir.join("lex_and_collide_1.c");
        let lc_c2 = out_dir.join("lex_and_collide_2.c");
        let lc_harness = out_dir.join("lex_and_collide_harness.c");
        let lc_bin = out_dir.join(if cfg!(windows) {
            "lex_and_collide_bin.exe"
        } else {
            "lex_and_collide_bin"
        });
        fs::write(
            &lc_sn,
            r#"
extern fn io_step() -> U64 ! {Io}
pub fn oct_zero() -> U64 ! {} { 0o0 }
pub fn oct_perm() -> U64 ! {} { 0o755 }
pub fn oct_sep() -> U64 ! {} { 0O12_34 }
pub fn oct_max() -> U64 ! {} { 0o1777777777777777777777 }
pub fn hex_max() -> U64 ! {} { 0xFFFF_FFFF_FFFF_FFFF }
pub fn dec_max() -> U64 ! {} { 18446744073709551615 }
pub fn t0(a: U64) -> U64 ! {} { a + 1 }
pub fn t1(a: U64) -> U64 ! {} { a + 2 }
pub fn v_x(a: U64) -> U64 ! {} { a + 3 }
pub fn v_x_0(a: U64) -> U64 ! {} { a + 4 }
pub fn frame(a: U64) -> U64 ! {} { a + 5 }
pub fn ret(a: U64) -> U64 ! {} { a + 6 }
pub fn done(a: U64) -> U64 ! {} { a + 7 }
pub fn call_all(x: U64) -> U64 ! {} {
    let a = (x + 1) * (x + 2)
    let y: U64 = a + 3
    t0(y) + t1(y) + v_x(y) + v_x_0(y)
}
pub fn call_yield(x: U64) -> U64 ! {Io} {
    let s = io_step()
    frame(x + s) + ret(x) + done(x) + v_x(x) + t0(x)
}
"#,
        )
        .map_err(|e| e.to_string())?;
        for out_c in [&lc_c1, &lc_c2] {
            let r = Command::new(&host_bin)
                .arg(&lc_sn)
                .arg(out_c)
                .output()
                .map_err(|e| format!("run host stage2 on lex_and_collide: {e}"))?;
            assert!(
                r.status.success(),
                "self-compile lex_and_collide failed ({:?}): {}",
                r.status.code(),
                String::from_utf8_lossy(&r.stderr)
            );
        }
        let b1 = fs::read(&lc_c1).map_err(|e| e.to_string())?;
        let b2 = fs::read(&lc_c2).map_err(|e| e.to_string())?;
        assert_eq!(
            srx_sn::sha256::sha256_hex(&b1),
            srx_sn::sha256::sha256_hex(&b2),
            "non-deterministic SHA-256 on lex_and_collide"
        );
        let c_text = String::from_utf8_lossy(&b1);
        for required in ["srx_sn_v_x", "srx_sn_frame", "srx_sn_done"] {
            assert!(
                c_text.contains(required),
                "missing collision-safe `{required}` in lex_and_collide C11:\n{c_text}"
            );
        }
        fs::write(
            &lc_harness,
            r#"
#include <stdint.h>
#include <stdlib.h>
uint64_t io_step(void) { return 10ULL; }
uint64_t sn_oct_zero(void);
uint64_t sn_oct_perm(void);
uint64_t sn_oct_sep(void);
uint64_t sn_oct_max(void);
uint64_t sn_hex_max(void);
uint64_t sn_dec_max(void);
uint64_t sn_call_all(uint64_t x);
uint64_t sn_call_yield(uint64_t x);
int main(void) {
    if (sn_oct_zero() != 0ULL) return 1;
    if (sn_oct_perm() != 493ULL) return 2;
    if (sn_oct_sep() != 668ULL) return 3;
    if (sn_oct_max() != UINT64_MAX) return 4;
    if (sn_hex_max() != UINT64_MAX) return 5;
    if (sn_dec_max() != UINT64_MAX) return 6;
    if (sn_call_all(5ULL) != 190ULL) return 7;
    if (sn_call_yield(5ULL) != 57ULL) return 8;
    return 0;
}
"#,
        )
        .map_err(|e| e.to_string())?;
        compile_c11(
            &cc,
            is_msvc,
            &out_dir,
            &out_dir,
            &["lex_and_collide_1.c", "lex_and_collide_harness.c"],
            &lc_bin,
            true,
        )?;
        let ok_run = Command::new(&lc_bin)
            .output()
            .map_err(|e| format!("run lex_and_collide: {e}"))?;
        let ok_err = String::from_utf8_lossy(&ok_run.stderr);
        assert!(
            ok_run.status.success() && !ok_err.contains("runtime error:"),
            "lex_and_collide runtime failed ({:?}): {ok_err}",
            ok_run.status.code()
        );
        for (lbl, src) in [
            ("neg_oct_empty", "pub fn f() -> U64 ! {} { 0o }\n"),
            ("neg_oct_digit", "pub fn f() -> U64 ! {} { 0o78 }\n"),
            ("neg_hex_trail", "pub fn f() -> U64 ! {} { 0x1g }\n"),
            ("neg_bin_trail", "pub fn f() -> U64 ! {} { 0b102 }\n"),
            (
                "neg_dec_ovf",
                "pub fn f() -> U64 ! {} { 18446744073709551616 }\n",
            ),
            (
                "neg_hex_ovf",
                "pub fn f() -> U64 ! {} { 0x10000000000000000 }\n",
            ),
            (
                "neg_oct_ovf",
                "pub fn f() -> U64 ! {} { 0o2000000000000000000000 }\n",
            ),
            (
                "neg_bin_ovf",
                "pub fn f() -> U64 ! {} { 0b10000000000000000000000000000000000000000000000000000000000000000 }\n",
            ),
        ] {
            let neg_sn = out_dir.join(format!("{lbl}.sn"));
            let neg_c = out_dir.join(format!("{lbl}.c"));
            fs::write(&neg_sn, src).map_err(|e| e.to_string())?;
            let r = Command::new(&host_bin)
                .arg(&neg_sn)
                .arg(&neg_c)
                .output()
                .map_err(|e| format!("run host stage2 on {lbl}: {e}"))?;
            let stderr = String::from_utf8_lossy(&r.stderr);
            assert!(
                !r.status.success() && stderr.contains("rc=1 ovf=0"),
                "expected `rc=1 ovf=0` for {lbl}, got status={:?} stderr={stderr}",
                r.status.code()
            );
        }
    }

    // Topological composite typedef ordering and enum/interface struct-field resolution.
    {
        let tc_sn = out_dir.join("topo_composites.sn");
        let tc_c1 = out_dir.join("topo_composites_1.c");
        let tc_c2 = out_dir.join("topo_composites_2.c");
        let tc_harness = out_dir.join("topo_composites_harness.c");
        let tc_bin = out_dir.join(if is_msvc {
            "topo_composites_bin.exe"
        } else {
            "topo_composites_bin"
        });
        fs::write(
            &tc_sn,
            r#"pub struct Holder {
    slot: Slot,
    slots: [Slot; 2],
    tail: U32,
}
pub struct Outer {
    inner: Inner,
    arr: [Inner; 2],
    tag: U32,
}
pub struct Inner {
    x: U32,
    y: U32,
    z: U32,
}
pub struct Cell {
    v: U32,
}
pub struct Pair {
    a: U32,
    b: U32,
}
pub interface Slot {
    fn get(self: &Self) -> U32 ! {}
    fn set(self: &mut Self, v: U32) -> Unit ! {}
}
impl Slot for Cell {
    fn get(self: &Cell) -> U32 ! {} {
        self.v
    }
    fn set(self: &mut Cell, v: U32) -> Unit ! {} {
        self.v = v
    }
}
impl Slot for Pair {
    fn get(self: &Pair) -> U32 ! {} {
        self.a + self.b
    }
    fn set(self: &mut Pair, v: U32) -> Unit ! {} {
        self.a = v
        self.b = 1
    }
}
enum OuterSlot {
    Hold(Slot),
    Nil,
}
enum OuterMsg {
    Wrap(PrivMsg),
    Empty,
}
struct Envelope {
    msg: PrivMsg,
    msgs: [PrivMsg; 2],
    tail: U32,
}
enum PrivMsg {
    Small(U32),
    Big(Inner),
}
pub struct Node {
    val: U32,
    next: Handle<Node>,
}
pub fn run_topo() -> U32 ! {} {
    let s0 = Slot::Cell(Cell { v: 10 })
    let s1 = Slot::Pair(Pair { a: 3, b: 4 })
    let h = Holder { slot: Slot::Cell(Cell { v: 10 }), slots: [Slot::Cell(Cell { v: 10 }), Slot::Pair(Pair { a: 3, b: 4 })], tail: 7 }
    h.slot.set(42)
    let g1: U32 = h.slot.get()
    h.slots[1].set(25)
    let gs: U32 = h.slots[1].get()
    let h2 = Holder { slot: s1, slots: [s1, s0], tail: 9 }
    let g2: U32 = h2.slot.get()
    let outer = Outer { inner: Inner { x: 1, y: 2, z: 3 }, arr: [Inner { x: 1, y: 2, z: 3 }, Inner { x: 4, y: 5, z: 6 }], tag: 11 }
    let idx: U32 = 1
    let el = outer.arr[1]
    let o_sum: U32 = outer.inner.x + outer.arr[1].z + outer.arr[idx].x + el.y + outer.tag
    let env = Envelope { msg: PrivMsg::Big(Inner { x: 1, y: 2, z: 3 }), msgs: [PrivMsg::Big(Inner { x: 1, y: 2, z: 3 }), PrivMsg::Small(19)], tail: 5 }
    let e_sum: U32 = match env.msg {
        PrivMsg::Small(v) => v,
        PrivMsg::Big(b) => b.x + b.y + b.z,
    }
    let em_sum: U32 = match env.msgs[1] {
        PrivMsg::Small(v) => v,
        PrivMsg::Big(b) => b.x + b.y + b.z,
    }
    let om = OuterMsg::Wrap(PrivMsg::Small(13))
    let m_sum: U32 = match om {
        OuterMsg::Wrap(pm) => match pm {
            PrivMsg::Small(v) => v,
            PrivMsg::Big(b) => b.x + b.y + b.z,
        },
        OuterMsg::Empty => 0,
    }
    let om2 = OuterMsg::Wrap(PrivMsg::Big(Inner { x: 1, y: 2, z: 3 }))
    let m_sum2: U32 = match om2 {
        OuterMsg::Wrap(pm) => match pm {
            PrivMsg::Small(v) => v,
            PrivMsg::Big(b) => b.x + b.y + b.z,
        },
        OuterMsg::Empty => 0,
    }
    let m_shad: U32 = match om {
        OuterMsg::Wrap(x) => match x {
            PrivMsg::Small(x) => x,
            PrivMsg::Big(x) => x.x + x.y,
        },
        OuterMsg::Empty => 0,
    }
    let pm_big = PrivMsg::Big(Inner { x: 1, y: 2, z: 3 })
    let m_out: U32 = match pm_big {
        PrivMsg::Small(v) => v,
        PrivMsg::Big(b) => match env.msg {
            PrivMsg::Small(v) => v + b.x,
            PrivMsg::Big(b2) => b.z + b2.y,
        },
    }
    let os = OuterSlot::Hold(Slot::Cell(Cell { v: 19 }))
    let os_v: U32 = match os {
        OuterSlot::Hold(s) => s.get(),
        OuterSlot::Nil => 0,
    }
    g1 + h.tail + gs + g2 + h2.tail + o_sum + e_sum + em_sum + env.tail + m_sum + m_sum2 + m_shad + m_out + os_v
}
"#,
        )
        .map_err(|e| e.to_string())?;
        for out_c in [&tc_c1, &tc_c2] {
            let r = Command::new(&host_bin)
                .arg(&tc_sn)
                .arg(out_c)
                .output()
                .map_err(|e| format!("run host stage2 on topo_composites: {e}"))?;
            assert!(
                r.status.success(),
                "self-compile topo_composites failed ({:?}): {}",
                r.status.code(),
                String::from_utf8_lossy(&r.stderr)
            );
        }
        let b1 = fs::read(&tc_c1).map_err(|e| e.to_string())?;
        let b2 = fs::read(&tc_c2).map_err(|e| e.to_string())?;
        assert_eq!(
            srx_sn::sha256::sha256_hex(&b1),
            srx_sn::sha256::sha256_hex(&b2),
            "non-deterministic SHA-256 on topo_composites"
        );
        let c_text = String::from_utf8_lossy(&b1);
        let pos = |pat: &str| -> usize {
            c_text
                .find(pat)
                .unwrap_or_else(|| panic!("missing `{pat}` in topo_composites C11:\n{c_text}"))
        };
        assert!(pos("} srx_Inner_t;") < pos("} srx_Outer_t;"));
        assert!(pos("} srx_Inner_t;") < pos("} srx_PrivMsg_t;"));
        assert!(pos("} srx_PrivMsg_t;") < pos("} srx_Envelope_t;"));
        assert!(pos("} srx_PrivMsg_t;") < pos("} srx_OuterMsg_t;"));
        assert!(pos("} srx_Cell_t;") < pos("} srx_Slot_t;"));
        assert!(pos("} srx_Pair_t;") < pos("} srx_Slot_t;"));
        assert!(pos("} srx_Slot_t;") < pos("} srx_Holder_t;"));
        assert!(pos("} srx_Slot_t;") < pos("} srx_OuterSlot_t;"));
        assert!(c_text.contains("} srx_Node_t;"));
        fs::write(
            &tc_harness,
            r#"
#include <stdint.h>
uint32_t sn_run_topo(void);
int main(void) {
    return sn_run_topo() == 204U ? 0 : 1;
}
"#,
        )
        .map_err(|e| e.to_string())?;
        compile_c11(
            &cc,
            is_msvc,
            &out_dir,
            &out_dir,
            &["topo_composites_1.c", "topo_composites_harness.c"],
            &tc_bin,
            true,
        )?;
        let ok_run = Command::new(&tc_bin)
            .output()
            .map_err(|e| format!("run topo_composites: {e}"))?;
        let ok_err = String::from_utf8_lossy(&ok_run.stderr);
        assert!(
            ok_run.status.success() && !ok_err.contains("runtime error:"),
            "topo_composites runtime failed ({:?}): {ok_err}",
            ok_run.status.code()
        );
        let neg_sn = out_dir.join("neg_arr_field_no_idx.sn");
        let neg_c = out_dir.join("neg_arr_field_no_idx.c");
        fs::write(
            &neg_sn,
            "struct Inner { x: U32 }\nstruct Outer { arr: [Inner; 2] }\npub fn bad() -> U32 ! {} { let i = Inner { x: 1 }\nlet o = Outer { arr: [i, i] }\no.arr.x }\n",
        )
        .map_err(|e| e.to_string())?;
        let neg_r = Command::new(&host_bin)
            .arg(&neg_sn)
            .arg(&neg_c)
            .output()
            .map_err(|e| format!("run host stage2 on neg_arr_field_no_idx: {e}"))?;
        let neg_err = String::from_utf8_lossy(&neg_r.stderr);
        assert!(
            !neg_r.status.success() && neg_err.contains("rc=28 ovf=0"),
            "expected `rc=28 ovf=0` for neg_arr_field_no_idx, got status={:?} stderr={neg_err}",
            neg_r.status.code()
        );
        let nm_sn = out_dir.join("neg_nested_match_non_exhaustive.sn");
        let nm_c = out_dir.join("neg_nested_match_non_exhaustive.c");
        fs::write(
            &nm_sn,
            "enum Inner { A(U32), B }\nenum Outer { Wrap(Inner), Empty }\npub fn bad() -> U32 ! {} { let o = Outer::Wrap(Inner::A(1))\nmatch o { Outer::Wrap(i) => match i { Inner::A(v) => v }, Outer::Empty => 0 } }\n",
        )
        .map_err(|e| e.to_string())?;
        let nm_r = Command::new(&host_bin)
            .arg(&nm_sn)
            .arg(&nm_c)
            .output()
            .map_err(|e| format!("run host stage2 on neg_nested_match_non_exhaustive: {e}"))?;
        let nm_err = String::from_utf8_lossy(&nm_r.stderr);
        assert!(
            !nm_r.status.success() && nm_err.contains("rc=31 ovf=0"),
            "expected `rc=31 ovf=0` for neg_nested_match_non_exhaustive, got status={:?} stderr={nm_err}",
            nm_r.status.code()
        );
        let n4_sn = out_dir.join("nested4_struct_lit.sn");
        let n4_c = out_dir.join("nested4_struct_lit.c");
        let n4_harness = out_dir.join("nested4_struct_lit_harness.c");
        let n4_bin = out_dir.join(if is_msvc {
            "nested4_struct_lit_bin.exe"
        } else {
            "nested4_struct_lit_bin"
        });
        fs::write(
            &n4_sn,
            "struct D { v: U32, }\nstruct C { d: D, }\nstruct B { c: C, }\nstruct A { b: B, }\npub fn nested4() -> U32 ! {} { let a = A { b: B { c: C { d: D { v: 42 } } } }\na.b.c.d.v }\n",
        )
        .map_err(|e| e.to_string())?;
        let n4_r = Command::new(&host_bin)
            .arg(&n4_sn)
            .arg(&n4_c)
            .output()
            .map_err(|e| format!("run host stage2 on nested4_struct_lit: {e}"))?;
        assert!(
            n4_r.status.success(),
            "self-compile nested4_struct_lit failed ({:?}): {}",
            n4_r.status.code(),
            String::from_utf8_lossy(&n4_r.stderr)
        );
        fs::write(
            &n4_harness,
            "#include <stdint.h>\nuint32_t sn_nested4(void);\nint main(void) { return sn_nested4() == 42U ? 0 : 1; }\n",
        )
        .map_err(|e| e.to_string())?;
        compile_c11(
            &cc,
            is_msvc,
            &out_dir,
            &out_dir,
            &["nested4_struct_lit.c", "nested4_struct_lit_harness.c"],
            &n4_bin,
            true,
        )?;
        let n4_run = Command::new(&n4_bin)
            .output()
            .map_err(|e| format!("run nested4_struct_lit: {e}"))?;
        assert!(
            n4_run.status.success(),
            "nested4_struct_lit runtime failed ({:?}): {}",
            n4_run.status.code(),
            String::from_utf8_lossy(&n4_run.stderr)
        );
        let nm4_sn = out_dir.join("nested4_match.sn");
        let nm4_c = out_dir.join("nested4_match.c");
        let nm4_harness = out_dir.join("nested4_match_harness.c");
        let nm4_bin = out_dir.join(if is_msvc {
            "nested4_match_bin.exe"
        } else {
            "nested4_match_bin"
        });
        fs::write(
            &nm4_sn,
            r#"struct Leaf {
    z: U32,
}
enum L4 {
    E4,
    V4(U32),
}
enum L3 {
    E3,
    V3(L4),
}
enum L2 {
    E2,
    V2(L3),
}
enum L1 {
    E1,
    V1(L2),
}
enum Box3 {
    Wrap(Leaf),
    Nil,
}
pub fn nested4_match(flag: Bool) -> U32 ! {} {
    let a = L1::V1(L2::V2(L3::V3(L4::V4(30))))
    let d4: U32 = match a {
        L1::E1 => 0,
        L1::V1(b) => match b {
            L2::E2 => 0,
            L2::V2(c) => match c {
                L3::E3 => 0,
                L3::V3(d) => match d {
                    L4::E4 => 0,
                    L4::V4(v) => v,
                },
            },
        },
    }
    let bx = Box3::Wrap(Leaf { z: 7 })
    let d3: U32 = match bx {
        Box3::Nil => 0,
        Box3::Wrap(lf) => match flag {
            false => 0,
            true => match a {
                L1::E1 => 0,
                L1::V1(b) => match b {
                    L2::E2 => 0,
                    L2::V2(c) => lf.z + 5,
                },
            },
        },
    }
    let sc: U32 = match (match flag {
        true => 1,
        false => 2,
    }) {
        1 => 11,
        _ => 22,
    }
    d4 + d3 + sc
}
"#,
        )
        .map_err(|e| e.to_string())?;
        let nm4_r = Command::new(&host_bin)
            .arg(&nm4_sn)
            .arg(&nm4_c)
            .output()
            .map_err(|e| format!("run host stage2 on nested4_match: {e}"))?;
        assert!(
            nm4_r.status.success(),
            "self-compile nested4_match failed ({:?}): {}",
            nm4_r.status.code(),
            String::from_utf8_lossy(&nm4_r.stderr)
        );
        fs::write(
            &nm4_harness,
            r#"
#include <stdbool.h>
#include <stdint.h>
uint32_t sn_nested4_match(bool flag);
int main(void) {
    return (sn_nested4_match(true) == 53U && sn_nested4_match(false) == 52U) ? 0 : 1;
}
"#,
        )
        .map_err(|e| e.to_string())?;
        compile_c11(
            &cc,
            is_msvc,
            &out_dir,
            &out_dir,
            &["nested4_match.c", "nested4_match_harness.c"],
            &nm4_bin,
            true,
        )?;
        let nm4_run = Command::new(&nm4_bin)
            .output()
            .map_err(|e| format!("run nested4_match: {e}"))?;
        let nm4_err = String::from_utf8_lossy(&nm4_run.stderr);
        assert!(
            nm4_run.status.success() && !nm4_err.contains("runtime error:"),
            "nested4_match runtime failed ({:?}): {nm4_err}",
            nm4_run.status.code()
        );
        let nm5_sn = out_dir.join("neg_nested5_match.sn");
        let nm5_c = out_dir.join("neg_nested5_match.c");
        fs::write(
            &nm5_sn,
            "pub fn bad(x: U32) -> U32 ! {} { match x { 0 => match x { 0 => match x { 0 => match x { 0 => match x { 0 => 1, _ => 0 }, _ => 0 }, _ => 0 }, _ => 0 }, _ => 0 } }\n",
        )
        .map_err(|e| e.to_string())?;
        let nm5_r = Command::new(&host_bin)
            .arg(&nm5_sn)
            .arg(&nm5_c)
            .output()
            .map_err(|e| format!("run host stage2 on neg_nested5_match: {e}"))?;
        let nm5_err = String::from_utf8_lossy(&nm5_r.stderr);
        assert!(
            !nm5_r.status.success() && nm5_err.contains("rc=11 ovf=0"),
            "expected `rc=11 ovf=0` for neg_nested5_match, got status={:?} stderr={nm5_err}",
            nm5_r.status.code()
        );
        let mrt_sn = out_dir.join("match_result_ty.sn");
        let mrt_c1 = out_dir.join("match_result_ty_1.c");
        let mrt_c2 = out_dir.join("match_result_ty_2.c");
        let mrt_harness = out_dir.join("match_result_ty_harness.c");
        let mrt_bin = out_dir.join(if is_msvc {
            "match_result_ty_bin.exe"
        } else {
            "match_result_ty_bin"
        });
        fs::write(
            &mrt_sn,
            r#"pub struct Inner {
    x: U32,
    y: U32,
    z: U32,
}
pub struct Outer {
    arr: [Inner; 2],
}
enum OuterBox {
    Hold(Outer),
    Empty,
}
enum PrivMsg {
    Small(U32),
    Big(Inner),
}
enum OuterMsg {
    Wrap(PrivMsg),
    Empty,
}
struct Envelope {
    msg: PrivMsg,
}
pub struct Cell {
    v: U32,
}
pub interface Slot {
    fn get(self: &Self) -> U32 ! {}
}
impl Slot for Cell {
    fn get(self: &Cell) -> U32 ! {} {
        self.v
    }
}
enum OuterSlot {
    Hold(Slot),
    Nil,
}
pub fn run_mrt(flag: Bool) -> U32 ! {} {
    let env = Envelope { msg: PrivMsg::Big(Inner { x: 1, y: 2, z: 3 }) }
    let inn = match env.msg {
        PrivMsg::Big(b) => b,
        PrivMsg::Small(_) => Inner { x: 9, y: 8, z: 7 },
    }
    let s1: U32 = inn.x + inn.y + inn.z
    let s2: U32 = (match env.msg {
        PrivMsg::Big(b) => b,
        PrivMsg::Small(_) => Inner { x: 9, y: 8, z: 7 },
    }).z
    let outer = Outer { arr: [Inner { x: 1, y: 2, z: 3 }, Inner { x: 4, y: 5, z: 6 }] }
    let outer2 = Outer { arr: [Inner { x: 7, y: 8, z: 9 }, Inner { x: 10, y: 11, z: 12 }] }
    let s3: U32 = (match flag {
        true => outer,
        false => outer2,
    }).arr[1].z
    let om = OuterMsg::Wrap(PrivMsg::Big(Inner { x: 2, y: 3, z: 4 }))
    let pm = match om {
        OuterMsg::Wrap(p) => p,
        OuterMsg::Empty => PrivMsg::Small(0),
    }
    let s4: U32 = match pm {
        PrivMsg::Small(v) => v,
        PrivMsg::Big(b) => b.x + b.y + b.z,
    }
    let s5: U32 = match (match flag {
        true => PrivMsg::Small(7),
        false => PrivMsg::Big(Inner { x: 1, y: 2, z: 3 }),
    }) {
        PrivMsg::Small(v) => v,
        PrivMsg::Big(b) => b.x + b.y + b.z,
    }
    let os = OuterSlot::Hold(Slot::Cell(Cell { v: 19 }))
    let sl = match os {
        OuterSlot::Hold(s) => s,
        OuterSlot::Nil => Slot::Cell(Cell { v: 0 }),
    }
    let s6: U32 = sl.get()
    let obox = OuterBox::Hold(outer)
    let s7: U32 = match obox {
        OuterBox::Hold(o) => o.arr[1].y,
        OuterBox::Empty => 0,
    }
    s1 + s2 + s3 + s4 + s5 + s6 + s7
}
"#,
        )
        .map_err(|e| e.to_string())?;
        for out_c in [&mrt_c1, &mrt_c2] {
            let r = Command::new(&host_bin)
                .arg(&mrt_sn)
                .arg(out_c)
                .output()
                .map_err(|e| format!("run host stage2 on match_result_ty: {e}"))?;
            assert!(
                r.status.success(),
                "self-compile match_result_ty failed ({:?}): {}",
                r.status.code(),
                String::from_utf8_lossy(&r.stderr)
            );
        }
        let mb1 = fs::read(&mrt_c1).map_err(|e| e.to_string())?;
        let mb2 = fs::read(&mrt_c2).map_err(|e| e.to_string())?;
        assert_eq!(
            srx_sn::sha256::sha256_hex(&mb1),
            srx_sn::sha256::sha256_hex(&mb2),
            "non-deterministic SHA-256 on match_result_ty"
        );
        fs::write(
            &mrt_harness,
            r#"
#include <stdbool.h>
#include <stdint.h>
uint32_t sn_run_mrt(bool flag);
int main(void) {
    return (sn_run_mrt(true) == 55U && sn_run_mrt(false) == 60U) ? 0 : 1;
}
"#,
        )
        .map_err(|e| e.to_string())?;
        compile_c11(
            &cc,
            is_msvc,
            &out_dir,
            &out_dir,
            &["match_result_ty_1.c", "match_result_ty_harness.c"],
            &mrt_bin,
            true,
        )?;
        let mrt_run = Command::new(&mrt_bin)
            .output()
            .map_err(|e| format!("run match_result_ty: {e}"))?;
        let mrt_err = String::from_utf8_lossy(&mrt_run.stderr);
        assert!(
            mrt_run.status.success() && !mrt_err.contains("runtime error:"),
            "match_result_ty runtime failed ({:?}): {mrt_err}",
            mrt_run.status.code()
        );
        let mneg_sn = out_dir.join("neg_match_on_match_non_exhaustive.sn");
        let mneg_c = out_dir.join("neg_match_on_match_non_exhaustive.c");
        fs::write(
            &mneg_sn,
            "enum PrivMsg { Small(U32), Big(U32) }\npub fn bad(flag: Bool) -> U32 ! {} { match (match flag { true => PrivMsg::Small(1), false => PrivMsg::Small(2) }) { PrivMsg::Small(v) => v } }\n",
        )
        .map_err(|e| e.to_string())?;
        let mneg_r = Command::new(&host_bin)
            .arg(&mneg_sn)
            .arg(&mneg_c)
            .output()
            .map_err(|e| format!("run host stage2 on neg_match_on_match_non_exhaustive: {e}"))?;
        let mneg_err = String::from_utf8_lossy(&mneg_r.stderr);
        assert!(
            !mneg_r.status.success() && mneg_err.contains("rc=31 ovf=0"),
            "expected `rc=31 ovf=0` for neg_match_on_match_non_exhaustive, got status={:?} stderr={mneg_err}",
            mneg_r.status.code()
        );
    }

    // #399, #400: the self-hosted `check` rejects what `srx-sn` rejects.
    assert_int_sinks_match_stage1(&host_bin, &out_dir)?;

    // #416: `None` returns, two-parameter turbofish, and `Bool` match parity.
    assert_issue_416_matches_stage1(&cc, is_msvc, &host_bin, &out_dir)?;

    // #378: `+ - *`, unary `-`, and compound forms trap at the declared width, as `srx-sn` does.
    assert_width_traps_match_stage1(&cc, is_msvc, &host_bin, &out_dir)?;

    // #405: `&mut Self` interface dispatchers borrow the payload in place in both compilers.
    assert_mut_self_iface_matches_stage1(&cc, is_msvc, &host_bin, &out_dir)?;

    let _ = fs::remove_dir_all(&dir);
    Ok(())
}
