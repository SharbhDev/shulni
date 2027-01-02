//! End-to-end contract tests for `sn-reg` (`SN-FF-032`).

use sn_reg::TargetProfile;
use sn_reg::bundle::{self, BundleFile};
use sn_reg::sha256::sha256_hex;
use sn_reg::srx_cli;
use sn_reg::store::RegistryStore;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

fn temp_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!("sn-reg-{label}-{}-{nanos}", std::process::id()));
    let _ = fs::create_dir_all(&dir);
    dir
}

fn repo_root() -> Result<PathBuf, String> {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .map(PathBuf::from)
        .ok_or_else(|| "failed locating repo root".to_owned())
}

#[test]
fn publish_all_five_repo_packages_audit_and_verify_reproducibility() -> Result<(), String> {
    let root = repo_root()?;
    let reg_dir = temp_dir("all-five");
    let store = RegistryStore::open(reg_dir.clone());

    let manifests = [
        ("stdlib/sn-base/sn.toml", false),
        ("stdlib/sn-sys/sn.toml", false),
        ("stdlib/prangri-core/sn.toml", true),
        ("stdlib/sharbh-core/sn.toml", true),
        ("wave4/selfhost/sn.toml", true),
    ];

    let mut published = Vec::new();
    for (rel, expect_mcu_ready) in manifests {
        let m_path = root.join(rel);
        let entry = store.publish(&m_path, TargetProfile::HostOsSlab)?;
        assert_eq!(
            entry.mcu_ready, expect_mcu_ready,
            "unexpected mcu_ready for {rel}"
        );
        // Idempotent re-publish returns exact same SHA-256.
        let again = store.publish(&m_path, TargetProfile::HostOsSlab)?;
        assert_eq!(
            entry.sha256, again.sha256,
            "non-deterministic hash for {rel}"
        );
        published.push(entry);
    }

    let report = store.audit_all()?;
    assert_eq!(report.total_entries, 5);
    assert_eq!(report.verified, 5);
    assert!(
        report.failures.is_empty(),
        "audit failures: {:?}",
        report.failures
    );

    // Unpacked sn_base copy passes verify_lockfile + check_package_with_profile.
    let fetch_dir = temp_dir("unpacked-sn-base");
    let summary = store.fetch("sn_base", &published[0].version, &fetch_dir, false)?;
    assert_eq!(summary.bundle_sha256, published[0].sha256);
    let unpacked_manifest = fetch_dir.join("sn.toml");
    srx_cli::pkg_check(
        &unpacked_manifest,
        TargetProfile::HostOsSlab,
        true,
        None,
        false,
    )?;

    let _ = fs::remove_dir_all(&reg_dir);
    let _ = fs::remove_dir_all(&fetch_dir);
    Ok(())
}

#[test]
fn tamper_detection_immutability_yank_traversal_and_secret_scrubbing() -> Result<(), String> {
    let dir = temp_dir("security");
    let pkg_dir = dir.join("demo_pkg");
    let src_dir = pkg_dir.join("src");
    fs::create_dir_all(&src_dir).map_err(|e| e.to_string())?;

    let manifest = "\
[package]
name = \"demo_reg\"
version = \"0.1.0\"
entry = \"src/lib.sn\"

[dependencies]
";
    let lib_v1 = "pub fn answer() -> U32 ! {} {\n    42\n}\n";
    fs::write(pkg_dir.join("sn.toml"), manifest).map_err(|e| e.to_string())?;
    fs::write(src_dir.join("lib.sn"), lib_v1).map_err(|e| e.to_string())?;
    srx_cli::pkg_lock(&pkg_dir.join("sn.toml"))?;

    let reg_dir = dir.join("registry");
    let store = RegistryStore::open(reg_dir.clone());
    let entry = store.publish(&pkg_dir.join("sn.toml"), TargetProfile::McuStaticVault)?;
    assert!(entry.mcu_ready);

    // Immutability: modifying source with same (name, version) must fail publish.
    fs::write(
        src_dir.join("lib.sn"),
        "pub fn answer() -> U32 ! {} {\n    43\n}\n",
    )
    .map_err(|e| e.to_string())?;
    srx_cli::pkg_lock(&pkg_dir.join("sn.toml"))?;
    let conflict = store.publish(&pkg_dir.join("sn.toml"), TargetProfile::McuStaticVault);
    assert!(conflict.is_err(), "expected immutable release conflict");

    // Yank blocks fetch unless allow_yanked=true.
    store.yank("demo_reg", "0.1.0")?;
    let out_dir = dir.join("out");
    assert!(store.fetch("demo_reg", "0.1.0", &out_dir, false).is_err());
    let ok = store.fetch("demo_reg", "0.1.0", &out_dir, true)?;
    assert_eq!(ok.bundle_sha256, entry.sha256);

    // Tamper detection: flipping 1 byte breaks audit_all and fetch.
    let blob_path = reg_dir
        .join("blobs")
        .join("sha256")
        .join(format!("{}.bundle", entry.sha256));
    let mut blob = fs::read(&blob_path).map_err(|e| e.to_string())?;
    if let Some(last) = blob.last_mut() {
        *last ^= 0x01;
    }
    fs::write(&blob_path, &blob).map_err(|e| e.to_string())?;
    let audit = store.audit_all()?;
    assert_eq!(audit.verified, 0);
    assert_eq!(audit.failures.len(), 1);
    assert!(
        store
            .fetch("demo_reg", "0.1.0", &dir.join("bad_out"), true)
            .is_err()
    );

    // Path traversal rejected fail-closed.
    assert!(bundle::validate_safe_rel_path("../evil.sn").is_err());
    assert!(bundle::validate_safe_rel_path("/etc/passwd").is_err());
    assert!(bundle::validate_safe_rel_path("src\\win.sn").is_err());

    // K-INV-12 secret prefix rejected during bundle encode/decode.
    let secret_bytes = b"let k = \"sk_live_deadbeef\"\n".to_vec();
    let (sec_bundle, sec_hash) = bundle::encode_bundle(
        "sec",
        "0.1.0",
        "0",
        "0",
        true,
        1,
        vec![BundleFile {
            rel_path: "src/lib.sn".to_owned(),
            sha256: sha256_hex(&secret_bytes),
            bytes: secret_bytes,
        }],
    )?;
    assert!(bundle::verify_and_unpack_bundle(&sec_bundle, &sec_hash, &dir.join("sec")).is_err());

    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn cli_end_to_end_version_publish_list_audit_fetch_and_yank() -> Result<(), String> {
    let root = repo_root()?;
    let bin = env!("CARGO_BIN_EXE_sn-reg");
    let dir = temp_dir("cli");
    let reg_dir = dir.join("reg");
    let out_dir = dir.join("fetched");

    let ver = Command::new(bin)
        .arg("--version")
        .output()
        .map_err(|e| e.to_string())?;
    assert!(ver.status.success());
    assert!(
        String::from_utf8_lossy(&ver.stdout)
            .contains(&format!("sn-reg {}", env!("CARGO_PKG_VERSION")))
    );

    let manifest_path = root.join("stdlib").join("prangri-core").join("sn.toml");
    let manifest_str = manifest_path.to_string_lossy();
    assert!(
        !(manifest_str.contains('/') && manifest_str.contains('\\')),
        "manifest CLI path mixed separators: {manifest_str}"
    );
    let pub_out = Command::new(bin)
        .args(["publish", "--registry"])
        .arg(&reg_dir)
        .arg(&manifest_path)
        .args(["--profile", "rp2350"])
        .output()
        .map_err(|e| e.to_string())?;
    assert!(
        pub_out.status.success(),
        "publish failed: {}",
        String::from_utf8_lossy(&pub_out.stderr)
    );
    assert!(String::from_utf8_lossy(&pub_out.stdout).contains("prangri_core@0.2.0"));

    let list_out = Command::new(bin)
        .args(["list", "--registry"])
        .arg(&reg_dir)
        .output()
        .map_err(|e| e.to_string())?;
    assert!(list_out.status.success());
    assert!(String::from_utf8_lossy(&list_out.stdout).contains("prangri_core@0.2.0"));

    let audit_out = Command::new(bin)
        .args(["audit", "--registry"])
        .arg(&reg_dir)
        .output()
        .map_err(|e| e.to_string())?;
    assert!(audit_out.status.success());
    assert!(String::from_utf8_lossy(&audit_out.stdout).contains("1/1"));

    let fetch_out = Command::new(bin)
        .args(["fetch", "--registry"])
        .arg(&reg_dir)
        .args(["prangri_core", "0.2.0", "--out"])
        .arg(&out_dir)
        .output()
        .map_err(|e| e.to_string())?;
    assert!(fetch_out.status.success());
    assert!(out_dir.join("sn.toml").is_file());
    assert!(out_dir.join("sn.lock").is_file());

    let yank_out = Command::new(bin)
        .args(["yank", "--registry"])
        .arg(&reg_dir)
        .args(["prangri_core", "0.2.0"])
        .output()
        .map_err(|e| e.to_string())?;
    assert!(yank_out.status.success());

    let denied = Command::new(bin)
        .args(["fetch", "--registry"])
        .arg(&reg_dir)
        .args(["prangri_core", "0.2.0", "--out"])
        .arg(dir.join("denied"))
        .output()
        .map_err(|e| e.to_string())?;
    assert!(!denied.status.success());

    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn resolve_closure_airgapped_compile_verify_depot_and_cli() -> Result<(), String> {
    let root = repo_root()?;
    let dir = temp_dir("resolve-airgap");
    let reg_dir = dir.join("reg");
    let store = RegistryStore::open(reg_dir.clone());

    for rel in [
        "stdlib/sn-base/sn.toml",
        "stdlib/sn-sys/sn.toml",
        "stdlib/prangri-core/sn.toml",
        "stdlib/sharbh-core/sn.toml",
    ] {
        let _ = store.publish(&root.join(rel), TargetProfile::HostOsSlab)?;
    }

    // 1. Resolve sharbh_core@0.3.0 into isolated air-gapped depot dir.
    let depot_dir = dir.join("depot_sharbh");
    let depot =
        sn_reg::resolver::resolve_closure(&store, "sharbh_core", "0.3.0", &depot_dir, false)?;
    assert_eq!(depot.packages.len(), 3);
    assert!(depot_dir.join("sn.depot.yaml").is_file());
    assert!(depot_dir.join("sn-base/sn.toml").is_file());
    assert!(depot_dir.join("sn-sys/sn.toml").is_file());
    assert!(depot_dir.join("sharbh-core/sn.toml").is_file());

    // 2. Prove true air-gapped compilation directly from materialized depot.
    srx_cli::pkg_check(
        &depot_dir.join("sharbh-core/sn.toml"),
        TargetProfile::McuStaticVault,
        false,
        None,
        false,
    )
    .map_err(|e| format!("air-gapped sharbh-core check failed: {e}"))?;

    // 3. verify_depot succeeds, then fails closed on 1-byte tamper.
    let ok = sn_reg::resolver::verify_depot(&depot_dir)?;
    assert_eq!(ok.packages.len(), 3);
    let math_path = depot_dir.join("sn-base/src/math.sn");
    let orig_math = fs::read_to_string(&math_path).map_err(|e| e.to_string())?;
    fs::write(&math_path, format!("{orig_math}\n")).map_err(|e| e.to_string())?;
    assert!(sn_reg::resolver::verify_depot(&depot_dir).is_err());

    // 4. CLI resolve + verify-depot end-to-end on prangri_core@0.2.0.
    let bin = env!("CARGO_BIN_EXE_sn-reg");
    let prangri_depot = dir.join("depot_prangri");
    let res_out = Command::new(bin)
        .args(["resolve", "--registry"])
        .arg(&reg_dir)
        .args(["prangri_core", "0.2.0", "--out"])
        .arg(&prangri_depot)
        .output()
        .map_err(|e| e.to_string())?;
    assert!(
        res_out.status.success(),
        "resolve failed: {}",
        String::from_utf8_lossy(&res_out.stderr)
    );
    let ver_out = Command::new(bin)
        .args(["verify-depot", "--dir"])
        .arg(&prangri_depot)
        .output()
        .map_err(|e| e.to_string())?;
    assert!(
        ver_out.status.success(),
        "verify-depot failed: {}",
        String::from_utf8_lossy(&ver_out.stderr)
    );
    assert!(String::from_utf8_lossy(&ver_out.stdout).contains("3 packages"));

    // 5. Missing dependency fails closed without creating output depot.
    let missing_reg = dir.join("reg_missing");
    let missing_store = RegistryStore::open(missing_reg);
    let _ = missing_store.publish(
        &root.join("stdlib/sharbh-core/sn.toml"),
        TargetProfile::HostOsSlab,
    )?;
    let bad_depot = dir.join("depot_bad");
    assert!(
        sn_reg::resolver::resolve_closure(
            &missing_store,
            "sharbh_core",
            "0.3.0",
            &bad_depot,
            false
        )
        .is_err()
    );
    assert!(!bad_depot.exists());

    // 6. Dependency cycle (cyc_a -> cyc_b -> cyc_a) fails closed.
    let cyc_reg = dir.join("reg_cyc");
    let cyc_store = RegistryStore::open(cyc_reg);
    let make_cyc_entry = |name: &str, dep: &str| -> Result<(String, String, String), String> {
        let m = format!(
            "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nentry = \"src/lib.sn\"\n\n[dependencies]\n{dep} = {{ path = \"../{dep}\" }}\n"
        );
        let m_sha = sha256_hex(m.as_bytes());
        let lock = format!(
            "schema_version = 1\npackage_name = \"{name}\"\npackage_version = \"0.1.0\"\nmanifest_sha256 = \"{m_sha}\"\n"
        );
        let l_sha = sha256_hex(lock.as_bytes());
        let l = "pub fn f() -> U32 ! {} { 1 }\n".to_owned();
        let files = vec![
            BundleFile {
                rel_path: "sn.toml".to_owned(),
                sha256: m_sha.clone(),
                bytes: m.into_bytes(),
            },
            BundleFile {
                rel_path: "sn.lock".to_owned(),
                sha256: l_sha.clone(),
                bytes: lock.into_bytes(),
            },
            BundleFile {
                rel_path: "src/lib.sn".to_owned(),
                sha256: sha256_hex(l.as_bytes()),
                bytes: l.into_bytes(),
            },
        ];
        let (bytes, sha) = bundle::encode_bundle(name, "0.1.0", &m_sha, &l_sha, true, 1, files)?;
        let blob_path = cyc_store
            .root()
            .join("blobs/sha256")
            .join(format!("{sha}.bundle"));
        if let Some(p) = blob_path.parent() {
            fs::create_dir_all(p).map_err(|e| e.to_string())?;
        }
        fs::write(&blob_path, &bytes).map_err(|e| e.to_string())?;
        Ok((sha, m_sha, l_sha))
    };
    let mut cyc_idx = String::from("schema_version: 1\nentries:\n");
    for (name, dep) in [("cyc_a", "cyc_b"), ("cyc_b", "cyc_a")] {
        let (sha, m_sha, l_sha) = make_cyc_entry(name, dep)?;
        cyc_idx.push_str(&format!(
            "  - name: \"{name}\"\n    version: \"0.1.0\"\n    sha256: \"{sha}\"\n    manifest_sha256: \"{m_sha}\"\n    lock_sha256: \"{l_sha}\"\n    module_count: 1\n    mcu_ready: true\n    yanked: false\n"
        ));
    }
    fs::write(cyc_store.root().join("index.yaml"), cyc_idx).map_err(|e| e.to_string())?;
    let cyc_err = sn_reg::resolver::resolve_closure(
        &cyc_store,
        "cyc_a",
        "0.1.0",
        &dir.join("depot_cyc"),
        false,
    );
    assert!(
        cyc_err.is_err_and(|e| e.contains("cycle")),
        "expected cycle rejection"
    );

    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn sn_reg_resolved_depot_compiles_external_consumer_via_srx_sn_depot_dir() -> Result<(), String> {
    let root = repo_root()?;
    let dir = temp_dir("srx-sn-depot-e2e");
    let store = RegistryStore::open(dir.join("registry"));

    for rel in [
        "stdlib/sn-base/sn.toml",
        "stdlib/sn-sys/sn.toml",
        "stdlib/sharbh-core/sn.toml",
    ] {
        let _ = store.publish(&root.join(rel), TargetProfile::HostOsSlab)?;
    }

    let depot_dir = dir.join("offline_depot");
    let depot =
        sn_reg::resolver::resolve_closure(&store, "sharbh_core", "0.3.0", &depot_dir, false)?;
    assert!(depot.packages.len() >= 3);

    // Consumer sits outside the depot with a bogus path dependency to prove strict depot resolution.
    let consumer_dir = dir.join("consumer");
    fs::create_dir_all(consumer_dir.join("src")).map_err(|e| e.to_string())?;
    let consumer_manifest = consumer_dir.join("sn.toml");
    fs::write(
        &consumer_manifest,
        "[package]\nname = \"ade_app\"\nversion = \"0.1.0\"\nentry = \"src/lib.sn\"\n\n[dependencies]\nsharbh_core = { path = \"../nonexistent-workspace\" }\n",
    )
    .map_err(|e| e.to_string())?;
    fs::write(
        consumer_dir.join("src/lib.sn"),
        "use sharbh_core::sharbh_core_parity_suite\n\npub fn check_ade() -> U32 ! {} {\n    sharbh_core_parity_suite()\n}\n",
    )
    .map_err(|e| e.to_string())?;

    srx_cli::pkg_check(
        &consumer_manifest,
        TargetProfile::HostOsSlab,
        false,
        Some(&depot_dir),
        false,
    )?;

    // Tamper 1 byte inside transitive dep sn-base/src/math.sn -> DEPOT_TAMPER.
    let math_path = depot_dir.join("sn-base/src/math.sn");
    let mut math_bytes = fs::read(&math_path).map_err(|e| e.to_string())?;
    math_bytes.push(b' ');
    fs::write(&math_path, math_bytes).map_err(|e| e.to_string())?;
    let err = srx_cli::pkg_check(
        &consumer_manifest,
        TargetProfile::HostOsSlab,
        false,
        Some(&depot_dir),
        false,
    );
    match err {
        Ok(()) => {
            return Err("expected DEPOT_TAMPER after modifying sn-base/src/math.sn".to_owned());
        }
        Err(msg) => assert!(
            msg.contains("DEPOT_TAMPER"),
            "expected DEPOT_TAMPER, got: {msg}"
        ),
    }

    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn strict_index_yaml_schema_and_bool_validation() -> Result<(), String> {
    let dir = temp_dir("index-yaml");
    let store = RegistryStore::open(dir.clone());
    let parse = |yaml: &str| -> Result<Vec<sn_reg::store::RegistryEntry>, String> {
        fs::write(dir.join("index.yaml"), yaml).map_err(|e| e.to_string())?;
        store.list()
    };

    // Missing schema_version rejected.
    assert!(parse("entries:\n").is_err());
    // Wrong schema_version rejected.
    assert!(parse("schema_version: 2\nentries:\n").is_err());
    // Duplicate schema_version rejected.
    assert!(parse("schema_version: 1\nschema_version: 1\nentries:\n").is_err());
    // In-entry schema_version rejected.
    let in_entry = "\
schema_version: 1
entries:
  - name: \"pkg\"
    version: \"0.1.0\"
    sha256: \"0\"
    manifest_sha256: \"0\"
    lock_sha256: \"0\"
    module_count: 1
    mcu_ready: true
    yanked: false
    schema_version: 1
";
    assert!(parse(in_entry).is_err());
    // Non-boolean mcu_ready / yanked rejected.
    let bad_mcu = in_entry
        .replace("    schema_version: 1\n", "")
        .replace("mcu_ready: true", "mcu_ready: yes");
    assert!(parse(&bad_mcu).is_err());
    let bad_yanked = in_entry
        .replace("    schema_version: 1\n", "")
        .replace("yanked: false", "yanked: maybe");
    assert!(parse(&bad_yanked).is_err());
    // Valid index accepted.
    let valid = in_entry.replace("    schema_version: 1\n", "");
    assert_eq!(parse(&valid)?.len(), 1);
    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn verify_depot_with_strict_caps_rejects_unauthorized_effects() -> Result<(), String> {
    let dir = temp_dir("strict-depot");
    let dep_dir = dir.join("io_dep");
    let app_dir = dir.join("app_pkg");
    fs::create_dir_all(dep_dir.join("src")).map_err(|e| e.to_string())?;
    fs::create_dir_all(app_dir.join("src")).map_err(|e| e.to_string())?;

    fs::write(
        dep_dir.join("sn.toml"),
        "[package]\nname = \"io_dep\"\nversion = \"0.1.0\"\nentry = \"src/lib.sn\"\n",
    )
    .map_err(|e| e.to_string())?;
    fs::write(
        dep_dir.join("src/lib.sn"),
        "extern fn tick(x: U64) -> U64 ! {Io}\npub fn do_io(x: U64) -> U64 ! {Io} { tick(x) }\n",
    )
    .map_err(|e| e.to_string())?;
    srx_cli::pkg_lock(&dep_dir.join("sn.toml"))?;

    fs::write(
        app_dir.join("sn.toml"),
        "[package]\nname = \"app_pkg\"\nversion = \"0.1.0\"\nentry = \"src/lib.sn\"\n\n[dependencies]\nio_dep = { path = \"../io_dep\" }\n",
    )
    .map_err(|e| e.to_string())?;
    fs::write(
        app_dir.join("src/lib.sn"),
        "use io_dep::do_io\npub fn run(x: U64) -> U64 ! {Io} { do_io(x) }\n",
    )
    .map_err(|e| e.to_string())?;
    srx_cli::pkg_lock(&app_dir.join("sn.toml"))?;

    let store = RegistryStore::open(dir.join("reg"));
    let _ = store.publish(&dep_dir.join("sn.toml"), TargetProfile::HostOsSlab)?;
    let _ = store.publish(&app_dir.join("sn.toml"), TargetProfile::HostOsSlab)?;

    let depot_dir = dir.join("depot");
    let _ = sn_reg::resolver::resolve_closure(&store, "app_pkg", "0.1.0", &depot_dir, false)?;

    // Explicit non-strict verify_depot_with_strict_caps(false) preserves legacy SN-BUNDLE-V1 hashes.
    let ok = sn_reg::resolver::verify_depot_with_strict_caps(&depot_dir, false)?;
    assert_eq!(ok.packages.len(), 2);

    // Default verify_depot and explicit strict mode reject unauthorized Io/extern in dependency.
    assert!(
        sn_reg::resolver::verify_depot(&depot_dir).is_err(),
        "expected default strict verify_depot failure"
    );
    let strict_err = sn_reg::resolver::verify_depot_with_strict_caps(&depot_dir, true);
    assert!(
        strict_err.is_err(),
        "expected strict_caps depot verification failure"
    );

    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn sn_reg_binary_handles_max_tree_depth_without_stack_overflow() -> Result<(), String> {
    const MAX_TREE_DEPTH: usize = 512;

    let dir = temp_dir("max-tree-depth");
    let ok_dir = dir.join("deep_ok");
    let over_dir = dir.join("deep_over");
    let reg_dir = dir.join("reg");
    let depot_dir = dir.join("depot");
    fs::create_dir_all(ok_dir.join("src")).map_err(|e| e.to_string())?;
    fs::create_dir_all(over_dir.join("src")).map_err(|e| e.to_string())?;

    let ok_src = format!(
        "pub fn deep_ok(v: U64) -> U64 ! {{}} {{\n    v{}\n}}\n",
        " + v".repeat(MAX_TREE_DEPTH - 2)
    );
    let over_src = format!(
        "pub fn deep_over(v: U64) -> U64 ! {{}} {{\n    v{}\n}}\n",
        " + v".repeat(MAX_TREE_DEPTH + 2)
    );
    fs::write(
        ok_dir.join("sn.toml"),
        "[package]\nname = \"deep_ok\"\nversion = \"0.1.0\"\nentry = \"src/lib.sn\"\n",
    )
    .map_err(|e| e.to_string())?;
    fs::write(ok_dir.join("src/lib.sn"), ok_src).map_err(|e| e.to_string())?;
    fs::write(
        over_dir.join("sn.toml"),
        "[package]\nname = \"deep_over\"\nversion = \"0.1.0\"\nentry = \"src/lib.sn\"\n",
    )
    .map_err(|e| e.to_string())?;
    fs::write(over_dir.join("src/lib.sn"), over_src).map_err(|e| e.to_string())?;

    let ok_manifest = ok_dir.join("sn.toml");
    srx_cli::pkg_lock(&ok_manifest)?;

    let bin = env!("CARGO_BIN_EXE_sn-reg");
    let pub_ok = Command::new(bin)
        .args([
            "publish",
            "--registry",
            reg_dir.to_str().ok_or("non-utf8 reg_dir")?,
            ok_dir.join("sn.toml").to_str().ok_or("non-utf8 manifest")?,
        ])
        .output()
        .map_err(|e| e.to_string())?;
    let pub_ok_out = String::from_utf8_lossy(&pub_ok.stdout);
    let pub_ok_err = String::from_utf8_lossy(&pub_ok.stderr);
    assert!(
        pub_ok.status.success() && pub_ok_out.contains("published deep_ok@0.1.0"),
        "publish deep_ok failed: status={:?} stdout={pub_ok_out} stderr={pub_ok_err}",
        pub_ok.status
    );

    let res_ok = Command::new(bin)
        .args([
            "resolve",
            "--registry",
            reg_dir.to_str().ok_or("non-utf8 reg_dir")?,
            "deep_ok",
            "0.1.0",
            "--out",
            depot_dir.to_str().ok_or("non-utf8 depot_dir")?,
        ])
        .output()
        .map_err(|e| e.to_string())?;
    assert!(
        res_ok.status.success(),
        "resolve deep_ok failed: stderr={}",
        String::from_utf8_lossy(&res_ok.stderr)
    );

    let ver_ok = Command::new(bin)
        .args([
            "verify-depot",
            "--dir",
            depot_dir.to_str().ok_or("non-utf8 depot_dir")?,
        ])
        .output()
        .map_err(|e| e.to_string())?;
    let ver_ok_out = String::from_utf8_lossy(&ver_ok.stdout);
    assert!(
        ver_ok.status.success() && ver_ok_out.contains("OK: verified depot deep_ok@0.1.0"),
        "verify-depot deep_ok failed: stdout={ver_ok_out} stderr={}",
        String::from_utf8_lossy(&ver_ok.stderr)
    );

    let pub_over = Command::new(bin)
        .args([
            "publish",
            "--registry",
            reg_dir.to_str().ok_or("non-utf8 reg_dir")?,
            over_dir
                .join("sn.toml")
                .to_str()
                .ok_or("non-utf8 over manifest")?,
        ])
        .output()
        .map_err(|e| e.to_string())?;
    let pub_over_err = String::from_utf8_lossy(&pub_over.stderr);
    assert!(
        !pub_over.status.success() && pub_over.status.code().is_some(),
        "expected clean exit failure for deep_over, got status={:?}",
        pub_over.status
    );
    assert!(
        pub_over_err.contains("SYN_NEST_DEPTH") || pub_over_err.to_lowercase().contains("depth"),
        "expected depth error in stderr, got {pub_over_err}"
    );

    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn sn_reg_binary_sanitizes_terminal_escapes_and_secrets_in_stderr() -> Result<(), String> {
    let secret = "SRX-PQC-SK1:testsecret123";
    let bad_cmd = format!("bad\x1b[31m\x1b]0;evil\x07\u{202E}{secret}");
    let out = Command::new(env!("CARGO_BIN_EXE_sn-reg"))
        .arg(&bad_cmd)
        .output()
        .map_err(|e| e.to_string())?;
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("ERROR:"),
        "missing ERROR prefix in {stderr:?}"
    );
    assert!(!stderr.contains('\x1b'), "ESC leaked in {stderr:?}");
    assert!(!stderr.contains('\u{202E}'), "BiDi leaked in {stderr:?}");
    assert!(
        !stderr.contains("testsecret123"),
        "secret leaked in {stderr:?}"
    );
    Ok(())
}

#[test]
fn sn_reg_binary_blocks_escape_split_secrets_arg_overflow_and_non_utf8() -> Result<(), String> {
    let bin = env!("CARGO_BIN_EXE_sn-reg");

    let split_cmd = "bad\rSRX-PQC-\x1b[31mSK1:split_canary_999";
    let bad = Command::new(bin)
        .arg(split_cmd)
        .output()
        .map_err(|e| e.to_string())?;
    assert!(!bad.status.success());
    let stderr = String::from_utf8_lossy(&bad.stderr);
    assert!(
        stderr.contains("[REDACTED:K-INV-12]"),
        "expected redacted tag in {stderr:?}"
    );
    assert!(!stderr.contains('\x1b'));
    assert!(!stderr.contains('\r'));
    assert!(!stderr.contains("split_canary_999"));

    let split_c1 = "SRX-SEC\u{009B}31mRET:reg_c1_secret Bea\x1b[31mrer reg_bearer_canary";
    let bad_c1 = Command::new(bin)
        .arg(split_c1)
        .output()
        .map_err(|e| e.to_string())?;
    assert!(!bad_c1.status.success());
    let stderr_c1 = String::from_utf8_lossy(&bad_c1.stderr);
    assert!(
        stderr_c1.contains("[REDACTED:K-INV-12]"),
        "expected redacted tag in {stderr_c1:?}"
    );
    assert!(!stderr_c1.contains('\x1b'));
    assert!(!stderr_c1.contains('\u{009B}'));
    assert!(!stderr_c1.contains("reg_c1_secret"));
    assert!(!stderr_c1.contains("reg_bearer_canary"));

    let many: Vec<String> = (0..65).map(|i| format!("arg{i}")).collect();
    let too_many = Command::new(bin)
        .args(&many)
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
