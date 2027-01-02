//! Deterministic WGSL lowering for the Phase-2 `.sn` pure-effect shader AST.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use super::ast::{ALLOWED_BUILTINS, Expr, Program, SnType, Stmt};
use super::{scrub_ident, verify_bounded_err, verify_err};
use crate::types::{DiagnosticCode, MAX_PAYLOAD_BYTES, ShaderError};

fn check_output_cap(file: &str, out: &str) -> Result<(), ShaderError> {
    if out.len() > MAX_PAYLOAD_BYTES {
        return Err(verify_bounded_err(
            file,
            1,
            1,
            DiagnosticCode::Size,
            MAX_PAYLOAD_BYTES,
            out.len(),
            "lowered WGSL exceeds maximum byte limit",
        ));
    }
    Ok(())
}

pub(super) fn validate_and_lower(file: &str, program: &Program) -> Result<String, ShaderError> {
    let mut fn_names = BTreeSet::new();
    let mut fragment_found = false;

    for func in &program.functions {
        if !fn_names.insert(func.name.as_str()) {
            return Err(verify_err(
                file,
                func.line,
                func.col,
                DiagnosticCode::Parse,
                format!("duplicate function '{}'", scrub_ident(&func.name)),
            ));
        }
        if func.name == "fragment" {
            let sig_ok = func.params.len() == 2
                && func.params[0].ty == SnType::Vec2
                && func.params[1].ty == SnType::F32
                && func.ret_ty == SnType::Vec4;
            if !sig_ok {
                return Err(verify_err(
                    file,
                    func.line,
                    func.col,
                    DiagnosticCode::Resource,
                    "entry point must have signature fn fragment(uv: Vec2, time_s: F32) -> Vec4 ! {}",
                ));
            }
            fragment_found = true;
        }
    }

    if !fragment_found {
        return Err(verify_err(
            file,
            1,
            1,
            DiagnosticCode::Resource,
            "missing required entry point fn fragment(uv: Vec2, time_s: F32) -> Vec4 ! {}",
        ));
    }

    let mut out = String::with_capacity(1024);
    if let Some(fields) = &program.uniforms {
        out.push_str("struct Uniforms {\n");
        for field in fields {
            let _ = writeln!(out, "    {}: {},", field.name, field.ty.to_wgsl());
            check_output_cap(file, &out)?;
        }
        out.push_str("}\n\n@group(0) @binding(0)\nvar<uniform> u: Uniforms;\n\n");
    }

    for (idx, func) in program.functions.iter().enumerate() {
        if idx > 0 {
            out.push('\n');
        }
        if func.name == "fragment" {
            let _ = writeln!(
                out,
                "@fragment\nfn fragment(@location(0) {}: vec2<f32>, @location(1) {}: f32) -> @location(0) vec4<f32> {{",
                func.params[0].name, func.params[1].name
            );
        } else {
            out.push_str("fn ");
            out.push_str(&func.name);
            out.push('(');
            for (pi, p) in func.params.iter().enumerate() {
                if pi > 0 {
                    out.push_str(", ");
                }
                let _ = write!(out, "{}: {}", p.name, p.ty.to_wgsl());
            }
            let _ = writeln!(out, ") -> {} {{", func.ret_ty.to_wgsl());
        }
        let mut loop_vars = BTreeSet::new();
        emit_stmts(file, &fn_names, &func.body, 1, &mut loop_vars, &mut out)?;
        out.push_str("}\n");
        check_output_cap(file, &out)?;
    }
    check_output_cap(file, &out)?;
    Ok(out)
}

fn emit_stmts<'a>(
    file: &str,
    fn_names: &BTreeSet<&str>,
    stmts: &'a [Stmt],
    indent: usize,
    loop_vars: &mut BTreeSet<&'a str>,
    out: &mut String,
) -> Result<(), ShaderError> {
    for stmt in stmts {
        for _ in 0..indent {
            out.push_str("    ");
        }
        match stmt {
            Stmt::Let {
                mutable,
                name,
                ty,
                value,
            } => {
                out.push_str(if *mutable { "var " } else { "let " });
                out.push_str(name);
                if let Some(t) = ty {
                    let _ = write!(out, ": {}", t.to_wgsl());
                }
                out.push_str(" = ");
                emit_expr(file, fn_names, value, out)?;
                out.push_str(";\n");
            }
            Stmt::Assign {
                target,
                field,
                op,
                value,
                line,
                col,
            } => {
                if loop_vars.contains(target.as_str()) {
                    return Err(verify_err(
                        file,
                        *line,
                        *col,
                        DiagnosticCode::Loop,
                        "cannot assign to loop induction variable",
                    ));
                }
                out.push_str(target);
                if let Some(f) = field {
                    out.push('.');
                    out.push_str(f);
                }
                if *op == "=" {
                    out.push_str(" = ");
                    emit_expr(file, fn_names, value, out)?;
                } else {
                    out.push_str(" = ");
                    out.push_str(target);
                    if let Some(f) = field {
                        out.push('.');
                        out.push_str(f);
                    }
                    let _ = write!(out, " {op} (");
                    emit_expr(file, fn_names, value, out)?;
                    out.push(')');
                }
                out.push_str(";\n");
            }
            Stmt::Return(expr) => {
                out.push_str("return ");
                emit_expr(file, fn_names, expr, out)?;
                out.push_str(";\n");
            }
            Stmt::If {
                cond,
                then_body,
                else_body,
            } => {
                out.push_str("if (");
                emit_expr(file, fn_names, cond, out)?;
                out.push_str(") {\n");
                emit_stmts(file, fn_names, then_body, indent + 1, loop_vars, out)?;
                for _ in 0..indent {
                    out.push_str("    ");
                }
                out.push('}');
                if let Some(eb) = else_body {
                    out.push_str(" else {\n");
                    emit_stmts(file, fn_names, eb, indent + 1, loop_vars, out)?;
                    for _ in 0..indent {
                        out.push_str("    ");
                    }
                    out.push('}');
                }
                out.push('\n');
            }
            Stmt::For {
                iter,
                limit,
                body,
                line,
                col,
            } => {
                if !loop_vars.is_empty() {
                    return Err(verify_err(
                        file,
                        *line,
                        *col,
                        DiagnosticCode::Loop,
                        "nested for loops exceed maximum loop nesting",
                    ));
                }
                let _ = loop_vars.insert(iter.as_str());
                let _ = writeln!(
                    out,
                    "for (var {iter}: i32 = 0; {iter} < {limit}; {iter} = {iter} + 1) {{"
                );
                let res = emit_stmts(file, fn_names, body, indent + 1, loop_vars, out);
                let _ = loop_vars.remove(iter.as_str());
                res?;
                for _ in 0..indent {
                    out.push_str("    ");
                }
                out.push_str("}\n");
            }
        }
        check_output_cap(file, out)?;
    }
    Ok(())
}

fn emit_expr(
    file: &str,
    fn_names: &BTreeSet<&str>,
    expr: &Expr,
    out: &mut String,
) -> Result<(), ShaderError> {
    check_output_cap(file, out)?;
    let res = match expr {
        Expr::Ident(name) | Expr::Literal(name) => {
            out.push_str(name);
            Ok(())
        }
        Expr::Field { base, name } => {
            emit_expr(file, fn_names, base, out)?;
            out.push('.');
            out.push_str(name);
            Ok(())
        }
        Expr::Unary { op, operand } => {
            out.push_str(op);
            out.push('(');
            emit_expr(file, fn_names, operand, out)?;
            out.push(')');
            Ok(())
        }
        Expr::Binary { op, lhs, rhs } => {
            out.push('(');
            emit_expr(file, fn_names, lhs, out)?;
            let _ = write!(out, " {op} ");
            emit_expr(file, fn_names, rhs, out)?;
            out.push(')');
            Ok(())
        }
        Expr::Call {
            name,
            args,
            line,
            col,
        } => {
            let lowered = if name == "fragment" {
                return Err(verify_err(
                    file,
                    *line,
                    *col,
                    DiagnosticCode::Resource,
                    "entry point 'fragment' cannot be called directly",
                ));
            } else if let Some(ty) = SnType::from_name(name) {
                ty.to_wgsl()
            } else if ALLOWED_BUILTINS.contains(&name.as_str()) || fn_names.contains(name.as_str())
            {
                name.as_str()
            } else {
                return Err(verify_err(
                    file,
                    *line,
                    *col,
                    DiagnosticCode::Resource,
                    format!(
                        "disallowed function call '{}' in pure .sn shader",
                        scrub_ident(name)
                    ),
                ));
            };
            out.push_str(lowered);
            out.push('(');
            for (idx, arg) in args.iter().enumerate() {
                if idx > 0 {
                    out.push_str(", ");
                }
                emit_expr(file, fn_names, arg, out)?;
            }
            out.push(')');
            Ok(())
        }
    };
    res?;
    check_output_cap(file, out)
}
