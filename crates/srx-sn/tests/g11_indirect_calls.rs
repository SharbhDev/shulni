//! G11: The checked Shulni corpus has no indirect-call IR.

use srx_sn::check_source;
use srx_sn::ir::{Instr, ModuleIr};
use srx_sn::pkg::check_package;
use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

const ROOTS: &[&str] = &[
    "compiler",
    "learn/katas",
    "probes",
    "stdlib",
    "tools",
    "wave1",
    "wave3",
    "wave4",
];
const STARTERS: &[&str] = &[
    "learn/katas/01-effect-leak/starter/main.sn",
    "learn/katas/02-secret-opacity/starter/main.sn",
    "learn/katas/03-yield-lock/starter/main.sn",
];

fn collect(
    path: &Path,
    manifests: &mut Vec<PathBuf>,
    sources: &mut Vec<PathBuf>,
) -> io::Result<()> {
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        let name = entry.file_name();
        let kind = entry.file_type()?;
        let path = entry.path();
        if kind.is_dir() && name != "target" && !name.to_string_lossy().starts_with('.') {
            collect(&path, manifests, sources)?;
        } else if kind.is_file() {
            if name == "sn.toml" {
                manifests.push(path);
            } else if path.extension().is_some_and(|ext| ext == "sn") {
                sources.push(path);
            }
        }
    }
    Ok(())
}

fn audit_calls(module: &ModuleIr) -> usize {
    let mut direct_calls = 0;
    for function in &module.functions {
        for instr in &function.instrs {
            // Keep this match exhaustive. If IR adds an instruction, this test
            // must classify it rather than silently ignore a new call form.
            match instr {
                Instr::Call { callee, .. } | Instr::CallEffect { callee, .. } => {
                    assert_ne!(callee, "call_indirect");
                }
                Instr::ConstInt { .. }
                | Instr::ConstBool { .. }
                | Instr::BinWrap { .. }
                | Instr::AllocArena { .. }
                | Instr::CtEq { .. } => {}
            }
        }
        // Wave 0 keeps checked calls in the body and the named call graph.
        for callee in &function.body_callees {
            assert_ne!(callee, "call_indirect", "{}", function.name);
            direct_calls += 1;
        }
    }
    direct_calls
}

#[test]
fn checked_corpus_has_no_indirect_calls() -> Result<(), String> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut manifests = Vec::new();
    let mut sources = Vec::new();
    for path in ROOTS {
        collect(&root.join(path), &mut manifests, &mut sources).map_err(|e| e.to_string())?;
    }
    manifests.sort();
    sources.sort();
    assert!(manifests.len() >= 9);
    assert!(sources.len() >= 60);

    let mut package_sources = BTreeSet::new();
    let mut direct_calls = 0;
    for manifest in manifests {
        let (pkg, module) =
            check_package(&manifest).map_err(|e| format!("{}: {e:?}", manifest.display()))?;
        direct_calls += audit_calls(&module);
        for source in pkg.modules {
            package_sources.insert(source.file_path.canonicalize().map_err(|e| e.to_string())?);
        }
    }
    for path in sources {
        let name = path.strip_prefix(&root).map_err(|e| e.to_string())?;
        let name = name.to_string_lossy().replace('\\', "/");
        if STARTERS.contains(&name.as_str())
            || package_sources.contains(&path.canonicalize().map_err(|e| e.to_string())?)
        {
            continue;
        }
        let src = fs::read_to_string(&path).map_err(|e| e.to_string())?;
        let module = check_source(&name, &src).map_err(|e| format!("{name}: {e:?}"))?;
        direct_calls += audit_calls(&module);
    }
    assert!(direct_calls > 0, "corpus did not exercise direct calls");
    Ok(())
}

#[test]
fn unannotated_indirect_call_and_value_dispatch_are_rejected() -> Result<(), String> {
    let pseudo = r"
extern fn call_indirect() -> U32 ! {}
pub fn run() -> U32 ! {} { call_indirect() }
";
    let Err(err) = check_source("indirect.sn", pseudo) else {
        return Err("G11 accepted an unannotated indirect call".to_owned());
    };
    assert!(err.iter().any(|diag| diag.code == "SN_IR_02"));

    let value_call = "pub fn run(callback: U32) -> U32 ! {} { callback() }";
    assert!(check_source("value-call.sn", value_call).is_err());
    let fn_ptr = "pub fn run(callback: fn(U32) -> U32) -> U32 ! {} { callback(1) }";
    assert!(check_source("fn-ptr.sn", fn_ptr).is_err());
    Ok(())
}
