//! Resolves qualified enum variant paths (`Enum::Variant`) to bare variant names.
//!
//! Both backends look up enum variants by their bare name. Package builds
//! rewrite `Enum::Variant` in `pkg.rs` before lowering, but single-file builds
//! did not, so the backends lowered a qualified unit variant to `0` and a
//! qualified tagged constructor to an unknown callee. This pass rewrites the
//! same forms as `pkg.rs` for every non-generic enum of the module:
//! identifiers, callees, and `match` arm patterns in function bodies,
//! contracts, and `const` initializers.
//!
//! The pass runs before monomorphization. It skips generic enums, because
//! monomorphization resolves their qualified paths with the type arguments.

use crate::frontend::{Expr, FnDecl, Module, Stmt};
use std::collections::BTreeMap;

/// Returns `true` when `module` declares at least one non-generic enum with variants.
pub(super) fn needs_resolve(module: &Module) -> bool {
    module
        .enums
        .iter()
        .any(|en| en.type_params.is_empty() && !en.variants.is_empty())
}

/// Rewrites every `Enum::Variant` path of a non-generic enum in `module` to `Variant`.
pub(super) fn resolve(module: &mut Module) {
    let paths: BTreeMap<String, String> = module
        .enums
        .iter()
        .filter(|en| en.type_params.is_empty())
        .flat_map(|en| {
            en.variants
                .iter()
                .map(|v| (format!("{}::{}", en.name, v.name), v.name.clone()))
        })
        .collect();
    if paths.is_empty() {
        return;
    }
    let rewriter = Rewriter { paths: &paths };
    for f in module
        .functions
        .iter_mut()
        .chain(module.impls.iter_mut().flat_map(|i| i.methods.iter_mut()))
    {
        rewriter.function(f);
    }
    for c in &mut module.consts {
        rewriter.expr(&mut c.value);
    }
}

struct Rewriter<'a> {
    paths: &'a BTreeMap<String, String>,
}

impl Rewriter<'_> {
    fn rename(&self, name: &mut String) {
        if let Some(bare) = self.paths.get(name.as_str()) {
            name.clone_from(bare);
        }
    }

    fn function(&self, f: &mut FnDecl) {
        for c in &mut f.contracts {
            self.expr(&mut c.expr);
            if let Some(fallback) = &mut c.fallback {
                self.expr(fallback);
            }
        }
        self.stmts(&mut f.body);
    }

    fn stmts(&self, stmts: &mut [Stmt]) {
        for st in stmts {
            match st {
                Stmt::Let { value, .. } | Stmt::Assign { value, .. } => self.expr(value),
                Stmt::IndexAssign { index, value, .. } => {
                    self.expr(index);
                    self.expr(value);
                }
                Stmt::While { cond, body, .. } => {
                    self.expr(cond);
                    self.stmts(body);
                }
                Stmt::ForRange {
                    start, end, body, ..
                } => {
                    self.expr(start);
                    self.expr(end);
                    self.stmts(body);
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
    }

    fn expr(&self, e: &mut Expr) {
        match e {
            Expr::Int(..) | Expr::Bool(..) | Expr::Str(..) => {}
            Expr::Ident(name, _) => self.rename(name),
            Expr::Call { callee, args, .. } => {
                self.rename(callee);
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
            Expr::Field { target, .. }
            | Expr::Borrow { target, .. }
            | Expr::Unary { expr: target, .. }
            | Expr::Try(target, _)
            | Expr::ArrayRepeat { value: target, .. } => self.expr(target),
            Expr::Index { target, index, .. } => {
                self.expr(target);
                self.expr(index);
            }
            Expr::ArrayLit(elems, _) => {
                for el in elems {
                    self.expr(el);
                }
            }
            Expr::StructLit { fields, .. } => {
                for (_, value) in fields {
                    self.expr(value);
                }
            }
            Expr::Bin { lhs, rhs, .. } => {
                self.expr(lhs);
                self.expr(rhs);
            }
            Expr::If {
                cond,
                then_body,
                else_body,
                ..
            } => {
                self.expr(cond);
                self.stmts(then_body);
                self.stmts(else_body);
            }
            Expr::Loop { body, .. } => self.stmts(body),
            Expr::Match {
                scrutinee, arms, ..
            } => {
                self.expr(scrutinee);
                for arm in arms {
                    self.rename(&mut arm.pat);
                    self.expr(&mut arm.expr);
                }
            }
        }
    }
}
