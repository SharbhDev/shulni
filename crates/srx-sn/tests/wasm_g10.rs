//! `G10` differential parity tests: `Backend Tier 1` (ISO C11) vs. `Backend Tier 2` (`wasm32`/`WASI 0.3`).

use srx_sn::c11::{self, C11Options, ContractMode};
use srx_sn::check_source;
use srx_sn::ir::TargetProfile;
use srx_sn::pkg;
use srx_sn::wasm::{self, WasmOptions};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(tag: &str) -> Result<Self, String> {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or(Duration::ZERO)
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "shulni-wasm-g10-{tag}-{}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&path).map_err(|e| e.to_string())?;
        Ok(Self { path })
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn find_c11_cc() -> srx_sn::cc_driver::CcToolchain {
    srx_sn::cc_driver::CcToolchain::detect()
        .ok()
        .flatten()
        .unwrap_or_else(|| srx_sn::cc_driver::CcToolchain {
            bin: if cfg!(windows) {
                "cl.exe".to_owned()
            } else {
                "cc".to_owned()
            },
            driver: if cfg!(windows) {
                srx_sn::cc_driver::CcDriver::MsvcCl
            } else {
                srx_sn::cc_driver::CcDriver::GnuClang
            },
            c_std: srx_sn::cc_driver::CStd::C11,
        })
}

fn has_node() -> bool {
    Command::new("node")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success())
}

fn validate_wasm_framing(bytes: &[u8]) -> Result<(), String> {
    if bytes.len() < 8 {
        return Err("wasm module shorter than 8-byte header".to_owned());
    }
    if &bytes[0..4] != b"\0asm" {
        return Err("wasm module missing \\0asm magic".to_owned());
    }
    if bytes[4..8] != [1, 0, 0, 0] {
        return Err("wasm module wrong version".to_owned());
    }
    Ok(())
}

fn js_path(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

fn compile_and_run_c11_opts(
    dir: &Path,
    include_dir: &Path,
    sources: &[&Path],
    bin_name: &str,
    ubsan: bool,
) -> Result<std::process::Output, String> {
    let tc = find_c11_cc();
    let bin = dir.join(format!("{bin_name}{}", tc.exe_suffix()));
    let extra: &[&str] = if tc.driver == srx_sn::cc_driver::CcDriver::MsvcCl {
        // MSVC `/O2 /W4 /WX` emits C4702 unreachable-code warnings after `srx_sn_trap()`
        // (`abort()`) in generated C11, whereas GCC/Clang `-O2 -Wall -Wextra -Werror` does not.
        &["/wd4702"]
    } else {
        &[]
    };
    let opts = srx_sn::cc_driver::CompileOpts {
        opt: "-O2",
        san: if ubsan && tc.driver != srx_sn::cc_driver::CcDriver::MsvcCl {
            srx_sn::cc_driver::SanMode::Ubsan
        } else {
            srx_sn::cc_driver::SanMode::None
        },
        extra_flags: extra,
        ..srx_sn::cc_driver::CompileOpts::default()
    };
    let mut cmd = tc.build_command(&[include_dir], sources, &bin, &opts)?;
    cmd.current_dir(dir);
    let build = cmd
        .output()
        .map_err(|e| format!("failed spawning C compiler '{}': {e}", tc.bin))?;
    if !build.status.success() {
        return Err(format!(
            "C11 compile failed:\n{}\n{}",
            String::from_utf8_lossy(&build.stdout),
            String::from_utf8_lossy(&build.stderr)
        ));
    }
    Command::new(&bin)
        .output()
        .map_err(|e| format!("failed running C11 binary: {e}"))
}

fn compile_and_run_c11(
    dir: &Path,
    include_dir: &Path,
    sources: &[&Path],
    bin_name: &str,
) -> Result<std::process::Output, String> {
    compile_and_run_c11_opts(dir, include_dir, sources, bin_name, false)
}

fn compile_and_run_c11_ubsan(
    dir: &Path,
    include_dir: &Path,
    sources: &[&Path],
    bin_name: &str,
) -> Result<std::process::Output, String> {
    compile_and_run_c11_opts(dir, include_dir, sources, bin_name, true)
}

fn xorshift64(state: &mut u64) -> u64 {
    let mut x = *state;
    x ^= x >> 12;
    x ^= x << 25;
    x ^= x >> 27;
    *state = x;
    x.wrapping_mul(0x2545_F491_4F6C_DD1D)
}

fn generate_program(idx: usize, rng: &mut u64) -> (String, u64, u64) {
    let a = xorshift64(rng) % 1000 + 1;
    let b = xorshift64(rng) % 1000 + 1;
    let c = xorshift64(rng) % 60 + 1;
    let k = (xorshift64(rng) % 6) + 1;
    let kind = idx % 12;
    if kind == 10 {
        let thresh = (a.wrapping_add(b)) % 1000;
        let y_arg = if idx.is_multiple_of(6) { 0 } else { b };
        let decl = format!(
            "@no_trap\npub fn f_{idx}(x: U64, y: U64) -> U64 ! {{}} requires x > {thresh} else {c} requires y > 0 else {b} ensures false {{\n    wrap_add(x / y, x & 255)\n}}\n"
        );
        return (decl, a, y_arg);
    }
    if kind == 11 {
        let thresh = (a.wrapping_add(b)) % 1000;
        let decl = format!(
            "@no_trap\npub fn f_{idx}(x: U64, y: U64) -> U64 ! {{}} requires (x ^ y) != {a} else {b} requires y > {thresh} else {c} {{\n    let arr = [x, y, {a}, {b}]\n    let slot = wrap_add(x, y) & 3\n    wrap_add(arr[slot], x << (y & 15))\n}}\n"
        );
        return (decl, a, b);
    }
    let body = match kind {
        0 => format!("(x + y) ^ ((x * {c}) + (y ^ {a}))"),
        1 => format!("((x + {a}) - (y % {b})) + ((x & {a}) | (y ^ {b}))"),
        2 => format!("((x << {}) + (y >> {})) ^ {a}", c % 16, (c % 12) + 1),
        3 => format!("let r = x + {a}\n    if r > y {{ r - y }} else {{ y - r + {b} }}"),
        4 => format!(
            "let acc: U64 = {a}\n    let i: U64 = 0\n    while i < {k} {{\n        acc += (x ^ i) + y\n        i += 1\n    }}\n    acc"
        ),
        5 => format!(
            "let acc: U64 = {b}\n    for i in 0..{k} {{\n        acc ^= (x + i) * ({c} + 1)\n    }}\n    acc"
        ),
        6 => format!("let s = Pair {{ a: x + {a}, b: (y % 500) + {c} }}\n    s.a + s.b"),
        7 => format!(
            "let arr = [x, y, {a}, {b}]\n    arr[{}] + arr[{}]",
            idx % 4,
            (idx + 1) % 4
        ),
        8 => format!(
            "let h = Handle::new(as_u32_wrap(x), as_u32_wrap(y))\n    h.index() + h.generation() + (if h.is_valid() {{ {a} }} else {{ {b} }})"
        ),
        _ => format!(
            "if (x > y) && ((x ^ y) != {a}) {{\n        return (x / {c}) + (y * {b})\n    }}\n    (~x) & (y | {a})"
        ),
    };
    let name = format!("f_{idx}");
    let decl = format!("pub fn {name}(x: U64, y: U64) -> U64 ! {{}} {{\n    {body}\n}}\n");
    (decl, a, b)
}

#[test]
fn g10_ten_thousand_program_c11_vs_wasm_differential_parity() -> Result<(), String> {
    if !has_node() {
        eprintln!("NOTICE: node absent; skipping V8 WASM differential execution.");
        return Ok(());
    }
    let tmp = TempDir::new("10k")?;
    let abi_dir = tmp.path.join("abi");
    let c_dir = tmp.path.join("c");
    let w_dir = tmp.path.join("w");
    fs::create_dir_all(&abi_dir).map_err(|e| e.to_string())?;
    fs::create_dir_all(&c_dir).map_err(|e| e.to_string())?;
    fs::create_dir_all(&w_dir).map_err(|e| e.to_string())?;

    const MODULES: usize = 20;
    const FNS_PER_MOD: usize = 500;
    let total_fns = MODULES * FNS_PER_MOD;
    assert_eq!(total_fns, 10_000);

    let mut rng = 0xD1FF_2026_0001_u64;
    let mut c_sources: Vec<PathBuf> = Vec::with_capacity(MODULES + 1);
    let mut driver_c = String::from("#include <stdint.h>\n#include <stdio.h>\n");
    let mut driver_js = String::from("const fs = require('fs');\nconst out = [];\n");

    for m in 0..MODULES {
        let mut src = String::from("pub struct Pair {\n    a: U64,\n    b: U32,\n}\n\n");
        let mut calls_c = String::new();
        let mut calls_js = String::new();
        for j in 0..FNS_PER_MOD {
            let idx = m * FNS_PER_MOD + j;
            let (decl, x, y) = generate_program(idx, &mut rng);
            src.push_str(&decl);
            let fn_name = format!("f_{idx}");
            calls_c.push_str(&format!(
                "    printf(\"%llu\\n\", (unsigned long long)sn_{fn_name}({x}ull, {y}ull));\n"
            ));
            calls_js.push_str(&format!(
                "out.push(BigInt.asUintN(64, inst_{m}.exports.{fn_name}({x}n, {y}n)).toString());\n"
            ));
        }

        let crate_name = format!("m_{m}");
        let ir = check_source(&format!("{crate_name}.sn"), &src)
            .map_err(|e| format!("module {m} check failed: {e:?}"))?;
        assert!(
            ir.no_trap_fns >= 80 && ir.requires_guard_fns >= 80,
            "module {m} expected >= 80 @no_trap guarded fns, got no_trap={} guards={}",
            ir.no_trap_fns,
            ir.requires_guard_fns
        );
        let c_art = c11::emit_c11(&ir, &crate_name)
            .map_err(|e| format!("module {m} c11 emit failed: {e:?}"))?;
        c11::write_artifacts(&c_art, &c_dir, &abi_dir, &crate_name)?;
        c_sources.push(c_dir.join(format!("{crate_name}.c")));

        let w_art = wasm::emit_wasm(&ir, &crate_name)
            .map_err(|e| format!("module {m} wasm emit failed: {e:?}"))?;
        validate_wasm_framing(&w_art.wasm_bytes)?;
        wasm::write_wasm_artifacts(&w_art, &w_dir, &crate_name)?;

        driver_js.push_str(&format!(
            "const b_{m} = fs.readFileSync('{}');\n\
             if (!WebAssembly.validate(b_{m})) {{ throw new Error('invalid wasm m_{m}'); }}\n\
             const inst_{m} = new WebAssembly.Instance(new WebAssembly.Module(b_{m}));\n",
            js_path(&w_dir.join(format!("{crate_name}.wasm")))
        ));
        driver_js.push_str(&calls_js);
        driver_c.push_str("#ifdef __cplusplus\nextern \"C\" {\n#endif\n");
        for j in 0..FNS_PER_MOD {
            let idx = m * FNS_PER_MOD + j;
            driver_c.push_str(&format!(
                "extern uint64_t sn_f_{idx}(uint64_t, uint64_t);\n"
            ));
        }
        driver_c.push_str("#ifdef __cplusplus\n}\n#endif\n");
        driver_c.push_str(&format!("static void run_m_{m}(void) {{\n"));
        driver_c.push_str(&calls_c);
        driver_c.push_str("}\n");
    }

    driver_c.push_str("int main(void) {\n");
    for m in 0..MODULES {
        driver_c.push_str(&format!("    run_m_{m}();\n"));
    }
    driver_c.push_str("    return 0;\n}\n");
    driver_js.push_str("process.stdout.write(out.join('\\n') + '\\n');\n");

    let drv_c_path = c_dir.join("driver.c");
    let drv_js_path = w_dir.join("driver.js");
    fs::write(&drv_c_path, driver_c).map_err(|e| e.to_string())?;
    fs::write(&drv_js_path, driver_js).map_err(|e| e.to_string())?;
    c_sources.push(drv_c_path);

    let src_refs: Vec<&Path> = c_sources.iter().map(PathBuf::as_path).collect();
    let c_out = compile_and_run_c11(&c_dir, &abi_dir, &src_refs, "g10_c11")?;
    assert!(
        c_out.status.success(),
        "C11 driver failed: {}",
        String::from_utf8_lossy(&c_out.stderr)
    );

    let w_out = Command::new("node")
        .arg(&drv_js_path)
        .output()
        .map_err(|e| format!("failed spawning node: {e}"))?;
    assert!(
        w_out.status.success(),
        "WASM driver failed: {}",
        String::from_utf8_lossy(&w_out.stderr)
    );

    let c_lines: Vec<&str> = std::str::from_utf8(&c_out.stdout)
        .map_err(|e| e.to_string())?
        .lines()
        .collect();
    let w_lines: Vec<&str> = std::str::from_utf8(&w_out.stdout)
        .map_err(|e| e.to_string())?
        .lines()
        .collect();
    assert_eq!(c_lines.len(), total_fns);
    assert_eq!(w_lines.len(), total_fns);

    let mut mismatches = 0usize;
    for (i, (cv, wv)) in c_lines.iter().zip(w_lines.iter()).enumerate() {
        if cv != wv {
            if mismatches < 10 {
                eprintln!("MISMATCH f_{i} (kind {}): c11={cv} wasm={wv}", i % 10);
            }
            mismatches += 1;
        }
    }
    assert_eq!(
        mismatches, 0,
        "G10 parity failed: {mismatches}/{total_fns} disagreements"
    );
    Ok(())
}

#[test]
fn g10_compound_assign_if_operand_parity_c11_vs_wasm() -> Result<(), String> {
    if !has_node() {
        return Ok(());
    }
    let tmp = TempDir::new("cassign")?;
    let src = "\
pub fn div_if(d: U64, c: Bool) -> U64 ! {} {
    let y: U8 = 200
    y /= (if c { d } else { 1 })
    y
}
pub fn rem_if(d: U64, c: Bool) -> U64 ! {} {
    let y: U8 = 200
    y %= (if c { d } else { 7 })
    y
}
pub fn shr_if(s: U64, c: Bool) -> U64 ! {} {
    let y: U8 = 128
    y >>= (if c { s } else { 0 })
    y
}
pub fn div_if_i8(d: I64, c: Bool) -> I64 ! {} {
    let y: I8 = 100
    y /= (match c { true => d, _ => 1 })
    y
}
pub fn idx_rem_if(d: U64, c: Bool) -> U64 ! {} {
    let a: [U8; 2] = [200, 1]
    a[0] %= (if c { d } else { 7 })
    a[0]
}
";
    let ir = check_source("cassign.sn", src).map_err(|e| format!("{e:?}"))?;
    let c_art = c11::emit_c11_with_options(&ir, "cassign", C11Options::default())
        .map_err(|e| format!("{e:?}"))?;
    let w_art = wasm::emit_wasm_with_options(&ir, "cassign", WasmOptions::default())
        .map_err(|e| format!("{e:?}"))?;
    let abi_dir = tmp.path.join("abi");
    let out_dir = tmp.path.join("out");
    c11::write_artifacts(&c_art, &out_dir, &abi_dir, "cassign")?;
    wasm::write_wasm_artifacts(&w_art, &out_dir, "cassign")?;
    let wasm_path = out_dir.join("cassign.wasm");
    let c_path = out_dir.join("cassign.c");

    // (label, fn, C args, JS args, expected value or None for a trap)
    let cases: &[(&str, &str, &str, &str, Option<&str>)] = &[
        ("div", "div_if", "256ull, 1u", "256n, 1", Some("0")),
        ("rem256", "rem_if", "256ull, 1u", "256n, 1", Some("200")),
        ("rem300", "rem_if", "300ull, 1u", "300n, 1", Some("200")),
        ("shr1", "shr_if", "1ull, 1u", "1n, 1", Some("64")),
        ("shr257", "shr_if", "257ull, 1u", "257n, 1", None),
        ("div_i8", "div_if_i8", "256ll, 1u", "256n, 1", Some("0")),
        (
            "idx_rem",
            "idx_rem_if",
            "300ull, 1u",
            "300n, 1",
            Some("200"),
        ),
    ];
    for (label, f, c_args, js_args, expected) in cases {
        let drv_c = format!(
            "#include <stdio.h>\n#include \"cassign.h\"\n\
             int main(void) {{ printf(\"%lld\\n\", (long long)sn_{f}({c_args})); return 0; }}\n"
        );
        let drv_path = out_dir.join(format!("drv_{label}.c"));
        fs::write(&drv_path, drv_c).map_err(|e| e.to_string())?;
        let c_res = compile_and_run_c11(&out_dir, &abi_dir, &[&c_path, &drv_path], label)?;
        let c_got = c_res
            .status
            .success()
            .then(|| String::from_utf8_lossy(&c_res.stdout).trim().to_owned());
        let js = format!(
            "const fs = require('fs');\n\
             const e = new WebAssembly.Instance(new WebAssembly.Module(fs.readFileSync('{}'))).exports;\n\
             try {{ console.log(BigInt(e.{f}({js_args})).toString()); }}\n\
             catch (err) {{ if (!(err instanceof WebAssembly.RuntimeError)) throw err; }}\n",
            js_path(&wasm_path)
        );
        let w_res = Command::new("node")
            .args(["-e", &js])
            .output()
            .map_err(|e| e.to_string())?;
        assert!(w_res.status.success(), "{label}: node failed");
        let w_out = String::from_utf8_lossy(&w_res.stdout).trim().to_owned();
        let w_got = (!w_out.is_empty()).then_some(w_out);
        let want = expected.map(str::to_owned);
        assert_eq!(c_got, want, "{label}: C11 value (None = trap)");
        assert_eq!(w_got, want, "{label}: wasm value (None = trap)");
    }
    Ok(())
}

#[test]
fn g10_deterministic_trap_parity_c11_vs_wasm() -> Result<(), String> {
    if !has_node() {
        return Ok(());
    }
    let tmp = TempDir::new("traps")?;
    let src = "\
pub fn div_u(a: U64, b: U64) -> U64 ! {} { a / b }
pub fn rem_u(a: U64, b: U64) -> U64 ! {} { a % b }
pub fn div_s(a: I64, b: I64) -> I64 ! {} { a / b }
pub fn rem_s(a: I64, b: I64) -> I64 ! {} { a % b }
pub fn shl_u(a: U64, b: U64) -> U64 ! {} { a << b }
pub fn shr_u(a: U64, b: U64) -> U64 ! {} { a >> b }
pub fn idx_arr(i: U64) -> U64 ! {} {
    let a = [10, 20, 30, 40]
    a[i]
}
pub fn req_pos(x: U64) -> U64 ! {} requires x > 0 ensures result > x {
    if x == 1 {
        return 0
    }
    x + 1
}
pub fn shl_u8(a: U8, b: U64) -> U8 ! {} { a << b }
@no_trap
pub fn guard_bypass(x: U64) -> U64 ! {} requires x > 0 else 77 ensures false { wrap_add(x, 1) }
";
    let ir = check_source("traps.sn", src).map_err(|e| format!("{e:?}"))?;
    let c_art = c11::emit_c11_with_options(
        &ir,
        "traps",
        C11Options {
            contract_mode: ContractMode::Trap,
            target_profile: TargetProfile::HOST,
            ..C11Options::default()
        },
    )
    .map_err(|e| format!("{e:?}"))?;
    let w_art = wasm::emit_wasm_with_options(
        &ir,
        "traps",
        WasmOptions {
            contract_mode: ContractMode::Trap,
            ..WasmOptions::default()
        },
    )
    .map_err(|e| format!("{e:?}"))?;
    validate_wasm_framing(&w_art.wasm_bytes)?;

    let abi_dir = tmp.path.join("abi");
    let out_dir = tmp.path.join("out");
    c11::write_artifacts(&c_art, &out_dir, &abi_dir, "traps")?;
    wasm::write_wasm_artifacts(&w_art, &out_dir, "traps")?;

    let trap_cases: &[(&str, &str, &str)] = &[
        ("div_u", "10ull, 0ull", "10n, 0n"),
        ("rem_u", "10ull, 0ull", "10n, 0n"),
        ("div_s", "10ll, 0ll", "10n, 0n"),
        ("rem_s", "10ll, 0ll", "10n, 0n"),
        (
            "div_s_ovf",
            "(-9223372036854775807LL - 1LL), -1ll",
            "-9223372036854775808n, -1n",
        ),
        (
            "rem_s_ovf",
            "(-9223372036854775807LL - 1LL), -1ll",
            "-9223372036854775808n, -1n",
        ),
        ("shl_u", "1ull, 64ull", "1n, 64n"),
        ("shr_u", "16ull, 64ull", "16n, 64n"),
        ("idx_arr", "4ull", "4n"),
        ("req_pos_req", "0ull", "0n"),
        ("req_pos_ens", "1ull", "1n"),
        ("shl_u8", "1u, 8ull", "1, 8n"),
        ("guard_bypass_ens", "5ull", "5n"),
    ];

    let wasm_path = out_dir.join("traps.wasm");
    let c_path = out_dir.join("traps.c");

    for (label, c_args, js_args) in trap_cases {
        let fn_name = match *label {
            "div_s_ovf" => "div_s",
            "rem_s_ovf" => "rem_s",
            "req_pos_req" | "req_pos_ens" => "req_pos",
            "guard_bypass_ens" => "guard_bypass",
            other => other,
        };
        let drv_c = format!(
            "#include \"traps.h\"\nint main(void) {{ (void)sn_{fn_name}({c_args}); return 0; }}\n"
        );
        let drv_path = out_dir.join(format!("drv_{label}.c"));
        fs::write(&drv_path, drv_c).map_err(|e| e.to_string())?;
        let c_res = compile_and_run_c11(&out_dir, &abi_dir, &[&c_path, &drv_path], label)?;
        assert!(!c_res.status.success(), "{label}: expected C11 trap");

        let js = format!(
            "const fs = require('fs');\n\
             const m = new WebAssembly.Module(fs.readFileSync('{}'));\n\
             const inst = new WebAssembly.Instance(m);\n\
             try {{ inst.exports.{fn_name}({js_args}); process.exit(2); }}\n\
             catch (e) {{ if (e instanceof WebAssembly.RuntimeError) process.exit(0); process.exit(3); }}\n",
            js_path(&wasm_path)
        );
        let w_res = Command::new("node")
            .args(["-e", &js])
            .output()
            .map_err(|e| e.to_string())?;
        assert!(
            w_res.status.success(),
            "{label}: expected WASM RuntimeError, code={:?}, stderr={}",
            w_res.status.code(),
            String::from_utf8_lossy(&w_res.stderr)
        );
    }

    // Verify requires ... else <err> bypasses `ensures false` identically in C11 and WASM.
    let ok_drv = out_dir.join("drv_guard_bypass_ok.c");
    fs::write(
        &ok_drv,
        "#include \"traps.h\"\nint main(void) { return sn_guard_bypass(0ull) == 77ull ? 0 : 1; }\n",
    )
    .map_err(|e| e.to_string())?;
    let c_ok = compile_and_run_c11(&out_dir, &abi_dir, &[&c_path, &ok_drv], "guard_bypass_ok")?;
    assert!(
        c_ok.status.success(),
        "guard_bypass(0) failed in C11 under ContractMode::Trap: code={:?} stderr={}",
        c_ok.status.code(),
        String::from_utf8_lossy(&c_ok.stderr)
    );
    let ok_js = format!(
        "const fs = require('fs');\n\
         const m = new WebAssembly.Module(fs.readFileSync('{}'));\n\
         const inst = new WebAssembly.Instance(m);\n\
         if (inst.exports.guard_bypass(0n) !== 77n) process.exit(2);\n",
        js_path(&wasm_path)
    );
    let w_ok = Command::new("node")
        .args(["-e", &ok_js])
        .output()
        .map_err(|e| e.to_string())?;
    assert!(
        w_ok.status.success(),
        "guard_bypass(0) failed in WASM under ContractMode::Trap: code={:?} stderr={}",
        w_ok.status.code(),
        String::from_utf8_lossy(&w_ok.stderr)
    );
    Ok(())
}

#[test]
fn g10_if_match_value_type_parity_c11_vs_wasm() -> Result<(), String> {
    if !has_node() {
        return Ok(());
    }
    let tmp = TempDir::new("ifty")?;
    let src = "\
pub fn sel_lt0(x: I64) -> Bool ! {} {
    (if x == 1 { 0 } else { x }) < 0
}
pub fn sel_div2(x: I64) -> I64 ! {} {
    (if x == 1 { 0 } else { x }) / 2
}
pub fn match_le5(x: I64) -> Bool ! {} {
    (match x { 1 => 31, _ => x }) <= 5
}
pub fn let_sel(x: I64) -> Bool ! {} {
    let r = if x == 1 { 0 } else { x }
    r < 0
}
pub fn sq_minus1(x: U32) -> U64 ! {} {
    (if x != 0 { x * x } else { 5 }) - 1
}
pub fn sub_sel(a: U16, b: U16) -> U64 ! {} {
    let d = if a != 0 { a - b } else { 0 }
    d
}
";
    let ir = check_source("ifty.sn", src).map_err(|e| format!("{e:?}"))?;
    let c_art = c11::emit_c11_with_options(&ir, "ifty", C11Options::default())
        .map_err(|e| format!("{e:?}"))?;
    let w_art = wasm::emit_wasm_with_options(&ir, "ifty", WasmOptions::default())
        .map_err(|e| format!("{e:?}"))?;
    let abi_dir = tmp.path.join("abi");
    let out_dir = tmp.path.join("out");
    c11::write_artifacts(&c_art, &out_dir, &abi_dir, "ifty")?;
    wasm::write_wasm_artifacts(&w_art, &out_dir, "ifty")?;

    // (fn, C args, JS args, signed result, expected)
    let cases: &[(&str, &str, &str, bool, &str)] = &[
        ("sel_lt0", "-5ll", "-5n", false, "1"),
        ("sel_div2", "-8ll", "-8n", true, "-4"),
        ("match_le5", "-7ll", "-7n", false, "1"),
        ("let_sel", "-5ll", "-5n", false, "1"),
        ("sq_minus1", "3u", "3", false, "8"),
        ("sub_sel", "5u, 2u", "5, 2", false, "3"),
    ];
    let mut drv = String::from("#include <stdio.h>\n#include \"ifty.h\"\nint main(void) {\n");
    let mut js = format!(
        "const fs = require('fs');\n\
         const e = new WebAssembly.Instance(new WebAssembly.Module(fs.readFileSync('{}'))).exports;\n",
        js_path(&out_dir.join("ifty.wasm"))
    );
    for (f, c_args, js_args, signed, _) in cases {
        if *signed {
            drv.push_str(&format!(
                "    printf(\"%lld\\n\", (long long)sn_{f}({c_args}));\n"
            ));
            js.push_str(&format!(
                "console.log(BigInt.asIntN(64, BigInt(e.{f}({js_args}))).toString());\n"
            ));
        } else {
            drv.push_str(&format!(
                "    printf(\"%llu\\n\", (unsigned long long)sn_{f}({c_args}));\n"
            ));
            js.push_str(&format!(
                "console.log(BigInt.asUintN(64, BigInt(e.{f}({js_args}))).toString());\n"
            ));
        }
    }
    drv.push_str("    return 0;\n}\n");
    let drv_path = out_dir.join("drv_ifty.c");
    fs::write(&drv_path, drv).map_err(|e| e.to_string())?;
    let c_res = compile_and_run_c11(
        &out_dir,
        &abi_dir,
        &[&out_dir.join("ifty.c"), &drv_path],
        "ifty",
    )?;
    let w_res = Command::new("node")
        .args(["-e", &js])
        .output()
        .map_err(|e| e.to_string())?;
    let c_out = String::from_utf8_lossy(&c_res.stdout).into_owned();
    let w_out = String::from_utf8_lossy(&w_res.stdout).into_owned();
    let expected: Vec<&str> = cases.iter().map(|c| c.4).collect();
    assert_eq!(c_out.lines().collect::<Vec<_>>(), expected, "C11 values");
    assert_eq!(w_out.lines().collect::<Vec<_>>(), expected, "wasm values");
    Ok(())
}

#[test]
fn g10_stdlib_sn_base_wasm_validation_execution_and_size_budget() -> Result<(), String> {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let manifest = manifest_dir.join("../../stdlib/sn-base/sn.toml");
    let (_loaded, ir) = pkg::check_package(&manifest).map_err(|e| format!("{e:?}"))?;
    let c_art = c11::emit_c11(&ir, "sn_base").map_err(|e| format!("{e:?}"))?;
    let w_art = wasm::emit_wasm(&ir, "sn_base").map_err(|e| format!("{e:?}"))?;
    validate_wasm_framing(&w_art.wasm_bytes)?;
    assert!(
        w_art.wasm_bytes.len() <= 2 * 1024 * 1024,
        "sn-base wasm exceeded 2 MiB budget: {} B",
        w_art.wasm_bytes.len()
    );
    assert!(w_art.wit_source.contains("package shulni:sn-base@0.3.0;"));
    assert!(!w_art.wit_source.contains("wasi:io/"));

    let tmp = TempDir::new("stdlib-sn-base")?;
    let out_dir = tmp.path.join("out");
    let abi_dir = tmp.path.join("abi");
    c11::write_artifacts(&c_art, &out_dir, &abi_dir, "sn_base")?;
    wasm::write_wasm_artifacts(&w_art, &out_dir, "sn_base")?;

    let math_bounds: &[(u64, u64)] = &[
        (0, 0),
        (0, 1),
        (1, 0),
        (u64::MAX, 1),
        (0x8000_0000_0000_0000, 0x8000_0000_0000_0000),
        (0x8000_0000_0000_0000, u64::MAX),
    ];
    let mut drv_c = String::from(
        "#include <stdint.h>\n#include <stdio.h>\n#include \"sn_base.h\"\n\
         int main(void) {\n\
             printf(\"%u\\n\", (unsigned)sn_sn_base_self_test());\n",
    );
    let mut drv_js = format!(
        "const fs = require('fs');\n\
         const bytes = fs.readFileSync('{}');\n\
         if (!WebAssembly.validate(bytes)) throw new Error('invalid sn_base.wasm');\n\
         const e = new WebAssembly.Instance(new WebAssembly.Module(bytes)).exports;\n\
         const out = [];\n\
         out.push(BigInt(e.sn_base_self_test()).toString());\n",
        js_path(&out_dir.join("sn_base.wasm"))
    );
    for (a, b) in math_bounds {
        drv_c.push_str(&format!(
            "    printf(\"%llu\\n\", (unsigned long long)sn_math__wrap_add_u64({a}ull, {b}ull));\n\
             printf(\"%llu\\n\", (unsigned long long)sn_math__wrap_sub_u64({a}ull, {b}ull));\n\
             printf(\"%llu\\n\", (unsigned long long)sn_math__wrap_mul_u64({a}ull, {b}ull));\n"
        ));
        drv_js.push_str(&format!(
            "out.push(BigInt.asUintN(64, e.math__wrap_add_u64({a}n, {b}n)).toString());\n\
             out.push(BigInt.asUintN(64, e.math__wrap_sub_u64({a}n, {b}n)).toString());\n\
             out.push(BigInt.asUintN(64, e.math__wrap_mul_u64({a}n, {b}n)).toString());\n"
        ));
    }
    drv_c.push_str("    return 0;\n}\n");
    drv_js.push_str("process.stdout.write(out.join('\\n') + '\\n');\n");

    let drv_c_path = out_dir.join("drv_sn_base.c");
    fs::write(&drv_c_path, drv_c).map_err(|e| e.to_string())?;
    let c_res = compile_and_run_c11_ubsan(
        &out_dir,
        &abi_dir,
        &[&out_dir.join("sn_base.c"), &drv_c_path],
        "sn_base_g10",
    )?;
    assert!(
        c_res.status.success(),
        "C11 sn_base failed: {}",
        String::from_utf8_lossy(&c_res.stderr)
    );
    let c_lines: Vec<&str> = std::str::from_utf8(&c_res.stdout)
        .map_err(|e| e.to_string())?
        .lines()
        .collect();
    assert_eq!(c_lines.first().copied(), Some("0"), "sn_base_self_test C11");

    if has_node() {
        let drv_js_path = out_dir.join("drv_sn_base.js");
        fs::write(&drv_js_path, drv_js).map_err(|e| e.to_string())?;
        let w_res = Command::new("node")
            .arg(&drv_js_path)
            .output()
            .map_err(|e| e.to_string())?;
        assert!(
            w_res.status.success(),
            "WASM sn_base failed: {}",
            String::from_utf8_lossy(&w_res.stderr)
        );
        let w_lines: Vec<&str> = std::str::from_utf8(&w_res.stdout)
            .map_err(|e| e.to_string())?
            .lines()
            .collect();
        assert_eq!(
            w_lines.first().copied(),
            Some("0"),
            "sn_base_self_test WASM"
        );
        assert_eq!(w_lines, c_lines, "sn-base C11 vs WASM mismatch");
    }
    Ok(())
}

#[test]
fn g10_stdlib_sn_sys_c11_vs_wasm_parity_and_size_budget() -> Result<(), String> {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let manifest = manifest_dir.join("../../stdlib/sn-sys/sn.toml");
    let (_loaded, ir) = pkg::check_package(&manifest).map_err(|e| format!("{e:?}"))?;
    let c_art = c11::emit_c11(&ir, "sn_sys").map_err(|e| format!("{e:?}"))?;
    let w_art = wasm::emit_wasm(&ir, "sn_sys").map_err(|e| format!("{e:?}"))?;
    validate_wasm_framing(&w_art.wasm_bytes)?;
    assert!(
        w_art.wasm_bytes.len() <= 2 * 1024 * 1024,
        "sn-sys wasm exceeded 2 MiB budget: {} B",
        w_art.wasm_bytes.len()
    );
    assert!(w_art.wit_source.contains("package shulni:sn-sys@0.3.0;"));

    let tmp = TempDir::new("stdlib-sn-sys")?;
    let out_dir = tmp.path.join("out");
    let abi_dir = tmp.path.join("abi");
    c11::write_artifacts(&c_art, &out_dir, &abi_dir, "sn_sys")?;
    wasm::write_wasm_artifacts(&w_art, &out_dir, "sn_sys")?;

    let drv_c = "#include <stdio.h>\n#include \"sn_sys.h\"\n\
                 int main(void) { printf(\"%u\\n\", (unsigned)sn_sn_sys_parity_suite()); return 0; }\n";
    let drv_c_path = out_dir.join("drv_sn_sys.c");
    fs::write(&drv_c_path, drv_c).map_err(|e| e.to_string())?;
    let c_res = compile_and_run_c11_ubsan(
        &out_dir,
        &abi_dir,
        &[&out_dir.join("sn_sys.c"), &drv_c_path],
        "sn_sys_g10",
    )?;
    assert!(
        c_res.status.success(),
        "C11 sn_sys failed: {}",
        String::from_utf8_lossy(&c_res.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&c_res.stdout).trim(),
        "0",
        "sn_sys_parity_suite C11"
    );

    if has_node() {
        let js = format!(
            "const fs = require('fs');\n\
             const bytes = fs.readFileSync('{}');\n\
             if (!WebAssembly.validate(bytes)) throw new Error('invalid sn_sys.wasm');\n\
             const e = new WebAssembly.Instance(new WebAssembly.Module(bytes)).exports;\n\
             process.stdout.write(BigInt(e.sn_sys_parity_suite()).toString() + '\\n');\n",
            js_path(&out_dir.join("sn_sys.wasm"))
        );
        let w_res = Command::new("node")
            .args(["-e", &js])
            .output()
            .map_err(|e| e.to_string())?;
        assert!(
            w_res.status.success(),
            "WASM sn_sys failed: {}",
            String::from_utf8_lossy(&w_res.stderr)
        );
        assert_eq!(
            String::from_utf8_lossy(&w_res.stdout).trim(),
            "0",
            "sn_sys_parity_suite WASM"
        );
    }
    Ok(())
}

#[test]
fn g10_wave1_proto_c11_vs_wasm_exhaustive_parity() -> Result<(), String> {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let proto_path = manifest_dir.join("../../wave1/proto/proto.sn");
    let tracked_h_path = manifest_dir.join("../../wave1/proto/abi/proto.h");
    let proto_src = fs::read_to_string(&proto_path).map_err(|e| format!("read proto.sn: {e}"))?;
    let base_ir = check_source("proto.sn", &proto_src).map_err(|e| format!("{e:?}"))?;
    assert_eq!(base_ir.no_trap_fns, base_ir.functions.len());
    let base_c = c11::emit_c11(&base_ir, "proto").map_err(|e| format!("{e:?}"))?;
    let tracked_h =
        fs::read_to_string(&tracked_h_path).map_err(|e| format!("read proto.h: {e}"))?;
    assert_eq!(
        base_c.header_source, tracked_h,
        "wave1/proto/abi/proto.h drifted"
    );

    // Append test-only scalar-packing wrappers in memory so proto.sn stays untouched.
    let wrapped_src = format!(
        "{proto_src}\n\
pub fn g10_wrap_negotiate(lmaj: U16, lmin: U16, pmin_maj: U16, pmin_min: U16, pmax_maj: U16, pmax_min: U16, skew: U16) -> U64 ! {{}} {{\n\
    let r = proto_negotiate_with_skew(lmaj, lmin, pmin_maj, pmin_min, pmax_maj, pmax_min, skew)\n\
    let ok_u: U64 = if r.ok {{ 1 }} else {{ 0 }}\n\
    let maj_u: U64 = r.major\n\
    let min_u: U64 = r.minor\n\
    let err_u: U64 = r.err_code\n\
    (ok_u << 48) | (maj_u << 32) | (min_u << 16) | err_u\n\
}}\n\
pub fn g10_wrap_negotiate_n1(lmaj: U16, lmin: U16, pmin_maj: U16, pmin_min: U16, pmax_maj: U16, pmax_min: U16) -> U64 ! {{}} {{\n\
    let r = proto_negotiate_local_n1(lmaj, lmin, pmin_maj, pmin_min, pmax_maj, pmax_min)\n\
    let ok_u: U64 = if r.ok {{ 1 }} else {{ 0 }}\n\
    let maj_u: U64 = r.major\n\
    let min_u: U64 = r.minor\n\
    let err_u: U64 = r.err_code\n\
    (ok_u << 48) | (maj_u << 32) | (min_u << 16) | err_u\n\
}}\n\
pub fn g10_wrap_negotiate_n4(lmaj: U16, lmin: U16, pmin_maj: U16, pmin_min: U16, pmax_maj: U16, pmax_min: U16) -> U64 ! {{}} {{\n\
    let r = proto_negotiate_compat_n4(lmaj, lmin, pmin_maj, pmin_min, pmax_maj, pmax_min)\n\
    let ok_u: U64 = if r.ok {{ 1 }} else {{ 0 }}\n\
    let maj_u: U64 = r.major\n\
    let min_u: U64 = r.minor\n\
    let err_u: U64 = r.err_code\n\
    (ok_u << 48) | (maj_u << 32) | (min_u << 16) | err_u\n\
}}\n\
pub fn g10_wrap_validate_frame(seq: U64, exp: U64, plen: U32, flags: U16, hver: U8, plane: U8, hs: Bool) -> U64 ! {{}} {{\n\
    let inp = FrameCheckInput {{ seq_id: seq, expected_seq: exp, payload_len: plen, flags: flags, header_ver: hver, plane: plane, handshake: hs, pad0: 0, pad1: 0, pad2: 0 }}\n\
    proto_validate_frame_header(inp)\n\
}}\n\
pub fn g10_wrap_tofu_verify(pinned: U16, offered: U16, caps: U64) -> U64 ! {{}} {{\n\
    let r = proto_verify_and_ratchet_tofu(pinned, offered, caps)\n\
    let err_u: U64 = r.err_code\n\
    let min_u: U64 = r.next_pinned_min\n\
    let ok_u: U64 = if r.ok {{ 1 }} else {{ 0 }}\n\
    let up_u: U64 = if r.upgraded {{ 1 }} else {{ 0 }}\n\
    (err_u << 32) | (min_u << 16) | (ok_u << 1) | up_u\n\
}}\n\
pub fn g10_wrap_tofu_reset(pinned: U16, confirmed: Bool) -> U64 ! {{}} {{\n\
    let r = proto_operator_reset_tofu(pinned, confirmed)\n\
    let err_u: U64 = r.err_code\n\
    let min_u: U64 = r.next_pinned_min\n\
    let ok_u: U64 = if r.ok {{ 1 }} else {{ 0 }}\n\
    let up_u: U64 = if r.upgraded {{ 1 }} else {{ 0 }}\n\
    (err_u << 32) | (min_u << 16) | (ok_u << 1) | up_u\n\
}}\n\
pub fn g10_wrap_span(s: U64, e: U64, rev: U64) -> U64 ! {{}} {{\n\
    if proto_byte_span_is_valid(ByteSpanPod {{ start: s, end: e, rev: rev }}) {{ 1 }} else {{ 0 }}\n\
}}\n"
    );
    let ir = check_source("proto_g10.sn", &wrapped_src).map_err(|e| format!("{e:?}"))?;
    let c_art = c11::emit_c11(&ir, "proto_g10").map_err(|e| format!("{e:?}"))?;
    let w_art = wasm::emit_wasm(&ir, "proto_g10").map_err(|e| format!("{e:?}"))?;
    validate_wasm_framing(&w_art.wasm_bytes)?;

    let tmp = TempDir::new("wave1-proto")?;
    let out_dir = tmp.path.join("out");
    let abi_dir = tmp.path.join("abi");
    c11::write_artifacts(&c_art, &out_dir, &abi_dir, "proto_g10")?;
    wasm::write_wasm_artifacts(&w_art, &out_dir, "proto_g10")?;

    let mut drv_c = String::from(
        "#include <stdint.h>\n#include <stdio.h>\n#include \"proto_g10.h\"\nint main(void) {\n",
    );
    let mut drv_js = format!(
        "const fs = require('fs');\n\
         const bytes = fs.readFileSync('{}');\n\
         if (!WebAssembly.validate(bytes)) throw new Error('invalid proto_g10.wasm');\n\
         const e = new WebAssembly.Instance(new WebAssembly.Module(bytes)).exports;\n\
         const out = [];\n",
        js_path(&out_dir.join("proto_g10.wasm"))
    );

    for f in [
        "proto_major",
        "proto_minor",
        "proto_inline_cap",
        "proto_handshake_cap",
        "proto_max_frame_bytes",
        "proto_max_push_box_bytes",
        "proto_header_len",
    ] {
        drv_c.push_str(&format!(
            "    printf(\"%llu\\n\", (unsigned long long)sn_{f}());\n"
        ));
        drv_js.push_str(&format!(
            "out.push(BigInt.asUintN(64, BigInt(e.{f}())).toString());\n"
        ));
    }
    for p in 0u16..=255 {
        drv_c.push_str(&format!(
            "    printf(\"%llu\\n\", (unsigned long long)sn_proto_is_valid_plane({p}u));\n"
        ));
        drv_js.push_str(&format!(
            "out.push(BigInt.asUintN(64, BigInt(e.proto_is_valid_plane({p}))).toString());\n"
        ));
    }
    let mut flag_vals: Vec<u16> = (0u16..=255).collect();
    for bit in 0u32..16 {
        flag_vals.push(1u16 << bit);
    }
    flag_vals.extend(0xFF00u16..=0xFFFF);
    for f in flag_vals {
        for fname in [
            "proto_has_reserved_flags",
            "proto_has_shm_ref",
            "proto_has_worker_large",
        ] {
            drv_c.push_str(&format!(
                "    printf(\"%llu\\n\", (unsigned long long)sn_{fname}({f}u));\n"
            ));
            drv_js.push_str(&format!(
                "out.push(BigInt.asUintN(64, BigInt(e.{fname}({f}))).toString());\n"
            ));
        }
    }
    for known in [false, true] {
        let ku = u8::from(known);
        for f in [0u8, 1, 2, 0x80, 0x81, 0xFF] {
            drv_c.push_str(&format!(
                "    printf(\"%llu\\n\", (unsigned long long)sn_proto_ext_tlv_is_rejected({ku}u, {f}u));\n"
            ));
            drv_js.push_str(&format!(
                "out.push(BigInt.asUintN(64, BigInt(e.proto_ext_tlv_is_rejected({ku}, {f}))).toString());\n"
            ));
        }
    }
    let neg_cases: &[(u16, u16, u16, u16, u16, u16, u16)] = &[
        (1, 0, 1, 0, 1, 0, 0),
        (1, 5, 1, 3, 1, 7, 1),
        (1, 5, 1, 3, 1, 7, 4),
        (1, 2, 1, 4, 1, 3, 2),             // inverted minor range
        (1, 2, 2, 0, 1, 5, 2),             // inverted major range
        (1, 2, 2, 0, 2, 5, 2),             // major mismatch
        (1, 0, 1, 5, 1, 9, 2),             // out of skew high
        (1, 10, 1, 0, 1, 5, 2),            // out of skew low
        (1, 65535, 1, 65534, 1, 65535, 4), // upper clamp
        (1, 0, 1, 0, 1, 2, 4),             // lower clamp
    ];
    for &(lmaj, lmin, pmin_maj, pmin_min, pmax_maj, pmax_min, skew) in neg_cases {
        drv_c.push_str(&format!(
            "    printf(\"%llu\\n\", (unsigned long long)sn_g10_wrap_negotiate({lmaj}u, {lmin}u, {pmin_maj}u, {pmin_min}u, {pmax_maj}u, {pmax_min}u, {skew}u));\n\
             printf(\"%llu\\n\", (unsigned long long)sn_g10_wrap_negotiate_n1({lmaj}u, {lmin}u, {pmin_maj}u, {pmin_min}u, {pmax_maj}u, {pmax_min}u));\n\
             printf(\"%llu\\n\", (unsigned long long)sn_g10_wrap_negotiate_n4({lmaj}u, {lmin}u, {pmin_maj}u, {pmin_min}u, {pmax_maj}u, {pmax_min}u));\n"
        ));
        drv_js.push_str(&format!(
            "out.push(BigInt.asUintN(64, e.g10_wrap_negotiate({lmaj}, {lmin}, {pmin_maj}, {pmin_min}, {pmax_maj}, {pmax_min}, {skew})).toString());\n\
             out.push(BigInt.asUintN(64, e.g10_wrap_negotiate_n1({lmaj}, {lmin}, {pmin_maj}, {pmin_min}, {pmax_maj}, {pmax_min})).toString());\n\
             out.push(BigInt.asUintN(64, e.g10_wrap_negotiate_n4({lmaj}, {lmin}, {pmin_maj}, {pmin_min}, {pmax_maj}, {pmax_min})).toString());\n"
        ));
    }
    let frame_cases: &[(u64, u64, u32, u16, u8, u8, bool)] = &[
        (1, 1, 128, 0, 1, 1, false),             // ProtoOk
        (1, 1, 128, 0, 2, 1, false),             // ErrUnsupportedHeaderVersion
        (1, 1, 128, 0, 1, 0, false),             // ErrInvalidPlane
        (1, 1, 128, 0x0010, 1, 1, false),        // ErrReservedFlagsSet
        (1, 1, 128, 0x0080, 1, 2, true),         // ErrReservedFlagsSet (worker_large + hs)
        (1, 1, 128, 0x0080, 1, 1, false),        // ErrPlaneMismatch
        (1, 1, 4097, 0, 1, 1, true),             // ErrFrameTooLarge (hs)
        (1, 1, 16_777_217, 0x0080, 1, 2, false), // ErrFrameTooLarge (data)
        (1, 1, 65_537, 0, 1, 1, false),          // ErrInlineCapExceeded
        (1, 1, 65_537, 0x0008, 1, 1, false),     // ProtoOk (shm_ref)
        (1, 1, 65_537, 0x0080, 1, 2, false),     // ProtoOk (worker_large)
        (2, 1, 128, 0, 1, 1, false),             // ErrSequenceViolation
        (0, 0, 4096, 0, 1, 3, true),             // ProtoOk (hs exact cap)
    ];
    for &(seq, exp, plen, flags, hver, plane, hs) in frame_cases {
        let hsu = u8::from(hs);
        drv_c.push_str(&format!(
            "    printf(\"%llu\\n\", (unsigned long long)sn_g10_wrap_validate_frame({seq}ull, {exp}ull, {plen}u, {flags}u, {hver}u, {plane}u, {hsu}u));\n"
        ));
        drv_js.push_str(&format!(
            "out.push(BigInt.asUintN(64, e.g10_wrap_validate_frame({seq}n, {exp}n, {plen}, {flags}, {hver}, {plane}, {hsu})).toString());\n"
        ));
    }
    let tofu_cases: &[(u16, u16, u64)] = &[
        (1, 0, 0),
        (2, 1, 131_072),
        (1, 1, 0),
        (1, 2, 0),
        (1, 2, 131_072),
        (2, 2, 131_072),
        (1, 3, 262_144 + 131_072),
        (1, 2, u64::MAX),
    ];
    for &(pinned, offered, caps) in tofu_cases {
        drv_c.push_str(&format!(
            "    printf(\"%llu\\n\", (unsigned long long)sn_g10_wrap_tofu_verify({pinned}u, {offered}u, {caps}ull));\n"
        ));
        drv_js.push_str(&format!(
            "out.push(BigInt.asUintN(64, e.g10_wrap_tofu_verify({pinned}, {offered}, {caps}n)).toString());\n"
        ));
    }
    for pinned in [0u16, 1, 2, 5] {
        for confirmed in [false, true] {
            let cu = u8::from(confirmed);
            drv_c.push_str(&format!(
                "    printf(\"%llu\\n\", (unsigned long long)sn_g10_wrap_tofu_reset({pinned}u, {cu}u));\n"
            ));
            drv_js.push_str(&format!(
                "out.push(BigInt.asUintN(64, e.g10_wrap_tofu_reset({pinned}, {cu})).toString());\n"
            ));
        }
    }
    for &(s, e, rev) in &[
        (0u64, 0u64, 0u64),
        (0, 10, 1),
        (10, 5, 2),
        (u64::MAX, u64::MAX, 3),
        (u64::MAX, 0, 4),
    ] {
        drv_c.push_str(&format!(
            "    printf(\"%llu\\n\", (unsigned long long)sn_g10_wrap_span({s}ull, {e}ull, {rev}ull));\n"
        ));
        drv_js.push_str(&format!(
            "out.push(BigInt.asUintN(64, e.g10_wrap_span({s}n, {e}n, {rev}n)).toString());\n"
        ));
    }
    drv_c.push_str("    return 0;\n}\n");
    drv_js.push_str("process.stdout.write(out.join('\\n') + '\\n');\n");

    let drv_c_path = out_dir.join("drv_proto_g10.c");
    fs::write(&drv_c_path, drv_c).map_err(|e| e.to_string())?;
    let c_res = compile_and_run_c11_ubsan(
        &out_dir,
        &abi_dir,
        &[&out_dir.join("proto_g10.c"), &drv_c_path],
        "proto_g10",
    )?;
    assert!(
        c_res.status.success(),
        "C11 proto_g10 failed: {}",
        String::from_utf8_lossy(&c_res.stderr)
    );
    if has_node() {
        let drv_js_path = out_dir.join("drv_proto_g10.js");
        fs::write(&drv_js_path, drv_js).map_err(|e| e.to_string())?;
        let w_res = Command::new("node")
            .arg(&drv_js_path)
            .output()
            .map_err(|e| e.to_string())?;
        assert!(
            w_res.status.success(),
            "WASM proto_g10 failed: {}",
            String::from_utf8_lossy(&w_res.stderr)
        );
        assert_eq!(
            String::from_utf8_lossy(&w_res.stdout).replace("\r\n", "\n"),
            String::from_utf8_lossy(&c_res.stdout).replace("\r\n", "\n"),
            "wave1/proto C11 vs WASM mismatch"
        );
    }
    Ok(())
}

#[test]
fn g10_wave3_runtime_c11_vs_wasm_parity() -> Result<(), String> {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let rt_path = manifest_dir.join("../../wave3/runtime/runtime.sn");
    let tracked_h_path = manifest_dir.join("../../wave3/runtime/abi/runtime.h");
    let rt_src = fs::read_to_string(&rt_path).map_err(|e| format!("read runtime.sn: {e}"))?;
    let base_ir = check_source("runtime.sn", &rt_src).map_err(|e| format!("{e:?}"))?;
    assert_eq!(base_ir.no_trap_fns, base_ir.functions.len());
    let base_c = c11::emit_c11(&base_ir, "runtime").map_err(|e| format!("{e:?}"))?;
    let tracked_h =
        fs::read_to_string(&tracked_h_path).map_err(|e| format!("read runtime.h: {e}"))?;
    assert_eq!(
        base_c.header_source, tracked_h,
        "wave3/runtime/abi/runtime.h drifted"
    );

    let wrapped_src = format!(
        "{rt_src}\n\
pub fn g10_wrap_lease_matches(state: U32, slot_gen: U32, lease_gen: U32) -> U64 ! {{}} {{\n\
    let s = LeaseSlotPod {{ state: state, generation: slot_gen, cancel_deadline_ns: 0, fd_id: 7, reserved: 0 }}\n\
    let l = BufLeasePod {{ index: 0, generation: lease_gen }}\n\
    if rt_lease_matches(s, l) {{ 1 }} else {{ 0 }}\n\
}}\n\
pub fn g10_wrap_slab_cycle(cap: U32, dcap: U32) -> U64 ! {{}} {{\n\
    let s0 = rt_slab_init(cap, dcap)\n\
    let can0: U64 = if rt_slab_can_acquire(s0) {{ 1 }} else {{ 0 }}\n\
    let s1 = rt_slab_acquire(s0)\n\
    let s2 = rt_slab_acquire(s1)\n\
    let s3 = rt_slab_begin_drain(s2)\n\
    let s4 = rt_slab_finish_drain(s3)\n\
    let s5 = rt_slab_begin_drain(s4)\n\
    let s6 = rt_slab_record_escalation(s5)\n\
    let a: U64 = s6.active_count\n\
    let d: U64 = s6.draining_count\n\
    let g: U64 = s6.next_generation\n\
    let ex: U64 = s6.slab_exhausted_count\n\
    let esc: U64 = s6.stuck_fd_escalations\n\
    (can0 << 40) | (a << 32) | (d << 24) | (g << 16) | (ex << 8) | esc\n\
}}\n\
pub fn g10_wrap_cancel_step(state: U32, slot_gen: U32, lease_gen: U32, deadline: U64, now_ns: U64, fd_id: U32) -> U64 ! {{Io}} {{\n\
    let s = LeaseSlotPod {{ state: state, generation: slot_gen, cancel_deadline_ns: deadline, fd_id: fd_id, reserved: 0 }}\n\
    let l = BufLeasePod {{ index: 0, generation: lease_gen }}\n\
    let rc: U64 = rt_slot_cancel_step(s, l, now_ns)\n\
    rc\n\
}}\n\
pub fn g10_wrap_pool_can_submit(na: U32, nc: U32, fa: U32, fc: U32, da: U32, dc: U32, kind: U32) -> U64 ! {{}} {{\n\
    let p = PoolPartitionPod {{ net_active: na, net_cap: nc, fs_active: fa, fs_cap: fc, db_active: da, db_cap: dc }}\n\
    if rt_pool_can_submit(p, kind) {{ 1 }} else {{ 0 }}\n\
}}\n\
pub fn g10_wrap_pty_state(has_hook: Bool, hook_state: U32, hook_last: U64, osc_state: U32, now_ns: U64) -> U64 ! {{}} {{\n\
    let st = DualChannelPod {{ has_hook: has_hook, pad0: 0, pad1: 0, hook_state: hook_state, hook_last_ns: hook_last, osc_state: osc_state, pad2: 0 }}\n\
    let rc: U64 = rt_pty_effective_state(st, now_ns)\n\
    rc\n\
}}\n\
pub fn g10_wrap_composer(prompt_empty: Bool, copy_mode: Bool, last_key: U64, now_ns: U64) -> U64 ! {{}} {{\n\
    let g = ComposerGuardPod {{ last_human_keystroke_ns: last_key, prompt_empty: prompt_empty, copy_mode_active: copy_mode, pad0: 0, pad1: 0 }}\n\
    if rt_pty_composer_can_inject(g, now_ns) {{ 1 }} else {{ 0 }}\n\
}}\n"
    );
    let ir = check_source("runtime_g10.sn", &wrapped_src).map_err(|e| format!("{e:?}"))?;
    let c_art = c11::emit_c11(&ir, "runtime_g10").map_err(|e| format!("{e:?}"))?;
    let w_art = wasm::emit_wasm(&ir, "runtime_g10").map_err(|e| format!("{e:?}"))?;
    validate_wasm_framing(&w_art.wasm_bytes)?;

    let tmp = TempDir::new("wave3-runtime")?;
    let out_dir = tmp.path.join("out");
    let abi_dir = tmp.path.join("abi");
    c11::write_artifacts(&c_art, &out_dir, &abi_dir, "runtime_g10")?;
    wasm::write_wasm_artifacts(&w_art, &out_dir, "runtime_g10")?;

    let mut drv_c = String::from(
        "#include <stdint.h>\n#include <stdio.h>\n#include \"runtime_g10.h\"\n\
         uint32_t leaf_cancel_io_cooperative(uint32_t fd_id, uint32_t gen) { return (fd_id ^ gen) & 1u; }\n\
         uint32_t leaf_escalate_close_fd(uint32_t fd_id) { return fd_id & 1u; }\n\
         uint32_t leaf_block_ffi_net_dns(uint32_t id) { return 0x1000u + id; }\n\
         uint32_t leaf_block_ffi_fs_sync(uint32_t id) { return 0x2000u + id; }\n\
         uint32_t leaf_block_ffi_db_step(uint32_t id) { return 0x3000u + id; }\n\
         int main(void) {\n",
    );
    let mut drv_js = format!(
        "const fs = require('fs');\n\
         const bytes = fs.readFileSync('{}');\n\
         if (!WebAssembly.validate(bytes)) throw new Error('invalid runtime_g10.wasm');\n\
         const imports = {{\n\
           'wasi:io/streams@0.3.0': {{\n\
             leaf_cancel_io_cooperative: (fd, gen) => (fd ^ gen) & 1,\n\
             leaf_escalate_close_fd: (fd) => fd & 1,\n\
           }},\n\
           'srx:block-ffi/host@0.3.0': {{\n\
             leaf_block_ffi_net_dns: (id) => (0x1000 + id) >>> 0,\n\
             leaf_block_ffi_fs_sync: (id) => (0x2000 + id) >>> 0,\n\
             leaf_block_ffi_db_step: (id) => (0x3000 + id) >>> 0,\n\
           }},\n\
         }};\n\
         const e = new WebAssembly.Instance(new WebAssembly.Module(bytes), imports).exports;\n\
         const out = [];\n",
        js_path(&out_dir.join("runtime_g10.wasm"))
    );

    for (state, sg, lg) in [(0u32, 1u32, 1u32), (1, 1, 1), (1, 1, 2), (2, 3, 3)] {
        drv_c.push_str(&format!(
            "    printf(\"%llu\\n\", (unsigned long long)sn_g10_wrap_lease_matches({state}u, {sg}u, {lg}u));\n"
        ));
        drv_js.push_str(&format!(
            "out.push(BigInt.asUintN(64, e.g10_wrap_lease_matches({state}, {sg}, {lg})).toString());\n"
        ));
    }
    for (cap, dcap) in [(0u32, 0u32), (1, 1), (4, 1), (8, 4)] {
        drv_c.push_str(&format!(
            "    printf(\"%llu\\n\", (unsigned long long)sn_g10_wrap_slab_cycle({cap}u, {dcap}u));\n"
        ));
        drv_js.push_str(&format!(
            "out.push(BigInt.asUintN(64, e.g10_wrap_slab_cycle({cap}, {dcap})).toString());\n"
        ));
    }
    for (state, sg, lg, dl, now, fd) in [
        (1u32, 5u32, 6u32, 100u64, 200u64, 3u32), // stale gen
        (1, 5, 5, 100, 200, 2),                   // inflight, cancel_rc=1 -> CancelOk
        (1, 5, 5, 100, 200, 3),                   // inflight, cancel_rc=0 -> CancelSlabExhausted
        (2, 5, 5, 100, 99, 3),                    // draining before deadline
        (2, 5, 5, 100, 100, 3),                   // draining at deadline, esc_rc=1
        (2, 5, 5, 100, 100, 4),                   // draining at deadline, esc_rc=0
    ] {
        drv_c.push_str(&format!(
            "    printf(\"%llu\\n\", (unsigned long long)sn_g10_wrap_cancel_step({state}u, {sg}u, {lg}u, {dl}ull, {now}ull, {fd}u));\n"
        ));
        drv_js.push_str(&format!(
            "out.push(BigInt.asUintN(64, e.g10_wrap_cancel_step({state}, {sg}, {lg}, {dl}n, {now}n, {fd})).toString());\n"
        ));
    }
    for kind in 0u32..=3 {
        drv_c.push_str(&format!(
            "    printf(\"%llu\\n\", (unsigned long long)sn_g10_wrap_pool_can_submit(1u, 2u, 2u, 2u, 0u, 1u, {kind}u));\n\
             printf(\"%llu\\n\", (unsigned long long)sn_rt_dispatch_block_ffi({kind}u, 42u));\n"
        ));
        drv_js.push_str(&format!(
            "out.push(BigInt.asUintN(64, e.g10_wrap_pool_can_submit(1, 2, 2, 2, 0, 1, {kind})).toString());\n\
             out.push(BigInt.asUintN(64, BigInt(e.rt_dispatch_block_ffi({kind}, 42))).toString());\n"
        ));
    }
    for (has_hook, hst, hlast, osc, now) in [
        (false, 1u32, 0u64, 2u32, 10u64),
        (true, 1, 100, 2, 100 + 119_999_999_999),
        (true, 1, 100, 2, 100 + 120_000_000_000),
        (true, 1, 500, 3, 400),
    ] {
        let hhu = u8::from(has_hook);
        drv_c.push_str(&format!(
            "    printf(\"%llu\\n\", (unsigned long long)sn_g10_wrap_pty_state({hhu}u, {hst}u, {hlast}ull, {osc}u, {now}ull));\n"
        ));
        drv_js.push_str(&format!(
            "out.push(BigInt.asUintN(64, e.g10_wrap_pty_state({hhu}, {hst}, {hlast}n, {osc}, {now}n)).toString());\n"
        ));
    }
    for (pe, cm, last, now) in [
        (true, false, 100u64, 100 + 1_500_000_000),
        (true, false, 100, 100 + 1_499_999_999),
        (false, false, 100, 100 + 2_000_000_000),
        (true, true, 100, 100 + 2_000_000_000),
        (true, false, 500, 400),
    ] {
        let peu = u8::from(pe);
        let cmu = u8::from(cm);
        drv_c.push_str(&format!(
            "    printf(\"%llu\\n\", (unsigned long long)sn_g10_wrap_composer({peu}u, {cmu}u, {last}ull, {now}ull));\n"
        ));
        drv_js.push_str(&format!(
            "out.push(BigInt.asUintN(64, e.g10_wrap_composer({peu}, {cmu}, {last}n, {now}n)).toString());\n"
        ));
    }
    drv_c.push_str(
        "    printf(\"%u\\n\", (unsigned)sn_rt_dormant_sqpoll_count());\n\
         printf(\"%u\\n\", (unsigned)sn_rt_dormant_idle_timer_count());\n\
         printf(\"%u\\n\", (unsigned)sn_rt_select_backend(0u));\n\
         printf(\"%u\\n\", (unsigned)sn_rt_select_backend(1u));\n\
         return 0;\n}\n",
    );
    drv_js.push_str(
        "out.push(BigInt(e.rt_dormant_sqpoll_count()).toString());\n\
         out.push(BigInt(e.rt_dormant_idle_timer_count()).toString());\n\
         out.push(BigInt(e.rt_select_backend(0)).toString());\n\
         out.push(BigInt(e.rt_select_backend(1)).toString());\n\
         process.stdout.write(out.join('\\n') + '\\n');\n",
    );

    let drv_c_path = out_dir.join("drv_runtime_g10.c");
    fs::write(&drv_c_path, drv_c).map_err(|e| e.to_string())?;
    let c_res = compile_and_run_c11_ubsan(
        &out_dir,
        &abi_dir,
        &[&out_dir.join("runtime_g10.c"), &drv_c_path],
        "runtime_g10",
    )?;
    assert!(
        c_res.status.success(),
        "C11 runtime_g10 failed: {}",
        String::from_utf8_lossy(&c_res.stderr)
    );
    if has_node() {
        let drv_js_path = out_dir.join("drv_runtime_g10.js");
        fs::write(&drv_js_path, drv_js).map_err(|e| e.to_string())?;
        let w_res = Command::new("node")
            .arg(&drv_js_path)
            .output()
            .map_err(|e| e.to_string())?;
        assert!(
            w_res.status.success(),
            "WASM runtime_g10 failed: {}",
            String::from_utf8_lossy(&w_res.stderr)
        );
        assert_eq!(
            String::from_utf8_lossy(&w_res.stdout).replace("\r\n", "\n"),
            String::from_utf8_lossy(&c_res.stdout).replace("\r\n", "\n"),
            "wave3/runtime C11 vs WASM mismatch"
        );
    }
    Ok(())
}

#[test]
fn g10_wasi_wit_effect_isolation_crypto_exclusion_and_cli() -> Result<(), String> {
    let src = "\
extern fn read_byte(fd: U32) -> U8 ! {Io}
extern fn mono_now() -> U64 ! {Timer}
extern fn rand_u64() -> U64 ! {Entropy}
@allow_secret
extern fn kem_op(h: Secret<Bytes>) -> U64 ! {PqcKem}
@allow_secret
extern fn sig_op(h: Secret<Bytes>) -> U64 ! {PqcSign}
pub fn run_mix(x: U32) -> U64 ! {Entropy, Io, Timer} {
    (read_byte(x) + mono_now()) ^ rand_u64()
}
";
    let ir = check_source("wasi_mix.sn", src).map_err(|e| format!("{e:?}"))?;
    let art = wasm::emit_wasm(&ir, "wasi_mix").map_err(|e| format!("{e:?}"))?;
    validate_wasm_framing(&art.wasm_bytes)?;
    for ns in [
        "wasi:io/streams@0.3.0",
        "wasi:clocks/monotonic-clock@0.3.0",
        "wasi:random/random@0.3.0",
        "srx:pqc-kem/ops@0.3.0",
        "srx:pqc-sign/ops@0.3.0",
    ] {
        assert!(
            art.wit_source.contains(ns),
            "missing WIT namespace {ns} in:\n{}",
            art.wit_source
        );
    }

    // Reject @crypto_leaf and forbidden crypto tokens.
    let leaf = "@crypto_leaf\npub fn secret_kernel(x: U64) -> U64 ! {} { x }\n";
    let leaf_ir = check_source("leaf.sn", leaf).map_err(|e| format!("{e:?}"))?;
    assert!(
        wasm::emit_wasm(&leaf_ir, "leaf")
            .err()
            .is_some_and(|e| e.iter().any(|d| d.code == "WASM_NO_CRYPTO"))
    );

    // CLI emit-wasm and pkg-emit-wasm round-trip.
    let tmp = TempDir::new("cli")?;
    let probe = tmp.path.join("probe.sn");
    let out_dir = tmp.path.join("out");
    fs::write(&probe, "pub fn add1(x: U64) -> U64 ! {} { x + 1 }\n").map_err(|e| e.to_string())?;
    let bin = env!("CARGO_BIN_EXE_srx-sn");
    let cli = Command::new(bin)
        .args(["emit-wasm", "--out-dir"])
        .arg(&out_dir)
        .arg(&probe)
        .output()
        .map_err(|e| e.to_string())?;
    assert!(
        cli.status.success(),
        "{}",
        String::from_utf8_lossy(&cli.stderr)
    );
    assert!(out_dir.join("probe.wasm").is_file());
    assert!(out_dir.join("probe.wit").is_file());
    assert!(out_dir.join("probe.wasm.map.yaml").is_file());

    let pkg_out = tmp.path.join("pkg_out");
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let repo_root = manifest_dir
        .parent()
        .and_then(|p| p.parent())
        .ok_or_else(|| "missing repo root".to_owned())?;
    let pkg_cli = Command::new(bin)
        .args(["pkg-emit-wasm", "--locked", "--out-dir"])
        .arg(&pkg_out)
        .arg(repo_root.join("stdlib/sn-base/sn.toml"))
        .output()
        .map_err(|e| e.to_string())?;
    assert!(
        pkg_cli.status.success(),
        "{}",
        String::from_utf8_lossy(&pkg_cli.stderr)
    );
    assert!(pkg_out.join("sn_base.wasm").is_file());
    assert!(pkg_out.join("sn_base.wit").is_file());
    Ok(())
}

const COMPOSITE_REPEAT_SRC: &str = "\
struct P { a: U64, b: U64 }
pub fn rep_small(x: U64) -> U64 ! {} {
    let xs: [P; 3] = [P { a: x, b: 7 }; 3]
    xs[0].a + xs[1].b + xs[2].a
}
pub fn rep_loop(x: U64, i: U64) -> U64 ! {} {
    let xs: [P; 40] = [P { a: x, b: 5 }; 40]
    xs[0].a + xs[39].b + xs[i].a
}
pub fn rep_wide(x: U64, i: U64, j: U64) -> U64 ! {} {
    let xs: [[U64; 9]; 20] = [[x; 9]; 20]
    xs[0][0] + xs[19][8] + xs[i][j]
}
";

#[test]
fn wasm_composite_array_repeat_code_size_is_independent_of_len() -> Result<(), String> {
    let src = "\
struct P { a: U64 }
pub fn f() -> U64 ! {} {
    let xs: [P; 1000000] = [P { a: 1 }; 1000000]
    0
}
";
    let ir = check_source("rep_big.sn", src).map_err(|e| format!("{e:?}"))?;
    let art = wasm::emit_wasm(&ir, "rep_big").map_err(|e| format!("{e:?}"))?;
    validate_wasm_framing(&art.wasm_bytes)?;
    assert!(
        art.wasm_bytes.len() < 4096,
        "composite array repeat unrolled: module is {} bytes",
        art.wasm_bytes.len()
    );
    Ok(())
}

#[test]
fn wasm_array_repeat_rejects_size_beyond_wasm32_limit() -> Result<(), String> {
    for (value, ty) in [("P { a: 1 }", "P"), ("0", "U64")] {
        let src = format!(
            "struct P {{ a: U64 }}\npub fn f() -> U64 ! {{}} {{\n    let xs: [{ty}; 100000000000] = [{value}; 100000000000]\n    0\n}}\n"
        );
        let ir = check_source("rep_huge.sn", &src).map_err(|e| format!("{e:?}"))?;
        let res = wasm::emit_wasm(&ir, "rep_huge");
        assert!(
            res.as_ref()
                .err()
                .is_some_and(|e| e.iter().any(|d| d.code == "WASM_ARRAY_TOO_LARGE")),
            "{ty}: expected WASM_ARRAY_TOO_LARGE, got ok={}",
            res.is_ok()
        );
    }
    Ok(())
}

#[test]
fn wasm_composite_array_repeat_executes_correctly() -> Result<(), String> {
    if !has_node() {
        return Ok(());
    }
    let tmp = TempDir::new("repeat")?;
    let ir = check_source("repeat.sn", COMPOSITE_REPEAT_SRC).map_err(|e| format!("{e:?}"))?;
    let art = wasm::emit_wasm(&ir, "repeat").map_err(|e| format!("{e:?}"))?;
    validate_wasm_framing(&art.wasm_bytes)?;
    let out_dir = tmp.path.join("out");
    wasm::write_wasm_artifacts(&art, &out_dir, "repeat")?;
    let js = format!(
        "const fs = require('fs');\n\
         const m = new WebAssembly.Module(fs.readFileSync('{}'));\n\
         const e = new WebAssembly.Instance(m).exports;\n\
         const checks = [\n\
           [e.rep_small(11n), 29n],\n\
           [e.rep_loop(3n, 17n), 11n],\n\
           [e.rep_loop(3n, 39n), 11n],\n\
           [e.rep_wide(4n, 7n, 3n), 12n],\n\
           [e.rep_wide(4n, 19n, 8n), 12n],\n\
         ];\n\
         for (const [got, want] of checks) {{\n\
           if (got !== want) {{ console.error(`got ${{got}} want ${{want}}`); process.exit(2); }}\n\
         }}\n",
        js_path(&out_dir.join("repeat.wasm"))
    );
    let res = Command::new("node")
        .args(["-e", &js])
        .output()
        .map_err(|e| e.to_string())?;
    assert!(
        res.status.success(),
        "composite repeat wasm run failed: code={:?} stderr={}",
        res.status.code(),
        String::from_utf8_lossy(&res.stderr)
    );
    Ok(())
}

#[test]
fn wasm_const_array_lit_uses_rodata_and_deduplicates() -> Result<(), String> {
    let mut vals = Vec::with_capacity(512);
    let mut expected_sum: u64 = 0;
    for i in 0..512u64 {
        let b = (i * 37 + 13) % 256;
        vals.push(b.to_string());
        expected_sum += b;
    }
    let lit = vals.join(", ");
    let src = format!(
        "pub fn sum_a() -> U64 ! {{}} {{\n\
             let xs: [U8; 512] = [{lit}]\n\
             let acc: U64 = 0\n\
             for i in 0..512 {{\n\
                 acc += xs[i]\n\
             }}\n\
             acc\n\
         }}\n\
         pub fn pick_b(i: U32) -> U8 ! {{}} {{\n\
             let ys: [U8; 512] = [{lit}]\n\
             ys[i]\n\
         }}\n"
    );
    let ir = check_source("rodata_dedup.sn", &src).map_err(|e| format!("{e:?}"))?;
    let art = wasm::emit_wasm(&ir, "rodata_dedup").map_err(|e| format!("{e:?}"))?;
    validate_wasm_framing(&art.wasm_bytes)?;
    assert!(
        art.wasm_bytes.len() < 2_048,
        "expected deduplicated rodata ArrayLit < 2048 B, got {} B",
        art.wasm_bytes.len()
    );
    if !has_node() {
        return Ok(());
    }
    let tmp = TempDir::new("rodata-dedup")?;
    let out_dir = tmp.path.join("out");
    wasm::write_wasm_artifacts(&art, &out_dir, "rodata_dedup")?;
    let js = format!(
        "const fs = require('fs');\n\
         const m = new WebAssembly.Module(fs.readFileSync('{}'));\n\
         const e = new WebAssembly.Instance(m).exports;\n\
         if (e.sum_a() !== {expected_sum}n) process.exit(2);\n\
         if (e.pick_b(0) !== 13) process.exit(3);\n\
         if (e.pick_b(255) !== {}) process.exit(4);\n\
         if (e.pick_b(511) !== {}) process.exit(5);\n",
        js_path(&out_dir.join("rodata_dedup.wasm")),
        (255u64 * 37 + 13) % 256,
        (511u64 * 37 + 13) % 256
    );
    let res = Command::new("node")
        .args(["-e", &js])
        .output()
        .map_err(|e| e.to_string())?;
    assert!(
        res.status.success(),
        "rodata dedup wasm run failed: code={:?} stderr={}",
        res.status.code(),
        String::from_utf8_lossy(&res.stderr)
    );
    Ok(())
}

#[test]
fn wasm_const_array_lit_typed_widths_and_local_shadow_parity() -> Result<(), String> {
    if !has_node() {
        return Ok(());
    }
    let src = "\
const K: U64 = 99
pub fn typed_u8_u16() -> U64 ! {} {
    let a: [U8; 16] = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 255]
    let b: [U16; 8] = [100, 200, 300, 400, 500, 600, 700, 65535]
    let s: U64 = a[0]
    s + a[15] + b[0] + b[7]
}
pub fn typed_u32_u64() -> U64 ! {} {
    let a: [U32; 4] = [1000, 2000, 3000, 4000]
    let b: [U64; 3] = [K, 10, 20]
    a[3] + b[0] + b[2]
}
pub fn typed_signed_bool() -> I64 ! {} {
    let s: [I32; 4] = [-7, 0, 5, 12]
    let t: [I64; 2] = [-10, ~0]
    let fl: [Bool; 16] = [true, false, true, false, false, false, false, false, false, false, false, false, false, false, false, true]
    let bonus: I64 = 0
    if fl[0] && !fl[1] && fl[15] {
        bonus = 1
    }
    s[0] + s[3] + t[0] + t[1] + bonus
}
pub fn shadow_const(x: U64) -> U64 ! {} {
    let K: U64 = x
    let xs: [U64; 4] = [K, 1, 2, 3]
    xs[0] + xs[3]
}
";
    let ir = check_source("rodata_widths.sn", src).map_err(|e| format!("{e:?}"))?;
    let art = wasm::emit_wasm(&ir, "rodata_widths").map_err(|e| format!("{e:?}"))?;
    validate_wasm_framing(&art.wasm_bytes)?;
    let tmp = TempDir::new("rodata-widths")?;
    let out_dir = tmp.path.join("out");
    wasm::write_wasm_artifacts(&art, &out_dir, "rodata_widths")?;
    let js = format!(
        "const fs = require('fs');\n\
         const m = new WebAssembly.Module(fs.readFileSync('{}'));\n\
         const e = new WebAssembly.Instance(m).exports;\n\
         if (e.typed_u8_u16() !== 65891n) process.exit(2);\n\
         if (e.typed_u32_u64() !== 4119n) process.exit(3);\n\
         if (e.typed_signed_bool() !== -5n) process.exit(4);\n\
         if (e.shadow_const(7n) !== 10n) process.exit(5);\n\
         if (e.shadow_const(42n) !== 45n) process.exit(6);\n",
        js_path(&out_dir.join("rodata_widths.wasm"))
    );
    let res = Command::new("node")
        .args(["-e", &js])
        .output()
        .map_err(|e| e.to_string())?;
    assert!(
        res.status.success(),
        "rodata widths wasm run failed: code={:?} stderr={}",
        res.status.code(),
        String::from_utf8_lossy(&res.stderr)
    );
    Ok(())
}

/// Runs one `node -e` script and returns its trimmed stdout, or `HANG` after 10 s.
fn run_node_bounded(js: &str) -> Result<String, String> {
    let mut child = Command::new("node")
        .args(["-e", js])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("failed spawning node: {e}"))?;
    let deadline = Instant::now() + Duration::from_secs(10);
    while child.try_wait().map_err(|e| e.to_string())?.is_none() {
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Ok("HANG".to_owned());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(format!(
            "node failed: {}",
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

/// Calls each `(fn, C11 args, JS args, expected, compare C11)` case in both
/// backends. Each result is compared as a 64-bit unsigned bit pattern. The
/// wasm result is always compared; the C11 result only when the last field is
/// true.
fn assert_c11_wasm_results(
    tag: &str,
    src: &str,
    cases: &[(&str, &str, &str, u64, bool)],
) -> Result<(), String> {
    let tmp = TempDir::new(tag)?;
    let ir = check_source(&format!("{tag}.sn"), src).map_err(|e| format!("{e:?}"))?;
    let c_art = c11::emit_c11(&ir, tag).map_err(|e| format!("{e:?}"))?;
    let w_art = wasm::emit_wasm(&ir, tag).map_err(|e| format!("{e:?}"))?;
    validate_wasm_framing(&w_art.wasm_bytes)?;
    let abi_dir = tmp.path.join("abi");
    let out_dir = tmp.path.join("out");
    c11::write_artifacts(&c_art, &out_dir, &abi_dir, tag)?;
    wasm::write_wasm_artifacts(&w_art, &out_dir, tag)?;

    let mut drv = format!("#include \"{tag}.h\"\n#include <stdio.h>\nint main(void) {{\n");
    for (f, c_args, _, _, _) in cases {
        drv.push_str(&format!(
            "    printf(\"%llu\\n\", (unsigned long long)sn_{f}({c_args}));\n"
        ));
    }
    drv.push_str("    return 0;\n}\n");
    let drv_path = out_dir.join(format!("drv_{tag}.c"));
    fs::write(&drv_path, drv).map_err(|e| e.to_string())?;
    let c_path = out_dir.join(format!("{tag}.c"));
    let c_out = compile_and_run_c11(&out_dir, &abi_dir, &[&c_path, &drv_path], tag)?;
    assert!(
        c_out.status.success(),
        "{tag}: C11 run failed: {}",
        String::from_utf8_lossy(&c_out.stderr)
    );
    let c_text = String::from_utf8_lossy(&c_out.stdout).into_owned();
    let c_lines: Vec<&str> = c_text.lines().collect();
    assert_eq!(c_lines.len(), cases.len(), "{tag}: C11 output lines");

    let wasm_path = js_path(&out_dir.join(format!("{tag}.wasm")));
    let mut failures = Vec::new();
    for ((f, c_args, js_args, want, check_c11), c_val) in cases.iter().zip(c_lines) {
        let js = format!(
            "const fs = require('fs');\n\
             const e = new WebAssembly.Instance(new WebAssembly.Module(fs.readFileSync('{wasm_path}'))).exports;\n\
             console.log(BigInt.asUintN(64, BigInt(e.{f}({js_args}))).toString());\n"
        );
        let w_val = run_node_bounded(&js)?;
        let want = want.to_string();
        if (*check_c11 && c_val != want) || w_val != want {
            failures.push(format!(
                "{f}({c_args}): want={want} c11={c_val} wasm={w_val}"
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "{tag}: G10 mismatch:\n{}",
        failures.join("\n")
    );
    Ok(())
}

#[test]
fn g10_for_range_with_signed_bounds_matches_c11() -> Result<(), String> {
    if !has_node() {
        return Ok(());
    }
    let src = "\
pub fn count(a: I64, b: I64) -> U64 ! {} {
    let c: U64 = 0
    for i in a..b {
        c += 1
    }
    c
}
pub fn sum_to(n: I32) -> I64 ! {} {
    let s: I64 = 0
    for i in 0..n {
        s += i
    }
    s
}
";
    // With MSVC /O2 the C11 build returns 1 for sum_to(-1). The emitted C is
    // well defined and gcc and clang return 0, so the C11 value of that case is
    // compared only with other compilers. The wasm value is compared everywhere.
    let c11_neg_bound = find_c11_cc().driver != srx_sn::cc_driver::CcDriver::MsvcCl;
    assert_c11_wasm_results(
        "for_signed",
        src,
        &[
            ("count", "0ll, 3ll", "0n, 3n", 3, true),
            ("count", "-3ll, 2ll", "-3n, 2n", 5, true),
            ("count", "-2ll, -2ll", "-2n, -2n", 0, true),
            ("count", "5ll, 2ll", "5n, 2n", 0, true),
            ("sum_to", "4", "4", 6, true),
            ("sum_to", "-1", "-1", 0, c11_neg_bound),
        ],
    )
}

const U64_BOUNDARIES: &[u64] = &[
    0,
    1,
    2,
    127,
    128,
    255,
    32_767,
    32_768,
    65_535,
    0x7FFF_FFFF,
    0x8000_0000,
    0xFFFF_FFFF,
    0x8000_0000_0000_0000,
    0xFFFF_FFFF_FFFF_FFFF,
];

const I64_BOUNDARIES: &[i64] = &[
    -1_000_000,
    -32_767,
    -128,
    -127,
    -7,
    -1,
    0,
    1,
    2,
    127,
    128,
    255,
    32_767,
    32_768,
    65_535,
    0x7FFF_FFFF,
    0x8000_0000,
    0xFFFF_FFFF,
];

struct ExpandedCase {
    decl: String,
    c_call: String,
    js_call: String,
    is_signed_ret: bool,
}

fn pick_u64(rng: &mut u64) -> u64 {
    let r = xorshift64(rng);
    if (r & 1) == 0 {
        let idx = (xorshift64(rng) as usize) % U64_BOUNDARIES.len();
        U64_BOUNDARIES[idx]
    } else {
        xorshift64(rng)
    }
}

fn pick_i64(rng: &mut u64) -> i64 {
    let r = xorshift64(rng);
    if (r & 1) == 0 {
        let idx = (xorshift64(rng) as usize) % I64_BOUNDARIES.len();
        I64_BOUNDARIES[idx]
    } else {
        // Keep away from I64::MIN literal edge in C11 source generation.
        let v = xorshift64(rng) as i64;
        if v == i64::MIN { i64::MIN + 1 } else { v }
    }
}

fn expanded_module_preamble(m: usize) -> String {
    let mp = format!("m{m}");
    format!(
        "pub struct M{m}Inner {{\n    x: U32,\n    y: I16,\n}}\n\n\
         pub struct M{m}Boxed {{\n    inner: M{m}Inner,\n    arr: [U8; 4],\n}}\n\n\
         pub enum M{m}TagVal {{\n    M{m}Empty,\n    M{m}Small(U32),\n    M{m}Wide(U64),\n}}\n\n\
         fn opt_step_{mp}(v: U64, ok: Bool) -> Option<U64> ! {{}} {{\n\
             if ok {{\n        Some(wrap_add(v, 3))\n    }} else {{\n        None\n    }}\n}}\n\n\
         fn opt_chain_{mp}(v: U64, ok: Bool, c: U64) -> Option<U64> ! {{}} {{\n\
             let step = opt_step_{mp}(v, ok)?\n    Some(wrap_add(step, c))\n}}\n\n\
         fn res_step_{mp}(v: U64, code: U32) -> Result<U64, U32> ! {{}} {{\n\
             if (v & 1) == 0 {{\n        Ok(v ^ code)\n    }} else {{\n        Err(code)\n    }}\n}}\n\n\
         fn res_chain_{mp}(v: U64, code: U32, c: U64) -> Result<U64, U32> ! {{}} {{\n\
             let step = res_step_{mp}(v, code)?\n    Ok(wrap_add(step, c))\n}}\n\n\
         fn mutate_box_{mp}(b: &mut M{m}Boxed, delta: U32, slot: U32) -> U32 ! {{}} {{\n\
             let i = slot & 3\n\
             b.inner.x = wrap_add(b.inner.x, delta)\n\
             b.inner.y = wrap_add(b.inner.y, 3)\n\
             b.arr[i] = wrap_add(b.arr[i], 5)\n\
             wrap_add(b.inner.x, b.arr[i])\n}}\n\n\
         fn mix3_{mp}(a: U32, b: I32, c: U16) -> U64 ! {{}} {{\n\
             let t: U64 = a\n\
             let u: U64 = c\n\
             wrap_add(t ^ u, if b < 0 {{ 17 }} else {{ 31 }})\n}}\n\n"
    )
}

fn generate_expanded_program(m: usize, idx: usize, rng: &mut u64) -> ExpandedCase {
    let mp = format!("m{m}");
    let kind = idx % 16;
    let a = (xorshift64(rng) % 1000) + 1;
    let b = (xorshift64(rng) % 1000) + 1;
    let c = (xorshift64(rng) % 60) + 1;
    let d8 = (xorshift64(rng) % 120) + 1;
    let fn_name = format!("ef_{idx}");

    match kind {
        0 => {
            let x = pick_u64(rng);
            let y = pick_u64(rng);
            let decl = format!(
                "pub fn {fn_name}(x: U64, y: U64) -> U64 ! {{}} {{\n\
                     let d = (y & 0xFFFF) | 1\n\
                     let s = x & 63\n\
                     wrap_add(wrap_add(wrap_add(x, y) ^ wrap_mul(x, {c}), (x / d) ^ (x % d)), (y << s) | (x >> (63 - s)))\n}}\n"
            );
            ExpandedCase {
                decl,
                c_call: format!("sn_{fn_name}({x}ull, {y}ull)"),
                js_call: format!("inst_{m}.exports.{fn_name}({x}n, {y}n)"),
                is_signed_ret: false,
            }
        }
        1 => {
            let x = pick_i64(rng);
            let y = pick_i64(rng);
            let decl = format!(
                "pub fn {fn_name}(x: I64, y: I64) -> I64 ! {{}} {{\n\
                     let d: I64 = if y == 0 || y == -1 {{ 7 }} else {{ y }}\n\
                     let q = x / d\n\
                     let r = x % d\n\
                     let k: I64 = if x < y {{ wrap_add(q, {c}) }} else {{ wrap_sub(r, {c}) }}\n\
                     k ^ wrap_sub(x, y)\n}}\n"
            );
            ExpandedCase {
                decl,
                c_call: format!("sn_{fn_name}(({x}ll), ({y}ll))"),
                js_call: format!("inst_{m}.exports.{fn_name}({x}n, {y}n)"),
                is_signed_ret: true,
            }
        }
        2 => {
            let x = (pick_u64(rng) & 0xFF) as u8;
            let y = (pick_u64(rng) & 0xFFFF) as u16;
            let decl = format!(
                "pub fn {fn_name}(a0: U8, b0: U16) -> U64 ! {{}} {{\n\
                     let a: U8 = a0\n\
                     let b: U16 = b0\n\
                     let s8 = a0 & 7\n\
                     let s16 = b0 & 15\n\
                     let d8: U8 = as_u8_wrap((b0 & 127) | 1)\n\
                     a = wrap_add(a, as_u8_wrap(b0 & 63))\n\
                     a <<= s8\n\
                     a %= d8\n\
                     b = wrap_add(b, a)\n\
                     b >>= s16\n\
                     b ^= a0\n\
                     let ua: U64 = a\n\
                     let ub: U64 = b\n\
                     ua + ub\n}}\n"
            );
            ExpandedCase {
                decl,
                c_call: format!("sn_{fn_name}({x}u, {y}u)"),
                js_call: format!("inst_{m}.exports.{fn_name}({x}, {y})"),
                is_signed_ret: false,
            }
        }
        3 => {
            let x = (pick_i64(rng) & 0xFF) as u8 as i8;
            let y = (pick_i64(rng) & 0xFFFF) as u16 as i16;
            let decl = format!(
                "pub fn {fn_name}(a0: I8, b0: I16) -> I64 ! {{}} {{\n\
                     let a: I8 = a0\n\
                     let b: I16 = b0\n\
                     let d: I8 = as_i8_wrap((b0 & 31) | 1)\n\
                     let s = a0 & 7\n\
                     a = wrap_add(a, 19)\n\
                     a /= d\n\
                     a %= d\n\
                     a <<= s\n\
                     b = wrap_add(b, a)\n\
                     b = wrap_sub(b, a0 & 63)\n\
                     let sa: I64 = a\n\
                     let sb: I64 = b\n\
                     sa + sb\n}}\n"
            );
            ExpandedCase {
                decl,
                c_call: format!("sn_{fn_name}((int8_t)({x}), (int16_t)({y}))"),
                js_call: format!("inst_{m}.exports.{fn_name}({x}, {y})"),
                is_signed_ret: true,
            }
        }
        4 => {
            let x = (pick_u64(rng) & 0xFFFF_FFFF) as u32;
            let y = (pick_i64(rng) & 0xFFFF_FFFF) as u32 as i32;
            let decl = format!(
                "pub fn {fn_name}(a0: U32, b0: I32) -> U64 ! {{}} {{\n\
                     let u: U32 = a0\n\
                     let s: I32 = b0\n\
                     let d: I32 = if s == 0 || s == -1 {{ 5 }} else {{ s }}\n\
                     let u2: U32 = wrap_add(u, {c}) ^ (u << (u & 31))\n\
                     let s2: I32 = wrap_add(s / d, s % d)\n\
                     let adj: U64 = if s2 < 0 {{ 11 }} else {{ 23 }}\n\
                     let eu2: U64 = u2\n\
                     let tail: U64 = if s < 0 {{ u >> (u & 15) }} else {{ wrap_add(u, 7) }}\n\
                     (eu2 ^ adj) + tail\n}}\n"
            );
            ExpandedCase {
                decl,
                c_call: format!("sn_{fn_name}({x}u, (int32_t)({y}ll))"),
                js_call: format!("inst_{m}.exports.{fn_name}({x}, {y})"),
                is_signed_ret: false,
            }
        }
        5 => {
            let x = pick_i64(rng);
            let y = pick_i64(rng);
            let lo = ((xorshift64(rng) % 24) as i64) - 16;
            let len = (xorshift64(rng) % 8) as i64;
            let hi = lo + len;
            let decl = format!(
                "pub fn {fn_name}(x: I64, y: I64) -> I64 ! {{}} {{\n\
                     let acc: I64 = y\n\
                     for i in {lo}..{hi} {{\n\
                         acc = wrap_add(acc, wrap_add(x ^ i, i))\n\
                     }}\n\
                     acc\n}}\n"
            );
            ExpandedCase {
                decl,
                c_call: format!("sn_{fn_name}(({x}ll), ({y}ll))"),
                js_call: format!("inst_{m}.exports.{fn_name}({x}n, {y}n)"),
                is_signed_ret: true,
            }
        }
        6 => {
            let x = pick_u64(rng);
            let y = pick_u64(rng);
            let limit = (xorshift64(rng) % 12) + 1;
            let decl = format!(
                "pub fn {fn_name}(x: U64, y: U64) -> U64 ! {{}} {{\n\
                     let acc: U64 = x\n\
                     let i: U64 = 0\n\
                     loop {{\n\
                         i += 1\n\
                         if i > {limit} {{\n\
                             break\n\
                         }}\n\
                         if (i & 1) == 0 {{\n\
                             continue\n\
                         }}\n\
                         acc = wrap_add(acc, wrap_add(y ^ i, {c}))\n\
                     }}\n\
                     acc\n}}\n"
            );
            ExpandedCase {
                decl,
                c_call: format!("sn_{fn_name}({x}ull, {y}ull)"),
                js_call: format!("inst_{m}.exports.{fn_name}({x}n, {y}n)"),
                is_signed_ret: false,
            }
        }
        7 => {
            let x = pick_u64(rng);
            let y = pick_u64(rng);
            let decl = format!(
                "pub fn {fn_name}(x: U64, y: U64) -> U64 ! {{}} {{\n\
                     let r = opt_chain_{mp}(x, (y & 1) == 0, {c})\n\
                     match r {{\n\
                         Some(v) => v ^ y,\n\
                         None => wrap_add(y, {a}),\n\
                     }}\n}}\n"
            );
            ExpandedCase {
                decl,
                c_call: format!("sn_{fn_name}({x}ull, {y}ull)"),
                js_call: format!("inst_{m}.exports.{fn_name}({x}n, {y}n)"),
                is_signed_ret: false,
            }
        }
        8 => {
            let x = pick_u64(rng);
            let y = pick_u64(rng);
            let decl = format!(
                "pub fn {fn_name}(x: U64, y: U64) -> U64 ! {{}} {{\n\
                     let r = res_chain_{mp}(x, y & 0xFFFF, {c})\n\
                     match r {{\n\
                         Ok(v) => wrap_add(v, {a}),\n\
                         Err(e) => e ^ {b},\n\
                     }}\n}}\n"
            );
            ExpandedCase {
                decl,
                c_call: format!("sn_{fn_name}({x}ull, {y}ull)"),
                js_call: format!("inst_{m}.exports.{fn_name}({x}n, {y}n)"),
                is_signed_ret: false,
            }
        }
        9 => {
            let x = pick_u64(rng);
            let y = pick_u64(rng);
            let decl = format!(
                "pub fn {fn_name}(x: U64, y: U64) -> U64 ! {{}} {{\n\
                     let tag: M{m}TagVal = if (x % 3) == 0 {{\n\
                         M{m}Empty\n\
                     }} else if (x % 3) == 1 {{\n\
                         M{m}Small((y & 0xFFFF) + {c})\n\
                     }} else {{\n\
                         M{m}Wide(x ^ y)\n\
                     }}\n\
                     match tag {{\n\
                         M{m}Empty => wrap_add(y, {a}),\n\
                         M{m}Small(s) => s + {b},\n\
                         M{m}Wide(w) => (w >> (x & 7)) ^ {c},\n\
                     }}\n}}\n"
            );
            ExpandedCase {
                decl,
                c_call: format!("sn_{fn_name}({x}ull, {y}ull)"),
                js_call: format!("inst_{m}.exports.{fn_name}({x}n, {y}n)"),
                is_signed_ret: false,
            }
        }
        10 => {
            let x = pick_u64(rng);
            let y = pick_u64(rng);
            let decl = format!(
                "pub fn {fn_name}(x: U64, y: U64) -> U64 ! {{}} {{\n\
                     let box_val = M{m}Boxed {{\n\
                         inner: M{m}Inner {{ x: x & 0xFFFF, y: as_i16_wrap(wrap_sub(y & 127, 64)) }},\n\
                         arr: [x & 255, y & 255, {c}, {d8}],\n\
                     }}\n\
                     let r = mutate_box_{mp}(&mut box_val, {c}, y & 3)\n\
                     let t: U64 = box_val.inner.x\n\
                     let u: U64 = box_val.arr[y & 3]\n\
                     r + t + u\n}}\n"
            );
            ExpandedCase {
                decl,
                c_call: format!("sn_{fn_name}({x}ull, {y}ull)"),
                js_call: format!("inst_{m}.exports.{fn_name}({x}n, {y}n)"),
                is_signed_ret: false,
            }
        }
        11 => {
            let x = pick_u64(rng);
            let y = pick_u64(rng);
            let decl = format!(
                "pub fn {fn_name}(x: U64, y: U64) -> U64 ! {{}} {{\n\
                     let a8: [U8; 4] = [x & 255, y & 255, {d8}, 7]\n\
                     let a16: [I16; 4] = [as_i16_wrap(wrap_sub(x & 127, 64)), as_i16_wrap(wrap_sub(y & 127, 64)), 15, -9]\n\
                     let a32: [U32; 4] = [x & 0xFFFF, y & 0xFFFF, {c}, 99]\n\
                     let slot = wrap_add(x, y) & 3\n\
                     let next_slot = (slot + 1) & 3\n\
                     a8[slot] = wrap_add(a8[slot], 13)\n\
                     a8[next_slot] ^= (x & 63)\n\
                     a16[slot] = wrap_add(a16[slot], 21)\n\
                     a32[slot] = wrap_add(a32[slot], a8[slot])\n\
                     let s16: I64 = a16[slot]\n\
                     let pos16: U64 = if s16 < 0 {{ 19 }} else {{ 37 }}\n\
                     a32[slot] + a8[next_slot] + pos16\n}}\n"
            );
            ExpandedCase {
                decl,
                c_call: format!("sn_{fn_name}({x}ull, {y}ull)"),
                js_call: format!("inst_{m}.exports.{fn_name}({x}n, {y}n)"),
                is_signed_ret: false,
            }
        }
        12 => {
            let x = pick_u64(rng);
            let y = pick_u64(rng);
            let decl = format!(
                "pub fn {fn_name}(x: U64, y: U64) -> U64 ! {{}} {{\n\
                     let g1 = (y != 0) && ((x / y) > {c})\n\
                     let g2 = !(y == 0) && ((x % y) == 0)\n\
                     let g3 = (x == 0) || ((y / x) >= 1)\n\
                     wrap_add(wrap_add(if g1 {{ wrap_add(x, {a}) }} else {{ x ^ {b} }}, if g2 {{ {c} }} else {{ 0 }}), if g3 {{ 5 }} else {{ 11 }})\n}}\n"
            );
            ExpandedCase {
                decl,
                c_call: format!("sn_{fn_name}({x}ull, {y}ull)"),
                js_call: format!("inst_{m}.exports.{fn_name}({x}n, {y}n)"),
                is_signed_ret: false,
            }
        }
        13 => {
            let x = pick_i64(rng);
            let y = pick_i64(rng);
            let decl = format!(
                "pub fn {fn_name}(x: I64, y: I64) -> I64 ! {{}} {{\n\
                     let r: I64 = if x < 0 {{\n\
                         match y & 3 {{\n\
                             0 => x + {c},\n\
                             1 => (if y < 0 {{ -17 }} else {{ 17 }}) + x,\n\
                             _ => wrap_sub(x, {c}),\n\
                         }}\n\
                     }} else if x == 0 {{\n\
                         if y < 0 {{ -99 }} else {{ y & 0xFF }}\n\
                     }} else {{\n\
                         match x & 3 {{\n\
                             0 => wrap_add(if y < 0 {{ y }} else {{ x }}, 1),\n\
                             2 => x ^ y,\n\
                             _ => x - (y & 0x7F),\n\
                         }}\n\
                     }}\n\
                     wrap_add(r, if r < 0 {{ -3 }} else {{ 3 }})\n}}\n"
            );
            ExpandedCase {
                decl,
                c_call: format!("sn_{fn_name}(({x}ll), ({y}ll))"),
                js_call: format!("inst_{m}.exports.{fn_name}({x}n, {y}n)"),
                is_signed_ret: true,
            }
        }
        14 => {
            let x = pick_u64(rng);
            let y = if idx.is_multiple_of(5) {
                0
            } else {
                pick_u64(rng)
            };
            let thresh = a % 1000;
            let decl = format!(
                "@no_trap\npub fn {fn_name}(x: U64, y: U64) -> U64 ! {{}} requires y > 0 else {a} requires x > {thresh} else {b} {{\n\
                     wrap_add(wrap_add(x / y, x % y), x & 255)\n}}\n"
            );
            ExpandedCase {
                decl,
                c_call: format!("sn_{fn_name}({x}ull, {y}ull)"),
                js_call: format!("inst_{m}.exports.{fn_name}({x}n, {y}n)"),
                is_signed_ret: false,
            }
        }
        _ => {
            let x = pick_u64(rng);
            let y = pick_u64(rng);
            let decl = format!(
                "pub fn {fn_name}(x: U64, y: U64) -> U64 ! {{}} {{\n\
                     let h = Handle::new(as_u32_wrap(x), as_u32_wrap(y))\n\
                     let m = mix3_{mp}(x & 0xFFFF, as_i32_wrap(wrap_sub(y & 255, 128)), (x ^ y) & 0xFFFF)\n\
                     let n = (~x) ^ (y | {a})\n\
                     wrap_add(wrap_add(wrap_add(h.index(), h.generation()), m), if h.is_valid() {{ n & 0xFFFF }} else {{ {b} }})\n}}\n"
            );
            ExpandedCase {
                decl,
                c_call: format!("sn_{fn_name}({x}ull, {y}ull)"),
                js_call: format!("inst_{m}.exports.{fn_name}({x}n, {y}n)"),
                is_signed_ret: false,
            }
        }
    }
}

#[test]
fn g10_ten_thousand_expanded_multitype_c11_vs_wasm_differential_parity() -> Result<(), String> {
    if !has_node() {
        eprintln!("NOTICE: node absent; skipping V8 WASM expanded differential execution.");
        return Ok(());
    }
    let tmp = TempDir::new("10k-exp")?;
    let abi_dir = tmp.path.join("abi");
    let c_dir = tmp.path.join("c");
    let w_dir = tmp.path.join("w");
    fs::create_dir_all(&abi_dir).map_err(|e| e.to_string())?;
    fs::create_dir_all(&c_dir).map_err(|e| e.to_string())?;
    fs::create_dir_all(&w_dir).map_err(|e| e.to_string())?;

    const MODULES: usize = 20;
    const FNS_PER_MOD: usize = 500;
    let total_fns = MODULES * FNS_PER_MOD;
    assert_eq!(total_fns, 10_000);

    let mut rng = 0xE79A_2026_1000_u64;
    let mut c_sources: Vec<PathBuf> = Vec::with_capacity(MODULES * 2 + 1);
    let mut driver_c = String::from("#include <stdint.h>\n#include <stdio.h>\n");
    let mut driver_js = String::from("const fs = require('fs');\nconst out = [];\n");
    let mut fn_sources: Vec<String> = Vec::with_capacity(total_fns);

    for m in 0..MODULES {
        let mut src = expanded_module_preamble(m);
        let mut calls_c = String::new();
        let mut calls_js = String::new();
        for j in 0..FNS_PER_MOD {
            let idx = m * FNS_PER_MOD + j;
            let case = generate_expanded_program(m, idx, &mut rng);
            src.push_str(&case.decl);
            fn_sources.push(case.decl);
            if case.is_signed_ret {
                calls_c.push_str(&format!(
                    "    printf(\"%lld\\n\", (long long){});\n",
                    case.c_call
                ));
                calls_js.push_str(&format!(
                    "out.push(BigInt.asIntN(64, BigInt({})).toString());\n",
                    case.js_call
                ));
            } else {
                calls_c.push_str(&format!(
                    "    printf(\"%llu\\n\", (unsigned long long){});\n",
                    case.c_call
                ));
                calls_js.push_str(&format!(
                    "out.push(BigInt.asUintN(64, BigInt({})).toString());\n",
                    case.js_call
                ));
            }
        }

        let crate_name = format!("exp_m_{m}");
        let ir = check_source(&format!("{crate_name}.sn"), &src)
            .map_err(|e| format!("expanded module {m} check failed: {e:?}"))?;
        let c_art = c11::emit_c11(&ir, &crate_name)
            .map_err(|e| format!("expanded module {m} c11 emit failed: {e:?}"))?;
        c11::write_artifacts(&c_art, &c_dir, &abi_dir, &crate_name)?;
        c_sources.push(c_dir.join(format!("{crate_name}.c")));

        let w_art = wasm::emit_wasm(&ir, &crate_name)
            .map_err(|e| format!("expanded module {m} wasm emit failed: {e:?}"))?;
        validate_wasm_framing(&w_art.wasm_bytes)?;
        wasm::write_wasm_artifacts(&w_art, &w_dir, &crate_name)?;

        driver_js.push_str(&format!(
            "const b_{m} = fs.readFileSync('{}');\n\
             if (!WebAssembly.validate(b_{m})) {{ throw new Error('invalid wasm {crate_name}'); }}\n\
             const inst_{m} = new WebAssembly.Instance(new WebAssembly.Module(b_{m}));\n",
            js_path(&w_dir.join(format!("{crate_name}.wasm")))
        ));
        driver_js.push_str(&calls_js);
        // Each module header defines shared srx_slice/array typedefs, so isolate
        // `#include "{crate_name}.h"` in its own translation unit.
        let mod_drv_path = c_dir.join(format!("drv_{crate_name}.c"));
        let mod_drv_c = format!(
            "#include <stdint.h>\n#include <stdio.h>\n#include \"{crate_name}.h\"\n\
             void run_exp_m_{m}(void) {{\n{calls_c}}}\n"
        );
        fs::write(&mod_drv_path, mod_drv_c).map_err(|e| e.to_string())?;
        c_sources.push(mod_drv_path);
        driver_c.push_str(&format!("extern void run_exp_m_{m}(void);\n"));
    }

    driver_c.push_str("int main(void) {\n");
    for m in 0..MODULES {
        driver_c.push_str(&format!("    run_exp_m_{m}();\n"));
    }
    driver_c.push_str("    return 0;\n}\n");
    driver_js.push_str("process.stdout.write(out.join('\\n') + '\\n');\n");

    let drv_c_path = c_dir.join("driver.c");
    let drv_js_path = w_dir.join("driver.js");
    fs::write(&drv_c_path, driver_c).map_err(|e| e.to_string())?;
    fs::write(&drv_js_path, driver_js).map_err(|e| e.to_string())?;
    c_sources.push(drv_c_path);

    let src_refs: Vec<&Path> = c_sources.iter().map(PathBuf::as_path).collect();
    let c_out = compile_and_run_c11(&c_dir, &abi_dir, &src_refs, "g10_exp_c11")?;
    assert!(
        c_out.status.success(),
        "expanded C11 driver failed (code={:?}): {}",
        c_out.status.code(),
        String::from_utf8_lossy(&c_out.stderr)
    );

    let w_out = Command::new("node")
        .arg(&drv_js_path)
        .output()
        .map_err(|e| format!("failed spawning node: {e}"))?;
    assert!(
        w_out.status.success(),
        "expanded WASM driver failed (code={:?}): {}",
        w_out.status.code(),
        String::from_utf8_lossy(&w_out.stderr)
    );

    let c_lines: Vec<&str> = std::str::from_utf8(&c_out.stdout)
        .map_err(|e| e.to_string())?
        .lines()
        .collect();
    let w_lines: Vec<&str> = std::str::from_utf8(&w_out.stdout)
        .map_err(|e| e.to_string())?
        .lines()
        .collect();
    assert_eq!(c_lines.len(), total_fns);
    assert_eq!(w_lines.len(), total_fns);

    let mut mismatches = 0usize;
    for (i, (cv, wv)) in c_lines.iter().zip(w_lines.iter()).enumerate() {
        if cv != wv {
            if mismatches < 10 {
                eprintln!(
                    "MISMATCH ef_{i} (kind {}): c11={cv} wasm={wv}\n{}",
                    i % 16,
                    fn_sources[i]
                );
            }
            mismatches += 1;
        }
    }
    assert_eq!(
        mismatches, 0,
        "G10 expanded parity failed: {mismatches}/{total_fns} disagreements"
    );
    Ok(())
}

const QUALIFIED_VARIANT_SRC: &str = "\
enum Mode { Off, Low, High }
enum Shape { Empty, Circle(I64) }
enum E { A, B(I64) }
fn rank(m: Mode) -> U64 ! {} {
    match m { Off => 10, Low => 20, High => 30 }
}
pub fn high_rank(x: U64) -> U64 ! {} {
    rank(Mode::High)
}
pub fn is_high(x: U64) -> U64 ! {} {
    let m: Mode = Mode::High
    if m == High { 1 } else { 0 }
}
pub fn pattern_rank(x: U64) -> U64 ! {} {
    let m: Mode = Mode::Low
    match m { Mode::Off => 10, Mode::Low => 20, Mode::High => 30 }
}
pub fn radius(r: I64) -> I64 ! {} {
    let s = Shape::Circle(r)
    match s { Empty => -1, Circle(v) => v }
}
pub fn pick(x: I64) -> I64 ! {} {
    let e = if x > 0 { E::A } else { B(x) }
    match e { A => 7, B(v) => v }
}
";

/// `(function, argument, expected result)` for [`QUALIFIED_VARIANT_SRC`].
const QUALIFIED_VARIANT_CASES: [(&str, i64, i64); 6] = [
    ("high_rank", 0, 30),
    ("is_high", 0, 1),
    ("pattern_rank", 0, 20),
    ("radius", 5, 5),
    ("pick", 3, 7),
    ("pick", -4, -4),
];

#[test]
fn qualified_enum_variant_paths_lower_to_their_variant_in_file_mode() -> Result<(), String> {
    // Given: one file that uses `Enum::Variant` values, constructors, and patterns.
    let tmp = TempDir::new("qualified")?;
    let ir = check_source("qualified.sn", QUALIFIED_VARIANT_SRC).map_err(|e| format!("{e:?}"))?;

    // When: both backends emit the file and run each case.
    let c_art = c11::emit_c11(&ir, "qualified").map_err(|e| format!("{e:?}"))?;
    let (c_dir, abi_dir) = (tmp.path.join("c"), tmp.path.join("abi"));
    c11::write_artifacts(&c_art, &c_dir, &abi_dir, "qualified")?;
    let calls: String = QUALIFIED_VARIANT_CASES
        .iter()
        .map(|(f, arg, _)| {
            let ty = if *f == "radius" || *f == "pick" {
                "int64_t"
            } else {
                "uint64_t"
            };
            format!("    printf(\"%lld\\n\", (long long)sn_{f}(({ty})({arg}LL)));\n")
        })
        .collect();
    let driver = c_dir.join("driver.c");
    fs::write(
        &driver,
        format!("#include <stdio.h>\n#include \"qualified.h\"\nint main(void) {{\n{calls}    return 0;\n}}\n"),
    )
    .map_err(|e| e.to_string())?;
    let c_src = c_dir.join("qualified.c");
    let c_out = compile_and_run_c11(&c_dir, &abi_dir, &[&c_src, &driver], "qualified")?;

    // Then: every case returns the value of the named variant in C11.
    let want: Vec<String> = QUALIFIED_VARIANT_CASES
        .iter()
        .map(|(_, _, want)| want.to_string())
        .collect();
    let got: Vec<String> = String::from_utf8_lossy(&c_out.stdout)
        .lines()
        .map(str::to_owned)
        .collect();
    assert_eq!(got, want, "C11 results");

    // Then: wasm emits the file and gives the same results.
    let w_art = wasm::emit_wasm(&ir, "qualified").map_err(|e| format!("{e:?}"))?;
    validate_wasm_framing(&w_art.wasm_bytes)?;
    if !has_node() {
        eprintln!("NOTICE: node absent; skipping wasm execution.");
        return Ok(());
    }
    let w_dir = tmp.path.join("w");
    wasm::write_wasm_artifacts(&w_art, &w_dir, "qualified")?;
    let js_calls: String = QUALIFIED_VARIANT_CASES
        .iter()
        .map(|(f, arg, _)| format!("out.push(BigInt.asIntN(64, e.{f}({arg}n)).toString());\n"))
        .collect();
    let js = format!(
        "const fs = require('fs');\n\
         const e = new WebAssembly.Instance(new WebAssembly.Module(fs.readFileSync('{}'))).exports;\n\
         const out = [];\n{js_calls}\
         process.stdout.write(out.join('\\n') + '\\n');\n",
        js_path(&w_dir.join("qualified.wasm"))
    );
    let w_out = Command::new("node")
        .args(["-e", &js])
        .output()
        .map_err(|e| e.to_string())?;
    let w_got: Vec<String> = String::from_utf8_lossy(&w_out.stdout)
        .lines()
        .map(str::to_owned)
        .collect();
    assert_eq!(
        w_got,
        want,
        "wasm results: {}",
        String::from_utf8_lossy(&w_out.stderr)
    );
    Ok(())
}

#[test]
fn g10_continue_in_for_range_runs_the_increment() -> Result<(), String> {
    if !has_node() {
        return Ok(());
    }
    let src = "\
pub fn skip_two(n: U64) -> U64 ! {} {
    let c: U64 = 0
    for i in 0..n {
        if i == 2 {
            continue
        }
        c += 1
    }
    c
}
pub fn sum_odd(n: U64) -> U64 ! {} {
    let s: U64 = 0
    for i in 0..n {
        if (i & 1) == 0 {
            continue
        }
        s += i
    }
    s
}
pub fn first_from(n: U64, k: U64) -> U64 ! {} {
    let r: U64 = 0
    for i in 0..n {
        if i < k {
            continue
        }
        r = i
        break
    }
    r
}
";
    assert_c11_wasm_results(
        "for_continue",
        src,
        &[
            ("skip_two", "5ull", "5n", 4, true),
            ("skip_two", "2ull", "2n", 2, true),
            ("sum_odd", "6ull", "6n", 9, true),
            ("first_from", "10ull, 4ull", "10n, 4n", 4, true),
            ("first_from", "3ull, 4ull", "3n, 4n", 0, true),
        ],
    )
}

#[test]
fn g10_enums_that_share_variant_names_use_the_expected_enum() -> Result<(), String> {
    if !has_node() {
        return Ok(());
    }
    let src = "\
enum Color { Red, Green }
enum Light { Green, Red }
fn light_code(l: Light) -> U64 ! {} {
    match l { Green => 100, Red => 200 }
}
pub fn red_light(x: U64) -> U64 ! {} {
    let l: Light = Red
    light_code(l)
}
pub fn green_light(x: U64) -> U64 ! {} {
    light_code(Green)
}
pub fn red_tag(x: U64) -> Light ! {} {
    Red
}
pub fn color_red_tag(x: U64) -> Color ! {} {
    Red
}
pub fn is_red(x: U64) -> Bool ! {} {
    let l: Light = if x > 0 { Red } else { Green }
    l == Red
}
pub fn red_is(x: U64) -> Bool ! {} {
    let l: Light = if x > 0 { Red } else { Green }
    Red == l
}
";
    assert_c11_wasm_results(
        "enum_shared",
        src,
        &[
            ("red_light", "0ull", "0n", 200, true),
            ("green_light", "0ull", "0n", 100, true),
            ("red_tag", "0ull", "0n", 1, true),
            ("color_red_tag", "0ull", "0n", 0, true),
            ("is_red", "1ull", "1n", 1, true),
            ("is_red", "0ull", "0n", 0, true),
            ("red_is", "1ull", "1n", 1, true),
            ("red_is", "0ull", "0n", 0, true),
        ],
    )
}

#[test]
fn g10_struct_lit_zero_field_elision_preserves_values_and_shrinks_code() -> Result<(), String> {
    let src = "\
struct Inner {
    a: U64,
    b: [U32; 8],
    c: Bool,
}
struct Big {
    inner: Inner,
    z64: [U64; 32],
    z32: [U32; 32],
    zbool: [Bool; 32],
    zlit: [U64; 4],
    zscalar: U64,
    count: U32,
    tags: [U8; 8],
    flag: Bool,
    neg: I64,
}
fn make_big() -> Big ! {} {
    Big {
        inner: Inner { a: 0, b: [0; 8], c: false },
        z64: [0; 32],
        z32: [0; 32],
        zbool: [false; 32],
        zlit: [0, 0, 0, 0],
        zscalar: 0,
        count: 7,
        tags: [255; 8],
        flag: true,
        neg: -42,
    }
}
pub fn check_zeros(x: U64) -> U64 ! {} {
    let b = make_big()
    if b.inner.a == 0 && b.inner.b[7] == 0 && !b.inner.c && b.z64[0] == 0 && b.z64[31] == 0 && b.z32[0] == 0 && b.z32[31] == 0 && !b.zbool[0] && !b.zbool[31] && b.zlit[3] == 0 && b.zscalar == 0 {
        1
    } else {
        0
    }
}
pub fn check_nonzero(x: U64) -> U64 ! {} {
    let b = make_big()
    if b.count == 7 && b.tags[0] == 255 && b.tags[7] == 255 && b.flag && b.neg == -42 {
        1
    } else {
        0
    }
}
pub fn check_composite_arr_zero(x: U64) -> U64 ! {} {
    let xs: [Inner; 2] = [Inner { a: 0, b: [0; 8], c: false }, Inner { a: 9, b: [0; 8], c: true }]
    if xs[0].a == 0 && xs[0].b[7] == 0 && !xs[0].c && xs[1].a == 9 && xs[1].b[0] == 0 && xs[1].c {
        1
    } else {
        0
    }
}
";
    let ir = check_source("zero_elision.sn", src).map_err(|e| format!("{e:?}"))?;
    let w_art = wasm::emit_wasm(&ir, "zero_elision").map_err(|e| format!("{e:?}"))?;
    assert!(
        w_art.wasm_bytes.len() < 2048,
        "expected compact zero-elided wasm (< 2048 B), got {} B",
        w_art.wasm_bytes.len()
    );
    if !has_node() {
        return Ok(());
    }
    assert_c11_wasm_results(
        "zero_elision",
        src,
        &[
            ("check_zeros", "0ull", "0n", 1, true),
            ("check_nonzero", "0ull", "0n", 1, true),
            ("check_composite_arr_zero", "0ull", "0n", 1, true),
        ],
    )
}

#[test]
fn g10_checked_index_helpers_preserve_traps_and_shrink_code() -> Result<(), String> {
    let src = "\
struct Item {
    a: U64,
    b: U64,
    c: U64,
}
struct BoxArr {
    b1: [U8; 8],
    b2: [U16; 8],
    b4: [U32; 8],
    b8: [U64; 8],
    items: [Item; 4],
}
pub fn rw_u32_idx(i: U32) -> U64 ! {} {
    let box_a = BoxArr {
        b1: [0; 8],
        b2: [0; 8],
        b4: [0; 8],
        b8: [0; 8],
        items: [Item { a: 10, b: 20, c: 30 }; 4],
    }
    box_a.b1[i] = 3
    box_a.b2[i] = 500
    box_a.b4[i] = 70000
    box_a.b8[i] = 900000
    box_a.b8[i] += 7
    let k: U32 = i & 3
    box_a.items[k] = Item { a: 11, b: 22, c: 33 }
    let s: U64 = 0
    s += box_a.b1[i]
    s += box_a.b2[i]
    s += box_a.b4[i]
    s += box_a.b8[i]
    s += box_a.items[k].c
    let m: U32 = i & 7
    s += box_a.b4[m]
    s
}
pub fn rw_i64_idx(i: I64) -> U64 ! {} {
    let b1: [U8; 8] = [1, 2, 3, 4, 5, 6, 7, 8]
    let b2: [U16; 8] = [10, 20, 30, 40, 50, 60, 70, 80]
    let b4: [U32; 8] = [100, 200, 300, 400, 500, 600, 700, 800]
    let b8: [U64; 8] = [1000, 2000, 3000, 4000, 5000, 6000, 7000, 8000]
    let items: [Item; 4] = [
        Item { a: 1, b: 2, c: 3 },
        Item { a: 4, b: 5, c: 6 },
        Item { a: 7, b: 8, c: 9 },
        Item { a: 10, b: 11, c: 12 },
    ]
    let s: U64 = 0
    s += b1[i]
    s += b2[i]
    s += b4[i]
    s += b8[i]
    if i >= 0 && i < 4 {
        s += items[i].b
    }
    s
}
pub fn item_u32_idx(i: U32) -> U64 ! {} {
    let items: [Item; 4] = [
        Item { a: 1, b: 2, c: 3 },
        Item { a: 4, b: 5, c: 6 },
        Item { a: 7, b: 8, c: 9 },
        Item { a: 10, b: 11, c: 12 },
    ]
    items[i].a + items[i].c
}
pub fn item_i64_idx(i: I64) -> U64 ! {} {
    let items: [Item; 4] = [
        Item { a: 1, b: 2, c: 3 },
        Item { a: 4, b: 5, c: 6 },
        Item { a: 7, b: 8, c: 9 },
        Item { a: 10, b: 11, c: 12 },
    ]
    items[i].b
}
pub fn dense_idx_reads(i: U32) -> U64 ! {} {
    let xs: [U64; 16] = [1; 16]
    let s: U64 = 0
    s += xs[i]
    s += xs[i]
    s += xs[i]
    s += xs[i]
    s += xs[i]
    s += xs[i]
    s += xs[i]
    s += xs[i]
    s += xs[i]
    s += xs[i]
    s += xs[i]
    s += xs[i]
    s
}
";
    let ir = check_source("idx_helpers.sn", src).map_err(|e| format!("{e:?}"))?;
    let w_art = wasm::emit_wasm(&ir, "idx_helpers").map_err(|e| format!("{e:?}"))?;
    validate_wasm_framing(&w_art.wasm_bytes)?;
    assert!(
        w_art.wasm_bytes.len() < 3600,
        "expected compact shared-helper wasm (< 3600 B), got {} B",
        w_art.wasm_bytes.len()
    );
    if !has_node() {
        return Ok(());
    }
    assert_c11_wasm_results(
        "idx_helpers_ok",
        src,
        &[
            ("rw_u32_idx", "5u", "5", 1_040_543, true),
            ("rw_i64_idx", "2ll", "2n", 3341, true),
            ("item_u32_idx", "3u", "3", 22, true),
            ("item_i64_idx", "1ll", "1n", 5, true),
            ("dense_idx_reads", "7u", "7", 12, true),
        ],
    )?;

    let tmp = TempDir::new("idx_helpers_trap")?;
    let abi_dir = tmp.path.join("abi");
    let out_dir = tmp.path.join("out");
    let c_art = c11::emit_c11(&ir, "idx_helpers").map_err(|e| format!("{e:?}"))?;
    c11::write_artifacts(&c_art, &out_dir, &abi_dir, "idx_helpers")?;
    wasm::write_wasm_artifacts(&w_art, &out_dir, "idx_helpers")?;
    let wasm_path = out_dir.join("idx_helpers.wasm");
    let c_path = out_dir.join("idx_helpers.c");

    let trap_cases: &[(&str, &str, &str, &str)] = &[
        ("u32_eq_len", "rw_u32_idx", "8u", "8"),
        ("u32_gt_len", "rw_u32_idx", "99u", "99"),
        ("i64_eq_len", "rw_i64_idx", "8ll", "8n"),
        ("i64_neg", "rw_i64_idx", "-1ll", "-1n"),
        ("item_u32_oob", "item_u32_idx", "4u", "4"),
        ("item_i64_oob", "item_i64_idx", "4ll", "4n"),
        ("item_i64_neg", "item_i64_idx", "-1ll", "-1n"),
    ];
    for (label, f, c_args, js_args) in trap_cases {
        let drv_c = format!(
            "#include \"idx_helpers.h\"\nint main(void) {{ (void)sn_{f}({c_args}); return 0; }}\n"
        );
        let drv_path = out_dir.join(format!("drv_{label}.c"));
        fs::write(&drv_path, drv_c).map_err(|e| e.to_string())?;
        let c_res = compile_and_run_c11(&out_dir, &abi_dir, &[&c_path, &drv_path], label)?;
        assert!(!c_res.status.success(), "{label}: expected C11 trap");
        let js = format!(
            "const fs = require('fs');\n\
             const e = new WebAssembly.Instance(new WebAssembly.Module(fs.readFileSync('{}'))).exports;\n\
             let trapped = false;\n\
             try {{ e.{f}({js_args}); }} catch (err) {{ trapped = err instanceof WebAssembly.RuntimeError; }}\n\
             console.log(trapped ? 'TRAP' : 'NO_TRAP');\n",
            js_path(&wasm_path)
        );
        let w_out = run_node_bounded(&js)?;
        assert_eq!(w_out, "TRAP", "{label}: expected WASM trap");
    }
    Ok(())
}

#[test]
fn g10_mem_and_shift_helpers_preserve_semantics_and_traps() -> Result<(), String> {
    let src = "\
struct S20 {
    a: U32,
    b: U32,
    c: U32,
    d: U32,
    e: U32,
}
struct S28 {
    x: [U32; 7],
}
struct Big {
    x: [U64; 32],
}
pub fn mem_structs(seed: U64) -> U64 ! {} {
    let z = S20 { a: 0, b: 0, c: 0, d: 0, e: 0 }
    let s20 = S20 { a: 1, b: 2, c: 3, d: 4, e: 5 }
    let s20_copy = s20
    let s28 = S28 { x: [10; 7] }
    let s28_copy = s28
    let b = Big { x: [seed; 32] }
    let b_copy = b
    z.a + z.e + s20_copy.a + s20_copy.e + s28_copy.x[0] + s28_copy.x[6] + b_copy.x[0] + b_copy.x[31]
}
pub fn arr_fill_i32() -> I64 ! {} {
    let u: [U32; 64] = [255; 64]
    let s: [I32; 16] = [-7; 16]
    let r: I64 = 0
    r += u[0]
    r += u[63]
    r += s[0]
    r += s[15]
    r
}
pub fn const_shifts(x: U64) -> U64 ! {} {
    (x << 3) + (x >> 2)
}
pub fn signed_const_shifts(x: I64) -> I64 ! {} {
    (x >> 1) + (x >> 2)
}
pub fn dyn_shift_u32(x: U32, cnt: U32) -> U32 ! {} {
    x << cnt
}
pub fn dyn_shift_i64(x: I64, cnt: I64) -> I64 ! {} {
    x >> cnt
}
pub fn dyn_shift_i8(x: I8, cnt: U32) -> I8 ! {} {
    x >> cnt
}
pub fn compound_shift_u32(x: U32, cnt: U32) -> U32 ! {} {
    let v: U32 = x
    v <<= cnt
    v >>= 1
    v
}
";
    let ir = check_source("mem_shift_helpers.sn", src).map_err(|e| format!("{e:?}"))?;
    let w_art = wasm::emit_wasm(&ir, "mem_shift_helpers").map_err(|e| format!("{e:?}"))?;
    validate_wasm_framing(&w_art.wasm_bytes)?;
    if !has_node() {
        return Ok(());
    }
    assert_c11_wasm_results(
        "mem_shift_helpers_ok",
        src,
        &[
            ("mem_structs", "11ull", "11n", 48, true),
            ("arr_fill_i32", "", "", 496, true),
            ("const_shifts", "16ull", "16n", 132, true),
            ("signed_const_shifts", "-16ll", "-16n", -12i64 as u64, true),
            ("dyn_shift_u32", "3u, 4u", "3, 4", 48, true),
            (
                "dyn_shift_i64",
                "-16ll, 2ll",
                "-16n, 2n",
                -4i64 as u64,
                true,
            ),
            ("dyn_shift_i8", "-16, 2u", "-16, 2", -4i64 as u64, true),
            ("compound_shift_u32", "5u, 3u", "5, 3", 20, true),
        ],
    )?;

    let tmp = TempDir::new("mem_shift_helpers_trap")?;
    let abi_dir = tmp.path.join("abi");
    let out_dir = tmp.path.join("out");
    let c_art = c11::emit_c11(&ir, "mem_shift_helpers").map_err(|e| format!("{e:?}"))?;
    c11::write_artifacts(&c_art, &out_dir, &abi_dir, "mem_shift_helpers")?;
    wasm::write_wasm_artifacts(&w_art, &out_dir, "mem_shift_helpers")?;
    let wasm_path = out_dir.join("mem_shift_helpers.wasm");
    let c_path = out_dir.join("mem_shift_helpers.c");

    let trap_cases: &[(&str, &str, &str, &str)] = &[
        ("u32_shl_eq", "dyn_shift_u32", "1u, 32u", "1, 32"),
        ("u32_shl_gt", "dyn_shift_u32", "1u, 33u", "1, 33"),
        ("i64_shr_eq", "dyn_shift_i64", "-1ll, 64ll", "-1n, 64n"),
        ("i64_shr_neg", "dyn_shift_i64", "-1ll, -1ll", "-1n, -1n"),
        ("i8_shr_eq", "dyn_shift_i8", "-16, 8u", "-16, 8"),
        ("cmpd_shl_eq", "compound_shift_u32", "1u, 32u", "1, 32"),
    ];
    for (label, f, c_args, js_args) in trap_cases {
        let drv_c = format!(
            "#include \"mem_shift_helpers.h\"\nint main(void) {{ (void)sn_{f}({c_args}); return 0; }}\n"
        );
        let drv_path = out_dir.join(format!("drv_{label}.c"));
        fs::write(&drv_path, drv_c).map_err(|e| e.to_string())?;
        let c_res = compile_and_run_c11(&out_dir, &abi_dir, &[&c_path, &drv_path], label)?;
        assert!(!c_res.status.success(), "{label}: expected C11 trap");
        let js = format!(
            "const fs = require('fs');\n\
             const e = new WebAssembly.Instance(new WebAssembly.Module(fs.readFileSync('{}'))).exports;\n\
             let trapped = false;\n\
             try {{ e.{f}({js_args}); }} catch (err) {{ trapped = err instanceof WebAssembly.RuntimeError; }}\n\
             console.log(trapped ? 'TRAP' : 'NO_TRAP');\n",
            js_path(&wasm_path)
        );
        let w_out = run_node_bounded(&js)?;
        assert_eq!(w_out, "TRAP", "{label}: expected WASM trap");
    }
    Ok(())
}

#[test]
fn g10_specialized_index_and_arith_helpers_preserve_semantics_and_traps() -> Result<(), String> {
    let src = "\
struct Buf {
    u32a: [U32; 16],
    u32b: [U32; 16],
    u64a: [U64; 16],
    u8a: [U8; 16],
}
pub fn run_spec(i: U32, x: U32) -> U64 ! {} {
    let b = Buf { u32a: [1; 16], u32b: [2; 16], u64a: [3; 16], u8a: [4; 16] }
    b.u32a[i] = x + 1
    b.u32a[i] = x + 1
    b.u32a[i] = x + 1
    b.u32a[i] = x + 1
    b.u32a[i] = x + 1
    b.u32a[i] = x + 1
    b.u32a[i] = x + 1
    b.u32a[i] = x + 1
    let r: U64 = 0
    r += b.u32a[i]
    r += b.u32a[i]
    r += b.u32a[i]
    r += b.u32a[i]
    r += b.u32a[i]
    r += b.u32a[i]
    r += b.u32a[i]
    r += b.u32a[i]
    r += b.u32b[i]
    r += b.u32b[i]
    r += b.u32b[i]
    r += b.u32b[i]
    r += b.u64a[i]
    r += b.u64a[i]
    r += b.u64a[i]
    r += b.u64a[i]
    r += b.u64a[i]
    r += b.u64a[i]
    r += b.u64a[i]
    r += b.u64a[i]
    r += b.u8a[i]
    r += b.u8a[i]
    r += b.u8a[i]
    r += b.u8a[i]
    r += b.u8a[i]
    r += b.u8a[i]
    r += b.u8a[i]
    r += b.u8a[i]
    let d: U32 = x
    d = d - 1
    d = d - 1
    d = d - 1
    d = d - 1
    d = d - 1
    d = d - 1
    d = d - 1
    d = d - 1
    r + d
}
pub fn add_one_spec(x: U32) -> U32 ! {} {
    let v: U32 = x
    v = v + 1
    v
}
pub fn sub_one_spec(x: U32) -> U32 ! {} {
    let v: U32 = x
    v = v - 1
    v
}
pub fn read_u32_oob(i: U32) -> U32 ! {} {
    let b = Buf { u32a: [7; 16], u32b: [0; 16], u64a: [0; 16], u8a: [0; 16] }
    b.u32a[i]
}
pub fn read_u64_oob(i: U32) -> U64 ! {} {
    let b = Buf { u32a: [0; 16], u32b: [0; 16], u64a: [9; 16], u8a: [0; 16] }
    b.u64a[i]
}
pub fn read_u8_oob(i: U32) -> U8 ! {} {
    let b = Buf { u32a: [0; 16], u32b: [0; 16], u64a: [0; 16], u8a: [5; 16] }
    b.u8a[i]
}
";
    let ir = check_source("spec_helpers.sn", src).map_err(|e| format!("{e:?}"))?;
    let w_art = wasm::emit_wasm(&ir, "spec_helpers").map_err(|e| format!("{e:?}"))?;
    validate_wasm_framing(&w_art.wasm_bytes)?;
    if !has_node() {
        return Ok(());
    }
    // 6 user fns + base helpers + specialized wrappers (IdxAddr, IdxLoadOff x3, IntArithConst x2).
    let mut fn_count = 0u64;
    let mut p = 8usize;
    while p < w_art.wasm_bytes.len() {
        let id = w_art.wasm_bytes[p];
        p += 1;
        let mut sz = 0usize;
        let mut sh = 0u32;
        loop {
            let byte = w_art.wasm_bytes[p];
            p += 1;
            sz |= usize::from(byte & 0x7F) << sh;
            if byte & 0x80 == 0 {
                break;
            }
            sh += 7;
        }
        if id == 3 {
            let mut q = p;
            let mut sh2 = 0u32;
            loop {
                let byte = w_art.wasm_bytes[q];
                q += 1;
                fn_count |= u64::from(byte & 0x7F) << sh2;
                if byte & 0x80 == 0 {
                    break;
                }
                sh2 += 7;
            }
            break;
        }
        p += sz;
    }
    assert!(
        fn_count >= 14,
        "expected specialized helper functions in spec_helpers.wasm, got {fn_count}"
    );
    // 8*(10+1) + 4*2 + 8*3 + 8*4 + (10-8) = 88 + 8 + 24 + 32 + 2 = 154
    assert_c11_wasm_results(
        "spec_helpers_ok",
        src,
        &[
            ("run_spec", "3u, 10u", "3, 10", 154, true),
            ("add_one_spec", "41u", "41", 42, true),
            ("sub_one_spec", "42u", "42", 41, true),
            ("read_u32_oob", "0u", "0", 7, true),
            ("read_u64_oob", "15u", "15", 9, true),
            ("read_u8_oob", "1u", "1", 5, true),
        ],
    )?;

    let tmp = TempDir::new("spec_helpers_trap")?;
    let abi_dir = tmp.path.join("abi");
    let out_dir = tmp.path.join("out");
    let c_art = c11::emit_c11(&ir, "spec_helpers").map_err(|e| format!("{e:?}"))?;
    c11::write_artifacts(&c_art, &out_dir, &abi_dir, "spec_helpers")?;
    wasm::write_wasm_artifacts(&w_art, &out_dir, "spec_helpers")?;
    let wasm_path = out_dir.join("spec_helpers.wasm");
    let c_path = out_dir.join("spec_helpers.c");

    let trap_cases: &[(&str, &str, &str, &str)] = &[
        ("u32_oob", "read_u32_oob", "16u", "16"),
        ("u64_oob", "read_u64_oob", "16u", "16"),
        ("u8_oob", "read_u8_oob", "16u", "16"),
        ("add_ovf", "add_one_spec", "4294967295u", "-1"),
        ("sub_unf", "sub_one_spec", "0u", "0"),
        ("run_oob", "run_spec", "16u, 10u", "16, 10"),
        ("run_unf", "run_spec", "0u, 7u", "0, 7"),
    ];
    for (label, f, c_args, js_args) in trap_cases {
        let drv_c = format!(
            "#include \"spec_helpers.h\"\nint main(void) {{ (void)sn_{f}({c_args}); return 0; }}\n"
        );
        let drv_path = out_dir.join(format!("drv_{label}.c"));
        fs::write(&drv_path, drv_c).map_err(|e| e.to_string())?;
        let c_res = compile_and_run_c11(&out_dir, &abi_dir, &[&c_path, &drv_path], label)?;
        assert!(!c_res.status.success(), "{label}: expected C11 trap");
        let js = format!(
            "const fs = require('fs');\n\
             const e = new WebAssembly.Instance(new WebAssembly.Module(fs.readFileSync('{}'))).exports;\n\
             let trapped = false;\n\
             try {{ e.{f}({js_args}); }} catch (err) {{ trapped = err instanceof WebAssembly.RuntimeError; }}\n\
             console.log(trapped ? 'TRAP' : 'NO_TRAP');\n",
            js_path(&wasm_path)
        );
        let w_out = run_node_bounded(&js)?;
        assert_eq!(w_out, "TRAP", "{label}: expected WASM trap");
    }
    Ok(())
}
