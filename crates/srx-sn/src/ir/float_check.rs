//! Float checks: `IR_FLOAT_OP`, `IR_FLOAT_COND`, and `IR_FLOAT_TO_INT`.
//!
//! The C11 backend lowers integer-only operators, branch conditions, match
//! scrutinees, and array indexes through integer casts. An implicit
//! float-to-integer conversion is also a raw C cast. A raw C cast of NaN or of
//! an out-of-range float is undefined behavior. The wasm backend has no valid
//! lowering for these forms. This pass rejects these forms before any backend
//! runs:
//!
//! * `IR_FLOAT_OP`: a float operand of `%`, `&`, `|`, `^`, `<<`, `>>`, `~`,
//!   `!`, `&&`, `||`, `%=`, `&=`, `|=`, `^=`, `<<=`, or `>>=`.
//! * `IR_FLOAT_COND`: a float `if` condition, `while` condition, or `match`
//!   scrutinee.
//! * `IR_FLOAT_TO_INT`: a float value that flows into a type with an integer
//!   representation (`IrTy::has_int_repr`): an integer type, `Bool`, a
//!   unit-only enum, `Handle<T>`, `Secret<T>`, or `LockGuard`.
//!
//!   The pass walks the expected type through these sinks: `let` annotations,
//!   assignments, compound assignments, returns and tail values, function,
//!   `extern fn`, interface method, and builtin call arguments, struct
//!   fields, `Some`/`Ok`/`Err` and tagged variant payloads, array literal and
//!   repeat elements, `if` and `match` result values, `?` error payloads,
//!   array indexes, `for` range bounds, and `const` initializers.
//!
//! Monomorphization rewrites interface method calls into function calls
//! before this pass, so the function call rule checks their arguments.
//! Contract predicates reject float types in `validate_contract_ir_expr`.
//!
//! The same walk runs the integer narrowing check (`int_narrow.rs`) at each
//! sink: `IR_INT_RANGE` (error) and `IR_INT_NARROW` (warning). The walk has
//! every arm scope, so it also records the result type of each `if` and
//! `match` for the backends.
//!
//! It also reports `IR_BOOL_TO_INT`: a `Bool` value that flows into an
//! integer type at one of these sinks, or a `Bool` operand of `+`, `-`, `*`,
//! `/`, `%`, `<<`, `>>`, or a compound assignment with one of these operators.
//! Both backends store a `Bool` as the integer 0 or 1, so the implicit
//! conversion gave no diagnostic.

use super::int_narrow::{ArmValue, Binding, Env, Narrowing, literal_operand, merge_known};
use super::int_range::{IntVal, arm_val};
use super::{
    IrTy, IrTypeCtx, SpanKey, arm_binding_ty, body_changes, for_loop_var, infer_ir_expr_ty,
    is_ir_float, is_ir_int, is_signed_ir_int, lookup_local_ty, make_diag, span_key,
};
use crate::backend_common::{is_int_literal_expr, scoped_literal_expr};
use crate::frontend::{AssignOp, BinOp, Diagnostic, Expr, FixKind, MatchArm, Span, Stmt, UnOp};
use std::collections::BTreeMap;

pub(super) struct FloatCheck<'a> {
    pub(super) ty_ctx: &'a IrTypeCtx,
    pub(super) file: &'a str,
    pub(super) fn_name: &'a str,
    pub(super) ret_ty: &'a IrTy,
    pub(super) scopes: Vec<BTreeMap<String, IrTy>>,
    /// Extra facts for the integer narrowing check, one map for each scope.
    pub(super) bindings: Vec<BTreeMap<String, Binding>>,
    /// The result type of each `if` and `match`, keyed by its span.
    pub(super) arm_tys: &'a mut BTreeMap<SpanKey, IrTy>,
    /// The value of each `if` and `match`, for the integer narrowing check.
    pub(super) arm_vals: BTreeMap<SpanKey, ArmValue>,
    pub(super) errs: &'a mut Vec<Diagnostic>,
}

fn rejects_float(op: BinOp) -> bool {
    match op {
        BinOp::Rem
        | BinOp::BitAnd
        | BinOp::BitOr
        | BinOp::BitXor
        | BinOp::Shl
        | BinOp::Shr
        | BinOp::And
        | BinOp::Or => true,
        BinOp::Add
        | BinOp::Sub
        | BinOp::Mul
        | BinOp::Div
        | BinOp::Eq
        | BinOp::Ne
        | BinOp::Lt
        | BinOp::Le
        | BinOp::Gt
        | BinOp::Ge => false,
    }
}

/// Arithmetic operators that convert a `Bool` operand to an integer.
fn rejects_bool(op: BinOp) -> bool {
    match op {
        BinOp::Add
        | BinOp::Sub
        | BinOp::Mul
        | BinOp::Div
        | BinOp::Rem
        | BinOp::Shl
        | BinOp::Shr => true,
        BinOp::BitAnd
        | BinOp::BitOr
        | BinOp::BitXor
        | BinOp::And
        | BinOp::Or
        | BinOp::Eq
        | BinOp::Ne
        | BinOp::Lt
        | BinOp::Le
        | BinOp::Gt
        | BinOp::Ge => false,
    }
}

/// The operator check reports a float operand of these forms.
/// The conversion check skips them, so each fault gets one diagnostic.
fn operator_reports_float(e: &Expr) -> bool {
    match e {
        Expr::Bin { op, .. } => rejects_float(*op),
        Expr::Unary { op, .. } => matches!(op, UnOp::Not | UnOp::BitNot),
        _ => false,
    }
}

/// Whether a value of `e` can be the ident `None`.
fn holds_none(e: &Expr) -> bool {
    match e {
        Expr::Ident(name, _) => name == "None",
        Expr::If {
            then_body,
            else_body,
            ..
        } => [then_body, else_body]
            .iter()
            .any(|body| matches!(body.last(), Some(Stmt::Expr(tail)) if holds_none(tail))),
        Expr::Match { arms, .. } => arms.iter().any(|arm| holds_none(&arm.expr)),
        _ => false,
    }
}

/// Whether the inferred type `own` of `e` is a guess. The IR type inference
/// gives a leading `None` the type `U64`, and no sink can rely on that.
fn guessed_from_none(e: &Expr, own: &IrTy) -> bool {
    !matches!(own, IrTy::Option(_)) && holds_none(e)
}

impl<'a> FloatCheck<'a> {
    /// Checks the body of one function. The tail value flows into the return type.
    pub(super) fn check_body(&mut self, body: &[Stmt]) {
        let ret_ty: &'a IrTy = self.ret_ty;
        self.block(body, Some(ret_ty));
    }

    /// Checks one `const` initializer against its declared type.
    pub(super) fn check_const(&mut self, value: &Expr) {
        let ty: &'a IrTy = self.ret_ty;
        self.expr(value, Some(ty));
    }

    fn ty(&self, expr: &Expr) -> IrTy {
        infer_ir_expr_ty(expr, &self.scopes, self.ty_ctx)
    }

    /// Checks an array index. An index is a bounds-checked site, not a
    /// conversion, so every integer type is valid; a float index is rejected.
    fn index(&mut self, index: &Expr) {
        let expected = is_ir_float(&self.ty(index)).then_some(&IrTy::U64);
        self.expr(index, expected);
    }

    fn env(&self) -> Env<'_> {
        Env {
            scopes: &self.scopes,
            bindings: &self.bindings,
            ty_ctx: self.ty_ctx,
            arm_vals: &self.arm_vals,
        }
    }

    /// The value of one arm in the current scope. The outer `None` marks an
    /// arm that gives no value, such as one that returns.
    fn tail_val(&self, tail: &Expr) -> Option<ArmValue> {
        let env = self.env();
        let int = env.int_val(tail);
        (int.is_some() || !matches!(self.ty(tail), IrTy::Unit)).then(|| ArmValue {
            int,
            known: env.value_ty(tail),
            literal: env.is_literal_arm(tail),
        })
    }

    fn record_arm_val(&mut self, e: &Expr, arms: impl IntoIterator<Item = Option<ArmValue>>) {
        let mut arms: Vec<ArmValue> = arms.into_iter().flatten().collect();
        let key = span_key(e.span());
        // `result_ty` recorded the type of this `if` or `match` under `key`.
        let ints: Vec<Option<IntVal>> = arms.iter().map(|a| a.int.clone()).collect();
        let int = self.arm_tys.get(&key).and_then(|ty| arm_val(ty, &ints));
        let literal = arms.iter().all(|a| a.literal);
        // Typed arms first: a literal arm only fills a guessed part.
        arms.sort_by_key(|a| a.literal);
        let known = arms
            .into_iter()
            .map(|a| Some((a.known?, a.literal)))
            .collect::<Option<Vec<_>>>()
            .and_then(|tys| {
                tys.into_iter()
                    .reduce(|(a, al), (b, bl)| (merge_known(a, b, al || !bl), al))
            })
            .map(|(ty, _)| ty);
        self.arm_vals.insert(
            key,
            ArmValue {
                int,
                known,
                literal,
            },
        );
    }

    fn push_scope(&mut self, scope: BTreeMap<String, IrTy>, bindings: BTreeMap<String, Binding>) {
        self.scopes.push(scope);
        self.bindings.push(bindings);
    }

    fn pop_scope(&mut self) {
        self.scopes.pop();
        self.bindings.pop();
    }

    fn diag(&mut self, code: &str, span: Span, message: String) {
        self.errs.push(make_diag(
            code,
            self.file,
            span,
            self.fn_name,
            message,
            FixKind::Mechanical,
        ));
    }

    fn narrowing(&mut self, fault: Narrowing, span: Span) {
        match fault {
            Narrowing::Range(message) => {
                self.diag(crate::catalog::DIAG_IR_INT_RANGE, span, message)
            }
            Narrowing::Narrow(message) => {
                self.diag(crate::catalog::DIAG_IR_INT_NARROW, span, message)
            }
        }
    }

    /// Reports an implicit integer-to-float conversion of `e` into `to` that can round.
    fn int_to_float(&mut self, e: &Expr, to: &IrTy) {
        let Some(v) = self.env().int_val(e) else {
            return;
        };
        if crate::backend_common::int_range_fits_float(v.lo, v.hi, to) {
            return;
        }
        let from =
            v.ty.as_ref()
                .map_or_else(|| "an integer literal".to_owned(), |t| format!("{t:?}"));
        self.diag(
            crate::catalog::DIAG_IR_INT_TO_FLOAT,
            e.span(),
            format!(
                "Implicit conversion from {from} to {to:?} can round the value. Use a narrower integer type, or convert with as_{}(x).",
                if matches!(to, IrTy::F32) { "f32" } else { "f64" }
            ),
        );
    }

    /// Reports a literal operand of `&`, `|`, or `^` that the type of the other
    /// operand does not hold.
    fn bit_operands(&mut self, lhs: &Expr, rhs: &Expr, lt: &IrTy, rt: &IrTy) {
        if !is_ir_int(lt) || !is_ir_int(rt) {
            return;
        }
        let (literal, ty) = match (
            scoped_literal_expr(lhs, &self.scopes),
            scoped_literal_expr(rhs, &self.scopes),
        ) {
            (true, false) => (lhs, rt),
            (false, true) => (rhs, lt),
            _ => return,
        };
        if let Some(fault) = literal_operand(literal, ty) {
            self.narrowing(fault, literal.span());
        } else if !is_int_literal_expr(literal) {
            // The literal holds a `for` variable: its range must fit too.
            let v = self.literal_operand_val(literal, true);
            self.arith_operand(v, true, ty, literal.span());
        }
    }

    /// Reports an integer operand of `+`, `-`, `*`, `/`, or `%` that does not fit the
    /// integer type in which the operator computes.
    fn arith_operands(&mut self, lhs: &Expr, rhs: &Expr, lt: &IrTy, rt: &IrTy, span: Span) {
        if !is_ir_int(lt) || !is_ir_int(rt) {
            return;
        }
        let (ll, rl) = (
            scoped_literal_expr(lhs, &self.scopes),
            scoped_literal_expr(rhs, &self.scopes),
        );
        let w = crate::backend_common::arith_int_ty(lt, ll, rt, rl);
        for (operand, lit) in [(lhs, ll), (rhs, rl)] {
            let v = self.literal_operand_val(operand, lit);
            self.arith_operand(v, lit, &w, span);
        }
    }

    /// The value of an operand. A literal that holds a `for` variable computes
    /// in the type of the other operand, so a range that the pass cannot bound
    /// counts as too large.
    fn literal_operand_val(&self, e: &Expr, lit: bool) -> Option<IntVal> {
        self.env()
            .operand_val(e)
            .or_else(|| (lit && !is_int_literal_expr(e)).then(|| IntVal::range(0, u64::MAX.into())))
    }

    /// Reports one operand value `v` that does not fit the arithmetic type `w`.
    fn arith_operand(&mut self, v: Option<IntVal>, lit: bool, w: &IrTy, span: Span) {
        let (Some(v), Some((wlo, whi))) = (v, crate::backend_common::int_ty_bounds(w)) else {
            return;
        };
        if v.lo >= wlo && v.hi <= whi {
            return;
        }
        let message = match (&v.ty, lit) {
            (Some(from), _) => format!(
                "Operand of type {from:?} does not fit the arithmetic type {w:?}. Convert it explicitly, for example with try_{}(x).",
                format!("{w:?}").to_ascii_lowercase()
            ),
            (None, _) => format!(
                "Integer literal operand {}..={} is out of the range of the arithmetic type {w:?} ({wlo}..={whi}).",
                v.lo, v.hi
            ),
        };
        let code = if v.ty.is_some() {
            crate::catalog::DIAG_IR_INT_NARROW
        } else {
            crate::catalog::DIAG_IR_INT_RANGE
        };
        self.diag(code, span, message);
    }

    /// Checks the arguments of an integer builtin call.
    fn int_builtin_args(
        &mut self,
        b: &crate::backend_common::IntBuiltin,
        callee: &str,
        args: &[Expr],
        span: Span,
    ) {
        if args.len() != b.arity() {
            self.diag(
                crate::catalog::DIAG_IR_CALL_ARITY,
                span,
                format!(
                    "Builtin '{callee}' takes {} argument(s), got {}.",
                    b.arity(),
                    args.len()
                ),
            );
            return;
        }
        for a in args {
            let ty = self.ty(a);
            if is_ir_float(&ty) {
                self.float_to_int(&ty, &IrTy::I64, a.span());
            } else if matches!(ty, IrTy::Bool) {
                self.bool_to_int(&IrTy::I64, a.span());
            } else if !is_ir_int(&ty) {
                self.diag(
                    crate::catalog::DIAG_IR_FLOAT_TO_INT,
                    a.span(),
                    format!("Builtin '{callee}' needs an integer argument, got {ty:?}."),
                );
            }
        }
        if let (crate::backend_common::IntBuiltin::Wrap(_), [l, r]) = (b, args) {
            let (lt, rt) = (self.ty(l), self.ty(r));
            self.arith_operands(l, r, &lt, &rt, span);
        }
    }

    fn float_op(&mut self, sym: &str, operand_ty: &IrTy, span: Span) {
        self.diag(
            crate::catalog::DIAG_IR_FLOAT_OP,
            span,
            format!(
                "Operator '{sym}' does not accept a float operand ({operand_ty:?}). Use integer operands."
            ),
        );
    }

    fn float_to_int(&mut self, from: &IrTy, to: &IrTy, span: Span) {
        self.diag(
            crate::catalog::DIAG_IR_FLOAT_TO_INT,
            span,
            format!(
                "Implicit conversion from {from:?} to {to:?} is forbidden. A float value can be NaN or out of the target range."
            ),
        );
    }

    fn bool_to_int(&mut self, to: &IrTy, span: Span) {
        self.diag(
            crate::catalog::DIAG_IR_BOOL_TO_INT,
            span,
            format!(
                "Implicit conversion from Bool to {to:?} is forbidden. Use 'if' to select an integer value. Hint: use 'if cond {{ 1 }} else {{ 0 }}'."
            ),
        );
    }

    fn bool_operands(&mut self, sym: &str, operands: [&IrTy; 2], span: Span) {
        if operands.into_iter().any(|t| matches!(t, IrTy::Bool)) {
            self.diag(
                crate::catalog::DIAG_IR_BOOL_TO_INT,
                span,
                format!(
                    "Operator '{sym}' does not accept a Bool operand. Use 'if' to select an integer value."
                ),
            );
        }
    }

    fn binary_operands(&mut self, sym: &str, operands: [&IrTy; 2], span: Span) {
        if let Some(float_ty) = operands.into_iter().find(|t| is_ir_float(t)) {
            self.float_op(sym, float_ty, span);
        }
    }

    fn condition(&mut self, site: &str, cond: &Expr) {
        self.expr(cond, None);
        let ty = self.ty(cond);
        if is_ir_float(&ty) {
            self.diag(
                crate::catalog::DIAG_IR_FLOAT_COND,
                cond.span(),
                format!(
                    "The {site} does not accept a float value ({ty:?}). Use a Bool or integer value."
                ),
            );
        }
    }

    fn place_ty(&self, name: &str, fields: &[String]) -> Option<IrTy> {
        let mut ty = lookup_local_ty(&self.scopes, name)?;
        for field in fields {
            while let IrTy::Ref { inner, .. } = ty {
                ty = *inner;
            }
            let IrTy::Named(struct_name) = ty else {
                return None;
            };
            ty = self
                .ty_ctx
                .struct_fields
                .get(&struct_name)?
                .get(field)?
                .clone();
        }
        while let IrTy::Ref { inner, .. } = ty {
            ty = *inner;
        }
        Some(ty)
    }

    fn type_mismatch(&mut self, target: &IrTy, span: Span) {
        let hint = match target {
            IrTy::Handle(_) => {
                "Hint: pass a Handle<T> parameter or keep the Handle<T> returned by 'slab_acquire' or 'reactor_submit_io'."
            }
            IrTy::Ref { is_mut: true, .. } => {
                "Hint: pass the matching '&mut T' parameter. Do not rebuild the referent."
            }
            IrTy::Ref { is_mut: false, .. } => {
                "Hint: pass the matching '&T' parameter. Do not rebuild the referent."
            }
            _ if self.env().is_aggregate(target) => {
                "Hint: build the target value field by field or element by element. If a leading 'None' gives the type, add a type annotation to the 'let'."
            }
            _ => {
                "Hint: do not assign an aggregate value to a scalar type. Read a field, index, or payload, or wrap the value only when the target is 'Option' or 'Result'."
            }
        };
        self.diag(
            crate::catalog::DIAG_IR_TYPE_MISMATCH,
            span,
            format!(
                "This value does not have the type {target:?}. An aggregate type converts only to the same type. {hint}"
            ),
        );
    }

    fn assign(&mut self, target: Option<&IrTy>, op: AssignOp, value: &Expr) {
        let Some(bin_op) = op.to_bin_op() else {
            self.expr(value, target);
            return;
        };
        self.expr(value, None);
        let Some(target) = target else {
            return;
        };
        // A compound operator takes no aggregate operand.
        let env = self.env();
        if env.is_aggregate(target) || env.source_ty(value).is_some_and(|t| env.is_aggregate(&t)) {
            self.type_mismatch(target, value.span());
            return;
        }
        let value_ty = self.ty(value);
        if rejects_bool(bin_op) {
            self.bool_operands(op.as_str(), [target, &value_ty], value.span());
        }
        if rejects_float(bin_op) {
            self.binary_operands(op.as_str(), [target, &value_ty], value.span());
        } else if is_ir_float(&value_ty)
            && self.ty_ctx.has_int_repr(target)
            && !operator_reports_float(value)
        {
            self.float_to_int(&value_ty, target, value.span());
        }
        if matches!(bin_op, BinOp::Div | BinOp::Rem) && is_ir_int(target) && is_ir_int(&value_ty) {
            let lit = scoped_literal_expr(value, &self.scopes);
            let w = crate::backend_common::arith_int_ty(target, false, &value_ty, lit);
            self.arith_operand(IntVal::of_ty(target.clone()), false, &w, value.span());
            let v = self.env().int_val(value);
            self.arith_operand(v, lit, &w, value.span());
        }
        let bit_literal = matches!(bin_op, BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor)
            && is_ir_int(&value_ty)
            && is_int_literal_expr(value);
        let value_can_widen = matches!(
            bin_op,
            BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::BitOr | BinOp::BitXor
        );
        let fault = if bit_literal {
            literal_operand(value, target)
        } else if value_can_widen {
            self.env().narrowing(value, target)
        } else {
            None
        };
        if let Some(fault) = fault {
            self.narrowing(fault, value.span());
        }
    }

    /// Walks a block. The tail expression flows into `tail_ty`.
    /// Returns the value of the tail, as `tail_val` gives it.
    fn block(&mut self, stmts: &[Stmt], tail_ty: Option<&IrTy>) -> Option<ArmValue> {
        self.push_scope(BTreeMap::new(), BTreeMap::new());
        let tail_idx = stmts.len().checked_sub(1);
        let mut value = None;
        for (i, st) in stmts.iter().enumerate() {
            match st {
                Stmt::Expr(e) if Some(i) == tail_idx => {
                    self.expr(e, tail_ty);
                    value = self.tail_val(e);
                }
                _ => self.stmt(st, stmts.get(i + 1..).unwrap_or_default()),
            }
        }
        self.pop_scope();
        value
    }

    /// Walks `st`. `rest` is the part of the block that follows it.
    fn stmt(&mut self, st: &Stmt, rest: &[Stmt]) {
        match st {
            Stmt::Let {
                name, ty, value, ..
            } => {
                let declared = ty.as_ref().map(IrTy::from_surface);
                self.expr(value, declared.as_ref());
                let (binding_ty, binding) = match declared {
                    Some(declared) => (declared, None),
                    None => {
                        let inferred = self.ty(value);
                        let binding = self.env().let_binding(name, value, &inferred, rest);
                        (inferred, binding)
                    }
                };
                if let Some(scope) = self.scopes.last_mut() {
                    scope.insert(name.clone(), binding_ty);
                }
                if let Some(bindings) = self.bindings.last_mut() {
                    match binding {
                        Some(binding) => bindings.insert(name.clone(), binding),
                        None => bindings.remove(name),
                    };
                }
            }
            Stmt::Assign {
                name,
                fields,
                op,
                value,
                ..
            } => {
                let target = self.place_ty(name, fields);
                self.assign(target.as_ref(), *op, value);
            }
            Stmt::IndexAssign {
                name,
                fields,
                index,
                op,
                value,
                ..
            } => {
                self.index(index);
                let elem_ty = match self.place_ty(name, fields) {
                    Some(IrTy::Array(elem_ty, _)) => Some(*elem_ty),
                    _ => None,
                };
                self.assign(elem_ty.as_ref(), *op, value);
            }
            Stmt::While { cond, body, .. } => {
                self.condition("'while' condition", cond);
                let _ = self.block(body, None);
            }
            Stmt::ForRange {
                var,
                start,
                end,
                body,
                ..
            } => {
                let (loop_ty, literal) =
                    for_loop_var(var, start, end, body, &self.scopes, self.ty_ctx);
                self.expr(start, Some(&loop_ty));
                self.expr(end, Some(&loop_ty));
                let changed = body_changes(body, var);
                let binding = self
                    .env()
                    .for_binding(start, end, &loop_ty, literal, changed);
                let mut scope = BTreeMap::new();
                crate::backend_common::bind_for_var(&mut scope, var, loop_ty, literal);
                self.push_scope(scope, BTreeMap::from([(var.clone(), binding)]));
                let _ = self.block(body, None);
                self.pop_scope();
            }
            Stmt::Return { value, .. } => {
                if let Some(e) = value {
                    let ret_ty: &'a IrTy = self.ret_ty;
                    self.expr(e, Some(ret_ty));
                }
            }
            Stmt::Break(_) | Stmt::Continue(_) => {}
            Stmt::Expr(e) => self.expr(e, None),
        }
    }

    /// Walks `e`. The value of `e` flows into `expected` when it is `Some`.
    fn expr(&mut self, e: &Expr, expected: Option<&IrTy>) {
        match e {
            Expr::Int(..) | Expr::Bool(..) | Expr::Str(..) | Expr::Ident(..) => {}
            Expr::Call {
                callee, args, span, ..
            } => {
                for (i, a) in args.iter().enumerate() {
                    let arg_ty = self.call_arg_ty(callee, args.len(), i, expected);
                    self.expr(a, arg_ty.as_ref());
                }
                if !self.ty_ctx.fn_sigs.contains_key(callee)
                    && !self.ty_ctx.extern_rets.contains_key(callee)
                    && let Some(b) = crate::backend_common::int_builtin(callee)
                {
                    self.int_builtin_args(&b, callee, args, *span);
                }
            }
            Expr::MethodCall { receiver, args, .. } => {
                self.expr(receiver, None);
                for a in args {
                    self.expr(a, None);
                }
            }
            Expr::Field { target, .. } | Expr::Borrow { target, .. } => self.expr(target, None),
            Expr::Try(inner, span) => {
                self.expr(inner, None);
                let ret_ty: &'a IrTy = self.ret_ty;
                if let (IrTy::Result(_, err_ty), IrTy::Result(_, ret_err)) =
                    (self.ty(inner), ret_ty)
                {
                    if is_ir_float(&err_ty) && self.ty_ctx.has_int_repr(ret_err) {
                        self.float_to_int(&err_ty, ret_err, *span);
                    } else if matches!(*err_ty, IrTy::Bool) && is_ir_int(ret_err) {
                        self.bool_to_int(ret_err, *span);
                    }
                }
                if let IrTy::Result(_, ret_err) = ret_ty
                    && let Some(IrTy::Result(_, err_ty)) = self.env().value_ty(inner)
                    && !self.env().flows(&err_ty, ret_err)
                {
                    self.type_mismatch(ret_err, *span);
                    return;
                }
                if let IrTy::Result(_, ret_err) = ret_ty
                    && let Some(fault) = self.env().try_narrowing(inner, ret_err)
                {
                    self.narrowing(fault, *span);
                }
            }
            Expr::Index { target, index, .. } => {
                self.expr(target, None);
                self.index(index);
            }
            Expr::ArrayLit(elems, _) => {
                let elem_ty = match expected {
                    Some(IrTy::Array(elem_ty, _)) => Some((**elem_ty).clone()),
                    _ => elems.first().and_then(|first| {
                        let own = self.ty(first);
                        (!guessed_from_none(first, &own)).then_some(own)
                    }),
                };
                for el in elems {
                    self.expr(el, elem_ty.as_ref());
                }
            }
            Expr::ArrayRepeat { value, .. } => {
                let elem_ty = match expected {
                    Some(IrTy::Array(elem_ty, _)) => Some(elem_ty.as_ref()),
                    _ => None,
                };
                self.expr(value, elem_ty);
            }
            Expr::StructLit { name, fields, .. } => {
                let ty_ctx: &'a IrTypeCtx = self.ty_ctx;
                let field_tys = ty_ctx.struct_fields.get(name);
                for (field, value) in fields {
                    self.expr(value, field_tys.and_then(|m| m.get(field)));
                }
            }
            Expr::Bin { op, lhs, rhs, span } => {
                self.expr(lhs, None);
                self.expr(rhs, None);
                let (lhs_ty, rhs_ty) = (self.ty(lhs), self.ty(rhs));
                if rejects_bool(*op) {
                    self.bool_operands(op.as_str(), [&lhs_ty, &rhs_ty], *span);
                }
                if rejects_float(*op) {
                    self.binary_operands(op.as_str(), [&lhs_ty, &rhs_ty], *span);
                }
                if matches!(
                    op,
                    BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem
                ) {
                    self.arith_operands(lhs, rhs, &lhs_ty, &rhs_ty, *span);
                }
                if matches!(op, BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor) {
                    self.bit_operands(lhs, rhs, &lhs_ty, &rhs_ty);
                }
                if !rejects_float(*op) {
                    if is_ir_float(&lhs_ty) && is_ir_int(&rhs_ty) {
                        self.int_to_float(rhs, &lhs_ty);
                    } else if is_ir_float(&rhs_ty) && is_ir_int(&lhs_ty) {
                        self.int_to_float(lhs, &rhs_ty);
                    }
                }
            }
            Expr::Unary { op, expr, span } => {
                self.expr(expr, None);
                let operand_ty = self.ty(expr);
                match op {
                    UnOp::Not | UnOp::BitNot if is_ir_float(&operand_ty) => {
                        self.float_op(op.as_str(), &operand_ty, *span);
                    }
                    UnOp::Neg | UnOp::BitNot if matches!(operand_ty, IrTy::Bool) => {
                        self.diag(
                            crate::catalog::DIAG_IR_BOOL_TO_INT,
                            *span,
                            format!(
                                "Operator '{}' does not accept a Bool operand. Use 'if' to select an integer value.",
                                op.as_str()
                            ),
                        );
                    }
                    UnOp::Neg
                        if self.env().int_val(expr).is_some_and(|v| {
                            v.ty.is_some() && !is_signed_ir_int(&operand_ty) && v.lo >= 0
                        }) =>
                    {
                        self.diag(
                            crate::catalog::DIAG_IR_INT_NARROW,
                            *span,
                            format!(
                                "Unary '-' needs a signed operand; {operand_ty:?} is unsigned. Convert it first, for example with try_i64(x)."
                            ),
                        );
                    }
                    UnOp::Not | UnOp::BitNot | UnOp::Neg => {}
                }
            }
            Expr::If {
                cond,
                then_body,
                else_body,
                ..
            } => {
                self.condition("'if' condition", cond);
                let result_ty = if else_body.is_empty() {
                    None
                } else {
                    self.result_ty(e, expected)
                };
                let then_val = self.block(then_body, result_ty.as_ref());
                let else_val = self.block(else_body, result_ty.as_ref());
                if !else_body.is_empty() {
                    self.record_arm_val(e, [then_val, else_val]);
                }
                return;
            }
            Expr::Loop { body, .. } => {
                let _ = self.block(body, None);
            }
            Expr::Match {
                scrutinee, arms, ..
            } => {
                self.condition("'match' scrutinee", scrutinee);
                let result_ty = self.result_ty(e, expected);
                let arm_vals = self.arms(scrutinee, arms, result_ty.as_ref());
                self.record_arm_val(e, arm_vals);
                return;
            }
        }
        if let Some(target) = expected
            && let Some(source) = self.env().source_ty(e)
            && !self.env().flows(&source, target)
        {
            self.type_mismatch(target, e.span());
            return;
        }
        if let Some(target) = expected
            && self.ty_ctx.has_int_repr(target)
            && !operator_reports_float(e)
        {
            let value_ty = self.ty(e);
            if is_ir_float(&value_ty) {
                self.float_to_int(&value_ty, target, e.span());
            }
        }
        let operator_reports_bool = matches!(e, Expr::Bin { op, .. } if rejects_bool(*op))
            || matches!(
                e,
                Expr::Unary {
                    op: UnOp::Neg | UnOp::BitNot,
                    ..
                }
            );
        if let Some(target) = expected
            && is_ir_int(target)
            && !operator_reports_bool
            && matches!(self.ty(e), IrTy::Bool)
        {
            self.bool_to_int(target, e.span());
        }
        if let Some(target) = expected
            && let Some(fault) = self.env().narrowing(e, target)
        {
            self.narrowing(fault, e.span());
        }
        if let Some(target) = expected
            && is_ir_float(target)
            && is_ir_int(&self.ty(e))
        {
            self.int_to_float(e, target);
        }
    }

    /// Records the type of an `if` or `match`, and returns the type that each
    /// branch value flows into, as the C11 backend selects it.
    fn result_ty(&mut self, e: &Expr, expected: Option<&IrTy>) -> Option<IrTy> {
        let own = self.ty(e);
        self.arm_tys.insert(span_key(e.span()), own.clone());
        let ty = expected
            .filter(|t| !matches!(t, IrTy::Unit))
            .cloned()
            .or_else(|| (!guessed_from_none(e, &own)).then_some(own));
        ty.filter(|t| !matches!(t, IrTy::Unit))
    }

    fn arms(
        &mut self,
        scrutinee: &Expr,
        arms: &[MatchArm],
        result_ty: Option<&IrTy>,
    ) -> Vec<Option<ArmValue>> {
        let scrutinee_ty = self.ty(scrutinee);
        let mut values = Vec::with_capacity(arms.len());
        for arm in arms {
            let mut scope = BTreeMap::new();
            let mut facts = BTreeMap::new();
            if let Some(binding) = &arm.binding {
                let binding_ty = arm_binding_ty(&scrutinee_ty, &arm.pat, self.ty_ctx);
                if let Some(fact) = self.env().arm_binding(scrutinee, &arm.pat, &binding_ty) {
                    facts.insert(binding.clone(), fact);
                }
                scope.insert(binding.clone(), binding_ty);
            }
            self.push_scope(scope, facts);
            self.expr(&arm.expr, result_ty);
            values.push(self.tail_val(&arm.expr));
            self.pop_scope();
        }
        values
    }

    /// The type that argument `idx` of a call to `callee` flows into.
    fn call_arg_ty(
        &self,
        callee: &str,
        arity: usize,
        idx: usize,
        expected: Option<&IrTy>,
    ) -> Option<IrTy> {
        match (callee, arity, expected) {
            ("Some", 1, Some(IrTy::Option(inner))) => Some((**inner).clone()),
            ("Ok", 1, Some(IrTy::Result(ok, _))) => Some((**ok).clone()),
            ("Err", 1, Some(IrTy::Result(_, err))) => Some((**err).clone()),
            ("Some" | "Ok" | "Err", 1, _) => None,
            ("handle_new" | "Handle::new", 2, _) => Some(IrTy::U32),
            ("ct_eq", 2, _) => Some(IrTy::U64),
            _ => {
                if let Some(payload) = self.ty_ctx.tagged_variant_payloads.get(callee) {
                    return (idx == 0).then(|| payload.clone());
                }
                if let Some((en, var)) = callee.split_once("::")
                    && self
                        .ty_ctx
                        .tagged_variants
                        .get(var)
                        .is_some_and(|owner| owner == en)
                    && let Some(payload) = self.ty_ctx.tagged_variant_payloads.get(var)
                {
                    return (idx == 0).then(|| payload.clone());
                }
                let (params, _) = self.ty_ctx.fn_sigs.get(callee)?;
                params.get(idx).map(|(param_ty, _)| param_ty.clone())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::check_source;

    fn diag_codes(name: &str, src: &str) -> Vec<String> {
        check_source(&format!("{name}.sn"), src)
            .err()
            .unwrap_or_default()
            .into_iter()
            .map(|d| d.code)
            .collect()
    }

    #[test]
    fn qualified_tagged_variant_enforces_float_and_bool_payload_checks() {
        let float_src = "pub enum Shape {
    Empty,
    Circle(I32),
}
pub fn f(x: F64) -> I32 ! {} {
    let s = Shape::Circle(x)
    0
}
";
        assert_eq!(
            diag_codes("qual_float", float_src),
            vec!["IR_FLOAT_TO_INT".to_owned()]
        );

        let bool_src = "pub enum Shape {
    Empty,
    Circle(I32),
}
pub fn f(ok: Bool) -> I32 ! {} {
    let s = Shape::Circle(ok)
    0
}
";
        assert_eq!(
            diag_codes("qual_bool", bool_src),
            vec!["IR_BOOL_TO_INT".to_owned()]
        );
    }

    #[test]
    fn unary_neg_and_try_bool_error_emit_bool_to_int() {
        let neg_src = "pub fn f(ok: Bool) -> I32 ! {} {
    -ok
}
";
        assert_eq!(
            diag_codes("unary_neg_bool", neg_src),
            vec!["IR_BOOL_TO_INT".to_owned()]
        );

        let try_src = "fn step(ok: Bool) -> Result<I32, Bool> ! {} {
    if ok {
        Ok(1)
    } else {
        Err(ok)
    }
}
pub fn f(ok: Bool) -> Result<I32, I32> ! {} {
    let v: I32 = step(ok)?
    Ok(v)
}
";
        assert_eq!(
            diag_codes("try_bool_err", try_src),
            vec!["IR_BOOL_TO_INT".to_owned()]
        );
    }
}
