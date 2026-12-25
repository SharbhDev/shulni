use std::fs;
use std::path::PathBuf;
use std::process::Command;

const EXPECTED_PANELS: &[(&str, &str)] = &[
    (
        "eff-panel-pure",
        "pub fn add(a: I32, b: I32) -&gt; I32 ! {{}}",
    ),
    (
        "eff-panel-io",
        "pub fn dispatch_batch(rounds: U32, seed: U64) -&gt; U64 ! {{Io, Timer}}",
    ),
    (
        "eff-panel-arena",
        "pub fn vault_keygen_handle(v: &amp;mut McuVault8, suite: CryptoSuite, task_id: U32) -&gt; Result&lt;Handle&lt;U64&gt;, CryptoError&gt; ! {{Alloc}}",
    ),
    (
        "eff-panel-secret",
        "pub fn vault_authorize_sign(v: &amp;McuVault8, handle: Handle&lt;U64&gt;, suite: CryptoSuite) -&gt; Result&lt;U32, CryptoError&gt; ! {{PqcSign}}",
    ),
];

fn unescape_format_html(raw: &str) -> String {
    raw.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("{{", "{")
        .replace("}}", "}")
}

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .map(PathBuf::from)
        .unwrap_or_else(|| panic!("sn-xtask manifest must sit at crates/sn-xtask"))
}

#[test]
fn sn_site_eff_panel_snippets_pass_srx_sn_check() {
    let root = repo_root();
    let routes_rs = fs::read_to_string(root.join("crates/sn-site/src/routes.rs"))
        .unwrap_or_else(|e| panic!("read sn-site routes.rs: {e}"));

    let mut sigs = Vec::with_capacity(EXPECTED_PANELS.len());
    for &(class_name, expected_sig) in EXPECTED_PANELS {
        let marker = format!("class=\\\"eff-panel {class_name}\\\"");
        let idx = routes_rs
            .find(&marker)
            .unwrap_or_else(|| panic!("missing {class_name} in sn-site/src/routes.rs"));
        let window = &routes_rs[idx..(idx + 320).min(routes_rs.len())];
        assert!(
            window.contains(expected_sig),
            "{class_name} missing canonical signature '{expected_sig}' in sn-site/src/routes.rs"
        );
        sigs.push(unescape_format_html(expected_sig));
    }

    let module = format!(
        "enum CryptoSuite {{ Ed25519 }}\n\
enum CryptoError {{ Denied }}\n\
struct McuVault8 {{ active_keys: U32 }}\n\
\n\
{} {{\n    return a + b;\n}}\n\
\n\
{} {{\n    return seed;\n}}\n\
\n\
{} {{\n    let _ = v.active_keys;\n    let _ = suite;\n    let _ = task_id;\n    return Err(CryptoError::Denied);\n}}\n\
\n\
{} {{\n    let _ = suite;\n    let _ = handle;\n    return Ok(v.active_keys);\n}}\n",
        sigs[0], sigs[1], sigs[2], sigs[3]
    );

    let tmp_path = std::env::temp_dir().join(format!("sn-site-snippets-{}.sn", std::process::id()));
    fs::write(&tmp_path, &module).unwrap_or_else(|e| panic!("write temp .sn: {e}"));

    let output = Command::new("cargo")
        .current_dir(&root)
        .args([
            "run",
            "--manifest-path",
            "crates/srx-sn/Cargo.toml",
            "--",
            "check",
        ])
        .arg(&tmp_path)
        .output()
        .unwrap_or_else(|e| panic!("run srx-sn check: {e}"));

    let _ = fs::remove_file(&tmp_path);

    if !output.status.success() {
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        panic!(
            "srx-sn check failed ({}):\nSTDOUT:\n{stdout}\nSTDERR:\n{stderr}\nMODULE:\n{module}",
            output.status
        );
    }
}
