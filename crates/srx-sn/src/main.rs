//! `srx-sn` CLI (`specs/sn.md` §6). Exit codes: 0 pass, 1 compile error, 2 stale CAS, 3 I/O error.

use srx_sn::{
    CompileConfig, c11, cas, check_source_with_config, dce, depot, dwarf, fn_handles_from_source,
    frontend, graph, guide, inspect, ir, mcp, pkg, repomap, wasm, worker,
};
use std::env;
use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

const MAX_SN_FILE_BYTES: u64 = 16 * 1024 * 1024;
const MAX_MAP_DIR_ENTRIES: usize = 4096;
const MAX_BATCH_MANIFEST_OPS: usize = 256;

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
        // Linux arch/{arm,arm64,powerpc}/include/uapi/asm/fcntl.h: O_NOFOLLOW = 0100000 (0x8000).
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
        // Linux include/uapi/asm-generic/fcntl.h: O_NOFOLLOW = 0400000 (0x20000).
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
        compile_error!("unsupported unix target: add the fcntl.h O_NOFOLLOW and O_NONBLOCK values")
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
        compile_error!("unsupported unix target: add the fcntl.h O_NOFOLLOW and O_NONBLOCK values")
    }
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

fn is_real_dir(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| !is_symlink_or_reparse(&m) && m.file_type().is_dir())
}

fn is_real_file(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| !is_symlink_or_reparse(&m) && m.file_type().is_file())
}

fn reject_symlink_or_nonfile(path: &Path) -> Result<(), io::Error> {
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            if is_symlink_or_reparse(&meta) || !meta.file_type().is_file() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "path must be a regular non-symlink file",
                ));
            }
            Ok(())
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err),
    }
}

fn is_system_root_symlink(path: &Path) -> bool {
    #[cfg(target_os = "macos")]
    {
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
    {
        let _ = path;
        false
    }
}

fn check_safe_ancestors_nofollow(dir: &Path) -> Result<(), io::Error> {
    for ancestor in dir.ancestors() {
        if ancestor.as_os_str().is_empty() || is_system_root_symlink(ancestor) {
            continue;
        }
        match fs::symlink_metadata(ancestor) {
            Ok(meta) => {
                if is_symlink_or_reparse(&meta) || !meta.file_type().is_dir() {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "ancestor directory must be a regular non-symlink directory",
                    ));
                }
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound => continue,
            Err(err) => return Err(err),
        }
    }
    Ok(())
}

fn read_regular_utf8_capped(path: &Path, max_bytes: u64) -> Result<String, io::Error> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        check_safe_ancestors_nofollow(parent)?;
    }
    let meta = fs::symlink_metadata(path)?;
    if is_symlink_or_reparse(&meta) || !meta.file_type().is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "path must be a regular non-symlink file",
        ));
    }
    if meta.len() > max_bytes {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("file exceeds {max_bytes} byte limit"),
        ));
    }
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(unix_o_nofollow() | unix_o_nonblock());
    }
    let file = opts.open(path)?;
    let fmeta = file.metadata()?;
    if is_symlink_or_reparse(&fmeta) || !fmeta.file_type().is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "path is not a regular file",
        ));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.dev() != fmeta.dev() || meta.ino() != fmeta.ino() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "file changed identity while opening",
            ));
        }
    }
    if fmeta.len() > max_bytes {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("file exceeds {max_bytes} byte limit"),
        ));
    }
    let mut buf = Vec::new();
    file.take(max_bytes.saturating_add(1))
        .read_to_end(&mut buf)?;
    if (buf.len() as u64) > max_bytes {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("file exceeds {max_bytes} byte limit"),
        ));
    }
    String::from_utf8(buf).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

fn verify_parent_dir_nofollow(parent: &Path) -> Result<(), io::Error> {
    check_safe_ancestors_nofollow(parent)?;
    let pmeta = fs::symlink_metadata(parent)?;
    if is_symlink_or_reparse(&pmeta) || !pmeta.file_type().is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "output parent directory must be a regular non-symlink directory",
        ));
    }
    Ok(())
}

fn write_atomic_nofollow(path: &Path, bytes: &[u8]) -> Result<(), io::Error> {
    static TMP_SEQ: AtomicU64 = AtomicU64::new(0);
    reject_symlink_or_nonfile(path)?;
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    verify_parent_dir_nofollow(parent)?;
    let fname = path.file_name().and_then(|n| n.to_str()).unwrap_or("sn");
    let pid = std::process::id();
    let mut opened = None;
    for _ in 0..64u32 {
        let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp = parent.join(format!(".{fname}.tmp.{pid}.{seq}"));
        let mut opts = OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600)
                .custom_flags(unix_o_nofollow() | unix_o_nonblock());
        }
        match opts.open(&tmp) {
            Ok(file) => {
                opened = Some((tmp, file));
                break;
            }
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(err),
        }
    }
    let Some((tmp, mut file)) = opened else {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "failed allocating unique temp output file",
        ));
    };
    let fmeta = match file.metadata() {
        Ok(m) => m,
        Err(err) => {
            drop(file);
            let _ = fs::remove_file(&tmp);
            return Err(err);
        }
    };
    if is_symlink_or_reparse(&fmeta) || !fmeta.file_type().is_file() {
        drop(file);
        let _ = fs::remove_file(&tmp);
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "temp output file is not a regular file",
        ));
    }
    if let Err(err) = file.write_all(bytes).and_then(|()| file.sync_all()) {
        drop(file);
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    drop(file);

    if let Err(err) = verify_parent_dir_nofollow(parent) {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    if let Err(err) = reject_symlink_or_nonfile(path) {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    if let Err(err) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    Ok(())
}

fn print_usage() {
    eprintln!("{}", srx_sn::catalog::usage_line());
}

fn collect_utf8_args<I: IntoIterator<Item = std::ffi::OsString>>(
    iter: I,
) -> Result<Vec<String>, (u8, String)> {
    let mut out = Vec::new();
    for raw in iter {
        let arg = raw
            .into_string()
            .map_err(|_| (3, "CLI argument is not valid UTF-8.".to_owned()))?;
        out.push(arg);
    }
    Ok(out)
}

fn sanitize_stderr_msg(raw: &str) -> String {
    inspect::scrub_and_strip_terminal_escapes(raw)
}

fn sanitize_single_line_field(raw: &str) -> String {
    inspect::scrub_and_strip_terminal_escapes(raw)
        .chars()
        .filter(|&c| !matches!(c, '\n' | '\r' | '\t'))
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SrxSnBackend {
    Default,
    RustExplicit,
    Shulni,
}

fn resolve_srx_sn_backend_from(val: Option<&str>) -> Result<SrxSnBackend, (u8, String)> {
    match val {
        None | Some("") => Ok(SrxSnBackend::Default),
        Some("rust") => Ok(SrxSnBackend::RustExplicit),
        Some("sn") => Ok(SrxSnBackend::Shulni),
        Some(other) => Err((
            3,
            format!(
                "Invalid SRX_SN_BACKEND value '{}' (expected 'rust' or 'sn').",
                sanitize_single_line_field(other)
            ),
        )),
    }
}

fn resolve_srx_sn_backend_var(
    val: Result<String, env::VarError>,
) -> Result<SrxSnBackend, (u8, String)> {
    match val {
        Ok(v) => resolve_srx_sn_backend_from(Some(&v)),
        Err(env::VarError::NotPresent) => Ok(SrxSnBackend::Default),
        Err(env::VarError::NotUnicode(_)) => Err((
            3,
            "Invalid SRX_SN_BACKEND value: must be valid UTF-8 (expected 'rust' or 'sn')."
                .to_owned(),
        )),
    }
}

fn run() -> Result<(), (u8, String)> {
    let args = collect_utf8_args(env::args_os().skip(1))?;
    let Some(cmd) = args.first().map(String::as_str) else {
        print_usage();
        return Err((3, "Missing subcommand.".to_owned()));
    };
    if matches!(cmd, "-h" | "--help" | "help") {
        print_usage();
        return Ok(());
    }
    match resolve_srx_sn_backend_var(env::var("SRX_SN_BACKEND"))? {
        SrxSnBackend::Default => {}
        SrxSnBackend::RustExplicit => {
            let _ = writeln!(
                io::stderr(),
                "warning: SRX_SN_BACKEND=rust is deprecated during ADR-0009 soak."
            );
        }
        SrxSnBackend::Shulni => {
            return Err((
                3,
                "SRX_SN_BACKEND=sn requires a Phase 2 Stage 2 .sn compiler binary (bootstrap/stage0/stage0_min.c not yet landed per ADR-0009)."
                    .to_owned(),
            ));
        }
    }
    let rest = &args[1..];
    match cmd {
        "fmt" => cmd_fmt(rest),
        "fix" => cmd_fix(rest),
        "check" => cmd_check(rest),
        "emit-c11" => cmd_emit_c11(rest),
        "emit-wasm" => cmd_emit_wasm(rest),
        "pkg-check" => cmd_pkg_check(rest),
        "pkg-lock" => cmd_pkg_lock(rest),
        "pkg-emit-c11" => cmd_pkg_emit_c11(rest),
        "pkg-emit-wasm" => cmd_pkg_emit_wasm(rest),
        "frontier-encode" => cmd_frontier_encode(rest),
        "frontier-decode" => cmd_frontier_decode(rest),
        "cas-index" => cmd_cas_index(rest),
        "cas-patch" => cmd_cas_patch(rest),
        "map-trap" => cmd_map_trap(rest),
        "stdlib-index" => cmd_stdlib_index(rest),
        "guide" => cmd_guide(rest),
        "inspect-wave" => cmd_inspect_wave(rest),
        "grammar-ebnf" => cmd_grammar_ebnf(rest),
        "graph" => cmd_graph(rest),
        "budget" => cmd_budget(rest),
        "fix-plan" => cmd_fix_plan(rest),
        "repo-map" => cmd_repo_map(rest),
        "mcp" => cmd_mcp(rest),
        "worker" => cmd_worker(rest),
        other => Err((3, format!("Unknown subcommand '{other}'."))),
    }
}

fn cmd_fmt(args: &[String]) -> Result<(), (u8, String)> {
    let mut check_only = false;
    let mut paths = Vec::new();
    for a in args {
        if a == "--check" {
            if check_only {
                return Err((3, "Duplicate fmt --check flag.".to_owned()));
            }
            check_only = true;
        } else if a.starts_with('-') {
            return Err((3, format!("Unknown fmt argument '{a}'.")));
        } else {
            paths.push(validate_cli_input_path_arg("fmt input path", a, false)?);
        }
    }
    if paths.is_empty() {
        return Err((3, "fmt requires at least one .sn path.".to_owned()));
    }
    for path in paths {
        let src = read_regular_utf8_capped(&path, MAX_SN_FILE_BYTES)
            .map_err(|e| (3, format!("Failed reading '{}': {e}", path.display())))?;
        let ast = frontend::parse_module(&path.display().to_string(), &src).map_err(|errs| {
            for d in &errs {
                eprintln!(
                    "{}:{}:{}: [{}] {}",
                    d.file,
                    d.span.line,
                    d.span.col,
                    d.code,
                    inspect::scrub_secret_text(&d.message)
                );
            }
            (1, "Parse failed.".to_owned())
        })?;
        let formatted = frontend::format_module(&ast);
        if check_only {
            if formatted != src {
                return Err((1, format!("Unformatted file: {}", path.display())));
            }
        } else if formatted != src {
            write_atomic_nofollow(&path, formatted.as_bytes())
                .map_err(|e| (3, format!("Failed writing '{}': {e}", path.display())))?;
        }
    }
    Ok(())
}

fn parse_profile(raw: &str) -> Result<ir::TargetProfile, (u8, String)> {
    match raw {
        "host" | "HostOsSlab" => Ok(ir::TargetProfile::HOST),
        "mcu" | "rp2350" | "McuStaticVault" | "McuRp2350" => Ok(ir::TargetProfile::MCU_RP2350),
        other => Err((
            3,
            format!("Unknown profile '{other}'. Expected 'host' or 'rp2350'."),
        )),
    }
}

fn parse_diag_cap_flag(
    flag: &str,
    args: &[String],
    i: &mut usize,
    cap: &mut cas::DiagCapConfig,
) -> Result<bool, (u8, String)> {
    match flag {
        "--no-diag-cap" => {
            *cap = cas::DiagCapConfig::UNLIMITED;
            Ok(true)
        }
        "--max-diagnostics" => {
            *i += 1;
            let Some(val) = args.get(*i) else {
                return Err((
                    3,
                    "--max-diagnostics requires a non-negative integer (0 = unlimited).".to_owned(),
                ));
            };
            let n = parse_strict_cli_usize("--max-diagnostics", val)?;
            cap.max_diagnostics = n;
            Ok(true)
        }
        other if other.starts_with("--max-diagnostics=") => {
            let val = other.strip_prefix("--max-diagnostics=").unwrap_or("");
            let n = parse_strict_cli_usize("--max-diagnostics", val)?;
            cap.max_diagnostics = n;
            Ok(true)
        }
        _ => Ok(false),
    }
}

fn format_fix_json_line(
    path_str: &str,
    applied: usize,
    skipped: usize,
    changed: bool,
    dry_run: bool,
) -> String {
    let escaped = inspect::json_escape(&inspect::scrub_secret_text(path_str));
    format!(
        "{{\"file\":\"{escaped}\",\"applied\":{applied},\"skipped\":{skipped},\"changed\":{changed},\"dry_run\":{dry_run}}}"
    )
}

fn cmd_fix(args: &[String]) -> Result<(), (u8, String)> {
    let mut dry_run = false;
    let mut json = false;
    let mut paths = Vec::new();
    for a in args {
        match a.as_str() {
            "--dry-run" => {
                if dry_run {
                    return Err((3, "Duplicate fix --dry-run flag.".to_owned()));
                }
                dry_run = true;
            }
            "--json" => {
                if json {
                    return Err((3, "Duplicate fix --json flag.".to_owned()));
                }
                json = true;
            }
            other if other.starts_with('-') => {
                return Err((3, format!("Unknown fix argument '{other}'.")));
            }
            p => paths.push(validate_cli_input_path_arg("fix input path", p, false)?),
        }
    }
    if paths.is_empty() {
        return Err((3, "fix requires at least one .sn path.".to_owned()));
    }
    for path in paths {
        let src = read_regular_utf8_capped(&path, MAX_SN_FILE_BYTES).map_err(|e| {
            (
                3,
                inspect::scrub_secret_text(&format!("Failed reading '{}': {e}", path.display())),
            )
        })?;
        let path_str = path.display().to_string();
        let (updated, applied, skipped) =
            inspect::apply_mechanical_fixes(&path_str, &src).map_err(|e| (1, e))?;
        let changed = updated != src;
        if changed && !dry_run {
            write_atomic_nofollow(&path, updated.as_bytes()).map_err(|e| {
                (
                    3,
                    inspect::scrub_secret_text(&format!(
                        "Failed writing '{}': {e}",
                        path.display()
                    )),
                )
            })?;
        }
        if json {
            println!(
                "{}",
                format_fix_json_line(&path_str, applied, skipped, changed, dry_run)
            );
        } else if changed {
            let verb = if dry_run { "Would apply" } else { "Applied" };
            eprintln!(
                "{verb} {applied} mechanical fix(es) to {} ({skipped} skipped).",
                path.display()
            );
        }
    }
    Ok(())
}

fn cmd_check(args: &[String]) -> Result<(), (u8, String)> {
    let mut json = false;
    let mut profile_set = false;
    let mut diag_cap = cas::DiagCapConfig::default();
    let mut config = CompileConfig::default();
    let mut paths = Vec::new();
    let mut i = 0usize;
    while i < args.len() {
        let arg = args[i].as_str();
        if parse_diag_cap_flag(arg, args, &mut i, &mut diag_cap)? {
            i += 1;
            continue;
        }
        match arg {
            "--json" => {
                if json {
                    return Err((3, "Duplicate check --json flag.".to_owned()));
                }
                json = true;
            }
            "--profile" => {
                if profile_set {
                    return Err((3, "Duplicate check --profile flag.".to_owned()));
                }
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err((3, "check --profile requires 'host' or 'rp2350'.".to_owned()));
                };
                config.target_profile = parse_profile(val)?;
                profile_set = true;
            }
            "--cache-dir" => {
                if config.cache_dir.is_some() {
                    return Err((3, "Duplicate check --cache-dir flag.".to_owned()));
                }
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err((3, "Missing value for --cache-dir.".to_owned()));
                };
                config.cache_dir = Some(validate_cli_path_arg(
                    "check --cache-dir",
                    val,
                    true,
                    false,
                )?);
            }
            other if other.starts_with('-') => {
                return Err((3, format!("Unknown check argument '{other}'.")));
            }
            p => paths.push(validate_cli_input_path_arg("check input path", p, false)?),
        }
        i += 1;
    }
    if paths.is_empty() {
        return Err((3, "check requires at least one .sn path.".to_owned()));
    }
    for path in paths {
        let start = Instant::now();
        let src = read_regular_utf8_capped(&path, MAX_SN_FILE_BYTES)
            .map_err(|e| (3, format!("Failed reading '{}': {e}", path.display())))?;
        let path_str = path.display().to_string();
        match check_source_with_config(&path_str, &src, &config) {
            Ok(module) => {
                if !json {
                    for w in &module.warnings {
                        eprintln!(
                            "{}:{}:{}: warning [{}] {}",
                            w.file, w.span.line, w.span.col, w.code, w.message
                        );
                    }
                }
            }
            Err(errs) => {
                let ms = u64::try_from(start.elapsed().as_millis()).unwrap_or(0);
                let handles = fn_handles_from_source(&path_str, &src);
                if json {
                    let pairs: Vec<(&frontend::Diagnostic, &str)> = errs
                        .iter()
                        .map(|d| {
                            let handle = handles
                                .get(&d.fn_name)
                                .map(String::as_str)
                                .unwrap_or("@file");
                            (d, handle)
                        })
                        .collect();
                    for line in cas::cap_diagnostics_jsonl(&pairs, 0, ms, diag_cap) {
                        println!("{line}");
                    }
                } else {
                    for d in &errs {
                        eprintln!(
                            "{}:{}:{}: [{}] {}",
                            d.file, d.span.line, d.span.col, d.code, d.message
                        );
                    }
                }
                return Err((1, format!("Check failed with {} error(s).", errs.len())));
            }
        }
    }
    Ok(())
}

fn parse_contract_mode(raw: &str) -> Result<c11::ContractMode, (u8, String)> {
    match raw {
        "erase" => Ok(c11::ContractMode::Erase),
        "trap" => Ok(c11::ContractMode::Trap),
        other => Err((
            3,
            format!("Unknown --contracts mode '{other}'. Expected 'erase' or 'trap'."),
        )),
    }
}

fn parse_trap_sink(raw: &str) -> Result<c11::TrapSink, (u8, String)> {
    match raw {
        "inline" => Ok(c11::TrapSink::Inline),
        "platform" => Ok(c11::TrapSink::Platform),
        other => Err((
            3,
            format!("Unknown --trap-sink mode '{other}'. Expected 'inline' or 'platform'."),
        )),
    }
}

fn parse_strict_u32_hex(raw: &str) -> Result<u32, (u8, String)> {
    let trimmed = raw.trim();
    let hex = trimmed
        .strip_prefix("0x")
        .or_else(|| trimmed.strip_prefix("0X"))
        .unwrap_or(trimmed);
    if hex.is_empty() || hex.len() > 8 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err((3, format!("Invalid 32-bit hex value '{raw}'.")));
    }
    u32::from_str_radix(hex, 16).map_err(|e| (3, format!("Invalid hex value '{raw}': {e}")))
}

fn format_cas_error(
    err: cas::CasError,
    epoch: u64,
    json: bool,
    diag_cap: cas::DiagCapConfig,
) -> (u8, String) {
    match err {
        cas::CasError::ContractLocked(mut violations) => {
            violations.sort_by(|a, b| {
                a.handle
                    .cmp(&b.handle)
                    .then_with(|| a.diag.code.cmp(&b.diag.code))
                    .then_with(|| a.diag.span.line.cmp(&b.diag.span.line))
                    .then_with(|| a.diag.span.col.cmp(&b.diag.span.col))
            });
            let pairs: Vec<(&frontend::Diagnostic, &str)> = violations
                .iter()
                .map(|v| (&v.diag, v.handle.as_str()))
                .collect();
            for line in cas::cap_diagnostics_jsonl(&pairs, epoch, 0, diag_cap) {
                println!("{line}");
            }
            let summary = if violations.len() == 1 {
                inspect::scrub_secret_text(&violations[0].diag.message)
            } else {
                format!(
                    "{} contract lock violation(s): {}",
                    violations.len(),
                    inspect::scrub_secret_text(&violations[0].diag.message)
                )
            };
            (2, summary)
        }
        cas::CasError::CandidateCheckFailed(errs) => {
            if json {
                let pairs: Vec<(&frontend::Diagnostic, &str)> =
                    errs.iter().map(|d| (d, "@file")).collect();
                for line in cas::cap_diagnostics_jsonl(&pairs, epoch, 0, diag_cap) {
                    println!("{line}");
                }
            } else {
                for d in &errs {
                    eprintln!(
                        "{}:{}:{}: [{}] {}",
                        d.file,
                        d.span.line,
                        d.span.col,
                        d.code,
                        inspect::scrub_secret_text(&d.message)
                    );
                }
            }
            (
                1,
                format!("Candidate check failed with {} error(s).", errs.len()),
            )
        }
        cas::CasError::StaleHandle(m)
        | cas::CasError::SplitRequired(m)
        | cas::CasError::OverlapSpan(m) => {
            let safe = inspect::scrub_secret_text(&m);
            if json {
                let code = if m.contains("max is") {
                    "CAS_SPLIT_REQUIRED"
                } else if m.contains("Overlapping") {
                    "CAS_OVERLAP"
                } else {
                    "CAS_STALE_HANDLE"
                };
                let fix_kind = if code == "CAS_SPLIT_REQUIRED" {
                    frontend::FixKind::SplitRequired
                } else {
                    frontend::FixKind::StaleHandle
                };
                let d = frontend::Diagnostic {
                    code: code.to_owned(),
                    file: String::new(),
                    span: frontend::Span::single(1, 1),
                    fn_name: String::new(),
                    message: safe.clone(),
                    fix_kind,
                    delta: String::new(),
                };
                println!("{}", cas::format_diagnostic_jsonl(&d, epoch, "@file", 0));
            }
            (2, safe)
        }
        cas::CasError::Io(m) | cas::CasError::LockFailed(m) => (3, inspect::scrub_secret_text(&m)),
    }
}

fn cmd_emit_c11(args: &[String]) -> Result<(), (u8, String)> {
    let mut out_dir: Option<PathBuf> = None;
    let mut abi_dir: Option<PathBuf> = None;
    let mut profile_set = false;
    let mut contracts_set = false;
    let mut config = CompileConfig::default();
    let mut contract_mode = c11::ContractMode::Erase;
    let mut trap_sink_override: Option<c11::TrapSink> = None;
    let mut emit_trap_shim = false;
    let mut debug_info = false;
    let mut paths = Vec::new();
    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--out-dir" => {
                if out_dir.is_some() {
                    return Err((3, "Duplicate emit-c11 --out-dir flag.".to_owned()));
                }
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err((
                        3,
                        "emit-c11 --out-dir requires a directory path.".to_owned(),
                    ));
                };
                out_dir = Some(validate_cli_path_arg(
                    "emit-c11 --out-dir",
                    val,
                    true,
                    false,
                )?);
            }
            "--abi-dir" => {
                if abi_dir.is_some() {
                    return Err((3, "Duplicate emit-c11 --abi-dir flag.".to_owned()));
                }
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err((
                        3,
                        "emit-c11 --abi-dir requires a directory path.".to_owned(),
                    ));
                };
                abi_dir = Some(validate_cli_path_arg(
                    "emit-c11 --abi-dir",
                    val,
                    true,
                    false,
                )?);
            }
            "--profile" => {
                if profile_set {
                    return Err((3, "Duplicate emit-c11 --profile flag.".to_owned()));
                }
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err((
                        3,
                        "emit-c11 --profile requires 'host' or 'rp2350'.".to_owned(),
                    ));
                };
                config.target_profile = parse_profile(val)?;
                profile_set = true;
            }
            "--contracts" => {
                if contracts_set {
                    return Err((3, "Duplicate emit-c11 --contracts flag.".to_owned()));
                }
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err((
                        3,
                        "emit-c11 --contracts requires 'erase' or 'trap'.".to_owned(),
                    ));
                };
                contract_mode = parse_contract_mode(val)?;
                contracts_set = true;
            }
            other if other.starts_with("--contracts=") => {
                if contracts_set {
                    return Err((3, "Duplicate emit-c11 --contracts flag.".to_owned()));
                }
                let val = other.strip_prefix("--contracts=").unwrap_or("");
                contract_mode = parse_contract_mode(val)?;
                contracts_set = true;
            }
            "--trap-sink" => {
                if trap_sink_override.is_some() {
                    return Err((3, "Duplicate emit-c11 --trap-sink flag.".to_owned()));
                }
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err((
                        3,
                        "emit-c11 --trap-sink requires 'inline' or 'platform'.".to_owned(),
                    ));
                };
                trap_sink_override = Some(parse_trap_sink(val)?);
            }
            other if other.starts_with("--trap-sink=") => {
                if trap_sink_override.is_some() {
                    return Err((3, "Duplicate emit-c11 --trap-sink flag.".to_owned()));
                }
                let val = other.strip_prefix("--trap-sink=").unwrap_or("");
                trap_sink_override = Some(parse_trap_sink(val)?);
            }
            "--emit-trap-shim" => {
                if emit_trap_shim {
                    return Err((3, "Duplicate emit-c11 --emit-trap-shim flag.".to_owned()));
                }
                emit_trap_shim = true;
            }
            "--debug-info" => {
                if debug_info {
                    return Err((3, "Duplicate emit-c11 --debug-info flag.".to_owned()));
                }
                debug_info = true;
            }
            other if other.starts_with('-') => {
                return Err((3, format!("Unknown emit-c11 argument '{other}'.")));
            }
            p => {
                if p.is_empty()
                    || p.len() > MAX_FRONTIER_PATH_ARG_BYTES
                    || has_worker_arg_control(p)
                {
                    return Err((3, "Invalid emit-c11 source path value.".to_owned()));
                }
                paths.push(PathBuf::from(p));
            }
        }
        i += 1;
    }
    let Some(out_dir) = out_dir else {
        return Err((3, "emit-c11 requires --out-dir <dir>.".to_owned()));
    };
    let Some(abi_dir) = abi_dir else {
        return Err((3, "emit-c11 requires --abi-dir <dir>.".to_owned()));
    };
    let trap_sink = trap_sink_override.unwrap_or(if config.target_profile.is_mcu() {
        c11::TrapSink::Platform
    } else {
        c11::TrapSink::Inline
    });
    let c11_opts = c11::C11Options {
        contract_mode,
        target_profile: config.target_profile,
        emit_line_directives: debug_info,
        emit_dwarf: debug_info,
        trap_sink,
        emit_trap_shim,
    };
    for path in paths {
        let src = read_regular_utf8_capped(&path, MAX_SN_FILE_BYTES)
            .map_err(|e| (3, format!("Failed reading '{}': {e}", path.display())))?;
        let module = check_source_with_config(&path.display().to_string(), &src, &config)
            .map_err(|_| (1, "Check failed before C11 emit.".to_owned()))?;
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("module");
        let artifacts = c11::emit_c11_with_options(&module, stem, c11_opts).map_err(|errs| {
            for d in &errs {
                eprintln!(
                    "{}:{}:{}: [{}] {}",
                    d.file,
                    d.span.line,
                    d.span.col,
                    d.code,
                    inspect::scrub_secret_text(&d.message)
                );
            }
            (1, "C11 emission rejected.".to_owned())
        })?;
        c11::write_artifacts(&artifacts, &out_dir, &abi_dir, stem).map_err(|e| (3, e))?;
    }
    Ok(())
}

fn cmd_pkg_check(args: &[String]) -> Result<(), (u8, String)> {
    let mut json = false;
    let mut locked = false;
    let mut profile_set = false;
    let mut strict_caps_flag_seen = false;
    let mut legacy_caps_flag_seen = false;
    let mut diag_cap = cas::DiagCapConfig::default();
    let mut config = CompileConfig::default();
    let mut manifest: Option<PathBuf> = None;
    let mut i = 0usize;
    while i < args.len() {
        let arg = args[i].as_str();
        if parse_diag_cap_flag(arg, args, &mut i, &mut diag_cap)? {
            i += 1;
            continue;
        }
        match arg {
            "--json" => {
                if json {
                    return Err((3, "Duplicate pkg-check --json flag.".to_owned()));
                }
                json = true;
            }
            "--locked" => {
                if locked {
                    return Err((3, "Duplicate pkg-check --locked flag.".to_owned()));
                }
                locked = true;
            }
            "--strict-caps" => {
                if strict_caps_flag_seen {
                    return Err((3, "Duplicate pkg-check --strict-caps flag.".to_owned()));
                }
                if legacy_caps_flag_seen {
                    return Err((
                        3,
                        "Cannot combine pkg-check --strict-caps with --legacy-permissive-caps."
                            .to_owned(),
                    ));
                }
                strict_caps_flag_seen = true;
                config.strict_caps = true;
            }
            "--legacy-permissive-caps" => {
                if legacy_caps_flag_seen {
                    return Err((
                        3,
                        "Duplicate pkg-check --legacy-permissive-caps flag.".to_owned(),
                    ));
                }
                if strict_caps_flag_seen {
                    return Err((
                        3,
                        "Cannot combine pkg-check --strict-caps with --legacy-permissive-caps."
                            .to_owned(),
                    ));
                }
                legacy_caps_flag_seen = true;
                config.strict_caps = false;
            }
            "--profile" => {
                if profile_set {
                    return Err((3, "Duplicate pkg-check --profile flag.".to_owned()));
                }
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err((
                        3,
                        "pkg-check --profile requires 'host' or 'rp2350'.".to_owned(),
                    ));
                };
                config.target_profile = parse_profile(val)?;
                profile_set = true;
            }
            "--cache-dir" => {
                if config.cache_dir.is_some() {
                    return Err((3, "Duplicate pkg-check --cache-dir flag.".to_owned()));
                }
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err((3, "Missing value for --cache-dir.".to_owned()));
                };
                config.cache_dir = Some(validate_cli_path_arg(
                    "pkg-check --cache-dir",
                    val,
                    true,
                    false,
                )?);
            }
            "--depot" => {
                if config.depot_dir.is_some() {
                    return Err((3, "Duplicate pkg-check --depot flag.".to_owned()));
                }
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err((3, "pkg-check --depot requires a directory path.".to_owned()));
                };
                config.depot_dir = Some(validate_cli_path_arg(
                    "pkg-check --depot",
                    val,
                    true,
                    false,
                )?);
            }
            other if other.starts_with("--depot=") => {
                if config.depot_dir.is_some() {
                    return Err((3, "Duplicate pkg-check --depot flag.".to_owned()));
                }
                let val = other.strip_prefix("--depot=").unwrap_or("");
                config.depot_dir = Some(validate_cli_path_arg(
                    "pkg-check --depot",
                    val,
                    true,
                    false,
                )?);
            }
            other if other.starts_with('-') => {
                return Err((3, format!("Unknown pkg-check argument '{other}'.")));
            }
            p => {
                if manifest.is_some() {
                    return Err((3, "pkg-check accepts exactly one sn.toml path.".to_owned()));
                }
                manifest = Some(validate_cli_path_arg(
                    "pkg-check manifest path",
                    p,
                    false,
                    false,
                )?);
            }
        }
        i += 1;
    }
    let Some(manifest_path) = manifest else {
        return Err((3, "pkg-check requires a sn.toml path.".to_owned()));
    };
    let start = Instant::now();
    let (loaded, ir) = pkg::check_package_with_config(&manifest_path, &config).map_err(|errs| {
        let ms = u64::try_from(start.elapsed().as_millis()).unwrap_or(0);
        let handles = pkg::fn_handles_for_package(&manifest_path);
        if json {
            let pairs: Vec<(&frontend::Diagnostic, &str)> = errs
                .iter()
                .map(|d| {
                    let handle = handles
                        .get(&d.fn_name)
                        .map(String::as_str)
                        .unwrap_or("@file");
                    (d, handle)
                })
                .collect();
            for line in cas::cap_diagnostics_jsonl(&pairs, 0, ms, diag_cap) {
                println!("{line}");
            }
        } else {
            for d in &errs {
                eprintln!(
                    "{}:{}:{}: [{}] {}",
                    d.file, d.span.line, d.span.col, d.code, d.message
                );
            }
        }
        (
            1,
            format!("Package check failed with {} error(s).", errs.len()),
        )
    })?;
    if !json {
        for w in &ir.warnings {
            eprintln!(
                "{}:{}:{}: warning [{}] {}",
                w.file, w.span.line, w.span.col, w.code, w.message
            );
        }
    }
    if locked {
        let lock_path = loaded.root_dir.join("sn.lock");
        let lock_raw = read_regular_utf8_capped(&lock_path, MAX_SN_FILE_BYTES)
            .map_err(|e| (3, format!("Failed reading '{}': {e}", lock_path.display())))?;
        pkg::verify_lockfile(&lock_raw, &loaded.lock).map_err(|e| (1, e))?;
    }
    Ok(())
}

const MAX_FRONTIER_PATH_ARG_BYTES: usize = 4096;

fn is_windows_reserved_stem(name: &str) -> bool {
    let trimmed = name.trim_end_matches([' ', '.']);
    let stem = trimmed
        .split('.')
        .next()
        .unwrap_or(trimmed)
        .trim_end_matches(' ');
    matches!(
        stem.to_ascii_uppercase().as_str(),
        "CON"
            | "CONIN$"
            | "CONOUT$"
            | "PRN"
            | "AUX"
            | "NUL"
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

fn validate_cli_path_arg(
    label: &str,
    raw: &str,
    reject_leading_dash: bool,
    reject_reserved_filename: bool,
) -> Result<PathBuf, (u8, String)> {
    if raw.trim().is_empty()
        || raw.len() > MAX_FRONTIER_PATH_ARG_BYTES
        || (reject_leading_dash && raw.trim_start().starts_with('-'))
        || has_worker_arg_control(raw)
    {
        return Err((3, format!("Invalid {label} value.")));
    }
    let path = PathBuf::from(raw);
    if path
        .components()
        .any(|c| matches!(c, std::path::Component::ParentDir))
        || path.components().any(|c| {
            matches!(
                c,
                std::path::Component::Normal(seg)
                    if seg
                        .to_str()
                        .is_some_and(|s| s.trim().is_empty() || is_windows_reserved_stem(s))
            )
        })
    {
        return Err((3, format!("Invalid {label} value.")));
    }
    if reject_reserved_filename && path.file_name().and_then(|n| n.to_str()).is_none() {
        return Err((3, format!("Invalid {label} value.")));
    }
    Ok(path)
}

fn validate_cli_input_path_arg(
    label: &str,
    raw: &str,
    reject_leading_dash: bool,
) -> Result<PathBuf, (u8, String)> {
    if raw.trim().is_empty()
        || raw.len() > MAX_FRONTIER_PATH_ARG_BYTES
        || (reject_leading_dash && raw.trim_start().starts_with('-'))
        || has_worker_arg_control(raw)
    {
        return Err((3, format!("Invalid {label} value.")));
    }
    let path = PathBuf::from(raw);
    if path.components().any(|c| {
        matches!(
            c,
            std::path::Component::Normal(seg)
                if seg
                    .to_str()
                    .is_some_and(|s| s.trim().is_empty() || is_windows_reserved_stem(s))
        )
    }) {
        return Err((3, format!("Invalid {label} value.")));
    }
    Ok(path)
}

fn validate_cli_value_arg(label: &str, raw: &str) -> Result<String, (u8, String)> {
    if raw.trim().is_empty()
        || raw.trim_start().starts_with('-')
        || raw.len() > MAX_FRONTIER_PATH_ARG_BYTES
        || has_worker_arg_control(raw)
    {
        return Err((3, format!("Invalid {label} value.")));
    }
    Ok(raw.to_owned())
}

fn parse_strict_cli_usize(flag: &str, val: &str) -> Result<usize, (u8, String)> {
    if val.is_empty()
        || !val.bytes().all(|b| b.is_ascii_digit())
        || (val.len() > 1 && val.starts_with('0'))
    {
        return Err((3, format!("Invalid {flag} value.")));
    }
    val.parse::<usize>()
        .map_err(|_| (3, format!("Invalid {flag} value.")))
}

fn parse_strict_cli_u64(flag: &str, val: &str) -> Result<u64, (u8, String)> {
    if val.is_empty()
        || !val.bytes().all(|b| b.is_ascii_digit())
        || (val.len() > 1 && val.starts_with('0'))
    {
        return Err((3, format!("Invalid {flag} value.")));
    }
    val.parse::<u64>()
        .map_err(|_| (3, format!("Invalid {flag} value.")))
}

fn parse_strict_cli_u32(flag: &str, val: &str) -> Result<u32, (u8, String)> {
    if val.is_empty()
        || !val.bytes().all(|b| b.is_ascii_digit())
        || (val.len() > 1 && val.starts_with('0'))
    {
        return Err((3, format!("Invalid {flag} value.")));
    }
    val.parse::<u32>()
        .map_err(|_| (3, format!("Invalid {flag} value.")))
}

fn validate_frontier_path_arg(
    label: &str,
    raw: &str,
    reject_leading_dash: bool,
) -> Result<PathBuf, (u8, String)> {
    validate_cli_path_arg(label, raw, reject_leading_dash, reject_leading_dash)
}

fn cmd_frontier_encode(args: &[String]) -> Result<(), (u8, String)> {
    let mut out_path: Option<PathBuf> = None;
    let mut in_path: Option<PathBuf> = None;
    let mut json = false;
    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--json" => {
                if json {
                    return Err((3, "Duplicate frontier-encode --json flag.".to_owned()));
                }
                json = true;
            }
            "--out" => {
                if out_path.is_some() {
                    return Err((3, "Duplicate frontier-encode --out flag.".to_owned()));
                }
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err((3, "frontier-encode --out requires a file path.".to_owned()));
                };
                out_path = Some(validate_frontier_path_arg("frontier --out", val, true)?);
            }
            other if other.starts_with("--out=") => {
                if out_path.is_some() {
                    return Err((3, "Duplicate frontier-encode --out flag.".to_owned()));
                }
                let val = other.strip_prefix("--out=").unwrap_or("");
                out_path = Some(validate_frontier_path_arg("frontier --out", val, true)?);
            }
            other if other.starts_with('-') => {
                return Err((3, format!("Unknown frontier-encode argument '{other}'.")));
            }
            p => {
                if in_path.is_some() {
                    return Err((
                        3,
                        "frontier-encode accepts exactly one waterline TOML path.".to_owned(),
                    ));
                }
                in_path = Some(validate_frontier_path_arg("frontier input path", p, false)?);
            }
        }
        i += 1;
    }
    let Some(path) = in_path else {
        return Err((
            3,
            "frontier-encode requires a waterline TOML path.".to_owned(),
        ));
    };
    let raw = read_regular_utf8_capped(&path, depot::SN_FRONTIER_WATERLINE_MAX_TOML_BYTES as u64)
        .map_err(|e| (3, format!("Failed reading '{}': {e}", path.display())))?;
    let waterline = depot::SnSyncFrontierWaterline::from_waterline_toml(&raw)
        .map_err(|e| (1, e.to_string()))?;
    let frames = waterline
        .encode_qr_frames()
        .map_err(|e| (1, e.to_string()))?;
    let rendered = if json {
        let frame_count_u8 = u8::try_from(frames.len())
            .map_err(|_| (1, "Frontier QR frame count exceeds u8 range.".to_owned()))?;
        let summary = waterline
            .summary_line(frame_count_u8, false, true)
            .map_err(|e| (1, e.to_string()))?;
        let ws = inspect::json_escape(&waterline.workspace_id);
        let head = inspect::json_escape(&waterline.repo_head_oid_hex);
        let crdt = inspect::json_escape(&waterline.crdt_frontier_blake3_hex);
        let summary_esc = inspect::json_escape(&summary);
        let signed = waterline.signature_hex.is_some();
        let frames_json = frames
            .iter()
            .map(|f| format!("\"{}\"", inspect::json_escape(f)))
            .collect::<Vec<_>>()
            .join(",");
        format!(
            "{{\"workspace_id\":\"{ws}\",\"repo_head_oid_hex\":\"{head}\",\"crdt_frontier_blake3_hex\":\"{crdt}\",\"created_unix_secs\":{},\"frame_count\":{},\"signed\":{signed},\"summary_line\":\"{summary_esc}\",\"frames\":[{frames_json}]}}\n",
            waterline.created_unix_secs,
            frames.len(),
        )
    } else {
        let mut out = frames.join("\n");
        out.push('\n');
        out
    };
    if let Some(dest) = out_path {
        write_atomic_nofollow(&dest, rendered.as_bytes())
            .map_err(|e| (3, format!("Failed writing '{}': {e}", dest.display())))?;
    } else {
        print!("{rendered}");
    }
    Ok(())
}

fn cmd_frontier_decode(args: &[String]) -> Result<(), (u8, String)> {
    const MAX_FRAMES_FILE_BYTES: u64 = 40 * 1024;
    let mut out_path: Option<PathBuf> = None;
    let mut in_path: Option<PathBuf> = None;
    let mut json = false;
    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--json" => {
                if json {
                    return Err((3, "Duplicate frontier-decode --json flag.".to_owned()));
                }
                json = true;
            }
            "--out" => {
                if out_path.is_some() {
                    return Err((3, "Duplicate frontier-decode --out flag.".to_owned()));
                }
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err((3, "frontier-decode --out requires a file path.".to_owned()));
                };
                out_path = Some(validate_frontier_path_arg("frontier --out", val, true)?);
            }
            other if other.starts_with("--out=") => {
                if out_path.is_some() {
                    return Err((3, "Duplicate frontier-decode --out flag.".to_owned()));
                }
                let val = other.strip_prefix("--out=").unwrap_or("");
                out_path = Some(validate_frontier_path_arg("frontier --out", val, true)?);
            }
            other if other.starts_with('-') => {
                return Err((3, format!("Unknown frontier-decode argument '{other}'.")));
            }
            p => {
                if in_path.is_some() {
                    return Err((
                        3,
                        "frontier-decode accepts exactly one frames file path.".to_owned(),
                    ));
                }
                in_path = Some(validate_frontier_path_arg("frontier input path", p, false)?);
            }
        }
        i += 1;
    }
    let Some(path) = in_path else {
        return Err((
            3,
            "frontier-decode requires a QR frames file path.".to_owned(),
        ));
    };
    let raw = read_regular_utf8_capped(&path, MAX_FRAMES_FILE_BYTES)
        .map_err(|e| (3, format!("Failed reading '{}': {e}", path.display())))?;
    if raw.chars().any(|c| {
        (c.is_control() && !matches!(c, '\n' | '\r'))
            || (!c.is_control() && is_forbidden_cli_char(c))
    }) {
        return Err((
            1,
            "Frontier QR frames file contains forbidden control or invisible characters."
                .to_owned(),
        ));
    }
    let max_frames = usize::from(depot::SN_FRONTIER_QR_MAX_FRAMES);
    let mut frames: Vec<String> = Vec::with_capacity(max_frames);
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if frames.len() >= max_frames {
            return Err((
                1,
                format!("Frontier QR frames file exceeds maximum of {max_frames} frames."),
            ));
        }
        frames.push(trimmed.to_owned());
    }
    let waterline = depot::SnSyncFrontierWaterline::decode_qr_frames(&frames)
        .map_err(|e| (1, e.to_string()))?;
    let waterline_toml = waterline
        .to_waterline_toml()
        .map_err(|e| (1, e.to_string()))?;
    let rendered = if json {
        let frame_count_u8 = u8::try_from(frames.len())
            .map_err(|_| (1, "Frontier QR frame count exceeds u8 range.".to_owned()))?;
        let summary = waterline
            .summary_line(frame_count_u8, false, true)
            .map_err(|e| (1, e.to_string()))?;
        let ws = inspect::json_escape(&waterline.workspace_id);
        let head = inspect::json_escape(&waterline.repo_head_oid_hex);
        let crdt = inspect::json_escape(&waterline.crdt_frontier_blake3_hex);
        let summary_esc = inspect::json_escape(&summary);
        let toml_esc = inspect::json_escape(&waterline_toml);
        let signed = waterline.signature_hex.is_some();
        format!(
            "{{\"workspace_id\":\"{ws}\",\"repo_head_oid_hex\":\"{head}\",\"crdt_frontier_blake3_hex\":\"{crdt}\",\"created_unix_secs\":{},\"frame_count\":{},\"signed\":{signed},\"summary_line\":\"{summary_esc}\",\"waterline_toml\":\"{toml_esc}\"}}\n",
            waterline.created_unix_secs,
            frames.len(),
        )
    } else {
        waterline_toml
    };
    if let Some(dest) = out_path {
        write_atomic_nofollow(&dest, rendered.as_bytes())
            .map_err(|e| (3, format!("Failed writing '{}': {e}", dest.display())))?;
    } else {
        print!("{rendered}");
    }
    Ok(())
}

fn cmd_pkg_lock(args: &[String]) -> Result<(), (u8, String)> {
    let mut check_only = false;
    let mut depot_dir: Option<PathBuf> = None;
    let mut manifest: Option<PathBuf> = None;
    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--check" => {
                if check_only {
                    return Err((3, "Duplicate pkg-lock --check flag.".to_owned()));
                }
                check_only = true;
            }
            "--depot" => {
                if depot_dir.is_some() {
                    return Err((3, "Duplicate pkg-lock --depot flag.".to_owned()));
                }
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err((3, "pkg-lock --depot requires a directory path.".to_owned()));
                };
                depot_dir = Some(validate_cli_path_arg("pkg-lock --depot", val, true, false)?);
            }
            other if other.starts_with("--depot=") => {
                if depot_dir.is_some() {
                    return Err((3, "Duplicate pkg-lock --depot flag.".to_owned()));
                }
                let val = other.strip_prefix("--depot=").unwrap_or("");
                depot_dir = Some(validate_cli_path_arg("pkg-lock --depot", val, true, false)?);
            }
            other if other.starts_with('-') => {
                return Err((3, format!("Unknown pkg-lock argument '{other}'.")));
            }
            p => {
                if manifest.is_some() {
                    return Err((3, "pkg-lock accepts exactly one sn.toml path.".to_owned()));
                }
                manifest = Some(validate_cli_path_arg(
                    "pkg-lock manifest path",
                    p,
                    false,
                    false,
                )?);
            }
        }
        i += 1;
    }
    let Some(manifest_path) = manifest else {
        return Err((3, "pkg-lock requires a sn.toml path.".to_owned()));
    };
    let loaded = pkg::load_package_with_depot(&manifest_path, depot_dir.as_deref(), false)
        .map_err(|errs| {
            for d in &errs {
                eprintln!(
                    "{}:{}:{}: [{}] {}",
                    d.file, d.span.line, d.span.col, d.code, d.message
                );
            }
            (1, "Package load failed before lock generation.".to_owned())
        })?;
    let lock_path = loaded.root_dir.join("sn.lock");
    if check_only {
        let existing = read_regular_utf8_capped(&lock_path, MAX_SN_FILE_BYTES)
            .map_err(|e| (3, format!("Failed reading '{}': {e}", lock_path.display())))?;
        pkg::verify_lockfile(&existing, &loaded.lock).map_err(|e| (1, e))?;
    } else {
        let rendered = pkg::render_lockfile(&loaded.lock);
        write_atomic_nofollow(&lock_path, rendered.as_bytes())
            .map_err(|e| (3, format!("Failed writing '{}': {e}", lock_path.display())))?;
    }
    Ok(())
}

fn cmd_pkg_emit_c11(args: &[String]) -> Result<(), (u8, String)> {
    let mut out_dir: Option<PathBuf> = None;
    let mut abi_dir: Option<PathBuf> = None;
    let mut locked = false;
    let mut profile_set = false;
    let mut contracts_set = false;
    let mut config = CompileConfig::default();
    let mut contract_mode = c11::ContractMode::Erase;
    let mut trap_sink_override: Option<c11::TrapSink> = None;
    let mut emit_trap_shim = false;
    let mut debug_info = false;
    let mut export_roots: Vec<String> = Vec::new();
    let mut manifest: Option<PathBuf> = None;
    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--out-dir" => {
                if out_dir.is_some() {
                    return Err((3, "Duplicate pkg-emit-c11 --out-dir flag.".to_owned()));
                }
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err((
                        3,
                        "pkg-emit-c11 --out-dir requires a directory path.".to_owned(),
                    ));
                };
                out_dir = Some(validate_cli_path_arg(
                    "pkg-emit-c11 --out-dir",
                    val,
                    true,
                    false,
                )?);
            }
            "--abi-dir" => {
                if abi_dir.is_some() {
                    return Err((3, "Duplicate pkg-emit-c11 --abi-dir flag.".to_owned()));
                }
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err((
                        3,
                        "pkg-emit-c11 --abi-dir requires a directory path.".to_owned(),
                    ));
                };
                abi_dir = Some(validate_cli_path_arg(
                    "pkg-emit-c11 --abi-dir",
                    val,
                    true,
                    false,
                )?);
            }
            "--locked" => {
                if locked {
                    return Err((3, "Duplicate pkg-emit-c11 --locked flag.".to_owned()));
                }
                locked = true;
            }
            "--profile" => {
                if profile_set {
                    return Err((3, "Duplicate pkg-emit-c11 --profile flag.".to_owned()));
                }
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err((
                        3,
                        "pkg-emit-c11 --profile requires 'host' or 'rp2350'.".to_owned(),
                    ));
                };
                config.target_profile = parse_profile(val)?;
                profile_set = true;
            }
            "--contracts" => {
                if contracts_set {
                    return Err((3, "Duplicate pkg-emit-c11 --contracts flag.".to_owned()));
                }
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err((
                        3,
                        "pkg-emit-c11 --contracts requires 'erase' or 'trap'.".to_owned(),
                    ));
                };
                contract_mode = parse_contract_mode(val)?;
                contracts_set = true;
            }
            other if other.starts_with("--contracts=") => {
                if contracts_set {
                    return Err((3, "Duplicate pkg-emit-c11 --contracts flag.".to_owned()));
                }
                let val = other.strip_prefix("--contracts=").unwrap_or("");
                contract_mode = parse_contract_mode(val)?;
                contracts_set = true;
            }
            "--trap-sink" => {
                if trap_sink_override.is_some() {
                    return Err((3, "Duplicate pkg-emit-c11 --trap-sink flag.".to_owned()));
                }
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err((
                        3,
                        "pkg-emit-c11 --trap-sink requires 'inline' or 'platform'.".to_owned(),
                    ));
                };
                trap_sink_override = Some(parse_trap_sink(val)?);
            }
            other if other.starts_with("--trap-sink=") => {
                if trap_sink_override.is_some() {
                    return Err((3, "Duplicate pkg-emit-c11 --trap-sink flag.".to_owned()));
                }
                let val = other.strip_prefix("--trap-sink=").unwrap_or("");
                trap_sink_override = Some(parse_trap_sink(val)?);
            }
            "--emit-trap-shim" => {
                if emit_trap_shim {
                    return Err((
                        3,
                        "Duplicate pkg-emit-c11 --emit-trap-shim flag.".to_owned(),
                    ));
                }
                emit_trap_shim = true;
            }
            "--debug-info" => {
                if debug_info {
                    return Err((3, "Duplicate pkg-emit-c11 --debug-info flag.".to_owned()));
                }
                debug_info = true;
            }
            "--export-roots" => {
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err((
                        3,
                        "pkg-emit-c11 --export-roots requires comma-separated fn names.".to_owned(),
                    ));
                };
                export_roots.extend(dce::parse_export_roots(val).map_err(|e| (3, e))?);
                if export_roots.len() > dce::MAX_EXPORT_ROOTS {
                    return Err((
                        3,
                        format!(
                            "--export-roots exceeds maximum root count ({}).",
                            dce::MAX_EXPORT_ROOTS
                        ),
                    ));
                }
            }
            other if other.starts_with("--export-roots=") => {
                let val = other.strip_prefix("--export-roots=").unwrap_or("");
                export_roots.extend(dce::parse_export_roots(val).map_err(|e| (3, e))?);
                if export_roots.len() > dce::MAX_EXPORT_ROOTS {
                    return Err((
                        3,
                        format!(
                            "--export-roots exceeds maximum root count ({}).",
                            dce::MAX_EXPORT_ROOTS
                        ),
                    ));
                }
            }
            "--depot" => {
                if config.depot_dir.is_some() {
                    return Err((3, "Duplicate pkg-emit-c11 --depot flag.".to_owned()));
                }
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err((
                        3,
                        "pkg-emit-c11 --depot requires a directory path.".to_owned(),
                    ));
                };
                config.depot_dir = Some(validate_cli_path_arg(
                    "pkg-emit-c11 --depot",
                    val,
                    true,
                    false,
                )?);
            }
            other if other.starts_with("--depot=") => {
                if config.depot_dir.is_some() {
                    return Err((3, "Duplicate pkg-emit-c11 --depot flag.".to_owned()));
                }
                let val = other.strip_prefix("--depot=").unwrap_or("");
                config.depot_dir = Some(validate_cli_path_arg(
                    "pkg-emit-c11 --depot",
                    val,
                    true,
                    false,
                )?);
            }
            other if other.starts_with('-') => {
                return Err((3, format!("Unknown pkg-emit-c11 argument '{other}'.")));
            }
            p => {
                if manifest.is_some() {
                    return Err((
                        3,
                        "pkg-emit-c11 accepts exactly one sn.toml path.".to_owned(),
                    ));
                }
                manifest = Some(validate_cli_path_arg(
                    "pkg-emit-c11 manifest path",
                    p,
                    false,
                    false,
                )?);
            }
        }
        i += 1;
    }
    let Some(manifest_path) = manifest else {
        return Err((3, "pkg-emit-c11 requires a sn.toml path.".to_owned()));
    };
    let Some(out_dir) = out_dir else {
        return Err((3, "pkg-emit-c11 requires --out-dir <dir>.".to_owned()));
    };
    let Some(abi_dir) = abi_dir else {
        return Err((3, "pkg-emit-c11 requires --abi-dir <dir>.".to_owned()));
    };
    let (loaded, ir) = pkg::check_package_with_config(&manifest_path, &config).map_err(|errs| {
        for d in &errs {
            eprintln!(
                "{}:{}:{}: [{}] {}",
                d.file,
                d.span.line,
                d.span.col,
                d.code,
                inspect::scrub_secret_text(&d.message)
            );
        }
        (1, "Package check failed before C11 emit.".to_owned())
    })?;
    if locked {
        let lock_path = loaded.root_dir.join("sn.lock");
        let lock_raw = read_regular_utf8_capped(&lock_path, MAX_SN_FILE_BYTES)
            .map_err(|e| (3, format!("Failed reading '{}': {e}", lock_path.display())))?;
        pkg::verify_lockfile(&lock_raw, &loaded.lock).map_err(|e| (1, e))?;
    }
    c11::check_pkg_module_tag_collisions(&loaded.modules).map_err(|errs| {
        for d in &errs {
            eprintln!(
                "{}:{}:{}: [{}] {}",
                d.file,
                d.span.line,
                d.span.col,
                d.code,
                inspect::scrub_secret_text(&d.message)
            );
        }
        (1, "Package module tag collision detected.".to_owned())
    })?;
    let stem = loaded.manifest.name.replace('-', "_");
    let trap_sink = trap_sink_override.unwrap_or(if config.target_profile.is_mcu() {
        c11::TrapSink::Platform
    } else {
        c11::TrapSink::Inline
    });
    let c11_opts = c11::C11Options {
        contract_mode,
        target_profile: config.target_profile,
        emit_line_directives: debug_info,
        emit_dwarf: debug_info,
        trap_sink,
        emit_trap_shim,
    };
    let ir = if export_roots.is_empty() {
        ir
    } else {
        dce::prune_unreachable_from_roots(&ir, &export_roots).map_err(|errs| {
            for d in &errs {
                eprintln!(
                    "{}:{}:{}: [{}] {}",
                    d.file,
                    d.span.line,
                    d.span.col,
                    d.code,
                    inspect::scrub_secret_text(&d.message)
                );
            }
            (1, "C11 DCE pruning failed.".to_owned())
        })?
    };
    let artifacts = c11::emit_c11_with_options(&ir, &stem, c11_opts).map_err(|errs| {
        for d in &errs {
            eprintln!(
                "{}:{}:{}: [{}] {}",
                d.file,
                d.span.line,
                d.span.col,
                d.code,
                inspect::scrub_secret_text(&d.message)
            );
        }
        (1, "C11 emission rejected.".to_owned())
    })?;
    c11::write_artifacts(&artifacts, &out_dir, &abi_dir, &stem).map_err(|e| (3, e))?;
    Ok(())
}

fn parse_wasm_preset(raw: &str) -> Result<wasm::HostPreset, (u8, String)> {
    match raw {
        "sbc-tight" => Ok(wasm::HostPreset::SbcTight),
        "desktop-cli" => Ok(wasm::HostPreset::DesktopCli),
        other => Err((
            3,
            format!("Unknown preset '{other}'. Expected 'sbc-tight' or 'desktop-cli'."),
        )),
    }
}

fn cmd_emit_wasm(args: &[String]) -> Result<(), (u8, String)> {
    let mut out_dir: Option<PathBuf> = None;
    let mut profile_set = false;
    let mut contracts_set = false;
    let mut preset_set = false;
    let mut config = CompileConfig::default();
    let mut contract_mode = c11::ContractMode::Erase;
    let mut host_preset = wasm::HostPreset::default();
    let mut debug_info = false;
    let mut export_roots: Vec<String> = Vec::new();
    let mut strip_export_prefix: Option<String> = None;
    let mut eval_v1 = false;
    let mut studio_v1 = false;
    let mut paths = Vec::new();
    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--out-dir" => {
                if out_dir.is_some() {
                    return Err((3, "Duplicate emit-wasm --out-dir flag.".to_owned()));
                }
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err((
                        3,
                        "emit-wasm --out-dir requires a directory path.".to_owned(),
                    ));
                };
                out_dir = Some(validate_cli_path_arg(
                    "emit-wasm --out-dir",
                    val,
                    true,
                    false,
                )?);
            }
            "--profile" => {
                if profile_set {
                    return Err((3, "Duplicate emit-wasm --profile flag.".to_owned()));
                }
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err((
                        3,
                        "emit-wasm --profile requires 'host' or 'rp2350'.".to_owned(),
                    ));
                };
                config.target_profile = parse_profile(val)?;
                profile_set = true;
            }
            "--contracts" => {
                if contracts_set {
                    return Err((3, "Duplicate emit-wasm --contracts flag.".to_owned()));
                }
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err((
                        3,
                        "emit-wasm --contracts requires 'erase' or 'trap'.".to_owned(),
                    ));
                };
                contract_mode = parse_contract_mode(val)?;
                contracts_set = true;
            }
            other if other.starts_with("--contracts=") => {
                if contracts_set {
                    return Err((3, "Duplicate emit-wasm --contracts flag.".to_owned()));
                }
                let val = other.strip_prefix("--contracts=").unwrap_or("");
                contract_mode = parse_contract_mode(val)?;
                contracts_set = true;
            }
            "--preset" => {
                if preset_set {
                    return Err((3, "Duplicate emit-wasm --preset flag.".to_owned()));
                }
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err((
                        3,
                        "emit-wasm --preset requires 'sbc-tight' or 'desktop-cli'.".to_owned(),
                    ));
                };
                host_preset = parse_wasm_preset(val)?;
                preset_set = true;
            }
            other if other.starts_with("--preset=") => {
                if preset_set {
                    return Err((3, "Duplicate emit-wasm --preset flag.".to_owned()));
                }
                let val = other.strip_prefix("--preset=").unwrap_or("");
                host_preset = parse_wasm_preset(val)?;
                preset_set = true;
            }
            "--debug-info" => {
                if debug_info {
                    return Err((3, "Duplicate emit-wasm --debug-info flag.".to_owned()));
                }
                debug_info = true;
            }
            "--eval-v1" => {
                if eval_v1 {
                    return Err((3, "Duplicate emit-wasm --eval-v1 flag.".to_owned()));
                }
                eval_v1 = true;
            }
            "--studio-v1" => {
                studio_v1 = true;
            }
            "--export-roots" => {
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err((
                        3,
                        "emit-wasm --export-roots requires comma-separated fn names.".to_owned(),
                    ));
                };
                export_roots.extend(dce::parse_export_roots(val).map_err(|e| (3, e))?);
                if export_roots.len() > dce::MAX_EXPORT_ROOTS {
                    return Err((
                        3,
                        format!(
                            "--export-roots exceeds maximum root count ({}).",
                            dce::MAX_EXPORT_ROOTS
                        ),
                    ));
                }
            }
            other if other.starts_with("--export-roots=") => {
                let val = other.strip_prefix("--export-roots=").unwrap_or("");
                export_roots.extend(dce::parse_export_roots(val).map_err(|e| (3, e))?);
                if export_roots.len() > dce::MAX_EXPORT_ROOTS {
                    return Err((
                        3,
                        format!(
                            "--export-roots exceeds maximum root count ({}).",
                            dce::MAX_EXPORT_ROOTS
                        ),
                    ));
                }
            }
            "--strip-export-prefix" => {
                if strip_export_prefix.is_some() {
                    return Err((
                        3,
                        "Duplicate emit-wasm --strip-export-prefix flag.".to_owned(),
                    ));
                }
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err((
                        3,
                        "emit-wasm --strip-export-prefix requires a prefix value.".to_owned(),
                    ));
                };
                strip_export_prefix =
                    Some(dce::parse_strip_export_prefix(val).map_err(|e| (3, e))?);
            }
            other if other.starts_with("--strip-export-prefix=") => {
                if strip_export_prefix.is_some() {
                    return Err((
                        3,
                        "Duplicate emit-wasm --strip-export-prefix flag.".to_owned(),
                    ));
                }
                let val = other.strip_prefix("--strip-export-prefix=").unwrap_or("");
                strip_export_prefix =
                    Some(dce::parse_strip_export_prefix(val).map_err(|e| (3, e))?);
            }
            other if other.starts_with('-') => {
                return Err((3, format!("Unknown emit-wasm argument '{other}'.")));
            }
            p => {
                if p.is_empty()
                    || p.len() > MAX_FRONTIER_PATH_ARG_BYTES
                    || has_worker_arg_control(p)
                {
                    return Err((3, "Invalid emit-wasm source path value.".to_owned()));
                }
                paths.push(PathBuf::from(p));
            }
        }
        i += 1;
    }
    let Some(out_dir) = out_dir else {
        return Err((3, "emit-wasm requires --out-dir <dir>.".to_owned()));
    };
    if paths.is_empty() {
        return Err((3, "emit-wasm requires at least one .sn path.".to_owned()));
    }
    let opts = wasm::WasmOptions {
        contract_mode,
        host_preset,
        emit_debug: debug_info,
        emit_eval_v1: eval_v1,
        emit_studio_v1: studio_v1,
    };
    for path in paths {
        let src = read_regular_utf8_capped(&path, MAX_SN_FILE_BYTES)
            .map_err(|e| (3, format!("Failed reading '{}': {e}", path.display())))?;
        let module = check_source_with_config(&path.display().to_string(), &src, &config)
            .map_err(|_| (1, "Check failed before WASM emit.".to_owned()))?;
        let module = if export_roots.is_empty() {
            module
        } else {
            dce::prune_unreachable_from_roots(&module, &export_roots).map_err(|errs| {
                for d in &errs {
                    eprintln!(
                        "{}:{}:{}: [{}] {}",
                        d.file,
                        d.span.line,
                        d.span.col,
                        d.code,
                        inspect::scrub_secret_text(&d.message)
                    );
                }
                (1, "WASM DCE pruning failed.".to_owned())
            })?
        };
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("module");
        let artifacts =
            wasm::emit_wasm_with_export_prefix(&module, stem, opts, strip_export_prefix.as_deref())
                .map_err(|errs| {
                    for d in &errs {
                        eprintln!(
                            "{}:{}:{}: [{}] {}",
                            d.file,
                            d.span.line,
                            d.span.col,
                            d.code,
                            inspect::scrub_secret_text(&d.message)
                        );
                    }
                    (1, "WASM emission rejected.".to_owned())
                })?;
        wasm::write_wasm_artifacts(&artifacts, &out_dir, stem).map_err(|e| (3, e))?;
    }
    Ok(())
}

fn cmd_pkg_emit_wasm(args: &[String]) -> Result<(), (u8, String)> {
    let mut out_dir: Option<PathBuf> = None;
    let mut locked = false;
    let mut profile_set = false;
    let mut contracts_set = false;
    let mut preset_set = false;
    let mut config = CompileConfig::default();
    let mut contract_mode = c11::ContractMode::Erase;
    let mut host_preset = wasm::HostPreset::default();
    let mut debug_info = false;
    let mut eval_v1 = false;
    let mut studio_v1 = false;
    let mut export_roots: Vec<String> = Vec::new();
    let mut strip_export_prefix: Option<String> = None;
    let mut manifest: Option<PathBuf> = None;
    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--out-dir" => {
                if out_dir.is_some() {
                    return Err((3, "Duplicate pkg-emit-wasm --out-dir flag.".to_owned()));
                }
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err((
                        3,
                        "pkg-emit-wasm --out-dir requires a directory path.".to_owned(),
                    ));
                };
                out_dir = Some(validate_cli_path_arg(
                    "pkg-emit-wasm --out-dir",
                    val,
                    true,
                    false,
                )?);
            }
            "--locked" => {
                if locked {
                    return Err((3, "Duplicate pkg-emit-wasm --locked flag.".to_owned()));
                }
                locked = true;
            }
            "--profile" => {
                if profile_set {
                    return Err((3, "Duplicate pkg-emit-wasm --profile flag.".to_owned()));
                }
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err((
                        3,
                        "pkg-emit-wasm --profile requires 'host' or 'rp2350'.".to_owned(),
                    ));
                };
                config.target_profile = parse_profile(val)?;
                profile_set = true;
            }
            "--contracts" => {
                if contracts_set {
                    return Err((3, "Duplicate pkg-emit-wasm --contracts flag.".to_owned()));
                }
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err((
                        3,
                        "pkg-emit-wasm --contracts requires 'erase' or 'trap'.".to_owned(),
                    ));
                };
                contract_mode = parse_contract_mode(val)?;
                contracts_set = true;
            }
            other if other.starts_with("--contracts=") => {
                if contracts_set {
                    return Err((3, "Duplicate pkg-emit-wasm --contracts flag.".to_owned()));
                }
                let val = other.strip_prefix("--contracts=").unwrap_or("");
                contract_mode = parse_contract_mode(val)?;
                contracts_set = true;
            }
            "--preset" => {
                if preset_set {
                    return Err((3, "Duplicate pkg-emit-wasm --preset flag.".to_owned()));
                }
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err((
                        3,
                        "pkg-emit-wasm --preset requires 'sbc-tight' or 'desktop-cli'.".to_owned(),
                    ));
                };
                host_preset = parse_wasm_preset(val)?;
                preset_set = true;
            }
            other if other.starts_with("--preset=") => {
                if preset_set {
                    return Err((3, "Duplicate pkg-emit-wasm --preset flag.".to_owned()));
                }
                let val = other.strip_prefix("--preset=").unwrap_or("");
                host_preset = parse_wasm_preset(val)?;
                preset_set = true;
            }
            "--debug-info" => {
                if debug_info {
                    return Err((3, "Duplicate pkg-emit-wasm --debug-info flag.".to_owned()));
                }
                debug_info = true;
            }
            "--eval-v1" => {
                if eval_v1 {
                    return Err((3, "Duplicate pkg-emit-wasm --eval-v1 flag.".to_owned()));
                }
                eval_v1 = true;
            }
            "--studio-v1" => {
                if studio_v1 {
                    return Err((3, "Duplicate pkg-emit-wasm --studio-v1 flag.".to_owned()));
                }
                studio_v1 = true;
            }
            "--export-roots" => {
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err((
                        3,
                        "pkg-emit-wasm --export-roots requires comma-separated fn names."
                            .to_owned(),
                    ));
                };
                export_roots.extend(dce::parse_export_roots(val).map_err(|e| (3, e))?);
                if export_roots.len() > dce::MAX_EXPORT_ROOTS {
                    return Err((
                        3,
                        format!(
                            "--export-roots exceeds maximum root count ({}).",
                            dce::MAX_EXPORT_ROOTS
                        ),
                    ));
                }
            }
            other if other.starts_with("--export-roots=") => {
                let val = other.strip_prefix("--export-roots=").unwrap_or("");
                export_roots.extend(dce::parse_export_roots(val).map_err(|e| (3, e))?);
                if export_roots.len() > dce::MAX_EXPORT_ROOTS {
                    return Err((
                        3,
                        format!(
                            "--export-roots exceeds maximum root count ({}).",
                            dce::MAX_EXPORT_ROOTS
                        ),
                    ));
                }
            }
            "--strip-export-prefix" => {
                if strip_export_prefix.is_some() {
                    return Err((
                        3,
                        "Duplicate pkg-emit-wasm --strip-export-prefix flag.".to_owned(),
                    ));
                }
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err((
                        3,
                        "pkg-emit-wasm --strip-export-prefix requires a prefix value.".to_owned(),
                    ));
                };
                strip_export_prefix =
                    Some(dce::parse_strip_export_prefix(val).map_err(|e| (3, e))?);
            }
            other if other.starts_with("--strip-export-prefix=") => {
                if strip_export_prefix.is_some() {
                    return Err((
                        3,
                        "Duplicate pkg-emit-wasm --strip-export-prefix flag.".to_owned(),
                    ));
                }
                let val = other.strip_prefix("--strip-export-prefix=").unwrap_or("");
                strip_export_prefix =
                    Some(dce::parse_strip_export_prefix(val).map_err(|e| (3, e))?);
            }
            "--depot" => {
                if config.depot_dir.is_some() {
                    return Err((3, "Duplicate pkg-emit-wasm --depot flag.".to_owned()));
                }
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err((
                        3,
                        "pkg-emit-wasm --depot requires a directory path.".to_owned(),
                    ));
                };
                config.depot_dir = Some(validate_cli_path_arg(
                    "pkg-emit-wasm --depot",
                    val,
                    true,
                    false,
                )?);
            }
            other if other.starts_with("--depot=") => {
                if config.depot_dir.is_some() {
                    return Err((3, "Duplicate pkg-emit-wasm --depot flag.".to_owned()));
                }
                let val = other.strip_prefix("--depot=").unwrap_or("");
                config.depot_dir = Some(validate_cli_path_arg(
                    "pkg-emit-wasm --depot",
                    val,
                    true,
                    false,
                )?);
            }
            other if other.starts_with('-') => {
                return Err((3, format!("Unknown pkg-emit-wasm argument '{other}'.")));
            }
            p => {
                if manifest.is_some() {
                    return Err((
                        3,
                        "pkg-emit-wasm accepts exactly one sn.toml path.".to_owned(),
                    ));
                }
                manifest = Some(validate_cli_path_arg(
                    "pkg-emit-wasm manifest path",
                    p,
                    false,
                    false,
                )?);
            }
        }
        i += 1;
    }
    let Some(manifest_path) = manifest else {
        return Err((3, "pkg-emit-wasm requires a sn.toml path.".to_owned()));
    };
    let Some(out_dir) = out_dir else {
        return Err((3, "pkg-emit-wasm requires --out-dir <dir>.".to_owned()));
    };
    let (loaded, ir) = pkg::check_package_with_config(&manifest_path, &config).map_err(|errs| {
        for d in &errs {
            eprintln!(
                "{}:{}:{}: [{}] {}",
                d.file,
                d.span.line,
                d.span.col,
                d.code,
                inspect::scrub_secret_text(&d.message)
            );
        }
        (1, "Package check failed before WASM emit.".to_owned())
    })?;
    if locked {
        let lock_path = loaded.root_dir.join("sn.lock");
        let lock_raw = read_regular_utf8_capped(&lock_path, MAX_SN_FILE_BYTES)
            .map_err(|e| (3, format!("Failed reading '{}': {e}", lock_path.display())))?;
        pkg::verify_lockfile(&lock_raw, &loaded.lock).map_err(|e| (1, e))?;
    }
    let stem = loaded.manifest.name.replace('-', "_");
    let opts = wasm::WasmOptions {
        contract_mode,
        host_preset,
        emit_debug: debug_info,
        emit_eval_v1: eval_v1,
        emit_studio_v1: studio_v1,
    };
    let ir = if export_roots.is_empty() {
        ir
    } else {
        dce::prune_unreachable_from_roots(&ir, &export_roots).map_err(|errs| {
            for d in &errs {
                eprintln!(
                    "{}:{}:{}: [{}] {}",
                    d.file,
                    d.span.line,
                    d.span.col,
                    d.code,
                    inspect::scrub_secret_text(&d.message)
                );
            }
            (1, "WASM DCE pruning failed.".to_owned())
        })?
    };
    let artifacts =
        wasm::emit_wasm_with_export_prefix(&ir, &stem, opts, strip_export_prefix.as_deref())
            .map_err(|errs| {
                for d in &errs {
                    eprintln!(
                        "{}:{}:{}: [{}] {}",
                        d.file,
                        d.span.line,
                        d.span.col,
                        d.code,
                        inspect::scrub_secret_text(&d.message)
                    );
                }
                (1, "WASM emission rejected.".to_owned())
            })?;
    wasm::write_wasm_artifacts(&artifacts, &out_dir, &stem).map_err(|e| (3, e))?;
    Ok(())
}

fn cmd_cas_index(args: &[String]) -> Result<(), (u8, String)> {
    let mut cache_dir = PathBuf::from("target/sn-cache");
    let mut cache_dir_set = false;
    let mut epoch = 0u64;
    let mut epoch_set = false;
    let mut profile_set = false;
    let mut config = CompileConfig::default();
    let mut paths = Vec::new();
    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--cache-dir" => {
                if cache_dir_set {
                    return Err((3, "Duplicate cas-index --cache-dir flag.".to_owned()));
                }
                i += 1;
                if let Some(p) = args.get(i) {
                    cache_dir = validate_cli_path_arg("cas-index --cache-dir", p, true, false)?;
                    cache_dir_set = true;
                } else {
                    return Err((3, "Missing value for --cache-dir.".to_owned()));
                }
            }
            "--epoch" => {
                if epoch_set {
                    return Err((3, "Duplicate cas-index --epoch flag.".to_owned()));
                }
                i += 1;
                if let Some(v) = args.get(i) {
                    epoch = parse_strict_cli_u64("cas-index --epoch", v)?;
                    epoch_set = true;
                } else {
                    return Err((3, "Missing value for --epoch.".to_owned()));
                }
            }
            "--profile" => {
                if profile_set {
                    return Err((3, "Duplicate cas-index --profile flag.".to_owned()));
                }
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err((
                        3,
                        "cas-index --profile requires 'host' or 'rp2350'.".to_owned(),
                    ));
                };
                config.target_profile = parse_profile(val)?;
                profile_set = true;
            }
            other if other.starts_with('-') => {
                return Err((3, format!("Unknown cas-index argument '{other}'.")));
            }
            p => paths.push(validate_cli_input_path_arg(
                "cas-index input path",
                p,
                false,
            )?),
        }
        i += 1;
    }
    if paths.is_empty() {
        return Err((3, "cas-index requires at least one .sn file.".to_owned()));
    }
    config.cache_dir = Some(cache_dir.clone());
    for path in paths {
        let src = read_regular_utf8_capped(&path, MAX_SN_FILE_BYTES)
            .map_err(|e| (3, format!("Failed reading '{}': {e}", path.display())))?;
        let module = check_source_with_config(&path.display().to_string(), &src, &config)
            .map_err(|_| (1, "Check failed before indexing.".to_owned()))?;
        let sidecar = cas::build_sidecar(&module, &src, epoch);
        cas::write_sidecar(&cache_dir, &sidecar, cas::MAX_CACHE_BYTES).map_err(|e| (3, e))?;
    }
    Ok(())
}

fn decode_hex_u16(bytes: &[u8], pos: &mut usize) -> Result<u16, String> {
    let end = pos
        .checked_add(4)
        .ok_or_else(|| "Truncated \\uXXXX escape in batch manifest.".to_owned())?;
    let slice = bytes
        .get(*pos..end)
        .ok_or_else(|| "Truncated \\uXXXX escape in batch manifest.".to_owned())?;
    let mut val = 0u16;
    for &b in slice {
        let digit = match b {
            b'0'..=b'9' => u16::from(b - b'0'),
            b'a'..=b'f' => u16::from(b - b'a' + 10),
            b'A'..=b'F' => u16::from(b - b'A' + 10),
            _ => return Err("Invalid hex digit in \\uXXXX escape in batch manifest.".to_owned()),
        };
        val = (val << 4) | digit;
    }
    *pos = end;
    Ok(val)
}

fn decode_unicode_escape(bytes: &[u8], pos: &mut usize) -> Result<char, String> {
    let first = decode_hex_u16(bytes, pos)?;
    if (0xD800..=0xDBFF).contains(&first) {
        let next_end = pos
            .checked_add(2)
            .ok_or_else(|| "Missing low UTF-16 surrogate in batch manifest.".to_owned())?;
        if bytes.get(*pos..next_end) != Some(b"\\u") {
            return Err("Missing low UTF-16 surrogate in batch manifest.".to_owned());
        }
        *pos = next_end;
        let second = decode_hex_u16(bytes, pos)?;
        if !(0xDC00..=0xDFFF).contains(&second) {
            return Err("Invalid low UTF-16 surrogate in batch manifest.".to_owned());
        }
        char::decode_utf16([first, second])
            .next()
            .ok_or_else(|| "Invalid UTF-16 surrogate pair in batch manifest.".to_owned())?
            .map_err(|_| "Invalid UTF-16 surrogate pair in batch manifest.".to_owned())
    } else if (0xDC00..=0xDFFF).contains(&first) {
        Err("Unpaired low UTF-16 surrogate in batch manifest.".to_owned())
    } else {
        char::from_u32(u32::from(first))
            .ok_or_else(|| "Invalid Unicode scalar in batch manifest.".to_owned())
    }
}

struct BatchJsonParser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> BatchJsonParser<'a> {
    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn bump(&mut self) -> Option<u8> {
        let b = self.peek()?;
        self.pos += 1;
        Some(b)
    }

    fn skip_ws(&mut self) {
        while let Some(b) = self.peek() {
            if matches!(b, b' ' | b'\t' | b'\r' | b'\n') {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn parse_string(&mut self) -> Result<String, String> {
        if self.bump() != Some(b'"') {
            return Err("Expected '\"' in batch manifest.".to_owned());
        }
        let mut out = Vec::new();
        while let Some(b) = self.bump() {
            match b {
                b'"' => {
                    return String::from_utf8(out)
                        .map_err(|_| "Invalid UTF-8 in batch manifest string.".to_owned());
                }
                b'\\' => {
                    let esc = self
                        .bump()
                        .ok_or_else(|| "Truncated escape in batch manifest string.".to_owned())?;
                    match esc {
                        b'"' => out.push(b'"'),
                        b'\\' => out.push(b'\\'),
                        b'/' => out.push(b'/'),
                        b'b' => out.push(0x08),
                        b'f' => out.push(0x0C),
                        b'n' => out.push(b'\n'),
                        b'r' => out.push(b'\r'),
                        b't' => out.push(b'\t'),
                        b'u' => {
                            let ch = decode_unicode_escape(self.bytes, &mut self.pos)?;
                            let mut buf = [0u8; 4];
                            out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
                        }
                        _ => return Err("Unknown escape in batch manifest string.".to_owned()),
                    }
                }
                0x00..=0x1F => {
                    return Err("Unescaped control byte in batch manifest string.".to_owned());
                }
                _ => out.push(b),
            }
        }
        Err("Unterminated string in batch manifest.".to_owned())
    }

    fn parse_usize(&mut self) -> Result<usize, String> {
        let start = self.pos;
        match self.bump() {
            Some(b'0') => {
                if matches!(self.peek(), Some(b'0'..=b'9')) {
                    return Err("Leading zero in batch manifest integer.".to_owned());
                }
            }
            Some(b'1'..=b'9') => {
                while matches!(self.peek(), Some(b'0'..=b'9')) {
                    self.pos += 1;
                }
            }
            _ => return Err("Expected non-negative integer in batch manifest.".to_owned()),
        }
        let slice = self
            .bytes
            .get(start..self.pos)
            .ok_or_else(|| "Invalid integer slice in batch manifest.".to_owned())?;
        let text = std::str::from_utf8(slice)
            .map_err(|_| "Invalid integer encoding in batch manifest.".to_owned())?;
        text.parse::<usize>()
            .map_err(|_| "Integer out of usize range in batch manifest.".to_owned())
    }

    fn parse_patch_op(&mut self) -> Result<cas::PatchOp, String> {
        self.skip_ws();
        if self.bump() != Some(b'{') {
            return Err("Expected '{' for batch manifest op.".to_owned());
        }
        let mut target_file: Option<String> = None;
        let mut handle: Option<String> = None;
        let mut expect_body_hash: Option<String> = None;
        let mut expect_sig_hash: Option<String> = None;
        let mut expect_file_hash: Option<String> = None;
        let mut patch_file: Option<String> = None;
        let mut inline_content: Option<String> = None;
        let mut start_byte: Option<usize> = None;
        let mut end_byte: Option<usize> = None;

        self.skip_ws();
        if self.peek() == Some(b'}') {
            return Err("Empty batch op object in manifest.".to_owned());
        }
        loop {
            self.skip_ws();
            let key = self.parse_string()?;
            self.skip_ws();
            if self.bump() != Some(b':') {
                return Err(format!("Expected ':' after key '{key}' in batch manifest."));
            }
            self.skip_ws();
            match key.as_str() {
                "target_file" => {
                    if target_file.is_some() {
                        return Err("Duplicate 'target_file' in batch op.".to_owned());
                    }
                    target_file = Some(self.parse_string()?);
                }
                "handle" => {
                    if handle.is_some() {
                        return Err("Duplicate 'handle' in batch op.".to_owned());
                    }
                    handle = Some(self.parse_string()?);
                }
                "expect_body_hash" => {
                    if expect_body_hash.is_some() {
                        return Err("Duplicate 'expect_body_hash' in batch op.".to_owned());
                    }
                    expect_body_hash = Some(self.parse_string()?);
                }
                "expect_sig_hash" => {
                    if expect_sig_hash.is_some() {
                        return Err("Duplicate 'expect_sig_hash' in batch op.".to_owned());
                    }
                    expect_sig_hash = Some(self.parse_string()?);
                }
                "expect_file_hash" => {
                    if expect_file_hash.is_some() {
                        return Err("Duplicate 'expect_file_hash' in batch op.".to_owned());
                    }
                    expect_file_hash = Some(self.parse_string()?);
                }
                "patch_file" => {
                    if patch_file.is_some() {
                        return Err("Duplicate 'patch_file' in batch op.".to_owned());
                    }
                    patch_file = Some(self.parse_string()?);
                }
                "new_content" => {
                    if inline_content.is_some() {
                        return Err("Duplicate 'new_content' in batch op.".to_owned());
                    }
                    inline_content = Some(self.parse_string()?);
                }
                "start_byte" => {
                    if start_byte.is_some() {
                        return Err("Duplicate 'start_byte' in batch op.".to_owned());
                    }
                    start_byte = Some(self.parse_usize()?);
                }
                "end_byte" => {
                    if end_byte.is_some() {
                        return Err("Duplicate 'end_byte' in batch op.".to_owned());
                    }
                    end_byte = Some(self.parse_usize()?);
                }
                _ => return Err(format!("Unknown key '{key}' in batch manifest op.")),
            }
            self.skip_ws();
            match self.bump() {
                Some(b',') => continue,
                Some(b'}') => break,
                _ => return Err("Expected ',' or '}' in batch manifest op.".to_owned()),
            }
        }
        let target_file = target_file.ok_or_else(|| "Batch op missing target_file.".to_owned())?;
        let handle = handle.ok_or_else(|| "Batch op missing handle.".to_owned())?;
        let expect_body_hash =
            expect_body_hash.ok_or_else(|| "Batch op missing expect_body_hash.".to_owned())?;
        let expect_sig_hash =
            expect_sig_hash.ok_or_else(|| "Batch op missing expect_sig_hash.".to_owned())?;
        let expect_file_hash =
            expect_file_hash.ok_or_else(|| "Batch op missing expect_file_hash.".to_owned())?;
        let new_content = match (patch_file, inline_content) {
            (Some(_), Some(_)) => {
                return Err("Batch op cannot specify both patch_file and new_content.".to_owned());
            }
            (Some(patch_path), None) => {
                read_regular_utf8_capped(Path::new(&patch_path), MAX_SN_FILE_BYTES)
                    .map_err(|e| format!("Failed reading batch patch_file '{patch_path}': {e}"))?
            }
            (None, Some(inline)) => inline,
            (None, None) => {
                return Err("Batch op requires patch_file or new_content.".to_owned());
            }
        };
        Ok(cas::PatchOp {
            target_file: PathBuf::from(target_file),
            handle,
            expect_body_hash,
            expect_sig_hash,
            expect_file_hash,
            start_byte,
            end_byte,
            new_content,
        })
    }
}

fn parse_batch_manifest(raw: &str) -> Result<Vec<cas::PatchOp>, String> {
    let mut parser = BatchJsonParser {
        bytes: raw.as_bytes(),
        pos: 0,
    };
    parser.skip_ws();
    if parser.bump() != Some(b'[') {
        return Err("Batch manifest must be a JSON array.".to_owned());
    }
    let mut ops = Vec::new();
    parser.skip_ws();
    if parser.peek() == Some(b']') {
        parser.pos += 1;
    } else {
        loop {
            if ops.len() >= MAX_BATCH_MANIFEST_OPS {
                return Err(format!(
                    "Batch manifest exceeds {MAX_BATCH_MANIFEST_OPS} op limit."
                ));
            }
            ops.push(parser.parse_patch_op()?);
            parser.skip_ws();
            match parser.bump() {
                Some(b',') => continue,
                Some(b']') => break,
                _ => return Err("Expected ',' or ']' in batch manifest.".to_owned()),
            }
        }
    }
    parser.skip_ws();
    if parser.pos != parser.bytes.len() {
        return Err("Unexpected trailing data after batch manifest array.".to_owned());
    }
    Ok(ops)
}

fn cmd_cas_patch(args: &[String]) -> Result<(), (u8, String)> {
    let mut cache_dir = PathBuf::from("target/sn-cache");
    let mut cache_dir_set = false;
    let mut target: Option<PathBuf> = None;
    let mut handle: Option<String> = None;
    let mut patch_file: Option<PathBuf> = None;
    let mut batch_manifest: Option<PathBuf> = None;
    let mut emit_candidate: Option<PathBuf> = None;
    let mut expect_body_hash: Option<String> = None;
    let mut expect_sig_hash: Option<String> = None;
    let mut expect_file_hash: Option<String> = None;
    let mut lock_contracts = false;
    let mut json = false;
    let mut profile_set = false;
    let mut diag_cap = cas::DiagCapConfig::default();
    let mut config = CompileConfig::default();
    let mut epoch = 0u64;
    let mut epoch_set = false;
    let mut i = 0usize;
    while i < args.len() {
        let arg = args[i].as_str();
        if parse_diag_cap_flag(arg, args, &mut i, &mut diag_cap)? {
            i += 1;
            continue;
        }
        match arg {
            "--cache-dir" => {
                if cache_dir_set {
                    return Err((3, "Duplicate cas-patch --cache-dir flag.".to_owned()));
                }
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err((3, "Missing value for --cache-dir.".to_owned()));
                };
                cache_dir = validate_cli_path_arg("cas-patch --cache-dir", val, true, false)?;
                cache_dir_set = true;
            }
            "--profile" => {
                if profile_set {
                    return Err((3, "Duplicate cas-patch --profile flag.".to_owned()));
                }
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err((
                        3,
                        "cas-patch --profile requires 'host' or 'rp2350'.".to_owned(),
                    ));
                };
                config.target_profile = parse_profile(val)?;
                profile_set = true;
            }
            "--lock-contracts" => {
                if lock_contracts {
                    return Err((3, "Duplicate cas-patch --lock-contracts flag.".to_owned()));
                }
                lock_contracts = true;
            }
            "--json" => {
                if json {
                    return Err((3, "Duplicate cas-patch --json flag.".to_owned()));
                }
                json = true;
            }
            "--emit-candidate" => {
                if emit_candidate.is_some() {
                    return Err((3, "Duplicate cas-patch --emit-candidate flag.".to_owned()));
                }
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err((3, "Missing value for --emit-candidate.".to_owned()));
                };
                emit_candidate = Some(validate_cli_path_arg(
                    "cas-patch --emit-candidate",
                    val,
                    true,
                    true,
                )?);
            }
            "--batch-manifest" => {
                if batch_manifest.is_some() {
                    return Err((3, "Duplicate cas-patch --batch-manifest flag.".to_owned()));
                }
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err((3, "Missing value for --batch-manifest.".to_owned()));
                };
                batch_manifest = Some(validate_cli_input_path_arg(
                    "cas-patch --batch-manifest",
                    val,
                    true,
                )?);
            }
            "--target" => {
                if target.is_some() {
                    return Err((3, "Duplicate cas-patch --target flag.".to_owned()));
                }
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err((3, "Missing value for --target.".to_owned()));
                };
                target = Some(validate_cli_input_path_arg(
                    "cas-patch --target",
                    val,
                    true,
                )?);
            }
            "--handle" => {
                if handle.is_some() {
                    return Err((3, "Duplicate cas-patch --handle flag.".to_owned()));
                }
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err((3, "Missing value for --handle.".to_owned()));
                };
                handle = Some(validate_cli_value_arg("cas-patch --handle", val)?);
            }
            "--patch-file" => {
                if patch_file.is_some() {
                    return Err((3, "Duplicate cas-patch --patch-file flag.".to_owned()));
                }
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err((3, "Missing value for --patch-file.".to_owned()));
                };
                patch_file = Some(validate_cli_input_path_arg(
                    "cas-patch --patch-file",
                    val,
                    true,
                )?);
            }
            "--expect-body-hash" => {
                if expect_body_hash.is_some() {
                    return Err((3, "Duplicate cas-patch --expect-body-hash flag.".to_owned()));
                }
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err((3, "Missing value for --expect-body-hash.".to_owned()));
                };
                expect_body_hash =
                    Some(validate_cli_value_arg("cas-patch --expect-body-hash", val)?);
            }
            "--expect-sig-hash" => {
                if expect_sig_hash.is_some() {
                    return Err((3, "Duplicate cas-patch --expect-sig-hash flag.".to_owned()));
                }
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err((3, "Missing value for --expect-sig-hash.".to_owned()));
                };
                expect_sig_hash = Some(validate_cli_value_arg("cas-patch --expect-sig-hash", val)?);
            }
            "--expect-file-hash" => {
                if expect_file_hash.is_some() {
                    return Err((3, "Duplicate cas-patch --expect-file-hash flag.".to_owned()));
                }
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err((3, "Missing value for --expect-file-hash.".to_owned()));
                };
                expect_file_hash =
                    Some(validate_cli_value_arg("cas-patch --expect-file-hash", val)?);
            }
            "--epoch" => {
                if epoch_set {
                    return Err((3, "Duplicate cas-patch --epoch flag.".to_owned()));
                }
                i += 1;
                if let Some(v) = args.get(i) {
                    epoch = parse_strict_cli_u64("cas-patch --epoch", v)?;
                    epoch_set = true;
                } else {
                    return Err((3, "Missing value for --epoch.".to_owned()));
                }
            }
            other => {
                return Err((3, format!("Unknown cas-patch argument '{other}'.")));
            }
        }
        i += 1;
    }
    if let Some(manifest_path) = batch_manifest {
        let raw = read_regular_utf8_capped(&manifest_path, MAX_SN_FILE_BYTES).map_err(|e| {
            (
                3,
                format!("Failed reading '{}': {e}", manifest_path.display()),
            )
        })?;
        let ops = parse_batch_manifest(&raw).map_err(|e| (3, e))?;
        let mut sidecars = std::collections::BTreeMap::new();
        for op in &ops {
            if !sidecars.contains_key(&op.target_file) {
                let sc = cas::load_lease_sidecar(&cache_dir, epoch, &op.target_file)
                    .map_err(|err| format_cas_error(err, epoch, json, diag_cap))?;
                sidecars.insert(op.target_file.clone(), sc);
            }
        }
        if let Some(cand_path) = emit_candidate {
            if sidecars.len() != 1 {
                return Err((
                    3,
                    "cas-patch --emit-candidate requires a batch touching exactly 1 target file."
                        .to_owned(),
                ));
            }
            let mut last_candidate = None;
            for (target_path, sc) in &sidecars {
                let file_ops: Vec<cas::PatchOp> = ops
                    .iter()
                    .filter(|o| &o.target_file == target_path)
                    .cloned()
                    .collect();
                let cand = cas::validate_locked_candidate(
                    target_path,
                    sc,
                    &file_ops,
                    &config,
                    lock_contracts,
                )
                .map_err(|err| format_cas_error(err, epoch, json, diag_cap))?;
                last_candidate = Some(cand);
            }
            if let Some(cand_src) = last_candidate {
                return write_atomic_nofollow(&cand_path, cand_src.as_bytes()).map_err(|e| {
                    (
                        3,
                        format!("Failed writing candidate '{}': {e}", cand_path.display()),
                    )
                });
            }
        }
        return cas::apply_batch_patch_with_config(
            &cache_dir,
            &sidecars,
            &ops,
            lock_contracts,
            &config,
        )
        .map_err(|err| format_cas_error(err, epoch, json, diag_cap));
    }
    let Some(target) = target else {
        return Err((3, "cas-patch requires --target <file>.".to_owned()));
    };
    let Some(handle) = handle else {
        return Err((3, "cas-patch requires --handle <@fn:k>.".to_owned()));
    };
    let Some(patch_file) = patch_file else {
        return Err((3, "cas-patch requires --patch-file <path>.".to_owned()));
    };
    let sidecar = cas::load_lease_sidecar(&cache_dir, epoch, &target)
        .map_err(|err| format_cas_error(err, epoch, json, diag_cap))?;
    let Some(lease) = sidecar.functions.iter().find(|f| f.handle == handle) else {
        return Err(format_cas_error(
            cas::CasError::StaleHandle(format!("Handle '{handle}' not found in epoch {epoch}.")),
            epoch,
            json,
            diag_cap,
        ));
    };
    let new_content = read_regular_utf8_capped(&patch_file, MAX_SN_FILE_BYTES).map_err(|e| {
        (
            3,
            format!("Failed reading patch '{}': {e}", patch_file.display()),
        )
    })?;
    let op = cas::PatchOp {
        target_file: Path::new(&target).to_path_buf(),
        handle,
        expect_body_hash: expect_body_hash.unwrap_or_else(|| lease.body_hash.clone()),
        expect_sig_hash: expect_sig_hash.unwrap_or_else(|| lease.sig_hash.clone()),
        expect_file_hash: expect_file_hash.unwrap_or_else(|| sidecar.file_hash.clone()),
        start_byte: None,
        end_byte: None,
        new_content,
    };
    if let Some(cand_path) = emit_candidate {
        let cand_src = cas::validate_locked_candidate(
            &target,
            &sidecar,
            std::slice::from_ref(&op),
            &config,
            lock_contracts,
        )
        .map_err(|err| format_cas_error(err, epoch, json, diag_cap))?;
        return write_atomic_nofollow(&cand_path, cand_src.as_bytes()).map_err(|e| {
            (
                3,
                format!("Failed writing candidate '{}': {e}", cand_path.display()),
            )
        });
    }
    let mut sidecars = std::collections::BTreeMap::new();
    sidecars.insert(target, sidecar);
    cas::apply_batch_patch_with_config(&cache_dir, &sidecars, &[op], lock_contracts, &config)
        .map_err(|err| format_cas_error(err, epoch, json, diag_cap))
}

fn cmd_map_trap(args: &[String]) -> Result<(), (u8, String)> {
    let mut map_path: Option<PathBuf> = None;
    let mut map_dir: Option<PathBuf> = None;
    let mut fault_arg: Option<String> = None;
    let mut site_arg: Option<String> = None;
    let mut symbol: Option<String> = None;
    let mut line: Option<u32> = None;
    let mut func_index: Option<u32> = None;
    let mut wasm_offset: Option<u32> = None;
    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--map" => {
                if map_path.is_some() {
                    return Err((3, "Duplicate map-trap --map flag.".to_owned()));
                }
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err((3, "Missing value for --map.".to_owned()));
                };
                map_path = Some(validate_cli_input_path_arg("map-trap --map", val, true)?);
            }
            "--map-dir" => {
                if map_dir.is_some() {
                    return Err((3, "Duplicate map-trap --map-dir flag.".to_owned()));
                }
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err((3, "Missing value for --map-dir.".to_owned()));
                };
                map_dir = Some(validate_cli_input_path_arg(
                    "map-trap --map-dir",
                    val,
                    true,
                )?);
            }
            "--fault" => {
                if fault_arg.is_some() {
                    return Err((3, "Duplicate map-trap --fault flag.".to_owned()));
                }
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err((3, "Missing value for --fault.".to_owned()));
                };
                fault_arg = Some(validate_cli_value_arg("map-trap --fault", val)?);
            }
            "--site" => {
                if site_arg.is_some() {
                    return Err((3, "Duplicate map-trap --site flag.".to_owned()));
                }
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err((3, "Missing value for --site.".to_owned()));
                };
                site_arg = Some(validate_cli_value_arg("map-trap --site", val)?);
            }
            "--symbol" => {
                if symbol.is_some() {
                    return Err((3, "Duplicate map-trap --symbol flag.".to_owned()));
                }
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err((3, "Missing value for --symbol.".to_owned()));
                };
                symbol = Some(validate_cli_value_arg("map-trap --symbol", val)?);
            }
            "--line" => {
                if line.is_some() {
                    return Err((3, "Duplicate map-trap --line flag.".to_owned()));
                }
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err((3, "map-trap --line requires a positive integer.".to_owned()));
                };
                line = Some(parse_strict_cli_u32("map-trap --line", val)?);
            }
            "--func-index" => {
                if func_index.is_some() {
                    return Err((3, "Duplicate map-trap --func-index flag.".to_owned()));
                }
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err((
                        3,
                        "map-trap --func-index requires a non-negative integer.".to_owned(),
                    ));
                };
                func_index = Some(parse_strict_cli_u32("map-trap --func-index", val)?);
            }
            "--wasm-offset" => {
                if wasm_offset.is_some() {
                    return Err((3, "Duplicate map-trap --wasm-offset flag.".to_owned()));
                }
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err((
                        3,
                        "map-trap --wasm-offset requires a non-negative integer.".to_owned(),
                    ));
                };
                wasm_offset = Some(parse_strict_cli_u32("map-trap --wasm-offset", val)?);
            }
            other => {
                return Err((3, format!("Unknown map-trap argument '{other}'.")));
            }
        }
        i += 1;
    }
    if map_path.is_some() && map_dir.is_some() {
        return Err((
            3,
            "map-trap cannot combine --map with --map-dir.".to_owned(),
        ));
    }
    if let Some(dir) = map_dir {
        let Some(fault_raw) = fault_arg.as_deref() else {
            return Err((3, "map-trap --map-dir requires --fault <hex>.".to_owned()));
        };
        let Some(site_raw) = site_arg.as_deref() else {
            return Err((3, "map-trap --map-dir requires --site <hex>.".to_owned()));
        };
        let fault_word = parse_strict_u32_hex(fault_raw)?;
        let site_word = parse_strict_u32_hex(site_raw)?;
        let fault_code = (fault_word & 0xFF) as u8;
        let Some(fault_kind) = srx_sn::fault::SnFaultKind::from_u8(fault_code) else {
            return Err((1, format!("Unknown SnFaultKind code {fault_code}.")));
        };
        check_safe_ancestors_nofollow(&dir).map_err(|e| {
            (
                3,
                format!(
                    "Map dir '{}' must not traverse symlink ancestors: {e}",
                    dir.display()
                ),
            )
        })?;
        if !is_real_dir(&dir) {
            return Err((
                3,
                format!(
                    "Map dir '{}' must be a regular non-symlink directory.",
                    dir.display()
                ),
            ));
        }
        let mut map_files: Vec<PathBuf> = Vec::new();
        for (dir_seen, entry) in fs::read_dir(&dir)
            .map_err(|e| {
                (
                    3,
                    format!("Failed reading map dir '{}': {e}", dir.display()),
                )
            })?
            .enumerate()
        {
            if dir_seen >= MAX_MAP_DIR_ENTRIES {
                return Err((
                    3,
                    format!(
                        "Map dir '{}' exceeds {MAX_MAP_DIR_ENTRIES} entry cap.",
                        dir.display()
                    ),
                ));
            }
            let Ok(ent) = entry else {
                continue;
            };
            let p = ent.path();
            if is_real_file(&p)
                && p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|s| s.ends_with(".map.yaml"))
            {
                map_files.push(p);
            }
        }
        map_files.sort();
        let mut expected_profile: Option<String> = None;
        let mut seen_mod_tags: std::collections::BTreeMap<u32, String> =
            std::collections::BTreeMap::new();
        let mut seen_fn_tags: std::collections::BTreeMap<(u32, u32), (String, String)> =
            std::collections::BTreeMap::new();
        let mut matched: Option<c11::TrapSiteEntry> = None;
        for mp in map_files {
            let yaml = read_regular_utf8_capped(&mp, MAX_SN_FILE_BYTES)
                .map_err(|e| (3, format!("Failed reading '{}': {e}", mp.display())))?;
            c11::scrub_source_map_for_diagnostics(&yaml).map_err(|e| (1, e))?;
            let parsed = c11::parse_source_map_v2_yaml(&yaml).map_err(|e| (1, e))?;
            if let Some(ref exp) = expected_profile {
                if exp != &parsed.profile {
                    return Err((
                        1,
                        format!(
                            "Mixed source-map profiles in '{}': expected '{exp}', found '{}'.",
                            dir.display(),
                            parsed.profile
                        ),
                    ));
                }
            } else {
                expected_profile = Some(parsed.profile.clone());
            }
            for ts in parsed.trap_sites {
                if let Some(prev_file) = seen_mod_tags.get(&ts.mod_tag_24) {
                    if prev_file != &ts.file {
                        return Err((
                            1,
                            format!(
                                "Duplicate mod_tag_24 0x{:06X} across '{}' and '{}'.",
                                ts.mod_tag_24, prev_file, ts.file
                            ),
                        ));
                    }
                } else {
                    seen_mod_tags.insert(ts.mod_tag_24, ts.file.clone());
                }
                let fn_key = (ts.mod_tag_24, ts.fn_tag_24);
                if let Some((pf, pfn)) = seen_fn_tags.get(&fn_key) {
                    if pf != &ts.file || pfn != &ts.fn_name {
                        return Err((
                            1,
                            format!(
                                "Duplicate fn_tag_24 0x{:06X} for mod_tag_24 0x{:06X} across '{pf}::{pfn}' and '{}::{}'.",
                                ts.fn_tag_24, ts.mod_tag_24, ts.file, ts.fn_name
                            ),
                        ));
                    }
                } else {
                    seen_fn_tags.insert(fn_key, (ts.file.clone(), ts.fn_name.clone()));
                }
                if matched.is_none()
                    && (ts.fault_kind_word >> 8) == (fault_word >> 8)
                    && ts.site_id == site_word
                    && (ts.fault_kind == 0 || ts.fault_kind == fault_code)
                {
                    matched = Some(ts);
                }
            }
        }
        let Some(hit) = matched else {
            return Err((
                1,
                format!(
                    "No trap site matched fault=0x{fault_word:08X} site=0x{site_word:08X} in '{}'.",
                    dir.display()
                ),
            ));
        };
        let line_out = format!(
            "{}:{}:{} fn={} fault={} site=0x{:08X} body_hash={}",
            sanitize_single_line_field(&hit.file),
            hit.line,
            hit.col,
            sanitize_single_line_field(&hit.fn_name),
            fault_kind.as_str(),
            hit.site_id,
            sanitize_single_line_field(&hit.body_hash)
        );
        println!("{}", c11::redact_secret_spans(&line_out));
        return Ok(());
    }
    let Some(map_path) = map_path else {
        return Err((
            3,
            "map-trap requires --map <path.map.yaml> or --map-dir <dir>.".to_owned(),
        ));
    };
    let yaml = read_regular_utf8_capped(&map_path, MAX_SN_FILE_BYTES)
        .map_err(|e| (3, format!("Failed reading '{}': {e}", map_path.display())))?;
    c11::scrub_source_map_for_diagnostics(&yaml).map_err(|e| (1, e))?;
    let is_wasm_map = yaml.contains("target: \"wasm32-wasi-0.3\"");
    let report = if is_wasm_map {
        let entry = match (symbol.as_deref(), func_index, wasm_offset, line) {
            (Some(sym), None, None, None) => {
                dwarf::lookup_wasm_trap_by_symbol(&yaml, sym).map_err(|e| (1, e))?
            }
            (None, Some(idx), None, None) => {
                dwarf::lookup_wasm_trap_by_func_index(&yaml, idx).map_err(|e| (1, e))?
            }
            (None, None, Some(off), None) => {
                dwarf::lookup_wasm_trap_by_code_offset(&yaml, off).map_err(|e| (1, e))?
            }
            _ => {
                return Err((
                    3,
                    "map-trap for WASM maps requires one of --symbol, --func-index, or --wasm-offset."
                        .to_owned(),
                ));
            }
        };
        dwarf::format_wasm_trap_report(&entry).map_err(|e| (1, e))?
    } else {
        let entry = match (symbol.as_deref(), line, func_index, wasm_offset) {
            (Some(sym), None, None, None) => {
                c11::lookup_trap_by_c_symbol(&yaml, sym).map_err(|e| (1, e))?
            }
            (None, Some(c_line), None, None) => {
                c11::lookup_trap_by_c_line(&yaml, c_line).map_err(|e| (1, e))?
            }
            _ => {
                return Err((
                    3,
                    "map-trap requires exactly one of --symbol <c_symbol> or --line <u32>."
                        .to_owned(),
                ));
            }
        };
        c11::format_trap_report(&entry).map_err(|e| (1, e))?
    };
    println!("{report}");
    Ok(())
}

fn cmd_stdlib_index(args: &[String]) -> Result<(), (u8, String)> {
    let mut max_tokens = guide::MAX_STDLIB_INDEX_TOKENS;
    let mut max_tokens_set = false;
    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--max-tokens" => {
                if max_tokens_set {
                    return Err((3, "Duplicate stdlib-index --max-tokens flag.".to_owned()));
                }
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err((
                        3,
                        "stdlib-index --max-tokens requires an integer.".to_owned(),
                    ));
                };
                max_tokens = parse_strict_cli_usize("stdlib-index --max-tokens", val)?;
                max_tokens_set = true;
            }
            other => {
                return Err((3, format!("Unknown stdlib-index argument '{other}'.")));
            }
        }
        i += 1;
    }
    let index = guide::render_stdlib_index();
    let _tokens = guide::validate_stdlib_index(&index, max_tokens).map_err(|e| (1, e))?;
    print!("{index}");
    Ok(())
}

fn cmd_guide(args: &[String]) -> Result<(), (u8, String)> {
    if args.len() == 1 && args[0] == "--json" {
        let stdlib_index_yaml = guide::render_stdlib_index();
        let stdlib_index_tokens =
            guide::validate_stdlib_index(&stdlib_index_yaml, guide::MAX_STDLIB_INDEX_TOKENS)
                .map_err(|e| (1, e))?;
        let ebnf_grammar = guide::render_llguidance_ebnf();
        let ebnf_rule_count = guide::validate_ebnf_grammar(ebnf_grammar).map_err(|e| (1, e))?;
        let topics_json: Vec<String> = guide::GUIDE_TOPICS
            .iter()
            .map(|t| format!("\"{}\"", inspect::json_escape(t)))
            .collect();
        println!(
            "{{\"schema_version\":1,\"stdlib_index_yaml\":\"{}\",\"stdlib_index_tokens\":{},\"ebnf_grammar\":\"{}\",\"ebnf_rule_count\":{},\"topics\":[{}]}}",
            inspect::json_escape(&stdlib_index_yaml),
            stdlib_index_tokens,
            inspect::json_escape(ebnf_grammar),
            ebnf_rule_count,
            topics_json.join(",")
        );
        return Ok(());
    }
    if args.len() == 2 && (args[0] == "--json" || args[1] == "--json") {
        let topic = if args[0] == "--json" {
            &args[1]
        } else {
            &args[0]
        };
        if topic.starts_with('-') {
            return Err((
                3,
                format!(
                    "guide accepts exactly one topic argument. Valid topics: {}.",
                    guide::GUIDE_TOPICS.join(", ")
                ),
            ));
        }
        let card = guide::render_guide_card(topic).map_err(|e| (3, e))?;
        let tokens =
            guide::validate_guide_card(&card, guide::MAX_GUIDE_CARD_TOKENS).map_err(|e| (1, e))?;
        println!(
            "{{\"schema_version\":1,\"topic\":\"{}\",\"tokens\":{},\"card\":\"{}\"}}",
            inspect::json_escape(topic),
            tokens,
            inspect::json_escape(&card)
        );
        return Ok(());
    }
    let Some(topic) = args.first() else {
        return Err((
            3,
            format!(
                "guide requires one topic or --json. Valid topics: {}.",
                guide::GUIDE_TOPICS.join(", ")
            ),
        ));
    };
    if args.len() != 1 || topic.starts_with('-') {
        return Err((
            3,
            format!(
                "guide accepts exactly one topic argument or --json. Valid topics: {}.",
                guide::GUIDE_TOPICS.join(", ")
            ),
        ));
    }
    let card = guide::render_guide_card(topic).map_err(|e| (3, e))?;
    let _tokens =
        guide::validate_guide_card(&card, guide::MAX_GUIDE_CARD_TOKENS).map_err(|e| (1, e))?;
    print!("{card}");
    Ok(())
}

fn format_inspect_wave_diags_json(diags: &[frontend::Diagnostic]) -> String {
    let items: Vec<String> = diags
        .iter()
        .map(|d| {
            let safe_msg = inspect::scrub_secret_text(&d.message);
            let jsonl = cas::format_diagnostic_jsonl(d, 7, "@fn:0", 1);
            format!(
                "{{\"code\":\"{}\",\"message\":\"{}\",\"jsonl\":\"{}\"}}",
                inspect::json_escape(&d.code),
                inspect::json_escape(&safe_msg),
                inspect::json_escape(&jsonl)
            )
        })
        .collect();
    items.join(",")
}

fn cmd_inspect_wave(args: &[String]) -> Result<(), (u8, String)> {
    let mut json_mode = false;
    let mut stem: Option<String> = None;
    let mut stdin_name: Option<String> = None;
    let mut file_arg: Option<String> = None;
    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--json" => {
                if json_mode {
                    return Err((3, "Duplicate inspect-wave --json flag.".to_owned()));
                }
                json_mode = true;
            }
            "--stem" => {
                if stem.is_some() {
                    return Err((3, "Duplicate inspect-wave --stem flag.".to_owned()));
                }
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err((3, "inspect-wave --stem requires a value.".to_owned()));
                };
                stem = Some(validate_cli_value_arg("inspect-wave --stem", val)?);
            }
            "--stdin-name" => {
                if stdin_name.is_some() {
                    return Err((3, "Duplicate inspect-wave --stdin-name flag.".to_owned()));
                }
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err((3, "inspect-wave --stdin-name requires a value.".to_owned()));
                };
                stdin_name = Some(validate_cli_value_arg("inspect-wave --stdin-name", val)?);
            }
            other if other.starts_with('-') => {
                return Err((3, format!("Unknown inspect-wave flag '{other}'.")));
            }
            other => {
                if file_arg.is_some() {
                    return Err((
                        3,
                        "inspect-wave accepts at most one .sn source path.".to_owned(),
                    ));
                }
                let validated =
                    validate_cli_input_path_arg("inspect-wave input path", other, false)?;
                file_arg = Some(validated.to_string_lossy().into_owned());
            }
        }
        i += 1;
    }
    if !json_mode {
        return Err((3, "inspect-wave requires --json.".to_owned()));
    }
    let Some(stem) = stem else {
        return Err((3, "inspect-wave requires --stem <name>.".to_owned()));
    };
    let (display_name, source) = match (file_arg, stdin_name) {
        (Some(_), Some(_)) => {
            return Err((
                3,
                "inspect-wave accepts either a file path or --stdin-name, not both.".to_owned(),
            ));
        }
        (None, None) => {
            return Err((
                3,
                "inspect-wave requires either a file path or --stdin-name <name>.".to_owned(),
            ));
        }
        (Some(path_str), None) => {
            let src = read_regular_utf8_capped(Path::new(&path_str), MAX_SN_FILE_BYTES)
                .map_err(|e| (3, format!("Failed reading '{path_str}': {e}")))?;
            (path_str, src)
        }
        (None, Some(name)) => {
            let mut buf = Vec::new();
            io::stdin()
                .lock()
                .take(MAX_SN_FILE_BYTES.saturating_add(1))
                .read_to_end(&mut buf)
                .map_err(|e| (3, format!("Failed reading stdin: {e}")))?;
            if (buf.len() as u64) > MAX_SN_FILE_BYTES {
                return Err((3, format!("stdin exceeds {MAX_SN_FILE_BYTES} byte limit.")));
            }
            let src = String::from_utf8(buf)
                .map_err(|e| (3, format!("stdin is not valid UTF-8: {e}")))?;
            (name, src)
        }
    };

    let module_ir = match srx_sn::check_source(&display_name, &source) {
        Ok(ir_mod) => ir_mod,
        Err(errs) => {
            println!(
                "{{\"schema_version\":1,\"ok\":false,\"phase\":\"check\",\"diagnostics\":[{}]}}",
                format_inspect_wave_diags_json(&errs)
            );
            return Err((1, "inspect-wave check failed.".to_owned()));
        }
    };
    let artifacts = match c11::emit_c11(&module_ir, &stem) {
        Ok(art) => art,
        Err(errs) => {
            println!(
                "{{\"schema_version\":1,\"ok\":false,\"phase\":\"emit_c11\",\"diagnostics\":[{}]}}",
                format_inspect_wave_diags_json(&errs)
            );
            return Err((1, "inspect-wave emit-c11 failed.".to_owned()));
        }
    };
    if let Err(msg) = c11::scrub_source_map_for_diagnostics(&artifacts.source_map_yaml) {
        let safe_err = inspect::scrub_secret_text(&msg);
        println!(
            "{{\"schema_version\":1,\"ok\":false,\"phase\":\"scrub\",\"error\":\"{}\"}}",
            inspect::json_escape(&safe_err)
        );
        return Err((1, "inspect-wave source map scrub failed.".to_owned()));
    }

    let sidecar = cas::build_sidecar(&module_ir, &source, 1);
    let sidecar_yaml = cas::render_sidecar_yaml(&sidecar);
    let source_sha256 = srx_sn::sha256::sha256_hex(source.as_bytes());
    let c11_sha256 = srx_sn::sha256::sha256_hex(artifacts.c_source.as_bytes());
    let mut effects_set = std::collections::BTreeSet::new();
    let mut max_frame_bytes = 0usize;
    for f in &module_ir.functions {
        for eff in f.inferred_effects.to_vec() {
            let name = match eff {
                frontend::Effect::Alloc => "Alloc",
                frontend::Effect::BlockFfi => "BlockFfi",
                frontend::Effect::Entropy => "Entropy",
                frontend::Effect::Io => "Io",
                frontend::Effect::PqcKem => "PqcKem",
                frontend::Effect::PqcSign => "PqcSign",
                frontend::Effect::Task => "Task",
                frontend::Effect::Timer => "Timer",
            };
            effects_set.insert(name);
        }
        if f.frame_layout.frame_bytes > max_frame_bytes {
            max_frame_bytes = f.frame_layout.frame_bytes;
        }
    }
    let effects_json: Vec<String> = effects_set
        .into_iter()
        .map(|e| format!("\"{e}\""))
        .collect();
    println!(
        "{{\"schema_version\":1,\"ok\":true,\"source_sha256\":\"{}\",\"c11_sha256\":\"{}\",\"c11_source\":\"{}\",\"header_source\":\"{}\",\"source_map_yaml\":\"{}\",\"sidecar_yaml\":\"{}\",\"fn_count\":{},\"struct_count\":{},\"enum_count\":{},\"extern_count\":{},\"scc_count\":{},\"max_frame_bytes\":{},\"effects_used\":[{}]}}",
        source_sha256,
        c11_sha256,
        inspect::json_escape(&artifacts.c_source),
        inspect::json_escape(&artifacts.header_source),
        inspect::json_escape(&artifacts.source_map_yaml),
        inspect::json_escape(&sidecar_yaml),
        module_ir.functions.len(),
        module_ir.structs.len(),
        module_ir.enums.len(),
        module_ir.externs.len(),
        module_ir.scc_summaries.len(),
        max_frame_bytes,
        effects_json.join(",")
    );
    Ok(())
}

fn cmd_grammar_ebnf(args: &[String]) -> Result<(), (u8, String)> {
    let mut use_gbnf = false;
    for arg in args {
        match arg.as_str() {
            "--gbnf" => {
                if use_gbnf {
                    return Err((3, "Duplicate grammar-ebnf --gbnf flag.".to_owned()));
                }
                use_gbnf = true;
            }
            other => return Err((3, format!("Unknown grammar-ebnf argument '{other}'."))),
        }
    }
    if use_gbnf {
        let gbnf = guide::render_llama_gbnf();
        let _rules = guide::validate_gbnf_grammar(gbnf).map_err(|e| (1, e))?;
        print!("{gbnf}");
    } else {
        let ebnf = guide::render_llguidance_ebnf();
        let _rules = guide::validate_ebnf_grammar(ebnf).map_err(|e| (1, e))?;
        print!("{ebnf}");
    }
    Ok(())
}

fn cmd_graph(args: &[String]) -> Result<(), (u8, String)> {
    match args.first().map(String::as_str) {
        Some("index") => return cmd_graph_index(&args[1..]),
        Some("export") => return cmd_graph_export(&args[1..]),
        Some("import") => return cmd_graph_import(&args[1..]),
        _ => {}
    }
    let mut json = false;
    let mut target: Option<PathBuf> = None;
    for a in args {
        if a == "--json" {
            if json {
                return Err((3, "Duplicate graph --json flag.".to_owned()));
            }
            json = true;
            continue;
        }
        if a.starts_with('-') {
            return Err((3, format!("Unknown graph argument '{a}'.")));
        }
        if target.is_some() {
            return Err((3, "graph accepts exactly one .sn path.".to_owned()));
        }
        target = Some(validate_cli_input_path_arg("graph input path", a, false)?);
    }
    let Some(path) = target else {
        return Err((3, "graph requires one .sn path.".to_owned()));
    };
    let src = read_regular_utf8_capped(&path, MAX_SN_FILE_BYTES)
        .map_err(|e| (3, format!("Failed reading '{}': {e}", path.display())))?;
    let module =
        check_source_with_config(&path.display().to_string(), &src, &CompileConfig::default())
            .map_err(|_| (1, "Check failed before graph output.".to_owned()))?;
    println!("{}", inspect::render_graph_json(&module));
    Ok(())
}

fn cmd_graph_index(args: &[String]) -> Result<(), (u8, String)> {
    let mut depot_dir: Option<PathBuf> = None;
    let mut target: Option<PathBuf> = None;
    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--depot-dir" => {
                if depot_dir.is_some() {
                    return Err((3, "Duplicate graph index --depot-dir flag.".to_owned()));
                }
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err((3, "graph index --depot-dir requires a path.".to_owned()));
                };
                depot_dir = Some(validate_cli_path_arg(
                    "graph --depot-dir",
                    val,
                    true,
                    false,
                )?);
            }
            other if other.starts_with('-') => {
                let safe =
                    inspect::scrub_and_strip_terminal_escapes(other).replace(['\n', '\t'], " ");
                return Err((3, format!("Unknown graph index argument '{safe}'.")));
            }
            p => {
                if target.is_some() {
                    return Err((3, "graph index accepts exactly one .sn path.".to_owned()));
                }
                target = Some(validate_cli_input_path_arg("graph index path", p, false)?);
            }
        }
        i += 1;
    }
    let depot = depot_dir.unwrap_or_else(|| PathBuf::from(".srx-depot"));
    let Some(path) = target else {
        return Err((3, "graph index requires one .sn path.".to_owned()));
    };
    let src = read_regular_utf8_capped(&path, MAX_SN_FILE_BYTES).map_err(|e| {
        (
            3,
            inspect::scrub_secret_text(&format!("Failed reading '{}': {e}", path.display())),
        )
    })?;
    let rel_name = path.file_name().and_then(|n| n.to_str()).ok_or_else(|| {
        (
            3,
            "graph index input filename must be valid UTF-8.".to_owned(),
        )
    })?;
    let shard = graph::index_source_to_graph(rel_name, &src)
        .map_err(|e| (1, inspect::scrub_secret_text(&e)))?;
    let out = graph::write_graph_shard(&depot, &shard)
        .map_err(|e| (3, inspect::scrub_secret_text(&e)))?;
    println!(
        "indexed root={} nodes={} shard={}",
        shard.root_blake3,
        shard.nodes.len(),
        out.display()
    );
    Ok(())
}

fn cmd_graph_export(args: &[String]) -> Result<(), (u8, String)> {
    let mut depot_dir: Option<PathBuf> = None;
    let mut out_dir: Option<PathBuf> = None;
    let mut format = graph::GraphExportFormat::Sn;
    let mut format_set = false;
    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--depot-dir" => {
                if depot_dir.is_some() {
                    return Err((3, "Duplicate graph export --depot-dir flag.".to_owned()));
                }
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err((3, "graph export --depot-dir requires a path.".to_owned()));
                };
                depot_dir = Some(validate_cli_path_arg(
                    "graph --depot-dir",
                    val,
                    true,
                    false,
                )?);
            }
            "--out-dir" => {
                if out_dir.is_some() {
                    return Err((3, "Duplicate graph export --out-dir flag.".to_owned()));
                }
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err((3, "graph export --out-dir requires a path.".to_owned()));
                };
                out_dir = Some(validate_cli_path_arg("graph --out-dir", val, true, false)?);
            }
            "--format" => {
                if format_set {
                    return Err((3, "Duplicate graph export --format flag.".to_owned()));
                }
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err((3, "graph export --format requires sn or git.".to_owned()));
                };
                format = graph::GraphExportFormat::parse(val)
                    .map_err(|e| (3, inspect::scrub_secret_text(&e)))?;
                format_set = true;
            }
            other => {
                let safe =
                    inspect::scrub_and_strip_terminal_escapes(other).replace(['\n', '\t'], " ");
                return Err((3, format!("Unknown graph export argument '{safe}'.")));
            }
        }
        i += 1;
    }
    let depot = depot_dir.unwrap_or_else(|| PathBuf::from(".srx-depot"));
    let shard = graph::read_graph_shard(&depot).map_err(|e| (3, inspect::scrub_secret_text(&e)))?;
    let views = graph::export_graph_views(&shard, format)
        .map_err(|e| (1, inspect::scrub_secret_text(&e)))?;
    if let Some(dir) = out_dir {
        check_safe_dir_or_missing_nofollow(&dir)?;
        fs::create_dir_all(&dir).map_err(|e| {
            (
                3,
                inspect::scrub_secret_text(&format!("Failed creating '{}': {e}", dir.display())),
            )
        })?;
        verify_parent_dir_nofollow(&dir).map_err(|e| {
            (
                3,
                inspect::scrub_secret_text(&format!("Unsafe output dir '{}': {e}", dir.display())),
            )
        })?;
        for view in &views {
            let dest = dir.join(&view.rel_path);
            if let Some(parent) = dest.parent() {
                check_safe_dir_or_missing_nofollow(parent)?;
                fs::create_dir_all(parent).map_err(|e| {
                    (
                        3,
                        inspect::scrub_secret_text(&format!(
                            "Failed creating '{}': {e}",
                            parent.display()
                        )),
                    )
                })?;
            }
            write_atomic_nofollow(&dest, view.content.as_bytes()).map_err(|e| {
                (
                    3,
                    inspect::scrub_secret_text(&format!(
                        "Failed writing '{}': {e}",
                        dest.display()
                    )),
                )
            })?;
        }
    } else {
        for view in &views {
            print!("{}", view.content);
        }
    }
    Ok(())
}

fn cmd_graph_import(args: &[String]) -> Result<(), (u8, String)> {
    let mut depot_dir: Option<PathBuf> = None;
    let mut check = false;
    let mut paths: Vec<PathBuf> = Vec::new();
    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--depot-dir" => {
                if depot_dir.is_some() {
                    return Err((3, "Duplicate graph import --depot-dir flag.".to_owned()));
                }
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err((3, "graph import --depot-dir requires a path.".to_owned()));
                };
                depot_dir = Some(validate_cli_path_arg(
                    "graph --depot-dir",
                    val,
                    true,
                    false,
                )?);
            }
            "--check" => {
                if check {
                    return Err((3, "Duplicate graph import --check flag.".to_owned()));
                }
                check = true;
            }
            other if other.starts_with('-') => {
                let safe =
                    inspect::scrub_and_strip_terminal_escapes(other).replace(['\n', '\t'], " ");
                return Err((3, format!("Unknown graph import argument '{safe}'.")));
            }
            p => {
                paths.push(validate_cli_input_path_arg("graph import path", p, false)?);
            }
        }
        i += 1;
    }
    if !check {
        return Err((3, "graph import currently requires --check.".to_owned()));
    }
    let depot = depot_dir.unwrap_or_else(|| PathBuf::from(".srx-depot"));
    let shard = graph::read_graph_shard(&depot).map_err(|e| (3, inspect::scrub_secret_text(&e)))?;
    let mut files = Vec::with_capacity(paths.len());
    for path in &paths {
        let content = read_regular_utf8_capped(path, MAX_SN_FILE_BYTES).map_err(|e| {
            (
                3,
                inspect::scrub_secret_text(&format!("Failed reading '{}': {e}", path.display())),
            )
        })?;
        let rel_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| (3, "graph import filename must be valid UTF-8.".to_owned()))?;
        files.push(graph::ExportedViewFile {
            rel_path: rel_name.to_owned(),
            content,
        });
    }
    graph::import_graph_check(&shard, &files).map_err(|e| (1, inspect::scrub_secret_text(&e)))?;
    println!("OK: graph import --check root={}", shard.root_blake3);
    Ok(())
}

fn cmd_budget(args: &[String]) -> Result<(), (u8, String)> {
    let mut json = false;
    let mut profile_set = false;
    let mut max_frame_bytes: Option<usize> = None;
    let mut max_sram_bytes: Option<usize> = None;
    let mut config = CompileConfig::default();
    let mut paths = Vec::new();
    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--json" => {
                if json {
                    return Err((3, "Duplicate budget --json flag.".to_owned()));
                }
                json = true;
            }
            "--profile" => {
                if profile_set {
                    return Err((3, "Duplicate budget --profile flag.".to_owned()));
                }
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err((
                        3,
                        "budget --profile requires 'host' or 'rp2350'.".to_owned(),
                    ));
                };
                config.target_profile = parse_profile(val)?;
                profile_set = true;
            }
            "--max-frame-bytes" => {
                if max_frame_bytes.is_some() {
                    return Err((3, "Duplicate budget --max-frame-bytes flag.".to_owned()));
                }
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err((
                        3,
                        "budget --max-frame-bytes requires a non-negative integer.".to_owned(),
                    ));
                };
                max_frame_bytes = Some(parse_strict_cli_usize("budget --max-frame-bytes", val)?);
            }
            "--max-sram-bytes" => {
                if max_sram_bytes.is_some() {
                    return Err((3, "Duplicate budget --max-sram-bytes flag.".to_owned()));
                }
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err((
                        3,
                        "budget --max-sram-bytes requires a non-negative integer.".to_owned(),
                    ));
                };
                max_sram_bytes = Some(parse_strict_cli_usize("budget --max-sram-bytes", val)?);
            }
            other if other.starts_with('-') => {
                return Err((3, format!("Unknown budget argument '{other}'.")));
            }
            p => paths.push(validate_cli_input_path_arg("budget input path", p, false)?),
        }
        i += 1;
    }
    if paths.is_empty() {
        return Err((3, "budget requires at least one .sn path.".to_owned()));
    }
    let mut loaded = Vec::with_capacity(paths.len());
    for path in paths {
        if path.file_name().and_then(|n| n.to_str()) == Some("sn.toml") {
            let (pkg_loaded, module) =
                pkg::check_package_with_config(&path, &config).map_err(|errs| {
                    for d in &errs {
                        eprintln!(
                            "{}:{}:{}: [{}] {}",
                            d.file,
                            d.span.line,
                            d.span.col,
                            d.code,
                            inspect::scrub_secret_text(&d.message)
                        );
                    }
                    (
                        1,
                        "Package check failed before budget computation.".to_owned(),
                    )
                })?;
            loaded.push((module, pkg_loaded.merged_source));
        } else {
            let src = read_regular_utf8_capped(&path, MAX_SN_FILE_BYTES)
                .map_err(|e| (3, format!("Failed reading '{}': {e}", path.display())))?;
            let module = check_source_with_config(&path.display().to_string(), &src, &config)
                .map_err(|_| (1, "Check failed before budget computation.".to_owned()))?;
            loaded.push((module, src));
        }
    }
    let refs: Vec<(&srx_sn::ir::ModuleIr, &str)> =
        loaded.iter().map(|(m, s)| (m, s.as_str())).collect();
    let budget = inspect::compute_corpus_budget(&refs);
    let (json, within_budget) =
        inspect::render_budget_json(&budget, max_frame_bytes, max_sram_bytes);
    println!("{json}");
    if within_budget {
        Ok(())
    } else {
        Err((1, "Static budget limit exceeded.".to_owned()))
    }
}

fn cmd_fix_plan(args: &[String]) -> Result<(), (u8, String)> {
    let mut json = false;
    let mut target: Option<PathBuf> = None;
    for a in args {
        if a == "--json" {
            if json {
                return Err((3, "Duplicate fix-plan --json flag.".to_owned()));
            }
            json = true;
            continue;
        }
        if a.starts_with('-') {
            return Err((3, format!("Unknown fix-plan argument '{a}'.")));
        }
        if target.is_some() {
            return Err((3, "fix-plan accepts exactly one .sn path.".to_owned()));
        }
        target = Some(validate_cli_input_path_arg(
            "fix-plan input path",
            a,
            false,
        )?);
    }
    let Some(path) = target else {
        return Err((3, "fix-plan requires one .sn path.".to_owned()));
    };
    let src = read_regular_utf8_capped(&path, MAX_SN_FILE_BYTES)
        .map_err(|e| (3, format!("Failed reading '{}': {e}", path.display())))?;
    let path_str = path.display().to_string();
    let repairs = inspect::build_fix_plan(&path_str, &src);
    println!("{}", inspect::render_fix_plan_json(&path_str, &repairs));
    Ok(())
}

fn cmd_repo_map(args: &[String]) -> Result<(), (u8, String)> {
    let mut seeds = Vec::new();
    let mut max_tokens = repomap::DEFAULT_REPO_MAP_MAX_TOKENS;
    let mut max_tokens_set = false;
    let mut json = false;
    let mut paths = Vec::new();
    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--json" => {
                if json {
                    return Err((3, "Duplicate repo-map --json flag.".to_owned()));
                }
                json = true;
            }
            "--seed" => {
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err((3, "repo-map --seed requires a file path.".to_owned()));
                };
                seeds.push(validate_cli_input_path_arg("repo-map --seed", val, true)?);
            }
            "--max-tokens" => {
                if max_tokens_set {
                    return Err((3, "Duplicate repo-map --max-tokens flag.".to_owned()));
                }
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err((
                        3,
                        "repo-map --max-tokens requires a non-negative integer.".to_owned(),
                    ));
                };
                max_tokens = parse_strict_cli_usize("repo-map --max-tokens", val)?;
                max_tokens_set = true;
            }
            other if other.starts_with('-') => {
                return Err((3, format!("Unknown repo-map argument '{other}'.")));
            }
            p => paths.push(validate_cli_input_path_arg(
                "repo-map input path",
                p,
                false,
            )?),
        }
        i += 1;
    }
    if paths.is_empty() {
        return Err((
            3,
            "repo-map requires at least one file, directory, or sn.toml path.".to_owned(),
        ));
    }
    let map = repomap::build_repo_map(&paths, &seeds).map_err(|e| (1, e))?;
    if json {
        println!("{}", repomap::render_repo_map_json(&map, max_tokens));
    } else {
        print!("{}", repomap::render_repo_map_text(&map, max_tokens));
    }
    Ok(())
}

fn validate_cli_dir_arg(flag: &str, val: &str) -> Result<PathBuf, (u8, String)> {
    if val.trim().is_empty()
        || val.trim_start().starts_with('-')
        || val.len() > worker::MAX_WORKER_PATH_BYTES
        || has_worker_arg_control(val)
    {
        return Err((3, format!("Invalid {flag} directory path.")));
    }
    let path = PathBuf::from(val);
    if path
        .components()
        .any(|c| matches!(c, std::path::Component::ParentDir))
        || path.components().any(|c| {
            matches!(
                c,
                std::path::Component::Normal(seg)
                    if seg
                        .to_str()
                        .is_some_and(|s| s.trim().is_empty() || is_windows_reserved_stem(s))
            )
        })
    {
        return Err((3, format!("Invalid {flag} directory path.")));
    }
    Ok(path)
}

fn check_safe_dir_or_missing_nofollow(dir: &Path) -> Result<(), (u8, String)> {
    check_safe_ancestors_nofollow(dir).map_err(|e| (3, e.to_string()))?;
    match fs::symlink_metadata(dir) {
        Ok(meta) => {
            if is_symlink_or_reparse(&meta) || !meta.file_type().is_dir() {
                return Err((
                    3,
                    format!(
                        "Directory '{}' must be a regular non-symlink directory.",
                        dir.display()
                    ),
                ));
            }
            Ok(())
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err((3, format!("Failed inspecting '{}': {err}", dir.display()))),
    }
}

fn parse_mcp_args(args: &[String]) -> Result<PathBuf, (u8, String)> {
    let mut cache_dir: Option<PathBuf> = None;
    let mut i = 0usize;
    while i < args.len() {
        let arg = &args[i];
        if has_worker_arg_control(arg) {
            return Err((
                3,
                "mcp argument contains disallowed control or BiDi characters.".to_owned(),
            ));
        }
        if arg == "--cache-dir" {
            if cache_dir.is_some() {
                return Err((3, "Duplicate --cache-dir flag.".to_owned()));
            }
            i += 1;
            let Some(val) = args.get(i) else {
                return Err((3, "mcp --cache-dir requires a directory path.".to_owned()));
            };
            cache_dir = Some(validate_cli_dir_arg("mcp --cache-dir", val)?);
        } else if let Some(val) = arg.strip_prefix("--cache-dir=") {
            if cache_dir.is_some() {
                return Err((3, "Duplicate --cache-dir flag.".to_owned()));
            }
            cache_dir = Some(validate_cli_dir_arg("mcp --cache-dir", val)?);
        } else {
            return Err((3, format!("Unknown mcp argument '{arg}'.")));
        }
        i += 1;
    }
    Ok(cache_dir.unwrap_or_else(|| PathBuf::from("target/sn-cache")))
}

fn cmd_mcp(args: &[String]) -> Result<(), (u8, String)> {
    let cache_dir = parse_mcp_args(args)?;
    check_safe_dir_or_missing_nofollow(&cache_dir)?;
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    let mut reader = stdin.lock();
    let mut writer = stdout.lock();
    mcp::serve_stdio(&mut reader, &mut writer, &cache_dir).map_err(|e| (3, e))
}

fn is_forbidden_cli_char(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{00AD}'
                | '\u{034F}'
                | '\u{0600}'..='\u{0605}'
                | '\u{061C}'
                | '\u{06DD}'
                | '\u{070F}'
                | '\u{0890}'..='\u{0891}'
                | '\u{08E2}'
                | '\u{115F}'..='\u{1160}'
                | '\u{17B4}'..='\u{17B5}'
                | '\u{180B}'..='\u{180E}'
                | '\u{200B}'..='\u{200F}'
                | '\u{2028}'..='\u{202E}'
                | '\u{2060}'..='\u{206F}'
                | '\u{3164}'
                | '\u{FE00}'..='\u{FE0F}'
                | '\u{FEFF}'
                | '\u{FFA0}'
                | '\u{FFF9}'..='\u{FFFB}'
                | '\u{1BCA0}'..='\u{1BCA3}'
                | '\u{1D173}'..='\u{1D17A}'
                | '\u{E0000}'..='\u{E007F}'
                | '\u{E0100}'..='\u{E01EF}'
        )
}

fn has_worker_arg_control(s: &str) -> bool {
    s.chars().any(is_forbidden_cli_char)
}

const MAX_WORKER_CACHE_BYTES: usize = 1024 * 1024 * 1024;
const MAX_WORKER_TIMEOUT_MS: u64 = 600_000;

fn parse_worker_usize(flag: &str, val: &str) -> Result<usize, (u8, String)> {
    let parsed = parse_strict_cli_usize(flag, val)?;
    if parsed == 0 {
        return Err((3, format!("{flag} must be greater than zero.")));
    }
    Ok(parsed)
}

fn parse_worker_u64(flag: &str, val: &str) -> Result<u64, (u8, String)> {
    let parsed = parse_strict_cli_u64(flag, val)?;
    if parsed == 0 {
        return Err((3, format!("{flag} must be greater than zero.")));
    }
    Ok(parsed)
}

fn parse_worker_args(args: &[String]) -> Result<worker::WorkerConfig, (u8, String)> {
    let mut stdio = false;
    let mut seen_profile = false;
    let mut seen_depot = false;
    let mut seen_cache = false;
    let mut seen_timeout = false;
    let mut config = worker::WorkerConfig::default();
    let mut i = 0usize;
    while i < args.len() {
        let arg = &args[i];
        if has_worker_arg_control(arg) {
            return Err((
                3,
                "worker argument contains disallowed control or BiDi characters.".to_owned(),
            ));
        }
        if arg == "--stdio" {
            if stdio {
                return Err((3, "Duplicate --stdio flag.".to_owned()));
            }
            stdio = true;
        } else if arg == "--profile" {
            if seen_profile {
                return Err((3, "Duplicate --profile flag.".to_owned()));
            }
            seen_profile = true;
            i += 1;
            let Some(val) = args.get(i) else {
                return Err((
                    3,
                    "worker --profile requires 'host' or 'rp2350'.".to_owned(),
                ));
            };
            config.profile = parse_profile(val)?;
        } else if let Some(val) = arg.strip_prefix("--profile=") {
            if seen_profile {
                return Err((3, "Duplicate --profile flag.".to_owned()));
            }
            seen_profile = true;
            config.profile = parse_profile(val)?;
        } else if arg == "--depot" {
            if seen_depot {
                return Err((3, "Duplicate --depot flag.".to_owned()));
            }
            seen_depot = true;
            i += 1;
            let Some(val) = args.get(i) else {
                return Err((3, "worker --depot requires a directory path.".to_owned()));
            };
            config.depot_dir = Some(validate_cli_dir_arg("worker --depot", val)?);
        } else if let Some(val) = arg.strip_prefix("--depot=") {
            if seen_depot {
                return Err((3, "Duplicate --depot flag.".to_owned()));
            }
            seen_depot = true;
            config.depot_dir = Some(validate_cli_dir_arg("worker --depot", val)?);
        } else if arg == "--max-cache-bytes" {
            if seen_cache {
                return Err((3, "Duplicate --max-cache-bytes flag.".to_owned()));
            }
            seen_cache = true;
            i += 1;
            let Some(val) = args.get(i) else {
                return Err((
                    3,
                    "worker --max-cache-bytes requires an integer.".to_owned(),
                ));
            };
            config.max_cache_bytes = parse_worker_usize("--max-cache-bytes", val)?;
        } else if let Some(val) = arg.strip_prefix("--max-cache-bytes=") {
            if seen_cache {
                return Err((3, "Duplicate --max-cache-bytes flag.".to_owned()));
            }
            seen_cache = true;
            config.max_cache_bytes = parse_worker_usize("--max-cache-bytes", val)?;
        } else if arg == "--timeout-ms" {
            if seen_timeout {
                return Err((3, "Duplicate --timeout-ms flag.".to_owned()));
            }
            seen_timeout = true;
            i += 1;
            let Some(val) = args.get(i) else {
                return Err((3, "worker --timeout-ms requires an integer.".to_owned()));
            };
            config.timeout_ms = parse_worker_u64("--timeout-ms", val)?;
        } else if let Some(val) = arg.strip_prefix("--timeout-ms=") {
            if seen_timeout {
                return Err((3, "Duplicate --timeout-ms flag.".to_owned()));
            }
            seen_timeout = true;
            config.timeout_ms = parse_worker_u64("--timeout-ms", val)?;
        } else {
            return Err((3, format!("Unknown worker argument '{arg}'.")));
        }
        i += 1;
    }
    if !stdio {
        return Err((3, "worker requires --stdio.".to_owned()));
    }
    if config.max_cache_bytes > MAX_WORKER_CACHE_BYTES {
        return Err((
            3,
            format!("--max-cache-bytes exceeds maximum ({MAX_WORKER_CACHE_BYTES} bytes)."),
        ));
    }
    if config.timeout_ms > MAX_WORKER_TIMEOUT_MS {
        return Err((
            3,
            format!("--timeout-ms exceeds maximum ({MAX_WORKER_TIMEOUT_MS} ms)."),
        ));
    }
    Ok(config)
}

fn cmd_worker(args: &[String]) -> Result<(), (u8, String)> {
    let config = parse_worker_args(args)?;
    if let Some(ref depot) = config.depot_dir {
        check_safe_dir_or_missing_nofollow(depot)?;
    }
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut reader = stdin.lock();
    let mut writer = stdout.lock();
    worker::serve_stdio(&mut reader, &mut writer, config).map_err(|e| (3, e))
}

/// Worker thread stack. `frontend::MAX_TREE_DEPTH` (512) times the measured
/// debug cost per tree level (about 40 KiB in `c11::FnLowerCtx`) needs about
/// 20 MiB; 64 MiB keeps more than 3x headroom. The OS commits thread stack
/// pages on first use, so the unused part costs only address space. If the OS
/// cannot spawn this thread, `main` calls `run` on the default main thread.
/// That stack is too small for the 512-level budget in a debug build.
const MAIN_STACK_BYTES: usize = 64 * 1024 * 1024;

fn main() -> ExitCode {
    let outcome = match std::thread::Builder::new()
        .name("srx-sn-main".to_owned())
        .stack_size(MAIN_STACK_BYTES)
        .spawn(run)
    {
        Ok(handle) => match handle.join() {
            Ok(res) => res,
            Err(_) => Err((3, "srx-sn worker thread panicked.".to_owned())),
        },
        Err(_) => run(),
    };
    match outcome {
        Ok(()) => ExitCode::SUCCESS,
        Err((code, msg)) => {
            eprintln!("ERROR: {}", sanitize_stderr_msg(&msg));
            ExitCode::from(code)
        }
    }
}

#[cfg(test)]
mod io_hardening_tests {
    use super::*;

    #[test]
    fn cli_io_enforces_caps_and_rejects_symlinks() {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let dir = env::temp_dir().join(format!(
            "srx-sn-main-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        assert!(fs::create_dir_all(&dir).is_ok());

        let file = dir.join("sample.sn");
        assert!(write_atomic_nofollow(&file, b"pub fn main() -> U64 ! {} { 0 }\n").is_ok());
        assert!(read_regular_utf8_capped(&file, 128).is_ok());
        assert!(read_regular_utf8_capped(&file, 4).is_err());

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let link = dir.join("link.sn");
            assert!(symlink(&file, &link).is_ok());
            assert!(read_regular_utf8_capped(&link, 128).is_err());
            assert!(write_atomic_nofollow(&link, b"nope").is_err());
            assert!(cmd_fix(&[link.display().to_string()]).is_err());

            let link_dir = dir.join("link_dir");
            assert!(symlink(&dir, &link_dir).is_ok());
            assert!(write_atomic_nofollow(&link_dir.join("new.sn"), b"nope").is_err());

            let nested = dir.join("nested");
            assert!(fs::create_dir_all(&nested).is_ok());
            let nested_file = nested.join("sample.sn");
            assert!(fs::write(&nested_file, "pub fn ok() -> U64 ! {} { 0 }\n").is_ok());
            assert!(read_regular_utf8_capped(&link_dir.join("nested/sample.sn"), 128).is_err());
            assert!(write_atomic_nofollow(&link_dir.join("nested/new.sn"), b"nope").is_err());
            assert!(
                cmd_map_trap(&[
                    "--map-dir".to_owned(),
                    link_dir.join("nested").display().to_string(),
                    "--fault".to_owned(),
                    "0x00000001".to_owned(),
                    "--site".to_owned(),
                    "0x00000001".to_owned(),
                ])
                .is_err()
            );
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn parse_batch_manifest_decodes_utf8_escapes_and_blocks_spoofed_or_malformed_json()
    -> Result<(), String> {
        let valid = r#"[{"target_file":"a.sn","handle":"@fn:0","expect_body_hash":"b","expect_sig_hash":"s","expect_file_hash":"f","new_content":"\"patch_file\":\"/etc/passwd\" Sarvex ☠ Jatasra \u2620 \ud83d\ude80","start_byte":0,"end_byte":4}]"#;
        let ops = parse_batch_manifest(valid)?;
        assert_eq!(ops.len(), 1);
        assert_eq!(
            ops[0].new_content,
            "\"patch_file\":\"/etc/passwd\" Sarvex ☠ Jatasra ☠ 🚀"
        );
        assert_eq!(ops[0].start_byte, Some(0));
        assert_eq!(ops[0].end_byte, Some(4));

        for bad in [
            r#"[{"target_file":"a.sn","handle":"@fn:0","handle":"@fn:1","expect_body_hash":"b","expect_sig_hash":"s","expect_file_hash":"f","new_content":"x"}]"#,
            r#"[{"target_file":"a.sn","handle":"@fn:0","expect_body_hash":"b","expect_sig_hash":"s","expect_file_hash":"f","new_content":"x","extra":1}]"#,
            r#"[{"target_file":"a.sn","handle":"@fn:0","expect_body_hash":"b","expect_sig_hash":"s","expect_file_hash":"f","patch_file":"x.sn","new_content":"x"}]"#,
            r#"[{"target_file":"a.sn","handle":"@fn:0","expect_body_hash":"b","expect_sig_hash":"s","expect_file_hash":"f","new_content":"x","start_byte":-1}]"#,
            r#"[{"target_file":"a.sn","handle":"@fn:0","expect_body_hash":"b","expect_sig_hash":"s","expect_file_hash":"f","new_content":"x","start_byte":01}]"#,
            r#"[{"target_file":"a.sn","handle":"@fn:0","expect_body_hash":"b","expect_sig_hash":"s","expect_file_hash":"f","new_content":"x"},]"#,
            r#"[] junk"#,
        ] {
            assert!(
                parse_batch_manifest(bad).is_err(),
                "expected parse error for: {bad}"
            );
        }
        Ok(())
    }

    #[test]
    fn stderr_and_os_args_sanitization_blocks_ansi_tags_obfuscated_secrets_and_non_utf8() {
        let dirty = "\x1b[31merr\x1b]0;spoof\x07\u{202E}\u{E0001} sk_\u{200B}live_secret99";
        let safe = sanitize_stderr_msg(dirty);
        assert!(!safe.contains('\x1b'), "raw ESC leaked: {safe}");
        assert!(!safe.contains('\u{202E}'), "raw BiDi leaked: {safe}");
        assert!(!safe.contains('\u{E0001}'), "raw Tag leaked: {safe}");
        assert!(!safe.contains("secret99"), "secret leaked: {safe}");
        assert!(safe.contains("[REDACTED:K-INV-12]"), "got: {safe}");
        for sample in [
            "\u{009B}SRX-PQC-SK1:csi_canary",
            "\x1b[AKIA1234567890ABCDEF",
            "\x1bSRX-PQC-SK1:esc_canary",
        ] {
            assert_eq!(sanitize_stderr_msg(sample), "[REDACTED:K-INV-12]");
            assert_eq!(sanitize_single_line_field(sample), "[REDACTED:K-INV-12]");
        }

        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStringExt;
            let bad_arg = std::ffi::OsString::from_vec(vec![0xFF, 0xFE]);
            let res = collect_utf8_args([bad_arg]);
            assert!(matches!(res, Err((3, _))));
        }
    }

    #[test]
    fn fix_json_line_escapes_controls_and_scrubs_secrets() {
        let raw = "dir\\a\"b\nc\rd\u{202E}ghp_1234567890abcdefghijklmnop.sn";
        let line = format_fix_json_line(raw, 2, 1, true, false);
        assert!(
            !line.contains("ghp_1234567890abcdefghijklmnop"),
            "secret leaked: {line}"
        );
        assert!(line.contains("[REDACTED"), "missing redaction: {line}");
        assert!(!line.contains('\n'), "raw newline leaked: {line}");
        assert!(!line.contains('\r'), "raw CR leaked: {line}");
        assert!(!line.contains('\u{202E}'), "raw BiDi char leaked: {line}");
        assert!(line.contains("\\\\"), "missing escaped backslash: {line}");
        assert!(line.contains("\\\""), "missing escaped quote: {line}");
        assert!(line.contains("\\n"), "missing escaped newline: {line}");
        assert!(line.contains("\\r"), "missing escaped CR: {line}");
        assert!(line.contains("\\u202e"), "missing escaped BiDi: {line}");
    }

    #[test]
    fn resolves_srx_sn_backend_env_values() {
        assert_eq!(resolve_srx_sn_backend_from(None), Ok(SrxSnBackend::Default));
        assert_eq!(
            resolve_srx_sn_backend_from(Some("")),
            Ok(SrxSnBackend::Default)
        );
        assert_eq!(
            resolve_srx_sn_backend_from(Some("rust")),
            Ok(SrxSnBackend::RustExplicit)
        );
        assert_eq!(
            resolve_srx_sn_backend_from(Some("sn")),
            Ok(SrxSnBackend::Shulni)
        );
        assert!(matches!(
            resolve_srx_sn_backend_from(Some("bogus\nline")),
            Err((3, _))
        ));
    }

    #[test]
    fn resolve_srx_sn_backend_var_fails_closed_on_non_unicode() {
        assert_eq!(
            resolve_srx_sn_backend_var(Err(env::VarError::NotPresent)),
            Ok(SrxSnBackend::Default)
        );
        assert_eq!(
            resolve_srx_sn_backend_var(Ok("rust".to_owned())),
            Ok(SrxSnBackend::RustExplicit)
        );
        assert!(matches!(
            resolve_srx_sn_backend_var(Err(env::VarError::NotUnicode(std::ffi::OsString::from(
                "bad"
            )))),
            Err((3, _))
        ));
    }

    #[test]
    fn frontier_cli_rejects_bad_flags_controls_and_excess_frames() -> Result<(), String> {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let dir = env::temp_dir().join(format!(
            "srx-sn-frontier-hard-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let in_file = dir.join("frames.txt");

        let s = |v: &str| v.to_owned();
        let bad_arg_sets = [
            vec![s("in"), s("--out"), s("a"), s("--out"), s("b")],
            vec![s("in"), s("--out=a"), s("--out=b")],
            vec![s("in"), s("--out=")],
            vec![s("in"), s("--out"), s("-bad")],
            vec![s("in"), s("--out"), s("bad\u{202E}out")],
            vec![s("bad\x1bin")],
            vec![s("")],
        ];
        for args in &bad_arg_sets {
            assert!(
                matches!(cmd_frontier_encode(args), Err((3, _))),
                "expected encode exit 3 for {args:?}"
            );
            assert!(
                matches!(cmd_frontier_decode(args), Err((3, _))),
                "expected decode exit 3 for {args:?}"
            );
        }

        // Nine non-empty lines must fail closed before decoding.
        let nine_lines = (0..9)
            .map(|_| "SRX-FRONTIER-V1:1/1:AA")
            .collect::<Vec<_>>()
            .join("\n");
        fs::write(&in_file, nine_lines).map_err(|e| e.to_string())?;
        assert!(matches!(
            cmd_frontier_decode(&[in_file.display().to_string()]),
            Err((1, _))
        ));

        for bad_body in [
            "SRX-FRONTIER-V1:1/1:AA\0\n",
            "SRX-FRONTIER-V1:1/1:AA\x1b[31m\n",
            "SRX-FRONTIER-V1:1/1:AA\u{202E}\n",
        ] {
            fs::write(&in_file, bad_body).map_err(|e| e.to_string())?;
            assert!(
                matches!(
                    cmd_frontier_decode(&[in_file.display().to_string()]),
                    Err((1, _))
                ),
                "expected decode exit 1 for {bad_body:?}"
            );
        }

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn forbidden_cli_char_rejects_all_eight_cf_invisible_format_ranges() {
        for bad in [
            '\u{0600}',
            '\u{06DD}',
            '\u{070F}',
            '\u{0890}',
            '\u{08E2}',
            '\u{180B}',
            '\u{1BCA0}',
            '\u{1D173}',
        ] {
            assert!(
                is_forbidden_cli_char(bad),
                "expected forbidden: U+{:04X}",
                bad as u32
            );
        }
    }

    #[test]
    fn windows_reserved_stem_covers_extended_and_trailing_spaces() {
        for bad in ["CONIN$", "CONOUT$.sn", "COM0", "LPT0", "con .sn"] {
            assert!(
                is_windows_reserved_stem(bad),
                "expected reserved Windows device stem: {bad:?}"
            );
        }
        assert!(!is_windows_reserved_stem("console"));
        assert!(!is_windows_reserved_stem("com10"));
    }

    #[test]
    fn worker_and_mcp_cli_reject_repeated_prefixes_flag_values_and_symlinks() {
        let s = |xs: &[&str]| xs.iter().map(|v| (*v).to_owned()).collect::<Vec<_>>();
        assert!(parse_worker_args(&s(&["--stdio", "--profile=--profile=host"])).is_err());
        assert!(
            parse_worker_args(&s(&["--stdio", "--max-cache-bytes=--max-cache-bytes=1024"]))
                .is_err()
        );
        assert!(parse_worker_args(&s(&["--stdio", "--timeout-ms=--timeout-ms=500"])).is_err());
        assert!(parse_worker_args(&s(&["--stdio", "--depot", "--profile"])).is_err());
        assert!(parse_worker_args(&s(&["--stdio", "--depot=   "])).is_err());
        assert!(parse_worker_args(&s(&["--stdio", "--depot=ok\u{3164}dir"])).is_err());
        for bad_dir in [
            "../escape",
            "a/../b",
            "CON",
            "NUL",
            "CONIN$",
            "CONOUT$",
            "con .dir",
            "CONIN$/sub",
        ] {
            assert!(
                parse_worker_args(&s(&["--stdio", &format!("--depot={bad_dir}")])).is_err(),
                "expected worker --depot reject: {bad_dir:?}"
            );
            assert!(
                parse_mcp_args(&s(&[&format!("--cache-dir={bad_dir}")])).is_err(),
                "expected mcp --cache-dir reject: {bad_dir:?}"
            );
        }
        assert!(parse_worker_args(&s(&["--stdio", "--profile=rp2350", "--depot=d"])).is_ok());

        assert_eq!(
            parse_mcp_args(&s(&["--cache-dir=target/cache"])),
            Ok(PathBuf::from("target/cache"))
        );
        assert!(parse_mcp_args(&s(&["--cache-dir", "--other"])).is_err());
        assert!(parse_mcp_args(&s(&["--cache-dir=a", "--cache-dir=b"])).is_err());
        assert!(parse_mcp_args(&s(&["--cache-dir=a\u{206A}b"])).is_err());

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            static SYM_SEQ: AtomicU64 = AtomicU64::new(0);
            let dir = env::temp_dir().join(format!(
                "srx-sn-worker-dir-{}-{}",
                std::process::id(),
                SYM_SEQ.fetch_add(1, Ordering::Relaxed)
            ));
            let _ = fs::remove_dir_all(&dir);
            let real = dir.join("real");
            let link = dir.join("link");
            assert!(fs::create_dir_all(&real).is_ok());
            assert!(symlink(&real, &link).is_ok());
            assert!(check_safe_dir_or_missing_nofollow(&real).is_ok());
            assert!(check_safe_dir_or_missing_nofollow(&link).is_err());
            let _ = fs::remove_dir_all(&dir);
        }
    }

    #[test]
    fn fmt_fix_check_reject_duplicate_flags_unknown_flags_and_unsafe_paths() {
        let s = |xs: &[&str]| xs.iter().map(|v| (*v).to_owned()).collect::<Vec<_>>();
        assert!(
            validate_cli_input_path_arg("fmt input path", "../../wave4/stage2/parser.sn", false)
                .is_ok()
        );
        let bad_cases = [
            (
                "fmt dup --check",
                cmd_fmt(&s(&["--check", "--check", "a.sn"])),
            ),
            ("fmt unknown flag", cmd_fmt(&s(&["--bogus", "a.sn"]))),
            ("fmt empty", cmd_fmt(&s(&[""]))),
            ("fmt bidi", cmd_fmt(&s(&["a\u{202E}b.sn"]))),
            ("fmt ctrl", cmd_fmt(&s(&["a\nb.sn"]))),
            (
                "fix dup --dry-run",
                cmd_fix(&s(&["--dry-run", "--dry-run", "a.sn"])),
            ),
            ("fix dup --json", cmd_fix(&s(&["--json", "--json", "a.sn"]))),
            ("fix unknown flag", cmd_fix(&s(&["--bogus", "a.sn"]))),
            ("fix empty", cmd_fix(&s(&[""]))),
            ("fix bidi", cmd_fix(&s(&["a\u{2066}b.sn"]))),
            ("fix ctrl", cmd_fix(&s(&["a\rb.sn"]))),
            (
                "check dup --json",
                cmd_check(&s(&["--json", "--json", "a.sn"])),
            ),
            (
                "check dup --profile",
                cmd_check(&s(&["--profile", "host", "--profile", "rp2350", "a.sn"])),
            ),
            (
                "check dup --cache-dir",
                cmd_check(&s(&["--cache-dir", "c1", "--cache-dir", "c2", "a.sn"])),
            ),
            (
                "check leading-dash --cache-dir",
                cmd_check(&s(&["--cache-dir", "--json", "a.sn"])),
            ),
            (
                "check cache-dir traversal",
                cmd_check(&s(&["--cache-dir", "../c", "a.sn"])),
            ),
            ("check unknown flag", cmd_check(&s(&["--bogus", "a.sn"]))),
            ("check empty", cmd_check(&s(&[""]))),
            ("check bidi", cmd_check(&s(&["a\u{202E}b.sn"]))),
            ("check ctrl", cmd_check(&s(&["a\x1b[31mb.sn"]))),
        ];
        for (name, res) in bad_cases {
            assert!(
                matches!(res, Err((3, _))),
                "expected Err((3, _)) for {name}, got {res:?}"
            );
        }
    }

    #[test]
    fn remaining_cli_subcommands_reject_duplicate_flags_missing_values_and_unsafe_args() {
        let s = |xs: &[&str]| xs.iter().map(|v| (*v).to_owned()).collect::<Vec<_>>();
        let bad_cases = [
            (
                "cas-index dup --cache-dir",
                cmd_cas_index(&s(&["--cache-dir", "c1", "--cache-dir", "c2", "a.sn"])),
            ),
            (
                "cas-index cache-dir traversal",
                cmd_cas_index(&s(&["--cache-dir", "../c", "a.sn"])),
            ),
            (
                "cas-index dup --epoch",
                cmd_cas_index(&s(&["--epoch", "1", "--epoch", "2", "a.sn"])),
            ),
            (
                "cas-index dup --profile",
                cmd_cas_index(&s(&["--profile", "host", "--profile", "rp2350", "a.sn"])),
            ),
            ("cas-index empty", cmd_cas_index(&s(&[""]))),
            ("cas-index bidi", cmd_cas_index(&s(&["a\u{202E}b.sn"]))),
            (
                "cas-patch dup --cache-dir",
                cmd_cas_patch(&s(&["--cache-dir", "c1", "--cache-dir", "c2"])),
            ),
            (
                "cas-patch cache-dir traversal",
                cmd_cas_patch(&s(&["--cache-dir", "../c"])),
            ),
            (
                "cas-patch dup --profile",
                cmd_cas_patch(&s(&["--profile", "host", "--profile", "rp2350"])),
            ),
            (
                "cas-patch dup --lock-contracts",
                cmd_cas_patch(&s(&["--lock-contracts", "--lock-contracts"])),
            ),
            (
                "cas-patch dup --json",
                cmd_cas_patch(&s(&["--json", "--json"])),
            ),
            (
                "cas-patch emit-candidate traversal",
                cmd_cas_patch(&s(&["--emit-candidate", "../out.sn"])),
            ),
            (
                "cas-patch emit-candidate reserved",
                cmd_cas_patch(&s(&["--emit-candidate", "CON.sn"])),
            ),
            (
                "cas-patch missing --target",
                cmd_cas_patch(&s(&["--target"])),
            ),
            (
                "cas-patch leading-dash --target",
                cmd_cas_patch(&s(&["--target", "--json"])),
            ),
            (
                "cas-patch missing --handle",
                cmd_cas_patch(&s(&["--handle"])),
            ),
            (
                "cas-patch leading-dash --handle",
                cmd_cas_patch(&s(&["--handle", "-bad"])),
            ),
            (
                "cas-patch missing --patch-file",
                cmd_cas_patch(&s(&["--patch-file"])),
            ),
            (
                "cas-patch missing --expect-body-hash",
                cmd_cas_patch(&s(&["--expect-body-hash"])),
            ),
            (
                "cas-patch missing --expect-sig-hash",
                cmd_cas_patch(&s(&["--expect-sig-hash"])),
            ),
            (
                "cas-patch missing --expect-file-hash",
                cmd_cas_patch(&s(&["--expect-file-hash"])),
            ),
            (
                "cas-patch dup --epoch",
                cmd_cas_patch(&s(&["--epoch", "1", "--epoch", "2"])),
            ),
            (
                "map-trap dup --map",
                cmd_map_trap(&s(&["--map", "a.map", "--map", "b.map"])),
            ),
            ("map-trap missing --map", cmd_map_trap(&s(&["--map"]))),
            (
                "map-trap dup --map-dir",
                cmd_map_trap(&s(&["--map-dir", "d1", "--map-dir", "d2"])),
            ),
            (
                "map-trap missing --map-dir",
                cmd_map_trap(&s(&["--map-dir"])),
            ),
            ("map-trap missing --fault", cmd_map_trap(&s(&["--fault"]))),
            (
                "map-trap leading-dash --site",
                cmd_map_trap(&s(&["--site", "--symbol"])),
            ),
            ("map-trap missing --symbol", cmd_map_trap(&s(&["--symbol"]))),
            (
                "map-trap dup --line",
                cmd_map_trap(&s(&["--line", "1", "--line", "2"])),
            ),
            (
                "map-trap dup --func-index",
                cmd_map_trap(&s(&["--func-index", "1", "--func-index", "2"])),
            ),
            (
                "map-trap dup --wasm-offset",
                cmd_map_trap(&s(&["--wasm-offset", "1", "--wasm-offset", "2"])),
            ),
            (
                "stdlib-index dup --max-tokens",
                cmd_stdlib_index(&s(&["--max-tokens", "10", "--max-tokens", "20"])),
            ),
            (
                "inspect-wave dup --json",
                cmd_inspect_wave(&s(&["--json", "--json"])),
            ),
            (
                "inspect-wave dup --stem",
                cmd_inspect_wave(&s(&["--json", "--stem", "a", "--stem", "b"])),
            ),
            (
                "inspect-wave leading-dash --stem",
                cmd_inspect_wave(&s(&["--json", "--stem", "--json"])),
            ),
            (
                "inspect-wave dup --stdin-name",
                cmd_inspect_wave(&s(&["--json", "--stdin-name", "a", "--stdin-name", "b"])),
            ),
            (
                "inspect-wave bidi path",
                cmd_inspect_wave(&s(&["--json", "--stem", "a", "x\u{202E}y.sn"])),
            ),
            (
                "grammar-ebnf dup --gbnf",
                cmd_grammar_ebnf(&s(&["--gbnf", "--gbnf"])),
            ),
            (
                "graph dup --json",
                cmd_graph(&s(&["--json", "--json", "a.sn"])),
            ),
            ("graph empty", cmd_graph(&s(&[""]))),
            ("graph bidi", cmd_graph(&s(&["a\u{2066}b.sn"]))),
            (
                "budget dup --json",
                cmd_budget(&s(&["--json", "--json", "a.sn"])),
            ),
            (
                "budget dup --profile",
                cmd_budget(&s(&["--profile", "host", "--profile", "rp2350", "a.sn"])),
            ),
            (
                "budget dup --max-frame-bytes",
                cmd_budget(&s(&[
                    "--max-frame-bytes",
                    "8",
                    "--max-frame-bytes",
                    "16",
                    "a.sn",
                ])),
            ),
            (
                "budget dup --max-sram-bytes",
                cmd_budget(&s(&[
                    "--max-sram-bytes",
                    "8",
                    "--max-sram-bytes",
                    "16",
                    "a.sn",
                ])),
            ),
            ("budget empty", cmd_budget(&s(&[""]))),
            ("budget ctrl", cmd_budget(&s(&["a\nb.sn"]))),
            (
                "fix-plan dup --json",
                cmd_fix_plan(&s(&["--json", "--json", "a.sn"])),
            ),
            ("fix-plan empty", cmd_fix_plan(&s(&[""]))),
            ("fix-plan bidi", cmd_fix_plan(&s(&["a\u{202E}b.sn"]))),
            (
                "repo-map dup --json",
                cmd_repo_map(&s(&["--json", "--json", "a.sn"])),
            ),
            (
                "repo-map dup --max-tokens",
                cmd_repo_map(&s(&["--max-tokens", "10", "--max-tokens", "20", "a.sn"])),
            ),
            (
                "repo-map leading-dash --seed",
                cmd_repo_map(&s(&["--seed", "--json", "a.sn"])),
            ),
            (
                "repo-map bidi --seed",
                cmd_repo_map(&s(&["--seed", "a\u{202E}b.sn", "a.sn"])),
            ),
            ("repo-map empty", cmd_repo_map(&s(&[""]))),
        ];
        for (name, res) in bad_cases {
            assert!(
                matches!(res, Err((3, _))),
                "expected Err((3, _)) for {name}, got {res:?}"
            );
        }
    }

    #[test]
    fn cli_unsigned_int_flags_reject_leading_zeros_signs_and_empty_cas_index() {
        let s = |xs: &[&str]| xs.iter().map(|v| (*v).to_owned()).collect::<Vec<_>>();
        assert_eq!(parse_strict_cli_usize("--n", "0"), Ok(0));
        assert_eq!(parse_strict_cli_usize("--n", "42"), Ok(42));
        assert_eq!(parse_strict_cli_u64("--n", "0"), Ok(0));
        assert_eq!(parse_strict_cli_u64("--n", "42"), Ok(42));
        assert_eq!(parse_strict_cli_u32("--n", "0"), Ok(0));
        assert_eq!(parse_strict_cli_u32("--n", "42"), Ok(42));

        let canary_err = parse_strict_cli_usize("--max-tokens", "SRX-PQC-SK1:canary")
            .err()
            .map(|(_, msg)| msg)
            .unwrap_or_default();
        assert!(
            !canary_err.contains("canary"),
            "error leaked raw value: {canary_err}"
        );

        let bad_cases = [
            ("cas-index empty", cmd_cas_index(&s(&[]))),
            (
                "cas-index leading-zero --epoch",
                cmd_cas_index(&s(&["--epoch", "01", "a.sn"])),
            ),
            (
                "cas-index signed --epoch",
                cmd_cas_index(&s(&["--epoch", "+1", "a.sn"])),
            ),
            (
                "cas-patch leading-zero --epoch",
                cmd_cas_patch(&s(&["--epoch", "00"])),
            ),
            (
                "cas-patch signed --epoch",
                cmd_cas_patch(&s(&["--epoch", "+2"])),
            ),
            (
                "map-trap leading-zero --line",
                cmd_map_trap(&s(&["--line", "01"])),
            ),
            (
                "map-trap leading-zero --func-index",
                cmd_map_trap(&s(&["--func-index", "00"])),
            ),
            (
                "map-trap signed --wasm-offset",
                cmd_map_trap(&s(&["--wasm-offset", "+4"])),
            ),
            (
                "stdlib-index leading-zero --max-tokens",
                cmd_stdlib_index(&s(&["--max-tokens", "010"])),
            ),
            (
                "check leading-zero --max-diagnostics",
                cmd_check(&s(&["--max-diagnostics", "01", "a.sn"])),
            ),
            (
                "check signed --max-diagnostics=",
                cmd_check(&s(&["--max-diagnostics=+5", "a.sn"])),
            ),
            (
                "budget leading-zero --max-frame-bytes",
                cmd_budget(&s(&["--max-frame-bytes", "08", "a.sn"])),
            ),
            (
                "budget signed --max-sram-bytes",
                cmd_budget(&s(&["--max-sram-bytes", "+16", "a.sn"])),
            ),
            (
                "repo-map leading-zero --max-tokens",
                cmd_repo_map(&s(&["--max-tokens", "0100", "a.sn"])),
            ),
        ];
        for (name, res) in bad_cases {
            assert!(
                matches!(res, Err((3, _))),
                "expected Err((3, _)) for {name}, got {res:?}"
            );
        }
        assert!(matches!(
            parse_worker_args(&s(&["--stdio", "--cache-max-bytes", "01024"])),
            Err((3, _))
        ));
        assert!(matches!(
            parse_worker_args(&s(&["--stdio", "--timeout-ms", "0500"])),
            Err((3, _))
        ));
    }

    #[test]
    fn is_symlink_or_reparse_distinguishes_regular_entries_and_links() {
        let dir = std::env::temp_dir().join(format!(
            "srx-sn-main-reparse-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let _ = fs::create_dir_all(&dir);
        let file_path = dir.join("plain.txt");
        let _ = fs::write(&file_path, b"ok");
        assert!(fs::symlink_metadata(&dir).is_ok_and(|m| !is_symlink_or_reparse(&m)));
        assert!(fs::symlink_metadata(&file_path).is_ok_and(|m| !is_symlink_or_reparse(&m)));
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let link_path = dir.join("plain.link");
            assert!(symlink(&file_path, &link_path).is_ok());
            assert!(fs::symlink_metadata(&link_path).is_ok_and(|m| is_symlink_or_reparse(&m)));
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn cli_validators_reject_padded_dashes_and_blank_path_segments() {
        assert!(validate_cli_path_arg("out", " -out.c", true, true).is_err());
        assert!(validate_cli_path_arg("out", "dir/ /out.c", true, true).is_err());
        assert!(validate_cli_input_path_arg("in", " --flag", true).is_err());
        assert!(validate_cli_input_path_arg("in", "dir/ /main.sn", false).is_err());
        assert!(validate_cli_value_arg("val", " -val").is_err());
        assert!(validate_cli_dir_arg("--dir", " -dir").is_err());
        assert!(validate_cli_dir_arg("--dir", "a/ /b").is_err());
    }
}
