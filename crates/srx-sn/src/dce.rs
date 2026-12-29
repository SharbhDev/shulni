//! Shared IR dead-code elimination (`DCE`) pass for `Backend Tier 1` (ISO C11) and
//! `Backend Tier 2` (`wasm32` / `WASI 0.3`).
//!
//! Prunes unreachable functions, externs, constants, structs, enums, and dependency edges
//! from an explicit set of export root functions (`--export-roots`), while marking only
//! the requested root functions as `is_pub = true`.

use crate::frontend::{Diagnostic, Expr, FixKind, Span, Stmt, Ty};
use crate::ir::{IrTy, ModuleIr};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// Diagnostic code emitted when an explicit `--export-roots` entry is missing from `ModuleIr`.
pub const DIAG_DCE_UNKNOWN_ROOT: &str = crate::catalog::DIAG_SN_DCE_UNKNOWN_ROOT;

/// Diagnostic code emitted when `--strip-export-prefix` produces an empty, reserved, or duplicate WASM export name.
pub const DIAG_DCE_EXPORT_COLLISION: &str = crate::catalog::DIAG_SN_DCE_EXPORT_COLLISION;

/// Maximum number of explicit export root function names accepted by DCE.
pub const MAX_EXPORT_ROOTS: usize = 4_096;

/// Maximum UTF-8 byte length of a single export root function name.
pub const MAX_EXPORT_ROOT_NAME_BYTES: usize = 256;

/// Maximum UTF-8 byte length of a `--strip-export-prefix` value.
pub const MAX_EXPORT_PREFIX_BYTES: usize = 128;

/// Validates a `--strip-export-prefix` value (non-empty ASCII identifier/underscore prefix).
pub fn parse_strip_export_prefix(raw: &str) -> Result<String, String> {
    if raw.is_empty() {
        return Err("--strip-export-prefix requires a non-empty prefix.".to_owned());
    }
    if raw.len() > MAX_EXPORT_PREFIX_BYTES {
        return Err(format!(
            "--strip-export-prefix exceeds maximum length ({MAX_EXPORT_PREFIX_BYTES} bytes)."
        ));
    }
    if raw.chars().any(|c| {
        c.is_control()
            || crate::backend_common::is_bidi_or_invisible(c)
            || c.is_whitespace()
            || !(c.is_ascii_alphanumeric() || c == '_')
    }) {
        return Err(
            "--strip-export-prefix must contain only ASCII alphanumeric or '_' characters."
                .to_owned(),
        );
    }
    Ok(raw.to_owned())
}

fn sanitize_root_for_diag(raw: &str) -> String {
    let cleaned: String = crate::inspect::scrub_and_strip_terminal_escapes(raw)
        .chars()
        .filter(|&ch| ch != '\n' && ch != '\t')
        .collect();
    let mut end = cleaned.len().min(MAX_EXPORT_ROOT_NAME_BYTES);
    while end > 0 && !cleaned.is_char_boundary(end) {
        end -= 1;
    }
    cleaned[..end].to_owned()
}

/// Parses a comma-separated `--export-roots` flag value, rejecting empty, oversized,
/// control, invisible, or whitespace tokens, and deduplicating in first-seen order.
pub fn parse_export_roots(raw: &str) -> Result<Vec<String>, String> {
    if raw.trim().is_empty() {
        return Err("--export-roots requires at least one function name.".to_owned());
    }
    let mut out = Vec::new();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    for part in raw.split(',') {
        let name = part.trim();
        if name.is_empty() {
            return Err("--export-roots contains an empty function name.".to_owned());
        }
        if name.len() > MAX_EXPORT_ROOT_NAME_BYTES {
            return Err("--export-roots contains an overlong function name.".to_owned());
        }
        if name.chars().any(|c| {
            c.is_control() || crate::backend_common::is_bidi_or_invisible(c) || c.is_whitespace()
        }) {
            return Err(
                "--export-roots contains disallowed control or whitespace characters.".to_owned(),
            );
        }
        if seen.insert(name.to_owned()) {
            if out.len() >= MAX_EXPORT_ROOTS {
                return Err("--export-roots exceeds maximum root count.".to_owned());
            }
            out.push(name.to_owned());
        }
    }
    Ok(out)
}

/// Prunes unreachable functions, externs, constants, structs, and enums from `module`.
///
/// When `roots` is empty, returns a clone of `module` unchanged.
/// Otherwise validates every root exists in `module.functions`, keeps transitively
/// reachable items in declaration order, and sets `is_pub = true` only on root functions.
pub fn prune_unreachable_from_roots(
    module: &ModuleIr,
    roots: &[String],
) -> Result<ModuleIr, Vec<Diagnostic>> {
    if roots.is_empty() {
        return Ok(module.clone());
    }
    if roots.len() > MAX_EXPORT_ROOTS {
        return Err(vec![Diagnostic {
            code: DIAG_DCE_UNKNOWN_ROOT.to_owned(),
            file: module.module_path.clone(),
            span: Span::single(1, 1),
            fn_name: String::new(),
            message: format!("Export roots count exceeds maximum ({MAX_EXPORT_ROOTS})."),
            fix_kind: FixKind::ContractChange,
            delta: String::new(),
        }]);
    }

    let fn_names: BTreeMap<&str, usize> = module
        .functions
        .iter()
        .enumerate()
        .map(|(idx, f)| (f.name.as_str(), idx))
        .collect();
    let extern_map: BTreeMap<&str, usize> = module
        .externs
        .iter()
        .enumerate()
        .map(|(idx, e)| (e.name.as_str(), idx))
        .collect();
    let const_map: BTreeMap<&str, usize> = module
        .consts
        .iter()
        .enumerate()
        .map(|(idx, c)| (c.name.as_str(), idx))
        .collect();
    let struct_map: BTreeMap<&str, usize> = module
        .structs
        .iter()
        .enumerate()
        .map(|(idx, s)| (s.name.as_str(), idx))
        .collect();
    let enum_map: BTreeMap<&str, usize> = module
        .enums
        .iter()
        .enumerate()
        .map(|(idx, e)| (e.name.as_str(), idx))
        .collect();

    let mut variant_to_enum: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for en in &module.enums {
        for v in &en.variants {
            variant_to_enum
                .entry(v.name.as_str())
                .or_default()
                .push(en.name.as_str());
        }
    }

    let mut root_set: BTreeSet<String> = BTreeSet::new();
    let mut errs = Vec::new();
    for raw in roots {
        let name = raw.trim();
        if name.is_empty() {
            errs.push(Diagnostic {
                code: DIAG_DCE_UNKNOWN_ROOT.to_owned(),
                file: module.module_path.clone(),
                span: Span::single(1, 1),
                fn_name: String::new(),
                message: "Export root function name must not be empty.".to_owned(),
                fix_kind: FixKind::ContractChange,
                delta: String::new(),
            });
        } else if name.len() > MAX_EXPORT_ROOT_NAME_BYTES
            || name.chars().any(|c| {
                c.is_control()
                    || crate::backend_common::is_bidi_or_invisible(c)
                    || c.is_whitespace()
            })
        {
            let safe = sanitize_root_for_diag(name);
            errs.push(Diagnostic {
                code: DIAG_DCE_UNKNOWN_ROOT.to_owned(),
                file: module.module_path.clone(),
                span: Span::single(1, 1),
                fn_name: safe.clone(),
                message: format!(
                    "Export root function '{safe}' contains disallowed characters or exceeds length cap."
                ),
                fix_kind: FixKind::ContractChange,
                delta: String::new(),
            });
        } else if !fn_names.contains_key(name) {
            let safe = sanitize_root_for_diag(name);
            errs.push(Diagnostic {
                code: DIAG_DCE_UNKNOWN_ROOT.to_owned(),
                file: module.module_path.clone(),
                span: Span::single(1, 1),
                fn_name: safe.clone(),
                message: format!("Export root function '{safe}' not found in module."),
                fix_kind: FixKind::ContractChange,
                delta: String::new(),
            });
        } else {
            root_set.insert(name.to_owned());
        }
    }
    if !errs.is_empty() {
        return Err(errs);
    }

    // Build dependency adjacency from module.dep_edges for fast traversal.
    let mut edge_map: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for (caller, callee) in &module.dep_edges {
        edge_map
            .entry(caller.as_str())
            .or_default()
            .push(callee.as_str());
    }

    let mut kept_fns: BTreeSet<String> = BTreeSet::new();
    let mut kept_externs: BTreeSet<String> = BTreeSet::new();
    let mut kept_consts: BTreeSet<String> = BTreeSet::new();
    let mut kept_structs: BTreeSet<String> = BTreeSet::new();
    let mut kept_enums: BTreeSet<String> = BTreeSet::new();

    let mut fn_queue: VecDeque<String> = root_set.iter().cloned().collect();
    for r in &root_set {
        kept_fns.insert(r.clone());
    }

    let mut collector = RefCollector {
        fn_names: &fn_names,
        extern_map: &extern_map,
        const_map: &const_map,
        struct_map: &struct_map,
        enum_map: &enum_map,
        variant_to_enum: &variant_to_enum,
        kept_fns: &mut kept_fns,
        kept_externs: &mut kept_externs,
        kept_consts: &mut kept_consts,
        kept_structs: &mut kept_structs,
        kept_enums: &mut kept_enums,
        fn_queue: &mut fn_queue,
        extern_queue: VecDeque::new(),
        const_queue: VecDeque::new(),
        struct_queue: VecDeque::new(),
        enum_queue: VecDeque::new(),
    };

    // Unified fixed-point expansion across functions, externs, constants, structs, and enums.
    loop {
        let mut progressed = false;
        while let Some(fn_name) = collector.fn_queue.pop_front() {
            progressed = true;
            let Some(&idx) = fn_names.get(fn_name.as_str()) else {
                continue;
            };
            let f = &module.functions[idx];
            for (_, ty, _) in &f.params {
                collector.visit_ir_ty(ty);
            }
            collector.visit_ir_ty(&f.ret_ty);
            for slot in &f.frame_layout.live_slots {
                collector.visit_ir_ty(&slot.ty);
            }
            for yp in &f.frame_layout.yield_points {
                collector.record_callee(&yp.callee);
            }
            for c in &f.contracts {
                collector.visit_expr(&c.expr);
                if let Some(ref fb) = c.fallback {
                    collector.visit_expr(fb);
                }
            }
            collector.visit_stmts(&f.body);
            for callee in &f.body_callees {
                collector.record_callee(callee);
            }
            if let Some(callees) = edge_map.get(fn_name.as_str()) {
                for callee in callees {
                    collector.record_callee(callee);
                }
            }
        }
        while let Some(ex_name) = collector.extern_queue.pop_front() {
            progressed = true;
            if let Some(&idx) = extern_map.get(ex_name.as_str()) {
                let ex = &module.externs[idx];
                for (_, ty) in &ex.params {
                    collector.visit_ir_ty(ty);
                }
                collector.visit_ir_ty(&ex.ret_ty);
            }
        }
        while let Some(cname) = collector.const_queue.pop_front() {
            progressed = true;
            if let Some(&idx) = const_map.get(cname.as_str()) {
                let c = &module.consts[idx];
                collector.visit_ir_ty(&c.ty);
                collector.visit_expr(&c.value);
            }
        }
        while let Some(sname) = collector.struct_queue.pop_front() {
            progressed = true;
            if let Some(&idx) = struct_map.get(sname.as_str()) {
                let s = &module.structs[idx];
                for field in &s.fields {
                    collector.visit_ir_ty(&field.ty);
                }
            }
        }
        while let Some(ename) = collector.enum_queue.pop_front() {
            progressed = true;
            if let Some(&idx) = enum_map.get(ename.as_str()) {
                let en = &module.enums[idx];
                for v in &en.variants {
                    if let Some(ref payload) = v.payload {
                        collector.visit_ir_ty(payload);
                    }
                }
            }
        }
        if !progressed {
            break;
        }
    }

    let mut pruned = module.clone();
    pruned.functions = module
        .functions
        .iter()
        .filter(|f| kept_fns.contains(&f.name))
        .cloned()
        .map(|mut f| {
            f.is_pub = root_set.contains(&f.name);
            f
        })
        .collect();
    pruned.externs = module
        .externs
        .iter()
        .filter(|e| kept_externs.contains(&e.name))
        .cloned()
        .collect();
    pruned.extern_effects = module
        .extern_effects
        .iter()
        .filter(|(k, _)| kept_externs.contains(*k))
        .map(|(k, v)| (k.clone(), *v))
        .collect();
    pruned.consts = module
        .consts
        .iter()
        .filter(|c| kept_consts.contains(&c.name))
        .cloned()
        .collect();
    pruned.structs = module
        .structs
        .iter()
        .filter(|s| kept_structs.contains(&s.name))
        .cloned()
        .collect();
    pruned.enums = module
        .enums
        .iter()
        .filter(|e| kept_enums.contains(&e.name))
        .cloned()
        .collect();
    pruned.dep_edges = module
        .dep_edges
        .iter()
        .filter(|(caller, callee)| {
            (kept_fns.contains(caller) || kept_externs.contains(caller))
                && (kept_fns.contains(callee) || kept_externs.contains(callee))
        })
        .cloned()
        .collect();
    pruned.no_trap_fns = pruned
        .functions
        .iter()
        .filter(|f| f.attrs.is_no_trap)
        .count();
    pruned.requires_guard_fns = pruned
        .functions
        .iter()
        .filter(|f| {
            f.contracts
                .iter()
                .any(|c| c.kind == crate::ir::ContractKind::Requires)
        })
        .count();

    Ok(pruned)
}

struct RefCollector<'a> {
    fn_names: &'a BTreeMap<&'a str, usize>,
    extern_map: &'a BTreeMap<&'a str, usize>,
    const_map: &'a BTreeMap<&'a str, usize>,
    struct_map: &'a BTreeMap<&'a str, usize>,
    enum_map: &'a BTreeMap<&'a str, usize>,
    variant_to_enum: &'a BTreeMap<&'a str, Vec<&'a str>>,
    kept_fns: &'a mut BTreeSet<String>,
    kept_externs: &'a mut BTreeSet<String>,
    kept_consts: &'a mut BTreeSet<String>,
    kept_structs: &'a mut BTreeSet<String>,
    kept_enums: &'a mut BTreeSet<String>,
    fn_queue: &'a mut VecDeque<String>,
    extern_queue: VecDeque<String>,
    const_queue: VecDeque<String>,
    struct_queue: VecDeque<String>,
    enum_queue: VecDeque<String>,
}

impl RefCollector<'_> {
    fn record_callee(&mut self, name: &str) {
        if self.fn_names.contains_key(name) && self.kept_fns.insert(name.to_owned()) {
            self.fn_queue.push_back(name.to_owned());
        }
        if self.extern_map.contains_key(name) && self.kept_externs.insert(name.to_owned()) {
            self.extern_queue.push_back(name.to_owned());
        }
    }

    fn record_type_or_variant(&mut self, name: &str) {
        if self.struct_map.contains_key(name) && self.kept_structs.insert(name.to_owned()) {
            self.struct_queue.push_back(name.to_owned());
        }
        if self.enum_map.contains_key(name) && self.kept_enums.insert(name.to_owned()) {
            self.enum_queue.push_back(name.to_owned());
        }
        if self.const_map.contains_key(name) && self.kept_consts.insert(name.to_owned()) {
            self.const_queue.push_back(name.to_owned());
        }
        if let Some(owners) = self.variant_to_enum.get(name) {
            for owner in owners {
                if self.kept_enums.insert((*owner).to_owned()) {
                    self.enum_queue.push_back((*owner).to_owned());
                }
            }
        }
        if let Some((prefix, _)) = name.rsplit_once("::") {
            self.record_type_or_variant(prefix);
        }
    }

    fn visit_ir_ty(&mut self, ty: &IrTy) {
        match ty {
            IrTy::Unit
            | IrTy::Bool
            | IrTy::U8
            | IrTy::U16
            | IrTy::U32
            | IrTy::U64
            | IrTy::I8
            | IrTy::I16
            | IrTy::I32
            | IrTy::I64
            | IrTy::F32
            | IrTy::F64
            | IrTy::Str
            | IrTy::Bytes
            | IrTy::SecretHandle
            | IrTy::LockGuard => {}
            IrTy::Handle(inner)
            | IrTy::Ref { inner, .. }
            | IrTy::Option(inner)
            | IrTy::Array(inner, _) => self.visit_ir_ty(inner),
            IrTy::Result(ok, err) => {
                self.visit_ir_ty(ok);
                self.visit_ir_ty(err);
            }
            IrTy::Named(n) => self.record_type_or_variant(n),
        }
    }

    fn visit_surface_ty(&mut self, ty: &Ty) {
        match ty {
            Ty::Named(n) => self.record_type_or_variant(n),
            Ty::Generic(n, args) => {
                self.record_type_or_variant(n);
                for arg in args {
                    self.visit_surface_ty(arg);
                }
            }
            Ty::Array(inner, _) => self.visit_surface_ty(inner),
            Ty::ArrayParam(inner, param) => {
                self.visit_surface_ty(inner);
                self.record_type_or_variant(param);
            }
            Ty::ConstInt(_) => {}
            Ty::Ref { inner, .. } => self.visit_surface_ty(inner),
        }
    }

    fn visit_stmts(&mut self, stmts: &[Stmt]) {
        for stmt in stmts {
            match stmt {
                Stmt::Let { ty, value, .. } => {
                    if let Some(t) = ty {
                        self.visit_surface_ty(t);
                    }
                    self.visit_expr(value);
                }
                Stmt::Assign { value, .. } => self.visit_expr(value),
                Stmt::IndexAssign { index, value, .. } => {
                    self.visit_expr(index);
                    self.visit_expr(value);
                }
                Stmt::While { cond, body, .. } => {
                    self.visit_expr(cond);
                    self.visit_stmts(body);
                }
                Stmt::ForRange {
                    start, end, body, ..
                } => {
                    self.visit_expr(start);
                    self.visit_expr(end);
                    self.visit_stmts(body);
                }
                Stmt::Return { value, .. } => {
                    if let Some(v) = value {
                        self.visit_expr(v);
                    }
                }
                Stmt::Break(_) | Stmt::Continue(_) => {}
                Stmt::Expr(expr) => self.visit_expr(expr),
            }
        }
    }

    fn visit_expr(&mut self, expr: &Expr) {
        match expr {
            Expr::Int(_, _) | Expr::Bool(_, _) | Expr::Str(_, _) => {}
            Expr::Ident(name, _) => {
                self.record_type_or_variant(name);
            }
            Expr::Call {
                callee,
                type_args,
                args,
                ..
            } => {
                self.record_callee(callee);
                self.record_type_or_variant(callee);
                for ta in type_args {
                    self.visit_surface_ty(ta);
                }
                for arg in args {
                    self.visit_expr(arg);
                }
            }
            Expr::MethodCall {
                receiver,
                method,
                args,
                ..
            } => {
                self.visit_expr(receiver);
                self.record_callee(method);
                for arg in args {
                    self.visit_expr(arg);
                }
            }
            Expr::Field { target, .. } => self.visit_expr(target),
            Expr::Index { target, index, .. } => {
                self.visit_expr(target);
                self.visit_expr(index);
            }
            Expr::ArrayLit(elems, _) => {
                for elem in elems {
                    self.visit_expr(elem);
                }
            }
            Expr::ArrayRepeat {
                value, len_param, ..
            } => {
                self.visit_expr(value);
                if let Some(p) = len_param {
                    self.record_type_or_variant(p);
                }
            }
            Expr::StructLit {
                name,
                type_args,
                fields,
                ..
            } => {
                self.record_type_or_variant(name);
                for ta in type_args {
                    self.visit_surface_ty(ta);
                }
                for (_, val) in fields {
                    self.visit_expr(val);
                }
            }
            Expr::Bin { lhs, rhs, .. } => {
                self.visit_expr(lhs);
                self.visit_expr(rhs);
            }
            Expr::Unary { expr: inner, .. }
            | Expr::Borrow { target: inner, .. }
            | Expr::Try(inner, _) => self.visit_expr(inner),
            Expr::If {
                cond,
                then_body,
                else_body,
                ..
            } => {
                self.visit_expr(cond);
                self.visit_stmts(then_body);
                self.visit_stmts(else_body);
            }
            Expr::Loop { body, .. } => self.visit_stmts(body),
            Expr::Match {
                scrutinee, arms, ..
            } => {
                self.visit_expr(scrutinee);
                for arm in arms {
                    self.record_type_or_variant(&arm.pat);
                    self.visit_expr(&arm.expr);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::check_source;

    #[test]
    fn empty_roots_returns_module_unchanged() {
        let src = "pub fn a() -> U32 ! {} { 1 }\npub fn b() -> U32 ! {} { 2 }\n";
        let ir = match check_source("dce_noop.sn", src) {
            Ok(ir) => ir,
            Err(e) => panic!("check failed: {e:?}"),
        };
        let out = match prune_unreachable_from_roots(&ir, &[]) {
            Ok(out) => out,
            Err(e) => panic!("dce failed: {e:?}"),
        };
        assert_eq!(out.functions.len(), 2);
        assert!(out.functions.iter().all(|f| f.is_pub));
    }

    #[test]
    fn prunes_unreachable_items_and_keeps_transitive_deps() {
        let src = "\
const KEEP_K: U32 = 42
const DROP_K: U32 = 99
pub struct KeepBox { val: U32 }
pub struct DropBox { val: U32 }
pub enum KeepTag { TagA, TagB }
pub enum DropTag { TagX }

pub fn keep_helper(x: U32) -> U32 ! {} {
    x + KEEP_K
}

pub fn keep_root(t: KeepTag) -> KeepBox ! {} {
    let base: U32 = match t {
        KeepTag::TagA => 1,
        KeepTag::TagB => 2,
    }
    KeepBox { val: keep_helper(base) }
}

pub fn drop_root(d: DropTag) -> DropBox ! {} {
    let n: U32 = match d {
        DropTag::TagX => DROP_K,
    }
    DropBox { val: n }
}
";
        let ir = match check_source("dce_prune.sn", src) {
            Ok(ir) => ir,
            Err(e) => panic!("check failed: {e:?}"),
        };
        let pruned = match prune_unreachable_from_roots(&ir, &["keep_root".to_owned()]) {
            Ok(p) => p,
            Err(e) => panic!("dce failed: {e:?}"),
        };

        let fn_map: BTreeMap<&str, bool> = pruned
            .functions
            .iter()
            .map(|f| (f.name.as_str(), f.is_pub))
            .collect();
        assert_eq!(fn_map.len(), 2);
        assert_eq!(fn_map.get("keep_root"), Some(&true));
        assert_eq!(fn_map.get("keep_helper"), Some(&false));

        assert_eq!(pruned.consts.len(), 1);
        assert_eq!(pruned.consts[0].name, "KEEP_K");
        assert_eq!(pruned.structs.len(), 1);
        assert_eq!(pruned.structs[0].name, "KeepBox");
        assert_eq!(pruned.enums.len(), 1);
        assert_eq!(pruned.enums[0].name, "KeepTag");
    }

    #[test]
    fn unknown_root_fails_closed() {
        let src = "pub fn a() -> U32 ! {} { 1 }\n";
        let ir = match check_source("dce_missing.sn", src) {
            Ok(ir) => ir,
            Err(e) => panic!("check failed: {e:?}"),
        };
        let err = prune_unreachable_from_roots(&ir, &["missing_fn".to_owned()]);
        assert!(err.is_err());
        if let Err(diags) = err {
            assert_eq!(diags[0].code, DIAG_DCE_UNKNOWN_ROOT);
        }
    }

    #[test]
    fn parse_export_roots_rejects_bidi_tags_whitespace_overlong_and_dedups() {
        for bad in ["fn\u{00AD}a", "fn\u{061C}a", "fn\u{E0001}a", "a b", "a\tb"] {
            assert!(
                parse_export_roots(bad).is_err(),
                "expected error for {bad:?}"
            );
        }
        let overlong = "a".repeat(MAX_EXPORT_ROOT_NAME_BYTES + 1);
        assert!(parse_export_roots(&overlong).is_err());

        let too_many = (0..=MAX_EXPORT_ROOTS)
            .map(|i| format!("r{i}"))
            .collect::<Vec<_>>()
            .join(",");
        assert!(parse_export_roots(&too_many).is_err());

        assert_eq!(
            parse_export_roots("a, b, a"),
            Ok(vec!["a".to_owned(), "b".to_owned()])
        );
    }

    #[test]
    fn prune_fails_closed_on_whitespace_roots_and_sanitizes_diagnostics() {
        let src = "pub fn a() -> U32 ! {} { 1 }\n";
        let ir = match check_source("dce_ws.sn", src) {
            Ok(ir) => ir,
            Err(e) => panic!("check failed: {e:?}"),
        };
        assert!(prune_unreachable_from_roots(&ir, &["   ".to_owned()]).is_err());

        let bad_root = "\x1b[31m\u{202E}\u{E0001}missing".to_owned();
        let err = prune_unreachable_from_roots(&ir, &[bad_root]);
        let Err(diags) = err else {
            panic!("expected error for control/bidi root");
        };
        assert_eq!(diags[0].code, DIAG_DCE_UNKNOWN_ROOT);
        for field in [&diags[0].fn_name, &diags[0].message] {
            assert!(!field.contains('\x1b'), "ESC leaked in {field:?}");
            assert!(!field.contains('\u{202E}'), "RLO leaked in {field:?}");
            assert!(!field.contains('\u{E0001}'), "tag leaked in {field:?}");
        }
    }

    #[test]
    fn prune_retains_fn_and_extern_referenced_from_kept_const_initializer() {
        let src = "\
const KEEP_C: U32 = 1
pub struct ExtArg { val: U32 }
extern fn host_ext(arg: ExtArg) -> U32 ! {}
pub fn helper_from_const() -> U32 ! {} {
    host_ext(ExtArg { val: 7 })
}
pub fn root_fn() -> U32 ! {} {
    KEEP_C
}
pub fn drop_fn() -> U32 ! {} {
    99
}
";
        let mut ir = match check_source("dce_const_fixpoint.sn", src) {
            Ok(ir) => ir,
            Err(e) => panic!("check failed: {e:?}"),
        };
        let Some(c) = ir.consts.iter_mut().find(|c| c.name == "KEEP_C") else {
            panic!("missing KEEP_C");
        };
        c.value = Expr::Call {
            callee: "helper_from_const".to_owned(),
            type_args: Vec::new(),
            args: Vec::new(),
            span: Span::single(1, 1),
        };

        let pruned = match prune_unreachable_from_roots(&ir, &["root_fn".to_owned()]) {
            Ok(p) => p,
            Err(e) => panic!("dce failed: {e:?}"),
        };
        let kept_fns: BTreeSet<&str> = pruned.functions.iter().map(|f| f.name.as_str()).collect();
        assert!(kept_fns.contains("root_fn"));
        assert!(kept_fns.contains("helper_from_const"));
        assert!(!kept_fns.contains("drop_fn"));
        assert!(pruned.externs.iter().any(|e| e.name == "host_ext"));
        assert!(pruned.structs.iter().any(|s| s.name == "ExtArg"));
    }

    #[test]
    fn parse_strip_export_prefix_accepts_ident_and_rejects_bad_inputs() {
        assert_eq!(
            parse_strip_export_prefix("studio_wasm__"),
            Ok("studio_wasm__".to_owned())
        );
        let oversized = "a".repeat(MAX_EXPORT_PREFIX_BYTES + 1);
        for bad in ["", "a b", "foo-bar", "foo/bar", "bad\u{202E}", &oversized] {
            assert!(
                parse_strip_export_prefix(bad).is_err(),
                "expected error for {bad:?}"
            );
        }
        for sample in [
            "\u{009B}SRX-PQC-SK1:dce_csi",
            "\x1b[AKIA1234567890ABCDEF",
            "\x1bSRX-PQC-SK1:dce_esc",
        ] {
            assert_eq!(sanitize_root_for_diag(sample), "[REDACTED:K-INV-12]");
        }
    }
}
