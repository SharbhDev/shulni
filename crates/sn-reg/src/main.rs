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
    println!("  verify-depot --dir <dir> [--strict-caps]");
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

fn run() -> Result<(), String> {
    let args: Vec<String> = env::args().skip(1).collect();
    let Some(cmd) = args.first().map(String::as_str) else {
        print_usage();
        return Err("Missing command.".to_owned());
    };
    match cmd {
        "--version" | "-V" => {
            println!("sn-reg {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        "--help" | "-h" | "help" => {
            print_usage();
            Ok(())
        }
        "publish" => {
            let mut reg: Option<PathBuf> = None;
            let mut manifest: Option<PathBuf> = None;
            let mut profile = TargetProfile::HostOsSlab;
            let mut i = 1usize;
            while i < args.len() {
                match args[i].as_str() {
                    "--registry" => {
                        i += 1;
                        reg = args.get(i).map(PathBuf::from);
                    }
                    "--profile" => {
                        i += 1;
                        let val = args
                            .get(i)
                            .ok_or("publish --profile requires 'host' or 'rp2350'.")?;
                        profile = parse_profile(val)?;
                    }
                    other if other.starts_with('-') => {
                        return Err(format!("Unknown publish flag '{other}'."));
                    }
                    p => manifest = Some(PathBuf::from(p)),
                }
                i += 1;
            }
            let reg = reg.ok_or("publish requires --registry <dir>.")?;
            let manifest = manifest.ok_or("publish requires a path to sn.toml.")?;
            let entry = RegistryStore::open(reg).publish(&manifest, profile)?;
            println!(
                "published {}@{} sha256={} modules={} mcu_ready={}",
                entry.name, entry.version, entry.sha256, entry.module_count, entry.mcu_ready
            );
            Ok(())
        }
        "fetch" => {
            let mut reg: Option<PathBuf> = None;
            let mut out_dir: Option<PathBuf> = None;
            let mut allow_yanked = false;
            let mut positional = Vec::new();
            let mut i = 1usize;
            while i < args.len() {
                match args[i].as_str() {
                    "--registry" => {
                        i += 1;
                        reg = args.get(i).map(PathBuf::from);
                    }
                    "--out" => {
                        i += 1;
                        out_dir = args.get(i).map(PathBuf::from);
                    }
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
            let summary = RegistryStore::open(reg).fetch(
                &positional[0],
                &positional[1],
                &out_dir,
                allow_yanked,
            )?;
            println!(
                "fetched {}@{} sha256={} files={}",
                summary.name, summary.version, summary.bundle_sha256, summary.file_count
            );
            Ok(())
        }
        "list" => {
            let mut reg: Option<PathBuf> = None;
            let mut i = 1usize;
            while i < args.len() {
                if args[i] == "--registry" {
                    i += 1;
                    reg = args.get(i).map(PathBuf::from);
                } else {
                    return Err(format!("Unknown list argument '{}'.", args[i]));
                }
                i += 1;
            }
            let reg = reg.ok_or("list requires --registry <dir>.")?;
            for e in RegistryStore::open(reg).list()? {
                println!(
                    "{}@{} sha256={} mcu_ready={} yanked={}",
                    e.name, e.version, e.sha256, e.mcu_ready, e.yanked
                );
            }
            Ok(())
        }
        "audit" => {
            let mut reg: Option<PathBuf> = None;
            let mut i = 1usize;
            while i < args.len() {
                if args[i] == "--registry" {
                    i += 1;
                    reg = args.get(i).map(PathBuf::from);
                } else {
                    return Err(format!("Unknown audit argument '{}'.", args[i]));
                }
                i += 1;
            }
            let reg = reg.ok_or("audit requires --registry <dir>.")?;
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
        "yank" => {
            let mut reg: Option<PathBuf> = None;
            let mut positional = Vec::new();
            let mut i = 1usize;
            while i < args.len() {
                match args[i].as_str() {
                    "--registry" => {
                        i += 1;
                        reg = args.get(i).map(PathBuf::from);
                    }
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
            RegistryStore::open(reg).yank(&positional[0], &positional[1])?;
            println!("yanked {}@{}", positional[0], positional[1]);
            Ok(())
        }
        "resolve" => {
            let mut reg: Option<PathBuf> = None;
            let mut out_dir: Option<PathBuf> = None;
            let mut allow_yanked = false;
            let mut positional = Vec::new();
            let mut i = 1usize;
            while i < args.len() {
                match args[i].as_str() {
                    "--registry" => {
                        i += 1;
                        reg = args.get(i).map(PathBuf::from);
                    }
                    "--out" => {
                        i += 1;
                        out_dir = args.get(i).map(PathBuf::from);
                    }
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
            let depot = resolver::resolve_closure(
                &RegistryStore::open(reg),
                &positional[0],
                &positional[1],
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
        "verify-depot" => {
            let mut dir: Option<PathBuf> = None;
            let mut strict_caps = false;
            let mut i = 1usize;
            while i < args.len() {
                if args[i] == "--dir" {
                    i += 1;
                    dir = args.get(i).map(PathBuf::from);
                } else if args[i] == "--strict-caps" {
                    strict_caps = true;
                } else {
                    return Err(format!("Unknown verify-depot argument '{}'.", args[i]));
                }
                i += 1;
            }
            let dir = dir.ok_or("verify-depot requires --dir <dir>.")?;
            let depot = resolver::verify_depot_with_strict_caps(&dir, strict_caps)?;
            println!(
                "OK: verified depot {}@{} ({} packages).",
                depot.root_name,
                depot.root_version,
                depot.packages.len()
            );
            Ok(())
        }
        other => {
            print_usage();
            Err(format!("Unknown command '{other}'."))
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
