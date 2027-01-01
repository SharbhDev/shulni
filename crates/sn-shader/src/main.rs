//! Pure-safe `--stdio`, `--pack`, and `--verify-pack` CLI for `sn-shader`.

mod cli_args;
mod cli_io;

use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use sn_shader::compile_source;
use sn_shader::envelope::{encode_diagnostic_json, encode_envelope_json};
use sn_shader::frontend_sn::lower_sn_to_wgsl;
use sn_shader::pack::{
    MAX_PACK_BYTES, build_shader_pack_with_label, decode_hex_32, encode_hex_64,
    encode_pack_summary_json, sign_shader_pack, verify_shader_pack, verify_shader_pack_signature,
    zeroize_bytes_safe,
};
use sn_shader::types::{DiagnosticCode, MAX_SOURCE_BYTES, ShaderDiagnostic};

use crate::cli_args::{
    CliArgs, OutputFormat, RunMode, SourceLang, collect_cli_args, parse_args, print_help,
};
use crate::cli_io::{
    SigReadError, read_seed_file_strict, read_sig_file_strict, sanitize_stderr,
    write_file_atomic_no_symlink,
};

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

    match args.mode {
        Some(RunMode::Stdio) => run_stdio(&args),
        Some(RunMode::Pack) => run_pack(&args),
        Some(RunMode::VerifyPack) => run_verify_pack(&args),
        None => {
            let _ = writeln!(
                io::stderr(),
                "error: specify one of --stdio, --pack, or --verify-pack"
            );
            ExitCode::from(1)
        }
    }
}

fn prepare_wgsl_source(args: &CliArgs, raw_source: String) -> Result<String, ExitCode> {
    match args.lang {
        SourceLang::Wgsl => Ok(raw_source),
        SourceLang::Sn => lower_sn_to_wgsl(&args.file_label, &raw_source).map_err(|err| {
            emit_diagnostic(args.format, &err.diagnostic);
            ExitCode::from(u8::try_from(err.exit_code).unwrap_or(2))
        }),
    }
}

fn run_stdio(args: &CliArgs) -> ExitCode {
    let raw_source = match read_bounded_utf8_stdin(args) {
        Ok(s) => s,
        Err(code) => return code,
    };
    let source = match prepare_wgsl_source(args, raw_source) {
        Ok(s) => s,
        Err(code) => return code,
    };

    match compile_source(
        &args.file_label,
        &source,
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
            ExitCode::from(u8::try_from(err.exit_code).unwrap_or(2))
        }
    }
}

fn run_pack(args: &CliArgs) -> ExitCode {
    let raw_source = match read_bounded_utf8_stdin(args) {
        Ok(s) => s,
        Err(code) => return code,
    };
    let source = match prepare_wgsl_source(args, raw_source) {
        Ok(s) => s,
        Err(code) => return code,
    };

    let pack_bytes = match build_shader_pack_with_label(
        &args.file_label,
        &source,
        args.profile,
        args.timeout_ms,
    ) {
        Ok(bytes) => bytes,
        Err(err) => {
            emit_diagnostic(args.format, &err.diagnostic);
            return ExitCode::from(u8::try_from(err.exit_code).unwrap_or(2));
        }
    };

    let sig_bundle = if let Some(key_path) = &args.sign_key_file {
        let Some(sig_dest) = resolve_sig_out(args) else {
            let _ = writeln!(
                io::stderr(),
                "error: --sign-key-file requires --out or --sig-out"
            );
            return ExitCode::from(1);
        };
        let mut seed = match read_seed_file_strict(key_path) {
            Ok(s) => s,
            Err(msg) => {
                let _ = writeln!(io::stderr(), "error: {}", sanitize_stderr(&msg));
                return ExitCode::from(1);
            }
        };
        let sig_res = sign_shader_pack(&pack_bytes, &seed);
        zeroize_bytes_safe(&mut seed);
        let sig = match sig_res {
            Ok(s) => s,
            Err(err) => {
                emit_diagnostic(args.format, &err.diagnostic);
                return ExitCode::from(u8::try_from(err.exit_code).unwrap_or(2));
            }
        };
        Some((sig_dest, encode_hex_64(&sig)))
    } else {
        None
    };

    if let Some(out_path) = &args.out_path {
        if let Err(msg) = write_file_atomic_no_symlink(out_path, &pack_bytes) {
            let _ = writeln!(io::stderr(), "error: {}", sanitize_stderr(&msg));
            return ExitCode::from(1);
        }
    } else {
        let mut stdout = io::stdout().lock();
        if let Err(err) = stdout.write_all(&pack_bytes) {
            let _ = writeln!(
                io::stderr(),
                "error: {}",
                sanitize_stderr(&format!("failed to write stdout: {err}"))
            );
            return ExitCode::from(1);
        }
    }

    if let Some((sig_dest, sig_hex)) = sig_bundle
        && let Err(msg) = write_file_atomic_no_symlink(&sig_dest, sig_hex.as_bytes())
    {
        if let Some(out_path) = &args.out_path {
            crate::cli_io::remove_regular_if_not_symlink(out_path);
        }
        let _ = writeln!(io::stderr(), "error: {}", sanitize_stderr(&msg));
        return ExitCode::from(1);
    }
    ExitCode::SUCCESS
}

fn resolve_sig_out(args: &CliArgs) -> Option<PathBuf> {
    if let Some(p) = &args.sig_out {
        return Some(p.clone());
    }
    args.out_path.as_ref().map(|out_path| {
        let mut os = out_path.as_os_str().to_os_string();
        os.push(".sig");
        PathBuf::from(os)
    })
}

fn run_verify_pack(args: &CliArgs) -> ExitCode {
    let limit = MAX_PACK_BYTES.saturating_add(1);
    let raw = match read_bounded_stdin(limit) {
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

    if raw.len() > MAX_PACK_BYTES {
        let diag = ShaderDiagnostic::bounded(
            args.file_label.clone(),
            1,
            1,
            DiagnosticCode::Size,
            MAX_PACK_BYTES as u64,
            raw.len() as u64,
            "shader pack exceeds maximum byte limit",
        );
        emit_diagnostic(args.format, &diag);
        return ExitCode::from(2);
    }

    let verified = match (&args.pubkey_hex, &args.sig_path) {
        (Some(pk_hex), Some(sig_path)) => {
            let pubkey = match decode_hex_32(pk_hex) {
                Ok(pk) => pk,
                Err(msg) => {
                    let diag = ShaderDiagnostic::simple(
                        args.file_label.clone(),
                        1,
                        1,
                        DiagnosticCode::Parse,
                        format!("invalid --pubkey: {msg}"),
                    );
                    emit_diagnostic(args.format, &diag);
                    return ExitCode::from(2);
                }
            };
            let sig = match read_sig_file_strict(sig_path) {
                Ok(s) => s,
                Err(SigReadError::Io(msg)) => {
                    let _ = writeln!(io::stderr(), "error: {}", sanitize_stderr(&msg));
                    return ExitCode::from(1);
                }
                Err(SigReadError::Format(msg)) => {
                    let diag = ShaderDiagnostic::simple(
                        args.file_label.clone(),
                        1,
                        1,
                        DiagnosticCode::Parse,
                        msg,
                    );
                    emit_diagnostic(args.format, &diag);
                    return ExitCode::from(2);
                }
            };
            verify_shader_pack_signature(&raw, &pubkey, &sig)
        }
        _ => verify_shader_pack(&raw),
    };

    match verified {
        Ok(pack) => {
            let mut stdout = io::stdout().lock();
            if let Err(err) = writeln!(stdout, "{}", encode_pack_summary_json(&pack)) {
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
            ExitCode::from(u8::try_from(err.exit_code).unwrap_or(2))
        }
    }
}

fn read_bounded_utf8_stdin(args: &CliArgs) -> Result<String, ExitCode> {
    let limit = MAX_SOURCE_BYTES.saturating_add(1);
    let raw = read_bounded_stdin(limit).map_err(|err| {
        let _ = writeln!(
            io::stderr(),
            "error: {}",
            sanitize_stderr(&format!("failed to read stdin: {err}"))
        );
        ExitCode::from(1)
    })?;

    if raw.len() > MAX_SOURCE_BYTES {
        let diag = ShaderDiagnostic::bounded(
            args.file_label.clone(),
            1,
            1,
            DiagnosticCode::Size,
            MAX_SOURCE_BYTES as u64,
            raw.len() as u64,
            "source exceeds maximum byte limit",
        );
        emit_diagnostic(args.format, &diag);
        return Err(ExitCode::from(2));
    }

    String::from_utf8(raw).map_err(|err| {
        let diag = ShaderDiagnostic::simple(
            args.file_label.clone(),
            1,
            1,
            DiagnosticCode::Parse,
            format!("invalid UTF-8 input: {err}"),
        );
        emit_diagnostic(args.format, &diag);
        ExitCode::from(2)
    })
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
