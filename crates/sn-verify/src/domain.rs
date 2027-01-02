//! Sound `i128` interval, non-zero, difference-bound, and sum-upper-bound domain.

use crate::emitted::{bit_not_ty, bit_ty};
use srx_sn::frontend::{BinOp, Expr, Stmt, UnOp};
use srx_sn::ir::{IrTy, ModuleIr};
use std::collections::{BTreeMap, BTreeSet};

const MAX_REL_ENTRIES: usize = 128;

/// Closed integer interval `[lo, hi]` over `i128`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Interval {
    pub lo: i128,
    pub hi: i128,
}

impl Interval {
    pub const fn new(lo: i128, hi: i128) -> Self {
        Self { lo, hi }
    }

    pub const fn bottom() -> Self {
        Self { lo: 1, hi: 0 }
    }

    pub const fn top() -> Self {
        Self {
            lo: i128::MIN / 4,
            hi: i128::MAX / 4,
        }
    }

    pub const fn singleton(v: i128) -> Self {
        Self { lo: v, hi: v }
    }

    pub const fn is_empty(self) -> bool {
        self.lo > self.hi
    }

    pub const fn contains(self, v: i128) -> bool {
        !self.is_empty() && v >= self.lo && v <= self.hi
    }

    pub fn from_ir_ty(ty: &IrTy) -> Option<Self> {
        match ty {
            IrTy::Bool => Some(Self::new(0, 1)),
            IrTy::U8 => Some(Self::new(0, i128::from(u8::MAX))),
            IrTy::U16 => Some(Self::new(0, i128::from(u16::MAX))),
            IrTy::U32 => Some(Self::new(0, i128::from(u32::MAX))),
            IrTy::U64 => Some(Self::new(0, i128::from(u64::MAX))),
            IrTy::I8 => Some(Self::new(i128::from(i8::MIN), i128::from(i8::MAX))),
            IrTy::I16 => Some(Self::new(i128::from(i16::MIN), i128::from(i16::MAX))),
            IrTy::I32 => Some(Self::new(i128::from(i32::MIN), i128::from(i32::MAX))),
            IrTy::I64 => Some(Self::new(i128::from(i64::MIN), i128::from(i64::MAX))),
            _ => None,
        }
    }

    pub fn intersect(self, other: Self) -> Self {
        let lo = self.lo.max(other.lo);
        let hi = self.hi.min(other.hi);
        if lo > hi {
            Self::bottom()
        } else {
            Self { lo, hi }
        }
    }

    pub fn join(self, other: Self) -> Self {
        if self.is_empty() {
            return other;
        }
        if other.is_empty() {
            return self;
        }
        Self {
            lo: self.lo.min(other.lo),
            hi: self.hi.max(other.hi),
        }
    }

    pub fn iv_add(self, other: Self) -> Self {
        if self.is_empty() || other.is_empty() {
            return Self::bottom();
        }
        let (Some(lo), Some(hi)) = (self.lo.checked_add(other.lo), self.hi.checked_add(other.hi))
        else {
            return Self::top();
        };
        Self::new(lo, hi)
    }

    pub fn iv_sub(self, other: Self) -> Self {
        if self.is_empty() || other.is_empty() {
            return Self::bottom();
        }
        let (Some(lo), Some(hi)) = (self.lo.checked_sub(other.hi), self.hi.checked_sub(other.lo))
        else {
            return Self::top();
        };
        Self::new(lo, hi)
    }

    pub fn iv_neg(self) -> Self {
        if self.is_empty() {
            return Self::bottom();
        }
        let (Some(lo), Some(hi)) = (self.hi.checked_neg(), self.lo.checked_neg()) else {
            return Self::top();
        };
        Self::new(lo, hi)
    }

    pub fn iv_mul(self, other: Self) -> Self {
        if self.is_empty() || other.is_empty() {
            return Self::bottom();
        }
        let (Some(p1), Some(p2), Some(p3), Some(p4)) = (
            self.lo.checked_mul(other.lo),
            self.lo.checked_mul(other.hi),
            self.hi.checked_mul(other.lo),
            self.hi.checked_mul(other.hi),
        ) else {
            return Self::top();
        };
        let lo = p1.min(p2).min(p3).min(p4);
        let hi = p1.max(p2).max(p3).max(p4);
        Self::new(lo, hi)
    }

    pub fn iv_div(self, other: Self) -> Self {
        if self.is_empty() || other.is_empty() || other.contains(0) {
            return Self::top();
        }
        let (Some(q1), Some(q2), Some(q3), Some(q4)) = (
            self.lo.checked_div(other.lo),
            self.lo.checked_div(other.hi),
            self.hi.checked_div(other.lo),
            self.hi.checked_div(other.hi),
        ) else {
            return Self::top();
        };
        let lo = q1.min(q2).min(q3).min(q4);
        let hi = q1.max(q2).max(q3).max(q4);
        Self::new(lo, hi)
    }

    pub fn iv_rem(self, other: Self) -> Self {
        if self.is_empty() || other.is_empty() || other.contains(0) {
            return Self::top();
        }
        let max_abs_u = other
            .lo
            .unsigned_abs()
            .max(other.hi.unsigned_abs())
            .saturating_sub(1);
        let max_abs = i128::try_from(max_abs_u).unwrap_or(i128::MAX);
        if self.lo >= 0 {
            Self::new(0, max_abs.min(self.hi))
        } else {
            Self::new(max_abs.saturating_neg(), max_abs)
        }
    }

    pub fn iv_bitand(self, other: Self) -> Self {
        if self.is_empty() || other.is_empty() {
            return Self::bottom();
        }
        if self.lo == self.hi && other.lo == other.hi && self.lo >= 0 && other.lo >= 0 {
            Self::singleton(self.lo & other.lo)
        } else if self.lo >= 0 && other.lo >= 0 {
            Self::new(0, self.hi.min(other.hi))
        } else if other.lo == other.hi && other.lo >= 0 {
            Self::new(0, other.lo)
        } else if self.lo == self.hi && self.lo >= 0 {
            Self::new(0, self.lo)
        } else {
            Self::top()
        }
    }

    pub fn iv_shl(self, rhs: Self) -> Self {
        if self.is_empty()
            || rhs.is_empty()
            || rhs.lo < 0
            || rhs.hi > 63
            || self.lo < 0
            || self.hi > i128::from(u64::MAX)
        {
            return Self::top();
        }
        let Ok(s_lo) = u32::try_from(rhs.lo) else {
            return Self::top();
        };
        let Ok(s_hi) = u32::try_from(rhs.hi) else {
            return Self::top();
        };
        let factor_lo = 1_i128 << s_lo;
        let factor_hi = 1_i128 << s_hi;
        let (Some(lo), Some(hi)) = (
            self.lo.checked_mul(factor_lo),
            self.hi.checked_mul(factor_hi),
        ) else {
            return Self::top();
        };
        if lo <= hi {
            return Self::new(lo, hi);
        }
        Self::top()
    }

    pub fn iv_shr(self, rhs: Self) -> Self {
        if self.is_empty()
            || rhs.is_empty()
            || rhs.lo < 0
            || rhs.hi > 63
            || self.lo < 0
            || self.hi > i128::from(u64::MAX)
        {
            return Self::top();
        }
        let s_lo = u32::try_from(rhs.lo).unwrap_or(63);
        let s_hi = u32::try_from(rhs.hi).unwrap_or(63);
        let lo = self.lo.checked_shr(s_hi).unwrap_or(0);
        let hi = self.hi.checked_shr(s_lo).unwrap_or(self.hi);
        if lo <= hi {
            return Self::new(lo, hi);
        }
        Self::top()
    }

    /// `>>` on a signed operand is floor division by `2^s`: it is monotone in
    /// `self` and moves toward `0` or `-1` as `s` grows.
    pub fn iv_sar(self, rhs: Self) -> Self {
        if self.is_empty()
            || rhs.is_empty()
            || rhs.lo < 0
            || rhs.hi > 63
            || self.lo < i128::from(i64::MIN)
            || self.hi > i128::from(i64::MAX)
        {
            return Self::top();
        }
        let s_lo = u32::try_from(rhs.lo).unwrap_or(0);
        let s_hi = u32::try_from(rhs.hi).unwrap_or(63);
        Self::new(
            (self.lo >> s_lo).min(self.lo >> s_hi),
            (self.hi >> s_lo).max(self.hi >> s_hi),
        )
    }
}

/// Integer builtins mirroring `crates/srx-sn/src/backend_common.rs`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum IntBuiltin {
    /// `wrap_add`, `wrap_sub`, `wrap_mul`: modular arithmetic at the operand type.
    Wrap(BinOp),
    /// `as_<int>_wrap(x)`: modular conversion to the integer type.
    AsWrap(IrTy),
    /// `try_<int>(x) -> Option<T>`: checked conversion to the integer type.
    Try(IrTy),
    /// `as_f32(x)`, `as_f64(x)`: explicit rounding integer-to-float conversion.
    AsFloat(IrTy),
}

impl IntBuiltin {
    /// Number of arguments accepted by this integer builtin.
    pub(crate) const fn arity(&self) -> usize {
        match self {
            Self::Wrap(_) => 2,
            Self::AsWrap(_) | Self::Try(_) | Self::AsFloat(_) => 1,
        }
    }
}

fn int_ty_from_suffix(s: &str) -> Option<IrTy> {
    Some(match s {
        "u8" => IrTy::U8,
        "u16" => IrTy::U16,
        "u32" => IrTy::U32,
        "u64" => IrTy::U64,
        "i8" => IrTy::I8,
        "i16" => IrTy::I16,
        "i32" => IrTy::I32,
        "i64" => IrTy::I64,
        _ => return None,
    })
}

pub(crate) fn parse_int_builtin(callee: &str) -> Option<IntBuiltin> {
    match callee {
        "wrap_add" => return Some(IntBuiltin::Wrap(BinOp::Add)),
        "wrap_sub" => return Some(IntBuiltin::Wrap(BinOp::Sub)),
        "wrap_mul" => return Some(IntBuiltin::Wrap(BinOp::Mul)),
        "as_f32" => return Some(IntBuiltin::AsFloat(IrTy::F32)),
        "as_f64" => return Some(IntBuiltin::AsFloat(IrTy::F64)),
        _ => {}
    }
    if let Some(rest) = callee.strip_prefix("as_")
        && let Some(sfx) = rest.strip_suffix("_wrap")
    {
        return int_ty_from_suffix(sfx).map(IntBuiltin::AsWrap);
    }
    callee
        .strip_prefix("try_")
        .and_then(int_ty_from_suffix)
        .map(IntBuiltin::Try)
}

pub(crate) fn strip_ref_ty(mut ty: &IrTy) -> &IrTy {
    while let IrTy::Ref { inner, .. } = ty {
        ty = inner.as_ref();
    }
    ty
}

pub(crate) fn is_int_ir_ty(ty: &IrTy) -> bool {
    matches!(
        strip_ref_ty(ty),
        IrTy::U8 | IrTy::U16 | IrTy::U32 | IrTy::U64 | IrTy::I8 | IrTy::I16 | IrTy::I32 | IrTy::I64
    )
}

pub(crate) fn is_signed_int_ir_ty(ty: &IrTy) -> bool {
    matches!(
        strip_ref_ty(ty),
        IrTy::I8 | IrTy::I16 | IrTy::I32 | IrTy::I64
    )
}

pub(crate) fn int_ty_bounds(ty: &IrTy) -> Option<(i128, i128)> {
    Some(match strip_ref_ty(ty) {
        IrTy::U8 => (0, i128::from(u8::MAX)),
        IrTy::U16 => (0, i128::from(u16::MAX)),
        IrTy::U32 => (0, i128::from(u32::MAX)),
        IrTy::U64 => (0, i128::from(u64::MAX)),
        IrTy::I8 => (i128::from(i8::MIN), i128::from(i8::MAX)),
        IrTy::I16 => (i128::from(i16::MIN), i128::from(i16::MAX)),
        IrTy::I32 => (i128::from(i32::MIN), i128::from(i32::MAX)),
        IrTy::I64 => (i128::from(i64::MIN), i128::from(i64::MAX)),
        _ => return None,
    })
}

pub(crate) fn int_lossless(from: &IrTy, to: &IrTy) -> bool {
    let (Some((flo, fhi)), Some((tlo, thi))) = (int_ty_bounds(from), int_ty_bounds(to)) else {
        return false;
    };
    flo >= tlo && fhi <= thi
}

pub(crate) fn int_join_ty(a: &IrTy, b: &IrTy) -> IrTy {
    if int_lossless(a, b) {
        return strip_ref_ty(b).clone();
    }
    if int_lossless(b, a) {
        return strip_ref_ty(a).clone();
    }
    for cand in [IrTy::I16, IrTy::I32, IrTy::I64] {
        if int_lossless(a, &cand) && int_lossless(b, &cand) {
            return cand;
        }
    }
    IrTy::I64
}

/// `module` with each literal `for` variable marked by its name
/// (`srx_sn::mark_literal_for_vars`), so `is_int_literal_expr` sees it.
pub(crate) fn mark_for_vars(module: &ModuleIr) -> ModuleIr {
    let mut module = module.clone();
    for f in &mut module.functions {
        srx_sn::mark_literal_for_vars(&mut f.body);
    }
    module
}

fn literal_expr_with(e: &Expr, allow_for_var: bool) -> bool {
    match e {
        Expr::Int(..) => true,
        // A `for` variable with literal bounds (`srx_sn::mark_literal_for_vars`).
        Expr::Ident(name, _) => allow_for_var && name.ends_with(srx_sn::LITERAL_MARK),
        Expr::Unary {
            op: UnOp::Neg | UnOp::BitNot,
            expr,
            ..
        } => literal_expr_with(expr, allow_for_var),
        Expr::Bin { op, lhs, rhs, .. } => {
            matches!(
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
            ) && literal_expr_with(lhs, allow_for_var)
                && literal_expr_with(rhs, allow_for_var)
        }
        Expr::If {
            then_body,
            else_body,
            ..
        } => {
            let tail_lit = |b: &[Stmt]| matches!(b.last(), Some(Stmt::Expr(t)) if literal_expr_with(t, allow_for_var));
            tail_lit(then_body) && tail_lit(else_body)
        }
        Expr::Match { arms, .. } => {
            !arms.is_empty()
                && arms
                    .iter()
                    .all(|a| literal_expr_with(&a.expr, allow_for_var))
        }
        _ => false,
    }
}

pub(crate) fn is_int_literal_expr(e: &Expr) -> bool {
    literal_expr_with(e, true)
}

/// Syntax-only literal check matching `srx_sn::backend_common::is_int_literal_expr`
/// (excludes `LITERAL_MARK`-suffixed `for` loop variables).
pub(crate) fn is_syntax_int_literal_expr(e: &Expr) -> bool {
    literal_expr_with(e, false)
}

pub(crate) fn arith_int_ty(lhs: &IrTy, lhs_lit: bool, rhs: &IrTy, rhs_lit: bool) -> IrTy {
    let lhs = strip_ref_ty(lhs);
    let rhs = strip_ref_ty(rhs);
    let (li, ri) = (is_int_ir_ty(lhs), is_int_ir_ty(rhs));
    match (li, ri) {
        (true, true) => match (lhs_lit, rhs_lit) {
            (true, true) => {
                if is_signed_int_ir_ty(lhs) || is_signed_int_ir_ty(rhs) {
                    IrTy::I64
                } else {
                    IrTy::U64
                }
            }
            (true, false) => rhs.clone(),
            (false, true) => lhs.clone(),
            (false, false) => int_join_ty(lhs, rhs),
        },
        (true, false) if lhs_lit => rhs.clone(),
        (false, true) if rhs_lit => lhs.clone(),
        (true, false) => lhs.clone(),
        (false, true) => rhs.clone(),
        (false, false) => lhs.clone(),
    }
}

pub(crate) fn int_builtin_ret_ty(
    b: &IntBuiltin,
    arg_tys: &[Option<IrTy>],
    args: &[Expr],
) -> Option<IrTy> {
    match b {
        IntBuiltin::Wrap(_) => {
            if args.len() != 2 || arg_tys.len() != 2 {
                return None;
            }
            let lt = strip_ref_ty(arg_tys[0].as_ref()?);
            let rt = strip_ref_ty(arg_tys[1].as_ref()?);
            if !is_int_ir_ty(lt) || !is_int_ir_ty(rt) {
                return None;
            }
            Some(arith_int_ty(
                lt,
                is_int_literal_expr(&args[0]),
                rt,
                is_int_literal_expr(&args[1]),
            ))
        }
        IntBuiltin::AsWrap(t) | IntBuiltin::AsFloat(t) => Some(t.clone()),
        IntBuiltin::Try(t) => Some(IrTy::Option(Box::new(t.clone()))),
    }
}

pub(crate) fn wrap_interval_to_ty(iv: Interval, ty: &IrTy) -> Option<(Interval, bool)> {
    let inner = strip_ref_ty(ty);
    let ty_iv = Interval::from_ir_ty(inner)?;
    if !iv.is_empty() && iv.lo >= ty_iv.lo && iv.hi <= ty_iv.hi {
        return Some((iv, true));
    }
    if iv.is_empty() || matches!(inner, IrTy::Bool) {
        return Some((ty_iv, false));
    }
    let modulus = ty_iv.hi.checked_sub(ty_iv.lo)?.checked_add(1)?;
    if iv.hi.checked_sub(iv.lo)? < modulus
        && let (Some(lo_off), Some(hi_off)) =
            (iv.lo.checked_sub(ty_iv.lo), iv.hi.checked_sub(ty_iv.lo))
        && let (Some(w_lo), Some(w_hi)) = (
            ty_iv.lo.checked_add(lo_off.rem_euclid(modulus)),
            ty_iv.lo.checked_add(hi_off.rem_euclid(modulus)),
        )
        && w_lo <= w_hi
    {
        return Some((Interval::new(w_lo, w_hi), false));
    }
    Some((ty_iv, false))
}

pub(crate) fn ir_ty_from_bounds(iv: Interval) -> Option<IrTy> {
    Some(match (iv.lo, iv.hi) {
        (0, hi) if hi == i128::from(u8::MAX) => IrTy::U8,
        (0, hi) if hi == i128::from(u16::MAX) => IrTy::U16,
        (0, hi) if hi == i128::from(u32::MAX) => IrTy::U32,
        (0, hi) if hi == i128::from(u64::MAX) => IrTy::U64,
        (lo, hi) if lo == i128::from(i8::MIN) && hi == i128::from(i8::MAX) => IrTy::I8,
        (lo, hi) if lo == i128::from(i16::MIN) && hi == i128::from(i16::MAX) => IrTy::I16,
        (lo, hi) if lo == i128::from(i32::MIN) && hi == i128::from(i32::MAX) => IrTy::I32,
        (lo, hi) if lo == i128::from(i64::MIN) && hi == i128::from(i64::MAX) => IrTy::I64,
        _ => return None,
    })
}

/// Optional exact linear alias tracked for local `let` bindings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinearForm {
    Alias(String),
    AddConst(String, i128),
    AddVars(String, String),
}

/// Relational abstract state combining intervals, non-zero marks, difference bounds,
/// sum upper bounds, linear aliases, type bounds, and `Result` `Ok`-branch facts.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RelEnv {
    pub unreachable: bool,
    pub definite_trap: bool,
    pub vars: BTreeMap<String, Interval>,
    pub ty_bounds: BTreeMap<String, Interval>,
    pub const_ty_bounds: BTreeMap<String, Interval>,
    pub non_zero: BTreeSet<String>,
    /// `(a, b) -> c` encodes `a - b <= c`.
    pub diffs: BTreeMap<(String, String), i128>,
    /// Canonical `(min(a, b), max(a, b)) -> c` encodes `a + b <= c`.
    pub sum_upper: BTreeMap<(String, String), i128>,
    pub exact_exprs: BTreeMap<String, LinearForm>,
    /// `res_var -> [(target_path, iv)]` holding whenever `res_var` is `Ok(...)`.
    pub result_ok_facts: BTreeMap<String, Vec<(String, Interval)>>,
    /// Integer builtin names shadowed by user functions or externs in the module.
    pub shadowed_builtins: BTreeSet<String>,
    /// Module constants whose initializers definitely trap at runtime.
    pub definite_trap_consts: BTreeSet<String>,
    /// Module constants whose initializers are not proved trap-free.
    pub may_trap_consts: BTreeSet<String>,
    /// Names currently bound locally (params, `let`, `for`, `match`, `result`).
    pub shadowed_consts: BTreeSet<String>,
}

impl RelEnv {
    pub fn unreachable() -> Self {
        Self {
            unreachable: true,
            definite_trap: false,
            ..Self::default()
        }
    }

    pub fn interval_of(&self, name: &str) -> Interval {
        let mut iv = self.vars.get(name).copied().unwrap_or_else(Interval::top);
        if let Some(form) = self.exact_exprs.get(name) {
            match form {
                LinearForm::Alias(src) => {
                    iv = iv.intersect(self.interval_of_raw(src));
                }
                LinearForm::AddConst(src, k) => {
                    iv = iv.intersect(self.interval_of_raw(src).iv_add(Interval::singleton(*k)));
                }
                LinearForm::AddVars(a, b) => {
                    let mut sum_iv = self.interval_of_raw(a).iv_add(self.interval_of_raw(b));
                    if let Some(cap) = self.get_sum_upper(a, b) {
                        sum_iv = sum_iv.intersect(Interval::new(i128::MIN / 4, cap));
                    }
                    iv = iv.intersect(sum_iv);
                }
            }
        }
        iv
    }

    fn interval_of_raw(&self, name: &str) -> Interval {
        self.vars.get(name).copied().unwrap_or_else(Interval::top)
    }

    pub fn is_non_zero(&self, name: &str) -> bool {
        if self.non_zero.contains(name) {
            return true;
        }
        !self.interval_of(name).contains(0)
    }

    pub fn get_sum_upper(&self, a: &str, b: &str) -> Option<i128> {
        let key = canonical_pair(a, b);
        self.sum_upper.get(&key).copied()
    }

    pub fn add_sum_upper(&mut self, a: &str, b: &str, cap: i128) {
        if self.sum_upper.len() >= MAX_REL_ENTRIES
            && !self.sum_upper.contains_key(&canonical_pair(a, b))
        {
            return;
        }
        let key = canonical_pair(a, b);
        let entry = self.sum_upper.entry(key).or_insert(cap);
        if cap < *entry {
            *entry = cap;
        }
        // Sound single-variable tightening when the sibling is known non-negative.
        let ia = self.interval_of(a);
        let ib = self.interval_of(b);
        if ib.lo >= 0 {
            self.tighten(a, Interval::new(i128::MIN / 4, cap.saturating_sub(ib.lo)));
        }
        if ia.lo >= 0 {
            self.tighten(b, Interval::new(i128::MIN / 4, cap.saturating_sub(ia.lo)));
        }
    }

    pub fn add_diff(&mut self, a: &str, b: &str, c: i128) {
        if a == b {
            if c < 0 {
                self.unreachable = true;
            }
            return;
        }
        if self.diffs.len() >= MAX_REL_ENTRIES
            && !self.diffs.contains_key(&(a.to_owned(), b.to_owned()))
        {
            return;
        }
        let key = (a.to_owned(), b.to_owned());
        let entry = self.diffs.entry(key).or_insert(c);
        if c < *entry {
            *entry = c;
        }
        let eff_c = *entry;
        if let Some(&rev) = self.diffs.get(&(b.to_owned(), a.to_owned()))
            && eff_c.checked_add(rev).is_some_and(|sum| sum < 0)
        {
            self.unreachable = true;
            return;
        }
        // Propagate bounds from `b` to `a` and from `a` to `b`.
        let ia = self.interval_of_raw(a);
        let ib = self.interval_of_raw(b);
        self.tighten(a, Interval::new(i128::MIN / 4, ib.hi.saturating_add(eff_c)));
        self.tighten(b, Interval::new(ia.lo.saturating_sub(eff_c), i128::MAX / 4));
    }

    pub fn set_ty_bound(&mut self, name: &str, bound: Interval) {
        self.ty_bounds.insert(name.to_owned(), bound);
    }

    pub fn is_offset_wrap_free(&self, path: &str, k: i128, op_signed: Option<bool>) -> bool {
        if k == 0 {
            return true;
        }
        let Some(ty_iv) = self.ty_bounds.get(path).copied() else {
            return false;
        };
        let op_iv = match op_signed {
            Some(true) => Interval::new(i128::from(i64::MIN), i128::from(i64::MAX)),
            Some(false) => Interval::new(0, i128::from(u64::MAX)),
            None => Interval::new(0, i128::from(i64::MAX)),
        };
        let safe_iv = ty_iv.intersect(op_iv);
        if safe_iv.is_empty() {
            return false;
        }
        let cur = self.interval_of(path);
        !cur.is_empty()
            && cur.lo >= safe_iv.lo
            && cur.hi <= safe_iv.hi
            && cur.lo.checked_add(k).is_some_and(|v| v >= safe_iv.lo)
            && cur.hi.checked_add(k).is_some_and(|v| v <= safe_iv.hi)
    }

    fn tighten_raw(&mut self, name: &str, bound: Interval) -> bool {
        let cur = self.vars.get(name).copied().unwrap_or_else(Interval::top);
        let next = cur.intersect(bound);
        if next.is_empty() {
            self.unreachable = true;
            return true;
        }
        let changed = next != cur;
        self.vars.insert(name.to_owned(), next);
        if !next.contains(0) {
            self.non_zero.insert(name.to_owned());
        } else if self.non_zero.contains(name) && next.lo == 0 && next.hi == 0 {
            self.unreachable = true;
            return true;
        }
        changed
    }

    pub fn tighten(&mut self, name: &str, bound: Interval) {
        if !self.tighten_raw(name, bound) || self.unreachable {
            return;
        }
        // Bounded 1-hop propagation along existing difference-bound edges (zero recursion).
        let Some(cur) = self.vars.get(name).copied() else {
            return;
        };
        let neighbors: Vec<(String, Interval)> = self
            .diffs
            .iter()
            .filter_map(|((a, b), &c)| {
                if b == name {
                    Some((
                        a.clone(),
                        Interval::new(i128::MIN / 4, cur.hi.saturating_add(c)),
                    ))
                } else if a == name {
                    Some((
                        b.clone(),
                        Interval::new(cur.lo.saturating_sub(c), i128::MAX / 4),
                    ))
                } else {
                    None
                }
            })
            .collect();
        for (target, nb) in neighbors {
            if self.unreachable {
                break;
            }
            let _ = self.tighten_raw(&target, nb);
        }
    }

    pub fn set_var(&mut self, name: &str, iv: Interval, form: Option<LinearForm>) {
        self.invalidate_var(name);
        if iv.is_empty() {
            self.unreachable = true;
            return;
        }
        self.vars.insert(name.to_owned(), iv);
        if !iv.contains(0) {
            self.non_zero.insert(name.to_owned());
        }
        if let Some(f) = form {
            let dot_prefix = format!("{name}.");
            let conflicts = |s: &str| {
                s == name
                    || s.starts_with(&dot_prefix)
                    || name
                        .strip_prefix(s)
                        .is_some_and(|rest| rest.starts_with('.'))
            };
            let self_ref = match &f {
                LinearForm::Alias(src) | LinearForm::AddConst(src, _) => conflicts(src),
                LinearForm::AddVars(a, b) => conflicts(a) || conflicts(b),
            };
            if self_ref {
                return;
            }
            match &f {
                LinearForm::Alias(src) => {
                    self.add_diff(name, src, 0);
                    self.add_diff(src, name, 0);
                    if self.non_zero.contains(src) {
                        self.non_zero.insert(name.to_owned());
                    }
                    let related_diffs: Vec<(String, i128, bool)> = self
                        .diffs
                        .iter()
                        .filter_map(|((a, b), &c)| {
                            if a == src && b != name {
                                Some((b.clone(), c, true))
                            } else if b == src && a != name {
                                Some((a.clone(), c, false))
                            } else {
                                None
                            }
                        })
                        .collect();
                    for (other, c, is_lhs) in related_diffs {
                        if is_lhs {
                            self.add_diff(name, &other, c);
                        } else {
                            self.add_diff(&other, name, c);
                        }
                    }
                    let related: Vec<(String, i128)> = self
                        .sum_upper
                        .iter()
                        .filter_map(|((x, y), cap)| {
                            if x == src && y != name {
                                Some((y.clone(), *cap))
                            } else if y == src && x != name {
                                Some((x.clone(), *cap))
                            } else {
                                None
                            }
                        })
                        .collect();
                    for (other, cap) in related {
                        self.add_sum_upper(name, &other, cap);
                    }
                }
                LinearForm::AddConst(src, k) => {
                    self.add_diff(name, src, *k);
                    if let Some(neg_k) = k.checked_neg() {
                        self.add_diff(src, name, neg_k);
                    }
                }
                LinearForm::AddVars(a, b) => {
                    if let Some(cap) = self.get_sum_upper(a, b) {
                        self.tighten(name, Interval::new(i128::MIN / 4, cap));
                    }
                }
            }
            self.exact_exprs.insert(name.to_owned(), f);
        }
    }

    pub fn invalidate_var(&mut self, prefix: &str) {
        let dot_prefix = format!("{prefix}.");
        let matches = |k: &str| k == prefix || k.starts_with(&dot_prefix);
        self.vars.retain(|k, _| !matches(k));
        self.non_zero.retain(|k| !matches(k));
        self.diffs.retain(|(a, b), _| !matches(a) && !matches(b));
        self.sum_upper
            .retain(|(a, b), _| !matches(a) && !matches(b));
        self.exact_exprs.retain(|k, form| {
            if matches(k) {
                return false;
            }
            match form {
                LinearForm::Alias(s) | LinearForm::AddConst(s, _) => !matches(s),
                LinearForm::AddVars(a, b) => !matches(a) && !matches(b),
            }
        });
        let mut next_ok = BTreeMap::new();
        for (k, facts) in std::mem::take(&mut self.result_ok_facts) {
            if matches(&k) {
                continue;
            }
            let kept: Vec<(String, Interval)> = facts
                .into_iter()
                .filter(|(target, _)| !matches(target))
                .collect();
            if !kept.is_empty() {
                next_ok.insert(k, kept);
            }
        }
        self.result_ok_facts = next_ok;
    }

    pub fn clear_ty_bounds(&mut self, prefix: &str) {
        let dot_prefix = format!("{prefix}.");
        self.ty_bounds
            .retain(|k, _| k != prefix && !k.starts_with(&dot_prefix));
    }

    pub fn join(&self, other: &Self) -> Self {
        if self.unreachable {
            return other.clone();
        }
        if other.unreachable {
            return self.clone();
        }
        let mut vars = BTreeMap::new();
        for (k, v1) in &self.vars {
            if let Some(v2) = other.vars.get(k) {
                vars.insert(k.clone(), v1.join(*v2));
            }
        }
        let non_zero: BTreeSet<String> = self
            .non_zero
            .intersection(&other.non_zero)
            .cloned()
            .collect();
        let mut diffs = BTreeMap::new();
        for (k, c1) in &self.diffs {
            if let Some(c2) = other.diffs.get(k) {
                diffs.insert(k.clone(), (*c1).max(*c2));
            }
        }
        let mut sum_upper = BTreeMap::new();
        for (k, c1) in &self.sum_upper {
            if let Some(c2) = other.sum_upper.get(k) {
                sum_upper.insert(k.clone(), (*c1).max(*c2));
            }
        }
        let mut exact_exprs = BTreeMap::new();
        for (k, f1) in &self.exact_exprs {
            if other.exact_exprs.get(k) == Some(f1) {
                exact_exprs.insert(k.clone(), f1.clone());
            }
        }
        let mut ty_bounds = BTreeMap::new();
        for (k, b1) in &self.ty_bounds {
            if other.ty_bounds.get(k) == Some(b1) {
                ty_bounds.insert(k.clone(), *b1);
            }
        }
        let mut const_ty_bounds = BTreeMap::new();
        for (k, b1) in &self.const_ty_bounds {
            if other.const_ty_bounds.get(k) == Some(b1) {
                const_ty_bounds.insert(k.clone(), *b1);
            }
        }
        let mut result_ok_facts = BTreeMap::new();
        for (k, f1) in &self.result_ok_facts {
            if other.result_ok_facts.get(k) == Some(f1) {
                result_ok_facts.insert(k.clone(), f1.clone());
            }
        }
        let shadowed_builtins: BTreeSet<String> = self
            .shadowed_builtins
            .union(&other.shadowed_builtins)
            .cloned()
            .collect();
        let definite_trap_consts: BTreeSet<String> = self
            .definite_trap_consts
            .intersection(&other.definite_trap_consts)
            .cloned()
            .collect();
        let may_trap_consts: BTreeSet<String> = self
            .may_trap_consts
            .union(&other.may_trap_consts)
            .cloned()
            .collect();
        let shadowed_consts: BTreeSet<String> = self
            .shadowed_consts
            .intersection(&other.shadowed_consts)
            .cloned()
            .collect();
        Self {
            unreachable: false,
            definite_trap: self.definite_trap && other.definite_trap,
            vars,
            ty_bounds,
            const_ty_bounds,
            non_zero,
            diffs,
            sum_upper,
            exact_exprs,
            result_ok_facts,
            shadowed_builtins,
            definite_trap_consts,
            may_trap_consts,
            shadowed_consts,
        }
    }

    fn is_unshadowed_const(&self, name: &str) -> bool {
        !self.shadowed_consts.contains(name)
            && !self.vars.contains_key(name)
            && !self.ty_bounds.contains_key(name)
    }

    fn is_module_const(&self, name: &str, consts: &BTreeMap<String, i128>) -> bool {
        !self.vars.contains_key(name)
            && !self.ty_bounds.contains_key(name)
            && (consts.contains_key(name) || self.const_ty_bounds.contains_key(name))
    }

    /// Evaluates a pure expression to an interval and optional linear form.
    pub fn eval_interval(
        &self,
        expr: &Expr,
        consts: &BTreeMap<String, i128>,
    ) -> (Interval, Option<LinearForm>) {
        let (iv, form, _) = self.eval_interval_checked(expr, consts);
        (iv, form)
    }

    /// Evaluates a pure expression with trap-on-overflow clipping.
    ///
    /// Returns `(interval, linear_form, definite_trap)`. When a trapping operation
    /// definitely overflows its operation width, returns `(Interval::top(), None, true)`
    /// rather than wrapping or returning `Interval::bottom()`.
    pub(crate) fn eval_interval_checked(
        &self,
        expr: &Expr,
        consts: &BTreeMap<String, i128>,
    ) -> (Interval, Option<LinearForm>, bool) {
        match expr {
            Expr::Int(v, _) => (Interval::singleton(i128::from(*v)), None, false),
            Expr::Bool(b, _) => (Interval::singleton(i128::from(*b)), None, false),
            Expr::Ident(name, _) => {
                if self.is_unshadowed_const(name) && self.definite_trap_consts.contains(name) {
                    (Interval::top(), None, true)
                } else if self.is_module_const(name, consts) {
                    if let Some(&c) = consts.get(name) {
                        (Interval::singleton(c), None, false)
                    } else if let Some(&b) = self.const_ty_bounds.get(name) {
                        (b, None, false)
                    } else {
                        (Interval::top(), None, false)
                    }
                } else {
                    (
                        self.interval_of(name),
                        Some(LinearForm::Alias(name.clone())),
                        false,
                    )
                }
            }
            Expr::Field { target, .. } => {
                if let Some(path) = expr_to_path(expr) {
                    (
                        self.interval_of(&path),
                        Some(LinearForm::Alias(path)),
                        false,
                    )
                } else {
                    let (_, _, t_traps) = self.eval_interval_checked(target, consts);
                    (Interval::top(), None, t_traps)
                }
            }
            Expr::Index { target, index, .. } => {
                let (_, _, t_traps) = self.eval_interval_checked(target, consts);
                let (_, _, i_traps) = self.eval_interval_checked(index, consts);
                (Interval::top(), None, t_traps || i_traps)
            }
            Expr::MethodCall { receiver, args, .. } => {
                let r_traps = self.eval_interval_checked(receiver, consts).2;
                let a_traps = args.iter().any(|a| self.eval_interval_checked(a, consts).2);
                (Interval::top(), None, r_traps || a_traps)
            }
            Expr::ArrayLit(items, _) => {
                let traps = items
                    .iter()
                    .any(|it| self.eval_interval_checked(it, consts).2);
                (Interval::top(), None, traps)
            }
            Expr::ArrayRepeat { value, .. } => {
                let traps = self.eval_interval_checked(value, consts).2;
                (Interval::top(), None, traps)
            }
            Expr::StructLit { fields, .. } => {
                let traps = fields
                    .iter()
                    .any(|(_, fe)| self.eval_interval_checked(fe, consts).2);
                (Interval::top(), None, traps)
            }
            Expr::Unary {
                op, expr: inner, ..
            } => {
                let (iv, _, inner_traps) = self.eval_interval_checked(inner, consts);
                let (out, op_traps) = match op {
                    UnOp::Neg => {
                        let neg_iv = iv.iv_neg();
                        let inner_signed_ty = (!is_syntax_int_literal_expr(inner))
                            .then(|| self.expr_int_ty(inner, consts))
                            .flatten()
                            .filter(is_signed_int_ir_ty);
                        if let Some(t) = inner_signed_ty
                            && let Some(ty_iv) = Interval::from_ir_ty(&t)
                        {
                            clip_trapping_interval(neg_iv, ty_iv)
                        } else {
                            // Literal and unsigned unary negation wrap to `I64` in C11 (`srx_sn_wrap_sub_u64`).
                            (wrap_interval_64(neg_iv, true).0, false)
                        }
                    }
                    UnOp::Not => {
                        let res = if iv == Interval::singleton(0) {
                            Interval::singleton(1)
                        } else if iv == Interval::singleton(1) {
                            Interval::singleton(0)
                        } else {
                            Interval::new(0, 1)
                        };
                        (res, false)
                    }
                    UnOp::BitNot => {
                        let (u, _) = wrap_interval_64(iv, false);
                        let max = i128::from(u64::MAX);
                        let raw = Interval::new(max - u.hi, max - u.lo);
                        (self.fit_bits(raw, expr, consts), false)
                    }
                };
                if inner_traps || op_traps {
                    (Interval::top(), None, true)
                } else {
                    (out, None, false)
                }
            }
            Expr::Bin { op, lhs, rhs, .. } => {
                let (li, lf, l_traps) = self.eval_interval_checked(lhs, consts);
                let (ri, rf, r_traps) = self.eval_interval_checked(rhs, consts);
                let mut form = match op {
                    BinOp::Add => match (lf, rf) {
                        (Some(LinearForm::Alias(a)), Some(LinearForm::Alias(b))) => {
                            Some(LinearForm::AddVars(a, b))
                        }
                        (Some(LinearForm::Alias(a)), None) if ri.lo == ri.hi => {
                            Some(LinearForm::AddConst(a, ri.lo))
                        }
                        (None, Some(LinearForm::Alias(b))) if li.lo == li.hi => {
                            Some(LinearForm::AddConst(b, li.lo))
                        }
                        _ => None,
                    },
                    BinOp::Sub => match (lf, rf) {
                        (Some(LinearForm::Alias(a)), None) if ri.lo == ri.hi => {
                            ri.lo.checked_neg().map(|k| LinearForm::AddConst(a, k))
                        }
                        _ => None,
                    },
                    _ => None,
                };
                let mut op_traps = false;
                let mut iv = match op {
                    BinOp::Add | BinOp::Sub | BinOp::Mul => {
                        let op_signed = self
                            .expr_int_ty(expr, consts)
                            .map(|t| is_signed_int_ir_ty(&t))
                            .or_else(|| {
                                combine_signedness(
                                    self.expr_signedness(lhs, consts),
                                    self.expr_signedness(rhs, consts),
                                )
                            });
                        let (li_c, ri_c, both_fit) = self.cast_arith_operands(li, ri, op_signed);
                        if !both_fit {
                            form = None;
                        }
                        match op {
                            BinOp::Add => li_c.iv_add(ri_c),
                            BinOp::Sub => li_c.iv_sub(ri_c),
                            _ => li_c.iv_mul(ri_c),
                        }
                    }
                    BinOp::Div | BinOp::Rem => {
                        match combine_signedness(
                            self.expr_signedness(lhs, consts),
                            self.expr_signedness(rhs, consts),
                        ) {
                            Some(signed) => {
                                let (li_c, _) = wrap_interval_64(li, signed);
                                let (ri_c, _) = wrap_interval_64(ri, signed);
                                if ri_c == Interval::singleton(0) {
                                    op_traps = true;
                                } else if signed && ri_c == Interval::singleton(-1) {
                                    let min_val = self
                                        .expr_int_ty(expr, consts)
                                        .and_then(|t| Interval::from_ir_ty(&t))
                                        .map_or(i128::from(i64::MIN), |iv| iv.lo);
                                    if li_c == Interval::singleton(min_val)
                                        || li_c == Interval::singleton(i128::from(i64::MIN))
                                    {
                                        op_traps = true;
                                    }
                                }
                                if matches!(op, BinOp::Div) {
                                    let q = li_c.iv_div(ri_c);
                                    if signed
                                        && !li_c.is_empty()
                                        && !ri_c.is_empty()
                                        && !ri_c.contains(0)
                                    {
                                        let expr_ty = self.expr_int_ty(expr, consts);
                                        if let Some(w) = expr_ty.as_ref().filter(|t| {
                                            matches!(
                                                strip_ref_ty(t),
                                                IrTy::I8 | IrTy::I16 | IrTy::I32
                                            )
                                        }) && let Some(ty_iv) = Interval::from_ir_ty(w)
                                        {
                                            // `c11.rs` traps only on `q > hi`, then narrows `(intN_t)q`.
                                            if q.lo > ty_iv.hi {
                                                op_traps = true;
                                                Interval::top()
                                            } else {
                                                let bounded = q.intersect(Interval::new(
                                                    i128::MIN / 4,
                                                    ty_iv.hi,
                                                ));
                                                wrap_interval_to_ty(bounded, w)
                                                    .map_or(ty_iv, |(wrapped, _)| wrapped)
                                            }
                                        } else {
                                            let ty_iv = expr_ty
                                                .and_then(|t| Interval::from_ir_ty(&t))
                                                .unwrap_or_else(|| {
                                                    Interval::new(
                                                        i128::from(i64::MIN),
                                                        i128::from(i64::MAX),
                                                    )
                                                });
                                            let (clipped, trapped) =
                                                clip_trapping_interval(q, ty_iv);
                                            op_traps |= trapped;
                                            clipped
                                        }
                                    } else if signed
                                        && li_c.contains(i128::from(i64::MIN))
                                        && ri_c.contains(-1)
                                    {
                                        Interval::new(i128::from(i64::MIN), i128::from(i64::MAX))
                                    } else if !signed
                                        && let Some(w) = self.expr_int_ty(expr, consts)
                                        && strip_ref_ty(&w) != &IrTy::U64
                                    {
                                        wrap_interval_to_ty(q, &w).map_or_else(
                                            || {
                                                Interval::from_ir_ty(&w)
                                                    .unwrap_or_else(Interval::top)
                                            },
                                            |(wrapped, _)| wrapped,
                                        )
                                    } else {
                                        q
                                    }
                                } else {
                                    let rem = li_c.iv_rem(ri_c);
                                    if let Some(w) = self.expr_int_ty(expr, consts)
                                        && !matches!(strip_ref_ty(&w), IrTy::U64 | IrTy::I64)
                                    {
                                        wrap_interval_to_ty(rem, &w).map_or_else(
                                            || {
                                                Interval::from_ir_ty(&w)
                                                    .unwrap_or_else(Interval::top)
                                            },
                                            |(wrapped, _)| wrapped,
                                        )
                                    } else {
                                        rem
                                    }
                                }
                            }
                            None => {
                                if ri == Interval::singleton(0) {
                                    op_traps = true;
                                }
                                if li.lo >= 0
                                    && li.hi <= i128::from(i64::MAX)
                                    && ri.lo >= 0
                                    && ri.hi <= i128::from(i64::MAX)
                                {
                                    if matches!(op, BinOp::Div) {
                                        li.iv_div(ri)
                                    } else {
                                        li.iv_rem(ri)
                                    }
                                } else {
                                    Interval::new(i128::from(i64::MIN), i128::from(u64::MAX))
                                }
                            }
                        }
                    }
                    BinOp::BitAnd => {
                        if let Some(out_ty) = self.expr_int_ty(expr, consts)
                            && let Some(out_bounds) = Interval::from_ir_ty(&out_ty)
                        {
                            if is_noop_bitand_mask(li, ri, out_bounds) {
                                li
                            } else if is_noop_bitand_mask(ri, li, out_bounds) {
                                ri
                            } else {
                                let (li_u, _) = wrap_interval_64(li, false);
                                let (ri_u, _) = wrap_interval_64(ri, false);
                                self.fit_bits(li_u.iv_bitand(ri_u), expr, consts)
                            }
                        } else {
                            let (li_u, _) = wrap_interval_64(li, false);
                            let (ri_u, _) = wrap_interval_64(ri, false);
                            self.fit_bits(li_u.iv_bitand(ri_u), expr, consts)
                        }
                    }
                    BinOp::Shl => {
                        let lhs_width = self.expr_int_ty(lhs, consts).and_then(|t| match t {
                            IrTy::U8 | IrTy::I8 => Some(8_i128),
                            IrTy::U16 | IrTy::I16 => Some(16),
                            IrTy::U32 | IrTy::I32 => Some(32),
                            IrTy::U64 | IrTy::I64 => Some(64),
                            _ => None,
                        });
                        if let Some(width) = lhs_width
                            && !ri.is_empty()
                            && (ri.hi < 0 || ri.lo >= width)
                        {
                            op_traps = true;
                        }
                        let (li_u, _) = wrap_interval_64(li, false);
                        let raw = wrap_interval_64(li_u.iv_shl(ri), false).0;
                        self.fit_bits(raw, expr, consts)
                    }
                    BinOp::Shr => {
                        let lhs_width = self.expr_int_ty(lhs, consts).and_then(|t| match t {
                            IrTy::U8 | IrTy::I8 => Some(8_i128),
                            IrTy::U16 | IrTy::I16 => Some(16),
                            IrTy::U32 | IrTy::I32 => Some(32),
                            IrTy::U64 | IrTy::I64 => Some(64),
                            _ => None,
                        });
                        if let Some(width) = lhs_width
                            && !ri.is_empty()
                            && (ri.hi < 0 || ri.lo >= width)
                        {
                            op_traps = true;
                        }
                        // A signed left operand shifts arithmetically.
                        match self.expr_int_ty(expr, consts) {
                            Some(ty) if is_signed_int_ir_ty(&ty) => {
                                self.fit_bits(li.iv_sar(ri), expr, consts)
                            }
                            None if li.lo < 0 => any_int(),
                            _ => self.fit_bits(
                                wrap_interval_64(li, false).0.iv_shr(ri),
                                expr,
                                consts,
                            ),
                        }
                    }
                    BinOp::Eq
                    | BinOp::Ne
                    | BinOp::Lt
                    | BinOp::Le
                    | BinOp::Gt
                    | BinOp::Ge
                    | BinOp::And
                    | BinOp::Or => Interval::new(0, 1),
                    BinOp::BitOr | BinOp::BitXor => {
                        self.fit_bits(Interval::new(0, i128::from(u64::MAX)), expr, consts)
                    }
                };
                if matches!(op, BinOp::Add)
                    && let Some(LinearForm::AddVars(a, b)) = &form
                    && let Some(cap) = self.get_sum_upper(a, b)
                {
                    iv = iv.intersect(Interval::new(i128::MIN / 4, cap));
                }
                if matches!(op, BinOp::Add)
                    && let Some(LinearForm::AddConst(p, k)) = &form
                    && self.is_offset_wrap_free(
                        p,
                        *k,
                        combine_signedness(
                            self.expr_signedness(lhs, consts),
                            self.expr_signedness(rhs, consts),
                        ),
                    )
                {
                    for ((a, b), &d) in &self.diffs {
                        if a == p
                            && let Some(other_iv) = self.vars.get(b).copied()
                            && other_iv.hi < i128::MAX / 4
                        {
                            let upper = other_iv.hi.saturating_add(d).saturating_add(*k);
                            iv = iv.intersect(Interval::new(i128::MIN / 4, upper));
                        }
                    }
                }
                let child_traps = match op {
                    BinOp::And => {
                        if l_traps {
                            true
                        } else if !self.unreachable {
                            let mut f_env = self.clone();
                            f_env.refine_cond(lhs, false, consts);
                            if f_env.unreachable {
                                let mut t_env = self.clone();
                                t_env.refine_cond(lhs, true, consts);
                                t_env.eval_interval_checked(rhs, consts).2
                            } else {
                                false
                            }
                        } else {
                            false
                        }
                    }
                    BinOp::Or => {
                        if l_traps {
                            true
                        } else if !self.unreachable {
                            let mut t_env = self.clone();
                            t_env.refine_cond(lhs, true, consts);
                            if t_env.unreachable {
                                let mut f_env = self.clone();
                                f_env.refine_cond(lhs, false, consts);
                                f_env.eval_interval_checked(rhs, consts).2
                            } else {
                                false
                            }
                        } else {
                            false
                        }
                    }
                    _ => l_traps || r_traps,
                };
                if matches!(op, BinOp::Add | BinOp::Sub | BinOp::Mul) {
                    let ty_iv = self
                        .expr_int_ty(expr, consts)
                        .and_then(|t| Interval::from_ir_ty(&t))
                        .unwrap_or_else(|| {
                            match combine_signedness(
                                self.expr_signedness(lhs, consts),
                                self.expr_signedness(rhs, consts),
                            ) {
                                Some(true) => {
                                    Interval::new(i128::from(i64::MIN), i128::from(i64::MAX))
                                }
                                Some(false) => Interval::new(0, i128::from(u64::MAX)),
                                None => Interval::new(i128::from(i64::MIN), i128::from(u64::MAX)),
                            }
                        });
                    let (clipped, trapped) = clip_trapping_interval(iv, ty_iv);
                    iv = clipped;
                    op_traps = trapped;
                    if child_traps || op_traps {
                        return (Interval::top(), None, true);
                    }
                    // Keep `form` intact: non-trapping executions never wrap.
                    return (iv, form, false);
                }
                if child_traps || op_traps {
                    (Interval::top(), None, true)
                } else {
                    (iv, form, false)
                }
            }
            Expr::Call { callee, args, .. }
                if !self.shadowed_builtins.contains(callee)
                    && parse_int_builtin(callee).is_some_and(|b| args.len() == b.arity()) =>
            {
                let Some(builtin) = parse_int_builtin(callee) else {
                    return (Interval::top(), None, false);
                };
                match builtin {
                    IntBuiltin::AsWrap(t) => {
                        let (arg_iv, _, arg_traps) = self.eval_interval_checked(&args[0], consts);
                        if arg_traps {
                            return (Interval::top(), None, true);
                        }
                        let wrapped =
                            wrap_interval_to_ty(arg_iv, &t).map_or_else(Interval::top, |(w, _)| w);
                        (wrapped, None, false)
                    }
                    IntBuiltin::Wrap(op) => {
                        let (li, _, l_traps) = self.eval_interval_checked(&args[0], consts);
                        let (ri, _, r_traps) = self.eval_interval_checked(&args[1], consts);
                        if l_traps || r_traps {
                            return (Interval::top(), None, true);
                        }
                        let Some(w_ty) = self.expr_int_ty(expr, consts) else {
                            return (Interval::top(), None, false);
                        };
                        let raw = match op {
                            BinOp::Add => li.iv_add(ri),
                            BinOp::Sub => li.iv_sub(ri),
                            BinOp::Mul => li.iv_mul(ri),
                            _ => return (Interval::top(), None, false),
                        };
                        let wrapped =
                            wrap_interval_to_ty(raw, &w_ty).map_or_else(Interval::top, |(w, _)| w);
                        (wrapped, None, false)
                    }
                    IntBuiltin::Try(_) | IntBuiltin::AsFloat(_) => {
                        let traps = args.iter().any(|a| self.eval_interval_checked(a, consts).2);
                        (Interval::top(), None, traps)
                    }
                }
            }
            Expr::Call { args, .. } => {
                let traps = args.iter().any(|a| self.eval_interval_checked(a, consts).2);
                (Interval::top(), None, traps)
            }
            Expr::Borrow { target, .. } | Expr::Try(target, _) => {
                let traps = self.eval_interval_checked(target, consts).2;
                (Interval::top(), None, traps)
            }
            _ => (Interval::top(), None, false),
        }
    }

    /// Discards the bits of the bit operation `expr` above the width of its type.
    /// `raw` holds the 64-bit results.
    fn fit_bits(&self, raw: Interval, expr: &Expr, consts: &BTreeMap<String, i128>) -> Interval {
        match self.expr_int_ty(expr, consts) {
            Some(ty) => wrap_interval_to_ty(raw, &ty).map_or_else(any_int, |(w, _)| w),
            // Every integer type holds `0..=127`.
            None if raw.lo >= 0 && raw.hi <= i128::from(i8::MAX) => raw,
            None => any_int(),
        }
    }

    fn expr_int_ty(&self, expr: &Expr, consts: &BTreeMap<String, i128>) -> Option<IrTy> {
        match expr {
            Expr::Int(_, _) => Some(IrTy::U64),
            Expr::Ident(n, _) => {
                if let Some(&b) = self.ty_bounds.get(n) {
                    ir_ty_from_bounds(b)
                } else if self.vars.contains_key(n) {
                    None
                } else if let Some(&b) = self.const_ty_bounds.get(n) {
                    ir_ty_from_bounds(b)
                } else {
                    consts
                        .get(n)
                        .map(|&v| if v < 0 { IrTy::I64 } else { IrTy::U64 })
                }
            }
            Expr::Field { .. } => expr_to_path(expr)
                .and_then(|p| self.ty_bounds.get(&p).copied())
                .and_then(ir_ty_from_bounds),
            Expr::Unary {
                op: UnOp::Neg,
                expr: inner,
                ..
            } => {
                if !is_syntax_int_literal_expr(inner)
                    && let Some(t) = self.expr_int_ty(inner, consts)
                    && is_signed_int_ir_ty(&t)
                {
                    Some(t)
                } else {
                    Some(IrTy::I64)
                }
            }
            Expr::Unary {
                op: UnOp::BitNot,
                expr: inner,
                ..
            } => {
                let t = self.expr_int_ty(inner, consts)?;
                Some(bit_not_ty(Some(&t)))
            }
            Expr::Bin {
                op: op @ (BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor | BinOp::Shl | BinOp::Shr),
                lhs,
                rhs,
                ..
            } => {
                let lt = self.expr_int_ty(lhs, consts)?;
                // A shift takes its type from the left operand only.
                let rt = match op {
                    BinOp::Shl | BinOp::Shr => lt.clone(),
                    _ => self.expr_int_ty(rhs, consts)?,
                };
                Some(bit_ty(*op, Some(&lt), lhs, Some(&rt), rhs))
            }
            Expr::Bin {
                op: BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem,
                lhs,
                rhs,
                ..
            } => {
                let lt = self.expr_int_ty(lhs, consts)?;
                let rt = self.expr_int_ty(rhs, consts)?;
                Some(arith_int_ty(
                    &lt,
                    is_int_literal_expr(lhs),
                    &rt,
                    is_int_literal_expr(rhs),
                ))
            }
            Expr::Call { callee, args, .. } if !self.shadowed_builtins.contains(callee) => {
                let b = parse_int_builtin(callee)?;
                if args.len() != b.arity() {
                    return None;
                }
                match b {
                    IntBuiltin::AsWrap(t) => Some(t),
                    IntBuiltin::Wrap(_) => {
                        let lt = self.expr_int_ty(&args[0], consts)?;
                        let rt = self.expr_int_ty(&args[1], consts)?;
                        Some(arith_int_ty(
                            &lt,
                            is_int_literal_expr(&args[0]),
                            &rt,
                            is_int_literal_expr(&args[1]),
                        ))
                    }
                    IntBuiltin::Try(_) | IntBuiltin::AsFloat(_) => None,
                }
            }
            Expr::If {
                then_body,
                else_body,
                ..
            } if is_int_literal_expr(expr) => {
                let tail_signed = |b: &[Stmt]| matches!(b.last(), Some(Stmt::Expr(t)) if self.expr_int_ty(t, consts).is_some_and(|ty| is_signed_int_ir_ty(&ty)));
                if tail_signed(then_body) || tail_signed(else_body) {
                    Some(IrTy::I64)
                } else {
                    Some(IrTy::U64)
                }
            }
            Expr::Match { arms, .. } if is_int_literal_expr(expr) => {
                let any_signed = arms.iter().any(|a| {
                    self.expr_int_ty(&a.expr, consts)
                        .is_some_and(|ty| is_signed_int_ir_ty(&ty))
                });
                if any_signed {
                    Some(IrTy::I64)
                } else {
                    Some(IrTy::U64)
                }
            }
            _ => None,
        }
    }

    /// Refines `self` assuming `expr` evaluates to `truth`.
    pub fn refine_cond(&mut self, expr: &Expr, truth: bool, consts: &BTreeMap<String, i128>) {
        if self.unreachable {
            return;
        }
        match expr {
            Expr::Bool(b, _) => {
                if *b != truth {
                    self.unreachable = true;
                }
            }
            Expr::Unary {
                op: UnOp::Not,
                expr: inner,
                ..
            } => {
                self.refine_cond(inner, !truth, consts);
            }
            Expr::Bin {
                op: BinOp::And,
                lhs,
                rhs,
                ..
            } => {
                if truth {
                    self.refine_cond(lhs, true, consts);
                    self.refine_cond(rhs, true, consts);
                } else {
                    let mut left_false = self.clone();
                    left_false.refine_cond(lhs, false, consts);
                    let mut right_false = self.clone();
                    right_false.refine_cond(lhs, true, consts);
                    right_false.refine_cond(rhs, false, consts);
                    *self = left_false.join(&right_false);
                }
            }
            Expr::Bin {
                op: BinOp::Or,
                lhs,
                rhs,
                ..
            } => {
                if !truth {
                    self.refine_cond(lhs, false, consts);
                    self.refine_cond(rhs, false, consts);
                } else {
                    let mut left_true = self.clone();
                    left_true.refine_cond(lhs, true, consts);
                    let mut right_true = self.clone();
                    right_true.refine_cond(lhs, false, consts);
                    right_true.refine_cond(rhs, true, consts);
                    *self = left_true.join(&right_true);
                }
            }
            Expr::Bin { op, lhs, rhs, .. } => {
                let eff_op = if truth { Some(*op) } else { negate_cmp(*op) };
                if let Some(cmp_op) = eff_op {
                    self.refine_cmp(cmp_op, lhs, rhs, consts);
                }
            }
            _ => {}
        }
    }

    fn expr_signedness(&self, expr: &Expr, consts: &BTreeMap<String, i128>) -> Option<bool> {
        match expr {
            Expr::Int(_, _) | Expr::Bool(_, _) => Some(false),
            Expr::Ident(n, _) => {
                if let Some(b) = self.ty_bounds.get(n) {
                    Some(b.lo < 0)
                } else if self.vars.contains_key(n) {
                    None
                } else if let Some(b) = self.const_ty_bounds.get(n) {
                    Some(b.lo < 0)
                } else {
                    consts.get(n).map(|&v| v < 0)
                }
            }
            Expr::Field { .. } => expr_to_path(expr)
                .and_then(|p| self.ty_bounds.get(&p))
                .map(|b| b.lo < 0),
            Expr::Unary { op: UnOp::Neg, .. } => Some(true),
            Expr::Unary { op: UnOp::Not, .. } => Some(false),
            Expr::Unary {
                op: UnOp::BitNot, ..
            }
            | Expr::Bin {
                op: BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor | BinOp::Shl | BinOp::Shr,
                ..
            } => self
                .expr_int_ty(expr, consts)
                .map(|t| is_signed_int_ir_ty(&t)),
            Expr::Bin {
                op:
                    BinOp::Eq
                    | BinOp::Ne
                    | BinOp::Lt
                    | BinOp::Le
                    | BinOp::Gt
                    | BinOp::Ge
                    | BinOp::And
                    | BinOp::Or,
                ..
            } => Some(false),
            Expr::Bin {
                op: BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem,
                lhs,
                rhs,
                ..
            } => combine_signedness(
                self.expr_signedness(lhs, consts),
                self.expr_signedness(rhs, consts),
            ),
            Expr::Call { callee, args, .. } if !self.shadowed_builtins.contains(callee) => {
                let b = parse_int_builtin(callee)?;
                if args.len() != b.arity() {
                    return None;
                }
                match b {
                    IntBuiltin::AsWrap(t) => Some(is_signed_int_ir_ty(&t)),
                    IntBuiltin::Wrap(_) => combine_signedness(
                        self.expr_signedness(&args[0], consts),
                        self.expr_signedness(&args[1], consts),
                    ),
                    IntBuiltin::Try(_) | IntBuiltin::AsFloat(_) => None,
                }
            }
            Expr::If { .. } | Expr::Match { .. } if is_int_literal_expr(expr) => self
                .expr_int_ty(expr, consts)
                .map(|t| is_signed_int_ir_ty(&t)),
            _ => None,
        }
    }

    fn is_const_sub_wrap_free(
        &self,
        c: i128,
        sub_r: &Expr,
        sub_path: &str,
        consts: &BTreeMap<String, i128>,
    ) -> bool {
        let xi = self.interval_of(sub_path);
        if xi.is_empty() {
            return false;
        }
        match self.expr_signedness(sub_r, consts) {
            Some(true) => {
                c.checked_sub(xi.hi)
                    .is_some_and(|v| v >= i128::from(i64::MIN))
                    && c.checked_sub(xi.lo)
                        .is_some_and(|v| v <= i128::from(i64::MAX))
            }
            Some(false) if c < 0 => {
                c.checked_sub(xi.hi)
                    .is_some_and(|v| v >= i128::from(i64::MIN))
                    && c.checked_sub(xi.lo)
                        .is_some_and(|v| v <= i128::from(i64::MAX))
            }
            Some(false) => c <= i128::from(u64::MAX) && xi.lo >= 0 && xi.hi <= c,
            None => c >= 0 && c <= i128::from(i64::MAX) && xi.lo >= 0 && xi.hi <= c,
        }
    }

    fn unwrap_noop_bitand<'e>(&self, expr: &'e Expr, consts: &BTreeMap<String, i128>) -> &'e Expr {
        let mut cur = expr;
        for _ in 0..16 {
            let Expr::Bin {
                op: BinOp::BitAnd,
                lhs,
                rhs,
                ..
            } = cur
            else {
                break;
            };
            let Some(out_ty) = self.expr_int_ty(cur, consts) else {
                break;
            };
            let Some(out_bounds) = Interval::from_ir_ty(&out_ty) else {
                break;
            };
            let (li, _, l_traps) = self.eval_interval_checked(lhs, consts);
            let (ri, _, r_traps) = self.eval_interval_checked(rhs, consts);
            if l_traps || r_traps {
                break;
            }
            if !is_int_literal_expr(lhs) && is_noop_bitand_mask(li, ri, out_bounds) {
                cur = lhs;
            } else if !is_int_literal_expr(rhs) && is_noop_bitand_mask(ri, li, out_bounds) {
                cur = rhs;
            } else if is_noop_bitand_mask(li, ri, out_bounds) {
                cur = lhs;
            } else if is_noop_bitand_mask(ri, li, out_bounds) {
                cur = rhs;
            } else {
                break;
            }
        }
        cur
    }

    fn refine_unsigned_bitand_eq(
        &mut self,
        bitand_expr: &Expr,
        target: Interval,
        consts: &BTreeMap<String, i128>,
    ) {
        let Expr::Bin {
            op: BinOp::BitAnd,
            lhs,
            rhs,
            ..
        } = bitand_expr
        else {
            return;
        };
        let Some(out_ty) = self.expr_int_ty(bitand_expr, consts) else {
            return;
        };
        let Some(out_bounds) = Interval::from_ir_ty(&out_ty) else {
            return;
        };
        if target.is_empty() || target.lo < 0 || target.hi > out_bounds.hi {
            return;
        }
        for (val_expr, mask_expr) in [(lhs.as_ref(), rhs.as_ref()), (rhs.as_ref(), lhs.as_ref())] {
            let (vi, _, vt) = self.eval_interval_checked(val_expr, consts);
            let (mi, _, mt) = self.eval_interval_checked(mask_expr, consts);
            if vt || mt || vi.is_empty() || vi.lo < 0 || vi.hi > out_bounds.hi {
                continue;
            }
            let (mi_u, _) = wrap_interval_64(mi, false);
            if mi_u.is_empty() || mi_u.lo != mi_u.hi {
                continue;
            }
            let Ok(mask_u64) = u64::try_from(mi_u.lo) else {
                continue;
            };
            if target.lo == target.hi
                && let Ok(t_u64) = u64::try_from(target.lo)
                && (t_u64 & !mask_u64) != 0
            {
                self.unreachable = true;
                return;
            }
            if let Some(vp) = expr_to_path(val_expr).filter(|p| !self.is_module_const(p, consts)) {
                self.tighten(&vp, Interval::new(target.lo, i128::MAX / 4));
            }
        }
    }

    fn refine_cmp(&mut self, op: BinOp, lhs: &Expr, rhs: &Expr, consts: &BTreeMap<String, i128>) {
        // In Backend Tier 1 C11 (`c11.rs`), mixed signed/unsigned comparisons cast both sides to
        // `(int64_t)`. Unsigned values above `i64::MAX` wrap negative, so skip refinement there.
        let (li, _) = self.eval_interval(lhs, consts);
        let (ri, _) = self.eval_interval(rhs, consts);
        let cmp_signed = combine_signedness(
            self.expr_signedness(lhs, consts),
            self.expr_signedness(rhs, consts),
        );
        if cmp_signed != Some(false)
            && (li.lo < i128::from(i64::MIN)
                || li.hi > i128::from(i64::MAX)
                || ri.lo < i128::from(i64::MIN)
                || ri.hi > i128::from(i64::MAX))
        {
            return;
        }
        if cmp_signed == Some(false)
            && (li.lo < 0
                || li.hi > i128::from(u64::MAX)
                || ri.lo < 0
                || ri.hi > i128::from(u64::MAX))
        {
            return;
        }

        // Handle `x <= C - y` and `x < C - y` sum-bound forms only when `C - y` cannot wrap.
        if let Some(lx) = expr_to_path(lhs)
            && !self.is_module_const(&lx, consts)
            && let Expr::Bin {
                op: BinOp::Sub,
                lhs: sub_l,
                rhs: sub_r,
                ..
            } = rhs
            && let (li, None) = self.eval_interval(sub_l, consts)
            && li.lo == li.hi
            && let Some(ry) = expr_to_path(sub_r)
            && !self.is_module_const(&ry, consts)
            && self.is_const_sub_wrap_free(li.lo, sub_r, &ry, consts)
        {
            match op {
                BinOp::Le => {
                    self.add_sum_upper(&lx, &ry, li.lo);
                    return;
                }
                BinOp::Lt => {
                    self.add_sum_upper(&lx, &ry, li.lo.saturating_sub(1));
                    return;
                }
                _ => {}
            }
        }

        // Handle `(C - x) >= K`, `(C - x) > K`, `K <= (C - x)`, and `K < (C - x)` when wrap-free.
        if let Expr::Bin {
            op: BinOp::Sub,
            lhs: sub_l,
            rhs: sub_r,
            ..
        } = lhs
            && let (ci, None) = self.eval_interval(sub_l, consts)
            && ci.lo == ci.hi
            && let Some(x) = expr_to_path(sub_r)
            && !self.is_module_const(&x, consts)
            && let (ki, None) = self.eval_interval(rhs, consts)
            && ki.lo == ki.hi
            && self.is_const_sub_wrap_free(ci.lo, sub_r, &x, consts)
        {
            match op {
                BinOp::Ge => {
                    let cap = ci.lo.saturating_sub(ki.lo);
                    self.tighten(&x, Interval::new(i128::MIN / 4, cap));
                    if ci.lo >= 0 && ki.lo >= 0 {
                        self.tighten(&x, Interval::new(i128::MIN / 4, ci.lo));
                    }
                    return;
                }
                BinOp::Gt => {
                    let cap = ci.lo.saturating_sub(ki.lo).saturating_sub(1);
                    self.tighten(&x, Interval::new(i128::MIN / 4, cap));
                    if ci.lo >= 0 && ki.lo >= 0 {
                        self.tighten(&x, Interval::new(i128::MIN / 4, ci.lo));
                    }
                    return;
                }
                _ => {}
            }
        }
        if let Expr::Bin {
            op: BinOp::Sub,
            lhs: sub_l,
            rhs: sub_r,
            ..
        } = rhs
            && let (ci, None) = self.eval_interval(sub_l, consts)
            && ci.lo == ci.hi
            && let Some(x) = expr_to_path(sub_r)
            && !self.is_module_const(&x, consts)
            && let (ki, None) = self.eval_interval(lhs, consts)
            && ki.lo == ki.hi
            && self.is_const_sub_wrap_free(ci.lo, sub_r, &x, consts)
        {
            match op {
                BinOp::Le => {
                    let cap = ci.lo.saturating_sub(ki.lo);
                    self.tighten(&x, Interval::new(i128::MIN / 4, cap));
                    if ci.lo >= 0 && ki.lo >= 0 {
                        self.tighten(&x, Interval::new(i128::MIN / 4, ci.lo));
                    }
                    return;
                }
                BinOp::Lt => {
                    let cap = ci.lo.saturating_sub(ki.lo).saturating_sub(1);
                    self.tighten(&x, Interval::new(i128::MIN / 4, cap));
                    if ci.lo >= 0 && ki.lo >= 0 {
                        self.tighten(&x, Interval::new(i128::MIN / 4, ci.lo));
                    }
                    return;
                }
                _ => {}
            }
        }

        // Handle wrap-safe `(x + k) < y` / `(x + k) <= y` / `(x - k) < y` offset refinement.
        if matches!(op, BinOp::Lt | BinOp::Le)
            && let Some((lp, lk)) = self.expr_to_linear_offset(lhs, consts)
            && lk != 0
            && self.is_offset_wrap_free(&lp, lk, self.expr_signedness(lhs, consts))
        {
            let (ri, _) = self.eval_interval(rhs, consts);
            let rpath = expr_to_path(rhs).filter(|p| !self.is_module_const(p, consts));
            match op {
                BinOp::Lt => {
                    self.tighten(
                        &lp,
                        Interval::new(i128::MIN / 4, ri.hi.saturating_sub(lk).saturating_sub(1)),
                    );
                    if let Some(rp) = &rpath {
                        self.add_diff(&lp, rp, lk.saturating_neg().saturating_sub(1));
                    }
                }
                BinOp::Le => {
                    self.tighten(&lp, Interval::new(i128::MIN / 4, ri.hi.saturating_sub(lk)));
                    if let Some(rp) = &rpath {
                        self.add_diff(&lp, rp, lk.saturating_neg());
                    }
                }
                _ => {}
            }
            return;
        }

        let l_unwrapped = self.unwrap_noop_bitand(lhs, consts);
        let r_unwrapped = self.unwrap_noop_bitand(rhs, consts);
        let lpath = expr_to_path(l_unwrapped).filter(|p| !self.is_module_const(p, consts));
        let rpath = expr_to_path(r_unwrapped).filter(|p| !self.is_module_const(p, consts));

        match op {
            BinOp::Eq => {
                let both = li.intersect(ri);
                if both.is_empty() {
                    self.unreachable = true;
                    return;
                }
                if let Some(lp) = &lpath {
                    self.tighten(lp, both);
                } else {
                    self.refine_unsigned_bitand_eq(lhs, both, consts);
                }
                if let Some(rp) = &rpath {
                    self.tighten(rp, both);
                } else {
                    self.refine_unsigned_bitand_eq(rhs, both, consts);
                }
                if let (Some(lp), Some(rp)) = (&lpath, &rpath) {
                    self.add_diff(lp, rp, 0);
                    self.add_diff(rp, lp, 0);
                }
            }
            BinOp::Ne => {
                if (!li.is_empty()
                    && !ri.is_empty()
                    && li.lo == li.hi
                    && ri.lo == ri.hi
                    && li.lo == ri.lo)
                    || (lpath.is_some() && lpath == rpath)
                    || matches!(
                        (&lpath, &rpath),
                        (Some(lp), Some(rp))
                            if self.diffs.get(&(lp.clone(), rp.clone())).is_some_and(|&c| c <= 0)
                                && self.diffs.get(&(rp.clone(), lp.clone())).is_some_and(|&c| c <= 0)
                    )
                {
                    self.unreachable = true;
                    return;
                }
                if let (Some(lp), _) = (&lpath, &rpath)
                    && ri.lo == ri.hi
                {
                    if ri.lo == 0 {
                        self.non_zero.insert(lp.clone());
                        if li.lo == 0 {
                            self.tighten(lp, Interval::new(1, li.hi));
                        }
                        if li.hi == 0 {
                            self.tighten(lp, Interval::new(li.lo, -1));
                        }
                    } else if li.lo == ri.lo {
                        self.tighten(lp, Interval::new(li.lo.saturating_add(1), li.hi));
                    } else if li.hi == ri.lo {
                        self.tighten(lp, Interval::new(li.lo, li.hi.saturating_sub(1)));
                    }
                }
                if let (_, Some(rp)) = (&lpath, &rpath)
                    && li.lo == li.hi
                {
                    if li.lo == 0 {
                        self.non_zero.insert(rp.clone());
                        if ri.lo == 0 {
                            self.tighten(rp, Interval::new(1, ri.hi));
                        }
                        if ri.hi == 0 {
                            self.tighten(rp, Interval::new(ri.lo, -1));
                        }
                    } else if ri.lo == li.lo {
                        self.tighten(rp, Interval::new(ri.lo.saturating_add(1), ri.hi));
                    } else if ri.hi == li.lo {
                        self.tighten(rp, Interval::new(ri.lo, ri.hi.saturating_sub(1)));
                    }
                }
            }
            BinOp::Le => {
                if !li.is_empty() && !ri.is_empty() && li.lo > ri.hi {
                    self.unreachable = true;
                    return;
                }
                if let Some(lp) = &lpath {
                    self.tighten(lp, Interval::new(i128::MIN / 4, ri.hi));
                }
                if let Some(rp) = &rpath {
                    self.tighten(rp, Interval::new(li.lo, i128::MAX / 4));
                }
                if let (Some(lp), Some(rp)) = (&lpath, &rpath) {
                    self.add_diff(lp, rp, 0);
                }
            }
            BinOp::Lt => {
                if !li.is_empty() && !ri.is_empty() && li.lo >= ri.hi {
                    self.unreachable = true;
                    return;
                }
                if let Some(lp) = &lpath {
                    self.tighten(lp, Interval::new(i128::MIN / 4, ri.hi.saturating_sub(1)));
                }
                if let Some(rp) = &rpath {
                    self.tighten(rp, Interval::new(li.lo.saturating_add(1), i128::MAX / 4));
                }
                if let (Some(lp), Some(rp)) = (&lpath, &rpath) {
                    self.add_diff(lp, rp, -1);
                }
            }
            BinOp::Ge => self.refine_cmp(BinOp::Le, rhs, lhs, consts),
            BinOp::Gt => self.refine_cmp(BinOp::Lt, rhs, lhs, consts),
            _ => {}
        }
    }

    fn cast_arith_operands(
        &self,
        li: Interval,
        ri: Interval,
        op_signed: Option<bool>,
    ) -> (Interval, Interval, bool) {
        match op_signed {
            Some(signed) => {
                let (li_c, l_fit) = wrap_interval_64(li, signed);
                let (ri_c, r_fit) = wrap_interval_64(ri, signed);
                (li_c, ri_c, l_fit && r_fit)
            }
            None => {
                if li.lo >= 0
                    && li.hi <= i128::from(i64::MAX)
                    && ri.lo >= 0
                    && ri.hi <= i128::from(i64::MAX)
                {
                    (li, ri, true)
                } else {
                    (Interval::top(), Interval::top(), false)
                }
            }
        }
    }

    /// Returns the exact unclipped `i128` interval for `Add`, `Sub`, or `Mul`,
    /// tightened with relational facts in `self`, plus whether either child traps.
    pub(crate) fn exact_arith_interval(
        &self,
        op: BinOp,
        lhs: &Expr,
        rhs: &Expr,
        consts: &BTreeMap<String, i128>,
        target_signed: Option<bool>,
    ) -> (Interval, bool) {
        let (li, lf, l_traps) = self.eval_interval_checked(lhs, consts);
        let (ri, rf, r_traps) = self.eval_interval_checked(rhs, consts);
        let eff_signed = target_signed.or_else(|| {
            combine_signedness(
                self.expr_signedness(lhs, consts),
                self.expr_signedness(rhs, consts),
            )
        });
        let (li_c, ri_c, both_fit) = self.cast_arith_operands(li, ri, eff_signed);
        let mut iv = match op {
            BinOp::Add => li_c.iv_add(ri_c),
            BinOp::Sub => li_c.iv_sub(ri_c),
            _ => li_c.iv_mul(ri_c),
        };
        let apply_add_const_diffs = |iv: &mut Interval, p: &str, k: i128| {
            for ((a, b), &d) in &self.diffs {
                if a == p
                    && let Some(b_iv) = self.vars.get(b).copied()
                    && b_iv.hi < i128::MAX / 4
                    && let Some(upper) = b_iv.hi.checked_add(d).and_then(|v| v.checked_add(k))
                {
                    *iv = iv.intersect(Interval::new(i128::MIN / 4, upper));
                }
                if b == p
                    && let Some(a_iv) = self.vars.get(a).copied()
                    && a_iv.lo > i128::MIN / 4
                    && let Some(lower) = a_iv.lo.checked_sub(d).and_then(|v| v.checked_add(k))
                {
                    *iv = iv.intersect(Interval::new(lower, i128::MAX / 4));
                }
            }
        };
        if both_fit {
            match op {
                BinOp::Add => {
                    if let (Some(LinearForm::Alias(a)), Some(LinearForm::Alias(b))) = (&lf, &rf)
                        && let Some(cap) = self.get_sum_upper(a, b)
                    {
                        iv = iv.intersect(Interval::new(i128::MIN / 4, cap));
                    }
                    if let (Some(LinearForm::Alias(p)), None) = (&lf, &rf)
                        && ri.lo == ri.hi
                    {
                        apply_add_const_diffs(&mut iv, p, ri.lo);
                    } else if let (None, Some(LinearForm::Alias(p))) = (&lf, &rf)
                        && li.lo == li.hi
                    {
                        apply_add_const_diffs(&mut iv, p, li.lo);
                    }
                }
                BinOp::Sub => {
                    if let (Some(LinearForm::Alias(p)), None) = (&lf, &rf)
                        && ri.lo == ri.hi
                        && let Some(k) = ri.lo.checked_neg()
                    {
                        apply_add_const_diffs(&mut iv, p, k);
                    } else if let (Some(LinearForm::Alias(a)), Some(LinearForm::Alias(b))) =
                        (&lf, &rf)
                    {
                        if let Some(&d_hi) = self.diffs.get(&(a.clone(), b.clone())) {
                            iv = iv.intersect(Interval::new(i128::MIN / 4, d_hi));
                        }
                        if let Some(&d_lo) = self.diffs.get(&(b.clone(), a.clone()))
                            && let Some(lower) = d_lo.checked_neg()
                        {
                            iv = iv.intersect(Interval::new(lower, i128::MAX / 4));
                        }
                    }
                }
                _ => {}
            }
        }
        (iv, l_traps || r_traps)
    }

    /// Returns `true` when evaluating `expr` under `self` may trigger a runtime trap.
    pub fn expr_may_trap(&self, expr: &Expr, consts: &BTreeMap<String, i128>) -> bool {
        self.expr_may_trap_inner(expr, consts, false)
    }

    fn expr_may_trap_inner(
        &self,
        expr: &Expr,
        consts: &BTreeMap<String, i128>,
        allow_checked_index: bool,
    ) -> bool {
        if self.unreachable {
            return false;
        }
        match expr {
            Expr::Int(_, _) | Expr::Bool(_, _) | Expr::Str(_, _) => false,
            Expr::Ident(name, _) => {
                self.is_unshadowed_const(name) && self.may_trap_consts.contains(name)
            }
            Expr::Field { target, .. } | Expr::Borrow { target, .. } => {
                self.expr_may_trap_inner(target, consts, allow_checked_index)
            }
            Expr::Index { target, index, .. } => {
                if allow_checked_index {
                    self.expr_may_trap_inner(target, consts, true)
                        || self.expr_may_trap_inner(index, consts, true)
                } else {
                    true
                }
            }
            Expr::Unary {
                op, expr: inner, ..
            } => {
                if self.expr_may_trap_inner(inner, consts, allow_checked_index) {
                    return true;
                }
                if *op == UnOp::Neg && !is_syntax_int_literal_expr(inner) {
                    let Some(ty) = self.expr_int_ty(inner, consts) else {
                        return true;
                    };
                    if is_signed_int_ir_ty(&ty) {
                        let Some(ty_iv) = Interval::from_ir_ty(&ty) else {
                            return true;
                        };
                        let (iv, _, traps) = self.eval_interval_checked(inner, consts);
                        if traps {
                            return true;
                        }
                        let exact = iv.iv_neg();
                        return !exact.is_empty() && (exact.lo < ty_iv.lo || exact.hi > ty_iv.hi);
                    }
                }
                false
            }
            Expr::Bin { op, lhs, rhs, .. } => match op {
                BinOp::And => {
                    if self.expr_may_trap_inner(lhs, consts, allow_checked_index) {
                        return true;
                    }
                    let mut rhs_env = self.clone();
                    rhs_env.refine_cond(lhs, true, consts);
                    rhs_env.expr_may_trap_inner(rhs, consts, allow_checked_index)
                }
                BinOp::Or => {
                    if self.expr_may_trap_inner(lhs, consts, allow_checked_index) {
                        return true;
                    }
                    let mut rhs_env = self.clone();
                    rhs_env.refine_cond(lhs, false, consts);
                    rhs_env.expr_may_trap_inner(rhs, consts, allow_checked_index)
                }
                BinOp::Add | BinOp::Sub | BinOp::Mul => {
                    if self.expr_may_trap_inner(lhs, consts, allow_checked_index)
                        || self.expr_may_trap_inner(rhs, consts, allow_checked_index)
                    {
                        return true;
                    }
                    let Some(ty_iv) = self
                        .expr_int_ty(expr, consts)
                        .and_then(|t| Interval::from_ir_ty(&t))
                    else {
                        return true;
                    };
                    let target_signed = self
                        .expr_int_ty(expr, consts)
                        .map(|t| is_signed_int_ir_ty(&t));
                    let (exact, child_traps) =
                        self.exact_arith_interval(*op, lhs, rhs, consts, target_signed);
                    child_traps
                        || (!exact.is_empty() && (exact.lo < ty_iv.lo || exact.hi > ty_iv.hi))
                }
                BinOp::Div | BinOp::Rem => {
                    if self.expr_may_trap_inner(lhs, consts, allow_checked_index)
                        || self.expr_may_trap_inner(rhs, consts, allow_checked_index)
                    {
                        return true;
                    }
                    let (li, _, lt) = self.eval_interval_checked(lhs, consts);
                    let (ri, _, rt) = self.eval_interval_checked(rhs, consts);
                    if lt || rt {
                        return true;
                    }
                    let signed_opt = combine_signedness(
                        self.expr_signedness(lhs, consts),
                        self.expr_signedness(rhs, consts),
                    );
                    if signed_opt != Some(false) {
                        let (li_s, _) = wrap_interval_64(li, true);
                        let (ri_s, _) = wrap_interval_64(ri, true);
                        if ri_s.contains(0) {
                            return true;
                        }
                        let min_val = self
                            .expr_int_ty(expr, consts)
                            .and_then(|t| Interval::from_ir_ty(&t))
                            .map_or(i128::from(i64::MIN), |iv| iv.lo);
                        if (li_s.contains(min_val) || li_s.contains(i128::from(i64::MIN)))
                            && ri_s.contains(-1)
                        {
                            return true;
                        }
                        if *op == BinOp::Div
                            && let Some(w) = self.expr_int_ty(expr, consts)
                            && matches!(strip_ref_ty(&w), IrTy::I8 | IrTy::I16 | IrTy::I32)
                            && let Some((_, hi)) = int_ty_bounds(&w)
                        {
                            let q = li_s.iv_div(ri_s);
                            if q.is_empty() || q.hi > hi {
                                return true;
                            }
                        }
                    } else {
                        let (ri_u, _) = wrap_interval_64(ri, false);
                        if ri_u.contains(0) {
                            return true;
                        }
                    }
                    false
                }
                BinOp::Shl | BinOp::Shr => {
                    if self.expr_may_trap_inner(lhs, consts, allow_checked_index)
                        || self.expr_may_trap_inner(rhs, consts, allow_checked_index)
                    {
                        return true;
                    }
                    let Some(width) = self.expr_int_ty(lhs, consts).and_then(|t| match t {
                        IrTy::U8 | IrTy::I8 => Some(8_i128),
                        IrTy::U16 | IrTy::I16 => Some(16),
                        IrTy::U32 | IrTy::I32 => Some(32),
                        IrTy::U64 | IrTy::I64 => Some(64),
                        _ => None,
                    }) else {
                        return true;
                    };
                    let (ri, _, rt) = self.eval_interval_checked(rhs, consts);
                    rt || ri.is_empty() || ri.lo < 0 || ri.hi >= width
                }
                _ => {
                    self.expr_may_trap_inner(lhs, consts, allow_checked_index)
                        || self.expr_may_trap_inner(rhs, consts, allow_checked_index)
                }
            },
            Expr::Call { callee, args, .. } => {
                let is_safe_builtin = !self.shadowed_builtins.contains(callee)
                    && (matches!(
                        parse_int_builtin(callee),
                        Some(b @ (IntBuiltin::AsWrap(_) | IntBuiltin::Wrap(_))) if args.len() == b.arity()
                    ) || callee == "Ok"
                        || callee.ends_with("::Ok")
                        || callee == "Err"
                        || callee.ends_with("::Err")
                        || callee == "Some"
                        || callee.ends_with("::Some")
                        || callee == "Handle::new"
                        || callee.ends_with("::Handle::new")
                        || callee == "ct_eq");
                if is_safe_builtin {
                    args.iter()
                        .any(|a| self.expr_may_trap_inner(a, consts, allow_checked_index))
                } else {
                    true
                }
            }
            Expr::MethodCall {
                receiver,
                method,
                args,
                ..
            } => {
                if args.is_empty() && matches!(method.as_str(), "index" | "generation" | "is_valid")
                {
                    self.expr_may_trap_inner(receiver, consts, allow_checked_index)
                } else {
                    true
                }
            }
            Expr::ArrayLit(items, _) => items
                .iter()
                .any(|it| self.expr_may_trap_inner(it, consts, allow_checked_index)),
            Expr::ArrayRepeat { value, .. } => {
                self.expr_may_trap_inner(value, consts, allow_checked_index)
            }
            Expr::StructLit { fields, .. } => fields
                .iter()
                .any(|(_, fe)| self.expr_may_trap_inner(fe, consts, allow_checked_index)),
            _ => true,
        }
    }

    /// Returns `true` when `expr` is definitely satisfied under `self`.
    pub fn proves_cond(&self, expr: &Expr, consts: &BTreeMap<String, i128>) -> bool {
        if self.unreachable {
            return true;
        }
        if self.expr_may_trap(expr, consts) {
            return false;
        }
        let mut negated = self.clone();
        negated.refine_cond(expr, false, consts);
        negated.unreachable
    }

    /// Like [`Self::proves_cond`], but permits array indexing whose bounds have
    /// already been proved by the caller's obligation check.
    pub(crate) fn proves_cond_with_checked_bounds(
        &self,
        expr: &Expr,
        consts: &BTreeMap<String, i128>,
    ) -> bool {
        if self.unreachable {
            return true;
        }
        if self.expr_may_trap_inner(expr, consts, true) {
            return false;
        }
        let mut negated = self.clone();
        negated.refine_cond(expr, false, consts);
        negated.unreachable
    }

    fn expr_to_linear_offset(
        &self,
        expr: &Expr,
        consts: &BTreeMap<String, i128>,
    ) -> Option<(String, i128)> {
        if let Some(p) = expr_to_path(expr) {
            return (!self.is_module_const(&p, consts)).then_some((p, 0));
        }
        if let Expr::Bin { op, lhs, rhs, .. } = expr {
            let (li, lf) = self.eval_interval(lhs, consts);
            let (ri, rf) = self.eval_interval(rhs, consts);
            match op {
                BinOp::Add => {
                    if let (Some(LinearForm::Alias(p)), None) = (&lf, &rf)
                        && !self.is_module_const(p, consts)
                        && ri.lo == ri.hi
                    {
                        return Some((p.clone(), ri.lo));
                    }
                    if let (None, Some(LinearForm::Alias(p))) = (&lf, &rf)
                        && !self.is_module_const(p, consts)
                        && li.lo == li.hi
                    {
                        return Some((p.clone(), li.lo));
                    }
                }
                BinOp::Sub => {
                    if let (Some(LinearForm::Alias(p)), None) = (&lf, &rf)
                        && !self.is_module_const(p, consts)
                        && ri.lo == ri.hi
                    {
                        return Some((p.clone(), ri.lo.checked_neg()?));
                    }
                }
                _ => {}
            }
        }
        None
    }
}

fn combine_signedness(a: Option<bool>, b: Option<bool>) -> Option<bool> {
    match (a, b) {
        (Some(true), _) | (_, Some(true)) => Some(true),
        (Some(false), Some(false)) => Some(false),
        _ => None,
    }
}

/// Clips an exact `i128` interval to the valid range of a trapping integer op.
/// Returns `(Interval::top(), true)` when no returning value exists so downstream
/// analysis never wraps or marks the path unreachable.
fn clip_trapping_interval(exact: Interval, ty_iv: Interval) -> (Interval, bool) {
    if exact.is_empty() {
        return (Interval::bottom(), false);
    }
    let clipped = exact.intersect(ty_iv);
    if clipped.is_empty() {
        (Interval::top(), true)
    } else {
        (clipped, false)
    }
}

pub(crate) fn wrap_interval_64(iv: Interval, signed: bool) -> (Interval, bool) {
    let ty_iv = if signed {
        Interval::new(i128::from(i64::MIN), i128::from(i64::MAX))
    } else {
        Interval::new(0, i128::from(u64::MAX))
    };
    if iv.is_empty() {
        return (Interval::bottom(), true);
    }
    if iv.lo >= ty_iv.lo && iv.hi <= ty_iv.hi {
        return (iv, true);
    }
    let modulus = 1_i128 << 64;
    if iv.hi.checked_sub(iv.lo).is_some_and(|span| span < modulus)
        && let (Some(lo_off), Some(hi_off)) =
            (iv.lo.checked_sub(ty_iv.lo), iv.hi.checked_sub(ty_iv.lo))
        && let (Some(w_lo), Some(w_hi)) = (
            ty_iv.lo.checked_add(lo_off.rem_euclid(modulus)),
            ty_iv.lo.checked_add(hi_off.rem_euclid(modulus)),
        )
        && w_lo <= w_hi
    {
        return (Interval::new(w_lo, w_hi), false);
    }
    (ty_iv, false)
}

fn canonical_pair(a: &str, b: &str) -> (String, String) {
    if a <= b {
        (a.to_owned(), b.to_owned())
    } else {
        (b.to_owned(), a.to_owned())
    }
}

fn negate_cmp(op: BinOp) -> Option<BinOp> {
    match op {
        BinOp::Eq => Some(BinOp::Ne),
        BinOp::Ne => Some(BinOp::Eq),
        BinOp::Lt => Some(BinOp::Ge),
        BinOp::Le => Some(BinOp::Gt),
        BinOp::Gt => Some(BinOp::Le),
        BinOp::Ge => Some(BinOp::Lt),
        _ => None,
    }
}

/// Flattens `Ident` and nested `Field` expressions into a dotted path key.
pub fn expr_to_path(expr: &Expr) -> Option<String> {
    match expr {
        Expr::Ident(n, _) => Some(n.clone()),
        Expr::Field { target, name, .. } => {
            let base = expr_to_path(target)?;
            Some(format!("{base}.{name}"))
        }
        _ => None,
    }
}

/// An interval that holds every value of every integer type.
fn any_int() -> Interval {
    Interval::new(i128::from(i64::MIN), i128::from(u64::MAX))
}

fn is_noop_bitand_mask(val_iv: Interval, mask_iv: Interval, out_bounds: Interval) -> bool {
    if val_iv.is_empty()
        || mask_iv.is_empty()
        || val_iv.lo < 0
        || val_iv.lo < out_bounds.lo
        || val_iv.hi > out_bounds.hi
    {
        return false;
    }
    let Ok(hi_u64) = u64::try_from(val_iv.hi) else {
        return false;
    };
    let (mask_u, _) = wrap_interval_64(mask_iv, false);
    if mask_u.is_empty() || mask_u.lo != mask_u.hi {
        return false;
    }
    let Ok(mask_u64) = u64::try_from(mask_u.lo) else {
        return false;
    };
    let needed_bits: u64 = if hi_u64 == 0 {
        0
    } else {
        u64::MAX >> hi_u64.leading_zeros()
    };
    (mask_u64 & needed_bits) == needed_bits
}

#[cfg(test)]
mod soundness_tests {
    use super::*;
    use srx_sn::frontend::Span;

    #[test]
    fn iv_shl_does_not_unsoundly_wrap_high_bits() {
        let lhs = Interval::new(0, (1_i128 << 65) + 1);
        let rhs = Interval::singleton(63);
        let shifted = lhs.iv_shl(rhs);
        assert_eq!(shifted, Interval::top());
    }

    #[test]
    fn iv_rem_covers_i128_max_when_divisor_includes_i128_min() {
        let lhs = Interval::new(0, i128::MAX);
        let rhs = Interval::new(i128::MIN, -1);
        let rem = lhs.iv_rem(rhs);
        assert!(rem.contains(i128::MAX % i128::MIN));
    }

    #[test]
    fn eval_interval_signed_shl_keeps_the_signed_type() {
        let mut env = RelEnv::default();
        let i64_iv = Interval::new(i128::from(i64::MIN), i128::from(i64::MAX));
        env.set_ty_bound("x", i64_iv);
        env.set_var("x", Interval::new(-4, -1), None);
        let sp = Span::single(1, 1);
        let expr = Expr::Bin {
            op: BinOp::Shl,
            lhs: Box::new(Expr::Ident("x".to_owned(), sp)),
            rhs: Box::new(Expr::Int(1, sp)),
            span: sp,
        };
        let (iv, _) = env.eval_interval(&expr, &BTreeMap::new());
        // `Backend Tier 1` gives `x << 1` the type of `x`, so `-4 << 1` is `-8`.
        assert!(iv.contains(-8), "expected -8 in {iv:?}");
        assert!(
            !iv.contains(i128::from((-4_i64 as u64).wrapping_shl(1))),
            "an `I64` shift has no value above `i64::MAX`: {iv:?}"
        );
    }

    #[test]
    fn eval_interval_checked_unsigned_neg_wraps_to_i64_without_trapping() {
        let mut env = RelEnv::default();
        let u64_iv = Interval::new(0, i128::from(u64::MAX));
        env.set_ty_bound("x", u64_iv);
        env.set_var("x", u64_iv, None);
        let sp = Span::single(1, 1);
        let expr = Expr::Unary {
            op: UnOp::Neg,
            expr: Box::new(Expr::Ident("x".to_owned(), sp)),
            span: sp,
        };
        let (iv, form, traps) = env.eval_interval_checked(&expr, &BTreeMap::new());
        assert_eq!(
            iv,
            Interval::new(i128::from(i64::MIN), i128::from(i64::MAX))
        );
        assert_eq!(form, None);
        assert!(!traps);
    }

    #[test]
    fn eval_interval_checked_literal_neg_wraps_to_i64() {
        let env = RelEnv::default();
        let sp = Span::single(1, 1);
        let neg_bitnot_zero = Expr::Unary {
            op: UnOp::Neg,
            expr: Box::new(Expr::Unary {
                op: UnOp::BitNot,
                expr: Box::new(Expr::Int(0, sp)),
                span: sp,
            }),
            span: sp,
        };
        let (iv, _, traps) = env.eval_interval_checked(&neg_bitnot_zero, &BTreeMap::new());
        assert_eq!(iv, Interval::singleton(1));
        assert!(!traps);

        let neg_neg_i64_min = Expr::Unary {
            op: UnOp::Neg,
            expr: Box::new(Expr::Unary {
                op: UnOp::Neg,
                expr: Box::new(Expr::Int(i64::MIN as u64, sp)),
                span: sp,
            }),
            span: sp,
        };
        let (iv2, _, traps2) = env.eval_interval_checked(&neg_neg_i64_min, &BTreeMap::new());
        assert_eq!(iv2, Interval::singleton(i128::from(i64::MIN)));
        assert!(!traps2);
    }

    #[test]
    fn syntax_int_literal_excludes_marked_for_var_and_traps_on_neg_min() {
        let sp = Span::single(1, 1);
        let marked = format!("i{}", srx_sn::LITERAL_MARK);
        let ident = Expr::Ident(marked.clone(), sp);
        assert!(is_int_literal_expr(&ident));
        assert!(!is_syntax_int_literal_expr(&ident));

        let mut env = RelEnv::default();
        let i64_iv = Interval::new(i128::from(i64::MIN), i128::from(i64::MAX));
        env.set_ty_bound(&marked, i64_iv);
        env.set_var(&marked, Interval::singleton(i128::from(i64::MIN)), None);
        let neg_i = Expr::Unary {
            op: UnOp::Neg,
            expr: Box::new(ident),
            span: sp,
        };
        let (_, _, traps) = env.eval_interval_checked(&neg_i, &BTreeMap::new());
        assert!(traps);
    }
}
