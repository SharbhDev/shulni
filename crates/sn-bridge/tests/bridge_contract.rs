//! End-to-end contract tests for `sn-bridge` (`specs/abi.md` §1–3, `features/interop.md` §3).

mod common;

use common::{CcDriver, build_local_cc_cmd, detect_c11_cc};
use sn_bridge::codegen;
use sn_bridge::pqc_mtu;
use sn_bridge::runtime::{
    self, BackendRoute, BridgeStatus, BufferEditOp, FLAG_SECRET_IN_ARENA, FoundationHost,
    MAX_BATCH_OPS, ParseDelta, PolicyRequest, StreamFrameMeta, SyntaxSpan, TxBatchHeader,
};
use sn_bridge::schema::{
    self, AdeCrate, AdeTrack, BridgeCrate, BridgeOpSpec, BridgeParam, PodField, PodStructSpec,
    PodTy, SRX_ABI_VERSION,
};
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

fn temp_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir =
        std::env::temp_dir().join(format!("sn-bridge-{label}-{}-{nanos}", std::process::id()));
    let _ = fs::create_dir_all(&dir);
    dir
}

#[test]
fn all_five_canonical_seams_emit_valid_sn_c11_headers_and_compile_strict_c11() -> Result<(), String>
{
    let seams = schema::canonical_seams();
    assert_eq!(seams.len(), 5);
    let dir = temp_dir("all-seams");
    let mut includes = String::new();

    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let repo_root = manifest_dir
        .parent()
        .and_then(|p| p.parent())
        .ok_or("failed locating repo root")?;
    let srx_sn = common::srx_sn_bin(repo_root)?;
    let tracked_abi_dir = manifest_dir.join("abi");
    let rustc_bin = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".to_owned());

    for spec in &seams {
        let emitted = codegen::emit_seam(spec).map_err(|e| e.join("; "))?;
        let seam_sn = dir.join(format!("{}.sn", spec.seam_name));
        fs::write(&seam_sn, &emitted.sn_source)
            .map_err(|e| format!("write {}: {e}", seam_sn.display()))?;
        let seam_sn_str = seam_sn.to_string_lossy();
        common::run_srx_sn(&srx_sn, &["fmt", "--check", &seam_sn_str])?;
        common::run_srx_sn(&srx_sn, &["check", &seam_sn_str])?;
        let budget_json = common::run_srx_sn(&srx_sn, &["budget", &seam_sn_str])?;
        let no_trap_fns = common::extract_json_usize(&budget_json, "no_trap_fns")?;
        assert!(
            no_trap_fns >= 1,
            "expected >= 1 @no_trap fn in {}.sn, got {no_trap_fns}",
            spec.seam_name
        );
        let seam_out = dir.join(format!("{}_c11", spec.seam_name));
        let seam_abi = seam_out.join("abi");
        let seam_out_str = seam_out.to_string_lossy();
        let seam_abi_str = seam_abi.to_string_lossy();
        common::run_srx_sn(
            &srx_sn,
            &[
                "emit-c11",
                &seam_sn_str,
                "--out-dir",
                &seam_out_str,
                "--abi-dir",
                &seam_abi_str,
            ],
        )?;

        let tracked_h_path = tracked_abi_dir.join(format!("{}.h", spec.seam_name));
        let tracked_h = fs::read_to_string(&tracked_h_path)
            .map_err(|e| format!("read {}: {e}", tracked_h_path.display()))?;
        assert_eq!(
            emitted.c11_header,
            tracked_h,
            "tracked {} drifted from sn-bridge emit",
            tracked_h_path.display()
        );

        assert!(emitted.c11_header.contains("#define SRX_ABI_VERSION 1u"));
        assert!(emitted.c11_header.contains("SRX_STATIC_ASSERT(sizeof("));
        assert!(emitted.c11_header.contains("SRX_STATIC_ASSERT(offsetof("));
        assert!(emitted.rust_host_stub.contains("catch_unwind"));
        assert!(emitted.rust_host_stub.contains("Host {"));
        assert!(emitted.rust_host_stub.contains("pub fn dispatch_"));
        assert!(emitted.rust_host_stub.contains(spec.kind.env_key()));

        codegen::write_emitted_seam(&emitted, &dir)?;
        includes.push_str(&format!("#include \"abi/{}.h\"\n", spec.seam_name));

        let host_rs = dir.join(format!("{}_host.rs", spec.seam_name));
        let host_rlib = dir.join(format!("lib{}_host.rlib", spec.seam_name));
        let rustc_out = Command::new(&rustc_bin)
            .args(["--edition", "2024", "--crate-type", "lib", "-D", "warnings"])
            .arg(&host_rs)
            .arg("-o")
            .arg(&host_rlib)
            .output()
            .map_err(|e| format!("spawn {rustc_bin}: {e}"))?;
        assert!(
            rustc_out.status.success(),
            "generated {} failed rustc:\n{}",
            host_rs.display(),
            String::from_utf8_lossy(&rustc_out.stderr)
        );
    }

    if let Some((cc, cc_driver, c_std)) = detect_c11_cc() {
        let tu = dir.join("verify_all.c");
        let obj = dir.join(if cc_driver == CcDriver::GnuClang {
            "verify_all.o"
        } else {
            "verify_all.obj"
        });
        let c_body = format!(
            "{includes}\nint srx_bridge_verify_dummy(void) {{ return (int)SRX_ABI_VERSION; }}\n"
        );
        fs::write(&tu, c_body).map_err(|e| format!("write verify_all.c: {e}"))?;
        let mut cmd = build_local_cc_cmd(&cc, cc_driver, c_std, &dir, &[&tu], &obj, true, false);
        let out = cmd.output().map_err(|e| format!("spawn {cc}: {e}"))?;
        assert!(
            out.status.success(),
            "strict C11 header check failed:\n{}\n{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    }

    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn granularity_linter_rejects_prohibited_fine_grained_and_secret_patterns() {
    let mut bad = schema::canonical_seams()[0].clone();
    bad.ops.push(BridgeOpSpec {
        name: "ropey_char_at",
        params: vec![BridgeParam {
            name: "ptr",
            sn_ty: "U64",
            c_ty: "uint8_t *",
            rust_ty: "*mut u8",
        }],
        ret_sn: "Secret<U64>",
        ret_c: "uint64_t",
        ret_rust: "u64",
        effects: vec![],
        is_batched: false,
    });
    bad.structs.push(PodStructSpec {
        name: "BadSecretCarrier",
        fields: vec![PodField {
            name: "secret_bytes",
            ty: PodTy::U64,
        }],
    });
    let errs = schema::validate_seam_spec(&bad).err().unwrap_or_default();
    assert!(errs.iter().any(|e| e.contains("coarse-grained")));
    assert!(errs.iter().any(|e| e.contains("char_at")));
    assert!(errs.iter().any(|e| e.contains("raw pointer")));
    assert!(errs.iter().any(|e| e.contains("Secret<T>")));
    assert!(errs.iter().any(|e| e.contains("plaintext secret")));
}

#[test]
fn runtime_catch_unwind_aba_handles_draining_quarantine_and_secret_denial() -> Result<(), String> {
    assert_eq!(
        runtime::dispatch_checked(SRX_ABI_VERSION + 1, || Ok(1u32)),
        Err(BridgeStatus::AbiMismatch)
    );
    assert_eq!(
        runtime::dispatch_checked(SRX_ABI_VERSION, || -> Result<u32, BridgeStatus> {
            panic!("simulated host panic")
        }),
        Err(BridgeStatus::PanicCaught)
    );

    let mut host = FoundationHost::<4>::new();

    // BufferHandle batch edits + stale handle rejection.
    let buf = host.open_buffer().map_err(|e| format!("{e:?}"))?;
    let vp = host
        .apply_edit_batch(
            buf,
            &[
                BufferEditOp {
                    start_byte: 0,
                    end_byte: 0,
                    text_offset: 0,
                    text_len: 12,
                },
                BufferEditOp {
                    start_byte: 0,
                    end_byte: 2,
                    text_offset: 12,
                    text_len: 4,
                },
            ],
        )
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(vp.byte_len, 14);
    assert_eq!(vp.line_count, 2);
    host.close_buffer(buf).map_err(|e| format!("{e:?}"))?;
    assert_eq!(
        host.apply_edit_batch(buf, &[]),
        Err(BridgeStatus::StaleGeneration)
    );

    // ParseHandle incremental spans.
    let parser = host.open_parser().map_err(|e| format!("{e:?}"))?;
    let mut spans = [SyntaxSpan {
        start_byte: 0,
        end_byte: 0,
        kind_id: 0,
        flags: 0,
    }; 4];
    let n = host
        .parse_delta_batch(
            parser,
            &[ParseDelta {
                edit_start: 5,
                old_end: 8,
                new_end: 15,
                reserved: 0,
            }],
            &mut spans,
        )
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(n, 1);
    assert_eq!(spans[0].start_byte, 5);
    assert_eq!(spans[0].end_byte, 15);
    host.close_parser(parser).map_err(|e| format!("{e:?}"))?;

    // PolicyBatch 64-bit allow mask + BatchTooLarge cap.
    let pol = host
        .eval_policy_batch(&[
            PolicyRequest {
                principal_id: 1,
                action_id: 2,
                resource_id: 3,
                context_hash: 0,
            },
            PolicyRequest {
                principal_id: 0,
                action_id: 2,
                resource_id: 3,
                context_hash: 0,
            },
            PolicyRequest {
                principal_id: 7,
                action_id: 8,
                resource_id: 9,
                context_hash: 0,
            },
        ])
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(pol.evaluated, 3);
    assert_eq!(pol.allow_mask_lo, 0b101);
    let too_many = vec![
        PolicyRequest {
            principal_id: 1,
            action_id: 1,
            resource_id: 1,
            context_hash: 0,
        };
        MAX_BATCH_OPS + 1
    ];
    assert_eq!(
        host.eval_policy_batch(&too_many),
        Err(BridgeStatus::BatchTooLarge)
    );

    // Storage doc tx commit.
    let doc = host.open_doc().map_err(|e| format!("{e:?}"))?;
    let c1 = host
        .commit_tx_batch(
            doc,
            TxBatchHeader {
                tx_id: 1,
                op_count: 5,
                schema_version: 1,
            },
        )
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(c1.revision, 1);
    assert_eq!(c1.applied_ops, 5);
    host.close_doc(doc).map_err(|e| format!("{e:?}"))?;

    // StreamFrame Draining quarantine + SecretDenied + ABA rejection.
    let stream = host.open_stream().map_err(|e| format!("{e:?}"))?;
    assert_eq!(
        host.submit_stream_frame(StreamFrameMeta {
            lease_raw: stream.raw(),
            stream_id: 1,
            payload_len: 32,
            flags: FLAG_SECRET_IN_ARENA,
            epoch: 1,
        }),
        Err(BridgeStatus::SecretDenied)
    );
    let sent = host
        .submit_stream_frame(StreamFrameMeta {
            lease_raw: stream.raw(),
            stream_id: 1,
            payload_len: 64,
            flags: 0,
            epoch: 1,
        })
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(sent, 64);
    host.begin_stream_drain(stream)
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(
        host.submit_stream_frame(StreamFrameMeta {
            lease_raw: stream.raw(),
            stream_id: 1,
            payload_len: 8,
            flags: 0,
            epoch: 1,
        }),
        Err(BridgeStatus::InvalidHandle)
    );
    host.complete_stream_drain(stream)
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(
        host.submit_stream_frame(StreamFrameMeta {
            lease_raw: stream.raw(),
            stream_id: 1,
            payload_len: 8,
            flags: 0,
            epoch: 1,
        }),
        Err(BridgeStatus::StaleGeneration)
    );
    Ok(())
}

#[test]
fn rollback_switch_and_n_minus_1_additive_schema_decoding() -> Result<(), String> {
    assert_eq!(runtime::parse_backend_route("rust"), Ok(BackendRoute::Rust));
    assert_eq!(runtime::parse_backend_route("sn"), Ok(BackendRoute::Sn));
    assert_eq!(
        runtime::parse_backend_route("wasm"),
        Err(BridgeStatus::InvalidRoute)
    );
    assert_eq!(BridgeCrate::Ropey.env_key(), "SRX_BACKEND_ROPEY");
    assert_eq!(BridgeCrate::TreeSitter.env_key(), "SRX_BACKEND_TREE_SITTER");

    let env = runtime::decode_additive_envelope(
        "schema_version = 1\nname = demo\nfuture_field = preserved\n",
        &["name"],
        1,
    )
    .map_err(|e| format!("{e:?}"))?;
    assert_eq!(env.schema_version, 1);
    assert_eq!(
        env.known_fields.get("name").map(String::as_str),
        Some("demo")
    );
    assert_eq!(
        env.unknown_additive_fields
            .get("future_field")
            .map(String::as_str),
        Some("preserved")
    );
    assert_eq!(
        runtime::decode_additive_envelope("schema_version = 2\n", &[], 1),
        Err(BridgeStatus::SchemaUnsupported)
    );
    assert_eq!(
        runtime::decode_additive_envelope("name = missing_ver\n", &["name"], 1),
        Err(BridgeStatus::SchemaUnsupported)
    );
    Ok(())
}

#[test]
fn cli_binary_list_check_and_emit_roundtrip() -> Result<(), String> {
    let bin = env!("CARGO_BIN_EXE_sn-bridge");
    let ver = Command::new(bin)
        .arg("--version")
        .output()
        .map_err(|e| e.to_string())?;
    assert!(ver.status.success());
    assert!(
        String::from_utf8_lossy(&ver.stdout)
            .contains(&format!("sn-bridge {}", env!("CARGO_PKG_VERSION")))
    );

    let list = Command::new(bin)
        .arg("list")
        .output()
        .map_err(|e| e.to_string())?;
    assert!(list.status.success());
    let list_out = String::from_utf8_lossy(&list.stdout);
    assert!(list_out.contains("ropey_buffer"));
    assert!(list_out.contains("transport_stream"));

    let check = Command::new(bin)
        .arg("check")
        .output()
        .map_err(|e| e.to_string())?;
    assert!(check.status.success());

    let dir = temp_dir("cli-emit");
    let emit = Command::new(bin)
        .args(["emit", "--seam", "all", "--out-dir"])
        .arg(&dir)
        .output()
        .map_err(|e| e.to_string())?;
    assert!(
        emit.status.success(),
        "emit failed: {}",
        String::from_utf8_lossy(&emit.stderr)
    );
    for spec in schema::canonical_seams() {
        assert!(dir.join(format!("{}.sn", spec.seam_name)).is_file());
        assert!(
            dir.join("abi")
                .join(format!("{}.h", spec.seam_name))
                .is_file()
        );
        assert!(dir.join(format!("{}_host.rs", spec.seam_name)).is_file());
    }
    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn sharbh_core_seven_ade_kernels_verify_lock_mcu_c11_ubsan_and_wasm_tier2() -> Result<(), String> {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let repo_root = manifest_dir
        .parent()
        .and_then(|p| p.parent())
        .ok_or("failed locating repo root")?;
    let pkg_dir = repo_root.join("stdlib/sharbh-core");
    let src_dir = pkg_dir.join("src");

    let srx_sn = common::srx_sn_bin(repo_root)?;

    // 1. Canonical formatting idempotence across all 8 .sn files.
    let entries = fs::read_dir(&src_dir).map_err(|e| format!("read {src_dir:?}: {e}"))?;
    let mut sn_count = 0usize;
    for entry in entries {
        let path = entry.map_err(|e| e.to_string())?.path();
        if path.extension().and_then(|s| s.to_str()) != Some("sn") {
            continue;
        }
        let path_str = path.to_string_lossy();
        common::run_srx_sn(&srx_sn, &["fmt", "--check", &path_str])?;
        sn_count += 1;
    }
    assert_eq!(sn_count, 8, "expected 7 ADE core modules + lib.sn");

    // 2. McuStaticVault (G5) zero-Alloc check + 256 KiB SRAM bound + SHA-256 sn.lock verification.
    let manifest_path = pkg_dir.join("sn.toml");
    let manifest_str = manifest_path.to_string_lossy();
    common::run_srx_sn(
        &srx_sn,
        &[
            "pkg-check",
            "--profile",
            "rp2350",
            "--locked",
            &manifest_str,
        ],
    )?;
    let budget_json = common::run_srx_sn(
        &srx_sn,
        &[
            "budget",
            "--profile",
            "rp2350",
            "--max-sram-bytes",
            "262144",
            &manifest_str,
        ],
    )?;
    let total_struct_bytes = common::extract_json_usize(&budget_json, "total_struct_bytes")?;
    let max_frame_bytes = common::extract_json_usize(&budget_json, "max_fn_frame_bytes")?;
    assert!(
        total_struct_bytes.saturating_add(max_frame_bytes) < 256 * 1024,
        "sharbh_core exceeds 256 KiB static SRAM budget: structs={total_struct_bytes} frame={max_frame_bytes}"
    );
    let no_trap_fns = common::extract_json_usize(&budget_json, "no_trap_fns")?;
    let requires_guard_fns = common::extract_json_usize(&budget_json, "requires_guard_fns")?;
    assert!(
        no_trap_fns >= 16,
        "expected >= 16 @no_trap fns in sharbh-core, got {no_trap_fns}"
    );
    assert!(
        requires_guard_fns >= 10,
        "expected >= 10 requires-else guards in sharbh-core, got {requires_guard_fns}"
    );

    let dir = temp_dir("sharbh-core-tier12");

    // 3. Backend Tier 1: tracked G16 abi header + strict ISO C11 (+ UBSan on Unix/macOS) execution.
    let out_dir = dir.join("c11");
    let abi_dir = out_dir.join("abi");
    let out_str = out_dir.to_string_lossy();
    let abi_str = abi_dir.to_string_lossy();
    common::run_srx_sn(
        &srx_sn,
        &[
            "pkg-emit-c11",
            "--profile",
            "rp2350",
            "--trap-sink",
            "inline",
            "--locked",
            "--out-dir",
            &out_str,
            "--abi-dir",
            &abi_str,
            &manifest_str,
        ],
    )?;
    let emitted_h = fs::read_to_string(abi_dir.join("sharbh_core.h"))
        .map_err(|e| format!("read emitted sharbh_core.h: {e}"))?;
    let tracked_h_path = pkg_dir.join("abi/sharbh_core.h");
    let tracked_h = fs::read_to_string(&tracked_h_path)
        .map_err(|e| format!("read {}: {e}", tracked_h_path.display()))?;
    assert_eq!(
        emitted_h, tracked_h,
        "tracked stdlib/sharbh-core/abi/sharbh_core.h drifted from emit_c11"
    );

    // G7 platform trap-sink check: verify defense-in-depth checks map cleanly in .map.yaml v2.
    let plat_out = dir.join("c11_platform");
    let plat_abi = plat_out.join("abi");
    let plat_out_str = plat_out.to_string_lossy();
    let plat_abi_str = plat_abi.to_string_lossy();
    common::run_srx_sn(
        &srx_sn,
        &[
            "pkg-emit-c11",
            "--profile",
            "rp2350",
            "--contracts",
            "erase",
            "--trap-sink",
            "platform",
            "--locked",
            "--out-dir",
            &plat_out_str,
            "--abi-dir",
            &plat_abi_str,
            &manifest_str,
        ],
    )?;
    let map_yaml = fs::read_to_string(plat_out.join("sharbh_core.map.yaml"))
        .map_err(|e| format!("read sharbh_core.map.yaml: {e}"))?;
    common::validate_source_map_v2_yaml(&map_yaml, "rp2350", "platform", true)?;
    let platform_c = fs::read_to_string(plat_out.join("sharbh_core.c"))
        .map_err(|e| format!("read platform sharbh_core.c: {e}"))?;
    assert!(
        platform_c
            .contains("extern void sn_platform_trap(uint32_t fault_kind_word, uint32_t site_id);"),
        "missing sn_platform_trap declaration in platform-sink sharbh-core C11"
    );

    if let Some((cc, cc_driver, c_std)) = detect_c11_cc() {
        let driver = out_dir.join("driver.c");
        fs::write(
            &driver,
            "#include \"sharbh_core.h\"\nint main(void) { return sn_sharbh_core_parity_suite() == 0u ? 0 : 1; }\n",
        )
        .map_err(|e| e.to_string())?;
        let bin = out_dir.join(if cfg!(windows) { "run.exe" } else { "run" });
        let mut cmd = build_local_cc_cmd(
            &cc,
            cc_driver,
            c_std,
            &abi_dir,
            &[
                std::path::Path::new("sharbh_core.c"),
                std::path::Path::new("driver.c"),
            ],
            &bin,
            false,
            true,
        );
        cmd.current_dir(&out_dir);
        let build = cmd.output().map_err(|e| format!("spawn {cc}: {e}"))?;
        assert!(
            build.status.success(),
            "C11 compile failed:\n{}\n{}",
            String::from_utf8_lossy(&build.stdout),
            String::from_utf8_lossy(&build.stderr)
        );
        let run = Command::new(&bin)
            .output()
            .map_err(|e| format!("run sharbh_core c11: {e}"))?;
        assert!(
            run.status.success(),
            "C11 sharbh_core_parity_suite failed ({:?}): {}",
            run.status.code(),
            String::from_utf8_lossy(&run.stderr)
        );
    }

    // 4. Backend Tier 2: wasm32 / WASI 0.3 binary emission, size budget, and Node.js V8 parity.
    let wasm_dir = dir.join("wasm");
    let wasm_dir_str = wasm_dir.to_string_lossy();
    common::run_srx_sn(
        &srx_sn,
        &[
            "pkg-emit-wasm",
            "--profile",
            "rp2350",
            "--locked",
            "--out-dir",
            &wasm_dir_str,
            &manifest_str,
        ],
    )?;
    let wasm_path = wasm_dir.join("sharbh_core.wasm");
    let wasm_bytes = fs::read(&wasm_path).map_err(|e| format!("read sharbh_core.wasm: {e}"))?;
    let wit_source = fs::read_to_string(wasm_dir.join("sharbh_core.wit"))
        .map_err(|e| format!("read sharbh_core.wit: {e}"))?;
    assert!(wasm_bytes.starts_with(b"\0asm\x01\0\0\0"));
    assert!(
        wasm_bytes.len() <= 64 * 1024,
        "sharbh_core.wasm exceeded 64 KiB budget: {} B",
        wasm_bytes.len()
    );
    assert!(!wit_source.is_empty());

    if Command::new("node").arg("--version").output().is_ok() {
        let wasm_json_path = wasm_path
            .display()
            .to_string()
            .replace('\\', "\\\\")
            .replace('"', "\\\"");
        let js = format!(
            "const fs=require('fs');const b=fs.readFileSync(\"{wasm_json_path}\");if(!WebAssembly.validate(b))process.exit(2);const i=new WebAssembly.Instance(new WebAssembly.Module(b),{{}});process.exit(i.exports.sharbh_core_parity_suite()===0?0:1);"
        );
        let out = Command::new("node")
            .args(["-e", &js])
            .output()
            .map_err(|e| format!("spawn node: {e}"))?;
        assert!(
            out.status.success(),
            "WASM sharbh_core_parity_suite failed ({:?}): {}",
            out.status.code(),
            String::from_utf8_lossy(&out.stderr)
        );
    }

    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn sn_bridge_stdlib_package_passes_tier1_c11_wasm_and_rust_parity() -> Result<(), String> {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let repo_root = manifest_dir
        .parent()
        .and_then(|p| p.parent())
        .ok_or("failed locating repo root")?;
    let pkg_dir = repo_root.join("stdlib/sn-bridge");
    let src_dir = pkg_dir.join("src");
    let srx_sn = common::srx_sn_bin(repo_root)?;

    // 1. Canonical formatting idempotence across all 4 .sn files.
    let entries = fs::read_dir(&src_dir).map_err(|e| format!("read {src_dir:?}: {e}"))?;
    let mut sn_count = 0usize;
    for entry in entries {
        let path = entry.map_err(|e| e.to_string())?.path();
        if path.extension().and_then(|s| s.to_str()) != Some("sn") {
            continue;
        }
        let path_str = path.to_string_lossy();
        common::run_srx_sn(&srx_sn, &["fmt", "--check", &path_str])?;
        sn_count += 1;
    }
    assert_eq!(sn_count, 4, "expected 3 sn-bridge modules + lib.sn");

    // 2. Host profile check + budget + SHA-256 sn.lock verification.
    let manifest_path = pkg_dir.join("sn.toml");
    let manifest_str = manifest_path.to_string_lossy();
    common::run_srx_sn(
        &srx_sn,
        &["pkg-check", "--profile", "host", "--locked", &manifest_str],
    )?;
    let budget_json = common::run_srx_sn(
        &srx_sn,
        &[
            "budget",
            "--profile",
            "host",
            "--max-sram-bytes",
            "262144",
            &manifest_str,
        ],
    )?;
    let total_struct_bytes = common::extract_json_usize(&budget_json, "total_struct_bytes")?;
    let max_frame_bytes = common::extract_json_usize(&budget_json, "max_fn_frame_bytes")?;
    assert!(
        total_struct_bytes.saturating_add(max_frame_bytes) < 256 * 1024,
        "sn_bridge exceeds 256 KiB budget: structs={total_struct_bytes} frame={max_frame_bytes}"
    );
    let no_trap_fns = common::extract_json_usize(&budget_json, "no_trap_fns")?;
    assert!(
        no_trap_fns >= 16,
        "expected >= 16 @no_trap fns in sn-bridge, got {no_trap_fns}"
    );

    let dir = temp_dir("sn-bridge-tier12");

    // 3. Backend Tier 1: tracked abi header + strict ISO C11 (+ UBSan on Unix/macOS) execution.
    let out_dir = dir.join("c11");
    let abi_dir = out_dir.join("abi");
    let out_str = out_dir.to_string_lossy();
    let abi_str = abi_dir.to_string_lossy();
    common::run_srx_sn(
        &srx_sn,
        &[
            "pkg-emit-c11",
            "--profile",
            "host",
            "--trap-sink",
            "inline",
            "--locked",
            "--out-dir",
            &out_str,
            "--abi-dir",
            &abi_str,
            &manifest_str,
        ],
    )?;
    let emitted_h = fs::read_to_string(abi_dir.join("sn_bridge.h"))
        .map_err(|e| format!("read emitted sn_bridge.h: {e}"))?;
    let tracked_h_path = pkg_dir.join("abi/sn_bridge.h");
    let tracked_h = fs::read_to_string(&tracked_h_path)
        .map_err(|e| format!("read {}: {e}", tracked_h_path.display()))?;
    assert_eq!(
        emitted_h, tracked_h,
        "tracked stdlib/sn-bridge/abi/sn_bridge.h drifted from emit_c11"
    );

    if let Some((cc, cc_driver, c_std)) = detect_c11_cc() {
        let driver = out_dir.join("driver.c");
        fs::write(
            &driver,
            "#include \"sn_bridge.h\"\nint main(void) { return sn_sn_bridge_parity_suite() == 0u ? 0 : 1; }\n",
        )
        .map_err(|e| e.to_string())?;
        let bin = out_dir.join(if cfg!(windows) { "run.exe" } else { "run" });
        let mut cmd = build_local_cc_cmd(
            &cc,
            cc_driver,
            c_std,
            &abi_dir,
            &[
                std::path::Path::new("sn_bridge.c"),
                std::path::Path::new("driver.c"),
            ],
            &bin,
            false,
            true,
        );
        cmd.current_dir(&out_dir);
        let build = cmd.output().map_err(|e| format!("spawn {cc}: {e}"))?;
        assert!(
            build.status.success(),
            "C11 compile failed:\n{}\n{}",
            String::from_utf8_lossy(&build.stdout),
            String::from_utf8_lossy(&build.stderr)
        );
        let run = Command::new(&bin)
            .output()
            .map_err(|e| format!("run sn_bridge c11: {e}"))?;
        assert!(
            run.status.success(),
            "C11 sn_sn_bridge_parity_suite failed ({:?}): {}",
            run.status.code(),
            String::from_utf8_lossy(&run.stderr)
        );
    }

    // 4. Backend Tier 2: wasm32 / WASI 0.3 emission + V8 parity when node is available.
    let wasm_dir = dir.join("wasm");
    let wasm_dir_str = wasm_dir.to_string_lossy();
    common::run_srx_sn(
        &srx_sn,
        &[
            "pkg-emit-wasm",
            "--profile",
            "host",
            "--locked",
            "--out-dir",
            &wasm_dir_str,
            &manifest_str,
        ],
    )?;
    let wasm_path = wasm_dir.join("sn_bridge.wasm");
    let wasm_bytes = fs::read(&wasm_path).map_err(|e| format!("read sn_bridge.wasm: {e}"))?;
    let wit_source = fs::read_to_string(wasm_dir.join("sn_bridge.wit"))
        .map_err(|e| format!("read sn_bridge.wit: {e}"))?;
    assert!(wasm_bytes.starts_with(b"\0asm\x01\0\0\0"));
    assert!(
        wasm_bytes.len() <= 64 * 1024,
        "sn_bridge.wasm exceeded 64 KiB budget: {} B",
        wasm_bytes.len()
    );
    assert!(!wit_source.is_empty());

    if Command::new("node").arg("--version").output().is_ok() {
        let wasm_json_path = wasm_path
            .display()
            .to_string()
            .replace('\\', "\\\\")
            .replace('"', "\\\"");
        let js = format!(
            "const fs=require('fs');const b=fs.readFileSync(\"{wasm_json_path}\");if(!WebAssembly.validate(b))process.exit(2);const i=new WebAssembly.Instance(new WebAssembly.Module(b),{{}});process.exit(i.exports.sn_bridge_parity_suite()===0?0:1);"
        );
        let out = Command::new("node")
            .args(["-e", &js])
            .output()
            .map_err(|e| format!("spawn node: {e}"))?;
        assert!(
            out.status.success(),
            "WASM sn_bridge_parity_suite failed ({:?}): {}",
            out.status.code(),
            String::from_utf8_lossy(&out.stderr)
        );
    }

    // 5. Cross-check Rust canonical_seams() descriptors against stdlib/sn-bridge/src/codegen.sn.
    let seams = schema::canonical_seams();
    let expected: &[(usize, usize, usize, usize)] = &[
        (2, 4, 16, 4),
        (2, 3, 16, 4),
        (2, 1, 16, 4),
        (2, 3, 16, 8),
        (1, 4, 24, 8),
    ];
    assert_eq!(seams.len(), expected.len());
    for (spec, &(sc, oc, sz, al)) in seams.iter().zip(expected.iter()) {
        assert_eq!(
            spec.structs.len(),
            sc,
            "struct count for {}",
            spec.seam_name
        );
        assert_eq!(spec.ops.len(), oc, "op count for {}", spec.seam_name);
        let layout = spec.structs[0].layout();
        assert_eq!(
            layout.size, sz,
            "primary struct size for {}",
            spec.seam_name
        );
        assert_eq!(
            layout.align, al,
            "primary struct align for {}",
            spec.seam_name
        );
    }

    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn g3_ade_rollback_switches_and_srx_lint_shadow_parity() -> Result<(), String> {
    assert_eq!(AdeCrate::ALL.len(), 7);
    assert_eq!(AdeCrate::Srxd.track(), AdeTrack::TrackA);
    assert_eq!(AdeCrate::SrxPty.track(), AdeTrack::TrackA);
    assert_eq!(AdeCrate::SrxEditor.track(), AdeTrack::TrackB);
    assert_eq!(AdeCrate::SrxKit.track(), AdeTrack::TrackB);
    assert_eq!(AdeCrate::SrxAgent.track(), AdeTrack::TrackB);
    assert_eq!(AdeCrate::SrxVcs.track(), AdeTrack::TrackB);
    assert_eq!(AdeCrate::SrxLint.track(), AdeTrack::TrackB);
    assert_eq!(AdeCrate::SrxLint.env_key(), "SRX_BACKEND_SRX_LINT");

    assert_eq!(
        runtime::resolve_ade_backend_route_with(AdeCrate::SrxLint, |_| None),
        Ok(BackendRoute::Rust)
    );
    assert_eq!(
        runtime::resolve_ade_backend_route_with(AdeCrate::SrxLint, |_| Some("rust".to_owned())),
        Ok(BackendRoute::Rust)
    );
    assert_eq!(
        runtime::resolve_ade_backend_route_with(AdeCrate::SrxLint, |_| Some("sn".to_owned())),
        Ok(BackendRoute::Sn)
    );
    assert_eq!(
        runtime::resolve_ade_backend_route_with(AdeCrate::SrxLint, |_| Some("invalid".to_owned())),
        Err(BridgeStatus::InvalidRoute)
    );

    let bin = env!("CARGO_BIN_EXE_sn-bridge");
    let list_ade = Command::new(bin)
        .arg("list-ade")
        .output()
        .map_err(|e| e.to_string())?;
    assert!(list_ade.status.success());
    let ade_out = String::from_utf8_lossy(&list_ade.stdout);
    assert!(ade_out.contains("srxd\tsrxd\ttrack_a\tSRX_BACKEND_SRXD"));
    assert!(ade_out.contains("srx_lint\tsrx-lint\ttrack_b\tSRX_BACKEND_SRX_LINT"));

    if let Some((cc, cc_driver, c_std)) = detect_c11_cc() {
        let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let repo_root = manifest_dir
            .parent()
            .and_then(|p| p.parent())
            .ok_or("failed locating repo root")?;
        let manifest_path = repo_root.join("stdlib/sharbh-core/sn.toml");
        let manifest_str = manifest_path.to_string_lossy();
        let srx_sn = common::srx_sn_bin(repo_root)?;

        let dir = temp_dir("g3-lint-shadow");
        let out_dir = dir.join("c11");
        let abi_dir = out_dir.join("abi");
        let out_str = out_dir.to_string_lossy();
        let abi_str = abi_dir.to_string_lossy();
        common::run_srx_sn(
            &srx_sn,
            &[
                "pkg-emit-c11",
                "--profile",
                "rp2350",
                "--trap-sink",
                "inline",
                "--locked",
                "--out-dir",
                &out_str,
                "--abi-dir",
                &abi_str,
                &manifest_str,
            ],
        )?;
        let driver = out_dir.join("driver.c");
        let driver_c = "\
#include <stdint.h>
#include <stdio.h>
#include \"sharbh_core.h\"

int main(void) {
    const uint32_t words[] = {0u, 14u, 20u, 21u, 25u, 26u};
    const uint32_t clusters[] = {0u, 3u, 4u};
    for (uint64_t kind = 0u; kind < 2u; kind++) {
        for (size_t wi = 0u; wi < 6u; wi++) {
            for (size_t ci = 0u; ci < 3u; ci++) {
                for (uint8_t filler = 0u; filler < 2u; filler++) {
                    for (uint8_t contr = 0u; contr < 2u; contr++) {
                        for (uint8_t secret = 0u; secret < 2u; secret++) {
                            srx_lint__SentenceMetrics_t m;
                            m.kind = kind;
                            m.word_count = words[wi];
                            m.max_noun_cluster = clusters[ci];
                            m.has_filler_verb = filler;
                            m.has_contraction = contr;
                            m.has_secret_prefix = secret;
                            printf(\"%llu\\n\", (unsigned long long)sn_lint__lint_check_sentence(&m));
                        }
                    }
                }
            }
        }
    }
    return 0;
}
";
        fs::write(&driver, driver_c).map_err(|e| e.to_string())?;
        let exe = out_dir.join(if cfg!(windows) {
            "shadow.exe"
        } else {
            "shadow"
        });
        let mut cmd = build_local_cc_cmd(
            &cc,
            cc_driver,
            c_std,
            &abi_dir,
            &[
                std::path::Path::new("sharbh_core.c"),
                std::path::Path::new("driver.c"),
            ],
            &exe,
            false,
            true,
        );
        cmd.current_dir(&out_dir);
        let build = cmd.output().map_err(|e| format!("spawn {cc}: {e}"))?;
        assert!(
            build.status.success(),
            "G3 C11 compile failed:\n{}\n{}",
            String::from_utf8_lossy(&build.stdout),
            String::from_utf8_lossy(&build.stderr)
        );
        let run = Command::new(&exe)
            .output()
            .map_err(|e| format!("run g3 shadow: {e}"))?;
        assert!(
            run.status.success(),
            "G3 shadow driver failed: {}",
            String::from_utf8_lossy(&run.stderr)
        );

        let mut expected = String::new();
        for kind in 0u64..2 {
            for words in [0u32, 14, 20, 21, 25, 26] {
                for cluster in [0u32, 3, 4] {
                    for filler in [false, true] {
                        for contr in [false, true] {
                            for secret in [false, true] {
                                let code = if secret {
                                    5u64
                                } else if contr {
                                    4
                                } else if filler {
                                    3
                                } else if cluster > 3 {
                                    2
                                } else if words > if kind == 0 { 20 } else { 25 } {
                                    1
                                } else {
                                    0
                                };
                                expected.push_str(&format!("{code}\n"));
                            }
                        }
                    }
                }
            }
        }
        let actual = String::from_utf8_lossy(&run.stdout).replace("\r\n", "\n");
        assert_eq!(actual, expected, "G3 srx-lint shadow parity mismatch");
        let _ = fs::remove_dir_all(&dir);
    }
    Ok(())
}

#[test]
fn g12_ten_thousand_mid_flight_drain_cancels_zero_stale_writes() -> Result<(), String> {
    let mut host = FoundationHost::<16>::new();
    for i in 0u32..10_000 {
        let lease = host.open_stream().map_err(|e| format!("iter {i}: {e:?}"))?;
        assert_eq!(
            host.submit_stream_frame(StreamFrameMeta {
                lease_raw: lease.raw(),
                stream_id: i,
                payload_len: 16,
                flags: FLAG_SECRET_IN_ARENA,
                epoch: i,
            }),
            Err(BridgeStatus::SecretDenied)
        );
        let sent = host
            .submit_stream_frame(StreamFrameMeta {
                lease_raw: lease.raw(),
                stream_id: i,
                payload_len: 64,
                flags: 0,
                epoch: i,
            })
            .map_err(|e| format!("iter {i} submit: {e:?}"))?;
        assert_eq!(sent, 64);
        host.begin_stream_drain(lease)
            .map_err(|e| format!("iter {i} begin_drain: {e:?}"))?;
        assert_eq!(
            host.submit_stream_frame(StreamFrameMeta {
                lease_raw: lease.raw(),
                stream_id: i,
                payload_len: 8,
                flags: 0,
                epoch: i,
            }),
            Err(BridgeStatus::InvalidHandle)
        );
        host.complete_stream_drain(lease)
            .map_err(|e| format!("iter {i} complete_drain: {e:?}"))?;
        assert_eq!(
            host.submit_stream_frame(StreamFrameMeta {
                lease_raw: lease.raw(),
                stream_id: i,
                payload_len: 8,
                flags: 0,
                epoch: i,
            }),
            Err(BridgeStatus::StaleGeneration)
        );
    }

    if let Some((cc, cc_driver, c_std)) = detect_c11_cc() {
        let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let repo_root = manifest_dir
            .parent()
            .and_then(|p| p.parent())
            .ok_or("failed locating repo root")?;
        let manifest_path = repo_root.join("stdlib/sharbh-core/sn.toml");
        let manifest_str = manifest_path.to_string_lossy();
        let srx_sn = common::srx_sn_bin(repo_root)?;

        let dir = temp_dir("g12-srxd-drain");
        let out_dir = dir.join("c11");
        let abi_dir = out_dir.join("abi");
        let out_str = out_dir.to_string_lossy();
        let abi_str = abi_dir.to_string_lossy();
        common::run_srx_sn(
            &srx_sn,
            &[
                "pkg-emit-c11",
                "--profile",
                "rp2350",
                "--trap-sink",
                "inline",
                "--locked",
                "--out-dir",
                &out_str,
                "--abi-dir",
                &abi_str,
                &manifest_str,
            ],
        )?;
        let driver = out_dir.join("driver.c");
        let driver_c = "\
#include <stdint.h>
#include \"sharbh_core.h\"

int main(void) {
    srx_srxd__DaemonState16_t d = sn_srxd__daemon_new();
    for (uint32_t i = 0u; i < 10000u; i++) {
        srx_res_handle_u64_srxd__DaemonError_t opened = sn_srxd__daemon_open_session(&d, 1u, i & 7u);
        if (!opened.is_ok) {
            return 1;
        }
        uint64_t h = opened.data.ok;
        if (!sn_srxd__daemon_drain_session(&d, h).is_ok) {
            return 2;
        }
        if (!sn_srxd__daemon_finish_drain(&d, h).is_ok) {
            return 3;
        }
        if (sn_srxd__daemon_close_session(&d, h).is_ok) {
            return 4;
        }
    }
    if (d.active_sessions != 0u || d.total_accepted != 10000ull) {
        return 5;
    }
    return 0;
}
";
        fs::write(&driver, driver_c).map_err(|e| e.to_string())?;
        let exe = out_dir.join(if cfg!(windows) { "drain.exe" } else { "drain" });
        let mut cmd = build_local_cc_cmd(
            &cc,
            cc_driver,
            c_std,
            &abi_dir,
            &[
                std::path::Path::new("sharbh_core.c"),
                std::path::Path::new("driver.c"),
            ],
            &exe,
            false,
            true,
        );
        cmd.current_dir(&out_dir);
        let build = cmd.output().map_err(|e| format!("spawn {cc}: {e}"))?;
        assert!(
            build.status.success(),
            "G12 C11 compile failed:\n{}\n{}",
            String::from_utf8_lossy(&build.stdout),
            String::from_utf8_lossy(&build.stderr)
        );
        let run = Command::new(&exe)
            .output()
            .map_err(|e| format!("run g12 drain: {e}"))?;
        assert!(
            run.status.success(),
            "G12 drain stress failed ({:?}): {}",
            run.status.code(),
            String::from_utf8_lossy(&run.stderr)
        );
        let _ = fs::remove_dir_all(&dir);
    }
    Ok(())
}

#[test]
fn g16_stdlib_base_and_sys_tracked_abi_headers_zero_drift() -> Result<(), String> {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let repo_root = manifest_dir
        .parent()
        .and_then(|p| p.parent())
        .ok_or("failed locating repo root")?;

    let srx_sn = common::srx_sn_bin(repo_root)?;
    let emit_root = temp_dir("g16-stdlib-emit");
    let mut include_flags = Vec::new();
    for (dir_name, crate_name, header_name) in [
        ("stdlib/sn-base", "sn_base", "sn_base.h"),
        ("stdlib/sn-sys", "sn_sys", "sn_sys.h"),
    ] {
        let pkg_dir = repo_root.join(dir_name);
        let manifest_path = pkg_dir.join("sn.toml");
        let manifest_str = manifest_path.to_string_lossy();
        let out_dir = emit_root.join(crate_name);
        let out_abi = out_dir.join("abi");
        let out_str = out_dir.to_string_lossy();
        let out_abi_str = out_abi.to_string_lossy();
        // HostOsSlab is required because sn-base::crypto declares Aes256GcmSivHostOnly (G17.4).
        common::run_srx_sn(
            &srx_sn,
            &[
                "pkg-emit-c11",
                "--profile",
                "host",
                "--trap-sink",
                "inline",
                "--locked",
                "--out-dir",
                &out_str,
                "--abi-dir",
                &out_abi_str,
                &manifest_str,
            ],
        )?;
        let emitted_h = fs::read_to_string(out_abi.join(header_name))
            .map_err(|e| format!("read emitted {header_name}: {e}"))?;
        let abi_dir = pkg_dir.join("abi");
        let tracked_h_path = abi_dir.join(header_name);
        let tracked_h = fs::read_to_string(&tracked_h_path)
            .map_err(|e| format!("read {}: {e}", tracked_h_path.display()))?;
        assert_eq!(
            emitted_h,
            tracked_h,
            "tracked {} drifted from emit_c11",
            tracked_h_path.display()
        );
        assert!(tracked_h.contains("#define SRX_ABI_VERSION 1u"));
        include_flags.push(abi_dir);
    }
    let _ = fs::remove_dir_all(&emit_root);

    if let Some((cc, cc_driver, c_std)) = detect_c11_cc() {
        let dir = temp_dir("g16-stdlib-headers");
        for (idx, (crate_name, header_name)) in [("sn_base", "sn_base.h"), ("sn_sys", "sn_sys.h")]
            .into_iter()
            .enumerate()
        {
            let inc = &include_flags[idx];
            let tu = dir.join(format!("check_{crate_name}.c"));
            let obj = dir.join(if cc_driver == CcDriver::GnuClang {
                format!("check_{crate_name}.o")
            } else {
                format!("check_{crate_name}.obj")
            });
            fs::write(
                &tu,
                format!("#include \"{header_name}\"\nint g16_{crate_name}_ok(void) {{ return (int)SRX_ABI_VERSION; }}\n"),
            )
            .map_err(|e| e.to_string())?;
            let mut cmd = build_local_cc_cmd(&cc, cc_driver, c_std, inc, &[&tu], &obj, true, false);
            let out = cmd.output().map_err(|e| format!("spawn {cc}: {e}"))?;
            assert!(
                out.status.success(),
                "strict C11 header check failed for {header_name}:\n{}\n{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );
        }
        let _ = fs::remove_dir_all(&dir);
    }
    Ok(())
}

#[test]
fn g17_7_mtu_1280_1500_multi_segment_client_hello_and_zero_canary_leaks() -> Result<(), String> {
    let mut share = [0u8; pqc_mtu::X25519MLKEM768_CLIENT_SHARE_BYTES];
    for (i, b) in share.iter_mut().enumerate() {
        *b = ((i * 37 + 13) & 0xFF) as u8;
    }
    let hello = pqc_mtu::build_x25519_mlkem768_client_hello("relay.sharbh.local", &share, 256);
    assert!(
        hello.len() > pqc_mtu::ETH_STD_MTU,
        "expected ClientHello > 1500 B, got {}",
        hello.len()
    );

    let mut host = FoundationHost::<4>::new();
    let (seg_1280, re_1280) =
        pqc_mtu::transfer_client_hello_over_host(&mut host, &hello, pqc_mtu::IPV6_MIN_MTU, 0)
            .map_err(|e| format!("1280 B MTU transfer failed: {e:?}"))?;
    assert!(seg_1280 >= 2);
    assert_eq!(re_1280, hello);
    assert_eq!(
        pqc_mtu::parse_x25519_mlkem768_key_share(&re_1280),
        Ok(share.as_slice())
    );

    let (seg_1500, re_1500) =
        pqc_mtu::transfer_client_hello_over_host(&mut host, &hello, pqc_mtu::ETH_STD_MTU, 0)
            .map_err(|e| format!("1500 B MTU transfer failed: {e:?}"))?;
    assert!(seg_1500 >= 2);
    assert_eq!(re_1500, hello);
    assert_eq!(
        pqc_mtu::parse_x25519_mlkem768_key_share(&re_1500),
        Ok(share.as_slice())
    );

    let frag_512 = pqc_mtu::fragment_tls_handshake_records(&hello, 512)
        .map_err(|e| format!("512 B TLS record fragmentation failed: {e:?}"))?;
    let (seg_frag, re_frag) =
        pqc_mtu::transfer_client_hello_over_host(&mut host, &frag_512, pqc_mtu::IPV6_MIN_MTU, 0)
            .map_err(|e| format!("fragmented TLS record transfer failed: {e:?}"))?;
    assert!(seg_frag >= 2);
    assert_eq!(re_frag, frag_512);
    assert_eq!(
        pqc_mtu::parse_x25519_mlkem768_key_share_records(&re_frag),
        Ok(share)
    );

    // Negative: below IPv6 minimum MTU fails closed.
    assert_eq!(
        pqc_mtu::transfer_client_hello_over_host(&mut host, &hello, 576, 0),
        Err(BridgeStatus::SchemaUnsupported)
    );

    // Negative: FLAG_SECRET_IN_ARENA fails closed and drains slot cleanly (no leak).
    assert_eq!(
        pqc_mtu::transfer_client_hello_over_host(
            &mut host,
            &hello,
            pqc_mtu::IPV6_MIN_MTU,
            FLAG_SECRET_IN_ARENA
        ),
        Err(BridgeStatus::SecretDenied)
    );
    let (seg_after, _) =
        pqc_mtu::transfer_client_hello_over_host(&mut host, &hello, pqc_mtu::IPV6_MIN_MTU, 0)
            .map_err(|e| format!("post-deny transfer failed: {e:?}"))?;
    assert!(seg_after >= 2);

    // Negative: truncated / downgraded 32-byte X25519-only key_share fails closed.
    let truncated = &hello[..hello.len() - 40];
    assert_eq!(
        pqc_mtu::parse_x25519_mlkem768_key_share(truncated),
        Err(BridgeStatus::SchemaUnsupported)
    );
    // Craft a minimal ClientHello carrying X25519 (0x001d, 32 B) instead of X25519MLKEM768.
    let x25519_ext: [u8; 42] = [
        0x00, 0x33, 0x00, 0x26, // key_share ext len = 38
        0x00, 0x24, // client_shares len = 36
        0x00, 0x1d, 0x00, 0x20, // X25519, len = 32
        0xAA, 0xAA, 0xAA, 0xAA, 0xAA, 0xAA, 0xAA, 0xAA, 0xAA, 0xAA, 0xAA, 0xAA, 0xAA, 0xAA, 0xAA,
        0xAA, 0xAA, 0xAA, 0xAA, 0xAA, 0xAA, 0xAA, 0xAA, 0xAA, 0xAA, 0xAA, 0xAA, 0xAA, 0xAA, 0xAA,
        0xAA, 0xAA,
    ];
    let mut down_body = vec![0x03, 0x03];
    down_body.extend_from_slice(&[0u8; 32]);
    down_body.push(0x00);
    down_body.extend_from_slice(&[0x00, 0x02, 0x13, 0x01, 0x01, 0x00]);
    down_body.extend_from_slice(&(x25519_ext.len() as u16).to_be_bytes());
    down_body.extend_from_slice(&x25519_ext);
    let down_hs_len = down_body.len() as u32;
    let down_rec_len = (down_hs_len + 4) as u16;
    let mut downgraded = vec![0x16, 0x03, 0x01];
    downgraded.extend_from_slice(&down_rec_len.to_be_bytes());
    downgraded.push(0x01);
    downgraded.extend_from_slice(&down_hs_len.to_be_bytes()[1..4]);
    downgraded.extend_from_slice(&down_body);
    assert_eq!(
        pqc_mtu::parse_x25519_mlkem768_key_share(&downgraded),
        Err(BridgeStatus::SchemaUnsupported)
    );

    // Telemetry canary scrub across OTLP JSON, .srxcap, and srx doctor records.
    let samples = [
        "{\"span\":\"pqc.handshake\",\"err\":\"SRX-PQC-SK1:canary_key_01\"}",
        "srxcap record key=SRX-PQC-WRAP1:canary_wrap_02 aws=AKIAIOSFODNN7EXAMPLE",
        "srx doctor: token=ghp_canarytoken123456\n-----BEGIN PRIVATE KEY-----\nMIIE_CANARY\n-----END PRIVATE KEY-----",
    ];
    for raw in samples {
        let scrubbed = pqc_mtu::scrub_telemetry_record(raw);
        assert!(
            !pqc_mtu::contains_secret_canary(&scrubbed),
            "unredacted canary prefix remained: {scrubbed}"
        );
        for leak in [
            "canary_key_01",
            "canary_wrap_02",
            "AKIAIOSFODNN7EXAMPLE",
            "ghp_canarytoken123456",
            "MIIE_CANARY",
        ] {
            assert!(
                !scrubbed.contains(leak),
                "canary leaked ({leak}): {scrubbed}"
            );
        }
    }
    Ok(())
}

#[test]
fn cli_binary_sanitizes_stderr_enforces_arg_bounds_and_rejects_non_utf8() -> Result<(), String> {
    let bin = env!("CARGO_BIN_EXE_sn-bridge");

    let evil_cmd = "\x1b[31m\x1b]0;title\x07\rspoof\u{202E}SRX-PQC-SK1:cli_canary_999";
    let bad = Command::new(bin)
        .arg(evil_cmd)
        .output()
        .map_err(|e| e.to_string())?;
    assert!(!bad.status.success());
    let stderr = String::from_utf8_lossy(&bad.stderr);
    assert!(
        stderr.contains("[REDACTED:K-INV-12]"),
        "expected redacted canary tag in stderr: {stderr:?}"
    );
    assert!(!stderr.contains('\x1b'));
    assert!(!stderr.contains('\r'));
    assert!(!stderr.contains('\u{202E}'));
    assert!(!stderr.contains("cli_canary_999"));

    let split_cmd = "SRX-PQC-\rSK1:cli_cr_split Bea\x1b[31mrer cli_bearer_split";
    let split_bad = Command::new(bin)
        .arg(split_cmd)
        .output()
        .map_err(|e| e.to_string())?;
    assert!(!split_bad.status.success());
    let split_stderr = String::from_utf8_lossy(&split_bad.stderr);
    assert!(
        split_stderr.contains("[REDACTED:K-INV-12]"),
        "expected redacted canary tag in stderr: {split_stderr:?}"
    );
    assert!(!split_stderr.contains('\x1b'));
    assert!(!split_stderr.contains('\r'));
    assert!(!split_stderr.contains("cli_cr_split"));
    assert!(!split_stderr.contains("cli_bearer_split"));

    let over_seam = "s".repeat(4_097);
    let long_seam = Command::new(bin)
        .args(["emit", "--seam", &over_seam, "--out-dir", "/tmp/out"])
        .output()
        .map_err(|e| e.to_string())?;
    assert!(!long_seam.status.success());
    assert!(String::from_utf8_lossy(&long_seam.stderr).contains("exceeds maximum length"));

    let many_args: Vec<String> = (0..65).map(|i| format!("arg{i}")).collect();
    let too_many = Command::new(bin)
        .args(&many_args)
        .output()
        .map_err(|e| e.to_string())?;
    assert!(!too_many.status.success());
    assert!(String::from_utf8_lossy(&too_many.stderr).contains("Too many CLI arguments"));

    #[cfg(unix)]
    {
        use std::ffi::OsString;
        use std::os::unix::ffi::OsStringExt as _;

        let non_utf8 = OsString::from_vec(vec![0xFF, 0xFE]);
        let res = Command::new(bin)
            .arg(non_utf8)
            .output()
            .map_err(|e| e.to_string())?;
        assert_eq!(res.status.code(), Some(1));
        assert!(
            String::from_utf8_lossy(&res.stderr).contains("CLI arguments must be valid UTF-8.")
        );
    }
    Ok(())
}
