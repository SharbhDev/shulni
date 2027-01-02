//! AST types, allowlists, and operator precedence for the `.sn` shader frontend.

use super::lex::TokKind;

pub(super) const ALLOWED_FX_IMPORTS: &[&str] = &["Vec2", "Vec3", "Vec4", "Mat2", "Mat3", "Mat4"];
pub(super) const ALLOWED_BUILTINS: &[&str] = &[
    "sin",
    "cos",
    "pow",
    "exp",
    "log",
    "sqrt",
    "abs",
    "clamp",
    "mix",
    "dot",
    "length",
    "normalize",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SnType {
    F32,
    U32,
    I32,
    Bool,
    Vec2,
    Vec3,
    Vec4,
    Mat2,
    Mat3,
    Mat4,
}

impl SnType {
    pub(super) fn from_name(raw: &str) -> Option<Self> {
        match raw {
            "F32" => Some(Self::F32),
            "U32" => Some(Self::U32),
            "I32" => Some(Self::I32),
            "Bool" => Some(Self::Bool),
            "Vec2" => Some(Self::Vec2),
            "Vec3" => Some(Self::Vec3),
            "Vec4" => Some(Self::Vec4),
            "Mat2" => Some(Self::Mat2),
            "Mat3" => Some(Self::Mat3),
            "Mat4" => Some(Self::Mat4),
            _ => None,
        }
    }

    pub(super) const fn is_uniform_allowed(self) -> bool {
        matches!(
            self,
            Self::F32 | Self::U32 | Self::I32 | Self::Vec2 | Self::Vec3 | Self::Vec4
        )
    }

    pub(super) const fn to_wgsl(self) -> &'static str {
        match self {
            Self::F32 => "f32",
            Self::U32 => "u32",
            Self::I32 => "i32",
            Self::Bool => "bool",
            Self::Vec2 => "vec2<f32>",
            Self::Vec3 => "vec3<f32>",
            Self::Vec4 => "vec4<f32>",
            Self::Mat2 => "mat2x2<f32>",
            Self::Mat3 => "mat3x3<f32>",
            Self::Mat4 => "mat4x4<f32>",
        }
    }
}

pub(super) struct FieldDecl {
    pub(super) name: String,
    pub(super) ty: SnType,
}

pub(super) struct ParamDecl {
    pub(super) name: String,
    pub(super) ty: SnType,
}

pub(super) struct FnDecl {
    pub(super) name: String,
    pub(super) params: Vec<ParamDecl>,
    pub(super) ret_ty: SnType,
    pub(super) body: Vec<Stmt>,
    pub(super) line: u32,
    pub(super) col: u32,
}

pub(super) enum Stmt {
    Let {
        mutable: bool,
        name: String,
        ty: Option<SnType>,
        value: Expr,
    },
    Assign {
        target: String,
        field: Option<String>,
        op: &'static str,
        value: Expr,
        line: u32,
        col: u32,
    },
    Return(Expr),
    If {
        cond: Expr,
        then_body: Vec<Stmt>,
        else_body: Option<Vec<Stmt>>,
    },
    For {
        iter: String,
        limit: u32,
        body: Vec<Stmt>,
        line: u32,
        col: u32,
    },
}

pub(super) enum Expr {
    Ident(String),
    Literal(String),
    Field {
        base: Box<Expr>,
        name: String,
    },
    Call {
        name: String,
        args: Vec<Expr>,
        line: u32,
        col: u32,
    },
    Unary {
        op: &'static str,
        operand: Box<Expr>,
    },
    Binary {
        op: &'static str,
        lhs: Box<Expr>,
        rhs: Box<Expr>,
    },
}

pub(super) struct Program {
    pub(super) uniforms: Option<Vec<FieldDecl>>,
    pub(super) functions: Vec<FnDecl>,
}

pub(super) const fn binary_op(kind: &TokKind) -> Option<(u8, &'static str)> {
    match kind {
        TokKind::PipePipe => Some((1, "||")),
        TokKind::AmpAmp => Some((2, "&&")),
        TokKind::EqEq => Some((3, "==")),
        TokKind::BangEq => Some((3, "!=")),
        TokKind::Lt => Some((4, "<")),
        TokKind::Le => Some((4, "<=")),
        TokKind::Gt => Some((4, ">")),
        TokKind::Ge => Some((4, ">=")),
        TokKind::Plus => Some((5, "+")),
        TokKind::Minus => Some((5, "-")),
        TokKind::Star => Some((6, "*")),
        TokKind::Slash => Some((6, "/")),
        TokKind::Percent => Some((6, "%")),
        _ => None,
    }
}
