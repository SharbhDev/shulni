//! Value ranges of integer expressions for the narrowing check (`int_narrow.rs`).
//!
//! An `IntVal` is an inclusive range and the integer type that the value
//! comes from. Arithmetic wraps in that type. A literal operand takes the
//! type of the other operand. Masks, remainders, quotients, and right shifts
//! by literals reduce the range.

use super::IrTy;
use crate::frontend::BinOp;

/// The inclusive value range of an integer expression.
/// `ty` is the integer type that the value comes from, or `None` when the
/// value comes only from literals.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct IntVal {
    pub(super) lo: i128,
    pub(super) hi: i128,
    pub(super) ty: Option<IrTy>,
}

pub(super) fn int_bounds(ty: &IrTy) -> Option<(i128, i128)> {
    Some(match ty {
        IrTy::U8 => (0, u8::MAX.into()),
        IrTy::U16 => (0, u16::MAX.into()),
        IrTy::U32 => (0, u32::MAX.into()),
        IrTy::U64 => (0, u64::MAX.into()),
        IrTy::I8 => (i8::MIN.into(), i8::MAX.into()),
        IrTy::I16 => (i16::MIN.into(), i16::MAX.into()),
        IrTy::I32 => (i32::MIN.into(), i32::MAX.into()),
        IrTy::I64 => (i64::MIN.into(), i64::MAX.into()),
        _ => return None,
    })
}

impl IntVal {
    pub(super) fn of_ty(ty: IrTy) -> Option<Self> {
        let (lo, hi) = int_bounds(&ty)?;
        Some(Self {
            lo,
            hi,
            ty: Some(ty),
        })
    }

    pub(super) const fn range(lo: i128, hi: i128) -> Self {
        Self { lo, hi, ty: None }
    }

    pub(super) const fn is_literal(&self) -> bool {
        self.ty.is_none()
    }
}

fn literal_shift(v: &IntVal) -> Option<u32> {
    (v.lo == v.hi)
        .then(|| u32::try_from(v.lo).ok())
        .flatten()
        .filter(|k| *k < 128)
}

/// Range of `l op r` when the operator reduces the range of a non-negative value.
fn reduced(op: BinOp, l: &IntVal, r: &IntVal) -> Option<IntVal> {
    // A mask that the other operand type does not hold is an error
    // (`IR_INT_RANGE`), so it does not reduce the range.
    let unfit = |lit: &IntVal, typed: &IntVal| {
        lit.is_literal()
            && typed
                .ty
                .as_ref()
                .and_then(int_bounds)
                .is_some_and(|(_, hi)| lit.hi > hi)
    };
    if op == BinOp::BitAnd && (unfit(l, r) || unfit(r, l)) {
        return None;
    }
    let (lo, hi) = match op {
        BinOp::BitAnd if l.lo >= 0 || r.lo >= 0 => {
            let hi = [l, r].iter().filter(|v| v.lo >= 0).map(|v| v.hi).min()?;
            (0, hi)
        }
        BinOp::Rem if l.lo >= 0 && r.is_literal() && r.lo > 0 => (0, l.hi.min(r.hi - 1)),
        BinOp::Div if l.lo >= 0 && r.is_literal() && r.lo > 0 => (l.lo / r.hi, l.hi / r.lo),
        BinOp::Shr if l.lo >= 0 && r.is_literal() => {
            let k = literal_shift(r)?;
            (l.lo >> k, l.hi >> k)
        }
        _ => return None,
    };
    let ty = match (&l.ty, &r.ty) {
        (Some(a), Some(b)) if op == BinOp::BitAnd => {
            Some(crate::backend_common::bit_join_ty(op, a, b))
        }
        (a, b) => a.clone().or_else(|| b.clone()),
    };
    Some(IntVal { lo, hi, ty })
}

/// Range of `l op r` when both operands come from literals.
fn folded(op: BinOp, l: &IntVal, r: &IntVal) -> Option<IntVal> {
    let corners = |f: fn(i128, i128) -> Option<i128>| -> Option<IntVal> {
        let vals = [
            f(l.lo, r.lo)?,
            f(l.lo, r.hi)?,
            f(l.hi, r.lo)?,
            f(l.hi, r.hi)?,
        ];
        Some(IntVal::range(*vals.iter().min()?, *vals.iter().max()?))
    };
    match op {
        BinOp::Add => corners(i128::checked_add),
        BinOp::Sub => corners(i128::checked_sub),
        BinOp::Mul => corners(i128::checked_mul),
        // `l << k` grows with `l` and with `k`, so the two corners bound it.
        BinOp::Shl if l.lo >= 0 => {
            let shl = |v: i128, k: i128| {
                let k = u32::try_from(k).ok().filter(|k| *k < 127)?;
                v.checked_mul(1_i128.checked_shl(k)?)
            };
            Some(IntVal::range(shl(l.lo, r.lo)?, shl(l.hi, r.hi)?))
        }
        _ => None,
    }
}

/// The value of arithmetic on `l` and `r` when at least one comes from a type.
/// Arithmetic wraps in that type, and a literal operand takes the type of
/// the other operand.
pub(super) fn typed_join(l: &IntVal, r: &IntVal) -> Option<IntVal> {
    match (&l.ty, &r.ty) {
        (Some(a), None) => IntVal::of_ty(a.clone()),
        (None, Some(b)) => IntVal::of_ty(b.clone()),
        (Some(a), Some(b)) => IntVal::of_ty(crate::backend_common::int_join_ty(a, b)),
        (None, None) => None,
    }
}

/// The value of an `if` or `match` that the backends compute in `result_ty`.
/// Each item of `arms` is the value of one arm, or `None` when the pass does
/// not know it. Arms that come only from literals give no value, as before.
/// An unknown arm keeps at least the declared type of the other arms.
pub(super) fn arm_val(result_ty: &IrTy, arms: &[Option<IntVal>]) -> Option<IntVal> {
    int_bounds(result_ty)?;
    let declared = arms
        .iter()
        .flatten()
        .filter_map(|v| v.ty.clone())
        .reduce(|a, b| crate::backend_common::int_join_ty(&a, &b))?;
    let Some(known) = arms.iter().map(Option::as_ref).collect::<Option<Vec<_>>>() else {
        return IntVal::of_ty(declared);
    };
    Some(IntVal {
        lo: known.iter().map(|v| v.lo).min()?,
        hi: known.iter().map(|v| v.hi).max()?,
        ty: Some(result_ty.clone()),
    })
}

pub(super) fn bin_val(op: BinOp, l: Option<IntVal>, r: Option<IntVal>) -> Option<IntVal> {
    let (l, r) = (l?, r?);
    if let Some(v) = reduced(op, &l, &r) {
        return Some(v);
    }
    match (op, l.is_literal(), r.is_literal()) {
        (_, true, true) => folded(op, &l, &r),
        // A shift has the type of its left operand. A literal left operand
        // has no declared type, so the pass does not check it.
        (BinOp::Shl | BinOp::Shr, true, false) => None,
        (BinOp::Shl | BinOp::Shr, false, _) => IntVal::of_ty(l.ty?),
        _ => {
            let typed = typed_join(&l, &r)?;
            // The exact range holds when the arithmetic cannot wrap in the type.
            Some(match folded(op, &l, &r) {
                Some(exact) if exact.lo >= typed.lo && exact.hi <= typed.hi => IntVal {
                    ty: typed.ty,
                    ..exact
                },
                _ => typed,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shl_shift_by_127_does_not_flip_sign_or_invert_interval() {
        let lhs = IntVal::range(0, 1);
        let rhs = IntVal::range(127, 127);
        assert_eq!(bin_val(BinOp::Shl, Some(lhs), Some(rhs)), None);

        let large_lo = IntVal::range(1 << 100, 1 << 100);
        let shift_40 = IntVal::range(40, 40);
        assert_eq!(bin_val(BinOp::Shl, Some(large_lo), Some(shift_40)), None);

        let ok = bin_val(
            BinOp::Shl,
            Some(IntVal::range(1, 3)),
            Some(IntVal::range(4, 4)),
        );
        assert_eq!(ok, Some(IntVal::range(16, 48)));
    }
}
