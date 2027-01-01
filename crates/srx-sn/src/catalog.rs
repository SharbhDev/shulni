//! Source-verified catalog of `srx-sn` subcommands, diagnostics, crates, and env vars.
//!
//! Exports flat, lexicographically sorted `schema: 1` records for `.srx/reference-facts.yaml`.

use crate::frontend::FixKind;

/// Shipped CLI subcommand descriptor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SubcommandSpec {
    pub binary: &'static str,
    pub name: &'static str,
    pub anchor: &'static str,
    pub maturity: &'static str,
    pub flags: &'static [&'static str],
    pub summary: &'static str,
}

/// Compiler diagnostic descriptor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DiagSpec {
    pub code: &'static str,
    pub category: &'static str,
    pub fix_kind: FixKind,
    pub maturity: &'static str,
    pub summary: &'static str,
}

/// Shipped crate descriptor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CrateSpec {
    pub name: &'static str,
    pub zero_dep: bool,
    pub maturity: &'static str,
    pub summary: &'static str,
}

/// Environment variable descriptor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EnvSpec {
    pub name: &'static str,
    pub maturity: &'static str,
    pub summary: &'static str,
}

/// Process exit codes for `srx-sn`.
pub const EXIT_CODES: &[(u8, &str)] = &[
    (0, "Pass"),
    (1, "Compile error"),
    (2, "Stale edit-CAS handle"),
    (3, "I/O or CLI error"),
];

/// All 24 shipped `srx-sn` CLI subcommands.
pub const SUBCOMMANDS: &[SubcommandSpec] = &[
    SubcommandSpec {
        binary: "srx-sn",
        name: "fmt",
        anchor: "srx-sn-fmt",
        maturity: "shipped",
        flags: &["--check"],
        summary: "Format one or more .sn source files or verify canonical formatting.",
    },
    SubcommandSpec {
        binary: "srx-sn",
        name: "fix",
        anchor: "srx-sn-fix",
        maturity: "shipped",
        flags: &["--dry-run", "--json"],
        summary: "Apply mechanical fixes to one or more .sn source files.",
    },
    SubcommandSpec {
        binary: "srx-sn",
        name: "check",
        anchor: "srx-sn-check",
        maturity: "shipped",
        flags: &[
            "--cache-dir",
            "--json",
            "--max-diagnostics",
            "--no-diag-cap",
            "--profile",
        ],
        summary: "Parse, type-check, and effect-check one .sn source file.",
    },
    SubcommandSpec {
        binary: "srx-sn",
        name: "emit-c11",
        anchor: "srx-sn-emit-c11",
        maturity: "shipped",
        flags: &[
            "--abi-dir",
            "--contracts",
            "--debug-info",
            "--emit-trap-shim",
            "--max-diagnostics",
            "--no-diag-cap",
            "--out-dir",
            "--profile",
            "--trap-sink",
        ],
        summary: "Emit strict ISO C11 source and ABI headers for one .sn module.",
    },
    SubcommandSpec {
        binary: "srx-sn",
        name: "emit-wasm",
        anchor: "srx-sn-emit-wasm",
        maturity: "shipped",
        flags: &[
            "--contracts",
            "--debug-info",
            "--max-diagnostics",
            "--no-diag-cap",
            "--out-dir",
            "--preset",
            "--profile",
        ],
        summary: "Emit a wasm32 module for one .sn source file.",
    },
    SubcommandSpec {
        binary: "srx-sn",
        name: "pkg-check",
        anchor: "srx-sn-pkg-check",
        maturity: "shipped",
        flags: &[
            "--cache-dir",
            "--depot",
            "--json",
            "--locked",
            "--max-diagnostics",
            "--no-diag-cap",
            "--profile",
            "--strict-caps",
        ],
        summary: "Validate a package manifest, dependencies, and module graph.",
    },
    SubcommandSpec {
        binary: "srx-sn",
        name: "pkg-lock",
        anchor: "srx-sn-pkg-lock",
        maturity: "shipped",
        flags: &["--check", "--depot"],
        summary: "Generate or verify the deterministic sn.lock lockfile.",
    },
    SubcommandSpec {
        binary: "srx-sn",
        name: "pkg-emit-c11",
        anchor: "srx-sn-pkg-emit-c11",
        maturity: "shipped",
        flags: &[
            "--abi-dir",
            "--contracts",
            "--debug-info",
            "--depot",
            "--emit-trap-shim",
            "--locked",
            "--max-diagnostics",
            "--no-diag-cap",
            "--out-dir",
            "--profile",
            "--trap-sink",
        ],
        summary: "Emit strict ISO C11 artifacts for a complete package graph.",
    },
    SubcommandSpec {
        binary: "srx-sn",
        name: "pkg-emit-wasm",
        anchor: "srx-sn-pkg-emit-wasm",
        maturity: "shipped",
        flags: &[
            "--contracts",
            "--debug-info",
            "--depot",
            "--locked",
            "--max-diagnostics",
            "--no-diag-cap",
            "--out-dir",
            "--preset",
            "--profile",
        ],
        summary: "Emit a wasm32 module for a complete package graph.",
    },
    SubcommandSpec {
        binary: "srx-sn",
        name: "cas-index",
        anchor: "srx-sn-cas-index",
        maturity: "shipped",
        flags: &["--cache-dir", "--epoch", "--profile"],
        summary: "Emit edit-CAS symbol handles and hashes for one .sn module.",
    },
    SubcommandSpec {
        binary: "srx-sn",
        name: "cas-patch",
        anchor: "srx-sn-cas-patch",
        maturity: "shipped",
        flags: &[
            "--batch-manifest",
            "--cache-dir",
            "--emit-candidate",
            "--epoch",
            "--expect-body-hash",
            "--expect-file-hash",
            "--expect-sig-hash",
            "--handle",
            "--json",
            "--lock-contracts",
            "--patch-file",
            "--profile",
            "--target",
        ],
        summary: "Apply a guarded edit-CAS patch against verified symbol hashes.",
    },
    SubcommandSpec {
        binary: "srx-sn",
        name: "map-trap",
        anchor: "srx-sn-map-trap",
        maturity: "shipped",
        flags: &[
            "--fault",
            "--func-index",
            "--line",
            "--map",
            "--map-dir",
            "--site",
            "--symbol",
            "--wasm-offset",
        ],
        summary: "Resolve a C11 or wasm32 trap site back to a .sn source span.",
    },
    SubcommandSpec {
        binary: "srx-sn",
        name: "stdlib-index",
        anchor: "srx-sn-stdlib-index",
        maturity: "shipped",
        flags: &["--max-tokens"],
        summary: "Export the compact G15 standard library index YAML.",
    },
    SubcommandSpec {
        binary: "srx-sn",
        name: "guide",
        anchor: "srx-sn-guide",
        maturity: "shipped",
        flags: &["--json"],
        summary: "Print the token-budgeted Shulni language guide for agents.",
    },
    SubcommandSpec {
        binary: "srx-sn",
        name: "inspect-wave",
        anchor: "srx-sn-inspect-wave",
        maturity: "shipped",
        flags: &["--json", "--stem", "--stdin-name"],
        summary: "Inspect a wave module or snippet and emit C11, sidecar, and diagnostics JSON.",
    },
    SubcommandSpec {
        binary: "srx-sn",
        name: "grammar-ebnf",
        anchor: "srx-sn-grammar-ebnf",
        maturity: "shipped",
        flags: &["--gbnf"],
        summary: "Export the live llguidance Lark EBNF or GBNF grammar.",
    },
    SubcommandSpec {
        binary: "srx-sn",
        name: "graph",
        anchor: "srx-sn-graph",
        maturity: "shipped",
        flags: &["--check", "--depot-dir", "--format", "--json", "--out-dir"],
        summary: "Print the function call graph and SCC summary for one module.",
    },
    SubcommandSpec {
        binary: "srx-sn",
        name: "budget",
        anchor: "srx-sn-budget",
        maturity: "shipped",
        flags: &[
            "--json",
            "--max-frame-bytes",
            "--max-sram-bytes",
            "--profile",
        ],
        summary: "Check static stack-frame and SRAM budgets for one module.",
    },
    SubcommandSpec {
        binary: "srx-sn",
        name: "fix-plan",
        anchor: "srx-sn-fix-plan",
        maturity: "shipped",
        flags: &["--json"],
        summary: "Print an ordered mechanical fix plan for one .sn module.",
    },
    SubcommandSpec {
        binary: "srx-sn",
        name: "repo-map",
        anchor: "srx-sn-repo-map",
        maturity: "shipped",
        flags: &["--json", "--max-tokens", "--seed"],
        summary: "Emit a token-bounded dependency map of a Shulni directory.",
    },
    SubcommandSpec {
        binary: "srx-sn",
        name: "mcp",
        anchor: "srx-sn-mcp",
        maturity: "shipped",
        flags: &["--cache-dir"],
        summary: "Run the stdio MCP tool server backed by srx-sn.",
    },
    SubcommandSpec {
        binary: "srx-sn",
        name: "worker",
        anchor: "srx-sn-worker",
        maturity: "shipped",
        flags: &[
            "--depot",
            "--max-cache-bytes",
            "--profile",
            "--stdio",
            "--timeout-ms",
        ],
        summary: "Run the bounded 3-op framed stdio compiler worker for sn-lsp.",
    },
    SubcommandSpec {
        binary: "srx-sn",
        name: "frontier-encode",
        anchor: "srx-sn-frontier-encode",
        maturity: "shipped",
        flags: &["--json", "--out"],
        summary: "Encode a SyncFrontierWaterline TOML file into Base45 QR frames.",
    },
    SubcommandSpec {
        binary: "srx-sn",
        name: "frontier-decode",
        anchor: "srx-sn-frontier-decode",
        maturity: "shipped",
        flags: &["--json", "--out"],
        summary: "Decode Base45 QR frames into a validated SyncFrontierWaterline TOML file.",
    },
];

/// Shipped `cargo xtask` commands referenced by `learn/` docs.
pub const XTASK_SUBCOMMANDS: &[SubcommandSpec] = &[
    SubcommandSpec {
        binary: "cargo",
        name: "xtask agents check",
        anchor: "cargo-xtask-agents-check",
        maturity: "shipped",
        flags: &[],
        summary: "Verify projected agent configs match canonical .agents sources.",
    },
    SubcommandSpec {
        binary: "cargo",
        name: "xtask docs check",
        anchor: "cargo-xtask-docs-check",
        maturity: "shipped",
        flags: &[],
        summary: "Run doc headers, links, ASD-STE100, and refcheck checks offline.",
    },
    SubcommandSpec {
        binary: "cargo",
        name: "xtask gates check",
        anchor: "cargo-xtask-gates-check",
        maturity: "shipped",
        flags: &[],
        summary: "Validate .srx/gates.yaml and zero-entitlement invariants.",
    },
    SubcommandSpec {
        binary: "cargo",
        name: "xtask install-hooks",
        anchor: "cargo-xtask-install-hooks",
        maturity: "shipped",
        flags: &[],
        summary: "Configure Git core.hooksPath to use .githooks.",
    },
    SubcommandSpec {
        binary: "cargo",
        name: "xtask learn",
        anchor: "cargo-xtask-learn",
        maturity: "shipped",
        flags: &["--all", "--json"],
        summary: "Run local onboarding katas in gitignored .srx/learn-scratch/.",
    },
    SubcommandSpec {
        binary: "cargo",
        name: "xtask site check",
        anchor: "cargo-xtask-site-check",
        maturity: "shipped",
        flags: &[],
        summary: "Build and verify website and gh-pages static outputs.",
    },
];

/// Shipped Shulni crates exported into `.srx/reference-facts.yaml`.
pub const CRATES: &[CrateSpec] = &[
    CrateSpec {
        name: "sn-base",
        zero_dep: true,
        maturity: "shipped",
        summary: "Arena, lease, slab, and cryptographic primitive base library.",
    },
    CrateSpec {
        name: "sn-bridge",
        zero_dep: true,
        maturity: "shipped",
        summary: "Typed host-to-Shulni ABI bridge helpers.",
    },
    CrateSpec {
        name: "sn-lsp",
        zero_dep: true,
        maturity: "shipped",
        summary: "Stdio Language Server Protocol frontend backed by srx-sn.",
    },
    CrateSpec {
        name: "sn-reg",
        zero_dep: true,
        maturity: "shipped",
        summary: "Local signed package registry and depot helpers.",
    },
    CrateSpec {
        name: "sn-site",
        zero_dep: false,
        maturity: "shipped",
        summary: "Static documentation and reference site generator for shulni.dev.",
    },
    CrateSpec {
        name: "sn-sys",
        zero_dep: true,
        maturity: "shipped",
        summary: "Minimal OS and platform abstraction layer for Shulni runtimes.",
    },
    CrateSpec {
        name: "sn-verify",
        zero_dep: true,
        maturity: "shipped",
        summary: "Independent verification oracle for Shulni artifacts.",
    },
    CrateSpec {
        name: "sn-xtask",
        zero_dep: true,
        maturity: "shipped",
        summary: "Zero-dependency build, hook, docs, and refcheck automation crate.",
    },
    CrateSpec {
        name: "srx-sn",
        zero_dep: true,
        maturity: "shipped",
        summary: "Zero-dependency Stage 1 bootstrap compiler with C11 and wasm32 backends.",
    },
];

/// Shipped environment variables exported into `.srx/reference-facts.yaml`.
pub const ENV_VARS: &[EnvSpec] = &[
    EnvSpec {
        name: "SRX_SN_BIN",
        maturity: "shipped",
        summary: "Path to pinned srx-sn binary for optional Wave 2/3 parity.",
    },
    EnvSpec {
        name: "SRX_UPDATE_FACTS",
        maturity: "shipped",
        summary: "Rewrite .srx/reference-facts.yaml during reference_facts golden test.",
    },
];

// Diagnostic code constants shared by compiler stages and `DIAG_CODES`.
pub const DIAG_C11_BAD_METHOD: &str = "C11_BAD_METHOD";
pub const DIAG_C11_BAD_TRY: &str = "C11_BAD_TRY";
pub const DIAG_C11_CONTRACT_TRAP_MCU: &str = "C11_CONTRACT_TRAP_MCU";
pub const DIAG_C11_FLOAT_COND: &str = "C11_FLOAT_COND";
pub const DIAG_C11_FLOAT_OP: &str = "C11_FLOAT_OP";
pub const DIAG_C11_FLOAT_TO_INT: &str = "C11_FLOAT_TO_INT";
pub const DIAG_C11_IDENT_KEYWORD: &str = "C11_IDENT_KEYWORD";
pub const DIAG_C11_NO_CRYPTO: &str = "C11_NO_CRYPTO";
pub const DIAG_C11_TAG_COLLISION: &str = "C11_TAG_COLLISION";
pub const DIAG_C11_TRAP_SITE_LIMIT: &str = "C11_TRAP_SITE_LIMIT";
pub const DIAG_C11_TYPE_MISMATCH: &str = "C11_TYPE_MISMATCH";

pub const DIAG_CAS_EFFECT_LOCKED: &str = "CAS_EFFECT_LOCKED";
pub const DIAG_CAS_LOCK_SPLICE: &str = "CAS_LOCK_SPLICE";
pub const DIAG_CAS_OVERLAP: &str = "CAS_OVERLAP";
pub const DIAG_CAS_SIBLING_DRIFT: &str = "CAS_SIBLING_DRIFT";
pub const DIAG_CAS_SIGNATURE_LOCKED: &str = "CAS_SIGNATURE_LOCKED";
pub const DIAG_CAS_SPLIT_REQUIRED: &str = "CAS_SPLIT_REQUIRED";
pub const DIAG_CAS_STALE_HANDLE: &str = "CAS_STALE_HANDLE";

pub const DIAG_CONTRACT_IMPURE: &str = "CONTRACT_IMPURE";
pub const DIAG_CONTRACT_LOCKED: &str = "CONTRACT_LOCKED";
pub const DIAG_CONTRACT_MUTATED_PARAM: &str = "CONTRACT_MUTATED_PARAM";
pub const DIAG_CONTRACT_NOT_BOOL: &str = "CONTRACT_NOT_BOOL";
pub const DIAG_CONTRACT_SHADOW_RESULT: &str = "CONTRACT_SHADOW_RESULT";
pub const DIAG_CONTRACT_UNBOUND_IDENT: &str = "CONTRACT_UNBOUND_IDENT";
pub const DIAG_CONTRACT_UNIT_RESULT: &str = "CONTRACT_UNIT_RESULT";
pub const DIAG_CONTRACT_UNSUPPORTED_EXPR: &str = "CONTRACT_UNSUPPORTED_EXPR";

pub const DIAG_DEPOT_INVALID: &str = "DEPOT_INVALID";
pub const DIAG_DEPOT_MISMATCH: &str = "DEPOT_MISMATCH";
pub const DIAG_DEPOT_MISSING_DEP: &str = "DEPOT_MISSING_DEP";
pub const DIAG_DEPOT_NOT_MCU_READY: &str = "DEPOT_NOT_MCU_READY";
pub const DIAG_DEPOT_TAMPER: &str = "DEPOT_TAMPER";

pub const DIAG_EFF_CEILING_EXCEEDED: &str = "EFF_CEILING_EXCEEDED";
pub const DIAG_EFF_LEAK: &str = "EFF_LEAK";

pub const DIAG_EXTERN_ATTRS_LOCKED: &str = "EXTERN_ATTRS_LOCKED";
pub const DIAG_EXTERN_CONFLICT: &str = "EXTERN_CONFLICT";
pub const DIAG_EXTERN_FORBIDDEN: &str = "EXTERN_FORBIDDEN";

pub const DIAG_FMT_DRIFT: &str = "FMT_DRIFT";

pub const DIAG_GEN_ARITY: &str = "GEN_ARITY";
pub const DIAG_GEN_BOUND_UNSAT: &str = "GEN_BOUND_UNSAT";
pub const DIAG_GEN_CONST_ARG: &str = "GEN_CONST_ARG";
pub const DIAG_GEN_DUP_IMPL: &str = "GEN_DUP_IMPL";
pub const DIAG_GEN_IMPL_EFFECT: &str = "GEN_IMPL_EFFECT";
pub const DIAG_GEN_IMPL_MISSING: &str = "GEN_IMPL_MISSING";
pub const DIAG_GEN_IMPL_SIG: &str = "GEN_IMPL_SIG";
pub const DIAG_GEN_MONO_BUDGET: &str = "GEN_MONO_BUDGET";
pub const DIAG_GEN_MONO_DEPTH: &str = "GEN_MONO_DEPTH";
pub const DIAG_GEN_MONO_TYPE_SIZE: &str = "GEN_MONO_TYPE_SIZE";
pub const DIAG_GEN_UNKNOWN_INTERFACE: &str = "GEN_UNKNOWN_INTERFACE";
pub const DIAG_GEN_UNRESOLVED_TYPE: &str = "GEN_UNRESOLVED_TYPE";

pub const DIAG_IR_BAD_METHOD: &str = "IR_BAD_METHOD";
pub const DIAG_IR_BAD_TRY: &str = "IR_BAD_TRY";
pub const DIAG_IR_BOOL_TO_INT: &str = "IR_BOOL_TO_INT";
pub const DIAG_IR_CALL_ARITY: &str = "IR_CALL_ARITY";
pub const DIAG_IR_FLOAT_COND: &str = "IR_FLOAT_COND";
pub const DIAG_IR_FLOAT_OP: &str = "IR_FLOAT_OP";
pub const DIAG_IR_FLOAT_TO_INT: &str = "IR_FLOAT_TO_INT";
pub const DIAG_IR_INT_NARROW: &str = "IR_INT_NARROW";
pub const DIAG_IR_INT_RANGE: &str = "IR_INT_RANGE";
pub const DIAG_IR_INT_TO_FLOAT: &str = "IR_INT_TO_FLOAT";
pub const DIAG_IR_LOOP_CTRL: &str = "IR_LOOP_CTRL";
pub const DIAG_IR_MATCH_EXHAUSTIVE: &str = "IR_MATCH_EXHAUSTIVE";
pub const DIAG_IR_RESERVED_NAME: &str = "IR_RESERVED_NAME";
pub const DIAG_IR_TYPE_MISMATCH: &str = "IR_TYPE_MISMATCH";
pub const DIAG_IR_UNKNOWN_FN: &str = "IR_UNKNOWN_FN";
pub const DIAG_IR_UNKNOWN_IDENT: &str = "IR_UNKNOWN_IDENT";
pub const DIAG_IR_UNKNOWN_TYPE: &str = "IR_UNKNOWN_TYPE";

pub const DIAG_LEX_BAD_CHAR: &str = "LEX_BAD_CHAR";
pub const DIAG_LEX_INT_LITERAL: &str = "LEX_INT_LITERAL";
pub const DIAG_LEX_INT_RANGE: &str = "LEX_INT_RANGE";
pub const DIAG_LEX_UNTERM_STR: &str = "LEX_UNTERM_STR";

pub const DIAG_MCU_INLINE_CAP: &str = "MCU_INLINE_CAP";
pub const DIAG_MCU_INLINE_WARN: &str = "MCU_INLINE_WARN";
pub const DIAG_MCU_REC: &str = "MCU_REC";

pub const DIAG_MECH_BUILTIN_USE: &str = "MECH_BUILTIN_USE";
pub const DIAG_MECH_LET_MUT: &str = "MECH_LET_MUT";
pub const DIAG_MECH_UNIT_TYPE: &str = "MECH_UNIT_TYPE";

pub const DIAG_MOD_CYCLE: &str = "MOD_CYCLE";
pub const DIAG_MOD_MANIFEST: &str = "MOD_MANIFEST";
pub const DIAG_MOD_NOT_FOUND: &str = "MOD_NOT_FOUND";
pub const DIAG_MOD_PATH_TRAVERSAL: &str = "MOD_PATH_TRAVERSAL";
pub const DIAG_MOD_PRIVATE: &str = "MOD_PRIVATE";
pub const DIAG_MOD_UNRESOLVED: &str = "MOD_UNRESOLVED";

pub const DIAG_PQC_PROFILE: &str = "PQC_PROFILE";

pub const DIAG_SN_ASSURE_TAINT: &str = "SN_ASSURE_TAINT";
pub const DIAG_SN_ASSURE_UNICODE: &str = "SN_ASSURE_UNICODE";
pub const DIAG_SN_ASSURE_WASM: &str = "SN_ASSURE_WASM";
pub const DIAG_SN_CONTRACT_FALLBACK_TYPE: &str = "SN_CONTRACT_FALLBACK_TYPE";
pub const DIAG_SN_DCE_EXPORT_COLLISION: &str = "SN_DCE_EXPORT_COLLISION";
pub const DIAG_SN_DCE_UNKNOWN_ROOT: &str = "SN_DCE_UNKNOWN_ROOT";
pub const DIAG_SN_CONTRACT_UNIT_FALLBACK: &str = "SN_CONTRACT_UNIT_FALLBACK";
pub const DIAG_SN_INV_01: &str = "SN_INV_01";
pub const DIAG_SN_IR_01: &str = "SN_IR_01";
pub const DIAG_SN_IR_02: &str = "SN_IR_02";
pub const DIAG_SN_IR_03: &str = "SN_IR_03";
pub const DIAG_SN_MEM_01: &str = "SN_MEM_01";
pub const DIAG_SN_MEM_02: &str = "SN_MEM_02";
pub const DIAG_SN_MEM_03: &str = "SN_MEM_03";
pub const DIAG_SN_MEM_04: &str = "SN_MEM_04";
pub const DIAG_SN_NO_TRAP_EXTERN_TRUST: &str = "SN_NO_TRAP_EXTERN_TRUST";
pub const DIAG_SN_NO_TRAP_REQUIRES_ELSE: &str = "SN_NO_TRAP_REQUIRES_ELSE";
pub const DIAG_SN_NO_TRAP_VIOLATION: &str = "SN_NO_TRAP_VIOLATION";

pub const DIAG_SYN_ARRAY_LEN: &str = "SYN_ARRAY_LEN";
pub const DIAG_SYN_ATTR: &str = "SYN_ATTR";
pub const DIAG_SYN_CONST_PARAM: &str = "SYN_CONST_PARAM";
pub const DIAG_SYN_CONTRACT_FALLBACK: &str = "SYN_CONTRACT_FALLBACK";
pub const DIAG_SYN_EFFECT: &str = "SYN_EFFECT";
pub const DIAG_SYN_EXPECTED: &str = "SYN_EXPECTED";
pub const DIAG_SYN_EXPR: &str = "SYN_EXPR";
pub const DIAG_SYN_EXTERN: &str = "SYN_EXTERN";
pub const DIAG_SYN_FORBIDDEN_KW: &str = "SYN_FORBIDDEN_KW";
pub const DIAG_SYN_IDENT: &str = "SYN_IDENT";
pub const DIAG_SYN_IFACE_METHOD: &str = "SYN_IFACE_METHOD";
pub const DIAG_SYN_IMPL_FOR: &str = "SYN_IMPL_FOR";
pub const DIAG_SYN_IMPL_METHOD: &str = "SYN_IMPL_METHOD";
pub const DIAG_SYN_ITEM: &str = "SYN_ITEM";
pub const DIAG_SYN_NEST_DEPTH: &str = "SYN_NEST_DEPTH";
pub const DIAG_SYN_PATTERN: &str = "SYN_PATTERN";
pub const DIAG_SYN_USE_PATH: &str = "SYN_USE_PATH";

pub const DIAG_WASM_ARRAY_TOO_LARGE: &str = "WASM_ARRAY_TOO_LARGE";
pub const DIAG_WASM_BAD_TRY: &str = "WASM_BAD_TRY";
pub const DIAG_WASM_EVAL_V1: &str = "WASM_EVAL_V1";
pub const DIAG_WASM_FLOAT_OP: &str = "WASM_FLOAT_OP";
pub const DIAG_WASM_FLOAT_TO_INT: &str = "WASM_FLOAT_TO_INT";
pub const DIAG_WASM_NO_CRYPTO: &str = "WASM_NO_CRYPTO";
pub const DIAG_WASM_RODATA_TOO_LARGE: &str = "WASM_RODATA_TOO_LARGE";
pub const DIAG_WASM_UNKNOWN_CALLEE: &str = "WASM_UNKNOWN_CALLEE";
pub const DIAG_SN_SECRET_WIT_EXPORT: &str = "E_SN_SECRET_WIT_EXPORT";

const fn d(
    code: &'static str,
    category: &'static str,
    fix_kind: FixKind,
    summary: &'static str,
) -> DiagSpec {
    DiagSpec {
        code,
        category,
        fix_kind,
        maturity: "shipped",
        summary,
    }
}

/// Complete catalog of runtime diagnostic codes emitted by `srx-sn`.
pub const DIAG_CODES: &[DiagSpec] = &[
    d(
        DIAG_C11_BAD_METHOD,
        "c11",
        FixKind::Mechanical,
        "Method call cannot be lowered by the C11 backend.",
    ),
    d(
        DIAG_C11_BAD_TRY,
        "c11",
        FixKind::Mechanical,
        "Try operator cannot be lowered by the C11 backend.",
    ),
    d(
        DIAG_C11_CONTRACT_TRAP_MCU,
        "c11",
        FixKind::CapabilityChange,
        "Trapping contract is forbidden on the MCU target profile.",
    ),
    d(
        DIAG_C11_FLOAT_COND,
        "c11",
        FixKind::Mechanical,
        "Condition expression uses a float type in C11 emit.",
    ),
    d(
        DIAG_C11_FLOAT_OP,
        "c11",
        FixKind::Mechanical,
        "Operator does not accept a float operand in C11 emit.",
    ),
    d(
        DIAG_C11_FLOAT_TO_INT,
        "c11",
        FixKind::Mechanical,
        "Implicit float-to-integer conversion is forbidden in C11 emit.",
    ),
    d(
        DIAG_C11_IDENT_KEYWORD,
        "c11",
        FixKind::Mechanical,
        "Public ABI identifier uses a reserved ISO C11/C23 keyword.",
    ),
    d(
        DIAG_C11_NO_CRYPTO,
        "c11",
        FixKind::PqcUnsafe,
        "Legacy or unsafe crypto primitive is forbidden in C11 emit.",
    ),
    d(
        DIAG_C11_TAG_COLLISION,
        "c11",
        FixKind::Mechanical,
        "Module or function 24-bit trap tag collided in C11 emit.",
    ),
    d(
        DIAG_C11_TRAP_SITE_LIMIT,
        "c11",
        FixKind::SplitRequired,
        "Function exceeds the maximum C11 trap-site table limit.",
    ),
    d(
        DIAG_C11_TYPE_MISMATCH,
        "c11",
        FixKind::Mechanical,
        "Expression type does not match target slot in C11 emit.",
    ),
    d(
        DIAG_CAS_EFFECT_LOCKED,
        "cas",
        FixKind::CapabilityChange,
        "Edit-CAS patch alters a locked effect row.",
    ),
    d(
        DIAG_CAS_LOCK_SPLICE,
        "cas",
        FixKind::ContractChange,
        "Edit-CAS patch splices across a contract lock boundary.",
    ),
    d(
        DIAG_CAS_OVERLAP,
        "cas",
        FixKind::StaleHandle,
        "Edit-CAS patch spans overlap; re-read the handles and send one span per handle.",
    ),
    d(
        DIAG_CAS_SIBLING_DRIFT,
        "cas",
        FixKind::ContractChange,
        "Sibling hash changed before edit-CAS commit.",
    ),
    d(
        DIAG_CAS_SIGNATURE_LOCKED,
        "cas",
        FixKind::SignatureWidening,
        "Edit-CAS patch alters a locked function signature.",
    ),
    d(
        DIAG_CAS_SPLIT_REQUIRED,
        "cas",
        FixKind::SplitRequired,
        "Edit-CAS patch exceeds the span limit; split it into smaller patches.",
    ),
    d(
        DIAG_CAS_STALE_HANDLE,
        "cas",
        FixKind::StaleHandle,
        "Edit-CAS handle or epoch is stale; re-read the module before the next patch.",
    ),
    d(
        DIAG_CONTRACT_IMPURE,
        "contract",
        FixKind::Mechanical,
        "Contract predicate calls an impure or forbidden operation.",
    ),
    d(
        DIAG_CONTRACT_LOCKED,
        "contract",
        FixKind::ContractChange,
        "Edit-CAS patch modifies a locked requires or ensures clause.",
    ),
    d(
        DIAG_CONTRACT_MUTATED_PARAM,
        "contract",
        FixKind::Mechanical,
        "Contract references a parameter mutated in the body.",
    ),
    d(
        DIAG_CONTRACT_NOT_BOOL,
        "contract",
        FixKind::Mechanical,
        "Contract predicate does not evaluate to Bool.",
    ),
    d(
        DIAG_CONTRACT_SHADOW_RESULT,
        "contract",
        FixKind::Mechanical,
        "Parameter or local shadows the reserved result binding.",
    ),
    d(
        DIAG_CONTRACT_UNBOUND_IDENT,
        "contract",
        FixKind::Mechanical,
        "Contract references an undeclared identifier.",
    ),
    d(
        DIAG_CONTRACT_UNIT_RESULT,
        "contract",
        FixKind::Mechanical,
        "Ensures clause references result on a Unit function.",
    ),
    d(
        DIAG_CONTRACT_UNSUPPORTED_EXPR,
        "contract",
        FixKind::Mechanical,
        "Expression form is unsupported inside a contract clause.",
    ),
    d(
        DIAG_DEPOT_INVALID,
        "pkg",
        FixKind::Mechanical,
        "Depot index file failed schema validation.",
    ),
    d(
        DIAG_DEPOT_MISMATCH,
        "pkg",
        FixKind::Mechanical,
        "Depot manifest name or version does not match package.",
    ),
    d(
        DIAG_DEPOT_MISSING_DEP,
        "pkg",
        FixKind::Mechanical,
        "Declared dependency is absent from sn.depot.yaml.",
    ),
    d(
        DIAG_DEPOT_NOT_MCU_READY,
        "pkg",
        FixKind::Mechanical,
        "Depot package is not marked mcu_ready for RP2350.",
    ),
    d(
        DIAG_DEPOT_TAMPER,
        "pkg",
        FixKind::CapabilityChange,
        "Depot entry digest or root boundary check failed.",
    ),
    d(
        DIAG_EFF_CEILING_EXCEEDED,
        "effect",
        FixKind::CapabilityChange,
        "Package exceeds its declared effect ceiling.",
    ),
    d(
        DIAG_EFF_LEAK,
        "effect",
        FixKind::SignatureWidening,
        "Function invokes an effect absent from its effect row.",
    ),
    d(
        DIAG_EXTERN_ATTRS_LOCKED,
        "cas",
        FixKind::CapabilityChange,
        "Edit-CAS patch modifies locked extern attributes.",
    ),
    d(
        DIAG_EXTERN_CONFLICT,
        "pkg",
        FixKind::CapabilityChange,
        "Conflicting extern declarations exist across modules.",
    ),
    d(
        DIAG_EXTERN_FORBIDDEN,
        "pkg",
        FixKind::CapabilityChange,
        "Module declares an extern symbol forbidden by policy.",
    ),
    d(
        DIAG_FMT_DRIFT,
        "inspect",
        FixKind::Mechanical,
        "Source file differs from canonical srx-sn fmt output.",
    ),
    d(
        DIAG_GEN_ARITY,
        "generics",
        FixKind::Mechanical,
        "Generic type or function argument count mismatches.",
    ),
    d(
        DIAG_GEN_BOUND_UNSAT,
        "generics",
        FixKind::SignatureWidening,
        "Type argument does not satisfy required interface bound.",
    ),
    d(
        DIAG_GEN_CONST_ARG,
        "generics",
        FixKind::Mechanical,
        "Const generic parameter received an invalid argument.",
    ),
    d(
        DIAG_GEN_DUP_IMPL,
        "generics",
        FixKind::Mechanical,
        "Duplicate interface implementation for target type.",
    ),
    d(
        DIAG_GEN_IMPL_EFFECT,
        "generics",
        FixKind::CapabilityChange,
        "Impl method effect row exceeds interface declaration.",
    ),
    d(
        DIAG_GEN_IMPL_MISSING,
        "generics",
        FixKind::Mechanical,
        "Impl block omits a required interface method.",
    ),
    d(
        DIAG_GEN_IMPL_SIG,
        "generics",
        FixKind::SignatureWidening,
        "Impl method signature differs from interface declaration.",
    ),
    d(
        DIAG_GEN_MONO_BUDGET,
        "generics",
        FixKind::SplitRequired,
        "Monomorphization exceeded the total instance budget.",
    ),
    d(
        DIAG_GEN_MONO_DEPTH,
        "generics",
        FixKind::SplitRequired,
        "Monomorphization exceeded the maximum nesting depth.",
    ),
    d(
        DIAG_GEN_MONO_TYPE_SIZE,
        "generics",
        FixKind::SplitRequired,
        "Monomorphized type name exceeded byte size limit.",
    ),
    d(
        DIAG_GEN_UNKNOWN_INTERFACE,
        "generics",
        FixKind::Mechanical,
        "Impl references an undeclared interface.",
    ),
    d(
        DIAG_GEN_UNRESOLVED_TYPE,
        "generics",
        FixKind::Mechanical,
        "Generic type reference could not be resolved.",
    ),
    d(
        DIAG_IR_BAD_METHOD,
        "ir",
        FixKind::Mechanical,
        "Method call is invalid for the receiver type.",
    ),
    d(
        DIAG_IR_BAD_TRY,
        "ir",
        FixKind::Mechanical,
        "Try operator requires a compatible Result or Option return.",
    ),
    d(
        DIAG_IR_BOOL_TO_INT,
        "ir",
        FixKind::Mechanical,
        "Bool cannot be used where an integer type is required.",
    ),
    d(
        DIAG_IR_CALL_ARITY,
        "ir",
        FixKind::Mechanical,
        "Function call argument count mismatches declaration.",
    ),
    d(
        DIAG_IR_FLOAT_COND,
        "ir",
        FixKind::Mechanical,
        "Condition expression cannot have a float type.",
    ),
    d(
        DIAG_IR_FLOAT_OP,
        "ir",
        FixKind::Mechanical,
        "Operator does not accept a float operand.",
    ),
    d(
        DIAG_IR_FLOAT_TO_INT,
        "ir",
        FixKind::Mechanical,
        "Implicit float-to-integer conversion is forbidden.",
    ),
    d(
        DIAG_IR_INT_NARROW,
        "ir",
        FixKind::Mechanical,
        "Lossy implicit integer conversion (narrowing or sign change) is forbidden.",
    ),
    d(
        DIAG_IR_INT_RANGE,
        "ir",
        FixKind::Mechanical,
        "Integer literal exceeds the target type range.",
    ),
    d(
        DIAG_IR_INT_TO_FLOAT,
        "ir",
        FixKind::Mechanical,
        "Implicit integer-to-float conversion can round the value.",
    ),
    d(
        DIAG_IR_LOOP_CTRL,
        "ir",
        FixKind::Mechanical,
        "Break or continue appears outside a loop.",
    ),
    d(
        DIAG_IR_MATCH_EXHAUSTIVE,
        "ir",
        FixKind::Mechanical,
        "Match expression omits one or more enum variants.",
    ),
    d(
        DIAG_IR_RESERVED_NAME,
        "ir",
        FixKind::Mechanical,
        "Function name gives a C symbol that the toolchain reserves.",
    ),
    d(
        DIAG_IR_TYPE_MISMATCH,
        "ir",
        FixKind::Mechanical,
        "Aggregate value does not have the target type.",
    ),
    d(
        DIAG_IR_UNKNOWN_FN,
        "ir",
        FixKind::Mechanical,
        "Call targets an undeclared function.",
    ),
    d(
        DIAG_IR_UNKNOWN_IDENT,
        "ir",
        FixKind::Mechanical,
        "Reference targets an undeclared identifier, field, or variant.",
    ),
    d(
        DIAG_IR_UNKNOWN_TYPE,
        "ir",
        FixKind::Mechanical,
        "Type annotation references an undeclared type.",
    ),
    d(
        DIAG_LEX_BAD_CHAR,
        "lex",
        FixKind::Mechanical,
        "Lexer encountered an unsupported character.",
    ),
    d(
        DIAG_LEX_INT_LITERAL,
        "lex",
        FixKind::Mechanical,
        "Integer literal syntax is invalid.",
    ),
    d(
        DIAG_LEX_INT_RANGE,
        "lex",
        FixKind::Mechanical,
        "Integer literal exceeds 64-bit range.",
    ),
    d(
        DIAG_LEX_UNTERM_STR,
        "lex",
        FixKind::Mechanical,
        "String literal is missing a closing quote.",
    ),
    d(
        DIAG_MCU_INLINE_CAP,
        "mcu",
        FixKind::SplitRequired,
        "MCU function exceeds hard inline stack-frame limit.",
    ),
    d(
        DIAG_MCU_INLINE_WARN,
        "mcu",
        FixKind::SplitRequired,
        "MCU function approaches inline stack-frame warning threshold.",
    ),
    d(
        DIAG_MCU_REC,
        "mcu",
        FixKind::SplitRequired,
        "Recursion is forbidden on the MCU target profile because the stack has no static bound.",
    ),
    d(
        DIAG_MECH_BUILTIN_USE,
        "inspect",
        FixKind::Mechanical,
        "Mechanical fix replaces deprecated builtin usage.",
    ),
    d(
        DIAG_MECH_LET_MUT,
        "inspect",
        FixKind::Mechanical,
        "Mechanical fix normalizes unnecessary mut binding.",
    ),
    d(
        DIAG_MECH_UNIT_TYPE,
        "inspect",
        FixKind::Mechanical,
        "Mechanical fix adds explicit Unit return annotation.",
    ),
    d(
        DIAG_MOD_CYCLE,
        "pkg",
        FixKind::SplitRequired,
        "Module or package import graph contains a cycle.",
    ),
    d(
        DIAG_MOD_MANIFEST,
        "pkg",
        FixKind::Mechanical,
        "Package manifest sn.toml failed validation.",
    ),
    d(
        DIAG_MOD_NOT_FOUND,
        "pkg",
        FixKind::Mechanical,
        "Declared module or dependency path does not exist.",
    ),
    d(
        DIAG_MOD_PATH_TRAVERSAL,
        "pkg",
        FixKind::CapabilityChange,
        "Module or dependency path escapes its allowed root.",
    ),
    d(
        DIAG_MOD_PRIVATE,
        "pkg",
        FixKind::SignatureWidening,
        "Import references a non-public symbol.",
    ),
    d(
        DIAG_MOD_UNRESOLVED,
        "pkg",
        FixKind::Mechanical,
        "Import path could not be resolved to an exported symbol.",
    ),
    d(
        DIAG_PQC_PROFILE,
        "pqc",
        FixKind::PqcUnsafe,
        "Source violates post-quantum cryptography profile rules.",
    ),
    d(
        DIAG_SN_ASSURE_TAINT,
        "assure",
        FixKind::CapabilityChange,
        "Untrusted input reaches a sensitive sink without sanitize or declassify.",
    ),
    d(
        DIAG_SN_ASSURE_UNICODE,
        "assure",
        FixKind::Mechanical,
        "Source contains a forbidden control or invisible Unicode character.",
    ),
    d(
        DIAG_SN_ASSURE_WASM,
        "assure",
        FixKind::Mechanical,
        "Emitted wasm32 module violates the Backend Tier 2 allowlist policy.",
    ),
    d(
        DIAG_SN_CONTRACT_FALLBACK_TYPE,
        "contract",
        FixKind::Mechanical,
        "Contract fallback expression type mismatches function return.",
    ),
    d(
        DIAG_SN_CONTRACT_UNIT_FALLBACK,
        "contract",
        FixKind::Mechanical,
        "Unit function cannot specify a contract fallback value.",
    ),
    d(
        DIAG_SN_DCE_EXPORT_COLLISION,
        "dce",
        FixKind::ContractChange,
        "Export prefix strip gives an empty, reserved, or duplicate wasm32 export name.",
    ),
    d(
        DIAG_SN_DCE_UNKNOWN_ROOT,
        "dce",
        FixKind::ContractChange,
        "Export root name is not a function in the module.",
    ),
    d(
        DIAG_SN_INV_01,
        "invariant",
        FixKind::PqcUnsafe,
        "Invariant forbids unsafe crypto, allocation, or bypass constructs.",
    ),
    d(
        DIAG_SN_IR_01,
        "effect",
        FixKind::SignatureWidening,
        "Undeclared effect call violates SN-IR-01.",
    ),
    d(
        DIAG_SN_IR_02,
        "ir",
        FixKind::SplitRequired,
        "Unbounded recursion or control flow violates SN-IR-02.",
    ),
    d(
        DIAG_SN_IR_03,
        "ir",
        FixKind::Mechanical,
        "Invalid IR lowering form violates SN-IR-03.",
    ),
    d(
        DIAG_SN_MEM_01,
        "memory",
        FixKind::Mechanical,
        "Buffer or arena usage violates SN-MEM-01.",
    ),
    d(
        DIAG_SN_MEM_02,
        "memory",
        FixKind::Mechanical,
        "Frame or slice lifetime violates SN-MEM-02.",
    ),
    d(
        DIAG_SN_MEM_03,
        "memory",
        FixKind::CapabilityChange,
        "Secret or lease boundary violates SN-MEM-03.",
    ),
    d(
        DIAG_SN_MEM_04,
        "memory",
        FixKind::PqcUnsafe,
        "Constant-time or zeroize boundary violates SN-MEM-04.",
    ),
    d(
        DIAG_SN_NO_TRAP_EXTERN_TRUST,
        "contract",
        FixKind::CapabilityChange,
        "No-trap function calls an untrusted extern symbol.",
    ),
    d(
        DIAG_SN_NO_TRAP_REQUIRES_ELSE,
        "contract",
        FixKind::Mechanical,
        "No-trap function with requires lacks an else fallback.",
    ),
    d(
        DIAG_SN_NO_TRAP_VIOLATION,
        "contract",
        FixKind::Mechanical,
        "No-trap function contains a trapping operation.",
    ),
    d(
        DIAG_SYN_ARRAY_LEN,
        "syntax",
        FixKind::Mechanical,
        "Array length expression is invalid.",
    ),
    d(
        DIAG_SYN_ATTR,
        "syntax",
        FixKind::Mechanical,
        "Item attribute syntax or value is invalid.",
    ),
    d(
        DIAG_SYN_CONST_PARAM,
        "syntax",
        FixKind::Mechanical,
        "Const generic parameter declaration is invalid.",
    ),
    d(
        DIAG_SYN_CONTRACT_FALLBACK,
        "syntax",
        FixKind::Mechanical,
        "Contract fallback clause syntax is invalid.",
    ),
    d(
        DIAG_SYN_EFFECT,
        "syntax",
        FixKind::CapabilityChange,
        "Effect row syntax or effect name is invalid.",
    ),
    d(
        DIAG_SYN_EXPECTED,
        "syntax",
        FixKind::Mechanical,
        "Parser expected a different token.",
    ),
    d(
        DIAG_SYN_EXPR,
        "syntax",
        FixKind::Mechanical,
        "Expression syntax is invalid.",
    ),
    d(
        DIAG_SYN_EXTERN,
        "syntax",
        FixKind::Mechanical,
        "Extern declaration syntax is invalid.",
    ),
    d(
        DIAG_SYN_FORBIDDEN_KW,
        "syntax",
        FixKind::Mechanical,
        "Source uses a reserved or forbidden keyword.",
    ),
    d(
        DIAG_SYN_IDENT,
        "syntax",
        FixKind::Mechanical,
        "Identifier syntax is invalid.",
    ),
    d(
        DIAG_SYN_IFACE_METHOD,
        "syntax",
        FixKind::Mechanical,
        "Interface method signature syntax is invalid.",
    ),
    d(
        DIAG_SYN_IMPL_FOR,
        "syntax",
        FixKind::Mechanical,
        "Impl header syntax is invalid.",
    ),
    d(
        DIAG_SYN_IMPL_METHOD,
        "syntax",
        FixKind::Mechanical,
        "Impl method syntax is invalid.",
    ),
    d(
        DIAG_SYN_ITEM,
        "syntax",
        FixKind::Mechanical,
        "Top-level item syntax is invalid.",
    ),
    d(
        DIAG_SYN_NEST_DEPTH,
        "syntax",
        FixKind::SplitRequired,
        "Syntax nesting depth exceeded the parser cap.",
    ),
    d(
        DIAG_SYN_PATTERN,
        "syntax",
        FixKind::Mechanical,
        "Match pattern syntax is invalid.",
    ),
    d(
        DIAG_SYN_USE_PATH,
        "syntax",
        FixKind::Mechanical,
        "Use import path syntax is invalid.",
    ),
    d(
        DIAG_WASM_ARRAY_TOO_LARGE,
        "wasm",
        FixKind::Mechanical,
        "Array allocation exceeds wasm32 emit limit.",
    ),
    d(
        DIAG_WASM_BAD_TRY,
        "wasm",
        FixKind::Mechanical,
        "Try operator cannot be lowered by the wasm32 backend.",
    ),
    d(
        DIAG_WASM_EVAL_V1,
        "wasm",
        FixKind::Mechanical,
        "Module does not satisfy the srx_eval_v1 zero-import MVP contract.",
    ),
    d(
        DIAG_WASM_FLOAT_OP,
        "wasm",
        FixKind::Mechanical,
        "Operator does not accept a float operand in wasm32 emit.",
    ),
    d(
        DIAG_WASM_FLOAT_TO_INT,
        "wasm",
        FixKind::Mechanical,
        "Implicit float-to-integer conversion is forbidden in wasm32 emit.",
    ),
    d(
        DIAG_WASM_NO_CRYPTO,
        "wasm",
        FixKind::PqcUnsafe,
        "Legacy or unsafe crypto primitive is forbidden in wasm32 emit.",
    ),
    d(
        DIAG_WASM_RODATA_TOO_LARGE,
        "wasm",
        FixKind::Mechanical,
        "Read-only data exceeds wasm32 emit limit.",
    ),
    d(
        DIAG_WASM_UNKNOWN_CALLEE,
        "wasm",
        FixKind::Mechanical,
        "Call targets an unknown callee in wasm32 emit.",
    ),
    d(
        DIAG_SN_SECRET_WIT_EXPORT,
        "wasm",
        FixKind::PqcUnsafe,
        "Secret<T> cannot cross an untrusted WIT export boundary (SN-INV-01).",
    ),
];

/// Render CLI usage line dynamically from [`SUBCOMMANDS`].
pub fn usage_line() -> String {
    let names: Vec<&str> = SUBCOMMANDS.iter().map(|s| s.name).collect();
    format!("Usage: srx-sn <{}> [args...]", names.join("|"))
}

/// Render flat, lexicographically sorted `schema: 1` records for `.srx/reference-facts.yaml`.
pub fn render_reference_facts_yaml() -> String {
    let mut cmds: Vec<&SubcommandSpec> =
        SUBCOMMANDS.iter().chain(XTASK_SUBCOMMANDS.iter()).collect();
    cmds.sort_by(|a, b| a.binary.cmp(b.binary).then_with(|| a.name.cmp(b.name)));

    let mut crates: Vec<&CrateSpec> = CRATES.iter().collect();
    crates.sort_by(|a, b| a.name.cmp(b.name));

    let mut diags: Vec<&DiagSpec> = DIAG_CODES.iter().collect();
    diags.sort_by(|a, b| a.code.cmp(b.code));

    let mut envs: Vec<&EnvSpec> = ENV_VARS.iter().collect();
    envs.sort_by(|a, b| a.name.cmp(b.name));

    let mut out = String::new();
    out.push_str("schema: 1\n");
    out.push_str("repo: shulni\n");
    out.push_str(&format!("version: \"{}\"\n", env!("CARGO_PKG_VERSION")));

    for c in cmds {
        let mut flags: Vec<&str> = c.flags.to_vec();
        flags.sort_unstable();
        out.push_str(&format!(
            "cmd: {}|{}|{}|{}|{}|{}\n",
            c.binary,
            c.name,
            c.anchor,
            c.maturity,
            flags.join(","),
            c.summary
        ));
    }
    for cr in crates {
        out.push_str(&format!(
            "crate: {}|{}|{}|{}\n",
            cr.name, cr.zero_dep, cr.maturity, cr.summary
        ));
    }
    for diag in diags {
        out.push_str(&format!(
            "diag: {}|{}|{}|{}|{}|{}\n",
            diag.code,
            diag.category,
            diag.fix_kind.as_str(),
            diag.fix_kind.auto_fixable(),
            diag.maturity,
            diag.summary
        ));
    }
    for e in envs {
        out.push_str(&format!("env: {}|{}|{}\n", e.name, e.maturity, e.summary));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{
        CRATES, DIAG_CODES, ENV_VARS, SUBCOMMANDS, XTASK_SUBCOMMANDS, render_reference_facts_yaml,
    };
    use std::collections::BTreeSet;

    fn has_bad_char(s: &str) -> bool {
        s.contains('|') || s.contains('\n') || s.contains('\r') || s.chars().any(char::is_control)
    }

    #[test]
    fn catalog_entries_are_unique_and_pipe_safe() {
        let mut cmd_keys = BTreeSet::new();
        for c in SUBCOMMANDS.iter().chain(XTASK_SUBCOMMANDS.iter()) {
            assert!(
                cmd_keys.insert((c.binary, c.name)),
                "duplicate cmd {}",
                c.name
            );
            assert!(!has_bad_char(c.summary), "bad summary on {}", c.name);
        }
        let mut crate_keys = BTreeSet::new();
        for cr in CRATES {
            assert!(crate_keys.insert(cr.name), "duplicate crate {}", cr.name);
            assert!(!has_bad_char(cr.summary), "bad summary on {}", cr.name);
        }
        let mut diag_keys = BTreeSet::new();
        for diag in DIAG_CODES {
            assert!(diag_keys.insert(diag.code), "duplicate diag {}", diag.code);
            assert!(!has_bad_char(diag.summary), "bad summary on {}", diag.code);
        }
        let mut env_keys = BTreeSet::new();
        for e in ENV_VARS {
            assert!(env_keys.insert(e.name), "duplicate env {}", e.name);
            assert!(!has_bad_char(e.summary), "bad summary on {}", e.name);
        }
        assert_eq!(SUBCOMMANDS.len(), 24);
        let yaml = render_reference_facts_yaml();
        assert!(yaml.starts_with("schema: 1\nrepo: shulni\n"));
    }
}
