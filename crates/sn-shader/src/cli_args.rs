//! Hardened CLI argument parser and tests for `sn-shader`.

use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};

use sn_shader::scrub::has_control_or_invisible;
use sn_shader::types::{DEFAULT_TIMEOUT_MS, MAX_TIMEOUT_MS, ProfileTier, ShaderTarget};

use crate::cli_io::sanitize_stderr;

const MAX_CLI_ARGS: usize = 64;
const MAX_CLI_ARG_BYTES: usize = 4_096;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OutputFormat {
    Text,
    Json,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SourceLang {
    Wgsl,
    Sn,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RunMode {
    Stdio,
    Pack,
    VerifyPack,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct CliArgs {
    pub(crate) mode: Option<RunMode>,
    pub(crate) lang: SourceLang,
    pub(crate) target: ShaderTarget,
    pub(crate) profile: ProfileTier,
    pub(crate) format: OutputFormat,
    pub(crate) timeout_ms: u32,
    pub(crate) file_label: String,
    pub(crate) out_path: Option<PathBuf>,
    pub(crate) sign_key_file: Option<PathBuf>,
    pub(crate) sig_out: Option<PathBuf>,
    pub(crate) pubkey_hex: Option<String>,
    pub(crate) sig_path: Option<PathBuf>,
    pub(crate) help: bool,
}

pub(crate) fn collect_cli_args<I: IntoIterator<Item = OsString>>(
    raw: I,
) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    for item in raw {
        if out.len() >= MAX_CLI_ARGS {
            return Err(format!("too many arguments (max {MAX_CLI_ARGS})"));
        }
        if item.len() > MAX_CLI_ARG_BYTES {
            return Err(format!(
                "argument exceeds maximum length ({MAX_CLI_ARG_BYTES} bytes)"
            ));
        }
        let s = item
            .into_string()
            .map_err(|_| "arguments must be valid UTF-8".to_owned())?;
        out.push(s);
    }
    Ok(out)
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

fn validate_path_segments(flag: &str, raw: &str) -> Result<(), String> {
    if raw.trim().is_empty()
        || raw != raw.trim()
        || raw.starts_with('-')
        || raw.len() > MAX_CLI_ARG_BYTES
        || has_control_or_invisible(raw)
        || (raw.contains('/') && raw.contains('\\'))
    {
        return Err(format!(
            "invalid {flag} value: empty, untrimmed, flag-like, oversized, mixed separators, or disallowed characters"
        ));
    }
    for comp in Path::new(raw).components() {
        if let Component::Normal(os) = comp {
            let Some(seg) = os.to_str() else {
                return Err(format!("invalid {flag} value: non-UTF-8 path segment"));
            };
            if seg.split(['/', '\\']).any(|sub| {
                sub.contains(':')
                    || sub.ends_with(' ')
                    || (sub.ends_with('.') && sub != "." && sub != "..")
                    || is_windows_reserved_device_name(sub)
            }) {
                return Err(format!(
                    "invalid {flag} value '{}': unsafe path segment",
                    sanitize_stderr(raw)
                ));
            }
        }
    }
    Ok(())
}

fn validate_file_label(raw: &str) -> Result<String, String> {
    validate_path_segments("--file", raw)?;
    Ok(raw.to_owned())
}

fn validate_file_path(flag: &str, raw: &str) -> Result<PathBuf, String> {
    validate_path_segments(flag, raw)?;
    if raw.ends_with(['/', '\\'])
        || Path::new(raw).file_name().is_none()
        || matches!(
            raw.rsplit(['/', '\\']).next(),
            None | Some("") | Some(".") | Some("..")
        )
    {
        return Err(format!(
            "invalid {flag} value '{}': expected a file path",
            sanitize_stderr(raw)
        ));
    }
    Ok(PathBuf::from(raw))
}

fn set_once<T>(slot: &mut Option<T>, flag: &str, value: T) -> Result<(), String> {
    if slot.is_some() {
        return Err(format!("duplicate {flag} argument"));
    }
    *slot = Some(value);
    Ok(())
}

fn set_path_once(slot: &mut Option<PathBuf>, flag: &str, raw: &str) -> Result<(), String> {
    let validated = validate_file_path(flag, raw)?;
    set_once(slot, flag, validated)
}

fn set_mode(slot: &mut Option<RunMode>, next: RunMode) -> Result<(), String> {
    if slot.is_some() {
        return Err("specify only one of --stdio, --pack, or --verify-pack".to_owned());
    }
    *slot = Some(next);
    Ok(())
}

fn parse_lang_value(slot: &mut Option<SourceLang>, raw: &str) -> Result<(), String> {
    let parsed = match raw {
        "wgsl" => SourceLang::Wgsl,
        "sn" => SourceLang::Sn,
        _ => return Err(format!("invalid --lang '{raw}'")),
    };
    set_once(slot, "--lang", parsed)
}

fn parse_target_value(slot: &mut Option<ShaderTarget>, raw: &str) -> Result<(), String> {
    let parsed = ShaderTarget::parse_cli(raw).ok_or_else(|| format!("invalid --target '{raw}'"))?;
    set_once(slot, "--target", parsed)
}

fn parse_profile_value(slot: &mut Option<ProfileTier>, raw: &str) -> Result<(), String> {
    let parsed = ProfileTier::parse_cli(raw).ok_or_else(|| format!("invalid --profile '{raw}'"))?;
    set_once(slot, "--profile", parsed)
}

fn parse_format_value(slot: &mut Option<OutputFormat>, raw: &str) -> Result<(), String> {
    let parsed = match raw {
        "text" => OutputFormat::Text,
        "json" => OutputFormat::Json,
        _ => return Err(format!("invalid --format '{raw}'")),
    };
    set_once(slot, "--format", parsed)
}

fn parse_timeout_value(slot: &mut Option<u32>, raw: &str) -> Result<(), String> {
    if raw.is_empty() || !raw.bytes().all(|b| b.is_ascii_digit()) {
        return Err(format!("invalid --timeout-ms '{raw}'"));
    }
    let parsed = raw
        .parse::<u32>()
        .map_err(|_| format!("invalid --timeout-ms '{raw}'"))?;
    if parsed > MAX_TIMEOUT_MS {
        return Err(format!(
            "--timeout-ms '{parsed}' exceeds maximum {MAX_TIMEOUT_MS}"
        ));
    }
    set_once(slot, "--timeout-ms", parsed)
}

pub(crate) fn parse_args(args: &[String]) -> Result<CliArgs, String> {
    if args.len() > MAX_CLI_ARGS {
        return Err(format!("too many arguments (max {MAX_CLI_ARGS})"));
    }
    let mut mode: Option<RunMode> = None;
    let mut lang: Option<SourceLang> = None;
    let mut help = false;
    let mut target: Option<ShaderTarget> = None;
    let mut profile: Option<ProfileTier> = None;
    let mut format: Option<OutputFormat> = None;
    let mut timeout_ms: Option<u32> = None;
    let mut file_label: Option<String> = None;
    let mut out_path: Option<PathBuf> = None;
    let mut sign_key_file: Option<PathBuf> = None;
    let mut sig_out: Option<PathBuf> = None;
    let mut pubkey_hex: Option<String> = None;
    let mut sig_path: Option<PathBuf> = None;

    let mut i = 0usize;
    while i < args.len() {
        let arg = args[i].as_str();
        match arg {
            "--stdio" => set_mode(&mut mode, RunMode::Stdio)?,
            "--pack" => set_mode(&mut mode, RunMode::Pack)?,
            "--verify-pack" => set_mode(&mut mode, RunMode::VerifyPack)?,
            "--help" | "-h" => {
                if args.len() != 1 {
                    return Err(format!("unexpected arguments with '{arg}'"));
                }
                help = true;
            }
            "--lang" => {
                i += 1;
                parse_lang_value(&mut lang, next_slice_value(args, i, "--lang")?)?;
            }
            "--out" => {
                i += 1;
                set_path_once(&mut out_path, "--out", next_slice_value(args, i, "--out")?)?;
            }
            "--sign-key-file" => {
                i += 1;
                set_path_once(
                    &mut sign_key_file,
                    "--sign-key-file",
                    next_slice_value(args, i, "--sign-key-file")?,
                )?;
            }
            "--sig-out" => {
                i += 1;
                set_path_once(
                    &mut sig_out,
                    "--sig-out",
                    next_slice_value(args, i, "--sig-out")?,
                )?;
            }
            "--pubkey" => {
                i += 1;
                let val = next_slice_value(args, i, "--pubkey")?;
                set_once(&mut pubkey_hex, "--pubkey", val.to_owned())?;
            }
            "--sig" => {
                i += 1;
                set_path_once(&mut sig_path, "--sig", next_slice_value(args, i, "--sig")?)?;
            }
            "--target" => {
                i += 1;
                parse_target_value(&mut target, next_slice_value(args, i, "--target")?)?;
            }
            "--profile" => {
                i += 1;
                parse_profile_value(&mut profile, next_slice_value(args, i, "--profile")?)?;
            }
            "--format" => {
                i += 1;
                parse_format_value(&mut format, next_slice_value(args, i, "--format")?)?;
            }
            "--timeout-ms" => {
                i += 1;
                parse_timeout_value(&mut timeout_ms, next_slice_value(args, i, "--timeout-ms")?)?;
            }
            "--file" => {
                i += 1;
                let validated = validate_file_label(next_slice_value(args, i, "--file")?)?;
                set_once(&mut file_label, "--file", validated)?;
            }
            other => {
                if let Some(val) = other.strip_prefix("--lang=") {
                    parse_lang_value(&mut lang, val)?;
                } else if let Some(val) = other.strip_prefix("--out=") {
                    set_path_once(&mut out_path, "--out", val)?;
                } else if let Some(val) = other.strip_prefix("--sign-key-file=") {
                    set_path_once(&mut sign_key_file, "--sign-key-file", val)?;
                } else if let Some(val) = other.strip_prefix("--sig-out=") {
                    set_path_once(&mut sig_out, "--sig-out", val)?;
                } else if let Some(val) = other.strip_prefix("--pubkey=") {
                    set_once(&mut pubkey_hex, "--pubkey", val.to_owned())?;
                } else if let Some(val) = other.strip_prefix("--sig=") {
                    set_path_once(&mut sig_path, "--sig", val)?;
                } else if let Some(val) = other.strip_prefix("--target=") {
                    parse_target_value(&mut target, val)?;
                } else if let Some(val) = other.strip_prefix("--profile=") {
                    parse_profile_value(&mut profile, val)?;
                } else if let Some(val) = other.strip_prefix("--format=") {
                    parse_format_value(&mut format, val)?;
                } else if let Some(val) = other.strip_prefix("--timeout-ms=") {
                    parse_timeout_value(&mut timeout_ms, val)?;
                } else if let Some(val) = other.strip_prefix("--file=") {
                    let validated = validate_file_label(val)?;
                    set_once(&mut file_label, "--file", validated)?;
                } else {
                    return Err(format!("unknown argument '{other}'"));
                }
            }
        }
        i += 1;
    }

    if !help {
        validate_flag_combinations(
            mode,
            lang,
            &out_path,
            &sign_key_file,
            &sig_out,
            &pubkey_hex,
            &sig_path,
        )?;
    }

    Ok(CliArgs {
        mode,
        lang: lang.unwrap_or(SourceLang::Wgsl),
        target: target.unwrap_or(ShaderTarget::Wgsl),
        profile: profile.unwrap_or(ProfileTier::Layer0BgV1),
        format: format.unwrap_or(OutputFormat::Json),
        timeout_ms: timeout_ms.unwrap_or(DEFAULT_TIMEOUT_MS),
        file_label: file_label.unwrap_or_else(|| "<stdin>".to_owned()),
        out_path,
        sign_key_file,
        sig_out,
        pubkey_hex,
        sig_path,
        help,
    })
}

fn normalize_lexical(path: &Path) -> PathBuf {
    let base = if path.is_absolute() {
        path.to_path_buf()
    } else if let Ok(cwd) = std::env::current_dir() {
        cwd.join(path)
    } else {
        path.to_path_buf()
    };
    let mut out = PathBuf::new();
    for comp in base.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => match out.components().next_back() {
                Some(Component::Normal(_)) => {
                    let _ = out.pop();
                }
                Some(Component::RootDir | Component::Prefix(_)) => {}
                _ => out.push(comp),
            },
            other => out.push(other),
        }
    }
    out
}

fn resolve_path_identity(path: &Path) -> PathBuf {
    if let Ok(canon) = std::fs::canonicalize(path) {
        return canon;
    }
    if let Some(file_name) = path.file_name() {
        let raw_parent = match path.parent() {
            Some(p) if !p.as_os_str().is_empty() => p,
            _ => Path::new("."),
        };
        if let Ok(canon_parent) = std::fs::canonicalize(raw_parent) {
            return canon_parent.join(file_name);
        }
    }
    normalize_lexical(path)
}

fn paths_alias(a: &Path, b: &Path) -> bool {
    a == b || resolve_path_identity(a) == resolve_path_identity(b)
}

fn validate_flag_combinations(
    mode: Option<RunMode>,
    lang: Option<SourceLang>,
    out_path: &Option<PathBuf>,
    sign_key_file: &Option<PathBuf>,
    sig_out: &Option<PathBuf>,
    pubkey_hex: &Option<String>,
    sig_path: &Option<PathBuf>,
) -> Result<(), String> {
    if out_path.is_some() && mode != Some(RunMode::Pack) {
        return Err("--out is valid only with --pack".to_owned());
    }
    if (sign_key_file.is_some() || sig_out.is_some()) && mode != Some(RunMode::Pack) {
        return Err("--sign-key-file and --sig-out are valid only with --pack".to_owned());
    }
    if sig_out.is_some() && sign_key_file.is_none() {
        return Err("--sig-out requires --sign-key-file".to_owned());
    }
    if sign_key_file.is_some() && out_path.is_none() && sig_out.is_none() {
        return Err("--sign-key-file requires --out or --sig-out".to_owned());
    }
    if let (Some(out), Some(sig)) = (out_path, sig_out)
        && paths_alias(out, sig)
    {
        return Err("--sig-out must differ from --out".to_owned());
    }
    if let Some(key) = sign_key_file {
        if let Some(out) = out_path
            && paths_alias(key, out)
        {
            return Err("--out must differ from --sign-key-file".to_owned());
        }
        let effective_sig = sig_out.clone().or_else(|| {
            out_path.as_ref().map(|out| {
                let mut os = out.as_os_str().to_os_string();
                os.push(".sig");
                PathBuf::from(os)
            })
        });
        if let Some(sig) = effective_sig.as_ref()
            && paths_alias(key, sig)
        {
            return Err("--sig-out must differ from --sign-key-file".to_owned());
        }
    }
    if (pubkey_hex.is_some() || sig_path.is_some()) && mode != Some(RunMode::VerifyPack) {
        return Err("--pubkey and --sig are valid only with --verify-pack".to_owned());
    }
    if pubkey_hex.is_some() != sig_path.is_some() {
        return Err("--pubkey and --sig must be supplied together".to_owned());
    }
    if lang.is_some() && mode == Some(RunMode::VerifyPack) {
        return Err("--lang is not valid with --verify-pack".to_owned());
    }
    Ok(())
}

fn next_slice_value<'a>(args: &'a [String], idx: usize, flag: &str) -> Result<&'a str, String> {
    args.get(idx)
        .map(String::as_str)
        .ok_or_else(|| format!("missing value for {flag}"))
}

pub(crate) fn print_help() {
    println!(
        "sn-shader — isolated pure-safe WGSL/.sn verifier and offline naga filter\n\
         \n\
         Usage:\n\
         \tsn-shader --stdio [--lang <wgsl|sn>] [--target <msl|hlsl|spv|wgsl>] [--profile <layer0_bg_v1|builtin_post_fx_v1>] [--format <text|json>] [--timeout-ms <u32>] [--file <label>]\n\
         \tsn-shader --pack [--lang <wgsl|sn>] [--profile <layer0_bg_v1|builtin_post_fx_v1>] [--out <path>] [--sign-key-file <path> [--sig-out <path>]] [--timeout-ms <u32>] [--file <label>]\n\
         \tsn-shader --verify-pack [--pubkey <hex-64> --sig <path>]\n\
         \n\
         Exit codes: 0 ok, 1 cli/io error, 2 verify fail, 3 emit fail, 124 timeout"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(items: &[&str]) -> Vec<String> {
        items.iter().map(|v| (*v).to_owned()).collect()
    }

    #[test]
    fn collect_cli_args_enforces_caps_and_utf8() {
        let too_many: Vec<OsString> = (0..=MAX_CLI_ARGS)
            .map(|i| OsString::from(format!("a{i}")))
            .collect();
        assert!(collect_cli_args(too_many).is_err());
        let oversized = vec![OsString::from("a".repeat(MAX_CLI_ARG_BYTES + 1))];
        assert!(collect_cli_args(oversized).is_err());
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStringExt as _;
            assert!(collect_cli_args(vec![OsString::from_vec(vec![0xFF, 0xFE])]).is_err());
        }
    }

    #[test]
    fn parse_args_rejects_duplicates_incomplete_attest_and_unsafe_files() -> Result<(), String> {
        let eq = parse_args(&s(&[
            "--stdio",
            "--lang=sn",
            "--target=msl",
            "--profile=builtin_post_fx_v1",
            "--format=text",
            "--timeout-ms=0",
            "--file=shaders/bg.sn",
        ]))?;
        assert_eq!(eq.mode, Some(RunMode::Stdio));
        assert_eq!(eq.lang, SourceLang::Sn);
        assert_eq!(eq.target, ShaderTarget::Msl);
        assert_eq!(eq.profile, ProfileTier::BuiltinPostFxV1);
        assert_eq!(eq.format, OutputFormat::Text);
        assert_eq!(eq.timeout_ms, 0);
        assert_eq!(eq.file_label, "shaders/bg.sn");

        for bad in [
            s(&["--stdio", "--stdio"]),
            s(&["--stdio", "--pack"]),
            s(&["--stdio", "--verify-pack"]),
            s(&["--stdio", "--out", "a.spk"]),
            s(&["--stdio", "--lang", "glsl"]),
            s(&["--verify-pack", "--lang", "sn"]),
            s(&["--verify-pack", "--pubkey", "00"]),
            s(&["--verify-pack", "--sig", "a.sig"]),
            s(&["--pack", "--sign-key-file", "k.hex"]),
            s(&["--pack", "--sig-out", "a.sig"]),
            s(&["--stdio", "--sign-key-file", "k.hex", "--sig-out", "a.sig"]),
            s(&[
                "--pack",
                "--out",
                "a.spk",
                "--sign-key-file",
                "k.hex",
                "--sig-out",
                "a.spk",
            ]),
            s(&[
                "--pack",
                "--out",
                "a.spk",
                "--sign-key-file",
                "k.hex",
                "--sig-out",
                "./a.spk",
            ]),
            s(&["--stdio", "--target", "wgsl", "--target=msl"]),
            s(&[
                "--stdio",
                "--profile",
                "layer0_bg_v1",
                "--profile",
                "layer0_bg_v1",
            ]),
            s(&["--stdio", "--format", "json", "--format=text"]),
            s(&["--stdio", "--timeout-ms", "10", "--timeout-ms=20"]),
            s(&["--stdio", "--file", "a.wgsl", "--file=b.wgsl"]),
            s(&["--stdio", "--timeout-ms", "+100"]),
            s(&["--stdio", "--timeout-ms", "-1"]),
            s(&["--stdio", "--timeout-ms", "5001"]),
            s(&["--help", "--stdio"]),
            s(&["-h", "--extra"]),
        ] {
            assert!(parse_args(&bad).is_err(), "expected rejection for {bad:?}");
        }

        for bad_file in [
            "",
            "   ",
            " a.wgsl",
            "a.wgsl ",
            "-flag.wgsl",
            "bad\x1bfile.wgsl",
            "bad\u{202E}file.wgsl",
            "CON.wgsl",
            "dir/COM0.wgsl",
            "dir/out:ads",
            "dir/out.",
            "dir/sub /a.wgsl",
            r"dir\CON",
            r"dir\out.\a.wgsl",
            r"dir\sub \a.wgsl",
            r"dir\out:ads",
            r"dir/sub\a.wgsl",
        ] {
            assert!(
                parse_args(&s(&["--stdio", "--file", bad_file])).is_err(),
                "expected --file rejection for {bad_file:?}"
            );
        }
        Ok(())
    }

    #[test]
    fn sanitize_stderr_scrubs_split_secrets_and_escapes() {
        let out = sanitize_stderr(
            "bad \x1b[31mSRX-PQC-\x1b[0mSK1:cli_secret Bearer \x1b[31;1mBearer chain_tok \u{202E}end",
        );
        assert!(out.contains("[REDACTED:K-INV-12]"), "out={out:?}");
        assert!(!out.contains("cli_secret"), "leaked cli_secret: {out:?}");
        assert!(!out.contains("chain_tok"), "leaked chain_tok: {out:?}");
        assert!(!out.contains('\x1b'));
        assert!(!out.contains('\u{202E}'));
    }

    #[test]
    fn parse_args_validates_out_path_segments() -> Result<(), String> {
        let rel = parse_args(&s(&["--pack", "--out", "out/shader.spk"]))?;
        assert_eq!(rel.out_path, Some(PathBuf::from("out/shader.spk")));
        let abs = parse_args(&s(&["--pack", "--out=/tmp/shader.spk"]))?;
        assert_eq!(abs.out_path, Some(PathBuf::from("/tmp/shader.spk")));

        for bad_out in [
            "",
            "   ",
            " a.spk",
            "a.spk ",
            "-flag.spk",
            "dir/",
            r"dir\",
            ".",
            "..",
            "dir/.",
            "dir/..",
            r"dir\..",
            r"dir\.",
            r"dir/sub\out.spk",
            "dir/sub /out.spk",
            "bad\x1b.spk",
            "bad\u{202E}.spk",
            "CON.spk",
            "dir/COM0.spk",
            "dir/out:ads",
            "dir/out.",
            r"dir\CON",
            r"dir\out.\a.spk",
            r"dir\sub \a.spk",
            r"dir\out:ads",
        ] {
            assert!(
                parse_args(&s(&["--pack", "--out", bad_out])).is_err(),
                "expected --out rejection for {bad_out:?}"
            );
            let eq = format!("--out={bad_out}");
            assert!(
                parse_args(&s(&["--pack", &eq])).is_err(),
                "expected --out= rejection for {bad_out:?}"
            );
        }
        Ok(())
    }

    #[test]
    fn parse_args_validates_attest_paths_and_key_aliases() {
        let pk = "a".repeat(64);
        for bad_path in [
            " untrimmed.sig",
            "-flag.sig",
            "bad\x1b.sig",
            "bad\u{202E}.sig",
            r"dir/sub\a.sig",
            "dir/",
            r"dir\",
            ".",
            "..",
            "dir/out:ads",
            "dir/out.",
            "dir/sub /a.sig",
            "CON.sig",
            "dir/COM0.hex",
            r"dir\NUL",
        ] {
            for argv in [
                s(&["--pack", "--sign-key-file", "k.hex", "--sig-out", bad_path]),
                s(&[
                    "--pack",
                    "--sign-key-file",
                    "k.hex",
                    &format!("--sig-out={bad_path}"),
                ]),
                s(&["--pack", "--out", "a.spk", "--sign-key-file", bad_path]),
                s(&[
                    "--pack",
                    "--out",
                    "a.spk",
                    &format!("--sign-key-file={bad_path}"),
                ]),
                s(&["--verify-pack", "--pubkey", &pk, "--sig", bad_path]),
                s(&[
                    "--verify-pack",
                    "--pubkey",
                    &pk,
                    &format!("--sig={bad_path}"),
                ]),
            ] {
                assert!(
                    parse_args(&argv).is_err(),
                    "expected rejection for {argv:?}"
                );
            }
        }

        for alias_argv in [
            s(&["--pack", "--out", "k.hex", "--sign-key-file", "./k.hex"]),
            s(&["--pack", "--sign-key-file", "k.hex", "--sig-out", "./k.hex"]),
            s(&["--pack", "--out", "a.spk", "--sign-key-file", "./a.spk.sig"]),
        ] {
            assert!(
                parse_args(&alias_argv).is_err(),
                "expected key-alias rejection for {alias_argv:?}"
            );
        }
    }
}
