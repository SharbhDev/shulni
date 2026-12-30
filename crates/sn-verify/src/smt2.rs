//! Zero-dependency `SMT-LIB 2.6` (`QF_BV`) obligation encoder for `Verify Lane V2` Phase 1.
//!
//! Default mode emits `.smt2` scripts only for obligations left `unknown` by `Verify Lane V1`.
//! No solver binary is required and `@crypto_leaf` / `Secret<T>` functions are skipped (`SN-INV-01`).

use crate::analyzer::{
    MutRefEnv, ObligationKind, ObligationStatus, analyze_function_with_summaries,
    build_module_summaries, build_path_expr, collect_call_arg_mut_roots, collect_expr_mutated,
    collect_mutated, eval_module_consts, expr_contains_break, expr_mentions_any_ident,
    is_opaque_secret_fn, is_vacuous_requires_v1, match_arm_binding_ty, path_is_mutated,
    stmts_contain_break, unwrap_ref_ty,
};
use crate::domain::{
    IntBuiltin, arith_int_ty, expr_to_path, int_builtin_ret_ty, is_int_ir_ty, is_int_literal_expr,
    is_signed_int_ir_ty, parse_int_builtin,
};
use crate::json_escape;
use crate::nested::{enclosing_arm_tys, is_nested, nested_tys};
use crate::scrub::scrub_secret_text;
use srx_sn::frontend::{BinOp, Diagnostic, Expr, MatchArm, Stmt, UnOp};
use srx_sn::ir::{ContractKind, FnIr, IrTy, ModuleIr, TargetProfile};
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
            ssa: BTreeMap::new(),
            var_tys: BTreeMap::new(),
            declared_syms: BTreeSet::new(),
            initial_syms: BTreeMap::new(),
            shadowed_names: BTreeSet::new(),
            next_ssa: 0,
            next_fresh: 0,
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
    const_sorts: BTreeMap<String, SmtSort>,
    target_unknown: Option<BTreeSet<(&'static str, usize, usize)>>,
    obligations: Vec<Smt2Obligation>,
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
        let consts = eval_module_consts(module);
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
            const_sorts,
            target_unknown,
            obligations: Vec::new(),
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
        script.push_str("; Negated obligation (unsat proves safety)\n");
        script.push_str("(assert ");
        script.push_str(negated);
        script.push_str(")\n");
        script.push_str("(check-sat)\n");
        script.push_str("(get-model)\n");

        self.obligations.push(Smt2Obligation {
            fn_name: self.func.name.clone(),
            kind,
            line,
            col,
            filename,
            script,
        });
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
                } else if !is_int_literal_expr(inner)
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
            } if is_nested(&ctx.var_tys) => self.resolve_expr_ty(ctx, inner),
            Expr::Unary {
                op: UnOp::BitNot, ..
            } => Some(IrTy::U64),
            Expr::Bin {
                op: BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor | BinOp::Shl | BinOp::Shr,
                lhs,
                ..
            } if is_nested(&ctx.var_tys) => self.resolve_expr_ty(ctx, lhs),
            Expr::Bin {
                op: BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor | BinOp::Shl | BinOp::Shr,
                ..
            } => Some(IrTy::U64),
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
            Expr::If {
                then_body,
                else_body,
                ..
            } => {
                if else_body.is_empty() {
                    return None;
                }
                let is_exit = |body: &[Stmt]| {
                    matches!(
                        body.last(),
                        Some(Stmt::Return { .. } | Stmt::Break(_) | Stmt::Continue(_))
                    )
                };
                let tail_ty = |body: &[Stmt]| -> Option<IrTy> {
                    let Stmt::Expr(e) = body.last()? else {
                        return None;
                    };
                    if body.len() == 1 {
                        return self
                            .resolve_arm_ty(&self.enclosing_arm_ctx(ctx, std::iter::empty()), e);
                    }
                    let mut arm_ctx = ctx.clone();
                    for stmt in &body[..body.len() - 1] {
                        if let Stmt::Let {
                            name, ty, value, ..
                        } = stmt
                        {
                            let let_ty = ty
                                .as_ref()
                                .map(IrTy::from_surface)
                                .or_else(|| self.resolve_expr_ty(&arm_ctx, value));
                            let fallback_sort = let_ty
                                .is_none()
                                .then(|| self.infer_expr_sort(&arm_ctx, value))
                                .flatten();
                            arm_ctx.remove_prefix(name);
                            arm_ctx.shadowed_names.insert(name.clone());
                            if let Some(t) = let_ty {
                                arm_ctx.var_tys.insert(name.clone(), t.clone());
                                if let Some(sort) = SmtSort::from_ir_ty(unwrap_ref_ty(&t)) {
                                    arm_ctx.ssa.insert(name.clone(), (name.clone(), sort));
                                }
                            } else if let Some(sort) = fallback_sort {
                                arm_ctx.ssa.insert(name.clone(), (name.clone(), sort));
                            }
                        }
                    }
                    arm_ctx.var_tys = nested_tys(&arm_ctx.var_tys);
                    self.resolve_arm_ty(&arm_ctx, e)
                };
                match (is_exit(then_body), is_exit(else_body)) {
                    (true, true) => None,
                    (true, false) => tail_ty(else_body),
                    (false, true) => tail_ty(then_body),
                    (false, false) => {
                        let tt = tail_ty(then_body)?;
                        let et = tail_ty(else_body)?;
                        unify_ref_or_int_ty(tt, et)
                    }
                }
            }
            Expr::Match {
                scrutinee, arms, ..
            } => {
                if arms.is_empty() {
                    return None;
                }
                let scrut_ty = self.resolve_expr_ty(ctx, scrutinee);
                let mut acc: Option<IrTy> = None;
                for (idx, arm) in arms.iter().enumerate() {
                    let arm_ctx = self.match_arm_ctx(ctx, scrut_ty.as_ref(), arm);
                    let arm_ty = self.resolve_arm_ty(&arm_ctx, &arm.expr);
                    acc = if idx == 0 {
                        arm_ty
                    } else {
                        unify_ref_or_int_ty(acc?, arm_ty?)
                    };
                    acc.as_ref()?;
                }
                acc
            }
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
                .and_then(|e| {
                    self.resolve_expr_ty(&self.enclosing_arm_ctx(ctx, std::iter::empty()), e)
                })
                .map(|el| IrTy::Array(Box::new(el), items.len())),
            Expr::ArrayRepeat { value, len, .. } => self
                .resolve_expr_ty(&self.enclosing_arm_ctx(ctx, std::iter::empty()), value)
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

    fn resolve_c11_raw_ty(&self, ctx: &FnCtx, expr: &Expr) -> Option<IrTy> {
        match expr {
            Expr::Unary {
                op: UnOp::BitNot,
                expr: inner,
                ..
            } => self.resolve_c11_raw_ty(ctx, inner),
            Expr::Bin {
                op: BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem,
                lhs,
                rhs,
                ..
            } => {
                let lt = self.resolve_c11_raw_ty(ctx, lhs)?;
                let rt = self.resolve_c11_raw_ty(ctx, rhs)?;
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
                    unify_ref_or_int_ty(lt, rt)
                }
            }
            Expr::Bin {
                op: BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor | BinOp::Shl | BinOp::Shr,
                lhs,
                rhs,
                ..
            } => {
                let lt = self.resolve_c11_raw_ty(ctx, lhs);
                if matches!(lt, Some(IrTy::Unit)) {
                    self.resolve_c11_raw_ty(ctx, rhs)
                } else {
                    lt
                }
            }
            _ => self.resolve_expr_ty(ctx, expr),
        }
    }

    fn resolve_arm_ty(&self, ctx: &FnCtx, expr: &Expr) -> Option<IrTy> {
        let ty = self.resolve_c11_raw_ty(ctx, expr)?;
        let is_wide_op = matches!(
            expr,
            Expr::Bin {
                op: BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor | BinOp::Shl | BinOp::Shr,
                ..
            } | Expr::Unary {
                op: UnOp::BitNot,
                ..
            }
        );
        if is_wide_op && matches!(unwrap_ref_ty(&ty), IrTy::U8 | IrTy::U16 | IrTy::U32) {
            Some(IrTy::U64)
        } else {
            Some(ty)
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
                if !is_int_literal_expr(inner)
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
            Expr::Try(_, _) => self
                .resolve_expr_ty(ctx, expr)
                .and_then(|t| SmtSort::from_ir_ty(unwrap_ref_ty(&t))),
            Expr::Unary {
                op: UnOp::BitNot, ..
            } => Some(SmtSort::Bv {
                bits: 64,
                signed: false,
            }),
            Expr::Bin {
                op: BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor | BinOp::Shl | BinOp::Shr,
                ..
            } => Some(SmtSort::Bv {
                bits: 64,
                signed: false,
            }),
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
            Expr::If {
                then_body,
                else_body,
                ..
            } => {
                if else_body.is_empty() {
                    return None;
                }
                let is_exit = |body: &[Stmt]| {
                    matches!(
                        body.last(),
                        Some(Stmt::Return { .. } | Stmt::Break(_) | Stmt::Continue(_))
                    )
                };
                let tail_sort = |body: &[Stmt]| -> Option<SmtSort> {
                    let Stmt::Expr(e) = body.last()? else {
                        return None;
                    };
                    if body.len() == 1 {
                        return self
                            .infer_arm_sort(&self.enclosing_arm_ctx(ctx, std::iter::empty()), e);
                    }
                    let mut arm_ctx = ctx.clone();
                    for stmt in &body[..body.len() - 1] {
                        if let Stmt::Let {
                            name, ty, value, ..
                        } = stmt
                        {
                            let let_ty = ty
                                .as_ref()
                                .map(IrTy::from_surface)
                                .or_else(|| self.resolve_expr_ty(&arm_ctx, value));
                            let fallback_sort = let_ty
                                .is_none()
                                .then(|| self.infer_expr_sort(&arm_ctx, value))
                                .flatten();
                            arm_ctx.remove_prefix(name);
                            arm_ctx.shadowed_names.insert(name.clone());
                            if let Some(t) = let_ty {
                                arm_ctx.var_tys.insert(name.clone(), t.clone());
                                if let Some(sort) = SmtSort::from_ir_ty(unwrap_ref_ty(&t)) {
                                    arm_ctx.ssa.insert(name.clone(), (name.clone(), sort));
                                }
                            } else if let Some(sort) = fallback_sort {
                                arm_ctx.ssa.insert(name.clone(), (name.clone(), sort));
                            }
                        }
                    }
                    arm_ctx.var_tys = nested_tys(&arm_ctx.var_tys);
                    self.infer_arm_sort(&arm_ctx, e)
                };
                match (is_exit(then_body), is_exit(else_body)) {
                    (true, true) => None,
                    (true, false) => tail_sort(else_body),
                    (false, true) => tail_sort(then_body),
                    (false, false) => unify_smt_sorts(tail_sort(then_body), tail_sort(else_body)),
                }
            }
            Expr::Match {
                scrutinee, arms, ..
            } => {
                if arms.is_empty() {
                    return None;
                }
                let scrut_ty = self.resolve_expr_ty(ctx, scrutinee);
                let mut acc: Option<SmtSort> = None;
                for (idx, arm) in arms.iter().enumerate() {
                    let arm_ctx = self.match_arm_ctx(ctx, scrut_ty.as_ref(), arm);
                    let arm_sort = self.infer_arm_sort(&arm_ctx, &arm.expr);
                    acc = if idx == 0 {
                        arm_sort
                    } else {
                        unify_smt_sorts(acc, arm_sort)
                    };
                    acc?;
                }
                acc
            }
            _ => None,
        }
    }

    fn infer_c11_raw_sort(&self, ctx: &FnCtx, expr: &Expr) -> Option<SmtSort> {
        match expr {
            Expr::Unary {
                op: UnOp::BitNot,
                expr: inner,
                ..
            } => self.infer_c11_raw_sort(ctx, inner),
            Expr::Bin {
                op: BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem,
                lhs,
                rhs,
                ..
            } => {
                let ls = self.infer_c11_raw_sort(ctx, lhs)?;
                let rs = self.infer_c11_raw_sort(ctx, rhs)?;
                arith_bv_sort(ls, is_int_literal_expr(lhs), rs, is_int_literal_expr(rhs))
            }
            Expr::Bin {
                op: BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor | BinOp::Shl | BinOp::Shr,
                lhs,
                ..
            } => self.infer_c11_raw_sort(ctx, lhs),
            _ => self.infer_expr_sort(ctx, expr),
        }
    }

    /// The context the emitter types an arm value in. See [`enclosing_arm_tys`].
    fn enclosing_arm_ctx<'n>(&self, ctx: &FnCtx, bound: impl Iterator<Item = &'n str>) -> FnCtx {
        let mut arm_ctx = ctx.clone();
        let is_local = |n: &str| ctx.ssa.contains_key(n) || ctx.shadowed_names.contains(n);
        for (name, ty) in enclosing_arm_tys(self.module, &ctx.var_tys, is_local, bound) {
            if ctx.var_tys.contains_key(&name) || ctx.ssa.contains_key(&name) {
                continue;
            }
            if let Some(sort) = SmtSort::from_ir_ty(&ty) {
                arm_ctx.ssa.insert(name.clone(), (name.clone(), sort));
            }
            arm_ctx.var_tys.insert(name, ty);
        }
        arm_ctx
    }

    /// The context the emitter types one `match` arm value in.
    fn match_arm_ctx(&self, ctx: &FnCtx, scrut_ty: Option<&IrTy>, arm: &MatchArm) -> FnCtx {
        match &arm.binding {
            Some(b)
                if !is_nested(&ctx.var_tys) || matches!(&arm.expr, Expr::Ident(n, _) if n == b) =>
            {
                let mut arm_ctx = ctx.clone();
                arm_ctx.var_tys = nested_tys(&ctx.var_tys);
                arm_ctx.remove_prefix(b);
                arm_ctx.shadowed_names.insert(b.clone());
                if let Some(b_ty) =
                    scrut_ty.and_then(|st| match_arm_binding_ty(self.module, st, arm))
                {
                    if let Some(sort) = SmtSort::from_ir_ty(unwrap_ref_ty(&b_ty)) {
                        arm_ctx.ssa.insert(b.clone(), (b.clone(), sort));
                    }
                    arm_ctx.var_tys.insert(b.clone(), b_ty);
                }
                arm_ctx
            }
            binding => self.enclosing_arm_ctx(ctx, binding.iter().map(String::as_str)),
        }
    }

    fn infer_arm_sort(&self, ctx: &FnCtx, expr: &Expr) -> Option<SmtSort> {
        let sort = self.infer_c11_raw_sort(ctx, expr)?;
        let is_wide_op = matches!(
            expr,
            Expr::Bin {
                op: BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor | BinOp::Shl | BinOp::Shr,
                ..
            } | Expr::Unary {
                op: UnOp::BitNot,
                ..
            }
        );
        if is_wide_op && matches!(sort, SmtSort::Bv { bits, signed: false } if bits <= 32) {
            Some(SmtSort::Bv {
                bits: 64,
                signed: false,
            })
        } else {
            Some(sort)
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
                } else {
                    None
                }
            }
            Expr::Field { .. } => {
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
                let IrTy::Array(elem, _) = unwrap_ref_ty(&tgt) else {
                    return None;
                };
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
                        if !is_int_literal_expr(inner)
                            && matches!(t.sort, SmtSort::Bv { signed: true, .. })
                        {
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
                        Some(EncTerm {
                            expr: format!("(bvnot {coerced})"),
                            sort: target,
                            is_lit: None,
                        })
                    }
                    _ => None,
                }
            }
            Expr::Bin { op, lhs, rhs, .. } => {
                let lt = self.encode_expr(ctx, lhs)?;
                let rt = self.encode_expr(ctx, rhs)?;
                if matches!(op, BinOp::And | BinOp::Or) {
                    if lt.sort != SmtSort::Bool || rt.sort != SmtSort::Bool {
                        return None;
                    }
                    let smt_op = if *op == BinOp::And { "and" } else { "or" };
                    return Some(EncTerm {
                        expr: format!("({smt_op} {} {})", lt.expr, rt.expr),
                        sort: SmtSort::Bool,
                        is_lit: None,
                    });
                }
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
                let (le, re, common_sort) = match op {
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
                        let le = coerce_term_to_sort(&lt, target)?;
                        let re = coerce_term_to_sort(&rt, target)?;
                        (le, re, target)
                    }
                    BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor | BinOp::Shl | BinOp::Shr => {
                        promote_bv_pair_64(&lt, &rt, true)?
                    }
                    _ => unify_bv_pair(&lt, &rt)?,
                };
                let signed = matches!(common_sort, SmtSort::Bv { signed: true, .. });
                let (expr, sort) = match op {
                    BinOp::Add => (format!("(bvadd {le} {re})"), common_sort),
                    BinOp::Sub => (format!("(bvsub {le} {re})"), common_sort),
                    BinOp::Mul => (format!("(bvmul {le} {re})"), common_sort),
                    BinOp::BitAnd => (format!("(bvand {le} {re})"), common_sort),
                    BinOp::BitOr => (format!("(bvor {le} {re})"), common_sort),
                    BinOp::BitXor => (format!("(bvxor {le} {re})"), common_sort),
                    BinOp::Shl => (format!("(bvshl {le} {re})"), common_sort),
                    BinOp::Shr => (format!("(bvlshr {le} {re})"), common_sort),
                    BinOp::Div => {
                        let s = if signed { "bvsdiv" } else { "bvudiv" };
                        (format!("({s} {le} {re})"), common_sort)
                    }
                    BinOp::Rem => {
                        let s = if signed { "bvsrem" } else { "bvurem" };
                        (format!("({s} {le} {re})"), common_sort)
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
                let tt = self.encode_expr_expected(ctx, te, Some(target))?;
                let et = self.encode_expr_expected(ctx, ee, Some(target))?;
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
        line: usize,
        col: usize,
    ) {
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
        let pair = if is_div {
            let w_sort = self
                .resolve_expr_ty(
                    ctx,
                    &Expr::Bin {
                        op: BinOp::Div,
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
            w_sort.and_then(|target| {
                let le = coerce_term_to_sort(&lt, target)?;
                let re = coerce_term_to_sort(&rt, target)?;
                Some((le, re, target))
            })
        } else {
            promote_bv_pair_64(&lt, &rt, false)
        };
        let Some((le, re, common_sort)) = pair else {
            self.record_skipped(ObligationKind::DivZero, line, col);
            return;
        };
        let SmtSort::Bv { bits, signed } = common_sort else {
            self.record_skipped(ObligationKind::DivZero, line, col);
            return;
        };
        let zero = bv_lit_i128(0, bits);
        let neg = if signed {
            let min_bv = bv_signed_min(bits);
            let neg_one = bv_all_ones(bits);
            format!("(or (= {re} {zero}) (and (= {le} {min_bv}) (= {re} {neg_one})))")
        } else {
            format!("(= {re} {zero})")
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
            let mutates = self.expr_has_mutation(&ct.expr);
            self.walk_expr(&mut r_ctx, &ct.expr);
            if !self.should_emit(ObligationKind::Ensures, ct.span.line, ct.span.col) {
                continue;
            }
            if mutates {
                self.record_skipped(ObligationKind::Ensures, ct.span.line, ct.span.col);
                continue;
            }
            match self.encode_expr(&mut r_ctx, &ct.expr) {
                Some(et) if et.sort == SmtSort::Bool => {
                    let neg = format!("(not {})", et.expr);
                    self.emit_query(
                        &r_ctx,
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
            }
            Expr::Bin { op, lhs, rhs, span } => {
                self.walk_expr(ctx, lhs);
                match op {
                    BinOp::And => {
                        let mut lhs_muts = BTreeSet::new();
                        collect_expr_mutated(lhs, &self.mut_ref_env, &mut lhs_muts);
                        let mut refined = ctx.clone();
                        if lhs_muts.is_empty()
                            && let Some(lt) = self.encode_expr(&mut refined, lhs)
                            && lt.sort == SmtSort::Bool
                        {
                            refined.asserts.push(lt.expr);
                        }
                        self.walk_expr(&mut refined, rhs);
                        let mut rhs_muts = BTreeSet::new();
                        collect_expr_mutated(rhs, &self.mut_ref_env, &mut rhs_muts);
                        for m in &rhs_muts {
                            ctx.havoc_prefix(m);
                        }
                    }
                    BinOp::Or => {
                        let mut lhs_muts = BTreeSet::new();
                        collect_expr_mutated(lhs, &self.mut_ref_env, &mut lhs_muts);
                        let mut refined = ctx.clone();
                        if lhs_muts.is_empty()
                            && let Some(lt) = self.encode_expr(&mut refined, lhs)
                            && lt.sort == SmtSort::Bool
                        {
                            refined.asserts.push(format!("(not {})", lt.expr));
                        }
                        self.walk_expr(&mut refined, rhs);
                        let mut rhs_muts = BTreeSet::new();
                        collect_expr_mutated(rhs, &self.mut_ref_env, &mut rhs_muts);
                        for m in &rhs_muts {
                            ctx.havoc_prefix(m);
                        }
                    }
                    BinOp::Div | BinOp::Rem => {
                        self.walk_expr(ctx, rhs);
                        self.emit_div(ctx, lhs, rhs, *op == BinOp::Div, span.line, span.col);
                    }
                    BinOp::Shl | BinOp::Shr => {
                        self.walk_expr(ctx, rhs);
                        self.emit_shift(ctx, lhs, rhs, span.line, span.col);
                    }
                    _ => {
                        self.walk_expr(ctx, rhs);
                    }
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
                for arm in arms {
                    let mut arm_ctx = ctx.clone();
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
                    collect_expr_mutated(&arm.expr, &self.mut_ref_env, &mut mutated);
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
                let mut t_ctx = ctx.clone();
                if let Some(ref c) = c_smt {
                    t_ctx.asserts.push(c.clone());
                }
                let mut e_ctx = ctx.clone();
                if let Some(ref c) = c_smt {
                    e_ctx.asserts.push(format!("(not {c})"));
                }
                let _ = self.walk_stmts(then_body, &mut t_ctx, false);
                let _ = self.walk_stmts(else_body, &mut e_ctx, false);
                let mut mutated = BTreeSet::new();
                collect_mutated(then_body, &self.mut_ref_env, &mut mutated);
                collect_mutated(else_body, &self.mut_ref_env, &mut mutated);
                for m in &mutated {
                    ctx.havoc_prefix(m);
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
                                    span.line,
                                    span.col,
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
                                    span.line,
                                    span.col,
                                );
                            }
                            BinOp::Shl | BinOp::Shr => {
                                self.emit_shift(ctx, &lhs_elem, value, span.line, span.col);
                            }
                            _ => {}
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
                    if matches!(start_sort, Some(SmtSort::Bv { .. }))
                        && matches!(end_sort, Some(SmtSort::Bv { .. }))
                    {
                        let is_signed =
                            matches!(start_sort, Some(SmtSort::Bv { signed: true, .. }))
                                || matches!(end_sort, Some(SmtSort::Bv { signed: true, .. }));
                        let loop_sort = SmtSort::Bv {
                            bits: 64,
                            signed: is_signed,
                        };
                        let loop_ty = if is_signed { IrTy::I64 } else { IrTy::U64 };
                        let (ge_op, lt_op) = if is_signed {
                            ("bvsge", "bvslt")
                        } else {
                            ("bvuge", "bvult")
                        };
                        let var_mutated = path_is_mutated(var, &mutated);
                        let iv_sym = b_ctx.fresh_sym(var, loop_sort);
                        b_ctx.var_tys.insert(var.clone(), loop_ty);
                        b_ctx.ssa.insert(var.clone(), (iv_sym.clone(), loop_sort));
                        if !var_mutated
                            && let Some(ref st) = s_enc
                            && let Some(sc) = coerce_term_to_sort(st, loop_sort)
                        {
                            b_ctx.asserts.push(format!("({ge_op} {iv_sym} {sc})"));
                        }
                        if let Some(ref et) = e_enc
                            && let Some(ec) = coerce_term_to_sort(et, loop_sort)
                        {
                            b_ctx.asserts.push(format!("({lt_op} {iv_sym} {ec})"));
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
                    if !stmts_contain_break(body)
                        && !expr_contains_break(cond)
                        && let Some(c) = c_smt
                    {
                        ctx.asserts.push(format!("(not {c})"));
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
                        let mut t_ctx = ctx.clone();
                        if let Some(ref c) = c_smt {
                            t_ctx.asserts.push(c.clone());
                        }
                        let mut e_ctx = ctx.clone();
                        if let Some(ref c) = c_smt {
                            e_ctx.asserts.push(format!("(not {c})"));
                        }
                        let branch_tail = check_tail_return && is_last && !else_body.is_empty();
                        let t_exit = self.walk_stmts(then_body, &mut t_ctx, branch_tail);
                        let e_exit = self.walk_stmts(else_body, &mut e_ctx, branch_tail);
                        match (t_exit, e_exit) {
                            (true, true) => {
                                always_exits = true;
                                break;
                            }
                            (true, false) => *ctx = e_ctx,
                            (false, true) => *ctx = t_ctx,
                            (false, false) => {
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
                let mut cond_muts = BTreeSet::new();
                collect_expr_mutated(&ct.expr, &self.mut_ref_env, &mut cond_muts);
                if !cond_muts.is_empty() {
                    for m in &cond_muts {
                        if let Some(root) = m.split('.').next() {
                            prior_mut_roots.insert(root.to_owned());
                        }
                        ctx.havoc_prefix(m);
                    }
                } else if (prior_mut_roots.is_empty()
                    || !expr_mentions_any_ident(&ct.expr, &prior_mut_roots))
                    && let Some(req_t) = self.encode_expr(&mut ctx, &ct.expr)
                    && req_t.sort == SmtSort::Bool
                {
                    ctx.asserts.push(req_t.expr);
                }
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

fn unify_ref_or_int_ty(a: IrTy, b: IrTy) -> Option<IrTy> {
    if let (
        IrTy::Ref {
            is_mut: am,
            inner: ai,
        },
        IrTy::Ref {
            is_mut: bm,
            inner: bi,
        },
    ) = (&a, &b)
    {
        return (ai == bi).then(|| IrTy::Ref {
            is_mut: *am && *bm,
            inner: ai.clone(),
        });
    }
    if matches!(a, IrTy::Ref { .. }) || matches!(b, IrTy::Ref { .. }) {
        return None;
    }
    if matches!(a, IrTy::Unit) {
        return Some(b);
    }
    if matches!(b, IrTy::Unit) {
        return Some(a);
    }
    let is_int = |t: &IrTy| {
        matches!(
            t,
            IrTy::U8
                | IrTy::U16
                | IrTy::U32
                | IrTy::U64
                | IrTy::I8
                | IrTy::I16
                | IrTy::I32
                | IrTy::I64
        )
    };
    let is_signed = |t: &IrTy| matches!(t, IrTy::I8 | IrTy::I16 | IrTy::I32 | IrTy::I64);
    if is_int(&a) && is_int(&b) {
        if is_signed(&a) || is_signed(&b) {
            return Some(IrTy::I64);
        }
        return Some(a);
    }
    (a == b).then_some(a)
}

fn unify_smt_sorts(a: Option<SmtSort>, b: Option<SmtSort>) -> Option<SmtSort> {
    let (Some(sa), Some(sb)) = (a, b) else {
        return None;
    };
    match (sa, sb) {
        (SmtSort::Bool, SmtSort::Bool) => Some(SmtSort::Bool),
        (
            SmtSort::Bv {
                bits: ab,
                signed: as_,
            },
            SmtSort::Bv { signed: bs, .. },
        ) => {
            if as_ || bs {
                Some(SmtSort::Bv {
                    bits: 64,
                    signed: true,
                })
            } else {
                Some(SmtSort::Bv {
                    bits: ab,
                    signed: false,
                })
            }
        }
        _ => None,
    }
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

/// Per-function `SMT-LIB 2.6` emission result, tracking coordinates where any path was skipped.
#[derive(Clone, Debug, Default)]
pub(crate) struct FnSmt2Result {
    pub obligations: Vec<Smt2Obligation>,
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
        .any(|c| c.kind == ContractKind::Requires && c.fallback.is_none())
    {
        return None;
    }
    let emitter = SmtEmitter::new(module, func, None);
    let mut ctx = FnCtx::new();
    for (pname, pty, _) in &func.params {
        emitter.declare_ty(&mut ctx, pname, pty, 0);
    }
    let mut prior_mut_roots: BTreeSet<String> = BTreeSet::new();
    for ct in &func.contracts {
        if ct.kind != ContractKind::Requires {
            continue;
        }
        if ct.fallback.is_some() {
            let mut cond_muts = BTreeSet::new();
            collect_expr_mutated(&ct.expr, &emitter.mut_ref_env, &mut cond_muts);
            for m in &cond_muts {
                if let Some(root) = m.split('.').next() {
                    prior_mut_roots.insert(root.to_owned());
                }
                ctx.havoc_prefix(m);
            }
        } else {
            let mut cond_muts = BTreeSet::new();
            collect_expr_mutated(&ct.expr, &emitter.mut_ref_env, &mut cond_muts);
            if !cond_muts.is_empty() {
                for m in &cond_muts {
                    if let Some(root) = m.split('.').next() {
                        prior_mut_roots.insert(root.to_owned());
                    }
                    ctx.havoc_prefix(m);
                }
            } else if (prior_mut_roots.is_empty()
                || !expr_mentions_any_ident(&ct.expr, &prior_mut_roots))
                && let Some(req_t) = emitter.encode_expr(&mut ctx, &ct.expr)
                && req_t.sort == SmtSort::Bool
            {
                ctx.asserts.push(req_t.expr);
            }
        }
    }
    if ctx.asserts.is_empty() {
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
    script.push_str("(check-sat)\n");
    Some(script)
}

/// Emits `SMT-LIB 2.6` (`QF_BV`) queries for a lowered [`ModuleIr`].
pub fn emit_module_smt2(module: &ModuleIr, only_unknown: bool) -> Smt2EmitReport {
    let mut report = Smt2EmitReport::default();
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
