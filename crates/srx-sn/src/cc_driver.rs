//! Transitional pure-`std` C compiler driver helper for `srx-sn` and `sn-verify` harnesses.
//!
//! Consolidated per `design/c23-backend.md` §2 (`ADR-0010`). Marked transitional for
//! retirement alongside `crates/srx-sn` under `ADR-0009`.

use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

const MAX_CC_ARG_BYTES: usize = 4_096;

fn has_control_or_invisible(s: &str) -> bool {
    s.chars()
        .any(|c| c.is_control() || crate::backend_common::is_bidi_or_invisible(c))
}

fn has_control_or_invisible_allow_tab(s: &str) -> bool {
    s.chars()
        .any(|c| (c.is_control() && c != '\t') || crate::backend_common::is_bidi_or_invisible(c))
}

fn scrub_and_bound_error_token(raw: &str, max_chars: usize) -> String {
    let mut scan_end = raw.len().min(MAX_CC_ARG_BYTES);
    while scan_end > 0 && !raw.is_char_boundary(scan_end) {
        scan_end -= 1;
    }
    let scrubbed = crate::inspect::scrub_and_strip_terminal_escapes(&raw[..scan_end]);
    scrubbed.chars().take(max_chars).collect()
}

fn validate_cc_path(path: &Path, label: &str) -> Result<(), String> {
    if path.as_os_str().is_empty() || path.as_os_str().len() > MAX_CC_ARG_BYTES {
        return Err(format!("Invalid {label}: empty or exceeds max length."));
    }
    let Some(s) = path.to_str() else {
        return Err(format!("Invalid {label}: path must be valid UTF-8."));
    };
    if s.trim().is_empty() || has_control_or_invisible(s) {
        return Err(format!(
            "Invalid {label}: whitespace-only or contains control or invisible chars."
        ));
    }
    Ok(())
}

fn validate_source_path(path: &Path) -> Result<(), String> {
    validate_cc_path(path, "source path")?;
    let Some(s) = path.to_str() else {
        return Err("Invalid source path: path must be valid UTF-8.".to_owned());
    };
    if s.starts_with('-') || s.starts_with('@') {
        return Err(
            "Invalid source path: positional source must not start with '-' or '@'.".to_owned(),
        );
    }
    Ok(())
}

fn format_msvc_obj_dir_flag(parent: &Path) -> String {
    let p = parent.display().to_string();
    if p.ends_with('/') || p.ends_with('\\') {
        format!("/Fo:{p}")
    } else {
        format!("/Fo:{p}/")
    }
}

fn candidate_bins(is_windows: bool, c_std: CStd) -> &'static [&'static str] {
    match (is_windows, c_std) {
        (true, CStd::C23) => &["clang-cl.exe", "clang", "gcc"],
        (true, CStd::Cpp23) => &["cl.exe", "clang-cl.exe", "clang++", "g++"],
        (true, CStd::C11) => &["cl.exe", "clang-cl.exe", "clang", "gcc"],
        (false, CStd::Cpp23) => &["clang++", "c++", "g++", "clang", "cc", "gcc"],
        (false, _) => &["clang", "cc", "gcc"],
    }
}

/// Supported C compiler CLI dialects.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CcDriver {
    /// GCC, Clang, or POSIX `cc` driver using `-std=...` and `-o`.
    GnuClang,
    /// LLVM `clang-cl` driver using MSVC wrapper flags and `/clang:-std=...`.
    ClangCl,
    /// Native Microsoft Visual C++ `cl.exe` driver using `/std:c11`.
    MsvcCl,
}

/// ISO C/C++ standard selector controlled by `SRX_SN_C_STD`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum CStd {
    #[default]
    C11,
    C23,
    Cpp23,
}

impl CStd {
    /// Returns the short standard name (`"c11"`, `"c23"`, or `"c++23"`).
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::C11 => "c11",
            Self::C23 => "c23",
            Self::Cpp23 => "c++23",
        }
    }

    /// Parses `SRX_SN_C_STD` strictly (`c11`, `c23`, or `c++23`/`cpp23`; unset/empty defaults to `c11`).
    pub fn parse(raw: Option<&str>) -> Result<Self, String> {
        let Some(raw) = raw else {
            return Ok(Self::C11);
        };
        if has_control_or_invisible_allow_tab(raw) {
            return Err(
                "Invalid SRX_SN_C_STD: contains control or invisible characters.".to_owned(),
            );
        }
        match raw.trim_matches([' ', '\t']) {
            "" | "c11" => Ok(Self::C11),
            "c23" => Ok(Self::C23),
            "c++23" | "cpp23" => Ok(Self::Cpp23),
            other => Err(format!(
                "Invalid SRX_SN_C_STD='{}'; expected 'c11', 'c23', or 'c++23'.",
                scrub_and_bound_error_token(other, 64)
            )),
        }
    }

    /// Reads `SRX_SN_C_STD` from the current process environment.
    pub fn from_env() -> Result<Self, String> {
        match env::var("SRX_SN_C_STD") {
            Ok(v) => Self::parse(Some(&v)),
            Err(env::VarError::NotPresent) => Ok(Self::C11),
            Err(env::VarError::NotUnicode(_)) => {
                Err("Invalid non-UTF-8 SRX_SN_C_STD; expected 'c11', 'c23', or 'c++23'.".to_owned())
            }
        }
    }
}

/// Sanitizer mode for host test and differential verification builds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SanMode {
    #[default]
    None,
    Ubsan,
    AsanUbsan,
    Msan,
    Tsan,
}

/// Per-invocation compiler options shared across harnesses.
#[derive(Clone, Copy, Debug)]
pub struct CompileOpts<'a> {
    /// Optimization flag token (`"-O0"`, `"-O2"`, `"/O2"`, or `""`).
    pub opt: &'a str,
    /// Enable debug symbols (`-g` / `/Zi`).
    pub debug: bool,
    /// Enable reproducible output (`/Brepro` on `MsvcCl`).
    pub repro: bool,
    /// Compile only without linking (`-c` / `/c`).
    pub compile_only: bool,
    /// Sanitizer mode.
    pub san: SanMode,
    /// Extra driver-specific flags appended after baseline flags.
    pub extra_flags: &'a [&'a str],
    /// Preprocessor macro definitions without `-D` / `/D` prefix.
    pub defines: &'a [&'a str],
}

impl Default for CompileOpts<'_> {
    fn default() -> Self {
        Self {
            opt: "",
            debug: false,
            repro: false,
            compile_only: false,
            san: SanMode::None,
            extra_flags: &[],
            defines: &[],
        }
    }
}

/// Resolved C compiler binary, CLI driver dialect, and requested C standard.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CcToolchain {
    pub bin: String,
    pub driver: CcDriver,
    pub c_std: CStd,
}

/// Detects [`CcDriver`] from a compiler path or binary name.
///
/// Matches `clang-cl` / `clang-cl.exe` **before** `cl` / `cl.exe` so full paths
/// ending in `clang-cl.exe` are never misclassified as native MSVC `cl.exe`.
pub fn detect_driver(bin: &str) -> CcDriver {
    let fname = Path::new(bin)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(bin);
    let fname = fname.rsplit('\\').next().unwrap_or(fname);
    let lower = fname.trim().to_ascii_lowercase();
    if lower == "clang-cl" || lower == "clang-cl.exe" {
        CcDriver::ClangCl
    } else if lower == "cl" || lower == "cl.exe" {
        CcDriver::MsvcCl
    } else {
        CcDriver::GnuClang
    }
}

fn is_link_input(path: &Path) -> bool {
    matches!(
        path.extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase)
            .as_deref(),
        Some("o" | "obj" | "a" | "lib" | "so" | "dylib")
    )
}

/// Validates that `driver` supports `c_std`.
pub fn validate_driver_std(driver: CcDriver, c_std: CStd) -> Result<(), String> {
    if driver == CcDriver::MsvcCl && c_std == CStd::C23 {
        return Err("MSVC cl.exe does not support -std=c23".to_owned());
    }
    Ok(())
}

/// Searches `PATH` for `name` (or returns `Some(path)` if `name` exists on disk).
pub fn find_in_path(name: &str) -> Option<PathBuf> {
    if name.trim().is_empty() || name.len() > MAX_CC_ARG_BYTES || has_control_or_invisible(name) {
        return None;
    }
    let p = Path::new(name);
    if p.is_file() {
        return Some(p.to_path_buf());
    }
    let path_var = env::var_os("PATH")?;
    for dir in env::split_paths(&path_var) {
        let cand = dir.join(name);
        if cand.is_file() {
            return Some(cand);
        }
    }
    None
}

impl CcToolchain {
    /// Builds a validated toolchain from an explicit binary and C standard.
    pub fn from_parts(bin: impl Into<String>, c_std: CStd) -> Result<Self, String> {
        let bin = bin.into();
        if bin.trim().is_empty()
            || bin.len() > MAX_CC_ARG_BYTES
            || bin.starts_with('-')
            || bin.starts_with('@')
            || has_control_or_invisible(&bin)
        {
            return Err("Invalid C compiler binary path.".to_owned());
        }
        let driver = detect_driver(&bin);
        validate_driver_std(driver, c_std)?;
        Ok(Self { bin, driver, c_std })
    }

    /// Resolves the toolchain from `SRX_SN_CC` (or platform defaults) and `SRX_SN_C_STD`.
    pub fn detect() -> Result<Option<Self>, String> {
        let c_std = CStd::from_env()?;
        match env::var("SRX_SN_CC") {
            Ok(explicit) => {
                if has_control_or_invisible_allow_tab(&explicit) {
                    return Err(
                        "Invalid SRX_SN_CC: contains control or invisible characters.".to_owned(),
                    );
                }
                let trimmed = explicit.trim_matches([' ', '\t']);
                if !trimmed.is_empty() {
                    return Self::from_parts(trimmed.to_owned(), c_std).map(Some);
                }
            }
            Err(env::VarError::NotPresent) => {}
            Err(env::VarError::NotUnicode(_)) => {
                return Err("Invalid non-UTF-8 SRX_SN_CC.".to_owned());
            }
        }
        for cand in candidate_bins(cfg!(windows), c_std) {
            let driver = detect_driver(cand);
            if validate_driver_std(driver, c_std).is_err() {
                continue;
            }
            let probe = if matches!(driver, CcDriver::MsvcCl | CcDriver::ClangCl) {
                Command::new(cand).arg("/?").output()
            } else {
                Command::new(cand).arg("--version").output()
            };
            if probe.is_ok_and(|o| o.status.success() || matches!(driver, CcDriver::MsvcCl)) {
                return Ok(Some(Self {
                    bin: (*cand).to_owned(),
                    driver,
                    c_std,
                }));
            }
        }
        Ok(None)
    }

    /// Returns `true` when using `MsvcCl` or `ClangCl` CLI conventions.
    pub const fn is_msvc_like(&self) -> bool {
        matches!(self.driver, CcDriver::MsvcCl | CcDriver::ClangCl)
    }

    /// Returns the object file extension for this driver (`"obj"` or `"o"`).
    pub const fn obj_ext(&self) -> &'static str {
        match self.driver {
            CcDriver::GnuClang => "o",
            CcDriver::ClangCl | CcDriver::MsvcCl => "obj",
        }
    }

    /// Returns the executable suffix for this driver (`".exe"` on MSVC-like drivers or Windows).
    pub const fn exe_suffix(&self) -> &'static str {
        match self.driver {
            CcDriver::ClangCl | CcDriver::MsvcCl => ".exe",
            CcDriver::GnuClang if cfg!(target_os = "windows") => ".exe",
            CcDriver::GnuClang => "",
        }
    }

    /// Returns the compiler identifier tag (`"c11:<bin>"` or `"c23:<bin>"`).
    pub fn tag(&self) -> String {
        format!("{}:{}", self.c_std.as_str(), self.bin)
    }

    /// Constructs baseline and option flags for a compilation command.
    pub fn build_command(
        &self,
        include_dirs: &[&Path],
        sources: &[&Path],
        output: &Path,
        opts: &CompileOpts<'_>,
    ) -> Result<Command, String> {
        validate_driver_std(self.driver, self.c_std)?;
        if opts.opt.len() > MAX_CC_ARG_BYTES
            || opts.opt.starts_with('@')
            || has_control_or_invisible(opts.opt)
        {
            return Err(
                "Invalid optimization flag: oversized, response-file, or contains control/invisible chars."
                    .to_owned(),
            );
        }
        for flag in opts.extra_flags {
            if flag.len() > MAX_CC_ARG_BYTES
                || flag.starts_with('@')
                || has_control_or_invisible(flag)
            {
                return Err(
                    "Invalid extra compiler flag: oversized, response-file, or contains control/invisible chars."
                        .to_owned(),
                );
            }
        }
        for def in opts.defines {
            if def.is_empty()
                || def.len() > MAX_CC_ARG_BYTES
                || def.starts_with('-')
                || def.starts_with('/')
                || def.starts_with('@')
                || def.chars().any(char::is_whitespace)
                || has_control_or_invisible(def)
            {
                return Err("Invalid preprocessor define.".to_owned());
            }
        }
        for inc in include_dirs {
            validate_cc_path(inc, "include directory")?;
        }
        for src in sources {
            validate_source_path(src)?;
        }
        validate_cc_path(output, "output path")?;
        let mut cmd = Command::new(&self.bin);
        match self.driver {
            CcDriver::GnuClang => {
                cmd.args([
                    format!("-std={}", self.c_std.as_str()),
                    "-Wall".to_owned(),
                    "-Wextra".to_owned(),
                    "-pedantic-errors".to_owned(),
                    "-Werror".to_owned(),
                    "-ffp-contract=off".to_owned(),
                ]);
                if self.c_std == CStd::Cpp23 {
                    cmd.args(["-fno-exceptions", "-fno-rtti"]);
                }
                if !opts.opt.is_empty() {
                    let mapped = match opts.opt {
                        "/O2" => "-O2",
                        "/O0" | "/Od" => "-O0",
                        other => other,
                    };
                    cmd.arg(mapped);
                }
                if opts.debug {
                    cmd.arg("-g");
                }
                match opts.san {
                    SanMode::None => {}
                    SanMode::Ubsan => {
                        cmd.args(["-fsanitize=undefined", "-fno-sanitize-recover=all"]);
                    }
                    SanMode::AsanUbsan => {
                        cmd.args([
                            "-fsanitize=address,undefined",
                            "-fno-sanitize-recover=all",
                            "-fno-omit-frame-pointer",
                        ]);
                    }
                    SanMode::Msan => {
                        cmd.args([
                            "-fsanitize=memory",
                            "-fno-sanitize-recover=all",
                            "-fno-omit-frame-pointer",
                        ]);
                    }
                    SanMode::Tsan => {
                        cmd.args([
                            "-fsanitize=thread",
                            "-fno-sanitize-recover=all",
                            "-fno-omit-frame-pointer",
                        ]);
                    }
                }
                for def in opts.defines {
                    cmd.arg(format!("-D{def}"));
                }
                for flag in opts.extra_flags {
                    cmd.arg(flag);
                }
                for inc in include_dirs {
                    cmd.arg("-I").arg(inc);
                }
                if opts.compile_only {
                    cmd.arg("-c");
                }
                let mut in_cpp_mode = false;
                for src in sources {
                    if self.c_std == CStd::Cpp23 && !is_link_input(src) {
                        if !in_cpp_mode {
                            cmd.args(["-x", "c++"]);
                            in_cpp_mode = true;
                        }
                        cmd.arg(src);
                    } else {
                        if in_cpp_mode {
                            cmd.args(["-x", "none"]);
                            in_cpp_mode = false;
                        }
                        cmd.arg(src);
                    }
                }
                if in_cpp_mode {
                    cmd.args(["-x", "none"]);
                }
                cmd.arg("-o").arg(output);
            }
            CcDriver::ClangCl => {
                cmd.arg("/nologo");
                if self.c_std == CStd::Cpp23 {
                    cmd.args([
                        "/clang:-std=c++23",
                        "/clang:-pedantic-errors",
                        "/clang:-fno-exceptions",
                        "/clang:-fno-rtti",
                    ]);
                } else {
                    cmd.args([
                        format!("/clang:-std={}", self.c_std.as_str()),
                        "/clang:-pedantic-errors".to_owned(),
                    ]);
                }
                cmd.args(["/W4", "/WX", "/fp:strict", "/D_CRT_SECURE_NO_WARNINGS"]);
                if !opts.opt.is_empty() {
                    let mapped = match opts.opt {
                        "-O2" => "/O2",
                        "-O0" => "/Od",
                        other => other,
                    };
                    cmd.arg(mapped);
                }
                if opts.debug {
                    cmd.arg("/Zi");
                }
                match opts.san {
                    SanMode::None => {
                        cmd.arg("/MT");
                    }
                    SanMode::Ubsan => {
                        cmd.args(["/MT", "-fsanitize-trap=undefined"]);
                    }
                    SanMode::AsanUbsan => {
                        if find_in_path("clang_rt.asan_dynamic-x86_64.dll").is_none() {
                            return Err(
                                "clang-cl ASan requires clang_rt.asan_dynamic-x86_64.dll on PATH"
                                    .to_owned(),
                            );
                        }
                        cmd.args(["/MD", "-fsanitize=address", "-fsanitize-trap=undefined"]);
                    }
                    SanMode::Msan => {
                        return Err("MSan is supported on Linux Clang only".to_owned());
                    }
                    SanMode::Tsan => {
                        return Err("TSan is not supported with clang-cl".to_owned());
                    }
                }
                for def in opts.defines {
                    cmd.arg(format!("/D{def}"));
                }
                for flag in opts.extra_flags {
                    cmd.arg(flag);
                }
                for inc in include_dirs {
                    cmd.arg(format!("/I{}", inc.display()));
                }
                if opts.compile_only {
                    cmd.arg("/c");
                    cmd.arg(format!("/Fo:{}", output.display()));
                } else {
                    if let Some(parent) = output.parent().filter(|p| !p.as_os_str().is_empty()) {
                        cmd.arg(format_msvc_obj_dir_flag(parent));
                    }
                    cmd.arg(format!("/Fe:{}", output.display()));
                }
                for src in sources {
                    if self.c_std == CStd::Cpp23 && !is_link_input(src) {
                        cmd.arg("/Tp");
                    }
                    cmd.arg(src);
                }
            }
            CcDriver::MsvcCl => {
                if opts.san != SanMode::None {
                    return Err("Sanitizers are not supported with MSVC cl.exe".to_owned());
                }
                if self.c_std == CStd::Cpp23 {
                    cmd.args([
                        "/nologo",
                        "/std:c++23",
                        "/EHs-c-",
                        "/GR-",
                        "/W4",
                        "/WX",
                        "/permissive-",
                        "/fp:strict",
                        "/D_CRT_SECURE_NO_WARNINGS",
                        "/D_HAS_EXCEPTIONS=0",
                    ]);
                } else {
                    cmd.args([
                        "/nologo",
                        "/std:c11",
                        "/W4",
                        "/WX",
                        "/permissive-",
                        "/fp:strict",
                        "/D_CRT_SECURE_NO_WARNINGS",
                    ]);
                }
                if !opts.opt.is_empty() {
                    let mapped = match opts.opt {
                        "-O2" => "/O2",
                        "-O0" => "/Od",
                        other => other,
                    };
                    cmd.arg(mapped);
                }
                if opts.debug {
                    cmd.arg("/Zi");
                }
                if opts.repro {
                    cmd.arg("/Brepro");
                }
                for def in opts.defines {
                    cmd.arg(format!("/D{def}"));
                }
                for flag in opts.extra_flags {
                    if self.c_std == CStd::Cpp23 && *flag == "/experimental:c11atomics" {
                        continue;
                    }
                    cmd.arg(flag);
                }
                for inc in include_dirs {
                    cmd.arg(format!("/I{}", inc.display()));
                }
                if opts.compile_only {
                    cmd.arg("/c");
                    cmd.arg(format!("/Fo:{}", output.display()));
                } else {
                    if let Some(parent) = output.parent().filter(|p| !p.as_os_str().is_empty()) {
                        cmd.arg(format_msvc_obj_dir_flag(parent));
                    }
                    cmd.arg(format!("/Fe:{}", output.display()));
                }
                for src in sources {
                    if self.c_std == CStd::Cpp23 && !is_link_input(src) {
                        cmd.arg("/Tp");
                    }
                    cmd.arg(src);
                }
            }
        }
        Ok(cmd)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detect_driver_matches_clang_cl_before_cl() {
        assert_eq!(detect_driver("clang-cl"), CcDriver::ClangCl);
        assert_eq!(detect_driver("clang-cl.exe"), CcDriver::ClangCl);
        assert_eq!(
            detect_driver(r"C:\Program Files\LLVM\bin\clang-cl.exe"),
            CcDriver::ClangCl
        );
        assert_eq!(detect_driver("cl"), CcDriver::MsvcCl);
        assert_eq!(detect_driver("cl.exe"), CcDriver::MsvcCl);
        assert_eq!(detect_driver("CL"), CcDriver::MsvcCl);
        assert_eq!(detect_driver("C:\\MSVC\\cl.exe"), CcDriver::MsvcCl);
        assert_eq!(detect_driver("clang"), CcDriver::GnuClang);
        assert_eq!(detect_driver("gcc-14"), CcDriver::GnuClang);
        assert_eq!(detect_driver("/usr/bin/cc"), CcDriver::GnuClang);
    }

    #[test]
    fn c_std_parse_and_msvc_c23_rejection() -> Result<(), String> {
        assert_eq!(CStd::parse(None)?, CStd::C11);
        assert_eq!(CStd::parse(Some(""))?, CStd::C11);
        assert_eq!(CStd::parse(Some("c11"))?, CStd::C11);
        assert_eq!(CStd::parse(Some("c23"))?, CStd::C23);
        assert_eq!(CStd::parse(Some("c++23"))?, CStd::Cpp23);
        assert_eq!(CStd::parse(Some("cpp23"))?, CStd::Cpp23);
        assert!(CStd::parse(Some("gnu23")).is_err());

        assert!(CcToolchain::from_parts("cl.exe", CStd::C11).is_ok());
        assert!(CcToolchain::from_parts("cl.exe", CStd::C23).is_err());
        assert!(CcToolchain::from_parts("cl.exe", CStd::Cpp23).is_ok());
        assert!(CcToolchain::from_parts("clang-cl.exe", CStd::C23).is_ok());
        assert!(CcToolchain::from_parts("clang-cl.exe", CStd::Cpp23).is_ok());
        assert!(CcToolchain::from_parts("gcc-14", CStd::C23).is_ok());
        assert!(CcToolchain::from_parts("g++-14", CStd::Cpp23).is_ok());
        Ok(())
    }

    #[test]
    fn build_command_emits_expected_cpp23_driver_flags() -> Result<(), String> {
        let inc = Path::new("abi");
        let src = Path::new("mod.c");
        let obj = Path::new("helper.o");
        let out = Path::new("mod.exe");

        let gnu = CcToolchain::from_parts("clang++", CStd::Cpp23)?;
        let cmd_gnu = gnu.build_command(&[inc], &[src, obj], out, &CompileOpts::default())?;
        let args_gnu: Vec<_> = cmd_gnu
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert!(args_gnu.contains(&"-std=c++23".to_owned()));
        assert!(args_gnu.contains(&"-fno-exceptions".to_owned()));
        assert!(args_gnu.contains(&"-fno-rtti".to_owned()));
        assert_eq!(args_gnu.iter().filter(|a| *a == "-x").count(), 2);

        let ccl = CcToolchain::from_parts("clang-cl.exe", CStd::Cpp23)?;
        let win_obj = Path::new("helper.obj");
        let win_out = Path::new("build/mod.exe");
        let cmd_ccl =
            ccl.build_command(&[inc], &[src, win_obj], win_out, &CompileOpts::default())?;
        let args_ccl: Vec<_> = cmd_ccl
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert!(!args_ccl.contains(&"/TP".to_owned()));
        assert_eq!(args_ccl.iter().filter(|a| *a == "/Tp").count(), 1);
        let ccl_tp = args_ccl
            .iter()
            .position(|a| a == "/Tp")
            .ok_or_else(|| "missing /Tp for clang-cl".to_owned())?;
        assert_eq!(args_ccl.get(ccl_tp + 1).map(String::as_str), Some("mod.c"));
        assert!(args_ccl.contains(&"/Fo:build/".to_owned()));
        assert!(args_ccl.contains(&"/Fe:build/mod.exe".to_owned()));
        assert!(args_ccl.contains(&"/clang:-std=c++23".to_owned()));
        assert!(args_ccl.contains(&"/clang:-fno-exceptions".to_owned()));
        assert!(args_ccl.contains(&"/clang:-fno-rtti".to_owned()));

        let msvc = CcToolchain::from_parts("cl.exe", CStd::Cpp23)?;
        let opts = CompileOpts {
            extra_flags: &["/experimental:c11atomics"],
            ..CompileOpts::default()
        };
        let cmd_msvc = msvc.build_command(&[inc], &[src, win_obj], win_out, &opts)?;
        let args_msvc: Vec<_> = cmd_msvc
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert!(!args_msvc.contains(&"/TP".to_owned()));
        assert_eq!(args_msvc.iter().filter(|a| *a == "/Tp").count(), 1);
        let msvc_tp = args_msvc
            .iter()
            .position(|a| a == "/Tp")
            .ok_or_else(|| "missing /Tp for msvc".to_owned())?;
        assert_eq!(
            args_msvc.get(msvc_tp + 1).map(String::as_str),
            Some("mod.c")
        );
        assert!(args_msvc.contains(&"/Fo:build/".to_owned()));
        assert!(args_msvc.contains(&"/Fe:build/mod.exe".to_owned()));
        assert!(args_msvc.contains(&"/std:c++23".to_owned()));
        assert!(!args_msvc.contains(&"/std:c++23preview".to_owned()));
        assert!(args_msvc.contains(&"/EHs-c-".to_owned()));
        assert!(args_msvc.contains(&"/GR-".to_owned()));
        assert!(args_msvc.contains(&"/D_HAS_EXCEPTIONS=0".to_owned()));
        assert!(!args_msvc.contains(&"/experimental:c11atomics".to_owned()));
        Ok(())
    }

    #[test]
    fn build_command_emits_expected_driver_flags() -> Result<(), String> {
        let inc = Path::new("abi");
        let src = Path::new("mod.c");
        let out = Path::new("mod.o");

        let gnu = CcToolchain::from_parts("clang", CStd::C23)?;
        let cmd_gnu = gnu.build_command(&[inc], &[src], out, &CompileOpts::default())?;
        let args_gnu: Vec<_> = cmd_gnu
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert!(args_gnu.contains(&"-std=c23".to_owned()));
        assert!(args_gnu.contains(&"-pedantic-errors".to_owned()));
        assert!(args_gnu.contains(&"-Werror".to_owned()));

        let ccl = CcToolchain::from_parts("clang-cl.exe", CStd::C23)?;
        let cmd_ccl = ccl.build_command(
            &[inc],
            &[src],
            Path::new("mod.exe"),
            &CompileOpts::default(),
        )?;
        let args_ccl: Vec<_> = cmd_ccl
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert!(args_ccl.contains(&"/clang:-std=c23".to_owned()));
        assert!(args_ccl.contains(&"/clang:-pedantic-errors".to_owned()));
        assert!(args_ccl.contains(&"/MT".to_owned()));
        assert!(!args_ccl.contains(&"/permissive-".to_owned()));

        let msvc = CcToolchain::from_parts("cl.exe", CStd::C11)?;
        let opts = CompileOpts {
            repro: true,
            extra_flags: &["/experimental:c11atomics"],
            defines: &["SN_TRAP_HOST_MOCK=1"],
            ..CompileOpts::default()
        };
        let cmd_msvc = msvc.build_command(&[inc], &[src], Path::new("mod.exe"), &opts)?;
        let args_msvc: Vec<_> = cmd_msvc
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert!(args_msvc.contains(&"/std:c11".to_owned()));
        assert!(args_msvc.contains(&"/permissive-".to_owned()));
        assert!(args_msvc.contains(&"/Brepro".to_owned()));
        assert!(args_msvc.contains(&"/experimental:c11atomics".to_owned()));
        assert!(args_msvc.contains(&"/DSN_TRAP_HOST_MOCK=1".to_owned()));
        Ok(())
    }

    #[test]
    fn cc_driver_rejects_control_bidi_and_invalid_bin_or_defines() -> Result<(), String> {
        assert_eq!(CStd::parse(Some(" c11\t"))?, CStd::C11);
        for bad_std in ["c11\n", "\u{202E}c11", "\x0cc23"] {
            assert!(CStd::parse(Some(bad_std)).is_err(), "std={bad_std:?}");
        }
        let huge = "c".repeat(MAX_CC_ARG_BYTES + 1);
        for bad_bin in ["", "-clang", huge.as_str(), "clang\u{202E}", "clang\n"] {
            assert!(
                CcToolchain::from_parts(bad_bin, CStd::C11).is_err(),
                "bin={bad_bin:?}"
            );
        }
        let tc = CcToolchain::from_parts("clang", CStd::C11)?;
        let inc = Path::new("abi");
        let src = Path::new("mod.c");
        let out = Path::new("mod.o");
        for opts in [
            CompileOpts {
                opt: "-O2\u{202E}",
                ..CompileOpts::default()
            },
            CompileOpts {
                extra_flags: &["-Wall\n"],
                ..CompileOpts::default()
            },
            CompileOpts {
                defines: &[""],
                ..CompileOpts::default()
            },
            CompileOpts {
                defines: &["-DFOO"],
                ..CompileOpts::default()
            },
            CompileOpts {
                defines: &["/DFOO"],
                ..CompileOpts::default()
            },
            CompileOpts {
                defines: &["FOO BAR=1"],
                ..CompileOpts::default()
            },
            CompileOpts {
                defines: &["FOO\u{200B}=1"],
                ..CompileOpts::default()
            },
        ] {
            assert!(tc.build_command(&[inc], &[src], out, &opts).is_err());
        }
        Ok(())
    }

    #[test]
    fn cc_driver_scrubs_errors_guards_paths_sanitizers_and_closes_cpp_mode() -> Result<(), String> {
        let err_sk = match CStd::parse(Some("SRX-PQC-SK1:cc_secret")) {
            Ok(v) => panic!("expected error, got {v:?}"),
            Err(e) => e,
        };
        assert!(err_sk.contains("[REDACTED:K-INV-12]"), "{err_sk}");
        assert!(!err_sk.contains("cc_secret"), "{err_sk}");

        let err_bearer = match CStd::parse(Some("Bearer tok_secret_value")) {
            Ok(v) => panic!("expected error, got {v:?}"),
            Err(e) => e,
        };
        assert!(err_bearer.contains("[REDACTED:K-INV-12]"), "{err_bearer}");
        assert!(!err_bearer.contains("tok_secret_value"), "{err_bearer}");

        let long_std = "x".repeat(500);
        let err_long = match CStd::parse(Some(&long_std)) {
            Ok(v) => panic!("expected error, got {v:?}"),
            Err(e) => e,
        };
        assert!(err_long.len() < 160, "error too long: {}", err_long.len());

        for bad_bin in ["   ", "@resp.txt"] {
            assert!(
                CcToolchain::from_parts(bad_bin, CStd::C11).is_err(),
                "bin={bad_bin:?}"
            );
        }

        let too_long = "a".repeat(MAX_CC_ARG_BYTES + 1);
        let tc = CcToolchain::from_parts("clang", CStd::C11)?;
        let out = Path::new("out");
        for opts in [
            CompileOpts {
                opt: &too_long,
                ..CompileOpts::default()
            },
            CompileOpts {
                opt: "@opt.rsp",
                ..CompileOpts::default()
            },
            CompileOpts {
                extra_flags: &[&too_long],
                ..CompileOpts::default()
            },
            CompileOpts {
                extra_flags: &["@flags.rsp"],
                ..CompileOpts::default()
            },
            CompileOpts {
                defines: &[&too_long],
                ..CompileOpts::default()
            },
            CompileOpts {
                defines: &["@defs.rsp"],
                ..CompileOpts::default()
            },
        ] {
            assert!(tc.build_command(&[], &[], out, &opts).is_err());
        }

        for bad_inc in [
            Path::new(""),
            Path::new("   "),
            Path::new("inc\u{202E}"),
            Path::new(&too_long),
        ] {
            assert!(
                tc.build_command(&[bad_inc], &[], out, &CompileOpts::default())
                    .is_err()
            );
        }
        for bad_src in [
            Path::new(""),
            Path::new("   "),
            Path::new("-x"),
            Path::new("@srcs.rsp"),
            Path::new("mod.c\n"),
            Path::new(&too_long),
        ] {
            assert!(
                tc.build_command(&[], &[bad_src], out, &CompileOpts::default())
                    .is_err()
            );
        }
        for bad_out in [
            Path::new(""),
            Path::new("   "),
            Path::new("out\x1b"),
            Path::new(&too_long),
        ] {
            assert!(
                tc.build_command(&[], &[], bad_out, &CompileOpts::default())
                    .is_err()
            );
        }

        #[cfg(unix)]
        {
            use std::ffi::OsStr;
            use std::os::unix::ffi::OsStrExt;
            let bad_path = Path::new(OsStr::from_bytes(b"bad\xff.c"));
            assert!(
                tc.build_command(&[], &[bad_path], out, &CompileOpts::default())
                    .is_err()
            );
        }

        let msvc = CcToolchain::from_parts("cl.exe", CStd::C11)?;
        assert!(
            msvc.build_command(
                &[],
                &[],
                out,
                &CompileOpts {
                    san: SanMode::Ubsan,
                    ..CompileOpts::default()
                }
            )
            .is_err()
        );

        assert!(!candidate_bins(true, CStd::C23).contains(&"cl.exe"));
        assert_eq!(
            candidate_bins(true, CStd::C23).first(),
            Some(&"clang-cl.exe")
        );
        assert!(candidate_bins(true, CStd::C11).contains(&"cl.exe"));
        assert!(candidate_bins(true, CStd::Cpp23).contains(&"cl.exe"));

        let gnu_cpp = CcToolchain::from_parts("clang++", CStd::Cpp23)?;
        let cpp_args: Vec<_> = gnu_cpp
            .build_command(&[], &[Path::new("mod.c")], out, &CompileOpts::default())?
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        let o_pos = cpp_args
            .iter()
            .position(|a| a == "-o")
            .ok_or_else(|| "missing -o flag".to_owned())?;
        assert!(o_pos >= 5);
        assert_eq!(
            &cpp_args[o_pos - 5..o_pos],
            &["-x", "c++", "mod.c", "-x", "none"]
        );

        assert_eq!(format_msvc_obj_dir_flag(Path::new("build")), "/Fo:build/");
        assert_eq!(format_msvc_obj_dir_flag(Path::new("/")), "/Fo:/");
        assert_eq!(format_msvc_obj_dir_flag(Path::new("C:\\")), "/Fo:C:\\");
        Ok(())
    }
}
