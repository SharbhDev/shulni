//! Name resolution checks: `IR_UNKNOWN_IDENT` and `IR_UNKNOWN_FN`.
//!
//! The IR type inference gives an unknown identifier or callee the type
//! `U64`, and the C11 backend lowers it to the constant `0` (a call is not
//! emitted, and an assignment to an unknown name is dropped). This pass
//! rejects these names before any backend runs:
//!
//! * `IR_UNKNOWN_IDENT`: an identifier or an assignment target that is not a
//!   parameter, a local in scope, a `const`, an enum variant (bare or
//!   `Enum::Variant`), `None`, or a name bound by `use`.
//! * `IR_UNKNOWN_FN`: a callee that is not a function, an `extern fn`, a
//!   tagged enum variant, a builtin (`Some`, `Ok`, `Err`, `ct_eq`,
//!   `handle_new`, `Handle::new`), or a name bound by `use`.
//!
//! A path whose first segment `use` binds (for example `CryptoError::Fault`
//! after `use crypto::CryptoError`) counts as bound, because only a package
//! build can resolve it.
//!
//! A `let` binding is in scope after its initializer, until the end of its
//! block. A `for` variable and a `match` arm binding are in scope in their
//! body. Contract predicates have their own check (`CONTRACT_UNBOUND_IDENT`).

use super::{IrTypeCtx, make_diag};
use crate::frontend::{Diagnostic, Expr, FixKind, Span, Stmt};
use std::collections::BTreeSet;

const BUILTIN_CALLEES: [&str; 6] = ["Some", "Ok", "Err", "ct_eq", "handle_new", "Handle::new"];

pub(super) struct NameCheck<'a> {
    pub(super) ty_ctx: &'a IrTypeCtx,
    /// Local names that `use` declarations bind. Package builds resolve them.
    pub(super) imports: &'a BTreeSet<String>,
    pub(super) file: &'a str,
    pub(super) fn_name: &'a str,
    pub(super) scopes: Vec<BTreeSet<String>>,
    pub(super) errs: &'a mut Vec<Diagnostic>,
}

impl NameCheck<'_> {
    /// Checks the body of one function. `scopes` holds the parameters.
    pub(super) fn check_body(&mut self, body: &[Stmt]) {
        self.block(body);
    }

    /// Checks one `const` initializer.
    pub(super) fn check_const(&mut self, value: &Expr) {
        self.expr(value);
    }

    fn is_local(&self, name: &str) -> bool {
        self.scopes.iter().any(|s| s.contains(name))
    }

    fn is_variant(&self, name: &str) -> bool {
        let variants = &self.ty_ctx.enum_variants;
        match name.split_once("::") {
            Some((en, var)) => variants
                .get(en)
                .is_some_and(|vs| vs.iter().any(|v| v == var)),
            None => variants.values().any(|vs| vs.iter().any(|v| v == name)),
        }
    }

    /// Reports whether `use` binds `name` or the first segment of the path `name`.
    fn is_imported(&self, name: &str) -> bool {
        let root = name.split("::").next().unwrap_or(name);
        self.imports.contains(root)
    }

    fn is_value(&self, name: &str) -> bool {
        self.is_local(name)
            || self.ty_ctx.consts_ty.contains_key(name)
            || self.is_variant(name)
            || name == "None"
            || self.is_imported(name)
    }

    fn is_callee(&self, name: &str) -> bool {
        BUILTIN_CALLEES.contains(&name)
            || self.ty_ctx.fn_sigs.contains_key(name)
            || self.ty_ctx.tagged_variants.contains_key(name)
            || name.split_once("::").is_some_and(|(en, var)| {
                self.ty_ctx.tagged_variants.get(var) == Some(&en.to_owned())
            })
            || self.is_imported(name)
    }

    fn unknown(&mut self, code: &str, span: Span, message: String) {
        self.errs.push(make_diag(
            code,
            self.file,
            span,
            self.fn_name,
            message,
            FixKind::Mechanical,
        ));
    }

    fn bind(&mut self, name: &str) {
        if let Some(scope) = self.scopes.last_mut() {
            scope.insert(name.to_owned());
        }
    }

    fn block(&mut self, stmts: &[Stmt]) {
        self.scopes.push(BTreeSet::new());
        for st in stmts {
            self.stmt(st);
        }
        self.scopes.pop();
    }

    fn assign_target(&mut self, name: &str, span: Span) {
        if !self.is_local(name) {
            self.unknown(
                "IR_UNKNOWN_IDENT",
                span,
                format!("Assignment to undeclared variable '{name}'. Declare it with 'let'."),
            );
        }
    }

    fn stmt(&mut self, st: &Stmt) {
        match st {
            Stmt::Let { name, value, .. } => {
                self.expr(value);
                self.bind(name);
            }
            Stmt::Assign {
                name, value, span, ..
            } => {
                self.expr(value);
                self.assign_target(name, *span);
            }
            Stmt::IndexAssign {
                name,
                index,
                value,
                span,
                ..
            } => {
                self.expr(index);
                self.expr(value);
                self.assign_target(name, *span);
            }
            Stmt::While { cond, body, .. } => {
                self.expr(cond);
                self.block(body);
            }
            Stmt::ForRange {
                var,
                start,
                end,
                body,
                ..
            } => {
                self.expr(start);
                self.expr(end);
                self.scopes.push(BTreeSet::from([var.clone()]));
                self.block(body);
                self.scopes.pop();
            }
            Stmt::Return { value, .. } => {
                if let Some(e) = value {
                    self.expr(e);
                }
            }
            Stmt::Break(_) | Stmt::Continue(_) => {}
            Stmt::Expr(e) => self.expr(e),
        }
    }

    fn expr(&mut self, e: &Expr) {
        match e {
            Expr::Int(..) | Expr::Bool(..) | Expr::Str(..) => {}
            Expr::Ident(name, span) => {
                if !self.is_value(name) {
                    let msg = match crate::guide::suggest_unknown_ident_hint(name) {
                        Some(hint) => format!("Unknown identifier '{name}'. {hint}"),
                        None => format!("Unknown identifier '{name}'."),
                    };
                    self.unknown("IR_UNKNOWN_IDENT", *span, msg);
                }
            }
            Expr::Call {
                callee, args, span, ..
            } => {
                if !self.is_callee(callee) {
                    let msg = match crate::guide::suggest_unknown_fn_hint(callee) {
                        Some(hint) => format!("Call to unknown function '{callee}'. {hint}"),
                        None => format!("Call to unknown function '{callee}'."),
                    };
                    self.unknown("IR_UNKNOWN_FN", *span, msg);
                }
                for a in args {
                    self.expr(a);
                }
            }
            Expr::MethodCall { receiver, args, .. } => {
                self.expr(receiver);
                for a in args {
                    self.expr(a);
                }
            }
            Expr::Field { target, .. } | Expr::Borrow { target, .. } | Expr::Try(target, _) => {
                self.expr(target);
            }
            Expr::Index { target, index, .. } => {
                self.expr(target);
                self.expr(index);
            }
            Expr::ArrayLit(elems, _) => {
                for el in elems {
                    self.expr(el);
                }
            }
            Expr::ArrayRepeat { value, .. } => self.expr(value),
            Expr::StructLit { fields, .. } => {
                for (_, value) in fields {
                    self.expr(value);
                }
            }
            Expr::Bin { lhs, rhs, .. } => {
                self.expr(lhs);
                self.expr(rhs);
            }
            Expr::Unary { expr, .. } => self.expr(expr),
            Expr::If {
                cond,
                then_body,
                else_body,
                ..
            } => {
                self.expr(cond);
                self.block(then_body);
                self.block(else_body);
            }
            Expr::Loop { body, .. } => self.block(body),
            Expr::Match {
                scrutinee, arms, ..
            } => {
                self.expr(scrutinee);
                for arm in arms {
                    self.scopes
                        .push(arm.binding.iter().cloned().collect::<BTreeSet<_>>());
                    self.expr(&arm.expr);
                    self.scopes.pop();
                }
            }
        }
    }
}
