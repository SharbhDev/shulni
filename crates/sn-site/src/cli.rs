use crate::error::SiteError;
use crate::pages_deploy::DeployOptions;
use std::path::PathBuf;

pub const CANONICAL_ORIGIN: &str = "https://shulni.dev";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SiteTarget {
    Website,
    GhPages,
}

impl SiteTarget {
    pub fn parse(raw: &str) -> Result<Self, SiteError> {
        match raw.trim() {
            "website" => Ok(Self::Website),
            "gh-pages" => Ok(Self::GhPages),
            other => Err(SiteError::CliUsage(format!(
                "Unknown target '{other}'. Expected 'website' or 'gh-pages'."
            ))),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Website => "website",
            Self::GhPages => "gh-pages",
        }
    }

    pub fn default_origin(self) -> &'static str {
        match self {
            Self::Website => "https://shulni.dev",
            Self::GhPages => "https://sharbhdev.github.io",
        }
    }

    pub fn default_base_path(self) -> &'static str {
        match self {
            Self::Website => "/",
            Self::GhPages => "/shulni",
        }
    }

    pub fn security_header_mode(self) -> &'static str {
        match self {
            Self::Website => "http_headers",
            Self::GhPages => "meta_csp_only",
        }
    }
}

#[derive(Debug, Clone)]
pub struct BuildOptions {
    pub target: SiteTarget,
    pub repo: PathBuf,
    pub out: PathBuf,
    pub origin: String,
    pub base_path: String,
    pub arcade_dir: Option<PathBuf>,
    pub island_dir: Option<PathBuf>,
    pub flagship_dir: Option<PathBuf>,
    pub fonts_dir: Option<PathBuf>,
}

#[derive(Debug, Clone)]
pub struct CheckOptions {
    pub repo: PathBuf,
    pub verify_targets: Vec<SiteTarget>,
    pub out: Option<PathBuf>,
    pub arcade_dir: Option<PathBuf>,
    pub island_dir: Option<PathBuf>,
    pub flagship_dir: Option<PathBuf>,
    pub fonts_dir: Option<PathBuf>,
}

#[derive(Debug, Clone)]
pub enum Command {
    Build(BuildOptions),
    Check(CheckOptions),
    Deploy(DeployOptions),
    Help,
    Version,
}

pub fn usage_text() -> &'static str {
    "Usage:
  sn-site build --target website|gh-pages --repo <dir> --out <dir> [--origin <url>] [--base-path <path>] [--arcade-dir <dir>] [--island-dir <dir>] [--flagship-dir <dir>] [--fonts-dir <dir>]
  sn-site check --repo <dir> [--verify-target website|gh-pages ...] [--out <dir>] [--arcade-dir <dir>] [--island-dir <dir>] [--flagship-dir <dir>] [--fonts-dir <dir>]
  sn-site deploy --dir <dir> --project <name> [--branch <name>] [--account-id <id>] [--commit-hash <sha>] [--dry-run]
  sn-site --help | --version"
}

fn next_value(args: &[String], idx: &mut usize, flag: &str) -> Result<String, SiteError> {
    *idx += 1;
    args.get(*idx)
        .cloned()
        .ok_or_else(|| SiteError::CliUsage(format!("Missing value for flag '{flag}'.")))
}

pub fn parse_args(args: &[String]) -> Result<Command, SiteError> {
    let Some(first) = args.first().map(String::as_str) else {
        return Err(SiteError::CliUsage(format!(
            "Missing subcommand.\n{}",
            usage_text()
        )));
    };
    match first {
        "-h" | "--help" | "help" => Ok(Command::Help),
        "-V" | "--version" | "version" => Ok(Command::Version),
        "build" => parse_build(&args[1..]),
        "check" => parse_check(&args[1..]),
        "deploy" => parse_deploy(&args[1..]),
        other => Err(SiteError::CliUsage(format!(
            "Unknown subcommand '{other}'.\n{}",
            usage_text()
        ))),
    }
}

fn parse_build(args: &[String]) -> Result<Command, SiteError> {
    let mut target = SiteTarget::Website;
    let mut repo = PathBuf::from(".");
    let mut out: Option<PathBuf> = None;
    let mut origin: Option<String> = None;
    let mut base_path: Option<String> = None;
    let mut arcade_dir: Option<PathBuf> = None;
    let mut island_dir: Option<PathBuf> = None;
    let mut flagship_dir: Option<PathBuf> = None;
    let mut fonts_dir: Option<PathBuf> = None;

    let mut i = 0;
    while i < args.len() {
        let flag = args[i].as_str();
        match flag {
            "-h" | "--help" => return Ok(Command::Help),
            "--target" => target = SiteTarget::parse(&next_value(args, &mut i, flag)?)?,
            "--repo" => repo = PathBuf::from(next_value(args, &mut i, flag)?),
            "--out" => out = Some(PathBuf::from(next_value(args, &mut i, flag)?)),
            "--origin" => origin = Some(next_value(args, &mut i, flag)?),
            "--base-path" => base_path = Some(next_value(args, &mut i, flag)?),
            "--arcade-dir" => arcade_dir = Some(PathBuf::from(next_value(args, &mut i, flag)?)),
            "--island-dir" => island_dir = Some(PathBuf::from(next_value(args, &mut i, flag)?)),
            "--flagship-dir" => flagship_dir = Some(PathBuf::from(next_value(args, &mut i, flag)?)),
            "--fonts-dir" => fonts_dir = Some(PathBuf::from(next_value(args, &mut i, flag)?)),
            other => {
                return Err(SiteError::CliUsage(format!(
                    "Unknown flag '{other}' for build."
                )));
            }
        }
        i += 1;
    }

    let resolved_out =
        out.ok_or_else(|| SiteError::CliUsage("build requires '--out <dir>'.".to_owned()))?;

    if target == SiteTarget::GhPages && flagship_dir.is_some() {
        return Err(SiteError::CliUsage(
            "gh-pages target is strictly 0 B JS / 0 B WASM and cannot use --flagship-dir."
                .to_owned(),
        ));
    }

    Ok(Command::Build(BuildOptions {
        target,
        repo,
        out: resolved_out,
        origin: origin.unwrap_or_else(|| target.default_origin().to_owned()),
        base_path: base_path.unwrap_or_else(|| target.default_base_path().to_owned()),
        arcade_dir,
        island_dir,
        flagship_dir,
        fonts_dir,
    }))
}

fn parse_check(args: &[String]) -> Result<Command, SiteError> {
    let mut repo = PathBuf::from(".");
    let mut verify_targets: Vec<SiteTarget> = Vec::new();
    let mut out: Option<PathBuf> = None;
    let mut arcade_dir: Option<PathBuf> = None;
    let mut island_dir: Option<PathBuf> = None;
    let mut flagship_dir: Option<PathBuf> = None;
    let mut fonts_dir: Option<PathBuf> = None;

    let mut i = 0;
    while i < args.len() {
        let flag = args[i].as_str();
        match flag {
            "-h" | "--help" => return Ok(Command::Help),
            "--repo" => repo = PathBuf::from(next_value(args, &mut i, flag)?),
            "--verify-target" => {
                verify_targets.push(SiteTarget::parse(&next_value(args, &mut i, flag)?)?);
            }
            "--out" => out = Some(PathBuf::from(next_value(args, &mut i, flag)?)),
            "--arcade-dir" => arcade_dir = Some(PathBuf::from(next_value(args, &mut i, flag)?)),
            "--island-dir" => island_dir = Some(PathBuf::from(next_value(args, &mut i, flag)?)),
            "--flagship-dir" => flagship_dir = Some(PathBuf::from(next_value(args, &mut i, flag)?)),
            "--fonts-dir" => fonts_dir = Some(PathBuf::from(next_value(args, &mut i, flag)?)),
            other => {
                return Err(SiteError::CliUsage(format!(
                    "Unknown flag '{other}' for check."
                )));
            }
        }
        i += 1;
    }

    if verify_targets.is_empty() {
        verify_targets = vec![SiteTarget::Website, SiteTarget::GhPages];
    }

    Ok(Command::Check(CheckOptions {
        repo,
        verify_targets,
        out,
        arcade_dir,
        island_dir,
        flagship_dir,
        fonts_dir,
    }))
}

fn parse_deploy(args: &[String]) -> Result<Command, SiteError> {
    let mut dir: Option<PathBuf> = None;
    let mut project: Option<String> = None;
    let mut branch = "main".to_owned();
    let mut account_id: Option<String> = None;
    let mut commit_hash: Option<String> = None;
    let mut dry_run = false;

    let mut i = 0;
    while i < args.len() {
        let flag = args[i].as_str();
        match flag {
            "-h" | "--help" => return Ok(Command::Help),
            "--dir" => dir = Some(PathBuf::from(next_value(args, &mut i, flag)?)),
            "--project" => project = Some(next_value(args, &mut i, flag)?),
            "--branch" => branch = next_value(args, &mut i, flag)?,
            "--account-id" => account_id = Some(next_value(args, &mut i, flag)?),
            "--commit-hash" => commit_hash = Some(next_value(args, &mut i, flag)?),
            "--dry-run" => dry_run = true,
            other => {
                return Err(SiteError::CliUsage(format!(
                    "Unknown flag '{other}' for deploy."
                )));
            }
        }
        i += 1;
    }

    let resolved_dir =
        dir.ok_or_else(|| SiteError::CliUsage("deploy requires '--dir <dir>'.".to_owned()))?;
    let resolved_project = project
        .filter(|p| !p.trim().is_empty())
        .ok_or_else(|| SiteError::CliUsage("deploy requires '--project <name>'.".to_owned()))?;

    Ok(Command::Deploy(DeployOptions {
        dir: resolved_dir,
        project: resolved_project,
        branch,
        account_id,
        commit_hash,
        dry_run,
    }))
}
