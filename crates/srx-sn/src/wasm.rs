//! `Backend Tier 2` (`wasm32` / `WASI 0.3`) binary emitter (`sn-emit-wasm`, `specs/wasm.md`).
//!
//! Pure stable Rust, zero external crates, `#![forbid(unsafe_code)]`, linear-memory MVP
//! WebAssembly (no `WasmGC`), deterministic trap parity with `Backend Tier 1` ISO C11 (`G10`).

use crate::backend_common::{
    ensure_safe_dir_nofollow, is_float_ty, is_int_ty, is_signed_int_ty, scan_fn_for_crypto_token,
    scan_name_for_crypto_token, shift_bit_width, validate_artifact_stem, write_regular_atomic,
};
use crate::c11::ContractMode;
use crate::fault::SnFaultKind;
use crate::frontend::{AssignOp, BinOp, Diagnostic, Effect, Expr, FixKind, Span, Stmt, UnOp};
use crate::ir::{ContractIr, ContractKind, EnumIr, ExternIr, FnIr, IrTy, ModuleIr, StructIr};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::Path;

/// Binary WebAssembly, `WASI 0.3` `WIT` capability interface, and source-map artifacts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WasmArtifacts {
    pub wasm_bytes: Vec<u8>,
    pub wit_source: String,
    pub source_map_yaml: String,
}

/// Host-tier DoS and isolation preset (`specs/wasm.md` §2, `Q3`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HostPreset {
    /// Targets `512 MiB` SBCs (`<= 32 MiB` idle `VmRSS`).
    SbcTight,
    /// Targets desktop and CLI guests (`bgrep`, `bjq`, `pn-web`).
    #[default]
    DesktopCli,
}

impl HostPreset {
    /// Returns the canonical CLI name for this preset.
    pub const fn canonical_name(self) -> &'static str {
        match self {
            Self::SbcTight => "sbc-tight",
            Self::DesktopCli => "desktop-cli",
        }
    }

    /// Maximum linear memory size in `64 KiB` pages.
    pub const fn max_mem_pages(self) -> u32 {
        match self {
            Self::SbcTight => 128,
            Self::DesktopCli => MAX_MEM_PAGES,
        }
    }

    /// Cumulative per-invocation `cabi_realloc` cap in bytes.
    pub const fn max_realloc_bytes(self) -> u32 {
        match self {
            Self::SbcTight => 65_536,
            Self::DesktopCli => 1_048_576,
        }
    }

    /// Chunked host-mediated stream frame size in bytes.
    pub const fn chunk_stream_bytes(self) -> u32 {
        match self {
            Self::SbcTight => 65_536,
            Self::DesktopCli => 262_144,
        }
    }

    /// Default execution fuel budget per guest invocation.
    pub const fn fuel_budget(self) -> u64 {
        match self {
            Self::SbcTight => 1_000_000,
            Self::DesktopCli => 20_000_000,
        }
    }

    /// Maximum host PQC calls allowed per second per instance.
    pub const fn pqc_rate_limit_per_sec(self) -> u32 {
        match self {
            Self::SbcTight => 64,
            Self::DesktopCli => 512,
        }
    }
}

/// Options controlling `Backend Tier 2` code emission.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WasmOptions {
    pub contract_mode: ContractMode,
    pub host_preset: HostPreset,
    pub emit_debug: bool,
    pub emit_eval_v1: bool,
    pub emit_studio_v1: bool,
}

/// Initial downward shadow stack pointer (`512 KiB` within `1 MiB` min linear memory).
const INITIAL_STACK_POINTER: i32 = 524_288;
/// Base linear-memory offset for static rodata growing upward above the downward shadow stack.
const DATA_SEGMENT_BASE: u32 = 524_288;
/// Initial linear memory size in `64 KiB` pages (`1 MiB`).
const MIN_MEM_PAGES: u32 = 16;
/// Maximum linear memory size in `64 KiB` pages (`16 MiB`).
const MAX_MEM_PAGES: u32 = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
enum ValType {
    I32,
    I64,
    F32,
    F64,
}

impl ValType {
    const fn byte(self) -> u8 {
        match self {
            Self::I32 => 0x7F,
            Self::I64 => 0x7E,
            Self::F32 => 0x7D,
            Self::F64 => 0x7C,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct FuncSig {
    params: Vec<ValType>,
    results: Vec<ValType>,
}

const SPEC_HELPER_MIN_USES: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum IdxLoadKind {
    I32,
    I64,
    U8,
}

impl IdxLoadKind {
    fn from_ty_and_sz(ty: &IrTy, elem_sz: usize) -> Option<Self> {
        match (ty, elem_sz) {
            (IrTy::U32 | IrTy::I32, 4) => Some(Self::I32),
            (IrTy::U64 | IrTy::I64, 8) => Some(Self::I64),
            (IrTy::U8 | IrTy::Bool, 1) => Some(Self::U8),
            _ => None,
        }
    }

    fn shift(self) -> u8 {
        match self {
            Self::I32 => 2,
            Self::I64 => 3,
            Self::U8 => 0,
        }
    }

    fn load_opcode(self) -> u8 {
        match self {
            Self::I32 => 0x28, // i32.load
            Self::I64 => 0x29, // i64.load
            Self::U8 => 0x2D,  // i32.load8_u
        }
    }

    fn result_val_type(self) -> ValType {
        match self {
            Self::I64 => ValType::I64,
            Self::I32 | Self::U8 => ValType::I32,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct IntArithKey {
    op_tag: u8,
    ty_tag: u8,
}

impl IntArithKey {
    fn from_op_ty(op: BinOp, w: &IrTy) -> Option<Self> {
        let op_tag = match op {
            BinOp::Add => 0,
            BinOp::Sub => 1,
            _ => return None,
        };
        let ty_tag = match w {
            IrTy::U8 => 0,
            IrTy::U16 => 1,
            IrTy::U32 => 2,
            IrTy::I8 => 3,
            IrTy::I16 => 4,
            IrTy::I32 => 5,
            _ => return None,
        };
        Some(Self { op_tag, ty_tag })
    }

    fn to_op_ty(self) -> (BinOp, IrTy) {
        let op = if self.op_tag == 0 {
            BinOp::Add
        } else {
            BinOp::Sub
        };
        let ty = match self.ty_tag {
            0 => IrTy::U8,
            1 => IrTy::U16,
            2 => IrTy::U32,
            3 => IrTy::I8,
            4 => IrTy::I16,
            _ => IrTy::I32,
        };
        (op, ty)
    }
}

#[derive(Default)]
struct SpecStats {
    idx_addr: BTreeMap<(u8, u32), usize>,
    idx_load: BTreeMap<(IdxLoadKind, u32), usize>,
    idx_load_off: BTreeMap<(IdxLoadKind, u32, u32), usize>,
    int_arith: BTreeMap<(IntArithKey, i32), usize>,
}

#[derive(Default)]
struct HotHelpers {
    idx_addr: BTreeSet<(u8, u32)>,
    idx_load: BTreeSet<(IdxLoadKind, u32)>,
    idx_load_off: BTreeSet<(IdxLoadKind, u32, u32)>,
    int_arith: BTreeSet<(IntArithKey, i32)>,
}

impl HotHelpers {
    fn from_stats(stats: &SpecStats, min_uses: usize) -> Self {
        let idx_load_off: BTreeSet<(IdxLoadKind, u32, u32)> = stats
            .idx_load_off
            .iter()
            .filter(|&(_, &c)| c >= min_uses)
            .map(|(&k, _)| k)
            .collect();
        let mut residual_load: BTreeMap<(IdxLoadKind, u32), usize> = stats.idx_load.clone();
        for &(kind, len, off) in &idx_load_off {
            if let Some(used) = stats.idx_load_off.get(&(kind, len, off))
                && let Some(rem) = residual_load.get_mut(&(kind, len))
            {
                *rem = rem.saturating_sub(*used);
            }
        }
        Self {
            idx_addr: stats
                .idx_addr
                .iter()
                .filter(|&(_, &c)| c >= min_uses)
                .map(|(&k, _)| k)
                .collect(),
            idx_load: residual_load
                .iter()
                .filter(|&(_, &c)| c >= min_uses)
                .map(|(&k, _)| k)
                .collect(),
            idx_load_off,
            int_arith: stats
                .int_arith
                .iter()
                .filter(|&(_, &c)| c >= min_uses)
                .map(|(&k, _)| k)
                .collect(),
        }
    }

    fn is_empty(&self) -> bool {
        self.idx_addr.is_empty()
            && self.idx_load.is_empty()
            && self.idx_load_off.is_empty()
            && self.int_arith.is_empty()
    }
}

#[derive(Clone, PartialEq, Eq)]
enum WasmHelper {
    /// Checked integer `+`, `-`, `*` at width `IrTy`; `i32_abi` uses `i32` params/result.
    IntArith(BinOp, IrTy, bool),
    /// Checked `i32` `+`/`-` with specialized constant RHS: `(a: i32) -> i32`.
    IntArithI32Const(IntArithKey, i32),
    /// Checked array address: `(base: i32, idx: i32, len: i32) -> i32`.
    /// Traps if `(u32)idx >= (u32)len`, returns `base + (idx << shift)` for `shift in 0..=3`.
    IdxAddrI32(u8),
    /// Checked array address with specialized constant length: `(base: i32, idx: i32) -> i32`.
    IdxAddrI32ConstLen(u8, u32),
    /// Checked array scalar load with specialized constant length: `(base: i32, idx: i32, off: i32) -> val`.
    IdxLoadI32ConstLen(IdxLoadKind, u32),
    /// Checked array scalar load with specialized constant length and field offset: `(base: i32, idx: i32) -> val`.
    IdxLoadI32ConstLenOff(IdxLoadKind, u32, u32),
    /// Checked array address: `(base: i32, idx: i64, len: i64) -> i32`.
    /// Traps if `(u64)idx >= (u64)len`, returns `base + ((i32)idx << shift)` for `shift in 0..=3`.
    IdxAddrI64(u8),
    /// Checked array address with runtime stride: `(base: i32, idx: i32, len: i32, stride: i32) -> i32`.
    IdxAddrI32Stride,
    /// Checked array address with runtime stride: `(base: i32, idx: i64, len: i64, stride: i32) -> i32`.
    IdxAddrI64Stride,
    /// Zero `len` bytes starting at `dst`: `(dst: i32, len: i32) -> ()`.
    MemZero,
    /// Copy `len` bytes from `src` to `dst`: `(dst: i32, src: i32, len: i32) -> ()`.
    MemCpy,
    /// Fill `bytes` (multiple of 4) starting at `dst` with `val: i32`: `(dst: i32, val: i32, bytes: i32) -> ()`.
    MemFillI32,
    /// Checked 64-bit shift `(a: i64, b: i64) -> i64`; traps when `(u64)b >= bits`.
    Shift(BinOp, bool, u8),
}

struct ModuleCtx<'a> {
    structs: BTreeMap<&'a str, &'a StructIr>,
    enums: BTreeMap<&'a str, &'a EnumIr>,
    tagged_enums: BTreeMap<&'a str, &'a EnumIr>,
    unit_variant_tags: BTreeMap<&'a str, u32>,
    tagged_variants: BTreeMap<&'a str, (&'a EnumIr, u32)>,
    consts: BTreeMap<&'a str, &'a crate::ir::ConstIr>,
    externs: BTreeMap<&'a str, &'a ExternIr>,
    functions: BTreeMap<&'a str, &'a FnIr>,
    type_layouts: BTreeMap<String, (usize, usize)>,
    fn_indices: BTreeMap<String, u32>,
    fn_sret: BTreeSet<String>,
    str_offsets: BTreeMap<String, (u32, u32)>,
    rodata_offsets: BTreeMap<Vec<u8>, u32>,
    data_bytes: Vec<u8>,
    contract_mode: ContractMode,
    /// Function index of the first synthesized helper.
    helper_base: u32,
    /// Synthesized on-demand helpers in function index order.
    helpers: Vec<WasmHelper>,
    /// Pass-1 specialization counts collected across defined functions.
    collect_stats: bool,
    spec_stats: SpecStats,
    /// Data-driven helper specializations enabled during pass 2.
    hot_helpers: HotHelpers,
}

impl<'a> ModuleCtx<'a> {
    /// Function index of `helper`; registers it on first use.
    fn register_helper(&mut self, helper: WasmHelper) -> u32 {
        let pos = self
            .helpers
            .iter()
            .position(|h| h == &helper)
            .unwrap_or_else(|| {
                self.helpers.push(helper);
                self.helpers.len() - 1
            });
        self.helper_base
            .saturating_add(u32::try_from(pos).unwrap_or(0))
    }

    /// Registers a wrapper helper and ensures its delegate helper is registered first.
    fn register_wrapper_helper(&mut self, delegate: WasmHelper, wrapper: WasmHelper) -> u32 {
        let _ = self.register_helper(delegate);
        self.register_helper(wrapper)
    }

    /// Function index of the checked-arithmetic helper for `(op, w, i32_abi)`; registers it on first use.
    fn int_arith_helper(&mut self, op: BinOp, w: &IrTy, i32_abi: bool) -> u32 {
        self.register_helper(WasmHelper::IntArith(op, w.clone(), i32_abi))
    }

    fn is_composite(&self, ty: &IrTy) -> bool {
        match ty {
            IrTy::Str | IrTy::Bytes | IrTy::Option(_) | IrTy::Result(_, _) | IrTy::Array(_, _) => {
                true
            }
            IrTy::Named(n) => {
                self.structs.contains_key(n.as_str()) || self.tagged_enums.contains_key(n.as_str())
            }
            _ => false,
        }
    }

    fn val_type(&self, ty: &IrTy) -> Option<ValType> {
        match ty {
            IrTy::Unit => None,
            IrTy::Bool
            | IrTy::U8
            | IrTy::U16
            | IrTy::U32
            | IrTy::I8
            | IrTy::I16
            | IrTy::I32
            | IrTy::Ref { .. } => Some(ValType::I32),
            IrTy::U64 | IrTy::I64 | IrTy::Handle(_) | IrTy::SecretHandle | IrTy::LockGuard => {
                Some(ValType::I64)
            }
            IrTy::F32 => Some(ValType::F32),
            IrTy::F64 => Some(ValType::F64),
            IrTy::Named(n) => {
                if self.is_composite(ty) || self.enums.contains_key(n.as_str()) {
                    Some(ValType::I32)
                } else {
                    Some(ValType::I64)
                }
            }
            _ => Some(ValType::I32),
        }
    }

    fn layout_of(&self, ty: &IrTy) -> (usize, usize) {
        ty.layout_of(&self.type_layouts)
    }

    fn param_val_types(
        &self,
        params: &[(String, IrTy)],
        ret_ty: &IrTy,
    ) -> (Vec<ValType>, Vec<ValType>) {
        let mut ptypes = Vec::new();
        let mut rtypes = Vec::new();
        if self.is_composite(ret_ty) {
            ptypes.push(ValType::I32); // hidden sret pointer
        } else if let Some(vt) = self.val_type(ret_ty) {
            rtypes.push(vt);
        }
        for (_, ty) in params {
            if let Some(vt) = self.val_type(ty) {
                ptypes.push(vt);
            }
        }
        (ptypes, rtypes)
    }

    fn intern_str(&mut self, s: &str) -> (u32, u32) {
        if let Some(&pair) = self.str_offsets.get(s) {
            return pair;
        }
        let off =
            DATA_SEGMENT_BASE.saturating_add(u32::try_from(self.data_bytes.len()).unwrap_or(0));
        let len = u32::try_from(s.len()).unwrap_or(0);
        self.data_bytes.extend_from_slice(s.as_bytes());
        self.data_bytes.push(0);
        self.str_offsets.insert(s.to_owned(), (off, len));
        (off, len)
    }

    fn intern_rodata(&mut self, bytes: &[u8]) -> Option<u32> {
        if let Some(&off) = self.rodata_offsets.get(bytes) {
            return Some(off);
        }
        let cur = usize::try_from(DATA_SEGMENT_BASE)
            .ok()?
            .checked_add(self.data_bytes.len())?;
        let aligned = align_up(cur, 8);
        let pad = aligned.saturating_sub(cur);
        if aligned.checked_add(bytes.len())? > i32::MAX as usize {
            return None;
        }
        let off = u32::try_from(aligned).ok()?;
        if pad > 0 {
            self.data_bytes
                .resize(self.data_bytes.len().saturating_add(pad), 0);
        }
        self.data_bytes.extend_from_slice(bytes);
        self.rodata_offsets.insert(bytes.to_vec(), off);
        Some(off)
    }
}

/// Emits `Backend Tier 2` (`wasm32` / `WASI 0.3`) binary `.wasm`, `.wit`, and `.map.yaml`.
pub fn emit_wasm(module: &ModuleIr, crate_name: &str) -> Result<WasmArtifacts, Vec<Diagnostic>> {
    emit_wasm_with_options(module, crate_name, WasmOptions::default())
}

/// Emits a zero-import `srx_eval_v1` linear-memory MVP verifier with synthesized `cabi_realloc`.
pub fn emit_wasm_eval_v1(
    module: &ModuleIr,
    crate_name: &str,
    mut options: WasmOptions,
) -> Result<WasmArtifacts, Vec<Diagnostic>> {
    options.emit_eval_v1 = true;
    emit_wasm_with_options(module, crate_name, options)
}

/// Emits `Backend Tier 2` artifacts with explicit contract lowering options.
pub fn emit_wasm_with_options(
    module: &ModuleIr,
    crate_name: &str,
    options: WasmOptions,
) -> Result<WasmArtifacts, Vec<Diagnostic>> {
    emit_wasm_with_export_prefix(module, crate_name, options, None)
}

/// Frozen `sharbh:core@2.0.0` WIT contract version for `Backend Tier 2` (`OQ-H4-2`).
pub const SHARBH_CORE_WIT_CONTRACT: &str = "sharbh:core@2.0.0";

/// One entry in the deterministic Shulni Effect-to-WIT capability table (`RFC-H4`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EffectWitBinding {
    pub effect: Effect,
    pub wit_interface: Option<&'static str>,
    pub capability_note: &'static str,
}

/// Maps declared single-shot Shulni effects to capability-scoped `WASI 0.3` WIT interfaces.
///
/// Pure `! {}` returns an empty vector (zero host imports). `Alloc` uses the bounded
/// linear-memory arena (`None`, zero `WasmGC`).
pub fn effect_to_wit_bindings(effects: crate::ir::EffectSet) -> Vec<EffectWitBinding> {
    let mut out = Vec::new();
    for eff in effects.to_vec() {
        let binding = match eff {
            Effect::Alloc => EffectWitBinding {
                effect: eff,
                wit_interface: None,
                capability_note: "bounded linear-memory arena (zero WasmGC)",
            },
            Effect::Io => EffectWitBinding {
                effect: eff,
                wit_interface: Some("wasi:io/streams@0.3.0"),
                capability_note: "scoped stream handle; zero ambient FS or network",
            },
            Effect::Timer => EffectWitBinding {
                effect: eff,
                wit_interface: Some("wasi:clocks/monotonic-clock@0.3.0"),
                capability_note: "scoped monotonic clock handle",
            },
            Effect::Task => EffectWitBinding {
                effect: eff,
                wit_interface: Some("wasi:cli/environment@0.3.0"),
                capability_note: "single-shot cooperative yield frame (G11/G12)",
            },
            Effect::BlockFfi => EffectWitBinding {
                effect: eff,
                wit_interface: Some("srx:block-ffi/host@0.3.0"),
                capability_note: "signed host capability grant required",
            },
            Effect::PqcKem => EffectWitBinding {
                effect: eff,
                wit_interface: Some("srx:pqc-kem/ops@0.3.0"),
                capability_note: "routed PQC KEM capability handle (SN-INV-01)",
            },
            Effect::PqcSign => EffectWitBinding {
                effect: eff,
                wit_interface: Some("srx:pqc-sign/ops@0.3.0"),
                capability_note: "routed PQC Sign capability handle (SN-INV-01)",
            },
            Effect::Entropy => EffectWitBinding {
                effect: eff,
                wit_interface: Some("wasi:random/random@0.3.0"),
                capability_note: "scoped host entropy handle",
            },
        };
        out.push(binding);
    }
    out
}

fn ty_contains_secret(
    ty: &IrTy,
    module: &ModuleIr,
    visited: &mut std::collections::BTreeSet<String>,
) -> bool {
    match ty {
        IrTy::SecretHandle => true,
        IrTy::Ref { inner, .. } | IrTy::Option(inner) | IrTy::Array(inner, _) => {
            ty_contains_secret(inner, module, visited)
        }
        IrTy::Result(ok, err) => {
            ty_contains_secret(ok, module, visited) || ty_contains_secret(err, module, visited)
        }
        IrTy::Named(name) => {
            if !visited.insert(name.clone()) {
                return false;
            }
            if let Some(s) = module.structs.iter().find(|s| s.name == *name)
                && s.fields
                    .iter()
                    .any(|f| ty_contains_secret(&f.ty, module, visited))
            {
                return true;
            }
            if let Some(e) = module.enums.iter().find(|e| e.name == *name)
                && e.variants.iter().any(|v| {
                    v.payload
                        .as_ref()
                        .is_some_and(|p| ty_contains_secret(p, module, visited))
                })
            {
                return true;
            }
            false
        }
        IrTy::Unit
        | IrTy::Bool
        | IrTy::U8
        | IrTy::U16
        | IrTy::U32
        | IrTy::U64
        | IrTy::I8
        | IrTy::I16
        | IrTy::I32
        | IrTy::I64
        | IrTy::F32
        | IrTy::F64
        | IrTy::Str
        | IrTy::Bytes
        | IrTy::Handle(_)
        | IrTy::LockGuard => false,
    }
}

/// Emits `Backend Tier 2` artifacts with explicit options and an optional export-name prefix to strip.
pub fn emit_wasm_with_export_prefix(
    module: &ModuleIr,
    crate_name: &str,
    options: WasmOptions,
    strip_export_prefix: Option<&str>,
) -> Result<WasmArtifacts, Vec<Diagnostic>> {
    let mut errs = Vec::new();
    for f in &module.functions {
        if !f.is_pub {
            continue;
        }
        let mut visited_ret = std::collections::BTreeSet::new();
        let ret_secret = f.ret_is_secret || ty_contains_secret(&f.ret_ty, module, &mut visited_ret);
        let routed_crypto = f.declared_effects.contains(Effect::PqcKem)
            || f.declared_effects.contains(Effect::PqcSign);
        let param_secret = f.params.iter().any(|(_, t, _)| {
            let mut visited = std::collections::BTreeSet::new();
            ty_contains_secret(t, module, &mut visited)
        });
        if ret_secret || (param_secret && !routed_crypto) {
            errs.push(Diagnostic {
                code: crate::catalog::DIAG_SN_SECRET_WIT_EXPORT.to_owned(),
                file: module.module_path.clone(),
                span: f.span,
                fn_name: f.name.clone(),
                message: "Secret<T> cannot cross an untrusted WIT export boundary (SN-INV-01)."
                    .to_owned(),
                fix_kind: FixKind::PqcUnsafe,
                delta: String::new(),
            });
        }
    }
    for ex in &module.externs {
        if let Some(tok) = scan_name_for_crypto_token(&ex.name) {
            errs.push(Diagnostic {
                code: crate::catalog::DIAG_WASM_NO_CRYPTO.to_owned(),
                file: module.module_path.clone(),
                span: Span::single(1, 1),
                fn_name: ex.name.clone(),
                message: format!(
                    "Extern symbol '{}' matches forbidden Backend Tier 2 crypto token '{tok}' (G9, G17.3).",
                    ex.name
                ),
                fix_kind: FixKind::PqcUnsafe,
                delta: String::new(),
            });
        }
    }
    for f in &module.functions {
        if f.attrs.is_crypto_leaf {
            errs.push(Diagnostic {
                code: crate::catalog::DIAG_WASM_NO_CRYPTO.to_owned(),
                file: module.module_path.clone(),
                span: f.span,
                fn_name: f.name.clone(),
                message: format!(
                    "Function '{}' is marked @crypto_leaf and cannot be lowered into Backend Tier 2 wasm32 (G17.3).",
                    f.name
                ),
                fix_kind: FixKind::PqcUnsafe,
                delta: String::new(),
            });
        }
        if let Some(tok) = scan_fn_for_crypto_token(f) {
            errs.push(Diagnostic {
                code: crate::catalog::DIAG_WASM_NO_CRYPTO.to_owned(),
                file: module.module_path.clone(),
                span: f.span,
                fn_name: f.name.clone(),
                message: format!(
                    "Function '{}' references forbidden Backend Tier 2 crypto token '{tok}' (G17.3).",
                    f.name
                ),
                fix_kind: FixKind::PqcUnsafe,
                delta: String::new(),
            });
        }
    }
    if !errs.is_empty() {
        return Err(errs);
    }

    let mut type_layouts: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    let mut structs = BTreeMap::new();
    for s in &module.structs {
        structs.insert(s.name.as_str(), s);
        type_layouts.insert(s.name.clone(), (s.size, s.align));
    }
    let mut enums = BTreeMap::new();
    let mut tagged_enums = BTreeMap::new();
    let mut unit_variant_tags = BTreeMap::new();
    let mut tagged_variants = BTreeMap::new();
    for en in &module.enums {
        enums.insert(en.name.as_str(), en);
        type_layouts.insert(en.name.clone(), (en.size, en.align));
        if en.has_payloads {
            tagged_enums.insert(en.name.as_str(), en);
            for (i, v) in en.variants.iter().enumerate() {
                let tag = u32::try_from(i).unwrap_or(0);
                tagged_variants.entry(v.name.as_str()).or_insert((en, tag));
            }
        } else {
            for (i, v) in en.variants.iter().enumerate() {
                let tag = u32::try_from(i).unwrap_or(0);
                unit_variant_tags.entry(v.name.as_str()).or_insert(tag);
            }
        }
    }
    let mut consts = BTreeMap::new();
    for c in &module.consts {
        consts.insert(c.name.as_str(), c);
    }
    let mut externs = BTreeMap::new();
    for ex in &module.externs {
        externs.insert(ex.name.as_str(), ex);
    }
    let mut functions = BTreeMap::new();
    for f in &module.functions {
        functions.insert(f.name.as_str(), f);
    }

    let needs_ct_eq = module
        .functions
        .iter()
        .any(|f| f.body_callees.iter().any(|c| c == "ct_eq"));

    let mut ctx = ModuleCtx {
        structs,
        enums,
        tagged_enums,
        unit_variant_tags,
        tagged_variants,
        consts,
        externs,
        functions,
        type_layouts,
        fn_indices: BTreeMap::new(),
        fn_sret: BTreeSet::new(),
        str_offsets: BTreeMap::new(),
        rodata_offsets: BTreeMap::new(),
        data_bytes: Vec::new(),
        contract_mode: options.contract_mode,
        helper_base: 0,
        helpers: Vec::new(),
        collect_stats: true,
        spec_stats: SpecStats::default(),
        hot_helpers: HotHelpers::default(),
    };

    // Assign function index space: imports first, then defined functions.
    let mut next_idx = 0u32;
    let mut imports: Vec<(String, String, FuncSig)> = Vec::new();
    for ex in &module.externs {
        let ns = wit_namespace_for_effects(ex.effects);
        let (params, results) = ctx.param_val_types(&ex.params, &ex.ret_ty);
        if ctx.is_composite(&ex.ret_ty) {
            ctx.fn_sret.insert(ex.name.clone());
        }
        imports.push((ns.to_owned(), ex.name.clone(), FuncSig { params, results }));
        ctx.fn_indices.insert(ex.name.clone(), next_idx);
        next_idx += 1;
    }
    if needs_ct_eq {
        imports.push((
            "srx:env/host@0.3.0".to_owned(),
            "srx_sn_ct_eq".to_owned(),
            FuncSig {
                params: vec![ValType::I64, ValType::I64],
                results: vec![ValType::I32],
            },
        ));
        ctx.fn_indices.insert("srx_sn_ct_eq".to_owned(), next_idx);
        next_idx += 1;
    }

    let mut def_sigs: Vec<FuncSig> = Vec::with_capacity(module.functions.len());
    for f in &module.functions {
        let p_pairs: Vec<(String, IrTy)> = f
            .params
            .iter()
            .map(|(n, t, _)| (n.clone(), t.clone()))
            .collect();
        let (params, results) = ctx.param_val_types(&p_pairs, &f.ret_ty);
        if ctx.is_composite(&f.ret_ty) {
            ctx.fn_sret.insert(f.name.clone());
        }
        def_sigs.push(FuncSig { params, results });
        ctx.fn_indices.insert(f.name.clone(), next_idx);
        next_idx += 1;
    }

    // Build deduplicated type section.
    let mut sig_to_type_idx: BTreeMap<FuncSigKey, u32> = BTreeMap::new();
    let mut type_entries: Vec<FuncSig> = Vec::new();
    let mut intern_sig = |sig: &FuncSig| -> u32 {
        let key = FuncSigKey::from(sig);
        if let Some(&idx) = sig_to_type_idx.get(&key) {
            return idx;
        }
        let idx = u32::try_from(type_entries.len()).unwrap_or(0);
        type_entries.push(sig.clone());
        sig_to_type_idx.insert(key, idx);
        idx
    };

    let import_type_indices: Vec<u32> = imports.iter().map(|(_, _, s)| intern_sig(s)).collect();
    let mut def_type_indices: Vec<u32> = def_sigs.iter().map(&mut intern_sig).collect();

    if options.emit_eval_v1 {
        fn effective_export_name<'a>(raw: &'a str, strip_prefix: Option<&str>) -> &'a str {
            strip_prefix
                .and_then(|p| raw.strip_prefix(p))
                .unwrap_or(raw)
        }
        if !imports.is_empty() {
            return Err(vec![Diagnostic {
                code: crate::catalog::DIAG_WASM_EVAL_V1.to_owned(),
                file: module.module_path.clone(),
                span: Span::single(1, 1),
                fn_name: String::new(),
                message: "srx_eval_v1 modules must declare zero host or WASI imports.".to_owned(),
                fix_kind: FixKind::Mechanical,
                delta: String::new(),
            }]);
        }
        if module.functions.iter().any(|f| {
            f.name == "cabi_realloc"
                || effective_export_name(&f.name, strip_export_prefix) == "cabi_realloc"
        }) {
            return Err(vec![Diagnostic {
                code: crate::catalog::DIAG_WASM_EVAL_V1.to_owned(),
                file: module.module_path.clone(),
                span: Span::single(1, 1),
                fn_name: "cabi_realloc".to_owned(),
                message: "srx_eval_v1 reserves 'cabi_realloc' for the synthesized bump allocator."
                    .to_owned(),
                fix_kind: FixKind::Mechanical,
                delta: String::new(),
            }]);
        }
        let eval_pos = module.functions.iter().position(|f| {
            f.is_pub && effective_export_name(&f.name, strip_export_prefix) == "eval_check"
        });
        let Some(pos) = eval_pos else {
            return Err(vec![Diagnostic {
                code: crate::catalog::DIAG_WASM_EVAL_V1.to_owned(),
                file: module.module_path.clone(),
                span: Span::single(1, 1),
                fn_name: "eval_check".to_owned(),
                message:
                    "srx_eval_v1 requires exported pub fn eval_check(ptr: i32, len: i32) -> i32."
                        .to_owned(),
                fix_kind: FixKind::Mechanical,
                delta: String::new(),
            }]);
        };
        let sig = &def_sigs[pos];
        if sig.params != [ValType::I32, ValType::I32] || sig.results != [ValType::I32] {
            return Err(vec![Diagnostic {
                code: crate::catalog::DIAG_WASM_EVAL_V1.to_owned(),
                file: module.module_path.clone(),
                span: module.functions[pos].span,
                fn_name: "eval_check".to_owned(),
                message: "srx_eval_v1 'eval_check' must lower to signature (i32, i32) -> i32."
                    .to_owned(),
                fix_kind: FixKind::Mechanical,
                delta: String::new(),
            }]);
        }
    }

    let studio_kernel_pos = if options.emit_studio_v1 {
        Some(crate::wasm_studio::validate_studio_v1_header(
            &module.module_path,
            &module.functions,
            imports.is_empty(),
            options.emit_eval_v1,
            strip_export_prefix,
        )?)
    } else {
        None
    };

    // Synthesized helpers follow every defined function and shim in the index space.
    let extra_synth = usize::from(options.emit_eval_v1)
        + if options.emit_studio_v1 {
            crate::wasm_studio::STUDIO_SHIM_FN_COUNT
        } else {
            0
        };
    ctx.helper_base =
        u32::try_from(imports.len() + module.functions.len() + extra_synth).unwrap_or(0);

    // Lower every defined function body; re-emit once if data-driven specializations apply.
    let mut code_bodies: Vec<Vec<u8>> = Vec::with_capacity(module.functions.len() + extra_synth);
    let mut map_entries: Vec<(String, u32, usize, usize, String)> =
        Vec::with_capacity(module.functions.len() + extra_synth);
    for pass in 0..2 {
        for (idx, f) in module.functions.iter().enumerate() {
            let fn_idx = imports.len() + idx;
            let body_bytes = lower_function(f, &mut ctx, &module.module_path, &mut errs);
            code_bodies.push(body_bytes);
            map_entries.push((
                f.name.clone(),
                u32::try_from(fn_idx).unwrap_or(0),
                f.span.line,
                f.span.col,
                f.body_hash.clone(),
            ));
        }
        if pass == 0 {
            let hot = HotHelpers::from_stats(&ctx.spec_stats, SPEC_HELPER_MIN_USES);
            if hot.is_empty() || !errs.is_empty() {
                break;
            }
            code_bodies.clear();
            map_entries.clear();
            errs.clear();
            ctx.helpers.clear();
            ctx.str_offsets.clear();
            ctx.rodata_offsets.clear();
            ctx.data_bytes.clear();
            ctx.collect_stats = false;
            ctx.hot_helpers = hot;
        }
    }

    let max_mem_pages_for_eval = options.host_preset.max_mem_pages();
    let realloc_fn_idx = if options.emit_eval_v1 {
        let realloc_sig = FuncSig {
            params: vec![ValType::I32, ValType::I32, ValType::I32, ValType::I32],
            results: vec![ValType::I32],
        };
        let t_idx = intern_sig(&realloc_sig);
        def_type_indices.push(t_idx);
        let idx = u32::try_from(imports.len() + module.functions.len()).unwrap_or(0);
        let max_bytes = max_mem_pages_for_eval.saturating_mul(65_536);
        let max_realloc = options.host_preset.max_realloc_bytes();
        code_bodies.push(synthesize_cabi_realloc_body(max_realloc, max_bytes));
        map_entries.push((
            "cabi_realloc".to_owned(),
            idx,
            1,
            1,
            "srx_eval_v1_cabi_realloc".to_owned(),
        ));
        Some(idx)
    } else {
        None
    };

    let studio_layout = if let Some(kpos) = studio_kernel_pos {
        let kfn = &module.functions[kpos];
        let kidx = u32::try_from(imports.len() + kpos).unwrap_or(0);
        Some(crate::wasm_studio::plan_studio_v1_layout(
            &module.module_path,
            kfn,
            kidx,
            &ctx.structs,
            DATA_SEGMENT_BASE,
            ctx.data_bytes.len(),
            max_mem_pages_for_eval,
        )?)
    } else {
        None
    };

    let studio_exports: Vec<(&'static str, u32)> = if let Some(ref layout) = studio_layout {
        let sig0 = FuncSig {
            params: Vec::new(),
            results: vec![ValType::I32],
        };
        let sig2 = FuncSig {
            params: vec![ValType::I32, ValType::I32],
            results: vec![ValType::I32],
        };
        let t0 = intern_sig(&sig0);
        let t2 = intern_sig(&sig2);
        let base_idx = u32::try_from(imports.len() + module.functions.len()).unwrap_or(0);
        let mut out_ex = Vec::with_capacity(crate::wasm_studio::STUDIO_SHIM_FN_COUNT);
        for (offset, (name, takes_two, body)) in
            crate::wasm_studio::synthesize_studio_v1_bodies(layout)
                .into_iter()
                .enumerate()
        {
            let idx = base_idx.saturating_add(u32::try_from(offset).unwrap_or(0));
            def_type_indices.push(if takes_two { t2 } else { t0 });
            code_bodies.push(body);
            map_entries.push((name.to_owned(), idx, 1, 1, format!("studio_v1_{name}")));
            out_ex.push((name, idx));
        }
        out_ex
    } else {
        Vec::new()
    };

    // Append the synthesized helpers that the lowered bodies call.
    let helper_list = std::mem::take(&mut ctx.helpers);
    for helper in &helper_list {
        let sig = wasm_helper_sig(helper);
        def_type_indices.push(intern_sig(&sig));
        match synthesize_wasm_helper_body(helper, ctx.helper_base, &helper_list) {
            Ok(body) => code_bodies.push(body),
            Err(msg) => errs.push(Diagnostic {
                code: crate::catalog::DIAG_WASM_UNKNOWN_CALLEE.to_owned(),
                file: module.module_path.clone(),
                span: Span::single(1, 1),
                fn_name: String::new(),
                message: msg,
                fix_kind: FixKind::Mechanical,
                delta: String::new(),
            }),
        }
    }

    if !errs.is_empty() {
        return Err(errs);
    }

    // Encode binary WebAssembly module (MVP wasm32).
    let mut wasm = Vec::with_capacity(1024);
    wasm.extend_from_slice(&[0x00, 0x61, 0x73, 0x6D]); // \0asm
    wasm.extend_from_slice(&[0x01, 0x00, 0x00, 0x00]); // version 1

    // Section 1: Type
    {
        let mut sec = Vec::new();
        write_uleb128(&mut sec, u64::try_from(type_entries.len()).unwrap_or(0));
        for sig in &type_entries {
            sec.push(0x60);
            write_uleb128(&mut sec, u64::try_from(sig.params.len()).unwrap_or(0));
            for p in &sig.params {
                sec.push(p.byte());
            }
            write_uleb128(&mut sec, u64::try_from(sig.results.len()).unwrap_or(0));
            for r in &sig.results {
                sec.push(r.byte());
            }
        }
        write_section(&mut wasm, 1, &sec);
    }

    // Section 2: Import
    if !imports.is_empty() {
        let mut sec = Vec::new();
        write_uleb128(&mut sec, u64::try_from(imports.len()).unwrap_or(0));
        for ((ns, name, _), t_idx) in imports.iter().zip(import_type_indices.iter()) {
            write_str(&mut sec, ns);
            write_str(&mut sec, name);
            sec.push(0x00); // func import
            write_uleb128(&mut sec, u64::from(*t_idx));
        }
        write_section(&mut wasm, 2, &sec);
    }

    // Section 3: Function
    if !def_type_indices.is_empty() {
        let mut sec = Vec::new();
        write_uleb128(&mut sec, u64::try_from(def_type_indices.len()).unwrap_or(0));
        for t_idx in &def_type_indices {
            write_uleb128(&mut sec, u64::from(*t_idx));
        }
        write_section(&mut wasm, 3, &sec);
    }

    // Section 5: Memory (1 linear memory, min >= 16 pages = 1 MiB, max per host preset)
    {
        let needed_bytes = studio_layout.map_or_else(
            || {
                usize::try_from(DATA_SEGMENT_BASE)
                    .unwrap_or(0)
                    .saturating_add(ctx.data_bytes.len())
            },
            |l| l.end_bytes,
        );
        let needed_pages = u32::try_from(needed_bytes.div_ceil(65_536)).unwrap_or(u32::MAX);
        let max_pages = options.host_preset.max_mem_pages();
        if needed_pages > max_pages {
            return Err(vec![Diagnostic {
                code: crate::catalog::DIAG_WASM_RODATA_TOO_LARGE.to_owned(),
                file: module.module_path.clone(),
                span: Span::single(1, 1),
                fn_name: String::new(),
                message: format!(
                    "Static WASM rodata needs {needed_pages} pages, exceeding host preset max of {max_pages} pages."
                ),
                fix_kind: FixKind::Mechanical,
                delta: String::new(),
            }]);
        }
        let min_pages = MIN_MEM_PAGES.max(needed_pages);
        let mut sec = Vec::new();
        write_uleb128(&mut sec, 1);
        sec.push(0x01); // has max
        write_uleb128(&mut sec, u64::from(min_pages));
        write_uleb128(&mut sec, u64::from(max_pages));
        write_section(&mut wasm, 5, &sec);
    }

    // Section 6: Global (__stack_pointer; plus __heap_cursor and __realloc_total for srx_eval_v1)
    {
        let mut sec = Vec::new();
        if options.emit_eval_v1 {
            let max_bytes = usize::try_from(options.host_preset.max_mem_pages())
                .unwrap_or(usize::MAX)
                .saturating_mul(65_536);
            let raw_heap = usize::try_from(DATA_SEGMENT_BASE)
                .unwrap_or(0)
                .saturating_add(ctx.data_bytes.len());
            let aligned_heap = raw_heap.checked_next_multiple_of(16).unwrap_or(usize::MAX);
            if aligned_heap > max_bytes || aligned_heap > i32::MAX as usize {
                return Err(vec![Diagnostic {
                    code: crate::catalog::DIAG_WASM_RODATA_TOO_LARGE.to_owned(),
                    file: module.module_path.clone(),
                    span: Span::single(1, 1),
                    fn_name: String::new(),
                    message: format!(
                        "srx_eval_v1 initial heap cursor {aligned_heap} exceeds host preset max {max_bytes} bytes."
                    ),
                    fix_kind: FixKind::Mechanical,
                    delta: String::new(),
                }]);
            }
            write_uleb128(&mut sec, 3);
            for init in [INITIAL_STACK_POINTER, aligned_heap as i32, 0i32] {
                sec.push(ValType::I32.byte());
                sec.push(0x01); // mutable
                sec.push(0x41); // i32.const
                write_sleb128_i32(&mut sec, init);
                sec.push(0x0B); // end
            }
        } else if options.emit_studio_v1 {
            write_uleb128(&mut sec, 3);
            for init in [INITIAL_STACK_POINTER, 0i32, 0i32] {
                sec.push(ValType::I32.byte());
                sec.push(0x01); // mutable
                sec.push(0x41); // i32.const
                write_sleb128_i32(&mut sec, init);
                sec.push(0x0B); // end
            }
        } else {
            write_uleb128(&mut sec, 1);
            sec.push(ValType::I32.byte());
            sec.push(0x01); // mutable
            sec.push(0x41); // i32.const
            write_sleb128_i32(&mut sec, INITIAL_STACK_POINTER);
            sec.push(0x0B); // end
        }
        write_section(&mut wasm, 6, &sec);
    }

    // Section 7: Export ("memory" + pub functions + optional "cabi_realloc", or exact 9 for studio_v1)
    let mut export_name_map: BTreeMap<&str, &str> = BTreeMap::new();
    if options.emit_studio_v1 {
        let mut sec = Vec::new();
        write_uleb128(
            &mut sec,
            u64::try_from(1 + studio_exports.len()).unwrap_or(0),
        );
        write_str(&mut sec, "memory");
        sec.push(0x02); // memory export
        write_uleb128(&mut sec, 0);
        for (export_name, fn_idx) in studio_exports {
            write_str(&mut sec, export_name);
            sec.push(0x00); // func export
            write_uleb128(&mut sec, u64::from(fn_idx));
        }
        write_section(&mut wasm, 7, &sec);
    } else {
        let pub_fns: Vec<(&FnIr, u32)> = module
            .functions
            .iter()
            .enumerate()
            .filter(|(_, f)| f.is_pub)
            .map(|(i, f)| (f, u32::try_from(imports.len() + i).unwrap_or(0)))
            .collect();
        let mut seen_exports: BTreeSet<&str> = BTreeSet::new();
        if realloc_fn_idx.is_some() {
            seen_exports.insert("cabi_realloc");
        }
        let mut collision_errs: Vec<Diagnostic> = Vec::new();
        let mut resolved_exports: Vec<(&str, u32)> = Vec::with_capacity(pub_fns.len());
        for (f, fn_idx) in pub_fns {
            let export_name = strip_export_prefix
                .and_then(|p| f.name.strip_prefix(p))
                .unwrap_or(f.name.as_str());
            if export_name.is_empty() || export_name == "memory" {
                collision_errs.push(Diagnostic {
                    code: crate::dce::DIAG_DCE_EXPORT_COLLISION.to_owned(),
                    file: module.module_path.clone(),
                    span: f.span,
                    fn_name: f.name.clone(),
                    message: format!(
                        "WASM export name for '{}' resolves to invalid/reserved name '{export_name}'.",
                        f.name
                    ),
                    fix_kind: FixKind::ContractChange,
                    delta: String::new(),
                });
                continue;
            }
            if !seen_exports.insert(export_name) {
                collision_errs.push(Diagnostic {
                    code: crate::dce::DIAG_DCE_EXPORT_COLLISION.to_owned(),
                    file: module.module_path.clone(),
                    span: f.span,
                    fn_name: f.name.clone(),
                    message: format!(
                        "Duplicate WASM export name '{export_name}' after stripping prefix for '{}'.",
                        f.name
                    ),
                    fix_kind: FixKind::ContractChange,
                    delta: String::new(),
                });
                continue;
            }
            export_name_map.insert(f.name.as_str(), export_name);
            resolved_exports.push((export_name, fn_idx));
        }
        if !collision_errs.is_empty() {
            return Err(collision_errs);
        }
        let extra = usize::from(realloc_fn_idx.is_some());
        let mut sec = Vec::new();
        write_uleb128(
            &mut sec,
            u64::try_from(1 + resolved_exports.len() + extra).unwrap_or(0),
        );
        write_str(&mut sec, "memory");
        sec.push(0x02); // memory export
        write_uleb128(&mut sec, 0);
        for (export_name, fn_idx) in resolved_exports {
            write_str(&mut sec, export_name);
            sec.push(0x00); // func export
            write_uleb128(&mut sec, u64::from(fn_idx));
        }
        if let Some(r_idx) = realloc_fn_idx {
            write_str(&mut sec, "cabi_realloc");
            sec.push(0x00); // func export
            write_uleb128(&mut sec, u64::from(r_idx));
        }
        write_section(&mut wasm, 7, &sec);
    }

    // Section 10: Code
    let mut code_spans: Vec<(u32, u32)> = Vec::with_capacity(code_bodies.len());
    if !code_bodies.is_empty() {
        let mut sec = Vec::new();
        write_uleb128(&mut sec, u64::try_from(code_bodies.len()).unwrap_or(0));
        for body in &code_bodies {
            write_uleb128(&mut sec, u64::try_from(body.len()).unwrap_or(0));
            let body_offset = u32::try_from(sec.len()).unwrap_or(0);
            let body_len = u32::try_from(body.len()).unwrap_or(0);
            sec.extend_from_slice(body);
            code_spans.push((body_offset, body_len));
        }
        write_section(&mut wasm, 10, &sec);
    }

    // Section 11: Data (interned string and constant array rodata starting above shadow stack)
    if !ctx.data_bytes.is_empty() {
        let mut sec = Vec::new();
        write_uleb128(&mut sec, 1);
        sec.push(0x00); // active segment, memory 0
        sec.push(0x41); // i32.const DATA_SEGMENT_BASE
        write_sleb128_i32(
            &mut sec,
            i32::try_from(DATA_SEGMENT_BASE).unwrap_or(INITIAL_STACK_POINTER),
        );
        sec.push(0x0B); // end
        write_uleb128(&mut sec, u64::try_from(ctx.data_bytes.len()).unwrap_or(0));
        sec.extend_from_slice(&ctx.data_bytes);
        write_section(&mut wasm, 11, &sec);
    }

    // Custom debug sections (WebAssembly name + DWARF v5) when requested.
    if options.emit_debug {
        let mut name_entries: Vec<(u32, &str)> =
            Vec::with_capacity(imports.len() + map_entries.len());
        for (idx, (_, name, _)) in imports.iter().enumerate() {
            name_entries.push((u32::try_from(idx).unwrap_or(0), name.as_str()));
        }
        let mut dwarf_fns = Vec::with_capacity(map_entries.len());
        for (pos, (name, fn_idx, line, col, body_hash)) in map_entries.iter().enumerate() {
            name_entries.push((*fn_idx, name.as_str()));
            let (code_offset, code_len) = code_spans.get(pos).copied().unwrap_or((0, 1));
            dwarf_fns.push(crate::dwarf::DwarfFnEntry {
                name: name.clone(),
                line: u32::try_from(*line).unwrap_or(1),
                col: u32::try_from(*col).unwrap_or(1),
                code_offset,
                code_len,
                frame_bytes: 0,
                body_hash: body_hash.clone(),
            });
        }
        let write_custom = |out: &mut Vec<u8>, sec_name: &str, payload: &[u8]| {
            let mut sec = Vec::with_capacity(sec_name.len() + 8 + payload.len());
            write_str(&mut sec, sec_name);
            sec.extend_from_slice(payload);
            write_section(out, 0, &sec);
        };
        let name_sec = crate::dwarf::emit_wasm_name_section(&name_entries);
        write_custom(&mut wasm, "name", &name_sec);
        let dwarf = crate::dwarf::emit_dwarf_v5(&crate::dwarf::DwarfUnit {
            producer: format!("srx-sn {}", env!("CARGO_PKG_VERSION")),
            file_path: module.module_path.clone(),
            comp_dir: ".".to_owned(),
            address_size: 4,
            functions: dwarf_fns,
        });
        write_custom(&mut wasm, ".debug_str", &dwarf.debug_str);
        write_custom(&mut wasm, ".debug_abbrev", &dwarf.debug_abbrev);
        write_custom(&mut wasm, ".debug_info", &dwarf.debug_info);
        write_custom(&mut wasm, ".debug_line", &dwarf.debug_line);
    }

    let wit_source = render_wit(module, crate_name, needs_ct_eq, strip_export_prefix);
    let mut map = String::new();
    let _ = writeln!(map, "schema_version: 1");
    let _ = writeln!(map, "target: \"wasm32-wasi-0.3\"");
    let _ = writeln!(
        map,
        "host_preset: \"{}\"",
        options.host_preset.canonical_name()
    );
    let _ = writeln!(
        map,
        "max_mem_pages: {}",
        options.host_preset.max_mem_pages()
    );
    let _ = writeln!(
        map,
        "file: \"{}\"",
        crate::inspect::json_escape(&module.module_path)
    );
    let _ = writeln!(
        map,
        "source_hash: \"{}\"",
        crate::inspect::json_escape(&module.source_hash)
    );
    let _ = writeln!(map, "entries:");
    for (pos, (name, fn_idx, line, col, body_hash)) in map_entries.into_iter().enumerate() {
        let (code_offset, code_len) = code_spans.get(pos).copied().unwrap_or((0, 0));
        let esc_name = crate::inspect::json_escape(&name);
        let export_name = export_name_map
            .get(name.as_str())
            .copied()
            .unwrap_or(name.as_str());
        let esc_export = crate::inspect::json_escape(export_name);
        let esc_body_hash = crate::inspect::json_escape(&body_hash);
        let _ = writeln!(map, "  - fn_path: \"{esc_name}\"");
        let _ = writeln!(map, "    wasm_export: \"{esc_export}\"");
        let _ = writeln!(map, "    wasm_func_index: {fn_idx}");
        let _ = writeln!(map, "    wasm_code_offset: {code_offset}");
        let _ = writeln!(map, "    wasm_code_len: {code_len}");
        let _ = writeln!(map, "    line: {line}");
        let _ = writeln!(map, "    col: {col}");
        let _ = writeln!(map, "    body_hash: \"{esc_body_hash}\"");
    }

    if let Err(err) = validate_wasm_allowlist(&wasm) {
        return Err(vec![Diagnostic {
            code: "SN_ASSURE_WASM".to_owned(),
            file: module.module_path.clone(),
            span: Span::single(1, 1),
            fn_name: String::new(),
            message: format!("Emitted Wasm violated allowlist policy: {err:?}."),
            fix_kind: FixKind::Mechanical,
            delta: String::new(),
        }]);
    }

    Ok(WasmArtifacts {
        wasm_bytes: wasm,
        wit_source,
        source_map_yaml: map,
    })
}

/// Maximum custom sections allowed in emitted `Backend Tier 2` Wasm (`SN-ASSURE-05`).
pub const MAX_WASM_CUSTOM_SECTIONS: usize = 16;
/// Maximum combined custom-section payload bytes (`64 KiB`, `SN-ASSURE-05`).
pub const MAX_WASM_CUSTOM_PAYLOAD_BYTES: usize = 64 * 1024;
/// Maximum exports allowed in emitted `Backend Tier 2` Wasm (`SN-ASSURE-05`).
/// `G10` differential modules export `500` functions plus `memory`.
pub const MAX_WASM_EXPORTS: usize = 4_096;

/// Summary of a validated Wasm binary module.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WasmAllowlistSummary {
    pub section_count: usize,
    pub custom_section_count: usize,
    pub custom_payload_bytes: usize,
    pub export_count: usize,
}

/// Fail-closed validation errors for [`validate_wasm_allowlist`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WasmAllowlistError {
    BadMagicOrVersion,
    Truncated,
    InvalidLeb128,
    ForbiddenSectionId(u8),
    NonCanonicalSectionOrder,
    TooManyCustomSections,
    CustomPayloadTooLarge,
    TooManyExports,
    ForbiddenExportKind(u8),
    InvalidMemoryExport,
}

fn read_uleb128_u32(bytes: &[u8], pos: &mut usize) -> Result<u32, WasmAllowlistError> {
    let mut val = 0u32;
    let mut shift = 0u32;
    for _ in 0..5 {
        let Some(&b) = bytes.get(*pos) else {
            return Err(WasmAllowlistError::Truncated);
        };
        *pos += 1;
        if shift == 28 && (b & 0xF0) != 0 {
            return Err(WasmAllowlistError::InvalidLeb128);
        }
        val |= u32::from(b & 0x7F) << shift;
        if (b & 0x80) == 0 {
            return Ok(val);
        }
        shift += 7;
    }
    Err(WasmAllowlistError::InvalidLeb128)
}

/// Validates MVP Wasm section ordering, custom caps, and export allowlist (`SN-ASSURE-05`).
pub fn validate_wasm_allowlist(bytes: &[u8]) -> Result<WasmAllowlistSummary, WasmAllowlistError> {
    if bytes.len() < 8 || &bytes[0..8] != b"\0asm\x01\x00\x00\x00" {
        return Err(WasmAllowlistError::BadMagicOrVersion);
    }
    let mut pos = 8usize;
    let mut last_std_id = 0u8;
    let mut section_count = 0usize;
    let mut custom_section_count = 0usize;
    let mut custom_payload_bytes = 0usize;
    let mut export_count = 0usize;

    while pos < bytes.len() {
        let id = bytes[pos];
        pos += 1;
        let len = read_uleb128_u32(bytes, &mut pos)? as usize;
        let Some(end) = pos.checked_add(len) else {
            return Err(WasmAllowlistError::Truncated);
        };
        if end > bytes.len() {
            return Err(WasmAllowlistError::Truncated);
        }
        let payload = &bytes[pos..end];
        if id == 0 {
            custom_section_count += 1;
            if custom_section_count > MAX_WASM_CUSTOM_SECTIONS {
                return Err(WasmAllowlistError::TooManyCustomSections);
            }
            custom_payload_bytes = custom_payload_bytes.saturating_add(len);
            if custom_payload_bytes > MAX_WASM_CUSTOM_PAYLOAD_BYTES {
                return Err(WasmAllowlistError::CustomPayloadTooLarge);
            }
        } else {
            if !matches!(id, 1 | 2 | 3 | 5 | 6 | 7 | 10 | 11) {
                return Err(WasmAllowlistError::ForbiddenSectionId(id));
            }
            if id <= last_std_id {
                return Err(WasmAllowlistError::NonCanonicalSectionOrder);
            }
            last_std_id = id;
            if id == 7 {
                let mut epos = 0usize;
                let count = read_uleb128_u32(payload, &mut epos)? as usize;
                if count > MAX_WASM_EXPORTS {
                    return Err(WasmAllowlistError::TooManyExports);
                }
                for _ in 0..count {
                    let nlen = read_uleb128_u32(payload, &mut epos)? as usize;
                    let Some(nend) = epos.checked_add(nlen) else {
                        return Err(WasmAllowlistError::Truncated);
                    };
                    if nend >= payload.len() {
                        return Err(WasmAllowlistError::Truncated);
                    }
                    let name = &payload[epos..nend];
                    let kind = payload[nend];
                    epos = nend + 1;
                    let idx = read_uleb128_u32(payload, &mut epos)?;
                    match kind {
                        0x00 => {}
                        0x02 if name == b"memory" && idx == 0 => {}
                        0x02 => return Err(WasmAllowlistError::InvalidMemoryExport),
                        other => return Err(WasmAllowlistError::ForbiddenExportKind(other)),
                    }
                }
                export_count = export_count.saturating_add(count);
            }
        }
        pos = end;
        section_count += 1;
    }

    Ok(WasmAllowlistSummary {
        section_count,
        custom_section_count,
        custom_payload_bytes,
        export_count,
    })
}

/// Synthesizes a pure MVP `wasm32` `cabi_realloc(old_ptr, old_size, align, new_size) -> ptr`.
///
/// Uses only MVP opcodes supported by both `wasmtime` and `srx-wasm`'s pure-Rust interpreter.
/// Expects globals: `1` = `__heap_cursor` (`mut i32`), `2` = `__realloc_total` (`mut i32`).
/// Wasm opcode for `<<` or `>>` on `i64` operands. A signed left operand is
/// sign-extended, so `i64.shr_s` copies its sign bit.
fn shift_opcode(op: BinOp, lhs: &IrTy) -> u8 {
    match op {
        BinOp::Shl => 0x86,                 // i64.shl
        _ if is_signed_int_ty(lhs) => 0x87, // i64.shr_s
        _ => 0x88,                          // i64.shr_u
    }
}

/// Wasm opcode for integer `+`, `-`, or `*` on `i64` operands.
fn int_arith_opcode(op: BinOp) -> u8 {
    match op {
        BinOp::Add => 0x7C,
        BinOp::Sub => 0x7D,
        _ => 0x7E,
    }
}

fn wasm_helper_sig(helper: &WasmHelper) -> FuncSig {
    match helper {
        WasmHelper::IntArith(_, _, i32_abi) => {
            let vt = if *i32_abi { ValType::I32 } else { ValType::I64 };
            FuncSig {
                params: vec![vt, vt],
                results: vec![vt],
            }
        }
        WasmHelper::IntArithI32Const(_, _) => FuncSig {
            params: vec![ValType::I32],
            results: vec![ValType::I32],
        },
        WasmHelper::IdxAddrI32(_) => FuncSig {
            params: vec![ValType::I32, ValType::I32, ValType::I32],
            results: vec![ValType::I32],
        },
        WasmHelper::IdxAddrI32ConstLen(_, _) => FuncSig {
            params: vec![ValType::I32, ValType::I32],
            results: vec![ValType::I32],
        },
        WasmHelper::IdxLoadI32ConstLen(kind, _) => FuncSig {
            params: vec![ValType::I32, ValType::I32, ValType::I32],
            results: vec![kind.result_val_type()],
        },
        WasmHelper::IdxLoadI32ConstLenOff(kind, _, _) => FuncSig {
            params: vec![ValType::I32, ValType::I32],
            results: vec![kind.result_val_type()],
        },
        WasmHelper::IdxAddrI64(_) => FuncSig {
            params: vec![ValType::I32, ValType::I64, ValType::I64],
            results: vec![ValType::I32],
        },
        WasmHelper::IdxAddrI32Stride => FuncSig {
            params: vec![ValType::I32, ValType::I32, ValType::I32, ValType::I32],
            results: vec![ValType::I32],
        },
        WasmHelper::IdxAddrI64Stride => FuncSig {
            params: vec![ValType::I32, ValType::I64, ValType::I64, ValType::I32],
            results: vec![ValType::I32],
        },
        WasmHelper::MemZero => FuncSig {
            params: vec![ValType::I32, ValType::I32],
            results: Vec::new(),
        },
        WasmHelper::MemCpy | WasmHelper::MemFillI32 => FuncSig {
            params: vec![ValType::I32, ValType::I32, ValType::I32],
            results: Vec::new(),
        },
        WasmHelper::Shift(_, _, _) => FuncSig {
            params: vec![ValType::I64, ValType::I64],
            results: vec![ValType::I64],
        },
    }
}

fn find_helper_idx(
    helper_base: u32,
    helpers: &[WasmHelper],
    target: &WasmHelper,
) -> Result<u32, String> {
    let pos = helpers
        .iter()
        .position(|h| h == target)
        .ok_or_else(|| "missing delegate wasm helper for specialized wrapper".to_owned())?;
    Ok(helper_base.saturating_add(u32::try_from(pos).unwrap_or(0)))
}

fn synthesize_wasm_helper_body(
    helper: &WasmHelper,
    helper_base: u32,
    helpers: &[WasmHelper],
) -> Result<Vec<u8>, String> {
    let body = match helper {
        WasmHelper::IntArith(op, w, i32_abi) => synthesize_int_arith_body(*op, w, *i32_abi),
        WasmHelper::IntArithI32Const(key, rhs) => {
            let (op, w) = key.to_op_ty();
            let delegate =
                find_helper_idx(helper_base, helpers, &WasmHelper::IntArith(op, w, true))?;
            let mut b = Vec::with_capacity(12);
            b.push(0x00); // 0 extra locals
            b.extend_from_slice(&[0x20, 0, 0x41]);
            write_sleb128_i32(&mut b, *rhs);
            b.push(0x10);
            write_uleb128(&mut b, u64::from(delegate));
            b.push(0x0B);
            b
        }
        WasmHelper::IdxAddrI32(shift) => synthesize_idx_addr_body(false, Some(*shift)),
        WasmHelper::IdxAddrI32ConstLen(shift, len) => {
            let delegate = find_helper_idx(helper_base, helpers, &WasmHelper::IdxAddrI32(*shift))?;
            let mut b = Vec::with_capacity(16);
            b.push(0x00); // 0 extra locals
            b.extend_from_slice(&[0x20, 0, 0x20, 1, 0x41]);
            write_sleb128_i32(&mut b, *len as i32);
            b.push(0x10);
            write_uleb128(&mut b, u64::from(delegate));
            b.push(0x0B);
            b
        }
        WasmHelper::IdxLoadI32ConstLen(kind, len) => {
            let delegate =
                find_helper_idx(helper_base, helpers, &WasmHelper::IdxAddrI32(kind.shift()))?;
            let mut b = Vec::with_capacity(24);
            b.push(0x00); // 0 extra locals
            b.extend_from_slice(&[0x20, 0, 0x20, 1, 0x41]);
            write_sleb128_i32(&mut b, *len as i32);
            b.push(0x10);
            write_uleb128(&mut b, u64::from(delegate));
            b.extend_from_slice(&[0x20, 2, 0x6A, kind.load_opcode(), 0x00, 0x00, 0x0B]);
            b
        }
        WasmHelper::IdxLoadI32ConstLenOff(kind, len, off) => {
            let delegate =
                find_helper_idx(helper_base, helpers, &WasmHelper::IdxAddrI32(kind.shift()))?;
            let mut b = Vec::with_capacity(24);
            b.push(0x00); // 0 extra locals
            b.extend_from_slice(&[0x20, 0, 0x20, 1, 0x41]);
            write_sleb128_i32(&mut b, *len as i32);
            b.push(0x10);
            write_uleb128(&mut b, u64::from(delegate));
            b.push(kind.load_opcode());
            write_uleb128(&mut b, 0);
            write_uleb128(&mut b, u64::from(*off));
            b.push(0x0B);
            b
        }
        WasmHelper::IdxAddrI64(shift) => synthesize_idx_addr_body(true, Some(*shift)),
        WasmHelper::IdxAddrI32Stride => synthesize_idx_addr_body(false, None),
        WasmHelper::IdxAddrI64Stride => synthesize_idx_addr_body(true, None),
        WasmHelper::MemZero => synthesize_memzero_body(),
        WasmHelper::MemCpy => synthesize_memcpy_body(),
        WasmHelper::MemFillI32 => synthesize_memfill_i32_body(),
        WasmHelper::Shift(op, signed, bits) => synthesize_shift_body(*op, *signed, *bits),
    };
    Ok(body)
}

fn synthesize_memzero_body() -> Vec<u8> {
    let mut b = Vec::with_capacity(48);
    // 1 local declaration group: 2 x i32 (2=off, 3=words_end).
    write_uleb128(&mut b, 1);
    write_uleb128(&mut b, 2);
    b.push(ValType::I32.byte());
    // words_end = len & -8; if words_end != 0 { loop i64.store 0 }
    b.extend_from_slice(&[0x20, 1, 0x41, 0x78, 0x71, 0x22, 3, 0x04, 0x40, 0x03, 0x40]);
    b.extend_from_slice(&[0x20, 0, 0x20, 2, 0x6A, 0x42, 0x00, 0x37, 0x00, 0x00]);
    b.extend_from_slice(&[0x20, 2, 0x41, 0x08, 0x6A, 0x22, 2, 0x20, 3, 0x49]);
    b.extend_from_slice(&[0x0D, 0x00, 0x0B, 0x0B]);
    // if off < len { loop i32.store8 0 }
    b.extend_from_slice(&[0x20, 2, 0x20, 1, 0x49, 0x04, 0x40, 0x03, 0x40]);
    b.extend_from_slice(&[0x20, 0, 0x20, 2, 0x6A, 0x41, 0x00, 0x3A, 0x00, 0x00]);
    b.extend_from_slice(&[0x20, 2, 0x41, 0x01, 0x6A, 0x22, 2, 0x20, 1, 0x49]);
    b.extend_from_slice(&[0x0D, 0x00, 0x0B, 0x0B, 0x0B]);
    b
}

fn synthesize_memcpy_body() -> Vec<u8> {
    let mut b = Vec::with_capacity(56);
    // 1 local declaration group: 2 x i32 (3=off, 4=words_end).
    write_uleb128(&mut b, 1);
    write_uleb128(&mut b, 2);
    b.push(ValType::I32.byte());
    // words_end = len & -8; if words_end != 0 { loop i64 copy }
    b.extend_from_slice(&[0x20, 2, 0x41, 0x78, 0x71, 0x22, 4, 0x04, 0x40, 0x03, 0x40]);
    b.extend_from_slice(&[0x20, 0, 0x20, 3, 0x6A, 0x20, 1, 0x20, 3, 0x6A]);
    b.extend_from_slice(&[0x29, 0x00, 0x00, 0x37, 0x00, 0x00]);
    b.extend_from_slice(&[0x20, 3, 0x41, 0x08, 0x6A, 0x22, 3, 0x20, 4, 0x49]);
    b.extend_from_slice(&[0x0D, 0x00, 0x0B, 0x0B]);
    // if off < len { loop byte copy }
    b.extend_from_slice(&[0x20, 3, 0x20, 2, 0x49, 0x04, 0x40, 0x03, 0x40]);
    b.extend_from_slice(&[0x20, 0, 0x20, 3, 0x6A, 0x20, 1, 0x20, 3, 0x6A]);
    b.extend_from_slice(&[0x2D, 0x00, 0x00, 0x3A, 0x00, 0x00]);
    b.extend_from_slice(&[0x20, 3, 0x41, 0x01, 0x6A, 0x22, 3, 0x20, 2, 0x49]);
    b.extend_from_slice(&[0x0D, 0x00, 0x0B, 0x0B, 0x0B]);
    b
}

fn synthesize_memfill_i32_body() -> Vec<u8> {
    let mut b = Vec::with_capacity(32);
    // 1 local declaration group: 1 x i32 (3=off).
    write_uleb128(&mut b, 1);
    write_uleb128(&mut b, 1);
    b.push(ValType::I32.byte());
    // if bytes != 0 { loop i32.store val }
    b.extend_from_slice(&[0x20, 2, 0x04, 0x40, 0x03, 0x40]);
    b.extend_from_slice(&[0x20, 0, 0x20, 3, 0x6A, 0x20, 1, 0x36, 0x00, 0x00]);
    b.extend_from_slice(&[0x20, 3, 0x41, 0x04, 0x6A, 0x22, 3, 0x20, 2, 0x49]);
    b.extend_from_slice(&[0x0D, 0x00, 0x0B, 0x0B, 0x0B]);
    b
}

fn synthesize_shift_body(op: BinOp, signed: bool, bits: u8) -> Vec<u8> {
    let mut b = Vec::with_capacity(20);
    write_uleb128(&mut b, 0); // 0 local declaration groups
    // if (u64)b >= bits { unreachable }
    b.extend_from_slice(&[0x20, 1, 0x42]);
    write_sleb128_i64(&mut b, i64::from(bits));
    b.extend_from_slice(&[0x5A, 0x04, 0x40, 0x00, 0x0B]);
    b.extend_from_slice(&[0x20, 0, 0x20, 1]);
    b.push(match (op, signed) {
        (BinOp::Shl, _) => 0x86,
        (_, true) => 0x87,
        _ => 0x88,
    });
    b.push(0x0B); // end
    b
}

/// Body of a checked array-address helper `(base, idx, len[, stride]) -> base + offset`.
/// Traps with `unreachable` when `(unsigned)idx >= (unsigned)len`.
fn synthesize_idx_addr_body(is_i64: bool, shift: Option<u8>) -> Vec<u8> {
    let mut b = Vec::with_capacity(24);
    write_uleb128(&mut b, 0); // 0 local declaration groups
    // if (unsigned)idx >= (unsigned)len { unreachable }
    b.extend_from_slice(&[0x20, 1, 0x20, 2]); // local.get idx; local.get len
    b.push(if is_i64 { 0x5A } else { 0x4F }); // i64.ge_u / i32.ge_u
    b.extend_from_slice(&[0x04, 0x40, 0x00, 0x0B]); // if void; unreachable; end
    b.extend_from_slice(&[0x20, 0, 0x20, 1]); // local.get base; local.get idx
    if is_i64 {
        b.push(0xA7); // i32.wrap_i64
    }
    match shift {
        Some(0) => {}
        Some(s) => {
            b.push(0x41); // i32.const
            write_sleb128_i32(&mut b, i32::from(s));
            b.push(0x74); // i32.shl
        }
        None => {
            b.extend_from_slice(&[0x20, 3, 0x6C]); // local.get stride; i32.mul
        }
    }
    b.extend_from_slice(&[0x6A, 0x0B]); // i32.add; end
    b
}

/// Body of the checked-arithmetic helper `(a, b) -> r` for `(op, w)` (`BinOpTrap`). The values
/// are `i64`, or `i32` when `i32_abi` (only for `w` of at most 32 bits).
/// The helper executes `unreachable` when the exact result is outside `w`.
fn synthesize_int_arith_body(op: BinOp, w: &IrTy, i32_abi: bool) -> Vec<u8> {
    const GET_A: [u8; 2] = [0x20, 0];
    const GET_B: [u8; 2] = [0x20, 1];
    const GET_R: [u8; 2] = [0x20, 2];
    const TRAP_IF: [u8; 4] = [0x04, 0x40, 0x00, 0x0B];
    let signed = is_signed_int_ty(w);
    let bits = shift_bit_width(w);
    let (lo, hi) = crate::backend_common::int_ty_bounds(w).unwrap_or((0, u64::MAX.into()));
    let mut b = Vec::with_capacity(48);
    // 1 local declaration group: 1 x i64 local (index 2 = r).
    write_uleb128(&mut b, 1);
    write_uleb128(&mut b, 1);
    b.push(ValType::I64.byte());
    let ext: &[u8] = match (i32_abi, signed) {
        (false, _) => &[],
        (true, true) => &[0xAC],  // i64.extend_i32_s
        (true, false) => &[0xAD], // i64.extend_i32_u
    };
    b.extend_from_slice(&GET_A);
    b.extend_from_slice(ext);
    b.extend_from_slice(&GET_B);
    b.extend_from_slice(ext);
    b.push(int_arith_opcode(op));
    b.extend_from_slice(&[0x21, 2]); // local.set r
    let push_i64 = |out: &mut Vec<u8>, v: i64| {
        out.push(0x42);
        write_sleb128_i64(out, v);
    };
    if bits < 64 {
        // The exact result fits in 64 bits; compare it against the bounds of `w`.
        b.extend_from_slice(&GET_R);
        if signed {
            push_i64(&mut b, i64::try_from(lo).unwrap_or(i64::MIN));
            b.push(0x53); // i64.lt_s
            b.extend_from_slice(&GET_R);
            push_i64(&mut b, i64::try_from(hi).unwrap_or(i64::MAX));
            b.push(0x55); // i64.gt_s
            b.push(0x72); // i32.or
        } else {
            push_i64(&mut b, i64::try_from(hi).unwrap_or(i64::MAX));
            b.push(0x56); // i64.gt_u
        }
        b.extend_from_slice(&TRAP_IF);
    } else {
        match (op, signed) {
            (BinOp::Add, true) => {
                // ((a ^ r) & (b ^ r)) < 0
                b.extend_from_slice(&GET_A);
                b.extend_from_slice(&GET_R);
                b.push(0x85);
                b.extend_from_slice(&GET_B);
                b.extend_from_slice(&GET_R);
                b.push(0x85);
                b.push(0x83);
                push_i64(&mut b, 0);
                b.push(0x53);
                b.extend_from_slice(&TRAP_IF);
            }
            (BinOp::Sub, true) => {
                // ((a ^ b) & (a ^ r)) < 0
                b.extend_from_slice(&GET_A);
                b.extend_from_slice(&GET_B);
                b.push(0x85);
                b.extend_from_slice(&GET_A);
                b.extend_from_slice(&GET_R);
                b.push(0x85);
                b.push(0x83);
                push_i64(&mut b, 0);
                b.push(0x53);
                b.extend_from_slice(&TRAP_IF);
            }
            (BinOp::Add, false) => {
                b.extend_from_slice(&GET_R);
                b.extend_from_slice(&GET_A);
                b.push(0x54); // i64.lt_u
                b.extend_from_slice(&TRAP_IF);
            }
            (BinOp::Sub, false) => {
                b.extend_from_slice(&GET_A);
                b.extend_from_slice(&GET_B);
                b.push(0x54); // i64.lt_u
                b.extend_from_slice(&TRAP_IF);
            }
            _ => {
                // a != 0 && r / a != b. For signed `-1 * MIN` the division itself traps.
                b.extend_from_slice(&GET_A);
                b.push(0x50); // i64.eqz
                b.push(0x45); // i32.eqz
                b.extend_from_slice(&[0x04, 0x40]); // if
                b.extend_from_slice(&GET_R);
                b.extend_from_slice(&GET_A);
                b.push(if signed { 0x7F } else { 0x80 }); // i64.div_s / div_u
                b.extend_from_slice(&GET_B);
                b.push(0x52); // i64.ne
                b.extend_from_slice(&TRAP_IF);
                b.push(0x0B); // end
            }
        }
    }
    b.extend_from_slice(&GET_R);
    if i32_abi {
        b.push(0xA7); // i32.wrap_i64
    }
    b.push(0x0B); // end
    b
}

fn synthesize_cabi_realloc_body(max_realloc_bytes: u32, max_mem_bytes: u32) -> Vec<u8> {
    let mut b = Vec::with_capacity(192);
    // 1 local declaration group: 7 x i32 locals (indices 4..=10).
    // 4=aligned_ptr, 5=next_cursor, 6=mem_bytes, 7=delta_pages, 8=copy_len, 9=i, 10=new_total.
    write_uleb128(&mut b, 1);
    write_uleb128(&mut b, 7);
    b.push(ValType::I32.byte());

    let push_i32 = |out: &mut Vec<u8>, v: i32| {
        out.push(0x41);
        write_sleb128_i32(out, v);
    };
    let max_realloc_i32 = i32::try_from(max_realloc_bytes.min(i32::MAX as u32)).unwrap_or(i32::MAX);
    let max_mem_i32 = i32::try_from(max_mem_bytes.min(i32::MAX as u32)).unwrap_or(i32::MAX);

    // if align <= 0 { unreachable }
    b.extend_from_slice(&[0x20, 2]);
    push_i32(&mut b, 0);
    b.extend_from_slice(&[0x4C, 0x04, 0x40, 0x00, 0x0B]);
    // if (align & (align - 1)) != 0 { unreachable }
    b.extend_from_slice(&[0x20, 2, 0x20, 2]);
    push_i32(&mut b, 1);
    b.extend_from_slice(&[0x6B, 0x71, 0x04, 0x40, 0x00, 0x0B]);
    // if old_ptr < 0 { unreachable }
    b.extend_from_slice(&[0x20, 0]);
    push_i32(&mut b, 0);
    b.extend_from_slice(&[0x48, 0x04, 0x40, 0x00, 0x0B]);
    // if old_ptr == 0 && old_size != 0 { unreachable }
    b.extend_from_slice(&[0x20, 0, 0x45, 0x04, 0x40]);
    b.extend_from_slice(&[0x20, 1, 0x04, 0x40, 0x00, 0x0B, 0x0B]);
    // if old_size < 0 { unreachable }
    b.extend_from_slice(&[0x20, 1]);
    push_i32(&mut b, 0);
    b.extend_from_slice(&[0x48, 0x04, 0x40, 0x00, 0x0B]);
    // if new_size < 0 { unreachable }
    b.extend_from_slice(&[0x20, 3]);
    push_i32(&mut b, 0);
    b.extend_from_slice(&[0x48, 0x04, 0x40, 0x00, 0x0B]);

    // new_total = global.get 2 + new_size; trap on wrap or > max_realloc_bytes
    b.extend_from_slice(&[0x23, 2, 0x20, 3, 0x6A, 0x22, 10, 0x23, 2, 0x49]);
    b.extend_from_slice(&[0x04, 0x40, 0x00, 0x0B]);
    b.extend_from_slice(&[0x20, 10]);
    push_i32(&mut b, max_realloc_i32);
    b.extend_from_slice(&[0x4B, 0x04, 0x40, 0x00, 0x0B]);

    // aligned_ptr = (global.get 1 + (align - 1)) & !(align - 1); trap on wrap
    b.extend_from_slice(&[0x23, 1, 0x20, 2]);
    push_i32(&mut b, 1);
    b.extend_from_slice(&[0x6B, 0x6A, 0x22, 4, 0x23, 1, 0x49]);
    b.extend_from_slice(&[0x04, 0x40, 0x00, 0x0B]);
    b.extend_from_slice(&[0x20, 4, 0x20, 2]);
    push_i32(&mut b, 1);
    b.push(0x6B);
    push_i32(&mut b, -1);
    b.extend_from_slice(&[0x73, 0x71, 0x21, 4]);

    // next_cursor = aligned_ptr + new_size; trap on wrap or > max_mem_bytes
    b.extend_from_slice(&[0x20, 4, 0x20, 3, 0x6A, 0x22, 5, 0x20, 4, 0x49]);
    b.extend_from_slice(&[0x04, 0x40, 0x00, 0x0B]);
    b.extend_from_slice(&[0x20, 5]);
    push_i32(&mut b, max_mem_i32);
    b.extend_from_slice(&[0x4B, 0x04, 0x40, 0x00, 0x0B]);

    // mem_bytes = memory.size(0) << 16; grow if next_cursor > mem_bytes
    b.extend_from_slice(&[0x3F, 0x00]);
    push_i32(&mut b, 16);
    b.extend_from_slice(&[0x74, 0x21, 6]);
    b.extend_from_slice(&[0x20, 5, 0x20, 6, 0x4B, 0x04, 0x40]);
    // delta_pages = ((next_cursor - mem_bytes) + 65535) >> 16
    b.extend_from_slice(&[0x20, 5, 0x20, 6, 0x6B]);
    push_i32(&mut b, 65_535);
    b.push(0x6A);
    push_i32(&mut b, 16);
    b.extend_from_slice(&[0x76, 0x21, 7]);
    // if memory.grow(delta_pages) == -1 { unreachable }
    b.extend_from_slice(&[0x20, 7, 0x40, 0x00]);
    push_i32(&mut b, -1);
    b.extend_from_slice(&[0x46, 0x04, 0x40, 0x00, 0x0B]);
    b.push(0x0B); // end if grow

    // Commit both globals transactionally only after bounds checks and memory.grow succeed.
    b.extend_from_slice(&[0x20, 10, 0x24, 2]);
    b.extend_from_slice(&[0x20, 5, 0x24, 1]);

    // if old_ptr != 0 { copy_len = min(old_size, new_size); byte-wise copy }
    b.extend_from_slice(&[0x20, 0, 0x04, 0x40]);
    b.extend_from_slice(&[
        0x20, 1, 0x20, 3, 0x49, 0x04, 0x7F, 0x20, 1, 0x05, 0x20, 3, 0x0B,
    ]);
    b.extend_from_slice(&[0x21, 8]);
    push_i32(&mut b, 0);
    b.extend_from_slice(&[0x21, 9]);
    b.extend_from_slice(&[0x02, 0x40, 0x03, 0x40]); // block; loop
    b.extend_from_slice(&[0x20, 9, 0x20, 8, 0x4F, 0x0D, 1]); // if i >= copy_len { br 1 }
    b.extend_from_slice(&[0x20, 4, 0x20, 9, 0x6A]); // dst
    b.extend_from_slice(&[0x20, 0, 0x20, 9, 0x6A, 0x2D, 0x00, 0x00]); // load8_u(src)
    b.extend_from_slice(&[0x3A, 0x00, 0x00]); // store8(dst, byte)
    b.extend_from_slice(&[0x20, 9]);
    push_i32(&mut b, 1);
    b.extend_from_slice(&[0x6A, 0x21, 9]); // i += 1
    b.extend_from_slice(&[0x0C, 0, 0x0B, 0x0B]); // br 0; end loop; end block
    b.push(0x0B); // end if old_ptr

    // return aligned_ptr
    b.extend_from_slice(&[0x20, 4, 0x0B]);
    b
}

/// Writes `.wasm`, `.wit`, and `.map.yaml` artifacts under `out_dir`.
pub fn write_wasm_artifacts(
    artifacts: &WasmArtifacts,
    out_dir: &Path,
    crate_name: &str,
) -> Result<(), String> {
    validate_artifact_stem("wasm", crate_name)?;
    ensure_safe_dir_nofollow(out_dir)?;
    let wasm_path = out_dir.join(format!("{crate_name}.wasm"));
    let wit_path = out_dir.join(format!("{crate_name}.wit"));
    let map_path = out_dir.join(format!("{crate_name}.wasm.map.yaml"));
    write_regular_atomic(&wasm_path, &artifacts.wasm_bytes, "wasm")?;
    write_regular_atomic(&wit_path, artifacts.wit_source.as_bytes(), "wasm")?;
    write_regular_atomic(&map_path, artifacts.source_map_yaml.as_bytes(), "wasm")?;
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct FuncSigKey {
    params: Vec<ValType>,
    results: Vec<ValType>,
}

impl From<&FuncSig> for FuncSigKey {
    fn from(s: &FuncSig) -> Self {
        Self {
            params: s.params.clone(),
            results: s.results.clone(),
        }
    }
}

fn wit_namespace_for_effects(effects: crate::ir::EffectSet) -> &'static str {
    if effects.contains(Effect::PqcKem) {
        "srx:pqc-kem/ops@0.3.0"
    } else if effects.contains(Effect::PqcSign) {
        "srx:pqc-sign/ops@0.3.0"
    } else if effects.contains(Effect::Io) {
        "wasi:io/streams@0.3.0"
    } else if effects.contains(Effect::Timer) {
        "wasi:clocks/monotonic-clock@0.3.0"
    } else if effects.contains(Effect::Task) {
        "wasi:cli/environment@0.3.0"
    } else if effects.contains(Effect::Entropy) {
        "wasi:random/random@0.3.0"
    } else if effects.contains(Effect::BlockFfi) {
        "srx:block-ffi/host@0.3.0"
    } else {
        "srx:env/host@0.3.0"
    }
}

fn kebab_case(raw: &str) -> String {
    raw.replace('_', "-")
}

fn wit_ty(ty: &IrTy) -> String {
    match ty {
        IrTy::Unit => "unit".to_owned(),
        IrTy::Bool => "bool".to_owned(),
        IrTy::U8 => "u8".to_owned(),
        IrTy::U16 => "u16".to_owned(),
        IrTy::U32 => "u32".to_owned(),
        IrTy::U64 | IrTy::Handle(_) | IrTy::SecretHandle | IrTy::LockGuard => "u64".to_owned(),
        IrTy::I8 => "s8".to_owned(),
        IrTy::I16 => "s16".to_owned(),
        IrTy::I32 => "s32".to_owned(),
        IrTy::I64 => "s64".to_owned(),
        IrTy::F32 => "f32".to_owned(),
        IrTy::F64 => "f64".to_owned(),
        IrTy::Str => "string".to_owned(),
        IrTy::Bytes => "list<u8>".to_owned(),
        IrTy::Ref { inner, .. } => wit_ty(inner),
        IrTy::Option(inner) => format!("option<{}>", wit_ty(inner)),
        IrTy::Result(ok, err) => format!("result<{}, {}>", wit_ty(ok), wit_ty(err)),
        IrTy::Array(inner, len) => format!("list<{}> /* len={len} */", wit_ty(inner)),
        IrTy::Named(n) => kebab_case(n),
    }
}

fn render_wit(
    module: &ModuleIr,
    crate_name: &str,
    needs_ct_eq: bool,
    strip_export_prefix: Option<&str>,
) -> String {
    let pkg = kebab_case(crate_name);
    let mut out = String::new();
    let _ = writeln!(out, "// Generated by srx-sn Backend Tier 2 (WASI 0.3).");
    let _ = writeln!(out, "// sharbh-core: {SHARBH_CORE_WIT_CONTRACT}");
    let _ = writeln!(out, "package shulni:{pkg}@0.3.0;");
    let _ = writeln!(out);

    let mut grouped_imports: BTreeMap<&'static str, Vec<&ExternIr>> = BTreeMap::new();
    for ex in &module.externs {
        let mut emitted = false;
        for binding in effect_to_wit_bindings(ex.effects) {
            if let Some(ns) = binding.wit_interface {
                let entry = grouped_imports.entry(ns).or_default();
                if !entry.iter().any(|e| e.name == ex.name) {
                    entry.push(ex);
                }
                emitted = true;
            }
        }
        if !emitted {
            let entry = grouped_imports.entry("srx:env/host@0.3.0").or_default();
            if !entry.iter().any(|e| e.name == ex.name) {
                entry.push(ex);
            }
        }
    }

    let _ = writeln!(out, "world {pkg} {{");
    for (ns, exs) in grouped_imports {
        let _ = writeln!(
            out,
            "  import {ns}; // {}",
            exs.iter()
                .map(|e| e.name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        );
    }
    if needs_ct_eq {
        let _ = writeln!(out, "  import srx:env/host@0.3.0; // srx_sn_ct_eq");
    }
    for f in &module.functions {
        if !f.is_pub {
            continue;
        }
        let params = f
            .params
            .iter()
            .map(|(n, t, _)| format!("{}: {}", kebab_case(n), wit_ty(t)))
            .collect::<Vec<_>>()
            .join(", ");
        let ret = if matches!(f.ret_ty, IrTy::Unit) {
            String::new()
        } else {
            format!(" -> {}", wit_ty(&f.ret_ty))
        };
        let export_name = strip_export_prefix
            .and_then(|p| f.name.strip_prefix(p))
            .unwrap_or(f.name.as_str());
        let _ = writeln!(
            out,
            "  export {}: func({params}){ret};",
            kebab_case(export_name)
        );
    }
    let _ = writeln!(out, "}}");
    out
}

// ---------------------------------------------------------------------------
// LEB128 & binary section helpers
// ---------------------------------------------------------------------------

fn write_uleb128(out: &mut Vec<u8>, mut val: u64) {
    loop {
        let mut byte = (val & 0x7F) as u8;
        val >>= 7;
        if val != 0 {
            byte |= 0x80;
        }
        out.push(byte);
        if val == 0 {
            break;
        }
    }
}

fn write_sleb128_i32(out: &mut Vec<u8>, mut val: i32) {
    loop {
        let mut byte = (val & 0x7F) as u8;
        val >>= 7;
        let done = (val == 0 && (byte & 0x40) == 0) || (val == -1 && (byte & 0x40) != 0);
        if !done {
            byte |= 0x80;
        }
        out.push(byte);
        if done {
            break;
        }
    }
}

fn write_sleb128_i64(out: &mut Vec<u8>, mut val: i64) {
    loop {
        let mut byte = (val & 0x7F) as u8;
        val >>= 7;
        let done = (val == 0 && (byte & 0x40) == 0) || (val == -1 && (byte & 0x40) != 0);
        if !done {
            byte |= 0x80;
        }
        out.push(byte);
        if done {
            break;
        }
    }
}

fn write_str(out: &mut Vec<u8>, s: &str) {
    write_uleb128(out, u64::try_from(s.len()).unwrap_or(0));
    out.extend_from_slice(s.as_bytes());
}

fn write_section(wasm: &mut Vec<u8>, id: u8, payload: &[u8]) {
    wasm.push(id);
    write_uleb128(wasm, u64::try_from(payload.len()).unwrap_or(0));
    wasm.extend_from_slice(payload);
}

fn align_up(value: usize, align: usize) -> usize {
    if align <= 1 {
        return value;
    }
    let rem = value % align;
    if rem == 0 {
        value
    } else {
        value + (align - rem)
    }
}

// ---------------------------------------------------------------------------
// Function lowering into linear-memory MVP WebAssembly
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
struct LocalBinding {
    local_idx: u32,
    ty: IrTy,
}

#[derive(Clone, Copy, Debug)]
struct LoopFrame {
    break_depth: u32,
    continue_depth: u32,
}

struct FnEmitter<'a, 'b> {
    mod_ctx: &'a mut ModuleCtx<'b>,
    file_path: &'b str,
    fn_name: &'b str,
    /// Integer arithmetic sites that the IR range prover shows cannot overflow.
    proven: &'b BTreeSet<crate::ir::SpanKey>,
    arm_tys: &'b BTreeMap<crate::ir::SpanKey, IrTy>,
    /// The current compound assignment statement is a proven site.
    stmt_proven: bool,
    /// Position of an `i32.wrap_i64` that narrows an in-range `i64` arithmetic result.
    /// A widening that directly follows it removes it instead of emitting an extend.
    narrow_pos: Option<usize>,
    /// `(start, end, value)` of the last `i64.const`, for narrowing an operand to `i32`.
    const_pos: Option<(usize, usize, i64)>,
    /// `(start, end, value)` of the last `i32.const`, for constant-RHS `i32` helpers.
    i32_const_pos: Option<(usize, usize, i32)>,
    ret_ty: IrTy,
    sret_local: Option<u32>,
    sp_local: Option<u32>,
    orig_sp_local: Option<u32>,
    frame_size: u32,
    next_local: u32,
    extra_locals: Vec<ValType>,
    free_i32: Vec<u32>,
    free_i64: Vec<u32>,
    free_f32: Vec<u32>,
    free_f64: Vec<u32>,
    scopes: Vec<BTreeMap<String, LocalBinding>>,
    label_depth: u32,
    loop_stack: Vec<LoopFrame>,
    ensures: Vec<&'b ContractIr>,
    code: Vec<u8>,
    errors: Vec<Diagnostic>,
}

impl<'a, 'b> FnEmitter<'a, 'b> {
    /// Resolves a bare variant name against the expected enum type, if it has that variant.
    fn expected_variant(
        &self,
        name: &str,
        expected_ty: Option<&IrTy>,
    ) -> Option<(&'b EnumIr, u32)> {
        let Some(IrTy::Named(en_name)) = expected_ty else {
            return None;
        };
        let en = self.mod_ctx.enums.get(en_name.as_str()).copied()?;
        let idx = en.variants.iter().position(|v| v.name == name)?;
        Some((en, u32::try_from(idx).ok()?))
    }

    fn enum_ty_hint(&self, ty: IrTy) -> Option<IrTy> {
        match &ty {
            IrTy::Named(n) if self.mod_ctx.enums.contains_key(n.as_str()) => Some(ty),
            _ => None,
        }
    }

    fn alloc_local(&mut self, vt: ValType) -> u32 {
        let idx = self.next_local;
        self.next_local += 1;
        self.extra_locals.push(vt);
        idx
    }

    fn alloc_temp(&mut self, vt: ValType) -> u32 {
        let reused = match vt {
            ValType::I32 => self.free_i32.pop(),
            ValType::I64 => self.free_i64.pop(),
            ValType::F32 => self.free_f32.pop(),
            ValType::F64 => self.free_f64.pop(),
        };
        reused.unwrap_or_else(|| self.alloc_local(vt))
    }

    fn free_temp(&mut self, vt: ValType, idx: u32) {
        match vt {
            ValType::I32 => self.free_i32.push(idx),
            ValType::I64 => self.free_i64.push(idx),
            ValType::F32 => self.free_f32.push(idx),
            ValType::F64 => self.free_f64.push(idx),
        }
    }

    fn alloc_frame_slot(&mut self, size: usize, align: usize) -> u32 {
        let aligned = align_up(usize::try_from(self.frame_size).unwrap_or(0), align.max(1));
        self.frame_size =
            u32::try_from(aligned.saturating_add(size.max(1))).unwrap_or(self.frame_size);
        u32::try_from(aligned).unwrap_or(0)
    }

    fn ensure_sp_local(&mut self) -> u32 {
        if let Some(l) = self.sp_local {
            return l;
        }
        let l = self.alloc_local(ValType::I32);
        self.sp_local = Some(l);
        l
    }

    fn alloc_stack_addr(&mut self, ty: &IrTy) -> u32 {
        let (sz, al) = self.mod_ctx.layout_of(ty);
        let off = self.alloc_frame_slot(sz.max(1), al.max(1));
        let sp = self.ensure_sp_local();
        let addr_local = self.alloc_local(ValType::I32);
        self.emit_local_get(sp);
        if off > 0 {
            self.emit_i32_const(off as i32);
            self.code.push(0x6A); // i32.add
        }
        self.emit_local_set(addr_local);
        addr_local
    }

    fn lookup(&self, name: &str) -> Option<LocalBinding> {
        for sc in self.scopes.iter().rev() {
            if let Some(b) = sc.get(name) {
                return Some(b.clone());
            }
        }
        None
    }

    fn bind_local(&mut self, name: &str, local_idx: u32, ty: IrTy) {
        if let Some(sc) = self.scopes.last_mut() {
            sc.insert(name.to_owned(), LocalBinding { local_idx, ty });
        }
    }

    fn emit_i32_const(&mut self, v: i32) {
        let start = self.code.len();
        self.code.push(0x41);
        write_sleb128_i32(&mut self.code, v);
        self.i32_const_pos = Some((start, self.code.len(), v));
    }

    fn emit_i64_const(&mut self, v: i64) {
        let start = self.code.len();
        self.code.push(0x42);
        write_sleb128_i64(&mut self.code, v);
        self.const_pos = Some((start, self.code.len(), v));
    }

    fn emit_f32_const(&mut self, v: f32) {
        self.code.push(0x43);
        self.code.extend_from_slice(&v.to_le_bytes());
    }

    fn emit_f64_const(&mut self, v: f64) {
        self.code.push(0x44);
        self.code.extend_from_slice(&v.to_le_bytes());
    }

    fn emit_local_get(&mut self, idx: u32) {
        self.code.push(0x20);
        write_uleb128(&mut self.code, u64::from(idx));
    }

    fn emit_local_set(&mut self, idx: u32) {
        self.code.push(0x21);
        write_uleb128(&mut self.code, u64::from(idx));
    }

    fn emit_local_tee(&mut self, idx: u32) {
        self.code.push(0x22);
        write_uleb128(&mut self.code, u64::from(idx));
    }

    fn emit_global_set(&mut self, idx: u32) {
        self.code.push(0x24);
        write_uleb128(&mut self.code, u64::from(idx));
    }

    fn emit_call(&mut self, fn_idx: u32) {
        self.code.push(0x10);
        write_uleb128(&mut self.code, u64::from(fn_idx));
    }

    fn emit_br(&mut self, depth: u32) {
        self.code.push(0x0C);
        write_uleb128(&mut self.code, u64::from(depth));
    }

    fn emit_load(&mut self, ty: &IrTy, offset: u32) {
        match ty {
            IrTy::Bool | IrTy::U8 => {
                self.code.push(0x2D); // i32.load8_u
                write_uleb128(&mut self.code, 0);
            }
            IrTy::I8 => {
                self.code.push(0x2C); // i32.load8_s
                write_uleb128(&mut self.code, 0);
            }
            IrTy::U16 => {
                self.code.push(0x2F); // i32.load16_u
                write_uleb128(&mut self.code, 0);
            }
            IrTy::I16 => {
                self.code.push(0x2E); // i32.load16_s
                write_uleb128(&mut self.code, 0);
            }
            IrTy::U32 | IrTy::I32 | IrTy::Ref { .. } => {
                self.code.push(0x28); // i32.load
                write_uleb128(&mut self.code, 0);
            }
            IrTy::U64 | IrTy::I64 | IrTy::Handle(_) | IrTy::SecretHandle | IrTy::LockGuard => {
                self.code.push(0x29); // i64.load
                write_uleb128(&mut self.code, 0);
            }
            IrTy::F32 => {
                self.code.push(0x2A); // f32.load
                write_uleb128(&mut self.code, 0);
            }
            IrTy::F64 => {
                self.code.push(0x2B); // f64.load
                write_uleb128(&mut self.code, 0);
            }
            IrTy::Named(_) if !self.mod_ctx.is_composite(ty) => {
                self.code.push(0x28); // i32.load (unit enum)
                write_uleb128(&mut self.code, 0);
            }
            _ => {
                // Composite stays as pointer address.
                if offset > 0 {
                    self.emit_i32_const(offset as i32);
                    self.code.push(0x6A);
                }
                return;
            }
        }
        write_uleb128(&mut self.code, u64::from(offset));
    }

    fn emit_store(&mut self, ty: &IrTy, offset: u32) {
        match ty {
            IrTy::Bool | IrTy::U8 | IrTy::I8 => {
                self.code.push(0x3A); // i32.store8
                write_uleb128(&mut self.code, 0);
            }
            IrTy::U16 | IrTy::I16 => {
                self.code.push(0x3B); // i32.store16
                write_uleb128(&mut self.code, 0);
            }
            IrTy::U32 | IrTy::I32 | IrTy::Ref { .. } => {
                self.code.push(0x36); // i32.store
                write_uleb128(&mut self.code, 0);
            }
            IrTy::U64 | IrTy::I64 | IrTy::Handle(_) | IrTy::SecretHandle | IrTy::LockGuard => {
                self.code.push(0x37); // i64.store
                write_uleb128(&mut self.code, 0);
            }
            IrTy::F32 => {
                self.code.push(0x38); // f32.store
                write_uleb128(&mut self.code, 0);
            }
            IrTy::F64 => {
                self.code.push(0x39); // f64.store
                write_uleb128(&mut self.code, 0);
            }
            IrTy::Named(_) if !self.mod_ctx.is_composite(ty) => {
                self.code.push(0x36); // i32.store (unit enum)
                write_uleb128(&mut self.code, 0);
            }
            _ => return,
        }
        write_uleb128(&mut self.code, u64::from(offset));
    }

    fn eval_const_scalar_u64(&self, expr: &Expr, depth: u8) -> Option<u64> {
        if depth > 4 {
            return None;
        }
        match expr {
            Expr::Int(n, _) => Some(*n),
            Expr::Bool(b, _) => Some(u64::from(*b)),
            Expr::Unary {
                op: UnOp::Neg,
                expr: inner,
                ..
            } => self
                .eval_const_scalar_u64(inner, depth + 1)
                .map(|v| 0u64.wrapping_sub(v)),
            Expr::Unary {
                op: UnOp::BitNot,
                expr: inner,
                ..
            } => self.eval_const_scalar_u64(inner, depth + 1).map(|v| !v),
            Expr::Unary {
                op: UnOp::Not,
                expr: inner,
                ..
            } => self
                .eval_const_scalar_u64(inner, depth + 1)
                .map(|v| u64::from(v == 0)),
            Expr::Ident(name, _) => {
                if self.lookup(name).is_some() {
                    return None;
                }
                if let Some(c) = self.mod_ctx.consts.get(name.as_str()) {
                    return self.eval_const_scalar_u64(&c.value, depth + 1);
                }
                if let Some(&tag) = self.mod_ctx.unit_variant_tags.get(name.as_str()) {
                    return Some(u64::from(tag));
                }
                None
            }
            _ => None,
        }
    }

    fn try_const_scalar_array_bytes(&self, elem_ty: &IrTy, elems: &[Expr]) -> Option<Vec<u8>> {
        let mut out = Vec::new();
        match elem_ty {
            IrTy::Bool => {
                out.reserve(elems.len());
                for e in elems {
                    let v = self.eval_const_scalar_u64(e, 0)?;
                    out.push(u8::from(v != 0));
                }
            }
            IrTy::U8 | IrTy::I8 => {
                out.reserve(elems.len());
                for e in elems {
                    let v = self.eval_const_scalar_u64(e, 0)?;
                    out.push(u8::try_from(v & 0xFF).ok()?);
                }
            }
            IrTy::U16 | IrTy::I16 => {
                out.reserve(elems.len().saturating_mul(2));
                for e in elems {
                    let v = self.eval_const_scalar_u64(e, 0)?;
                    out.extend_from_slice(&u16::try_from(v & 0xFFFF).ok()?.to_le_bytes());
                }
            }
            IrTy::U32 | IrTy::I32 => {
                out.reserve(elems.len().saturating_mul(4));
                for e in elems {
                    let v = self.eval_const_scalar_u64(e, 0)?;
                    out.extend_from_slice(&u32::try_from(v & 0xFFFF_FFFF).ok()?.to_le_bytes());
                }
            }
            IrTy::U64 | IrTy::I64 => {
                out.reserve(elems.len().saturating_mul(8));
                for e in elems {
                    let v = self.eval_const_scalar_u64(e, 0)?;
                    out.extend_from_slice(&v.to_le_bytes());
                }
            }
            _ => return None,
        }
        Some(out)
    }

    fn emit_memcpy(&mut self, dst_local: u32, src_local: u32, bytes: usize) {
        if bytes >= 16
            && let Ok(len_i32) = i32::try_from(bytes)
        {
            self.emit_local_get(dst_local);
            self.emit_local_get(src_local);
            self.emit_i32_const(len_i32);
            let h = self.mod_ctx.register_helper(WasmHelper::MemCpy);
            self.emit_call(h);
            return;
        }
        let mut off = 0usize;
        while off + 8 <= bytes {
            self.emit_local_get(dst_local);
            self.emit_local_get(src_local);
            self.code.push(0x29); // i64.load
            write_uleb128(&mut self.code, 0);
            write_uleb128(&mut self.code, u64::try_from(off).unwrap_or(0));
            self.code.push(0x37); // i64.store
            write_uleb128(&mut self.code, 0);
            write_uleb128(&mut self.code, u64::try_from(off).unwrap_or(0));
            off += 8;
        }
        while off + 4 <= bytes {
            self.emit_local_get(dst_local);
            self.emit_local_get(src_local);
            self.code.push(0x28); // i32.load
            write_uleb128(&mut self.code, 0);
            write_uleb128(&mut self.code, u64::try_from(off).unwrap_or(0));
            self.code.push(0x36); // i32.store
            write_uleb128(&mut self.code, 0);
            write_uleb128(&mut self.code, u64::try_from(off).unwrap_or(0));
            off += 4;
        }
        while off < bytes {
            self.emit_local_get(dst_local);
            self.emit_local_get(src_local);
            self.code.push(0x2D); // i32.load8_u
            write_uleb128(&mut self.code, 0);
            write_uleb128(&mut self.code, u64::try_from(off).unwrap_or(0));
            self.code.push(0x3A); // i32.store8
            write_uleb128(&mut self.code, 0);
            write_uleb128(&mut self.code, u64::try_from(off).unwrap_or(0));
            off += 1;
        }
    }

    fn emit_memzero(&mut self, dst_local: u32, bytes: usize) {
        if bytes >= 16
            && let Ok(len_i32) = i32::try_from(bytes)
        {
            self.emit_local_get(dst_local);
            self.emit_i32_const(len_i32);
            let h = self.mod_ctx.register_helper(WasmHelper::MemZero);
            self.emit_call(h);
            return;
        }
        let mut off = 0usize;
        while off + 8 <= bytes {
            self.emit_local_get(dst_local);
            self.emit_i64_const(0);
            self.code.push(0x37); // i64.store
            write_uleb128(&mut self.code, 0);
            write_uleb128(&mut self.code, u64::try_from(off).unwrap_or(0));
            off += 8;
        }
        while off + 4 <= bytes {
            self.emit_local_get(dst_local);
            self.emit_i32_const(0);
            self.code.push(0x36); // i32.store
            write_uleb128(&mut self.code, 0);
            write_uleb128(&mut self.code, u64::try_from(off).unwrap_or(0));
            off += 4;
        }
        while off < bytes {
            self.emit_local_get(dst_local);
            self.emit_i32_const(0);
            self.code.push(0x3A); // i32.store8
            write_uleb128(&mut self.code, 0);
            write_uleb128(&mut self.code, u64::try_from(off).unwrap_or(0));
            off += 1;
        }
    }

    fn emit_zero_value(&mut self, ty: &IrTy) {
        match self.mod_ctx.val_type(ty) {
            None => {}
            Some(ValType::I32) if self.mod_ctx.is_composite(ty) => {
                let addr = self.alloc_stack_addr(ty);
                let (sz, _) = self.mod_ctx.layout_of(ty);
                self.emit_memzero(addr, sz);
                self.emit_local_get(addr);
            }
            Some(ValType::I32) => self.emit_i32_const(0),
            Some(ValType::I64) => self.emit_i64_const(0),
            Some(ValType::F32) => self.emit_f32_const(0.0),
            Some(ValType::F64) => self.emit_f64_const(0.0),
        }
    }

    fn emit_coerce(&mut self, from: &IrTy, to: &IrTy) {
        if matches!(to, IrTy::Unit) || from == to {
            return;
        }
        if self.mod_ctx.is_composite(to) {
            return;
        }
        if is_float_ty(from) && !is_float_ty(to) {
            self.refuse_float(
                crate::catalog::DIAG_WASM_FLOAT_TO_INT,
                format!("Implicit conversion from {from:?} to {to:?} is forbidden in wasm32 emit."),
            );
            return;
        }
        let from_vt = self.mod_ctx.val_type(from).unwrap_or(ValType::I64);
        let to_vt = self.mod_ctx.val_type(to).unwrap_or(ValType::I64);
        let from_signed = is_signed_int_ty(from);
        match (from_vt, to_vt) {
            (ValType::I32, ValType::I64) => {
                if self.take_narrow() {
                    return;
                }
                if from_signed {
                    self.code.push(0xAC); // i64.extend_i32_s
                } else {
                    self.code.push(0xAD); // i64.extend_i32_u
                }
            }
            (ValType::I64, ValType::I32) => {
                self.code.push(0xA7); // i32.wrap_i64
                self.emit_mask_i32(to);
            }
            (ValType::I32, ValType::I32) => {
                self.emit_mask_i32(to);
            }
            (ValType::F32, ValType::F64) => self.code.push(0xBB), // f64.promote_f32
            (ValType::F64, ValType::F32) => self.code.push(0xB6), // f32.demote_f64
            (ValType::I32, ValType::F64) => {
                if from_signed {
                    self.code.push(0xB7); // f64.convert_i32_s
                } else {
                    self.code.push(0xB8); // f64.convert_i32_u
                }
            }
            (ValType::I64, ValType::F64) => {
                if from_signed {
                    self.code.push(0xB9); // f64.convert_i64_s
                } else {
                    self.code.push(0xBA); // f64.convert_i64_u
                }
            }
            (ValType::I32, ValType::F32) => {
                if from_signed {
                    self.code.push(0xB2); // f32.convert_i32_s
                } else {
                    self.code.push(0xB3); // f32.convert_i32_u
                }
            }
            (ValType::I64, ValType::F32) => {
                if from_signed {
                    self.code.push(0xB4); // f32.convert_i64_s
                } else {
                    self.code.push(0xB5); // f32.convert_i64_u
                }
            }
            _ => {}
        }
    }

    fn emit_mask_i32(&mut self, to: &IrTy) {
        match to {
            IrTy::Bool => {
                self.emit_i32_const(0);
                self.code.push(0x47); // i32.ne
            }
            IrTy::U8 => {
                self.emit_i32_const(0xFF);
                self.code.push(0x71); // i32.and
            }
            IrTy::U16 => {
                self.emit_i32_const(0xFFFF);
                self.code.push(0x71); // i32.and
            }
            IrTy::I8 => {
                self.emit_i32_const(24);
                self.code.push(0x74); // i32.shl
                self.emit_i32_const(24);
                self.code.push(0x75); // i32.shr_s
            }
            IrTy::I16 => {
                self.emit_i32_const(16);
                self.code.push(0x74); // i32.shl
                self.emit_i32_const(16);
                self.code.push(0x75); // i32.shr_s
            }
            _ => {}
        }
    }

    /// Narrows an `i64` value that is already inside an `i32` width, without a mask.
    fn wrap_in_range(&mut self) {
        self.code.push(0xA7); // i32.wrap_i64
        self.narrow_pos = Some(self.code.len() - 1);
    }

    /// Removes a directly preceding in-range `i32.wrap_i64` (see `narrow_pos`).
    /// Returns `true` when the `i64` value is back on the stack.
    fn take_narrow(&mut self) -> bool {
        let pos = self.narrow_pos.take();
        if pos.is_some() && pos == self.code.len().checked_sub(1) && self.code.last() == Some(&0xA7)
        {
            self.code.pop();
            return true;
        }
        false
    }

    fn emit_widen_to_i64(&mut self, ty: &IrTy) {
        match self.mod_ctx.val_type(ty) {
            Some(ValType::I32) => {
                if self.take_narrow() {
                    return;
                }
                if is_signed_int_ty(ty) {
                    self.code.push(0xAC); // i64.extend_i32_s
                } else {
                    self.code.push(0xAD); // i64.extend_i32_u
                }
            }
            Some(ValType::I64) => {}
            Some(ValType::F64 | ValType::F32) => self.refuse_float(
                crate::catalog::DIAG_WASM_FLOAT_TO_INT,
                format!("Implicit conversion from {ty:?} to I64 is forbidden in wasm32 emit."),
            ),
            None => self.emit_i64_const(0),
        }
    }

    fn refuse_float(&mut self, code: &str, message: String) {
        self.errors.push(Diagnostic {
            code: code.to_owned(),
            file: self.file_path.to_owned(),
            span: Span::single(1, 1),
            fn_name: self.fn_name.to_owned(),
            message,
            fix_kind: FixKind::Mechanical,
            delta: String::new(),
        });
    }

    fn emit_epilogue_restore_sp(&mut self) {
        if let Some(orig) = self.orig_sp_local {
            self.emit_local_get(orig);
            self.emit_global_set(0);
        }
    }

    fn emit_return_from_stack(&mut self, val_ty: &IrTy) {
        if self.mod_ctx.contract_mode == ContractMode::Trap && !self.ensures.is_empty() {
            let ret_t = self.ret_ty.clone();
            if matches!(ret_t, IrTy::Unit) {
                self.emit_ensures_checks(None);
            } else {
                let vt = self.mod_ctx.val_type(&ret_t).unwrap_or(ValType::I64);
                let tmp = self.alloc_local(vt);
                self.emit_coerce(val_ty, &ret_t);
                self.emit_local_set(tmp);
                self.emit_ensures_checks(Some(tmp));
                self.emit_local_get(tmp);
            }
        } else if !matches!(self.ret_ty, IrTy::Unit) {
            self.emit_coerce(val_ty, &self.ret_ty.clone());
        }

        if let Some(sret) = self.sret_local {
            let src_tmp = self.alloc_temp(ValType::I32);
            self.emit_local_set(src_tmp);
            let (sz, _) = self.mod_ctx.layout_of(&self.ret_ty);
            self.emit_memcpy(sret, src_tmp, sz);
            self.free_temp(ValType::I32, src_tmp);
            self.emit_epilogue_restore_sp();
            self.code.push(0x0F); // return
            return;
        }
        if matches!(self.ret_ty, IrTy::Unit) {
            if !matches!(val_ty, IrTy::Unit) {
                self.code.push(0x1A); // drop
            }
            self.emit_epilogue_restore_sp();
            self.code.push(0x0F); // return
        } else {
            if self.sp_local.is_some() {
                let vt = self.mod_ctx.val_type(&self.ret_ty).unwrap_or(ValType::I64);
                let tmp = self.alloc_temp(vt);
                self.emit_local_set(tmp);
                self.emit_epilogue_restore_sp();
                self.emit_local_get(tmp);
                self.free_temp(vt, tmp);
            }
            self.code.push(0x0F); // return
        }
    }

    fn emit_return_bypass_ensures(&mut self, val_ty: &IrTy) {
        let _ = SnFaultKind::RequiresFailed;
        if !matches!(self.ret_ty, IrTy::Unit) {
            self.emit_coerce(val_ty, &self.ret_ty.clone());
        }
        if let Some(sret) = self.sret_local {
            let src_tmp = self.alloc_temp(ValType::I32);
            self.emit_local_set(src_tmp);
            let (sz, _) = self.mod_ctx.layout_of(&self.ret_ty);
            self.emit_memcpy(sret, src_tmp, sz);
            self.free_temp(ValType::I32, src_tmp);
            self.emit_epilogue_restore_sp();
            self.code.push(0x0F); // return
            return;
        }
        if matches!(self.ret_ty, IrTy::Unit) {
            if !matches!(val_ty, IrTy::Unit) {
                self.code.push(0x1A); // drop
            }
            self.emit_epilogue_restore_sp();
            self.code.push(0x0F); // return
        } else {
            if self.sp_local.is_some() {
                let vt = self.mod_ctx.val_type(&self.ret_ty).unwrap_or(ValType::I64);
                let tmp = self.alloc_temp(vt);
                self.emit_local_set(tmp);
                self.emit_epilogue_restore_sp();
                self.emit_local_get(tmp);
                self.free_temp(vt, tmp);
            }
            self.code.push(0x0F); // return
        }
    }

    fn emit_requires_checks(&mut self, contracts: &[ContractIr]) {
        for c in contracts {
            if !matches!(c.kind, ContractKind::Requires) {
                continue;
            }
            if let Some(ref fb) = c.fallback {
                let ty = self.lower_expr(&c.expr);
                self.emit_coerce(&ty, &IrTy::Bool);
                self.code.push(0x45); // i32.eqz
                self.code.push(0x04); // if void
                self.code.push(0x40);
                let expected = self.ret_ty.clone();
                let fb_ty = self.lower_expr_expected(fb, Some(&expected));
                self.emit_return_bypass_ensures(&fb_ty);
                self.code.push(0x0B); // end
            } else if self.mod_ctx.contract_mode == ContractMode::Trap {
                let ty = self.lower_expr(&c.expr);
                self.emit_coerce(&ty, &IrTy::Bool);
                self.code.push(0x45); // i32.eqz
                self.code.push(0x04); // if void
                self.code.push(0x40);
                self.code.push(0x00); // unreachable
                self.code.push(0x0B); // end
            }
        }
    }

    fn emit_ensures_checks(&mut self, ret_local: Option<u32>) {
        if self.mod_ctx.contract_mode != ContractMode::Trap || self.ensures.is_empty() {
            return;
        }
        let ensures_list: Vec<&'b ContractIr> = self.ensures.clone();
        self.scopes.push(BTreeMap::new());
        if let Some(rl) = ret_local
            && !matches!(self.ret_ty, IrTy::Unit)
        {
            self.bind_local("result", rl, self.ret_ty.clone());
        }
        for c in ensures_list {
            let ty = self.lower_expr(&c.expr);
            self.emit_coerce(&ty, &IrTy::Bool);
            self.code.push(0x45); // i32.eqz
            self.code.push(0x04); // if void
            self.code.push(0x40);
            self.code.push(0x00); // unreachable
            self.code.push(0x0B); // end
        }
        self.scopes.pop();
    }

    /// Consumes a `base_ptr: i32` already on the stack and pushes `base_ptr + idx * elem_sz`,
    /// trapping if `(unsigned)idx >= arr_len` unless bounds are statically proved.
    fn emit_checked_index_addr_i32(&mut self, index: &Expr, arr_len: usize, elem_sz: usize) {
        let idx_ty = self.lower_expr(index);
        if self.is_expr_in_bounds(index, &idx_ty, arr_len) {
            if !Self::is_unsigned_i32_ty(&idx_ty) {
                self.emit_widen_to_i64(&idx_ty);
                self.code.push(0xA7); // i32.wrap_i64
            }
            if elem_sz != 1 {
                self.emit_i32_const(elem_sz as i32);
                self.code.push(0x6C); // i32.mul
            }
            self.code.push(0x6A); // i32.add
            return;
        }
        let shift = match elem_sz {
            1 => Some(0u8),
            2 => Some(1u8),
            4 => Some(2u8),
            8 => Some(3u8),
            _ => None,
        };
        let helper = if Self::is_unsigned_i32_ty(&idx_ty)
            && let Ok(len32) = u32::try_from(arr_len)
        {
            if let Some(s) = shift {
                if self.mod_ctx.collect_stats {
                    *self
                        .mod_ctx
                        .spec_stats
                        .idx_addr
                        .entry((s, len32))
                        .or_insert(0) += 1;
                }
                if self.mod_ctx.hot_helpers.idx_addr.contains(&(s, len32)) {
                    let h_idx = self.mod_ctx.register_wrapper_helper(
                        WasmHelper::IdxAddrI32(s),
                        WasmHelper::IdxAddrI32ConstLen(s, len32),
                    );
                    self.emit_call(h_idx);
                    return;
                }
                self.emit_i32_const(len32 as i32);
                WasmHelper::IdxAddrI32(s)
            } else {
                self.emit_i32_const(len32 as i32);
                self.emit_i32_const(elem_sz as i32);
                WasmHelper::IdxAddrI32Stride
            }
        } else {
            self.emit_widen_to_i64(&idx_ty);
            self.emit_i64_const(i64::try_from(arr_len).unwrap_or(0));
            if let Some(s) = shift {
                WasmHelper::IdxAddrI64(s)
            } else {
                self.emit_i32_const(elem_sz as i32);
                WasmHelper::IdxAddrI64Stride
            }
        };
        let h_idx = self.mod_ctx.register_helper(helper);
        self.emit_call(h_idx);
    }

    /// Consumes `base_ptr: i32` on the stack and pushes the element loaded at `base_ptr + idx * elem_sz + field_off`,
    /// trapping if `(unsigned)idx >= arr_len` unless bounds are statically proved.
    fn emit_checked_index_load_i32(
        &mut self,
        index: &Expr,
        arr_len: usize,
        elem_sz: usize,
        elem_ty: &IrTy,
        field_off: u32,
    ) {
        let idx_ty = self.lower_expr(index);
        if self.is_expr_in_bounds(index, &idx_ty, arr_len) {
            if !Self::is_unsigned_i32_ty(&idx_ty) {
                self.emit_widen_to_i64(&idx_ty);
                self.code.push(0xA7); // i32.wrap_i64
            }
            if elem_sz != 1 {
                self.emit_i32_const(elem_sz as i32);
                self.code.push(0x6C); // i32.mul
            }
            self.code.push(0x6A); // i32.add
            self.emit_load(elem_ty, field_off);
            return;
        }
        if Self::is_unsigned_i32_ty(&idx_ty)
            && let Ok(len32) = u32::try_from(arr_len)
            && let Ok(off32) = i32::try_from(field_off)
            && let Some(kind) = IdxLoadKind::from_ty_and_sz(elem_ty, elem_sz)
        {
            if self.mod_ctx.collect_stats {
                *self
                    .mod_ctx
                    .spec_stats
                    .idx_load
                    .entry((kind, len32))
                    .or_insert(0) += 1;
                *self
                    .mod_ctx
                    .spec_stats
                    .idx_load_off
                    .entry((kind, len32, field_off))
                    .or_insert(0) += 1;
            }
            if self
                .mod_ctx
                .hot_helpers
                .idx_load_off
                .contains(&(kind, len32, field_off))
            {
                let h_idx = self.mod_ctx.register_wrapper_helper(
                    WasmHelper::IdxAddrI32(kind.shift()),
                    WasmHelper::IdxLoadI32ConstLenOff(kind, len32, field_off),
                );
                self.emit_call(h_idx);
                return;
            }
            if self.mod_ctx.hot_helpers.idx_load.contains(&(kind, len32)) {
                self.emit_i32_const(off32);
                let h_idx = self.mod_ctx.register_wrapper_helper(
                    WasmHelper::IdxAddrI32(kind.shift()),
                    WasmHelper::IdxLoadI32ConstLen(kind, len32),
                );
                self.emit_call(h_idx);
                return;
            }
        }
        let shift = match elem_sz {
            1 => Some(0u8),
            2 => Some(1u8),
            4 => Some(2u8),
            8 => Some(3u8),
            _ => None,
        };
        let helper = if Self::is_unsigned_i32_ty(&idx_ty)
            && let Ok(len32) = u32::try_from(arr_len)
        {
            self.emit_i32_const(len32 as i32);
            if let Some(s) = shift {
                WasmHelper::IdxAddrI32(s)
            } else {
                self.emit_i32_const(elem_sz as i32);
                WasmHelper::IdxAddrI32Stride
            }
        } else {
            self.emit_widen_to_i64(&idx_ty);
            self.emit_i64_const(i64::try_from(arr_len).unwrap_or(0));
            if let Some(s) = shift {
                WasmHelper::IdxAddrI64(s)
            } else {
                self.emit_i32_const(elem_sz as i32);
                WasmHelper::IdxAddrI64Stride
            }
        };
        let h_idx = self.mod_ctx.register_helper(helper);
        self.emit_call(h_idx);
        self.emit_load(elem_ty, field_off);
    }

    fn const_index_in_bounds(&self, index: &Expr, arr_len: usize) -> Option<usize> {
        let v = self.eval_const_scalar_u64(index, 0)?;
        usize::try_from(v).ok().filter(|&u| u < arr_len)
    }

    fn is_expr_in_bounds(&self, index: &Expr, idx_ty: &IrTy, arr_len: usize) -> bool {
        if arr_len == 0 || is_signed_int_ty(idx_ty) {
            return false;
        }
        let Ok(len_u64) = u64::try_from(arr_len) else {
            return false;
        };
        match index {
            Expr::Bin {
                op: BinOp::BitAnd,
                lhs,
                rhs,
                ..
            } => {
                self.eval_const_scalar_u64(rhs, 0)
                    .is_some_and(|m| m < len_u64)
                    || self
                        .eval_const_scalar_u64(lhs, 0)
                        .is_some_and(|m| m < len_u64)
            }
            Expr::Bin {
                op: BinOp::Rem,
                lhs,
                rhs,
                ..
            } => {
                !is_signed_int_ty(&self.infer_expr_ty(lhs))
                    && !is_signed_int_ty(&self.infer_expr_ty(rhs))
                    && self
                        .eval_const_scalar_u64(rhs, 0)
                        .is_some_and(|m| m >= 1 && m <= len_u64)
            }
            _ => false,
        }
    }

    /// Whether `e` is a literal here, also through a `for` variable with literal
    /// bounds.
    fn is_literal(&self, e: &Expr) -> bool {
        crate::backend_common::scoped_literal_expr(e, &self.scopes)
    }

    fn infer_expr_ty(&self, expr: &Expr) -> IrTy {
        match expr {
            Expr::Int(_, _) => IrTy::U64,
            Expr::Bool(_, _) => IrTy::Bool,
            Expr::Str(_, _) => IrTy::Str,
            Expr::Ident(name, _) => {
                if let Some(b) = self.lookup(name) {
                    b.ty
                } else if let Some(c) = self.mod_ctx.consts.get(name.as_str()) {
                    c.ty.clone()
                } else if let Some((en, _)) = self.mod_ctx.tagged_variants.get(name.as_str()) {
                    IrTy::Named(en.name.clone())
                } else if self.mod_ctx.unit_variant_tags.contains_key(name.as_str()) {
                    IrTy::U32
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
                    IrTy::Option(Box::new(self.infer_expr_ty(&args[0])))
                } else if callee == "Ok" && args.len() == 1 {
                    IrTy::Result(Box::new(self.infer_expr_ty(&args[0])), Box::new(IrTy::U32))
                } else if callee == "Err" && args.len() == 1 {
                    IrTy::Result(Box::new(IrTy::U64), Box::new(self.infer_expr_ty(&args[0])))
                } else if let Some(ex) = self.mod_ctx.externs.get(callee.as_str()) {
                    ex.ret_ty.clone()
                } else if let Some(f) = self.mod_ctx.functions.get(callee.as_str()) {
                    f.ret_ty.clone()
                } else if let Some((en, _)) = self.mod_ctx.tagged_variants.get(callee.as_str()) {
                    IrTy::Named(en.name.clone())
                } else if let Some(b) = crate::backend_common::int_builtin(callee) {
                    match (&b, args.as_slice()) {
                        (crate::backend_common::IntBuiltin::Wrap(_), [l, r]) => {
                            crate::backend_common::arith_int_ty(
                                &self.infer_expr_ty(l),
                                self.is_literal(l),
                                &self.infer_expr_ty(r),
                                self.is_literal(r),
                            )
                        }
                        _ => crate::backend_common::int_builtin_ret_ty(&b, &[]),
                    }
                } else {
                    IrTy::U64
                }
            }
            Expr::MethodCall {
                receiver, method, ..
            } => {
                let rty = self.infer_expr_ty(receiver);
                match (rty, method.as_str()) {
                    (IrTy::Handle(_), "index") | (IrTy::Handle(_), "generation") => IrTy::U32,
                    (IrTy::Handle(_), "is_valid") => IrTy::Bool,
                    (IrTy::Array(_, _), "len") => IrTy::U64,
                    _ => IrTy::U64,
                }
            }
            Expr::StructLit { name, .. } => IrTy::Named(name.clone()),
            Expr::Field { target, name, .. } => {
                let mut t = self.infer_expr_ty(target);
                while let IrTy::Ref { inner, .. } = t {
                    t = *inner;
                }
                match t {
                    IrTy::Named(sn) => self
                        .mod_ctx
                        .structs
                        .get(sn.as_str())
                        .and_then(|s| s.fields.iter().find(|f| f.name == *name))
                        .map_or(IrTy::U64, |f| f.ty.clone()),
                    IrTy::Option(_) if name == "is_some" => IrTy::Bool,
                    IrTy::Result(_, _) if name == "is_ok" => IrTy::Bool,
                    _ => IrTy::U64,
                }
            }
            Expr::Index { target, .. } => {
                let mut t = self.infer_expr_ty(target);
                while let IrTy::Ref { inner, .. } = t {
                    t = *inner;
                }
                match t {
                    IrTy::Array(inner, _) => *inner,
                    _ => IrTy::U8,
                }
            }
            Expr::ArrayLit(elems, _) => {
                let elem = elems.first().map_or(IrTy::U64, |e| self.infer_expr_ty(e));
                IrTy::Array(Box::new(elem), elems.len())
            }
            Expr::ArrayRepeat { value, len, .. } => {
                IrTy::Array(Box::new(self.infer_expr_ty(value)), *len)
            }
            Expr::Bin { op, lhs, rhs, .. } => match op {
                BinOp::And
                | BinOp::Or
                | BinOp::Eq
                | BinOp::Ne
                | BinOp::Lt
                | BinOp::Le
                | BinOp::Gt
                | BinOp::Ge => IrTy::Bool,
                BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem => {
                    let lt = self.infer_expr_ty(lhs);
                    let rt = self.infer_expr_ty(rhs);
                    if !matches!(op, BinOp::Rem) && (is_float_ty(&lt) || is_float_ty(&rt)) {
                        if matches!(lt, IrTy::F64) || matches!(rt, IrTy::F64) {
                            IrTy::F64
                        } else {
                            IrTy::F32
                        }
                    } else if is_int_ty(&lt) && is_int_ty(&rt) {
                        crate::backend_common::arith_int_ty(
                            &lt,
                            self.is_literal(lhs),
                            &rt,
                            self.is_literal(rhs),
                        )
                    } else if is_signed_int_ty(&lt) || is_signed_int_ty(&rt) {
                        IrTy::I64
                    } else {
                        IrTy::U64
                    }
                }
                BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor | BinOp::Shl | BinOp::Shr => {
                    self.bit_ty(*op, lhs, rhs).unwrap_or(IrTy::U64)
                }
            },
            Expr::Unary { op, expr, .. } => match op {
                UnOp::Not => IrTy::Bool,
                UnOp::Neg => {
                    let inner = self.infer_expr_ty(expr);
                    if is_float_ty(&inner)
                        || (is_signed_int_ty(&inner)
                            && !crate::backend_common::is_int_literal_expr(expr))
                    {
                        inner
                    } else {
                        IrTy::I64
                    }
                }
                UnOp::BitNot => {
                    let inner = self.infer_expr_ty(expr);
                    if is_int_ty(&inner) { inner } else { IrTy::U64 }
                }
            },
            Expr::Borrow { is_mut, target, .. } => IrTy::Ref {
                is_mut: *is_mut,
                inner: Box::new(self.infer_expr_ty(target)),
            },
            Expr::Try(inner, _) => match self.infer_expr_ty(inner) {
                IrTy::Option(ok) | IrTy::Result(ok, _) => *ok,
                _ => IrTy::U64,
            },
            Expr::If { span, .. } | Expr::Match { span, .. } => self
                .arm_tys
                .get(&crate::ir::span_key(*span))
                .cloned()
                .unwrap_or(IrTy::Unit),
            Expr::Loop { .. } => IrTy::Unit,
        }
    }

    fn lower_stmts(
        &mut self,
        stmts: &[Stmt],
        need_value: bool,
        expected_ty: Option<&IrTy>,
    ) -> Option<IrTy> {
        let saved_proven = self.stmt_proven;
        let len = stmts.len();
        let mut last_ty = None;
        for (idx, st) in stmts.iter().enumerate() {
            let is_tail = idx + 1 == len;
            match st {
                Stmt::Let {
                    name, ty, value, ..
                } => {
                    let exp = ty.as_ref().map(IrTy::from_surface);
                    let vty = self.lower_expr_expected(value, exp.as_ref());
                    let target_ty = exp.unwrap_or_else(|| vty.clone());
                    if matches!(target_ty, IrTy::Unit) {
                        if !matches!(vty, IrTy::Unit) {
                            self.code.push(0x1A); // drop
                        }
                        continue;
                    }
                    if self.mod_ctx.is_composite(&target_ty) {
                        if vty == target_ty && is_fresh_composite_rvalue(value) {
                            let ptr = self.alloc_local(ValType::I32);
                            self.emit_local_set(ptr);
                            self.bind_local(name, ptr, target_ty);
                        } else {
                            let ptr = self.alloc_stack_addr(&target_ty);
                            let src_tmp = self.alloc_temp(ValType::I32);
                            self.emit_local_set(src_tmp);
                            let (sz, _) = self.mod_ctx.layout_of(&target_ty);
                            self.emit_memcpy(ptr, src_tmp, sz);
                            self.free_temp(ValType::I32, src_tmp);
                            self.bind_local(name, ptr, target_ty);
                        }
                    } else {
                        self.emit_coerce(&vty, &target_ty);
                        let vt = self.mod_ctx.val_type(&target_ty).unwrap_or(ValType::I64);
                        let l = self.alloc_local(vt);
                        self.emit_local_set(l);
                        self.bind_local(name, l, target_ty);
                    }
                }
                Stmt::Assign {
                    name,
                    fields,
                    op,
                    value,
                    span: stmt_span,
                } => {
                    self.stmt_proven = self.proven.contains(&crate::ir::span_key(*stmt_span));
                    let Some(binding) = self.lookup(name) else {
                        let _ = self.lower_expr(value);
                        continue;
                    };
                    if fields.is_empty() {
                        if let IrTy::Ref {
                            is_mut: true,
                            inner,
                        } = &binding.ty
                        {
                            let inner_ty = inner.as_ref().clone();
                            if *op == AssignOp::Assign {
                                self.emit_local_get(binding.local_idx);
                                let vty = self.lower_expr_expected(value, Some(&inner_ty));
                                if self.mod_ctx.is_composite(&inner_ty) {
                                    let src_tmp = self.alloc_temp(ValType::I32);
                                    self.emit_local_set(src_tmp);
                                    let dst_tmp = self.alloc_temp(ValType::I32);
                                    self.emit_local_set(dst_tmp);
                                    let (sz, _) = self.mod_ctx.layout_of(&inner_ty);
                                    self.emit_memcpy(dst_tmp, src_tmp, sz);
                                    self.free_temp(ValType::I32, dst_tmp);
                                    self.free_temp(ValType::I32, src_tmp);
                                } else {
                                    self.emit_coerce(&vty, &inner_ty);
                                    self.emit_store(&inner_ty, 0);
                                }
                            } else {
                                self.emit_local_get(binding.local_idx);
                                self.emit_local_get(binding.local_idx);
                                self.emit_load(&inner_ty, 0);
                                if Self::is_narrow_unsigned_ty(&inner_ty)
                                    && matches!(
                                        op,
                                        AssignOp::Add
                                            | AssignOp::Sub
                                            | AssignOp::Mul
                                            | AssignOp::Div
                                            | AssignOp::Rem
                                            | AssignOp::BitAnd
                                            | AssignOp::BitOr
                                            | AssignOp::BitXor
                                    )
                                {
                                    self.emit_unsigned_i32_assign_op(*op, &inner_ty, value);
                                } else {
                                    let vty = self.lower_expr(value);
                                    let rty = self.emit_assign_binop(*op, &inner_ty, &vty, value);
                                    self.emit_coerce(&rty, &inner_ty);
                                }
                                self.emit_store(&inner_ty, 0);
                            }
                        } else if self.mod_ctx.is_composite(&binding.ty) {
                            let vty = self.lower_expr_expected(value, Some(&binding.ty));
                            let _ = vty;
                            let src_tmp = self.alloc_temp(ValType::I32);
                            self.emit_local_set(src_tmp);
                            let (sz, _) = self.mod_ctx.layout_of(&binding.ty);
                            self.emit_memcpy(binding.local_idx, src_tmp, sz);
                            self.free_temp(ValType::I32, src_tmp);
                        } else if *op == AssignOp::Assign {
                            let vty = self.lower_expr_expected(value, Some(&binding.ty));
                            self.emit_coerce(&vty, &binding.ty);
                            self.emit_local_set(binding.local_idx);
                        } else {
                            self.emit_local_get(binding.local_idx);
                            if Self::is_narrow_unsigned_ty(&binding.ty)
                                && matches!(
                                    op,
                                    AssignOp::Add
                                        | AssignOp::Sub
                                        | AssignOp::Mul
                                        | AssignOp::Div
                                        | AssignOp::Rem
                                        | AssignOp::BitAnd
                                        | AssignOp::BitOr
                                        | AssignOp::BitXor
                                )
                            {
                                self.emit_unsigned_i32_assign_op(*op, &binding.ty, value);
                            } else {
                                let vty = self.lower_expr(value);
                                let rty = self.emit_assign_binop(*op, &binding.ty, &vty, value);
                                self.emit_coerce(&rty, &binding.ty);
                            }
                            self.emit_local_set(binding.local_idx);
                        }
                    } else {
                        let (base_ty, field_off, field_ty) =
                            self.resolve_field_path(&binding.ty, fields);
                        let _ = base_ty;
                        if *op == AssignOp::Assign {
                            if self.mod_ctx.is_composite(&field_ty) {
                                let vty = self.lower_expr_expected(value, Some(&field_ty));
                                let _ = vty;
                                let src_tmp = self.alloc_temp(ValType::I32);
                                self.emit_local_set(src_tmp);
                                let dst_tmp = self.alloc_temp(ValType::I32);
                                self.emit_local_get(binding.local_idx);
                                if field_off > 0 {
                                    self.emit_i32_const(field_off as i32);
                                    self.code.push(0x6A);
                                }
                                self.emit_local_set(dst_tmp);
                                let (sz, _) = self.mod_ctx.layout_of(&field_ty);
                                self.emit_memcpy(dst_tmp, src_tmp, sz);
                                self.free_temp(ValType::I32, dst_tmp);
                                self.free_temp(ValType::I32, src_tmp);
                            } else {
                                self.emit_local_get(binding.local_idx);
                                let vty = self.lower_expr_expected(value, Some(&field_ty));
                                self.emit_coerce(&vty, &field_ty);
                                self.emit_store(&field_ty, field_off);
                            }
                        } else {
                            self.emit_local_get(binding.local_idx);
                            self.emit_local_get(binding.local_idx);
                            self.emit_load(&field_ty, field_off);
                            if Self::is_narrow_unsigned_ty(&field_ty)
                                && matches!(
                                    op,
                                    AssignOp::Add
                                        | AssignOp::Sub
                                        | AssignOp::Mul
                                        | AssignOp::Div
                                        | AssignOp::Rem
                                        | AssignOp::BitAnd
                                        | AssignOp::BitOr
                                        | AssignOp::BitXor
                                )
                            {
                                self.emit_unsigned_i32_assign_op(*op, &field_ty, value);
                            } else {
                                let vty = self.lower_expr(value);
                                let rty = self.emit_assign_binop(*op, &field_ty, &vty, value);
                                self.emit_coerce(&rty, &field_ty);
                            }
                            self.emit_store(&field_ty, field_off);
                        }
                    }
                }
                Stmt::IndexAssign {
                    name,
                    fields,
                    index,
                    op,
                    value,
                    span: stmt_span,
                } => {
                    self.stmt_proven = self.proven.contains(&crate::ir::span_key(*stmt_span));
                    let (base_name, field_path) = if fields.is_empty() {
                        if let Some((b, f)) = name.split_once('.') {
                            (b, f.split('.').map(str::to_owned).collect::<Vec<_>>())
                        } else {
                            (name.as_str(), Vec::new())
                        }
                    } else {
                        (name.as_str(), fields.clone())
                    };
                    let Some(binding) = self.lookup(base_name) else {
                        let _ = self.lower_expr(index);
                        let _ = self.lower_expr(value);
                        continue;
                    };
                    let (_, field_off, arr_ty) = if field_path.is_empty() {
                        (binding.ty.clone(), 0u32, unwrap_ref_ty(&binding.ty))
                    } else {
                        self.resolve_field_path(&binding.ty, &field_path)
                    };
                    let (elem_ty, arr_len) = match arr_ty {
                        IrTy::Array(inner, alen) => (*inner, alen),
                        _ => (IrTy::U8, 0),
                    };
                    let (elem_sz, _) = self.mod_ctx.layout_of(&elem_ty);
                    if let Some(ci) = self.const_index_in_bounds(index, arr_len)
                        && let Some(total_off) = ci
                            .checked_mul(elem_sz)
                            .and_then(|b| u32::try_from(b).ok())
                            .and_then(|b| field_off.checked_add(b))
                        && i32::try_from(total_off).is_ok()
                        && !self.mod_ctx.is_composite(&elem_ty)
                    {
                        if *op == AssignOp::Assign {
                            self.emit_local_get(binding.local_idx);
                            let vty = self.lower_expr_expected(value, Some(&elem_ty));
                            self.emit_coerce(&vty, &elem_ty);
                            self.emit_store(&elem_ty, total_off);
                        } else {
                            self.emit_local_get(binding.local_idx);
                            self.emit_local_get(binding.local_idx);
                            self.emit_load(&elem_ty, total_off);
                            if Self::is_narrow_unsigned_ty(&elem_ty)
                                && matches!(
                                    op,
                                    AssignOp::Add
                                        | AssignOp::Sub
                                        | AssignOp::Mul
                                        | AssignOp::Div
                                        | AssignOp::Rem
                                        | AssignOp::BitAnd
                                        | AssignOp::BitOr
                                        | AssignOp::BitXor
                                )
                            {
                                self.emit_unsigned_i32_assign_op(*op, &elem_ty, value);
                            } else {
                                let vty = self.lower_expr(value);
                                let rty = self.emit_assign_binop(*op, &elem_ty, &vty, value);
                                self.emit_coerce(&rty, &elem_ty);
                            }
                            self.emit_store(&elem_ty, total_off);
                        }
                        continue;
                    }
                    if *op == AssignOp::Assign && !self.mod_ctx.is_composite(&elem_ty) {
                        self.emit_local_get(binding.local_idx);
                        self.emit_checked_index_addr_i32(index, arr_len, elem_sz);
                        let vty = self.lower_expr_expected(value, Some(&elem_ty));
                        self.emit_coerce(&vty, &elem_ty);
                        self.emit_store(&elem_ty, field_off);
                        continue;
                    }
                    let addr_l = self.alloc_temp(ValType::I32);
                    self.emit_local_get(binding.local_idx);
                    if field_off > 0 {
                        self.emit_i32_const(field_off as i32);
                        self.code.push(0x6A);
                    }
                    self.emit_checked_index_addr_i32(index, arr_len, elem_sz);
                    self.emit_local_set(addr_l);

                    if *op == AssignOp::Assign {
                        if self.mod_ctx.is_composite(&elem_ty) {
                            let _ = self.lower_expr_expected(value, Some(&elem_ty));
                            let src_l = self.alloc_temp(ValType::I32);
                            self.emit_local_set(src_l);
                            self.emit_memcpy(addr_l, src_l, elem_sz);
                            self.free_temp(ValType::I32, src_l);
                        } else {
                            self.emit_local_get(addr_l);
                            let vty = self.lower_expr_expected(value, Some(&elem_ty));
                            self.emit_coerce(&vty, &elem_ty);
                            self.emit_store(&elem_ty, 0);
                        }
                    } else {
                        self.emit_local_get(addr_l);
                        self.emit_local_get(addr_l);
                        self.emit_load(&elem_ty, 0);
                        if Self::is_narrow_unsigned_ty(&elem_ty)
                            && matches!(
                                op,
                                AssignOp::Add
                                    | AssignOp::Sub
                                    | AssignOp::Mul
                                    | AssignOp::Div
                                    | AssignOp::Rem
                                    | AssignOp::BitAnd
                                    | AssignOp::BitOr
                                    | AssignOp::BitXor
                            )
                        {
                            self.emit_unsigned_i32_assign_op(*op, &elem_ty, value);
                        } else {
                            let vty = self.lower_expr(value);
                            let rty = self.emit_assign_binop(*op, &elem_ty, &vty, value);
                            self.emit_coerce(&rty, &elem_ty);
                        }
                        self.emit_store(&elem_ty, 0);
                    }
                    self.free_temp(ValType::I32, addr_l);
                }
                Stmt::While { cond, body, .. } => {
                    // block $break { loop $cont { if (!cond) br $break; body; br $cont; } }
                    self.code.push(0x02); // block void
                    self.code.push(0x40);
                    self.code.push(0x03); // loop void
                    self.code.push(0x40);
                    let outer_depth = self.label_depth;
                    self.label_depth += 2;
                    self.loop_stack.push(LoopFrame {
                        break_depth: outer_depth,
                        continue_depth: outer_depth + 1,
                    });
                    let cty = self.lower_expr(cond);
                    self.emit_coerce(&cty, &IrTy::Bool);
                    self.code.push(0x45); // i32.eqz
                    self.emit_br_if(1); // break outer block
                    self.scopes.push(BTreeMap::new());
                    let _ = self.lower_stmts(body, false, None);
                    self.scopes.pop();
                    self.emit_br(0); // continue loop
                    self.loop_stack.pop();
                    self.label_depth -= 2;
                    self.code.push(0x0B); // end loop
                    self.code.push(0x0B); // end block
                }
                Stmt::ForRange {
                    var,
                    start,
                    end,
                    body,
                    ..
                } => {
                    let sty = self.lower_expr(start);
                    let start_l = self.alloc_local(ValType::I64);
                    self.emit_widen_to_i64(&sty);
                    self.emit_local_set(start_l);
                    let ety = self.lower_expr(end);
                    let end_l = self.alloc_local(ValType::I64);
                    self.emit_widen_to_i64(&ety);
                    self.emit_local_set(end_l);
                    let (var_ty, literal) = crate::backend_common::for_var_ty(
                        (sty, self.is_literal(start)),
                        (ety, self.is_literal(end)),
                        crate::ir::body_changes(body, var),
                    );
                    let is_signed = is_signed_int_ty(&var_ty);
                    let iter_ty = if is_signed { IrTy::I64 } else { IrTy::U64 };
                    // A narrow variable is an `i32` copy of the `i64` counter.
                    let narrow = (self.mod_ctx.val_type(&var_ty) == Some(ValType::I32))
                        .then(|| self.alloc_local(ValType::I32));
                    let binding = match narrow {
                        Some(local_idx) => LocalBinding {
                            local_idx,
                            ty: var_ty.clone(),
                        },
                        None => LocalBinding {
                            local_idx: start_l,
                            ty: iter_ty,
                        },
                    };
                    self.scopes.push(BTreeMap::new());
                    if let Some(scope) = self.scopes.last_mut() {
                        crate::backend_common::bind_for_var(scope, var, binding, literal);
                    }
                    self.code.push(0x02); // block void
                    self.code.push(0x40);
                    self.code.push(0x03); // loop void
                    self.code.push(0x40);
                    let outer_depth = self.label_depth;
                    self.label_depth += 2;
                    self.loop_stack.push(LoopFrame {
                        break_depth: outer_depth,
                        // `continue` exits the inner body block and runs the increment.
                        continue_depth: outer_depth + 2,
                    });
                    self.emit_local_get(start_l);
                    self.emit_local_get(end_l);
                    self.code.push(if is_signed { 0x59 } else { 0x5A }); // i64.ge_s / i64.ge_u
                    self.emit_br_if(1);
                    self.code.push(0x02); // block void (body; `continue` target)
                    self.code.push(0x40);
                    self.label_depth += 1;
                    if let Some(var_l) = narrow {
                        self.emit_local_get(start_l);
                        self.code.push(0xA7); // i32.wrap_i64
                        self.emit_local_set(var_l);
                    }
                    self.scopes.push(BTreeMap::new());
                    let _ = self.lower_stmts(body, false, None);
                    self.scopes.pop();
                    self.label_depth -= 1;
                    self.code.push(0x0B); // end body block
                    match narrow {
                        Some(var_l) => {
                            self.emit_local_get(var_l);
                            // i64.extend_i32_s / i64.extend_i32_u
                            self.code.push(if is_signed { 0xAC } else { 0xAD });
                        }
                        None => self.emit_local_get(start_l),
                    }
                    self.emit_i64_const(1);
                    self.code.push(0x7C); // i64.add
                    self.emit_local_set(start_l);
                    self.emit_br(0);
                    self.loop_stack.pop();
                    self.label_depth -= 2;
                    self.code.push(0x0B); // end loop
                    self.code.push(0x0B); // end block
                    self.scopes.pop();
                }
                Stmt::Return { value, .. } => {
                    if let Some(e) = value {
                        let exp = self.ret_ty.clone();
                        let vty = self.lower_expr_expected(e, Some(&exp));
                        self.emit_return_from_stack(&vty);
                    } else {
                        let ret_t = self.ret_ty.clone();
                        self.emit_zero_value(&ret_t);
                        self.emit_return_from_stack(&ret_t);
                    }
                }
                Stmt::Break(_) => {
                    if let Some(lf) = self.loop_stack.last().copied() {
                        let rel = self.label_depth - 1 - lf.break_depth;
                        self.emit_br(rel);
                    }
                }
                Stmt::Continue(_) => {
                    if let Some(lf) = self.loop_stack.last().copied() {
                        let rel = self.label_depth - 1 - lf.continue_depth;
                        self.emit_br(rel);
                    }
                }
                Stmt::Expr(e) => {
                    let want = is_tail && need_value;
                    let exp = if want { expected_ty } else { None };
                    let vty = self.lower_expr_expected(e, exp);
                    if want {
                        last_ty = Some(vty);
                    } else if !matches!(vty, IrTy::Unit) {
                        self.code.push(0x1A); // drop
                    }
                }
            }
        }
        self.stmt_proven = saved_proven;
        last_ty
    }

    fn emit_br_if(&mut self, depth: u32) {
        self.code.push(0x0D);
        write_uleb128(&mut self.code, u64::from(depth));
    }

    fn is_unsigned_i32_ty(ty: &IrTy) -> bool {
        matches!(ty, IrTy::Bool | IrTy::U8 | IrTy::U16 | IrTy::U32)
    }

    fn is_narrow_unsigned_ty(ty: &IrTy) -> bool {
        matches!(ty, IrTy::U8 | IrTy::U16 | IrTy::U32)
    }

    fn emit_unsigned_i32_assign_op(&mut self, op: AssignOp, target_ty: &IrTy, value: &Expr) {
        if matches!(op, AssignOp::Add | AssignOp::Sub | AssignOp::Mul) {
            let vty = self.lower_expr(value);
            let rty = self.emit_assign_binop(op, target_ty, &vty, value);
            self.emit_coerce(&rty, target_ty);
            return;
        }
        let opc = match op {
            AssignOp::Add => 0x6A,    // i32.add
            AssignOp::Sub => 0x6B,    // i32.sub
            AssignOp::Mul => 0x6C,    // i32.mul
            AssignOp::Div => 0x6E,    // i32.div_u
            AssignOp::Rem => 0x70,    // i32.rem_u
            AssignOp::BitAnd => 0x71, // i32.and
            AssignOp::BitOr => 0x72,  // i32.or
            AssignOp::BitXor => 0x73, // i32.xor
            _ => unreachable!("non-i32-assign op"),
        };
        if let Some(n32) = self.try_unsigned_i32_const(value) {
            self.emit_i32_const(n32 as i32);
            self.code.push(opc);
            self.emit_mask_i32(target_ty);
            return;
        }
        let v_inf = self.infer_expr_ty(value);
        let allow_u32_hint = !matches!(op, AssignOp::Div | AssignOp::Rem)
            && !is_signed_int_ty(&v_inf)
            && !is_float_ty(&v_inf);
        let vty = if allow_u32_hint {
            self.lower_expr_expected(value, Some(&IrTy::U32))
        } else {
            self.lower_expr(value)
        };
        if Self::is_unsigned_i32_ty(&vty) {
            self.code.push(opc);
            self.emit_mask_i32(target_ty);
        } else {
            let rty = self.emit_assign_binop(op, target_ty, &vty, value);
            self.emit_coerce(&rty, target_ty);
        }
    }

    fn emit_unsigned_i32_binop(&mut self, op: BinOp) -> IrTy {
        match op {
            BinOp::Eq => {
                self.code.push(0x46); // i32.eq
                IrTy::Bool
            }
            BinOp::Ne => {
                self.code.push(0x47); // i32.ne
                IrTy::Bool
            }
            BinOp::Lt => {
                self.code.push(0x49); // i32.lt_u
                IrTy::Bool
            }
            BinOp::Gt => {
                self.code.push(0x4B); // i32.gt_u
                IrTy::Bool
            }
            BinOp::Le => {
                self.code.push(0x4D); // i32.le_u
                IrTy::Bool
            }
            BinOp::Ge => {
                self.code.push(0x4F); // i32.ge_u
                IrTy::Bool
            }
            BinOp::BitAnd => {
                self.code.push(0x71); // i32.and
                IrTy::U32
            }
            BinOp::BitOr => {
                self.code.push(0x72); // i32.or
                IrTy::U32
            }
            BinOp::BitXor => {
                self.code.push(0x73); // i32.xor
                IrTy::U32
            }
            BinOp::Div => {
                self.code.push(0x6E); // i32.div_u
                IrTy::U32
            }
            BinOp::Rem => {
                self.code.push(0x70); // i32.rem_u
                IrTy::U32
            }
            _ => unreachable!("non-i32-fast-path op"),
        }
    }

    fn try_unsigned_i32_const(&self, expr: &Expr) -> Option<u32> {
        match expr {
            Expr::Int(n, _) => u32::try_from(*n).ok(),
            Expr::Ident(name, _) => {
                if self.lookup(name).is_some() {
                    return None;
                }
                if let Some(c) = self.mod_ctx.consts.get(name.as_str()) {
                    if is_signed_int_ty(&c.ty) || is_float_ty(&c.ty) {
                        return None;
                    }
                    return self
                        .eval_const_scalar_u64(expr, 0)
                        .and_then(|v| u32::try_from(v).ok());
                }
                self.mod_ctx.unit_variant_tags.get(name.as_str()).copied()
            }
            _ => None,
        }
    }

    /// Removes a directly preceding `i64.const` and returns its value (see `const_pos`).
    fn take_i64_const(&mut self) -> Option<i64> {
        match self.const_pos.take() {
            Some((start, end, v)) if end == self.code.len() => {
                self.code.truncate(start);
                Some(v)
            }
            _ => None,
        }
    }

    /// Narrows the operand on top of the stack, of type `ty`, to the `i32` value of `w`.
    /// The operand value lies inside `w` (a typed operand of an `i32` type, or a literal
    /// that the type checker accepted for `w`).
    fn narrow_operand_i32(&mut self, ty: &IrTy) {
        if self.mod_ctx.val_type(ty) == Some(ValType::I32) {
            return;
        }
        if let Some(v) = self.take_i64_const() {
            // Truncation keeps the low 32 bits, which is the `i32` value of `v` inside `w`.
            #[allow(clippy::cast_possible_truncation)]
            self.emit_i32_const(v as i32);
        } else {
            self.code.push(0xA7); // i32.wrap_i64
        }
    }

    /// Returns `(start, value)` for a directly preceding `i32.const` (see `i32_const_pos`).
    fn peek_i32_const(&self) -> Option<(usize, i32)> {
        match self.i32_const_pos {
            Some((start, end, v)) if end == self.code.len() => Some((start, v)),
            _ => None,
        }
    }

    /// Integer `+`, `-`, or `*` at the width of `w` on two `i32` operands (`BinOpTrap`).
    /// A `proven` site emits the plain `i32` operation; other sites call the shared helper.
    fn emit_int_arith_i32(&mut self, op: BinOp, w: &IrTy, proven: bool) {
        if proven {
            self.code.push(match op {
                BinOp::Add => 0x6A,
                BinOp::Sub => 0x6B,
                _ => 0x6C,
            });
            return;
        }
        if let Some(key) = IntArithKey::from_op_ty(op, w)
            && let Some((start, rhs_v)) = self.peek_i32_const()
        {
            if self.mod_ctx.collect_stats {
                *self
                    .mod_ctx
                    .spec_stats
                    .int_arith
                    .entry((key, rhs_v))
                    .or_insert(0) += 1;
            }
            if self.mod_ctx.hot_helpers.int_arith.contains(&(key, rhs_v)) {
                self.code.truncate(start);
                self.i32_const_pos = None;
                let idx = self.mod_ctx.register_wrapper_helper(
                    WasmHelper::IntArith(op, w.clone(), true),
                    WasmHelper::IntArithI32Const(key, rhs_v),
                );
                self.emit_call(idx);
                return;
            }
        }
        let idx = self.mod_ctx.int_arith_helper(op, w, true);
        self.emit_call(idx);
    }

    fn emit_assign_binop(
        &mut self,
        op: AssignOp,
        lhs_ty: &IrTy,
        rhs_ty: &IrTy,
        value: &Expr,
    ) -> IrTy {
        let bin = match op {
            AssignOp::Add => BinOp::Add,
            AssignOp::Sub => BinOp::Sub,
            AssignOp::Mul => BinOp::Mul,
            AssignOp::Div => BinOp::Div,
            AssignOp::Rem => BinOp::Rem,
            AssignOp::BitAnd => BinOp::BitAnd,
            AssignOp::BitOr => BinOp::BitOr,
            AssignOp::BitXor => BinOp::BitXor,
            AssignOp::Shl => BinOp::Shl,
            AssignOp::Shr => BinOp::Shr,
            AssignOp::Assign => return rhs_ty.clone(),
        };
        if matches!(bin, BinOp::Add | BinOp::Sub | BinOp::Mul)
            && is_int_ty(lhs_ty)
            && is_int_ty(rhs_ty)
        {
            let proven = self.stmt_proven;
            if self.mod_ctx.val_type(lhs_ty) == Some(ValType::I32)
                && (self.mod_ctx.val_type(rhs_ty) == Some(ValType::I32)
                    || self
                        .const_pos
                        .is_some_and(|(_, end, _)| end == self.code.len()))
            {
                self.narrow_operand_i32(rhs_ty);
                self.emit_int_arith_i32(bin, lhs_ty, proven);
                return lhs_ty.clone();
            }
            let r64 = self.alloc_temp(ValType::I64);
            self.emit_widen_to_i64(rhs_ty);
            self.emit_local_set(r64);
            self.emit_widen_to_i64(lhs_ty);
            self.emit_local_get(r64);
            self.free_temp(ValType::I64, r64);
            let proven = self.stmt_proven;
            return self.emit_int_arith_i64(bin, lhs_ty, false, proven);
        }
        if matches!(bin, BinOp::Div | BinOp::Rem)
            && is_int_ty(lhs_ty)
            && is_int_ty(rhs_ty)
            && (is_signed_int_ty(lhs_ty) || is_signed_int_ty(rhs_ty))
        {
            let lit = self.is_literal(value);
            let w = crate::backend_common::arith_int_ty(lhs_ty, false, rhs_ty, lit);
            let r64 = self.alloc_temp(ValType::I64);
            self.emit_widen_to_i64(rhs_ty);
            self.emit_local_set(r64);
            self.emit_widen_to_i64(lhs_ty);
            let l64 = self.alloc_temp(ValType::I64);
            self.emit_local_set(l64);
            self.emit_signed_div_rem(bin, &w, lhs_ty, l64, r64);
            self.free_temp(ValType::I64, l64);
            self.free_temp(ValType::I64, r64);
            return IrTy::I64;
        }
        self.emit_binop_values(bin, lhs_ty, rhs_ty)
    }

    fn emit_trap_if(&mut self) {
        self.code.push(0x04); // if void
        self.code.push(0x40);
        self.code.push(0x00); // unreachable
        self.code.push(0x0B); // end
    }

    /// Integer `+`, `-`, or `*` at the width of `w` (`BinOpTrap`, or `BinOpWrap` when `wrap`).
    /// Both operands are `i64` values on the stack (lhs below rhs). The result is an `i64`
    /// value; the return type is `I64` for a signed `w` and `U64` for an unsigned `w`.
    /// A trapping form executes `unreachable` when the exact result is outside `w`. A
    /// `proven` site (no overflow per the IR range prover) emits the plain operation.
    fn emit_int_arith_i64(&mut self, op: BinOp, w: &IrTy, wrap: bool, proven: bool) -> IrTy {
        let signed = is_signed_int_ty(w);
        let bits = shift_bit_width(w);
        let out_ty = if signed { IrTy::I64 } else { IrTy::U64 };
        if proven && !wrap {
            // The IR range prover shows the exact result fits `w`: no check, no wrap.
            self.code.push(int_arith_opcode(op));
            return out_ty;
        }
        if wrap {
            self.code.push(int_arith_opcode(op));
            if bits < 64 {
                if signed {
                    let sh = i64::from(64 - bits);
                    self.emit_i64_const(sh);
                    self.code.push(0x86); // i64.shl
                    self.emit_i64_const(sh);
                    self.code.push(0x87); // i64.shr_s
                } else {
                    let hi = crate::backend_common::int_ty_bounds(w)
                        .map_or(i64::MAX, |b| i64::try_from(b.1).unwrap_or(i64::MAX));
                    self.emit_i64_const(hi);
                    self.code.push(0x83); // i64.and
                }
            }
            return out_ty;
        }
        // One shared checked helper per (op, width) keeps each site to one call.
        let idx = self.mod_ctx.int_arith_helper(op, w, false);
        self.emit_call(idx);
        out_ty
    }

    /// Lowers `lhs op rhs` for integer `+`, `-`, or `*` and returns a value of the
    /// arithmetic type (`specs/sn.md`, Integer Semantics).
    fn lower_int_arith(
        &mut self,
        op: BinOp,
        lhs: &Expr,
        rhs: &Expr,
        wrap: bool,
        proven: bool,
    ) -> IrTy {
        let lit_l = self.is_literal(lhs);
        let lit_r = self.is_literal(rhs);
        if !wrap {
            let lt_inf = self.infer_expr_ty(lhs);
            let rt_inf = self.infer_expr_ty(rhs);
            let w = crate::backend_common::arith_int_ty(&lt_inf, lit_l, &rt_inf, lit_r);
            let is_i32 = |t: &IrTy| self.mod_ctx.val_type(t) == Some(ValType::I32);
            if is_i32(&w) && (lit_l || is_i32(&lt_inf)) && (lit_r || is_i32(&rt_inf)) {
                // Every operand value lies inside `w`: compute in `i32` without widening.
                let lt = self.lower_expr(lhs);
                self.narrow_operand_i32(&lt);
                let rt = self.lower_expr(rhs);
                self.narrow_operand_i32(&rt);
                self.emit_int_arith_i32(op, &w, proven);
                return w;
            }
        }
        let lt = self.lower_expr(lhs);
        self.emit_widen_to_i64(&lt);
        let rt = self.lower_expr(rhs);
        self.emit_widen_to_i64(&rt);
        let w = crate::backend_common::arith_int_ty(
            &lt,
            self.is_literal(lhs),
            &rt,
            self.is_literal(rhs),
        );
        let out = self.emit_int_arith_i64(op, &w, wrap, proven);
        if self.mod_ctx.val_type(&w) == Some(ValType::I32) {
            self.wrap_in_range();
        } else {
            self.emit_coerce(&out, &w);
        }
        w
    }

    /// The integer type of a bit operation (`bit_op_ty`), or `None`.
    fn bit_ty(&self, op: BinOp, lhs: &Expr, rhs: &Expr) -> Option<IrTy> {
        let lt = self.infer_expr_ty(lhs);
        let rt = self.infer_expr_ty(rhs);
        crate::backend_common::bit_op_ty_lit(
            op,
            &lt,
            self.is_literal(lhs),
            &rt,
            self.is_literal(rhs),
        )
    }

    /// Lowers a binary operator other than the checked arithmetic, logic, and
    /// equality forms. Bit operations leave a 32-bit or 64-bit result.
    fn lower_plain_bin(
        &mut self,
        op: BinOp,
        lhs: &Expr,
        rhs: &Expr,
        expected_ty: Option<&IrTy>,
    ) -> IrTy {
        if matches!(op, BinOp::Add | BinOp::Sub | BinOp::Mul)
            && expected_ty.is_some_and(Self::is_narrow_unsigned_ty)
        {
            let l_inf = self.infer_expr_ty(lhs);
            let r_inf = self.infer_expr_ty(rhs);
            if !is_signed_int_ty(&l_inf)
                && !is_float_ty(&l_inf)
                && !is_signed_int_ty(&r_inf)
                && !is_float_ty(&r_inf)
            {
                let lty = self.lower_expr_expected(lhs, Some(&IrTy::U32));
                if Self::is_unsigned_i32_ty(&lty) {
                    let opc = match op {
                        BinOp::Add => 0x6A,
                        BinOp::Sub => 0x6B,
                        _ => 0x6C,
                    };
                    if let Some(n32) = self.try_unsigned_i32_const(rhs) {
                        self.emit_i32_const(n32 as i32);
                        self.code.push(opc);
                        return IrTy::U32;
                    }
                    let rty = self.lower_expr_expected(rhs, Some(&IrTy::U32));
                    if Self::is_unsigned_i32_ty(&rty) {
                        self.code.push(opc);
                        return IrTy::U32;
                    }
                    return self.emit_binop_values(op, &lty, &rty);
                }
                let rty = self.lower_expr(rhs);
                return self.emit_binop_values(op, &lty, &rty);
            }
        }
        let mut lty = self.lower_expr(lhs);
        let i32_eligible = matches!(
            op,
            BinOp::Lt
                | BinOp::Le
                | BinOp::Gt
                | BinOp::Ge
                | BinOp::BitAnd
                | BinOp::BitOr
                | BinOp::BitXor
                | BinOp::Div
                | BinOp::Rem
        );
        if i32_eligible && Self::is_unsigned_i32_ty(&lty) {
            if let Some(n32) = self.try_unsigned_i32_const(rhs) {
                self.emit_i32_const(n32 as i32);
                return self.emit_unsigned_i32_binop(op);
            }
            if Self::is_unsigned_i32_ty(&self.infer_expr_ty(rhs)) {
                let rty = self.lower_expr(rhs);
                if Self::is_unsigned_i32_ty(&rty) {
                    return self.emit_unsigned_i32_binop(op);
                }
                return self.emit_binop_values(op, &lty, &rty);
            }
        }
        if matches!(op, BinOp::Shl | BinOp::Shr) && !is_float_ty(&lty) {
            let signed = is_signed_int_ty(&lty);
            let bits = shift_bit_width(&lty);
            self.emit_widen_to_i64(&lty);
            if let Expr::Int(cnt, _) = rhs
                && *cnt < u64::from(bits)
            {
                self.emit_i64_const(*cnt as i64);
                self.code.push(shift_opcode(op, &lty));
                return IrTy::U64;
            }
            let rty = self.lower_expr(rhs);
            self.emit_widen_to_i64(&rty);
            let h = self
                .mod_ctx
                .register_helper(WasmHelper::Shift(op, signed, bits));
            self.emit_call(h);
            return IrTy::U64;
        }
        if !matches!(op, BinOp::Shl | BinOp::Shr)
            && !is_float_ty(&lty)
            && !is_float_ty(&self.infer_expr_ty(rhs))
            && self.mod_ctx.val_type(&lty) == Some(ValType::I32)
        {
            self.emit_widen_to_i64(&lty);
            lty = if is_signed_int_ty(&lty) {
                IrTy::I64
            } else {
                IrTy::U64
            };
        }
        let rty = self.lower_expr(rhs);
        self.emit_binop_values(op, &lty, &rty)
    }

    /// Lowers integer `lhs / rhs` or `lhs % rhs` and returns a value of the
    /// arithmetic type.
    fn lower_int_div_rem(
        &mut self,
        op: BinOp,
        lhs: &Expr,
        rhs: &Expr,
        expected_ty: Option<&IrTy>,
    ) -> IrTy {
        let (li, ri) = (self.infer_expr_ty(lhs), self.infer_expr_ty(rhs));
        let w = crate::backend_common::arith_int_ty(
            &li,
            self.is_literal(lhs),
            &ri,
            self.is_literal(rhs),
        );
        if !is_signed_int_ty(&li) && !is_signed_int_ty(&ri) {
            // An unsigned quotient or remainder of operands in `w` lies in `w`.
            let out = self.lower_plain_bin(op, lhs, rhs, expected_ty);
            if self.mod_ctx.val_type(&out) != Some(ValType::I32)
                || self.mod_ctx.val_type(&w) != Some(ValType::I32)
            {
                self.emit_coerce(&out, &w);
            }
            return w;
        }
        let lt = self.lower_expr(lhs);
        self.emit_widen_to_i64(&lt);
        let l64 = self.alloc_temp(ValType::I64);
        self.emit_local_set(l64);
        let rt = self.lower_expr(rhs);
        self.emit_widen_to_i64(&rt);
        let r64 = self.alloc_temp(ValType::I64);
        self.emit_local_set(r64);
        self.emit_signed_div_rem(op, &w, &w, l64, r64);
        self.free_temp(ValType::I64, l64);
        self.free_temp(ValType::I64, r64);
        if self.mod_ctx.val_type(&w) == Some(ValType::I32) {
            self.wrap_in_range();
        }
        w
    }

    /// Leaves the signed quotient or remainder of the `i64` locals `l64` and `r64`
    /// on the stack. Traps on a zero divisor, on `MIN / -1` or `MIN % -1` of the
    /// operation width `w`, and on a result that `target` cannot hold.
    fn emit_signed_div_rem(&mut self, op: BinOp, w: &IrTy, target: &IrTy, l64: u32, r64: u32) {
        let bounds = |t: &IrTy| {
            let (lo, hi) = crate::backend_common::int_ty_bounds(t).unwrap_or((0, 0));
            (
                i64::try_from(lo).unwrap_or(i64::MIN),
                i64::try_from(hi).unwrap_or(i64::MAX),
            )
        };
        if is_signed_int_ty(w) {
            // `i64.rem_s` returns 0 for `MIN % -1`, so both operators check it.
            self.emit_local_get(l64);
            self.emit_i64_const(bounds(w).0);
            self.code.push(0x51); // i64.eq
            self.emit_local_get(r64);
            self.emit_i64_const(-1);
            self.code.push(0x51); // i64.eq
            self.code.push(0x71); // i32.and
            self.emit_trap_if();
        }
        self.emit_local_get(l64);
        self.emit_local_get(r64);
        // Both instructions trap on a zero divisor.
        self.code
            .push(if matches!(op, BinOp::Div) { 0x7F } else { 0x81 });
        if target != w || !is_signed_int_ty(target) {
            let (lo, hi) = bounds(target);
            let q = self.alloc_temp(ValType::I64);
            self.emit_local_tee(q);
            self.emit_i64_const(lo);
            self.code.push(0x53); // i64.lt_s
            self.emit_local_get(q);
            self.emit_i64_const(hi);
            self.code.push(0x55); // i64.gt_s
            self.code.push(0x72); // i32.or
            self.emit_trap_if();
            self.emit_local_get(q);
            self.free_temp(ValType::I64, q);
        }
    }

    fn is_int_arith(&self, lhs: &Expr, rhs: &Expr) -> bool {
        is_int_ty(&self.infer_expr_ty(lhs)) && is_int_ty(&self.infer_expr_ty(rhs))
    }

    fn emit_binop_values(&mut self, op: BinOp, lhs_ty: &IrTy, rhs_ty: &IrTy) -> IrTy {
        // Both operands are currently on the WASM operand stack (lhs below rhs).
        let lhs_vt = self.mod_ctx.val_type(lhs_ty).unwrap_or(ValType::I64);
        let rhs_vt = self.mod_ctx.val_type(rhs_ty).unwrap_or(ValType::I64);

        // Stack-direct fast path: lhs is already an i64 on the stack below rhs.
        if lhs_vt == ValType::I64 && !is_float_ty(lhs_ty) && !is_float_ty(rhs_ty) {
            match op {
                BinOp::Add | BinOp::Sub | BinOp::Mul => {
                    self.emit_widen_to_i64(rhs_ty);
                    self.code.push(match op {
                        BinOp::Add => 0x7C,
                        BinOp::Sub => 0x7D,
                        _ => 0x7E,
                    });
                    return if is_signed_int_ty(lhs_ty) || is_signed_int_ty(rhs_ty) {
                        IrTy::I64
                    } else {
                        IrTy::U64
                    };
                }
                BinOp::Div | BinOp::Rem => {
                    self.emit_widen_to_i64(rhs_ty);
                    if !is_signed_int_ty(lhs_ty) && !is_signed_int_ty(rhs_ty) {
                        self.code
                            .push(if matches!(op, BinOp::Div) { 0x80 } else { 0x82 });
                        return IrTy::U64;
                    }
                    let r64 = self.alloc_temp(ValType::I64);
                    self.emit_local_set(r64);
                    let l64 = self.alloc_temp(ValType::I64);
                    self.emit_local_set(l64);
                    self.emit_signed_div_rem(op, &IrTy::I64, &IrTy::I64, l64, r64);
                    self.free_temp(ValType::I64, l64);
                    self.free_temp(ValType::I64, r64);
                    return IrTy::I64;
                }
                BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor => {
                    self.emit_widen_to_i64(rhs_ty);
                    self.code.push(match op {
                        BinOp::BitAnd => 0x83,
                        BinOp::BitOr => 0x84,
                        _ => 0x85,
                    });
                    return IrTy::U64;
                }
                BinOp::Shl | BinOp::Shr => {
                    self.emit_widen_to_i64(rhs_ty);
                    let h = self.mod_ctx.register_helper(WasmHelper::Shift(
                        op,
                        is_signed_int_ty(lhs_ty),
                        shift_bit_width(lhs_ty),
                    ));
                    self.emit_call(h);
                    return IrTy::U64;
                }
                BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                    self.emit_widen_to_i64(rhs_ty);
                    if is_signed_int_ty(lhs_ty) || is_signed_int_ty(rhs_ty) {
                        self.code.push(match op {
                            BinOp::Eq => 0x51,
                            BinOp::Ne => 0x52,
                            BinOp::Lt => 0x53,
                            BinOp::Gt => 0x55,
                            BinOp::Le => 0x57,
                            _ => 0x59,
                        });
                    } else {
                        self.code.push(match op {
                            BinOp::Eq => 0x51,
                            BinOp::Ne => 0x52,
                            BinOp::Lt => 0x54,
                            BinOp::Gt => 0x56,
                            BinOp::Le => 0x58,
                            _ => 0x5A,
                        });
                    }
                    return IrTy::Bool;
                }
                BinOp::And | BinOp::Or => return IrTy::Bool,
            }
        }

        let rhs_l = self.alloc_temp(rhs_vt);
        self.emit_local_set(rhs_l);
        let lhs_l = self.alloc_temp(lhs_vt);
        self.emit_local_set(lhs_l);

        let out = match op {
            BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem => {
                if !matches!(op, BinOp::Rem) && (is_float_ty(lhs_ty) || is_float_ty(rhs_ty)) {
                    let out_ty = if matches!(lhs_ty, IrTy::F64) || matches!(rhs_ty, IrTy::F64) {
                        IrTy::F64
                    } else {
                        IrTy::F32
                    };
                    self.emit_local_get(lhs_l);
                    self.emit_coerce(lhs_ty, &out_ty);
                    self.emit_local_get(rhs_l);
                    self.emit_coerce(rhs_ty, &out_ty);
                    let opc = match (out_ty == IrTy::F64, op) {
                        (true, BinOp::Add) => 0xA0,
                        (true, BinOp::Sub) => 0xA1,
                        (true, BinOp::Mul) => 0xA2,
                        (true, BinOp::Div) => 0xA3,
                        (false, BinOp::Add) => 0x92,
                        (false, BinOp::Sub) => 0x93,
                        (false, BinOp::Mul) => 0x94,
                        _ => 0x95,
                    };
                    self.code.push(opc);
                    out_ty
                } else if is_signed_int_ty(lhs_ty) || is_signed_int_ty(rhs_ty) {
                    if matches!(op, BinOp::Div | BinOp::Rem) {
                        let l64 = self.alloc_temp(ValType::I64);
                        self.emit_local_get(lhs_l);
                        self.emit_widen_to_i64(lhs_ty);
                        self.emit_local_set(l64);
                        let r64 = self.alloc_temp(ValType::I64);
                        self.emit_local_get(rhs_l);
                        self.emit_widen_to_i64(rhs_ty);
                        self.emit_local_set(r64);
                        self.emit_signed_div_rem(op, &IrTy::I64, &IrTy::I64, l64, r64);
                        self.free_temp(ValType::I64, l64);
                        self.free_temp(ValType::I64, r64);
                    } else {
                        self.emit_local_get(lhs_l);
                        self.emit_widen_to_i64(lhs_ty);
                        self.emit_local_get(rhs_l);
                        self.emit_widen_to_i64(rhs_ty);
                        self.code.push(match op {
                            BinOp::Add => 0x7C,
                            BinOp::Sub => 0x7D,
                            _ => 0x7E,
                        });
                    }
                    IrTy::I64
                } else {
                    self.emit_local_get(lhs_l);
                    self.emit_widen_to_i64(lhs_ty);
                    self.emit_local_get(rhs_l);
                    self.emit_widen_to_i64(rhs_ty);
                    self.code.push(match op {
                        BinOp::Add => 0x7C,
                        BinOp::Sub => 0x7D,
                        BinOp::Mul => 0x7E,
                        BinOp::Div => 0x80, // i64.div_u (traps on 0)
                        _ => 0x82,          // i64.rem_u (traps on 0)
                    });
                    IrTy::U64
                }
            }
            BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor => {
                self.emit_local_get(lhs_l);
                self.emit_widen_to_i64(lhs_ty);
                self.emit_local_get(rhs_l);
                self.emit_widen_to_i64(rhs_ty);
                self.code.push(match op {
                    BinOp::BitAnd => 0x83,
                    BinOp::BitOr => 0x84,
                    _ => 0x85,
                });
                IrTy::U64
            }
            BinOp::Shl | BinOp::Shr => {
                self.emit_local_get(lhs_l);
                self.emit_widen_to_i64(lhs_ty);
                self.emit_local_get(rhs_l);
                self.emit_widen_to_i64(rhs_ty);
                let h = self.mod_ctx.register_helper(WasmHelper::Shift(
                    op,
                    is_signed_int_ty(lhs_ty),
                    shift_bit_width(lhs_ty),
                ));
                self.emit_call(h);
                IrTy::U64
            }
            BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                if is_float_ty(lhs_ty) || is_float_ty(rhs_ty) {
                    self.emit_local_get(lhs_l);
                    self.emit_coerce(lhs_ty, &IrTy::F64);
                    self.emit_local_get(rhs_l);
                    self.emit_coerce(rhs_ty, &IrTy::F64);
                    self.code.push(match op {
                        BinOp::Eq => 0x61,
                        BinOp::Ne => 0x62,
                        BinOp::Lt => 0x63,
                        BinOp::Gt => 0x64,
                        BinOp::Le => 0x65,
                        _ => 0x66,
                    });
                } else if is_signed_int_ty(lhs_ty) || is_signed_int_ty(rhs_ty) {
                    self.emit_local_get(lhs_l);
                    self.emit_widen_to_i64(lhs_ty);
                    self.emit_local_get(rhs_l);
                    self.emit_widen_to_i64(rhs_ty);
                    self.code.push(match op {
                        BinOp::Eq => 0x51,
                        BinOp::Ne => 0x52,
                        BinOp::Lt => 0x53,
                        BinOp::Gt => 0x55,
                        BinOp::Le => 0x57,
                        _ => 0x59,
                    });
                } else {
                    self.emit_local_get(lhs_l);
                    self.emit_widen_to_i64(lhs_ty);
                    self.emit_local_get(rhs_l);
                    self.emit_widen_to_i64(rhs_ty);
                    self.code.push(match op {
                        BinOp::Eq => 0x51,
                        BinOp::Ne => 0x52,
                        BinOp::Lt => 0x54,
                        BinOp::Gt => 0x56,
                        BinOp::Le => 0x58,
                        _ => 0x5A,
                    });
                }
                IrTy::Bool
            }
            BinOp::And | BinOp::Or => IrTy::Bool,
        };
        self.free_temp(lhs_vt, lhs_l);
        self.free_temp(rhs_vt, rhs_l);
        out
    }

    fn resolve_field_path(&self, base_ty: &IrTy, fields: &[String]) -> (IrTy, u32, IrTy) {
        let mut cur_ty = unwrap_ref_ty(base_ty);
        let mut off = 0u32;
        for f in fields {
            match cur_ty {
                IrTy::Named(ref sn) => {
                    if let Some(st) = self.mod_ctx.structs.get(sn.as_str())
                        && let Some(fd) = st.fields.iter().find(|fd| fd.name == *f)
                    {
                        off = off.saturating_add(u32::try_from(fd.offset).unwrap_or(0));
                        cur_ty = fd.ty.clone();
                        continue;
                    }
                }
                IrTy::Option(_) if f == "is_some" => {
                    cur_ty = IrTy::Bool;
                    continue;
                }
                IrTy::Result(_, _) if f == "is_ok" => {
                    cur_ty = IrTy::Bool;
                    continue;
                }
                _ => {}
            }
            break;
        }
        (unwrap_ref_ty(base_ty), off, cur_ty)
    }

    fn lower_expr(&mut self, expr: &Expr) -> IrTy {
        self.lower_expr_expected(expr, None)
    }

    fn lower_expr_expected(&mut self, expr: &Expr, expected_ty: Option<&IrTy>) -> IrTy {
        match expr {
            Expr::Int(n, _) => {
                if let Some(exp) = expected_ty
                    && self.mod_ctx.val_type(exp) == Some(ValType::I32)
                    && !self.mod_ctx.is_composite(exp)
                {
                    self.emit_i32_const((*n as u32) as i32);
                    exp.clone()
                } else {
                    self.emit_i64_const(*n as i64);
                    IrTy::U64
                }
            }
            Expr::Bool(b, _) => {
                self.emit_i32_const(if *b { 1 } else { 0 });
                IrTy::Bool
            }
            Expr::Str(s, _) => {
                let (off, len) = self.mod_ctx.intern_str(s);
                let addr = self.alloc_stack_addr(&IrTy::Str);
                self.emit_local_get(addr);
                self.emit_i32_const(0);
                self.code.push(0x36);
                write_uleb128(&mut self.code, 0);
                write_uleb128(&mut self.code, 0);
                self.emit_local_get(addr);
                self.emit_i32_const(off as i32);
                self.code.push(0x36);
                write_uleb128(&mut self.code, 0);
                write_uleb128(&mut self.code, 4);
                self.emit_local_get(addr);
                self.emit_i32_const(len as i32);
                self.code.push(0x36);
                write_uleb128(&mut self.code, 0);
                write_uleb128(&mut self.code, 8);
                self.emit_local_get(addr);
                self.emit_i32_const(0);
                self.code.push(0x36);
                write_uleb128(&mut self.code, 0);
                write_uleb128(&mut self.code, 12);
                self.emit_local_get(addr);
                IrTy::Str
            }
            Expr::Ident(name, _) => {
                if name == "None" {
                    let opt_ty = expected_ty
                        .filter(|e| matches!(e, IrTy::Option(_)))
                        .cloned()
                        .unwrap_or_else(|| IrTy::Option(Box::new(IrTy::U64)));
                    let addr = self.alloc_stack_addr(&opt_ty);
                    let (sz, _) = self.mod_ctx.layout_of(&opt_ty);
                    self.emit_memzero(addr, sz);
                    self.emit_local_get(addr);
                    return opt_ty;
                }
                if let Some(b) = self.lookup(name) {
                    if let IrTy::Ref { inner, .. } = &b.ty {
                        let inner_ty = inner.as_ref().clone();
                        if matches!(expected_ty, Some(IrTy::Ref { .. })) {
                            self.emit_local_get(b.local_idx);
                            return b.ty;
                        }
                        if self.mod_ctx.is_composite(&inner_ty) {
                            self.emit_local_get(b.local_idx);
                        } else {
                            self.emit_local_get(b.local_idx);
                            self.emit_load(&inner_ty, 0);
                        }
                        return inner_ty;
                    }
                    self.emit_local_get(b.local_idx);
                    return b.ty;
                }
                if let Some(c) = self.mod_ctx.consts.get(name.as_str()).copied() {
                    let c_ty = c.ty.clone();
                    let val_expr = c.value.clone();
                    let got = self.lower_expr_expected(&val_expr, Some(&c_ty));
                    self.emit_coerce(&got, &c_ty);
                    return c_ty;
                }
                let resolved = self.expected_variant(name, expected_ty);
                let tagged = match resolved {
                    Some((en, tag)) if en.has_payloads => Some((en, tag)),
                    Some(_) => None,
                    None => self.mod_ctx.tagged_variants.get(name.as_str()).copied(),
                };
                let unit_tag = match resolved {
                    Some((en, tag)) if !en.has_payloads => Some(tag),
                    Some(_) => None,
                    None => self.mod_ctx.unit_variant_tags.get(name.as_str()).copied(),
                };
                if let Some((en, tag)) = tagged {
                    let en_ty = IrTy::Named(en.name.clone());
                    let addr = self.alloc_stack_addr(&en_ty);
                    self.emit_memzero(addr, en.size);
                    self.emit_local_get(addr);
                    self.emit_i32_const(tag as i32);
                    self.code.push(0x36); // i32.store tag
                    write_uleb128(&mut self.code, 0);
                    write_uleb128(&mut self.code, 0);
                    self.emit_local_get(addr);
                    return en_ty;
                }
                if let Some(tag) = unit_tag {
                    self.emit_i32_const(tag as i32);
                    return IrTy::U32;
                }
                self.emit_i64_const(0);
                IrTy::U64
            }
            Expr::Bin {
                op, lhs, rhs, span, ..
            } => match op {
                BinOp::Add | BinOp::Sub | BinOp::Mul if self.is_int_arith(lhs, rhs) => {
                    let proven = self.proven.contains(&crate::ir::span_key(*span));
                    self.lower_int_arith(*op, lhs, rhs, false, proven)
                }
                BinOp::Div | BinOp::Rem if self.is_int_arith(lhs, rhs) => {
                    self.lower_int_div_rem(*op, lhs, rhs, expected_ty)
                }
                BinOp::And => {
                    let lty = self.lower_expr(lhs);
                    self.emit_coerce(&lty, &IrTy::Bool);
                    self.code.push(0x04); // if i32
                    self.code.push(ValType::I32.byte());
                    self.label_depth += 1;
                    let rty = self.lower_expr(rhs);
                    self.emit_coerce(&rty, &IrTy::Bool);
                    self.code.push(0x05); // else
                    self.emit_i32_const(0);
                    self.code.push(0x0B); // end
                    self.label_depth -= 1;
                    IrTy::Bool
                }
                BinOp::Or => {
                    let lty = self.lower_expr(lhs);
                    self.emit_coerce(&lty, &IrTy::Bool);
                    self.code.push(0x04); // if i32
                    self.code.push(ValType::I32.byte());
                    self.label_depth += 1;
                    self.emit_i32_const(1);
                    self.code.push(0x05); // else
                    let rty = self.lower_expr(rhs);
                    self.emit_coerce(&rty, &IrTy::Bool);
                    self.code.push(0x0B); // end
                    self.label_depth -= 1;
                    IrTy::Bool
                }
                BinOp::Eq | BinOp::Ne => {
                    let rhs_inferred = self.infer_expr_ty(rhs);
                    let lhint = self.enum_ty_hint(rhs_inferred.clone());
                    let mut lty = self.lower_expr_expected(lhs, lhint.as_ref());
                    let rhint = self.enum_ty_hint(lty.clone());
                    if Self::is_unsigned_i32_ty(&lty) {
                        if let Some(n32) = self.try_unsigned_i32_const(rhs) {
                            if *op == BinOp::Eq && n32 == 0 {
                                self.code.push(0x45); // i32.eqz
                                return IrTy::Bool;
                            }
                            self.emit_i32_const(n32 as i32);
                            return self.emit_unsigned_i32_binop(*op);
                        }
                        if Self::is_unsigned_i32_ty(&rhs_inferred) {
                            let rty = self.lower_expr_expected(rhs, rhint.as_ref());
                            if Self::is_unsigned_i32_ty(&rty) {
                                return self.emit_unsigned_i32_binop(*op);
                            }
                            self.emit_binop_values(*op, &lty, &rty);
                            return IrTy::Bool;
                        }
                    }
                    if *op == BinOp::Eq
                        && !is_float_ty(&lty)
                        && self.mod_ctx.val_type(&lty) == Some(ValType::I64)
                        && matches!(rhs.as_ref(), Expr::Int(0, _))
                    {
                        self.code.push(0x50); // i64.eqz
                        return IrTy::Bool;
                    }
                    if !is_float_ty(&lty)
                        && !is_float_ty(&rhs_inferred)
                        && self.mod_ctx.val_type(&lty) == Some(ValType::I32)
                    {
                        self.emit_widen_to_i64(&lty);
                        lty = if is_signed_int_ty(&lty) {
                            IrTy::I64
                        } else {
                            IrTy::U64
                        };
                    }
                    let rty = self.lower_expr_expected(rhs, rhint.as_ref());
                    self.emit_binop_values(*op, &lty, &rty)
                }
                _ => {
                    let w = match op {
                        BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor | BinOp::Shl | BinOp::Shr => {
                            self.bit_ty(*op, lhs, rhs)
                        }
                        _ => None,
                    };
                    let out = self.lower_plain_bin(*op, lhs, rhs, expected_ty);
                    match w {
                        Some(w) => {
                            self.emit_coerce(&out, &w);
                            w
                        }
                        None => out,
                    }
                }
            },
            Expr::Unary { op, expr, .. } => match op {
                UnOp::Not => {
                    let ty = self.lower_expr(expr);
                    if is_float_ty(&ty) {
                        self.refuse_float(
                            crate::catalog::DIAG_WASM_FLOAT_OP,
                            format!(
                                "Operator '!' does not accept a float operand ({ty:?}) in wasm32 emit."
                            ),
                        );
                    }
                    if self.mod_ctx.val_type(&ty) == Some(ValType::I64) {
                        self.code.push(0x50); // i64.eqz
                    } else {
                        self.code.push(0x45); // i32.eqz
                    }
                    IrTy::Bool
                }
                UnOp::BitNot => {
                    let ty = self.lower_expr(expr);
                    self.emit_widen_to_i64(&ty);
                    self.emit_i64_const(-1);
                    self.code.push(0x85); // i64.xor
                    if !is_int_ty(&ty) {
                        return IrTy::U64;
                    }
                    let wide = if is_signed_int_ty(&ty) {
                        IrTy::I64
                    } else {
                        IrTy::U64
                    };
                    self.emit_coerce(&wide, &ty);
                    ty
                }
                UnOp::Neg => {
                    let ty = self.lower_expr(expr);
                    if matches!(ty, IrTy::F64) {
                        self.code.push(0x9A); // f64.neg
                        IrTy::F64
                    } else if matches!(ty, IrTy::F32) {
                        self.code.push(0x8C); // f32.neg
                        IrTy::F32
                    } else if is_signed_int_ty(&ty)
                        && !crate::backend_common::is_int_literal_expr(expr)
                    {
                        // Trap on `-MIN` at the declared width (SubUnderflow, as C11 srx_sn_tneg_s).
                        let lo = crate::backend_common::int_ty_bounds(&ty).map_or(0, |b| b.0);
                        let tmp = self.alloc_temp(ValType::I64);
                        self.emit_widen_to_i64(&ty);
                        self.emit_local_tee(tmp);
                        self.emit_i64_const(i64::try_from(lo).unwrap_or(i64::MIN));
                        self.code.push(0x51); // i64.eq
                        self.emit_trap_if();
                        self.emit_i64_const(0);
                        self.emit_local_get(tmp);
                        self.free_temp(ValType::I64, tmp);
                        self.code.push(0x7D); // i64.sub
                        self.emit_coerce(&IrTy::I64, &ty);
                        ty
                    } else {
                        let tmp = self.alloc_temp(ValType::I64);
                        self.emit_widen_to_i64(&ty);
                        self.emit_local_set(tmp);
                        self.emit_i64_const(0);
                        self.emit_local_get(tmp);
                        self.free_temp(ValType::I64, tmp);
                        self.code.push(0x7D); // i64.sub
                        IrTy::I64
                    }
                }
            },
            Expr::Borrow { is_mut, target, .. } => {
                if let Some((vname, chain)) = collect_field_chain(target)
                    && let Some(b) = self.lookup(vname)
                    && (self.mod_ctx.is_composite(&b.ty) || matches!(b.ty, IrTy::Ref { .. }))
                {
                    if chain.is_empty() {
                        self.emit_local_get(b.local_idx);
                        return IrTy::Ref {
                            is_mut: *is_mut,
                            inner: Box::new(unwrap_ref_ty(&b.ty)),
                        };
                    }
                    let (_, field_off, field_ty) = self.resolve_field_path(&b.ty, &chain);
                    self.emit_local_get(b.local_idx);
                    if field_off > 0 {
                        self.emit_i32_const(field_off as i32);
                        self.code.push(0x6A); // i32.add
                    }
                    return IrTy::Ref {
                        is_mut: *is_mut,
                        inner: Box::new(field_ty),
                    };
                }
                let ty = self.lower_expr(target);
                let addr = self.alloc_stack_addr(&ty);
                if self.mod_ctx.is_composite(&ty) {
                    let src_l = self.alloc_temp(ValType::I32);
                    self.emit_local_set(src_l);
                    let (sz, _) = self.mod_ctx.layout_of(&ty);
                    self.emit_memcpy(addr, src_l, sz);
                    self.free_temp(ValType::I32, src_l);
                } else {
                    let vt = self.mod_ctx.val_type(&ty).unwrap_or(ValType::I64);
                    let tmp = self.alloc_temp(vt);
                    self.emit_local_set(tmp);
                    self.emit_local_get(addr);
                    self.emit_local_get(tmp);
                    self.emit_store(&ty, 0);
                    self.free_temp(vt, tmp);
                }
                self.emit_local_get(addr);
                IrTy::Ref {
                    is_mut: *is_mut,
                    inner: Box::new(ty),
                }
            }
            Expr::StructLit { name, fields, .. } => {
                let st_ty = IrTy::Named(name.clone());
                let Some(st) = self.mod_ctx.structs.get(name.as_str()).copied() else {
                    for (_, fv) in fields {
                        let t = self.lower_expr(fv);
                        if !matches!(t, IrTy::Unit) {
                            self.code.push(0x1A);
                        }
                    }
                    self.emit_i32_const(0);
                    return st_ty;
                };
                let addr = self.alloc_stack_addr(&st_ty);
                self.emit_memzero(addr, st.size);
                for (idx, (fname, fval)) in fields.iter().enumerate() {
                    if let Some(fd) = st.fields.iter().find(|d| d.name == *fname) {
                        let fty = fd.ty.clone();
                        if self.is_zero_init_expr(fval, &fty)
                            && fields[..idx].iter().all(|(prev, _)| prev != fname)
                        {
                            continue;
                        }
                        let foff = u32::try_from(fd.offset).unwrap_or(0);
                        if self.mod_ctx.is_composite(&fty) {
                            let _ = self.lower_expr_expected(fval, Some(&fty));
                            let src_l = self.alloc_temp(ValType::I32);
                            self.emit_local_set(src_l);
                            let dst_l = self.alloc_temp(ValType::I32);
                            self.emit_local_get(addr);
                            if foff > 0 {
                                self.emit_i32_const(foff as i32);
                                self.code.push(0x6A);
                            }
                            self.emit_local_set(dst_l);
                            let (sz, _) = self.mod_ctx.layout_of(&fty);
                            self.emit_memcpy(dst_l, src_l, sz);
                            self.free_temp(ValType::I32, dst_l);
                            self.free_temp(ValType::I32, src_l);
                        } else {
                            self.emit_local_get(addr);
                            let vty = self.lower_expr_expected(fval, Some(&fty));
                            self.emit_coerce(&vty, &fty);
                            self.emit_store(&fty, foff);
                        }
                    }
                }
                self.emit_local_get(addr);
                st_ty
            }
            Expr::ArrayLit(elems, _) => {
                let elem_ty = match expected_ty {
                    Some(IrTy::Array(inner, _)) => inner.as_ref().clone(),
                    _ => elems.first().map_or(IrTy::U64, |e| self.infer_expr_ty(e)),
                };
                let arr_ty = IrTy::Array(Box::new(elem_ty.clone()), elems.len());
                let (arr_sz, _) = self.mod_ctx.layout_of(&arr_ty);
                let (elem_sz, _) = self.mod_ctx.layout_of(&elem_ty);
                if arr_sz >= 8
                    && let Some(raw) = self.try_const_scalar_array_bytes(&elem_ty, elems)
                    && raw.len() == arr_sz
                    && let Some(data_off) = self.mod_ctx.intern_rodata(&raw)
                    && let Ok(data_off_i32) = i32::try_from(data_off)
                {
                    let addr = self.alloc_stack_addr(&arr_ty);
                    let src_l = self.alloc_temp(ValType::I32);
                    self.emit_i32_const(data_off_i32);
                    self.emit_local_set(src_l);
                    self.emit_memcpy(addr, src_l, arr_sz);
                    self.free_temp(ValType::I32, src_l);
                    self.emit_local_get(addr);
                    return arr_ty;
                }
                let addr = self.alloc_stack_addr(&arr_ty);
                if self.mod_ctx.is_composite(&elem_ty) {
                    self.emit_memzero(addr, arr_sz);
                }
                for (i, e) in elems.iter().enumerate() {
                    let off = u32::try_from(i.saturating_mul(elem_sz)).unwrap_or(0);
                    if self.mod_ctx.is_composite(&elem_ty) {
                        if self.is_zero_init_expr(e, &elem_ty) {
                            continue;
                        }
                        let _ = self.lower_expr_expected(e, Some(&elem_ty));
                        let src_l = self.alloc_temp(ValType::I32);
                        self.emit_local_set(src_l);
                        let dst_l = self.alloc_temp(ValType::I32);
                        self.emit_local_get(addr);
                        if off > 0 {
                            self.emit_i32_const(off as i32);
                            self.code.push(0x6A);
                        }
                        self.emit_local_set(dst_l);
                        self.emit_memcpy(dst_l, src_l, elem_sz);
                        self.free_temp(ValType::I32, dst_l);
                        self.free_temp(ValType::I32, src_l);
                    } else {
                        self.emit_local_get(addr);
                        let vty = self.lower_expr_expected(e, Some(&elem_ty));
                        self.emit_coerce(&vty, &elem_ty);
                        self.emit_store(&elem_ty, off);
                    }
                }
                self.emit_local_get(addr);
                arr_ty
            }
            Expr::ArrayRepeat {
                value, len, span, ..
            } => {
                let elem_ty = match expected_ty {
                    Some(IrTy::Array(inner, _)) => inner.as_ref().clone(),
                    _ => self.infer_expr_ty(value),
                };
                let arr_ty = IrTy::Array(Box::new(elem_ty.clone()), *len);
                let (arr_sz, _) = self.mod_ctx.layout_of(&arr_ty);
                let (elem_sz, _) = self.mod_ctx.layout_of(&elem_ty);
                let Ok(arr_sz_i32) = i32::try_from(arr_sz) else {
                    self.errors.push(Diagnostic {
                        code: crate::catalog::DIAG_WASM_ARRAY_TOO_LARGE.to_owned(),
                        file: self.file_path.to_owned(),
                        span: *span,
                        fn_name: self.fn_name.to_owned(),
                        message: format!(
                            "Array repeat of {len} elements needs {arr_sz} bytes, which exceeds the wasm32 limit of {} bytes.",
                            i32::MAX
                        ),
                        fix_kind: FixKind::Mechanical,
                        delta: String::new(),
                    });
                    self.emit_i32_const(0);
                    return arr_ty;
                };
                let addr = self.alloc_stack_addr(&arr_ty);
                if !matches!(value.as_ref(), Expr::Int(0, _) | Expr::Bool(false, _))
                    && !self.mod_ctx.is_composite(&elem_ty)
                    && self.mod_ctx.val_type(&elem_ty) == Some(ValType::I32)
                    && elem_sz == 4
                    && *len >= 4
                {
                    self.emit_local_get(addr);
                    let vty = self.lower_expr_expected(value, Some(&elem_ty));
                    self.emit_coerce(&vty, &elem_ty);
                    self.emit_i32_const(arr_sz_i32);
                    let h = self.mod_ctx.register_helper(WasmHelper::MemFillI32);
                    self.emit_call(h);
                    self.emit_local_get(addr);
                    return arr_ty;
                }
                self.emit_memzero(addr, arr_sz);
                if !matches!(value.as_ref(), Expr::Int(0, _) | Expr::Bool(false, _)) {
                    let vty = self.lower_expr_expected(value, Some(&elem_ty));
                    if self.mod_ctx.is_composite(&elem_ty) {
                        let src_l = self.alloc_temp(ValType::I32);
                        self.emit_local_set(src_l);
                        if *len >= 16 && elem_sz > 0 {
                            // Runtime loop: one cursor local, code size independent of `len`.
                            let dst_l = self.alloc_temp(ValType::I32);
                            let end_l = self.alloc_temp(ValType::I32);
                            self.emit_local_get(addr);
                            self.emit_local_set(dst_l);
                            self.emit_local_get(addr);
                            self.emit_i32_const(arr_sz_i32);
                            self.code.push(0x6A); // i32.add
                            self.emit_local_set(end_l);
                            self.code.push(0x03); // loop
                            self.code.push(0x40); // void
                            self.emit_memcpy(dst_l, src_l, elem_sz);
                            self.emit_local_get(dst_l);
                            self.emit_i32_const(i32::try_from(elem_sz).unwrap_or(arr_sz_i32));
                            self.code.push(0x6A); // i32.add
                            self.emit_local_tee(dst_l);
                            self.emit_local_get(end_l);
                            self.code.push(0x49); // i32.lt_u
                            self.code.push(0x0D); // br_if
                            self.code.push(0x00); // depth 0
                            self.code.push(0x0B); // end
                            self.free_temp(ValType::I32, end_l);
                            self.free_temp(ValType::I32, dst_l);
                        } else {
                            for i in 0..*len {
                                let off = u32::try_from(i.saturating_mul(elem_sz)).unwrap_or(0);
                                let dst_l = self.alloc_temp(ValType::I32);
                                self.emit_local_get(addr);
                                if off > 0 {
                                    self.emit_i32_const(off as i32);
                                    self.code.push(0x6A);
                                }
                                self.emit_local_set(dst_l);
                                self.emit_memcpy(dst_l, src_l, elem_sz);
                                self.free_temp(ValType::I32, dst_l);
                            }
                        }
                        self.free_temp(ValType::I32, src_l);
                    } else {
                        self.emit_coerce(&vty, &elem_ty);
                        let vt = self.mod_ctx.val_type(&elem_ty).unwrap_or(ValType::I64);
                        let val_l = self.alloc_temp(vt);
                        self.emit_local_set(val_l);
                        if *len >= 16 && elem_sz > 0 {
                            let idx_l = self.alloc_temp(ValType::I32);
                            self.emit_i32_const(0);
                            self.emit_local_set(idx_l);
                            self.code.push(0x03); // loop
                            self.code.push(0x40); // void
                            self.emit_local_get(addr);
                            self.emit_local_get(idx_l);
                            self.code.push(0x6A); // i32.add
                            self.emit_local_get(val_l);
                            self.emit_store(&elem_ty, 0);
                            self.emit_local_get(idx_l);
                            self.emit_i32_const(i32::try_from(elem_sz).unwrap_or(0));
                            self.code.push(0x6A); // i32.add
                            self.emit_local_tee(idx_l);
                            self.emit_i32_const(arr_sz_i32);
                            self.code.push(0x49); // i32.lt_u
                            self.code.push(0x0D); // br_if
                            self.code.push(0x00); // depth 0
                            self.code.push(0x0B); // end
                            self.free_temp(ValType::I32, idx_l);
                        } else {
                            for i in 0..*len {
                                let off = u32::try_from(i.saturating_mul(elem_sz)).unwrap_or(0);
                                self.emit_local_get(addr);
                                self.emit_local_get(val_l);
                                self.emit_store(&elem_ty, off);
                            }
                        }
                        self.free_temp(vt, val_l);
                    }
                }
                self.emit_local_get(addr);
                arr_ty
            }
            Expr::Field { target, name, .. } => {
                let tgt_ty = self.lower_expr(target);
                let mut base_ty = tgt_ty;
                while let IrTy::Ref { inner, .. } = base_ty {
                    base_ty = *inner;
                }
                match base_ty {
                    IrTy::Named(sn) => {
                        if let Some(st) = self.mod_ctx.structs.get(sn.as_str())
                            && let Some(fd) = st.fields.iter().find(|d| d.name == *name)
                        {
                            let foff = u32::try_from(fd.offset).unwrap_or(0);
                            let fty = fd.ty.clone();
                            self.emit_load(&fty, foff);
                            return fty;
                        }
                        self.emit_load(&IrTy::U64, 0);
                        IrTy::U64
                    }
                    IrTy::Option(_) if name == "is_some" => {
                        self.emit_load(&IrTy::Bool, 0);
                        IrTy::Bool
                    }
                    IrTy::Result(_, _) if name == "is_ok" => {
                        self.emit_load(&IrTy::Bool, 0);
                        IrTy::Bool
                    }
                    _ => {
                        self.code.push(0x1A);
                        self.emit_i64_const(0);
                        IrTy::U64
                    }
                }
            }
            Expr::Index { target, index, .. } => {
                if let Some((base, chain)) = collect_field_chain(target)
                    && !chain.is_empty()
                    && let Some(b) = self.lookup(base)
                    && (self.mod_ctx.is_composite(&b.ty) || matches!(b.ty, IrTy::Ref { .. }))
                {
                    let (_, field_off, arr_ty) = self.resolve_field_path(&b.ty, &chain);
                    if let IrTy::Array(inner, arr_len) = arr_ty
                        && !self.mod_ctx.is_composite(&inner)
                    {
                        let (elem_sz, _) = self.mod_ctx.layout_of(&inner);
                        if let Some(ci) = self.const_index_in_bounds(index, arr_len)
                            && let Some(total_off) = ci
                                .checked_mul(elem_sz)
                                .and_then(|o| u32::try_from(o).ok())
                                .and_then(|o| field_off.checked_add(o))
                            && i32::try_from(total_off).is_ok()
                        {
                            self.emit_local_get(b.local_idx);
                            self.emit_load(&inner, total_off);
                            return *inner;
                        }
                        self.emit_local_get(b.local_idx);
                        self.emit_checked_index_load_i32(
                            index, arr_len, elem_sz, &inner, field_off,
                        );
                        return *inner;
                    }
                }
                let tgt_ty = self.lower_expr(target);
                let base_ty = unwrap_ref_ty(&tgt_ty);
                let (elem_ty, arr_len) = match base_ty {
                    IrTy::Array(inner, alen) => (*inner, alen),
                    _ => (IrTy::U8, 0),
                };
                let (elem_sz, _) = self.mod_ctx.layout_of(&elem_ty);
                if let Some(ci) = self.const_index_in_bounds(index, arr_len)
                    && let Some(off) = ci.checked_mul(elem_sz).and_then(|b| u32::try_from(b).ok())
                    && i32::try_from(off).is_ok()
                {
                    self.emit_load(&elem_ty, off);
                    return elem_ty;
                }
                self.emit_checked_index_load_i32(index, arr_len, elem_sz, &elem_ty, 0);
                elem_ty
            }
            Expr::Call { callee, args, .. } => self.lower_call(callee, args, expected_ty),
            Expr::MethodCall {
                receiver,
                method,
                args,
                ..
            } => {
                let rty = self.lower_expr(receiver);
                match (rty, method.as_str()) {
                    (IrTy::Handle(_), "index") => {
                        self.code.push(0xA7); // i32.wrap_i64
                        IrTy::U32
                    }
                    (IrTy::Handle(_), "generation") => {
                        self.emit_i64_const(32);
                        self.code.push(0x88); // i64.shr_u
                        self.code.push(0xA7); // i32.wrap_i64
                        IrTy::U32
                    }
                    (IrTy::Handle(_), "is_valid") => {
                        self.emit_i64_const(32);
                        self.code.push(0x88); // i64.shr_u
                        self.emit_i64_const(0);
                        self.code.push(0x52); // i64.ne
                        IrTy::Bool
                    }
                    (IrTy::Array(_, len), "len") => {
                        self.code.push(0x1A); // drop ptr
                        self.emit_i64_const(len as i64);
                        IrTy::U64
                    }
                    _ => {
                        self.code.push(0x1A);
                        for a in args {
                            let t = self.lower_expr(a);
                            if !matches!(t, IrTy::Unit) {
                                self.code.push(0x1A);
                            }
                        }
                        self.emit_i64_const(0);
                        IrTy::U64
                    }
                }
            }
            Expr::Try(inner, _) => {
                let ity = self.lower_expr(inner);
                match ity {
                    IrTy::Option(ok_ty) => {
                        let ptr_l = self.alloc_temp(ValType::I32);
                        self.emit_local_set(ptr_l);
                        self.emit_local_get(ptr_l);
                        self.emit_load(&IrTy::Bool, 0);
                        self.code.push(0x45); // i32.eqz
                        self.code.push(0x04); // if void
                        self.code.push(0x40);
                        self.label_depth += 1;
                        if matches!(self.ret_ty, IrTy::Option(_)) {
                            let ret_t = self.ret_ty.clone();
                            let err_addr = self.alloc_stack_addr(&ret_t);
                            let (sz, _) = self.mod_ctx.layout_of(&ret_t);
                            self.emit_memzero(err_addr, sz);
                            self.emit_local_get(err_addr);
                            self.emit_return_from_stack(&ret_t);
                        } else {
                            self.code.push(0x00); // unreachable
                        }
                        self.code.push(0x0B); // end
                        self.label_depth -= 1;
                        let out = if matches!(ok_ty.as_ref(), IrTy::Unit) {
                            IrTy::Unit
                        } else {
                            let (_, align) = self.mod_ctx.layout_of(&ok_ty);
                            let voff = u32::try_from(align_up(1, align)).unwrap_or(1);
                            self.emit_local_get(ptr_l);
                            self.emit_load(&ok_ty, voff);
                            (*ok_ty).clone()
                        };
                        self.free_temp(ValType::I32, ptr_l);
                        out
                    }
                    IrTy::Result(ok_ty, err_ty) => {
                        let ptr_l = self.alloc_temp(ValType::I32);
                        self.emit_local_set(ptr_l);
                        let (_, oal) = self.mod_ctx.layout_of(&ok_ty);
                        let (_, eal) = self.mod_ctx.layout_of(&err_ty);
                        let u_align = oal.max(eal).max(1);
                        let data_off = u32::try_from(align_up(1, u_align)).unwrap_or(1);
                        self.emit_local_get(ptr_l);
                        self.emit_load(&IrTy::Bool, 0);
                        self.code.push(0x45); // i32.eqz
                        self.code.push(0x04); // if void
                        self.code.push(0x40);
                        self.label_depth += 1;
                        if let IrTy::Result(_, ret_err) = self.ret_ty.clone() {
                            let ret_t = self.ret_ty.clone();
                            let err_addr = self.alloc_stack_addr(&ret_t);
                            let (sz, _) = self.mod_ctx.layout_of(&ret_t);
                            self.emit_memzero(err_addr, sz);
                            if !matches!(err_ty.as_ref(), IrTy::Unit)
                                && !matches!(ret_err.as_ref(), IrTy::Unit)
                            {
                                let (_, roal) = match &ret_t {
                                    IrTy::Result(ro, _) => self.mod_ctx.layout_of(ro),
                                    _ => (0, 1),
                                };
                                let (_, real) = self.mod_ctx.layout_of(&ret_err);
                                let r_off =
                                    u32::try_from(align_up(1, roal.max(real).max(1))).unwrap_or(1);
                                self.emit_local_get(err_addr);
                                self.emit_local_get(ptr_l);
                                self.emit_load(&err_ty, data_off);
                                self.emit_coerce(&err_ty, &ret_err);
                                self.emit_store(&ret_err, r_off);
                            }
                            self.emit_local_get(err_addr);
                            self.emit_return_from_stack(&ret_t);
                        } else {
                            self.code.push(0x00); // unreachable
                        }
                        self.code.push(0x0B); // end
                        self.label_depth -= 1;
                        let out = if matches!(ok_ty.as_ref(), IrTy::Unit) {
                            IrTy::Unit
                        } else {
                            self.emit_local_get(ptr_l);
                            self.emit_load(&ok_ty, data_off);
                            (*ok_ty).clone()
                        };
                        self.free_temp(ValType::I32, ptr_l);
                        out
                    }
                    other => {
                        self.errors.push(Diagnostic {
                            code: crate::catalog::DIAG_WASM_BAD_TRY.to_owned(),
                            file: self.file_path.to_owned(),
                            span: Span::single(1, 1),
                            fn_name: self.fn_name.to_owned(),
                            message: format!(
                                "Cannot apply '?' to type {other:?} in wasm32 backend."
                            ),
                            fix_kind: FixKind::Mechanical,
                            delta: String::new(),
                        });
                        IrTy::U64
                    }
                }
            }
            Expr::If {
                cond,
                then_body,
                else_body,
                ..
            } => {
                let res_ty = expected_ty
                    .filter(|e| !matches!(e, IrTy::Unit))
                    .cloned()
                    .unwrap_or_else(|| self.infer_expr_ty(expr));
                let has_val = !matches!(res_ty, IrTy::Unit) && !else_body.is_empty();
                let res_vt = if has_val {
                    self.mod_ctx.val_type(&res_ty)
                } else {
                    None
                };
                let cty = self.lower_expr(cond);
                self.emit_coerce(&cty, &IrTy::Bool);
                self.code.push(0x04); // if
                self.code.push(res_vt.map_or(0x40, ValType::byte));
                self.label_depth += 1;
                self.scopes.push(BTreeMap::new());
                let t_got = self.lower_stmts(
                    then_body,
                    has_val,
                    if has_val { Some(&res_ty) } else { None },
                );
                self.scopes.pop();
                if has_val {
                    if let Some(got) = t_got {
                        self.emit_coerce(&got, &res_ty);
                    } else {
                        self.emit_zero_value(&res_ty);
                    }
                }
                if !else_body.is_empty() {
                    self.code.push(0x05); // else
                    self.scopes.push(BTreeMap::new());
                    let e_got = self.lower_stmts(
                        else_body,
                        has_val,
                        if has_val { Some(&res_ty) } else { None },
                    );
                    self.scopes.pop();
                    if has_val {
                        if let Some(got) = e_got {
                            self.emit_coerce(&got, &res_ty);
                        } else {
                            self.emit_zero_value(&res_ty);
                        }
                    }
                }
                self.code.push(0x0B); // end
                self.label_depth -= 1;
                if has_val { res_ty } else { IrTy::Unit }
            }
            Expr::Loop { body, .. } => {
                self.code.push(0x02); // block void
                self.code.push(0x40);
                self.code.push(0x03); // loop void
                self.code.push(0x40);
                let outer_depth = self.label_depth;
                self.label_depth += 2;
                self.loop_stack.push(LoopFrame {
                    break_depth: outer_depth,
                    continue_depth: outer_depth + 1,
                });
                self.scopes.push(BTreeMap::new());
                let _ = self.lower_stmts(body, false, None);
                self.scopes.pop();
                self.emit_br(0);
                self.loop_stack.pop();
                self.label_depth -= 2;
                self.code.push(0x0B);
                self.code.push(0x0B);
                IrTy::Unit
            }
            Expr::Match {
                scrutinee, arms, ..
            } => {
                let ref_scrutinee_mut = match scrutinee.as_ref() {
                    Expr::Ident(vname, _) => self.lookup(vname).and_then(|b| match &b.ty {
                        IrTy::Ref { is_mut, inner }
                            if matches!(
                                inner.as_ref(),
                                IrTy::Named(en_name)
                                    if self.mod_ctx.tagged_enums.contains_key(en_name.as_str())
                            ) =>
                        {
                            Some(*is_mut)
                        }
                        _ => None,
                    }),
                    _ => None,
                };
                let s_ty_raw = self.lower_expr(scrutinee);
                let (s_ty, scr_ref_mut) = match s_ty_raw {
                    IrTy::Ref { is_mut, inner }
                        if matches!(
                            inner.as_ref(),
                            IrTy::Named(en_name)
                                if self.mod_ctx.tagged_enums.contains_key(en_name.as_str())
                        ) =>
                    {
                        (*inner, Some(is_mut))
                    }
                    other => (other, ref_scrutinee_mut),
                };
                let res_ty = expected_ty
                    .filter(|e| !matches!(e, IrTy::Unit))
                    .cloned()
                    .unwrap_or_else(|| self.infer_expr_ty(expr));
                let has_val = !matches!(res_ty, IrTy::Unit);
                let res_vt = self.mod_ctx.val_type(&res_ty).unwrap_or(ValType::I64);
                let res_l = if has_val {
                    let l = self.alloc_temp(res_vt);
                    self.emit_zero_value(&res_ty);
                    self.emit_local_set(l);
                    Some(l)
                } else {
                    None
                };

                // Keep scrutinee in a pooled temporary local.
                let s_vt = self.mod_ctx.val_type(&s_ty).unwrap_or(ValType::I32);
                let s_l = self.alloc_temp(s_vt);
                self.emit_local_set(s_l);

                // Extract tag local as i32 whenever the scrutinee tag fits in i32.
                let tag_is_i32 = matches!(s_ty, IrTy::Option(_) | IrTy::Result(_, _))
                    || matches!(&s_ty, IrTy::Named(n) if self.mod_ctx.tagged_enums.contains_key(n.as_str()))
                    || s_vt == ValType::I32;
                let tag_vt = if tag_is_i32 {
                    ValType::I32
                } else {
                    ValType::I64
                };
                let tag_l = self.alloc_temp(tag_vt);
                match &s_ty {
                    IrTy::Option(_) | IrTy::Result(_, _) => {
                        self.emit_local_get(s_l);
                        self.emit_load(&IrTy::Bool, 0);
                    }
                    IrTy::Named(en_name)
                        if self.mod_ctx.tagged_enums.contains_key(en_name.as_str()) =>
                    {
                        self.emit_local_get(s_l);
                        self.emit_load(&IrTy::U32, 0);
                    }
                    _ if tag_is_i32 => {
                        self.emit_local_get(s_l);
                    }
                    _ => {
                        self.emit_local_get(s_l);
                        self.emit_widen_to_i64(&s_ty);
                    }
                }
                self.emit_local_set(tag_l);

                // Emit chained if/else-if over arms inside one exit block.
                self.code.push(0x02); // block void ($done)
                self.code.push(0x40);
                let done_depth = self.label_depth;
                self.label_depth += 1;

                for arm in arms {
                    let is_wild = arm.pat == "_";
                    if !is_wild {
                        let pat_val = match &s_ty {
                            IrTy::Option(_) if arm.pat == "Some" => Some(1i64),
                            IrTy::Option(_) if arm.pat == "None" => Some(0i64),
                            IrTy::Result(_, _) if arm.pat == "Ok" => Some(1i64),
                            IrTy::Result(_, _) if arm.pat == "Err" => Some(0i64),
                            IrTy::Named(en_name) => self
                                .mod_ctx
                                .enums
                                .get(en_name.as_str())
                                .and_then(|en| en.variants.iter().position(|v| v.name == arm.pat))
                                .map(|i| i as i64),
                            _ if arm.pat == "true" => Some(1i64),
                            _ if arm.pat == "false" => Some(0i64),
                            _ => arm
                                .pat
                                .parse::<i64>()
                                .ok()
                                .or_else(|| arm.pat.parse::<u64>().ok().map(|v| v as i64))
                                .or_else(|| {
                                    self.mod_ctx
                                        .unit_variant_tags
                                        .get(arm.pat.as_str())
                                        .map(|&t| i64::from(t))
                                })
                                .or_else(|| {
                                    self.mod_ctx
                                        .tagged_variants
                                        .get(arm.pat.as_str())
                                        .map(|&(_, t)| i64::from(t))
                                }),
                        };
                        let Some(pv) = pat_val else {
                            continue;
                        };
                        self.emit_local_get(tag_l);
                        if tag_is_i32 {
                            if pv == 0 {
                                self.code.push(0x45); // i32.eqz
                            } else {
                                self.emit_i32_const(pv as i32);
                                self.code.push(0x46); // i32.eq
                            }
                        } else if pv == 0 {
                            self.code.push(0x50); // i64.eqz
                        } else {
                            self.emit_i64_const(pv);
                            self.code.push(0x51); // i64.eq
                        }
                        self.code.push(0x04); // if void
                        self.code.push(0x40);
                        self.label_depth += 1;
                    }
                    self.scopes.push(BTreeMap::new());
                    let mut arm_temp: Option<(ValType, u32)> = None;
                    if let Some(bname) = &arm.binding {
                        match &s_ty {
                            IrTy::Option(inner)
                                if arm.pat == "Some" && !matches!(inner.as_ref(), IrTy::Unit) =>
                            {
                                let (_, al) = self.mod_ctx.layout_of(inner);
                                let off = u32::try_from(align_up(1, al)).unwrap_or(1);
                                self.emit_local_get(s_l);
                                self.emit_load(inner, off);
                                let vt = self.mod_ctx.val_type(inner).unwrap_or(ValType::I64);
                                let bl = self.alloc_temp(vt);
                                self.emit_local_set(bl);
                                self.bind_local(bname, bl, inner.as_ref().clone());
                                arm_temp = Some((vt, bl));
                            }
                            IrTy::Result(ok, err) if matches!(arm.pat.as_str(), "Ok" | "Err") => {
                                let fty = if arm.pat == "Ok" {
                                    ok.as_ref()
                                } else {
                                    err.as_ref()
                                };
                                if !matches!(fty, IrTy::Unit) {
                                    let (_, oal) = self.mod_ctx.layout_of(ok);
                                    let (_, eal) = self.mod_ctx.layout_of(err);
                                    let off = u32::try_from(align_up(1, oal.max(eal).max(1)))
                                        .unwrap_or(1);
                                    self.emit_local_get(s_l);
                                    self.emit_load(fty, off);
                                    let vt = self.mod_ctx.val_type(fty).unwrap_or(ValType::I64);
                                    let bl = self.alloc_temp(vt);
                                    self.emit_local_set(bl);
                                    self.bind_local(bname, bl, fty.clone());
                                    arm_temp = Some((vt, bl));
                                }
                            }
                            IrTy::Named(en_name) => {
                                if let Some(en) =
                                    self.mod_ctx.tagged_enums.get(en_name.as_str()).copied()
                                    && let Some(var) =
                                        en.variants.iter().find(|v| v.name == arm.pat)
                                    && let Some(pty) = var.payload.clone()
                                    && !matches!(pty, IrTy::Unit)
                                {
                                    let off = u32::try_from(en.data_offset).unwrap_or(4);
                                    if let Some(is_mut) = scr_ref_mut {
                                        self.emit_local_get(s_l);
                                        if off > 0 {
                                            self.emit_i32_const(off as i32);
                                            self.code.push(0x6A); // i32.add
                                        }
                                        let bl = self.alloc_temp(ValType::I32);
                                        self.emit_local_set(bl);
                                        self.bind_local(
                                            bname,
                                            bl,
                                            IrTy::Ref {
                                                is_mut,
                                                inner: Box::new(pty),
                                            },
                                        );
                                        arm_temp = Some((ValType::I32, bl));
                                    } else {
                                        self.emit_local_get(s_l);
                                        self.emit_load(&pty, off);
                                        let vt =
                                            self.mod_ctx.val_type(&pty).unwrap_or(ValType::I64);
                                        let bl = self.alloc_temp(vt);
                                        self.emit_local_set(bl);
                                        self.bind_local(bname, bl, pty);
                                        arm_temp = Some((vt, bl));
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                    let aty = self
                        .lower_expr_expected(&arm.expr, if has_val { Some(&res_ty) } else { None });
                    self.scopes.pop();
                    if let Some((bvt, bl)) = arm_temp {
                        self.free_temp(bvt, bl);
                    }
                    if let Some(rl) = res_l {
                        if !matches!(aty, IrTy::Unit) {
                            self.emit_coerce(&aty, &res_ty);
                            self.emit_local_set(rl);
                        }
                    } else if !matches!(aty, IrTy::Unit) {
                        self.code.push(0x1A);
                    }
                    let rel = self.label_depth - 1 - done_depth;
                    self.emit_br(rel);
                    if !is_wild {
                        self.code.push(0x0B); // end if
                        self.label_depth -= 1;
                    } else {
                        break;
                    }
                }
                self.code.push(0x0B); // end block
                self.label_depth -= 1;
                self.free_temp(tag_vt, tag_l);
                self.free_temp(s_vt, s_l);
                if let Some(rl) = res_l {
                    self.emit_local_get(rl);
                    self.free_temp(res_vt, rl);
                    res_ty
                } else {
                    IrTy::Unit
                }
            }
        }
    }

    /// Lowers `wrap_*`, `as_*_wrap`, `try_*`, `as_f32`, and `as_f64` (`specs/sn.md`, Integer Semantics).
    fn lower_int_builtin(&mut self, b: &crate::backend_common::IntBuiltin, args: &[Expr]) -> IrTy {
        use crate::backend_common::IntBuiltin;
        match (b, args) {
            (IntBuiltin::Wrap(op), [l, r]) => self.lower_int_arith(*op, l, r, true, false),
            (IntBuiltin::AsFloat(t), [x]) => {
                let xt = self.lower_expr(x);
                self.emit_coerce(&xt, t);
                t.clone()
            }
            (IntBuiltin::AsWrap(t), [x]) => {
                let xt = self.lower_expr(x);
                self.emit_widen_to_i64(&xt);
                let bits = shift_bit_width(t);
                if bits < 64 {
                    if is_signed_int_ty(t) {
                        let sh = i64::from(64 - bits);
                        self.emit_i64_const(sh);
                        self.code.push(0x86); // i64.shl
                        self.emit_i64_const(sh);
                        self.code.push(0x87); // i64.shr_s
                    } else {
                        let hi = crate::backend_common::int_ty_bounds(t).map_or(0, |b| b.1);
                        self.emit_i64_const(i64::try_from(hi).unwrap_or(i64::MAX));
                        self.code.push(0x83); // i64.and
                    }
                }
                let from = if is_signed_int_ty(t) {
                    IrTy::I64
                } else {
                    IrTy::U64
                };
                self.emit_coerce(&from, t);
                t.clone()
            }
            (IntBuiltin::Try(t), [x]) => {
                let xt = self.lower_expr(x);
                self.emit_widen_to_i64(&xt);
                let x64 = self.alloc_temp(ValType::I64);
                self.emit_local_set(x64);
                let opt_ty = IrTy::Option(Box::new(t.clone()));
                let (sz, _) = self.mod_ctx.layout_of(&opt_ty);
                let addr = self.alloc_stack_addr(&opt_ty);
                self.emit_memzero(addr, sz);
                let (lo, hi) = crate::backend_common::int_ty_bounds(t).unwrap_or((0, 0));
                if is_signed_int_ty(&xt) {
                    let mut terms = 0;
                    if lo > i128::from(i64::MIN) {
                        self.emit_local_get(x64);
                        self.emit_i64_const(i64::try_from(lo).unwrap_or(i64::MIN));
                        self.code.push(0x59); // i64.ge_s
                        terms += 1;
                    }
                    if hi < i128::from(i64::MAX) {
                        self.emit_local_get(x64);
                        self.emit_i64_const(i64::try_from(hi).unwrap_or(i64::MAX));
                        self.code.push(0x57); // i64.le_s
                        terms += 1;
                    }
                    match terms {
                        0 => self.emit_i32_const(1),
                        2 => self.code.push(0x71), // i32.and
                        _ => {}
                    }
                } else if hi < i128::from(u64::MAX) {
                    self.emit_local_get(x64);
                    self.emit_i64_const(u64::try_from(hi).unwrap_or(0) as i64);
                    self.code.push(0x58); // i64.le_u
                } else {
                    self.emit_i32_const(1);
                }
                self.code.push(0x04); // if void
                self.code.push(0x40);
                self.emit_local_get(addr);
                self.emit_i32_const(1);
                self.emit_store(&IrTy::Bool, 0);
                let (_, al) = self.mod_ctx.layout_of(t);
                let voff = u32::try_from(align_up(1, al)).unwrap_or(1);
                self.emit_local_get(addr);
                self.emit_local_get(x64);
                let from = if is_signed_int_ty(&xt) {
                    IrTy::I64
                } else {
                    IrTy::U64
                };
                self.emit_coerce(&from, t);
                self.emit_store(t, voff);
                self.code.push(0x0B); // end
                self.free_temp(ValType::I64, x64);
                self.emit_local_get(addr);
                opt_ty
            }
            _ => {
                self.emit_i64_const(0);
                IrTy::U64
            }
        }
    }

    fn lower_call(&mut self, callee: &str, args: &[Expr], expected_ty: Option<&IrTy>) -> IrTy {
        if (callee == "handle_new" || callee == "Handle::new") && args.len() == 2 {
            let it = self.lower_expr(&args[0]);
            self.emit_coerce(&it, &IrTy::U32);
            self.code.push(0xAD); // i64.extend_i32_u
            let idx_l = self.alloc_temp(ValType::I64);
            self.emit_local_set(idx_l);
            let gt = self.lower_expr(&args[1]);
            self.emit_coerce(&gt, &IrTy::U32);
            self.code.push(0xAD); // i64.extend_i32_u
            self.emit_i64_const(32);
            self.code.push(0x86); // i64.shl
            self.emit_local_get(idx_l);
            self.free_temp(ValType::I64, idx_l);
            self.code.push(0x84); // i64.or
            return match expected_ty {
                Some(IrTy::Handle(inner)) => IrTy::Handle(inner.clone()),
                _ => IrTy::Handle(Box::new(IrTy::U64)),
            };
        }
        if !self.mod_ctx.functions.contains_key(callee)
            && !self.mod_ctx.externs.contains_key(callee)
            && let Some(b) = crate::backend_common::int_builtin(callee)
            && args.len() == b.arity()
        {
            return self.lower_int_builtin(&b, args);
        }
        if callee == "ct_eq" && args.len() == 2 {
            let t0 = self.lower_expr(&args[0]);
            self.emit_widen_to_i64(&t0);
            let l0 = self.alloc_temp(ValType::I64);
            self.emit_local_set(l0);
            let t1 = self.lower_expr(&args[1]);
            self.emit_widen_to_i64(&t1);
            let l1 = self.alloc_temp(ValType::I64);
            self.emit_local_set(l1);
            self.emit_local_get(l0);
            self.emit_local_get(l1);
            self.free_temp(ValType::I64, l1);
            self.free_temp(ValType::I64, l0);
            if let Some(&idx) = self.mod_ctx.fn_indices.get("srx_sn_ct_eq") {
                self.emit_call(idx);
            } else {
                self.code.push(0x51); // i64.eq fallback unreachable in practice
            }
            return IrTy::Bool;
        }
        if callee == "Some" && args.len() == 1 {
            let inner_exp = match expected_ty {
                Some(IrTy::Option(t)) => Some(t.as_ref().clone()),
                _ => None,
            };
            let vty = self.lower_expr_expected(&args[0], inner_exp.as_ref());
            let opt_inner = inner_exp.unwrap_or_else(|| vty.clone());
            let opt_ty = IrTy::Option(Box::new(opt_inner.clone()));
            let (sz, _) = self.mod_ctx.layout_of(&opt_ty);
            let addr = self.alloc_stack_addr(&opt_ty);
            if !matches!(opt_inner, IrTy::Unit) {
                let (_, al) = self.mod_ctx.layout_of(&opt_inner);
                let voff = u32::try_from(align_up(1, al)).unwrap_or(1);
                if self.mod_ctx.is_composite(&opt_inner) {
                    let src_l = self.alloc_temp(ValType::I32);
                    self.emit_local_set(src_l);
                    self.emit_memzero(addr, sz);
                    let dst_l = self.alloc_temp(ValType::I32);
                    self.emit_local_get(addr);
                    self.emit_i32_const(voff as i32);
                    self.code.push(0x6A);
                    self.emit_local_set(dst_l);
                    let (isz, _) = self.mod_ctx.layout_of(&opt_inner);
                    self.emit_memcpy(dst_l, src_l, isz);
                    self.free_temp(ValType::I32, dst_l);
                    self.free_temp(ValType::I32, src_l);
                } else {
                    self.emit_coerce(&vty, &opt_inner);
                    let vt = self.mod_ctx.val_type(&opt_inner).unwrap_or(ValType::I64);
                    let val_l = self.alloc_temp(vt);
                    self.emit_local_set(val_l);
                    self.emit_memzero(addr, sz);
                    self.emit_local_get(addr);
                    self.emit_local_get(val_l);
                    self.free_temp(vt, val_l);
                    self.emit_store(&opt_inner, voff);
                }
            } else {
                self.emit_memzero(addr, sz);
            }
            self.emit_local_get(addr);
            self.emit_i32_const(1);
            self.emit_store(&IrTy::Bool, 0);
            self.emit_local_get(addr);
            return opt_ty;
        }
        if (callee == "Ok" || callee == "Err") && args.len() == 1 {
            let is_ok = callee == "Ok";
            let (ok_ty, err_ty) = match expected_ty {
                Some(IrTy::Result(ok, err)) => (ok.as_ref().clone(), err.as_ref().clone()),
                _ if is_ok => (self.infer_expr_ty(&args[0]), IrTy::U32),
                _ => (IrTy::U64, self.infer_expr_ty(&args[0])),
            };
            let res_ty = IrTy::Result(Box::new(ok_ty.clone()), Box::new(err_ty.clone()));
            let payload_ty = if is_ok { &ok_ty } else { &err_ty };
            let (sz, _) = self.mod_ctx.layout_of(&res_ty);
            let (_, oal) = self.mod_ctx.layout_of(&ok_ty);
            let (_, eal) = self.mod_ctx.layout_of(&err_ty);
            let voff = u32::try_from(align_up(1, oal.max(eal).max(1))).unwrap_or(1);
            let addr = self.alloc_stack_addr(&res_ty);
            let vty = self.lower_expr_expected(&args[0], Some(payload_ty));
            if !matches!(payload_ty, IrTy::Unit) {
                if self.mod_ctx.is_composite(payload_ty) {
                    let src_l = self.alloc_temp(ValType::I32);
                    self.emit_local_set(src_l);
                    self.emit_memzero(addr, sz);
                    let dst_l = self.alloc_temp(ValType::I32);
                    self.emit_local_get(addr);
                    self.emit_i32_const(voff as i32);
                    self.code.push(0x6A);
                    self.emit_local_set(dst_l);
                    let (psz, _) = self.mod_ctx.layout_of(payload_ty);
                    self.emit_memcpy(dst_l, src_l, psz);
                    self.free_temp(ValType::I32, dst_l);
                    self.free_temp(ValType::I32, src_l);
                } else {
                    self.emit_coerce(&vty, payload_ty);
                    let vt = self.mod_ctx.val_type(payload_ty).unwrap_or(ValType::I64);
                    let val_l = self.alloc_temp(vt);
                    self.emit_local_set(val_l);
                    self.emit_memzero(addr, sz);
                    self.emit_local_get(addr);
                    self.emit_local_get(val_l);
                    self.free_temp(vt, val_l);
                    self.emit_store(payload_ty, voff);
                }
            } else {
                self.emit_memzero(addr, sz);
            }
            self.emit_local_get(addr);
            self.emit_i32_const(if is_ok { 1 } else { 0 });
            self.emit_store(&IrTy::Bool, 0);
            self.emit_local_get(addr);
            return res_ty;
        }
        let tagged = self
            .expected_variant(callee, expected_ty)
            .filter(|(en, _)| en.has_payloads)
            .or_else(|| self.mod_ctx.tagged_variants.get(callee).copied());
        if let Some((en, tag)) = tagged {
            let en_ty = IrTy::Named(en.name.clone());
            let addr = self.alloc_stack_addr(&en_ty);
            let pty_opt = en
                .variants
                .get(tag as usize)
                .and_then(|v| v.payload.clone());
            let doff = u32::try_from(en.data_offset).unwrap_or(4);
            let esz = en.size;
            if let Some(pty) = pty_opt
                && !matches!(pty, IrTy::Unit)
                && let Some(a0) = args.first()
            {
                let vty = self.lower_expr_expected(a0, Some(&pty));
                if self.mod_ctx.is_composite(&pty) {
                    let src_l = self.alloc_temp(ValType::I32);
                    self.emit_local_set(src_l);
                    self.emit_memzero(addr, esz);
                    let dst_l = self.alloc_temp(ValType::I32);
                    self.emit_local_get(addr);
                    self.emit_i32_const(doff as i32);
                    self.code.push(0x6A);
                    self.emit_local_set(dst_l);
                    let (psz, _) = self.mod_ctx.layout_of(&pty);
                    self.emit_memcpy(dst_l, src_l, psz);
                    self.free_temp(ValType::I32, dst_l);
                    self.free_temp(ValType::I32, src_l);
                } else {
                    self.emit_coerce(&vty, &pty);
                    let vt = self.mod_ctx.val_type(&pty).unwrap_or(ValType::I64);
                    let val_l = self.alloc_temp(vt);
                    self.emit_local_set(val_l);
                    self.emit_memzero(addr, esz);
                    self.emit_local_get(addr);
                    self.emit_local_get(val_l);
                    self.free_temp(vt, val_l);
                    self.emit_store(&pty, doff);
                }
            } else {
                self.emit_memzero(addr, esz);
            }
            self.emit_local_get(addr);
            self.emit_i32_const(tag as i32);
            self.emit_store(&IrTy::U32, 0);
            self.emit_local_get(addr);
            return en_ty;
        }

        let (param_tys, ret_ty) = if let Some(ex) = self.mod_ctx.externs.get(callee) {
            (
                ex.params.iter().map(|(_, t)| t.clone()).collect::<Vec<_>>(),
                ex.ret_ty.clone(),
            )
        } else if let Some(f) = self.mod_ctx.functions.get(callee) {
            (
                f.params
                    .iter()
                    .map(|(_, t, _)| t.clone())
                    .collect::<Vec<_>>(),
                f.ret_ty.clone(),
            )
        } else {
            self.errors.push(Diagnostic {
                code: crate::catalog::DIAG_WASM_UNKNOWN_CALLEE.to_owned(),
                file: self.file_path.to_owned(),
                span: Span::single(1, 1),
                fn_name: self.fn_name.to_owned(),
                message: format!("Unknown callee '{callee}' in wasm32 backend."),
                fix_kind: FixKind::Mechanical,
                delta: String::new(),
            });
            return IrTy::U64;
        };

        let sret_addr = if self.mod_ctx.fn_sret.contains(callee) {
            let addr = self.alloc_stack_addr(&ret_ty);
            self.emit_local_get(addr);
            Some(addr)
        } else {
            None
        };
        for (i, a) in args.iter().enumerate() {
            let pt = param_tys.get(i);
            let got = self.lower_expr_expected(a, pt);
            if let Some(target_t) = pt {
                if matches!(target_t, IrTy::Unit) {
                    if !matches!(got, IrTy::Unit) {
                        self.code.push(0x1A);
                    }
                } else {
                    self.emit_coerce(&got, target_t);
                }
            }
        }
        if let Some(&fn_idx) = self.mod_ctx.fn_indices.get(callee) {
            self.emit_call(fn_idx);
        }
        if let Some(addr) = sret_addr {
            self.emit_local_get(addr);
        }
        ret_ty
    }

    fn is_zero_init_expr(&self, expr: &Expr, ty: &IrTy) -> bool {
        match expr {
            Expr::Int(0, _) => matches!(
                ty,
                IrTy::U8
                    | IrTy::U16
                    | IrTy::U32
                    | IrTy::U64
                    | IrTy::I8
                    | IrTy::I16
                    | IrTy::I32
                    | IrTy::I64
                    | IrTy::Bool
                    | IrTy::F32
                    | IrTy::F64
            ),
            Expr::Bool(false, _) => matches!(ty, IrTy::Bool),
            Expr::ArrayRepeat { value, len, .. } => {
                if let IrTy::Array(inner, arr_len) = ty {
                    *len == *arr_len
                        && i32::try_from(self.mod_ctx.layout_of(ty).0).is_ok()
                        && self.is_zero_init_expr(value, inner)
                } else {
                    false
                }
            }
            Expr::ArrayLit(elems, _) => {
                if let IrTy::Array(inner, _) = ty {
                    elems.iter().all(|e| self.is_zero_init_expr(e, inner))
                } else {
                    false
                }
            }
            Expr::StructLit { name, fields, .. } => {
                if let IrTy::Named(tn) = ty
                    && tn == name
                    && let Some(sub_st) = self.mod_ctx.structs.get(name.as_str()).copied()
                {
                    fields.iter().all(|(fnm, fv)| {
                        sub_st
                            .fields
                            .iter()
                            .find(|fd| fd.name == *fnm)
                            .is_some_and(|fd| self.is_zero_init_expr(fv, &fd.ty))
                    })
                } else {
                    false
                }
            }
            _ => false,
        }
    }
}

fn is_fresh_composite_rvalue(expr: &Expr) -> bool {
    match expr {
        Expr::ArrayLit(..)
        | Expr::ArrayRepeat { .. }
        | Expr::StructLit { .. }
        | Expr::Str(..)
        | Expr::Call { .. } => true,
        Expr::Ident(n, _) => n == "None",
        _ => false,
    }
}

fn collect_field_chain(expr: &Expr) -> Option<(&str, Vec<String>)> {
    let mut rev_fields = Vec::new();
    let mut cur = expr;
    loop {
        match cur {
            Expr::Ident(name, _) => {
                rev_fields.reverse();
                return Some((name.as_str(), rev_fields));
            }
            Expr::Field { target, name, .. } => {
                rev_fields.push(name.clone());
                cur = target;
            }
            _ => return None,
        }
    }
}

fn unwrap_ref_ty(ty: &IrTy) -> IrTy {
    let mut cur = ty.clone();
    while let IrTy::Ref { inner, .. } = cur {
        cur = *inner;
    }
    cur
}

fn lower_function<'a>(
    f: &'a FnIr,
    mod_ctx: &mut ModuleCtx<'a>,
    file_path: &'a str,
    errs: &mut Vec<Diagnostic>,
) -> Vec<u8> {
    let mut next_local = 0u32;
    let mut scopes = vec![BTreeMap::new()];
    let sret_local = if mod_ctx.is_composite(&f.ret_ty) {
        let l = next_local;
        next_local += 1;
        Some(l)
    } else {
        None
    };
    for (pname, pty, _) in &f.params {
        if mod_ctx.val_type(pty).is_some() {
            let l = next_local;
            next_local += 1;
            scopes[0].insert(
                pname.clone(),
                LocalBinding {
                    local_idx: l,
                    ty: pty.clone(),
                },
            );
        }
    }

    let ensures: Vec<&ContractIr> = if mod_ctx.contract_mode == ContractMode::Trap {
        f.contracts
            .iter()
            .filter(|c| matches!(c.kind, ContractKind::Ensures))
            .collect()
    } else {
        Vec::new()
    };

    let mut em = FnEmitter {
        mod_ctx,
        file_path,
        fn_name: &f.name,
        proven: &f.proven_arith,
        arm_tys: &f.arm_tys,
        stmt_proven: false,
        narrow_pos: None,
        const_pos: None,
        i32_const_pos: None,
        ret_ty: f.ret_ty.clone(),
        sret_local,
        sp_local: None,
        orig_sp_local: None,
        frame_size: 0,
        next_local,
        extra_locals: Vec::new(),
        free_i32: Vec::new(),
        free_i64: Vec::new(),
        free_f32: Vec::new(),
        free_f64: Vec::new(),
        scopes,
        label_depth: 0,
        loop_stack: Vec::new(),
        ensures,
        code: Vec::new(),
        errors: Vec::new(),
    };

    // Emit requires checks at function entry (host-only --contracts=trap).
    let orig_sp_local = em.alloc_local(ValType::I32);
    em.orig_sp_local = Some(orig_sp_local);
    em.emit_requires_checks(&f.contracts);

    let ends_with_return = matches!(f.body.last(), Some(Stmt::Return { .. }));
    let need_val = !matches!(f.ret_ty, IrTy::Unit);
    let exp = if need_val {
        Some(f.ret_ty.clone())
    } else {
        None
    };
    let tail = em.lower_stmts(&f.body, need_val, exp.as_ref());
    if !ends_with_return {
        if need_val {
            let got = if let Some(t) = tail {
                t
            } else {
                let rt = f.ret_ty.clone();
                em.emit_zero_value(&rt);
                rt
            };
            em.emit_return_from_stack(&got);
        } else {
            em.emit_ensures_checks(None);
            em.emit_epilogue_restore_sp();
        }
    }
    if need_val && ends_with_return {
        // Satisfy WASM validator fallthrough typing after explicit return.
        em.code.push(0x00); // unreachable
    }

    let aligned_frame = align_up(usize::try_from(em.frame_size).unwrap_or(0), 16) as i32;
    let mut body = Vec::new();
    // Run-length encode extra locals.
    let mut local_runs: Vec<(u32, ValType)> = Vec::new();
    for vt in &em.extra_locals {
        if let Some((cnt, last_vt)) = local_runs.last_mut()
            && *last_vt == *vt
        {
            *cnt += 1;
            continue;
        }
        local_runs.push((1, *vt));
    }
    write_uleb128(&mut body, u64::try_from(local_runs.len()).unwrap_or(0));
    for (cnt, vt) in local_runs {
        write_uleb128(&mut body, u64::from(cnt));
        body.push(vt.byte());
    }

    // Save original SP unconditionally so early returns from any path restore cleanly.
    if let Some(orig) = em.orig_sp_local {
        body.push(0x23); // global.get 0
        write_uleb128(&mut body, 0);
        body.push(0x21); // local.set orig
        write_uleb128(&mut body, u64::from(orig));
    }
    // Shadow stack prologue if this function allocated any linear-memory slots.
    if let Some(sp) = em.sp_local {
        body.push(0x23); // global.get 0
        write_uleb128(&mut body, 0);
        body.push(0x41); // i32.const aligned_frame
        write_sleb128_i32(&mut body, aligned_frame);
        body.push(0x6B); // i32.sub
        body.push(0x21); // local.set sp
        write_uleb128(&mut body, u64::from(sp));
        body.push(0x20); // local.get sp
        write_uleb128(&mut body, u64::from(sp));
        body.push(0x24); // global.set 0
        write_uleb128(&mut body, 0);
    }

    body.extend_from_slice(&em.code);
    body.push(0x0B); // end function

    errs.extend(em.errors);
    body
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    fn unique_temp_dir(tag: &str) -> PathBuf {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let seq = SEQ.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!(
            "srx-sn-wasm-{tag}-{}-{nanos}-{seq}",
            std::process::id()
        ))
    }

    #[test]
    fn write_wasm_artifacts_rejects_traversal_stems_and_writes_cleanly() {
        let dir = unique_temp_dir("ok");
        let artifacts = WasmArtifacts {
            wasm_bytes: vec![0x00, 0x61, 0x73, 0x6D],
            wit_source: "package demo:app@0.1.0;\n".to_owned(),
            source_map_yaml: "schema_version: 2\n".to_owned(),
        };
        for bad in ["", ".", "..", "../escape", "a/b", "a\\b", "bad\0name"] {
            assert!(
                write_wasm_artifacts(&artifacts, &dir, bad).is_err(),
                "expected rejection for '{bad:?}'"
            );
        }
        assert!(write_wasm_artifacts(&artifacts, &dir, "demo_mod").is_ok());
        assert_eq!(
            fs::read(dir.join("demo_mod.wasm")).ok().as_deref(),
            Some(&[0x00, 0x61, 0x73, 0x6D][..])
        );
        assert_eq!(
            fs::read_to_string(dir.join("demo_mod.wit")).ok().as_deref(),
            Some("package demo:app@0.1.0;\n")
        );
        assert_eq!(
            fs::read_to_string(dir.join("demo_mod.wasm.map.yaml"))
                .ok()
                .as_deref(),
            Some("schema_version: 2\n")
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn write_wasm_artifacts_rejects_symlink_target_and_symlink_dir() {
        use std::os::unix::fs::symlink;

        let dir = unique_temp_dir("sym");
        let _ = fs::create_dir_all(&dir);
        let outside = dir.join("outside.txt");
        let _ = fs::write(&outside, b"keep");
        let out_dir = dir.join("out");
        let _ = fs::create_dir_all(&out_dir);
        let _ = symlink(&outside, out_dir.join("mod.wasm"));

        let artifacts = WasmArtifacts {
            wasm_bytes: vec![1, 2, 3],
            wit_source: "wit".to_owned(),
            source_map_yaml: "map".to_owned(),
        };
        assert!(write_wasm_artifacts(&artifacts, &out_dir, "mod").is_err());
        assert_eq!(fs::read(&outside).ok().as_deref(), Some(&b"keep"[..]));

        let sym_dir = dir.join("sym_out");
        let _ = symlink(&out_dir, &sym_dir);
        assert!(write_wasm_artifacts(&artifacts, &sym_dir, "fresh").is_err());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn wasm_source_map_yaml_escapes_quotes_and_backslashes() -> Result<(), String> {
        let src = "pub fn ok(x: U32) -> U32 ! {} { x }\n";
        let weird_path = "dir\"quote\\slash/ok.sn";
        let m = crate::check_source(weird_path, src).map_err(|e| format!("{e:?}"))?;
        let art = emit_wasm(&m, "esc_wasm").map_err(|e| format!("{e:?}"))?;
        let entries = crate::dwarf::parse_wasm_source_map_yaml(&art.source_map_yaml)?;
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].file, weird_path);
        Ok(())
    }

    #[test]
    fn wasm_strip_export_prefix_rewrites_exports_and_rejects_collisions() -> Result<(), String> {
        let src = "\
pub fn studio_wasm__studio_init() -> U32 ! {} { 1 }
pub fn studio_wasm__studio_in_cap() -> U32 ! {} { 16384 }
";
        let m = crate::check_source("strip_ok.sn", src).map_err(|e| format!("{e:?}"))?;
        let art = emit_wasm_with_export_prefix(
            &m,
            "strip_ok",
            WasmOptions::default(),
            Some("studio_wasm__"),
        )
        .map_err(|e| format!("{e:?}"))?;
        assert!(
            art.wit_source
                .contains("export studio-init: func() -> u32;")
        );
        assert!(!art.wit_source.contains("studio-wasm--"));
        assert!(art.source_map_yaml.contains("wasm_export: \"studio_init\""));
        assert!(
            art.source_map_yaml
                .contains("fn_path: \"studio_wasm__studio_init\"")
        );

        let dup_src = "\
pub fn foo__bar() -> U32 ! {} { 1 }
pub fn bar() -> U32 ! {} { 2 }
";
        let dup_m = crate::check_source("dup.sn", dup_src).map_err(|e| format!("{e:?}"))?;
        let dup_err =
            emit_wasm_with_export_prefix(&dup_m, "dup", WasmOptions::default(), Some("foo__"));
        assert!(matches!(
            dup_err,
            Err(ref errs) if errs.iter().any(|d| d.code == crate::dce::DIAG_DCE_EXPORT_COLLISION)
        ));

        let mem_src = "pub fn foo__memory() -> U32 ! {} { 1 }\n";
        let mem_m = crate::check_source("mem.sn", mem_src).map_err(|e| format!("{e:?}"))?;
        let mem_err =
            emit_wasm_with_export_prefix(&mem_m, "mem", WasmOptions::default(), Some("foo__"));
        assert!(matches!(
            mem_err,
            Err(ref errs) if errs.iter().any(|d| d.code == crate::dce::DIAG_DCE_EXPORT_COLLISION)
        ));
        Ok(())
    }

    #[test]
    fn sn_assure_05_wasm_allowlist_validates_emitted_and_rejects_violations() -> Result<(), String>
    {
        let src = "pub fn ok(x: U32) -> U32 ! {} { x }\n";
        let m = crate::check_source("allow.sn", src).map_err(|e| format!("{e:?}"))?;
        let plain = emit_wasm(&m, "allow").map_err(|e| format!("{e:?}"))?;
        let summary = validate_wasm_allowlist(&plain.wasm_bytes).map_err(|e| format!("{e:?}"))?;
        assert!(summary.section_count >= 4);
        assert_eq!(summary.custom_section_count, 0);

        let dbg = emit_wasm_with_options(
            &m,
            "allow_dbg",
            WasmOptions {
                emit_debug: true,
                ..WasmOptions::default()
            },
        )
        .map_err(|e| format!("{e:?}"))?;
        let dbg_sum = validate_wasm_allowlist(&dbg.wasm_bytes).map_err(|e| format!("{e:?}"))?;
        assert!(dbg_sum.custom_section_count > 0 && dbg_sum.custom_section_count <= 16);

        let mut bad_order = b"\0asm\x01\x00\x00\x00".to_vec();
        write_section(&mut bad_order, 3, &[]);
        write_section(&mut bad_order, 1, &[]);
        assert_eq!(
            validate_wasm_allowlist(&bad_order),
            Err(WasmAllowlistError::NonCanonicalSectionOrder)
        );

        let mut too_many = b"\0asm\x01\x00\x00\x00".to_vec();
        for _ in 0..=MAX_WASM_CUSTOM_SECTIONS {
            write_section(&mut too_many, 0, &[1, b'x']);
        }
        assert_eq!(
            validate_wasm_allowlist(&too_many),
            Err(WasmAllowlistError::TooManyCustomSections)
        );

        let mut too_big = b"\0asm\x01\x00\x00\x00".to_vec();
        let big = vec![0u8; MAX_WASM_CUSTOM_PAYLOAD_BYTES + 1];
        write_section(&mut too_big, 0, &big);
        assert_eq!(
            validate_wasm_allowlist(&too_big),
            Err(WasmAllowlistError::CustomPayloadTooLarge)
        );

        let mut too_many_exports = b"\0asm\x01\x00\x00\x00".to_vec();
        let mut export_payload = Vec::new();
        write_uleb128(&mut export_payload, (MAX_WASM_EXPORTS as u64) + 1);
        write_section(&mut too_many_exports, 7, &export_payload);
        assert_eq!(
            validate_wasm_allowlist(&too_many_exports),
            Err(WasmAllowlistError::TooManyExports)
        );

        let mut forbidden = b"\0asm\x01\x00\x00\x00".to_vec();
        write_section(&mut forbidden, 4, &[]);
        assert_eq!(
            validate_wasm_allowlist(&forbidden),
            Err(WasmAllowlistError::ForbiddenSectionId(4))
        );

        let mut bad_global = b"\0asm\x01\x00\x00\x00".to_vec();
        write_section(&mut bad_global, 7, &[1, 1, b'g', 0x03, 0]);
        assert_eq!(
            validate_wasm_allowlist(&bad_global),
            Err(WasmAllowlistError::ForbiddenExportKind(0x03))
        );

        let mut bad_mem = b"\0asm\x01\x00\x00\x00".to_vec();
        write_section(
            &mut bad_mem,
            7,
            &[1, 6, b'm', b'e', b'm', b'o', b'r', b'y', 0x02, 1],
        );
        assert_eq!(
            validate_wasm_allowlist(&bad_mem),
            Err(WasmAllowlistError::InvalidMemoryExport)
        );
        Ok(())
    }
}
