//! Zero-dependency pure-Rust release pipeline for Shulni (`dist`, `smoke`, `assemble`, `verify`).

use crate::sha256::sha256_file;
use crate::{
    is_real_dir, read_regular_utf8_capped, reject_symlink_ancestors, write_atomic_nofollow,
};
use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::fs::{self, DirEntry, OpenOptions};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

const REPO_URL: &str = "https://github.com/Tantrh/shulni";
const PENDING: &str = "<SHA256_PENDING>";
const RELEASE_BINS: &[&str] = &["srx-sn", "sn-lsp", "sn-bridge", "sn-reg"];
const MAX_RELEASE_META_BYTES: u64 = 4 * 1024 * 1024;
const MAX_DIR_ENTRIES: usize = 4096;
const MAX_COPY_DEPTH: usize = 32;
const MAX_COPY_ENTRIES: usize = 16_384;
const MAX_ARCHIVE_ENTRY_BYTES: usize = 1_024;
const MAX_RELEASE_FILE_BYTES: u64 = 64 * 1024 * 1024;
const MAX_RELEASE_EXEC_BYTES: u64 = 512 * 1024 * 1024;

fn is_real_file(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .is_ok_and(|m| !crate::is_symlink_or_reparse(&m) && m.file_type().is_file())
}

fn open_regular_nofollow(path: &Path) -> Result<fs::File, String> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        reject_symlink_ancestors(parent)?;
    }
    let meta = fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    if crate::is_symlink_or_reparse(&meta) || !meta.file_type().is_file() {
        return Err(format!(
            "path '{}' must be a regular non-symlink file",
            path.display()
        ));
    }
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(crate::unix_o_nofollow() | crate::unix_o_nonblock());
    }
    let file = opts.open(path).map_err(|e| e.to_string())?;
    let fmeta = file.metadata().map_err(|e| e.to_string())?;
    if !fmeta.file_type().is_file() {
        return Err(format!("path '{}' is not a regular file", path.display()));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.dev() != fmeta.dev() || meta.ino() != fmeta.ino() {
            return Err(format!(
                "path '{}' changed during open (TOCTOU rejected)",
                path.display()
            ));
        }
    }
    Ok(file)
}

fn read_dir_bounded(dir: &Path, max_entries: usize) -> Result<Vec<DirEntry>, String> {
    if !is_real_dir(dir) {
        return Err(format!(
            "directory '{}' must be a regular non-symlink directory",
            dir.display()
        ));
    }
    let mut out = Vec::new();
    for entry in fs::read_dir(dir).map_err(|e| format!("Cannot read {}: {e}", dir.display()))? {
        if out.len() >= max_entries {
            return Err(format!(
                "Directory {} exceeds {max_entries} entry limit",
                dir.display()
            ));
        }
        let entry = entry.map_err(|e| format!("Cannot iterate {}: {e}", dir.display()))?;
        out.push(entry);
    }
    out.sort_by_key(DirEntry::file_name);
    Ok(out)
}

fn is_windows_reserved_stem(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name).trim_end_matches(' ');
    let lower = stem.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "con"
            | "prn"
            | "aux"
            | "nul"
            | "conin$"
            | "conout$"
            | "com0"
            | "com1"
            | "com2"
            | "com3"
            | "com4"
            | "com5"
            | "com6"
            | "com7"
            | "com8"
            | "com9"
            | "lpt0"
            | "lpt1"
            | "lpt2"
            | "lpt3"
            | "lpt4"
            | "lpt5"
            | "lpt6"
            | "lpt7"
            | "lpt8"
            | "lpt9"
    )
}

fn is_safe_artifact_filename(name: &str) -> bool {
    if name.is_empty()
        || name.starts_with('-')
        || name.starts_with('.')
        || name.ends_with('.')
        || name.starts_with(' ')
        || name.ends_with(' ')
        || name.eq_ignore_ascii_case("SHA256SUMS")
        || name.eq_ignore_ascii_case("SHA256SUMS.sig")
        || name.contains('/')
        || name.contains('\\')
        || name.contains(':')
        || name.contains('\0')
        || name.chars().any(crate::is_control_or_invisible)
        || is_windows_reserved_stem(name)
    {
        return false;
    }
    let mut comps = Path::new(name).components();
    matches!(comps.next(), Some(Component::Normal(_))) && comps.next().is_none()
}

pub fn channel_for_version(version: &str) -> &'static str {
    if version.contains("-alpha.") {
        "alpha"
    } else if version.contains("-beta.") {
        "beta"
    } else if version.contains("-rc.") {
        "rc"
    } else {
        "stable"
    }
}

pub fn run(repo_root: &Path, args: &[String]) -> Result<(), String> {
    let Some(sub) = args.first().map(String::as_str) else {
        print_usage();
        return Err("Missing release subcommand.".to_owned());
    };
    match sub {
        "prepare" => crate::version::prepare(repo_root, &args[1..]),
        "dist" => cmd_dist(repo_root, &args[1..]),
        "smoke" => cmd_smoke(&args[1..]),
        "assemble" => cmd_assemble(repo_root, &args[1..]),
        "verify" => cmd_verify(&args[1..]),
        "-h" | "--help" | "help" => {
            print_usage();
            Ok(())
        }
        other => {
            print_usage();
            Err(format!("Unknown release subcommand '{other}'."))
        }
    }
}

fn print_usage() {
    println!("Usage: cargo xtask release <prepare|dist|smoke|assemble|verify> [args]");
    println!("  prepare <version> [--dry-run]");
    println!(
        "  dist --triple <t> [--profile dist|release] [--out <dir>] [--srx-sn-bin <path>] [--dry-run]"
    );
    println!("  smoke --archive <path>");
    println!("  assemble [--out <dir>]");
    println!("  verify [--out <dir>] [--signers <path> --principal <id>]");
}

fn next_val<'a>(args: &'a [String], idx: &mut usize, flag: &str) -> Result<&'a str, String> {
    *idx += 1;
    args.get(*idx)
        .map(String::as_str)
        .ok_or_else(|| format!("{flag} requires a value."))
}

fn resolve_abs(path: &Path) -> Result<PathBuf, String> {
    if path.is_absolute() {
        return Ok(path.to_path_buf());
    }
    let cwd = env::current_dir().map_err(|e| format!("Cannot read cwd: {e}"))?;
    Ok(cwd.join(path))
}

const MAX_RELEASE_PATH_BYTES: usize = 4_096;

fn validate_path_arg(raw: &str, flag: &str) -> Result<PathBuf, String> {
    if raw.trim().is_empty()
        || raw != raw.trim()
        || raw.len() > MAX_RELEASE_PATH_BYTES
        || raw.starts_with('-')
        || raw.chars().any(crate::is_control_or_invisible)
    {
        return Err(format!("Invalid {flag} path value."));
    }
    for comp in Path::new(raw).components() {
        if let Component::Normal(os) = comp {
            let Some(seg) = os.to_str() else {
                return Err(format!("Invalid {flag} path value."));
            };
            if seg.split(['/', '\\']).any(|sub| {
                sub.contains(':')
                    || sub.ends_with(' ')
                    || (sub.ends_with('.') && sub != "." && sub != "..")
                    || is_windows_reserved_stem(sub)
            }) {
                return Err(format!("Invalid {flag} path value."));
            }
        }
    }
    resolve_abs(Path::new(raw))
}

fn sanitize_err_token(raw: &str) -> String {
    crate::scrub_terminal_text(raw, 64, false)
        .chars()
        .map(|c| if matches!(c, '\n' | '\t') { ' ' } else { c })
        .collect()
}

fn validate_version(version: &str) -> Result<(), String> {
    if version.is_empty()
        || version.len() > 64
        || !version.as_bytes()[0].is_ascii_digit()
        || version.contains("..")
        || version
            .chars()
            .any(|c| !(c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+')))
    {
        return Err(format!(
            "Invalid release version '{}'.",
            sanitize_err_token(version)
        ));
    }
    Ok(())
}

fn validate_triple(triple: &str) -> Result<(), String> {
    if triple.is_empty()
        || triple.len() > 128
        || triple.starts_with('-')
        || triple.contains("..")
        || triple
            .chars()
            .any(|c| !(c.is_ascii_alphanumeric() || matches!(c, '-' | '_')))
    {
        return Err(format!(
            "Invalid target triple '{}'.",
            sanitize_err_token(triple)
        ));
    }
    Ok(())
}

fn run_cmd(mut cmd: Command, label: &str) -> Result<(), String> {
    let status = cmd
        .status()
        .map_err(|e| format!("Failed to execute {label}: {e}"))?;
    if !status.success() {
        return Err(format!("{label} exited with status {status}."));
    }
    Ok(())
}

fn host_triple() -> String {
    match (env::consts::ARCH, env::consts::OS) {
        ("aarch64", "macos") => "aarch64-apple-darwin".to_owned(),
        ("x86_64", "macos") => "x86_64-apple-darwin".to_owned(),
        ("x86_64", "linux") => "x86_64-unknown-linux-gnu".to_owned(),
        ("aarch64", "linux") => "aarch64-unknown-linux-gnu".to_owned(),
        ("x86_64", "windows") => "x86_64-pc-windows-msvc".to_owned(),
        ("aarch64", "windows") => "aarch64-pc-windows-msvc".to_owned(),
        (a, o) => format!("{a}-unknown-{o}"),
    }
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<(), String> {
    let mut copied = 0usize;
    copy_dir_recursive_bounded(src, dst, 0, &mut copied)
}

fn copy_dir_recursive_bounded(
    src: &Path,
    dst: &Path,
    depth: usize,
    copied: &mut usize,
) -> Result<(), String> {
    if depth > MAX_COPY_DEPTH {
        return Err(format!(
            "Directory recursion exceeded {MAX_COPY_DEPTH} levels at {}",
            src.display()
        ));
    }
    crate::ensure_safe_dir_nofollow(dst)?;
    let entries = read_dir_bounded(src, MAX_DIR_ENTRIES)?;
    for entry in entries {
        if *copied >= MAX_COPY_ENTRIES {
            return Err(format!(
                "Copy tree exceeded {MAX_COPY_ENTRIES} entries at {}",
                src.display()
            ));
        }
        *copied += 1;
        let from = entry.path();
        let to = dst.join(entry.file_name());
        let meta = fs::symlink_metadata(&from)
            .map_err(|e| format!("Cannot stat {}: {e}", from.display()))?;
        if crate::is_symlink_or_reparse(&meta) {
            continue;
        }
        if meta.is_dir() {
            copy_dir_recursive_bounded(&from, &to, depth + 1, copied)?;
        } else if meta.is_file() {
            let bytes = crate::read_regular_bytes_capped(&from, MAX_RELEASE_FILE_BYTES)?;
            crate::write_atomic_nofollow(&to, &bytes)?;
        }
    }
    Ok(())
}

fn copy_exec(src: &Path, dst: &Path, is_win: bool) -> Result<(), String> {
    if let Some(sp) = src.parent().filter(|p| !p.as_os_str().is_empty()) {
        reject_symlink_ancestors(sp)?;
    }
    if !is_real_file(src) {
        return Err(format!(
            "source executable '{}' must be a regular non-symlink file",
            src.display()
        ));
    }
    if let Some(parent) = dst.parent().filter(|p| !p.as_os_str().is_empty()) {
        crate::ensure_safe_dir_nofollow(parent)?;
    }
    let bytes = crate::read_regular_bytes_capped(src, MAX_RELEASE_EXEC_BYTES)?;
    crate::write_atomic_nofollow(dst, &bytes)?;
    #[cfg(unix)]
    if !is_win {
        use std::os::unix::fs::PermissionsExt;
        let file = open_regular_nofollow(dst)?;
        let meta = file
            .metadata()
            .map_err(|e| format!("Cannot stat {}: {e}", dst.display()))?;
        if crate::is_symlink_or_reparse(&meta) || !meta.file_type().is_file() {
            return Err(format!(
                "Refusing to chmod symlink or non-regular file '{}'",
                dst.display()
            ));
        }
        let mut perms = meta.permissions();
        perms.set_mode(0o755);
        file.set_permissions(perms)
            .map_err(|e| format!("Cannot chmod {}: {e}", dst.display()))?;
    }
    #[cfg(not(unix))]
    let _ = is_win;
    Ok(())
}

fn prepare_archive_output(abs_out: &Path, remove_existing: bool) -> Result<(), String> {
    if let Some(parent) = abs_out.parent().filter(|p| !p.as_os_str().is_empty()) {
        reject_symlink_ancestors(parent)?;
    }
    match fs::symlink_metadata(abs_out) {
        Ok(meta) => {
            if crate::is_symlink_or_reparse(&meta) || !meta.file_type().is_file() {
                return Err(format!(
                    "archive output path '{}' must be a regular non-symlink file",
                    abs_out.display()
                ));
            }
            if remove_existing {
                fs::remove_file(abs_out)
                    .map_err(|e| format!("Cannot remove {}: {e}", abs_out.display()))?;
            }
            Ok(())
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("Cannot stat {}: {e}", abs_out.display())),
    }
}

fn create_tar_gz(stage: &Path, out_file: &Path) -> Result<(), String> {
    let abs_out = resolve_abs(out_file)?;
    let abs_stage = resolve_abs(stage)?;
    prepare_archive_output(&abs_out, false)?;
    let mut cmd = Command::new("tar");
    cmd.arg("-czf")
        .arg(&abs_out)
        .arg("-C")
        .arg(&abs_stage)
        .arg(".");
    run_cmd(cmd, "tar")
}

fn create_zip(stage: &Path, out_file: &Path) -> Result<(), String> {
    let abs_out = resolve_abs(out_file)?;
    let abs_stage = resolve_abs(stage)?;
    prepare_archive_output(&abs_out, true)?;
    if cfg!(windows) {
        let src_glob = abs_stage.join("*");
        let mut cmd = Command::new("pwsh");
        cmd.env("SRX_ZIP_SRC", &src_glob)
            .env("SRX_ZIP_DST", &abs_out)
            .args([
                "-NoProfile",
                "-Command",
                "Compress-Archive -Path $env:SRX_ZIP_SRC -DestinationPath $env:SRX_ZIP_DST -Force",
            ]);
        run_cmd(cmd, "pwsh Compress-Archive")
    } else {
        let mut cmd = Command::new("zip");
        cmd.current_dir(&abs_stage)
            .arg("-rq")
            .arg(&abs_out)
            .arg(".");
        run_cmd(cmd, "zip")
    }
}

fn dist_build_plan(repo_root: &Path, has_external_srx_sn: bool) -> Vec<&'static str> {
    let mut pkgs = Vec::new();
    if !has_external_srx_sn && is_real_file(&repo_root.join("crates/srx-sn/Cargo.toml")) {
        pkgs.push("srx-sn");
    }
    pkgs.push("sn-bridge");
    pkgs.push("sn-reg");
    pkgs
}

fn cmd_dist(repo_root: &Path, args: &[String]) -> Result<(), String> {
    let version = crate::read_version(repo_root)?;
    validate_version(&version)?;
    let mut triples: Vec<String> = Vec::new();
    let mut seen_triples: BTreeSet<String> = BTreeSet::new();
    let mut profile: Option<String> = None;
    let mut out_dir_opt: Option<PathBuf> = None;
    let mut srx_sn_bin_opt: Option<PathBuf> = None;
    let mut dry_run = false;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--triple" => {
                let raw = next_val(args, &mut i, "--triple")?;
                validate_triple(raw)?;
                if !seen_triples.insert(raw.to_owned()) {
                    return Err(format!("Duplicate --triple '{raw}'."));
                }
                triples.push(raw.to_owned());
            }
            "--profile" => {
                if profile.is_some() {
                    return Err("Duplicate --profile flag.".to_owned());
                }
                let raw = next_val(args, &mut i, "--profile")?;
                if !matches!(raw, "dist" | "release") {
                    return Err(format!("Invalid --profile '{raw}'. Use dist or release."));
                }
                profile = Some(raw.to_owned());
            }
            "--out" => {
                if out_dir_opt.is_some() {
                    return Err("Duplicate --out flag.".to_owned());
                }
                let raw = next_val(args, &mut i, "--out")?;
                out_dir_opt = Some(validate_path_arg(raw, "--out")?);
            }
            "--srx-sn-bin" => {
                if srx_sn_bin_opt.is_some() {
                    return Err("Duplicate --srx-sn-bin flag.".to_owned());
                }
                let raw = next_val(args, &mut i, "--srx-sn-bin")?;
                srx_sn_bin_opt = Some(validate_path_arg(raw, "--srx-sn-bin")?);
            }
            "--dry-run" => {
                if dry_run {
                    return Err("Duplicate --dry-run flag.".to_owned());
                }
                dry_run = true;
            }
            other => return Err(format!("Unknown release dist argument '{other}'.")),
        }
        i += 1;
    }

    let profile = profile.unwrap_or_else(|| "dist".to_owned());
    let out_dir = out_dir_opt.unwrap_or_else(|| repo_root.join("dist").join(format!("v{version}")));
    if let Some(ref ext_bin) = srx_sn_bin_opt
        && !dry_run
    {
        ensure_regular_safe(ext_bin, "--srx-sn-bin")?;
    }

    if triples.is_empty() {
        triples.push(host_triple());
    }
    if dry_run {
        let pkgs = dist_build_plan(repo_root, srx_sn_bin_opt.is_some());
        println!(
            "[shulni dist v{version}] dry-run profile={profile} out={} triples={} pkgs={} lsp=zero-oracle",
            out_dir.display(),
            triples.join(", "),
            pkgs.join(",")
        );
        return Ok(());
    }

    crate::ensure_safe_dir_nofollow(&out_dir)?;
    let host = host_triple();
    let oracle_present = is_real_file(&repo_root.join("crates/srx-sn/Cargo.toml"));
    let build_pkgs = dist_build_plan(repo_root, srx_sn_bin_opt.is_some());

    for triple in &triples {
        let is_musl = triple.contains("-linux-musl");
        let is_win = triple.contains("windows");
        let use_zig = is_musl || (triple.contains("-linux-gnu") && triple != &host);

        let build_verb = if use_zig { "zigbuild" } else { "build" };
        let build_label = if use_zig {
            "cargo zigbuild"
        } else {
            "cargo build"
        };

        let mut cmd = Command::new("cargo");
        cmd.current_dir(repo_root).arg(build_verb);
        if profile == "release" {
            cmd.arg("--release");
        } else {
            cmd.args(["--profile", &profile]);
        }
        cmd.args(["--target", triple]);
        for pkg in &build_pkgs {
            cmd.args(["-p", pkg]);
        }
        run_cmd(cmd, build_label)?;

        let mut lsp_cmd = Command::new("cargo");
        lsp_cmd.current_dir(repo_root).arg(build_verb);
        if profile == "release" {
            lsp_cmd.arg("--release");
        } else {
            lsp_cmd.args(["--profile", &profile]);
        }
        lsp_cmd.args(["--target", triple, "--no-default-features", "-p", "sn-lsp"]);
        run_cmd(lsp_cmd, build_label)?;

        let bin_dir = repo_root.join("target").join(triple).join(&profile);
        let stage = out_dir.join(format!("stage-{triple}"));
        match fs::symlink_metadata(&stage) {
            Ok(meta) => {
                if crate::is_symlink_or_reparse(&meta) || !meta.file_type().is_dir() {
                    return Err(format!(
                        "stage path '{}' must be a regular non-symlink directory",
                        stage.display()
                    ));
                }
                fs::remove_dir_all(&stage)
                    .map_err(|e| format!("Cannot clean {}: {e}", stage.display()))?;
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("Cannot stat {}: {e}", stage.display())),
        }
        crate::ensure_safe_dir_nofollow(&stage)?;

        for bin in RELEASE_BINS {
            let name = if is_win {
                format!("{bin}.exe")
            } else {
                (*bin).to_owned()
            };
            let dst = if is_win {
                stage.join(&name)
            } else {
                stage.join("bin").join(&name)
            };
            let src = if *bin == "srx-sn" {
                if let Some(ref ext_bin) = srx_sn_bin_opt {
                    ext_bin.clone()
                } else if !oracle_present {
                    let boot = repo_root.join("target/bootstrap").join(&name);
                    ensure_regular_safe(&boot, "bootstrap srx-sn (ADR-0009)")?;
                    boot
                } else {
                    bin_dir.join(&name)
                }
            } else {
                bin_dir.join(&name)
            };
            copy_exec(&src, &dst, is_win)?;
        }

        let stdlib_src = repo_root.join("stdlib");
        if crate::is_real_dir(&stdlib_src) {
            let stdlib_dst = if is_win {
                stage.join("stdlib")
            } else {
                stage.join("share/shulni/stdlib")
            };
            copy_dir_recursive(&stdlib_src, &stdlib_dst)?;
        }
        for doc in ["LICENSE", "NOTICE", "README.md"] {
            let p = repo_root.join(doc);
            if is_real_file(&p) {
                let bytes = crate::read_regular_bytes_capped(&p, MAX_RELEASE_FILE_BYTES)?;
                crate::write_atomic_nofollow(&stage.join(doc), &bytes)?;
            }
        }

        let archive_path = if is_win {
            let path = out_dir.join(format!("shulni-v{version}-{triple}.zip"));
            create_zip(&stage, &path)?;
            path
        } else {
            let path = out_dir.join(format!("shulni-v{version}-{triple}.tar.gz"));
            create_tar_gz(&stage, &path)?;
            path
        };
        let _ = fs::remove_dir_all(&stage);
        println!("OK: built {}", archive_path.display());
    }
    Ok(())
}

fn validate_archive_entry_path(raw: &str) -> Result<(), String> {
    let no_cr = raw.strip_suffix('\r').unwrap_or(raw);
    let entry = no_cr.trim();
    if entry.is_empty() {
        return Ok(());
    }
    if no_cr.ends_with(' ') || no_cr.starts_with(' ') {
        return Err(format!(
            "Unsafe leading or trailing space in archive path: '{}'",
            crate::scrub_terminal_text(entry, 128, false)
        ));
    }
    if entry.len() > MAX_ARCHIVE_ENTRY_BYTES {
        return Err(format!(
            "Archive path exceeds {MAX_ARCHIVE_ENTRY_BYTES} byte cap."
        ));
    }
    if entry.chars().any(crate::is_control_or_invisible) {
        return Err("Unsafe control or invisible character in archive path.".to_owned());
    }
    let safe_entry = crate::scrub_terminal_text(entry, 128, false);
    if entry.starts_with('/') || entry.starts_with('\\') || entry.contains(':') {
        return Err(format!(
            "Unsafe absolute or drive archive path: '{safe_entry}'"
        ));
    }
    for seg in entry.split(['/', '\\']) {
        if seg == ".." {
            return Err(format!(
                "Unsafe parent traversal in archive: '{safe_entry}'"
            ));
        }
        if !seg.is_empty() && seg != "." && is_windows_reserved_stem(seg) {
            return Err(format!(
                "Unsafe Windows reserved filename in archive: '{safe_entry}'"
            ));
        }
        if !seg.is_empty() && seg != "." && (seg.ends_with('.') || seg.ends_with(' ')) {
            return Err(format!(
                "Unsafe trailing dot or space in archive path: '{safe_entry}'"
            ));
        }
    }
    Ok(())
}

fn normalize_archive_key(raw: &str) -> Option<String> {
    let mut norm = raw.trim();
    loop {
        if let Some(rest) = norm.strip_prefix("./") {
            norm = rest;
        } else if let Some(rest) = norm.strip_prefix(".\\") {
            norm = rest;
        } else {
            break;
        }
    }
    let norm = norm.trim_end_matches(['/', '\\']);
    if norm.is_empty() || norm == "." {
        None
    } else {
        Some(norm.replace('\\', "/").to_ascii_lowercase())
    }
}

fn validate_archive_listing(listing: &str, kind: &str, archive: &Path) -> Result<(), String> {
    let mut seen_keys = BTreeSet::new();
    let mut entry_count = 0usize;
    for (seen, raw) in listing.lines().enumerate() {
        if seen >= MAX_COPY_ENTRIES {
            return Err(format!(
                "{kind} archive exceeds {MAX_COPY_ENTRIES} entry cap: {}",
                archive.display()
            ));
        }
        validate_archive_entry_path(raw)?;
        if let Some(key) = normalize_archive_key(raw) {
            entry_count += 1;
            if !seen_keys.insert(key) {
                return Err(format!(
                    "Duplicate or case-colliding {kind} archive entry '{}': '{}'",
                    archive.display(),
                    crate::scrub_terminal_text(raw.trim(), 128, false)
                ));
            }
        }
    }
    if entry_count == 0 {
        return Err(format!("Empty {kind} archive: {}", archive.display()));
    }
    Ok(())
}

fn validate_tar_verbose_listing(vlisting: &str, archive: &Path) -> Result<(), String> {
    for (seen, raw) in vlisting.lines().enumerate() {
        if seen >= MAX_COPY_ENTRIES {
            return Err(format!(
                "tar archive exceeds {MAX_COPY_ENTRIES} entry cap: {}",
                archive.display()
            ));
        }
        let trimmed = raw.trim_start();
        if trimmed.is_empty() {
            continue;
        }
        let first = trimmed.as_bytes()[0];
        if !matches!(first, b'-' | b'd') {
            return Err(format!(
                "Unsafe non-regular entry in tar archive '{}': '{}'",
                archive.display(),
                crate::scrub_terminal_text(trimmed, 128, false)
            ));
        }
    }
    Ok(())
}

#[cfg(any(not(windows), test))]
fn is_zipinfo_mode_token(tok: &str) -> bool {
    tok.len() == 10
        && tok.as_bytes()[1..]
            .iter()
            .all(|b| matches!(b, b'r' | b'w' | b'x' | b'-' | b's' | b'S' | b't' | b'T'))
}

#[cfg(any(not(windows), test))]
fn validate_zip_mode_listing(mlisting: &str, archive: &Path) -> Result<(), String> {
    let max_lines = MAX_COPY_ENTRIES.saturating_add(8);
    for (seen, raw) in mlisting.lines().enumerate() {
        if seen >= max_lines {
            return Err(format!(
                "zip archive metadata exceeds {max_lines} line cap: {}",
                archive.display()
            ));
        }
        let trimmed = raw.trim_start();
        let Some(first_tok) = trimmed.split_whitespace().next() else {
            continue;
        };
        if is_zipinfo_mode_token(first_tok) {
            if !matches!(first_tok.as_bytes()[0], b'-' | b'd') {
                return Err(format!(
                    "Unsafe non-regular entry in zip archive '{}': '{}'",
                    archive.display(),
                    crate::scrub_terminal_text(trimmed, 128, false)
                ));
            }
        } else if first_tok.starts_with('l')
            && first_tok
                .as_bytes()
                .get(1)
                .is_some_and(|b| matches!(b, b'r' | b'w' | b'x' | b'-'))
        {
            return Err(format!(
                "Unsafe symlink entry in zip archive '{}': '{}'",
                archive.display(),
                crate::scrub_terminal_text(trimmed, 128, false)
            ));
        }
    }
    Ok(())
}

fn validate_tar_entries(archive: &Path) -> Result<(), String> {
    let out = Command::new("tar")
        .arg("-tzf")
        .arg(archive)
        .output()
        .map_err(|e| format!("Failed to list tar archive: {e}"))?;
    if !out.status.success() {
        return Err(format!("tar -tzf failed for {}", archive.display()));
    }
    let listing = String::from_utf8_lossy(&out.stdout);
    validate_archive_listing(&listing, "tar", archive)?;
    let verbose = Command::new("tar")
        .arg("-tvzf")
        .arg(archive)
        .output()
        .map_err(|e| format!("Failed to inspect tar entry modes: {e}"))?;
    if !verbose.status.success() {
        return Err(format!("tar -tvzf failed for {}", archive.display()));
    }
    let vlisting = String::from_utf8_lossy(&verbose.stdout);
    validate_tar_verbose_listing(&vlisting, archive)
}

#[cfg(not(windows))]
fn validate_zip_entries(archive: &Path) -> Result<(), String> {
    let list_out = Command::new("unzip")
        .args(["-Z1"])
        .arg(archive)
        .output()
        .map_err(|e| format!("Failed to list zip archive: {e}"))?;
    if !list_out.status.success() {
        return Err(format!("unzip -Z1 failed for {}", archive.display()));
    }
    let listing = String::from_utf8_lossy(&list_out.stdout);
    validate_archive_listing(&listing, "zip", archive)?;
    let meta_out = Command::new("unzip")
        .args(["-Z"])
        .arg(archive)
        .output()
        .map_err(|e| format!("Failed to inspect zip entry modes: {e}"))?;
    if !meta_out.status.success() {
        return Err(format!("unzip -Z failed for {}", archive.display()));
    }
    let mlisting = String::from_utf8_lossy(&meta_out.stdout);
    validate_zip_mode_listing(&mlisting, archive)
}

fn create_private_temp_dir(prefix: &str) -> Result<PathBuf, String> {
    static TMP_SEQ: AtomicU64 = AtomicU64::new(0);
    let base = env::temp_dir();
    reject_symlink_ancestors(&base)?;
    let pid = std::process::id();
    for _ in 0..64u32 {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let path = base.join(format!("{prefix}-{pid}-{stamp}-{seq}"));
        let mut builder = fs::DirBuilder::new();
        builder.recursive(false);
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        match builder.create(&path) {
            Ok(()) => return Ok(path),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("Cannot create {}: {e}", path.display())),
        }
    }
    Err(format!(
        "Failed allocating unique private temp dir for '{prefix}'."
    ))
}

fn cmd_smoke(args: &[String]) -> Result<(), String> {
    let mut archive: Option<PathBuf> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--archive" => {
                if archive.is_some() {
                    return Err("Duplicate --archive flag.".to_owned());
                }
                archive = Some(validate_path_arg(
                    next_val(args, &mut i, "--archive")?,
                    "--archive",
                )?);
            }
            other => return Err(format!("Unknown release smoke argument '{other}'.")),
        }
        i += 1;
    }
    let archive_path =
        archive.ok_or_else(|| "Usage: cargo xtask release smoke --archive <path>".to_owned())?;
    if let Some(parent) = archive_path.parent().filter(|p| !p.as_os_str().is_empty()) {
        reject_symlink_ancestors(parent)?;
    }
    let meta = fs::symlink_metadata(&archive_path)
        .map_err(|e| format!("Cannot stat {}: {e}", archive_path.display()))?;
    if crate::is_symlink_or_reparse(&meta) || !meta.file_type().is_file() {
        return Err("Smoke archive must be a regular non-symlink file.".to_owned());
    }

    let tmp = create_private_temp_dir("shulni-smoke")?;
    let extract = tmp.join("extract");
    let mut extract_builder = fs::DirBuilder::new();
    extract_builder.recursive(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        extract_builder.mode(0o700);
    }
    if let Err(e) = extract_builder.create(&extract) {
        let _ = fs::remove_dir_all(&tmp);
        return Err(format!("Cannot create {}: {e}", extract.display()));
    }

    let res = (|| -> Result<(), String> {
        let is_zip = archive_path
            .extension()
            .and_then(|s| s.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("zip"));
        if is_zip {
            #[cfg(windows)]
            {
                let mut cmd = Command::new("pwsh");
                cmd.env("SRX_ZIP_SRC", &archive_path)
                    .env("SRX_ZIP_DST", &extract)
                    .args([
                        "-NoProfile",
                        "-Command",
                        "Expand-Archive -Path $env:SRX_ZIP_SRC -DestinationPath $env:SRX_ZIP_DST -Force",
                    ]);
                run_cmd(cmd, "pwsh Expand-Archive")?;
            }
            #[cfg(not(windows))]
            {
                validate_zip_entries(&archive_path)?;
                let mut cmd = Command::new("unzip");
                cmd.args(["-q"]).arg(&archive_path).arg("-d").arg(&extract);
                run_cmd(cmd, "unzip")?;
            }
        } else {
            validate_tar_entries(&archive_path)?;
            let mut cmd = Command::new("tar");
            cmd.arg("-xzf").arg(&archive_path).arg("-C").arg(&extract);
            run_cmd(cmd, "tar")?;
        }

        let bin_path = |name: &str| -> PathBuf {
            if is_zip {
                extract.join(format!("{name}.exe"))
            } else {
                extract.join("bin").join(name)
            }
        };
        for bin in RELEASE_BINS {
            let p = bin_path(bin);
            if !is_real_file(&p) {
                return Err(format!(
                    "Smoke archive missing regular binary '{}'.",
                    p.display()
                ));
            }
        }
        let stdlib = if is_zip {
            extract.join("stdlib")
        } else {
            extract.join("share/shulni/stdlib")
        };
        if !is_real_dir(&stdlib) {
            return Err("Smoke archive missing regular stdlib directory.".to_owned());
        }

        run_cmd(
            {
                let mut c = Command::new(bin_path("srx-sn"));
                c.arg("--help");
                c
            },
            "srx-sn --help",
        )?;
        run_cmd(
            {
                let mut c = Command::new(bin_path("sn-lsp"));
                c.arg("--version");
                c
            },
            "sn-lsp --version",
        )?;
        run_cmd(
            {
                let mut c = Command::new(bin_path("sn-bridge"));
                c.arg("--version");
                c
            },
            "sn-bridge --version",
        )?;
        run_cmd(
            {
                let mut c = Command::new(bin_path("sn-bridge"));
                c.arg("verify-abi");
                c
            },
            "sn-bridge verify-abi",
        )?;
        run_cmd(
            {
                let mut c = Command::new(bin_path("sn-reg"));
                c.arg("--version");
                c
            },
            "sn-reg --version",
        )?;
        Ok(())
    })();

    let _ = fs::remove_dir_all(&tmp);
    res?;
    println!("OK: release smoke passed for {}", archive_path.display());
    Ok(())
}

#[derive(Debug, Clone)]
pub struct Artifact {
    name: String,
    target: String,
    bytes: u64,
    sha256: String,
}

fn scan_archives(version: &str, out_dir: &Path) -> Result<BTreeMap<String, Artifact>, String> {
    let prefix = format!("shulni-v{version}-");
    let mut map = BTreeMap::new();
    for entry in read_dir_bounded(out_dir, MAX_DIR_ENTRIES)? {
        let path = entry.path();
        let meta = fs::symlink_metadata(&path)
            .map_err(|e| format!("Cannot stat {}: {e}", path.display()))?;
        if crate::is_symlink_or_reparse(&meta) || !meta.file_type().is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.starts_with(&prefix) {
            continue;
        }
        let stem = name
            .strip_prefix(&prefix)
            .and_then(|s| s.strip_suffix(".tar.gz").or_else(|| s.strip_suffix(".zip")));
        let Some(target) = stem.map(str::to_owned) else {
            continue;
        };
        let bytes = meta.len();
        let sha256 =
            sha256_file(&path).map_err(|e| format!("Cannot hash {}: {e}", path.display()))?;
        map.insert(
            name.clone(),
            Artifact {
                name,
                target,
                bytes,
                sha256,
            },
        );
    }
    Ok(map)
}

fn hash_or_pending(map: &BTreeMap<String, Artifact>, file: &str) -> String {
    map.get(file)
        .map(|a| a.sha256.clone())
        .unwrap_or_else(|| PENDING.to_owned())
}

fn dl_url(version: &str, file: &str) -> String {
    format!("{REPO_URL}/releases/download/v{version}/{file}")
}

pub fn render_homebrew_formula(
    class_name: &str,
    version: &str,
    artifacts: &BTreeMap<String, Artifact>,
) -> String {
    let mac_arm = format!("shulni-v{version}-aarch64-apple-darwin.tar.gz");
    let mac_x64 = format!("shulni-v{version}-x86_64-apple-darwin.tar.gz");
    let lin_arm = format!("shulni-v{version}-aarch64-unknown-linux-gnu.tar.gz");
    let lin_x64 = format!("shulni-v{version}-x86_64-unknown-linux-gnu.tar.gz");
    format!(
        r#"class {class_name} < Formula
  desc "Shulni systems programming language compiler, LSP, and C11 bridge"
  homepage "https://shulni.dev"
  version "{version}"
  license "Apache-2.0"

  on_macos do
    on_arm do
      url "{url_mac_arm}"
      sha256 "{sha_mac_arm}"
    end
    on_intel do
      url "{url_mac_x64}"
      sha256 "{sha_mac_x64}"
    end
  end

  on_linux do
    on_arm do
      url "{url_lin_arm}"
      sha256 "{sha_lin_arm}"
    end
    on_intel do
      url "{url_lin_x64}"
      sha256 "{sha_lin_x64}"
    end
  end

  def install
    bin.install "bin/srx-sn", "bin/sn-lsp", "bin/sn-bridge", "bin/sn-reg"
    (share/"shulni").install "share/shulni/stdlib" if (buildpath/"share/shulni/stdlib").directory?
    doc.install "LICENSE", "NOTICE", "README.md"
  end

  test do
    system bin/"srx-sn", "--help"
    system bin/"sn-lsp", "--version"
    system bin/"sn-bridge", "--version"
    system bin/"sn-reg", "--version"
  end
end
"#,
        url_mac_arm = dl_url(version, &mac_arm),
        sha_mac_arm = hash_or_pending(artifacts, &mac_arm),
        url_mac_x64 = dl_url(version, &mac_x64),
        sha_mac_x64 = hash_or_pending(artifacts, &mac_x64),
        url_lin_arm = dl_url(version, &lin_arm),
        sha_lin_arm = hash_or_pending(artifacts, &lin_arm),
        url_lin_x64 = dl_url(version, &lin_x64),
        sha_lin_x64 = hash_or_pending(artifacts, &lin_x64),
    )
}

pub fn render_scoop_manifest(version: &str, artifacts: &BTreeMap<String, Artifact>) -> String {
    let win_x64 = format!("shulni-v{version}-x86_64-pc-windows-msvc.zip");
    let win_arm = format!("shulni-v{version}-aarch64-pc-windows-msvc.zip");
    format!(
        r#"{{
  "version": "{version}",
  "description": "Shulni systems programming language compiler, LSP, and C11 bridge",
  "homepage": "https://shulni.dev",
  "license": "Apache-2.0",
  "architecture": {{
    "64bit": {{
      "url": "{url_x64}",
      "hash": "{sha_x64}"
    }},
    "arm64": {{
      "url": "{url_arm}",
      "hash": "{sha_arm}"
    }}
  }},
  "bin": [
    "srx-sn.exe",
    "sn-lsp.exe",
    "sn-bridge.exe",
    "sn-reg.exe"
  ],
  "autoupdate": {{
    "architecture": {{
      "64bit": {{
        "url": "{REPO_URL}/releases/download/v$version/shulni-v$version-x86_64-pc-windows-msvc.zip"
      }},
      "arm64": {{
        "url": "{REPO_URL}/releases/download/v$version/shulni-v$version-aarch64-pc-windows-msvc.zip"
      }}
    }}
  }}
}}
"#,
        url_x64 = dl_url(version, &win_x64),
        sha_x64 = hash_or_pending(artifacts, &win_x64),
        url_arm = dl_url(version, &win_arm),
        sha_arm = hash_or_pending(artifacts, &win_arm),
    )
}

fn render_feed_json(
    version: &str,
    channel: &str,
    published_at: &str,
    artifacts: &BTreeMap<String, Artifact>,
) -> String {
    let mut items = String::new();
    for (idx, a) in artifacts.values().enumerate() {
        if idx > 0 {
            items.push_str(",\n");
        }
        let url = dl_url(version, &a.name);
        items.push_str(&format!(
            "    {{\"name\": \"{}\", \"target\": \"{}\", \"bytes\": {}, \"sha256\": \"{}\", \"url\": \"{}\"}}",
            crate::json_escape(&a.name),
            crate::json_escape(&a.target),
            a.bytes,
            crate::json_escape(&a.sha256),
            crate::json_escape(&url)
        ));
    }
    format!(
        "{{\n  \"schema_version\": 1,\n  \"project\": \"shulni\",\n  \"version\": \"{}\",\n  \"channel\": \"{}\",\n  \"published_at\": \"{}\",\n  \"artifacts\": [\n{items}\n  ]\n}}\n",
        crate::json_escape(version),
        crate::json_escape(channel),
        crate::json_escape(published_at),
    )
}

const B64_ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Pure-Rust RFC 4648 base64 encoder.
pub fn base64_encode(input: &[u8]) -> String {
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    let mut i = 0usize;
    while i < input.len() {
        let b0 = input[i];
        let b1 = input.get(i + 1).copied().unwrap_or(0);
        let b2 = input.get(i + 2).copied().unwrap_or(0);
        let n = (u32::from(b0) << 16) | (u32::from(b1) << 8) | u32::from(b2);
        out.push(B64_ALPHABET[((n >> 18) & 0x3F) as usize] as char);
        out.push(B64_ALPHABET[((n >> 12) & 0x3F) as usize] as char);
        if i + 1 < input.len() {
            out.push(B64_ALPHABET[((n >> 6) & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
        if i + 2 < input.len() {
            out.push(B64_ALPHABET[(n & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
        i += 3;
    }
    out
}

fn b64_val(b: u8) -> Option<u32> {
    match b {
        b'A'..=b'Z' => Some(u32::from(b - b'A')),
        b'a'..=b'z' => Some(u32::from(b - b'a' + 26)),
        b'0'..=b'9' => Some(u32::from(b - b'0' + 52)),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

/// Pure-Rust RFC 4648 canonical base64 decoder.
pub fn base64_decode(input: &str) -> Result<Vec<u8>, String> {
    let bytes = input.as_bytes();
    if !bytes.len().is_multiple_of(4) {
        return Err("Invalid base64 length.".to_owned());
    }
    let mut out = Vec::with_capacity((bytes.len() / 4) * 3);
    let mut i = 0usize;
    while i < bytes.len() {
        let c0 = b64_val(bytes[i]).ok_or("Invalid base64 char.")?;
        let c1 = b64_val(bytes[i + 1]).ok_or("Invalid base64 char.")?;
        let p2 = bytes[i + 2] == b'=';
        let p3 = bytes[i + 3] == b'=';
        if p2 && !p3 {
            return Err("Invalid base64 padding.".to_owned());
        }
        if (p2 || p3) && i + 4 != bytes.len() {
            return Err("Unexpected non-terminal base64 padding.".to_owned());
        }
        let c2 = if p2 {
            0
        } else {
            b64_val(bytes[i + 2]).ok_or("Invalid base64 char.")?
        };
        let c3 = if p3 {
            0
        } else {
            b64_val(bytes[i + 3]).ok_or("Invalid base64 char.")?
        };
        if (p2 && (c1 & 0x0F) != 0) || (!p2 && p3 && (c2 & 0x03) != 0) {
            return Err("Non-canonical base64 padding bits.".to_owned());
        }
        let n = (c0 << 18) | (c1 << 12) | (c2 << 6) | c3;
        out.push(((n >> 16) & 0xFF) as u8);
        if !p2 {
            out.push(((n >> 8) & 0xFF) as u8);
        }
        if !p3 {
            out.push((n & 0xFF) as u8);
        }
        i += 4;
    }
    Ok(out)
}

/// Emits a deterministic CycloneDX `1.6` SBOM JSON document covering all 6 workspace crates and archives.
pub fn render_cyclonedx_1_6_sbom(version: &str, artifacts: &BTreeMap<String, Artifact>) -> String {
    render_cyclonedx_1_6_sbom_for_repo(None, version, artifacts)
}

/// Emits a deterministic CycloneDX `1.6` SBOM JSON document filtered to present Rust crates and canonical `.sn` packages.
pub fn render_cyclonedx_1_6_sbom_for_repo(
    repo_root: Option<&Path>,
    version: &str,
    artifacts: &BTreeMap<String, Artifact>,
) -> String {
    const RUST_CRATES: &[(&str, &str)] = &[
        ("sn-base", "Apache-2.0 WITH LLVM-exception"),
        ("sn-sys", "Apache-2.0"),
        ("srx-sn", "Apache-2.0"),
        ("sn-lsp", "Apache-2.0"),
        ("sn-bridge", "Apache-2.0"),
        ("sn-reg", "Apache-2.0"),
    ];
    const CANONICAL_SN_PACKAGES: &[(&str, &str, &str)] = &[
        (
            "sn-base",
            "stdlib/sn-base/sn.toml",
            "Apache-2.0 WITH LLVM-exception",
        ),
        ("sn-bridge", "stdlib/sn-bridge/sn.toml", "Apache-2.0"),
        ("sn-verify", "tools/sn-verify/sn.toml", "Apache-2.0"),
        ("srx-sn", "compiler/srx-sn/sn.toml", "Apache-2.0"),
    ];
    let esc_version = crate::json_escape(version);
    let mut comps = String::new();
    let mut emitted_any = false;
    let mut push_comp = |entry: String| {
        if emitted_any {
            comps.push_str(",\n");
        }
        comps.push_str(&entry);
        emitted_any = true;
    };
    for (name, lic) in RUST_CRATES {
        let present = match repo_root {
            None => true,
            Some(root) => is_real_file(&root.join("crates").join(name).join("Cargo.toml")),
        };
        if present {
            push_comp(format!(
                "    {{\"type\": \"library\", \"name\": \"{name}\", \"version\": \"{esc_version}\", \"purl\": \"pkg:cargo/{name}@{esc_version}\", \"licenses\": [{{\"license\": {{\"id\": \"{lic}\"}}}}]}}"
            ));
        }
    }
    if let Some(root) = repo_root {
        for (name, manifest_rel, lic) in CANONICAL_SN_PACKAGES {
            if is_real_file(&root.join(manifest_rel)) {
                push_comp(format!(
                    "    {{\"type\": \"library\", \"name\": \"shulni-{name}\", \"version\": \"{esc_version}\", \"purl\": \"pkg:generic/shulni/{name}@{esc_version}\", \"licenses\": [{{\"license\": {{\"id\": \"{lic}\"}}}}]}}"
                ));
            }
        }
    }
    for a in artifacts.values() {
        push_comp(format!(
            "    {{\"type\": \"file\", \"name\": \"{}\", \"version\": \"{esc_version}\", \"hashes\": [{{\"alg\": \"SHA-256\", \"content\": \"{}\"}}]}}",
            crate::json_escape(&a.name),
            crate::json_escape(&a.sha256)
        ));
    }
    format!(
        "{{\n  \"bomFormat\": \"CycloneDX\",\n  \"specVersion\": \"1.6\",\n  \"version\": 1,\n  \"metadata\": {{\n    \"component\": {{\n      \"type\": \"application\",\n      \"name\": \"shulni\",\n      \"version\": \"{esc_version}\",\n      \"licenses\": [{{\"license\": {{\"id\": \"Apache-2.0\"}}}}]\n    }}\n  }},\n  \"components\": [\n{comps}\n  ]\n}}\n"
    )
}

/// Emits a DSSE-wrapped in-toto v1 / SLSA v1.0 provenance statement JSON line.
pub fn render_dsse_intoto_provenance(version: &str, subjects: &[(&str, &str)]) -> String {
    let mut subj_json = String::new();
    for (idx, (name, sha256)) in subjects.iter().enumerate() {
        if idx > 0 {
            subj_json.push(',');
        }
        subj_json.push_str(&format!(
            "{{\"name\":\"{}\",\"digest\":{{\"sha256\":\"{}\"}}}}",
            crate::json_escape(name),
            crate::json_escape(sha256)
        ));
    }
    let statement = format!(
        "{{\"_type\":\"https://in-toto.io/Statement/v1\",\"subject\":[{subj_json}],\"predicateType\":\"https://slsa.dev/provenance/v1\",\"predicate\":{{\"buildDefinition\":{{\"buildType\":\"https://shulni.dev/release/v1\",\"externalParameters\":{{\"repository\":\"{REPO_URL}\",\"version\":\"{}\"}}}}}}}}",
        crate::json_escape(version)
    );
    let payload_b64 = base64_encode(statement.as_bytes());
    format!(
        "{{\"payloadType\":\"application/vnd.in-toto+json\",\"payload\":\"{payload_b64}\",\"signatures\":[]}}\n"
    )
}

fn verify_dsse_envelope(raw: &str, expected_subjects: &[(String, String)]) -> Result<(), String> {
    let line = raw.trim();
    if line.contains('\n')
        || !line.starts_with('{')
        || !line.ends_with('}')
        || line.matches("\"payloadType\"").count() != 1
        || !line.contains("\"payloadType\":\"application/vnd.in-toto+json\"")
    {
        return Err("DSSE envelope missing in-toto payloadType.".to_owned());
    }
    let marker = "\"payload\":\"";
    let start = line
        .find(marker)
        .ok_or("DSSE envelope missing payload field.")?
        + marker.len();
    let tail = line.get(start..).ok_or("Truncated DSSE payload.")?;
    let end = tail.find('"').ok_or("Unterminated DSSE payload string.")?;
    if tail[end + 1..].contains(marker) {
        return Err("DSSE envelope contains duplicate payload field.".to_owned());
    }
    let decoded = base64_decode(&tail[..end])?;
    let stmt =
        std::str::from_utf8(&decoded).map_err(|e| format!("Invalid UTF-8 DSSE statement: {e}"))?;
    if !stmt.contains("\"https://in-toto.io/Statement/v1\"") {
        return Err("DSSE statement missing in-toto v1 _type.".to_owned());
    }
    if !stmt.contains("\"predicateType\":\"https://slsa.dev/provenance/v1\"") {
        return Err("DSSE statement missing SLSA v1.0 predicateType.".to_owned());
    }
    for (name, digest) in expected_subjects {
        let needle = format!(
            "{{\"name\":\"{}\",\"digest\":{{\"sha256\":\"{}\"}}}}",
            crate::json_escape(name),
            digest
        );
        if !stmt.contains(&needle) {
            return Err(format!(
                "DSSE provenance missing subject binding for '{name}' ({digest})."
            ));
        }
    }
    Ok(())
}

fn write_sha256sums(out_dir: &Path) -> Result<(), String> {
    let mut files = Vec::new();
    for entry in read_dir_bounded(out_dir, MAX_DIR_ENTRIES)? {
        let path = entry.path();
        if !is_real_file(&path) {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if name == "SHA256SUMS" || name == "SHA256SUMS.sig" {
            continue;
        }
        if name.ends_with(".tar.gz")
            || name.ends_with(".zip")
            || name.ends_with(".cdx.json")
            || name.ends_with(".intoto.jsonl")
            || name.starts_with("release-v")
            || name.starts_with("channel-")
        {
            files.push((name, path));
        }
    }
    files.sort_by(|a, b| a.0.cmp(&b.0));
    let mut body = String::new();
    for (name, path) in files {
        let digest =
            sha256_file(&path).map_err(|e| format!("Cannot hash {}: {e}", path.display()))?;
        body.push_str(&format!("{digest}  {name}\n"));
    }
    write_atomic_nofollow(&out_dir.join("SHA256SUMS"), body.as_bytes())
        .map_err(|e| format!("Cannot write SHA256SUMS: {e}"))
}

fn ensure_regular_safe(path: &Path, label: &str) -> Result<(), String> {
    let s = path.to_string_lossy();
    if s.starts_with('-') || s.chars().any(crate::is_control_or_invisible) {
        return Err(format!("Unsafe {label} path."));
    }
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        reject_symlink_ancestors(parent)?;
    }
    let meta = fs::symlink_metadata(path)
        .map_err(|e| format!("Cannot stat {label} {}: {e}", path.display()))?;
    if crate::is_symlink_or_reparse(&meta) || !meta.file_type().is_file() {
        return Err(format!("{label} must be a regular non-symlink file."));
    }
    Ok(())
}

fn write_file_mkp(path: &Path, content: &str) -> Result<(), String> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        crate::ensure_safe_dir_nofollow(parent)?;
    }
    write_atomic_nofollow(path, content.as_bytes())
        .map_err(|e| format!("Cannot write {}: {e}", path.display()))
}

fn cmd_assemble(repo_root: &Path, args: &[String]) -> Result<(), String> {
    let version = crate::read_version(repo_root)?;
    validate_version(&version)?;
    let mut out_dir_opt: Option<PathBuf> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--out" => {
                if out_dir_opt.is_some() {
                    return Err("Duplicate --out flag.".to_owned());
                }
                out_dir_opt = Some(validate_path_arg(
                    next_val(args, &mut i, "--out")?,
                    "--out",
                )?);
            }
            other => return Err(format!("Unknown release assemble argument '{other}'.")),
        }
        i += 1;
    }
    let out_dir = out_dir_opt.unwrap_or_else(|| repo_root.join("dist").join(format!("v{version}")));
    assemble_dir_in_repo(Some(repo_root), &version, &out_dir)
}

pub fn assemble_dir(version: &str, out_dir: &Path) -> Result<(), String> {
    assemble_dir_in_repo(None, version, out_dir)
}

pub fn assemble_dir_in_repo(
    repo_root: Option<&Path>,
    version: &str,
    out_dir: &Path,
) -> Result<(), String> {
    validate_version(version)?;
    crate::ensure_safe_dir_nofollow(out_dir)?;
    let artifacts = scan_archives(version, out_dir)?;
    let channel = channel_for_version(version);
    let published_at = match env::var("SHARBH_PUBLISHED_AT") {
        Ok(val) => {
            if val.len() > 128 || val.chars().any(crate::is_control_or_invisible) {
                return Err("Invalid SHARBH_PUBLISHED_AT value.".to_owned());
            }
            let trimmed = val.trim();
            if trimmed.is_empty() {
                "unreleased".to_owned()
            } else {
                trimmed.to_owned()
            }
        }
        Err(env::VarError::NotPresent) => "unreleased".to_owned(),
        Err(env::VarError::NotUnicode(_)) => {
            return Err("Invalid non-UTF-8 SHARBH_PUBLISHED_AT value.".to_owned());
        }
    };

    let brew = render_homebrew_formula("Shulni", version, &artifacts);
    let scoop = render_scoop_manifest(version, &artifacts);
    write_file_mkp(&out_dir.join("manifests/homebrew/shulni.rb"), &brew)?;
    write_file_mkp(&out_dir.join("manifests/scoop/shulni.json"), &scoop)?;
    if channel != "stable" {
        let brew_alpha = render_homebrew_formula("ShulniAlpha", version, &artifacts);
        write_file_mkp(
            &out_dir.join("manifests/homebrew/shulni-alpha.rb"),
            &brew_alpha,
        )?;
        write_file_mkp(&out_dir.join("manifests/scoop/shulni-alpha.json"), &scoop)?;
    }

    let feed = render_feed_json(version, channel, &published_at, &artifacts);
    write_file_mkp(&out_dir.join(format!("release-v{version}.json")), &feed)?;
    write_file_mkp(&out_dir.join(format!("channel-{channel}.json")), &feed)?;

    let sbom_name = format!("shulni-v{version}.cdx.json");
    let sbom = render_cyclonedx_1_6_sbom_for_repo(repo_root, version, &artifacts);
    let sbom_path = out_dir.join(&sbom_name);
    write_file_mkp(&sbom_path, &sbom)?;
    let sbom_sha =
        sha256_file(&sbom_path).map_err(|e| format!("Cannot hash {}: {e}", sbom_path.display()))?;

    let mut subjects: Vec<(&str, &str)> = artifacts
        .values()
        .map(|a| (a.name.as_str(), a.sha256.as_str()))
        .collect();
    subjects.push((sbom_name.as_str(), sbom_sha.as_str()));
    let dsse = render_dsse_intoto_provenance(version, &subjects);
    write_file_mkp(
        &out_dir.join(format!("shulni-v{version}.intoto.jsonl")),
        &dsse,
    )?;

    write_sha256sums(out_dir)?;

    match env::var("SHARBH_SIGNING_KEY") {
        Ok(key) if !key.is_empty() => {
            let key_path = Path::new(&key);
            ensure_regular_safe(key_path, "SHARBH_SIGNING_KEY")?;
            let sums = out_dir.join("SHA256SUMS");
            ensure_regular_safe(&sums, "SHA256SUMS")?;
            let mut cmd = Command::new("ssh-keygen");
            cmd.args(["-Y", "sign", "-f"])
                .arg(key_path)
                .args(["-n", "file"])
                .arg(&sums);
            run_cmd(cmd, "ssh-keygen sign")?;
        }
        Ok(_) | Err(env::VarError::NotPresent) => {}
        Err(env::VarError::NotUnicode(_)) => {
            return Err("Invalid non-UTF-8 SHARBH_SIGNING_KEY value.".to_owned());
        }
    }
    Ok(())
}

fn cmd_verify(args: &[String]) -> Result<(), String> {
    let mut out_dir_opt: Option<PathBuf> = None;
    let mut signers: Option<PathBuf> = None;
    let mut principal: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--out" => {
                if out_dir_opt.is_some() {
                    return Err("Duplicate --out flag.".to_owned());
                }
                out_dir_opt = Some(validate_path_arg(
                    next_val(args, &mut i, "--out")?,
                    "--out",
                )?);
            }
            "--signers" => {
                if signers.is_some() {
                    return Err("Duplicate --signers flag.".to_owned());
                }
                signers = Some(validate_path_arg(
                    next_val(args, &mut i, "--signers")?,
                    "--signers",
                )?);
            }
            "--principal" => {
                if principal.is_some() {
                    return Err("Duplicate --principal flag.".to_owned());
                }
                principal = Some(next_val(args, &mut i, "--principal")?.to_owned());
            }
            other => return Err(format!("Unknown release verify argument '{other}'.")),
        }
        i += 1;
    }
    let out_dir = out_dir_opt.unwrap_or_else(|| PathBuf::from("dist"));
    let sign_pair = match (signers.as_deref(), principal.as_deref()) {
        (Some(s), Some(p)) => Some((s, p)),
        (None, None) => None,
        _ => return Err("Provide both --signers and --principal together.".to_owned()),
    };
    let count = verify_dir(&out_dir, sign_pair)?;
    println!(
        "OK: verified {count} SHA256SUMS entries in {}",
        out_dir.display()
    );
    Ok(())
}

pub fn verify_dir(out_dir: &Path, signers: Option<(&Path, &str)>) -> Result<usize, String> {
    reject_symlink_ancestors(out_dir)?;
    if !is_real_dir(out_dir) {
        return Err(format!(
            "output directory '{}' must be a regular non-symlink directory",
            out_dir.display()
        ));
    }
    let sums_path = out_dir.join("SHA256SUMS");
    let text = read_regular_utf8_capped(&sums_path, MAX_RELEASE_META_BYTES)
        .map_err(|e| format!("Cannot read {}: {e}", sums_path.display()))?;
    let mut count = 0usize;
    let mut seen_names = BTreeSet::new();
    let mut expected_subjects = Vec::new();
    let mut cdx_names = Vec::new();
    let mut dsse_names = Vec::new();
    for (idx, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        let Some((expected, name)) = line.split_once("  ") else {
            return Err(format!("Malformed SHA256SUMS line {}: '{line}'", idx + 1));
        };
        if expected.len() != 64
            || !expected.bytes().all(|b| b.is_ascii_hexdigit())
            || !expected.bytes().any(|b| b != b'0')
        {
            return Err(format!("Invalid SHA-256 digest on line {}", idx + 1));
        }
        if !is_safe_artifact_filename(name) {
            return Err(format!(
                "Unsafe artifact filename '{}' on line {}",
                name,
                idx + 1
            ));
        }
        if !seen_names.insert(name.to_ascii_lowercase()) {
            return Err(format!(
                "Duplicate artifact filename '{}' on line {}",
                name,
                idx + 1
            ));
        }
        let path = out_dir.join(name);
        if !is_real_file(&path) {
            return Err(format!("Missing release artifact '{name}'"));
        }
        let actual = sha256_file(&path).map_err(|e| format!("Cannot hash {name}: {e}"))?;
        if !actual.eq_ignore_ascii_case(expected) {
            return Err(format!("SHA-256 mismatch for '{name}'"));
        }
        if name.ends_with(".tar.gz") || name.ends_with(".zip") {
            expected_subjects.push((name.to_owned(), actual.clone()));
        } else if name.ends_with(".cdx.json") {
            expected_subjects.push((name.to_owned(), actual.clone()));
            cdx_names.push(name.to_owned());
        } else if name.ends_with(".intoto.jsonl") {
            dsse_names.push(name.to_owned());
        }
        count += 1;
    }
    if count == 0 {
        return Err("SHA256SUMS is empty.".to_owned());
    }
    for cdx_name in cdx_names {
        let raw = read_regular_utf8_capped(&out_dir.join(&cdx_name), MAX_RELEASE_META_BYTES)
            .map_err(|e| format!("Cannot read {cdx_name}: {e}"))?;
        if !raw.contains("\"bomFormat\": \"CycloneDX\"")
            || !raw.contains("\"specVersion\": \"1.6\"")
        {
            return Err(format!("Invalid CycloneDX 1.6 SBOM '{cdx_name}'."));
        }
    }
    for dsse_name in dsse_names {
        let raw = read_regular_utf8_capped(&out_dir.join(&dsse_name), MAX_RELEASE_META_BYTES)
            .map_err(|e| format!("Cannot read {dsse_name}: {e}"))?;
        verify_dsse_envelope(&raw, &expected_subjects)?;
    }
    if let Some((allowed, principal)) = signers {
        if principal.is_empty()
            || principal.starts_with('-')
            || principal
                .chars()
                .any(|c| c.is_whitespace() || crate::is_control_or_invisible(c))
        {
            return Err("Invalid signing principal.".to_owned());
        }
        let sig_path = out_dir.join("SHA256SUMS.sig");
        ensure_regular_safe(&sums_path, "SHA256SUMS")?;
        ensure_regular_safe(&sig_path, "SHA256SUMS.sig")?;
        ensure_regular_safe(allowed, "allowed_signers")?;
        let sums_file = open_regular_nofollow(&sums_path)
            .map_err(|e| format!("Cannot open {}: {e}", sums_path.display()))?;
        let status = Command::new("ssh-keygen")
            .args(["-Y", "verify", "-f"])
            .arg(allowed)
            .args(["-I", principal, "-n", "file", "-s"])
            .arg(&sig_path)
            .stdin(Stdio::from(sums_file))
            .status()
            .map_err(|e| format!("Failed to execute ssh-keygen: {e}"))?;
        if !status.success() {
            return Err("ssh-keygen signature verification failed.".to_owned());
        }
    }
    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_matches_nist_abc() {
        assert_eq!(
            crate::sha256::sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn channel_and_manifests_and_verify_roundtrip() {
        assert_eq!(channel_for_version("0.1.0-alpha.1"), "alpha");
        assert_eq!(channel_for_version("0.1.0-beta.2"), "beta");
        assert_eq!(channel_for_version("0.1.0-rc.1"), "rc");
        assert_eq!(channel_for_version("0.1.0"), "stable");

        let ver = "0.1.0-alpha.1";
        let dir = env::temp_dir().join(format!("sn-xtask-rel-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let _ = fs::create_dir_all(&dir);
        for name in [
            format!("shulni-v{ver}-aarch64-apple-darwin.tar.gz"),
            format!("shulni-v{ver}-x86_64-apple-darwin.tar.gz"),
            format!("shulni-v{ver}-aarch64-unknown-linux-gnu.tar.gz"),
            format!("shulni-v{ver}-x86_64-unknown-linux-gnu.tar.gz"),
            format!("shulni-v{ver}-x86_64-pc-windows-msvc.zip"),
            format!("shulni-v{ver}-aarch64-pc-windows-msvc.zip"),
        ] {
            let _ = fs::write(dir.join(&name), name.as_bytes());
        }

        let res = assemble_dir(ver, &dir);
        assert!(res.is_ok(), "assemble_dir failed: {res:?}");
        let brew = fs::read_to_string(dir.join("manifests/homebrew/shulni.rb")).unwrap_or_default();
        assert!(!brew.contains(PENDING));
        assert!(brew.contains("class Shulni < Formula"));
        let brew_alpha =
            fs::read_to_string(dir.join("manifests/homebrew/shulni-alpha.rb")).unwrap_or_default();
        assert!(brew_alpha.contains("class ShulniAlpha < Formula"));
        let scoop = fs::read_to_string(dir.join("manifests/scoop/shulni.json")).unwrap_or_default();
        assert!(!scoop.contains(PENDING));
        assert!(brew.contains("bin/sn-reg"));
        assert!(scoop.contains("\"sn-reg.exe\""));
        assert!(dir.join("manifests/scoop/shulni-alpha.json").is_file());
        assert!(dir.join("channel-alpha.json").is_file());
        let sbom =
            fs::read_to_string(dir.join(format!("shulni-v{ver}.cdx.json"))).unwrap_or_default();
        assert!(sbom.contains("\"specVersion\": \"1.6\""));
        assert!(sbom.contains("\"name\": \"sn-reg\""));
        assert!(sbom.contains("Apache-2.0 WITH LLVM-exception"));
        assert!(dir.join(format!("shulni-v{ver}.intoto.jsonl")).is_file());
        assert_eq!(verify_dir(&dir, None), Ok(10));

        // Base64 roundtrip check.
        let sample = b"hello shulni dsse!";
        let enc = base64_encode(sample);
        assert_eq!(base64_decode(&enc), Ok(sample.to_vec()));

        // Tampering with SBOM fails verify_dir.
        let sbom_path = dir.join(format!("shulni-v{ver}.cdx.json"));
        let orig_sbom = fs::read_to_string(&sbom_path).unwrap_or_default();
        let _ = fs::write(&sbom_path, "tampered");
        assert!(verify_dir(&dir, None).is_err());
        let _ = fs::write(&sbom_path, orig_sbom);
        assert_eq!(verify_dir(&dir, None), Ok(10));

        // Tampering with DSSE provenance fails verify_dir.
        let dsse_path = dir.join(format!("shulni-v{ver}.intoto.jsonl"));
        let orig_dsse = fs::read_to_string(&dsse_path).unwrap_or_default();
        let _ = fs::write(&dsse_path, "{\"payloadType\":\"bad\"}\n");
        assert!(verify_dir(&dir, None).is_err());
        let _ = fs::write(&dsse_path, orig_dsse);
        assert_eq!(verify_dir(&dir, None), Ok(10));

        let _ = fs::write(
            dir.join(format!("shulni-v{ver}-aarch64-apple-darwin.tar.gz")),
            b"bad",
        );
        assert!(verify_dir(&dir, None).is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn release_workflow_pins_shas_and_native_matrix() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(Path::parent)
            .map(PathBuf::from)
            .unwrap_or_default();
        let wf = fs::read_to_string(root.join(".github/workflows/release.yml")).unwrap_or_default();
        for needle in [
            "ubuntu-22.04-arm",
            "windows-11-arm",
            "x86_64-unknown-linux-musl",
            "aarch64-unknown-linux-musl",
            "SHARBH_RELEASE_SSH_KEY",
            "subject-checksums: dist/v${{ needs.plan.outputs.version }}/SHA256SUMS",
            "shulni-alpha.rb",
            "shulni-alpha.json",
            "3d3c42e5aac5ba805825da76410c181273ba90b1",
        ] {
            assert!(wf.contains(needle), "release.yml missing '{needle}'");
        }
    }

    #[test]
    fn verify_dir_rejects_path_traversal_and_symlinks() {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let dir = env::temp_dir().join(format!(
            "sn-xtask-rel-sec-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        assert!(fs::create_dir_all(&dir).is_ok());

        let zero_sha = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
        assert!(
            fs::write(
                dir.join("SHA256SUMS"),
                format!("{zero_sha}  ../escape.tar.gz\n")
            )
            .is_ok()
        );
        let err = verify_dir(&dir, None).err().unwrap_or_default();
        assert!(err.contains("Unsafe artifact filename"));

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let real = dir.join("real.bin");
            assert!(fs::write(&real, b"").is_ok());
            assert!(symlink(&real, dir.join("link.bin")).is_ok());
            assert!(fs::write(dir.join("SHA256SUMS"), format!("{zero_sha}  link.bin\n")).is_ok());
            assert!(verify_dir(&dir, None).is_err());
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn base64_decode_enforces_rfc4648_canonical_padding_and_feed_escapes_json() {
        assert_eq!(base64_decode("QQ=="), Ok(b"A".to_vec()));
        assert_eq!(base64_decode("QUI="), Ok(b"AB".to_vec()));
        // Mid-string padding, invalid =X padding, and non-zero trailing pad bits must fail.
        assert!(base64_decode("QQ==QQ==").is_err());
        assert!(base64_decode("QQ=A").is_err());
        assert!(base64_decode("QR==").is_err());
        assert!(base64_decode("QUJ=").is_err());

        let feed = render_feed_json(
            "0.1.0",
            "stable",
            "2026\"inject\n\u{202E}",
            &BTreeMap::new(),
        );
        assert!(feed.contains("\"published_at\": \"2026\\\"inject\\n\\u202e\""));
        assert!(!feed.contains('\u{202E}'));

        assert!(validate_archive_entry_path("bin/srx-sn").is_ok());
        assert!(validate_archive_entry_path("C:evil.exe").is_err());
        assert!(validate_archive_entry_path("bin/bad\x1b").is_err());
        assert!(validate_archive_entry_path("bin/bad\u{202E}").is_err());
        assert!(validate_archive_entry_path("../escape").is_err());
    }

    #[test]
    fn verify_dir_rejects_duplicate_sha256sums_and_dsse_rejects_duplicate_payload() {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let dir = env::temp_dir().join(format!(
            "sn-xtask-rel-dup-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        assert!(fs::create_dir_all(&dir).is_ok());

        let zero_sha = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
        assert!(fs::write(dir.join("a.bin"), b"").is_ok());
        assert!(
            fs::write(
                dir.join("SHA256SUMS"),
                format!("{zero_sha}  a.bin\n{zero_sha}  a.bin\n")
            )
            .is_ok()
        );
        let err = verify_dir(&dir, None).err().unwrap_or_default();
        assert!(err.contains("Duplicate artifact filename"), "got: {err}");
        let _ = fs::remove_dir_all(&dir);

        let dup_dsse = "{\"payloadType\":\"application/vnd.in-toto+json\",\"payload\":\"e30=\",\"payload\":\"e30=\"}\n";
        assert!(verify_dsse_envelope(dup_dsse, &[]).is_err());

        let args = |items: &[&str]| items.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert!(cmd_smoke(&args(&["--archive", "a", "--archive", "b"])).is_err());
        assert!(cmd_smoke(&args(&["--archive", ""])).is_err());
        assert!(cmd_verify(&args(&["--out", "a", "--out", "b"])).is_err());
        assert!(cmd_verify(&args(&["--principal", "a", "--principal", "b"])).is_err());
    }

    #[test]
    fn validates_version_triple_filenames_sbom_escaping_and_dsse_binding() -> Result<(), String> {
        assert!(validate_version("0.1.0-alpha.1").is_ok());
        let long_ver = format!("0.1.0+{}", "a".repeat(64));
        for bad in ["-1.0.0", "0..1", long_ver.as_str(), ""] {
            assert!(validate_version(bad).is_err(), "ver={bad}");
        }
        let long_triple = "a".repeat(129);
        for bad in ["a..b", "-x86_64", long_triple.as_str(), ""] {
            assert!(validate_triple(bad).is_err(), "triple={bad}");
        }
        for bad in ["-flag.tar.gz", "a\u{202E}b.zip", "nul.tar.gz", "CON"] {
            assert!(!is_safe_artifact_filename(bad), "name={bad:?}");
        }
        let ver_err = validate_version("\x1b[31mSRX-SECRET:verleak999")
            .err()
            .unwrap_or_default();
        assert!(
            ver_err.contains("[REDACTED:K-INV-12]")
                && !ver_err.contains("verleak999")
                && !ver_err.contains('\x1b'),
            "validate_version leaked secret: {ver_err:?}"
        );
        let triple_err = validate_triple("\x1b[31mghp_tripleleak888")
            .err()
            .unwrap_or_default();
        assert!(
            triple_err.contains("[REDACTED:K-INV-12]")
                && !triple_err.contains("tripleleak888")
                && !triple_err.contains('\x1b'),
            "validate_triple leaked secret: {triple_err:?}"
        );

        let sbom = render_cyclonedx_1_6_sbom("0.1.0\"bad\n", &BTreeMap::new());
        assert!(!sbom.contains("0.1.0\"bad"));
        assert!(sbom.contains("0.1.0\\\"bad\\n"));

        let no_pred = base64_encode(br#"{"_type":"https://in-toto.io/Statement/v1","subject":[]}"#);
        let env_no_pred = format!(
            "{{\"payloadType\":\"application/vnd.in-toto+json\",\"payload\":\"{no_pred}\",\"signatures\":[]}}"
        );
        assert!(verify_dsse_envelope(&env_no_pred, &[]).is_err());
        assert!(verify_dsse_envelope(&format!("prefix{env_no_pred}"), &[]).is_err());
        let dup_pt = format!(
            "{{\"payloadType\":\"application/vnd.in-toto+json\",\"payloadType\":\"x\",\"payload\":\"{no_pred}\"}}"
        );
        assert!(verify_dsse_envelope(&dup_pt, &[]).is_err());

        let valid_stmt = base64_encode(
            br#"{"_type":"https://in-toto.io/Statement/v1","predicateType":"https://slsa.dev/provenance/v1","subject":[{"digest":{"sha256":"abc"}}]}"#,
        );
        let env_ok = format!(
            "{{\"payloadType\":\"application/vnd.in-toto+json\",\"payload\":\"{valid_stmt}\",\"signatures\":[]}}"
        );
        assert!(
            verify_dsse_envelope(
                &env_ok,
                &[("shulni.cdx.json".to_owned(), "missing_sbom_sha".to_owned())]
            )
            .is_err()
        );

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            static SEQ: AtomicU64 = AtomicU64::new(0);
            let root = env::temp_dir().join(format!(
                "sn-xtask-rel-symdir-{}-{}",
                std::process::id(),
                SEQ.fetch_add(1, Ordering::Relaxed)
            ));
            let real = root.join("real");
            let link = root.join("link");
            fs::create_dir_all(&real).map_err(|e| e.to_string())?;
            symlink(&real, &link).map_err(|e| e.to_string())?;
            assert!(verify_dir(&link, None).is_err());
            let _ = fs::remove_dir_all(&root);
        }
        Ok(())
    }

    #[test]
    fn archive_listing_validators_block_case_collisions_special_modes_empty_and_caps() {
        let arch = Path::new("dist.tar.gz");
        assert!(
            validate_archive_listing("./bin/srx-sn\nshare/shulni/stdlib/a.sn\n", "tar", arch)
                .is_ok()
        );
        assert!(validate_archive_listing("", "tar", arch).is_err());
        assert!(validate_archive_listing("./bin/srx-sn\nbin/srx-sn\n", "tar", arch).is_err());
        assert!(validate_archive_listing("bin/srx-sn\nBIN/SRX-SN\n", "tar", arch).is_err());
        assert!(validate_archive_listing("bin/CON.exe\n", "zip", arch).is_err());

        let too_many_entries = (0..=MAX_COPY_ENTRIES)
            .map(|i| format!("f/{i}"))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(validate_archive_listing(&too_many_entries, "tar", arch).is_err());

        assert!(
            validate_tar_verbose_listing(
                "-rwxr-xr-x 0/0 10 2026-01-01 00:00 bin/srx-sn\ndrwxr-xr-x 0/0 0 2026-01-01 00:00 bin/\n",
                arch
            )
            .is_ok()
        );
        for bad_mode in [
            "lrwxrwxrwx 0/0 0 2026-01-01 00:00 bin/evil -> /etc/passwd",
            "hrw-r--r-- 0/0 0 2026-01-01 00:00 bin/hard",
            "prw-r--r-- 0/0 0 2026-01-01 00:00 bin/fifo",
            "crw-r--r-- 0/0 0 2026-01-01 00:00 bin/chr",
        ] {
            assert!(
                validate_tar_verbose_listing(bad_mode, arch).is_err(),
                "expected tar mode rejection for {bad_mode}"
            );
        }
        let dirty_tar = "lrwxrwxrwx 0/0 0 \x1b[31m\u{009B}2J SRX-SECRET:tar_leak";
        let tar_err = validate_tar_verbose_listing(dirty_tar, arch)
            .err()
            .unwrap_or_default();
        assert!(!tar_err.contains('\x1b'));
        assert!(!tar_err.contains('\u{009B}'));
        assert!(!tar_err.contains("tar_leak"));
        assert!(tar_err.contains("[REDACTED:K-INV-12]"), "{tar_err:?}");

        let ok_zip = concat!(
            "Archive:  dist.zip\n",
            "Zip file size: 100 bytes, number of entries: 2\n",
            "-rwxr-xr-x  3.0 unx  10 bx defN 26-Jan-01 00:00 bin/srx-sn\n",
            "drwxr-xr-x  3.0 unx   0 bx stor 26-Jan-01 00:00 bin/\n",
            "2 files, 10 bytes uncompressed, 10 bytes compressed:  0.0%\n",
        );
        assert!(validate_zip_mode_listing(ok_zip, arch).is_ok());
        for bad_zip in [
            "lrwxrwxrwx  3.0 unx  10 bx stor 26-Jan-01 00:00 bin/sym",
            "prw-r--r--  3.0 unx   0 bx stor 26-Jan-01 00:00 bin/fifo",
            "crw-r--r--  3.0 unx   0 bx stor 26-Jan-01 00:00 bin/chr",
            "brw-r--r--  3.0 unx   0 bx stor 26-Jan-01 00:00 bin/blk",
            "srwxr-xr-x  3.0 unx   0 bx stor 26-Jan-01 00:00 bin/sock",
        ] {
            assert!(
                validate_zip_mode_listing(bad_zip, arch).is_err(),
                "expected zip mode rejection for {bad_zip}"
            );
        }
        let too_many_zip = "-rwxr-xr-x  3.0 unx 1 bx stor 26-Jan-01 00:00 a\n"
            .repeat(MAX_COPY_ENTRIES.saturating_add(9));
        assert!(validate_zip_mode_listing(&too_many_zip, arch).is_err());
    }

    #[test]
    fn dist_build_plan_separates_zero_oracle_lsp_and_supports_retired_oracle() -> Result<(), String>
    {
        let root = env::temp_dir().join(format!("sn-rel-dist-plan-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).map_err(|e| e.to_string())?;
        fs::write(root.join("VERSION"), "0.0.1\n").map_err(|e| e.to_string())?;

        // Without crates/srx-sn/Cargo.toml: only sn-bridge and sn-reg built alongside --no-default-features sn-lsp.
        assert_eq!(dist_build_plan(&root, false), vec!["sn-bridge", "sn-reg"]);
        assert_eq!(dist_build_plan(&root, true), vec!["sn-bridge", "sn-reg"]);

        // With crates/srx-sn/Cargo.toml: srx-sn built unless --srx-sn-bin overrides it.
        fs::create_dir_all(root.join("crates/srx-sn")).map_err(|e| e.to_string())?;
        fs::write(root.join("crates/srx-sn/Cargo.toml"), "[package]\n")
            .map_err(|e| e.to_string())?;
        assert_eq!(
            dist_build_plan(&root, false),
            vec!["srx-sn", "sn-bridge", "sn-reg"]
        );
        assert_eq!(dist_build_plan(&root, true), vec!["sn-bridge", "sn-reg"]);

        // --dry-run accepts --srx-sn-bin and rejects duplicates.
        let ok_args = vec![
            "--dry-run".to_owned(),
            "--srx-sn-bin".to_owned(),
            "target/bootstrap/srx-sn".to_owned(),
        ];
        assert!(cmd_dist(&root, &ok_args).is_ok());
        let dup_args = vec![
            "--dry-run".to_owned(),
            "--srx-sn-bin".to_owned(),
            "a".to_owned(),
            "--srx-sn-bin".to_owned(),
            "b".to_owned(),
        ];
        assert!(cmd_dist(&root, &dup_args).is_err());

        let _ = fs::remove_dir_all(&root);
        Ok(())
    }

    #[test]
    fn sbom_for_repo_includes_canonical_sn_packages_and_drops_retired_oracles() -> Result<(), String>
    {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let root = env::temp_dir().join(format!(
            "sn-rel-sbom-repo-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&root);
        for rel in [
            "crates/sn-sys/Cargo.toml",
            "crates/sn-lsp/Cargo.toml",
            "crates/sn-bridge/Cargo.toml",
            "crates/sn-reg/Cargo.toml",
            "stdlib/sn-base/sn.toml",
            "stdlib/sn-bridge/sn.toml",
            "tools/sn-verify/sn.toml",
            "compiler/srx-sn/sn.toml",
        ] {
            let p = root.join(rel);
            if let Some(parent) = p.parent() {
                fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            fs::write(&p, "name = \"stub\"\n").map_err(|e| e.to_string())?;
        }
        let sbom = render_cyclonedx_1_6_sbom_for_repo(Some(&root), "0.4.0", &BTreeMap::new());
        let _ = fs::remove_dir_all(&root);
        assert!(!sbom.contains("pkg:cargo/srx-sn@"));
        assert!(!sbom.contains("pkg:cargo/sn-base@"));
        for expected in [
            "pkg:cargo/sn-sys@0.4.0",
            "pkg:cargo/sn-lsp@0.4.0",
            "pkg:cargo/sn-bridge@0.4.0",
            "pkg:cargo/sn-reg@0.4.0",
            "pkg:generic/shulni/sn-base@0.4.0",
            "Apache-2.0 WITH LLVM-exception",
            "pkg:generic/shulni/sn-bridge@0.4.0",
            "pkg:generic/shulni/sn-verify@0.4.0",
            "pkg:generic/shulni/srx-sn@0.4.0",
        ] {
            assert!(sbom.contains(expected), "missing {expected} in {sbom}");
        }
        Ok(())
    }

    #[test]
    fn sbom_for_empty_repo_with_artifact_has_no_leading_comma() -> Result<(), String> {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let root = env::temp_dir().join(format!(
            "sn-rel-sbom-empty-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).map_err(|e| e.to_string())?;
        let mut artifacts = BTreeMap::new();
        let name = "shulni-v0.4.0-x86_64-unknown-linux-gnu.tar.gz".to_owned();
        artifacts.insert(
            name.clone(),
            Artifact {
                name,
                target: "x86_64-unknown-linux-gnu".to_owned(),
                bytes: 128,
                sha256: "deadbeef".to_owned(),
            },
        );
        let sbom = render_cyclonedx_1_6_sbom_for_repo(Some(&root), "0.4.0", &artifacts);
        let _ = fs::remove_dir_all(&root);
        assert!(
            sbom.contains("\"components\": [\n    {\"type\": \"file\""),
            "unexpected components prefix: {sbom}"
        );
        Ok(())
    }

    #[test]
    fn archive_listing_rejects_mixed_separators_and_trailing_dot_or_space() {
        let arch = Path::new("shulni.zip");
        assert!(validate_archive_listing("bin/srx-sn\nbin\\srx-sn\n", "zip", arch).is_err());
        assert!(validate_archive_listing("bin/srx-sn.\n", "zip", arch).is_err());
        assert!(validate_archive_listing("bin/srx-sn \n", "zip", arch).is_err());
        assert!(validate_archive_listing("bin/srx-sn\n", "zip", arch).is_ok());
    }

    #[test]
    fn verify_dir_rejects_case_collisions_self_entries_zero_sha_and_swapped_dsse_subject()
    -> Result<(), String> {
        let dir = create_private_temp_dir("sn-xtask-rel-hardening")?;
        let data_a = b"alpha-archive";
        let sha_a = crate::sha256::sha256_hex(data_a);
        let zero_sha = "0".repeat(64);
        let name_a = "shulni-v0.1.0-aarch64-apple-darwin.tar.gz";
        let name_b = "shulni-v0.1.0-x86_64-unknown-linux-gnu.tar.gz";
        let dsse_name = "shulni-v0.1.0.intoto.jsonl";

        fs::write(dir.join(name_a), data_a).map_err(|e| e.to_string())?;
        fs::write(dir.join(name_b), data_a).map_err(|e| e.to_string())?;

        // Case-colliding artifact filenames rejected.
        fs::write(
            dir.join("SHA256SUMS"),
            format!(
                "{sha_a}  {name_a}\n{sha_a}  {}\n",
                name_a.to_ascii_uppercase()
            ),
        )
        .map_err(|e| e.to_string())?;
        assert!(verify_dir(&dir, None).is_err());

        // Self-referential SHA256SUMS / SHA256SUMS.sig entries rejected.
        for self_name in ["SHA256SUMS", "sha256sums", "SHA256SUMS.sig"] {
            fs::write(dir.join("SHA256SUMS"), format!("{sha_a}  {self_name}\n"))
                .map_err(|e| e.to_string())?;
            assert!(
                verify_dir(&dir, None).is_err(),
                "expected rejection for {self_name}"
            );
        }

        // All-zero SHA-256 digest rejected.
        fs::write(dir.join("SHA256SUMS"), format!("{zero_sha}  {name_a}\n"))
            .map_err(|e| e.to_string())?;
        assert!(verify_dir(&dir, None).is_err());

        // DSSE subject binding rejects swapped artifact name even with valid digest.
        let swapped_dsse = render_dsse_intoto_provenance("0.1.0", &[(name_b, &sha_a)]);
        fs::write(dir.join(dsse_name), &swapped_dsse).map_err(|e| e.to_string())?;
        let dsse_sha = crate::sha256::sha256_hex(swapped_dsse.as_bytes());
        fs::write(
            dir.join("SHA256SUMS"),
            format!("{sha_a}  {name_a}\n{dsse_sha}  {dsse_name}\n"),
        )
        .map_err(|e| e.to_string())?;
        assert!(verify_dir(&dir, None).is_err());

        // Matching canonical subject binding passes.
        let good_dsse = render_dsse_intoto_provenance("0.1.0", &[(name_a, &sha_a)]);
        fs::write(dir.join(dsse_name), &good_dsse).map_err(|e| e.to_string())?;
        let good_dsse_sha = crate::sha256::sha256_hex(good_dsse.as_bytes());
        fs::write(
            dir.join("SHA256SUMS"),
            format!("{sha_a}  {name_a}\n{good_dsse_sha}  {dsse_name}\n"),
        )
        .map_err(|e| e.to_string())?;
        assert_eq!(verify_dir(&dir, None), Ok(2));

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn write_file_mkp_and_ensure_regular_safe_reject_symlink_ancestors() -> Result<(), String> {
        use std::os::unix::fs::symlink;

        let dir = env::temp_dir().join(format!(
            "sn-xtask-rel-anc-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let _ = fs::remove_dir_all(&dir);
        let real = dir.join("real");
        let link = dir.join("link");
        fs::create_dir_all(&real).map_err(|e| e.to_string())?;
        fs::write(real.join("real.txt"), b"ok").map_err(|e| e.to_string())?;
        symlink(&real, &link).map_err(|e| e.to_string())?;

        assert!(write_file_mkp(&link.join("sub/file.txt"), "x").is_err());
        assert!(ensure_regular_safe(&link.join("real.txt"), "sig").is_err());

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn windows_reserved_stem_covers_conin_conout_zero_ports_and_trailing_spaces() {
        for bad in [
            "CONIN$",
            "conin$.txt",
            "CONOUT$",
            "COM0",
            "LPT0",
            "con .txt",
            "nul  .tar.gz",
        ] {
            assert!(
                is_windows_reserved_stem(bad),
                "expected reserved rejection for {bad:?}"
            );
            assert!(
                !is_safe_artifact_filename(bad),
                "expected unsafe artifact rejection for {bad:?}"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn copy_dir_recursive_and_copy_exec_reject_symlink_targets() -> Result<(), String> {
        let dir = std::env::temp_dir().join(format!("sn-release-copy-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let src_dir = dir.join("src");
        let dst_dir = dir.join("dst");
        let outside = dir.join("outside.txt");
        fs::create_dir_all(&src_dir).map_err(|e| e.to_string())?;
        fs::create_dir_all(&dst_dir).map_err(|e| e.to_string())?;
        fs::write(src_dir.join("a.txt"), b"hello").map_err(|e| e.to_string())?;
        fs::write(&outside, b"keep").map_err(|e| e.to_string())?;
        let link = dst_dir.join("a.txt");
        std::os::unix::fs::symlink(&outside, &link).map_err(|e| e.to_string())?;
        assert!(copy_dir_recursive(&src_dir, &dst_dir).is_err());
        assert_eq!(fs::read(&outside).map_err(|e| e.to_string())?, b"keep");

        let bin_src = dir.join("tool");
        let bin_dst = dir.join("tool_dst");
        fs::write(&bin_src, b"bin").map_err(|e| e.to_string())?;
        std::os::unix::fs::symlink(&outside, &bin_dst).map_err(|e| e.to_string())?;
        assert!(copy_exec(&bin_src, &bin_dst, false).is_err());
        assert_eq!(fs::read(&outside).map_err(|e| e.to_string())?, b"keep");

        let good_dst = dir.join("good_tool");
        copy_exec(&bin_src, &good_dst, false)?;
        assert_eq!(fs::read(&good_dst).map_err(|e| e.to_string())?, b"bin");
        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn prepare_archive_output_rejects_symlinks_and_dirs() -> Result<(), String> {
        let dir = std::env::temp_dir().join(format!("sn-release-archive-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let outside = dir.join("outside.zip");
        fs::write(&outside, b"keep").map_err(|e| e.to_string())?;

        let live_link = dir.join("live.zip");
        std::os::unix::fs::symlink(&outside, &live_link).map_err(|e| e.to_string())?;
        assert!(prepare_archive_output(&live_link, true).is_err());
        assert!(prepare_archive_output(&live_link, false).is_err());
        assert_eq!(fs::read(&outside).map_err(|e| e.to_string())?, b"keep");

        let dangling = dir.join("dangling.zip");
        std::os::unix::fs::symlink(dir.join("missing.zip"), &dangling)
            .map_err(|e| e.to_string())?;
        assert!(prepare_archive_output(&dangling, true).is_err());

        let subdir = dir.join("subdir.zip");
        fs::create_dir_all(&subdir).map_err(|e| e.to_string())?;
        assert!(prepare_archive_output(&subdir, true).is_err());

        let reg = dir.join("ok.zip");
        fs::write(&reg, b"old").map_err(|e| e.to_string())?;
        prepare_archive_output(&reg, false)?;
        assert!(reg.exists());
        prepare_archive_output(&reg, true)?;
        assert!(!reg.exists());

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn validate_path_arg_rejects_untrimmed_dash_oversize_reserved_ads_and_mixed_separators() {
        assert!(validate_path_arg("dist/release", "--out").is_ok());
        assert!(!is_safe_artifact_filename("artifact.tar.gz:ads"));
        let oversize = "a".repeat(MAX_RELEASE_PATH_BYTES + 1);
        for bad in [
            "",
            "   ",
            " dist",
            "dist ",
            "--out",
            oversize.as_str(),
            "a\u{202E}b",
            "dir/CON",
            "dir/out:ads",
            "dir/out.",
            "dir/sub /leaf",
            r"dir\CON",
            r"dir\COM0",
            r"dir\out.\leaf",
            r"dir\sub \leaf",
            r"dir\out:ads",
        ] {
            assert!(
                validate_path_arg(bad, "--out").is_err(),
                "expected validate_path_arg rejection for {bad:?}"
            );
        }
    }
}
