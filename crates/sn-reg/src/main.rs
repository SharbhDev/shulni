//! `sn-reg` CLI for publishing, auditing, fetching, listing, and yanking `.sn` packages.

use sn_reg::{RegistryStore, resolver};
use srx_sn::ir::TargetProfile;
use std::env;
use std::path::PathBuf;
use std::process::ExitCode;

fn print_usage() {
    println!("Usage: sn-reg <command> [args]");
    println!("  publish --registry <dir> <sn.toml> [--profile host|rp2350]");
    println!("  fetch --registry <dir> <name> <version> --out <dir> [--allow-yanked]");
    println!("  resolve --registry <dir> <name> <version> --out <dir> [--allow-yanked]");
    println!("  verify-depot --dir <dir>");
    println!("  list --registry <dir>");
    println!("  audit --registry <dir>");
    println!("  yank --registry <dir> <name> <version>");
    println!("  --version | --help");
}

fn parse_profile(raw: &str) -> Result<TargetProfile, String> {
    match raw {
        "host" | "HostOsSlab" => Ok(TargetProfile::HostOsSlab),
        "rp2350" | "mcu" | "McuStaticVault" => Ok(TargetProfile::McuStaticVault),
        other => Err(format!(
            "Unknown profile '{other}'. Expected 'host' or 'rp2350'."
        )),
    }
}

fn take_non_empty_path(
    args: &[String],
    idx: &mut usize,
    flag: &str,
    slot: &mut Option<PathBuf>,
) -> Result<(), String> {
    if slot.is_some() {
        return Err(format!("Duplicate {flag} flag."));
    }
    *idx += 1;
    let val = args
        .get(*idx)
        .ok_or_else(|| format!("Missing value for {flag}."))?;
    if val.is_empty() {
        return Err(format!("{flag} requires a non-empty path."));
    }
    *slot = Some(PathBuf::from(val));
    Ok(())
}

#[derive(Debug, PartialEq, Eq)]
enum RegCommand {
    Version,
    Help,
    Publish {
        reg: PathBuf,
        manifest: PathBuf,
        profile: TargetProfile,
    },
    Fetch {
        reg: PathBuf,
        name: String,
        version: String,
        out_dir: PathBuf,
        allow_yanked: bool,
    },
    List {
        reg: PathBuf,
    },
    Audit {
        reg: PathBuf,
    },
    Yank {
        reg: PathBuf,
        name: String,
        version: String,
    },
    Resolve {
        reg: PathBuf,
        name: String,
        version: String,
        out_dir: PathBuf,
        allow_yanked: bool,
    },
    VerifyDepot {
        dir: PathBuf,
    },
}

fn parse_cli_args(args: &[String]) -> Result<RegCommand, String> {
    let Some(cmd) = args.first().map(String::as_str) else {
        return Err("Missing command.".to_owned());
    };
    match cmd {
        "--version" | "-V" => {
            if args.len() != 1 {
                return Err(format!("Unexpected arguments after '{cmd}'."));
            }
            Ok(RegCommand::Version)
        }
        "--help" | "-h" | "help" => {
            if args.len() != 1 {
                return Err(format!("Unexpected arguments after '{cmd}'."));
            }
            Ok(RegCommand::Help)
        }
        "publish" => {
            let mut reg: Option<PathBuf> = None;
            let mut manifest: Option<PathBuf> = None;
            let mut profile = TargetProfile::HostOsSlab;
            let mut profile_set = false;
            let mut i = 1usize;
            while i < args.len() {
                match args[i].as_str() {
                    "--registry" => take_non_empty_path(args, &mut i, "--registry", &mut reg)?,
                    "--profile" => {
                        if profile_set {
                            return Err("Duplicate --profile flag.".to_owned());
                        }
                        i += 1;
                        let val = args
                            .get(i)
                            .ok_or("publish --profile requires 'host' or 'rp2350'.")?;
                        profile = parse_profile(val)?;
                        profile_set = true;
                    }
                    other if other.starts_with('-') => {
                        return Err(format!("Unknown publish flag '{other}'."));
                    }
                    "" => {
                        return Err("publish requires a non-empty path to sn.toml.".to_owned());
                    }
                    p => {
                        if manifest.is_some() {
                            return Err(format!("Unexpected extra publish argument '{p}'."));
                        }
                        manifest = Some(PathBuf::from(p));
                    }
                }
                i += 1;
            }
            let reg = reg.ok_or("publish requires --registry <dir>.")?;
            let manifest = manifest.ok_or("publish requires a path to sn.toml.")?;
            Ok(RegCommand::Publish {
                reg,
                manifest,
                profile,
            })
        }
        "fetch" => {
            let mut reg: Option<PathBuf> = None;
            let mut out_dir: Option<PathBuf> = None;
            let mut allow_yanked = false;
            let mut positional = Vec::new();
            let mut i = 1usize;
            while i < args.len() {
                match args[i].as_str() {
                    "--registry" => take_non_empty_path(args, &mut i, "--registry", &mut reg)?,
                    "--out" => take_non_empty_path(args, &mut i, "--out", &mut out_dir)?,
                    "--allow-yanked" => allow_yanked = true,
                    other if other.starts_with('-') => {
                        return Err(format!("Unknown fetch flag '{other}'."));
                    }
                    p => positional.push(p.to_owned()),
                }
                i += 1;
            }
            let reg = reg.ok_or("fetch requires --registry <dir>.")?;
            let out_dir = out_dir.ok_or("fetch requires --out <dir>.")?;
            if positional.len() != 2 {
                return Err("fetch requires <name> <version>.".to_owned());
            }
            Ok(RegCommand::Fetch {
                reg,
                name: positional[0].clone(),
                version: positional[1].clone(),
                out_dir,
                allow_yanked,
            })
        }
        "list" => {
            let mut reg: Option<PathBuf> = None;
            let mut i = 1usize;
            while i < args.len() {
                if args[i] == "--registry" {
                    take_non_empty_path(args, &mut i, "--registry", &mut reg)?;
                } else {
                    return Err(format!("Unknown list argument '{}'.", args[i]));
                }
                i += 1;
            }
            let reg = reg.ok_or("list requires --registry <dir>.")?;
            Ok(RegCommand::List { reg })
        }
        "audit" => {
            let mut reg: Option<PathBuf> = None;
            let mut i = 1usize;
            while i < args.len() {
                if args[i] == "--registry" {
                    take_non_empty_path(args, &mut i, "--registry", &mut reg)?;
                } else {
                    return Err(format!("Unknown audit argument '{}'.", args[i]));
                }
                i += 1;
            }
            let reg = reg.ok_or("audit requires --registry <dir>.")?;
            Ok(RegCommand::Audit { reg })
        }
        "yank" => {
            let mut reg: Option<PathBuf> = None;
            let mut positional = Vec::new();
            let mut i = 1usize;
            while i < args.len() {
                match args[i].as_str() {
                    "--registry" => take_non_empty_path(args, &mut i, "--registry", &mut reg)?,
                    other if other.starts_with('-') => {
                        return Err(format!("Unknown yank flag '{other}'."));
                    }
                    p => positional.push(p.to_owned()),
                }
                i += 1;
            }
            let reg = reg.ok_or("yank requires --registry <dir>.")?;
            if positional.len() != 2 {
                return Err("yank requires <name> <version>.".to_owned());
            }
            Ok(RegCommand::Yank {
                reg,
                name: positional[0].clone(),
                version: positional[1].clone(),
            })
        }
        "resolve" => {
            let mut reg: Option<PathBuf> = None;
            let mut out_dir: Option<PathBuf> = None;
            let mut allow_yanked = false;
            let mut positional = Vec::new();
            let mut i = 1usize;
            while i < args.len() {
                match args[i].as_str() {
                    "--registry" => take_non_empty_path(args, &mut i, "--registry", &mut reg)?,
                    "--out" => take_non_empty_path(args, &mut i, "--out", &mut out_dir)?,
                    "--allow-yanked" => allow_yanked = true,
                    other if other.starts_with('-') => {
                        return Err(format!("Unknown resolve flag '{other}'."));
                    }
                    p => positional.push(p.to_owned()),
                }
                i += 1;
            }
            let reg = reg.ok_or("resolve requires --registry <dir>.")?;
            let out_dir = out_dir.ok_or("resolve requires --out <dir>.")?;
            if positional.len() != 2 {
                return Err("resolve requires <name> <version>.".to_owned());
            }
            Ok(RegCommand::Resolve {
                reg,
                name: positional[0].clone(),
                version: positional[1].clone(),
                out_dir,
                allow_yanked,
            })
        }
        "verify-depot" => {
            let mut dir: Option<PathBuf> = None;
            let mut i = 1usize;
            while i < args.len() {
                if args[i] == "--dir" {
                    take_non_empty_path(args, &mut i, "--dir", &mut dir)?;
                } else {
                    return Err(format!("Unknown verify-depot argument '{}'.", args[i]));
                }
                i += 1;
            }
            let dir = dir.ok_or("verify-depot requires --dir <dir>.")?;
            Ok(RegCommand::VerifyDepot { dir })
        }
        other => Err(format!("Unknown command '{other}'.")),
    }
}

fn run() -> Result<(), String> {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.is_empty() {
        print_usage();
        return Err("Missing command.".to_owned());
    }
    let parsed = match parse_cli_args(&args) {
        Ok(cmd) => cmd,
        Err(err) => {
            if err.starts_with("Unknown command ") {
                print_usage();
            }
            return Err(err);
        }
    };
    match parsed {
        RegCommand::Version => {
            println!("sn-reg {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        RegCommand::Help => {
            print_usage();
            Ok(())
        }
        RegCommand::Publish {
            reg,
            manifest,
            profile,
        } => {
            let entry = RegistryStore::open(reg).publish(&manifest, profile)?;
            println!(
                "published {}@{} sha256={} modules={} mcu_ready={}",
                entry.name, entry.version, entry.sha256, entry.module_count, entry.mcu_ready
            );
            Ok(())
        }
        RegCommand::Fetch {
            reg,
            name,
            version,
            out_dir,
            allow_yanked,
        } => {
            let summary =
                RegistryStore::open(reg).fetch(&name, &version, &out_dir, allow_yanked)?;
            println!(
                "fetched {}@{} sha256={} files={}",
                summary.name, summary.version, summary.bundle_sha256, summary.file_count
            );
            Ok(())
        }
        RegCommand::List { reg } => {
            for e in RegistryStore::open(reg).list()? {
                println!(
                    "{}@{} sha256={} mcu_ready={} yanked={}",
                    e.name, e.version, e.sha256, e.mcu_ready, e.yanked
                );
            }
            Ok(())
        }
        RegCommand::Audit { reg } => {
            let report = RegistryStore::open(reg).audit_all()?;
            if !report.failures.is_empty() {
                for f in &report.failures {
                    eprintln!("AUDIT FAIL: {f}");
                }
                return Err(format!(
                    "Audit failed: {}/{} verified.",
                    report.verified, report.total_entries
                ));
            }
            println!(
                "OK: audit verified {}/{} entries.",
                report.verified, report.total_entries
            );
            Ok(())
        }
        RegCommand::Yank { reg, name, version } => {
            RegistryStore::open(reg).yank(&name, &version)?;
            println!("yanked {name}@{version}");
            Ok(())
        }
        RegCommand::Resolve {
            reg,
            name,
            version,
            out_dir,
            allow_yanked,
        } => {
            let depot = resolver::resolve_closure(
                &RegistryStore::open(reg),
                &name,
                &version,
                &out_dir,
                allow_yanked,
            )?;
            println!(
                "resolved {}@{} packages={} depot={}",
                depot.root_name,
                depot.root_version,
                depot.packages.len(),
                out_dir.join("sn.depot.yaml").display()
            );
            Ok(())
        }
        RegCommand::VerifyDepot { dir } => {
            let depot = resolver::verify_depot(&dir)?;
            println!(
                "OK: verified depot {}@{} ({} packages).",
                depot.root_name,
                depot.root_version,
                depot.packages.len()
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
    fn publish_rejects_extra_manifest_and_empty_or_duplicate_flags() {
        assert!(
            parse_cli_args(&args(&[
                "publish",
                "--registry",
                "/tmp/reg",
                "a/sn.toml",
                "b/sn.toml",
            ]))
            .is_err()
        );
        assert!(parse_cli_args(&args(&["publish", "--registry", "", "a/sn.toml"])).is_err());
        assert!(parse_cli_args(&args(&["publish", "--registry", "/tmp/reg", ""])).is_err());
        assert!(
            parse_cli_args(&args(&[
                "publish",
                "--registry",
                "/tmp/r1",
                "--registry",
                "/tmp/r2",
                "a/sn.toml",
            ]))
            .is_err()
        );
        assert!(
            parse_cli_args(&args(&[
                "publish",
                "--registry",
                "/tmp/reg",
                "--profile",
                "host",
                "--profile",
                "rp2350",
                "a/sn.toml",
            ]))
            .is_err()
        );
        assert_eq!(
            parse_cli_args(&args(&[
                "publish",
                "--registry",
                "/tmp/reg",
                "a/sn.toml",
                "--profile",
                "rp2350",
            ])),
            Ok(RegCommand::Publish {
                reg: PathBuf::from("/tmp/reg"),
                manifest: PathBuf::from("a/sn.toml"),
                profile: TargetProfile::McuStaticVault,
            })
        );
    }

    #[test]
    fn path_flags_reject_missing_empty_and_duplicate_values() {
        assert!(parse_cli_args(&args(&["list", "--registry"])).is_err());
        assert!(parse_cli_args(&args(&["list", "--registry", ""])).is_err());
        assert!(parse_cli_args(&args(&["verify-depot", "--dir", ""])).is_err());
        assert!(
            parse_cli_args(&args(&[
                "fetch",
                "--registry",
                "/tmp/reg",
                "--out",
                "",
                "pkg",
                "0.1.0",
            ]))
            .is_err()
        );
        assert!(parse_cli_args(&args(&["--version", "extra"])).is_err());
        assert!(parse_cli_args(&args(&["--help", "extra"])).is_err());
    }
}
