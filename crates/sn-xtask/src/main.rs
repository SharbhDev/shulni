use std::process::ExitCode;

#[derive(Debug, PartialEq, Eq)]
enum CliAction<'a> {
    Help,
    DocsSync,
    DocsCheck { strict: bool },
    ChangelogCheck,
    ChangelogFold,
    PlanSync,
    PlanCheck,
    AgentsRender,
    AgentsCheck,
    Flow(&'a [String]),
    Learn(&'a [String]),
    Demo(&'a [String]),
    GatesCheck,
    GatesCheckBootstrapReceipts { dir: String, min_os: usize },
    GatesCheckSeedGuard(&'a [String]),
    GatesCheckOracleSoak,
    Compiler(&'a [String]),
    SiteCheck,
    SiteSync(&'a [String]),
    Version(&'a [String]),
    Release(&'a [String]),
    SnDiff(&'a [String]),
    Verify(&'a [String]),
    G2(&'a [String]),
    Bench(&'a [String]),
    InstallHooks,
    HookPreCommit,
    HookCommitMsg(&'a [String]),
    HookPrePush,
    HookPreTool,
}

const MAX_CLI_ARGS: usize = 256;
const MAX_CLI_ARG_BYTES: usize = 64 * 1024;
const MAX_STDERR_SANITIZE_BYTES: usize = 8 * 1024;

use sn_xtask::is_invisible_or_bidi;

fn sanitize_terminal_text(raw: &str) -> String {
    sn_xtask::scrub_terminal_text(raw, MAX_STDERR_SANITIZE_BYTES, true)
}

fn sanitize_err_token(raw: &str) -> String {
    let scrubbed = sn_xtask::scrub_terminal_text(raw, 64, false);
    if scrubbed.contains("[REDACTED:K-INV-12]") {
        return scrubbed
            .chars()
            .map(|c| if matches!(c, '\n' | '\t') { ' ' } else { c })
            .collect();
    }
    const MAX_CHARS: usize = 64;
    let mut out = String::new();
    for (count, ch) in raw.chars().enumerate() {
        if count >= MAX_CHARS {
            out.push_str("...");
            break;
        }
        if ch.is_control() || is_invisible_or_bidi(ch) {
            out.push_str(&format!("\\u{{{:04X}}}", ch as u32));
        } else {
            out.push(ch);
        }
    }
    out
}

fn reject_extra_args(cmd: &str, extra: &[String]) -> Result<(), String> {
    if let Some(first) = extra.first() {
        return Err(format!(
            "Unexpected argument '{}' for `{cmd}`.",
            sanitize_err_token(first)
        ));
    }
    Ok(())
}

fn parse_min_os_value(val: &str) -> Result<usize, String> {
    if val.is_empty() || !val.bytes().all(|b| b.is_ascii_digit()) {
        return Err(format!(
            "Invalid `--min-os` value '{}' (expected positive integer).",
            sanitize_err_token(val)
        ));
    }
    let parsed = val.parse::<usize>().map_err(|_| {
        format!(
            "Invalid `--min-os` value '{}' (expected positive integer).",
            sanitize_err_token(val)
        )
    })?;
    if parsed == 0 {
        return Err("`--min-os` must be at least 1.".to_owned());
    }
    Ok(parsed)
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

fn parse_gates_bootstrap_receipts(args: &[String]) -> Result<CliAction<'_>, String> {
    let mut dir: Option<String> = None;
    let mut min_os: Option<usize> = None;
    let mut i = 0usize;
    while i < args.len() {
        let arg = &args[i];
        if arg == "--min-os" {
            if min_os.is_some() {
                return Err(
                    "Duplicate `--min-os` flag for `gates check-bootstrap-receipts`.".to_owned(),
                );
            }
            let Some(val) = args.get(i + 1) else {
                return Err(
                    "Missing value for `--min-os` in `gates check-bootstrap-receipts`.".to_owned(),
                );
            };
            min_os = Some(parse_min_os_value(val)?);
            i += 2;
            continue;
        }
        if let Some(val) = arg.strip_prefix("--min-os=") {
            if min_os.is_some() {
                return Err(
                    "Duplicate `--min-os` flag for `gates check-bootstrap-receipts`.".to_owned(),
                );
            }
            min_os = Some(parse_min_os_value(val)?);
            i += 1;
            continue;
        }
        if arg.starts_with('-') {
            return Err(format!(
                "Unknown flag '{}' for `gates check-bootstrap-receipts`.",
                sanitize_err_token(arg)
            ));
        }
        if dir.is_some() {
            return Err(format!(
                "Unexpected extra argument '{}' for `gates check-bootstrap-receipts`.",
                sanitize_err_token(arg)
            ));
        }
        if arg.trim().is_empty()
            || arg != arg.trim()
            || arg
                .chars()
                .any(|c| c.is_control() || is_invisible_or_bidi(c))
            || std::path::Path::new(arg).components().any(|comp| {
                matches!(
                    comp,
                    std::path::Component::Normal(os)
                        if os.to_str().is_some_and(|seg| {
                            seg.split(['/', '\\']).any(|sub| {
                                sub.contains(':')
                                    || sub.ends_with('.')
                                    || sub.ends_with(' ')
                                    || is_windows_reserved_device_name(sub)
                            })
                        })
                )
            })
        {
            return Err(
                "Invalid receipts directory path for `gates check-bootstrap-receipts`.".to_owned(),
            );
        }
        dir = Some(arg.clone());
        i += 1;
    }
    let dir = dir
        .ok_or_else(|| "Missing <dir> argument for `gates check-bootstrap-receipts`.".to_owned())?;
    Ok(CliAction::GatesCheckBootstrapReceipts {
        dir,
        min_os: min_os.unwrap_or(3),
    })
}

fn parse_docs_check_args(extra: &[String]) -> Result<bool, String> {
    let mut strict = false;
    for arg in extra {
        if arg == "--strict" {
            if strict {
                return Err("Duplicate `--strict` flag for `docs check`.".to_owned());
            }
            strict = true;
        } else {
            return Err(format!(
                "Unknown argument '{}' for `docs check` (expected optional `--strict`).",
                sanitize_err_token(arg)
            ));
        }
    }
    Ok(strict)
}

fn parse_cli_args(args: &[String]) -> Result<CliAction<'_>, String> {
    if args.len() > MAX_CLI_ARGS {
        return Err(format!("Too many CLI arguments (max {MAX_CLI_ARGS})."));
    }
    let Some(cmd) = args.first().map(String::as_str) else {
        return Err("Missing command.".to_owned());
    };
    let rest = &args[1..];
    match cmd {
        "-h" | "--help" | "help" => {
            reject_extra_args(cmd, rest)?;
            Ok(CliAction::Help)
        }
        "docs" => match rest.first().map(String::as_str) {
            Some("sync") => {
                reject_extra_args("docs sync", &rest[1..])?;
                Ok(CliAction::DocsSync)
            }
            Some("check") => {
                let strict = parse_docs_check_args(&rest[1..])?;
                Ok(CliAction::DocsCheck { strict })
            }
            Some(other) => Err(format!(
                "Unknown docs subcommand: '{}'.",
                sanitize_err_token(other)
            )),
            None => Err("Missing docs subcommand (expected `sync` or `check`).".to_owned()),
        },
        "changelog" => match rest.first().map(String::as_str) {
            Some("check") => {
                reject_extra_args("changelog check", &rest[1..])?;
                Ok(CliAction::ChangelogCheck)
            }
            Some("fold") => {
                reject_extra_args("changelog fold", &rest[1..])?;
                Ok(CliAction::ChangelogFold)
            }
            Some(other) => Err(format!(
                "Unknown changelog subcommand: '{}'.",
                sanitize_err_token(other)
            )),
            None => Err("Missing changelog subcommand (expected `check` or `fold`).".to_owned()),
        },
        "plan" => match rest.first().map(String::as_str) {
            Some("sync") => {
                reject_extra_args("plan sync", &rest[1..])?;
                Ok(CliAction::PlanSync)
            }
            Some("check") => {
                reject_extra_args("plan check", &rest[1..])?;
                Ok(CliAction::PlanCheck)
            }
            Some(other) => Err(format!(
                "Unknown plan subcommand: '{}'.",
                sanitize_err_token(other)
            )),
            None => Err("Missing plan subcommand (expected `sync` or `check`).".to_owned()),
        },
        "agents" => match rest.first().map(String::as_str) {
            Some("render") => {
                reject_extra_args("agents render", &rest[1..])?;
                Ok(CliAction::AgentsRender)
            }
            Some("check") => {
                reject_extra_args("agents check", &rest[1..])?;
                Ok(CliAction::AgentsCheck)
            }
            Some(other) => Err(format!(
                "Unknown agents subcommand: '{}'.",
                sanitize_err_token(other)
            )),
            None => Err("Missing agents subcommand (expected `render` or `check`).".to_owned()),
        },
        "flow" => Ok(CliAction::Flow(rest)),
        "learn" => Ok(CliAction::Learn(rest)),
        "demo" => Ok(CliAction::Demo(rest)),
        "gates" => match rest.first().map(String::as_str) {
            Some("check") => {
                reject_extra_args("gates check", &rest[1..])?;
                Ok(CliAction::GatesCheck)
            }
            Some("check-bootstrap-receipts") => parse_gates_bootstrap_receipts(&rest[1..]),
            Some("check-seed-guard") => Ok(CliAction::GatesCheckSeedGuard(&rest[1..])),
            Some("check-oracle-soak") => {
                reject_extra_args("gates check-oracle-soak", &rest[1..])?;
                Ok(CliAction::GatesCheckOracleSoak)
            }
            Some(other) => Err(format!(
                "Unknown gates subcommand: '{}'.",
                sanitize_err_token(other)
            )),
            None => Err("Missing gates subcommand (expected `check`).".to_owned()),
        },
        "compiler" => Ok(CliAction::Compiler(rest)),
        "site" => match rest.first().map(String::as_str) {
            Some("check") => {
                reject_extra_args("site check", &rest[1..])?;
                Ok(CliAction::SiteCheck)
            }
            Some("sync") => Ok(CliAction::SiteSync(&rest[1..])),
            Some(other) => Err(format!(
                "Unknown site subcommand: '{}'.",
                sanitize_err_token(other)
            )),
            None => Err("Missing site subcommand (expected `check` or `sync`).".to_owned()),
        },
        "version" => Ok(CliAction::Version(rest)),
        "release" => Ok(CliAction::Release(rest)),
        "sn-diff" => Ok(CliAction::SnDiff(rest)),
        "verify" => Ok(CliAction::Verify(rest)),
        "g2" => Ok(CliAction::G2(rest)),
        "bench" => Ok(CliAction::Bench(rest)),
        "install-hooks" => {
            reject_extra_args("install-hooks", rest)?;
            Ok(CliAction::InstallHooks)
        }
        "hook" => match rest.first().map(String::as_str) {
            Some("pre-commit") => {
                reject_extra_args("hook pre-commit", &rest[1..])?;
                Ok(CliAction::HookPreCommit)
            }
            Some("commit-msg") => Ok(CliAction::HookCommitMsg(&rest[1..])),
            Some("pre-push") => Ok(CliAction::HookPrePush),
            Some("pre-tool") => {
                reject_extra_args("hook pre-tool", &rest[1..])?;
                Ok(CliAction::HookPreTool)
            }
            Some(other) => Err(format!(
                "Unknown hook subcommand: '{}'.",
                sanitize_err_token(other)
            )),
            None => Err(
                "Missing hook subcommand (expected `pre-commit`, `commit-msg`, `pre-push`, or `pre-tool`)."
                    .to_owned(),
            ),
        },
        other => Err(format!("Unknown command: '{}'.", sanitize_err_token(other))),
    }
}

fn print_usage() {
    println!("Usage: cargo xtask <command> [args]");
    println!(
        "  docs sync               Regenerate synced blocks from brand/narrative.yaml and Cargo.toml"
    );
    println!(
        "  docs check [--strict]   Validate headers, links, ASD-STE100 rules, Mermaid, dossiers, and versions"
    );
    println!(
        "  changelog check         Validate CHANGELOG.d/ fragments and CHANGELOG.md alignment"
    );
    println!(
        "  changelog fold          Merge CHANGELOG.d/ fragments into CHANGELOG.md under [Unreleased]"
    );
    println!(
        "  plan sync               Regenerate plan/README.md dashboard, Mermaid DAG, and Kanban table"
    );
    println!(
        "  plan check              Validate plan/ metadata, references, DAG cycles, and README sync"
    );
    println!(
        "  agents render           Delegate rule, door, and hook projection to canonical srx-flow"
    );
    println!(
        "  agents check            Verify zero drift across projected agent files via srx-flow"
    );
    println!(
        "  flow <subcmd>           Forward worktree, issue, and PR commands to canonical srx-flow"
    );
    println!(
        "  learn <subcmd>          Run offline onboarding katas in .srx/learn-scratch/ (not an OS sandbox)"
    );
    println!("  demo agent-edit         Run the 60-second probes/blood/main.sn repair demo");
    println!(
        "  gates check             Validate .srx/gates.yaml, .srx/c11-toolchains.yaml, and G2 tasks.yaml"
    );
    println!("  gates check-bootstrap-receipts <dir> [--min-os <n>]");
    println!(
        "                          Verify cross-OS Stage 2a==2b==2c SHA-256 bootstrap receipts"
    );
    println!("  gates check-seed-guard [--paths <csv> | --base <ref> --head <ref>]");
    println!(
        "                          Reject PRs modifying both stage0_min.c and compiler/srx-sn/"
    );
    println!("  gates check-oracle-soak");
    println!(
        "                          Enforce zero non-rollback legacy backend overrides and Cargo decoupling"
    );
    println!("  compiler build [--cc <cc>] [--c-std <c11|c23>] [--out <dir>]");
    println!("                          Build stage0_min.c with ISO C11/C23 and emit stage2a.c");
    println!(
        "  compiler ddc [--cc-a <cc>] [--cc-b <cc>] [--c-std <c11|c23>] [--out <dir>] [--receipt <path>] [--require-distinct]"
    );
    println!(
        "                          Verify dual-CC Stage 0 seed, Stage 2a->2b==2c, and stage2_core DDC"
    );
    println!("  compiler studio-wasm [--out <dir>] [--budget-bytes <n>]");
    println!("                          Verify DCE-pruned studio_wasm exports and size budget");
    println!(
        "  site check              Verify sn-site dual-target static builds (website and gh-pages)"
    );
    println!(
        "  site sync [--check]     Sync docs and plan, then build and verify website and gh-pages"
    );
    println!(
        "  release <subcmd>        Build, smoke-test, assemble, and verify Shulni release bundles"
    );
    println!("  version <sync|check>    Sync or validate release version fields");
    println!("  release prepare <version> [--dry-run]");
    println!("  sn-diff [flags]         Run stateless host C11 + UBSan differential equivalence");
    println!(
        "  verify <subcmd>         Run Verify Lane V1 static checks (check, pkg-check, stdlib)"
    );
    println!(
        "  g2 [flags]              Run pure-Rust G2 local-LLM benchmark and BPE checks via Ollama"
    );
    println!(
        "  bench <subcmd> [flags]  Run pure-Rust verify, bpe, fixtures, g0, sram, c11-devloop, or asset-gen benchmarks"
    );
    println!("  install-hooks           Configure git core.hooksPath .githooks");
    println!("  hook pre-commit         Run version, docs, plan, agents, gates, and fmt checks");
    println!("  hook commit-msg <file>  Verify DCO 1.1 Signed-off-by trailer");
    println!("  hook pre-push           Block deletion and non-fast-forward pushes of main");
    println!("  hook pre-tool           Best-effort UX hygiene hook check");
}

fn run() -> Result<(), String> {
    let args = collect_cli_args(std::env::args_os().skip(1))?;
    let action = match parse_cli_args(&args) {
        Ok(action) => action,
        Err(err) => {
            if args.is_empty() || err.starts_with("Unknown command:") {
                print_usage();
            }
            return Err(err);
        }
    };
    if action == CliAction::Help {
        print_usage();
        return Ok(());
    }
    let root = sn_xtask::detect_repo_root()?;
    match action {
        CliAction::Help => Ok(()),
        CliAction::DocsSync => sn_xtask::docs::sync(&root),
        CliAction::DocsCheck { strict } => sn_xtask::docs::check_with_options(&root, strict),
        CliAction::ChangelogCheck => sn_xtask::changelog::check(&root),
        CliAction::ChangelogFold => sn_xtask::changelog::fold(&root),
        CliAction::PlanSync => sn_xtask::plan::sync(&root),
        CliAction::PlanCheck => sn_xtask::plan::check(&root),
        CliAction::AgentsRender => sn_xtask::agents::render(&root),
        CliAction::AgentsCheck => sn_xtask::agents::check(&root),
        CliAction::Flow(sub) => sn_xtask::flow::run(&root, sub),
        CliAction::Learn(sub) => sn_xtask::learn::run(&root, sub),
        CliAction::Demo(sub) => sn_xtask::agent_edit::run(&root, sub),
        CliAction::GatesCheck => sn_xtask::gates::check(&root),
        CliAction::GatesCheckBootstrapReceipts { dir, min_os } => {
            let msg =
                sn_xtask::gates::check_bootstrap_receipts(std::path::Path::new(&dir), min_os)?;
            println!("{msg}");
            Ok(())
        }
        CliAction::GatesCheckSeedGuard(sub) => {
            let msg = sn_xtask::gates::run_seed_guard(&root, sub)?;
            println!("{msg}");
            Ok(())
        }
        CliAction::GatesCheckOracleSoak => {
            let msg = sn_xtask::oracle_soak::check_oracle_soak(&root)?;
            println!("{msg}");
            Ok(())
        }
        CliAction::Compiler(sub) => sn_xtask::compiler::run(&root, sub),
        CliAction::SiteCheck => sn_xtask::site::check(&root),
        CliAction::SiteSync(sub) => sn_xtask::site::sync(&root, sub),
        CliAction::Version(sub) => sn_xtask::version::run(&root, sub),
        CliAction::Release(sub) => sn_xtask::release::run(&root, sub),
        CliAction::SnDiff(sub) => sn_xtask::sn_diff::run(&root, sub),
        CliAction::Verify(sub) => sn_xtask::verify::run(&root, sub),
        CliAction::G2(sub) => sn_xtask::g2::run(&root, sub),
        CliAction::Bench(sub) => sn_xtask::bench::run(&root, sub),
        CliAction::InstallHooks => sn_xtask::hook::install_hooks(&root),
        CliAction::HookPreCommit => sn_xtask::hook::pre_commit(&root),
        CliAction::HookCommitMsg(sub) => sn_xtask::hook::commit_msg(&root, sub),
        CliAction::HookPrePush => sn_xtask::push::pre_push(&root),
        CliAction::HookPreTool => sn_xtask::hook::pre_tool(),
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
    use super::{CliAction, parse_cli_args};

    fn s(items: &[&str]) -> Vec<String> {
        items.iter().map(|v| (*v).to_owned()).collect()
    }

    #[test]
    fn parses_valid_zero_arg_and_strict_commands() {
        assert_eq!(parse_cli_args(&s(&["--help"])), Ok(CliAction::Help));
        assert_eq!(
            parse_cli_args(&s(&["docs", "sync"])),
            Ok(CliAction::DocsSync)
        );
        assert_eq!(
            parse_cli_args(&s(&["docs", "check"])),
            Ok(CliAction::DocsCheck { strict: false })
        );
        assert_eq!(
            parse_cli_args(&s(&["docs", "check", "--strict"])),
            Ok(CliAction::DocsCheck { strict: true })
        );
        assert_eq!(
            parse_cli_args(&s(&["install-hooks"])),
            Ok(CliAction::InstallHooks)
        );
        assert_eq!(
            parse_cli_args(&s(&["hook", "pre-commit"])),
            Ok(CliAction::HookPreCommit)
        );
        let flow_args = s(&["flow", "status", "--json"]);
        assert_eq!(
            parse_cli_args(&flow_args),
            Ok(CliAction::Flow(&flow_args[1..]))
        );
    }

    #[test]
    fn rejects_trailing_arguments_on_zero_arg_subcommands() {
        let cases: &[&[&str]] = &[
            &["--help", "extra"],
            &["docs", "sync", "extra"],
            &["changelog", "check", "extra"],
            &["changelog", "fold", "extra"],
            &["plan", "sync", "extra"],
            &["plan", "check", "extra"],
            &["agents", "render", "extra"],
            &["agents", "check", "extra"],
            &["gates", "check", "extra"],
            &["site", "check", "extra"],
            &["install-hooks", "extra"],
            &["hook", "pre-commit", "extra"],
            &["hook", "pre-tool", "extra"],
        ];
        for args in cases {
            assert!(
                parse_cli_args(&s(args)).is_err(),
                "expected error for {args:?}"
            );
        }
    }

    #[test]
    fn rejects_unknown_and_duplicate_docs_check_flags() {
        assert!(parse_cli_args(&s(&["docs", "check", "--strcit"])).is_err());
        assert!(parse_cli_args(&s(&["docs", "check", "--strict", "--strict"])).is_err());
        assert_eq!(
            parse_cli_args(&s(&[
                "gates",
                "check-bootstrap-receipts",
                "target/receipts"
            ])),
            Ok(CliAction::GatesCheckBootstrapReceipts {
                dir: "target/receipts".to_owned(),
                min_os: 3
            })
        );
        assert_eq!(
            parse_cli_args(&s(&[
                "gates",
                "check-bootstrap-receipts",
                "target/receipts",
                "--min-os",
                "1"
            ])),
            Ok(CliAction::GatesCheckBootstrapReceipts {
                dir: "target/receipts".to_owned(),
                min_os: 1
            })
        );
        assert!(parse_cli_args(&s(&["gates", "check-bootstrap-receipts"])).is_err());
        assert!(
            parse_cli_args(&s(&[
                "gates",
                "check-bootstrap-receipts",
                "dir",
                "--min-os",
                "0"
            ]))
            .is_err()
        );
        assert!(
            parse_cli_args(&s(&[
                "gates",
                "check-bootstrap-receipts",
                "dir",
                "--min-os",
                "1",
                "--min-os",
                "2"
            ]))
            .is_err()
        );
        assert!(
            parse_cli_args(&s(&["gates", "check-bootstrap-receipts", "dir", "extra"])).is_err()
        );
    }

    #[test]
    fn sanitizes_control_and_bidi_characters_in_errors() {
        let err = match parse_cli_args(&s(&["\x1b[31m\u{202E}bad"])) {
            Err(e) => e,
            Ok(other) => panic!("expected error, got {other:?}"),
        };
        assert!(!err.contains('\x1b'));
        assert!(!err.contains('\u{202E}'));
        assert!(err.contains("\\u{001B}"));
        assert!(err.contains("\\u{202E}"));
    }

    #[test]
    fn bootstrap_receipts_cli_supports_equals_and_rejects_signed_or_bidi_args() {
        assert_eq!(
            parse_cli_args(&s(&[
                "gates",
                "check-bootstrap-receipts",
                "target/receipts",
                "--min-os=2"
            ])),
            Ok(CliAction::GatesCheckBootstrapReceipts {
                dir: "target/receipts".to_owned(),
                min_os: 2
            })
        );
        assert!(
            parse_cli_args(&s(&[
                "gates",
                "check-bootstrap-receipts",
                "dir",
                "--min-os=+1"
            ]))
            .is_err()
        );
        assert!(
            parse_cli_args(&s(&[
                "gates",
                "check-bootstrap-receipts",
                "dir",
                "--min-os=2",
                "--min-os",
                "1"
            ]))
            .is_err()
        );
        assert!(
            parse_cli_args(&s(&["gates", "check-bootstrap-receipts", "bad\u{202E}dir"])).is_err()
        );
        assert!(parse_cli_args(&s(&["gates", "check-bootstrap-receipts", "bad\ndir"])).is_err());
        for bad in [
            "CONIN$",
            "COM0",
            "dir/con .d",
            "dir/out:ads",
            "dir/out.",
            "dir/sub /leaf",
            " dir ",
            r"dir\CON",
            r"dir\COM0",
            r"dir\out.\leaf",
            r"dir\sub \leaf",
            r"dir\out:ads",
        ] {
            assert!(
                parse_cli_args(&s(&["gates", "check-bootstrap-receipts", bad])).is_err(),
                "expected check-bootstrap-receipts to reject {bad:?}"
            );
        }
    }

    #[test]
    fn parses_seed_guard_and_compiler_build_commands() {
        let sg = s(&["gates", "check-seed-guard", "--paths", "a.rs,b.md"]);
        assert_eq!(
            parse_cli_args(&sg),
            Ok(CliAction::GatesCheckSeedGuard(&sg[2..]))
        );
        let cb = s(&["compiler", "build", "--cc", "clang"]);
        assert_eq!(parse_cli_args(&cb), Ok(CliAction::Compiler(&cb[1..])));
        assert_eq!(
            parse_cli_args(&s(&["gates", "check-oracle-soak"])),
            Ok(CliAction::GatesCheckOracleSoak)
        );
        assert!(parse_cli_args(&s(&["gates", "check-oracle-soak", "extra"])).is_err());
    }

    #[test]
    fn parse_cli_args_enforces_arg_count_cap() {
        let too_many: Vec<String> = (0..=super::MAX_CLI_ARGS)
            .map(|i| format!("arg{i}"))
            .collect();
        assert!(parse_cli_args(&too_many).is_err());
        let too_many_os: Vec<std::ffi::OsString> = (0..=super::MAX_CLI_ARGS)
            .map(|i| std::ffi::OsString::from(format!("arg{i}")))
            .collect();
        assert!(super::collect_cli_args(too_many_os).is_err());
        assert!(
            super::collect_cli_args(vec![std::ffi::OsString::from(
                "a".repeat(super::MAX_CLI_ARG_BYTES + 1)
            )])
            .is_err()
        );
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStringExt as _;
            assert!(
                super::collect_cli_args(vec![std::ffi::OsString::from_vec(vec![0xFF, 0xFE])])
                    .is_err()
            );
        }
    }

    #[test]
    fn sanitize_terminal_text_strips_escapes_redacts_split_secrets_and_truncates_utf8() {
        let raw = "x\x1b[31m\x1b]0;t\x07\u{009B}2J\u{009D}0;osc\u{009C}\rline\n\t\u{202E}SRX-PQC-\x1b[31mSK1:secret123 Bearer xtask_token_999 -----BEGIN PRIVATE KEY-----\nMIIE\n-----END PRIVATE KEY-----";
        let clean = super::sanitize_terminal_text(raw);
        assert!(!clean.contains('\x1b'));
        assert!(!clean.contains('\u{009B}'));
        assert!(!clean.contains('\u{009D}'));
        assert!(!clean.contains('\u{009C}'));
        assert!(!clean.contains('\r'));
        assert!(!clean.contains('\u{202E}'));
        assert!(!clean.contains("secret123"));
        assert!(!clean.contains("xtask_token_999"));
        assert!(!clean.contains("MIIE"));
        assert!(clean.contains('\n'));
        assert!(clean.contains('\t'));
        assert!(clean.contains("[REDACTED:K-INV-12]"));

        let long_utf8 = "é".repeat(super::MAX_STDERR_SANITIZE_BYTES);
        let trunc = super::sanitize_terminal_text(&long_utf8);
        assert!(trunc.ends_with(" ... [truncated]"));
        assert!(trunc.len() <= super::MAX_STDERR_SANITIZE_BYTES + " ... [truncated]".len());
    }

    #[test]
    fn parse_cli_args_scrubs_secrets_and_escapes_in_error_tokens() {
        let cmd_err = parse_cli_args(&s(&["unknown-\x1b[31mSRX-SECRET:leak999"]))
            .err()
            .unwrap_or_default();
        assert!(
            cmd_err.contains("[REDACTED:K-INV-12]")
                && !cmd_err.contains("leak999")
                && !cmd_err.contains('\x1b'),
            "unknown command leaked secret or escape: {cmd_err:?}"
        );

        let min_os_err = parse_cli_args(&s(&[
            "gates",
            "check-bootstrap-receipts",
            "target/receipts",
            "--min-os",
            "ghp_secret123",
        ]))
        .err()
        .unwrap_or_default();
        assert!(
            min_os_err.contains("[REDACTED:K-INV-12]") && !min_os_err.contains("ghp_secret123"),
            "--min-os error leaked secret: {min_os_err:?}"
        );
    }
}
