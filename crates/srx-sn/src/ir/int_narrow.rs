//! Integer narrowing checks: `IR_INT_NARROW` and `IR_INT_RANGE`.
//!
//! `specs/sn.md` permits zero implicit coercions except integer-to-float.
//! The C11 backend lowers an integer value that flows into a narrower or
//! differently signed integer type through a raw C cast, which silently
//! reduces the value modulo `2^N`. The wasm backend wraps non-literal values
//! the same way, but it stores an out-of-range literal unchanged, so the two
//! backends disagree. `FloatCheck` calls this module at each value sink:
//!
//! * `IR_INT_RANGE` (error): a value that comes from integer literals and is
//!   out of the range of the target type (for example `300` into `U8`). The
//!   value is wrong in every backend, so no backend sees this form.
//! * `IR_INT_NARROW` (error): a value whose range comes from an integer
//!   type that the target type cannot hold (for example `U64` into `U8`, or
//!   `I64` into `U64`). No backend wraps such a value.
//!
//! The pass tracks a value range, not only a type. A mask with a
//! non-negative operand (`x & 255`), a remainder or a quotient by a positive
//! literal, and a right shift by a literal reduce the range, so these forms
//! are the explicit way to narrow a value. Arithmetic wraps in the type of
//! its operands, and a literal operand takes the type of the other operand.
//!
//! The pass reports only values with an exact type: a parameter, an annotated
//! `let`, a `const`, a function or `extern fn` result, a `Handle` accessor, a
//! `let` of literals (`U64` or `I64`, as both backends store it), an array,
//! `if`, `match`, `Some`, `Ok`, `Err`, or enum variant value built from these,
//! and fields, elements, `match` bindings, and `?` payloads of all of them. A
//! value or part that the IR type inference only guesses (the `Err` side of
//! `Ok(x)`, another method call) is not checked.

use super::int_range::{IntVal, bin_val, int_bounds};
use super::{
    IrTy, IrTypeCtx, SpanKey, collect_mutated_roots_stmts, infer_ir_expr_ty, is_ir_int, span_key,
};
use crate::backend_common::{IntBuiltin, is_int_literal_expr, scoped_literal_expr};
use crate::frontend::{BinOp, Expr, Stmt, UnOp};
use std::collections::{BTreeMap, BTreeSet};

/// What the pass knows about a local binding beyond its scope type.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Binding {
    /// The scope type is a guess of the IR type inference.
    Inexact,
    /// The declared type, where it differs from the scope type. `Unit` marks a
    /// part that the IR type inference only guesses.
    Known(IrTy),
    /// The value range of a `for` variable.
    Range(IntVal),
    /// The value range of a `let` of literals that the function does not change.
    Literal(IntVal),
}

/// The value of one `if` or `match` arm, or of the whole expression.
#[derive(Clone, Debug)]
pub(super) struct ArmValue {
    pub(super) int: Option<IntVal>,
    /// The type as `Env::value_ty` gives it.
    pub(super) known: Option<IrTy>,
    /// The arm value comes only from literals.
    pub(super) literal: bool,
}

/// The scopes of one function body, as `FloatCheck` walks them.
/// `bindings[i]` holds extra facts for the names in `scopes[i]`.
pub(super) struct Env<'a> {
    pub(super) scopes: &'a [BTreeMap<String, IrTy>],
    pub(super) bindings: &'a [BTreeMap<String, Binding>],
    pub(super) ty_ctx: &'a IrTypeCtx,
    /// The value of each walked `if` and `match`, keyed by its span.
    pub(super) arm_vals: &'a BTreeMap<SpanKey, ArmValue>,
}

impl Env<'_> {
    fn local(&self, name: &str) -> Option<(&IrTy, Option<&Binding>)> {
        self.scopes.iter().enumerate().rev().find_map(|(i, scope)| {
            let ty = scope.get(name)?;
            Some((ty, self.bindings.get(i).and_then(|b| b.get(name))))
        })
    }

    /// The type of `e` when it comes from a declaration, not from a guess.
    fn exact_ty(&self, e: &Expr) -> Option<IrTy> {
        self.declared_ty(e).filter(|t| *t != IrTy::Unit)
    }

    /// `exact_ty`, or the scope type of a value that comes only from literals,
    /// which both backends store.
    pub(super) fn value_ty(&self, e: &Expr) -> Option<IrTy> {
        if self.is_literal_value(e) {
            Some(infer_ir_expr_ty(e, self.scopes, self.ty_ctx))
        } else {
            self.exact_ty(e)
        }
    }

    /// `exact_ty` with `Unit` for a guessed part. The match has no catch-all
    /// arm: a value of an unknown type skips the narrowing check.
    fn declared_ty(&self, e: &Expr) -> Option<IrTy> {
        match e {
            Expr::Int(..) | Expr::Loop { .. } => None,
            Expr::Bool(..) => Some(IrTy::Bool),
            Expr::Str(..) => Some(IrTy::Str),
            Expr::Ident(name, _) => match self.local(name) {
                Some((ty, None)) => Some(ty.clone()),
                Some((_, Some(Binding::Known(ty)))) => Some(ty.clone()),
                Some((_, Some(Binding::Range(v) | Binding::Literal(v)))) => v.ty.clone(),
                Some((_, Some(Binding::Inexact))) => None,
                None if name == "None" => Some(IrTy::Option(Box::new(IrTy::Unit))),
                None => self.ty_ctx.consts_ty.get(name).cloned().or_else(|| {
                    let en = self.ty_ctx.tagged_variants.get(name)?;
                    Some(IrTy::Named(en.clone()))
                }),
            },
            Expr::Field { target, name, .. } => match strip_refs(self.exact_ty(target)?) {
                IrTy::Named(struct_name) => self
                    .ty_ctx
                    .struct_fields
                    .get(&struct_name)?
                    .get(name)
                    .cloned(),
                IrTy::Str | IrTy::Bytes if name == "len" => Some(IrTy::U32),
                _ => None,
            },
            Expr::Index { target, .. } => match strip_refs(self.exact_ty(target)?) {
                IrTy::Array(elem, _) => Some(*elem),
                _ => None,
            },
            Expr::Call { callee, args, .. } => self.call_ty(callee, args),
            // Only the `Handle` accessors are methods.
            Expr::MethodCall {
                receiver, method, ..
            } => {
                let recv = strip_refs(infer_ir_expr_ty(receiver, self.scopes, self.ty_ctx));
                match method.as_str() {
                    _ if !matches!(recv, IrTy::Handle(_)) => None,
                    "index" | "generation" => Some(IrTy::U32),
                    "is_valid" => Some(IrTy::Bool),
                    _ => None,
                }
            }
            // The first element gives the array its type.
            Expr::ArrayLit(elems, _) => Some(IrTy::Array(
                Box::new(self.value_ty(elems.first()?)?),
                elems.len(),
            )),
            Expr::ArrayRepeat { value, len, .. } => {
                Some(IrTy::Array(Box::new(self.value_ty(value)?), *len))
            }
            Expr::StructLit { name, .. } => Some(IrTy::Named(name.clone())),
            Expr::Borrow { is_mut, target, .. } => Some(IrTy::Ref {
                is_mut: *is_mut,
                inner: Box::new(self.exact_ty(target)?),
            }),
            Expr::Try(inner, _) => match self.exact_ty(inner)? {
                IrTy::Result(ok, _) | IrTy::Option(ok) => Some(*ok),
                _ => None,
            },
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
            Expr::Unary { op: UnOp::Not, .. } => Some(IrTy::Bool),
            Expr::Bin { .. } | Expr::Unary { .. } => self.int_val(e)?.ty,
            Expr::If { .. } | Expr::Match { .. } => {
                self.arm_vals.get(&span_key(e.span()))?.known.clone()
            }
        }
    }

    fn call_ty(&self, callee: &str, args: &[Expr]) -> Option<IrTy> {
        match (callee, args) {
            ("ct_eq", _) => return Some(IrTy::Bool),
            ("handle_new" | "Handle::new", _) => {
                return Some(IrTy::Handle(Box::new(IrTy::U64)));
            }
            ("Some", [v]) => return Some(IrTy::Option(Box::new(self.value_ty(v)?))),
            // The other side of `Ok` and `Err` is a guess.
            ("Ok", [v]) => {
                let ok = Box::new(self.value_ty(v)?);
                return Some(IrTy::Result(ok, Box::new(IrTy::Unit)));
            }
            ("Err", [v]) => {
                let err = Box::new(self.value_ty(v)?);
                return Some(IrTy::Result(Box::new(IrTy::Unit), err));
            }
            _ => {}
        }
        if let Some(ret) = self
            .ty_ctx
            .fn_rets
            .get(callee)
            .or_else(|| self.ty_ctx.extern_rets.get(callee))
        {
            return Some(ret.clone());
        }
        let variant = callee.split_once("::").map_or(callee, |(_, v)| v);
        if let Some(en) = self.ty_ctx.tagged_variants.get(variant) {
            return Some(IrTy::Named(en.clone()));
        }
        match (crate::backend_common::int_builtin(callee)?, args) {
            (IntBuiltin::Wrap(_), [l, r]) => {
                let lv = self.int_val(l)?;
                let rv = self.int_val(r)?;
                match (lv.ty, rv.ty) {
                    (Some(a), Some(b)) => Some(crate::backend_common::int_join_ty(&a, &b)),
                    (Some(a), None) | (None, Some(a)) => Some(a),
                    (None, None) => None,
                }
            }
            (IntBuiltin::AsWrap(t) | IntBuiltin::AsFloat(t), _) => Some(t),
            (IntBuiltin::Try(t), _) => Some(IrTy::Option(Box::new(t))),
            _ => None,
        }
    }

    pub(super) fn int_val(&self, e: &Expr) -> Option<IntVal> {
        match e {
            Expr::Int(n, _) => Some(IntVal::range((*n).into(), (*n).into())),
            Expr::Ident(name, _) => match self.local(name) {
                Some((_, Some(Binding::Range(v) | Binding::Literal(v)))) => Some(v.clone()),
                _ => IntVal::of_ty(self.exact_ty(e)?),
            },
            Expr::Unary { op, expr, .. } => {
                let inner = self.int_val(expr)?;
                let typed = inner.ty.clone().and_then(IntVal::of_ty);
                match (op, typed) {
                    (UnOp::Neg, None) => Some(IntVal::range(
                        inner.hi.checked_neg()?,
                        inner.lo.checked_neg()?,
                    )),
                    // The negation of a signed value has its type. The pass does not
                    // check the negation of an unsigned value.
                    (UnOp::Neg, Some(t)) if t.lo < 0 => Some(t),
                    (UnOp::BitNot, Some(t)) => Some(t),
                    (UnOp::Neg | UnOp::BitNot | UnOp::Not, _) => None,
                }
            }
            Expr::Bin { op, lhs, rhs, .. } => match op {
                BinOp::Add
                | BinOp::Sub
                | BinOp::Mul
                | BinOp::Div
                | BinOp::Rem
                | BinOp::BitAnd
                | BinOp::BitOr
                | BinOp::BitXor
                | BinOp::Shl
                | BinOp::Shr => {
                    let (l, r) = (self.operand_val(lhs), self.operand_val(rhs));
                    match (&l, &r) {
                        (Some(known), None) => self.beside_unknown(*op, known, rhs),
                        // A shift has the type of its left operand.
                        (None, Some(known)) if !matches!(op, BinOp::Shl | BinOp::Shr) => {
                            self.beside_unknown(*op, known, lhs)
                        }
                        _ => bin_val(*op, l, r),
                    }
                }
                BinOp::Eq
                | BinOp::Ne
                | BinOp::Lt
                | BinOp::Le
                | BinOp::Gt
                | BinOp::Ge
                | BinOp::And
                | BinOp::Or => None,
            },
            // The `Handle` accessors are the methods that the IR knows the type of.
            Expr::MethodCall {
                receiver, method, ..
            } => {
                let recv = strip_refs(infer_ir_expr_ty(receiver, self.scopes, self.ty_ctx));
                (matches!(recv, IrTy::Handle(_))
                    && matches!(method.as_str(), "index" | "generation"))
                .then(|| IntVal::of_ty(IrTy::U32))
                .flatten()
            }
            Expr::Field { .. } | Expr::Index { .. } | Expr::Call { .. } | Expr::Try(..) => {
                IntVal::of_ty(self.exact_ty(e)?)
            }
            // Each `if` and `match` branch value is checked at its own sink.
            // The whole value matters when an operator or a `let` reads it.
            Expr::If { .. } | Expr::Match { .. } => {
                self.arm_vals.get(&span_key(e.span()))?.int.clone()
            }
            Expr::Loop { .. }
            | Expr::Bool(..)
            | Expr::Str(..)
            | Expr::Borrow { .. }
            | Expr::ArrayLit(..)
            | Expr::ArrayRepeat { .. }
            | Expr::StructLit { .. } => None,
        }
    }

    /// The value of an operand. A literal-only `if` or `match` has no value at
    /// its own sink, but an operator reads each of its branch values.
    pub(super) fn operand_val(&self, e: &Expr) -> Option<IntVal> {
        self.int_val(e).or_else(|| {
            is_int_literal_expr(e)
                .then(|| self.literal_range(e))
                .flatten()
        })
    }

    /// The value of `op` on `known` and on `other`, an integer operand whose
    /// range the pass does not know, such as `~3` or an `if`. The result has
    /// at least the type of `known`.
    fn beside_unknown(&self, op: BinOp, known: &IntVal, other: &Expr) -> Option<IntVal> {
        if !is_ir_int(&infer_ir_expr_ty(other, self.scopes, self.ty_ctx)) {
            return None;
        }
        let ty = known.ty.clone()?;
        if op == BinOp::BitAnd && known.lo >= 0 {
            return Some(IntVal {
                lo: 0,
                hi: known.hi,
                ty: Some(ty),
            });
        }
        IntVal::of_ty(ty)
    }

    /// The fact for an unannotated `let` of `name` whose scope type is
    /// `scope_ty`. `rest` is the part of the block that follows the `let`.
    pub(super) fn let_binding(
        &self,
        name: &str,
        value: &Expr,
        scope_ty: &IrTy,
        rest: &[Stmt],
    ) -> Option<Binding> {
        if self.is_literal_value(value) {
            // Both backends keep the value in the scope type, so the scope type
            // is exact. A value that never changes also keeps its range.
            if !is_ir_int(scope_ty) {
                return None;
            }
            let mut mutated = BTreeSet::new();
            collect_mutated_roots_stmts(rest, &mut mutated);
            if mutated.contains(name) {
                return None;
            }
            let range = self.literal_range(value)?;
            return Some(Binding::Literal(IntVal {
                ty: Some(scope_ty.clone()),
                ..range
            }));
        }
        // The IR can guess an integer for an aggregate, as for `None`.
        match self.exact_ty(value) {
            Some(ty) if !is_ir_int(&ty) || !is_ir_int(scope_ty) => {
                return (ty != *scope_ty).then_some(Binding::Known(ty));
            }
            None if !is_ir_int(scope_ty) => return Some(Binding::Inexact),
            _ => {}
        }
        let exact = self
            .int_val(value)
            .is_some_and(|v| v.ty.as_ref() == Some(scope_ty));
        (!exact).then_some(Binding::Inexact)
    }

    /// Whether the arm value `e` comes only from literals, also through an `if`
    /// or `match` in the arm.
    pub(super) fn is_literal_arm(&self, e: &Expr) -> bool {
        match e {
            Expr::If { .. } | Expr::Match { .. } => self
                .arm_vals
                .get(&span_key(e.span()))
                .is_some_and(|v| v.literal),
            _ => self.is_literal_value(e),
        }
    }

    /// Whether the value of `e` comes only from integer literals: directly,
    /// through a `let` of literals, or inside an array, `Some`, `Ok`, or `Err`.
    fn is_literal_value(&self, e: &Expr) -> bool {
        match e {
            // A `for` variable with literal bounds has no type of its own.
            Expr::Ident(name, _) => match self.local(name) {
                Some((_, Some(Binding::Literal(_)))) => true,
                Some((_, Some(Binding::Range(v)))) => v.is_literal(),
                _ => false,
            },
            Expr::Unary { expr, .. } => self.is_literal_value(expr),
            Expr::Bin { lhs, rhs, .. } => self.is_literal_value(lhs) && self.is_literal_value(rhs),
            // The first element gives the array its type.
            Expr::ArrayLit(elems, _) => elems.first().is_some_and(|x| self.is_literal_value(x)),
            Expr::ArrayRepeat { value, .. } => self.is_literal_value(value),
            Expr::Call { callee, args, .. } => {
                matches!(callee.as_str(), "Some" | "Ok" | "Err")
                    && args.iter().all(|a| self.is_literal_value(a))
            }
            _ => is_int_literal_expr(e),
        }
    }

    /// The range of an integer value that comes only from literals.
    fn literal_range(&self, e: &Expr) -> Option<IntVal> {
        let tail = |b: &[Stmt]| match b.last() {
            Some(Stmt::Expr(t)) => self.literal_range(t),
            _ => None,
        };
        let hull = |a: IntVal, b: IntVal| IntVal::range(a.lo.min(b.lo), a.hi.max(b.hi));
        match e {
            Expr::If {
                then_body,
                else_body,
                ..
            } => Some(hull(tail(then_body)?, tail(else_body)?)),
            Expr::Match { arms, .. } => arms
                .iter()
                .map(|a| self.literal_range(&a.expr))
                .collect::<Option<Vec<_>>>()?
                .into_iter()
                .reduce(hull),
            Expr::Bin { op, lhs, rhs, .. } => {
                bin_val(*op, self.literal_range(lhs), self.literal_range(rhs))
            }
            _ => self.int_val(e),
        }
    }

    /// The fact for the variable of `for _ in start..end`, which has the type
    /// `ty`. A `literal` variable keeps only the range of its bounds. A variable
    /// that the body changes can hold each value of its type.
    pub(super) fn for_binding(
        &self,
        start: &Expr,
        end: &Expr,
        ty: &IrTy,
        literal: bool,
        changed: bool,
    ) -> Binding {
        let Some(full) = IntVal::of_ty(ty.clone()) else {
            return Binding::Inexact;
        };
        if changed {
            return Binding::Range(full);
        }
        let (Some(s), Some(e)) = (self.operand_val(start), self.operand_val(end)) else {
            return if literal {
                Binding::Inexact
            } else {
                Binding::Range(full)
            };
        };
        let lo = s.lo.clamp(full.lo, full.hi);
        let range = IntVal::range(lo, e.hi.saturating_sub(1).clamp(lo, full.hi));
        Binding::Range(if literal {
            range
        } else {
            IntVal {
                ty: full.ty,
                ..range
            }
        })
    }

    /// The fact for the binding of a `match` arm of `scrutinee` with the pattern
    /// `pat`, which has the type `scope_ty` in the arm scope.
    pub(super) fn arm_binding(
        &self,
        scrutinee: &Expr,
        pat: &str,
        scope_ty: &IrTy,
    ) -> Option<Binding> {
        // A variant declares the type of its payload.
        if self.is_literal_value(scrutinee) || self.ty_ctx.tagged_variant_payloads.contains_key(pat)
        {
            return None;
        }
        let payload = match (self.exact_ty(scrutinee).map(strip_refs), pat) {
            (Some(IrTy::Option(t)), "Some")
            | (Some(IrTy::Result(t, _)), "Ok")
            | (Some(IrTy::Result(_, t)), "Err")
                if *t != IrTy::Unit =>
            {
                *t
            }
            _ => return Some(Binding::Inexact),
        };
        (payload != *scope_ty).then_some(Binding::Known(payload))
    }

    /// The narrowing fault when the value of `e` can be out of the range of
    /// the integer type `target`.
    pub(super) fn narrowing(&self, e: &Expr, target: &IrTy) -> Option<Narrowing> {
        let (tlo, thi) = int_bounds(target)?;
        // `~k` takes the width of its sink, so `k` must fit that width.
        if let Expr::Unary {
            op: UnOp::BitNot,
            expr: inner,
            ..
        } = e
            && scoped_literal_expr(e, self.scopes)
        {
            // `inner` can hold a `for` variable; its range must then fit.
            return if is_int_literal_expr(e) {
                literal_operand(e, target)
            } else {
                self.narrowing(inner, target)
            };
        }
        let v = self.int_val(e)?;
        if v.lo >= tlo && v.hi <= thi {
            return None;
        }
        Some(match &v.ty {
            Some(from) => Narrowing::Narrow(narrow_message(from, target)),
            None if v.lo == v.hi => Narrowing::Range(format!(
                "Integer value {} is out of the range of {target:?} ({tlo}..={thi}). Use a value in range or a wider target type.",
                v.lo
            )),
            None => Narrowing::Range(format!(
                "Integer value range {}..={} is out of the range of {target:?} ({tlo}..={thi}). Use a wider target type, or reduce the value with a mask such as '& {thi}'.",
                v.lo, v.hi
            )),
        })
    }

    /// The narrowing fault when the `?` error payload of `inner` does not fit
    /// in the error type `ret_err` of the function.
    pub(super) fn try_narrowing(&self, inner: &Expr, ret_err: &IrTy) -> Option<Narrowing> {
        let IrTy::Result(_, err_ty) = self.exact_ty(inner)? else {
            return None;
        };
        let ((flo, fhi), (tlo, thi)) = (int_bounds(&err_ty)?, int_bounds(ret_err)?);
        (flo < tlo || fhi > thi).then(|| Narrowing::Narrow(narrow_message(&err_ty, ret_err)))
    }
}

/// The `IR_INT_RANGE` fault when a literal in the literal-only bit operand `e`
/// does not fit the integer type `ty`.
pub(super) fn literal_operand(e: &Expr, ty: &IrTy) -> Option<Narrowing> {
    let (lo, hi) = int_bounds(ty)?;
    let v = unfit_literal(e, (lo, hi))?;
    Some(Narrowing::Range(format!(
        "Integer literal {v} is out of the range of the operand type {ty:?} ({lo}..={hi}). A literal operand of a bit operation takes that type."
    )))
}

/// The first literal value in `e` that the bounds `lo..=hi` do not hold. `~`, `&`,
/// `|`, and `^` work bit by bit, so their result fits when their operands fit.
fn unfit_literal(e: &Expr, bounds: (i128, i128)) -> Option<i128> {
    let tail = |b: &[Stmt]| match b.last() {
        Some(Stmt::Expr(t)) => unfit_literal(t, bounds),
        _ => None,
    };
    match e {
        Expr::Unary {
            op: UnOp::BitNot,
            expr,
            ..
        } => unfit_literal(expr, bounds),
        Expr::Bin {
            op: BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor,
            lhs,
            rhs,
            ..
        } => unfit_literal(lhs, bounds).or_else(|| unfit_literal(rhs, bounds)),
        Expr::If {
            then_body,
            else_body,
            ..
        } => tail(then_body).or_else(|| tail(else_body)),
        Expr::Match { arms, .. } => arms.iter().find_map(|a| unfit_literal(&a.expr, bounds)),
        _ => literal_exact(e).filter(|v| *v < bounds.0 || *v > bounds.1),
    }
}

/// The exact value of a literal-only expression, or `None` when a step
/// overflows `i128` or divides by zero.
fn literal_exact(e: &Expr) -> Option<i128> {
    match e {
        Expr::Int(n, _) => Some((*n).into()),
        Expr::Unary { op, expr, .. } => {
            let v = literal_exact(expr)?;
            match op {
                UnOp::Neg => v.checked_neg(),
                UnOp::BitNot => Some(!v),
                UnOp::Not => None,
            }
        }
        Expr::Bin { op, lhs, rhs, .. } => {
            let (a, b) = (literal_exact(lhs)?, literal_exact(rhs)?);
            match op {
                BinOp::Add => a.checked_add(b),
                BinOp::Sub => a.checked_sub(b),
                BinOp::Mul => a.checked_mul(b),
                BinOp::Div => a.checked_div(b),
                BinOp::Rem => a.checked_rem(b),
                BinOp::BitAnd => Some(a & b),
                BinOp::BitOr => Some(a | b),
                BinOp::BitXor => Some(a ^ b),
                BinOp::Shl => u32::try_from(b)
                    .ok()
                    .and_then(|k| 1_i128.checked_shl(k))
                    .and_then(|f| a.checked_mul(f)),
                BinOp::Shr => a.checked_shr(u32::try_from(b).ok()?),
                _ => None,
            }
        }
        _ => None,
    }
}

pub(super) enum Narrowing {
    /// `IR_INT_RANGE` (error): a literal-derived value is out of range.
    Range(String),
    /// `IR_INT_NARROW` (error): a typed value can be out of range.
    Narrow(String),
}

/// The type of an `if` or `match` whose arm values have the types `a` and `b`.
/// `Unit` marks a guessed part, so the known side wins. Two integer types join
/// when `widen` is set. A literal arm takes the type of a typed arm instead.
pub(super) fn merge_known(a: IrTy, b: IrTy, widen: bool) -> IrTy {
    let join = |x: Box<IrTy>, y: Box<IrTy>| Box::new(merge_known(*x, *y, widen));
    match (a, b) {
        (IrTy::Unit, t) | (t, IrTy::Unit) => t,
        (IrTy::Option(x), IrTy::Option(y)) => IrTy::Option(join(x, y)),
        (IrTy::Result(x, e), IrTy::Result(y, f)) => IrTy::Result(join(x, y), join(e, f)),
        (IrTy::Array(x, n), IrTy::Array(y, _)) => IrTy::Array(join(x, y), n),
        (a, b) if widen && is_ir_int(&a) && is_ir_int(&b) => {
            crate::backend_common::int_join_ty(&a, &b)
        }
        (a, _) => a,
    }
}

fn strip_refs(mut ty: IrTy) -> IrTy {
    while let IrTy::Ref { inner, .. } = ty {
        ty = *inner;
    }
    ty
}

fn narrow_message(from: &IrTy, to: &IrTy) -> String {
    let hint = int_bounds(to)
        .filter(|(lo, _)| *lo == 0)
        .map(|(_, hi)| format!(", or reduce the value with a mask such as '& {hi}'"))
        .unwrap_or_default();
    let target = format!("{to:?}").to_ascii_lowercase();
    format!(
        "Implicit integer conversion from {from:?} to {to:?} can change the value. Hint: use a target type that holds every {from:?} value{hint}, or convert explicitly with 'as_{target}_wrap(x)' / 'try_{target}(x)'."
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frontend::Span;
    use crate::ir::TargetProfile;
    use std::collections::BTreeSet;

    #[test]
    fn neg_and_for_binding_handle_i128_min_without_panic() {
        let ty_ctx = IrTypeCtx {
            consts_ty: BTreeMap::new(),
            struct_fields: BTreeMap::new(),
            tagged_variants: BTreeMap::new(),
            tagged_variant_payloads: BTreeMap::new(),
            enum_variants: BTreeMap::new(),
            extern_rets: BTreeMap::new(),
            extern_ret_is_secret: BTreeSet::new(),
            allow_secret_externs: BTreeSet::new(),
            fn_rets: BTreeMap::new(),
            fn_ret_is_secret: BTreeMap::new(),
            fn_sigs: BTreeMap::new(),
            known_types: BTreeSet::new(),
            profile: TargetProfile::HostOsSlab,
        };
        let scopes = vec![BTreeMap::from([("x".to_owned(), IrTy::I64)])];
        let bindings = vec![BTreeMap::from([(
            "x".to_owned(),
            Binding::Range(IntVal::range(i128::MIN, i128::MIN)),
        )])];
        let env = Env {
            scopes: &scopes,
            bindings: &bindings,
            ty_ctx: &ty_ctx,
            arm_vals: &BTreeMap::new(),
        };
        let span = Span::single(1, 1);
        let x = Expr::Ident("x".to_owned(), span);
        let neg_x = Expr::Unary {
            op: UnOp::Neg,
            expr: Box::new(x.clone()),
            span,
        };
        assert_eq!(env.int_val(&neg_x), None);
        // The bound below `i128::MIN` must not overflow.
        assert_eq!(
            env.for_binding(&Expr::Int(0, span), &x, &IrTy::I64, true, false),
            Binding::Range(IntVal::range(0, 0))
        );
    }
}
