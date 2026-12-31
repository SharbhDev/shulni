//! Marks the variable of each `for` loop with literal bounds by its name.
//!
//! Such a variable is a literal operand (`specs/sn.md`, Integer Semantics).
//! A tool that reads function bodies without scopes, such as `sn-verify`, can
//! then see this from the name. No source name holds `$`.

use crate::backend_common::literal_expr_with;
use crate::frontend::{Expr, Stmt};
use crate::ir::body_changes;
use std::collections::BTreeSet;

/// The suffix of the name of a `for` variable with literal bounds.
pub const LITERAL_MARK: &str = "$literal";

/// Adds [`LITERAL_MARK`] to each literal `for` variable in `body` and to its uses.
pub fn mark_literal_for_vars(body: &mut [Stmt]) {
    stmts(body, BTreeSet::new());
}

/// `marked` holds the source names that are literal at the start of the block.
fn stmts(body: &mut [Stmt], mut marked: BTreeSet<String>) {
    for st in body {
        match st {
            Stmt::Let { name, value, .. } => {
                expr(value, &marked);
                marked.remove(name);
            }
            Stmt::Assign { value, .. } => expr(value, &marked),
            Stmt::IndexAssign { index, value, .. } => {
                expr(index, &marked);
                expr(value, &marked);
            }
            Stmt::While { cond, body, .. } => {
                expr(cond, &marked);
                stmts(body, marked.clone());
            }
            Stmt::ForRange {
                var,
                start,
                end,
                body,
                ..
            } => {
                expr(start, &marked);
                expr(end, &marked);
                let literal = |e: &Expr| literal_expr_with(e, &|n| n.ends_with(LITERAL_MARK));
                let mut inner = marked.clone();
                if literal(start) && literal(end) && !body_changes(body, var) {
                    inner.insert(var.clone());
                    stmts(body, inner);
                    var.push_str(LITERAL_MARK);
                } else {
                    inner.remove(var);
                    stmts(body, inner);
                }
            }
            Stmt::Return { value, .. } => {
                if let Some(e) = value {
                    expr(e, &marked);
                }
            }
            Stmt::Break(_) | Stmt::Continue(_) => {}
            Stmt::Expr(e) => expr(e, &marked),
        }
    }
}

fn expr(e: &mut Expr, marked: &BTreeSet<String>) {
    match e {
        Expr::Int(..) | Expr::Bool(..) | Expr::Str(..) => {}
        Expr::Ident(name, _) => {
            if marked.contains(name) {
                name.push_str(LITERAL_MARK);
            }
        }
        Expr::Call { args, .. } | Expr::ArrayLit(args, _) => {
            for a in args {
                expr(a, marked);
            }
        }
        Expr::MethodCall { receiver, args, .. } => {
            expr(receiver, marked);
            for a in args {
                expr(a, marked);
            }
        }
        Expr::Field { target, .. }
        | Expr::Borrow { target, .. }
        | Expr::Unary { expr: target, .. }
        | Expr::Try(target, _)
        | Expr::ArrayRepeat { value: target, .. } => expr(target, marked),
        Expr::Index { target, index, .. } => {
            expr(target, marked);
            expr(index, marked);
        }
        Expr::StructLit { fields, .. } => {
            for (_, value) in fields {
                expr(value, marked);
            }
        }
        Expr::Bin { lhs, rhs, .. } => {
            expr(lhs, marked);
            expr(rhs, marked);
        }
        Expr::If {
            cond,
            then_body,
            else_body,
            ..
        } => {
            expr(cond, marked);
            stmts(then_body, marked.clone());
            stmts(else_body, marked.clone());
        }
        Expr::Loop { body, .. } => stmts(body, marked.clone()),
        Expr::Match {
            scrutinee, arms, ..
        } => {
            expr(scrutinee, marked);
            for arm in arms {
                let mut inner = marked.clone();
                if let Some(binding) = &arm.binding {
                    inner.remove(binding);
                }
                expr(&mut arm.expr, &inner);
            }
        }
    }
}
