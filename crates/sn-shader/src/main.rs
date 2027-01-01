//! Pure-safe `--stdio`, `--pack`, and `--verify-pack` CLI for `sn-shader`.

use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

use sn_shader::compile_source;
use sn_shader::envelope::{encode_diagnostic_json, encode_envelope_json};
use sn_shader::pack::{
    MAX_PACK_BYTES, build_shader_pack_with_label, encode_pack_summary_json, verify_shader_pack,
};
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RunMode {
    Stdio,
    Pack,
    VerifyPack,
}

#[derive(Debug, PartialEq, Eq)]
struct CliArgs {
    mode: Option<RunMode>,
    target: ShaderTarget,
    profile: ProfileTier,
    format: OutputFormat,
    timeout_ms: u32,
    file_label: String,
    out_path: Option<PathBuf>,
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

fn run_stdio(args: &CliArgs) -> ExitCode {
    let source = match read_bounded_utf8_stdin(args) {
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
    let source = match read_bounded_utf8_stdin(args) {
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

    if let Some(out_path) = &args.out_path {
        if let Err(msg) = write_file_atomic_no_symlink(out_path, &pack_bytes) {
            let _ = writeln!(io::stderr(), "error: {}", sanitize_stderr(&msg));
            return ExitCode::from(1);
        }
        return ExitCode::SUCCESS;
    }

    let mut stdout = io::stdout().lock();
    if let Err(err) = stdout.write_all(&pack_bytes) {
        let _ = writeln!(
            io::stderr(),
            "error: {}",
            sanitize_stderr(&format!("failed to write stdout: {err}"))
        );
        return ExitCode::from(1);
    }
    ExitCode::SUCCESS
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

    match verify_shader_pack(&raw) {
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

fn is_symlink_or_reparse(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt as _;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
        meta.file_type().is_symlink()
            || (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0
    }
    #[cfg(not(windows))]
    {
        meta.file_type().is_symlink()
    }
}

#[cfg(unix)]
const fn unix_o_nofollow() -> i32 {
    #[cfg(any(
        target_os = "macos",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly",
        target_os = "ios"
    ))]
    {
        0x0100
    }
    #[cfg(all(
        target_os = "linux",
        any(
            target_arch = "aarch64",
            target_arch = "arm",
            target_arch = "powerpc",
            target_arch = "powerpc64"
        )
    ))]
    {
        0o100000
    }
    #[cfg(all(
        target_os = "linux",
        not(any(
            target_arch = "aarch64",
            target_arch = "arm",
            target_arch = "powerpc",
            target_arch = "powerpc64"
        ))
    ))]
    {
        0o400000
    }
    #[cfg(not(any(
        target_os = "macos",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly",
        target_os = "ios",
        target_os = "linux"
    )))]
    {
        compile_error!("unsupported unix target: add the fcntl.h O_NOFOLLOW value")
    }
}

#[cfg(unix)]
const fn unix_o_nonblock() -> i32 {
    #[cfg(any(
        target_os = "macos",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly",
        target_os = "ios"
    ))]
    {
        0x0004
    }
    #[cfg(all(
        target_os = "linux",
        not(any(
            target_arch = "mips",
            target_arch = "mips64",
            target_arch = "sparc",
            target_arch = "sparc64"
        ))
    ))]
    {
        // Linux include/uapi/asm-generic/fcntl.h: O_NONBLOCK = 04000 (0x0800).
        0o4000
    }
    #[cfg(all(target_os = "linux", any(target_arch = "mips", target_arch = "mips64")))]
    {
        0x0080
    }
    #[cfg(all(
        target_os = "linux",
        any(target_arch = "sparc", target_arch = "sparc64")
    ))]
    {
        0x4000
    }
    #[cfg(not(any(
        target_os = "macos",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly",
        target_os = "ios",
        target_os = "linux"
    )))]
    {
        compile_error!("unsupported unix target: add the fcntl.h O_NONBLOCK value")
    }
}

fn inspect_existing_target(path: &Path, display: &str) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            if is_symlink_or_reparse(&meta) {
                return Err(format!("refusing to write symlink target '{display}'"));
            }
            if !meta.file_type().is_file() {
                return Err(format!("refusing to write non-regular target '{display}'"));
            }
            Ok(())
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(format!(
            "failed to inspect output path '{display}': {}",
            sanitize_stderr(&err.to_string())
        )),
    }
}

fn write_file_atomic_no_symlink(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if path.as_os_str().is_empty() {
        return Err("output path must not be empty".to_owned());
    }
    let display = sanitize_stderr(&path.display().to_string());
    inspect_existing_target(path, &display)?;

    let parent = match path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    };
    reject_symlink_ancestors(parent, &display)?;

    let pid = std::process::id();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());

    let mut temp_path: Option<PathBuf> = None;
    let mut temp_file: Option<fs::File> = None;
    for attempt in 0u32..16 {
        let candidate = parent.join(format!(".sn-shader-tmp-{pid}-{nanos}-{attempt}"));
        let mut opts = OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt as _;
            opts.mode(0o600)
                .custom_flags(unix_o_nofollow() | unix_o_nonblock());
        }
        match opts.open(&candidate) {
            Ok(file) => {
                temp_path = Some(candidate);
                temp_file = Some(file);
                break;
            }
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(err) => {
                return Err(format!(
                    "failed to create temp file for '{display}': {}",
                    sanitize_stderr(&err.to_string())
                ));
            }
        }
    }

    let (tmp_path, mut file) = match (temp_path, temp_file) {
        (Some(p), Some(f)) => (p, f),
        _ => {
            return Err(format!(
                "failed to allocate unique temp file for '{display}'"
            ));
        }
    };

    let fmeta = match file.metadata() {
        Ok(m) => m,
        Err(err) => {
            drop(file);
            let _ = fs::remove_file(&tmp_path);
            return Err(format!(
                "failed to inspect temp file for '{display}': {}",
                sanitize_stderr(&err.to_string())
            ));
        }
    };
    if is_symlink_or_reparse(&fmeta) || !fmeta.file_type().is_file() {
        drop(file);
        let _ = fs::remove_file(&tmp_path);
        return Err(format!("refusing non-regular temp file for '{display}'"));
    }

    let write_res = file
        .write_all(bytes)
        .and_then(|()| file.flush())
        .and_then(|()| file.sync_all());
    drop(file);
    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(format!(
            "failed to write temp file for '{display}': {}",
            sanitize_stderr(&err.to_string())
        ));
    }

    if let Err(err) = inspect_existing_target(path, &display) {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }

    if let Err(err) = fs::rename(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(format!(
            "failed to rename temp file to '{display}': {}",
            sanitize_stderr(&err.to_string())
        ));
    }
    Ok(())
}

fn reject_symlink_ancestors(parent: &Path, display: &str) -> Result<(), String> {
    let mut current = PathBuf::new();
    for component in parent.components() {
        current.push(component);
        if matches!(component, Component::Prefix(_) | Component::RootDir) {
            continue;
        }
        let meta = match fs::symlink_metadata(&current) {
            Ok(m) => m,
            Err(err) => {
                return Err(format!(
                    "failed to inspect parent path for '{display}': {}",
                    sanitize_stderr(&err.to_string())
                ));
            }
        };
        if is_symlink_or_reparse(&meta) {
            if !is_macos_system_root_symlink(&current) {
                return Err(format!(
                    "refusing symlink ancestor in output path '{display}'"
                ));
            }
        } else if !meta.file_type().is_dir() {
            return Err(format!(
                "output parent ancestor is not a directory for '{display}'"
            ));
        }
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn is_macos_system_root_symlink(path: &Path) -> bool {
    let expected = match path.as_os_str().to_str() {
        Some("/tmp") => "private/tmp",
        Some("/var") => "private/var",
        Some("/etc") => "private/etc",
        _ => return false,
    };
    matches!(
        fs::read_link(path).ok().and_then(|t| t.to_str().map(str::to_owned)),
        Some(target) if target == expected || target == format!("/{expected}")
    )
}

#[cfg(not(target_os = "macos"))]
fn is_macos_system_root_symlink(_path: &Path) -> bool {
    false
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

fn validate_out_path(raw: &str) -> Result<PathBuf, String> {
    validate_path_segments("--out", raw)?;
    if raw.ends_with(['/', '\\'])
        || Path::new(raw).file_name().is_none()
        || matches!(
            raw.rsplit(['/', '\\']).next(),
            None | Some("") | Some(".") | Some("..")
        )
    {
        return Err(format!(
            "invalid --out value '{}': expected a file path",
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

fn set_mode(slot: &mut Option<RunMode>, next: RunMode) -> Result<(), String> {
    if slot.is_some() {
        return Err("specify only one of --stdio, --pack, or --verify-pack".to_owned());
    }
    *slot = Some(next);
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
    let mut mode: Option<RunMode> = None;
    let mut help = false;
    let mut target: Option<ShaderTarget> = None;
    let mut profile: Option<ProfileTier> = None;
    let mut format: Option<OutputFormat> = None;
    let mut timeout_ms: Option<u32> = None;
    let mut file_label: Option<String> = None;
    let mut out_path: Option<PathBuf> = None;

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
            "--out" => {
                i += 1;
                let val = next_slice_value(args, i, "--out")?;
                let validated = validate_out_path(val)?;
                set_once(&mut out_path, "--out", validated)?;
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
                if let Some(val) = other.strip_prefix("--out=") {
                    let validated = validate_out_path(val)?;
                    set_once(&mut out_path, "--out", validated)?;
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

    if out_path.is_some() && !help && mode != Some(RunMode::Pack) {
        return Err("--out is valid only with --pack".to_owned());
    }

    Ok(CliArgs {
        mode,
        target: target.unwrap_or(ShaderTarget::Wgsl),
        profile: profile.unwrap_or(ProfileTier::Layer0BgV1),
        format: format.unwrap_or(OutputFormat::Json),
        timeout_ms: timeout_ms.unwrap_or(DEFAULT_TIMEOUT_MS),
        file_label: file_label.unwrap_or_else(|| "<stdin>".to_owned()),
        out_path,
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
         \tsn-shader --pack [--profile <layer0_bg_v1|builtin_post_fx_v1>] [--out <path>] [--timeout-ms <u32>] [--file <label>]\n\
         \tsn-shader --verify-pack\n\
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
        assert_eq!(eq.mode, Some(RunMode::Stdio));
        assert_eq!(eq.target, ShaderTarget::Msl);
        assert_eq!(eq.profile, ProfileTier::BuiltinPostFxV1);
        assert_eq!(eq.format, OutputFormat::Text);
        assert_eq!(eq.timeout_ms, 0);
        assert_eq!(eq.file_label, "shaders/bg.wgsl");

        for bad in [
            s(&["--stdio", "--stdio"]),
            s(&["--stdio", "--pack"]),
            s(&["--stdio", "--verify-pack"]),
            s(&["--stdio", "--out", "a.spk"]),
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

    #[cfg(unix)]
    #[test]
    fn is_symlink_or_reparse_distinguishes_regular_dir_and_symlink() -> Result<(), String> {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir =
            std::env::temp_dir().join(format!("sn-shader-reparse-{}-{nanos}", std::process::id()));
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let file = dir.join("reg.spk");
        let link = dir.join("link.spk");
        fs::write(&file, b"ok").map_err(|e| e.to_string())?;
        std::os::unix::fs::symlink(&file, &link).map_err(|e| e.to_string())?;
        let ok_dir =
            !is_symlink_or_reparse(&fs::symlink_metadata(&dir).map_err(|e| e.to_string())?);
        let ok_file =
            !is_symlink_or_reparse(&fs::symlink_metadata(&file).map_err(|e| e.to_string())?);
        let ok_link =
            is_symlink_or_reparse(&fs::symlink_metadata(&link).map_err(|e| e.to_string())?);
        let _ = fs::remove_dir_all(&dir);
        assert!(ok_dir && ok_file && ok_link);
        Ok(())
    }

    #[test]
    fn write_file_atomic_no_symlink_rejects_directory_target() {
        let dir =
            std::env::temp_dir().join(format!("sn-shader-unit-dir-target-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        assert!(fs::create_dir_all(&dir).is_ok());
        let err = write_file_atomic_no_symlink(&dir, b"pack");
        let _ = fs::remove_dir_all(&dir);
        assert!(matches!(err, Err(msg) if msg.contains("non-regular target")));
    }
}
