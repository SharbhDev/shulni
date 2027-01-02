//! Deterministic zero-`cbindgen` 3-target emitter for `FoundationBridge` seams:
//! Shulni `.sn` extern modules, strict ISO C11 `ModuleSeam` headers (`abi/<seam>.h`),
//! and Rust `catch_unwind` host dispatch stubs (`specs/abi.md` §1–3).

use crate::schema::{self, BridgeSeamSpec, SRX_ABI_VERSION};
use std::fmt::Write as _;
use std::fs::{self, OpenOptions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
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

const MAX_SEAM_NAME_BYTES: usize = 128;
const MAX_SEAM_SCRUB_SCAN_BYTES: usize = 4_096;

fn validate_seam_filename(name: &str) -> Result<(), String> {
    if name.is_empty()
        || name.len() > MAX_SEAM_NAME_BYTES
        || name == "."
        || name == ".."
        || name.starts_with('-')
        || schema::is_windows_reserved_name(name)
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
    {
        let mut scan_end = name.len().min(MAX_SEAM_SCRUB_SCAN_BYTES);
        while scan_end > 0 && !name.is_char_boundary(scan_end) {
            scan_end -= 1;
        }
        let scrubbed =
            crate::pqc_mtu::scrub_telemetry_record(&name[..scan_end]).replace(['\n', '\t'], " ");
        let safe_preview = if scrubbed.len() <= MAX_SEAM_NAME_BYTES && name.len() <= scan_end {
            scrubbed
        } else {
            let mut end = scrubbed.len().min(MAX_SEAM_NAME_BYTES);
            while end > 0 && !scrubbed.is_char_boundary(end) {
                end -= 1;
            }
            let mut out = scrubbed[..end].to_owned();
            out.push_str("...");
            out
        };
        return Err(format!("Unsafe seam_name rejected: '{safe_preview}'."));
    }
    Ok(())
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

fn reject_symlink_dir(dir: &Path) -> Result<(), String> {
    if is_system_root_symlink(dir) {
        let meta =
            fs::metadata(dir).map_err(|e| format!("Failed inspecting '{}': {e}", dir.display()))?;
        if !meta.file_type().is_dir() {
            return Err(format!(
                "Refusing to use symlink or non-directory '{}'.",
                dir.display()
            ));
        }
    } else {
        let meta = fs::symlink_metadata(dir)
            .map_err(|e| format!("Failed inspecting '{}': {e}", dir.display()))?;
        if is_symlink_or_reparse(&meta) || !meta.file_type().is_dir() {
            return Err(format!(
                "Refusing to use symlink or non-directory '{}'.",
                dir.display()
            ));
        }
    }
    for ancestor in dir.ancestors().skip(1) {
        if ancestor.as_os_str().is_empty() || is_system_root_symlink(ancestor) {
            continue;
        }
        match fs::symlink_metadata(ancestor) {
            Ok(ameta) => {
                if is_symlink_or_reparse(&ameta) || !ameta.file_type().is_dir() {
                    return Err(format!(
                        "Refusing to use symlink or non-directory ancestor '{}'.",
                        ancestor.display()
                    ));
                }
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound => continue,
            Err(err) => {
                return Err(format!("Failed inspecting '{}': {err}", ancestor.display()));
            }
        }
    }
    Ok(())
}

fn ensure_safe_dir_nofollow(dir: &Path) -> Result<(), String> {
    if dir.as_os_str().is_empty() {
        return Ok(());
    }
    let mut to_create: Vec<PathBuf> = Vec::new();
    let mut cur = dir;
    loop {
        match fs::symlink_metadata(cur) {
            Ok(_) => {
                reject_symlink_dir(cur)?;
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
            Err(err) => {
                return Err(format!("Failed inspecting '{}': {err}", cur.display()));
            }
        }
    }
    for sub in to_create.into_iter().rev() {
        match fs::create_dir(&sub) {
            Ok(()) => {}
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {}
            Err(err) => {
                return Err(format!("Failed creating '{}': {err}", sub.display()));
            }
        }
        reject_symlink_dir(&sub)?;
    }
    reject_symlink_dir(dir)
}

fn check_target_not_symlink(path: &Path) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            if is_symlink_or_reparse(&meta) || !meta.file_type().is_file() {
                return Err(format!(
                    "Refusing to overwrite symlink or non-regular path '{}'.",
                    path.display()
                ));
            }
            Ok(())
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(format!("Failed inspecting '{}': {err}", path.display())),
    }
}

fn write_atomic_nofollow(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        ensure_safe_dir_nofollow(parent)?;
    }
    check_target_not_symlink(path)?;
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let base = path.file_name().and_then(|s| s.to_str()).unwrap_or("seam");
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
            Err(err) => {
                return Err(format!(
                    "Failed creating temp file '{}': {err}",
                    tmp.display()
                ));
            }
        }
    }
    let Some((tmp, mut file)) = opened else {
        return Err(format!(
            "Failed allocating unique temp file for '{}'.",
            path.display()
        ));
    };
    let write_res = (|| -> Result<(), String> {
        let meta = file
            .metadata()
            .map_err(|e| format!("Failed stating temp file '{}': {e}", tmp.display()))?;
        if is_symlink_or_reparse(&meta) || !meta.file_type().is_file() {
            return Err(format!(
                "Temp file '{}' is not a regular file.",
                tmp.display()
            ));
        }
        file.write_all(bytes)
            .map_err(|e| format!("Failed writing '{}': {e}", tmp.display()))?;
        file.sync_all()
            .map_err(|e| format!("Failed syncing '{}': {e}", tmp.display()))?;
        Ok(())
    })();
    drop(file);
    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    if let Err(err) = check_target_not_symlink(path) {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    if let Err(err) = reject_symlink_dir(parent) {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    if let Err(err) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(format!(
            "Failed committing '{}' -> '{}': {err}",
            tmp.display(),
            path.display()
        ));
    }
    Ok(())
}

/// Generated artifacts for one validated [`BridgeSeamSpec`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EmittedSeam {
    pub seam_name: String,
    pub sn_source: String,
    pub c11_header: String,
    pub rust_host_stub: String,
}

/// Validates `spec` and emits canonical `.sn`, ISO C11 `.h`, and Rust host stub sources.
pub fn emit_seam(spec: &BridgeSeamSpec) -> Result<EmittedSeam, Vec<String>> {
    schema::validate_seam_spec(spec)?;
    Ok(EmittedSeam {
        seam_name: spec.seam_name.to_owned(),
        sn_source: emit_sn_module(spec),
        c11_header: emit_c11_header(spec),
        rust_host_stub: emit_rust_host_stub(spec),
    })
}

fn emit_sn_module(spec: &BridgeSeamSpec) -> String {
    let mut out = String::new();
    for s in &spec.structs {
        let _ = writeln!(out, "pub struct {} {{", s.name);
        for f in &s.fields {
            let _ = writeln!(out, "    {}: {},", f.name, f.ty.sn_type());
        }
        out.push_str("}\n\n");
    }
    for op in &spec.ops {
        let params: Vec<String> = op
            .params
            .iter()
            .map(|p| format!("{}: {}", p.name, p.sn_ty))
            .collect();
        let mut effs = op.effects.clone();
        effs.sort_unstable();
        out.push_str("@no_trap\n@trusted_extern\n");
        if effs.is_empty() {
            let _ = writeln!(
                out,
                "extern fn {}({}) -> {}\n",
                op.name,
                params.join(", "),
                op.ret_sn
            );
        } else {
            let _ = writeln!(
                out,
                "extern fn {}({}) -> {} ! {{{}}}\n",
                op.name,
                params.join(", "),
                op.ret_sn,
                effs.join(", ")
            );
        }
    }
    let _ = writeln!(
        out,
        "@no_trap\npub fn {}_abi_version() -> U32 ! {{}} {{\n    {SRX_ABI_VERSION}\n}}",
        spec.seam_name
    );
    out
}

fn to_pascal_case(snake: &str) -> String {
    let mut out = String::new();
    for seg in snake.split(['_', '-']) {
        let mut chars = seg.chars();
        if let Some(first) = chars.next() {
            out.push(first.to_ascii_uppercase());
            out.extend(chars);
        }
    }
    out
}

fn emit_c11_header(spec: &BridgeSeamSpec) -> String {
    let guard = format!(
        "SRX_BRIDGE_{}_H",
        spec.seam_name.to_ascii_uppercase().replace('-', "_")
    );
    let mut out = String::new();
    let _ = writeln!(
        out,
        "/* Generated by sn-bridge (zero cbindgen, Apache-2.0). */"
    );
    let _ = writeln!(out, "#ifndef {guard}");
    let _ = writeln!(out, "#define {guard}");
    let _ = writeln!(out);
    let _ = writeln!(out, "#include <stddef.h>");
    let _ = writeln!(out, "#include <stdint.h>");
    let _ = writeln!(out);
    let _ = writeln!(out, "#ifndef SRX_ABI_VERSION");
    let _ = writeln!(out, "#define SRX_ABI_VERSION {SRX_ABI_VERSION}u");
    let _ = writeln!(out, "#endif");
    let _ = writeln!(out);
    let _ = writeln!(out, "#ifndef SRX_STATIC_ASSERT");
    let _ = writeln!(
        out,
        "#if defined(__cplusplus) || (defined(__STDC_VERSION__) && __STDC_VERSION__ >= 202311L)"
    );
    let _ = writeln!(
        out,
        "#define SRX_STATIC_ASSERT(cond, msg) static_assert(cond, msg)"
    );
    let _ = writeln!(out, "#else");
    let _ = writeln!(
        out,
        "#define SRX_STATIC_ASSERT(cond, msg) _Static_assert(cond, msg)"
    );
    let _ = writeln!(out, "#endif");
    let _ = writeln!(out, "#endif");
    let _ = writeln!(out);
    let _ = writeln!(out, "#ifdef __cplusplus");
    let _ = writeln!(out, "extern \"C\" {{");
    let _ = writeln!(out, "#endif");
    let _ = writeln!(out);

    let needs_slice_t = spec
        .structs
        .iter()
        .any(|s| s.fields.iter().any(|f| f.ty == schema::PodTy::ArenaSlice))
        || spec.ops.iter().any(|op| {
            op.ret_c.contains("srx_slice_t")
                || op.params.iter().any(|p| p.c_ty.contains("srx_slice_t"))
        });
    if needs_slice_t {
        let _ = writeln!(out, "#ifndef SRX_SLICE_T_DEFINED");
        let _ = writeln!(out, "#define SRX_SLICE_T_DEFINED");
        let _ = writeln!(out, "typedef struct srx_slice {{");
        let _ = writeln!(out, "    uint32_t arena_id;");
        let _ = writeln!(out, "    uint32_t offset;");
        let _ = writeln!(out, "    uint32_t len;");
        let _ = writeln!(out, "    uint32_t reserved;");
        let _ = writeln!(out, "}} srx_slice_t;");
        let _ = writeln!(
            out,
            "SRX_STATIC_ASSERT(sizeof(srx_slice_t) == 16u, \"srx_slice_t size mismatch\");"
        );
        let _ = writeln!(
            out,
            "SRX_STATIC_ASSERT(offsetof(srx_slice_t, offset) == 4u, \"srx_slice_t.offset offset mismatch\");"
        );
        let _ = writeln!(out, "#endif");
        let _ = writeln!(out);
    }

    for s in &spec.structs {
        let c_tag = format!("srx_bridge_{}", s.name);
        let c_typedef = format!("{c_tag}_t");
        let layout = s.layout();
        let _ = writeln!(out, "typedef struct {c_tag} {{");
        for f in &s.fields {
            let _ = writeln!(out, "    {} {};", f.ty.c_type(), f.name);
        }
        let _ = writeln!(out, "}} {c_typedef};");
        let _ = writeln!(
            out,
            "SRX_STATIC_ASSERT(sizeof({c_typedef}) == {}u, \"{c_typedef} size mismatch\");",
            layout.size
        );
        for (fname, offset) in &layout.offsets {
            let _ = writeln!(
                out,
                "SRX_STATIC_ASSERT(offsetof({c_typedef}, {fname}) == {offset}u, \"{c_typedef}.{fname} offset mismatch\");"
            );
        }
        let _ = writeln!(out);
    }

    for op in &spec.ops {
        let params = if op.params.is_empty() {
            "void".to_owned()
        } else {
            op.params
                .iter()
                .map(|p| format!("{} {}", p.c_ty, p.name))
                .collect::<Vec<_>>()
                .join(", ")
        };
        let _ = writeln!(out, "{} {}({params});", op.ret_c, op.name);
    }

    let _ = writeln!(out);
    let _ = writeln!(out, "#ifdef __cplusplus");
    let _ = writeln!(out, "}}");
    let _ = writeln!(out, "#endif");
    let _ = writeln!(out);
    let _ = writeln!(out, "#endif /* {guard} */");
    out
}

fn emit_rust_host_stub(spec: &BridgeSeamSpec) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "//! Generated `FoundationBridge` host stub for `{}` ({}).",
        spec.seam_name,
        spec.kind.crate_label()
    );
    let _ = writeln!(
        out,
        "//! Rollback switch: `{}=rust|sn`.",
        spec.kind.env_key()
    );
    let _ = writeln!(out);
    let _ = writeln!(out, "pub const SRX_ABI_VERSION: u32 = {SRX_ABI_VERSION};");
    let _ = writeln!(
        out,
        "pub const BACKEND_ENV_KEY: &str = \"{}\";",
        spec.kind.env_key()
    );
    let _ = writeln!(out);

    for s in &spec.structs {
        let layout = s.layout();
        let _ = writeln!(out, "#[repr(C)]");
        let _ = writeln!(out, "#[derive(Clone, Copy, Debug, PartialEq, Eq)]");
        let _ = writeln!(out, "pub struct {} {{", s.name);
        for f in &s.fields {
            let _ = writeln!(out, "    pub {}: {},", f.name, f.ty.rust_type());
        }
        let _ = writeln!(out, "}}");
        let _ = writeln!(out);
        let _ = writeln!(out, "const _: () = {{");
        let _ = writeln!(
            out,
            "    assert!(core::mem::size_of::<{}>() == {});",
            s.name, layout.size
        );
        for (fname, offset) in &layout.offsets {
            let _ = writeln!(
                out,
                "    assert!(core::mem::offset_of!({}, {fname}) == {offset});",
                s.name
            );
        }
        let _ = writeln!(out, "}};");
        let _ = writeln!(out);
    }

    let _ = writeln!(
        out,
        "pub fn dispatch_boundary<T, F>(caller_abi: u32, f: F) -> Result<T, u32>"
    );
    let _ = writeln!(out, "where");
    let _ = writeln!(
        out,
        "    F: FnOnce() -> Result<T, u32> + std::panic::UnwindSafe,"
    );
    let _ = writeln!(out, "{{");
    let _ = writeln!(out, "    if caller_abi != SRX_ABI_VERSION {{");
    let _ = writeln!(out, "        return Err(1);");
    let _ = writeln!(out, "    }}");
    let _ = writeln!(out, "    match std::panic::catch_unwind(f) {{");
    let _ = writeln!(out, "        Ok(res) => res,");
    let _ = writeln!(out, "        Err(_) => Err(0xFFFF_0001),");
    let _ = writeln!(out, "    }}");
    let _ = writeln!(out, "}}");

    let host_trait = format!("{}Host", to_pascal_case(spec.seam_name));
    let _ = writeln!(out);
    let _ = writeln!(out, "pub trait {host_trait} {{");
    for op in &spec.ops {
        let mut sig_params = vec!["&mut self".to_owned()];
        for p in &op.params {
            sig_params.push(format!("{}: {}", p.name, p.rust_ty));
        }
        let _ = writeln!(
            out,
            "    fn {}({}) -> Result<{}, u32>;",
            op.name,
            sig_params.join(", "),
            op.ret_rust
        );
    }
    let _ = writeln!(out, "}}");

    for op in &spec.ops {
        let mut fn_params = vec!["caller_abi: u32".to_owned(), "host: &mut H".to_owned()];
        let mut arg_names = Vec::with_capacity(op.params.len());
        for p in &op.params {
            fn_params.push(format!("{}: {}", p.name, p.rust_ty));
            arg_names.push(p.name);
        }
        let _ = writeln!(out);
        let _ = writeln!(
            out,
            "pub fn dispatch_{}<H: {host_trait}>({}) -> Result<{}, u32> {{",
            op.name,
            fn_params.join(", "),
            op.ret_rust
        );
        let _ = writeln!(
            out,
            "    dispatch_boundary(caller_abi, std::panic::AssertUnwindSafe(|| host.{}({})))",
            op.name,
            arg_names.join(", ")
        );
        let _ = writeln!(out, "}}");
    }
    out
}

/// Writes `<seam>.sn`, `abi/<seam>.h`, and `<seam>_host.rs` under `out_dir`.
pub fn write_emitted_seam(emitted: &EmittedSeam, out_dir: &Path) -> Result<(), String> {
    validate_seam_filename(&emitted.seam_name)?;
    ensure_safe_dir_nofollow(out_dir)?;
    let abi_dir = out_dir.join("abi");
    ensure_safe_dir_nofollow(&abi_dir)?;
    let sn_path = out_dir.join(format!("{}.sn", emitted.seam_name));
    let h_path = abi_dir.join(format!("{}.h", emitted.seam_name));
    let rs_path = out_dir.join(format!("{}_host.rs", emitted.seam_name));
    write_atomic_nofollow(&sn_path, emitted.sn_source.as_bytes())?;
    write_atomic_nofollow(&h_path, emitted.c11_header.as_bytes())?;
    write_atomic_nofollow(&rs_path, emitted.rust_host_stub.as_bytes())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn unique_temp_dir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!(
            "sn-bridge-codegen-{tag}-{}-{nanos}-{seq}",
            std::process::id()
        ))
    }

    #[test]
    fn write_emitted_seam_rejects_traversal_seam_name() {
        let dir = unique_temp_dir("traversal");
        let bad = EmittedSeam {
            seam_name: "../evil".to_owned(),
            sn_source: String::new(),
            c11_header: String::new(),
            rust_host_stub: String::new(),
        };
        assert!(write_emitted_seam(&bad, &dir).is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn write_emitted_seam_rejects_symlink_abi_dir() -> Result<(), String> {
        use std::os::unix::fs::symlink;

        let dir = unique_temp_dir("symlink");
        let outside = dir.join("outside");
        let out = dir.join("out");
        fs::create_dir_all(&outside).map_err(|e| e.to_string())?;
        fs::create_dir_all(&out).map_err(|e| e.to_string())?;
        symlink(&outside, out.join("abi")).map_err(|e| e.to_string())?;
        let seam = EmittedSeam {
            seam_name: "demo_seam".to_owned(),
            sn_source: "// sn\n".to_owned(),
            c11_header: "// h\n".to_owned(),
            rust_host_stub: "// rs\n".to_owned(),
        };
        assert!(write_emitted_seam(&seam, &out).is_err());
        assert!(!outside.join("demo_seam.h").exists());
        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn write_emitted_seam_rejects_symlink_out_dir() -> Result<(), String> {
        use std::os::unix::fs::symlink;

        let dir = unique_temp_dir("symlink-out");
        let outside = dir.join("outside");
        let link = dir.join("out_link");
        fs::create_dir_all(&outside).map_err(|e| e.to_string())?;
        symlink(&outside, &link).map_err(|e| e.to_string())?;
        let seam = EmittedSeam {
            seam_name: "demo_seam".to_owned(),
            sn_source: "// sn\n".to_owned(),
            c11_header: "// h\n".to_owned(),
            rust_host_stub: "// rs\n".to_owned(),
        };
        assert!(write_emitted_seam(&seam, &link).is_err());
        assert!(!outside.join("demo_seam.sn").exists());
        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn emit_c11_header_defines_srx_slice_t_when_arena_slice_present() -> Result<(), Vec<String>> {
        let spec = schema::BridgeSeamSpec {
            kind: schema::BridgeCrate::Ropey,
            seam_name: "slice_demo",
            handle_type: "SliceHandle",
            prohibited_note: "none",
            structs: vec![schema::PodStructSpec {
                name: "ChunkDesc",
                fields: vec![schema::PodField {
                    name: "slice",
                    ty: schema::PodTy::ArenaSlice,
                }],
            }],
            ops: vec![schema::BridgeOpSpec {
                name: "slice_submit_batch",
                params: vec![schema::BridgeParam {
                    name: "desc",
                    sn_ty: "ChunkDesc",
                    c_ty: "srx_bridge_ChunkDesc_t",
                    rust_ty: "ChunkDesc",
                }],
                ret_sn: "U32",
                ret_c: "uint32_t",
                ret_rust: "u32",
                effects: vec!["Alloc"],
                is_batched: true,
            }],
        };
        let emitted = emit_seam(&spec)?;
        assert!(emitted.c11_header.contains("typedef struct srx_slice {"));
        assert!(
            emitted
                .c11_header
                .contains("SRX_STATIC_ASSERT(sizeof(srx_slice_t) == 16u,")
        );
        Ok(())
    }

    #[test]
    fn write_emitted_seam_rejects_windows_reserved_seam_names() {
        let dir = unique_temp_dir("win-reserved");
        for reserved in ["nul", "CON", "aux", "prn", "com1", "LPT9"] {
            let seam = EmittedSeam {
                seam_name: reserved.to_owned(),
                sn_source: "// sn\n".to_owned(),
                c11_header: "// h\n".to_owned(),
                rust_host_stub: "// rs\n".to_owned(),
            };
            assert!(
                write_emitted_seam(&seam, &dir).is_err(),
                "reserved seam name '{reserved}' should be rejected"
            );
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn write_emitted_seam_rejects_nested_symlink_ancestor_out_dir() -> Result<(), String> {
        use std::os::unix::fs::symlink;

        let dir = unique_temp_dir("symlink-ancestor");
        let outside = dir.join("outside");
        let link = dir.join("out_link");
        fs::create_dir_all(&outside).map_err(|e| e.to_string())?;
        symlink(&outside, &link).map_err(|e| e.to_string())?;
        let nested_out = link.join("nested").join("deep");
        let seam = EmittedSeam {
            seam_name: "demo_seam".to_owned(),
            sn_source: "// sn\n".to_owned(),
            c11_header: "// h\n".to_owned(),
            rust_host_stub: "// rs\n".to_owned(),
        };
        assert!(write_emitted_seam(&seam, &nested_out).is_err());
        assert!(!outside.join("nested").exists());
        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn write_emitted_seam_rejects_existing_dir_under_symlink_ancestor() -> Result<(), String> {
        use std::os::unix::fs::symlink;

        let dir = unique_temp_dir("existing-symlink-ancestor");
        let outside = dir.join("outside");
        let existing_sub = outside.join("existing_sub");
        let link = dir.join("out_link");
        fs::create_dir_all(&existing_sub).map_err(|e| e.to_string())?;
        symlink(&outside, &link).map_err(|e| e.to_string())?;
        let seam = EmittedSeam {
            seam_name: "demo_seam".to_owned(),
            sn_source: "// sn\n".to_owned(),
            c11_header: "// h\n".to_owned(),
            rust_host_stub: "// rs\n".to_owned(),
        };
        assert!(write_emitted_seam(&seam, &link.join("existing_sub")).is_err());
        assert!(!existing_sub.join("demo_seam.sn").exists());
        assert!(write_emitted_seam(&seam, &link.join("existing_sub").join("deep")).is_err());
        assert!(!existing_sub.join("deep").exists());
        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn emit_c11_header_defines_srx_slice_t_when_used_only_in_op_signature()
    -> Result<(), Vec<String>> {
        let spec = schema::BridgeSeamSpec {
            kind: schema::BridgeCrate::Ropey,
            seam_name: "slice_op_only",
            handle_type: "SliceHandle",
            prohibited_note: "none",
            structs: vec![schema::PodStructSpec {
                name: "SliceMeta",
                fields: vec![schema::PodField {
                    name: "flags",
                    ty: schema::PodTy::U32,
                }],
            }],
            ops: vec![schema::BridgeOpSpec {
                name: "slice_submit_span",
                params: vec![schema::BridgeParam {
                    name: "span",
                    sn_ty: "Bytes",
                    c_ty: "srx_slice_t",
                    rust_ty: "sn_base::ArenaSlice",
                }],
                ret_sn: "U32",
                ret_c: "uint32_t",
                ret_rust: "u32",
                effects: vec!["Alloc"],
                is_batched: true,
            }],
        };
        let emitted = emit_seam(&spec)?;
        assert!(emitted.c11_header.contains("typedef struct srx_slice {"));
        Ok(())
    }

    #[test]
    fn validate_seam_filename_caps_length_and_scrubs_error_output() -> Result<(), String> {
        let exact = "a".repeat(MAX_SEAM_NAME_BYTES);
        let over = "a".repeat(MAX_SEAM_NAME_BYTES + 1);
        assert!(validate_seam_filename(&exact).is_ok());
        assert!(validate_seam_filename(&over).is_err());

        let err = validate_seam_filename("bad/\x1b[31mghp_secret123")
            .err()
            .ok_or_else(|| "expected unsafe seam_name error".to_owned())?;
        assert!(!err.contains("secret123"));
        assert!(!err.contains('\x1b'));
        assert!(err.contains(crate::pqc_mtu::TELEMETRY_REDACTED_TAG));

        let boundary = format!(
            "{}Bearer tok_boundary_secret",
            "a".repeat(MAX_SEAM_NAME_BYTES - 3)
        );
        let boundary_err = validate_seam_filename(&boundary)
            .err()
            .ok_or_else(|| "expected boundary seam_name error".to_owned())?;
        assert!(!boundary_err.contains("tok_boundary_secret"));
        assert!(!boundary_err.contains("'Bea"));
        assert!(
            boundary_err.len() < 220,
            "unbounded: {}",
            boundary_err.len()
        );

        let line_err = validate_seam_filename("bad/\nBearer tok_line_secret")
            .err()
            .ok_or_else(|| "expected newline seam_name error".to_owned())?;
        assert!(!line_err.contains('\n'));
        assert!(!line_err.contains("tok_line_secret"));
        assert!(line_err.contains(crate::pqc_mtu::TELEMETRY_REDACTED_TAG));
        Ok(())
    }
}
