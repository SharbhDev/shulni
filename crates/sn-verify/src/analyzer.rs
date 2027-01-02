//! Path-sensitive abstract interpreter and obligation checker for `Verify Lane V1`.

use crate::domain::{
    IntBuiltin, Interval, LinearForm, RelEnv, arith_int_ty, expr_to_path, int_builtin_ret_ty,
    is_int_ir_ty, is_int_literal_expr, is_signed_int_ir_ty, is_syntax_int_literal_expr,
    parse_int_builtin, wrap_interval_64, wrap_interval_to_ty,
};
use crate::emitted::{bit_not_ty, bit_ty};
use crate::falsify;
use srx_sn::frontend::{BinOp, Effect, Expr, MatchArm, Span, Stmt, UnOp};
use srx_sn::ir::{ContractKind, FnIr, IrTy, ModuleIr, SpanKey, span_key};
use std::collections::{BTreeMap, BTreeSet};

pub use crate::types::{
    FnAnalysis, ObligationKind, ObligationReport, ObligationStatus, VerifyVerdict,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ResultPredKind {
    IsErr,
    IsOk,
}

#[derive(Clone, Debug, Default)]
struct FnSummary {
    direct_ret: Option<Interval>,
    ok_ret: Option<Interval>,
    direct_handle_idx: Option<Interval>,
    ok_handle_idx: Option<Interval>,
    /// Parameter index -> `Handle::index()` interval proved at every `Ok(...)` return.
    ok_param_handle_idx: BTreeMap<usize, Interval>,
    /// `(param_idx, optional_field_suffix, c)` meaning `ok_val - param(.field) <= c` at every `Ok(...)` return.
    ok_ret_param_diffs: Vec<(usize, Option<String>, i128)>,
    result_pred: Option<ResultPredKind>,
    proved_ensures: Vec<Expr>,
    plain_requires: Vec<Expr>,
    has_requires_else: bool,
    all_fallbacks_are_err: bool,
    fallback_requires: Vec<Expr>,
    param_names: Vec<String>,
    param_tys: Vec<IrTy>,
}

struct PreLetCallInfo<'a> {
    summary: &'a FnSummary,
    pmap: BTreeMap<String, Option<Expr>>,
    ensures_fb_ok: bool,
    preserved_diff_params: BTreeSet<usize>,
}

struct Analyzer<'a> {
    module: &'a ModuleIr,
    func: &'a FnIr,
    consts: BTreeMap<String, i128>,
    definite_trap_consts: BTreeSet<String>,
    may_trap_consts: BTreeSet<String>,
    var_tys: BTreeMap<String, IrTy>,
    active_locals: BTreeSet<String>,
    mutated_params: BTreeSet<String>,
    /// Names bound by `let`, `for`, or `match` arms anywhere in the function body.
    shadowed_params: BTreeSet<String>,
    /// `&mut T` parameters and local `&mut` aliases that calls or writes can mutate through.
    mut_ref_env: MutRefEnv,
    obligations: Vec<ObligationReport>,
    summaries: &'a BTreeMap<String, FnSummary>,
    direct_ret: Option<Interval>,
    ok_ret: Option<Interval>,
    direct_ret_seen: bool,
    ok_ret_seen: bool,
    direct_handle_idx: Option<Interval>,
    ok_handle_idx: Option<Interval>,
    direct_handle_idx_seen: bool,
    ok_handle_idx_seen: bool,
    ok_param_handle_idx: Option<BTreeMap<usize, Interval>>,
    ok_ret_param_diffs: Option<BTreeMap<(usize, Option<String>), i128>>,
    overflow: OverflowWalk,
}

impl<'a> Analyzer<'a> {
    fn new(
        module: &'a ModuleIr,
        func: &'a FnIr,
        summaries: &'a BTreeMap<String, FnSummary>,
    ) -> Self {
        let const_info = eval_module_consts_info(module);
        let consts = const_info.values;
        let definite_trap_consts = const_info.definite_traps;
        let may_trap_consts = const_info.may_trap;
        let mut_ref_env = MutRefEnv::from_fn(func);
        let mut mutated_params = BTreeSet::new();
        collect_mutated(&func.body, &mut_ref_env, &mut mutated_params);
        let mut shadowed_params = BTreeSet::new();
        collect_bound_names(&func.body, &mut shadowed_params);
        for ct in &func.contracts {
            collect_expr_mutated(&ct.expr, &mut_ref_env, &mut mutated_params);
            collect_expr_bound_names(&ct.expr, &mut shadowed_params);
            if let Some(fb) = &ct.fallback {
                collect_expr_mutated(fb, &mut_ref_env, &mut mutated_params);
                collect_expr_bound_names(fb, &mut shadowed_params);
            }
        }
        Self {
            module,
            func,
            consts,
            definite_trap_consts,
            may_trap_consts,
            var_tys: BTreeMap::new(),
            active_locals: BTreeSet::new(),
            mutated_params,
            shadowed_params,
            mut_ref_env,
            obligations: Vec::new(),
            summaries,
            direct_ret: None,
            ok_ret: None,
            direct_ret_seen: false,
            ok_ret_seen: false,
            direct_handle_idx: None,
            ok_handle_idx: None,
            direct_handle_idx_seen: false,
            ok_handle_idx_seen: false,
            ok_param_handle_idx: None,
            ok_ret_param_diffs: None,
            overflow: OverflowWalk::default(),
        }
    }

    fn is_param_mutated(&self, pname: &str) -> bool {
        let prefix = format!("{pname}.");
        self.mutated_params
            .iter()
            .any(|m| m == pname || m.starts_with(&prefix))
    }

    fn is_param_rebound_or_mutated(&self, pname: &str) -> bool {
        self.is_param_mutated(pname) || self.shadowed_params.contains(pname)
    }

    fn expr_has_mutation(&self, expr: &Expr) -> bool {
        let mut muts = BTreeSet::new();
        collect_expr_mutated(expr, &self.mut_ref_env, &mut muts);
        !muts.is_empty()
    }

    fn args_have_eval_mutation(&self, args: &[Expr]) -> bool {
        args.iter().any(|arg| match arg {
            Expr::Borrow { target, .. } => self.expr_has_mutation(target),
            other => self.expr_has_mutation(other),
        })
    }

    fn has_fn_or_extern(&self, callee: &str) -> bool {
        self.lookup_fn_ir(callee).is_some() || self.module.externs.iter().any(|e| e.name == callee)
    }

    fn init_base_env(&mut self) -> RelEnv {
        let mut env = RelEnv::default();
        for f in &self.module.functions {
            if parse_int_builtin(&f.name).is_some() {
                env.shadowed_builtins.insert(f.name.clone());
            }
        }
        for ex in &self.module.externs {
            if parse_int_builtin(&ex.name).is_some() {
                env.shadowed_builtins.insert(ex.name.clone());
            }
        }
        for c in &self.module.consts {
            if let Some(iv) = Interval::from_ir_ty(&c.ty) {
                env.const_ty_bounds.insert(c.name.clone(), iv);
            }
        }
        env.definite_trap_consts = self.definite_trap_consts.clone();
        env.may_trap_consts = self.may_trap_consts.clone();
        for (pname, pty, _) in &self.func.params {
            self.active_locals.insert(pname.clone());
            env.shadowed_consts.insert(pname.clone());
            self.bind_ty_in_env(&mut env, pname, pty);
        }
        env
    }

    fn plain_requires_unreachable(&self, base_env: &RelEnv) -> bool {
        let mut plain_env = base_env.clone();
        let mut prior_mut_roots: BTreeSet<String> = BTreeSet::new();
        for ct in &self.func.contracts {
            if ct.kind != ContractKind::Requires {
                continue;
            }
            if ct.fallback.is_some() {
                let mut cond_muts = BTreeSet::new();
                collect_expr_mutated(&ct.expr, &self.mut_ref_env, &mut cond_muts);
                for m in &cond_muts {
                    if let Some(root) = m.split('.').next() {
                        prior_mut_roots.insert(root.to_owned());
                    }
                    self.rebind_mutated_prefix(&mut plain_env, m);
                }
            } else {
                let mut cond_muts = BTreeSet::new();
                collect_expr_mutated(&ct.expr, &self.mut_ref_env, &mut cond_muts);
                if !cond_muts.is_empty() {
                    for m in &cond_muts {
                        if let Some(root) = m.split('.').next() {
                            prior_mut_roots.insert(root.to_owned());
                        }
                        self.rebind_mutated_prefix(&mut plain_env, m);
                    }
                } else if prior_mut_roots.is_empty()
                    || !expr_mentions_any_ident(&ct.expr, &prior_mut_roots)
                {
                    self.refine_plain_requires_expr(&mut plain_env, &ct.expr, true);
                    if plain_env.unreachable {
                        break;
                    }
                }
            }
        }
        plain_env.unreachable
    }

    fn refine_plain_requires_expr(
        &self,
        env: &mut RelEnv,
        expr: &Expr,
        trap_marks_unreachable: bool,
    ) {
        if env.unreachable {
            return;
        }
        if let Expr::Bin {
            op: BinOp::And,
            lhs,
            rhs,
            ..
        } = expr
        {
            self.refine_plain_requires_expr(env, lhs, trap_marks_unreachable);
            self.refine_plain_requires_expr(env, rhs, trap_marks_unreachable);
            return;
        }
        if env.eval_interval_checked(expr, &self.consts).2
            || self.expr_has_definite_oob_index(env, expr)
        {
            if trap_marks_unreachable {
                env.unreachable = true;
                return;
            }
            env.definite_trap = true;
        }
        env.refine_cond(expr, true, &self.consts);
    }

    fn expr_has_definite_oob_index(&self, env: &RelEnv, expr: &Expr) -> bool {
        match expr {
            Expr::Index { target, index, .. } => {
                if self.expr_has_definite_oob_index(env, target)
                    || self.expr_has_definite_oob_index(env, index)
                {
                    return true;
                }
                let len = self
                    .resolve_ty(target)
                    .or_else(|| self.infer_expr_ty(target))
                    .and_then(|t| match unwrap_ref_ty(&t) {
                        IrTy::Array(_, n) => Some(*n),
                        _ => None,
                    });
                if let Some(n) = len {
                    let (iv, _, traps) = env.eval_interval_checked(index, &self.consts);
                    let n_i = i128::try_from(n).unwrap_or(i128::MAX / 4);
                    return traps || (!iv.is_empty() && (iv.hi < 0 || iv.lo >= n_i));
                }
                false
            }
            Expr::Field { target, .. }
            | Expr::Borrow { target, .. }
            | Expr::Unary { expr: target, .. }
            | Expr::Try(target, _) => self.expr_has_definite_oob_index(env, target),
            Expr::Bin {
                op: BinOp::And,
                lhs,
                rhs,
                ..
            } => {
                if self.expr_has_definite_oob_index(env, lhs) {
                    return true;
                }
                if !env.unreachable {
                    let mut f_env = env.clone();
                    f_env.refine_cond(lhs, false, &self.consts);
                    if f_env.unreachable {
                        let mut t_env = env.clone();
                        t_env.refine_cond(lhs, true, &self.consts);
                        return self.expr_has_definite_oob_index(&t_env, rhs);
                    }
                }
                false
            }
            Expr::Bin {
                op: BinOp::Or,
                lhs,
                rhs,
                ..
            } => {
                if self.expr_has_definite_oob_index(env, lhs) {
                    return true;
                }
                if !env.unreachable {
                    let mut t_env = env.clone();
                    t_env.refine_cond(lhs, true, &self.consts);
                    if t_env.unreachable {
                        let mut f_env = env.clone();
                        f_env.refine_cond(lhs, false, &self.consts);
                        return self.expr_has_definite_oob_index(&f_env, rhs);
                    }
                }
                false
            }
            Expr::Bin { lhs, rhs, .. } => {
                self.expr_has_definite_oob_index(env, lhs)
                    || self.expr_has_definite_oob_index(env, rhs)
            }
            Expr::Call { args, .. } => args
                .iter()
                .any(|a| self.expr_has_definite_oob_index(env, a)),
            Expr::MethodCall { receiver, args, .. } => {
                self.expr_has_definite_oob_index(env, receiver)
                    || args
                        .iter()
                        .any(|a| self.expr_has_definite_oob_index(env, a))
            }
            Expr::ArrayLit(items, _) => items
                .iter()
                .any(|it| self.expr_has_definite_oob_index(env, it)),
            Expr::ArrayRepeat { value, .. } => self.expr_has_definite_oob_index(env, value),
            Expr::StructLit { fields, .. } => fields
                .iter()
                .any(|(_, fe)| self.expr_has_definite_oob_index(env, fe)),
            _ => false,
        }
    }

    fn eval_requires_contracts(&mut self, mut env: RelEnv) -> RelEnv {
        let mut prior_mut_roots: BTreeSet<String> = BTreeSet::new();
        for ct in &self.func.contracts {
            if ct.kind != ContractKind::Requires {
                continue;
            }
            if env.unreachable {
                break;
            }
            if let Some(fb) = &ct.fallback {
                let _ = self.eval_expr(&mut env, &ct.expr);
                let mut cond_muts = BTreeSet::new();
                collect_expr_mutated(&ct.expr, &self.mut_ref_env, &mut cond_muts);
                for m in &cond_muts {
                    if let Some(root) = m.split('.').next() {
                        prior_mut_roots.insert(root.to_owned());
                    }
                }
                let mut fail_env = env.clone();
                if cond_muts.is_empty() {
                    fail_env.refine_cond(&ct.expr, false, &self.consts);
                }
                for m in &cond_muts {
                    self.rebind_mutated_prefix(&mut fail_env, m);
                }
                if !fail_env.unreachable {
                    let _ = self.eval_expr(&mut fail_env, fb);
                    // Per rfc-seam-contracts.md: `ensures` skips on guard failure.
                    self.record_return_val(&fail_env, fb);
                }
                if cond_muts.is_empty() {
                    env.refine_cond(&ct.expr, true, &self.consts);
                }
                for m in &cond_muts {
                    self.rebind_mutated_prefix(&mut env, m);
                }
            } else {
                let mut cond_muts = BTreeSet::new();
                collect_expr_mutated(&ct.expr, &self.mut_ref_env, &mut cond_muts);
                if !cond_muts.is_empty() {
                    for m in &cond_muts {
                        if let Some(root) = m.split('.').next() {
                            prior_mut_roots.insert(root.to_owned());
                        }
                        self.rebind_mutated_prefix(&mut env, m);
                    }
                } else if prior_mut_roots.is_empty()
                    || !expr_mentions_any_ident(&ct.expr, &prior_mut_roots)
                {
                    self.refine_plain_requires_expr(&mut env, &ct.expr, false);
                }
            }
        }
        env
    }

    /// Resolves a call target by exact name. The package loader already
    /// rewrites every call to the mangled callee name, so a call that does
    /// not match a summary key exactly (an extern or an effectful function)
    /// has no summary and must stay opaque.
    fn lookup_summary(&self, callee: &str) -> Option<&'a FnSummary> {
        self.summaries.get(callee)
    }

    fn lookup_fn_ir(&self, callee: &str) -> Option<&'a FnIr> {
        self.module.functions.iter().find(|f| f.name == callee)
    }

    fn refine_result_pred(&self, env: &mut RelEnv, cond: &Expr, mut truth: bool) {
        let mut cur = cond;
        while let Expr::Unary {
            op: srx_sn::frontend::UnOp::Not,
            expr: inner,
            ..
        } = cur
        {
            truth = !truth;
            cur = inner.as_ref();
        }
        if let Expr::Call { callee, args, .. } = cur
            && args.len() == 1
            && let Some(summary) = self.lookup_summary(callee)
            && let Some(pred_kind) = summary.result_pred
        {
            let is_ok_branch = matches!(
                (pred_kind, truth),
                (ResultPredKind::IsErr, false) | (ResultPredKind::IsOk, true)
            );
            if is_ok_branch
                && let Some(res_name) = arg_to_path(&args[0])
                && let Some(facts) = env.result_ok_facts.get(&res_name).cloned()
            {
                for (target, iv) in facts {
                    env.tighten(&target, iv);
                }
            }
        }
    }

    fn arg_preserves_param_ty(&self, env: &RelEnv, arg: &Expr, param_ty: &IrTy) -> bool {
        if matches!(param_ty, IrTy::Ref { .. }) {
            return true;
        }
        if Interval::from_ir_ty(param_ty).is_none() {
            return true;
        }
        if let Some(arg_ty) = self.resolve_ty(arg).or_else(|| self.infer_expr_ty(arg))
            && ty_preserves_scalar(&arg_ty, param_ty)
        {
            return true;
        }
        let (arg_iv, _) = env.eval_interval(arg, &self.consts);
        convert_to_ty(arg_iv, param_ty).is_some_and(|(_, kept)| kept)
    }

    fn callee_requires_proved(
        &self,
        env: &RelEnv,
        summary: &FnSummary,
        args: &[Expr],
    ) -> Option<BTreeMap<String, Option<Expr>>> {
        if summary.param_names.len() != args.len() || summary.param_tys.len() != args.len() {
            return None;
        }
        if self.args_have_eval_mutation(args) {
            return None;
        }
        let mut pmap = BTreeMap::new();
        for ((pname, pty), arg) in summary
            .param_names
            .iter()
            .zip(summary.param_tys.iter())
            .zip(args.iter())
        {
            let rep = self
                .arg_preserves_param_ty(env, arg, pty)
                .then(|| arg.clone());
            pmap.insert(pname.clone(), rep);
        }
        for req in &summary.plain_requires {
            let sub = subst_expr(req, &pmap, None, &self.consts, env, &self.var_tys)?;
            if !env.proves_cond(&sub, &self.consts) {
                return None;
            }
        }
        Some(pmap)
    }

    fn compute_pre_let_call_info(
        &self,
        req_env: &RelEnv,
        value: &Expr,
    ) -> Option<PreLetCallInfo<'a>> {
        let call = match value {
            Expr::Try(inner, _) => inner.as_ref(),
            other => other,
        };
        let Expr::Call { callee, args, .. } = call else {
            return None;
        };
        let summary = self.lookup_summary(callee)?;
        let pmap = self.callee_requires_proved(req_env, summary, args)?;
        let ensures_fb_ok = if !summary.has_requires_else
            || (matches!(value, Expr::Try(..)) && summary.all_fallbacks_are_err)
        {
            true
        } else {
            summary.fallback_requires.iter().all(|req| {
                subst_expr(req, &pmap, None, &self.consts, req_env, &self.var_tys)
                    .is_some_and(|sub| req_env.proves_cond(&sub, &self.consts))
            })
        };
        let preserved_diff_params = if matches!(value, Expr::Try(..)) {
            summary
                .ok_ret_param_diffs
                .iter()
                .filter_map(|(pidx, _, _)| {
                    let arg = args.get(*pidx)?;
                    let pty = summary.param_tys.get(*pidx)?;
                    self.arg_preserves_param_ty(req_env, arg, pty)
                        .then_some(*pidx)
                })
                .collect()
        } else {
            BTreeSet::new()
        };
        Some(PreLetCallInfo {
            summary,
            pmap,
            ensures_fb_ok,
            preserved_diff_params,
        })
    }

    fn apply_callee_ensures(
        &self,
        env: &mut RelEnv,
        bound_name: &str,
        value: &Expr,
        call_info: &PreLetCallInfo<'_>,
        bind_result: bool,
    ) {
        if call_info.summary.proved_ensures.is_empty() || !call_info.ensures_fb_ok {
            return;
        }
        let call = match value {
            Expr::Try(inner, _) => inner.as_ref(),
            other => other,
        };
        let Expr::Call { args, span, .. } = call else {
            return;
        };
        let call_muts = collect_call_arg_muts(args, &self.mut_ref_env);
        let mutated_roots: BTreeSet<String> = call_muts
            .iter()
            .filter_map(|m| m.split('.').next().map(str::to_owned))
            .collect();
        let aliased_params: BTreeSet<String> = call_info
            .summary
            .param_names
            .iter()
            .zip(args.iter())
            .filter(|(_, arg)| {
                expr_mentions_ident(arg, bound_name)
                    || (!mutated_roots.is_empty() && expr_mentions_any_ident(arg, &mutated_roots))
            })
            .map(|(pname, _)| pname.clone())
            .collect();
        let res_ident = Expr::Ident(bound_name.to_owned(), *span);
        let res_expr = bind_result.then_some(&res_ident);
        for ens in &call_info.summary.proved_ensures {
            if !aliased_params.is_empty() && expr_mentions_any_ident(ens, &aliased_params) {
                continue;
            }
            if let Some(sub) = subst_expr(
                ens,
                &call_info.pmap,
                res_expr,
                &self.consts,
                env,
                &self.var_tys,
            ) {
                env.refine_cond(&sub, true, &self.consts);
            }
        }
    }

    fn record_ok_param_facts(&mut self, env: &RelEnv, ret_arg: Option<&Expr>) {
        let mut cur_handles = BTreeMap::new();
        for (pidx, (pname, pty, _)) in self.func.params.iter().enumerate() {
            if !matches!(unwrap_ref_ty(pty), IrTy::Handle(_))
                || self.is_param_rebound_or_mutated(pname)
            {
                continue;
            }
            let hk = handle_idx_key(pname);
            if let Some(&iv) = env.vars.get(&hk) {
                cur_handles.insert(pidx, iv);
            }
        }
        self.ok_param_handle_idx = Some(match self.ok_param_handle_idx.take() {
            None => cur_handles,
            Some(prev) => {
                let mut joined = BTreeMap::new();
                for (k, v1) in prev {
                    if let Some(v2) = cur_handles.get(&k) {
                        joined.insert(k, v1.join(*v2));
                    }
                }
                joined
            }
        });

        let mut cur_diffs: BTreeMap<(usize, Option<String>), i128> = BTreeMap::new();
        if let Some(ra) = ret_arg
            && let Some(ret_path) = expr_to_path(ra)
        {
            for ((a, b), &c) in &env.diffs {
                if a != &ret_path {
                    continue;
                }
                for (pidx, (pname, _, _)) in self.func.params.iter().enumerate() {
                    if self.is_param_rebound_or_mutated(pname) {
                        continue;
                    }
                    let suffix = if b == pname {
                        Some(None)
                    } else {
                        b.strip_prefix(&format!("{pname}."))
                            .map(|s| Some(s.to_owned()))
                    };
                    if let Some(suf) = suffix {
                        let key = (pidx, suf);
                        let entry = cur_diffs.entry(key).or_insert(c);
                        if c < *entry {
                            *entry = c;
                        }
                    }
                }
            }
        }
        self.ok_ret_param_diffs = Some(match self.ok_ret_param_diffs.take() {
            None => cur_diffs,
            Some(prev) => {
                let mut joined = BTreeMap::new();
                for (k, c1) in prev {
                    if let Some(c2) = cur_diffs.get(&k) {
                        joined.insert(k, c1.max(*c2));
                    }
                }
                joined
            }
        });
    }

    fn record_return_val(&mut self, env: &RelEnv, ret_expr: &Expr) {
        if env.unreachable {
            return;
        }
        let ret_mutates = env.definite_trap || self.expr_has_mutation(ret_expr);
        match &self.func.ret_ty {
            IrTy::Result(ok_ty, _) => {
                if let Expr::Call { callee, args, .. } = ret_expr
                    && (callee == "Ok" || callee.ends_with("::Ok"))
                    && args.len() == 1
                {
                    let arg_mutates = ret_mutates || self.expr_has_mutation(&args[0]);
                    let diff_arg = if arg_mutates {
                        None
                    } else if Interval::from_ir_ty(ok_ty).is_some() {
                        let (arg_iv, _) = env.eval_interval(&args[0], &self.consts);
                        convert_to_ty(arg_iv, ok_ty)
                            .is_some_and(|(_, kept)| kept)
                            .then_some(&args[0])
                    } else {
                        Some(&args[0])
                    };
                    self.record_ok_param_facts(env, diff_arg);
                    if matches!(ok_ty.as_ref(), IrTy::Handle(_)) {
                        let hiv = if arg_mutates {
                            Interval::new(0, i128::from(u32::MAX))
                        } else {
                            self.eval_handle_idx_interval(env, &args[0])
                                .unwrap_or_else(|| Interval::new(0, i128::from(u32::MAX)))
                        };
                        self.ok_handle_idx = Some(match self.ok_handle_idx {
                            None => hiv,
                            Some(prev) => prev.join(hiv),
                        });
                        self.ok_handle_idx_seen = true;
                    }
                    if Interval::from_ir_ty(ok_ty).is_some() {
                        let widened = if arg_mutates {
                            Some(Interval::from_ir_ty(ok_ty).unwrap_or_else(Interval::top))
                        } else {
                            let (iv, _) = env.eval_interval(&args[0], &self.consts);
                            widen_if_wraps(iv, ok_ty)
                        };
                        match (self.ok_ret, widened) {
                            (None, w) => self.ok_ret = w,
                            (Some(prev), Some(w)) => self.ok_ret = Some(prev.join(w)),
                            (Some(prev), None) => self.ok_ret = Some(prev),
                        }
                        self.ok_ret_seen = true;
                    }
                } else if matches!(
                    ret_expr,
                    Expr::Call { callee, .. } if callee == "Err" || callee.ends_with("::Err")
                ) {
                    // `Err(...)` cannot produce an `Ok` payload.
                } else {
                    self.record_ok_param_facts(env, None);
                    if matches!(ok_ty.as_ref(), IrTy::Handle(_)) {
                        let hiv = Interval::new(0, i128::from(u32::MAX));
                        self.ok_handle_idx = Some(match self.ok_handle_idx {
                            None => hiv,
                            Some(prev) => prev.join(hiv),
                        });
                        self.ok_handle_idx_seen = true;
                    }
                    if let Some(ty_iv) = Interval::from_ir_ty(ok_ty) {
                        self.ok_ret = Some(match self.ok_ret {
                            None => ty_iv,
                            Some(prev) => prev.join(ty_iv),
                        });
                        self.ok_ret_seen = true;
                    }
                }
            }
            IrTy::Handle(_) => {
                let hiv = if ret_mutates {
                    Interval::new(0, i128::from(u32::MAX))
                } else {
                    self.eval_handle_idx_interval(env, ret_expr)
                        .unwrap_or_else(|| Interval::new(0, i128::from(u32::MAX)))
                };
                self.direct_handle_idx = Some(match self.direct_handle_idx {
                    None => hiv,
                    Some(prev) => prev.join(hiv),
                });
                self.direct_handle_idx_seen = true;
            }
            scalar_ty if Interval::from_ir_ty(scalar_ty).is_some() => {
                if ret_mutates {
                    let w = Interval::from_ir_ty(scalar_ty).unwrap_or_else(Interval::top);
                    self.direct_ret = Some(match self.direct_ret {
                        None => w,
                        Some(prev) => prev.join(w),
                    });
                } else {
                    let (iv, _) = env.eval_interval(ret_expr, &self.consts);
                    if let Some(w) = widen_if_wraps(iv, scalar_ty) {
                        self.direct_ret = Some(match self.direct_ret {
                            None => w,
                            Some(prev) => prev.join(w),
                        });
                    } else {
                        self.direct_ret = Some(Interval::top());
                    }
                }
                self.direct_ret_seen = true;
            }
            _ => {}
        }
    }

    fn bind_ty_in_env(&mut self, env: &mut RelEnv, path: &str, ty: &IrTy) {
        self.var_tys.insert(path.to_owned(), ty.clone());
        if let Some(iv) = Interval::from_ir_ty(ty) {
            env.set_ty_bound(path, iv);
            env.set_var(path, iv, None);
            return;
        }
        match ty {
            IrTy::Handle(_) => {
                let hk = handle_idx_key(path);
                let hiv = Interval::new(0, i128::from(u32::MAX));
                env.set_ty_bound(&hk, hiv);
                env.set_var(&hk, hiv, None);
            }
            IrTy::Ref { inner, .. } => self.bind_ty_in_env(env, path, inner),
            IrTy::Named(sname) => {
                if let Some(st) = self.module.structs.iter().find(|s| &s.name == sname) {
                    for f in &st.fields {
                        let fpath = format!("{path}.{}", f.name);
                        self.bind_ty_in_env(env, &fpath, &f.ty);
                    }
                }
            }
            _ => {}
        }
    }

    fn eval_handle_idx_interval(&mut self, env: &RelEnv, expr: &Expr) -> Option<Interval> {
        let u32_iv = Interval::new(0, i128::from(u32::MAX));
        match expr {
            Expr::Call { callee, args, .. }
                if (callee == "Handle::new" || callee.ends_with("::Handle::new"))
                    && args.len() == 2 =>
            {
                if self.args_have_eval_mutation(args) {
                    return Some(u32_iv);
                }
                let (iv, _) = env.eval_interval(&args[0], &self.consts);
                Some(widen_if_wraps(iv, &IrTy::U32).unwrap_or(u32_iv))
            }
            Expr::Call { callee, args, .. } => {
                let summary = self.lookup_summary(callee)?;
                self.callee_requires_proved(env, summary, args)?;
                summary.direct_handle_idx
            }
            Expr::Try(inner, _) => {
                let Expr::Call { callee, args, .. } = inner.as_ref() else {
                    return None;
                };
                let summary = self.lookup_summary(callee)?;
                self.callee_requires_proved(env, summary, args)?;
                summary.ok_handle_idx
            }
            Expr::Ident(_, _) | Expr::Field { .. } => {
                let path = expr_to_path(expr)?;
                let hk = handle_idx_key(&path);
                env.vars.get(&hk).copied()
            }
            Expr::Match {
                scrutinee, arms, ..
            } => {
                if arms.is_empty() {
                    return None;
                }
                let scrut_ty = self
                    .resolve_ty(scrutinee)
                    .or_else(|| self.infer_expr_ty(scrutinee));
                let is_result_scrut =
                    matches!(scrut_ty.as_ref().map(unwrap_ref_ty), Some(IrTy::Result(..)));
                let exhaustive = scrut_ty
                    .as_ref()
                    .is_some_and(|st| match_is_exhaustive(self.module, st, arms));
                let ok_iv = expr_to_path(scrutinee)
                    .and_then(|sp| env.vars.get(&ok_handle_idx_key(&sp)).copied());
                let mut joined: Option<Interval> = None;
                for arm in arms {
                    let is_ok = is_result_scrut && (arm.pat == "Ok" || arm.pat.ends_with("::Ok"));
                    let arm_iv = if let Some(b) = &arm.binding {
                        let dot_prefix = format!("{b}.");
                        let saved_tys: Vec<(String, IrTy)> = self
                            .var_tys
                            .iter()
                            .filter(|(k, _)| *k == b || k.starts_with(&dot_prefix))
                            .map(|(k, t)| (k.clone(), t.clone()))
                            .collect();
                        self.var_tys
                            .retain(|k, _| k != b && !k.starts_with(&dot_prefix));
                        let mut arm_env = env.clone();
                        arm_env.clear_ty_bounds(b);
                        arm_env.shadowed_consts.insert(b.clone());
                        arm_env.invalidate_var(b);
                        if let Some(b_ty) = scrut_ty
                            .as_ref()
                            .and_then(|st| match_arm_binding_ty(self.module, st, arm))
                        {
                            self.var_tys.insert(b.clone(), b_ty.clone());
                            self.restore_ty_bounds(&mut arm_env, b, &b_ty, 0);
                        } else {
                            arm_env.set_var(b, Interval::top(), None);
                        }
                        if is_ok && let Some(hiv) = ok_iv {
                            let hk = handle_idx_key(b);
                            arm_env.set_ty_bound(&hk, u32_iv);
                            arm_env.set_var(&hk, hiv, None);
                        }
                        let was_active = self.active_locals.insert(b.clone());
                        let res = self.eval_handle_idx_interval(&arm_env, &arm.expr);
                        if !was_active {
                            self.active_locals.remove(b);
                        }
                        self.var_tys
                            .retain(|k, _| k != b && !k.starts_with(&dot_prefix));
                        for (k, ty) in saved_tys {
                            self.var_tys.insert(k, ty);
                        }
                        res
                    } else {
                        self.eval_handle_idx_interval(env, &arm.expr)
                    }?;
                    joined = Some(match joined {
                        None => arm_iv,
                        Some(prev) => prev.join(arm_iv),
                    });
                }
                if !exhaustive {
                    let zero = Interval::singleton(0);
                    joined = Some(match joined {
                        None => zero,
                        Some(prev) => prev.join(zero),
                    });
                }
                joined
            }
            _ => None,
        }
    }

    fn resolve_ty(&self, expr: &Expr) -> Option<IrTy> {
        resolve_ty_in(self.module, &self.var_tys, expr)
    }

    fn resolve_path_ty(&self, root: &str, fields: &[String]) -> Option<IrTy> {
        let mut cur = self.var_tys.get(root)?.clone();
        for field in fields {
            cur = unwrap_ref_ty(&cur).clone();
            let IrTy::Named(sname) = cur else {
                return None;
            };
            let st = self.module.structs.iter().find(|s| s.name == sname)?;
            let sf = st.fields.iter().find(|f| f.name == *field)?;
            cur = sf.ty.clone();
        }
        Some(cur)
    }

    fn resolve_path_array_len(&self, root: &str, fields: &[String]) -> Option<usize> {
        match unwrap_ref_ty(&self.resolve_path_ty(root, fields)?) {
            IrTy::Array(_, len) => Some(*len),
            _ => None,
        }
    }

    fn record_bounds(
        &mut self,
        env: &RelEnv,
        len: Option<usize>,
        idx_expr: &Expr,
        line: usize,
        col: usize,
    ) {
        if self.expr_has_mutation(idx_expr) {
            self.obligations.push(ObligationReport {
                kind: ObligationKind::Bounds,
                line,
                col,
                status: ObligationStatus::Unknown,
                detail: "index expression mutates state".to_owned(),
            });
            return;
        }
        let (iv, _) = env.eval_interval(idx_expr, &self.consts);
        let Some(n) = len else {
            self.obligations.push(ObligationReport {
                kind: ObligationKind::Bounds,
                line,
                col,
                status: ObligationStatus::Unknown,
                detail: "array length unknown".to_owned(),
            });
            return;
        };
        let n_i = i128::try_from(n).unwrap_or(i128::MAX / 4);
        let ok = !env.definite_trap && !iv.is_empty() && iv.lo >= 0 && iv.hi < n_i;
        self.obligations.push(ObligationReport {
            kind: ObligationKind::Bounds,
            line,
            col,
            status: if ok {
                ObligationStatus::Proved
            } else {
                ObligationStatus::Unknown
            },
            detail: format!("idx in [{}, {}], len={n}", iv.lo, iv.hi),
        });
    }

    fn restore_ty_bounds(&self, env: &mut RelEnv, path: &str, ty: &IrTy, depth: usize) {
        if depth >= 8 {
            return;
        }
        let inner = unwrap_ref_ty(ty);
        if let Some(t_iv) = Interval::from_ir_ty(inner) {
            env.set_ty_bound(path, t_iv);
            env.set_var(path, t_iv, None);
            return;
        }
        match inner {
            IrTy::Handle(_) => {
                let hk = handle_idx_key(path);
                let hiv = Interval::new(0, i128::from(u32::MAX));
                env.set_ty_bound(&hk, hiv);
                env.set_var(&hk, hiv, None);
            }
            IrTy::Named(sname) => {
                if let Some(st) = self.module.structs.iter().find(|s| &s.name == sname) {
                    for f in &st.fields {
                        let fpath = format!("{path}.{}", f.name);
                        self.restore_ty_bounds(env, &fpath, &f.ty, depth + 1);
                    }
                }
            }
            _ => {}
        }
    }

    fn rebind_one_prefix(&self, env: &mut RelEnv, prefix: &str) {
        env.invalidate_var(prefix);
        let dot_prefix = format!("{prefix}.");
        let matching: Vec<(String, IrTy)> = self
            .var_tys
            .iter()
            .filter(|(k, _)| *k == prefix || k.starts_with(&dot_prefix))
            .map(|(k, t)| (k.clone(), t.clone()))
            .collect();
        for (k, ty) in matching {
            self.restore_ty_bounds(env, &k, &ty, 0);
        }
        if self.active_locals.contains(prefix) && !self.var_tys.contains_key(prefix) {
            env.set_var(prefix, Interval::top(), None);
        }
    }

    fn rebind_mutated_prefix(&self, env: &mut RelEnv, prefix: &str) {
        let mut to_rebind = BTreeSet::new();
        to_rebind.insert(prefix.to_owned());
        if let Some(base) = prefix.split('.').next() {
            if let Some(targets) = self.mut_ref_env.aliases.get(base) {
                to_rebind.extend(targets.iter().cloned());
            }
            for (alias, targets) in &self.mut_ref_env.aliases {
                if targets.iter().any(|t| {
                    t == prefix || path_conflicts_with(t, prefix) || path_conflicts_with(t, base)
                }) {
                    to_rebind.insert(alias.clone());
                }
            }
        }
        for p in to_rebind {
            self.rebind_one_prefix(env, &p);
        }
    }

    fn record_div(
        &mut self,
        env: &RelEnv,
        lhs: &Expr,
        rhs: &Expr,
        is_div: bool,
        compound: bool,
        span: Span,
    ) {
        let (line, col) = (span.line, span.col);
        if self.expr_has_mutation(lhs) || self.expr_has_mutation(rhs) {
            self.obligations.push(ObligationReport {
                kind: ObligationKind::DivZero,
                line,
                col,
                status: ObligationStatus::Unknown,
                detail: "division operand mutates state".to_owned(),
            });
            return;
        }
        let rhs_path = expr_to_path(rhs);
        let (ri, _) = env.eval_interval(rhs, &self.consts);
        let lhs_ty = self.resolve_ty(lhs).or_else(|| self.infer_expr_ty(lhs));
        let rhs_ty = self.resolve_ty(rhs).or_else(|| self.infer_expr_ty(rhs));
        let is_known_unsigned = |t: &IrTy| {
            matches!(
                unwrap_ref_ty(t),
                IrTy::Bool | IrTy::U8 | IrTy::U16 | IrTy::U32 | IrTy::U64
            )
        };
        let op_may_be_signed = !(lhs_ty.as_ref().is_some_and(is_known_unsigned)
            && rhs_ty.as_ref().is_some_and(is_known_unsigned));
        let op_ty = match (&lhs_ty, &rhs_ty) {
            (Some(lt), Some(rt)) if is_int_ir_ty(lt) && is_int_ir_ty(rt) => Some(arith_int_ty(
                unwrap_ref_ty(lt),
                is_int_literal_expr(lhs),
                unwrap_ref_ty(rt),
                is_int_literal_expr(rhs),
            )),
            _ => None,
        };
        let (wrapped_rhs, rhs_no_wrap) = wrap_interval_64(ri, op_may_be_signed);
        let nz = match rhs_path {
            Some(p)
                if (self.var_tys.contains_key(&p) || !self.consts.contains_key(&p))
                    && rhs_no_wrap =>
            {
                env.is_non_zero(&p)
            }
            _ => !wrapped_rhs.contains(0),
        };
        let status = if nz && !env.definite_trap {
            // Also check signed MIN / -1 overflow across every signed integer width,
            // including narrow `I8`/`I16`/`I32` division (`srx_sn_trange_s`) and 64-bit `/` or `%`.
            let (li, _) = env.eval_interval(lhs, &self.consts);
            let signed_min_risk = if op_may_be_signed {
                let (li_s, _) = wrap_interval_64(li, true);
                let (ri_s, _) = wrap_interval_64(ri, true);
                if ri_s.contains(-1) {
                    li_s.contains(i128::from(i64::MIN))
                        || (match op_ty.as_ref().map(unwrap_ref_ty) {
                            Some(IrTy::I8) => li_s.contains(i128::from(i8::MIN)),
                            Some(IrTy::I16) => li_s.contains(i128::from(i16::MIN)),
                            Some(IrTy::I32) => li_s.contains(i128::from(i32::MIN)),
                            Some(IrTy::I64) => li_s.contains(i128::from(i64::MIN)),
                            None => {
                                li_s.contains(i128::from(i8::MIN))
                                    || li_s.contains(i128::from(i16::MIN))
                                    || li_s.contains(i128::from(i32::MIN))
                                    || li_s.contains(i128::from(i64::MIN))
                            }
                            _ => false,
                        })
                } else {
                    false
                }
            } else {
                false
            };
            // Narrow signed `/` (and compound `/=`) trap when the quotient exceeds target bounds.
            let quotient_escapes = is_div && op_may_be_signed && {
                let (li_s, _) = wrap_interval_64(li, true);
                let (ri_s, _) = wrap_interval_64(ri, true);
                let target_ty = if compound {
                    lhs_ty.as_ref().map(unwrap_ref_ty)
                } else {
                    op_ty.as_ref().map(unwrap_ref_ty)
                };
                match target_ty {
                    Some(t @ (IrTy::I8 | IrTy::I16 | IrTy::I32)) => {
                        let q_hi = if !ri_s.contains(0) {
                            let q = li_s.iv_div(ri_s);
                            (!q.is_empty()).then_some(q.hi)
                        } else {
                            let mut max_hi: Option<i128> = None;
                            for part in [
                                (ri_s.lo <= -1).then(|| Interval::new(ri_s.lo, -1)),
                                (ri_s.hi >= 1).then(|| Interval::new(1, ri_s.hi)),
                            ]
                            .into_iter()
                            .flatten()
                            {
                                let q = li_s.iv_div(part);
                                if q.is_empty() {
                                    max_hi = None;
                                    break;
                                }
                                max_hi = Some(max_hi.map_or(q.hi, |cur| cur.max(q.hi)));
                            }
                            max_hi
                        };
                        crate::domain::int_ty_bounds(t)
                            .is_some_and(|(_, hi)| q_hi.is_none_or(|qh| qh > hi))
                    }
                    Some(t) if compound && is_signed_int_ir_ty(t) => {
                        ri_s.contains(-1)
                            && crate::domain::int_ty_bounds(t)
                                .is_some_and(|(lo, _)| li_s.contains(lo))
                    }
                    _ if compound => (ri_s.lo < 0 && li_s.hi > 0) || (li_s.lo < 0 && ri_s.hi > 0),
                    _ => false,
                }
            };
            if signed_min_risk || quotient_escapes {
                ObligationStatus::Unknown
            } else {
                ObligationStatus::Proved
            }
        } else {
            ObligationStatus::Unknown
        };
        self.obligations.push(ObligationReport {
            kind: ObligationKind::DivZero,
            line,
            col,
            status,
            detail: format!("divisor in [{}, {}]", ri.lo, ri.hi),
        });
    }

    fn record_shift(&mut self, env: &RelEnv, lhs: &Expr, rhs: &Expr, line: usize, col: usize) {
        if self.expr_has_mutation(rhs) {
            self.obligations.push(ObligationReport {
                kind: ObligationKind::ShiftRange,
                line,
                col,
                status: ObligationStatus::Unknown,
                detail: "shift amount mutates state".to_owned(),
            });
            return;
        }
        let lhs_ty = self.resolve_ty(lhs).or_else(|| self.infer_expr_ty(lhs));
        let Some(width) = lhs_ty.as_ref().map(shift_bit_width) else {
            self.obligations.push(ObligationReport {
                kind: ObligationKind::ShiftRange,
                line,
                col,
                status: ObligationStatus::Unknown,
                detail: "shift lhs width unknown".to_owned(),
            });
            return;
        };
        let (ri, _) = env.eval_interval(rhs, &self.consts);
        let ok = !env.definite_trap && !ri.is_empty() && ri.lo >= 0 && ri.hi < width;
        self.obligations.push(ObligationReport {
            kind: ObligationKind::ShiftRange,
            line,
            col,
            status: if ok {
                ObligationStatus::Proved
            } else {
                ObligationStatus::Unknown
            },
            detail: format!("shift in [{}, {}], width={width}", ri.lo, ri.hi),
        });
    }

    fn check_ensures_at_return(&mut self, env: &RelEnv, ret_expr: Option<&Expr>) {
        if !self
            .func
            .contracts
            .iter()
            .any(|c| c.kind == ContractKind::Ensures)
        {
            return;
        }
        let ret_eval = ret_expr
            .filter(|re| !self.expr_has_mutation(re))
            .map(|re| env.eval_interval_checked(re, &self.consts));
        let mut r_env = env.clone();
        if let Some((_, _, true)) = ret_eval
            && !r_env.unreachable
        {
            r_env.definite_trap = true;
        }
        let saved_result = if self.func.ret_ty != IrTy::Unit {
            let saved_tys: Vec<(String, IrTy)> = self
                .var_tys
                .iter()
                .filter(|(k, _)| k.as_str() == "result" || k.starts_with("result."))
                .map(|(k, t)| (k.clone(), t.clone()))
                .collect();
            self.var_tys
                .retain(|k, _| k != "result" && !k.starts_with("result."));
            self.var_tys
                .insert("result".to_owned(), self.func.ret_ty.clone());
            let was_active = self.active_locals.insert("result".to_owned());
            r_env.shadowed_consts.insert("result".to_owned());
            r_env.clear_ty_bounds("result");
            r_env.invalidate_var("result");
            let ret_ty_iv = Interval::from_ir_ty(&self.func.ret_ty);
            if let Some(iv) = ret_ty_iv {
                r_env.set_ty_bound("result", iv);
                if let Some((ret_iv, form, traps)) = ret_eval {
                    if traps {
                        r_env.set_var("result", iv, None);
                    } else {
                        match convert_to_ty(ret_iv, &self.func.ret_ty) {
                            Some((conv_iv, true)) => r_env.set_var("result", conv_iv, form),
                            Some((conv_iv, false)) => r_env.set_var("result", conv_iv, None),
                            None => r_env.set_var("result", ret_iv, form),
                        }
                    }
                } else {
                    r_env.set_var("result", iv, None);
                }
            } else {
                r_env.set_var("result", Interval::top(), None);
                self.restore_ty_bounds(&mut r_env, "result", &self.func.ret_ty, 0);
            }
            Some((saved_tys, was_active))
        } else {
            None
        };
        for ct in &self.func.contracts {
            if ct.kind == ContractKind::Ensures {
                let mut c_env = r_env.clone();
                let mutates = self.expr_has_mutation(&ct.expr);
                let obl_mark = self.obligations.len();
                let _ = self.eval_expr(&mut c_env, &ct.expr);
                let sub_obl_unproved = self.obligations[obl_mark..]
                    .iter()
                    .any(|o| o.status != ObligationStatus::Proved);
                let proved = !mutates
                    && !c_env.definite_trap
                    && !sub_obl_unproved
                    && c_env.proves_cond_with_checked_bounds(&ct.expr, &self.consts);
                self.obligations.push(ObligationReport {
                    kind: ObligationKind::Ensures,
                    line: ct.span.line,
                    col: ct.span.col,
                    status: if proved {
                        ObligationStatus::Proved
                    } else {
                        ObligationStatus::Unknown
                    },
                    detail: "postcondition check".to_owned(),
                });
            }
        }
        if let Some((saved_tys, was_active)) = saved_result {
            if !was_active {
                self.active_locals.remove("result");
            }
            self.var_tys
                .retain(|k, _| k != "result" && !k.starts_with("result."));
            for (k, ty) in saved_tys {
                self.var_tys.insert(k, ty);
            }
        }
    }

    /// The `Err` exit of `expr?` is a return site; its returned value is opaque.
    fn check_ensures_at_try_exit(&mut self, env: &RelEnv) {
        if env.unreachable {
            return;
        }
        let mut err_env = env.clone();
        err_env.invalidate_var("result");
        self.check_ensures_at_return(&err_env, None);
    }

    /// Checks `ensures` and records return summary facts on body fallthrough.
    ///
    /// Matches `Backend Tier 1` ISO C11 (`c11.rs`), which checks `ensures` on `Unit`
    /// fallthrough and zero-initializes the return value on non-`Unit` fallthrough.
    fn finish_zero_return(&mut self, env: &RelEnv) {
        if self.func.ret_ty == IrTy::Unit {
            self.check_ensures_at_return(env, None);
            return;
        }
        let zero_expr = if matches!(self.func.ret_ty, IrTy::Bool) {
            Some(Expr::Bool(false, self.func.span))
        } else if Interval::from_ir_ty(&self.func.ret_ty).is_some() {
            Some(Expr::Int(0, self.func.span))
        } else {
            None
        };
        if let Some(ref ze) = zero_expr {
            self.record_return_val(env, ze);
        } else {
            self.direct_ret = Some(Interval::top());
            self.direct_ret_seen = true;
            self.ok_ret = Some(Interval::top());
            self.ok_ret_seen = true;
            self.direct_handle_idx = Some(Interval::new(0, i128::from(u32::MAX)));
            self.direct_handle_idx_seen = true;
            self.ok_handle_idx = Some(Interval::new(0, i128::from(u32::MAX)));
            self.ok_handle_idx_seen = true;
            self.ok_param_handle_idx = Some(BTreeMap::new());
            self.ok_ret_param_diffs = Some(BTreeMap::new());
        }
        self.check_ensures_at_return(env, zero_expr.as_ref());
    }

    fn eval_stmts(
        &mut self,
        stmts: &[Stmt],
        env: RelEnv,
        check_tail_return: bool,
    ) -> (RelEnv, bool) {
        self.eval_stmts_inner(stmts, env, check_tail_return, false)
    }

    fn eval_stmts_inner(
        &mut self,
        stmts: &[Stmt],
        mut env: RelEnv,
        check_tail_return: bool,
        finish_on_fallthrough: bool,
    ) -> (RelEnv, bool) {
        let saved_var_tys = self.var_tys.clone();
        let saved_active_locals = self.active_locals.clone();
        let mut block_lets: BTreeSet<String> = BTreeSet::new();
        let mut always_exits = false;
        for (idx, stmt) in stmts.iter().enumerate() {
            if env.unreachable {
                always_exits = true;
                break;
            }
            let is_last = idx + 1 == stmts.len();
            match stmt {
                Stmt::Let {
                    name, ty, value, ..
                } => {
                    block_lets.insert(name.clone());
                    let pre_call_info = if matches!(value, Expr::Call { .. } | Expr::Try(..)) {
                        self.compute_pre_let_call_info(&env, value)
                    } else {
                        None
                    };
                    let (mut iv, mut form) = self.eval_expr(&mut env, value);
                    let resolved_ty = if let Some(st) = ty {
                        Some(IrTy::from_surface(st))
                    } else {
                        self.infer_expr_ty(value)
                    };
                    let handle_iv = self.eval_handle_idx_interval(&env, value);
                    let dot_prefix = format!("{name}.");
                    self.var_tys
                        .retain(|k, _| k != name && !k.starts_with(&dot_prefix));
                    env.clear_ty_bounds(name);
                    let mut let_kept = true;
                    if let Some(ref ir_ty) = resolved_ty {
                        self.var_tys.insert(name.clone(), ir_ty.clone());
                        if let Some(t_iv) = Interval::from_ir_ty(ir_ty) {
                            env.set_ty_bound(name, t_iv);
                        }
                        if let Some((conv_iv, kept)) = convert_to_ty(iv, ir_ty) {
                            iv = conv_iv;
                            let_kept = kept;
                            if !kept {
                                form = None;
                            }
                        }
                    }
                    let callee_out_ty = match value {
                        Expr::Call { callee, .. } => {
                            self.lookup_fn_ir(callee).map(|f| f.ret_ty.clone())
                        }
                        Expr::Try(inner, _) => {
                            if let Expr::Call { callee, .. } = inner.as_ref() {
                                self.lookup_fn_ir(callee).and_then(|f| match &f.ret_ty {
                                    IrTy::Result(ok, _) => Some((**ok).clone()),
                                    _ => None,
                                })
                            } else {
                                None
                            }
                        }
                        _ => None,
                    };
                    let let_preserves_val = ty.is_none()
                        || let_kept
                        || callee_out_ty
                            .as_ref()
                            .zip(resolved_ty.as_ref())
                            .is_some_and(|(src, dst)| ty_preserves_scalar(src, dst));
                    self.active_locals.insert(name.clone());
                    env.shadowed_consts.insert(name.clone());
                    env.set_var(name, iv, form);
                    if let Some(ref ir_ty) = resolved_ty
                        && Interval::from_ir_ty(ir_ty).is_none()
                    {
                        self.restore_ty_bounds(&mut env, name, ir_ty, 0);
                    }
                    if let Some(h_iv) = handle_iv {
                        let hk = handle_idx_key(name);
                        env.set_ty_bound(&hk, Interval::new(0, i128::from(u32::MAX)));
                        env.set_var(&hk, h_iv, None);
                    }
                    if let Some(ref call_info) = pre_call_info {
                        if let Expr::Call { args, .. } = value {
                            if let Some(ok_h_iv) = call_info.summary.ok_handle_idx {
                                let ok_hk = ok_handle_idx_key(name);
                                env.set_ty_bound(&ok_hk, Interval::new(0, i128::from(u32::MAX)));
                                env.set_var(&ok_hk, ok_h_iv, None);
                            }
                            let call_muts = collect_call_arg_muts(args, &self.mut_ref_env);
                            let mut facts = Vec::new();
                            for (&pidx, &piv) in &call_info.summary.ok_param_handle_idx {
                                if let Some(arg) = args.get(pidx)
                                    && let Some(ap) = arg_to_path(arg)
                                    && !path_conflicts_with(name, &ap)
                                    && !path_is_mutated(&ap, &call_muts)
                                {
                                    facts.push((handle_idx_key(&ap), piv));
                                }
                            }
                            if !facts.is_empty() {
                                env.result_ok_facts.insert(name.clone(), facts);
                            }
                        }
                        if let Expr::Try(inner, _) = value
                            && let Expr::Call { args, .. } = inner.as_ref()
                        {
                            let call_muts = collect_call_arg_muts(args, &self.mut_ref_env);
                            for (&pidx, &piv) in &call_info.summary.ok_param_handle_idx {
                                if let Some(arg) = args.get(pidx)
                                    && let Some(ap) = arg_to_path(arg)
                                    && !path_conflicts_with(name, &ap)
                                    && !path_is_mutated(&ap, &call_muts)
                                {
                                    env.tighten(&handle_idx_key(&ap), piv);
                                }
                            }
                            if let_preserves_val {
                                for (pidx, field_opt, c) in &call_info.summary.ok_ret_param_diffs {
                                    if call_info.preserved_diff_params.contains(pidx)
                                        && let Some(arg) = args.get(*pidx)
                                        && let Some(ap) = arg_to_path(arg)
                                    {
                                        let target_path = match field_opt {
                                            Some(f) => format!("{ap}.{f}"),
                                            None => ap,
                                        };
                                        if !path_conflicts_with(name, &target_path)
                                            && !path_is_mutated(&target_path, &call_muts)
                                        {
                                            env.add_diff(name, &target_path, *c);
                                        }
                                    }
                                }
                            }
                        }
                        let bind_result = let_preserves_val
                            && !matches!(value, Expr::Try(..))
                            && !matches!(callee_out_ty, Some(IrTy::Unit));
                        self.apply_callee_ensures(&mut env, name, value, call_info, bind_result);
                    }
                }
                Stmt::Assign {
                    name,
                    fields,
                    op,
                    value,
                    span,
                } => {
                    let (rhs_iv, rhs_form) = self.eval_expr(&mut env, value);
                    let path = if fields.is_empty() {
                        name.clone()
                    } else {
                        format!("{name}.{}", fields.join("."))
                    };
                    if let Some(bop) = op.to_bin_op() {
                        let lhs_expr = build_path_expr(name, fields, *span);
                        match bop {
                            BinOp::Div | BinOp::Rem => {
                                self.record_div(
                                    &env,
                                    &lhs_expr,
                                    value,
                                    bop == BinOp::Div,
                                    true,
                                    *span,
                                );
                            }
                            BinOp::Shl | BinOp::Shr => {
                                self.record_shift(&env, &lhs_expr, value, span.line, span.col);
                            }
                            BinOp::Add | BinOp::Sub | BinOp::Mul => {
                                self.record_overflow(
                                    &env,
                                    *span,
                                    Some(bop),
                                    &lhs_expr,
                                    Some(value),
                                );
                            }
                            _ => {}
                        }
                        let compound = Expr::Bin {
                            op: bop,
                            lhs: Box::new(lhs_expr),
                            rhs: Box::new(value.clone()),
                            span: *span,
                        };
                        let mut next = if self.expr_has_mutation(value) {
                            Interval::top()
                        } else if matches!(
                            bop,
                            BinOp::Add
                                | BinOp::Sub
                                | BinOp::Mul
                                | BinOp::Div
                                | BinOp::Rem
                                | BinOp::Shl
                                | BinOp::Shr
                        ) {
                            let (iv, _, traps) = env.eval_interval_checked(&compound, &self.consts);
                            if !env.unreachable && traps {
                                env.definite_trap = true;
                            }
                            iv
                        } else {
                            env.eval_interval(&compound, &self.consts).0
                        };
                        if matches!(bop, BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div) {
                            if let Some(ty_iv) = self
                                .resolve_path_ty(name, fields)
                                .and_then(|t| Interval::from_ir_ty(unwrap_ref_ty(&t)))
                            {
                                if !next.is_empty() && next.intersect(ty_iv).is_empty() {
                                    if !env.unreachable {
                                        env.definite_trap = true;
                                    }
                                    next = ty_iv;
                                } else {
                                    next = next.intersect(ty_iv);
                                }
                            }
                        } else if let Some((conv_iv, _)) = self
                            .resolve_path_ty(name, fields)
                            .and_then(|t| convert_to_ty(next, &t))
                        {
                            next = conv_iv;
                        }
                        env.set_var(&path, next, None);
                    } else {
                        let target_ty = self.resolve_path_ty(name, fields);
                        match target_ty.as_ref().and_then(|t| convert_to_ty(rhs_iv, t)) {
                            Some((conv_iv, true)) => env.set_var(&path, conv_iv, rhs_form),
                            Some((conv_iv, false)) => env.set_var(&path, conv_iv, None),
                            None => {
                                if let Some(ref t) = target_ty
                                    && Interval::from_ir_ty(unwrap_ref_ty(t)).is_none()
                                {
                                    env.set_var(&path, Interval::top(), None);
                                    self.restore_ty_bounds(&mut env, &path, t, 0);
                                } else {
                                    env.set_var(&path, rhs_iv, rhs_form);
                                }
                            }
                        }
                    }
                    if let Some(targets) = self.mut_ref_env.aliases.get(name).cloned() {
                        for t in targets {
                            self.rebind_mutated_prefix(&mut env, &t);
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
                    let (idx_iv, _) = self.eval_expr(&mut env, index);
                    let len = self.resolve_path_array_len(name, fields);
                    self.record_bounds(&env, len, index, span.line, span.col);
                    if !env.unreachable
                        && !self.expr_has_mutation(index)
                        && let Some(n) = len
                    {
                        let n_i = i128::try_from(n).unwrap_or(i128::MAX / 4);
                        if !idx_iv.is_empty() && (idx_iv.hi < 0 || idx_iv.lo >= n_i) {
                            env.definite_trap = true;
                        }
                    }
                    let (rhs_iv, _) = self.eval_expr(&mut env, value);
                    if let Some(bop) = op.to_bin_op() {
                        let arr_expr = build_path_expr(name, fields, *span);
                        let lhs_elem = Expr::Index {
                            target: Box::new(arr_expr),
                            index: Box::new(index.clone()),
                            span: *span,
                        };
                        match bop {
                            BinOp::Div | BinOp::Rem => {
                                self.record_div(
                                    &env,
                                    &lhs_elem,
                                    value,
                                    bop == BinOp::Div,
                                    true,
                                    *span,
                                );
                            }
                            BinOp::Shl | BinOp::Shr => {
                                self.record_shift(&env, &lhs_elem, value, span.line, span.col);
                            }
                            BinOp::Add | BinOp::Sub | BinOp::Mul => {
                                self.record_overflow(
                                    &env,
                                    *span,
                                    Some(bop),
                                    &lhs_elem,
                                    Some(value),
                                );
                            }
                            _ => {}
                        }
                        if !env.unreachable
                            && !self.expr_has_mutation(index)
                            && !self.expr_has_mutation(value)
                        {
                            let elem_ty =
                                self.resolve_path_ty(name, fields).and_then(
                                    |t| match unwrap_ref_ty(&t) {
                                        IrTy::Array(elem, _) => Some((**elem).clone()),
                                        _ => None,
                                    },
                                );
                            match bop {
                                BinOp::Div | BinOp::Rem => {
                                    if rhs_iv == Interval::singleton(0) {
                                        env.definite_trap = true;
                                    }
                                }
                                BinOp::Shl | BinOp::Shr => {
                                    if let Some(ref et) = elem_ty
                                        && !rhs_iv.is_empty()
                                        && (rhs_iv.hi < 0 || rhs_iv.lo >= shift_bit_width(et))
                                    {
                                        env.definite_trap = true;
                                    }
                                }
                                BinOp::Add | BinOp::Sub | BinOp::Mul => {
                                    if let Some(ty_iv) = elem_ty
                                        .as_ref()
                                        .and_then(|t| Interval::from_ir_ty(unwrap_ref_ty(t)))
                                    {
                                        let exact = match bop {
                                            BinOp::Add => ty_iv.iv_add(rhs_iv),
                                            BinOp::Sub => ty_iv.iv_sub(rhs_iv),
                                            BinOp::Mul => ty_iv.iv_mul(rhs_iv),
                                            _ => Interval::bottom(),
                                        };
                                        if !exact.is_empty() && exact.intersect(ty_iv).is_empty() {
                                            env.definite_trap = true;
                                        }
                                    }
                                }
                                _ => {}
                            }
                        }
                    }
                    if let Some(targets) = self.mut_ref_env.aliases.get(name).cloned() {
                        for t in targets {
                            self.rebind_mutated_prefix(&mut env, &t);
                        }
                    }
                }
                Stmt::Return { value, .. } => {
                    if let Some(rv) = value {
                        let _ = self.eval_expr(&mut env, rv);
                        self.record_return_val(&env, rv);
                        self.check_ensures_at_return(&env, Some(rv));
                    } else {
                        self.finish_zero_return(&env);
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
                    let start_ty = self.resolve_ty(start).or_else(|| self.infer_expr_ty(start));
                    let end_ty = self.resolve_ty(end).or_else(|| self.infer_expr_ty(end));
                    let (raw_lo_iv, lo_form) = self.eval_expr(&mut env, start);
                    let (raw_hi_iv, hi_form) = self.eval_expr(&mut env, end);
                    let mut mutated = BTreeSet::new();
                    collect_mutated(body, &self.mut_ref_env, &mut mutated);
                    for m in &mutated {
                        self.rebind_mutated_prefix(&mut env, m);
                    }
                    let mut body_env = env.clone();
                    if let (Some(st), Some(et)) = (start_ty.as_ref(), end_ty.as_ref())
                        && is_int_ir_ty(st)
                        && is_int_ir_ty(et)
                    {
                        let var_ty = arith_int_ty(
                            unwrap_ref_ty(st),
                            is_int_literal_expr(start),
                            unwrap_ref_ty(et),
                            is_int_literal_expr(end),
                        );
                        let counter_ty = if is_signed_int_ir_ty(&var_ty) {
                            IrTy::I64
                        } else {
                            IrTy::U64
                        };
                        let narrow = var_ty != counter_ty;
                        let (lo64_iv, lo_kept) =
                            convert_to_ty(raw_lo_iv, &counter_ty).unwrap_or((raw_lo_iv, true));
                        let (hi64_iv, hi_kept) =
                            convert_to_ty(raw_hi_iv, &counter_ty).unwrap_or((raw_hi_iv, true));
                        let var_mutated = path_is_mutated(var, &mutated);
                        if lo64_iv.is_empty() || hi64_iv.is_empty() || lo64_iv.lo >= hi64_iv.hi {
                            body_env.unreachable = true;
                        } else {
                            let ty_iv = Interval::from_ir_ty(&var_ty);
                            let no_wrap = !narrow
                                || ty_iv
                                    .is_some_and(|t| lo64_iv.lo >= t.lo && hi64_iv.hi <= t.hi + 1);
                            let (iter_lo, iter_hi) = if no_wrap {
                                let lo = if var_mutated {
                                    ty_iv.map_or(i128::MIN / 4, |t| t.lo)
                                } else {
                                    ty_iv.map_or(lo64_iv.lo, |t| lo64_iv.lo.max(t.lo))
                                };
                                let hi = ty_iv.map_or(hi64_iv.hi.saturating_sub(1), |t| {
                                    hi64_iv.hi.saturating_sub(1).min(t.hi)
                                });
                                (lo, hi)
                            } else {
                                ty_iv.map_or((i128::MIN / 4, i128::MAX / 4), |t| (t.lo, t.hi))
                            };
                            let dot_prefix = format!("{var}.");
                            let saved_tys: Vec<(String, IrTy)> = self
                                .var_tys
                                .iter()
                                .filter(|(k, _)| *k == var || k.starts_with(&dot_prefix))
                                .map(|(k, t)| (k.clone(), t.clone()))
                                .collect();
                            self.var_tys
                                .retain(|k, _| k != var && !k.starts_with(&dot_prefix));
                            self.var_tys.insert(var.clone(), var_ty.clone());
                            body_env.clear_ty_bounds(var);
                            body_env.shadowed_consts.insert(var.clone());
                            if let Some(t_iv) = ty_iv {
                                body_env.set_ty_bound(var, t_iv);
                            }
                            body_env.set_var(var, Interval::new(iter_lo, iter_hi), None);
                            let mut end_muts = BTreeSet::new();
                            collect_expr_mutated(end, &self.mut_ref_env, &mut end_muts);
                            if no_wrap
                                && !var_mutated
                                && lo_kept
                                && let Some(LinearForm::Alias(ls)) = lo_form
                                && !path_is_mutated(&ls, &mutated)
                                && !path_is_mutated(&ls, &end_muts)
                                && !path_conflicts_with(&ls, var)
                            {
                                body_env.add_diff(&ls, var, 0);
                            }
                            if no_wrap
                                && hi_kept
                                && let Some(LinearForm::Alias(hs)) = hi_form
                                && !path_is_mutated(&hs, &mutated)
                                && !path_conflicts_with(&hs, var)
                            {
                                body_env.add_diff(var, &hs, -1);
                            }
                            let was_active = self.active_locals.insert(var.clone());
                            let _ = self.eval_stmts(body, body_env, false);
                            if !was_active {
                                self.active_locals.remove(var);
                            }
                            self.var_tys
                                .retain(|k, _| k != var && !k.starts_with(&dot_prefix));
                            for (k, ty) in saved_tys {
                                self.var_tys.insert(k, ty);
                            }
                        }
                    } else {
                        let dot_prefix = format!("{var}.");
                        let saved_tys: Vec<(String, IrTy)> = self
                            .var_tys
                            .iter()
                            .filter(|(k, _)| *k == var || k.starts_with(&dot_prefix))
                            .map(|(k, t)| (k.clone(), t.clone()))
                            .collect();
                        self.var_tys
                            .retain(|k, _| k != var && !k.starts_with(&dot_prefix));
                        body_env.clear_ty_bounds(var);
                        body_env.shadowed_consts.insert(var.clone());
                        body_env.set_var(var, Interval::top(), None);
                        let was_active = self.active_locals.insert(var.clone());
                        let _ = self.eval_stmts(body, body_env, false);
                        if !was_active {
                            self.active_locals.remove(var);
                        }
                        self.var_tys
                            .retain(|k, _| k != var && !k.starts_with(&dot_prefix));
                        for (k, ty) in saved_tys {
                            self.var_tys.insert(k, ty);
                        }
                    }
                }
                Stmt::While { cond, body, .. } => {
                    let mut mutated = BTreeSet::new();
                    collect_mutated(body, &self.mut_ref_env, &mut mutated);
                    collect_expr_mutated(cond, &self.mut_ref_env, &mut mutated);
                    let mut cond_muts = BTreeSet::new();
                    collect_expr_mutated(cond, &self.mut_ref_env, &mut cond_muts);
                    let mut pre_ivs = BTreeMap::new();
                    for m in &mutated {
                        pre_ivs.insert(m.clone(), env.interval_of(m));
                    }
                    for m in &mutated {
                        self.rebind_mutated_prefix(&mut env, m);
                    }
                    // Sound monotone induction: preserve lower bound for wrap-free incrementing
                    // counters and upper bound for wrap-free decrementing counters.
                    let mut probe_env = env.clone();
                    if cond_muts.is_empty() {
                        probe_env.refine_cond(cond, true, &self.consts);
                    }
                    for m in &mutated {
                        if cond_muts.iter().any(|cm| path_conflicts_with(cm, m)) {
                            continue;
                        }
                        if let Some(ty_iv) = self.var_tys.get(m).and_then(Interval::from_ir_ty)
                            && let Some(pre) = pre_ivs.get(m).copied()
                            && !pre.is_empty()
                            && let Some(dir) =
                                check_monotone_var_updates(body, m, &self.mut_ref_env)
                        {
                            let cond_iv = probe_env.interval_of(m);
                            match dir {
                                MonoDir::Inc(max_step) => {
                                    if !cond_iv.is_empty()
                                        && cond_iv
                                            .hi
                                            .checked_add(max_step)
                                            .is_some_and(|hi| hi <= ty_iv.hi)
                                    {
                                        env.tighten(m, Interval::new(pre.lo, ty_iv.hi));
                                    }
                                }
                                MonoDir::Dec(max_step) => {
                                    if !cond_iv.is_empty()
                                        && cond_iv
                                            .lo
                                            .checked_sub(max_step)
                                            .is_some_and(|lo| lo >= ty_iv.lo)
                                    {
                                        env.tighten(m, Interval::new(ty_iv.lo, pre.hi));
                                    }
                                }
                            }
                        }
                    }
                    let _ = self.eval_expr(&mut env, cond);
                    let mut body_env = env.clone();
                    if cond_muts.is_empty() {
                        body_env.refine_cond(cond, true, &self.consts);
                    }
                    for m in &cond_muts {
                        self.rebind_mutated_prefix(&mut body_env, m);
                    }
                    let _ = self.eval_stmts(body, body_env, false);
                    if !stmts_contain_break(body)
                        && !expr_contains_break(cond)
                        && cond_muts.is_empty()
                    {
                        env.refine_cond(cond, false, &self.consts);
                    }
                    for m in &cond_muts {
                        self.rebind_mutated_prefix(&mut env, m);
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
                        let _ = self.eval_expr(&mut env, cond);
                        let mut cond_muts = BTreeSet::new();
                        collect_expr_mutated(cond, &self.mut_ref_env, &mut cond_muts);
                        let mut then_env = env.clone();
                        if cond_muts.is_empty() {
                            then_env.refine_cond(cond, true, &self.consts);
                            self.refine_result_pred(&mut then_env, cond, true);
                        }
                        for m in &cond_muts {
                            self.rebind_mutated_prefix(&mut then_env, m);
                        }
                        let mut else_env = env.clone();
                        if cond_muts.is_empty() {
                            else_env.refine_cond(cond, false, &self.consts);
                            self.refine_result_pred(&mut else_env, cond, false);
                        }
                        for m in &cond_muts {
                            self.rebind_mutated_prefix(&mut else_env, m);
                        }
                        let branch_tail = check_tail_return && is_last && !else_body.is_empty();
                        let (t_out, t_exit) = self.eval_stmts(then_body, then_env, branch_tail);
                        let (e_out, e_exit) = self.eval_stmts(else_body, else_env, branch_tail);
                        match (t_exit, e_exit) {
                            (true, true) => {
                                always_exits = true;
                                env = RelEnv::unreachable();
                            }
                            (true, false) => env = e_out,
                            (false, true) => env = t_out,
                            (false, false) => env = t_out.join(&e_out),
                        }
                    } else if let Expr::Loop { body, .. } = expr {
                        let mut mutated = BTreeSet::new();
                        collect_mutated(body, &self.mut_ref_env, &mut mutated);
                        for m in &mutated {
                            self.rebind_mutated_prefix(&mut env, m);
                        }
                        let _ = self.eval_stmts(body, env.clone(), false);
                    } else {
                        let _ = self.eval_expr(&mut env, expr);
                        if check_tail_return && is_last && self.func.ret_ty != IrTy::Unit {
                            self.record_return_val(&env, expr);
                            self.check_ensures_at_return(&env, Some(expr));
                            always_exits = true;
                        }
                    }
                }
            }
        }
        if finish_on_fallthrough && !always_exits && !env.unreachable {
            self.finish_zero_return(&env);
        }
        self.var_tys = saved_var_tys;
        self.active_locals = saved_active_locals;
        if !always_exits && !env.unreachable {
            for name in &block_lets {
                env.clear_ty_bounds(name);
                if !self.active_locals.contains(name) {
                    env.shadowed_consts.remove(name);
                }
                self.rebind_mutated_prefix(&mut env, name);
            }
        }
        (env, always_exits)
    }

    /// Records whether the intervals keep the arithmetic site at `span` in range.
    /// `rhs` is `None` for unary `-`.
    fn record_overflow(
        &mut self,
        env: &RelEnv,
        span: Span,
        op: Option<BinOp>,
        lhs: &Expr,
        rhs: Option<&Expr>,
    ) {
        let site = span_key(span);
        let Some((lo, hi)) = self
            .func
            .arith_sites
            .get(&site)
            .and_then(crate::domain::int_ty_bounds)
        else {
            return;
        };
        let (exact, child_traps) = match (op, rhs) {
            (Some(op), Some(rhs)) => {
                let target_signed = self
                    .func
                    .arith_sites
                    .get(&site)
                    .map(crate::domain::is_signed_int_ir_ty);
                env.exact_arith_interval(op, lhs, rhs, &self.consts, target_signed)
            }
            _ => {
                let (li, _, traps) = env.eval_interval_checked(lhs, &self.consts);
                (li.iv_neg(), traps)
            }
        };
        let stale =
            self.expr_has_mutation(lhs) || rhs.is_some_and(|rhs| self.expr_has_mutation(rhs));
        if env.unreachable
            || (!stale && !child_traps && (exact.is_empty() || (exact.lo >= lo && exact.hi <= hi)))
        {
            self.overflow.proved.insert(site);
        } else {
            self.overflow.unproved.insert(site);
        }
    }

    /// Records a call whose plain `requires` clauses are not proved.
    fn record_call(&mut self, env: &RelEnv, span: Span, callee: &str, args: &[Expr]) {
        let has_requires = self.lookup_fn_ir(callee).is_some_and(|f| {
            f.contracts
                .iter()
                .any(|c| c.kind == ContractKind::Requires && c.fallback.is_none())
        });
        let proved = self
            .lookup_summary(callee)
            .is_some_and(|s| self.callee_requires_proved(env, s, args).is_some());
        if has_requires && !proved && !env.unreachable {
            self.overflow
                .unmet_calls
                .insert(span_key(span), callee.to_owned());
        }
    }

    fn eval_expr(&mut self, env: &mut RelEnv, expr: &Expr) -> (Interval, Option<LinearForm>) {
        match expr {
            Expr::Index {
                target,
                index,
                span,
            } => {
                let _ = self.eval_expr(env, target);
                let (idx_iv, _) = self.eval_expr(env, index);
                let len = self
                    .resolve_ty(target)
                    .or_else(|| self.infer_expr_ty(target))
                    .and_then(|t| match unwrap_ref_ty(&t) {
                        IrTy::Array(_, n) => Some(*n),
                        _ => None,
                    });
                self.record_bounds(env, len, index, span.line, span.col);
                if !env.unreachable
                    && !self.expr_has_mutation(index)
                    && let Some(n) = len
                {
                    let n_i = i128::try_from(n).unwrap_or(i128::MAX / 4);
                    if !idx_iv.is_empty() && (idx_iv.hi < 0 || idx_iv.lo >= n_i) {
                        env.definite_trap = true;
                    }
                }
                (Interval::top(), None)
            }
            Expr::Bin { op, lhs, rhs, span } => {
                let _ = self.eval_expr(env, lhs);
                match op {
                    BinOp::And => {
                        let mut lhs_muts = BTreeSet::new();
                        collect_expr_mutated(lhs, &self.mut_ref_env, &mut lhs_muts);
                        let mut refined = env.clone();
                        if lhs_muts.is_empty() {
                            refined.refine_cond(lhs, true, &self.consts);
                        }
                        for m in &lhs_muts {
                            self.rebind_mutated_prefix(&mut refined, m);
                        }
                        let _ = self.eval_expr(&mut refined, rhs);
                        if lhs_muts.is_empty() && refined.definite_trap && !env.unreachable {
                            let mut f_env = env.clone();
                            f_env.refine_cond(lhs, false, &self.consts);
                            if f_env.unreachable {
                                env.definite_trap = true;
                            }
                        }
                        let mut rhs_muts = BTreeSet::new();
                        collect_expr_mutated(rhs, &self.mut_ref_env, &mut rhs_muts);
                        for m in &rhs_muts {
                            self.rebind_mutated_prefix(env, m);
                        }
                    }
                    BinOp::Or => {
                        let mut lhs_muts = BTreeSet::new();
                        collect_expr_mutated(lhs, &self.mut_ref_env, &mut lhs_muts);
                        let mut refined = env.clone();
                        if lhs_muts.is_empty() {
                            refined.refine_cond(lhs, false, &self.consts);
                        }
                        for m in &lhs_muts {
                            self.rebind_mutated_prefix(&mut refined, m);
                        }
                        let _ = self.eval_expr(&mut refined, rhs);
                        if lhs_muts.is_empty() && refined.definite_trap && !env.unreachable {
                            let mut t_env = env.clone();
                            t_env.refine_cond(lhs, true, &self.consts);
                            if t_env.unreachable {
                                env.definite_trap = true;
                            }
                        }
                        let mut rhs_muts = BTreeSet::new();
                        collect_expr_mutated(rhs, &self.mut_ref_env, &mut rhs_muts);
                        for m in &rhs_muts {
                            self.rebind_mutated_prefix(env, m);
                        }
                    }
                    BinOp::Div | BinOp::Rem => {
                        let _ = self.eval_expr(env, rhs);
                        self.record_div(env, lhs, rhs, *op == BinOp::Div, false, *span);
                    }
                    BinOp::Shl | BinOp::Shr => {
                        let _ = self.eval_expr(env, rhs);
                        self.record_shift(env, lhs, rhs, span.line, span.col);
                    }
                    _ => {
                        let _ = self.eval_expr(env, rhs);
                        if matches!(op, BinOp::Add | BinOp::Sub | BinOp::Mul) {
                            self.record_overflow(env, *span, Some(*op), lhs, Some(rhs));
                        }
                    }
                }
                if self.expr_has_mutation(lhs) || self.expr_has_mutation(rhs) {
                    (Interval::top(), None)
                } else {
                    let (iv, form, traps) = env.eval_interval_checked(expr, &self.consts);
                    if !env.unreachable && traps {
                        env.definite_trap = true;
                    }
                    (iv, form)
                }
            }
            Expr::Unary {
                op,
                expr: inner,
                span,
            } => {
                let _ = self.eval_expr(env, inner);
                if *op == UnOp::Neg {
                    self.record_overflow(env, *span, None, inner, None);
                }
                if self.expr_has_mutation(inner) {
                    (Interval::top(), None)
                } else {
                    let (iv, form, traps) = env.eval_interval_checked(expr, &self.consts);
                    if !env.unreachable && traps {
                        env.definite_trap = true;
                    }
                    (iv, form)
                }
            }
            Expr::Call {
                callee, args, span, ..
            } => {
                let mut arg_evals = Vec::with_capacity(args.len());
                for a in args {
                    arg_evals.push(self.eval_expr(env, a));
                }
                self.record_call(env, *span, callee, args);
                let ret = if !self.has_fn_or_extern(callee)
                    && let Some(b) = parse_int_builtin(callee)
                    && args.len() == b.arity()
                {
                    match b {
                        IntBuiltin::AsWrap(t) => {
                            let arg_iv = if self.expr_has_mutation(&args[0]) {
                                arg_evals.first().map_or_else(Interval::top, |(iv, _)| *iv)
                            } else {
                                env.eval_interval(&args[0], &self.consts).0
                            };
                            let wrapped = wrap_interval_to_ty(arg_iv, &t)
                                .map_or_else(Interval::top, |(w, _)| w);
                            (wrapped, None)
                        }
                        IntBuiltin::Wrap(op) => {
                            let w_ty = self.infer_expr_ty(expr);
                            if !self.expr_has_mutation(&args[0])
                                && !self.expr_has_mutation(&args[1])
                                && let Some(ref w) = w_ty
                                && is_int_ir_ty(w)
                            {
                                let (li, _) = env.eval_interval(&args[0], &self.consts);
                                let (ri, _) = env.eval_interval(&args[1], &self.consts);
                                let raw = match op {
                                    BinOp::Add => li.iv_add(ri),
                                    BinOp::Sub => li.iv_sub(ri),
                                    BinOp::Mul => li.iv_mul(ri),
                                    _ => Interval::top(),
                                };
                                let wrapped = wrap_interval_to_ty(raw, w)
                                    .map_or_else(Interval::top, |(iv, _)| iv);
                                (wrapped, None)
                            } else {
                                (
                                    w_ty.as_ref()
                                        .and_then(|t| Interval::from_ir_ty(unwrap_ref_ty(t)))
                                        .unwrap_or_else(Interval::top),
                                    None,
                                )
                            }
                        }
                        IntBuiltin::Try(_) | IntBuiltin::AsFloat(_) => (Interval::top(), None),
                    }
                } else if let Some(summary) = self.lookup_summary(callee)
                    && self.callee_requires_proved(env, summary, args).is_some()
                    && let Some(ret_iv) = summary.direct_ret
                {
                    (ret_iv, None)
                } else {
                    (Interval::top(), None)
                };
                let mut call_muts = BTreeSet::new();
                for a in args {
                    collect_call_arg_mut_roots(a, &self.mut_ref_env, &mut call_muts);
                }
                for path in call_muts {
                    self.rebind_mutated_prefix(env, &path);
                }
                ret
            }
            Expr::MethodCall {
                receiver,
                method,
                args,
                ..
            } => {
                let _ = self.eval_expr(env, receiver);
                for a in args {
                    let _ = self.eval_expr(env, a);
                }
                let ret = if self
                    .resolve_ty(receiver)
                    .is_some_and(|t| matches!(unwrap_ref_ty(&t), IrTy::Handle(_)))
                {
                    if method == "index"
                        && let Some(p) = expr_to_path(receiver)
                    {
                        let hk = handle_idx_key(&p);
                        let iv = env
                            .interval_of(&hk)
                            .intersect(Interval::new(0, i128::from(u32::MAX)));
                        (iv, Some(LinearForm::Alias(hk)))
                    } else if matches!(method.as_str(), "index" | "generation") {
                        (Interval::new(0, i128::from(u32::MAX)), None)
                    } else {
                        (Interval::top(), None)
                    }
                } else {
                    (Interval::top(), None)
                };
                let mut call_muts = BTreeSet::new();
                collect_call_arg_mut_roots(receiver, &self.mut_ref_env, &mut call_muts);
                for a in args {
                    collect_call_arg_mut_roots(a, &self.mut_ref_env, &mut call_muts);
                }
                for path in call_muts {
                    self.rebind_mutated_prefix(env, &path);
                }
                ret
            }
            Expr::Try(inner, _) => {
                if let Expr::Call {
                    callee, args, span, ..
                } = inner.as_ref()
                {
                    for a in args {
                        let _ = self.eval_expr(env, a);
                    }
                    self.record_call(env, *span, callee, args);
                    let ret = if let Some(summary) = self.lookup_summary(callee)
                        && self.callee_requires_proved(env, summary, args).is_some()
                        && let Some(ok_iv) = summary.ok_ret
                    {
                        (ok_iv, None)
                    } else {
                        (Interval::top(), None)
                    };
                    let mut call_muts = BTreeSet::new();
                    for a in args {
                        collect_call_arg_mut_roots(a, &self.mut_ref_env, &mut call_muts);
                    }
                    for path in call_muts {
                        self.rebind_mutated_prefix(env, &path);
                    }
                    self.check_ensures_at_try_exit(env);
                    return ret;
                }
                let _ = self.eval_expr(env, inner);
                self.check_ensures_at_try_exit(env);
                (Interval::top(), None)
            }
            Expr::ArrayLit(items, _) => {
                for it in items {
                    let _ = self.eval_expr(env, it);
                }
                (Interval::top(), None)
            }
            Expr::ArrayRepeat { value, .. } => {
                let _ = self.eval_expr(env, value);
                (Interval::top(), None)
            }
            Expr::StructLit { fields, .. } => {
                for (_, fe) in fields {
                    let _ = self.eval_expr(env, fe);
                }
                (Interval::top(), None)
            }
            Expr::Match {
                scrutinee, arms, ..
            } => {
                let _ = self.eval_expr(env, scrutinee);
                let scrut_ty = self
                    .resolve_ty(scrutinee)
                    .or_else(|| self.infer_expr_ty(scrutinee));
                let mut mutated = BTreeSet::new();
                let mut any_arm_reachable = false;
                let mut all_arms_trapped = !arms.is_empty();
                for arm in arms {
                    let mut arm_env = env.clone();
                    if let Some(b) = &arm.binding {
                        let dot_prefix = format!("{b}.");
                        let saved_tys: Vec<(String, IrTy)> = self
                            .var_tys
                            .iter()
                            .filter(|(k, _)| *k == b || k.starts_with(&dot_prefix))
                            .map(|(k, t)| (k.clone(), t.clone()))
                            .collect();
                        self.var_tys
                            .retain(|k, _| k != b && !k.starts_with(&dot_prefix));
                        arm_env.clear_ty_bounds(b);
                        arm_env.shadowed_consts.insert(b.clone());
                        arm_env.invalidate_var(b);
                        if let Some(b_ty) = scrut_ty
                            .as_ref()
                            .and_then(|st| match_arm_binding_ty(self.module, st, arm))
                        {
                            self.var_tys.insert(b.clone(), b_ty.clone());
                            self.restore_ty_bounds(&mut arm_env, b, &b_ty, 0);
                        } else {
                            arm_env.set_var(b, Interval::top(), None);
                        }
                        let was_active = self.active_locals.insert(b.clone());
                        let _ = self.eval_expr(&mut arm_env, &arm.expr);
                        if !was_active {
                            self.active_locals.remove(b);
                        }
                        self.var_tys
                            .retain(|k, _| k != b && !k.starts_with(&dot_prefix));
                        for (k, ty) in saved_tys {
                            self.var_tys.insert(k, ty);
                        }
                    } else {
                        let _ = self.eval_expr(&mut arm_env, &arm.expr);
                    }
                    if !arm_env.unreachable {
                        any_arm_reachable = true;
                        all_arms_trapped &= arm_env.definite_trap;
                    }
                    collect_expr_mutated(&arm.expr, &self.mut_ref_env, &mut mutated);
                }
                for m in &mutated {
                    self.rebind_mutated_prefix(env, m);
                }
                if !env.unreachable
                    && any_arm_reachable
                    && all_arms_trapped
                    && scrut_ty
                        .as_ref()
                        .is_some_and(|st| match_is_exhaustive(self.module, st, arms))
                {
                    env.definite_trap = true;
                }
                (Interval::top(), None)
            }
            Expr::If {
                cond,
                then_body,
                else_body,
                ..
            } => {
                let _ = self.eval_expr(env, cond);
                let mut cond_muts = BTreeSet::new();
                collect_expr_mutated(cond, &self.mut_ref_env, &mut cond_muts);
                let mut t_env = env.clone();
                if cond_muts.is_empty() {
                    t_env.refine_cond(cond, true, &self.consts);
                    self.refine_result_pred(&mut t_env, cond, true);
                }
                for m in &cond_muts {
                    self.rebind_mutated_prefix(&mut t_env, m);
                }
                let mut e_env = env.clone();
                if cond_muts.is_empty() {
                    e_env.refine_cond(cond, false, &self.consts);
                    self.refine_result_pred(&mut e_env, cond, false);
                }
                for m in &cond_muts {
                    self.rebind_mutated_prefix(&mut e_env, m);
                }
                let (t_out, t_exit) = self.eval_stmts(then_body, t_env, false);
                let (e_out, e_exit) = self.eval_stmts(else_body, e_env, false);
                let mut mutated = BTreeSet::new();
                collect_mutated(then_body, &self.mut_ref_env, &mut mutated);
                collect_mutated(else_body, &self.mut_ref_env, &mut mutated);
                for m in &mutated {
                    self.rebind_mutated_prefix(env, m);
                }
                let branch_out = match (t_exit, e_exit) {
                    (true, true) => {
                        env.unreachable = true;
                        None
                    }
                    (true, false) => Some(e_out),
                    (false, true) => Some(t_out),
                    (false, false) => Some(t_out.join(&e_out)),
                };
                if let Some(out) = branch_out
                    && !env.unreachable
                    && out.definite_trap
                {
                    env.definite_trap = true;
                }
                (Interval::top(), None)
            }
            Expr::Loop { body, .. } => {
                let mut mutated = BTreeSet::new();
                collect_mutated(body, &self.mut_ref_env, &mut mutated);
                for m in &mutated {
                    self.rebind_mutated_prefix(env, m);
                }
                let _ = self.eval_stmts(body, env.clone(), false);
                (Interval::top(), None)
            }
            Expr::Borrow { target, .. } | Expr::Field { target, .. } => {
                let _ = self.eval_expr(env, target);
                if self.expr_has_mutation(target) {
                    (Interval::top(), None)
                } else {
                    env.eval_interval(expr, &self.consts)
                }
            }
            Expr::Ident(name, span) => {
                if !self.active_locals.contains(name) && self.may_trap_consts.contains(name) {
                    if !env.unreachable {
                        self.obligations.push(ObligationReport {
                            kind: ObligationKind::Overflow,
                            line: span.line,
                            col: span.col,
                            status: ObligationStatus::Unknown,
                            detail: format!(
                                "module const '{name}' initializer is not proved trap-free"
                            ),
                        });
                        if self.definite_trap_consts.contains(name) {
                            env.definite_trap = true;
                        }
                    }
                    (Interval::top(), None)
                } else {
                    env.eval_interval(expr, &self.consts)
                }
            }
            _ => env.eval_interval(expr, &self.consts),
        }
    }

    fn infer_expr_ty(&self, expr: &Expr) -> Option<IrTy> {
        self.infer_expr_ty_in(&self.var_tys, &self.active_locals, expr)
    }

    fn infer_expr_ty_in(
        &self,
        var_tys: &BTreeMap<String, IrTy>,
        active_locals: &BTreeSet<String>,
        expr: &Expr,
    ) -> Option<IrTy> {
        match expr {
            Expr::Int(_, _) => Some(IrTy::U64),
            Expr::Bool(_, _) => Some(IrTy::Bool),
            Expr::Ident(n, _) => resolve_ty_in(self.module, var_tys, expr).or_else(|| {
                (!active_locals.contains(n))
                    .then(|| {
                        self.module
                            .consts
                            .iter()
                            .find(|c| c.name == *n)
                            .map(|c| c.ty.clone())
                    })
                    .flatten()
            }),
            Expr::Field { target, name, .. } => {
                resolve_ty_in(self.module, var_tys, expr).or_else(|| {
                    let tgt = resolve_ty_in(self.module, var_tys, target)
                        .or_else(|| self.infer_expr_ty_in(var_tys, active_locals, target))?;
                    let IrTy::Named(sname) = unwrap_ref_ty(&tgt) else {
                        return None;
                    };
                    let st = self.module.structs.iter().find(|s| &s.name == sname)?;
                    st.fields
                        .iter()
                        .find(|f| f.name == *name)
                        .map(|f| f.ty.clone())
                })
            }
            Expr::Borrow { is_mut, target, .. } => resolve_ty_in(self.module, var_tys, target)
                .or_else(|| self.infer_expr_ty_in(var_tys, active_locals, target))
                .map(|inner| IrTy::Ref {
                    is_mut: *is_mut,
                    inner: Box::new(inner),
                }),
            Expr::StructLit { name, .. } => Some(IrTy::Named(name.clone())),
            Expr::Unary {
                op: UnOp::Neg,
                expr: inner,
                ..
            } => {
                let inner_ty = self.infer_expr_ty_in(var_tys, active_locals, inner);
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
                let ty = resolve_ty_in(self.module, var_tys, inner)
                    .or_else(|| self.infer_expr_ty_in(var_tys, active_locals, inner));
                Some(bit_not_ty(ty.as_ref()))
            }
            Expr::ArrayLit(items, _) => items
                .first()
                .and_then(|e| self.infer_expr_ty_in(var_tys, active_locals, e))
                .map(|el| IrTy::Array(Box::new(el), items.len())),
            Expr::ArrayRepeat { value, len, .. } => self
                .infer_expr_ty_in(var_tys, active_locals, value)
                .map(|el| IrTy::Array(Box::new(el), *len)),
            Expr::Bin {
                op: op @ (BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor | BinOp::Shl | BinOp::Shr),
                lhs,
                rhs,
                ..
            } => {
                let ty_of = |e: &Expr| {
                    resolve_ty_in(self.module, var_tys, e)
                        .or_else(|| self.infer_expr_ty_in(var_tys, active_locals, e))
                };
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
                let lt = resolve_ty_in(self.module, var_tys, lhs)
                    .or_else(|| self.infer_expr_ty_in(var_tys, active_locals, lhs));
                let rt = resolve_ty_in(self.module, var_tys, rhs)
                    .or_else(|| self.infer_expr_ty_in(var_tys, active_locals, rhs));
                let (Some(lt), Some(rt)) = (lt, rt) else {
                    return None;
                };
                let lt_u = unwrap_ref_ty(&lt);
                let rt_u = unwrap_ref_ty(&rt);
                if is_int_ir_ty(lt_u) && is_int_ir_ty(rt_u) {
                    Some(arith_int_ty(
                        lt_u,
                        is_int_literal_expr(lhs),
                        rt_u,
                        is_int_literal_expr(rhs),
                    ))
                } else if matches!(lt_u, IrTy::F64) || matches!(rt_u, IrTy::F64) {
                    Some(IrTy::F64)
                } else if matches!(lt_u, IrTy::F32) || matches!(rt_u, IrTy::F32) {
                    Some(IrTy::F32)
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
            Expr::Index { target, .. } => {
                let tgt = resolve_ty_in(self.module, var_tys, target)
                    .or_else(|| self.infer_expr_ty_in(var_tys, active_locals, target))?;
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
                if let Some(f) = self.lookup_fn_ir(callee) {
                    return Some(f.ret_ty.clone());
                }
                if let Some(ex) = self.module.externs.iter().find(|ex| ex.name == *callee) {
                    return Some(ex.ret_ty.clone());
                }
                if let Some(b) = parse_int_builtin(callee)
                    && args.len() == b.arity()
                {
                    let arg_tys: Vec<Option<IrTy>> = args
                        .iter()
                        .map(|a| {
                            resolve_ty_in(self.module, var_tys, a)
                                .or_else(|| self.infer_expr_ty_in(var_tys, active_locals, a))
                        })
                        .collect();
                    return int_builtin_ret_ty(&b, &arg_tys, args);
                }
                None
            }
            Expr::Try(inner, _) => match self.infer_expr_ty_in(var_tys, active_locals, inner)? {
                IrTy::Result(ok, _) | IrTy::Option(ok) => Some(*ok),
                _ => None,
            },
            Expr::MethodCall {
                receiver, method, ..
            } => {
                if matches!(method.as_str(), "index" | "generation")
                    && resolve_ty_in(self.module, var_tys, receiver)
                        .or_else(|| self.infer_expr_ty_in(var_tys, active_locals, receiver))
                        .is_some_and(|t| matches!(unwrap_ref_ty(&t), IrTy::Handle(_)))
                {
                    Some(IrTy::U32)
                } else if method == "is_valid" {
                    Some(IrTy::Bool)
                } else {
                    None
                }
            }
            Expr::Match { span, .. } | Expr::If { span, .. } => self
                .func
                .arm_tys
                .get(&span_key(*span))
                .filter(|t| !matches!(t, IrTy::Unit))
                .cloned(),
            _ => None,
        }
    }
}

fn resolve_ty_in(module: &ModuleIr, var_tys: &BTreeMap<String, IrTy>, expr: &Expr) -> Option<IrTy> {
    let path = expr_to_path(expr)?;
    if let Some(ty) = var_tys.get(&path) {
        return Some(ty.clone());
    }
    // Fallback: resolve dotted field chains through struct definitions.
    let mut parts = path.split('.');
    let root = parts.next()?;
    let mut cur = var_tys.get(root)?.clone();
    for field in parts {
        cur = unwrap_ref_ty(&cur).clone();
        let IrTy::Named(sname) = cur else {
            return None;
        };
        let st = module.structs.iter().find(|s| s.name == sname)?;
        let sf = st.fields.iter().find(|f| f.name == field)?;
        cur = sf.ty.clone();
    }
    Some(cur)
}

fn handle_idx_key(path: &str) -> String {
    format!("{path}.__handle_idx")
}

fn ok_handle_idx_key(path: &str) -> String {
    format!("{path}.__ok_handle_idx")
}

fn arg_to_path(expr: &Expr) -> Option<String> {
    match expr {
        Expr::Borrow { target, .. } => arg_to_path(target),
        other => expr_to_path(other),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MonoDir {
    Inc(i128),
    Dec(i128),
}

fn combine_seq_mono(cur: Option<MonoDir>, next: Option<MonoDir>) -> Option<Option<MonoDir>> {
    match (cur, next) {
        (None, n) | (n, None) => Some(n),
        (Some(MonoDir::Inc(a)), Some(MonoDir::Inc(b))) => {
            Some(Some(MonoDir::Inc(a.saturating_add(b))))
        }
        (Some(MonoDir::Dec(a)), Some(MonoDir::Dec(b))) => {
            Some(Some(MonoDir::Dec(a.saturating_add(b))))
        }
        _ => None,
    }
}

fn combine_branch_mono(a: Option<MonoDir>, b: Option<MonoDir>) -> Option<Option<MonoDir>> {
    match (a, b) {
        (None, x) | (x, None) => Some(x),
        (Some(MonoDir::Inc(x)), Some(MonoDir::Inc(y))) => Some(Some(MonoDir::Inc(x.max(y)))),
        (Some(MonoDir::Dec(x)), Some(MonoDir::Dec(y))) => Some(Some(MonoDir::Dec(x.max(y)))),
        _ => None,
    }
}

fn path_conflicts_with(path: &str, var: &str) -> bool {
    path == var
        || var
            .strip_prefix(path)
            .is_some_and(|rest| rest.starts_with('.'))
        || path
            .strip_prefix(var)
            .is_some_and(|rest| rest.starts_with('.'))
}

fn expr_mutates_var(expr: &Expr, var: &str, mut_env: &MutRefEnv) -> bool {
    let mut mutated = BTreeSet::new();
    collect_expr_mutated(expr, mut_env, &mut mutated);
    path_is_mutated(var, &mutated)
}

fn scan_monotone_updates(
    stmts: &[Stmt],
    var: &str,
    mut_env: &MutRefEnv,
) -> Option<Option<MonoDir>> {
    let mut acc: Option<MonoDir> = None;
    for stmt in stmts {
        match stmt {
            Stmt::Let { name, value, .. } => {
                if expr_mutates_var(value, var, mut_env) || path_conflicts_with(name, var) {
                    return None;
                }
            }
            Stmt::Assign {
                name,
                fields,
                op,
                value,
                ..
            } => {
                if expr_mutates_var(value, var, mut_env) {
                    return None;
                }
                if mut_env
                    .aliases
                    .get(name)
                    .is_some_and(|ts| ts.iter().any(|t| path_conflicts_with(t, var)))
                {
                    return None;
                }
                let path = if fields.is_empty() {
                    name.clone()
                } else {
                    format!("{name}.{}", fields.join("."))
                };
                if path != var {
                    if path_conflicts_with(&path, var) {
                        return None;
                    }
                    continue;
                }
                let step = match op.to_bin_op() {
                    Some(BinOp::Add) => match value {
                        Expr::Int(k, _) if (1..=64).contains(k) => {
                            Some(MonoDir::Inc(i128::from(*k)))
                        }
                        _ => None,
                    },
                    Some(BinOp::Sub) => match value {
                        Expr::Int(k, _) if (1..=64).contains(k) => {
                            Some(MonoDir::Dec(i128::from(*k)))
                        }
                        _ => None,
                    },
                    None => match value {
                        Expr::Bin {
                            op: BinOp::Add,
                            lhs,
                            rhs,
                            ..
                        } => {
                            if expr_to_path(lhs).as_deref() == Some(var)
                                && let Expr::Int(k, _) = rhs.as_ref()
                                && (1..=64).contains(k)
                            {
                                Some(MonoDir::Inc(i128::from(*k)))
                            } else if expr_to_path(rhs).as_deref() == Some(var)
                                && let Expr::Int(k, _) = lhs.as_ref()
                                && (1..=64).contains(k)
                            {
                                Some(MonoDir::Inc(i128::from(*k)))
                            } else {
                                None
                            }
                        }
                        Expr::Bin {
                            op: BinOp::Sub,
                            lhs,
                            rhs,
                            ..
                        } if expr_to_path(lhs).as_deref() == Some(var)
                            && let Expr::Int(k, _) = rhs.as_ref()
                            && (1..=64).contains(k) =>
                        {
                            Some(MonoDir::Dec(i128::from(*k)))
                        }
                        _ => None,
                    },
                    _ => None,
                };
                let dir = step?;
                acc = combine_seq_mono(acc, Some(dir))?;
            }
            Stmt::IndexAssign {
                name,
                fields,
                index,
                value,
                ..
            } => {
                let path = if fields.is_empty() {
                    name.clone()
                } else {
                    format!("{name}.{}", fields.join("."))
                };
                if path_conflicts_with(&path, var)
                    || mut_env
                        .aliases
                        .get(name)
                        .is_some_and(|ts| ts.iter().any(|t| path_conflicts_with(t, var)))
                    || expr_mutates_var(index, var, mut_env)
                    || expr_mutates_var(value, var, mut_env)
                {
                    return None;
                }
            }
            Stmt::Return { value, .. } => {
                if value
                    .as_ref()
                    .is_some_and(|v| expr_mutates_var(v, var, mut_env))
                {
                    return None;
                }
            }
            Stmt::ForRange {
                var: loop_var,
                start,
                end,
                body,
                ..
            } => {
                if expr_mutates_var(start, var, mut_env)
                    || expr_mutates_var(end, var, mut_env)
                    || path_conflicts_with(loop_var, var)
                {
                    return None;
                }
                let mut inner_mut = BTreeSet::new();
                collect_mutated(body, mut_env, &mut inner_mut);
                if path_is_mutated(var, &inner_mut) {
                    return None;
                }
            }
            Stmt::While { cond, body, .. } => {
                if expr_mutates_var(cond, var, mut_env) {
                    return None;
                }
                let mut inner_mut = BTreeSet::new();
                collect_mutated(body, mut_env, &mut inner_mut);
                if path_is_mutated(var, &inner_mut) {
                    return None;
                }
            }
            Stmt::Expr(Expr::If {
                cond,
                then_body,
                else_body,
                ..
            }) => {
                if expr_mutates_var(cond, var, mut_env) {
                    return None;
                }
                let t = scan_monotone_updates(then_body, var, mut_env)?;
                let e = scan_monotone_updates(else_body, var, mut_env)?;
                let branch = combine_branch_mono(t, e)?;
                acc = combine_seq_mono(acc, branch)?;
            }
            Stmt::Expr(Expr::Loop { body, .. }) => {
                let mut inner_mut = BTreeSet::new();
                collect_mutated(body, mut_env, &mut inner_mut);
                if path_is_mutated(var, &inner_mut) {
                    return None;
                }
            }
            Stmt::Expr(other) => {
                if expr_mutates_var(other, var, mut_env) {
                    return None;
                }
            }
            Stmt::Break(_) | Stmt::Continue(_) => {}
        }
    }
    Some(acc)
}

fn check_monotone_var_updates(stmts: &[Stmt], var: &str, mut_env: &MutRefEnv) -> Option<MonoDir> {
    scan_monotone_updates(stmts, var, mut_env).flatten()
}

fn detect_result_pred(func: &FnIr) -> Option<ResultPredKind> {
    if func.params.len() != 1 || func.ret_ty != IrTy::Bool {
        return None;
    }
    if func
        .contracts
        .iter()
        .any(|c| c.kind == ContractKind::Requires)
    {
        return None;
    }
    if !matches!(func.params[0].1, IrTy::Result(_, _)) {
        return None;
    }
    let pname = &func.params[0].0;
    let [
        Stmt::Expr(Expr::Match {
            scrutinee, arms, ..
        }),
    ] = func.body.as_slice()
    else {
        return None;
    };
    if expr_to_path(scrutinee).as_deref() != Some(pname.as_str()) {
        return None;
    }
    if arms.len() != 2 {
        return None;
    }
    let mut ok_bool: Option<bool> = None;
    let mut err_bool: Option<bool> = None;
    for arm in arms {
        let Expr::Bool(val, _) = arm.expr else {
            return None;
        };
        if arm.pat == "Ok" || arm.pat.ends_with("::Ok") {
            if ok_bool.is_some() {
                return None;
            }
            ok_bool = Some(val);
        } else if arm.pat == "Err" || arm.pat.ends_with("::Err") {
            if err_bool.is_some() {
                return None;
            }
            err_bool = Some(val);
        } else {
            return None;
        }
    }
    match (ok_bool, err_bool) {
        (Some(false), Some(true)) => Some(ResultPredKind::IsErr),
        (Some(true), Some(false)) => Some(ResultPredKind::IsOk),
        _ => None,
    }
}

pub(crate) fn unwrap_ref_ty(mut ty: &IrTy) -> &IrTy {
    while let IrTy::Ref { inner, .. } = ty {
        ty = inner.as_ref();
    }
    ty
}

pub(crate) struct ModuleConstInfo {
    pub(crate) values: BTreeMap<String, i128>,
    pub(crate) definite_traps: BTreeSet<String>,
    pub(crate) may_trap: BTreeSet<String>,
}

enum ConstEval {
    Val(i128, IrTy),
    Trap,
    Unknown,
}

fn eval_const_bin(
    op: BinOp,
    lhs: &Expr,
    rhs: &Expr,
    known: &BTreeMap<String, (i128, IrTy)>,
    traps: &BTreeSet<String>,
    shadowed_builtins: &BTreeSet<String>,
    depth: usize,
) -> ConstEval {
    match op {
        BinOp::And => {
            let (lv, _) =
                match eval_const_typed(lhs, known, traps, shadowed_builtins, None, depth + 1) {
                    ConstEval::Val(v, t) => (v, t),
                    ConstEval::Trap => return ConstEval::Trap,
                    ConstEval::Unknown => return ConstEval::Unknown,
                };
            if lv == 0 {
                return ConstEval::Val(0, IrTy::Bool);
            }
            return match eval_const_typed(rhs, known, traps, shadowed_builtins, None, depth + 1) {
                ConstEval::Val(rv, _) => ConstEval::Val(i128::from(rv != 0), IrTy::Bool),
                ConstEval::Trap => ConstEval::Trap,
                ConstEval::Unknown => ConstEval::Unknown,
            };
        }
        BinOp::Or => {
            let (lv, _) =
                match eval_const_typed(lhs, known, traps, shadowed_builtins, None, depth + 1) {
                    ConstEval::Val(v, t) => (v, t),
                    ConstEval::Trap => return ConstEval::Trap,
                    ConstEval::Unknown => return ConstEval::Unknown,
                };
            if lv != 0 {
                return ConstEval::Val(1, IrTy::Bool);
            }
            return match eval_const_typed(rhs, known, traps, shadowed_builtins, None, depth + 1) {
                ConstEval::Val(rv, _) => ConstEval::Val(i128::from(rv != 0), IrTy::Bool),
                ConstEval::Trap => ConstEval::Trap,
                ConstEval::Unknown => ConstEval::Unknown,
            };
        }
        _ => {}
    }
    let lhs_eval = eval_const_typed(lhs, known, traps, shadowed_builtins, None, depth + 1);
    let rhs_eval = eval_const_typed(rhs, known, traps, shadowed_builtins, None, depth + 1);
    let (lv, lt, rv, rt) = match (lhs_eval, rhs_eval) {
        (ConstEval::Trap, _) | (_, ConstEval::Trap) => return ConstEval::Trap,
        (ConstEval::Val(lv, lt), ConstEval::Val(rv, rt)) => (lv, lt, rv, rt),
        _ => return ConstEval::Unknown,
    };
    let lu = u128::from_le_bytes(lv.to_le_bytes()) as u64;
    let ru = u128::from_le_bytes(rv.to_le_bytes()) as u64;
    let li = lu as i64;
    let ri = ru as i64;
    let signed = is_signed_ir_ty(&lt) || is_signed_ir_ty(&rt);
    match op {
        BinOp::Add | BinOp::Sub | BinOp::Mul => {
            let w = arith_int_ty(&lt, is_int_literal_expr(lhs), &rt, is_int_literal_expr(rhs));
            let Some((lo, hi)) = crate::domain::int_ty_bounds(&w) else {
                return ConstEval::Unknown;
            };
            let (a, b) = if is_signed_int_ir_ty(&w) {
                (i128::from(li), i128::from(ri))
            } else {
                (i128::from(lu), i128::from(ru))
            };
            let exact = match op {
                BinOp::Add => a.checked_add(b),
                BinOp::Sub => a.checked_sub(b),
                BinOp::Mul => a.checked_mul(b),
                _ => return ConstEval::Unknown,
            };
            match exact {
                Some(v) if v >= lo && v <= hi => ConstEval::Val(v, w),
                _ => ConstEval::Trap,
            }
        }
        BinOp::Div | BinOp::Rem => {
            let w = arith_int_ty(&lt, is_int_literal_expr(lhs), &rt, is_int_literal_expr(rhs));
            let w_signed = is_signed_int_ir_ty(&w);
            if w_signed {
                let Some((lo, hi)) = crate::domain::int_ty_bounds(&w) else {
                    return ConstEval::Unknown;
                };
                if ri == 0 || (li == i64::MIN && ri == -1) || (i128::from(li) == lo && ri == -1) {
                    return ConstEval::Trap;
                }
                let res = if op == BinOp::Div { li / ri } else { li % ri };
                if op == BinOp::Div
                    && matches!(w, IrTy::I8 | IrTy::I16 | IrTy::I32)
                    && i128::from(res) > hi
                {
                    return ConstEval::Trap;
                }
                match coerce_const_i128(i128::from(res), &w) {
                    Some(c) => ConstEval::Val(c, w),
                    None => ConstEval::Unknown,
                }
            } else {
                if ru == 0 {
                    return ConstEval::Trap;
                }
                let res = if op == BinOp::Div { lu / ru } else { lu % ru };
                match coerce_const_i128(i128::from(res), &w) {
                    Some(c) => ConstEval::Val(c, w),
                    None => ConstEval::Unknown,
                }
            }
        }
        BinOp::BitAnd => {
            let w = bit_ty(op, Some(&lt), lhs, Some(&rt), rhs);
            match coerce_const_i128(i128::from(lu & ru), &w) {
                Some(c) => ConstEval::Val(c, w),
                None => ConstEval::Unknown,
            }
        }
        BinOp::BitOr => {
            let w = bit_ty(op, Some(&lt), lhs, Some(&rt), rhs);
            match coerce_const_i128(i128::from(lu | ru), &w) {
                Some(c) => ConstEval::Val(c, w),
                None => ConstEval::Unknown,
            }
        }
        BinOp::BitXor => {
            let w = bit_ty(op, Some(&lt), lhs, Some(&rt), rhs);
            match coerce_const_i128(i128::from(lu ^ ru), &w) {
                Some(c) => ConstEval::Val(c, w),
                None => ConstEval::Unknown,
            }
        }
        BinOp::Shl | BinOp::Shr => {
            let width = shift_bit_width(&lt);
            if rv < 0 || rv >= width {
                return ConstEval::Trap;
            }
            let Ok(sh) = u32::try_from(rv) else {
                return ConstEval::Trap;
            };
            let res = if op == BinOp::Shl {
                lu.wrapping_shl(sh)
            } else if is_signed_ir_ty(&lt) {
                li.wrapping_shr(sh).cast_unsigned()
            } else {
                lu.wrapping_shr(sh)
            };
            let w = bit_ty(op, Some(&lt), lhs, Some(&rt), rhs);
            match coerce_const_i128(i128::from(res), &w) {
                Some(c) => ConstEval::Val(c, w),
                None => ConstEval::Unknown,
            }
        }
        BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
            let b = if signed {
                match op {
                    BinOp::Eq => li == ri,
                    BinOp::Ne => li != ri,
                    BinOp::Lt => li < ri,
                    BinOp::Le => li <= ri,
                    BinOp::Gt => li > ri,
                    BinOp::Ge => li >= ri,
                    _ => return ConstEval::Unknown,
                }
            } else {
                match op {
                    BinOp::Eq => lu == ru,
                    BinOp::Ne => lu != ru,
                    BinOp::Lt => lu < ru,
                    BinOp::Le => lu <= ru,
                    BinOp::Gt => lu > ru,
                    BinOp::Ge => lu >= ru,
                    _ => return ConstEval::Unknown,
                }
            };
            ConstEval::Val(i128::from(b), IrTy::Bool)
        }
        BinOp::And | BinOp::Or => ConstEval::Unknown,
    }
}

fn const_c11_raw_ty(
    expr: &Expr,
    known: &BTreeMap<String, (i128, IrTy)>,
    shadowed_builtins: &BTreeSet<String>,
    depth: usize,
) -> Option<IrTy> {
    if depth >= 32 {
        return None;
    }
    match expr {
        Expr::Int(_, _) => Some(IrTy::U64),
        Expr::Bool(_, _) => Some(IrTy::Bool),
        Expr::Ident(n, _) => known.get(n).map(|(_, t)| t.clone()),
        Expr::Unary {
            op: srx_sn::frontend::UnOp::Not,
            ..
        } => Some(IrTy::Bool),
        Expr::Unary {
            op: srx_sn::frontend::UnOp::Neg,
            expr: inner,
            ..
        } => {
            if !is_syntax_int_literal_expr(inner)
                && let Some(t) = const_c11_raw_ty(inner, known, shadowed_builtins, depth + 1)
                && is_signed_int_ir_ty(&t)
            {
                Some(t)
            } else {
                Some(IrTy::I64)
            }
        }
        Expr::Unary {
            op: srx_sn::frontend::UnOp::BitNot,
            expr: inner,
            ..
        } => const_c11_raw_ty(inner, known, shadowed_builtins, depth + 1),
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
        Expr::Bin {
            op: BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem,
            lhs,
            rhs,
            ..
        } => {
            let lt = const_c11_raw_ty(lhs, known, shadowed_builtins, depth + 1)?;
            let rt = const_c11_raw_ty(rhs, known, shadowed_builtins, depth + 1)?;
            Some(arith_int_ty(
                &lt,
                is_int_literal_expr(lhs),
                &rt,
                is_int_literal_expr(rhs),
            ))
        }
        Expr::Bin {
            op: op @ (BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor | BinOp::Shl | BinOp::Shr),
            lhs,
            rhs,
            ..
        } => {
            let ty_of = |e: &Expr| const_c11_raw_ty(e, known, shadowed_builtins, depth + 1);
            Some(bit_ty(
                *op,
                ty_of(lhs).as_ref(),
                lhs,
                ty_of(rhs).as_ref(),
                rhs,
            ))
        }
        Expr::Call { callee, args, .. } if !shadowed_builtins.contains(callee) => {
            let b = parse_int_builtin(callee)?;
            if args.len() != b.arity() {
                return None;
            }
            let arg_tys: Vec<Option<IrTy>> = args
                .iter()
                .map(|a| const_c11_raw_ty(a, known, shadowed_builtins, depth + 1))
                .collect();
            int_builtin_ret_ty(&b, &arg_tys, args)
        }
        Expr::If {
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
            unify_inferred_ir_tys(
                const_c11_raw_ty(te, known, shadowed_builtins, depth + 1),
                const_c11_raw_ty(ee, known, shadowed_builtins, depth + 1),
            )
        }
        _ => None,
    }
}

fn eval_const_typed(
    expr: &Expr,
    known: &BTreeMap<String, (i128, IrTy)>,
    traps: &BTreeSet<String>,
    shadowed_builtins: &BTreeSet<String>,
    expected_ty: Option<&IrTy>,
    depth: usize,
) -> ConstEval {
    if depth >= 32 {
        return ConstEval::Unknown;
    }
    match expr {
        Expr::Int(v, _) => ConstEval::Val(i128::from(*v), IrTy::U64),
        Expr::Bool(b, _) => ConstEval::Val(i128::from(*b), IrTy::Bool),
        Expr::Ident(n, _) => {
            if let Some(vt) = known.get(n).cloned() {
                ConstEval::Val(vt.0, vt.1)
            } else if traps.contains(n) {
                ConstEval::Trap
            } else {
                ConstEval::Unknown
            }
        }
        Expr::Unary {
            op, expr: inner, ..
        } => {
            let (v, ty) =
                match eval_const_typed(inner, known, traps, shadowed_builtins, None, depth + 1) {
                    ConstEval::Val(v, ty) => (v, ty),
                    ConstEval::Trap => return ConstEval::Trap,
                    ConstEval::Unknown => return ConstEval::Unknown,
                };
            match op {
                srx_sn::frontend::UnOp::Neg => {
                    if !is_syntax_int_literal_expr(inner) && is_signed_int_ir_ty(&ty) {
                        let Some((lo, hi)) = crate::domain::int_ty_bounds(&ty) else {
                            return ConstEval::Unknown;
                        };
                        match v.checked_neg() {
                            Some(neg) if neg >= lo && neg <= hi => ConstEval::Val(neg, ty),
                            _ => ConstEval::Trap,
                        }
                    } else {
                        let u = u128::from_le_bytes(v.to_le_bytes()) as u64;
                        ConstEval::Val(i128::from(u.wrapping_neg() as i64), IrTy::I64)
                    }
                }
                srx_sn::frontend::UnOp::Not => ConstEval::Val(i128::from(v == 0), IrTy::Bool),
                srx_sn::frontend::UnOp::BitNot => {
                    let u = u128::from_le_bytes(v.to_le_bytes()) as u64;
                    let w = bit_not_ty(Some(&ty));
                    match coerce_const_i128(i128::from(!u), &w) {
                        Some(c) => ConstEval::Val(c, w),
                        None => ConstEval::Unknown,
                    }
                }
            }
        }
        Expr::Bin { op, lhs, rhs, .. } => {
            eval_const_bin(*op, lhs, rhs, known, traps, shadowed_builtins, depth)
        }
        Expr::Call { callee, args, .. } => {
            if !shadowed_builtins.contains(callee)
                && let Some(b) = parse_int_builtin(callee)
            {
                if args.len() != b.arity() {
                    return ConstEval::Unknown;
                }
                match b {
                    IntBuiltin::AsWrap(t) => {
                        match eval_const_typed(
                            &args[0],
                            known,
                            traps,
                            shadowed_builtins,
                            None,
                            depth + 1,
                        ) {
                            ConstEval::Val(v, _) => match coerce_const_i128(v, &t) {
                                Some(c) => ConstEval::Val(c, t),
                                None => ConstEval::Unknown,
                            },
                            ConstEval::Trap => ConstEval::Trap,
                            ConstEval::Unknown => ConstEval::Unknown,
                        }
                    }
                    IntBuiltin::Wrap(op) => {
                        let le = eval_const_typed(
                            &args[0],
                            known,
                            traps,
                            shadowed_builtins,
                            None,
                            depth + 1,
                        );
                        let re = eval_const_typed(
                            &args[1],
                            known,
                            traps,
                            shadowed_builtins,
                            None,
                            depth + 1,
                        );
                        let (lv, lt, rv, rt) = match (le, re) {
                            (ConstEval::Trap, _) | (_, ConstEval::Trap) => return ConstEval::Trap,
                            (ConstEval::Val(lv, lt), ConstEval::Val(rv, rt)) => (lv, lt, rv, rt),
                            _ => return ConstEval::Unknown,
                        };
                        let w = arith_int_ty(
                            &lt,
                            is_int_literal_expr(&args[0]),
                            &rt,
                            is_int_literal_expr(&args[1]),
                        );
                        let raw = match op {
                            BinOp::Add => lv.wrapping_add(rv),
                            BinOp::Sub => lv.wrapping_sub(rv),
                            BinOp::Mul => lv.wrapping_mul(rv),
                            _ => return ConstEval::Unknown,
                        };
                        match coerce_const_i128(raw, &w) {
                            Some(c) => ConstEval::Val(c, w),
                            None => ConstEval::Unknown,
                        }
                    }
                    IntBuiltin::Try(_) | IntBuiltin::AsFloat(_) => {
                        if args.iter().any(|a| {
                            matches!(
                                eval_const_typed(
                                    a,
                                    known,
                                    traps,
                                    shadowed_builtins,
                                    None,
                                    depth + 1
                                ),
                                ConstEval::Trap
                            )
                        }) {
                            ConstEval::Trap
                        } else {
                            ConstEval::Unknown
                        }
                    }
                }
            } else if args.iter().any(|a| {
                matches!(
                    eval_const_typed(a, known, traps, shadowed_builtins, None, depth + 1),
                    ConstEval::Trap
                )
            }) {
                ConstEval::Trap
            } else {
                ConstEval::Unknown
            }
        }
        Expr::Index { target, index, .. } => {
            let te = eval_const_typed(target, known, traps, shadowed_builtins, None, depth + 1);
            let ie = eval_const_typed(index, known, traps, shadowed_builtins, None, depth + 1);
            if matches!(te, ConstEval::Trap) || matches!(ie, ConstEval::Trap) {
                return ConstEval::Trap;
            }
            let arr_len = match target.as_ref() {
                Expr::ArrayLit(elems, _) => Some(elems.len()),
                Expr::ArrayRepeat { len, .. } => Some(*len),
                _ => None,
            };
            if let (Some(len), ConstEval::Val(idx, _)) = (arr_len, ie)
                && (idx < 0 || usize::try_from(idx).ok().is_none_or(|u| u >= len))
            {
                return ConstEval::Trap;
            }
            ConstEval::Unknown
        }
        Expr::ArrayLit(elems, _) => {
            if elems.iter().any(|e| {
                matches!(
                    eval_const_typed(e, known, traps, shadowed_builtins, None, depth + 1),
                    ConstEval::Trap
                )
            }) {
                ConstEval::Trap
            } else {
                ConstEval::Unknown
            }
        }
        Expr::ArrayRepeat { value, .. } => {
            if matches!(
                eval_const_typed(value, known, traps, shadowed_builtins, None, depth + 1),
                ConstEval::Trap
            ) {
                ConstEval::Trap
            } else {
                ConstEval::Unknown
            }
        }
        Expr::StructLit { fields, .. } => {
            if fields.iter().any(|(_, e)| {
                matches!(
                    eval_const_typed(e, known, traps, shadowed_builtins, None, depth + 1),
                    ConstEval::Trap
                )
            }) {
                ConstEval::Trap
            } else {
                ConstEval::Unknown
            }
        }
        Expr::If {
            cond,
            then_body,
            else_body,
            ..
        } => {
            if else_body.is_empty() {
                return ConstEval::Unknown;
            }
            let [Stmt::Expr(te)] = then_body.as_slice() else {
                return ConstEval::Unknown;
            };
            let [Stmt::Expr(ee)] = else_body.as_slice() else {
                return ConstEval::Unknown;
            };
            let (cv, _) =
                match eval_const_typed(cond, known, traps, shadowed_builtins, None, depth + 1) {
                    ConstEval::Val(v, t) => (v, t),
                    ConstEval::Trap => return ConstEval::Trap,
                    ConstEval::Unknown => return ConstEval::Unknown,
                };
            if let Some(exp) = expected_ty.filter(|t| !matches!(t, IrTy::Unit)) {
                let chosen = if cv != 0 { te } else { ee };
                match eval_const_typed(
                    chosen,
                    known,
                    traps,
                    shadowed_builtins,
                    Some(exp),
                    depth + 1,
                ) {
                    ConstEval::Val(bv, _) => match coerce_const_i128(bv, exp) {
                        Some(coerced) => ConstEval::Val(coerced, exp.clone()),
                        None => ConstEval::Unknown,
                    },
                    ConstEval::Trap => ConstEval::Trap,
                    ConstEval::Unknown => ConstEval::Unknown,
                }
            } else {
                let Some(tt) = const_c11_raw_ty(te, known, shadowed_builtins, depth + 1) else {
                    return ConstEval::Unknown;
                };
                let Some(et) = const_c11_raw_ty(ee, known, shadowed_builtins, depth + 1) else {
                    return ConstEval::Unknown;
                };
                let Some(unified) = unify_inferred_ir_tys(Some(tt), Some(et)) else {
                    return ConstEval::Unknown;
                };
                let chosen = if cv != 0 { te } else { ee };
                match eval_const_typed(
                    chosen,
                    known,
                    traps,
                    shadowed_builtins,
                    Some(&unified),
                    depth + 1,
                ) {
                    ConstEval::Val(raw, _) => match coerce_const_i128(raw, &unified) {
                        Some(coerced) => ConstEval::Val(coerced, unified),
                        None => ConstEval::Unknown,
                    },
                    ConstEval::Trap => ConstEval::Trap,
                    ConstEval::Unknown => ConstEval::Unknown,
                }
            }
        }
        _ => ConstEval::Unknown,
    }
}

fn const_expr_is_trivially_trap_free(
    expr: &Expr,
    safe: &BTreeSet<String>,
    all_const_names: &BTreeSet<String>,
    shadowed_ctors: &BTreeSet<String>,
    enum_ctors: &BTreeSet<String>,
    depth: usize,
) -> bool {
    if depth >= 32 {
        return false;
    }
    match expr {
        Expr::Int(..) | Expr::Bool(..) | Expr::Str(..) => true,
        Expr::Ident(n, _) => safe.contains(n) || !all_const_names.contains(n),
        Expr::Unary {
            op: srx_sn::frontend::UnOp::Not | srx_sn::frontend::UnOp::BitNot,
            expr: inner,
            ..
        } => const_expr_is_trivially_trap_free(
            inner,
            safe,
            all_const_names,
            shadowed_ctors,
            enum_ctors,
            depth + 1,
        ),
        Expr::ArrayLit(elems, _) => elems.iter().all(|e| {
            const_expr_is_trivially_trap_free(
                e,
                safe,
                all_const_names,
                shadowed_ctors,
                enum_ctors,
                depth + 1,
            )
        }),
        Expr::ArrayRepeat { value, .. } => const_expr_is_trivially_trap_free(
            value,
            safe,
            all_const_names,
            shadowed_ctors,
            enum_ctors,
            depth + 1,
        ),
        Expr::StructLit { fields, .. } => fields.iter().all(|(_, e)| {
            const_expr_is_trivially_trap_free(
                e,
                safe,
                all_const_names,
                shadowed_ctors,
                enum_ctors,
                depth + 1,
            )
        }),
        Expr::Call { callee, args, .. } => {
            !shadowed_ctors.contains(callee)
                && (matches!(callee.as_str(), "Some" | "Ok" | "Err") || enum_ctors.contains(callee))
                && args.iter().all(|a| {
                    const_expr_is_trivially_trap_free(
                        a,
                        safe,
                        all_const_names,
                        shadowed_ctors,
                        enum_ctors,
                        depth + 1,
                    )
                })
        }
        _ => false,
    }
}

fn coerce_const_i128(val: i128, ty: &IrTy) -> Option<i128> {
    let u = u128::from_le_bytes(val.to_le_bytes());
    match ty {
        IrTy::Bool => Some(i128::from(val != 0)),
        IrTy::U8 => Some(i128::from((u & 0xff) as u8)),
        IrTy::U16 => Some(i128::from((u & 0xffff) as u16)),
        IrTy::U32 => Some(i128::from((u & 0xffff_ffff) as u32)),
        IrTy::U64 => Some(i128::from((u & 0xffff_ffff_ffff_ffff) as u64)),
        IrTy::I8 => Some(i128::from((u & 0xff) as u8 as i8)),
        IrTy::I16 => Some(i128::from((u & 0xffff) as u16 as i16)),
        IrTy::I32 => Some(i128::from((u & 0xffff_ffff) as u32 as i32)),
        IrTy::I64 => Some(i128::from((u & 0xffff_ffff_ffff_ffff) as u64 as i64)),
        _ => None,
    }
}

/// Evaluates module-level integer and boolean constants and classifies unevaluated
/// initializers into definite traps and potentially trapping constants.
pub(crate) fn eval_module_consts_info(module: &ModuleIr) -> ModuleConstInfo {
    let mut shadowed_builtins = BTreeSet::new();
    let mut shadowed_ctors = BTreeSet::new();
    for f in &module.functions {
        shadowed_ctors.insert(f.name.clone());
        if parse_int_builtin(&f.name).is_some() {
            shadowed_builtins.insert(f.name.clone());
        }
    }
    for ex in &module.externs {
        shadowed_ctors.insert(ex.name.clone());
        if parse_int_builtin(&ex.name).is_some() {
            shadowed_builtins.insert(ex.name.clone());
        }
    }
    let mut enum_ctors = BTreeSet::new();
    for en in &module.enums {
        for v in &en.variants {
            enum_ctors.insert(v.name.clone());
            enum_ctors.insert(format!("{}::{}", en.name, v.name));
        }
    }
    let all_const_names: BTreeSet<String> = module.consts.iter().map(|c| c.name.clone()).collect();
    let mut known: BTreeMap<String, (i128, IrTy)> = BTreeMap::new();
    let mut definite_traps: BTreeSet<String> = BTreeSet::new();
    let max_passes = module.consts.len().min(8);
    for _ in 0..max_passes {
        let mut progressed = false;
        for c in &module.consts {
            if known.contains_key(&c.name) || definite_traps.contains(&c.name) {
                continue;
            }
            match eval_const_typed(
                &c.value,
                &known,
                &definite_traps,
                &shadowed_builtins,
                Some(&c.ty),
                0,
            ) {
                ConstEval::Val(raw, _) => {
                    if let Some(coerced) = coerce_const_i128(raw, &c.ty) {
                        known.insert(c.name.clone(), (coerced, c.ty.clone()));
                        progressed = true;
                    }
                }
                ConstEval::Trap => {
                    definite_traps.insert(c.name.clone());
                    progressed = true;
                }
                ConstEval::Unknown => {}
            }
        }
        if !progressed {
            break;
        }
    }
    let mut safe: BTreeSet<String> = known.keys().cloned().collect();
    for _ in 0..max_passes {
        let mut progressed = false;
        for c in &module.consts {
            if safe.contains(&c.name) || definite_traps.contains(&c.name) {
                continue;
            }
            if const_expr_is_trivially_trap_free(
                &c.value,
                &safe,
                &all_const_names,
                &shadowed_ctors,
                &enum_ctors,
                0,
            ) {
                safe.insert(c.name.clone());
                progressed = true;
            }
        }
        if !progressed {
            break;
        }
    }
    let may_trap: BTreeSet<String> = module
        .consts
        .iter()
        .filter(|c| !safe.contains(&c.name))
        .map(|c| c.name.clone())
        .collect();
    ModuleConstInfo {
        values: known.into_iter().map(|(k, (v, _))| (k, v)).collect(),
        definite_traps,
        may_trap,
    }
}

/// Evaluates module-level integer and boolean constants with C11-matching
/// 64-bit arithmetic, conditional expressions, forward references, and
/// declared-type coercion.
pub(crate) fn eval_module_consts(module: &ModuleIr) -> BTreeMap<String, i128> {
    eval_module_consts_info(module).values
}

pub(crate) fn shift_bit_width(ty: &IrTy) -> i128 {
    match unwrap_ref_ty(ty) {
        IrTy::U8 | IrTy::I8 => 8,
        IrTy::U16 | IrTy::I16 => 16,
        IrTy::U32 | IrTy::I32 => 32,
        _ => 64,
    }
}

pub(crate) fn borrow_mut_root(target: &Expr) -> Option<String> {
    if let Some(p) = expr_to_path(target) {
        return Some(p);
    }
    let mut cur = target;
    loop {
        match cur {
            Expr::Ident(n, _) => return Some(n.clone()),
            Expr::Field { target: inner, .. }
            | Expr::Index { target: inner, .. }
            | Expr::Borrow { target: inner, .. } => cur = inner.as_ref(),
            _ => return None,
        }
    }
}

/// Tracks `&mut T` parameters and local `&mut` borrow aliases within a function.
#[derive(Clone, Debug, Default)]
pub(crate) struct MutRefEnv {
    pub(crate) params: BTreeSet<String>,
    pub(crate) aliases: BTreeMap<String, BTreeSet<String>>,
}

impl MutRefEnv {
    pub(crate) fn from_fn(func: &FnIr) -> Self {
        let mut env = Self {
            params: func
                .params
                .iter()
                .filter(|(_, ty, _)| matches!(ty, IrTy::Ref { is_mut: true, .. }))
                .map(|(name, _, _)| name.clone())
                .collect(),
            aliases: BTreeMap::new(),
        };
        let mut ref_names: BTreeSet<String> = func
            .params
            .iter()
            .filter(|(_, ty, _)| matches!(ty, IrTy::Ref { .. }))
            .map(|(name, _, _)| name.clone())
            .collect();
        let mut mut_edges: BTreeSet<(String, String)> = BTreeSet::new();
        let mut imm_edges: BTreeSet<(String, String)> = BTreeSet::new();
        for _ in 0..16 {
            let mut changed = false;
            collect_mut_lets_stmts(
                &func.body,
                &mut env,
                &mut ref_names,
                &mut mut_edges,
                &mut imm_edges,
                &mut changed,
            );
            for ct in &func.contracts {
                collect_mut_lets_expr(
                    &ct.expr,
                    &mut env,
                    &mut ref_names,
                    &mut mut_edges,
                    &mut imm_edges,
                    &mut changed,
                );
                if let Some(fb) = &ct.fallback {
                    collect_mut_lets_expr(
                        fb,
                        &mut env,
                        &mut ref_names,
                        &mut mut_edges,
                        &mut imm_edges,
                        &mut changed,
                    );
                }
            }
            if !changed {
                break;
            }
        }
        // 1. Seed both directions of every `&mut` alias edge.
        for (local, target) in &mut_edges {
            if local != target {
                env.aliases
                    .entry(local.clone())
                    .or_default()
                    .insert(target.clone());
            }
            let base = target.split('.').next().unwrap_or(target.as_str());
            if base != local {
                env.aliases
                    .entry(local.clone())
                    .or_default()
                    .insert(base.to_owned());
                env.aliases
                    .entry(base.to_owned())
                    .or_default()
                    .insert(local.clone());
            }
        }
        // 2. Transitive closure over `&mut` alias edges (forward, reverse, sibling).
        for _ in 0..16 {
            let mut changed = false;
            let snapshot: Vec<(String, BTreeSet<String>)> = env
                .aliases
                .iter()
                .map(|(k, ts)| (k.clone(), ts.clone()))
                .collect();
            for (x, ys) in snapshot {
                let mut to_add = Vec::new();
                for y in &ys {
                    if let Some(zs) = env.aliases.get(y) {
                        for z in zs {
                            if z != &x && !ys.contains(z) {
                                to_add.push(z.clone());
                            }
                        }
                    }
                }
                if !to_add.is_empty() {
                    let entry = env.aliases.entry(x).or_default();
                    for z in to_add {
                        if entry.insert(z) {
                            changed = true;
                        }
                    }
                }
            }
            if !changed {
                break;
            }
        }
        // 3. Propagate directed invalidation for immutable `&T` borrows and chains.
        for _ in 0..16 {
            let mut changed = false;
            for (src, dst) in &imm_edges {
                if src != dst
                    && env
                        .aliases
                        .entry(src.clone())
                        .or_default()
                        .insert(dst.clone())
                {
                    changed = true;
                }
                let snapshot: Vec<(String, BTreeSet<String>)> = env
                    .aliases
                    .iter()
                    .map(|(k, ts)| (k.clone(), ts.clone()))
                    .collect();
                for (k, targets) in snapshot {
                    if k != *dst
                        && targets.iter().any(|t| {
                            t == src
                                || t.strip_prefix(src.as_str())
                                    .is_some_and(|rest| rest.starts_with('.'))
                        })
                        && env.aliases.entry(k).or_default().insert(dst.clone())
                    {
                        changed = true;
                    }
                }
            }
            if !changed {
                break;
            }
        }
        for (k, ts) in &mut env.aliases {
            ts.remove(k);
        }
        env
    }
}

fn collect_any_borrow_roots(expr: &Expr, ref_names: &BTreeSet<String>, out: &mut BTreeSet<String>) {
    match expr {
        Expr::Borrow { target, .. } => {
            if let Some(p) = borrow_mut_root(target) {
                out.insert(p);
            }
        }
        Expr::Ident(name, _) if ref_names.contains(name) => {
            out.insert(name.clone());
        }
        Expr::If {
            then_body,
            else_body,
            ..
        } => {
            if let Some(Stmt::Expr(tail)) = then_body.last() {
                collect_any_borrow_roots(tail, ref_names, out);
            }
            if let Some(Stmt::Expr(tail)) = else_body.last() {
                collect_any_borrow_roots(tail, ref_names, out);
            }
        }
        Expr::Match { arms, .. } => {
            for arm in arms {
                collect_any_borrow_roots(&arm.expr, ref_names, out);
            }
        }
        Expr::Try(inner, _) => collect_any_borrow_roots(inner, ref_names, out),
        _ => {}
    }
}

#[allow(clippy::too_many_arguments)]
fn record_ref_binding(
    name: &str,
    value: &Expr,
    env: &mut MutRefEnv,
    ref_names: &mut BTreeSet<String>,
    mut_edges: &mut BTreeSet<(String, String)>,
    imm_edges: &mut BTreeSet<(String, String)>,
    changed: &mut bool,
) {
    let mut mut_roots = BTreeSet::new();
    collect_call_arg_mut_roots(value, env, &mut mut_roots);
    mut_roots.remove(name);
    if !mut_roots.is_empty() {
        if env.params.insert(name.to_owned()) {
            *changed = true;
        }
        if ref_names.insert(name.to_owned()) {
            *changed = true;
        }
        let entry = env.aliases.entry(name.to_owned()).or_default();
        for r in &mut_roots {
            if entry.insert(r.clone()) {
                *changed = true;
            }
            if mut_edges.insert((name.to_owned(), r.clone())) {
                *changed = true;
            }
        }
    }
    let mut all_roots = BTreeSet::new();
    collect_any_borrow_roots(value, ref_names, &mut all_roots);
    all_roots.remove(name);
    for r in all_roots {
        if mut_roots.contains(&r) {
            continue;
        }
        if ref_names.insert(name.to_owned()) {
            *changed = true;
        }
        let base = r.split('.').next().unwrap_or(r.as_str()).to_owned();
        if base != name && imm_edges.insert((base, name.to_owned())) {
            *changed = true;
        }
    }
}

fn collect_mut_lets_stmts(
    stmts: &[Stmt],
    env: &mut MutRefEnv,
    ref_names: &mut BTreeSet<String>,
    mut_edges: &mut BTreeSet<(String, String)>,
    imm_edges: &mut BTreeSet<(String, String)>,
    changed: &mut bool,
) {
    for stmt in stmts {
        match stmt {
            Stmt::Let { name, value, .. } => {
                collect_mut_lets_expr(value, env, ref_names, mut_edges, imm_edges, changed);
                record_ref_binding(name, value, env, ref_names, mut_edges, imm_edges, changed);
            }
            Stmt::Assign {
                name,
                fields,
                value,
                ..
            } => {
                collect_mut_lets_expr(value, env, ref_names, mut_edges, imm_edges, changed);
                if fields.is_empty() {
                    record_ref_binding(name, value, env, ref_names, mut_edges, imm_edges, changed);
                }
            }
            Stmt::IndexAssign { index, value, .. } => {
                collect_mut_lets_expr(index, env, ref_names, mut_edges, imm_edges, changed);
                collect_mut_lets_expr(value, env, ref_names, mut_edges, imm_edges, changed);
            }
            Stmt::Return { value, .. } => {
                if let Some(v) = value {
                    collect_mut_lets_expr(v, env, ref_names, mut_edges, imm_edges, changed);
                }
            }
            Stmt::ForRange {
                start, end, body, ..
            } => {
                collect_mut_lets_expr(start, env, ref_names, mut_edges, imm_edges, changed);
                collect_mut_lets_expr(end, env, ref_names, mut_edges, imm_edges, changed);
                collect_mut_lets_stmts(body, env, ref_names, mut_edges, imm_edges, changed);
            }
            Stmt::While { cond, body, .. } => {
                collect_mut_lets_expr(cond, env, ref_names, mut_edges, imm_edges, changed);
                collect_mut_lets_stmts(body, env, ref_names, mut_edges, imm_edges, changed);
            }
            Stmt::Expr(e) => {
                collect_mut_lets_expr(e, env, ref_names, mut_edges, imm_edges, changed);
            }
            Stmt::Break(_) | Stmt::Continue(_) => {}
        }
    }
}

fn collect_mut_lets_expr(
    expr: &Expr,
    env: &mut MutRefEnv,
    ref_names: &mut BTreeSet<String>,
    mut_edges: &mut BTreeSet<(String, String)>,
    imm_edges: &mut BTreeSet<(String, String)>,
    changed: &mut bool,
) {
    match expr {
        Expr::Bin { lhs, rhs, .. } => {
            collect_mut_lets_expr(lhs, env, ref_names, mut_edges, imm_edges, changed);
            collect_mut_lets_expr(rhs, env, ref_names, mut_edges, imm_edges, changed);
        }
        Expr::Unary { expr: inner, .. }
        | Expr::Field { target: inner, .. }
        | Expr::Borrow { target: inner, .. }
        | Expr::Try(inner, _)
        | Expr::ArrayRepeat { value: inner, .. } => {
            collect_mut_lets_expr(inner, env, ref_names, mut_edges, imm_edges, changed);
        }
        Expr::Index { target, index, .. } => {
            collect_mut_lets_expr(target, env, ref_names, mut_edges, imm_edges, changed);
            collect_mut_lets_expr(index, env, ref_names, mut_edges, imm_edges, changed);
        }
        Expr::Call { args, .. } => {
            for a in args {
                collect_mut_lets_expr(a, env, ref_names, mut_edges, imm_edges, changed);
            }
        }
        Expr::MethodCall { receiver, args, .. } => {
            collect_mut_lets_expr(receiver, env, ref_names, mut_edges, imm_edges, changed);
            for a in args {
                collect_mut_lets_expr(a, env, ref_names, mut_edges, imm_edges, changed);
            }
        }
        Expr::ArrayLit(items, _) => {
            for it in items {
                collect_mut_lets_expr(it, env, ref_names, mut_edges, imm_edges, changed);
            }
        }
        Expr::StructLit { fields, .. } => {
            for (_, fe) in fields {
                collect_mut_lets_expr(fe, env, ref_names, mut_edges, imm_edges, changed);
            }
        }
        Expr::Match {
            scrutinee, arms, ..
        } => {
            collect_mut_lets_expr(scrutinee, env, ref_names, mut_edges, imm_edges, changed);
            for arm in arms {
                collect_mut_lets_expr(&arm.expr, env, ref_names, mut_edges, imm_edges, changed);
            }
        }
        Expr::If {
            cond,
            then_body,
            else_body,
            ..
        } => {
            collect_mut_lets_expr(cond, env, ref_names, mut_edges, imm_edges, changed);
            collect_mut_lets_stmts(then_body, env, ref_names, mut_edges, imm_edges, changed);
            collect_mut_lets_stmts(else_body, env, ref_names, mut_edges, imm_edges, changed);
        }
        Expr::Loop { body, .. } => {
            collect_mut_lets_stmts(body, env, ref_names, mut_edges, imm_edges, changed);
        }
        _ => {}
    }
}

pub(crate) fn expand_mut_target(
    root: &str,
    aliases: &BTreeMap<String, BTreeSet<String>>,
    out: &mut BTreeSet<String>,
) {
    out.insert(root.to_owned());
    if let Some(base) = root.split('.').next()
        && let Some(targets) = aliases.get(base)
    {
        for t in targets {
            out.insert(t.clone());
        }
    }
}

/// Collects every root path that a call can write through `arg`: `&mut x` borrows,
/// forwarded `&mut T` parameters, local `&mut` aliases, and conditional `if`/`match`
/// expressions yielding any of those.
pub(crate) fn collect_call_arg_mut_roots(
    arg: &Expr,
    mut_env: &MutRefEnv,
    out: &mut BTreeSet<String>,
) {
    match arg {
        Expr::Borrow {
            is_mut: true,
            target,
            ..
        } => {
            if let Some(p) = borrow_mut_root(target) {
                expand_mut_target(&p, &mut_env.aliases, out);
            }
        }
        Expr::Ident(name, _) if mut_env.params.contains(name) => {
            expand_mut_target(name, &mut_env.aliases, out);
        }
        Expr::If {
            then_body,
            else_body,
            ..
        } => {
            if let Some(Stmt::Expr(tail)) = then_body.last() {
                collect_call_arg_mut_roots(tail, mut_env, out);
            }
            if let Some(Stmt::Expr(tail)) = else_body.last() {
                collect_call_arg_mut_roots(tail, mut_env, out);
            }
        }
        Expr::Match { arms, .. } => {
            for arm in arms {
                collect_call_arg_mut_roots(&arm.expr, mut_env, out);
            }
        }
        Expr::Try(inner, _) => collect_call_arg_mut_roots(inner, mut_env, out),
        _ => {}
    }
}

fn collect_call_arg_muts(args: &[Expr], mut_env: &MutRefEnv) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for a in args {
        collect_expr_mutated(a, mut_env, &mut out);
        collect_call_arg_mut_roots(a, mut_env, &mut out);
    }
    out
}

pub(crate) fn collect_expr_mutated(expr: &Expr, mut_env: &MutRefEnv, out: &mut BTreeSet<String>) {
    match expr {
        Expr::Borrow { is_mut, target, .. } => {
            if *is_mut && let Some(p) = borrow_mut_root(target) {
                expand_mut_target(&p, &mut_env.aliases, out);
            }
            collect_expr_mutated(target, mut_env, out);
        }
        Expr::Bin { lhs, rhs, .. } => {
            collect_expr_mutated(lhs, mut_env, out);
            collect_expr_mutated(rhs, mut_env, out);
        }
        Expr::Unary { expr: inner, .. }
        | Expr::Field { target: inner, .. }
        | Expr::Try(inner, _)
        | Expr::ArrayRepeat { value: inner, .. } => collect_expr_mutated(inner, mut_env, out),
        Expr::Index { target, index, .. } => {
            collect_expr_mutated(target, mut_env, out);
            collect_expr_mutated(index, mut_env, out);
        }
        Expr::Call { args, .. } => {
            for a in args {
                collect_call_arg_mut_roots(a, mut_env, out);
                collect_expr_mutated(a, mut_env, out);
            }
        }
        Expr::MethodCall { receiver, args, .. } => {
            for a in std::iter::once(receiver.as_ref()).chain(args) {
                collect_call_arg_mut_roots(a, mut_env, out);
                collect_expr_mutated(a, mut_env, out);
            }
        }
        Expr::ArrayLit(items, _) => {
            for it in items {
                collect_expr_mutated(it, mut_env, out);
            }
        }
        Expr::StructLit { fields, .. } => {
            for (_, fe) in fields {
                collect_expr_mutated(fe, mut_env, out);
            }
        }
        Expr::Match {
            scrutinee, arms, ..
        } => {
            collect_expr_mutated(scrutinee, mut_env, out);
            for arm in arms {
                collect_expr_mutated(&arm.expr, mut_env, out);
            }
        }
        Expr::If {
            cond,
            then_body,
            else_body,
            ..
        } => {
            collect_expr_mutated(cond, mut_env, out);
            collect_mutated(then_body, mut_env, out);
            collect_mutated(else_body, mut_env, out);
        }
        Expr::Loop { body, .. } => collect_mutated(body, mut_env, out),
        _ => {}
    }
}

pub(crate) fn stmts_contain_break(stmts: &[Stmt]) -> bool {
    stmts.iter().any(|stmt| match stmt {
        Stmt::Break(_) => true,
        Stmt::Continue(_) | Stmt::While { .. } => false,
        Stmt::ForRange { start, end, .. } => expr_contains_break(start) || expr_contains_break(end),
        Stmt::Let { value, .. } | Stmt::Assign { value, .. } => expr_contains_break(value),
        Stmt::IndexAssign { index, value, .. } => {
            expr_contains_break(index) || expr_contains_break(value)
        }
        Stmt::Return { value, .. } => value.as_ref().is_some_and(expr_contains_break),
        Stmt::Expr(e) => expr_contains_break(e),
    })
}

pub(crate) fn expr_contains_break(expr: &Expr) -> bool {
    match expr {
        Expr::Loop { .. } => false,
        Expr::Ident(n, _) if n == "break" => true,
        Expr::If {
            cond,
            then_body,
            else_body,
            ..
        } => {
            expr_contains_break(cond)
                || stmts_contain_break(then_body)
                || stmts_contain_break(else_body)
        }
        Expr::Match {
            scrutinee, arms, ..
        } => expr_contains_break(scrutinee) || arms.iter().any(|a| expr_contains_break(&a.expr)),
        Expr::Bin { lhs, rhs, .. } => expr_contains_break(lhs) || expr_contains_break(rhs),
        Expr::Unary { expr: inner, .. }
        | Expr::Field { target: inner, .. }
        | Expr::Borrow { target: inner, .. }
        | Expr::Try(inner, _)
        | Expr::ArrayRepeat { value: inner, .. } => expr_contains_break(inner),
        Expr::Index { target, index, .. } => {
            expr_contains_break(target) || expr_contains_break(index)
        }
        Expr::Call { args, .. } => args.iter().any(expr_contains_break),
        Expr::MethodCall { receiver, args, .. } => {
            expr_contains_break(receiver) || args.iter().any(expr_contains_break)
        }
        Expr::ArrayLit(items, _) => items.iter().any(expr_contains_break),
        Expr::StructLit { fields, .. } => fields.iter().any(|(_, e)| expr_contains_break(e)),
        _ => false,
    }
}

pub(crate) fn collect_mutated(stmts: &[Stmt], mut_env: &MutRefEnv, out: &mut BTreeSet<String>) {
    for stmt in stmts {
        match stmt {
            Stmt::Let { value, .. } => collect_expr_mutated(value, mut_env, out),
            Stmt::Assign {
                name,
                fields,
                value,
                ..
            } => {
                if fields.is_empty() {
                    out.insert(name.clone());
                } else {
                    out.insert(format!("{name}.{}", fields.join(".")));
                }
                expand_mut_target(name, &mut_env.aliases, out);
                collect_expr_mutated(value, mut_env, out);
            }
            Stmt::IndexAssign {
                name,
                fields,
                index,
                value,
                ..
            } => {
                if fields.is_empty() {
                    out.insert(name.clone());
                } else {
                    out.insert(format!("{name}.{}", fields.join(".")));
                }
                expand_mut_target(name, &mut_env.aliases, out);
                collect_expr_mutated(index, mut_env, out);
                collect_expr_mutated(value, mut_env, out);
            }
            Stmt::Return { value, .. } => {
                if let Some(v) = value {
                    collect_expr_mutated(v, mut_env, out);
                }
            }
            Stmt::ForRange {
                start, end, body, ..
            } => {
                collect_expr_mutated(start, mut_env, out);
                collect_expr_mutated(end, mut_env, out);
                collect_mutated(body, mut_env, out);
            }
            Stmt::While { cond, body, .. } => {
                collect_expr_mutated(cond, mut_env, out);
                collect_mutated(body, mut_env, out);
            }
            Stmt::Expr(expr) => collect_expr_mutated(expr, mut_env, out),
            Stmt::Break(_) | Stmt::Continue(_) => {}
        }
    }
}

fn is_signed_ir_ty(ty: &IrTy) -> bool {
    matches!(
        unwrap_ref_ty(ty),
        IrTy::I8 | IrTy::I16 | IrTy::I32 | IrTy::I64
    )
}

fn unify_inferred_ir_tys(a: Option<IrTy>, b: Option<IrTy>) -> Option<IrTy> {
    let (Some(ta), Some(tb)) = (a, b) else {
        return None;
    };
    if matches!(ta, IrTy::Unit) {
        return Some(tb);
    }
    if matches!(tb, IrTy::Unit) {
        return Some(ta);
    }
    if (is_signed_ir_ty(&ta) || is_signed_ir_ty(&tb)) && is_int_ir_ty(&ta) && is_int_ir_ty(&tb) {
        return Some(IrTy::I64);
    }
    Some(ta)
}

fn collect_bound_names(stmts: &[Stmt], out: &mut BTreeSet<String>) {
    for stmt in stmts {
        match stmt {
            Stmt::Let { name, value, .. } => {
                out.insert(name.clone());
                collect_expr_bound_names(value, out);
            }
            Stmt::Assign { value, .. } => collect_expr_bound_names(value, out),
            Stmt::IndexAssign { index, value, .. } => {
                collect_expr_bound_names(index, out);
                collect_expr_bound_names(value, out);
            }
            Stmt::Return { value, .. } => {
                if let Some(v) = value {
                    collect_expr_bound_names(v, out);
                }
            }
            Stmt::ForRange {
                var,
                start,
                end,
                body,
                ..
            } => {
                out.insert(var.clone());
                collect_expr_bound_names(start, out);
                collect_expr_bound_names(end, out);
                collect_bound_names(body, out);
            }
            Stmt::While { cond, body, .. } => {
                collect_expr_bound_names(cond, out);
                collect_bound_names(body, out);
            }
            Stmt::Expr(expr) => collect_expr_bound_names(expr, out),
            Stmt::Break(_) | Stmt::Continue(_) => {}
        }
    }
}

fn collect_expr_bound_names(expr: &Expr, out: &mut BTreeSet<String>) {
    match expr {
        Expr::Bin { lhs, rhs, .. } => {
            collect_expr_bound_names(lhs, out);
            collect_expr_bound_names(rhs, out);
        }
        Expr::Unary { expr: inner, .. }
        | Expr::Field { target: inner, .. }
        | Expr::Borrow { target: inner, .. }
        | Expr::Try(inner, _)
        | Expr::ArrayRepeat { value: inner, .. } => collect_expr_bound_names(inner, out),
        Expr::Index { target, index, .. } => {
            collect_expr_bound_names(target, out);
            collect_expr_bound_names(index, out);
        }
        Expr::Call { args, .. } => {
            for a in args {
                collect_expr_bound_names(a, out);
            }
        }
        Expr::MethodCall { receiver, args, .. } => {
            collect_expr_bound_names(receiver, out);
            for a in args {
                collect_expr_bound_names(a, out);
            }
        }
        Expr::ArrayLit(items, _) => {
            for it in items {
                collect_expr_bound_names(it, out);
            }
        }
        Expr::StructLit { fields, .. } => {
            for (_, fe) in fields {
                collect_expr_bound_names(fe, out);
            }
        }
        Expr::Match {
            scrutinee, arms, ..
        } => {
            collect_expr_bound_names(scrutinee, out);
            for arm in arms {
                if let Some(b) = &arm.binding {
                    out.insert(b.clone());
                }
                collect_expr_bound_names(&arm.expr, out);
            }
        }
        Expr::If {
            cond,
            then_body,
            else_body,
            ..
        } => {
            collect_expr_bound_names(cond, out);
            collect_bound_names(then_body, out);
            collect_bound_names(else_body, out);
        }
        Expr::Loop { body, .. } => collect_bound_names(body, out),
        _ => {}
    }
}

/// Models the implicit conversion of a value in `iv` to the scalar type `ty`.
///
/// Backend Tier 1 lowers integer arithmetic with 64-bit wraparound and lowers a
/// narrowing or sign change as a truncating cast. Both reduce the value modulo
/// `2^N` of the destination type. Returns the converted interval and `true` when
/// every value in `iv` already fits `ty`, so the value (and its linear form) is
/// unchanged. Returns `None` when `ty` is not an interval-tracked scalar type.
fn convert_to_ty(iv: Interval, ty: &IrTy) -> Option<(Interval, bool)> {
    wrap_interval_to_ty(iv, ty)
}

fn widen_if_wraps(iv: Interval, scalar_ty: &IrTy) -> Option<Interval> {
    let ty_iv = Interval::from_ir_ty(unwrap_ref_ty(scalar_ty))?;
    if iv.is_empty() || iv.lo < ty_iv.lo || iv.hi > ty_iv.hi {
        Some(ty_iv)
    } else {
        Some(iv)
    }
}

fn ty_preserves_scalar(src_ty: &IrTy, dst_ty: &IrTy) -> bool {
    let src = unwrap_ref_ty(src_ty);
    let dst = unwrap_ref_ty(dst_ty);
    if src == dst {
        return true;
    }
    match (Interval::from_ir_ty(src), Interval::from_ir_ty(dst)) {
        (Some(s), Some(d)) => s.lo >= d.lo && s.hi <= d.hi,
        _ => false,
    }
}

fn subst_expr(
    expr: &Expr,
    pmap: &BTreeMap<String, Option<Expr>>,
    result_expr: Option<&Expr>,
    consts: &BTreeMap<String, i128>,
    shadow_env: &RelEnv,
    var_tys: &BTreeMap<String, IrTy>,
) -> Option<Expr> {
    match expr {
        Expr::Int(_, _) | Expr::Bool(_, _) | Expr::Str(_, _) => Some(expr.clone()),
        Expr::Ident(name, _) => {
            if name == "result" {
                return result_expr.cloned();
            }
            if let Some(opt_rep) = pmap.get(name) {
                opt_rep.clone()
            } else if consts.contains_key(name)
                && !shadow_env.vars.contains_key(name)
                && !shadow_env.ty_bounds.contains_key(name)
                && !var_tys.contains_key(name)
            {
                Some(expr.clone())
            } else {
                None
            }
        }
        Expr::Field { target, name, span } => Some(Expr::Field {
            target: Box::new(subst_expr(
                target,
                pmap,
                result_expr,
                consts,
                shadow_env,
                var_tys,
            )?),
            name: name.clone(),
            span: *span,
        }),
        Expr::Index {
            target,
            index,
            span,
        } => Some(Expr::Index {
            target: Box::new(subst_expr(
                target,
                pmap,
                result_expr,
                consts,
                shadow_env,
                var_tys,
            )?),
            index: Box::new(subst_expr(
                index,
                pmap,
                result_expr,
                consts,
                shadow_env,
                var_tys,
            )?),
            span: *span,
        }),
        Expr::Bin { op, lhs, rhs, span } => Some(Expr::Bin {
            op: *op,
            lhs: Box::new(subst_expr(
                lhs,
                pmap,
                result_expr,
                consts,
                shadow_env,
                var_tys,
            )?),
            rhs: Box::new(subst_expr(
                rhs,
                pmap,
                result_expr,
                consts,
                shadow_env,
                var_tys,
            )?),
            span: *span,
        }),
        Expr::Unary {
            op,
            expr: inner,
            span,
        } => Some(Expr::Unary {
            op: *op,
            expr: Box::new(subst_expr(
                inner,
                pmap,
                result_expr,
                consts,
                shadow_env,
                var_tys,
            )?),
            span: *span,
        }),
        _ => None,
    }
}

fn has_secret_effect(effects: srx_sn::ir::EffectSet) -> bool {
    effects.contains(Effect::PqcKem)
        || effects.contains(Effect::PqcSign)
        || effects.contains(Effect::Entropy)
}

fn ty_contains_secret(module: &ModuleIr, ty: &IrTy, visited: &mut BTreeSet<String>) -> bool {
    match ty {
        IrTy::SecretHandle => true,
        IrTy::Handle(inner)
        | IrTy::Option(inner)
        | IrTy::Array(inner, _)
        | IrTy::Ref { inner, .. } => ty_contains_secret(module, inner, visited),
        IrTy::Result(ok, err) => {
            ty_contains_secret(module, ok, visited) || ty_contains_secret(module, err, visited)
        }
        IrTy::Named(name) => {
            if !visited.insert(name.clone()) {
                return false;
            }
            if let Some(st) = module.structs.iter().find(|s| &s.name == name)
                && st
                    .fields
                    .iter()
                    .any(|f| ty_contains_secret(module, &f.ty, visited))
            {
                return true;
            }
            if let Some(en) = module.enums.iter().find(|e| &e.name == name)
                && en
                    .variants
                    .iter()
                    .filter_map(|v| v.payload.as_ref())
                    .any(|p| ty_contains_secret(module, p, visited))
            {
                return true;
            }
            false
        }
        _ => false,
    }
}

fn expr_contains_secret_ty(module: &ModuleIr, expr: &Expr) -> bool {
    match expr {
        Expr::Ident(n, _) => module
            .consts
            .iter()
            .find(|c| c.name == *n)
            .is_some_and(|c| ty_contains_secret(module, &c.ty, &mut BTreeSet::new())),
        Expr::StructLit { name, fields, .. } => {
            ty_contains_secret(module, &IrTy::Named(name.clone()), &mut BTreeSet::new())
                || fields
                    .iter()
                    .any(|(_, fe)| expr_contains_secret_ty(module, fe))
        }
        Expr::If {
            cond,
            then_body,
            else_body,
            ..
        } => {
            expr_contains_secret_ty(module, cond)
                || stmts_contain_secret_ty(module, then_body)
                || stmts_contain_secret_ty(module, else_body)
        }
        Expr::Loop { body, .. } => stmts_contain_secret_ty(module, body),
        Expr::Match {
            scrutinee, arms, ..
        } => {
            expr_contains_secret_ty(module, scrutinee)
                || arms
                    .iter()
                    .any(|arm| expr_contains_secret_ty(module, &arm.expr))
        }
        Expr::Bin { lhs, rhs, .. } => {
            expr_contains_secret_ty(module, lhs) || expr_contains_secret_ty(module, rhs)
        }
        Expr::Unary { expr: inner, .. }
        | Expr::Field { target: inner, .. }
        | Expr::Borrow { target: inner, .. }
        | Expr::Try(inner, _)
        | Expr::ArrayRepeat { value: inner, .. } => expr_contains_secret_ty(module, inner),
        Expr::Index { target, index, .. } => {
            expr_contains_secret_ty(module, target) || expr_contains_secret_ty(module, index)
        }
        Expr::Call { callee, args, .. } => {
            args.iter().any(|a| expr_contains_secret_ty(module, a))
                || module.enums.iter().any(|en| {
                    en.variants
                        .iter()
                        .any(|v| v.name == *callee || callee.ends_with(&format!("::{}", v.name)))
                        && ty_contains_secret(
                            module,
                            &IrTy::Named(en.name.clone()),
                            &mut BTreeSet::new(),
                        )
                })
        }
        Expr::MethodCall { receiver, args, .. } => {
            expr_contains_secret_ty(module, receiver)
                || args.iter().any(|a| expr_contains_secret_ty(module, a))
        }
        Expr::ArrayLit(items, _) => items.iter().any(|it| expr_contains_secret_ty(module, it)),
        _ => false,
    }
}

fn stmts_contain_secret_ty(module: &ModuleIr, stmts: &[Stmt]) -> bool {
    for stmt in stmts {
        match stmt {
            Stmt::Let { ty, value, .. } => {
                if let Some(t) = ty
                    && ty_contains_secret(module, &IrTy::from_surface(t), &mut BTreeSet::new())
                {
                    return true;
                }
                if expr_contains_secret_ty(module, value) {
                    return true;
                }
            }
            Stmt::While { cond, body, .. } => {
                if expr_contains_secret_ty(module, cond) || stmts_contain_secret_ty(module, body) {
                    return true;
                }
            }
            Stmt::ForRange {
                start, end, body, ..
            } => {
                if expr_contains_secret_ty(module, start)
                    || expr_contains_secret_ty(module, end)
                    || stmts_contain_secret_ty(module, body)
                {
                    return true;
                }
            }
            Stmt::Assign { value, .. } => {
                if expr_contains_secret_ty(module, value) {
                    return true;
                }
            }
            Stmt::IndexAssign { index, value, .. } => {
                if expr_contains_secret_ty(module, index) || expr_contains_secret_ty(module, value)
                {
                    return true;
                }
            }
            Stmt::Return { value: Some(v), .. } => {
                if expr_contains_secret_ty(module, v) {
                    return true;
                }
            }
            Stmt::Expr(e) => {
                if expr_contains_secret_ty(module, e) {
                    return true;
                }
            }
            Stmt::Return { value: None, .. } | Stmt::Break(_) | Stmt::Continue(_) => {}
        }
    }
    false
}

fn collect_stmts_callees(stmts: &[Stmt], out: &mut BTreeSet<String>) {
    for stmt in stmts {
        match stmt {
            Stmt::Let { value, .. } | Stmt::Assign { value, .. } => {
                collect_expr_callees(value, out);
            }
            Stmt::IndexAssign { index, value, .. } => {
                collect_expr_callees(index, out);
                collect_expr_callees(value, out);
            }
            Stmt::Return { value: Some(v), .. } | Stmt::Expr(v) => {
                collect_expr_callees(v, out);
            }
            Stmt::While { cond, body, .. } => {
                collect_expr_callees(cond, out);
                collect_stmts_callees(body, out);
            }
            Stmt::ForRange {
                start, end, body, ..
            } => {
                collect_expr_callees(start, out);
                collect_expr_callees(end, out);
                collect_stmts_callees(body, out);
            }
            Stmt::Return { value: None, .. } | Stmt::Break(_) | Stmt::Continue(_) => {}
        }
    }
}

fn collect_expr_callees(expr: &Expr, out: &mut BTreeSet<String>) {
    match expr {
        Expr::Call { callee, args, .. } => {
            out.insert(callee.clone());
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
        Expr::Bin { lhs, rhs, .. } => {
            collect_expr_callees(lhs, out);
            collect_expr_callees(rhs, out);
        }
        Expr::Unary { expr: inner, .. }
        | Expr::Field { target: inner, .. }
        | Expr::Borrow { target: inner, .. }
        | Expr::Try(inner, _)
        | Expr::ArrayRepeat { value: inner, .. } => collect_expr_callees(inner, out),
        Expr::Index { target, index, .. } => {
            collect_expr_callees(target, out);
            collect_expr_callees(index, out);
        }
        Expr::ArrayLit(items, _) => {
            for it in items {
                collect_expr_callees(it, out);
            }
        }
        Expr::StructLit { fields, .. } => {
            for (_, fe) in fields {
                collect_expr_callees(fe, out);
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
        Expr::If {
            cond,
            then_body,
            else_body,
            ..
        } => {
            collect_expr_callees(cond, out);
            collect_stmts_callees(then_body, out);
            collect_stmts_callees(else_body, out);
        }
        Expr::Loop { body, .. } => collect_stmts_callees(body, out),
        _ => {}
    }
}

fn fn_has_direct_secret(module: &ModuleIr, func: &FnIr) -> bool {
    func.attrs.is_crypto_leaf
        || func.ret_is_secret
        || has_secret_effect(func.declared_effects)
        || has_secret_effect(func.inferred_effects)
        || ty_contains_secret(module, &func.ret_ty, &mut BTreeSet::new())
        || func
            .params
            .iter()
            .any(|(_, ty, is_sec)| *is_sec || ty_contains_secret(module, ty, &mut BTreeSet::new()))
        || func.contracts.iter().any(|c| {
            expr_contains_secret_ty(module, &c.expr)
                || c.fallback
                    .as_ref()
                    .is_some_and(|fb| expr_contains_secret_ty(module, fb))
        })
        || stmts_contain_secret_ty(module, &func.body)
}

fn extern_has_secret(module: &ModuleIr, ext: &srx_sn::ir::ExternIr) -> bool {
    ext.attrs.is_crypto_leaf
        || has_secret_effect(ext.effects)
        || ty_contains_secret(module, &ext.ret_ty, &mut BTreeSet::new())
        || ext
            .params
            .iter()
            .any(|(_, ty)| ty_contains_secret(module, ty, &mut BTreeSet::new()))
}

pub(crate) fn is_opaque_secret_fn(module: &ModuleIr, func: &FnIr) -> bool {
    let mut visited: BTreeSet<&str> = BTreeSet::new();
    let mut stack: Vec<&FnIr> = vec![func];
    while let Some(cur) = stack.pop() {
        if !visited.insert(cur.name.as_str()) {
            continue;
        }
        if fn_has_direct_secret(module, cur) {
            return true;
        }
        let mut ast_callees = BTreeSet::new();
        collect_stmts_callees(&cur.body, &mut ast_callees);
        let mut contract_callees = BTreeSet::new();
        for c in &cur.contracts {
            collect_expr_callees(&c.expr, &mut contract_callees);
            if let Some(fb) = &c.fallback {
                collect_expr_callees(fb, &mut contract_callees);
            }
        }
        for callee in cur
            .body_callees
            .iter()
            .chain(ast_callees.iter())
            .chain(contract_callees.iter())
        {
            if let Some(ext) = module.externs.iter().find(|e| &e.name == callee)
                && extern_has_secret(module, ext)
            {
                return true;
            }
            if let Some(eff) = module.extern_effects.get(callee)
                && has_secret_effect(*eff)
            {
                return true;
            }
            if let Some(cf) = module.functions.iter().find(|f| &f.name == callee)
                && !visited.contains(cf.name.as_str())
            {
                stack.push(cf);
            }
        }
    }
    false
}

/// Returns `true` when `Verify Lane V1` proves plain `requires` unsatisfiable.
pub(crate) fn is_vacuous_requires_v1(module: &ModuleIr, func: &FnIr) -> bool {
    let empty = BTreeMap::new();
    let mut analyzer = Analyzer::new(module, func, &empty);
    let base_env = analyzer.init_base_env();
    analyzer.plain_requires_unreachable(&base_env)
}

fn build_summaries_pass(
    module: &ModuleIr,
    prev: &BTreeMap<String, FnSummary>,
) -> BTreeMap<String, FnSummary> {
    let mut out = BTreeMap::new();
    for func in &module.functions {
        if is_opaque_secret_fn(module, func)
            || !func.declared_effects.is_empty()
            || !func.inferred_effects.is_empty()
        {
            continue;
        }
        let mut analyzer = Analyzer::new(module, func, prev);
        let base_env = analyzer.init_base_env();
        if analyzer.plain_requires_unreachable(&base_env) {
            continue;
        }
        let body_env = analyzer.eval_requires_contracts(base_env);
        let _ = analyzer.eval_stmts_inner(&func.body, body_env, true, true);

        let all_ensures_proved = analyzer
            .obligations
            .iter()
            .filter(|o| o.kind == ObligationKind::Ensures)
            .all(|o| o.status == ObligationStatus::Proved);
        let mut excluded_ensures_names: BTreeSet<String> = func
            .params
            .iter()
            .filter(|(pname, _, _)| analyzer.is_param_rebound_or_mutated(pname))
            .map(|(pname, _, _)| pname.clone())
            .collect();
        for shadowed in &analyzer.shadowed_params {
            if func.ret_ty == IrTy::Unit || shadowed != "result" {
                excluded_ensures_names.insert(shadowed.clone());
            }
        }
        let proved_ensures = if all_ensures_proved {
            func.contracts
                .iter()
                .filter(|c| {
                    c.kind == ContractKind::Ensures
                        && (excluded_ensures_names.is_empty()
                            || !expr_mentions_any_ident(&c.expr, &excluded_ensures_names))
                })
                .map(|c| c.expr.clone())
                .collect()
        } else {
            Vec::new()
        };
        let plain_requires = func
            .contracts
            .iter()
            .filter(|c| c.kind == ContractKind::Requires && c.fallback.is_none())
            .map(|c| c.expr.clone())
            .collect();
        let fallback_requires: Vec<Expr> = func
            .contracts
            .iter()
            .filter(|c| c.kind == ContractKind::Requires && c.fallback.is_some())
            .map(|c| c.expr.clone())
            .collect();
        let has_requires_else = !fallback_requires.is_empty();
        let all_fallbacks_are_err = func
            .contracts
            .iter()
            .filter(|c| c.kind == ContractKind::Requires)
            .filter_map(|c| c.fallback.as_ref())
            .all(|fb| {
                matches!(
                    fb,
                    Expr::Call { callee, .. } if callee == "Err" || callee.ends_with("::Err")
                )
            });
        let param_names = func.params.iter().map(|(n, _, _)| n.clone()).collect();
        let param_tys = func.params.iter().map(|(_, ty, _)| ty.clone()).collect();
        let ok_ret_param_diffs = analyzer
            .ok_ret_param_diffs
            .map(|m| {
                m.into_iter()
                    .map(|((pidx, suf), c)| (pidx, suf, c))
                    .collect()
            })
            .unwrap_or_default();
        out.insert(
            func.name.clone(),
            FnSummary {
                direct_ret: if analyzer.direct_ret_seen {
                    analyzer.direct_ret
                } else {
                    None
                },
                ok_ret: if analyzer.ok_ret_seen {
                    analyzer.ok_ret
                } else {
                    None
                },
                direct_handle_idx: if analyzer.direct_handle_idx_seen {
                    analyzer.direct_handle_idx
                } else {
                    None
                },
                ok_handle_idx: if analyzer.ok_handle_idx_seen {
                    analyzer.ok_handle_idx
                } else {
                    None
                },
                ok_param_handle_idx: analyzer.ok_param_handle_idx.unwrap_or_default(),
                ok_ret_param_diffs,
                result_pred: detect_result_pred(func),
                proved_ensures,
                plain_requires,
                has_requires_else,
                all_fallbacks_are_err,
                fallback_requires,
                param_names,
                param_tys,
            },
        );
    }
    out
}

/// Precomputed module-level function summaries reused across all functions in a module.
#[derive(Clone, Debug, Default)]
pub(crate) struct ModuleSummaries(BTreeMap<String, FnSummary>);

pub(crate) fn build_module_summaries(module: &ModuleIr) -> ModuleSummaries {
    let pass1 = build_summaries_pass(module, &BTreeMap::new());
    ModuleSummaries(build_summaries_pass(module, &pass1))
}

/// What the intervals prove about the trapping sites and the calls of a function.
#[derive(Default)]
pub(crate) struct OverflowWalk {
    /// Arithmetic sites that no visit could overflow.
    pub(crate) proved: BTreeSet<SpanKey>,
    unproved: BTreeSet<SpanKey>,
    /// Calls whose plain `requires` clauses are not proved, with the callee name.
    pub(crate) unmet_calls: BTreeMap<SpanKey, String>,
}

/// Walks `func` for the `--strict-no-trap` overflow pass.
pub(crate) fn walk_overflow(
    module: &ModuleIr,
    func: &FnIr,
    summaries: &ModuleSummaries,
) -> OverflowWalk {
    let mut analyzer = Analyzer::new(module, func, &summaries.0);
    let base_env = analyzer.init_base_env();
    let body_env = analyzer.eval_requires_contracts(base_env);
    let _ = analyzer.eval_stmts_inner(&func.body, body_env, true, true);
    let mut walk = analyzer.overflow;
    walk.proved.retain(|site| !walk.unproved.contains(site));
    walk
}

/// Analyzes one lowered function under `Verify Lane V1` using precomputed module summaries.
pub(crate) fn analyze_function_with_summaries(
    module: &ModuleIr,
    func: &FnIr,
    summaries: &ModuleSummaries,
) -> FnAnalysis {
    if is_opaque_secret_fn(module, func) {
        return FnAnalysis {
            verdict: VerifyVerdict::Unsupported,
            proved: 0,
            refuted: 0,
            unknown: 0,
            vacuous: false,
            cex: String::new(),
            obligations: Vec::new(),
        };
    }

    let mut analyzer = Analyzer::new(module, func, &summaries.0);
    let base_env = analyzer.init_base_env();
    if analyzer.plain_requires_unreachable(&base_env) {
        let (line, col) = func
            .contracts
            .iter()
            .find(|c| c.kind == ContractKind::Requires && c.fallback.is_none())
            .map(|c| (c.span.line, c.span.col))
            .unwrap_or((func.span.line, func.span.col));
        return FnAnalysis {
            verdict: VerifyVerdict::Unknown,
            proved: 0,
            refuted: 0,
            unknown: 1,
            vacuous: true,
            cex: String::new(),
            obligations: vec![ObligationReport {
                kind: ObligationKind::VacuousRequires,
                line,
                col,
                status: ObligationStatus::Unknown,
                detail: "plain requires preconditions are unsatisfiable (vacuous)".to_owned(),
            }],
        };
    }
    let body_env = analyzer.eval_requires_contracts(base_env);
    let _ = analyzer.eval_stmts_inner(&func.body, body_env, true, true);

    let mut cex = String::new();
    let has_unknown = analyzer
        .obligations
        .iter()
        .any(|o| o.status == ObligationStatus::Unknown);
    if has_unknown && let Some(hit) = falsify::try_falsify(module, func, &analyzer.consts) {
        let target_idx = analyzer
            .obligations
            .iter()
            .position(|o| {
                o.status == ObligationStatus::Unknown
                    && (o.kind.as_str(), o.line, o.col) == (hit.kind, hit.line, hit.col)
            })
            .or_else(|| {
                analyzer.obligations.iter().position(|o| {
                    o.status == ObligationStatus::Unknown
                        && (o.kind.as_str(), o.line) == (hit.kind, hit.line)
                })
            })
            .or_else(|| {
                analyzer.obligations.iter().position(|o| {
                    o.status == ObligationStatus::Unknown
                        && (o.line == hit.line || o.kind.as_str() == hit.kind)
                })
            });
        let upgraded = if let Some(idx) = target_idx {
            let obl = &mut analyzer.obligations[idx];
            obl.status = ObligationStatus::Refuted;
            obl.detail = hit.cex.clone();
            true
        } else {
            false
        };
        if !upgraded {
            analyzer.obligations.push(ObligationReport {
                kind: match hit.kind {
                    "OBL_BOUNDS" => ObligationKind::Bounds,
                    "OBL_DIV" => ObligationKind::DivZero,
                    "OBL_SHIFT" => ObligationKind::ShiftRange,
                    _ => ObligationKind::Ensures,
                },
                line: hit.line,
                col: hit.col,
                status: ObligationStatus::Refuted,
                detail: hit.cex.clone(),
            });
        }
        cex = hit.cex;
    }

    let proved = analyzer
        .obligations
        .iter()
        .filter(|o| o.status == ObligationStatus::Proved)
        .count();
    let refuted = analyzer
        .obligations
        .iter()
        .filter(|o| o.status == ObligationStatus::Refuted)
        .count();
    let unknown = analyzer
        .obligations
        .iter()
        .filter(|o| o.status == ObligationStatus::Unknown)
        .count();
    let verdict = if refuted > 0 {
        VerifyVerdict::Refuted
    } else if unknown > 0 {
        VerifyVerdict::Unknown
    } else {
        VerifyVerdict::Proved
    };

    FnAnalysis {
        verdict,
        proved,
        refuted,
        unknown,
        vacuous: false,
        cex,
        obligations: analyzer.obligations,
    }
}

/// Analyzes one lowered function under `Verify Lane V1`.
pub fn analyze_function(module: &ModuleIr, func: &FnIr) -> FnAnalysis {
    let summaries = build_module_summaries(module);
    analyze_function_with_summaries(module, func, &summaries)
}

pub(crate) fn match_is_exhaustive(module: &ModuleIr, scrut_ty: &IrTy, arms: &[MatchArm]) -> bool {
    if arms.iter().any(|arm| arm.pat == "_") {
        return true;
    }
    match unwrap_ref_ty(scrut_ty) {
        IrTy::Option(_) => {
            arms.iter()
                .any(|arm| arm.pat == "Some" || arm.pat.ends_with("::Some"))
                && arms
                    .iter()
                    .any(|arm| arm.pat == "None" || arm.pat.ends_with("::None"))
        }
        IrTy::Result(_, _) => {
            arms.iter()
                .any(|arm| arm.pat == "Ok" || arm.pat.ends_with("::Ok"))
                && arms
                    .iter()
                    .any(|arm| arm.pat == "Err" || arm.pat.ends_with("::Err"))
        }
        IrTy::Bool => {
            arms.iter().any(|arm| arm.pat == "true") && arms.iter().any(|arm| arm.pat == "false")
        }
        IrTy::Named(en_name) => module
            .enums
            .iter()
            .find(|e| e.name == *en_name)
            .is_some_and(|en| {
                !en.variants.is_empty()
                    && en.variants.iter().all(|v| {
                        arms.iter().any(|arm| {
                            arm.pat.rsplit("::").next().unwrap_or(arm.pat.as_str()) == v.name
                        })
                    })
            }),
        _ => false,
    }
}

pub(crate) fn match_arm_binding_ty(
    module: &ModuleIr,
    scrutinee_ty: &IrTy,
    arm: &MatchArm,
) -> Option<IrTy> {
    match unwrap_ref_ty(scrutinee_ty) {
        IrTy::Option(inner) if arm.pat == "Some" || arm.pat.ends_with("::Some") => {
            Some((**inner).clone())
        }
        IrTy::Result(ok, _) if arm.pat == "Ok" || arm.pat.ends_with("::Ok") => Some((**ok).clone()),
        IrTy::Result(_, err) if arm.pat == "Err" || arm.pat.ends_with("::Err") => {
            Some((**err).clone())
        }
        IrTy::Named(en_name) => {
            let pat_tail = arm.pat.rsplit("::").next().unwrap_or(arm.pat.as_str());
            module
                .enums
                .iter()
                .find(|en| en.name == *en_name)
                .and_then(|en| en.variants.iter().find(|v| v.name == pat_tail))
                .and_then(|v| v.payload.clone())
        }
        _ => None,
    }
}

pub(crate) fn path_is_mutated(path: &str, mutated: &BTreeSet<String>) -> bool {
    mutated.iter().any(|m| {
        m == path
            || path
                .strip_prefix(m.as_str())
                .is_some_and(|rest| rest.starts_with('.'))
            || m.strip_prefix(path)
                .is_some_and(|rest| rest.starts_with('.'))
    })
}

fn expr_mentions_ident(expr: &Expr, target: &str) -> bool {
    let mut set = BTreeSet::new();
    set.insert(target.to_owned());
    expr_mentions_any_ident(expr, &set)
}

pub(crate) fn expr_mentions_any_ident(expr: &Expr, names: &BTreeSet<String>) -> bool {
    match expr {
        Expr::Ident(n, _) => names.contains(n),
        Expr::Unary { expr: inner, .. }
        | Expr::Field { target: inner, .. }
        | Expr::Borrow { target: inner, .. }
        | Expr::Try(inner, _)
        | Expr::ArrayRepeat { value: inner, .. } => expr_mentions_any_ident(inner, names),
        Expr::Bin { lhs, rhs, .. } => {
            expr_mentions_any_ident(lhs, names) || expr_mentions_any_ident(rhs, names)
        }
        Expr::Index { target, index, .. } => {
            expr_mentions_any_ident(target, names) || expr_mentions_any_ident(index, names)
        }
        Expr::Call { args, .. } => args.iter().any(|a| expr_mentions_any_ident(a, names)),
        Expr::MethodCall { receiver, args, .. } => {
            expr_mentions_any_ident(receiver, names)
                || args.iter().any(|a| expr_mentions_any_ident(a, names))
        }
        Expr::ArrayLit(items, _) => items.iter().any(|it| expr_mentions_any_ident(it, names)),
        Expr::StructLit { fields, .. } => fields
            .iter()
            .any(|(_, fe)| expr_mentions_any_ident(fe, names)),
        Expr::Match {
            scrutinee, arms, ..
        } => {
            expr_mentions_any_ident(scrutinee, names)
                || arms
                    .iter()
                    .any(|arm| expr_mentions_any_ident(&arm.expr, names))
        }
        Expr::If {
            cond,
            then_body,
            else_body,
            ..
        } => {
            expr_mentions_any_ident(cond, names)
                || stmts_mention_any_ident(then_body, names)
                || stmts_mention_any_ident(else_body, names)
        }
        Expr::Loop { body, .. } => stmts_mention_any_ident(body, names),
        _ => false,
    }
}

fn stmts_mention_any_ident(stmts: &[Stmt], names: &BTreeSet<String>) -> bool {
    stmts.iter().any(|stmt| match stmt {
        Stmt::Let { value, .. } => expr_mentions_any_ident(value, names),
        Stmt::Assign { name, value, .. } => {
            names.contains(name) || expr_mentions_any_ident(value, names)
        }
        Stmt::IndexAssign {
            name, index, value, ..
        } => {
            names.contains(name)
                || expr_mentions_any_ident(index, names)
                || expr_mentions_any_ident(value, names)
        }
        Stmt::Return { value, .. } => value
            .as_ref()
            .is_some_and(|v| expr_mentions_any_ident(v, names)),
        Stmt::ForRange {
            start, end, body, ..
        } => {
            expr_mentions_any_ident(start, names)
                || expr_mentions_any_ident(end, names)
                || stmts_mention_any_ident(body, names)
        }
        Stmt::While { cond, body, .. } => {
            expr_mentions_any_ident(cond, names) || stmts_mention_any_ident(body, names)
        }
        Stmt::Expr(e) => expr_mentions_any_ident(e, names),
        Stmt::Break(_) | Stmt::Continue(_) => false,
    })
}

pub(crate) fn build_path_expr(name: &str, fields: &[String], span: srx_sn::frontend::Span) -> Expr {
    let mut expr = Expr::Ident(name.to_owned(), span);
    for f in fields {
        expr = Expr::Field {
            target: Box::new(expr),
            name: f.clone(),
            span,
        };
    }
    expr
}
