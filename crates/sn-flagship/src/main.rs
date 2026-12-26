//! Build-time CLI emitting `boot.js` with atomic `O_NOFOLLOW`/`O_NONBLOCK` writes.

use std::env;
use std::fs::{self, OpenOptions};
use std::io::{self, Write as _};
use std::path::Path;
use std::process::ExitCode;
use std::sync::atomic::{AtomicU64, Ordering};

static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

#[cfg(all(target_os = "linux", any(target_arch = "aarch64", target_arch = "arm")))]
const UNIX_O_NOFOLLOW: i32 = 0o100000;
#[cfg(all(
    target_os = "linux",
    not(any(target_arch = "aarch64", target_arch = "arm"))
))]
const UNIX_O_NOFOLLOW: i32 = 0o400000;
#[cfg(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "freebsd",
    target_os = "openbsd",
    target_os = "netbsd",
    target_os = "dragonfly"
))]
const UNIX_O_NOFOLLOW: i32 = 0x0100;
#[cfg(all(
    unix,
    not(any(
        target_os = "linux",
        target_os = "macos",
        target_os = "ios",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly"
    ))
))]
const UNIX_O_NOFOLLOW: i32 = 0;

#[cfg(target_os = "linux")]
const UNIX_O_NONBLOCK: i32 = 0x800;
#[cfg(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "freebsd",
    target_os = "openbsd",
    target_os = "netbsd",
    target_os = "dragonfly"
))]
const UNIX_O_NONBLOCK: i32 = 0x0004;
#[cfg(all(
    unix,
    not(any(
        target_os = "linux",
        target_os = "macos",
        target_os = "ios",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly"
    ))
))]
const UNIX_O_NONBLOCK: i32 = 0;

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
                | '\u{FEFF}'
                | '\u{FFA0}'
                | '\u{E0000}'..='\u{E007F}'
        )
}

fn validate_out_path_arg(raw: &str) -> io::Result<()> {
    if raw.trim().is_empty() || raw.chars().any(is_unsafe_cli_char) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid --out path: empty or contains unsafe control/invisible characters",
        ));
    }
    Ok(())
}

fn reject_symlink_deepest_existing_ancestor(parent: &Path) -> io::Result<()> {
    let mut cur = parent;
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
                return Ok(());
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound => match cur.parent() {
                Some(p) if !p.as_os_str().is_empty() => cur = p,
                _ => return Ok(()),
            },
            Err(err) => return Err(err),
        }
    }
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
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        reject_symlink_deepest_existing_ancestor(parent)?;
        fs::create_dir_all(parent)?;
        let meta = fs::symlink_metadata(parent)?;
        if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("refusing symlink parent {}", parent.display()),
            ));
        }
    }
    check_regular_target_or_missing(path)?;
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = parent.join(format!(".boot-{}-{seq}.tmp", std::process::id()));
    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(UNIX_O_NOFOLLOW | UNIX_O_NONBLOCK);
    }
    let mut file = opts.open(&tmp)?;
    let res = file.write_all(bytes).and_then(|()| file.sync_all());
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

fn parse_out_arg(args: &[String]) -> Result<Option<String>, &'static str> {
    let mut out_path: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--out" if i + 1 < args.len() => {
                if out_path.is_some() {
                    return Err("duplicate --out flag");
                }
                if validate_out_path_arg(&args[i + 1]).is_err() {
                    return Err("invalid --out path");
                }
                out_path = Some(args[i + 1].clone());
                i += 2;
            }
            _ => return Err("Usage: sn-flagship-boot --out <path>"),
        }
    }
    Ok(out_path)
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let out_path = match parse_out_arg(&args) {
        Ok(p) => p,
        Err(msg) => {
            eprintln!("{msg}");
            return ExitCode::from(2);
        }
    };
    let js = sn_flagship::emit_boot_js();
    if let Some(p) = out_path {
        if let Err(err) = write_atomic_nofollow(Path::new(&p), js.as_bytes()) {
            eprintln!("ERROR: {err}");
            return ExitCode::FAILURE;
        }
    } else {
        print!("{js}");
    }
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_out_arg_rejects_duplicate_empty_and_invisible_paths() {
        assert_eq!(parse_out_arg(&[]), Ok(None));
        assert_eq!(
            parse_out_arg(&["--out".to_owned(), "boot.js".to_owned()]),
            Ok(Some("boot.js".to_owned()))
        );
        assert!(
            parse_out_arg(&[
                "--out".to_owned(),
                "a.js".to_owned(),
                "--out".to_owned(),
                "b.js".to_owned()
            ])
            .is_err()
        );
        assert!(parse_out_arg(&["--out".to_owned(), "   ".to_owned()]).is_err());
        assert!(parse_out_arg(&["--out".to_owned(), "boot\u{E0061}.js".to_owned()]).is_err());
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
