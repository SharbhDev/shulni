//! `sn-bridge` CLI for inspecting, validating, and emitting `FoundationBridge` seams.

use sn_bridge::codegen;
use sn_bridge::pqc_mtu;
use sn_bridge::schema;
use std::path::PathBuf;
use std::process::ExitCode;

const MAX_CLI_ARGS: usize = 64;
const MAX_CLI_ARG_BYTES: usize = 4_096;
const MAX_STDERR_SANITIZE_BYTES: usize = 8 * 1024;
const MAX_STDERR_SCAN_BYTES: usize = MAX_STDERR_SANITIZE_BYTES * 8;

fn sanitize_terminal_text(raw: &str) -> String {
    let mut scan_end = raw.len().min(MAX_STDERR_SCAN_BYTES);
    while scan_end > 0 && !raw.is_char_boundary(scan_end) {
        scan_end -= 1;
    }
    let mut truncated = raw.len() > scan_end;
    let scrubbed = pqc_mtu::scrub_telemetry_record(&raw[..scan_end]);
    let mut out = String::with_capacity(scrubbed.len().min(MAX_STDERR_SANITIZE_BYTES));
    for ch in scrubbed.chars() {
        if ch == '\r'
            || schema::is_invisible_or_format(ch)
            || (ch.is_control() && !matches!(ch, '\n' | '\t'))
        {
            continue;
        }
        if out.len().saturating_add(ch.len_utf8()) > MAX_STDERR_SANITIZE_BYTES {
            truncated = true;
            break;
        }
        out.push(ch);
    }
    if truncated {
        out.push_str(" ... [truncated]");
    }
    out
}

fn print_usage() {
    println!("Usage: sn-bridge <list|list-ade|check|emit|verify-abi> [args]");
    println!("  list                                 Print canonical FoundationBridge seams");
    println!("  list-ade                             Print Sharbh ADE rollback switches");
    println!("  check                                Validate all seams against granularity rules");
    println!("  emit --seam <name|all> --out-dir <d> Emit .sn, abi/<seam>.h, and *_host.rs");
    println!(
        "  verify-abi                           Print pinned SRX_ABI_VERSION and struct sizes"
    );
}

#[derive(Debug, PartialEq, Eq)]
enum BridgeCommand {
    Version,
    Help,
    List,
    ListAde,
    Check,
    VerifyAbi,
    Emit { seam_sel: String, out_dir: PathBuf },
}

fn set_seam_arg(seam_sel: &mut Option<String>, val: &str) -> Result<(), String> {
    if seam_sel.is_some() {
        return Err("Duplicate --seam argument.".to_owned());
    }
    if val.len() > MAX_CLI_ARG_BYTES {
        return Err(format!(
            "--seam exceeds maximum length of {MAX_CLI_ARG_BYTES} bytes."
        ));
    }
    if val.trim().is_empty()
        || val.starts_with('-')
        || val.chars().any(char::is_whitespace)
        || schema::has_control_or_invisible(val)
    {
        return Err("--seam requires a valid non-empty seam name.".to_owned());
    }
    *seam_sel = Some(val.to_owned());
    Ok(())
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

fn set_out_dir_arg(out_dir: &mut Option<PathBuf>, val: &str) -> Result<(), String> {
    if out_dir.is_some() {
        return Err("Duplicate --out-dir argument.".to_owned());
    }
    if val.len() > MAX_CLI_ARG_BYTES {
        return Err(format!(
            "--out-dir exceeds maximum length of {MAX_CLI_ARG_BYTES} bytes."
        ));
    }
    if val.trim().is_empty()
        || val.trim() != val
        || val.starts_with('-')
        || schema::has_control_or_invisible(val)
    {
        return Err("--out-dir requires a valid non-empty directory path.".to_owned());
    }
    if val.contains('/') && val.contains('\\') {
        return Err("--out-dir must not mix '/' and '\\' path separators.".to_owned());
    }
    let path = PathBuf::from(val);
    for comp in path.components() {
        if let std::path::Component::Normal(os) = comp {
            let Some(seg) = os.to_str() else {
                return Err("--out-dir contains a non-UTF-8 path segment.".to_owned());
            };
            if seg.split(['/', '\\']).any(|sub| {
                sub.contains(':')
                    || sub.ends_with('.')
                    || sub.ends_with(' ')
                    || is_windows_reserved_device_name(sub)
            }) {
                return Err(
                    "--out-dir contains an unsafe Windows device name, ADS colon, or trailing dot/space."
                        .to_owned(),
                );
            }
        }
    }
    *out_dir = Some(path);
    Ok(())
}

fn parse_cli_args(args: &[String]) -> Result<BridgeCommand, String> {
    if args.len() > MAX_CLI_ARGS {
        return Err(format!("Too many CLI arguments (max {MAX_CLI_ARGS})."));
    }
    let Some(cmd) = args.first().map(String::as_str) else {
        return Err("Missing subcommand.".to_owned());
    };
    let rest = &args[1..];
    match cmd {
        "--version" | "-V" => {
            if !rest.is_empty() {
                return Err(format!("Unexpected arguments after '{cmd}'."));
            }
            Ok(BridgeCommand::Version)
        }
        "--help" | "-h" | "help" => {
            if !rest.is_empty() {
                return Err(format!("Unexpected arguments after '{cmd}'."));
            }
            Ok(BridgeCommand::Help)
        }
        "list" => {
            if !rest.is_empty() {
                return Err(format!("Unknown list argument '{}'.", rest[0]));
            }
            Ok(BridgeCommand::List)
        }
        "list-ade" => {
            if !rest.is_empty() {
                return Err(format!("Unknown list-ade argument '{}'.", rest[0]));
            }
            Ok(BridgeCommand::ListAde)
        }
        "check" => {
            if !rest.is_empty() {
                return Err(format!("Unknown check argument '{}'.", rest[0]));
            }
            Ok(BridgeCommand::Check)
        }
        "verify-abi" => {
            if !rest.is_empty() {
                return Err(format!("Unknown verify-abi argument '{}'.", rest[0]));
            }
            Ok(BridgeCommand::VerifyAbi)
        }
        "emit" => {
            let mut seam_sel: Option<String> = None;
            let mut out_dir: Option<PathBuf> = None;
            let mut i = 0usize;
            while i < rest.len() {
                match rest[i].as_str() {
                    "--seam" => {
                        i += 1;
                        let Some(v) = rest.get(i) else {
                            return Err("Missing value for --seam.".to_owned());
                        };
                        set_seam_arg(&mut seam_sel, v)?;
                    }
                    "--out-dir" => {
                        i += 1;
                        let Some(v) = rest.get(i) else {
                            return Err("Missing value for --out-dir.".to_owned());
                        };
                        set_out_dir_arg(&mut out_dir, v)?;
                    }
                    other => {
                        if let Some(v) = other.strip_prefix("--seam=") {
                            set_seam_arg(&mut seam_sel, v)?;
                        } else if let Some(v) = other.strip_prefix("--out-dir=") {
                            set_out_dir_arg(&mut out_dir, v)?;
                        } else {
                            return Err(format!("Unknown emit argument '{other}'."));
                        }
                    }
                }
                i += 1;
            }
            let Some(out_dir) = out_dir else {
                return Err("emit requires --out-dir <dir>.".to_owned());
            };
            Ok(BridgeCommand::Emit {
                seam_sel: seam_sel.unwrap_or_else(|| "all".to_owned()),
                out_dir,
            })
        }
        other => Err(format!("Unknown subcommand '{other}'.")),
    }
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

fn run() -> Result<(), String> {
    let args = collect_cli_args(std::env::args_os().skip(1))?;
    if args.is_empty() {
        print_usage();
        return Err("Missing subcommand.".to_owned());
    }
    match parse_cli_args(&args)? {
        BridgeCommand::Version => {
            println!("sn-bridge {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        BridgeCommand::Help => {
            print_usage();
            Ok(())
        }
        BridgeCommand::List => {
            for s in schema::canonical_seams() {
                println!(
                    "{}\t{}\t{}\t{}",
                    s.seam_name,
                    s.kind.env_key(),
                    s.handle_type,
                    s.ops.len()
                );
            }
            Ok(())
        }
        BridgeCommand::ListAde => {
            for c in schema::AdeCrate::ALL {
                println!(
                    "{}\t{}\t{}\t{}",
                    c.slug(),
                    c.crate_label(),
                    c.track().label(),
                    c.env_key()
                );
            }
            Ok(())
        }
        BridgeCommand::Check => {
            let seams = schema::canonical_seams();
            let mut all_errs = Vec::new();
            for s in &seams {
                if let Err(errs) = schema::validate_seam_spec(s) {
                    all_errs.extend(errs);
                }
            }
            if !all_errs.is_empty() {
                return Err(all_errs.join("\n"));
            }
            println!(
                "OK: {} FoundationBridge seams validated (SRX_ABI_VERSION={}).",
                seams.len(),
                schema::SRX_ABI_VERSION
            );
            Ok(())
        }
        BridgeCommand::VerifyAbi => {
            println!("SRX_ABI_VERSION={}", schema::SRX_ABI_VERSION);
            for s in schema::canonical_seams() {
                for st in &s.structs {
                    let layout = st.layout();
                    println!(
                        "{}::{} size={} align={}",
                        s.seam_name, st.name, layout.size, layout.align
                    );
                }
            }
            Ok(())
        }
        BridgeCommand::Emit { seam_sel, out_dir } => {
            let seams = schema::canonical_seams();
            let mut emitted_count = 0usize;
            for s in &seams {
                if seam_sel != "all" && s.seam_name != seam_sel {
                    continue;
                }
                let emitted = codegen::emit_seam(s).map_err(|e| e.join("\n"))?;
                codegen::write_emitted_seam(&emitted, &out_dir)?;
                emitted_count += 1;
            }
            if emitted_count == 0 {
                return Err(format!("Unknown seam '{seam_sel}'."));
            }
            println!(
                "OK: emitted {emitted_count} FoundationBridge seam(s) into '{}'.",
                sanitize_terminal_text(&out_dir.display().to_string())
            );
            Ok(())
        }
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(msg) => {
            eprintln!("ERROR: {}", sanitize_terminal_text(&msg));
            ExitCode::FAILURE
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
    fn zero_arg_subcommands_reject_trailing_arguments() {
        assert_eq!(parse_cli_args(&args(&["list"])), Ok(BridgeCommand::List));
        assert_eq!(parse_cli_args(&args(&["check"])), Ok(BridgeCommand::Check));
        assert_eq!(
            parse_cli_args(&args(&["verify-abi"])),
            Ok(BridgeCommand::VerifyAbi)
        );
        assert!(parse_cli_args(&args(&["list", "--extra"])).is_err());
        assert!(parse_cli_args(&args(&["check", "extra"])).is_err());
        assert!(parse_cli_args(&args(&["verify-abi", "--bogus"])).is_err());
        assert!(parse_cli_args(&args(&["--version", "extra"])).is_err());
        assert!(parse_cli_args(&args(&["--help", "extra"])).is_err());
    }

    #[test]
    fn emit_rejects_empty_and_duplicate_flags() {
        assert!(parse_cli_args(&args(&["emit", "--seam", "", "--out-dir", "/tmp/out"])).is_err());
        assert!(parse_cli_args(&args(&["emit", "--out-dir", ""])).is_err());
        assert!(
            parse_cli_args(&args(&[
                "emit",
                "--out-dir",
                "/tmp/a",
                "--out-dir",
                "/tmp/b",
            ]))
            .is_err()
        );
        assert!(
            parse_cli_args(&args(&[
                "emit",
                "--seam",
                "a",
                "--seam",
                "b",
                "--out-dir",
                "/tmp/out",
            ]))
            .is_err()
        );
        assert_eq!(
            parse_cli_args(&args(&["emit", "--seam", "all", "--out-dir", "/tmp/out"])),
            Ok(BridgeCommand::Emit {
                seam_sel: "all".to_owned(),
                out_dir: PathBuf::from("/tmp/out"),
            })
        );
    }

    #[test]
    fn emit_supports_equals_form_and_rejects_flag_or_control_values() {
        assert_eq!(
            parse_cli_args(&args(&["emit", "--seam=all", "--out-dir=/tmp/out"])),
            Ok(BridgeCommand::Emit {
                seam_sel: "all".to_owned(),
                out_dir: PathBuf::from("/tmp/out"),
            })
        );
        assert!(parse_cli_args(&args(&["emit", "--seam", "--out-dir", "/tmp/out"])).is_err());
        assert!(
            parse_cli_args(&args(&["emit", "--seam=bad\nname", "--out-dir=/tmp/out"])).is_err()
        );
        assert!(parse_cli_args(&args(&["emit", "--out-dir=/tmp/\0out"])).is_err());
        assert!(parse_cli_args(&args(&["emit", "--out-dir", "--seam", "all"])).is_err());
        assert!(parse_cli_args(&args(&["emit", "--out-dir", "   "])).is_err());
        assert!(parse_cli_args(&args(&["emit", "--out-dir", " /tmp/out"])).is_err());
        assert!(parse_cli_args(&args(&["emit", "--out-dir", "/tmp/out "])).is_err());
        assert!(
            parse_cli_args(&args(&["emit", "--seam", "   ", "--out-dir", "/tmp/out"])).is_err()
        );
        assert!(
            parse_cli_args(&args(&["emit", "--seam", "a b", "--out-dir", "/tmp/out"])).is_err()
        );
        assert!(
            parse_cli_args(&args(&["emit", "--seam=all\u{200B}", "--out-dir=/tmp/out"])).is_err()
        );
        assert!(parse_cli_args(&args(&["emit", "--out-dir=/tmp/out\u{202E}txt"])).is_err());
        assert!(parse_cli_args(&args(&["emit", "--out-dir=/tmp/out\u{3164}"])).is_err());
    }

    #[test]
    fn parse_cli_args_enforces_arg_count_and_byte_caps() {
        let too_many: Vec<String> = (0..=MAX_CLI_ARGS).map(|i| format!("arg{i}")).collect();
        assert!(parse_cli_args(&too_many).is_err());

        let exact_seam = "a".repeat(MAX_CLI_ARG_BYTES);
        let over_seam = "a".repeat(MAX_CLI_ARG_BYTES + 1);
        assert_eq!(
            parse_cli_args(&args(&[
                "emit",
                "--seam",
                &exact_seam,
                "--out-dir",
                "/tmp/o"
            ])),
            Ok(BridgeCommand::Emit {
                seam_sel: exact_seam,
                out_dir: PathBuf::from("/tmp/o"),
            })
        );
        assert!(
            parse_cli_args(&args(&[
                "emit",
                "--seam",
                &over_seam,
                "--out-dir",
                "/tmp/o"
            ]))
            .is_err()
        );

        let exact_dir = format!("/{}", "d".repeat(MAX_CLI_ARG_BYTES - 1));
        let over_dir = format!("/{}", "d".repeat(MAX_CLI_ARG_BYTES));
        assert_eq!(
            parse_cli_args(&args(&["emit", "--out-dir", &exact_dir])),
            Ok(BridgeCommand::Emit {
                seam_sel: "all".to_owned(),
                out_dir: PathBuf::from(&exact_dir),
            })
        );
        assert!(parse_cli_args(&args(&["emit", "--out-dir", &over_dir])).is_err());
        assert!(
            collect_cli_args(vec![std::ffi::OsString::from(
                "a".repeat(MAX_CLI_ARG_BYTES + 1)
            )])
            .is_err()
        );
        for bad in [
            "CONIN$",
            "COM0",
            "dir/con .out",
            "dir/out:ads",
            "dir/out.",
            "dir/sub /leaf",
            r"dir\CON",
            r"dir\out.\leaf",
            r"dir\sub \leaf",
            r"dir\out:ads",
            r"dir/sub\out",
        ] {
            assert!(
                parse_cli_args(&args(&["emit", "--out-dir", bad])).is_err(),
                "expected --out-dir to reject {bad:?}"
            );
        }
    }

    #[test]
    fn sanitize_terminal_text_strips_escapes_cr_bidi_redacts_secrets_and_truncates_utf8() {
        let raw = "a\x1b[31mred\x1b[0m\t\x1b]52;c;abcd\x07\u{009B}2J\rline\n\u{202E}SRX-PQC-SK1:secret123 ghp_deadbeef";
        let clean = sanitize_terminal_text(raw);
        assert!(!clean.contains('\x1b'));
        assert!(!clean.contains('\r'));
        assert!(!clean.contains('\u{202E}'));
        assert!(!clean.contains('\u{009B}'));
        assert!(!clean.contains("secret123"));
        assert!(!clean.contains("deadbeef"));
        assert!(clean.contains('\t'));
        assert!(clean.contains('\n'));
        assert!(clean.contains("[REDACTED:K-INV-12]"));

        let long_utf8 = "é".repeat(MAX_STDERR_SANITIZE_BYTES);
        let trunc = sanitize_terminal_text(&long_utf8);
        assert!(trunc.ends_with(" ... [truncated]"));
        assert!(trunc.len() <= MAX_STDERR_SANITIZE_BYTES + " ... [truncated]".len());
    }

    #[test]
    fn sanitize_terminal_text_blocks_cr_split_and_bearer_secrets() {
        let clean = sanitize_terminal_text(
            "SRX-PQC-\rSK1:cr_cli_secret Bea\x1b[31mrer tok_cli_bearer Bearer  multi_cli_tok Bearer\ttab_cli_tok",
        );
        assert!(clean.contains("[REDACTED:K-INV-12]"));
        assert!(!clean.contains("cr_cli_secret"));
        assert!(!clean.contains("tok_cli_bearer"));
        assert!(!clean.contains("multi_cli_tok"));
        assert!(!clean.contains("tab_cli_tok"));
        assert!(!clean.contains('\r'));
        assert!(!clean.contains('\x1b'));

        for sample in [
            "\u{009B}SRX-PQC-SK1:csi_canary",
            "\x1b[AKIA1234567890ABCDEF",
            "\x1bSRX-PQC-SK1:esc_canary",
            "gh\x1bp_bare_esc_cli",
            "gh\x1b[p_bare_csi_cli",
            "ghp_abc\u{009B}31;1mdef_c1_cli",
        ] {
            assert_eq!(
                sanitize_terminal_text(sample),
                "[REDACTED:K-INV-12]",
                "expected redaction for {sample:?}"
            );
        }
    }
}
