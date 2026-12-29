//! Single-file ISO `C11`/`C23` Stage 0 bootstrap seed generator and DDC verifier (`ADR-0009`).

use crate::cc_driver::{CcDriver, CcToolchain, CompileOpts};
use crate::compiler_seed_scale::{HOST_STAGE2_LIB_SN, read_live_selfhost_sources};
pub use crate::compiler_seed_scale::{
    HostScaledSources, SeedScale, bundle_compiler_srx_sn_package, bundle_host_lpce_sources,
    bundle_stdlib_sn_bridge_package, bundle_tools_sn_verify_package, scale_wave4_selfhost_to_host,
};
use std::fs::{self, DirBuilder};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const STAGE0_SEED_EXPORT_ROOT: &str = "stage2_compile";
const STAGE2_CORE_INCLUDE_LINE: &str = "#include \"stage2_core.h\"";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SeedArtifact {
    pub scale: SeedScale,
    pub path: PathBuf,
    pub loc: usize,
    pub bytes: usize,
    pub sha256: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SingleFileSeedDdcReport {
    pub artifact: SeedArtifact,
    pub lpce_c_sha256: String,
    pub compiler_pkg_c_sha256: String,
    pub selfhost: crate::compiler_ddc::SelfhostStage2bDdcReport,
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

struct StageDirGuard {
    path: PathBuf,
}

impl StageDirGuard {
    fn create() -> Result<Self, String> {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let base = std::env::temp_dir();
        crate::reject_symlink_ancestors(&base)?;
        let pid = std::process::id();
        for _ in 0..64u32 {
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or(Duration::ZERO)
                .as_nanos();
            let seq = SEQ.fetch_add(1, Ordering::Relaxed);
            let path = base.join(format!("sn-xtask-stage0-seed-{pid}-{nanos}-{seq}"));
            let mut builder = DirBuilder::new();
            builder.recursive(false);
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                builder.mode(0o700);
            }
            match builder.create(&path) {
                Ok(()) => return Ok(Self { path }),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => {
                    return Err(format!(
                        "Failed creating stage dir '{}': {e}",
                        path.display()
                    ));
                }
            }
        }
        Err("Failed creating unique stage directory for stage0 seed.".to_owned())
    }
}

impl Drop for StageDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn emit_host_stage2_core_to_stage(
    repo_root: &Path,
    srx_sn: &Path,
    manifest: &Path,
    stage_path: &Path,
    emit_out: &Path,
    stage_abi: &Path,
) -> Result<HostScaledSources, String> {
    crate::compiler::run_checked_cmd(
        Command::new(srx_sn)
            .args(["pkg-check", "--profile", "host", "--locked"])
            .arg(manifest),
        "srx-sn pkg-check wave4/selfhost",
    )?;
    let (lex_src, parse_src, check_src, emit_src) = read_live_selfhost_sources(repo_root)?;
    let scaled = scale_wave4_selfhost_to_host(&lex_src, &parse_src, &check_src, &emit_src)?;
    let pkg_dir = stage_path.join("pkg");
    let pkg_src_dir = pkg_dir.join("src");
    crate::ensure_safe_dir_nofollow(&pkg_src_dir)?;
    let host_manifest = pkg_dir.join("sn.toml");
    crate::write_atomic_nofollow(
        &host_manifest,
        b"[package]\nname = \"stage2_core\"\nversion = \"0.4.0\"\nentry = \"src/lib.sn\"\n\n[dependencies]\n",
    )?;
    crate::write_atomic_nofollow(&pkg_src_dir.join("lex.sn"), scaled.lex.as_bytes())?;
    crate::write_atomic_nofollow(&pkg_src_dir.join("parse.sn"), scaled.parse.as_bytes())?;
    crate::write_atomic_nofollow(&pkg_src_dir.join("check.sn"), scaled.check.as_bytes())?;
    crate::write_atomic_nofollow(&pkg_src_dir.join("emit.sn"), scaled.emit.as_bytes())?;
    crate::write_atomic_nofollow(&pkg_src_dir.join("lib.sn"), HOST_STAGE2_LIB_SN.as_bytes())?;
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
            .arg(emit_out)
            .arg("--abi-dir")
            .arg(stage_abi)
            .arg(&host_manifest),
        "srx-sn pkg-emit-c11 stage0_min host seed",
    )?;
    Ok(scaled)
}

fn assemble_from_stage_files(core_h: &Path, core_c: &Path) -> Result<String, String> {
    let h_bytes = crate::read_regular_bytes_capped(core_h, crate::compiler::MAX_DDC_ARTIFACT_BYTES)
        .map_err(|e| format!("Failed reading '{}': {e}", core_h.display()))?;
    let c_bytes = crate::read_regular_bytes_capped(core_c, crate::compiler::MAX_DDC_ARTIFACT_BYTES)
        .map_err(|e| format!("Failed reading '{}': {e}", core_c.display()))?;
    let h_text =
        String::from_utf8(h_bytes).map_err(|e| format!("stage2_core.h is not valid UTF-8: {e}"))?;
    let c_text =
        String::from_utf8(c_bytes).map_err(|e| format!("stage2_core.c is not valid UTF-8: {e}"))?;
    assemble_stage0_seed_c(&h_text, &c_text)
}

fn bootstrap_selfhost_seed_in_stage(
    stage_path: &Path,
    stage1_min_c: &str,
    scaled: &HostScaledSources,
) -> Result<String, String> {
    let stage1_c = stage_path.join("stage1_min.c");
    crate::write_atomic_nofollow(&stage1_c, stage1_min_c.as_bytes())?;
    let tc = CcToolchain::detect()?.ok_or("No C compiler detected for selfhost emit-seed.")?;
    let opt = if tc.driver == CcDriver::GnuClang {
        "-O1"
    } else {
        "/O2"
    };
    let stage1_bin = stage_path.join(crate::compiler::exe_name("stage1_min"));
    crate::compiler::compile_standalone_with_tc(
        &tc,
        &stage1_c,
        &stage1_bin,
        opt,
        "compile stage1_min.c for selfhost seed",
    )?;
    let lpce_host_in = stage_path.join("lpce_host.sn");
    let lpce_host_src = bundle_host_lpce_sources(scaled);
    crate::write_atomic_nofollow(&lpce_host_in, lpce_host_src.as_bytes())?;
    let stage2b_c = stage_path.join("stage2b.c");
    crate::compiler::run_checked_cmd(
        Command::new(&stage1_bin)
            .arg("emit-c11")
            .arg(&lpce_host_in)
            .arg("-o")
            .arg(&stage2b_c),
        "stage1_min emit-c11 lpce_host.sn",
    )?;
    let stage2b_bytes =
        crate::read_regular_bytes_capped(&stage2b_c, crate::compiler::MAX_DDC_ARTIFACT_BYTES)
            .map_err(|e| format!("Failed reading '{}': {e}", stage2b_c.display()))?;
    let stage2b_text = String::from_utf8(stage2b_bytes)
        .map_err(|e| format!("stage2b.c is not valid UTF-8: {e}"))?;
    let selfhost_seed_c = crate::compiler_ddc::assemble_selfhost_stage0_seed_c(&stage2b_text)?;
    let selfhost_c_path = stage_path.join("stage0_selfhost.c");
    crate::write_atomic_nofollow(&selfhost_c_path, selfhost_seed_c.as_bytes())?;
    let stage2b_bin = stage_path.join(crate::compiler::exe_name("stage2b_bin"));
    crate::compiler::compile_standalone_with_tc(
        &tc,
        &selfhost_c_path,
        &stage2b_bin,
        opt,
        "compile stage0_selfhost.c for fixed-point check",
    )?;
    let stage2c_c = stage_path.join("stage2c.c");
    crate::compiler::run_checked_cmd(
        Command::new(&stage2b_bin)
            .arg("emit-c11")
            .arg(&lpce_host_in)
            .arg("-o")
            .arg(&stage2c_c),
        "stage2b emit-c11 lpce_host.sn (stage2c)",
    )?;
    let stage2c_bytes =
        crate::read_regular_bytes_capped(&stage2c_c, crate::compiler::MAX_DDC_ARTIFACT_BYTES)
            .map_err(|e| format!("Failed reading '{}': {e}", stage2c_c.display()))?;
    let sha_2b = crate::sha256::sha256_hex(stage2b_text.as_bytes());
    let sha_2c = crate::sha256::sha256_hex(&stage2c_bytes);
    if sha_2b != sha_2c {
        return Err(format!(
            "Selfhost seed Stage 2b==2c fixed-point mismatch: stage2b={sha_2b} stage2c={sha_2c}"
        ));
    }
    Ok(selfhost_seed_c)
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
        crate::ensure_safe_dir_nofollow(parent)?;
    }

    let stage_dir = StageDirGuard::create()?;
    let emit_out = stage_dir.path.join("out");
    let stage_abi = emit_out.join("abi");
    let emit_res = (|| -> Result<String, String> {
        crate::ensure_safe_dir_nofollow(&stage_abi)?;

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
                assemble_from_stage_files(&core_h, &core_c)
            }
            SeedScale::Host => {
                emit_host_stage2_core_to_stage(
                    repo_root,
                    srx_sn,
                    &manifest,
                    &stage_dir.path,
                    &emit_out,
                    &stage_abi,
                )?;
                assemble_from_stage_files(&core_h, &core_c)
            }
            SeedScale::Selfhost => {
                let scaled = emit_host_stage2_core_to_stage(
                    repo_root,
                    srx_sn,
                    &manifest,
                    &stage_dir.path,
                    &emit_out,
                    &stage_abi,
                )?;
                let stage1_min_c = assemble_from_stage_files(&core_h, &core_c)?;
                bootstrap_selfhost_seed_in_stage(&stage_dir.path, &stage1_min_c, &scaled)
            }
        }
    })();
    drop(stage_dir);

    let seed_c = emit_res?;
    crate::write_atomic_nofollow(&out_abs, seed_c.as_bytes())?;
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
) -> Result<SingleFileSeedDdcReport, String> {
    let (_, math_sn) = crate::compiler_ddc::validate_stage2_core_inputs(repo_root)?;
    let seed_dir = out_abs.join("single_file_seed");
    crate::ensure_safe_dir_nofollow(&seed_dir)?;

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
    crate::write_atomic_nofollow(&lpce_in, lpce_src.as_bytes())?;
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

    let compiler_pkg_src = bundle_compiler_srx_sn_package(repo_root)?;
    let pkg_in = seed_dir.join("compiler_pkg.sn");
    let pkg_a_c = seed_dir.join("compiler_pkg_a.c");
    let pkg_b_c = seed_dir.join("compiler_pkg_b.c");
    let pkg_harness_c = seed_dir.join("compiler_pkg_harness.c");
    let pkg_exec = seed_dir.join(crate::compiler::exe_name("compiler_pkg_exec"));
    for p in [&pkg_in, &pkg_a_c, &pkg_b_c, &pkg_harness_c, &pkg_exec] {
        crate::compiler::reject_symlink_output_target(p)?;
    }
    crate::write_atomic_nofollow(&pkg_in, compiler_pkg_src.as_bytes())?;
    crate::compiler::run_checked_cmd(
        Command::new(&bin_a)
            .arg("emit-c11")
            .arg(&pkg_in)
            .arg("-o")
            .arg(&pkg_a_c),
        "stage1_min_a emit-c11 compiler_pkg.sn",
    )?;
    crate::compiler::run_checked_cmd(
        Command::new(&bin_b)
            .arg("emit-c11")
            .arg(&pkg_in)
            .arg("-o")
            .arg(&pkg_b_c),
        "stage1_min_b emit-c11 compiler_pkg.sn",
    )?;

    let pkg_bytes_a =
        crate::read_regular_bytes_capped(&pkg_a_c, crate::compiler::MAX_DDC_ARTIFACT_BYTES)
            .map_err(|e| format!("Failed reading '{}': {e}", pkg_a_c.display()))?;
    let pkg_bytes_b =
        crate::read_regular_bytes_capped(&pkg_b_c, crate::compiler::MAX_DDC_ARTIFACT_BYTES)
            .map_err(|e| format!("Failed reading '{}': {e}", pkg_b_c.display()))?;
    if pkg_bytes_a.is_empty() || pkg_bytes_b.is_empty() {
        return Err("Single-file host stage0_min.c emitted empty compiler_pkg.c.".to_owned());
    }
    let pkg_hash_a = crate::sha256::sha256_hex(&pkg_bytes_a);
    let pkg_hash_b = crate::sha256::sha256_hex(&pkg_bytes_b);
    if pkg_hash_a != pkg_hash_b {
        return Err(format!(
            "Single-file host stage0_min.c DDC mismatch on compiler_pkg.sn: cc_a={pkg_hash_a} cc_b={pkg_hash_b}"
        ));
    }

    crate::write_atomic_nofollow(
        &pkg_harness_c,
        b"#include <stdint.h>\nuint32_t sn_srx_sn_compiler_self_check(void);\nint main(void) {\n    return sn_srx_sn_compiler_self_check() == 0u ? 0 : 1;\n}\n",
    )?;
    let extra_flags: &[&str] = if tc_a.driver == CcDriver::MsvcCl {
        &["/wd4244"]
    } else {
        &[]
    };
    let mut exec_cc = tc_a.build_command(
        &[],
        &[pkg_a_c.as_path(), pkg_harness_c.as_path()],
        &pkg_exec,
        &CompileOpts {
            extra_flags,
            ..CompileOpts::default()
        },
    )?;
    crate::compiler::run_checked_cmd(&mut exec_cc, "compile self-compiled compiler_pkg.c")?;
    crate::compiler::run_checked_cmd(
        &mut Command::new(&pkg_exec),
        "run self-compiled compiler_pkg_exec",
    )?;

    let selfhost = crate::compiler_ddc::verify_selfhost_stage2b_ddc(
        repo_root,
        tc_a,
        tc_b,
        &seed_dir,
        &bin_a,
        &bin_b,
        expected_math_sha256,
        &pkg_hash_a,
        &lpce_hash_a,
    )?;

    Ok(SingleFileSeedDdcReport {
        artifact,
        lpce_c_sha256: lpce_hash_a,
        compiler_pkg_c_sha256: pkg_hash_a,
        selfhost,
    })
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
    fn stage_dir_guard_creates_private_dir_and_cleans_up_on_drop() -> Result<(), String> {
        use std::fs;

        let guard = super::StageDirGuard::create()?;
        let path = guard.path.clone();
        let meta = fs::symlink_metadata(&path).map_err(|e| e.to_string())?;
        assert!(!meta.file_type().is_symlink() && meta.file_type().is_dir());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(meta.permissions().mode() & 0o777, 0o700);
        }
        drop(guard);
        assert!(!path.exists());
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn emit_seed_rejects_symlink_parent_dir() -> Result<(), String> {
        use std::fs;
        use std::os::unix::fs::symlink;
        use std::path::Path;
        use std::sync::atomic::{AtomicU64, Ordering};

        static SEQ: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "sn-xtask-seed-parent-sym-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        let real_parent = dir.join("real_parent");
        let link_parent = dir.join("link_parent");
        fs::create_dir_all(&real_parent).map_err(|e| e.to_string())?;
        symlink(&real_parent, &link_parent).map_err(|e| e.to_string())?;

        assert!(
            super::emit_seed_with_bin(
                &dir,
                Path::new("/nonexistent/srx-sn"),
                &link_parent.join("stage0_min.c"),
                super::SeedScale::Core
            )
            .is_err()
        );
        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }
}
