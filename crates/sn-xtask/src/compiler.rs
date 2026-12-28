//! Pure-Rust convenience wrapper for offline ISO C23 `stage0_min.c` bootstrap builds (`ADR-0009`).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CompilerAction {
    Help,
    Build { cc: String, out_dir: PathBuf },
}

const MAX_TOKEN_BYTES: usize = 4_096;

fn validate_token(flag: &str, raw: &str) -> Result<String, String> {
    if raw.trim().is_empty()
        || raw.len() > MAX_TOKEN_BYTES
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

fn is_system_root_symlink(path: &Path) -> bool {
    #[cfg(target_os = "macos")]
    {
        matches!(path.to_str(), Some("/var" | "/tmp" | "/etc"))
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = path;
        false
    }
}

fn reject_symlink_ancestors(dir: &Path) -> Result<(), String> {
    for ancestor in dir.ancestors() {
        if ancestor.as_os_str().is_empty()
            || ancestor.parent().is_none()
            || is_system_root_symlink(ancestor)
        {
            continue;
        }
        match fs::symlink_metadata(ancestor) {
            Ok(meta) => {
                if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
                    return Err(format!(
                        "Refusing to write to symlink or non-directory '{}'.",
                        ancestor.display()
                    ));
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(format!("Failed inspecting '{}': {e}", ancestor.display())),
        }
    }
    Ok(())
}

fn reject_symlink_output_target(path: &Path) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            if meta.file_type().is_symlink() || !meta.file_type().is_file() {
                return Err(format!(
                    "Refusing to overwrite symlink or non-regular file '{}'.",
                    path.display()
                ));
            }
            Ok(())
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("Failed inspecting '{}': {e}", path.display())),
    }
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
            reject_symlink_ancestors(&out_abs)?;
            fs::create_dir_all(&out_abs)
                .map_err(|e| format!("Failed creating '{}': {e}", out_abs.display()))?;

            let stage1_bin = out_abs.join(if cfg!(windows) {
                "stage1_min.exe"
            } else {
                "stage1_min"
            });
            let stage2a_c = out_abs.join("stage2a.c");
            reject_symlink_output_target(&stage1_bin)?;
            reject_symlink_output_target(&stage2a_c)?;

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
        assert!(parse_args(&strs(&["build", "--cc", "   "])).is_err());
        assert!(parse_args(&strs(&["build", "--out", "   "])).is_err());
        assert!(parse_args(&strs(&["build", "--cc", "bad\u{3164}"])).is_err());
        assert!(parse_args(&strs(&["build", "--out", "bad\u{3164}"])).is_err());
        let oversized = "a".repeat(super::MAX_TOKEN_BYTES + 1);
        assert!(parse_args(&strs(&["build", "--cc", &oversized])).is_err());
        assert!(parse_args(&strs(&["build", "--out", &oversized])).is_err());
        assert!(parse_args(&strs(&["build", "--cc=gcc", "--cc", "clang"])).is_err());
        assert!(parse_args(&strs(&["build", "--out", "-bad"])).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn compiler_build_rejects_symlink_out_ancestor_and_output_target() -> Result<(), String> {
        use std::fs;
        use std::os::unix::fs::symlink;

        let dir =
            std::env::temp_dir().join(format!("sn-xtask-compiler-sym-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let seed_dir = dir.join("bootstrap/stage0");
        let entry_dir = dir.join("compiler/srx-sn/src");
        let real_out = dir.join("real_out");
        let link_out = dir.join("link_out");
        fs::create_dir_all(&seed_dir).map_err(|e| e.to_string())?;
        fs::create_dir_all(&entry_dir).map_err(|e| e.to_string())?;
        fs::create_dir_all(&real_out).map_err(|e| e.to_string())?;
        fs::write(
            seed_dir.join("stage0_min.c"),
            b"int main(void){return 0;}\n",
        )
        .map_err(|e| e.to_string())?;
        fs::write(entry_dir.join("main.sn"), b"fn main() -> U64 { 0 }\n")
            .map_err(|e| e.to_string())?;
        symlink(&real_out, &link_out).map_err(|e| e.to_string())?;

        let nested = link_out.join("nested").display().to_string();
        assert!(run(&dir, &strs(&["build", "--out", &nested])).is_err());

        let target_out = dir.join("target_out");
        fs::create_dir_all(&target_out).map_err(|e| e.to_string())?;
        let dummy = dir.join("dummy");
        fs::write(&dummy, b"x").map_err(|e| e.to_string())?;

        symlink(&dummy, target_out.join("stage1_min")).map_err(|e| e.to_string())?;
        let out_str = target_out.display().to_string();
        assert!(run(&dir, &strs(&["build", "--out", &out_str])).is_err());

        let _ = fs::remove_file(target_out.join("stage1_min"));
        symlink(&dummy, target_out.join("stage2a.c")).map_err(|e| e.to_string())?;
        assert!(run(&dir, &strs(&["build", "--out", &out_str])).is_err());

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn compiler_build_fails_closed_when_phase2_seed_is_missing() {
        let dir =
            std::env::temp_dir().join(format!("sn-xtask-compiler-miss-{}", std::process::id()));
        let res = run(&dir, &strs(&["build"]));
        assert!(res.is_err());
        if let Err(msg) = res {
            assert!(msg.contains("stage0_min.c"), "unexpected error: {msg}");
        }
    }
}
