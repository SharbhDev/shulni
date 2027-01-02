//! Zero-dependency `SMT-LIB 2.6` (`QF_BV`) obligation encoder for `Verify Lane V2` Phase 1.
//!
//! Default mode emits `.smt2` scripts only for obligations left `unknown` by `Verify Lane V1`.
//! No solver binary is required and `@crypto_leaf` / `Secret<T>` functions are skipped (`SN-INV-01`).

use crate::analyzer::{
    MutRefEnv, ObligationKind, ObligationStatus, analyze_function_with_summaries,
    build_module_summaries, build_path_expr, collect_call_arg_mut_roots, collect_expr_mutated,
    collect_mutated, eval_module_consts_info, expr_contains_break, expr_mentions_any_ident,
    is_opaque_secret_fn, is_vacuous_requires_v1, match_arm_binding_ty, match_is_exhaustive,
    path_is_mutated, stmts_contain_break, unwrap_ref_ty,
};
use crate::domain::{
    IntBuiltin, arith_int_ty, expr_to_path, int_builtin_ret_ty, is_int_ir_ty, is_int_literal_expr,
    is_signed_int_ir_ty, is_syntax_int_literal_expr, parse_int_builtin,
};
use crate::emitted::{bit_not_ty, bit_ty};
use crate::json_escape;
use crate::scrub::scrub_secret_text;
use srx_sn::frontend::{BinOp, Diagnostic, Expr, Span, Stmt, UnOp};
use srx_sn::ir::{ContractKind, FnIr, IrTy, ModuleIr, TargetProfile, span_key};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

const MAX_STRUCT_DEPTH: usize = 8;

/// One exported `SMT-LIB 2.6` (`QF_BV`) obligation query.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Smt2Obligation {
    pub fn_name: String,
    pub kind: ObligationKind,
    pub line: usize,
    pub col: usize,
    pub filename: String,
    pub script: String,
}

impl Smt2Obligation {
    /// Emits a single `K-INV-12`-scrubbed JSONL summary line.
    pub fn to_jsonl(&self) -> String {
        let safe_fn = scrub_secret_text(&self.fn_name).replace(['\n', '\r', '\t'], " ");
        let safe_file = scrub_secret_text(&self.filename).replace(['\n', '\r', '\t'], " ");
        format!(
            "{{\"fn\":\"{}\",\"kind\":\"{}\",\"line\":{},\"col\":{},\"file\":\"{}\"}}",
            json_escape(&safe_fn),
            self.kind.as_str(),
            self.line,
            self.col,
            json_escape(&safe_file),
        )
    }
}

/// Summary report produced by `emit-smt2`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Smt2EmitReport {
    pub obligations: Vec<Smt2Obligation>,
    pub skipped_secret_fns: usize,
    pub skipped_unsupported_obligations: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SmtSort {
    Bool,
    Bv { bits: u32, signed: bool },
}

impl SmtSort {
    fn from_ir_ty(ty: &IrTy) -> Option<Self> {
        match unwrap_ref_ty(ty) {
            IrTy::Bool => Some(Self::Bool),
            IrTy::U8 => Some(Self::Bv {
                bits: 8,
                signed: false,
            }),
            IrTy::I8 => Some(Self::Bv {
                bits: 8,
                signed: true,
            }),
            IrTy::U16 => Some(Self::Bv {
                bits: 16,
                signed: false,
            }),
            IrTy::I16 => Some(Self::Bv {
                bits: 16,
                signed: true,
            }),
            IrTy::U32 => Some(Self::Bv {
                bits: 32,
                signed: false,
            }),
            IrTy::I32 => Some(Self::Bv {
                bits: 32,
                signed: true,
            }),
            IrTy::U64 => Some(Self::Bv {
                bits: 64,
                signed: false,
            }),
            IrTy::I64 => Some(Self::Bv {
                bits: 64,
                signed: true,
            }),
            _ => None,
        }
    }

    fn to_ir_ty(self) -> Option<IrTy> {
        Some(match self {
            Self::Bool => IrTy::Bool,
            Self::Bv {
                bits: 8,
                signed: false,
            } => IrTy::U8,
            Self::Bv {
                bits: 8,
                signed: true,
            } => IrTy::I8,
            Self::Bv {
                bits: 16,
                signed: false,
            } => IrTy::U16,
            Self::Bv {
                bits: 16,
                signed: true,
            } => IrTy::I16,
            Self::Bv {
                bits: 32,
                signed: false,
            } => IrTy::U32,
            Self::Bv {
                bits: 32,
                signed: true,
            } => IrTy::I32,
            Self::Bv {
                bits: 64,
                signed: false,
            } => IrTy::U64,
            Self::Bv {
                bits: 64,
                signed: true,
            } => IrTy::I64,
            Self::Bv { .. } => return None,
        })
    }

    fn smt_type(self) -> String {
        match self {
            Self::Bool => "Bool".to_owned(),
            Self::Bv { bits, .. } => format!("(_ BitVec {bits})"),
        }
    }

    fn bits(self) -> Option<u32> {
        match self {
            Self::Bool => None,
            Self::Bv { bits, .. } => Some(bits),
        }
    }
}

#[derive(Clone, Debug)]
struct EncTerm {
    expr: String,
    sort: SmtSort,
    is_lit: Option<i128>,
}

#[derive(Clone, Debug)]
struct FnCtx {
    decls: Vec<String>,
    asserts: Vec<String>,
    trap_guards: Vec<String>,
    ssa: BTreeMap<String, (String, SmtSort)>,
    var_tys: BTreeMap<String, IrTy>,
    declared_syms: BTreeSet<String>,
    initial_syms: BTreeMap<String, String>,
    shadowed_names: BTreeSet<String>,
    next_ssa: u32,
    next_fresh: u32,
}

impl FnCtx {
    fn new() -> Self {
        Self {
            decls: Vec::new(),
            asserts: Vec::new(),
            trap_guards: Vec::new(),
            ssa: BTreeMap::new(),
            var_tys: BTreeMap::new(),
            declared_syms: BTreeSet::new(),
            initial_syms: BTreeMap::new(),
            shadowed_names: BTreeSet::new(),
            next_ssa: 0,
            next_fresh: 0,
        }
    }

    fn push_trap_guard(&mut self, guard: String) {
        if !self.trap_guards.contains(&guard) {
            self.trap_guards.push(guard);
        }
    }

    fn alloc_unique_sym(&mut self, base: String) -> String {
        if self.declared_syms.insert(base.clone()) {
            return base;
        }
        let mut n = 0u32;
        loop {
            let cand = format!("{base}__u{n}");
            if self.declared_syms.insert(cand.clone()) {
                return cand;
            }
            n = n.saturating_add(1);
        }
    }

    fn fresh_sym(&mut self, base: &str, sort: SmtSort) -> String {
        let idx = self.next_ssa;
        self.next_ssa = self.next_ssa.saturating_add(1);
        let sym = self.alloc_unique_sym(format!("{}__v{idx}", smt_ident(base)));
        self.decls
            .push(format!("(declare-const {sym} {})", sort.smt_type()));
        sym
    }

    fn fresh_anon(&mut self, prefix: &str, sort: SmtSort) -> String {
        let idx = self.next_fresh;
        self.next_fresh = self.next_fresh.saturating_add(1);
        let sym = self.alloc_unique_sym(format!("sn_{prefix}_{idx}"));
        self.decls
            .push(format!("(declare-const {sym} {})", sort.smt_type()));
        sym
    }

    fn declare_initial(&mut self, path: &str, sort: SmtSort) {
        let sym = self.alloc_unique_sym(smt_ident(path));
        self.decls
            .push(format!("(declare-const {sym} {})", sort.smt_type()));
        self.initial_syms.insert(path.to_owned(), sym.clone());
        self.ssa.insert(path.to_owned(), (sym, sort));
    }

    fn havoc_prefix(&mut self, prefix: &str) {
        let dot_prefix = format!("{prefix}.");
        let keys: Vec<(String, SmtSort)> = self
            .ssa
            .iter()
            .filter(|(k, _)| *k == prefix || k.starts_with(&dot_prefix))
            .map(|(k, (_, s))| (k.clone(), *s))
            .collect();
        for (k, sort) in keys {
            let sym = self.fresh_sym(&k, sort);
            self.ssa.insert(k, (sym, sort));
        }
    }

    fn remove_prefix(&mut self, prefix: &str) {
        let dot_prefix = format!("{prefix}.");
        self.ssa
            .retain(|k, _| *k != prefix && !k.starts_with(&dot_prefix));
        self.var_tys
            .retain(|k, _| *k != prefix && !k.starts_with(&dot_prefix));
    }
}

struct SmtEmitter<'a> {
    module: &'a ModuleIr,
    func: &'a FnIr,
    /// `&mut T` parameters and local `&mut` aliases that calls or writes can mutate through.
    mut_ref_env: MutRefEnv,
    consts: BTreeMap<String, i128>,
    definite_trap_consts: BTreeSet<String>,
    may_trap_consts: BTreeSet<String>,
    const_sorts: BTreeMap<String, SmtSort>,
    target_unknown: Option<BTreeSet<(&'static str, usize, usize)>>,
    obligations: Vec<Smt2Obligation>,
    trap_checks: Vec<Option<TrapReachabilityScripts>>,
    skipped_unsupported: usize,
    skipped_coords: BTreeSet<(&'static str, usize, usize)>,
    used_filenames: BTreeMap<String, usize>,
    initial_syms: BTreeMap<String, String>,
}

impl<'a> SmtEmitter<'a> {
    fn new(
        module: &'a ModuleIr,
        func: &'a FnIr,
        target_unknown: Option<BTreeSet<(&'static str, usize, usize)>>,
    ) -> Self {
        let const_info = eval_module_consts_info(module);
        let consts = const_info.values;
        let definite_trap_consts = const_info.definite_traps;
        let may_trap_consts = const_info.may_trap;
        let mut const_sorts = BTreeMap::new();
        for c in &module.consts {
            if let Some(sort) = SmtSort::from_ir_ty(&c.ty) {
                const_sorts.insert(c.name.clone(), sort);
            }
        }
        Self {
            module,
            func,
            mut_ref_env: MutRefEnv::from_fn(func),
            consts,
            definite_trap_consts,
            may_trap_consts,
            const_sorts,
            target_unknown,
            obligations: Vec::new(),
            trap_checks: Vec::new(),
            skipped_unsupported: 0,
            skipped_coords: BTreeSet::new(),
            used_filenames: BTreeMap::new(),
            initial_syms: BTreeMap::new(),
        }
    }

    fn record_skipped(&mut self, kind: ObligationKind, line: usize, col: usize) {
        self.skipped_unsupported = self.skipped_unsupported.saturating_add(1);
        self.skipped_coords.insert((kind.as_str(), line, col));
    }

    fn expr_has_mutation(&self, expr: &Expr) -> bool {
        let mut muts = BTreeSet::new();
        collect_expr_mutated(expr, &self.mut_ref_env, &mut muts);
        !muts.is_empty()
    }

    fn should_emit(&self, kind: ObligationKind, line: usize, col: usize) -> bool {
        match &self.target_unknown {
            None => true,
            Some(set) => set.contains(&(kind.as_str(), line, col)),
        }
    }

    fn unique_filename(&mut self, kind: ObligationKind, line: usize, col: usize) -> String {
        let base = format!(
            "{}__{}__L{}_C{}",
            sanitize_filename(&self.func.name),
            kind.as_str(),
            line,
            col
        );
        let count = self.used_filenames.entry(base.clone()).or_insert(0);
        let name = if *count == 0 {
            format!("{base}.smt2")
        } else {
            format!("{base}__{}.smt2", *count)
        };
        *count = count.saturating_add(1);
        name
    }

    fn emit_query(
        &mut self,
        ctx: &FnCtx,
        kind: ObligationKind,
        line: usize,
        col: usize,
        negated: &str,
    ) {
        if !self.should_emit(kind, line, col) {
            return;
        }
        let filename = self.unique_filename(kind, line, col);
        let safe_fn = scrub_secret_text(&self.func.name).replace(['\n', '\r'], " ");
        let mut script = String::new();
        script.push_str("; Shulni Verify Lane V2 (QF_BV) obligation export\n");
        script.push_str(&format!(
            "; fn: {safe_fn} | kind: {} | line: {line} col: {col}\n",
            kind.as_str()
        ));
        script.push_str("(set-logic QF_BV)\n");
        script.push_str("(set-option :produce-models true)\n");
        for decl in &ctx.decls {
            script.push_str(decl);
            script.push('\n');
        }
        for asrt in &ctx.asserts {
            script.push_str("(assert ");
            script.push_str(asrt);
            script.push_str(")\n");
        }
        if !ctx.trap_guards.is_empty() {
            script.push_str("; No-overflow trap guards\n");
            for guard in &ctx.trap_guards {
                script.push_str("(assert ");
                script.push_str(guard);
                script.push_str(")\n");
            }
        }
        script.push_str("; Negated obligation (unsat proves safety)\n");
        script.push_str("(assert ");
        script.push_str(negated);
        script.push_str(")\n");
        script.push_str("(check-sat)\n");
        script.push_str("(get-model)\n");

        let trap_check = if ctx.trap_guards.is_empty() {
            None
        } else {
            let mut base = String::new();
            base.push_str("(set-logic QF_BV)\n");
            for decl in &ctx.decls {
                base.push_str(decl);
                base.push('\n');
            }
            for asrt in &ctx.asserts {
                base.push_str("(assert ");
                base.push_str(asrt);
                base.push_str(")\n");
            }
            let mut non_trapping = base.clone();
            for guard in &ctx.trap_guards {
                non_trapping.push_str("(assert ");
                non_trapping.push_str(guard);
                non_trapping.push_str(")\n");
            }
            non_trapping.push_str("(check-sat)\n");
            base.push_str("(check-sat)\n");
            Some(TrapReachabilityScripts {
                non_trapping_sat: non_trapping,
                base_path_sat: base,
            })
        };

        self.obligations.push(Smt2Obligation {
            fn_name: self.func.name.clone(),
            kind,
            line,
            col,
            filename,
            script,
        });
        self.trap_checks.push(trap_check);
    }

    fn declare_ty(&self, ctx: &mut FnCtx, path: &str, ty: &IrTy, depth: usize) {
        if depth > MAX_STRUCT_DEPTH {
            return;
        }
        if depth == 0 {
            ctx.shadowed_names.insert(path.to_owned());
        }
        ctx.var_tys.insert(path.to_owned(), ty.clone());
        let inner = unwrap_ref_ty(ty);
        if let Some(sort) = SmtSort::from_ir_ty(inner) {
            ctx.declare_initial(path, sort);
            return;
        }
        match inner {
            IrTy::Handle(_) => {
                let u32_sort = SmtSort::Bv {
                    bits: 32,
                    signed: false,
                };
                ctx.declare_initial(&format!("{path}.__idx"), u32_sort);
                ctx.declare_initial(&format!("{path}.__gen"), u32_sort);
            }
            IrTy::Named(sname) => {
                if let Some(st) = self.module.structs.iter().find(|s| &s.name == sname) {
                    for f in &st.fields {
                        let fpath = format!("{path}.{}", f.name);
                        self.declare_ty(ctx, &fpath, &f.ty, depth + 1);
                    }
                }
            }
            _ => {}
        }
    }

    fn declare_fresh_ty(&self, ctx: &mut FnCtx, path: &str, ty: &IrTy, depth: usize) {
        if depth > MAX_STRUCT_DEPTH {
            return;
        }
        if depth == 0 {
            ctx.shadowed_names.insert(path.to_owned());
        }
        ctx.var_tys.insert(path.to_owned(), ty.clone());
        let inner = unwrap_ref_ty(ty);
        if let Some(sort) = SmtSort::from_ir_ty(inner) {
            let sym = ctx.fresh_sym(path, sort);
            ctx.ssa.insert(path.to_owned(), (sym, sort));
            return;
        }
        match inner {
            IrTy::Handle(_) => {
                let u32_sort = SmtSort::Bv {
                    bits: 32,
                    signed: false,
                };
                let idx_path = format!("{path}.__idx");
                let idx_sym = ctx.fresh_sym(&idx_path, u32_sort);
                ctx.ssa.insert(idx_path, (idx_sym, u32_sort));
                let gen_path = format!("{path}.__gen");
                let gen_sym = ctx.fresh_sym(&gen_path, u32_sort);
                ctx.ssa.insert(gen_path, (gen_sym, u32_sort));
            }
            IrTy::Named(sname) => {
                if let Some(st) = self.module.structs.iter().find(|s| &s.name == sname) {
                    for f in &st.fields {
                        let fpath = format!("{path}.{}", f.name);
                        self.declare_fresh_ty(ctx, &fpath, &f.ty, depth + 1);
                    }
                }
            }
            _ => {}
        }
    }

    fn resolve_ty(&self, ctx: &FnCtx, expr: &Expr) -> Option<IrTy> {
        let path = expr_to_path(expr)?;
        if let Some(ty) = ctx.var_tys.get(&path) {
            return Some(ty.clone());
        }
        let mut parts = path.split('.');
        let root = parts.next()?;
        let mut cur = ctx.var_tys.get(root)?.clone();
        for field in parts {
            cur = unwrap_ref_ty(&cur).clone();
            let IrTy::Named(sname) = cur else {
                return None;
            };
            let st = self.module.structs.iter().find(|s| s.name == sname)?;
            let sf = st.fields.iter().find(|f| f.name == field)?;
            cur = sf.ty.clone();
        }
        Some(cur)
    }

    fn resolve_path_array_len(&self, ctx: &FnCtx, root: &str, fields: &[String]) -> Option<usize> {
        let mut cur = ctx.var_tys.get(root)?.clone();
        for field in fields {
            cur = unwrap_ref_ty(&cur).clone();
            let IrTy::Named(sname) = cur else {
                return None;
            };
            let st = self.module.structs.iter().find(|s| s.name == sname)?;
            let sf = st.fields.iter().find(|f| f.name == *field)?;
            cur = sf.ty.clone();
        }
        match unwrap_ref_ty(&cur) {
            IrTy::Array(_, len) => Some(*len),
            _ => None,
        }
    }

    fn has_fn_or_extern(&self, callee: &str) -> bool {
        self.module.functions.iter().any(|f| f.name == callee)
            || self.module.externs.iter().any(|e| e.name == callee)
    }

    fn resolve_expr_ty(&self, ctx: &FnCtx, expr: &Expr) -> Option<IrTy> {
        match expr {
            Expr::Int(_, _) => Some(IrTy::U64),
            Expr::Bool(_, _) => Some(IrTy::Bool),
            Expr::Ident(n, _) => self.resolve_ty(ctx, expr).or_else(|| {
                (!ctx.shadowed_names.contains(n))
                    .then(|| {
                        self.module
                            .consts
                            .iter()
                            .find(|c| c.name == *n)
                            .map(|c| c.ty.clone())
                    })
                    .flatten()
            }),
            Expr::Field { target, name, .. } => self.resolve_ty(ctx, expr).or_else(|| {
                let tgt = self.resolve_expr_ty(ctx, target)?;
                let IrTy::Named(sname) = unwrap_ref_ty(&tgt) else {
                    return None;
                };
                let st = self.module.structs.iter().find(|s| &s.name == sname)?;
                st.fields
                    .iter()
                    .find(|f| f.name == *name)
                    .map(|f| f.ty.clone())
            }),
            Expr::Borrow { is_mut, target, .. } => {
                self.resolve_expr_ty(ctx, target).map(|inner| IrTy::Ref {
                    is_mut: *is_mut,
                    inner: Box::new(inner),
                })
            }
            Expr::Unary {
                op: UnOp::Neg,
                expr: inner,
                ..
            } => {
                let inner_ty = self.resolve_expr_ty(ctx, inner);
                if matches!(inner_ty, Some(IrTy::F32 | IrTy::F64)) {
                    inner_ty
                } else if !is_syntax_int_literal_expr(inner)
                    && let Some(ref t) = inner_ty
                    && is_signed_int_ir_ty(t)
                {
                    Some(unwrap_ref_ty(t).clone())
                } else {
                    Some(IrTy::I64)
                }
            }
            Expr::Unary { op: UnOp::Not, .. } => Some(IrTy::Bool),
            Expr::Unary {
                op: UnOp::BitNot,
                expr: inner,
                ..
            } => {
                let ty = self.resolve_expr_ty(ctx, inner);
                Some(bit_not_ty(ty.as_ref()))
            }
            Expr::Bin {
                op: op @ (BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor | BinOp::Shl | BinOp::Shr),
                lhs,
                rhs,
                ..
            } => {
                let ty_of = |e: &Expr| self.resolve_expr_ty(ctx, e);
                Some(bit_ty(
                    *op,
                    ty_of(lhs).as_ref(),
                    lhs,
                    ty_of(rhs).as_ref(),
                    rhs,
                ))
            }
            Expr::Bin {
                op: BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem,
                lhs,
                rhs,
                ..
            } => {
                let lt = self.resolve_expr_ty(ctx, lhs)?;
                let rt = self.resolve_expr_ty(ctx, rhs)?;
                let lt_u = unwrap_ref_ty(&lt);
                let rt_u = unwrap_ref_ty(&rt);
                if is_int_ir_ty(lt_u) && is_int_ir_ty(rt_u) {
                    Some(arith_int_ty(
                        lt_u,
                        is_int_literal_expr(lhs),
                        rt_u,
                        is_int_literal_expr(rhs),
                    ))
                } else {
                    None
                }
            }
            Expr::Bin {
                op:
                    BinOp::Eq
                    | BinOp::Ne
                    | BinOp::Lt
                    | BinOp::Le
                    | BinOp::Gt
                    | BinOp::Ge
                    | BinOp::And
                    | BinOp::Or,
                ..
            } => Some(IrTy::Bool),
            Expr::Match { span, .. } | Expr::If { span, .. } => self
                .func
                .arm_tys
                .get(&span_key(*span))
                .filter(|t| !matches!(t, IrTy::Unit))
                .cloned(),
            Expr::MethodCall {
                receiver, method, ..
            } => {
                if matches!(method.as_str(), "index" | "generation")
                    && self
                        .resolve_ty(ctx, receiver)
                        .or_else(|| self.resolve_expr_ty(ctx, receiver))
                        .is_some_and(|t| matches!(unwrap_ref_ty(&t), IrTy::Handle(_)))
                {
                    Some(IrTy::U32)
                } else if method == "is_valid" {
                    Some(IrTy::Bool)
                } else {
                    None
                }
            }
            Expr::StructLit { name, .. } => Some(IrTy::Named(name.clone())),
            Expr::ArrayLit(items, _) => items
                .first()
                .and_then(|e| self.resolve_expr_ty(ctx, e))
                .map(|el| IrTy::Array(Box::new(el), items.len())),
            Expr::ArrayRepeat { value, len, .. } => self
                .resolve_expr_ty(ctx, value)
                .map(|el| IrTy::Array(Box::new(el), *len)),
            Expr::Index { target, .. } => {
                let tgt = self.resolve_expr_ty(ctx, target)?;
                match unwrap_ref_ty(&tgt) {
                    IrTy::Array(elem, _) => Some((**elem).clone()),
                    _ => None,
                }
            }
            Expr::Call { callee, args, .. } => {
                if callee == "Handle::new"
                    || callee.ends_with("::Handle::new")
                    || callee == "handle_new"
                    || callee.ends_with("::handle_new")
                {
                    return Some(IrTy::Handle(Box::new(IrTy::U64)));
                }
                if callee == "ct_eq" {
                    return Some(IrTy::Bool);
                }
                if let Some(f) = self.module.functions.iter().find(|f| f.name == *callee) {
                    return Some(f.ret_ty.clone());
                }
                if let Some(e) = self.module.externs.iter().find(|e| e.name == *callee) {
                    return Some(e.ret_ty.clone());
                }
                if let Some(b) = parse_int_builtin(callee)
                    && args.len() == b.arity()
                {
                    let arg_tys: Vec<Option<IrTy>> =
                        args.iter().map(|a| self.resolve_expr_ty(ctx, a)).collect();
                    return int_builtin_ret_ty(&b, &arg_tys, args);
                }
                None
            }
            Expr::Try(inner, _) => match self.resolve_expr_ty(ctx, inner)? {
                IrTy::Result(ok, _) | IrTy::Option(ok) => Some(*ok),
                _ => None,
            },
            _ => None,
        }
    }

    fn infer_expr_sort(&self, ctx: &FnCtx, expr: &Expr) -> Option<SmtSort> {
        match expr {
            Expr::Bool(_, _) => Some(SmtSort::Bool),
            Expr::Int(_, _) => Some(SmtSort::Bv {
                bits: 64,
                signed: false,
            }),
            Expr::Ident(n, _) => {
                if let Some((_sym, sort)) = ctx.ssa.get(n) {
                    Some(*sort)
                } else if !ctx.shadowed_names.contains(n)
                    && let Some(&sort) = self.const_sorts.get(n)
                {
                    Some(sort)
                } else {
                    self.resolve_ty(ctx, expr)
                        .and_then(|t| SmtSort::from_ir_ty(unwrap_ref_ty(&t)))
                }
            }
            Expr::Field { .. } => {
                if let Some(p) = expr_to_path(expr) {
                    return ctx.ssa.get(&p).map(|(_, s)| *s).or_else(|| {
                        self.resolve_ty(ctx, expr)
                            .and_then(|t| SmtSort::from_ir_ty(unwrap_ref_ty(&t)))
                    });
                }
                self.resolve_expr_ty(ctx, expr)
                    .and_then(|t| SmtSort::from_ir_ty(unwrap_ref_ty(&t)))
            }
            Expr::Call { callee, args, .. } => {
                if let Some(ret_ty) = self
                    .module
                    .functions
                    .iter()
                    .find(|f| f.name == *callee)
                    .map(|f| &f.ret_ty)
                    .or_else(|| {
                        self.module
                            .externs
                            .iter()
                            .find(|e| e.name == *callee)
                            .map(|e| &e.ret_ty)
                    })
                {
                    return SmtSort::from_ir_ty(unwrap_ref_ty(ret_ty));
                }
                if parse_int_builtin(callee).is_some_and(|b| args.len() == b.arity()) {
                    return self
                        .resolve_expr_ty(ctx, expr)
                        .and_then(|t| SmtSort::from_ir_ty(unwrap_ref_ty(&t)));
                }
                None
            }
            Expr::MethodCall {
                receiver, method, ..
            } if matches!(method.as_str(), "index" | "generation")
                && self
                    .resolve_ty(ctx, receiver)
                    .or_else(|| self.resolve_expr_ty(ctx, receiver))
                    .is_some_and(|t| matches!(unwrap_ref_ty(&t), IrTy::Handle(_))) =>
            {
                Some(SmtSort::Bv {
                    bits: 32,
                    signed: false,
                })
            }
            Expr::MethodCall { method, .. } if method == "is_valid" => Some(SmtSort::Bool),
            Expr::Unary { op: UnOp::Not, .. } => Some(SmtSort::Bool),
            Expr::Unary {
                op: UnOp::Neg,
                expr: inner,
                ..
            } => {
                if !is_syntax_int_literal_expr(inner)
                    && let Some(SmtSort::Bv { bits, signed: true }) =
                        self.infer_expr_sort(ctx, inner)
                {
                    Some(SmtSort::Bv { bits, signed: true })
                } else {
                    Some(SmtSort::Bv {
                        bits: 64,
                        signed: true,
                    })
                }
            }
            Expr::Try(_, _)
            | Expr::Match { .. }
            | Expr::If { .. }
            | Expr::Unary {
                op: UnOp::BitNot, ..
            }
            | Expr::Bin {
                op: BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor | BinOp::Shl | BinOp::Shr,
                ..
            } => self
                .resolve_expr_ty(ctx, expr)
                .and_then(|t| SmtSort::from_ir_ty(unwrap_ref_ty(&t))),
            Expr::Bin {
                op: BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem,
                lhs,
                rhs,
                ..
            } => {
                if let Some(ty) = self.resolve_expr_ty(ctx, expr) {
                    return SmtSort::from_ir_ty(unwrap_ref_ty(&ty));
                }
                let ls = self.infer_expr_sort(ctx, lhs)?;
                let rs = self.infer_expr_sort(ctx, rhs)?;
                arith_bv_sort(ls, is_int_literal_expr(lhs), rs, is_int_literal_expr(rhs))
            }
            Expr::Bin {
                op:
                    BinOp::Eq
                    | BinOp::Ne
                    | BinOp::Lt
                    | BinOp::Le
                    | BinOp::Gt
                    | BinOp::Ge
                    | BinOp::And
                    | BinOp::Or,
                ..
            } => Some(SmtSort::Bool),
            Expr::Index { target, .. } => {
                let tgt = self.resolve_expr_ty(ctx, target)?;
                match unwrap_ref_ty(&tgt) {
                    IrTy::Array(elem, _) => SmtSort::from_ir_ty(elem),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    fn encode_expr(&self, ctx: &mut FnCtx, expr: &Expr) -> Option<EncTerm> {
        self.encode_expr_expected(ctx, expr, None)
    }

    fn encode_expr_expected(
        &self,
        ctx: &mut FnCtx,
        expr: &Expr,
        expected_sort: Option<SmtSort>,
    ) -> Option<EncTerm> {
        let saved_guards = ctx.trap_guards.len();
        let res = self.encode_expr_expected_inner(ctx, expr, expected_sort);
        if res.is_none() {
            ctx.trap_guards.truncate(saved_guards);
        }
        res
    }

    fn encode_expr_expected_inner(
        &self,
        ctx: &mut FnCtx,
        expr: &Expr,
        expected_sort: Option<SmtSort>,
    ) -> Option<EncTerm> {
        match expr {
            Expr::Bool(b, _) => Some(EncTerm {
                expr: if *b {
                    "true".to_owned()
                } else {
                    "false".to_owned()
                },
                sort: SmtSort::Bool,
                is_lit: Some(i128::from(*b)),
            }),
            Expr::Int(v, _) => Some(EncTerm {
                expr: bv_lit_i128(i128::from(*v), 64),
                sort: SmtSort::Bv {
                    bits: 64,
                    signed: false,
                },
                is_lit: Some(i128::from(*v)),
            }),
            Expr::Ident(name, _) => {
                if let Some((sym, sort)) = ctx.ssa.get(name) {
                    Some(EncTerm {
                        expr: sym.clone(),
                        sort: *sort,
                        is_lit: None,
                    })
                } else if !ctx.shadowed_names.contains(name)
                    && let Some(&cval) = self.consts.get(name)
                {
                    let sort = *self.const_sorts.get(name)?;
                    match sort {
                        SmtSort::Bool => Some(EncTerm {
                            expr: if cval != 0 {
                                "true".to_owned()
                            } else {
                                "false".to_owned()
                            },
                            sort,
                            is_lit: None,
                        }),
                        SmtSort::Bv { bits, .. } => Some(EncTerm {
                            expr: bv_lit_i128(cval, bits),
                            sort,
                            is_lit: None,
                        }),
                    }
                } else if !ctx.shadowed_names.contains(name)
                    && self.definite_trap_consts.contains(name)
                {
                    ctx.push_trap_guard("false".to_owned());
                    let ty = self
                        .module
                        .consts
                        .iter()
                        .find(|c| c.name == *name)
                        .map(|c| &c.ty)?;
                    let sort = SmtSort::from_ir_ty(ty)?;
                    let sym = ctx.fresh_anon("trap_const", sort);
                    Some(EncTerm {
                        expr: sym,
                        sort,
                        is_lit: None,
                    })
                } else {
                    None
                }
            }
            Expr::Field { target, .. } => {
                if let Some(p) = expr_to_path(expr) {
                    let (sym, sort) = ctx.ssa.get(&p)?;
                    return Some(EncTerm {
                        expr: sym.clone(),
                        sort: *sort,
                        is_lit: None,
                    });
                }
                if self.expr_has_mutation(expr) {
                    return None;
                }
                if !self.collect_non_scalar_trap_guards(ctx, target) {
                    return None;
                }
                let ty = self.resolve_expr_ty(ctx, expr)?;
                let sort = SmtSort::from_ir_ty(unwrap_ref_ty(&ty))?;
                let sym = ctx.fresh_anon("field_val", sort);
                Some(EncTerm {
                    expr: sym,
                    sort,
                    is_lit: None,
                })
            }
            Expr::MethodCall {
                receiver,
                method,
                args,
                ..
            } if args.is_empty()
                && matches!(method.as_str(), "index" | "generation")
                && self
                    .resolve_ty(ctx, receiver)
                    .or_else(|| self.resolve_expr_ty(ctx, receiver))
                    .is_some_and(|t| matches!(unwrap_ref_ty(&t), IrTy::Handle(_))) =>
            {
                if let Some(p) = expr_to_path(receiver) {
                    let key = if method == "index" {
                        format!("{p}.__idx")
                    } else {
                        format!("{p}.__gen")
                    };
                    let (sym, sort) = ctx.ssa.get(&key)?;
                    return Some(EncTerm {
                        expr: sym.clone(),
                        sort: *sort,
                        is_lit: None,
                    });
                }
                if self.expr_has_mutation(receiver) {
                    return None;
                }
                if !self.collect_non_scalar_trap_guards(ctx, receiver) {
                    return None;
                }
                let u32_sort = SmtSort::Bv {
                    bits: 32,
                    signed: false,
                };
                let sym = ctx.fresh_anon("handle_val", u32_sort);
                Some(EncTerm {
                    expr: sym,
                    sort: u32_sort,
                    is_lit: None,
                })
            }
            Expr::Index { target, index, .. } => {
                if self.expr_has_mutation(target) || self.expr_has_mutation(index) {
                    return None;
                }
                let tgt = self.resolve_expr_ty(ctx, target)?;
                let IrTy::Array(elem, len) = unwrap_ref_ty(&tgt) else {
                    return None;
                };
                if !self.collect_non_scalar_trap_guards(ctx, target) {
                    return None;
                }
                let idx_t = self.encode_expr(ctx, index)?;
                if let Some(guard) = bv_bounds_no_trap_guard(&idx_t, *len) {
                    ctx.push_trap_guard(guard);
                }
                let sort = SmtSort::from_ir_ty(elem)?;
                let sym = ctx.fresh_anon("arr_elem", sort);
                Some(EncTerm {
                    expr: sym,
                    sort,
                    is_lit: None,
                })
            }
            Expr::Call { callee, args, .. } => {
                if self.has_fn_or_extern(callee) {
                    return None;
                }
                let builtin = parse_int_builtin(callee)?;
                if args.len() != builtin.arity() {
                    return None;
                }
                match builtin {
                    IntBuiltin::AsWrap(t) => {
                        let target = SmtSort::from_ir_ty(&t)?;
                        let xt = self.encode_expr(ctx, &args[0])?;
                        let expr = coerce_term_to_sort(&xt, target)?;
                        Some(EncTerm {
                            expr,
                            sort: target,
                            is_lit: None,
                        })
                    }
                    IntBuiltin::Wrap(op) => {
                        let w = self.resolve_expr_ty(ctx, expr)?;
                        let target = SmtSort::from_ir_ty(unwrap_ref_ty(&w))?;
                        let lt = self.encode_expr(ctx, &args[0])?;
                        let rt = self.encode_expr(ctx, &args[1])?;
                        let le = coerce_term_to_sort(&lt, target)?;
                        let re = coerce_term_to_sort(&rt, target)?;
                        let smt_op = match op {
                            BinOp::Add => "bvadd",
                            BinOp::Sub => "bvsub",
                            BinOp::Mul => "bvmul",
                            _ => return None,
                        };
                        Some(EncTerm {
                            expr: format!("({smt_op} {le} {re})"),
                            sort: target,
                            is_lit: None,
                        })
                    }
                    IntBuiltin::Try(_) | IntBuiltin::AsFloat(_) => None,
                }
            }
            Expr::Unary {
                op, expr: inner, ..
            } => {
                let t = self.encode_expr(ctx, inner)?;
                match op {
                    UnOp::Not if t.sort == SmtSort::Bool => Some(EncTerm {
                        expr: format!("(not {})", t.expr),
                        sort: SmtSort::Bool,
                        is_lit: None,
                    }),
                    UnOp::Neg => {
                        let _bits = t.sort.bits()?;
                        if let Some(v) = t.is_lit {
                            let neg_v = i128::from(
                                (u128::from_le_bytes(v.to_le_bytes()) as u64).wrapping_neg() as i64,
                            );
                            return Some(EncTerm {
                                expr: bv_lit_i128(neg_v, 64),
                                sort: SmtSort::Bv {
                                    bits: 64,
                                    signed: true,
                                },
                                is_lit: Some(neg_v),
                            });
                        }
                        if !is_syntax_int_literal_expr(inner)
                            && matches!(t.sort, SmtSort::Bv { signed: true, .. })
                        {
                            if t.is_lit.is_none()
                                && let Some(bits) = t.sort.bits()
                            {
                                let min_bv = bv_signed_min(bits);
                                ctx.push_trap_guard(format!("(distinct {} {min_bv})", t.expr));
                            }
                            return Some(EncTerm {
                                expr: format!("(bvneg {})", t.expr),
                                sort: t.sort,
                                is_lit: None,
                            });
                        }
                        let target = SmtSort::Bv {
                            bits: 64,
                            signed: true,
                        };
                        let coerced = coerce_term_to_sort(&t, target)?;
                        // Unsigned unary negation wraps to `I64` in C11 (`srx_sn_wrap_sub_u64`).
                        Some(EncTerm {
                            expr: format!("(bvneg {coerced})"),
                            sort: target,
                            is_lit: None,
                        })
                    }
                    UnOp::BitNot => {
                        let _bits = t.sort.bits()?;
                        let target = SmtSort::Bv {
                            bits: 64,
                            signed: false,
                        };
                        let coerced = coerce_term_to_sort(&t, target)?;
                        let (term, sort) = truncate_term(
                            format!("(bvnot {coerced})"),
                            self.resolve_expr_ty(ctx, expr),
                            target,
                        );
                        Some(EncTerm {
                            expr: term,
                            sort,
                            is_lit: None,
                        })
                    }
                    _ => None,
                }
            }
            Expr::Bin { op, lhs, rhs, .. } => {
                let lt = self.encode_expr(ctx, lhs)?;
                if matches!(op, BinOp::And | BinOp::Or) {
                    if lt.sort != SmtSort::Bool {
                        return None;
                    }
                    let guard_mark = ctx.trap_guards.len();
                    let rt = self.encode_expr(ctx, rhs)?;
                    if rt.sort != SmtSort::Bool {
                        return None;
                    }
                    let rhs_guards = ctx.trap_guards.split_off(guard_mark);
                    if !rhs_guards.is_empty() {
                        let cond = if *op == BinOp::And {
                            lt.expr.clone()
                        } else {
                            format!("(not {})", lt.expr)
                        };
                        let body = conjoin_smt_bools(rhs_guards);
                        ctx.push_trap_guard(format!("(=> {cond} {body})"));
                    }
                    let smt_op = if *op == BinOp::And { "and" } else { "or" };
                    return Some(EncTerm {
                        expr: format!("({smt_op} {} {})", lt.expr, rt.expr),
                        sort: SmtSort::Bool,
                        is_lit: None,
                    });
                }
                let rt = self.encode_expr(ctx, rhs)?;
                if lt.sort == SmtSort::Bool && rt.sort == SmtSort::Bool {
                    return match op {
                        BinOp::Eq => Some(EncTerm {
                            expr: format!("(= {} {})", lt.expr, rt.expr),
                            sort: SmtSort::Bool,
                            is_lit: None,
                        }),
                        BinOp::Ne => Some(EncTerm {
                            expr: format!("(distinct {} {})", lt.expr, rt.expr),
                            sort: SmtSort::Bool,
                            is_lit: None,
                        }),
                        _ => None,
                    };
                }
                let (le, re, common_sort, wide_target) = match op {
                    BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem => {
                        let target = self
                            .resolve_expr_ty(ctx, expr)
                            .and_then(|t| SmtSort::from_ir_ty(unwrap_ref_ty(&t)))
                            .or_else(|| {
                                arith_bv_sort(
                                    lt.sort,
                                    is_int_literal_expr(lhs),
                                    rt.sort,
                                    is_int_literal_expr(rhs),
                                )
                            })?;
                        if needs_wide64_arith(&lt, &rt, target)
                            && let SmtSort::Bv { signed, .. } = target
                        {
                            let op64 = SmtSort::Bv { bits: 64, signed };
                            let le64 = coerce_term_to_sort(&lt, op64)?;
                            let re64 = coerce_term_to_sort(&rt, op64)?;
                            (le64, re64, op64, Some(target))
                        } else {
                            let le = coerce_term_to_sort(&lt, target)?;
                            let re = coerce_term_to_sort(&rt, target)?;
                            (le, re, target, None)
                        }
                    }
                    BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor | BinOp::Shl | BinOp::Shr => {
                        let (le, re, s) = promote_bv_pair_64(&lt, &rt, true)?;
                        (le, re, s, None)
                    }
                    _ => {
                        let (le, re, s) = unify_bv_pair(&lt, &rt)?;
                        (le, re, s, None)
                    }
                };
                let signed = matches!(common_sort, SmtSort::Bv { signed: true, .. });
                let bit_res = matches!(
                    op,
                    BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor | BinOp::Shl | BinOp::Shr
                )
                .then(|| self.resolve_expr_ty(ctx, expr))
                .flatten();
                let bits_of = |term: String| truncate_term(term, bit_res.clone(), common_sort);
                let (expr, sort) = match op {
                    BinOp::Add | BinOp::Sub | BinOp::Mul => {
                        if let SmtSort::Bv { bits, signed } = common_sort
                            && let Some(guard) =
                                bv_arith_no_overflow_guard(*op, &le, &re, bits, signed)
                        {
                            ctx.push_trap_guard(guard);
                        }
                        let smt_op = match op {
                            BinOp::Add => "bvadd",
                            BinOp::Sub => "bvsub",
                            BinOp::Mul => "bvmul",
                            _ => return None,
                        };
                        let res = format!("({smt_op} {le} {re})");
                        if let Some(target) = wide_target {
                            if let Some(guard) = bv_fits_sort_guard(
                                &EncTerm {
                                    expr: res.clone(),
                                    sort: common_sort,
                                    is_lit: None,
                                },
                                target,
                            ) {
                                ctx.push_trap_guard(guard);
                            }
                            truncate_term(res, target.to_ir_ty(), common_sort)
                        } else {
                            (res, common_sort)
                        }
                    }
                    BinOp::BitAnd => bits_of(format!("(bvand {le} {re})")),
                    BinOp::BitOr => bits_of(format!("(bvor {le} {re})")),
                    BinOp::BitXor => bits_of(format!("(bvxor {le} {re})")),
                    BinOp::Shl => {
                        if let Some(lhs_bits) = lt.sort.bits()
                            && let Some(guard) = bv_shift_no_trap_guard(lhs_bits, &rt)
                        {
                            ctx.push_trap_guard(guard);
                        }
                        bits_of(format!("(bvshl {le} {re})"))
                    }
                    BinOp::Shr => {
                        if let Some(lhs_bits) = lt.sort.bits()
                            && let Some(guard) = bv_shift_no_trap_guard(lhs_bits, &rt)
                        {
                            ctx.push_trap_guard(guard);
                        }
                        // The left operand alone selects the shift.
                        let shr = if matches!(lt.sort, SmtSort::Bv { signed: true, .. }) {
                            "bvashr"
                        } else {
                            "bvlshr"
                        };
                        bits_of(format!("({shr} {le} {re})"))
                    }
                    BinOp::Div => {
                        if let SmtSort::Bv { bits, signed } = common_sort
                            && let Some(guard) = bv_div_rem_no_trap_guard(&le, &re, bits, signed)
                        {
                            ctx.push_trap_guard(guard);
                        }
                        let s = if signed { "bvsdiv" } else { "bvudiv" };
                        let q = format!("({s} {le} {re})");
                        if let Some(target @ SmtSort::Bv { bits: tbits, .. }) = wide_target {
                            if signed {
                                let hi64 = bv_lit_i128((1_i128 << (tbits - 1)) - 1, 64);
                                ctx.push_trap_guard(format!("(bvsle {q} {hi64})"));
                            }
                            truncate_term(q, target.to_ir_ty(), common_sort)
                        } else {
                            (q, common_sort)
                        }
                    }
                    BinOp::Rem => {
                        if let SmtSort::Bv { bits, signed } = common_sort
                            && let Some(guard) = bv_div_rem_no_trap_guard(&le, &re, bits, signed)
                        {
                            ctx.push_trap_guard(guard);
                        }
                        let s = if signed { "bvsrem" } else { "bvurem" };
                        let r = format!("({s} {le} {re})");
                        if let Some(target @ SmtSort::Bv { bits: tbits, .. }) = wide_target {
                            if signed {
                                let lo64 = bv_lit_i128(-(1_i128 << (tbits - 1)), 64);
                                let neg_one_64 = bv_all_ones(64);
                                ctx.push_trap_guard(format!(
                                    "(not (and (= {le} {lo64}) (= {re} {neg_one_64})))"
                                ));
                            }
                            truncate_term(r, target.to_ir_ty(), common_sort)
                        } else {
                            (r, common_sort)
                        }
                    }
                    BinOp::Eq => (format!("(= {le} {re})"), SmtSort::Bool),
                    BinOp::Ne => (format!("(distinct {le} {re})"), SmtSort::Bool),
                    BinOp::Lt => {
                        let s = if signed { "bvslt" } else { "bvult" };
                        (format!("({s} {le} {re})"), SmtSort::Bool)
                    }
                    BinOp::Le => {
                        let s = if signed { "bvsle" } else { "bvule" };
                        (format!("({s} {le} {re})"), SmtSort::Bool)
                    }
                    BinOp::Gt => {
                        let s = if signed { "bvsgt" } else { "bvugt" };
                        (format!("({s} {le} {re})"), SmtSort::Bool)
                    }
                    BinOp::Ge => {
                        let s = if signed { "bvsge" } else { "bvuge" };
                        (format!("({s} {le} {re})"), SmtSort::Bool)
                    }
                    BinOp::And | BinOp::Or => return None,
                };
                Some(EncTerm {
                    expr,
                    sort,
                    is_lit: None,
                })
            }
            Expr::If {
                cond,
                then_body,
                else_body,
                ..
            } => {
                let [Stmt::Expr(te)] = then_body.as_slice() else {
                    return None;
                };
                let [Stmt::Expr(ee)] = else_body.as_slice() else {
                    return None;
                };
                if self.expr_has_mutation(cond)
                    || self.expr_has_mutation(te)
                    || self.expr_has_mutation(ee)
                    || expr_contains_break(cond)
                    || expr_contains_break(te)
                    || expr_contains_break(ee)
                {
                    return None;
                }
                let ct = self.encode_expr(ctx, cond)?;
                if ct.sort != SmtSort::Bool {
                    return None;
                }
                let target = expected_sort.or_else(|| self.infer_expr_sort(ctx, expr))?;
                let t_mark = ctx.trap_guards.len();
                let tt = self.encode_expr_expected(ctx, te, Some(target))?;
                let t_guards = ctx.trap_guards.split_off(t_mark);
                let e_mark = ctx.trap_guards.len();
                let et = self.encode_expr_expected(ctx, ee, Some(target))?;
                let e_guards = ctx.trap_guards.split_off(e_mark);
                if !t_guards.is_empty() {
                    let body = conjoin_smt_bools(t_guards);
                    ctx.push_trap_guard(format!("(=> {} {body})", ct.expr));
                }
                if !e_guards.is_empty() {
                    let body = conjoin_smt_bools(e_guards);
                    ctx.push_trap_guard(format!("(=> (not {}) {body})", ct.expr));
                }
                let tc = coerce_term_to_sort(&tt, target)?;
                let ec = coerce_term_to_sort(&et, target)?;
                Some(EncTerm {
                    expr: format!("(ite {} {tc} {ec})", ct.expr),
                    sort: target,
                    is_lit: None,
                })
            }
            _ => None,
        }
    }

    fn emit_bounds(
        &mut self,
        ctx: &mut FnCtx,
        len: Option<usize>,
        idx_expr: &Expr,
        line: usize,
        col: usize,
    ) {
        if !self.should_emit(ObligationKind::Bounds, line, col) {
            return;
        }
        if self.expr_has_mutation(idx_expr) {
            self.record_skipped(ObligationKind::Bounds, line, col);
            return;
        }
        let Some(n) = len else {
            self.record_skipped(ObligationKind::Bounds, line, col);
            return;
        };
        let Some(idx_t) = self.encode_expr(ctx, idx_expr) else {
            self.record_skipped(ObligationKind::Bounds, line, col);
            return;
        };
        let SmtSort::Bv { bits, signed } = idx_t.sort else {
            self.record_skipped(ObligationKind::Bounds, line, col);
            return;
        };
        let len_u128 = u128::try_from(n).unwrap_or(u128::MAX);
        let neg = if signed {
            let signed_max = 1u128 << (bits - 1);
            let zero = bv_lit_i128(0, bits);
            if len_u128 >= signed_max {
                format!("(bvslt {} {zero})", idx_t.expr)
            } else {
                let len_bv = bv_lit_u128(len_u128, bits);
                format!(
                    "(or (bvslt {} {zero}) (bvsge {} {len_bv}))",
                    idx_t.expr, idx_t.expr
                )
            }
        } else if bits < 128 && len_u128 >= (1u128 << bits) {
            "false".to_owned()
        } else {
            let len_bv = bv_lit_u128(len_u128, bits);
            format!("(bvuge {} {len_bv})", idx_t.expr)
        };
        self.emit_query(ctx, ObligationKind::Bounds, line, col, &neg);
    }

    fn emit_div(
        &mut self,
        ctx: &mut FnCtx,
        lhs: &Expr,
        rhs: &Expr,
        is_div: bool,
        compound: bool,
        span: Span,
    ) {
        let (line, col) = (span.line, span.col);
        if !self.should_emit(ObligationKind::DivZero, line, col) {
            return;
        }
        if self.expr_has_mutation(lhs) || self.expr_has_mutation(rhs) {
            self.record_skipped(ObligationKind::DivZero, line, col);
            return;
        }
        let (Some(lt), Some(rt)) = (self.encode_expr(ctx, lhs), self.encode_expr(ctx, rhs)) else {
            self.record_skipped(ObligationKind::DivZero, line, col);
            return;
        };
        let op = if is_div { BinOp::Div } else { BinOp::Rem };
        let w_sort = self
            .resolve_expr_ty(
                ctx,
                &Expr::Bin {
                    op,
                    lhs: Box::new(lhs.clone()),
                    rhs: Box::new(rhs.clone()),
                    span: lhs.span(),
                },
            )
            .and_then(|t| SmtSort::from_ir_ty(unwrap_ref_ty(&t)))
            .or_else(|| {
                arith_bv_sort(
                    lt.sort,
                    is_int_literal_expr(lhs),
                    rt.sort,
                    is_int_literal_expr(rhs),
                )
            });
        let pair = w_sort.and_then(|target| {
            if needs_wide64_arith(&lt, &rt, target)
                && let SmtSort::Bv { signed, .. } = target
            {
                let op64 = SmtSort::Bv { bits: 64, signed };
                let le = coerce_term_to_sort(&lt, op64)?;
                let re = coerce_term_to_sort(&rt, op64)?;
                Some((le, re, op64, Some(target)))
            } else {
                let le = coerce_term_to_sort(&lt, target)?;
                let re = coerce_term_to_sort(&rt, target)?;
                Some((le, re, target, None))
            }
        });
        let Some((le, re, common_sort, wide_target)) = pair else {
            self.record_skipped(ObligationKind::DivZero, line, col);
            return;
        };
        let SmtSort::Bv { bits, signed } = common_sort else {
            self.record_skipped(ObligationKind::DivZero, line, col);
            return;
        };
        let zero = bv_lit_i128(0, bits);
        let mut neg = if signed {
            let min_bv = bv_signed_min(bits);
            let neg_one = bv_all_ones(bits);
            format!("(or (= {re} {zero}) (and (= {le} {min_bv}) (= {re} {neg_one})))")
        } else {
            format!("(= {re} {zero})")
        };
        if let Some(SmtSort::Bv { bits: tbits, .. }) = wide_target
            && signed
        {
            if is_div {
                let hi64 = bv_lit_i128((1_i128 << (tbits - 1)) - 1, bits);
                neg = format!("(or {neg} (bvsgt (bvsdiv {le} {re}) {hi64}))");
            } else {
                let lo64 = bv_lit_i128(-(1_i128 << (tbits - 1)), bits);
                let neg_one = bv_all_ones(bits);
                neg = format!("(or {neg} (and (= {le} {lo64}) (= {re} {neg_one})))");
            }
        }
        // `/=` also traps when the place cannot hold the quotient.
        let place = compound
            .then(|| self.resolve_expr_ty(ctx, lhs))
            .flatten()
            .and_then(|t| SmtSort::from_ir_ty(unwrap_ref_ty(&t)));
        let neg = match place {
            Some(SmtSort::Bv {
                bits: place_bits,
                signed: place_signed,
            }) if is_div && signed && (place_bits < bits || !place_signed) => {
                let q = format!("(bvsdiv {le} {re})");
                let escapes = if place_signed {
                    let hi = bv_lit_i128((1_i128 << (place_bits - 1)) - 1, bits);
                    format!("(bvsgt {q} {hi})")
                } else {
                    format!("(bvslt {q} {zero})")
                };
                format!("(or {neg} {escapes})")
            }
            _ => neg,
        };
        self.emit_query(ctx, ObligationKind::DivZero, line, col, &neg);
    }

    fn emit_shift(&mut self, ctx: &mut FnCtx, lhs: &Expr, rhs: &Expr, line: usize, col: usize) {
        if !self.should_emit(ObligationKind::ShiftRange, line, col) {
            return;
        }
        if self.expr_has_mutation(rhs) {
            self.record_skipped(ObligationKind::ShiftRange, line, col);
            return;
        }
        let Some(rt) = self.encode_expr(ctx, rhs) else {
            self.record_skipped(ObligationKind::ShiftRange, line, col);
            return;
        };
        let SmtSort::Bv {
            bits: rhs_bits,
            signed: rhs_signed,
        } = rt.sort
        else {
            self.record_skipped(ObligationKind::ShiftRange, line, col);
            return;
        };
        let Some(lhs_bits) = self.infer_expr_sort(ctx, lhs).and_then(SmtSort::bits) else {
            self.record_skipped(ObligationKind::ShiftRange, line, col);
            return;
        };
        let width_bv = bv_lit_u128(u128::from(lhs_bits), rhs_bits);
        let neg = if rhs_signed {
            let zero = bv_lit_i128(0, rhs_bits);
            format!(
                "(or (bvslt {} {zero}) (bvsge {} {width_bv}))",
                rt.expr, rt.expr
            )
        } else {
            format!("(bvuge {} {width_bv})", rt.expr)
        };
        self.emit_query(ctx, ObligationKind::ShiftRange, line, col, &neg);
    }

    fn emit_ensures(&mut self, ctx: &FnCtx, ret_expr: Option<&Expr>) {
        if !self
            .func
            .contracts
            .iter()
            .any(|c| c.kind == ContractKind::Ensures)
        {
            return;
        }
        let mut r_ctx = ctx.clone();
        if self.func.ret_ty != IrTy::Unit {
            let coerced_ret = if let Some(re) = ret_expr
                && !self.expr_has_mutation(re)
                && let Some(ret_sort) = SmtSort::from_ir_ty(&self.func.ret_ty)
                && let Some(rt) = self.encode_expr_expected(&mut r_ctx, re, Some(ret_sort))
                && let Some(coerced) = coerce_term_to_sort(&rt, ret_sort)
            {
                Some((coerced, ret_sort))
            } else {
                None
            };
            r_ctx.remove_prefix("result");
            r_ctx.shadowed_names.insert("result".to_owned());
            r_ctx
                .var_tys
                .insert("result".to_owned(), self.func.ret_ty.clone());
            if let Some((coerced, ret_sort)) = coerced_ret {
                let sym = r_ctx.fresh_sym("result", ret_sort);
                r_ctx.asserts.push(format!("(= {sym} {coerced})"));
                r_ctx.ssa.insert("result".to_owned(), (sym, ret_sort));
            } else {
                self.declare_fresh_ty(&mut r_ctx, "result", &self.func.ret_ty, 0);
            }
        }
        for ct in &self.func.contracts {
            if ct.kind != ContractKind::Ensures {
                continue;
            }
            let mut c_ctx = r_ctx.clone();
            let guard_mark = c_ctx.trap_guards.len();
            let mutates = self.expr_has_mutation(&ct.expr);
            self.walk_expr(&mut c_ctx, &ct.expr);
            if !self.should_emit(ObligationKind::Ensures, ct.span.line, ct.span.col) {
                continue;
            }
            if mutates {
                self.record_skipped(ObligationKind::Ensures, ct.span.line, ct.span.col);
                continue;
            }
            c_ctx.trap_guards.truncate(guard_mark);
            match self.encode_expr(&mut c_ctx, &ct.expr) {
                Some(et) if et.sort == SmtSort::Bool => {
                    let ensures_guards = c_ctx.trap_guards.split_off(guard_mark);
                    let neg = if ensures_guards.is_empty() {
                        format!("(not {})", et.expr)
                    } else {
                        format!(
                            "(not (and {} {}))",
                            conjoin_smt_bools(ensures_guards),
                            et.expr
                        )
                    };
                    self.emit_query(
                        &c_ctx,
                        ObligationKind::Ensures,
                        ct.span.line,
                        ct.span.col,
                        &neg,
                    );
                }
                _ => {
                    self.record_skipped(ObligationKind::Ensures, ct.span.line, ct.span.col);
                }
            }
        }
    }

    fn collect_non_scalar_trap_guards(&self, ctx: &mut FnCtx, expr: &Expr) -> bool {
        match expr {
            Expr::Int(_, _) | Expr::Bool(_, _) | Expr::Str(_, _) => true,
            Expr::Ident(name, _) => {
                if !ctx.ssa.contains_key(name)
                    && !ctx.shadowed_names.contains(name)
                    && self.may_trap_consts.contains(name)
                {
                    if self.definite_trap_consts.contains(name) {
                        ctx.push_trap_guard("false".to_owned());
                        return true;
                    }
                    return false;
                }
                true
            }
            Expr::Borrow { target, .. } | Expr::Field { target, .. } => {
                self.collect_non_scalar_trap_guards(ctx, target)
            }
            Expr::Index { target, index, .. } => {
                if self.expr_has_mutation(target)
                    || self.expr_has_mutation(index)
                    || !self.collect_non_scalar_trap_guards(ctx, target)
                {
                    return false;
                }
                let Some(len) =
                    self.resolve_expr_ty(ctx, target)
                        .and_then(|t| match unwrap_ref_ty(&t) {
                            IrTy::Array(_, n) => Some(*n),
                            _ => None,
                        })
                else {
                    return false;
                };
                let Some(idx_t) = self.encode_expr(ctx, index) else {
                    return false;
                };
                if let Some(guard) = bv_bounds_no_trap_guard(&idx_t, len) {
                    ctx.push_trap_guard(guard);
                }
                true
            }
            _ => false,
        }
    }

    fn walk_expr(&mut self, ctx: &mut FnCtx, expr: &Expr) {
        match expr {
            Expr::Index {
                target,
                index,
                span,
            } => {
                self.walk_expr(ctx, target);
                self.walk_expr(ctx, index);
                let len = self
                    .resolve_expr_ty(ctx, target)
                    .and_then(|t| match unwrap_ref_ty(&t) {
                        IrTy::Array(_, n) => Some(*n),
                        _ => None,
                    });
                self.emit_bounds(ctx, len, index, span.line, span.col);
                if !self.expr_has_mutation(index)
                    && let Some(n) = len
                    && let Some(idx_t) = self.encode_expr(ctx, index)
                    && let Some(guard) = bv_bounds_no_trap_guard(&idx_t, n)
                {
                    ctx.push_trap_guard(guard);
                }
            }
            Expr::Bin { op, lhs, rhs, span } => {
                self.walk_expr(ctx, lhs);
                match op {
                    BinOp::And | BinOp::Or => {
                        let mut lhs_muts = BTreeSet::new();
                        collect_expr_mutated(lhs, &self.mut_ref_env, &mut lhs_muts);
                        let base_decls = ctx.decls.len();
                        let mut refined = ctx.clone();
                        let cond_expr = if lhs_muts.is_empty()
                            && let Some(lt) = self.encode_expr(&mut refined, lhs)
                            && lt.sort == SmtSort::Bool
                        {
                            let cond = if *op == BinOp::And {
                                lt.expr
                            } else {
                                format!("(not {})", lt.expr)
                            };
                            refined.asserts.push(cond.clone());
                            Some(cond)
                        } else {
                            None
                        };
                        let rhs_assert_start = refined.asserts.len();
                        let rhs_guard_start = refined.trap_guards.len();
                        self.walk_expr(&mut refined, rhs);
                        if let Some(cond) = cond_expr {
                            let new_guards = &refined.trap_guards[rhs_guard_start..];
                            if !new_guards.is_empty() {
                                ctx.decls
                                    .extend(refined.decls[base_decls..].iter().cloned());
                                ctx.declared_syms
                                    .extend(refined.declared_syms.iter().cloned());
                                ctx.next_ssa = ctx.next_ssa.max(refined.next_ssa);
                                ctx.next_fresh = ctx.next_fresh.max(refined.next_fresh);
                                let new_asserts = &refined.asserts[rhs_assert_start..];
                                if !new_asserts.is_empty() {
                                    let body = conjoin_smt_bools(new_asserts.to_vec());
                                    ctx.asserts.push(format!("(=> {cond} {body})"));
                                }
                                let guard_body = conjoin_smt_bools(new_guards.to_vec());
                                ctx.push_trap_guard(format!("(=> {cond} {guard_body})"));
                            }
                        }
                        let mut rhs_muts = BTreeSet::new();
                        collect_expr_mutated(rhs, &self.mut_ref_env, &mut rhs_muts);
                        for m in &rhs_muts {
                            ctx.havoc_prefix(m);
                        }
                    }
                    BinOp::Div | BinOp::Rem => {
                        self.walk_expr(ctx, rhs);
                        self.emit_div(ctx, lhs, rhs, *op == BinOp::Div, false, *span);
                        if !self.expr_has_mutation(expr) {
                            let _ = self.encode_expr(ctx, expr);
                        }
                    }
                    BinOp::Shl | BinOp::Shr => {
                        self.walk_expr(ctx, rhs);
                        self.emit_shift(ctx, lhs, rhs, span.line, span.col);
                        if !self.expr_has_mutation(expr) {
                            let _ = self.encode_expr(ctx, expr);
                        }
                    }
                    BinOp::Add | BinOp::Sub | BinOp::Mul => {
                        self.walk_expr(ctx, rhs);
                        if !self.expr_has_mutation(expr) {
                            let _ = self.encode_expr(ctx, expr);
                        }
                    }
                    _ => {
                        self.walk_expr(ctx, rhs);
                    }
                }
            }
            Expr::Unary {
                op: UnOp::Neg,
                expr: inner,
                ..
            } => {
                self.walk_expr(ctx, inner);
                if !self.expr_has_mutation(expr) {
                    let _ = self.encode_expr(ctx, expr);
                }
            }
            Expr::Unary { expr: inner, .. }
            | Expr::Borrow { target: inner, .. }
            | Expr::Field { target: inner, .. }
            | Expr::ArrayRepeat { value: inner, .. } => self.walk_expr(ctx, inner),
            Expr::Try(inner, _) => {
                self.walk_expr(ctx, inner);
                if let Expr::Call { args, .. } = inner.as_ref() {
                    let mut call_muts = BTreeSet::new();
                    for a in args {
                        collect_call_arg_mut_roots(a, &self.mut_ref_env, &mut call_muts);
                    }
                    for path in call_muts {
                        ctx.havoc_prefix(&path);
                    }
                }
                // The `Err` exit of `expr?` is a return site with an opaque value.
                let mut err_ctx = ctx.clone();
                err_ctx.ssa.remove("result");
                self.emit_ensures(&err_ctx, None);
            }
            Expr::Call { args, .. } => {
                for a in args {
                    self.walk_expr(ctx, a);
                }
                let mut call_muts = BTreeSet::new();
                for a in args {
                    collect_call_arg_mut_roots(a, &self.mut_ref_env, &mut call_muts);
                }
                for path in call_muts {
                    ctx.havoc_prefix(&path);
                }
            }
            Expr::MethodCall { receiver, args, .. } => {
                self.walk_expr(ctx, receiver);
                for a in args {
                    self.walk_expr(ctx, a);
                }
                let mut call_muts = BTreeSet::new();
                collect_call_arg_mut_roots(receiver, &self.mut_ref_env, &mut call_muts);
                for a in args {
                    collect_call_arg_mut_roots(a, &self.mut_ref_env, &mut call_muts);
                }
                for path in call_muts {
                    ctx.havoc_prefix(&path);
                }
            }
            Expr::ArrayLit(items, _) => {
                for it in items {
                    self.walk_expr(ctx, it);
                }
            }
            Expr::StructLit { fields, .. } => {
                for (_, fe) in fields {
                    self.walk_expr(ctx, fe);
                }
            }
            Expr::Match {
                scrutinee, arms, ..
            } => {
                self.walk_expr(ctx, scrutinee);
                let scrut_ty = self.resolve_expr_ty(ctx, scrutinee);
                let mut mutated = BTreeSet::new();
                let mut cur_declared = ctx.declared_syms.clone();
                let mut cur_next_ssa = ctx.next_ssa;
                let mut cur_next_fresh = ctx.next_fresh;
                let base_decls = ctx.decls.len();
                let base_asserts = ctx.asserts.len();
                let base_guards = ctx.trap_guards.len();
                let mut arm_records: Vec<(Vec<String>, Vec<String>, Vec<String>)> =
                    Vec::with_capacity(arms.len());
                for arm in arms {
                    let mut arm_ctx = ctx.clone();
                    arm_ctx.declared_syms = cur_declared;
                    arm_ctx.next_ssa = cur_next_ssa;
                    arm_ctx.next_fresh = cur_next_fresh;
                    if let Some(b) = &arm.binding {
                        arm_ctx.remove_prefix(b);
                        arm_ctx.shadowed_names.insert(b.clone());
                        if let Some(b_ty) = scrut_ty
                            .as_ref()
                            .and_then(|st| match_arm_binding_ty(self.module, st, arm))
                        {
                            self.declare_fresh_ty(&mut arm_ctx, b, &b_ty, 0);
                        }
                    }
                    self.walk_expr(&mut arm_ctx, &arm.expr);
                    cur_declared = arm_ctx.declared_syms;
                    cur_next_ssa = arm_ctx.next_ssa;
                    cur_next_fresh = arm_ctx.next_fresh;
                    let arm_decls = arm_ctx.decls.split_off(base_decls);
                    let arm_asserts = arm_ctx.asserts.split_off(base_asserts);
                    let arm_guards = arm_ctx.trap_guards.split_off(base_guards);
                    arm_records.push((arm_decls, arm_asserts, arm_guards));
                    collect_expr_mutated(&arm.expr, &self.mut_ref_env, &mut mutated);
                }
                if !arms.is_empty()
                    && scrut_ty
                        .as_ref()
                        .is_some_and(|st| match_is_exhaustive(self.module, st, arms))
                    && arm_records.iter().all(|(_, _, g)| !g.is_empty())
                {
                    let mut arm_conjs = Vec::with_capacity(arm_records.len());
                    for (arm_decls, mut arm_asserts, arm_guards) in arm_records {
                        ctx.decls.extend(arm_decls);
                        arm_asserts.extend(arm_guards);
                        arm_conjs.push(conjoin_smt_bools(arm_asserts));
                    }
                    ctx.declared_syms.extend(cur_declared);
                    ctx.next_ssa = ctx.next_ssa.max(cur_next_ssa);
                    ctx.next_fresh = ctx.next_fresh.max(cur_next_fresh);
                    ctx.push_trap_guard(disjoin_smt_bools(arm_conjs));
                }
                for m in &mutated {
                    ctx.havoc_prefix(m);
                }
            }
            Expr::If {
                cond,
                then_body,
                else_body,
                ..
            } => {
                self.walk_expr(ctx, cond);
                let mut cond_muts = BTreeSet::new();
                collect_expr_mutated(cond, &self.mut_ref_env, &mut cond_muts);
                let c_smt = if cond_muts.is_empty() {
                    self.encode_expr(ctx, cond)
                        .filter(|t| t.sort == SmtSort::Bool)
                        .map(|t| t.expr)
                } else {
                    None
                };
                let base_decls = ctx.decls.len();
                let base_guards = ctx.trap_guards.len();
                let mut t_ctx = ctx.clone();
                if let Some(ref c) = c_smt {
                    t_ctx.asserts.push(c.clone());
                }
                let t_assert_start = t_ctx.asserts.len();
                let t_exit = self.walk_stmts(then_body, &mut t_ctx, false);
                let mut e_ctx = ctx.clone();
                e_ctx.declared_syms = t_ctx.declared_syms.clone();
                e_ctx.next_ssa = t_ctx.next_ssa;
                e_ctx.next_fresh = t_ctx.next_fresh;
                if let Some(ref c) = c_smt {
                    e_ctx.asserts.push(format!("(not {c})"));
                }
                let e_assert_start = e_ctx.asserts.len();
                let e_exit = self.walk_stmts(else_body, &mut e_ctx, false);
                match (t_exit, e_exit) {
                    (true, true) => {}
                    (true, false) => *ctx = e_ctx,
                    (false, true) => *ctx = t_ctx,
                    (false, false) => {
                        merge_branch_trap_guards(
                            ctx,
                            c_smt.as_deref(),
                            base_decls,
                            base_guards,
                            &t_ctx,
                            t_assert_start,
                            &e_ctx,
                            e_assert_start,
                        );
                        let mut mutated = BTreeSet::new();
                        collect_mutated(then_body, &self.mut_ref_env, &mut mutated);
                        collect_mutated(else_body, &self.mut_ref_env, &mut mutated);
                        for m in &mutated {
                            ctx.havoc_prefix(m);
                        }
                    }
                }
            }
            Expr::Loop { body, .. } => {
                let mut mutated = BTreeSet::new();
                collect_mutated(body, &self.mut_ref_env, &mut mutated);
                for m in &mutated {
                    ctx.havoc_prefix(m);
                }
                let mut l_ctx = ctx.clone();
                let _ = self.walk_stmts(body, &mut l_ctx, false);
            }
            Expr::Ident(name, span)
                if !ctx.ssa.contains_key(name)
                    && !ctx.shadowed_names.contains(name)
                    && self.may_trap_consts.contains(name) =>
            {
                self.record_skipped(ObligationKind::Overflow, span.line, span.col);
                if self.definite_trap_consts.contains(name) {
                    ctx.push_trap_guard("false".to_owned());
                }
            }
            _ => {}
        }
    }

    fn walk_stmts(&mut self, stmts: &[Stmt], ctx: &mut FnCtx, check_tail_return: bool) -> bool {
        self.walk_stmts_inner(stmts, ctx, check_tail_return, false)
    }

    fn walk_stmts_inner(
        &mut self,
        stmts: &[Stmt],
        ctx: &mut FnCtx,
        check_tail_return: bool,
        finish_on_fallthrough: bool,
    ) -> bool {
        type SavedScope = (Vec<(String, (String, SmtSort))>, Vec<(String, IrTy)>, bool);
        let mut always_exits = false;
        let mut shadowed_outer: BTreeMap<String, SavedScope> = BTreeMap::new();
        for (idx, stmt) in stmts.iter().enumerate() {
            let is_last = idx + 1 == stmts.len();
            match stmt {
                Stmt::Let {
                    name, ty, value, ..
                } => {
                    self.walk_expr(ctx, value);
                    let declared_ty = ty.as_ref().map(IrTy::from_surface);
                    let enc = self.encode_expr_expected(
                        ctx,
                        value,
                        declared_ty.as_ref().and_then(SmtSort::from_ir_ty),
                    );
                    let inferred_ty = if ty.is_none() {
                        self.resolve_expr_ty(ctx, value)
                    } else {
                        None
                    };
                    let inferred_sort = if ty.is_none() && enc.is_none() {
                        self.infer_expr_sort(ctx, value)
                    } else {
                        None
                    };
                    if !shadowed_outer.contains_key(name) {
                        let dot_prefix = format!("{name}.");
                        let ssa_saved = ctx
                            .ssa
                            .iter()
                            .filter(|(k, _)| *k == name || k.starts_with(&dot_prefix))
                            .map(|(k, v)| (k.clone(), v.clone()))
                            .collect();
                        let ty_saved = ctx
                            .var_tys
                            .iter()
                            .filter(|(k, _)| *k == name || k.starts_with(&dot_prefix))
                            .map(|(k, t)| (k.clone(), t.clone()))
                            .collect();
                        let was_shadowed = ctx.shadowed_names.contains(name);
                        shadowed_outer.insert(name.clone(), (ssa_saved, ty_saved, was_shadowed));
                    }
                    // Clear any shadowed binding before declaring the new local symbol.
                    ctx.remove_prefix(name);
                    ctx.shadowed_names.insert(name.clone());
                    if let Some(ir_ty) = declared_ty.as_ref().or(inferred_ty.as_ref()) {
                        ctx.var_tys.insert(name.clone(), ir_ty.clone());
                    }
                    let target_sort = declared_ty
                        .as_ref()
                        .and_then(SmtSort::from_ir_ty)
                        .or_else(|| enc.as_ref().map(|e| e.sort))
                        .or(inferred_sort)
                        .or_else(|| inferred_ty.as_ref().and_then(SmtSort::from_ir_ty));
                    if let Some(sort) = target_sort {
                        let sym = ctx.fresh_sym(name, sort);
                        if let Some(ref et) = enc
                            && let Some(coerced) = coerce_term_to_sort(et, sort)
                        {
                            ctx.asserts.push(format!("(= {sym} {coerced})"));
                        }
                        ctx.ssa.insert(name.clone(), (sym, sort));
                    } else if let Some(ir_ty) = declared_ty.as_ref().or(inferred_ty.as_ref()) {
                        self.declare_fresh_ty(ctx, name, ir_ty, 0);
                    }
                }
                Stmt::Assign {
                    name,
                    fields,
                    op,
                    value,
                    span,
                } => {
                    self.walk_expr(ctx, value);
                    let path = if fields.is_empty() {
                        name.clone()
                    } else {
                        format!("{name}.{}", fields.join("."))
                    };
                    if let Some(bop) = op.to_bin_op() {
                        let lhs_expr = build_path_expr(name, fields, *span);
                        match bop {
                            BinOp::Div | BinOp::Rem => {
                                self.emit_div(
                                    ctx,
                                    &lhs_expr,
                                    value,
                                    bop == BinOp::Div,
                                    true,
                                    *span,
                                );
                            }
                            BinOp::Shl | BinOp::Shr => {
                                self.emit_shift(ctx, &lhs_expr, value, span.line, span.col);
                            }
                            _ => {}
                        }
                        let compound = Expr::Bin {
                            op: bop,
                            lhs: Box::new(lhs_expr),
                            rhs: Box::new(value.clone()),
                            span: *span,
                        };
                        let enc = self.encode_expr(ctx, &compound);
                        if let Some(sort) = ctx.ssa.get(&path).map(|(_, s)| *s) {
                            if matches!(bop, BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div)
                                && let Some(ref et) = enc
                                && let Some(guard) = bv_fits_sort_guard(et, sort)
                            {
                                ctx.push_trap_guard(guard);
                            }
                            let sym = ctx.fresh_sym(&path, sort);
                            if let Some(ref et) = enc
                                && let Some(coerced) = coerce_term_to_sort(et, sort)
                            {
                                ctx.asserts.push(format!("(= {sym} {coerced})"));
                            }
                            ctx.ssa.insert(path, (sym, sort));
                        } else {
                            ctx.havoc_prefix(&path);
                        }
                    } else {
                        let dst_sort = ctx.ssa.get(&path).map(|(_, s)| *s);
                        let enc = self.encode_expr_expected(ctx, value, dst_sort);
                        if let Some(sort) = dst_sort {
                            let sym = ctx.fresh_sym(&path, sort);
                            if let Some(ref et) = enc
                                && let Some(coerced) = coerce_term_to_sort(et, sort)
                            {
                                ctx.asserts.push(format!("(= {sym} {coerced})"));
                            }
                            ctx.ssa.insert(path, (sym, sort));
                        } else {
                            ctx.havoc_prefix(&path);
                        }
                    }
                    if let Some(targets) = self.mut_ref_env.aliases.get(name).cloned() {
                        for t in targets {
                            ctx.havoc_prefix(&t);
                        }
                    }
                }
                Stmt::IndexAssign {
                    name,
                    fields,
                    index,
                    op,
                    value,
                    span,
                } => {
                    self.walk_expr(ctx, index);
                    let len = self.resolve_path_array_len(ctx, name, fields);
                    self.emit_bounds(ctx, len, index, span.line, span.col);
                    if !self.expr_has_mutation(index)
                        && let Some(n) = len
                        && let Some(idx_t) = self.encode_expr(ctx, index)
                        && let Some(guard) = bv_bounds_no_trap_guard(&idx_t, n)
                    {
                        ctx.push_trap_guard(guard);
                    }
                    self.walk_expr(ctx, value);
                    if let Some(bop) = op.to_bin_op() {
                        let arr_expr = build_path_expr(name, fields, *span);
                        let lhs_elem = Expr::Index {
                            target: Box::new(arr_expr),
                            index: Box::new(index.clone()),
                            span: *span,
                        };
                        match bop {
                            BinOp::Div | BinOp::Rem => {
                                self.emit_div(
                                    ctx,
                                    &lhs_elem,
                                    value,
                                    bop == BinOp::Div,
                                    true,
                                    *span,
                                );
                            }
                            BinOp::Shl | BinOp::Shr => {
                                self.emit_shift(ctx, &lhs_elem, value, span.line, span.col);
                            }
                            _ => {}
                        }
                        if !self.expr_has_mutation(index) && !self.expr_has_mutation(value) {
                            let elem_sort = self
                                .resolve_expr_ty(ctx, &lhs_elem)
                                .and_then(|t| SmtSort::from_ir_ty(unwrap_ref_ty(&t)));
                            let compound = Expr::Bin {
                                op: bop,
                                lhs: Box::new(lhs_elem),
                                rhs: Box::new(value.clone()),
                                span: *span,
                            };
                            let enc = self.encode_expr(ctx, &compound);
                            if matches!(bop, BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div)
                                && let Some(ref et) = enc
                                && let Some(sort) = elem_sort
                                && let Some(guard) = bv_fits_sort_guard(et, sort)
                            {
                                ctx.push_trap_guard(guard);
                            }
                        }
                    }
                    if let Some(targets) = self.mut_ref_env.aliases.get(name).cloned() {
                        for t in targets {
                            ctx.havoc_prefix(&t);
                        }
                    }
                }
                Stmt::Return { value, .. } => {
                    if let Some(rv) = value {
                        self.walk_expr(ctx, rv);
                        self.emit_ensures(ctx, Some(rv));
                    } else {
                        self.emit_zero_return_ensures(ctx);
                    }
                    always_exits = true;
                    break;
                }
                Stmt::Break(_) | Stmt::Continue(_) => {
                    always_exits = true;
                    break;
                }
                Stmt::ForRange {
                    var,
                    start,
                    end,
                    body,
                    ..
                } => {
                    self.walk_expr(ctx, start);
                    let s_enc = self.encode_expr(ctx, start);
                    self.walk_expr(ctx, end);
                    let e_enc = self.encode_expr(ctx, end);
                    let start_sort = s_enc
                        .as_ref()
                        .map(|t| t.sort)
                        .or_else(|| self.infer_expr_sort(ctx, start));
                    let end_sort = e_enc
                        .as_ref()
                        .map(|t| t.sort)
                        .or_else(|| self.infer_expr_sort(ctx, end));
                    let mut mutated = BTreeSet::new();
                    collect_mutated(body, &self.mut_ref_env, &mut mutated);
                    for m in &mutated {
                        ctx.havoc_prefix(m);
                    }
                    let mut b_ctx = ctx.clone();
                    b_ctx.remove_prefix(var);
                    b_ctx.shadowed_names.insert(var.clone());
                    if let (Some(ss), Some(es)) = (start_sort, end_sort)
                        && let Some(var_sort) = arith_bv_sort(
                            ss,
                            is_int_literal_expr(start),
                            es,
                            is_int_literal_expr(end),
                        )
                        && let Some(loop_ty) = var_sort.to_ir_ty()
                    {
                        let is_signed = matches!(var_sort, SmtSort::Bv { signed: true, .. });
                        let counter_sort = SmtSort::Bv {
                            bits: 64,
                            signed: is_signed,
                        };
                        let narrow = var_sort != counter_sort;
                        let (ge_op, le_op, lt_op) = if is_signed {
                            ("bvsge", "bvsle", "bvslt")
                        } else {
                            ("bvuge", "bvule", "bvult")
                        };
                        let sc64 = s_enc
                            .as_ref()
                            .and_then(|st| coerce_term_to_sort(st, counter_sort));
                        let ec64 = e_enc
                            .as_ref()
                            .and_then(|et| coerce_term_to_sort(et, counter_sort));
                        let var_mutated = path_is_mutated(var, &mutated);
                        let iv_sym = b_ctx.fresh_sym(var, var_sort);
                        b_ctx.var_tys.insert(var.clone(), loop_ty.clone());
                        b_ctx.ssa.insert(var.clone(), (iv_sym.clone(), var_sort));
                        if let (Some(sc), Some(ec)) = (&sc64, &ec64) {
                            b_ctx.asserts.push(format!("({lt_op} {sc} {ec})"));
                        }
                        if !narrow {
                            if !var_mutated && let Some(ref sc) = sc64 {
                                b_ctx.asserts.push(format!("({ge_op} {iv_sym} {sc})"));
                            }
                            if let Some(ref ec) = ec64 {
                                b_ctx.asserts.push(format!("({lt_op} {iv_sym} {ec})"));
                            }
                        } else if let Some((t_lo, t_hi)) = crate::domain::int_ty_bounds(&loop_ty)
                            && let Some(i64_sym) = coerce_term_to_sort(
                                &EncTerm {
                                    expr: iv_sym.clone(),
                                    sort: var_sort,
                                    is_lit: None,
                                },
                                counter_sort,
                            )
                        {
                            let t_hi_plus_1_bv64 = bv_lit_i128(t_hi + 1, 64);
                            let no_wrap = if is_signed {
                                let t_lo_bv64 = bv_lit_i128(t_lo, 64);
                                match (&sc64, &ec64) {
                                    (Some(sc), Some(ec)) => Some(format!(
                                        "(and ({ge_op} {sc} {t_lo_bv64}) ({le_op} {ec} {t_hi_plus_1_bv64}))"
                                    )),
                                    _ => None,
                                }
                            } else {
                                ec64.as_ref()
                                    .map(|ec| format!("({le_op} {ec} {t_hi_plus_1_bv64})"))
                            };
                            if let Some(nw) = no_wrap {
                                if !var_mutated && let Some(ref sc) = sc64 {
                                    b_ctx
                                        .asserts
                                        .push(format!("(=> {nw} ({ge_op} {i64_sym} {sc}))"));
                                }
                                if let Some(ref ec) = ec64 {
                                    b_ctx
                                        .asserts
                                        .push(format!("(=> {nw} ({lt_op} {i64_sym} {ec}))"));
                                }
                            }
                        }
                    }
                    let _ = self.walk_stmts(body, &mut b_ctx, false);
                }
                Stmt::While { cond, body, .. } => {
                    // Sound over-approximation: havoc mutated vars, never unroll unbounded loops.
                    let mut mutated = BTreeSet::new();
                    collect_mutated(body, &self.mut_ref_env, &mut mutated);
                    collect_expr_mutated(cond, &self.mut_ref_env, &mut mutated);
                    for m in &mutated {
                        ctx.havoc_prefix(m);
                    }
                    self.walk_expr(ctx, cond);
                    let mut cond_muts = BTreeSet::new();
                    collect_expr_mutated(cond, &self.mut_ref_env, &mut cond_muts);
                    let c_smt = if cond_muts.is_empty() {
                        self.encode_expr(ctx, cond)
                            .filter(|t| t.sort == SmtSort::Bool)
                            .map(|t| t.expr)
                    } else {
                        None
                    };
                    let mut b_ctx = ctx.clone();
                    if let Some(ref c) = c_smt {
                        b_ctx.asserts.push(c.clone());
                    }
                    let _ = self.walk_stmts(body, &mut b_ctx, false);
                    if !stmts_contain_break(body) && !expr_contains_break(cond) {
                        if let Some(c) = c_smt {
                            ctx.asserts.push(format!("(not {c})"));
                        }
                    } else {
                        for m in &mutated {
                            ctx.havoc_prefix(m);
                        }
                    }
                }
                Stmt::Expr(expr) => {
                    if let Expr::If {
                        cond,
                        then_body,
                        else_body,
                        ..
                    } = expr
                    {
                        self.walk_expr(ctx, cond);
                        let mut cond_muts = BTreeSet::new();
                        collect_expr_mutated(cond, &self.mut_ref_env, &mut cond_muts);
                        let c_smt = if cond_muts.is_empty() {
                            self.encode_expr(ctx, cond)
                                .filter(|t| t.sort == SmtSort::Bool)
                                .map(|t| t.expr)
                        } else {
                            None
                        };
                        let base_decls = ctx.decls.len();
                        let base_guards = ctx.trap_guards.len();
                        let mut t_ctx = ctx.clone();
                        if let Some(ref c) = c_smt {
                            t_ctx.asserts.push(c.clone());
                        }
                        let t_assert_start = t_ctx.asserts.len();
                        let branch_tail = check_tail_return && is_last && !else_body.is_empty();
                        let t_exit = self.walk_stmts(then_body, &mut t_ctx, branch_tail);
                        let mut e_ctx = ctx.clone();
                        e_ctx.declared_syms = t_ctx.declared_syms.clone();
                        e_ctx.next_ssa = t_ctx.next_ssa;
                        e_ctx.next_fresh = t_ctx.next_fresh;
                        if let Some(ref c) = c_smt {
                            e_ctx.asserts.push(format!("(not {c})"));
                        }
                        let e_assert_start = e_ctx.asserts.len();
                        let e_exit = self.walk_stmts(else_body, &mut e_ctx, branch_tail);
                        match (t_exit, e_exit) {
                            (true, true) => {
                                always_exits = true;
                                break;
                            }
                            (true, false) => *ctx = e_ctx,
                            (false, true) => *ctx = t_ctx,
                            (false, false) => {
                                merge_branch_trap_guards(
                                    ctx,
                                    c_smt.as_deref(),
                                    base_decls,
                                    base_guards,
                                    &t_ctx,
                                    t_assert_start,
                                    &e_ctx,
                                    e_assert_start,
                                );
                                let mut mutated = BTreeSet::new();
                                collect_mutated(then_body, &self.mut_ref_env, &mut mutated);
                                collect_mutated(else_body, &self.mut_ref_env, &mut mutated);
                                for m in &mutated {
                                    ctx.havoc_prefix(m);
                                }
                            }
                        }
                    } else if let Expr::Loop { body, .. } = expr {
                        let mut mutated = BTreeSet::new();
                        collect_mutated(body, &self.mut_ref_env, &mut mutated);
                        for m in &mutated {
                            ctx.havoc_prefix(m);
                        }
                        let mut l_ctx = ctx.clone();
                        let _ = self.walk_stmts(body, &mut l_ctx, false);
                    } else {
                        self.walk_expr(ctx, expr);
                        if check_tail_return && is_last && self.func.ret_ty != IrTy::Unit {
                            self.emit_ensures(ctx, Some(expr));
                            always_exits = true;
                        }
                    }
                }
            }
        }
        if finish_on_fallthrough && !always_exits {
            self.emit_zero_return_ensures(ctx);
        }
        if !always_exits && !shadowed_outer.is_empty() {
            let mut block_mutated = BTreeSet::new();
            collect_mutated(stmts, &self.mut_ref_env, &mut block_mutated);
            for (name, (ssa_saved, ty_saved, was_shadowed)) in shadowed_outer {
                ctx.remove_prefix(&name);
                for (k, v) in ssa_saved {
                    ctx.ssa.insert(k, v);
                }
                for (k, t) in ty_saved {
                    ctx.var_tys.insert(k, t);
                }
                if was_shadowed {
                    ctx.shadowed_names.insert(name.clone());
                } else {
                    ctx.shadowed_names.remove(&name);
                }
                if path_is_mutated(&name, &block_mutated) {
                    ctx.havoc_prefix(&name);
                }
            }
        }
        always_exits
    }

    fn assert_plain_requires_conjuncts(
        &self,
        ctx: &mut FnCtx,
        expr: &Expr,
        prior_mut_roots: &mut BTreeSet<String>,
    ) {
        if let Expr::Bin {
            op: BinOp::And,
            lhs,
            rhs,
            ..
        } = expr
        {
            self.assert_plain_requires_conjuncts(ctx, lhs, prior_mut_roots);
            self.assert_plain_requires_conjuncts(ctx, rhs, prior_mut_roots);
            return;
        }
        let mut cond_muts = BTreeSet::new();
        collect_expr_mutated(expr, &self.mut_ref_env, &mut cond_muts);
        if !cond_muts.is_empty() {
            for m in &cond_muts {
                if let Some(root) = m.split('.').next() {
                    prior_mut_roots.insert(root.to_owned());
                }
                ctx.havoc_prefix(m);
            }
        } else if (prior_mut_roots.is_empty() || !expr_mentions_any_ident(expr, prior_mut_roots))
            && let Some(req_t) = self.encode_expr(ctx, expr)
            && req_t.sort == SmtSort::Bool
        {
            ctx.asserts.push(req_t.expr);
        }
    }

    fn collect_else_guard_traps(
        &self,
        ctx: &mut FnCtx,
        expr: &Expr,
        prior_mut_roots: &mut BTreeSet<String>,
        prior_else_guards: &mut Vec<String>,
        prior_else_opaque: &mut bool,
    ) {
        if let Expr::Bin {
            op: BinOp::And,
            lhs,
            rhs,
            ..
        } = expr
        {
            self.collect_else_guard_traps(
                ctx,
                lhs,
                prior_mut_roots,
                prior_else_guards,
                prior_else_opaque,
            );
            if !*prior_else_opaque {
                self.collect_else_guard_traps(
                    ctx,
                    rhs,
                    prior_mut_roots,
                    prior_else_guards,
                    prior_else_opaque,
                );
            }
            return;
        }
        let mut cond_muts = BTreeSet::new();
        collect_expr_mutated(expr, &self.mut_ref_env, &mut cond_muts);
        if !cond_muts.is_empty() {
            for m in &cond_muts {
                if let Some(root) = m.split('.').next() {
                    prior_mut_roots.insert(root.to_owned());
                }
                ctx.havoc_prefix(m);
            }
            *prior_else_opaque = true;
            return;
        }
        if *prior_else_opaque
            || (!prior_mut_roots.is_empty() && expr_mentions_any_ident(expr, prior_mut_roots))
        {
            *prior_else_opaque = true;
            return;
        }
        let guard_mark = ctx.trap_guards.len();
        if let Some(gt) = self.encode_expr(ctx, expr)
            && gt.sort == SmtSort::Bool
        {
            let new_guards = ctx.trap_guards.split_off(guard_mark);
            if !new_guards.is_empty() {
                let body = conjoin_smt_bools(new_guards);
                if prior_else_guards.is_empty() {
                    ctx.push_trap_guard(body);
                } else {
                    let prem = conjoin_smt_bools(prior_else_guards.clone());
                    ctx.push_trap_guard(format!("(=> {prem} {body})"));
                }
            }
            prior_else_guards.push(gt.expr);
        } else {
            ctx.trap_guards.truncate(guard_mark);
            *prior_else_opaque = true;
        }
    }

    fn run(&mut self) {
        let mut ctx = FnCtx::new();
        for (pname, pty, _) in &self.func.params {
            self.declare_ty(&mut ctx, pname, pty, 0);
        }
        self.initial_syms = ctx.initial_syms.clone();
        let mut prior_mut_roots: BTreeSet<String> = BTreeSet::new();
        for ct in &self.func.contracts {
            if ct.kind != ContractKind::Requires {
                continue;
            }
            if let Some(ref fb) = ct.fallback {
                self.walk_expr(&mut ctx, &ct.expr);
                let mut cond_muts = BTreeSet::new();
                collect_expr_mutated(&ct.expr, &self.mut_ref_env, &mut cond_muts);
                for m in &cond_muts {
                    if let Some(root) = m.split('.').next() {
                        prior_mut_roots.insert(root.to_owned());
                    }
                }
                let g_smt = if cond_muts.is_empty() {
                    self.encode_expr(&mut ctx, &ct.expr)
                        .filter(|t| t.sort == SmtSort::Bool)
                        .map(|t| t.expr)
                } else {
                    None
                };
                let mut fail_ctx = ctx.clone();
                if let Some(ref g) = g_smt {
                    fail_ctx.asserts.push(format!("(not {g})"));
                }
                // Per rfc-seam-contracts.md: `ensures` skips on `requires ... else <err>` fallback.
                self.walk_expr(&mut fail_ctx, fb);
                if let Some(g) = g_smt {
                    ctx.asserts.push(g);
                }
            } else {
                self.assert_plain_requires_conjuncts(&mut ctx, &ct.expr, &mut prior_mut_roots);
            }
        }
        let _ = self.walk_stmts_inner(&self.func.body, &mut ctx, true, true);
    }

    fn emit_zero_return_ensures(&mut self, ctx: &FnCtx) {
        if self.func.ret_ty == IrTy::Unit {
            self.emit_ensures(ctx, None);
        } else {
            let zero_expr = if matches!(self.func.ret_ty, IrTy::Bool) {
                Some(Expr::Bool(false, self.func.span))
            } else if SmtSort::from_ir_ty(&self.func.ret_ty).is_some() {
                Some(Expr::Int(0, self.func.span))
            } else {
                None
            };
            self.emit_ensures(ctx, zero_expr.as_ref());
        }
    }
}

fn bv_lit_u128(val: u128, bits: u32) -> String {
    let masked = if bits >= 128 {
        val
    } else {
        val & ((1u128 << bits) - 1)
    };
    format!("(_ bv{masked} {bits})")
}

fn bv_lit_i128(val: i128, bits: u32) -> String {
    let bits_u128 = u128::from_le_bytes(val.to_le_bytes());
    bv_lit_u128(bits_u128, bits)
}

fn bv_signed_min(bits: u32) -> String {
    bv_lit_u128(1u128 << (bits - 1), bits)
}

fn bv_all_ones(bits: u32) -> String {
    let mask = if bits >= 128 {
        u128::MAX
    } else {
        (1u128 << bits) - 1
    };
    bv_lit_u128(mask, bits)
}

fn coerce_term_to_sort(term: &EncTerm, target: SmtSort) -> Option<String> {
    if term.sort == target {
        return Some(term.expr.clone());
    }
    let SmtSort::Bv {
        bits: target_bits, ..
    } = target
    else {
        return None;
    };
    if let Some(v) = term.is_lit {
        return Some(bv_lit_i128(v, target_bits));
    }
    let SmtSort::Bv { bits, signed } = term.sort else {
        return None;
    };
    if bits == target_bits {
        Some(term.expr.clone())
    } else if bits < target_bits {
        let diff = target_bits - bits;
        let ext = if signed { "sign_extend" } else { "zero_extend" };
        Some(format!("((_ {ext} {diff}) {})", term.expr))
    } else {
        Some(format!("((_ extract {} 0) {})", target_bits - 1, term.expr))
    }
}

fn lit_fits_bv_sort(val: i128, bits: u32, signed: bool) -> bool {
    if bits >= 64 {
        return if signed {
            val >= i128::from(i64::MIN) && val <= i128::from(i64::MAX)
        } else {
            val >= 0 && val <= i128::from(u64::MAX)
        };
    }
    if signed {
        let half = 1_i128 << (bits - 1);
        val >= -half && val < half
    } else {
        val >= 0 && val < (1_i128 << bits)
    }
}

fn term_fits_narrow_target(term: &EncTerm, target_bits: u32, target_signed: bool) -> bool {
    if let Some(v) = term.is_lit {
        return lit_fits_bv_sort(v, target_bits, target_signed);
    }
    match term.sort {
        SmtSort::Bv { bits, signed } => {
            (bits < target_bits && (signed == target_signed || (!signed && target_signed)))
                || (bits == target_bits && signed == target_signed)
        }
        SmtSort::Bool => false,
    }
}

fn needs_wide64_arith(lt: &EncTerm, rt: &EncTerm, target: SmtSort) -> bool {
    matches!(
        target,
        SmtSort::Bv { bits, signed }
            if bits < 64
                && (!term_fits_narrow_target(lt, bits, signed)
                    || !term_fits_narrow_target(rt, bits, signed))
    )
}

fn promote_bv_pair_64(
    lt: &EncTerm,
    rt: &EncTerm,
    force_unsigned: bool,
) -> Option<(String, String, SmtSort)> {
    let SmtSort::Bv { signed: ls, .. } = lt.sort else {
        return None;
    };
    let SmtSort::Bv { signed: rs, .. } = rt.sort else {
        return None;
    };
    let signed = if force_unsigned { false } else { ls || rs };
    let target = SmtSort::Bv { bits: 64, signed };
    let le = coerce_term_to_sort(lt, target)?;
    let re = coerce_term_to_sort(rt, target)?;
    Some((le, re, target))
}

fn arith_bv_sort(ls: SmtSort, l_lit: bool, rs: SmtSort, r_lit: bool) -> Option<SmtSort> {
    let lt = ls.to_ir_ty()?;
    let rt = rs.to_ir_ty()?;
    if !is_int_ir_ty(&lt) || !is_int_ir_ty(&rt) {
        return None;
    }
    SmtSort::from_ir_ty(&arith_int_ty(&lt, l_lit, &rt, r_lit))
}

fn unify_bv_pair(lt: &EncTerm, rt: &EncTerm) -> Option<(String, String, SmtSort)> {
    let SmtSort::Bv {
        bits: lb,
        signed: ls,
    } = lt.sort
    else {
        return None;
    };
    let SmtSort::Bv {
        bits: rb,
        signed: rs,
    } = rt.sort
    else {
        return None;
    };
    // Match Backend Tier 1 C11 comparison rules: signed promotes to i64; unsigned keeps peer width
    // only when literals fit without truncation, otherwise promotes to u64.
    if ls || rs {
        return promote_bv_pair_64(lt, rt, false);
    }
    if let Some(lval) = lt.is_lit
        && rt.is_lit.is_none()
        && lit_fits_bv_sort(lval, rb, false)
    {
        return Some((bv_lit_i128(lval, rb), rt.expr.clone(), rt.sort));
    }
    if let Some(rval) = rt.is_lit
        && lt.is_lit.is_none()
        && lit_fits_bv_sort(rval, lb, false)
    {
        return Some((lt.expr.clone(), bv_lit_i128(rval, lb), lt.sort));
    }
    if lb == rb && lt.is_lit.is_none() && rt.is_lit.is_none() {
        return Some((lt.expr.clone(), rt.expr.clone(), lt.sort));
    }
    promote_bv_pair_64(lt, rt, true)
}

pub(crate) fn smt_ident(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len() + 4);
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            out.push(ch);
        } else {
            out.push('_');
        }
    }
    let reserved = matches!(
        out.as_str(),
        "let"
            | "and"
            | "or"
            | "not"
            | "xor"
            | "rem"
            | "abs"
            | "distinct"
            | "select"
            | "store"
            | "concat"
            | "extract"
            | "repeat"
            | "const"
            | "lambda"
            | "Bool"
            | "Int"
            | "Real"
            | "Array"
            | "BitVec"
            | "bvnot"
            | "bvand"
            | "bvor"
            | "bvxor"
            | "bvnand"
            | "bvnor"
            | "bvxnor"
            | "bvneg"
            | "bvadd"
            | "bvsub"
            | "bvmul"
            | "bvudiv"
            | "bvurem"
            | "bvsdiv"
            | "bvsrem"
            | "bvsmod"
            | "bvshl"
            | "bvlshr"
            | "bvashr"
            | "bvcomp"
            | "bvult"
            | "bvule"
            | "bvugt"
            | "bvuge"
            | "bvslt"
            | "bvsle"
            | "bvsgt"
            | "bvsge"
            | "zero_extend"
            | "sign_extend"
            | "rotate_left"
            | "rotate_right"
            | "to_real"
            | "to_int"
            | "is_int"
            | "DECIMAL"
            | "HEXADECIMAL"
            | "BINARY"
            | "STRING"
            | "NUMERAL"
            | "SYMBOL"
            | "ite"
            | "true"
            | "false"
            | "assert"
            | "exists"
            | "forall"
            | "as"
            | "par"
            | "match"
            | "result"
            | "div"
            | "mod"
            | "check-sat"
            | "echo"
            | "exit"
            | "push"
            | "pop"
            | "reset"
            | "_"
    );
    if out.is_empty() || reserved || out.as_bytes()[0].is_ascii_digit() {
        format!("sn_{out}")
    } else {
        out
    }
}

fn sanitize_filename(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' {
            out.push(ch);
        } else {
            out.push('_');
        }
    }
    if out.is_empty() { "fn".to_owned() } else { out }
}

/// Optional non-trapping and base-path reachability checks emitted alongside
/// an obligation whose path contains trapping integer arithmetic.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TrapReachabilityScripts {
    pub non_trapping_sat: String,
    pub base_path_sat: String,
}

/// Per-function `SMT-LIB 2.6` emission result, tracking coordinates where any path was skipped.
#[derive(Clone, Debug, Default)]
pub(crate) struct FnSmt2Result {
    pub obligations: Vec<Smt2Obligation>,
    pub trap_checks: Vec<Option<TrapReachabilityScripts>>,
    pub skipped_unsupported: usize,
    pub skipped_coords: BTreeSet<(&'static str, usize, usize)>,
    pub initial_syms: BTreeMap<String, String>,
}

/// Emits `SMT-LIB 2.6` (`QF_BV`) queries for one lowered function.
pub(crate) fn emit_function_smt2(
    module: &ModuleIr,
    func: &FnIr,
    target_unknown: Option<BTreeSet<(&'static str, usize, usize)>>,
) -> FnSmt2Result {
    let mut emitter = SmtEmitter::new(module, func, target_unknown);
    emitter.run();
    FnSmt2Result {
        obligations: emitter.obligations,
        trap_checks: emitter.trap_checks,
        skipped_unsupported: emitter.skipped_unsupported,
        skipped_coords: emitter.skipped_coords,
        initial_syms: emitter.initial_syms,
    }
}

/// Emits a `QF_BV` precondition satisfiability check for plain `requires`.
pub(crate) fn emit_requires_sat_smt2(module: &ModuleIr, func: &FnIr) -> Option<String> {
    if !func
        .contracts
        .iter()
        .any(|c| c.kind == ContractKind::Requires)
    {
        return None;
    }
    let emitter = SmtEmitter::new(module, func, None);
    let mut ctx = FnCtx::new();
    for (pname, pty, _) in &func.params {
        emitter.declare_ty(&mut ctx, pname, pty, 0);
    }
    let mut prior_mut_roots: BTreeSet<String> = BTreeSet::new();
    let mut prior_else_guards: Vec<String> = Vec::new();
    let mut prior_else_opaque = false;
    for ct in &func.contracts {
        if ct.kind != ContractKind::Requires {
            continue;
        }
        if ct.fallback.is_some() {
            emitter.collect_else_guard_traps(
                &mut ctx,
                &ct.expr,
                &mut prior_mut_roots,
                &mut prior_else_guards,
                &mut prior_else_opaque,
            );
        } else {
            emitter.assert_plain_requires_conjuncts(&mut ctx, &ct.expr, &mut prior_mut_roots);
        }
    }
    if ctx.asserts.is_empty() && ctx.trap_guards.is_empty() {
        return None;
    }
    let safe_fn = scrub_secret_text(&func.name).replace(['\n', '\r'], " ");
    let mut script = String::new();
    script.push_str("; Shulni Verify Lane V2 (QF_BV) precondition satisfiability check\n");
    script.push_str(&format!(
        "; fn: {safe_fn} | kind: SN_VERIFY_VACUOUS_REQUIRES\n"
    ));
    script.push_str("(set-logic QF_BV)\n");
    for decl in &ctx.decls {
        script.push_str(decl);
        script.push('\n');
    }
    for asrt in &ctx.asserts {
        script.push_str("(assert ");
        script.push_str(asrt);
        script.push_str(")\n");
    }
    for guard in &ctx.trap_guards {
        script.push_str("(assert ");
        script.push_str(guard);
        script.push_str(")\n");
    }
    script.push_str("(check-sat)\n");
    Some(script)
}

/// Emits `SMT-LIB 2.6` (`QF_BV`) queries for a lowered [`ModuleIr`].
pub fn emit_module_smt2(module: &ModuleIr, only_unknown: bool) -> Smt2EmitReport {
    let mut report = Smt2EmitReport::default();
    let module = &crate::domain::mark_for_vars(module);
    let summaries = only_unknown.then(|| build_module_summaries(module));
    for func in &module.functions {
        if is_opaque_secret_fn(module, func) {
            report.skipped_secret_fns = report.skipped_secret_fns.saturating_add(1);
            continue;
        }
        if is_vacuous_requires_v1(module, func) {
            report.skipped_unsupported_obligations =
                report.skipped_unsupported_obligations.saturating_add(1);
            continue;
        }
        let target_unknown = if let Some(ref mod_sum) = summaries {
            let analysis = analyze_function_with_summaries(module, func, mod_sum);
            let unk: BTreeSet<(&'static str, usize, usize)> = analysis
                .obligations
                .into_iter()
                .filter(|o| o.status == ObligationStatus::Unknown)
                .map(|o| (o.kind.as_str(), o.line, o.col))
                .collect();
            if unk.is_empty() {
                continue;
            }
            Some(unk)
        } else {
            None
        };
        let fn_res = emit_function_smt2(module, func, target_unknown);
        report.obligations.extend(fn_res.obligations);
        report.skipped_unsupported_obligations = report
            .skipped_unsupported_obligations
            .saturating_add(fn_res.skipped_unsupported);
    }
    report
}

/// Emits `SMT-LIB 2.6` (`QF_BV`) queries for one `.sn` source buffer.
pub fn emit_source_smt2(
    file: &str,
    src: &str,
    profile: TargetProfile,
    only_unknown: bool,
) -> Result<Smt2EmitReport, Vec<Diagnostic>> {
    let module = srx_sn::check_source_with_profile(file, src, profile)?;
    Ok(emit_module_smt2(&module, only_unknown))
}

/// Emits `SMT-LIB 2.6` (`QF_BV`) queries for a `sn.toml` package.
pub fn emit_package_smt2(
    manifest_path: &Path,
    profile: TargetProfile,
    only_unknown: bool,
) -> Result<Smt2EmitReport, Vec<Diagnostic>> {
    let (_pkg, module) = srx_sn::pkg::check_package_with_profile(manifest_path, profile)?;
    Ok(emit_module_smt2(&module, only_unknown))
}

fn is_safe_smt2_filename(name: &str) -> bool {
    !name.is_empty()
        && name.ends_with(".smt2")
        && name != "."
        && name != ".."
        && !name.contains("..")
        && !name.contains('/')
        && !name.contains('\\')
        && !name.contains('\0')
}

/// Writes emitted `.smt2` scripts into `out_dir` in deterministic order.
pub fn write_smt2_report(report: &Smt2EmitReport, out_dir: &Path) -> Result<Vec<PathBuf>, String> {
    crate::ensure_safe_dir_nofollow(out_dir, "smt2 out dir")?;
    let mut written = Vec::with_capacity(report.obligations.len());
    for obl in &report.obligations {
        if !is_safe_smt2_filename(&obl.filename) {
            return Err(scrub_secret_text(&format!(
                "unsafe smt2 output filename: '{}'",
                obl.filename
            )));
        }
        let path = out_dir.join(&obl.filename);
        crate::write_atomic_nofollow(&path, obl.script.as_bytes(), "smt2 output")?;
        written.push(path);
    }
    written.sort();
    Ok(written)
}

/// Exact `QF_BV` no-trap predicate for division and remainder.
fn bv_div_rem_no_trap_guard(le: &str, re: &str, bits: u32, signed: bool) -> Option<String> {
    if bits == 0 || bits > 64 {
        return None;
    }
    let zero = bv_lit_i128(0, bits);
    Some(if signed {
        let min_bv = bv_signed_min(bits);
        let neg_one = bv_all_ones(bits);
        format!("(and (distinct {re} {zero}) (not (and (= {le} {min_bv}) (= {re} {neg_one}))))")
    } else {
        format!("(distinct {re} {zero})")
    })
}

/// Exact `QF_BV` no-trap predicate for left and right shifts.
fn bv_shift_no_trap_guard(lhs_bits: u32, rt: &EncTerm) -> Option<String> {
    if lhs_bits == 0 || lhs_bits > 64 {
        return None;
    }
    let SmtSort::Bv {
        bits: rhs_bits,
        signed: rhs_signed,
    } = rt.sort
    else {
        return None;
    };
    let width_bv = bv_lit_u128(u128::from(lhs_bits), rhs_bits);
    Some(if rhs_signed {
        let zero = bv_lit_i128(0, rhs_bits);
        format!(
            "(and (bvsge {} {zero}) (bvslt {} {width_bv}))",
            rt.expr, rt.expr
        )
    } else {
        format!("(bvult {} {width_bv})", rt.expr)
    })
}

/// Exact `QF_BV` no-trap predicate for array bounds checks.
fn bv_bounds_no_trap_guard(idx_t: &EncTerm, len: usize) -> Option<String> {
    let SmtSort::Bv { bits, signed } = idx_t.sort else {
        return None;
    };
    if bits == 0 || bits > 64 {
        return None;
    }
    let len_u128 = u128::try_from(len).unwrap_or(u128::MAX);
    if signed {
        let signed_max = 1u128 << (bits - 1);
        let zero = bv_lit_i128(0, bits);
        if len_u128 >= signed_max {
            Some(format!("(bvsge {} {zero})", idx_t.expr))
        } else {
            let len_bv = bv_lit_u128(len_u128, bits);
            Some(format!(
                "(and (bvsge {} {zero}) (bvslt {} {len_bv}))",
                idx_t.expr, idx_t.expr
            ))
        }
    } else if bits < 128 && len_u128 >= (1u128 << bits) {
        None
    } else {
        let len_bv = bv_lit_u128(len_u128, bits);
        Some(format!("(bvult {} {len_bv})", idx_t.expr))
    }
}

/// Exact `QF_BV` no-overflow predicate for trapping `+`, `-`, and `*`.
fn bv_arith_no_overflow_guard(
    op: BinOp,
    le: &str,
    re: &str,
    bits: u32,
    signed: bool,
) -> Option<String> {
    if bits == 0 || bits > 64 {
        return None;
    }
    let bits_m1 = bits - 1;
    Some(match (op, signed) {
        (BinOp::Add, false) => format!("(bvuge (bvadd {le} {re}) {le})"),
        (BinOp::Sub, false) => format!("(bvuge {le} {re})"),
        (BinOp::Mul, false) => {
            let hi = 2 * bits - 1;
            format!(
                "(= ((_ extract {hi} {bits}) (bvmul ((_ zero_extend {bits}) {le}) ((_ zero_extend {bits}) {re}))) (_ bv0 {bits}))"
            )
        }
        (BinOp::Add, true) => format!(
            "(let ((sn_ovf (bvadd ((_ sign_extend 1) {le}) ((_ sign_extend 1) {re})))) (= ((_ extract {bits} {bits}) sn_ovf) ((_ extract {bits_m1} {bits_m1}) sn_ovf)))"
        ),
        (BinOp::Sub, true) => format!(
            "(let ((sn_ovf (bvsub ((_ sign_extend 1) {le}) ((_ sign_extend 1) {re})))) (= ((_ extract {bits} {bits}) sn_ovf) ((_ extract {bits_m1} {bits_m1}) sn_ovf)))"
        ),
        (BinOp::Mul, true) => format!(
            "(let ((sn_ovf (bvmul ((_ sign_extend {bits}) {le}) ((_ sign_extend {bits}) {re})))) (= sn_ovf ((_ sign_extend {bits}) ((_ extract {bits_m1} 0) sn_ovf))))"
        ),
        _ => return None,
    })
}

/// Exact `QF_BV` predicate asserting that `term` fits in `dst` without wrapping.
fn bv_fits_sort_guard(term: &EncTerm, dst: SmtSort) -> Option<String> {
    if term.sort == dst {
        return None;
    }
    let SmtSort::Bv {
        bits: src_bits,
        signed: src_signed,
    } = term.sort
    else {
        return None;
    };
    let SmtSort::Bv {
        bits: dst_bits,
        signed: dst_signed,
    } = dst
    else {
        return None;
    };
    if src_bits < dst_bits && (src_signed == dst_signed || (!src_signed && dst_signed)) {
        return None;
    }
    let expr = &term.expr;
    match (src_signed, dst_signed) {
        (false, false) => {
            let max_dst = bv_lit_u128((1u128 << dst_bits) - 1, src_bits);
            Some(format!("(bvule {expr} {max_dst})"))
        }
        (false, true) => {
            let max_dst = bv_lit_u128((1u128 << (dst_bits - 1)) - 1, src_bits);
            Some(format!("(bvule {expr} {max_dst})"))
        }
        (true, false) => {
            let zero = bv_lit_i128(0, src_bits);
            let nonneg = format!("(bvsge {expr} {zero})");
            if dst_bits >= src_bits {
                Some(nonneg)
            } else {
                let max_dst = bv_lit_u128((1u128 << dst_bits) - 1, src_bits);
                Some(format!("(and {nonneg} (bvsle {expr} {max_dst}))"))
            }
        }
        (true, true) => {
            let lo = bv_lit_i128(-(1_i128 << (dst_bits - 1)), src_bits);
            let hi = bv_lit_i128((1_i128 << (dst_bits - 1)) - 1, src_bits);
            Some(format!("(and (bvsge {expr} {lo}) (bvsle {expr} {hi}))"))
        }
    }
}

fn conjoin_smt_bools(mut guards: Vec<String>) -> String {
    if guards.len() == 1 {
        guards.pop().unwrap_or_else(|| "true".to_owned())
    } else {
        format!("(and {})", guards.join(" "))
    }
}

fn disjoin_smt_bools(mut guards: Vec<String>) -> String {
    if guards.len() == 1 {
        guards.pop().unwrap_or_else(|| "false".to_owned())
    } else {
        format!("(or {})", guards.join(" "))
    }
}

#[allow(clippy::too_many_arguments)]
fn merge_branch_trap_guards(
    ctx: &mut FnCtx,
    cond_expr: Option<&str>,
    base_decls: usize,
    base_guards: usize,
    t_ctx: &FnCtx,
    t_assert_start: usize,
    e_ctx: &FnCtx,
    e_assert_start: usize,
) {
    let t_new_guards = &t_ctx.trap_guards[base_guards..];
    let e_new_guards = &e_ctx.trap_guards[base_guards..];
    let Some(cond_expr) = cond_expr else {
        if !t_new_guards.is_empty() && !e_new_guards.is_empty() {
            ctx.decls.extend(t_ctx.decls[base_decls..].iter().cloned());
            ctx.decls.extend(e_ctx.decls[base_decls..].iter().cloned());
            ctx.declared_syms
                .extend(t_ctx.declared_syms.iter().cloned());
            ctx.declared_syms
                .extend(e_ctx.declared_syms.iter().cloned());
            ctx.next_ssa = ctx.next_ssa.max(t_ctx.next_ssa).max(e_ctx.next_ssa);
            ctx.next_fresh = ctx.next_fresh.max(t_ctx.next_fresh).max(e_ctx.next_fresh);
            let mut t_terms = t_ctx.asserts[t_assert_start..].to_vec();
            t_terms.extend(t_new_guards.iter().cloned());
            let mut e_terms = e_ctx.asserts[e_assert_start..].to_vec();
            e_terms.extend(e_new_guards.iter().cloned());
            ctx.push_trap_guard(disjoin_smt_bools(vec![
                conjoin_smt_bools(t_terms),
                conjoin_smt_bools(e_terms),
            ]));
        }
        return;
    };
    if !t_new_guards.is_empty() {
        ctx.decls.extend(t_ctx.decls[base_decls..].iter().cloned());
        ctx.declared_syms
            .extend(t_ctx.declared_syms.iter().cloned());
        ctx.next_ssa = ctx.next_ssa.max(t_ctx.next_ssa);
        ctx.next_fresh = ctx.next_fresh.max(t_ctx.next_fresh);
        let t_new_asserts = &t_ctx.asserts[t_assert_start..];
        if !t_new_asserts.is_empty() {
            let body = conjoin_smt_bools(t_new_asserts.to_vec());
            ctx.asserts.push(format!("(=> {cond_expr} {body})"));
        }
        let guard_body = conjoin_smt_bools(t_new_guards.to_vec());
        ctx.push_trap_guard(format!("(=> {cond_expr} {guard_body})"));
    }
    if !e_new_guards.is_empty() {
        ctx.decls.extend(e_ctx.decls[base_decls..].iter().cloned());
        ctx.declared_syms
            .extend(e_ctx.declared_syms.iter().cloned());
        ctx.next_ssa = ctx.next_ssa.max(e_ctx.next_ssa);
        ctx.next_fresh = ctx.next_fresh.max(e_ctx.next_fresh);
        let e_new_asserts = &e_ctx.asserts[e_assert_start..];
        if !e_new_asserts.is_empty() {
            let body = conjoin_smt_bools(e_new_asserts.to_vec());
            ctx.asserts.push(format!("(=> (not {cond_expr}) {body})"));
        }
        let guard_body = conjoin_smt_bools(e_new_guards.to_vec());
        ctx.push_trap_guard(format!("(=> (not {cond_expr}) {guard_body})"));
    }
}

/// Discards the bits of a bit operation above the width of its type `ty`.
fn truncate_term(term: String, ty: Option<IrTy>, sort: SmtSort) -> (String, SmtSort) {
    match ty.and_then(|t| SmtSort::from_ir_ty(&t)) {
        Some(narrow @ SmtSort::Bv { bits, .. }) if bits < 64 => {
            (format!("((_ extract {} 0) {term})", bits - 1), narrow)
        }
        Some(wide @ SmtSort::Bv { .. }) => (term, wide),
        _ => (term, sort),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    fn unique_temp_dir(tag: &str) -> PathBuf {
        static TEST_SEQ: AtomicU64 = AtomicU64::new(0);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!(
            "sn-verify-smt2-{tag}-{}-{nanos}-{seq}",
            std::process::id()
        ))
    }

    fn sample_report(filename: &str) -> Smt2EmitReport {
        Smt2EmitReport {
            obligations: vec![Smt2Obligation {
                fn_name: "f".to_owned(),
                kind: ObligationKind::Bounds,
                line: 1,
                col: 1,
                filename: filename.to_owned(),
                script: "(check-sat)\n".to_owned(),
            }],
            skipped_secret_fns: 0,
            skipped_unsupported_obligations: 0,
        }
    }

    #[test]
    fn write_smt2_report_writes_regular_files() -> Result<(), String> {
        let dir = unique_temp_dir("ok");
        let report = sample_report("0001_f.smt2");
        let paths = write_smt2_report(&report, &dir)?;
        assert_eq!(paths.len(), 1);
        assert_eq!(
            fs::read_to_string(&paths[0]).map_err(|e| e.to_string())?,
            "(check-sat)\n"
        );
        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn write_smt2_report_rejects_symlinks() -> Result<(), String> {
        use std::os::unix::fs::symlink;

        let root = unique_temp_dir("sym");
        let real_dir = root.join("real");
        fs::create_dir_all(&real_dir).map_err(|e| e.to_string())?;
        let report = sample_report("0001_f.smt2");

        let link_dir = root.join("link_dir");
        symlink(&real_dir, &link_dir).map_err(|e| e.to_string())?;
        assert!(write_smt2_report(&report, &link_dir).is_err());

        let outside = root.join("outside.smt2");
        fs::write(&outside, "keep").map_err(|e| e.to_string())?;
        symlink(&outside, real_dir.join("0001_f.smt2")).map_err(|e| e.to_string())?;
        assert!(write_smt2_report(&report, &real_dir).is_err());
        assert_eq!(
            fs::read_to_string(&outside).map_err(|e| e.to_string())?,
            "keep"
        );

        let nested_via_link = link_dir.join("nested_out");
        assert!(write_smt2_report(&report, &nested_via_link).is_err());
        assert!(!real_dir.join("nested_out").exists());

        let _ = fs::remove_dir_all(&root);
        Ok(())
    }
}
