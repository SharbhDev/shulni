//! `sn-lsp` stdio binary entry point.

use sn_lsp::worker_client::WorkerClientConfig;
use sn_lsp::{LspProfile, LspServer, profile};
use std::io;
use std::path::{Component, Path, PathBuf};
use std::process::ExitCode;

fn print_usage() {
    println!(
        "Usage: sn-lsp [--profile <host|rp2350>] [--depot <dir>] [--worker] [--version] [--help]"
    );
}

#[derive(Debug, PartialEq, Eq)]
enum LspCommand {
    Version,
    Help,
    Serve {
        profile: LspProfile,
        depot_dir: Option<PathBuf>,
        use_worker: bool,
    },
}

const MAX_CLI_ARGS: usize = 64;
const MAX_CLI_ARG_BYTES: usize = 4_096;
const MAX_STDERR_SANITIZE_BYTES: usize = 8 * 1024;
const MAX_STDERR_SCAN_BYTES: usize = MAX_STDERR_SANITIZE_BYTES * 8;
const EXIT_ORACLE_RETIRED: u8 = 4;
const SRX_ERR_ORACLE_RETIRED: &str = "SRX_ERR_ORACLE_RETIRED";

fn validate_srx_sn_backend_env(
    raw: Result<String, std::env::VarError>,
    has_in_process_oracle: bool,
) -> Result<bool, (u8, String)> {
    match raw {
        Err(std::env::VarError::NotPresent) => Ok(false),
        Err(std::env::VarError::NotUnicode(_)) => Err((
            2,
            "Invalid SRX_SN_BACKEND value: must be valid UTF-8 (expected 'rust' or 'sn')."
                .to_owned(),
        )),
        Ok(val) if val.is_empty() || val == "sn" => Ok(false),
        Ok(val) if val == "rust" => {
            if !has_in_process_oracle {
                return Err((
                    EXIT_ORACLE_RETIRED,
                    format!(
                        "{SRX_ERR_ORACLE_RETIRED}: SRX_SN_BACKEND=rust is retired in zero-oracle sn-lsp builds (ADR-0009)."
                    ),
                ));
            }
            Ok(true)
        }
        Ok(other) => Err((
            2,
            format!(
                "Invalid SRX_SN_BACKEND value '{}' (expected 'rust' or 'sn').",
                sanitize_terminal_text(&other)
            ),
        )),
    }
}

fn is_invisible_or_control(ch: char) -> bool {
    ch.is_control() || sn_lsp::scrub::is_disallowed_invisible(ch)
}

fn is_windows_reserved_device_name(seg: &str) -> bool {
    let stem = seg.split('.').next().unwrap_or(seg).trim_end_matches(' ');
    let upper = stem.to_ascii_uppercase();
    matches!(
        upper.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "CONIN$"
            | "CONOUT$"
            | "COM0"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT0"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

fn validate_depot_arg(val: &str, flag: &str) -> Result<PathBuf, String> {
    if val.len() > MAX_CLI_ARG_BYTES {
        return Err(format!(
            "{flag} exceeds maximum length of {MAX_CLI_ARG_BYTES} bytes."
        ));
    }
    if val.trim().is_empty() || val != val.trim() {
        return Err(format!(
            "{flag} requires a non-empty, trimmed directory path."
        ));
    }
    if val.chars().any(is_invisible_or_control) {
        return Err(format!(
            "{flag} path must not contain control or invisible characters."
        ));
    }
    let path = Path::new(val);
    for comp in path.components() {
        if let Component::Normal(os) = comp
            && let Some(seg) = os.to_str()
            && seg.split(['/', '\\']).any(|sub| {
                sub.contains(':')
                    || sub.ends_with('.')
                    || sub.ends_with(' ')
                    || is_windows_reserved_device_name(sub)
            })
        {
            return Err(format!(
                "{flag} path contains an unsafe Windows device name, ADS colon, or trailing dot/space."
            ));
        }
    }
    Ok(path.to_path_buf())
}

fn collect_cli_args<I: IntoIterator<Item = std::ffi::OsString>>(
    raw: I,
) -> Result<Vec<String>, String> {
    let mut args: Vec<String> = Vec::new();
    for item in raw {
        if args.len() >= MAX_CLI_ARGS {
            return Err(format!("Too many CLI arguments (max {MAX_CLI_ARGS})."));
        }
        if item.len() > MAX_CLI_ARG_BYTES {
            return Err(format!(
                "CLI argument exceeds maximum length of {MAX_CLI_ARG_BYTES} bytes."
            ));
        }
        let s = item
            .into_string()
            .map_err(|_| "CLI arguments must be valid UTF-8.".to_owned())?;
        args.push(s);
    }
    Ok(args)
}

fn sanitize_terminal_text(raw: &str) -> String {
    let mut scan_end = raw.len().min(MAX_STDERR_SCAN_BYTES);
    while scan_end > 0 && !raw.is_char_boundary(scan_end) {
        scan_end -= 1;
    }
    let mut truncated = raw.len() > scan_end;
    let scrubbed = sn_lsp::scrub::scrub_and_strip_terminal_escapes(&raw[..scan_end]);
    let mut out = if scrubbed.len() > MAX_STDERR_SANITIZE_BYTES {
        truncated = true;
        let mut end = MAX_STDERR_SANITIZE_BYTES;
        while end > 0 && !scrubbed.is_char_boundary(end) {
            end -= 1;
        }
        scrubbed[..end].to_owned()
    } else {
        scrubbed
    };
    if truncated {
        out.push_str(" ... [truncated]");
    }
    out
}

fn parse_cli_args(args: &[String]) -> Result<LspCommand, String> {
    if args.len() > MAX_CLI_ARGS {
        return Err(format!("Too many CLI arguments (max {MAX_CLI_ARGS})."));
    }
    let mut profile_val = LspProfile::HostOsSlab;
    let mut depot_dir: Option<PathBuf> = None;
    let mut use_worker = cfg!(not(feature = "in-process-oracle"))
        || std::env::var("SRX_LSP_WORKER").ok().as_deref() == Some("1");
    let mut seen_profile = false;
    let mut seen_depot = false;
    let mut seen_worker = false;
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
            "--worker" => {
                if seen_worker {
                    return Err("Duplicate --worker flag.".to_owned());
                }
                seen_worker = true;
                use_worker = true;
            }
            "--profile" => {
                if seen_profile {
                    return Err("Duplicate --profile flag.".to_owned());
                }
                seen_profile = true;
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err("--profile requires 'host' or 'rp2350'.".to_owned());
                };
                profile_val = profile::parse_profile(val)?;
            }
            other if other.starts_with("--profile=") => {
                if seen_profile {
                    return Err("Duplicate --profile flag.".to_owned());
                }
                seen_profile = true;
                let Some(val) = other.strip_prefix("--profile=") else {
                    return Err("--profile= requires 'host' or 'rp2350'.".to_owned());
                };
                profile_val = profile::parse_profile(val)?;
            }
            "--depot" => {
                if seen_depot {
                    return Err("Duplicate --depot flag.".to_owned());
                }
                seen_depot = true;
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err("--depot requires a directory path.".to_owned());
                };
                depot_dir = Some(validate_depot_arg(val, "--depot")?);
            }
            other if other.starts_with("--depot=") => {
                if seen_depot {
                    return Err("Duplicate --depot flag.".to_owned());
                }
                seen_depot = true;
                let Some(val) = other.strip_prefix("--depot=") else {
                    return Err("--depot= requires a non-empty directory path.".to_owned());
                };
                depot_dir = Some(validate_depot_arg(val, "--depot=")?);
            }
            other => {
                return Err(format!("Unknown argument '{other}'."));
            }
        }
        i += 1;
    }
    Ok(LspCommand::Serve {
        profile: profile_val,
        depot_dir,
        use_worker,
    })
}

fn run() -> Result<u8, String> {
    let args = collect_cli_args(std::env::args_os().skip(1))?;
    match parse_cli_args(&args)? {
        LspCommand::Version => {
            println!("sn-lsp {}", env!("CARGO_PKG_VERSION"));
            Ok(0)
        }
        LspCommand::Help => {
            print_usage();
            Ok(0)
        }
        LspCommand::Serve {
            profile,
            depot_dir,
            use_worker,
        } => {
            let warn_rust = match validate_srx_sn_backend_env(
                std::env::var("SRX_SN_BACKEND"),
                cfg!(feature = "in-process-oracle"),
            ) {
                Ok(warn) => warn,
                Err((code, msg)) => {
                    eprintln!("ERROR: {}", sanitize_terminal_text(&msg));
                    return Ok(code);
                }
            };
            if warn_rust && !use_worker {
                eprintln!("warning: SRX_SN_BACKEND=rust is deprecated during ADR-0009 soak.");
            }
            let stdin = io::stdin();
            let stdout = io::stdout();
            let mut server = if use_worker {
                LspServer::with_worker(profile, depot_dir, WorkerClientConfig::default())
            } else {
                LspServer::with_depot(profile, depot_dir)
            };
            server.run_stdio(&mut stdin.lock(), &mut stdout.lock())
        }
    }
}

/// Worker thread stack matching `srx-sn`'s `MAX_TREE_DEPTH` (512) and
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
            eprintln!("ERROR: {}", sanitize_terminal_text(&err));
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
        let default_worker = cfg!(not(feature = "in-process-oracle"));
        assert_eq!(
            parse_cli_args(&args(&["--depot=--depot=dir"])),
            Ok(LspCommand::Serve {
                profile: LspProfile::HostOsSlab,
                depot_dir: Some(PathBuf::from("--depot=dir")),
                use_worker: default_worker,
            })
        );
        assert_eq!(
            parse_cli_args(&args(&["--profile=rp2350", "--depot", "/tmp/depot"])),
            Ok(LspCommand::Serve {
                profile: LspProfile::McuStaticVault,
                depot_dir: Some(PathBuf::from("/tmp/depot")),
                use_worker: default_worker,
            })
        );
        assert_eq!(
            parse_cli_args(&args(&["--worker", "--profile=host"])),
            Ok(LspCommand::Serve {
                profile: LspProfile::HostOsSlab,
                depot_dir: None,
                use_worker: true,
            })
        );
        assert!(parse_cli_args(&args(&["--worker", "--worker"])).is_err());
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

    #[test]
    fn rejects_duplicate_flags_control_depot_paths_and_sanitizes_stderr() {
        assert!(parse_cli_args(&args(&["--profile", "host", "--profile=rp2350"])).is_err());
        assert!(parse_cli_args(&args(&["--depot", "/a", "--depot=/b"])).is_err());
        assert!(parse_cli_args(&args(&["--depot", "/tmp/bad\0dir"])).is_err());
        assert!(parse_cli_args(&args(&["--depot=/tmp/\u{202E}dir"])).is_err());
        assert_eq!(
            sanitize_terminal_text("err\x1b[31m\x1b]0;t\x07\u{202E}\u{E0001}ok"),
            "errok"
        );
    }

    #[test]
    fn enforces_cli_bounds_whitespace_depot_secret_scrub_and_utf8_truncation() {
        let too_many: Vec<String> = (0..=MAX_CLI_ARGS).map(|i| format!("arg{i}")).collect();
        assert!(parse_cli_args(&too_many).is_err());
        assert!(parse_cli_args(&args(&["--depot", "   "])).is_err());
        let over_depot = "d".repeat(MAX_CLI_ARG_BYTES + 1);
        assert!(parse_cli_args(&args(&["--depot", &over_depot])).is_err());
        let too_many_os: Vec<std::ffi::OsString> = (0..=MAX_CLI_ARGS)
            .map(|i| std::ffi::OsString::from(format!("arg{i}")))
            .collect();
        assert!(collect_cli_args(too_many_os).is_err());
        assert!(collect_cli_args(vec![std::ffi::OsString::from(&over_depot)]).is_err());
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStringExt as _;
            assert!(
                collect_cli_args(vec![std::ffi::OsString::from_vec(vec![0xFF, 0xFE])]).is_err()
            );
        }
        for bad in [
            "CONIN$",
            "COM0",
            "dir/con .depot",
            "dir/out:ads",
            "dir/out.",
            "dir/sub /leaf",
            " /tmp/d ",
        ] {
            assert!(
                parse_cli_args(&args(&["--depot", bad])).is_err(),
                "expected --depot to reject {bad:?}"
            );
            assert!(
                parse_cli_args(&args(&[&format!("--depot={bad}")])).is_err(),
                "expected --depot= to reject {bad:?}"
            );
        }

        let clean = sanitize_terminal_text(
            "bad\x1b[31m\x1b]0;x\x07\u{009B}2J\rline\n\t\u{202E}SRX-PQC-SK1:secret123",
        );
        assert!(!clean.contains('\x1b'));
        assert!(!clean.contains('\r'));
        assert!(!clean.contains('\u{202E}'));
        assert!(!clean.contains('\u{009B}'));
        assert!(!clean.contains("secret123"));
        assert!(clean.contains('\n'));
        assert!(clean.contains('\t'));

        let long_utf8 = "é".repeat(MAX_STDERR_SANITIZE_BYTES);
        let trunc = sanitize_terminal_text(&long_utf8);
        assert!(trunc.ends_with(" ... [truncated]"));
        assert!(trunc.len() <= MAX_STDERR_SANITIZE_BYTES + " ... [truncated]".len());
    }

    #[test]
    fn sanitize_terminal_text_blocks_escape_split_secret_reassembly() {
        let raw = "SRX-PQC-\x1b[31mSK1:split_ansi SRX-PQC-\u{009B}31mSK1:split_c1 SRX-PQC-\x1b]0;title\x07SK1:split_osc SRX-PQC-\rSK1:split_cr";
        let clean = sanitize_terminal_text(raw);
        assert!(!clean.contains("split_ansi"));
        assert!(!clean.contains("split_c1"));
        assert!(!clean.contains("split_osc"));
        assert!(!clean.contains("split_cr"));
        assert!(!clean.contains("title"));
        assert!(!clean.contains('\x1b'));
        assert!(!clean.contains('\u{009B}'));
        assert!(!clean.contains('\r'));
        assert_eq!(
            clean,
            "[REDACTED:K-INV-12] [REDACTED:K-INV-12] [REDACTED:K-INV-12] [REDACTED:K-INV-12]"
        );
        for sample in [
            "\u{009B}SRX-PQC-SK1:csi_canary",
            "\x1b[AKIA1234567890ABCDEF",
            "\x1bSRX-PQC-SK1:esc_canary",
        ] {
            assert_eq!(
                sanitize_terminal_text(sample),
                "[REDACTED:K-INV-12]",
                "expected redaction for {sample:?}"
            );
        }
    }

    #[test]
    fn validate_srx_sn_backend_env_enforces_oracle_retired_and_scrubs_errors() {
        use std::env::VarError;
        assert_eq!(
            validate_srx_sn_backend_env(Err(VarError::NotPresent), false),
            Ok(false)
        );
        assert_eq!(
            validate_srx_sn_backend_env(Ok(String::new()), false),
            Ok(false)
        );
        assert_eq!(
            validate_srx_sn_backend_env(Ok("sn".to_owned()), false),
            Ok(false)
        );
        assert_eq!(
            validate_srx_sn_backend_env(Ok("rust".to_owned()), true),
            Ok(true)
        );
        let retired = validate_srx_sn_backend_env(Ok("rust".to_owned()), false);
        assert!(matches!(
            retired,
            Err((EXIT_ORACLE_RETIRED, ref msg)) if msg.contains(SRX_ERR_ORACLE_RETIRED)
        ));
        let bad =
            validate_srx_sn_backend_env(Ok("bad\x1b[31mSRX-PQC-SK1:env_canary".to_owned()), false);
        match bad {
            Err((2, msg)) => {
                assert!(msg.contains("[REDACTED:K-INV-12]"), "{msg}");
                assert!(!msg.contains("env_canary"), "{msg}");
                assert!(!msg.contains('\x1b'), "{msg}");
            }
            other => panic!("unexpected result: {other:?}"),
        }
        assert!(matches!(
            validate_srx_sn_backend_env(Err(VarError::NotUnicode("x".into())), false),
            Err((2, _))
        ));
    }

    #[test]
    fn validate_depot_arg_rejects_mixed_separator_reserved_and_ads_segments() {
        for bad in [
            r"dir\CON",
            r"dir\COM0",
            r"dir\out.\leaf",
            r"dir\sub \leaf",
            r"dir\out:ads",
        ] {
            assert!(
                validate_depot_arg(bad, "--depot").is_err(),
                "expected rejection for {bad:?}"
            );
        }
    }
}
