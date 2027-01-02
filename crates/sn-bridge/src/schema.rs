//! Normative `FoundationBridge` seam registry, C11 layout calculator, and granularity linter
//! (`specs/abi.md` §1–3, `features/interop.md` §3).

/// Pinned `FoundationBridge` C-ABI version (`specs/abi.md`).
pub const SRX_ABI_VERSION: u32 = 1;
use std::collections::BTreeSet;

/// Allowed single-shot effect names in `FoundationBridge` seam specs.
const ALLOWED_BRIDGE_EFFECTS: &[&str] = &[
    "Io", "Timer", "Task", "Alloc", "BlockFfi", "PqcKem", "PqcSign", "Entropy",
];

/// Prohibited fine-grained or unsafe operation name fragments across `FoundationBridge`.
pub const PROHIBITED_OP_PATTERNS: &[&str] = &[
    "char_at",
    "byte_at",
    "on_token",
    "next_token",
    "raw_ptr",
    "copy_secret",
];

/// Audited Rust `Foundation` crate groups exposed via coarse handle-batched seams.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum BridgeCrate {
    Ropey,
    TreeSitter,
    CedarPolicy,
    StorageDoc,
    TransportStream,
}

impl BridgeCrate {
    /// Returns all five canonical `FoundationBridge` crate groups.
    pub const ALL: [Self; 5] = [
        Self::Ropey,
        Self::TreeSitter,
        Self::CedarPolicy,
        Self::StorageDoc,
        Self::TransportStream,
    ];

    /// Returns the short canonical slug (`ropey`, `tree_sitter`, etc.).
    pub const fn slug(self) -> &'static str {
        match self {
            Self::Ropey => "ropey",
            Self::TreeSitter => "tree_sitter",
            Self::CedarPolicy => "cedar_policy",
            Self::StorageDoc => "storage_doc",
            Self::TransportStream => "transport_stream",
        }
    }

    /// Returns the rollback environment switch key (`SRX_BACKEND_<CRATE>`, `specs/abi.md` §3).
    pub const fn env_key(self) -> &'static str {
        match self {
            Self::Ropey => "SRX_BACKEND_ROPEY",
            Self::TreeSitter => "SRX_BACKEND_TREE_SITTER",
            Self::CedarPolicy => "SRX_BACKEND_CEDAR_POLICY",
            Self::StorageDoc => "SRX_BACKEND_STORAGE_DOC",
            Self::TransportStream => "SRX_BACKEND_TRANSPORT_STREAM",
        }
    }

    /// Returns the human-readable upstream crate label.
    pub const fn crate_label(self) -> &'static str {
        match self {
            Self::Ropey => "ropey",
            Self::TreeSitter => "tree-sitter",
            Self::CedarPolicy => "cedar-policy",
            Self::StorageDoc => "rusqlite / loro",
            Self::TransportStream => "rustls / iroh",
        }
    }
}

/// Authority track assigned to each Sharbh ADE crate (`ADR-0009`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AdeTrack {
    TrackA,
    TrackB,
}

impl AdeTrack {
    /// Returns the canonical track slug (`"track_a"` or `"track_b"`).
    pub const fn label(self) -> &'static str {
        match self {
            Self::TrackA => "track_a",
            Self::TrackB => "track_b",
        }
    }
}

/// The seven Sharbh ADE crates tracked by `t-v03-sharbh-core` and `SRX_BACKEND_<CRATE>`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AdeCrate {
    Srxd,
    SrxPty,
    SrxEditor,
    SrxKit,
    SrxAgent,
    SrxVcs,
    SrxLint,
}

impl AdeCrate {
    /// Returns all seven Sharbh ADE crates.
    pub const ALL: [Self; 7] = [
        Self::Srxd,
        Self::SrxPty,
        Self::SrxEditor,
        Self::SrxKit,
        Self::SrxAgent,
        Self::SrxVcs,
        Self::SrxLint,
    ];

    /// Returns the short canonical slug (`srxd`, `srx_pty`, etc.).
    pub const fn slug(self) -> &'static str {
        match self {
            Self::Srxd => "srxd",
            Self::SrxPty => "srx_pty",
            Self::SrxEditor => "srx_editor",
            Self::SrxKit => "srx_kit",
            Self::SrxAgent => "srx_agent",
            Self::SrxVcs => "srx_vcs",
            Self::SrxLint => "srx_lint",
        }
    }

    /// Returns the upstream Sharbh crate name (`srxd`, `srx-pty`, etc.).
    pub const fn crate_label(self) -> &'static str {
        match self {
            Self::Srxd => "srxd",
            Self::SrxPty => "srx-pty",
            Self::SrxEditor => "srx-editor",
            Self::SrxKit => "srx-kit",
            Self::SrxAgent => "srx-agent",
            Self::SrxVcs => "srx-vcs",
            Self::SrxLint => "srx-lint",
        }
    }

    /// Returns the rollback environment switch key (`SRX_BACKEND_<CRATE>`, `specs/abi.md` §3).
    pub const fn env_key(self) -> &'static str {
        match self {
            Self::Srxd => "SRX_BACKEND_SRXD",
            Self::SrxPty => "SRX_BACKEND_SRX_PTY",
            Self::SrxEditor => "SRX_BACKEND_SRX_EDITOR",
            Self::SrxKit => "SRX_BACKEND_SRX_KIT",
            Self::SrxAgent => "SRX_BACKEND_SRX_AGENT",
            Self::SrxVcs => "SRX_BACKEND_SRX_VCS",
            Self::SrxLint => "SRX_BACKEND_SRX_LINT",
        }
    }

    /// Returns the Track A / Track B ownership per Sharbh `ADR-0009`.
    pub const fn track(self) -> AdeTrack {
        match self {
            Self::Srxd | Self::SrxPty => AdeTrack::TrackA,
            Self::SrxEditor | Self::SrxKit | Self::SrxAgent | Self::SrxVcs | Self::SrxLint => {
                AdeTrack::TrackB
            }
        }
    }
}

/// Fixed-width POD field type permitted inside `ModuleSeam` C11 structs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PodTy {
    U8,
    U16,
    U32,
    U64,
    I32,
    I64,
    Bool,
    HandleU64,
    ArenaSlice,
}

impl PodTy {
    /// Returns the exact ISO C11 byte size.
    pub const fn size(self) -> usize {
        match self {
            Self::U8 | Self::Bool => 1,
            Self::U16 => 2,
            Self::U32 | Self::I32 => 4,
            Self::U64 | Self::I64 | Self::HandleU64 => 8,
            Self::ArenaSlice => 16,
        }
    }

    /// Returns the exact ISO C11 alignment.
    pub const fn align(self) -> usize {
        match self {
            Self::U8 | Self::Bool => 1,
            Self::U16 => 2,
            Self::U32 | Self::I32 | Self::ArenaSlice => 4,
            Self::U64 | Self::I64 | Self::HandleU64 => 8,
        }
    }

    /// Returns the `<stdint.h>` C11 type spelling.
    pub const fn c_type(self) -> &'static str {
        match self {
            Self::U8 | Self::Bool => "uint8_t",
            Self::U16 => "uint16_t",
            Self::U32 => "uint32_t",
            Self::U64 | Self::HandleU64 => "uint64_t",
            Self::I32 => "int32_t",
            Self::I64 => "int64_t",
            Self::ArenaSlice => "srx_slice_t",
        }
    }

    /// Returns the Shulni (`.sn`) type spelling.
    pub const fn sn_type(self) -> &'static str {
        match self {
            Self::U8 => "U8",
            Self::U16 => "U16",
            Self::U32 => "U32",
            Self::U64 | Self::HandleU64 => "U64",
            Self::I32 => "I32",
            Self::I64 => "I64",
            Self::Bool => "Bool",
            Self::ArenaSlice => "Bytes",
        }
    }

    /// Returns the Rust `#[repr(C)]` type spelling.
    pub const fn rust_type(self) -> &'static str {
        match self {
            Self::U8 | Self::Bool => "u8",
            Self::U16 => "u16",
            Self::U32 => "u32",
            Self::U64 | Self::HandleU64 => "u64",
            Self::I32 => "i32",
            Self::I64 => "i64",
            Self::ArenaSlice => "sn_base::ArenaSlice",
        }
    }
}

/// One field inside a `#[repr(C)]` `FoundationBridge` POD struct.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PodField {
    pub name: &'static str,
    pub ty: PodTy,
}

/// Computed deterministic ISO C11 layout for a [`PodStructSpec`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StructLayout {
    pub size: usize,
    pub align: usize,
    pub offsets: Vec<(&'static str, usize)>,
}

/// Specification of one `ModuleSeam` POD struct.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PodStructSpec {
    pub name: &'static str,
    pub fields: Vec<PodField>,
}

impl PodStructSpec {
    /// Computes exact ISO C11 struct `(size, align, field_offsets)`.
    pub fn layout(&self) -> StructLayout {
        let mut offset = 0usize;
        let mut max_align = 1usize;
        let mut offsets = Vec::with_capacity(self.fields.len());
        for f in &self.fields {
            let al = f.ty.align();
            let sz = f.ty.size();
            offset = align_up(offset, al);
            offsets.push((f.name, offset));
            offset = offset.saturating_add(sz);
            max_align = max_align.max(al);
        }
        StructLayout {
            size: align_up(offset, max_align),
            align: max_align,
            offsets,
        }
    }
}

const fn align_up(val: usize, align: usize) -> usize {
    if align <= 1 {
        return val;
    }
    let rem = val % align;
    if rem == 0 {
        val
    } else {
        val.saturating_add(align - rem)
    }
}

/// Parameter descriptor across `.sn`, C11, and Rust boundaries.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BridgeParam {
    pub name: &'static str,
    pub sn_ty: &'static str,
    pub c_ty: &'static str,
    pub rust_ty: &'static str,
}

/// Coarse-grained operation descriptor inside a [`BridgeSeamSpec`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BridgeOpSpec {
    pub name: &'static str,
    pub params: Vec<BridgeParam>,
    pub ret_sn: &'static str,
    pub ret_c: &'static str,
    pub ret_rust: &'static str,
    pub effects: Vec<&'static str>,
    pub is_batched: bool,
}

/// Complete specification of one `FoundationBridge` seam (`specs/abi.md` §2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BridgeSeamSpec {
    pub kind: BridgeCrate,
    pub seam_name: &'static str,
    pub handle_type: &'static str,
    pub prohibited_note: &'static str,
    pub structs: Vec<PodStructSpec>,
    pub ops: Vec<BridgeOpSpec>,
}

/// Verifies `caller_abi` matches pinned [`SRX_ABI_VERSION`] (`1u32`).
pub const fn verify_abi_version(caller_abi: u32) -> Result<(), &'static str> {
    if caller_abi == SRX_ABI_VERSION {
        Ok(())
    } else {
        Err("SRX_ABI_VERSION mismatch across FoundationBridge boundary")
    }
}

/// Returns `true` if `c` is an invisible, BiDi, filler, line/paragraph separator,
/// variation selector, or Unicode Tag format character.
pub const fn is_invisible_or_format(c: char) -> bool {
    matches!(
        c,
        '\u{00AD}'
            | '\u{034F}'
            | '\u{0600}'..='\u{0605}'
            | '\u{061C}'
            | '\u{06DD}'
            | '\u{070F}'
            | '\u{0890}'..='\u{0891}'
            | '\u{08E2}'
            | '\u{115F}'..='\u{1160}'
            | '\u{17B4}'..='\u{17B5}'
            | '\u{180B}'..='\u{180E}'
            | '\u{200B}'..='\u{200F}'
            | '\u{2028}'..='\u{2029}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{206F}'
            | '\u{3164}'
            | '\u{FE00}'..='\u{FE0F}'
            | '\u{FEFF}'
            | '\u{FFA0}'
            | '\u{FFF9}'..='\u{FFFB}'
            | '\u{1BCA0}'..='\u{1BCA3}'
            | '\u{1D173}'..='\u{1D17A}'
            | '\u{E0000}'..='\u{E007F}'
            | '\u{E0100}'..='\u{E01EF}'
    )
}

/// Returns `true` if `s` contains any ASCII/Unicode control or invisible/BiDi/format character.
pub fn has_control_or_invisible(s: &str) -> bool {
    s.chars()
        .any(|c| c.is_control() || is_invisible_or_format(c))
}

pub(crate) fn is_windows_reserved_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name).trim_end_matches(' ');
    let lower = stem.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "con"
            | "prn"
            | "aux"
            | "nul"
            | "conin$"
            | "conout$"
            | "com0"
            | "com1"
            | "com2"
            | "com3"
            | "com4"
            | "com5"
            | "com6"
            | "com7"
            | "com8"
            | "com9"
            | "lpt0"
            | "lpt1"
            | "lpt2"
            | "lpt3"
            | "lpt4"
            | "lpt5"
            | "lpt6"
            | "lpt7"
            | "lpt8"
            | "lpt9"
    )
}

fn is_valid_seam_name(s: &str) -> bool {
    let mut bytes = s.bytes();
    let Some(first) = bytes.next() else {
        return false;
    };
    first.is_ascii_lowercase()
        && bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        && !is_windows_reserved_name(s)
}

fn is_valid_ascii_ident(s: &str) -> bool {
    let mut bytes = s.bytes();
    let Some(first) = bytes.next() else {
        return false;
    };
    (first.is_ascii_alphabetic() || first == b'_')
        && bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

fn is_reserved_codegen_ident(s: &str) -> bool {
    matches!(
        s,
        "alignas"
            | "alignof"
            | "and"
            | "and_eq"
            | "as"
            | "asm"
            | "async"
            | "auto"
            | "await"
            | "bitand"
            | "bitor"
            | "bool"
            | "break"
            | "case"
            | "catch"
            | "char"
            | "char8_t"
            | "char16_t"
            | "char32_t"
            | "class"
            | "compl"
            | "concept"
            | "const"
            | "consteval"
            | "constexpr"
            | "constinit"
            | "const_cast"
            | "continue"
            | "co_await"
            | "co_return"
            | "co_yield"
            | "crate"
            | "decltype"
            | "default"
            | "delete"
            | "do"
            | "double"
            | "dyn"
            | "dynamic_cast"
            | "else"
            | "enum"
            | "explicit"
            | "export"
            | "extern"
            | "false"
            | "float"
            | "fn"
            | "for"
            | "friend"
            | "goto"
            | "if"
            | "impl"
            | "in"
            | "inline"
            | "int"
            | "let"
            | "long"
            | "loop"
            | "match"
            | "mod"
            | "move"
            | "mut"
            | "mutable"
            | "namespace"
            | "new"
            | "noexcept"
            | "not"
            | "not_eq"
            | "nullptr"
            | "operator"
            | "or"
            | "or_eq"
            | "private"
            | "protected"
            | "pub"
            | "public"
            | "ref"
            | "register"
            | "reinterpret_cast"
            | "requires"
            | "restrict"
            | "return"
            | "self"
            | "Self"
            | "short"
            | "signed"
            | "sizeof"
            | "static"
            | "static_assert"
            | "static_cast"
            | "struct"
            | "super"
            | "switch"
            | "template"
            | "this"
            | "thread_local"
            | "throw"
            | "trait"
            | "true"
            | "try"
            | "type"
            | "typedef"
            | "typeid"
            | "typename"
            | "typeof"
            | "typeof_unqual"
            | "union"
            | "unsafe"
            | "unsigned"
            | "use"
            | "using"
            | "virtual"
            | "void"
            | "volatile"
            | "wchar_t"
            | "where"
            | "while"
            | "xor"
            | "xor_eq"
            | "_Alignas"
            | "_Alignof"
            | "_Atomic"
            | "_BitInt"
            | "_Bool"
            | "_Complex"
            | "_Decimal32"
            | "_Decimal64"
            | "_Decimal128"
            | "_Generic"
            | "_Imaginary"
            | "_Noreturn"
            | "_Static_assert"
            | "_Thread_local"
    )
}

fn is_valid_sn_type_spelling(s: &str) -> bool {
    is_valid_ascii_ident(s)
}

fn is_valid_c_type_spelling(s: &str) -> bool {
    !s.is_empty() && s.split(' ').all(is_valid_ascii_ident)
}

fn is_valid_rust_type_spelling(s: &str) -> bool {
    !s.is_empty() && s.split("::").all(is_valid_ascii_ident)
}

fn contains_secret_generic(ty_str: &str) -> bool {
    let compact: String = ty_str
        .chars()
        .filter(|&c| !c.is_whitespace() && !is_invisible_or_format(c))
        .map(|c| c.to_ascii_lowercase())
        .collect();
    compact.contains("secret<")
}

/// Validates that `spec` obeys `specs/abi.md` granularity, pointer, and secret-opacity rules.
pub fn validate_seam_spec(spec: &BridgeSeamSpec) -> Result<(), Vec<String>> {
    let mut errs = Vec::new();
    if spec.seam_name.is_empty() {
        errs.push("Seam name cannot be empty.".to_owned());
    } else if !is_valid_seam_name(spec.seam_name) {
        errs.push(format!(
            "Seam name '{}' is not a valid lowercase ASCII identifier.",
            spec.seam_name
        ));
    }
    if spec.handle_type.trim().is_empty() || has_control_or_invisible(spec.handle_type) {
        errs.push(format!(
            "Seam '{}' must declare a valid non-empty handle_type without control/invisible chars.",
            spec.seam_name
        ));
    }
    if spec.prohibited_note.trim().is_empty() || has_control_or_invisible(spec.prohibited_note) {
        errs.push(format!(
            "Seam '{}' must declare a valid non-empty prohibited_note without control/invisible chars.",
            spec.seam_name
        ));
    }
    if spec.structs.is_empty() {
        errs.push(format!(
            "Seam '{}' must declare at least one POD struct.",
            spec.seam_name
        ));
    }
    if spec.ops.is_empty() {
        errs.push(format!(
            "Seam '{}' must declare at least one operation.",
            spec.seam_name
        ));
    }

    let mut seen_structs = BTreeSet::new();
    for s in &spec.structs {
        if !is_valid_ascii_ident(s.name) {
            errs.push(format!(
                "Struct '{}' in seam '{}' is not a valid ASCII identifier.",
                s.name, spec.seam_name
            ));
        } else if is_reserved_codegen_ident(s.name) {
            errs.push(format!(
                "Struct '{}' in seam '{}' uses a reserved C11/C23/C++23/Rust keyword.",
                s.name, spec.seam_name
            ));
        }
        if !seen_structs.insert(s.name) {
            errs.push(format!(
                "Duplicate struct '{}' in seam '{}'.",
                s.name, spec.seam_name
            ));
        }
        if s.fields.is_empty() {
            errs.push(format!(
                "Struct '{}' in seam '{}' cannot have zero fields.",
                s.name, spec.seam_name
            ));
        }
        let struct_lower = s.name.to_ascii_lowercase();
        if struct_lower.contains("secret") && struct_lower != "no_secret" {
            errs.push(format!(
                "Struct '{}' in seam '{}' cannot carry Secret<T> across normal arenas (SN-INV-01).",
                s.name, spec.seam_name
            ));
        }
        let mut seen_fields = BTreeSet::new();
        for f in &s.fields {
            if !is_valid_ascii_ident(f.name) {
                errs.push(format!(
                    "Field '{}.{}' in seam '{}' is not a valid ASCII identifier.",
                    s.name, f.name, spec.seam_name
                ));
            } else if is_reserved_codegen_ident(f.name) {
                errs.push(format!(
                    "Field '{}.{}' in seam '{}' uses a reserved C11/C23/C++23/Rust keyword.",
                    s.name, f.name, spec.seam_name
                ));
            }
            if !seen_fields.insert(f.name) {
                errs.push(format!(
                    "Duplicate field '{}.{}' in seam '{}'.",
                    s.name, f.name, spec.seam_name
                ));
            }
            let field_lower = f.name.to_ascii_lowercase();
            if field_lower.contains("secret") && field_lower != "no_secret" {
                errs.push(format!(
                    "Field '{}.{}' in seam '{}' looks like plaintext secret data in a normal arena.",
                    s.name, f.name, spec.seam_name
                ));
            }
        }
    }

    let abi_version_helper = format!("{}_abi_version", spec.seam_name);
    let mut seen_ops = BTreeSet::new();
    for op in &spec.ops {
        if !is_valid_ascii_ident(op.name) {
            errs.push(format!(
                "Operation '{}' in seam '{}' is not a valid ASCII identifier.",
                op.name, spec.seam_name
            ));
        } else if is_reserved_codegen_ident(op.name) {
            errs.push(format!(
                "Operation '{}' in seam '{}' uses a reserved C11/C23/C++23/Rust keyword.",
                op.name, spec.seam_name
            ));
        }
        if op.name == abi_version_helper {
            errs.push(format!(
                "Operation '{}' in seam '{}' collides with generated ABI version helper.",
                op.name, spec.seam_name
            ));
        }
        if !seen_ops.insert(op.name) {
            errs.push(format!(
                "Duplicate operation '{}' in seam '{}'.",
                op.name, spec.seam_name
            ));
        }
        if !op.is_batched {
            errs.push(format!(
                "Operation '{}' in seam '{}' violates coarse-grained batching contract.",
                op.name, spec.seam_name
            ));
        }
        let op_lower = op.name.to_ascii_lowercase();
        for pat in PROHIBITED_OP_PATTERNS {
            if op_lower.contains(pat) {
                errs.push(format!(
                    "Operation '{}' in seam '{}' matches prohibited pattern '{pat}'.",
                    op.name, spec.seam_name
                ));
            }
        }
        let mut seen_effects = BTreeSet::new();
        for &eff in &op.effects {
            if !ALLOWED_BRIDGE_EFFECTS.contains(&eff) {
                errs.push(format!(
                    "Operation '{}' in seam '{}' declares unknown effect '{eff}'.",
                    op.name, spec.seam_name
                ));
            }
            if !seen_effects.insert(eff) {
                errs.push(format!(
                    "Operation '{}' in seam '{}' declares duplicate effect '{eff}'.",
                    op.name, spec.seam_name
                ));
            }
        }
        let mut seen_params = BTreeSet::new();
        for p in &op.params {
            if !is_valid_ascii_ident(p.name) {
                errs.push(format!(
                    "Parameter '{}.{}' in seam '{}' is not a valid ASCII identifier.",
                    op.name, p.name, spec.seam_name
                ));
            } else if is_reserved_codegen_ident(p.name) {
                errs.push(format!(
                    "Parameter '{}.{}' in seam '{}' uses a reserved C11/C23/C++23/Rust keyword.",
                    op.name, p.name, spec.seam_name
                ));
            } else if matches!(p.name, "caller_abi" | "host") {
                errs.push(format!(
                    "Parameter '{}.{}' in seam '{}' collides with generated host wrapper parameter.",
                    op.name, p.name, spec.seam_name
                ));
            }
            if !seen_params.insert(p.name) {
                errs.push(format!(
                    "Duplicate parameter '{}.{}' in seam '{}'.",
                    op.name, p.name, spec.seam_name
                ));
            }
            for (ty_str, is_valid_ty) in [
                (p.sn_ty, is_valid_sn_type_spelling(p.sn_ty)),
                (p.c_ty, is_valid_c_type_spelling(p.c_ty)),
                (p.rust_ty, is_valid_rust_type_spelling(p.rust_ty)),
            ] {
                let mut flagged = false;
                if ty_str.contains("*mut") || ty_str.contains("*const") || ty_str.contains('*') {
                    errs.push(format!(
                        "Parameter '{}.{}' uses prohibited raw pointer type '{ty_str}'.",
                        op.name, p.name
                    ));
                    flagged = true;
                }
                if contains_secret_generic(ty_str) {
                    errs.push(format!(
                        "Parameter '{}.{}' passes Secret<T> across normal FoundationBridge seam.",
                        op.name, p.name
                    ));
                    flagged = true;
                }
                if ty_str.contains('&') {
                    errs.push(format!(
                        "Parameter '{}.{}' passes unguarded borrow '{ty_str}' across C-ABI.",
                        op.name, p.name
                    ));
                    flagged = true;
                }
                if !flagged && !is_valid_ty {
                    errs.push(format!(
                        "Parameter '{}.{}' uses invalid ABI type spelling '{ty_str}'.",
                        op.name, p.name
                    ));
                }
            }
        }
        for (ret_str, is_valid_ty) in [
            (op.ret_sn, is_valid_sn_type_spelling(op.ret_sn)),
            (op.ret_c, is_valid_c_type_spelling(op.ret_c)),
            (op.ret_rust, is_valid_rust_type_spelling(op.ret_rust)),
        ] {
            let mut flagged = false;
            if ret_str.contains('*') || ret_str.contains('&') || contains_secret_generic(ret_str) {
                errs.push(format!(
                    "Return type '{ret_str}' of '{}' violates FoundationBridge ABI safety.",
                    op.name
                ));
                flagged = true;
            }
            if !flagged && !is_valid_ty {
                errs.push(format!(
                    "Return type '{ret_str}' of '{}' uses invalid ABI type spelling.",
                    op.name
                ));
            }
        }
    }

    if errs.is_empty() { Ok(()) } else { Err(errs) }
}

/// Returns all five canonical `FoundationBridge` seams from `specs/abi.md` §2.
pub fn canonical_seams() -> Vec<BridgeSeamSpec> {
    vec![
        BridgeSeamSpec {
            kind: BridgeCrate::Ropey,
            seam_name: "ropey_buffer",
            handle_type: "BufferHandle",
            prohibited_note: "Per-character char_at(i) FFI calls are forbidden.",
            structs: vec![
                PodStructSpec {
                    name: "BufferEditOp",
                    fields: vec![
                        PodField {
                            name: "start_byte",
                            ty: PodTy::U32,
                        },
                        PodField {
                            name: "end_byte",
                            ty: PodTy::U32,
                        },
                        PodField {
                            name: "text_offset",
                            ty: PodTy::U32,
                        },
                        PodField {
                            name: "text_len",
                            ty: PodTy::U32,
                        },
                    ],
                },
                PodStructSpec {
                    name: "ViewportSlice",
                    fields: vec![
                        PodField {
                            name: "first_line",
                            ty: PodTy::U32,
                        },
                        PodField {
                            name: "line_count",
                            ty: PodTy::U32,
                        },
                        PodField {
                            name: "byte_offset",
                            ty: PodTy::U32,
                        },
                        PodField {
                            name: "byte_len",
                            ty: PodTy::U32,
                        },
                    ],
                },
            ],
            ops: vec![
                BridgeOpSpec {
                    name: "ropey_open_buffer",
                    params: vec![BridgeParam {
                        name: "abi_version",
                        sn_ty: "U32",
                        c_ty: "uint32_t",
                        rust_ty: "u32",
                    }],
                    ret_sn: "U64",
                    ret_c: "uint64_t",
                    ret_rust: "u64",
                    effects: vec!["Alloc"],
                    is_batched: true,
                },
                BridgeOpSpec {
                    name: "ropey_apply_edit_batch",
                    params: vec![
                        BridgeParam {
                            name: "handle",
                            sn_ty: "U64",
                            c_ty: "uint64_t",
                            rust_ty: "u64",
                        },
                        BridgeParam {
                            name: "op",
                            sn_ty: "BufferEditOp",
                            c_ty: "srx_bridge_BufferEditOp_t",
                            rust_ty: "BufferEditOp",
                        },
                        BridgeParam {
                            name: "batch_count",
                            sn_ty: "U32",
                            c_ty: "uint32_t",
                            rust_ty: "u32",
                        },
                    ],
                    ret_sn: "ViewportSlice",
                    ret_c: "srx_bridge_ViewportSlice_t",
                    ret_rust: "ViewportSlice",
                    effects: vec!["Alloc"],
                    is_batched: true,
                },
                BridgeOpSpec {
                    name: "ropey_viewport_slice",
                    params: vec![
                        BridgeParam {
                            name: "handle",
                            sn_ty: "U64",
                            c_ty: "uint64_t",
                            rust_ty: "u64",
                        },
                        BridgeParam {
                            name: "first_line",
                            sn_ty: "U32",
                            c_ty: "uint32_t",
                            rust_ty: "u32",
                        },
                        BridgeParam {
                            name: "line_count",
                            sn_ty: "U32",
                            c_ty: "uint32_t",
                            rust_ty: "u32",
                        },
                    ],
                    ret_sn: "ViewportSlice",
                    ret_c: "srx_bridge_ViewportSlice_t",
                    ret_rust: "ViewportSlice",
                    effects: vec![],
                    is_batched: true,
                },
                BridgeOpSpec {
                    name: "ropey_close_buffer",
                    params: vec![BridgeParam {
                        name: "handle",
                        sn_ty: "U64",
                        c_ty: "uint64_t",
                        rust_ty: "u64",
                    }],
                    ret_sn: "U32",
                    ret_c: "uint32_t",
                    ret_rust: "u32",
                    effects: vec![],
                    is_batched: true,
                },
            ],
        },
        BridgeSeamSpec {
            kind: BridgeCrate::TreeSitter,
            seam_name: "treesitter_parse",
            handle_type: "ParseHandle",
            prohibited_note: "Per-token callbacks across C-ABI are forbidden.",
            structs: vec![
                PodStructSpec {
                    name: "SyntaxSpan",
                    fields: vec![
                        PodField {
                            name: "start_byte",
                            ty: PodTy::U32,
                        },
                        PodField {
                            name: "end_byte",
                            ty: PodTy::U32,
                        },
                        PodField {
                            name: "kind_id",
                            ty: PodTy::U32,
                        },
                        PodField {
                            name: "flags",
                            ty: PodTy::U32,
                        },
                    ],
                },
                PodStructSpec {
                    name: "ParseDelta",
                    fields: vec![
                        PodField {
                            name: "edit_start",
                            ty: PodTy::U32,
                        },
                        PodField {
                            name: "old_end",
                            ty: PodTy::U32,
                        },
                        PodField {
                            name: "new_end",
                            ty: PodTy::U32,
                        },
                        PodField {
                            name: "reserved",
                            ty: PodTy::U32,
                        },
                    ],
                },
            ],
            ops: vec![
                BridgeOpSpec {
                    name: "ts_open_parser",
                    params: vec![BridgeParam {
                        name: "abi_version",
                        sn_ty: "U32",
                        c_ty: "uint32_t",
                        rust_ty: "u32",
                    }],
                    ret_sn: "U64",
                    ret_c: "uint64_t",
                    ret_rust: "u64",
                    effects: vec!["Alloc"],
                    is_batched: true,
                },
                BridgeOpSpec {
                    name: "ts_parse_delta_batch",
                    params: vec![
                        BridgeParam {
                            name: "handle",
                            sn_ty: "U64",
                            c_ty: "uint64_t",
                            rust_ty: "u64",
                        },
                        BridgeParam {
                            name: "delta",
                            sn_ty: "ParseDelta",
                            c_ty: "srx_bridge_ParseDelta_t",
                            rust_ty: "ParseDelta",
                        },
                        BridgeParam {
                            name: "delta_count",
                            sn_ty: "U32",
                            c_ty: "uint32_t",
                            rust_ty: "u32",
                        },
                    ],
                    ret_sn: "SyntaxSpan",
                    ret_c: "srx_bridge_SyntaxSpan_t",
                    ret_rust: "SyntaxSpan",
                    effects: vec!["Alloc"],
                    is_batched: true,
                },
                BridgeOpSpec {
                    name: "ts_close_parser",
                    params: vec![BridgeParam {
                        name: "handle",
                        sn_ty: "U64",
                        c_ty: "uint64_t",
                        rust_ty: "u64",
                    }],
                    ret_sn: "U32",
                    ret_c: "uint32_t",
                    ret_rust: "u32",
                    effects: vec![],
                    is_batched: true,
                },
            ],
        },
        BridgeSeamSpec {
            kind: BridgeCrate::CedarPolicy,
            seam_name: "cedar_policy",
            handle_type: "PolicyBatch",
            prohibited_note: "Unbatched evaluation loops in the UI render path are forbidden.",
            structs: vec![
                PodStructSpec {
                    name: "PolicyRequest",
                    fields: vec![
                        PodField {
                            name: "principal_id",
                            ty: PodTy::U32,
                        },
                        PodField {
                            name: "action_id",
                            ty: PodTy::U32,
                        },
                        PodField {
                            name: "resource_id",
                            ty: PodTy::U32,
                        },
                        PodField {
                            name: "context_hash",
                            ty: PodTy::U32,
                        },
                    ],
                },
                PodStructSpec {
                    name: "PolicyBatchResult",
                    fields: vec![
                        PodField {
                            name: "evaluated",
                            ty: PodTy::U32,
                        },
                        PodField {
                            name: "allow_mask_lo",
                            ty: PodTy::U32,
                        },
                        PodField {
                            name: "allow_mask_hi",
                            ty: PodTy::U32,
                        },
                        PodField {
                            name: "status",
                            ty: PodTy::U32,
                        },
                    ],
                },
            ],
            ops: vec![BridgeOpSpec {
                name: "cedar_eval_batch",
                params: vec![
                    BridgeParam {
                        name: "abi_version",
                        sn_ty: "U32",
                        c_ty: "uint32_t",
                        rust_ty: "u32",
                    },
                    BridgeParam {
                        name: "req",
                        sn_ty: "PolicyRequest",
                        c_ty: "srx_bridge_PolicyRequest_t",
                        rust_ty: "PolicyRequest",
                    },
                    BridgeParam {
                        name: "batch_count",
                        sn_ty: "U32",
                        c_ty: "uint32_t",
                        rust_ty: "u32",
                    },
                ],
                ret_sn: "PolicyBatchResult",
                ret_c: "srx_bridge_PolicyBatchResult_t",
                ret_rust: "PolicyBatchResult",
                effects: vec![],
                is_batched: true,
            }],
        },
        BridgeSeamSpec {
            kind: BridgeCrate::StorageDoc,
            seam_name: "storage_doc",
            handle_type: "DbHandle / DocHandle",
            prohibited_note: "Unchecked raw pointer borrows across DB or CRDT seams are forbidden.",
            structs: vec![
                PodStructSpec {
                    name: "TxBatchHeader",
                    fields: vec![
                        PodField {
                            name: "tx_id",
                            ty: PodTy::U64,
                        },
                        PodField {
                            name: "op_count",
                            ty: PodTy::U32,
                        },
                        PodField {
                            name: "schema_version",
                            ty: PodTy::U32,
                        },
                    ],
                },
                PodStructSpec {
                    name: "TxCommitResult",
                    fields: vec![
                        PodField {
                            name: "revision",
                            ty: PodTy::U64,
                        },
                        PodField {
                            name: "applied_ops",
                            ty: PodTy::U32,
                        },
                        PodField {
                            name: "status",
                            ty: PodTy::U32,
                        },
                    ],
                },
            ],
            ops: vec![
                BridgeOpSpec {
                    name: "storage_open_handle",
                    params: vec![BridgeParam {
                        name: "abi_version",
                        sn_ty: "U32",
                        c_ty: "uint32_t",
                        rust_ty: "u32",
                    }],
                    ret_sn: "U64",
                    ret_c: "uint64_t",
                    ret_rust: "u64",
                    effects: vec!["BlockFfi", "Io"],
                    is_batched: true,
                },
                BridgeOpSpec {
                    name: "storage_commit_tx_batch",
                    params: vec![
                        BridgeParam {
                            name: "handle",
                            sn_ty: "U64",
                            c_ty: "uint64_t",
                            rust_ty: "u64",
                        },
                        BridgeParam {
                            name: "hdr",
                            sn_ty: "TxBatchHeader",
                            c_ty: "srx_bridge_TxBatchHeader_t",
                            rust_ty: "TxBatchHeader",
                        },
                    ],
                    ret_sn: "TxCommitResult",
                    ret_c: "srx_bridge_TxCommitResult_t",
                    ret_rust: "TxCommitResult",
                    effects: vec!["BlockFfi", "Io"],
                    is_batched: true,
                },
                BridgeOpSpec {
                    name: "storage_close_handle",
                    params: vec![BridgeParam {
                        name: "handle",
                        sn_ty: "U64",
                        c_ty: "uint64_t",
                        rust_ty: "u64",
                    }],
                    ret_sn: "U32",
                    ret_c: "uint32_t",
                    ret_rust: "u32",
                    effects: vec!["BlockFfi"],
                    is_batched: true,
                },
            ],
        },
        BridgeSeamSpec {
            kind: BridgeCrate::TransportStream,
            seam_name: "transport_stream",
            handle_type: "StreamFrame",
            prohibited_note: "Copying secret bytes into normal .sn arenas is forbidden.",
            structs: vec![PodStructSpec {
                name: "StreamFrameMeta",
                fields: vec![
                    PodField {
                        name: "lease_raw",
                        ty: PodTy::HandleU64,
                    },
                    PodField {
                        name: "stream_id",
                        ty: PodTy::U32,
                    },
                    PodField {
                        name: "payload_len",
                        ty: PodTy::U32,
                    },
                    PodField {
                        name: "flags",
                        ty: PodTy::U32,
                    },
                    PodField {
                        name: "epoch",
                        ty: PodTy::U32,
                    },
                ],
            }],
            ops: vec![
                BridgeOpSpec {
                    name: "transport_open_stream",
                    params: vec![BridgeParam {
                        name: "abi_version",
                        sn_ty: "U32",
                        c_ty: "uint32_t",
                        rust_ty: "u32",
                    }],
                    ret_sn: "U64",
                    ret_c: "uint64_t",
                    ret_rust: "u64",
                    effects: vec!["Io"],
                    is_batched: true,
                },
                BridgeOpSpec {
                    name: "transport_submit_frame",
                    params: vec![BridgeParam {
                        name: "meta",
                        sn_ty: "StreamFrameMeta",
                        c_ty: "srx_bridge_StreamFrameMeta_t",
                        rust_ty: "StreamFrameMeta",
                    }],
                    ret_sn: "U32",
                    ret_c: "uint32_t",
                    ret_rust: "u32",
                    effects: vec!["Io"],
                    is_batched: true,
                },
                BridgeOpSpec {
                    name: "transport_begin_drain",
                    params: vec![BridgeParam {
                        name: "lease_raw",
                        sn_ty: "U64",
                        c_ty: "uint64_t",
                        rust_ty: "u64",
                    }],
                    ret_sn: "U32",
                    ret_c: "uint32_t",
                    ret_rust: "u32",
                    effects: vec!["Io"],
                    is_batched: true,
                },
                BridgeOpSpec {
                    name: "transport_complete_drain",
                    params: vec![BridgeParam {
                        name: "lease_raw",
                        sn_ty: "U64",
                        c_ty: "uint64_t",
                        rust_ty: "u64",
                    }],
                    ret_sn: "U32",
                    ret_c: "uint32_t",
                    ret_rust: "u32",
                    effects: vec!["Io"],
                    is_batched: true,
                },
            ],
        },
    ]
}

/// Frozen `sharbh:core@2.0.0` WIT contract carried inside [`ProofBundleRef`] (`RFC-H4`).
pub const PROOF_WIT_CONTRACT_V2: &str = "sharbh:core@2.0.0";

/// Out-of-process reference linking a `FoundationBridge` ABI version to a `ProofCertificateV1`
/// and semantic graph root (`RFC-H4`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProofBundleRef {
    pub abi_version: u32,
    pub artifact_blake3_hex: String,
    pub graph_root_blake3_hex: String,
    pub wit_contract: String,
}

fn is_nonzero_lower_hex_64(raw: &str) -> bool {
    raw.len() == 64
        && raw
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        && raw.bytes().any(|b| b != b'0')
}

/// Validates ABI version parity, non-zero `BLAKE3` digests, and `sharbh:core@2.0.0` contract.
pub fn validate_proof_bundle_ref(bundle: &ProofBundleRef) -> Result<(), String> {
    if bundle.abi_version != SRX_ABI_VERSION {
        return Err(format!(
            "proof bundle abi_version {} does not match SRX_ABI_VERSION {SRX_ABI_VERSION}",
            bundle.abi_version
        ));
    }
    if !is_nonzero_lower_hex_64(&bundle.artifact_blake3_hex) {
        return Err("invalid artifact_blake3_hex in ProofBundleRef".to_owned());
    }
    if !is_nonzero_lower_hex_64(&bundle.graph_root_blake3_hex) {
        return Err("invalid graph_root_blake3_hex in ProofBundleRef".to_owned());
    }
    if bundle.wit_contract != PROOF_WIT_CONTRACT_V2 {
        const MAX_ERR_TOKEN_BYTES: usize = 64;
        let scrubbed =
            crate::pqc_mtu::scrub_telemetry_record(&bundle.wit_contract).replace(['\n', '\t'], " ");
        let safe = if scrubbed.len() <= MAX_ERR_TOKEN_BYTES {
            scrubbed
        } else {
            let mut end = MAX_ERR_TOKEN_BYTES;
            while !scrubbed.is_char_boundary(end) {
                end -= 1;
            }
            let mut out = scrubbed[..end].to_owned();
            out.push_str("...");
            out
        };
        return Err(format!(
            "proof bundle wit_contract '{safe}' != '{PROOF_WIT_CONTRACT_V2}'"
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proof_bundle_ref_enforces_abi_digests_and_wit_contract() {
        let ok = ProofBundleRef {
            abi_version: SRX_ABI_VERSION,
            artifact_blake3_hex: "a".repeat(64),
            graph_root_blake3_hex: "b".repeat(64),
            wit_contract: PROOF_WIT_CONTRACT_V2.to_owned(),
        };
        assert!(validate_proof_bundle_ref(&ok).is_ok());

        let mut bad_abi = ok.clone();
        bad_abi.abi_version = SRX_ABI_VERSION + 1;
        assert!(validate_proof_bundle_ref(&bad_abi).is_err());

        let mut zero_art = ok.clone();
        zero_art.artifact_blake3_hex = "0".repeat(64);
        assert!(validate_proof_bundle_ref(&zero_art).is_err());

        let mut bad_wit = ok;
        bad_wit.wit_contract = "sharbh:core@1.0.0".to_owned();
        assert!(validate_proof_bundle_ref(&bad_wit).is_err());

        bad_wit.wit_contract = "\x1b[31m\u{202E}sk_live_wit_canary".to_owned();
        let wit_err = validate_proof_bundle_ref(&bad_wit)
            .err()
            .unwrap_or_default();
        assert!(wit_err.contains("[REDACTED:K-INV-12]"), "{wit_err}");
        assert!(!wit_err.contains("wit_canary"), "{wit_err}");
        assert!(!wit_err.contains('\x1b') && !wit_err.contains('\u{202E}'));
    }

    #[test]
    fn validate_seam_spec_catches_case_and_whitespace_secret_and_op_bypasses() {
        let bad = BridgeSeamSpec {
            kind: BridgeCrate::TransportStream,
            seam_name: "test_seam",
            handle_type: "TestHandle",
            prohibited_note: "none",
            structs: vec![PodStructSpec {
                name: "mysecret_box",
                fields: vec![PodField {
                    name: "apiSecretKey",
                    ty: PodTy::U64,
                }],
            }],
            ops: vec![BridgeOpSpec {
                name: "Copy_Secret_Batch",
                params: vec![BridgeParam {
                    name: "payload",
                    sn_ty: "Secret <U64>",
                    c_ty: "uint64_t",
                    rust_ty: "u64",
                }],
                ret_sn: "secret <U32>",
                ret_c: "uint32_t",
                ret_rust: "u32",
                effects: vec!["Io"],
                is_batched: true,
            }],
        };
        let errs = validate_seam_spec(&bad).err().unwrap_or_default();
        assert!(
            errs.len() >= 5,
            "expected all 5 case/whitespace bypasses rejected, got: {errs:?}"
        );
    }

    #[test]
    fn validate_seam_spec_rejects_injection_duplicates_unknown_effects_and_no_secret_bypass() {
        let injected = BridgeSeamSpec {
            kind: BridgeCrate::TransportStream,
            seam_name: "Bad-Seam",
            handle_type: "TestHandle",
            prohibited_note: "none",
            structs: vec![
                PodStructSpec {
                    name: "api_secret_no_secret",
                    fields: vec![
                        PodField {
                            name: "x; evil",
                            ty: PodTy::U64,
                        },
                        PodField {
                            name: "x; evil",
                            ty: PodTy::U32,
                        },
                    ],
                },
                PodStructSpec {
                    name: "api_secret_no_secret",
                    fields: vec![PodField {
                        name: "my_secret_no_secret",
                        ty: PodTy::U32,
                    }],
                },
            ],
            ops: vec![
                BridgeOpSpec {
                    name: "op_a",
                    params: vec![
                        BridgeParam {
                            name: "p1",
                            sn_ty: "U32",
                            c_ty: "foo; bar",
                            rust_ty: "u32",
                        },
                        BridgeParam {
                            name: "p1",
                            sn_ty: "U32",
                            c_ty: "uint32_t",
                            rust_ty: "u32",
                        },
                    ],
                    ret_sn: "U32",
                    ret_c: "uint32_t",
                    ret_rust: "u32",
                    effects: vec!["Io", "Io", "Io}\nfn evil()"],
                    is_batched: true,
                },
                BridgeOpSpec {
                    name: "op_a",
                    params: vec![],
                    ret_sn: "U32\n",
                    ret_c: "uint32_t",
                    ret_rust: "u32",
                    effects: vec![],
                    is_batched: true,
                },
            ],
        };
        let errs = validate_seam_spec(&injected).err().unwrap_or_default();
        assert!(errs.iter().any(|e| e.contains("lowercase ASCII")));
        assert!(errs.iter().any(|e| e.contains("Duplicate struct")));
        assert!(errs.iter().any(|e| e.contains("Duplicate field")));
        assert!(errs.iter().any(|e| e.contains("Duplicate operation")));
        assert!(errs.iter().any(|e| e.contains("Duplicate parameter")));
        assert!(errs.iter().any(|e| e.contains("duplicate effect")));
        assert!(errs.iter().any(|e| e.contains("unknown effect")));
        assert!(errs.iter().any(|e| e.contains("foo; bar")));
        assert!(errs.iter().any(|e| e.contains("plaintext secret")));
        assert!(errs.iter().any(|e| e.contains("cannot carry Secret<T>")));
    }

    #[test]
    fn validate_seam_spec_rejects_malformed_types_keywords_reserved_names_and_helper_collisions() {
        let bad = BridgeSeamSpec {
            kind: BridgeCrate::Ropey,
            seam_name: "nul",
            handle_type: "Handle\u{202E}",
            prohibited_note: "   ",
            structs: vec![PodStructSpec {
                name: "struct",
                fields: vec![PodField {
                    name: "return",
                    ty: PodTy::U32,
                }],
            }],
            ops: vec![
                BridgeOpSpec {
                    name: "nul_abi_version",
                    params: vec![
                        BridgeParam {
                            name: "fn",
                            sn_ty: "U32 foo",
                            c_ty: "foo::bar",
                            rust_ty: "::bad::",
                        },
                        BridgeParam {
                            name: "zw",
                            sn_ty: "Secret\u{200B}<U64>",
                            c_ty: "123bad",
                            rust_ty: ":",
                        },
                    ],
                    ret_sn: "123",
                    ret_c: "uint32_t  extra",
                    ret_rust: "u32 extra",
                    effects: vec![],
                    is_batched: true,
                },
                BridgeOpSpec {
                    name: "match",
                    params: vec![],
                    ret_sn: "U32",
                    ret_c: "uint32_t",
                    ret_rust: "u32",
                    effects: vec![],
                    is_batched: true,
                },
            ],
        };
        let errs = validate_seam_spec(&bad).err().unwrap_or_default();
        assert!(errs.iter().any(|e| e.contains("Seam name 'nul'")));
        assert!(errs.iter().any(|e| e.contains("handle_type")));
        assert!(errs.iter().any(|e| e.contains("prohibited_note")));
        assert!(
            errs.iter()
                .any(|e| e.contains("Struct 'struct'") && e.contains("reserved"))
        );
        assert!(
            errs.iter()
                .any(|e| e.contains("Field 'struct.return'") && e.contains("reserved"))
        );
        assert!(
            errs.iter()
                .any(|e| e.contains("generated ABI version helper"))
        );
        assert!(
            errs.iter()
                .any(|e| e.contains("Operation 'match'") && e.contains("reserved"))
        );
        assert!(
            errs.iter()
                .any(|e| e.contains("Parameter 'nul_abi_version.fn'") && e.contains("reserved"))
        );
        assert!(errs.iter().any(|e| e.contains("Secret<T>")));
        assert!(
            errs.iter()
                .any(|e| e.contains("invalid ABI type spelling 'U32 foo'"))
        );
        assert!(
            errs.iter()
                .any(|e| e.contains("invalid ABI type spelling 'foo::bar'"))
        );
        assert!(
            errs.iter()
                .any(|e| e.contains("invalid ABI type spelling '::bad::'"))
        );
        assert!(
            errs.iter()
                .any(|e| e.contains("invalid ABI type spelling '123bad'"))
        );
        assert!(
            errs.iter()
                .any(|e| e.contains("invalid ABI type spelling ':'"))
        );
        assert!(errs.iter().any(|e| e.contains("Return type '123'")));
        assert!(
            errs.iter()
                .any(|e| e.contains("Return type 'uint32_t  extra'"))
        );
        assert!(errs.iter().any(|e| e.contains("Return type 'u32 extra'")));

        assert_eq!(align_up(usize::MAX, 8), usize::MAX);
    }

    #[test]
    fn validate_seam_spec_rejects_c23_and_cpp23_keywords() {
        let bad = BridgeSeamSpec {
            kind: BridgeCrate::Ropey,
            seam_name: "c23kw",
            handle_type: "Handle",
            prohibited_note: "no secrets",
            structs: vec![PodStructSpec {
                name: "nullptr",
                fields: vec![
                    PodField {
                        name: "constexpr",
                        ty: PodTy::U32,
                    },
                    PodField {
                        name: "class",
                        ty: PodTy::U32,
                    },
                    PodField {
                        name: "template",
                        ty: PodTy::U32,
                    },
                ],
            }],
            ops: vec![BridgeOpSpec {
                name: "typeof_unqual",
                params: vec![
                    BridgeParam {
                        name: "bool",
                        sn_ty: "U32",
                        c_ty: "uint32_t",
                        rust_ty: "u32",
                    },
                    BridgeParam {
                        name: "thread_local",
                        sn_ty: "U32",
                        c_ty: "uint32_t",
                        rust_ty: "u32",
                    },
                    BridgeParam {
                        name: "_BitInt",
                        sn_ty: "U32",
                        c_ty: "uint32_t",
                        rust_ty: "u32",
                    },
                    BridgeParam {
                        name: "namespace",
                        sn_ty: "U32",
                        c_ty: "uint32_t",
                        rust_ty: "u32",
                    },
                    BridgeParam {
                        name: "requires",
                        sn_ty: "U32",
                        c_ty: "uint32_t",
                        rust_ty: "u32",
                    },
                    BridgeParam {
                        name: "operator",
                        sn_ty: "U32",
                        c_ty: "uint32_t",
                        rust_ty: "u32",
                    },
                ],
                ret_sn: "U32",
                ret_c: "uint32_t",
                ret_rust: "u32",
                effects: vec![],
                is_batched: true,
            }],
        };
        let errs = validate_seam_spec(&bad).err().unwrap_or_default();
        for needle in [
            "Struct 'nullptr'",
            "Field 'nullptr.constexpr'",
            "Field 'nullptr.class'",
            "Field 'nullptr.template'",
            "Operation 'typeof_unqual'",
            "Parameter 'typeof_unqual.bool'",
            "Parameter 'typeof_unqual.thread_local'",
            "Parameter 'typeof_unqual._BitInt'",
            "Parameter 'typeof_unqual.namespace'",
            "Parameter 'typeof_unqual.requires'",
            "Parameter 'typeof_unqual.operator'",
        ] {
            assert!(
                errs.iter()
                    .any(|e| e.contains(needle) && e.contains("C11/C23/C++23/Rust keyword")),
                "missing C23/C++23 keyword error for {needle}: {errs:?}"
            );
        }
    }

    #[test]
    fn validate_seam_spec_rejects_cf_format_chars_and_host_param_collisions() {
        for ch in [
            '\u{0600}',
            '\u{06DD}',
            '\u{070F}',
            '\u{0890}',
            '\u{08E2}',
            '\u{180B}',
            '\u{1BCA0}',
            '\u{1D173}',
        ] {
            assert!(
                is_invisible_or_format(ch),
                "expected Cf parity for U+{:04X}",
                ch as u32
            );
        }
        assert!(contains_secret_generic("Sec\u{1BCA0}ret<U32>"));
        assert!(has_control_or_invisible("Handle\u{180B}Id"));

        let bad = BridgeSeamSpec {
            kind: BridgeCrate::Ropey,
            seam_name: "param_collision_demo",
            handle_type: "DemoHandle",
            prohibited_note: "none",
            structs: vec![PodStructSpec {
                name: "DemoPod",
                fields: vec![PodField {
                    name: "val",
                    ty: PodTy::U32,
                }],
            }],
            ops: vec![BridgeOpSpec {
                name: "demo_dispatch",
                params: vec![
                    BridgeParam {
                        name: "caller_abi",
                        sn_ty: "U32",
                        c_ty: "uint32_t",
                        rust_ty: "u32",
                    },
                    BridgeParam {
                        name: "host",
                        sn_ty: "U32",
                        c_ty: "uint32_t",
                        rust_ty: "u32",
                    },
                ],
                ret_sn: "U32",
                ret_c: "uint32_t",
                ret_rust: "u32",
                effects: vec![],
                is_batched: true,
            }],
        };
        let errs = validate_seam_spec(&bad).err().unwrap_or_default();
        assert!(
            errs.iter()
                .any(|e| e.contains("caller_abi") && e.contains("collides"))
        );
        assert!(
            errs.iter()
                .any(|e| e.contains("host") && e.contains("collides"))
        );
    }

    #[test]
    fn windows_reserved_device_names_cover_conin_conout_zero_ports_and_trailing_spaces() {
        for bad in [
            "CONIN$",
            "conin$.txt",
            "CONOUT$",
            "conout$.h",
            "COM0",
            "LPT0",
            "con .txt",
            "nul   .sn",
        ] {
            assert!(
                is_windows_reserved_name(bad),
                "expected reserved Windows device name: {bad:?}"
            );
        }
        assert!(!is_windows_reserved_name("console"));
        assert!(!is_windows_reserved_name("com10"));
    }
}
