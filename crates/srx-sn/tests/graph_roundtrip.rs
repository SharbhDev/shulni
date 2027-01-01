//! Integration tests for `RFC-H4` `BLAKE3` semantic graph store, `.sn`/Git views,
//! `SN-ASSURE-01` BiDi rejection, `edit-CAS` / `repo-map` compatibility, and CLI sub-actions.

use srx_sn::graph::{
    GraphExportFormat, export_graph_views, import_graph_check, index_source_to_graph,
    read_graph_shard, write_graph_shard,
};
use srx_sn::{cas, repomap};
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

fn temp_dir(tag: &str) -> PathBuf {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let id = SEQ.fetch_add(1, Ordering::Relaxed);
    let dir =
        std::env::temp_dir().join(format!("srx-sn-graph-h4-{tag}-{}-{id}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let _ = fs::create_dir_all(&dir);
    dir
}

#[test]
fn graph_roundtrip_preserves_edit_cas_and_repomap_compatibility() -> Result<(), String> {
    let dir = temp_dir("roundtrip");
    let depot = dir.join(".srx-depot");
    let src = "pub struct Point { x: U64, y: U64 }\npub fn origin() -> U64 ! {} { 0 }\n";

    let shard = index_source_to_graph("src/geom.sn", src)?;
    assert!(!shard.nodes.is_empty());
    let _path = write_graph_shard(&depot, &shard)?;
    let loaded = read_graph_shard(&depot)?;
    assert_eq!(loaded, shard);

    // Export deterministic `.sn` view and verify round-trip check.
    let sn_views = export_graph_views(&loaded, GraphExportFormat::Sn)?;
    assert_eq!(sn_views.len(), 1);
    assert_eq!(sn_views[0].rel_path, "src/geom.sn");
    import_graph_check(&loaded, &sn_views)?;

    // Export deterministic Git unified diff preserving source_path (`OQ-H4-3`).
    let git_views = export_graph_views(&loaded, GraphExportFormat::Git)?;
    assert_eq!(git_views.len(), 1);
    assert!(git_views[0].content.contains("+++ b/src/geom.sn"));
    assert!(git_views[0].content.contains("@@ -0,0 +1,"));

    // Confirm edit-CAS handles and zero-float repo-map succeed on exported `.sn`.
    let exported_path = dir.join(&sn_views[0].rel_path);
    if let Some(parent) = exported_path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    fs::write(&exported_path, &sn_views[0].content).map_err(|e| e.to_string())?;
    let ast = srx_sn::frontend::parse_module("src/geom.sn", &sn_views[0].content)
        .map_err(|e| format!("{e:?}"))?;
    let handles = cas::source_fn_handles(&ast);
    assert!(handles.contains_key("origin"));
    let map = repomap::build_repo_map(std::slice::from_ref(&exported_path), &[])?;
    assert!(map.files_scanned >= 1);

    // Drift fails import --check.
    let mut drifted = sn_views.clone();
    drifted[0].content = "pub fn origin() -> U64 ! {} { 1 }\n".to_owned();
    assert!(import_graph_check(&loaded, &drifted).is_err());

    // Trojan Source BiDi and Tag characters fail closed (`SN-ASSURE-01`).
    assert!(
        index_source_to_graph("src/bad.sn", "pub fn x() -> U64 ! {} { 0 } // \u{202E}").is_err()
    );
    assert!(
        index_source_to_graph("src/bad.sn", "pub fn x() -> U64 ! {} { 0 } // \u{E0001}").is_err()
    );

    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn cli_graph_index_export_and_import_check() -> Result<(), String> {
    let dir = temp_dir("cli");
    let depot = dir.join(".srx-depot");
    let src_file = dir.join("sample.sn");
    let out_dir = dir.join("out");
    fs::write(&src_file, "pub fn answer() -> U64 ! {} { 42 }\n").map_err(|e| e.to_string())?;

    let bin = env!("CARGO_BIN_EXE_srx-sn");

    let idx = Command::new(bin)
        .args(["graph", "index", "--depot-dir"])
        .arg(&depot)
        .arg(&src_file)
        .output()
        .map_err(|e| e.to_string())?;
    assert!(
        idx.status.success(),
        "index failed: {:?}",
        String::from_utf8_lossy(&idx.stderr)
    );

    let exp_sn = Command::new(bin)
        .args(["graph", "export", "--depot-dir"])
        .arg(&depot)
        .args(["--format", "sn", "--out-dir"])
        .arg(&out_dir)
        .output()
        .map_err(|e| e.to_string())?;
    assert!(
        exp_sn.status.success(),
        "export sn failed: {:?}",
        String::from_utf8_lossy(&exp_sn.stderr)
    );

    let exp_git = Command::new(bin)
        .args(["graph", "export", "--depot-dir"])
        .arg(&depot)
        .args(["--format", "git"])
        .output()
        .map_err(|e| e.to_string())?;
    assert!(
        exp_git.status.success(),
        "export git failed: {:?}",
        String::from_utf8_lossy(&exp_git.stderr)
    );
    assert!(String::from_utf8_lossy(&exp_git.stdout).contains("+++ b/"));

    let exported_file = out_dir.join("sample.sn");
    let chk = Command::new(bin)
        .args(["graph", "import", "--depot-dir"])
        .arg(&depot)
        .args(["--check"])
        .arg(&exported_file)
        .output()
        .map_err(|e| e.to_string())?;
    assert!(
        chk.status.success(),
        "import --check failed: {:?}",
        String::from_utf8_lossy(&chk.stderr)
    );

    let _ = fs::remove_dir_all(&dir);
    Ok(())
}
