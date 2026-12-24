use crate::error::SiteError;
use srx_sn::{c11, cas, check_source, sha256};
use std::fs::{self, OpenOptions};
use std::io::{self, Read};
use std::path::Path;

const MAX_WAVE_SOURCE_BYTES: u64 = 4 * 1024 * 1024;

#[cfg(unix)]
const fn unix_o_nofollow() -> i32 {
    #[cfg(any(
        target_os = "macos",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "ios"
    ))]
    {
        0x0100
    }
    #[cfg(all(target_os = "linux", any(target_arch = "aarch64", target_arch = "arm")))]
    {
        0o100000
    }
    #[cfg(all(
        target_os = "linux",
        not(any(target_arch = "aarch64", target_arch = "arm"))
    ))]
    {
        0x2_0000
    }
    #[cfg(not(any(
        target_os = "macos",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "ios",
        target_os = "linux"
    )))]
    {
        0
    }
}

#[cfg(unix)]
const fn unix_o_nonblock() -> i32 {
    #[cfg(any(
        target_os = "macos",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "ios"
    ))]
    {
        0x0004
    }
    #[cfg(target_os = "linux")]
    {
        0x0800
    }
    #[cfg(not(any(
        target_os = "macos",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "ios",
        target_os = "linux"
    )))]
    {
        0
    }
}

fn read_regular_utf8_capped(path: &Path, max_bytes: u64) -> Result<String, io::Error> {
    let meta = fs::symlink_metadata(path)?;
    if meta.file_type().is_symlink() || !meta.file_type().is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "path must be a regular non-symlink file",
        ));
    }
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(unix_o_nofollow() | unix_o_nonblock());
    }
    let file = opts.open(path)?;
    let fmeta = file.metadata()?;
    if !fmeta.file_type().is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "path is not a regular file",
        ));
    }
    if fmeta.len() > max_bytes {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("file exceeds {max_bytes} byte limit"),
        ));
    }
    let mut buf = Vec::new();
    file.take(max_bytes.saturating_add(1))
        .read_to_end(&mut buf)?;
    if (buf.len() as u64) > max_bytes {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("file exceeds {max_bytes} byte limit"),
        ));
    }
    String::from_utf8(buf).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

#[derive(Debug, Clone)]
pub struct WaveModuleSpec {
    pub slug: &'static str,
    pub wave: &'static str,
    pub title: &'static str,
    pub summary: &'static str,
    pub source_path: &'static str,
    pub crate_stem: &'static str,
    pub abi_path: Option<&'static str>,
}

pub const WAVE_MODULES: &[WaveModuleSpec] = &[
    WaveModuleSpec {
        slug: "blood",
        wave: "0",
        title: "Blood Effect Probe",
        summary: "Minimal effectful IO and Timer dispatch probe for Gate G0.",
        source_path: "crates/srx-sn/probes/blood/main.sn",
        crate_stem: "blood",
        abi_path: None,
    },
    WaveModuleSpec {
        slug: "rp2350",
        wave: "0",
        title: "RP2350 SPSC Probe",
        summary: "Zero-heap dual-core ring and WFE tick probe for Gate G5 and G11.",
        source_path: "crates/srx-sn/probes/rp2350/main.sn",
        crate_stem: "rp2350",
        abi_path: None,
    },
    WaveModuleSpec {
        slug: "lint",
        wave: "1",
        title: "Wave 1 Lint Canary (srx-lint)",
        summary: "Byte-parity lint rule canary for Gate G3 with tracked C-ABI header.",
        source_path: "crates/srx-sn/wave1/lint/rules.sn",
        crate_stem: "rules",
        abi_path: Some("crates/srx-sn/wave1/lint/abi/rules.h"),
    },
    WaveModuleSpec {
        slug: "proto",
        wave: "1",
        title: "Wave 1 Protocol Seam (srx-proto)",
        summary: "Non-crypto framed RPC structs and ABI checks for Gate G16.",
        source_path: "crates/srx-sn/wave1/proto/proto.sn",
        crate_stem: "proto",
        abi_path: Some("crates/srx-sn/wave1/proto/abi/proto.h"),
    },
    WaveModuleSpec {
        slug: "runtime",
        wave: "3",
        title: "Wave 3 Cooperative Runtime",
        summary: "Single-shot hoisted state machine and cancel draining for Gate G12.",
        source_path: "crates/srx-sn/wave3/runtime/runtime.sn",
        crate_stem: "runtime",
        abi_path: Some("crates/srx-sn/wave3/runtime/abi/runtime.h"),
    },
    WaveModuleSpec {
        slug: "stage2-lexer",
        wave: "4",
        title: "Wave 4 Stage 2 Lexer",
        summary: "Self-hosted tokenizer step and keyword table for Gate G8.",
        source_path: "crates/srx-sn/wave4/stage2/lexer.sn",
        crate_stem: "lexer",
        abi_path: Some("crates/srx-sn/wave4/stage2/abi/lexer.h"),
    },
    WaveModuleSpec {
        slug: "stage2-parser",
        wave: "4",
        title: "Wave 4 Stage 2 Parser",
        summary: "Self-hosted AST parsing and precedence rules for Gate G8.",
        source_path: "crates/srx-sn/wave4/stage2/parser.sn",
        crate_stem: "parser",
        abi_path: Some("crates/srx-sn/wave4/stage2/abi/parser.h"),
    },
    WaveModuleSpec {
        slug: "stage2-checker",
        wave: "4",
        title: "Wave 4 Stage 2 Checker",
        summary: "Self-hosted static effect and SN-INV-01 opacity checks for Gate G8.",
        source_path: "crates/srx-sn/wave4/stage2/checker.sn",
        crate_stem: "checker",
        abi_path: Some("crates/srx-sn/wave4/stage2/abi/checker.h"),
    },
    WaveModuleSpec {
        slug: "stage2-emitter",
        wave: "4",
        title: "Wave 4 Stage 2 Emitter",
        summary: "Self-hosted layout and ModuleSeam header emitter for Gate G8.",
        source_path: "crates/srx-sn/wave4/stage2/emitter.sn",
        crate_stem: "emitter",
        abi_path: Some("crates/srx-sn/wave4/stage2/abi/emitter.h"),
    },
    WaveModuleSpec {
        slug: "stage2-cas",
        wave: "4",
        title: "Wave 4 Stage 2 edit-CAS",
        summary: "Self-hosted handle lease and batch checks for Gate G8 and G15.",
        source_path: "crates/srx-sn/wave4/stage2/cas.sn",
        crate_stem: "cas",
        abi_path: Some("crates/srx-sn/wave4/stage2/abi/cas.h"),
    },
];

#[derive(Debug, Clone)]
pub struct CompiledWaveModule {
    pub slug: String,
    pub wave: String,
    pub title: String,
    pub summary: String,
    pub source_path: String,
    pub abi_path: Option<String>,
    pub sn_source: String,
    pub c11_source: String,
    pub header_source: String,
    pub source_map_yaml: String,
    pub sidecar_yaml: String,
    pub source_sha256: String,
    pub c11_sha256: String,
    pub abi_parity: Option<bool>,
    pub fn_count: usize,
    pub struct_count: usize,
    pub enum_count: usize,
    pub extern_count: usize,
    pub scc_count: usize,
    pub max_frame_bytes: usize,
    pub effects_used: Vec<String>,
    pub loc: usize,
}

#[derive(Debug, Clone)]
pub struct NegativeProof {
    pub slug: String,
    pub title: String,
    pub expected_code: String,
    pub gate_ref: String,
    pub source_file: String,
    pub sn_source: String,
    pub diagnostic_jsonl: String,
    pub message: String,
    pub remediation: String,
}

#[derive(Debug, Clone)]
pub struct WaveBundle {
    pub modules: Vec<CompiledWaveModule>,
    pub proofs: Vec<NegativeProof>,
}

pub fn compile_wave_bundle(repo_root: &Path) -> Result<WaveBundle, SiteError> {
    let mut modules = Vec::with_capacity(WAVE_MODULES.len());
    for spec in WAVE_MODULES {
        modules.push(compile_one_module(repo_root, spec)?);
    }
    let proofs = compile_negative_proofs()?;
    Ok(WaveBundle { modules, proofs })
}

fn compile_one_module(
    repo_root: &Path,
    spec: &WaveModuleSpec,
) -> Result<CompiledWaveModule, SiteError> {
    let full_src = repo_root.join(spec.source_path);
    let sn_source = read_regular_utf8_capped(&full_src, MAX_WAVE_SOURCE_BYTES).map_err(|e| {
        SiteError::CompilerError(format!("Failed reading '{}': {e}", spec.source_path))
    })?;
    let module_ir = check_source(spec.source_path, &sn_source).map_err(|errs| {
        SiteError::CompilerError(format!(
            "srx-sn check failed on '{}': {errs:?}",
            spec.source_path
        ))
    })?;
    let artifacts = c11::emit_c11(&module_ir, spec.crate_stem).map_err(|errs| {
        SiteError::CompilerError(format!(
            "srx-sn emit-c11 failed on '{}': {errs:?}",
            spec.source_path
        ))
    })?;
    c11::scrub_source_map_for_diagnostics(&artifacts.source_map_yaml).map_err(|msg| {
        SiteError::SecurityViolation(format!(
            "Source map scrub failed for '{}': {msg}",
            spec.source_path
        ))
    })?;

    let abi_parity = if let Some(abi_rel) = spec.abi_path {
        let tracked = read_regular_utf8_capped(&repo_root.join(abi_rel), MAX_WAVE_SOURCE_BYTES)
            .map_err(|e| SiteError::CompilerError(format!("Failed reading '{abi_rel}': {e}")))?;
        if normalize_lf(&artifacts.header_source) != normalize_lf(&tracked) {
            return Err(SiteError::CompilerError(format!(
                "ABI header drift detected for '{}': emitted header does not match '{abi_rel}'.",
                spec.source_path
            )));
        }
        Some(true)
    } else {
        None
    };

    let sidecar = cas::build_sidecar(&module_ir, 1);
    let sidecar_yaml = cas::render_sidecar_yaml(&sidecar);
    let source_sha256 = sha256::sha256_hex(sn_source.as_bytes());
    let c11_sha256 = sha256::sha256_hex(artifacts.c_source.as_bytes());

    let mut effects_set = std::collections::BTreeSet::new();
    let mut max_frame_bytes = 0usize;
    for f in &module_ir.functions {
        for eff in f.inferred_effects.to_vec() {
            let name = match eff {
                srx_sn::frontend::Effect::Alloc => "Alloc",
                srx_sn::frontend::Effect::BlockFfi => "BlockFfi",
                srx_sn::frontend::Effect::Entropy => "Entropy",
                srx_sn::frontend::Effect::Io => "Io",
                srx_sn::frontend::Effect::PqcKem => "PqcKem",
                srx_sn::frontend::Effect::PqcSign => "PqcSign",
                srx_sn::frontend::Effect::Task => "Task",
                srx_sn::frontend::Effect::Timer => "Timer",
            };
            effects_set.insert(name.to_owned());
        }
        if f.frame_layout.frame_bytes > max_frame_bytes {
            max_frame_bytes = f.frame_layout.frame_bytes;
        }
    }
    let loc = sn_source.lines().count();

    Ok(CompiledWaveModule {
        slug: spec.slug.to_owned(),
        wave: spec.wave.to_owned(),
        title: spec.title.to_owned(),
        summary: spec.summary.to_owned(),
        source_path: spec.source_path.to_owned(),
        abi_path: spec.abi_path.map(str::to_owned),
        sn_source,
        c11_source: artifacts.c_source,
        header_source: artifacts.header_source,
        source_map_yaml: artifacts.source_map_yaml,
        sidecar_yaml,
        source_sha256,
        c11_sha256,
        abi_parity,
        fn_count: module_ir.functions.len(),
        struct_count: module_ir.structs.len(),
        enum_count: module_ir.enums.len(),
        extern_count: module_ir.externs.len(),
        scc_count: module_ir.scc_summaries.len(),
        max_frame_bytes,
        effects_used: effects_set.into_iter().collect(),
        loc,
    })
}

fn normalize_lf(s: &str) -> String {
    s.replace("\r\n", "\n")
}

/// Runs 4 real negative-invariant fixtures through `srx_sn` at build time.
pub fn compile_negative_proofs() -> Result<Vec<NegativeProof>, SiteError> {
    let mut proofs = Vec::new();

    // 1. Undeclared effect leak (EFF_LEAK / SN-IR-01)
    let eff_src = "\
extern fn io_write(code: U32) -> Unit ! {Io}

pub fn render_status(code: U32) -> Unit ! {} {
    io_write(code)
}
";
    let eff_diag = expect_check_code("eff_leak.sn", eff_src, "EFF_LEAK")?;
    proofs.push(NegativeProof {
        slug: "eff-leak".to_owned(),
        title: "Undeclared Effect Leak".to_owned(),
        expected_code: "EFF_LEAK".to_owned(),
        gate_ref: "SN-IR-01".to_owned(),
        source_file: "eff_leak.sn".to_owned(),
        sn_source: eff_src.to_owned(),
        diagnostic_jsonl: cas::format_diagnostic_jsonl(&eff_diag, 7, "@fn:0", 1),
        message: eff_diag.message,
        remediation: "Declare ! {Io} on the public function signature after human review."
            .to_owned(),
    });

    // 2. Mutual effectful recursion (SN_IR_02 / G11)
    let rec_src = "\
extern fn tick() -> Unit ! {Timer}

pub fn step_a() -> Unit ! {Timer} {
    step_b()
}

pub fn step_b() -> Unit ! {Timer} {
    tick()
    step_a()
}
";
    let rec_diag = expect_check_code("recursion.sn", rec_src, "SN_IR_02")?;
    proofs.push(NegativeProof {
        slug: "effect-recursion".to_owned(),
        title: "Mutual Effect Recursion".to_owned(),
        expected_code: "SN_IR_02".to_owned(),
        gate_ref: "G11".to_owned(),
        source_file: "recursion.sn".to_owned(),
        sn_source: rec_src.to_owned(),
        diagnostic_jsonl: cas::format_diagnostic_jsonl(&rec_diag, 7, "@fn:0", 1),
        message: rec_diag.message,
        remediation:
            "Replace recursive effect calls with a bounded loop so frame SRAM stays static."
                .to_owned(),
    });

    // 3. Secret<T> opacity violation (SN_INV_01 / G17.6)
    let sec_src = "\
pub fn leak_key(k: Secret<Bytes>) -> Bool ! {} {
    k.clone()
    k == k
}
";
    let sec_diag = expect_check_code("secret_leak.sn", sec_src, "SN_INV_01")?;
    proofs.push(NegativeProof {
        slug: "secret-opacity".to_owned(),
        title: "Secret<T> Opacity Violation".to_owned(),
        expected_code: "SN_INV_01".to_owned(),
        gate_ref: "G17.6".to_owned(),
        source_file: "secret_leak.sn".to_owned(),
        sn_source: sec_src.to_owned(),
        diagnostic_jsonl: cas::format_diagnostic_jsonl(&sec_diag, 7, "@fn:0", 1),
        message: sec_diag.message,
        remediation:
            "Call ct_eq(a, b) for constant-time compare and keep Secret<T> handles affine."
                .to_owned(),
    });

    // 4. @crypto_leaf rejected by Stage 1 ISO C11 emitter (C11_NO_CRYPTO / G9 / G17.3)
    let cry_src = "\
@crypto_leaf
pub fn kem_step() -> U64 ! {} {
    0
}
";
    let cry_mod = check_source("crypto_leaf.sn", cry_src).map_err(|e| {
        SiteError::CompilerError(format!(
            "Expected crypto_leaf.sn to pass check_source: {e:?}"
        ))
    })?;
    let Err(cry_errs) = c11::emit_c11(&cry_mod, "crypto_leaf") else {
        return Err(SiteError::CompilerError(
            "Expected C11_NO_CRYPTO rejection from emit_c11 on @crypto_leaf.".to_owned(),
        ));
    };
    let cry_diag = cry_errs
        .into_iter()
        .find(|d| d.code == "C11_NO_CRYPTO")
        .ok_or_else(|| {
            SiteError::CompilerError("Missing expected C11_NO_CRYPTO diagnostic.".to_owned())
        })?;
    proofs.push(NegativeProof {
        slug: "c11-no-crypto".to_owned(),
        title: "Stage 1 C11 Crypto Exclusion".to_owned(),
        expected_code: "C11_NO_CRYPTO".to_owned(),
        gate_ref: "G9 / G17.3".to_owned(),
        source_file: "crypto_leaf.sn".to_owned(),
        sn_source: cry_src.to_owned(),
        diagnostic_jsonl: cas::format_diagnostic_jsonl(&cry_diag, 7, "@fn:0", 1),
        message: cry_diag.message,
        remediation: "Compile cryptographic kernels in external -fno-lto archives and pass opaque uint64_t handles.".to_owned(),
    });

    // 5. Seam Contract @no_trap violation (SN_NO_TRAP_VIOLATION / G9 / G16)
    let nt_src = "\
@no_trap
pub fn raw_div(n: U64, d: U64) -> U64 ! {} {
    n / d
}
";
    let nt_diag = expect_check_code("no_trap_div.sn", nt_src, "SN_NO_TRAP_VIOLATION")?;
    proofs.push(NegativeProof {
        slug: "no-trap-violation".to_owned(),
        title: "Seam Contract @no_trap Violation".to_owned(),
        expected_code: "SN_NO_TRAP_VIOLATION".to_owned(),
        gate_ref: "G9 / G16".to_owned(),
        source_file: "no_trap_div.sn".to_owned(),
        sn_source: nt_src.to_owned(),
        diagnostic_jsonl: cas::format_diagnostic_jsonl(&nt_diag, 7, "@fn:0", 1),
        message: nt_diag.message,
        remediation: "Add requires d > 0 else 0 so the divisor is proved non-zero before division."
            .to_owned(),
    });

    Ok(proofs)
}

fn expect_check_code(
    file: &str,
    src: &str,
    expected: &str,
) -> Result<srx_sn::frontend::Diagnostic, SiteError> {
    let Err(errs) = check_source(file, src) else {
        return Err(SiteError::CompilerError(format!(
            "Negative proof '{file}' unexpectedly passed check_source (expected {expected})."
        )));
    };
    errs.into_iter()
        .find(|d| d.code == expected)
        .ok_or_else(|| {
            SiteError::CompilerError(format!(
                "Negative proof '{file}' did not emit expected code '{expected}'."
            ))
        })
}
