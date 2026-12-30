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

pub const MAX_CLI_ARGS: usize = 32;
const MAX_CLI_ARG_BYTES: usize = 4_096;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CliArgs {
    pub help: bool,
    pub check_only: bool,
    pub manifest_path: Option<PathBuf>,
}

pub fn parse_args(raw_args: &[OsString]) -> Result<CliArgs, String> {
    if raw_args.len() > MAX_CLI_ARGS {
        return Err("Too many CLI arguments.".to_owned());
    }
    let mut help = false;
    let mut check_only = false;
    let mut manifest_path: Option<PathBuf> = None;

    for raw in raw_args {
        if raw.as_encoded_bytes().len() > MAX_CLI_ARG_BYTES {
            return Err("CLI argument exceeds maximum byte length.".to_owned());
        }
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
                if raw_args.len() != 1 {
                    return Err(format!("Unexpected arguments alongside '{arg}'."));
                }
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
                if path.trim().is_empty() {
                    return Err("Manifest path must not be empty.".to_owned());
                }
                if manifest_path.is_some() {
                    return Err("Expected exactly one <manifest-path> argument.".to_owned());
                }
                let p = PathBuf::from(path);
                security::validate_cli_path_components(&p)?;
                manifest_path = Some(p);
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

#[cfg(test)]
mod tests {
    use super::{MAX_CLI_ARG_BYTES, MAX_CLI_ARGS, parse_args};
    use std::ffi::OsString;
    use std::path::PathBuf;

    #[test]
    fn parse_args_enforces_bounds_and_rejects_empty_manifest_path() -> Result<(), String> {
        let too_many: Vec<OsString> = (0..=MAX_CLI_ARGS)
            .map(|i| OsString::from(format!("a{i}")))
            .collect();
        assert!(parse_args(&too_many).is_err());

        let oversized = vec![OsString::from("x".repeat(MAX_CLI_ARG_BYTES + 1))];
        assert!(parse_args(&oversized).is_err());

        assert!(parse_args(&[OsString::from("")]).is_err());
        assert!(parse_args(&[OsString::from("   ")]).is_err());

        let ok = parse_args(&[OsString::from("sn.assets.toml"), OsString::from("--check")])?;
        assert!(!ok.help);
        assert!(ok.check_only);
        assert_eq!(ok.manifest_path, Some(PathBuf::from("sn.assets.toml")));

        let help_ok = parse_args(&[OsString::from("--help")])?;
        assert!(help_ok.help);
        assert!(!help_ok.check_only);
        assert!(help_ok.manifest_path.is_none());

        for bad_help in [
            vec![OsString::from("--help"), OsString::from("--check")],
            vec![OsString::from("--help"), OsString::from("sn.assets.toml")],
            vec![OsString::from("--help"), OsString::from("--help")],
        ] {
            assert!(
                parse_args(&bad_help).is_err(),
                "expected rejection for {bad_help:?}"
            );
        }

        for bad_path in [
            "CON.toml",
            "CONIN$.toml",
            "CONOUT$.toml",
            "COM0.toml",
            "LPT0.toml",
            "dir/CON .toml",
            "dir/sn.assets.toml.",
            "dir /sn.assets.toml",
        ] {
            assert!(
                parse_args(&[OsString::from(bad_path)]).is_err(),
                "expected rejection for manifest path {bad_path:?}"
            );
        }

        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStringExt as _;
            let mut oversized_invalid = vec![b'x'; MAX_CLI_ARG_BYTES + 1];
            oversized_invalid.push(0xff);
            let err = parse_args(&[OsString::from_vec(oversized_invalid)])
                .err()
                .unwrap_or_default();
            assert!(
                err.contains("maximum byte length"),
                "unexpected error: {err}"
            );
        }
        Ok(())
    }
}
