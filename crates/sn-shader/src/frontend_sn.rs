//! Phase-2 opt-in `.sn` (`! {}`) pure-effect shader kernel parser and WGSL lowerer.

mod ast;
mod lex;
mod lower;

use std::collections::BTreeSet;

use self::ast::{
    ALLOWED_FX_IMPORTS, Expr, FieldDecl, FnDecl, ParamDecl, Program, SnType, Stmt, binary_op,
};
use self::lex::{Tok, TokKind, lex, precheck_sn};
use self::lower::validate_and_lower;
use crate::types::{
    DiagnosticCode, MAX_LOOP_TRIP, MAX_NESTING_DEPTH, ShaderDiagnostic, ShaderError,
};

static EOF_TOK: Tok = Tok {
    kind: TokKind::Eof,
    line: 1,
    col: 1,
};

/// Parses a pure-effect `.sn` shader kernel and lowers it deterministically to WGSL.
pub fn lower_sn_to_wgsl(file: &str, source: &str) -> Result<String, ShaderError> {
    precheck_sn(file, source)?;
    let tokens = lex(file, source)?;
    let mut parser = Parser::new(file, &tokens);
    let program = parser.parse_program()?;
    validate_and_lower(file, &program)
}

pub(super) fn scrub_ident(raw: &str) -> String {
    crate::scrub::scrub_terminal_text(raw, 64)
}

fn verify_err(
    file: &str,
    line: u32,
    col: u32,
    code: DiagnosticCode,
    msg: impl Into<String>,
) -> ShaderError {
    ShaderError::verify(ShaderDiagnostic::simple(file, line, col, code, msg))
}

fn verify_bounded_err(
    file: &str,
    line: u32,
    col: u32,
    code: DiagnosticCode,
    bound: usize,
    actual: usize,
    msg: impl Into<String>,
) -> ShaderError {
    ShaderError::verify(ShaderDiagnostic::bounded(
        file,
        line,
        col,
        code,
        bound as u64,
        actual as u64,
        msg,
    ))
}

struct Parser<'a> {
    file: &'a str,
    tokens: &'a [Tok],
    pos: usize,
    depth: usize,
}

impl<'a> Parser<'a> {
    const fn new(file: &'a str, tokens: &'a [Tok]) -> Self {
        Self {
            file,
            tokens,
            pos: 0,
            depth: 0,
        }
    }

    fn peek(&self) -> &Tok {
        self.tokens
            .get(self.pos)
            .or_else(|| self.tokens.last())
            .unwrap_or(&EOF_TOK)
    }

    fn next(&mut self) -> Tok {
        let tok = self.peek().clone();
        if self.pos < self.tokens.len().saturating_sub(1) {
            self.pos += 1;
        }
        tok
    }

    fn enter_depth(&mut self, tok: &Tok) -> Result<(), ShaderError> {
        self.depth = self.depth.saturating_add(1);
        if self.depth > MAX_NESTING_DEPTH {
            return Err(verify_bounded_err(
                self.file,
                tok.line,
                tok.col,
                DiagnosticCode::Depth,
                MAX_NESTING_DEPTH,
                self.depth,
                "syntax nesting exceeds limit",
            ));
        }
        Ok(())
    }

    fn leave_depth(&mut self) {
        self.depth = self.depth.saturating_sub(1);
    }

    fn leave_depth_n(&mut self, count: usize) {
        self.depth = self.depth.saturating_sub(count);
    }

    fn expect(&mut self, expected: &TokKind, desc: &str) -> Result<Tok, ShaderError> {
        let tok = self.peek().clone();
        if &tok.kind == expected {
            Ok(self.next())
        } else {
            Err(verify_err(
                self.file,
                tok.line,
                tok.col,
                DiagnosticCode::Parse,
                format!("expected {desc}"),
            ))
        }
    }

    fn expect_ident(&mut self, desc: &str) -> Result<(String, u32, u32), ShaderError> {
        let tok = self.peek().clone();
        if let TokKind::Ident(name) = tok.kind {
            let _ = self.next();
            Ok((name, tok.line, tok.col))
        } else {
            Err(verify_err(
                self.file,
                tok.line,
                tok.col,
                DiagnosticCode::Parse,
                format!("expected {desc}"),
            ))
        }
    }

    fn parse_program(&mut self) -> Result<Program, ShaderError> {
        let mut saw_use = false;
        let mut uniforms: Option<Vec<FieldDecl>> = None;
        let mut functions = Vec::new();

        while self.peek().kind != TokKind::Eof {
            let tok = self.peek().clone();
            match &tok.kind {
                TokKind::Ident(kw) if kw == "use" => {
                    if uniforms.is_some() || !functions.is_empty() {
                        return Err(verify_err(
                            self.file,
                            tok.line,
                            tok.col,
                            DiagnosticCode::Parse,
                            "use fx::{...} import must appear before struct and fn declarations",
                        ));
                    }
                    if saw_use {
                        return Err(verify_err(
                            self.file,
                            tok.line,
                            tok.col,
                            DiagnosticCode::Parse,
                            "duplicate use fx::{...} import",
                        ));
                    }
                    saw_use = true;
                    self.parse_use_fx()?;
                }
                TokKind::Ident(kw) if kw == "struct" => {
                    if uniforms.is_some() {
                        return Err(verify_err(
                            self.file,
                            tok.line,
                            tok.col,
                            DiagnosticCode::Parse,
                            "only one struct Uniforms declaration is supported",
                        ));
                    }
                    uniforms = Some(self.parse_uniforms()?);
                }
                TokKind::Ident(kw) if kw == "fn" => functions.push(self.parse_fn()?),
                _ => {
                    return Err(verify_err(
                        self.file,
                        tok.line,
                        tok.col,
                        DiagnosticCode::Parse,
                        "expected use, struct, or fn at top level",
                    ));
                }
            }
        }
        Ok(Program {
            uniforms,
            functions,
        })
    }

    fn parse_use_fx(&mut self) -> Result<(), ShaderError> {
        let _ = self.next();
        let (module, line, col) = self.expect_ident("module name 'fx'")?;
        if module != "fx" {
            return Err(verify_err(
                self.file,
                line,
                col,
                DiagnosticCode::Resource,
                format!(
                    "disallowed import module '{}'; only 'fx' is allowed",
                    scrub_ident(&module)
                ),
            ));
        }
        let _ = self.expect(&TokKind::ColonColon, "'::'")?;
        let open = self.expect(&TokKind::LBrace, "'{'")?;
        let mut import_count = 0usize;
        while self.peek().kind != TokKind::RBrace {
            let (name, il, ic) = self.expect_ident("fx type name")?;
            if !ALLOWED_FX_IMPORTS.contains(&name.as_str()) {
                return Err(verify_err(
                    self.file,
                    il,
                    ic,
                    DiagnosticCode::Resource,
                    format!("disallowed fx import '{}'", scrub_ident(&name)),
                ));
            }
            import_count += 1;
            if self.peek().kind == TokKind::Comma {
                let _ = self.next();
            } else {
                break;
            }
        }
        let _ = self.expect(&TokKind::RBrace, "'}'")?;
        if import_count == 0 {
            return Err(verify_err(
                self.file,
                open.line,
                open.col,
                DiagnosticCode::Parse,
                "empty use fx::{} import is not allowed",
            ));
        }
        let _ = self.expect(&TokKind::Semi, "';'")?;
        Ok(())
    }

    fn parse_uniforms(&mut self) -> Result<Vec<FieldDecl>, ShaderError> {
        let _ = self.next();
        let (name, line, col) = self.expect_ident("struct name")?;
        if name != "Uniforms" {
            return Err(verify_err(
                self.file,
                line,
                col,
                DiagnosticCode::Resource,
                format!(
                    "disallowed struct '{}'; only 'Uniforms' is supported",
                    scrub_ident(&name)
                ),
            ));
        }
        let open = self.expect(&TokKind::LBrace, "'{'")?;
        let mut fields = Vec::new();
        let mut seen_fields = BTreeSet::new();
        while self.peek().kind != TokKind::RBrace {
            let (fname, fl, fc) = self.expect_ident("uniform field name")?;
            if !seen_fields.insert(fname.clone()) {
                return Err(verify_err(
                    self.file,
                    fl,
                    fc,
                    DiagnosticCode::Parse,
                    format!("duplicate uniform field '{}'", scrub_ident(&fname)),
                ));
            }
            let _ = self.expect(&TokKind::Colon, "':'")?;
            let (ty_name, tl, tc) = self.expect_ident("uniform field type")?;
            let ty = SnType::from_name(&ty_name)
                .filter(|t| t.is_uniform_allowed())
                .ok_or_else(|| {
                    verify_err(
                        self.file,
                        tl,
                        tc,
                        DiagnosticCode::Resource,
                        format!("disallowed uniform field type '{}'", scrub_ident(&ty_name)),
                    )
                })?;
            fields.push(FieldDecl { name: fname, ty });
            if self.peek().kind == TokKind::Comma {
                let _ = self.next();
            } else {
                break;
            }
        }
        let _ = self.expect(&TokKind::RBrace, "'}'")?;
        if fields.is_empty() {
            return Err(verify_err(
                self.file,
                open.line,
                open.col,
                DiagnosticCode::Parse,
                "struct Uniforms must declare at least one field",
            ));
        }
        if self.peek().kind == TokKind::Semi {
            let _ = self.next();
        }
        Ok(fields)
    }

    fn parse_fn(&mut self) -> Result<FnDecl, ShaderError> {
        let fn_tok = self.next();
        let (name, _, _) = self.expect_ident("function name")?;
        let _ = self.expect(&TokKind::LParen, "'('")?;
        let mut params = Vec::new();
        let mut seen_params = BTreeSet::new();
        while self.peek().kind != TokKind::RParen {
            let (pname, pl, pc) = self.expect_ident("parameter name")?;
            if !seen_params.insert(pname.clone()) {
                return Err(verify_err(
                    self.file,
                    pl,
                    pc,
                    DiagnosticCode::Parse,
                    format!("duplicate parameter '{}'", scrub_ident(&pname)),
                ));
            }
            let _ = self.expect(&TokKind::Colon, "':'")?;
            let ty = self.parse_type()?;
            params.push(ParamDecl { name: pname, ty });
            if self.peek().kind == TokKind::Comma {
                let _ = self.next();
            } else {
                break;
            }
        }
        let _ = self.expect(&TokKind::RParen, "')'")?;
        let _ = self.expect(&TokKind::Arrow, "'->'")?;
        let ret_ty = self.parse_type()?;

        let eff_tok = self.peek().clone();
        if eff_tok.kind != TokKind::Bang {
            return Err(verify_err(
                self.file,
                eff_tok.line,
                eff_tok.col,
                DiagnosticCode::Resource,
                "pure effect annotation '! {}' is required on shader functions",
            ));
        }
        let _ = self.next();
        let _ = self.expect(&TokKind::LBrace, "'{' after '!'")?;
        if self.peek().kind != TokKind::RBrace {
            let bad = self.peek().clone();
            return Err(verify_err(
                self.file,
                bad.line,
                bad.col,
                DiagnosticCode::Resource,
                "non-empty effect row is forbidden in pure shader kernels",
            ));
        }
        let _ = self.next();

        let body = self.parse_block()?;
        Ok(FnDecl {
            name,
            params,
            ret_ty,
            body,
            line: fn_tok.line,
            col: fn_tok.col,
        })
    }

    fn parse_type(&mut self) -> Result<SnType, ShaderError> {
        let (name, line, col) = self.expect_ident("type name")?;
        SnType::from_name(&name).ok_or_else(|| {
            verify_err(
                self.file,
                line,
                col,
                DiagnosticCode::Resource,
                format!("unsupported shader type '{}'", scrub_ident(&name)),
            )
        })
    }

    fn parse_block(&mut self) -> Result<Vec<Stmt>, ShaderError> {
        let open = self.expect(&TokKind::LBrace, "'{'")?;
        self.enter_depth(&open)?;
        let mut stmts = Vec::new();
        while self.peek().kind != TokKind::RBrace && self.peek().kind != TokKind::Eof {
            stmts.push(self.parse_stmt()?);
        }
        let _ = self.expect(&TokKind::RBrace, "'}'")?;
        self.leave_depth();
        Ok(stmts)
    }

    fn parse_stmt(&mut self) -> Result<Stmt, ShaderError> {
        let tok = self.peek().clone();
        match &tok.kind {
            TokKind::Ident(kw) if kw == "let" || kw == "var" => {
                let is_var = kw == "var";
                let _ = self.next();
                let mutable =
                    if !is_var && matches!(&self.peek().kind, TokKind::Ident(m) if m == "mut") {
                        let _ = self.next();
                        true
                    } else {
                        is_var
                    };
                let (name, _, _) = self.expect_ident("binding name")?;
                let ty = if self.peek().kind == TokKind::Colon {
                    let _ = self.next();
                    Some(self.parse_type()?)
                } else {
                    None
                };
                let _ = self.expect(&TokKind::Eq, "'='")?;
                let value = self.parse_expr(0)?;
                let _ = self.expect(&TokKind::Semi, "';'")?;
                Ok(Stmt::Let {
                    mutable,
                    name,
                    ty,
                    value,
                })
            }
            TokKind::Ident(kw) if kw == "return" => {
                let _ = self.next();
                let expr = self.parse_expr(0)?;
                let _ = self.expect(&TokKind::Semi, "';'")?;
                Ok(Stmt::Return(expr))
            }
            TokKind::Ident(kw) if kw == "if" => self.parse_if(),
            TokKind::Ident(kw) if kw == "for" => self.parse_for(),
            TokKind::Ident(name) => {
                let target = name.clone();
                let _ = self.next();
                let field = if self.peek().kind == TokKind::Dot {
                    let _ = self.next();
                    let (f, _, _) = self.expect_ident("field name")?;
                    Some(f)
                } else {
                    None
                };
                let op_tok = self.next();
                let op = match op_tok.kind {
                    TokKind::Eq => "=",
                    TokKind::PlusEq => "+",
                    TokKind::MinusEq => "-",
                    TokKind::StarEq => "*",
                    TokKind::SlashEq => "/",
                    _ => {
                        return Err(verify_err(
                            self.file,
                            op_tok.line,
                            op_tok.col,
                            DiagnosticCode::Parse,
                            "expected assignment operator",
                        ));
                    }
                };
                let value = self.parse_expr(0)?;
                let _ = self.expect(&TokKind::Semi, "';'")?;
                Ok(Stmt::Assign {
                    target,
                    field,
                    op,
                    value,
                    line: tok.line,
                    col: tok.col,
                })
            }
            _ => Err(verify_err(
                self.file,
                tok.line,
                tok.col,
                DiagnosticCode::Parse,
                "expected statement",
            )),
        }
    }

    fn parse_if(&mut self) -> Result<Stmt, ShaderError> {
        let if_tok = self.next();
        self.enter_depth(&if_tok)?;
        let cond = self.parse_expr(0)?;
        let then_body = self.parse_block()?;
        let else_body = if matches!(&self.peek().kind, TokKind::Ident(kw) if kw == "else") {
            let _ = self.next();
            if matches!(&self.peek().kind, TokKind::Ident(kw) if kw == "if") {
                Some(vec![self.parse_if()?])
            } else {
                Some(self.parse_block()?)
            }
        } else {
            None
        };
        self.leave_depth();
        Ok(Stmt::If {
            cond,
            then_body,
            else_body,
        })
    }

    fn parse_for(&mut self) -> Result<Stmt, ShaderError> {
        let for_tok = self.next();
        let (iter, _, _) = self.expect_ident("loop variable")?;
        let in_tok = self.next();
        if !matches!(&in_tok.kind, TokKind::Ident(kw) if kw == "in") {
            return Err(verify_err(
                self.file,
                in_tok.line,
                in_tok.col,
                DiagnosticCode::Loop,
                "expected 'in' in for loop",
            ));
        }
        let start_tok = self.next();
        if !matches!(&start_tok.kind, TokKind::Int(v) if v == "0") {
            return Err(verify_err(
                self.file,
                start_tok.line,
                start_tok.col,
                DiagnosticCode::Loop,
                "for loop range must start at literal 0",
            ));
        }
        let dots = self.peek().clone();
        if dots.kind != TokKind::DotDot {
            return Err(verify_err(
                self.file,
                dots.line,
                dots.col,
                DiagnosticCode::Loop,
                "expected '..' range in for loop",
            ));
        }
        let _ = self.next();
        let end_tok = self.next();
        let limit = match end_tok.kind {
            TokKind::Int(raw) if raw.bytes().all(|b| b.is_ascii_digit()) => {
                if raw.len() > 1 && raw.starts_with('0') {
                    return Err(verify_err(
                        self.file,
                        end_tok.line,
                        end_tok.col,
                        DiagnosticCode::Loop,
                        "for loop upper bound must not have leading zeros",
                    ));
                }
                raw.parse::<u32>().ok().filter(|v| *v <= i32::MAX as u32)
            }
            _ => None,
        }
        .ok_or_else(|| {
            verify_err(
                self.file,
                end_tok.line,
                end_tok.col,
                DiagnosticCode::Loop,
                "for loop upper bound must be a literal integer",
            )
        })?;
        if limit == 0 || limit > MAX_LOOP_TRIP {
            return Err(verify_bounded_err(
                self.file,
                end_tok.line,
                end_tok.col,
                DiagnosticCode::Loop,
                MAX_LOOP_TRIP as usize,
                limit as usize,
                "for loop trip count must be in 1..=16",
            ));
        }
        let body = self.parse_block()?;
        Ok(Stmt::For {
            iter,
            limit,
            body,
            line: for_tok.line,
            col: for_tok.col,
        })
    }

    fn parse_expr(&mut self, min_prec: u8) -> Result<Expr, ShaderError> {
        let mut lhs = self.parse_unary()?;
        let mut bin_depth = 0usize;
        loop {
            let tok = self.peek().clone();
            let Some((prec, op)) = binary_op(&tok.kind) else {
                break;
            };
            if prec < min_prec {
                break;
            }
            self.enter_depth(&tok)?;
            bin_depth += 1;
            let _ = self.next();
            let rhs = self.parse_expr(prec.saturating_add(1))?;
            lhs = Expr::Binary {
                op,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
            };
        }
        self.leave_depth_n(bin_depth);
        Ok(lhs)
    }

    fn parse_unary(&mut self) -> Result<Expr, ShaderError> {
        let tok = self.peek().clone();
        match tok.kind {
            TokKind::Minus => {
                self.enter_depth(&tok)?;
                let _ = self.next();
                let operand = self.parse_unary()?;
                self.leave_depth();
                Ok(Expr::Unary {
                    op: "-",
                    operand: Box::new(operand),
                })
            }
            TokKind::Bang => {
                self.enter_depth(&tok)?;
                let _ = self.next();
                let operand = self.parse_unary()?;
                self.leave_depth();
                Ok(Expr::Unary {
                    op: "!",
                    operand: Box::new(operand),
                })
            }
            _ => self.parse_postfix(),
        }
    }

    fn parse_postfix(&mut self) -> Result<Expr, ShaderError> {
        let mut expr = self.parse_primary()?;
        let mut dot_depth = 0usize;
        loop {
            match self.peek().kind {
                TokKind::Dot => {
                    let dot = self.next();
                    self.enter_depth(&dot)?;
                    dot_depth += 1;
                    let (name, _, _) = self.expect_ident("field or swizzle")?;
                    expr = Expr::Field {
                        base: Box::new(expr),
                        name,
                    };
                }
                TokKind::LBracket => {
                    let bad = self.peek().clone();
                    return Err(verify_err(
                        self.file,
                        bad.line,
                        bad.col,
                        DiagnosticCode::Resource,
                        "indexing is not supported in pure .sn shader kernels",
                    ));
                }
                _ => break,
            }
        }
        self.leave_depth_n(dot_depth);
        Ok(expr)
    }

    fn parse_primary(&mut self) -> Result<Expr, ShaderError> {
        let tok = self.peek().clone();
        match tok.kind {
            TokKind::Float(v) | TokKind::Int(v) => {
                let _ = self.next();
                Ok(Expr::Literal(v))
            }
            TokKind::Ident(name) if name == "true" || name == "false" => {
                let _ = self.next();
                Ok(Expr::Literal(name))
            }
            TokKind::Ident(name) => {
                let _ = self.next();
                if self.peek().kind == TokKind::LParen {
                    let open = self.next();
                    self.enter_depth(&open)?;
                    let mut args = Vec::new();
                    while self.peek().kind != TokKind::RParen {
                        args.push(self.parse_expr(0)?);
                        if self.peek().kind == TokKind::Comma {
                            let _ = self.next();
                        } else {
                            break;
                        }
                    }
                    let _ = self.expect(&TokKind::RParen, "')'")?;
                    self.leave_depth();
                    Ok(Expr::Call {
                        name,
                        args,
                        line: tok.line,
                        col: tok.col,
                    })
                } else {
                    Ok(Expr::Ident(name))
                }
            }
            TokKind::LParen => {
                let open = self.next();
                self.enter_depth(&open)?;
                let inner = self.parse_expr(0)?;
                let _ = self.expect(&TokKind::RParen, "')'")?;
                self.leave_depth();
                Ok(inner)
            }
            _ => Err(verify_err(
                self.file,
                tok.line,
                tok.col,
                DiagnosticCode::Parse,
                "expected expression",
            )),
        }
    }
}
