use crate::error::SiteError;
use crate::pages_deploy::DeployOptions;
use std::path::{Path, PathBuf};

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

fn is_bidi_override(c: char) -> bool {
    matches!(
        c,
        '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{200E}' | '\u{200F}' | '\u{061C}'
    )
}

pub fn validate_cli_path(label: &str, path: &Path) -> Result<(), SiteError> {
    if path.as_os_str().is_empty()
        || path
            .to_string_lossy()
            .chars()
            .any(|c| c == '\0' || c.is_control() || is_bidi_override(c))
    {
        return Err(SiteError::CliUsage(format!(
            "Invalid path for '{label}': must be non-empty without control or BiDi chars."
        )));
    }
    Ok(())
}

fn validate_cli_token(label: &str, value: &str) -> Result<(), SiteError> {
    if value.is_empty()
        || value
            .chars()
            .any(|c| c == '\0' || c.is_control() || c.is_whitespace() || is_bidi_override(c))
    {
        return Err(SiteError::CliUsage(format!(
            "Invalid value for '{label}': must be non-empty without whitespace, control, or BiDi chars."
        )));
    }
    Ok(())
}

pub fn validate_origin(origin: &str) -> Result<(), SiteError> {
    if origin.is_empty()
        || origin.len() > 256
        || origin.contains('\\')
        || origin
            .chars()
            .any(|c| c == '\0' || c.is_control() || c.is_whitespace() || is_bidi_override(c))
    {
        return Err(SiteError::CliUsage(format!(
            "Invalid origin URL '{origin}'."
        )));
    }
    let rest = origin
        .strip_prefix("https://")
        .or_else(|| origin.strip_prefix("http://"))
        .ok_or_else(|| {
            SiteError::CliUsage(format!("Origin must use http:// or https://: '{origin}'."))
        })?;
    if rest.is_empty() || rest.contains(['/', '?', '#', '@']) {
        return Err(SiteError::CliUsage(format!(
            "Origin must contain only scheme and host authority: '{origin}'."
        )));
    }
    let (host, port_opt) = if let Some(after_open) = rest.strip_prefix('[') {
        let Some((ipv6, tail)) = after_open.split_once(']') else {
            return Err(SiteError::CliUsage(format!(
                "Origin has unclosed IPv6 literal: '{origin}'."
            )));
        };
        if ipv6.is_empty() || !ipv6.bytes().all(|b| b.is_ascii_hexdigit() || b == b':') {
            return Err(SiteError::CliUsage(format!(
                "Origin has invalid IPv6 host: '{origin}'."
            )));
        }
        let port = if tail.is_empty() {
            None
        } else if let Some(p) = tail.strip_prefix(':') {
            Some(p)
        } else {
            return Err(SiteError::CliUsage(format!(
                "Origin has invalid authority suffix: '{origin}'."
            )));
        };
        (ipv6, port)
    } else if let Some((h, p)) = rest.split_once(':') {
        (h, Some(p))
    } else {
        (rest, None)
    };
    if !rest.starts_with('[')
        && (host.is_empty()
            || host.starts_with('-')
            || host.starts_with('.')
            || host.ends_with('.')
            || host.ends_with('-')
            || host.contains("..")
            || !host
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-'))
    {
        return Err(SiteError::CliUsage(format!(
            "Origin has invalid hostname: '{origin}'."
        )));
    }
    if let Some(port_str) = port_opt {
        if port_str.is_empty() || !port_str.bytes().all(|b| b.is_ascii_digit()) {
            return Err(SiteError::CliUsage(format!(
                "Origin has invalid port '{port_str}': '{origin}'."
            )));
        }
        let Ok(port) = port_str.parse::<u16>() else {
            return Err(SiteError::CliUsage(format!(
                "Origin has invalid port '{port_str}': '{origin}'."
            )));
        };
        if port == 0 {
            return Err(SiteError::CliUsage(format!(
                "Origin port must be 1..=65535: '{origin}'."
            )));
        }
    }
    Ok(())
}

pub fn validate_base_path(base_path: &str) -> Result<(), SiteError> {
    if base_path.is_empty()
        || base_path.len() > 128
        || !base_path.starts_with('/')
        || base_path.starts_with("//")
        || base_path.contains("..")
        || base_path.contains(['\\', '?', '#'])
        || base_path
            .chars()
            .any(|c| c == '\0' || c.is_control() || c.is_whitespace() || is_bidi_override(c))
    {
        return Err(SiteError::CliUsage(format!(
            "Invalid base path '{base_path}'."
        )));
    }
    Ok(())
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
    let resolved_origin = origin.unwrap_or_else(|| target.default_origin().to_owned());
    let resolved_base_path = base_path.unwrap_or_else(|| target.default_base_path().to_owned());
    validate_origin(&resolved_origin)?;
    validate_base_path(&resolved_base_path)?;
    validate_cli_path("--repo", &repo)?;
    validate_cli_path("--out", &resolved_out)?;
    if let Some(ref p) = arcade_dir {
        validate_cli_path("--arcade-dir", p)?;
    }
    if let Some(ref p) = island_dir {
        validate_cli_path("--island-dir", p)?;
    }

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
        origin: resolved_origin,
        base_path: resolved_base_path,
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
    validate_cli_path("--repo", &repo)?;
    if let Some(ref p) = out {
        validate_cli_path("--out", p)?;
    }
    if let Some(ref p) = arcade_dir {
        validate_cli_path("--arcade-dir", p)?;
    }
    if let Some(ref p) = island_dir {
        validate_cli_path("--island-dir", p)?;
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
    validate_cli_path("--dir", &resolved_dir)?;
    let resolved_project = project
        .filter(|p| !p.trim().is_empty())
        .ok_or_else(|| SiteError::CliUsage("deploy requires '--project <name>'.".to_owned()))?;
    validate_cli_token("--project", &resolved_project)?;
    validate_cli_token("--branch", &branch)?;
    if let Some(ref acc) = account_id {
        validate_cli_token("--account-id", acc)?;
    }
    if let Some(ref sha) = commit_hash {
        validate_cli_token("--commit-hash", sha)?;
    }

    Ok(Command::Deploy(DeployOptions {
        dir: resolved_dir,
        project: resolved_project,
        branch,
        account_id,
        commit_hash,
        dry_run,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_origin_and_base_path_block_injection() {
        assert!(validate_origin("https://shulni.dev").is_ok());
        assert!(validate_origin("https://sharbhdev.github.io").is_ok());
        assert!(validate_origin("https://shulni.dev:443").is_ok());
        assert!(validate_origin("http://[::1]:8080").is_ok());
        for bad in [
            "",
            "javascript:alert(1)",
            "https://",
            "https://shulni.dev/evil\n",
            "https://shulni.dev\u{202E}",
            "https://user@shulni.dev",
            "https://shulni.dev\\x",
            "https://shulni.dev/path",
            "https://shulni.dev:0",
            "https://shulni.dev:+80",
            "https://shulni.dev:99999",
            "https://-shulni.dev",
            "https://shulni..dev",
            "https://shulni.dev<script>",
        ] {
            assert!(validate_origin(bad).is_err(), "origin must reject: {bad:?}");
        }

        assert!(validate_base_path("/").is_ok());
        assert!(validate_base_path("/shulni").is_ok());
        for bad in [
            "",
            "no-leading-slash",
            "//evil.example",
            "/../escape",
            "/shulni\\x",
            "/shulni\u{202E}",
            "/a?b",
            "/a#b",
        ] {
            assert!(
                validate_base_path(bad).is_err(),
                "base_path must reject: {bad:?}"
            );
        }
    }

    #[test]
    fn parse_args_rejects_control_bidi_and_malformed_inputs() {
        assert!(validate_cli_path("--repo", Path::new("repo")).is_ok());
        assert!(validate_cli_path("--repo", Path::new("")).is_err());
        assert!(validate_cli_path("--repo", Path::new("repo\u{202E}x")).is_err());
        assert!(validate_cli_path("--repo", Path::new("repo\u{0085}x")).is_err());

        let bad_build = vec![
            "build".to_owned(),
            "--out".to_owned(),
            "dist".to_owned(),
            "--origin".to_owned(),
            "javascript:alert(1)".to_owned(),
        ];
        assert!(parse_args(&bad_build).is_err());

        let bad_deploy = vec![
            "deploy".to_owned(),
            "--dir".to_owned(),
            "dist".to_owned(),
            "--project".to_owned(),
            "shulni\r\nInjected: 1".to_owned(),
        ];
        assert!(parse_args(&bad_deploy).is_err());
    }
}
