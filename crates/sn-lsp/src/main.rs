//! `sn-lsp` stdio binary entry point.

use sn_lsp::worker_client::WorkerClientConfig;
use sn_lsp::{LspProfile, LspServer, profile};
use std::io;
use std::path::PathBuf;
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

fn is_invisible_or_control(ch: char) -> bool {
    ch.is_control()
        || matches!(
            ch,
            '\u{00AD}'
                | '\u{034F}'
                | '\u{061C}'
                | '\u{115F}'..='\u{1160}'
                | '\u{17B4}'..='\u{17B5}'
                | '\u{180E}'
                | '\u{200B}'..='\u{200F}'
                | '\u{2028}'..='\u{202E}'
                | '\u{2060}'..='\u{206F}'
                | '\u{3164}'
                | '\u{FEFF}'
                | '\u{FFA0}'
                | '\u{FFF9}'..='\u{FFFB}'
                | '\u{E0000}'..='\u{E007F}'
        )
}

fn validate_depot_arg(val: &str, flag: &str) -> Result<PathBuf, String> {
    if val.len() > MAX_CLI_ARG_BYTES {
        return Err(format!(
            "{flag} exceeds maximum length of {MAX_CLI_ARG_BYTES} bytes."
        ));
    }
    if val.trim().is_empty() {
        return Err(format!("{flag} requires a non-empty directory path."));
    }
    if val.chars().any(is_invisible_or_control) {
        return Err(format!(
            "{flag} path must not contain control or invisible characters."
        ));
    }
    Ok(PathBuf::from(val))
}

fn sanitize_terminal_text(raw: &str) -> String {
    let mut scan_end = raw.len().min(MAX_STDERR_SCAN_BYTES);
    while scan_end > 0 && !raw.is_char_boundary(scan_end) {
        scan_end -= 1;
    }
    let mut truncated = raw.len() > scan_end;
    let scrubbed = sn_lsp::scrub::scrub_secret_text(&raw[..scan_end]);
    let mut out = String::with_capacity(scrubbed.len().min(MAX_STDERR_SANITIZE_BYTES));
    let mut chars = scrubbed.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\x1b' => match chars.peek().copied() {
                Some('[') => {
                    let _ = chars.next();
                    for next in chars.by_ref() {
                        if ('@'..='~').contains(&next) {
                            break;
                        }
                    }
                }
                Some(']' | 'P' | 'X' | '^' | '_') => {
                    let _ = chars.next();
                    while let Some(next) = chars.next() {
                        if next == '\x07' || next == '\u{009C}' {
                            break;
                        }
                        if next == '\x1b' && chars.peek() == Some(&'\\') {
                            let _ = chars.next();
                            break;
                        }
                    }
                }
                Some(_) => {
                    let _ = chars.next();
                }
                None => {}
            },
            '\u{009B}' => {
                for next in chars.by_ref() {
                    if ('@'..='~').contains(&next) {
                        break;
                    }
                }
            }
            '\u{0090}' | '\u{0098}' | '\u{009D}' | '\u{009E}' | '\u{009F}' => {
                while let Some(next) = chars.next() {
                    if next == '\x07' || next == '\u{009C}' {
                        break;
                    }
                    if next == '\x1b' && chars.peek() == Some(&'\\') {
                        let _ = chars.next();
                        break;
                    }
                }
            }
            _ if is_invisible_or_control(c) && !matches!(c, '\n' | '\t') => {}
            _ => {
                if out.len().saturating_add(c.len_utf8()) > MAX_STDERR_SANITIZE_BYTES {
                    truncated = true;
                    break;
                }
                out.push(c);
            }
        }
    }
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
    let mut use_worker = std::env::var("SRX_LSP_WORKER").ok().as_deref() == Some("1");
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
    let mut args: Vec<String> = Vec::new();
    for raw in std::env::args_os().skip(1) {
        if args.len() >= MAX_CLI_ARGS {
            return Err(format!("Too many CLI arguments (max {MAX_CLI_ARGS})."));
        }
        let s = raw
            .into_string()
            .map_err(|_| "CLI arguments must be valid UTF-8.".to_owned())?;
        args.push(s);
    }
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
        assert_eq!(
            parse_cli_args(&args(&["--depot=--depot=dir"])),
            Ok(LspCommand::Serve {
                profile: LspProfile::HostOsSlab,
                depot_dir: Some(PathBuf::from("--depot=dir")),
                use_worker: false,
            })
        );
        assert_eq!(
            parse_cli_args(&args(&["--profile=rp2350", "--depot", "/tmp/depot"])),
            Ok(LspCommand::Serve {
                profile: LspProfile::McuStaticVault,
                depot_dir: Some(PathBuf::from("/tmp/depot")),
                use_worker: false,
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
}
