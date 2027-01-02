//! Deterministic bounded concrete falsifier for `Verify Lane V1`.

use crate::domain::{
    IntBuiltin, arith_int_ty, int_builtin_ret_ty, int_ty_bounds, is_int_ir_ty, is_int_literal_expr,
    is_signed_int_ir_ty, is_syntax_int_literal_expr, parse_int_builtin,
};
use crate::emitted::{bit_not_ty, bit_ty};
use crate::scrub::scrub_secret_text;

fn module_has_fn_or_extern(module: &ModuleIr, callee: &str) -> bool {
    module.functions.iter().any(|f| f.name == callee)
        || module.externs.iter().any(|e| e.name == callee)
}
use srx_sn::frontend::{AssignOp, BinOp, Expr, Stmt, UnOp};
use srx_sn::ir::{ContractKind, FnIr, IrTy, ModuleIr, SpanKey, span_key};
use std::collections::{BTreeMap, BTreeSet};

const STEP_BUDGET: usize = 4_096;
/// Maximum value nodes that one interpreter run may create or copy.
const VALUE_BUDGET: usize = 262_144;
/// Maximum value nodes in one generated input sample, summed over all parameters.
const INPUT_VALUE_BUDGET: usize = 16_384;
/// Maximum type nesting that input generation follows.
const MAX_TY_DEPTH: usize = 8;
const PRNG_SAMPLES: usize = 256;
const PRNG_SEED: u64 = 0x5EED_CAFE_0001;
const MAX_CEX_LEN: usize = 160;
const SHRINK_ATTEMPT_BUDGET: usize = 128;

#[derive(Clone, Debug)]
enum ShrinkStep {
    Field(String),
    Index(usize),
}

#[derive(Clone, Debug)]
struct ShrinkLeaf {
    param: String,
    steps: Vec<ShrinkStep>,
    ty: IrTy,
}

fn collect_shrink_leaves(
    module: &ModuleIr,
    param: &str,
    ty: &IrTy,
    val: &Val,
    depth: usize,
    steps: &mut Vec<ShrinkStep>,
    out: &mut Vec<ShrinkLeaf>,
) {
    if depth >= MAX_TY_DEPTH || out.len() >= SHRINK_ATTEMPT_BUDGET {
        return;
    }
    match (crate::analyzer::unwrap_ref_ty(ty), val) {
        (IrTy::Bool, Val::Bool(_)) => out.push(ShrinkLeaf {
            param: param.to_owned(),
            steps: steps.clone(),
            ty: IrTy::Bool,
        }),
        (inner_ty, Val::Int(_)) if crate::domain::Interval::from_ir_ty(inner_ty).is_some() => {
            out.push(ShrinkLeaf {
                param: param.to_owned(),
                steps: steps.clone(),
                ty: inner_ty.clone(),
            });
        }
        (IrTy::Array(elem_ty, _), Val::Arr(items)) => {
            for (idx, item) in items.iter().enumerate() {
                if out.len() >= SHRINK_ATTEMPT_BUDGET {
                    break;
                }
                steps.push(ShrinkStep::Index(idx));
                collect_shrink_leaves(module, param, elem_ty, item, depth + 1, steps, out);
                steps.pop();
            }
        }
        (IrTy::Named(sname), Val::Struct(fields)) => {
            if let Some(st) = module.structs.iter().find(|s| &s.name == sname) {
                for f in &st.fields {
                    if out.len() >= SHRINK_ATTEMPT_BUDGET {
                        break;
                    }
                    if let Some(fval) = fields.get(&f.name) {
                        steps.push(ShrinkStep::Field(f.name.clone()));
                        collect_shrink_leaves(module, param, &f.ty, fval, depth + 1, steps, out);
                        steps.pop();
                    }
                }
            }
        }
        _ => {}
    }
}

fn get_leaf_val<'a>(env: &'a BTreeMap<String, Val>, leaf: &ShrinkLeaf) -> Option<&'a Val> {
    let mut cur = env.get(&leaf.param)?;
    for step in &leaf.steps {
        cur = match (step, cur) {
            (ShrinkStep::Field(name), Val::Struct(fields)) => fields.get(name)?,
            (ShrinkStep::Index(idx), Val::Arr(items)) => items.get(*idx)?,
            _ => return None,
        };
    }
    Some(cur)
}

fn set_leaf_val(env: &mut BTreeMap<String, Val>, leaf: &ShrinkLeaf, next: Val) -> bool {
    let Some(mut cur) = env.get_mut(&leaf.param) else {
        return false;
    };
    for step in &leaf.steps {
        cur = match (step, cur) {
            (ShrinkStep::Field(name), Val::Struct(fields)) => match fields.get_mut(name) {
                Some(v) => v,
                None => return false,
            },
            (ShrinkStep::Index(idx), Val::Arr(items)) => match items.get_mut(*idx) {
                Some(v) => v,
                None => return false,
            },
            _ => return false,
        };
    }
    *cur = next;
    true
}

fn shrink_hit(
    module: &ModuleIr,
    func: &FnIr,
    consts: &BTreeMap<String, i128>,
    env: &BTreeMap<String, Val>,
    initial_hit: FalsificationHit,
) -> FalsificationHit {
    let mut leaves = Vec::new();
    for (pname, pty, _) in &func.params {
        if let Some(val) = env.get(pname) {
            let mut steps = Vec::new();
            collect_shrink_leaves(module, pname, pty, val, 0, &mut steps, &mut leaves);
        }
    }
    if leaves.is_empty() {
        return initial_hit;
    }

    let mut best_env = env.clone();
    let mut best_hit = initial_hit;
    let mut attempts = 0usize;

    let same_fault = |cand: &FalsificationHit, best: &FalsificationHit| {
        cand.kind == best.kind && cand.line == best.line && cand.col == best.col
    };

    // Pass 1: zero-first pass across all params, struct fields, and array elements.
    for leaf in &leaves {
        if attempts >= SHRINK_ATTEMPT_BUDGET {
            break;
        }
        let Some(cur_val) = get_leaf_val(&best_env, leaf) else {
            continue;
        };
        let zero_val = match (&leaf.ty, cur_val) {
            (IrTy::Bool, Val::Bool(true)) => Val::Bool(false),
            (ty, Val::Int(v)) if *v != 0 => {
                if let Some(iv) = crate::domain::Interval::from_ir_ty(ty) {
                    Val::Int(0_i128.clamp(iv.lo, iv.hi))
                } else {
                    continue;
                }
            }
            _ => continue,
        };
        let mut cand_env = best_env.clone();
        if !set_leaf_val(&mut cand_env, leaf, zero_val) {
            continue;
        }
        attempts += 1;
        if let Some(hit) = run_one_input(module, func, consts, &cand_env)
            && same_fault(&hit, &best_hit)
        {
            best_env = cand_env;
            best_hit = hit;
        }
    }

    // Pass 2: round-robin binary search toward 0 for non-zero integer leaves.
    let mut states: Vec<(usize, i128, i128, i128, i128)> = Vec::new();
    for (idx, leaf) in leaves.iter().enumerate() {
        if leaf.ty == IrTy::Bool {
            continue;
        }
        let Some(iv) = crate::domain::Interval::from_ir_ty(&leaf.ty) else {
            continue;
        };
        if let Some(Val::Int(v)) = get_leaf_val(&best_env, leaf)
            && *v != 0
        {
            states.push((idx, 0_i128.clamp(iv.lo, iv.hi), *v, iv.lo, iv.hi));
        }
    }

    while attempts < SHRINK_ATTEMPT_BUDGET && !states.is_empty() {
        let mut progressed = false;
        let mut next_states = Vec::with_capacity(states.len());
        for (leaf_idx, safe_lo, fail_hi, ty_lo, ty_hi) in states {
            if attempts >= SHRINK_ATTEMPT_BUDGET {
                next_states.push((leaf_idx, safe_lo, fail_hi, ty_lo, ty_hi));
                continue;
            }
            let mid = (safe_lo + (fail_hi - safe_lo) / 2).clamp(ty_lo, ty_hi);
            if mid == safe_lo || mid == fail_hi {
                continue;
            }
            progressed = true;
            let mut cand_env = best_env.clone();
            if !set_leaf_val(&mut cand_env, &leaves[leaf_idx], Val::Int(mid)) {
                continue;
            }
            attempts += 1;
            if let Some(hit) = run_one_input(module, func, consts, &cand_env)
                && same_fault(&hit, &best_hit)
            {
                best_env = cand_env;
                best_hit = hit;
                next_states.push((leaf_idx, safe_lo, mid, ty_lo, ty_hi));
            } else {
                next_states.push((leaf_idx, mid, fail_hi, ty_lo, ty_hi));
            }
        }
        if !progressed {
            break;
        }
        states = next_states;
    }

    best_hit
}

#[derive(Clone, Debug)]
pub struct FalsificationHit {
    pub kind: &'static str,
    pub line: usize,
    pub col: usize,
    pub cex: String,
}

#[derive(Clone, Debug)]
enum Val {
    Int(i128),
    Bool(bool),
    Arr(Vec<Val>),
    Struct(BTreeMap<String, Val>),
}

impl Val {
    fn as_i128(&self) -> Option<i128> {
        match self {
            Self::Int(v) => Some(*v),
            Self::Bool(b) => Some(i128::from(*b)),
            _ => None,
        }
    }

    fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(b) => Some(*b),
            Self::Int(v) => Some(*v != 0),
            _ => None,
        }
    }

    /// Counts value nodes (scalars, arrays, and structs) in this value.
    fn cells(&self) -> usize {
        match self {
            Self::Int(_) | Self::Bool(_) => 1,
            Self::Arr(items) => items
                .iter()
                .fold(1_usize, |acc, v| acc.saturating_add(v.cells())),
            Self::Struct(fields) => fields
                .values()
                .fold(1_usize, |acc, v| acc.saturating_add(v.cells())),
        }
    }

    fn fmt_short(&self) -> String {
        match self {
            Self::Int(v) => v.to_string(),
            Self::Bool(b) => b.to_string(),
            Self::Arr(items) => {
                let inner: Vec<String> = items.iter().take(6).map(Self::fmt_short).collect();
                if items.len() > 6 {
                    format!("[{},..]", inner.join(","))
                } else {
                    format!("[{}]", inner.join(","))
                }
            }
            Self::Struct(fields) => {
                let inner: Vec<String> = fields
                    .iter()
                    .take(4)
                    .map(|(k, v)| format!("{k}:{}", v.fmt_short()))
                    .collect();
                format!("{{{}}}", inner.join(","))
            }
        }
    }
}

enum Flow {
    Return,
    Break,
    Continue,
    Fault(&'static str, usize, usize, String),
    Abort,
}

struct Interp<'a> {
    module: &'a ModuleIr,
    func: &'a FnIr,
    consts: &'a BTreeMap<String, i128>,
    var_tys: BTreeMap<String, IrTy>,
    mut_ref_locals: BTreeSet<String>,
    env: BTreeMap<String, Val>,
    steps: usize,
    cells: usize,
    loop_depth: usize,
    const_depth: usize,
}

impl<'a> Interp<'a> {
    fn new(
        module: &'a ModuleIr,
        func: &'a FnIr,
        consts: &'a BTreeMap<String, i128>,
        env: BTreeMap<String, Val>,
    ) -> Self {
        let mut var_tys = BTreeMap::new();
        let mut param_names = BTreeSet::new();
        for (pname, pty, _) in &func.params {
            var_tys.insert(pname.clone(), pty.clone());
            param_names.insert(pname.as_str());
        }
        let mut_ref_env = crate::analyzer::MutRefEnv::from_fn(func);
        let mut_ref_locals = mut_ref_env
            .params
            .into_iter()
            .filter(|n| !param_names.contains(n.as_str()))
            .collect();
        Self {
            module,
            func,
            consts,
            var_tys,
            mut_ref_locals,
            env,
            steps: 0,
            cells: 0,
            loop_depth: 0,
            const_depth: 0,
        }
    }

    fn coerce_ret_val(&self, val: Val) -> Val {
        if let Val::Int(raw) = val
            && let Some(casted) = interpret_model_int(raw, &self.func.ret_ty)
        {
            casted
        } else {
            val
        }
    }

    fn check_ensures_here(&mut self, ret_val: Option<&Val>) -> Result<(), Flow> {
        if !self
            .func
            .contracts
            .iter()
            .any(|c| c.kind == ContractKind::Ensures)
        {
            return Ok(());
        }
        let prev_val = if self.func.ret_ty == IrTy::Unit {
            None
        } else {
            self.env.remove("result")
        };
        let prev_ty = if self.func.ret_ty == IrTy::Unit {
            None
        } else {
            self.var_tys.remove("result")
        };
        if self.func.ret_ty != IrTy::Unit
            && let Some(rv) = ret_val
        {
            self.var_tys
                .insert("result".to_owned(), self.func.ret_ty.clone());
            self.env.insert("result".to_owned(), rv.clone());
        }
        let mut outcome = Ok(());
        for ct in &self.func.contracts {
            if ct.kind == ContractKind::Ensures {
                match self.eval_expr(&ct.expr) {
                    Ok(v) if v.as_bool() == Some(true) => {}
                    Ok(_) => {
                        outcome = Err(Flow::Fault(
                            "OBL_ENSURES",
                            ct.span.line,
                            ct.span.col,
                            format!(
                                "ensures violated with result={}",
                                ret_val.map_or_else(|| "()".to_owned(), Val::fmt_short)
                            ),
                        ));
                        break;
                    }
                    Err(Flow::Fault(k, l, c, d)) => {
                        outcome = Err(Flow::Fault(k, l, c, d));
                        break;
                    }
                    Err(_) => {
                        outcome = Err(Flow::Abort);
                        break;
                    }
                }
            }
        }
        if self.func.ret_ty != IrTy::Unit {
            match prev_val {
                Some(v) => {
                    self.env.insert("result".to_owned(), v);
                }
                None => {
                    self.env.remove("result");
                }
            }
            match prev_ty {
                Some(t) => {
                    self.var_tys.insert("result".to_owned(), t);
                }
                None => {
                    self.var_tys.remove("result");
                }
            }
        }
        outcome
    }

    /// Discards the bits of a bit operation above the width of `expr`.
    fn bit_value(&self, expr: &Expr, raw: u64) -> Result<Val, Flow> {
        let ty = resolve_expr_ty(
            &self.var_tys,
            &self.env,
            self.module,
            &self.func.arm_tys,
            expr,
        )
        .ok_or(Flow::Abort)?;
        interpret_model_int(i128::from(raw), &ty).ok_or(Flow::Abort)
    }

    /// The type in which a compound operator on a place of type `place` computes.
    fn assign_op_ty(&self, place: &IrTy, value: &Expr) -> Result<IrTy, Flow> {
        let ty = resolve_expr_ty(
            &self.var_tys,
            &self.env,
            self.module,
            &self.func.arm_tys,
            value,
        )
        .ok_or(Flow::Abort)?;
        Ok(arith_int_ty(
            crate::analyzer::unwrap_ref_ty(place),
            false,
            crate::analyzer::unwrap_ref_ty(&ty),
            is_int_literal_expr(value),
        ))
    }

    fn expr_arith_ty(&self, lhs: &Expr, rhs: &Expr) -> Result<IrTy, Flow> {
        let lt = resolve_expr_ty(
            &self.var_tys,
            &self.env,
            self.module,
            &self.func.arm_tys,
            lhs,
        )
        .ok_or(Flow::Abort)?;
        let rt = resolve_expr_ty(
            &self.var_tys,
            &self.env,
            self.module,
            &self.func.arm_tys,
            rhs,
        )
        .ok_or(Flow::Abort)?;
        let lt_u = crate::analyzer::unwrap_ref_ty(&lt);
        let rt_u = crate::analyzer::unwrap_ref_ty(&rt);
        if !is_int_ir_ty(lt_u) || !is_int_ir_ty(rt_u) {
            return Err(Flow::Abort);
        }
        Ok(arith_int_ty(
            lt_u,
            is_int_literal_expr(lhs),
            rt_u,
            is_int_literal_expr(rhs),
        ))
    }

    fn resolve_lhs_shift_width(&self, expr: &Expr) -> Result<i128, Flow> {
        resolve_expr_ty(
            &self.var_tys,
            &self.env,
            self.module,
            &self.func.arm_tys,
            expr,
        )
        .as_ref()
        .map(crate::analyzer::shift_bit_width)
        .ok_or(Flow::Abort)
    }

    /// The signedness of the declared type, which selects the kind of `>>`.
    fn lhs_ty_is_signed(&self, expr: &Expr) -> Result<bool, Flow> {
        resolve_expr_ty(
            &self.var_tys,
            &self.env,
            self.module,
            &self.func.arm_tys,
            expr,
        )
        .as_ref()
        .map(is_signed_ir_ty)
        .ok_or(Flow::Abort)
    }

    fn expr_is_signed(&self, expr: &Expr) -> Result<bool, Flow> {
        match expr {
            Expr::Int(_, _) | Expr::Bool(_, _) => Ok(false),
            Expr::Ident(n, _) => {
                if let Some(ty) = self.var_tys.get(n) {
                    Ok(is_signed_ir_ty(ty))
                } else if self.env.contains_key(n) {
                    Err(Flow::Abort)
                } else if let Some(c) = self.module.consts.iter().find(|c| c.name == *n) {
                    Ok(is_signed_ir_ty(&c.ty))
                } else if let Some(&v) = self.consts.get(n) {
                    Ok(v < 0)
                } else {
                    Err(Flow::Abort)
                }
            }
            Expr::Field { .. }
            | Expr::Index { .. }
            | Expr::If { .. }
            | Expr::Call { .. }
            | Expr::MethodCall { .. }
            | Expr::Match { .. }
            | Expr::Try(..)
            | Expr::Unary {
                op: UnOp::BitNot, ..
            }
            | Expr::Bin {
                op: BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor | BinOp::Shl | BinOp::Shr,
                ..
            } => resolve_expr_ty(
                &self.var_tys,
                &self.env,
                self.module,
                &self.func.arm_tys,
                expr,
            )
            .map(|t| is_signed_ir_ty(&t))
            .ok_or(Flow::Abort),
            Expr::Unary {
                op: UnOp::Neg,
                expr: inner,
                ..
            } => {
                if !is_syntax_int_literal_expr(inner)
                    && let Some(t) = resolve_expr_ty(
                        &self.var_tys,
                        &self.env,
                        self.module,
                        &self.func.arm_tys,
                        inner,
                    )
                {
                    Ok(is_signed_int_ir_ty(&t))
                } else {
                    Ok(true)
                }
            }
            Expr::Unary { op: UnOp::Not, .. } => Ok(false),
            Expr::Bin {
                op: BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem,
                lhs,
                rhs,
                ..
            } => Ok(self.expr_is_signed(lhs)? || self.expr_is_signed(rhs)?),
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
            } => Ok(false),
            _ => Err(Flow::Abort),
        }
    }
    fn tick(&mut self) -> bool {
        self.steps += 1;
        self.steps <= STEP_BUDGET
    }

    /// Charges `n` value nodes against `VALUE_BUDGET` before they are created or copied.
    fn charge(&mut self, n: usize) -> Result<(), Flow> {
        self.cells = self.cells.saturating_add(n);
        if self.cells <= VALUE_BUDGET {
            Ok(())
        } else {
            Err(Flow::Abort)
        }
    }

    fn eval_expr(&mut self, expr: &Expr) -> Result<Val, Flow> {
        self.eval_expr_expected(expr, None)
    }

    fn eval_expr_expected(&mut self, expr: &Expr, expected_ty: Option<&IrTy>) -> Result<Val, Flow> {
        if !self.tick() {
            return Err(Flow::Abort);
        }
        match expr {
            Expr::Int(v, _) => Ok(Val::Int(i128::from(*v))),
            Expr::Bool(b, _) => Ok(Val::Bool(*b)),
            Expr::Ident(n, use_span) => {
                if n == "break" && self.loop_depth > 0 {
                    return Err(Flow::Break);
                }
                if n == "continue" && self.loop_depth > 0 {
                    return Err(Flow::Continue);
                }
                if let Some(size) = self.env.get(n).map(Val::cells) {
                    self.charge(size)?;
                    self.env.get(n).cloned().ok_or(Flow::Abort)
                } else if let Some(&c) = self.consts.get(n) {
                    if self
                        .module
                        .consts
                        .iter()
                        .find(|mc| mc.name == *n)
                        .is_some_and(|mc| mc.ty == IrTy::Bool)
                    {
                        Ok(Val::Bool(c != 0))
                    } else {
                        Ok(Val::Int(c))
                    }
                } else if self.const_depth < 8
                    && let Some(mc) = self.module.consts.iter().find(|mc| mc.name == *n)
                {
                    let c_ty = mc.ty.clone();
                    let val_expr = mc.value.clone();
                    let top_level = self.const_depth == 0;
                    let saved_env = std::mem::take(&mut self.env);
                    let saved_tys = std::mem::take(&mut self.var_tys);
                    self.const_depth += 1;
                    let res = self.eval_expr_expected(&val_expr, Some(&c_ty));
                    self.const_depth -= 1;
                    self.env = saved_env;
                    self.var_tys = saved_tys;
                    match res {
                        Ok(Val::Int(raw)) => interpret_model_int(raw, &c_ty).ok_or(Flow::Abort),
                        Ok(other) => Ok(other),
                        Err(Flow::Fault(k, _, _, msg)) if top_level => {
                            Err(Flow::Fault(k, use_span.line, use_span.col, msg))
                        }
                        Err(e) => Err(e),
                    }
                } else {
                    Err(Flow::Abort)
                }
            }
            Expr::Field { target, name, .. } => {
                let base = self.eval_expr(target)?;
                if let Val::Struct(mut fields) = base
                    && let Some(v) = fields.remove(name)
                {
                    Ok(v)
                } else {
                    Err(Flow::Abort)
                }
            }
            Expr::Index {
                target,
                index,
                span,
            } => {
                let arr = self.eval_expr(target)?;
                let idx = self.eval_expr(index)?.as_i128().ok_or(Flow::Abort)?;
                let Val::Arr(mut items) = arr else {
                    return Err(Flow::Abort);
                };
                if idx < 0 || usize::try_from(idx).ok().is_none_or(|i| i >= items.len()) {
                    return Err(Flow::Fault(
                        "OBL_BOUNDS",
                        span.line,
                        span.col,
                        format!("index={idx} len={}", items.len()),
                    ));
                }
                let ui = usize::try_from(idx).map_err(|_| Flow::Abort)?;
                Ok(items.swap_remove(ui))
            }
            Expr::ArrayLit(items, _) => {
                let elem_ty = expected_ty
                    .and_then(|t| match crate::analyzer::unwrap_ref_ty(t) {
                        IrTy::Array(elem, _) => Some((**elem).clone()),
                        _ => None,
                    })
                    .or_else(|| {
                        items.first().and_then(|e| {
                            resolve_expr_ty(
                                &self.var_tys,
                                &self.env,
                                self.module,
                                &self.func.arm_tys,
                                e,
                            )
                        })
                    });
                self.charge(items.len().saturating_add(1))?;
                let mut out = Vec::with_capacity(items.len());
                for it in items {
                    let mut v = self.eval_expr_expected(it, elem_ty.as_ref())?;
                    if let (Some(et), Val::Int(raw)) = (&elem_ty, &v)
                        && let Some(casted) = interpret_model_int(*raw, et)
                    {
                        v = casted;
                    }
                    out.push(v);
                }
                Ok(Val::Arr(out))
            }
            Expr::ArrayRepeat { value, len, .. } => {
                let elem_ty = expected_ty
                    .and_then(|t| match crate::analyzer::unwrap_ref_ty(t) {
                        IrTy::Array(elem, _) => Some((**elem).clone()),
                        _ => None,
                    })
                    .or_else(|| {
                        resolve_expr_ty(
                            &self.var_tys,
                            &self.env,
                            self.module,
                            &self.func.arm_tys,
                            value,
                        )
                    });
                let mut v = self.eval_expr_expected(value, elem_ty.as_ref())?;
                if let (Some(et), Val::Int(raw)) = (&elem_ty, &v)
                    && let Some(casted) = interpret_model_int(*raw, et)
                {
                    v = casted;
                }
                self.charge(len.saturating_mul(v.cells()).saturating_add(1))?;
                Ok(Val::Arr(vec![v; *len]))
            }
            Expr::StructLit { name, fields, .. } => {
                let struct_ir = self.module.structs.iter().find(|s| s.name == *name);
                self.charge(fields.len().saturating_add(1))?;
                let mut map = BTreeMap::new();
                for (fname, fexpr) in fields {
                    let fty = struct_ir
                        .and_then(|st| st.fields.iter().find(|sf| sf.name == *fname))
                        .map(|sf| sf.ty.clone());
                    let mut fv = self.eval_expr_expected(fexpr, fty.as_ref())?;
                    if let (Some(ft), Val::Int(raw)) = (&fty, &fv)
                        && let Some(casted) = interpret_model_int(*raw, ft)
                    {
                        fv = casted;
                    }
                    map.insert(fname.clone(), fv);
                }
                Ok(Val::Struct(map))
            }
            Expr::Call { callee, args, .. } => {
                if module_has_fn_or_extern(self.module, callee) {
                    return Err(Flow::Abort);
                }
                let builtin = parse_int_builtin(callee).ok_or(Flow::Abort)?;
                if args.len() != builtin.arity() {
                    return Err(Flow::Abort);
                }
                match builtin {
                    IntBuiltin::AsWrap(t) => {
                        let v = self.eval_expr(&args[0])?.as_i128().ok_or(Flow::Abort)?;
                        interpret_model_int(v, &t).ok_or(Flow::Abort)
                    }
                    IntBuiltin::Wrap(op) => {
                        let li = self.eval_expr(&args[0])?.as_i128().ok_or(Flow::Abort)?;
                        let ri = self.eval_expr(&args[1])?.as_i128().ok_or(Flow::Abort)?;
                        let w = self.expr_arith_ty(&args[0], &args[1])?;
                        let raw = match op {
                            BinOp::Add => li.wrapping_add(ri),
                            BinOp::Sub => li.wrapping_sub(ri),
                            BinOp::Mul => li.wrapping_mul(ri),
                            _ => return Err(Flow::Abort),
                        };
                        interpret_model_int(raw, &w).ok_or(Flow::Abort)
                    }
                    IntBuiltin::Try(_) | IntBuiltin::AsFloat(_) => Err(Flow::Abort),
                }
            }
            Expr::Unary {
                op, expr: inner, ..
            } => {
                let v = self.eval_expr(inner)?.as_i128().ok_or(Flow::Abort)?;
                match op {
                    UnOp::Not => Ok(Val::Bool(v == 0)),
                    UnOp::Neg => {
                        if !is_syntax_int_literal_expr(inner)
                            && let Some(ty) = resolve_expr_ty(
                                &self.var_tys,
                                &self.env,
                                self.module,
                                &self.func.arm_tys,
                                inner,
                            )
                            && is_signed_int_ir_ty(&ty)
                        {
                            let (lo, hi) = int_ty_bounds(&ty).ok_or(Flow::Abort)?;
                            let neg = v.checked_neg().ok_or(Flow::Abort)?;
                            if neg < lo || neg > hi {
                                // C11 `srx_sn_tneg_s` traps with SubUnderflow on `-MIN`.
                                return Err(Flow::Abort);
                            }
                            return Ok(Val::Int(neg));
                        }
                        Ok(Val::Int(wrap_64_val(v.wrapping_neg(), true)))
                    }
                    UnOp::BitNot => {
                        let u = u128::from_le_bytes(v.to_le_bytes()) as u64;
                        self.bit_value(expr, !u)
                    }
                }
            }
            Expr::Bin { op, lhs, rhs, span } => {
                if matches!(op, BinOp::And) {
                    let lb = self.eval_expr(lhs)?.as_bool().ok_or(Flow::Abort)?;
                    if !lb {
                        return Ok(Val::Bool(false));
                    }
                    let rb = self.eval_expr(rhs)?.as_bool().ok_or(Flow::Abort)?;
                    return Ok(Val::Bool(rb));
                }
                if matches!(op, BinOp::Or) {
                    let lb = self.eval_expr(lhs)?.as_bool().ok_or(Flow::Abort)?;
                    if lb {
                        return Ok(Val::Bool(true));
                    }
                    let rb = self.eval_expr(rhs)?.as_bool().ok_or(Flow::Abort)?;
                    return Ok(Val::Bool(rb));
                }
                let lv = self.eval_expr(lhs)?;
                let rv = self.eval_expr(rhs)?;
                let li = lv.as_i128().ok_or(Flow::Abort)?;
                let ri = rv.as_i128().ok_or(Flow::Abort)?;
                match op {
                    BinOp::Add | BinOp::Sub | BinOp::Mul => {
                        let w = self.expr_arith_ty(lhs, rhs)?;
                        let signed = is_signed_int_ir_ty(&w);
                        let (al, ar) = (wrap_64_val(li, signed), wrap_64_val(ri, signed));
                        let (lo, hi) = int_ty_bounds(&w).ok_or(Flow::Abort)?;
                        let exact = match op {
                            BinOp::Add => al.checked_add(ar),
                            BinOp::Sub => al.checked_sub(ar),
                            BinOp::Mul => al.checked_mul(ar),
                            _ => None,
                        }
                        .ok_or(Flow::Abort)?;
                        if exact < lo || exact > hi {
                            // Trapping arithmetic stops execution before any downstream obligation.
                            return Err(Flow::Abort);
                        }
                        Ok(Val::Int(exact))
                    }
                    BinOp::Div => {
                        let w = self.expr_arith_ty(lhs, rhs)?;
                        let signed = is_signed_int_ir_ty(&w);
                        let (dl, dr) = if signed {
                            (wrap_64_val(li, true), wrap_64_val(ri, true))
                        } else {
                            (li, ri)
                        };
                        if dr == 0 {
                            return Err(Flow::Fault(
                                "OBL_DIV",
                                span.line,
                                span.col,
                                "div_by_zero".to_owned(),
                            ));
                        }
                        if signed {
                            let (lo, _) = int_ty_bounds(&w).ok_or(Flow::Abort)?;
                            if (dl == lo || dl == i128::from(i64::MIN)) && dr == -1 {
                                return Err(Flow::Fault(
                                    "OBL_DIV",
                                    span.line,
                                    span.col,
                                    "div_overflow".to_owned(),
                                ));
                            }
                        }
                        let q = dl.checked_div(dr).ok_or(Flow::Abort)?;
                        if signed
                            && matches!(w, IrTy::I8 | IrTy::I16 | IrTy::I32)
                            && int_ty_bounds(&w).is_some_and(|(_, hi)| q > hi)
                        {
                            return Err(Flow::Fault(
                                "OBL_DIV",
                                span.line,
                                span.col,
                                "div_overflow".to_owned(),
                            ));
                        }
                        interpret_model_int(q, &w).ok_or(Flow::Abort)
                    }
                    BinOp::Rem => {
                        let w = self.expr_arith_ty(lhs, rhs)?;
                        let signed = is_signed_int_ir_ty(&w);
                        let (dl, dr) = if signed {
                            (wrap_64_val(li, true), wrap_64_val(ri, true))
                        } else {
                            (li, ri)
                        };
                        if dr == 0 {
                            return Err(Flow::Fault(
                                "OBL_DIV",
                                span.line,
                                span.col,
                                "rem_by_zero".to_owned(),
                            ));
                        }
                        if signed && int_ty_bounds(&w).is_some_and(|(lo, _)| dl == lo) && dr == -1 {
                            return Err(Flow::Fault(
                                "OBL_DIV",
                                span.line,
                                span.col,
                                "rem_overflow".to_owned(),
                            ));
                        }
                        let r = dl.checked_rem(dr).ok_or(Flow::Abort)?;
                        interpret_model_int(r, &w).ok_or(Flow::Abort)
                    }
                    BinOp::BitAnd => {
                        let lu = u128::from_le_bytes(li.to_le_bytes()) as u64;
                        let ru = u128::from_le_bytes(ri.to_le_bytes()) as u64;
                        self.bit_value(expr, lu & ru)
                    }
                    BinOp::BitOr => {
                        let lu = u128::from_le_bytes(li.to_le_bytes()) as u64;
                        let ru = u128::from_le_bytes(ri.to_le_bytes()) as u64;
                        self.bit_value(expr, lu | ru)
                    }
                    BinOp::BitXor => {
                        let lu = u128::from_le_bytes(li.to_le_bytes()) as u64;
                        let ru = u128::from_le_bytes(ri.to_le_bytes()) as u64;
                        self.bit_value(expr, lu ^ ru)
                    }
                    BinOp::Shl => {
                        let width = self.resolve_lhs_shift_width(lhs)?;
                        if ri < 0 || ri >= width {
                            return Err(Flow::Fault(
                                "OBL_SHIFT",
                                span.line,
                                span.col,
                                format!("shift={ri}"),
                            ));
                        }
                        let sh = u32::try_from(ri).map_err(|_| Flow::Abort)?;
                        let lu = u128::from_le_bytes(li.to_le_bytes()) as u64;
                        self.bit_value(expr, lu.wrapping_shl(sh))
                    }
                    BinOp::Shr => {
                        let width = self.resolve_lhs_shift_width(lhs)?;
                        if ri < 0 || ri >= width {
                            return Err(Flow::Fault(
                                "OBL_SHIFT",
                                span.line,
                                span.col,
                                format!("shift={ri}"),
                            ));
                        }
                        let sh = u32::try_from(ri).map_err(|_| Flow::Abort)?;
                        let signed = self.lhs_ty_is_signed(lhs)?;
                        self.bit_value(expr, shift_right_64(li, sh, signed))
                    }
                    BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                        let cmp_signed = self.expr_is_signed(lhs)? || self.expr_is_signed(rhs)?;
                        let (cl, cr) = if cmp_signed {
                            (wrap_64_val(li, true), wrap_64_val(ri, true))
                        } else {
                            (li, ri)
                        };
                        let b = match op {
                            BinOp::Eq => cl == cr,
                            BinOp::Ne => cl != cr,
                            BinOp::Lt => cl < cr,
                            BinOp::Le => cl <= cr,
                            BinOp::Gt => cl > cr,
                            BinOp::Ge => cl >= cr,
                            _ => return Err(Flow::Abort),
                        };
                        Ok(Val::Bool(b))
                    }
                    BinOp::And | BinOp::Or => Err(Flow::Abort),
                }
            }
            Expr::If {
                cond,
                then_body,
                else_body,
                ..
            } => {
                let c = self.eval_expr(cond)?.as_bool().ok_or(Flow::Abort)?;
                if else_body.is_empty() {
                    if c {
                        let _ = self.eval_block_val(then_body)?;
                    }
                    Ok(Val::Int(0))
                } else {
                    let body = if c { then_body } else { else_body };
                    let mut val = self.eval_block_val(body)?;
                    let res_ty = expected_ty
                        .filter(|e| !matches!(e, IrTy::Unit))
                        .cloned()
                        .or_else(|| {
                            resolve_expr_ty(
                                &self.var_tys,
                                &self.env,
                                self.module,
                                &self.func.arm_tys,
                                expr,
                            )
                        });
                    if let Some(ref ir_ty) = res_ty
                        && let Val::Int(raw) = val
                        && let Some(casted) = interpret_model_int(raw, ir_ty)
                    {
                        val = casted;
                    }
                    Ok(val)
                }
            }
            _ => Err(Flow::Abort),
        }
    }

    fn eval_block_val(&mut self, stmts: &[Stmt]) -> Result<Val, Flow> {
        self.eval_block_val_inner(stmts, false)
    }

    fn eval_block_val_inner(
        &mut self,
        stmts: &[Stmt],
        check_tail_ensures: bool,
    ) -> Result<Val, Flow> {
        let mut last: Option<Val> = None;
        let mut shadowed: BTreeMap<String, (Option<Val>, Option<IrTy>)> = BTreeMap::new();
        let mut result: Result<Val, Flow> = Ok(Val::Int(0));
        let mut failed = false;
        for stmt in stmts {
            match stmt {
                Stmt::Let {
                    name, ty, value, ..
                } => {
                    if !self.tick() {
                        result = Err(Flow::Abort);
                        failed = true;
                        break;
                    }
                    let decl_ty = ty.as_ref().map(IrTy::from_surface);
                    let mut v = match self.eval_expr_expected(value, decl_ty.as_ref()) {
                        Ok(val) => val,
                        Err(f) => {
                            result = Err(f);
                            failed = true;
                            break;
                        }
                    };
                    if !shadowed.contains_key(name) {
                        shadowed.insert(
                            name.clone(),
                            (self.env.get(name).cloned(), self.var_tys.get(name).cloned()),
                        );
                    }
                    let inferred_ty = if ty.is_none() {
                        resolve_expr_ty(
                            &self.var_tys,
                            &self.env,
                            self.module,
                            &self.func.arm_tys,
                            value,
                        )
                    } else {
                        None
                    };
                    let eff_ty = decl_ty.as_ref().or(inferred_ty.as_ref());
                    if eff_ty.is_none()
                        || eff_ty.is_some_and(|t| matches!(t, IrTy::Ref { .. }))
                        || self.mut_ref_locals.contains(name)
                    {
                        result = Err(Flow::Abort);
                        failed = true;
                        break;
                    }
                    if let Some(ir_ty) = decl_ty {
                        if let Val::Int(raw) = v
                            && let Some(casted) = interpret_model_int(raw, &ir_ty)
                        {
                            v = casted;
                        }
                        self.var_tys.insert(name.clone(), ir_ty);
                    } else if let Some(ir_ty) = inferred_ty {
                        if let Val::Int(raw) = v
                            && let Some(casted) = interpret_model_int(raw, &ir_ty)
                        {
                            v = casted;
                        }
                        self.var_tys.insert(name.clone(), ir_ty);
                    } else {
                        self.var_tys.remove(name);
                    }
                    self.env.insert(name.clone(), v);
                    last = None;
                }
                _ => {
                    let is_unit_if = matches!(
                        stmt,
                        Stmt::Expr(Expr::If { else_body, .. }) if else_body.is_empty()
                    );
                    match self.exec_stmt(stmt) {
                        Ok(Some(v)) => last = if is_unit_if { None } else { Some(v) },
                        Ok(None) => last = None,
                        Err(f) => {
                            result = Err(f);
                            failed = true;
                            break;
                        }
                    }
                }
            }
        }
        if check_tail_ensures && !failed {
            let ret = if self.func.ret_ty == IrTy::Unit {
                None
            } else {
                let raw = last.clone().unwrap_or_else(|| {
                    default_val(self.module, &self.func.ret_ty, 0).unwrap_or(Val::Int(0))
                });
                Some(self.coerce_ret_val(raw))
            };
            if let Err(f) = self.check_ensures_here(ret.as_ref()) {
                result = Err(f);
                failed = true;
            }
        }
        for (name, (prev_val, prev_ty)) in shadowed {
            match prev_val {
                Some(v) => {
                    self.env.insert(name.clone(), v);
                }
                None => {
                    self.env.remove(&name);
                }
            }
            match prev_ty {
                Some(t) => {
                    self.var_tys.insert(name, t);
                }
                None => {
                    self.var_tys.remove(&name);
                }
            }
        }
        if failed {
            result
        } else {
            Ok(last.unwrap_or(Val::Int(0)))
        }
    }

    fn exec_stmt(&mut self, stmt: &Stmt) -> Result<Option<Val>, Flow> {
        if !self.tick() {
            return Err(Flow::Abort);
        }
        match stmt {
            Stmt::Let {
                name, ty, value, ..
            } => {
                let decl_ty = ty.as_ref().map(IrTy::from_surface);
                let mut v = self.eval_expr_expected(value, decl_ty.as_ref())?;
                let inferred_ty = if ty.is_none() {
                    resolve_expr_ty(
                        &self.var_tys,
                        &self.env,
                        self.module,
                        &self.func.arm_tys,
                        value,
                    )
                } else {
                    None
                };
                let eff_ty = decl_ty.as_ref().or(inferred_ty.as_ref());
                if eff_ty.is_none()
                    || eff_ty.is_some_and(|t| matches!(t, IrTy::Ref { .. }))
                    || self.mut_ref_locals.contains(name)
                {
                    return Err(Flow::Abort);
                }
                if let Some(ir_ty) = decl_ty {
                    if let Val::Int(raw) = v
                        && let Some(casted) = interpret_model_int(raw, &ir_ty)
                    {
                        v = casted;
                    }
                    self.var_tys.insert(name.clone(), ir_ty);
                } else if let Some(ir_ty) = inferred_ty {
                    if let Val::Int(raw) = v
                        && let Some(casted) = interpret_model_int(raw, &ir_ty)
                    {
                        v = casted;
                    }
                    self.var_tys.insert(name.clone(), ir_ty);
                } else {
                    self.var_tys.remove(name);
                }
                self.env.insert(name.clone(), v);
                Ok(None)
            }
            Stmt::Assign {
                name,
                fields,
                op,
                value,
                span,
            } => {
                let dst_ty = resolve_path_ty(&self.var_tys, self.module, name, fields);
                let exp_ty = op
                    .to_bin_op()
                    .is_none()
                    .then_some(dst_ty.as_ref())
                    .flatten();
                let rhs = self.eval_expr_expected(value, exp_ty)?;
                let mut next = match op.to_bin_op() {
                    None => rhs,
                    Some(bop) => {
                        let dst_ty_ref = dst_ty.as_ref().ok_or(Flow::Abort)?;
                        let width = crate::analyzer::shift_bit_width(dst_ty_ref);
                        let signed = is_signed_ir_ty(dst_ty_ref) || self.expr_is_signed(value)?;
                        let op_ty = self.assign_op_ty(dst_ty_ref, value)?;
                        let cur = get_nested_mut(&mut self.env, name, fields).ok_or(Flow::Abort)?;
                        apply_assign_bin(
                            bop, cur, &rhs, dst_ty_ref, &op_ty, width, signed, span.line, span.col,
                        )?
                    }
                };
                if let Some(ref ir_ty) = dst_ty
                    && let Val::Int(raw) = next
                    && let Some(casted) = interpret_model_int(raw, ir_ty)
                {
                    next = casted;
                }
                set_nested(&mut self.env, name, fields, next).ok_or(Flow::Abort)?;
                Ok(None)
            }
            Stmt::IndexAssign {
                name,
                fields,
                index,
                op,
                value,
                span,
            } => {
                let idx = self.eval_expr(index)?.as_i128().ok_or(Flow::Abort)?;
                let len = match get_nested_mut(&mut self.env, name, fields).ok_or(Flow::Abort)? {
                    Val::Arr(items) => items.len(),
                    _ => return Err(Flow::Abort),
                };
                if idx < 0 || usize::try_from(idx).ok().is_none_or(|i| i >= len) {
                    return Err(Flow::Fault(
                        "OBL_BOUNDS",
                        span.line,
                        span.col,
                        format!("index={idx} len={len}"),
                    ));
                }
                let ui = usize::try_from(idx).map_err(|_| Flow::Abort)?;
                let elem_ty =
                    resolve_path_ty(&self.var_tys, self.module, name, fields).and_then(|t| {
                        match crate::analyzer::unwrap_ref_ty(&t) {
                            IrTy::Array(elem, _) => Some((**elem).clone()),
                            _ => None,
                        }
                    });
                let exp_ty = op
                    .to_bin_op()
                    .is_none()
                    .then_some(elem_ty.as_ref())
                    .flatten();
                let rhs = self.eval_expr_expected(value, exp_ty)?;
                let (width, signed) = if op.to_bin_op().is_some() {
                    let elem_ty_ref = elem_ty.as_ref().ok_or(Flow::Abort)?;
                    (
                        crate::analyzer::shift_bit_width(elem_ty_ref),
                        is_signed_ir_ty(elem_ty_ref) || self.expr_is_signed(value)?,
                    )
                } else {
                    (64, false)
                };
                let op_ty = match &elem_ty {
                    Some(t) if op.to_bin_op().is_some() => Some(self.assign_op_ty(t, value)?),
                    _ => None,
                };
                let cur_arr = get_nested_mut(&mut self.env, name, fields).ok_or(Flow::Abort)?;
                let Val::Arr(items) = cur_arr else {
                    return Err(Flow::Abort);
                };
                if ui >= items.len() {
                    return Err(Flow::Fault(
                        "OBL_BOUNDS",
                        span.line,
                        span.col,
                        format!("index={idx} len={}", items.len()),
                    ));
                }
                let mut next = match op.to_bin_op() {
                    None => rhs,
                    Some(bop) => {
                        let elem_ty_ref = elem_ty.as_ref().ok_or(Flow::Abort)?;
                        apply_assign_bin(
                            bop,
                            &items[ui],
                            &rhs,
                            elem_ty_ref,
                            op_ty.as_ref().ok_or(Flow::Abort)?,
                            width,
                            signed,
                            span.line,
                            span.col,
                        )?
                    }
                };
                if let Some(ref ir_ty) = elem_ty
                    && let Val::Int(raw) = next
                    && let Some(casted) = interpret_model_int(raw, ir_ty)
                {
                    next = casted;
                }
                items[ui] = next;
                Ok(None)
            }
            Stmt::Return { value, .. } => {
                let rv = match value {
                    Some(e) => {
                        let exp = self.func.ret_ty.clone();
                        let v = self.eval_expr_expected(e, Some(&exp))?;
                        Some(self.coerce_ret_val(v))
                    }
                    None if self.func.ret_ty != IrTy::Unit => {
                        let raw =
                            default_val(self.module, &self.func.ret_ty, 0).unwrap_or(Val::Int(0));
                        Some(self.coerce_ret_val(raw))
                    }
                    None => None,
                };
                self.check_ensures_here(rv.as_ref())?;
                Err(Flow::Return)
            }
            Stmt::Break(_) => Err(Flow::Break),
            Stmt::Continue(_) => Err(Flow::Continue),
            Stmt::ForRange {
                var,
                start,
                end,
                body,
                ..
            } => {
                let bound_ty = |e| {
                    resolve_expr_ty(&self.var_tys, &self.env, self.module, &self.func.arm_tys, e)
                };
                let var_ty = match (bound_ty(start), bound_ty(end)) {
                    (Some(st), Some(et)) => arith_int_ty(
                        crate::analyzer::unwrap_ref_ty(&st),
                        is_int_literal_expr(start),
                        crate::analyzer::unwrap_ref_ty(&et),
                        is_int_literal_expr(end),
                    ),
                    _ if self.expr_is_signed(start)? || self.expr_is_signed(end)? => IrTy::I64,
                    _ => IrTy::U64,
                };
                let is_signed = is_signed_ir_ty(&var_ty);
                let counter_ty = if is_signed { IrTy::I64 } else { IrTy::U64 };
                let narrow = var_ty != counter_ty;
                let lo_raw = self.eval_expr(start)?.as_i128().ok_or(Flow::Abort)?;
                let hi_raw = self.eval_expr(end)?.as_i128().ok_or(Flow::Abort)?;
                let lo = interpret_model_int(lo_raw, &counter_ty)
                    .and_then(|v| v.as_i128())
                    .ok_or(Flow::Abort)?;
                let hi = interpret_model_int(hi_raw, &counter_ty)
                    .and_then(|v| v.as_i128())
                    .ok_or(Flow::Abort)?;
                let prev_val = self.env.get(var).cloned();
                let prev_ty = self.var_tys.insert(var.clone(), var_ty.clone());
                let mut result: Result<Option<Val>, Flow> = Ok(None);
                let mut cur = lo;
                self.loop_depth += 1;
                while cur < hi {
                    if !self.tick() {
                        result = Err(Flow::Abort);
                        break;
                    }
                    let var_val = if narrow {
                        interpret_model_int(cur, &var_ty).ok_or(Flow::Abort)?
                    } else {
                        Val::Int(cur)
                    };
                    self.env.insert(var.clone(), var_val);
                    match self.eval_block_val(body) {
                        Ok(_) | Err(Flow::Continue) => {}
                        Err(Flow::Break) => break,
                        Err(other) => {
                            result = Err(other);
                            break;
                        }
                    }
                    let next_raw = self.env.get(var).and_then(Val::as_i128).unwrap_or(cur);
                    cur = if narrow {
                        next_raw.wrapping_add(1)
                    } else {
                        wrap_64_val(next_raw.wrapping_add(1), is_signed)
                    };
                }
                self.loop_depth -= 1;
                match prev_val {
                    Some(v) => {
                        self.env.insert(var.clone(), v);
                    }
                    None => {
                        self.env.remove(var);
                    }
                }
                match prev_ty {
                    Some(t) => {
                        self.var_tys.insert(var.clone(), t);
                    }
                    None => {
                        self.var_tys.remove(var);
                    }
                }
                result
            }
            Stmt::While { cond, body, .. } => {
                let mut res = Ok(None);
                self.loop_depth += 1;
                loop {
                    if !self.tick() {
                        res = Err(Flow::Abort);
                        break;
                    }
                    let c = match self.eval_expr(cond) {
                        Ok(v) => match v.as_bool() {
                            Some(b) => b,
                            None => {
                                res = Err(Flow::Abort);
                                break;
                            }
                        },
                        Err(Flow::Break) => break,
                        Err(Flow::Continue) => continue,
                        Err(other) => {
                            res = Err(other);
                            break;
                        }
                    };
                    if !c {
                        break;
                    }
                    match self.eval_block_val(body) {
                        Ok(_) | Err(Flow::Continue) => {}
                        Err(Flow::Break) => break,
                        Err(other) => {
                            res = Err(other);
                            break;
                        }
                    }
                }
                self.loop_depth -= 1;
                res
            }
            Stmt::Expr(e) => Ok(Some(self.eval_expr(e)?)),
        }
    }
}

fn resolve_path_ty(
    var_tys: &BTreeMap<String, IrTy>,
    module: &ModuleIr,
    root: &str,
    fields: &[String],
) -> Option<IrTy> {
    let mut cur = var_tys.get(root)?.clone();
    for f in fields {
        cur = crate::analyzer::unwrap_ref_ty(&cur).clone();
        let IrTy::Named(sname) = cur else {
            return None;
        };
        let st = module.structs.iter().find(|s| s.name == sname)?;
        let sf = st.fields.iter().find(|sf| sf.name == *f)?;
        cur = sf.ty.clone();
    }
    Some(cur)
}

fn resolve_expr_ty(
    var_tys: &BTreeMap<String, IrTy>,
    env: &BTreeMap<String, Val>,
    module: &ModuleIr,
    arm_tys: &BTreeMap<SpanKey, IrTy>,
    expr: &Expr,
) -> Option<IrTy> {
    match expr {
        Expr::Int(_, _) => Some(IrTy::U64),
        Expr::Bool(_, _) => Some(IrTy::Bool),
        Expr::Ident(n, _) => var_tys.get(n).cloned().or_else(|| {
            (!env.contains_key(n))
                .then(|| {
                    module
                        .consts
                        .iter()
                        .find(|c| c.name == *n)
                        .map(|c| c.ty.clone())
                })
                .flatten()
        }),
        Expr::Field { target, name, .. } => {
            let tgt = resolve_expr_ty(var_tys, env, module, arm_tys, target)?;
            let IrTy::Named(sname) = crate::analyzer::unwrap_ref_ty(&tgt) else {
                return None;
            };
            let st = module.structs.iter().find(|s| &s.name == sname)?;
            st.fields
                .iter()
                .find(|f| f.name == *name)
                .map(|f| f.ty.clone())
        }
        Expr::Borrow { is_mut, target, .. } => {
            resolve_expr_ty(var_tys, env, module, arm_tys, target).map(|inner| IrTy::Ref {
                is_mut: *is_mut,
                inner: Box::new(inner),
            })
        }
        Expr::Index { target, .. } => {
            let tgt = resolve_expr_ty(var_tys, env, module, arm_tys, target)?;
            match crate::analyzer::unwrap_ref_ty(&tgt) {
                IrTy::Array(elem, _) => Some((**elem).clone()),
                _ => None,
            }
        }
        Expr::ArrayLit(items, _) => items
            .first()
            .and_then(|e| resolve_expr_ty(var_tys, env, module, arm_tys, e))
            .map(|el| IrTy::Array(Box::new(el), items.len())),
        Expr::ArrayRepeat { value, len, .. } => {
            resolve_expr_ty(var_tys, env, module, arm_tys, value)
                .map(|el| IrTy::Array(Box::new(el), *len))
        }
        Expr::StructLit { name, .. } => Some(IrTy::Named(name.clone())),
        Expr::Unary {
            op: UnOp::Neg,
            expr: inner,
            ..
        } => {
            if !is_syntax_int_literal_expr(inner)
                && let Some(t) = resolve_expr_ty(var_tys, env, module, arm_tys, inner)
                && is_signed_int_ir_ty(&t)
            {
                Some(crate::analyzer::unwrap_ref_ty(&t).clone())
            } else {
                Some(IrTy::I64)
            }
        }
        Expr::Unary {
            op: UnOp::BitNot,
            expr: inner,
            ..
        } => {
            let ty = resolve_expr_ty(var_tys, env, module, arm_tys, inner);
            Some(bit_not_ty(ty.as_ref()))
        }
        Expr::Unary { op: UnOp::Not, .. } => Some(IrTy::Bool),
        Expr::Bin {
            op: op @ (BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor | BinOp::Shl | BinOp::Shr),
            lhs,
            rhs,
            ..
        } => {
            let ty_of = |e: &Expr| resolve_expr_ty(var_tys, env, module, arm_tys, e);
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
            let lt = resolve_expr_ty(var_tys, env, module, arm_tys, lhs)?;
            let rt = resolve_expr_ty(var_tys, env, module, arm_tys, rhs)?;
            let lt_u = crate::analyzer::unwrap_ref_ty(&lt);
            let rt_u = crate::analyzer::unwrap_ref_ty(&rt);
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
        Expr::MethodCall {
            receiver, method, ..
        } => {
            if matches!(method.as_str(), "index" | "generation")
                && resolve_expr_ty(var_tys, env, module, arm_tys, receiver)
                    .is_some_and(|t| matches!(crate::analyzer::unwrap_ref_ty(&t), IrTy::Handle(_)))
            {
                Some(IrTy::U32)
            } else if method == "is_valid" {
                Some(IrTy::Bool)
            } else {
                None
            }
        }
        Expr::Match { span, .. } | Expr::If { span, .. } => arm_tys
            .get(&span_key(*span))
            .filter(|t| !matches!(t, IrTy::Unit))
            .cloned(),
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
            if let Some(f) = module.functions.iter().find(|f| f.name == *callee) {
                return Some(f.ret_ty.clone());
            }
            if let Some(e) = module.externs.iter().find(|e| e.name == *callee) {
                return Some(e.ret_ty.clone());
            }
            if let Some(b) = parse_int_builtin(callee)
                && args.len() == b.arity()
            {
                let arg_tys: Vec<Option<IrTy>> = args
                    .iter()
                    .map(|a| resolve_expr_ty(var_tys, env, module, arm_tys, a))
                    .collect();
                return int_builtin_ret_ty(&b, &arg_tys, args);
            }
            None
        }
        Expr::Try(inner, _) => match resolve_expr_ty(var_tys, env, module, arm_tys, inner)? {
            IrTy::Result(ok, _) | IrTy::Option(ok) => Some(*ok),
            _ => None,
        },
        _ => None,
    }
}

fn is_signed_ir_ty(ty: &IrTy) -> bool {
    matches!(
        crate::analyzer::unwrap_ref_ty(ty),
        IrTy::I8 | IrTy::I16 | IrTy::I32 | IrTy::I64
    )
}

fn wrap_64_val(v: i128, signed: bool) -> i128 {
    let u = u128::from_le_bytes(v.to_le_bytes()) as u64;
    if signed {
        i128::from(u as i64)
    } else {
        i128::from(u)
    }
}

/// The 64-bit pattern of `value >> sh`: the sign bit is copied when the left
/// operand is signed.
fn shift_right_64(value: i128, sh: u32, signed: bool) -> u64 {
    let shifted = wrap_64_val(value, signed) >> sh;
    u128::from_le_bytes(shifted.to_le_bytes()) as u64
}

#[allow(clippy::too_many_arguments)]
fn apply_assign_bin(
    op: BinOp,
    lhs: &Val,
    rhs: &Val,
    target_ty: &IrTy,
    op_ty: &IrTy,
    width: i128,
    signed: bool,
    line: usize,
    col: usize,
) -> Result<Val, Flow> {
    let li = lhs.as_i128().ok_or(Flow::Abort)?;
    let ri = rhs.as_i128().ok_or(Flow::Abort)?;
    match op {
        BinOp::Add | BinOp::Sub | BinOp::Mul => {
            let (op_lo, op_hi) = int_ty_bounds(op_ty).ok_or(Flow::Abort)?;
            let place = crate::analyzer::unwrap_ref_ty(target_ty);
            let (lo, hi) = int_ty_bounds(place).ok_or(Flow::Abort)?;
            let place_signed = is_signed_ir_ty(place);
            let (al, ar) = (wrap_64_val(li, place_signed), wrap_64_val(ri, place_signed));
            let exact = match op {
                BinOp::Add => al.checked_add(ar),
                BinOp::Sub => al.checked_sub(ar),
                BinOp::Mul => al.checked_mul(ar),
                _ => None,
            }
            .ok_or(Flow::Abort)?;
            if exact < op_lo || exact > op_hi || exact < lo || exact > hi {
                return Err(Flow::Abort);
            }
            Ok(Val::Int(exact))
        }
        BinOp::Div => {
            let (dl, dr) = if signed {
                (wrap_64_val(li, true), wrap_64_val(ri, true))
            } else {
                (li, ri)
            };
            if dr == 0 {
                return Err(Flow::Fault("OBL_DIV", line, col, "div_by_zero".to_owned()));
            }
            let overflow = || Flow::Fault("OBL_DIV", line, col, "div_overflow".to_owned());
            if signed && int_ty_bounds(op_ty).is_some_and(|(lo, _)| dl == lo) && dr == -1 {
                return Err(overflow());
            }
            let q = dl.checked_div(dr).ok_or(Flow::Abort)?;
            // The place must hold the quotient.
            let place = crate::analyzer::unwrap_ref_ty(target_ty);
            if signed
                && (int_ty_bounds(place).is_some_and(|(_, hi)| {
                    matches!(place, IrTy::I8 | IrTy::I16 | IrTy::I32) && q > hi
                }) || (!is_signed_ir_ty(place) && q < 0))
            {
                return Err(overflow());
            }
            Ok(Val::Int(q))
        }
        BinOp::Rem => {
            let (dl, dr) = if signed {
                (wrap_64_val(li, true), wrap_64_val(ri, true))
            } else {
                (li, ri)
            };
            if dr == 0 {
                return Err(Flow::Fault("OBL_DIV", line, col, "rem_by_zero".to_owned()));
            }
            if signed && int_ty_bounds(op_ty).is_some_and(|(lo, _)| dl == lo) && dr == -1 {
                return Err(Flow::Fault("OBL_DIV", line, col, "rem_overflow".to_owned()));
            }
            Ok(Val::Int(dl.checked_rem(dr).ok_or(Flow::Abort)?))
        }
        BinOp::BitAnd => {
            let lu = u128::from_le_bytes(li.to_le_bytes()) as u64;
            let ru = u128::from_le_bytes(ri.to_le_bytes()) as u64;
            Ok(Val::Int(i128::from(lu & ru)))
        }
        BinOp::BitOr => {
            let lu = u128::from_le_bytes(li.to_le_bytes()) as u64;
            let ru = u128::from_le_bytes(ri.to_le_bytes()) as u64;
            Ok(Val::Int(i128::from(lu | ru)))
        }
        BinOp::BitXor => {
            let lu = u128::from_le_bytes(li.to_le_bytes()) as u64;
            let ru = u128::from_le_bytes(ri.to_le_bytes()) as u64;
            Ok(Val::Int(i128::from(lu ^ ru)))
        }
        BinOp::Shl => {
            if ri < 0 || ri >= width {
                return Err(Flow::Fault("OBL_SHIFT", line, col, format!("shift={ri}")));
            }
            let sh = u32::try_from(ri).map_err(|_| Flow::Abort)?;
            let lu = u128::from_le_bytes(li.to_le_bytes()) as u64;
            Ok(Val::Int(i128::from(lu.wrapping_shl(sh))))
        }
        BinOp::Shr => {
            if ri < 0 || ri >= width {
                return Err(Flow::Fault("OBL_SHIFT", line, col, format!("shift={ri}")));
            }
            let sh = u32::try_from(ri).map_err(|_| Flow::Abort)?;
            // The place is the left operand, so its type selects the shift.
            let raw = shift_right_64(li, sh, is_signed_ir_ty(target_ty));
            Ok(Val::Int(i128::from(raw)))
        }
        _ => Err(Flow::Abort),
    }
}

fn get_nested_mut<'e>(
    env: &'e mut BTreeMap<String, Val>,
    root: &str,
    fields: &[String],
) -> Option<&'e mut Val> {
    let mut cur = env.get_mut(root)?;
    for f in fields {
        let Val::Struct(map) = cur else {
            return None;
        };
        cur = map.get_mut(f)?;
    }
    Some(cur)
}

fn set_nested(
    env: &mut BTreeMap<String, Val>,
    root: &str,
    fields: &[String],
    val: Val,
) -> Option<()> {
    if fields.is_empty() {
        env.insert(root.to_owned(), val);
        return Some(());
    }
    let mut cur = env.get_mut(root)?;
    for f in &fields[..fields.len() - 1] {
        let Val::Struct(map) = cur else {
            return None;
        };
        cur = map.get_mut(f)?;
    }
    let Val::Struct(map) = cur else {
        return None;
    };
    let last = fields.last()?;
    map.insert(last.clone(), val);
    Some(())
}

fn _assign_op_unused(_: AssignOp) {}

fn rng_next(state: &mut u64) -> u64 {
    let mut x = *state;
    x ^= x >> 12;
    x ^= x << 25;
    x ^= x >> 27;
    *state = x;
    x.wrapping_mul(2_685_821_657_736_338_717)
}

fn collect_expr_ints(expr: &Expr, out: &mut Vec<i128>) {
    match expr {
        Expr::Int(v, _) => {
            let iv = i128::from(*v);
            for cand in [iv.saturating_sub(1), iv, iv.saturating_add(1)] {
                if cand >= 0 && !out.contains(&cand) && out.len() < 48 {
                    out.push(cand);
                }
            }
        }
        Expr::Bin { lhs, rhs, .. } => {
            collect_expr_ints(lhs, out);
            collect_expr_ints(rhs, out);
        }
        Expr::Unary {
            op: UnOp::Neg,
            expr: inner,
            ..
        } => {
            if let Expr::Int(v, _) = inner.as_ref() {
                let iv = -i128::from(*v);
                for cand in [iv.saturating_sub(1), iv, iv.saturating_add(1)] {
                    if !out.contains(&cand) && out.len() < 48 {
                        out.push(cand);
                    }
                }
            } else {
                collect_expr_ints(inner, out);
            }
        }
        Expr::Unary { expr: inner, .. } => collect_expr_ints(inner, out),
        _ => {}
    }
}

fn gen_boundary_ints(ty: &IrTy, extra_vals: &[i128]) -> Vec<i128> {
    let mut out = match ty {
        IrTy::Bool => vec![0, 1],
        IrTy::U8 => vec![0, 1, 2, 254, 255],
        IrTy::U16 => vec![0, 1, 2, 65_534, 65_535],
        IrTy::U32 => vec![0, 1, 2, i128::from(u32::MAX) - 1, i128::from(u32::MAX)],
        IrTy::U64 => vec![0, 1, 2, i128::from(u64::MAX) - 1, i128::from(u64::MAX)],
        IrTy::I8 => vec![-128, -1, 0, 1, 127],
        IrTy::I16 => vec![-32_768, -1, 0, 1, 32_767],
        IrTy::I32 => vec![i128::from(i32::MIN), -1, 0, 1, i128::from(i32::MAX)],
        IrTy::I64 => vec![i128::from(i64::MIN), -1, 0, 1, i128::from(i64::MAX)],
        _ => vec![],
    };
    for &cand in extra_vals {
        if !out.contains(&cand)
            && crate::domain::Interval::from_ir_ty(ty).is_some_and(|iv| iv.contains(cand))
        {
            out.push(cand);
        }
    }
    out
}

fn gen_val(module: &ModuleIr, ty: &IrTy, rng: &mut u64) -> Option<Val> {
    match ty {
        IrTy::Bool => Some(Val::Bool((rng_next(rng) & 1) == 1)),
        IrTy::U8 => Some(Val::Int(i128::from(rng_next(rng) & 0xff))),
        IrTy::U16 => Some(Val::Int(i128::from(rng_next(rng) & 0xffff))),
        IrTy::U32 => Some(Val::Int(i128::from(rng_next(rng) & 0xffff_ffff))),
        IrTy::U64 => Some(Val::Int(i128::from(rng_next(rng)))),
        IrTy::I8 => {
            let v = (rng_next(rng) & 0xff) as u8 as i8;
            Some(Val::Int(i128::from(v)))
        }
        IrTy::I16 => {
            let v = (rng_next(rng) & 0xffff) as u16 as i16;
            Some(Val::Int(i128::from(v)))
        }
        IrTy::I32 => {
            let v = (rng_next(rng) & 0xffff_ffff) as u32 as i32;
            Some(Val::Int(i128::from(v)))
        }
        IrTy::I64 => Some(Val::Int(i128::from(rng_next(rng) as i64))),
        IrTy::Array(inner, len) if *len <= 64 => {
            let mut items = Vec::with_capacity(*len);
            for _ in 0..*len {
                items.push(gen_val(module, inner, rng)?);
            }
            Some(Val::Arr(items))
        }
        IrTy::Ref { inner, .. } => {
            if matches!(inner.as_ref(), IrTy::Named(_)) {
                None
            } else {
                gen_val(module, inner, rng)
            }
        }
        IrTy::Named(n) => {
            let st = module.structs.iter().find(|s| &s.name == n)?;
            let mut map = BTreeMap::new();
            for f in &st.fields {
                map.insert(f.name.clone(), gen_val(module, &f.ty, rng)?);
            }
            Some(Val::Struct(map))
        }
        _ => None,
    }
}

fn collect_array_lens(module: &ModuleIr, ty: &IrTy, out: &mut Vec<usize>) {
    match ty {
        IrTy::Array(inner, len) => {
            if !out.contains(len) {
                out.push(*len);
            }
            collect_array_lens(module, inner, out);
        }
        IrTy::Ref { inner, .. } => collect_array_lens(module, inner, out),
        IrTy::Named(n) => {
            if let Some(st) = module.structs.iter().find(|s| &s.name == n) {
                for f in &st.fields {
                    collect_array_lens(module, &f.ty, out);
                }
            }
        }
        _ => {}
    }
}

fn ty_cells(module: &ModuleIr, ty: &IrTy, depth: usize) -> usize {
    if depth >= MAX_TY_DEPTH {
        return usize::MAX;
    }
    match ty {
        IrTy::Array(inner, len) => len
            .saturating_mul(ty_cells(module, inner, depth + 1))
            .saturating_add(1),
        IrTy::Ref { inner, .. } => ty_cells(module, inner, depth + 1),
        IrTy::Named(n) => module
            .structs
            .iter()
            .find(|s| &s.name == n)
            .map_or(1, |st| {
                st.fields.iter().fold(1_usize, |acc, f| {
                    acc.saturating_add(ty_cells(module, &f.ty, depth + 1))
                })
            }),
        _ => 1,
    }
}

fn inputs_fit_budget(module: &ModuleIr, func: &FnIr) -> bool {
    func.params.iter().fold(0_usize, |acc, (_, ty, _)| {
        acc.saturating_add(ty_cells(module, ty, 0))
    }) <= INPUT_VALUE_BUDGET
}

fn format_inputs(func: &FnIr, env: &BTreeMap<String, Val>) -> String {
    let parts: Vec<String> = func
        .params
        .iter()
        .filter_map(|(n, _, _)| env.get(n).map(|v| format!("{n}={}", v.fmt_short())))
        .collect();
    parts.join(", ")
}

fn run_one_input(
    module: &ModuleIr,
    func: &FnIr,
    consts: &BTreeMap<String, i128>,
    input_env: &BTreeMap<String, Val>,
) -> Option<FalsificationHit> {
    let mut interp = Interp::new(module, func, consts, input_env.clone());
    let inputs_str = format_inputs(func, input_env);
    // Evaluate all `requires` contracts in declaration order (matching `c11.rs`).
    for ct in &func.contracts {
        if ct.kind != ContractKind::Requires {
            continue;
        }
        if let Some(fb) = &ct.fallback {
            match interp.eval_expr(&ct.expr) {
                Ok(v) if v.as_bool() == Some(true) => {}
                Ok(_) => match interp.eval_expr(fb) {
                    Ok(_) => return None,
                    Err(Flow::Fault(kind, line, col, detail)) => {
                        let mut cex = format!("{kind} ({detail}) at {inputs_str}");
                        cex = scrub_secret_text(&cex);
                        truncate_utf8(&mut cex, MAX_CEX_LEN);
                        return Some(FalsificationHit {
                            kind,
                            line,
                            col,
                            cex,
                        });
                    }
                    Err(_) => return None,
                },
                Err(Flow::Fault(kind, line, col, detail)) => {
                    let mut cex = format!("{kind} ({detail}) at {inputs_str}");
                    cex = scrub_secret_text(&cex);
                    truncate_utf8(&mut cex, MAX_CEX_LEN);
                    return Some(FalsificationHit {
                        kind,
                        line,
                        col,
                        cex,
                    });
                }
                Err(_) => return None,
            }
        } else {
            match interp.eval_expr(&ct.expr) {
                Ok(v) if v.as_bool() == Some(true) => {}
                _ => return None,
            }
        }
    }
    match interp.eval_block_val_inner(&func.body, true) {
        Ok(_) | Err(Flow::Return) => None,
        Err(Flow::Fault(kind, line, col, detail)) => {
            let mut cex = format!("{kind} ({detail}) at {inputs_str}");
            cex = scrub_secret_text(&cex);
            truncate_utf8(&mut cex, MAX_CEX_LEN);
            Some(FalsificationHit {
                kind,
                line,
                col,
                cex,
            })
        }
        Err(_) => None,
    }
}

fn stmts_contain_shift(stmts: &[Stmt]) -> bool {
    stmts.iter().any(|s| match s {
        Stmt::Let { value, .. } => expr_contains_shift(value),
        Stmt::Assign { op, value, .. } => {
            matches!(op.to_bin_op(), Some(BinOp::Shl | BinOp::Shr)) || expr_contains_shift(value)
        }
        Stmt::IndexAssign {
            index, op, value, ..
        } => {
            matches!(op.to_bin_op(), Some(BinOp::Shl | BinOp::Shr))
                || expr_contains_shift(index)
                || expr_contains_shift(value)
        }
        Stmt::Return { value, .. } => value.as_ref().is_some_and(expr_contains_shift),
        Stmt::ForRange {
            start, end, body, ..
        } => expr_contains_shift(start) || expr_contains_shift(end) || stmts_contain_shift(body),
        Stmt::While { cond, body, .. } => expr_contains_shift(cond) || stmts_contain_shift(body),
        Stmt::Expr(e) => expr_contains_shift(e),
        Stmt::Break(_) | Stmt::Continue(_) => false,
    })
}

fn expr_contains_shift(expr: &Expr) -> bool {
    match expr {
        Expr::Bin { op, lhs, rhs, .. } => {
            matches!(op, BinOp::Shl | BinOp::Shr)
                || expr_contains_shift(lhs)
                || expr_contains_shift(rhs)
        }
        Expr::Unary { expr: inner, .. }
        | Expr::Field { target: inner, .. }
        | Expr::Borrow { target: inner, .. }
        | Expr::Try(inner, _)
        | Expr::ArrayRepeat { value: inner, .. } => expr_contains_shift(inner),
        Expr::Index { target, index, .. } => {
            expr_contains_shift(target) || expr_contains_shift(index)
        }
        Expr::Call { args, .. } => args.iter().any(expr_contains_shift),
        Expr::MethodCall { receiver, args, .. } => {
            expr_contains_shift(receiver) || args.iter().any(expr_contains_shift)
        }
        Expr::ArrayLit(items, _) => items.iter().any(expr_contains_shift),
        Expr::StructLit { fields, .. } => fields.iter().any(|(_, e)| expr_contains_shift(e)),
        Expr::Match {
            scrutinee, arms, ..
        } => expr_contains_shift(scrutinee) || arms.iter().any(|a| expr_contains_shift(&a.expr)),
        Expr::If {
            cond,
            then_body,
            else_body,
            ..
        } => {
            expr_contains_shift(cond)
                || stmts_contain_shift(then_body)
                || stmts_contain_shift(else_body)
        }
        Expr::Loop { body, .. } => stmts_contain_shift(body),
        _ => false,
    }
}

/// Attempts bounded concrete falsification on a pure function.
pub fn try_falsify(
    module: &ModuleIr,
    func: &FnIr,
    consts: &BTreeMap<String, i128>,
) -> Option<FalsificationHit> {
    if crate::analyzer::is_opaque_secret_fn(module, func)
        || !func.declared_effects.is_empty()
        || !func.inferred_effects.is_empty()
    {
        return None;
    }
    if func.params.is_empty() {
        return run_one_input(module, func, consts, &BTreeMap::new());
    }

    let mut extra_lens = Vec::new();
    for (_, ty, _) in &func.params {
        collect_array_lens(module, ty, &mut extra_lens);
    }
    let mut extra_ints = Vec::new();
    for &n in &extra_lens {
        if let Ok(len_i) = i128::try_from(n) {
            for cand in [len_i.saturating_sub(1), len_i, len_i.saturating_add(1)] {
                if cand >= 0 && !extra_ints.contains(&cand) {
                    extra_ints.push(cand);
                }
            }
        }
    }
    for ct in &func.contracts {
        collect_expr_ints(&ct.expr, &mut extra_ints);
        if let Some(fb) = &ct.fallback {
            collect_expr_ints(fb, &mut extra_ints);
        }
    }
    if stmts_contain_shift(&func.body) {
        for cand in [8_i128, 16, 31, 32, 63, 64] {
            if !extra_ints.contains(&cand) {
                extra_ints.push(cand);
            }
        }
    }

    // 1. Deterministic boundary vectors for small scalar signatures.
    if func.params.len() <= 3
        && func.params.iter().all(|(_, ty, _)| {
            crate::domain::Interval::from_ir_ty(crate::analyzer::unwrap_ref_ty(ty)).is_some()
        })
    {
        let mut envs: Vec<BTreeMap<String, Val>> = vec![BTreeMap::new()];
        for (pname, pty, _) in &func.params {
            let inner_ty = crate::analyzer::unwrap_ref_ty(pty);
            let vals = gen_boundary_ints(inner_ty, &extra_ints);
            let mut next = Vec::new();
            for base in &envs {
                for &v in &vals {
                    if next.len() >= 192 {
                        break;
                    }
                    let mut e = base.clone();
                    let val = if *inner_ty == IrTy::Bool {
                        Val::Bool(v != 0)
                    } else {
                        Val::Int(v)
                    };
                    e.insert(pname.clone(), val);
                    next.push(e);
                }
            }
            envs = next;
        }
        for e in &envs {
            if let Some(hit) = run_one_input(module, func, consts, e) {
                return Some(shrink_hit(module, func, consts, e, hit));
            }
        }
    }

    if !inputs_fit_budget(module, func) {
        return None;
    }

    // 2. Targeted mixed-type boundary samples (non-scalar params paired with interesting ints).
    if !extra_ints.is_empty() && func.params.len() <= 4 {
        let mut rng_m = PRNG_SEED ^ 0xA5A5;
        for &cand in &extra_ints {
            let mut env = BTreeMap::new();
            let mut ok = true;
            for (pname, pty, _) in &func.params {
                let inner_ty = crate::analyzer::unwrap_ref_ty(pty);
                if let Some(iv) = crate::domain::Interval::from_ir_ty(inner_ty)
                    && iv.contains(cand)
                {
                    let val = if *inner_ty == IrTy::Bool {
                        Val::Bool(cand != 0)
                    } else {
                        Val::Int(cand)
                    };
                    env.insert(pname.clone(), val);
                } else if let Some(v) = gen_val(module, pty, &mut rng_m) {
                    env.insert(pname.clone(), v);
                } else {
                    ok = false;
                    break;
                }
            }
            if ok && let Some(hit) = run_one_input(module, func, consts, &env) {
                return Some(shrink_hit(module, func, consts, &env, hit));
            }
        }
    }

    // 3. Seeded deterministic PRNG samples.
    let mut rng = PRNG_SEED;
    for _ in 0..PRNG_SAMPLES {
        let mut env = BTreeMap::new();
        for (pname, pty, _) in &func.params {
            let v = gen_val(module, pty, &mut rng)?;
            env.insert(pname.clone(), v);
        }
        if let Some(hit) = run_one_input(module, func, consts, &env) {
            return Some(shrink_hit(module, func, consts, &env, hit));
        }
    }
    None
}

fn interpret_model_int(raw: i128, ty: &IrTy) -> Option<Val> {
    let u = u128::from_le_bytes(raw.to_le_bytes());
    match crate::analyzer::unwrap_ref_ty(ty) {
        IrTy::Bool => Some(Val::Bool(raw != 0)),
        IrTy::U8 => Some(Val::Int(i128::from((u & 0xff) as u8))),
        IrTy::U16 => Some(Val::Int(i128::from((u & 0xffff) as u16))),
        IrTy::U32 => Some(Val::Int(i128::from((u & 0xffff_ffff) as u32))),
        IrTy::U64 => Some(Val::Int(i128::from((u & 0xffff_ffff_ffff_ffff) as u64))),
        IrTy::I8 => Some(Val::Int(i128::from((u & 0xff) as u8 as i8))),
        IrTy::I16 => Some(Val::Int(i128::from((u & 0xffff) as u16 as i16))),
        IrTy::I32 => Some(Val::Int(i128::from((u & 0xffff_ffff) as u32 as i32))),
        IrTy::I64 => Some(Val::Int(i128::from(
            (u & 0xffff_ffff_ffff_ffff) as u64 as i64,
        ))),
        _ => None,
    }
}

fn default_val(module: &ModuleIr, ty: &IrTy, depth: usize) -> Option<Val> {
    if depth >= 8 {
        return None;
    }
    match ty {
        IrTy::Bool => Some(Val::Bool(false)),
        IrTy::U8
        | IrTy::U16
        | IrTy::U32
        | IrTy::U64
        | IrTy::I8
        | IrTy::I16
        | IrTy::I32
        | IrTy::I64 => Some(Val::Int(0)),
        IrTy::Array(inner, len) if *len <= 64 => {
            let elem = default_val(module, inner, depth + 1)?;
            Some(Val::Arr(vec![elem; *len]))
        }
        IrTy::Ref { inner, .. } => default_val(module, inner, depth + 1),
        IrTy::Named(sname) => {
            let st = module.structs.iter().find(|s| &s.name == sname)?;
            let mut map = BTreeMap::new();
            for f in &st.fields {
                map.insert(f.name.clone(), default_val(module, &f.ty, depth + 1)?);
            }
            Some(Val::Struct(map))
        }
        _ => None,
    }
}

fn build_val_from_model(
    module: &ModuleIr,
    ty: &IrTy,
    path: &str,
    assignments: &BTreeMap<String, i128>,
    initial_syms: Option<&BTreeMap<String, String>>,
    depth: usize,
) -> Option<Val> {
    if depth >= 8 {
        return None;
    }
    match ty {
        IrTy::Bool
        | IrTy::U8
        | IrTy::U16
        | IrTy::U32
        | IrTy::U64
        | IrTy::I8
        | IrTy::I16
        | IrTy::I32
        | IrTy::I64 => {
            let key = initial_syms
                .and_then(|m| m.get(path))
                .cloned()
                .unwrap_or_else(|| crate::smt2::smt_ident(path));
            let raw = assignments.get(&key).copied().unwrap_or(0);
            interpret_model_int(raw, ty)
        }
        IrTy::Array(inner, len) if *len <= 64 => {
            let elem = default_val(module, inner, depth + 1)?;
            Some(Val::Arr(vec![elem; *len]))
        }
        IrTy::Ref { inner, .. } => {
            build_val_from_model(module, inner, path, assignments, initial_syms, depth + 1)
        }
        IrTy::Named(sname) => {
            let st = module.structs.iter().find(|s| &s.name == sname)?;
            let mut map = BTreeMap::new();
            for f in &st.fields {
                let fpath = format!("{path}.{}", f.name);
                map.insert(
                    f.name.clone(),
                    build_val_from_model(
                        module,
                        &f.ty,
                        &fpath,
                        assignments,
                        initial_syms,
                        depth + 1,
                    )?,
                );
            }
            Some(Val::Struct(map))
        }
        _ => None,
    }
}

/// Replays a `cvc5` `sat` model through the concrete interpreter.
///
/// Returns `Some(hit)` only when concrete execution reproduces a genuine fault.
pub fn replay_smt_model(
    module: &ModuleIr,
    func: &FnIr,
    consts: &BTreeMap<String, i128>,
    assignments: &BTreeMap<String, i128>,
) -> Option<FalsificationHit> {
    replay_smt_model_with_syms(module, func, consts, assignments, None)
}

pub(crate) fn replay_smt_model_with_syms(
    module: &ModuleIr,
    func: &FnIr,
    consts: &BTreeMap<String, i128>,
    assignments: &BTreeMap<String, i128>,
    initial_syms: Option<&BTreeMap<String, String>>,
) -> Option<FalsificationHit> {
    if crate::analyzer::is_opaque_secret_fn(module, func)
        || !func.declared_effects.is_empty()
        || !func.inferred_effects.is_empty()
        || !inputs_fit_budget(module, func)
    {
        return None;
    }
    let mut env = BTreeMap::new();
    for (pname, pty, _) in &func.params {
        let val = build_val_from_model(module, pty, pname, assignments, initial_syms, 0)?;
        env.insert(pname.clone(), val);
    }
    let hit = run_one_input(module, func, consts, &env)?;
    Some(shrink_hit(module, func, consts, &env, hit))
}

fn truncate_utf8(s: &mut String, max_bytes: usize) {
    if s.len() <= max_bytes {
        return;
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    s.truncate(end);
}

#[cfg(test)]
mod tests {
    use super::*;
    use srx_sn::ir::TargetProfile;

    #[test]
    fn truncate_utf8_never_splits_multibyte_chars() {
        let mut s = "é".repeat(100);
        truncate_utf8(&mut s, 159);
        assert_eq!(s.len(), 158);
        assert!(s.chars().all(|c| c == 'é'));
    }

    #[test]
    fn signed_shifts_and_ensures_result_type_behave_soundly() {
        let src = r#"
fn not_lshr(x: I64) -> I64
    requires x < 0
    ensures result >= 0 && (result >> 1) >= 0
{
    return x >> 1;
}

fn ashr(x: I64) -> I64
    requires x < 0
    ensures (result >> 1) < 0
{
    return x >> 1;
}

fn shl_sign(x: I64) -> I64
    requires x == 1
    ensures result < 0
{
    return x << 63;
}

fn shl_u64_cmp(x: I64) -> U64
    requires x == -4
    ensures (x << 1) == 18446744073709551608
{
    0
}
"#;
        let module = srx_sn::check_source_with_profile("test.sn", src, TargetProfile::HostOsSlab)
            .unwrap_or_else(|diags| panic!("check_source failed: {diags:?}"));
        let consts = BTreeMap::new();

        let neg_env = BTreeMap::from([("x".to_owned(), Val::Int(-4))]);
        let not_lshr_fn = module
            .functions
            .iter()
            .find(|f| f.name == "not_lshr")
            .unwrap_or_else(|| panic!("missing not_lshr"));
        assert!(
            run_one_input(&module, not_lshr_fn, &consts, &neg_env).is_some(),
            "-4_i64 >> 1 is -2, so a non-negative result must be refuted"
        );

        let ashr_fn = module
            .functions
            .iter()
            .find(|f| f.name == "ashr")
            .unwrap_or_else(|| panic!("missing ashr"));
        assert!(
            run_one_input(&module, ashr_fn, &consts, &neg_env).is_none(),
            "arithmetic right shift keeps the sign of -4_i64"
        );

        let shl_fn = module
            .functions
            .iter()
            .find(|f| f.name == "shl_sign")
            .unwrap_or_else(|| panic!("missing shl_sign"));
        let one_env = BTreeMap::from([("x".to_owned(), Val::Int(1))]);
        assert!(
            run_one_input(&module, shl_fn, &consts, &one_env).is_none(),
            "left shift 1_i64 << 63 coerced to I64 return must be i64::MIN (< 0)"
        );

        let shl_cmp_fn = module
            .functions
            .iter()
            .find(|f| f.name == "shl_u64_cmp")
            .unwrap_or_else(|| panic!("missing shl_u64_cmp"));
        assert!(
            run_one_input(&module, shl_cmp_fn, &consts, &neg_env).is_none(),
            "left shift (-4_i64) << 1 must compare as u64 (18446744073709551608)"
        );
    }

    #[test]
    fn resolve_expr_ty_handles_match_and_handle_methods() {
        let src = "\
fn match_u8_shift(opt: Option<U8>) -> U64 {
    (match opt {
        Some(v) => v,
        None => 0,
    }) << 8
}

fn handle_index_shift(h: Handle<U64>) -> U64 {
    h.index() << 32
}

fn handle_valid(h: Handle<U64>) -> Bool {
    h.is_valid()
}
";
        let module = srx_sn::check_source_with_profile("test.sn", src, TargetProfile::HostOsSlab)
            .unwrap_or_else(|diags| panic!("check_source failed: {diags:?}"));
        let env = BTreeMap::new();

        let match_fn = module
            .functions
            .iter()
            .find(|f| f.name == "match_u8_shift")
            .unwrap_or_else(|| panic!("missing match_u8_shift"));
        let match_tys = BTreeMap::from([("opt".to_owned(), IrTy::Option(Box::new(IrTy::U8)))]);
        let match_expr = match match_fn.body.last() {
            Some(Stmt::Expr(Expr::Bin { lhs, .. })) => lhs.as_ref(),
            other => panic!("unexpected match_u8_shift tail: {other:?}"),
        };
        assert_eq!(
            resolve_expr_ty(&match_tys, &env, &module, &match_fn.arm_tys, match_expr),
            Some(IrTy::U8)
        );

        let idx_fn = module
            .functions
            .iter()
            .find(|f| f.name == "handle_index_shift")
            .unwrap_or_else(|| panic!("missing handle_index_shift"));
        let h_tys = BTreeMap::from([("h".to_owned(), IrTy::Handle(Box::new(IrTy::U64)))]);
        let idx_expr = match idx_fn.body.last() {
            Some(Stmt::Expr(Expr::Bin { lhs, .. })) => lhs.as_ref(),
            other => panic!("unexpected handle_index_shift tail: {other:?}"),
        };
        assert_eq!(
            resolve_expr_ty(&h_tys, &env, &module, &idx_fn.arm_tys, idx_expr),
            Some(IrTy::U32)
        );

        let valid_fn = module
            .functions
            .iter()
            .find(|f| f.name == "handle_valid")
            .unwrap_or_else(|| panic!("missing handle_valid"));
        let valid_expr = match valid_fn.body.last() {
            Some(Stmt::Expr(e)) => e,
            other => panic!("unexpected handle_valid tail: {other:?}"),
        };
        assert_eq!(
            resolve_expr_ty(&h_tys, &env, &module, &valid_fn.arm_tys, valid_expr),
            Some(IrTy::Bool)
        );
    }
}
