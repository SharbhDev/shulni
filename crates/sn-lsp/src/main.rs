//! `sn-lsp` stdio binary entry point.

use sn_lsp::LspServer;
use srx_sn::ir::TargetProfile;
use std::io;
use std::path::PathBuf;
use std::process::ExitCode;

fn print_usage() {
    println!("Usage: sn-lsp [--profile <host|rp2350>] [--depot <dir>] [--version] [--help]");
}

#[derive(Debug, PartialEq, Eq)]
enum LspCommand {
    Version,
    Help,
    Serve {
        profile: TargetProfile,
        depot_dir: Option<PathBuf>,
    },
}

fn parse_profile(raw: &str) -> Result<TargetProfile, String> {
    match raw {
        "host" | "HostOsSlab" => Ok(TargetProfile::HostOsSlab),
        "rp2350" | "mcu" | "McuStaticVault" | "McuRp2350" => Ok(TargetProfile::McuStaticVault),
        other => Err(format!(
            "Unknown profile '{other}'. Expected 'host' or 'rp2350'."
        )),
    }
}

fn parse_cli_args(args: &[String]) -> Result<LspCommand, String> {
    let mut profile = TargetProfile::HostOsSlab;
    let mut depot_dir: Option<PathBuf> = None;
    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--version" | "-V" => {
                if args.len() != 1 {
                    return Err(format!("Unexpected arguments alongside '{}'.", args[i]));
                }
                return Ok(LspCommand::Version);
            }
            "--help" | "-h" => {
                if args.len() != 1 {
                    return Err(format!("Unexpected arguments alongside '{}'.", args[i]));
                }
                return Ok(LspCommand::Help);
            }
            "--profile" => {
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err("--profile requires 'host' or 'rp2350'.".to_owned());
                };
                profile = parse_profile(val)?;
            }
            other if other.starts_with("--profile=") => {
                let Some(val) = other.strip_prefix("--profile=") else {
                    return Err("--profile= requires 'host' or 'rp2350'.".to_owned());
                };
                profile = parse_profile(val)?;
            }
            "--depot" => {
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err("--depot requires a directory path.".to_owned());
                };
                if val.is_empty() {
                    return Err("--depot requires a non-empty directory path.".to_owned());
                }
                depot_dir = Some(PathBuf::from(val));
            }
            other if other.starts_with("--depot=") => {
                let Some(val) = other.strip_prefix("--depot=") else {
                    return Err("--depot= requires a non-empty directory path.".to_owned());
                };
                if val.is_empty() {
                    return Err("--depot= requires a non-empty directory path.".to_owned());
                }
                depot_dir = Some(PathBuf::from(val));
            }
            other => {
                return Err(format!("Unknown argument '{other}'."));
            }
        }
        i += 1;
    }
    Ok(LspCommand::Serve { profile, depot_dir })
}

fn run() -> Result<u8, String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match parse_cli_args(&args)? {
        LspCommand::Version => {
            println!("sn-lsp {}", env!("CARGO_PKG_VERSION"));
            Ok(0)
        }
        LspCommand::Help => {
            print_usage();
            Ok(0)
        }
        LspCommand::Serve { profile, depot_dir } => {
            let stdin = io::stdin();
            let stdout = io::stdout();
            let mut server = LspServer::with_depot(profile, depot_dir);
            server.run_stdio(&mut stdin.lock(), &mut stdout.lock())
        }
    }
}

/// Worker thread stack matching `srx_sn::frontend::MAX_TREE_DEPTH` (512) and
/// `crates/srx-sn/src/main.rs` so deep valid `.sn` ASTs do not overflow the default main stack.
const MAIN_STACK_BYTES: usize = 64 * 1024 * 1024;

fn main() -> ExitCode {
    let outcome = match std::thread::Builder::new()
        .name("sn-lsp-main".to_owned())
        .stack_size(MAIN_STACK_BYTES)
        .spawn(run)
    {
        Ok(handle) => match handle.join() {
            Ok(res) => res,
            Err(_) => Err("sn-lsp worker thread panicked.".to_owned()),
        },
        Err(_) => run(),
    };
    match outcome {
        Ok(0) => ExitCode::SUCCESS,
        Ok(code) => ExitCode::from(code),
        Err(err) => {
            eprintln!("ERROR: {err}");
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn rejects_empty_depot_and_preserves_single_prefix_strip() {
        assert!(parse_cli_args(&args(&["--depot", ""])).is_err());
        assert!(parse_cli_args(&args(&["--depot="])).is_err());
        assert_eq!(
            parse_cli_args(&args(&["--depot=--depot=dir"])),
            Ok(LspCommand::Serve {
                profile: TargetProfile::HostOsSlab,
                depot_dir: Some(PathBuf::from("--depot=dir")),
            })
        );
        assert_eq!(
            parse_cli_args(&args(&["--profile=rp2350", "--depot", "/tmp/depot"])),
            Ok(LspCommand::Serve {
                profile: TargetProfile::McuStaticVault,
                depot_dir: Some(PathBuf::from("/tmp/depot")),
            })
        );
    }

    #[test]
    fn version_and_help_reject_trailing_or_mixed_args() {
        assert_eq!(
            parse_cli_args(&args(&["--version"])),
            Ok(LspCommand::Version)
        );
        assert_eq!(parse_cli_args(&args(&["--help"])), Ok(LspCommand::Help));
        assert!(parse_cli_args(&args(&["--version", "--bogus"])).is_err());
        assert!(parse_cli_args(&args(&["--depot", "/tmp/d", "--version"])).is_err());
    }
}
