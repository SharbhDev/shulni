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

pub(super) struct NameCheck<'a, 'b> {
    pub(super) ty_ctx: &'a IrTypeCtx,
    /// Local names that `use` declarations bind. Package builds resolve them.
    pub(super) imports: &'a BTreeSet<String>,
    pub(super) file: &'a str,
    pub(super) fn_name: &'a str,
    pub(super) scopes: Vec<BTreeSet<&'a str>>,
    pub(super) errs: &'b mut Vec<Diagnostic>,
}

impl<'a> NameCheck<'a, '_> {
    /// Checks the body of one function. `scopes` holds the parameters.
    pub(super) fn check_body(&mut self, body: &'a [Stmt]) {
        // This pass checks membership only. The outer body can share the
        // parameter scope; nested blocks still get separate scopes.
        for stmt in body {
            self.stmt(stmt);
        }
    }

    /// Checks one `const` initializer.
    pub(super) fn check_const(&mut self, value: &'a Expr) {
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

    fn is_tagged_variant(&self, name: &str) -> bool {
        self.ty_ctx.tagged_variants.contains_key(name)
            || name.split_once("::").is_some_and(|(en, var)| {
                self.ty_ctx.tagged_variants.get(var) == Some(&en.to_owned())
            })
    }

    fn is_callee(&self, name: &str) -> bool {
        BUILTIN_CALLEES.contains(&name)
            || crate::backend_common::int_builtin(name).is_some()
            || self.ty_ctx.fn_sigs.contains_key(name)
            || self.is_tagged_variant(name)
            || self.is_imported(name)
    }

    fn is_match_pat(&self, pat: &str, has_binding: bool) -> bool {
        if has_binding {
            return matches!(pat, "Some" | "Ok" | "Err")
                || self.is_tagged_variant(pat)
                || self.is_imported(pat);
        }
        matches!(pat, "_" | "true" | "false" | "None" | "Some" | "Ok" | "Err")
            || (!pat.is_empty() && pat.bytes().all(|b| b.is_ascii_digit()))
            || self.is_variant(pat)
            || self.ty_ctx.consts_ty.contains_key(pat)
            || self.is_imported(pat)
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

    fn bind(&mut self, name: &'a str) {
        if let Some(scope) = self.scopes.last_mut() {
            scope.insert(name);
        }
    }

    fn block(&mut self, stmts: &'a [Stmt]) {
        self.scopes.push(BTreeSet::new());
        for st in stmts {
            self.stmt(st);
        }
        self.scopes.pop();
    }

    fn assign_target(&mut self, name: &str, span: Span) {
        if !self.is_local(name) {
            let fused = format!("mut{name}");
            let msg = if self.is_local(&fused) {
                format!(
                    "Assignment to undeclared variable '{name}'. Hint: variable '{fused}' is in scope (Shulni bindings are mutable by default; write 'let {name} = ...', not 'let mut {name}')."
                )
            } else if name.starts_with("letmut") && name.len() > 6 {
                format!(
                    "Assignment to undeclared variable '{name}'. Hint: declare mutable variables with 'let <name> = ...' (Shulni bindings are mutable by default; do not write 'let mut')."
                )
            } else {
                format!("Assignment to undeclared variable '{name}'. Declare it with 'let'.")
            };
            self.unknown(crate::catalog::DIAG_IR_UNKNOWN_IDENT, span, msg);
        }
    }

    fn stmt(&mut self, st: &'a Stmt) {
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
                self.scopes.push(BTreeSet::from([var.as_str()]));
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

    fn expr(&mut self, e: &'a Expr) {
        match e {
            Expr::Int(..) | Expr::Bool(..) | Expr::Str(..) => {}
            Expr::Ident(name, span) => {
                if !self.is_value(name) {
                    let fused = format!("mut{name}");
                    let msg = if self.is_local(&fused) {
                        format!(
                            "Unknown identifier '{name}'. Hint: variable '{fused}' is in scope (Shulni bindings are mutable by default; write 'let {name} = ...', not 'let mut {name}')."
                        )
                    } else {
                        match crate::guide::suggest_unknown_ident_hint(name) {
                            Some(hint) => format!("Unknown identifier '{name}'. {hint}"),
                            None if name.contains("::") => format!(
                                "Unknown identifier '{name}'. Hint: declare the enum/type locally or import it with 'use ...' at top level."
                            ),
                            None if name.len() >= 2
                                && name.bytes().all(|b| {
                                    b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_'
                                })
                                && name.bytes().any(|b| b.is_ascii_uppercase()) =>
                            {
                                format!(
                                    "Unknown identifier '{name}'. Hint: declare 'const {name}: U32 = ...' at top level or define a local enum."
                                )
                            }
                            None => format!(
                                "Unknown identifier '{name}'. Hint: declare '{name}' with 'let {name} = ...' or pass it as a function parameter."
                            ),
                        }
                    };
                    self.unknown(crate::catalog::DIAG_IR_UNKNOWN_IDENT, *span, msg);
                }
            }
            Expr::Call {
                callee, args, span, ..
            } => {
                if !self.is_callee(callee) {
                    let msg = match crate::guide::suggest_unknown_fn_hint(callee) {
                        Some(hint) => format!("Call to unknown function '{callee}'. {hint}"),
                        None => format!(
                            "Call to unknown function '{callee}'. Hint: define this function locally or declare a bodyless 'extern fn' at top level."
                        ),
                    };
                    self.unknown(crate::catalog::DIAG_IR_UNKNOWN_FN, *span, msg);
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
            Expr::StructLit {
                name, fields, span, ..
            } => {
                if let Some(declared_fields) = self.ty_ctx.struct_fields.get(name) {
                    for (field_name, _) in fields {
                        if !declared_fields.contains_key(field_name) {
                            let mut avail: Vec<&str> =
                                declared_fields.keys().map(String::as_str).collect();
                            avail.sort_unstable();
                            let suffix = if avail.is_empty() {
                                String::new()
                            } else if avail.len() > 12 {
                                format!(" Available fields: {}, ...", avail[..12].join(", "))
                            } else {
                                format!(" Available fields: {}.", avail.join(", "))
                            };
                            self.unknown(
                                crate::catalog::DIAG_IR_UNKNOWN_IDENT,
                                *span,
                                format!("Unknown field '{field_name}' on struct '{name}'.{suffix}"),
                            );
                        }
                    }
                } else if !self.ty_ctx.known_types.contains(name)
                    && !self.is_imported(name)
                    && !name.contains("InlineStr")
                    && !name.contains("InlineBuf")
                    && !name.contains("Aes256GcmSivHostOnly")
                {
                    let msg = if let Some(path) = crate::guide::suggest_stdlib_import(name) {
                        format!("Unknown struct '{name}'. Hint: add 'use {path}'.")
                    } else if crate::guide::is_effect_symbol(name) {
                        format!(
                            "Unknown struct '{name}'. Hint: '{name}' is an effect name for '! {{{name}}}', not a struct."
                        )
                    } else {
                        format!("Unknown struct '{name}'.")
                    };
                    self.unknown(crate::catalog::DIAG_IR_UNKNOWN_IDENT, *span, msg);
                }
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
                scrutinee,
                arms,
                span,
            } => {
                self.expr(scrutinee);
                for arm in arms {
                    if !self.is_match_pat(&arm.pat, arm.binding.is_some()) {
                        let msg = match crate::guide::suggest_unknown_ident_hint(&arm.pat) {
                            Some(hint) => format!("Unknown match pattern '{}'. {hint}", arm.pat),
                            None => format!("Unknown match pattern '{}'.", arm.pat),
                        };
                        self.unknown(crate::catalog::DIAG_IR_UNKNOWN_IDENT, *span, msg);
                    }
                    self.scopes
                        .push(arm.binding.iter().map(String::as_str).collect());
                    self.expr(&arm.expr);
                    self.scopes.pop();
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::check_source;

    fn codes(name: &str, src: &str) -> Vec<String> {
        check_source(&format!("{name}.sn"), src)
            .err()
            .unwrap_or_default()
            .into_iter()
            .map(|d| d.code)
            .collect()
    }

    #[test]
    fn rejects_unknown_struct_and_unknown_struct_field() {
        let unknown_struct = "pub fn f(a: I32) -> I32 ! {} { let p = Missing { x: a }
 a }
";
        assert!(
            codes("unknown_struct", unknown_struct)
                .iter()
                .any(|c| c == "IR_UNKNOWN_IDENT")
        );

        let unknown_field = "pub struct P { x: I32 }
pub fn f(a: I32) -> I32 ! {} { let p = P { y: a }
 a }
";
        assert!(
            codes("unknown_field", unknown_field)
                .iter()
                .any(|c| c == "IR_UNKNOWN_IDENT")
        );

        let valid_struct = "pub struct P { x: I32 }
pub fn f(a: I32) -> I32 ! {} { let p = P { x: a }
 a }
";
        assert!(codes("valid_struct", valid_struct).is_empty());
    }

    #[test]
    fn rejects_unknown_match_arm_patterns() {
        let bad_unit_pat = "pub enum Mode { Off, On }
pub fn f(m: Mode) -> I32 ! {} {
    match m {
        Mode::Typo => 1,
        _ => 0,
    }
}
";
        assert!(
            codes("bad_unit_pat", bad_unit_pat)
                .iter()
                .any(|c| c == "IR_UNKNOWN_IDENT")
        );

        let bad_payload_pat = "pub enum Mode { Off, On }
pub fn f(m: Mode) -> I32 ! {} {
    match m {
        Mode::On(x) => x,
        _ => 0,
    }
}
";
        assert!(
            codes("bad_payload_pat", bad_payload_pat)
                .iter()
                .any(|c| c == "IR_UNKNOWN_IDENT")
        );

        let valid_pat = "pub enum Shape { Empty, Circle(I32) }
pub fn f(s: Shape) -> I32 ! {} {
    match s {
        Circle(r) => r,
        Empty => 0,
    }
}
";
        assert!(codes("valid_pat", valid_pat).is_empty());
    }
}
