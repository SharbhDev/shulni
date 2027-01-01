//! Typed SSA IR, static invariant checks (`SN-IR-01`..`SN-IR-05`), and Tarjan SCC memoization.

use crate::frontend::{
    AssignOp, BinOp, Diagnostic, Effect, Expr, FixKind, ItemAttrs, Module, Param, Span, Stmt, Ty,
    UnOp,
};
use crate::sha256::sha256_hex;
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write as _;

mod float_check;
mod for_literal;
mod int_narrow;
mod int_range;
mod names;
pub mod recursion;
mod type_match;
mod variant_paths;

pub use for_literal::{LITERAL_MARK, mark_literal_for_vars};

/// Typed basic-block index.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BlockId(pub u32);

/// Typed SSA value index.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ValueId(pub u32);

/// Lexical arena region identifier.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegionId {
    FrameArena,
    CallerArena,
    HeapPool,
}

/// Sorted effect bitset matching the 8 Wave 0 effects (`specs/sn.md` §3).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EffectSet(pub u16);

impl EffectSet {
    pub fn from_slice(effects: &[Effect]) -> Self {
        let mut bits = 0u16;
        for e in effects {
            bits |= Self::bit(*e);
        }
        Self(bits)
    }

    pub fn insert(&mut self, effect: Effect) {
        self.0 |= Self::bit(effect);
    }

    pub fn union_with(&mut self, other: Self) {
        self.0 |= other.0;
    }

    pub fn contains(self, effect: Effect) -> bool {
        (self.0 & Self::bit(effect)) != 0
    }

    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub fn has_yielding(self) -> bool {
        self.contains(Effect::Io)
            || self.contains(Effect::Timer)
            || self.contains(Effect::Task)
            || self.contains(Effect::BlockFfi)
    }

    pub fn to_vec(self) -> Vec<Effect> {
        let all = [
            Effect::Alloc,
            Effect::BlockFfi,
            Effect::Entropy,
            Effect::Io,
            Effect::PqcKem,
            Effect::PqcSign,
            Effect::Task,
            Effect::Timer,
        ];
        let mut out = Vec::new();
        for e in all {
            if self.contains(e) {
                out.push(e);
            }
        }
        out
    }

    fn bit(e: Effect) -> u16 {
        match e {
            Effect::Alloc => 1 << 0,
            Effect::BlockFfi => 1 << 1,
            Effect::Entropy => 1 << 2,
            Effect::Io => 1 << 3,
            Effect::PqcKem => 1 << 4,
            Effect::PqcSign => 1 << 5,
            Effect::Task => 1 << 6,
            Effect::Timer => 1 << 7,
        }
    }
}

/// Hardware memory profile (`specs/memory.md`, `features/memory.md`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TargetProfile {
    #[default]
    HostOsSlab,
    McuStaticVault,
}

impl TargetProfile {
    /// Canonical alias matching `sn-base::TargetProfile::Host`.
    pub const HOST: Self = Self::HostOsSlab;
    /// Canonical alias matching `sn-base::TargetProfile::McuRp2350`.
    pub const MCU_RP2350: Self = Self::McuStaticVault;

    /// Returns `true` for the freestanding `RP2350` MCU profile.
    pub const fn is_mcu(self) -> bool {
        matches!(self, Self::McuStaticVault)
    }

    /// Returns the canonical CLI profile name (`"host"` or `"rp2350"`).
    pub const fn canonical_name(self) -> &'static str {
        match self {
            Self::HostOsSlab => "host",
            Self::McuStaticVault => "rp2350",
        }
    }
}

/// Resolved IR type with static byte size and alignment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IrTy {
    Unit,
    Bool,
    U8,
    U16,
    U32,
    U64,
    I8,
    I16,
    I32,
    I64,
    F32,
    F64,
    Str,
    Bytes,
    SecretHandle,
    LockGuard,
    Handle(Box<IrTy>),
    Ref { is_mut: bool, inner: Box<IrTy> },
    Option(Box<IrTy>),
    Result(Box<IrTy>, Box<IrTy>),
    Array(Box<IrTy>, usize),
    Named(String),
}

impl IrTy {
    pub fn from_surface(ty: &Ty) -> Self {
        match ty {
            Ty::Named(n) => match n.as_str() {
                "Unit" => Self::Unit,
                "Bool" => Self::Bool,
                "U8" => Self::U8,
                "U16" => Self::U16,
                "U32" => Self::U32,
                "U64" => Self::U64,
                "I8" => Self::I8,
                "I16" => Self::I16,
                "I32" => Self::I32,
                "I64" => Self::I64,
                "F32" => Self::F32,
                "F64" => Self::F64,
                "Str" => Self::Str,
                "Bytes" => Self::Bytes,
                "Secret" => Self::SecretHandle,
                "UntrustedInput" => Self::U64,
                "LockGuard" => Self::LockGuard,
                other => Self::Named(other.to_owned()),
            },
            Ty::Generic(n, _) if n == "Secret" => Self::SecretHandle,
            Ty::Generic(n, args) if n == "Untrusted" && args.len() == 1 => {
                Self::from_surface(&args[0])
            }
            Ty::Generic(n, args) if n == "Handle" && args.len() == 1 => {
                Self::Handle(Box::new(Self::from_surface(&args[0])))
            }
            Ty::Ref { is_mut, inner } => Self::Ref {
                is_mut: *is_mut,
                inner: Box::new(Self::from_surface(inner)),
            },
            Ty::Generic(n, args) if n == "Option" && args.len() == 1 => {
                Self::Option(Box::new(Self::from_surface(&args[0])))
            }
            Ty::Generic(n, args) if n == "Result" && args.len() == 2 => Self::Result(
                Box::new(Self::from_surface(&args[0])),
                Box::new(Self::from_surface(&args[1])),
            ),
            Ty::Generic(n, _) => Self::Named(n.clone()),
            Ty::Array(inner, len) => Self::Array(Box::new(Self::from_surface(inner)), *len),
            Ty::ArrayParam(inner, _) => Self::Array(Box::new(Self::from_surface(inner)), 0),
            Ty::ConstInt(_) => Self::U32,
        }
    }

    /// Reports whether the C11 and wasm backends represent this type as an integer
    /// scalar value, not as a pointer to memory. This set holds the integer types,
    /// `Bool`, `Handle<T>`, `Secret<T>`, `LockGuard`, and each `Named` type that is
    /// not an aggregate. References and aggregates are not in this set.
    /// `is_aggregate` reports whether a `Named` type is a struct or a tagged enum.
    pub fn has_int_repr(&self, is_aggregate: impl Fn(&str) -> bool) -> bool {
        match self {
            Self::Bool
            | Self::U8
            | Self::U16
            | Self::U32
            | Self::U64
            | Self::I8
            | Self::I16
            | Self::I32
            | Self::I64
            | Self::SecretHandle
            | Self::LockGuard
            | Self::Handle(_) => true,
            Self::Named(n) => !is_aggregate(n),
            Self::Unit
            | Self::F32
            | Self::F64
            | Self::Str
            | Self::Bytes
            | Self::Ref { .. }
            | Self::Option(_)
            | Self::Result(_, _)
            | Self::Array(_, _) => false,
        }
    }

    pub fn c_name(&self) -> &'static str {
        match self {
            Self::Unit => "void",
            Self::Bool => "uint8_t",
            Self::U8 => "uint8_t",
            Self::I8 => "int8_t",
            Self::U16 => "uint16_t",
            Self::I16 => "int16_t",
            Self::U32 => "uint32_t",
            Self::I32 => "int32_t",
            Self::U64 | Self::SecretHandle | Self::LockGuard | Self::Handle(_) => "uint64_t",
            Self::Ref { .. } => "void *",
            Self::I64 => "int64_t",
            Self::F32 => "float",
            Self::F64 => "double",
            Self::Str | Self::Bytes => "srx_slice_t",
            Self::Option(_) | Self::Result(_, _) | Self::Array(_, _) | Self::Named(_) => "uint64_t",
        }
    }

    /// Writes deterministic identifier-safe type mangling directly into `out`.
    pub fn write_mangled(&self, out: &mut String) {
        match self {
            Self::Unit => out.push_str("unit"),
            Self::Bool => out.push_str("bool"),
            Self::U8 => out.push_str("u8"),
            Self::I8 => out.push_str("i8"),
            Self::U16 => out.push_str("u16"),
            Self::I16 => out.push_str("i16"),
            Self::U32 => out.push_str("u32"),
            Self::I32 => out.push_str("i32"),
            Self::U64 => out.push_str("u64"),
            Self::I64 => out.push_str("i64"),
            Self::F32 => out.push_str("f32"),
            Self::F64 => out.push_str("f64"),
            Self::Str => out.push_str("str"),
            Self::Bytes => out.push_str("bytes"),
            Self::SecretHandle => out.push_str("secret"),
            Self::LockGuard => out.push_str("lock_guard"),
            Self::Handle(inner) => {
                out.push_str("handle_");
                inner.write_mangled(out);
            }
            Self::Ref { is_mut, inner } => {
                out.push_str(if *is_mut { "ref_mut_" } else { "ref_" });
                inner.write_mangled(out);
            }
            Self::Option(inner) => {
                out.push_str("opt_");
                inner.write_mangled(out);
            }
            Self::Result(ok, err) => {
                out.push_str("res_");
                ok.write_mangled(out);
                out.push('_');
                err.write_mangled(out);
            }
            Self::Array(inner, len) => {
                out.push_str("arr_");
                inner.write_mangled(out);
                let _ = write!(out, "_{len}");
            }
            Self::Named(n) => out.push_str(n),
        }
    }

    /// Deterministic identifier-safe type mangling used for C typedefs and signature hashes.
    pub fn mangle(&self) -> String {
        let mut out = String::new();
        self.write_mangled(&mut out);
        out
    }

    pub fn byte_size(&self) -> usize {
        match self {
            Self::Unit => 0,
            Self::Bool | Self::U8 | Self::I8 => 1,
            Self::U16 | Self::I16 => 2,
            Self::U32 | Self::I32 | Self::F32 => 4,
            Self::U64
            | Self::I64
            | Self::F64
            | Self::SecretHandle
            | Self::LockGuard
            | Self::Handle(_)
            | Self::Ref { .. }
            | Self::Named(_) => 8,
            Self::Str | Self::Bytes => 16,
            Self::Option(_) | Self::Result(_, _) | Self::Array(_, _) => 8,
        }
    }

    pub fn align(&self) -> usize {
        match self {
            Self::Str | Self::Bytes => 4,
            _ => self.byte_size().clamp(1, 8),
        }
    }

    /// Computes exact ISO C11 `(size, align)` matching `c11.rs` typedef layouts.
    pub fn layout_of(&self, type_layouts: &BTreeMap<String, (usize, usize)>) -> (usize, usize) {
        match self {
            Self::Named(n) => type_layouts
                .get(n)
                .copied()
                .unwrap_or((self.byte_size(), self.align())),
            Self::Array(inner, len) => {
                if *len == 0 || matches!(inner.as_ref(), Self::Unit) {
                    (1, 1)
                } else {
                    let (isz, ial) = inner.layout_of(type_layouts);
                    let size = isz.saturating_mul(*len).max(1);
                    (align_up(size, ial), ial)
                }
            }
            Self::Option(inner) => {
                if matches!(inner.as_ref(), Self::Unit) {
                    (1, 1)
                } else {
                    let (isz, ial) = inner.layout_of(type_layouts);
                    let off = align_up(1, ial);
                    (align_up(off.saturating_add(isz), ial), ial)
                }
            }
            Self::Result(ok, err) => {
                let mut u_size = 0usize;
                let mut u_align = 1usize;
                if !matches!(ok.as_ref(), Self::Unit) {
                    let (sz, al) = ok.layout_of(type_layouts);
                    u_size = u_size.max(sz);
                    u_align = u_align.max(al);
                }
                if !matches!(err.as_ref(), Self::Unit) {
                    let (sz, al) = err.layout_of(type_layouts);
                    u_size = u_size.max(sz);
                    u_align = u_align.max(al);
                }
                if u_size == 0 {
                    (1, 1)
                } else {
                    let off = align_up(1, u_align);
                    (align_up(off.saturating_add(u_size), u_align), u_align)
                }
            }
            other => (other.byte_size(), other.align()),
        }
    }

    /// Returns `true` when this type stores no raw pointers across yield points.
    /// `Str` and `Bytes` lower to offset-only 16-byte `srx_slice_t` handles.
    pub fn is_pointer_free(&self) -> bool {
        match self {
            Self::Option(inner) => inner.is_pointer_free(),
            Self::Result(ok, err) => ok.is_pointer_free() && err.is_pointer_free(),
            Self::Array(inner, _) => inner.is_pointer_free(),
            Self::Ref { .. } => false,
            Self::Unit
            | Self::Bool
            | Self::U8
            | Self::U16
            | Self::U32
            | Self::U64
            | Self::I8
            | Self::I16
            | Self::I32
            | Self::I64
            | Self::F32
            | Self::F64
            | Self::Str
            | Self::Bytes
            | Self::SecretHandle
            | Self::LockGuard
            | Self::Handle(_)
            | Self::Named(_) => true,
        }
    }
}

fn align_up(val: usize, align: usize) -> usize {
    let a = align.max(1);
    let rem = val % a;
    if rem == 0 { val } else { val + (a - rem) }
}

/// SSA instruction (Wave 0 subset).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Instr {
    ConstInt {
        dst: ValueId,
        val: i64,
    },
    ConstBool {
        dst: ValueId,
        val: bool,
    },
    BinWrap {
        dst: ValueId,
        op: BinOp,
        lhs: ValueId,
        rhs: ValueId,
    },
    Call {
        dst: ValueId,
        callee: String,
        args: Vec<ValueId>,
    },
    CallEffect {
        dst: ValueId,
        callee: String,
        effect: EffectSet,
    },
    AllocArena {
        dst: ValueId,
        region: RegionId,
        bytes: usize,
    },
    CtEq {
        dst: ValueId,
        lhs: ValueId,
        rhs: ValueId,
    },
}

/// Block terminator.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Terminator {
    Jump(BlockId),
    Yield { resume: BlockId },
    Trap(&'static str),
    Return(Option<ValueId>),
}

/// Lowered struct field descriptor for `ModuleSeam` header emission.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StructFieldIr {
    pub name: String,
    pub ty: IrTy,
    pub offset: usize,
}

/// Lowered struct descriptor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StructIr {
    pub is_pub: bool,
    pub name: String,
    pub fields: Vec<StructFieldIr>,
    pub size: usize,
    pub align: usize,
}

/// One hoisted parameter or local stored in a yielding function's `Frame_<fn>_t`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FrameSlotIr {
    pub field_name: String,
    pub source_name: String,
    pub let_span: Option<Span>,
    pub ty: IrTy,
    pub offset: usize,
    pub size: usize,
    pub align: usize,
}

/// One static yielding call suspension point inside a yielding function.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct YieldPointIr {
    pub state_id: u32,
    pub resume_state: u32,
    pub callee: String,
    pub subframe_bytes: usize,
}

/// Lowered function frame layout (supports disjoint sibling sub-frame union overlapping).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FrameLayout {
    pub frame_bytes: usize,
    pub align: usize,
    pub subframe_unions: Vec<(String, usize)>,
    pub live_offsets: Vec<(String, usize)>,
    pub live_slots: Vec<FrameSlotIr>,
    pub yield_points: Vec<YieldPointIr>,
    pub state_count: u32,
}

/// Lowered `extern fn` descriptor for C11 prototype emission.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExternIr {
    pub name: String,
    pub params: Vec<(String, IrTy)>,
    pub ret_ty: IrTy,
    pub effects: EffectSet,
    pub attrs: ItemAttrs,
}

/// Contract clause kind (`Q1`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContractKind {
    Requires,
    Ensures,
}

/// Checked contract clause attached to a function IR node (`Q1`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContractIr {
    pub kind: ContractKind,
    pub expr: Expr,
    pub fallback: Option<Expr>,
    pub span: Span,
}

/// Lowered enum variant descriptor (supports unit and payload variants).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EnumVariantIr {
    pub name: String,
    pub payload: Option<IrTy>,
}

/// Lowered enum descriptor for C11 tag enum or tagged-union struct emission.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EnumIr {
    pub is_pub: bool,
    pub name: String,
    pub variants: Vec<EnumVariantIr>,
    pub has_payloads: bool,
    pub size: usize,
    pub align: usize,
    pub data_offset: usize,
}

/// Lowered module constant descriptor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConstIr {
    pub is_pub: bool,
    pub name: String,
    pub ty: IrTy,
    pub value: Expr,
}

/// Lowered function IR with deterministic hashes and memoized SCC summary.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FnIr {
    pub id: u32,
    pub is_pub: bool,
    pub attrs: ItemAttrs,
    pub origin_module: String,
    pub name: String,
    pub params: Vec<(String, IrTy, bool)>,
    pub ret_ty: IrTy,
    pub ret_is_secret: bool,
    pub declared_effects: EffectSet,
    pub inferred_effects: EffectSet,
    pub instrs: Vec<Instr>,
    pub terminator: Terminator,
    pub body: Vec<Stmt>,
    pub contracts: Vec<ContractIr>,
    pub contract_hash: String,
    pub frame_layout: FrameLayout,
    pub span: Span,
    pub body_hash: String,
    pub sig_hash: String,
    pub dep_env_hash: String,
    pub has_yield: bool,
    pub body_callees: Vec<String>,
    /// Integer `+ - *` sites (`span_key`) that the range prover shows cannot overflow.
    /// Backends emit plain arithmetic for these sites instead of `BinOpTrap`.
    pub proven_arith: BTreeSet<SpanKey>,
    /// Every integer `+ - *` and unary `-` site that runs, with its type. A site
    /// that is not in [`Self::proven_arith`] can trap.
    pub arith_sites: BTreeMap<SpanKey, IrTy>,
    /// Result type of each `if` and `match` in `body`, typed in its arm scopes.
    /// Both backends read it, so they agree with `check`.
    pub arm_tys: BTreeMap<SpanKey, IrTy>,
}

/// Lowered module IR.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModuleIr {
    pub module_path: String,
    pub source_hash: String,
    pub structs: Vec<StructIr>,
    pub enums: Vec<EnumIr>,
    pub consts: Vec<ConstIr>,
    pub externs: Vec<ExternIr>,
    pub functions: Vec<FnIr>,
    pub extern_effects: BTreeMap<String, EffectSet>,
    pub dep_edges: Vec<(String, String)>,
    pub scc_summaries: Vec<SccSummary>,
    /// Number of function visits in the Tarjan traversal.
    pub scc_function_visits: usize,
    pub ir_cache_hits: usize,
    pub ir_cache_misses: usize,
    pub extern_attrs_hash: String,
    pub no_trap_fns: usize,
    pub requires_guard_fns: usize,
    pub trap_sites_checked: usize,
    pub warnings: Vec<Diagnostic>,
}

/// Advisory `RP2350` inline buffer warning threshold in bytes (`RFC` `Q2`).
pub const MCU_INLINE_WARN_BYTES: usize = 256;

/// Hard `RP2350` inline buffer error threshold in bytes (`RFC` `Q2`).
pub const MCU_INLINE_MAX_BYTES: usize = 4096;

/// Tarjan SCC memoization summary (`SN-IR-05`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SccSummary {
    pub members: Vec<String>,
    pub sig_hash: String,
    pub inferred_effect_hash: String,
    pub inferred_frame_bytes: usize,
}

fn make_diag(
    code: &str,
    file: &str,
    span: Span,
    fn_name: &str,
    msg: String,
    fix_kind: FixKind,
) -> Diagnostic {
    Diagnostic {
        code: code.to_owned(),
        file: file.to_owned(),
        span,
        fn_name: fn_name.to_owned(),
        message: msg,
        fix_kind,
        delta: String::new(),
    }
}

fn is_inline_container_type_name(name: &str) -> bool {
    let base = name.rsplit("::").next().unwrap_or(name);
    matches!(base, "InlineStr" | "InlineBuf")
        || base.ends_with("__InlineStr")
        || base.ends_with("__InlineBuf")
}

fn is_inline_container_call_name(name: &str) -> bool {
    let base = name.rsplit("::").next().unwrap_or(name);
    is_inline_container_type_name(base)
        || base.starts_with("inline_str_")
        || base.starts_with("inline_buf_")
        || base.contains("__inline_str_")
        || base.contains("__inline_buf_")
}

fn is_monomorphized_inline_container_name(name: &str) -> bool {
    name.starts_with("InlineStr__")
        || name.starts_with("InlineBuf__")
        || name.contains("__InlineStr__")
        || name.contains("__InlineBuf__")
}

fn ty_has_secret_container(ty: &Ty) -> Option<&'static str> {
    match ty {
        Ty::Generic(name, args) => {
            if args.iter().any(Ty::contains_secret) {
                let base = name.rsplit("::").next().unwrap_or(name);
                if matches!(base, "Handle" | "SlabPool" | "FrameArena") {
                    return Some(match base {
                        "Handle" => "Handle",
                        "SlabPool" => "SlabPool",
                        _ => "FrameArena",
                    });
                }
                if base == "InlineStr" || base.ends_with("__InlineStr") {
                    return Some("InlineStr");
                }
                if base == "InlineBuf" || base.ends_with("__InlineBuf") {
                    return Some("InlineBuf");
                }
            }
            for a in args {
                if let Some(hit) = ty_has_secret_container(a) {
                    return Some(hit);
                }
            }
            None
        }
        Ty::Array(inner, _) | Ty::ArrayParam(inner, _) | Ty::Ref { inner, .. } => {
            ty_has_secret_container(inner)
        }
        Ty::Named(_) | Ty::ConstInt(_) => None,
    }
}

fn check_mem04_expr(expr: &Expr, file: &str, fn_name: &str, errs: &mut Vec<Diagnostic>) {
    match expr {
        Expr::Int(_, _) | Expr::Bool(_, _) | Expr::Str(_, _) | Expr::Ident(_, _) => {}
        Expr::Call {
            callee,
            type_args,
            args,
            span,
        } => {
            for ta in type_args {
                if let Some(c) = ty_has_secret_container(ta) {
                    errs.push(make_diag(
                        crate::catalog::DIAG_SN_MEM_04,
                        file,
                        *span,
                        fn_name,
                        format!("Storing Secret<T> inside {c}<T> is forbidden (SN-MEM-04)."),
                        FixKind::PqcUnsafe,
                    ));
                }
            }
            if is_inline_container_call_name(callee) && type_args.iter().any(Ty::contains_secret) {
                let label = if callee.contains("inline_str") || callee.contains("InlineStr") {
                    "InlineStr"
                } else {
                    "InlineBuf"
                };
                errs.push(make_diag(
                    crate::catalog::DIAG_SN_MEM_04,
                    file,
                    *span,
                    fn_name,
                    format!("Storing Secret<T> inside {label}<T> is forbidden (SN-MEM-04)."),
                    FixKind::PqcUnsafe,
                ));
            }
            for a in args {
                check_mem04_expr(a, file, fn_name, errs);
            }
        }
        Expr::StructLit {
            name,
            type_args,
            fields,
            span,
        } => {
            for ta in type_args {
                if let Some(c) = ty_has_secret_container(ta) {
                    errs.push(make_diag(
                        crate::catalog::DIAG_SN_MEM_04,
                        file,
                        *span,
                        fn_name,
                        format!("Storing Secret<T> inside {c}<T> is forbidden (SN-MEM-04)."),
                        FixKind::PqcUnsafe,
                    ));
                }
            }
            if is_inline_container_type_name(name) && type_args.iter().any(Ty::contains_secret) {
                let label = if name.contains("InlineStr") {
                    "InlineStr"
                } else {
                    "InlineBuf"
                };
                errs.push(make_diag(
                    crate::catalog::DIAG_SN_MEM_04,
                    file,
                    *span,
                    fn_name,
                    format!("Storing Secret<T> inside {label}<T> is forbidden (SN-MEM-04)."),
                    FixKind::PqcUnsafe,
                ));
            }
            for (_, v) in fields {
                check_mem04_expr(v, file, fn_name, errs);
            }
        }
        Expr::MethodCall { receiver, args, .. } => {
            check_mem04_expr(receiver, file, fn_name, errs);
            for a in args {
                check_mem04_expr(a, file, fn_name, errs);
            }
        }
        Expr::Field { target, .. } => check_mem04_expr(target, file, fn_name, errs),
        Expr::Index { target, index, .. } => {
            check_mem04_expr(target, file, fn_name, errs);
            check_mem04_expr(index, file, fn_name, errs);
        }
        Expr::ArrayLit(elems, _) => {
            for el in elems {
                check_mem04_expr(el, file, fn_name, errs);
            }
        }
        Expr::ArrayRepeat { value, .. } => check_mem04_expr(value, file, fn_name, errs),
        Expr::Bin { lhs, rhs, .. } => {
            check_mem04_expr(lhs, file, fn_name, errs);
            check_mem04_expr(rhs, file, fn_name, errs);
        }
        Expr::Unary { expr: inner, .. }
        | Expr::Borrow { target: inner, .. }
        | Expr::Try(inner, _) => check_mem04_expr(inner, file, fn_name, errs),
        Expr::If {
            cond,
            then_body,
            else_body,
            ..
        } => {
            check_mem04_expr(cond, file, fn_name, errs);
            check_mem04_stmts(then_body, file, fn_name, errs);
            check_mem04_stmts(else_body, file, fn_name, errs);
        }
        Expr::Loop { body, .. } => check_mem04_stmts(body, file, fn_name, errs),
        Expr::Match {
            scrutinee, arms, ..
        } => {
            check_mem04_expr(scrutinee, file, fn_name, errs);
            for arm in arms {
                check_mem04_expr(&arm.expr, file, fn_name, errs);
            }
        }
    }
}

fn check_mem04_stmts(stmts: &[Stmt], file: &str, fn_name: &str, errs: &mut Vec<Diagnostic>) {
    for st in stmts {
        match st {
            Stmt::Let {
                ty, value, span, ..
            } => {
                if let Some(t) = ty
                    && let Some(container) = ty_has_secret_container(t)
                {
                    errs.push(make_diag(
                        crate::catalog::DIAG_SN_MEM_04,
                        file,
                        *span,
                        fn_name,
                        format!(
                            "Storing Secret<T> inside {container}<T> is forbidden (SN-MEM-04)."
                        ),
                        FixKind::PqcUnsafe,
                    ));
                }
                check_mem04_expr(value, file, fn_name, errs);
            }
            Stmt::Assign { value, .. } => check_mem04_expr(value, file, fn_name, errs),
            Stmt::IndexAssign { index, value, .. } => {
                check_mem04_expr(index, file, fn_name, errs);
                check_mem04_expr(value, file, fn_name, errs);
            }
            Stmt::While { cond, body, .. } => {
                check_mem04_expr(cond, file, fn_name, errs);
                check_mem04_stmts(body, file, fn_name, errs);
            }
            Stmt::ForRange {
                start, end, body, ..
            } => {
                check_mem04_expr(start, file, fn_name, errs);
                check_mem04_expr(end, file, fn_name, errs);
                check_mem04_stmts(body, file, fn_name, errs);
            }
            Stmt::Return { value, .. } => {
                if let Some(v) = value {
                    check_mem04_expr(v, file, fn_name, errs);
                }
            }
            Stmt::Expr(e) => check_mem04_expr(e, file, fn_name, errs),
            Stmt::Break(_) | Stmt::Continue(_) => {}
        }
    }
}

fn check_mem04_module(module: &Module, errs: &mut Vec<Diagnostic>) {
    for s in &module.structs {
        for f in &s.fields {
            if let Some(c) = ty_has_secret_container(&f.ty) {
                errs.push(make_diag(
                    crate::catalog::DIAG_SN_MEM_04,
                    &module.file,
                    s.span,
                    &s.name,
                    format!("Storing Secret<T> inside {c}<T> is forbidden (SN-MEM-04)."),
                    FixKind::PqcUnsafe,
                ));
            }
        }
    }
    for en in &module.enums {
        for v in &en.variants {
            if let Some(pty) = &v.payload
                && let Some(c) = ty_has_secret_container(pty)
            {
                errs.push(make_diag(
                    crate::catalog::DIAG_SN_MEM_04,
                    &module.file,
                    en.span,
                    &en.name,
                    format!("Storing Secret<T> inside {c}<T> is forbidden (SN-MEM-04)."),
                    FixKind::PqcUnsafe,
                ));
            }
        }
    }
    for cst in &module.consts {
        if let Some(c) = ty_has_secret_container(&cst.ty) {
            errs.push(make_diag(
                crate::catalog::DIAG_SN_MEM_04,
                &module.file,
                cst.span,
                &cst.name,
                format!("Storing Secret<T> inside {c}<T> is forbidden (SN-MEM-04)."),
                FixKind::PqcUnsafe,
            ));
        }
    }
    for ex in &module.externs {
        for p in &ex.params {
            if let Some(c) = ty_has_secret_container(&p.ty) {
                errs.push(make_diag(
                    crate::catalog::DIAG_SN_MEM_04,
                    &module.file,
                    ex.span,
                    &ex.name,
                    format!("Storing Secret<T> inside {c}<T> is forbidden (SN-MEM-04)."),
                    FixKind::PqcUnsafe,
                ));
            }
        }
        if let Some(c) = ty_has_secret_container(&ex.ret_ty) {
            errs.push(make_diag(
                crate::catalog::DIAG_SN_MEM_04,
                &module.file,
                ex.span,
                &ex.name,
                format!("Storing Secret<T> inside {c}<T> is forbidden (SN-MEM-04)."),
                FixKind::PqcUnsafe,
            ));
        }
    }
    for f in &module.functions {
        for p in &f.params {
            if let Some(c) = ty_has_secret_container(&p.ty) {
                errs.push(make_diag(
                    crate::catalog::DIAG_SN_MEM_04,
                    &module.file,
                    f.span,
                    &f.name,
                    format!("Storing Secret<T> inside {c}<T> is forbidden (SN-MEM-04)."),
                    FixKind::PqcUnsafe,
                ));
            }
        }
        if let Some(c) = ty_has_secret_container(&f.ret_ty) {
            errs.push(make_diag(
                crate::catalog::DIAG_SN_MEM_04,
                &module.file,
                f.span,
                &f.name,
                format!("Storing Secret<T> inside {c}<T> is forbidden (SN-MEM-04)."),
                FixKind::PqcUnsafe,
            ));
        }
        for c in &f.contracts {
            check_mem04_expr(&c.expr, &module.file, &f.name, errs);
            if let Some(ref fb) = c.fallback {
                check_mem04_expr(fb, &module.file, &f.name, errs);
            }
        }
        check_mem04_stmts(&f.body, &module.file, &f.name, errs);
    }
}

fn borrow_root_ident(expr: &Expr) -> Option<&str> {
    match expr {
        Expr::Ident(n, _) => Some(n.as_str()),
        Expr::Field { target, .. } | Expr::Index { target, .. } => borrow_root_ident(target),
        _ => None,
    }
}

/// Lowers AST to typed SSA IR and checks `SN-IR-01`..`SN-IR-05` and `SN-MEM-01`..`SN-MEM-04`.
pub fn lower_and_check(module: &Module, raw_source: &str) -> Result<ModuleIr, Vec<Diagnostic>> {
    lower_and_check_with_config(module, raw_source, &crate::CompileConfig::default())
}

/// Lowers AST to typed SSA IR under an explicit [`TargetProfile`].
pub fn lower_and_check_with_profile(
    module: &Module,
    raw_source: &str,
    profile: TargetProfile,
) -> Result<ModuleIr, Vec<Diagnostic>> {
    let config = crate::CompileConfig {
        target_profile: profile,
        ..crate::CompileConfig::default()
    };
    lower_and_check_with_config(module, raw_source, &config)
}

/// Lowers AST to typed SSA IR under an explicit [`crate::CompileConfig`].
pub fn lower_and_check_with_config(
    module: &Module,
    raw_source: &str,
    config: &crate::CompileConfig,
) -> Result<ModuleIr, Vec<Diagnostic>> {
    lower_and_check_cow(std::borrow::Cow::Borrowed(module), raw_source, config)
}

/// Lowers a borrowed or owned AST to typed SSA IR, moving function bodies when owned.
pub(crate) fn lower_and_check_cow(
    input: std::borrow::Cow<'_, Module>,
    raw_source: &str,
    config: &crate::CompileConfig,
) -> Result<ModuleIr, Vec<Diagnostic>> {
    let profile = config.target_profile;
    let mut pre_errs = Vec::new();
    check_mem04_module(input.as_ref(), &mut pre_errs);
    if !pre_errs.is_empty() {
        return Err(pre_errs);
    }
    let imports: BTreeSet<String> = input
        .uses
        .iter()
        .filter_map(|u| u.alias.clone().or_else(|| u.path.last().cloned()))
        .collect();
    let resolved: std::borrow::Cow<'_, Module> = if variant_paths::needs_resolve(input.as_ref()) {
        let mut m = input.into_owned();
        variant_paths::resolve(&mut m);
        std::borrow::Cow::Owned(m)
    } else {
        input
    };
    let mut mono_module: std::borrow::Cow<'_, Module> =
        if crate::mono::needs_monomorphization(resolved.as_ref()) {
            std::borrow::Cow::Owned(crate::mono::monomorphize_module(resolved.as_ref())?)
        } else {
            resolved
        };
    let has_untrusted = module_mentions_untrusted(mono_module.as_ref());
    let module = mono_module.as_ref();
    let mut errs = Vec::new();
    let mut warnings = Vec::new();
    let known_types = collect_known_types(module);
    let mut extern_effects = BTreeMap::new();
    let mut externs = Vec::new();
    for ex in &module.externs {
        let eff = EffectSet::from_slice(&ex.effects);
        if profile.is_mcu() && eff.contains(Effect::Alloc) {
            errs.push(make_diag(
                crate::catalog::DIAG_SN_MEM_03,
                &module.file,
                ex.span,
                &ex.name,
                format!(
                    "RP2350 McuStaticVault profile forbids Alloc effect on extern fn '{}' (SN-MEM-03, G5).",
                    ex.name
                ),
                FixKind::CapabilityChange,
            ));
        }
        if ex.ret_ty.contains_ref() {
            errs.push(make_diag(
                crate::catalog::DIAG_SN_MEM_01,
                &module.file,
                ex.span,
                &ex.name,
                format!(
                    "Extern function '{}' cannot return second-class borrow (SN-MEM-01).",
                    ex.name
                ),
                FixKind::Mechanical,
            ));
        }
        if !ex.attrs.is_allow_secret
            && (ex.params.iter().any(|p| p.ty.contains_secret()) || ex.ret_ty.contains_secret())
        {
            errs.push(make_diag(
                crate::catalog::DIAG_SN_INV_01,
                &module.file,
                ex.span,
                &ex.name,
                format!(
                    "Extern function '{}' exposes Secret<T> without '@allow_secret' (SN-INV-01). Hint: write '@allow_secret' on the line immediately before 'extern fn'; return 'Bool' from verify wrappers such as 'pqc_verify', or a non-secret 'U64' from KEM wrappers such as 'kem_encap'.",
                    ex.name
                ),
                FixKind::PqcUnsafe,
            ));
        }
        for p in &ex.params {
            check_ty_known(
                &p.ty,
                &known_types,
                &module.file,
                ex.span,
                &ex.name,
                &mut errs,
            );
            if profile.is_mcu() && ty_mentions_host_only_suite(&p.ty) {
                errs.push(make_diag(
                    crate::catalog::DIAG_PQC_PROFILE,
                    &module.file,
                    ex.span,
                    &ex.name,
                    "Aes256GcmSivHostOnly is forbidden on RP2350 McuRp2350 profile (G17.4)."
                        .to_owned(),
                    FixKind::PqcUnsafe,
                ));
            }
        }
        check_ty_known(
            &ex.ret_ty,
            &known_types,
            &module.file,
            ex.span,
            &ex.name,
            &mut errs,
        );
        if profile.is_mcu() && ty_mentions_host_only_suite(&ex.ret_ty) {
            errs.push(make_diag(
                crate::catalog::DIAG_PQC_PROFILE,
                &module.file,
                ex.span,
                &ex.name,
                "Aes256GcmSivHostOnly is forbidden on RP2350 McuRp2350 profile (G17.4).".to_owned(),
                FixKind::PqcUnsafe,
            ));
        }
        if ex.attrs.is_no_trap && !ex.attrs.is_trusted_extern {
            errs.push(make_diag(
                crate::catalog::DIAG_SN_NO_TRAP_EXTERN_TRUST,
                &module.file,
                ex.span,
                &ex.name,
                format!(
                    "Extern function '{}' marked '@no_trap' must also declare '@trusted_extern'. Hint: add '@trusted_extern' before '@no_trap' or remove '@no_trap'.",
                    ex.name
                ),
                FixKind::CapabilityChange,
            ));
        }
        extern_effects.insert(ex.name.clone(), eff);
        externs.push(ExternIr {
            name: ex.name.clone(),
            params: ex
                .params
                .iter()
                .map(|p| (p.name.clone(), IrTy::from_surface(&p.ty)))
                .collect(),
            ret_ty: IrTy::from_surface(&ex.ret_ty),
            effects: eff,
            attrs: ex.attrs,
        });
    }

    let mut type_layouts: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    let mut enums = Vec::new();
    // Payload-free enums keep 8-byte scalar layout for ABI backward compatibility.
    for en in &module.enums {
        if en.variants.iter().all(|v| v.payload.is_none()) {
            type_layouts.insert(en.name.clone(), (8, 8));
            enums.push(EnumIr {
                is_pub: en.is_pub,
                name: en.name.clone(),
                variants: en
                    .variants
                    .iter()
                    .map(|v| EnumVariantIr {
                        name: v.name.clone(),
                        payload: None,
                    })
                    .collect(),
                has_payloads: false,
                size: 8,
                align: 8,
                data_offset: 0,
            });
        }
    }

    let consts: Vec<ConstIr> = module
        .consts
        .iter()
        .map(|c| {
            check_ty_known(
                &c.ty,
                &known_types,
                &module.file,
                c.span,
                &c.name,
                &mut errs,
            );
            if c.ty.contains_secret() {
                errs.push(make_diag(
                    crate::catalog::DIAG_SN_INV_01,
                    &module.file,
                    c.span,
                    &c.name,
                    format!(
                        "Const '{}' cannot store Secret<T> plaintext (SN-INV-01).",
                        c.name
                    ),
                    FixKind::PqcUnsafe,
                ));
            }
            if c.ty.contains_ref() {
                errs.push(make_diag(
                    crate::catalog::DIAG_SN_MEM_01,
                    &module.file,
                    c.span,
                    &c.name,
                    format!(
                        "Const '{}' cannot store second-class borrow (SN-MEM-01).",
                        c.name
                    ),
                    FixKind::Mechanical,
                ));
            }
            if profile.is_mcu()
                && (ty_mentions_host_only_suite(&c.ty) || expr_mentions_host_only_suite(&c.value))
            {
                errs.push(make_diag(
                    crate::catalog::DIAG_PQC_PROFILE,
                    &module.file,
                    c.span,
                    &c.name,
                    "Aes256GcmSivHostOnly is forbidden on RP2350 McuRp2350 profile (G17.4)."
                        .to_owned(),
                    FixKind::PqcUnsafe,
                ));
            }
            ConstIr {
                is_pub: c.is_pub,
                name: c.name.clone(),
                ty: IrTy::from_surface(&c.ty),
                value: c.value.clone(),
            }
        })
        .collect();

    fn collect_value_type_deps(ty: &IrTy, out: &mut Vec<String>) {
        match ty {
            IrTy::Named(n) => out.push(n.clone()),
            IrTy::Array(inner, _) | IrTy::Option(inner) => collect_value_type_deps(inner, out),
            IrTy::Result(ok, err) => {
                collect_value_type_deps(ok, out);
                collect_value_type_deps(err, out);
            }
            IrTy::Handle(_) | IrTy::Ref { .. } => {}
            _ => {}
        }
    }

    #[derive(Clone, Copy)]
    enum CompositeDecl {
        Struct(usize),
        TaggedEnum(usize),
    }

    // Pass 1: validate and convert struct fields and tagged-enum payloads in declaration order.
    let mut struct_fields_ir: Vec<Vec<(String, IrTy)>> = Vec::with_capacity(module.structs.len());
    for s in &module.structs {
        let mut fields_ir = Vec::with_capacity(s.fields.len());
        for f in &s.fields {
            check_ty_known(
                &f.ty,
                &known_types,
                &module.file,
                s.span,
                &s.name,
                &mut errs,
            );
            if profile.is_mcu() && ty_mentions_host_only_suite(&f.ty) {
                errs.push(make_diag(
                    crate::catalog::DIAG_PQC_PROFILE,
                    &module.file,
                    s.span,
                    &s.name,
                    "Aes256GcmSivHostOnly is forbidden on RP2350 McuRp2350 profile (G17.4)."
                        .to_owned(),
                    FixKind::PqcUnsafe,
                ));
            }
            if f.ty.contains_secret() {
                errs.push(make_diag(
                    crate::catalog::DIAG_SN_INV_01,
                    &module.file,
                    s.span,
                    &s.name,
                    format!(
                        "Struct '{}' field '{}' stores Secret<T> plaintext directly.",
                        s.name, f.name
                    ),
                    FixKind::PqcUnsafe,
                ));
            }
            if f.ty.contains_ref() {
                errs.push(make_diag(
                    crate::catalog::DIAG_SN_MEM_01,
                    &module.file,
                    s.span,
                    &s.name,
                    format!(
                        "Struct '{}' field '{}' cannot store second-class borrow (SN-MEM-01).",
                        s.name, f.name
                    ),
                    FixKind::Mechanical,
                ));
            }
            fields_ir.push((f.name.clone(), IrTy::from_surface(&f.ty)));
        }
        struct_fields_ir.push(fields_ir);
    }

    let mut tagged_enum_variants_ir: Vec<Option<Vec<EnumVariantIr>>> =
        Vec::with_capacity(module.enums.len());
    for en in &module.enums {
        if en.variants.iter().all(|v| v.payload.is_none()) {
            tagged_enum_variants_ir.push(None);
            continue;
        }
        let mut variants = Vec::with_capacity(en.variants.len());
        for v in &en.variants {
            let payload_ir = v.payload.as_ref().map(|pty| {
                check_ty_known(
                    pty,
                    &known_types,
                    &module.file,
                    en.span,
                    &en.name,
                    &mut errs,
                );
                if profile.is_mcu() && ty_mentions_host_only_suite(pty) {
                    errs.push(make_diag(
                        crate::catalog::DIAG_PQC_PROFILE,
                        &module.file,
                        en.span,
                        &en.name,
                        "Aes256GcmSivHostOnly is forbidden on RP2350 McuRp2350 profile (G17.4)."
                            .to_owned(),
                        FixKind::PqcUnsafe,
                    ));
                }
                if pty.contains_secret() {
                    errs.push(make_diag(
                        crate::catalog::DIAG_SN_INV_01,
                        &module.file,
                        en.span,
                        &en.name,
                        format!(
                            "Enum '{}' variant '{}' stores Secret<T> plaintext directly.",
                            en.name, v.name
                        ),
                        FixKind::PqcUnsafe,
                    ));
                }
                if pty.contains_ref() {
                    errs.push(make_diag(
                        crate::catalog::DIAG_SN_MEM_01,
                        &module.file,
                        en.span,
                        &en.name,
                        format!(
                            "Enum '{}' variant '{}' cannot store second-class borrow (SN-MEM-01).",
                            en.name, v.name
                        ),
                        FixKind::Mechanical,
                    ));
                }
                IrTy::from_surface(pty)
            });
            variants.push(EnumVariantIr {
                name: v.name.clone(),
                payload: payload_ir,
            });
        }
        tagged_enum_variants_ir.push(Some(variants));
    }

    // Pass 2: deterministic DFS post-order topological sort across structs and tagged enums.
    let mut decl_by_name: BTreeMap<&str, CompositeDecl> = BTreeMap::new();
    for (idx, s) in module.structs.iter().enumerate() {
        decl_by_name
            .entry(s.name.as_str())
            .or_insert(CompositeDecl::Struct(idx));
    }
    for (idx, en) in module.enums.iter().enumerate() {
        if tagged_enum_variants_ir[idx].is_some() {
            decl_by_name
                .entry(en.name.as_str())
                .or_insert(CompositeDecl::TaggedEnum(idx));
        }
    }

    fn topo_visit<'a>(
        name: &'a str,
        decl_by_name: &BTreeMap<&'a str, CompositeDecl>,
        struct_fields_ir: &[Vec<(String, IrTy)>],
        tagged_enum_variants_ir: &[Option<Vec<EnumVariantIr>>],
        visited: &mut BTreeSet<&'a str>,
        visiting: &mut BTreeSet<&'a str>,
        order: &mut Vec<CompositeDecl>,
    ) {
        let Some(&decl) = decl_by_name.get(name) else {
            return;
        };
        if visited.contains(name) || !visiting.insert(name) {
            return;
        }
        let mut deps = Vec::new();
        match decl {
            CompositeDecl::Struct(idx) => {
                for (_, ir_ty) in &struct_fields_ir[idx] {
                    collect_value_type_deps(ir_ty, &mut deps);
                }
            }
            CompositeDecl::TaggedEnum(idx) => {
                if let Some(variants) = &tagged_enum_variants_ir[idx] {
                    for v in variants {
                        if let Some(ir_ty) = &v.payload {
                            collect_value_type_deps(ir_ty, &mut deps);
                        }
                    }
                }
            }
        }
        for dep in deps {
            if let Some((&key, _)) = decl_by_name.get_key_value(dep.as_str()) {
                topo_visit(
                    key,
                    decl_by_name,
                    struct_fields_ir,
                    tagged_enum_variants_ir,
                    visited,
                    visiting,
                    order,
                );
            }
        }
        visiting.remove(name);
        visited.insert(name);
        order.push(decl);
    }

    let mut visited: BTreeSet<&str> = BTreeSet::new();
    let mut visiting: BTreeSet<&str> = BTreeSet::new();
    let mut topo_order: Vec<CompositeDecl> = Vec::new();
    for s in &module.structs {
        topo_visit(
            s.name.as_str(),
            &decl_by_name,
            &struct_fields_ir,
            &tagged_enum_variants_ir,
            &mut visited,
            &mut visiting,
            &mut topo_order,
        );
    }
    for (idx, en) in module.enums.iter().enumerate() {
        if tagged_enum_variants_ir[idx].is_some() {
            topo_visit(
                en.name.as_str(),
                &decl_by_name,
                &struct_fields_ir,
                &tagged_enum_variants_ir,
                &mut visited,
                &mut visiting,
                &mut topo_order,
            );
        }
    }

    // Pass 3: compute layouts in dependency order, then collect in original declaration order.
    let mut struct_slots: Vec<Option<StructIr>> = vec![None; module.structs.len()];
    let mut tagged_enum_slots: Vec<Option<EnumIr>> = vec![None; module.enums.len()];
    for decl in topo_order {
        match decl {
            CompositeDecl::Struct(idx) => {
                let s = &module.structs[idx];
                let mut offset = 0usize;
                let mut max_align = 1usize;
                let mut fields = Vec::with_capacity(struct_fields_ir[idx].len());
                for (fname, ir_ty) in &struct_fields_ir[idx] {
                    let (size, align) = ir_ty.layout_of(&type_layouts);
                    max_align = max_align.max(align);
                    offset = align_up(offset, align);
                    fields.push(StructFieldIr {
                        name: fname.clone(),
                        ty: ir_ty.clone(),
                        offset,
                    });
                    offset += size;
                }
                offset = align_up(offset, max_align);
                let final_size = offset.max(1);
                type_layouts.insert(s.name.clone(), (final_size, max_align));
                struct_slots[idx] = Some(StructIr {
                    is_pub: s.is_pub,
                    name: s.name.clone(),
                    fields,
                    size: final_size,
                    align: max_align,
                });
            }
            CompositeDecl::TaggedEnum(idx) => {
                let en = &module.enums[idx];
                let Some(variants) = tagged_enum_variants_ir[idx].take() else {
                    continue;
                };
                let mut u_size = 0usize;
                let mut u_align = 1usize;
                for v in &variants {
                    if let Some(ir_ty) = &v.payload
                        && !matches!(ir_ty, IrTy::Unit)
                    {
                        let (sz, al) = ir_ty.layout_of(&type_layouts);
                        u_size = u_size.max(sz);
                        u_align = u_align.max(al);
                    }
                }
                let struct_align = u_align.max(4);
                let data_offset = align_up(4, u_align);
                let size = if u_size == 0 {
                    4
                } else {
                    align_up(data_offset.saturating_add(u_size), struct_align)
                };
                type_layouts.insert(en.name.clone(), (size, struct_align));
                tagged_enum_slots[idx] = Some(EnumIr {
                    is_pub: en.is_pub,
                    name: en.name.clone(),
                    variants,
                    has_payloads: true,
                    size,
                    align: struct_align,
                    data_offset,
                });
            }
        }
    }

    let mut structs = Vec::with_capacity(module.structs.len());
    for (idx, s) in module.structs.iter().enumerate() {
        let Some(st_ir) = struct_slots[idx].take() else {
            continue;
        };
        if profile.is_mcu() && is_monomorphized_inline_container_name(&s.name) {
            let payload_bytes = st_ir
                .fields
                .iter()
                .find(|f| f.name == "data" && matches!(f.ty, IrTy::Array(_, _)))
                .map(|f| f.ty.layout_of(&type_layouts).0)
                .unwrap_or(st_ir.size);
            if payload_bytes > MCU_INLINE_MAX_BYTES {
                errs.push(make_diag(
                    crate::catalog::DIAG_MCU_INLINE_CAP,
                    &module.file,
                    s.span,
                    &s.name,
                    format!(
                        "Inline container '{}' payload is {payload_bytes} B > RP2350 max {MCU_INLINE_MAX_BYTES} B.",
                        s.name
                    ),
                    FixKind::SplitRequired,
                ));
            } else if payload_bytes > MCU_INLINE_WARN_BYTES {
                warnings.push(make_diag(
                    crate::catalog::DIAG_MCU_INLINE_WARN,
                    &module.file,
                    s.span,
                    &s.name,
                    format!(
                        "Inline container '{}' payload is {payload_bytes} B (> {MCU_INLINE_WARN_BYTES} B RP2350 advisory threshold).",
                        s.name
                    ),
                    FixKind::SplitRequired,
                ));
            }
        }
        structs.push(st_ir);
    }

    for en_ir in tagged_enum_slots.into_iter().flatten() {
        enums.push(en_ir);
    }

    let mut declared_map = BTreeMap::new();
    let mut fn_rets = BTreeMap::new();
    for f in &module.functions {
        // `Backend Tier 1` names a function `sn_<name>`, and the host supplies
        // `sn_platform_trap` for `--trap-sink=platform`.
        if f.name == "platform_trap" {
            errs.push(make_diag(
                crate::catalog::DIAG_IR_RESERVED_NAME,
                &module.file,
                f.span,
                &f.name,
                "Function name 'platform_trap' is reserved: its C symbol 'sn_platform_trap' is the trap hook that the host supplies. Rename the function."
                    .to_owned(),
                FixKind::Mechanical,
            ));
        }
        if f.is_pub && f.effects.is_none() {
            errs.push(make_diag(
                crate::catalog::DIAG_SN_IR_01,
                &module.file,
                f.span,
                &f.name,
                format!(
                    "Public function '{}' must declare an explicit effect row '! {{...}}'.",
                    f.name
                ),
                FixKind::SignatureWidening,
            ));
        }
        let eff = f
            .effects
            .as_deref()
            .map(EffectSet::from_slice)
            .unwrap_or_default();
        declared_map.insert(f.name.clone(), eff);
        fn_rets.insert(f.name.clone(), IrTy::from_surface(&f.ret_ty));
    }

    let mut consts_ty = BTreeMap::new();
    for c in &consts {
        consts_ty.insert(c.name.clone(), c.ty.clone());
    }
    let mut struct_fields: BTreeMap<String, BTreeMap<String, IrTy>> = BTreeMap::new();
    for s in &structs {
        let mut fmap = BTreeMap::new();
        for f in &s.fields {
            fmap.insert(f.name.clone(), f.ty.clone());
        }
        struct_fields.insert(s.name.clone(), fmap);
    }
    let mut tagged_variants: BTreeMap<String, String> = BTreeMap::new();
    let mut tagged_variant_payloads: BTreeMap<String, IrTy> = BTreeMap::new();
    for en in &enums {
        if en.has_payloads {
            for v in &en.variants {
                tagged_variants
                    .entry(v.name.clone())
                    .or_insert_with(|| en.name.clone());
                if let Some(pty) = &v.payload {
                    tagged_variant_payloads
                        .entry(v.name.clone())
                        .or_insert_with(|| pty.clone());
                }
            }
        }
    }
    let mut extern_rets = BTreeMap::new();
    let mut extern_by_name: BTreeMap<String, &ExternIr> = BTreeMap::new();
    let mut fn_sigs: BTreeMap<String, (Vec<(IrTy, bool)>, IrTy)> = BTreeMap::new();
    for ex in &externs {
        extern_rets.insert(ex.name.clone(), ex.ret_ty.clone());
        extern_by_name.insert(ex.name.clone(), ex);
        fn_sigs.insert(
            ex.name.clone(),
            (
                ex.params
                    .iter()
                    .map(|(_, t)| (t.clone(), matches!(t, IrTy::SecretHandle)))
                    .collect(),
                ex.ret_ty.clone(),
            ),
        );
    }
    for f in &module.functions {
        fn_sigs.insert(
            f.name.clone(),
            (
                f.params
                    .iter()
                    .map(|p| (IrTy::from_surface(&p.ty), p.ty.contains_secret()))
                    .collect(),
                IrTy::from_surface(&f.ret_ty),
            ),
        );
    }
    let mut enum_variants: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for en in &enums {
        enum_variants.insert(
            en.name.clone(),
            en.variants.iter().map(|v| v.name.clone()).collect(),
        );
    }
    let allow_secret_externs: BTreeSet<String> = module
        .externs
        .iter()
        .filter(|ex| ex.attrs.is_allow_secret && !ex.ret_ty.contains_secret())
        .map(|ex| ex.name.clone())
        .collect();
    let extern_ret_is_secret: BTreeSet<String> = module
        .externs
        .iter()
        .filter(|ex| ex.ret_ty.contains_secret())
        .map(|ex| ex.name.clone())
        .collect();
    let fn_ret_is_secret: BTreeMap<String, bool> = module
        .functions
        .iter()
        .map(|f| (f.name.clone(), f.ret_ty.contains_secret()))
        .collect();
    let ty_ctx = IrTypeCtx {
        consts_ty,
        struct_fields,
        tagged_variants,
        tagged_variant_payloads,
        enum_variants,
        extern_rets,
        extern_ret_is_secret,
        allow_secret_externs,
        fn_rets,
        fn_ret_is_secret,
        fn_sigs,
        known_types: known_types.clone(),
        profile,
    };

    // Check const initializer expressions for secret taint (SN-INV-01).
    for c in &consts {
        names::NameCheck {
            ty_ctx: &ty_ctx,
            imports: &imports,
            file: &module.file,
            fn_name: &c.name,
            scopes: Vec::new(),
            errs: &mut errs,
        }
        .check_const(&c.value);
        float_check::FloatCheck {
            ty_ctx: &ty_ctx,
            arm_tys: &mut BTreeMap::new(),
            arm_vals: BTreeMap::new(),
            file: &module.file,
            fn_name: &c.name,
            ret_ty: &c.ty,
            scopes: Vec::new(),
            bindings: Vec::new(),
            errs: &mut errs,
        }
        .check_const(&c.value);
        let empty_secrets = BTreeSet::new();
        let empty_scopes: Vec<BTreeMap<String, IrTy>> = Vec::new();
        if expr_contains_secret(&c.value, &empty_secrets, &empty_scopes, &ty_ctx) {
            errs.push(make_diag(
                crate::catalog::DIAG_SN_INV_01,
                &module.file,
                Span::single(1, 1),
                &c.name,
                format!(
                    "Const '{}' initializer cannot depend on Secret<T> (SN-INV-01).",
                    c.name
                ),
                FixKind::PqcUnsafe,
            ));
        }
    }

    let empty_sha256 = sha256_hex(b"");
    let mut contract_digests = CanonicalDigest::default();
    let empty_contract_hash =
        contract_digests.digest(|out| canonical_contracts_into(ItemAttrs::default(), &[], out));
    let mut body_digests = CanonicalDigest::default();
    let zero_eff_sha256 = sha256_hex(&0u32.to_le_bytes());

    let mut owned_fns: Option<Vec<crate::frontend::FnDecl>> = if !has_untrusted {
        match &mut mono_module {
            std::borrow::Cow::Owned(m) => Some(std::mem::take(&mut m.functions)),
            std::borrow::Cow::Borrowed(_) => None,
        }
    } else {
        None
    };
    let module = mono_module.as_ref();
    let fn_count = owned_fns.as_ref().map_or(module.functions.len(), Vec::len);
    let mut functions = Vec::with_capacity(fn_count);
    let mut fn_let_candidates: Vec<Vec<(String, Span, IrTy)>> = Vec::with_capacity(fn_count);
    let mut dep_edges = Vec::new();
    let mut secrets: BTreeSet<String> = BTreeSet::new();
    let mut ref_params: BTreeMap<String, bool> = BTreeMap::new();
    let mut locals_scope: Vec<BTreeMap<String, IrTy>> = vec![BTreeMap::new()];
    let mut result_scope = BTreeMap::new();
    let mut lock_scopes: Vec<BTreeSet<String>> = vec![BTreeSet::new()];
    let mut param_name_set: BTreeSet<String> = BTreeSet::new();
    let mut ensures_params: BTreeSet<String> = BTreeSet::new();
    let mut fc_scopes: Vec<BTreeMap<String, IrTy>> = vec![BTreeMap::new()];
    let mut fc_bindings: Vec<BTreeMap<String, int_narrow::Binding>> = vec![BTreeMap::new()];
    let mut fc_arm_vals: BTreeMap<SpanKey, int_narrow::ArmValue> = BTreeMap::new();
    let mut nc_scopes: Vec<BTreeSet<&str>> = vec![BTreeSet::new()];
    let mut sig_buf = String::new();
    let owns_fns = owned_fns.is_some();
    let mut owned_iter = owned_fns.iter_mut().flatten();
    for idx in 0..fn_count {
        let (f, contracts) = if let Some(f) = owned_iter.next() {
            let contracts = Cow::Owned(std::mem::take(&mut f.contracts));
            (&*f, contracts)
        } else {
            let f = &module.functions[idx];
            (f, Cow::Borrowed(f.contracts.as_slice()))
        };
        secrets.clear();
        ref_params.clear();
        let mut params = Vec::with_capacity(f.params.len());
        locals_scope.truncate(1);
        if locals_scope.is_empty() {
            locals_scope.push(BTreeMap::new());
        } else {
            locals_scope[0].clear();
        }
        lock_scopes.truncate(1);
        if lock_scopes.is_empty() {
            lock_scopes.push(BTreeSet::new());
        } else {
            lock_scopes[0].clear();
        }
        if f.ret_ty.contains_ref() {
            errs.push(make_diag(
                crate::catalog::DIAG_SN_MEM_01,
                &module.file,
                f.span,
                &f.name,
                format!(
                    "Function '{}' cannot return second-class borrow (SN-MEM-01).",
                    f.name
                ),
                FixKind::Mechanical,
            ));
        }
        check_ty_known(
            &f.ret_ty,
            &known_types,
            &module.file,
            f.span,
            &f.name,
            &mut errs,
        );
        if profile.is_mcu() && ty_mentions_host_only_suite(&f.ret_ty) {
            errs.push(make_diag(
                crate::catalog::DIAG_PQC_PROFILE,
                &module.file,
                f.span,
                &f.name,
                "Aes256GcmSivHostOnly is forbidden on RP2350 McuRp2350 profile (G17.4).".to_owned(),
                FixKind::PqcUnsafe,
            ));
        }
        for p in &f.params {
            check_ty_known(
                &p.ty,
                &known_types,
                &module.file,
                f.span,
                &f.name,
                &mut errs,
            );
            if profile.is_mcu() && ty_mentions_host_only_suite(&p.ty) {
                errs.push(make_diag(
                    crate::catalog::DIAG_PQC_PROFILE,
                    &module.file,
                    f.span,
                    &f.name,
                    "Aes256GcmSivHostOnly is forbidden on RP2350 McuRp2350 profile (G17.4)."
                        .to_owned(),
                    FixKind::PqcUnsafe,
                ));
            }
            let is_sec = p.ty.contains_secret();
            let ir_ty = IrTy::from_surface(&p.ty);
            if let Ty::Ref { is_mut, .. } = p.ty {
                ref_params.insert(p.name.clone(), is_mut);
            } else if p.ty.contains_ref() {
                errs.push(make_diag(
                    crate::catalog::DIAG_SN_MEM_01,
                    &module.file,
                    f.span,
                    &f.name,
                    format!(
                        "Parameter '{}' cannot wrap second-class borrow inside a container (SN-MEM-01).",
                        p.name
                    ),
                    FixKind::Mechanical,
                ));
            }
            if matches!(ir_ty, IrTy::LockGuard)
                && let Some(ls) = lock_scopes.last_mut()
            {
                ls.insert(p.name.clone());
            }
            if is_sec {
                secrets.insert(p.name.clone());
            } else if let Some(scope) = locals_scope.last_mut() {
                scope.insert(p.name.clone(), ir_ty.clone());
            }
            params.push((p.name.clone(), ir_ty, is_sec));
        }
        let mut callees = Vec::new();
        let mut inferred = f
            .effects
            .as_deref()
            .map(EffectSet::from_slice)
            .unwrap_or_default();
        let mut instrs = Vec::new();
        let mut next_val = 0u32;
        let mut let_candidates: Vec<(String, Span, IrTy)> = Vec::new();
        let fn_ret_ir = IrTy::from_surface(&f.ret_ty);
        let fn_ret_is_secret = f.ret_ty.contains_secret();

        // Check contracts (Phase 0: pure, non-secret, Bool predicates; `result` reserved for ensures).
        if f.attrs.is_crypto_leaf && !contracts.is_empty() {
            errs.push(make_diag(
                crate::catalog::DIAG_SN_INV_01,
                &module.file,
                contracts[0].span,
                &f.name,
                format!(
                    "Contracts are forbidden on @crypto_leaf function '{}' (SN-INV-01).",
                    f.name
                ),
                FixKind::PqcUnsafe,
            ));
        }
        let has_ensures = contracts.iter().any(|c| c.is_ensures);
        if has_ensures && f.params.iter().any(|p| p.name == "result") {
            errs.push(make_diag(
                crate::catalog::DIAG_CONTRACT_SHADOW_RESULT,
                &module.file,
                f.span,
                &f.name,
                format!(
                    "Function '{}' parameter 'result' shadows the reserved ensures return binding.",
                    f.name
                ),
                FixKind::Mechanical,
            ));
        }
        if has_ensures && ty_ctx.consts_ty.contains_key("result") {
            errs.push(make_diag(
                crate::catalog::DIAG_CONTRACT_SHADOW_RESULT,
                &module.file,
                f.span,
                &f.name,
                "Module const 'result' collides with the reserved ensures return binding."
                    .to_owned(),
                FixKind::Mechanical,
            ));
        }
        param_name_set.clear();
        if has_ensures {
            for p in &f.params {
                param_name_set.insert(p.name.clone());
            }
        }
        ensures_params.clear();
        for c in contracts.iter() {
            if f.attrs.is_no_trap && !c.is_ensures && c.fallback.is_none() {
                errs.push(make_diag(
                    crate::catalog::DIAG_SN_NO_TRAP_REQUIRES_ELSE,
                    &module.file,
                    c.span,
                    &f.name,
                    format!(
                        "Function '{}' marked '@no_trap' requires an 'else <err>' fallback on every 'requires' clause.",
                        f.name
                    ),
                    FixKind::Mechanical,
                ));
            }
            let pushed_c_scope = if c.is_ensures && !matches!(fn_ret_ir, IrTy::Unit) {
                if let Some(ty) = result_scope.get_mut("result") {
                    *ty = fn_ret_ir.clone();
                } else {
                    result_scope.insert("result".to_owned(), fn_ret_ir.clone());
                }
                locals_scope.push(std::mem::take(&mut result_scope));
                true
            } else {
                false
            };
            let prev_errs_len = errs.len();
            validate_contract_ir_expr(
                &c.expr,
                c.is_ensures,
                &module.file,
                &f.name,
                &fn_ret_ir,
                f.ret_ty.contains_secret(),
                &locals_scope,
                &ty_ctx,
                &mut errs,
            );
            let mut has_secret_ref =
                expr_references_secret(&c.expr, &secrets, &locals_scope, &ty_ctx);
            if !has_secret_ref {
                has_secret_ref = contract_expr_mentions_secret_param(
                    &c.expr,
                    &f.params,
                    f.ret_ty.contains_secret(),
                    c.is_ensures,
                );
            }
            if has_secret_ref {
                errs.push(make_diag(
                    crate::catalog::DIAG_SN_INV_01,
                    &module.file,
                    c.span,
                    &f.name,
                    "Contract predicate cannot inspect Secret<T> (SN-INV-01).".to_owned(),
                    FixKind::PqcUnsafe,
                ));
            }
            if c.is_ensures {
                collect_expr_idents(&c.expr, &param_name_set, &mut ensures_params);
            }
            let c_ty = infer_ir_expr_ty(&c.expr, &locals_scope, &ty_ctx);
            if errs.len() == prev_errs_len && !matches!(c_ty, IrTy::Bool) {
                errs.push(make_diag(
                    crate::catalog::DIAG_CONTRACT_NOT_BOOL,
                    &module.file,
                    c.span,
                    &f.name,
                    format!(
                        "Contract predicate must evaluate to Bool, found {}. Hint: use a boolean comparison like 'x > 0' or 'len <= 256' (calls are not allowed in contracts).",
                        format_ir_ty_surface(&c_ty)
                    ),
                    FixKind::Mechanical,
                ));
            }
            if let Some(ref fb) = c.fallback {
                let fb_prev_errs = errs.len();
                if matches!(fn_ret_ir, IrTy::Unit) {
                    errs.push(make_diag(
                        crate::catalog::DIAG_SN_CONTRACT_UNIT_FALLBACK,
                        &module.file,
                        fb.span(),
                        &f.name,
                        format!(
                            "Unit-returning function '{}' cannot declare a 'requires ... else' fallback.",
                            f.name
                        ),
                        FixKind::Mechanical,
                    ));
                }
                validate_contract_fallback_ir_expr(
                    fb,
                    &module.file,
                    &f.name,
                    &locals_scope,
                    &ty_ctx,
                    &mut errs,
                );
                let mut fb_effects = EffectSet::default();
                let mut fb_callees = Vec::new();
                let mut fb_locks = vec![BTreeSet::new()];
                let mut fb_let_candidates = Vec::new();
                check_expr(
                    fb,
                    &module.file,
                    &f.name,
                    &fn_ret_ir,
                    fn_ret_is_secret,
                    &secrets,
                    &ref_params,
                    &mut fb_locks,
                    0,
                    &extern_effects,
                    &declared_map,
                    &ty_ctx,
                    &mut locals_scope,
                    &mut fb_let_candidates,
                    &mut fb_effects,
                    &mut fb_callees,
                    &mut errs,
                );
                if !fb_effects.is_empty() {
                    errs.push(make_diag(
                        crate::catalog::DIAG_CONTRACT_IMPURE,
                        &module.file,
                        fb.span(),
                        &f.name,
                        "Contract fallback expression must be pure (! {}) with zero effects or Yield."
                            .to_owned(),
                        FixKind::Mechanical,
                    ));
                }
                callees.extend(fb_callees);
                let fb_has_secret = expr_references_secret(fb, &secrets, &locals_scope, &ty_ctx)
                    || contract_fallback_mentions_secret_param(fb, &f.params);
                if fb_has_secret {
                    errs.push(make_diag(
                        crate::catalog::DIAG_SN_INV_01,
                        &module.file,
                        fb.span(),
                        &f.name,
                        "Contract fallback cannot inspect or return Secret<T> (SN-INV-01)."
                            .to_owned(),
                        FixKind::PqcUnsafe,
                    ));
                }
                let fb_returns_ref = matches!(fb, Expr::Borrow { .. })
                    || matches!(fb, Expr::Ident(id, _) if ref_params.contains_key(id))
                    || matches!(
                        infer_ir_expr_ty(fb, &locals_scope, &ty_ctx),
                        IrTy::Ref { .. }
                    );
                if fb_returns_ref {
                    errs.push(make_diag(
                        crate::catalog::DIAG_SN_MEM_01,
                        &module.file,
                        fb.span(),
                        &f.name,
                        "Contract fallback cannot return a second-class borrow (SN-MEM-01)."
                            .to_owned(),
                        FixKind::Mechanical,
                    ));
                }
                if !matches!(fn_ret_ir, IrTy::Unit)
                    && errs.len() == fb_prev_errs
                    && !fallback_expr_matches_ty(fb, &fn_ret_ir, &locals_scope, &ty_ctx)
                {
                    let ret_s = format_ir_ty_surface(&fn_ret_ir);
                    let hint = match &fn_ret_ir {
                        IrTy::Result(_, _) => {
                            " Hint: wrap the fallback in 'Ok(...)' or 'Err(...)'."
                        }
                        IrTy::Option(_) => " Hint: wrap the fallback in 'Some(...)' or 'None'.",
                        _ => "",
                    };
                    errs.push(make_diag(
                        crate::catalog::DIAG_SN_CONTRACT_FALLBACK_TYPE,
                        &module.file,
                        fb.span(),
                        &f.name,
                        format!(
                            "Contract fallback expression type does not match return type {ret_s}.{hint}"
                        ),
                        FixKind::Mechanical,
                    ));
                }
            }
            if pushed_c_scope {
                result_scope = locals_scope.pop().unwrap_or_default();
                result_scope.retain(|name, _| name == "result");
            }
        }
        let checked_contracts: Vec<_> = match contracts {
            Cow::Owned(contracts) => contracts.into_iter().map(contract_into_ir).collect(),
            Cow::Borrowed(contracts) => contracts.iter().cloned().map(contract_into_ir).collect(),
        };
        if !ensures_params.is_empty() {
            check_stmts_for_mutated_ensures_params(
                &f.body,
                &ensures_params,
                &module.file,
                &f.name,
                &mut errs,
            );
        }

        let body_len = f.body.len();
        for (st_idx, st) in f.body.iter().enumerate() {
            match st {
                Stmt::Let {
                    name,
                    ty,
                    value,
                    span,
                } => {
                    if let Some(t) = ty {
                        check_ty_known(t, &known_types, &module.file, *span, &f.name, &mut errs);
                        if profile.is_mcu() && ty_mentions_host_only_suite(t) {
                            errs.push(make_diag(
                                crate::catalog::DIAG_PQC_PROFILE,
                                &module.file,
                                *span,
                                &f.name,
                                "Aes256GcmSivHostOnly is forbidden on RP2350 McuRp2350 profile (G17.4)."
                                    .to_owned(),
                                FixKind::PqcUnsafe,
                            ));
                        }
                    }
                    let mut val_is_secret = ty.as_ref().is_some_and(Ty::contains_secret);
                    if expr_contains_secret(value, &secrets, &locals_scope, &ty_ctx) {
                        val_is_secret = true;
                    }
                    if ty.as_ref().is_some_and(Ty::contains_ref)
                        || matches!(value, Expr::Borrow { .. })
                        || matches!(value, Expr::Ident(id, _) if ref_params.contains_key(id))
                    {
                        errs.push(make_diag(
                            crate::catalog::DIAG_SN_MEM_01,
                            &module.file,
                            *span,
                            &f.name,
                            format!(
                                "Second-class borrow cannot be stored in local '{name}' (SN-MEM-01)."
                            ),
                            FixKind::Mechanical,
                        ));
                    }
                    check_expr(
                        value,
                        &module.file,
                        &f.name,
                        &fn_ret_ir,
                        fn_ret_is_secret,
                        &secrets,
                        &ref_params,
                        &mut lock_scopes,
                        0,
                        &extern_effects,
                        &declared_map,
                        &ty_ctx,
                        &mut locals_scope,
                        &mut let_candidates,
                        &mut inferred,
                        &mut callees,
                        &mut errs,
                    );
                    let binding_ty = ty
                        .as_ref()
                        .map(IrTy::from_surface)
                        .unwrap_or_else(|| infer_ir_expr_ty(value, &locals_scope, &ty_ctx));
                    let (slot_sz, _) = binding_ty.layout_of(&type_layouts);
                    if matches!(binding_ty, IrTy::LockGuard)
                        && let Some(ls) = lock_scopes.last_mut()
                    {
                        ls.insert(name.clone());
                    }
                    if val_is_secret {
                        secrets.insert(name.clone());
                    } else if !matches!(binding_ty, IrTy::Unit) {
                        let_candidates.push((name.clone(), *span, binding_ty.clone()));
                        if let Some(scope) = locals_scope.last_mut() {
                            scope.insert(name.clone(), binding_ty);
                        }
                    }
                    instrs.push(Instr::AllocArena {
                        dst: ValueId(next_val),
                        region: RegionId::FrameArena,
                        bytes: slot_sz,
                    });
                    next_val += 1;
                }
                Stmt::Assign {
                    name,
                    fields: _,
                    op: _,
                    value,
                    span,
                } => {
                    if ref_params.get(name) == Some(&false) {
                        errs.push(make_diag(
                            crate::catalog::DIAG_SN_MEM_01,
                            &module.file,
                            *span,
                            &f.name,
                            format!(
                                "Cannot mutate through immutable borrow '&T' parameter '{name}' (SN-MEM-01). Hint: change parameter '{name}' from '&T' to '&mut T' in the function signature."
                            ),
                            FixKind::Mechanical,
                        ));
                    }
                    check_expr(
                        value,
                        &module.file,
                        &f.name,
                        &fn_ret_ir,
                        fn_ret_is_secret,
                        &secrets,
                        &ref_params,
                        &mut lock_scopes,
                        0,
                        &extern_effects,
                        &declared_map,
                        &ty_ctx,
                        &mut locals_scope,
                        &mut let_candidates,
                        &mut inferred,
                        &mut callees,
                        &mut errs,
                    );
                    if secrets.contains(name)
                        || expr_contains_secret(value, &secrets, &locals_scope, &ty_ctx)
                    {
                        errs.push(make_diag(
                            crate::catalog::DIAG_SN_INV_01,
                            &module.file,
                            *span,
                            &f.name,
                            format!(
                                "Reassigning or aliasing Secret<T> variable '{name}' is forbidden (SN-INV-01)."
                            ),
                            FixKind::PqcUnsafe,
                        ));
                    }
                }
                Stmt::IndexAssign {
                    name,
                    fields: _,
                    index,
                    op: _,
                    value,
                    span,
                } => {
                    if ref_params.get(name) == Some(&false) {
                        errs.push(make_diag(
                            crate::catalog::DIAG_SN_MEM_01,
                            &module.file,
                            *span,
                            &f.name,
                            format!(
                                "Cannot mutate through immutable borrow '&T' parameter '{name}' (SN-MEM-01). Hint: change parameter '{name}' from '&T' to '&mut T' in the function signature."
                            ),
                            FixKind::Mechanical,
                        ));
                    }
                    check_expr(
                        index,
                        &module.file,
                        &f.name,
                        &fn_ret_ir,
                        fn_ret_is_secret,
                        &secrets,
                        &ref_params,
                        &mut lock_scopes,
                        0,
                        &extern_effects,
                        &declared_map,
                        &ty_ctx,
                        &mut locals_scope,
                        &mut let_candidates,
                        &mut inferred,
                        &mut callees,
                        &mut errs,
                    );
                    check_expr(
                        value,
                        &module.file,
                        &f.name,
                        &fn_ret_ir,
                        fn_ret_is_secret,
                        &secrets,
                        &ref_params,
                        &mut lock_scopes,
                        0,
                        &extern_effects,
                        &declared_map,
                        &ty_ctx,
                        &mut locals_scope,
                        &mut let_candidates,
                        &mut inferred,
                        &mut callees,
                        &mut errs,
                    );
                    if secrets.contains(name)
                        || expr_contains_secret(index, &secrets, &locals_scope, &ty_ctx)
                        || expr_contains_secret(value, &secrets, &locals_scope, &ty_ctx)
                    {
                        errs.push(make_diag(
                            crate::catalog::DIAG_SN_INV_01,
                            &module.file,
                            *span,
                            &f.name,
                            format!(
                                "Indexing or assigning Secret<T> variable '{name}' or using a Secret<T> index is forbidden (SN-INV-01)."
                            ),
                            FixKind::PqcUnsafe,
                        ));
                    }
                }
                Stmt::While { cond, body, span } => {
                    check_expr(
                        cond,
                        &module.file,
                        &f.name,
                        &fn_ret_ir,
                        fn_ret_is_secret,
                        &secrets,
                        &ref_params,
                        &mut lock_scopes,
                        0,
                        &extern_effects,
                        &declared_map,
                        &ty_ctx,
                        &mut locals_scope,
                        &mut let_candidates,
                        &mut inferred,
                        &mut callees,
                        &mut errs,
                    );
                    if expr_contains_secret(cond, &secrets, &locals_scope, &ty_ctx) {
                        errs.push(make_diag(
                            crate::catalog::DIAG_SN_INV_01,
                            &module.file,
                            *span,
                            &f.name,
                            "While condition cannot depend on Secret<T> (SN-INV-01).".to_owned(),
                            FixKind::PqcUnsafe,
                        ));
                    }
                    let mut nested_secrets = secrets.clone();
                    locals_scope.push(BTreeMap::new());
                    lock_scopes.push(BTreeSet::new());
                    check_nested_stmts(
                        body,
                        &module.file,
                        &f.name,
                        &fn_ret_ir,
                        fn_ret_is_secret,
                        &mut nested_secrets,
                        &ref_params,
                        &mut lock_scopes,
                        1,
                        &extern_effects,
                        &declared_map,
                        &ty_ctx,
                        &mut locals_scope,
                        &mut let_candidates,
                        &mut inferred,
                        &mut callees,
                        &mut errs,
                    );
                    lock_scopes.pop();
                    locals_scope.pop();
                }
                Stmt::ForRange {
                    var,
                    start,
                    end,
                    body,
                    span,
                } => {
                    check_expr(
                        start,
                        &module.file,
                        &f.name,
                        &fn_ret_ir,
                        fn_ret_is_secret,
                        &secrets,
                        &ref_params,
                        &mut lock_scopes,
                        0,
                        &extern_effects,
                        &declared_map,
                        &ty_ctx,
                        &mut locals_scope,
                        &mut let_candidates,
                        &mut inferred,
                        &mut callees,
                        &mut errs,
                    );
                    check_expr(
                        end,
                        &module.file,
                        &f.name,
                        &fn_ret_ir,
                        fn_ret_is_secret,
                        &secrets,
                        &ref_params,
                        &mut lock_scopes,
                        0,
                        &extern_effects,
                        &declared_map,
                        &ty_ctx,
                        &mut locals_scope,
                        &mut let_candidates,
                        &mut inferred,
                        &mut callees,
                        &mut errs,
                    );
                    if expr_contains_secret(start, &secrets, &locals_scope, &ty_ctx)
                        || expr_contains_secret(end, &secrets, &locals_scope, &ty_ctx)
                    {
                        errs.push(make_diag(
                            crate::catalog::DIAG_SN_INV_01,
                            &module.file,
                            *span,
                            &f.name,
                            "For-range bounds cannot use Secret<T> (SN-INV-01).".to_owned(),
                            FixKind::PqcUnsafe,
                        ));
                    }
                    let (loop_ty, literal) =
                        for_loop_var(var, start, end, body, &locals_scope, &ty_ctx);
                    let mut loop_secrets = secrets.clone();
                    loop_secrets.remove(var);
                    let mut loop_scope = BTreeMap::new();
                    crate::backend_common::bind_for_var(&mut loop_scope, var, loop_ty, literal);
                    locals_scope.push(loop_scope);
                    lock_scopes.push(BTreeSet::new());
                    check_nested_stmts(
                        body,
                        &module.file,
                        &f.name,
                        &fn_ret_ir,
                        fn_ret_is_secret,
                        &mut loop_secrets,
                        &ref_params,
                        &mut lock_scopes,
                        1,
                        &extern_effects,
                        &declared_map,
                        &ty_ctx,
                        &mut locals_scope,
                        &mut let_candidates,
                        &mut inferred,
                        &mut callees,
                        &mut errs,
                    );
                    lock_scopes.pop();
                    locals_scope.pop();
                }
                Stmt::Return { value, span } => {
                    if let Some(e) = value {
                        if !fn_ret_is_secret
                            && expr_contains_secret(e, &secrets, &locals_scope, &ty_ctx)
                        {
                            errs.push(make_diag(
                                crate::catalog::DIAG_SN_INV_01,
                                &module.file,
                                *span,
                                &f.name,
                                "Returning Secret<T> from a non-secret function is forbidden (SN-INV-01). Hint: return a non-secret value (e.g. 'Bool' from 'ct_eq(a, b)' or 'U64'/'Result') instead of returning 'Secret<T>'."
                                    .to_owned(),
                                FixKind::PqcUnsafe,
                            ));
                        }
                        check_expr(
                            e,
                            &module.file,
                            &f.name,
                            &fn_ret_ir,
                            fn_ret_is_secret,
                            &secrets,
                            &ref_params,
                            &mut lock_scopes,
                            0,
                            &extern_effects,
                            &declared_map,
                            &ty_ctx,
                            &mut locals_scope,
                            &mut let_candidates,
                            &mut inferred,
                            &mut callees,
                            &mut errs,
                        );
                    }
                }
                Stmt::Break(span) | Stmt::Continue(span) => {
                    errs.push(make_diag(
                        crate::catalog::DIAG_IR_LOOP_CTRL,
                        &module.file,
                        *span,
                        &f.name,
                        "'break' or 'continue' used outside a loop.".to_owned(),
                        FixKind::Mechanical,
                    ));
                }
                Stmt::Expr(e) => {
                    if st_idx + 1 == body_len
                        && !matches!(fn_ret_ir, IrTy::Unit)
                        && !fn_ret_is_secret
                        && expr_contains_secret(e, &secrets, &locals_scope, &ty_ctx)
                    {
                        errs.push(make_diag(
                            crate::catalog::DIAG_SN_INV_01,
                            &module.file,
                            span_of_expr(e),
                            &f.name,
                            "Returning Secret<T> from a non-secret function is forbidden (SN-INV-01). Hint: return a non-secret value (e.g. 'Bool' from 'ct_eq(a, b)' or 'U64'/'Result') instead of returning 'Secret<T>'."
                                .to_owned(),
                            FixKind::PqcUnsafe,
                        ));
                    }
                    check_expr(
                        e,
                        &module.file,
                        &f.name,
                        &fn_ret_ir,
                        fn_ret_is_secret,
                        &secrets,
                        &ref_params,
                        &mut lock_scopes,
                        0,
                        &extern_effects,
                        &declared_map,
                        &ty_ctx,
                        &mut locals_scope,
                        &mut let_candidates,
                        &mut inferred,
                        &mut callees,
                        &mut errs,
                    );
                    let _ = span_of_expr(e);
                }
            }
        }

        fc_scopes.truncate(1);
        if fc_scopes.is_empty() {
            fc_scopes.push(BTreeMap::new());
        } else {
            fc_scopes[0].clear();
        }
        fc_bindings.truncate(1);
        if fc_bindings.is_empty() {
            fc_bindings.push(BTreeMap::new());
        } else {
            fc_bindings[0].clear();
        }
        for (name, ty, _) in &params {
            fc_scopes[0].insert(name.clone(), ty.clone());
        }
        let mut arm_tys = BTreeMap::new();
        fc_arm_vals.clear();
        let mut fc = float_check::FloatCheck {
            ty_ctx: &ty_ctx,
            arm_tys: &mut arm_tys,
            arm_vals: std::mem::take(&mut fc_arm_vals),
            file: &module.file,
            fn_name: &f.name,
            ret_ty: &fn_ret_ir,
            scopes: std::mem::take(&mut fc_scopes),
            bindings: std::mem::take(&mut fc_bindings),
            errs: &mut errs,
        };
        fc.check_body(&f.body);
        fc_scopes = fc.scopes;
        fc_bindings = fc.bindings;
        fc_arm_vals = fc.arm_vals;

        nc_scopes.truncate(1);
        if nc_scopes.is_empty() {
            nc_scopes.push(BTreeSet::new());
        } else {
            nc_scopes[0].clear();
        }
        for p in &f.params {
            nc_scopes[0].insert(p.name.as_str());
        }
        let mut nc = names::NameCheck {
            ty_ctx: &ty_ctx,
            imports: &imports,
            file: &module.file,
            fn_name: &f.name,
            scopes: std::mem::take(&mut nc_scopes),
            errs: &mut errs,
        };
        nc.check_body(&f.body);
        nc_scopes = nc.scopes;

        let declared = declared_map.get(&f.name).copied().unwrap_or_default();
        if f.is_pub && (inferred.0 & !declared.0) != 0 {
            let missing: Vec<&'static str> = EffectSet(inferred.0 & !declared.0)
                .to_vec()
                .into_iter()
                .map(Effect::as_str)
                .collect();
            let missing_list = missing.join(", ");
            errs.push(make_diag(
                crate::catalog::DIAG_EFF_LEAK,
                &module.file,
                f.span,
                &f.name,
                format!(
                    "Function '{}' uses undeclared effects: {missing_list}. Hint: add '{missing_list}' to '! {{ ... }}' on '{}'.",
                    f.name, f.name
                ),
                FixKind::SignatureWidening,
            ));
        }

        for c in &callees {
            dep_edges.push((f.name.clone(), c.clone()));
        }

        let contract_hash = if checked_contracts.is_empty() && f.attrs == ItemAttrs::default() {
            empty_contract_hash.clone()
        } else {
            contract_digests
                .digest(|out| canonical_contracts_into(f.attrs, &checked_contracts, out))
        };
        let body_hash = body_digests.digest(|out| canonical_stmts_into(&f.body, out));
        sig_buf.clear();
        let attrs_names = f.attrs.canonical_names();
        let _ = write!(&mut sig_buf, "pub={}|attrs=", f.is_pub);
        for (ai, aname) in attrs_names.iter().enumerate() {
            if ai > 0 {
                sig_buf.push(',');
            }
            sig_buf.push_str(aname);
        }
        let _ = write!(&mut sig_buf, "|name={}|params=[", f.name);
        for (pi, (n, t, _)) in params.iter().enumerate() {
            if pi > 0 {
                sig_buf.push(',');
            }
            sig_buf.push_str(n);
            sig_buf.push(':');
            t.write_mangled(&mut sig_buf);
        }
        sig_buf.push_str("]|ret=");
        fn_ret_ir.write_mangled(&mut sig_buf);
        let _ = write!(&mut sig_buf, "|eff={}|contract={contract_hash}", inferred.0);
        let sig_hash = sha256_hex(sig_buf.as_bytes());
        let has_yield = inferred.has_yielding();
        if profile.is_mcu() && inferred.contains(Effect::Alloc) {
            errs.push(make_diag(
                crate::catalog::DIAG_SN_MEM_03,
                &module.file,
                f.span,
                &f.name,
                format!(
                    "RP2350 McuStaticVault profile forbids Alloc effect on fn '{}' (SN-MEM-03, G5).",
                    f.name
                ),
                FixKind::CapabilityChange,
            ));
        }
        if has_yield && !ref_params.is_empty() {
            let body_has_yielding_call = callees.iter().any(|c| {
                extern_effects
                    .get(c)
                    .or_else(|| declared_map.get(c))
                    .copied()
                    .unwrap_or_default()
                    .has_yielding()
            });
            let ref_list = ref_params
                .keys()
                .map(String::as_str)
                .collect::<Vec<_>>()
                .join(", ");
            let yield_effs = declared
                .to_vec()
                .into_iter()
                .filter(|e| {
                    matches!(
                        e,
                        Effect::Io | Effect::Timer | Effect::Task | Effect::BlockFfi
                    )
                })
                .map(Effect::as_str)
                .collect::<Vec<_>>()
                .join(", ");
            let only_yielding = declared.to_vec().iter().all(|e| {
                matches!(
                    e,
                    Effect::Io | Effect::Timer | Effect::Task | Effect::BlockFfi
                )
            });
            let msg = if !body_has_yielding_call && !yield_effs.is_empty() {
                if only_yielding {
                    format!(
                        "Yielding function '{}' cannot accept borrow parameter(s) ({ref_list}) across Yield (SN-MEM-02, G12). Hint: body makes no yielding calls; change '! {{{yield_effs}}}' to '! {{}}' (keep borrow helpers pure), or replace '&T'/'&mut T' on ({ref_list}) with owned values / Handle<T>.",
                        f.name
                    )
                } else {
                    format!(
                        "Yielding function '{}' cannot accept borrow parameter(s) ({ref_list}) across Yield (SN-MEM-02, G12). Hint: body makes no yielding calls; remove '{yield_effs}' from '! {{ ... }}', or replace '&T'/'&mut T' on ({ref_list}) with owned values / Handle<T>.",
                        f.name
                    )
                }
            } else {
                format!(
                    "Yielding function '{}' cannot accept borrow parameter(s) ({ref_list}) across Yield (SN-MEM-02, G12). Hint: replace '&T'/'&mut T' on ({ref_list}) with owned values or Handle<T>, or move borrow work into a pure '! {{}}' helper.",
                    f.name
                )
            };
            errs.push(make_diag(
                crate::catalog::DIAG_SN_MEM_02,
                &module.file,
                f.span,
                &f.name,
                msg,
                FixKind::Mechanical,
            ));
        }
        let terminator = if has_yield {
            Terminator::Yield { resume: BlockId(1) }
        } else {
            Terminator::Return(if next_val > 0 {
                Some(ValueId(next_val - 1))
            } else {
                None
            })
        };

        let (origin_module, body) = if owns_fns {
            (String::new(), Vec::new())
        } else {
            (f.origin_module.clone(), f.body.clone())
        };
        fn_let_candidates.push(let_candidates);
        functions.push(FnIr {
            id: u32::try_from(idx).unwrap_or(0),
            is_pub: f.is_pub,
            attrs: f.attrs,
            origin_module,
            name: f.name.clone(),
            params,
            ret_ty: fn_ret_ir,
            ret_is_secret: fn_ret_is_secret,
            declared_effects: declared,
            inferred_effects: inferred,
            instrs,
            terminator,
            body,
            contracts: checked_contracts,
            contract_hash,
            frame_layout: FrameLayout::default(),
            span: f.span,
            body_hash,
            sig_hash,
            dep_env_hash: String::new(),
            has_yield,
            body_callees: callees,
            proven_arith: BTreeSet::new(),
            arith_sites: BTreeMap::new(),
            arm_tys,
        });
    }
    drop(nc_scopes);

    // SN-IR-02: Tarjan SCC check rejecting recursion across effectful functions (G11).
    let (sccs_idx, scc_function_visits) = tarjan_sccs_idx(&functions);
    let fn_idx_map: HashMap<&str, usize> = if dep_edges.is_empty() {
        HashMap::new()
    } else {
        owned_fns
            .as_deref()
            .unwrap_or(&module.functions)
            .iter()
            .enumerate()
            .map(|(idx, f)| (f.name.as_str(), idx))
            .collect()
    };

    // Pass 2: resolve exact FrameLayout sizes in reverse topological SCC order (callees before callers).
    // Valid because SN-IR-02 guarantees effectful/yielding call graphs are acyclic DAGs.
    let mut resolved_yield_frames: Vec<usize> = vec![0; functions.len()];
    for scc in sccs_idx.iter() {
        for &idx in scc {
            let candidates = std::mem::take(&mut fn_let_candidates[idx]);
            let f = &functions[idx];
            let layout = if !f.has_yield {
                let mut offset = 0usize;
                let mut max_align = 1usize;
                let mut live_offsets = Vec::with_capacity(candidates.len());
                for (cname, _, cty) in candidates {
                    let (sz, al) = cty.layout_of(&type_layouts);
                    offset = align_up(offset, al);
                    live_offsets.push((cname, offset));
                    offset = offset.saturating_add(sz);
                    max_align = max_align.max(al);
                }
                let frame_bytes = if live_offsets.is_empty() {
                    0
                } else {
                    align_up(offset, max_align)
                };
                FrameLayout {
                    frame_bytes,
                    align: max_align,
                    subframe_unions: Vec::new(),
                    live_offsets,
                    live_slots: Vec::new(),
                    yield_points: Vec::new(),
                    state_count: 0,
                }
            } else {
                // Header: uint32_t state (0..4) + uint32_t live_bytes (4..8).
                let mut offset = 8usize;
                let mut max_align = 4usize;
                let mut live_slots = Vec::new();
                let mut live_offsets = Vec::new();

                for (pname, pty, is_sec) in &f.params {
                    if *is_sec || matches!(pty, IrTy::Unit) || matches!(pty, IrTy::Ref { .. }) {
                        continue;
                    }
                    if !pty.is_pointer_free() {
                        errs.push(make_diag(
                            crate::catalog::DIAG_SN_IR_03,
                            &module.file,
                            f.span,
                            &f.name,
                            format!(
                                "Parameter '{pname}' contains a raw pointer and cannot cross a yield boundary (G12)."
                            ),
                            FixKind::Mechanical,
                        ));
                    }
                    let (sz, al) = pty.layout_of(&type_layouts);
                    offset = align_up(offset, al);
                    let field_name = format!("p_{pname}");
                    live_offsets.push((field_name.clone(), offset));
                    live_slots.push(FrameSlotIr {
                        field_name,
                        source_name: pname.clone(),
                        let_span: None,
                        ty: pty.clone(),
                        offset,
                        size: sz,
                        align: al,
                    });
                    offset = offset.saturating_add(sz);
                    max_align = max_align.max(al);
                }

                for (slot_idx, (lname, lspan, lty)) in candidates.into_iter().enumerate() {
                    if matches!(lty, IrTy::Unit) {
                        continue;
                    }
                    if !lty.is_pointer_free() {
                        errs.push(make_diag(
                            crate::catalog::DIAG_SN_IR_03,
                            &module.file,
                            lspan,
                            &f.name,
                            format!(
                                "Local '{lname}' contains a raw pointer and cannot cross a yield boundary (G12)."
                            ),
                            FixKind::Mechanical,
                        ));
                    }
                    let (sz, al) = lty.layout_of(&type_layouts);
                    offset = align_up(offset, al);
                    let field_name = format!("l_{slot_idx}_{lname}");
                    live_offsets.push((field_name.clone(), offset));
                    live_slots.push(FrameSlotIr {
                        field_name,
                        source_name: lname,
                        let_span: Some(lspan),
                        ty: lty,
                        offset,
                        size: sz,
                        align: al,
                    });
                    offset = offset.saturating_add(sz);
                    max_align = max_align.max(al);
                }

                let mut subframe_unions = Vec::new();
                let mut yield_points = Vec::new();
                for callee in &f.body_callees {
                    let sub_bytes = if let Some(&callee_idx) = fn_idx_map.get(callee.as_str())
                        && resolved_yield_frames[callee_idx] > 0
                    {
                        resolved_yield_frames[callee_idx]
                    } else if let Some(&ex) = extern_by_name.get(callee.as_str())
                        && ex.effects.has_yielding()
                    {
                        extern_subframe_size(ex, &type_layouts)
                    } else {
                        0
                    };
                    if sub_bytes > 0 {
                        let state_id = u32::try_from(yield_points.len()).unwrap_or(0);
                        yield_points.push(YieldPointIr {
                            state_id,
                            resume_state: state_id.saturating_add(1),
                            callee: callee.clone(),
                            subframe_bytes: sub_bytes,
                        });
                        subframe_unions.push((callee.clone(), sub_bytes));
                    }
                }

                // In ISO C11, union { uint8_t sub_i[N]; ... } has alignof == 1, so it sits at `offset` directly.
                let union_max = subframe_unions.iter().map(|(_, s)| *s).max().unwrap_or(0);
                let frame_bytes = align_up(offset.saturating_add(union_max), max_align);
                let state_count = u32::try_from(yield_points.len())
                    .unwrap_or(0)
                    .saturating_add(1);
                resolved_yield_frames[idx] = frame_bytes;
                FrameLayout {
                    frame_bytes,
                    align: max_align,
                    subframe_unions,
                    live_offsets,
                    live_slots,
                    yield_points,
                    state_count,
                }
            };
            functions[idx].frame_layout = layout;
        }
    }

    // Pass 3: compute transitive Merkle sig_hash and dep_env_hash in reverse topological SCC order.
    let mut struct_fingerprints: BTreeMap<String, String> = BTreeMap::new();
    for s in &structs {
        let fields = s
            .fields
            .iter()
            .map(|sf| format!("{}:{}:{}", sf.name, sf.ty.mangle(), sf.offset))
            .collect::<Vec<_>>()
            .join(",");
        struct_fingerprints.insert(
            s.name.clone(),
            format!("struct:{}:{}:{}:{fields}", s.name, s.size, s.align),
        );
    }
    let mut enum_fingerprints: BTreeMap<String, String> = BTreeMap::new();
    for en in &enums {
        let vars = en
            .variants
            .iter()
            .map(|v| {
                format!(
                    "{}:{}",
                    v.name,
                    v.payload
                        .as_ref()
                        .map_or_else(|| "none".to_owned(), IrTy::mangle)
                )
            })
            .collect::<Vec<_>>()
            .join(",");
        enum_fingerprints.insert(
            en.name.clone(),
            format!("enum:{}:{}:{}:{vars}", en.name, en.size, en.align),
        );
    }
    let has_type_fingerprints = !struct_fingerprints.is_empty() || !enum_fingerprints.is_empty();
    let mut dep_parts: Vec<String> = Vec::new();
    let mut ref_types: BTreeSet<String> = BTreeSet::new();
    for scc in sccs_idx.iter() {
        let (member_set, scc_cycle_digest) = if scc.len() > 1 {
            let mset: BTreeSet<usize> = scc.iter().copied().collect();
            let mut scc_sig_concat = String::new();
            for &idx in scc {
                scc_sig_concat.push_str(&functions[idx].sig_hash);
            }
            (mset, sha256_hex(scc_sig_concat.as_bytes()))
        } else {
            (BTreeSet::new(), String::new())
        };
        for &idx in scc {
            dep_parts.clear();
            let dep_hash = {
                let f = &functions[idx];
                if !f.body_callees.is_empty() {
                    let mut unique_callees: BTreeSet<&str> =
                        f.body_callees.iter().map(String::as_str).collect();
                    unique_callees.remove(f.name.as_str());
                    for callee in unique_callees {
                        if let Some(&c_idx) = fn_idx_map.get(callee) {
                            if member_set.contains(&c_idx) {
                                dep_parts.push(format!("cycle:{scc_cycle_digest}"));
                            } else {
                                let cf = &functions[c_idx];
                                dep_parts.push(format!(
                                    "fn:{callee}:{}:{}",
                                    cf.sig_hash, cf.dep_env_hash
                                ));
                            }
                        } else if let Some(&ex) = extern_by_name.get(callee) {
                            let ep = ex
                                .params
                                .iter()
                                .map(|(pn, pt)| format!("{pn}:{}", pt.mangle()))
                                .collect::<Vec<_>>()
                                .join(",");
                            dep_parts.push(format!(
                                "ext:{}:({ep})->{}:{}:{}",
                                ex.name,
                                ex.ret_ty.mangle(),
                                ex.effects.0,
                                ex.attrs.canonical_names().join(",")
                            ));
                        }
                    }
                }
                if has_type_fingerprints {
                    ref_types.clear();
                    for (_, pty, _) in &f.params {
                        collect_ir_named_types(pty, &mut ref_types);
                    }
                    collect_ir_named_types(&f.ret_ty, &mut ref_types);
                    let body_ref = owned_fns.as_ref().map_or(&f.body, |l| &l[idx].body);
                    collect_stmts_named_types(body_ref, &mut ref_types);
                    for ct in &f.contracts {
                        collect_expr_named_types(&ct.expr, &mut ref_types);
                        if let Some(ref fb) = ct.fallback {
                            collect_expr_named_types(fb, &mut ref_types);
                        }
                    }
                    for tname in &ref_types {
                        if let Some(fp) = struct_fingerprints.get(tname) {
                            dep_parts.push(fp.clone());
                        } else if let Some(fp) = enum_fingerprints.get(tname) {
                            dep_parts.push(fp.clone());
                        }
                    }
                }
                if dep_parts.is_empty() {
                    empty_sha256.clone()
                } else {
                    dep_parts.sort();
                    dep_parts.dedup();
                    sha256_hex(dep_parts.join("|").as_bytes())
                }
            };
            functions[idx].dep_env_hash = dep_hash;
        }
    }

    let mut scc_summaries = Vec::with_capacity(sccs_idx.len());
    for scc in sccs_idx.iter() {
        let is_recursive = scc.len() > 1
            || scc.first().is_some_and(|&idx| {
                let f = &functions[idx];
                f.body_callees.iter().any(|c| c == &f.name)
            });
        let any_effectful = scc
            .iter()
            .any(|&idx| !functions[idx].inferred_effects.is_empty());
        if is_recursive && any_effectful {
            let lead_idx = scc.first().copied();
            let lead = lead_idx.map(|i| functions[i].name.as_str()).unwrap_or("");
            let span = lead_idx
                .map(|i| functions[i].span)
                .unwrap_or_else(|| Span::single(1, 1));
            let joined = scc
                .iter()
                .map(|&i| functions[i].name.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            errs.push(make_diag(
                crate::catalog::DIAG_SN_IR_02,
                &module.file,
                span,
                lead,
                format!(
                    "Effectful recursion is forbidden in SCC: {joined}. Hint: replace recursive calls in an effectful fn with a bounded 'for'/'while' loop or delegate the effect to a bodyless 'extern fn'."
                ),
                FixKind::SplitRequired,
            ));
        } else if is_recursive && profile.is_mcu() {
            let lead_idx = scc.first().copied();
            let lead = lead_idx.map(|i| functions[i].name.as_str()).unwrap_or("");
            let span = lead_idx
                .map(|i| functions[i].span)
                .unwrap_or_else(|| Span::single(1, 1));
            let members = scc
                .iter()
                .map(|&i| functions[i].name.clone())
                .collect::<Vec<_>>();
            errs.push(make_diag(
                crate::catalog::DIAG_MCU_REC,
                &module.file,
                span,
                lead,
                recursion::mcu_recursion_message(&members),
                FixKind::SplitRequired,
            ));
        }
        let mut combined_eff = EffectSet::default();
        let mut max_frame = 0usize;
        let sig_hash = if scc.len() == 1 {
            let f = &functions[scc[0]];
            combined_eff.union_with(f.inferred_effects);
            max_frame = f.frame_layout.frame_bytes;
            sha256_hex(f.sig_hash.as_bytes())
        } else {
            let mut sig_concat = String::new();
            for &idx in scc {
                let f = &functions[idx];
                combined_eff.union_with(f.inferred_effects);
                max_frame = max_frame.max(f.frame_layout.frame_bytes);
                sig_concat.push_str(&f.sig_hash);
            }
            sha256_hex(sig_concat.as_bytes())
        };
        let inferred_effect_hash = if combined_eff.0 == 0 {
            zero_eff_sha256.clone()
        } else {
            sha256_hex(&combined_eff.0.to_le_bytes())
        };
        let members = scc.iter().map(|&i| functions[i].name.clone()).collect();
        scc_summaries.push(SccSummary {
            members,
            sig_hash,
            inferred_effect_hash,
            inferred_frame_bytes: max_frame,
        });
    }

    drop(fn_idx_map);
    if let Some(list) = owned_fns {
        for (fir, fd) in functions.iter_mut().zip(list) {
            fir.origin_module = fd.origin_module;
            fir.body = fd.body;
        }
    }
    let trap_sites_checked = check_no_trap_module(
        &mut functions,
        &consts,
        &externs,
        &ty_ctx,
        &imports,
        &module.file,
        &mut errs,
    );
    if has_untrusted {
        check_taint_sinks(module, &functions, &externs, &mut errs);
    }
    let no_trap_fns = functions.iter().filter(|f| f.attrs.is_no_trap).count();
    let requires_guard_fns = functions
        .iter()
        .filter(|f| {
            f.contracts
                .iter()
                .any(|c| c.kind == ContractKind::Requires && c.fallback.is_some())
        })
        .count();
    let extern_attrs_hash = compute_extern_attrs_hash(&externs);

    if !errs.is_empty() {
        return Err(errs);
    }

    Ok(ModuleIr {
        module_path: module.file.clone(),
        source_hash: sha256_hex(raw_source.as_bytes()),
        structs,
        enums,
        consts,
        externs,
        functions,
        extern_effects,
        dep_edges,
        scc_summaries,
        scc_function_visits,
        ir_cache_hits: 0,
        ir_cache_misses: usize::from(config.enable_ir_cache),
        extern_attrs_hash,
        no_trap_fns,
        requires_guard_fns,
        trap_sites_checked,
        warnings,
    })
}

/// Compile-time taint lattice for `SN-ASSURE-02` (zero heap, zero `'a` lifetimes).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum TaintRank {
    UntrustedInput = 0,
    Sanitized = 1,
    Trusted = 2,
}

impl TaintRank {
    /// Returns the least-trusted rank across two inputs (`min`).
    pub const fn join(self, other: Self) -> Self {
        if (self as u8) <= (other as u8) {
            self
        } else {
            other
        }
    }

    /// Reports whether values of this rank may enter `! { Io, BlockFfi }` or `extern fn` sinks.
    pub const fn allows_sensitive_sink(self) -> bool {
        !matches!(self, Self::UntrustedInput)
    }
}

fn is_untrusted_surface_ty(ty: &Ty) -> bool {
    match ty {
        Ty::Generic(n, _) => n == "Untrusted",
        Ty::Named(n) => n == "Untrusted" || n == "UntrustedInput",
        _ => false,
    }
}

fn is_taint_sanitizer(callee: &str) -> bool {
    matches!(callee, "sanitize" | "declassify")
        || callee.ends_with("::sanitize")
        || callee.ends_with("::declassify")
}

fn module_mentions_untrusted(module: &Module) -> bool {
    fn stmts_have(stmts: &[Stmt]) -> bool {
        stmts.iter().any(|s| match s {
            Stmt::Let { ty: Some(t), .. } => is_untrusted_surface_ty(t),
            Stmt::While { body, .. } | Stmt::ForRange { body, .. } => stmts_have(body),
            Stmt::Expr(Expr::If {
                then_body,
                else_body,
                ..
            }) => stmts_have(then_body) || stmts_have(else_body),
            Stmt::Expr(Expr::Loop { body, .. }) => stmts_have(body),
            _ => false,
        })
    }
    module.functions.iter().any(|f| {
        f.params.iter().any(|p| is_untrusted_surface_ty(&p.ty))
            || is_untrusted_surface_ty(&f.ret_ty)
            || stmts_have(&f.body)
    })
}

fn check_taint_sinks(
    module: &Module,
    functions: &[FnIr],
    externs: &[ExternIr],
    errs: &mut Vec<Diagnostic>,
) {
    if !module_mentions_untrusted(module) {
        return;
    }
    let extern_names: BTreeSet<&str> = externs.iter().map(|e| e.name.as_str()).collect();
    let sensitive_fns: BTreeSet<&str> = functions
        .iter()
        .filter(|f| {
            let eff = EffectSet(f.declared_effects.0 | f.inferred_effects.0);
            eff.contains(Effect::Io) || eff.contains(Effect::BlockFfi)
        })
        .map(|f| f.name.as_str())
        .collect();
    let untrusted_ret_fns: BTreeSet<&str> = module
        .functions
        .iter()
        .filter(|f| is_untrusted_surface_ty(&f.ret_ty))
        .map(|f| f.name.as_str())
        .collect();

    for f in &module.functions {
        let mut env: BTreeMap<String, TaintRank> = f
            .params
            .iter()
            .map(|p| {
                let rank = if is_untrusted_surface_ty(&p.ty) {
                    TaintRank::UntrustedInput
                } else {
                    TaintRank::Trusted
                };
                (p.name.clone(), rank)
            })
            .collect();
        check_taint_stmts(
            &f.body,
            &mut env,
            &extern_names,
            &sensitive_fns,
            &untrusted_ret_fns,
            &module.file,
            &f.name,
            errs,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn check_taint_stmts(
    stmts: &[Stmt],
    env: &mut BTreeMap<String, TaintRank>,
    externs: &BTreeSet<&str>,
    sensitive: &BTreeSet<&str>,
    untrusted_rets: &BTreeSet<&str>,
    file: &str,
    fn_name: &str,
    errs: &mut Vec<Diagnostic>,
) {
    for stmt in stmts {
        match stmt {
            Stmt::Let {
                name, ty, value, ..
            } => {
                let val_r = eval_taint_expr(
                    value,
                    env,
                    externs,
                    sensitive,
                    untrusted_rets,
                    file,
                    fn_name,
                    errs,
                );
                let r = if ty.as_ref().is_some_and(is_untrusted_surface_ty) {
                    TaintRank::UntrustedInput
                } else {
                    val_r
                };
                env.insert(name.clone(), r);
            }
            Stmt::Assign { name, value, .. } => {
                let r = eval_taint_expr(
                    value,
                    env,
                    externs,
                    sensitive,
                    untrusted_rets,
                    file,
                    fn_name,
                    errs,
                );
                let next = env.get(name).copied().unwrap_or(TaintRank::Trusted).join(r);
                env.insert(name.clone(), next);
            }
            Stmt::IndexAssign {
                name, index, value, ..
            } => {
                let ir = eval_taint_expr(
                    index,
                    env,
                    externs,
                    sensitive,
                    untrusted_rets,
                    file,
                    fn_name,
                    errs,
                );
                let vr = eval_taint_expr(
                    value,
                    env,
                    externs,
                    sensitive,
                    untrusted_rets,
                    file,
                    fn_name,
                    errs,
                );
                let next = env
                    .get(name)
                    .copied()
                    .unwrap_or(TaintRank::Trusted)
                    .join(ir)
                    .join(vr);
                env.insert(name.clone(), next);
            }
            Stmt::While { cond, body, .. } => {
                let _ = eval_taint_expr(
                    cond,
                    env,
                    externs,
                    sensitive,
                    untrusted_rets,
                    file,
                    fn_name,
                    errs,
                );
                check_taint_stmts(
                    body,
                    env,
                    externs,
                    sensitive,
                    untrusted_rets,
                    file,
                    fn_name,
                    errs,
                );
            }
            Stmt::ForRange {
                var,
                start,
                end,
                body,
                ..
            } => {
                let sr = eval_taint_expr(
                    start,
                    env,
                    externs,
                    sensitive,
                    untrusted_rets,
                    file,
                    fn_name,
                    errs,
                );
                let er = eval_taint_expr(
                    end,
                    env,
                    externs,
                    sensitive,
                    untrusted_rets,
                    file,
                    fn_name,
                    errs,
                );
                env.insert(var.clone(), sr.join(er));
                check_taint_stmts(
                    body,
                    env,
                    externs,
                    sensitive,
                    untrusted_rets,
                    file,
                    fn_name,
                    errs,
                );
            }
            Stmt::Return { value: Some(e), .. } | Stmt::Expr(e) => {
                let _ = eval_taint_expr(
                    e,
                    env,
                    externs,
                    sensitive,
                    untrusted_rets,
                    file,
                    fn_name,
                    errs,
                );
            }
            Stmt::Return { value: None, .. } | Stmt::Break(_) | Stmt::Continue(_) => {}
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn eval_taint_expr(
    expr: &Expr,
    env: &mut BTreeMap<String, TaintRank>,
    externs: &BTreeSet<&str>,
    sensitive: &BTreeSet<&str>,
    untrusted_rets: &BTreeSet<&str>,
    file: &str,
    fn_name: &str,
    errs: &mut Vec<Diagnostic>,
) -> TaintRank {
    match expr {
        Expr::Int(_, _) | Expr::Bool(_, _) | Expr::Str(_, _) => TaintRank::Trusted,
        Expr::Ident(n, _) => env.get(n).copied().unwrap_or(TaintRank::Trusted),
        Expr::Call {
            callee, args, span, ..
        } => {
            let arg_rank = args.iter().fold(TaintRank::Trusted, |acc, a| {
                acc.join(eval_taint_expr(
                    a,
                    env,
                    externs,
                    sensitive,
                    untrusted_rets,
                    file,
                    fn_name,
                    errs,
                ))
            });
            if is_taint_sanitizer(callee) {
                return TaintRank::Sanitized;
            }
            if (externs.contains(callee.as_str()) || sensitive.contains(callee.as_str()))
                && !arg_rank.allows_sensitive_sink()
            {
                errs.push(make_diag(
                    "SN_ASSURE_TAINT",
                    file,
                    *span,
                    fn_name,
                    format!(
                        "UntrustedInput passed to sensitive sink '{callee}'; wrap with sanitize(...) or declassify(...)."
                    ),
                    FixKind::CapabilityChange,
                ));
            }
            if untrusted_rets.contains(callee.as_str()) {
                TaintRank::UntrustedInput
            } else {
                arg_rank
            }
        }
        Expr::MethodCall { receiver, args, .. } => args.iter().fold(
            eval_taint_expr(
                receiver,
                env,
                externs,
                sensitive,
                untrusted_rets,
                file,
                fn_name,
                errs,
            ),
            |acc, a| {
                acc.join(eval_taint_expr(
                    a,
                    env,
                    externs,
                    sensitive,
                    untrusted_rets,
                    file,
                    fn_name,
                    errs,
                ))
            },
        ),
        Expr::Field { target, .. }
        | Expr::Unary { expr: target, .. }
        | Expr::Borrow { target, .. }
        | Expr::Try(target, _)
        | Expr::ArrayRepeat { value: target, .. } => eval_taint_expr(
            target,
            env,
            externs,
            sensitive,
            untrusted_rets,
            file,
            fn_name,
            errs,
        ),
        Expr::Index { target, index, .. } => eval_taint_expr(
            target,
            env,
            externs,
            sensitive,
            untrusted_rets,
            file,
            fn_name,
            errs,
        )
        .join(eval_taint_expr(
            index,
            env,
            externs,
            sensitive,
            untrusted_rets,
            file,
            fn_name,
            errs,
        )),
        Expr::Bin { lhs, rhs, .. } => eval_taint_expr(
            lhs,
            env,
            externs,
            sensitive,
            untrusted_rets,
            file,
            fn_name,
            errs,
        )
        .join(eval_taint_expr(
            rhs,
            env,
            externs,
            sensitive,
            untrusted_rets,
            file,
            fn_name,
            errs,
        )),
        Expr::ArrayLit(elems, _) => elems.iter().fold(TaintRank::Trusted, |acc, e| {
            acc.join(eval_taint_expr(
                e,
                env,
                externs,
                sensitive,
                untrusted_rets,
                file,
                fn_name,
                errs,
            ))
        }),
        Expr::StructLit { fields, .. } => fields.iter().fold(TaintRank::Trusted, |acc, (_, v)| {
            acc.join(eval_taint_expr(
                v,
                env,
                externs,
                sensitive,
                untrusted_rets,
                file,
                fn_name,
                errs,
            ))
        }),
        Expr::If {
            cond,
            then_body,
            else_body,
            ..
        } => {
            let cr = eval_taint_expr(
                cond,
                env,
                externs,
                sensitive,
                untrusted_rets,
                file,
                fn_name,
                errs,
            );
            check_taint_stmts(
                then_body,
                env,
                externs,
                sensitive,
                untrusted_rets,
                file,
                fn_name,
                errs,
            );
            check_taint_stmts(
                else_body,
                env,
                externs,
                sensitive,
                untrusted_rets,
                file,
                fn_name,
                errs,
            );
            cr
        }
        Expr::Loop { body, .. } => {
            check_taint_stmts(
                body,
                env,
                externs,
                sensitive,
                untrusted_rets,
                file,
                fn_name,
                errs,
            );
            TaintRank::Trusted
        }
        Expr::Match {
            scrutinee, arms, ..
        } => {
            let sr = eval_taint_expr(
                scrutinee,
                env,
                externs,
                sensitive,
                untrusted_rets,
                file,
                fn_name,
                errs,
            );
            arms.iter().fold(sr, |acc, arm| {
                acc.join(eval_taint_expr(
                    &arm.expr,
                    env,
                    externs,
                    sensitive,
                    untrusted_rets,
                    file,
                    fn_name,
                    errs,
                ))
            })
        }
    }
}

fn span_of_expr(e: &Expr) -> Span {
    e.span()
}

struct IrTypeCtx {
    consts_ty: BTreeMap<String, IrTy>,
    struct_fields: BTreeMap<String, BTreeMap<String, IrTy>>,
    tagged_variants: BTreeMap<String, String>,
    tagged_variant_payloads: BTreeMap<String, IrTy>,
    enum_variants: BTreeMap<String, Vec<String>>,
    extern_rets: BTreeMap<String, IrTy>,
    extern_ret_is_secret: BTreeSet<String>,
    allow_secret_externs: BTreeSet<String>,
    fn_rets: BTreeMap<String, IrTy>,
    fn_ret_is_secret: BTreeMap<String, bool>,
    fn_sigs: BTreeMap<String, (Vec<(IrTy, bool)>, IrTy)>,
    known_types: BTreeSet<String>,
    profile: TargetProfile,
}

impl IrTypeCtx {
    fn has_int_repr(&self, ty: &IrTy) -> bool {
        ty.has_int_repr(|n| {
            self.struct_fields.contains_key(n) || self.tagged_variants.values().any(|e| e == n)
        })
    }
}

fn is_signed_ir_int(ty: &IrTy) -> bool {
    matches!(ty, IrTy::I8 | IrTy::I16 | IrTy::I32 | IrTy::I64)
}

fn is_ir_int(ty: &IrTy) -> bool {
    matches!(
        ty,
        IrTy::U8 | IrTy::U16 | IrTy::U32 | IrTy::U64 | IrTy::I8 | IrTy::I16 | IrTy::I32 | IrTy::I64
    )
}

fn is_ir_float(ty: &IrTy) -> bool {
    matches!(ty, IrTy::F32 | IrTy::F64)
}

fn unify_ir_tys(a: IrTy, b: IrTy) -> IrTy {
    if matches!(a, IrTy::Unit) {
        return b;
    }
    if matches!(b, IrTy::Unit) {
        return a;
    }
    if matches!(a, IrTy::F64) || matches!(b, IrTy::F64) {
        return IrTy::F64;
    }
    if matches!(a, IrTy::F32) || matches!(b, IrTy::F32) {
        return IrTy::F32;
    }
    if (is_signed_ir_int(&a) || is_signed_ir_int(&b)) && is_ir_int(&a) && is_ir_int(&b) {
        return IrTy::I64;
    }
    a
}

fn lookup_local_ty(locals_scope: &[BTreeMap<String, IrTy>], name: &str) -> Option<IrTy> {
    for scope in locals_scope.iter().rev() {
        if let Some(ty) = scope.get(name) {
            return Some(ty.clone());
        }
    }
    None
}

fn arm_binding_ty(scr_ty: &IrTy, pat: &str, ty_ctx: &IrTypeCtx) -> IrTy {
    match (scr_ty, pat) {
        (IrTy::Option(inner), "Some") => (**inner).clone(),
        (IrTy::Result(ok, _), "Ok") => (**ok).clone(),
        (IrTy::Result(_, err), "Err") => (**err).clone(),
        _ => ty_ctx
            .tagged_variant_payloads
            .get(pat)
            .cloned()
            .unwrap_or(IrTy::U64),
    }
}

fn ir_arith_ty(
    lhs: &Expr,
    lt: &IrTy,
    rhs: &Expr,
    rt: &IrTy,
    scopes: &[BTreeMap<String, IrTy>],
) -> IrTy {
    // Literal context cannot change a shared default-width integer type.
    // Avoid recursively walking both operands again in that case.
    if lt == rt && matches!(lt, IrTy::I64 | IrTy::U64) {
        return lt.clone();
    }
    crate::backend_common::arith_int_ty(
        lt,
        crate::backend_common::scoped_literal_expr(lhs, scopes),
        rt,
        crate::backend_common::scoped_literal_expr(rhs, scopes),
    )
}

/// Whether the body of a `for` loop changes its variable.
pub(crate) fn body_changes(body: &[Stmt], var: &str) -> bool {
    let mut roots = BTreeSet::new();
    collect_mutated_roots_stmts(body, &mut roots);
    roots.contains(var)
}

/// The type of the variable of `for var in start..end { body }`, and whether it
/// is a literal (`backend_common::for_var_ty`).
fn for_loop_var(
    var: &str,
    start: &Expr,
    end: &Expr,
    body: &[Stmt],
    locals_scope: &[BTreeMap<String, IrTy>],
    ty_ctx: &IrTypeCtx,
) -> (IrTy, bool) {
    let bound = |e: &Expr| {
        (
            infer_ir_expr_ty(e, locals_scope, ty_ctx),
            crate::backend_common::scoped_literal_expr(e, locals_scope),
        )
    };
    crate::backend_common::for_var_ty(bound(start), bound(end), body_changes(body, var))
}

/// The `(type, literal)` of one `if` or `match` arm value.
fn infer_ir_arm_value_ty(
    tail: &Expr,
    locals_scope: &[BTreeMap<String, IrTy>],
    ty_ctx: &IrTypeCtx,
) -> (IrTy, bool) {
    let ty = match (tail, infer_ir_expr_ty(tail, locals_scope, ty_ctx)) {
        // A named borrow parameter gives the value that it borrows.
        (Expr::Ident(..), IrTy::Ref { inner, .. }) => *inner,
        (_, ty) => ty,
    };
    (
        ty,
        crate::backend_common::scoped_literal_expr(tail, locals_scope),
    )
}

/// The value of an `if` block: its tail, typed in the scope of the block.
fn infer_ir_block_value_ty(
    stmts: &[Stmt],
    locals_scope: &[BTreeMap<String, IrTy>],
    ty_ctx: &IrTypeCtx,
) -> (IrTy, bool) {
    let Some((Stmt::Expr(tail), init)) = stmts.split_last() else {
        return (IrTy::Unit, false);
    };
    if !init.iter().any(|st| matches!(st, Stmt::Let { .. })) {
        return infer_ir_arm_value_ty(tail, locals_scope, ty_ctx);
    }
    let mut scoped = locals_scope.to_vec();
    scoped.push(BTreeMap::new());
    for st in init {
        if let Stmt::Let {
            name, ty, value, ..
        } = st
        {
            let binding_ty = ty
                .as_ref()
                .map(IrTy::from_surface)
                .unwrap_or_else(|| infer_ir_expr_ty(value, &scoped, ty_ctx));
            if let Some(scope) = scoped.last_mut() {
                scope.insert(name.clone(), binding_ty);
            }
        }
    }
    infer_ir_arm_value_ty(tail, &scoped, ty_ctx)
}

fn infer_ir_expr_ty(
    expr: &Expr,
    locals_scope: &[BTreeMap<String, IrTy>],
    ty_ctx: &IrTypeCtx,
) -> IrTy {
    match expr {
        Expr::Int(_, _) => IrTy::U64,
        Expr::Bool(_, _) => IrTy::Bool,
        Expr::Str(_, _) => IrTy::Str,
        Expr::Ident(name, _) => {
            if let Some(ty) = lookup_local_ty(locals_scope, name) {
                ty
            } else if let Some(ty) = ty_ctx.consts_ty.get(name) {
                ty.clone()
            } else if let Some(en_name) = ty_ctx.tagged_variants.get(name) {
                IrTy::Named(en_name.clone())
            } else {
                IrTy::U64
            }
        }
        Expr::Call { callee, args, .. } => {
            if callee == "ct_eq" {
                IrTy::Bool
            } else if callee == "handle_new" || callee == "Handle::new" {
                IrTy::Handle(Box::new(IrTy::U64))
            } else if callee == "Some" && args.len() == 1 {
                IrTy::Option(Box::new(infer_ir_expr_ty(&args[0], locals_scope, ty_ctx)))
            } else if callee == "Ok" && args.len() == 1 {
                IrTy::Result(
                    Box::new(infer_ir_expr_ty(&args[0], locals_scope, ty_ctx)),
                    Box::new(IrTy::U32),
                )
            } else if callee == "Err" && args.len() == 1 {
                IrTy::Result(
                    Box::new(IrTy::U64),
                    Box::new(infer_ir_expr_ty(&args[0], locals_scope, ty_ctx)),
                )
            } else if let Some(ret) = ty_ctx.extern_rets.get(callee) {
                ret.clone()
            } else if let Some(ret) = ty_ctx.fn_rets.get(callee) {
                ret.clone()
            } else if let Some(en_name) = ty_ctx.tagged_variants.get(callee) {
                IrTy::Named(en_name.clone())
            } else if let Some(b) = crate::backend_common::int_builtin(callee) {
                let arg_tys: Vec<IrTy> = args
                    .iter()
                    .map(|a| infer_ir_expr_ty(a, locals_scope, ty_ctx))
                    .collect();
                match (&b, args.as_slice()) {
                    (crate::backend_common::IntBuiltin::Wrap(_), [l, r]) => {
                        ir_arith_ty(l, &arg_tys[0], r, &arg_tys[1], locals_scope)
                    }
                    _ => crate::backend_common::int_builtin_ret_ty(&b, &arg_tys),
                }
            } else {
                IrTy::U64
            }
        }
        Expr::StructLit { name, .. } => IrTy::Named(name.clone()),
        Expr::Field { target, name, .. } => {
            let mut tgt_ty = infer_ir_expr_ty(target, locals_scope, ty_ctx);
            while let IrTy::Ref { inner, .. } = tgt_ty {
                tgt_ty = *inner;
            }
            match tgt_ty {
                IrTy::Named(sn) => ty_ctx
                    .struct_fields
                    .get(&sn)
                    .and_then(|fmap| fmap.get(name))
                    .cloned()
                    .unwrap_or(IrTy::U64),
                IrTy::Str | IrTy::Bytes if name == "len" => IrTy::U32,
                _ => IrTy::U64,
            }
        }
        Expr::Index { target, .. } => {
            let mut tgt_ty = infer_ir_expr_ty(target, locals_scope, ty_ctx);
            while let IrTy::Ref { inner, .. } = tgt_ty {
                tgt_ty = *inner;
            }
            match tgt_ty {
                IrTy::Array(inner, _) => (*inner).clone(),
                _ => IrTy::U64,
            }
        }
        Expr::ArrayLit(elems, _) => {
            let elem_ty = elems
                .first()
                .map(|e| infer_ir_expr_ty(e, locals_scope, ty_ctx))
                .unwrap_or(IrTy::U64);
            IrTy::Array(Box::new(elem_ty), elems.len())
        }
        Expr::ArrayRepeat { value, len, .. } => IrTy::Array(
            Box::new(infer_ir_expr_ty(value, locals_scope, ty_ctx)),
            *len,
        ),
        Expr::Bin { op, lhs, rhs, .. } => match op {
            BinOp::Eq
            | BinOp::Ne
            | BinOp::Lt
            | BinOp::Le
            | BinOp::Gt
            | BinOp::Ge
            | BinOp::And
            | BinOp::Or => IrTy::Bool,
            BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem => {
                let lt = infer_ir_expr_ty(lhs, locals_scope, ty_ctx);
                let rt = infer_ir_expr_ty(rhs, locals_scope, ty_ctx);
                if is_ir_int(&lt) && is_ir_int(&rt) {
                    ir_arith_ty(lhs, &lt, rhs, &rt, locals_scope)
                } else {
                    unify_ir_tys(lt, rt)
                }
            }
            BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor | BinOp::Shl | BinOp::Shr => {
                let lt = infer_ir_expr_ty(lhs, locals_scope, ty_ctx);
                let rt = infer_ir_expr_ty(rhs, locals_scope, ty_ctx);
                let lit = |e| crate::backend_common::scoped_literal_expr(e, locals_scope);
                crate::backend_common::bit_op_ty_lit(*op, &lt, lit(lhs), &rt, lit(rhs))
                    .unwrap_or(if matches!(lt, IrTy::Unit) { rt } else { lt })
            }
        },
        Expr::Unary { op, expr, .. } => match op {
            UnOp::Not => IrTy::Bool,
            UnOp::Neg => {
                let inner = infer_ir_expr_ty(expr, locals_scope, ty_ctx);
                if is_ir_float(&inner) || is_signed_ir_int(&inner) {
                    inner
                } else {
                    IrTy::I64
                }
            }
            UnOp::BitNot => infer_ir_expr_ty(expr, locals_scope, ty_ctx),
        },
        Expr::Borrow { is_mut, target, .. } => IrTy::Ref {
            is_mut: *is_mut,
            inner: Box::new(infer_ir_expr_ty(target, locals_scope, ty_ctx)),
        },
        Expr::If {
            then_body,
            else_body,
            ..
        } => {
            if else_body.is_empty() {
                IrTy::Unit
            } else {
                crate::backend_common::arms_result_ty(
                    [then_body, else_body]
                        .map(|body| infer_ir_block_value_ty(body, locals_scope, ty_ctx)),
                )
            }
        }
        Expr::Match {
            scrutinee, arms, ..
        } => {
            let scr_ty = infer_ir_expr_ty(scrutinee, locals_scope, ty_ctx);
            crate::backend_common::arms_result_ty(arms.iter().map(|arm| {
                if let Some(binding) = &arm.binding {
                    let b_ty = arm_binding_ty(&scr_ty, &arm.pat, ty_ctx);
                    let mut scoped = locals_scope.to_vec();
                    scoped.push(BTreeMap::from([(binding.clone(), b_ty)]));
                    infer_ir_arm_value_ty(&arm.expr, &scoped, ty_ctx)
                } else {
                    infer_ir_arm_value_ty(&arm.expr, locals_scope, ty_ctx)
                }
            }))
        }
        Expr::Loop { .. } => IrTy::Unit,
        Expr::Try(inner, _) => match infer_ir_expr_ty(inner, locals_scope, ty_ctx) {
            IrTy::Option(t) => (*t).clone(),
            IrTy::Result(ok, _) => (*ok).clone(),
            _ => IrTy::U64,
        },
        Expr::MethodCall {
            receiver, method, ..
        } => {
            if matches!(
                infer_ir_expr_ty(receiver, locals_scope, ty_ctx),
                IrTy::Handle(_)
            ) {
                match method.as_str() {
                    "index" | "generation" => IrTy::U32,
                    "is_valid" => IrTy::Bool,
                    _ => IrTy::U64,
                }
            } else {
                IrTy::U64
            }
        }
    }
}

/// Computes the exact suspension subframe byte size for a yielding `extern fn` callee.
fn extern_subframe_size(ex: &ExternIr, type_layouts: &BTreeMap<String, (usize, usize)>) -> usize {
    let mut sz = 8usize;
    let mut al = 8usize;
    for (_, pty) in &ex.params {
        if !matches!(pty, IrTy::Unit) {
            let (psz, pal) = pty.layout_of(type_layouts);
            sz = align_up(sz, pal).saturating_add(psz);
            al = al.max(pal);
        }
    }
    if !matches!(ex.ret_ty, IrTy::Unit) {
        let (rsz, ral) = ex.ret_ty.layout_of(type_layouts);
        sz = align_up(sz, ral).saturating_add(rsz);
        al = al.max(ral);
    }
    align_up(sz, al)
}

#[allow(clippy::too_many_arguments)]
fn check_nested_stmts(
    stmts: &[Stmt],
    file: &str,
    fn_name: &str,
    fn_ret_ty: &IrTy,
    fn_ret_is_secret: bool,
    secrets: &mut BTreeSet<String>,
    ref_params: &BTreeMap<String, bool>,
    lock_scopes: &mut Vec<BTreeSet<String>>,
    loop_depth: usize,
    extern_effects: &BTreeMap<String, EffectSet>,
    declared_map: &BTreeMap<String, EffectSet>,
    ty_ctx: &IrTypeCtx,
    locals_scope: &mut Vec<BTreeMap<String, IrTy>>,
    let_candidates: &mut Vec<(String, Span, IrTy)>,
    inferred: &mut EffectSet,
    callees: &mut Vec<String>,
    errs: &mut Vec<Diagnostic>,
) {
    for st in stmts {
        match st {
            Stmt::Let {
                name,
                ty,
                value,
                span,
            } => {
                if let Some(t) = ty {
                    check_ty_known(t, &ty_ctx.known_types, file, *span, fn_name, errs);
                    if ty_ctx.profile.is_mcu() && ty_mentions_host_only_suite(t) {
                        errs.push(make_diag(
                            crate::catalog::DIAG_PQC_PROFILE,
                            file,
                            *span,
                            fn_name,
                            "Aes256GcmSivHostOnly is forbidden on RP2350 McuRp2350 profile (G17.4)."
                                .to_owned(),
                            FixKind::PqcUnsafe,
                        ));
                    }
                }
                let mut val_is_secret = ty.as_ref().is_some_and(Ty::contains_secret);
                if expr_contains_secret(value, secrets, locals_scope, ty_ctx) {
                    val_is_secret = true;
                }
                if ty.as_ref().is_some_and(Ty::contains_ref)
                    || matches!(value, Expr::Borrow { .. })
                    || matches!(value, Expr::Ident(id, _) if ref_params.contains_key(id))
                {
                    errs.push(make_diag(
                        crate::catalog::DIAG_SN_MEM_01,
                        file,
                        *span,
                        fn_name,
                        format!(
                            "Second-class borrow cannot be stored in local '{name}' (SN-MEM-01)."
                        ),
                        FixKind::Mechanical,
                    ));
                }
                check_expr(
                    value,
                    file,
                    fn_name,
                    fn_ret_ty,
                    fn_ret_is_secret,
                    secrets,
                    ref_params,
                    lock_scopes,
                    loop_depth,
                    extern_effects,
                    declared_map,
                    ty_ctx,
                    locals_scope,
                    let_candidates,
                    inferred,
                    callees,
                    errs,
                );
                let binding_ty = ty
                    .as_ref()
                    .map(IrTy::from_surface)
                    .unwrap_or_else(|| infer_ir_expr_ty(value, locals_scope, ty_ctx));
                if matches!(binding_ty, IrTy::LockGuard)
                    && let Some(ls) = lock_scopes.last_mut()
                {
                    ls.insert(name.clone());
                }
                if val_is_secret {
                    secrets.insert(name.clone());
                } else if !matches!(binding_ty, IrTy::Unit) {
                    let_candidates.push((name.clone(), *span, binding_ty.clone()));
                    if let Some(scope) = locals_scope.last_mut() {
                        scope.insert(name.clone(), binding_ty);
                    }
                }
            }
            Stmt::Assign {
                name,
                fields: _,
                op: _,
                value,
                span,
            } => {
                if ref_params.get(name) == Some(&false) {
                    errs.push(make_diag(
                        crate::catalog::DIAG_SN_MEM_01,
                        file,
                        *span,
                        fn_name,
                        format!(
                            "Cannot mutate through immutable borrow '&T' parameter '{name}' (SN-MEM-01). Hint: change parameter '{name}' from '&T' to '&mut T' in the function signature."
                        ),
                        FixKind::Mechanical,
                    ));
                }
                check_expr(
                    value,
                    file,
                    fn_name,
                    fn_ret_ty,
                    fn_ret_is_secret,
                    secrets,
                    ref_params,
                    lock_scopes,
                    loop_depth,
                    extern_effects,
                    declared_map,
                    ty_ctx,
                    locals_scope,
                    let_candidates,
                    inferred,
                    callees,
                    errs,
                );
                if secrets.contains(name)
                    || expr_contains_secret(value, secrets, locals_scope, ty_ctx)
                {
                    errs.push(make_diag(
                        crate::catalog::DIAG_SN_INV_01,
                        file,
                        *span,
                        fn_name,
                        format!(
                            "Reassigning or aliasing Secret<T> variable '{name}' is forbidden (SN-INV-01)."
                        ),
                        FixKind::PqcUnsafe,
                    ));
                }
            }
            Stmt::IndexAssign {
                name,
                fields: _,
                index,
                op: _,
                value,
                span,
            } => {
                if ref_params.get(name) == Some(&false) {
                    errs.push(make_diag(
                        crate::catalog::DIAG_SN_MEM_01,
                        file,
                        *span,
                        fn_name,
                        format!(
                            "Cannot mutate through immutable borrow '&T' parameter '{name}' (SN-MEM-01). Hint: change parameter '{name}' from '&T' to '&mut T' in the function signature."
                        ),
                        FixKind::Mechanical,
                    ));
                }
                check_expr(
                    index,
                    file,
                    fn_name,
                    fn_ret_ty,
                    fn_ret_is_secret,
                    secrets,
                    ref_params,
                    lock_scopes,
                    loop_depth,
                    extern_effects,
                    declared_map,
                    ty_ctx,
                    locals_scope,
                    let_candidates,
                    inferred,
                    callees,
                    errs,
                );
                check_expr(
                    value,
                    file,
                    fn_name,
                    fn_ret_ty,
                    fn_ret_is_secret,
                    secrets,
                    ref_params,
                    lock_scopes,
                    loop_depth,
                    extern_effects,
                    declared_map,
                    ty_ctx,
                    locals_scope,
                    let_candidates,
                    inferred,
                    callees,
                    errs,
                );
                if secrets.contains(name)
                    || expr_contains_secret(index, secrets, locals_scope, ty_ctx)
                    || expr_contains_secret(value, secrets, locals_scope, ty_ctx)
                {
                    errs.push(make_diag(
                        crate::catalog::DIAG_SN_INV_01,
                        file,
                        *span,
                        fn_name,
                        format!(
                            "Indexing or assigning Secret<T> variable '{name}' or using a Secret<T> index is forbidden (SN-INV-01)."
                        ),
                        FixKind::PqcUnsafe,
                    ));
                }
            }
            Stmt::While { cond, body, span } => {
                check_expr(
                    cond,
                    file,
                    fn_name,
                    fn_ret_ty,
                    fn_ret_is_secret,
                    secrets,
                    ref_params,
                    lock_scopes,
                    loop_depth,
                    extern_effects,
                    declared_map,
                    ty_ctx,
                    locals_scope,
                    let_candidates,
                    inferred,
                    callees,
                    errs,
                );
                if expr_contains_secret(cond, secrets, locals_scope, ty_ctx) {
                    errs.push(make_diag(
                        crate::catalog::DIAG_SN_INV_01,
                        file,
                        *span,
                        fn_name,
                        "While condition cannot depend on Secret<T> (SN-INV-01).".to_owned(),
                        FixKind::PqcUnsafe,
                    ));
                }
                let mut loop_secrets = secrets.clone();
                locals_scope.push(BTreeMap::new());
                lock_scopes.push(BTreeSet::new());
                check_nested_stmts(
                    body,
                    file,
                    fn_name,
                    fn_ret_ty,
                    fn_ret_is_secret,
                    &mut loop_secrets,
                    ref_params,
                    lock_scopes,
                    loop_depth + 1,
                    extern_effects,
                    declared_map,
                    ty_ctx,
                    locals_scope,
                    let_candidates,
                    inferred,
                    callees,
                    errs,
                );
                lock_scopes.pop();
                locals_scope.pop();
            }
            Stmt::ForRange {
                var,
                start,
                end,
                body,
                span,
            } => {
                check_expr(
                    start,
                    file,
                    fn_name,
                    fn_ret_ty,
                    fn_ret_is_secret,
                    secrets,
                    ref_params,
                    lock_scopes,
                    loop_depth,
                    extern_effects,
                    declared_map,
                    ty_ctx,
                    locals_scope,
                    let_candidates,
                    inferred,
                    callees,
                    errs,
                );
                check_expr(
                    end,
                    file,
                    fn_name,
                    fn_ret_ty,
                    fn_ret_is_secret,
                    secrets,
                    ref_params,
                    lock_scopes,
                    loop_depth,
                    extern_effects,
                    declared_map,
                    ty_ctx,
                    locals_scope,
                    let_candidates,
                    inferred,
                    callees,
                    errs,
                );
                if expr_contains_secret(start, secrets, locals_scope, ty_ctx)
                    || expr_contains_secret(end, secrets, locals_scope, ty_ctx)
                {
                    errs.push(make_diag(
                        crate::catalog::DIAG_SN_INV_01,
                        file,
                        *span,
                        fn_name,
                        "For-range bounds cannot use Secret<T> (SN-INV-01).".to_owned(),
                        FixKind::PqcUnsafe,
                    ));
                }
                let (loop_ty, literal) = for_loop_var(var, start, end, body, locals_scope, ty_ctx);
                let mut loop_secrets = secrets.clone();
                loop_secrets.remove(var);
                let mut loop_scope = BTreeMap::new();
                crate::backend_common::bind_for_var(&mut loop_scope, var, loop_ty, literal);
                locals_scope.push(loop_scope);
                lock_scopes.push(BTreeSet::new());
                check_nested_stmts(
                    body,
                    file,
                    fn_name,
                    fn_ret_ty,
                    fn_ret_is_secret,
                    &mut loop_secrets,
                    ref_params,
                    lock_scopes,
                    loop_depth + 1,
                    extern_effects,
                    declared_map,
                    ty_ctx,
                    locals_scope,
                    let_candidates,
                    inferred,
                    callees,
                    errs,
                );
                lock_scopes.pop();
                locals_scope.pop();
            }
            Stmt::Return { value, span } => {
                if let Some(e) = value {
                    if !fn_ret_is_secret && expr_contains_secret(e, secrets, locals_scope, ty_ctx) {
                        errs.push(make_diag(
                            crate::catalog::DIAG_SN_INV_01,
                            file,
                            *span,
                            fn_name,
                            "Returning Secret<T> from a non-secret function is forbidden (SN-INV-01). Hint: return a non-secret value (e.g. 'Bool' from 'ct_eq(a, b)' or 'U64'/'Result') instead of returning 'Secret<T>'."
                                .to_owned(),
                            FixKind::PqcUnsafe,
                        ));
                    }
                    check_expr(
                        e,
                        file,
                        fn_name,
                        fn_ret_ty,
                        fn_ret_is_secret,
                        secrets,
                        ref_params,
                        lock_scopes,
                        loop_depth,
                        extern_effects,
                        declared_map,
                        ty_ctx,
                        locals_scope,
                        let_candidates,
                        inferred,
                        callees,
                        errs,
                    );
                }
            }
            Stmt::Break(span) | Stmt::Continue(span) => {
                if loop_depth == 0 {
                    errs.push(make_diag(
                        crate::catalog::DIAG_IR_LOOP_CTRL,
                        file,
                        *span,
                        fn_name,
                        "'break' or 'continue' used outside a loop.".to_owned(),
                        FixKind::Mechanical,
                    ));
                }
            }
            Stmt::Expr(e) => {
                check_expr(
                    e,
                    file,
                    fn_name,
                    fn_ret_ty,
                    fn_ret_is_secret,
                    secrets,
                    ref_params,
                    lock_scopes,
                    loop_depth,
                    extern_effects,
                    declared_map,
                    ty_ctx,
                    locals_scope,
                    let_candidates,
                    inferred,
                    callees,
                    errs,
                );
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn check_expr(
    expr: &Expr,
    file: &str,
    fn_name: &str,
    fn_ret_ty: &IrTy,
    fn_ret_is_secret: bool,
    secrets: &BTreeSet<String>,
    ref_params: &BTreeMap<String, bool>,
    lock_scopes: &mut Vec<BTreeSet<String>>,
    loop_depth: usize,
    extern_effects: &BTreeMap<String, EffectSet>,
    declared_map: &BTreeMap<String, EffectSet>,
    ty_ctx: &IrTypeCtx,
    locals_scope: &mut Vec<BTreeMap<String, IrTy>>,
    let_candidates: &mut Vec<(String, Span, IrTy)>,
    inferred: &mut EffectSet,
    callees: &mut Vec<String>,
    errs: &mut Vec<Diagnostic>,
) {
    match expr {
        Expr::Int(_, _) | Expr::Bool(_, _) => {}
        Expr::Str(s, span) => {
            if ty_ctx.profile.is_mcu() && s.contains("Aes256GcmSivHostOnly") {
                errs.push(make_diag(
                    crate::catalog::DIAG_PQC_PROFILE,
                    file,
                    *span,
                    fn_name,
                    "Aes256GcmSivHostOnly is forbidden on RP2350 McuRp2350 profile (G17.4)."
                        .to_owned(),
                    FixKind::PqcUnsafe,
                ));
            }
        }
        Expr::Ident(id, span) => {
            if ty_ctx.profile.is_mcu() && id.contains("Aes256GcmSivHostOnly") {
                errs.push(make_diag(
                    crate::catalog::DIAG_PQC_PROFILE,
                    file,
                    *span,
                    fn_name,
                    "Aes256GcmSivHostOnly is forbidden on RP2350 McuRp2350 profile (G17.4)."
                        .to_owned(),
                    FixKind::PqcUnsafe,
                ));
            }
        }
        Expr::Call {
            callee, args, span, ..
        } => {
            if ty_ctx.profile.is_mcu() && callee.contains("Aes256GcmSivHostOnly") {
                errs.push(make_diag(
                    crate::catalog::DIAG_PQC_PROFILE,
                    file,
                    *span,
                    fn_name,
                    "Aes256GcmSivHostOnly is forbidden on RP2350 McuRp2350 profile (G17.4)."
                        .to_owned(),
                    FixKind::PqcUnsafe,
                ));
            }
            if callee == "call_indirect" {
                errs.push(make_diag(
                    crate::catalog::DIAG_SN_IR_02,
                    file,
                    *span,
                    fn_name,
                    "Unannotated indirect call is forbidden (G11).".to_owned(),
                    FixKind::Mechanical,
                ));
            }
            if (callee == "unlock" || callee == "drop_guard")
                && let Some(Expr::Ident(guard_name, _)) = args.first()
            {
                for scope in lock_scopes.iter_mut().rev() {
                    if scope.remove(guard_name) {
                        break;
                    }
                }
            }
            callees.push(callee.clone());
            let call_eff = extern_effects
                .get(callee)
                .copied()
                .or_else(|| declared_map.get(callee).copied())
                .unwrap_or_default();
            if call_eff.has_yielding() && lock_scopes.iter().any(|s| !s.is_empty()) {
                errs.push(make_diag(
                    crate::catalog::DIAG_SN_IR_03,
                    file,
                    *span,
                    fn_name,
                    format!(
                        "Cannot call yielding function '{callee}' while holding a LockGuard (G12)."
                    ),
                    FixKind::Mechanical,
                ));
            }
            // Check arity and secret argument discipline for known signatures.
            if callee != "ct_eq"
                && callee != "unlock"
                && callee != "drop_guard"
                && let Some((sig_params, _)) = ty_ctx.fn_sigs.get(callee)
            {
                if args.len() != sig_params.len() {
                    let short_callee = callee.rsplit("__").next().unwrap_or(callee);
                    let sig = sig_params
                        .iter()
                        .map(|(ty, _)| format_ir_ty_surface(ty))
                        .collect::<Vec<_>>()
                        .join(", ");
                    let mut msg = format!(
                        "Call to '{callee}' expected {} argument(s), found {}. Expected signature: {short_callee}({sig}).",
                        sig_params.len(),
                        args.len()
                    );
                    if short_callee == "entropy_new" {
                        msg.push_str(" Hint: pass 'SiliconStepping::HostOs', or declare '@trusted_extern @no_trap extern fn rand_u64() -> U64 ! {Entropy}' for a fresh nonce.");
                    }
                    if short_callee == "slab_acquire" {
                        msg.push_str(" Hint: call 'slab_acquire(&mut pool)' with one '&mut SlabPool16' argument.");
                    }
                    if short_callee == "arena_read_byte" {
                        msg.push_str(" Hint: call 'arena_read_byte(&arena, slice, index)' with '&FrameArena256', 'ArenaSlice', and 'U32'.");
                    }
                    if short_callee == "arena_write_byte" {
                        msg.push_str(" Hint: call 'arena_write_byte(&mut arena, slice, index, value)' with '&mut FrameArena256', 'ArenaSlice', 'U32', and 'U8'.");
                    }
                    if short_callee == "arena_reset" {
                        msg.push_str(" Hint: call 'arena_reset(&mut arena)' with one '&mut FrameArena256' argument.");
                    }
                    errs.push(make_diag(
                        crate::catalog::DIAG_IR_CALL_ARITY,
                        file,
                        *span,
                        fn_name,
                        msg,
                        FixKind::Mechanical,
                    ));
                } else {
                    for (a, (_, p_is_secret)) in args.iter().zip(sig_params.iter()) {
                        if !p_is_secret && expr_contains_secret(a, secrets, locals_scope, ty_ctx) {
                            errs.push(make_diag(
                                crate::catalog::DIAG_SN_INV_01,
                                file,
                                *span,
                                fn_name,
                                format!(
                                    "Cannot pass Secret<T> to non-secret parameter of '{callee}' (SN-INV-01). Hint: mark '{callee}' with '@allow_secret' and type the parameter as 'Secret<Bytes>', or compare secrets with 'ct_eq(a, b)'."
                                ),
                                FixKind::PqcUnsafe,
                            ));
                        }
                    }
                }
            }
            // SN-MEM-01: forbid mutable aliasing across arguments of a single call.
            let mut borrow_counts: BTreeMap<&str, (usize, bool)> = BTreeMap::new();
            for a in args {
                let binfo = match a {
                    Expr::Borrow { is_mut, target, .. } => {
                        borrow_root_ident(target).map(|root| (root, *is_mut))
                    }
                    Expr::Ident(id, _) => ref_params.get(id).map(|&is_mut| (id.as_str(), is_mut)),
                    _ => None,
                };
                if let Some((root, is_mut)) = binfo {
                    let entry = borrow_counts.entry(root).or_insert((0, false));
                    entry.0 += 1;
                    entry.1 |= is_mut;
                    if call_eff.has_yielding() {
                        errs.push(make_diag(
                            crate::catalog::DIAG_SN_MEM_02,
                            file,
                            *span,
                            fn_name,
                            format!(
                                "Cannot pass borrow of '{root}' across yielding call '{callee}' (SN-MEM-02, G12). Hint: pass '{root}' by value or Handle<T>, or make '{callee}' pure ('! {{}}')."
                            ),
                            FixKind::Mechanical,
                        ));
                    }
                }
            }
            for (root, (count, any_mut)) in borrow_counts {
                if count >= 2 && any_mut {
                    errs.push(make_diag(
                        crate::catalog::DIAG_SN_MEM_01,
                        file,
                        *span,
                        fn_name,
                        format!(
                            "Mutable borrow aliases another borrow of '{root}' in the same call (SN-MEM-01)."
                        ),
                        FixKind::Mechanical,
                    ));
                }
            }
            inferred.union_with(call_eff);
            for a in args {
                check_expr(
                    a,
                    file,
                    fn_name,
                    fn_ret_ty,
                    fn_ret_is_secret,
                    secrets,
                    ref_params,
                    lock_scopes,
                    loop_depth,
                    extern_effects,
                    declared_map,
                    ty_ctx,
                    locals_scope,
                    let_candidates,
                    inferred,
                    callees,
                    errs,
                );
            }
        }
        Expr::MethodCall {
            receiver,
            method,
            args,
            span,
        } => {
            if expr_contains_secret(receiver, secrets, locals_scope, ty_ctx) {
                errs.push(make_diag(
                    crate::catalog::DIAG_SN_INV_01,
                    file,
                    *span,
                    fn_name,
                    format!("Method '{method}' is forbidden on Secret<T> (SN-INV-01)."),
                    FixKind::PqcUnsafe,
                ));
            } else {
                let rty = infer_ir_expr_ty(receiver, locals_scope, ty_ctx);
                let is_allowed_handle_method = matches!(rty, IrTy::Handle(_))
                    && matches!(method.as_str(), "index" | "generation" | "is_valid")
                    && args.is_empty();
                if !is_allowed_handle_method {
                    let rty_s = format_ir_ty_surface(&rty);
                    let hint = match &rty {
                        IrTy::Result(_, _) | IrTy::Option(_) => format!(
                            " Hint: unwrap '{rty_s}' with 'match' or '?' first; only 'Handle<T>' supports '.index()', '.generation()', and '.is_valid()'."
                        ),
                        _ => " Hint: Shulni uses free functions or 'match'; only 'Handle<T>' supports '.index()', '.generation()', and '.is_valid()'.".to_owned(),
                    };
                    errs.push(make_diag(
                        crate::catalog::DIAG_IR_BAD_METHOD,
                        file,
                        *span,
                        fn_name,
                        format!("Unsupported method call '{method}' on type {rty_s}.{hint}"),
                        FixKind::Mechanical,
                    ));
                }
            }
            check_expr(
                receiver,
                file,
                fn_name,
                fn_ret_ty,
                fn_ret_is_secret,
                secrets,
                ref_params,
                lock_scopes,
                loop_depth,
                extern_effects,
                declared_map,
                ty_ctx,
                locals_scope,
                let_candidates,
                inferred,
                callees,
                errs,
            );
            for a in args {
                check_expr(
                    a,
                    file,
                    fn_name,
                    fn_ret_ty,
                    fn_ret_is_secret,
                    secrets,
                    ref_params,
                    lock_scopes,
                    loop_depth,
                    extern_effects,
                    declared_map,
                    ty_ctx,
                    locals_scope,
                    let_candidates,
                    inferred,
                    callees,
                    errs,
                );
            }
        }
        Expr::Field { target, .. } => {
            check_expr(
                target,
                file,
                fn_name,
                fn_ret_ty,
                fn_ret_is_secret,
                secrets,
                ref_params,
                lock_scopes,
                loop_depth,
                extern_effects,
                declared_map,
                ty_ctx,
                locals_scope,
                let_candidates,
                inferred,
                callees,
                errs,
            );
        }
        Expr::Index {
            target,
            index,
            span,
        } => {
            if expr_contains_secret(target, secrets, locals_scope, ty_ctx)
                || expr_contains_secret(index, secrets, locals_scope, ty_ctx)
            {
                errs.push(make_diag(
                    crate::catalog::DIAG_SN_INV_01,
                    file,
                    *span,
                    fn_name,
                    "Indexing or slicing Secret<T> or indexing by Secret<T> is forbidden (SN-INV-01)."
                        .to_owned(),
                    FixKind::PqcUnsafe,
                ));
            }
            check_expr(
                target,
                file,
                fn_name,
                fn_ret_ty,
                fn_ret_is_secret,
                secrets,
                ref_params,
                lock_scopes,
                loop_depth,
                extern_effects,
                declared_map,
                ty_ctx,
                locals_scope,
                let_candidates,
                inferred,
                callees,
                errs,
            );
            check_expr(
                index,
                file,
                fn_name,
                fn_ret_ty,
                fn_ret_is_secret,
                secrets,
                ref_params,
                lock_scopes,
                loop_depth,
                extern_effects,
                declared_map,
                ty_ctx,
                locals_scope,
                let_candidates,
                inferred,
                callees,
                errs,
            );
        }
        Expr::ArrayLit(elems, span) => {
            for e in elems {
                if expr_contains_secret(e, secrets, locals_scope, ty_ctx) {
                    errs.push(make_diag(
                        crate::catalog::DIAG_SN_INV_01,
                        file,
                        *span,
                        fn_name,
                        "Array literal cannot store Secret<T> (SN-INV-01).".to_owned(),
                        FixKind::PqcUnsafe,
                    ));
                }
                check_expr(
                    e,
                    file,
                    fn_name,
                    fn_ret_ty,
                    fn_ret_is_secret,
                    secrets,
                    ref_params,
                    lock_scopes,
                    loop_depth,
                    extern_effects,
                    declared_map,
                    ty_ctx,
                    locals_scope,
                    let_candidates,
                    inferred,
                    callees,
                    errs,
                );
            }
        }
        Expr::ArrayRepeat { value, span, .. } => {
            if expr_contains_secret(value, secrets, locals_scope, ty_ctx) {
                errs.push(make_diag(
                    crate::catalog::DIAG_SN_INV_01,
                    file,
                    *span,
                    fn_name,
                    "Array repeat cannot store Secret<T> (SN-INV-01).".to_owned(),
                    FixKind::PqcUnsafe,
                ));
            }
            check_expr(
                value,
                file,
                fn_name,
                fn_ret_ty,
                fn_ret_is_secret,
                secrets,
                ref_params,
                lock_scopes,
                loop_depth,
                extern_effects,
                declared_map,
                ty_ctx,
                locals_scope,
                let_candidates,
                inferred,
                callees,
                errs,
            );
        }
        Expr::StructLit {
            name, fields, span, ..
        } => {
            if ty_ctx.profile.is_mcu() && name.contains("Aes256GcmSivHostOnly") {
                errs.push(make_diag(
                    crate::catalog::DIAG_PQC_PROFILE,
                    file,
                    *span,
                    fn_name,
                    "Aes256GcmSivHostOnly is forbidden on RP2350 McuRp2350 profile (G17.4)."
                        .to_owned(),
                    FixKind::PqcUnsafe,
                ));
            }
            for (_, v) in fields {
                if expr_contains_secret(v, secrets, locals_scope, ty_ctx) {
                    errs.push(make_diag(
                        crate::catalog::DIAG_SN_INV_01,
                        file,
                        *span,
                        fn_name,
                        "Struct literal field cannot store Secret<T> (SN-INV-01).".to_owned(),
                        FixKind::PqcUnsafe,
                    ));
                }
                check_expr(
                    v,
                    file,
                    fn_name,
                    fn_ret_ty,
                    fn_ret_is_secret,
                    secrets,
                    ref_params,
                    lock_scopes,
                    loop_depth,
                    extern_effects,
                    declared_map,
                    ty_ctx,
                    locals_scope,
                    let_candidates,
                    inferred,
                    callees,
                    errs,
                );
            }
        }
        Expr::Bin { op, lhs, rhs, span } => {
            if expr_contains_secret(lhs, secrets, locals_scope, ty_ctx)
                || expr_contains_secret(rhs, secrets, locals_scope, ty_ctx)
            {
                let msg = if matches!(op, BinOp::Eq | BinOp::Ne) {
                    "Equality operator on Secret<T> is forbidden; use ct_eq() instead (SN-INV-01)."
                        .to_owned()
                } else {
                    format!(
                        "Binary operator '{}' on Secret<T> is forbidden (SN-INV-01).",
                        op.as_str()
                    )
                };
                errs.push(make_diag(
                    crate::catalog::DIAG_SN_INV_01,
                    file,
                    *span,
                    fn_name,
                    msg,
                    FixKind::PqcUnsafe,
                ));
            }
            check_expr(
                lhs,
                file,
                fn_name,
                fn_ret_ty,
                fn_ret_is_secret,
                secrets,
                ref_params,
                lock_scopes,
                loop_depth,
                extern_effects,
                declared_map,
                ty_ctx,
                locals_scope,
                let_candidates,
                inferred,
                callees,
                errs,
            );
            check_expr(
                rhs,
                file,
                fn_name,
                fn_ret_ty,
                fn_ret_is_secret,
                secrets,
                ref_params,
                lock_scopes,
                loop_depth,
                extern_effects,
                declared_map,
                ty_ctx,
                locals_scope,
                let_candidates,
                inferred,
                callees,
                errs,
            );
        }
        Expr::Unary { expr, span, .. } => {
            if expr_contains_secret(expr, secrets, locals_scope, ty_ctx) {
                errs.push(make_diag(
                    crate::catalog::DIAG_SN_INV_01,
                    file,
                    *span,
                    fn_name,
                    "Unary operator on Secret<T> is forbidden (SN-INV-01).".to_owned(),
                    FixKind::PqcUnsafe,
                ));
            }
            check_expr(
                expr,
                file,
                fn_name,
                fn_ret_ty,
                fn_ret_is_secret,
                secrets,
                ref_params,
                lock_scopes,
                loop_depth,
                extern_effects,
                declared_map,
                ty_ctx,
                locals_scope,
                let_candidates,
                inferred,
                callees,
                errs,
            );
        }
        Expr::Borrow {
            is_mut,
            target,
            span,
        } => {
            if expr_contains_secret(target, secrets, locals_scope, ty_ctx) {
                errs.push(make_diag(
                    crate::catalog::DIAG_SN_INV_01,
                    file,
                    *span,
                    fn_name,
                    "Borrowing Secret<T> directly is forbidden (SN-INV-01). Hint: pass Secret<T> by value (not '&Secret<T>') to 'ct_eq(a, b)' or an '@allow_secret extern fn'.".to_owned(),
                    FixKind::PqcUnsafe,
                ));
            }
            if *is_mut
                && let Some(root) = borrow_root_ident(target)
                && ref_params.get(root) == Some(&false)
            {
                errs.push(make_diag(
                    crate::catalog::DIAG_SN_MEM_01,
                    file,
                    *span,
                    fn_name,
                    format!(
                        "Cannot take mutable borrow of immutable '&T' parameter '{root}' (SN-MEM-01). Hint: change parameter '{root}' from '&T' to '&mut T' in the function signature."
                    ),
                    FixKind::Mechanical,
                ));
            }
            check_expr(
                target,
                file,
                fn_name,
                fn_ret_ty,
                fn_ret_is_secret,
                secrets,
                ref_params,
                lock_scopes,
                loop_depth,
                extern_effects,
                declared_map,
                ty_ctx,
                locals_scope,
                let_candidates,
                inferred,
                callees,
                errs,
            );
        }
        Expr::Try(inner, span) => {
            let ity = infer_ir_expr_ty(inner, locals_scope, ty_ctx);
            match (&ity, fn_ret_ty) {
                (IrTy::Option(_), IrTy::Option(_)) | (IrTy::Result(_, _), IrTy::Result(_, _)) => {}
                (IrTy::Option(_), _) => {
                    errs.push(make_diag(
                        crate::catalog::DIAG_IR_BAD_TRY,
                        file,
                        *span,
                        fn_name,
                        format!(
                            "Operator '?' on Option<T> requires enclosing function to return Option<_>, found {}. Hint: change the return type to 'Option<...>' or handle it with 'match'.",
                            format_ir_ty_surface(fn_ret_ty)
                        ),
                        FixKind::Mechanical,
                    ));
                }
                (IrTy::Result(_, _), _) => {
                    errs.push(make_diag(
                        crate::catalog::DIAG_IR_BAD_TRY,
                        file,
                        *span,
                        fn_name,
                        format!(
                            "Operator '?' on Result<T, E> requires enclosing function to return Result<_, E>, found {}. Hint: change the return type to 'Result<..., E>' or handle it with 'match'.",
                            format_ir_ty_surface(fn_ret_ty)
                        ),
                        FixKind::Mechanical,
                    ));
                }
                other => {
                    errs.push(make_diag(
                        crate::catalog::DIAG_IR_BAD_TRY,
                        file,
                        *span,
                        fn_name,
                        format!(
                            "Operator '?' requires Option or Result, found {}. Hint: remove '?' if the expression already returns a plain value, or call a function returning Option/Result.",
                            format_ir_ty_surface(other.0)
                        ),
                        FixKind::Mechanical,
                    ));
                }
            }
            check_expr(
                inner,
                file,
                fn_name,
                fn_ret_ty,
                fn_ret_is_secret,
                secrets,
                ref_params,
                lock_scopes,
                loop_depth,
                extern_effects,
                declared_map,
                ty_ctx,
                locals_scope,
                let_candidates,
                inferred,
                callees,
                errs,
            );
        }
        Expr::If {
            cond,
            then_body,
            else_body,
            span,
        } => {
            if expr_contains_secret(cond, secrets, locals_scope, ty_ctx) {
                errs.push(make_diag(
                    crate::catalog::DIAG_SN_INV_01,
                    file,
                    *span,
                    fn_name,
                    "If condition cannot depend on Secret<T> (SN-INV-01).".to_owned(),
                    FixKind::PqcUnsafe,
                ));
            }
            check_expr(
                cond,
                file,
                fn_name,
                fn_ret_ty,
                fn_ret_is_secret,
                secrets,
                ref_params,
                lock_scopes,
                loop_depth,
                extern_effects,
                declared_map,
                ty_ctx,
                locals_scope,
                let_candidates,
                inferred,
                callees,
                errs,
            );
            let mut then_secrets = secrets.clone();
            locals_scope.push(BTreeMap::new());
            lock_scopes.push(BTreeSet::new());
            check_nested_stmts(
                then_body,
                file,
                fn_name,
                fn_ret_ty,
                fn_ret_is_secret,
                &mut then_secrets,
                ref_params,
                lock_scopes,
                loop_depth,
                extern_effects,
                declared_map,
                ty_ctx,
                locals_scope,
                let_candidates,
                inferred,
                callees,
                errs,
            );
            lock_scopes.pop();
            locals_scope.pop();
            let mut else_secrets = secrets.clone();
            locals_scope.push(BTreeMap::new());
            lock_scopes.push(BTreeSet::new());
            check_nested_stmts(
                else_body,
                file,
                fn_name,
                fn_ret_ty,
                fn_ret_is_secret,
                &mut else_secrets,
                ref_params,
                lock_scopes,
                loop_depth,
                extern_effects,
                declared_map,
                ty_ctx,
                locals_scope,
                let_candidates,
                inferred,
                callees,
                errs,
            );
            lock_scopes.pop();
            locals_scope.pop();
        }
        Expr::Loop { body, .. } => {
            let mut loop_secrets = secrets.clone();
            locals_scope.push(BTreeMap::new());
            lock_scopes.push(BTreeSet::new());
            check_nested_stmts(
                body,
                file,
                fn_name,
                fn_ret_ty,
                fn_ret_is_secret,
                &mut loop_secrets,
                ref_params,
                lock_scopes,
                loop_depth + 1,
                extern_effects,
                declared_map,
                ty_ctx,
                locals_scope,
                let_candidates,
                inferred,
                callees,
                errs,
            );
            lock_scopes.pop();
            locals_scope.pop();
        }
        Expr::Match {
            scrutinee,
            arms,
            span,
        } => {
            if expr_contains_secret(scrutinee, secrets, locals_scope, ty_ctx) {
                errs.push(make_diag(
                    crate::catalog::DIAG_SN_INV_01,
                    file,
                    *span,
                    fn_name,
                    "Match scrutinee cannot depend on Secret<T> (SN-INV-01).".to_owned(),
                    FixKind::PqcUnsafe,
                ));
            }
            let scr_ty = infer_ir_expr_ty(scrutinee, locals_scope, ty_ctx);
            check_expr(
                scrutinee,
                file,
                fn_name,
                fn_ret_ty,
                fn_ret_is_secret,
                secrets,
                ref_params,
                lock_scopes,
                loop_depth,
                extern_effects,
                declared_map,
                ty_ctx,
                locals_scope,
                let_candidates,
                inferred,
                callees,
                errs,
            );
            let mut covered_pats = BTreeSet::new();
            for arm in arms {
                if ty_ctx.profile.is_mcu() && arm.pat.contains("Aes256GcmSivHostOnly") {
                    errs.push(make_diag(
                        crate::catalog::DIAG_PQC_PROFILE,
                        file,
                        *span,
                        fn_name,
                        "Aes256GcmSivHostOnly is forbidden on RP2350 McuRp2350 profile (G17.4)."
                            .to_owned(),
                        FixKind::PqcUnsafe,
                    ));
                }
                covered_pats.insert(arm.pat.as_str());
                let mut arm_scope = BTreeMap::new();
                if let Some(binding) = &arm.binding {
                    let b_ty = arm_binding_ty(&scr_ty, &arm.pat, ty_ctx);
                    arm_scope.insert(binding.clone(), b_ty);
                }
                locals_scope.push(arm_scope);
                lock_scopes.push(BTreeSet::new());
                check_expr(
                    &arm.expr,
                    file,
                    fn_name,
                    fn_ret_ty,
                    fn_ret_is_secret,
                    secrets,
                    ref_params,
                    lock_scopes,
                    loop_depth,
                    extern_effects,
                    declared_map,
                    ty_ctx,
                    locals_scope,
                    let_candidates,
                    inferred,
                    callees,
                    errs,
                );
                lock_scopes.pop();
                locals_scope.pop();
            }
            if !covered_pats.contains("_") {
                match &scr_ty {
                    IrTy::Option(_) => {
                        if !covered_pats.contains("Some") || !covered_pats.contains("None") {
                            errs.push(make_diag(
                                crate::catalog::DIAG_IR_MATCH_EXHAUSTIVE,
                                file,
                                *span,
                                fn_name,
                                "Non-exhaustive match on Option<T>; cover Some, None, or '_'."
                                    .to_owned(),
                                FixKind::Mechanical,
                            ));
                        }
                    }
                    IrTy::Result(_, _) => {
                        if !covered_pats.contains("Ok") || !covered_pats.contains("Err") {
                            errs.push(make_diag(
                                crate::catalog::DIAG_IR_MATCH_EXHAUSTIVE,
                                file,
                                *span,
                                fn_name,
                                "Non-exhaustive match on Result<T, E>; cover Ok, Err, or '_'."
                                    .to_owned(),
                                FixKind::Mechanical,
                            ));
                        }
                    }
                    IrTy::Named(en_name) => {
                        if let Some(variants) = ty_ctx.enum_variants.get(en_name) {
                            let missing: Vec<&str> = variants
                                .iter()
                                .map(String::as_str)
                                .filter(|v| !covered_pats.contains(*v))
                                .collect();
                            if !missing.is_empty() {
                                errs.push(make_diag(
                                    crate::catalog::DIAG_IR_MATCH_EXHAUSTIVE,
                                    file,
                                    *span,
                                    fn_name,
                                    format!(
                                        "Non-exhaustive match on enum '{en_name}'; missing: {}.",
                                        missing.join(", ")
                                    ),
                                    FixKind::Mechanical,
                                ));
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
    }
}

fn expr_references_secret(
    expr: &Expr,
    secrets: &BTreeSet<String>,
    locals_scope: &[BTreeMap<String, IrTy>],
    ty_ctx: &IrTypeCtx,
) -> bool {
    expr_contains_secret_inner(expr, secrets, locals_scope, ty_ctx, false)
}

fn expr_contains_secret(
    expr: &Expr,
    secrets: &BTreeSet<String>,
    locals_scope: &[BTreeMap<String, IrTy>],
    ty_ctx: &IrTypeCtx,
) -> bool {
    expr_contains_secret_inner(expr, secrets, locals_scope, ty_ctx, true)
}

fn expr_contains_secret_inner(
    expr: &Expr,
    secrets: &BTreeSet<String>,
    locals_scope: &[BTreeMap<String, IrTy>],
    ty_ctx: &IrTypeCtx,
    allow_ct_eq: bool,
) -> bool {
    match expr {
        Expr::Int(_, _) | Expr::Bool(_, _) | Expr::Str(_, _) => false,
        Expr::Ident(n, _) => {
            secrets.contains(n)
                || matches!(lookup_local_ty(locals_scope, n), Some(IrTy::SecretHandle))
        }
        Expr::Call { callee, args, .. } => {
            if allow_ct_eq {
                if callee == "ct_eq" || ty_ctx.allow_secret_externs.contains(callee) {
                    return false;
                }
                if let Some(&ret_is_secret) = ty_ctx.fn_ret_is_secret.get(callee) {
                    return ret_is_secret;
                }
                if ty_ctx.extern_ret_is_secret.contains(callee) {
                    return true;
                }
            } else if ty_ctx
                .fn_ret_is_secret
                .get(callee)
                .copied()
                .unwrap_or(false)
                || ty_ctx.extern_ret_is_secret.contains(callee)
            {
                return true;
            }
            if matches!(
                ty_ctx.fn_sigs.get(callee).map(|(_, r)| r),
                Some(IrTy::SecretHandle)
            ) {
                return true;
            }
            args.iter()
                .any(|a| expr_contains_secret_inner(a, secrets, locals_scope, ty_ctx, allow_ct_eq))
        }
        Expr::MethodCall { receiver, args, .. } => {
            expr_contains_secret_inner(receiver, secrets, locals_scope, ty_ctx, allow_ct_eq)
                || args.iter().any(|a| {
                    expr_contains_secret_inner(a, secrets, locals_scope, ty_ctx, allow_ct_eq)
                })
        }
        Expr::Field { target, .. } => {
            expr_contains_secret_inner(target, secrets, locals_scope, ty_ctx, allow_ct_eq)
        }
        Expr::Index { target, index, .. } => {
            expr_contains_secret_inner(target, secrets, locals_scope, ty_ctx, allow_ct_eq)
                || expr_contains_secret_inner(index, secrets, locals_scope, ty_ctx, allow_ct_eq)
        }
        Expr::ArrayLit(elems, _) => elems
            .iter()
            .any(|e| expr_contains_secret_inner(e, secrets, locals_scope, ty_ctx, allow_ct_eq)),
        Expr::ArrayRepeat { value, .. } => {
            expr_contains_secret_inner(value, secrets, locals_scope, ty_ctx, allow_ct_eq)
        }
        Expr::StructLit { fields, .. } => fields.iter().any(|(_, v)| {
            expr_contains_secret_inner(v, secrets, locals_scope, ty_ctx, allow_ct_eq)
        }),
        Expr::Bin { lhs, rhs, .. } => {
            expr_contains_secret_inner(lhs, secrets, locals_scope, ty_ctx, allow_ct_eq)
                || expr_contains_secret_inner(rhs, secrets, locals_scope, ty_ctx, allow_ct_eq)
        }
        Expr::Unary { expr, .. } | Expr::Borrow { target: expr, .. } | Expr::Try(expr, _) => {
            expr_contains_secret_inner(expr, secrets, locals_scope, ty_ctx, allow_ct_eq)
        }
        Expr::If {
            cond,
            then_body,
            else_body,
            ..
        } => {
            expr_contains_secret_inner(cond, secrets, locals_scope, ty_ctx, allow_ct_eq)
                || stmts_contain_secret_inner(then_body, secrets, locals_scope, ty_ctx, allow_ct_eq)
                || stmts_contain_secret_inner(else_body, secrets, locals_scope, ty_ctx, allow_ct_eq)
        }
        Expr::Loop { body, .. } => {
            stmts_contain_secret_inner(body, secrets, locals_scope, ty_ctx, allow_ct_eq)
        }
        Expr::Match {
            scrutinee, arms, ..
        } => {
            expr_contains_secret_inner(scrutinee, secrets, locals_scope, ty_ctx, allow_ct_eq)
                || arms.iter().any(|a| {
                    expr_contains_secret_inner(&a.expr, secrets, locals_scope, ty_ctx, allow_ct_eq)
                })
        }
    }
}

fn stmts_contain_secret_inner(
    stmts: &[Stmt],
    secrets: &BTreeSet<String>,
    locals_scope: &[BTreeMap<String, IrTy>],
    ty_ctx: &IrTypeCtx,
    allow_ct_eq: bool,
) -> bool {
    for st in stmts {
        let hit = match st {
            Stmt::Let { value, .. } | Stmt::Assign { value, .. } => {
                expr_contains_secret_inner(value, secrets, locals_scope, ty_ctx, allow_ct_eq)
            }
            Stmt::IndexAssign { index, value, .. } => {
                expr_contains_secret_inner(index, secrets, locals_scope, ty_ctx, allow_ct_eq)
                    || expr_contains_secret_inner(value, secrets, locals_scope, ty_ctx, allow_ct_eq)
            }
            Stmt::While { cond, body, .. } => {
                expr_contains_secret_inner(cond, secrets, locals_scope, ty_ctx, allow_ct_eq)
                    || stmts_contain_secret_inner(body, secrets, locals_scope, ty_ctx, allow_ct_eq)
            }
            Stmt::ForRange {
                start, end, body, ..
            } => {
                expr_contains_secret_inner(start, secrets, locals_scope, ty_ctx, allow_ct_eq)
                    || expr_contains_secret_inner(end, secrets, locals_scope, ty_ctx, allow_ct_eq)
                    || stmts_contain_secret_inner(body, secrets, locals_scope, ty_ctx, allow_ct_eq)
            }
            Stmt::Return { value, .. } => value.as_ref().is_some_and(|e| {
                expr_contains_secret_inner(e, secrets, locals_scope, ty_ctx, allow_ct_eq)
            }),
            Stmt::Break(_) | Stmt::Continue(_) => false,
            Stmt::Expr(e) => {
                expr_contains_secret_inner(e, secrets, locals_scope, ty_ctx, allow_ct_eq)
            }
        };
        if hit {
            return true;
        }
    }
    false
}

fn collect_known_types(module: &Module) -> BTreeSet<String> {
    let mut set = BTreeSet::new();
    for builtin in [
        "Unit",
        "Bool",
        "U8",
        "U16",
        "U32",
        "U64",
        "I8",
        "I16",
        "I32",
        "I64",
        "F32",
        "F64",
        "Str",
        "Bytes",
        "Secret",
        "Untrusted",
        "UntrustedInput",
        "LockGuard",
        "Handle",
        "Option",
        "Result",
        "SlabPool",
        "FrameArena",
        "ArenaSlice",
    ] {
        set.insert(builtin.to_owned());
    }
    for s in &module.structs {
        set.insert(s.name.clone());
    }
    for en in &module.enums {
        set.insert(en.name.clone());
    }
    for iface in &module.interfaces {
        set.insert(iface.name.clone());
    }
    set
}

fn format_ir_ty_surface(ty: &IrTy) -> String {
    match ty {
        IrTy::Unit => "Unit".to_owned(),
        IrTy::Bool => "Bool".to_owned(),
        IrTy::U8 => "U8".to_owned(),
        IrTy::U16 => "U16".to_owned(),
        IrTy::U32 => "U32".to_owned(),
        IrTy::U64 => "U64".to_owned(),
        IrTy::I8 => "I8".to_owned(),
        IrTy::I16 => "I16".to_owned(),
        IrTy::I32 => "I32".to_owned(),
        IrTy::I64 => "I64".to_owned(),
        IrTy::F32 => "F32".to_owned(),
        IrTy::F64 => "F64".to_owned(),
        IrTy::Str => "Str".to_owned(),
        IrTy::Bytes => "Bytes".to_owned(),
        IrTy::SecretHandle => "Secret".to_owned(),
        IrTy::LockGuard => "LockGuard".to_owned(),
        IrTy::Handle(inner) => format!("Handle<{}>", format_ir_ty_surface(inner)),
        IrTy::Ref {
            is_mut: true,
            inner,
        } => format!("&mut {}", format_ir_ty_surface(inner)),
        IrTy::Ref {
            is_mut: false,
            inner,
        } => format!("&{}", format_ir_ty_surface(inner)),
        IrTy::Option(inner) => format!("Option<{}>", format_ir_ty_surface(inner)),
        IrTy::Result(ok, err) => format!(
            "Result<{}, {}>",
            format_ir_ty_surface(ok),
            format_ir_ty_surface(err)
        ),
        IrTy::Array(inner, n) => format!("[{}; {n}]", format_ir_ty_surface(inner)),
        IrTy::Named(n) => n.rsplit("__").next().unwrap_or(n).to_owned(),
    }
}

fn check_ty_known(
    ty: &Ty,
    known: &BTreeSet<String>,
    file: &str,
    span: Span,
    fn_name: &str,
    errs: &mut Vec<Diagnostic>,
) {
    match ty {
        Ty::Named(n) => {
            if !known.contains(n) {
                let msg = match crate::guide::suggest_unknown_type_hint(n) {
                    Some(hint) => format!("Unknown type '{n}'. {hint}"),
                    None => format!(
                        "Unknown type '{n}'. Hint: declare a local struct/enum '{n}' or use a Shulni primitive ('U32', 'U64', 'Bool')."
                    ),
                };
                errs.push(make_diag(
                    crate::catalog::DIAG_IR_UNKNOWN_TYPE,
                    file,
                    span,
                    fn_name,
                    msg,
                    FixKind::Mechanical,
                ));
            }
        }
        Ty::Generic(n, args) => {
            if !known.contains(n) {
                let msg = match crate::guide::suggest_unknown_type_hint(n) {
                    Some(hint) => format!("Unknown generic type '{n}'. {hint}"),
                    None => format!("Unknown generic type '{n}'."),
                };
                errs.push(make_diag(
                    crate::catalog::DIAG_IR_UNKNOWN_TYPE,
                    file,
                    span,
                    fn_name,
                    msg,
                    FixKind::Mechanical,
                ));
            }
            // Secret<T> inner type parameter is opaque (e.g. Secret<Seed32>).
            if n != "Secret" {
                for a in args {
                    check_ty_known(a, known, file, span, fn_name, errs);
                }
            }
        }
        Ty::Array(inner, _) | Ty::ArrayParam(inner, _) | Ty::Ref { inner, .. } => {
            check_ty_known(inner, known, file, span, fn_name, errs);
        }
        Ty::ConstInt(_) => {}
    }
}

fn ty_mentions_host_only_suite(ty: &Ty) -> bool {
    match ty {
        Ty::Named(n) => n.contains("Aes256GcmSivHostOnly"),
        Ty::Generic(n, args) => {
            n.contains("Aes256GcmSivHostOnly") || args.iter().any(ty_mentions_host_only_suite)
        }
        Ty::Array(inner, _) | Ty::ArrayParam(inner, _) | Ty::Ref { inner, .. } => {
            ty_mentions_host_only_suite(inner)
        }
        Ty::ConstInt(_) => false,
    }
}

fn expr_mentions_host_only_suite(expr: &Expr) -> bool {
    match expr {
        Expr::Int(_, _) | Expr::Bool(_, _) => false,
        Expr::Str(s, _) | Expr::Ident(s, _) => s.contains("Aes256GcmSivHostOnly"),
        Expr::Call { callee, args, .. } => {
            callee.contains("Aes256GcmSivHostOnly")
                || args.iter().any(expr_mentions_host_only_suite)
        }
        Expr::MethodCall { receiver, args, .. } => {
            expr_mentions_host_only_suite(receiver)
                || args.iter().any(expr_mentions_host_only_suite)
        }
        Expr::Field { target, .. } => expr_mentions_host_only_suite(target),
        Expr::Index { target, index, .. } => {
            expr_mentions_host_only_suite(target) || expr_mentions_host_only_suite(index)
        }
        Expr::ArrayLit(elems, _) => elems.iter().any(expr_mentions_host_only_suite),
        Expr::ArrayRepeat { value, .. } => expr_mentions_host_only_suite(value),
        Expr::StructLit { name, fields, .. } => {
            name.contains("Aes256GcmSivHostOnly")
                || fields.iter().any(|(_, v)| expr_mentions_host_only_suite(v))
        }
        Expr::Bin { lhs, rhs, .. } => {
            expr_mentions_host_only_suite(lhs) || expr_mentions_host_only_suite(rhs)
        }
        Expr::Unary { expr, .. } | Expr::Borrow { target: expr, .. } | Expr::Try(expr, _) => {
            expr_mentions_host_only_suite(expr)
        }
        Expr::If {
            cond,
            then_body,
            else_body,
            ..
        } => {
            expr_mentions_host_only_suite(cond)
                || stmts_mention_host_only_suite(then_body)
                || stmts_mention_host_only_suite(else_body)
        }
        Expr::Loop { body, .. } => stmts_mention_host_only_suite(body),
        Expr::Match {
            scrutinee, arms, ..
        } => {
            expr_mentions_host_only_suite(scrutinee)
                || arms.iter().any(|a| {
                    a.pat.contains("Aes256GcmSivHostOnly") || expr_mentions_host_only_suite(&a.expr)
                })
        }
    }
}

fn stmts_mention_host_only_suite(stmts: &[Stmt]) -> bool {
    stmts.iter().any(|st| match st {
        Stmt::Let { value, .. } | Stmt::Assign { value, .. } => {
            expr_mentions_host_only_suite(value)
        }
        Stmt::IndexAssign { index, value, .. } => {
            expr_mentions_host_only_suite(index) || expr_mentions_host_only_suite(value)
        }
        Stmt::While { cond, body, .. } => {
            expr_mentions_host_only_suite(cond) || stmts_mention_host_only_suite(body)
        }
        Stmt::ForRange {
            start, end, body, ..
        } => {
            expr_mentions_host_only_suite(start)
                || expr_mentions_host_only_suite(end)
                || stmts_mention_host_only_suite(body)
        }
        Stmt::Return { value, .. } => value.as_ref().is_some_and(expr_mentions_host_only_suite),
        Stmt::Break(_) | Stmt::Continue(_) => false,
        Stmt::Expr(e) => expr_mentions_host_only_suite(e),
    })
}

fn collect_ir_named_types(ty: &IrTy, out: &mut BTreeSet<String>) {
    match ty {
        IrTy::Named(n) => {
            out.insert(n.clone());
        }
        IrTy::Handle(inner)
        | IrTy::Ref { inner, .. }
        | IrTy::Option(inner)
        | IrTy::Array(inner, _) => collect_ir_named_types(inner, out),
        IrTy::Result(ok, err) => {
            collect_ir_named_types(ok, out);
            collect_ir_named_types(err, out);
        }
        _ => {}
    }
}

fn collect_ty_named_types(ty: &Ty, out: &mut BTreeSet<String>) {
    match ty {
        Ty::Named(n) => {
            out.insert(n.clone());
        }
        Ty::Generic(n, args) => {
            out.insert(n.clone());
            for a in args {
                collect_ty_named_types(a, out);
            }
        }
        Ty::Array(inner, _) | Ty::ArrayParam(inner, _) | Ty::Ref { inner, .. } => {
            collect_ty_named_types(inner, out)
        }
        Ty::ConstInt(_) => {}
    }
}

fn collect_expr_named_types(expr: &Expr, out: &mut BTreeSet<String>) {
    match expr {
        Expr::Int(_, _) | Expr::Bool(_, _) | Expr::Str(_, _) | Expr::Ident(_, _) => {}
        Expr::Call {
            type_args, args, ..
        } => {
            for ta in type_args {
                collect_ty_named_types(ta, out);
            }
            for a in args {
                collect_expr_named_types(a, out);
            }
        }
        Expr::MethodCall { receiver, args, .. } => {
            collect_expr_named_types(receiver, out);
            for a in args {
                collect_expr_named_types(a, out);
            }
        }
        Expr::Field { target, .. } => collect_expr_named_types(target, out),
        Expr::Index { target, index, .. } => {
            collect_expr_named_types(target, out);
            collect_expr_named_types(index, out);
        }
        Expr::ArrayLit(elems, _) => {
            for e in elems {
                collect_expr_named_types(e, out);
            }
        }
        Expr::ArrayRepeat { value, .. } => collect_expr_named_types(value, out),
        Expr::StructLit {
            name,
            type_args,
            fields,
            ..
        } => {
            out.insert(name.clone());
            for ta in type_args {
                collect_ty_named_types(ta, out);
            }
            for (_, v) in fields {
                collect_expr_named_types(v, out);
            }
        }
        Expr::Bin { lhs, rhs, .. } => {
            collect_expr_named_types(lhs, out);
            collect_expr_named_types(rhs, out);
        }
        Expr::Unary { expr, .. } | Expr::Borrow { target: expr, .. } | Expr::Try(expr, _) => {
            collect_expr_named_types(expr, out);
        }
        Expr::If {
            cond,
            then_body,
            else_body,
            ..
        } => {
            collect_expr_named_types(cond, out);
            collect_stmts_named_types(then_body, out);
            collect_stmts_named_types(else_body, out);
        }
        Expr::Loop { body, .. } => collect_stmts_named_types(body, out),
        Expr::Match {
            scrutinee, arms, ..
        } => {
            collect_expr_named_types(scrutinee, out);
            for arm in arms {
                collect_expr_named_types(&arm.expr, out);
            }
        }
    }
}

fn collect_stmts_named_types(stmts: &[Stmt], out: &mut BTreeSet<String>) {
    for st in stmts {
        match st {
            Stmt::Let { ty, value, .. } => {
                if let Some(t) = ty {
                    collect_ty_named_types(t, out);
                }
                collect_expr_named_types(value, out);
            }
            Stmt::Assign { value, .. } => collect_expr_named_types(value, out),
            Stmt::IndexAssign { index, value, .. } => {
                collect_expr_named_types(index, out);
                collect_expr_named_types(value, out);
            }
            Stmt::While { cond, body, .. } => {
                collect_expr_named_types(cond, out);
                collect_stmts_named_types(body, out);
            }
            Stmt::ForRange {
                start, end, body, ..
            } => {
                collect_expr_named_types(start, out);
                collect_expr_named_types(end, out);
                collect_stmts_named_types(body, out);
            }
            Stmt::Return { value, .. } => {
                if let Some(v) = value {
                    collect_expr_named_types(v, out);
                }
            }
            Stmt::Break(_) | Stmt::Continue(_) => {}
            Stmt::Expr(e) => collect_expr_named_types(e, out),
        }
    }
}

fn canonical_ty(ty: &Ty, out: &mut String) {
    match ty {
        Ty::Named(n) => {
            out.push_str("N:");
            out.push_str(n);
        }
        Ty::Generic(n, args) => {
            out.push_str("G:");
            out.push_str(n);
            out.push('<');
            for (i, a) in args.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                canonical_ty(a, out);
            }
            out.push('>');
        }
        Ty::Array(inner, len) => {
            out.push('[');
            canonical_ty(inner, out);
            out.push(';');
            out.push_str(&len.to_string());
            out.push(']');
        }
        Ty::ArrayParam(inner, param) => {
            out.push('[');
            canonical_ty(inner, out);
            out.push(';');
            out.push_str(param);
            out.push(']');
        }
        Ty::ConstInt(n) => {
            out.push_str("C:");
            out.push_str(&n.to_string());
        }
        Ty::Ref { is_mut, inner } => {
            out.push_str(if *is_mut { "&mut " } else { "&" });
            canonical_ty(inner, out);
        }
    }
}

fn canonical_expr(expr: &Expr, out: &mut String) {
    match expr {
        Expr::Int(v, _) => {
            out.push_str("int:");
            out.push_str(&v.to_string());
        }
        Expr::Bool(b, _) => {
            out.push_str(if *b { "bool:1" } else { "bool:0" });
        }
        Expr::Str(s, _) => {
            out.push_str("str:");
            out.push_str(&s.len().to_string());
            out.push(':');
            out.push_str(s);
        }
        Expr::Ident(n, _) => {
            out.push_str("id:");
            out.push_str(n);
        }
        Expr::Call {
            callee,
            type_args,
            args,
            ..
        } => {
            out.push_str("call:");
            out.push_str(callee);
            out.push('<');
            for (i, ta) in type_args.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                canonical_ty(ta, out);
            }
            out.push_str(">(");
            for (i, a) in args.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                canonical_expr(a, out);
            }
            out.push(')');
        }
        Expr::MethodCall {
            receiver,
            method,
            args,
            ..
        } => {
            out.push_str("mcall:(");
            canonical_expr(receiver, out);
            out.push_str(").");
            out.push_str(method);
            out.push('(');
            for (i, a) in args.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                canonical_expr(a, out);
            }
            out.push(')');
        }
        Expr::Field { target, name, .. } => {
            out.push_str("fld:(");
            canonical_expr(target, out);
            out.push_str(").");
            out.push_str(name);
        }
        Expr::Index { target, index, .. } => {
            out.push_str("idx:(");
            canonical_expr(target, out);
            out.push_str(")[");
            canonical_expr(index, out);
            out.push(']');
        }
        Expr::ArrayLit(elems, _) => {
            out.push_str("arr:[");
            for (i, e) in elems.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                canonical_expr(e, out);
            }
            out.push(']');
        }
        Expr::ArrayRepeat {
            value,
            len,
            len_param,
            ..
        } => {
            out.push_str("arrr:[");
            canonical_expr(value, out);
            out.push(';');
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
            out.push_str("slit:");
            out.push_str(name);
            out.push('<');
            for (i, ta) in type_args.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                canonical_ty(ta, out);
            }
            out.push_str(">{");
            for (i, (fnm, fv)) in fields.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(fnm);
                out.push('=');
                canonical_expr(fv, out);
            }
            out.push('}');
        }
        Expr::Bin { op, lhs, rhs, .. } => {
            out.push_str("bin:");
            out.push_str(op.as_str());
            out.push('(');
            canonical_expr(lhs, out);
            out.push(',');
            canonical_expr(rhs, out);
            out.push(')');
        }
        Expr::Unary { op, expr, .. } => {
            out.push_str("un:");
            out.push_str(op.as_str());
            out.push('(');
            canonical_expr(expr, out);
            out.push(')');
        }
        Expr::Borrow { is_mut, target, .. } => {
            out.push_str(if *is_mut { "bmut:" } else { "bimm:" });
            canonical_expr(target, out);
        }
        Expr::Try(inner, _) => {
            out.push_str("try:(");
            canonical_expr(inner, out);
            out.push(')');
        }
        Expr::If {
            cond,
            then_body,
            else_body,
            ..
        } => {
            out.push_str("if:(");
            canonical_expr(cond, out);
            out.push_str("){");
            canonical_stmts_into(then_body, out);
            out.push_str("}{");
            canonical_stmts_into(else_body, out);
            out.push('}');
        }
        Expr::Loop { body, .. } => {
            out.push_str("loop:{");
            canonical_stmts_into(body, out);
            out.push('}');
        }
        Expr::Match {
            scrutinee, arms, ..
        } => {
            out.push_str("match:(");
            canonical_expr(scrutinee, out);
            out.push_str("){");
            for (i, arm) in arms.iter().enumerate() {
                if i > 0 {
                    out.push(';');
                }
                out.push_str(&arm.pat);
                if let Some(b) = &arm.binding {
                    out.push('(');
                    out.push_str(b);
                    out.push(')');
                }
                out.push_str("=>");
                canonical_expr(&arm.expr, out);
            }
            out.push('}');
        }
    }
}

fn canonical_stmts_into(stmts: &[Stmt], out: &mut String) {
    for (i, st) in stmts.iter().enumerate() {
        if i > 0 {
            out.push(';');
        }
        match st {
            Stmt::Let {
                name, ty, value, ..
            } => {
                out.push_str("let:");
                out.push_str(name);
                if let Some(t) = ty {
                    out.push(':');
                    canonical_ty(t, out);
                }
                out.push('=');
                canonical_expr(value, out);
            }
            Stmt::Assign {
                name,
                fields,
                op,
                value,
                ..
            } => {
                out.push_str("asg:");
                out.push_str(name);
                for f in fields {
                    out.push('.');
                    out.push_str(f);
                }
                out.push_str(op.as_str());
                canonical_expr(value, out);
            }
            Stmt::IndexAssign {
                name,
                fields,
                index,
                op,
                value,
                ..
            } => {
                out.push_str("iasg:");
                out.push_str(name);
                for f in fields {
                    out.push('.');
                    out.push_str(f);
                }
                out.push('[');
                canonical_expr(index, out);
                out.push(']');
                out.push_str(op.as_str());
                canonical_expr(value, out);
            }
            Stmt::While { cond, body, .. } => {
                out.push_str("while:(");
                canonical_expr(cond, out);
                out.push_str("){");
                canonical_stmts_into(body, out);
                out.push('}');
            }
            Stmt::ForRange {
                var,
                start,
                end,
                body,
                ..
            } => {
                out.push_str("for:");
                out.push_str(var);
                out.push('=');
                canonical_expr(start, out);
                out.push_str("..");
                canonical_expr(end, out);
                out.push('{');
                canonical_stmts_into(body, out);
                out.push('}');
            }
            Stmt::Return { value, .. } => {
                out.push_str("ret:");
                if let Some(v) = value {
                    canonical_expr(v, out);
                }
            }
            Stmt::Break(_) => out.push_str("brk"),
            Stmt::Continue(_) => out.push_str("cnt"),
            Stmt::Expr(e) => {
                out.push_str("expr:");
                canonical_expr(e, out);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn validate_contract_ir_expr(
    expr: &Expr,
    is_ensures: bool,
    file: &str,
    fn_name: &str,
    ret_ty: &IrTy,
    ret_contains_secret: bool,
    locals_scope: &[BTreeMap<String, IrTy>],
    ty_ctx: &IrTypeCtx,
    errs: &mut Vec<Diagnostic>,
) {
    let sub_ty = infer_ir_expr_ty(expr, locals_scope, ty_ctx);
    if is_ir_float(&sub_ty) {
        errs.push(make_diag(
            crate::catalog::DIAG_CONTRACT_UNSUPPORTED_EXPR,
            file,
            expr.span(),
            fn_name,
            "Floating-point types F32/F64 are forbidden in contract predicates.".to_owned(),
            FixKind::Mechanical,
        ));
    }
    match expr {
        Expr::Int(_, _) | Expr::Bool(_, _) | Expr::Str(_, _) => {}
        Expr::Ident(id, sp) => {
            if id == "result" {
                if !is_ensures {
                    errs.push(make_diag(
                        crate::catalog::DIAG_CONTRACT_UNBOUND_IDENT,
                        file,
                        *sp,
                        fn_name,
                        "'result' is only bound inside ensures clauses.".to_owned(),
                        FixKind::Mechanical,
                    ));
                } else if matches!(ret_ty, IrTy::Unit) {
                    errs.push(make_diag(
                        crate::catalog::DIAG_CONTRACT_UNIT_RESULT,
                        file,
                        *sp,
                        fn_name,
                        "'result' cannot be used in ensures on a Unit-returning function."
                            .to_owned(),
                        FixKind::Mechanical,
                    ));
                } else if matches!(ret_ty, IrTy::SecretHandle) || ret_contains_secret {
                    errs.push(make_diag(
                        crate::catalog::DIAG_SN_INV_01,
                        file,
                        *sp,
                        fn_name,
                        "Contract predicate cannot inspect Secret<T> return value (SN-INV-01)."
                            .to_owned(),
                        FixKind::PqcUnsafe,
                    ));
                }
            } else {
                let is_enum_variant = ty_ctx
                    .enum_variants
                    .values()
                    .any(|vs| vs.iter().any(|v| v == id))
                    || id.split_once("::").is_some_and(|(en, var)| {
                        ty_ctx
                            .enum_variants
                            .get(en)
                            .is_some_and(|vs| vs.iter().any(|v| v == var))
                    });
                let resolved = lookup_local_ty(locals_scope, id).is_some()
                    || ty_ctx.consts_ty.contains_key(id)
                    || ty_ctx.tagged_variants.contains_key(id)
                    || is_enum_variant;
                if !resolved {
                    let msg = if id == "nonce" {
                        "Unbound identifier 'nonce' in contract predicate. Hint: bind 'nonce' with 'let nonce = ...' or drop the contract; an Entropy nonce can return 'rand_u64()'."
                            .to_owned()
                    } else {
                        match crate::guide::suggest_unknown_ident_hint(id) {
                            Some(hint) => {
                                format!("Unbound identifier '{id}' in contract predicate. {hint}")
                            }
                            None => format!("Unbound identifier '{id}' in contract predicate."),
                        }
                    };
                    errs.push(make_diag(
                        crate::catalog::DIAG_CONTRACT_UNBOUND_IDENT,
                        file,
                        *sp,
                        fn_name,
                        msg,
                        FixKind::Mechanical,
                    ));
                }
            }
        }
        Expr::Field { target, .. } => {
            validate_contract_ir_expr(
                target,
                is_ensures,
                file,
                fn_name,
                ret_ty,
                ret_contains_secret,
                locals_scope,
                ty_ctx,
                errs,
            );
        }
        Expr::Index { target, index, .. } => {
            validate_contract_ir_expr(
                target,
                is_ensures,
                file,
                fn_name,
                ret_ty,
                ret_contains_secret,
                locals_scope,
                ty_ctx,
                errs,
            );
            validate_contract_ir_expr(
                index,
                is_ensures,
                file,
                fn_name,
                ret_ty,
                ret_contains_secret,
                locals_scope,
                ty_ctx,
                errs,
            );
        }
        Expr::Bin { lhs, rhs, .. } => {
            validate_contract_ir_expr(
                lhs,
                is_ensures,
                file,
                fn_name,
                ret_ty,
                ret_contains_secret,
                locals_scope,
                ty_ctx,
                errs,
            );
            validate_contract_ir_expr(
                rhs,
                is_ensures,
                file,
                fn_name,
                ret_ty,
                ret_contains_secret,
                locals_scope,
                ty_ctx,
                errs,
            );
        }
        Expr::Unary { expr: inner, .. } => {
            validate_contract_ir_expr(
                inner,
                is_ensures,
                file,
                fn_name,
                ret_ty,
                ret_contains_secret,
                locals_scope,
                ty_ctx,
                errs,
            );
        }
        Expr::Call { callee, span, .. } if callee == "ct_eq" => {
            errs.push(make_diag(
                crate::catalog::DIAG_SN_INV_01,
                file,
                *span,
                fn_name,
                "Contract predicate cannot call ct_eq or inspect Secret<T> (SN-INV-01).".to_owned(),
                FixKind::PqcUnsafe,
            ));
        }
        Expr::Call { span, .. } | Expr::MethodCall { span, .. } => {
            errs.push(make_diag(
                crate::catalog::DIAG_CONTRACT_IMPURE,
                file,
                *span,
                fn_name,
                "Contract predicate cannot call functions or methods; only pure expressions are allowed."
                    .to_owned(),
                FixKind::Mechanical,
            ));
        }
        Expr::If { span, .. }
        | Expr::Match { span, .. }
        | Expr::Loop { span, .. }
        | Expr::Borrow { span, .. }
        | Expr::Try(_, span)
        | Expr::StructLit { span, .. }
        | Expr::ArrayLit(_, span)
        | Expr::ArrayRepeat { span, .. } => {
            errs.push(make_diag(
                crate::catalog::DIAG_CONTRACT_UNSUPPORTED_EXPR,
                file,
                *span,
                fn_name,
                "Unsupported expression form in contract predicate.".to_owned(),
                FixKind::Mechanical,
            ));
        }
    }
}

fn contract_expr_mentions_secret_param(
    expr: &Expr,
    params: &[Param],
    ret_contains_secret: bool,
    is_ensures: bool,
) -> bool {
    match expr {
        Expr::Int(_, _) | Expr::Bool(_, _) | Expr::Str(_, _) => false,
        Expr::Ident(id, _) => {
            if is_ensures && id == "result" {
                return ret_contains_secret;
            }
            params
                .iter()
                .find(|p| p.name == *id)
                .is_some_and(|p| p.ty.contains_secret())
        }
        Expr::Field { target, .. } | Expr::Unary { expr: target, .. } => {
            contract_expr_mentions_secret_param(target, params, ret_contains_secret, is_ensures)
        }
        Expr::Index { target, index, .. } => {
            contract_expr_mentions_secret_param(target, params, ret_contains_secret, is_ensures)
                || contract_expr_mentions_secret_param(
                    index,
                    params,
                    ret_contains_secret,
                    is_ensures,
                )
        }
        Expr::Bin { lhs, rhs, .. } => {
            contract_expr_mentions_secret_param(lhs, params, ret_contains_secret, is_ensures)
                || contract_expr_mentions_secret_param(rhs, params, ret_contains_secret, is_ensures)
        }
        _ => false,
    }
}

fn collect_expr_idents(expr: &Expr, allowed: &BTreeSet<String>, out: &mut BTreeSet<String>) {
    match expr {
        Expr::Ident(id, _) => {
            if allowed.contains(id) {
                out.insert(id.clone());
            }
        }
        Expr::Field { target, .. } | Expr::Unary { expr: target, .. } => {
            collect_expr_idents(target, allowed, out);
        }
        Expr::Index { target, index, .. } => {
            collect_expr_idents(target, allowed, out);
            collect_expr_idents(index, allowed, out);
        }
        Expr::Bin { lhs, rhs, .. } => {
            collect_expr_idents(lhs, allowed, out);
            collect_expr_idents(rhs, allowed, out);
        }
        _ => {}
    }
}

fn root_ident_of_expr(expr: &Expr) -> Option<&str> {
    match expr {
        Expr::Ident(id, _) => Some(id.as_str()),
        Expr::Field { target, .. } | Expr::Index { target, .. } => root_ident_of_expr(target),
        _ => None,
    }
}

fn check_expr_for_mutated_ensures_params(
    expr: &Expr,
    ensures_params: &BTreeSet<String>,
    file: &str,
    fn_name: &str,
    errs: &mut Vec<Diagnostic>,
) {
    match expr {
        Expr::Borrow {
            is_mut: true,
            target,
            span,
        } => {
            if let Some(root) = root_ident_of_expr(target)
                && ensures_params.contains(root)
            {
                errs.push(make_diag(
                    crate::catalog::DIAG_CONTRACT_MUTATED_PARAM,
                    file,
                    *span,
                    fn_name,
                    format!(
                        "Parameter '{root}' is referenced in an ensures clause and cannot be mutably borrowed in '{fn_name}'."
                    ),
                    FixKind::Mechanical,
                ));
            }
            check_expr_for_mutated_ensures_params(target, ensures_params, file, fn_name, errs);
        }
        Expr::Borrow { target, .. }
        | Expr::Field { target, .. }
        | Expr::Unary { expr: target, .. }
        | Expr::Try(target, _) => {
            check_expr_for_mutated_ensures_params(target, ensures_params, file, fn_name, errs);
        }
        Expr::Index { target, index, .. } => {
            check_expr_for_mutated_ensures_params(target, ensures_params, file, fn_name, errs);
            check_expr_for_mutated_ensures_params(index, ensures_params, file, fn_name, errs);
        }
        Expr::Bin { lhs, rhs, .. } => {
            check_expr_for_mutated_ensures_params(lhs, ensures_params, file, fn_name, errs);
            check_expr_for_mutated_ensures_params(rhs, ensures_params, file, fn_name, errs);
        }
        Expr::Call { args, .. } | Expr::ArrayLit(args, _) => {
            for a in args {
                check_expr_for_mutated_ensures_params(a, ensures_params, file, fn_name, errs);
            }
        }
        Expr::ArrayRepeat { value, .. } => {
            check_expr_for_mutated_ensures_params(value, ensures_params, file, fn_name, errs);
        }
        Expr::MethodCall { receiver, args, .. } => {
            check_expr_for_mutated_ensures_params(receiver, ensures_params, file, fn_name, errs);
            for a in args {
                check_expr_for_mutated_ensures_params(a, ensures_params, file, fn_name, errs);
            }
        }
        Expr::StructLit { fields, .. } => {
            for (_, v) in fields {
                check_expr_for_mutated_ensures_params(v, ensures_params, file, fn_name, errs);
            }
        }
        Expr::If {
            cond,
            then_body,
            else_body,
            ..
        } => {
            check_expr_for_mutated_ensures_params(cond, ensures_params, file, fn_name, errs);
            check_stmts_for_mutated_ensures_params(then_body, ensures_params, file, fn_name, errs);
            check_stmts_for_mutated_ensures_params(else_body, ensures_params, file, fn_name, errs);
        }
        Expr::Loop { body, .. } => {
            check_stmts_for_mutated_ensures_params(body, ensures_params, file, fn_name, errs);
        }
        Expr::Match {
            scrutinee, arms, ..
        } => {
            check_expr_for_mutated_ensures_params(scrutinee, ensures_params, file, fn_name, errs);
            for arm in arms {
                check_expr_for_mutated_ensures_params(
                    &arm.expr,
                    ensures_params,
                    file,
                    fn_name,
                    errs,
                );
            }
        }
        Expr::Int(_, _) | Expr::Bool(_, _) | Expr::Str(_, _) | Expr::Ident(_, _) => {}
    }
}

fn check_stmts_for_mutated_ensures_params(
    stmts: &[Stmt],
    ensures_params: &BTreeSet<String>,
    file: &str,
    fn_name: &str,
    errs: &mut Vec<Diagnostic>,
) {
    for st in stmts {
        match st {
            Stmt::Let { value, .. } => {
                check_expr_for_mutated_ensures_params(value, ensures_params, file, fn_name, errs);
            }
            Stmt::Assign {
                name, value, span, ..
            } => {
                if ensures_params.contains(name) {
                    errs.push(make_diag(
                        crate::catalog::DIAG_CONTRACT_MUTATED_PARAM,
                        file,
                        *span,
                        fn_name,
                        format!(
                            "Parameter '{name}' is referenced in an ensures clause and cannot be mutated in '{fn_name}'."
                        ),
                        FixKind::Mechanical,
                    ));
                }
                check_expr_for_mutated_ensures_params(value, ensures_params, file, fn_name, errs);
            }
            Stmt::IndexAssign {
                name,
                index,
                value,
                span,
                ..
            } => {
                if ensures_params.contains(name) {
                    errs.push(make_diag(
                        crate::catalog::DIAG_CONTRACT_MUTATED_PARAM,
                        file,
                        *span,
                        fn_name,
                        format!(
                            "Parameter '{name}' is referenced in an ensures clause and cannot be mutated in '{fn_name}'."
                        ),
                        FixKind::Mechanical,
                    ));
                }
                check_expr_for_mutated_ensures_params(index, ensures_params, file, fn_name, errs);
                check_expr_for_mutated_ensures_params(value, ensures_params, file, fn_name, errs);
            }
            Stmt::While { cond, body, .. } => {
                check_expr_for_mutated_ensures_params(cond, ensures_params, file, fn_name, errs);
                check_stmts_for_mutated_ensures_params(body, ensures_params, file, fn_name, errs);
            }
            Stmt::ForRange {
                start, end, body, ..
            } => {
                check_expr_for_mutated_ensures_params(start, ensures_params, file, fn_name, errs);
                check_expr_for_mutated_ensures_params(end, ensures_params, file, fn_name, errs);
                check_stmts_for_mutated_ensures_params(body, ensures_params, file, fn_name, errs);
            }
            Stmt::Return { value, .. } => {
                if let Some(v) = value {
                    check_expr_for_mutated_ensures_params(v, ensures_params, file, fn_name, errs);
                }
            }
            Stmt::Expr(e) => {
                check_expr_for_mutated_ensures_params(e, ensures_params, file, fn_name, errs);
            }
            Stmt::Break(_) | Stmt::Continue(_) => {}
        }
    }
}

fn contract_into_ir(contract: crate::frontend::Contract) -> ContractIr {
    ContractIr {
        kind: if contract.is_ensures {
            ContractKind::Ensures
        } else {
            ContractKind::Requires
        },
        expr: contract.expr,
        fallback: contract.fallback,
        span: contract.span,
    }
}

/// Reuse the last short fingerprint only when the canonical bytes match.
/// Keep one entry per kind of fingerprint and do not retain large keys.
#[derive(Default)]
struct CanonicalDigest {
    scratch: String,
    previous: String,
    digest: String,
}

impl CanonicalDigest {
    fn digest(&mut self, write: impl FnOnce(&mut String)) -> String {
        const MAX_KEY_BYTES: usize = 256;
        self.scratch.clear();
        write(&mut self.scratch);
        if !self.digest.is_empty() && self.scratch == self.previous {
            return self.digest.clone();
        }
        let digest = sha256_hex(self.scratch.as_bytes());
        if self.scratch.len() <= MAX_KEY_BYTES {
            self.previous.clear();
            self.previous.push_str(&self.scratch);
            self.digest.clone_from(&digest);
        }
        digest
    }
}

fn canonical_contracts_into(attrs: ItemAttrs, contracts: &[ContractIr], out: &mut String) {
    out.push_str("attrs=");
    for (ai, aname) in attrs.canonical_names().iter().enumerate() {
        if ai > 0 {
            out.push(',');
        }
        out.push_str(aname);
    }
    out.push('|');
    for (i, c) in contracts.iter().enumerate() {
        if i > 0 {
            out.push(';');
        }
        out.push_str(match c.kind {
            ContractKind::Requires => "req:",
            ContractKind::Ensures => "ens:",
        });
        canonical_expr(&c.expr, out);
        if let Some(ref fb) = c.fallback {
            out.push_str("|else:");
            canonical_expr(fb, out);
        }
    }
}

fn compute_extern_attrs_hash(externs: &[ExternIr]) -> String {
    if externs.is_empty() {
        return sha256_hex(b"externs:empty\n");
    }
    let mut sorted: Vec<&ExternIr> = externs.iter().collect();
    sorted.sort_by(|a, b| a.name.cmp(&b.name));
    let mut out = String::new();
    for ex in sorted {
        let attrs_csv = ex.attrs.canonical_names().join(",");
        let params_csv = ex
            .params
            .iter()
            .map(|(pn, pt)| format!("{pn}:{}", pt.mangle()))
            .collect::<Vec<_>>()
            .join(",");
        let effects_csv = ex
            .effects
            .to_vec()
            .into_iter()
            .map(Effect::as_str)
            .collect::<Vec<_>>()
            .join(",");
        out.push_str(&format!(
            "{}|{attrs_csv}|{params_csv}|{}|{effects_csv}\n",
            ex.name,
            ex.ret_ty.mangle()
        ));
    }
    sha256_hex(out.as_bytes())
}

fn validate_contract_fallback_ir_expr(
    expr: &Expr,
    file: &str,
    fn_name: &str,
    locals_scope: &[BTreeMap<String, IrTy>],
    ty_ctx: &IrTypeCtx,
    errs: &mut Vec<Diagnostic>,
) {
    match expr {
        Expr::Int(_, _) | Expr::Bool(_, _) | Expr::Str(_, _) => {}
        Expr::Ident(id, sp) => {
            if id == "result" {
                errs.push(make_diag(
                    crate::catalog::DIAG_CONTRACT_UNBOUND_IDENT,
                    file,
                    *sp,
                    fn_name,
                    "'result' is only bound inside ensures clauses.".to_owned(),
                    FixKind::Mechanical,
                ));
                return;
            }
            if id == "None" {
                return;
            }
            let is_enum_variant = ty_ctx
                .enum_variants
                .values()
                .any(|vs| vs.iter().any(|v| v == id))
                || id.split_once("::").is_some_and(|(en, var)| {
                    ty_ctx
                        .enum_variants
                        .get(en)
                        .is_some_and(|vs| vs.iter().any(|v| v == var))
                });
            let resolved = lookup_local_ty(locals_scope, id).is_some()
                || ty_ctx.consts_ty.contains_key(id)
                || ty_ctx.tagged_variants.contains_key(id)
                || is_enum_variant;
            if !resolved {
                let msg = match crate::guide::suggest_unknown_ident_hint(id) {
                    Some(hint) => format!("Unbound identifier '{id}' in contract fallback. {hint}"),
                    None => format!("Unbound identifier '{id}' in contract fallback."),
                };
                errs.push(make_diag(
                    crate::catalog::DIAG_CONTRACT_UNBOUND_IDENT,
                    file,
                    *sp,
                    fn_name,
                    msg,
                    FixKind::Mechanical,
                ));
            }
        }
        Expr::Field { target, .. } => {
            validate_contract_fallback_ir_expr(target, file, fn_name, locals_scope, ty_ctx, errs);
        }
        Expr::Index { target, index, .. } => {
            validate_contract_fallback_ir_expr(target, file, fn_name, locals_scope, ty_ctx, errs);
            validate_contract_fallback_ir_expr(index, file, fn_name, locals_scope, ty_ctx, errs);
        }
        Expr::Bin { lhs, rhs, .. } => {
            validate_contract_fallback_ir_expr(lhs, file, fn_name, locals_scope, ty_ctx, errs);
            validate_contract_fallback_ir_expr(rhs, file, fn_name, locals_scope, ty_ctx, errs);
        }
        Expr::Unary { expr: inner, .. } | Expr::Borrow { target: inner, .. } => {
            validate_contract_fallback_ir_expr(inner, file, fn_name, locals_scope, ty_ctx, errs);
        }
        Expr::ArrayLit(elems, _) => {
            for e in elems {
                validate_contract_fallback_ir_expr(e, file, fn_name, locals_scope, ty_ctx, errs);
            }
        }
        Expr::ArrayRepeat { value, .. } => {
            validate_contract_fallback_ir_expr(value, file, fn_name, locals_scope, ty_ctx, errs);
        }
        Expr::StructLit { fields, .. } => {
            for (_, v) in fields {
                validate_contract_fallback_ir_expr(v, file, fn_name, locals_scope, ty_ctx, errs);
            }
        }
        Expr::Call {
            callee, args, span, ..
        } => {
            if callee == "ct_eq" {
                errs.push(make_diag(
                    crate::catalog::DIAG_SN_INV_01,
                    file,
                    *span,
                    fn_name,
                    "Contract fallback cannot call ct_eq or inspect Secret<T> (SN-INV-01)."
                        .to_owned(),
                    FixKind::PqcUnsafe,
                ));
            }
            for a in args {
                validate_contract_fallback_ir_expr(a, file, fn_name, locals_scope, ty_ctx, errs);
            }
        }
        Expr::MethodCall { receiver, args, .. } => {
            validate_contract_fallback_ir_expr(receiver, file, fn_name, locals_scope, ty_ctx, errs);
            for a in args {
                validate_contract_fallback_ir_expr(a, file, fn_name, locals_scope, ty_ctx, errs);
            }
        }
        Expr::If {
            cond,
            then_body,
            else_body,
            ..
        } => {
            validate_contract_fallback_ir_expr(cond, file, fn_name, locals_scope, ty_ctx, errs);
            for branch in [then_body, else_body] {
                let mut scoped = locals_scope.to_vec();
                scoped.push(BTreeMap::new());
                for st in branch {
                    match st {
                        Stmt::Let {
                            name, ty, value, ..
                        } => {
                            validate_contract_fallback_ir_expr(
                                value, file, fn_name, &scoped, ty_ctx, errs,
                            );
                            let bty = ty
                                .as_ref()
                                .map(IrTy::from_surface)
                                .unwrap_or_else(|| infer_ir_expr_ty(value, &scoped, ty_ctx));
                            if let Some(sc) = scoped.last_mut() {
                                sc.insert(name.clone(), bty);
                            }
                        }
                        Stmt::Expr(e) => {
                            validate_contract_fallback_ir_expr(
                                e, file, fn_name, &scoped, ty_ctx, errs,
                            );
                        }
                        _ => {}
                    }
                }
            }
        }
        Expr::Match {
            scrutinee, arms, ..
        } => {
            validate_contract_fallback_ir_expr(
                scrutinee,
                file,
                fn_name,
                locals_scope,
                ty_ctx,
                errs,
            );
            let scr_ty = infer_ir_expr_ty(scrutinee, locals_scope, ty_ctx);
            for arm in arms {
                let mut scoped = locals_scope.to_vec();
                if let Some(binding) = &arm.binding {
                    let bty = match (&scr_ty, arm.pat.as_str()) {
                        (IrTy::Option(inner), "Some") => (**inner).clone(),
                        (IrTy::Result(ok, _), "Ok") => (**ok).clone(),
                        (IrTy::Result(_, err), "Err") => (**err).clone(),
                        _ => ty_ctx
                            .tagged_variant_payloads
                            .get(&arm.pat)
                            .cloned()
                            .unwrap_or(IrTy::U64),
                    };
                    let mut arm_scope = BTreeMap::new();
                    arm_scope.insert(binding.clone(), bty);
                    scoped.push(arm_scope);
                }
                validate_contract_fallback_ir_expr(&arm.expr, file, fn_name, &scoped, ty_ctx, errs);
            }
        }
        Expr::Loop { .. } | Expr::Try(_, _) => {}
    }
}

fn contract_fallback_mentions_secret_param(expr: &Expr, params: &[Param]) -> bool {
    match expr {
        Expr::Int(_, _) | Expr::Bool(_, _) | Expr::Str(_, _) => false,
        Expr::Ident(id, _) => params
            .iter()
            .find(|p| p.name == *id)
            .is_some_and(|p| p.ty.contains_secret()),
        Expr::Field { target, .. }
        | Expr::Unary { expr: target, .. }
        | Expr::Borrow { target, .. }
        | Expr::Try(target, _) => contract_fallback_mentions_secret_param(target, params),
        Expr::Index { target, index, .. } => {
            contract_fallback_mentions_secret_param(target, params)
                || contract_fallback_mentions_secret_param(index, params)
        }
        Expr::Bin { lhs, rhs, .. } => {
            contract_fallback_mentions_secret_param(lhs, params)
                || contract_fallback_mentions_secret_param(rhs, params)
        }
        Expr::Call { args, .. } | Expr::ArrayLit(args, _) => args
            .iter()
            .any(|a| contract_fallback_mentions_secret_param(a, params)),
        Expr::ArrayRepeat { value, .. } => contract_fallback_mentions_secret_param(value, params),
        Expr::MethodCall { receiver, args, .. } => {
            contract_fallback_mentions_secret_param(receiver, params)
                || args
                    .iter()
                    .any(|a| contract_fallback_mentions_secret_param(a, params))
        }
        Expr::StructLit { fields, .. } => fields
            .iter()
            .any(|(_, v)| contract_fallback_mentions_secret_param(v, params)),
        Expr::If {
            cond,
            then_body,
            else_body,
            ..
        } => {
            contract_fallback_mentions_secret_param(cond, params)
                || then_body.iter().any(|st| match st {
                    Stmt::Let { value, .. } | Stmt::Expr(value) => {
                        contract_fallback_mentions_secret_param(value, params)
                    }
                    _ => false,
                })
                || else_body.iter().any(|st| match st {
                    Stmt::Let { value, .. } | Stmt::Expr(value) => {
                        contract_fallback_mentions_secret_param(value, params)
                    }
                    _ => false,
                })
        }
        Expr::Match {
            scrutinee, arms, ..
        } => {
            contract_fallback_mentions_secret_param(scrutinee, params)
                || arms
                    .iter()
                    .any(|a| contract_fallback_mentions_secret_param(&a.expr, params))
        }
        Expr::Loop { .. } => false,
    }
}

fn fallback_expr_matches_ty(
    expr: &Expr,
    expected: &IrTy,
    locals_scope: &[BTreeMap<String, IrTy>],
    ty_ctx: &IrTypeCtx,
) -> bool {
    match expr {
        Expr::Int(_, _) => is_ir_int(expected),
        Expr::Unary {
            op: UnOp::Neg,
            expr: inner,
            ..
        } if matches!(inner.as_ref(), Expr::Int(_, _)) => is_signed_ir_int(expected),
        Expr::Bool(_, _) => matches!(expected, IrTy::Bool),
        Expr::Str(_, _) => matches!(expected, IrTy::Str),
        Expr::Ident(id, _) if id == "None" => matches!(expected, IrTy::Option(_)),
        Expr::Ident(id, _) => {
            if let IrTy::Named(en) = expected
                && let Some(vs) = ty_ctx.enum_variants.get(en)
            {
                let bare = id.strip_prefix(&format!("{en}::")).unwrap_or(id.as_str());
                if vs.iter().any(|v| v == id || v == bare) {
                    return true;
                }
            }
            if is_ir_int(expected)
                && lookup_local_ty(locals_scope, id).is_none()
                && !ty_ctx.consts_ty.contains_key(id)
                && !ty_ctx.tagged_variants.contains_key(id)
            {
                let is_unit_variant = ty_ctx
                    .enum_variants
                    .values()
                    .any(|vs| vs.iter().any(|v| v == id))
                    || id.split_once("::").is_some_and(|(en, var)| {
                        ty_ctx
                            .enum_variants
                            .get(en)
                            .is_some_and(|vs| vs.iter().any(|v| v == var))
                    });
                if is_unit_variant {
                    return true;
                }
            }
            infer_ir_expr_ty(expr, locals_scope, ty_ctx) == *expected
        }
        Expr::Call { callee, args, .. } if callee == "Some" && args.len() == 1 => {
            matches!(expected, IrTy::Option(inner) if fallback_expr_matches_ty(&args[0], inner, locals_scope, ty_ctx))
        }
        Expr::Call { callee, args, .. } if callee == "Ok" && args.len() == 1 => {
            matches!(expected, IrTy::Result(ok, _) if fallback_expr_matches_ty(&args[0], ok, locals_scope, ty_ctx))
        }
        Expr::Call { callee, args, .. } if callee == "Err" && args.len() == 1 => {
            matches!(expected, IrTy::Result(_, err) if fallback_expr_matches_ty(&args[0], err, locals_scope, ty_ctx))
        }
        Expr::If {
            then_body,
            else_body,
            ..
        } => {
            let check_branch = |stmts: &[Stmt]| -> bool {
                let mut scoped = locals_scope.to_vec();
                scoped.push(BTreeMap::new());
                for (i, st) in stmts.iter().enumerate() {
                    let is_last = i + 1 == stmts.len();
                    match st {
                        Stmt::Let {
                            name, ty, value, ..
                        } if !is_last => {
                            let bty = ty
                                .as_ref()
                                .map(IrTy::from_surface)
                                .unwrap_or_else(|| infer_ir_expr_ty(value, &scoped, ty_ctx));
                            if let Some(sc) = scoped.last_mut() {
                                sc.insert(name.clone(), bty);
                            }
                        }
                        Stmt::Expr(e) if is_last => {
                            return fallback_expr_matches_ty(e, expected, &scoped, ty_ctx);
                        }
                        _ if is_last => return false,
                        _ => {}
                    }
                }
                false
            };
            check_branch(then_body) && check_branch(else_body)
        }
        Expr::Match {
            scrutinee, arms, ..
        } => {
            if arms.is_empty() {
                return false;
            }
            let scr_ty = infer_ir_expr_ty(scrutinee, locals_scope, ty_ctx);
            arms.iter().all(|arm| {
                let mut scoped = locals_scope.to_vec();
                if let Some(binding) = &arm.binding {
                    let bty = match (&scr_ty, arm.pat.as_str()) {
                        (IrTy::Option(inner), "Some") => (**inner).clone(),
                        (IrTy::Result(ok, _), "Ok") => (**ok).clone(),
                        (IrTy::Result(_, err), "Err") => (**err).clone(),
                        _ => ty_ctx
                            .tagged_variant_payloads
                            .get(&arm.pat)
                            .cloned()
                            .unwrap_or(IrTy::U64),
                    };
                    let mut arm_scope = BTreeMap::new();
                    arm_scope.insert(binding.clone(), bty);
                    scoped.push(arm_scope);
                }
                fallback_expr_matches_ty(&arm.expr, expected, &scoped, ty_ctx)
            })
        }
        Expr::Bin { op, lhs, rhs, .. }
            if matches!(
                op,
                BinOp::Add
                    | BinOp::Sub
                    | BinOp::Mul
                    | BinOp::Div
                    | BinOp::Rem
                    | BinOp::BitAnd
                    | BinOp::BitOr
                    | BinOp::BitXor
                    | BinOp::Shl
                    | BinOp::Shr
            ) && is_ir_int(expected) =>
        {
            fallback_expr_matches_ty(lhs, expected, locals_scope, ty_ctx)
                && fallback_expr_matches_ty(rhs, expected, locals_scope, ty_ctx)
        }
        _ => infer_ir_expr_ty(expr, locals_scope, ty_ctx) == *expected,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct BindingId(u32);

#[derive(Clone, Copy, Debug, Default)]
struct VarFact {
    non_zero: bool,
    not_neg_one: bool,
    gt_zero: bool,
    ge_zero: bool,
    max_inclusive: Option<u64>,
    unsigned_lt_zero: bool,
    min_i128: Option<i128>,
    max_i128: Option<i128>,
}

#[derive(Clone, Debug)]
enum RelAtom {
    Expr(Expr),
    Ident(String),
    Const(i128),
}

impl RelAtom {
    fn from_expr(e: &Expr) -> Self {
        match e {
            Expr::Int(v, _) => Self::Const(i128::from(*v)),
            Expr::Unary {
                op: UnOp::Neg,
                expr: inner,
                ..
            } => {
                if let Expr::Int(v, _) = inner.as_ref() {
                    Self::Const(-i128::from(*v))
                } else {
                    Self::Expr(e.clone())
                }
            }
            Expr::Ident(n, _) => Self::Ident(n.clone()),
            _ => Self::Expr(e.clone()),
        }
    }
}

impl VarFact {
    fn tighten_max(&mut self, upper: u64) {
        self.max_inclusive = Some(self.max_inclusive.map_or(upper, |cur| cur.min(upper)));
    }
}

fn is_unsigned_ir_int(ty: &IrTy) -> bool {
    matches!(ty, IrTy::U8 | IrTy::U16 | IrTy::U32 | IrTy::U64)
}

fn ir_int_bit_width(ty: &IrTy) -> u64 {
    match ty {
        IrTy::U8 | IrTy::I8 => 8,
        IrTy::U16 | IrTy::I16 => 16,
        IrTy::U32 | IrTy::I32 => 32,
        _ => 64,
    }
}

fn signed_ir_int_min(ty: &IrTy) -> Option<i128> {
    match ty {
        IrTy::I8 => Some(i128::from(i8::MIN)),
        IrTy::I16 => Some(i128::from(i16::MIN)),
        IrTy::I32 => Some(i128::from(i32::MIN)),
        IrTy::I64 => Some(i128::from(i64::MIN)),
        _ => None,
    }
}

fn is_allowlisted_no_trap_stdlib_fn(origin_module: &str, fn_name: &str) -> bool {
    let norm_mod = origin_module.replace('-', "_");
    if !matches!(
        norm_mod.as_str(),
        "sn_base::math" | "sn_base" | "sn_base::slice"
    ) {
        return false;
    }
    let mut base = fn_name;
    for prefix in [
        "sn_base__math__",
        "sn_base__slice__",
        "sn_base__",
        "math__",
        "slice__",
    ] {
        if let Some(stripped) = base.strip_prefix(prefix) {
            base = stripped;
            break;
        }
    }
    let base = base.split("__").next().unwrap_or(base);
    matches!(
        base,
        "trap_add_u64"
            | "trap_sub_u64"
            | "trap_mul_u64"
            | "trap_div_u64"
            | "trap_rem_u64"
            | "trap_add_i64"
            | "trap_sub_i64"
            | "trap_mul_i64"
            | "trap_div_i64"
            | "trap_rem_i64"
            | "wrap_add_u64"
            | "wrap_sub_u64"
            | "wrap_mul_u64"
            | "arr_get"
            | "slice_get"
    )
}

fn eval_const_int_i128(
    expr: &Expr,
    expected_signed: bool,
    const_ints: &BTreeMap<String, (bool, i128)>,
) -> Option<i128> {
    match expr {
        Expr::Int(v, _) => Some(i128::from(*v)),
        Expr::Unary {
            op: UnOp::Neg,
            expr: inner,
            ..
        } if expected_signed => match inner.as_ref() {
            Expr::Int(v, _) => Some(-i128::from(*v)),
            _ => None,
        },
        Expr::Ident(name, _) => {
            let &(c_signed, val) = const_ints.get(name)?;
            (c_signed == expected_signed).then_some(val)
        }
        _ => None,
    }
}

fn eval_const_unsigned(expr: &Expr, const_ints: &BTreeMap<String, (bool, i128)>) -> Option<u64> {
    let val = eval_const_int_i128(expr, false, const_ints)?;
    u64::try_from(val).ok()
}

fn eval_const_nonneg_u64(expr: &Expr, const_ints: &BTreeMap<String, (bool, i128)>) -> Option<u64> {
    match expr {
        Expr::Int(v, _) => Some(*v),
        Expr::Ident(name, _) => {
            let &(_, val) = const_ints.get(name)?;
            u64::try_from(val).ok()
        }
        _ => None,
    }
}

fn lhs_is_literal_not_t_min(
    lhs: &Expr,
    lhs_ty: &IrTy,
    const_ints: &BTreeMap<String, (bool, i128)>,
) -> bool {
    let Some(t_min) = signed_ir_int_min(lhs_ty) else {
        return false;
    };
    let Some(lv) = eval_const_int_i128(lhs, true, const_ints) else {
        return false;
    };
    lv != t_min
}

fn collect_mutated_roots_expr(expr: &Expr, out: &mut BTreeSet<String>) {
    match expr {
        Expr::Borrow {
            is_mut: true,
            target,
            ..
        } => {
            if let Some(root) = root_ident_of_expr(target) {
                out.insert(root.to_owned());
            }
            collect_mutated_roots_expr(target, out);
        }
        Expr::Borrow { target, .. }
        | Expr::Field { target, .. }
        | Expr::Unary { expr: target, .. }
        | Expr::Try(target, _)
        | Expr::ArrayRepeat { value: target, .. } => {
            collect_mutated_roots_expr(target, out);
        }
        Expr::Index { target, index, .. } => {
            collect_mutated_roots_expr(target, out);
            collect_mutated_roots_expr(index, out);
        }
        Expr::Bin { lhs, rhs, .. } => {
            collect_mutated_roots_expr(lhs, out);
            collect_mutated_roots_expr(rhs, out);
        }
        Expr::Call { args, .. } | Expr::ArrayLit(args, _) => {
            for a in args {
                collect_mutated_roots_expr(a, out);
            }
        }
        Expr::MethodCall { receiver, args, .. } => {
            collect_mutated_roots_expr(receiver, out);
            for a in args {
                collect_mutated_roots_expr(a, out);
            }
        }
        Expr::StructLit { fields, .. } => {
            for (_, v) in fields {
                collect_mutated_roots_expr(v, out);
            }
        }
        Expr::If {
            cond,
            then_body,
            else_body,
            ..
        } => {
            collect_mutated_roots_expr(cond, out);
            collect_mutated_roots_stmts(then_body, out);
            collect_mutated_roots_stmts(else_body, out);
        }
        Expr::Loop { body, .. } => collect_mutated_roots_stmts(body, out),
        Expr::Match {
            scrutinee, arms, ..
        } => {
            collect_mutated_roots_expr(scrutinee, out);
            for arm in arms {
                collect_mutated_roots_expr(&arm.expr, out);
            }
        }
        Expr::Int(_, _) | Expr::Bool(_, _) | Expr::Str(_, _) | Expr::Ident(_, _) => {}
    }
}

/// Collects identifiers passed directly as call arguments or method receivers.
fn collect_call_ident_args_expr(expr: &Expr, out: &mut BTreeSet<String>) {
    let rec = |e: &Expr, out: &mut BTreeSet<String>| collect_call_ident_args_expr(e, out);
    match expr {
        Expr::Call { args, .. } => {
            for a in args {
                if let Expr::Ident(n, _) = a {
                    out.insert(n.clone());
                }
                rec(a, out);
            }
        }
        Expr::MethodCall { receiver, args, .. } => {
            if let Expr::Ident(n, _) = receiver.as_ref() {
                out.insert(n.clone());
            }
            rec(receiver, out);
            for a in args {
                if let Expr::Ident(n, _) = a {
                    out.insert(n.clone());
                }
                rec(a, out);
            }
        }
        Expr::Borrow { target, .. }
        | Expr::Field { target, .. }
        | Expr::Unary { expr: target, .. }
        | Expr::Try(target, _)
        | Expr::ArrayRepeat { value: target, .. } => rec(target, out),
        Expr::Index { target, index, .. } => {
            rec(target, out);
            rec(index, out);
        }
        Expr::Bin { lhs, rhs, .. } => {
            rec(lhs, out);
            rec(rhs, out);
        }
        Expr::ArrayLit(items, _) => {
            for a in items {
                rec(a, out);
            }
        }
        Expr::StructLit { fields, .. } => {
            for (_, v) in fields {
                rec(v, out);
            }
        }
        Expr::If {
            cond,
            then_body,
            else_body,
            ..
        } => {
            rec(cond, out);
            collect_call_ident_args_stmts(then_body, out);
            collect_call_ident_args_stmts(else_body, out);
        }
        Expr::Loop { body, .. } => collect_call_ident_args_stmts(body, out),
        Expr::Match {
            scrutinee, arms, ..
        } => {
            rec(scrutinee, out);
            for arm in arms {
                rec(&arm.expr, out);
            }
        }
        Expr::Int(_, _) | Expr::Bool(_, _) | Expr::Str(_, _) | Expr::Ident(_, _) => {}
    }
}

fn collect_call_ident_args_stmts(stmts: &[Stmt], out: &mut BTreeSet<String>) {
    for st in stmts {
        match st {
            Stmt::Let { value, .. } | Stmt::Expr(value) | Stmt::Assign { value, .. } => {
                collect_call_ident_args_expr(value, out);
            }
            Stmt::IndexAssign { index, value, .. } => {
                collect_call_ident_args_expr(index, out);
                collect_call_ident_args_expr(value, out);
            }
            Stmt::While { cond, body, .. } => {
                collect_call_ident_args_expr(cond, out);
                collect_call_ident_args_stmts(body, out);
            }
            Stmt::ForRange {
                start, end, body, ..
            } => {
                collect_call_ident_args_expr(start, out);
                collect_call_ident_args_expr(end, out);
                collect_call_ident_args_stmts(body, out);
            }
            Stmt::Return { value: Some(v), .. } => collect_call_ident_args_expr(v, out),
            Stmt::Return { .. } | Stmt::Break(_) | Stmt::Continue(_) => {}
        }
    }
}

/// Like `collect_mutated_roots_expr`, but records assigned places (`x.f`) instead of roots.
fn collect_mutated_places_expr(expr: &Expr, out: &mut BTreeSet<String>) {
    match expr {
        Expr::If {
            cond,
            then_body,
            else_body,
            ..
        } => {
            collect_mutated_places_expr(cond, out);
            collect_mutated_places_stmts(then_body, out);
            collect_mutated_places_stmts(else_body, out);
        }
        Expr::Loop { body, .. } => collect_mutated_places_stmts(body, out),
        Expr::Match {
            scrutinee, arms, ..
        } => {
            collect_mutated_places_expr(scrutinee, out);
            for arm in arms {
                collect_mutated_places_expr(&arm.expr, out);
            }
        }
        Expr::Bin { lhs, rhs, .. } => {
            collect_mutated_places_expr(lhs, out);
            collect_mutated_places_expr(rhs, out);
        }
        Expr::Call { args, .. } => {
            for a in args {
                collect_mutated_places_expr(a, out);
            }
        }
        _ => collect_mutated_roots_expr(expr, out),
    }
}

fn collect_mutated_places_stmts(stmts: &[Stmt], out: &mut BTreeSet<String>) {
    for st in stmts {
        match st {
            Stmt::Let { value, .. } | Stmt::Expr(value) => collect_mutated_places_expr(value, out),
            Stmt::Assign {
                name,
                fields,
                value,
                ..
            } => {
                let mut key = name.clone();
                for f in fields {
                    key.push('.');
                    key.push_str(f);
                }
                out.insert(key);
                collect_mutated_places_expr(value, out);
            }
            Stmt::IndexAssign {
                name,
                fields,
                index,
                value,
                ..
            } => {
                let mut key = name.clone();
                for f in fields {
                    key.push('.');
                    key.push_str(f);
                }
                out.insert(key);
                collect_mutated_places_expr(index, out);
                collect_mutated_places_expr(value, out);
            }
            Stmt::While { cond, body, .. } => {
                collect_mutated_places_expr(cond, out);
                collect_mutated_places_stmts(body, out);
            }
            Stmt::ForRange {
                start, end, body, ..
            } => {
                collect_mutated_places_expr(start, out);
                collect_mutated_places_expr(end, out);
                collect_mutated_places_stmts(body, out);
            }
            Stmt::Return { value: Some(v), .. } => collect_mutated_places_expr(v, out),
            Stmt::Return { .. } | Stmt::Break(_) | Stmt::Continue(_) => {}
        }
    }
}

fn block_diverges(stmts: &[Stmt]) -> bool {
    matches!(
        stmts.last(),
        Some(Stmt::Return { .. } | Stmt::Break(_) | Stmt::Continue(_))
    )
}

fn collect_mutated_roots_stmts(stmts: &[Stmt], out: &mut BTreeSet<String>) {
    for st in stmts {
        match st {
            Stmt::Let { value, .. } | Stmt::Expr(value) => collect_mutated_roots_expr(value, out),
            Stmt::Assign { name, value, .. } => {
                out.insert(name.clone());
                collect_mutated_roots_expr(value, out);
            }
            Stmt::IndexAssign {
                name, index, value, ..
            } => {
                out.insert(name.clone());
                collect_mutated_roots_expr(index, out);
                collect_mutated_roots_expr(value, out);
            }
            Stmt::While { cond, body, .. } => {
                collect_mutated_roots_expr(cond, out);
                collect_mutated_roots_stmts(body, out);
            }
            Stmt::ForRange {
                start, end, body, ..
            } => {
                collect_mutated_roots_expr(start, out);
                collect_mutated_roots_expr(end, out);
                collect_mutated_roots_stmts(body, out);
            }
            Stmt::Return { value, .. } => {
                if let Some(v) = value {
                    collect_mutated_roots_expr(v, out);
                }
            }
            Stmt::Break(_) | Stmt::Continue(_) => {}
        }
    }
}

struct NoTrapCtx<'a> {
    file: &'a str,
    fn_name: &'a str,
    fn_ret_ty: &'a IrTy,
    ty_ctx: &'a IrTypeCtx,
    imports: &'a BTreeSet<String>,
    no_trap_callees: &'a BTreeSet<String>,
    const_ints: &'a BTreeMap<String, (bool, i128)>,
    mutated_roots: BTreeSet<String>,
    next_bid: u32,
    id_scopes: Vec<BTreeMap<String, BindingId>>,
    ty_scopes: Vec<BTreeMap<String, IrTy>>,
    facts: Vec<VarFact>,
    rel_facts: Vec<(RelAtom, BinOp, RelAtom)>,
    aliases: BTreeMap<String, String>,
    /// `let q = x / c` definitions: `q` maps to the place `x` and the constant `c`.
    div_defs: BTreeMap<String, (String, i128)>,
    sites_checked: usize,
    errs: Option<&'a mut Vec<Diagnostic>>,
    /// Arithmetic sites proven in range.
    proven: BTreeSet<SpanKey>,
    arith_sites: BTreeMap<SpanKey, IrTy>,
}

/// Total-order key of a source span: `(line, col, end_line, start_byte, end_byte)`.
pub type SpanKey = (usize, usize, usize, usize, usize);

/// Returns the [`SpanKey`] of `span`.
#[must_use]
pub fn span_key(span: Span) -> SpanKey {
    (
        span.line,
        span.col,
        span.end_line,
        span.start_byte,
        span.end_byte,
    )
}

impl<'a> NoTrapCtx<'a> {
    fn push_scope(&mut self) {
        self.id_scopes.push(BTreeMap::new());
        self.ty_scopes.push(BTreeMap::new());
    }

    fn pop_scope(&mut self) {
        self.id_scopes.pop();
        self.ty_scopes.pop();
    }

    fn bind(&mut self, name: &str, ty: IrTy, fact: VarFact) -> BindingId {
        let bid = BindingId(self.next_bid);
        self.next_bid += 1;
        if let Some(sc) = self.id_scopes.last_mut() {
            sc.insert(name.to_owned(), bid);
        }
        if let Some(sc) = self.ty_scopes.last_mut() {
            sc.insert(name.to_owned(), ty);
        }
        self.facts.push(fact);
        bid
    }

    fn lookup_binding(&self, name: &str) -> Option<(BindingId, &IrTy)> {
        for (ids, tys) in self.id_scopes.iter().rev().zip(self.ty_scopes.iter().rev()) {
            if let (Some(&bid), Some(ty)) = (ids.get(name), tys.get(name)) {
                return Some((bid, ty));
            }
        }
        None
    }

    fn lookup_fact(&self, name: &str) -> Option<(VarFact, IrTy)> {
        if self.mutated_roots.contains(name) {
            return None;
        }
        let (bid, ty) = self.lookup_binding(name)?;
        let fact = self.facts.get(bid.0 as usize).copied().unwrap_or_default();
        Some((fact, ty.clone()))
    }

    fn resolve_field_path_ty(&self, root: &str, fields: &[String]) -> IrTy {
        let mut cur = lookup_local_ty(&self.ty_scopes, root).unwrap_or(IrTy::U64);
        for f in fields {
            while let IrTy::Ref { inner, .. } = cur {
                cur = *inner;
            }
            cur = match cur {
                IrTy::Named(sn) => self
                    .ty_ctx
                    .struct_fields
                    .get(&sn)
                    .and_then(|fm| fm.get(f))
                    .cloned()
                    .unwrap_or(IrTy::U64),
                IrTy::Str | IrTy::Bytes if f == "len" => IrTy::U32,
                _ => IrTy::U64,
            };
        }
        cur
    }

    fn emit_violation(&mut self, span: Span, msg: String) {
        if let Some(errs) = self.errs.as_deref_mut() {
            errs.push(make_diag(
                crate::catalog::DIAG_SN_NO_TRAP_VIOLATION,
                self.file,
                span,
                self.fn_name,
                msg,
                FixKind::Mechanical,
            ));
        }
    }

    fn seed_requires_facts(&mut self, expr: &Expr) {
        if let Expr::Bin {
            op: BinOp::And,
            lhs,
            rhs,
            ..
        } = expr
        {
            self.seed_requires_facts(lhs);
            self.seed_requires_facts(rhs);
            return;
        }
        let Expr::Bin { op, lhs, rhs, .. } = expr else {
            return;
        };
        let (ident, cmp_op, const_expr) = match (lhs.as_ref(), rhs.as_ref()) {
            (Expr::Ident(id, _), other) if !self.const_ints.contains_key(id) => {
                (id.as_str(), *op, other)
            }
            (other, Expr::Ident(id, _)) if !self.const_ints.contains_key(id) => {
                let flipped = match op {
                    BinOp::Lt => BinOp::Gt,
                    BinOp::Le => BinOp::Ge,
                    BinOp::Gt => BinOp::Lt,
                    BinOp::Ge => BinOp::Le,
                    BinOp::Eq => BinOp::Eq,
                    BinOp::Ne => BinOp::Ne,
                    _ => return,
                };
                (id.as_str(), flipped, other)
            }
            _ => return,
        };
        if !matches!(
            cmp_op,
            BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge
        ) {
            return;
        }
        if self.mutated_roots.contains(ident) {
            return;
        }
        let Some((bid, ty)) = self.lookup_binding(ident) else {
            return;
        };
        let ty = ty.clone();
        if is_unsigned_ir_int(&ty) {
            let Some(val) = eval_const_unsigned(const_expr, self.const_ints) else {
                return;
            };
            let Some(fact) = self.facts.get_mut(bid.0 as usize) else {
                return;
            };
            fact.ge_zero = true;
            match cmp_op {
                BinOp::Ne if val == 0 => fact.non_zero = true,
                BinOp::Gt => {
                    fact.gt_zero = true;
                    fact.non_zero = true;
                }
                BinOp::Ge if val >= 1 => {
                    fact.gt_zero = true;
                    fact.non_zero = true;
                }
                BinOp::Lt => {
                    if val == 0 {
                        fact.unsigned_lt_zero = true;
                    } else {
                        fact.tighten_max(val - 1);
                    }
                }
                BinOp::Le => fact.tighten_max(val),
                BinOp::Eq => {
                    if val != 0 {
                        fact.non_zero = true;
                        fact.gt_zero = true;
                    }
                    fact.tighten_max(val);
                }
                _ => {}
            }
        } else if is_signed_ir_int(&ty) {
            let Some(val) = eval_const_int_i128(const_expr, true, self.const_ints) else {
                return;
            };
            let Some(fact) = self.facts.get_mut(bid.0 as usize) else {
                return;
            };
            match cmp_op {
                BinOp::Ne if val == 0 => fact.non_zero = true,
                BinOp::Ne if val == -1 => fact.not_neg_one = true,
                BinOp::Gt if val >= 0 => {
                    fact.gt_zero = true;
                    fact.non_zero = true;
                    fact.not_neg_one = true;
                    fact.ge_zero = true;
                }
                BinOp::Gt if val == -1 => fact.ge_zero = true,
                BinOp::Ge if val >= 1 => {
                    fact.gt_zero = true;
                    fact.non_zero = true;
                    fact.not_neg_one = true;
                    fact.ge_zero = true;
                }
                BinOp::Ge if val == 0 => fact.ge_zero = true,
                BinOp::Lt if val > 0 => {
                    if let Ok(upper) = u64::try_from(val - 1) {
                        fact.tighten_max(upper);
                    }
                }
                BinOp::Le if val >= 0 => {
                    if let Ok(upper) = u64::try_from(val) {
                        fact.tighten_max(upper);
                    }
                }
                BinOp::Eq => {
                    if val != 0 {
                        fact.non_zero = true;
                    }
                    if val != -1 {
                        fact.not_neg_one = true;
                    }
                    if val > 0 {
                        fact.gt_zero = true;
                    }
                    if val >= 0 {
                        fact.ge_zero = true;
                        if let Ok(upper) = u64::try_from(val) {
                            fact.tighten_max(upper);
                        }
                    }
                }
                _ => {}
            }
        }
    }

    /// Records each comparison of a `requires ... else` guard for relational proofs.
    fn seed_rel_facts(&mut self, expr: &Expr) {
        self.assume(expr, true);
    }

    /// Adds the comparisons that hold when `cond` evaluates to `truth`.
    fn assume(&mut self, cond: &Expr, truth: bool) {
        match cond {
            Expr::Unary {
                op: UnOp::Not,
                expr,
                ..
            } => self.assume(expr, !truth),
            Expr::Bin { op, lhs, rhs, .. } => {
                match (op, truth) {
                    (BinOp::And, true) | (BinOp::Or, false) => {
                        self.assume(lhs, truth);
                        self.assume(rhs, truth);
                        return;
                    }
                    (BinOp::And | BinOp::Or, _) => return,
                    _ => {}
                }
                let op = if truth {
                    *op
                } else {
                    match op {
                        BinOp::Lt => BinOp::Ge,
                        BinOp::Le => BinOp::Gt,
                        BinOp::Gt => BinOp::Le,
                        BinOp::Ge => BinOp::Lt,
                        BinOp::Ne => BinOp::Eq,
                        BinOp::Eq => BinOp::Ne,
                        _ => return,
                    }
                };
                if op == BinOp::Ne {
                    self.assume_ne(lhs, rhs);
                    self.assume_ne(rhs, lhs);
                    return;
                }
                match op {
                    BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                        self.rel_facts
                            .push((RelAtom::from_expr(lhs), op, RelAtom::from_expr(rhs)));
                    }
                    BinOp::Eq => {
                        let l = RelAtom::from_expr(lhs);
                        let r = RelAtom::from_expr(rhs);
                        self.rel_facts.push((l.clone(), BinOp::Le, r.clone()));
                        self.rel_facts.push((l, BinOp::Ge, r));
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }

    /// Records `v != k` as a bound when the constant `k` is an end of the type of `v`.
    fn assume_ne(&mut self, v: &Expr, k: &Expr) {
        let Some((klo, khi)) = self.int_range(k) else {
            return;
        };
        if klo != khi || self.path_key(v).is_none() {
            return;
        }
        let ty = infer_ir_expr_ty(v, &self.ty_scopes, self.ty_ctx);
        let Some((tlo, thi)) = Self::ty_range(&ty) else {
            return;
        };
        if klo == thi {
            self.rel_facts
                .push((RelAtom::from_expr(v), BinOp::Le, RelAtom::Const(thi - 1)));
        } else if klo == tlo {
            self.rel_facts
                .push((RelAtom::from_expr(v), BinOp::Ge, RelAtom::Const(tlo + 1)));
        }
    }

    /// Stable key of a place expression (`x`, `x.f.g`), through `let` aliases.
    fn path_key<'b>(&'b self, e: &'b Expr) -> Option<Cow<'b, str>> {
        match e {
            Expr::Ident(n, _) => {
                if self.const_ints.contains_key(n) && self.lookup_binding(n).is_none() {
                    return None;
                }
                match self.aliases.get(n) {
                    Some(a) => Some(Cow::Borrowed(a.as_str())),
                    None => Some(Cow::Borrowed(n.as_str())),
                }
            }
            Expr::Field { target, name, .. } => {
                Some(Cow::Owned(format!("{}.{name}", self.path_key(target)?)))
            }
            _ => None,
        }
    }

    fn atom_path_key<'b>(&'b self, a: &'b RelAtom) -> Option<Cow<'b, str>> {
        match a {
            RelAtom::Const(_) => None,
            RelAtom::Ident(n) => {
                if self.const_ints.contains_key(n) && self.lookup_binding(n).is_none() {
                    return None;
                }
                match self.aliases.get(n) {
                    Some(al) => Some(Cow::Borrowed(al.as_str())),
                    None => Some(Cow::Borrowed(n.as_str())),
                }
            }
            RelAtom::Expr(e) => self.path_key(e),
        }
    }

    fn raw_path_key(e: &Expr) -> Option<Cow<'_, str>> {
        match e {
            Expr::Ident(n, _) => Some(Cow::Borrowed(n.as_str())),
            Expr::Field { target, name, .. } => Some(Cow::Owned(format!(
                "{}.{name}",
                Self::raw_path_key(target)?
            ))),
            _ => None,
        }
    }

    fn paths_overlap(a: &str, b: &str) -> bool {
        a == b
            || a.strip_prefix(b).is_some_and(|r| r.starts_with('.'))
            || b.strip_prefix(a).is_some_and(|r| r.starts_with('.'))
    }

    /// Returns `true` when `e` can read the place `key`.
    fn expr_mentions_path(&self, e: &Expr, key: &str) -> bool {
        match e {
            Expr::Ident(n, _) => {
                Self::paths_overlap(n, key)
                    || self
                        .aliases
                        .get(n)
                        .is_some_and(|a| Self::paths_overlap(a, key))
            }
            Expr::Field { .. } => {
                if let Some(k) = Self::raw_path_key(e) {
                    Self::paths_overlap(&k, key)
                        || self
                            .path_key(e)
                            .is_some_and(|ak| Self::paths_overlap(&ak, key))
                } else if let Expr::Field { target, .. } = e {
                    self.expr_mentions_path(target, key)
                } else {
                    false
                }
            }
            Expr::Unary { expr: target, .. } => self.expr_mentions_path(target, key),
            Expr::Bin { lhs, rhs, .. } => {
                self.expr_mentions_path(lhs, key) || self.expr_mentions_path(rhs, key)
            }
            Expr::Index { target, index, .. } => {
                self.expr_mentions_path(target, key) || self.expr_mentions_path(index, key)
            }
            Expr::Int(..) | Expr::Bool(..) | Expr::Str(..) => false,
            // Any other form can read state through the place; drop it conservatively.
            _ => true,
        }
    }

    fn atom_mentions_path(&self, a: &RelAtom, key: &str) -> bool {
        match a {
            RelAtom::Const(_) => false,
            RelAtom::Ident(n) => {
                Self::paths_overlap(n, key)
                    || self
                        .aliases
                        .get(n)
                        .is_some_and(|al| Self::paths_overlap(al, key))
            }
            RelAtom::Expr(e) => self.expr_mentions_path(e, key),
        }
    }

    fn expr_mentions_root(&self, e: &Expr, root: &str) -> bool {
        self.expr_mentions_path(e, root)
    }

    fn has_active_facts(&self) -> bool {
        !self.rel_facts.is_empty() || !self.aliases.is_empty() || !self.div_defs.is_empty()
    }

    /// Forgets every relational fact and alias that reads the place `key`.
    fn kill_path(&mut self, key: &str) {
        if !self.has_active_facts() {
            return;
        }
        if !self.rel_facts.is_empty() {
            let mut facts = std::mem::take(&mut self.rel_facts);
            facts.retain(|(l, _, r)| {
                !self.atom_mentions_path(l, key) && !self.atom_mentions_path(r, key)
            });
            self.rel_facts = facts;
        }
        if !self.aliases.is_empty() {
            self.aliases
                .retain(|k, v| !Self::paths_overlap(k, key) && !Self::paths_overlap(v, key));
        }
        if !self.div_defs.is_empty() {
            self.div_defs
                .retain(|k, (v, _)| !Self::paths_overlap(k, key) && !Self::paths_overlap(v, key));
        }
    }

    /// Forgets every relational fact and alias that reads `root`.
    fn kill_root(&mut self, root: &str) {
        self.kill_path(root);
    }

    /// Forgets facts about the place `name.fields`, also through a `let` alias of `name`.
    fn kill_place(&mut self, name: &str, fields: &[String]) {
        if !self.has_active_facts() {
            return;
        }
        if fields.is_empty() {
            self.kill_path(name);
            return;
        }
        let suffix = fields.join(".");
        if let Some(a) = self.aliases.get(name).cloned() {
            self.kill_path(&format!("{a}.{suffix}"));
        }
        self.kill_path(&format!("{name}.{suffix}"));
    }

    fn kill_collected_roots(&mut self, mut roots: BTreeSet<String>, args: BTreeSet<String>) {
        for a in args {
            if matches!(
                lookup_local_ty(&self.ty_scopes, &a),
                Some(IrTy::Ref { is_mut: true, .. })
            ) {
                roots.insert(a);
            }
        }
        for r in roots {
            match r.split_once('.') {
                None => self.kill_path(&r),
                Some((name, suffix)) => {
                    if let Some(a) = self.aliases.get(name).cloned() {
                        self.kill_path(&format!("{a}.{suffix}"));
                    }
                    self.kill_path(&r);
                }
            }
        }
    }

    /// Roots that `stmts` can change: assigned roots, `&mut` borrows, and
    /// mutable-reference bindings passed to calls.
    fn kill_roots_of_stmts(&mut self, stmts: &[Stmt]) {
        if !self.has_active_facts() {
            return;
        }
        let mut roots = BTreeSet::new();
        collect_mutated_places_stmts(stmts, &mut roots);
        let mut args = BTreeSet::new();
        collect_call_ident_args_stmts(stmts, &mut args);
        self.kill_collected_roots(roots, args);
    }

    fn kill_roots_of_expr(&mut self, e: &Expr) {
        if !self.has_active_facts() {
            return;
        }
        let mut roots = BTreeSet::new();
        collect_mutated_places_expr(e, &mut roots);
        let mut args = BTreeSet::new();
        collect_call_ident_args_expr(e, &mut args);
        self.kill_collected_roots(roots, args);
    }

    /// Returns `true` when a fact proves `big >= small`.
    fn rel_ge(&self, big: &str, small: &str) -> bool {
        self.rel_facts.iter().any(|(l, op, r)| {
            let (l, r) = (self.atom_path_key(l), self.atom_path_key(r));
            match op {
                BinOp::Ge | BinOp::Gt => l.as_deref() == Some(big) && r.as_deref() == Some(small),
                BinOp::Le | BinOp::Lt => l.as_deref() == Some(small) && r.as_deref() == Some(big),
                _ => false,
            }
        })
    }

    /// Returns `true` when a fact proves `x + y <= max`, from `x <= C - y`,
    /// `y <= C - x`, or `x + y <= C` with `C <= max` (`<` tightens `C` by one).
    fn rel_sum_le(&self, x: &str, y: &str, max: i128) -> bool {
        let c_ok = |c: &Expr, strict: bool| {
            self.int_range(c)
                .is_some_and(|(_, v)| v - i128::from(strict) <= max)
        };
        let pair = |v: Option<&str>, w: Option<&str>| matches!((v, w), (Some(v), Some(w)) if (v == x && w == y) || (v == y && w == x));
        self.rel_facts.iter().any(|(l, op, r)| {
            let (bound, sum, strict) = match op {
                BinOp::Le => (r, l, false),
                BinOp::Lt => (r, l, true),
                BinOp::Ge => (l, r, false),
                BinOp::Gt => (l, r, true),
                _ => return false,
            };
            // `v <= C - w`
            if let RelAtom::Expr(Expr::Bin {
                op: BinOp::Sub,
                lhs: c,
                rhs: w,
                ..
            }) = bound
                && pair(
                    self.atom_path_key(sum).as_deref(),
                    self.path_key(w).as_deref(),
                )
            {
                return c_ok(c, strict);
            }
            // `v + w <= C`
            if let RelAtom::Expr(Expr::Bin {
                op: BinOp::Add,
                lhs: v,
                rhs: w,
                ..
            }) = sum
                && pair(self.path_key(v).as_deref(), self.path_key(w).as_deref())
            {
                return self
                    .atom_int_range(bound)
                    .is_some_and(|(_, val)| val - i128::from(strict) <= max);
            }
            false
        })
    }

    /// Returns `true` when a fact proves `x * y <= max` from `x <= C / y` (or the
    /// mirror form) with non-negative operands and `C <= max`.
    fn rel_prod_le(&self, x: &str, y: &str, max: i128) -> bool {
        self.rel_facts.iter().any(|(l, op, r)| {
            let (bound, v) = match op {
                BinOp::Le => (r, l),
                BinOp::Ge => (l, r),
                _ => return false,
            };
            let RelAtom::Expr(Expr::Bin {
                op: BinOp::Div,
                lhs: c,
                rhs: w,
                ..
            }) = bound
            else {
                return false;
            };
            let (v, w) = (self.atom_path_key(v), self.path_key(w));
            let pair = matches!((v.as_deref(), w.as_deref()), (Some(v), Some(w)) if (v == x && w == y) || (v == y && w == x));
            pair && self.int_range(c).is_some_and(|(lo, hi)| lo >= 0 && hi <= max)
        })
    }

    /// Tightens `(lo, hi)` for the place `key` with every relational fact about it.
    fn tighten_by_facts(&self, key: &str, mut lo: i128, mut hi: i128, depth: u8) -> (i128, i128) {
        if depth == 0 {
            return (lo, hi);
        }
        for (l, op, r) in &self.rel_facts {
            let (op, other) = if self.atom_path_key(l).as_deref() == Some(key) {
                (*op, r)
            } else if self.atom_path_key(r).as_deref() == Some(key) {
                let flipped = match op {
                    BinOp::Lt => BinOp::Gt,
                    BinOp::Le => BinOp::Ge,
                    BinOp::Gt => BinOp::Lt,
                    BinOp::Ge => BinOp::Le,
                    _ => continue,
                };
                (flipped, l)
            } else {
                continue;
            };
            let Some((olo, ohi)) = self.atom_int_range_d(other, depth - 1) else {
                continue;
            };
            match op {
                BinOp::Lt => hi = hi.min(ohi - 1),
                BinOp::Le => hi = hi.min(ohi),
                BinOp::Gt => lo = lo.max(olo + 1),
                BinOp::Ge => lo = lo.max(olo),
                _ => {}
            }
        }
        (lo, hi)
    }

    fn ty_range(ty: &IrTy) -> Option<(i128, i128)> {
        crate::backend_common::int_ty_bounds(ty)
    }

    /// Conservative inclusive value range of an integer expression.
    fn int_range(&self, e: &Expr) -> Option<(i128, i128)> {
        self.int_range_d(e, 3)
    }

    fn atom_int_range(&self, a: &RelAtom) -> Option<(i128, i128)> {
        self.atom_int_range_d(a, 3)
    }

    fn atom_int_range_d(&self, a: &RelAtom, depth: u8) -> Option<(i128, i128)> {
        match a {
            RelAtom::Const(v) => Some((*v, *v)),
            RelAtom::Ident(n) => self.ident_range_d(n, depth),
            RelAtom::Expr(e) => self.int_range_d(e, depth),
        }
    }

    fn ident_range_d(&self, name: &str, depth: u8) -> Option<(i128, i128)> {
        if !self.const_ints.is_empty()
            && let Some(&(_, v)) = self.const_ints.get(name)
        {
            return Some((v, v));
        }
        let ty = if let Some(ty) = lookup_local_ty(&self.ty_scopes, name) {
            ty
        } else if let Some(ty) = self.ty_ctx.consts_ty.get(name) {
            ty.clone()
        } else if self.ty_ctx.tagged_variants.contains_key(name) {
            return None;
        } else {
            IrTy::U64
        };
        let (mut lo, mut hi) = Self::ty_range(&ty)?;
        if let Some((fact, _)) = self.lookup_fact(name) {
            lo = if fact.ge_zero { lo.max(0) } else { lo };
            lo = if fact.gt_zero { lo.max(1) } else { lo };
            hi = fact.max_inclusive.map_or(hi, |m| hi.min(i128::from(m)));
            if let Some(m) = fact.min_i128 {
                lo = lo.max(m);
            }
            if let Some(m) = fact.max_i128 {
                hi = hi.min(m);
            }
        }
        if self.rel_facts.is_empty() {
            return Some((lo, hi));
        }
        let key = self.aliases.get(name).map_or(name, String::as_str);
        Some(self.tighten_by_facts(key, lo, hi, depth))
    }

    fn int_range_d(&self, e: &Expr, depth: u8) -> Option<(i128, i128)> {
        if let Expr::Int(v, _) = e {
            let v = i128::from(*v);
            return Some((v, v));
        }
        if let Expr::Unary {
            op: UnOp::Neg,
            expr: inner,
            ..
        } = e
            && let Expr::Int(v, _) = inner.as_ref()
        {
            let v = -i128::from(*v);
            return Some((v, v));
        }
        if !self.const_ints.is_empty()
            && let Some(v) = eval_const_int_i128(e, true, self.const_ints)
                .or_else(|| eval_const_int_i128(e, false, self.const_ints))
        {
            return Some((v, v));
        }
        if let Expr::Ident(name, _) = e {
            return self.ident_range_d(name, depth);
        }
        // A literal expression such as `~3` or `0 - 4` is negative in a signed
        // type and large in an unsigned type, so its range is unknown here.
        // The `if` and `match` arms below take the range of each branch.
        if !matches!(e, Expr::If { .. } | Expr::Match { .. })
            && crate::backend_common::is_int_literal_expr(e)
            && crate::backend_common::literal_value(e).is_none_or(|v| v < 0)
        {
            return None;
        }
        let ty = infer_ir_expr_ty(e, &self.ty_scopes, self.ty_ctx);
        let by_ty = Self::ty_range(&ty);
        match e {
            Expr::Field { .. } => {
                let (lo, hi) = by_ty?;
                if self.rel_facts.is_empty() {
                    return Some((lo, hi));
                }
                match self.path_key(e) {
                    Some(key) => Some(self.tighten_by_facts(&key, lo, hi, depth)),
                    None => Some((lo, hi)),
                }
            }
            Expr::Bin { op, lhs, rhs, .. } => {
                let (lo, hi) = by_ty?;
                let l = self.int_range_d(lhs, depth);
                let r = self.int_range_d(rhs, depth);
                let out = match (op, l, r) {
                    (BinOp::BitAnd, Some((llo, lhi)), Some((rlo, rhi))) => {
                        if llo >= 0 && rlo >= 0 {
                            Some((0, lhi.min(rhi)))
                        } else if rlo >= 0 {
                            Some((0, rhi))
                        } else if llo >= 0 {
                            Some((0, lhi))
                        } else {
                            None
                        }
                    }
                    (BinOp::Shr, Some((llo, lhi)), Some((rlo, _))) if llo >= 0 && rlo >= 0 => {
                        Some((0, lhi >> rlo.min(127)))
                    }
                    (BinOp::Shl, Some((llo, lhi)), Some((rlo, rhi)))
                        if llo >= 0 && rlo >= 0 && rhi < 64 && lhi <= (hi >> rhi) =>
                    {
                        Some((llo << rlo, lhi << rhi))
                    }
                    (BinOp::Rem, Some((llo, lhi)), Some((rlo, rhi))) if llo >= 0 && rlo > 0 => {
                        Some((0, lhi.min(rhi - 1)))
                    }
                    (BinOp::Div, Some((llo, lhi)), Some((rlo, _))) if llo >= 0 && rlo > 0 => {
                        Some((llo / rlo.max(1), lhi / rlo))
                    }
                    (BinOp::Add, Some((a, b)), Some((c, d))) => Some((a + c, b + d)),
                    (BinOp::Sub, Some((a, b)), Some((c, d))) => Some((a - d, b - c)),
                    (BinOp::Mul, Some((a, b)), Some((c, d))) => {
                        let ps = [
                            a.saturating_mul(c),
                            a.saturating_mul(d),
                            b.saturating_mul(c),
                            b.saturating_mul(d),
                        ];
                        Some((
                            ps.iter().copied().min().unwrap_or(0),
                            ps.iter().copied().max().unwrap_or(0),
                        ))
                    }
                    _ => None,
                };
                // A checked `+ - *` traps outside its type, so its value stays in the type.
                Some(out.map_or((lo, hi), |(a, b)| (a.max(lo), b.min(hi))))
            }
            _ => by_ty,
        }
    }

    /// Value range of a `let` initializer; an `if` value takes the union of its
    /// branch values, each under its branch condition.
    fn let_range(&mut self, e: &Expr) -> Option<(i128, i128)> {
        let Expr::If {
            cond,
            then_body,
            else_body,
            ..
        } = e
        else {
            return self.int_range(e);
        };
        if else_body.is_empty() {
            return self.int_range(e);
        }
        let mut acc: Option<(i128, i128)> = None;
        for (body, truth) in [(then_body, true), (else_body, false)] {
            if block_diverges(body) {
                continue;
            }
            let [Stmt::Expr(tail)] = body.as_slice() else {
                return self.int_range(e);
            };
            let saved_len = self.rel_facts.len();
            self.assume(cond, truth);
            let r = self.let_range(tail);
            self.rel_facts.truncate(saved_len);
            let (lo, hi) = r?;
            acc = Some(acc.map_or((lo, hi), |(a, b)| (a.min(lo), b.max(hi))));
        }
        acc
    }

    /// Returns `true` when `lhs op rhs` (`+`, `-`, `*`) cannot leave the type `w`.
    /// Returns `true` when `e` is `(x / c) * c` (or `c * (x / c)`) for the place `x`
    /// and one positive constant `c`, so that `0 <= x - e <= x`.
    fn is_floor_multiple_of(&self, e: &Expr, x: &Expr) -> bool {
        let Expr::Bin {
            op: BinOp::Mul,
            lhs,
            rhs,
            ..
        } = e
        else {
            return false;
        };
        let Some(xk) = self.path_key(x) else {
            return false;
        };
        let single = |e: &Expr| match self.int_range(e) {
            Some((lo, hi)) if lo == hi && lo > 0 => Some(lo),
            _ => None,
        };
        [(lhs, rhs), (rhs, lhs)].into_iter().any(|(q, c)| {
            if let Expr::Ident(qn, _) = &**q
                && let Some((k, d)) = self.div_defs.get(qn)
            {
                return k == &xk && single(c) == Some(*d);
            }
            let Expr::Bin {
                op: BinOp::Div,
                lhs: n,
                rhs: d,
                ..
            } = &**q
            else {
                return false;
            };
            let same_const = matches!((single(c), single(d)), (Some(a), Some(b)) if a == b);
            same_const && self.path_key(n).as_deref() == Some(xk.as_ref())
        })
    }

    fn arith_in_range(&self, op: BinOp, lhs: &Expr, rhs: &Expr, w: &IrTy) -> bool {
        let Some((wlo, whi)) = Self::ty_range(w) else {
            return true;
        };
        if let (Some((a, b)), Some((c, d))) = (self.int_range(lhs), self.int_range(rhs)) {
            let (lo, hi) = match op {
                BinOp::Add => (a + c, b + d),
                BinOp::Sub => (a - d, b - c),
                _ => {
                    let ps = [
                        a.saturating_mul(c),
                        a.saturating_mul(d),
                        b.saturating_mul(c),
                        b.saturating_mul(d),
                    ];
                    (
                        ps.iter().copied().min().unwrap_or(0),
                        ps.iter().copied().max().unwrap_or(0),
                    )
                }
            };
            if lo >= wlo && hi <= whi {
                return true;
            }
            if op == BinOp::Sub && a >= 0 && self.is_floor_multiple_of(rhs, lhs) {
                return true;
            }
            if !self.rel_facts.is_empty() {
                let (x, y) = (self.path_key(lhs), self.path_key(rhs));
                match (op, x.as_deref(), y.as_deref()) {
                    (BinOp::Sub, Some(x), Some(y)) if c >= 0 => {
                        return self.rel_ge(x, y) && b - c <= whi;
                    }
                    (BinOp::Add, Some(x), Some(y)) if a >= 0 && c >= 0 => {
                        return self.rel_sum_le(x, y, whi);
                    }
                    (BinOp::Mul, Some(x), Some(y)) if a >= 0 && c >= 0 => {
                        return self.rel_prod_le(x, y, whi);
                    }
                    _ => {}
                }
            }
        }
        false
    }

    fn place_expr(name: &str, fields: &[String], span: Span) -> Expr {
        let mut e = Expr::Ident(name.to_owned(), span);
        for f in fields {
            e = Expr::Field {
                target: Box::new(e),
                name: f.clone(),
                span,
            };
        }
        e
    }

    /// Checks `target op= value` for `+=`, `-=`, and `*=` on an integer place of type `ty`.
    fn check_compound_site(
        &mut self,
        op: AssignOp,
        target: &Expr,
        ty: &IrTy,
        value: &Expr,
        span: Span,
    ) {
        if Self::ty_range(ty).is_none() {
            return;
        }
        self.sites_checked += 1;
        self.arith_sites.insert(span_key(span), ty.clone());
        let bin = match op {
            AssignOp::Add => BinOp::Add,
            AssignOp::Sub => BinOp::Sub,
            _ => BinOp::Mul,
        };
        if self.arith_in_range(bin, target, value, ty) {
            self.proven.insert(span_key(span));
        } else if self.errs.is_some() {
            let name = match op {
                AssignOp::Add => "add",
                AssignOp::Sub => "sub",
                _ => "mul",
            };
            self.emit_violation(
                span,
                format!(
                    "Compound '{}' can overflow {ty:?} in '@no_trap'; guard it, or use 'x = wrap_{name}(x, y)'.",
                    op.as_str()
                ),
            );
        }
    }

    fn check_arith_site(&mut self, op: BinOp, lhs: &Expr, rhs: &Expr, w: &IrTy, span: Span) {
        self.arith_sites.insert(span_key(span), w.clone());
        self.sites_checked += 1;
        if self.arith_in_range(op, lhs, rhs, w) {
            self.proven.insert(span_key(span));
        } else if self.errs.is_some() {
            let name = match op {
                BinOp::Add => "add",
                BinOp::Sub => "sub",
                _ => "mul",
            };
            self.emit_violation(
                span,
                format!(
                    "Integer '{}' can overflow {w:?} in '@no_trap'; guard the operands with 'requires ... else' or use wrap_{name}.",
                    op.as_str()
                ),
            );
        }
    }

    fn is_safe_div_rem(&self, lhs: &Expr, lhs_ty: &IrTy, rhs: &Expr, rhs_ty: &IrTy) -> bool {
        let is_signed = is_signed_ir_int(lhs_ty) || is_signed_ir_int(rhs_ty);
        if !is_signed {
            if let Some(v) = eval_const_unsigned(rhs, self.const_ints) {
                return v != 0;
            }
            if let Expr::Ident(name, _) = rhs
                && let Some((fact, ty)) = self.lookup_fact(name)
                && is_unsigned_ir_int(&ty)
            {
                return fact.non_zero || fact.gt_zero || fact.unsigned_lt_zero;
            }
            return false;
        }
        let signed_ty = if is_signed_ir_int(lhs_ty) {
            lhs_ty
        } else {
            rhs_ty
        };
        if let Some(v) = eval_const_int_i128(rhs, true, self.const_ints) {
            if v == 0 {
                return false;
            }
            return v != -1 || lhs_is_literal_not_t_min(lhs, signed_ty, self.const_ints);
        }
        if let Expr::Ident(name, _) = rhs
            && let Some((fact, _)) = self.lookup_fact(name)
        {
            return fact.gt_zero
                || (fact.non_zero && fact.not_neg_one)
                || (fact.non_zero && lhs_is_literal_not_t_min(lhs, signed_ty, self.const_ints));
        }
        false
    }

    fn is_bounded_unsigned_expr(&self, expr: &Expr, limit_exclusive: u128) -> bool {
        if let Some(v) = eval_const_nonneg_u64(expr, self.const_ints) {
            return u128::from(v) < limit_exclusive;
        }
        if let Expr::Bin {
            op: BinOp::BitAnd,
            lhs,
            rhs,
            ..
        } = expr
        {
            let lty = infer_ir_expr_ty(lhs, &self.ty_scopes, self.ty_ctx);
            if is_unsigned_ir_int(&lty)
                && let Some(m) = eval_const_unsigned(rhs, self.const_ints)
            {
                return limit_exclusive > 0 && u128::from(m) < limit_exclusive;
            }
        }
        if let Expr::Bin {
            op: BinOp::Rem,
            lhs,
            rhs,
            ..
        } = expr
        {
            let lty = infer_ir_expr_ty(lhs, &self.ty_scopes, self.ty_ctx);
            if is_unsigned_ir_int(&lty)
                && let Some(k) = eval_const_unsigned(rhs, self.const_ints)
            {
                return k > 0 && u128::from(k) <= limit_exclusive;
            }
        }
        if let Expr::Ident(name, _) = expr
            && let Some((fact, ty)) = self.lookup_fact(name)
        {
            if is_unsigned_ir_int(&ty) {
                return fact.unsigned_lt_zero
                    || (limit_exclusive > 0
                        && fact
                            .max_inclusive
                            .is_some_and(|m| u128::from(m) < limit_exclusive));
            }
            if is_signed_ir_int(&ty) {
                return limit_exclusive > 0
                    && fact.ge_zero
                    && fact
                        .max_inclusive
                        .is_some_and(|m| u128::from(m) < limit_exclusive);
            }
        }
        false
    }

    fn check_index_bounds(&mut self, target_ty: &IrTy, index: &Expr, span: Span) {
        self.sites_checked += 1;
        let mut cur = target_ty.clone();
        while let IrTy::Ref { inner, .. } = cur {
            cur = *inner;
        }
        let IrTy::Array(_, len) = cur else {
            self.emit_violation(
                span,
                "Indexing non-array value is forbidden in '@no_trap'; use arr_get/slice_get."
                    .to_owned(),
            );
            return;
        };
        if !self.is_bounded_unsigned_expr(index, len as u128) {
            self.emit_violation(
                span,
                format!(
                    "Unchecked array index on length {len} in '@no_trap'; guard index, mask, or use arr_get/slice_get."
                ),
            );
        }
    }

    fn check_div_rem_site(
        &mut self,
        lhs: &Expr,
        lhs_ty: &IrTy,
        rhs: &Expr,
        span: Span,
        is_rem: bool,
    ) {
        self.sites_checked += 1;
        let rhs_ty = infer_ir_expr_ty(rhs, &self.ty_scopes, self.ty_ctx);
        if !self.is_safe_div_rem(lhs, lhs_ty, rhs, &rhs_ty) {
            let helper = match (
                is_signed_ir_int(lhs_ty) || is_signed_ir_int(&rhs_ty),
                is_rem,
            ) {
                (false, false) => "sn-base::math::trap_div_u64",
                (false, true) => "sn-base::math::trap_rem_u64",
                (true, false) => "sn-base::math::trap_div_i64",
                (true, true) => "sn-base::math::trap_rem_i64",
            };
            self.emit_violation(
                span,
                format!(
                    "Unchecked {} in '@no_trap'; guard divisor or use {helper}.",
                    if is_rem { "remainder" } else { "division" }
                ),
            );
        }
    }

    fn check_shift_site(&mut self, lhs_ty: &IrTy, rhs: &Expr, span: Span) {
        self.sites_checked += 1;
        let width = ir_int_bit_width(lhs_ty);
        if !self.is_bounded_unsigned_expr(rhs, u128::from(width)) {
            self.emit_violation(
                span,
                format!("Unmasked shift in '@no_trap'; mask or guard shift count to < {width}."),
            );
        }
    }

    fn check_expr(&mut self, expr: &Expr) {
        match expr {
            Expr::Int(_, _) | Expr::Bool(_, _) | Expr::Str(_, _) | Expr::Ident(_, _) => {}
            Expr::Bin {
                op: op @ (BinOp::And | BinOp::Or),
                lhs,
                rhs,
                ..
            } => {
                // The right operand runs only when the left operand decides nothing.
                self.check_expr(lhs);
                let saved = (self.rel_facts.clone(), self.aliases.clone());
                self.assume(lhs, *op == BinOp::And);
                self.check_expr(rhs);
                (self.rel_facts, self.aliases) = saved;
                self.kill_roots_of_expr(rhs);
            }
            Expr::Bin { op, lhs, rhs, span } => {
                self.check_expr(lhs);
                self.check_expr(rhs);
                match op {
                    BinOp::Div | BinOp::Rem if self.errs.is_some() => {
                        let lhs_ty = infer_ir_expr_ty(lhs, &self.ty_scopes, self.ty_ctx);
                        self.check_div_rem_site(lhs, &lhs_ty, rhs, *span, *op == BinOp::Rem);
                    }
                    BinOp::Shl | BinOp::Shr if self.errs.is_some() => {
                        let lhs_ty = infer_ir_expr_ty(lhs, &self.ty_scopes, self.ty_ctx);
                        self.check_shift_site(&lhs_ty, rhs, *span);
                    }
                    BinOp::Add | BinOp::Sub | BinOp::Mul => {
                        let lt = infer_ir_expr_ty(lhs, &self.ty_scopes, self.ty_ctx);
                        let rt = infer_ir_expr_ty(rhs, &self.ty_scopes, self.ty_ctx);
                        if is_ir_int(&lt) && is_ir_int(&rt) {
                            let w = ir_arith_ty(lhs, &lt, rhs, &rt, &self.ty_scopes);
                            self.check_arith_site(*op, lhs, rhs, &w, *span);
                        }
                    }
                    _ => {}
                }
            }
            Expr::Unary {
                op: UnOp::Neg,
                expr: inner,
                span,
            } => {
                self.check_expr(inner);
                let ty = infer_ir_expr_ty(inner, &self.ty_scopes, self.ty_ctx);
                if is_signed_ir_int(&ty) && !crate::backend_common::is_int_literal_expr(inner) {
                    self.arith_sites.insert(span_key(*span), ty.clone());
                    if self.errs.is_some() {
                        self.sites_checked += 1;
                        let lo = Self::ty_range(&ty).map_or(0, |b| b.0);
                        if self.int_range(inner).is_none_or(|(a, _)| a <= lo) {
                            self.emit_violation(
                                *span,
                                format!(
                                    "Unary '-' can overflow {ty:?} in '@no_trap'; guard the operand with 'requires ... else' or use wrap_sub(0, x)."
                                ),
                            );
                        }
                    }
                }
            }
            Expr::Unary { expr: inner, .. }
            | Expr::Borrow { target: inner, .. }
            | Expr::Field { target: inner, .. }
            | Expr::ArrayRepeat { value: inner, .. } => self.check_expr(inner),
            Expr::Index {
                target,
                index,
                span,
            } => {
                self.check_expr(target);
                self.check_expr(index);
                if self.errs.is_some() {
                    let tgt_ty = infer_ir_expr_ty(target, &self.ty_scopes, self.ty_ctx);
                    self.check_index_bounds(&tgt_ty, index, *span);
                }
            }
            Expr::ArrayLit(elems, _) => {
                for e in elems {
                    self.check_expr(e);
                }
            }
            Expr::StructLit { fields, .. } => {
                for (_, v) in fields {
                    self.check_expr(v);
                }
            }
            Expr::Call {
                callee, args, span, ..
            } => {
                for a in args {
                    self.check_expr(a);
                }
                if self.errs.is_some() {
                    let is_builtin = matches!(
                        callee.as_str(),
                        "Ok" | "Err"
                            | "Some"
                            | "handle_new"
                            | "Handle::new"
                            | "ct_eq"
                            | "unlock"
                            | "drop_guard"
                    ) || self.ty_ctx.tagged_variants.contains_key(callee)
                        || self
                            .ty_ctx
                            .enum_variants
                            .values()
                            .any(|vs| vs.iter().any(|v| v == callee));
                    if !is_builtin {
                        let root = callee.split("::").next().unwrap_or(callee);
                        let is_declared_or_imported =
                            self.ty_ctx.fn_sigs.contains_key(callee) || self.imports.contains(root);
                        if is_declared_or_imported {
                            self.sites_checked += 1;
                            if !self.no_trap_callees.contains(callee) {
                                self.emit_violation(
                                    *span,
                                    format!(
                                        "Call to non-'@no_trap' function '{callee}' is forbidden inside '@no_trap' function '{}'. Hint: remove '@no_trap' from '{}' or mark '{callee}' with '@no_trap' (use '@trusted_extern @no_trap' if extern).",
                                        self.fn_name, self.fn_name
                                    ),
                                );
                            }
                        }
                    }
                }
                self.kill_roots_of_expr(expr);
            }
            Expr::MethodCall {
                receiver,
                method,
                args,
                span,
            } => {
                self.check_expr(receiver);
                for a in args {
                    self.check_expr(a);
                }
                self.kill_roots_of_expr(expr);
                if self.errs.is_some() {
                    let rty = infer_ir_expr_ty(receiver, &self.ty_scopes, self.ty_ctx);
                    let is_handle_builtin = matches!(rty, IrTy::Handle(_))
                        && matches!(method.as_str(), "index" | "generation" | "is_valid");
                    if !is_handle_builtin {
                        self.sites_checked += 1;
                        self.emit_violation(
                            *span,
                            format!("Method call '{method}' is not verified '@no_trap'."),
                        );
                    }
                }
            }
            Expr::Try(inner, span) => {
                self.check_expr(inner);
                if self.errs.is_some() {
                    self.sites_checked += 1;
                    let ity = infer_ir_expr_ty(inner, &self.ty_scopes, self.ty_ctx);
                    let ok = match (&ity, self.fn_ret_ty) {
                        (IrTy::Option(_), IrTy::Option(_)) => true,
                        (IrTy::Result(_, e_in), IrTy::Result(_, e_out)) => e_in == e_out,
                        _ => false,
                    };
                    if !ok {
                        self.emit_violation(
                            *span,
                            format!(
                                "Operator '?' type {} does not match enclosing return type {} in '@no_trap'.",
                                format_ir_ty_surface(&ity),
                                format_ir_ty_surface(self.fn_ret_ty)
                            ),
                        );
                    }
                }
            }
            Expr::If {
                cond,
                then_body,
                else_body,
                ..
            } => {
                self.check_expr(cond);
                let saved = (self.rel_facts.clone(), self.aliases.clone());
                self.assume(cond, true);
                self.push_scope();
                self.check_stmts(then_body);
                self.pop_scope();
                (self.rel_facts, self.aliases) = saved.clone();
                self.assume(cond, false);
                self.push_scope();
                self.check_stmts(else_body);
                self.pop_scope();
                (self.rel_facts, self.aliases) = saved;
                self.kill_roots_of_stmts(then_body);
                self.kill_roots_of_stmts(else_body);
            }
            Expr::Loop { body, .. } => {
                self.kill_roots_of_stmts(body);
                let saved = (self.rel_facts.clone(), self.aliases.clone());
                self.push_scope();
                self.check_stmts(body);
                self.pop_scope();
                (self.rel_facts, self.aliases) = saved;
                self.kill_roots_of_stmts(body);
            }
            Expr::Match {
                scrutinee, arms, ..
            } => {
                self.check_expr(scrutinee);
                let scr_ty = infer_ir_expr_ty(scrutinee, &self.ty_scopes, self.ty_ctx);
                let saved = (self.rel_facts.clone(), self.aliases.clone());
                for arm in arms {
                    (self.rel_facts, self.aliases) = saved.clone();
                    self.push_scope();
                    if let Some(binding) = &arm.binding {
                        let bty = match (&scr_ty, arm.pat.as_str()) {
                            (IrTy::Option(inner), "Some") => (**inner).clone(),
                            (IrTy::Result(ok, _), "Ok") => (**ok).clone(),
                            (IrTy::Result(_, err), "Err") => (**err).clone(),
                            _ => self
                                .ty_ctx
                                .tagged_variant_payloads
                                .get(&arm.pat)
                                .cloned()
                                .unwrap_or(IrTy::U64),
                        };
                        let fact = VarFact {
                            ge_zero: is_unsigned_ir_int(&bty),
                            ..VarFact::default()
                        };
                        self.kill_root(binding);
                        self.bind(binding, bty, fact);
                    }
                    self.check_expr(&arm.expr);
                    self.pop_scope();
                }
                (self.rel_facts, self.aliases) = saved;
                self.kill_roots_of_expr(expr);
            }
        }
    }

    fn check_stmts(&mut self, stmts: &[Stmt]) {
        for st in stmts {
            match st {
                Stmt::Let {
                    name, ty, value, ..
                } => {
                    self.check_expr(value);
                    let binding_ty = ty
                        .as_ref()
                        .map(IrTy::from_surface)
                        .unwrap_or_else(|| infer_ir_expr_ty(value, &self.ty_scopes, self.ty_ctx));
                    let is_mutated = self.mutated_roots.contains(name);
                    let mut fact = VarFact::default();
                    if !is_mutated && is_unsigned_ir_int(&binding_ty) {
                        fact.ge_zero = true;
                        match value {
                            Expr::Bin {
                                op: BinOp::BitAnd,
                                lhs,
                                rhs,
                                ..
                            } => {
                                let lty = infer_ir_expr_ty(lhs, &self.ty_scopes, self.ty_ctx);
                                if is_unsigned_ir_int(&lty)
                                    && let Some(m) = eval_const_unsigned(rhs, self.const_ints)
                                {
                                    fact.tighten_max(m);
                                }
                            }
                            Expr::Bin {
                                op: BinOp::Rem,
                                lhs,
                                rhs,
                                ..
                            } => {
                                let lty = infer_ir_expr_ty(lhs, &self.ty_scopes, self.ty_ctx);
                                if is_unsigned_ir_int(&lty)
                                    && let Some(k) = eval_const_unsigned(rhs, self.const_ints)
                                    && k > 0
                                {
                                    fact.tighten_max(k - 1);
                                }
                            }
                            _ => {}
                        }
                    }
                    let range = if is_ir_int(&binding_ty) {
                        self.let_range(value)
                    } else {
                        None
                    };
                    let ty_bounds = Self::ty_range(&binding_ty);
                    if !is_mutated && let Some((lo, hi)) = range {
                        if lo >= 0
                            && let Ok(hi_u) = u64::try_from(hi)
                        {
                            fact.ge_zero = true;
                            fact.tighten_max(hi_u);
                            if lo > 0 {
                                fact.gt_zero = true;
                                fact.non_zero = true;
                                fact.not_neg_one = true;
                            }
                        }
                        if let Some((tlo, thi)) = ty_bounds {
                            if lo > tlo {
                                fact.min_i128 = Some(lo);
                            }
                            if hi < thi {
                                fact.max_i128 = Some(hi);
                            }
                        }
                    }
                    let alias = if !is_mutated {
                        self.path_key(value).map(Cow::into_owned)
                    } else {
                        None
                    };
                    self.kill_root(name);
                    self.bind(name, binding_ty, fact);
                    if is_mutated && let (Some((lo, hi)), Some((tlo, thi))) = (range, ty_bounds) {
                        if lo > tlo {
                            self.rel_facts.push((
                                RelAtom::Ident(name.clone()),
                                BinOp::Ge,
                                RelAtom::Const(lo),
                            ));
                        }
                        if hi < thi {
                            self.rel_facts.push((
                                RelAtom::Ident(name.clone()),
                                BinOp::Le,
                                RelAtom::Const(hi),
                            ));
                        }
                    }
                    if let Some(key) = alias {
                        self.aliases.insert(name.clone(), key);
                    }
                    if !is_mutated
                        && let Expr::Bin {
                            op: BinOp::Div,
                            lhs: n,
                            rhs: d,
                            ..
                        } = value
                        && let Some(k) = self.path_key(n)
                        && !Self::paths_overlap(&k, name)
                        && let Some((c, c2)) = self.int_range(d)
                        && c == c2
                        && c > 0
                    {
                        let k = k.into_owned();
                        self.div_defs.insert(name.clone(), (k, c));
                    }
                }
                Stmt::Assign {
                    name,
                    fields,
                    op,
                    value,
                    span,
                } => {
                    self.check_expr(value);
                    match op {
                        AssignOp::Div | AssignOp::Rem if self.errs.is_some() => {
                            let lhs_ty = self.resolve_field_path_ty(name, fields);
                            let lhs_dummy = Expr::Ident(name.clone(), *span);
                            self.check_div_rem_site(
                                &lhs_dummy,
                                &lhs_ty,
                                value,
                                *span,
                                *op == AssignOp::Rem,
                            );
                        }
                        AssignOp::Shl | AssignOp::Shr if self.errs.is_some() => {
                            let lhs_ty = self.resolve_field_path_ty(name, fields);
                            self.check_shift_site(&lhs_ty, value, *span);
                        }
                        AssignOp::Add | AssignOp::Sub | AssignOp::Mul => {
                            let lhs_ty = self.resolve_field_path_ty(name, fields);
                            let place = Self::place_expr(name, fields, *span);
                            self.check_compound_site(*op, &place, &lhs_ty, value, *span);
                        }
                        _ => {}
                    }
                    self.kill_place(name, fields);
                }
                Stmt::IndexAssign {
                    name,
                    fields,
                    index,
                    op,
                    value,
                    span,
                } => {
                    self.check_expr(index);
                    self.check_expr(value);
                    let need_elem = matches!(op, AssignOp::Add | AssignOp::Sub | AssignOp::Mul);
                    if self.errs.is_some() || need_elem {
                        let tgt_ty = self.resolve_field_path_ty(name, fields);
                        if self.errs.is_some() {
                            self.check_index_bounds(&tgt_ty, index, *span);
                        }
                        let elem_ty = {
                            let mut cur = tgt_ty;
                            while let IrTy::Ref { inner, .. } = cur {
                                cur = *inner;
                            }
                            match cur {
                                IrTy::Array(inner, _) => *inner,
                                _ => IrTy::U64,
                            }
                        };
                        match op {
                            AssignOp::Div | AssignOp::Rem if self.errs.is_some() => {
                                let lhs_dummy = Expr::Ident(name.clone(), *span);
                                self.check_div_rem_site(
                                    &lhs_dummy,
                                    &elem_ty,
                                    value,
                                    *span,
                                    *op == AssignOp::Rem,
                                );
                            }
                            AssignOp::Shl | AssignOp::Shr if self.errs.is_some() => {
                                self.check_shift_site(&elem_ty, value, *span);
                            }
                            AssignOp::Add | AssignOp::Sub | AssignOp::Mul => {
                                let place = Expr::Index {
                                    target: Box::new(Self::place_expr(name, fields, *span)),
                                    index: Box::new(index.clone()),
                                    span: *span,
                                };
                                self.check_compound_site(*op, &place, &elem_ty, value, *span);
                            }
                            _ => {}
                        }
                    }
                    self.kill_place(name, fields);
                }
                Stmt::While { cond, body, .. } => {
                    self.kill_roots_of_stmts(body);
                    self.check_expr(cond);
                    let saved = (self.rel_facts.clone(), self.aliases.clone());
                    self.assume(cond, true);
                    self.push_scope();
                    self.check_stmts(body);
                    self.pop_scope();
                    (self.rel_facts, self.aliases) = saved;
                    self.kill_roots_of_stmts(body);
                }
                Stmt::ForRange {
                    var,
                    start,
                    end,
                    body,
                    ..
                } => {
                    self.check_expr(start);
                    self.check_expr(end);
                    let (loop_ty, literal) =
                        for_loop_var(var, start, end, body, &self.ty_scopes, self.ty_ctx);
                    let mut fact = VarFact::default();
                    if !self.mutated_roots.contains(var)
                        && eval_const_nonneg_u64(start, self.const_ints) == Some(0)
                        && let Some(k) = eval_const_nonneg_u64(end, self.const_ints)
                    {
                        fact.ge_zero = true;
                        if k == 0 {
                            fact.unsigned_lt_zero = true;
                        } else {
                            fact.tighten_max(k - 1);
                        }
                    }
                    self.kill_roots_of_stmts(body);
                    let saved = (self.rel_facts.clone(), self.aliases.clone());
                    self.push_scope();
                    self.kill_root(var);
                    self.bind(var, loop_ty.clone(), fact);
                    if let Some(scope) = self.ty_scopes.last_mut() {
                        crate::backend_common::bind_for_var(scope, var, loop_ty, literal);
                    }
                    if !self.mutated_roots.contains(var) {
                        let mut body_roots = BTreeSet::new();
                        collect_mutated_roots_stmts(body, &mut body_roots);
                        if body_roots.iter().all(|r| {
                            !self.expr_mentions_root(start, r) && !self.expr_mentions_root(end, r)
                        }) {
                            let v = RelAtom::Ident(var.clone());
                            self.rel_facts
                                .push((v.clone(), BinOp::Ge, RelAtom::from_expr(start)));
                            self.rel_facts.push((v, BinOp::Lt, RelAtom::from_expr(end)));
                        }
                    }
                    self.check_stmts(body);
                    self.pop_scope();
                    (self.rel_facts, self.aliases) = saved;
                    self.kill_roots_of_stmts(body);
                }
                Stmt::Return { value, .. } => {
                    if let Some(v) = value {
                        self.check_expr(v);
                    }
                }
                Stmt::Expr(e) => {
                    self.check_expr(e);
                    if let Expr::If {
                        cond,
                        then_body,
                        else_body,
                        ..
                    } = e
                    {
                        let (td, ed) = (block_diverges(then_body), block_diverges(else_body));
                        if td && !ed {
                            self.assume(cond, false);
                        } else if ed && !td && !else_body.is_empty() {
                            self.assume(cond, true);
                        }
                    }
                }
                Stmt::Break(_) | Stmt::Continue(_) => {}
            }
        }
    }
}

fn check_no_trap_module(
    functions: &mut [FnIr],
    consts: &[ConstIr],
    externs: &[ExternIr],
    ty_ctx: &IrTypeCtx,
    imports: &BTreeSet<String>,
    file: &str,
    errs: &mut Vec<Diagnostic>,
) -> usize {
    let has_no_trap = functions.iter().any(|f| f.attrs.is_no_trap);
    let mut no_trap_callees = BTreeSet::new();
    if has_no_trap {
        for f in functions.iter() {
            if f.attrs.is_no_trap || is_allowlisted_no_trap_stdlib_fn(&f.origin_module, &f.name) {
                no_trap_callees.insert(f.name.clone());
            }
        }
        for ex in externs {
            if ex.attrs.is_no_trap && ex.attrs.is_trusted_extern {
                no_trap_callees.insert(ex.name.clone());
            }
        }
    }
    let mut const_ints: BTreeMap<String, (bool, i128)> = BTreeMap::new();
    for c in consts {
        let is_signed = is_signed_ir_int(&c.ty);
        if !is_signed && !is_unsigned_ir_int(&c.ty) {
            continue;
        }
        let val = match &c.value {
            Expr::Int(v, _) => Some(i128::from(*v)),
            Expr::Unary {
                op: UnOp::Neg,
                expr: inner,
                ..
            } if is_signed => match inner.as_ref() {
                Expr::Int(v, _) => Some(-i128::from(*v)),
                _ => None,
            },
            _ => None,
        };
        if let Some(v) = val {
            const_ints.insert(c.name.clone(), (is_signed, v));
        }
    }

    let mut mutated_roots = BTreeSet::new();
    let mut id_scopes: Vec<BTreeMap<String, BindingId>> = vec![BTreeMap::new()];
    let mut ty_scopes: Vec<BTreeMap<String, IrTy>> = vec![BTreeMap::new()];
    let mut facts: Vec<VarFact> = Vec::new();
    let mut rel_facts: Vec<(RelAtom, BinOp, RelAtom)> = Vec::new();
    let mut aliases: BTreeMap<String, String> = BTreeMap::new();
    let mut div_defs: BTreeMap<String, (String, i128)> = BTreeMap::new();

    let mut total_sites = 0usize;
    for f in functions.iter_mut() {
        // Every function runs the range prover so backends can drop proven traps; only
        // `@no_trap` functions report violations.
        let report = f.attrs.is_no_trap;
        mutated_roots.clear();
        collect_mutated_roots_stmts(&f.body, &mut mutated_roots);
        id_scopes.truncate(1);
        if let Some(root) = id_scopes.first_mut() {
            root.clear();
        } else {
            id_scopes.push(BTreeMap::new());
        }
        ty_scopes.truncate(1);
        if let Some(root) = ty_scopes.first_mut() {
            root.clear();
        } else {
            ty_scopes.push(BTreeMap::new());
        }
        facts.clear();
        rel_facts.clear();
        aliases.clear();
        div_defs.clear();
        let mut ctx = NoTrapCtx {
            file,
            fn_name: &f.name,
            fn_ret_ty: &f.ret_ty,
            ty_ctx,
            imports,
            no_trap_callees: &no_trap_callees,
            const_ints: &const_ints,
            mutated_roots,
            next_bid: 0,
            id_scopes,
            ty_scopes,
            facts,
            rel_facts,
            aliases,
            div_defs,
            sites_checked: 0,
            errs: if report { Some(&mut *errs) } else { None },
            proven: BTreeSet::new(),
            arith_sites: BTreeMap::new(),
        };
        for (pname, pty, _) in &f.params {
            let fact = VarFact {
                ge_zero: is_unsigned_ir_int(pty),
                ..VarFact::default()
            };
            ctx.bind(pname, pty.clone(), fact);
        }
        // Only `requires ... else` clauses and the body always run.
        let mut runtime_sites = BTreeMap::new();
        for c in &f.contracts {
            if c.kind == ContractKind::Ensures {
                continue;
            }
            ctx.check_expr(&c.expr);
            if let Some(ref fb) = c.fallback {
                ctx.check_expr(fb);
                ctx.seed_requires_facts(&c.expr);
                ctx.seed_rel_facts(&c.expr);
                runtime_sites.append(&mut ctx.arith_sites);
            }
            ctx.arith_sites.clear();
        }
        ctx.arith_sites = runtime_sites;
        ctx.check_stmts(&f.body);
        if report {
            total_sites += ctx.sites_checked;
        }
        f.proven_arith = ctx.proven;
        f.arith_sites = ctx.arith_sites;
        mutated_roots = ctx.mutated_roots;
        id_scopes = ctx.id_scopes;
        ty_scopes = ctx.ty_scopes;
        facts = ctx.facts;
        rel_facts = ctx.rel_facts;
        aliases = ctx.aliases;
        div_defs = ctx.div_defs;
    }
    total_sites
}

#[derive(Default)]
struct SccIndices {
    isolated: Vec<usize>,
    components: Vec<Vec<usize>>,
}

impl SccIndices {
    fn iter(&self) -> impl Iterator<Item = &[usize]> {
        self.isolated
            .iter()
            .map(std::slice::from_ref)
            .chain(self.components.iter().map(Vec::as_slice))
    }

    fn len(&self) -> usize {
        self.isolated.len() + self.components.len()
    }
}

fn tarjan_sccs_idx(functions: &[FnIr]) -> (SccIndices, usize) {
    let n = functions.len();
    if functions.iter().all(|f| f.body_callees.is_empty()) {
        let mut sorted_order: Vec<usize> = (0..n).collect();
        sorted_order.sort_by(|&a, &b| functions[a].name.cmp(&functions[b].name));
        return (
            SccIndices {
                isolated: sorted_order,
                ..SccIndices::default()
            },
            n,
        );
    }

    struct State<'a> {
        functions: &'a [FnIr],
        adj: Vec<Vec<usize>>,
        index: usize,
        indices: Vec<usize>,
        lowlink: Vec<usize>,
        stack: Vec<usize>,
        on_stack: Vec<bool>,
        sccs: Vec<Vec<usize>>,
    }

    impl State<'_> {
        fn strongconnect(&mut self, v: usize) {
            self.index += 1;
            let my_idx = self.index;
            self.indices[v] = my_idx;
            self.lowlink[v] = my_idx;
            self.stack.push(v);
            self.on_stack[v] = true;

            let n_neighbors = self.adj[v].len();
            for ni in 0..n_neighbors {
                let w = self.adj[v][ni];
                if self.indices[w] == 0 {
                    self.strongconnect(w);
                    self.lowlink[v] = self.lowlink[v].min(self.lowlink[w]);
                } else if self.on_stack[w] {
                    self.lowlink[v] = self.lowlink[v].min(self.indices[w]);
                }
            }

            if self.lowlink[v] == self.indices[v] {
                let mut comp = Vec::new();
                while let Some(w) = self.stack.pop() {
                    self.on_stack[w] = false;
                    comp.push(w);
                    if w == v {
                        break;
                    }
                }
                if comp.len() > 1 {
                    let fns = self.functions;
                    comp.sort_by(|&a, &b| fns[a].name.cmp(&fns[b].name));
                }
                self.sccs.push(comp);
            }
        }
    }

    let n = functions.len();
    let mut name_to_idx: HashMap<&str, usize> = HashMap::with_capacity(n);
    for (i, f) in functions.iter().enumerate() {
        name_to_idx.insert(f.name.as_str(), i);
    }
    let mut adj: Vec<Vec<usize>> = Vec::with_capacity(n);
    for f in functions {
        let mut edges = Vec::new();
        for c in &f.body_callees {
            if let Some(&w) = name_to_idx.get(c.as_str()) {
                edges.push(w);
            }
        }
        adj.push(edges);
    }
    let mut sorted_order: Vec<usize> = (0..n).collect();
    sorted_order.sort_by(|&a, &b| functions[a].name.cmp(&functions[b].name));

    let mut st = State {
        functions,
        adj,
        index: 0,
        indices: vec![0; n],
        lowlink: vec![0; n],
        stack: Vec::new(),
        on_stack: vec![false; n],
        sccs: Vec::new(),
    };
    for v in sorted_order {
        if st.indices[v] == 0 {
            st.strongconnect(v);
        }
    }
    (
        SccIndices {
            components: st.sccs,
            ..SccIndices::default()
        },
        st.index,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frontend::parse_module;

    fn lower_src(src: &str) -> Result<ModuleIr, Vec<Diagnostic>> {
        let m = parse_module("ir_unit_test.sn", src)?;
        lower_and_check(&m, src)
    }

    #[test]
    fn canonical_digest_reuses_only_equal_bytes() {
        let mut cache = CanonicalDigest::default();
        let long = "x".repeat(1024);
        for canonical in ["", "fn a", "fn a", "fn b", &long, "fn b", "", "fn a"] {
            assert_eq!(
                cache.digest(|out| out.push_str(canonical)),
                sha256_hex(canonical.as_bytes())
            );
        }
    }

    #[test]
    fn rejects_secret_index_read_under_sn_inv_01() {
        let src = concat!(
            "pub fn lookup(table: [U64; 4], idx: Secret<U64>) -> U64 ! {} {\n",
            "    table[idx]\n",
            "}\n",
        );
        let err = match lower_src(src) {
            Ok(_) => panic!("expected SN_INV_01 for secret array index read"),
            Err(errs) => errs,
        };
        assert!(
            err.iter().any(|d| d.code == "SN_INV_01"),
            "expected SN_INV_01, got: {err:?}"
        );
    }

    #[test]
    fn rejects_secret_index_assign_top_level_and_nested_under_sn_inv_01() {
        let top_src = concat!(
            "pub fn write_top(table: &mut [U64; 4], idx: Secret<U64>) -> Unit ! {} {\n",
            "    table[idx] = 1\n",
            "}\n",
        );
        let top_err = match lower_src(top_src) {
            Ok(_) => panic!("expected SN_INV_01 for top-level secret index assign"),
            Err(errs) => errs,
        };
        assert!(
            top_err.iter().any(|d| d.code == "SN_INV_01"),
            "expected SN_INV_01, got: {top_err:?}"
        );

        let nested_src = concat!(
            "pub fn write_nested(table: &mut [U64; 4], idx: Secret<U64>, cond: Bool) -> Unit ! {} {\n",
            "    if cond {\n",
            "        table[idx] = 1\n",
            "    }\n",
            "}\n",
        );
        let nested_err = match lower_src(nested_src) {
            Ok(_) => panic!("expected SN_INV_01 for nested secret index assign"),
            Err(errs) => errs,
        };
        assert!(
            nested_err.iter().any(|d| d.code == "SN_INV_01"),
            "expected SN_INV_01, got: {nested_err:?}"
        );
    }

    #[test]
    fn rejects_returning_secret_from_non_secret_function() {
        let explicit_ret = concat!(
            "pub fn leak_ret(s: Secret<U64>) -> U64 ! {} {\n",
            "    return s\n",
            "}\n",
        );
        let ret_err = match lower_src(explicit_ret) {
            Ok(_) => panic!("expected SN_INV_01 for explicit secret return"),
            Err(errs) => errs,
        };
        assert!(
            ret_err.iter().any(|d| d.code == "SN_INV_01"),
            "expected SN_INV_01, got: {ret_err:?}"
        );

        let nested_ret = concat!(
            "pub fn leak_nested(s: Secret<U64>, cond: Bool) -> U64 ! {} {\n",
            "    if cond {\n",
            "        return s\n",
            "    }\n",
            "    0\n",
            "}\n",
        );
        let nested_err = match lower_src(nested_ret) {
            Ok(_) => panic!("expected SN_INV_01 for nested secret return"),
            Err(errs) => errs,
        };
        assert!(
            nested_err.iter().any(|d| d.code == "SN_INV_01"),
            "expected SN_INV_01, got: {nested_err:?}"
        );

        let tail_ret = concat!(
            "pub fn leak_tail(s: Secret<U64>) -> U64 ! {} {\n",
            "    s\n",
            "}\n",
        );
        let tail_err = match lower_src(tail_ret) {
            Ok(_) => panic!("expected SN_INV_01 for tail secret return"),
            Err(errs) => errs,
        };
        assert!(
            tail_err.iter().any(|d| d.code == "SN_INV_01"),
            "expected SN_INV_01, got: {tail_err:?}"
        );

        let ok_ct = concat!(
            "pub fn check_ct(a: Secret<Bytes>, b: Secret<Bytes>) -> Bool ! {} {\n",
            "    return ct_eq(a, b)\n",
            "}\n",
        );
        assert!(lower_src(ok_ct).is_ok());

        let ok_secret_ret = concat!(
            "pub fn pass_through(s: Secret<U64>) -> Secret<U64> ! {} {\n",
            "    return s\n",
            "}\n",
        );
        assert!(lower_src(ok_secret_ret).is_ok());
    }

    #[test]
    fn index_assign_field_path_changes_body_hash() {
        let src_a = concat!(
            "struct Pair { a: [U64; 2], b: [U64; 2] }\n",
            "pub fn set_slot(p: &mut Pair) -> Unit ! {} {\n",
            "    p.a[0] = 1\n",
            "}\n",
        );
        let src_b = concat!(
            "struct Pair { a: [U64; 2], b: [U64; 2] }\n",
            "pub fn set_slot(p: &mut Pair) -> Unit ! {} {\n",
            "    p.b[0] = 1\n",
            "}\n",
        );
        let ir_a = match lower_src(src_a) {
            Ok(ir) => ir,
            Err(errs) => panic!("unexpected error lowering src_a: {errs:?}"),
        };
        let ir_b = match lower_src(src_b) {
            Ok(ir) => ir,
            Err(errs) => panic!("unexpected error lowering src_b: {errs:?}"),
        };
        assert_ne!(
            ir_a.functions[0].body_hash, ir_b.functions[0].body_hash,
            "body_hash must distinguish field paths on indexed assignments"
        );
    }

    #[test]
    fn allows_returning_non_secret_result_of_local_fn_taking_secret() {
        let ok_src = concat!(
            "pub fn takes_opt_sec(w: Option<Secret<Bytes>>) -> U64 ! {} {\n",
            "    1\n",
            "}\n",
            "pub fn calls_opt_sec(w: Option<Secret<Bytes>>) -> U64 ! {} {\n",
            "    takes_opt_sec(w)\n",
            "}\n",
        );
        if let Err(errs) = lower_src(ok_src) {
            panic!("expected non-secret return of checked helper to pass SN_INV_01: {errs:?}");
        }

        let bad_wrap_src = concat!(
            "pub fn leak_some(s: Secret<U64>) -> U64 ! {} {\n",
            "    Some(s)\n",
            "}\n",
        );
        let wrap_err = match lower_src(bad_wrap_src) {
            Ok(_) => panic!("expected SN_INV_01 for returning Some(secret)"),
            Err(errs) => errs,
        };
        assert!(
            wrap_err.iter().any(|d| d.code == "SN_INV_01"),
            "expected SN_INV_01, got: {wrap_err:?}"
        );

        let bad_wrapped_fn_ret = concat!(
            "pub fn make_opt_sec(s: Secret<Bytes>) -> Option<Secret<Bytes>> ! {} {\n",
            "    Some(s)\n",
            "}\n",
            "pub fn leak_opt_sec(s: Secret<Bytes>) -> U64 ! {} {\n",
            "    make_opt_sec(s)\n",
            "}\n",
        );
        let wrapped_err = match lower_src(bad_wrapped_fn_ret) {
            Ok(_) => panic!("expected SN_INV_01 for returning Option<Secret<Bytes>> call"),
            Err(errs) => errs,
        };
        assert!(
            wrapped_err.iter().any(|d| d.code == "SN_INV_01"),
            "expected SN_INV_01, got: {wrapped_err:?}"
        );

        let bad_contract = concat!(
            "pub fn takes_opt_sec(w: Option<Secret<Bytes>>) -> U64 ! {} {\n",
            "    1\n",
            "}\n",
            "pub fn bad_req(w: Option<Secret<Bytes>>, ok: Bool) -> U64 ! {} requires ok else takes_opt_sec(w) {\n",
            "    1\n",
            "}\n",
        );
        let req_err = match lower_src(bad_contract) {
            Ok(_) => {
                panic!("expected SN_INV_01 for requires-else fallback referencing secret param")
            }
            Err(errs) => errs,
        };
        assert!(
            req_err.iter().any(|d| d.code == "SN_INV_01"),
            "expected SN_INV_01, got: {req_err:?}"
        );
    }

    #[test]
    fn sn_assure_02_taint_rank_blocks_untrusted_io_and_extern_allows_sanitize() {
        assert_eq!(
            TaintRank::UntrustedInput.join(TaintRank::Trusted),
            TaintRank::UntrustedInput
        );
        assert_eq!(
            TaintRank::Sanitized.join(TaintRank::Trusted),
            TaintRank::Sanitized
        );
        assert!(!TaintRank::UntrustedInput.allows_sensitive_sink());
        assert!(TaintRank::Sanitized.allows_sensitive_sink());

        let bad_io = concat!(
            "pub fn sink(v: U64) -> U64 ! { Io } { v }\n",
            "pub fn entry(x: Untrusted<U64>) -> U64 ! { Io } { sink(x) }\n",
        );
        let io_err = lower_src(bad_io).err().unwrap_or_default();
        assert!(
            io_err.iter().any(|d| d.code == "SN_ASSURE_TAINT"),
            "{io_err:?}"
        );

        let bad_ext = concat!(
            "extern fn raw_call(v: U64) -> U64 ! {};\n",
            "pub fn entry(x: Untrusted<U64>) -> U64 ! {} { raw_call(x) }\n",
        );
        let ext_err = lower_src(bad_ext).err().unwrap_or_default();
        assert!(
            ext_err.iter().any(|d| d.code == "SN_ASSURE_TAINT"),
            "{ext_err:?}"
        );

        let ok_sanitized = concat!(
            "pub fn sanitize(v: Untrusted<U64>) -> U64 ! {} { v }\n",
            "pub fn sink(v: U64) -> U64 ! { Io } { v }\n",
            "pub fn entry(x: Untrusted<U64>) -> U64 ! { Io } { sink(sanitize(x)) }\n",
        );
        let ok_res = lower_src(ok_sanitized);
        assert!(ok_res.is_ok(), "unexpected error: {:?}", ok_res.err());
    }

    #[test]
    fn write_mangled_matches_mangle_and_cow_matches_borrowed() -> Result<(), String> {
        let samples = [
            IrTy::Unit,
            IrTy::Bool,
            IrTy::U8,
            IrTy::I32,
            IrTy::U64,
            IrTy::F64,
            IrTy::Str,
            IrTy::Bytes,
            IrTy::SecretHandle,
            IrTy::LockGuard,
            IrTy::Handle(Box::new(IrTy::U32)),
            IrTy::Ref {
                is_mut: false,
                inner: Box::new(IrTy::U64),
            },
            IrTy::Ref {
                is_mut: true,
                inner: Box::new(IrTy::I16),
            },
            IrTy::Option(Box::new(IrTy::U8)),
            IrTy::Result(Box::new(IrTy::U32), Box::new(IrTy::Bool)),
            IrTy::Array(Box::new(IrTy::U32), 16),
            IrTy::Named("Packet".to_owned()),
        ];
        for ty in &samples {
            let mut buf = String::new();
            ty.write_mangled(&mut buf);
            assert_eq!(buf, ty.mangle());
        }

        let src = concat!(
            "pub fn a(x: U32) -> U32 ! {} { x + 1 }\n",
            "pub fn b(y: U32) -> U32 ! {} { y * 2 }\n",
        );
        let ast = parse_module("cow_eq.sn", src).map_err(|e| format!("{e:?}"))?;
        let cfg = crate::CompileConfig::default();
        let borrowed =
            lower_and_check_with_config(&ast, src, &cfg).map_err(|e| format!("{e:?}"))?;
        let owned = lower_and_check_cow(std::borrow::Cow::Owned(ast), src, &cfg)
            .map_err(|e| format!("{e:?}"))?;
        assert_eq!(borrowed.scc_summaries, owned.scc_summaries);
        assert_eq!(borrowed.functions.len(), owned.functions.len());
        for (fb, fo) in borrowed.functions.iter().zip(owned.functions.iter()) {
            assert_eq!(fb.sig_hash, fo.sig_hash);
            assert_eq!(fb.body_hash, fo.body_hash);
            assert_eq!(fb.dep_env_hash, fo.dep_env_hash);
            assert_eq!(fb.origin_module, fo.origin_module);
            assert_eq!(fb.body, fo.body);
        }
        Ok(())
    }
}
