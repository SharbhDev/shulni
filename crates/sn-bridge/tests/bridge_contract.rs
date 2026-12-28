//! End-to-end contract tests for `sn-bridge` (`specs/abi.md` §1–3, `features/interop.md` §3).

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

fn detect_c11_cc() -> Option<(String, bool)> {
    if let Ok(explicit) = std::env::var("SRX_SN_CC")
        && !explicit.trim().is_empty()
    {
        let bin = explicit.trim().to_owned();
        let lower = bin.to_ascii_lowercase();
        return Some((bin, lower == "cl" || lower.ends_with("cl.exe")));
    }
    if cfg!(target_env = "msvc") && Command::new("cl").output().is_ok() {
        return Some(("cl".to_owned(), true));
    }
    for cand in ["clang", "gcc", "cc"] {
        if Command::new(cand).arg("--version").output().is_ok() {
            return Some((cand.to_owned(), false));
        }
    }
    None
}

#[test]
fn all_five_canonical_seams_emit_valid_sn_c11_headers_and_compile_strict_c11() -> Result<(), String>
{
    let seams = schema::canonical_seams();
    assert_eq!(seams.len(), 5);
    let dir = temp_dir("all-seams");
    let mut includes = String::new();

    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let tracked_abi_dir = manifest_dir.join("abi");
    let rustc_bin = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".to_owned());

    for spec in &seams {
        let emitted = codegen::emit_seam(spec).map_err(|e| e.join("; "))?;
        let ast =
            srx_sn::frontend::parse_module(&format!("{}.sn", spec.seam_name), &emitted.sn_source)
                .map_err(|e| format!("parse {}.sn failed: {e:?}", spec.seam_name))?;
        let formatted = srx_sn::frontend::format_module(&ast);
        assert_eq!(
            emitted.sn_source, formatted,
            "emitted {}.sn is not canonical",
            spec.seam_name
        );
        let ir = srx_sn::check_source(&format!("{}.sn", spec.seam_name), &emitted.sn_source)
            .map_err(|e| format!("check {}.sn failed: {e:?}", spec.seam_name))?;
        assert!(
            ir.no_trap_fns >= 1,
            "expected >= 1 @no_trap fn in {}.sn",
            spec.seam_name
        );
        let _c11 = srx_sn::c11::emit_c11(&ir, spec.seam_name)
            .map_err(|e| format!("emit_c11 {} failed: {e:?}", spec.seam_name))?;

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
        assert!(emitted.c11_header.contains("_Static_assert(sizeof("));
        assert!(emitted.c11_header.contains("_Static_assert(offsetof("));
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

    if let Some((cc, is_msvc)) = detect_c11_cc() {
        let tu = dir.join("verify_all.c");
        let obj = dir.join(if is_msvc {
            "verify_all.obj"
        } else {
            "verify_all.o"
        });
        let c_body = format!(
            "{includes}\nint srx_bridge_verify_dummy(void) {{ return (int)SRX_ABI_VERSION; }}\n"
        );
        fs::write(&tu, c_body).map_err(|e| format!("write verify_all.c: {e}"))?;
        let mut cmd = Command::new(&cc);
        if is_msvc {
            cmd.args(["/nologo", "/std:c11", "/W4", "/WX", "/permissive-", "/c"])
                .arg(format!("/I{}", dir.display()))
                .arg(&tu)
                .arg(format!("/Fo:{}", obj.display()));
        } else {
            cmd.args([
                "-std=c11",
                "-pedantic-errors",
                "-Wall",
                "-Wextra",
                "-Werror",
                "-c",
            ])
            .arg("-I")
            .arg(&dir)
            .arg(&tu)
            .arg("-o")
            .arg(&obj);
        }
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

    // 1. Canonical formatting idempotence across all 8 .sn files.
    let entries = fs::read_dir(&src_dir).map_err(|e| format!("read {src_dir:?}: {e}"))?;
    let mut sn_count = 0usize;
    for entry in entries {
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
    assert_eq!(sn_count, 8, "expected 7 ADE core modules + lib.sn");

    // 2. McuStaticVault (G5) zero-Alloc check + 256 KiB SRAM bound + SHA-256 sn.lock verification.
    let manifest_path = pkg_dir.join("sn.toml");
    let (loaded, ir_mod) = srx_sn::pkg::check_package_with_profile(
        &manifest_path,
        srx_sn::ir::TargetProfile::McuStaticVault,
    )
    .map_err(|e| format!("check sharbh_core mcu: {e:?}"))?;
    for f in &ir_mod.functions {
        assert!(
            !f.inferred_effects.contains(srx_sn::frontend::Effect::Alloc),
            "sharbh_core::{} unexpectedly requires Alloc",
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
        "sharbh_core exceeds 256 KiB static SRAM budget: structs={total_struct_bytes} frame={max_frame_bytes}"
    );
    let lock_text =
        fs::read_to_string(pkg_dir.join("sn.lock")).map_err(|e| format!("read sn.lock: {e}"))?;
    srx_sn::pkg::verify_lockfile(&lock_text, &loaded.lock)?;
    assert!(
        ir_mod.no_trap_fns >= 16,
        "expected >= 16 @no_trap fns in sharbh-core, got {}",
        ir_mod.no_trap_fns
    );
    assert!(
        ir_mod.requires_guard_fns >= 10,
        "expected >= 10 requires-else guards in sharbh-core, got {}",
        ir_mod.requires_guard_fns
    );

    let dir = temp_dir("sharbh-core-tier12");

    // 3. Backend Tier 1: tracked G16 abi header + strict ISO C11 (+ UBSan on Unix/macOS) execution.
    let c11_art = srx_sn::c11::emit_c11(&ir_mod, "sharbh_core")
        .map_err(|e| format!("emit_c11 sharbh_core: {e:?}"))?;
    let tracked_h_path = pkg_dir.join("abi/sharbh_core.h");
    let tracked_h = fs::read_to_string(&tracked_h_path)
        .map_err(|e| format!("read {}: {e}", tracked_h_path.display()))?;
    assert_eq!(
        c11_art.header_source, tracked_h,
        "tracked stdlib/sharbh-core/abi/sharbh_core.h drifted from emit_c11"
    );

    // G7 platform trap-sink check: verify defense-in-depth checks map cleanly in .map.yaml v2.
    let platform_art = srx_sn::c11::emit_c11_with_options(
        &ir_mod,
        "sharbh_core",
        srx_sn::c11::C11Options {
            contract_mode: srx_sn::c11::ContractMode::Erase,
            target_profile: srx_sn::ir::TargetProfile::McuStaticVault,
            emit_line_directives: false,
            emit_dwarf: false,
            trap_sink: srx_sn::c11::TrapSink::Platform,
            emit_trap_shim: false,
        },
    )
    .map_err(|e| format!("emit_c11 platform sharbh_core: {e:?}"))?;
    let parsed_map = srx_sn::c11::parse_source_map_v2_yaml(&platform_art.source_map_yaml)?;
    assert_eq!(parsed_map.schema_version, 2);
    assert_eq!(parsed_map.profile, "rp2350");
    assert_eq!(parsed_map.trap_sink, "platform");
    assert!(
        !parsed_map.trap_sites.is_empty(),
        "expected mapped defense-in-depth trap sites in sharbh-core"
    );
    let mut seen_site_ids = std::collections::BTreeSet::<u32>::new();
    for site in &parsed_map.trap_sites {
        assert_ne!(site.mod_tag_24, 0, "mod_tag_24 must be non-zero");
        assert_ne!(site.fn_tag_24, 0, "fn_tag_24 must be non-zero");
        assert!(site.local_idx >= 1, "local_idx must be >= 1");
        assert!(site.fault_kind <= 11, "fault_kind out of range");
        assert!(!site.fn_name.is_empty(), "trap site fn_name missing");
        assert!(!site.body_hash.is_empty(), "trap site body_hash missing");
        assert!(
            seen_site_ids.insert(site.site_id),
            "duplicate site_id 0x{:08x} in sharbh-core .map.yaml",
            site.site_id
        );
    }
    assert!(
        platform_art
            .c_source
            .contains("extern void sn_platform_trap(uint32_t fault_kind_word, uint32_t site_id);"),
        "missing sn_platform_trap declaration in platform-sink sharbh-core C11"
    );

    if let Some((cc, is_msvc)) = detect_c11_cc() {
        let out_dir = dir.join("c11");
        let abi_dir = out_dir.join("abi");
        srx_sn::c11::write_artifacts(&c11_art, &out_dir, &abi_dir, "sharbh_core")?;
        let driver = out_dir.join("driver.c");
        fs::write(
            &driver,
            "#include \"sharbh_core.h\"\nint main(void) { return sn_sharbh_core_parity_suite() == 0u ? 0 : 1; }\n",
        )
        .map_err(|e| e.to_string())?;
        let bin = out_dir.join(if cfg!(windows) { "run.exe" } else { "run" });
        let mut cmd = Command::new(&cc);
        cmd.current_dir(&out_dir);
        if is_msvc {
            cmd.args(["/nologo", "/std:c11", "/W4", "/WX", "/permissive-"])
                .arg(format!("/I{}", abi_dir.display()))
                .arg("sharbh_core.c")
                .arg("driver.c")
                .arg(format!("/Fe:{}", bin.display()));
        } else {
            cmd.args([
                "-std=c11",
                "-pedantic-errors",
                "-Wall",
                "-Wextra",
                "-Werror",
            ]);
            if cfg!(unix) {
                cmd.arg("-fsanitize=undefined");
            }
            cmd.arg("-I")
                .arg(&abi_dir)
                .arg("sharbh_core.c")
                .arg("driver.c")
                .arg("-o")
                .arg(&bin);
        }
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
    let wasm_art = srx_sn::wasm::emit_wasm(&ir_mod, "sharbh_core")
        .map_err(|e| format!("emit_wasm sharbh_core: {e:?}"))?;
    assert!(wasm_art.wasm_bytes.starts_with(b"\0asm\x01\0\0\0"));
    assert!(
        wasm_art.wasm_bytes.len() <= 64 * 1024,
        "sharbh_core.wasm exceeded 64 KiB budget: {} B",
        wasm_art.wasm_bytes.len()
    );
    assert!(!wasm_art.wit_source.is_empty());

    if Command::new("node").arg("--version").output().is_ok() {
        let wasm_path = dir.join("sharbh_core.wasm");
        fs::write(&wasm_path, &wasm_art.wasm_bytes).map_err(|e| e.to_string())?;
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

    if let Some((cc, is_msvc)) = detect_c11_cc() {
        let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let repo_root = manifest_dir
            .parent()
            .and_then(|p| p.parent())
            .ok_or("failed locating repo root")?;
        let manifest_path = repo_root.join("stdlib/sharbh-core/sn.toml");
        let (_loaded, ir_mod) = srx_sn::pkg::check_package_with_profile(
            &manifest_path,
            srx_sn::ir::TargetProfile::McuStaticVault,
        )
        .map_err(|e| format!("check sharbh_core mcu: {e:?}"))?;
        let c11_art = srx_sn::c11::emit_c11(&ir_mod, "sharbh_core")
            .map_err(|e| format!("emit_c11 sharbh_core: {e:?}"))?;

        let dir = temp_dir("g3-lint-shadow");
        let out_dir = dir.join("c11");
        let abi_dir = out_dir.join("abi");
        srx_sn::c11::write_artifacts(&c11_art, &out_dir, &abi_dir, "sharbh_core")?;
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
        let mut cmd = Command::new(&cc);
        cmd.current_dir(&out_dir);
        if is_msvc {
            cmd.args(["/nologo", "/std:c11", "/W4", "/WX", "/permissive-"])
                .arg(format!("/I{}", abi_dir.display()))
                .arg("sharbh_core.c")
                .arg("driver.c")
                .arg(format!("/Fe:{}", exe.display()));
        } else {
            cmd.args([
                "-std=c11",
                "-pedantic-errors",
                "-Wall",
                "-Wextra",
                "-Werror",
            ]);
            if cfg!(unix) {
                cmd.arg("-fsanitize=undefined");
            }
            cmd.arg("-I")
                .arg(&abi_dir)
                .arg("sharbh_core.c")
                .arg("driver.c")
                .arg("-o")
                .arg(&exe);
        }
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

    if let Some((cc, is_msvc)) = detect_c11_cc() {
        let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let repo_root = manifest_dir
            .parent()
            .and_then(|p| p.parent())
            .ok_or("failed locating repo root")?;
        let manifest_path = repo_root.join("stdlib/sharbh-core/sn.toml");
        let (_loaded, ir_mod) = srx_sn::pkg::check_package_with_profile(
            &manifest_path,
            srx_sn::ir::TargetProfile::McuStaticVault,
        )
        .map_err(|e| format!("check sharbh_core mcu: {e:?}"))?;
        let c11_art = srx_sn::c11::emit_c11(&ir_mod, "sharbh_core")
            .map_err(|e| format!("emit_c11 sharbh_core: {e:?}"))?;

        let dir = temp_dir("g12-srxd-drain");
        let out_dir = dir.join("c11");
        let abi_dir = out_dir.join("abi");
        srx_sn::c11::write_artifacts(&c11_art, &out_dir, &abi_dir, "sharbh_core")?;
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
        let mut cmd = Command::new(&cc);
        cmd.current_dir(&out_dir);
        if is_msvc {
            cmd.args(["/nologo", "/std:c11", "/W4", "/WX", "/permissive-"])
                .arg(format!("/I{}", abi_dir.display()))
                .arg("sharbh_core.c")
                .arg("driver.c")
                .arg(format!("/Fe:{}", exe.display()));
        } else {
            cmd.args([
                "-std=c11",
                "-pedantic-errors",
                "-Wall",
                "-Wextra",
                "-Werror",
            ]);
            if cfg!(unix) {
                cmd.arg("-fsanitize=undefined");
            }
            cmd.arg("-I")
                .arg(&abi_dir)
                .arg("sharbh_core.c")
                .arg("driver.c")
                .arg("-o")
                .arg(&exe);
        }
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

    let mut include_flags = Vec::new();
    for (dir_name, crate_name, header_name) in [
        ("stdlib/sn-base", "sn_base", "sn_base.h"),
        ("stdlib/sn-sys", "sn_sys", "sn_sys.h"),
    ] {
        let pkg_dir = repo_root.join(dir_name);
        let manifest_path = pkg_dir.join("sn.toml");
        // HostOsSlab is required because sn-base::crypto declares Aes256GcmSivHostOnly (G17.4).
        let (loaded, ir_mod) = srx_sn::pkg::check_package_with_profile(
            &manifest_path,
            srx_sn::ir::TargetProfile::HostOsSlab,
        )
        .map_err(|e| format!("check {crate_name} host: {e:?}"))?;
        let lock_text = fs::read_to_string(pkg_dir.join("sn.lock"))
            .map_err(|e| format!("read {dir_name}/sn.lock: {e}"))?;
        srx_sn::pkg::verify_lockfile(&lock_text, &loaded.lock)?;

        let c11_art = srx_sn::c11::emit_c11(&ir_mod, crate_name)
            .map_err(|e| format!("emit_c11 {crate_name}: {e:?}"))?;
        let abi_dir = pkg_dir.join("abi");
        let tracked_h_path = abi_dir.join(header_name);
        let tracked_h = fs::read_to_string(&tracked_h_path)
            .map_err(|e| format!("read {}: {e}", tracked_h_path.display()))?;
        assert_eq!(
            c11_art.header_source,
            tracked_h,
            "tracked {} drifted from emit_c11",
            tracked_h_path.display()
        );
        assert!(tracked_h.contains("#define SRX_ABI_VERSION 1u"));
        include_flags.push(abi_dir);
    }

    if let Some((cc, is_msvc)) = detect_c11_cc() {
        let dir = temp_dir("g16-stdlib-headers");
        for (idx, (crate_name, header_name)) in [("sn_base", "sn_base.h"), ("sn_sys", "sn_sys.h")]
            .into_iter()
            .enumerate()
        {
            let inc = &include_flags[idx];
            let tu = dir.join(format!("check_{crate_name}.c"));
            let obj = dir.join(if is_msvc {
                format!("check_{crate_name}.obj")
            } else {
                format!("check_{crate_name}.o")
            });
            fs::write(
                &tu,
                format!("#include \"{header_name}\"\nint g16_{crate_name}_ok(void) {{ return (int)SRX_ABI_VERSION; }}\n"),
            )
            .map_err(|e| e.to_string())?;
            let mut cmd = Command::new(&cc);
            if is_msvc {
                cmd.args(["/nologo", "/std:c11", "/W4", "/WX", "/permissive-", "/c"])
                    .arg(format!("/I{}", inc.display()))
                    .arg(&tu)
                    .arg(format!("/Fo:{}", obj.display()));
            } else {
                cmd.args([
                    "-std=c11",
                    "-pedantic-errors",
                    "-Wall",
                    "-Wextra",
                    "-Werror",
                    "-c",
                ])
                .arg("-I")
                .arg(inc)
                .arg(&tu)
                .arg("-o")
                .arg(&obj);
            }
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
    let mut share = [0u8; sn_base::crypto::X25519MLKEM768_CLIENT_SHARE_BYTES];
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
        for scrubbed in [
            pqc_mtu::scrub_telemetry_record(raw),
            srx_sn::inspect::scrub_secret_text(raw),
        ] {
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
    }
    Ok(())
}
