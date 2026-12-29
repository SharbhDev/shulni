//! Standalone pure-Rust `std`-only static asset generator for Shulni (`design/rfc-sn-asset-gen.md`).

pub mod csv;
pub mod diagnostics;
pub mod emit;
pub mod manifest;
pub mod raw_bytes;
pub mod security;
pub mod tables;

use std::ffi::OsString;
use std::path::PathBuf;

use diagnostics::{EXIT_CLI, EXIT_ERROR, EXIT_OK};
use security::{has_control_or_invisible, sanitize_stderr_text};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CliArgs {
    pub help: bool,
    pub check_only: bool,
    pub manifest_path: Option<PathBuf>,
}

pub fn parse_args(raw_args: &[OsString]) -> Result<CliArgs, String> {
    let mut help = false;
    let mut check_only = false;
    let mut manifest_path: Option<PathBuf> = None;

    for raw in raw_args {
        let arg = raw
            .to_str()
            .ok_or_else(|| "CLI argument must be valid UTF-8.".to_owned())?;
        if has_control_or_invisible(arg) {
            return Err(
                "CLI argument contains forbidden control or invisible characters.".to_owned(),
            );
        }
        match arg {
            "-h" | "--help" => {
                help = true;
            }
            "--check" => {
                if check_only {
                    return Err("Duplicate flag '--check'.".to_owned());
                }
                check_only = true;
            }
            other if other.starts_with('-') => {
                return Err(format!("Unknown flag '{}'.", sanitize_stderr_text(other)));
            }
            path => {
                if manifest_path.is_some() {
                    return Err("Expected exactly one <manifest-path> argument.".to_owned());
                }
                manifest_path = Some(PathBuf::from(path));
            }
        }
    }

    if !help && manifest_path.is_none() {
        return Err("Missing required <manifest-path> argument.".to_owned());
    }

    Ok(CliArgs {
        help,
        check_only,
        manifest_path,
    })
}

pub fn run_cli(raw_args: &[OsString]) -> u8 {
    let args = match parse_args(raw_args) {
        Ok(a) => a,
        Err(msg) => {
            eprintln!("error: {}", sanitize_stderr_text(&msg));
            eprintln!("usage: sn-asset-gen <manifest-path> [--check]");
            return EXIT_CLI;
        }
    };
    if args.help {
        println!("usage: sn-asset-gen <manifest-path> [--check]");
        return EXIT_OK;
    }
    let Some(manifest_path) = args.manifest_path else {
        return EXIT_CLI;
    };
    match emit::run_manifest(&manifest_path, args.check_only) {
        Ok(()) => EXIT_OK,
        Err(diags) => {
            let mut code = EXIT_ERROR;
            for d in &diags {
                let d_code = d.code.exit_code();
                if d_code == 1 && diags.iter().all(|x| x.code.exit_code() == 1) {
                    code = 1;
                }
                eprintln!("{}", sanitize_stderr_text(&d.to_string()));
            }
            code
        }
    }
}
