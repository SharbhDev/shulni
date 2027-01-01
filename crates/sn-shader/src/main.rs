//! Pure-safe `--stdio` filter CLI for `sn-shader`.

use std::io::{self, Read, Write};
use std::process::ExitCode;

use sn_shader::compile_source;
use sn_shader::envelope::{encode_diagnostic_json, encode_envelope_json};
use sn_shader::types::{
    DEFAULT_TIMEOUT_MS, DiagnosticCode, MAX_SOURCE_BYTES, MAX_TIMEOUT_MS, ProfileTier,
    ShaderDiagnostic, ShaderTarget,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum OutputFormat {
    Text,
    Json,
}

struct CliArgs {
    stdio: bool,
    target: ShaderTarget,
    profile: ProfileTier,
    format: OutputFormat,
    timeout_ms: u32,
    file_label: String,
    help: bool,
}

fn main() -> ExitCode {
    let args = match parse_args(std::env::args().skip(1)) {
        Ok(a) => a,
        Err(msg) => {
            let _ = writeln!(io::stderr(), "error: {msg}");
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
            let _ = writeln!(io::stderr(), "error: failed to read stdin: {err}");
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
                let _ = writeln!(io::stderr(), "error: failed to write stdout: {err}");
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
        OutputFormat::Text => writeln!(stderr, "{}", sanitize_terminal(&diag.to_string())),
    };
}

fn sanitize_terminal(input: &str) -> String {
    input
        .chars()
        .map(|c| {
            if c.is_control()
                || matches!(
                    c,
                    '\u{00AD}'
                        | '\u{034F}'
                        | '\u{061C}'
                        | '\u{180E}'
                        | '\u{200B}'..='\u{200F}'
                        | '\u{2028}'..='\u{202F}'
                        | '\u{2060}'..='\u{206F}'
                        | '\u{FE00}'..='\u{FE0F}'
                        | '\u{FEFF}'
                )
            {
                '?'
            } else {
                c
            }
        })
        .collect()
}

fn parse_args(mut iter: impl Iterator<Item = String>) -> Result<CliArgs, String> {
    let mut args = CliArgs {
        stdio: false,
        target: ShaderTarget::Wgsl,
        profile: ProfileTier::Layer0BgV1,
        format: OutputFormat::Json,
        timeout_ms: DEFAULT_TIMEOUT_MS,
        file_label: "<stdin>".to_owned(),
        help: false,
    };

    while let Some(flag) = iter.next() {
        match flag.as_str() {
            "--stdio" => args.stdio = true,
            "--help" | "-h" => args.help = true,
            "--target" => {
                let raw = next_value(&mut iter, "--target")?;
                args.target = ShaderTarget::parse_cli(&raw)
                    .ok_or_else(|| format!("invalid --target '{raw}'"))?;
            }
            "--profile" => {
                let raw = next_value(&mut iter, "--profile")?;
                args.profile = ProfileTier::parse_cli(&raw)
                    .ok_or_else(|| format!("invalid --profile '{raw}'"))?;
            }
            "--format" => {
                let raw = next_value(&mut iter, "--format")?;
                args.format = match raw.as_str() {
                    "text" => OutputFormat::Text,
                    "json" => OutputFormat::Json,
                    _ => return Err(format!("invalid --format '{raw}'")),
                };
            }
            "--timeout-ms" => {
                let raw = next_value(&mut iter, "--timeout-ms")?;
                let parsed = raw
                    .parse::<u32>()
                    .map_err(|_| format!("invalid --timeout-ms '{raw}'"))?;
                if parsed > MAX_TIMEOUT_MS {
                    return Err(format!(
                        "--timeout-ms '{parsed}' exceeds maximum {MAX_TIMEOUT_MS}"
                    ));
                }
                args.timeout_ms = parsed;
            }
            "--file" => {
                let raw = next_value(&mut iter, "--file")?;
                args.file_label = sanitize_terminal(&raw);
            }
            other => return Err(format!("unknown argument '{other}'")),
        }
    }

    Ok(args)
}

fn next_value(iter: &mut impl Iterator<Item = String>, flag: &str) -> Result<String, String> {
    iter.next()
        .ok_or_else(|| format!("missing value for {flag}"))
}

fn print_help() {
    println!(
        "sn-shader — isolated pure-safe WGSL verifier and offline naga filter\n\
         \n\
         Usage:\n\
         \tsn-shader --stdio [--target <msl|hlsl|spv|wgsl>] [--profile <layer0_bg_v1|builtin_post_fx_v1>] [--format <text|json>] [--timeout-ms <u32>]\n\
         \n\
         Exit codes: 0 ok, 1 cli/io error, 2 verify fail, 3 emit fail, 124 timeout"
    );
}
