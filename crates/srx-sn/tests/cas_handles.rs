//! `@fn:k` handle numbering agreement (`specs/sn.md` §6, gap C4 / issue #343).
//!
//! One canonical numbering: `k` is the index of the top-level `fn` declaration in source
//! order. Monomorphized instances map back to the single generic source declaration.
//! The AST helper, `cas-index` (library, CLI, MCP), and `cas-patch` must agree.

#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use srx_sn::cas::{self, CasError, PatchOp, Sidecar};
use srx_sn::{CompileConfig, check_source, fn_handles_from_source};

static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// `first` and `last` bracket a generic `ident` instantiated twice, a caller, and an
/// uninstantiated generic `spare`.
const SRC: &str = "fn first(x: U64) -> U64 ! {} { x + 1 }\n\
fn ident<T>(x: T) -> T ! {} { x }\n\
pub fn run(a: U64, b: U32) -> U64 ! {} {\n    let y: U32 = ident::<U32>(b)\n    ident::<U64>(a) + first(a) + last(a) + y\n}\n\
fn spare<T>(x: T) -> T ! {} { x }\n\
fn last(x: U64) -> U64 ! {} { x + 2 }\n";

const EXPECTED: [(&str, &str); 5] = [
    ("first", "@fn:0"),
    ("ident", "@fn:1"),
    ("run", "@fn:2"),
    ("spare", "@fn:3"),
    ("last", "@fn:4"),
];

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Result<Self, String> {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "shulni-cas-handles-{label}-{}-{nanos}-{seq}",
            std::process::id()
        ));
        fs::create_dir_all(&path).map_err(|e| e.to_string())?;
        Ok(Self(path))
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn write_src(dir: &Path) -> Result<PathBuf, String> {
    let path = dir.join("gen.sn");
    fs::write(&path, SRC).map_err(|e| e.to_string())?;
    fs::canonicalize(&path).map_err(|e| e.to_string())
}

fn handle_names(sidecar: &Sidecar) -> Vec<(String, String)> {
    sidecar
        .functions
        .iter()
        .map(|f| (f.name.clone(), f.handle.clone()))
        .collect()
}

fn expected_pairs() -> Vec<(String, String)> {
    EXPECTED
        .iter()
        .map(|(n, h)| ((*n).to_owned(), (*h).to_owned()))
        .collect()
}

fn lease_op(sidecar: &Sidecar, target: &Path, handle: &str, new_content: &str) -> PatchOp {
    let lease = sidecar.functions.iter().find(|f| f.handle == handle);
    PatchOp {
        target_file: target.to_path_buf(),
        handle: handle.to_owned(),
        expect_body_hash: lease.map(|l| l.body_hash.clone()).unwrap_or_default(),
        expect_sig_hash: lease.map(|l| l.sig_hash.clone()).unwrap_or_default(),
        expect_file_hash: sidecar.file_hash.clone(),
        start_byte: None,
        end_byte: None,
        new_content: new_content.to_owned(),
    }
}

#[test]
fn ast_helper_uses_source_order_handles() {
    let map = fn_handles_from_source("gen.sn", SRC);
    let want: BTreeMap<String, String> = expected_pairs().into_iter().collect();
    assert_eq!(map, want);
}

#[test]
fn library_sidecar_matches_ast_helper_and_maps_instances_to_source() -> Result<(), String> {
    let dir = TempDir::new("lib")?;
    let path = write_src(&dir.0)?;
    let file = path.display().to_string();
    let module = check_source(&file, SRC).map_err(|e| format!("{e:?}"))?;
    let mono_instances = module
        .functions
        .iter()
        .filter(|f| f.name.starts_with("ident__"))
        .count();
    assert_eq!(mono_instances, 2, "expected two ident instances post-mono");

    let sidecar = cas::build_sidecar(&module, SRC, 1);
    assert_eq!(handle_names(&sidecar), expected_pairs());

    let ident = &sidecar.functions[1];
    let decl_start = SRC.find("fn ident").ok_or("missing ident decl")?;
    assert_eq!(ident.start_byte, decl_start);
    assert_eq!(
        &SRC[ident.start_byte..ident.end_byte],
        "fn ident<T>(x: T) -> T ! {} { x }"
    );
    let last = &sidecar.functions[4];
    assert_eq!(
        &SRC[last.start_byte..last.end_byte],
        "fn last(x: U64) -> U64 ! {} { x + 2 }"
    );
    Ok(())
}

#[test]
fn cas_patch_targets_the_source_function_after_generics_expand() -> Result<(), String> {
    let dir = TempDir::new("patch")?;
    let cache = dir.0.join("cache");
    let path = write_src(&dir.0)?;
    let file = path.display().to_string();
    let module = check_source(&file, SRC).map_err(|e| format!("{e:?}"))?;
    let sidecar = cas::build_sidecar(&module, SRC, 1);
    cas::write_sidecar(&cache, &sidecar, cas::MAX_CACHE_BYTES)?;
    let sidecars = BTreeMap::from([(path.clone(), sidecar.clone())]);

    // `@fn:4` is `last` in source order; post-mono IR index 4 is a different function.
    let op = lease_op(
        &sidecar,
        &path,
        "@fn:4",
        "fn last(x: U64) -> U64 ! {} { x + 3 }",
    );
    cas::apply_batch_patch_with_config(&cache, &sidecars, &[op], true, &CompileConfig::default())
        .map_err(|e| format!("{e:?}"))?;
    let after = fs::read_to_string(&path).map_err(|e| e.to_string())?;
    assert!(after.contains("fn last(x: U64) -> U64 ! {} { x + 3 }"));
    assert!(after.contains("fn first(x: U64) -> U64 ! {} { x + 1 }"));
    assert!(after.contains("fn ident<T>(x: T) -> T ! {} { x }"));

    // Patching the generic `@fn:1` edits the one source declaration behind both instances.
    let module2 = check_source(&file, &after).map_err(|e| format!("{e:?}"))?;
    let sidecar2 = cas::build_sidecar(&module2, &after, 2);
    assert_eq!(handle_names(&sidecar2), expected_pairs());
    let sidecars2 = BTreeMap::from([(path.clone(), sidecar2.clone())]);
    let op2 = lease_op(
        &sidecar2,
        &path,
        "@fn:1",
        "fn ident<T>(x: T) -> T ! {} {\n    let y: T = x\n    y\n}",
    );
    cas::apply_batch_patch_with_config(&cache, &sidecars2, &[op2], true, &CompileConfig::default())
        .map_err(|e| format!("{e:?}"))?;
    let after2 = fs::read_to_string(&path).map_err(|e| e.to_string())?;
    assert!(after2.contains("let y: T = x"));
    assert!(after2.contains("fn last(x: U64) -> U64 ! {} { x + 3 }"));
    Ok(())
}

#[test]
fn locked_patch_rejects_sibling_drift_inside_generic_instances() -> Result<(), String> {
    let dir = TempDir::new("drift")?;
    let cache = dir.0.join("cache");
    let path = write_src(&dir.0)?;
    let file = path.display().to_string();
    let module = check_source(&file, SRC).map_err(|e| format!("{e:?}"))?;
    let sidecar = cas::build_sidecar(&module, SRC, 1);
    let sidecars = BTreeMap::from([(path.clone(), sidecar.clone())]);
    // A span override that rewrites `last` and also the generic `spare` must fail closed.
    let spare = sidecar.functions[3].clone();
    let last = sidecar.functions[4].clone();
    let mut op = lease_op(
        &sidecar,
        &path,
        "@fn:4",
        "fn spare<T>(x: T) -> T ! {} {\n    let z: T = x\n    z\n}\nfn last(x: U64) -> U64 ! {} { x + 2 }",
    );
    op.start_byte = Some(spare.start_byte);
    op.end_byte = Some(last.end_byte);
    let err = cas::apply_batch_patch_with_config(
        &cache,
        &sidecars,
        &[op],
        true,
        &CompileConfig::default(),
    );
    assert!(
        matches!(err, Err(CasError::ContractLocked(_))),
        "expected ContractLocked, got {err:?}"
    );
    assert_eq!(fs::read_to_string(&path).map_err(|e| e.to_string())?, SRC);
    Ok(())
}

#[test]
fn cli_cas_index_and_mcp_index_agree_with_ast_helper() -> Result<(), String> {
    let dir = TempDir::new("cli")?;
    let path = write_src(&dir.0)?;

    let cli_cache = dir.0.join("cli-cache");
    let out = Command::new(env!("CARGO_BIN_EXE_srx-sn"))
        .args(["cas-index", "--cache-dir"])
        .arg(&cli_cache)
        .args(["--epoch", "5"])
        .arg(&path)
        .output()
        .map_err(|e| e.to_string())?;
    assert!(out.status.success(), "cas-index failed: {out:?}");
    let cli_sc = cas::load_lease_sidecar(&cli_cache, 5, &path).map_err(|e| format!("{e:?}"))?;
    assert_eq!(handle_names(&cli_sc), expected_pairs());

    let mcp_cache = dir.0.join("mcp-cache");
    let file_json = format!("{:?}", path.display().to_string());
    let cache_json = format!("{:?}", mcp_cache.display().to_string());
    let input = format!(
        "{{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{{\"protocolVersion\":\"2024-11-05\"}}}}\n\
{{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}}\n\
{{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/call\",\"params\":{{\"name\":\"shulni_cas_index\",\"arguments\":{{\"file\":{file_json},\"cache_dir\":{cache_json},\"epoch\":6}}}}}}\n"
    );
    let mut child = Command::new(env!("CARGO_BIN_EXE_srx-sn"))
        .arg("mcp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    {
        let mut stdin = child.stdin.take().ok_or("missing stdin")?;
        stdin
            .write_all(input.as_bytes())
            .map_err(|e| e.to_string())?;
    }
    let mut stdout = String::new();
    child
        .stdout
        .take()
        .ok_or("missing stdout")?
        .read_to_string(&mut stdout)
        .map_err(|e| e.to_string())?;
    let _ = child.wait();
    assert!(
        stdout.contains("\"id\":2"),
        "missing MCP response: {stdout}"
    );
    let mcp_sc = cas::load_lease_sidecar(&mcp_cache, 6, &path).map_err(|e| format!("{e:?}"))?;
    assert_eq!(handle_names(&mcp_sc), expected_pairs());
    Ok(())
}
