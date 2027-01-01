//! `sn-reg` CLI for publishing, auditing, fetching, listing, and yanking `.sn` packages.

use sn_reg::{RegistryStore, TargetProfile, resolver};
use std::env;
use std::path::{Component, Path, PathBuf};
use std::process::ExitCode;

#[derive(Debug, PartialEq, Eq)]
enum RegCommand {
    Version,
    Help,
    Publish {
        registry: PathBuf,
        manifest: PathBuf,
        profile: TargetProfile,
    },
    Fetch {
        registry: PathBuf,
        name: String,
        version: String,
        out_dir: PathBuf,
        allow_yanked: bool,
    },
    Resolve {
        registry: PathBuf,
        name: String,
        version: String,
        out_dir: PathBuf,
        allow_yanked: bool,
    },
    VerifyDepot {
        dir: PathBuf,
        strict_caps: bool,
    },
    List {
        registry: PathBuf,
    },
    Audit {
        registry: PathBuf,
    },
    Yank {
        registry: PathBuf,
        name: String,
        version: String,
    },
}

fn print_usage() {
    println!("Usage: sn-reg <command> [args]");
    println!("  publish --registry <dir> <sn.toml> [--profile host|rp2350]");
    println!("  fetch --registry <dir> <name> <version> --out <dir> [--allow-yanked]");
    println!("  resolve --registry <dir> <name> <version> --out <dir> [--allow-yanked]");
    println!("  verify-depot --dir <dir> [--strict-caps|--legacy-permissive-caps]");
    println!("  list --registry <dir>");
    println!("  audit --registry <dir>");
    println!("  yank --registry <dir> <name> <version>");
    println!("  --version | --help");
}

/// Worker thread stack matching `srx_sn::frontend::MAX_TREE_DEPTH` (512) and
/// `crates/srx-sn/src/main.rs` so deep valid `.sn` ASTs do not overflow the default main stack.
const MAIN_STACK_BYTES: usize = 64 * 1024 * 1024;
const MAX_CLI_ARGS: usize = 64;
const MAX_CLI_ARG_BYTES: usize = 4_096;
const MAX_STDERR_SANITIZE_BYTES: usize = 8 * 1024;
const MAX_STDERR_SCAN_BYTES: usize = MAX_STDERR_SANITIZE_BYTES * 8;

fn parse_profile(raw: &str) -> Result<TargetProfile, String> {
    match raw {
        "host" | "HostOsSlab" => Ok(TargetProfile::HostOsSlab),
        "rp2350" | "mcu" | "McuStaticVault" | "McuRp2350" => Ok(TargetProfile::McuStaticVault),
        other => Err(format!(
            "Unknown profile '{other}'. Expected 'host' or 'rp2350'."
        )),
    }
}

fn sanitize_terminal_text(raw: &str) -> String {
    let mut scan_end = raw.len().min(MAX_STDERR_SCAN_BYTES);
    while scan_end > 0 && !raw.is_char_boundary(scan_end) {
        scan_end -= 1;
    }
    let mut truncated = raw.len() > scan_end;
    let scrubbed = sn_reg::scrub::scrub_and_strip_terminal_escapes(&raw[..scan_end]);
    let mut end = 0usize;
    for (idx, ch) in scrubbed.char_indices() {
        let next = idx + ch.len_utf8();
        if next > MAX_STDERR_SANITIZE_BYTES {
            truncated = true;
            break;
        }
        end = next;
    }
    let mut out = scrubbed[..end].to_owned();
    if truncated {
        out.push_str(" ... [truncated]");
    }
    out
}

fn validate_cli_arg(label: &str, value: &str) -> Result<(), String> {
    if value.trim().is_empty() {
        return Err(format!("{label} requires a non-empty value."));
    }
    if value.len() > MAX_CLI_ARG_BYTES {
        return Err(format!(
            "{label} exceeds maximum length of {MAX_CLI_ARG_BYTES} bytes."
        ));
    }
    if sn_reg::has_control_or_invisible(value) {
        return Err(format!(
            "Control or invisible character rejected in {label}."
        ));
    }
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

fn validate_cli_path(label: &str, value: &str) -> Result<PathBuf, String> {
    validate_cli_arg(label, value)?;
    if value != value.trim() || value.starts_with('-') {
        return Err(format!(
            "{label} must not start with '-' or have leading/trailing whitespace."
        ));
    }
    if value.contains('/') && value.contains('\\') {
        return Err(format!(
            "{label} must not mix '/' and '\\' path separators."
        ));
    }
    let path = Path::new(value);
    for comp in path.components() {
        if let Component::Normal(os) = comp {
            let Some(seg) = os.to_str() else {
                return Err(format!("{label} contains a non-UTF-8 path segment."));
            };
            if seg.split(['/', '\\']).any(|sub| {
                sub.contains(':')
                    || sub.ends_with('.')
                    || sub.ends_with(' ')
                    || is_windows_reserved_device_name(sub)
            }) {
                return Err(format!(
                    "{label} contains an unsafe Windows device name, ADS colon, or trailing dot/space."
                ));
            }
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

fn set_flag_value(
    slot: &mut Option<String>,
    cmd: &str,
    flag: &str,
    val: String,
) -> Result<(), String> {
    if slot.is_some() {
        return Err(format!("Duplicate {cmd} flag '{flag}'."));
    }
    validate_cli_arg(&format!("{cmd} {flag}"), &val)?;
    *slot = Some(val);
    Ok(())
}

fn set_bool_flag(slot: &mut bool, cmd: &str, flag: &str) -> Result<(), String> {
    if *slot {
        return Err(format!("Duplicate {cmd} flag '{flag}'."));
    }
    *slot = true;
    Ok(())
}

fn take_next_flag_value(
    args: &[String],
    idx: &mut usize,
    cmd: &str,
    flag: &str,
) -> Result<String, String> {
    *idx += 1;
    let Some(val) = args.get(*idx) else {
        return Err(format!("{cmd} {flag} requires a value."));
    };
    Ok(val.clone())
}

fn parse_two_positionals(
    cmd: &str,
    mut positional: Vec<String>,
) -> Result<(String, String), String> {
    if positional.len() != 2 {
        return Err(format!("{cmd} requires <name> <version>."));
    }
    let version = positional
        .pop()
        .ok_or_else(|| format!("{cmd} requires <version>."))?;
    let name = positional
        .pop()
        .ok_or_else(|| format!("{cmd} requires <name>."))?;
    validate_cli_arg(&format!("{cmd} <name>"), &name)?;
    validate_cli_arg(&format!("{cmd} <version>"), &version)?;
    if name != name.trim() {
        return Err(format!(
            "{cmd} <name> must not have leading or trailing whitespace."
        ));
    }
    if version != version.trim() {
        return Err(format!(
            "{cmd} <version> must not have leading or trailing whitespace."
        ));
    }
    Ok((name, version))
}

fn parse_cli_args(args: &[String]) -> Result<RegCommand, String> {
    if args.len() > MAX_CLI_ARGS {
        return Err(format!("Too many CLI arguments (max {MAX_CLI_ARGS})."));
    }
    let Some(cmd) = args.first().map(String::as_str) else {
        return Err("Missing command.".to_owned());
    };
    match cmd {
        "--version" | "-V" => {
            if args.len() != 1 {
                return Err(format!("Unexpected arguments alongside '{cmd}'."));
            }
            Ok(RegCommand::Version)
        }
        "--help" | "-h" | "help" => {
            if args.len() != 1 {
                return Err(format!("Unexpected arguments alongside '{cmd}'."));
            }
            Ok(RegCommand::Help)
        }
        "publish" => {
            let mut reg: Option<String> = None;
            let mut profile_raw: Option<String> = None;
            let mut positional = Vec::new();
            let mut i = 1usize;
            while i < args.len() {
                match args[i].as_str() {
                    "--registry" => {
                        let val = take_next_flag_value(args, &mut i, "publish", "--registry")?;
                        set_flag_value(&mut reg, "publish", "--registry", val)?;
                    }
                    other if other.starts_with("--registry=") => {
                        let val = other
                            .strip_prefix("--registry=")
                            .unwrap_or_default()
                            .to_owned();
                        set_flag_value(&mut reg, "publish", "--registry", val)?;
                    }
                    "--profile" => {
                        let val = take_next_flag_value(args, &mut i, "publish", "--profile")?;
                        set_flag_value(&mut profile_raw, "publish", "--profile", val)?;
                    }
                    other if other.starts_with("--profile=") => {
                        let val = other
                            .strip_prefix("--profile=")
                            .unwrap_or_default()
                            .to_owned();
                        set_flag_value(&mut profile_raw, "publish", "--profile", val)?;
                    }
                    other if other.starts_with('-') => {
                        return Err(format!("Unknown publish flag '{other}'."));
                    }
                    p => positional.push(p.to_owned()),
                }
                i += 1;
            }
            let registry = validate_cli_path(
                "publish --registry",
                &reg.ok_or("publish requires --registry <dir>.")?,
            )?;
            if positional.len() != 1 {
                return Err("publish requires a single non-empty path to sn.toml.".to_owned());
            }
            let manifest = validate_cli_path("publish <sn.toml>", &positional[0])?;
            let profile = match profile_raw.as_deref() {
                Some(raw) => parse_profile(raw)?,
                None => TargetProfile::HostOsSlab,
            };
            Ok(RegCommand::Publish {
                registry,
                manifest,
                profile,
            })
        }
        "fetch" | "resolve" => {
            let mut reg: Option<String> = None;
            let mut out_dir: Option<String> = None;
            let mut allow_yanked = false;
            let mut positional = Vec::new();
            let mut i = 1usize;
            while i < args.len() {
                match args[i].as_str() {
                    "--registry" => {
                        let val = take_next_flag_value(args, &mut i, cmd, "--registry")?;
                        set_flag_value(&mut reg, cmd, "--registry", val)?;
                    }
                    other if other.starts_with("--registry=") => {
                        let val = other
                            .strip_prefix("--registry=")
                            .unwrap_or_default()
                            .to_owned();
                        set_flag_value(&mut reg, cmd, "--registry", val)?;
                    }
                    "--out" => {
                        let val = take_next_flag_value(args, &mut i, cmd, "--out")?;
                        set_flag_value(&mut out_dir, cmd, "--out", val)?;
                    }
                    other if other.starts_with("--out=") => {
                        let val = other.strip_prefix("--out=").unwrap_or_default().to_owned();
                        set_flag_value(&mut out_dir, cmd, "--out", val)?;
                    }
                    "--allow-yanked" => set_bool_flag(&mut allow_yanked, cmd, "--allow-yanked")?,
                    other if other.starts_with('-') => {
                        return Err(format!("Unknown {cmd} flag '{other}'."));
                    }
                    p => positional.push(p.to_owned()),
                }
                i += 1;
            }
            let registry = validate_cli_path(
                &format!("{cmd} --registry"),
                &reg.ok_or_else(|| format!("{cmd} requires --registry <dir>."))?,
            )?;
            let out_dir = validate_cli_path(
                &format!("{cmd} --out"),
                &out_dir.ok_or_else(|| format!("{cmd} requires --out <dir>."))?,
            )?;
            let (name, version) = parse_two_positionals(cmd, positional)?;
            if cmd == "fetch" {
                Ok(RegCommand::Fetch {
                    registry,
                    name,
                    version,
                    out_dir,
                    allow_yanked,
                })
            } else {
                Ok(RegCommand::Resolve {
                    registry,
                    name,
                    version,
                    out_dir,
                    allow_yanked,
                })
            }
        }
        "list" | "audit" => {
            let mut reg: Option<String> = None;
            let mut i = 1usize;
            while i < args.len() {
                match args[i].as_str() {
                    "--registry" => {
                        let val = take_next_flag_value(args, &mut i, cmd, "--registry")?;
                        set_flag_value(&mut reg, cmd, "--registry", val)?;
                    }
                    other if other.starts_with("--registry=") => {
                        let val = other
                            .strip_prefix("--registry=")
                            .unwrap_or_default()
                            .to_owned();
                        set_flag_value(&mut reg, cmd, "--registry", val)?;
                    }
                    other => {
                        return Err(format!("Unknown {cmd} argument '{other}'."));
                    }
                }
                i += 1;
            }
            let registry = validate_cli_path(
                &format!("{cmd} --registry"),
                &reg.ok_or_else(|| format!("{cmd} requires --registry <dir>."))?,
            )?;
            if cmd == "list" {
                Ok(RegCommand::List { registry })
            } else {
                Ok(RegCommand::Audit { registry })
            }
        }
        "yank" => {
            let mut reg: Option<String> = None;
            let mut positional = Vec::new();
            let mut i = 1usize;
            while i < args.len() {
                match args[i].as_str() {
                    "--registry" => {
                        let val = take_next_flag_value(args, &mut i, "yank", "--registry")?;
                        set_flag_value(&mut reg, "yank", "--registry", val)?;
                    }
                    other if other.starts_with("--registry=") => {
                        let val = other
                            .strip_prefix("--registry=")
                            .unwrap_or_default()
                            .to_owned();
                        set_flag_value(&mut reg, "yank", "--registry", val)?;
                    }
                    other if other.starts_with('-') => {
                        return Err(format!("Unknown yank flag '{other}'."));
                    }
                    p => positional.push(p.to_owned()),
                }
                i += 1;
            }
            let registry = validate_cli_path(
                "yank --registry",
                &reg.ok_or("yank requires --registry <dir>.")?,
            )?;
            let (name, version) = parse_two_positionals("yank", positional)?;
            Ok(RegCommand::Yank {
                registry,
                name,
                version,
            })
        }
        "verify-depot" => {
            let mut dir: Option<String> = None;
            let mut strict_caps = true;
            let mut strict_flag_seen = false;
            let mut legacy_flag_seen = false;
            let mut i = 1usize;
            while i < args.len() {
                match args[i].as_str() {
                    "--dir" => {
                        let val = take_next_flag_value(args, &mut i, "verify-depot", "--dir")?;
                        set_flag_value(&mut dir, "verify-depot", "--dir", val)?;
                    }
                    other if other.starts_with("--dir=") => {
                        let val = other.strip_prefix("--dir=").unwrap_or_default().to_owned();
                        set_flag_value(&mut dir, "verify-depot", "--dir", val)?;
                    }
                    "--strict-caps" => {
                        set_bool_flag(&mut strict_flag_seen, "verify-depot", "--strict-caps")?;
                        if legacy_flag_seen {
                            return Err(
                                "Cannot combine verify-depot --strict-caps with --legacy-permissive-caps."
                                    .to_owned(),
                            );
                        }
                        strict_caps = true;
                    }
                    "--legacy-permissive-caps" => {
                        set_bool_flag(
                            &mut legacy_flag_seen,
                            "verify-depot",
                            "--legacy-permissive-caps",
                        )?;
                        if strict_flag_seen {
                            return Err(
                                "Cannot combine verify-depot --strict-caps with --legacy-permissive-caps."
                                    .to_owned(),
                            );
                        }
                        strict_caps = false;
                    }
                    other => {
                        return Err(format!("Unknown verify-depot argument '{other}'."));
                    }
                }
                i += 1;
            }
            let dir = validate_cli_path(
                "verify-depot --dir",
                &dir.ok_or("verify-depot requires --dir <dir>.")?,
            )?;
            Ok(RegCommand::VerifyDepot { dir, strict_caps })
        }
        other => Err(format!("Unknown command '{other}'.")),
    }
}

fn run() -> Result<(), String> {
    let args = collect_cli_args(env::args_os().skip(1))?;
    let parsed = match parse_cli_args(&args) {
        Ok(cmd) => cmd,
        Err(err) => {
            if args.is_empty() || err.starts_with("Unknown command") {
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
            registry,
            manifest,
            profile,
        } => {
            let entry = RegistryStore::open(registry).publish(&manifest, profile)?;
            println!(
                "published {}@{} sha256={} modules={} mcu_ready={}",
                entry.name, entry.version, entry.sha256, entry.module_count, entry.mcu_ready
            );
            Ok(())
        }
        RegCommand::Fetch {
            registry,
            name,
            version,
            out_dir,
            allow_yanked,
        } => {
            let summary =
                RegistryStore::open(registry).fetch(&name, &version, &out_dir, allow_yanked)?;
            println!(
                "fetched {}@{} sha256={} files={}",
                summary.name, summary.version, summary.bundle_sha256, summary.file_count
            );
            Ok(())
        }
        RegCommand::Resolve {
            registry,
            name,
            version,
            out_dir,
            allow_yanked,
        } => {
            let depot = resolver::resolve_closure(
                &RegistryStore::open(registry),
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
        RegCommand::VerifyDepot { dir, strict_caps } => {
            let depot = resolver::verify_depot_with_strict_caps(&dir, strict_caps)?;
            println!(
                "OK: verified depot {}@{} ({} packages).",
                depot.root_name,
                depot.root_version,
                depot.packages.len()
            );
            Ok(())
        }
        RegCommand::List { registry } => {
            for e in RegistryStore::open(registry).list()? {
                println!(
                    "{}@{} sha256={} mcu_ready={} yanked={}",
                    e.name, e.version, e.sha256, e.mcu_ready, e.yanked
                );
            }
            Ok(())
        }
        RegCommand::Audit { registry } => {
            let report = RegistryStore::open(registry).audit_all()?;
            if !report.failures.is_empty() {
                for f in &report.failures {
                    eprintln!("AUDIT FAIL: {}", sanitize_terminal_text(f));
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
        RegCommand::Yank {
            registry,
            name,
            version,
        } => {
            RegistryStore::open(registry).yank(&name, &version)?;
            println!("yanked {name}@{version}");
            Ok(())
        }
    }
}

fn main() -> ExitCode {
    let outcome = match std::thread::Builder::new()
        .name("sn-reg-main".to_owned())
        .stack_size(MAIN_STACK_BYTES)
        .spawn(run)
    {
        Ok(handle) => match handle.join() {
            Ok(res) => res,
            Err(_) => Err("sn-reg worker thread panicked.".to_owned()),
        },
        Err(_) => run(),
    };
    match outcome {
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
    fn parses_all_nine_commands_including_equals_syntax() {
        assert_eq!(
            parse_cli_args(&args(&["--version"])),
            Ok(RegCommand::Version)
        );
        assert_eq!(parse_cli_args(&args(&["--help"])), Ok(RegCommand::Help));
        assert_eq!(
            parse_cli_args(&args(&[
                "publish",
                "--registry=reg",
                "pkg/sn.toml",
                "--profile=rp2350",
            ])),
            Ok(RegCommand::Publish {
                registry: PathBuf::from("reg"),
                manifest: PathBuf::from("pkg/sn.toml"),
                profile: TargetProfile::McuStaticVault,
            })
        );
        assert_eq!(
            parse_cli_args(&args(&[
                "fetch",
                "--registry",
                "reg",
                "demo",
                "1.0.0",
                "--out=out",
                "--allow-yanked",
            ])),
            Ok(RegCommand::Fetch {
                registry: PathBuf::from("reg"),
                name: "demo".to_owned(),
                version: "1.0.0".to_owned(),
                out_dir: PathBuf::from("out"),
                allow_yanked: true,
            })
        );
        assert_eq!(
            parse_cli_args(&args(&[
                "resolve",
                "--registry=reg",
                "demo",
                "1.0.0",
                "--out",
                "out",
            ])),
            Ok(RegCommand::Resolve {
                registry: PathBuf::from("reg"),
                name: "demo".to_owned(),
                version: "1.0.0".to_owned(),
                out_dir: PathBuf::from("out"),
                allow_yanked: false,
            })
        );
        assert_eq!(
            parse_cli_args(&args(&["verify-depot", "--dir=depot"])),
            Ok(RegCommand::VerifyDepot {
                dir: PathBuf::from("depot"),
                strict_caps: true,
            })
        );
        assert_eq!(
            parse_cli_args(&args(&["verify-depot", "--dir=depot", "--strict-caps"])),
            Ok(RegCommand::VerifyDepot {
                dir: PathBuf::from("depot"),
                strict_caps: true,
            })
        );
        assert_eq!(
            parse_cli_args(&args(&[
                "verify-depot",
                "--dir=depot",
                "--legacy-permissive-caps",
            ])),
            Ok(RegCommand::VerifyDepot {
                dir: PathBuf::from("depot"),
                strict_caps: false,
            })
        );
        assert!(
            parse_cli_args(&args(&[
                "verify-depot",
                "--dir=depot",
                "--strict-caps",
                "--legacy-permissive-caps",
            ]))
            .is_err()
        );
        assert_eq!(
            parse_cli_args(&args(&["list", "--registry=reg"])),
            Ok(RegCommand::List {
                registry: PathBuf::from("reg"),
            })
        );
        assert_eq!(
            parse_cli_args(&args(&["audit", "--registry", "reg"])),
            Ok(RegCommand::Audit {
                registry: PathBuf::from("reg"),
            })
        );
        assert_eq!(
            parse_cli_args(&args(&["yank", "--registry=reg", "demo", "1.0.0"])),
            Ok(RegCommand::Yank {
                registry: PathBuf::from("reg"),
                name: "demo".to_owned(),
                version: "1.0.0".to_owned(),
            })
        );
    }

    #[test]
    fn rejects_trailing_duplicate_empty_missing_and_extra_args() {
        assert!(parse_cli_args(&args(&["--version", "extra"])).is_err());
        assert!(parse_cli_args(&args(&["--help", "--bogus"])).is_err());
        assert!(
            parse_cli_args(&args(&[
                "publish",
                "--registry",
                "a",
                "--registry",
                "b",
                "sn.toml"
            ]))
            .is_err()
        );
        assert!(parse_cli_args(&args(&["publish", "--registry=", "sn.toml"])).is_err());
        assert!(parse_cli_args(&args(&["publish", "--registry"])).is_err());
        assert!(
            parse_cli_args(&args(&[
                "publish",
                "--registry",
                "a",
                "one.toml",
                "two.toml"
            ]))
            .is_err()
        );
        assert!(
            parse_cli_args(&args(&[
                "fetch",
                "--registry",
                "r",
                "a",
                "1.0",
                "--out",
                "o",
                "--allow-yanked",
                "--allow-yanked"
            ]))
            .is_err()
        );
        assert!(
            parse_cli_args(&args(&[
                "fetch",
                "--registry",
                "r",
                "",
                "1.0",
                "--out",
                "o"
            ]))
            .is_err()
        );
        assert!(
            parse_cli_args(&args(&[
                "verify-depot",
                "--dir",
                "d",
                "--strict-caps",
                "--strict-caps"
            ]))
            .is_err()
        );
        assert!(parse_cli_args(&args(&["verify-depot", "--dir", "d", "extra"])).is_err());
        assert!(parse_cli_args(&args(&["list", "--registry", "r", "extra"])).is_err());
        assert!(parse_cli_args(&args(&["audit", "--registry", "r", "extra"])).is_err());
    }

    #[test]
    fn rejects_control_nul_and_bidi_chars_in_cli_args() {
        assert!(parse_cli_args(&args(&["list", "--registry", "reg\0bad"])).is_err());
        assert!(parse_cli_args(&args(&["list", "--registry=reg\u{202E}bad"])).is_err());
        assert!(parse_cli_args(&args(&["publish", "--registry=reg", "bad\x1b/sn.toml"])).is_err());
        assert!(
            parse_cli_args(&args(&[
                "fetch",
                "--registry=reg",
                "pkg\u{E0041}",
                "1.0.0",
                "--out=out",
            ]))
            .is_err()
        );
        assert!(
            parse_cli_args(&args(&[
                "fetch",
                "--registry=reg",
                "pkg",
                "1.0.0\n",
                "--out=out",
            ]))
            .is_err()
        );
        assert!(
            parse_cli_args(&args(&[
                "fetch",
                "--registry=reg",
                "pkg",
                "1.0.0",
                "--out=out\u{200B}",
            ]))
            .is_err()
        );
        assert!(parse_cli_args(&args(&["verify-depot", "--dir=dep\x07ot"])).is_err());
        assert!(parse_cli_args(&args(&["list", "--registry", "reg\u{FE00}bad"])).is_err());
        assert!(
            parse_cli_args(&args(&[
                "fetch",
                "--registry=reg",
                "pkg\u{E0100}",
                "1.0.0",
                "--out=out",
            ]))
            .is_err()
        );
    }

    #[test]
    fn sanitize_terminal_text_strips_escapes_bidi_and_secrets() {
        let secret = "SRX-PQC-SK1:testsecret123";
        let raw = format!("err\x1b[31m\x1b]0;title\x07\u{202E}\u{E0001} {secret} ok");
        let out = sanitize_terminal_text(&raw);
        assert!(!out.contains('\x1b'), "ESC leaked in {out:?}");
        assert!(!out.contains('\u{202E}'), "BiDi leaked in {out:?}");
        assert!(!out.contains('\u{E0001}'), "tag leaked in {out:?}");
        assert!(!out.contains("testsecret123"), "secret leaked in {out:?}");
        assert!(out.contains("err") && out.contains("ok"), "got {out:?}");
    }

    #[test]
    fn rejects_whitespace_only_and_oversized_cli_args_and_accepts_mcu_rp2350() {
        assert_eq!(
            parse_profile("McuRp2350"),
            Ok(TargetProfile::McuStaticVault)
        );
        assert!(parse_cli_args(&args(&["list", "--registry", "   "])).is_err());
        assert!(parse_cli_args(&args(&["verify-depot", "--dir", "\t  "])).is_err());
        let huge = "a".repeat(MAX_CLI_ARG_BYTES + 1);
        assert!(parse_cli_args(&args(&["list", "--registry", &huge])).is_err());
        assert!(
            parse_cli_args(&args(&["fetch", "--registry=r", &huge, "1.0.0", "--out=o"])).is_err()
        );
        let too_many: Vec<String> = (0..=MAX_CLI_ARGS).map(|i| format!("arg{i}")).collect();
        assert!(parse_cli_args(&too_many).is_err());
        assert!(
            parse_cli_args(&args(&[
                "fetch",
                "--registry=r",
                " demo ",
                "1.0.0",
                "--out=o",
            ]))
            .is_err()
        );
        assert!(parse_cli_args(&args(&["yank", "--registry=r", "demo", " 1.0.0 "])).is_err());
        let too_many_os: Vec<std::ffi::OsString> = (0..=MAX_CLI_ARGS)
            .map(|i| std::ffi::OsString::from(format!("arg{i}")))
            .collect();
        assert!(collect_cli_args(too_many_os).is_err());
        assert!(
            collect_cli_args(vec![std::ffi::OsString::from(
                "a".repeat(MAX_CLI_ARG_BYTES + 1)
            )])
            .is_err()
        );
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
            "dir/con .reg",
            "dir/out:ads",
            "dir/out.",
            "dir/sub /leaf",
            " reg ",
            r"dir\CON",
            r"dir\COM0",
            r"dir\out.\leaf",
            r"dir\sub \leaf",
            r"dir\out:ads",
            r"dir/sub\reg",
        ] {
            assert!(parse_cli_args(&args(&["list", "--registry", bad])).is_err());
            assert!(
                parse_cli_args(&args(&[
                    "fetch",
                    "--registry=r",
                    "pkg",
                    "1.0.0",
                    "--out",
                    bad
                ]))
                .is_err()
            );
            assert!(parse_cli_args(&args(&["verify-depot", "--dir", bad])).is_err());
            assert!(parse_cli_args(&args(&["publish", "--registry=r", bad])).is_err());
        }
    }

    #[test]
    fn sanitize_terminal_text_blocks_escape_split_secrets_and_truncates_utf8() {
        let raw = "a\r\n\tSRX-PQC-\x1b[31mSK1:splitsecret SRX-PQC-\u{009B}31mSK1:c1secret";
        let out = sanitize_terminal_text(raw);
        assert!(!out.contains('\x1b'));
        assert!(!out.contains('\u{009B}'));
        assert!(!out.contains('\r'));
        assert!(!out.contains("splitsecret"));
        assert!(!out.contains("c1secret"));
        assert!(out.contains('\n'));
        assert!(out.contains('\t'));
        assert!(out.contains("[REDACTED:K-INV-12]"));

        let long_utf8 = "é".repeat(MAX_STDERR_SANITIZE_BYTES);
        let trunc = sanitize_terminal_text(&long_utf8);
        assert!(trunc.ends_with(" ... [truncated]"));
        assert!(trunc.len() <= MAX_STDERR_SANITIZE_BYTES + " ... [truncated]".len());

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
}
