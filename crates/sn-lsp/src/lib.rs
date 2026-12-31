//! `sn-lsp` — zero-dependency pure-Rust Language Server Protocol (`LSP 3.17`) server
//! for Shulni (`.sn`) backed directly by `srx-sn`.

#[cfg(feature = "in-process-oracle")]
pub mod analysis;
#[cfg(not(feature = "in-process-oracle"))]
#[path = "analysis_worker.rs"]
pub mod analysis;
pub mod doc_text;
pub mod guide_local;
pub mod json;
pub mod manifest_local;
pub mod profile;
pub mod scrub;
pub mod server;
pub mod sha256;
pub mod text_pos;
pub mod transport;
pub mod worker_client;
pub mod workspace;

pub use profile::LspProfile;
pub use server::LspServer;

/// Returns `true` when `meta` describes a symlink or (on Windows) an NTFS reparse point.
pub(crate) fn is_symlink_or_reparse(meta: &std::fs::Metadata) -> bool {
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
pub(crate) const fn unix_o_nofollow() -> i32 {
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
pub(crate) const fn unix_o_nonblock() -> i32 {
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

#[cfg(test)]
mod tests {
    use super::is_symlink_or_reparse;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn is_symlink_or_reparse_distinguishes_regular_entries_and_links() -> Result<(), String> {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "sn-lsp-reparse-check-{}-{nanos}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let file = dir.join("regular.sn");
        fs::write(&file, b"fn main() {}").map_err(|e| e.to_string())?;

        let dir_meta = fs::symlink_metadata(&dir).map_err(|e| e.to_string())?;
        let file_meta = fs::symlink_metadata(&file).map_err(|e| e.to_string())?;
        assert!(!is_symlink_or_reparse(&dir_meta));
        assert!(!is_symlink_or_reparse(&file_meta));

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let link = dir.join("link.sn");
            symlink(&file, &link).map_err(|e| e.to_string())?;
            let link_meta = fs::symlink_metadata(&link).map_err(|e| e.to_string())?;
            assert!(is_symlink_or_reparse(&link_meta));
        }

        #[cfg(windows)]
        {
            let target_dir = dir.join("target_dir");
            fs::create_dir_all(&target_dir).map_err(|e| e.to_string())?;
            let junction = dir.join("junction_dir");
            let status = std::process::Command::new("cmd")
                .args(["/C", "mklink", "/J"])
                .arg(&junction)
                .arg(&target_dir)
                .status()
                .map_err(|e| e.to_string())?;
            assert!(status.success(), "mklink /J failed");
            let junc_meta = fs::symlink_metadata(&junction).map_err(|e| e.to_string())?;
            assert!(is_symlink_or_reparse(&junc_meta));
            let _ = fs::remove_dir(&junction);
        }

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }
}
