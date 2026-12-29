//! Isolated `Verify Lane V1` and `Verify Lane V2` pure-Rust verifier for Shulni (`.sn`).
//!
//! Zero external crates, `#![forbid(unsafe_code)]`, zero proof-guided C11 trap elision.

#[cfg(feature = "in-process-oracle")]
pub mod analyzer;
pub mod cache;
pub mod cvc5;
#[cfg(feature = "in-process-oracle")]
pub mod domain;
#[cfg(feature = "in-process-oracle")]
pub mod falsify;
pub mod liveness;
pub mod report;
pub mod scrub;
pub mod sha256;
#[cfg(feature = "in-process-oracle")]
pub mod smt2;
#[cfg(feature = "in-process-oracle")]
pub mod soundness;
pub mod types;

pub use cvc5::{
    DEFAULT_RLIMIT, DEFAULT_TIMEOUT_MS, MAX_RLIMIT, MAX_TIMEOUT_MS, SolverAnswer, clamp_timeout_ms,
    detect_live_solver, probe_cvc5_version, run_smt2_query,
};
pub use liveness::{
    EXIT_DETECTOR_INERT, LivenessError, LivenessFixtureResult, LivenessReport, run_liveness_suite,
};
pub use report::{
    AttestedSarifBundle, SHARBH_SARIF_PREDICATE_V1, SarifAttestationMeta, VerifySummary,
    to_attested_sarif, to_attested_sarif_multi, to_sarif, to_sarif_multi,
};
#[cfg(feature = "in-process-oracle")]
pub use smt2::{
    Smt2EmitReport, Smt2Obligation, emit_module_smt2, emit_package_smt2, emit_source_smt2,
    write_smt2_report,
};
#[cfg(feature = "in-process-oracle")]
pub use soundness::{SoundnessConfig, SoundnessReport, run_differential_soundness};
pub use types::{FnAnalysis, ObligationKind, ObligationReport, ObligationStatus, VerifyVerdict};

/// Maximum `.sn` source file byte size accepted by [`read_regular_sn_file`] (`4 MiB`).
pub const MAX_SN_FILE_BYTES: u64 = 4 * 1024 * 1024;

#[cfg(unix)]
pub(crate) const fn unix_o_nofollow() -> i32 {
    #[cfg(any(
        target_os = "macos",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly",
        target_os = "ios"
    ))]
    {
        0x0100
    }
    #[cfg(all(
        target_os = "linux",
        any(
            target_arch = "aarch64",
            target_arch = "arm",
            target_arch = "powerpc",
            target_arch = "powerpc64"
        )
    ))]
    {
        // Linux arch/{arm,arm64,powerpc}/include/uapi/asm/fcntl.h: O_NOFOLLOW = 0100000 (0x8000).
        0o100000
    }
    #[cfg(all(
        target_os = "linux",
        not(any(
            target_arch = "aarch64",
            target_arch = "arm",
            target_arch = "powerpc",
            target_arch = "powerpc64"
        ))
    ))]
    {
        // Linux include/uapi/asm-generic/fcntl.h: O_NOFOLLOW = 0400000 (0x20000).
        0o400000
    }
    #[cfg(not(any(
        target_os = "macos",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly",
        target_os = "ios",
        target_os = "linux"
    )))]
    {
        0
    }
}

#[cfg(unix)]
pub(crate) const fn unix_o_nonblock() -> i32 {
    #[cfg(any(
        target_os = "macos",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly",
        target_os = "ios"
    ))]
    {
        0x0004
    }
    #[cfg(all(
        target_os = "linux",
        not(any(
            target_arch = "mips",
            target_arch = "mips64",
            target_arch = "sparc",
            target_arch = "sparc64"
        ))
    ))]
    {
        // Linux include/uapi/asm-generic/fcntl.h: O_NONBLOCK = 04000 (0x0800).
        0o4000
    }
    #[cfg(all(target_os = "linux", any(target_arch = "mips", target_arch = "mips64")))]
    {
        0x0080
    }
    #[cfg(all(
        target_os = "linux",
        any(target_arch = "sparc", target_arch = "sparc64")
    ))]
    {
        0x4000
    }
    #[cfg(not(any(
        target_os = "macos",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly",
        target_os = "ios",
        target_os = "linux"
    )))]
    {
        0
    }
}

use crate::scrub::scrub_secret_text;
#[cfg(feature = "in-process-oracle")]
use srx_sn::frontend::Diagnostic;
#[cfg(feature = "in-process-oracle")]
use srx_sn::ir::{ModuleIr, TargetProfile};
use std::fs::{self, OpenOptions};
use std::io::Read;
use std::path::Path;
#[cfg(feature = "in-process-oracle")]
use std::path::PathBuf;
#[cfg(feature = "in-process-oracle")]
use std::time::Instant;

fn is_system_root_symlink(path: &Path) -> bool {
    #[cfg(target_os = "macos")]
    {
        matches!(path.to_str(), Some("/var" | "/tmp" | "/etc"))
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = path;
        false
    }
}

/// Rejects any existing symlink or non-directory ancestor along `dir`.
pub fn check_safe_ancestors_nofollow(dir: &Path, label: &str) -> Result<(), String> {
    for ancestor in dir.ancestors() {
        if ancestor.as_os_str().is_empty() || is_system_root_symlink(ancestor) {
            continue;
        }
        match fs::symlink_metadata(ancestor) {
            Ok(meta) => {
                if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
                    return Err(format!(
                        "{label} must not traverse a symlink or non-directory ancestor"
                    ));
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
            Err(err) => {
                return Err(scrub_secret_text(&format!(
                    "failed inspecting {label} ancestor: {err}"
                )));
            }
        }
    }
    Ok(())
}

/// Verifies ancestor symlinks before creating `dir` and confirms `dir` is a non-symlink directory.
pub fn ensure_safe_dir_nofollow(dir: &Path, label: &str) -> Result<(), String> {
    check_safe_ancestors_nofollow(dir, label)?;
    match fs::symlink_metadata(dir) {
        Ok(meta) => {
            if meta.file_type().is_symlink() || !meta.is_dir() {
                return Err(format!("{label} must be a real directory, not a symlink"));
            }
        }
        Err(_) => {
            fs::create_dir_all(dir)
                .map_err(|e| scrub_secret_text(&format!("failed creating {label}: {e}")))?;
            let meta = fs::symlink_metadata(dir)
                .map_err(|e| scrub_secret_text(&format!("failed inspecting {label}: {e}")))?;
            if meta.file_type().is_symlink() || !meta.is_dir() {
                return Err(format!("{label} must be a real directory, not a symlink"));
            }
        }
    }
    Ok(())
}

/// Reads a regular UTF-8 `.sn` file with ancestor symlink checks, `O_NOFOLLOW | O_NONBLOCK`,
/// `(dev, ino)` identity verification, and a [`MAX_SN_FILE_BYTES`] size cap.
pub fn read_regular_sn_file(path: &Path) -> Result<String, String> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        check_safe_ancestors_nofollow(parent, "input path")?;
    }
    let meta =
        fs::symlink_metadata(path).map_err(|e| scrub_secret_text(&format!("read failed: {e}")))?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err("input path must be a regular file, not a symlink".to_owned());
    }
    if meta.len() > MAX_SN_FILE_BYTES {
        return Err(format!("input file exceeds {MAX_SN_FILE_BYTES} byte limit"));
    }
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(unix_o_nofollow() | unix_o_nonblock());
    }
    let file = opts
        .open(path)
        .map_err(|e| scrub_secret_text(&format!("read failed: {e}")))?;
    let post = file
        .metadata()
        .map_err(|e| scrub_secret_text(&format!("read failed: {e}")))?;
    if !post.file_type().is_file() {
        return Err("input path must be a regular file, not a symlink".to_owned());
    }
    if post.len() > MAX_SN_FILE_BYTES {
        return Err(format!("input file exceeds {MAX_SN_FILE_BYTES} byte limit"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.dev() != post.dev() || meta.ino() != post.ino() {
            return Err("input file changed identity while opening".to_owned());
        }
    }
    let mut buf = Vec::new();
    file.take(MAX_SN_FILE_BYTES.saturating_add(1))
        .read_to_end(&mut buf)
        .map_err(|e| scrub_secret_text(&format!("read failed: {e}")))?;
    if (buf.len() as u64) > MAX_SN_FILE_BYTES {
        return Err(format!("input file exceeds {MAX_SN_FILE_BYTES} byte limit"));
    }
    String::from_utf8(buf).map_err(|e| scrub_secret_text(&format!("invalid UTF-8 input: {e}")))
}

/// Verification lane selector (`V1` pure-Rust default, `V2` optional out-of-process `cvc5`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum VerifyLane {
    #[default]
    V1,
    V2,
}

impl VerifyLane {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::V1 => "v1",
            Self::V2 => "v2",
        }
    }
}

/// Configuration for `Verify Lane V1` and `Verify Lane V2` runs.
#[cfg(feature = "in-process-oracle")]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerifyConfig {
    pub cache_dir: Option<PathBuf>,
    pub profile: TargetProfile,
    pub strict_no_trap: bool,
    pub lane: VerifyLane,
    pub cvc5_path: Option<PathBuf>,
    pub rlimit: u64,
    pub timeout_ms: u64,
}

#[cfg(feature = "in-process-oracle")]
impl Default for VerifyConfig {
    fn default() -> Self {
        Self {
            cache_dir: None,
            profile: TargetProfile::default(),
            strict_no_trap: false,
            lane: VerifyLane::V1,
            cvc5_path: None,
            rlimit: cvc5::DEFAULT_RLIMIT,
            timeout_ms: cvc5::DEFAULT_TIMEOUT_MS,
        }
    }
}

/// Per-function verification report.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FnVerifyReport {
    pub handle: String,
    pub name: String,
    pub lane: VerifyLane,
    pub solver_rlimit: u64,
    pub is_no_trap: bool,
    pub verdict: VerifyVerdict,
    pub proved: usize,
    pub refuted: usize,
    pub unknown: usize,
    pub vacuous: bool,
    pub verify_ms: u64,
    pub cache_hit: bool,
    pub cex: String,
    pub obligations: Vec<ObligationReport>,
}

impl FnVerifyReport {
    /// Emits a single `K-INV-12`-scrubbed JSONL line.
    pub fn to_jsonl(&self) -> String {
        let safe_handle = sanitize_diagnostic_text(&self.handle);
        let safe_name = sanitize_diagnostic_text(&self.name);
        let safe_cex = sanitize_diagnostic_text(&self.cex);
        if self.lane == VerifyLane::V2 {
            format!(
                "{{\"h\":\"{}\",\"fn\":\"{}\",\"lane\":\"v2\",\"solver_rlimit\":{},\"no_trap\":{},\"verdict\":\"{}\",\"proved\":{},\"refuted\":{},\"unknown\":{},\"vacuous\":{},\"verify_ms\":{},\"cache_hit\":{},\"cex\":\"{}\"}}",
                json_escape(&safe_handle),
                json_escape(&safe_name),
                self.solver_rlimit,
                self.is_no_trap,
                self.verdict.as_str(),
                self.proved,
                self.refuted,
                self.unknown,
                self.vacuous,
                self.verify_ms,
                self.cache_hit,
                json_escape(&safe_cex),
            )
        } else {
            format!(
                "{{\"h\":\"{}\",\"fn\":\"{}\",\"no_trap\":{},\"verdict\":\"{}\",\"proved\":{},\"refuted\":{},\"unknown\":{},\"vacuous\":{},\"verify_ms\":{},\"cache_hit\":{},\"cex\":\"{}\"}}",
                json_escape(&safe_handle),
                json_escape(&safe_name),
                self.is_no_trap,
                self.verdict.as_str(),
                self.proved,
                self.refuted,
                self.unknown,
                self.vacuous,
                self.verify_ms,
                self.cache_hit,
                json_escape(&safe_cex),
            )
        }
    }
}

/// Module- or package-level verification report.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModuleVerifyReport {
    pub functions: Vec<FnVerifyReport>,
    pub trusted_extern_fns: usize,
    pub crypto_leaf_fns: usize,
    pub assumed_requires_fns: usize,
}

impl ModuleVerifyReport {
    pub fn has_refuted(&self) -> bool {
        self.functions
            .iter()
            .any(|f| f.verdict == VerifyVerdict::Refuted)
    }

    pub fn has_strict_no_trap_failure(&self) -> bool {
        self.functions
            .iter()
            .any(|f| f.is_no_trap && f.verdict != VerifyVerdict::Proved)
    }

    pub fn no_trap_count(&self) -> usize {
        self.functions.iter().filter(|f| f.is_no_trap).count()
    }

    pub fn find_fn(&self, name: &str) -> Option<&FnVerifyReport> {
        self.functions
            .iter()
            .find(|f| f.name == name || f.name.ends_with(&format!("_{name}")))
    }

    pub fn summary(&self) -> VerifySummary {
        VerifySummary::from_report(self)
    }

    pub fn to_sarif(&self, artifact_uri: &str) -> String {
        report::to_sarif(self, artifact_uri)
    }
}

/// Verifies a single `.sn` source buffer.
#[cfg(feature = "in-process-oracle")]
pub fn verify_source(
    file: &str,
    src: &str,
    config: &VerifyConfig,
) -> Result<ModuleVerifyReport, Vec<Diagnostic>> {
    let module = srx_sn::check_source_with_profile(file, src, config.profile)?;
    Ok(verify_module_ir(&module, config))
}

/// Verifies a `sn.toml` package.
#[cfg(feature = "in-process-oracle")]
pub fn verify_package(
    manifest_path: &Path,
    config: &VerifyConfig,
) -> Result<ModuleVerifyReport, Vec<Diagnostic>> {
    let (_pkg, module) = srx_sn::pkg::check_package_with_profile(manifest_path, config.profile)?;
    Ok(verify_module_ir(&module, config))
}

#[cfg(feature = "in-process-oracle")]
fn parse_cached_verdict(s: &str) -> VerifyVerdict {
    match s {
        "proved" => VerifyVerdict::Proved,
        "refuted" => VerifyVerdict::Refuted,
        "unsupported" => VerifyVerdict::Unsupported,
        "unavailable" => VerifyVerdict::Unavailable,
        _ => VerifyVerdict::Unknown,
    }
}

/// Verifies every function in an already lowered [`ModuleIr`].
#[cfg(feature = "in-process-oracle")]
pub fn verify_module_ir(module: &ModuleIr, config: &VerifyConfig) -> ModuleVerifyReport {
    let eff_rlimit = cvc5::clamp_rlimit(config.rlimit);
    let cvc5_bin = config
        .cvc5_path
        .clone()
        .unwrap_or_else(|| PathBuf::from("cvc5"));
    let cvc5_version = if config.lane == VerifyLane::V2 {
        cvc5::probe_cvc5_version(&cvc5_bin)
    } else {
        None
    };

    let mut summaries: Option<analyzer::ModuleSummaries> = None;
    let mut reports = Vec::with_capacity(module.functions.len());
    for (idx, func) in module.functions.iter().enumerate() {
        let start = Instant::now();
        let handle = format!("@fn:{idx}");
        let is_no_trap = func.attrs.is_no_trap;
        let report_rlimit = if config.lane == VerifyLane::V2 {
            eff_rlimit
        } else {
            0
        };

        if config.lane == VerifyLane::V2 {
            if let Some(ref solver_ver) = cvc5_version {
                let key = cache::provenance_key_v2(
                    solver_ver,
                    eff_rlimit,
                    &module.source_hash,
                    &func.sig_hash,
                    &func.contract_hash,
                    &func.body_hash,
                    &func.dep_env_hash,
                    is_no_trap,
                );
                if let Some(dir) = &config.cache_dir
                    && let Some(hit) = cache::load_v2(dir, &key)
                    && hit.is_no_trap == is_no_trap
                {
                    reports.push(FnVerifyReport {
                        handle,
                        name: func.name.clone(),
                        lane: VerifyLane::V2,
                        solver_rlimit: eff_rlimit,
                        is_no_trap: hit.is_no_trap,
                        verdict: parse_cached_verdict(&hit.verdict),
                        proved: hit.proved,
                        refuted: hit.refuted,
                        unknown: hit.unknown,
                        vacuous: hit.vacuous,
                        verify_ms: elapsed_ms(start),
                        cache_hit: true,
                        cex: hit.cex,
                        obligations: Vec::new(),
                    });
                    continue;
                }
                let mod_sum =
                    summaries.get_or_insert_with(|| analyzer::build_module_summaries(module));
                let v1 = analyzer::analyze_function_with_summaries(module, func, mod_sum);
                let outcome = cvc5::refine_function_with_v2_outcome(
                    module,
                    func,
                    v1,
                    &cvc5_bin,
                    eff_rlimit,
                    config.timeout_ms,
                );
                let res = outcome.analysis;
                if outcome.cacheable
                    && let Some(dir) = &config.cache_dir
                {
                    let entry = cache::CachedVerdict {
                        is_no_trap,
                        verdict: res.verdict.as_str().to_owned(),
                        proved: res.proved,
                        refuted: res.refuted,
                        unknown: res.unknown,
                        vacuous: res.vacuous,
                        cex: res.cex.clone(),
                    };
                    let _ = cache::store_v2(dir, &key, &entry);
                }
                reports.push(FnVerifyReport {
                    handle,
                    name: func.name.clone(),
                    lane: VerifyLane::V2,
                    solver_rlimit: eff_rlimit,
                    is_no_trap,
                    verdict: res.verdict,
                    proved: res.proved,
                    refuted: res.refuted,
                    unknown: res.unknown,
                    vacuous: res.vacuous,
                    verify_ms: elapsed_ms(start),
                    cache_hit: false,
                    cex: res.cex,
                    obligations: res.obligations,
                });
            } else {
                // Graceful degradation: keep V1 verdicts, mark V1-unknown as unavailable (uncached).
                let mod_sum =
                    summaries.get_or_insert_with(|| analyzer::build_module_summaries(module));
                let mut res = analyzer::analyze_function_with_summaries(module, func, mod_sum);
                if res.verdict == VerifyVerdict::Unknown && !res.vacuous {
                    res.verdict = VerifyVerdict::Unavailable;
                }
                reports.push(FnVerifyReport {
                    handle,
                    name: func.name.clone(),
                    lane: VerifyLane::V2,
                    solver_rlimit: eff_rlimit,
                    is_no_trap,
                    verdict: res.verdict,
                    proved: res.proved,
                    refuted: res.refuted,
                    unknown: res.unknown,
                    vacuous: res.vacuous,
                    verify_ms: elapsed_ms(start),
                    cache_hit: false,
                    cex: res.cex,
                    obligations: res.obligations,
                });
            }
            continue;
        }

        let key = cache::provenance_key(
            &module.source_hash,
            &func.sig_hash,
            &func.contract_hash,
            &func.body_hash,
            &func.dep_env_hash,
            is_no_trap,
        );

        if let Some(dir) = &config.cache_dir
            && let Some(hit) = cache::load(dir, &key)
            && hit.is_no_trap == is_no_trap
        {
            reports.push(FnVerifyReport {
                handle,
                name: func.name.clone(),
                lane: VerifyLane::V1,
                solver_rlimit: report_rlimit,
                is_no_trap: hit.is_no_trap,
                verdict: parse_cached_verdict(&hit.verdict),
                proved: hit.proved,
                refuted: hit.refuted,
                unknown: hit.unknown,
                vacuous: hit.vacuous,
                verify_ms: elapsed_ms(start),
                cache_hit: true,
                cex: hit.cex,
                obligations: Vec::new(),
            });
            continue;
        }

        let mod_sum = summaries.get_or_insert_with(|| analyzer::build_module_summaries(module));
        let res = analyzer::analyze_function_with_summaries(module, func, mod_sum);
        if let Some(dir) = &config.cache_dir {
            let entry = cache::CachedVerdict {
                is_no_trap,
                verdict: res.verdict.as_str().to_owned(),
                proved: res.proved,
                refuted: res.refuted,
                unknown: res.unknown,
                vacuous: res.vacuous,
                cex: res.cex.clone(),
            };
            let _ = cache::store(dir, &key, &entry);
        }
        reports.push(FnVerifyReport {
            handle,
            name: func.name.clone(),
            lane: VerifyLane::V1,
            solver_rlimit: report_rlimit,
            is_no_trap,
            verdict: res.verdict,
            proved: res.proved,
            refuted: res.refuted,
            unknown: res.unknown,
            vacuous: res.vacuous,
            verify_ms: elapsed_ms(start),
            cache_hit: false,
            cex: res.cex,
            obligations: res.obligations,
        });
    }
    let trusted_extern_fns = module
        .externs
        .iter()
        .filter(|e| e.attrs.is_trusted_extern)
        .count();
    let crypto_leaf_fns = module
        .functions
        .iter()
        .filter(|f| f.attrs.is_crypto_leaf)
        .count()
        + module
            .externs
            .iter()
            .filter(|e| e.attrs.is_crypto_leaf)
            .count();
    let assumed_requires_fns = module
        .functions
        .iter()
        .filter(|f| {
            f.contracts
                .iter()
                .any(|c| c.kind == srx_sn::ir::ContractKind::Requires && c.fallback.is_none())
        })
        .count();
    ModuleVerifyReport {
        functions: reports,
        trusted_extern_fns,
        crypto_leaf_fns,
        assumed_requires_fns,
    }
}

#[cfg(feature = "in-process-oracle")]
fn elapsed_ms(start: Instant) -> u64 {
    u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX)
}

pub(crate) fn sanitize_diagnostic_text(raw: &str) -> String {
    let scrubbed = crate::scrub::scrub_and_strip_terminal_escapes(raw);
    let mut out = String::with_capacity(scrubbed.len());
    for ch in scrubbed.chars() {
        if matches!(ch, '\n' | '\r' | '\t') {
            out.push(' ');
        } else if ch == '\0' || ch.is_control() || crate::scrub::is_disallowed_invisible(ch) {
            continue;
        } else {
            out.push(ch);
        }
    }
    out
}

pub(crate) fn json_escape(input: &str) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 || c == '\u{007F}' || ('\u{0080}'..='\u{009F}').contains(&c) => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c if crate::scrub::is_disallowed_invisible(c) => {
                let mut units = [0u16; 2];
                for unit in c.encode_utf16(&mut units) {
                    let _ = write!(out, "\\u{unit:04x}");
                }
            }
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod lib_hardening_tests {
    use super::*;

    #[test]
    fn strict_no_trap_fails_closed_on_unavailable_and_unsupported() {
        for verdict in [
            VerifyVerdict::Refuted,
            VerifyVerdict::Unknown,
            VerifyVerdict::Unavailable,
            VerifyVerdict::Unsupported,
        ] {
            let report = ModuleVerifyReport {
                functions: vec![FnVerifyReport {
                    handle: "@fn:0".to_owned(),
                    name: "f".to_owned(),
                    lane: VerifyLane::V2,
                    solver_rlimit: 1000,
                    is_no_trap: true,
                    verdict,
                    proved: 0,
                    refuted: 0,
                    unknown: 1,
                    vacuous: false,
                    verify_ms: 0,
                    cache_hit: false,
                    cex: String::new(),
                    obligations: Vec::new(),
                }],
                trusted_extern_fns: 0,
                crypto_leaf_fns: 0,
                assumed_requires_fns: 0,
            };
            assert!(
                report.has_strict_no_trap_failure(),
                "expected strict @no_trap failure for {verdict:?}"
            );
        }
    }

    #[test]
    fn json_escape_encodes_all_ascii_control_characters() {
        let escaped = json_escape("a\0b\x08c\x1b[31md");
        assert_eq!(escaped, "a\\u0000b\\u0008c\\u001b[31md");
        assert!(escaped.chars().all(|c| (c as u32) >= 0x20));
        assert_eq!(
            json_escape("x\u{007F}\u{009B}\u{202E}\u{E0100}y"),
            "x\\u007f\\u009b\\u202e\\udb40\\udd00y"
        );
    }

    #[test]
    fn fn_verify_report_to_jsonl_sanitizes_handle_and_name() {
        let rep = FnVerifyReport {
            handle: "@fn:0\x1b[31m\u{202E}".to_owned(),
            name: "leak_SRX-PQC-SK1:canary_fn".to_owned(),
            lane: VerifyLane::V1,
            solver_rlimit: 0,
            is_no_trap: false,
            verdict: VerifyVerdict::Proved,
            proved: 1,
            refuted: 0,
            unknown: 0,
            vacuous: false,
            verify_ms: 0,
            cache_hit: false,
            cex: String::new(),
            obligations: Vec::new(),
        };
        let line = rep.to_jsonl();
        assert!(!line.contains('\x1b'));
        assert!(!line.contains('\u{202E}'));
        assert!(!line.contains("canary_fn"));
        assert!(line.contains("[REDACTED:K-INV-12]"));
    }

    #[test]
    fn sanitize_diagnostic_text_blocks_escape_and_nul_reassembly_and_strips_interlinear() {
        let raw = "a\u{FFF9}b\u{FFFB}c SRX-PQC-\x1b[31mSK1:tok1 gh\0p_tok2 \u{009B}31mok";
        let clean = sanitize_diagnostic_text(raw);
        assert_eq!(clean, "abc [REDACTED:K-INV-12] [REDACTED:K-INV-12] ok");
        assert!(!clean.contains("tok1"));
        assert!(!clean.contains("tok2"));
        assert!(!clean.contains('\u{FFF9}'));
        assert!(!clean.contains('\u{FFFB}'));
    }
}
