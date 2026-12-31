//! Deterministic, integer-ranked project repo-map (`srx-sn repo-map`).
//!
//! Zero floating-point arithmetic (`SN-P04`), zero external dependencies, and
//! secret-scrubbed output (`K-INV-12`). Keeps the static `G15` `stdlib-index` unchanged.

use crate::backend_common;
use crate::frontend::{self, Effect, Expr, FnDecl, Module, Stmt};
use crate::guide;
use crate::inspect;
use crate::ir;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs::{self, OpenOptions};
use std::io::Read as _;
use std::path::{Path, PathBuf};

/// Default token budget for `srx-sn repo-map` (matches `G15` order of magnitude).
pub const DEFAULT_REPO_MAP_MAX_TOKENS: usize = 2000;

const MAX_WALK_DEPTH: usize = 32;
const MAX_WALK_ENTRIES: usize = 65_536;
const MAX_DISCOVERED_FILES: usize = 16_384;
const MAX_REPOMAP_FILE_BYTES: usize = 16 * 1024 * 1024;

const RANK_SCALE: u128 = 1_000_000;
const DAMPING_NUM: u128 = 85;
const DAMPING_DEN: u128 = 100;
const RANK_ITERATIONS: usize = 16;

/// Extracted function node included in a [`RepoMap`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepoSymbol {
    pub file: String,
    pub fn_index: usize,
    pub handle: String,
    pub name: String,
    pub is_pub: bool,
    pub signature: String,
    pub effects: Vec<String>,
    pub callees: Vec<String>,
    pub dep_env_hash: String,
    pub score: u64,
}

/// Summary of a top-level struct, enum, or extern inside one `.sn` file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepoTypeSummary {
    pub file: String,
    pub kind: &'static str,
    pub name: String,
    pub is_pub: bool,
    pub detail: String,
}

/// Complete deterministic repo map prior to token-budget packing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepoMap {
    pub files_scanned: usize,
    pub degraded_files: Vec<String>,
    pub types: Vec<RepoTypeSummary>,
    pub symbols: Vec<RepoSymbol>,
}

/// Options controlling repo-map discovery, ranking, and packing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepoMapOptions {
    pub seeds: Vec<PathBuf>,
    pub max_tokens: usize,
}

impl Default for RepoMapOptions {
    fn default() -> Self {
        Self {
            seeds: Vec::new(),
            max_tokens: DEFAULT_REPO_MAP_MAX_TOKENS,
        }
    }
}

fn to_posix(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

fn check_parent_ancestors_nofollow(path: &Path) -> Result<(), String> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        backend_common::reject_symlink_dir(parent)?;
    }
    Ok(())
}

fn read_regular_utf8_capped(path: &Path, max_bytes: usize) -> Result<String, String> {
    check_parent_ancestors_nofollow(path)?;
    let pre = fs::symlink_metadata(path)
        .map_err(|e| format!("Failed inspecting '{}': {e}", path.display()))?;
    if crate::backend_common::is_symlink_or_reparse(&pre) || !pre.file_type().is_file() {
        return Err(format!(
            "Refusing to read symlink or non-regular file '{}'.",
            path.display()
        ));
    }
    if pre.len() > max_bytes as u64 {
        return Err(format!(
            "File '{}' exceeds {max_bytes} byte cap ({} bytes).",
            path.display(),
            pre.len()
        ));
    }
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        opts.custom_flags(crate::unix_o_nofollow() | crate::unix_o_nonblock());
    }
    let file = opts
        .open(path)
        .map_err(|e| format!("Failed opening '{}': {e}", path.display()))?;
    let post = file
        .metadata()
        .map_err(|e| format!("Failed stating '{}': {e}", path.display()))?;
    if crate::backend_common::is_symlink_or_reparse(&post) || !post.file_type().is_file() {
        return Err(format!(
            "Opened descriptor '{}' is not a regular file.",
            path.display()
        ));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        if pre.dev() != post.dev() || pre.ino() != post.ino() {
            return Err(format!(
                "File '{}' changed identity while opening.",
                path.display()
            ));
        }
    }
    if post.len() > max_bytes as u64 {
        return Err(format!(
            "File '{}' exceeds {max_bytes} byte cap ({} bytes).",
            path.display(),
            post.len()
        ));
    }
    let cap = (max_bytes as u64).saturating_add(1);
    let mut buf = Vec::with_capacity((post.len() as usize).min(max_bytes));
    file.take(cap)
        .read_to_end(&mut buf)
        .map_err(|e| format!("Failed reading '{}': {e}", path.display()))?;
    if buf.len() > max_bytes {
        return Err(format!(
            "File '{}' exceeded {max_bytes} byte cap while reading.",
            path.display()
        ));
    }
    String::from_utf8(buf).map_err(|e| format!("File '{}' is not valid UTF-8: {e}", path.display()))
}

fn push_discovered_file(out: &mut Vec<PathBuf>, path: PathBuf) -> Result<(), String> {
    if out.len() >= MAX_DISCOVERED_FILES {
        return Err(format!(
            "repo-map discovered file count exceeded maximum ({MAX_DISCOVERED_FILES})."
        ));
    }
    out.push(path);
    Ok(())
}

fn walk_dir_sn_capped(
    dir: &Path,
    depth: usize,
    max_entries: usize,
    visited: &mut usize,
    out: &mut Vec<PathBuf>,
) -> Result<(), String> {
    if depth >= MAX_WALK_DEPTH {
        return Err(format!(
            "Directory walk depth exceeded maximum ({MAX_WALK_DEPTH}) at '{}'.",
            dir.display()
        ));
    }
    let dir_meta = fs::symlink_metadata(dir)
        .map_err(|e| format!("Failed inspecting directory '{}': {e}", dir.display()))?;
    if crate::backend_common::is_symlink_or_reparse(&dir_meta) || !dir_meta.file_type().is_dir() {
        return Err(format!(
            "Refusing to walk symlink or non-directory '{}'.",
            dir.display()
        ));
    }
    let entries = fs::read_dir(dir)
        .map_err(|e| format!("Failed reading directory '{}': {e}", dir.display()))?;
    let mut paths: Vec<PathBuf> = Vec::new();
    for entry in entries {
        *visited = visited.saturating_add(1);
        if *visited > max_entries {
            return Err(format!(
                "repo-map directory scan exceeded maximum ({max_entries}) entries at '{}'.",
                dir.display()
            ));
        }
        if let Ok(ent) = entry {
            paths.push(ent.path());
        }
    }
    paths.sort();
    for path in paths {
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if crate::backend_common::is_symlink_or_reparse(&meta) {
            continue;
        }
        if meta.file_type().is_dir() {
            if name == "target" || name == ".git" || name.starts_with('.') {
                continue;
            }
            walk_dir_sn_capped(&path, depth + 1, max_entries, visited, out)?;
        } else if meta.file_type().is_file()
            && path.extension().and_then(|e| e.to_str()) == Some("sn")
        {
            push_discovered_file(out, path)?;
        }
    }
    Ok(())
}

fn walk_dir_sn(
    dir: &Path,
    depth: usize,
    visited: &mut usize,
    out: &mut Vec<PathBuf>,
) -> Result<(), String> {
    walk_dir_sn_capped(dir, depth, MAX_WALK_ENTRIES, visited, out)
}

/// Discovers `.sn` files from directories, `sn.toml` manifests, or explicit file paths.
pub fn discover_sn_files(inputs: &[PathBuf]) -> Result<(PathBuf, Vec<(String, PathBuf)>), String> {
    if inputs.is_empty() {
        return Err("repo-map requires at least one path.".to_owned());
    }
    let first = &inputs[0];
    check_parent_ancestors_nofollow(first)?;
    let first_meta = fs::symlink_metadata(first).map_err(|e| {
        format!(
            "Path does not exist or cannot be inspected: '{}': {e}",
            first.display()
        )
    })?;
    if crate::backend_common::is_symlink_or_reparse(&first_meta) {
        return Err(format!(
            "Refusing to scan symlink path '{}'.",
            first.display()
        ));
    }
    if first_meta.file_type().is_dir() {
        backend_common::reject_symlink_dir(first)?;
    } else if !first_meta.file_type().is_file() {
        return Err(format!(
            "Refusing to scan non-regular path '{}'.",
            first.display()
        ));
    }
    let base_root = if first_meta.file_type().is_dir() {
        first.clone()
    } else {
        first
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map_or_else(|| PathBuf::from("."), Path::to_path_buf)
    };
    let canon_root = fs::canonicalize(&base_root).unwrap_or_else(|_| base_root.clone());

    let mut raw_files: Vec<PathBuf> = Vec::new();
    let mut visited = 0usize;
    for input in inputs {
        check_parent_ancestors_nofollow(input)?;
        let meta = fs::symlink_metadata(input)
            .map_err(|_| format!("Path does not exist: '{}'.", input.display()))?;
        if crate::backend_common::is_symlink_or_reparse(&meta) {
            return Err(format!(
                "Refusing to scan symlink path '{}'.",
                input.display()
            ));
        }
        if meta.file_type().is_dir() {
            backend_common::reject_symlink_dir(input)?;
            walk_dir_sn(input, 0, &mut visited, &mut raw_files)?;
        } else if !meta.file_type().is_file() {
            return Err(format!(
                "Refusing to scan non-regular path '{}'.",
                input.display()
            ));
        } else if input.file_name().and_then(|n| n.to_str()) == Some("sn.toml") {
            let parent = input
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or_else(|| Path::new("."));
            walk_dir_sn(parent, 0, &mut visited, &mut raw_files)?;
        } else {
            push_discovered_file(&mut raw_files, input.clone())?;
        }
    }

    let mut dedup: BTreeMap<String, PathBuf> = BTreeMap::new();
    for path in raw_files {
        let canon = fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
        let rel = canon
            .strip_prefix(&canon_root)
            .map(to_posix)
            .unwrap_or_else(|_| to_posix(&path));
        dedup.entry(rel).or_insert(canon);
    }
    Ok((canon_root, dedup.into_iter().collect()))
}

fn collect_expr_callees(expr: &Expr, out: &mut BTreeSet<String>) {
    match expr {
        Expr::Call { callee, args, .. } => {
            let short = callee.rsplit("::").next().unwrap_or(callee.as_str());
            if !short.is_empty() {
                out.insert(short.to_owned());
            }
            for a in args {
                collect_expr_callees(a, out);
            }
        }
        Expr::MethodCall { receiver, args, .. } => {
            collect_expr_callees(receiver, out);
            for a in args {
                collect_expr_callees(a, out);
            }
        }
        Expr::Field { target, .. } | Expr::Borrow { target, .. } => {
            collect_expr_callees(target, out);
        }
        Expr::Index { target, index, .. } => {
            collect_expr_callees(target, out);
            collect_expr_callees(index, out);
        }
        Expr::ArrayLit(items, _) => {
            for item in items {
                collect_expr_callees(item, out);
            }
        }
        Expr::ArrayRepeat { value, .. } | Expr::Unary { expr: value, .. } | Expr::Try(value, _) => {
            collect_expr_callees(value, out);
        }
        Expr::StructLit { fields, .. } => {
            for (_, v) in fields {
                collect_expr_callees(v, out);
            }
        }
        Expr::Bin { lhs, rhs, .. } => {
            collect_expr_callees(lhs, out);
            collect_expr_callees(rhs, out);
        }
        Expr::If {
            cond,
            then_body,
            else_body,
            ..
        } => {
            collect_expr_callees(cond, out);
            for s in then_body {
                collect_stmt_callees(s, out);
            }
            for s in else_body {
                collect_stmt_callees(s, out);
            }
        }
        Expr::Loop { body, .. } => {
            for s in body {
                collect_stmt_callees(s, out);
            }
        }
        Expr::Match {
            scrutinee, arms, ..
        } => {
            collect_expr_callees(scrutinee, out);
            for arm in arms {
                collect_expr_callees(&arm.expr, out);
            }
        }
        Expr::Int(_, _) | Expr::Bool(_, _) | Expr::Str(_, _) | Expr::Ident(_, _) => {}
    }
}

fn collect_stmt_callees(stmt: &Stmt, out: &mut BTreeSet<String>) {
    match stmt {
        Stmt::Let { value, .. } | Stmt::Assign { value, .. } => collect_expr_callees(value, out),
        Stmt::IndexAssign { index, value, .. } => {
            collect_expr_callees(index, out);
            collect_expr_callees(value, out);
        }
        Stmt::While { cond, body, .. } => {
            collect_expr_callees(cond, out);
            for s in body {
                collect_stmt_callees(s, out);
            }
        }
        Stmt::ForRange {
            start, end, body, ..
        } => {
            collect_expr_callees(start, out);
            collect_expr_callees(end, out);
            for s in body {
                collect_stmt_callees(s, out);
            }
        }
        Stmt::Return { value: Some(v), .. } => collect_expr_callees(v, out),
        Stmt::Expr(e) => collect_expr_callees(e, out),
        Stmt::Return { value: None, .. } | Stmt::Break(_) | Stmt::Continue(_) => {}
    }
}

fn format_effects(effects: &[Effect]) -> Vec<String> {
    let mut names: Vec<String> = effects.iter().map(|e| e.as_str().to_owned()).collect();
    names.sort();
    names.dedup();
    names
}

fn format_fn_signature(f: &FnDecl, effects: &[String]) -> String {
    let mut out = String::new();
    if f.is_pub {
        out.push_str("pub ");
    }
    let _ = write!(out, "fn {}(", f.name);
    for (idx, p) in f.params.iter().enumerate() {
        if idx > 0 {
            out.push_str(", ");
        }
        let _ = write!(out, "{}: {}", p.name, p.ty);
    }
    let _ = write!(out, ") -> {} ! {{{}}}", f.ret_ty, effects.join(", "));
    out
}

fn collect_module_items(
    rel: &str,
    ast: &Module,
    dep_hashes: &BTreeMap<String, String>,
    types: &mut Vec<RepoTypeSummary>,
    symbols: &mut Vec<RepoSymbol>,
) {
    for s in &ast.structs {
        types.push(RepoTypeSummary {
            file: rel.to_owned(),
            kind: "struct",
            name: s.name.clone(),
            is_pub: s.is_pub,
            detail: format!("fields={}", s.fields.len()),
        });
    }
    for en in &ast.enums {
        types.push(RepoTypeSummary {
            file: rel.to_owned(),
            kind: "enum",
            name: en.name.clone(),
            is_pub: en.is_pub,
            detail: format!("variants={}", en.variants.len()),
        });
    }
    for ex in &ast.externs {
        let eff = format_effects(&ex.effects);
        types.push(RepoTypeSummary {
            file: rel.to_owned(),
            kind: "extern",
            name: ex.name.clone(),
            is_pub: false,
            detail: format!("!{{{}}}", eff.join(",")),
        });
    }
    for (idx, f) in ast.functions.iter().enumerate() {
        let effects = f.effects.as_deref().map(format_effects).unwrap_or_default();
        let mut callee_set = BTreeSet::new();
        for stmt in &f.body {
            collect_stmt_callees(stmt, &mut callee_set);
        }
        let signature = format_fn_signature(f, &effects);
        let dep_env_hash = dep_hashes
            .get(&f.name)
            .map(|h| h.chars().take(12).collect())
            .unwrap_or_default();
        symbols.push(RepoSymbol {
            file: rel.to_owned(),
            fn_index: idx,
            handle: format!("@fn:{idx}"),
            name: f.name.clone(),
            is_pub: f.is_pub,
            signature,
            effects,
            callees: callee_set.into_iter().collect(),
            dep_env_hash,
            score: 0,
        });
    }
}

/// Runs deterministic integer Personalized-PageRank-style scoring over symbol call edges.
fn compute_integer_ranks(symbols: &mut [RepoSymbol], seed_files: &BTreeSet<String>) {
    let n = symbols.len();
    if n == 0 {
        return;
    }

    let mut name_to_indices: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (idx, sym) in symbols.iter().enumerate() {
        name_to_indices
            .entry(sym.name.clone())
            .or_default()
            .push(idx);
    }

    let mut seed_weights: Vec<u128> = Vec::with_capacity(n);
    let mut seed_sum: u128 = 0;
    for sym in symbols.iter() {
        let mut w: u128 = 1;
        if sym.is_pub {
            w = w.saturating_add(1);
        }
        if seed_files.contains(&sym.file) {
            w = w.saturating_add(3);
        }
        seed_weights.push(w);
        seed_sum = seed_sum.saturating_add(w);
    }
    if seed_sum == 0 {
        seed_sum = 1;
    }

    let base_teleport: Vec<u128> = seed_weights
        .iter()
        .map(|w| w.saturating_mul(RANK_SCALE) / seed_sum)
        .collect();

    let mut adj: Vec<Vec<usize>> = Vec::with_capacity(n);
    for (idx, sym) in symbols.iter().enumerate() {
        let mut targets = BTreeSet::new();
        for callee in &sym.callees {
            if let Some(matches) = name_to_indices.get(callee) {
                for &t in matches {
                    if t != idx {
                        targets.insert(t);
                    }
                }
            }
        }
        adj.push(targets.into_iter().collect());
    }

    let mut ranks = base_teleport.clone();
    let teleport_coeff = DAMPING_DEN - DAMPING_NUM;

    for _ in 0..RANK_ITERATIONS {
        let mut next: Vec<u128> = base_teleport
            .iter()
            .map(|t| t.saturating_mul(teleport_coeff) / DAMPING_DEN)
            .collect();
        let mut dangling_mass: u128 = 0;
        for (src_idx, targets) in adj.iter().enumerate() {
            let share = ranks[src_idx].saturating_mul(DAMPING_NUM) / DAMPING_DEN;
            if targets.is_empty() {
                dangling_mass = dangling_mass.saturating_add(share);
            } else {
                let deg = targets.len() as u128;
                let per_edge = share / deg;
                for &dst in targets {
                    next[dst] = next[dst].saturating_add(per_edge);
                }
            }
        }
        if dangling_mass > 0 {
            for (dst, w) in seed_weights.iter().enumerate() {
                next[dst] = next[dst].saturating_add(dangling_mass.saturating_mul(*w) / seed_sum);
            }
        }
        ranks = next;
    }

    for (sym, r) in symbols.iter_mut().zip(ranks) {
        sym.score = u64::try_from(r).unwrap_or(u64::MAX);
    }
}

/// Builds a deterministic, integer-ranked [`RepoMap`] for the provided paths.
pub fn build_repo_map(inputs: &[PathBuf], seeds: &[PathBuf]) -> Result<RepoMap, String> {
    let (canon_root, files) = discover_sn_files(inputs)?;
    let mut seed_files = BTreeSet::new();
    for s in seeds {
        let safe_to_canon = check_parent_ancestors_nofollow(s).is_ok()
            && fs::symlink_metadata(s)
                .is_ok_and(|m| !crate::backend_common::is_symlink_or_reparse(&m));
        let canon = if safe_to_canon {
            fs::canonicalize(s).unwrap_or_else(|_| s.clone())
        } else {
            s.clone()
        };
        let rel = canon
            .strip_prefix(&canon_root)
            .map(to_posix)
            .unwrap_or_else(|_| to_posix(s));
        seed_files.insert(rel);
    }

    let mut degraded_files = Vec::new();
    let mut types = Vec::new();
    let mut symbols = Vec::new();

    for (rel, path) in &files {
        let src = match read_regular_utf8_capped(path, MAX_REPOMAP_FILE_BYTES) {
            Ok(s) => s,
            Err(_) => {
                degraded_files.push(rel.clone());
                continue;
            }
        };
        let ast = match frontend::parse_module(rel, &src) {
            Ok(ast) => ast,
            Err(_) => {
                degraded_files.push(rel.clone());
                continue;
            }
        };
        let mut dep_hashes = BTreeMap::new();
        if let Ok(module_ir) = ir::lower_and_check(&ast, &src) {
            for f in &module_ir.functions {
                dep_hashes.insert(f.name.clone(), f.dep_env_hash.clone());
            }
        } else {
            degraded_files.push(rel.clone());
        }
        collect_module_items(rel, &ast, &dep_hashes, &mut types, &mut symbols);
    }

    compute_integer_ranks(&mut symbols, &seed_files);
    symbols.sort_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then_with(|| a.file.cmp(&b.file))
            .then_with(|| a.fn_index.cmp(&b.fn_index))
    });
    types.sort_by(|a, b| a.file.cmp(&b.file).then_with(|| a.name.cmp(&b.name)));

    Ok(RepoMap {
        files_scanned: files.len(),
        degraded_files,
        types,
        symbols,
    })
}

fn scrub_and_sanitize_text(raw: &str) -> String {
    inspect::scrub_and_strip_terminal_escapes(raw)
        .chars()
        .filter(|&ch| ch != '\n' && ch != '\t')
        .collect()
}

fn render_text_prefix(map: &RepoMap, included_syms: usize, omitted_syms: usize) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "# shulni repo-map (files={} symbols={}/{})",
        map.files_scanned,
        included_syms,
        map.symbols.len()
    );
    let mut current_file = "";
    for sym in map.symbols.iter().take(included_syms) {
        if sym.file != current_file {
            current_file = sym.file.as_str();
            let safe_file = scrub_and_sanitize_text(current_file);
            let _ = writeln!(out, "{safe_file}:");
        }
        let safe_handle = scrub_and_sanitize_text(&sym.handle);
        let safe_sig = scrub_and_sanitize_text(&sym.signature);
        let _ = writeln!(out, "  {safe_handle} {safe_sig} [rank={}]", sym.score);
    }
    if omitted_syms > 0 {
        let _ = writeln!(out, "# omitted_symbols: {omitted_syms}");
    }
    out
}

/// Renders a [`RepoMap`] as compact token-budgeted text outline.
pub fn render_repo_map_text(map: &RepoMap, max_tokens: usize) -> String {
    let total = map.symbols.len();
    if max_tokens == 0 || total == 0 {
        return render_text_prefix(map, total, 0);
    }
    let mut lo = 0usize;
    let mut hi = total;
    let mut best = 0usize;
    while lo <= hi {
        let mid = lo + (hi - lo) / 2;
        let candidate = render_text_prefix(map, mid, total - mid);
        if guide::estimate_token_count(&candidate) <= max_tokens {
            best = mid;
            lo = mid + 1;
        } else if mid == 0 {
            break;
        } else {
            hi = mid - 1;
        }
    }
    render_text_prefix(map, best, total - best)
}

fn render_json_prefix(
    map: &RepoMap,
    included_syms: usize,
    omitted_syms: usize,
    max_tokens: usize,
) -> String {
    let mut out = String::new();
    let _ = write!(
        out,
        "{{\"schema_version\":1,\"files_scanned\":{},\"degraded_files\":[",
        map.files_scanned
    );
    for (idx, f) in map.degraded_files.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        let safe_f = scrub_and_sanitize_text(f);
        let _ = write!(out, "\"{}\"", inspect::json_escape(&safe_f));
    }
    let _ = write!(
        out,
        "],\"max_tokens\":{max_tokens},\"total_symbols\":{},\"included_symbols\":{included_syms},\"omitted_symbols\":{omitted_syms},\"symbols\":[",
        map.symbols.len()
    );
    for (idx, sym) in map.symbols.iter().take(included_syms).enumerate() {
        if idx > 0 {
            out.push(',');
        }
        let safe_file = scrub_and_sanitize_text(&sym.file);
        let safe_handle = scrub_and_sanitize_text(&sym.handle);
        let safe_name = scrub_and_sanitize_text(&sym.name);
        let safe_hash = scrub_and_sanitize_text(&sym.dep_env_hash);
        let safe_sig = scrub_and_sanitize_text(&sym.signature);
        let _ = write!(
            out,
            "{{\"file\":\"{}\",\"handle\":\"{}\",\"name\":\"{}\",\"is_pub\":{},\"score\":{},\"dep_env_hash\":\"{}\",\"sig\":\"{}\"}}",
            inspect::json_escape(&safe_file),
            inspect::json_escape(&safe_handle),
            inspect::json_escape(&safe_name),
            sym.is_pub,
            sym.score,
            inspect::json_escape(&safe_hash),
            inspect::json_escape(&safe_sig)
        );
    }
    out.push_str("]}");
    out
}

/// Renders a [`RepoMap`] as deterministic, secret-scrubbed, token-budgeted JSON.
pub fn render_repo_map_json(map: &RepoMap, max_tokens: usize) -> String {
    let total = map.symbols.len();
    if max_tokens == 0 || total == 0 {
        return render_json_prefix(map, total, 0, max_tokens);
    }
    let mut lo = 0usize;
    let mut hi = total;
    let mut best = 0usize;
    while lo <= hi {
        let mid = lo + (hi - lo) / 2;
        let candidate = render_json_prefix(map, mid, total - mid, max_tokens);
        if guide::estimate_token_count(&candidate) <= max_tokens {
            best = mid;
            lo = mid + 1;
        } else if mid == 0 {
            break;
        } else {
            hi = mid - 1;
        }
    }
    render_json_prefix(map, best, total - best, max_tokens)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn unique_dir(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        std::env::temp_dir().join(format!(
            "srx-sn-repomap-{label}-{}-{nanos}",
            std::process::id()
        ))
    }

    #[test]
    fn repo_map_is_deterministic_seed_boosted_and_token_capped() -> Result<(), String> {
        let dir = unique_dir("det");
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let core = dir.join("core.sn");
        let leaf = dir.join("leaf.sn");
        let broken = dir.join("broken.sn");

        fs::write(
            &core,
            "pub fn helper(x: U64) -> U64 ! {} { x + 1 }\npub fn entry(x: U64) -> U64 ! {} { helper(x) }\n",
        )
        .map_err(|e| e.to_string())?;
        fs::write(
            &leaf,
            "pub fn leaf_a(x: U64) -> U64 ! {} { x }\npub fn leaf_b(x: U64) -> U64 ! {} { leaf_a(x) }\n",
        )
        .map_err(|e| e.to_string())?;
        fs::write(&broken, "pub fn bad( -> U64 { \n").map_err(|e| e.to_string())?;

        let map1 = build_repo_map(std::slice::from_ref(&dir), &[])?;
        let map2 = build_repo_map(std::slice::from_ref(&dir), &[])?;
        assert_eq!(map1, map2);
        assert_eq!(map1.files_scanned, 3);
        assert_eq!(map1.degraded_files, vec!["broken.sn".to_owned()]);
        assert_eq!(map1.symbols.len(), 4);

        let seeded = build_repo_map(std::slice::from_ref(&dir), std::slice::from_ref(&leaf))?;
        let top = seeded
            .symbols
            .first()
            .ok_or_else(|| "expected at least one symbol".to_owned())?;
        assert_eq!(top.file, "leaf.sn");

        let capped = render_repo_map_text(&map1, 45);
        assert!(guide::estimate_token_count(&capped) <= 45, "got:\n{capped}");
        assert!(capped.contains("# omitted_symbols:"));

        let json = render_repo_map_json(&map1, 0);
        assert!(json.contains("\"schema_version\":1"));
        assert!(json.contains("\"omitted_symbols\":0"));
        assert!(json.contains("\"degraded_files\":[\"broken.sn\"]"));

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn repo_map_rejects_top_level_symlinks_and_skips_nested_symlinks_and_loops()
    -> Result<(), String> {
        use std::os::unix::fs::symlink;

        let dir = unique_dir("symlink");
        let root = dir.join("proj");
        let sub = root.join("sub");
        let outside = dir.join("outside");
        fs::create_dir_all(&sub).map_err(|e| e.to_string())?;
        fs::create_dir_all(&outside).map_err(|e| e.to_string())?;

        let real_sn = root.join("real.sn");
        fs::write(&real_sn, "pub fn real_fn() -> U64 ! {} { 1 }\n").map_err(|e| e.to_string())?;
        let secret_sn = outside.join("secret.sn");
        fs::write(&secret_sn, "pub fn leaked_fn() -> U64 ! {} { 2 }\n")
            .map_err(|e| e.to_string())?;

        let top_link_dir = dir.join("link_proj");
        symlink(&root, &top_link_dir).map_err(|e| e.to_string())?;
        assert!(build_repo_map(std::slice::from_ref(&top_link_dir), &[]).is_err());
        assert!(build_repo_map(&[top_link_dir.join("sub")], &[]).is_err());
        assert!(build_repo_map(&[top_link_dir.join("real.sn")], &[]).is_err());
        fs::write(root.join("sn.toml"), "[package]\nname = \"p\"\n").map_err(|e| e.to_string())?;
        assert!(build_repo_map(&[top_link_dir.join("sn.toml")], &[]).is_err());

        let top_link_file = dir.join("link_real.sn");
        symlink(&real_sn, &top_link_file).map_err(|e| e.to_string())?;
        assert!(build_repo_map(&[top_link_file], &[]).is_err());

        symlink(&secret_sn, root.join("ext.sn")).map_err(|e| e.to_string())?;
        symlink(&root, sub.join("loop")).map_err(|e| e.to_string())?;

        let map = build_repo_map(&[root], &[])?;
        assert_eq!(map.files_scanned, 1);
        assert_eq!(map.symbols.len(), 1);
        assert_eq!(map.symbols[0].name, "real_fn");

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn repo_map_scrubs_secrets_in_filenames_and_degraded_files() -> Result<(), String> {
        let dir = unique_dir("scrub");
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let good = dir.join("sk_live_canary99.sn");
        let broken = dir.join("sk_live_badcanary77.sn");
        fs::write(&good, "pub fn ok_fn() -> U64 ! {} { 1 }\n").map_err(|e| e.to_string())?;
        fs::write(&broken, "pub fn bad( -> U64 {\n").map_err(|e| e.to_string())?;

        let map = build_repo_map(std::slice::from_ref(&dir), &[])?;
        let text = render_repo_map_text(&map, 0);
        let json = render_repo_map_json(&map, 0);

        assert!(!text.contains("canary99"), "text leaked filename: {text}");
        assert!(text.contains("[REDACTED:K-INV-12]"), "got text: {text}");
        assert!(!json.contains("canary99"), "json leaked filename: {json}");
        assert!(
            !json.contains("badcanary77"),
            "json leaked degraded: {json}"
        );
        assert!(json.contains("[REDACTED:K-INV-12]"), "got json: {json}");

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn repo_map_strips_controls_bidi_tags_and_catches_obfuscated_secrets() {
        let map = RepoMap {
            files_scanned: 1,
            degraded_files: vec![
                "sk_\u{200B}live_hidden99.sn\x1b[31m\n\u{202E}\u{E0001}".to_owned(),
            ],
            types: Vec::new(),
            symbols: vec![RepoSymbol {
                file: "a\x1b[31m\n\u{202E}\u{E0001}.sn".to_owned(),
                fn_index: 0,
                handle: "@fn:0".to_owned(),
                name: "ok".to_owned(),
                is_pub: true,
                signature: "pub fn ok() -> U64 ! {} sk_\u{200B}live_hidden99".to_owned(),
                effects: Vec::new(),
                callees: Vec::new(),
                dep_env_hash: "ab".to_owned(),
                score: 1,
            }],
        };
        let text = render_repo_map_text(&map, 0);
        let json = render_repo_map_json(&map, 0);
        for rendered in [&text, &json] {
            assert!(!rendered.contains('\x1b'), "raw ESC in: {rendered}");
            assert!(!rendered.contains('\u{202E}'), "raw BiDi in: {rendered}");
            assert!(!rendered.contains('\u{E0001}'), "raw Tag in: {rendered}");
            assert!(
                !rendered.contains("hidden99"),
                "leaked secret in: {rendered}"
            );
            assert!(
                rendered.contains("[REDACTED:K-INV-12]"),
                "missing redact in: {rendered}"
            );
        }
    }

    #[test]
    fn json_escape_handles_del_c1_bidi_and_unicode_tag_chars() {
        let escaped = inspect::json_escape(
            "a\u{0008}\u{000C}\u{007F}\u{0085}\u{200B}\u{2028}\u{2029}\u{202E}\u{FEFF}\u{E0001}b",
        );
        assert_eq!(
            escaped,
            "a\\u0008\\u000c\\u007f\\u0085\\u200b\\u2028\\u2029\\u202e\\ufeff\\udb40\\udc01b"
        );
    }

    #[test]
    fn walk_dir_sn_capped_bounds_non_sn_entries() -> Result<(), String> {
        let dir = unique_dir("walk-cap");
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        for idx in 0..5 {
            fs::write(dir.join(format!("noise_{idx}.txt")), "x").map_err(|e| e.to_string())?;
        }
        let mut out = Vec::new();
        let mut visited = 0usize;
        assert!(walk_dir_sn_capped(&dir, 0, 5, &mut visited, &mut out).is_ok());
        assert_eq!(visited, 5);
        assert!(out.is_empty());

        let mut out_over = Vec::new();
        let mut visited_over = 0usize;
        let err = walk_dir_sn_capped(&dir, 0, 4, &mut visited_over, &mut out_over);
        assert!(err.is_err());
        assert!(
            err.err()
                .is_some_and(|msg| msg.contains("exceeded maximum (4)"))
        );

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn repo_map_strips_ansi_c1_parameters_and_redacts_escape_split_secrets() {
        let map = RepoMap {
            files_scanned: 1,
            degraded_files: vec![
                "d\x1b[31m\x1b]0;title\x07\u{009B}31m\u{009D}0;title\u{009C}.sn".to_owned(),
            ],
            types: Vec::new(),
            symbols: vec![RepoSymbol {
                file: "s\x1b[31m\x1b]0;title\x07\u{009B}31m\u{009D}0;title\u{009C}.sn".to_owned(),
                fn_index: 0,
                handle: "@fn:0".to_owned(),
                name: "ok".to_owned(),
                is_pub: true,
                signature: "SRX-PQC-\x1b[31mSK1:canary_ansi SRX-PQC-\x1b]0;title\x07SK1:canary_osc SRX-PQC-\u{009B}31mSK1:canary_c1".to_owned(),
                effects: Vec::new(),
                callees: Vec::new(),
                dep_env_hash: "ab".to_owned(),
                score: 1,
            }],
        };
        let text = render_repo_map_text(&map, 0);
        let json = render_repo_map_json(&map, 0);
        for rendered in [&text, &json] {
            assert!(!rendered.contains('\x1b'), "raw ESC in: {rendered}");
            assert!(!rendered.contains("[31m"), "CSI residue in: {rendered}");
            assert!(!rendered.contains("]0;title"), "OSC residue in: {rendered}");
            assert!(!rendered.contains("31m"), "C1 CSI residue in: {rendered}");
            assert!(
                !rendered.contains("0;title"),
                "C1 OSC residue in: {rendered}"
            );
            assert!(
                !rendered.contains("canary_ansi"),
                "leaked ANSI-split secret in: {rendered}"
            );
            assert!(
                !rendered.contains("canary_osc"),
                "leaked OSC-split secret in: {rendered}"
            );
            assert!(
                !rendered.contains("canary_c1"),
                "leaked C1-split secret in: {rendered}"
            );
            assert!(
                rendered.matches("[REDACTED:K-INV-12]").count() >= 3,
                "expected 3 redactions in: {rendered}"
            );
        }
        for sample in [
            "\u{009B}SRX-PQC-SK1:rmap_csi",
            "\x1b[AKIA1234567890ABCDEF",
            "\x1bSRX-PQC-SK1:rmap_esc",
        ] {
            assert_eq!(scrub_and_sanitize_text(sample), "[REDACTED:K-INV-12]");
        }
    }
}
