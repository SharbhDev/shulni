//! `sn.toml` package manifest parser, deterministic multi-file module loader,
//! visibility checker, hygienic module merger, and `SHA-256` `sn.lock` lockfile.

use crate::frontend::{self, Diagnostic, Expr, FixKind, ItemAttrs, Module, Span, Stmt, Ty};
use crate::ir::{self, ModuleIr};
use crate::sha256::sha256_hex;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs::{self, OpenOptions};
use std::io::Read as _;
use std::path::{Path, PathBuf};

const MAX_MANIFEST_BYTES: u64 = 1024 * 1024;
const MAX_MODULE_SOURCE_BYTES: u64 = 16 * 1024 * 1024;
const MAX_LOCKFILE_BYTES: u64 = 4 * 1024 * 1024;

#[cfg(unix)]
const fn unix_o_nofollow() -> i32 {
    #[cfg(any(
        target_os = "macos",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "ios"
    ))]
    {
        0x0100
    }
    #[cfg(all(target_os = "linux", any(target_arch = "aarch64", target_arch = "arm")))]
    {
        0x1_0000
    }
    #[cfg(all(
        target_os = "linux",
        not(any(target_arch = "aarch64", target_arch = "arm"))
    ))]
    {
        0x2_0000
    }
    #[cfg(not(any(
        target_os = "macos",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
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
        target_os = "ios"
    ))]
    {
        0x0004
    }
    #[cfg(target_os = "linux")]
    {
        0x0800
    }
    #[cfg(not(any(
        target_os = "macos",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "ios",
        target_os = "linux"
    )))]
    {
        0
    }
}

fn read_regular_capped(path: &Path, max_bytes: u64) -> Result<Vec<u8>, String> {
    let meta = fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    if meta.file_type().is_symlink() || !meta.file_type().is_file() {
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
        opts.custom_flags(unix_o_nofollow() | unix_o_nonblock());
    }
    let file = opts.open(path).map_err(|e| e.to_string())?;
    let fmeta = file.metadata().map_err(|e| e.to_string())?;
    if !fmeta.file_type().is_file() {
        return Err(format!("path '{}' is not a regular file", path.display()));
    }
    if fmeta.len() > max_bytes {
        return Err(format!(
            "file '{}' exceeds {max_bytes} byte limit",
            path.display()
        ));
    }
    let mut buf = Vec::new();
    file.take(max_bytes.saturating_add(1))
        .read_to_end(&mut buf)
        .map_err(|e| e.to_string())?;
    if buf.len() as u64 > max_bytes {
        return Err(format!(
            "file '{}' exceeds {max_bytes} byte limit",
            path.display()
        ));
    }
    Ok(buf)
}

fn read_regular_utf8_capped(path: &Path, max_bytes: u64) -> Result<String, String> {
    let bytes = read_regular_capped(path, max_bytes)?;
    String::from_utf8(bytes).map_err(|e| format!("invalid UTF-8: {e}"))
}

/// Dependency entry inside `[dependencies]` of `sn.toml`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DepSpec {
    pub name: String,
    pub path: String,
}

/// Parsed `sn.toml` package manifest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackageManifest {
    pub name: String,
    pub version: String,
    pub entry: String,
    pub dependencies: BTreeMap<String, DepSpec>,
}

/// Loaded `.sn` module with source hash and resolved dependency edges.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoadedModule {
    pub module_path: String,
    pub file_path: PathBuf,
    pub rel_path: String,
    pub source_hash: String,
    pub ast: Module,
    pub raw_source: String,
    pub imports: Vec<String>,
}

/// One deterministic module record inside `sn.lock`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LockEntry {
    pub module_path: String,
    pub rel_path: String,
    pub sha256: String,
    pub imports: Vec<String>,
}

/// Deterministic `SHA-256` lockfile (`sn.lock`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackageLock {
    pub schema_version: u32,
    pub package_name: String,
    pub package_version: String,
    pub manifest_sha256: String,
    pub modules: Vec<LockEntry>,
}

/// Fully resolved, visibility-checked, and hygienically merged package.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoadedPackage {
    pub manifest: PackageManifest,
    pub root_dir: PathBuf,
    pub modules: Vec<LoadedModule>,
    pub module_order: Vec<String>,
    pub merged_module: Module,
    pub merged_source: String,
    pub lock: PackageLock,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ItemKind {
    Struct,
    Enum,
    Interface,
    Const,
    Fn,
}

#[derive(Clone, Debug)]
struct ExportEntry {
    is_pub: bool,
    kind: ItemKind,
    mangled: String,
    variants: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Default)]
struct ModuleExports {
    items: BTreeMap<String, ExportEntry>,
}

#[derive(Clone, Debug)]
struct PackageInfo {
    manifest: PackageManifest,
    root_dir: PathBuf,
    is_root: bool,
}

fn pkg_diag(code: &str, file: &str, span: Span, msg: String, fix_kind: FixKind) -> Diagnostic {
    Diagnostic {
        code: code.to_owned(),
        file: file.to_owned(),
        span,
        fn_name: String::new(),
        message: msg,
        fix_kind,
        delta: String::new(),
    }
}

fn strip_toml_comment(line: &str) -> &str {
    let mut in_quote = false;
    let mut escaped = false;
    for (idx, ch) in line.char_indices() {
        if in_quote {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_quote = false;
            }
        } else if ch == '"' {
            in_quote = true;
        } else if ch == '#' {
            return &line[..idx];
        }
    }
    line
}

fn unquote_toml_str(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if let Some(inner) = trimmed.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
        let mut out = String::with_capacity(inner.len());
        let mut chars = inner.chars();
        while let Some(c) = chars.next() {
            if c == '\\' {
                match chars.next() {
                    Some('n') => out.push('\n'),
                    Some('r') => out.push('\r'),
                    Some('t') => out.push('\t'),
                    Some('\\') => out.push('\\'),
                    Some('"') => out.push('"'),
                    Some(other) => return Err(format!("Unsupported escape '\\{other}' in TOML.")),
                    None => return Err("Trailing backslash in TOML string.".to_owned()),
                }
            } else {
                out.push(c);
            }
        }
        Ok(out)
    } else {
        Err(format!("Expected quoted string value, found '{trimmed}'."))
    }
}

fn is_valid_pkg_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn is_safe_rel_path(raw: &str) -> bool {
    if raw.is_empty() || raw.starts_with('/') || raw.starts_with('\\') {
        return false;
    }
    for comp in raw.split(['/', '\\']) {
        if comp == ".." {
            return false;
        }
    }
    true
}

/// Parses a `sn.toml` package manifest.
pub fn parse_manifest(src: &str) -> Result<PackageManifest, String> {
    let mut section = String::new();
    let mut name: Option<String> = None;
    let mut version: Option<String> = None;
    let mut entry: Option<String> = None;
    let mut dependencies = BTreeMap::new();

    for (line_idx, raw_line) in src.lines().enumerate() {
        let line_no = line_idx + 1;
        let line = strip_toml_comment(raw_line).trim();
        if line.is_empty() {
            continue;
        }
        if let Some(sec) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            let sec_name = sec.trim();
            if sec_name != "package" && sec_name != "dependencies" {
                return Err(format!("Unknown section '[{sec_name}]' at line {line_no}."));
            }
            section = sec_name.to_owned();
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            return Err(format!("Expected 'key = value' at line {line_no}."));
        };
        let key = k.trim();
        let val = v.trim();
        match section.as_str() {
            "package" => match key {
                "name" => name = Some(unquote_toml_str(val)?),
                "version" => version = Some(unquote_toml_str(val)?),
                "entry" => entry = Some(unquote_toml_str(val)?),
                other => {
                    return Err(format!(
                        "Unknown [package] key '{other}' at line {line_no}."
                    ));
                }
            },
            "dependencies" => {
                if !is_valid_pkg_name(key) {
                    return Err(format!(
                        "Invalid dependency name '{key}' at line {line_no}."
                    ));
                }
                let dep_path =
                    if let Some(inner) = val.strip_prefix('{').and_then(|s| s.strip_suffix('}')) {
                        let Some((ik, iv)) = inner.trim().split_once('=') else {
                            return Err(format!(
                                "Invalid inline table for dependency '{key}' at line {line_no}."
                            ));
                        };
                        if ik.trim() != "path" {
                            return Err(format!(
                                "Unsupported dependency key '{}' for '{key}' at line {line_no}.",
                                ik.trim()
                            ));
                        }
                        unquote_toml_str(iv)?
                    } else {
                        unquote_toml_str(val)?
                    };
                if dep_path.is_empty() {
                    return Err(format!(
                        "Empty path for dependency '{key}' at line {line_no}."
                    ));
                }
                dependencies.insert(
                    key.to_owned(),
                    DepSpec {
                        name: key.to_owned(),
                        path: dep_path,
                    },
                );
            }
            _ => {
                return Err(format!(
                    "Key '{key}' appears outside [package] or [dependencies] at line {line_no}."
                ));
            }
        }
    }

    let pkg_name = name.ok_or_else(|| "Manifest missing [package].name.".to_owned())?;
    if !is_valid_pkg_name(&pkg_name) {
        return Err(format!("Invalid package name '{pkg_name}'."));
    }
    let pkg_version = version.ok_or_else(|| "Manifest missing [package].version.".to_owned())?;
    if pkg_version.is_empty() {
        return Err("Manifest [package].version cannot be empty.".to_owned());
    }
    let pkg_entry = entry.unwrap_or_else(|| "src/lib.sn".to_owned());
    if !is_safe_rel_path(&pkg_entry) {
        return Err(format!("Unsafe manifest entry path '{pkg_entry}'."));
    }

    Ok(PackageManifest {
        name: pkg_name,
        version: pkg_version,
        entry: pkg_entry,
        dependencies,
    })
}

fn normalize_rel_path(path: &Path, base: &Path) -> String {
    let rel = path.strip_prefix(base).unwrap_or(path);
    rel.to_string_lossy().replace('\\', "/")
}

fn mangle_segment(s: &str) -> String {
    s.replace('-', "_").replace("::", "__")
}

fn module_mangle_prefix(mod_path: &str, root_pkg_name: &str) -> String {
    if mod_path == root_pkg_name {
        String::new()
    } else {
        format!("{}__", mangle_segment(mod_path))
    }
}

fn resolve_module_file_in_pkg(pkg: &PackageInfo, segs: &[String]) -> Option<PathBuf> {
    if segs.is_empty() {
        let entry = pkg.root_dir.join(&pkg.manifest.entry);
        return entry.is_file().then_some(entry);
    }
    let mut base = pkg.root_dir.join("src");
    for seg in segs {
        base.push(seg);
    }
    let file_cand = base.with_extension("sn");
    if file_cand.is_file() {
        return Some(file_cand);
    }
    let mod_cand = base.join("mod.sn");
    if mod_cand.is_file() {
        return Some(mod_cand);
    }
    None
}

struct DepotLoadCtx<'a> {
    depot_dir: &'a Path,
    index: crate::depot::DepotIndex,
    require_mcu_ready: bool,
}

#[allow(clippy::result_large_err)]
fn load_dep_package(
    parent_pkg: &PackageInfo,
    dep_name: &str,
    packages: &mut BTreeMap<String, PackageInfo>,
    depot: Option<&DepotLoadCtx<'_>>,
    span: Span,
    caller_file: &str,
) -> Result<String, Diagnostic> {
    let Some(dep_spec) = parent_pkg.manifest.dependencies.get(dep_name) else {
        return Err(pkg_diag(
            "MOD_NOT_FOUND",
            caller_file,
            span,
            format!("Dependency '{dep_name}' is not declared in sn.toml."),
            FixKind::Mechanical,
        ));
    };
    if packages.contains_key(dep_name) {
        return Ok(dep_name.to_owned());
    }
    let dep_root = if let Some(ctx) = depot {
        let Some(entry) = ctx.index.packages.get(dep_name) else {
            return Err(pkg_diag(
                "DEPOT_MISSING_DEP",
                caller_file,
                span,
                format!("Dependency '{dep_name}' is absent from sn.depot.yaml."),
                FixKind::Mechanical,
            ));
        };
        if ctx.require_mcu_ready && !entry.mcu_ready {
            return Err(pkg_diag(
                "DEPOT_NOT_MCU_READY",
                caller_file,
                span,
                format!(
                    "Depot package '{}@{}' is not marked mcu_ready for RP2350.",
                    entry.name, entry.version
                ),
                FixKind::Mechanical,
            ));
        }
        ctx.depot_dir.join(&entry.dir_name)
    } else {
        parent_pkg.root_dir.join(&dep_spec.path)
    };
    let dep_manifest_path = dep_root.join("sn.toml");
    let raw = read_regular_utf8_capped(&dep_manifest_path, MAX_MANIFEST_BYTES).map_err(|e| {
        pkg_diag(
            "MOD_NOT_FOUND",
            caller_file,
            span,
            format!(
                "Failed reading dependency manifest '{}': {e}",
                dep_manifest_path.display()
            ),
            FixKind::Mechanical,
        )
    })?;
    let manifest = parse_manifest(&raw).map_err(|e| {
        pkg_diag(
            "MOD_MANIFEST",
            &dep_manifest_path.display().to_string(),
            Span::single(1, 1),
            e,
            FixKind::Mechanical,
        )
    })?;
    if let Some(ctx) = depot
        && let Some(entry) = ctx.index.packages.get(dep_name)
    {
        if manifest.name != entry.name || manifest.version != entry.version {
            return Err(pkg_diag(
                "DEPOT_MISMATCH",
                &dep_manifest_path.display().to_string(),
                Span::single(1, 1),
                format!(
                    "Depot manifest mismatch: expected {}@{}, found {}@{}.",
                    entry.name, entry.version, manifest.name, manifest.version
                ),
                FixKind::Mechanical,
            ));
        }
        if let Err(msg) =
            crate::depot::verify_materialized_depot_package(ctx.depot_dir, entry, &manifest.entry)
        {
            return Err(pkg_diag(
                "DEPOT_TAMPER",
                &dep_manifest_path.display().to_string(),
                Span::single(1, 1),
                msg,
                FixKind::Mechanical,
            ));
        }
    }
    let canonical_root = fs::canonicalize(&dep_root).unwrap_or(dep_root);
    packages.insert(
        dep_name.to_owned(),
        PackageInfo {
            manifest,
            root_dir: canonical_root,
            is_root: false,
        },
    );
    Ok(dep_name.to_owned())
}

fn collect_qualified_paths_in_ty(ty: &Ty, out: &mut Vec<(Vec<String>, Span)>, span: Span) {
    match ty {
        Ty::Named(n) if n.contains("::") => {
            out.push((n.split("::").map(str::to_owned).collect(), span));
        }
        Ty::Generic(n, args) => {
            if n.contains("::") {
                out.push((n.split("::").map(str::to_owned).collect(), span));
            }
            for a in args {
                collect_qualified_paths_in_ty(a, out, span);
            }
        }
        Ty::Array(inner, _) | Ty::ArrayParam(inner, _) | Ty::Ref { inner, .. } => {
            collect_qualified_paths_in_ty(inner, out, span)
        }
        Ty::ConstInt(_) => {}
        _ => {}
    }
}

fn collect_qualified_paths_in_expr(expr: &Expr, out: &mut Vec<(Vec<String>, Span)>) {
    match expr {
        Expr::Int(_, _) | Expr::Bool(_, _) | Expr::Str(_, _) => {}
        Expr::Ident(n, s) if n.contains("::") => {
            out.push((n.split("::").map(str::to_owned).collect(), *s));
        }
        Expr::Ident(_, _) => {}
        Expr::Call {
            callee,
            type_args,
            args,
            span,
        } => {
            if callee.contains("::") {
                out.push((callee.split("::").map(str::to_owned).collect(), *span));
            }
            for ta in type_args {
                collect_qualified_paths_in_ty(ta, out, *span);
            }
            for a in args {
                collect_qualified_paths_in_expr(a, out);
            }
        }
        Expr::MethodCall { receiver, args, .. } => {
            collect_qualified_paths_in_expr(receiver, out);
            for a in args {
                collect_qualified_paths_in_expr(a, out);
            }
        }
        Expr::Field { target, .. } => collect_qualified_paths_in_expr(target, out),
        Expr::Index { target, index, .. } => {
            collect_qualified_paths_in_expr(target, out);
            collect_qualified_paths_in_expr(index, out);
        }
        Expr::ArrayLit(elems, _) => {
            for e in elems {
                collect_qualified_paths_in_expr(e, out);
            }
        }
        Expr::ArrayRepeat { value, .. } => collect_qualified_paths_in_expr(value, out),
        Expr::StructLit {
            name,
            type_args,
            fields,
            span,
        } => {
            if name.contains("::") {
                out.push((name.split("::").map(str::to_owned).collect(), *span));
            }
            for ta in type_args {
                collect_qualified_paths_in_ty(ta, out, *span);
            }
            for (_, v) in fields {
                collect_qualified_paths_in_expr(v, out);
            }
        }
        Expr::Bin { lhs, rhs, .. } => {
            collect_qualified_paths_in_expr(lhs, out);
            collect_qualified_paths_in_expr(rhs, out);
        }
        Expr::Unary { expr, .. } | Expr::Borrow { target: expr, .. } | Expr::Try(expr, _) => {
            collect_qualified_paths_in_expr(expr, out)
        }
        Expr::If {
            cond,
            then_body,
            else_body,
            ..
        } => {
            collect_qualified_paths_in_expr(cond, out);
            collect_qualified_paths_in_stmts(then_body, out);
            collect_qualified_paths_in_stmts(else_body, out);
        }
        Expr::Loop { body, .. } => collect_qualified_paths_in_stmts(body, out),
        Expr::Match {
            scrutinee,
            arms,
            span,
        } => {
            collect_qualified_paths_in_expr(scrutinee, out);
            for arm in arms {
                if arm.pat.contains("::") {
                    out.push((arm.pat.split("::").map(str::to_owned).collect(), *span));
                }
                collect_qualified_paths_in_expr(&arm.expr, out);
            }
        }
    }
}

fn collect_qualified_paths_in_stmts(stmts: &[Stmt], out: &mut Vec<(Vec<String>, Span)>) {
    for st in stmts {
        match st {
            Stmt::Let {
                ty, value, span, ..
            } => {
                if let Some(t) = ty {
                    collect_qualified_paths_in_ty(t, out, *span);
                }
                collect_qualified_paths_in_expr(value, out);
            }
            Stmt::Assign { value, .. } => collect_qualified_paths_in_expr(value, out),
            Stmt::IndexAssign { index, value, .. } => {
                collect_qualified_paths_in_expr(index, out);
                collect_qualified_paths_in_expr(value, out);
            }
            Stmt::While { cond, body, .. } => {
                collect_qualified_paths_in_expr(cond, out);
                collect_qualified_paths_in_stmts(body, out);
            }
            Stmt::ForRange {
                start, end, body, ..
            } => {
                collect_qualified_paths_in_expr(start, out);
                collect_qualified_paths_in_expr(end, out);
                collect_qualified_paths_in_stmts(body, out);
            }
            Stmt::Return { value, .. } => {
                if let Some(v) = value {
                    collect_qualified_paths_in_expr(v, out);
                }
            }
            Stmt::Break(_) | Stmt::Continue(_) => {}
            Stmt::Expr(e) => collect_qualified_paths_in_expr(e, out),
        }
    }
}

fn collect_module_refs(ast: &Module) -> Vec<(Vec<String>, Span)> {
    let mut out = Vec::new();
    for s in &ast.structs {
        for f in &s.fields {
            collect_qualified_paths_in_ty(&f.ty, &mut out, s.span);
        }
    }
    for en in &ast.enums {
        for v in &en.variants {
            if let Some(p) = &v.payload {
                collect_qualified_paths_in_ty(p, &mut out, en.span);
            }
        }
    }
    for iface in &ast.interfaces {
        for m in &iface.methods {
            for p in &m.params {
                collect_qualified_paths_in_ty(&p.ty, &mut out, m.span);
            }
            collect_qualified_paths_in_ty(&m.ret_ty, &mut out, m.span);
        }
    }
    for imp in &ast.impls {
        if imp.interface_name.contains("::") {
            out.push((
                imp.interface_name.split("::").map(str::to_owned).collect(),
                imp.span,
            ));
        }
        collect_qualified_paths_in_ty(&imp.target_ty, &mut out, imp.span);
        for m in &imp.methods {
            for p in &m.params {
                collect_qualified_paths_in_ty(&p.ty, &mut out, m.span);
            }
            collect_qualified_paths_in_ty(&m.ret_ty, &mut out, m.span);
            for c in &m.contracts {
                collect_qualified_paths_in_expr(&c.expr, &mut out);
                if let Some(ref fb) = c.fallback {
                    collect_qualified_paths_in_expr(fb, &mut out);
                }
            }
            collect_qualified_paths_in_stmts(&m.body, &mut out);
        }
    }
    for c in &ast.consts {
        collect_qualified_paths_in_ty(&c.ty, &mut out, c.span);
        collect_qualified_paths_in_expr(&c.value, &mut out);
    }
    for ex in &ast.externs {
        for p in &ex.params {
            collect_qualified_paths_in_ty(&p.ty, &mut out, ex.span);
        }
        collect_qualified_paths_in_ty(&ex.ret_ty, &mut out, ex.span);
    }
    for f in &ast.functions {
        for p in &f.params {
            collect_qualified_paths_in_ty(&p.ty, &mut out, f.span);
        }
        collect_qualified_paths_in_ty(&f.ret_ty, &mut out, f.span);
        for c in &f.contracts {
            collect_qualified_paths_in_expr(&c.expr, &mut out);
            if let Some(ref fb) = c.fallback {
                collect_qualified_paths_in_expr(fb, &mut out);
            }
        }
        collect_qualified_paths_in_stmts(&f.body, &mut out);
    }
    out
}

fn known_enum_names(ast: &Module) -> BTreeSet<String> {
    let mut set = BTreeSet::new();
    for en in &ast.enums {
        set.insert(en.name.clone());
    }
    for u in &ast.uses {
        if let Some(name) = u.alias.as_ref().or_else(|| u.path.last()) {
            set.insert(name.clone());
        }
    }
    set
}

type ResolvedTarget = (String, String, PathBuf, Vec<String>);

#[allow(clippy::result_large_err)]
fn resolve_target_module(
    segs: &[String],
    owner_pkg_key: &str,
    packages: &mut BTreeMap<String, PackageInfo>,
    depot: Option<&DepotLoadCtx<'_>>,
    span: Span,
    caller_file: &str,
) -> Result<Option<ResolvedTarget>, Diagnostic> {
    if segs.len() < 2 {
        return Ok(None);
    }
    let Some(owner_pkg) = packages.get(owner_pkg_key).cloned() else {
        return Ok(None);
    };
    let (target_pkg_key, rel_segs) = if owner_pkg.manifest.dependencies.contains_key(&segs[0]) {
        let dep_key = load_dep_package(&owner_pkg, &segs[0], packages, depot, span, caller_file)?;
        (dep_key, &segs[1..])
    } else {
        (owner_pkg_key.to_owned(), segs)
    };
    let Some(target_pkg) = packages.get(&target_pkg_key).cloned() else {
        return Ok(None);
    };

    let min_mod_len = if target_pkg.is_root { 1 } else { 0 };
    if rel_segs.len() > min_mod_len {
        for mod_len in (min_mod_len..rel_segs.len()).rev() {
            let mod_segs = &rel_segs[..mod_len];
            let item_segs = &rel_segs[mod_len..];
            if item_segs.is_empty() || item_segs.len() > 2 {
                continue;
            }
            if let Some(file_path) = resolve_module_file_in_pkg(&target_pkg, mod_segs) {
                let mod_path = if mod_segs.is_empty() {
                    target_pkg_key.clone()
                } else if target_pkg.is_root {
                    mod_segs.join("::")
                } else {
                    format!("{target_pkg_key}::{}", mod_segs.join("::"))
                };
                return Ok(Some((
                    target_pkg_key,
                    mod_path,
                    file_path,
                    item_segs.to_vec(),
                )));
            }
        }
    }

    Err(pkg_diag(
        "MOD_NOT_FOUND",
        caller_file,
        span,
        format!("Cannot resolve module for path '{}'.", segs.join("::")),
        FixKind::Mechanical,
    ))
}

fn format_module_rel_path(pkg: &PackageInfo, file_path: &Path) -> String {
    let rel = normalize_rel_path(file_path, &pkg.root_dir);
    if pkg.is_root {
        rel
    } else {
        format!("{}/{rel}", pkg.manifest.name)
    }
}

/// Loads `sn.toml`, discovers all reachable `.sn` modules, detects cycles, checks visibility,
/// merges modules hygienically, and builds the deterministic `SHA-256` `PackageLock`.
pub fn load_package(manifest_path: &Path) -> Result<LoadedPackage, Vec<Diagnostic>> {
    load_package_with_depot(manifest_path, None, false)
}

/// Loads a package while resolving every `[dependencies]` entry strictly from an air-gapped
/// offline depot (`sn.depot.yaml`) when `depot_dir` is `Some`.
pub fn load_package_with_depot(
    manifest_path: &Path,
    depot_dir: Option<&Path>,
    require_mcu_ready: bool,
) -> Result<LoadedPackage, Vec<Diagnostic>> {
    load_package_with_overlays(
        manifest_path,
        depot_dir,
        require_mcu_ready,
        &BTreeMap::new(),
    )
}

/// Loads a package using in-memory source `overlays` before falling back to disk reads.
///
/// Keys in `overlays` match canonicalized file paths first, then raw resolved file paths.
pub fn load_package_with_overlays(
    manifest_path: &Path,
    depot_dir: Option<&Path>,
    require_mcu_ready: bool,
    overlays: &BTreeMap<PathBuf, String>,
) -> Result<LoadedPackage, Vec<Diagnostic>> {
    let depot_ctx = match depot_dir {
        Some(dir) => {
            let index = crate::depot::load_depot_index(dir).map_err(|e| {
                vec![pkg_diag(
                    "DEPOT_INVALID",
                    &dir.join("sn.depot.yaml").display().to_string(),
                    Span::single(1, 1),
                    e,
                    FixKind::Mechanical,
                )]
            })?;
            Some(DepotLoadCtx {
                depot_dir: dir,
                index,
                require_mcu_ready,
            })
        }
        None => None,
    };
    let depot_ref = depot_ctx.as_ref();
    let manifest_file_str = manifest_path.display().to_string();
    let manifest_raw =
        read_regular_utf8_capped(manifest_path, MAX_MANIFEST_BYTES).map_err(|e| {
            vec![pkg_diag(
                "MOD_MANIFEST",
                &manifest_file_str,
                Span::single(1, 1),
                format!("Failed reading manifest '{}': {e}", manifest_path.display()),
                FixKind::Mechanical,
            )]
        })?;
    let manifest_sha256 = sha256_hex(manifest_raw.as_bytes());
    let manifest = parse_manifest(&manifest_raw).map_err(|e| {
        vec![pkg_diag(
            "MOD_MANIFEST",
            &manifest_file_str,
            Span::single(1, 1),
            e,
            FixKind::Mechanical,
        )]
    })?;

    let raw_root_dir = manifest_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let root_dir = fs::canonicalize(raw_root_dir).unwrap_or_else(|_| raw_root_dir.to_path_buf());
    let root_pkg_name = manifest.name.clone();
    let entry_path = root_dir.join(&manifest.entry);

    let mut packages = BTreeMap::new();
    packages.insert(
        root_pkg_name.clone(),
        PackageInfo {
            manifest: manifest.clone(),
            root_dir: root_dir.clone(),
            is_root: true,
        },
    );

    let mut loaded_map: BTreeMap<String, LoadedModule> = BTreeMap::new();
    let mut mod_pkg_key: BTreeMap<String, String> = BTreeMap::new();
    let mut queue: Vec<(String, String, PathBuf)> =
        vec![(root_pkg_name.clone(), root_pkg_name.clone(), entry_path)];
    let mut errs = Vec::new();

    while let Some((owner_pkg_key, mod_path, file_path)) = queue.pop() {
        if loaded_map.contains_key(&mod_path) {
            continue;
        }
        let file_str = file_path.display().to_string();
        let canonical_file = fs::canonicalize(&file_path).ok();
        let overlay_source = canonical_file
            .as_ref()
            .and_then(|p| overlays.get(p))
            .or_else(|| overlays.get(&file_path));
        let raw_source = match overlay_source {
            Some(s) => s.clone(),
            None => match read_regular_utf8_capped(&file_path, MAX_MODULE_SOURCE_BYTES) {
                Ok(s) => s,
                Err(e) => {
                    errs.push(pkg_diag(
                        "MOD_NOT_FOUND",
                        &file_str,
                        Span::single(1, 1),
                        format!("Failed reading module '{}': {e}", file_path.display()),
                        FixKind::Mechanical,
                    ));
                    continue;
                }
            },
        };
        let source_hash = sha256_hex(raw_source.as_bytes());
        let ast = match frontend::parse_module(&file_str, &raw_source) {
            Ok(m) => m,
            Err(parse_errs) => {
                errs.extend(parse_errs);
                continue;
            }
        };

        let mut imports_set = BTreeSet::new();
        let local_or_imported = known_enum_names(&ast);
        for u in &ast.uses {
            match resolve_target_module(
                &u.path,
                &owner_pkg_key,
                &mut packages,
                depot_ref,
                u.span,
                &file_str,
            ) {
                Ok(Some((dep_pkg_key, target_mod, target_file, _))) => {
                    if target_mod != mod_path {
                        imports_set.insert(target_mod.clone());
                    }
                    if !loaded_map.contains_key(&target_mod) {
                        queue.push((dep_pkg_key, target_mod, target_file));
                    }
                }
                Ok(None) => {}
                Err(d) => errs.push(d),
            }
        }
        for (segs, span) in collect_module_refs(&ast) {
            if segs.len() == 2 && segs[0] == "Handle" && segs[1] == "new" {
                continue;
            }
            if segs.len() == 2 && local_or_imported.contains(&segs[0]) {
                continue;
            }
            match resolve_target_module(
                &segs,
                &owner_pkg_key,
                &mut packages,
                depot_ref,
                span,
                &file_str,
            ) {
                Ok(Some((dep_pkg_key, target_mod, target_file, _))) => {
                    if target_mod != mod_path {
                        imports_set.insert(target_mod.clone());
                    }
                    if !loaded_map.contains_key(&target_mod) {
                        queue.push((dep_pkg_key, target_mod, target_file));
                    }
                }
                Ok(None) => {}
                Err(d) => errs.push(d),
            }
        }

        let rel_path = packages
            .get(&owner_pkg_key)
            .map(|p| format_module_rel_path(p, &file_path))
            .unwrap_or_else(|| normalize_rel_path(&file_path, &root_dir));
        let imports: Vec<String> = imports_set.into_iter().collect();
        mod_pkg_key.insert(mod_path.clone(), owner_pkg_key);
        loaded_map.insert(
            mod_path.clone(),
            LoadedModule {
                module_path: mod_path,
                file_path,
                rel_path,
                source_hash,
                ast,
                raw_source,
                imports,
            },
        );
    }

    if !errs.is_empty() {
        return Err(errs);
    }

    // Cycle detection and deterministic topological ordering (dependencies before importers).
    let module_order = topo_sort_modules(&loaded_map, &root_pkg_name, &mut errs);
    if !errs.is_empty() {
        return Err(errs);
    }

    // Build per-module exports and hygienically rewrite ASTs in topological order.
    let mut exports_map: BTreeMap<String, ModuleExports> = BTreeMap::new();
    let mut merged = Module {
        file: format!("{}.sn", manifest.name),
        ..Module::default()
    };
    let mut seen_externs: BTreeMap<String, ItemAttrs> = BTreeMap::new();

    for mod_path in &module_order {
        let Some(lm) = loaded_map.get(mod_path) else {
            continue;
        };
        let Some(owner_pkg_key) = mod_pkg_key.get(mod_path) else {
            continue;
        };
        let prefix = module_mangle_prefix(mod_path, &root_pkg_name);
        let mut exports = ModuleExports::default();
        let mut rewriter = AstRewriter {
            type_map: BTreeMap::new(),
            value_map: BTreeMap::new(),
            call_map: BTreeMap::new(),
            variant_map: BTreeMap::new(),
            local_scopes: vec![BTreeSet::new()],
        };

        // 1. Register this module's own items.
        for s in &lm.ast.structs {
            let mangled = format!("{prefix}{}", s.name);
            rewriter.type_map.insert(s.name.clone(), mangled.clone());
            exports.items.insert(
                s.name.clone(),
                ExportEntry {
                    is_pub: s.is_pub,
                    kind: ItemKind::Struct,
                    mangled,
                    variants: BTreeMap::new(),
                },
            );
        }
        for en in &lm.ast.enums {
            let mangled = format!("{prefix}{}", en.name);
            let mut variants = BTreeMap::new();
            for v in &en.variants {
                let vm = format!("{prefix}{}", v.name);
                variants.insert(v.name.clone(), vm.clone());
                rewriter.variant_map.insert(v.name.clone(), vm.clone());
                rewriter
                    .variant_map
                    .insert(format!("{}::{}", en.name, v.name), vm);
            }
            rewriter.type_map.insert(en.name.clone(), mangled.clone());
            exports.items.insert(
                en.name.clone(),
                ExportEntry {
                    is_pub: en.is_pub,
                    kind: ItemKind::Enum,
                    mangled,
                    variants,
                },
            );
        }
        for iface in &lm.ast.interfaces {
            let mangled = format!("{prefix}{}", iface.name);
            rewriter
                .type_map
                .insert(iface.name.clone(), mangled.clone());
            exports.items.insert(
                iface.name.clone(),
                ExportEntry {
                    is_pub: iface.is_pub,
                    kind: ItemKind::Interface,
                    mangled,
                    variants: BTreeMap::new(),
                },
            );
        }
        for c in &lm.ast.consts {
            let mangled = format!("{prefix}{}", c.name);
            rewriter.value_map.insert(c.name.clone(), mangled.clone());
            exports.items.insert(
                c.name.clone(),
                ExportEntry {
                    is_pub: c.is_pub,
                    kind: ItemKind::Const,
                    mangled,
                    variants: BTreeMap::new(),
                },
            );
        }
        for f in &lm.ast.functions {
            let mangled = format!("{prefix}{}", f.name);
            rewriter.call_map.insert(f.name.clone(), mangled.clone());
            exports.items.insert(
                f.name.clone(),
                ExportEntry {
                    is_pub: f.is_pub,
                    kind: ItemKind::Fn,
                    mangled,
                    variants: BTreeMap::new(),
                },
            );
        }

        // 2. Resolve `use` declarations against topological dependencies.
        for u in &lm.ast.uses {
            let file_str = lm.file_path.display().to_string();
            let resolved = resolve_target_module(
                &u.path,
                owner_pkg_key,
                &mut packages,
                depot_ref,
                u.span,
                &file_str,
            );
            let Ok(Some((_, target_mod, _, item_segs))) = resolved else {
                continue;
            };
            let Some(target_exports) = exports_map.get(&target_mod) else {
                errs.push(pkg_diag(
                    "MOD_UNRESOLVED",
                    &file_str,
                    u.span,
                    format!("Target module '{target_mod}' exports not available."),
                    FixKind::Mechanical,
                ));
                continue;
            };
            let Some(entry) = lookup_export(
                target_exports,
                &item_segs,
                &target_mod,
                &file_str,
                u.span,
                &mut errs,
            ) else {
                continue;
            };
            let local_name = u
                .alias
                .clone()
                .unwrap_or_else(|| u.path.last().cloned().unwrap_or_default());
            if item_segs.len() == 2 {
                if let Some(vm) = entry.variants.get(&item_segs[1]) {
                    rewriter.variant_map.insert(local_name.clone(), vm.clone());
                }
            } else {
                register_import_binding(&mut rewriter, &local_name, entry);
            }
            if u.is_pub {
                exports.items.insert(
                    local_name,
                    ExportEntry {
                        is_pub: true,
                        kind: entry.kind,
                        mangled: entry.mangled.clone(),
                        variants: entry.variants.clone(),
                    },
                );
            }
        }

        // 3. Resolve all direct `::` qualified paths used in this module.
        let file_str = lm.file_path.display().to_string();
        let local_or_imported = known_enum_names(&lm.ast);
        for (segs, span) in collect_module_refs(&lm.ast) {
            let full = segs.join("::");
            if segs.len() == 2 && segs[0] == "Handle" && segs[1] == "new" {
                continue;
            }
            if segs.len() == 2 && local_or_imported.contains(&segs[0]) {
                if let Some(vm) = rewriter.variant_map.get(&full).cloned() {
                    rewriter.variant_map.insert(full, vm);
                }
                continue;
            }
            let resolved = resolve_target_module(
                &segs,
                owner_pkg_key,
                &mut packages,
                depot_ref,
                span,
                &file_str,
            );
            let Ok(Some((_, target_mod, _, item_segs))) = resolved else {
                continue;
            };
            let Some(target_exports) = exports_map.get(&target_mod) else {
                continue;
            };
            let Some(entry) = lookup_export(
                target_exports,
                &item_segs,
                &target_mod,
                &file_str,
                span,
                &mut errs,
            ) else {
                continue;
            };
            if item_segs.len() == 2 {
                if let Some(vm) = entry.variants.get(&item_segs[1]) {
                    rewriter.variant_map.insert(full, vm.clone());
                }
            } else {
                match entry.kind {
                    ItemKind::Struct | ItemKind::Enum | ItemKind::Interface => {
                        rewriter
                            .type_map
                            .insert(full.clone(), entry.mangled.clone());
                        if entry.kind == ItemKind::Enum {
                            for (vn, vm) in &entry.variants {
                                rewriter
                                    .variant_map
                                    .insert(format!("{full}::{vn}"), vm.clone());
                            }
                        }
                    }
                    ItemKind::Const => {
                        rewriter.value_map.insert(full, entry.mangled.clone());
                    }
                    ItemKind::Fn => {
                        rewriter.call_map.insert(full, entry.mangled.clone());
                    }
                }
            }
        }

        // 4. Rewrite AST and append to merged module.
        for s in &lm.ast.structs {
            let mut s2 = s.clone();
            s2.name = format!("{prefix}{}", s.name);
            for f in &mut s2.fields {
                rewriter.rewrite_ty(&mut f.ty);
            }
            merged.structs.push(s2);
        }
        for en in &lm.ast.enums {
            let mut en2 = en.clone();
            en2.name = format!("{prefix}{}", en.name);
            for v in &mut en2.variants {
                v.name = format!("{prefix}{}", v.name);
                if let Some(p) = &mut v.payload {
                    rewriter.rewrite_ty(p);
                }
            }
            merged.enums.push(en2);
        }
        for iface in &lm.ast.interfaces {
            let mut i2 = iface.clone();
            i2.name = format!("{prefix}{}", iface.name);
            for m in &mut i2.methods {
                for p in &mut m.params {
                    rewriter.rewrite_ty(&mut p.ty);
                }
                rewriter.rewrite_ty(&mut m.ret_ty);
            }
            merged.interfaces.push(i2);
        }
        for c in &lm.ast.consts {
            let mut c2 = c.clone();
            c2.name = format!("{prefix}{}", c.name);
            rewriter.rewrite_ty(&mut c2.ty);
            rewriter.rewrite_expr(&mut c2.value);
            merged.consts.push(c2);
        }
        for ex in &lm.ast.externs {
            if let Some(prev) = seen_externs.get(&ex.name) {
                if *prev != ex.attrs {
                    errs.push(pkg_diag(
                        "SYN_ATTR",
                        &file_str,
                        ex.span,
                        format!(
                            "Conflicting attributes on extern fn '{}' across modules.",
                            ex.name
                        ),
                        FixKind::Mechanical,
                    ));
                }
            } else {
                seen_externs.insert(ex.name.clone(), ex.attrs);
                let mut ex2 = ex.clone();
                for p in &mut ex2.params {
                    rewriter.rewrite_ty(&mut p.ty);
                }
                rewriter.rewrite_ty(&mut ex2.ret_ty);
                merged.externs.push(ex2);
            }
        }
        for f in &lm.ast.functions {
            let mut f2 = f.clone();
            f2.origin_module = lm.module_path.clone();
            f2.name = format!("{prefix}{}", f.name);
            rewriter.local_scopes.push(BTreeSet::new());
            for tp in &f2.type_params {
                if let Some(sc) = rewriter.local_scopes.last_mut() {
                    sc.insert(tp.name.clone());
                }
            }
            for p in &mut f2.params {
                rewriter.rewrite_ty(&mut p.ty);
                if let Some(sc) = rewriter.local_scopes.last_mut() {
                    sc.insert(p.name.clone());
                }
            }
            rewriter.rewrite_ty(&mut f2.ret_ty);
            for ct in &mut f2.contracts {
                if ct.is_ensures {
                    let mut c_scope = BTreeSet::new();
                    c_scope.insert("result".to_owned());
                    rewriter.local_scopes.push(c_scope);
                    rewriter.rewrite_expr(&mut ct.expr);
                    rewriter.local_scopes.pop();
                } else {
                    rewriter.rewrite_expr(&mut ct.expr);
                    if let Some(ref mut fb) = ct.fallback {
                        rewriter.rewrite_expr(fb);
                    }
                }
            }
            rewriter.rewrite_stmts(&mut f2.body);
            rewriter.local_scopes.pop();
            merged.functions.push(f2);
        }
        for imp in &lm.ast.impls {
            let mut imp2 = imp.clone();
            if let Some(mapped) = rewriter.type_map.get(&imp2.interface_name) {
                imp2.interface_name = mapped.clone();
            }
            rewriter.rewrite_ty(&mut imp2.target_ty);
            for m in &mut imp2.methods {
                m.origin_module = lm.module_path.clone();
                rewriter.local_scopes.push(BTreeSet::new());
                for p in &mut m.params {
                    rewriter.rewrite_ty(&mut p.ty);
                    if let Some(sc) = rewriter.local_scopes.last_mut() {
                        sc.insert(p.name.clone());
                    }
                }
                rewriter.rewrite_ty(&mut m.ret_ty);
                for ct in &mut m.contracts {
                    if ct.is_ensures {
                        let mut c_scope = BTreeSet::new();
                        c_scope.insert("result".to_owned());
                        rewriter.local_scopes.push(c_scope);
                        rewriter.rewrite_expr(&mut ct.expr);
                        rewriter.local_scopes.pop();
                    } else {
                        rewriter.rewrite_expr(&mut ct.expr);
                        if let Some(ref mut fb) = ct.fallback {
                            rewriter.rewrite_expr(fb);
                        }
                    }
                }
                rewriter.rewrite_stmts(&mut m.body);
                rewriter.local_scopes.pop();
            }
            merged.impls.push(imp2);
        }

        exports_map.insert(mod_path.clone(), exports);
    }

    if !errs.is_empty() {
        return Err(errs);
    }

    let merged_source = frontend::format_module(&merged);
    let mut modules: Vec<LoadedModule> = Vec::with_capacity(loaded_map.len());
    let mut lock_modules: Vec<LockEntry> = Vec::with_capacity(loaded_map.len());
    for m in loaded_map.into_values() {
        lock_modules.push(LockEntry {
            module_path: m.module_path.clone(),
            rel_path: m.rel_path.clone(),
            sha256: m.source_hash.clone(),
            imports: m.imports.clone(),
        });
        modules.push(m);
    }
    lock_modules.sort_by(|a, b| a.module_path.cmp(&b.module_path));

    let lock = PackageLock {
        schema_version: 1,
        package_name: manifest.name.clone(),
        package_version: manifest.version.clone(),
        manifest_sha256,
        modules: lock_modules,
    };

    Ok(LoadedPackage {
        manifest,
        root_dir,
        modules,
        module_order,
        merged_module: merged,
        merged_source,
        lock,
    })
}

fn lookup_export<'a>(
    target_exports: &'a ModuleExports,
    item_segs: &[String],
    target_mod: &str,
    file_str: &str,
    span: Span,
    errs: &mut Vec<Diagnostic>,
) -> Option<&'a ExportEntry> {
    let item_name = item_segs.first()?;
    let Some(entry) = target_exports.items.get(item_name) else {
        errs.push(pkg_diag(
            "MOD_UNRESOLVED",
            file_str,
            span,
            format!("Module '{target_mod}' has no item '{item_name}'."),
            FixKind::Mechanical,
        ));
        return None;
    };
    if !entry.is_pub {
        errs.push(pkg_diag(
            "MOD_PRIVATE",
            file_str,
            span,
            format!("Item '{target_mod}::{item_name}' is private."),
            FixKind::SignatureWidening,
        ));
        return None;
    }
    if item_segs.len() == 2 {
        let var_name = &item_segs[1];
        if !entry.variants.contains_key(var_name) {
            errs.push(pkg_diag(
                "MOD_UNRESOLVED",
                file_str,
                span,
                format!("Enum '{target_mod}::{item_name}' has no variant '{var_name}'."),
                FixKind::Mechanical,
            ));
            return None;
        }
    }
    Some(entry)
}

fn register_import_binding(rewriter: &mut AstRewriter, local_name: &str, entry: &ExportEntry) {
    match entry.kind {
        ItemKind::Struct | ItemKind::Enum | ItemKind::Interface => {
            rewriter
                .type_map
                .insert(local_name.to_owned(), entry.mangled.clone());
            if entry.kind == ItemKind::Enum {
                for (vn, vm) in &entry.variants {
                    rewriter
                        .variant_map
                        .insert(format!("{local_name}::{vn}"), vm.clone());
                }
            }
        }
        ItemKind::Const => {
            rewriter
                .value_map
                .insert(local_name.to_owned(), entry.mangled.clone());
        }
        ItemKind::Fn => {
            rewriter
                .call_map
                .insert(local_name.to_owned(), entry.mangled.clone());
        }
    }
}

fn topo_sort_modules(
    loaded: &BTreeMap<String, LoadedModule>,
    root_name: &str,
    errs: &mut Vec<Diagnostic>,
) -> Vec<String> {
    let mut color: BTreeMap<String, u8> = BTreeMap::new();
    let mut stack: Vec<String> = Vec::new();
    let mut order: Vec<String> = Vec::new();

    fn dfs(
        node: &str,
        loaded: &BTreeMap<String, LoadedModule>,
        color: &mut BTreeMap<String, u8>,
        stack: &mut Vec<String>,
        order: &mut Vec<String>,
        errs: &mut Vec<Diagnostic>,
    ) {
        color.insert(node.to_owned(), 1);
        stack.push(node.to_owned());
        if let Some(lm) = loaded.get(node) {
            for dep in &lm.imports {
                if !loaded.contains_key(dep) {
                    continue;
                }
                match color.get(dep).copied().unwrap_or(0) {
                    0 => dfs(dep, loaded, color, stack, order, errs),
                    1 => {
                        let start = stack.iter().position(|s| s == dep).unwrap_or(0);
                        let mut cycle = stack[start..].to_vec();
                        cycle.push(dep.clone());
                        errs.push(pkg_diag(
                            "MOD_CYCLE",
                            &lm.file_path.display().to_string(),
                            Span::single(1, 1),
                            format!("Cyclic module dependency: {}", cycle.join(" -> ")),
                            FixKind::SplitRequired,
                        ));
                    }
                    _ => {}
                }
            }
        }
        stack.pop();
        color.insert(node.to_owned(), 2);
        order.push(node.to_owned());
    }

    if loaded.contains_key(root_name) {
        dfs(root_name, loaded, &mut color, &mut stack, &mut order, errs);
    }
    for name in loaded.keys() {
        if color.get(name).copied().unwrap_or(0) == 0 {
            dfs(name, loaded, &mut color, &mut stack, &mut order, errs);
        }
    }
    order
}

struct AstRewriter {
    type_map: BTreeMap<String, String>,
    value_map: BTreeMap<String, String>,
    call_map: BTreeMap<String, String>,
    variant_map: BTreeMap<String, String>,
    local_scopes: Vec<BTreeSet<String>>,
}

impl AstRewriter {
    fn is_local(&self, name: &str) -> bool {
        self.local_scopes.iter().rev().any(|s| s.contains(name))
    }

    fn rewrite_ty(&self, ty: &mut Ty) {
        match ty {
            Ty::Named(n) => {
                if let Some(mapped) = self.type_map.get(n) {
                    *n = mapped.clone();
                }
            }
            Ty::Generic(n, args) => {
                if let Some(mapped) = self.type_map.get(n) {
                    *n = mapped.clone();
                }
                for a in args {
                    self.rewrite_ty(a);
                }
            }
            Ty::Array(inner, _) | Ty::ArrayParam(inner, _) | Ty::Ref { inner, .. } => {
                self.rewrite_ty(inner)
            }
            Ty::ConstInt(_) => {}
        }
    }

    fn rewrite_stmts(&mut self, stmts: &mut [Stmt]) {
        for st in stmts {
            match st {
                Stmt::Let {
                    name, ty, value, ..
                } => {
                    if let Some(t) = ty {
                        self.rewrite_ty(t);
                    }
                    self.rewrite_expr(value);
                    if let Some(sc) = self.local_scopes.last_mut() {
                        sc.insert(name.clone());
                    }
                }
                Stmt::Assign { value, .. } => {
                    self.rewrite_expr(value);
                }
                Stmt::IndexAssign { index, value, .. } => {
                    self.rewrite_expr(index);
                    self.rewrite_expr(value);
                }
                Stmt::While { cond, body, .. } => {
                    self.rewrite_expr(cond);
                    self.local_scopes.push(BTreeSet::new());
                    self.rewrite_stmts(body);
                    self.local_scopes.pop();
                }
                Stmt::ForRange {
                    var,
                    start,
                    end,
                    body,
                    ..
                } => {
                    self.rewrite_expr(start);
                    self.rewrite_expr(end);
                    let mut sc = BTreeSet::new();
                    sc.insert(var.clone());
                    self.local_scopes.push(sc);
                    self.rewrite_stmts(body);
                    self.local_scopes.pop();
                }
                Stmt::Return { value, .. } => {
                    if let Some(v) = value {
                        self.rewrite_expr(v);
                    }
                }
                Stmt::Break(_) | Stmt::Continue(_) => {}
                Stmt::Expr(e) => self.rewrite_expr(e),
            }
        }
    }

    fn rewrite_expr(&mut self, expr: &mut Expr) {
        match expr {
            Expr::Int(_, _) | Expr::Bool(_, _) | Expr::Str(_, _) => {}
            Expr::Ident(n, _) => {
                if !self.is_local(n) {
                    if let Some(mapped) = self.variant_map.get(n) {
                        *n = mapped.clone();
                    } else if let Some(mapped) = self.value_map.get(n) {
                        *n = mapped.clone();
                    }
                }
            }
            Expr::Call {
                callee,
                type_args,
                args,
                ..
            } => {
                for ta in type_args {
                    self.rewrite_ty(ta);
                }
                for a in args {
                    self.rewrite_expr(a);
                }
                if let Some(mapped) = self.call_map.get(callee) {
                    *callee = mapped.clone();
                } else if let Some(mapped) = self.variant_map.get(callee) {
                    *callee = mapped.clone();
                }
            }
            Expr::MethodCall { receiver, args, .. } => {
                self.rewrite_expr(receiver);
                for a in args {
                    self.rewrite_expr(a);
                }
            }
            Expr::Field { target, .. } => self.rewrite_expr(target),
            Expr::Index { target, index, .. } => {
                self.rewrite_expr(target);
                self.rewrite_expr(index);
            }
            Expr::ArrayLit(elems, _) => {
                for e in elems {
                    self.rewrite_expr(e);
                }
            }
            Expr::ArrayRepeat { value, .. } => self.rewrite_expr(value),
            Expr::StructLit {
                name,
                type_args,
                fields,
                ..
            } => {
                for ta in type_args {
                    self.rewrite_ty(ta);
                }
                if let Some(mapped) = self.type_map.get(name) {
                    *name = mapped.clone();
                }
                for (_, v) in fields {
                    self.rewrite_expr(v);
                }
            }
            Expr::Bin { lhs, rhs, .. } => {
                self.rewrite_expr(lhs);
                self.rewrite_expr(rhs);
            }
            Expr::Unary { expr: inner, .. }
            | Expr::Borrow { target: inner, .. }
            | Expr::Try(inner, _) => self.rewrite_expr(inner),
            Expr::If {
                cond,
                then_body,
                else_body,
                ..
            } => {
                self.rewrite_expr(cond);
                self.local_scopes.push(BTreeSet::new());
                self.rewrite_stmts(then_body);
                self.local_scopes.pop();
                self.local_scopes.push(BTreeSet::new());
                self.rewrite_stmts(else_body);
                self.local_scopes.pop();
            }
            Expr::Loop { body, .. } => {
                self.local_scopes.push(BTreeSet::new());
                self.rewrite_stmts(body);
                self.local_scopes.pop();
            }
            Expr::Match {
                scrutinee, arms, ..
            } => {
                self.rewrite_expr(scrutinee);
                for arm in arms {
                    if let Some(mapped) = self.variant_map.get(&arm.pat) {
                        arm.pat = mapped.clone();
                    }
                    let mut sc = BTreeSet::new();
                    if let Some(b) = &arm.binding {
                        sc.insert(b.clone());
                    }
                    self.local_scopes.push(sc);
                    self.rewrite_expr(&mut arm.expr);
                    self.local_scopes.pop();
                }
            }
        }
    }
}

/// Loads, checks visibility/cycles, merges modules, and runs full IR validation.
pub fn check_package(manifest_path: &Path) -> Result<(LoadedPackage, ModuleIr), Vec<Diagnostic>> {
    check_package_with_config(manifest_path, &crate::CompileConfig::default())
}

/// Loads, checks visibility/cycles, merges modules, and validates IR under an explicit [`ir::TargetProfile`].
pub fn check_package_with_profile(
    manifest_path: &Path,
    profile: ir::TargetProfile,
) -> Result<(LoadedPackage, ModuleIr), Vec<Diagnostic>> {
    let config = crate::CompileConfig {
        target_profile: profile,
        ..crate::CompileConfig::default()
    };
    check_package_with_config(manifest_path, &config)
}

/// Loads, checks visibility/cycles, merges modules, and validates IR under [`crate::CompileConfig`].
pub fn check_package_with_config(
    manifest_path: &Path,
    config: &crate::CompileConfig,
) -> Result<(LoadedPackage, ModuleIr), Vec<Diagnostic>> {
    check_package_with_overlays(manifest_path, config, &BTreeMap::new())
}

/// Loads, checks visibility/cycles, merges modules with in-memory `overlays`, and validates IR.
pub fn check_package_with_overlays(
    manifest_path: &Path,
    config: &crate::CompileConfig,
    overlays: &BTreeMap<PathBuf, String>,
) -> Result<(LoadedPackage, ModuleIr), Vec<Diagnostic>> {
    let require_mcu = matches!(config.target_profile, ir::TargetProfile::McuStaticVault);
    let loaded = load_package_with_overlays(
        manifest_path,
        config.depot_dir.as_deref(),
        require_mcu,
        overlays,
    )?;
    let ir = ir::lower_and_check_with_config(&loaded.merged_module, &loaded.merged_source, config)?;
    Ok((loaded, ir))
}

/// Returns the `SHA-256` hex digest of `sn.lock` under `root_dir`, or `"none"` if absent.
pub fn lockfile_digest_or_none(root_dir: &Path) -> String {
    let lock_path = root_dir.join("sn.lock");
    match read_regular_capped(&lock_path, MAX_LOCKFILE_BYTES) {
        Ok(bytes) => sha256_hex(&bytes),
        Err(_) => "none".to_owned(),
    }
}

/// Best-effort map from merged function name to `@fn:k` handle for error reporting.
pub fn fn_handles_for_package(manifest_path: &Path) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    if let Ok(loaded) = load_package(manifest_path) {
        for (idx, f) in loaded.merged_module.functions.iter().enumerate() {
            map.insert(f.name.clone(), format!("@fn:{idx}"));
        }
    }
    map
}

/// Renders a deterministic `SHA-256` `sn.lock` TOML document.
pub fn render_lockfile(lock: &PackageLock) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "schema_version = {}", lock.schema_version);
    let _ = writeln!(out, "package_name = \"{}\"", lock.package_name);
    let _ = writeln!(out, "package_version = \"{}\"", lock.package_version);
    let _ = writeln!(out, "manifest_sha256 = \"{}\"", lock.manifest_sha256);
    for m in &lock.modules {
        let _ = writeln!(out);
        let _ = writeln!(out, "[[module]]");
        let _ = writeln!(out, "name = \"{}\"", m.module_path);
        let _ = writeln!(out, "path = \"{}\"", m.rel_path);
        let _ = writeln!(out, "sha256 = \"{}\"", m.sha256);
        let _ = write!(out, "imports = [");
        for (i, imp) in m.imports.iter().enumerate() {
            if i > 0 {
                let _ = write!(out, ", ");
            }
            let _ = write!(out, "\"{imp}\"");
        }
        let _ = writeln!(out, "]");
    }
    out
}

/// Verifies that an existing `sn.lock` matches the actual loaded package hashes.
pub fn verify_lockfile(lock_text: &str, actual: &PackageLock) -> Result<(), String> {
    let expected = render_lockfile(actual);
    if lock_text.replace("\r\n", "\n") == expected {
        return Ok(());
    }
    for (idx, (exp_line, act_line)) in expected
        .lines()
        .zip(lock_text.replace("\r\n", "\n").lines())
        .enumerate()
    {
        if exp_line != act_line {
            return Err(format!(
                "sn.lock drift at line {}: lock has '{act_line}', actual is '{exp_line}'.",
                idx + 1
            ));
        }
    }
    Err("sn.lock drift: module count or manifest hash changed.".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    fn unique_temp_dir(tag: &str) -> PathBuf {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let seq = SEQ.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!(
            "srx-sn-pkg-{tag}-{}-{nanos}-{seq}",
            std::process::id()
        ))
    }

    #[test]
    fn read_regular_utf8_capped_enforces_byte_limit() {
        let dir = unique_temp_dir("cap");
        let _ = fs::create_dir_all(&dir);
        let file = dir.join("sn.toml");
        let _ = fs::write(&file, "name = \"demo\"\n");
        assert!(read_regular_utf8_capped(&file, 64).is_ok());
        assert!(read_regular_utf8_capped(&file, 4).is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn lockfile_and_manifest_reads_reject_symlinks() {
        use std::os::unix::fs::symlink;

        let dir = unique_temp_dir("sym");
        let _ = fs::create_dir_all(&dir);
        let outside = dir.join("outside.txt");
        let _ = fs::write(&outside, "secret");
        let pkg_dir = dir.join("pkg");
        let _ = fs::create_dir_all(&pkg_dir);
        let _ = symlink(&outside, pkg_dir.join("sn.lock"));
        let _ = symlink(&outside, pkg_dir.join("sn.toml"));

        assert_eq!(lockfile_digest_or_none(&pkg_dir), "none");
        assert!(load_package(&pkg_dir.join("sn.toml")).is_err());
        let _ = fs::remove_dir_all(&dir);
    }
}
