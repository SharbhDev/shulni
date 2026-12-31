//! Wave 0 Shulni (`.sn`) lexer, recursive-descent parser, AST, and canonical formatter.

use std::fmt;

/// Source byte span with 1-based line and column coordinates and 0-based byte offsets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub line: usize,
    pub col: usize,
    pub end_line: usize,
    pub start_byte: usize,
    pub end_byte: usize,
}

impl Span {
    pub fn single(line: usize, col: usize) -> Self {
        Self {
            line,
            col,
            end_line: line,
            start_byte: 0,
            end_byte: 0,
        }
    }

    pub fn with_bytes(
        line: usize,
        col: usize,
        end_line: usize,
        start_byte: usize,
        end_byte: usize,
    ) -> Self {
        Self {
            line,
            col,
            end_line,
            start_byte,
            end_byte,
        }
    }
}

/// Structured compiler diagnostic shared by frontend, IR, C11, and CAS stages.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    pub code: String,
    pub file: String,
    pub span: Span,
    pub fn_name: String,
    pub message: String,
    pub fix_kind: FixKind,
    pub delta: String,
}

/// Diagnostic remediation class per `specs/sn.md` §5.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FixKind {
    Mechanical,
    SignatureWidening,
    CapabilityChange,
    ContractChange,
    StaleHandle,
    SplitRequired,
    PqcUnsafe,
}

impl FixKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Mechanical => "mechanical",
            Self::SignatureWidening => "signature_widening",
            Self::CapabilityChange => "capability_change",
            Self::ContractChange => "contract_change",
            Self::StaleHandle => "stale_handle",
            Self::SplitRequired => "split_required",
            Self::PqcUnsafe => "pqc_unsafe",
        }
    }

    pub fn auto_fixable(self) -> bool {
        matches!(self, Self::Mechanical)
    }

    pub fn requires_human_approval(self) -> bool {
        matches!(
            self,
            Self::SignatureWidening
                | Self::CapabilityChange
                | Self::ContractChange
                | Self::PqcUnsafe
        )
    }
}

/// Wave 0 declared effect identifiers (`specs/sn.md` §2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Effect {
    Alloc,
    BlockFfi,
    Entropy,
    Io,
    PqcKem,
    PqcSign,
    Task,
    Timer,
}

impl Effect {
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "Alloc" => Some(Self::Alloc),
            "BlockFfi" => Some(Self::BlockFfi),
            "Entropy" => Some(Self::Entropy),
            "Io" => Some(Self::Io),
            "PqcKem" => Some(Self::PqcKem),
            "PqcSign" => Some(Self::PqcSign),
            "Task" => Some(Self::Task),
            "Timer" => Some(Self::Timer),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Alloc => "Alloc",
            Self::BlockFfi => "BlockFfi",
            Self::Entropy => "Entropy",
            Self::Io => "Io",
            Self::PqcKem => "PqcKem",
            Self::PqcSign => "PqcSign",
            Self::Task => "Task",
            Self::Timer => "Timer",
        }
    }

    pub fn is_yielding(self) -> bool {
        matches!(self, Self::Io | Self::Timer | Self::Task | Self::BlockFfi)
    }
}

/// Surface type syntax.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ty {
    Named(String),
    Generic(String, Vec<Ty>),
    Array(Box<Ty>, usize),
    ArrayParam(Box<Ty>, String),
    ConstInt(usize),
    Ref { is_mut: bool, inner: Box<Ty> },
}

impl fmt::Display for Ty {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Named(n) => f.write_str(n),
            Self::Generic(n, args) => {
                write!(f, "{n}<")?;
                for (i, a) in args.iter().enumerate() {
                    if i > 0 {
                        f.write_str(", ")?;
                    }
                    write!(f, "{a}")?;
                }
                f.write_str(">")
            }
            Self::Array(inner, len) => write!(f, "[{inner}; {len}]"),
            Self::ArrayParam(inner, param) => write!(f, "[{inner}; {param}]"),
            Self::ConstInt(n) => write!(f, "{n}"),
            Self::Ref { is_mut, inner } => {
                if *is_mut {
                    write!(f, "&mut {inner}")
                } else {
                    write!(f, "&{inner}")
                }
            }
        }
    }
}

impl Ty {
    pub fn contains_secret(&self) -> bool {
        match self {
            Self::Named(n) => n == "Secret",
            Self::Generic(n, args) => n == "Secret" || args.iter().any(Self::contains_secret),
            Self::Array(inner, _) | Self::ArrayParam(inner, _) | Self::Ref { inner, .. } => {
                inner.contains_secret()
            }
            Self::ConstInt(_) => false,
        }
    }

    pub fn contains_ref(&self) -> bool {
        match self {
            Self::Named(_) | Self::ConstInt(_) => false,
            Self::Generic(_, args) => args.iter().any(Self::contains_ref),
            Self::Array(inner, _) | Self::ArrayParam(inner, _) => inner.contains_ref(),
            Self::Ref { .. } => true,
        }
    }
}

/// Function or extern parameter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Param {
    pub name: String,
    pub ty: Ty,
}

/// Struct field.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Field {
    pub name: String,
    pub ty: Ty,
}

/// Enum variant.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Variant {
    pub name: String,
    pub payload: Option<Ty>,
}

/// Unified item attributes (`@allow_secret`, `@crypto_leaf`, `@no_trap`, `@trusted_extern`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ItemAttrs {
    pub is_allow_secret: bool,
    pub is_crypto_leaf: bool,
    pub is_no_trap: bool,
    pub is_trusted_extern: bool,
}

impl ItemAttrs {
    pub fn is_empty(self) -> bool {
        !self.is_allow_secret && !self.is_crypto_leaf && !self.is_no_trap && !self.is_trusted_extern
    }

    /// Returns enabled attribute names in canonical alphabetical order.
    pub fn canonical_names(self) -> Vec<&'static str> {
        let mut names = Vec::new();
        if self.is_allow_secret {
            names.push("allow_secret");
        }
        if self.is_crypto_leaf {
            names.push("crypto_leaf");
        }
        if self.is_no_trap {
            names.push("no_trap");
        }
        if self.is_trusted_extern {
            names.push("trusted_extern");
        }
        names
    }
}

/// Contract clause (`requires` or `ensures`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Contract {
    pub is_ensures: bool,
    pub expr: Expr,
    pub fallback: Option<Expr>,
    pub span: Span,
}

/// Binary operator.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    BitAnd,
    BitOr,
    BitXor,
    Shl,
    Shr,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
}

impl BinOp {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Add => "+",
            Self::Sub => "-",
            Self::Mul => "*",
            Self::Div => "/",
            Self::Rem => "%",
            Self::BitAnd => "&",
            Self::BitOr => "|",
            Self::BitXor => "^",
            Self::Shl => "<<",
            Self::Shr => ">>",
            Self::Eq => "==",
            Self::Ne => "!=",
            Self::Lt => "<",
            Self::Le => "<=",
            Self::Gt => ">",
            Self::Ge => ">=",
            Self::And => "&&",
            Self::Or => "||",
        }
    }

    pub fn precedence(self) -> u8 {
        match self {
            Self::Or => 1,
            Self::And => 2,
            Self::Eq | Self::Ne => 3,
            Self::Lt | Self::Le | Self::Gt | Self::Ge => 4,
            Self::BitOr => 5,
            Self::BitXor => 6,
            Self::BitAnd => 7,
            Self::Shl | Self::Shr => 8,
            Self::Add | Self::Sub => 9,
            Self::Mul | Self::Div | Self::Rem => 10,
        }
    }
}

/// Unary operator.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnOp {
    Not,
    Neg,
    BitNot,
}

impl UnOp {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Not => "!",
            Self::Neg => "-",
            Self::BitNot => "~",
        }
    }
}

/// Assignment operator.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AssignOp {
    Assign,
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    BitAnd,
    BitOr,
    BitXor,
    Shl,
    Shr,
}

impl AssignOp {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Assign => "=",
            Self::Add => "+=",
            Self::Sub => "-=",
            Self::Mul => "*=",
            Self::Div => "/=",
            Self::Rem => "%=",
            Self::BitAnd => "&=",
            Self::BitOr => "|=",
            Self::BitXor => "^=",
            Self::Shl => "<<=",
            Self::Shr => ">>=",
        }
    }

    pub fn to_bin_op(self) -> Option<BinOp> {
        match self {
            Self::Assign => None,
            Self::Add => Some(BinOp::Add),
            Self::Sub => Some(BinOp::Sub),
            Self::Mul => Some(BinOp::Mul),
            Self::Div => Some(BinOp::Div),
            Self::Rem => Some(BinOp::Rem),
            Self::BitAnd => Some(BinOp::BitAnd),
            Self::BitOr => Some(BinOp::BitOr),
            Self::BitXor => Some(BinOp::BitXor),
            Self::Shl => Some(BinOp::Shl),
            Self::Shr => Some(BinOp::Shr),
        }
    }
}

/// Surface statement.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stmt {
    Let {
        name: String,
        ty: Option<Ty>,
        value: Expr,
        span: Span,
    },
    Assign {
        name: String,
        fields: Vec<String>,
        op: AssignOp,
        value: Expr,
        span: Span,
    },
    IndexAssign {
        name: String,
        fields: Vec<String>,
        index: Expr,
        op: AssignOp,
        value: Expr,
        span: Span,
    },
    While {
        cond: Expr,
        body: Vec<Stmt>,
        span: Span,
    },
    ForRange {
        var: String,
        start: Expr,
        end: Expr,
        body: Vec<Stmt>,
        span: Span,
    },
    Return {
        value: Option<Expr>,
        span: Span,
    },
    Break(Span),
    Continue(Span),
    Expr(Expr),
}

/// Pattern arm inside a `match` expression.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MatchArm {
    pub pat: String,
    pub binding: Option<String>,
    pub expr: Expr,
}

/// Surface expression.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Expr {
    Int(u64, Span),
    Bool(bool, Span),
    Str(String, Span),
    Ident(String, Span),
    Call {
        callee: String,
        type_args: Vec<Ty>,
        args: Vec<Expr>,
        span: Span,
    },
    MethodCall {
        receiver: Box<Expr>,
        method: String,
        args: Vec<Expr>,
        span: Span,
    },
    Field {
        target: Box<Expr>,
        name: String,
        span: Span,
    },
    Index {
        target: Box<Expr>,
        index: Box<Expr>,
        span: Span,
    },
    ArrayLit(Vec<Expr>, Span),
    ArrayRepeat {
        value: Box<Expr>,
        len: usize,
        len_param: Option<String>,
        span: Span,
    },
    StructLit {
        name: String,
        type_args: Vec<Ty>,
        fields: Vec<(String, Expr)>,
        span: Span,
    },
    Bin {
        op: BinOp,
        lhs: Box<Expr>,
        rhs: Box<Expr>,
        span: Span,
    },
    Unary {
        op: UnOp,
        expr: Box<Expr>,
        span: Span,
    },
    Borrow {
        is_mut: bool,
        target: Box<Expr>,
        span: Span,
    },
    Try(Box<Expr>, Span),
    If {
        cond: Box<Expr>,
        then_body: Vec<Stmt>,
        else_body: Vec<Stmt>,
        span: Span,
    },
    Loop {
        body: Vec<Stmt>,
        span: Span,
    },
    Match {
        scrutinee: Box<Expr>,
        arms: Vec<MatchArm>,
        span: Span,
    },
}

impl Expr {
    pub fn span(&self) -> Span {
        match self {
            Self::Int(_, s)
            | Self::Bool(_, s)
            | Self::Str(_, s)
            | Self::Ident(_, s)
            | Self::Call { span: s, .. }
            | Self::MethodCall { span: s, .. }
            | Self::Field { span: s, .. }
            | Self::Index { span: s, .. }
            | Self::ArrayLit(_, s)
            | Self::ArrayRepeat { span: s, .. }
            | Self::StructLit { span: s, .. }
            | Self::Bin { span: s, .. }
            | Self::Unary { span: s, .. }
            | Self::Borrow { span: s, .. }
            | Self::Try(_, s)
            | Self::If { span: s, .. }
            | Self::Loop { span: s, .. }
            | Self::Match { span: s, .. } => *s,
        }
    }
}

/// Generic type or integer const parameter (`T`, `T: Bound`, `const N: U32`, or `N: U32`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TypeParam {
    pub name: String,
    pub bound: Option<String>,
    pub is_const: bool,
}

/// Method signature inside a closed static `interface` declaration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InterfaceMethod {
    pub name: String,
    pub params: Vec<Param>,
    pub ret_ty: Ty,
    pub effects: Option<Vec<Effect>>,
    pub span: Span,
}

/// Closed static interface declaration (`interface Name { fn ... }`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InterfaceDecl {
    pub is_pub: bool,
    pub name: String,
    pub methods: Vec<InterfaceMethod>,
    pub span: Span,
}

/// Interface implementation block (`impl Interface for Type { fn ... }`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImplDecl {
    pub interface_name: String,
    pub target_ty: Ty,
    pub methods: Vec<FnDecl>,
    pub span: Span,
}

/// Top-level function declaration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FnDecl {
    pub is_pub: bool,
    pub attrs: ItemAttrs,
    pub origin_module: String,
    pub name: String,
    pub type_params: Vec<TypeParam>,
    pub params: Vec<Param>,
    pub ret_ty: Ty,
    pub effects: Option<Vec<Effect>>,
    pub contracts: Vec<Contract>,
    pub body: Vec<Stmt>,
    pub span: Span,
}

/// Top-level struct declaration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StructDecl {
    pub is_pub: bool,
    pub name: String,
    pub type_params: Vec<TypeParam>,
    pub fields: Vec<Field>,
    pub span: Span,
}

/// Top-level enum declaration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EnumDecl {
    pub is_pub: bool,
    pub name: String,
    pub type_params: Vec<TypeParam>,
    pub variants: Vec<Variant>,
    pub span: Span,
}

/// Top-level constant declaration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConstDecl {
    pub is_pub: bool,
    pub name: String,
    pub ty: Ty,
    pub value: Expr,
    pub span: Span,
}

/// Top-level `extern fn` declaration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExternDecl {
    pub name: String,
    pub params: Vec<Param>,
    pub ret_ty: Ty,
    pub effects: Vec<Effect>,
    pub attrs: ItemAttrs,
    pub span: Span,
}

/// Top-level module import (`use path::to::item [as alias]`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UseDecl {
    pub is_pub: bool,
    pub path: Vec<String>,
    pub alias: Option<String>,
    pub span: Span,
}

/// Parsed `.sn` module.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Module {
    pub file: String,
    pub uses: Vec<UseDecl>,
    pub structs: Vec<StructDecl>,
    pub enums: Vec<EnumDecl>,
    pub interfaces: Vec<InterfaceDecl>,
    pub consts: Vec<ConstDecl>,
    pub externs: Vec<ExternDecl>,
    pub functions: Vec<FnDecl>,
    pub impls: Vec<ImplDecl>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum TokKind<'a> {
    Ident(&'a str),
    Int(u64),
    Str(String),
    LBrace,
    RBrace,
    LParen,
    RParen,
    LBracket,
    RBracket,
    Comma,
    Colon,
    Semi,
    DotDot,
    Dot,
    Bang,
    Question,
    Arrow,
    FatArrow,
    Eq,
    PlusEq,
    MinusEq,
    StarEq,
    SlashEq,
    PercentEq,
    AmpEq,
    PipeEq,
    CaretEq,
    ShlEq,
    ShrEq,
    EqEq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    Amp,
    Pipe,
    Caret,
    Tilde,
    Shl,
    Shr,
    AndAnd,
    OrOr,
    At,
    Eof,
}

#[derive(Clone, Debug)]
struct Tok<'a> {
    kind: TokKind<'a>,
    span: Span,
}

/// Lexes `src` and returns the total token count (including trailing `Eof`) for Stage 2 parity (`G8`).
pub fn lex_token_count(file: &str, src: &str) -> Result<usize, Vec<Diagnostic>> {
    let toks = lex(file, src)?;
    Ok(toks.len())
}

fn lex<'a>(file: &str, src: &'a str) -> Result<Vec<Tok<'a>>, Vec<Diagnostic>> {
    if let Some((byte_off, line, col, ch)) = crate::depot::find_forbidden_source_unicode(src) {
        return Err(vec![diag(
            "SN_ASSURE_UNICODE",
            file,
            Span::with_bytes(line, col, line, byte_off, byte_off + ch.len_utf8()),
            "",
            &format!(
                "Forbidden control or invisible Unicode character U+{:04X}.",
                ch as u32
            ),
            FixKind::Mechanical,
        )]);
    }
    let bytes = src.as_bytes();
    let mut i = 0usize;
    let mut line = 1usize;
    let mut col = 1usize;
    let mut out = Vec::with_capacity(src.len() / 4);
    let mut errs = Vec::new();

    while i < bytes.len() {
        let ch = bytes[i] as char;
        if ch == ' ' || ch == '\t' || ch == '\r' {
            i += 1;
            col += 1;
            continue;
        }
        if ch == '\n' {
            i += 1;
            line += 1;
            col = 1;
            continue;
        }
        if ch == '/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        let start_byte = i;
        let span = Span::with_bytes(line, col, line, start_byte, start_byte);
        let next = if i + 1 < bytes.len() {
            bytes[i + 1] as char
        } else {
            '\0'
        };
        let next2 = if i + 2 < bytes.len() {
            bytes[i + 2] as char
        } else {
            '\0'
        };
        let three = match (ch, next, next2) {
            ('<', '<', '=') => Some(TokKind::ShlEq),
            ('>', '>', '=') => Some(TokKind::ShrEq),
            _ => None,
        };
        if let Some(kind) = three {
            i += 3;
            col += 3;
            out.push(Tok {
                kind,
                span: Span::with_bytes(span.line, span.col, line, start_byte, i),
            });
            continue;
        }
        let two = match (ch, next) {
            ('-', '>') => Some(TokKind::Arrow),
            ('=', '>') => Some(TokKind::FatArrow),
            ('=', '=') => Some(TokKind::EqEq),
            ('!', '=') => Some(TokKind::Ne),
            ('<', '=') => Some(TokKind::Le),
            ('>', '=') => Some(TokKind::Ge),
            ('+', '=') => Some(TokKind::PlusEq),
            ('-', '=') => Some(TokKind::MinusEq),
            ('*', '=') => Some(TokKind::StarEq),
            ('/', '=') => Some(TokKind::SlashEq),
            ('%', '=') => Some(TokKind::PercentEq),
            ('&', '=') => Some(TokKind::AmpEq),
            ('|', '=') => Some(TokKind::PipeEq),
            ('^', '=') => Some(TokKind::CaretEq),
            ('<', '<') => Some(TokKind::Shl),
            ('>', '>') => Some(TokKind::Shr),
            ('&', '&') => Some(TokKind::AndAnd),
            ('|', '|') => Some(TokKind::OrOr),
            ('.', '.') => Some(TokKind::DotDot),
            _ => None,
        };
        if let Some(kind) = two {
            i += 2;
            col += 2;
            out.push(Tok {
                kind,
                span: Span::with_bytes(span.line, span.col, line, start_byte, i),
            });
            continue;
        }
        let one = match ch {
            '{' => Some(TokKind::LBrace),
            '}' => Some(TokKind::RBrace),
            '(' => Some(TokKind::LParen),
            ')' => Some(TokKind::RParen),
            '[' => Some(TokKind::LBracket),
            ']' => Some(TokKind::RBracket),
            ',' => Some(TokKind::Comma),
            ':' => Some(TokKind::Colon),
            ';' => Some(TokKind::Semi),
            '.' => Some(TokKind::Dot),
            '!' => Some(TokKind::Bang),
            '?' => Some(TokKind::Question),
            '=' => Some(TokKind::Eq),
            '<' => Some(TokKind::Lt),
            '>' => Some(TokKind::Gt),
            '+' => Some(TokKind::Plus),
            '-' => Some(TokKind::Minus),
            '*' => Some(TokKind::Star),
            '/' => Some(TokKind::Slash),
            '%' => Some(TokKind::Percent),
            '&' => Some(TokKind::Amp),
            '|' => Some(TokKind::Pipe),
            '^' => Some(TokKind::Caret),
            '~' => Some(TokKind::Tilde),
            '@' => Some(TokKind::At),
            _ => None,
        };
        if let Some(kind) = one {
            i += 1;
            col += 1;
            out.push(Tok {
                kind,
                span: Span::with_bytes(span.line, span.col, line, start_byte, i),
            });
            continue;
        }
        if ch == '"' {
            i += 1;
            col += 1;
            let mut s = String::new();
            let mut closed = false;
            while i < bytes.len() {
                // `i` stays on a char boundary: decode UTF-8, not one byte per char.
                let Some(c) = src[i..].chars().next() else {
                    break;
                };
                if c == '"' {
                    i += 1;
                    col += 1;
                    closed = true;
                    break;
                }
                if c == '\\' && i + 1 < bytes.len() {
                    let Some(esc) = src[i + 1..].chars().next() else {
                        break;
                    };
                    let mapped = match esc {
                        'n' => '\n',
                        'r' => '\r',
                        't' => '\t',
                        '\\' => '\\',
                        '"' => '"',
                        other => other,
                    };
                    s.push(mapped);
                    i += 1 + esc.len_utf8();
                    if esc == '\n' {
                        line += 1;
                        col = 1;
                    } else {
                        col += 1 + esc.len_utf8();
                    }
                } else {
                    if c == '\n' {
                        line += 1;
                        col = 1;
                    } else {
                        col += c.len_utf8();
                    }
                    s.push(c);
                    i += c.len_utf8();
                }
            }
            if !closed {
                errs.push(diag(
                    crate::catalog::DIAG_LEX_UNTERM_STR,
                    file,
                    Span::with_bytes(span.line, span.col, line, start_byte, i),
                    "",
                    "Unterminated string literal.",
                    FixKind::Mechanical,
                ));
            } else {
                out.push(Tok {
                    kind: TokKind::Str(s),
                    span: Span::with_bytes(span.line, span.col, line, start_byte, i),
                });
            }
            continue;
        }
        if ch.is_ascii_digit() {
            if ch == '0'
                && i + 1 < bytes.len()
                && matches!(bytes[i + 1], b'x' | b'X' | b'b' | b'B' | b'o' | b'O')
            {
                let radix = match bytes[i + 1] {
                    b'x' | b'X' => 16u32,
                    b'b' | b'B' => 2u32,
                    _ => 8u32,
                };
                i += 2;
                col += 2;
                let mut digits = String::new();
                let mut invalid_digit = false;
                while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                    let c = bytes[i] as char;
                    if c != '_' {
                        if !c.is_digit(radix) {
                            invalid_digit = true;
                        }
                        digits.push(c);
                    }
                    i += 1;
                    col += 1;
                }
                let tok_span = Span::with_bytes(span.line, span.col, line, start_byte, i);
                if digits.is_empty() || invalid_digit {
                    errs.push(diag(
                        crate::catalog::DIAG_LEX_INT_LITERAL,
                        file,
                        tok_span,
                        "",
                        "Invalid radix integer literal.",
                        FixKind::Mechanical,
                    ));
                } else {
                    match u64::from_str_radix(&digits, radix) {
                        Ok(n) => out.push(Tok {
                            kind: TokKind::Int(n),
                            span: tok_span,
                        }),
                        Err(_) => errs.push(diag(
                            crate::catalog::DIAG_LEX_INT_RANGE,
                            file,
                            tok_span,
                            "",
                            "Integer literal exceeds u64 range.",
                            FixKind::Mechanical,
                        )),
                    }
                }
                continue;
            }
            let mut value = Some(0u64);
            while let Some(&digit) = bytes.get(i) {
                match digit {
                    b'0'..=b'9' => {
                        value = value
                            .and_then(|n| n.checked_mul(10)?.checked_add(u64::from(digit - b'0')));
                    }
                    b'_' => {}
                    _ => break,
                }
                i += 1;
                col += 1;
            }
            let tok_span = Span::with_bytes(span.line, span.col, line, start_byte, i);
            match value {
                Some(n) => out.push(Tok {
                    kind: TokKind::Int(n),
                    span: tok_span,
                }),
                None => errs.push(diag(
                    crate::catalog::DIAG_LEX_INT_RANGE,
                    file,
                    tok_span,
                    "",
                    "Integer literal exceeds u64 range.",
                    FixKind::Mechanical,
                )),
            }
            continue;
        }
        if ch.is_ascii_alphabetic() || ch == '_' {
            let start = i;
            while i < bytes.len() {
                let c = bytes[i] as char;
                if c.is_ascii_alphanumeric() || c == '_' {
                    i += 1;
                    col += 1;
                } else {
                    break;
                }
            }
            let word = &src[start..i];
            let tok_span = Span::with_bytes(span.line, span.col, line, start, i);
            if matches!(
                word,
                "async" | "await" | "unsafe" | "macro" | "dyn" | "yield" | "goto" | "setjmp"
            ) {
                errs.push(diag(
                    crate::catalog::DIAG_SYN_FORBIDDEN_KW,
                    file,
                    tok_span,
                    "",
                    &format!("Keyword '{word}' is forbidden in Shulini Wave 0."),
                    FixKind::Mechanical,
                ));
                continue;
            }
            out.push(Tok {
                kind: TokKind::Ident(word),
                span: tok_span,
            });
            continue;
        }
        let bad_ch = src[i..].chars().next().unwrap_or(ch);
        let ch_len = bad_ch.len_utf8();
        let display = if bad_ch.is_control() || crate::backend_common::is_bidi_or_invisible(bad_ch)
        {
            bad_ch.escape_default().to_string()
        } else {
            bad_ch.to_string()
        };
        errs.push(diag(
            crate::catalog::DIAG_LEX_BAD_CHAR,
            file,
            Span::with_bytes(span.line, span.col, line, start_byte, start_byte + ch_len),
            "",
            &format!("Unexpected character '{display}'."),
            FixKind::Mechanical,
        ));
        i += ch_len;
        col += ch_len;
    }

    if !errs.is_empty() {
        return Err(errs);
    }
    out.push(Tok {
        kind: TokKind::Eof,
        span: Span::with_bytes(line, col, line, bytes.len(), bytes.len()),
    });
    Ok(out)
}

fn diag(
    code: &str,
    file: &str,
    span: Span,
    fn_name: &str,
    message: &str,
    fix_kind: FixKind,
) -> Diagnostic {
    Diagnostic {
        code: code.to_owned(),
        file: file.to_owned(),
        span,
        fn_name: fn_name.to_owned(),
        message: message.to_owned(),
        fix_kind,
        delta: String::new(),
    }
}

/// Maximum tree depth that the parser accepts (`SYN_NEST_DEPTH`).
///
/// Each expression node, statement, type node, and pair of parentheses adds
/// one level. A function-body statement, contract, constant value, and each
/// item-level type (signature, struct field, enum payload, impl target,
/// interface, and constant types) starts at level 1. An `else if` costs 2
/// levels (a `Stmt::Expr` that holds the nested `If`), so an else-if ladder in
/// a function body accepts at most 255 `if` keywords (1 `if` and 254
/// `else if`).
///
/// `node_start` checks the open level count at the start of `parse_stmt`,
/// `parse_unary`, `parse_primary`, and `parse_ty_tree`. `level` checks the
/// full height before the parser boxes any node, which is the only check for
/// binary and postfix nodes. Thus the parser never builds a deeper AST and its
/// own recursion stays proportional to the bound. Passes
/// that recurse over the AST (`mono`, `ir`, the C11 and WASM emitters, the
/// formatter, and `Drop`) therefore also stay proportional to the bound.
///
/// The limit is sized for the 64 MiB `srx-sn` CLI thread stack
/// (`MAIN_STACK_BYTES` in `main.rs`). A caller that parses on a smaller stack
/// can still overflow below this limit.
///
/// Measurement on the 64 MiB thread without this bound: the shallowest stack
/// overflow of any pass is above 1,670 levels in a debug build
/// (`c11::FnLowerCtx::lower_expr_expected` on a flat `+` chain) and above
/// 17,287 levels in a release build (nested calls). 512 keeps more than 3x
/// debug headroom.
pub const MAX_TREE_DEPTH: usize = 512;

enum ArrayBody {
    List(Vec<Expr>),
    Repeat(Expr, usize, Option<String>),
}

enum Prefix {
    Op(UnOp),
    Borrow,
}

struct PathHead {
    name: String,
    type_args: Vec<Ty>,
    type_args_height: usize,
    span: Span,
}

struct IfParts {
    cond: Expr,
    then_body: Vec<Stmt>,
    else_body: Vec<Stmt>,
    height: usize,
}

struct Parser<'a> {
    file: &'a str,
    toks: Vec<Tok<'a>>,
    pos: usize,
    allow_struct_lit: bool,
    /// Tree levels whose children the parser reads now and whose nodes it
    /// builds later (see [`MAX_TREE_DEPTH`]).
    open_levels: usize,
}

#[allow(clippy::result_large_err)]
impl<'a> Parser<'a> {
    fn peek(&self) -> &Tok<'a> {
        let idx = self.pos.min(self.toks.len().saturating_sub(1));
        &self.toks[idx]
    }

    fn depth_error(&self, span: Span) -> Diagnostic {
        diag(
            crate::catalog::DIAG_SYN_NEST_DEPTH,
            self.file,
            span,
            "",
            &format!(
                "Tree depth exceeds the limit of {MAX_TREE_DEPTH} levels. Split deep expressions into 'let' bindings, and deep types or nested blocks into smaller items or functions."
            ),
            FixKind::SplitRequired,
        )
    }

    /// Parses the children of a tree level that the caller builds after
    /// `parse` returns. The open level count is the single restore point for
    /// depth state, so it is correct on success and on error.
    fn child<T>(
        &mut self,
        parse: impl FnOnce(&mut Self) -> Result<T, Diagnostic>,
    ) -> Result<T, Diagnostic> {
        self.open_levels += 1;
        let out = parse(self);
        self.open_levels -= 1;
        out
    }

    /// Rejects a node that starts below `MAX_TREE_DEPTH` or more open levels,
    /// because its depth is at least the open level count plus one. Each
    /// recursive parser cycle passes through [`Self::child`] and then this
    /// check, so parser recursion stays proportional to the tree depth.
    fn node_start(&self) -> Result<(), Diagnostic> {
        if self.open_levels >= MAX_TREE_DEPTH {
            return Err(self.depth_error(self.peek().span));
        }
        Ok(())
    }

    /// Returns the height of a level whose tallest child has height
    /// `child_height` (`0` for a leaf). Rejects the level before the caller
    /// boxes it if the open ancestor levels plus this height exceed the limit.
    fn level(&self, child_height: usize, span: Span) -> Result<usize, Diagnostic> {
        let height = child_height + 1;
        if self.open_levels + height > MAX_TREE_DEPTH {
            return Err(self.depth_error(span));
        }
        Ok(height)
    }

    fn expect_ty_gt(&mut self) -> Result<(), Diagnostic> {
        let idx = self.pos.min(self.toks.len().saturating_sub(1));
        if matches!(self.toks[idx].kind, TokKind::Gt) {
            self.bump();
            Ok(())
        } else if matches!(self.toks[idx].kind, TokKind::Shr) {
            self.toks[idx].kind = TokKind::Gt;
            self.toks[idx].span.col = self.toks[idx].span.col.saturating_add(1);
            Ok(())
        } else {
            let tok = self.toks[idx].clone();
            Err(diag(
                crate::catalog::DIAG_SYN_EXPECTED,
                self.file,
                tok.span,
                "",
                &format!("Expected {:?}, found {:?}.", TokKind::Gt, tok.kind),
                FixKind::Mechanical,
            ))
        }
    }

    fn assign_op_of(kind: &TokKind<'_>) -> Option<AssignOp> {
        match kind {
            TokKind::Eq => Some(AssignOp::Assign),
            TokKind::PlusEq => Some(AssignOp::Add),
            TokKind::MinusEq => Some(AssignOp::Sub),
            TokKind::StarEq => Some(AssignOp::Mul),
            TokKind::SlashEq => Some(AssignOp::Div),
            TokKind::PercentEq => Some(AssignOp::Rem),
            TokKind::AmpEq => Some(AssignOp::BitAnd),
            TokKind::PipeEq => Some(AssignOp::BitOr),
            TokKind::CaretEq => Some(AssignOp::BitXor),
            TokKind::ShlEq => Some(AssignOp::Shl),
            TokKind::ShrEq => Some(AssignOp::Shr),
            _ => None,
        }
    }

    fn match_assign_prefix(&self) -> Option<(usize, AssignOp)> {
        let first = self.toks.get(self.pos)?;
        let TokKind::Ident(name) = first.kind else {
            return None;
        };
        if matches!(
            name,
            "let"
                | "while"
                | "for"
                | "return"
                | "if"
                | "match"
                | "loop"
                | "break"
                | "continue"
                | "true"
                | "false"
        ) {
            return None;
        }
        let mut cursor = self.pos + 1;
        while let (Some(dot), Some(field)) = (self.toks.get(cursor), self.toks.get(cursor + 1)) {
            if matches!(dot.kind, TokKind::Dot) && matches!(field.kind, TokKind::Ident(_)) {
                cursor += 2;
            } else {
                break;
            }
        }
        let op = Self::assign_op_of(&self.toks.get(cursor)?.kind)?;
        Some((cursor, op))
    }

    fn match_index_assign_prefix(&self) -> Option<(usize, AssignOp)> {
        let first = self.toks.get(self.pos)?;
        let TokKind::Ident(name) = first.kind else {
            return None;
        };
        if matches!(
            name,
            "let"
                | "while"
                | "for"
                | "return"
                | "if"
                | "match"
                | "loop"
                | "break"
                | "continue"
                | "true"
                | "false"
        ) {
            return None;
        }
        let mut lbracket_idx = self.pos + 1;
        while let (Some(dot), Some(field)) =
            (self.toks.get(lbracket_idx), self.toks.get(lbracket_idx + 1))
        {
            if matches!(dot.kind, TokKind::Dot) && matches!(field.kind, TokKind::Ident(_)) {
                lbracket_idx += 2;
            } else {
                break;
            }
        }
        if !matches!(self.toks.get(lbracket_idx)?.kind, TokKind::LBracket) {
            return None;
        }
        let mut cursor = lbracket_idx + 1;
        let mut depth = 1usize;
        while cursor < self.toks.len() && depth > 0 {
            match self.toks[cursor].kind {
                TokKind::LBracket => depth += 1,
                TokKind::RBracket => depth -= 1,
                TokKind::Eof => return None,
                _ => {}
            }
            cursor += 1;
        }
        if depth != 0 {
            return None;
        }
        let op = Self::assign_op_of(&self.toks.get(cursor)?.kind)?;
        Some((lbracket_idx, op))
    }

    fn bump(&mut self) -> Tok<'a> {
        if let Some(tok) = self.toks.get_mut(self.pos) {
            self.pos += 1;
            Tok {
                kind: std::mem::replace(&mut tok.kind, TokKind::Eof),
                span: tok.span,
            }
        } else {
            self.peek().clone()
        }
    }

    fn bump_span(&mut self) -> Span {
        let span = self.peek().span;
        self.pos += usize::from(self.pos < self.toks.len());
        span
    }

    fn eat_kw(&mut self, kw: &str) -> bool {
        if let TokKind::Ident(s) = self.peek().kind
            && s == kw
        {
            self.bump_span();
            return true;
        }
        false
    }

    fn expect_tok(&mut self, want: &TokKind<'_>) -> Result<Span, Diagnostic> {
        let tok = self.peek();
        if &tok.kind == want {
            Ok(self.bump_span())
        } else {
            Err(diag(
                crate::catalog::DIAG_SYN_EXPECTED,
                self.file,
                tok.span,
                "",
                &format!("Expected {want:?}, found {:?}.", tok.kind),
                FixKind::Mechanical,
            ))
        }
    }

    fn expect_ident(&mut self) -> Result<(String, Span), Diagnostic> {
        if let TokKind::Ident(s) = self.peek().kind {
            return Ok((s.to_owned(), self.bump_span()));
        }
        let tok = self.bump();
        Err(diag(
            crate::catalog::DIAG_SYN_IDENT,
            self.file,
            tok.span,
            "",
            &format!("Expected identifier, found {:?}.", tok.kind),
            FixKind::Mechanical,
        ))
    }

    fn eat_colon_colon(&mut self) -> bool {
        let (Some(t0), Some(t1)) = (self.toks.get(self.pos), self.toks.get(self.pos + 1)) else {
            return false;
        };
        if matches!(t0.kind, TokKind::Colon)
            && matches!(t1.kind, TokKind::Colon)
            && t0.span.line == t1.span.line
            && t0.span.col.saturating_add(1) == t1.span.col
        {
            self.bump();
            self.bump();
            true
        } else {
            false
        }
    }

    fn parse_path_tail(
        &mut self,
        first: String,
        first_span: Span,
    ) -> Result<(String, Span), Diagnostic> {
        let mut out = first;
        let mut last_span = first_span;
        while self.eat_colon_colon() {
            let (seg, span) = self.expect_ident()?;
            out.push_str("::");
            out.push_str(&seg);
            last_span = span;
        }
        Ok((out, last_span))
    }

    fn parse_expr_path_tail(
        &mut self,
        first: String,
        first_span: Span,
    ) -> Result<(String, Vec<Ty>, usize, Span), Diagnostic> {
        let mut out = first;
        let mut type_args = Vec::new();
        let mut type_args_h = 0;
        let mut last_span = first_span;
        while self.eat_colon_colon() {
            if matches!(self.peek().kind, TokKind::Lt) {
                self.bump();
                type_args_h = type_args_h.max(self.parse_ty_args_tree(&mut type_args)?);
                let gt_span = self.peek().span;
                self.expect_ty_gt()?;
                last_span = gt_span;
            } else {
                let (seg, span) = self.expect_ident()?;
                out.push_str("::");
                out.push_str(&seg);
                last_span = span;
            }
        }
        Ok((out, type_args, type_args_h, last_span))
    }

    fn parse_type_params(&mut self) -> Result<Vec<TypeParam>, Diagnostic> {
        if !matches!(self.peek().kind, TokKind::Lt) {
            return Ok(Vec::new());
        }
        self.bump();
        let mut params = Vec::new();
        while !matches!(self.peek().kind, TokKind::Gt | TokKind::Shr | TokKind::Eof) {
            let explicit_const = self.eat_kw("const");
            let (name, span) = self.expect_ident()?;
            let bound = if matches!(self.peek().kind, TokKind::Colon) {
                self.bump();
                let (bfirst, bspan) = self.expect_ident()?;
                let (bfull, _) = self.parse_path_tail(bfirst, bspan)?;
                Some(bfull)
            } else {
                None
            };
            let is_int_bound = matches!(bound.as_deref(), Some("U8" | "U16" | "U32" | "U64"));
            if explicit_const && !is_int_bound {
                return Err(diag(
                    crate::catalog::DIAG_SYN_CONST_PARAM,
                    self.file,
                    span,
                    "",
                    "Const generic parameter must use an unsigned integer type (U8, U16, U32, or U64).",
                    FixKind::Mechanical,
                ));
            }
            let is_const = explicit_const || is_int_bound;
            params.push(TypeParam {
                name,
                bound,
                is_const,
            });
            if !matches!(self.peek().kind, TokKind::Comma) {
                break;
            }
            self.bump();
        }
        self.expect_ty_gt()?;
        Ok(params)
    }

    /// Parses one type argument: a type, or an integer literal for a const
    /// generic parameter. A literal is a leaf type node of height one.
    fn parse_type_arg_tree(&mut self) -> Result<(Ty, usize), Diagnostic> {
        if let TokKind::Int(n) = self.peek().kind {
            let span = self.bump().span;
            let height = self.level(0, span)?;
            return Ok((Ty::ConstInt(usize::try_from(n).unwrap_or(0)), height));
        }
        self.parse_ty_tree()
    }

    fn parse_interface(&mut self, is_pub: bool) -> Result<InterfaceDecl, Diagnostic> {
        let (name, start) = self.expect_ident()?;
        self.expect_tok(&TokKind::LBrace)?;
        let mut methods = Vec::new();
        while !matches!(self.peek().kind, TokKind::RBrace | TokKind::Eof) {
            if !self.eat_kw("fn") {
                let tok = self.peek().clone();
                return Err(diag(
                    crate::catalog::DIAG_SYN_IFACE_METHOD,
                    self.file,
                    tok.span,
                    "",
                    "Expected 'fn' inside interface block.",
                    FixKind::Mechanical,
                ));
            }
            let (mname, mspan) = self.expect_ident()?;
            let params = self.parse_params()?;
            let ret_ty = if matches!(self.peek().kind, TokKind::Arrow) {
                self.bump();
                self.parse_ty()?
            } else {
                Ty::Named("Unit".to_owned())
            };
            let effects = if matches!(self.peek().kind, TokKind::Bang) {
                Some(self.parse_effect_row()?)
            } else {
                None
            };
            if matches!(self.peek().kind, TokKind::Semi) {
                self.bump();
            }
            methods.push(InterfaceMethod {
                name: mname,
                params,
                ret_ty,
                effects,
                span: mspan,
            });
        }
        let end = self.expect_tok(&TokKind::RBrace)?;
        Ok(InterfaceDecl {
            is_pub,
            name,
            methods,
            span: Span {
                line: start.line,
                col: start.col,
                end_line: end.line,
                start_byte: start.start_byte,
                end_byte: end.end_byte,
            },
        })
    }

    fn parse_impl(&mut self) -> Result<ImplDecl, Diagnostic> {
        let (ifirst, start) = self.expect_ident()?;
        let (interface_name, _) = self.parse_path_tail(ifirst, start)?;
        if !self.eat_kw("for") {
            let tok = self.peek().clone();
            return Err(diag(
                crate::catalog::DIAG_SYN_IMPL_FOR,
                self.file,
                tok.span,
                "",
                "Expected 'for' in impl declaration.",
                FixKind::Mechanical,
            ));
        }
        let target_ty = self.parse_ty()?;
        self.expect_tok(&TokKind::LBrace)?;
        let mut methods = Vec::new();
        while !matches!(self.peek().kind, TokKind::RBrace | TokKind::Eof) {
            let method_start = self.peek().span;
            let mut attr_errs = Vec::new();
            let (attrs, first_attr_span) = self.parse_item_attrs(&mut attr_errs);
            if !attr_errs.is_empty() {
                return Err(attr_errs.remove(0));
            }
            validate_fn_attrs(
                attrs,
                first_attr_span.unwrap_or(method_start),
                self.file,
                &mut attr_errs,
            );
            if !attr_errs.is_empty() {
                return Err(attr_errs.remove(0));
            }
            let is_pub = self.eat_kw("pub");
            if !self.eat_kw("fn") {
                let tok = self.peek().clone();
                return Err(diag(
                    crate::catalog::DIAG_SYN_IMPL_METHOD,
                    self.file,
                    tok.span,
                    "",
                    "Expected 'fn' inside impl block.",
                    FixKind::Mechanical,
                ));
            }
            methods.push(self.parse_fn(is_pub, attrs, method_start)?);
        }
        let end = self.expect_tok(&TokKind::RBrace)?;
        Ok(ImplDecl {
            interface_name,
            target_ty,
            methods,
            span: Span {
                line: start.line,
                col: start.col,
                end_line: end.line,
                start_byte: start.start_byte,
                end_byte: end.end_byte,
            },
        })
    }

    fn parse_use(&mut self, is_pub: bool) -> Result<UseDecl, Diagnostic> {
        let (first, start) = self.expect_ident()?;
        let mut path = vec![first];
        while self.eat_colon_colon() {
            let (seg, _) = self.expect_ident()?;
            path.push(seg);
        }
        if path.len() < 2 {
            return Err(diag(
                crate::catalog::DIAG_SYN_USE_PATH,
                self.file,
                start,
                "",
                "Use declaration requires at least one '::' segment.",
                FixKind::Mechanical,
            ));
        }
        let alias = if self.eat_kw("as") {
            let (a, _) = self.expect_ident()?;
            Some(a)
        } else {
            None
        };
        if matches!(self.peek().kind, TokKind::Semi) {
            self.bump();
        }
        Ok(UseDecl {
            is_pub,
            path,
            alias,
            span: start,
        })
    }

    fn parse_item_attrs(&mut self, errs: &mut Vec<Diagnostic>) -> (ItemAttrs, Option<Span>) {
        let mut attrs = ItemAttrs::default();
        let mut first_span = None;
        while matches!(self.peek().kind, TokKind::At) {
            let at_span = self.bump().span;
            if first_span.is_none() {
                first_span = Some(at_span);
            }
            match self.expect_ident() {
                Ok((attr, _)) if attr == "allow_secret" => {
                    if attrs.is_allow_secret {
                        errs.push(diag(
                            crate::catalog::DIAG_SYN_ATTR,
                            self.file,
                            at_span,
                            "",
                            "Duplicate attribute '@allow_secret'.",
                            FixKind::Mechanical,
                        ));
                    } else {
                        attrs.is_allow_secret = true;
                    }
                }
                Ok((attr, _)) if attr == "crypto_leaf" => {
                    if attrs.is_crypto_leaf {
                        errs.push(diag(
                            crate::catalog::DIAG_SYN_ATTR,
                            self.file,
                            at_span,
                            "",
                            "Duplicate attribute '@crypto_leaf'.",
                            FixKind::Mechanical,
                        ));
                    } else {
                        attrs.is_crypto_leaf = true;
                    }
                }
                Ok((attr, _)) if attr == "no_trap" => {
                    if attrs.is_no_trap {
                        errs.push(diag(
                            crate::catalog::DIAG_SYN_ATTR,
                            self.file,
                            at_span,
                            "",
                            "Duplicate attribute '@no_trap'.",
                            FixKind::Mechanical,
                        ));
                    } else {
                        attrs.is_no_trap = true;
                    }
                }
                Ok((attr, _)) if attr == "trusted_extern" => {
                    if attrs.is_trusted_extern {
                        errs.push(diag(
                            crate::catalog::DIAG_SYN_ATTR,
                            self.file,
                            at_span,
                            "",
                            "Duplicate attribute '@trusted_extern'.",
                            FixKind::Mechanical,
                        ));
                    } else {
                        attrs.is_trusted_extern = true;
                    }
                }
                Ok((attr, _)) => errs.push(diag(
                    crate::catalog::DIAG_SYN_ATTR,
                    self.file,
                    at_span,
                    "",
                    &format!("Unknown attribute '@{attr}'."),
                    FixKind::Mechanical,
                )),
                Err(e) => errs.push(e),
            }
        }
        (attrs, first_span)
    }

    fn parse_module(&mut self) -> Result<Module, Vec<Diagnostic>> {
        let mut m = Module {
            file: self.file.to_owned(),
            ..Module::default()
        };
        let mut errs = Vec::new();
        while !matches!(self.peek().kind, TokKind::Eof) {
            let item_start = self.peek().span;
            let (attrs, first_attr_span) = self.parse_item_attrs(&mut errs);
            let attr_span = first_attr_span.unwrap_or(item_start);
            let is_pub = self.eat_kw("pub");
            if self.eat_kw("use") {
                reject_any_attrs(attrs, attr_span, self.file, &mut errs);
                match self.parse_use(is_pub) {
                    Ok(u) => m.uses.push(u),
                    Err(e) => {
                        errs.push(e);
                        self.sync_item();
                    }
                }
            } else if self.eat_kw("fn") {
                validate_fn_attrs(attrs, attr_span, self.file, &mut errs);
                match self.parse_fn(is_pub, attrs, item_start) {
                    Ok(f) => m.functions.push(f),
                    Err(e) => {
                        errs.push(e);
                        self.sync_item();
                    }
                }
            } else if self.eat_kw("struct") {
                reject_any_attrs(attrs, attr_span, self.file, &mut errs);
                match self.parse_struct(is_pub) {
                    Ok(s) => m.structs.push(s),
                    Err(e) => {
                        errs.push(e);
                        self.sync_item();
                    }
                }
            } else if self.eat_kw("enum") {
                reject_any_attrs(attrs, attr_span, self.file, &mut errs);
                match self.parse_enum(is_pub) {
                    Ok(en) => m.enums.push(en),
                    Err(e) => {
                        errs.push(e);
                        self.sync_item();
                    }
                }
            } else if self.eat_kw("interface") {
                reject_any_attrs(attrs, attr_span, self.file, &mut errs);
                match self.parse_interface(is_pub) {
                    Ok(iface) => m.interfaces.push(iface),
                    Err(e) => {
                        errs.push(e);
                        self.sync_item();
                    }
                }
            } else if !is_pub && self.eat_kw("impl") {
                reject_any_attrs(attrs, attr_span, self.file, &mut errs);
                match self.parse_impl() {
                    Ok(imp) => m.impls.push(imp),
                    Err(e) => {
                        errs.push(e);
                        self.sync_item();
                    }
                }
            } else if self.eat_kw("const") {
                reject_any_attrs(attrs, attr_span, self.file, &mut errs);
                match self.parse_const(is_pub) {
                    Ok(c) => m.consts.push(c),
                    Err(e) => {
                        errs.push(e);
                        self.sync_item();
                    }
                }
            } else if self.eat_kw("extern") {
                validate_extern_attrs(attrs, attr_span, self.file, &mut errs);
                match self.parse_extern(attrs) {
                    Ok(ex) => m.externs.push(ex),
                    Err(e) => {
                        errs.push(e);
                        self.sync_item();
                    }
                }
            } else {
                let tok = self.bump();
                errs.push(diag(
                    crate::catalog::DIAG_SYN_ITEM,
                    self.file,
                    tok.span,
                    "",
                    &format!("Expected top-level item, found {:?}.", tok.kind),
                    FixKind::Mechanical,
                ));
            }
        }
        if errs.is_empty() { Ok(m) } else { Err(errs) }
    }

    fn sync_item(&mut self) {
        while !matches!(self.peek().kind, TokKind::Eof) {
            if matches!(self.peek().kind, TokKind::At) {
                break;
            }
            if let TokKind::Ident(s) = self.peek().kind
                && matches!(
                    s,
                    "pub"
                        | "use"
                        | "fn"
                        | "struct"
                        | "enum"
                        | "interface"
                        | "impl"
                        | "const"
                        | "extern"
                )
            {
                break;
            }
            self.bump();
        }
    }

    fn parse_params(&mut self) -> Result<Vec<Param>, Diagnostic> {
        self.expect_tok(&TokKind::LParen)?;
        let mut params = Vec::new();
        while !matches!(self.peek().kind, TokKind::RParen | TokKind::Eof) {
            let (name, _) = self.expect_ident()?;
            self.expect_tok(&TokKind::Colon)?;
            let ty = self.parse_ty()?;
            params.push(Param { name, ty });
            if !matches!(self.peek().kind, TokKind::Comma) {
                break;
            }
            self.bump();
        }
        self.expect_tok(&TokKind::RParen)?;
        Ok(params)
    }

    fn parse_ty(&mut self) -> Result<Ty, Diagnostic> {
        Ok(self.parse_ty_tree()?.0)
    }

    fn parse_ty_tree(&mut self) -> Result<(Ty, usize), Diagnostic> {
        self.node_start()?;
        match self.peek().kind {
            TokKind::Amp => self.parse_ref_ty(),
            TokKind::LBracket => self.parse_array_ty(),
            _ => self.parse_named_ty(),
        }
    }

    fn parse_ref_ty(&mut self) -> Result<(Ty, usize), Diagnostic> {
        let start = self.bump().span;
        let is_mut = self.eat_kw("mut");
        let (inner, inner_h) = self.child(Self::parse_ty_tree)?;
        let height = self.level(inner_h, start)?;
        Ok((
            Ty::Ref {
                is_mut,
                inner: Box::new(inner),
            },
            height,
        ))
    }

    fn parse_array_ty(&mut self) -> Result<(Ty, usize), Diagnostic> {
        let start = self.bump().span;
        let (inner, inner_h) = self.child(Self::parse_ty_tree)?;
        self.expect_tok(&TokKind::Semi)?;
        let tok = self.bump();
        let len = match tok.kind {
            TokKind::Int(n) => Ok(usize::try_from(n).unwrap_or(0)),
            TokKind::Ident(param) => Err(param.to_owned()),
            _ => {
                return Err(diag(
                    crate::catalog::DIAG_SYN_ARRAY_LEN,
                    self.file,
                    tok.span,
                    "",
                    "Expected non-negative integer or const generic array length.",
                    FixKind::Mechanical,
                ));
            }
        };
        self.expect_tok(&TokKind::RBracket)?;
        let height = self.level(inner_h, start)?;
        let arr_ty = match len {
            Ok(n) => Ty::Array(Box::new(inner), n),
            Err(param) => Ty::ArrayParam(Box::new(inner), param),
        };
        Ok((arr_ty, height))
    }

    fn parse_named_ty(&mut self) -> Result<(Ty, usize), Diagnostic> {
        let start = self.peek().span;
        let (first, first_span) = self.expect_ident()?;
        let (name, _) = self.parse_path_tail(first, first_span)?;
        if !matches!(self.peek().kind, TokKind::Lt) {
            return Ok((Ty::Named(name), self.level(0, start)?));
        }
        self.bump();
        let mut args = Vec::new();
        let args_h = self.parse_ty_args_tree(&mut args)?;
        self.expect_ty_gt()?;
        let height = self.level(args_h, start)?;
        Ok((Ty::Generic(name, args), height))
    }

    /// Appends the type arguments after `<` to `args` and returns their
    /// greatest height. The caller builds the parent level.
    fn parse_ty_args_tree(&mut self, args: &mut Vec<Ty>) -> Result<usize, Diagnostic> {
        self.child(|p| {
            let mut max_h = 0;
            while !matches!(p.peek().kind, TokKind::Gt | TokKind::Shr | TokKind::Eof) {
                let (arg, arg_h) = p.parse_type_arg_tree()?;
                args.push(arg);
                max_h = max_h.max(arg_h);
                if !matches!(p.peek().kind, TokKind::Comma) {
                    break;
                }
                p.bump();
            }
            Ok(max_h)
        })
    }

    fn parse_effect_row(&mut self) -> Result<Vec<Effect>, Diagnostic> {
        self.expect_tok(&TokKind::Bang)?;
        self.expect_tok(&TokKind::LBrace)?;
        let mut effects = Vec::new();
        while !matches!(self.peek().kind, TokKind::RBrace | TokKind::Eof) {
            let (name, span) = self.expect_ident()?;
            let Some(eff) = Effect::parse(&name) else {
                return Err(diag(
                    crate::catalog::DIAG_SYN_EFFECT,
                    self.file,
                    span,
                    "",
                    &format!("Unknown effect '{name}'."),
                    FixKind::CapabilityChange,
                ));
            };
            if !effects.contains(&eff) {
                effects.push(eff);
            }
            if !matches!(self.peek().kind, TokKind::Comma) {
                break;
            }
            self.bump();
        }
        self.expect_tok(&TokKind::RBrace)?;
        effects.sort();
        Ok(effects)
    }

    fn parse_fn(
        &mut self,
        is_pub: bool,
        attrs: ItemAttrs,
        item_start: Span,
    ) -> Result<FnDecl, Diagnostic> {
        let (name, _name_span) = self.expect_ident()?;
        let type_params = self.parse_type_params()?;
        let params = self.parse_params()?;
        let ret_ty = if matches!(self.peek().kind, TokKind::Arrow) {
            self.bump();
            self.parse_ty()?
        } else {
            Ty::Named("Unit".to_owned())
        };
        let effects = if matches!(self.peek().kind, TokKind::Bang) {
            Some(self.parse_effect_row()?)
        } else {
            None
        };
        let mut contracts = Vec::new();
        loop {
            let kw_span = self.peek().span;
            if self.eat_kw("requires") {
                let expr = self.parse_contract_expr(&name)?;
                let fallback = if self.eat_kw("else") {
                    Some(self.parse_contract_fallback_expr(&name)?)
                } else {
                    None
                };
                let end_span = fallback.as_ref().map_or_else(|| expr.span(), Expr::span);
                contracts.push(Contract {
                    is_ensures: false,
                    expr,
                    fallback,
                    span: Span::with_bytes(
                        kw_span.line,
                        kw_span.col,
                        end_span.end_line,
                        kw_span.start_byte,
                        end_span.end_byte,
                    ),
                });
            } else if self.eat_kw("ensures") {
                let expr = self.parse_contract_expr(&name)?;
                let maybe_else_span = self.peek().span;
                if self.eat_kw("else") {
                    return Err(diag(
                        crate::catalog::DIAG_SYN_CONTRACT_FALLBACK,
                        self.file,
                        maybe_else_span,
                        &name,
                        "'ensures' clauses cannot specify an 'else' fallback expression.",
                        FixKind::Mechanical,
                    ));
                }
                let end_span = expr.span();
                contracts.push(Contract {
                    is_ensures: true,
                    expr,
                    fallback: None,
                    span: Span::with_bytes(
                        kw_span.line,
                        kw_span.col,
                        end_span.end_line,
                        kw_span.start_byte,
                        end_span.end_byte,
                    ),
                });
            } else {
                break;
            }
        }
        let (body, end_span, _) = self.parse_block()?;
        Ok(FnDecl {
            is_pub,
            attrs,
            origin_module: self.file.to_owned(),
            name,
            type_params,
            params,
            ret_ty,
            effects,
            contracts,
            body,
            span: Span {
                line: item_start.line,
                col: item_start.col,
                end_line: end_span.line,
                start_byte: item_start.start_byte,
                end_byte: end_span.end_byte,
            },
        })
    }

    fn parse_contract_expr(&mut self, fn_name: &str) -> Result<Expr, Diagnostic> {
        let prev_allow = self.allow_struct_lit;
        self.allow_struct_lit = false;
        let expr_res = self.parse_expr(0);
        self.allow_struct_lit = prev_allow;
        let expr = expr_res?;
        validate_contract_expr_ast(&expr, self.file, fn_name)?;
        Ok(expr)
    }

    fn parse_contract_fallback_expr(&mut self, fn_name: &str) -> Result<Expr, Diagnostic> {
        if matches!(self.peek().kind, TokKind::Ident("if" | "match" | "loop")) {
            let span = self.peek().span;
            return Err(diag(
                crate::catalog::DIAG_SYN_CONTRACT_FALLBACK,
                self.file,
                span,
                fn_name,
                "Control-flow expressions in 'requires ... else' fallbacks must be parenthesized.",
                FixKind::Mechanical,
            ));
        }
        let prev_allow = self.allow_struct_lit;
        self.allow_struct_lit = false;
        let expr_res = self.parse_expr(0);
        self.allow_struct_lit = prev_allow;
        let expr = expr_res?;
        validate_contract_fallback_ast(&expr, self.file, fn_name)?;
        Ok(expr)
    }

    fn parse_extern(&mut self, attrs: ItemAttrs) -> Result<ExternDecl, Diagnostic> {
        if !self.eat_kw("fn") {
            let tok = self.peek().clone();
            return Err(diag(
                crate::catalog::DIAG_SYN_EXTERN,
                self.file,
                tok.span,
                "",
                "Expected 'fn' after 'extern'.",
                FixKind::Mechanical,
            ));
        }
        let (name, span) = self.expect_ident()?;
        let params = self.parse_params()?;
        let ret_ty = if matches!(self.peek().kind, TokKind::Arrow) {
            self.bump();
            self.parse_ty()?
        } else {
            Ty::Named("Unit".to_owned())
        };
        let effects = if matches!(self.peek().kind, TokKind::Bang) {
            self.parse_effect_row()?
        } else {
            Vec::new()
        };
        if matches!(self.peek().kind, TokKind::Ident("requires" | "ensures")) {
            let bad_span = self.peek().span;
            return Err(diag(
                crate::catalog::DIAG_SYN_CONTRACT_FALLBACK,
                self.file,
                bad_span,
                &name,
                "Contracts ('requires'/'ensures') are not supported on 'extern fn' in v0.3.0.",
                FixKind::Mechanical,
            ));
        }
        if matches!(self.peek().kind, TokKind::Semi) {
            self.bump();
        }
        Ok(ExternDecl {
            name,
            params,
            ret_ty,
            effects,
            attrs,
            span,
        })
    }

    fn parse_struct(&mut self, is_pub: bool) -> Result<StructDecl, Diagnostic> {
        let (name, start) = self.expect_ident()?;
        let type_params = self.parse_type_params()?;
        self.expect_tok(&TokKind::LBrace)?;
        let mut fields = Vec::new();
        while !matches!(self.peek().kind, TokKind::RBrace | TokKind::Eof) {
            let (fname, _) = self.expect_ident()?;
            self.expect_tok(&TokKind::Colon)?;
            let ty = self.parse_ty()?;
            fields.push(Field { name: fname, ty });
            if !matches!(self.peek().kind, TokKind::Comma) {
                break;
            }
            self.bump();
        }
        let end = self.expect_tok(&TokKind::RBrace)?;
        Ok(StructDecl {
            is_pub,
            name,
            type_params,
            fields,
            span: Span {
                line: start.line,
                col: start.col,
                end_line: end.line,
                start_byte: start.start_byte,
                end_byte: end.end_byte,
            },
        })
    }

    fn parse_enum(&mut self, is_pub: bool) -> Result<EnumDecl, Diagnostic> {
        let (name, start) = self.expect_ident()?;
        let type_params = self.parse_type_params()?;
        self.expect_tok(&TokKind::LBrace)?;
        let mut variants = Vec::new();
        while !matches!(self.peek().kind, TokKind::RBrace | TokKind::Eof) {
            let (vname, _) = self.expect_ident()?;
            let payload = if matches!(self.peek().kind, TokKind::LParen) {
                self.bump();
                let ty = self.parse_ty()?;
                self.expect_tok(&TokKind::RParen)?;
                Some(ty)
            } else {
                None
            };
            variants.push(Variant {
                name: vname,
                payload,
            });
            if !matches!(self.peek().kind, TokKind::Comma) {
                break;
            }
            self.bump();
        }
        let end = self.expect_tok(&TokKind::RBrace)?;
        Ok(EnumDecl {
            is_pub,
            name,
            type_params,
            variants,
            span: Span {
                line: start.line,
                col: start.col,
                end_line: end.line,
                start_byte: start.start_byte,
                end_byte: end.end_byte,
            },
        })
    }

    fn parse_const(&mut self, is_pub: bool) -> Result<ConstDecl, Diagnostic> {
        let (name, start) = self.expect_ident()?;
        self.expect_tok(&TokKind::Colon)?;
        let ty = self.parse_ty()?;
        self.expect_tok(&TokKind::Eq)?;
        let value = self.parse_expr(0)?;
        if matches!(self.peek().kind, TokKind::Semi) {
            self.bump();
        }
        let val_span = value.span();
        Ok(ConstDecl {
            is_pub,
            name,
            ty,
            value,
            span: Span {
                line: start.line,
                col: start.col,
                end_line: val_span.end_line,
                start_byte: start.start_byte,
                end_byte: val_span.end_byte,
            },
        })
    }

    fn parse_block(&mut self) -> Result<(Vec<Stmt>, Span, usize), Diagnostic> {
        self.expect_tok(&TokKind::LBrace)?;
        let mut stmts = Vec::new();
        let mut block_h = 0;
        while !matches!(self.peek().kind, TokKind::RBrace | TokKind::Eof) {
            let (stmt, stmt_h) = self.parse_stmt()?;
            stmts.push(stmt);
            block_h = block_h.max(stmt_h);
        }
        let end = self.expect_tok(&TokKind::RBrace)?;
        Ok((stmts, end, block_h))
    }

    fn eat_semi(&mut self) {
        if matches!(self.peek().kind, TokKind::Semi) {
            self.bump();
        }
    }

    fn parse_stmt(&mut self) -> Result<(Stmt, usize), Diagnostic> {
        self.node_start()?;
        if let TokKind::Ident(k) = self.peek().kind {
            match k {
                "let" => return self.parse_let(),
                "while" => return self.parse_while(),
                "for" => return self.parse_for(),
                "return" => return self.parse_return(),
                "break" | "continue" => return self.parse_loop_jump(),
                _ => {}
            }
        }
        if let Some((lbracket_idx, op)) = self.match_index_assign_prefix() {
            return self.parse_index_assign(lbracket_idx, op);
        }
        if let Some((op_idx, op)) = self.match_assign_prefix() {
            return self.parse_assign(op_idx, op);
        }
        let (expr, expr_h) = self.child(|p| p.parse_expr_tree(0))?;
        self.eat_semi();
        let height = self.level(expr_h, expr.span())?;
        Ok((Stmt::Expr(expr), height))
    }

    fn parse_let(&mut self) -> Result<(Stmt, usize), Diagnostic> {
        self.bump_span();
        let (name, span) = self.expect_ident()?;
        let (ty, value, child_h) = self.child(|p| {
            let (ty, ty_h) = if matches!(p.peek().kind, TokKind::Colon) {
                p.bump();
                let (ty, ty_h) = p.parse_ty_tree()?;
                (Some(ty), ty_h)
            } else {
                (None, 0)
            };
            p.expect_tok(&TokKind::Eq)?;
            let (value, value_h) = p.parse_expr_tree(0)?;
            Ok((ty, value, ty_h.max(value_h)))
        })?;
        self.eat_semi();
        let height = self.level(child_h, span)?;
        Ok((
            Stmt::Let {
                name,
                ty,
                value,
                span,
            },
            height,
        ))
    }

    fn parse_while(&mut self) -> Result<(Stmt, usize), Diagnostic> {
        let span = self.bump().span;
        let (cond, body, child_h) = self.child(|p| {
            let (cond, cond_h) = p.parse_expr_no_struct_lit()?;
            let (body, _, body_h) = p.parse_block()?;
            Ok((cond, body, cond_h.max(body_h)))
        })?;
        let height = self.level(child_h, span)?;
        Ok((Stmt::While { cond, body, span }, height))
    }

    fn parse_for(&mut self) -> Result<(Stmt, usize), Diagnostic> {
        let span = self.bump().span;
        let (var, _) = self.expect_ident()?;
        if !self.eat_kw("in") {
            let tok = self.peek().clone();
            return Err(diag(
                crate::catalog::DIAG_SYN_EXPECTED,
                self.file,
                tok.span,
                "",
                &format!("Expected 'in', found {:?}.", tok.kind),
                FixKind::Mechanical,
            ));
        }
        let (start, end, body, child_h) = self.child(|p| {
            let prev_allow = p.allow_struct_lit;
            p.allow_struct_lit = false;
            let start_res = p.parse_expr_tree(0);
            let dot_res = start_res.and_then(|s| p.expect_tok(&TokKind::DotDot).map(|_| s));
            let range_res = dot_res.and_then(|s| p.parse_expr_tree(0).map(|e| (s, e)));
            p.allow_struct_lit = prev_allow;
            let ((start, start_h), (end, end_h)) = range_res?;
            let (body, _, body_h) = p.parse_block()?;
            Ok((start, end, body, start_h.max(end_h).max(body_h)))
        })?;
        let height = self.level(child_h, span)?;
        Ok((
            Stmt::ForRange {
                var,
                start,
                end,
                body,
                span,
            },
            height,
        ))
    }

    fn parse_return(&mut self) -> Result<(Stmt, usize), Diagnostic> {
        let span = self.bump().span;
        let (value, value_h) = if matches!(
            self.peek().kind,
            TokKind::RBrace | TokKind::Semi | TokKind::Eof
        ) {
            (None, 0)
        } else {
            let (value, value_h) = self.child(|p| p.parse_expr_tree(0))?;
            (Some(value), value_h)
        };
        self.eat_semi();
        let height = self.level(value_h, span)?;
        Ok((Stmt::Return { value, span }, height))
    }

    fn parse_loop_jump(&mut self) -> Result<(Stmt, usize), Diagnostic> {
        let is_break = matches!(self.peek().kind, TokKind::Ident("break"));
        let span = self.bump().span;
        self.eat_semi();
        let stmt = if is_break {
            Stmt::Break(span)
        } else {
            Stmt::Continue(span)
        };
        Ok((stmt, self.level(0, span)?))
    }

    fn parse_assign_target(
        &mut self,
        end_idx: usize,
    ) -> Result<(String, Vec<String>, Span), Diagnostic> {
        let (name, span) = self.expect_ident()?;
        let mut fields = Vec::new();
        while self.pos < end_idx {
            self.expect_tok(&TokKind::Dot)?;
            let (field, _) = self.expect_ident()?;
            fields.push(field);
        }
        Ok((name, fields, span))
    }

    fn parse_index_assign(
        &mut self,
        lbracket_idx: usize,
        op: AssignOp,
    ) -> Result<(Stmt, usize), Diagnostic> {
        let (name, fields, span) = self.parse_assign_target(lbracket_idx)?;
        self.expect_tok(&TokKind::LBracket)?;
        let (index, value, child_h) = self.child(|p| {
            let prev_allow = p.allow_struct_lit;
            p.allow_struct_lit = true;
            let idx_res = p.parse_expr_tree(0);
            p.allow_struct_lit = prev_allow;
            let (index, index_h) = idx_res?;
            p.expect_tok(&TokKind::RBracket)?;
            p.bump();
            let (value, value_h) = p.parse_expr_tree(0)?;
            Ok((index, value, index_h.max(value_h)))
        })?;
        self.eat_semi();
        let height = self.level(child_h, span)?;
        Ok((
            Stmt::IndexAssign {
                name,
                fields,
                index,
                op,
                value,
                span,
            },
            height,
        ))
    }

    fn parse_assign(&mut self, op_idx: usize, op: AssignOp) -> Result<(Stmt, usize), Diagnostic> {
        let (name, fields, span) = self.parse_assign_target(op_idx)?;
        self.bump();
        let (value, value_h) = self.child(|p| p.parse_expr_tree(0))?;
        self.eat_semi();
        let height = self.level(value_h, span)?;
        Ok((
            Stmt::Assign {
                name,
                fields,
                op,
                value,
                span,
            },
            height,
        ))
    }

    fn parse_expr(&mut self, min_prec: u8) -> Result<Expr, Diagnostic> {
        Ok(self.parse_expr_tree(min_prec)?.0)
    }

    fn parse_expr_no_struct_lit(&mut self) -> Result<(Expr, usize), Diagnostic> {
        let prev_allow = self.allow_struct_lit;
        self.allow_struct_lit = false;
        let expr = self.parse_expr_tree(0);
        self.allow_struct_lit = prev_allow;
        expr
    }

    fn parse_expr_struct_lit(&mut self) -> Result<(Expr, usize), Diagnostic> {
        let prev_allow = self.allow_struct_lit;
        self.allow_struct_lit = true;
        let expr = self.parse_expr_tree(0);
        self.allow_struct_lit = prev_allow;
        expr
    }

    fn parse_expr_tree(&mut self, min_prec: u8) -> Result<(Expr, usize), Diagnostic> {
        let lhs = self.parse_unary()?;
        self.parse_binary_tail(lhs, min_prec)
    }

    fn parse_binary_tail(
        &mut self,
        lhs: (Expr, usize),
        min_prec: u8,
    ) -> Result<(Expr, usize), Diagnostic> {
        let (mut lhs, mut lhs_h) = lhs;
        loop {
            let op = match self.peek().kind {
                TokKind::OrOr => BinOp::Or,
                TokKind::AndAnd => BinOp::And,
                TokKind::EqEq => BinOp::Eq,
                TokKind::Ne => BinOp::Ne,
                TokKind::Lt => BinOp::Lt,
                TokKind::Le => BinOp::Le,
                TokKind::Gt => BinOp::Gt,
                TokKind::Ge => BinOp::Ge,
                TokKind::Pipe => BinOp::BitOr,
                TokKind::Caret => BinOp::BitXor,
                TokKind::Amp => BinOp::BitAnd,
                TokKind::Shl => BinOp::Shl,
                TokKind::Shr => BinOp::Shr,
                TokKind::Plus => BinOp::Add,
                TokKind::Minus => BinOp::Sub,
                TokKind::Star => BinOp::Mul,
                TokKind::Slash => BinOp::Div,
                TokKind::Percent => BinOp::Rem,
                _ => break,
            };
            let prec = op.precedence();
            if prec < min_prec {
                break;
            }
            let span = self.bump_span();
            let (rhs, rhs_h) = self.child(|p| p.parse_expr_tree(prec + 1))?;
            lhs_h = self.level(lhs_h.max(rhs_h), span)?;
            lhs = Expr::Bin {
                op,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
                span,
            };
        }
        Ok((lhs, lhs_h))
    }

    fn parse_unary(&mut self) -> Result<(Expr, usize), Diagnostic> {
        self.node_start()?;
        match self.peek().kind {
            TokKind::Bang => self.parse_prefix(Prefix::Op(UnOp::Not)),
            TokKind::Minus => self.parse_prefix(Prefix::Op(UnOp::Neg)),
            TokKind::Tilde => self.parse_prefix(Prefix::Op(UnOp::BitNot)),
            TokKind::Amp => self.parse_prefix(Prefix::Borrow),
            _ => self.parse_postfix(),
        }
    }

    fn parse_prefix(&mut self, prefix: Prefix) -> Result<(Expr, usize), Diagnostic> {
        let span = self.bump().span;
        let is_mut = matches!(prefix, Prefix::Borrow) && self.eat_kw("mut");
        let (operand, operand_h) = self.child(Self::parse_unary)?;
        let height = self.level(operand_h, span)?;
        let expr = match prefix {
            Prefix::Op(op) => Expr::Unary {
                op,
                expr: Box::new(operand),
                span,
            },
            Prefix::Borrow => Expr::Borrow {
                is_mut,
                target: Box::new(operand),
                span,
            },
        };
        Ok((expr, height))
    }

    fn parse_postfix(&mut self) -> Result<(Expr, usize), Diagnostic> {
        let primary = self.parse_primary()?;
        self.parse_postfix_tail(primary)
    }

    fn parse_postfix_tail(&mut self, base: (Expr, usize)) -> Result<(Expr, usize), Diagnostic> {
        let mut node = base;
        loop {
            node = match self.peek().kind {
                TokKind::Question => {
                    let s = self.bump().span;
                    let height = self.level(node.1, s)?;
                    (Expr::Try(Box::new(node.0), s), height)
                }
                TokKind::Dot => self.parse_member(node)?,
                TokKind::LBracket if self.peek().span.line == node.0.span().end_line => {
                    self.parse_index(node)?
                }
                _ => return Ok(node),
            };
        }
    }

    fn parse_member(&mut self, target: (Expr, usize)) -> Result<(Expr, usize), Diagnostic> {
        let (target, target_h) = target;
        let s = self.bump().span;
        let (name, name_span) = self.expect_ident()?;
        if matches!(self.peek().kind, TokKind::LParen) && self.peek().span.line == name_span.line {
            let (args, args_h) = self.parse_args()?;
            let height = self.level(target_h.max(args_h), s)?;
            return Ok((
                Expr::MethodCall {
                    receiver: Box::new(target),
                    method: name,
                    args,
                    span: s,
                },
                height,
            ));
        }
        let height = self.level(target_h, s)?;
        Ok((
            Expr::Field {
                target: Box::new(target),
                name,
                span: s,
            },
            height,
        ))
    }

    fn parse_index(&mut self, target: (Expr, usize)) -> Result<(Expr, usize), Diagnostic> {
        let (target, target_h) = target;
        let s = self.bump().span;
        let (idx, idx_h) = self.child(Self::parse_expr_struct_lit)?;
        self.expect_tok(&TokKind::RBracket)?;
        let height = self.level(target_h.max(idx_h), s)?;
        Ok((
            Expr::Index {
                target: Box::new(target),
                index: Box::new(idx),
                span: s,
            },
            height,
        ))
    }

    fn parse_args(&mut self) -> Result<(Vec<Expr>, usize), Diagnostic> {
        self.expect_tok(&TokKind::LParen)?;
        let prev_allow = self.allow_struct_lit;
        self.allow_struct_lit = true;
        let args_res = self.child(|p| {
            let mut args = Vec::new();
            let mut max_h = 0;
            while !matches!(p.peek().kind, TokKind::RParen | TokKind::Eof) {
                let (arg, arg_h) = p.parse_expr_tree(0)?;
                args.push(arg);
                max_h = max_h.max(arg_h);
                if !matches!(p.peek().kind, TokKind::Comma) {
                    break;
                }
                p.bump();
            }
            Ok((args, max_h))
        });
        self.allow_struct_lit = prev_allow;
        let args = args_res?;
        self.expect_tok(&TokKind::RParen)?;
        Ok(args)
    }

    fn parse_primary(&mut self) -> Result<(Expr, usize), Diagnostic> {
        self.node_start()?;
        match &self.peek().kind {
            TokKind::LParen => self.parse_paren(),
            TokKind::LBracket => self.parse_array(),
            TokKind::Ident("if") => self.parse_if(),
            TokKind::Ident("loop") => self.parse_loop(),
            TokKind::Ident("match") => self.parse_match(),
            _ => self.parse_atom(),
        }
    }

    fn parse_atom(&mut self) -> Result<(Expr, usize), Diagnostic> {
        if let TokKind::Ident(name) = self.peek().kind {
            let span = self.bump_span();
            return match name {
                "true" => Ok((Expr::Bool(true, span), self.level(0, span)?)),
                "false" => Ok((Expr::Bool(false, span), self.level(0, span)?)),
                _ => self.parse_path_expr(name.to_owned(), span),
            };
        }
        let tok = self.bump();
        let expr = match tok.kind {
            TokKind::Int(n) => Expr::Int(n, tok.span),
            TokKind::Str(s) => Expr::Str(s, tok.span),
            other => {
                let mut message = format!("Expected expression, found {other:?}.");
                if matches!(other, TokKind::Star) {
                    message.push_str(
                        " Hint: Shulni has no '*' dereference; read the '&T' or '&mut T' parameter directly.",
                    );
                }
                return Err(diag(
                    crate::catalog::DIAG_SYN_EXPR,
                    self.file,
                    tok.span,
                    "",
                    &message,
                    FixKind::Mechanical,
                ));
            }
        };
        Ok((expr, self.level(0, tok.span)?))
    }

    fn parse_paren(&mut self) -> Result<(Expr, usize), Diagnostic> {
        let span = self.bump().span;
        let (inner, inner_h) = self.child(Self::parse_expr_struct_lit)?;
        self.expect_tok(&TokKind::RParen)?;
        Ok((inner, self.level(inner_h, span)?))
    }

    fn parse_array(&mut self) -> Result<(Expr, usize), Diagnostic> {
        let span = self.bump().span;
        let prev_allow = self.allow_struct_lit;
        self.allow_struct_lit = true;
        let body_res = self.child(Self::parse_array_body);
        self.allow_struct_lit = prev_allow;
        let (body, elems_h) = body_res?;
        let height = self.level(elems_h, span)?;
        let expr = match body {
            ArrayBody::List(elems) => Expr::ArrayLit(elems, span),
            ArrayBody::Repeat(value, len, len_param) => Expr::ArrayRepeat {
                value: Box::new(value),
                len,
                len_param,
                span,
            },
        };
        Ok((expr, height))
    }

    fn parse_array_body(&mut self) -> Result<(ArrayBody, usize), Diagnostic> {
        if matches!(self.peek().kind, TokKind::RBracket) {
            self.bump();
            return Ok((ArrayBody::List(Vec::new()), 0));
        }
        let (first, first_h) = self.parse_expr_tree(0)?;
        if matches!(self.peek().kind, TokKind::Semi) {
            self.bump();
            let len_tok = self.bump();
            let (len, len_param) = match len_tok.kind {
                TokKind::Int(n) => (usize::try_from(n).unwrap_or(0), None),
                TokKind::Ident(param) => (0, Some(param.to_owned())),
                _ => {
                    return Err(diag(
                        crate::catalog::DIAG_SYN_ARRAY_LEN,
                        self.file,
                        len_tok.span,
                        "",
                        "Expected non-negative integer or const generic array repeat length.",
                        FixKind::Mechanical,
                    ));
                }
            };
            self.expect_tok(&TokKind::RBracket)?;
            return Ok((ArrayBody::Repeat(first, len, len_param), first_h));
        }
        let mut elems = vec![first];
        let mut max_h = first_h;
        while matches!(self.peek().kind, TokKind::Comma) {
            self.bump();
            if matches!(self.peek().kind, TokKind::RBracket) {
                break;
            }
            let (elem, elem_h) = self.parse_expr_tree(0)?;
            elems.push(elem);
            max_h = max_h.max(elem_h);
        }
        self.expect_tok(&TokKind::RBracket)?;
        Ok((ArrayBody::List(elems), max_h))
    }

    fn parse_if(&mut self) -> Result<(Expr, usize), Diagnostic> {
        let span = self.bump().span;
        let parts = self.child(Self::parse_if_parts)?;
        let height = self.level(parts.height, span)?;
        Ok((
            Expr::If {
                cond: Box::new(parts.cond),
                then_body: parts.then_body,
                else_body: parts.else_body,
                span,
            },
            height,
        ))
    }

    fn parse_if_parts(&mut self) -> Result<IfParts, Diagnostic> {
        let (cond, cond_h) = self.parse_expr_no_struct_lit()?;
        let (then_body, _, then_h) = self.parse_block()?;
        let (else_body, else_h) = if self.eat_kw("else") {
            self.parse_else_body()?
        } else {
            (Vec::new(), 0)
        };
        Ok(IfParts {
            cond,
            then_body,
            else_body,
            height: cond_h.max(then_h).max(else_h),
        })
    }

    fn parse_else_body(&mut self) -> Result<(Vec<Stmt>, usize), Diagnostic> {
        if !matches!(self.peek().kind, TokKind::Ident("if")) {
            let (else_body, _, else_h) = self.parse_block()?;
            return Ok((else_body, else_h));
        }
        let nested_span = self.peek().span;
        let (nested, nested_h) = self.child(Self::parse_primary)?;
        let stmt_h = self.level(nested_h, nested_span)?;
        Ok((vec![Stmt::Expr(nested)], stmt_h))
    }

    fn parse_loop(&mut self) -> Result<(Expr, usize), Diagnostic> {
        let span = self.bump().span;
        let (body, _, body_h) = self.child(Self::parse_block)?;
        let height = self.level(body_h, span)?;
        Ok((Expr::Loop { body, span }, height))
    }

    fn parse_match(&mut self) -> Result<(Expr, usize), Diagnostic> {
        let span = self.bump().span;
        let (scrutinee, arms, child_h) = self.child(Self::parse_match_parts)?;
        let height = self.level(child_h, span)?;
        Ok((
            Expr::Match {
                scrutinee: Box::new(scrutinee),
                arms,
                span,
            },
            height,
        ))
    }

    fn parse_match_parts(&mut self) -> Result<(Expr, Vec<MatchArm>, usize), Diagnostic> {
        let (scrutinee, mut max_h) = self.parse_expr_no_struct_lit()?;
        self.expect_tok(&TokKind::LBrace)?;
        let mut arms = Vec::new();
        while !matches!(self.peek().kind, TokKind::RBrace | TokKind::Eof) {
            let (pat, binding) = self.parse_match_pattern()?;
            self.expect_tok(&TokKind::FatArrow)?;
            let (val, val_h) = self.parse_expr_tree(0)?;
            max_h = max_h.max(val_h);
            arms.push(MatchArm {
                pat,
                binding,
                expr: val,
            });
            if !matches!(self.peek().kind, TokKind::Comma) {
                break;
            }
            self.bump();
        }
        self.expect_tok(&TokKind::RBrace)?;
        Ok((scrutinee, arms, max_h))
    }

    fn parse_match_pattern(&mut self) -> Result<(String, Option<String>), Diagnostic> {
        let pat_tok = self.bump();
        match pat_tok.kind {
            TokKind::Ident(s) => {
                let (full_pat, _) = self.parse_path_tail(s.to_owned(), pat_tok.span)?;
                if !matches!(self.peek().kind, TokKind::LParen) {
                    return Ok((full_pat, None));
                }
                self.bump();
                let (b, _) = self.expect_ident()?;
                self.expect_tok(&TokKind::RParen)?;
                Ok((full_pat, Some(b)))
            }
            TokKind::Int(n) => Ok((n.to_string(), None)),
            other => Err(diag(
                crate::catalog::DIAG_SYN_PATTERN,
                self.file,
                pat_tok.span,
                "",
                &format!("Expected match pattern identifier or integer literal, found {other:?}."),
                FixKind::Mechanical,
            )),
        }
    }

    fn parse_path_expr(&mut self, name: String, span: Span) -> Result<(Expr, usize), Diagnostic> {
        let (name, type_args, type_args_height, last_span) =
            self.parse_expr_path_tail(name, span)?;
        let head = PathHead {
            name,
            type_args,
            type_args_height,
            span,
        };
        if matches!(self.peek().kind, TokKind::LParen) && self.peek().span.line == last_span.line {
            return self.parse_call(head);
        }
        let struct_lit_head = self.allow_struct_lit
            && matches!(self.peek().kind, TokKind::LBrace)
            && head
                .name
                .rsplit("::")
                .next()
                .and_then(|s| s.chars().next())
                .is_some_and(|c| c.is_ascii_uppercase());
        if struct_lit_head {
            return self.parse_struct_lit(head);
        }
        Ok((Expr::Ident(head.name, head.span), self.level(0, head.span)?))
    }

    fn parse_call(&mut self, head: PathHead) -> Result<(Expr, usize), Diagnostic> {
        let (args, args_h) = self.parse_args()?;
        let height = self.level(head.type_args_height.max(args_h), head.span)?;
        Ok((
            Expr::Call {
                callee: head.name,
                type_args: head.type_args,
                args,
                span: head.span,
            },
            height,
        ))
    }

    fn parse_struct_lit(&mut self, head: PathHead) -> Result<(Expr, usize), Diagnostic> {
        self.bump();
        let (fields, fields_h) = self.child(Self::parse_struct_lit_fields)?;
        self.expect_tok(&TokKind::RBrace)?;
        let height = self.level(head.type_args_height.max(fields_h), head.span)?;
        Ok((
            Expr::StructLit {
                name: head.name,
                type_args: head.type_args,
                fields,
                span: head.span,
            },
            height,
        ))
    }

    fn parse_struct_lit_fields(&mut self) -> Result<(Vec<(String, Expr)>, usize), Diagnostic> {
        let mut fields = Vec::new();
        let mut max_h = 0;
        while !matches!(self.peek().kind, TokKind::RBrace | TokKind::Eof) {
            let (fname, _) = self.expect_ident()?;
            self.expect_tok(&TokKind::Colon)?;
            let (fval, fval_h) = self.parse_expr_tree(0)?;
            fields.push((fname, fval));
            max_h = max_h.max(fval_h);
            if !matches!(self.peek().kind, TokKind::Comma) {
                break;
            }
            self.bump();
        }
        Ok((fields, max_h))
    }
}

/// Parses `.sn` source into an AST module.
pub fn parse_module(file: &str, src: &str) -> Result<Module, Vec<Diagnostic>> {
    let toks = lex(file, src)?;
    let mut parser = Parser {
        file,
        toks,
        pos: 0,
        allow_struct_lit: true,
        open_levels: 0,
    };
    parser.parse_module()
}

fn validate_fn_attrs(attrs: ItemAttrs, span: Span, file: &str, errs: &mut Vec<Diagnostic>) {
    if attrs.is_allow_secret {
        errs.push(diag(
            crate::catalog::DIAG_SYN_ATTR,
            file,
            span,
            "",
            "'@allow_secret' is only valid on 'extern fn'.",
            FixKind::Mechanical,
        ));
    }
    if attrs.is_trusted_extern {
        errs.push(diag(
            crate::catalog::DIAG_SYN_ATTR,
            file,
            span,
            "",
            "'@trusted_extern' is only valid on 'extern fn'.",
            FixKind::Mechanical,
        ));
    }
}

fn validate_extern_attrs(attrs: ItemAttrs, span: Span, file: &str, errs: &mut Vec<Diagnostic>) {
    if attrs.is_crypto_leaf {
        errs.push(diag(
            crate::catalog::DIAG_SYN_ATTR,
            file,
            span,
            "",
            "'@crypto_leaf' is only valid on 'fn' declarations.",
            FixKind::Mechanical,
        ));
    }
}

fn reject_any_attrs(attrs: ItemAttrs, span: Span, file: &str, errs: &mut Vec<Diagnostic>) {
    if !attrs.is_empty() {
        errs.push(diag(
            crate::catalog::DIAG_SYN_ATTR,
            file,
            span,
            "",
            "Attributes are only valid on 'fn', 'impl' methods, and 'extern fn'.",
            FixKind::Mechanical,
        ));
    }
}

#[allow(clippy::result_large_err)]
fn validate_contract_fallback_stmts(
    stmts: &[Stmt],
    file: &str,
    fn_name: &str,
) -> Result<(), Diagnostic> {
    for st in stmts {
        match st {
            Stmt::Let { value, .. } => validate_contract_fallback_ast(value, file, fn_name)?,
            Stmt::Expr(e) => validate_contract_fallback_ast(e, file, fn_name)?,
            Stmt::Assign { span, .. }
            | Stmt::IndexAssign { span, .. }
            | Stmt::While { span, .. }
            | Stmt::ForRange { span, .. }
            | Stmt::Return { span, .. }
            | Stmt::Break(span)
            | Stmt::Continue(span) => {
                return Err(diag(
                    crate::catalog::DIAG_CONTRACT_UNSUPPORTED_EXPR,
                    file,
                    *span,
                    fn_name,
                    "Unsupported statement inside 'requires ... else' fallback.",
                    FixKind::Mechanical,
                ));
            }
        }
    }
    Ok(())
}

#[allow(clippy::result_large_err)]
fn validate_contract_fallback_ast(
    expr: &Expr,
    file: &str,
    fn_name: &str,
) -> Result<(), Diagnostic> {
    match expr {
        Expr::Int(_, _) | Expr::Bool(_, _) | Expr::Str(_, _) | Expr::Ident(_, _) => Ok(()),
        Expr::Field { target, .. } => validate_contract_fallback_ast(target, file, fn_name),
        Expr::Index { target, index, .. } => {
            validate_contract_fallback_ast(target, file, fn_name)?;
            validate_contract_fallback_ast(index, file, fn_name)
        }
        Expr::Bin { lhs, rhs, .. } => {
            validate_contract_fallback_ast(lhs, file, fn_name)?;
            validate_contract_fallback_ast(rhs, file, fn_name)
        }
        Expr::Unary { expr: inner, .. } => validate_contract_fallback_ast(inner, file, fn_name),
        Expr::Borrow { target, .. } => validate_contract_fallback_ast(target, file, fn_name),
        Expr::ArrayLit(elems, _) => {
            for e in elems {
                validate_contract_fallback_ast(e, file, fn_name)?;
            }
            Ok(())
        }
        Expr::ArrayRepeat { value, .. } => validate_contract_fallback_ast(value, file, fn_name),
        Expr::StructLit { fields, .. } => {
            for (_, v) in fields {
                validate_contract_fallback_ast(v, file, fn_name)?;
            }
            Ok(())
        }
        Expr::Call {
            callee, args, span, ..
        } => {
            if callee == "ct_eq" {
                return Err(diag(
                    crate::catalog::DIAG_SN_INV_01,
                    file,
                    *span,
                    fn_name,
                    "Contract fallback cannot call ct_eq or inspect Secret<T> (SN-INV-01).",
                    FixKind::PqcUnsafe,
                ));
            }
            for a in args {
                validate_contract_fallback_ast(a, file, fn_name)?;
            }
            Ok(())
        }
        Expr::MethodCall { receiver, args, .. } => {
            validate_contract_fallback_ast(receiver, file, fn_name)?;
            for a in args {
                validate_contract_fallback_ast(a, file, fn_name)?;
            }
            Ok(())
        }
        Expr::If {
            cond,
            then_body,
            else_body,
            ..
        } => {
            validate_contract_fallback_ast(cond, file, fn_name)?;
            validate_contract_fallback_stmts(then_body, file, fn_name)?;
            validate_contract_fallback_stmts(else_body, file, fn_name)
        }
        Expr::Match {
            scrutinee, arms, ..
        } => {
            validate_contract_fallback_ast(scrutinee, file, fn_name)?;
            for arm in arms {
                validate_contract_fallback_ast(&arm.expr, file, fn_name)?;
            }
            Ok(())
        }
        Expr::Loop { span, .. } | Expr::Try(_, span) => Err(diag(
            crate::catalog::DIAG_CONTRACT_UNSUPPORTED_EXPR,
            file,
            *span,
            fn_name,
            "Unsupported expression form in 'requires ... else' fallback.",
            FixKind::Mechanical,
        )),
    }
}

fn fallback_needs_parens(expr: &Expr) -> bool {
    match expr {
        Expr::StructLit { .. } | Expr::If { .. } | Expr::Match { .. } => true,
        Expr::Field { target, .. }
        | Expr::Index { target, .. }
        | Expr::MethodCall {
            receiver: target, ..
        } => fallback_needs_parens(target),
        _ => false,
    }
}

#[allow(clippy::result_large_err)]
fn validate_contract_expr_ast(expr: &Expr, file: &str, fn_name: &str) -> Result<(), Diagnostic> {
    match expr {
        Expr::Int(_, _) | Expr::Bool(_, _) | Expr::Str(_, _) | Expr::Ident(_, _) => Ok(()),
        Expr::Field { target, .. } => validate_contract_expr_ast(target, file, fn_name),
        Expr::Index { target, index, .. } => {
            validate_contract_expr_ast(target, file, fn_name)?;
            validate_contract_expr_ast(index, file, fn_name)
        }
        Expr::Bin { lhs, rhs, .. } => {
            validate_contract_expr_ast(lhs, file, fn_name)?;
            validate_contract_expr_ast(rhs, file, fn_name)
        }
        Expr::Unary { expr: inner, .. } => validate_contract_expr_ast(inner, file, fn_name),
        Expr::Call { callee, span, .. } if callee == "ct_eq" => Err(diag(
            crate::catalog::DIAG_SN_INV_01,
            file,
            *span,
            fn_name,
            "Contract predicate cannot call ct_eq or inspect Secret<T> (SN-INV-01).",
            FixKind::PqcUnsafe,
        )),
        Expr::Call { span, .. } | Expr::MethodCall { span, .. } => Err(diag(
            crate::catalog::DIAG_CONTRACT_IMPURE,
            file,
            *span,
            fn_name,
            "Contract predicate cannot call functions or methods; only pure expressions are allowed.",
            FixKind::Mechanical,
        )),
        Expr::If { span, .. }
        | Expr::Match { span, .. }
        | Expr::Loop { span, .. }
        | Expr::Borrow { span, .. }
        | Expr::Try(_, span)
        | Expr::StructLit { span, .. }
        | Expr::ArrayLit(_, span)
        | Expr::ArrayRepeat { span, .. } => Err(diag(
            crate::catalog::DIAG_CONTRACT_UNSUPPORTED_EXPR,
            file,
            *span,
            fn_name,
            "Unsupported expression form in contract predicate.",
            FixKind::Mechanical,
        )),
    }
}

/// Formats a parsed module into canonical `.sn` text (4-space indent, LF, sorted effects).
pub fn format_module(m: &Module) -> String {
    let mut out = String::new();
    if !m.uses.is_empty() {
        let mut uses = m.uses.clone();
        uses.sort_by(|a, b| {
            a.path
                .cmp(&b.path)
                .then_with(|| a.alias.cmp(&b.alias))
                .then_with(|| a.is_pub.cmp(&b.is_pub))
        });
        for u in &uses {
            if u.is_pub {
                out.push_str("pub ");
            }
            out.push_str("use ");
            out.push_str(&u.path.join("::"));
            if let Some(ref alias) = u.alias {
                out.push_str(" as ");
                out.push_str(alias);
            }
            out.push('\n');
        }
        out.push('\n');
    }
    for s in &m.structs {
        if s.is_pub {
            out.push_str("pub ");
        }
        out.push_str("struct ");
        out.push_str(&s.name);
        fmt_type_params(&s.type_params, &mut out);
        out.push_str(" {\n");
        for f in &s.fields {
            out.push_str("    ");
            out.push_str(&f.name);
            out.push_str(": ");
            out.push_str(&f.ty.to_string());
            out.push_str(",\n");
        }
        out.push_str("}\n\n");
    }
    for e in &m.enums {
        if e.is_pub {
            out.push_str("pub ");
        }
        out.push_str("enum ");
        out.push_str(&e.name);
        fmt_type_params(&e.type_params, &mut out);
        out.push_str(" {\n");
        for v in &e.variants {
            out.push_str("    ");
            out.push_str(&v.name);
            if let Some(ref ty) = v.payload {
                out.push('(');
                out.push_str(&ty.to_string());
                out.push(')');
            }
            out.push_str(",\n");
        }
        out.push_str("}\n\n");
    }
    for iface in &m.interfaces {
        if iface.is_pub {
            out.push_str("pub ");
        }
        out.push_str("interface ");
        out.push_str(&iface.name);
        out.push_str(" {\n");
        for meth in &iface.methods {
            out.push_str("    fn ");
            out.push_str(&meth.name);
            fmt_params(&meth.params, &mut out);
            out.push_str(" -> ");
            out.push_str(&meth.ret_ty.to_string());
            if let Some(ref effs) = meth.effects {
                fmt_effects(effs, &mut out);
            }
            out.push('\n');
        }
        out.push_str("}\n\n");
    }
    for c in &m.consts {
        if c.is_pub {
            out.push_str("pub ");
        }
        out.push_str("const ");
        out.push_str(&c.name);
        out.push_str(": ");
        out.push_str(&c.ty.to_string());
        out.push_str(" = ");
        fmt_expr(&c.value, &mut out, 0);
        out.push_str("\n\n");
    }
    for ex in &m.externs {
        for name in ex.attrs.canonical_names() {
            out.push('@');
            out.push_str(name);
            out.push('\n');
        }
        out.push_str("extern fn ");
        out.push_str(&ex.name);
        fmt_params(&ex.params, &mut out);
        out.push_str(" -> ");
        out.push_str(&ex.ret_ty.to_string());
        if !ex.effects.is_empty() {
            fmt_effects(&ex.effects, &mut out);
        }
        out.push_str("\n\n");
    }
    for f in &m.functions {
        fmt_fn_decl(f, &mut out, 0);
        out.push('\n');
    }
    for imp in &m.impls {
        out.push_str("impl ");
        out.push_str(&imp.interface_name);
        out.push_str(" for ");
        out.push_str(&imp.target_ty.to_string());
        out.push_str(" {\n");
        for f in &imp.methods {
            fmt_fn_decl(f, &mut out, 1);
        }
        out.push_str("}\n\n");
    }
    while out.ends_with("\n\n") {
        out.pop();
    }
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    out
}

fn fmt_type_params(params: &[TypeParam], out: &mut String) {
    if params.is_empty() {
        return;
    }
    out.push('<');
    for (i, p) in params.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        if p.is_const {
            out.push_str("const ");
            out.push_str(&p.name);
            out.push_str(": ");
            out.push_str(p.bound.as_deref().unwrap_or("U32"));
        } else {
            out.push_str(&p.name);
            if let Some(ref b) = p.bound {
                out.push_str(": ");
                out.push_str(b);
            }
        }
    }
    out.push('>');
}

fn fmt_type_args(args: &[Ty], out: &mut String) {
    if args.is_empty() {
        return;
    }
    out.push_str("::<");
    for (i, a) in args.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        out.push_str(&a.to_string());
    }
    out.push('>');
}

fn fmt_fn_decl(f: &FnDecl, out: &mut String, indent: usize) {
    let pad = "    ".repeat(indent);
    for name in f.attrs.canonical_names() {
        out.push_str(&pad);
        out.push('@');
        out.push_str(name);
        out.push('\n');
    }
    out.push_str(&pad);
    if f.is_pub {
        out.push_str("pub ");
    }
    out.push_str("fn ");
    out.push_str(&f.name);
    fmt_type_params(&f.type_params, out);
    fmt_params(&f.params, out);
    out.push_str(" -> ");
    out.push_str(&f.ret_ty.to_string());
    if let Some(ref effs) = f.effects {
        fmt_effects(effs, out);
    }
    for c in &f.contracts {
        out.push_str(if c.is_ensures {
            " ensures "
        } else {
            " requires "
        });
        fmt_expr(&c.expr, out, indent);
        if let Some(ref fb) = c.fallback {
            out.push_str(" else ");
            if fallback_needs_parens(fb) {
                out.push('(');
                fmt_expr(fb, out, indent);
                out.push(')');
            } else {
                fmt_expr(fb, out, indent);
            }
        }
    }
    out.push_str(" {\n");
    fmt_stmts(&f.body, out, indent + 1);
    out.push_str(&pad);
    out.push_str("}\n");
}

fn fmt_params(params: &[Param], out: &mut String) {
    out.push('(');
    for (i, p) in params.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        out.push_str(&p.name);
        out.push_str(": ");
        out.push_str(&p.ty.to_string());
    }
    out.push(')');
}

fn fmt_effects(effs: &[Effect], out: &mut String) {
    let mut sorted = effs.to_vec();
    sorted.sort();
    sorted.dedup();
    out.push_str(" ! {");
    for (i, e) in sorted.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        out.push_str(e.as_str());
    }
    out.push('}');
}

fn fmt_stmts(stmts: &[Stmt], out: &mut String, indent: usize) {
    // `;` is optional and newlines are whitespace, so the parser continues a
    // statement into the next one when that one starts with `-` or `&`, and a
    // bare `return` takes the next statement as its value. Keep `;` there.
    // `prev_end`: byte index of the `\n` that ends the previous statement, and
    // whether that statement continues into any next statement.
    let mut prev_end: Option<(usize, bool)> = None;
    for st in stmts {
        let start = out.len();
        for _ in 0..indent {
            out.push_str("    ");
        }
        match st {
            Stmt::Let {
                name, ty, value, ..
            } => {
                out.push_str("let ");
                out.push_str(name);
                if let Some(t) = ty {
                    out.push_str(": ");
                    out.push_str(&t.to_string());
                }
                out.push_str(" = ");
                fmt_expr(value, out, indent);
                out.push('\n');
            }
            Stmt::Assign {
                name,
                fields,
                op,
                value,
                ..
            } => {
                out.push_str(name);
                for field in fields {
                    out.push('.');
                    out.push_str(field);
                }
                out.push(' ');
                out.push_str(op.as_str());
                out.push(' ');
                fmt_expr(value, out, indent);
                out.push('\n');
            }
            Stmt::IndexAssign {
                name,
                fields,
                index,
                op,
                value,
                ..
            } => {
                out.push_str(name);
                for field in fields {
                    out.push('.');
                    out.push_str(field);
                }
                out.push('[');
                fmt_expr(index, out, indent);
                out.push_str("] ");
                out.push_str(op.as_str());
                out.push(' ');
                fmt_expr(value, out, indent);
                out.push('\n');
            }
            Stmt::While { cond, body, .. } => {
                out.push_str("while ");
                fmt_expr(cond, out, indent);
                out.push_str(" {\n");
                fmt_stmts(body, out, indent + 1);
                for _ in 0..indent {
                    out.push_str("    ");
                }
                out.push_str("}\n");
            }
            Stmt::ForRange {
                var,
                start,
                end,
                body,
                ..
            } => {
                out.push_str("for ");
                out.push_str(var);
                out.push_str(" in ");
                fmt_expr(start, out, indent);
                out.push_str("..");
                fmt_expr(end, out, indent);
                out.push_str(" {\n");
                fmt_stmts(body, out, indent + 1);
                for _ in 0..indent {
                    out.push_str("    ");
                }
                out.push_str("}\n");
            }
            Stmt::Return { value, .. } => {
                if let Some(e) = value {
                    out.push_str("return ");
                    fmt_expr(e, out, indent);
                    out.push('\n');
                } else {
                    out.push_str("return\n");
                }
            }
            Stmt::Break(_) => out.push_str("break\n"),
            Stmt::Continue(_) => out.push_str("continue\n"),
            Stmt::Expr(e) => {
                fmt_expr(e, out, indent);
                out.push('\n');
            }
        }
        if let Some((nl, any_next)) = prev_end {
            let first = out[start..].trim_start().chars().next();
            if any_next || matches!(first, Some('-' | '&')) {
                out.insert(nl, ';');
            }
        }
        let end = out.len() - 1;
        prev_end = match st {
            Stmt::Return { value: None, .. } => Some((end, true)),
            Stmt::Let { .. }
            | Stmt::Assign { .. }
            | Stmt::IndexAssign { .. }
            | Stmt::Return { .. }
            | Stmt::Expr(_) => Some((end, false)),
            Stmt::While { .. } | Stmt::ForRange { .. } | Stmt::Break(_) | Stmt::Continue(_) => None,
        };
    }
}

fn fmt_expr(expr: &Expr, out: &mut String, indent: usize) {
    match expr {
        Expr::Int(n, _) => out.push_str(&n.to_string()),
        Expr::Bool(b, _) => out.push_str(if *b { "true" } else { "false" }),
        Expr::Str(s, _) => {
            out.push('"');
            for ch in s.chars() {
                match ch {
                    '\n' => out.push_str("\\n"),
                    '\t' => out.push_str("\\t"),
                    '\r' => out.push_str("\\r"),
                    '\\' => out.push_str("\\\\"),
                    '"' => out.push_str("\\\""),
                    c => out.push(c),
                }
            }
            out.push('"');
        }
        Expr::Ident(n, _) => out.push_str(n),
        Expr::Call {
            callee,
            type_args,
            args,
            ..
        } => {
            out.push_str(callee);
            fmt_type_args(type_args, out);
            out.push('(');
            for (i, a) in args.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                fmt_expr(a, out, indent);
            }
            out.push(')');
        }
        Expr::MethodCall {
            receiver,
            method,
            args,
            ..
        } => {
            fmt_postfix_target(receiver, out, indent);
            out.push('.');
            out.push_str(method);
            out.push('(');
            for (i, a) in args.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                fmt_expr(a, out, indent);
            }
            out.push(')');
        }
        Expr::Field { target, name, .. } => {
            fmt_postfix_target(target, out, indent);
            out.push('.');
            out.push_str(name);
        }
        Expr::Index { target, index, .. } => {
            fmt_postfix_target(target, out, indent);
            out.push('[');
            fmt_expr(index, out, indent);
            out.push(']');
        }
        Expr::ArrayLit(elems, _) => {
            out.push('[');
            for (i, e) in elems.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                fmt_expr(e, out, indent);
            }
            out.push(']');
        }
        Expr::ArrayRepeat {
            value,
            len,
            len_param,
            ..
        } => {
            out.push('[');
            fmt_expr(value, out, indent);
            out.push_str("; ");
            if let Some(p) = len_param {
                out.push_str(p);
            } else {
                out.push_str(&len.to_string());
            }
            out.push(']');
        }
        Expr::StructLit {
            name,
            type_args,
            fields,
            ..
        } => {
            out.push_str(name);
            fmt_type_args(type_args, out);
            out.push_str(" { ");
            for (i, (k, v)) in fields.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                out.push_str(k);
                out.push_str(": ");
                fmt_expr(v, out, indent);
            }
            out.push_str(" }");
        }
        Expr::Bin { op, lhs, rhs, .. } => {
            let wrap_lhs = matches!(lhs.as_ref(), Expr::Bin { op: lop, .. } if lop.precedence() < op.precedence());
            if wrap_lhs {
                out.push('(');
            }
            fmt_expr(lhs, out, indent);
            if wrap_lhs {
                out.push(')');
            }
            out.push(' ');
            out.push_str(op.as_str());
            out.push(' ');
            // Binary operators parse left-associative, so a right operand of the
            // same precedence only comes from parentheses: keep them. Regrouping
            // changes `a * (b % c)`, float sums, and where overflow traps fire.
            let wrap_rhs = matches!(
                rhs.as_ref(),
                Expr::Bin { op: rop, .. } if rop.precedence() <= op.precedence()
            );
            if wrap_rhs {
                out.push('(');
            }
            fmt_expr(rhs, out, indent);
            if wrap_rhs {
                out.push(')');
            }
        }
        Expr::Unary { op, expr, .. } => {
            out.push_str(op.as_str());
            let wrap = matches!(expr.as_ref(), Expr::Bin { .. });
            if wrap {
                out.push('(');
            }
            fmt_expr(expr, out, indent);
            if wrap {
                out.push(')');
            }
        }
        Expr::Borrow { is_mut, target, .. } => {
            out.push_str(if *is_mut { "&mut " } else { "&" });
            let wrap = matches!(target.as_ref(), Expr::Bin { .. });
            if wrap {
                out.push('(');
            }
            fmt_expr(target, out, indent);
            if wrap {
                out.push(')');
            }
        }
        Expr::Try(inner, _) => {
            fmt_postfix_target(inner, out, indent);
            out.push('?');
        }
        Expr::If {
            cond,
            then_body,
            else_body,
            ..
        } => {
            out.push_str("if ");
            fmt_expr(cond, out, indent);
            out.push_str(" {\n");
            fmt_stmts(then_body, out, indent + 1);
            for _ in 0..indent {
                out.push_str("    ");
            }
            out.push('}');
            if !else_body.is_empty() {
                out.push_str(" else {\n");
                fmt_stmts(else_body, out, indent + 1);
                for _ in 0..indent {
                    out.push_str("    ");
                }
                out.push('}');
            }
        }
        Expr::Loop { body, .. } => {
            out.push_str("loop {\n");
            fmt_stmts(body, out, indent + 1);
            for _ in 0..indent {
                out.push_str("    ");
            }
            out.push('}');
        }
        Expr::Match {
            scrutinee, arms, ..
        } => {
            out.push_str("match ");
            fmt_expr(scrutinee, out, indent);
            out.push_str(" {\n");
            for arm in arms {
                for _ in 0..=indent {
                    out.push_str("    ");
                }
                out.push_str(&arm.pat);
                if let Some(b) = &arm.binding {
                    out.push('(');
                    out.push_str(b);
                    out.push(')');
                }
                out.push_str(" => ");
                fmt_expr(&arm.expr, out, indent + 1);
                out.push_str(",\n");
            }
            for _ in 0..indent {
                out.push_str("    ");
            }
            out.push('}');
        }
    }
}

/// Writes the operand of a postfix form (`.m()`, `.f`, `[i]`, `?`). Postfix
/// binds tighter than prefix and binary operators, so those need parentheses.
fn fmt_postfix_target(target: &Expr, out: &mut String, indent: usize) {
    let wrap = matches!(
        target,
        Expr::Bin { .. } | Expr::Unary { .. } | Expr::Borrow { .. }
    );
    if wrap {
        out.push('(');
    }
    fmt_expr(target, out, indent);
    if wrap {
        out.push(')');
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf8_string_literal_roundtrips_and_tracks_escaped_newline_line() -> Result<(), String> {
        let src = "pub fn msg() -> Str ! {} {\n    \"café — नमस्ते\"\n}\n";
        let module = parse_module("utf8.sn", src).map_err(|d| format!("{d:?}"))?;
        let first_stmt = module.functions[0]
            .body
            .first()
            .ok_or("missing body stmt")?;
        let decoded = match first_stmt {
            Stmt::Expr(Expr::Str(s, _)) => s.clone(),
            other => return Err(format!("expected Expr::Str, got {other:?}")),
        };
        assert_eq!(decoded, "café — नमस्ते");

        let formatted = format_module(&module);
        let reparsed = parse_module("utf8.sn", &formatted).map_err(|d| format!("{d:?}"))?;
        let reparsed_stmt = reparsed.functions[0]
            .body
            .first()
            .ok_or("missing reparsed body stmt")?;
        match reparsed_stmt {
            Stmt::Expr(Expr::Str(s, _)) => assert_eq!(s, "café — नमस्ते"),
            other => return Err(format!("expected reparsed Expr::Str, got {other:?}")),
        }

        // Escaped newline inside a string literal must advance line tracking.
        let esc_nl = "pub fn f() -> U64 ! {} {\n    let s: Str = \"a\\\nb\"\n    42\n}\n";
        let toks = lex("esc_nl.sn", esc_nl).map_err(|d| format!("{d:?}"))?;
        let num_tok = toks
            .iter()
            .find(|t| matches!(t.kind, TokKind::Int(42)))
            .ok_or("missing Int(42) token")?;
        assert_eq!(num_tok.span.line, 4);

        // Escaped multi-byte UTF-8 character decodes to the full scalar value.
        let esc_mb = "pub fn mb() -> Str ! {} { \"\\é\" }\n";
        let mb_mod = parse_module("esc_mb.sn", esc_mb).map_err(|d| format!("{d:?}"))?;
        match mb_mod.functions[0].body.first() {
            Some(Stmt::Expr(Expr::Str(s, _))) => assert_eq!(s, "é"),
            other => return Err(format!("expected Expr::Str(\"é\"), got {other:?}")),
        }
        Ok(())
    }

    #[test]
    fn lex_bad_char_emits_single_char_boundary_span_and_escapes_invisible() -> Result<(), String> {
        let euro_src = "pub fn f() -> U64 ! {} { € }";
        let errs = match lex("bad.sn", euro_src) {
            Err(e) => e,
            Ok(_) => return Err("expected LEX_BAD_CHAR".to_owned()),
        };
        assert_eq!(errs.len(), 1, "{euro_src}: {errs:?}");
        let d = &errs[0];
        assert_eq!(d.code, crate::catalog::DIAG_LEX_BAD_CHAR);
        assert!(euro_src.is_char_boundary(d.span.start_byte));
        assert!(euro_src.is_char_boundary(d.span.end_byte));
        assert_eq!(&euro_src[d.span.start_byte..d.span.end_byte], "€");
        assert!(d.message.contains("'€'"), "got {:?}", d.message);

        // Control and invisible BiDi chars are rejected upfront by SN_ASSURE_UNICODE
        // with char-boundary spans and escaped U+XXXX hex codes.
        for (src, slice_want, msg_want, forbid_raw) in [
            (
                "pub fn f() -> U64 ! {} { \u{202E} }",
                "\u{202E}",
                "U+202E",
                '\u{202E}',
            ),
            (
                "pub fn f() -> U64 ! {} { \u{0007} }",
                "\u{0007}",
                "U+0007",
                '\u{0007}',
            ),
        ] {
            let errs = match lex("bad.sn", src) {
                Err(e) => e,
                Ok(_) => return Err("expected SN_ASSURE_UNICODE".to_owned()),
            };
            assert_eq!(errs.len(), 1, "{src}: {errs:?}");
            let d = &errs[0];
            assert_eq!(d.code, "SN_ASSURE_UNICODE");
            assert!(src.is_char_boundary(d.span.start_byte), "{src}: {d:?}");
            assert!(src.is_char_boundary(d.span.end_byte), "{src}: {d:?}");
            assert_eq!(&src[d.span.start_byte..d.span.end_byte], slice_want);
            assert!(d.message.contains(msg_want), "got {:?}", d.message);
            assert!(
                !d.message.contains(forbid_raw),
                "raw char leaked in {:?}",
                d.message
            );
        }
        Ok(())
    }
}
