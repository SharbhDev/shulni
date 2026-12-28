//! Build-time CLI emitting `boot.js` with atomic `O_NOFOLLOW`/`O_NONBLOCK` writes.

use std::env;
use std::fs::{self, OpenOptions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicU64, Ordering};

static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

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

fn is_unsafe_cli_char(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{00AD}'
                | '\u{034F}'
                | '\u{061C}'
                | '\u{115F}'..='\u{1160}'
                | '\u{17B4}'..='\u{17B5}'
                | '\u{180E}'
                | '\u{200B}'..='\u{200F}'
                | '\u{2028}'..='\u{202E}'
                | '\u{2060}'..='\u{206F}'
                | '\u{3164}'
                | '\u{FE00}'..='\u{FE0F}'
                | '\u{FEFF}'
                | '\u{FFA0}'
                | '\u{FFF9}'..='\u{FFFB}'
                | '\u{E0000}'..='\u{E007F}'
        )
}

fn validate_out_path_arg(raw: &str) -> io::Result<()> {
    if raw.trim().is_empty()
        || raw.starts_with('-')
        || raw.ends_with('/')
        || raw.ends_with('\\')
        || raw.chars().any(is_unsafe_cli_char)
        || Path::new(raw).file_name().is_none()
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid --out path: empty, directory-only, flag-like, or contains unsafe characters",
        ));
    }
    Ok(())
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
                            "refusing symlink or non-directory ancestor {}",
                            cur.display()
                        ),
                    ));
                }
                break;
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                to_create.push(cur.to_path_buf());
                match cur.parent() {
                    Some(p) if !p.as_os_str().is_empty() && p != cur => cur = p,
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
                    "refusing symlink or non-directory ancestor {}",
                    sub.display()
                ),
            ));
        }
    }
    Ok(())
}

fn check_regular_target_or_missing(path: &Path) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            if meta.file_type().is_symlink() || !meta.file_type().is_file() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!("refusing non-regular {}", path.display()),
                ));
            }
            Ok(())
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err),
    }
}

fn write_atomic_nofollow(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if bytes.len() > 64 * 1024 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "boot.js output exceeds 64 KiB safety cap",
        ));
    }
    if path.as_os_str().is_empty() || path.file_name().is_none() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "refusing to write directory or empty path {}",
                path.display()
            ),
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
    let pid = std::process::id();
    let mut opened = None;
    for _ in 0..64u32 {
        let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp = parent.join(format!(".boot-{pid}-{seq}.tmp"));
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
            format!("failed allocating unique temp file for {}", path.display()),
        ));
    };
    let res = (|| -> io::Result<()> {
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
    if let Err(err) = res {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    if let Err(err) = check_regular_target_or_missing(path).and_then(|()| fs::rename(&tmp, path)) {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    Ok(())
}

#[derive(Debug, PartialEq, Eq)]
enum BootCommand {
    Stdout,
    Out(String),
    Help,
    Version,
}

fn parse_cli_args(args: &[String]) -> Result<BootCommand, &'static str> {
    if args.len() == 1 {
        match args[0].as_str() {
            "-h" | "--help" => return Ok(BootCommand::Help),
            "-V" | "--version" => return Ok(BootCommand::Version),
            _ => {}
        }
    }
    let mut out_path: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        if arg == "--out" {
            if i + 1 >= args.len() {
                return Err("Usage: sn-flagship-boot --out <path>");
            }
            if out_path.is_some() {
                return Err("duplicate --out flag");
            }
            if validate_out_path_arg(&args[i + 1]).is_err() {
                return Err("invalid --out path");
            }
            out_path = Some(args[i + 1].clone());
            i += 2;
        } else if let Some(val) = arg.strip_prefix("--out=") {
            if out_path.is_some() {
                return Err("duplicate --out flag");
            }
            if validate_out_path_arg(val).is_err() {
                return Err("invalid --out path");
            }
            out_path = Some(val.to_owned());
            i += 1;
        } else {
            return Err("Usage: sn-flagship-boot --out <path>");
        }
    }
    Ok(out_path.map_or(BootCommand::Stdout, BootCommand::Out))
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    match parse_cli_args(&args) {
        Ok(BootCommand::Help) => {
            println!("Usage: sn-flagship-boot [--out <path>]");
            ExitCode::SUCCESS
        }
        Ok(BootCommand::Version) => {
            println!("sn-flagship-boot {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        Ok(BootCommand::Out(p)) => {
            let js = sn_flagship::emit_boot_js();
            if let Err(err) = write_atomic_nofollow(Path::new(&p), js.as_bytes()) {
                eprintln!("ERROR: {err}");
                return ExitCode::FAILURE;
            }
            ExitCode::SUCCESS
        }
        Ok(BootCommand::Stdout) => {
            print!("{}", sn_flagship::emit_boot_js());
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

    #[test]
    fn parse_cli_args_rejects_duplicate_empty_flag_dir_and_invisible_paths() {
        assert_eq!(parse_cli_args(&[]), Ok(BootCommand::Stdout));
        assert_eq!(
            parse_cli_args(&["--out".to_owned(), "boot.js".to_owned()]),
            Ok(BootCommand::Out("boot.js".to_owned()))
        );
        assert_eq!(
            parse_cli_args(&["--out=target/boot.js".to_owned()]),
            Ok(BootCommand::Out("target/boot.js".to_owned()))
        );
        assert_eq!(
            parse_cli_args(&["--help".to_owned()]),
            Ok(BootCommand::Help)
        );
        assert_eq!(parse_cli_args(&["-h".to_owned()]), Ok(BootCommand::Help));
        assert_eq!(
            parse_cli_args(&["--version".to_owned()]),
            Ok(BootCommand::Version)
        );
        assert_eq!(parse_cli_args(&["-V".to_owned()]), Ok(BootCommand::Version));

        for bad in [
            vec!["--out".to_owned()],
            vec![
                "--out".to_owned(),
                "a.js".to_owned(),
                "--out".to_owned(),
                "b.js".to_owned(),
            ],
            vec!["--out=a.js".to_owned(), "--out=b.js".to_owned()],
            vec!["--out".to_owned(), "   ".to_owned()],
            vec!["--out".to_owned(), "--flag".to_owned()],
            vec!["--out".to_owned(), "dir/".to_owned()],
            vec!["--out".to_owned(), "dir\\".to_owned()],
            vec!["--out".to_owned(), "..".to_owned()],
            vec!["--out".to_owned(), ".".to_owned()],
            vec!["--out".to_owned(), "boot\u{E0061}.js".to_owned()],
            vec!["--out".to_owned(), "boot\u{FE0F}.js".to_owned()],
            vec!["--unknown".to_owned()],
        ] {
            assert!(
                parse_cli_args(&bad).is_err(),
                "expected parse_cli_args to reject {bad:?}"
            );
        }
    }

    #[test]
    fn write_atomic_nofollow_rejects_empty_and_directory_paths() -> io::Result<()> {
        assert!(write_atomic_nofollow(Path::new(""), b"x").is_err());
        assert!(write_atomic_nofollow(Path::new("."), b"x").is_err());
        assert!(write_atomic_nofollow(Path::new(".."), b"x").is_err());
        let dir = std::env::temp_dir().join(format!("sn-flagship-dir-{}", std::process::id()));
        fs::create_dir_all(&dir)?;
        assert!(write_atomic_nofollow(&dir, b"x").is_err());
        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn write_atomic_nofollow_rejects_symlink_ancestor_before_mkdir() -> io::Result<()> {
        let base = std::env::temp_dir().join(format!("sn-flagship-cli-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let real = base.join("real");
        let link = base.join("link");
        fs::create_dir_all(&real)?;
        std::os::unix::fs::symlink(&real, &link)?;

        let nested = link.join("sub").join("boot.js");
        assert!(write_atomic_nofollow(&nested, b"console.log(1);").is_err());
        assert!(!real.join("sub").exists());

        let _ = fs::remove_dir_all(&base);
        Ok(())
    }
}
