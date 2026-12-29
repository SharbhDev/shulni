//! Permanent zero-dependency pure-`std` C compiler driver helper for `sn-xtask`.
//!
//! Used by `sn_diff.rs` and `bench.rs` (`run_g0` only; never overrides
//! `arm-none-eabi-gcc` in `eval_rp2350_sram_json`). Consolidated per `design/c23-backend.md` §2.

use std::env;
use std::path::Path;
use std::process::Command;

const MAX_CC_ARG_BYTES: usize = 4_096;

fn has_control_or_invisible_allow_tab(s: &str) -> bool {
    s.chars()
        .any(|c| (c.is_control() && c != '\t') || crate::is_invisible_or_bidi(c))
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
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::C11 => "c11",
            Self::C23 => "c23",
            Self::Cpp23 => "c++23",
        }
    }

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
                crate::scrub_terminal_text(other, 64, false)
            )),
        }
    }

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

/// Sanitizer mode for differential verification builds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SanMode {
    #[default]
    None,
    Ubsan,
    AsanUbsan,
    Msan,
    Tsan,
}

/// Per-invocation compiler options shared by `sn_diff` and `bench`.
#[derive(Clone, Copy, Debug)]
pub struct CompileOpts<'a> {
    pub opt: &'a str,
    pub debug: bool,
    pub repro: bool,
    pub compile_only: bool,
    pub san: SanMode,
    pub extra_flags: &'a [&'a str],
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

/// Resolved C compiler binary, driver dialect, and requested C standard.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CcToolchain {
    pub bin: String,
    pub driver: CcDriver,
    pub c_std: CStd,
}

/// Detects [`CcDriver`] from a compiler path or binary name.
///
/// Matches `clang-cl` / `clang-cl.exe` **before** `cl` / `cl.exe`.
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

pub fn validate_driver_std(driver: CcDriver, c_std: CStd) -> Result<(), String> {
    if driver == CcDriver::MsvcCl && c_std == CStd::C23 {
        return Err("MSVC cl.exe does not support -std=c23".to_owned());
    }
    Ok(())
}

fn validate_cc_path(path: &Path, label: &str) -> Result<(), String> {
    if path.as_os_str().is_empty() || path.as_os_str().len() > MAX_CC_ARG_BYTES {
        return Err(format!("Invalid {label}: empty or exceeds max length."));
    }
    let Some(s) = path.to_str() else {
        return Err(format!("Invalid {label}: path must be valid UTF-8."));
    };
    if s.trim().is_empty() || s.chars().any(crate::is_control_or_invisible) {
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

impl CcToolchain {
    pub fn from_parts(bin: impl Into<String>, c_std: CStd) -> Result<Self, String> {
        let bin = bin.into();
        if bin.trim().is_empty()
            || bin.len() > MAX_CC_ARG_BYTES
            || bin.starts_with('-')
            || bin.starts_with('@')
            || bin.chars().any(crate::is_control_or_invisible)
        {
            return Err("Invalid C compiler binary path.".to_owned());
        }
        let driver = detect_driver(&bin);
        validate_driver_std(driver, c_std)?;
        Ok(Self { bin, driver, c_std })
    }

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

    pub const fn is_msvc_like(&self) -> bool {
        matches!(self.driver, CcDriver::MsvcCl | CcDriver::ClangCl)
    }

    pub const fn obj_ext(&self) -> &'static str {
        match self.driver {
            CcDriver::GnuClang => "o",
            CcDriver::ClangCl | CcDriver::MsvcCl => "obj",
        }
    }

    pub fn tag(&self) -> String {
        format!("{}:{}", self.c_std.as_str(), self.bin)
    }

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
            || opts.opt.chars().any(crate::is_control_or_invisible)
        {
            return Err(
                "Invalid optimization flag: oversized, response-file, or contains control or invisible chars."
                    .to_owned(),
            );
        }
        for flag in opts.extra_flags {
            if flag.len() > MAX_CC_ARG_BYTES
                || flag.starts_with('@')
                || flag.chars().any(crate::is_control_or_invisible)
            {
                return Err(
                    "Invalid extra compiler flag: oversized, response-file, or contains control or invisible chars."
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
                || def.chars().any(crate::is_control_or_invisible)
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
                        if crate::g2::find_in_path("clang_rt.asan_dynamic-x86_64.dll").is_none() {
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
            detect_driver(r"C:\LLVM\bin\clang-cl.exe"),
            CcDriver::ClangCl
        );
        assert_eq!(detect_driver("cl"), CcDriver::MsvcCl);
        assert_eq!(detect_driver("cl.exe"), CcDriver::MsvcCl);
        assert_eq!(detect_driver("CL"), CcDriver::MsvcCl);
        assert_eq!(detect_driver("clang"), CcDriver::GnuClang);
        assert_eq!(detect_driver("gcc-14"), CcDriver::GnuClang);
    }

    #[test]
    fn c_std_parse_and_msvc_c23_rejection() -> Result<(), String> {
        assert_eq!(CStd::parse(None)?, CStd::C11);
        assert_eq!(CStd::parse(Some("c11"))?, CStd::C11);
        assert_eq!(CStd::parse(Some("c23"))?, CStd::C23);
        assert_eq!(CStd::parse(Some("c++23"))?, CStd::Cpp23);
        assert_eq!(CStd::parse(Some("cpp23"))?, CStd::Cpp23);
        assert!(CStd::parse(Some("c99")).is_err());

        assert!(CcToolchain::from_parts("cl.exe", CStd::C11).is_ok());
        assert!(CcToolchain::from_parts("cl.exe", CStd::C23).is_err());
        assert!(CcToolchain::from_parts("cl.exe", CStd::Cpp23).is_ok());
        assert!(CcToolchain::from_parts("clang-cl.exe", CStd::C23).is_ok());
        assert!(CcToolchain::from_parts("clang-cl.exe", CStd::Cpp23).is_ok());
        assert_eq!(
            CcToolchain::from_parts("clang", CStd::C11)?.tag(),
            "c11:clang"
        );
        assert_eq!(
            CcToolchain::from_parts("clang", CStd::C23)?.tag(),
            "c23:clang"
        );
        assert_eq!(
            CcToolchain::from_parts("clang++", CStd::Cpp23)?.tag(),
            "c++23:clang++"
        );
        Ok(())
    }

    #[test]
    fn cc_driver_rejects_control_bidi_invalid_bin_defines_and_msvc_sanitizers() -> Result<(), String>
    {
        assert_eq!(CStd::parse(Some(" c11\t"))?, CStd::C11);
        assert_eq!(CStd::parse(Some("c++23"))?, CStd::Cpp23);
        assert_eq!(CStd::parse(Some("cpp23"))?, CStd::Cpp23);
        for bad_std in ["c11\n", "c11\x1b", "c11\u{202E}", "c11\u{3164}"] {
            assert!(CStd::parse(Some(bad_std)).is_err(), "std={bad_std:?}");
        }

        let too_long = "c".repeat(MAX_CC_ARG_BYTES + 1);
        for bad_bin in ["", "   ", "-clang", &too_long, "clang\x1b", "clang\u{202E}"] {
            assert!(
                CcToolchain::from_parts(bad_bin, CStd::C11).is_err(),
                "bin={bad_bin:?}"
            );
        }

        let gnu = CcToolchain::from_parts("clang", CStd::C11)?;
        let out = Path::new("out");
        assert!(
            gnu.build_command(
                &[],
                &[],
                out,
                &CompileOpts {
                    opt: &too_long,
                    ..CompileOpts::default()
                }
            )
            .is_err()
        );
        assert!(
            gnu.build_command(
                &[],
                &[],
                out,
                &CompileOpts {
                    extra_flags: &[&too_long],
                    ..CompileOpts::default()
                }
            )
            .is_err()
        );
        assert!(
            gnu.build_command(
                &[],
                &[],
                out,
                &CompileOpts {
                    defines: &[&too_long],
                    ..CompileOpts::default()
                }
            )
            .is_err()
        );
        assert!(
            gnu.build_command(
                &[Path::new("inc\u{202E}")],
                &[],
                out,
                &CompileOpts::default()
            )
            .is_err()
        );
        assert!(
            gnu.build_command(&[], &[Path::new(&too_long)], out, &CompileOpts::default())
                .is_err()
        );
        assert!(
            gnu.build_command(&[], &[], Path::new("out\x1b"), &CompileOpts::default())
                .is_err()
        );
        assert!(
            gnu.build_command(
                &[],
                &[],
                out,
                &CompileOpts {
                    opt: "-O2\u{202E}",
                    ..CompileOpts::default()
                }
            )
            .is_err()
        );
        assert!(
            gnu.build_command(
                &[],
                &[],
                out,
                &CompileOpts {
                    extra_flags: &["-Wall\x1b"],
                    ..CompileOpts::default()
                }
            )
            .is_err()
        );
        for bad_def in ["", "-D", "/D", "A B", "A\u{202E}"] {
            assert!(
                gnu.build_command(
                    &[],
                    &[],
                    out,
                    &CompileOpts {
                        defines: &[bad_def],
                        ..CompileOpts::default()
                    }
                )
                .is_err(),
                "def={bad_def:?}"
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
        Ok(())
    }

    #[test]
    fn cpp23_msvc_and_clang_cl_use_per_source_tp_and_std_cpp23() -> Result<(), String> {
        let inc = Path::new("abi");
        let src = Path::new("mod.c");
        let obj = Path::new("helper.obj");
        let out = Path::new("build/mod.exe");

        let ccl = CcToolchain::from_parts("clang-cl.exe", CStd::Cpp23)?;
        let ccl_args: Vec<_> = ccl
            .build_command(&[inc], &[src, obj], out, &CompileOpts::default())?
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert!(!ccl_args.contains(&"/TP".to_owned()));
        assert_eq!(ccl_args.iter().filter(|a| *a == "/Tp").count(), 1);
        let ccl_tp = ccl_args
            .iter()
            .position(|a| a == "/Tp")
            .ok_or_else(|| "missing /Tp for clang-cl".to_owned())?;
        assert_eq!(ccl_args.get(ccl_tp + 1).map(String::as_str), Some("mod.c"));
        assert!(ccl_args.contains(&"/Fo:build/".to_owned()));
        assert!(ccl_args.contains(&"/Fe:build/mod.exe".to_owned()));

        let msvc = CcToolchain::from_parts("cl.exe", CStd::Cpp23)?;
        let msvc_args: Vec<_> = msvc
            .build_command(&[inc], &[src, obj], out, &CompileOpts::default())?
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert!(!msvc_args.contains(&"/TP".to_owned()));
        assert_eq!(msvc_args.iter().filter(|a| *a == "/Tp").count(), 1);
        let msvc_tp = msvc_args
            .iter()
            .position(|a| a == "/Tp")
            .ok_or_else(|| "missing /Tp for msvc".to_owned())?;
        assert_eq!(
            msvc_args.get(msvc_tp + 1).map(String::as_str),
            Some("mod.c")
        );
        assert!(msvc_args.contains(&"/Fo:build/".to_owned()));
        assert!(msvc_args.contains(&"/Fe:build/mod.exe".to_owned()));
        assert!(msvc_args.contains(&"/std:c++23".to_owned()));
        assert!(!msvc_args.contains(&"/std:c++23preview".to_owned()));
        Ok(())
    }

    #[test]
    fn c_std_parse_scrubs_secrets_and_bounds_error_and_rejects_non_utf8_paths() {
        let err_secret = match CStd::parse(Some("SRX-PQC-SK1:cc_secret")) {
            Ok(v) => panic!("expected error, got {v:?}"),
            Err(e) => e,
        };
        assert!(err_secret.contains("[REDACTED:K-INV-12]"), "{err_secret}");
        assert!(!err_secret.contains("cc_secret"), "{err_secret}");

        let long_std = "x".repeat(500);
        let err_long = match CStd::parse(Some(&long_std)) {
            Ok(v) => panic!("expected error, got {v:?}"),
            Err(e) => e,
        };
        assert!(err_long.len() < 160, "error too long: {}", err_long.len());

        #[cfg(unix)]
        {
            use std::ffi::OsStr;
            use std::os::unix::ffi::OsStrExt;
            let gnu = match CcToolchain::from_parts("clang", CStd::C11) {
                Ok(t) => t,
                Err(e) => panic!("unexpected toolchain error: {e}"),
            };
            let bad_path = Path::new(OsStr::from_bytes(b"bad\xff.c"));
            assert!(
                gnu.build_command(&[], &[bad_path], Path::new("out"), &CompileOpts::default())
                    .is_err()
            );
        }
    }

    #[test]
    fn cc_driver_guards_response_files_c23_candidates_cpp_mode_and_fo_sep() -> Result<(), String> {
        assert!(CcToolchain::from_parts("@resp.txt", CStd::C11).is_err());
        let gnu = CcToolchain::from_parts("clang", CStd::C11)?;
        let out = Path::new("out");
        for opts in [
            CompileOpts {
                opt: "@opt.rsp",
                ..CompileOpts::default()
            },
            CompileOpts {
                extra_flags: &["@flags.rsp"],
                ..CompileOpts::default()
            },
            CompileOpts {
                defines: &["@defs.rsp"],
                ..CompileOpts::default()
            },
        ] {
            assert!(gnu.build_command(&[], &[], out, &opts).is_err());
        }
        for bad_src in [Path::new("-x"), Path::new("@srcs.rsp")] {
            assert!(
                gnu.build_command(&[], &[bad_src], out, &CompileOpts::default())
                    .is_err()
            );
        }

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
