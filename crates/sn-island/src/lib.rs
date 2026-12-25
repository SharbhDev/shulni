#![forbid(unsafe_code)]
//! Pure-Rust event-driven WASM Shulni compiler studio wrapping `srx-sn`.

pub mod boot;

use srx_sn::{c11, cas, check_source};

pub const MAX_INPUT_BYTES: usize = 16_384;

fn has_disallowed_source_char(src: &str) -> bool {
    src.chars().any(|c| {
        c == '\0'
            || matches!(
                c,
                '\u{061C}'
                    | '\u{200E}'
                    | '\u{200F}'
                    | '\u{202A}'..='\u{202E}'
                    | '\u{2066}'..='\u{2069}'
            )
    })
}

/// Event-driven compiler studio with a fixed input scratch buffer.
#[derive(Debug, Clone)]
pub struct CompilerStudio {
    input: Vec<u8>,
    output: Vec<u8>,
    status: Vec<u8>,
}

impl Default for CompilerStudio {
    fn default() -> Self {
        Self::new()
    }
}

impl CompilerStudio {
    #[must_use]
    pub fn new() -> Self {
        Self {
            input: vec![0u8; MAX_INPUT_BYTES],
            output: Vec::new(),
            status: Vec::new(),
        }
    }

    /// Compiles `in_len` UTF-8 bytes from `input` into `output`.
    ///
    /// Output modes: `0` = Strict ISO C11, `1` = ABI Header (`.h`),
    /// `2` = edit-CAS Sidecar YAML, `3` = Summary JSONL.
    ///
    /// Returns `1` on compile success, `2` on expected diagnostic rejection, `0` on bad input.
    pub fn compile(&mut self, in_len: usize, out_mode: u32) -> u32 {
        if out_mode > 3 {
            self.output = b"Unsupported output mode (expected 0..=3).".to_vec();
            self.status = "ERROR (unsupported output mode) · 0 Hz idle"
                .as_bytes()
                .to_vec();
            return 0;
        }
        if in_len > self.input.len() {
            self.output = b"Input exceeds 16384 B cap.".to_vec();
            self.status = "ERROR (input too large) · 0 Hz idle".as_bytes().to_vec();
            return 0;
        }
        let Ok(src) = std::str::from_utf8(&self.input[..in_len]) else {
            self.output = b"Input is not valid UTF-8.".to_vec();
            self.status = "ERROR (invalid UTF-8) · 0 Hz idle".as_bytes().to_vec();
            return 0;
        };
        if has_disallowed_source_char(src) {
            self.output = b"Input contains disallowed NUL or BiDi control characters.".to_vec();
            self.status = "ERROR (disallowed control character) · 0 Hz idle"
                .as_bytes()
                .to_vec();
            return 0;
        }

        let module_ir = match check_source("studio.sn", src) {
            Ok(ir) => ir,
            Err(diags) => {
                let first = diags.first().map(|d| d.code.as_str()).unwrap_or("ERR");
                let count = diags.len();
                let mut lines = String::new();
                for (i, d) in diags.iter().enumerate() {
                    if i > 0 {
                        lines.push('\n');
                    }
                    lines.push_str(&cas::format_diagnostic_jsonl(d, 1, "@fn:0", 1));
                }
                self.output = lines.into_bytes();
                self.status =
                    format!("REJECTED ({count} diagnostic(s): {first}) · 0 Hz idle").into_bytes();
                return 2;
            }
        };

        let mode_lbl = match out_mode {
            1 => "ABI Header (.h)",
            2 => "edit-CAS Sidecar",
            3 => "Summary JSONL",
            _ => "ISO C11 (.c)",
        };

        let max_frame_bytes = module_ir
            .functions
            .iter()
            .map(|f| f.frame_layout.frame_bytes)
            .max()
            .unwrap_or(0);
        let body = if out_mode == 2 {
            let sidecar = cas::build_sidecar(&module_ir, 1);
            cas::render_sidecar_yaml(&sidecar)
        } else {
            match c11::emit_c11(&module_ir, "studio") {
                Ok(artifacts) => match out_mode {
                    1 => artifacts.header_source,
                    3 => format!(
                        "{{\"status\":\"ok\",\"fns\":{},\"no_trap_fns\":{},\"requires_guard_fns\":{},\"structs\":{},\"enums\":{},\"max_frame_bytes\":{}}}",
                        module_ir.functions.len(),
                        module_ir.no_trap_fns,
                        module_ir.requires_guard_fns,
                        module_ir.structs.len(),
                        module_ir.enums.len(),
                        max_frame_bytes
                    ),
                    _ => artifacts.c_source,
                },
                Err(diags) => {
                    let first = diags.first().map(|d| d.code.as_str()).unwrap_or("EMIT_ERR");
                    let count = diags.len();
                    let mut lines = String::new();
                    for (i, d) in diags.iter().enumerate() {
                        if i > 0 {
                            lines.push('\n');
                        }
                        lines.push_str(&cas::format_diagnostic_jsonl(d, 1, "@fn:0", 1));
                    }
                    self.output = lines.into_bytes();
                    self.status = format!("REJECTED ({count} diagnostic(s): {first}) · 0 Hz idle")
                        .into_bytes();
                    return 2;
                }
            }
        };

        self.output = body.into_bytes();
        self.status = format!(
            "OK · fns:{} · no_trap:{} · structs:{} · max_frame:{} B · {mode_lbl} · 0 Hz idle",
            module_ir.functions.len(),
            module_ir.no_trap_fns,
            module_ir.structs.len(),
            max_frame_bytes
        )
        .into_bytes();
        1
    }

    pub fn input_mut_ptr(&mut self) -> *mut u8 {
        self.input.as_mut_ptr()
    }

    #[must_use]
    pub fn input_cap(&self) -> usize {
        self.input.len()
    }

    #[must_use]
    pub fn output_ptr(&self) -> *const u8 {
        self.output.as_ptr()
    }

    #[must_use]
    pub fn output_len(&self) -> usize {
        self.output.len()
    }

    #[must_use]
    pub fn status_ptr(&self) -> *const u8 {
        self.status.as_ptr()
    }

    #[must_use]
    pub fn status_len(&self) -> usize {
        self.status.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run_snippet(src: &str, mode: u32) -> (u32, String, String) {
        let mut st = CompilerStudio::new();
        let bytes = src.as_bytes();
        st.input[..bytes.len()].copy_from_slice(bytes);
        let rc = st.compile(bytes.len(), mode);
        let out = std::str::from_utf8(&st.output).unwrap_or("").to_owned();
        let status = std::str::from_utf8(&st.status).unwrap_or("").to_owned();
        (rc, out, status)
    }

    #[test]
    fn valid_pure_sn_compiles_in_all_four_modes() {
        let src = "pub fn add_pair(a: I64, b: I64) -> I64 ! {} {\n    a + b\n}\n";
        let (rc0, c11, st0) = run_snippet(src, 0);
        assert_eq!(rc0, 1);
        assert!(
            c11.contains("#include \"studio.h\""),
            "unexpected c11: {c11}"
        );
        assert!(st0.contains("0 Hz idle"));

        let (rc1, hdr, _) = run_snippet(src, 1);
        assert_eq!(rc1, 1);
        assert!(hdr.contains("add_pair"), "unexpected hdr: {hdr}");

        let (rc2, yaml, _) = run_snippet(src, 2);
        assert_eq!(rc2, 1);
        assert!(yaml.contains("epoch"), "unexpected yaml: {yaml}");

        let (rc3, jsonl, _) = run_snippet(src, 3);
        assert_eq!(rc3, 1);
        assert!(jsonl.contains("\"status\":\"ok\""));
    }

    #[test]
    fn negative_invariants_return_rejection_code_and_jsonl() {
        let leak = "extern fn log_tick(v: I64) -> I64 ! { Io };\npub fn leaky(v: I64) -> I64 ! {} {\n    log_tick(v)\n}\n";
        let (rc, out, status) = run_snippet(leak, 0);
        assert_eq!(rc, 2);
        assert!(out.contains("EFF_LEAK"), "missing EFF_LEAK: {out}");
        assert!(status.contains("REJECTED"));

        let crypto = "@crypto_leaf\npub fn kem_step() -> U64 ! {} {\n    0\n}\n";
        let (rc2, out2, _) = run_snippet(crypto, 0);
        assert_eq!(rc2, 2);
        assert!(
            out2.contains("C11_NO_CRYPTO"),
            "missing C11_NO_CRYPTO: {out2}"
        );
    }

    #[test]
    fn seam_contract_presets_verify_and_reject_no_trap_violation() {
        let safe = "@no_trap\npub fn safe_div(n: U64, d: U64) -> U64 ! {} requires d > 0 else 0 {\n    n / d\n}\n";
        let (rc0, c11, st0) = run_snippet(safe, 0);
        assert_eq!(rc0, 1);
        assert!(c11.contains("sn_safe_div"), "missing sn_safe_div: {c11}");
        let guard_pos = c11.find("return (uint64_t)0ull;").unwrap_or(usize::MAX);
        let div_pos = c11.find("sn_div_u64((uint64_t)(sn_v_n)").unwrap_or(0);
        assert!(
            guard_pos < div_pos,
            "requires-else guard must precede division: {c11}"
        );
        assert!(st0.contains("no_trap:1"), "missing no_trap:1: {st0}");

        let (rc2, yaml, _) = run_snippet(safe, 2);
        assert_eq!(rc2, 1);
        assert!(
            yaml.contains("schema_version: 3"),
            "expected sidecar v3: {yaml}"
        );

        let (rc3, jsonl, _) = run_snippet(safe, 3);
        assert_eq!(rc3, 1);
        assert!(
            jsonl.contains("\"no_trap_fns\":1"),
            "missing no_trap_fns: {jsonl}"
        );
        assert!(
            jsonl.contains("\"requires_guard_fns\":1"),
            "missing requires_guard_fns: {jsonl}"
        );

        let bad = "@no_trap\npub fn raw_div(n: U64, d: U64) -> U64 ! {} {\n    n / d\n}\n";
        let (rc_bad, out_bad, st_bad) = run_snippet(bad, 0);
        assert_eq!(rc_bad, 2);
        assert!(
            out_bad.contains("SN_NO_TRAP_VIOLATION"),
            "missing SN_NO_TRAP_VIOLATION: {out_bad}"
        );
        assert!(st_bad.contains("REJECTED"), "unexpected status: {st_bad}");
    }

    #[test]
    fn boot_js_is_event_driven_and_safe() {
        let js = boot::STUDIO_BOOT_JS;
        assert!(js.len() < 4096, "boot.js exceeds 4 KiB raw: {}", js.len());
        assert!(!js.contains("requestAnimationFrame"));
        assert!(!js.contains("setInterval"));
        assert!(!js.contains("innerHTML"));
        assert!(!js.contains("eval("));
    }

    #[test]
    fn rejects_unsupported_output_mode_nul_bytes_and_bidi_controls() {
        let src = "pub fn ok(a: I64) -> I64 ! {} { a }\n";
        let (rc_mode, out_mode, st_mode) = run_snippet(src, 99);
        assert_eq!(rc_mode, 0);
        assert!(out_mode.contains("Unsupported output mode"));
        assert!(st_mode.contains("ERROR"));

        let (rc_nul, out_nul, _) = run_snippet("pub fn f() -> I64 ! {} { 0 }\0", 0);
        assert_eq!(rc_nul, 0);
        assert!(out_nul.contains("NUL or BiDi"));

        let (rc_bidi, out_bidi, _) =
            run_snippet("pub fn f() -> I64 ! {} { /* \u{202E} */ 0 }\n", 0);
        assert_eq!(rc_bidi, 0);
        assert!(out_bidi.contains("NUL or BiDi"));
    }
}
