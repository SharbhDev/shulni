//! Aggregate type match: `IR_TYPE_MISMATCH`.
//!
//! An array, struct, tagged enum, `Option`, or `Result` converts only to the
//! same type. Neither backend converts one layout into another: `Backend Tier
//! 1` drops the value, or emits C that does not compile. A `Unit` part marks a
//! type that the pass does not know, and it matches every type.

use super::IrTy;
use super::int_narrow::Env;
use crate::frontend::Expr;

impl Env<'_> {
    /// The type of `e` as a source value. A constructor gives only its shape:
    /// each element and payload is checked at its own sink.
    pub(super) fn source_ty(&self, e: &Expr) -> Option<IrTy> {
        let guess = || Box::new(IrTy::Unit);
        match e {
            Expr::ArrayLit(elems, _) => Some(IrTy::Array(guess(), elems.len())),
            Expr::ArrayRepeat { len, .. } => Some(IrTy::Array(guess(), *len)),
            Expr::StructLit { name, .. } => Some(IrTy::Named(name.clone())),
            Expr::Call { callee, .. } if callee == "Some" => Some(IrTy::Option(guess())),
            Expr::Call { callee, .. } if callee == "Ok" || callee == "Err" => {
                Some(IrTy::Result(guess(), guess()))
            }
            _ => self.value_ty(e),
        }
    }

    /// Whether a value of type `source` can flow into `target`. Two scalar
    /// types are the business of the conversion checks.
    pub(super) fn flows(&self, source: &IrTy, target: &IrTy) -> bool {
        let (source, target) = (peel(source), peel(target));
        matches!(source, IrTy::Unit)
            || matches!(target, IrTy::Unit)
            || !self.is_aggregate(source) && !self.is_aggregate(target)
            || same(source, target)
    }

    pub(super) fn is_aggregate(&self, ty: &IrTy) -> bool {
        match peel(ty) {
            IrTy::Option(_) | IrTy::Result(..) | IrTy::Array(..) => true,
            named @ IrTy::Named(_) => !self.ty_ctx.has_int_repr(named),
            _ => false,
        }
    }
}

fn peel(mut ty: &IrTy) -> &IrTy {
    while let IrTy::Ref { inner, .. } = ty {
        ty = inner;
    }
    ty
}

fn same(a: &IrTy, b: &IrTy) -> bool {
    match (a, b) {
        (IrTy::Unit, _) | (_, IrTy::Unit) => true,
        (IrTy::Option(x), IrTy::Option(y)) => same(x, y),
        (IrTy::Result(x, e), IrTy::Result(y, f)) => same(x, y) && same(e, f),
        (IrTy::Array(x, n), IrTy::Array(y, m)) => n == m && same(x, y),
        // Each `Handle<T>` has one layout, and `handle_new` does not name `T`.
        (IrTy::Handle(_), IrTy::Handle(_)) => true,
        _ => a == b,
    }
}
