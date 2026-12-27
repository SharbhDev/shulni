//! Emits the `sn-island` ES module loader (`boot.js`) with zero tracked `.js` files.

use std::env;
use std::fs::{self, OpenOptions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicU64, Ordering};

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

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
        0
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
        0
    }
}

fn check_regular_target_or_missing(path: &Path) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            if meta.file_type().is_symlink() || !meta.file_type().is_file() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!(
                        "refusing to overwrite symlink or non-regular {}",
                        path.display()
                    ),
                ));
            }
            Ok(())
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err),
    }
}

fn ensure_safe_dir_nofollow(dir: &Path) -> io::Result<()> {
    if dir.as_os_str().is_empty() {
        return Ok(());
    }
    let mut to_create: Vec<PathBuf> = Vec::new();
    let mut cur = dir;
    loop {
        match fs::symlink_metadata(cur) {
            Ok(meta) => {
                if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        format!(
                            "refusing to write under symlink or non-directory {}",
                            cur.display()
                        ),
                    ));
                }
                break;
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                to_create.push(cur.to_path_buf());
                match cur.parent() {
                    Some(parent) if !parent.as_os_str().is_empty() && parent != cur => {
                        cur = parent;
                    }
                    _ => break,
                }
            }
            Err(err) => return Err(err),
        }
    }
    for sub in to_create.into_iter().rev() {
        match fs::create_dir(&sub) {
            Ok(()) => {}
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {}
            Err(err) => return Err(err),
        }
        let meta = fs::symlink_metadata(&sub)?;
        if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "refusing to write under symlink or non-directory {}",
                    sub.display()
                ),
            ));
        }
    }
    Ok(())
}

fn write_atomic_nofollow(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if path.file_name().is_none() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "output path must name a file",
        ));
    }
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        ensure_safe_dir_nofollow(parent)?;
    }
    check_regular_target_or_missing(path)?;
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let base = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("boot.js");
    let pid = std::process::id();
    let mut opened = None;
    for _ in 0..64u32 {
        let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let tmp = parent.join(format!(".{base}.tmp.{pid}.{seq}"));
        let mut opts = OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt as _;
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
            format!("failed allocating unique temp file for {}", path.display()),
        ));
    };
    let write_res = (|| -> io::Result<()> {
        let meta = file.metadata()?;
        if !meta.file_type().is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("temp file {} is not regular", tmp.display()),
            ));
        }
        file.write_all(bytes)?;
        file.sync_all()
    })();
    drop(file);
    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    if let Err(err) = check_regular_target_or_missing(path) {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    if let Err(err) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    Ok(())
}

#[derive(Debug, PartialEq, Eq)]
enum BootCommand {
    Out(PathBuf),
    Help,
    Version,
}

fn is_invisible_or_format(c: char) -> bool {
    matches!(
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

fn validate_out_path(val: &str) -> Result<PathBuf, String> {
    if val.trim().is_empty()
        || val.starts_with('-')
        || val
            .chars()
            .any(|c| c.is_control() || is_invisible_or_format(c))
    {
        return Err("--out requires a valid non-empty file path.".to_owned());
    }
    let path = PathBuf::from(val);
    if path.file_name().is_none() {
        return Err("--out path must name a file.".to_owned());
    }
    Ok(path)
}

fn parse_cli_args(args: &[String]) -> Result<BootCommand, String> {
    if args.is_empty() {
        return Err("Usage: sn-island-boot --out <path>".to_owned());
    }
    let mut out: Option<PathBuf> = None;
    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--help" | "-h" => {
                if args.len() > 1 {
                    return Err(format!("Unexpected arguments with '{}'.", args[i]));
                }
                return Ok(BootCommand::Help);
            }
            "--version" | "-V" => {
                if args.len() > 1 {
                    return Err(format!("Unexpected arguments with '{}'.", args[i]));
                }
                return Ok(BootCommand::Version);
            }
            "--out" => {
                if out.is_some() {
                    return Err("Duplicate --out argument.".to_owned());
                }
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err("--out requires a file path.".to_owned());
                };
                out = Some(validate_out_path(val)?);
            }
            other => {
                if let Some(val) = other.strip_prefix("--out=") {
                    if out.is_some() {
                        return Err("Duplicate --out argument.".to_owned());
                    }
                    out = Some(validate_out_path(val)?);
                } else {
                    return Err(format!("Unknown argument '{other}'."));
                }
            }
        }
        i += 1;
    }
    out.map(BootCommand::Out)
        .ok_or_else(|| "Usage: sn-island-boot --out <path>".to_owned())
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    match parse_cli_args(&args) {
        Ok(BootCommand::Help) => {
            println!("Usage: sn-island-boot --out <path>");
            ExitCode::SUCCESS
        }
        Ok(BootCommand::Version) => {
            println!("sn-island-boot {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        Ok(BootCommand::Out(out)) => {
            if let Err(err) =
                write_atomic_nofollow(&out, sn_island::boot::STUDIO_BOOT_JS.as_bytes())
            {
                eprintln!("Failed to write output: {err}");
                return ExitCode::FAILURE;
            }
            ExitCode::SUCCESS
        }
        Err(msg) => {
            eprintln!("{msg}");
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn write_atomic_nofollow_writes_regular_file() -> io::Result<()> {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir =
            std::env::temp_dir().join(format!("sn-island-boot-{}-{nanos}", std::process::id()));
        let out = dir.join("nested").join("boot.js");
        write_atomic_nofollow(&out, b"// island\n")?;
        assert_eq!(fs::read(&out)?, b"// island\n");
        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn write_atomic_nofollow_rejects_symlink_target() -> io::Result<()> {
        use std::os::unix::fs::symlink;

        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir =
            std::env::temp_dir().join(format!("sn-island-sym-{}-{nanos}", std::process::id()));
        fs::create_dir_all(&dir)?;
        let victim = dir.join("victim.js");
        fs::write(&victim, "keep")?;
        let link = dir.join("boot.js");
        symlink(&victim, &link)?;
        assert!(write_atomic_nofollow(&link, b"overwrite").is_err());
        assert_eq!(fs::read_to_string(&victim)?, "keep");
        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn write_atomic_nofollow_rejects_symlink_ancestor_on_missing_nested_dir() -> io::Result<()> {
        use std::os::unix::fs::symlink;

        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir =
            std::env::temp_dir().join(format!("sn-island-anc-{}-{nanos}", std::process::id()));
        let outside = dir.join("outside");
        let base = dir.join("base");
        fs::create_dir_all(&outside)?;
        fs::create_dir_all(&base)?;
        let link = base.join("escape");
        symlink(&outside, &link)?;

        let target = link.join("nested").join("boot.js");
        assert!(write_atomic_nofollow(&target, b"// nope\n").is_err());
        assert!(!outside.join("nested").exists());
        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn parse_cli_args_enforces_strict_flags_and_safe_paths() {
        let s = |v: &str| v.to_owned();
        assert_eq!(
            parse_cli_args(&[s("--out"), s("dist/boot.js")]),
            Ok(BootCommand::Out(PathBuf::from("dist/boot.js")))
        );
        assert_eq!(
            parse_cli_args(&[s("--out=dist/boot.js")]),
            Ok(BootCommand::Out(PathBuf::from("dist/boot.js")))
        );
        assert_eq!(parse_cli_args(&[s("--help")]), Ok(BootCommand::Help));
        assert_eq!(parse_cli_args(&[s("--version")]), Ok(BootCommand::Version));

        for bad in [
            vec![],
            vec![s("--out")],
            vec![s("--out"), s("   ")],
            vec![s("--out"), s("-other")],
            vec![s("--out"), s("bad\nboot.js")],
            vec![s("--out"), s("bad\u{202E}boot.js")],
            vec![s("--out"), s("bad\u{E0001}boot.js")],
            vec![s("--out"), s("..")],
            vec![s("--out"), s("a.js"), s("--out"), s("b.js")],
            vec![s("--help"), s("--out"), s("a.js")],
            vec![s("--unknown")],
        ] {
            assert!(parse_cli_args(&bad).is_err(), "expected err for {bad:?}");
        }
    }
}
