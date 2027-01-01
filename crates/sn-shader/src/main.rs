//! Pure-safe `--stdio` filter CLI for `sn-shader`.

use std::ffi::OsString;
use std::io::{self, Read, Write};
use std::path::{Component, Path};
use std::process::ExitCode;

use sn_shader::compile_source;
use sn_shader::envelope::{encode_diagnostic_json, encode_envelope_json};
use sn_shader::scrub::{has_control_or_invisible, scrub_terminal_text};
use sn_shader::types::{
    DEFAULT_TIMEOUT_MS, DiagnosticCode, MAX_SOURCE_BYTES, MAX_TIMEOUT_MS, ProfileTier,
    ShaderDiagnostic, ShaderTarget,
};

const MAX_CLI_ARGS: usize = 64;
const MAX_CLI_ARG_BYTES: usize = 4_096;
const MAX_STDERR_SANITIZE_BYTES: usize = 8 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OutputFormat {
    Text,
    Json,
}

#[derive(Debug, PartialEq, Eq)]
struct CliArgs {
    stdio: bool,
    target: ShaderTarget,
    profile: ProfileTier,
    format: OutputFormat,
    timeout_ms: u32,
    file_label: String,
    help: bool,
}

fn sanitize_stderr(raw: &str) -> String {
    scrub_terminal_text(raw, MAX_STDERR_SANITIZE_BYTES)
}

fn collect_cli_args<I: IntoIterator<Item = OsString>>(raw: I) -> Result<Vec<String>, String> {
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

fn main() -> ExitCode {
    let raw_args = match collect_cli_args(std::env::args_os().skip(1)) {
        Ok(a) => a,
        Err(msg) => {
            let _ = writeln!(io::stderr(), "error: {}", sanitize_stderr(&msg));
            return ExitCode::from(1);
        }
    };
    let args = match parse_args(&raw_args) {
        Ok(a) => a,
        Err(msg) => {
            let _ = writeln!(io::stderr(), "error: {}", sanitize_stderr(&msg));
            return ExitCode::from(1);
        }
    };

    if args.help {
        print_help();
        return ExitCode::SUCCESS;
    }

    if !args.stdio {
        let _ = writeln!(io::stderr(), "error: --stdio is required in Phase 1");
        return ExitCode::from(1);
    }

    let raw = match read_bounded_stdin(MAX_SOURCE_BYTES + 1) {
        Ok(bytes) => bytes,
        Err(err) => {
            let _ = writeln!(
                io::stderr(),
                "error: {}",
                sanitize_stderr(&format!("failed to read stdin: {err}"))
            );
            return ExitCode::from(1);
        }
    };

    if raw.len() > MAX_SOURCE_BYTES {
        let diag = ShaderDiagnostic::bounded(
            args.file_label,
            1,
            1,
            DiagnosticCode::Size,
            MAX_SOURCE_BYTES as u64,
            raw.len() as u64,
            "source exceeds maximum byte limit",
        );
        emit_diagnostic(args.format, &diag);
        return ExitCode::from(2);
    }

    let source = match std::str::from_utf8(&raw) {
        Ok(s) => s,
        Err(err) => {
            let diag = ShaderDiagnostic::simple(
                args.file_label,
                1,
                1,
                DiagnosticCode::Parse,
                format!("invalid UTF-8 input: {err}"),
            );
            emit_diagnostic(args.format, &diag);
            return ExitCode::from(2);
        }
    };

    match compile_source(
        &args.file_label,
        source,
        args.profile,
        args.target,
        args.timeout_ms,
    ) {
        Ok(env) => {
            let mut stdout = io::stdout().lock();
            let result = match args.format {
                OutputFormat::Json => writeln!(stdout, "{}", encode_envelope_json(&env)),
                OutputFormat::Text => {
                    if let Some(text) = &env.payload_utf8 {
                        stdout.write_all(text.as_bytes())
                    } else if let Some(b64) = &env.payload_b64 {
                        writeln!(stdout, "{b64}")
                    } else {
                        Ok(())
                    }
                }
            };
            if let Err(err) = result {
                let _ = writeln!(
                    io::stderr(),
                    "error: {}",
                    sanitize_stderr(&format!("failed to write stdout: {err}"))
                );
                return ExitCode::from(1);
            }
            ExitCode::SUCCESS
        }
        Err(err) => {
            emit_diagnostic(args.format, &err.diagnostic);
            let code = u8::try_from(err.exit_code).unwrap_or(2);
            ExitCode::from(code)
        }
    }
}

fn read_bounded_stdin(limit: usize) -> io::Result<Vec<u8>> {
    let mut buf = Vec::new();
    let stdin = io::stdin();
    let handle = stdin.lock();
    handle.take(limit as u64).read_to_end(&mut buf)?;
    Ok(buf)
}

fn emit_diagnostic(format: OutputFormat, diag: &ShaderDiagnostic) {
    let mut stderr = io::stderr().lock();
    let _ = match format {
        OutputFormat::Json => writeln!(stderr, "{}", encode_diagnostic_json(diag)),
        OutputFormat::Text => writeln!(stderr, "{}", sanitize_stderr(&diag.to_string())),
    };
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

fn validate_file_label(raw: &str) -> Result<String, String> {
    if raw.trim().is_empty()
        || raw != raw.trim()
        || raw.starts_with('-')
        || raw.len() > MAX_CLI_ARG_BYTES
        || has_control_or_invisible(raw)
    {
        return Err(
            "invalid --file value: empty, untrimmed, flag-like, oversized, or disallowed characters"
                .to_owned(),
        );
    }
    for comp in Path::new(raw).components() {
        if let Component::Normal(os) = comp {
            let Some(seg) = os.to_str() else {
                return Err("invalid --file value: non-UTF-8 path segment".to_owned());
            };
            if seg.split(['/', '\\']).any(|sub| {
                sub.contains(':')
                    || sub.ends_with(' ')
                    || (sub.ends_with('.') && sub != "." && sub != "..")
                    || is_windows_reserved_device_name(sub)
            }) {
                return Err(format!(
                    "invalid --file value '{}': unsafe path segment",
                    sanitize_stderr(raw)
                ));
            }
        }
    }
    Ok(raw.to_owned())
}

fn set_once<T>(slot: &mut Option<T>, flag: &str, value: T) -> Result<(), String> {
    if slot.is_some() {
        return Err(format!("duplicate {flag} argument"));
    }
    *slot = Some(value);
    Ok(())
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

fn parse_args(args: &[String]) -> Result<CliArgs, String> {
    if args.len() > MAX_CLI_ARGS {
        return Err(format!("too many arguments (max {MAX_CLI_ARGS})"));
    }
    let mut stdio = false;
    let mut help = false;
    let mut target: Option<ShaderTarget> = None;
    let mut profile: Option<ProfileTier> = None;
    let mut format: Option<OutputFormat> = None;
    let mut timeout_ms: Option<u32> = None;
    let mut file_label: Option<String> = None;

    let mut i = 0usize;
    while i < args.len() {
        let arg = args[i].as_str();
        match arg {
            "--stdio" => {
                if stdio {
                    return Err("duplicate --stdio argument".to_owned());
                }
                stdio = true;
            }
            "--help" | "-h" => {
                if args.len() != 1 {
                    return Err(format!("unexpected arguments with '{arg}'"));
                }
                help = true;
            }
            "--target" => {
                i += 1;
                let val = next_slice_value(args, i, "--target")?;
                parse_target_value(&mut target, val)?;
            }
            "--profile" => {
                i += 1;
                let val = next_slice_value(args, i, "--profile")?;
                parse_profile_value(&mut profile, val)?;
            }
            "--format" => {
                i += 1;
                let val = next_slice_value(args, i, "--format")?;
                parse_format_value(&mut format, val)?;
            }
            "--timeout-ms" => {
                i += 1;
                let val = next_slice_value(args, i, "--timeout-ms")?;
                parse_timeout_value(&mut timeout_ms, val)?;
            }
            "--file" => {
                i += 1;
                let val = next_slice_value(args, i, "--file")?;
                let validated = validate_file_label(val)?;
                set_once(&mut file_label, "--file", validated)?;
            }
            other => {
                if let Some(val) = other.strip_prefix("--target=") {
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

    Ok(CliArgs {
        stdio,
        target: target.unwrap_or(ShaderTarget::Wgsl),
        profile: profile.unwrap_or(ProfileTier::Layer0BgV1),
        format: format.unwrap_or(OutputFormat::Json),
        timeout_ms: timeout_ms.unwrap_or(DEFAULT_TIMEOUT_MS),
        file_label: file_label.unwrap_or_else(|| "<stdin>".to_owned()),
        help,
    })
}

fn next_slice_value<'a>(args: &'a [String], idx: usize, flag: &str) -> Result<&'a str, String> {
    args.get(idx)
        .map(String::as_str)
        .ok_or_else(|| format!("missing value for {flag}"))
}

fn print_help() {
    println!(
        "sn-shader — isolated pure-safe WGSL verifier and offline naga filter\n\
         \n\
         Usage:\n\
         \tsn-shader --stdio [--target <msl|hlsl|spv|wgsl>] [--profile <layer0_bg_v1|builtin_post_fx_v1>] [--format <text|json>] [--timeout-ms <u32>] [--file <label>]\n\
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
    fn parse_args_rejects_duplicates_signed_timeouts_extra_help_and_unsafe_files()
    -> Result<(), String> {
        let eq = parse_args(&s(&[
            "--stdio",
            "--target=msl",
            "--profile=builtin_post_fx_v1",
            "--format=text",
            "--timeout-ms=0",
            "--file=shaders/bg.wgsl",
        ]))?;
        assert!(eq.stdio);
        assert_eq!(eq.target, ShaderTarget::Msl);
        assert_eq!(eq.profile, ProfileTier::BuiltinPostFxV1);
        assert_eq!(eq.format, OutputFormat::Text);
        assert_eq!(eq.timeout_ms, 0);
        assert_eq!(eq.file_label, "shaders/bg.wgsl");

        for bad in [
            s(&["--stdio", "--stdio"]),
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
}
