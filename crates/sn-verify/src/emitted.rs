//! The types of bit operations, as `check` and both backends compute them. The
//! verifier asks the compiler, so all of them agree on every width. The types of
//! `if` and `match` values come from `FnIr::arm_tys`.

use crate::analyzer::unwrap_ref_ty;
use crate::domain::{is_int_ir_ty, is_int_literal_expr};
use srx_sn::frontend::{BinOp, Expr};
use srx_sn::ir::IrTy;

/// The type of `lhs op rhs` for `&`, `|`, `^`, `<<`, or `>>`.
pub(crate) fn bit_ty(
    op: BinOp,
    lhs_ty: Option<&IrTy>,
    lhs: &Expr,
    rhs_ty: Option<&IrTy>,
    rhs: &Expr,
) -> IrTy {
    // A shift takes its type from the left operand only.
    let rhs_ty = if matches!(op, BinOp::Shl | BinOp::Shr) {
        rhs_ty.or(lhs_ty)
    } else {
        rhs_ty
    };
    lhs_ty
        .zip(rhs_ty)
        .and_then(|(l, r)| {
            srx_sn::bit_op_ty_lit(
                op,
                unwrap_ref_ty(l),
                is_int_literal_expr(lhs),
                unwrap_ref_ty(r),
                is_int_literal_expr(rhs),
            )
        })
        .unwrap_or(IrTy::U64)
}

/// The type of `~inner`.
pub(crate) fn bit_not_ty(inner_ty: Option<&IrTy>, inner: &Expr) -> IrTy {
    match inner_ty.map(unwrap_ref_ty) {
        Some(t) if is_int_ir_ty(t) && !is_int_literal_expr(inner) => t.clone(),
        _ => IrTy::U64,
    }
}
