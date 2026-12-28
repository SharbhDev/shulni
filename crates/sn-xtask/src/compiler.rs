//! Pure-Rust convenience wrapper for offline ISO C23 `stage0_min.c` bootstrap builds (`ADR-0009`).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CompilerAction {
    Help,
    Build {
        cc: String,
        out_dir: PathBuf,
    },
}

fn validate_token(flag: &str, raw: &str) -> Result<String, String> {
    if raw.is_empty()
        || raw.starts_with('-')
        || raw.chars().any(crate::is_control_or_invisible)
    {
        return Err(format!("Invalid {flag} value."));
    }
    Ok(raw.to_owned())
}

pub fn print_usage() {
    println!("Usage: cargo xtask compiler build [--cc <cc>] [--out <dir>]");
    println!(
        "  Compile bootstrap/stage0/stage0_min.c with ISO C23 and emit stage2a.c (ADR-0009 Phase 2)."
    );
}

pub fn parse_args(args: &[String]) -> Result<CompilerAction, String> {
    let Some(first) = args.first().map(String::as_str) else {
        return Err("Missing compiler subcommand (expected `build`).".to_owned());
    };
    if matches!(first, "-h" | "--help" | "help") {
        if args.len() > 1 {
            return Err(format!("Unexpected arguments after '{first}'."));
        }
        return Ok(CompilerAction::Help);
    }
    if first != "build" {
        return Err(format!("Unknown compiler subcommand: '{first}'."));
    }

    let mut cc: Option<String> = None;
    let mut out_dir: Option<PathBuf> = None;
    let mut i = 1usize;
    while i < args.len() {
        let arg = args[i].as_str();
        if let Some(val) = arg.strip_prefix("--cc=") {
            if cc.is_some() {
                return Err("Duplicate --cc flag for `compiler build`.".to_owned());
            }
            cc = Some(validate_token("--cc", val)?);
            i += 1;
            continue;
        }
        if let Some(val) = arg.strip_prefix("--out=") {
            if out_dir.is_some() {
                return Err("Duplicate --out flag for `compiler build`.".to_owned());
            }
            out_dir = Some(PathBuf::from(validate_token("--out", val)?));
            i += 1;
            continue;
        }
        match arg {
            "--cc" => {
                if cc.is_some() {
                    return Err("Duplicate --cc flag for `compiler build`.".to_owned());
                }
                let Some(val) = args.get(i + 1) else {
                    return Err("Missing value for --cc.".to_owned());
                };
                cc = Some(validate_token("--cc", val)?);
                i += 2;
            }
            "--out" => {
                if out_dir.is_some() {
                    return Err("Duplicate --out flag for `compiler build`.".to_owned());
                }
                let Some(val) = args.get(i + 1) else {
                    return Err("Missing value for --out.".to_owned());
                };
                out_dir = Some(PathBuf::from(validate_token("--out", val)?));
                i += 2;
            }
            "-h" | "--help" => {
                if args.len() != 2 {
                    return Err("Unexpected arguments alongside --help.".to_owned());
                }
                return Ok(CompilerAction::Help);
            }
            other => {
                return Err(format!("Unknown argument '{other}' for `compiler build`."));
            }
        }
    }

    Ok(CompilerAction::Build {
        cc: cc.unwrap_or_else(|| "cc".to_owned()),
        out_dir: out_dir.unwrap_or_else(|| PathBuf::from("target/bootstrap")),
    })
}

fn is_regular_non_symlink(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| !m.file_type().is_symlink() && m.file_type().is_file())
}

pub fn run(repo_root: &Path, raw_args: &[String]) -> Result<(), String> {
    match parse_args(raw_args)? {
        CompilerAction::Help => {
            print_usage();
            Ok(())
        }
        CompilerAction::Build { cc, out_dir } => {
            let seed = repo_root.join("bootstrap/stage0/stage0_min.c");
            let entry = repo_root.join("compiler/srx-sn/src/main.sn");
            if !is_regular_non_symlink(&seed) {
                return Err(format!(
                    "Missing Phase 2 seed '{}' (ADR-0009).",
                    seed.display()
                ));
            }
            if !is_regular_non_symlink(&entry) {
                return Err(format!(
                    "Missing Phase 2 compiler entry '{}' (ADR-0009).",
                    entry.display()
                ));
            }
            let out_abs = if out_dir.is_absolute() {
                out_dir
            } else {
                repo_root.join(out_dir)
            };
            if let Ok(meta) = fs::symlink_metadata(&out_abs)
                && (meta.file_type().is_symlink() || !meta.file_type().is_dir())
            {
                return Err(format!(
                    "Refusing to write to symlink or non-directory '{}'.",
                    out_abs.display()
                ));
            }
            fs::create_dir_all(&out_abs)
                .map_err(|e| format!("Failed creating '{}': {e}", out_abs.display()))?;

            let stage1_bin = out_abs.join(if cfg!(windows) {
                "stage1_min.exe"
            } else {
                "stage1_min"
            });
            let stage2a_c = out_abs.join("stage2a.c");

            let cc_status = Command::new(&cc)
                .args(["-std=c23", "-O2", "-o"])
                .arg(&stage1_bin)
                .arg(&seed)
                .status()
                .map_err(|e| format!("Failed spawning '{cc}': {e}"))?;
            if !cc_status.success() {
                return Err(format!(
                    "Compiling '{}' failed with exit {:?}.",
                    seed.display(),
                    cc_status.code()
                ));
            }

            let emit_status = Command::new(&stage1_bin)
                .arg("emit-c23")
                .arg(&entry)
                .arg("-o")
                .arg(&stage2a_c)
                .status()
                .map_err(|e| format!("Failed spawning '{}': {e}", stage1_bin.display()))?;
            if !emit_status.success() {
                return Err(format!(
                    "stage1_min emit-c23 failed with exit {:?}.",
                    emit_status.code()
                ));
            }
            println!(
                "Built '{}' and emitted '{}'.",
                stage1_bin.display(),
                stage2a_c.display()
            );
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{CompilerAction, parse_args, run};
    use std::path::PathBuf;

    fn strs(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn parses_compiler_build_args_and_rejects_bad_flags() {
        assert_eq!(parse_args(&strs(&["--help"])), Ok(CompilerAction::Help));
        assert_eq!(
            parse_args(&strs(&["build"])),
            Ok(CompilerAction::Build {
                cc: "cc".to_owned(),
                out_dir: PathBuf::from("target/bootstrap"),
            })
        );
        assert_eq!(
            parse_args(&strs(&["build", "--cc", "clang", "--out", "out_dir"])),
            Ok(CompilerAction::Build {
                cc: "clang".to_owned(),
                out_dir: PathBuf::from("out_dir"),
            })
        );
        assert_eq!(
            parse_args(&strs(&["build", "--cc=gcc-15", "--out=bdir"])),
            Ok(CompilerAction::Build {
                cc: "gcc-15".to_owned(),
                out_dir: PathBuf::from("bdir"),
            })
        );
        assert!(parse_args(&[]).is_err());
        assert!(parse_args(&strs(&["unknown"])).is_err());
        assert!(parse_args(&strs(&["build", "--cc"])).is_err());
        assert!(parse_args(&strs(&["build", "--cc", "bad\u{202E}"])).is_err());
        assert!(parse_args(&strs(&["build", "--cc=gcc", "--cc", "clang"])).is_err());
        assert!(parse_args(&strs(&["build", "--out", "-bad"])).is_err());
    }

    #[test]
    fn compiler_build_fails_closed_when_phase2_seed_is_missing() {
        let dir = std::env::temp_dir().join(format!(
            "sn-xtask-compiler-miss-{}",
            std::process::id()
        ));
        let res = run(&dir, &strs(&["build"]));
        assert!(res.is_err());
        if let Err(msg) = res {
            assert!(msg.contains("stage0_min.c"), "unexpected error: {msg}");
        }
    }
}
