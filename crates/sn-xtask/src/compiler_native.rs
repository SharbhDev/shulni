//! Native self-hosted `srx-sn` CLI driver and `cargo xtask compiler build-native` (`ADR-0009`).

use crate::cc_driver::{CStd, CcDriver, CcToolchain};
use crate::compiler_native_blake3::BLAKE3_C_SRC;
use crate::compiler_native_budget::BUDGET_C_SRC;
use crate::compiler_native_cas::{CAS_C_SRC, smoke_test_native_cas};
use crate::compiler_native_cas_scan::CAS_SCAN_C_SRC;
use crate::compiler_native_core_cli::CORE_CLI_C_SRC;
use crate::compiler_native_depot::DEPOT_C_SRC;
use crate::compiler_native_fix::{FIX_AND_FMT_C_SRC, smoke_test_native_fix};
use crate::compiler_native_frontier::FRONTIER_C_SRC;
use crate::compiler_native_fs::PKG_AND_FS_C_SRC;
use crate::compiler_native_graph::GRAPH_C_SRC;
use crate::compiler_native_graph_store::GRAPH_STORE_C_SRC;
use crate::compiler_native_graph_store_codec::GRAPH_STORE_CODEC_C_SRC;
use crate::compiler_native_guide::guide_c_source;
use crate::compiler_native_inspect::INSPECT_WAVE_C_SRC;
use crate::compiler_native_map_trap::MAP_TRAP_C_SRC;
use crate::compiler_native_mcp::{MCP_C_SRC, smoke_test_native_mcp};
use crate::compiler_native_mcp_tools::MCP_TOOLS_C_SRC;
use crate::compiler_native_pkg::LOCK_AND_BUNDLE_C_SRC;
use crate::compiler_native_repomap::{REPOMAP_C_SRC, smoke_test_native_repomap};
use crate::compiler_native_scrub::SCRUB_AND_YAML_C_SRC;
use crate::compiler_native_sha256::SHA256_AND_LOCK_C_SRC;
use crate::compiler_native_wasm::{WASM_CLI_C_SRC, smoke_test_native_wasm};
use crate::compiler_native_wasm_emit::WASM_EMIT_C_SRC;
use crate::compiler_native_worker::{WORKER_C_SRC, smoke_test_native_worker};
use crate::compiler_native_worker_queries::WORKER_QUERIES_C_SRC;
use crate::compiler_native_worker_queries_ext1::WORKER_QUERIES_EXT1_C_SRC;
use crate::compiler_native_worker_queries_ext2::WORKER_QUERIES_EXT2_C_SRC;
use crate::compiler_seed::SeedScale;
use crate::compiler_seed_scale::HOST_STAGE2_LIB_SN;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

const NATIVE_BUILD_REL: &str = "target/srx-sn-native-build";
const NATIVE_STAMP_NAME: &str = "native.stamp";
const MAX_NATIVE_SOURCE_BYTES: u64 = 4 * 1024 * 1024;

const CLI_MAIN_C_SRC: &str = concat!(
    "static int s0_check_backend_env(void) {\n",
    "    const char *be = getenv(\"SRX_SN_BACKEND\");\n",
    "    if (!be || be[0] == '\\0') return 0;\n",
    "    if (strcmp(be, \"rust\") == 0) {\n",
    "        fputs(\"SRX_ERR_ORACLE_RETIRED: Rust oracle backend is retired (ADR-0009)\\n\", stderr);\n",
    "        return 4;\n",
    "    }\n",
    "    if (strcmp(be, \"sn\") != 0 && strcmp(be, \"auto\") != 0) {\n",
    "        fputs(\"error: invalid SRX_SN_BACKEND value\\n\", stderr);\n",
    "        return 2;\n",
    "    }\n",
    "    return 0;\n",
    "}\n",
    "\n",
    "int main(int argc, char **argv) {\n",
    "    const char *cmd = NULL;\n",
    "    int rc = s0_check_backend_env();\n",
    "    if (rc != 0) return rc;\n",
    "    if (argc < 2) return 2;\n",
    "    cmd = argv[1];\n",
    "    if (argc == 2 && (strcmp(cmd, \"--version\") == 0 || strcmp(cmd, \"-V\") == 0)) {\n",
    "        puts(\"shulni stage0_min selfhost (ADR-0009)\");\n",
    "        return 0;\n",
    "    }\n",
    "    if (strcmp(cmd, \"stdlib-index\") == 0) return s0_cmd_stdlib_index(argc, argv);\n",
    "    if (strcmp(cmd, \"grammar-ebnf\") == 0) return s0_cmd_grammar_ebnf(argc, argv);\n",
    "    if (strcmp(cmd, \"guide\") == 0) return s0_cmd_guide(argc, argv);\n",
    "    if (strcmp(cmd, \"inspect-wave\") == 0) return s0_cmd_inspect_wave(argc, argv);\n",
    "    if (strcmp(cmd, \"map-trap\") == 0) return s0_cmd_map_trap(argc, argv);\n",
    "    if (strcmp(cmd, \"cas-index\") == 0) return s0_cmd_cas_index(argc, argv);\n",
    "    if (strcmp(cmd, \"cas-patch\") == 0) return s0_cmd_cas_patch(argc, argv);\n",
    "    if (strcmp(cmd, \"budget\") == 0) return s0_cmd_budget(argc, argv);\n",
    "    if (strcmp(cmd, \"graph\") == 0) return s0_cmd_graph(argc, argv);\n",
    "    if (strcmp(cmd, \"frontier-encode\") == 0) return s0_cmd_frontier_encode(argc, argv);\n",
    "    if (strcmp(cmd, \"frontier-decode\") == 0) return s0_cmd_frontier_decode(argc, argv);\n",
    "    if (strcmp(cmd, \"worker\") == 0) return s0_cmd_worker(argc, argv);\n",
    "    if (strcmp(cmd, \"fmt\") == 0) return s0_cmd_fmt(argc, argv);\n",
    "    if (strcmp(cmd, \"fix\") == 0) return s0_cmd_fix(argc, argv);\n",
    "    if (strcmp(cmd, \"fix-plan\") == 0) return s0_cmd_fix_plan(argc, argv);\n",
    "    if (strcmp(cmd, \"repo-map\") == 0) return s0_cmd_repo_map(argc, argv);\n",
    "    if (strcmp(cmd, \"mcp\") == 0) return s0_cmd_mcp(argc, argv);\n",
    "    if (strcmp(cmd, \"emit-wasm\") == 0) return s0_cmd_emit_wasm(argc, argv);\n",
    "    if (strcmp(cmd, \"pkg-emit-wasm\") == 0) return s0_cmd_pkg_emit_wasm(argc, argv);\n",
    "    return s0_cmd_core(argc, argv);\n",
    "}\n",
);

/// Returns the standalone strict ISO `C11 ∩ C23` CLI driver appended to `stage0_selfhost.c`.
///
/// Supports `--version`/`-V`, `check`, `emit-c11`/`emit-c23`, `pkg-check`,
/// `pkg-emit-c11`/`pkg-emit-c23`, `pkg-lock`, `stdlib-index`, `grammar-ebnf`,
/// `guide`, `inspect-wave`, `map-trap`, `cas-index`, `cas-patch`, `budget`, `graph`,
/// `frontier-encode`, `frontier-decode`, `worker`, `fmt`, `fix`, `fix-plan`, `repo-map`, `mcp`,
/// `emit-wasm`, and `pkg-emit-wasm` (24/24 oracle CLI subcommands),
/// with cryptographic `sn.lock` SHA-256 verification and `SRX_SN_BACKEND=rust` exit code `4`.
pub fn stage0_selfhost_cli_driver_c_source() -> &'static str {
    static DRIVER: OnceLock<String> = OnceLock::new();
    DRIVER.get_or_init(|| {
        let guide_c = guide_c_source();
        let mut s = String::with_capacity(
            PKG_AND_FS_C_SRC.len()
                + SHA256_AND_LOCK_C_SRC.len()
                + DEPOT_C_SRC.len()
                + LOCK_AND_BUNDLE_C_SRC.len()
                + guide_c.len()
                + INSPECT_WAVE_C_SRC.len()
                + SCRUB_AND_YAML_C_SRC.len()
                + MAP_TRAP_C_SRC.len()
                + CAS_SCAN_C_SRC.len()
                + CAS_C_SRC.len()
                + BUDGET_C_SRC.len()
                + GRAPH_C_SRC.len()
                + FRONTIER_C_SRC.len()
                + WORKER_QUERIES_C_SRC.len()
                + WORKER_QUERIES_EXT1_C_SRC.len()
                + WORKER_QUERIES_EXT2_C_SRC.len()
                + WORKER_C_SRC.len()
                + FIX_AND_FMT_C_SRC.len()
                + REPOMAP_C_SRC.len()
                + MCP_TOOLS_C_SRC.len()
                + MCP_C_SRC.len()
                + WASM_EMIT_C_SRC.len()
                + WASM_CLI_C_SRC.len()
                + BLAKE3_C_SRC.len()
                + GRAPH_STORE_CODEC_C_SRC.len()
                + GRAPH_STORE_C_SRC.len()
                + CORE_CLI_C_SRC.len()
                + CLI_MAIN_C_SRC.len(),
        );
        s.push_str(PKG_AND_FS_C_SRC);
        s.push_str(SHA256_AND_LOCK_C_SRC);
        s.push_str(DEPOT_C_SRC);
        s.push_str(LOCK_AND_BUNDLE_C_SRC);
        s.push_str(&guide_c);
        s.push_str(INSPECT_WAVE_C_SRC);
        s.push_str(SCRUB_AND_YAML_C_SRC);
        s.push_str(MAP_TRAP_C_SRC);
        s.push_str(CAS_SCAN_C_SRC);
        s.push_str(CAS_C_SRC);
        s.push_str(BUDGET_C_SRC);
        s.push_str(GRAPH_C_SRC);
        s.push_str(FRONTIER_C_SRC);
        s.push_str(WORKER_QUERIES_C_SRC);
        s.push_str(WORKER_QUERIES_EXT1_C_SRC);
        s.push_str(WORKER_QUERIES_EXT2_C_SRC);
        s.push_str(WORKER_C_SRC);
        s.push_str(FIX_AND_FMT_C_SRC);
        s.push_str(REPOMAP_C_SRC);
        s.push_str(MCP_TOOLS_C_SRC);
        s.push_str(MCP_C_SRC);
        s.push_str(WASM_EMIT_C_SRC);
        s.push_str(WASM_CLI_C_SRC);
        s.push_str(BLAKE3_C_SRC);
        s.push_str(GRAPH_STORE_CODEC_C_SRC);
        s.push_str(GRAPH_STORE_C_SRC);
        s.push_str(CORE_CLI_C_SRC);
        s.push_str(CLI_MAIN_C_SRC);
        s
    })
}

fn default_native_bin_path(repo_root: &Path) -> PathBuf {
    repo_root
        .join("target/bootstrap")
        .join(crate::compiler::exe_name("srx-sn"))
}

fn read_checked_utf8(repo_root: &Path, rel: &str) -> Result<String, String> {
    let path = repo_root.join(rel);
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        crate::reject_symlink_ancestors(parent)?;
    }
    crate::read_regular_utf8_capped(&path, MAX_NATIVE_SOURCE_BYTES)
        .map_err(|e| format!("Failed reading '{rel}': {e}"))
}

fn compute_native_stamp(repo_root: &Path, cc_bin: &str, c_std: CStd) -> Result<String, String> {
    let mut preimage = String::new();
    preimage.push_str("cc=");
    preimage.push_str(cc_bin);
    preimage.push_str("\nc_std=");
    preimage.push_str(c_std.as_str());
    preimage.push('\n');
    for rel in [
        "wave4/selfhost/src/lex.sn",
        "wave4/selfhost/src/parse.sn",
        "wave4/selfhost/src/check.sn",
        "wave4/selfhost/src/emit.sn",
    ] {
        let body = read_checked_utf8(repo_root, rel)?;
        preimage.push_str(rel);
        preimage.push(':');
        preimage.push_str(&crate::sha256::sha256_hex(body.as_bytes()));
        preimage.push('\n');
    }
    preimage.push_str("driver:");
    preimage.push_str(&crate::sha256::sha256_hex(
        stage0_selfhost_cli_driver_c_source().as_bytes(),
    ));
    preimage.push('\n');
    preimage.push_str("stage_lib:");
    preimage.push_str(&crate::sha256::sha256_hex(HOST_STAGE2_LIB_SN.as_bytes()));
    preimage.push('\n');
    Ok(crate::sha256::sha256_hex(preimage.as_bytes()))
}

fn smoke_test_pkg_lock_and_tamper(bin_path: &Path) -> Result<(), String> {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp = std::env::temp_dir().join(format!(
        "sn-xtask-native-lock-smoke-{}-{nanos}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&tmp);
    let src_dir = tmp.join("src");
    crate::ensure_safe_dir_nofollow(&src_dir)?;
    let manifest = tmp.join("sn.toml");
    let lib_sn = src_dir.join("lib.sn");
    let helper_sn = src_dir.join("helper.sn");
    crate::write_atomic_nofollow(
        &manifest,
        b"[package]\nname = \"smoke_pkg\"\nversion = \"0.1.0\"\nentry = \"src/lib.sn\"\n",
    )?;
    crate::write_atomic_nofollow(&helper_sn, b"pub fn one() -> U32 ! {} { 1 }\n")?;
    crate::write_atomic_nofollow(
        &lib_sn,
        b"use helper::one\npub fn run() -> U32 ! {} { one() }\n",
    )?;

    let res = (|| -> Result<(), String> {
        crate::compiler::run_checked_cmd(
            Command::new(bin_path).arg("pkg-lock").arg(&manifest),
            "native srx-sn pkg-lock smoke",
        )?;
        crate::compiler::run_checked_cmd(
            Command::new(bin_path)
                .args(["pkg-check", "--profile", "host", "--locked"])
                .arg(&manifest),
            "native srx-sn pkg-check --locked smoke",
        )?;
        crate::write_atomic_nofollow(&helper_sn, b"pub fn one() -> U32 ! {} { 2 }\n")?;
        let drifted = Command::new(bin_path)
            .args(["pkg-check", "--profile", "host", "--locked"])
            .arg(&manifest)
            .output()
            .map_err(|e| format!("Failed spawning native srx-sn tamper probe: {e}"))?;
        if drifted.status.code() != Some(7) {
            return Err(format!(
                "native srx-sn tamper probe exited {:?}, expected 7.",
                drifted.status.code()
            ));
        }
        let stderr = String::from_utf8_lossy(&drifted.stderr);
        if !stderr.contains("sn.lock drift") {
            return Err(format!(
                "native srx-sn tamper probe stderr missing 'sn.lock drift': {}",
                crate::verify::sanitize_stderr_snippet(&drifted.stderr)
            ));
        }

        let cap_root = tmp.join("cap_root");
        let cap_dep = tmp.join("cap_dep");
        crate::ensure_safe_dir_nofollow(&cap_root.join("src"))?;
        crate::ensure_safe_dir_nofollow(&cap_dep.join("src"))?;
        let cap_manifest = cap_root.join("sn.toml");
        crate::write_atomic_nofollow(
            &cap_dep.join("sn.toml"),
            b"[package]\nname = \"cap_dep\"\nversion = \"0.1.0\"\nentry = \"src/lib.sn\"\n",
        )?;
        crate::write_atomic_nofollow(
            &cap_dep.join("src/ext.sn"),
            b"pub extern fn host_ping() -> U32 ! {Io}\n",
        )?;
        crate::write_atomic_nofollow(
            &cap_dep.join("src/lib.sn"),
            b"pub fn zero() -> U32 ! {} { 0 }\n",
        )?;
        crate::write_atomic_nofollow(
            &cap_manifest,
            b"[package]\nname = \"cap_app\"\nversion = \"0.1.0\"\nentry = \"src/main.sn\"\n\n[dependencies]\ncap_dep = { path = \"../cap_dep\" }\n",
        )?;
        crate::write_atomic_nofollow(
            &cap_root.join("src/main.sn"),
            b"use cap_dep::ext::host_ping\npub fn run() -> U32 ! {} { 0 }\n",
        )?;
        let strict_res = Command::new(bin_path)
            .args(["pkg-check", "--profile", "host", "--strict-caps"])
            .arg(&cap_manifest)
            .output()
            .map_err(|e| format!("Failed spawning native srx-sn strict-caps probe: {e}"))?;
        if strict_res.status.code() != Some(7) {
            return Err(format!(
                "native srx-sn --strict-caps probe exited {:?}, expected 7.",
                strict_res.status.code()
            ));
        }
        let strict_stderr = String::from_utf8_lossy(&strict_res.stderr);
        if !strict_stderr.contains("SN_CAP_CEILING") {
            return Err(format!(
                "native srx-sn --strict-caps stderr missing SN_CAP_CEILING: {}",
                crate::verify::sanitize_stderr_snippet(&strict_res.stderr)
            ));
        }
        crate::compiler::run_checked_cmd(
            Command::new(bin_path)
                .args(["pkg-check", "--profile", "host", "--legacy-permissive-caps"])
                .arg(&cap_manifest),
            "native srx-sn --legacy-permissive-caps smoke",
        )?;
        Ok(())
    })();
    let _ = fs::remove_dir_all(&tmp);
    res
}

fn smoke_test_native_compiler(
    repo_root: &Path,
    bin_path: &Path,
    oracle_bin: Option<&Path>,
) -> Result<(), String> {
    crate::compiler::run_checked_cmd(
        Command::new(bin_path).arg("--version"),
        "native srx-sn --version",
    )?;
    let math_sn = repo_root.join("stdlib/sn-base/src/math.sn");
    crate::compiler::run_checked_cmd(
        Command::new(bin_path).arg("check").arg(&math_sn),
        "native srx-sn check math.sn",
    )?;
    let compiler_manifest = repo_root.join("compiler/srx-sn/sn.toml");
    crate::compiler::run_checked_cmd(
        Command::new(bin_path)
            .args(["pkg-check", "--locked"])
            .arg(&compiler_manifest),
        "native srx-sn pkg-check --locked compiler/srx-sn",
    )?;
    let selfhost_manifest = repo_root.join("wave4/selfhost/sn.toml");
    crate::compiler::run_checked_cmd(
        Command::new(bin_path)
            .args(["pkg-check", "--profile", "host", "--locked"])
            .arg(&selfhost_manifest),
        "native srx-sn pkg-check --profile host --locked wave4/selfhost",
    )?;
    let worker_manifest = repo_root.join("tools/sn-verify-worker/sn.toml");
    crate::compiler::run_checked_cmd(
        Command::new(bin_path)
            .args(["pkg-check", "--profile", "host", "--locked"])
            .arg(&worker_manifest),
        "native srx-sn pkg-check --profile host --locked tools/sn-verify-worker",
    )?;
    let sharbh_manifest = repo_root.join("stdlib/sharbh-core/sn.toml");
    crate::compiler::run_checked_cmd(
        Command::new(bin_path)
            .args(["pkg-check", "--profile", "rp2350", "--locked"])
            .arg(&sharbh_manifest),
        "native srx-sn pkg-check --profile rp2350 --locked stdlib/sharbh-core",
    )?;
    let base_manifest = repo_root.join("stdlib/sn-base/sn.toml");
    let mcu_res = Command::new(bin_path)
        .args(["pkg-check", "--profile", "rp2350", "--locked"])
        .arg(&base_manifest)
        .output()
        .map_err(|e| format!("Failed spawning native srx-sn rp2350 PQC probe: {e}"))?;
    if mcu_res.status.code() != Some(7) {
        return Err(format!(
            "native srx-sn rp2350 sn-base probe exited {:?}, expected 7.",
            mcu_res.status.code()
        ));
    }
    let mcu_stderr = String::from_utf8_lossy(&mcu_res.stderr);
    if !mcu_stderr.contains("PQC_PROFILE") {
        return Err(format!(
            "native srx-sn rp2350 sn-base stderr missing PQC_PROFILE: {}",
            crate::verify::sanitize_stderr_snippet(&mcu_res.stderr)
        ));
    }
    smoke_test_pkg_lock_and_tamper(bin_path)?;
    smoke_test_native_guide(repo_root, bin_path)?;
    smoke_test_native_inspect_wave(repo_root, bin_path)?;
    smoke_test_native_map_trap(bin_path, oracle_bin)?;
    smoke_test_native_cas(repo_root, bin_path)?;
    smoke_test_native_budget(repo_root, bin_path, oracle_bin)?;
    smoke_test_native_graph(repo_root, bin_path, oracle_bin)?;
    smoke_test_native_graph_store(bin_path, oracle_bin)?;
    smoke_test_native_core_cli(repo_root, bin_path)?;
    smoke_test_native_frontier(bin_path, oracle_bin)?;
    smoke_test_native_worker(bin_path)?;
    smoke_test_native_fix(bin_path)?;
    smoke_test_native_repomap(repo_root, bin_path)?;
    smoke_test_native_mcp(bin_path)?;
    smoke_test_native_wasm(repo_root, bin_path)?;
    let retired = Command::new(bin_path)
        .env("SRX_SN_BACKEND", "rust")
        .arg("--version")
        .output()
        .map_err(|e| format!("Failed spawning native srx-sn rollback probe: {e}"))?;
    if retired.status.code() != Some(4) {
        return Err(format!(
            "native srx-sn SRX_SN_BACKEND=rust exited {:?}, expected 4.",
            retired.status.code()
        ));
    }
    let stderr = String::from_utf8_lossy(&retired.stderr);
    if !stderr.contains("SRX_ERR_ORACLE_RETIRED") {
        return Err(format!(
            "native srx-sn SRX_SN_BACKEND=rust stderr missing SRX_ERR_ORACLE_RETIRED: {}",
            crate::verify::sanitize_stderr_snippet(&retired.stderr)
        ));
    }
    Ok(())
}

/// Builds (or reuses via SHA-256 stamp) the native self-hosted `srx-sn` binary from
/// `SeedScale::Selfhost` and smoke-tests its CLI subcommands, `pkg-lock`, and `exit 4` guard.
pub fn build_native_compiler(
    repo_root: &Path,
    cc: Option<&str>,
    c_std: CStd,
    out_override: Option<&Path>,
) -> Result<PathBuf, String> {
    let out_path = match out_override {
        Some(p) if p.is_absolute() => p.to_path_buf(),
        Some(p) => repo_root.join(p),
        None => default_native_bin_path(repo_root),
    };
    if let Some(parent) = out_path.parent().filter(|p| !p.as_os_str().is_empty()) {
        crate::ensure_safe_dir_nofollow(parent)?;
    }
    crate::compiler::reject_symlink_output_target(&out_path)?;

    let tc = match cc {
        Some(bin) => CcToolchain::from_parts(bin.to_owned(), c_std)?,
        None => {
            let detected = CcToolchain::detect()?
                .ok_or("No C compiler detected for compiler build-native.")?;
            CcToolchain::from_parts(detected.bin, c_std)?
        }
    };
    let build_dir = repo_root.join(NATIVE_BUILD_REL);
    let stamp_path = build_dir.join(NATIVE_STAMP_NAME);
    let stamp = compute_native_stamp(repo_root, &tc.bin, c_std)?;

    let bin_ready = fs::symlink_metadata(&out_path)
        .is_ok_and(|m| !crate::is_symlink_or_reparse(&m) && m.file_type().is_file());
    let stamp_match = fs::symlink_metadata(&stamp_path)
        .is_ok_and(|m| !crate::is_symlink_or_reparse(&m) && m.file_type().is_file())
        && crate::read_regular_utf8_capped(&stamp_path, 4096).is_ok_and(|s| s == stamp);
    if bin_ready && stamp_match {
        return Ok(out_path);
    }

    crate::ensure_safe_dir_nofollow(&build_dir)?;
    let srx_sn = crate::verify::resolve_srx_sn_for_probe(repo_root)?;
    let seed_path = build_dir.join("stage0_selfhost.c");
    crate::compiler::reject_symlink_output_target(&seed_path)?;
    let _artifact = crate::compiler_seed::emit_seed_with_bin(
        repo_root,
        &srx_sn,
        &seed_path,
        SeedScale::Selfhost,
    )?;

    let opt = if tc.driver == CcDriver::GnuClang {
        "-O2"
    } else {
        "/O2"
    };
    crate::compiler::compile_standalone_with_tc(
        &tc,
        &seed_path,
        &out_path,
        opt,
        "compile native self-hosted srx-sn",
    )?;
    smoke_test_native_compiler(
        repo_root,
        &out_path,
        (srx_sn != out_path).then_some(srx_sn.as_path()),
    )?;
    crate::write_atomic_nofollow(&stamp_path, stamp.as_bytes())?;
    Ok(out_path)
}

fn smoke_test_native_guide(repo_root: &Path, bin_path: &Path) -> Result<(), String> {
    let run = |args: &[&str], expected_code: i32| -> Result<std::process::Output, String> {
        let out = Command::new(bin_path)
            .args(args)
            .output()
            .map_err(|e| format!("Failed spawning native srx-sn {}: {e}", args.join(" ")))?;
        if out.status.code() != Some(expected_code) {
            return Err(format!(
                "native srx-sn {} exited {:?}, expected {expected_code}: {}",
                args.join(" "),
                out.status.code(),
                crate::verify::sanitize_stderr_snippet(&out.stderr)
            ));
        }
        Ok(out)
    };
    let idx_asset = read_checked_utf8(repo_root, "compiler/srx-sn/assets/stdlib_index.yaml")?;
    let idx_out = run(&["stdlib-index"], 0)?;
    if idx_out.stdout != idx_asset.as_bytes() {
        return Err("native srx-sn stdlib-index drifted from asset.".to_owned());
    }
    let lark_asset = read_checked_utf8(repo_root, "compiler/srx-sn/assets/sn.lark")?;
    if run(&["grammar-ebnf"], 0)?.stdout != lark_asset.as_bytes() {
        return Err("native srx-sn grammar-ebnf drifted from sn.lark.".to_owned());
    }
    let gbnf_asset = read_checked_utf8(repo_root, "compiler/srx-sn/assets/sn.gbnf")?;
    if run(&["grammar-ebnf", "--gbnf"], 0)?.stdout != gbnf_asset.as_bytes() {
        return Err("native srx-sn grammar-ebnf --gbnf drifted from sn.gbnf.".to_owned());
    }
    let base_asset = read_checked_utf8(repo_root, "compiler/srx-sn/assets/guide_base.yaml")?;
    if run(&["guide", "base"], 0)?.stdout != base_asset.as_bytes() {
        return Err("native srx-sn guide base drifted from asset.".to_owned());
    }
    let gjson = String::from_utf8(run(&["guide", "--json"], 0)?.stdout)
        .map_err(|e| format!("native srx-sn guide --json not UTF-8: {e}"))?;
    for needle in [
        "\"schema_version\":1",
        "\"stdlib_index_yaml\"",
        "\"ebnf_grammar\"",
        "\"topics\":[\"base\"",
    ] {
        if !gjson.contains(needle) {
            return Err(format!("native srx-sn guide --json missing {needle}."));
        }
    }
    let mjson = String::from_utf8(run(&["guide", "--json", "math"], 0)?.stdout)
        .map_err(|e| format!("native srx-sn guide --json math not UTF-8: {e}"))?;
    if !mjson.contains("\"topic\":\"math\"") {
        return Err("native srx-sn guide --json math missing topic field.".to_owned());
    }
    let _ = run(&["guide", "bogus"], 3)?;
    let _ = run(&["stdlib-index", "--max-tokens", "1"], 1)?;
    let _ = run(&["stdlib-index", "--max-tokens", "01"], 3)?;
    Ok(())
}

fn smoke_test_native_inspect_wave(repo_root: &Path, bin_path: &Path) -> Result<(), String> {
    use std::io::Write as _;
    use std::process::Stdio;
    let rules = repo_root.join("wave1/lint/rules.sn");
    let ok = Command::new(bin_path)
        .args(["inspect-wave", "--json", "--stem", "rules"])
        .arg(&rules)
        .output()
        .map_err(|e| format!("Failed spawning native srx-sn inspect-wave: {e}"))?;
    if ok.status.code() != Some(0) {
        return Err(format!(
            "native srx-sn inspect-wave rules exited {:?}: {}",
            ok.status.code(),
            crate::verify::sanitize_stderr_snippet(&ok.stderr)
        ));
    }
    let ok_s = String::from_utf8_lossy(&ok.stdout);
    for needle in ["\"schema_version\":1", "\"ok\":true", "SRX_ABI_RULES_H"] {
        if !ok_s.contains(needle) {
            return Err(format!("native inspect-wave rules missing {needle}."));
        }
    }
    let mut child = Command::new(bin_path)
        .args([
            "inspect-wave",
            "--json",
            "--stem",
            "crypto_leaf",
            "--stdin-name",
            "crypto_leaf.sn",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Failed spawning native inspect-wave stdin: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(b"@crypto_leaf\npub fn f() -> U64 ! {} { 0 }\n");
    }
    let cry = child
        .wait_with_output()
        .map_err(|e| format!("Failed waiting on native inspect-wave stdin: {e}"))?;
    let cry_s = String::from_utf8_lossy(&cry.stdout);
    if cry.status.code() != Some(1)
        || !cry_s.contains("\"phase\":\"emit_c11\"")
        || !cry_s.contains("C11_NO_CRYPTO")
    {
        return Err(format!(
            "native inspect-wave crypto_leaf unexpected ({:?}): {}",
            cry.status.code(),
            crate::verify::sanitize_stderr_snippet(cry_s.as_bytes())
        ));
    }
    let bad = Command::new(bin_path)
        .args(["inspect-wave", "--stem", "rules"])
        .arg(&rules)
        .output()
        .map_err(|e| format!("Failed spawning native inspect-wave missing --json: {e}"))?;
    if bad.status.code() != Some(3) {
        return Err(format!(
            "native inspect-wave without --json exited {:?}, expected 3.",
            bad.status.code()
        ));
    }
    Ok(())
}

fn run_map_trap_case(
    bin: &Path,
    args: &[&str],
    expected_code: i32,
    expected_stdout: Option<&str>,
    label: &str,
) -> Result<String, String> {
    let out = Command::new(bin)
        .args(args)
        .output()
        .map_err(|e| format!("Failed spawning {label}: {e}"))?;
    if out.status.code() != Some(expected_code) {
        return Err(format!(
            "{label} exited {:?}, expected {expected_code}: {}",
            out.status.code(),
            crate::verify::sanitize_stderr_snippet(&out.stderr)
        ));
    }
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    if let Some(exp) = expected_stdout
        && stdout.trim() != exp
    {
        return Err(format!(
            "{label} stdout mismatch: got {:?}, expected {:?}",
            stdout.trim(),
            exp
        ));
    }
    Ok(stdout)
}

fn smoke_test_native_map_trap(bin_path: &Path, oracle_bin: Option<&Path>) -> Result<(), String> {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp = std::env::temp_dir().join(format!(
        "sn-xtask-native-map-trap-{}-{nanos}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&tmp);
    crate::ensure_safe_dir_nofollow(&tmp)?;

    let res = (|| -> Result<(), String> {
        let c11_map = tmp.join("mod.map.yaml");
        crate::write_atomic_nofollow(
            &c11_map,
            b"schema_version: 2\nprofile: \"host\"\ntrap_sink: \"abort\"\nfile: \"src/mod.sn\"\nentries:\n  - fn_path: \"div_fn\"\n    c_symbol: \"sn_div\"\n    line: 4\n    col: 1\n    c_start_line: 10\n    c_end_line: 30\n    body_hash: \"h_outer\"\n  - fn_path: \"div_fn@inner\"\n    c_symbol: \"sn_div_inner\"\n    line: 7\n    col: 5\n    c_start_line: 14\n    c_end_line: 18\n    body_hash: \"h_inner\"\ntrap_sites:\n  - mod_tag_24: 1\n    fn_tag_24: 2\n    local_idx: 0\n    fault_kind_word: 0x12345604\n    site_id: 0x00000001\n    fault_kind: 4\n    file: \"src/mod.sn\"\n    line: 7\n    col: 5\n    fn_name: \"div_fn\"\n    body_hash: \"h_inner\"\n  - mod_tag_24: 1\n    fn_tag_24: 2\n    local_idx: 1\n    fault_kind_word: 0x12345605\n    site_id: 0x00000001\n    fault_kind: 5\n    file: \"src/mod.sn\"\n    line: 8\n    col: 5\n    fn_name: \"div_fn\"\n    body_hash: \"h_inner\"\n  - mod_tag_24: 1\n    fn_tag_24: 3\n    local_idx: 0\n    fault_kind_word: 0xABCDEF00\n    site_id: 0x00000009\n    fault_kind: 0\n    file: \"src/mod.sn\"\n    line: 12\n    col: 3\n    fn_name: \"wild_fn\"\n    body_hash: \"h_wild\"\n",
        )?;
        let c11_s = c11_map.to_string_lossy().into_owned();
        let wasm_map = tmp.join("mod.wasm.map.yaml");
        crate::write_atomic_nofollow(
            &wasm_map,
            b"schema_version: 1\ntarget: \"wasm32-wasi-0.3\"\nfile: \"src/mod.sn\"\nentries:\n  - fn_path: \"add_fn\"\n    wasm_export: \"sn_add\"\n    wasm_func_index: 3\n    wasm_code_offset: 10\n    wasm_code_len: 8\n    line: 20\n    col: 2\n    body_hash: \"h_wasm\"\n",
        )?;
        let wasm_s = wasm_map.to_string_lossy().into_owned();
        let map_dir = tmp.join("maps");
        crate::ensure_safe_dir_nofollow(&map_dir)?;
        crate::write_atomic_nofollow(
            &map_dir.join("a.map.yaml"),
            fs::read(&c11_map).map_err(|e| e.to_string())?.as_slice(),
        )?;
        let dir_s = map_dir.to_string_lossy().into_owned();

        let cases: &[(&[&str], &str, &str)] = &[
            (
                &["map-trap", "--map", &c11_s, "--symbol", "sn_div"],
                "file=src/mod.sn line=4 col=1 fn_path=div_fn body_hash=h_outer",
                "c11 --symbol",
            ),
            (
                &["map-trap", "--map", &c11_s, "--symbol", "_sn_div"],
                "file=src/mod.sn line=4 col=1 fn_path=div_fn body_hash=h_outer",
                "c11 --symbol leading underscore",
            ),
            (
                &["map-trap", "--map", &c11_s, "--line", "15"],
                "file=src/mod.sn line=7 col=5 fn_path=div_fn@inner body_hash=h_inner",
                "c11 --line narrowest",
            ),
            (
                &["map-trap", "--map", &wasm_s, "--symbol", "sn_add"],
                "file=src/mod.sn line=20 col=2 fn_path=add_fn wasm_func_index=3 body_hash=h_wasm",
                "wasm --symbol",
            ),
            (
                &["map-trap", "--map", &wasm_s, "--func-index", "3"],
                "file=src/mod.sn line=20 col=2 fn_path=add_fn wasm_func_index=3 body_hash=h_wasm",
                "wasm --func-index",
            ),
            (
                &["map-trap", "--map", &wasm_s, "--wasm-offset", "12"],
                "file=src/mod.sn line=20 col=2 fn_path=add_fn wasm_func_index=3 body_hash=h_wasm",
                "wasm --wasm-offset",
            ),
            (
                &[
                    "map-trap",
                    "--map-dir",
                    &dir_s,
                    "--fault",
                    "0x12345604",
                    "--site",
                    "0x00000001",
                ],
                "src/mod.sn:7:5 fn=div_fn fault=DivByZero site=0x00000001 body_hash=h_inner",
                "map-dir DivByZero",
            ),
            (
                &[
                    "map-trap",
                    "--map-dir",
                    &dir_s,
                    "--fault",
                    "0x12345605",
                    "--site",
                    "0x00000001",
                ],
                "src/mod.sn:8:5 fn=div_fn fault=DivOverflow site=0x00000001 body_hash=h_inner",
                "map-dir DivOverflow",
            ),
            (
                &[
                    "map-trap",
                    "--map-dir",
                    &dir_s,
                    "--fault",
                    "0xABCDEF07",
                    "--site",
                    "0x00000009",
                ],
                "src/mod.sn:12:3 fn=wild_fn fault=Bounds site=0x00000009 body_hash=h_wild",
                "map-dir wildcard fault_kind",
            ),
        ];
        for (args, expected, label) in cases {
            let native_out = run_map_trap_case(bin_path, args, 0, Some(expected), label)?;
            if let Some(oracle) = oracle_bin {
                let oracle_out = run_map_trap_case(oracle, args, 0, Some(expected), label)?;
                if native_out != oracle_out {
                    return Err(format!("map-trap oracle mismatch on {label}"));
                }
            }
        }

        // Fail-closed usage/hex/fault checks.
        let _ = run_map_trap_case(
            bin_path,
            &["map-trap", "--map", &c11_s, "--map-dir", &dir_s],
            3,
            None,
            "map + map-dir",
        )?;
        let _ = run_map_trap_case(
            bin_path,
            &["map-trap", "--map", &c11_s, "--line", "1", "--line", "2"],
            3,
            None,
            "duplicate flag",
        )?;
        let _ = run_map_trap_case(
            bin_path,
            &[
                "map-trap",
                "--map-dir",
                &dir_s,
                "--fault",
                "not_hex",
                "--site",
                "0x1",
            ],
            3,
            None,
            "bad hex",
        )?;
        let _ = run_map_trap_case(
            bin_path,
            &[
                "map-trap",
                "--map-dir",
                &dir_s,
                "--fault",
                "0x123456FF",
                "--site",
                "0x00000001",
            ],
            1,
            None,
            "unknown fault",
        )?;

        // Mixed profile, duplicate mod_tag_24, and duplicate (mod_tag_24, fn_tag_24).
        for (name, body, label) in [
            (
                "mixed_profile",
                b"schema_version: 2\nprofile: \"rp2350\"\ntrap_sink: \"abort\"\nfile: \"src/b.sn\"\nentries:\ntrap_sites:\n".as_slice(),
                "mixed profile",
            ),
            (
                "dup_mod_tag",
                b"schema_version: 2\nprofile: \"host\"\ntrap_sink: \"abort\"\nfile: \"src/b.sn\"\nentries:\ntrap_sites:\n  - mod_tag_24: 1\n    fn_tag_24: 9\n    local_idx: 0\n    fault_kind_word: 0x00000104\n    site_id: 0x00000001\n    fault_kind: 4\n    file: \"src/b.sn\"\n    line: 1\n    col: 1\n    fn_name: \"b\"\n    body_hash: \"hb\"\n".as_slice(),
                "duplicate mod_tag_24",
            ),
            (
                "dup_fn_tag",
                b"schema_version: 2\nprofile: \"host\"\ntrap_sink: \"abort\"\nfile: \"src/mod.sn\"\nentries:\ntrap_sites:\n  - mod_tag_24: 1\n    fn_tag_24: 2\n    local_idx: 0\n    fault_kind_word: 0x00000104\n    site_id: 0x00000002\n    fault_kind: 4\n    file: \"src/mod.sn\"\n    line: 1\n    col: 1\n    fn_name: \"other_fn\"\n    body_hash: \"ho\"\n".as_slice(),
                "duplicate fn_tag_24",
            ),
        ] {
            let bad_dir = tmp.join(name);
            crate::ensure_safe_dir_nofollow(&bad_dir)?;
            crate::write_atomic_nofollow(
                &bad_dir.join("a.map.yaml"),
                fs::read(&c11_map).map_err(|e| e.to_string())?.as_slice(),
            )?;
            crate::write_atomic_nofollow(&bad_dir.join("b.map.yaml"), body)?;
            let bad_s = bad_dir.to_string_lossy().into_owned();
            let _ = run_map_trap_case(
                bin_path,
                &[
                    "map-trap",
                    "--map-dir",
                    &bad_s,
                    "--fault",
                    "0x12345604",
                    "--site",
                    "0x00000001",
                ],
                1,
                None,
                label,
            )?;
        }

        // K-INV-12 plain and ANSI-obfuscated secret maps fail closed.
        let secret_plain = tmp.join("secret_plain.map.yaml");
        crate::write_atomic_nofollow(
            &secret_plain,
            b"schema_version: 2\nfile: \"Bearer topsecret\"\nentries:\n",
        )?;
        let sp_s = secret_plain.to_string_lossy().into_owned();
        let _ = run_map_trap_case(
            bin_path,
            &["map-trap", "--map", &sp_s, "--symbol", "x"],
            1,
            None,
            "K-INV-12 plain",
        )?;
        let secret_ansi = tmp.join("secret_ansi.map.yaml");
        crate::write_atomic_nofollow(
            &secret_ansi,
            b"schema_version: 2\nfile: \"sk-a\x1b[31mnt-secret\"\nentries:\n",
        )?;
        let sa_s = secret_ansi.to_string_lossy().into_owned();
        let _ = run_map_trap_case(
            bin_path,
            &["map-trap", "--map", &sa_s, "--symbol", "x"],
            1,
            None,
            "K-INV-12 ansi",
        )?;

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let sym_map = tmp.join("sym.map.yaml");
            symlink(&c11_map, &sym_map).map_err(|e| e.to_string())?;
            let sm_s = sym_map.to_string_lossy().into_owned();
            let _ = run_map_trap_case(
                bin_path,
                &["map-trap", "--map", &sm_s, "--symbol", "sn_div"],
                3,
                None,
                "symlink --map",
            )?;
            let sym_dir = tmp.join("sym_maps");
            symlink(&map_dir, &sym_dir).map_err(|e| e.to_string())?;
            let sd_s = sym_dir.to_string_lossy().into_owned();
            let _ = run_map_trap_case(
                bin_path,
                &[
                    "map-trap",
                    "--map-dir",
                    &sd_s,
                    "--fault",
                    "0x12345604",
                    "--site",
                    "0x00000001",
                ],
                3,
                None,
                "symlink --map-dir",
            )?;
        }
        Ok(())
    })();
    let _ = fs::remove_dir_all(&tmp);
    res
}

fn json_raw_field<'a>(json: &'a str, key: &str) -> Option<&'a str> {
    let needle = format!("\"{key}\":");
    let start = json.find(&needle)? + needle.len();
    let rest = &json[start..];
    let end = rest.find([',', '}']).unwrap_or(rest.len());
    Some(rest[..end].trim())
}

fn smoke_test_native_budget(
    repo_root: &Path,
    bin_path: &Path,
    oracle_bin: Option<&Path>,
) -> Result<(), String> {
    let rules = repo_root.join("wave1/lint/rules.sn");
    let rules_s = rules.to_string_lossy().into_owned();
    let out = run_map_trap_case(bin_path, &["budget", &rules_s], 0, None, "budget rules.sn")?;
    for needle in [
        "\"schema_version\":1",
        "\"file_count\":1",
        "\"no_trap_fns\":10",
        "\"stack_bounded\":true",
        "\"within_budget\":true",
    ] {
        if !out.contains(needle) {
            return Err(format!("native budget rules.sn missing {needle}: {out}"));
        }
    }
    if let Some(oracle) = oracle_bin {
        let o_out = run_map_trap_case(oracle, &["budget", &rules_s], 0, None, "oracle budget")?;
        for key in [
            "total_loc",
            "total_bytes",
            "total_estimated_tokens",
            "total_struct_bytes",
            "total_frame_bytes",
            "max_fn_frame_bytes",
            "no_trap_fns",
            "requires_guard_fns",
            "max_stack_path_bytes",
            "stack_bounded",
            "within_budget",
        ] {
            let nv = json_raw_field(&out, key);
            let ov = json_raw_field(&o_out, key);
            if nv != ov {
                return Err(format!(
                    "budget oracle mismatch for '{key}': native={nv:?}, oracle={ov:?}"
                ));
            }
        }
    }
    let sharbh = repo_root.join("stdlib/sharbh-core/sn.toml");
    let sharbh_s = sharbh.to_string_lossy().into_owned();
    let pkg_out = run_map_trap_case(
        bin_path,
        &["budget", &sharbh_s],
        0,
        None,
        "budget sharbh-core",
    )?;
    if !pkg_out.contains("\"within_budget\":true") {
        return Err(format!("native budget sharbh-core unexpected: {pkg_out}"));
    }

    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp = std::env::temp_dir().join(format!(
        "sn-xtask-native-budget-{}-{nanos}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&tmp);
    crate::ensure_safe_dir_nofollow(&tmp)?;
    let res = (|| -> Result<(), String> {
        let a_sn = tmp.join("a.sn");
        let b_sn = tmp.join("b.sn");
        let rec_sn = tmp.join("rec.sn");
        let mut_sn = tmp.join("mutual.sn");
        crate::write_atomic_nofollow(&a_sn, b"pub fn a() -> U64 ! {} { let x: U64 = 1\n x }\n")?;
        crate::write_atomic_nofollow(&b_sn, b"pub fn b() -> U64 ! {} { 2 }\n")?;
        crate::write_atomic_nofollow(
            &rec_sn,
            b"pub fn r(n: U64) -> U64 ! {} { if n == 0 { 0 } else { r(n - 1) } }\n",
        )?;
        crate::write_atomic_nofollow(
            &mut_sn,
            b"pub fn p(n: U64) -> U64 ! {} { if n == 0 { 0 } else { q(n - 1) } }\npub fn q(n: U64) -> U64 ! {} { if n == 0 { 1 } else { p(n - 1) } }\n",
        )?;
        let a_s = a_sn.to_string_lossy().into_owned();
        let b_s = b_sn.to_string_lossy().into_owned();
        let rec_s = rec_sn.to_string_lossy().into_owned();
        let mut_s = mut_sn.to_string_lossy().into_owned();

        let multi = run_map_trap_case(bin_path, &["budget", &a_s, &b_s], 0, None, "budget multi")?;
        if !multi.contains("\"file_count\":2") || !multi.contains("\"total_frame_bytes\":8") {
            return Err(format!("native budget multi unexpected: {multi}"));
        }
        let _ = run_map_trap_case(
            bin_path,
            &["budget", "--max-frame-bytes", "8", &a_s],
            0,
            None,
            "budget max-frame pass",
        )?;
        let mf_fail = run_map_trap_case(
            bin_path,
            &["budget", "--max-frame-bytes", "4", &a_s],
            1,
            None,
            "budget max-frame fail",
        )?;
        if !mf_fail.contains("\"within_budget\":false") {
            return Err(format!("budget max-frame fail missing false: {mf_fail}"));
        }
        let _ = run_map_trap_case(
            bin_path,
            &["budget", "--max-sram-bytes", "8", &a_s],
            0,
            None,
            "budget max-sram pass",
        )?;
        let _ = run_map_trap_case(
            bin_path,
            &["budget", "--max-sram-bytes", "4", &a_s],
            1,
            None,
            "budget max-sram fail",
        )?;

        let rec_host = run_map_trap_case(bin_path, &["budget", &rec_s], 0, None, "budget rec")?;
        if !rec_host.contains("\"stack_bounded\":false")
            || !rec_host.contains("\"recursive_sccs\":[[\"r\"]]")
        {
            return Err(format!("native budget rec unexpected: {rec_host}"));
        }
        let _ = run_map_trap_case(
            bin_path,
            &["budget", "--max-frame-bytes", "1024", &rec_s],
            1,
            None,
            "budget rec limit",
        )?;
        let mut_host = run_map_trap_case(bin_path, &["budget", &mut_s], 0, None, "budget mutual")?;
        if !mut_host.contains("\"stack_bounded\":false")
            || !mut_host.contains("\"recursive_sccs\":[[\"p\",\"q\"]]")
        {
            return Err(format!("native budget mutual unexpected: {mut_host}"));
        }
        let mcu_rec = Command::new(bin_path)
            .args(["budget", "--profile", "rp2350", &rec_s])
            .output()
            .map_err(|e| format!("Failed spawning budget rp2350 rec: {e}"))?;
        if mcu_rec.status.code() != Some(1)
            || !String::from_utf8_lossy(&mcu_rec.stderr).contains("MCU_REC")
        {
            return Err(format!(
                "native budget rp2350 rec unexpected ({:?}): {}",
                mcu_rec.status.code(),
                crate::verify::sanitize_stderr_snippet(&mcu_rec.stderr)
            ));
        }

        // Fail-closed CLI validation.
        for bad_args in [
            ["budget", "--json", "--json", &a_s].as_slice(),
            &["budget", "--profile", "host", "--profile", "host", &a_s],
            &[
                "budget",
                "--max-frame-bytes",
                "1",
                "--max-frame-bytes",
                "2",
                &a_s,
            ],
            &["budget", "--max-frame-bytes", "01", &a_s],
            &["budget", "bad\u{202E}.sn"],
        ] {
            let _ = run_map_trap_case(bin_path, bad_args, 3, None, "budget bad arg")?;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let sym = tmp.join("sym.sn");
            symlink(&a_sn, &sym).map_err(|e| e.to_string())?;
            let sym_s = sym.to_string_lossy().into_owned();
            let _ = run_map_trap_case(bin_path, &["budget", &sym_s], 3, None, "budget symlink")?;
        }
        Ok(())
    })();
    let _ = fs::remove_dir_all(&tmp);
    res
}

fn smoke_test_native_graph(
    repo_root: &Path,
    bin_path: &Path,
    oracle_bin: Option<&Path>,
) -> Result<(), String> {
    let rules = repo_root.join("wave1/lint/rules.sn");
    let rules_s = rules.to_string_lossy().into_owned();
    let out = run_map_trap_case(bin_path, &["graph", &rules_s], 0, None, "graph rules.sn")?;
    let out_j = run_map_trap_case(
        bin_path,
        &["graph", "--json", &rules_s],
        0,
        None,
        "graph --json rules.sn",
    )?;
    if out != out_j {
        return Err("native graph and graph --json outputs differ on rules.sn".to_owned());
    }
    if let Some(oracle) = oracle_bin {
        let o_out = run_map_trap_case(oracle, &["graph", &rules_s], 0, None, "oracle graph")?;
        if out != o_out {
            return Err(format!(
                "graph oracle mismatch on rules.sn:\nnative={out}\noracle={o_out}"
            ));
        }
    }

    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp = std::env::temp_dir().join(format!(
        "sn-xtask-native-graph-smoke-{}-{nanos}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&tmp);
    let res = (|| -> Result<(), String> {
        crate::ensure_safe_dir_nofollow(&tmp)?;
        let fx = tmp.join("fixture.sn");
        crate::write_atomic_nofollow(
            &fx,
            b"pub struct Packet {\n\
    tag: U8,\n\
    id: U64,\n\
    len: U32,\n\
}\n\
pub enum Mode {\n\
    Idle,\n\
    Busy,\n\
}\n\
pub extern fn io_tick(x: U32) -> U32 ! {Io}\n\
@no_trap\n\
pub fn pure_xor(a: U32, b: U32) -> U32 ! {} {\n\
    a ^ b\n\
}\n\
pub fn guarded_id(x: U32) -> U32 ! {}\n\
    requires x < 100 else 0\n\
{\n\
    x\n\
}\n\
pub fn driver(x: U32) -> U32 ! {Io} {\n\
    let a = pure_xor(x, 1)\n\
    let b = io_tick(a)\n\
    pure_xor(b, 2)\n\
}\n",
        )?;
        let fx_s = fx.to_string_lossy().into_owned();
        let fx_out = run_map_trap_case(bin_path, &["graph", &fx_s], 0, None, "graph fixture")?;
        for needle in [
            "\"schema_version\":1",
            "\"abi_version\":1",
            "\"no_trap_fns\":1",
            "\"requires_guard_fns\":1",
            "\"has_yield\":true",
            "\"is_no_trap\":true",
            "\"effects\":[\"Io\"]",
            "\"edges\":[[\"driver\",\"pure_xor\"],[\"driver\",\"io_tick\"],[\"driver\",\"pure_xor\"]]",
        ] {
            if !fx_out.contains(needle) {
                return Err(format!("native graph fixture missing {needle}: {fx_out}"));
            }
        }
        if let Some(oracle) = oracle_bin {
            let o_fx =
                run_map_trap_case(oracle, &["graph", &fx_s], 0, None, "oracle graph fixture")?;
            if fx_out != o_fx {
                return Err(format!(
                    "graph oracle mismatch on fixture:\nnative={fx_out}\noracle={o_fx}"
                ));
            }
        }

        let bad_sn = tmp.join("bad.sn");
        crate::write_atomic_nofollow(&bad_sn, b"pub fn broken( -> U32 ! {} { 0 }\n")?;
        let bad_s = bad_sn.to_string_lossy().into_owned();
        let _ = run_map_trap_case(bin_path, &["graph", &bad_s], 1, None, "graph bad syntax")?;
        for bad_args in [
            ["graph"].as_slice(),
            &["graph", "--json", "--json", &fx_s],
            &["graph", "--bogus", &fx_s],
            &["graph", &fx_s, &fx_s],
            &["graph", "bad\u{202E}.sn"],
        ] {
            let _ = run_map_trap_case(bin_path, bad_args, 3, None, "graph bad arg")?;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let sym = tmp.join("sym.sn");
            symlink(&fx, &sym).map_err(|e| e.to_string())?;
            let sym_s = sym.to_string_lossy().into_owned();
            let _ = run_map_trap_case(bin_path, &["graph", &sym_s], 3, None, "graph symlink")?;
        }
        Ok(())
    })();
    let _ = fs::remove_dir_all(&tmp);
    res
}

fn smoke_test_native_graph_store(bin_path: &Path, oracle_bin: Option<&Path>) -> Result<(), String> {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp = std::env::temp_dir().join(format!(
        "sn-xtask-native-gstore-smoke-{}-{nanos}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&tmp);
    let res = (|| -> Result<(), String> {
        crate::ensure_safe_dir_nofollow(&tmp)?;
        let fx = tmp.join("fixture.sn");
        let depot = tmp.join("depot");
        let out_dir = tmp.join("exported");
        let o_depot = tmp.join("oracle_depot");
        let fx_src = b"pub struct Packet {\n\
    tag: U8,\n\
    len: U32,\n\
}\n\
pub enum Mode {\n\
    Idle,\n\
    Busy,\n\
}\n\
pub fn guarded(x: U32) -> U32 ! {}\n\
    requires x < 100 else 0\n\
{\n\
    x\n\
}\n";
        crate::write_atomic_nofollow(&fx, fx_src)?;
        let fx_s = fx.to_string_lossy().into_owned();
        let d_s = depot.to_string_lossy().into_owned();
        let out_s = out_dir.to_string_lossy().into_owned();

        let idx_out = run_map_trap_case(
            bin_path,
            &["graph", "index", "--depot-dir", &d_s, &fx_s],
            0,
            None,
            "graph index",
        )?;
        if !idx_out.starts_with("indexed root=") || !idx_out.contains("nodes=") {
            return Err(format!("unexpected graph index stdout: {idx_out}"));
        }
        let exp_sn = run_map_trap_case(
            bin_path,
            &["graph", "export", "--depot-dir", &d_s, "--format", "sn"],
            0,
            None,
            "graph export sn",
        )?;
        let exp_git = run_map_trap_case(
            bin_path,
            &["graph", "export", "--depot-dir", &d_s, "--format", "git"],
            0,
            None,
            "graph export git",
        )?;
        if !exp_git.starts_with("--- /dev/null\n+++ b/fixture.sn\n@@ -0,0 +1,") {
            return Err(format!("unexpected graph export git stdout: {exp_git}"));
        }
        let _ = run_map_trap_case(
            bin_path,
            &["graph", "export", "--depot-dir", &d_s, "--out-dir", &out_s],
            0,
            None,
            "graph export --out-dir",
        )?;
        let exp_file = out_dir.join("fixture.sn");
        let exp_file_s = exp_file.to_string_lossy().into_owned();
        let imp_out = run_map_trap_case(
            bin_path,
            &[
                "graph",
                "import",
                "--depot-dir",
                &d_s,
                "--check",
                &exp_file_s,
            ],
            0,
            None,
            "graph import --check",
        )?;
        if !imp_out.starts_with("OK: graph import --check root=") {
            return Err(format!("unexpected graph import stdout: {imp_out}"));
        }

        if let Some(oracle) = oracle_bin {
            let od_s = o_depot.to_string_lossy().into_owned();
            let _ = run_map_trap_case(
                oracle,
                &["graph", "index", "--depot-dir", &od_s, &fx_s],
                0,
                None,
                "oracle graph index",
            )?;
            let o_sn = run_map_trap_case(
                oracle,
                &["graph", "export", "--depot-dir", &od_s, "--format", "sn"],
                0,
                None,
                "oracle graph export sn (oracle shard)",
            )?;
            let n_from_o_sn = run_map_trap_case(
                bin_path,
                &["graph", "export", "--depot-dir", &od_s, "--format", "sn"],
                0,
                None,
                "native graph export sn (oracle shard)",
            )?;
            if n_from_o_sn != o_sn {
                return Err("oracle->native graph export sn mismatch".to_owned());
            }
            let o_git = run_map_trap_case(
                oracle,
                &["graph", "export", "--depot-dir", &od_s, "--format", "git"],
                0,
                None,
                "oracle graph export git (oracle shard)",
            )?;
            let n_from_o_git = run_map_trap_case(
                bin_path,
                &["graph", "export", "--depot-dir", &od_s, "--format", "git"],
                0,
                None,
                "native graph export git (oracle shard)",
            )?;
            if n_from_o_git != o_git {
                return Err("oracle->native graph export git mismatch".to_owned());
            }
            let o_from_n_sn = run_map_trap_case(
                oracle,
                &["graph", "export", "--depot-dir", &d_s, "--format", "sn"],
                0,
                None,
                "oracle graph export sn (native shard)",
            )?;
            if o_from_n_sn != exp_sn {
                return Err("native->oracle graph export sn mismatch".to_owned());
            }
            let o_from_n_git = run_map_trap_case(
                oracle,
                &["graph", "export", "--depot-dir", &d_s, "--format", "git"],
                0,
                None,
                "oracle graph export git (native shard)",
            )?;
            if o_from_n_git != exp_git {
                return Err("native->oracle graph export git mismatch".to_owned());
            }
        }

        // Mutated .sn drift -> exit 1.
        let drifted = tmp.join("fixture.sn");
        crate::write_atomic_nofollow(&drifted, b"pub fn guarded(x: U32) -> U32 ! {} { x + 1 }\n")?;
        let _ = run_map_trap_case(
            bin_path,
            &["graph", "import", "--depot-dir", &d_s, "--check", &fx_s],
            1,
            None,
            "graph import drift",
        )?;

        // BiDi Trojan Source -> exit 1.
        let bidi = tmp.join("bidi.sn");
        crate::write_atomic_nofollow(&bidi, "pub fn bad\u{202E}() -> U32 ! {} { 0 }\n".as_bytes())?;
        let bidi_s = bidi.to_string_lossy().into_owned();
        let _ = run_map_trap_case(
            bin_path,
            &["graph", "index", "--depot-dir", &d_s, &bidi_s],
            1,
            None,
            "graph index bidi",
        )?;

        // Corrupted shards -> exit 3.
        let shard_raw = fs::read_to_string(depot.join("graph-v1.shard"))
            .map_err(|e| format!("read shard failed: {e}"))?;
        for (tampered, label) in [
            (
                shard_raw.replace("schema_ver=1", "schema_ver=+1"),
                "graph export bad schema_ver",
            ),
            (
                shard_raw.replace("schema_ver=1", "schema_ver=01"),
                "graph export leading-zero schema_ver",
            ),
            (
                shard_raw.replace("|fixture.sn|", "|fix%0Ature.sn|"),
                "graph export newline escape source_path",
            ),
            (
                shard_raw.replacen("||||", "|BogusEff|||", 1),
                "graph export invalid effect",
            ),
            (
                shard_raw.replacen("||||", "|,|||", 1),
                "graph export empty csv item",
            ),
        ] {
            if tampered == shard_raw {
                return Err(format!("tamper rule had no effect for {label}"));
            }
            let bad_depot = tmp.join(format!("bad_{}", label.replace(' ', "_")));
            crate::ensure_safe_dir_nofollow(&bad_depot)?;
            let bad_d_s = bad_depot.to_string_lossy().into_owned();
            crate::write_atomic_nofollow(&bad_depot.join("graph-v1.shard"), tampered.as_bytes())?;
            let _ = run_map_trap_case(
                bin_path,
                &["graph", "export", "--depot-dir", &bad_d_s],
                3,
                None,
                label,
            )?;
        }

        // CLI argument validation errors -> exit 3.
        for bad_args in [
            ["graph", "import", "--depot-dir", &d_s, &exp_file_s].as_slice(),
            &[
                "graph",
                "index",
                "--depot-dir",
                &d_s,
                "--depot-dir",
                &d_s,
                &fx_s,
            ],
            &["graph", "index", "--bogus", &fx_s],
            &["graph", "index", "--depot-dir", " -bad", &fx_s],
            &["graph", "export", "--depot-dir", &d_s, "--format", "yaml"],
            &[
                "graph",
                "export",
                "--depot-dir",
                &d_s,
                "--out-dir",
                "dir/ /out",
            ],
            &[
                "graph",
                "import",
                "--check",
                "--check",
                "--depot-dir",
                &d_s,
                &exp_file_s,
            ],
            &["graph", "index", "--depot-dir", " depot ", &fx_s],
            &[
                "graph",
                "export",
                "--depot-dir",
                &d_s,
                "--out-dir",
                r"dir/sub\out",
            ],
            &[
                "graph",
                "export",
                "--depot-dir",
                &d_s,
                "--out-dir",
                "../escape",
            ],
        ] {
            let _ = run_map_trap_case(bin_path, bad_args, 3, None, "graph store bad arg")?;
        }
        let sec_depot = tmp.join("ghp_canary123456");
        let sec_d_s = sec_depot.to_string_lossy().into_owned();
        let sec_out = run_map_trap_case(
            bin_path,
            &["graph", "index", "--depot-dir", &sec_d_s, &fx_s],
            0,
            None,
            "graph index K-INV-12 shard_path",
        )?;
        if sec_out.contains("ghp_canary123456") || !sec_out.contains("[REDACTED:K-INV-12]") {
            return Err(format!("graph index K-INV-12 redaction failed: {sec_out}"));
        }
        let bad_csv_depot = tmp.join("bad_csv_depot");
        crate::ensure_safe_dir_nofollow(&bad_csv_depot)?;
        let bad_csv_s = bad_csv_depot.to_string_lossy().into_owned();
        let bad_csv_shard = format!(
            "SRX-GRAPH-V1\nschema_ver=1\nroot_blake3={}\nnode_count=1\nnode|{}|Fn|f|f.sn|||||nothex\n",
            "0".repeat(64),
            "1".repeat(64)
        );
        crate::write_atomic_nofollow(
            &bad_csv_depot.join("graph-v1.shard"),
            bad_csv_shard.as_bytes(),
        )?;
        let _ = run_map_trap_case(
            bin_path,
            &["graph", "export", "--depot-dir", &bad_csv_s],
            3,
            None,
            "graph export non-hex parent",
        )?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let sym_depot = tmp.join("sym_depot");
            symlink(&depot, &sym_depot).map_err(|e| e.to_string())?;
            let sd_s = sym_depot.to_string_lossy().into_owned();
            let sd_nested = sym_depot.join("nested").to_string_lossy().into_owned();
            let _ = run_map_trap_case(
                bin_path,
                &["graph", "export", "--depot-dir", &sd_s],
                3,
                None,
                "graph export symlink depot",
            )?;
            let _ = run_map_trap_case(
                bin_path,
                &["graph", "export", "--depot-dir", &sd_nested],
                3,
                None,
                "graph export symlink ancestor depot",
            )?;
            let sym_out = tmp.join("sym_out");
            symlink(&out_dir, &sym_out).map_err(|e| e.to_string())?;
            let so_s = sym_out.to_string_lossy().into_owned();
            let _ = run_map_trap_case(
                bin_path,
                &["graph", "export", "--depot-dir", &d_s, "--out-dir", &so_s],
                3,
                None,
                "graph export symlink out-dir",
            )?;
            let sym_sub_s = sym_out.join("sub").to_string_lossy().into_owned();
            let _ = run_map_trap_case(
                bin_path,
                &[
                    "graph",
                    "export",
                    "--depot-dir",
                    &d_s,
                    "--out-dir",
                    &sym_sub_s,
                ],
                3,
                None,
                "graph export symlink out-dir ancestor",
            )?;
        }
        Ok(())
    })();
    let _ = fs::remove_dir_all(&tmp);
    res
}

fn smoke_test_native_core_cli(repo_root: &Path, bin_path: &Path) -> Result<(), String> {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp = std::env::temp_dir().join(format!(
        "sn-xtask-native-core-cli-{}-{nanos}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&tmp);
    let res = (|| -> Result<(), String> {
        crate::ensure_safe_dir_nofollow(&tmp)?;
        let math_s = repo_root
            .join("stdlib/sn-base/src/math.sn")
            .to_string_lossy()
            .into_owned();
        let rules_s = repo_root
            .join("wave1/lint/rules.sn")
            .to_string_lossy()
            .into_owned();
        let cache_s = tmp.join("cache").to_string_lossy().into_owned();
        let _ = run_map_trap_case(
            bin_path,
            &[
                "check",
                "--profile=host",
                "--no-diag-cap",
                "--max-diagnostics=8",
                "--cache-dir",
                &cache_s,
                &math_s,
                &rules_s,
            ],
            0,
            None,
            "core check multi-file",
        )?;

        let bad_sn = tmp.join("bad.sn");
        crate::write_atomic_nofollow(&bad_sn, b"pub fn broken( -> U32 ! {} { 0 }\n")?;
        let bad_s = bad_sn.to_string_lossy().into_owned();
        let bad_out = run_map_trap_case(
            bin_path,
            &["check", "--json", &bad_s],
            7,
            None,
            "core check --json error",
        )?;
        if !bad_out.contains("\"schema_version\":1") || !bad_out.contains("\"handle\":\"@file\"") {
            return Err(format!("unexpected check --json stdout: {bad_out}"));
        }

        let fx = tmp.join("fixture.sn");
        crate::write_atomic_nofollow(&fx, b"pub fn add_one(x: U32) -> U32 ! {} { x + 1 }\n")?;
        let fx_s = fx.to_string_lossy().into_owned();
        let out_dir = tmp.join("out");
        let abi_dir = tmp.join("abi");
        let out_s = out_dir.to_string_lossy().into_owned();
        let abi_s = abi_dir.to_string_lossy().into_owned();
        let _ = run_map_trap_case(
            bin_path,
            &[
                "emit-c11",
                "--out-dir",
                &out_s,
                "--abi-dir",
                &abi_s,
                "--contracts=trap",
                "--trap-sink=platform",
                "--emit-trap-shim",
                "--debug-info",
                &fx_s,
            ],
            0,
            None,
            "core emit-c11 --out-dir",
        )?;
        let map_raw = fs::read_to_string(out_dir.join("fixture.map.yaml"))
            .map_err(|e| format!("read fixture.map.yaml: {e}"))?;
        if !map_raw.contains("schema_version: 2")
            || !map_raw.contains("entries:")
            || !map_raw.contains("trap_sites:")
        {
            return Err(format!("unexpected fixture.map.yaml: {map_raw}"));
        }
        let h_raw = fs::read_to_string(abi_dir.join("fixture.h"))
            .map_err(|e| format!("read fixture.h: {e}"))?;
        if !h_raw.contains("SRX_ABI_VERSION") {
            return Err("fixture.h missing SRX_ABI_VERSION".to_owned());
        }
        let shim_raw = fs::read_to_string(out_dir.join("sn_trap_runtime.c"))
            .map_err(|e| format!("read sn_trap_runtime.c: {e}"))?;
        if !shim_raw.contains("sn_platform_trap") {
            return Err("sn_trap_runtime.c missing sn_platform_trap".to_owned());
        }

        let pkg_manifest = repo_root
            .join("compiler/srx-sn/sn.toml")
            .to_string_lossy()
            .into_owned();
        let pout_dir = tmp.join("pkg_out");
        let pabi_dir = tmp.join("pkg_abi");
        let pout_s = pout_dir.to_string_lossy().into_owned();
        let pabi_s = pabi_dir.to_string_lossy().into_owned();
        let _ = run_map_trap_case(
            bin_path,
            &[
                "pkg-emit-c11",
                "--profile=host",
                "--locked",
                "--out-dir",
                &pout_s,
                "--abi-dir",
                &pabi_s,
                "--contracts",
                "erase",
                "--emit-trap-shim",
                "--export-roots=srx_sn_compiler_self_check",
                &pkg_manifest,
            ],
            0,
            None,
            "core pkg-emit-c11 full flags",
        )?;
        for expected in [
            pout_dir.join("srx_sn_compiler.c"),
            pout_dir.join("srx_sn_compiler.map.yaml"),
            pabi_dir.join("srx_sn_compiler.h"),
            pout_dir.join("sn_trap_runtime.c"),
        ] {
            if !expected.is_file() {
                return Err(format!(
                    "missing pkg-emit-c11 artifact: {}",
                    expected.display()
                ));
            }
        }

        let _ = run_map_trap_case(
            bin_path,
            &["pkg-lock", "--check", &pkg_manifest],
            0,
            None,
            "core pkg-lock --check",
        )?;
        let drift_pkg = tmp.join("drift_pkg");
        let drift_src = drift_pkg.join("src");
        crate::ensure_safe_dir_nofollow(&drift_src)?;
        let drift_man = drift_pkg.join("sn.toml");
        crate::write_atomic_nofollow(
            &drift_man,
            b"[package]\nname = \"drift\"\nversion = \"0.1.0\"\nentry = \"src/main.sn\"\n",
        )?;
        crate::write_atomic_nofollow(
            &drift_src.join("main.sn"),
            b"pub fn main() -> U32 ! {} { 0 }\n",
        )?;
        let drift_man_s = drift_man.to_string_lossy().into_owned();
        let _ = run_map_trap_case(
            bin_path,
            &["pkg-lock", &drift_man_s],
            0,
            None,
            "core pkg-lock write",
        )?;
        crate::write_atomic_nofollow(
            &drift_src.join("main.sn"),
            b"pub fn main() -> U32 ! {} { 1 }\n",
        )?;
        let _ = run_map_trap_case(
            bin_path,
            &["pkg-lock", "--check", &drift_man_s],
            7,
            None,
            "core pkg-lock --check drift",
        )?;

        let out_file_s = tmp.join("single.c").to_string_lossy().into_owned();
        for bad_args in [
            ["emit-c11", "-o", &out_file_s, "--out-dir", &out_s, &fx_s].as_slice(),
            &["emit-c11", "--out-dir", &out_s, "--contracts=foo", &fx_s],
            &["emit-c11", "--out-dir", &out_s, "--trap-sink=foo", &fx_s],
            &[
                "pkg-emit-c11",
                "--out-dir",
                &pout_s,
                "--export-roots=bad-name",
                &pkg_manifest,
            ],
            &["check", "--json", "--json", &fx_s],
            &["pkg-lock", "--check", "--check", &pkg_manifest],
            &["emit-c11", "--out-dir", " -bad", &fx_s],
        ] {
            let _ = run_map_trap_case(bin_path, bad_args, 2, None, "core cli bad arg")?;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let sym_out = tmp.join("sym_out");
            symlink(&out_dir, &sym_out).map_err(|e| e.to_string())?;
            let sym_out_s = sym_out.to_string_lossy().into_owned();
            let _ = run_map_trap_case(
                bin_path,
                &["emit-c11", "--out-dir", &sym_out_s, &fx_s],
                8,
                None,
                "core emit-c11 symlink out-dir",
            )?;
            let sym_abi = tmp.join("sym_abi");
            symlink(&abi_dir, &sym_abi).map_err(|e| e.to_string())?;
            let sym_abi_s = sym_abi.to_string_lossy().into_owned();
            let _ = run_map_trap_case(
                bin_path,
                &[
                    "emit-c11",
                    "--out-dir",
                    &out_s,
                    "--abi-dir",
                    &sym_abi_s,
                    &fx_s,
                ],
                8,
                None,
                "core emit-c11 symlink abi-dir",
            )?;
        }
        Ok(())
    })();
    let _ = fs::remove_dir_all(&tmp);
    res
}

fn smoke_test_native_frontier(bin_path: &Path, oracle_bin: Option<&Path>) -> Result<(), String> {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp = std::env::temp_dir().join(format!(
        "sn-xtask-native-frontier-smoke-{}-{nanos}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&tmp);
    let res = (|| -> Result<(), String> {
        crate::ensure_safe_dir_nofollow(&tmp)?;
        let head40 = "a1b2c3d4e5f60718293a4b5c6d7e8f9012345678";
        let crdt64 = "11223344556677889900aabbccddeeff11223344556677889900aabbccddeeff";
        let unsigned_toml = format!(
            "version = 1\nworkspace_id = \"shulni_lab.1\"\nrepo_head_oid_hex = \"{head40}\"\ncrdt_frontier_blake3_hex = \"{crdt64}\"\ncreated_unix_secs = 1767225600\n"
        );
        let sig6810 = "ab".repeat(3405);
        let signed_toml = format!("{unsigned_toml}signature_hex = \"{sig6810}\"\n");

        let unsigned_path = tmp.join("unsigned.toml");
        let signed_path = tmp.join("signed.toml");
        crate::write_atomic_nofollow(&unsigned_path, unsigned_toml.as_bytes())?;
        crate::write_atomic_nofollow(&signed_path, signed_toml.as_bytes())?;
        let u_s = unsigned_path.to_string_lossy().into_owned();
        let s_s = signed_path.to_string_lossy().into_owned();

        let u_enc = run_map_trap_case(bin_path, &["frontier-encode", &u_s], 0, None, "fr-enc u")?;
        let u_enc_j = run_map_trap_case(
            bin_path,
            &["frontier-encode", "--json", &u_s],
            0,
            None,
            "fr-enc u json",
        )?;
        let s_enc = run_map_trap_case(bin_path, &["frontier-encode", &s_s], 0, None, "fr-enc s")?;
        let s_enc_j = run_map_trap_case(
            bin_path,
            &["frontier-encode", "--json", &s_s],
            0,
            None,
            "fr-enc s json",
        )?;
        if s_enc.lines().count() != 3 {
            return Err(format!(
                "expected 3 frames for signed waterline, got:\n{s_enc}"
            ));
        }
        if let Some(oracle) = oracle_bin {
            for (args, native, label) in [
                (
                    ["frontier-encode", u_s.as_str()].as_slice(),
                    &u_enc,
                    "u enc",
                ),
                (&["frontier-encode", "--json", &u_s], &u_enc_j, "u enc json"),
                (&["frontier-encode", &s_s], &s_enc, "s enc"),
                (&["frontier-encode", "--json", &s_s], &s_enc_j, "s enc json"),
            ] {
                let expected = run_map_trap_case(oracle, args, 0, None, label)?;
                if native != &expected {
                    return Err(format!(
                        "frontier oracle mismatch ({label}):\nnative={native}\noracle={expected}"
                    ));
                }
            }
        }

        // Round-trip --out= and --out plus out-of-order multi-frame decode.
        let u_frames = tmp.join("u.frames");
        let u_frames_s = u_frames.to_string_lossy().into_owned();
        let out_flag = format!("--out={u_frames_s}");
        let _ = run_map_trap_case(
            bin_path,
            &["frontier-encode", &out_flag, &u_s],
            0,
            None,
            "fr-enc --out=",
        )?;
        let u_out_toml = tmp.join("u_out.toml");
        let u_out_s = u_out_toml.to_string_lossy().into_owned();
        let _ = run_map_trap_case(
            bin_path,
            &["frontier-decode", "--out", &u_out_s, &u_frames_s],
            0,
            None,
            "fr-dec --out",
        )?;
        let dec_u_disk = crate::read_regular_utf8_capped(&u_out_toml, 4096)?;
        if dec_u_disk != unsigned_toml {
            return Err("frontier unsigned --out round-trip mismatch".to_owned());
        }

        let s_rev = tmp.join("s_rev.frames");
        let mut rev_lines: Vec<&str> = s_enc.lines().collect();
        rev_lines.reverse();
        crate::write_atomic_nofollow(&s_rev, format!("{}\n", rev_lines.join("\n")).as_bytes())?;
        let s_rev_s = s_rev.to_string_lossy().into_owned();
        let s_dec = run_map_trap_case(bin_path, &["frontier-decode", &s_rev_s], 0, None, "s dec")?;
        let s_dec_j = run_map_trap_case(
            bin_path,
            &["frontier-decode", "--json", &s_rev_s],
            0,
            None,
            "s dec json",
        )?;
        if s_dec != signed_toml {
            return Err("frontier signed reversed-frame decode mismatch".to_owned());
        }
        if let Some(oracle) = oracle_bin {
            for (args, native, label) in [
                (
                    ["frontier-decode", s_rev_s.as_str()].as_slice(),
                    &s_dec,
                    "s dec",
                ),
                (
                    &["frontier-decode", "--json", &s_rev_s],
                    &s_dec_j,
                    "s dec json",
                ),
            ] {
                let expected = run_map_trap_case(oracle, args, 0, None, label)?;
                if native != &expected {
                    return Err(format!(
                        "frontier decode oracle mismatch ({label}):\nnative={native}\noracle={expected}"
                    ));
                }
            }
        }

        // Fail-closed exit 1 cases (invalid TOML / frames).
        let zero_head = format!(
            "version = 1\nworkspace_id = \"ws\"\nrepo_head_oid_hex = \"{}\"\ncrdt_frontier_blake3_hex = \"{crdt64}\"\ncreated_unix_secs = 1\n",
            "0".repeat(40)
        );
        let zero_crdt = format!(
            "version = 1\nworkspace_id = \"ws\"\nrepo_head_oid_hex = \"{head40}\"\ncrdt_frontier_blake3_hex = \"{}\"\ncreated_unix_secs = 1\n",
            "0".repeat(64)
        );
        let zero_sig = format!("{unsigned_toml}signature_hex = \"{}\"\n", "0".repeat(128));
        let unk_key = format!("{unsigned_toml}extra = \"x\"\n");
        let dup_key = format!("{unsigned_toml}version = 1\n");
        let first_line = s_enc.lines().next().unwrap_or("");
        let second_line = s_enc.lines().nth(1).unwrap_or("");
        for (name, content) in [
            ("zero_head.toml", zero_head.as_bytes()),
            ("zero_crdt.toml", zero_crdt.as_bytes()),
            ("zero_sig.toml", zero_sig.as_bytes()),
            ("unk_key.toml", unk_key.as_bytes()),
            ("dup_key.toml", dup_key.as_bytes()),
        ] {
            let p = tmp.join(name);
            crate::write_atomic_nofollow(&p, content)?;
            let ps = p.to_string_lossy().into_owned();
            let _ = run_map_trap_case(bin_path, &["frontier-encode", &ps], 1, None, name)?;
        }
        for (name, content) in [
            ("bad_b45.frames", b"SRX-FRONTIER-V1:1/1:ZZZ\n".as_slice()),
            ("missing.frames", format!("{first_line}\n").as_bytes()),
            (
                "dup.frames",
                format!("{first_line}\n{first_line}\n{second_line}\n").as_bytes(),
            ),
            ("tab.frames", format!("{u_enc}\t").as_bytes()),
        ] {
            let p = tmp.join(name);
            crate::write_atomic_nofollow(&p, content)?;
            let ps = p.to_string_lossy().into_owned();
            let _ = run_map_trap_case(bin_path, &["frontier-decode", &ps], 1, None, name)?;
        }

        // Fail-closed exit 3 CLI / path cases.
        for bad_args in [
            ["frontier-encode"].as_slice(),
            &["frontier-encode", "--json", "--json", &u_s],
            &[
                "frontier-encode",
                "--out",
                &u_out_s,
                "--out",
                &u_out_s,
                &u_s,
            ],
            &["frontier-encode", "--bogus", &u_s],
            &["frontier-encode", "--out", "-bad", &u_s],
            &["frontier-encode", "../escape.toml"],
            &["frontier-encode", "CON"],
            &["frontier-encode", "bad\u{202E}.toml"],
        ] {
            let _ = run_map_trap_case(bin_path, bad_args, 3, None, "frontier bad arg")?;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let sym_in = tmp.join("sym_in.toml");
            symlink(&unsigned_path, &sym_in).map_err(|e| e.to_string())?;
            let si_s = sym_in.to_string_lossy().into_owned();
            let _ = run_map_trap_case(bin_path, &["frontier-encode", &si_s], 3, None, "sym in")?;
            let sym_out = tmp.join("sym_out.frames");
            symlink(&u_frames, &sym_out).map_err(|e| e.to_string())?;
            let so_s = sym_out.to_string_lossy().into_owned();
            let _ = run_map_trap_case(
                bin_path,
                &["frontier-encode", "--out", &so_s, &u_s],
                3,
                None,
                "sym out",
            )?;
            // #420: frontier --out must preserve hard links and leave destination intact on write failure.
            let fr_out = tmp.join("fr_out.txt");
            let fr_copy = tmp.join("fr_copy.txt");
            let fr_orig = b"ORIGINAL_FRONTIER\n";
            crate::write_atomic_nofollow(&fr_out, fr_orig)?;
            fs::hard_link(&fr_out, &fr_copy).map_err(|e| e.to_string())?;
            let fo_s = fr_out.to_string_lossy().into_owned();
            let _ = run_map_trap_case(
                bin_path,
                &["frontier-encode", "--out", &fo_s, &u_s],
                0,
                None,
                "frontier hardlink out",
            )?;
            if fs::read(&fr_out).map_err(|e| e.to_string())? == fr_orig
                || fs::read(&fr_copy).map_err(|e| e.to_string())? != fr_orig
            {
                return Err(
                    "frontier --out did not atomically replace only the target path".to_owned(),
                );
            }
            use std::os::unix::fs::PermissionsExt;
            let fr_ro_dir = tmp.join("fr_ro_dir");
            fs::create_dir_all(&fr_ro_dir).map_err(|e| e.to_string())?;
            let fr_ro_out = fr_ro_dir.join("fr_ro_out.txt");
            let keep = b"KEEP_FRONTIER\n";
            crate::write_atomic_nofollow(&fr_ro_out, keep)?;
            let orig_mode = fs::metadata(&fr_ro_dir)
                .map_err(|e| e.to_string())?
                .permissions();
            let mut ro_mode = orig_mode.clone();
            ro_mode.set_mode(0o555);
            fs::set_permissions(&fr_ro_dir, ro_mode).map_err(|e| e.to_string())?;
            let fr_ro_s = fr_ro_out.to_string_lossy().into_owned();
            let fr_ro_res = (|| -> Result<(), String> {
                let _ = run_map_trap_case(
                    bin_path,
                    &["frontier-encode", "--out", &fr_ro_s, &u_s],
                    3,
                    None,
                    "frontier ro out",
                )?;
                if fs::read(&fr_ro_out).map_err(|e| e.to_string())? != keep {
                    return Err("frontier read-only --out modified original file".to_owned());
                }
                Ok(())
            })();
            let mut rw_mode = orig_mode;
            rw_mode.set_mode(0o755);
            let _ = fs::set_permissions(&fr_ro_dir, rw_mode);
            fr_ro_res?;
        }
        Ok(())
    })();
    let _ = fs::remove_dir_all(&tmp);
    res
}

#[cfg(test)]
mod tests {
    use super::stage0_selfhost_cli_driver_c_source;

    #[test]
    fn native_cli_driver_contains_required_invariants_and_subcommands() {
        let src = stage0_selfhost_cli_driver_c_source();
        assert!(src.contains("SRX_ERR_ORACLE_RETIRED"));
        assert!(src.contains("SRX_SN_BACKEND"));
        assert!(src.contains("s0_sha256_transform"));
        assert!(src.contains("s0_verify_lock_crypto"));
        assert!(src.contains("pkg-check"));
        assert!(src.contains("pkg-lock"));
        assert!(src.contains("--legacy-permissive-caps"));
        assert!(src.contains("--depot"));
        assert!(src.contains("SN-BUNDLE-V1"));
        assert!(src.contains("DEPOT_TAMPER"));
        assert!(src.contains("SN_CAP_CEILING"));
        assert!(src.contains("SN-MEM-03"));
        assert!(src.contains("PQC_PROFILE"));
        assert!(src.contains("Aes256GcmSivHostOnly"));
        assert!(src.contains("pkg-emit-c11"));
        assert!(src.contains("pkg-emit-c23"));
        assert!(src.contains("emit-c11"));
        assert!(src.contains("emit-c23"));
        assert!(src.contains("S_ISREG"));
        assert!(!src.contains("FindFirstFileA"));
        assert!(src.contains("FILE_ATTRIBUTE_REPARSE_POINT"));
        assert!(src.contains("sizeof(src->bytes)"));
        assert!(src.contains("out->bytes"));
        assert!(!src.contains("bytes.data"));
        assert!(!src.contains("strncpy"));
        assert!(src.contains("qsort("));
        assert!(src.contains("schema_version"));
        assert!(src.contains("s0_cmd_guide"));
        assert!(src.contains("s0_cmd_stdlib_index"));
        assert!(src.contains("s0_cmd_grammar_ebnf"));
        assert!(src.contains("s0_cmd_inspect_wave"));
        assert!(src.contains("s0_cmd_map_trap"));
        assert!(src.contains("s0_scrub_k_inv_12"));
        assert!(src.contains("s0_unquote_yaml_scalar"));
        assert!(src.contains("AddOverflow"));
        assert!(src.contains("s0_cmd_cas_index"));
        assert!(src.contains("s0_cmd_cas_patch"));
        assert!(src.contains("s0_cmd_budget"));
        assert!(src.contains("s0_analyze_stack_closure"));
        assert!(src.contains("rp2350_estimated_sram_bytes"));
        assert!(src.contains("s0_cmd_graph"));
        assert!(src.contains("s0_extern_subframe_size"));
        assert!(src.contains("s0_put_effect_mask_arr"));
        assert!(src.contains("s0_blake3_hex"));
        assert!(src.contains("s0_cmd_graph_index"));
        assert!(src.contains("s0_cmd_graph_export"));
        assert!(src.contains("s0_cmd_graph_import"));
        assert!(src.contains("SRX-GRAPH-V1"));
        assert!(src.contains("s0_cmd_frontier_encode"));
        assert!(src.contains("s0_cmd_frontier_decode"));
        assert!(src.contains("SRX-FRONTIER-V1:"));
        assert!(src.contains("s0_cmd_worker"));
        assert!(src.contains("s0_w_build_lsp_query_payload"));
        assert!(src.contains("s0_w_build_lsp_query_ext1"));
        assert!(src.contains("s0_w_build_lsp_query_ext2"));
        assert!(src.contains("s0_cmd_fmt"));
        assert!(src.contains("s0_cmd_fix"));
        assert!(src.contains("s0_cmd_fix_plan"));
        assert!(src.contains("s0_cmd_repo_map"));
        assert!(src.contains("s0_cmd_mcp"));
        assert!(src.contains("s0_mcp_call_tool"));
        assert!(src.contains("2024-11-05"));
        assert!(src.contains("s0_cmd_emit_wasm"));
        assert!(src.contains("s0_cmd_pkg_emit_wasm"));
        assert!(src.contains("s0_wasm_emit_module"));
        assert!(src.contains("s0_cmd_core"));
        assert!(src.contains("s0_core_check_pkg_lock"));
        assert!(src.contains("sn_trap_runtime.c"));
        assert!(src.contains("--export-roots"));
        assert!(src.contains("--emit-trap-shim"));
    }

    #[test]
    fn assemble_selfhost_stage0_seed_c_prepends_posix_c_source_before_stage2b() -> Result<(), String>
    {
        let valid = "uint32_t sn_lex__lex_all(void) { return 0; }\n\
uint32_t sn_parse__parse_module(void) { return 0; }\n\
uint32_t sn_check__check_module(void) { return 0; }\n\
uint32_t sn_emit__emit_c11_buf(void) { return 0; }\n";
        let out = crate::compiler_ddc::assemble_selfhost_stage0_seed_c(valid)?;
        let posix_idx = out
            .find("#define _POSIX_C_SOURCE 200809L")
            .ok_or("missing _POSIX_C_SOURCE guard")?;
        let lex_idx = out
            .find("sn_lex__lex_all")
            .ok_or("missing sn_lex__lex_all")?;
        assert!(posix_idx < lex_idx);
        assert!(out.contains("SRX_ERR_ORACLE_RETIRED"));
        Ok(())
    }
}
