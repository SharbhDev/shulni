//! `sn-bridge` CLI for inspecting, validating, and emitting `FoundationBridge` seams.

use sn_bridge::codegen;
use sn_bridge::schema;
use std::path::PathBuf;
use std::process::ExitCode;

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

fn set_out_dir_arg(out_dir: &mut Option<PathBuf>, val: &str) -> Result<(), String> {
    if out_dir.is_some() {
        return Err("Duplicate --out-dir argument.".to_owned());
    }
    if val.trim().is_empty() || val.starts_with('-') || schema::has_control_or_invisible(val) {
        return Err("--out-dir requires a valid non-empty directory path.".to_owned());
    }
    *out_dir = Some(PathBuf::from(val));
    Ok(())
}

fn parse_cli_args(args: &[String]) -> Result<BridgeCommand, String> {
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

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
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
                out_dir.display()
            );
            Ok(())
        }
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(msg) => {
            eprintln!("ERROR: {msg}");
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
}
