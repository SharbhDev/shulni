//! Permanent zero-dependency pure-`std` C compiler driver helper for `sn-xtask`.
//!
//! Used by `sn_diff.rs` and `bench.rs` (`run_g0` only; never overrides
//! `arm-none-eabi-gcc` in `eval_rp2350_sram_json`). Consolidated per `design/c23-backend.md` §2.

use std::env;
use std::path::Path;
use std::process::Command;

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
        match raw.map(str::trim) {
            None | Some("") | Some("c11") => Ok(Self::C11),
            Some("c23") => Ok(Self::C23),
            Some("c++23") | Some("cpp23") => Ok(Self::Cpp23),
            Some(other) => Err(format!(
                "Invalid SRX_SN_C_STD='{other}'; expected 'c11', 'c23', or 'c++23'."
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

impl CcToolchain {
    pub fn from_parts(bin: impl Into<String>, c_std: CStd) -> Result<Self, String> {
        let bin = bin.into();
        let driver = detect_driver(&bin);
        validate_driver_std(driver, c_std)?;
        Ok(Self { bin, driver, c_std })
    }

    pub fn detect() -> Result<Option<Self>, String> {
        let c_std = CStd::from_env()?;
        if let Ok(explicit) = env::var("SRX_SN_CC") {
            let trimmed = explicit.trim();
            if !trimmed.is_empty() {
                return Self::from_parts(trimmed.to_owned(), c_std).map(Some);
            }
        }
        let candidates: &[&str] = match (cfg!(windows), c_std) {
            (true, CStd::Cpp23) => &["cl.exe", "clang-cl.exe", "clang++", "g++"],
            (true, _) => &["cl.exe", "clang-cl.exe", "clang", "gcc"],
            (false, CStd::Cpp23) => &["clang++", "c++", "g++", "clang", "cc", "gcc"],
            (false, _) => &["clang", "cc", "gcc"],
        };
        for cand in candidates {
            let probe = if matches!(detect_driver(cand), CcDriver::MsvcCl | CcDriver::ClangCl) {
                Command::new(cand).arg("/?").output()
            } else {
                Command::new(cand).arg("--version").output()
            };
            if probe.is_ok_and(|o| {
                o.status.success() || matches!(detect_driver(cand), CcDriver::MsvcCl)
            }) {
                let driver = detect_driver(cand);
                validate_driver_std(driver, c_std)?;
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
                cmd.arg("-o").arg(output);
            }
            CcDriver::ClangCl => {
                cmd.arg("/nologo");
                if self.c_std == CStd::Cpp23 {
                    cmd.args([
                        "/TP",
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
                    cmd.arg(format!("/Fe:{}", output.display()));
                }
                for src in sources {
                    cmd.arg(src);
                }
            }
            CcDriver::MsvcCl => {
                if self.c_std == CStd::Cpp23 {
                    cmd.args([
                        "/nologo",
                        "/TP",
                        "/std:c++23preview",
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
                    cmd.arg(format!("/Fe:{}", output.display()));
                }
                for src in sources {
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
}
