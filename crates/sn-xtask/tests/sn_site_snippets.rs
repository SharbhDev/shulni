//! Each Compiler Studio preset that `sn-site` ships does what its label says.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const PRESETS: usize = 8;

fn repo_root() -> Result<PathBuf, String> {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .map(PathBuf::from)
        .ok_or_else(|| "sn-xtask manifest must sit at crates/sn-xtask".to_owned())
}

fn unescape_html(raw: &str) -> String {
    [
        ("&gt;", ">"),
        ("&lt;", "<"),
        ("&#123;", "{"),
        ("&#125;", "}"),
        ("&#10;", "\n"),
        ("&amp;", "&"),
    ]
    .iter()
    .fold(raw.to_owned(), |text, (from, to)| text.replace(from, to))
}

/// Returns the `(label, source)` pair of each `<option data-sn>` in `routes.rs`.
fn presets(routes: &str) -> Result<Vec<(String, String)>, String> {
    routes
        .split("data-sn=\\\"")
        .skip(1)
        .map(|chunk| {
            let (source, rest) = chunk.split_once("\\\"").ok_or("unterminated data-sn")?;
            let (_, rest) = rest.split_once('>').ok_or("unterminated <option>")?;
            let (label, _) = rest.split_once("</option>").ok_or("missing </option>")?;
            Ok((unescape_html(label), unescape_html(source)))
        })
        .collect()
}

/// Runs `srx-sn` and returns its exit state with both output streams.
fn srx_sn(root: &Path, args: &[&str]) -> Result<(bool, String), String> {
    let output = Command::new("cargo")
        .current_dir(root)
        .args(["run", "-q", "--manifest-path", "crates/srx-sn/Cargo.toml"])
        .arg("--")
        .args(args)
        .output()
        .map_err(|e| format!("run srx-sn {args:?}: {e}"))?;
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    Ok((output.status.success(), text))
}

#[test]
fn sn_site_studio_presets_behave_as_labelled() -> Result<(), String> {
    let root = repo_root()?;
    let routes = fs::read_to_string(root.join("crates/sn-site/src/routes.rs"))
        .map_err(|e| format!("read sn-site routes.rs: {e}"))?;
    let presets = presets(&routes)?;
    assert_eq!(presets.len(), PRESETS, "studio preset count changed");

    let tmp = std::env::temp_dir().join(format!("sn-site-presets-{}", std::process::id()));
    for (index, (label, source)) in presets.iter().enumerate() {
        let dir = tmp.join(index.to_string());
        fs::create_dir_all(&dir).map_err(|e| format!("create {dir:?}: {e}"))?;
        let file = dir.join("preset.sn");
        fs::write(&file, source).map_err(|e| format!("write {file:?}: {e}"))?;
        let file = file.to_string_lossy().into_owned();
        let out = dir.join("out").to_string_lossy().into_owned();
        let abi = dir.join("abi").to_string_lossy().into_owned();
        let emit = ["emit-c11", &file, "--out-dir", &out, "--abi-dir", &abi];

        if let Some(code) = label.strip_prefix("Reject: ") {
            // `check` names front-end codes; a backend rejection appears at emission.
            let (mut ok, mut text) = srx_sn(&root, &["check", &file])?;
            if ok {
                (ok, text) = srx_sn(&root, &emit)?;
            }
            assert!(!ok && text.contains(code), "{label}: {text}");
        } else {
            if label.starts_with("Mechanical Fix") {
                let (ok, text) = srx_sn(&root, &["check", &file])?;
                assert!(!ok, "{label} needs no fix: {text}");
                let (ok, text) = srx_sn(&root, &["fix", &file])?;
                assert!(ok, "{label}: {text}");
            }
            let (ok, text) = srx_sn(&root, &emit)?;
            assert!(ok, "{label}: {text}");
        }
    }
    fs::remove_dir_all(&tmp).map_err(|e| format!("remove {tmp:?}: {e}"))
}
